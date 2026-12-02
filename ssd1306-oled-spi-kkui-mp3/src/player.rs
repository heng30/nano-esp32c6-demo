//! MP3 播放：从卡上流式读、ThreePM 定点解码、I2S 双缓冲送 MAX98357A。
//!
//! 双缓冲的道理和 `max-98357a-amp` 一样：一块在 DMA 里播的同时把下一块解出来，
//! 解码（几十毫秒）压在播放时间（几百毫秒）里，块与块之间才没有静音空档。

use core::sync::atomic::{AtomicBool, Ordering};

use defmt::{info, warn};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Timer};
use embedded_sdmmc::ShortFileName;
use esp_hal::{
    Async,
    dma::DmaTxBuf,
    i2s::master::{Channels, DataFormat, I2sTx, UnitConfig},
    time::Rate,
};
use threepm::easy_mode::EasyMode;

use crate::{
    card::{self, File, Name},
    shared::Shared,
};

/// 一块 DMA 缓冲的字节数：44.1 kHz 立体声下约 0.19 s。
pub const CHUNK: usize = 32 * 1024;
/// 一次从卡上读多少字节。
const READ: usize = 8 * 1024;
/// 喂给 ThreePM 的分片大小，与它内部 2048 字节的环缓冲对齐。
const FEED: usize = 512;
/// 一个 MP3 帧最多 1152 样本/声道 × 2 声道 × 2 字节。
const MAX_FRAME_BYTES: usize = 1152 * 2 * 2;
/// 单声道源复制成左右两路后的每帧上限。
const MAX_MONO_BYTES: usize = MAX_FRAME_BYTES * 2;
/// 递交 I2S 的一帧（左右各 16 bit）。
const OUT_FRAME_BYTES: u64 = 4;
/// I2S 构造时的采样率占位，真值在第一帧 MP3 头解出来后重配。
const INITIAL_RATE: u32 = 44_100;

/// 播放中的读数。
#[derive(Clone, Copy, PartialEq)]
pub struct Now {
    /// 当前曲目（切歌、上一首/下一首都以它为基准）。
    pub file: ShortFileName,
    /// 曲名。
    pub title: Name,
    /// 已播的源文件字节数（按递交 I2S 的 PCM 换算），进度按它近似（CBR 够用）。
    pub pos: u32,
    /// 文件大小（字节）。
    pub total: u32,
    /// 估算的总时长（毫秒），由首帧的比特率与文件大小算出。
    pub dur_ms: u32,
    /// 是否还在放。
    pub active: bool,
    /// 是否暂停。
    pub paused: bool,
}

impl Now {
    /// 没在放。
    pub const IDLE: Self = Self {
        file: ShortFileName::this_dir(),
        title: Name::EMPTY,
        pos: 0,
        total: 0,
        dur_ms: 0,
        active: false,
        paused: false,
    };

    /// 已播时长（毫秒），按已解字节比例分摊 [`Now::dur_ms`]。
    pub fn pos_ms(&self) -> u32 {
        if self.total == 0 || self.dur_ms == 0 {
            return 0;
        }
        (self.dur_ms as u64 * self.pos as u64 / self.total as u64) as u32
    }

    /// 本首已播比例，0–1000。
    pub fn progress(&self) -> u16 {
        if self.total == 0 {
            return 0;
        }
        ((self.pos as u64 * 1000) / self.total as u64).min(1000) as u16
    }
}

/// 播放读数，UI 每帧读它。
static NOW: Shared<Now> = Shared::new(Now::IDLE);
/// 播放指令：值被覆盖，永远只认最新一条。
static CMD: Signal<CriticalSectionRawMutex, ShortFileName> = Signal::new();
/// 停止标志：切歌或退出播放页时置位。
static STOP: AtomicBool = AtomicBool::new(false);
/// 暂停标志。
static PAUSED: AtomicBool = AtomicBool::new(false);
/// 播放模式：0 单曲、1 循环、2 随机；设置页的选择框直接改它。
pub static REPEAT: kk_ui::Shared<u16> = kk_ui::Shared::new(0);

/// 当前读数。
pub fn now() -> Now {
    NOW.with(|now| *now)
}

/// 让播放器去放这一首；正在放的那首立即被打断。
pub fn request(name: ShortFileName) {
    // `STOP` 的语义是「打断当前这首」，与后面跟着的 `CMD` 成对出现
    STOP.store(true, Ordering::Relaxed);
    PAUSED.store(false, Ordering::Relaxed);
    NOW.with(|now| {
        *now = Now {
            file: name,
            active: true,
            ..Now::IDLE
        }
    });
    CMD.signal(name);
}

