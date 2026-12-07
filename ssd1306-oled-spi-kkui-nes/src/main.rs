//! SSD1306 128×64 OLED + B103267 双轴摇杆 + kk-ui-rs 上的 NES 模拟器。
//!
//! 屏是 7 针 SPI 模块（SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11），
//! 摇杆两轴出方向键、按下当 A 键（VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21）。
//! 只有停在 NES 页时主循环才推进模拟器，一帧压成 1 bit 后整块递交；
//! 翻菜单时游戏暂停，回来接着跑。页面在 `app.rs`，模拟器在 `nes.rs`，
//! 输入设备在 `joystick.rs`，屏驱动在 `display.rs`。

#![no_std]
#![no_main]

mod app;
mod display;
mod joystick;
mod nes;

use defmt::info;
use embassy_executor::Spawner;
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    clock::CpuClock,
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
};
use kk_ui::{Frame, Input as UiInput, KkUi, Stage};
use panic_rtt_target as _;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// 逻辑画布宽度（像素），与屏宽一致。
const CANVAS_WIDTH: i16 = display::WIDTH as i16;
/// 逻辑画布高度（像素），与屏高一致。
const CANVAS_HEIGHT: i16 = display::HEIGHT as i16;
/// SPI 时钟：SSD1306 上限 10 MHz。
const SPI_FREQ_MHZ: u32 = 8;
/// 主循环节拍。
const TICK_MS: u32 = 5;
/// 状态统计日志的间隔。
const LOG_INTERVAL_MS: u32 = 5000;
/// 按住确定键多久发一次 START（毫秒）。
const START_HOLD_MS: u32 = 350;
/// 进入 NES 页后的「开场期」：这段时间里点按确定会顺带发一帧 START，并自动补发一次（毫秒）。
/// 只补一次是因为 START 在游戏里就是暂停——多补几次会把刚开起来的游戏按停。
const INTRO_MS: u32 = 1500;
/// 一次 START 保持多少帧：只发 1 帧时游戏有概率漏掉。
const START_FRAMES: u8 = 3;
/// 堆大小：`x-nes` 的 `Rom`/`Mapper` 用 `Vec`/`Box` 装 PRG 与 CHR，24 KB 的 ROM 约需 70 KB。
const HEAP_SIZE: usize = 96 * 1024;

