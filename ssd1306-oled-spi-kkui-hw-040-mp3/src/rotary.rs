//! HW-040 旋转编码器（EC11）→ kk-ui 输入：旋转出上 / 下（编码器增量），按压 SW 当确定键。
//!
//! 每拍只报这一拍的两相相位与开关电平，消抖、长按重复、长按确定当返回都交给 kk-ui；
//! 正交解码按手册 §Encoding 的跳变表走，一个卡位攒满两步才上报一格。

use defmt::info;
use esp_hal::gpio::Input;
use kk_ui::KEY_OK;

/// 一个卡位对应的相位变化次数。
///
/// 手册按 4 步写（00→10→11→01→00），但这颗 HW-040 实测是半周期编码器：
/// 一格只走过 2 步，照 4 步折算就变成拧两格才出一格事件。
const DETENT_STEPS: i16 = 2;

/// 相位跳变表：索引 = `上一拍状态 << 2 | 当前状态`，状态 = `CLK << 1 | DT`。
///
/// 合法的相邻相位只差一位：手册《KY-040 Rotary encoder》§Encoding 里顺时针是 A(CLK) 先变
/// （00→10→11→01→00），对应状态 0→2→3→1→0 得 +1；逆时针 B(DT) 先变得 -1；跳两位的毛刺记 0。
const TRANSITIONS: [i8; 16] = [
    0, -1, 1, 0, //
    1, 0, 0, -1, //
    -1, 0, 0, 1, //
    0, 1, -1, 0,
];

/// 旋转编码器。
pub struct Rotary {
    /// A 相（模块 CLK）。
    clk: Input<'static>,
    /// B 相（模块 DT）。
    dt: Input<'static>,
    /// 按压开关，按下对地闭合。
    sw: Input<'static>,
    /// 上一拍相位码。
    prev: usize,
    /// 攒到一半的相位步数，满 ±[`DETENT_STEPS`] 才折算成一格。
    steps: i16,
    /// 上一次上报的键位，只在变化时打日志。
    last: u8,
}

impl Rotary {
    /// 建编码器：三根线都开内部上拉（模块自带 10kΩ，但内部上拉不花钱）。
    pub fn new(clk: Input<'static>, dt: Input<'static>, sw: Input<'static>) -> Self {
        let prev = (clk.is_high() as usize) << 1 | dt.is_high() as usize;
        info!("rotary ready clk={} dt={}", prev >> 1, prev & 1);
        Self {
            clk,
            dt,
            sw,
            prev,
            steps: 0,
            last: 0,
        }
    }

    /// 采一拍，返回给 UI 的键位与编码器增量（正值向下、负值向上）。
    ///
    /// shortcut: 主循环 5 ms 采一次，够手拧 30 卡位/秒；拧得更快时相邻两拍跨过整格，
    /// 跳变表给 0，只丢一格不乱跳。要跟上狂拧就得把节拍降到 1 ms。
    pub fn sample(&mut self) -> (u8, i16) {
        let phase = (self.clk.is_high() as usize) << 1 | self.dt.is_high() as usize;
        let mut delta = 0i16;
        if phase != self.prev {
            self.steps += TRANSITIONS[self.prev << 2 | phase] as i16;
            self.prev = phase;
            if self.steps >= DETENT_STEPS {
                self.steps -= DETENT_STEPS;
                delta = 1;
            } else if self.steps <= -DETENT_STEPS {
                self.steps += DETENT_STEPS;
                delta = -1;
            }
            if delta != 0 {
                info!("encoder delta={} dir={}", delta, if delta > 0 { "cw" } else { "ccw" });
            }
        }
        let keys = if self.sw.is_low() { KEY_OK } else { 0 };
        if keys != self.last {
            self.last = keys;
            info!("sw pressed={}", keys != 0);
        }
        (keys, delta)
    }
}
