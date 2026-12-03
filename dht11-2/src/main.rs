#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

use core::convert::Infallible;

use defmt::info;
use dht11::{Dht11, Error};
use embassy_executor::Spawner;
use embassy_time::Timer;
use embedded_hal::digital::{ErrorType, InputPin, OutputPin};
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Flex, InputConfig, Pin, Pull},
    timer::timg::TimerGroup,
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 两次读数的最小间隔。手册要求 ≥1s，这里取 2.5s 留余量。
const INTERVAL_MS: u64 = 2500;

/// 上电后等传感器稳定再读（手册 1s）。
const WARMUP_MS: u64 = 1000;

/// 开漏语义的引脚包装，喂给 `lib/dht11`。
///
/// 库里的 `set_high()` 意思是「松开总线让上拉拉高」——推挽输出高会和传感器应答时的下拉打架，
/// 所以这里 `set_high` 直接关掉输出驱动，引脚退回上拉输入。
struct Dht11Pin {
    /// DATA 线，输出驱动与输入缓冲各自独立开关。
    pin: Flex<'static>,
}

impl Dht11Pin {
    /// 接管 DATA 脚。模块自带 10kΩ 上拉，内部上拉再补一层。
    fn new(pin: impl Pin + 'static) -> Self {
        let mut pin = Flex::new(pin);
        pin.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
        pin.set_input_enable(true);
        Self { pin }
    }
}

impl ErrorType for Dht11Pin {
    type Error = Infallible;
}

impl OutputPin for Dht11Pin {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        // 先定电平再开驱动，避免上电瞬间把线拉出毛刺
        self.pin.set_low();
        self.pin.set_output_enable(true);
        Ok(())
    }

    fn set_high(&mut self) -> Result<(), Self::Error> {
        self.pin.set_output_enable(false);
        Ok(())
    }
}

impl InputPin for Dht11Pin {
    fn is_high(&mut self) -> Result<bool, Self::Error> {
        Ok(self.pin.is_high())
    }

    fn is_low(&mut self) -> Result<bool, Self::Error> {
        Ok(self.pin.is_low())
    }
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    // DATA = GPIO18（避开 USB 12/13、strapping 8/9/15、串口 16/17）
    let mut sensor = Dht11::new(Dht11Pin::new(peripherals.GPIO18));
    let mut delay = Delay::new();

    Timer::after_millis(WARMUP_MS).await;
    info!("dht11 (lib/dht11) ready");

    loop {
        match sensor.perform_measurement(&mut delay) {
            // 库给的单位是十分之一，拆开才能打出带一位小数的值
            Ok(m) => {
                let t = m.temperature.unsigned_abs();
                info!(
                    "humidity={}.{}%RH temperature={}{}.{}C",
                    m.humidity / 10,
                    m.humidity % 10,
                    if m.temperature < 0 { "-" } else { "" },
                    t / 10,
                    t % 10
                );
            }
            Err(e) => match e {
                Error::Timeout => info!("read failed: timeout"),
                Error::CrcMismatch => info!("read failed: crc mismatch"),
                Error::Gpio(_) => info!("read failed: gpio"),
            },
        }
        Timer::after_millis(INTERVAL_MS).await;
    }
}