/// 帧缓冲：`width * ceil(height / 8)` 字节，由 UI 独占。
static FRAME_BUFFER: StaticCell<[u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]> =
    StaticCell::new();

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();
    esp_alloc::heap_allocator!(size: HEAP_SIZE);

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let mut delay = Delay::new();

    // 接线见 README：SCLK=GPIO18、MOSI=GPIO19、RES=GPIO20、DC=GPIO10、CS=GPIO11。
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(SPI_FREQ_MHZ)),
    )
    .expect("spi config")
    .with_sck(peripherals.GPIO18)
    .with_mosi(peripherals.GPIO19);

    let mut display = display::Display::new(
        spi,
        Output::new(peripherals.GPIO10, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO20, Level::High, OutputConfig::default()),
        Output::new(peripherals.GPIO11, Level::High, OutputConfig::default()),
        &mut delay,
    );

    // 摇杆：C6 只有 GPIO0–GPIO6 是 ADC1 通道；SW 是纯机械开关，必须开内部上拉。
    let mut adc_config = AdcConfig::new();
    let vrx = adc_config.enable_pin(peripherals.GPIO2, Attenuation::_11dB);
    let vry = adc_config.enable_pin(peripherals.GPIO3, Attenuation::_11dB);
    let mut joystick = joystick::Joystick::new(
        Adc::new(peripherals.ADC1, adc_config),
        vrx,
        vry,
        Input::new(
            peripherals.GPIO21,
            InputConfig::default().with_pull(Pull::Up),
        ),
    );

    let emulator = nes::start();

    let buffer = FRAME_BUFFER.init([0u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]);
    let mut ui = KkUi::new(&app::APP, buffer, CANVAS_WIDTH, CANVAS_HEIGHT);
    let status = ui.init();
    info!(
        "kk_ui init: {} canvas={}x{}",
        status.as_str(),
        CANVAS_WIDTH,
        CANVAS_HEIGHT
    );

    let mut last_log = 0u32;
    let mut frames = 0u32;
    let mut flush_us = 0u64;
    let mut flushes = 0u32;
    let mut nes_frames = 0u32;
    let mut emu_us = 0u64;
    // 确定键的按住状态：单键三档，短按 = A、按住 = START、按更久 = 退出。
    let mut hold_since: Option<u32> = None;
    let mut start_sent = false;
    // START 要保持几帧：只发 1 帧（约 50 ms）时游戏有概率在采样间隙里漏掉。
    let mut start_frames = 0u8;
    // 进入 NES 页的时刻：头 1.5 秒内点按也顺带发一帧 START（标题/菜单只认 START）。
    let mut nes_entered_at: Option<u32> = None;
    // 开场自动补的那一次 START 是否已经发过。
    let mut auto_started = false;

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;
        let reading = joystick.read();

        let hold_ms = match (reading.pressed, hold_since) {
            (true, Some(since)) => now.wrapping_sub(since),
            (true, None) => {
                hold_since = Some(now);
                0
            }
            (false, _) => {
                hold_since = None;
                start_sent = false;
                0
            }
        };
        app::HOLD_MS.set(hold_ms);
        let just_pressed = reading.pressed && hold_ms == 0;
        let in_intro = nes_entered_at.is_some_and(|at| now.wrapping_sub(at) < INTRO_MS);
        // 触发源：按住 350 ms、开场期点按、开场期每 12 帧自动补一次（跳过标题/菜单）。
        if (reading.pressed && !start_sent && hold_ms >= START_HOLD_MS)
            || (just_pressed && in_intro)
            || (in_intro && !auto_started)
        {
            if in_intro {
                auto_started = true;
            }
            start_frames = START_FRAMES;
            if !start_sent {
                start_sent = true;
                info!("start pulse at hold={}ms intro={}", hold_ms, in_intro);
            }
        }
        let start_pulse = start_frames > 0;
        if start_frames > 0 {
            start_frames -= 1;
        }

        // 只在 NES 页推进模拟器：跑一帧、压成 1 bit、交给自绘页。
        let on_nes = app::on_nes_page(ui.current_page());
        if on_nes && nes_entered_at.is_none() {
            nes_entered_at = Some(now);
        } else if !on_nes {
            nes_entered_at = None;
            auto_started = false;
        }
        if on_nes {
            let started = Instant::now();
            let bits = emulator.run_frame(reading, start_pulse);
            nes::FRAME.set(nes::Snapshot {
                seq: nes::FRAME.get().seq.wrapping_add(1),
                bits: *bits,
            });
            emu_us += started.elapsed().as_micros();
            nes_frames += 1;
            // 每约 3 秒打一行手柄状态，接线/映射对不对一眼就能看出来。
            if nes_frames % 60 == 0 {
                info!(
                    "pad x={} y={} a={} start={}",
                    reading.x, reading.y, reading.pressed, start_pulse
                );
            }
        }

        // 库不持有时钟：这一拍的耗时由应用测好再喂进统计。
        let started = Instant::now();
        ui.update(
            now,
            UiInput {
                keys: reading.keys(),
                encoder_delta: 0,
            },
        );
        while let Some(event) = ui.poll_event() {
            info!("event {}", event);
        }
        let micros = started.elapsed().as_micros().min(u32::MAX as u64) as u32;
        ui.record_stage(Stage::Update, micros);
        ui.record_frame(micros);

        if ui.take_frame_ready() {
            let started = Instant::now();
            display.flush(ui.frame().buffer());
            flush_us += started.elapsed().as_micros();
            flushes += 1;
            if frames == 0 {
                info!("first frame flushed");
            }
            frames += 1;
        }

        if now.wrapping_sub(last_log) >= LOG_INTERVAL_MS {
            last_log = now;
            let average = if flushes == 0 {
                0
            } else {
                flush_us / flushes as u64
            };
            let emu = if nes_frames == 0 {
                0
            } else {
                emu_us / nes_frames as u64
            };
            info!(
                "t={}ms page={} sel={} frames={} flush={}us nes={} emu={}us",
                now,
                app::page_slot(ui.current_page()),
                ui.selected_index(),
                frames,
                average,
                nes_frames,
                emu
            );
            flush_us = 0;
            flushes = 0;
            nes_frames = 0;
            emu_us = 0;
        }
        // NES 页上一帧模拟本来就要几十毫秒，再叠 5 ms 节拍只会白白拉低帧率。
        if !on_nes {
            delay.delay_millis(TICK_MS);
        }
    }
}
