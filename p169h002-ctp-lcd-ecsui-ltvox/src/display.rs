//! ST7789V 的 4 线 SPI 驱动：240×280 RGB565，只做窗口设置与按行递交。
//!
//! 显存是 240×320，280 行的可视区纵向居中（上下各 20 行不显示）。

use core::sync::atomic::{AtomicU32, Ordering};

use defmt::info;
use ecsui::types::PhysicalRect;
use esp_hal::{Blocking, delay::Delay, gpio::Output, spi::master::Spi};

/// 可视区宽度（像素）。
pub const WIDTH: u16 = 240;
/// 可视区高度（像素）。
pub const HEIGHT: u16 = 280;
/// 显存高（像素）。
const RAM_HEIGHT: u16 = 320;
/// 可视区在显存里的纵向偏移。
const Y_OFFSET: u16 = (RAM_HEIGHT - HEIGHT) / 2;

const SWRESET: u8 = 0x01;
const SLPOUT: u8 = 0x11;
const NORON: u8 = 0x13;
const INVON: u8 = 0x21;
const DISPON: u8 = 0x29;
const CASET: u8 = 0x2A;
const RASET: u8 = 0x2B;
const RAMWR: u8 = 0x2C;

/// 一条初始化命令：命令字节、数据、执行后要等的毫秒数。
struct Init {
    cmd: u8,
    data: &'static [u8],
    wait_ms: u16,
}

/// 上电初始化序列，按 ST7789V 手册的典型值。
const INIT: &[Init] = &[
    Init {
        cmd: SWRESET,
        data: &[],
        wait_ms: 120,
    },
    Init {
        cmd: SLPOUT,
        data: &[],
        wait_ms: 120,
    },
    // 65k 色、16 位 RGB565。
    Init {
        cmd: 0x3A,
        data: &[0x55],
        wait_ms: 0,
    },
    // 竖屏、RGB 顺序、刷新方向自上而下。
    Init {
        cmd: 0x36,
        data: &[0x00],
        wait_ms: 0,
    },
    Init {
        cmd: 0xB2,
        data: &[0x0C, 0x0C, 0x00, 0x33, 0x33],
        wait_ms: 0,
    },
    Init {
        cmd: 0xB7,
        data: &[0x35],
        wait_ms: 0,
    },
    Init {
        cmd: 0xBB,
        data: &[0x19],
        wait_ms: 0,
    },
    Init {
        cmd: 0xC0,
        data: &[0x2C],
        wait_ms: 0,
    },
    Init {
        cmd: 0xC2,
        data: &[0x01],
        wait_ms: 0,
    },
    Init {
        cmd: 0xC3,
        data: &[0x12],
        wait_ms: 0,
    },
    Init {
        cmd: 0xC4,
        data: &[0x20],
        wait_ms: 0,
    },
    Init {
        cmd: 0xC6,
        data: &[0x0F],
        wait_ms: 0,
    },
    Init {
        cmd: 0xD0,
        data: &[0xA4, 0xA1],
        wait_ms: 0,
    },
    Init {
        cmd: 0xE0,
        data: &[
            0xD0, 0x08, 0x11, 0x08, 0x0C, 0x15, 0x39, 0x33, 0x50, 0x36, 0x13, 0x14, 0x29, 0x2D,
        ],
        wait_ms: 0,
    },
    Init {
        cmd: 0xE1,
        data: &[
            0xD0, 0x08, 0x10, 0x08, 0x06, 0x06, 0x39, 0x44, 0x51, 0x0B, 0x16, 0x14, 0x2F, 0x31,
        ],
        wait_ms: 0,
    },
    Init {
        cmd: INVON,
        data: &[],
        wait_ms: 0,
    },
    Init {
        cmd: NORON,
        data: &[],
        wait_ms: 10,
    },
    Init {
        cmd: DISPON,
        data: &[],
        wait_ms: 120,
    },
];

/// 统计窗口内推出去的字节数，由主循环每两秒取走一次。
pub static BYTES_SENT: AtomicU32 = AtomicU32::new(0);
/// 统计窗口内 `blit` 花掉的微秒数（u32 够两秒窗口用）。
pub static BLIT_US: AtomicU32 = AtomicU32::new(0);

/// 已初始化的屏。
pub struct Display<'d> {
    spi: Spi<'d, Blocking>,
    /// 命令/数据选择：低电平是命令。
    dc: Output<'d>,
    /// 片选，低有效。
    cs: Output<'d>,
}

