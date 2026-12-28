//! ESP32-C6 上的 DNS 广告拦截器：网页仪表盘 + P169H002 触摸屏状态页。
//!
//! 移植自 `esp32-c6-adblock`：blocklist 是存 flash（LittleFS）的 40-bit 哈希表，
//! WiFi 支持 STA 与 AP 配网门户，网页端可管理封禁、自定义域名、上游与 OTA。

#![no_std]
#![no_main]

extern crate alloc;

mod app;
mod blocklist;
mod display;
mod dns;
mod http;
mod ota;
mod remote;
mod secrets;
mod state;
mod storage;
mod surface;
mod touch;
mod wifi;

use core::sync::atomic::Ordering;

use defmt::{info, warn};
use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    i2c::master::{Config as I2cConfig, I2c},
    spi::master::{Config as SpiConfig, Spi},
    time::Rate,
    tsens::{Config as TsensConfig, TemperatureSensor},
};
use esp_radio::wifi::{Config as WifiConfig, ControllerConfig, WifiController, sta::StationConfig};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 堆大小：ecsui 帧缓冲 131 KB + WiFi/TLS/LittleFS 与控件树。
const HEAP_SIZE: usize = 280 * 1024;
/// 屏的 SPI 时钟（MHz）。
const SPI_FREQ_MHZ: u32 = 40;
/// 触摸的 I2C 速率（kHz）。
const I2C_FREQ_KHZ: u32 = 100;
/// 主循环节拍（毫秒）。
const FRAME_MS: u32 = 8;
/// 状态统计日志窗口（毫秒）。
const STATS_MS: u32 = 2000;
/// 背光点亮电平：转接板 PWR 高电平点亮。
const BACKLIGHT_ON: Level = Level::High;

/// ecsui 心跳时钟（纳秒）。
fn clock_ns() -> u64 {
    esp_hal::time::Instant::now()
        .duration_since_epoch()
        .as_micros()
        * 1_000
}

#[esp_rtos::main]
async fn main(spawner: Spawner) {
    rtt_target::rtt_init_defmt!();
    esp_alloc::heap_allocator!(size: HEAP_SIZE);

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    ecsui::core::time::set_clock(clock_ns);

    // Flash + LittleFS + 运行时状态 + blocklist 索引。
    let flash = esp_storage::FlashStorage::new(peripherals.FLASH);
    storage::init(flash);
    blocklist::init_index();
    state::init();
    if !state::self_test() {
        warn!("fnv40 self-test failed: blocklist hashes may not match tools/build_blocklist.py");
    }
    blocklist::reopen();

    let mut delay = Delay::new();

    // ---- 屏与触摸（接线同 p169h002-ctp-lcd-ecsui-template）----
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

    // 内部温度传感器：失败不影响主功能。
    let temp_sensor = match TemperatureSensor::new(peripherals.TSENS, TsensConfig::default()) {
        Ok(sensor) => Some(sensor),
        Err(_) => {
            warn!("tsens init failed");
            None
        }
    };

    // BOOT 键（GPIO9，低电平）按住开机：清除已保存的 WiFi 凭据回到配网门户。
    let boot = Input::new(
        peripherals.GPIO9,
        InputConfig::default().with_pull(Pull::Up),
    );
    delay.delay_millis(60u32);
    if boot.is_low() {
        delay.delay_millis(60u32);
        if boot.is_low() {
            state::clear_wifi();
            info!("[setup] BOOT held -> cleared saved WiFi");
        }
    }

    let configured = !state::wifi_ssid().is_empty();
    let ssid = state::wifi_ssid();
    let pass = state::wifi_pass();
    let station = wifi::station_config(&ssid, &pass).unwrap_or_else(StationConfig::default);
    let controller = WifiController::new(
        peripherals.WIFI,
        ControllerConfig::default().with_initial_config(WifiConfig::Station(station)),
    )
    .expect("wifi init failed");
    spawner.spawn(wifi::orchestrator(controller, spawner, configured).unwrap());

    info!("adblock running: heap_free={}", esp_alloc::HEAP.free());
    info!(
        "dashboard: http://c6adblock.local (web pass is default: {})",
        secrets::WEB_PASS == "CHANGE_ME_WEB_PASSWORD"
    );

    let mut frames = 0u32;
    let mut busy_us = 0u64;
    let mut window = embassy_time::Instant::now();
    let mut last_sys = embassy_time::Instant::now();
    loop {
        if let Some(event) = touch.poll() {
            app.backend.push(event);
        }
        let started = embassy_time::Instant::now();
        if app.step() {
            break;
        }
        busy_us += started.elapsed().as_micros();
        frames += 1;

        if last_sys.elapsed() >= Duration::from_millis(1000) {
            last_sys = embassy_time::Instant::now();
            state::check_resume();
            state::refresh_system(esp_alloc::HEAP.free() as u32);
            if let Some(sensor) = &temp_sensor {
                let celsius = sensor.get_temperature().to_celsius();
                state::set_temp_deci((celsius * 10.0) as i32);
            }
        }

        let window_ms = window.elapsed().as_millis() as u32;
        if window_ms >= STATS_MS {
            let count = frames.max(1);
            info!(
                "fps={} step={}us blit={}us bytes={} heap_free={}",
                count * 1000 / window_ms,
                busy_us / u64::from(count),
                u64::from(display::BLIT_US.swap(0, Ordering::Relaxed) / count),
                display::BYTES_SENT.swap(0, Ordering::Relaxed) / count,
                esp_alloc::HEAP.free()
            );
            frames = 0;
            busy_us = 0;
            window = embassy_time::Instant::now();
        }
        Timer::after(Duration::from_millis(FRAME_MS as u64)).await;
    }
}
