//! LEDC 互补双通道当作「交流源」：差模是一个 1 Hz 正弦，峰值 3.3 V（峰峰值 6.6 V）。
//!
//! 单个 GPIO 只能出 0–3.3 V 单极性，所以用两路反相的占空比取差模：AC1 = 中点 + 幅值、
//! AC2 = 中点 − 幅值。**单看任何一个引脚都是 40 kHz 的 PWM 方波**，只有两条线之间的差模、
//! 经两只 1 kΩ 与跨接的 1 µF 滤掉载波之后才是模拟正弦（单端没有滤波，ADC 直接量引脚只会采到
//! PWM 的随机相位；何况 GPIO7 本来就不在 ADC1 的 GPIO0–GPIO6 范围内）。
//!
//! 差模送进两只共阴极的 1N4007，翻成单极性脉动直流落在 GPIO4 的 ADC 上。四只一组的整流桥
//! 也能用，但下臂要求 AC 端相对 GND 为负，而 GPIO 做不到，那两只始终关断——所以每次只有
//! 一只二极管在电流路径上，**压降只算一个 `V_f`（空载 0.2–0.4 V）**。
//!
//! PWM 请求频率是 [`PWM_FREQ_HZ`]：esp-hal 在 ESP32-C6 上把 APB 当 40 MHz（实际 80 MHz），
//! 引脚上真实频率是请求值的两倍——占空比按比例算，这个 2× 不影响波形。

use esp_hal::analog::adc::Attenuation;

/// 交流频率（Hz），屏上一个周期占 [`PIXELS_PER_STEP`] × [`TABLE`] 长度 = 64 像素。
pub const AC_HZ: u32 = 1;
/// 一个交流周期的毫秒数。
pub const PERIOD_MS: u32 = 1000 / AC_HZ;
/// ADC 衰减档：`_11dB` 满量程约 3.1 V，整流输出峰值 2.5–2.8 V，够用且分辨率不浪费。
pub const ATTENUATION: Attenuation = Attenuation::_11dB;
/// ADC 满量程毫伏，屏上把实测直流映射成高度时用它做分母。
pub const FULL_MV: u16 = 3100;
/// PWM 频率的请求值（Hz）：引脚上真实 40 kHz，比 1 Hz 的正弦高四个数量级，RC 一滤就干净。
pub const PWM_FREQ_HZ: u32 = 20_000;

/// 正弦查表：32 点一个周期，放大 [`AMPLITUDE`] 倍避免浮点。
const TABLE: [i16; 32] = [
    0, 2, 3, 5, 6, 7, 8, 9, 9, 9, 8, 7, 6, 5, 3, 2, 0, -2, -3, -5, -6, -7, -8, -9, -9, -9, -8, -7,
    -6, -5, -3, -2,
];
/// 正弦幅度（与 [`TABLE`] 同单位），也是屏上画拱门时满幅高度的参考。
pub const AMPLITUDE: i16 = 9;
/// 屏上每步占几列：一个周期就是 32 × 2 = 64 像素，128 宽的屏正好两个周期。
const PIXELS_PER_STEP: i16 = 2;
/// 8 bit 占空比的中点：50% 正好是 128。
const DUTY_MID: i32 = 128;
/// 8 bit 占空比满量程。
const DUTY_FULL: i32 = 255;

/// 当前相位换算到 Q8 定点（表步的 1/256），整数毫秒也滚得平滑。
fn phase_q8(now: u32) -> i32 {
    ((now % PERIOD_MS) * (TABLE.len() as u32) * 256 / PERIOD_MS) as i32
}

/// 两路互补占空比的原始计数值：`(AC1, AC2)`。
///
/// 峰值那几步会被 [`DUTY_FULL`] 夹掉一个计数（`128 + 128 = 256 > 255`），两端各削一点点
/// 正弦尖，肉眼看不出来。
pub fn duties(now: u32) -> (u32, u32) {
    let sine = TABLE[(phase_q8(now) >> 8) as usize & (TABLE.len() - 1)] as i32;
    let offset = DUTY_MID * sine / AMPLITUDE as i32;
    (
        (DUTY_MID + offset).clamp(0, DUTY_FULL) as u32,
        (DUTY_MID - offset).clamp(0, DUTY_FULL) as u32,
    )
}

/// 第 `x` 列处的差模正弦值，范围 `-AMPLITUDE..=AMPLITUDE`；`now` 决定滚动相位。
///
/// 屏上把它取绝对值当拱门画：正半周归 GPIO7、负半周归 GPIO6。
pub fn sine_at(x: i16, now: u32) -> i16 {
    let step = (x.max(0) as i32 / PIXELS_PER_STEP as i32) << 8;
    let index = ((step + phase_q8(now)) >> 8) as usize & (TABLE.len() - 1);
    TABLE[index]
}
