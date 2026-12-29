//! P169H002-CTP 240×280 触摸屏 + MAX98357A 上运行 ltvox 纯 Rust 离线 TTS：
//! 界面列出四段内置长文本，点哪段就分句合成并播出来。

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod audio;
mod display;
mod surface;
mod touch;

use alloc::{boxed::Box, rc::Rc, vec};
use core::mem::MaybeUninit;
use core::sync::atomic::Ordering;

use defmt::{info, warn};
use embassy_executor::Spawner;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    dma_tx_buffer,
    gpio::{Level, Output, OutputConfig},
    i2c::master::{Config as I2cConfig, I2c},
    i2s::master::{Channels, DataFormat, I2s, TdmConfig},
    spi::master::{Config as SpiConfig, Spi},
    time::Rate,
};
use panic_rtt_target as _;

use ltvox::assets;
use ltvox::text::text_plan;
use ltvox::Engine;

esp_bootloader_esp_idf::esp_app_desc!();

/// 堆大小：Engine ≈ 132 KB、计划缓冲 28 KB、ecsui 帧缓冲 131 KB 与控件树。
const HEAP_SIZE: usize = 384 * 1024;
/// 单段文本上限；超长时按标点先切块，切后仍放不下再二分。
const MAX_PIECE_CHARS: usize = 32;
/// 一块 P8 计划的最大字节数（128 音素内）。
const PLAN_CAP: usize = 24 * 1024;
const SPI_FREQ_MHZ: u32 = 40;
const I2C_FREQ_KHZ: u32 = 100;
const FRAME_MS: u32 = 8;
const STATS_MS: u32 = 2000;
const BACKLIGHT_ON: Level = Level::High;
const TTS_STYLE: i32 = 3;

fn clock_ns() -> u64 {
    esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_micros()
        * 1_000
}

fn piece_end(s: &str, max_chars: usize) -> usize {
    let mut count = 0usize;
    let mut last_break = 0usize;
    for (i, ch) in s.char_indices() {
        count += 1;
        if matches!(
            ch,
            '。' | '！' | '？' | '!' | '?' | '；' | ';' | '，' | ',' | '\n'
        ) {
            last_break = i + ch.len_utf8();
            if count >= 12 {
                return last_break;
            }
        }
        if count >= max_chars {
            return if last_break > 0 { last_break } else { i + ch.len_utf8() };
        }
    }
    s.len()
}

fn char_mid(s: &str) -> usize {
    let count = s.chars().count();
    let half = (count / 2).max(1);
    s.char_indices().nth(half).map(|(i, _)| i).unwrap_or(s.len())
}

fn speak_piece<F: FnMut(&[i16])>(
    engine: &mut Engine<'static>,
    plan: &mut [u8],
    text: &str,
    emit: &mut F,
) -> bool {
    let lex = engine.lex;
    match text_plan(&mut engine.scratch, lex, text, TTS_STYLE, plan) {
        Ok((len, _)) => engine.say_plan(&plan[..len], emit),
        Err(-4) | Err(-6) if text.chars().count() > 1 => {
            let mid = char_mid(text);
            if mid == 0 || mid >= text.len() {
                return false;
            }
            speak_piece(engine, plan, &text[..mid], emit)
                && speak_piece(engine, plan, &text[mid..], emit)
        }
        Err(e) => {
            warn!("text_plan failed rc={}", e);
            false
        }
    }
}

