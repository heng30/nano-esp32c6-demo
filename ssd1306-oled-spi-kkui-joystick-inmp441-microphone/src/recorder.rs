//! 录音：INMP441（I2S RX）→ 卡上 `/REC/RECnnnn.WAV`，16 bit 单声道 16 kHz。
//!
//! 录与放共用 I2S0（见 [`crate::audio`]），所以开录前先让播放任务把实例还回来：
//! 置停止、等 [`crate::audio::tx_alive`] 落到假，再建 RX。

use core::sync::atomic::{AtomicBool, Ordering};

use defmt::{info, warn};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Timer};
use esp_hal::{
    dma_rx_stream_buffer,
    i2s::master::{Channels, DataFormat, UnitConfig},
    time::Rate,
};
use static_cell::StaticCell;

use crate::{audio, card, player, shared::Shared};

/// 采样率（Hz）。
pub const SAMPLE_RATE: u32 = 16_000;
/// 一秒写进 WAV 的字节数（单声道 16 bit）。
const BYTES_PER_S: u32 = SAMPLE_RATE * 2;
/// 轮询 DMA 的间隔：5 ms 一轮，环形缓冲稍有积压就立刻搬走。
const POLL_MS: u64 = 5;
/// 一次往卡上写多少字节（128 ms 音频）。写大块能把 SD 卡偶发的写停顿（几十上百毫秒）
/// 摊进更少的 FAT/CMD 事务里，块数越少卡内部擦写调度的影响越小。
const WRITE_CHUNK: usize = 4096;
/// 一次从 DMA 里倒出来多少字节。
const POP_CHUNK: usize = 8192;
/// DMA 环形缓冲：约 250 ms 音频，卡停顿半秒以内都不会丢样本。
const RING: usize = 32 * 1024;
/// 标准 PCM WAV 头长度。
const HEADER_LEN: u32 = 44;
/// 等播放端交出 I2S 的最长时间（收到 STOP 后播放端立刻停 DMA，这里留大余量炋住卡读停顿）。
const TAKEOVER_MS: u32 = 500;

/// 录音页读的实时状态。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// 是不是正在录。
    pub recording: bool,
    /// 已录时长（毫秒）。
    pub ms: u32,
    /// 峰值电平 0–100，掉下来带衰减。
    pub level: u16,
    /// 上一次录音出错（写卡失败、没有可用文件名）。
    pub error: bool,
}

impl Status {
    /// 空闲。
    const IDLE: Self = Self {
        recording: false,
        ms: 0,
        level: 0,
        error: false,
    };
}

/// 录音状态。
static STATUS: Shared<Status> = Shared::new(Status::IDLE);
/// DMA 倒出来的中转缓冲。放静态区——异步任务里的 8 KB 局部数组会整个落进主任务栈。
static RAW: StaticCell<[u8; POP_CHUNK]> = StaticCell::new();
/// 写卡缓冲，同样放静态区。
static OUT: StaticCell<[u8; WRITE_CHUNK]> = StaticCell::new();
/// 开 / 停指令；值只在切换瞬间有意义。
static CMD: Signal<CriticalSectionRawMutex, bool> = Signal::new();
/// 停止标志：录音循环每轮检查一次。
static STOP: AtomicBool = AtomicBool::new(false);

/// 当前状态。
pub fn status() -> Status {
    STATUS.with(|status| *status)
}

/// 开始录一段。
pub fn start() {
    STOP.store(false, Ordering::Relaxed);
    CMD.signal(true);
}

/// 是不是正在录（播放端靠它避开 I2S）。
pub fn busy() -> bool {
    STATUS.with(|status| status.recording)
}

/// 结束当前这段并落盘。
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
}

