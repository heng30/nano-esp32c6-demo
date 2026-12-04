//! NEC 链路：RMT 发一帧 38 kHz 载波的 NEC 码，再把回环收到的一帧解出来。
//!
//! 编解码在 `lib/ir-nec` 里（纯 `core`，可宿主机跑测试），这里只管 RMT 通道、
//! 预设键值和界面读的快照。界面拿 [`VIEW`] 画动画与十六进制文本。

use defmt::{info, warn};
use embassy_futures::{
    join::join,
    select::{Either, select},
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, with_timeout};
use esp_hal::{
    Async,
    gpio::{
        Level,
        interconnect::{PeripheralInput, PeripheralOutput},
    },
    rmt::{
        Channel, PulseCode, Rmt, Rx, RxChannelConfig, RxChannelCreator, Tx, TxChannelConfig,
        TxChannelCreator,
    },
    time::Rate,
};
use ir_nec::{Frame, Pulse, Span};
use kk_ui::Shared;

/// 一个预设键值。
pub struct Preset {
    /// 屏幕上显示的短标签。
    pub label: &'static str,
    /// 设备地址（标准 NEC 是 8 位）。
    pub address: u8,
    /// 按键码。
    pub command: u8,
}

/// 这台 car MP3 遥控器（21 键 NEC，地址都是 0x00）的全部按键。
///
/// 码值取自通行的 car MP3 遥控器码表；其中 `CH-` / `CH` / `PREV` / `NEXT` / `PLAY` /
/// `VOL+` / `EQ` / `3` / `4` 已在本机用 `nec heard` 实测确认，其余按键按同一张表填入。
pub const PRESETS: [Preset; 21] = [
    Preset {
        label: "CH-",
        address: 0x00,
        command: 0x45,
    },
    Preset {
        label: "CH",
        address: 0x00,
        command: 0x46,
    },
    Preset {
        label: "CH+",
        address: 0x00,
        command: 0x47,
    },
    Preset {
        label: "PREV",
        address: 0x00,
        command: 0x44,
    },
    Preset {
        label: "NEXT",
        address: 0x00,
        command: 0x40,
    },
    Preset {
        label: "PLAY",
        address: 0x00,
        command: 0x43,
    },
    Preset {
        label: "VOL-",
        address: 0x00,
        command: 0x07,
    },
    Preset {
        label: "VOL+",
        address: 0x00,
        command: 0x15,
    },
    Preset {
        label: "EQ",
        address: 0x00,
        command: 0x09,
    },
    Preset {
        label: "0",
        address: 0x00,
        command: 0x16,
    },
    Preset {
        label: "100+",
        address: 0x00,
        command: 0x19,
    },
    Preset {
        label: "200+",
        address: 0x00,
        command: 0x0D,
    },
    Preset {
        label: "1",
        address: 0x00,
        command: 0x0C,
    },
    Preset {
        label: "2",
        address: 0x00,
        command: 0x18,
    },
    Preset {
        label: "3",
        address: 0x00,
        command: 0x5E,
    },
    Preset {
        label: "4",
        address: 0x00,
        command: 0x08,
    },
    Preset {
        label: "5",
        address: 0x00,
        command: 0x1C,
    },
    Preset {
        label: "6",
        address: 0x00,
        command: 0x5A,
    },
    Preset {
        label: "7",
        address: 0x00,
        command: 0x42,
    },
    Preset {
        label: "8",
        address: 0x00,
        command: 0x52,
    },
    Preset {
        label: "9",
        address: 0x00,
        command: 0x4A,
    },
];

/// 按命令码查这台遥控器的键名；不认识的码返回 `"?"`。
pub fn label_of(command: u8) -> &'static str {
    match PRESETS.iter().find(|preset| preset.command == command) {
        Some(preset) => preset.label,
        None => "?",
    }
}

