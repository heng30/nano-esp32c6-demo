//! SSD1306 128×64 OLED + B103267 双轴摇杆 + 直流电机 + kk-ui-rs。
//!
//! 屏是 7 针 SPI 模块（SCLK=GPIO18 / MOSI=GPIO19 / RES=GPIO20 / DC=GPIO10 / CS=GPIO11），
//! 摇杆两轴出方向键、按下当确定键（VRX=GPIO2 / VRY=GPIO3 / SW=GPIO21）；
//! 电机走 LEDC 通道 0（PWM=GPIO7）推一只低边 MOSFET，只能单向调速。
//! 停在电机页时摇杆 Y 轴当调速手柄：上推加速、下推减速、松手保持当前占空比，
//! 同一拍写进 LEDC 与 `app::MOTOR_DUTY`，屏上的叶轮和真电机一起转。
//! 画布就是屏的 GDDRAM：128×64 的 1 bit 帧缓冲整块一次递交，不放大也不转位序。
//! 页面与设置项在 `app.rs`，输入设备在 `joystick.rs`，屏驱动在 `display.rs`。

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
    gpio::{DriveMode, Input, InputConfig, Level, Output, OutputConfig, Pull},
    ledc::{
        LSGlobalClkSource, Ledc, LowSpeed,
        channel::{self, ChannelIFace},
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
/// 占空比满量程，与 `app::MOTOR_DUTY` 的单位一致（千分之一）。
const DUTY_FULL: i32 = 1000;
/// 调速速率：摇杆满偏时每毫秒改多少单位（`/500` ⇒ 从 0 到满约 0.5 s）。
const SPEED_RATE_DIV: i32 = 500;
/// 叶轮相位每前进一步要累积的 `占空比单位 × 毫秒`。
const PHASE_DIV: u32 = 3000;
/// PWM 频率的**请求值**：10 kHz。esp-hal 在 ESP32-C6 上把 APB 当成 40 MHz（实际 80 MHz），
/// 引脚上真实频率是请求值的两倍，所以这里是 20 kHz——正好在听觉之外，电机不啸叫。
/// 占空比是按比例算的，这个 2× 不影响调速，只影响开关噪声的落点。
/// 低边三极管（S9013）顶不住这个频率：它关断只靠 BE 结放电、十几微秒才断，
/// 20 kHz 周期只有 50 µs，低占空比的脉冲会被吃掉大半，而且不饱和时严重发烫；
/// 换低边 MOSFET（AO3400 之类）才敢用这个频率。仍用三极管就把这里改成 1_000。
const PWM_FREQ_HZ: u32 = 10_000;
/// PWM 分辨率：10 bit（1024 级），一路调速绰绰有余。
const PWM_DUTY: timer::config::Duty = timer::config::Duty::Duty10Bit;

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

    // 电机：LEDC 通道 0 在 GPIO7 上出占空比，上电先写 0，不让电机开机抽一下。
    let mut ledc = Ledc::new(peripherals.LEDC);
    ledc.set_global_slow_clock(LSGlobalClkSource::APBClk);
    let mut motor_timer = ledc.timer::<LowSpeed>(timer::Number::Timer0);
    motor_timer
        .configure(timer::config::Config {
            duty: PWM_DUTY,
            clock_source: timer::LSClockSource::APBClk,
            frequency: Rate::from_hz(PWM_FREQ_HZ),
        })
        .expect("ledc timer");
    let mut motor_channel = ledc.channel(channel::Number::Channel0, peripherals.GPIO7);
    motor_channel
        .configure(channel::config::Config {
            timer: &motor_timer,
            duty_pct: 0,
            drive_mode: DriveMode::PushPull,
        })
        .expect("ledc channel");
    info!("motor pwm ready {}Hz", PWM_FREQ_HZ);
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
    let mut last_now = 0u32;
    let mut duty = 0i32;
    let mut angle_acc = 0u32;
    let mut pct_written = 0u8;

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;
        // 开机第一拍的 dt 是「上电到这一拍」的整段时长，夹一下免得占空比一步跳满。
        let dt = now.wrapping_sub(last_now).min(50);
        last_now = now;

        let keys = joystick.keys();
        let y = joystick.axis_y();

        // 只在电机页响应摇杆：菜单里推摇杆是导航，不该让电机跟着抽。
        if y != 0 && app::page_slot(ui.current_page()) == app::MOTOR_SLOT {
            // 摇杆 Y 向上是负值，所以减；松手回中（y = 0）保持当前占空比。
            duty = (duty - y * dt as i32 / SPEED_RATE_DIV).clamp(0, DUTY_FULL);
        }
        let pct = ((duty + 5) / 10) as u8;
        if pct != pct_written {
            motor_channel.set_duty(pct).expect("ledc duty");
            pct_written = pct;
        }
        // 叶轮相位按「占空比 × 时间」累积，小占空比下也是一步一步走而不是被整除吃掉。
        angle_acc = angle_acc.wrapping_add(duty as u32 * dt);
        app::MOTOR_DUTY.set(duty);
        app::MOTOR_PHASE.set((angle_acc / PHASE_DIV % app::BLADE_POINTS.len() as u32) as u16);

        // 库不持有时钟：这一拍的耗时由应用测好再喂进统计。
        let started = Instant::now();
        ui.update(
            now,
            UiInput {
                keys,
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
                "t={}ms page={} sel={} dialog={} duty_pct={} frames={} flush={}us",
                now,
                app::page_slot(ui.current_page()),
                ui.selected_index(),
                ui.dialog_open(),
                pct,
                frames,
                average
            );
            flush_us = 0;
            flushes = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
