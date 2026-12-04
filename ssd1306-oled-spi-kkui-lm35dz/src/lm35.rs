//! LM35DZ 模拟温度传感器：输出 10 mV/°C、0 mV 就是 0 °C，接在 ADC1_CH4（GPIO4）上。
//!
//! 读数走 esp-hal 的校准曲线（[`AdcCalCurve`]），`read_oneshot` 直接返回毫伏，
//! 所以「0.1 °C」与「1 mV」是同一个数——内部一律用 0.1 °C 计价，屏上除以 10 就够。
//! 每拍做一次一阶低通，否则末位数字会一直跳。

use defmt::{info, warn};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcCalCurve, AdcPin, Attenuation},
    peripherals::{ADC1, GPIO4},
};

/// 衰减档：`_6dB` 的满量程约 1750 mV，够到 175 °C；`_11dB` 的 3 V 量程会把分辨率白白摊薄。
pub const ATTENUATION: Attenuation = Attenuation::_6dB;
/// 低通系数分母：新值占 1/4，约 40 ms 跟上一次阶跃。
const SMOOTH_DIV: i32 = 4;
/// 低于这个毫伏数就当作「没接传感器」：LM35DZ 室温也有 200 mV 上下。
const DEAD_MV: u16 = 30;
/// 高于这个毫伏数说明已经顶到 `_6dB` 的上限，读数不可信。
const RAIL_MV: u16 = 1700;

/// LM35DZ 单次读数。
pub struct Lm35 {
    /// 传感器输出所在的 ADC 通道（GPIO4 / ADC1_CH4），带校准曲线。
    pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
    /// 平滑后的温度，单位 0.1 °C。
    deci: i32,
    /// 最近一拍的原始读数，单位毫伏。
    millivolts: u16,
}

impl Lm35 {
    /// 建传感器；第一次 [`Lm35::read`] 之前 `deci` 是 0，读一次就能拉到真值附近。
    pub fn new(pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>) -> Self {
        Self {
            pin,
            deci: 0,
            millivolts: 0,
        }
    }

    /// 最近一拍的原始读数，单位毫伏。
    pub fn millivolts(&self) -> u16 {
        self.millivolts
    }

    /// 采一拍，返回平滑后的温度（0.1 °C）。
    pub fn read(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) -> i32 {
        let millivolts = loop {
            if let Ok(value) = adc.read_oneshot(&mut self.pin) {
                break value;
            }
        };
        self.millivolts = millivolts;
        self.deci += (millivolts as i32 - self.deci) / SMOOTH_DIV;
        self.deci
    }

    /// 开机自检：读数贴地就是没接上，贴着上限就是顶到了衰减档，两种都得说一声。
    pub fn check_wiring(&self) {
        // 平滑值还在从 0 往上爬，别在这行报温度，报毫伏（10 mV/°C 换算一下就是度数）。
        info!("lm35 {}mV", self.millivolts);
        if self.millivolts < DEAD_MV {
            warn!(
                "lm35 reads {}mV, check Vout->GPIO4 / GND / Vs->5V",
                self.millivolts
            );
        } else if self.millivolts > RAIL_MV {
            warn!("lm35 reads {}mV, above the 6dB range", self.millivolts);
        }
    }
}