/// 录音任务：等指令、录、收尾、再等。
pub async fn run() -> ! {
    // DMA 环形缓冲只建一次：`dma_rx_stream_buffer!` 背后的 `ConstStaticCell` 只能 take 一次，
    // 每段录音结束后由 `record_once` 还回来复用
    let buffer = dma_rx_stream_buffer!(RING, 2048);
    let mut buffer = Some(buffer);
    let raw = RAW.init([0u8; POP_CHUNK]);
    let out = OUT.init([0u8; WRITE_CHUNK]);
    loop {
        if !CMD.wait().await {
            continue;
        }
        let taken = buffer.take().expect("rx buffer missing");
        buffer = Some(record_once(taken, &mut *raw, &mut *out).await);
        // 保留 ms 与 error 让页面把结果写出来，只把「正在录」与电平清掉
        STATUS.with(|status| {
            status.recording = false;
            status.level = 0;
        });
        Timer::after(Duration::from_millis(200)).await;
    }
}

/// 录一段，出错也照常返回；返回 DMA 缓冲给下一段用。
async fn record_once(
    buffer: esp_hal::dma::DmaRxStreamBuf,
    raw: &mut [u8; POP_CHUNK],
    out: &mut [u8; WRITE_CHUNK],
) -> esp_hal::dma::DmaRxStreamBuf {
    STOP.store(false, Ordering::Relaxed);
    // 播放端占着 I2S 时不能建 RX：先让它收尾，实例丢掉后引脚才归我们
    player::stop();
    let mut waited = 0;
    while audio::tx_alive() {
        if waited >= TAKEOVER_MS {
            warn!("i2s still busy, recording aborted");
            STATUS.with(|status| status.error = true);
            return buffer;
        }
        Timer::after(Duration::from_millis(10)).await;
        waited += 10;
    }

    let name = match card::next_recording_name() {
        Ok(name) => name,
        Err(reason) => {
            warn!("recording name: {}", reason);
            STATUS.with(|status| status.error = true);
            return buffer;
        }
    };
    let Ok(file) = card::create_recording(name) else {
        warn!("recording file: create failed");
        STATUS.with(|status| status.error = true);
        return buffer;
    };
    let mut header = [0u8; HEADER_LEN as usize];
    wav_header(0, &mut header);
    if card::write(&file, &header).is_err() {
        warn!("recording file: header write failed");
        let _ = card::close(file);
        STATUS.with(|status| status.error = true);
        return buffer;
    }
    info!(
        "recording started: {}",
        card::Name::from_short(&name).as_str()
    );

    STATUS.with(|status| *status = Status::IDLE);

    let config = UnitConfig::new_tdm_philips()
        .with_sample_rate(Rate::from_hz(SAMPLE_RATE))
        .with_channels(Channels::STEREO)
        .with_data_format(DataFormat::Data32Channel32);
    let mut rx = audio::open_rx(crate::player::i2s_config());
    if rx.apply_config(&config).is_err() {
        warn!("i2s rx apply_config failed");
    }
    let (written, ok, buffer) = match rx.read(buffer) {
        Ok(transfer) => stream_to_file(transfer, &file, raw, out).await,
        Err((_error, _rx, buffer)) => {
            warn!("i2s rx start failed");
            (0, false, buffer)
        }
    };

    // 收尾：把真正的长度写回头部，再关文件（目录项与簇链在这里落盘）
    wav_header(written * 2, &mut header);
    let rewritten = card::seek(&file, 0).and_then(|()| card::write(&file, &header));
    if rewritten.is_err() || card::close(file).is_err() {
        warn!("recording file: finalize failed");
        STATUS.with(|status| status.error = true);
        return buffer;
    }
    info!(
        "recording saved: {} ({} bytes)",
        card::Name::from_short(&name).as_str(),
        written * 2
    );
    if !ok {
        STATUS.with(|status| status.error = true);
    }
    buffer
}