/// 暂停 / 继续。
pub fn toggle_pause() {
    let paused = !PAUSED.load(Ordering::Relaxed);
    PAUSED.store(paused, Ordering::Relaxed);
    NOW.with(|now| now.paused = paused);
}

/// 切到当前目录的上一首（`delta < 0`）或下一首。
pub fn skip(delta: i8) {
    let file = NOW.with(|now| now.file);
    let next = if delta < 0 {
        card::prev_mp3(&file)
    } else {
        card::next_mp3(&file)
    };
    let Some(next) = next else {
        return;
    };
    // 先让当前这首退出：`play_once` 收到 STOP 就放手，新的一首在 `CMD` 里等着
    STOP.store(true, Ordering::Relaxed);
    CMD.signal(next);
}

/// 播放任务：等指令、播完、再等。
/// 卡读缓冲与解码输出缓冲：放静态区——异步播放任务里的 8 KB 局部数组会整个落进主任务栈。
static SOURCE: Shared<Source> = Shared::new(Source::new());
/// 一个 MP3 帧的 16 bit PCM。
static PCM: Shared<[i16; MAX_FRAME_BYTES / 2]> = Shared::new([0; MAX_FRAME_BYTES / 2]);

pub async fn run(
    mut tx: I2sTx<'static, Async>,
    playing: DmaTxBuf,
    spare: DmaTxBuf,
    seed: u32,
) -> ! {
    let mut seed = seed;
    let mut playing = playing;
    let mut spare = spare;
    let mut name = CMD.wait().await;
    loop {
        // 打断标志只对当前这首有效，进 `play_once` 前必须清掉，否则新歌一开口就退
        STOP.store(false, Ordering::Relaxed);
        // 上一轮末尾才到的换曲请求：以它为准
        if let Some(next) = CMD.try_take() {
            name = next;
        }
        (tx, playing, spare) = play_once(tx, playing, spare, name).await;

        // 放的是被打断的（列表里选了别的、或上一首/下一首）：接着放，不当作播完，
        // 也不要动 `NOW.active`——UI 靠它决定要不要退回列表页
        if let Some(next) = CMD.try_take() {
            info!("switching to: {}", Name::from_short(&next).as_str());
            name = next;
            continue;
        }
        info!("playback finished: {}", Name::from_short(&name).as_str());

        // 播完按设置接着放：单曲重放这首，随机换一首，其余顺播下一首
        let next = match REPEAT.get() {
            0 => Some(name),
            2 => {
                seed = xorshift(seed);
                card::random_mp3(seed, &name)
            }
            _ => card::next_mp3(&name),
        };
        match next {
            Some(next) => {
                NOW.with(|now| {
                    *now = Now {
                        file: next,
                        title: Name::from_short(&next),
                        active: true,
                        ..Now::IDLE
                    }
                });
                name = next;
            }
            None => {
                NOW.with(|now| now.active = false);
                name = CMD.wait().await;
            }
        }
    }
}

/// 一次从卡上读进来的数据。
struct Source {
    /// 读缓冲。
    buf: [u8; READ],
    /// 有效字节。
    len: usize,
    /// 下一次从这里读。
    pos: usize,
    /// 文件读完。
    eof: bool,
    /// 已喂给解码器的文件字节数，用于进度。
    fed: u32,
}

impl Source {
    /// 空缓冲，`eof` 等第一次读。
    const fn new() -> Self {
        Self {
            buf: [0; READ],
            len: 0,
            pos: 0,
            eof: false,
            fed: 0,
        }
    }

    /// 从文件补一次数据；返回是否读到新字节。
    fn refill(&mut self, file: &File) -> bool {
        if self.eof {
            return false;
        }
        match card::read(file, &mut self.buf) {
            Ok(0) => {
                self.eof = true;
                false
            }
            Ok(n) => {
                self.len = n;
                self.pos = 0;
                true
            }
            Err(reason) => {
                warn!("sd read failed: {}", reason);
                self.eof = true;
                false
            }
        }
    }

