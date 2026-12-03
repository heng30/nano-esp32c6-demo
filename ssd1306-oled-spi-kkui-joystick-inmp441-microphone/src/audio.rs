//! I2S0 的收发切换。
//!
//! C6 只有一个 I2S，播放（TX，送 MAX98357A）与录音（RX，收 INMP441）共用同一个外设、
//! 同一对 BCLK/LRC 引脚，所以两者永远不同时在跑：谁开工谁从 `steal()` 重建一份实例，
//! 引脚路由（`I2SO_*` / `I2SI_*`）跟着重新指到当前这个方向。
//!
//! SAFETY:`steal()` 破坏了单例约束，靠 [`TX_ALIVE`] 与调用顺序兜底——
//! 播放任务在 `play_once` 里建、返回时丢；录音任务先等到 [`tx_alive`] 为假才建 RX。

use core::sync::atomic::{AtomicBool, Ordering};

use esp_hal::{
    Async,
    i2s::master::{I2s, I2sRx, I2sTx, TdmConfig},
    peripherals,
};

/// 播放端实例在不在世。录音任务靠它判断能不能安全接管 I2S。
static TX_ALIVE: AtomicBool = AtomicBool::new(false);

/// 建一份 TX 实例（BCLK=GPIO4 / LRC=GPIO5 / DIN=GPIO6）。
pub fn open_tx(config: TdmConfig) -> I2sTx<'static, Async> {
    let tx = new_i2s(config)
        .i2s_tx
        .with_bclk(unsafe { peripherals::GPIO4::steal() })
        .with_ws(unsafe { peripherals::GPIO5::steal() })
        .with_dout(unsafe { peripherals::GPIO6::steal() })
        .build();
    TX_ALIVE.store(true, Ordering::Relaxed);
    tx
}

/// 建一份 RX 实例（BCLK=GPIO4 / LRC=GPIO5 与功放共用，SD 从 GPIO7 进来）。
pub fn open_rx(config: TdmConfig) -> I2sRx<'static, Async> {
    new_i2s(config)
        .i2s_rx
        .with_bclk(unsafe { peripherals::GPIO4::steal() })
        .with_ws(unsafe { peripherals::GPIO5::steal() })
        .with_din(unsafe { peripherals::GPIO7::steal() })
        .build()
}

/// 播放端是不是还占着 I2S。
pub fn tx_alive() -> bool {
    TX_ALIVE.load(Ordering::Relaxed)
}

/// 播放端实例已经丢掉，可以接管 I2S 了。
pub fn tx_released() {
    TX_ALIVE.store(false, Ordering::Relaxed);
}

/// 从被 `steal()` 出来的外设建一份异步 I2S。
fn new_i2s(config: TdmConfig) -> I2s<'static, Async> {
    I2s::new(
        unsafe { peripherals::I2S0::steal() },
        unsafe { peripherals::DMA_CH0::steal() },
        config,
    )
    .expect("i2s init failed")
    .into_async()
}
