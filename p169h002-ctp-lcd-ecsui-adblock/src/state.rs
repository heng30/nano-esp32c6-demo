//! 运行时状态、持久化配置文件与 DNS sinkhole 统计。
//!
//! 所有表（客户端、自定义域名、封禁地址、远端更新与上游配置、WiFi 凭据）集中在这里；
//! 持久化文件与原来 Arduino 版一致放在 LittleFS 根目录。

use core::{cell::RefCell, fmt::Write as _, net::Ipv4Addr, str::FromStr};

use alloc::{format, string::String, vec::Vec};
use critical_section::Mutex;
use defmt::{info, warn};

use crate::storage;

/// 每个哈希占用的字节数（40-bit）。
pub const HASH_BYTES: usize = 5;
/// 哈希掩码。
pub const HASH_MASK: u64 = (1u64 << 40) - 1;
/// 40 位哈希 FNV-1a：与 `tools/build_blocklist.py` 保持一致。
pub fn fnv40(s: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h & HASH_MASK
}

/// 自检：确认哈希算法与 `tools/build_blocklist.py` 的样例一致。
pub fn self_test() -> bool {
    fnv40("example.com") == 0x634e_2714c6
}

/// 客户端跟踪上限（C6 版与 ESP32-C3 默认值相同）。
pub const MAX_CLIENTS: usize = 96;
/// 自定义拦截域名上限。
pub const MAX_CUSTOM: usize = 200;
/// 封禁 IP 上限。
pub const MAX_BAN: usize = 32;
/// 默认上游 DNS（Quad9）。
pub const DEFAULT_UPSTREAM: Ipv4Addr = Ipv4Addr::new(9, 9, 9, 9);
/// 默认上游端口。
pub const UPSTREAM_PORT: u16 = 53;

/// 自定义拦截项：域名与它的 40 位哈希。
#[derive(Clone)]
pub struct CustomEntry {
    /// 规范化后的域名（小写、无 `www.`）。
    pub domain: String,
    /// 域名的 40 位 FNV-1a 哈希。
    pub hash: u64,
}

/// 被观察到的客户端。
#[derive(Clone, Copy)]
pub struct Client {
    /// IPv4 地址（主机序）。
    pub ip: u32,
    /// 最近一次已知 MAC，未知时为全 0。
    pub mac: [u8; 6],
    /// 被拦截次数。
    pub blocked: u32,
    /// 放行次数。
    pub allowed: u32,
    /// 最近一次查询时间（毫秒）。
    pub last_seen: u32,
    /// 是否被临时封禁（所有查询都返回 0.0.0.0）。
    pub banned: bool,
}

/// 上游 DNS 选择。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UpstreamMode {
    /// 编译期默认（Quad9）。
    Builtin,
    /// 使用 DHCP 下发的 DNS，取不到退网关。
    Router,
    /// 用户指定地址。
    Custom,
}

/// 全局状态。
pub struct State {
    /// 客户端表，最多 [`MAX_CLIENTS`]。
    pub clients: Vec<Client>,
    /// 自定义拦截表。
    pub custom: Vec<CustomEntry>,
    /// 封禁 IP 列表。
    pub banned: Vec<u32>,
    /// 累计拦截次数。
    pub total_blocked: u32,
    /// 累计放行次数。
    pub total_allowed: u32,
    /// 拦截总开关。
    pub blocking_on: bool,
    /// 自动恢复拦截的时刻（毫秒）；0 表示未定时暂停。
    pub resume_at_ms: u32,
    /// 远端 blocklist 自动更新的 URL。
    pub update_url: String,
    /// 自动更新间隔（小时）。
    pub update_interval_h: u32,
    /// 上次自动检查的时刻（毫秒）。
    pub last_check_ms: u32,
    /// 上次远端更新结果描述。
    pub update_status: String,
    /// 上游模式。
    pub upstream_mode: UpstreamMode,
    /// 自定义上游地址。
    pub upstream_saved: Ipv4Addr,
    /// 当前生效的上游地址。
    pub upstream_dns: Ipv4Addr,
    /// 当前上游来源说明。
    pub upstream_source: String,
    /// DHCP 下发的 DNS（路由器模式用）。
    pub dhcp_dns: Option<Ipv4Addr>,
    /// 当前网关（路由器模式回退用）。
    pub gateway: Option<Ipv4Addr>,
    /// 配网保存的 SSID。
    pub wifi_ssid: String,
    /// 配网保存的口令。
    pub wifi_pass: String,
    /// 当前关联 AP 的 RSSI。
    pub rssi: i8,
    /// 当前本机 IPv4（网络字节序展示用四段）。
    pub local_ip: [u8; 4],
    /// 芯片内部温度读数（摄氏度，十分之一）。
    pub temp_deci_c: i32,
    /// 空闲堆字节数。
    pub heap_free: u32,
    /// 开机已过秒数。
    pub uptime_secs: u32,
    /// 启动时刻（毫秒）。
    started_ms: u32,
}

