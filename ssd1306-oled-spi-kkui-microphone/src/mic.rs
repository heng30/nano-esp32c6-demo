//! 高灵敏度麦克风模块（GND / VCC / DO / AO）→ 示波波形与音量。
//!
//! AO 接 GPIO4（ADC1_CH4）：模块内部已经把麦克风的交流信号抬到 VCC/2 的直流偏置上，
//! 这里用一阶慢速低通跟踪那条偏置，每个采样减掉它就得到交流波形。
//! DO 接 GPIO5：模块自己的比较器输出，阈值由模块上的电位器调，只当「有没有超过阈值的声音」；
//! 实测这颗模块是**超过阈值输出高**（板上 LED 同时亮），静音时输出低。

use defmt::{info, warn};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcCalCurve, AdcPin, Attenuation},
    gpio::Input,
    peripherals::{ADC1, GPIO4},
};

/// 衰减档：偏置落在 VCC/2 附近，叠上话音可能顶到 3 V，只有 `_11dB` 盖得住。
pub const ATTENUATION: Attenuation = Attenuation::_11dB;
/// 每拍连续采样的点数；一次 oneshot 约 20 µs，4 点不到 0.1 ms。
pub const BURST: usize = 4;
/// 开机定基线用的采样次数。
const BASELINE_SAMPLES: u16 = 64;
/// 基线跟踪的时间常数分母：4 点 × 200 拍/秒 → 约 1.3 s 跟一次直流漂移，跟不掉几百赫兹的声音。
const BASELINE_DIV: i32 = 1024;
/// 一列像素对应的毫伏数：波形区 ±16 px 正好落到 ±960 mV。
const MV_PER_PX: i32 = 60;
/// 相对基线的偏移上限（mV），超出就削平。
const CLIP_MV: i32 = 960;
/// 基线低于这个毫伏数说明 AO 没接上。
const DEAD_MV: u16 = 50;
/// `_11dB` 档满量程，单位毫伏：基线贴到这儿说明 AO 短到了 VCC。
const FULL_MV: u16 = 3050;

/// 麦克风模块。
pub struct Mic {
    /// AO 所在的 ADC 通道（GPIO4 / ADC1_CH4），带校准曲线。
    pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
    /// DO：比较器输出，高 = 有声音。
    do_pin: Input<'static>,
    /// 平滑后的直流偏置，单位毫伏。
    baseline: i32,
    /// 最近一次 AO 读数，单位毫伏；日志用。
    millivolts: u16,
}

impl Mic {
    /// 建传感器；第一次 [`Mic::capture`] 之前基线是 0，先跑一次 [`Mic::prime`]。
    pub fn new(
        pin: AdcPin<GPIO4<'static>, ADC1<'static>, AdcCalCurve<ADC1<'static>>>,
        do_pin: Input<'static>,
    ) -> Self {
        Self {
            pin,
            do_pin,
            baseline: 0,
            millivolts: 0,
        }
    }

    /// 最近一次 AO 读数，单位毫伏。
    pub fn millivolts(&self) -> u16 {
        self.millivolts
    }

    /// 开机定一次基线并自检接线：AO 悬空会被拉到 0 V，短到 VCC 会贴着满量程。
    pub fn prime(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) {
        let mut sum = 0u32;
        for _ in 0..BASELINE_SAMPLES {
            sum += self.read(adc) as u32;
        }
        self.baseline = (sum / BASELINE_SAMPLES as u32) as i32;
        info!(
            "mic ao {}mV do={}",
            self.millivolts,
            if self.do_level() { "active" } else { "idle" }
        );
        if self.millivolts < DEAD_MV {
            warn!("mic ao reads {}mV, check AO sits on GPIO4", self.millivolts);
        } else if self.millivolts >= FULL_MV {
            warn!(
                "mic ao reads {}mV, node is pinned to VCC, check the module VCC pin",
                self.millivolts
            );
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

    /// DO 是否判到超过阈值的声音；暂停采样时主循环也用它，屏上指示灯才不会冻在最后一格。
    pub fn do_level(&self) -> bool {
        self.do_pin.is_high()
    }

    /// 采一拍：`out` 填相对波形中心的纵向像素偏移，返回（本次峰值偏移 mV，DO 是否动作）。
    pub fn capture(
        &mut self,
        adc: &mut Adc<'static, ADC1<'static>, Blocking>,
        out: &mut [i8; BURST],
    ) -> (i32, bool) {
        let mut peak = 0;
        for slot in out.iter_mut() {
            let millivolts = self.read(adc) as i32;
            self.baseline += (millivolts - self.baseline) / BASELINE_DIV;
            let offset = (millivolts - self.baseline).clamp(-CLIP_MV, CLIP_MV);
            *slot = (offset / MV_PER_PX) as i8;
            peak = peak.max(offset.abs());
        }
        (peak, self.do_level())
    }
}
