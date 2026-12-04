//! GL5528 光敏电阻（CdS）→ 光照百分比。
//!
//! 分压接法：3V3 → 光敏电阻 → GPIO4 节点 → 10 kΩ → GND。光照越强阻值越低、节点电压越高。
//! 读数走 esp-hal 的校准曲线（[`AdcCalCurve`]），读出来就是毫伏，再按 `_11dB` 档的满量程
//! 折成 0–100 %；每拍做一次一阶低通，否则末位数字会一直跳。

use defmt::{info, warn};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcCalCurve, AdcPin, Attenuation},
    peripherals::{ADC1, GPIO4},
};

/// 衰减档：节点最高到 3.3 V，只有 `_11dB` 的约 3.1 V 量程能盖住整段。
pub const ATTENUATION: Attenuation = Attenuation::_11dB;
/// `_11dB` 档的满量程，单位毫伏：节点电压到这儿就算 100 %。
const FULL_MV: i32 = 3100;
/// 低通系数分母：新值占 1/4，约 20 ms 跟上一次阶跃。
const SMOOTH_DIV: i32 = 4;
/// 低于这个毫伏数就是全黑；同时也用来判「光敏电阻没接上」（节点被 10 kΩ 直接拉到底）。
const DEAD_MV: u16 = 10;

/// 光敏电阻单次读数。
pub struct Cds {
    /// 分压节点所在的 ADC 通道（GPIO4 / ADC1_CH4），带校准曲线。
    pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
    /// 最近一拍的原始读数，单位毫伏。
    millivolts: u16,
    /// 平滑后的光照百分比，`0..=100`。
    percent: i32,
}

impl Cds {
    /// 建传感器；第一次 [`Cds::read`] 之前 `percent` 是 0，读一次就能拉到真值附近。
    pub fn new(pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>) -> Self {
        Self {
            pin,
            millivolts: 0,
            percent: 0,
        }
    }

    /// 最近一拍的原始读数，单位毫伏。
    pub fn millivolts(&self) -> u16 {
        self.millivolts
    }

    /// 采一拍，返回平滑后的光照百分比（`0..=100`）。
    pub fn read(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) -> i32 {
        self.millivolts = loop {
            if let Ok(value) = adc.read_oneshot(&mut self.pin) {
                break value;
            }
        };
        let target = (self.millivolts as i32 * 100 / FULL_MV).clamp(0, 100);
        self.percent += (target - self.percent) / SMOOTH_DIV;
        self.percent
    }

    /// 开机自检：读数恒为 0 说明光敏电阻那一侧没接上，贴着上限说明节点被短到 3V3。
    pub fn check_wiring(&self) {
        info!("cds {}mV {}%", self.millivolts, self.percent);
        if self.millivolts < DEAD_MV {
            warn!(
                "cds reads {}mV, check the LDR sits between 3V3 and GPIO4",
                self.millivolts
            );
        } else if self.millivolts >= (FULL_MV - 50) as u16 {
            warn!(
                "cds reads {}mV, node is pinned to 3V3, check the 10k pulldown",
                self.millivolts
            );
        }
    }
}
