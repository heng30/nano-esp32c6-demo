//! SSD1306 128×64 OLED 上的 microSD 文件管理器。
//!
//! 首页三个入口：文件夹、卡信息、恢复系统。文件夹里可以进入子目录、新建文件、
//! 打开文本（长文本带滚动条）、打开 BMP 图片、查看文件信息、删除条目。
//! 屏与 SD 卡共用 SPI2（C6 的 SPI0/1 被 flash 独占），各自 CS、各自切时钟。

#![no_std]
#![no_main]

mod app;
mod bus;
mod card;
mod display;
mod fat32;
mod shared;

use defmt::info;
use embassy_executor::Spawner;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
};
use kk_ui::{Frame, Input as UiInput, KEY_DOWN, KEY_OK, KEY_UP, KkUi};
use panic_rtt_target as _;
use static_cell::StaticCell;

use bus::BusDevice;

esp_bootloader_esp_idf::esp_app_desc!();

/// 逻辑画布宽度（像素），与屏宽一致。
const CANVAS_WIDTH: i16 = display::WIDTH as i16;
/// 逻辑画布高度（像素），与屏高一致。
const CANVAS_HEIGHT: i16 = display::HEIGHT as i16;
/// 总线初始时钟：SSD1306 上限 10 MHz。
const SPI_FREQ_MHZ: u32 = 8;
/// 按键消抖时间。
const DEBOUNCE_MS: u32 = 15;
/// 主循环节拍。
const TICK_MS: u32 = 5;
/// 状态日志的间隔。
const LOG_INTERVAL_MS: u32 = 10_000;
/// 格式化时的弹窗文案。
const LOADING_TEXT: &str = "Formatting card";
/// 结果提示停留时间。
const TOAST_MS: u32 = 2000;

/// 帧缓冲：`width * ceil(height / 8)` 字节，由 UI 独占。
static FRAME_BUFFER: StaticCell<[u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]> =
    StaticCell::new();
/// 卡本体。
static CARD: StaticCell<card::Card> = StaticCell::new();

/// 三个按键：内部上拉、按下为低，原始电平连续稳定 [`DEBOUNCE_MS`] 才生效。
struct Buttons {
    /// 上、下、确认三根引脚，下标即位序。
    pins: [Input<'static>; 3],
    /// 上一次采样到的原始位掩码。
    raw: u8,
    /// 原始位掩码变化的时刻（毫秒）。
    raw_at: u32,
    /// 消抖后的位掩码。
    stable: u8,
}

impl Buttons {
    /// 建按键组。
    fn new(up: Input<'static>, down: Input<'static>, ok: Input<'static>) -> Self {
        Self {
            pins: [up, down, ok],
            raw: 0,
            raw_at: 0,
            stable: 0,
        }
    }

    /// 采样一次，返回这一拍上报给 UI 的按键位掩码。
    fn keys(&mut self, now: u32) -> u8 {
        let mut raw = 0u8;
        for (index, pin) in self.pins.iter().enumerate() {
            if pin.is_low() {
                raw |= 1 << index;
            }
        }
        if raw != self.raw {
            self.raw = raw;
            self.raw_at = now;
        }
        if self.raw != self.stable && now.wrapping_sub(self.raw_at) >= DEBOUNCE_MS {
            self.stable = self.raw;
        }

        let mut keys = 0u8;
        if self.stable & 0b001 != 0 {
            keys |= KEY_UP;
        }
        if self.stable & 0b010 != 0 {
            keys |= KEY_DOWN;
        }
        if self.stable & 0b100 != 0 {
            keys |= KEY_OK;
        }
        keys
    }
}

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let mut delay = Delay::new();