static STATE: Mutex<RefCell<Option<State>>> = Mutex::new(RefCell::new(None));

/// 当前毫秒时钟。
pub fn now_ms() -> u32 {
    (embassy_time::Instant::now().as_millis() & 0xFFFF_FFFF) as u32
}

/// 初始化状态并加载所有持久化配置。
pub fn init() {
    let started_ms = now_ms();
    let mut state = State {
        clients: Vec::new(),
        custom: Vec::new(),
        banned: Vec::new(),
        total_blocked: 0,
        total_allowed: 0,
        blocking_on: true,
        resume_at_ms: 0,
        update_url: String::new(),
        update_interval_h: 24,
        last_check_ms: 0,
        update_status: String::from("never"),
        upstream_mode: UpstreamMode::Builtin,
        upstream_saved: DEFAULT_UPSTREAM,
        upstream_dns: DEFAULT_UPSTREAM,
        upstream_source: String::from("built-in"),
        dhcp_dns: None,
        gateway: None,
        wifi_ssid: String::new(),
        wifi_pass: String::new(),
        rssi: 0,
        local_ip: [0, 0, 0, 0],
        temp_deci_c: 0,
        heap_free: 0,
        uptime_secs: 0,
        started_ms,
    };

    for line in storage::read_text_lines("/custom.txt") {
        let domain = normalize_domain(&line);
        if domain.is_empty() || state.custom.len() >= MAX_CUSTOM {
            continue;
        }
        if state.custom.iter().any(|e| e.domain == domain) {
            continue;
        }
        let hash = fnv40(&domain);
        state.custom.push(CustomEntry { domain, hash });
    }
    for line in storage::read_text_lines("/banned.txt") {
        if state.banned.len() >= MAX_BAN {
            break;
        }
        if let Ok(ip) = Ipv4Addr::from_str(&line) {
            let raw = u32::from(ip);
            if !state.banned.contains(&raw) {
                state.banned.push(raw);
            }
        }
    }
    if let Some(raw) = storage::read_file("/update.cfg") {
        let text = core::str::from_utf8(&raw).unwrap_or("");
        let mut lines = text.lines();
        if let Some(url) = lines.next() {
            state.update_url = String::from(url.trim());
        }
        if let Some(hours) = lines.next() {
            if let Ok(h) = hours.trim().parse::<u32>() {
                state.update_interval_h = h.max(1);
            }
        }
    }
    let upstream_lines = storage::read_text_lines("/upstream.cfg");
    if let Some(mode) = upstream_lines.first() {
        if mode == "router" {
            state.upstream_mode = UpstreamMode::Router;
        } else if let Ok(ip) = Ipv4Addr::from_str(mode) {
            if usable_resolver(ip) {
                state.upstream_mode = UpstreamMode::Custom;
                state.upstream_saved = ip;
            }
        }
    }
    if let Some(raw) = storage::read_file("/wifi.cfg") {
        let text = core::str::from_utf8(&raw).unwrap_or("");
        let mut lines = text.lines();
        if let Some(ssid) = lines.next() {
            state.wifi_ssid = String::from(ssid.trim());
        }
        if let Some(pass) = lines.next() {
            state.wifi_pass = String::from(pass.trim());
        }
    }
    if state.wifi_ssid.is_empty() {
        if crate::secrets::WIFI_SSID != "YOUR_WIFI_SSID" && !crate::secrets::WIFI_SSID.is_empty() {
            state.wifi_ssid = String::from(crate::secrets::WIFI_SSID);
            state.wifi_pass = String::from(crate::secrets::WIFI_PASS);
        }
    }

    critical_section::with(|cs| {
        *STATE.borrow_ref_mut(cs) = Some(state);
    });
    info!(
        "state loaded: custom={} banned={} update={}h wifi={}",
        custom_count(),
        banned_count(),
        with_state(|s| s.update_interval_h),
        !wifi_ssid().is_empty()
    );
}

