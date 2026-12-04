//! 火焰传感器：YG1006 光敏二极管（外形与 5 mm LED 一样、只有两个脚）→ 「现在有没有火苗」。
//!
//! 管子反偏接在 3V3 与地之间：长脚（阳极）落在 ADC 节点、短脚（阴极）接 3V3，
//! 节点再经 1 MΩ 电阻到 GND。光照越强光电流越大、节点电压越高，ADC 读数越偏离上电时
//! 的基线。判据是「偏离基线多少」而不是绝对门限，所以换限流电阻、甚至把管子掉个头
//! （读数往反方向走）都不用重算门限。基线开机采 [`CALIBRATE_SAMPLES`] 次取平均，
//! 上电时别把火源搁在管子旁边。

use defmt::{info, warn};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcPin},
    peripherals::{ADC1, GPIO4},
};

/// 开机采基线的次数。
const CALIBRATE_SAMPLES: u16 = 32;
/// 点亮门限：基线偏移到这个值（12 bit 计数）才算有火苗。
const FLAME_ON_DELTA: i32 = 400;
/// 熄灭门限：偏移跌回这个值以下才判熄灭；比点亮门限低，火苗一抖不会闪一下就灭。
const FLAME_OFF_DELTA: i32 = 200;
/// 翻转状态需要的连续一致拍数；主循环 5 ms 一拍，合计 15 ms。
const DEBOUNCE_TICKS: u8 = 3;
/// 基线落在这个区间（12 bit 计数）就报「极性可疑」。
const MID_SCALE_LOW: u16 = 500;
/// 基线高于这个值就说明节点已经贴着电源轨（饱和）。
const MID_SCALE_HIGH: u16 = 3500;

/// 火焰传感器。
pub struct FlameSensor {
    /// 光敏管所在的 ADC 通道（GPIO4 / ADC1_CH4）。
    pin: AdcPin<GPIO4<'static>, ADC1<'static>>,
    /// 没有火苗时的读数。
    baseline: u16,
    /// 最近一拍的原始读数，留给状态日志。
    raw: u16,
    /// 消抖后的稳定状态：`true` 表示有火苗。
    lit: bool,
    /// 与稳定状态相反的连续读数拍数。
    pending: u8,
}

impl FlameSensor {
    /// 采一次基线并建传感器；ADC1 归摇杆独占，这里借它读基线。
    pub fn new(
        adc: &mut Adc<'static, ADC1<'static>, Blocking>,
        mut pin: AdcPin<GPIO4<'static>, ADC1<'static>>,
    ) -> Self {
        let mut sum = 0u32;
        for _ in 0..CALIBRATE_SAMPLES {
            sum += read_raw(adc, &mut pin) as u32;
        }
        let baseline = (sum / CALIBRATE_SAMPLES as u32) as u16;
        info!("flame baseline {}", baseline);
        // 反偏接法下黑暗时节点几乎为 0、有光才往上抬；落在中间说明管子被正偏了
        // （两个脚接反）或根本没接，这种状态下拿火凑上去读数也不会动。
        if (MID_SCALE_LOW..=MID_SCALE_HIGH).contains(&baseline) {
            warn!(
                "flame baseline {} sits mid-scale, check diode polarity (try swapping its legs)",
                baseline
            );
        }
        Self {
            pin,
            baseline,
            raw: baseline,
            lit: false,
            pending: 0,
        }
    }

    /// 最近一拍的原始 ADC 读数。
    pub fn raw(&self) -> u16 {
        self.raw
    }

    /// 采一拍，返回消抖后的「有火苗」状态；状态翻转时打一行日志。
    pub fn read(&mut self, adc: &mut Adc<'static, ADC1<'static>, Blocking>) -> bool {
        self.raw = read_raw(adc, &mut self.pin);
        // 迟滞：亮着的时候用低门限维持，熄灭时才用高门限，否则火苗的闪烁会让屏上的火
        // 一闪一灭。
        let delta = (self.raw as i32 - self.baseline as i32).abs();
        let threshold = if self.lit {
            FLAME_OFF_DELTA
        } else {
            FLAME_ON_DELTA
        };
        let raw = delta >= threshold;
        if raw == self.lit {
            self.pending = 0;
            return self.lit;
        }
        self.pending += 1;
        if self.pending >= DEBOUNCE_TICKS {
            self.pending = 0;
            self.lit = raw;
            info!(
                "flame {} raw={} base={}",
                if raw { "detected" } else { "out" },
                self.raw,
                self.baseline
            );
        }
        self.lit
    }
}

/// 阻塞读一次 ADC：转换期间只可能 WouldBlock。
fn read_raw(
    adc: &mut Adc<'static, ADC1<'static>, Blocking>,
    pin: &mut AdcPin<GPIO4<'static>, ADC1<'static>>,
) -> u16 {
    loop {
        if let Ok(value) = adc.read_oneshot(pin) {
            return value;
        }
    }
}
