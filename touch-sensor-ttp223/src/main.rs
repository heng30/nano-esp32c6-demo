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
    rmt::Rmt,
    time::Rate,
    timer::timg::TimerGroup,
};
use esp_hal_smartled::{RmtSmartLeds, buffer_size, color_order};
use panic_rtt_target as _;
use smart_leds_trait::{RGB8, SmartLedsWrite};

esp_bootloader_esp_idf::esp_app_desc!();

/// 轮询节拍；手势时长都按它累计。
const TICK_MS: u32 = 10;

/// 电平连续这么多拍不变才算稳定（4 拍 = 40ms）。TTP223 内部已有一段响应延迟，
/// 这里只兜模块输出在手指临界位置时的抖动。
const DEBOUNCE_TICKS: u8 = 4;

/// 按住超过这么久算长按（松手时判定）。
const LONG_MS: u32 = 600;

/// 两次短按的间隔小于这么久算双击；超时则把待定的那次判成短按。
const DOUBLE_MS: u32 = 300;

/// 触摸时点亮的颜色（亮度压到 1/8 左右，WS2812B 全亮太刺眼）。
const TOUCH_COLOR: RGB8 = RGB8 { r: 0, g: 24, b: 8 };

/// 熄灭。
const IDLE_COLOR: RGB8 = RGB8 { r: 0, g: 0, b: 0 };

/// 灯与触摸的关系：`Follow` 摸到就亮，`Latch` 由短按切出常亮/常灭。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// 跟随触摸电平。
    Follow,
    /// 自锁：短按一次切开关，手松开也不变。
    Latch,
}

impl Mode {
    /// 日志里用的名字。
    fn name(self) -> &'static str {
        match self {
            Mode::Follow => "follow",
            Mode::Latch => "latch",
        }
    }
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    // SIG 是推挽数字输出，摸到为高；内部下拉只影响模块没插好时的读数
    let sig = Input::new(
        peripherals.GPIO18,
        InputConfig::default().with_pull(Pull::Down),
    );

    let freq = Rate::from_mhz(80);
    let rmt = Rmt::new(peripherals.RMT, freq).expect("RMT init failed");
    let mut led = RmtSmartLeds::<{ buffer_size::<RGB8>(1) }, _, RGB8, color_order::Grb>::new(
        esp_hal_smartled::WS2812B_TIMING,
        rmt.channel0,
        peripherals.GPIO8,
        freq,
    )
    .expect("LED init failed");

    let mut raw_touched = sig.is_high();
    let mut stable_touched = raw_touched;
    let mut same_ticks = 0u8;
    info!("touch sensor ready sig={}", raw_touched);

    // 毫秒累计时钟（u32 约 49 天回绕，差值计算不受影响）
    let mut now_ms: u32 = 0;
    // 当前这次按下的起点
    let mut press_ms: u32 = 0;
    // 已松手但还没等到第二击的短按时刻
    let mut pending_ms: Option<u32> = None;
    let mut mode = Mode::Follow;
    let mut latch = false;
    let mut lit = false;

    loop {
        let level = sig.is_high();
        if level == raw_touched {
            same_ticks = same_ticks.saturating_add(1);
        } else {
            raw_touched = level;
            same_ticks = 0;
        }

        if raw_touched != stable_touched && same_ticks >= DEBOUNCE_TICKS {
            stable_touched = raw_touched;
            let held = now_ms.wrapping_sub(press_ms);
            if stable_touched {
                press_ms = now_ms;
                info!("touch pressed");
            } else if held >= LONG_MS {
                // 长按直接取消待定短按，免得松手后还冒出一行 short press
                pending_ms = None;
                mode = Mode::Follow;
                info!("long press held={}ms mode={}", held, mode.name());
            } else if pending_ms.is_some() {
                pending_ms = None;
                info!("double click held={}ms mode={}", held, mode.name());
            } else {
                pending_ms = Some(now_ms);
            }
        }

        // 第一击等到超时还没来第二击：判成短按，切自锁开关
        if pending_ms.is_some_and(|t| now_ms.wrapping_sub(t) >= DOUBLE_MS) {
            pending_ms = None;
            if mode == Mode::Follow {
                mode = Mode::Latch;
                latch = true;
            } else {
                latch = !latch;
            }
            info!("short press mode={} latch={}", mode.name(), latch);
        }

        // RMT 一次传输上千微秒，只在状态变化时写，别每个节拍都刷
        let want = match mode {
            Mode::Follow => stable_touched,
            Mode::Latch => latch,
        };
        if want != lit {
            lit = want;
            led.write([if lit { TOUCH_COLOR } else { IDLE_COLOR }].into_iter())
                .unwrap();
        }

        Timer::after(Duration::from_millis(TICK_MS as u64)).await;
        now_ms = now_ms.wrapping_add(TICK_MS);
    }
}