/// 一直抽 DMA 数据往卡上写，直到收到停止；返回写进去的样本数、是否正常收尾与 DMA 缓冲。
async fn stream_to_file(
    mut transfer: esp_hal::i2s::master::I2sRxDmaTransfer<
        'static,
        esp_hal::Async,
        esp_hal::dma::DmaRxStreamBuf,
    >,
    file: &card::File,
    raw: &mut [u8; POP_CHUNK],
    out: &mut [u8; WRITE_CHUNK],
) -> (u32, bool, esp_hal::dma::DmaRxStreamBuf) {
    // `raw` 开头这些字节是上一轮没凑满一帧的尾巴
    let mut carry = 0usize;
    let mut out_len = 0usize;
    let mut written = 0u32;
    let mut level = 0u16;
    let mut ok = true;
    let mut polls = 0u32;
    STATUS.with(|status| {
        *status = Status {
            recording: true,
            ..Status::IDLE
        }
    });

    loop {
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        Timer::after(Duration::from_millis(POLL_MS)).await;

        let mut peak = 0u16;
        while transfer.available_bytes() > 0 {
            let n = transfer.pop(&mut raw[carry..]) + carry;
            // 一帧 = 左右两个 32 bit 槽，共 8 字节；凑不满的尾巴留到下一轮
            if n < 8 {
                carry = n;
                break;
            }
            // 麦的 L/R 接地只往左槽送数据，右槽是空的，必须整槽丢掉，
            // 否则每两个样本夹一个 0，播出来就是 8 kHz 的脉冲串（滴滴声）
            let (frames, rest) = raw[..n].as_chunks::<8>();
            for frame in frames.iter() {
                let sample = (i16::from_le_bytes([frame[2], frame[3]])) as i32;
                peak = peak.max(sample.unsigned_abs().min(i16::MAX as u32) as u16);
                out[out_len..out_len + 2].copy_from_slice(&(sample as i16).to_le_bytes());
                out_len += 2;
                if out_len == WRITE_CHUNK {
                    if card::write(file, &out[..]).is_err() {
                        warn!("recording write failed");
                        ok = false;
                        out_len = 0;
                        break;
                    }
                    written += (WRITE_CHUNK / 2) as u32;
                    out_len = 0;
                }
            }
            carry = rest.len();
            raw.copy_within(n - carry..n, 0);
            if !ok {
                break;
            }
        }
        if !ok {
            break;
        }

        // 电平：立刻跟上去，回落慢慢来，画面上不会闪
        let peak = (peak as u32 * 100 / 32768) as u16;
        level = peak.max(level * 3 / 4);
        // 状态每 5 拍（约 50 ms）刷一次：UI 一变就整帧重画，100 fps 全是浪费
        polls += 1;
        if polls % 5 != 0 {
            continue;
        }
        STATUS.with(|status| {
            *status = Status {
                recording: true,
                ms: written * 1000 / SAMPLE_RATE,
                level,
                error: false,
            }
        });
    }

    if out_len > 0 && card::write(file, &out[..out_len]).is_err() {
        warn!("recording write failed");
        ok = false;
    }
    written += (out_len / 2) as u32;
    // 停 DMA 并把缓冲要回来，下一段继续用
    let (_rx, buffer) = transfer.stop();
    (written, ok, buffer)
}

/// 写一份标准 44 字节 PCM 头；`data_len` 是 `data` 块的字节数。
fn wav_header(data_len: u32, out: &mut [u8; HEADER_LEN as usize]) {
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(36 + data_len).to_le_bytes());
    out[8..12].copy_from_slice(b"WAVE");
    out[12..16].copy_from_slice(b"fmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    out[20..22].copy_from_slice(&1u16.to_le_bytes());
    out[22..24].copy_from_slice(&1u16.to_le_bytes());
    out[24..28].copy_from_slice(&SAMPLE_RATE.to_le_bytes());
    out[28..32].copy_from_slice(&BYTES_PER_S.to_le_bytes());
    out[32..34].copy_from_slice(&2u16.to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&data_len.to_le_bytes());
}
