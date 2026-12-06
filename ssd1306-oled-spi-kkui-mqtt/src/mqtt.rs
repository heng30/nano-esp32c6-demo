//! MQTT 客户端任务：WiFi 拿到地址后连 broker、订阅收件箱、周期发布遥测。
//!
//! 协议栈是 `minimq`（no_std、无 alloc、MQTT 3.1.1 干净会话）；传输是 `embassy_net` 的
//! `TcpSocket` 外包一层 `embedded-tls`（TLS 1.3，走 `embedded_io_async`，两者都是
//! `Read + Write + ErrorType`，所以 `minimq` 直接当普通字节流用）。
//! 断线、握手失败都退回 `run` 的重连循环，屏上状态由 `app::LINK` 反映。

use core::{fmt::Write, net::Ipv4Addr};

use defmt::{info, warn};
use embassy_futures::select::{Either, select};
use embassy_net::{IpAddress, IpEndpoint, Stack, tcp::TcpSocket};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use embedded_tls::{Aes128GcmSha256, TlsConfig, TlsConnection, TlsContext, UnsecureProvider};
use esp_hal::rng::Rng;
use heapless::String;
use minimq::{
    Buffers, ConfigBuilder, ConnectEvent, Io, Protocol, Publication, Session, TopicFilter,
};

use crate::app;

/// 上位机 broker 的 IPv4：`mqtt-desktop` 所在机器在 R3 网段的地址，换网络要改这里。
pub const BROKER_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 175, 161);
/// broker 的 TLS 端口，与 `mqtt-desktop --tls-port` 一致。
pub const BROKER_PORT: u16 = 8181;
/// TLS 的 SNI；证书链不校验，这个名字只用于握手报文。
const BROKER_NAME: &str = "c6-mqtt-broker";
/// MQTT 客户端标识，broker 用它区分会话。
const CLIENT_ID: &str = "c6-mqtt-client";
/// 心跳间隔（秒）；`minimq` 到点自己发 PINGREQ，超时算断线。
const KEEPALIVE_SECS: u16 = 30;
/// TCP 接收 / 发送缓冲。下行消息最长 32 字节，缓冲留足一个控制包。
const TCP_RX_BUF: usize = 512;
const TCP_TX_BUF: usize = 1024;
/// TLS 记录读缓冲：一条 TLS 记录最大 16640 字节，小于它会被截断。
const TLS_READ_BUF: usize = 16640;
/// TLS 记录写缓冲：够放一个握手记录。
const TLS_WRITE_BUF: usize = 4096;
/// `minimq` 的收 / 发包缓冲：rx 装一个入站控制包，tx 装 CONNECT/SUBSCRIBE/PUBLISH 的编码现场。
const MQTT_RX_BUF: usize = 512;
const MQTT_TX_BUF: usize = 1024;
/// TCP 建连与 TLS 握手的超时；之后交给 `minimq` 的 keepalive 兜底。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// 重连前的等待。
const RETRY_DELAY: Duration = Duration::from_secs(2);
/// 主循环节拍：按钮与遥测都按这个粒度检查。
const TICK: Duration = Duration::from_millis(500);
/// 遥测发布的间隔。
const TELEMETRY_INTERVAL: Duration = Duration::from_secs(5);

/// 会话失败原因，只用于日志。
type Failure = &'static str;

/// TLS 的随机源：摇杆占着 ADC1，`TrngSource` 拿不到，只能用芯片 RNG 外设。
/// esp-hal 只给它实现了 `RngCore`，`CryptoRng` 由这里担保（WiFi 起来后 radio 会给 RNG 喂熵）。
struct TlsRng(Rng);

impl rand_core::RngCore for TlsRng {
    fn next_u32(&mut self) -> u32 {
        self.0.random()
    }

    fn next_u64(&mut self) -> u64 {
        (u64::from(self.next_u32()) << 32) | u64::from(self.next_u32())
    }

    fn fill_bytes(&mut self, dest: &mut [u8]) {
        self.0.read(dest);
    }

    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
        self.0.read(dest);
        Ok(())
    }
}

impl rand_core::CryptoRng for TlsRng {}

/// 外层重连循环：WiFi 一有地址就尝试会话，断了隔 2 秒重来。
pub async fn run(stack: Stack<'static>, rng: Rng) -> ! {
    let mut probed = false;
    loop {
        stack.wait_config_up().await;
        if let Some(config) = stack.config_v4() {
            let ip = config.address.address().octets();
            app::LOCAL_IP.set(ip);
            info!("local ip {}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]);
        }
        match serve(stack, rng).await {
            Ok(()) => info!("mqtt session closed by peer"),
            Err(reason) => warn!("mqtt session failed: {}", reason),
        }
        app::LINK.set(app::Link::Down);
        if !probed {
            probed = true;
            probe_gateway(stack).await;
        }
        Timer::after(RETRY_DELAY).await;
    }
}

/// 首轮失败后探一下网关的 80 端口：立刻被拒（RST）说明板子的 TCP 出得去、只是同网段
/// 主机不通（多半是热点的客户端隔离）；同样超时则说明板子发的 TCP 根本没得到回应。
async fn probe_gateway(stack: Stack<'static>) {
    let Some(config) = stack.config_v4() else {
        return;
    };
    let Some(gateway) = config.gateway else {
        return;
    };
    let mut rx = [0u8; 64];
    let mut tx = [0u8; 64];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(Duration::from_secs(5)));
    match socket
        .connect(IpEndpoint::new(IpAddress::Ipv4(gateway), 80))
        .await
    {
        Ok(()) => info!("gateway probe: connected"),
        Err(error) => warn!("gateway probe: {:?}", defmt::Debug2Format(&error)),
    }
    socket.abort();
}

