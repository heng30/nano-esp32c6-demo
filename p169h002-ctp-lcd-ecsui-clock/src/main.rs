//! P169H002-CTP（1.69 寸 240×280 ST7789 + CST816T 电容触摸）上的三风格时钟。
//!
//! 科技 / 山水 / 动漫三种界面，上下左右滑动循环切换。时间从固定起点走时，
//! 框架是从 `p169h002-ctp-lcd-ecsui-template` 搬来的板级实现。

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod display;
mod surface;
mod touch;

use core::sync::atomic::Ordering;

use defmt::{info, warn};
use embassy_executor::Spawner;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    i2c::master::{Config as I2cConfig, I2c},
    spi::master::{Config as SpiConfig, Spi},
    time::Rate,
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 堆大小：帧缓冲 240×280×2 ≈ 131 KB，其余留给 ecsui 的缓存与控件树。
const HEAP_SIZE: usize = 384 * 1024;
/// 屏的 SPI 时钟（MHz）。40 MHz 是 GPIO 矩阵下的实测上限。
const SPI_FREQ_MHZ: u32 = 40;
/// 触摸的 I2C 速率（kHz），CST816T 支持到 400。
const I2C_FREQ_KHZ: u32 = 100;
/// 主循环节拍（毫秒）。
const FRAME_MS: u32 = 8;
/// 性能统计窗口（毫秒）。
const STATS_MS: u32 = 2000;
/// 背光点亮电平：转接板的 PWR 是高电平点亮。
const BACKLIGHT_ON: Level = Level::High;

/// ecsui 的心跳时钟（纳秒）。
fn clock_ns() -> u64 {
    esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_micros()
        * 1_000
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

    // 接线见 README：SCK=GPIO6、SDA=GPIO7、CS=GPIO10、DC=GPIO11、RST=GPIO18、PWR=GPIO19。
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

    let mut app = ecsui::app::App::new(surface);
    app.with_default_widgets().with_default_systems();
    app::build(&mut app);

    // 触摸：TRST=GPIO22 复位，I2C0 走 SCL=GPIO20、SDA=GPIO21。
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
    // 自检：触摸若不是 I2C 的 CST816T，这里就会报出来，省得盯着不会动的屏猜。
    match touch.probe() {
        Some(true) => info!("touch: cst816t"),
        Some(false) => info!("touch: i2c present, unknown chip"),
        None => info!("touch: nothing on 0x15, check TSDA/TSCL/TRST"),
    }
    // 关掉芯片的自动休眠与自动复位，否则闲置 2 s 后第一下触摸会被丢弃、长按 5 s 会被芯片复位。
    if !touch.init() {
        warn!("touch: config write failed, taps may be dropped after 2s idle");
    }
    info!("ecsui clock running");

    let mut frames = 0u32;
    let mut busy_us = 0u64;
    let mut window = esp_hal::time::Instant::now();
    loop {
        if let Some(event) = touch.poll() {
            app.backend.push(event);
        }
        let started = esp_hal::time::Instant::now();
        if app.step() {
            break;
        }
        busy_us += started.elapsed().as_micros();
        frames += 1;

        let window_ms = window.elapsed().as_millis() as u32;
        if window_ms >= STATS_MS {
            let count = frames.max(1);
            info!(
                "fps={} step={}us blit={}us bytes={} heap_used={} heap_free={}",
                count * 1000 / window_ms,
                busy_us / u64::from(count),
                u64::from(display::BLIT_US.swap(0, Ordering::Relaxed) / count),
                display::BYTES_SENT.swap(0, Ordering::Relaxed) / count,
                esp_alloc::HEAP.used(),
                esp_alloc::HEAP.free()
            );
            frames = 0;
            busy_us = 0;
            window = esp_hal::time::Instant::now();
        }
        delay.delay_millis(FRAME_MS);
    }
}
