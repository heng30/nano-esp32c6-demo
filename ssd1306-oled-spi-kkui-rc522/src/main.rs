//! SSD1306 128×64 OLED + B103267 摇杆 + RC522 IC 卡读写。
//!
//! 屏是 7 针 SPI 模块（SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11），
//! 摇杆两轴出方向键、按下当确定键（VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21）；
//! RC522 与屏共用 SPI2（C6 的 SPI0/1 被 flash 独占），MISO=GPIO5 / CS=GPIO4 / RST=GPIO0，
//! IRQ 不接——驱动靠 MFRC522 内部定时器轮询。页面里摇杆上下切读 / 寻卡 / 写 / 清空模式：
//! 读每 250 ms 自动轮询，寻卡、写、清空只在按下确定键时跑一轮。
//! 页面与共享状态在 `app.rs`，一轮读卡在 `card.rs`，读卡器驱动在 `rc522.rs`，
//! 输入设备在 `joystick.rs`，屏驱动在 `display.rs`。

#![no_std]
#![no_main]

mod app;
mod card;
mod display;
mod joystick;

use core::cell::RefCell;

use defmt::{info, warn};
use embassy_executor::Spawner;
use embedded_hal::delay::DelayNs;
use embedded_hal_bus::spi::RefCellDevice;
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    clock::CpuClock,
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
};
use kk_ui::{Frame, Input as UiInput, KkUi, Stage};
use mfrc522::{Mfrc522, comm::blocking::spi::SpiInterface};
use panic_rtt_target as _;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// 逻辑画布宽度（像素），与屏宽一致。
const CANVAS_WIDTH: i16 = display::WIDTH as i16;
/// 逻辑画布高度（像素），与屏高一致。
const CANVAS_HEIGHT: i16 = display::HEIGHT as i16;
/// SPI 时钟：两片共用一条总线。RC522 手册标称 10 MHz，但面包板 / 长线上的连续 FIFO
/// 读写很容易出错（寄存器单读正常、发帧就坏），先按 1 MHz 跑。
const SPI_FREQ_MHZ: u32 = 1;
/// 开机连读 VersionReg 的次数，用来量化 SPI 链路质量。
const VERSION_PROBES: u32 = 100;
/// 主循环节拍。
const TICK_MS: u32 = 5;
/// 探测间隔：不管有没有卡都按这个节奏确认卡还在不在，但只是寻卡、不读块。
const CARD_PROBE_MS: u32 = 500;
/// 状态统计日志的间隔。
const LOG_INTERVAL_MS: u32 = 5000;
/// 开机直接进读卡页：这个示例只有一个主功能，省得每次都摇摇杆。
const AUTO_ENTER_IC: bool = true;

/// 帧缓冲：`width * ceil(height / 8)` 字节，由 UI 独占。
static FRAME_BUFFER: StaticCell<[u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]> =
    StaticCell::new();
/// 屏与 RC522 共用的一条 SPI2 总线。
static SPI_BUS: StaticCell<display::Bus> = StaticCell::new();

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let mut delay = Delay::new();

    // 接线见 README：屏 SCLK=GPIO18、MOSI=GPIO19，RC522 再借 MISO=GPIO5。
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(SPI_FREQ_MHZ)),
    )
    .expect("spi config")
    .with_sck(peripherals.GPIO18)
    .with_mosi(peripherals.GPIO19)
    .with_miso(peripherals.GPIO5);
    let bus = SPI_BUS.init(RefCell::new(spi));

    let mut display = display::Display::new(
        bus,
        Output::new(peripherals.GPIO10, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO20, Level::High, OutputConfig::default()),
        Output::new(peripherals.GPIO11, Level::High, OutputConfig::default()),
        &mut delay,
    );

    // RC522 是 3.3 V 器件，CS 低有效、RST 低有效；IRQ 脚不用。
    // 驱动的 init() 只做软复位，硬复位由这里拉 RST 完成。
    let mut rc522_rst = Output::new(peripherals.GPIO0, Level::High, OutputConfig::default());
    rc522_rst.set_low();
    delay.delay_millis(10);
    rc522_rst.set_high();
    delay.delay_millis(50);

    let device = RefCellDevice::new(
        bus,
        Output::new(peripherals.GPIO4, Level::High, OutputConfig::default()),
        Delay::new(),
    )
    .expect("rc522 cs pin");
    // MFrc522 要求两次 SPI 事务之间 NSS 至少高 50 ns；release 下不加延时会把连续写
    // FIFO 的帧写坏，表现就是寄存器读得出、卡永远没应答。
    let mut tx_delay = Delay::new();
    let comm = SpiInterface::new(device).with_delay(move || tx_delay.delay_us(1));
    // SPI 没通时不要把整个示例打死：屏还能用，页面上会一直报 NO CARD。
    let mut reader = match Mfrc522::new(comm).init() {
        Ok(reader) => Some(reader),
        Err(_) => {
            warn!("rc522 init failed, check CS / MISO / 3V3");
            None
        }
    };
    if let Some(reader) = reader.as_mut() {
        // 0x91/0x92 才是 MFRC522；全 0 或全 1 说明 MISO 上没有东西在应答。
        match reader.version() {
            Ok(version) => info!("rc522 ready version={:02x}", version),
            Err(_) => warn!("rc522 not responding, check CS / MISO / 3V3"),
        }
        // 连读 VersionReg 100 次：读满说明 SPI 链路可信，读不满就是总线本身有问题。
        let mut ok = 0u32;
        for _ in 0..VERSION_PROBES {
            if matches!(reader.version(), Ok(0x91 | 0x92)) {
                ok += 1;
            }
        }
        info!("rc522 spi check {}/{} ok", ok, VERSION_PROBES);
    }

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

    if AUTO_ENTER_IC {
        ui.navigate_to(&app::ROUTE_IC, 0);
    }

    let mut last_poll = 0u32;
    // 读卡结果只在变化时打一行，否则每 250 ms 刷一条把别的日志淹掉。
    let mut last_card = (false, app::OpResult::Idle, "");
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

        // 只在 IC 卡页碰读卡器：别的页面上没必要占着 SPI 总线。
        // 有卡之后不再自动读块，但按间隔继续确认卡还在不在，这样卡拿走能马上提示。
        if app::page_slot(ui.current_page()) == app::IC_SLOT {
            let requested = app::REQ.get().is_some();
            if requested || now.wrapping_sub(last_poll) >= CARD_PROBE_MS {
                last_poll = now;
                if let Some(reader) = reader.as_mut() {
                    card::session(reader, now);
                }
                let view = app::VIEW.get();
                let key = (view.present, view.result, view.detail);
                if key != last_card {
                    last_card = key;
                    info!(
                        "card mode={} present={} result={} detail={} uid={:02x}{:02x}{:02x}{:02x}",
                        app::MODE.get(),
                        view.present,
                        view.result,
                        view.detail,
                        view.uid[0],
                        view.uid[1],
                        view.uid[2],
                        view.uid[3]
                    );
                }
            }
        } else {
            app::REQ.set(None);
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