/// 一次完整的会话：TCP 建连 → TLS 握手 → MQTT 握手 → 订阅 → 收发循环。
async fn serve(stack: Stack<'static>, rng: Rng) -> Result<(), Failure> {
    let mut rx = [0u8; TCP_RX_BUF];
    let mut tx = [0u8; TCP_TX_BUF];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.set_timeout(Some(CONNECT_TIMEOUT));
    socket
        .connect(IpEndpoint::new(IpAddress::Ipv4(BROKER_IP), BROKER_PORT))
        .await
        .map_err(|error| {
            warn!("tcp connect: {:?}", defmt::Debug2Format(&error));
            "tcp connect failed"
        })?;
    // 建连之后不再让 TCP 层自己超时闭流：空闲是常态，会话存活由 keepalive 判断。
    socket.set_timeout(None);
    info!("tcp connected to broker");

    // shortcut: 不校验证书链（no_std 下没有可信时钟，链验证要 webpki + 时间），这层 TLS
    // 只保证链路加密；要防中间人得换掉 `UnsecureProvider`。
    let tls_config = TlsConfig::new().with_server_name(BROKER_NAME);
    let mut tls_read = [0u8; TLS_READ_BUF];
    let mut tls_write = [0u8; TLS_WRITE_BUF];
    let mut tls = TlsConnection::new(socket, &mut tls_read, &mut tls_write);
    match with_timeout(
        CONNECT_TIMEOUT,
        tls.open(TlsContext::new(
            &tls_config,
            UnsecureProvider::new::<Aes128GcmSha256>(TlsRng(rng)),
        )),
    )
    .await
    {
        Ok(Ok(())) => info!("tls handshake done"),
        Ok(Err(error)) => {
            warn!("tls handshake: {:?}", defmt::Debug2Format(&error));
            return Err("tls handshake failed");
        }
        Err(_) => return Err("tls handshake timed out"),
    }

    let mut mqtt_rx = [0u8; MQTT_RX_BUF];
    let mut mqtt_tx = [0u8; MQTT_TX_BUF];
    let mut session = Session::new(
        ConfigBuilder::new(Buffers::new(&mut mqtt_rx, &mut mqtt_tx))
            .client_id(CLIENT_ID)
            .map_err(|_| "client id too long")?
            .protocol(Protocol::V3_1_1 {
                clean_session: true,
            })
            .keepalive_interval(KEEPALIVE_SECS),
    );
    let mut connection = session
        .connect(tls)
        .await
        .map_err(|_| "mqtt handshake failed")?;
    if connection.connect_event() == ConnectEvent::Connected {
        connection
            .subscribe(&[TopicFilter::new(app::INBOX_TOPIC)], &[])
            .await
            .map_err(|_| "subscribe failed")?;
    }
    info!("mqtt up, subscribed `{}`", app::INBOX_TOPIC);
    app::LINK.set(app::Link::Up);

    let started = Instant::now();
    let mut next_telemetry = started + TELEMETRY_INTERVAL;
    let mut sent_buttons = app::BUTTONS.get();
    let mut sequence = 0u32;

    loop {
        match select(connection.poll(), Timer::after(TICK)).await {
            Either::First(Ok(Some(message))) => {
                let mut counts = app::COUNTS.get();
                counts[1] = counts[1].wrapping_add(1);
                app::COUNTS.set(counts);
                app::INBOX.set(app::Line::from_bytes(message.payload()));
                info!("<- `{}` {=[u8]}", message.topic(), message.payload());
            }
            Either::First(Ok(None)) => {}
            Either::First(Err(_)) => return Err("mqtt session lost"),
            Either::Second(()) => {
                let buttons = app::BUTTONS.get();
                if buttons != sent_buttons {
                    sent_buttons = buttons;
                    let mut payload: String<32> = String::new();
                    let _ = write!(payload, "counter={}", buttons);
                    publish(&mut connection, app::BUTTON_TOPIC, payload.as_str()).await?;
                    info!("-> `{}` {}", app::BUTTON_TOPIC, payload.as_str());
                }
                if Instant::now() >= next_telemetry {
                    next_telemetry = Instant::now() + TELEMETRY_INTERVAL;
                    sequence = sequence.wrapping_add(1);
                    let mut payload: String<48> = String::new();
                    let _ = write!(
                        payload,
                        "uptime={} seq={}",
                        started.elapsed().as_secs(),
                        sequence
                    );
                    publish(&mut connection, app::TELEMETRY_TOPIC, payload.as_str()).await?;
                }
            }
        }
    }
}

/// QoS 0 发布一条文本，成功后累加发布计数。
async fn publish<IO: Io>(
    connection: &mut minimq::Connection<'_, '_, IO>,
    topic: &str,
    payload: &str,
) -> Result<(), Failure> {
    let _ = connection
        .publish(Publication::text(topic, payload))
        .await
        .map_err(|_| "publish failed")?;
    let counts = app::COUNTS.get();
    app::COUNTS.set([counts[0].wrapping_add(1), counts[1]]);
    Ok(())
}
