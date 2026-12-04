//! 红外链路：RMT 发一帧 38 kHz 载波，再把回环收到的一帧解出来。
//!
//! 协议是自定义的脉冲距离编码（两端都是自家固件，不兼容通用遥控器）：引导
//! （8×UNIT 载波 + 8×UNIT 静默）之后，每 bit 是一位等宽载波加一段间隔，
//! 间隔短为 0、长为 1；载荷固定 8 字节 ASCII 文本（不足补 0）加 1 字节异或校验。
//! 收发都跑在 RMT 硬件上，界面读 [`VIEW`] 画动画与文本。

use core::sync::atomic::{AtomicU8, Ordering};

use defmt::{info, warn};
use embassy_futures::join::join;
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
use kk_ui::Shared;

/// 文本最大字节数，只发可打印 ASCII。
pub const TEXT_MAX: usize = 8;
/// 载荷长度：文本 + 1 字节异或校验。
const PAYLOAD: usize = TEXT_MAX + 1;
/// 一帧的 bit 数。
const BITS: usize = PAYLOAD * 8;
/// 发送缓冲区：引导 1 个码 + 每 bit 1 个码 + 结束码。
const TX_CODES: usize = BITS + 2;
/// 接收缓冲区：2 块通道 RAM（96 个码），够装整帧加发射前的空闲段。
const RX_CODES: usize = 96;
/// 一个短载波段或短间隔的宽度（tick）。
const UNIT_US: u16 = 1000;
/// 引导段宽度（tick）。
const LEAD_US: u16 = 8 * UNIT_US;
/// bit 1 的间隔宽度（tick）。
const ONE_US: u16 = 3 * UNIT_US;
/// 接收端认定引导的最小低电平宽度（tick）。
const LEAD_MIN_US: u16 = 4 * UNIT_US;
/// 比这还短的反向段当接收头的 AGC 毛刺，解码时并进相邻段（tick）。
const GLITCH_MIN_US: u16 = 300;
/// 接收端切分 0 / 1 的间隔门限（tick）。
const GAP_MIN_US: u16 = 2 * UNIT_US;
/// 一帧结束后静默这么久就算收完（tick）。
const IDLE_US: u16 = 25 * UNIT_US;
/// 等回环接收的超时，超时当这一帧没收到。
const RX_TIMEOUT_MS: u64 = 600;
/// 载波高电平宽度：单位是 `rmt_sclk`（80 MHz）周期、不是通道 tick，写进寄存器的值会 +1。
/// 38 kHz 一个周期 2105 个 `rmt_sclk`，按 1/3 占空比取高 702、低 1403。
const CARRIER_HIGH_SCLK: u16 = 701;
/// 载波低电平宽度（`rmt_sclk` 周期，寄存器值 +1）。
const CARRIER_LOW_SCLK: u16 = 1402;
/// 通道时钟分频：APB 80 MHz 分到 1 MHz，1 tick = 1 µs。
const RMT_DIV: u8 = 80;
/// 轮流发送的预设文本。
const PRESETS: [&str; 4] = ["HELLO", "ESP32C6", "IR LINK", "PING OK"];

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
}

/// 界面每帧读的快照。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct View {
    /// 当前阶段。
    pub phase: Phase,
    /// 刚发出去的文本，未用部分补 0。
    pub sent: [u8; TEXT_MAX],
    /// 回环收到的文本，未用部分补 0。
    pub recv: [u8; TEXT_MAX],
}

impl View {
    /// 空闲快照。
    pub const fn idle() -> Self {
        Self {
            phase: Phase::Idle,
            sent: [0; TEXT_MAX],
            recv: [0; TEXT_MAX],
        }
    }
}

/// 界面读的链路快照。
pub static VIEW: Shared<View> = Shared::new(View::idle());

/// 发送请求：值是 [`PRESETS`] 的下标。
static CMD: Signal<CriticalSectionRawMutex, u8> = Signal::new();

