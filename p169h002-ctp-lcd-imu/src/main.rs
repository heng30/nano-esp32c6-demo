//! P169H002-CTP（1.69 寸 240×280 ST7789 + CST816T 电容触摸）上跑 ecsui：
//! MPU-6050 六轴飞行姿态喷气客机，滑动屏幕改变镜头视角。
//!
//! `src/app.rs` 里的一条采样系统每帧读一次传感器，其余全是绑定；MPU-6050 走硬件
//! I2C0（GPIO2/3），触摸用 GPIO20/21 软件 bit-bang I2C（C6 只有一个 I2C0）。

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod display;
mod mpu6050;
mod surface;
mod touch;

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

/// 堆大小：帧缓冲 240×280×2 ≈ 131 KB + 16 个矢量图层与背景路径的渲染缓存/控件树。
const HEAP_SIZE: usize = 384 * 1024;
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

    // 触摸：TRST=GPIO22 复位，TSCL/TDSA=GPIO20/21 走软件 I2C（硬件 I2C0 已给传感器）。
    let mut trst = Output::new(peripherals.GPIO22, Level::Low, OutputConfig::default());
    trst.set_low();
    delay.delay_millis(20u32);
    trst.set_high();
    delay.delay_millis(100u32);
    let mut touch = touch::Cst816::new(peripherals.GPIO20, peripherals.GPIO21);
    match touch.probe() {
        Some(true) => info!("touch: cst816t"),
        Some(false) => info!("touch: i2c present, unknown chip"),
        None => warn!("touch: nothing on 0x15, check TSDA/TSCL/TRST"),
    }
    if !touch.init() {
        warn!("touch: config write failed, taps may be dropped after 2s idle");
    }

    // MPU-6050：SCL=GPIO2、SDA=GPIO3，ADO 接 GND 所以地址是 0x68。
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
        if let Some(event) = touch.poll() {
            app.backend.push(event);
        }
        if app.step() {
            break;
        }
        delay.delay_millis(FRAME_MS);
    }
}
