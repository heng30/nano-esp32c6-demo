//! MP3 播放：从卡上流式读、ThreePM 定点解码、I2S 环形 DMA 送 MAX98357A。
//!
//! 一整首只 `write` 一次：`dma_tx_stream_buffer!` 的环被 DMA 循环取用，我们只管往后
//! 推数据。这样 BCLK 全程不停，不再有换块时 `tx_stop` + `reset_tx` 造成的「噗 / 喀」，
//! 也不再要求每块的解码时间压进这块缓冲的播放时间里——跟不上只是把环占满后等一等。

use core::sync::atomic::{AtomicBool, Ordering};

use defmt::{info, warn};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Timer};
use embedded_sdmmc::ShortFileName;
use esp_hal::{
    Async,
    dma::DmaTxStreamBuf,
    i2s::master::{Channels, DataFormat, I2sTx, UnitConfig},
    time::Rate,
};
use threepm::easy_mode::EasyMode;

use crate::{
    card::{self, File, Name},
    shared::Shared,
};

/// I2S 环形 DMA 缓冲的字节数：44.1 kHz 立体声下约 0.37 s，16 kHz 立体声下约 1.0 s。
pub const RING: usize = 64 * 1024;
/// 每个 DMA 描述符的字节数（硬件上限 4095）：越小，DMA 让出空间的粒度越细。
pub const DESC: usize = 4095;

/// 一次从卡上读多少字节。
const READ: usize = 8 * 1024;
/// 喂给 ThreePM 的分片大小，与它内部 2048 字节的环缓冲对齐。
const FEED: usize = 512;
/// 一个 MP3 帧最多 1152 样本/声道 × 2 声道 × 2 字节。
const MAX_FRAME_BYTES: usize = 1152 * 2 * 2;
/// 单声道源复制成左右两路后的每帧上限。
const MAX_MONO_BYTES: usize = MAX_FRAME_BYTES * 2;
/// 一次推进环形缓冲的 PCM 字节数上限，等于单声道源摊成两路后的一帧。
const STAGE: usize = MAX_MONO_BYTES;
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
/// 一帧 PCM 的字节镜像：往这里填一次，就推进环一次（`Shared` 借不出长引用）。
static STAGE_BUF: Shared<[u8; STAGE]> = Shared::new([0; STAGE]);