/// 读取/修改全局状态（闭包内不要做长耗时 I/O）。
pub fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    critical_section::with(|cs| {
        let mut guard = STATE.borrow_ref_mut(cs);
        let state = guard.as_mut().expect("state not initialized");
        f(state)
    })
}

/// 域名规范化：去空白、转小写、去掉前缀 `www.`。
pub fn normalize_domain(input: &str) -> String {
    let trimmed = input.trim().to_ascii_lowercase();
    if let Some(rest) = trimmed.strip_prefix("www.") {
        String::from(rest)
    } else {
        trimmed
    }
}

/// 上游地址是否可用（排除 0.0.0.0 与广播地址）。
pub fn usable_resolver(ip: Ipv4Addr) -> bool {
    let raw = u32::from(ip);
    raw != 0 && raw != 0xFFFF_FFFF
}

/// 当前是否有持久化或编译期 WiFi 凭据。
pub fn wifi_ssid() -> String {
    with_state(|s| s.wifi_ssid.clone())
}

/// 当前 WiFi 口令。
pub fn wifi_pass() -> String {
    with_state(|s| s.wifi_pass.clone())
}

/// 保存 WiFi 凭据到 `/wifi.cfg`。
pub fn save_wifi(ssid: &str, pass: &str) {
    with_state(|s| {
        s.wifi_ssid = String::from(ssid);
        s.wifi_pass = String::from(pass);
    });
    let contents = format!("{ssid}\n{pass}\n");
    if !storage::write_file("/wifi.cfg", contents.as_bytes()) {
        warn!("state: save wifi.cfg failed");
    }
}

/// 清除 WiFi 凭据（BOOT 按住开机或 `/forgetwifi`）。
pub fn clear_wifi() {
    with_state(|s| {
        s.wifi_ssid.clear();
        s.wifi_pass.clear();
    });
    let _ = storage::remove_file("/wifi.cfg");
}

/// 更新本机 IPv4、RSSI 与温度。
pub fn set_runtime(local_ip: [u8; 4], rssi: i8) {
    with_state(|s| {
        s.local_ip = local_ip;
        s.rssi = rssi;
    });
}

/// 设置 RSSI。
pub fn set_rssi(rssi: i8) {
    with_state(|s| s.rssi = rssi);
}

/// 设置内部温度读数（摄氏度，十分之一）。
pub fn set_temp_deci(temp_deci_c: i32) {
    with_state(|s| s.temp_deci_c = temp_deci_c);
}

/// 刷新堆余量、运行时长。
pub fn refresh_system(heap_free: u32) {
    with_state(|s| {
        s.heap_free = heap_free;
        s.uptime_secs = now_ms().wrapping_sub(s.started_ms) / 1000;
    });
}

// ---------- 客户端 ----------

/// 查或建客户端记录并刷新 last_seen；返回是否被 ban。
pub fn touch_client(ip: u32) -> bool {
    with_state(|s| {
        let now = now_ms();
        if let Some(client) = s.clients.iter_mut().find(|c| c.ip == ip) {
            client.last_seen = now;
            return client.banned;
        }
        let banned = s.banned.contains(&ip);
        if s.clients.len() < MAX_CLIENTS {
            s.clients.push(Client {
                ip,
                mac: [0; 6],
                blocked: 0,
                allowed: 0,
                last_seen: now,
                banned,
            });
        }
        banned
    })
}

/// 累加某客户端的拦截/放行计数并累计总数。
pub fn count_query(ip: u32, blocked: bool) {
    with_state(|s| {
        if blocked {
            s.total_blocked = s.total_blocked.wrapping_add(1);
        } else {
            s.total_allowed = s.total_allowed.wrapping_add(1);
        }
        if let Some(client) = s.clients.iter_mut().find(|c| c.ip == ip) {
            if blocked {
                client.blocked = client.blocked.wrapping_add(1);
            } else {
                client.allowed = client.allowed.wrapping_add(1);
            }
        }
    });
}

/// 翻转客户端封禁状态并持久化 `/banned.txt`。
pub fn toggle_ban(ip: u32) -> bool {
    let changed = with_state(|s| {
        let now = now_ms();
        let client_banned = s.clients.iter_mut().find(|c| c.ip == ip).map(|c| {
            c.banned = !c.banned;
            c.last_seen = now;
            c.banned
        });
        let banned = match client_banned {
            Some(v) => v,
            None => {
                let exists = s.banned.contains(&ip);
                if !exists && s.banned.len() < MAX_BAN {
                    s.banned.push(ip);
                }
                !exists
            }
        };
        if banned {
            if !s.banned.contains(&ip) && s.banned.len() < MAX_BAN {
                s.banned.push(ip);
            }
        } else {
            s.banned.retain(|&x| x != ip);
        }
        banned
    });
    save_banned();
    changed
}

