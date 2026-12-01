//! 设置持久化：卡根目录下的 `SETTINGS.CFG`，一行 `repeat=<0..2>`。
//!
//! 文件很小（十几字节），读写在挂载之后、UI 起来之前做一次；改设置时整份重写。

use defmt::{info, warn};

use crate::card;

/// 设置文件名（8.3 短名）。
const FILE: &str = "SETTINGS.CFG";
/// 文件内容的缓冲长度。
const LINE_MAX: usize = 32;
/// 播放模式的默认值（1 = 循环）。
pub const DEFAULT_REPEAT: u16 = 1;
/// 播放模式的取值上限（0 单曲、1 循环、2 随机）。
const REPEAT_MAX: u16 = 2;

/// 启动时读播放模式；文件缺、读不出或格式不对都用默认值。
pub fn load_repeat() -> u16 {
    let Some(name) = card::valid_name(FILE) else {
        return DEFAULT_REPEAT;
    };
    let Ok(file) = card::open(name) else {
        return DEFAULT_REPEAT;
    };
    let mut buf = [0u8; LINE_MAX];
    let len = card::read(&file, &mut buf).unwrap_or(0);
    let _ = card::close(file);
    let mode = parse(&buf[..len]).unwrap_or(DEFAULT_REPEAT);
    info!("settings: repeat={}", mode);
    mode
}

/// 保存播放模式，返回是否落盘成功。
pub fn save_repeat(mode: u16) -> bool {
    let Some(name) = card::valid_name(FILE) else {
        return false;
    };
    let Ok(file) = card::create(name) else {
        warn!("settings: create failed");
        return false;
    };
    let mut buf = [0u8; LINE_MAX];
    let text = card::fmt_str(&mut buf, format_args!("repeat={}\n", mode));
    let written = card::write(&file, text.as_bytes()).is_ok();
    let closed = card::close(file).is_ok();
    if !written || !closed {
        warn!("settings: write failed");
        return false;
    }
    info!("settings: repeat={} saved", mode);
    true
}

/// 从文件内容里取 `repeat=` 的值。
fn parse(text: &[u8]) -> Option<u16> {
    let text = core::str::from_utf8(text).ok()?;
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("repeat="))?;
    value
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|mode| *mode <= REPEAT_MAX)
}
