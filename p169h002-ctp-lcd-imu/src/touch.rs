//! CST816T 电容触摸：软件 I2C（SCL=GPIO20 / SDA=GPIO21，地址 0x15）。
//!
//! 硬件 I2C0 已被 MPU-6050 占用（GPIO2/3），这里用开漏 GPIO 手动 bit-bang 100 kHz。

use defmt::warn;
use ecsui::input::event::input::{InputEvent, PointerKind};
use ecsui::types::Fixed;
use esp_hal::delay::Delay;
use esp_hal::gpio::{DriveMode, Flex, OutputConfig, Pin, Pull};

/// 触摸 IC 的 7 位 I2C 地址。
const ADDR: u8 = 0x15;
/// 手势寄存器，后面紧跟点数与 X/Y 坐标。
const REG_GESTURE: u8 = 0x01;
/// 一次读出的字节数：手势、点数、XH、XL、YH、YL。
const TOUCH_BYTES: usize = 6;
/// ChipID 寄存器，CST816T 读回 0xB5。
const REG_CHIP_ID: u8 = 0xA7;
/// CST816T 的 ChipID。
const CHIP_ID_CST816T: u8 = 0xB5;
/// 自动复位时间（秒）：默认 5，有触摸但无有效手势就复位芯片，长按拖拽会被打断。
const REG_AUTO_RESET: u8 = 0xFB;
/// 禁止自动休眠：默认 0 即 2 s 无触摸进 standby，进 standby 后第一下触摸只唤醒、不上报。
const REG_DIS_AUTO_SLEEP: u8 = 0xFE;
/// 软件 I2C 的半周期（微秒），5 µs 约 100 kHz。
const HALF_US: u32 = 5;

/// 开机要写的配置寄存器。
const INIT_REGS: [(u8, u8); 2] = [(REG_AUTO_RESET, 0x00), (REG_DIS_AUTO_SLEEP, 0x01)];

/// 开漏 GPIO 模拟的 I2C 主机。
struct SoftI2c<'d> {
    scl: Flex<'d>,
    sda: Flex<'d>,
    delay: Delay,
}

impl<'d> SoftI2c<'d> {
    fn new(scl_pin: impl Pin + 'd, sda_pin: impl Pin + 'd) -> Self {
        let mut scl = Flex::new(scl_pin);
        let mut sda = Flex::new(sda_pin);
        let config = OutputConfig::default()
            .with_drive_mode(DriveMode::OpenDrain)
            .with_pull(Pull::Up);
        scl.apply_output_config(&config);
        scl.set_input_enable(true);
        scl.set_output_enable(true);
        scl.set_high();
        sda.apply_output_config(&config);
        sda.set_input_enable(true);
        sda.set_output_enable(true);
        sda.set_high();
        Self {
            scl,
            sda,
            delay: Delay::new(),
        }
    }

    fn half(&self) {
        self.delay.delay_micros(HALF_US);
    }

    fn start(&mut self) {
        self.sda.set_high();
        self.scl.set_high();
        self.half();
        self.sda.set_low();
        self.half();
        self.scl.set_low();
        self.half();
    }

    fn stop(&mut self) {
        self.sda.set_low();
        self.half();
        self.scl.set_high();
        self.half();
        self.sda.set_high();
        self.half();
    }

    fn write_bit(&mut self, high: bool) {
        if high {
            self.sda.set_high();
        } else {
            self.sda.set_low();
        }
        self.half();
        self.scl.set_high();
        self.half();
        self.scl.set_low();
        self.half();
    }

    fn read_bit(&mut self) -> bool {
        self.sda.set_high();
        self.half();
        self.scl.set_high();
        self.half();
        let high = self.sda.is_high();
        self.scl.set_low();
        self.half();
        high
    }

    /// 写一个字节，返回是否收到 ACK（SDA 被从机拉低）。
    fn write_byte(&mut self, byte: u8) -> bool {
        for bit in (0..8).rev() {
            self.write_bit((byte >> bit) & 1 != 0);
        }
        self.sda.set_high();
        self.half();
        self.scl.set_high();
        self.half();
        let ack = !self.sda.is_high();
        self.scl.set_low();
        self.half();
        self.sda.set_high();
        self.half();
        ack
    }

    fn read_byte(&mut self, send_ack: bool) -> u8 {
        let mut byte = 0u8;
        for _ in 0..8 {
            byte = (byte << 1) | u8::from(self.read_bit());
        }
        if send_ack {
            self.sda.set_low();
        } else {
            self.sda.set_high();
        }
        self.half();
        self.scl.set_high();
        self.half();
        self.scl.set_low();
        self.half();
        self.sda.set_high();
        self.half();
        byte
    }

    fn write(&mut self, addr: u8, bytes: &[u8]) -> bool {
        self.start();
        if !self.write_byte(addr << 1) {
            self.stop();
            return false;
        }
        for &byte in bytes {
            if !self.write_byte(byte) {
                self.stop();
                return false;
            }
        }
        self.stop();
        true
    }

    fn write_read(&mut self, addr: u8, write: &[u8], buf: &mut [u8]) -> bool {
        self.start();
        if !self.write_byte(addr << 1) {
            self.stop();
            return false;
        }
        for &byte in write {
            if !self.write_byte(byte) {
                self.stop();
                return false;
            }
        }
        self.start();
        if !self.write_byte((addr << 1) | 1) {
            self.stop();
            return false;
        }
        for index in 0..buf.len() {
            buf[index] = self.read_byte(index + 1 < buf.len());
        }
        self.stop();
        true
    }
}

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
    i2c: SoftI2c<'d>,
    /// 上一拍是否按着，用来区分按下沿与抬起沿。
    pressed: bool,
    /// 上一拍是否读失败，只在状态翻转时打日志。
    failing: bool,
}

impl<'d> Cst816<'d> {
    pub fn new(scl_pin: impl Pin + 'd, sda_pin: impl Pin + 'd) -> Self {
        Self {
            i2c: SoftI2c::new(scl_pin, sda_pin),
            pressed: false,
            failing: false,
        }
    }

    /// 读 ChipID 自检：`Some(true)` 是 CST816T，`None` 说明 0x15 上没有器件。
    pub fn probe(&mut self) -> Option<bool> {
        let mut id = [0u8; 1];
        if self.i2c.write_read(ADDR, &[REG_CHIP_ID], &mut id) {
            Some(id[0] == CHIP_ID_CST816T)
        } else {
            None
        }
    }

    /// 写配置寄存器；返回是否全部写成功。
    pub fn init(&mut self) -> bool {
        let mut ok = true;
        for (reg, value) in INIT_REGS {
            if !self.i2c.write(ADDR, &[reg, value]) {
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

    fn sample(&mut self) -> Option<Sample> {
        let mut buf = [0u8; TOUCH_BYTES];
        if !self.i2c.write_read(ADDR, &[REG_GESTURE], &mut buf) {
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
