//! 板端 ZigBee 协调器：panweave 的 sans-io 协议栈 + 串口当 802.15.4 媒介。
//!
//! 协议栈本身不知道 radio 在哪：它只吐出 [`MacAction`]，等我们把收到的帧、发送完成、
//! 能量检测结果喂回去。这里把「空中」换成 UART0（板载 CH343）—— 上位机 `zigbee-desktop`
//! 收到的帧会注入 panweave 的虚拟媒介，虚拟节点的帧再经串口送回来。
//!
//! 上电就建网（BDB 3.1 的 Network Formation），建好后自动开 180 s 的入网窗口。

use defmt::info;
use esp_hal::{Blocking, uart::Uart};
use panweave::{
    Coordinator, Event, Node,
    aps::Destination,
    endpoints,
    mac::radio::{RxMetadata, TxResult},
    mac::service::MacAction,
    runtime::StackEvent,
    security::cipher::SoftwareAes,
    storage::MemoryStorage,
    testkit::TestRng,
    types::time::Instant,
    types::{
        ClusterId, CommandId, DeviceId, Endpoint, ExtendedAddress, ProfileId, ShortAddress,
        TransactionSequence,
    },
    zcl::{Direction, Header},
};

use crate::{app, link::Link};

/// 本机 IEEE 地址（协调器固定用 0x0000 短地址）。
const LOCAL_IEEE: u64 = 0x00EE_0000_0000_0001;
/// 协议栈时间轴从 1 s 起算（panweave 用 0 表示"未设置"）。
const BOOT_MS: u64 = 1000;
/// 应用端点：协调器与 PC 侧节点都用 1 号端点。
const APP_ENDPOINT: Endpoint = Endpoint(1);
/// On/Off Light 的设备 ID（ZCL DTL §22）。
const ON_OFF_LIGHT: DeviceId = DeviceId(0x0100);
/// 计数器用的自定义 cluster（manufacturer-specific 段），对端按 cluster 认帧。
const COUNTER_CLUSTER: ClusterId = ClusterId(0xFC00);
/// 计数器帧的 cluster-specific 命令号。
const COUNTER_COMMAND: CommandId = CommandId(0x00);
/// 计数器发送间隔。
const COUNTER_INTERVAL_MS: u32 = 1_000;
/// 入网窗口时长（秒）。
const PERMIT_SECS: u8 = 180;
/// 刷新入网窗口的间隔：窗口本身 180 s，每 60 s 刷一次就等于常开。
const REOPEN_MS: u32 = 60_000;

/// 屏上那张 ZigBee 状态卡的快照。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// 变换计数器：变了才让 kk-ui 重画。
    pub seq: u32,
    /// 建网是否已经成功。
    pub formed: bool,
    /// PAN ID。
    pub pan: u16,
    /// 当前信道。
    pub channel: u8,
    /// 本机短地址。
    pub short: u16,
    /// 已授权的子设备数。
    pub kids: u8,
    /// 最近一个子设备的短地址。
    pub last: u16,
    /// 发出去的发帧数。
    pub tx: u16,
    /// 收回来的帧数。
    pub rx: u16,
    /// 已发出去的累积计数器。
    pub counter: u32,
}

impl View {
    /// 全零初值（`Shared` 要 const 构造）。
    pub const fn new() -> Self {
        Self {
            seq: 0,
            formed: false,
            pan: 0,
            channel: 0,
            short: 0,
            kids: 0,
            last: 0,
            tx: 0,
            rx: 0,
            counter: 0,
        }
    }
}

/// 协调器 + 串口媒介。
pub struct Zigbee<'d> {
    /// panweave 的协调器节点（NWK + APS + BDB + Trust Center）。
    node: Node<SoftwareAes, TestRng, MemoryStorage<64, 128>>,
    /// 串口链路。
    link: Link<'d>,
    /// 上次开入网窗口的时刻（毫秒）。
    opened_at: u32,
    /// 最近一拍的时刻（毫秒），`permit_join` 记窗口起点要用。
    now_ms: u32,
    /// 累积计数器：每发一帧加一。
    counter: u32,
    /// 下一次发计数器的时刻（毫秒）。
    next_send_ms: u32,
    /// 计数器的目的地：最近一个入网设备的短地址。
    target: Option<u16>,
}

impl<'d> Zigbee<'d> {
    /// 建网。`expect` 在这里可以接受：建网失败说明无线电/存储这一层根本起不来。
    pub fn new(uart: Uart<'d, Blocking>) -> Self {
        let mut node = Coordinator::new(ExtendedAddress(LOCAL_IEEE))
            .build::<SoftwareAes, _, _>(TestRng::seed(1), MemoryStorage::new());
        // 建网只是开 PAN；Trust Center 还得单独放行入网，否则设备关联上来也拿不到网络密钥
        // （对端表现是 JoinFailed(NoKey)）。
        node.stack.trust_center_policy_mut().allow_joins = true;
        // 计数器从 1 号端点的 On/Off Light 发出去（对端只要存在端点就能收回 ZCL 帧）。
        // 用 `add_endpoint_with` 就地填节点自己的表：`on_off_light()` 会在调用者栈上再造一份
        // 端点集群表，叠在本来就大的 `Node` 上会把主任务栈撑爆（现象是开机即重启、屏无反应）。
        // 端点注册失败只影响计数器，不该让协调器起不来。
        match node.add_endpoint_with(APP_ENDPOINT, ProfileId::HOME_AUTOMATION, |endpoint| {
            endpoints::device_into(endpoint, ON_OFF_LIGHT, &[], &[], false)
        }) {
            Ok(()) => info!("counter endpoint ready"),
            Err(_) => info!("counter endpoint rejected"),
        }
        node.form_network().expect("form network");
        info!("zigbee coordinator forming network");
        Self {
            node,
            link: Link::new(uart),
            opened_at: 0,
            now_ms: 0,
            counter: 0,
            next_send_ms: 0,
            target: None,
        }
    }

