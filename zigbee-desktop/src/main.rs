//! ZigBee 上位机：板子当 PAN 协调器，PC 侧再跑虚拟路由器与端节点。
//!
//! 板子的 802.15.4 射频比不了真机（C6 只有一块，且 `esp-radio` 的 802.15.4 与 WiFi 互斥），
//! 所以这里把 **UART0（板载 CH343）串口当成空气**：板子的协议栈跑在真实时间上，帧经串口送到本进程，
//! 再注入 `panweave` 的虚拟媒介，虚拟节点之间的帧则由媒介直接投递。三条链路都跑同一套
//! panweave 协议栈（NWK/APS/ZCL），星型与网状的区别只在虚拟媒介里挡不挡「端节点 ↔ 协调器」这条直连。
//!
//! ```text
//! 板子(协调器) <--CH343 / UART0--> 本进程 <--VirtualMedium--> 虚拟路由器 / 虚拟端节点
//! ```

mod link;

use std::time::Instant as StdInstant;

use clap::{Parser, ValueEnum};
use panweave::mac::radio::{RxMetadata, TxResult};
use panweave::mac::service::MacAction;
use panweave::runtime::StackEvent;
use panweave::security::cipher::SoftwareAes;
use panweave::storage::MemoryStorage;
use panweave::testkit::{TestRng, VirtualMedium};
use panweave::types::time::Instant;
use panweave::types::{Channel, ClusterId, CommandId, Endpoint, ExtendedAddress};
use panweave::{EndDevice, Event, Node, Router, endpoints};

/// 虚拟媒介里板子占的槽位；虚拟节点依次占 1、2……
const BOARD_RADIO: usize = 0;
/// PC 侧节点的 IEEE 地址前缀；低 16 位按启动时刻派生，见 `node_ieee`。
const NODE_IEEE_BASE: u64 = 0x00EE_0000_0000_0000;
/// 主循环节拍。
const TICK_MS: u64 = 1;
/// 板子发计数器用的端点与 cluster（与固件 `zigbee.rs` 必须一致）。
const APP_ENDPOINT: Endpoint = Endpoint(1);
const COUNTER_CLUSTER: ClusterId = ClusterId(0xFC00);
const COUNTER_COMMAND: CommandId = CommandId(0x00);

type N = Node<SoftwareAes, TestRng, MemoryStorage<64, 128>>;

#[derive(Parser)]
#[command(about = "ZigBee 上位机：板子当协调器，PC 侧跑虚拟路由器与端节点")]
struct Args {
    /// 板子的 CH343 串口设备，例如 /dev/ttyACM1；省略则自动找 1a86:55d3。
    #[arg(short, long)]
    serial: Option<String>,
    /// 串口波特率，必须与固件的 `UART_BAUD` 一致。
    #[arg(short, long, default_value_t = 2_000_000)]
    baud: u32,
    /// 拓扑：star = 端节点直连协调器；mesh = 先起路由器，再把端节点到协调器的直连挡掉。
    #[arg(short, long, value_enum, default_value_t = Topology::Mesh)]
    topology: Topology,
    /// 跑多少秒后退出。
    #[arg(long, default_value_t = 90)]
    seconds: u64,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug, ValueEnum)]
enum Topology {
    /// 星型：端节点一跳入网，全部帧都经过协调器。
    Star,
    /// 网状：路由器先入网，端节点只能经路由器两跳入网。
    #[default]
    Mesh,
}

/// 虚拟无线媒介 + 串口 + 板子的桥。
struct World {
    medium: VirtualMedium,
    link: link::Link,
    /// radio `i + 1` 的节点与它这轮新产生的事件。
    nodes: Vec<(N, Vec<Event>)>,
    /// 端节点是否已经开始 steering。
    end_steered: bool,
    /// 路由器是否已入网（只有网状拓扑用得上）。
    router_joined: bool,
}

impl World {
    fn attach(&mut self, node: N) -> usize {
        self.medium.add_radio();
        self.nodes.push((node, Vec::new()));
        self.nodes.len() - 1
    }

    /// 把一个 MAC 帧放进虚拟媒介；目标是板子的帧走串口。
    fn deliver(&mut self, from: usize, bytes: &[u8]) {
        let (_air, targets) = self.medium.transmit(from, bytes);
        for to in targets {
            if to == BOARD_RADIO {
                self.link.send_frame(bytes);
            } else if let Some((node, _)) = self.nodes.get_mut(to - 1) {
                node.on_radio_frame(
                    bytes,
                    RxMetadata {
                        lqi: 200,
                        rssi_dbm: -40,
                        ..RxMetadata::default()
                    },
                );
            }
        }
    }

