//! DHT11 温湿度传感器的平台无关驱动。
//!
//! 移植自 crates.io 的 `dht11 0.3.1`（plorefice/dht11-rs，MIT OR Apache-2.0），
//! 但把 trait 换成了 embedded-hal 1.0，并删掉了只对 Cortex-M 有效的 `dwt` 特性。
//!
//! # 引脚要求
//!
//! 单总线是一根开漏线：传感器应答时会主动拉低，主机必须能「松手」让外部上拉把线抬起来。
//! 所以 `GPIO` 的 [`OutputPin::set_high`] 必须是**释放/开漏**语义，不能是推挽输出高——
//! 推挽输出高会和传感器的下拉直接对打，读出来全是超时或校验错。esp-hal 的 `Flex` 属于前者
//! 需要自己包一层（见本仓 `dht11-2` 例子），只想要现成实现的话用带开漏驱动的引脚。
//!
//! # 例子
//!
//! ```ignore
//! let mut sensor = Dht11::new(pin);
//! let mut delay = Delay::new();
//! match sensor.perform_measurement(&mut delay) {
//!     Ok(m) => info!("{}C {}%", m.temperature, m.humidity),
//!     Err(e) => { /* Timeout / CrcMismatch / Gpio */ }
//! }
//! ```

#![no_std]
#![deny(unsafe_code)]
#![deny(missing_docs)]

use embedded_hal::{
    delay::DelayNs,
    digital::{ErrorType, InputPin, OutputPin},
};

/// 等一个电平跳变最多等多少微秒。
const TIMEOUT_US: u16 = 1_000;

/// 驱动错误。
#[derive(Debug)]
pub enum Error<E> {
    /// 等电平跳变超时（传感器没接、接错，或引脚方向配置不对）。
    Timeout,
    /// 五个字节的校验和对不上。
    CrcMismatch,
    /// 引脚读写失败。
    Gpio(E),
}

/// 一次读数。
#[derive(Copy, Clone, Default, Debug)]
pub struct Measurement {
    /// 温度，单位十分之一摄氏度。
    pub temperature: i16,
    /// 相对湿度，单位十分之一百分比。
    pub humidity: u16,
}

/// 挂在单总线上的 DHT11。
pub struct Dht11<GPIO> {
    /// 数据线：拉低起始信号、释放后读回应答与 40 位数据。
    gpio: GPIO,
}

impl<GPIO, E> Dht11<GPIO>
where
    GPIO: ErrorType<Error = E> + InputPin + OutputPin,
{
    /// 接管数据线。
    pub fn new(gpio: GPIO) -> Self {
        Self { gpio }
    }

    /// 拆掉驱动，把引脚还回去。
    pub fn destroy(self) -> GPIO {
        self.gpio
    }

    /// 走一遍完整的握手 + 读 40 位 + 校验。
    pub fn perform_measurement<D>(&mut self, delay: &mut D) -> Result<Measurement, Error<E>>
    where
        D: DelayNs,
    {
        let mut data = [0u8; 5];

        self.perform_handshake(delay)?;

        for i in 0..40 {
            data[i / 8] <<= 1;
            if self.read_bit(delay)? {
                data[i / 8] |= 1;
            }
        }

        // 最后一位后面还有 50µs 低电平，等总线回到空闲电平
        self.wait_for_pulse(true, delay)?;

        let crc = data[0]
            .wrapping_add(data[1])
            .wrapping_add(data[2])
            .wrapping_add(data[3]);
        if crc != data[4] {
            return Err(Error::CrcMismatch);
        }

        // 字节 2 的 bit7 是温度符号，字节 3 是十分位
        let mut temp = i16::from(data[2] & 0x7f) * 10 + i16::from(data[3]);
        if data[2] & 0x80 != 0 {
            temp = -temp;
        }

        Ok(Measurement {
            temperature: temp,
            humidity: u16::from(data[0]) * 10 + u16::from(data[1]),
        })
    }

    /// 起始信号：拉低 ≥18ms 后释放，再吃掉传感器的 80µs 低 + 80µs 高应答。
    fn perform_handshake<D>(&mut self, delay: &mut D) -> Result<(), Error<E>>
    where
        D: DelayNs,
    {
        // 先松手让线上拉到空闲高电平
        self.gpio.set_high().map_err(Error::Gpio)?;
        delay.delay_ms(1);

        self.gpio.set_low().map_err(Error::Gpio)?;
        delay.delay_ms(20);

        self.gpio.set_high().map_err(Error::Gpio)?;
        delay.delay_us(40);

        // 应答脉冲本身就是一个「低 80µs + 高 80µs」的位，借用读位的逻辑吃掉
        self.read_bit(delay)?;

        Ok(())
    }

    /// 读一位：先等 50µs 低电平结束，再比低电平段和高电平段哪个长。
    fn read_bit<D>(&mut self, delay: &mut D) -> Result<bool, Error<E>>
    where
        D: DelayNs,
    {
        let low = self.wait_for_pulse(true, delay)?;
        let high = self.wait_for_pulse(false, delay)?;
        Ok(high > low)
    }

    /// 等到线变成 `level`，返回途中数了多少个 1µs。
    fn wait_for_pulse<D>(&mut self, level: bool, delay: &mut D) -> Result<u32, Error<E>>
    where
        D: DelayNs,
    {
        let mut count = 0;

        while self.read_line()? != level {
            count += 1;
            if count > u32::from(TIMEOUT_US) {
                return Err(Error::Timeout);
            }
            delay.delay_us(1);
        }

        Ok(count)
    }

    /// 读当前线电平。
    fn read_line(&mut self) -> Result<bool, Error<E>> {
        self.gpio.is_high().map_err(Error::Gpio)
    }
}
