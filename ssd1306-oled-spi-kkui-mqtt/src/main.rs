//! SSD1306 128×64 OLED + B103267 摇杆 + `minimq` 的 MQTT 客户端。
//!
//! 接线与 `ssd1306-oled-spi-kkui-template` 完全相同；WiFi 以 STA 连 `R3`，连上后主动
//! 用 TCP 连上位机上的 broker（`mqtt-desktop`），订阅 `c6/inbox`、每 5 秒发一条
//! `c6/telemetry`，摇杆确定键再发一条 `c6/button`。页面在 `app.rs`，网络在 `mqtt.rs`。

#![no_std]
#![no_main]

mod app;
mod display;
mod joystick;
mod mqtt;

use defmt::{info, warn};
use embassy_executor::Spawner;
use embassy_net::{Runner, Stack, StackResources};
use embassy_time::{Duration, Timer};
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    clock::CpuClock,
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    rng::Rng,
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
    timer::timg::TimerGroup,
};
use esp_radio::wifi::{
    AuthenticationMethodConfig, Config, ControllerConfig, Interface, WifiController,
    sta::StationConfig,
};
use kk_ui::{Frame, Input as UiInput, KkUi, Stage};
use panic_rtt_target as _;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// 逻辑画布宽度（像素）。
const CANVAS_WIDTH: i16 = display::WIDTH as i16;
/// 逻辑画布高度（像素）。
const CANVAS_HEIGHT: i16 = display::HEIGHT as i16;
/// SPI 时钟：SSD1306 上限 10 MHz。
const SPI_FREQ_MHZ: u32 = 8;
/// 主循环节拍。用异步 `Timer` 而不是阻塞 `Delay`：同一个执行器线程上还有网络任务。
const TICK: Duration = Duration::from_millis(5);
/// 状态统计日志的间隔。
const LOG_INTERVAL_MS: u32 = 5000;
/// 要连的热点。
const SSID: &str = "R3";
/// 热点口令（WPA2-Personal）。
const PASSWORD: &str = "visec*admin";
/// WiFi 协议栈与 TLS 握手的堆：radio、embassy-net 与 embedded-tls 的分配都从这里来。
const HEAP_SIZE: usize = 96 * 1024;

/// 帧缓冲：`width * ceil(height / 8)` 字节，由 UI 独占。
static FRAME_BUFFER: StaticCell<[u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]> =
    StaticCell::new();
/// embassy-net 的 socket 资源：一个 MQTT 连接 + DHCP。
static RESOURCES: StaticCell<StackResources<3>> = StaticCell::new();

/// embassy-net 的协议栈轮询任务。
#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, Interface>) {
    runner.run().await
}

/// MQTT 客户端任务（TLS 的随机源跟着一起传，任务里不再碰外设所有权）。
#[embassy_executor::task]
async fn mqtt_task(stack: Stack<'static>, rng: Rng) -> ! {
    mqtt::run(stack, rng).await
}

/// 维持 WiFi 连接：关联成功也可能拿不到 DHCP 租约，所以盯链路状态而不是 config 状态。
#[embassy_executor::task]
async fn connection(mut controller: WifiController<'static>) {
    loop {
        match controller.connect_async().await {
            Ok(info) => info!("joined `{}`", info.ssid),
            Err(error) => warn!("connect failed: {:?}", defmt::Debug2Format(&error)),
        }
        let _ = controller.wait_for_disconnect_async().await;
        warn!("wifi down, retrying");
        Timer::after(Duration::from_millis(2000)).await;
    }
}

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    esp_alloc::heap_allocator!(size: HEAP_SIZE);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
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

    let station = StationConfig::default()
        .with_ssid(SSID.try_into().expect("ssid too long"))
        .with_authentication(AuthenticationMethodConfig::Wpa2Personal(
            PASSWORD.try_into().expect("password too long"),
        ));
    let controller = WifiController::new(
        peripherals.WIFI,
        ControllerConfig::default().with_initial_config(Config::Station(station)),
    )
    .expect("wifi init failed");

    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;
    let (stack, runner) = embassy_net::new(
        Interface::station(),
        embassy_net::Config::dhcpv4(Default::default()),
        RESOURCES.init(StackResources::new()),
        seed,
    );

    let buffer = FRAME_BUFFER.init([0u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]);
    let mut ui = KkUi::new(&app::APP, buffer, CANVAS_WIDTH, CANVAS_HEIGHT);
    let status = ui.init();
    info!(
        "kk_ui init: {} canvas={}x{}, broker {}:{}",
        status.as_str(),
        CANVAS_WIDTH,
        CANVAS_HEIGHT,
        mqtt::BROKER_IP,
        mqtt::BROKER_PORT
    );

    spawner.spawn(connection(controller).expect("wifi task"));
    spawner.spawn(net_task(runner).expect("net task"));
    spawner.spawn(mqtt_task(stack, rng).expect("mqtt task"));

    let mut last_log = 0u32;
    let mut frames = 0u32;
    let mut flush_us = 0u64;
    let mut flushes = 0u32;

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

        if ui.take_frame_ready() {
            let started = Instant::now();
            display.flush(ui.frame().buffer());
            flush_us += started.elapsed().as_micros();
            flushes += 1;
            frames += 1;
        }

        if now.wrapping_sub(last_log) >= LOG_INTERVAL_MS {
            last_log = now;
            let average = if flushes == 0 {
                0
            } else {
                flush_us / flushes as u64
            };
            let counts = app::COUNTS.get();
            info!(
                "t={}ms page={} frames={} flush={}us tx={} rx={}",
                now,
                app::page_slot(ui.current_page()),
                frames,
                average,
                counts[0],
                counts[1]
            );
            flush_us = 0;
            flushes = 0;
        }

        Timer::after(TICK).await;
    }
}
