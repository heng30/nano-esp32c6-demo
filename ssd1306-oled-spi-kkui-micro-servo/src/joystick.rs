//! B103267 双轴摇杆 → kk-ui 键位：两轴出方向键，SW 当确定键。
//!
//! 每拍只报「现在按住哪个键」，消抖、长按重复、长按确定当返回都交给 kk-ui；
//! 两轴同时越过死区时只取偏离更大的那根轴，否则一次推斜会连走两行。

use defmt::{info, warn};
use esp_hal::{
    Blocking,
    analog::adc::{Adc, AdcPin},
    gpio::Input,
    peripherals::{ADC1, GPIO2, GPIO3},
};
use kk_ui::{KEY_DOWN, KEY_LEFT, KEY_OK, KEY_RIGHT, KEY_UP};

/// 开机归零时的采样次数，用于取回中基准。
const CENTER_SAMPLES: u16 = 32;
/// 死区，单位是归一化后的 ±1000：实测静止抖动不到 ±20。
const DEADZONE: i32 = 100;
/// 归一化满量程。
const FULL_SCALE: i32 = 1000;
/// ADC 满量程计数。
const ADC_MAX: i32 = 4095;
/// 实测的行程下限（ADC 计数）：电位器推到底那头到不了 0，按满量程缩放会把整段行程压扁。
/// 换模块或换供电后重新量一遍（推到底读 raw，见 `ssd1306-oled-spi-kkui-micro-servo/README.md`）。
const ADC_RAW_LOW: i32 = 2160;
/// 实测的行程上限（ADC 计数）：`_11dB` 档在 3.1 V 就饱和，推到底只有 4081。
const ADC_RAW_HIGH: i32 = 4081;
/// 缩放的最小跨度：`_11dB` 档高端会饱和，推到底的正向行程只有 ~170 计数，兜底值不能比它大，
/// 否则推满也到不了 ±1000（角度上不到两端）。抖动由 `DEADZONE`（原始计数）挡着，不靠这个。
const MIN_SPAN: i32 = 120;

/// 阻塞读一次 ADC：`read_oneshot` 返回 nb 结果，转换期间只可能 WouldBlock。
macro_rules! read_axis {
    ($adc:expr, $pin:expr) => {
        loop {
            if let Ok(value) = $adc.read_oneshot($pin) {
                break value;
            }
        }
    };
}

/// 把原始读数相对归零值的偏移归一化到 -1000..=1000，死区内返回 0。
///
/// 供电 3.3 V 时电位器满偏会顶进 `_11dB` 的饱和区，高端只剩两三百计数，
/// 所以两侧各按「中心到本侧满量程」缩放，否则右/下永远到不了满幅。
fn normalize(raw: u16, center: u16) -> i32 {
    let delta = raw as i32 - center as i32;
    if delta.abs() <= DEADZONE {
        return 0;
    }
    let span = if delta > 0 {
        ADC_RAW_HIGH - center as i32
    } else {
        center as i32 - ADC_RAW_LOW
    }
    .max(MIN_SPAN);
    (delta * FULL_SCALE / span).clamp(-FULL_SCALE, FULL_SCALE)
}

/// 摇杆。
pub struct Joystick {
    /// ADC1 本体。
    adc: Adc<'static, ADC1<'static>, Blocking>,
    /// X 轴（GPIO2 / ADC1_CH2）。
    vrx: AdcPin<GPIO2<'static>, ADC1<'static>>,
    /// Y 轴（GPIO3 / ADC1_CH3）。
    vry: AdcPin<GPIO3<'static>, ADC1<'static>>,
    /// 按压开关，按下对地闭合。
    sw: Input<'static>,
    /// 回中基准 X（ADC 计数）。
    center_x: u16,
    /// 回中基准 Y（ADC 计数）。
    center_y: u16,
    /// 上一次 `keys` 里归一化出来的 X 轴（±1000）。
    x: i32,
    /// 上一次 `keys` 里归一化出来的 Y 轴（±1000）。
    y: i32,
    /// 上一次上报的键位，只在变化时打日志。
    last: u8,
}

impl Joystick {
    /// 建摇杆并采一次回中基准；机械中点和量程一半差得远，不能拿 2048 当中心。
    pub fn new(
        mut adc: Adc<'static, ADC1<'static>, Blocking>,
        mut vrx: AdcPin<GPIO2<'static>, ADC1<'static>>,
        mut vry: AdcPin<GPIO3<'static>, ADC1<'static>>,
        sw: Input<'static>,
    ) -> Self {
        let mut sum_x = 0u32;
        let mut sum_y = 0u32;
        for _ in 0..CENTER_SAMPLES {
            sum_x += read_axis!(adc, &mut vrx) as u32;
            sum_y += read_axis!(adc, &mut vry) as u32;
        }
        let center_x = (sum_x / CENTER_SAMPLES as u32) as u16;
        let center_y = (sum_y / CENTER_SAMPLES as u32) as u16;
        info!("joystick center x={} y={}", center_x, center_y);
        // 两轴读数一模一样说明它们并成了同一个高阻节点：模块的 3V3/GND 掉了，或 VRX/VRY 接在同一处。
        if center_x == center_y {
            warn!(
                "joystick axes read the same ({}), check 3V3/GND and VRX/VRY wiring",
                center_x
            );
        }
        // 顶到量程两端说明开机时摇杆被扶着，那一侧的方向会永远出不来
        for (name, center) in [("x", center_x), ("y", center_y)] {
            if center < DEADZONE as u16 || center > ADC_MAX as u16 - DEADZONE as u16 {
                warn!(
                    "joystick {} axis pinned at {}, release it before power-on",
                    name, center
                );
            }
        }
        Self {
            adc,
            vrx,
            vry,
            sw,
            center_x,
            center_y,
            x: 0,
            y: 0,
            last: 0,
        }
    }

    /// 上一拍 `keys` 采到的 X 轴（±1000，死区内为 0）；伺服页拿它当舵机角度。
    pub fn axis_x(&self) -> i32 {
        self.x
    }

    /// 采一拍，返回这一拍上报给 UI 的按键位掩码；键位变化时打一行，方便对着日志验方向。
    pub fn keys(&mut self) -> u8 {
        let raw_x = read_axis!(self.adc, &mut self.vrx);
        let raw_y = read_axis!(self.adc, &mut self.vry);
        let x = normalize(raw_x, self.center_x);
        let y = normalize(raw_y, self.center_y);
        self.x = x;
        self.y = y;
        let mut keys = if x.abs() > y.abs() {
            if x < 0 { KEY_LEFT } else { KEY_RIGHT }
        } else if y < 0 {
            KEY_UP
        } else if y > 0 {
            KEY_DOWN
        } else {
            0
        };
        if self.sw.is_low() {
            keys |= KEY_OK;
        }
        if keys != self.last {
            self.last = keys;
            info!(
                "keys={:02x} x={} y={} raw_x={} raw_y={}",
                keys, x, y, raw_x, raw_y
            );
        }
        keys
    }
}
