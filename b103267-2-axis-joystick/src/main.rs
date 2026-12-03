#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

use defmt::info;
use embassy_executor::Spawner;
use embassy_time::{Duration, Timer};
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
    clock::CpuClock,
    gpio::{Input, InputConfig, Pull},
    timer::timg::TimerGroup,
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 主循环节拍；按键消抖和日志分频都按它计数。
const TICK: Duration = Duration::from_millis(20);

/// 按键电平连续这么多拍不变才算稳定（3 拍 = 60ms）。
const DEBOUNCE_TICKS: u8 = 3;

/// 每这么多拍读一次摇杆并打一行日志（5 拍 = 100ms）。
const LOG_EVERY_TICKS: u8 = 5;

/// 开机归零时的采样次数，用于取回中基准。
const CENTER_SAMPLES: u16 = 32;

/// 死区，单位是 ADC 计数（12 位满量程 0..=4095）：实测静止抖动只有 ±16，留 100 已足够。
const DEADZONE: i32 = 100;

/// 归一化输出的满量程，即最大偏移记为 ±1000。
const FULL_SCALE: i32 = 1000;

/// ADC 满量程计数。
const ADC_MAX: i32 = 4095;

/// 缩放用的最小跨度：高端被饱和压到只剩几百计数时也不至于把几百个 LSB 放大到爆炸。
const MIN_SPAN: i32 = 200;

/// 阻塞读一次 ADC：`read_oneshot` 返回 nb 结果，转换期间只可能 WouldBlock。
macro_rules! read_axis {
    ($adc:expr, $pin:expr) => {
        loop {
            if let Ok(value) = $adc.read_oneshot($pin) {
                break value;
            }
        }
    };
}

/// 把原始读数相对归零值的偏移归一化到 -1000..=1000，死区内返回 0。
///
/// 两侧跨度不一样：3.3V 供电的电位器满偏会顶进 `_11dB` 的饱和区，高端只剩两三百计数，
/// 所以各自按“中心到本侧满量程”的距离缩放，否则高端永远到不了满幅。
fn normalize(raw: u16, center: u16) -> i32 {
    let delta = raw as i32 - center as i32;
    if delta.abs() <= DEADZONE {
        return 0;
    }
    let span = if delta > 0 {
        ADC_MAX - center as i32
    } else {
        center as i32
    }
    .max(MIN_SPAN);
    (delta * FULL_SCALE / span).clamp(-FULL_SCALE, FULL_SCALE)
}

/// 把两轴偏移映射成 8 个方向名（两轴都在死区内为 `center`）。
///
/// y 轴以 VRY 电压升高为“下”；若模块装反了，这里把 y 取反即可。
fn direction(x: i32, y: i32) -> &'static str {
    match (x.signum(), y.signum()) {
        (0, 0) => "center",
        (0, -1) => "up",
        (0, 1) => "down",
        (-1, 0) => "left",
        (1, 0) => "right",
        (-1, -1) => "up-left",
        (1, -1) => "up-right",
        (-1, 1) => "down-left",
        (1, 1) => "down-right",
        _ => "cross",
    }
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    // ESP32-C6 只有 GPIO0..GPIO6 是 ADC1，VRX/VRY 必须落在这里
    let mut adc_config = AdcConfig::new();
    let mut vrx = adc_config.enable_pin(peripherals.GPIO0, Attenuation::_11dB);
    let mut vry = adc_config.enable_pin(peripherals.GPIO1, Attenuation::_11dB);
    let mut adc1 = Adc::new(peripherals.ADC1, adc_config);

    // SW 按下时对地闭合，靠内部上拉区分松开
    let button = Input::new(
        peripherals.GPIO18,
        InputConfig::default().with_pull(Pull::Up),
    );

    // 机械电位器的中点不会刚好是量程一半，开机遇一次取平均当基准
    let mut sum_x = 0u32;
    let mut sum_y = 0u32;
    for _ in 0..CENTER_SAMPLES {
        sum_x += read_axis!(adc1, &mut vrx) as u32;
        sum_y += read_axis!(adc1, &mut vry) as u32;
    }
    let center_x = (sum_x / CENTER_SAMPLES as u32) as u16;
    let center_y = (sum_y / CENTER_SAMPLES as u32) as u16;
    info!("joystick center x={} y={}", center_x, center_y);

    let mut raw_level = button.is_low();
    let mut stable_pressed = raw_level;
    let mut same_ticks = 0u8;
    let mut log_countdown = LOG_EVERY_TICKS;

    loop {
        // 只在电平真正翻转时打日志，避免每拍刷一行
        let level = button.is_low();
        if level == raw_level {
            same_ticks = same_ticks.saturating_add(1);
        } else {
            raw_level = level;
            same_ticks = 0;
        }
        if raw_level != stable_pressed && same_ticks >= DEBOUNCE_TICKS {
            stable_pressed = raw_level;
            info!(
                "button {}",
                if stable_pressed {
                    "pressed"
                } else {
                    "released"
                }
            );
        }

        log_countdown -= 1;
        if log_countdown == 0 {
            log_countdown = LOG_EVERY_TICKS;
            let raw_x = read_axis!(adc1, &mut vrx);
            let raw_y = read_axis!(adc1, &mut vry);
            let x = normalize(raw_x, center_x);
            let y = normalize(raw_y, center_y);
            info!(
                "x={} y={} raw_x={} raw_y={} dir={} sw={}",
                x,
                y,
                raw_x,
                raw_y,
                direction(x, y),
                stable_pressed
            );
        }

        Timer::after(TICK).await;
    }
}