/// 下一次要发的预设下标。
static NEXT: AtomicU8 = AtomicU8::new(0);

/// 请红外任务发下一句预设文本；界面按下确定键时调这个。
pub fn send_next() {
    let index = NEXT.fetch_add(1, Ordering::Relaxed);
    CMD.signal(index % PRESETS.len() as u8);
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

    // 固件自己验一遍编解码：RMT 时钟分频改错时这里先报，不用等真收到才怀疑协议。
    let mut codes = [PulseCode::default(); TX_CODES];
    for text in PRESETS {
        let count = encode(text, &mut codes);
        if decode(&codes[..count]) != Some(padded(text)) {
            warn!("ir codec self-check failed on \"{}\"", text);
        }
    }
    info!("ir codec self-check done");

    loop {
        let text = PRESETS[CMD.wait().await as usize];
        let mut codes = [PulseCode::default(); TX_CODES];
        let count = encode(text, &mut codes);

        view.phase = Phase::Active;
        view.sent = padded(text);
        view.recv = [0; TEXT_MAX];
        VIEW.set(view);
        info!("ir tx \"{}\" {} codes", text, count);

        // 先挂上接收再发：回环时自己的引导几乎立刻就会撞到接收头。
        let (sent, received) = join(
            tx.transmit(&codes[..count]),
            with_timeout(
                Duration::from_millis(RX_TIMEOUT_MS),
                rx.receive(&mut rx_buf),
            ),
        )
        .await;

        view.phase = Phase::Failed;
        if let Err(err) = sent {
            warn!("ir tx failed: {:?}", err);
            VIEW.set(view);
            continue;
        }
        let count = match received {
            Ok(Ok(count)) => count,
            Ok(Err(err)) => {
                warn!("ir rx failed: {:?}", err);
                VIEW.set(view);
                continue;
            }
            Err(_) => {
                warn!("ir rx timeout after {}ms", RX_TIMEOUT_MS);
                VIEW.set(view);
                continue;
            }
        };
        info!(
            "ir rx {} codes, longest span {} ticks",
            count,
            longest_span(&rx_buf[..count])
        );
        match decode(&rx_buf[..count]) {
            Some(recv) => {
                view.recv = recv;
                if recv == view.sent {
                    view.phase = Phase::Done;
                    info!(
                        "ir ok \"{}\"",
                        core::str::from_utf8(trimmed(&recv)).unwrap_or("?")
                    );
                } else {
                    warn!("ir mismatch");
                }
            }
            None => warn!("ir frame decode failed"),
        }
        VIEW.set(view);
    }
}

/// 把一段 ASCII 文本编成一帧脉冲码，返回写入的码数。
///
/// 最后一个 bit 后面必须再给一个载波段：否则那条间隔会和帧尾的静默合并成一段，
/// 接收端拿到的最后一位永远是 1。
fn encode(text: &str, codes: &mut [PulseCode]) -> usize {
    let payload = with_checksum(text);

    codes[0] = PulseCode::new(Level::High, LEAD_US, Level::Low, LEAD_US);
    for bit in 0..BITS {
        let gap = if payload[bit / 8] & (0x80 >> (bit % 8)) != 0 {
            ONE_US
        } else {
            UNIT_US
        };
        codes[bit + 1] = PulseCode::new(Level::High, UNIT_US, Level::Low, gap);
    }
    codes[BITS + 1] = PulseCode::new(Level::High, UNIT_US, Level::Low, 0);
    BITS + 2
}

