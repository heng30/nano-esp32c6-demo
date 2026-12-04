//! HC-SR04 超声测距：TRIG 打一个 10 µs 高脉冲，ECHO 的高电平宽度就是声波往返时间。
//!
//! 距离按手册的 `µs / 58 = cm` 算（340 m/s、往返除以 2）。测一次是纯忙等读电平：
//! 单核 160 MHz 下轮询的抖动远小于测量误差，不需要 RMT 或输入捕获。
//! 界面读 [`VIEW`] 画动画，读数由 [`Sonar::measure`] 写进去。

use defmt::{info, warn};
use esp_hal::{
    gpio::{Input, Output},
    time::{Duration, Instant},
};
use kk_ui::Shared;

/// TRIG 高电平宽度（手册要求 ≥10 µs）。
const TRIG_PULSE: Duration = Duration::from_micros(10);
/// 等 ECHO 起跳的超时：模块收到触发后几百微秒内就会拉高。
const START_TIMEOUT: Duration = Duration::from_millis(5);
/// 每厘米对应的往返微秒。
const US_PER_CM: u32 = 58;
/// 量程下限（手册 2 cm）。
const MIN_CM: u16 = 2;
/// 量程上限（手册 4 m）。
const MAX_CM: u16 = 400;
/// ECHO 最长等这么久：超过 4 m 的脉冲宽度再加 4 ms 余量，无回波时模块自己会在这之前拉低。
const ECHO_TIMEOUT: Duration = Duration::from_micros((MAX_CM as u64 * US_PER_CM as u64) + 4_000);

/// 一次测量结果。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Reading {
    /// ECHO 高电平宽度（µs）；等起跳失败时为 0。
    pub micros: u32,
    /// 距离（cm），`echo` 为假时无意义。
    pub cm: u16,
    /// 宽度落在量程内：有回波且距离在 2 cm–4 m 之间。
    pub echo: bool,
}

impl Reading {
    /// 还没测过。
    pub const fn idle() -> Self {
        Self {
            micros: 0,
            cm: 0,
            echo: false,
        }
    }
}

/// 界面读的最近一次测量结果。
pub static VIEW: Shared<Reading> = Shared::new(Reading::idle());

/// HC-SR04：TRIG 是纯输出，ECHO 走输入（模块输出 5 V，必须分压后再接）。
pub struct Sonar {
    /// 触发脚。
    trig: Output<'static>,
    /// 回波脚。
    echo: Input<'static>,
}

impl Sonar {
    /// 接管两个引脚；TRIG 先拉到低，免得上电瞬间被当成一次触发。
    pub fn new(mut trig: Output<'static>, echo: Input<'static>) -> Self {
        trig.set_low();
        Self { trig, echo }
    }

    /// 发一次触发、量一次 ECHO 宽度，结果写进 [`VIEW`] 并返回。
    pub fn measure(&mut self) -> Reading {
        self.trig.set_high();
        busy_wait(TRIG_PULSE);
        self.trig.set_low();

        // `rise` 是触发到 ECHO 起跳的时延：真回波的起跳跟声音走（几十到几百微秒），
        // 上千微秒还带固定宽度的那种基本是模块自己的收发射串扰。
        let (echo, micros, reason, rise) = match wait_level(&self.echo, true, START_TIMEOUT) {
            None => (false, 0, "echo never went high", 0),
            Some(delay) => {
                let rise = delay.as_micros() as u32;
                match wait_level(&self.echo, false, ECHO_TIMEOUT) {
                    None => (
                        false,
                        ECHO_TIMEOUT.as_micros() as u32,
                        "echo stuck high",
                        rise,
                    ),
                    Some(width) => {
                        let micros = width.as_micros() as u32;
                        let low = MIN_CM as u32 * US_PER_CM;
                        let high = MAX_CM as u32 * US_PER_CM;
                        if micros >= low && micros <= high {
                            (true, micros, "", rise)
                        } else if micros < low {
                            (false, micros, "echo pulse too short", rise)
                        } else {
                            (false, micros, "out of range", rise)
                        }
                    }
                }
            }
        };
        let reading = Reading {
            micros,
            cm: (micros / US_PER_CM) as u16,
            echo,
        };
        info!(
            "sonar {}cm {}us rise={}us echo={}",
            reading.cm, reading.micros, rise, reading.echo
        );
        if !reading.echo {
            warn!("sonar no echo: {}", reason);
        }
        VIEW.set(reading);
        reading
    }
}

/// 等引脚出现 `high` 电平，返回从进入函数起的等待时长。
fn wait_level(pin: &Input<'_>, high: bool, timeout: Duration) -> Option<Duration> {
    let start = Instant::now();
    loop {
        if pin.is_high() == high {
            return Some(start.elapsed());
        }
        if start.elapsed() > timeout {
            return None;
        }
    }
}

/// 忙等一段时长。
fn busy_wait(duration: Duration) {
    let start = Instant::now();
    while start.elapsed() < duration {}
}
