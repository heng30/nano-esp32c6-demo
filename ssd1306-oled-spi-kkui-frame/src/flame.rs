//! 火焰传感器：3 脚数字模块（`GND` / `VCC` / `DO` + 3362 微调电位器）→「现在有没有火苗」。
//!
//! 模块板上的比较器把光敏管的电流跟电位器定的门限比，`DO` 直接出高低电平：
//! 门限在硬件上调，固件只读电平、做消抖，不再需要基线、噪声和迟滞。

use defmt::info;
use esp_hal::gpio::{Input, Level};

/// `DO` 处于这一电平时表示看到火苗；模块是反相比较器，有火时拉低。
/// 接的模块若反过来（有火反而为高），把这里改成 `Level::High`。
const ACTIVE_LEVEL: Level = Level::Low;
/// 翻转状态需要的连续一致拍数；主循环 5 ms 一拍，合计 15 ms。
const DEBOUNCE_TICKS: u8 = 3;

/// 火焰传感器。
pub struct FlameSensor {
    /// 模块的数字输出脚（GPIO4）。
    pin: Input<'static>,
    /// 消抖后的稳定状态：`true` 表示有火苗。
    lit: bool,
    /// 与稳定状态相反的连续读数拍数。
    pending: u8,
}

impl FlameSensor {
    /// 建传感器并打一行开机电平：没有火源时它应当是 `active=false`（模块悬空则靠内部上拉）。
    pub fn new(pin: Input<'static>) -> Self {
        info!(
            "flame do active={} (trimmer sets the threshold, swap ACTIVE_LEVEL if inverted)",
            pin.level() == ACTIVE_LEVEL
        );
        Self {
            pin,
            lit: false,
            pending: 0,
        }
    }

    /// 最近一拍的原始电平：`true` 表示 `DO` 此刻在 `ACTIVE_LEVEL`（不去抖）。
    /// 调电位器时看它翻转，比看消抖后的状态直观得多。
    pub fn level_active(&self) -> bool {
        self.pin.level() == ACTIVE_LEVEL
    }

    /// 采一拍，返回消抖后的「有火苗」状态；状态翻转时打一行日志。
    pub fn read(&mut self) -> bool {
        let raw = self.pin.level() == ACTIVE_LEVEL;
        if raw == self.lit {
            self.pending = 0;
            return self.lit;
        }
        self.pending += 1;
        if self.pending >= DEBOUNCE_TICKS {
            self.pending = 0;
            self.lit = raw;
            info!("flame {}", if raw { "detected" } else { "out" });
        }
        self.lit
    }
}
