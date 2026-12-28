//! WiFi 连接、AP 配网门户与 DHCP/DNS 网络任务。
//!
//! 启动时若已有凭据，先按 STA 关联并等 DHCP（30 秒），成功就进入正常模式，
//! 起 DNS sinkhole、网页仪表盘、mDNS 与自动更新；失败或从无凭据则扫描周边 AP、
//! 打开 `C6-AdBlock-XXXX` 开放热点并起 captive portal，保存后重启。

use core::{
    cell::RefCell,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
};

use alloc::{format, string::String, vec::Vec};
use critical_section::Mutex;
use defmt::{info, warn};
use embassy_executor::Spawner;
use embassy_net::{IpListenEndpoint, Ipv4Cidr, Runner, Stack, StackResources, StaticConfigV4};
use embassy_time::{Duration, Timer, with_timeout};
use esp_hal::rng::Rng;
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, Interface, WifiController,
    ap::AccessPointConfig,
    scan::{ScanConfig, ScanTypeConfig},
    sta::StationConfig,
};
use static_cell::StaticCell;

use crate::{dns, http, state};

/// 正常联网模式的连接超时（关联 + DHCP）。
const STA_TIMEOUT: Duration = Duration::from_secs(30);
/// 掉线重连等待。
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
/// 配网门户未连接客户端时的重启超时（仅已配置过的设备）。
const PORTAL_IDLE_RESET: Duration = Duration::from_secs(180);
/// AP 静态地址。
const AP_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 4, 1);

static SCANNED_SSIDS: Mutex<RefCell<Vec<String>>> = Mutex::new(RefCell::new(Vec::new()));

static STA_RESOURCES: StaticCell<StackResources<8>> = StaticCell::new();
static AP_RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();

/// 扫描到的 SSID 列表快照。
pub fn scanned_ssids() -> Vec<String> {
    critical_section::with(|cs| SCANNED_SSIDS.borrow_ref(cs).clone())
}

/// HTML 文本/属性转义。
pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// 配网门户首页 HTML（含扫描到的网络下拉列表）。
pub fn portal_root_html() -> String {
    let mut opts = String::from("<option value=''>-- pick your network --</option>");
    for ssid in scanned_ssids() {
        let escaped = html_escape(&ssid);
        opts.push_str(&format!("<option value='{escaped}'>{escaped}</option>"));
    }
    format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'>\
<title>C6 AdBlock setup</title>\
<body style='font:16px system-ui,sans-serif;max-width:420px;margin:36px auto;padding:0 16px;background:#0d1117;color:#c9d1d9'>\
<h2>&#128737; C6 AdBlock &mdash; WiFi setup</h2>\
<p style='color:#8b949e'>Pick your network and enter its password. The device restarts and joins it.</p>\
<form method=POST action=/wifisave>\
<select name=s style='width:100%;box-sizing:border-box;padding:11px;margin:6px 0;border-radius:6px;border:1px solid #30363d;background:#161b22;color:#c9d1d9'>{opts}</select>\
<input name=s2 placeholder='or type the WiFi name' style='width:100%;box-sizing:border-box;padding:11px;margin:6px 0;border-radius:6px;border:1px solid #30363d;background:#161b22;color:#c9d1d9'>\
<input name=p type=password placeholder='Password' style='width:100%;box-sizing:border-box;padding:11px;margin:6px 0;border-radius:6px;border:1px solid #30363d;background:#161b22;color:#c9d1d9'>\
<button style='width:100%;padding:12px;margin-top:8px;border-radius:6px;border:0;background:#3fb950;color:#000;font-weight:600;cursor:pointer'>Connect</button>\
</form></body>"
    )
}

/// 保存成功页 HTML。
pub fn portal_saved_html(ssid: &str) -> String {
    let ssid = html_escape(ssid);
    format!(
        "<!doctype html><meta charset=utf-8><body style='font:16px system-ui;text-align:center;margin-top:60px'>\
&#9989; Saved. Restarting and joining <b>{ssid}</b>&hellip;<br><br>\
Reconnect your phone to your normal WiFi, then find the box at <b>c6adblock.local</b>.</body>"
    )
}

fn scan_config() -> ScanConfig {
    ScanConfig::default()
        .with_scan_type(ScanTypeConfig::Active {
            min: esp_hal::time::Duration::from_millis(80),
            max: esp_hal::time::Duration::from_millis(120),
        })
        .with_max(15)
}