fn save_banned() {
    let lines: Vec<String> = with_state(|s| {
        s.banned
            .iter()
            .map(|&ip| format!("{}", Ipv4Addr::from(ip)))
            .collect()
    });
    let _ = storage::write_text_lines("/banned.txt", &lines);
}

/// 封禁 IP 数量。
pub fn banned_count() -> usize {
    with_state(|s| s.banned.len())
}

// ---------- 自定义域名 ----------

fn save_custom() {
    let lines: Vec<String> = with_state(|s| s.custom.iter().map(|e| e.domain.clone()).collect());
    let _ = storage::write_text_lines("/custom.txt", &lines);
}

/// 添加自定义拦截域名；已存在或无效返回 false。
pub fn add_custom(input: &str) -> bool {
    let domain = normalize_domain(input);
    if domain.is_empty() || !domain.contains('.') {
        return false;
    }
    let added = with_state(|s| {
        if s.custom.len() >= MAX_CUSTOM || s.custom.iter().any(|e| e.domain == domain) {
            return false;
        }
        let hash = fnv40(&domain);
        s.custom.push(CustomEntry { domain, hash });
        true
    });
    if added {
        save_custom();
    }
    added
}

/// 删除自定义拦截域名。
pub fn remove_custom(input: &str) -> bool {
    let domain = normalize_domain(input);
    let removed = with_state(|s| {
        let before = s.custom.len();
        s.custom.retain(|e| e.domain != domain);
        s.custom.len() != before
    });
    if removed {
        save_custom();
    }
    removed
}

/// 自定义表里是否有该哈希。
pub fn custom_contains(hash: u64) -> bool {
    with_state(|s| s.custom.iter().any(|e| e.hash == hash))
}

/// 自定义域名数量。
pub fn custom_count() -> usize {
    with_state(|s| s.custom.len())
}

// ---------- 暂停 / 恢复拦截 ----------

/// 暂停拦截指定秒数；`secs == 0` 表示无限期。
pub fn pause_blocking(secs: u32) {
    with_state(|s| {
        s.blocking_on = false;
        s.resume_at_ms = if secs > 0 {
            now_ms().wrapping_add(secs.wrapping_mul(1000))
        } else {
            0
        };
    });
}

/// 恢复拦截。
pub fn resume_blocking() {
    with_state(|s| {
        s.blocking_on = true;
        s.resume_at_ms = 0;
    });
}

/// 当前拦截是否开启。
pub fn blocking_on() -> bool {
    with_state(|s| s.blocking_on)
}

/// 自动恢复检查：到点后重新打开拦截。
pub fn check_resume() {
    let now = now_ms();
    with_state(|s| {
        if !s.blocking_on && s.resume_at_ms != 0 && now.wrapping_sub(s.resume_at_ms) < 0x8000_0000 {
            s.blocking_on = true;
            s.resume_at_ms = 0;
        }
    });
}

/// 剩余暂停秒数（未暂停或无限期为 0）。
pub fn resume_in_secs() -> u32 {
    let now = now_ms();
    with_state(|s| {
        if !s.blocking_on && s.resume_at_ms != 0 {
            let remaining = s.resume_at_ms.wrapping_sub(now);
            if remaining < 0x8000_0000 {
                return remaining / 1000;
            }
        }
        0
    })
}

/// 触摸屏按钮：开->暂停 5 分钟，关->恢复。
pub fn toggle_pause_ui() {
    if blocking_on() {
        pause_blocking(300);
    } else {
        resume_blocking();
    }
}

// ---------- 提取统计快照 ----------

