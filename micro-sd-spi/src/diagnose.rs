//! 物理层自检：不经过 SPI 外设，手动拉 CS 发 CMD0，看卡有没有回 0x01。
//! 用来区分「接线/供电不对」和「SPI 配置不对」——两条路径只会有一条失败。

use esp_hal::delay::Delay;
use esp_hal::gpio::{Flex, InputConfig, OutputConfig, Pull};

/// 软 SPI 半周期（微秒），等效约 250 kHz
const HALF_PERIOD_US: u32 = 2;
/// 进 SPI 模式前至少要 74 个时钟
const WARMUP_BYTES: usize = 10;

/// 四根线（自检跑完原样交给 SPI 外设）
pub struct Lines<'a> {
    pub sck: Flex<'a>,
    pub mosi: Flex<'a>,
    pub miso: Flex<'a>,
    pub cs: Flex<'a>,
}

impl<'a> Lines<'a> {
    /// 配好方向：SCK/MOSI/CS 输出（CS 空闲为高），MISO 输入上拉
    pub fn new(sck: Flex<'a>, mosi: Flex<'a>, miso: Flex<'a>, cs: Flex<'a>) -> Self {
        let mut lines = Self {
            sck,
            mosi,
            miso,
            cs,
        };
        lines.sck.apply_output_config(&OutputConfig::default());
        lines.mosi.apply_output_config(&OutputConfig::default());
        lines.cs.apply_output_config(&OutputConfig::default());
        lines
            .miso
            .apply_input_config(&InputConfig::default().with_pull(Pull::Up));
        lines.sck.set_output_enable(true);
        lines.mosi.set_output_enable(true);
        lines.cs.set_output_enable(true);
        lines.miso.set_input_enable(true);
        lines.sck.set_low();
        lines.mosi.set_high();
        lines.cs.set_high();
        lines
    }

    /// 四根线当输入上拉各读一次（SCK/MOSI/CS 读回低说明被外部强拉低）
    pub fn levels(&mut self) -> [bool; 4] {
        let sck = read_high(&mut self.sck);
        let mosi = read_high(&mut self.mosi);
        let miso = read_high(&mut self.miso);
        let cs = read_high(&mut self.cs);
        drive(&mut self.sck);
        drive(&mut self.mosi);
        drive(&mut self.cs);
        self.sck.set_low();
        self.mosi.set_high();
        self.cs.set_high();
        [sck, mosi, miso, cs]
    }

    /// 发一条 CMD0（GO_IDLE_STATE），返回卡的第一个响应字节
    pub fn cmd0(&mut self, delay: &Delay) -> u8 {
        for _ in 0..WARMUP_BYTES {
            self.transfer(0xFF, delay);
        }
        self.cs.set_low();
        for byte in [0x40u8, 0x00, 0x00, 0x00, 0x00, 0x95] {
            self.transfer(byte, delay);
        }
        // 卡最多用 8 个字节的时间回响应
        let mut response = 0xFF;
        for _ in 0..8 {
            response = self.transfer(0xFF, delay);
            if response != 0xFF {
                break;
            }
        }
        self.cs.set_high();
        self.transfer(0xFF, delay);
        response
    }

    /// CS 拉高时 MISO 的电平：卡在驱动 MISO 时这里应该是高
    pub fn miso_high(&mut self) -> bool {
        self.miso.set_input_enable(true);
        self.miso.is_high()
    }

/// 全双工交换一个字节（MSB first）
    fn transfer(&mut self, byte: u8, delay: &Delay) -> u8 {
        let mut read = 0u8;
        for bit in (0..8).rev() {
            if byte & (1 << bit) != 0 {
                self.mosi.set_high();
            } else {
                self.mosi.set_low();
            }
            delay.delay_micros(HALF_PERIOD_US);
            self.sck.set_high();
            delay.delay_micros(HALF_PERIOD_US);
            read = (read << 1) | u8::from(self.miso.is_high());
            self.sck.set_low();
        }
        read
    }
}

/// 临时当输入上拉读一次电平，之后由 [`drive`] 恢复成输出
fn read_high(pin: &mut Flex<'_>) -> bool {
    pin.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
    pin.set_output_enable(false);
    pin.set_input_enable(true);
    pin.is_high()
}

/// 把引脚恢复成推挽输出（值为 0，由调用方随后设电平）
fn drive(pin: &mut Flex<'_>) {
    pin.apply_output_config(&OutputConfig::default());
    pin.set_output_enable(true);
}