pub fn station_config(ssid: &str, pass: &str) -> Option<StationConfig> {
    if ssid.is_empty() || ssid.len() > 32 {
        return None;
    }
    let ssid: esp_radio::wifi::Ssid = ssid.try_into().ok()?;
    let auth = if pass.is_empty() {
        AuthenticationMethodConfig::Open
    } else {
        let pass: esp_radio::wifi::Password = pass.try_into().ok()?;
        AuthenticationMethodConfig::Wpa2Personal(pass)
    };
    Some(
        StationConfig::default()
            .with_failure_retry_cnt(10)
            .with_ssid(ssid)
            .with_authentication(auth),
    )
}

/// 配网入口：控制器此时停在 STA 模式（用于扫描）。
#[embassy_executor::task]
pub async fn orchestrator(
    mut controller: WifiController<'static>,
    spawner: Spawner,
    configured: bool,
) {
    if configured {
        let ssid = state::wifi_ssid();
        let pass = state::wifi_pass();
        if station_config(&ssid, &pass).is_some() {
            let seed = Rng::new().random() as u64;
            let (stack, runner) = embassy_net::new(
                Interface::station(),
                embassy_net::Config::dhcpv4(Default::default()),
                STA_RESOURCES.init(StackResources::new()),
                seed,
            );
            spawner.spawn(net_task(runner).unwrap());
            let connected = with_timeout(STA_TIMEOUT, async {
                controller.connect_async().await.map_err(|_| ())?;
                stack.wait_config_up().await;
                Ok::<(), ()>(())
            })
            .await
            .is_ok_and(|result| result.is_ok());
            if connected {
                info!("WiFi: joined \"{}\"", ssid.as_str());
                enter_normal(&mut controller, &spawner, stack).await;
                return;
            }
            warn!("WiFi: connect failed, falling back to setup portal");
            let _ = with_timeout(Duration::from_secs(2), controller.disconnect_async()).await;
        }
    }
    enter_portal(controller, spawner, configured).await;
}

/// 正常联网模式：起全部服务并维持连接。
async fn enter_normal(
    controller: &mut WifiController<'static>,
    spawner: &Spawner,
    stack: Stack<'static>,
) {
    apply_network_config(stack);
    spawner.spawn(dns::dns_task(stack, None).unwrap());
    spawner.spawn(mdns_task(stack).unwrap());
    spawner.spawn(http::server_task(stack, false).unwrap());
    loop {
        if let Ok(info) = controller.ap_info() {
            state::set_rssi(info.signal_strength);
        }
        match with_timeout(
            Duration::from_secs(2),
            controller.wait_for_disconnect_async(),
        )
        .await
        {
            Ok(Ok(_)) => {
                warn!("WiFi: disconnected, reconnecting");
                loop {
                    Timer::after(RECONNECT_DELAY).await;
                    match with_timeout(Duration::from_secs(20), controller.connect_async()).await {
                        Ok(Ok(_)) => {
                            info!("WiFi: reconnected");
                            with_timeout(Duration::from_secs(10), stack.wait_config_up())
                                .await
                                .ok();
                            apply_network_config(stack);
                            break;
                        }
                        Ok(Err(error)) => {
                            warn!("WiFi: reconnect failed: {}", defmt::Debug2Format(&error))
                        }
                        Err(_) => warn!("WiFi: reconnect timeout"),
                    }
                }
            }
            Ok(Err(_)) => Timer::after(Duration::from_secs(2)).await,
            Err(_) => {}
        }
    }
}

fn apply_network_config(stack: Stack<'static>) {
    let Some(cfg) = stack.config_v4() else {
        return;
    };
    let ip = cfg.address.address();
    let gateway = cfg.gateway;
    let dns = cfg.dns_servers.first().copied();
    info!(
        "WiFi: ip={} gw={} dns={}",
        ip,
        defmt::Debug2Format(&gateway),
        defmt::Debug2Format(&dns)
    );
    state::set_network_info(dns, gateway, ip);
    let source = state::with_state(|s| s.upstream_source.clone());
    let upstream = state::upstream_dns();
    info!("upstream DNS: {} ({})", upstream, source.as_str());
}