/// 一次统计格式化所需的快照（避免长时间持锁）。
pub struct StatsSnapshot {
    /// 累计拦截。
    pub blocked: u32,
    /// 累计放行。
    pub allowed: u32,
    /// 自定义数量。
    pub custom_count: usize,
    /// 封禁数量。
    pub banned_count: usize,
    /// 拦截开关。
    pub blocking: bool,
    /// 客户端副本。
    pub clients: Vec<Client>,
    /// 自定义域名副本。
    pub custom: Vec<String>,
    /// 更新 URL。
    pub upurl: String,
    /// 更新间隔小时。
    pub upiv: u32,
    /// 更新状态。
    pub upstat: String,
    /// 上游地址。
    pub dns: Ipv4Addr,
    /// 上游来源。
    pub dns_source: String,
    /// 本机 IP。
    pub ip: [u8; 4],
    /// RSSI。
    pub rssi: i8,
    /// 温度十分之一摄氏度。
    pub temp_deci_c: i32,
    /// 堆余量。
    pub heap_free: u32,
    /// 运行秒数。
    pub uptime_secs: u32,
}

/// 拍一份统计快照。
pub fn snapshot() -> StatsSnapshot {
    with_state(|s| StatsSnapshot {
        blocked: s.total_blocked,
        allowed: s.total_allowed,
        custom_count: s.custom.len(),
        banned_count: s.banned.len(),
        blocking: s.blocking_on,
        clients: s.clients.clone(),
        custom: s.custom.iter().map(|e| e.domain.clone()).collect(),
        upurl: s.update_url.clone(),
        upiv: s.update_interval_h,
        upstat: s.update_status.clone(),
        dns: s.upstream_dns,
        dns_source: s.upstream_source.clone(),
        ip: s.local_ip,
        rssi: s.rssi,
        temp_deci_c: s.temp_deci_c,
        heap_free: s.heap_free,
        uptime_secs: s.uptime_secs,
    })
}

/// 温度读数转摄氏度浮点。
pub fn temp_celsius(deci: i32) -> f32 {
    deci as f32 / 10.0
}

// ---------- 更新配置 / 上游配置 ----------

/// 取得远端更新配置副本。
pub fn update_config() -> (String, u32) {
    with_state(|s| (s.update_url.clone(), s.update_interval_h))
}

/// 设置远端更新配置并落盘。
pub fn set_update_config(url: &str, interval_h: u32) {
    with_state(|s| {
        s.update_url = String::from(url.trim());
        s.update_interval_h = interval_h.max(1);
        s.last_check_ms = 0;
    });
    let (url, hours) = update_config();
    let contents = format!("{url}\n{hours}\n");
    let _ = storage::write_file("/update.cfg", contents.as_bytes());
}

/// 更新状态文字。
pub fn set_update_status(status: &str) {
    with_state(|s| s.update_status = String::from(status));
}

/// 自动更新是否到点（并推进 last_check 防止重复触发）。
pub fn update_due() -> bool {
    let now = now_ms();
    with_state(|s| {
        if s.update_url.is_empty() {
            return false;
        }
        if s.last_check_ms == 0 {
            s.last_check_ms = now;
            return false;
        }
        let interval_ms = s.update_interval_h.max(1).wrapping_mul(3_600_000);
        if now.wrapping_sub(s.last_check_ms) >= interval_ms {
            s.last_check_ms = now;
            true
        } else {
            false
        }
    })
}

/// 记录 DHCP 网络参数并重新计算上游地址。
pub fn set_network_info(dhcp_dns: Option<Ipv4Addr>, gateway: Option<Ipv4Addr>, self_ip: Ipv4Addr) {
    with_state(|s| {
        s.dhcp_dns = dhcp_dns;
        s.gateway = gateway;
        s.local_ip = self_ip.octets();
    });
    reapply_upstream();
}

/// 用已记录的 DHCP 参数重算上游地址（网页改上游模式后调用）。
pub fn reapply_upstream() {
    let (mode, dhcp_dns, gateway, self_ip) = with_state(|s| {
        (
            s.upstream_mode,
            s.dhcp_dns,
            s.gateway,
            Ipv4Addr::from(s.local_ip),
        )
    });
    apply_mode(mode, dhcp_dns, gateway, self_ip);
}

fn apply_mode(
    mode: UpstreamMode,
    dhcp_dns: Option<Ipv4Addr>,
    gateway: Option<Ipv4Addr>,
    self_ip: Ipv4Addr,
) {
    with_state(|s| match mode {
        UpstreamMode::Custom => {
            s.upstream_dns = s.upstream_saved;
            s.upstream_source = String::from("custom");
        }
        UpstreamMode::Router => {
            if let Some(dns) = dhcp_dns {
                if usable_resolver(dns) && dns != self_ip {
                    s.upstream_dns = dns;
                    s.upstream_source = String::from("router (dhcp)");
                    return;
                }
            }
            if let Some(gw) = gateway {
                if usable_resolver(gw) && gw != self_ip {
                    s.upstream_dns = gw;
                    s.upstream_source = String::from("router (gateway)");
                    return;
                }
            }
            s.upstream_dns = DEFAULT_UPSTREAM;
            s.upstream_source = String::from("built-in");
        }
        UpstreamMode::Builtin => {
            s.upstream_dns = DEFAULT_UPSTREAM;
            s.upstream_source = String::from("built-in");
        }
    });
}

