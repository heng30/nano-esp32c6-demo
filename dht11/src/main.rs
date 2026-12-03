#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]

use defmt::info;
use embassy_executor::Spawner;
use embassy_time::Timer;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Flex, InputConfig, Pin, Pull},
    time::{Duration, Instant},
    timer::timg::TimerGroup,
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 两次读数的最小间隔。手册要求 ≥1s，这里取 2.5s 留余量。
const INTERVAL_MS: u64 = 2500;

/// 上电后等传感器稳定再读（手册 1s）。
const WARMUP_MS: u64 = 1000;

/// 起始信号低电平保持时间（手册 ≥18ms）。
const START_LOW: Duration = Duration::from_millis(20);

/// 释放总线后维持高电平的时间，让传感器认到上升沿。
const START_RELEASE: Duration = Duration::from_micros(30);

/// 单次电平跳变的最长等待：响应脉冲 80µs，每位最长的低电平 50µs + 高电平 70µs。
const EDGE_TIMEOUT: Duration = Duration::from_micros(200);

/// 位判定阈值：高电平 26–28µs 判 0、70µs 判 1，取中间偏 0 侧。
const ONE_THRESHOLD: Duration = Duration::from_micros(45);

/// 读取失败的原因。
#[derive(defmt::Format)]
enum Error {
    /// 等某个电平跳变超时，带上是哪一步。
    Timeout(&'static str),
    /// 前四字节之和对不上第五字节。
    Checksum { sum: u8, checksum: u8 },
}

/// 一次读数。
#[derive(defmt::Format)]
struct Reading {
    /// 相对湿度整数部分，%RH。
    humidity: u8,
    /// 温度整数部分，°C。
    temperature: i8,
}

/// DHT11 单总线驱动：一根线既做输出（起始信号）又做输入（读位宽）。
struct Dht11<'d> {
    /// DATA 线，输出时开驱动、读完立刻释放成上拉输入。
    pin: Flex<'d>,
}

impl<'d> Dht11<'d> {
    /// 接管 DATA 脚。模块自带 10kΩ 上拉，内部上拉再补一层（缺了它读出来全是超时）。
    fn new(pin: impl Pin + 'd) -> Self {
        let mut pin = Flex::new(pin);
        pin.apply_input_config(&InputConfig::default().with_pull(Pull::Up));
        pin.set_input_enable(true);
        Self { pin }
    }

    /// 走一遍完整的单总线时序，返回校验通过的温湿度。
    fn read(&mut self) -> Result<Reading, Error> {
        self.pin.set_output_enable(true);
        self.pin.set_low();
        Delay::new().delay(START_LOW);
        self.pin.set_high();
        Delay::new().delay(START_RELEASE);
        self.pin.set_output_enable(false);

        // 应答：传感器 20–40µs 后拉低 80µs，再拉高 80µs
        self.wait(false, "response low")?;
        self.wait(true, "response high")?;
        self.wait(false, "response start")?;

        let mut bytes = [0u8; 5];
        for byte in &mut bytes {
            for _ in 0..8 {
                // 每位先有 50µs 低电平，随后的高电平宽度决定 0/1
                self.wait(true, "bit start")?;
                let high = self.wait(false, "bit end")?;
                *byte <<= 1;
                if high > ONE_THRESHOLD {
                    *byte |= 1;
                }
            }
        }
        // 最后一位后的 50µs 低电平，等总线放开
        self.wait(true, "bus idle")?;

        let sum = bytes[0]
            .wrapping_add(bytes[1])
            .wrapping_add(bytes[2])
            .wrapping_add(bytes[3]);
        if sum != bytes[4] {
            return Err(Error::Checksum {
                sum,
                checksum: bytes[4],
            });
        }

        // 字节 1、3 是小数部分，DHT11 恒为 0，直接丢掉
        Ok(Reading {
            humidity: bytes[0],
            temperature: bytes[2] as i8,
        })
    }

    /// 等引脚出现 `high` 电平，返回从进入函数起的等待时长。
    fn wait(&mut self, high: bool, step: &'static str) -> Result<Duration, Error> {
        let start = Instant::now();
        loop {
            if self.pin.is_high() == high {
                return Ok(start.elapsed());
            }
            if start.elapsed() > EDGE_TIMEOUT {
                return Err(Error::Timeout(step));
            }
        }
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
    let mut sensor = Dht11::new(peripherals.GPIO18);

    Timer::after_millis(WARMUP_MS).await;
    info!("dht11 ready");

    loop {
        match sensor.read() {
            Ok(r) => info!("humidity={}%RH temperature={}C", r.humidity, r.temperature),
            Err(e) => info!("read failed: {}", e),
        }
        Timer::after_millis(INTERVAL_MS).await;
    }
}
