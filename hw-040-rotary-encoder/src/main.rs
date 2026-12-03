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
    clock::CpuClock,
    gpio::{Input, InputConfig, Pull},
    timer::timg::TimerGroup,
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 主循环节拍。编码器是纯机械触点在轮流断开，1ms 采样足够跟上手动的转速。
const TICK: Duration = Duration::from_millis(1);

/// 按键电平连续这么多拍不变才算稳定（5 拍 = 5ms）。
const DEBOUNCE_TICKS: u8 = 5;

/// 一个卡位对应的相位变化次数。
///
/// 手册按 4 步写（00→10→11→01→00），但这颗 HW-040 实测是半周期编码器：
/// 一格只走过 2 步，照 4 步折算就变成拧两格才计一格。
const DETENT_STEPS: i16 = 2;

/// 相位跳变表：索引 = `上一拍状态 << 2 | 当前状态`，状态 = `CLK << 1 | DT`。
/// 合法的相邻相位只差一位：手册《KY-040 Rotary encoder》§Encoding 里顺时针是 A(CLK) 先变
/// （00→10→11→01→00），对应状态 0→2→3→1→0 得 +1；逆时针 B(DT) 先变得 -1；跳两位的毛刺记 0。
const TRANSITIONS: [i8; 16] = [
    0, -1, 1, 0, //
    1, 0, 0, -1, //
    -1, 0, 0, 1, //
    0, 1, -1, 0,
];

/// 读一次两相电平，压成 2 位相位码。
fn phase(clk: &Input<'_>, dt: &Input<'_>) -> usize {
    (clk.is_high() as usize) << 1 | dt.is_high() as usize
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    // 模块自带上拉，但内部上拉开着更稳，反正不花钱
    let input = InputConfig::default().with_pull(Pull::Up);
    let clk = Input::new(peripherals.GPIO0, input);
    let dt = Input::new(peripherals.GPIO1, input);
    let button = Input::new(peripherals.GPIO18, input);

    let mut prev = phase(&clk, &dt);
    let mut quarters = 0i16;
    let mut position = 0i32;

    let mut raw_level = button.is_low();
    let mut stable_pressed = raw_level;
    let mut same_ticks = 0u8;

    info!("rotary encoder ready clk=0 dt=0 sw=1");

    loop {
        let cur = phase(&clk, &dt);
        if cur != prev {
            let step = TRANSITIONS[prev << 2 | cur];
            prev = cur;
            // 两次采样间跳过了整个卡位（转太快）时表里给 0，宁可丢一步也不乱计数
            quarters += step as i16;
            if quarters >= DETENT_STEPS {
                quarters -= DETENT_STEPS;
                position += 1;
                info!("position={} dir=clockwise", position);
            } else if quarters <= -DETENT_STEPS {
                quarters += DETENT_STEPS;
                position -= 1;
                info!("position={} dir=counter-clockwise", position);
            }
        }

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
                "button {} position={}",
                if stable_pressed {
                    "pressed"
                } else {
                    "released"
                },
                position
            );
        }

        Timer::after(TICK).await;
    }
}