/// 接收缓冲区：2 块通道 RAM，96 个脉冲码（NEC 一帧 34 对 = 68 个码）。
const RX_CODES: usize = 96;
/// 电平段缓冲区：每个脉冲码两段。
const RX_SPANS: usize = RX_CODES * 2;
/// 一帧的脉冲对数。
const TX_CODES: usize = ir_nec::FRAME_PULSES;
/// 载波高电平宽度：单位是 `rmt_sclk`（80 MHz）周期、不是通道 tick，写进寄存器的值会 +1。
/// 38 kHz 一个周期 2105 个 `rmt_sclk`，按 1/3 占空比取高 702、低 1403。
const CARRIER_HIGH_SCLK: u16 = 701;
/// 载波低电平宽度（`rmt_sclk` 周期，寄存器值 +1）。
const CARRIER_LOW_SCLK: u16 = 1402;
/// 通道时钟分频：APB 80 MHz 分到 1 MHz，1 tick = 1 µs。
const RMT_DIV: u8 = 80;
/// 一帧结束后静默这么久就算收完（tick）。必须大于引导载波段 9000 µs：RMT 的空闲门限
/// 量的是「多久没有边沿」，9 ms 的引导载波是一整段平电平，门限小于它会在帧中间就截断。
const IDLE_US: u16 = 12_000;
/// 等回环接收的超时，超时当这一帧没收到。
const RX_TIMEOUT_MS: u64 = 300;

/// 链路阶段。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// 还没发过。
    Idle,
    /// 正在发，同时等回环。
    Active,
    /// 收发一致。
    Done,
    /// 没收到或内容对不上。
    Failed,
    /// 收到的是外来遥控器的一帧（自己没发）。
    External,
}

/// 界面每帧读的快照。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// 当前阶段。
    pub phase: Phase,
    /// 刚发出去的地址与命令。
    pub sent: (u8, u8),
    /// 回环收到的地址与命令；没解出来就是上一次的值。
    pub recv: (u8, u8),
}

impl View {
    /// 空闲快照。
    pub const fn idle() -> Self {
        Self {
            phase: Phase::Idle,
            sent: (0, 0),
            recv: (0, 0),
        }
    }
}

/// 界面读的链路快照。
pub static VIEW: Shared<View> = Shared::new(View::idle());

/// 发送请求：载荷是（地址, 命令）。
static CMD: Signal<CriticalSectionRawMutex, (u8, u8)> = Signal::new();

/// 请红外任务发一帧 NEC 码；界面按下确定键时调这个。
pub fn send(address: u8, command: u8) {
    CMD.signal((address, command));
}

/// 建一对异步 RMT 通道：0 号发（带载波调制），2 号收。
pub fn channels(
    rmt: esp_hal::peripherals::RMT<'static>,
    dat: impl PeripheralOutput<'static>,
    out: impl PeripheralInput<'static>,
) -> (Channel<'static, Async, Tx>, Channel<'static, Async, Rx>) {
    let rmt = Rmt::new(rmt, Rate::from_mhz(80))
        .expect("rmt clock")
        .into_async();
    info!("rmt clock {} Hz", rmt.frequency().as_hz());

    let tx_config = TxChannelConfig::default()
        .with_clk_divider(RMT_DIV)
        .with_idle_output(true)
        .with_idle_output_level(Level::Low)
        .with_carrier_modulation(true)
        .with_carrier_high(CARRIER_HIGH_SCLK)
        .with_carrier_low(CARRIER_LOW_SCLK)
        .with_carrier_level(Level::High)
        .with_memsize(1);
    let rx_config = RxChannelConfig::default()
        .with_clk_divider(RMT_DIV)
        .with_idle_threshold(IDLE_US)
        .with_memsize(2);

    let tx = rmt
        .channel0
        .configure_tx(&tx_config)
        .expect("ir tx channel")
        .with_pin(dat);
    let rx = rmt
        .channel2
        .configure_rx(&rx_config)
        .expect("ir rx channel")
        .with_pin(out);
    (tx, rx)
}

