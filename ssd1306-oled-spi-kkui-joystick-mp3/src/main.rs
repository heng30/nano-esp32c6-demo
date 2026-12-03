//! SSD1306 128×64 OLED 上的 MP3 播放器：kk-ui 三个入口（音乐 / 卡信息 / 恢复系统），
//! 选中卡上的 `.mp3` 就开播，音频从 I2S 送到 MAX98357A。
//!
//! 上位机（`../mp3-desktop/`）通过 USB-Serial-JTAG 上传 / 下载文件。
//! 屏与 SD 卡共用 SPI2（C6 的 SPI0/1 被 flash 独占），各自 CS、各自切时钟。
//! 操作用 B103267 双轴摇杆：两轴出方向键，按下摇杆当确定键。

#![no_std]
#![no_main]

mod app;
mod bus;
mod card;
mod display;
mod fat32;
mod joystick;
mod link;
mod player;
mod settings;
mod shared;

use defmt::info;
use embassy_executor::Spawner;
use embassy_futures::join::join3;
use embassy_time::{Duration, Timer};
use esp_hal::{
    analog::adc::{Adc, AdcConfig, Attenuation},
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
use kk_ui::{Frame, Input as UiInput, KkUi};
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

#[esp_rtos::main]
async fn main(_spawner: Spawner) -> ! {
    rtt_target::rtt_init_defmt!();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let timg0 = esp_hal::timer::timg::TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0, peripherals.FROM_CPU_INTR0);

    let mut delay = Delay::new();

    // 接线见 README：SCLK=GPIO20、MOSI=GPIO21、MISO=GPIO22（屏与卡共用），
    // 屏 CS=GPIO10 / DC=GPIO11 / RES=GPIO2，卡 CS=GPIO23。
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
            Output::new(peripherals.GPIO10, Level::High, OutputConfig::default()),
            &card::SCREEN_FREQ,
        ),
        Output::new(peripherals.GPIO11, Level::Low, OutputConfig::default()),
        Output::new(peripherals.GPIO2, Level::High, OutputConfig::default()),
        &mut delay,
    );

    // 摇杆：VRX=GPIO0、VRY=GPIO1（C6 只有 GPIO0–6 是 ADC1），SW=GPIO18 内部上拉。
    let mut adc_config = AdcConfig::new();
    let vrx = adc_config.enable_pin(peripherals.GPIO0, Attenuation::_11dB);
    let vry = adc_config.enable_pin(peripherals.GPIO1, Attenuation::_11dB);
    let joystick = joystick::Joystick::new(
        Adc::new(peripherals.ADC1, adc_config),
        vrx,
        vry,
        Input::new(
            peripherals.GPIO18,
            InputConfig::default().with_pull(Pull::Up),
        ),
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
        ui_loop(display, joystick),
        player::run(tx, playing, spare, seed),
        link::serve(&mut usb),
    )
    .await;

    unreachable!()
}

/// UI 主循环：摇杆采样、页面仲裁、整帧递交。
async fn ui_loop(mut display: display::Display, mut joystick: joystick::Joystick) -> ! {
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
                keys: joystick.keys(),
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