    /// 走一拍：推进协议栈、执行它的 radio 动作、收发串口帧。
    pub fn step(&mut self, now_ms: u32) {
        self.now_ms = now_ms;
        let now = Instant::from_millis(BOOT_MS + now_ms as u64);
        self.node.poll(now);
        self.run_actions();
        self.pump_link();
        self.drain_events(now_ms);
        self.tick_counter(now_ms);
    }

    fn run_actions(&mut self) {
        while let Some(action) = self.node.next_radio_action() {
            match action {
                MacAction::Transmit { frame, .. } => {
                    self.link.send_frame(&frame);
                    self.bump(|view| view.tx = view.tx.wrapping_add(1));
                    // 串口这一层没有硬件 ack-wait，完成结果只是"帧已交给媒介"。
                    self.node.on_tx_complete(Ok(TxResult::default()));
                }
                MacAction::SetChannel { channel, .. } => {
                    self.link.send_channel(channel.raw());
                    self.bump(|view| view.channel = channel.raw());
                }
                // 没有射频可以量能量：一律报"信道空闲"，建网就落在主信道列表的第一个。
                MacAction::EnergyDetect { .. } => self.node.on_energy_result(0),
                MacAction::Configure(_) | MacAction::SetPending { .. } => {}
            }
        }
    }

    fn pump_link(&mut self) {
        let mut buf = [0u8; 125];
        while let Some(len) = self.link.take_frame(&mut buf) {
            self.bump(|view| view.rx = view.rx.wrapping_add(1));
            self.node.on_radio_frame(
                &buf[..len],
                RxMetadata {
                    lqi: 200,
                    rssi_dbm: -40,
                    ..RxMetadata::default()
                },
            );
        }
    }

    fn drain_events(&mut self, now_ms: u32) {
        while let Some(event) = self.node.next_event() {
            match &event {
                Event::Stack(StackEvent::NetworkFormed { pan_id, .. }) => {
                    info!("network formed pan=0x{:04X}", pan_id.0);
                    self.permit_join();
                    self.opened_at = now_ms;
                    let pan = pan_id.0;
                    let short = self.node.stack.short_address().0;
                    self.bump(move |view| {
                        view.formed = true;
                        view.pan = pan;
                        view.short = short;
                    });
                }
                Event::Stack(StackEvent::DeviceAuthorized { short, .. }) => {
                    info!("device authorized addr=0x{:04X}", short.0);
                    self.target = Some(short.0);
                    self.bump(|view| {
                        view.kids = view.kids.saturating_add(1);
                        view.last = short.0;
                    });
                }
                Event::Stack(StackEvent::DeviceAnnounce { short, .. }) => {
                    info!("device announce addr=0x{:04X}", short.0);
                    self.target = Some(short.0);
                    self.bump(|view| view.last = short.0);
                }
                _ => {}
            }
        }
        // 每 60 s 刷一次入网窗口，避免上位机赶上窗口关闭。
        if now_ms.wrapping_sub(self.opened_at) >= REOPEN_MS && app::VIEW.get().formed {
            self.permit_join();
            info!("refreshed the join window");
        }
    }

    /// 每秒给最近入网的那个设备发一帧累积计数器。
    fn tick_counter(&mut self, now_ms: u32) {
        if now_ms.wrapping_sub(self.next_send_ms) < COUNTER_INTERVAL_MS {
            return;
        }
        self.next_send_ms = now_ms;
        let Some(address) = self.target else {
            return;
        };
        self.counter = self.counter.wrapping_add(1);
        let counter = self.counter;
        let header = Header::cluster_specific(
            TransactionSequence(counter as u8),
            COUNTER_COMMAND,
            Direction::ToClient,
        );
        let result = self.node.stack.zcl_send(
            Destination::Short {
                address: ShortAddress(address),
                endpoint: APP_ENDPOINT,
            },
            ProfileId::HOME_AUTOMATION,
            COUNTER_CLUSTER,
            APP_ENDPOINT,
            &header,
            &counter.to_le_bytes(),
        );
        match result {
            Ok(()) => self.bump(move |view| view.counter = counter),
            Err(_) => info!("counter send failed"),
        }
    }

    /// 开入网窗口。
    ///
    /// 直接写 NIB 的 `permit_joining`（再广播给路由器），而不是走 BDB 的 `open_network()`：
    /// 后者的 commissioning procedure 忙时会返回 `Node(Busy)` 且**不延长窗口**，重复调用等于没刷，
    /// 上位机晚一点起就会吃到 `JoinFailed(NotPermitted)`。
    fn permit_join(&mut self) {
        match self.node.stack.permit_join_network(PERMIT_SECS) {
            Ok(()) => self.opened_at = self.now_ms,
            // `NwkStatus` 没有 defmt 表示，只报一句失败。
            Err(_) => info!("permit join failed"),
        }
    }

    /// 改一个字段就让 `seq` 加一，屏上那张卡片才知道要重画。
    fn bump(&mut self, edit: impl FnOnce(&mut View)) {
        let mut view = app::VIEW.get();
        edit(&mut view);
        view.seq = view.seq.wrapping_add(1);
        app::VIEW.set(view);
    }
}
