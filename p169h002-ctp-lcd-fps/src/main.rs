//! P169H002-CTP（1.69 寸 240×280 ST7789V）的刷屏上限测试：不跑 UI，只量把一整帧
//! RGB565 推给屏要多久，从而得出这块屏 + 这条 SPI 能到多少 fps。
//!
//! 每档 SPI 时钟跑两种递交方式：
//! - `full`：整块窗口一次设好，连着写 240×280×2 字节 —— 屏能吃到的上限。
//! - `rows`：每行设一次 CASET/RASET 再写一行 —— `p169h002-ctp-lcd-ecsui-template`
//!   的递交方式，两者之差就是逐行命令的开销。
//!
//! 时序只计 `blit` 本身，帧内容的反相（`frame` 原地取反）在计时之外。

#![no_std]
#![no_main]

mod display;
mod text;

use defmt::info;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Level, Output, OutputConfig},
    spi::master::{Config as SpiConfig, Spi},
    time::Rate,
};
use panic_rtt_target as _;
use static_cell::StaticCell;

esp_bootloader_esp_idf::esp_app_desc!();

/// 一整帧 RGB565 的字节数。
const FRAME_BYTES: usize = display::WIDTH as usize * display::HEIGHT as usize * 2;
/// 每档时钟、每种递交方式的测量时长（毫秒）。
const RUN_MS: u64 = 5_000;
/// 要扫的 SPI 时钟（MHz）。C6 的 SPI 上限是 80 MHz。
const SPI_FREQS_MHZ: &[u32] = &[20, 40, 60, 80];

/// 帧缓冲，240×280 RGB565 放不进栈，落 `.bss`。
static FRAME: StaticCell<[u8; FRAME_BYTES]> = StaticCell::new();

#[esp_hal::main]
fn main() -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);
    let mut delay = Delay::new();

    // 接线见 README：SCK=GPIO6、SDA=GPIO7、CS=GPIO10、DC=GPIO11、RST=GPIO18、PWR=GPIO19。
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(SPI_FREQS_MHZ[0])),
    )
    .expect("spi config")
    .with_sck(peripherals.GPIO6)
    .with_mosi(peripherals.GPIO7);
    let mut screen = display::Display::new(
        spi,
        Output::new(peripherals.GPIO11, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO10, Level::High, OutputConfig::default()),
        Output::new(peripherals.GPIO18, Level::High, OutputConfig::default()),
        &mut delay,
    );
    let _backlight = Output::new(peripherals.GPIO19, Level::High, OutputConfig::default());

    // 测试图只画一次：每帧只有顶部标签会变。
    let frame = FRAME.init([0; FRAME_BYTES]);
    paint_pattern(frame, 0);
    // 卷动相位跨频率、跨模式、跨轮次一直累加，换档时画面接着走而不是跳回起点。
    let mut phase = 0u16;

    loop {
        for &mhz in SPI_FREQS_MHZ {
            // 理想值 = 时钟带宽，用来判断实测有没有被 CPU 喂数拖慢。
            let ideal = u64::from(mhz) * 1_000_000 / (FRAME_BYTES as u64 * 8);
            info!("ideal spi={}MHz fps={}", mhz, ideal);
            bench(&mut screen, frame, mhz, false, "full", &mut phase);
            bench(&mut screen, frame, mhz, true, "rows", &mut phase);
        }
        info!("sweep done");
    }
}

/// 渐变块高（像素）。
const GRADIENT_H: u16 = 140;
/// 灰阶段高（像素）。
const GRAY_H: u16 = 40;
/// 色块高：吃掉剩下所有行，测试图铺满整屏。
const COLOR_H: u16 = display::HEIGHT - GRADIENT_H - GRAY_H;

/// 组装一个 RGB565 像素。
fn rgb565(red: u16, green: u16, blue: u16) -> u16 {
    ((red & 0xF8) << 8) | ((green & 0xFC) << 3) | (blue >> 3)
}

/// 每帧向前向左上卷的像素数。
const SCROLL_PX: u16 = 2;

