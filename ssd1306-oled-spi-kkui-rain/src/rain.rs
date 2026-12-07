//! 雨滴传感器模块（GND / VCC / DO / AO）→ 雨量百分比与阈值状态。
//!
//! AO 接 GPIO4（ADC1_CH4）：梳齿上的水把齿间短路，等效电阻随雨量下降，分压跟着往下走，
//! 所以干时读数接近 VCC、越湿越低，这里按 [`DRY_MV`]..[`WET_MV`] 线性折成 0–100 %。
//! DO 接 GPIO5：模块上的 LM393 比较器输出，阈值由模块电位器调；极性见 [`DO_ACTIVE_HIGH`]。

use defmt::{info, warn};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcCalCurve, AdcPin, Attenuation},
    gpio::Input,
    peripherals::{ADC1, GPIO4},
};

/// 衰减档：干态读数贴着 VCC，只有 `_11dB` 盖得住。
pub const ATTENUATION: Attenuation = Attenuation::_11dB;
/// 干态（梳齿完全干燥）的毫伏数；换模块或换供电后按实测改这一对常量。
const DRY_MV: i32 = 3000;
/// 全湿（梳齿被水连成一片）的毫伏数。
const WET_MV: i32 = 300;
/// 开机读基线的采样次数。
const PRIME_SAMPLES: u16 = 16;
/// 百分比低通分母：新值占 1/4，水珠断续滴落时条不会抖。
const SMOOTH_DIV: i32 = 4;
/// DO 高电平算「超过阈值」；手上这颗模块的极性反过来时改成 `false`。
const DO_ACTIVE_HIGH: bool = true;
/// 低于这个毫伏数说明 AO 没接上，或者梳齿已经泡在水里。
const DEAD_MV: u16 = 50;
/// `_11dB` 档满量程，单位毫伏：读数贴到这儿就是干到顶。
const FULL_MV: u16 = 3050;

/// 雨滴传感器。
pub struct Rain {
    /// AO 所在的 ADC 通道（GPIO4 / ADC1_CH4），带校准曲线读毫伏。
    pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
    /// DO：比较器输出。
    do_pin: Input<'static>,
    /// 最近一次 AO 读数，单位毫伏；日志用。
    millivolts: u16,
    /// 平滑后的雨量百分比（0–100）。
    percent: i32,
}

impl Rain {
    /// 建传感器；第一次 [`Rain::sample`] 之前先跑一次 [`Rain::prime`] 定基线并自检接线。
    pub fn new(
        pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
        do_pin: Input<'static>,
    ) -> Self {
        Self {
            pin,
            do_pin,
            millivolts: 0,
            percent: 0,
        }
    }

    /// 最近一次 AO 读数，单位毫伏。
    pub fn millivolts(&self) -> u16 {
        self.millivolts
    }

    /// 开机读一次基线并自检接线。
    pub fn prime(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) {
        let mut sum = 0u32;
        for _ in 0..PRIME_SAMPLES {
            sum += self.read(adc) as u32;
        }
        self.millivolts = (sum / PRIME_SAMPLES as u32) as u16;
        self.percent = percent_from_mv(self.millivolts as i32);
        info!(
            "rain ao {}mV do={} wet={}%",
            self.millivolts,
            if self.do_level() { "high" } else { "low" },
            self.percent
        );
        if self.millivolts < DEAD_MV {
            warn!(
                "rain ao reads {}mV, check AO sits on GPIO4 and the probe is dry",
                self.millivolts
            );
        } else if self.millivolts >= FULL_MV {
            info!("rain ao saturates, probe is bone dry");
        }
    }

    /// 阻塞读一次 AO；`read_oneshot` 返回 nb 结果，转换期间只可能 WouldBlock。
    fn read(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) -> u16 {
        loop {
            if let Ok(value) = adc.read_oneshot(&mut self.pin) {
                self.millivolts = value;
                return value;
            }
        }
    }

    /// DO 是否判到超过阈值。
    pub fn do_level(&self) -> bool {
        if DO_ACTIVE_HIGH {
            self.do_pin.is_high()
        } else {
            self.do_pin.is_low()
        }
    }

    /// 采一拍，返回（雨量百分比 0–100，DO 是否超过阈值）。
    pub fn sample(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) -> (i32, bool) {
        let target = percent_from_mv(self.read(adc) as i32);
        self.percent += (target - self.percent) / SMOOTH_DIV;
        (self.percent, self.do_level())
    }
}

/// 把毫伏数折成 0–100 %：越湿电压越低，所以是反着的。
fn percent_from_mv(millivolts: i32) -> i32 {
    ((DRY_MV - millivolts) * 100 / (DRY_MV - WET_MV)).clamp(0, 100)
}