impl<'d> Display<'d> {
    /// 硬件复位并按 [`INIT`] 初始化，结束时屏已点亮。
    pub fn new(
        spi: Spi<'d, Blocking>,
        dc: Output<'d>,
        cs: Output<'d>,
        mut rst: Output<'d>,
        delay: &mut Delay,
    ) -> Self {
        rst.set_low();
        delay.delay_millis(20u32);
        rst.set_high();
        delay.delay_millis(120u32);

        let mut display = Self { spi, dc, cs };
        for step in INIT {
            display.command(step.cmd, step.data);
            if step.wait_ms != 0 {
                delay.delay_millis(u32::from(step.wait_ms));
            }
        }
        info!("st7789 ready {}x{}", WIDTH, HEIGHT);
        display
    }

    /// 发一条命令连同它的参数。
    fn command(&mut self, cmd: u8, data: &[u8]) {
        self.cs.set_low();
        self.dc.set_low();
        self.write(&[cmd]);
        if !data.is_empty() {
            self.dc.set_high();
            self.write(data);
        }
        self.cs.set_high();
    }

    fn write(&mut self, bytes: &[u8]) {
        if self.spi.write(bytes).is_err() {
            info!("st7789 write failed");
        }
    }

    fn begin_pixels(&mut self, x: u16, y: u16, w: u16, h: u16) {
        let x1 = x + w - 1;
        let y0 = y + Y_OFFSET;
        let y1 = y0 + h - 1;
        self.command(CASET, &[(x >> 8) as u8, x as u8, (x1 >> 8) as u8, x1 as u8]);
        self.command(RASET, &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8]);
        self.cs.set_low();
        self.dc.set_low();
        self.write(&[RAMWR]);
        self.dc.set_high();
    }

    fn end_pixels(&mut self) {
        self.cs.set_high();
    }

    /// 直接用纯色填一块可见区矩形（坐标以 240×280 可视区为准）。
    pub fn fill_rect(&mut self, x: u16, y: u16, w: u16, h: u16, rgb565: u16) {
        if w == 0 || h == 0 {
            return;
        }
        let hi = (rgb565 >> 8) as u8;
        let lo = rgb565 as u8;
        let mut chunk = [0u8; 256];
        let mut i = 0;
        while i < 256 {
            chunk[i] = hi;
            chunk[i + 1] = lo;
            i += 2;
        }
        let mut left = w as usize * h as usize * 2;
        self.begin_pixels(x, y, w, h);
        while left > 0 {
            let n = left.min(chunk.len());
            self.write(&chunk[..n]);
            left -= n;
        }
        self.end_pixels();
    }

    /// 在动画区画一个 7×7 的圆点（半径 3）。
    pub fn draw_dot(&mut self, cx: u16, cy: u16, rgb565: u16) {
        let hi = (rgb565 >> 8) as u8;
        let lo = rgb565 as u8;
        let mut buf = [0xFFu8; 7 * 7 * 2];
        for dy in 0..7i32 {
            for dx in 0..7i32 {
                let rx = dx - 3;
                let ry = dy - 3;
                if rx * rx + ry * ry <= 13 {
                    let idx = ((dy * 7 + dx) * 2) as usize;
                    buf[idx] = hi;
                    buf[idx + 1] = lo;
                }
            }
        }
        self.begin_pixels(cx - 3, cy - 3, 7, 7);
        self.write(&buf);
        self.end_pixels();
    }

    /// 递交 `frame` 里 `area` 盖住的那几行。`frame` 是整帧 RGB565（高字节在前）。
    pub fn blit(&mut self, frame: &[u8], area: PhysicalRect) {
        let started = esp_hal::time::Instant::now();
        let stride = WIDTH as usize * 2;
        let x0 = area.x();
        let x1 = area.right() - 1;
        for row in area.y()..area.bottom() {
            let start = row as usize * stride + x0 as usize * 2;
            let end = start + area.width() as usize * 2;
            let caset = [(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8];
            let ras = row + Y_OFFSET;
            self.command(CASET, &caset);
            self.command(
                RASET,
                &[(ras >> 8) as u8, ras as u8, (ras >> 8) as u8, ras as u8],
            );
            self.command(RAMWR, &frame[start..end]);
        }
        BYTES_SENT.fetch_add(
            u32::from(area.width()) * u32::from(area.height()) * 2,
            Ordering::Relaxed,
        );
        BLIT_US.fetch_add(started.elapsed().as_micros() as u32, Ordering::Relaxed);
    }
}
