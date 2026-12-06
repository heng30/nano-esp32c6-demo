//! MQTT broker（`rumqttd` 嵌入）+ 终端看板（`rumqttc`）。
//!
//! 一个进程里起两件事：一个开两个 MQTT 3.1.1 端点的 broker（8080 明文 / 8181 TLS），
//! 一个订阅 `c6/#` 并把收到的消息按行打出来的终端客户端（默认走 TLS）。
//! 板端是 `ssd1306-oled-spi-kkui-mqtt`：它连 8181 的 TLS 端点，每 5 秒发
//! `c6/telemetry`，收到 `c6/inbox` 就显示在屏上。
//!
//! ```text
//! cargo run                        # broker + 看板（TLS）
//! cargo run -- --plain             # 看板走明文 8080
//! cargo run -- -p c6/inbox:hello   # 往板子的屏上塞一行字
//! ```

use std::{net::SocketAddr, time::Duration};

use clap::Parser;
use rumqttc::{AsyncClient, Event, MqttOptions, Packet, QoS, TlsConfiguration, Transport};
use rumqttd::{Broker, Config, TlsConfig};

/// broker 配置：v4.1 明文 8080、v4.2 TLS 8181，不开 WebSocket / console。
const BROKER_CONFIG: &str = include_str!("broker.toml");

/// 证书目录（开发用自签证书，随仓库提供；换机器/换网络要重新生成，见 `certs/gen-certs.sh`）。
const CERTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/certs");

/// 客户端信任的 CA，与 broker 用同一份。
const CA_PEM: &[u8] = include_bytes!("../certs/ca.crt");

#[derive(Parser)]
#[command(about = "MQTT broker + 终端看板，配合 ssd1306-oled-spi-kkui-mqtt")]
struct Args {
    /// 明文 broker 端口。
    #[arg(long, default_value_t = 8080)]
    port: u16,
    /// TLS broker 端口。
    #[arg(long, default_value_t = 8181)]
    tls_port: u16,
    /// 看板走明文连接（默认走 TLS）。
    #[arg(long)]
    plain: bool,
    /// 订阅的主题过滤器，可重复。
    #[arg(short, long, default_value = "c6/#")]
    topic: Vec<String>,
    /// 发布一条消息后退出，写法 `主题:载荷`，可重复。
    #[arg(short = 'p', long = "publish", value_name = "TOPIC:PAYLOAD")]
    publish: Vec<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();

    start_broker(args.port, args.tls_port)?;
    println!(
        "broker listening on 0.0.0.0:{} (plain) and 0.0.0.0:{} (tls)",
        args.port, args.tls_port
    );

    let (port, tls) = if args.plain {
        (args.port, false)
    } else {
        (args.tls_port, true)
    };
    // 客户端 id 带上进程号：同 id 的两个客户端会被 broker 踢掉旧的，看板会因此漏消息。
    let client_id = format!("mqtt-desktop-{}", std::process::id());
    let mut options = MqttOptions::new(client_id, "127.0.0.1", port);
    options.set_keep_alive(Duration::from_secs(5));
    if tls {
        options.set_transport(Transport::Tls(TlsConfiguration::Simple {
            ca: CA_PEM.to_vec(),
            alpn: None,
            client_auth: None,
        }));
    }
    let (client, mut eventloop) = AsyncClient::new(options, 16);

    loop {
        match eventloop.poll().await {
            Ok(Event::Incoming(Packet::ConnAck(_))) => {
                for topic in &args.topic {
                    client.subscribe(topic.clone(), QoS::AtMostOnce).await?;
                }
                if args.publish.is_empty() {
                    println!("subscribed {:?}, waiting for messages", args.topic);
                    continue;
                }
                for spec in &args.publish {
                    let Some((topic, payload)) = spec.split_once(':') else {
                        eprintln!("skip `{spec}`: expected TOPIC:PAYLOAD");
                        continue;
                    };
                    client
                        .publish(topic, QoS::AtMostOnce, false, payload)
                        .await?;
                    println!("-> {topic} {payload}");
                }
                // 发布请求只是排进客户端队列，必须继续 poll 才能写到 broker；给它半秒。
                let deadline = tokio::time::Instant::now() + Duration::from_millis(500);
                while tokio::time::Instant::now() < deadline {
                    let _ = tokio::time::timeout(Duration::from_millis(50), eventloop.poll()).await;
                }
                return Ok(());
            }
            Ok(Event::Incoming(Packet::Publish(message))) => {
                println!(
                    "[{}] {}",
                    message.topic,
                    String::from_utf8_lossy(&message.payload)
                );
            }
            Ok(_) => {}
            Err(error) => {
                eprintln!("link error: {error}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// 在后台线程里起 broker；`start()` 自己是阻塞的，它会为每个监听端口再开线程。
/// 两个 v4 端点的端口与 TLS 证书路径都在这里覆盖成运行时值。
fn start_broker(port: u16, tls_port: u16) -> Result<(), Box<dyn std::error::Error>> {
    let mut config: Config = toml::from_str(BROKER_CONFIG)?;
    if let Some(servers) = config.v4.as_mut() {
        for (key, settings) in servers.iter_mut() {
            match settings.tls.as_mut() {
                Some(TlsConfig::Rustls {
                    capath,
                    certpath,
                    keypath,
                }) => {
                    settings.listen = SocketAddr::from(([0, 0, 0, 0], tls_port));
                    *capath = Some(format!("{CERTS}/ca.crt"));
                    *certpath = format!("{CERTS}/server.crt");
                    *keypath = format!("{CERTS}/server.key");
                }
                Some(_) => eprintln!("skip `{key}`: only rustls TLS is supported"),
                None => settings.listen = SocketAddr::from(([0, 0, 0, 0], port)),
            }
        }
    }
    std::thread::Builder::new()
        .name("broker".to_owned())
        .spawn(move || {
            let mut broker = Broker::new(config);
            if let Err(error) = broker.start() {
                eprintln!("broker stopped: {error}");
            }
        })?;
    Ok(())
}
