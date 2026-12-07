//! SR301 人体红外感应模块：3 脚模块（`GND` / `VCC` / `OUT`）→「现在有没有人」。
//!
//! 这颗模块没有电位器，`OUT` 是运放直出的**模拟电平**：没人约 0 V，有人在感应范围内移动时
//! 约 1.8 V（实测也能顶到 3.3 V 满量程）。1.8 V 低于 GPIO 数字输入的高电平门限
//! （0.75 × 3.3 V ≈ 2.5 V），按数字脚读会永远读到低电平，所以这里走 ADC 读毫伏再和阈值比。

use defmt::info;
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcCalCurve, AdcPin, Attenuation},
    peripherals::{ADC1, GPIO4},
};

/// 衰减档：`OUT` 最高能顶到 3.3 V，只有 `_11dB` 的约 3.1 V 量程盖得住。
pub const ATTENUATION: Attenuation = Attenuation::_11dB;
/// 判定「有人」的门限，单位毫伏：没人约 0 mV、有人 1.8 V 以上，取中间再低一点。
const PRESENT_MV: u16 = 900;
/// 翻转状态需要的连续一致拍数；主循环 5 ms 一拍，合计 15 ms。
const DEBOUNCE_TICKS: u8 = 3;

/// 人体感应传感器。
pub struct PirSensor {
    /// `OUT` 所在的 ADC 通道（GPIO4 / ADC1_CH4），带校准曲线所以读出来就是毫伏。
    pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
    /// 最近一拍的读数，单位毫伏。
    millivolts: u16,
    /// 消抖后的稳定状态：`true` 表示检测到人。
    present: bool,
    /// 与稳定状态相反的连续读数拍数。
    pending: u8,
}

impl PirSensor {
    /// 建传感器；上电前 30–60 s 是模块自身的预热期，这段读数不作数。
    pub fn new(pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>) -> Self {
        Self {
            pin,
            millivolts: 0,
            present: false,
            pending: 0,
        }
    }

    /// 最近一拍的读数，单位毫伏。
    pub fn millivolts(&self) -> u16 {
        self.millivolts
    }

    /// 采一拍，返回消抖后的「有人」状态；状态翻转时打一行日志。
    pub fn read(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) -> bool {
        self.millivolts = loop {
            if let Ok(value) = adc.read_oneshot(&mut self.pin) {
                break value;
            }
        };
        let raw = self.millivolts >= PRESENT_MV;
        if raw == self.present {
            self.pending = 0;
            return self.present;
        }
        self.pending += 1;
        if self.pending >= DEBOUNCE_TICKS {
            self.pending = 0;
            self.present = raw;
            info!(
                "sr301 {} {}mV",
                if raw { "human" } else { "idle" },
                self.millivolts
            );
        }
        self.present
    }
}