/// 进入配网门户：扫描 → 开开放 AP → DHCP + DNS 劫持 + portal HTTP。
async fn enter_portal(mut controller: WifiController<'static>, spawner: Spawner, configured: bool) {
    let cfg = scan_config();
    let mut ssids: Vec<String> = Vec::new();
    for attempt in 1..=3 {
        match controller.scan_async(&cfg).await {
            Ok(list) => {
                for ap in &list {
                    let name = String::from(ap.ssid.as_str());
                    if !name.is_empty() && !ssids.contains(&name) {
                        ssids.push(name);
                    }
                }
                info!("[setup] scan {}/3: {} networks", attempt, ssids.len());
                if !ssids.is_empty() {
                    break;
                }
            }
            Err(error) => warn!("[setup] scan failed: {}", defmt::Debug2Format(&error)),
        }
        Timer::after(Duration::from_millis(700)).await;
    }
    critical_section::with(|cs| {
        *SCANNED_SSIDS.borrow_ref_mut(cs) = ssids;
    });

    let mac = esp_hal::efuse::base_mac_address();
    let mac_bytes = mac.as_bytes();
    let ap_ssid = format!("C6-AdBlock-{:02X}{:02X}", mac_bytes[4], mac_bytes[5]);
    let ap_config =
        AccessPointConfig::default().with_ssid(ap_ssid.as_str().try_into().unwrap_or_default());
    if controller
        .set_config(&Config::AccessPoint(ap_config))
        .is_err()
    {
        warn!("[setup] failed to start access point");
        return;
    }
    let _ = controller.set_max_tx_power(34);
    state::set_runtime(AP_IP.octets(), 0);

    let seed = Rng::new().random() as u64;
    let (stack, runner) = embassy_net::new(
        Interface::try_access_point().expect("ap interface"),
        embassy_net::Config::ipv4_static(StaticConfigV4 {
            address: Ipv4Cidr::new(AP_IP, 24),
            gateway: Some(AP_IP),
            dns_servers: Default::default(),
        }),
        AP_RESOURCES.init(StackResources::new()),
        seed,
    );
    spawner.spawn(net_task(runner).unwrap());
    spawner.spawn(dhcp_task(stack, AP_IP).unwrap());
    spawner.spawn(dns::dns_task(stack, Some(AP_IP.octets())).unwrap());
    spawner.spawn(http::server_task(stack, true).unwrap());
    spawner.spawn(portal_watch(controller, configured).unwrap());
    info!(
        "[setup] join open network \"{}\" and open http://{}",
        ap_ssid.as_str(),
        AP_IP
    );
}

/// 门户值守：跟踪已连 AP 的设备；已配置设备长期无人理睬就重启重试 STA。
#[embassy_executor::task]
async fn portal_watch(controller: WifiController<'static>, configured: bool) {
    if !configured {
        loop {
            let _ = controller
                .wait_for_access_point_connected_event_async()
                .await;
        }
    }
    let mut stations = 0u32;
    let mut last_active = embassy_time::Instant::now();
    loop {
        match with_timeout(
            Duration::from_secs(5),
            controller.wait_for_access_point_connected_event_async(),
        )
        .await
        {
            Ok(Ok(esp_radio::wifi::ap::EventInfo::Connected(_))) => {
                stations = stations.saturating_add(1);
                last_active = embassy_time::Instant::now();
            }
            Ok(Ok(esp_radio::wifi::ap::EventInfo::Disconnected(_))) => {
                stations = stations.saturating_sub(1);
                if stations > 0 {
                    last_active = embassy_time::Instant::now();
                }
            }
            _ => {}
        }
        if stations > 0 {
            last_active = embassy_time::Instant::now();
        }
        if configured && last_active.elapsed() >= PORTAL_IDLE_RESET {
            info!("[setup] retrying WiFi");
            esp_hal::system::software_reset();
        }
    }
}

/// 协议栈轮询任务。
#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await
}