    /// 往下标兜里塞到上限；返回是否塞进去了。
    fn pump(&mut self, decoder: &mut EasyMode, file: &File) -> bool {
        let mut progress = false;
        while decoder.buffer_free() >= FEED {
            if self.pos >= self.len && !self.refill(file) {
                break;
            }
            let end = (self.pos + FEED).min(self.len);
            let n = decoder.add_data(&self.buf[self.pos..end]);
            if n == 0 {
                break;
            }
            self.pos += n;
            self.fed += n as u32;
            progress = true;
        }
        progress
    }
}

/// 把已递交的 PCM 字节换成已播的源文件字节写进 [`NOW`]。
///
/// 不能用 [`Source::fed`]（喂给解码器的量）：解码器认帧头前会预读一大段，
/// 单声道文件实测预读 10 秒，拿它做进度会让开播就显示 0:10。
fn set_pos(sent: u64, src_frame: u32, smp_frame: u32) {
    if smp_frame == 0 {
        return;
    }
    let frames = sent / OUT_FRAME_BYTES;
    let pos = frames * src_frame as u64 / smp_frame as u64;
    NOW.with(|now| now.pos = pos as u32);
}

/// 放一首；播完、卡住或收到停止标志就返回（连同两块缓冲）。
async fn play_once(
    tx: I2sTx<'static, Async>,
    mut playing: DmaTxBuf,
    mut spare: DmaTxBuf,
    name: ShortFileName,
) -> (I2sTx<'static, Async>, DmaTxBuf, DmaTxBuf) {
    let mut tx = tx;
    let title = Name::from_short(&name);
    let Ok(file) = card::open(name) else {
        warn!("open failed: {}", title.as_str());
        return (tx, playing, spare);
    };
    let total = card::size(&file);
    NOW.with(|now| {
        now.file = name;
        now.title = title;
        now.pos = 0;
        now.total = total;
        now.dur_ms = 0;
        now.paused = PAUSED.load(Ordering::Relaxed);
    });
    info!("playback started: {} ({} bytes)", title.as_str(), total);

    let mut decoder = EasyMode::new();
    SOURCE.with(|source| *source = Source::new());

    // 先喂到能解出帧头，再按真实采样率 / 声道数重配 I2S
    while !decoder.mp3_decode_ready() {
        let (progressed, eof) =
            SOURCE.with(|source| (source.pump(&mut decoder, &file), source.eof));
        if !progressed && eof && decoder.buffer_used() == 0 {
            warn!("no decodable frame");
            let _ = card::close(file);
            return (tx, playing, spare);
        }
        if STOP.load(Ordering::Relaxed) {
            let _ = card::close(file);
            return (tx, playing, spare);
        }
    }
    let mut mono = false;
    // 已递交 I2S 的 PCM 字节数，进度按它算
    let mut sent = 0u64;
    // 每帧的源字节数与每声道样本数，把已递交的 PCM 换回源字节用
    let mut src_frame = 0u32;
    let mut smp_frame = 0u32;
    if let Ok(frame) = decoder.mp3_info() {
        if frame.size > 0 && frame.outputSamps > 0 && frame.nChans > 0 {
            src_frame = frame.size as u32;
            smp_frame = (frame.outputSamps / frame.nChans) as u32;
        }
        mono = frame.nChans == 1;
        // 单声道源在 decode_chunk 里复制成左右两路，I2S 一律按立体声跑：
        // 配成 MONO 时数据仍按两路被消费，声音会快一倍
        let config = UnitConfig::new_tdm_philips()
            .with_sample_rate(Rate::from_hz(frame.samprate as u32))
            .with_channels(Channels::STEREO)
            .with_data_format(DataFormat::Data16Channel16);
        if tx.apply_config(&config).is_err() {
            warn!("i2s apply_config failed");
        }
        // 总时长用「每帧字节 / 每帧样本数」估，不猜 bitrate 的单位：CBR 准，VBR 有偏差
        let mut dur_ms = 0u32;
        if frame.size > 0 && frame.outputSamps > 0 && frame.nChans > 0 && frame.samprate > 0 {
            let frame_ms =
                frame.outputSamps as u64 * 1000 / (frame.nChans as u64 * frame.samprate as u64);
            dur_ms = (total as u64 / frame.size as u64 * frame_ms) as u32;
            NOW.with(|now| now.dur_ms = dur_ms);
        }
        info!(
            "mp3: {} Hz, {} ch, {} kbps, frame {} B / {} smp, dur {} ms",
            frame.samprate, frame.nChans, frame.bitrate, frame.size, frame.outputSamps, dur_ms
        );
        if mono {
            info!("mp3: mono source, duplicating into both channels");
        }
    }

    let Some(filled) = decode_chunk(&mut decoder, &file, &mut playing, mono) else {
        let _ = card::close(file);
        return (tx, playing, spare);
    };
    playing.set_length(filled);
    let mut transfer = match tx.write(playing) {
        Ok(transfer) => transfer,
        Err((_error, back, buf)) => {
            let _ = card::close(file);
            return (back, buf, spare);
        }
    };
    sent += filled as u64;
    set_pos(sent, src_frame, smp_frame);

    loop {
        // DMA 在播 playing，同时把下一块解进 spare
        let next = decode_chunk(&mut decoder, &file, &mut spare, mono);

        let (result, back, done) = transfer.wait_async().await;
        if result.is_err() {
            warn!("i2s dma failed");
        }
        tx = back;
        playing = done;

        // 暂停：当前块已经播完，不开下一块就是静音，DMA 不会重复最后一块
        while PAUSED.load(Ordering::Relaxed) && !STOP.load(Ordering::Relaxed) {
            Timer::after(Duration::from_millis(20)).await;
        }

        let Some(filled) = next else {
            break;
        };
        if STOP.load(Ordering::Relaxed) {
            break;
        }

        spare.set_length(filled);
        core::mem::swap(&mut playing, &mut spare);
        transfer = match tx.write(playing) {
            Ok(transfer) => transfer,
            Err((_error, back, buf)) => {
                tx = back;
                playing = buf;
                break;
            }
        };
        sent += filled as u64;
        set_pos(sent, src_frame, smp_frame);
    }
    if card::close(file).is_err() {
        warn!("close failed: {}", title.as_str());
    }
    (tx, playing, spare)
}