    /// 把虚拟节点攒下的 `MacAction` 和串口收到的板子帧全部处理掉，直到不再有进展。
    fn settle(&mut self) {
        loop {
            let mut moved = false;
            for index in 0..self.nodes.len() {
                loop {
                    let Some(action) = self.nodes[index].0.next_radio_action() else {
                        break;
                    };
                    moved = true;
                    match action {
                        MacAction::Transmit { frame, .. } => {
                            let bytes = frame[..].to_vec();
                            self.deliver(index + 1, &bytes);
                            self.nodes[index].0.on_tx_complete(Ok(TxResult::default()));
                        }
                        MacAction::SetChannel { channel, .. } => {
                            self.medium.set_channel(index + 1, channel)
                        }
                        MacAction::EnergyDetect { .. } => self.nodes[index].0.on_energy_result(0),
                        MacAction::Configure(_) | MacAction::SetPending { .. } => {}
                    }
                }
            }
            self.pump_serial();
            for index in 0..self.nodes.len() {
                while let Some(event) = self.nodes[index].0.next_event() {
                    moved = true;
                    self.nodes[index].1.push(event);
                }
            }
            if !moved {
                break;
            }
        }
    }

    fn pump_serial(&mut self) {
        while let Some(channel) = self.link.take_channel() {
            let channel = Channel::new(channel).unwrap_or(Channel::DEFAULT_2_4GHZ);
            self.medium.set_channel(BOARD_RADIO, channel);
            println!("board switched to channel {channel}");
        }
        let mut buf = [0u8; link::MAX_PAYLOAD];
        while let Some(len) = self.link.take_frame(&mut buf) {
            let bytes = buf[..len].to_vec();
            self.deliver(BOARD_RADIO, &bytes);
        }
    }

    /// 打印并丢弃本轮事件；返回本轮是否看到路由器入网。
    fn report(&mut self, names: &[&str]) -> bool {
        let mut router_joined = false;
        for index in 0..self.nodes.len() {
            let events = std::mem::take(&mut self.nodes[index].1);
            for event in events {
                if index == 0 && matches!(event, Event::Stack(ref e) if is_joined(e)) {
                    router_joined = true;
                }
                match counter_of(&event) {
                    Some(value) => println!("[{}] counter {value}", names[index]),
                    None => println!("[{}] {event:?}", names[index]),
                }
            }
        }
        router_joined
    }
}

