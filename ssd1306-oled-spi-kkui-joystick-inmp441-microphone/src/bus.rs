//! spi2 总线共享：屏（8 MHz）与 SD 卡（20 MHz）只能挂在同一条 SPI2 上，
//! 因为 C6 的 SPI0/1 被 flash 独占。
//!
//! 做法是把 `Spi` 放进全局槽位，每个设备自己持 CS 与频率，事务开始时切频、
//! 拉低 CS，结束时（无论成败）拉高 CS。

use embedded_hal::{
    delay::DelayNs,
    spi::{ErrorType, Operation, SpiBus, SpiDevice},
};
use esp_hal::{
    Blocking,
    delay::Delay,
    gpio::Output,
    spi::{Error as SpiError, master::Config as SpiConfig, master::Spi},
    time::Rate,
};

use crate::shared::Shared;

/// 共享的 SPI2 总线。
static BUS: Shared<Option<Spi<'static, Blocking>>> = Shared::new(None);

/// 装上总线；初始化阶段调用一次，之后所有设备都用它。
pub fn install(spi: Spi<'static, Blocking>) {
    BUS.with(|slot| *slot = Some(spi));
}

/// SD 卡上电后要先在 CS 高电平下看到 ≥74 个时钟才理 CMD0。
///
/// 直接操作总线、不经过 [`BusDevice`]：那片设备的 CS 会被拉低，卡就进不了 SPI 模式。
pub fn warmup() {
    BUS.with(|slot| {
        if let Some(spi) = slot.as_mut() {
            let _ = spi.apply_config(&SpiConfig::default().with_frequency(Rate::from_khz(400)));
            let _ = spi.write(&[0xFF; 10]);
        }
    });
}

/// 挂在共享总线上的一片设备：自己的 CS 与目标时钟。
pub struct BusDevice {
    /// 片选，低有效。
    cs: Output<'static>,
    /// 本设备的事务时钟，运行时可改（SD 卡开卡要降速）。
    freq: &'static Shared<Rate>,
}

impl BusDevice {
    /// 用片选与目标时钟建一片设备。
    pub const fn new(cs: Output<'static>, freq: &'static Shared<Rate>) -> Self {
        Self { cs, freq }
    }
}

impl ErrorType for BusDevice {
    type Error = SpiError;
}

impl SpiDevice for BusDevice {
    fn transaction(&mut self, operations: &mut [Operation<'_, u8>]) -> Result<(), Self::Error> {
        BUS.with(|slot| {
            let Some(spi) = slot.as_mut() else {
                return Err(SpiError::Unknown);
            };
            // 总线在设备之间来回换频，每次事务都重设一遍最省心。
            let freq = self.freq.with(|freq| *freq);
            spi.apply_config(&SpiConfig::default().with_frequency(freq))
                .map_err(|_| SpiError::Unknown)?;
            self.cs.set_low();
            let mut result = Ok(());
            for operation in operations.iter_mut() {
                result = match operation {
                    Operation::Read(words) => SpiBus::read(spi, words),
                    Operation::Write(words) => SpiBus::write(spi, words),
                    Operation::TransferInPlace(words) => SpiBus::transfer_in_place(spi, words),
                    Operation::Transfer(read, write) => SpiBus::transfer(spi, read, write),
                    Operation::DelayNs(ns) => {
                        Delay::new().delay_ns(*ns);
                        Ok(())
                    }
                };
                if result.is_err() {
                    break;
                }
            }
            self.cs.set_high();
            result
        })
    }
}