/// 测试图：上 RGB 渐变、中 16 级灰阶、下 R/G/B/W 四块，每帧整体向左上卷。
///
/// 列颜色先算成三张表，循环里只剩查表与写像素，避开除法与取模。
fn paint_pattern(frame: &mut [u8], phase: u16) {
    const W: usize = display::WIDTH as usize;
    const H: usize = GRADIENT_H as usize;
    let phase = usize::from(phase);

    let mut red = [0u16; W];
    let mut gray = [0u16; W];
    let mut bars = [0u16; W];
    let bar = W / 4;
    for x in 0..W {
        let sx = (x + phase) % W;
        let value = (sx * 255 / (W - 1)) as u16;
        red[x] = (value & 0xF8) << 8;

        let level = (sx * 15 / (W - 1)) as u16;
        let gray_value = level * 255 / 15;
        gray[x] = rgb565(gray_value, gray_value, gray_value);

        bars[x] = match (sx / bar) % 4 {
            0 => rgb565(255, 0, 0),
            1 => rgb565(0, 255, 0),
            2 => rgb565(0, 0, 255),
            _ => rgb565(255, 255, 255),
        };
    }

    for y in 0..H {
        let sy = (y + phase) % H;
        let green = (((sy * 255 / (H - 1)) as u16) & 0xFC) << 3;
        for x in 0..W {
            text::pixel(frame, x as u16, y as u16, red[x] | green);
        }
    }

    for y in GRADIENT_H..GRADIENT_H + GRAY_H {
        for x in 0..W {
            text::pixel(frame, x as u16, y, gray[x]);
        }
    }

    for y in GRADIENT_H + GRAY_H..GRADIENT_H + GRAY_H + COLOR_H {
        for x in 0..W {
            text::pixel(frame, x as u16, y, bars[x]);
        }
    }
}

/// 在屏顶部居中写当前 SPI 时钟与实际 fps，两种递交方式都靠它区分。
fn overlay(frame: &mut [u8], mhz: u32, fps: u64) {
    const SCALE: u16 = 3;
    /// 标签离屏顶的距离。
    const TOP: u16 = 6;
    /// 每行字高（5 行点阵）加上行距。
    const LINE: u16 = 6 * SCALE;

    let mut hz = [0u8; 10];
    let mut hz_len = text::digits(&mut hz, mhz);
    hz[hz_len] = b'H';
    hz[hz_len + 1] = b'Z';
    hz_len += 2;

    let mut fp = [0u8; 10];
    let mut fp_len = text::digits(&mut fp, fps as u32);
    fp[fp_len] = b'F';
    fp[fp_len + 1] = b'P';
    fp[fp_len + 2] = b'S';
    fp_len += 3;

    let widest = text::width(&hz[..hz_len], SCALE).max(text::width(&fp[..fp_len], SCALE));
    // 底色块比最长那行左右各宽 4 px，整块水平居中。
    let box_w = widest + 8;
    let box_x = (display::WIDTH - box_w) / 2;
    text::fill(
        frame,
        box_x,
        TOP - 4,
        box_w,
        LINE + 5 * SCALE + 8,
        text::BACK,
    );
    let right = box_x + box_w - 4;
    text::right(frame, right, TOP, &hz[..hz_len], SCALE, text::WHITE);
    text::right(frame, right, TOP + LINE, &fp[..fp_len], SCALE, text::WHITE);
}

/// 在固定时钟下跑一档递交方式，打一行实测 fps 与吞吐。
fn bench(
    screen: &mut display::Display<'_>,
    frame: &mut [u8; FRAME_BYTES],
    mhz: u32,
    rows: bool,
    mode: &'static str,
    phase: &mut u16,
) {
    screen.set_frequency(mhz);
    let mut frames = 0u64;
    let mut busy_us = 0u64;
    let window = esp_hal::time::Instant::now();
    while window.elapsed().as_millis() < RUN_MS {
        paint_pattern(frame, *phase);
        *phase = phase.wrapping_add(SCROLL_PX);
        overlay(frame, mhz, frames * 1_000_000 / busy_us.max(1));

        let started = esp_hal::time::Instant::now();
        if rows {
            screen.blit_rows(frame);
        } else {
            screen.blit_full(frame);
        }
        busy_us += started.elapsed().as_micros();
        frames += 1;
    }

    let busy_us = busy_us.max(1);
    info!(
        "spi={}MHz mode={} frames={} fps={} kBps={}",
        mhz,
        mode,
        frames,
        frames * 1_000_000 / busy_us,
        frames * FRAME_BYTES as u64 * 1_000_000 / busy_us / 1024
    );
}
