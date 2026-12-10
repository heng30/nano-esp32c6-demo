//! CST816T 电容触摸（I2C，地址 0x15）：轮询单点坐标并转成 ecsui 的指针事件。

use defmt::warn;
use ecsui::input::event::input::{InputEvent, PointerKind};
use ecsui::types::Fixed;
use esp_hal::{Blocking, i2c::master::I2c};

/// 触摸 IC 的 7 位 I2C 地址。
const ADDR: u8 = 0x15;
/// 手势寄存器，后面紧跟点数与两组坐标。
const REG_GESTURE: u8 = 0x01;
/// 一次读出的字节数：手势、点数、XH、XL、YH、YL。
const TOUCH_BYTES: usize = 6;
/// ChipID 寄存器，CST816T 读回 0xB5。
const REG_CHIP_ID: u8 = 0xA7;
/// CST816T 的 ChipID。
const CHIP_ID_CST816T: u8 = 0xB5;
/// 自动复位时间（秒）：默认 5，有触摸但无有效手势就复位芯片，长按拖拽会被它打断。
const REG_AUTO_RESET: u8 = 0xFB;
/// 禁止自动休眠：默认 0 即 2 s 无触摸进 standby，进 standby 后第一下触摸只唤醒、不上报。
const REG_DIS_AUTO_SLEEP: u8 = 0xFE;

/// 开机要写的配置寄存器。
const INIT_REGS: [(u8, u8); 2] = [
    // 0 = 关掉自动复位，免得拖着光圈旋钮被芯片自己复位。
    (REG_AUTO_RESET, 0x00),
    // 非 0 = 关掉自动休眠，代价是动态模式常开、多约 1.6 mA。
    (REG_DIS_AUTO_SLEEP, 0x01),
];

/// 一次采样结果。
struct Sample {
    /// 触点坐标（屏像素）。
    x: u16,
    /// 触点坐标（屏像素）。
    y: u16,
    /// 这一拍是否按着。
    pressed: bool,
}

/// 触摸屏驱动。
pub struct Cst816<'d> {
    i2c: I2c<'d, Blocking>,
    /// 上一拍是否按着，用来区分按下沿与抬起沿。
    pressed: bool,
    /// 上一拍是否读失败，只在状态翻转时打日志。
    failing: bool,
}

impl<'d> Cst816<'d> {
    pub fn new(i2c: I2c<'d, Blocking>) -> Self {
        Self {
            i2c,
            pressed: false,
            failing: false,
        }
    }

    /// 读 ChipID 自检：返回 `Some(true)` 是 CST816T，`Some(false)` 是别的型号，
    /// `None` 说明 0x15 上没有器件（触摸不是 I2C，或接线错了）。
    pub fn probe(&mut self) -> Option<bool> {
        let mut id = [0u8; 1];
        self.i2c
            .write_read(ADDR, &[REG_CHIP_ID], &mut id)
            .ok()
            .map(|_| id[0] == CHIP_ID_CST816T)
    }

    /// 写配置寄存器；返回是否全部写成功。
    pub fn init(&mut self) -> bool {
        let mut ok = true;
        for (reg, value) in INIT_REGS {
            if self.i2c.write(ADDR, &[reg, value]).is_err() {
                ok = false;
            }
        }
        ok
    }

    /// 采样一次并给出事件；状态没变且没移动时返回 `None`。
    pub fn poll(&mut self) -> Option<InputEvent> {
        let sample = self.sample()?;
        let (x, y) = (
            Fixed::from_int(i32::from(sample.x)),
            Fixed::from_int(i32::from(sample.y)),
        );
        let kind = PointerKind::Mouse;
        match (sample.pressed, self.pressed) {
            (true, false) => Some(InputEvent::PointerDown { kind, id: 0, x, y }),
            (true, true) => Some(InputEvent::PointerMove { kind, id: 0, x, y }),
            (false, true) => Some(InputEvent::PointerUp { kind, id: 0, x, y }),
            (false, false) => None,
        }
        .inspect(|_| self.pressed = sample.pressed)
    }

    /// 读寄存器块；I2C 出错时当作没触摸，避免一帧就把 UI 卡死。
    fn sample(&mut self) -> Option<Sample> {
        let mut buf = [0u8; TOUCH_BYTES];
        if self.i2c.write_read(ADDR, &[REG_GESTURE], &mut buf).is_err() {
            if !self.failing {
                self.failing = true;
                warn!("cst816 read failed");
            }
            self.pressed = false;
            return None;
        }
        if self.failing {
            self.failing = false;
            warn!("cst816 back online");
        }
        let points = buf[1] & 0x0F;
        Some(Sample {
            x: u16::from(buf[2] & 0x0F) << 8 | u16::from(buf[3]),
            y: u16::from(buf[4] & 0x0F) << 8 | u16::from(buf[5]),
            pressed: points > 0,
        })
    }
}
