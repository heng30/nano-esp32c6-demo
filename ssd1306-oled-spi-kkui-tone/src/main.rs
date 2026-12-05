//! SSD1306 128×64 OLED + B103267 双轴摇杆 + 无源蜂鸣器 + kk-ui-rs。
//!
//! 屏是 7 针 SPI 模块（SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11），
//! 摇杆两轴出方向键、按下当确定键（VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21）；
//! 无源蜂鸣器两脚挂在 GPIO6 上，由 LEDC 出 50% 方波定音，停在音调页且开播时
//! 按十二平均律的半音阶升降走。
//! 画布就是屏的 GDDRAM：128×64 的 1 bit 帧缓冲整块一次递交，不放大也不转位序。
//! 页面与设置项在 `app.rs`，输入设备在 `joystick.rs`，屏驱动在 `display.rs`。

#![no_std]
#![no_main]

mod app;
mod display;
mod joystick;

use defmt::info;
use embassy_executor::Spawner;
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    clock::CpuClock,
    delay::Delay,
    gpio::{DriveMode, Input, InputConfig, Level, Output, OutputConfig, Pull},
    ledc::{
        LSGlobalClkSource, Ledc, LowSpeed,
        channel::{self, ChannelIFace},
        timer::{self, TimerHW, TimerIFace},
    },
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
/// LEDC 占空比分辨率：10 bit，够 C4–B4 这两百多赫兹用（分频 3 万～7 万，仍在合法区间）。
const LEDC_DUTY: timer::config::Duty = timer::config::Duty::Duty10Bit;
/// 出声时的占空比：方波 50% 最响。
const SOUND_DUTY_PCT: u8 = 50;
/// 不响时的占空比：恒高，蜂鸣器两端没有电压差，也就不灌电流。
const SILENT_DUTY_PCT: u8 = 100;

/// 帧缓冲：`width * ceil(height / 8)` 字节，由 UI 独占。
static FRAME_BUFFER: StaticCell<[u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]> =
    StaticCell::new();

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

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

    // 无源蜂鸣器：LEDC 通道 0 出方波到 GPIO6。定时器只在开机配一次音高，
    // 之后换音改的是分频（`configure_hw`），因为通道持有定时器的不可变引用，借不到 `&mut`。
    let mut ledc = Ledc::new(peripherals.LEDC);
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
    let mut tone_timer = ledc.timer::<LowSpeed>(timer::Number::Timer0);
    tone_timer
        .configure(timer::config::Config {
            duty: LEDC_DUTY,
            clock_source: timer::LSClockSource::APBClk,
            frequency: Rate::from_hz(app::NOTE_HZ[0]),
        })
        .expect("ledc timer");
    let mut tone_channel = ledc.channel(channel::Number::Channel0, peripherals.GPIO6);
    tone_channel
        .configure(channel::config::Config {
            timer: &tone_timer,
            duty_pct: SILENT_DUTY_PCT,
            drive_mode: DriveMode::PushPull,
        })
        .expect("ledc channel");
    let tone_src_hz = tone_timer.freq().expect("ledc clock").as_hz();
    let tone_precision = 1u32 << (LEDC_DUTY as u32);
    info!(
        "ledc ready src={}Hz precision={}",
        tone_src_hz, tone_precision
    );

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
    let mut last_now = 0u32;
    let mut tone_ms = 0u32;
    let mut last_note = u8::MAX;
    let mut sounding = false;

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;

        // 只在音调页、且没按暂停时出声：别的页面上蜂鸣器一直是恒高，免得菜单里叫。
        let playing = app::TONE_PLAYING.get();
        let active = playing && app::page_slot(ui.current_page()) == app::TONE_SLOT;
        // 暂停时不推进计数，恢复后从停下的那一拍继续。
        if playing {
            tone_ms += now.wrapping_sub(last_now);
        }
        last_now = now;

        let (on, note) = app::tone_step(tone_ms);
        let next_sounding = active && on;
        if next_sounding && note != last_note {
            let divisor = ((tone_src_hz as u64) << 8)
                / app::NOTE_HZ[note as usize] as u64
                / tone_precision as u64;
            tone_timer.configure_hw(divisor as u32);
            tone_timer.update_hw();
            last_note = note;
        }
        if next_sounding != sounding {
            let duty = if next_sounding {
                SOUND_DUTY_PCT
            } else {
                SILENT_DUTY_PCT
            };
            tone_channel.set_duty(duty).expect("ledc duty");
            sounding = next_sounding;
        }
        app::TONE_ON.set(sounding);
        app::TONE_NOTE.set(note);

        // 库不持有时钟：这一拍的耗时由应用测好再喂进统计。
        let started = Instant::now();
        ui.update(
            now,
            UiInput {
                keys: joystick.keys(),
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
            info!(
                "t={}ms page={} sel={} dialog={} play={} on={} note={} frames={} flush={}us",
                now,
                app::page_slot(ui.current_page()),
                ui.selected_index(),
                ui.dialog_open(),
                playing,
                sounding,
                note,
                frames,
                average
            );
            flush_us = 0;
            flushes = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
