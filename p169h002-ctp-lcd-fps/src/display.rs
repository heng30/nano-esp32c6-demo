//! ST7789V 的 4 线 SPI 驱动，只为测速：窗口一次设好、整帧连着写。
//!
//! 命令表取自 `p169h002-ctp-lcd-ecsui-template/src/display.rs`，去掉脏区与统计，
//! 多一个逐行递交的版本用来对比「每行设一次窗口」多花的命令开销。

use defmt::info;
use esp_hal::{
    Blocking,
    delay::Delay,
    gpio::Output,
    spi::master::{Config, Spi},
    time::Rate,
};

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

    /// 换 SPI 时钟，超出芯片上限时 `apply_config` 直接拒绝、保持原频率。
    pub fn set_frequency(&mut self, mhz: u32) {
        let config = Config::default().with_frequency(Rate::from_mhz(mhz));
        if self.spi.apply_config(&config).is_err() {
            info!("spi {}MHz rejected", mhz);
        }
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

    /// 把整帧的行区间设为写窗口。
    fn set_window(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) {
        self.command(
            CASET,
            &[(x0 >> 8) as u8, x0 as u8, (x1 >> 8) as u8, x1 as u8],
        );
        self.command(
            RASET,
            &[(y0 >> 8) as u8, y0 as u8, (y1 >> 8) as u8, y1 as u8],
        );
    }

    /// 一次设好整块窗口再连续写像素：SPI 上没有命令插空，这是屏能吃到的上限。
    pub fn blit_full(&mut self, frame: &[u8]) {
        self.set_window(0, Y_OFFSET, WIDTH - 1, Y_OFFSET + HEIGHT - 1);
        self.command(RAMWR, frame);
    }

    /// 每行设一次窗口再写一行，跟 `p169h002-ctp-lcd-ecsui-template` 的递交方式一样。
    pub fn blit_rows(&mut self, frame: &[u8]) {
        let stride = WIDTH as usize * 2;
        for row in 0..HEIGHT {
            let y = row + Y_OFFSET;
            self.set_window(0, y, WIDTH - 1, y);
            self.command(RAMWR, &frame[row as usize * stride..][..stride]);
        }
    }
}
