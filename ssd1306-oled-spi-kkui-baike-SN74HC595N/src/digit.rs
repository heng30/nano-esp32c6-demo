//! SN74HC595N 串入并出移位寄存器驱动 baike 单个数码管。
//!
//! 595 的八路输出 QA..QH 直接给出 A–G 与 DP 的段码，省下八根段线，只占三根 GPIO：
//! DS（SER，14 脚）串行数据、SHCP（SRCLK，11 脚）移位时钟、STCP（RCLK，12 脚）锁存。
//! `/OE`（13 脚）接 GND 常开、`/SRCLR`（10 脚）接 3V3 常清无效，VCC 3V3、GND 接地。

use esp_hal::gpio::{Level, Output};

/// 段码表，bit0..7 依次对应 A B C D E F G DP，置位表示该段点亮。
///
/// 数码管是共阴（baike 实测 3、8 脚是公共端，接 GND），595 输出拉高即点亮；
/// DP 位恒为 0，小数点由 [`DP_BIT`] 单独叠加。
pub const FONT: [u8; 10] = [
    0x3F, // 0
    0x06, // 1
    0x5B, // 2
    0x4F, // 3
    0x66, // 4
    0x6D, // 5
    0x7D, // 6
    0x07, // 7
    0x7F, // 8
    0x6F, // 9
];

/// DP（小数点）在段码里的 bit 位置。
pub const DP_BIT: u8 = 1 << 7;

/// 三根控制线的 595 驱动。
pub struct Shift595 {
    /// DS / SER：串行数据，移位前摆好电平。
    ser: Output<'static>,
    /// SHCP / SRCLK：移位时钟，上升沿把 DS 采进移位寄存器。
    srclk: Output<'static>,
    /// STCP / RCLK：锁存时钟，上升沿把移位寄存器搬到输出锁存器。
    rclk: Output<'static>,
}

impl Shift595 {
    /// 上电先把三根线压在低电平，避免引脚复位后的随机电平把某段闪亮。
    pub fn new(ser: Output<'static>, srclk: Output<'static>, rclk: Output<'static>) -> Self {
        let mut this = Self { ser, srclk, rclk };
        this.set_lines(Level::Low);
        this
    }

    /// 把 `mask` 逐位推入并锁存到输出；bit0..7 对应 QA..QH，即 A–G 与 DP。
    pub fn write(&mut self, mask: u8) {
        // 先移进去的位会被后移的位一路挤到 QH，所以最高位先发。
        for bit in (0..8).rev() {
            self.ser.set_level(if mask & (1 << bit) != 0 {
                Level::High
            } else {
                Level::Low
            });
            self.srclk.set_level(Level::High);
            self.srclk.set_level(Level::Low);
        }
        self.rclk.set_level(Level::High);
        self.rclk.set_level(Level::Low);
    }

    /// 三根线统一置成同一电平，只在上电时用。
    fn set_lines(&mut self, level: Level) {
        self.ser.set_level(level);
        self.srclk.set_level(level);
        self.rclk.set_level(level);
    }
}

/// 一位数字的段码位图，屏幕上的 LED 页画的就是这一份，保证与 595 输出一致。
pub fn mask(digit: u8, dp: bool) -> u8 {
    FONT[digit as usize % FONT.len()] | if dp { DP_BIT } else { 0 }
}