fn speak_all<F: FnMut(&[i16])>(
    engine: &mut Engine<'static>,
    plan: &mut [u8],
    mut text: &str,
    emit: &mut F,
) -> bool {
    while !text.is_empty() {
        // 跳过开头的空白/换行。
        let trimmed = text.trim_start_matches([' ', '\t', '\r', '\n']);
        text = trimmed;
        if text.is_empty() {
            break;
        }
        let n = piece_end(text, MAX_PIECE_CHARS).max(1);
        let (head, tail) = text.split_at(n);
        if !speak_piece(engine, plan, head.trim(), emit) {
            return false;
        }
        text = tail;
    }
    true
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) {
    rtt_target::rtt_init_defmt!();
    esp_alloc::heap_allocator!(size: HEAP_SIZE);

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    ecsui::core::time::set_clock(clock_ns);
    let mut delay = Delay::new();

    // 引擎与计划缓冲放堆里，避免在栈上构造 130 KB 的大对象。
    let mut engine_mem = Box::<MaybeUninit<Engine<'static>>>::new_uninit();
    let engine = unsafe {
        Engine::init_in_place(
            engine_mem.as_mut_ptr(),
            assets::ACOUSTIC,
            assets::VOCODER,
            assets::SPEAKER01,
            assets::SPEAKER_SIGS[0],
            assets::LEXICON,
        )
    }
    .expect("ltvox engine init failed");
    let mut plan = vec![0u8; PLAN_CAP];

    // I2S + MAX98357A：BCLK=GPIO4、LRC=GPIO5、DIN=GPIO3（VIN 接 3V3）。
    let i2s = I2s::new(
        peripherals.I2S0,
        peripherals.DMA_CH0,
        TdmConfig::new_tdm_philips()
            .with_sample_rate(Rate::from_hz(audio::SAMPLE_RATE))
            .with_channels(Channels::STEREO)
            .with_data_format(DataFormat::Data16Channel16),
    )
    .expect("i2s init failed");
    let tx = i2s
        .i2s_tx
        .with_bclk(peripherals.GPIO4)
        .with_ws(peripherals.GPIO5)
        .with_dout(peripherals.GPIO3)
        .build();
    let buf_a = dma_tx_buffer!(audio::BLOCK_BYTES).expect("dma buf a");
    let buf_b = dma_tx_buffer!(audio::BLOCK_BYTES).expect("dma buf b");
    let mut speaker = audio::Speaker::new(tx, buf_a, buf_b);

    // ---- 屏、背光、触摸（与 ecsui-template 接线相同）----
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(SPI_FREQ_MHZ)),
    )
    .expect("spi config")
    .with_sck(peripherals.GPIO6)
    .with_mosi(peripherals.GPIO7);
    let mut screen = display::Display::new(
        spi,
        Output::new(peripherals.GPIO11, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO10, Level::High, OutputConfig::default()),
        Output::new(peripherals.GPIO18, Level::High, OutputConfig::default()),
        &mut delay,
    );
    let surface = surface::BoardSurface::new(move |bytes: &[u8], area| {
        screen.blit(bytes, area);
    });

    let ui_state = Rc::new(ecsui::core::reactive::Signal::new(app::UiState::LIST));
    let mut app = ecsui::app::App::new(surface);
    app.with_default_widgets().with_default_systems();
    app::build(&mut app, ui_state.clone());

    let mut trst = Output::new(peripherals.GPIO22, Level::Low, OutputConfig::default());
    trst.set_low();
    delay.delay_millis(20u32);
    trst.set_high();
    delay.delay_millis(100u32);
    let _backlight = Output::new(peripherals.GPIO19, BACKLIGHT_ON, OutputConfig::default());

    let i2c = I2c::new(
        peripherals.I2C0,
        I2cConfig::default().with_frequency(Rate::from_khz(I2C_FREQ_KHZ)),
    )
    .expect("i2c config")
    .with_scl(peripherals.GPIO20)
    .with_sda(peripherals.GPIO21);
    let mut touch = touch::Cst816::new(i2c);
    match touch.probe() {
        Some(true) => info!("touch: cst816t"),
        Some(false) => info!("touch: i2c present, unknown chip"),
        None => info!("touch: nothing on 0x15, check TSDA/TSCL/TRST"),
    }
    if !touch.init() {
        warn!("touch: config write failed, taps may be dropped after 2s idle");
    }
    info!("ltvox tts ready, heap_free={}", esp_alloc::HEAP.free());

    let mut frames = 0u32;
    let mut window = esp_hal::time::Instant::now();
    loop {
        if let Some(event) = touch.poll() {
            app.backend.push(event);
        }
        let req = app::REQUEST.swap(255, Ordering::Relaxed);
        if (req as usize) < app::PRESET_COUNT {
            let _ = app.step();
            let _ = app.step();
            let started = esp_hal::time::Instant::now();
            info!("preset {} start heap_free={}", req, esp_alloc::HEAP.free());
            let mut samples = 0usize;
            let ok = {
                let mut emit = |pcm: &[i16]| {
                    samples += pcm.len();
                    speaker.push(pcm);
                };
                speak_all(engine, &mut plan, app::PRESETS[req as usize], &mut emit)
            };
            speaker.finish();
            info!(
                "preset {} done ok={} samples={} elapsed_ms={} heap_free={}",
                req,
                ok,
                samples,
                started.elapsed().as_millis(),
                esp_alloc::HEAP.free()
            );
            ui_state.set(app::UiState {
                page: 1,
                preset: req,
                playing: false,
                done: true,
            });
            let _ = app.step();
            let _ = app.step();
        }
        if app.step() {
            break;
        }
        frames += 1;
        let window_ms = window.elapsed().as_millis() as u32;
        if window_ms >= STATS_MS {
            info!(
                "fps={} heap_free={}",
                frames.max(1) * 1000 / window_ms.max(1),
                esp_alloc::HEAP.free()
            );
            frames = 0;
            window = esp_hal::time::Instant::now();
        }
        delay.delay_millis(FRAME_MS);
    }
}
