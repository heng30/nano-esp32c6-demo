//! BMP 解码：只认未压缩的 1 bit 与 24 bit，输出 kk-ui 的页式 1 bit 缓冲。
//!
//! 目标缓冲与 SSD1306 的 GDDRAM 同布局（每字节是同列连续 8 行、bit0 在最上），
//! 所以解出来的东西可以整块推给屏。图比 128×64 大时裁掉超出部分，小时居中。

/// 画布宽度（像素）。
pub const WIDTH: usize = 128;
/// 画布高度（像素）。
pub const HEIGHT: usize = 64;
/// 1 bit 缓冲长度。
pub const BUFFER_LEN: usize = WIDTH * HEIGHT / 8;

/// 4×4 Bayer 抖动阈值，灰度图压成 1 bit 时用它保住层次。
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// 把 BMP 解进 `out`；失败时 `out` 保持全黑。
pub fn decode(data: &[u8], out: &mut [u8]) -> Result<(), &'static str> {
    out.fill(0);
    if data.len() < 54 || &data[0..2] != b"BM" {
        return Err("not a bmp");
    }
    let offset = u32_at(data, 10) as usize;
    let width = i32_at(data, 18).unsigned_abs() as usize;
    let height = i32_at(data, 22);
    let bits = u16_at(data, 28);
    if u32_at(data, 30) != 0 {
        return Err("compressed bmp");
    }
    if width == 0 || height == 0 {
        return Err("empty bmp");
    }
    // 高度为负表示自上而下存储
    let top_down = height < 0;
    let height = height.unsigned_abs() as usize;
    let x0 = WIDTH.saturating_sub(width) / 2;
    let y0 = HEIGHT.saturating_sub(height) / 2;

    match bits {
        1 => decode_1bit(data, offset, width, height, x0, y0, top_down, out),
        24 => decode_24bit(data, offset, width, height, x0, y0, top_down, out),
        _ => Err("unsupported bpp"),
    }
}

/// 1 bit：行按 4 字节对齐，像素位按 MSB 在左，调色板决定哪种索引算亮。
#[allow(clippy::too_many_arguments)]
fn decode_1bit(
    data: &[u8],
    offset: usize,
    width: usize,
    height: usize,
    x0: usize,
    y0: usize,
    top_down: bool,
    out: &mut [u8],
) -> Result<(), &'static str> {
    let stride = width.div_ceil(32) * 4;
    // 调色板两项各 4 字节（BGR0），比较亮度决定索引 0/1 谁算亮
    let light0 = luma(data.get(54..57).unwrap_or(&[0, 0, 0])) > 127;
    let mut light1 = !light0;
    if let Some(entry) = data.get(58..61) {
        light1 = luma(entry) > 127;
    }
    for y in 0..height {
        let row = if top_down { y } else { height - 1 - y };
        let start = offset + row * stride;
        let Some(line) = data.get(start..start + stride) else {
            return Err("truncated bmp");
        };
        for x in 0..width {
            let index = (line[x / 8] >> (7 - (x % 8))) & 1;
            let light = if index == 0 { light0 } else { light1 };
            if light {
                plot(out, x0 + x, y0 + y);
            }
        }
    }
    Ok(())
}

/// 24 bit：BGR 顺序，行按 4 字节对齐，亮度过 Bayer 阈值算亮。
#[allow(clippy::too_many_arguments)]
fn decode_24bit(
    data: &[u8],
    offset: usize,
    width: usize,
    height: usize,
    x0: usize,
    y0: usize,
    top_down: bool,
    out: &mut [u8],
) -> Result<(), &'static str> {
    let stride = (width * 3).div_ceil(4) * 4;
    for y in 0..height {
        let row = if top_down { y } else { height - 1 - y };
        let start = offset + row * stride;
        let Some(line) = data.get(start..start + width * 3) else {
            return Err("truncated bmp");
        };
        for x in 0..width {
            let bgr = &line[x * 3..x * 3 + 3];
            let threshold = u32::from(BAYER[(y0 + y) % 4][(x0 + x) % 4]) * 16 + 8;
            if luma(bgr) > threshold {
                plot(out, x0 + x, y0 + y);
            }
        }
    }
    Ok(())
}

/// BGRA/BGR 前三个字节的亮度（0–255）。
fn luma(bgr: &[u8]) -> u32 {
    (u32::from(bgr[2]) * 77 + u32::from(bgr[1]) * 150 + u32::from(bgr[0]) * 29) >> 8
}

/// 点亮页式缓冲里的一个像素。
fn plot(out: &mut [u8], x: usize, y: usize) {
    if x >= WIDTH || y >= HEIGHT {
        return;
    }
    let index = (y / 8) * WIDTH + x;
    if let Some(byte) = out.get_mut(index) {
        *byte |= 1 << (y % 8);
    }
}

/// 小端 u32。
fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// 小端 i32。
fn i32_at(data: &[u8], at: usize) -> i32 {
    u32_at(data, at) as i32
}

/// 小端 u16。
fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}