/// 红外任务：等一次发送请求，发一帧，再把回环收到的一帧解出来。
#[embassy_executor::task]
pub async fn worker(mut tx: Channel<'static, Async, Tx>, mut rx: Channel<'static, Async, Rx>) -> ! {
    let mut rx_buf = [PulseCode::default(); RX_CODES];
    let mut view = View::idle();

    // 固件自己验一遍编解码：RMT 配置或码表改坏时这里先报，不用等真收到才怀疑链路。
    for preset in &PRESETS {
        let frame = Frame {
            address: preset.address,
            command: preset.command,
        };
        if ir_nec::decode(&ir_nec::encode(frame.address, frame.command)) != Some(frame) {
            warn!("nec codec self-check failed on {}", preset.label);
        }
    }
    info!("nec codec self-check done");

    loop {
        // 接收一直挂着：没有边沿时 RMT 会按空闲门限自己结束（拿到 1 个空码），
        // 所以既能随时收下遥控器的帧，也不耽误自己的发送请求——`select` 抢到请求就把
        // 接收 future 丢掉，通道由 esp-hal 的 RxGuard 在 drop 时停掉。
        let request = match select(CMD.wait(), rx.receive(&mut rx_buf)).await {
            Either::First(request) => Some(request),
            Either::Second(Ok(count)) if count > 1 => {
                match decode_capture(&rx_buf[..count]) {
                    Some(recv) => {
                        view.phase = Phase::External;
                        view.recv = (recv.address, recv.command);
                        VIEW.set(view);
                        info!(
                            "nec heard {} addr={:02X} cmd={:02X}",
                            label_of(recv.command),
                            recv.address,
                            recv.command
                        );
                    }
                    // 按住键时的重复帧（9000 + 2250 µs，没有载荷）走这里。
                    None => info!("nec heard {} codes, not a NEC frame", count),
                }
                None
            }
            Either::Second(Ok(_)) => None,
            Either::Second(Err(err)) => {
                warn!("nec rx failed: {:?}", err);
                None
            }
        };
        let Some((address, command)) = request else {
            continue;
        };
        let sent = Frame { address, command };

        view.phase = Phase::Active;
        view.sent = (sent.address, sent.command);
        VIEW.set(view);
        info!("nec tx addr={:02X} cmd={:02X}", address, command);

        let mut codes = [PulseCode::default(); TX_CODES];
        for (slot, pulse) in codes.iter_mut().zip(ir_nec::encode(address, command)) {
            *slot = PulseCode::new(Level::High, pulse.mark_us, Level::Low, pulse.space_us);
        }

        // 先挂上接收再发：回环时自己的引导几乎立刻就会撞到接收头。
        let (transmitted, received) = join(
            tx.transmit(&codes),
            with_timeout(
                Duration::from_millis(RX_TIMEOUT_MS),
                rx.receive(&mut rx_buf),
            ),
        )
        .await;

        view.phase = Phase::Failed;
        if let Err(err) = transmitted {
            warn!("nec tx failed: {:?}", err);
            VIEW.set(view);
            continue;
        }
        let count = match received {
            Ok(Ok(count)) => count,
            Ok(Err(err)) => {
                warn!("nec rx failed: {:?}", err);
                VIEW.set(view);
                continue;
            }
            Err(_) => {
                warn!("nec rx timeout after {}ms", RX_TIMEOUT_MS);
                VIEW.set(view);
                continue;
            }
        };

        info!("nec rx {} codes", count);

        match decode_capture(&rx_buf[..count]) {
            Some(recv) => {
                view.recv = (recv.address, recv.command);
                if recv == sent {
                    view.phase = Phase::Done;
                    info!("nec ok addr={:02X} cmd={:02X}", recv.address, recv.command);
                } else {
                    warn!(
                        "nec mismatch addr={:02X} cmd={:02X}",
                        recv.address, recv.command
                    );
                }
            }
            // 最常见的原因：按键按住时遥控器发的是重复帧（9000 µs + 2250 µs，没有载荷）。
            None => warn!("nec frame decode failed"),
        }
        VIEW.set(view);
    }
}

/// 把一帧收到的 RMT 脉冲码解成 NEC 帧；结构或反码对不上返回 `None`。
fn decode_capture(codes: &[PulseCode]) -> Option<Frame> {
    let mut spans = [Span { high: false, us: 0 }; RX_SPANS];
    let span_count = spans_of(codes, &mut spans);
    let mut pulses = [Pulse::default(); TX_CODES];
    ir_nec::decode_spans(&spans[..span_count], &mut pulses)
}

/// 把 RMT 收到的脉冲码摊成「电平 + 宽度」段，返回写入的段数。
fn spans_of(codes: &[PulseCode], spans: &mut [Span]) -> usize {
    let mut len = 0;
    for code in codes {
        for (level, us) in [
            (code.level1(), code.length1()),
            (code.level2(), code.length2()),
        ] {
            if us == 0 || len == spans.len() {
                return len;
            }
            spans[len] = Span {
                high: level == Level::High,
                us,
            };
            len += 1;
        }
    }
    len
}