    // 接线见 README：SCLK=GPIO20、MOSI=GPIO21、MISO=GPIO22（屏与卡共用），
    // 屏 CS=GPIO0 / DC=GPIO1 / RES=GPIO2，卡 CS=GPIO23。
    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_mhz(SPI_FREQ_MHZ)),
    )
    .expect("spi config")
    .with_sck(peripherals.GPIO20)
    .with_mosi(peripherals.GPIO21)
    .with_miso(peripherals.GPIO22);
    bus::install(spi);

    let mut display = display::Display::new(
        BusDevice::new(
            Output::new(peripherals.GPIO0, Level::High, OutputConfig::default()),
            &card::SCREEN_FREQ,
        ),
        Output::new(peripherals.GPIO1, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO2, Level::High, OutputConfig::default()),
        &mut delay,
    );

    // 三个按键：UP=GPIO10、DOWN=GPIO11、OK=GPIO18，另一头接 GND。
    let input = InputConfig::default().with_pull(Pull::Up);
    let mut buttons = Buttons::new(
        Input::new(peripherals.GPIO10, input),
        Input::new(peripherals.GPIO11, input),
        Input::new(peripherals.GPIO18, input),
    );

    let buffer = FRAME_BUFFER.init([0u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]);
    let mut ui = KkUi::new(&app::APP, buffer, CANVAS_WIDTH, CANVAS_HEIGHT);
    let status = ui.init();
    info!(
        "kk_ui init: {} canvas={}x{}",
        status.as_str(),
        CANVAS_WIDTH,
        CANVAS_HEIGHT
    );

    bus::warmup();
    let card = CARD.init(card::Card::new(BusDevice::new(
        Output::new(peripherals.GPIO23, Level::High, OutputConfig::default()),
        &card::SD_FREQ,
    )));
    match card::mount(card) {
        Ok((capacity, formatted)) => {
            info!("card ready: {} MB formatted={}", capacity >> 20, formatted);
            app::reset(&mut ui, capacity);
        }
        Err(reason) => {
            info!("card mount failed: {}", reason);
            app::reset(&mut ui, 0);
        }
    }

    let mut last_log = 0u32;
    let mut frames = 0u32;
    let mut flush_us = 0u64;
    let mut flushes = 0u32;

    loop {
        let now = Instant::now().duration_since_epoch().as_millis() as u32;

        ui.update(
            now,
            UiInput {
                keys: buttons.keys(now),
                encoder_delta: 0,
            },
        );
        app::update(&mut ui, now);
        app::process_events(&mut ui);

        if ui.take_frame_ready() {
            let started = Instant::now();
            display.flush(ui.frame().buffer());
            flush_us += started.elapsed().as_micros();
            flushes += 1;
            frames += 1;
        }

        // 格式化是同步阻塞的：等确认框关干净，再把 loading 画出来递交一帧，然后才动卡
        // 删除后要退出动作菜单：弹窗还在关的时候 navigate_back 会 Busy，所以每帧重试
        if app::back_pending()
            && !ui.dialog_open()
            && matches!(ui.navigate_back(now), kk_ui::Status::Ok)
        {
            app::clear_back();
        }

        if app::restore_pending()
            && !ui.dialog_open()
            && matches!(ui.show_loading(LOADING_TEXT), kk_ui::Status::Ok)
        {
            let _ = ui.update(now, UiInput::default());
            let _ = ui.update(now, UiInput::default());
            display.flush(ui.frame().buffer());
            frames += 1;
            // 每写 256 KiB 重画一次 loading，转圈才不会僵住
            let mut redraw = |_: u32, _: u32| {
                let now = Instant::now().duration_since_epoch().as_millis() as u32;
                let _ = ui.update(now, UiInput::default());
                display.flush(ui.frame().buffer());
            };
            let message = app::run_restore(&mut redraw);
            let _ = ui.hide_loading();
            let _ = ui.show_toast(message, TOAST_MS);
            ui.invalidate();
        }
        if now.wrapping_sub(last_log) >= LOG_INTERVAL_MS {
            last_log = now;
            let average = if flushes == 0 {
                0
            } else {
                flush_us / flushes as u64
            };
            let (cursor, count) = app::STATE.with(|state| (state.cursor, state.count));
            info!(
                "t={}ms page={} cursor={} entries={} frames={} flush={}us",
                now,
                app::page_slot(ui.current_page()),
                cursor,
                count,
                frames,
                average
            );
            flush_us = 0;
            flushes = 0;
        }
        delay.delay_millis(TICK_MS);
    }
}