/// 给连上 AP 的设备发 IP。
#[embassy_executor::task]
async fn dhcp_task(stack: Stack<'static>, gw: Ipv4Addr) {
    use edge_dhcp::{
        io::{self, DEFAULT_SERVER_PORT},
        server::{Server, ServerOptions},
    };
    use edge_nal::UdpBind;
    use edge_nal_embassy::{Udp, UdpBuffers};

    let mut buf = [0u8; 1500];
    let mut gw_buf = [Ipv4Addr::UNSPECIFIED];
    let buffers = UdpBuffers::<1, 1024, 512, 2>::new();
    let unbound = Udp::new(stack, &buffers);
    let mut socket = unbound
        .bind(SocketAddr::V4(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            DEFAULT_SERVER_PORT,
        )))
        .await
        .unwrap();
    loop {
        let _ = io::server::run(
            &mut Server::<_, 16>::new_with_et(gw),
            &ServerOptions::new(gw, Some(&mut gw_buf)),
            &mut socket,
            &mut buf,
        )
        .await;
        Timer::after(Duration::from_millis(500)).await;
    }
}

/// 极简 mDNS 应答器：`c6adblock.local` A 查询回本机 IP。
#[embassy_executor::task]
async fn mdns_task(stack: Stack<'static>) {
    use embassy_net::udp::{PacketMetadata, UdpSocket};

    let mdns_group = Ipv4Addr::new(224, 0, 0, 251);
    if stack.join_multicast_group(mdns_group).is_err() {
        warn!("mdns: join multicast failed");
    }
    let mut rx_meta = [PacketMetadata::EMPTY; 4];
    let mut rx_buf = [0u8; 512];
    let mut tx_meta = [PacketMetadata::EMPTY; 4];
    let mut tx_buf = [0u8; 512];
    let mut socket = UdpSocket::new(stack, &mut rx_meta, &mut rx_buf, &mut tx_meta, &mut tx_buf);
    if socket
        .bind(IpListenEndpoint {
            addr: None,
            port: 5353,
        })
        .is_err()
    {
        warn!("mdns: bind :5353 failed");
        return;
    }
    let mut rx = [0u8; 512];
    let mut tx = [0u8; 512];
    loop {
        let Ok((n, meta)) = socket.recv_from(&mut rx).await else {
            Timer::after(Duration::from_millis(100)).await;
            continue;
        };
        if let Some(ip) = stack.config_v4().map(|c| c.address.address()) {
            if let Some(len) = answer_mdns_with_ip(&rx[..n], &mut tx, ip) {
                let _ = socket.send_to(&tx[..len], meta.endpoint).await;
            }
        }
    }
}

fn answer_mdns_with_ip(query: &[u8], out: &mut [u8], ip: Ipv4Addr) -> Option<usize> {
    if query.len() < 12 || (u16::from_be_bytes([query[0], query[1]]) & 0x8000) != 0 {
        return None;
    }
    let qdcount = u16::from_be_bytes([query[4], query[5]]) as usize;
    let mut pos = 12usize;
    let mut ask_match = false;
    let mut question_start = 12usize;
    for _ in 0..qdcount {
        question_start = pos;
        let mut name = [0u8; 64];
        let mut name_len = 0;
        loop {
            let len = *query.get(pos)? as usize;
            pos += 1;
            if len == 0 {
                break;
            }
            if len & 0xC0 != 0 || pos + len > query.len() || name_len + len + 1 >= name.len() {
                return None;
            }
            if name_len > 0 {
                name[name_len] = b'.';
                name_len += 1;
            }
            for &b in &query[pos..pos + len] {
                name[name_len] = b.to_ascii_lowercase();
                name_len += 1;
            }
            pos += len;
        }
        if pos + 4 > query.len() {
            return None;
        }
        let qtype = u16::from_be_bytes([query[pos], query[pos + 1]]);
        let qclass = u16::from_be_bytes([query[pos + 2], query[pos + 3]]);
        pos += 4;
        if (qtype == 1 || qtype == 255)
            && (qclass & 0x7FFF) == 1
            && &name[..name_len] == b"c6adblock.local"
        {
            ask_match = true;
        }
    }
    if !ask_match || out.len() < pos + 16 {
        return None;
    }
    out[..pos].copy_from_slice(&query[..pos]);
    out[2] = 0x84;
    out[3] = 0x00;
    out[6] = 0;
    out[7] = 1;
    out[8..12].fill(0);
    let answer_offset = pos;
    out[answer_offset..answer_offset + 12].copy_from_slice(&[
        0xC0, 0x0C, 0x00, 0x01, 0x80, 0x01, 0x00, 0x00, 0x00, 0x78, 0x00, 0x04,
    ]);
    out[answer_offset + 12..answer_offset + 16].copy_from_slice(&ip.octets());
    let _ = question_start;
    Some(answer_offset + 16)
}