/// 解一块到 `buf`，返回写入字节数；没有更多数据时返回 `None`。
///
/// 读写缓冲都在静态区（[`SOURCE`] / [`PCM`]），因为这个函数被异步任务调用。
fn decode_chunk(
    decoder: &mut EasyMode,
    file: &File,
    buf: &mut DmaTxBuf,
    mono: bool,
) -> Option<usize> {
    let mut filled = 0;
    let frame_bytes = if mono {
        MAX_MONO_BYTES
    } else {
        MAX_FRAME_BYTES
    };
    PCM.with(|pcm| {
        SOURCE.with(|source| {
            while filled + frame_bytes <= CHUNK {
                if STOP.load(Ordering::Relaxed) {
                    break;
                }
                let progress = source.pump(decoder, file);
                if !decoder.mp3_decode_ready() {
                    if source.eof && decoder.buffer_used() == 0 {
                        break;
                    }
                    // 既喂不进去也解不出来就认栽，免得死循环
                    if !progress && source.eof {
                        break;
                    }
                    continue;
                }

                let Ok(samples) = decoder.decode(&mut pcm[..]) else {
                    break;
                };
                if mono {
                    // 一路样本写两次，左右声道一样，播放速度才与文件一致
                    let target = &mut buf.as_mut_slice()[filled..filled + samples * 4];
                    for (dst, src) in target
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(pcm[..samples].iter())
                    {
                        let bytes = src.to_le_bytes();
                        dst[0] = bytes[0];
                        dst[1] = bytes[1];
                        dst[2] = bytes[0];
                        dst[3] = bytes[1];
                    }
                    filled += samples * 4;
                } else {
                    let target = &mut buf.as_mut_slice()[filled..filled + samples * 2];
                    for (dst, src) in target
                        .as_chunks_mut::<2>()
                        .0
                        .iter_mut()
                        .zip(pcm[..samples].iter())
                    {
                        *dst = src.to_le_bytes();
                    }
                    filled += samples * 2;
                }
            }
        });
    });

    if filled == 0 { None } else { Some(filled) }
}

/// xorshift32：随机播放的种子推进；不用 RNG 外设，单线程下够用。
fn xorshift(mut seed: u32) -> u32 {
    if seed == 0 {
        seed = 0x1234_5678;
    }
    seed ^= seed << 13;
    seed ^= seed >> 17;
    seed ^= seed << 5;
    seed
}

/// I2S 的构造参数：采样率随后由第一帧 MP3 头覆盖。
pub fn i2s_config() -> esp_hal::i2s::master::TdmConfig {
    esp_hal::i2s::master::TdmConfig::new_tdm_philips()
        .with_sample_rate(Rate::from_hz(INITIAL_RATE))
        .with_channels(Channels::STEREO)
        .with_data_format(DataFormat::Data16Channel16)
}
