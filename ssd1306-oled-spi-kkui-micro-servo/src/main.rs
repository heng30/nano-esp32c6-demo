//! SSD1306 128×64 OLED + B103267 双轴摇杆 + SG90 舵机 + kk-ui-rs。
//!
//! 屏是 7 针 SPI 模块，摇杆两轴出方向键、按下当确定键；SG90 的信号脚挂在 LEDC 通道 0 上，
//! 由 50 Hz 定时器出 0.86–4.30 ms 脉宽。停在伺服页时把摇杆 X 轴的绝对位置折算成 0–180°，
//! 同一拍写进 PWM 与 `app::SERVO_DEG`，屏上的转臂和真舵机一起动。
//! 画布就是屏的 GDDRAM：128×64 的 1 bit 帧缓冲整块一次递交，不放大也不转位序。
//! 页面与设置项在 `app.rs`，舵机驱动是 `esp-hal-servo` crate，输入设备在 `joystick.rs`，
//! 屏驱动在 `display.rs`。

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
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    ledc::{Ledc, LowSpeed, channel, timer},
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
};
use esp_hal_servo::{Servo, ServoConfig};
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
/// 角度迟滞（度）：ADC 末位和手指抖动不该每一拍都去推一次舵机，否则它只会原地嗡嗡。
const SERVO_HYST_DEG: i32 = 2;
/// 舵机 PWM 频率：请求值写成 **25 Hz**，实测引脚上跑的才是标准 **50 Hz**（周期 20 ms）。
/// 原因是 esp-hal 在 ESP32-C6 上把 APB 当成 40 MHz（`ls_freq_hw`），实际是 80 MHz：
/// 它算出的分频值使实际频率总是请求值的两倍，而占空比又按请求频率折算，
/// 所以**引脚上真实脉宽 = `pulse_width_ns` 的一半**（实测计数器回绕周期 10 ms @ 请求 50 Hz）。
const SERVO_FREQ_HZ: u32 = 25;
/// 舵机行程（度）。
const SERVO_MAX_DEG: u32 = 180;
/// 控制脉宽窗口 **（库的标称值，不是引脚上的真实脉宽）**：实测 860–4300 µs 标称对应 0–180°，
/// 引脚上实际是 430–2150 µs——正好是 SG90 手册的 0.5–2.5 ms。
/// 换舵机只改这里，代码不用动。
const SERVO_PULSE_NS: core::ops::Range<u32> = 860_000..4_300_000;

/// 舵机定时器：`esp-hal-servo` 要 `&'static Timer`，所以放静态区。
static SERVO_TIMER: StaticCell<timer::Timer<'static, LowSpeed>> = StaticCell::new();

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

    // SG90：LEDC 通道 0 出 50 Hz 脉宽，角度换算交给 `esp-hal-servo` 的 ServoConfig。
    let mut ledc = Ledc::new(peripherals.LEDC);
    let servo_config = ServoConfig {
        max_angle: SERVO_MAX_DEG as f32,
        frequency: Rate::from_hz(SERVO_FREQ_HZ),
        pulse_width_ns: SERVO_PULSE_NS,
        ..ServoConfig::sg90(timer::config::Duty::Duty11Bit)
    };
    let servo_timer = SERVO_TIMER.init(
        servo_config
            .configure_timer::<LowSpeed>(
                &mut ledc,
                timer::Number::Timer0,
                timer::LSClockSource::APBClk,
            )
            .expect("ledc timer"),
    );
    let mut servo = Servo::new(
        "sg90",
        servo_config,
        &mut ledc,
        servo_timer,
        channel::Number::Channel0,
        peripherals.GPIO7,
    )
    .expect("ledc channel");
    // 上电先摆到中点，别让舵机从占空比 0 起跳时往一头撞。
    servo.set_angle(app::SERVO_DEG.get() as f32);
    info!("sg90 ready span={}deg", SERVO_MAX_DEG);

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

        // 只在伺服页跟着摇杆走：菜单里推摇杆不该让舵机跟着抽。
        if app::page_slot(ui.current_page()) == app::SERVO_SLOT {
            let deg = app::angle_from_x(joystick.axis_x());
            if (deg - app::SERVO_DEG.get()).abs() > SERVO_HYST_DEG {
                app::SERVO_DEG.set(deg);
                servo.set_angle(deg as f32);
            }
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
                "t={}ms page={} sel={} dialog={} deg={} frames={} flush={}us",
                now,
                app::page_slot(ui.current_page()),
                ui.selected_index(),
                ui.dialog_open(),
                app::SERVO_DEG.get(),
                frames,
                average
            );
            flush_us = 0;
            flushes = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