pub async fn run(mut tx: I2sTx<'static, Async>, mut audio: DmaTxStreamBuf, seed: u32) -> ! {
    let mut seed = seed;
    let mut name = CMD.wait().await;
    loop {
        // 打断标志只对当前这首有效，进 `play_once` 前必须清掉，否则新歌一开口就退；
        // 停止请求也都是上一首留下的，这时候还没开播，作废
        STOP.store(false, Ordering::Relaxed);
        // 上一轮末尾才到的换曲请求：以它为准
        if let Some(next) = CMD.try_take() {
            name = next;
        }
        (tx, audio) = play_once(tx, audio, name).await;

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

/// 把 [`STAGE_BUF`] 里 `from` 起的 `len` 字节推给 `push`，返回真正推进去的字节数。
///
/// `Shared` 借不出长引用，所以推的动作必须在闭包里做（DMA 的 `push` 自己会跨描述符）。
fn push_stage(push: impl FnOnce(&[u8]) -> usize, from: usize, len: usize) -> usize {
    STAGE_BUF.with(|stage| push(&stage[from..from + len]))
}

/// 放一首；播完、卡住或收到停止标志就返回（连同那块环形缓冲）。
///
/// I2S 实例在这里现建现丢：录时要拿同一个外设，两者不能共存（见 [`crate::audio`]）。
async fn play_once(
    mut tx: I2sTx<'static, Async>,
    audio: DmaTxStreamBuf,
    name: ShortFileName,
) -> (I2sTx<'static, Async>, DmaTxStreamBuf) {
    let title = Name::from_short(&name);
    let Ok(file) = card::open(name) else {
        warn!("open failed: {}", title.as_str());
        return (tx, audio);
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
            return (tx, audio);
        }
        if STOP.load(Ordering::Relaxed) {
            let _ = card::close(file);
            return (tx, audio);
        }
    }
    let mut mono = false;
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

    let (tx, audio) = stream(
        tx,
        audio,
        || stage_frame(&mut decoder, &file, mono),
        |sent| set_pos(sent, src_frame, smp_frame),
    )
    .await;
    if card::close(file).is_err() {
        warn!("close failed: {}", title.as_str());
    }
    (tx, audio)
}

/// 把 PCM 一段段推进环形缓冲，直到 `next` 返回 0 或收到停止标志；返回那块缓冲。
///
/// `next` 每调一次就往 [`STAGE_BUF`] 填一帧并返回字节数，`pos` 拿已递交的字节数更新进度。
/// 先把环填满再交给 DMA，之后一直是「推→环满就等描述符空出来」，中途不碰 I2S 时钟。
async fn stream(
    tx: I2sTx<'static, Async>,
    mut audio: DmaTxStreamBuf,
    mut next: impl FnMut() -> usize,
    mut pos: impl FnMut(u64),
) -> (I2sTx<'static, Async>, DmaTxStreamBuf) {
    let mut from = 0usize;
    let mut pending = 0usize;
    let mut sent = 0u64;
    loop {
        if pending == 0 {
            pending = next();
            from = 0;
            if pending == 0 {
                break;
            }
        }
        let pushed = push_stage(|stage| audio.push(stage), from, pending);
        if pushed == 0 {
            break;
        }
        from += pushed;
        pending -= pushed;
        sent += pushed as u64;
    }
    if sent == 0 {
        warn!("no decodable pcm");
        return (tx, reset_ring(audio));
    }
    let mut transfer = match tx.write(audio) {
        Ok(transfer) => transfer,
        Err((_error, back, buf)) => return (back, reset_ring(buf)),
    };
    pos(sent);

    loop {
        if STOP.load(Ordering::Relaxed) {
            break;
        }
        // 暂停：往环里灌静音，让 DMA 一直有数据。不能只停掉推送——环被抽空时 DMA 会停机，
        // 而这套流式 API 没有原地重启的入口，只能重新 `write` 一整块缓冲
        while PAUSED.load(Ordering::Relaxed) && !STOP.load(Ordering::Relaxed) {
            if pending > 0 {
                let pushed = push_stage(|stage| transfer.push(stage), from, pending);
                from += pushed;
                pending -= pushed;
                sent += pushed as u64;
                pos(sent);
            } else {
                STAGE_BUF.with(|stage| stage.fill(0));
                if push_stage(|stage| transfer.push(stage), 0, STAGE) == 0 {
                    Timer::after(Duration::from_millis(10)).await;
                }
            }
        }

        if pending == 0 {
            pending = next();
            from = 0;
            if pending == 0 {
                // 源放完：等环里剩下的音播完再撒手，否则尾部那 0.37 s 会被截掉
                while !transfer.is_done() {
                    if transfer.wait_for_available_async().await.is_err() {
                        break;
                    }
                }
                break;
            }
        }
        let pushed = push_stage(|stage| transfer.push(stage), from, pending);
        from += pushed;
        pending -= pushed;
        sent += pushed as u64;
        pos(sent);
        // 环满：等 DMA 吃掉一个描述符再接着推；报错说明环已被抽空
        if pushed == 0 && transfer.wait_for_available_async().await.is_err() {
            warn!("i2s stream drained early");
            break;
        }
    }

    let (tx, audio) = transfer.stop();
    (tx, reset_ring(audio))
}

/// 把环的内部游标（`pre_filled` 与描述符索引）清回初始；换下一首前必须调。
///
/// `split` + `new` 等价于重新构造。不清的话下一首的预填会从上一首留下的末尾游标开始，
/// 一个字节也推不进去（表现就是「切歌后一声不出、立刻跳到下一首」）。
fn reset_ring(audio: DmaTxStreamBuf) -> DmaTxStreamBuf {
    let (descriptors, buffer) = audio.split();
    DmaTxStreamBuf::new(descriptors, buffer).expect("ring rebuild")
}

/// 解一帧 MP3 到 [`STAGE_BUF`]，返回字节数；没有更多数据时返回 0。
///
/// 读写缓冲都在静态区（[`SOURCE`] / [`PCM`] / [`STAGE_BUF`]），因为本函数被异步任务调用。
fn stage_frame(decoder: &mut EasyMode, file: &File, mono: bool) -> usize {
    PCM.with(|pcm| {
        SOURCE.with(|source| {
            loop {
                let progress = source.pump(decoder, file);
                if !decoder.mp3_decode_ready() {
                    if source.eof && decoder.buffer_used() == 0 {
                        return 0;
                    }
                    // 既喂不进去也解不出来就认栽，免得死循环
                    if !progress && source.eof {
                        return 0;
                    }
                    continue;
                }

                let Ok(samples) = decoder.decode(&mut pcm[..]) else {
                    return 0;
                };
                return STAGE_BUF.with(|stage| {
                    if mono {
                        // 一路样本写两次，左右声道一样，播放速度才与文件一致
                        let target = &mut stage[..samples * 4];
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
                        samples * 4
                    } else {
                        let target = &mut stage[..samples * 2];
                        for (dst, src) in target
                            .as_chunks_mut::<2>()
                            .0
                            .iter_mut()
                            .zip(pcm[..samples].iter())
                        {
                            *dst = src.to_le_bytes();
                        }
                        samples * 2
                    }
                });
            }
        })
    })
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
