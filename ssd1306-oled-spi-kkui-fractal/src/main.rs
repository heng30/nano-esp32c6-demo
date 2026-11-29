//! 用 kk-ui-rs 在 SSD1306 128×64 OLED（SPI）上跑曼德博分形缩放动画。
//!
//! 整屏是一个自绘页（`fractal::Fractal`）：`on_tick` 由毫秒时间算出这一帧的取景，
//! `on_draw` 逐像素算曼德博集并按 4×4 有序抖动压成 1 bit。画布与 SSD1306 的 GDDRAM
//! 逐字节一致，所以一帧就是一次整块 SPI 写。

#![no_std]
#![no_main]

mod display;
mod fractal;

use defmt::info;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
};
use kk_ui::{Frame, Input as UiInput, KkUi};
use panic_rtt_target as _;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// 逻辑画布宽度（像素），与屏宽一致。
const CANVAS_WIDTH: i16 = display::WIDTH as i16;
/// 逻辑画布高度（像素），与屏高一致。
const CANVAS_HEIGHT: i16 = display::HEIGHT as i16;
/// SPI 时钟：SSD1306 上限 10 MHz。
const SPI_FREQ_MHZ: u32 = 8;
/// 主循环节拍；kk-ui 自己的整帧间隔是 20 ms，所以这里只是轮询粒度。
const TICK_MS: u32 = 5;
/// 状态统计日志的间隔。
const LOG_INTERVAL_MS: u32 = 5000;

/// 帧缓冲：`width * ceil(height / 8)` 字节，由 UI 独占。
static FRAME_BUFFER: StaticCell<[u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]> =
    StaticCell::new();

#[esp_hal::main]
fn main() -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let mut delay = Delay::new();

    // 接线见 README：SCLK=GPIO6、MOSI=GPIO7、CS=GPIO0、DC=GPIO1、RES=GPIO2。
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(SPI_FREQ_MHZ)),
    )
    .expect("spi config")
    .with_sck(peripherals.GPIO6)
    .with_mosi(peripherals.GPIO7);

    let mut display = display::Display::new(
        spi,
        Output::new(peripherals.GPIO1, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO2, Level::High, OutputConfig::default()),
        Output::new(peripherals.GPIO0, Level::High, OutputConfig::default()),
        &mut delay,
    );

    let buffer = FRAME_BUFFER.init([0u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]);
    let mut ui = KkUi::new(&fractal::APP, buffer, CANVAS_WIDTH, CANVAS_HEIGHT);
    let status = ui.init();
    info!(
        "kk_ui init: {} canvas={}x{}",
        status.as_str(),
        CANVAS_WIDTH,
        CANVAS_HEIGHT
    );

    let mut last_log = 0u32;
    let mut frames = 0u32;
    let mut render_us = 0u64;
    let mut flush_us = 0u64;

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;

        // 没有按键，按键位掩码恒为 0；页面自己按时间推进。
        let started = Instant::now();
        ui.update(
            now,
            UiInput {
                keys: 0,
                encoder_delta: 0,
            },
        );
        render_us += started.elapsed().as_micros();

        if ui.take_frame_ready() {
            let started = Instant::now();
            display.flush(ui.frame().buffer());
            flush_us += started.elapsed().as_micros();
            if frames == 0 {
                info!("first frame flushed");
            }
            frames += 1;
        }
        if now.wrapping_sub(last_log) >= LOG_INTERVAL_MS {
            last_log = now;
            let (render, flush) = if frames == 0 {
                (0, 0)
            } else {
                (render_us / frames as u64, flush_us / frames as u64)
            };
            info!(
                "t={}ms zoom={} frames={} render={}us flush={}us",
                now,
                fractal::zoom_label(),
                frames,
                render,
                flush
            );
            render_us = 0;
            flush_us = 0;
            frames = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
