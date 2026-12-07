//! 声音传感器：3 脚数字模块（`GND` / `VCC` / `OUT` + 3362 微调电位器）→「现在吵不吵」。
//!
//! 模块板上的麦克风放大后经比较器跟电位器定的门限比，`OUT` 直接出高低电平：
//! 门限在硬件上调，固件只读电平、做消抖。声音是脉冲式的，消抖后还要再保持一小段
//! 才够屏上的动画看清楚。

use defmt::info;
use esp_hal::gpio::{Input, Level};

/// `OUT` 处于这一电平时表示超过门限；模块是比较器输出，有声音时拉低。
/// 接的模块若反过来（有声音反而为高），把这里改成 `Level::High`。
const ACTIVE_LEVEL: Level = Level::Low;
/// 翻转状态需要的连续一致拍数；主循环 5 ms 一拍，合计 10 ms。
const DEBOUNCE_TICKS: u8 = 2;
/// 「还在响」的保持拍数：40 拍 = 200 ms，短促一声也能在屏上看见。
const HOLD_TICKS: u8 = 40;

/// 声音传感器。
pub struct SoundSensor {
    /// 模块的数字输出脚。
    pin: Input<'static>,
    /// 消抖后的稳定状态：`true` 表示超过门限。
    active: bool,
    /// 与稳定状态相反的连续读数拍数。
    pending: u8,
    /// 保持窗口里还剩几拍。
    hold: u8,
}

impl SoundSensor {
    /// 建传感器并打一行开机电平：安静时它应当是 `active=false`（模块悬空则靠内部上拉）。
    pub fn new(pin: Input<'static>) -> Self {
        info!(
            "sound out active={} (trimmer sets the threshold, swap ACTIVE_LEVEL if inverted)",
            pin.level() == ACTIVE_LEVEL
        );
        Self {
            pin,
            active: false,
            pending: 0,
            hold: 0,
        }
    }

    /// 最近一拍的原始电平：`true` 表示 `OUT` 此刻在 `ACTIVE_LEVEL`（不去抖、不保持）。
    /// 调电位器时看它翻转，比看消抖后的状态直观得多。
    pub fn level_active(&self) -> bool {
        self.pin.level() == ACTIVE_LEVEL
    }

    /// 采一拍，返回「有声音」的状态（消抖 + 200 ms 保持）；边沿翻转时打一行日志。
    pub fn read(&mut self) -> bool {
        let raw = self.pin.level() == ACTIVE_LEVEL;
        if raw == self.active {
            self.pending = 0;
        } else {
            self.pending += 1;
            if self.pending >= DEBOUNCE_TICKS {
                self.pending = 0;
                self.active = raw;
                info!("sound {}", if raw { "loud" } else { "silent" });
            }
        }
        if self.active {
            self.hold = HOLD_TICKS;
        } else if self.hold > 0 {
            self.hold -= 1;
        }
        self.active || self.hold > 0
    }
}
