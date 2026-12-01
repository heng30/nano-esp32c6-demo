//! SSD1306 128×64 OLED 上的 MP3 播放器：kk-ui 三个入口（音乐 / 卡信息 / 恢复系统），
//! 选中卡上的 `.mp3` 就开播，音频从 I2S 送到 MAX98357A。
//!
//! 上位机（`../mp3-desktop/`）通过 USB-Serial-JTAG 上传 / 下载文件。
//! 屏与 SD 卡共用 SPI2（C6 的 SPI0/1 被 flash 独占），各自 CS、各自切时钟。

#![no_std]
#![no_main]

mod app;
mod bus;
mod card;
mod display;
mod fat32;
mod link;
mod player;
mod settings;
mod shared;

use defmt::info;
use embassy_executor::Spawner;
use embassy_futures::join::join3;
use embassy_time::{Duration, Timer};
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    dma_tx_buffer,
    gpio::{Input, InputConfig, Level, Output, OutputConfig, Pull},
    i2s::master::I2s,
    rng::Rng,
    spi::master::{Config as SpiConfig, Spi},
    time::{Instant, Rate},
    usb::usb_serial_jtag::UsbSerialJtag,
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
const TICK_MS: u64 = 5;
/// 格式化时的弹窗文案。
const LOADING_TEXT: &str = "Formatting card";
/// 结果提示停留时间。
const TOAST_MS: u32 = 2000;
/// 状态日志的间隔。
const LOG_INTERVAL_MS: u32 = 10_000;
/// 开机在卡上做一次读写自检（排查上传路径用，平时关着）。
const SD_SELF_TEST: bool = false;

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

    let display = display::Display::new(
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
    let buttons = Buttons::new(
        Input::new(peripherals.GPIO10, input),
        Input::new(peripherals.GPIO11, input),
        Input::new(peripherals.GPIO18, input),
    );

    bus::warmup();
    let card = CARD.init(card::Card::new(BusDevice::new(
        Output::new(peripherals.GPIO23, Level::High, OutputConfig::default()),
        &card::SD_FREQ,
    )));
    match card::mount(card) {
        Ok((capacity, formatted)) => {
            info!("card ready: {} MB formatted={}", capacity >> 20, formatted);
        }
        Err(reason) => info!("card mount failed: {}", reason),
    }

    // 设置存在卡上：挂载之后、播放任务起来之前读一次
    player::REPEAT.set(settings::load_repeat());

    if SD_SELF_TEST {
        match card::self_test() {
            Ok(()) => info!("sd self-test ok"),
            Err(reason) => info!("sd self-test failed: {}", reason),
        }
    }

    // MAX98357A：BCLK=GPIO4、LRC=GPIO5、DIN=GPIO6
    let i2s = I2s::new(peripherals.I2S0, peripherals.DMA_CH0, player::i2s_config())
        .expect("i2s init failed")
        .into_async();
    let tx = i2s
        .i2s_tx
        .with_bclk(peripherals.GPIO4)
        .with_ws(peripherals.GPIO5)
        .with_dout(peripherals.GPIO6)
        .build();
    let playing = dma_tx_buffer!(player::CHUNK).expect("dma tx buffer allocation failed");
    let spare = dma_tx_buffer!(player::CHUNK).expect("dma tx buffer allocation failed");

    let mut usb = UsbSerialJtag::new(peripherals.USB_DEVICE).into_async();

    // 三条互不阻塞的线：UI、播放、CDC 文件传输。三者都在同一个执行器线程上，
    // 卡操作都是同步阻塞调用且不跨 await，所以共用 card 的全局槽位是安全的。
    // 随机播放的种子：只在启动时取一次，之后由播放任务自己推进
    let seed = Rng::new().random();

    join3(
        ui_loop(display, buttons),
        player::run(tx, playing, spare, seed),
        link::serve(&mut usb),
    )
    .await;

    unreachable!()
}

/// UI 主循环：按键采样、页面仲裁、整帧递交。
async fn ui_loop(mut display: display::Display, mut buttons: Buttons) -> ! {
    let buffer = FRAME_BUFFER.init([0u8; Frame::buffer_len(CANVAS_WIDTH, CANVAS_HEIGHT)]);
    let mut ui = KkUi::new(&app::APP, buffer, CANVAS_WIDTH, CANVAS_HEIGHT);
    let status = ui.init();
    info!(
        "kk_ui init: {} canvas={}x{}",
        status.as_str(),
        CANVAS_WIDTH,
        CANVAS_HEIGHT
    );
    app::reset(&mut ui);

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
        app::tick(&mut ui, now);

        if ui.take_frame_ready() {
            let started = Instant::now();
            display.flush(ui.frame().buffer());
            flush_us += started.elapsed().as_micros();
            flushes += 1;
            frames += 1;
        }

        // 格式化是同步阻塞的：等确认框关干净，再把 loading 画出来递交一帧，然后才动卡
        if app::restore_pending()
            && !ui.dialog_open()
            && matches!(ui.show_loading(LOADING_TEXT), kk_ui::Status::Ok)
        {
            let _ = ui.update(now, UiInput::default());
            let _ = ui.update(now, UiInput::default());
            display.flush(ui.frame().buffer());
            let message = app::run_restore();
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
            frames = 0;
        }

        Timer::after(Duration::from_millis(TICK_MS)).await;
    }
}
