//! 外部 USB-TTL 模块经 **UART1** 与板子通信：收到什么原样吐回去，每秒再主动发一行心跳。
//!
//! 接线见 `README.md`：TX=GPIO4 / RX=GPIO5 / GND 共地。特意不用 UART0（GPIO16/17）——
//! 板载 CH343P 由 3V3 供电、其 TXD 一直在推挽驱动 GPIO17，外部模块的 TXD 会被它顶住
//! （表现为「能收不能发」）。日志仍走 RTT。

#![no_std]
#![no_main]

use core::fmt::Write as _;

use defmt::info;
use embassy_executor::Spawner;
use embassy_time::{Duration, Instant, with_timeout};
use embedded_io_async::Write;
use esp_hal::{
    clock::CpuClock,
    uart::{Config as UartConfig, RxError, Uart},
};
use panic_rtt_target as _;

esp_bootloader_esp_idf::esp_app_desc!();

/// 波特率，必须与上位机串口工具一致。
const UART_BAUD: u32 = 115_200;
/// 心跳间隔。
const HEARTBEAT_MS: u64 = 1_000;
/// 单次读等待上限：超时就回去查心跳，别让没数据时心跳也停。
const READ_TIMEOUT_MS: u64 = 250;

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let mut uart = Uart::new(
        peripherals.UART1,
        UartConfig::default().with_baudrate(UART_BAUD),
    )
    .expect("uart config")
    .with_tx(peripherals.GPIO4)
    .with_rx(peripherals.GPIO5)
    .into_async();

    info!("uart1 ready: tx=gpio4 rx=gpio5 baud={}", UART_BAUD);

    let start = Instant::now();
    let mut last_beat = Instant::now();
    let mut rx_bytes: u32 = 0;
    let mut buf = [0u8; 64];

    loop {
        match with_timeout(
            Duration::from_millis(READ_TIMEOUT_MS),
            uart.read_async(&mut buf),
        )
        .await
        {
            Ok(Ok(n)) => {
                rx_bytes += n as u32;
                info!("rx {} bytes", n);
                uart.write_all(&buf[..n]).await.expect("uart write");
            }
            // 线路毛刺是数组失配/终端拔插时的常见现象，不丢数据也不用刷屏
            Ok(Err(RxError::GlitchOccurred)) => {}
            Ok(Err(e)) => info!("uart rx error: {:?}", e),
            Err(_) => {}
        }

        if last_beat.elapsed() >= Duration::from_millis(HEARTBEAT_MS) {
            last_beat = Instant::now();
            let mut line = heapless::String::<64>::new();
            let _ = write!(
                &mut line,
                "\r\n[hb] up={}s rx={}B\r\n",
                start.elapsed().as_secs(),
                rx_bytes
            );
            info!("beat up={}s rx={}B", start.elapsed().as_secs(), rx_bytes);
            uart.write_all(line.as_bytes()).await.expect("uart write");
        }
    }
}
