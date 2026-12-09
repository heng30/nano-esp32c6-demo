//! 屏上叠的 3×5 点阵标签：只够画 `40HZ` / `27FPS` 这种几个字符，不值当引整套字库。
//!
//! 直接往 RGB565 帧缓冲里写像素（高字节在前），跟着整帧一起递交。

use crate::display::{HEIGHT, WIDTH};

/// 文字色。
pub const WHITE: u16 = 0xFFFF;
/// 标签底色，压住下面的斜条纹，两种反相相位下都读得出来。
pub const BACK: u16 = 0x0000;

/// 取一个字符的 5 行字形，每行只有低 3 位有效，最高位是最左边一列。
fn glyph(c: u8) -> [u8; 5] {
    match c {
        b'0' => [0b111, 0b101, 0b101, 0b101, 0b111],
        b'1' => [0b010, 0b010, 0b010, 0b010, 0b010],
        b'2' => [0b111, 0b001, 0b111, 0b100, 0b111],
        b'3' => [0b111, 0b001, 0b111, 0b001, 0b111],
        b'4' => [0b101, 0b101, 0b111, 0b001, 0b001],
        b'5' => [0b111, 0b100, 0b111, 0b001, 0b111],
        b'6' => [0b111, 0b100, 0b111, 0b101, 0b111],
        b'7' => [0b111, 0b001, 0b001, 0b001, 0b001],
        b'8' => [0b111, 0b101, 0b111, 0b101, 0b111],
        b'9' => [0b111, 0b101, 0b111, 0b001, 0b111],
        b'H' => [0b101, 0b101, 0b111, 0b101, 0b101],
        b'Z' => [0b111, 0b001, 0b010, 0b100, 0b111],
        b'F' => [0b111, 0b100, 0b110, 0b100, 0b100],
        b'P' => [0b111, 0b101, 0b111, 0b100, 0b100],
        b'S' => [0b111, 0b100, 0b111, 0b001, 0b111],
        _ => [0; 5],
    }
}

/// 一个 RGB565 像素。
pub fn pixel(frame: &mut [u8], x: u16, y: u16, color: u16) {
    let index = (y as usize * WIDTH as usize + x as usize) * 2;
    frame[index] = (color >> 8) as u8;
    frame[index + 1] = color as u8;
}

/// 实心矩形，超出屏的部分自动裁掉。
pub fn fill(frame: &mut [u8], x: u16, y: u16, w: u16, h: u16, color: u16) {
    for py in y..(y + h).min(HEIGHT) {
        for px in x..(x + w).min(WIDTH) {
            pixel(frame, px, py, color);
        }
    }
}

/// 一行文本的像素宽度：每字符 3 列加 1 列字距。
pub fn width(text: &[u8], scale: u16) -> u16 {
    if text.is_empty() {
        0
    } else {
        text.len() as u16 * 4 * scale - scale
    }
}

/// 右对齐画一行文本，返回它的左边界。
pub fn right(frame: &mut [u8], x_right: u16, y: u16, text: &[u8], scale: u16, color: u16) -> u16 {
    let x0 = x_right - width(text, scale);
    for (i, &c) in text.iter().enumerate() {
        let glyph_x = x0 + i as u16 * 4 * scale;
        for (row, bits) in glyph(c).iter().enumerate() {
            for col in 0..3u16 {
                if bits & (0b100 >> col) != 0 {
                    fill(
                        frame,
                        glyph_x + col * scale,
                        y + row as u16 * scale,
                        scale,
                        scale,
                        color,
                    );
                }
            }
        }
    }
    x0
}

/// 十进制整数写进 `buf` 开头，返回字节数；`buf` 至少 10 字节。
pub fn digits(buf: &mut [u8], mut value: u32) -> usize {
    let mut rev = [0u8; 10];
    let mut len = 0;
    loop {
        rev[len] = b'0' + (value % 10) as u8;
        len += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for i in 0..len {
        buf[i] = rev[len - 1 - i];
    }
    len
}
