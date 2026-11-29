//! 移植自 KK_UI 标准 Demo 的应用层：页面表、业务状态与自绘页。
//!
//! 只依赖 `kk-ui-rs` 与 `core`，来自 `kk-ui-rs` 0.5 的 `examples/sim/app/`，
//! 与上游保持同构：页面表在 `tables.rs`，事件处理在 `handlers.rs`，模拟存储与落盘
//! 描述表在 `nvs.rs`，自绘页一个文件一个（`wave` / `math` / `icons` / `gadgets`
//! / `anims` / `runtime`）。
//!
//! 与上游的差别只有画布：这块屏是 128×64（16 px 字形一屏 4 行），四个自绘页按
//! 64 px 高重排过，页标题在放不下的地方省掉了；模拟例子专用的 `autoplay` 不需要，
//! 板上是三个实体按键。

mod anims;
mod gadgets;
mod handlers;
mod icons;
mod math;
mod nvs;
mod runtime;
mod tables;
mod wave;

pub use handlers::{process_events, reset, update};
pub use tables::APP;
