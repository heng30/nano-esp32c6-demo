//! 移植自 KK_UI 标准 Demo 的应用层：页面表、业务状态与自绘页。
//!
//! 只依赖 `kk-ui-rs` 与 `core`，来自 `kk-ui-rs` 0.5 的 `examples/sim/app/`，
//! 与上游逐字相同：页面表在 `tables.rs`，事件处理在 `handlers.rs`，模拟存储与落盘
//! 描述表在 `nvs.rs`，自绘页一个文件一个（`wave` / `math` / `icons` / `gadgets`
//! / `anims` / `runtime`），自动演示在 `autoplay.rs`。
//!
//! 画布是 160×120，正好等于上游 `examples/sim` 的尺寸，所以这里不需要任何排版改动；
//! 只有 `tables.rs` 的 `SCREEN_INFO` 按本示例的 2 倍放大写成 `160x120@2x`。

mod anims;
mod autoplay;
mod gadgets;
mod handlers;
mod icons;
mod math;
mod nvs;
mod runtime;
mod tables;
mod wave;

pub use autoplay::Autoplay;
pub use handlers::{process_events, reset, update};
pub use tables::APP;
