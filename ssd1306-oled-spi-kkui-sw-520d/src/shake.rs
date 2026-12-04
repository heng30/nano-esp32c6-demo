//! SW-520D 滚珠震动开关 → 「现在的震动强度 0..=100」。
//!
//! 两个脚的滚珠开关：一脚接 GND、一脚接 GPIO4 并开内部上拉。静止时滚珠落定、电平恒定；
//! 晃动时滚珠在两颗导针之间跳，电平跟着翻来翻去。所以判据是「一个窗口里电平翻了几次」，
//! 而不是电平本身是高还是低——开关装反、静止时是导通还是断开都不影响读数。
//! 手册见 `doc/sw-520d.pdf`：静止在导通角度内是长通，超出角度就长断，只有晃动力够时才出脉冲。

use defmt::info;
use esp_hal::gpio::Input;

/// 统计窗口的拍数：主循环 5 ms 一拍，20 拍 = 100 ms。
const WINDOW_TICKS: u16 = 20;
/// 一个窗口里翻这么多次就算满幅（100）：5 ms 采样下相当于 120 Hz 的抖动。
const SATURATE_EDGES: u16 = 12;
/// 每个窗口强度最多掉这么多：手停下来约 0.7 s 回零。
const DECAY: i32 = 15;
/// 强度到这个值算「在震」，只在跨越时打日志，免得 100 ms 一行。
const ACTIVE_LEVEL: i32 = 20;
/// 满幅强度。
const FULL_LEVEL: i32 = 100;

/// 震动开关读出的强度。
pub struct ShakeSensor {
    /// 开关所在的数字脚（GPIO4，内部上拉）。
    pin: Input<'static>,
    /// 上一拍的电平，用来数边沿。
    last: bool,
    /// 本窗口已累计的边沿数。
    edges: u16,
    /// 本窗口已过的拍数。
    ticks: u16,
    /// 平滑后的强度，`0..=100`。
    level: i32,
}

impl ShakeSensor {
    /// 建传感器并记一行静止电平，方便对着日志确认接的是哪一端朝下。
    pub fn new(pin: Input<'static>) -> Self {
        let last = pin.is_high();
        info!(
            "shake sensor idle level {}",
            if last { "high" } else { "low" }
        );
        Self {
            pin,
            last,
            edges: 0,
            ticks: 0,
            level: 0,
        }
    }

    /// 采一拍，返回当前强度；每 [`WINDOW_TICKS`] 拍结算一次，窗口之间沿用上一次的值。
    pub fn read(&mut self) -> i32 {
        let level = self.pin.is_high();
        if level != self.last {
            self.last = level;
            self.edges += 1;
        }
        self.ticks += 1;
        if self.ticks < WINDOW_TICKS {
            return self.level;
        }
        let edges = core::mem::take(&mut self.edges);
        self.ticks = 0;
        // 本窗口的边沿折算成百分比，再和「上一次按 DECAY 衰减后的值」取大：
        // 手停下后不会立刻归零，而是慢慢平息。
        let raw = edges.min(SATURATE_EDGES) as i32 * FULL_LEVEL / SATURATE_EDGES as i32;
        let level = raw.max(self.level - DECAY);
        let active = level >= ACTIVE_LEVEL;
        if active != (self.level >= ACTIVE_LEVEL) {
            info!(
                "shake {} level={} edges={}",
                if active { "active" } else { "quiet" },
                level,
                edges
            );
        }
        self.level = level;
        level
    }
}