/// 从收到的脉冲码里解出一帧文本；结构或校验不对返回 `None`。
///
/// 载波段的极性不写死：接收头输出有载波时为低，但开机自检直接拿发射码表回解，
/// 那边有载波是高，所以极性由引导段自己的电平决定。
fn decode(codes: &[PulseCode]) -> Option<[u8; TEXT_MAX]> {
    let mut cursor = 0;
    // 先找那根长引导，它的电平就是「有载波」。
    let mark_level = loop {
        let (level, len, next) = span(codes, cursor)?;
        cursor = next;
        if len >= LEAD_MIN_US {
            break level;
        }
    };
    let gap_level = match mark_level {
        Level::Low => Level::High,
        Level::High => Level::Low,
    };
    // 引导后面那根长间隔，跳过之后按「载波 + 间隔」一对一对地取 bit。
    loop {
        let (level, _, next) = span(codes, cursor)?;
        cursor = next;
        if level == gap_level {
            break;
        }
    }

    let mut payload = [0u8; PAYLOAD];
    for bit in 0..BITS {
        let (mark, _, next) = span(codes, cursor)?;
        if mark != mark_level {
            return None;
        }
        let (gap_of, gap, next) = span(codes, next)?;
        if gap_of != gap_level {
            return None;
        }
        cursor = next;
        if gap >= GAP_MIN_US {
            payload[bit / 8] |= 0x80 >> (bit % 8);
        }
    }

    let checksum = payload[..TEXT_MAX].iter().fold(0u8, |acc, b| acc ^ b);
    if checksum != payload[TEXT_MAX] {
        return None;
    }
    let mut text = [0u8; TEXT_MAX];
    for (slot, byte) in text.iter_mut().zip(&payload[..TEXT_MAX]) {
        if *byte == 0 {
            break;
        }
        if !byte.is_ascii_graphic() && *byte != b' ' {
            return None;
        }
        *slot = *byte;
    }
    Some(text)
}

/// 读第 `index` 段，并把它后面夹的短毛刺并进来，返回（电平、总宽度、下一段的 index）。
///
/// 接收头的 AGC 在长载波段里会漏几十到两百微秒的反向毛刺；不并掉，后面每一段都会错相。
fn span(codes: &[PulseCode], mut index: usize) -> Option<(Level, u16, usize)> {
    let total = codes.len() * 2;
    if index >= total {
        return None;
    }
    let (level, mut len) = interval(codes, index);
    if len == 0 {
        return None;
    }
    index += 1;
    while index + 1 < total {
        let (glitch_level, glitch) = interval(codes, index);
        let (back_level, back) = interval(codes, index + 1);
        if glitch_level == level || glitch >= GLITCH_MIN_US || back_level != level || back == 0 {
            break;
        }
        len = len.saturating_add(glitch).saturating_add(back);
        index += 2;
    }
    Some((level, len, index))
}

/// 取第 `index` 个电平区间：每个脉冲码装两段。
fn interval(codes: &[PulseCode], index: usize) -> (Level, u16) {
    let code = codes[index / 2];
    if index.is_multiple_of(2) {
        (code.level1(), code.length1())
    } else {
        (code.level2(), code.length2())
    }
}

/// 收到的最长一段宽度，用来看 1 tick 是不是 1 µs（引导应接近 `LEAD_US`）。
fn longest_span(codes: &[PulseCode]) -> u16 {
    let mut longest = 0;
    for code in codes {
        for len in [code.length1(), code.length2()] {
            if len > longest {
                longest = len;
            }
        }
    }
    longest
}

/// 文本摊进定长缓冲区，未用部分补 0。
fn padded(text: &str) -> [u8; TEXT_MAX] {
    let mut bytes = [0u8; TEXT_MAX];
    let raw = text.as_bytes();
    let len = raw.len().min(TEXT_MAX);
    bytes[..len].copy_from_slice(&raw[..len]);
    bytes
}

/// 定长文本缓冲区裁到第一个 0。
fn trimmed(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    &bytes[..end]
}

/// 文本加一字节异或校验，凑成整帧载荷。
fn with_checksum(text: &str) -> [u8; PAYLOAD] {
    let mut payload = [0u8; PAYLOAD];
    payload[..TEXT_MAX].copy_from_slice(&padded(text));
    payload[TEXT_MAX] = payload[..TEXT_MAX].iter().fold(0u8, |acc, b| acc ^ b);
    payload
}
