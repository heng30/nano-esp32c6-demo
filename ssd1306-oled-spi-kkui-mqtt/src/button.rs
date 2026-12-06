//! 摇杆确认键 → kk-ui 键位：只有「按住确定」这一路输入。
//!
//! 两轴是 ADC1_CH2/CH3，而 ESP32-C6 上 radio 一初始化就把 SAR ADC 抢走（见 README
//! 「已知限制」），两轴只会读到恒定的轨值，所以这里不碰 ADC，只用 SW 这根数字线：
//! 短按 = `Ok`、长按 = `Back`，长短按与消抖都交给 kk-ui。

use defmt::info;
use esp_hal::gpio::Input;
use kk_ui::KEY_OK;

/// 摇杆确认键。
pub struct Button {
    /// 按压开关（GPIO21，内部上拉，按下对地闭合）。
    sw: Input<'static>,
    /// 上一次上报的键位，只在变化时打日志。
    last: u8,
}

impl Button {
    /// 建按键。
    pub fn new(sw: Input<'static>) -> Self {
        Self { sw, last: 0 }
    }

    /// 采一拍，返回这一拍上报给 UI 的按键位掩码；按下/松开各打一行。
    pub fn keys(&mut self) -> u8 {
        let keys = if self.sw.is_low() { KEY_OK } else { 0 };
        if keys != self.last {
            self.last = keys;
            info!("keys={:02x}", keys);
        }
        keys
    }
}