/// 当前生效的上游 DNS。
pub fn upstream_dns() -> Ipv4Addr {
    with_state(|s| s.upstream_dns)
}

/// 设置自定义上游。
pub fn set_upstream_custom(ip: Ipv4Addr) -> bool {
    if !usable_resolver(ip) {
        return false;
    }
    if with_state(|s| Ipv4Addr::from(s.local_ip) == ip) {
        return false;
    }
    with_state(|s| {
        s.upstream_mode = UpstreamMode::Custom;
        s.upstream_saved = ip;
    });
    let contents = format!("{ip}\n");
    let _ = storage::write_file("/upstream.cfg", contents.as_bytes());
    true
}

/// 设置上游为路由器 DNS。
pub fn set_upstream_router() {
    with_state(|s| s.upstream_mode = UpstreamMode::Router);
    let _ = storage::write_file("/upstream.cfg", b"router\n");
}

/// 恢复默认上游（Quad9）。
pub fn reset_upstream() {
    with_state(|s| {
        s.upstream_mode = UpstreamMode::Builtin;
        s.upstream_dns = DEFAULT_UPSTREAM;
        s.upstream_source = String::from("built-in");
    });
    let _ = storage::remove_file("/upstream.cfg");
}

// ---------- JSON ----------

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

fn format_mac(mac: &[u8; 6]) -> String {
    format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    )
}

/// 拼出 `/stats.json` 响应正文。
pub fn stats_json(stats: &StatsSnapshot) -> String {
    let ip = Ipv4Addr::from(stats.ip);
    let up = stats.uptime_secs;
    let uptime = format!(
        "{}d {}h {}m",
        up / 86400,
        (up % 86400) / 3600,
        (up % 3600) / 60
    );
    let defcreds = crate::secrets::WEB_PASS == "CHANGE_ME_WEB_PASSWORD"
        || crate::secrets::OTA_PASS == "CHANGE_ME_OTA_PASSWORD";
    let mut j = String::with_capacity(512);
    let _ = write!(
        j,
        "{{\"ip\":\"{}\",\"blocked\":{},\"allowed\":{},\"domains\":{},\"rssi\":{},\"temp\":{:.1},\"heap\":{},\"uptime\":\"{}\",\"dns\":\"{}\",\"dnsSource\":\"{}\",\"upurl\":\"{}\",\"upiv\":{},\"upstat\":\"{}\",\"blocking\":{},\"resumeIn\":{},\"defcreds\":{},\"clients\":[",
        ip,
        stats.blocked,
        stats.allowed,
        crate::blocklist::num_hashes(),
        stats.rssi,
        temp_celsius(stats.temp_deci_c),
        stats.heap_free,
        uptime,
        stats.dns,
        json_escape(&stats.dns_source),
        json_escape(&stats.upurl),
        stats.upiv,
        json_escape(&stats.upstat),
        stats.blocking,
        if stats.blocking { 0 } else { resume_in_secs() },
        defcreds
    );
    for (i, c) in stats.clients.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let _ = write!(
            j,
            "{{\"ip\":\"{}\",\"mac\":\"{}\",\"blocked\":{},\"allowed\":{},\"banned\":{}}}",
            Ipv4Addr::from(c.ip),
            format_mac(&c.mac),
            c.blocked,
            c.allowed,
            c.banned
        );
    }
    j.push_str("],\"custom\":[");
    for (i, domain) in stats.custom.iter().enumerate() {
        if i > 0 {
            j.push(',');
        }
        let _ = write!(j, "\"{}\"", json_escape(domain));
    }
    j.push_str("]}");
    j
}

/// 解析 IPv4 文本为 `u32`。
pub fn parse_ipv4(text: &str) -> Option<u32> {
    Ipv4Addr::from_str(text.trim()).ok().map(u32::from)
}

/// 从 `[u8;4]` 得到 `Ipv4Addr`。
pub fn ip_from_octets(octets: [u8; 4]) -> Ipv4Addr {
    Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3])
}
