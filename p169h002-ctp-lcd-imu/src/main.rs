//! P169H002-CTP（1.69 寸 240×280 ST7789）上跑 ecsui：MPU-6050 六轴飞行姿态线框飞机。
//!
//! 界面只有一页，`src/app.rs` 里的一条采样系统每帧读一次传感器，其余全是绑定。
//! MPU-6050 独占 I2C1（这块板没接触摸，I2C0 空着）。

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod display;
mod mpu6050;
mod surface;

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
const HEAP_SIZE: usize = 320 * 1024;
/// 屏的 SPI 时钟（MHz）。40 MHz 是 GPIO 矩阵下的实测上限。
const SPI_FREQ_MHZ: u32 = 40;
/// 传感器的 I2C 速率（kHz）。MPU-6050 支持到 400。
const I2C_FREQ_KHZ: u32 = 400;
/// 主循环节拍（毫秒），也就是采样与刷屏的上限。
const FRAME_MS: u32 = 8;
/// 背光点亮电平：转接板的 PWR 是 LED 负极，拉低才亮 —— 实测是高电平点亮。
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
    let _backlight = Output::new(peripherals.GPIO19, BACKLIGHT_ON, OutputConfig::default());

    // MPU-6050：SCL=GPIO2、SDA=GPIO3。屏占了 6/7/10/11/18/19，触摸组 20/21/22 也不用，
    // 剩下能用的只有 0~5 这几个 ADC1 脚，2/3 既不是 strapping 也没有第二功能在忙。
    // ADO 接 GND 所以地址是 0x68。
    let i2c = I2c::new(
        peripherals.I2C0,
        I2cConfig::default().with_frequency(Rate::from_khz(I2C_FREQ_KHZ)),
    )
    .expect("i2c config")
    .with_scl(peripherals.GPIO2)
    .with_sda(peripherals.GPIO3);
    let mut sensor = mpu6050::Mpu6050::new(i2c);
    if sensor.init(&mut delay) {
        info!("mpu6050 ready");
    } else {
        warn!("mpu6050 not found on i2c0, check SCL/SDA/ADO and module power");
    }

    let mut app = ecsui::app::App::new(surface);
    app.with_default_widgets().with_default_systems();
    app.world.insert_resource(app::Sensor { mpu: sensor });
    app::build(&mut app);

    loop {
        if app.step() {
            break;
        }
        delay.delay_millis(FRAME_MS);
    }
}