/// 板子每秒发的累积计数器：payload 是 ZCL 头之后的那 4 字节 LE 计数。
///
/// 自定义 cluster 在本端没有注册，panweave 会把 server→client 的帧当「响应」上报
/// （`ZclResponse`），所以两种事件都要认。
fn counter_of(event: &Event) -> Option<u32> {
    let frame = match event {
        Event::Stack(StackEvent::ZclCommand(frame))
        | Event::Stack(StackEvent::ZclResponse(frame)) => frame,
        _ => return None,
    };
    if frame.origin.cluster != COUNTER_CLUSTER || frame.origin.header.command != COUNTER_COMMAND {
        return None;
    }
    let bytes: [u8; 4] = frame.payload[..4].try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// `StackEvent::Joined` / `NetworkFormed` 都算入网。
fn is_joined(event: &panweave::runtime::StackEvent) -> bool {
    matches!(
        event,
        panweave::runtime::StackEvent::Joined { .. }
            | panweave::runtime::StackEvent::NetworkFormed { .. }
    )
}

fn main() -> std::process::ExitCode {
    let args = Args::parse();
    let Some(path) = args.serial.clone().or_else(autodetect) else {
        eprintln!("no CH343 serial port found; pass --serial /dev/ttyACM1");
        return std::process::ExitCode::FAILURE;
    };
    println!(
        "serial {path} @{} baud topology={:?}",
        args.baud, args.topology
    );
    let link = match link::Link::open(&path, args.baud) {
        Ok(link) => link,
        Err(err) => {
            eprintln!("open {path}: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };

    let mut world = World {
        medium: VirtualMedium::new(),
        link,
        nodes: Vec::new(),
        end_steered: false,
        router_joined: false,
    };
    // 槽位 0 留给板子，虚拟媒介里先占上。
    world.medium.add_radio();

    // 每次运行用不同的 IEEE 地址：协调器里还留着上一次同名设备的旧记录时，
    // 地址分配与密钥下发会按旧记录走到失效的短地址上，对端表现是反复 NoKey。
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() & 0xFFFF);
    let mesh = args.topology == Topology::Mesh;
    let names: Vec<&str> = if mesh {
        vec!["router", "end"]
    } else {
        vec!["end"]
    };

    let mut end = EndDevice::new(ExtendedAddress(node_ieee(seed, 3)))
        .build::<SoftwareAes, _, _>(TestRng::seed(3), MemoryStorage::new());
    add_light_endpoint(&mut end);
    // 节点下标 0 在网状里是路由器、在星型里是端节点；`report` 也按这个约定认路由器。
    let end_radio = if mesh {
        let mut router = Router::new(ExtendedAddress(node_ieee(seed, 2)))
            .build::<SoftwareAes, _, _>(TestRng::seed(2), MemoryStorage::new());
        add_light_endpoint(&mut router);
        // 路由器先入网；端节点等它上来了再 steer，否则无处可挂。
        router.steer().expect("steer");
        world.attach(router);
        world.attach(end) + 1
    } else {
        // 星型：端节点直接找网络，全部帧都经协调器一跳。
        let radio = world.attach(end) + 1;
        world.nodes[0].0.steer().expect("steer");
        world.end_steered = true;
        radio
    };
    let started = StdInstant::now();
    let deadline = std::time::Duration::from_secs(args.seconds);
    while started.elapsed() < deadline {
        let now = Instant::from_millis(1000 + started.elapsed().as_millis() as u64);
        for (node, _) in world.nodes.iter_mut() {
            node.poll(now);
        }
        world.settle();
        if world.report(&names) {
            world.router_joined = true;
        }

        // 网状：路由器入网后再把端节点支上去，并挡掉它到协调器的直连，逼出两跳。
        if mesh && world.router_joined && !world.end_steered {
            // permit-join 是按设备的：协调器开了窗口不代表路由器也开，端节点要挂在
            // 路由器上就得让路由自己也 open_network，否则对端报 NoKey。
            world.nodes[0].0.open_network().expect("router permit join");
            world.medium.block(BOARD_RADIO, end_radio);
            println!("blocked end<->coordinator, end device must join through the router");
            if let Some((end, _)) = world.nodes.get_mut(1) {
                end.steer().expect("steer");
            }
            world.end_steered = true;
        }

        std::thread::sleep(std::time::Duration::from_millis(TICK_MS));
    }

    println!(
        "frames on the virtual medium: {} (dropped {})",
        world.medium.frames_sent, world.medium.frames_dropped
    );
    for (index, (node, _)) in world.nodes.iter().enumerate() {
        println!(
            "[{}] short address 0x{:04X}",
            names[index],
            node.stack.short_address().0
        );
    }
    std::process::ExitCode::SUCCESS
}

/// 注册 1 号端点：没注册端点的设备收不到 ZCL 帧，板子的计数器会静默丢掉。
fn add_light_endpoint(node: &mut N) {
    let (descriptor, instance) = endpoints::on_off_light(APP_ENDPOINT).expect("light endpoint");
    node.add_endpoint(descriptor, instance)
        .expect("add endpoint");
}

/// 由启动时刻和角色偏移拼出 IEEE 地址，保证每次运行的节点都是「新设备」。
fn node_ieee(seed: u64, role: u64) -> u64 {
    NODE_IEEE_BASE | (seed << 8) | role
}

/// 找出板载 CH343（1a86:55d3）；找不到就退到第一个**不是**原生 USB-JTAG 的 USB 串口。
///
/// 303a:1001 是探针那条口，开着它只会把帧写进黑洞（probe-rs 通常还占着），必须跳过。
fn autodetect() -> Option<String> {
    const ESPRESSIF_JTAG: u16 = 0x303A;
    const CH343: u16 = 0x1A86;
    let mut fallback = None;
    for port in serialport::available_ports().unwrap_or_default() {
        if let serialport::SerialPortType::UsbPort(info) = port.port_type {
            if info.vid == CH343 {
                return Some(port.port_name);
            }
            if info.vid != ESPRESSIF_JTAG {
                fallback.get_or_insert(port.port_name);
            }
        }
    }
    fallback
}
