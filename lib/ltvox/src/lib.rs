//! ltvox-esp32c3 的纯 Rust 重写：中英文本前端 + 定点声学模型 + 声码器。
#![no_std]

#[cfg(test)]
extern crate std;

pub mod fixed;
mod tables;
mod text_tables;
pub mod lex;
pub mod model;
pub mod synth;
pub mod text;

pub use synth::Engine;

/// 上游 Apache-2.0 模型资源（原样内嵌）。
pub mod assets {
    pub static ACOUSTIC: &[u8] = include_bytes!("../assets/models/acoustic.shared");
    pub static VOCODER: &[u8] = include_bytes!("../assets/models/vocoder16.bin");
    pub static LEXICON: &[u8] = include_bytes!("../assets/models/speech16.lex");
    pub static SPEAKER01: &[u8] = include_bytes!("../assets/models/01.spk");
    pub static SPEAKER02: &[u8] = include_bytes!("../assets/models/02.spk");
    pub static SPEAKER03: &[u8] = include_bytes!("../assets/models/03.spk");
    pub static SPEAKER_SIGS: [&[u8; 8]; 3] = [b"LV16S601", b"LV16S602", b"LV16S603"];
}
