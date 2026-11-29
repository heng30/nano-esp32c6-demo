//! SSD1306 128×64 OLED 的 SPI 屏：1 bit 帧缓冲 + 按页递交。
//!
//! 收帧链路给来的是 16×16 的 RGB565 tile，这里用 4×4 Bayer 矩阵抖动成两级再置位；
//! 帧缓冲布局与 SSD1306 的 GDDRAM 逐字节一致（每字节同列连续 8 行、bit0 在最上），
//! 所以刷新就是一次连续 SPI 写。

use defmt::info;
use embedded_hal_bus::spi::ExclusiveDevice;
use esp_hal::{Blocking, delay::Delay, gpio::Output, spi::master::Spi};
use ssd1306::{
    Ssd1306,
    command::AddrMode,
    mode::BasicMode,
    prelude::{DisplayRotation, DisplaySize128x64, SPIInterface},
};

/// 屏宽（像素）。
pub const WIDTH: u16 = 128;
/// 屏高（像素）。
pub const HEIGHT: u16 = 64;
/// GDDRAM 页数：每页 8 行。
const PAGES: usize = (HEIGHT / 8) as usize;
/// 整块帧缓冲的字节数。
const BUFFER_LEN: usize = WIDTH as usize * PAGES;
/// 一块 tile 的边长（像素），与链路的 `TILE` 一致。
const TILE: usize = 16;
/// 4×4 有序抖动矩阵：亮度与 `(值 × 16 + 8)` 比较，决定亮还是灭。
const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// SPI 设备（CS 由 `ExclusiveDevice` 按事务翻转）+ 命令/数据选择线。
type Interface =
    SPIInterface<ExclusiveDevice<Spi<'static, Blocking>, Output<'static>, Delay>, Output<'static>>;

/// `ssd1306` 的驱动实例，BasicMode 只做裸写、不自带第二份帧缓冲。
type Panel = Ssd1306<Interface, DisplaySize128x64, BasicMode>;

/// 已初始化的屏与它的 1 bit 帧缓冲。
pub struct Display {
    /// 屏驱动。
    inner: Panel,
    /// 与 GDDRAM 同布局的镜像，抖动结果先落这里，再整页推给屏。
    buffer: [u8; BUFFER_LEN],
}

impl Display {
    /// 复位、初始化并清屏；地址窗口设为整屏。
    pub fn new(
        spi: Spi<'static, Blocking>,
        dc: Output<'static>,
        mut rst: Output<'static>,
        cs: Output<'static>,
        delay: &mut Delay,
    ) -> Self {
        let device = ExclusiveDevice::new(spi, cs, Delay::new()).expect("cs pin");
        let mut inner = Ssd1306::new(
            SPIInterface::new(device, dc),
            DisplaySize128x64,
            DisplayRotation::Rotate0,
        );
        inner.reset(&mut rst, delay).expect("reset ssd1306");
        // 整块连续写只有 horizontal 模式成立，page 模式写满一页会回卷到同页开头
        inner
            .init_with_addr_mode(AddrMode::Horizontal)
            .expect("init ssd1306");
        info!("ssd1306 ready {}x{}", WIDTH, HEIGHT);
        let mut display = Self {
            inner,
            buffer: [0; BUFFER_LEN],
        };
        display.clear();
        display
    }

    /// 清屏：帧缓冲清零后整块推过去。
    pub fn clear(&mut self) {
        self.buffer.fill(0);
        flush(&mut self.inner, &self.buffer, (0, HEIGHT));
    }

    /// 把一块 16×16 的 RGB565 tile 抖动进帧缓冲，并刷新它盖住的那两页。
    pub fn draw_tile(&mut self, x0: u16, y0: u16, pixels: &[u16]) {
        debug_assert_eq!(pixels.len(), TILE * TILE);
        let col0 = usize::from(x0);
        let row0 = usize::from(y0);
        for dy in 0..TILE {
            let row = row0 + dy;
            let page = row / 8;
            if page >= PAGES {
                continue;
            }
            let bit = 1u8 << (row % 8);
            for dx in 0..TILE {
                let col = col0 + dx;
                if col >= WIDTH as usize {
                    continue;
                }
                let at = page * WIDTH as usize + col;
                let threshold = BAYER[dy % 4][dx % 4] * 16 + 8;
                if luma(pixels[dy * TILE + dx]) > threshold {
                    self.buffer[at] |= bit;
                } else {
                    self.buffer[at] &= !bit;
                }
            }
        }
        flush(&mut self.inner, &self.buffer, (y0, y0 + TILE as u16));
    }
}

/// 把帧缓冲里 `rows` 覆盖的那几页整行写进 GDDRAM。
fn flush(inner: &mut Panel, buffer: &[u8], rows: (u16, u16)) {
    let from = usize::from(rows.0) / 8 * WIDTH as usize;
    let to = usize::from(rows.1).div_ceil(8) * WIDTH as usize;
    if inner
        .set_draw_area((0, rows.0 as u8), (WIDTH as u8, rows.1 as u8))
        .is_err()
    {
        info!("ssd1306 window write failed");
        return;
    }
    if inner.draw(&buffer[from..to]).is_err() {
        info!("ssd1306 write failed");
    }
}

/// RGB565 的 8 位亮度（`(2R + 5G + B) / 8`）。
fn luma(rgb: u16) -> u8 {
    let r = u32::from((rgb >> 11) & 0x1F) * 8;
    let g = u32::from((rgb >> 5) & 0x3F) * 4;
    let b = u32::from(rgb & 0x1F) * 8;
    ((r * 2 + g * 5 + b) / 8) as u8
}
