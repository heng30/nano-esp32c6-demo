//! SSD1306 128×64 OLED + B103267 摇杆 + kk-ui-rs + SN74HC595N 数码管。
//!
//! 屏是 7 针 SPI 模块（SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11），
//! 摇杆两轴出方向键、按下当确定键（VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21）；
//! 数码管那位数字由 595 串入并出驱动（DS=GPIO0 / SHCP=GPIO1 / STCP=GPIO4），只占三根线。
//! 画布就是屏的 GDDRAM：128×64 的 1 bit 帧缓冲整块一次递交，不放大也不转位序。
//! 页面与设置项在 `app.rs`，数码管驱动在 `digit.rs`，输入设备在 `joystick.rs`，屏驱动在 `display.rs`。

#![no_std]
#![no_main]

mod app;
mod digit;
mod display;
mod joystick;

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

    let mut display = display::Display::new(
        spi,
        Output::new(peripherals.GPIO10, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO20, Level::High, OutputConfig::default()),
        Output::new(peripherals.GPIO11, Level::High, OutputConfig::default()),
        &mut delay,
    );

    // 数码管：595 的三根控制线，DS=GPIO0、SHCP=GPIO1、STCP=GPIO4。
    let mut segment = digit::Shift595::new(
        Output::new(peripherals.GPIO0, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO1, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO4, Level::Low, OutputConfig::default()),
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
    // 上一拍推给 595 的段码，只在变了才重新移位并打日志。
    let mut last_mask = 0u8;

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;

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

        // 段码只有一份：LED 页画的、这里推给数码管的是同一个位图。
        let mask = app::led_mask();
        if mask != last_mask {
            segment.write(mask);
            last_mask = mask;
            info!("595 mask={:02x}", mask);
        }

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
                "t={}ms page={} sel={} dialog={} frames={} flush={}us",
                now,
                app::page_slot(ui.current_page()),
                ui.selected_index(),
                ui.dialog_open(),
                frames,
                average
            );
            flush_us = 0;
            flushes = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
