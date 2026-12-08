//! SSD1306 128×64 OLED + B103267 双轴摇杆 + 整流桥（4×1N4007）。
//!
//! 屏是 7 针 SPI 模块（SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11），
//! 摇杆两轴出方向键、按下当确定键（VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21）。
//! 交流源是 LEDC 低速定时器 0 的两路互补通道（AC1=GPIO7 / AC2=GPIO6），差模经两只 10 kΩ
//! 与跨接的 1 µF 滤成 1 Hz 正弦，进整流桥后落在 GPIO4（ADC1_CH4）上被每拍读一次。
//! 画布就是屏的 GDDRAM：128×64 的 1 bit 帧缓冲整块一次递交，不放大也不转位序。
//! 页面与设置项在 `app.rs`，交流源与总线上格式在 `ac.rs`，输入在 `joystick.rs`，
//! 屏驱动在 `display.rs`。

#![no_std]
#![no_main]

mod ac;
mod app;
mod display;
mod joystick;

use defmt::info;
use embassy_executor::Spawner;
use esp_hal::{
    analog::adc::{Adc, AdcCalCurve, AdcConfig, Attenuation},
    clock::CpuClock,
    delay::Delay,
    gpio::{DriveMode, Input, InputConfig, Level, Output, OutputConfig, Pull},
    ledc::{
        LSGlobalClkSource, Ledc, LowSpeed,
        channel::{self, ChannelHW, ChannelIFace},
        timer::{self, TimerIFace},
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
/// PWM 分辨率：8 bit（256 级），正弦的占空比台阶就够细了。
const PWM_DUTY: timer::config::Duty = timer::config::Duty::Duty8Bit;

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

    // 交流源：同一个定时器的两路通道出互补占空比，差模才是双极性正弦。
    let mut ledc = Ledc::new(peripherals.LEDC);
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
    let mut ac_timer = ledc.timer::<LowSpeed>(timer::Number::Timer0);
    ac_timer
        .configure(timer::config::Config {
            duty: PWM_DUTY,
            clock_source: timer::LSClockSource::APBClk,
            frequency: Rate::from_hz(ac::PWM_FREQ_HZ),
        })
        .expect("ledc timer");
    let mut ac_a = ledc.channel(channel::Number::Channel0, peripherals.GPIO7);
    ac_a.configure(channel::config::Config {
        timer: &ac_timer,
        duty_pct: 50,
        drive_mode: DriveMode::PushPull,
    })
    .expect("ledc channel ac1");
    let mut ac_b = ledc.channel(channel::Number::Channel1, peripherals.GPIO6);
    ac_b.configure(channel::config::Config {
        timer: &ac_timer,
        duty_pct: 50,
        drive_mode: DriveMode::PushPull,
    })
    .expect("ledc channel ac2");
    info!(
        "ac source ready: pwm={}Hz req, ac={}Hz, mid=127",
        ac::PWM_FREQ_HZ,
        ac::AC_HZ
    );
    // 相位自检：0 / 1/4 / 1/2 周期的占空比应该是中点、满、空（或反过来）。
    for ms in [0u32, ac::PERIOD_MS / 4, ac::PERIOD_MS / 2] {
        let (a, b) = ac::duties(ms);
        info!("ac duty at {}ms: ac1={} ac2={}", ms, a, b);
    }

    // 摇杆：C6 只有 GPIO0–GPIO6 是 ADC1 通道；SW 是纯机械开关，必须开内部上拉。
    let mut adc_config = AdcConfig::new();
    let vrx = adc_config.enable_pin(peripherals.GPIO2, Attenuation::_11dB);
    let vry = adc_config.enable_pin(peripherals.GPIO3, Attenuation::_11dB);
    // 整流桥的正极落在 GPIO4（ADC1_CH4）；带校准曲线读出来就是毫伏，不用自己凑满量程。
    let mut dc_pin =
        adc_config.enable_pin_with_cal::<_, AdcCalCurve<_>>(peripherals.GPIO4, ac::ATTENUATION);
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

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;

        // 交流源这一拍的占空比；两路互补，差模绕中点摆。
        let (duty_a, duty_b) = ac::duties(now);
        ac_a.set_duty_hw(duty_a);
        ac_b.set_duty_hw(duty_b);

        // 整流桥输出的瞬时毫伏：ADC1 归摇杆独占，这里借它分时读。
        let mv = loop {
            if let Ok(value) = joystick.adc().read_oneshot(&mut dc_pin) {
                break value;
            }
        };
        app::DC_MV.set(mv);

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
                "t={}ms page={} sel={} dialog={} dc={}mv frames={} flush={}us",
                now,
                app::page_slot(ui.current_page()),
                ui.selected_index(),
                ui.dialog_open(),
                mv,
                frames,
                average
            );
            flush_us = 0;
            flushes = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
