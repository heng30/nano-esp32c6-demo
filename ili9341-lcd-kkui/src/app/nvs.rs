//! 模拟 flash：每键一条定长记录，外加设置项的落盘描述表。
//!
//! 真机上把 [`read`] / [`write`] 换成 NVS 或 flash 读写即可，库只通过
//! `SettingDesc` 的函数指针拿字节。记录长度也存着，短记录（如 1 字节的开关）
//! 读回来不会被补零的尾巴骗到。

use kk_ui::{SettingDesc, Shared, WriteOutcome};

use super::tables::*;

/// 每条记录的字节上限。
const RECORD: usize = 4;
/// 最多几条记录。
const RECORDS: usize = 4;

/// 模拟存储的镜像。
#[derive(Clone, Copy)]
struct Image {
    /// 哪些键已经写过。
    present: u8,
    /// 每个键的有效字节数。
    lengths: [u8; RECORDS],
    /// 每个键的定长记录。
    slots: [[u8; RECORD]; RECORDS],
}

impl Image {
    /// 空镜像：一个键都没写过。
    const fn new() -> Self {
        Self {
            present: 0,
            lengths: [0; RECORDS],
            slots: [[0; RECORD]; RECORDS],
        }
    }
}

/// 模拟存储，进程级静态。
static IMAGE: Shared<Image> = Shared::new(Image::new());

/// 读一条记录；键没写过、或键越界时返回 `None`。
pub(super) fn read(key: u8, buffer: &mut [u8]) -> Option<usize> {
    let image = IMAGE.get();
    let index = key as usize;
    if index >= RECORDS || image.present & (1 << index) == 0 {
        return None;
    }
    let length = (image.lengths[index] as usize).min(buffer.len());
    buffer[..length].copy_from_slice(&image.slots[index][..length]);
    Some(length)
}

/// 写一条记录；内容和存储里一样时报告 [`WriteOutcome::Unchanged`]，不碰数据。
pub(super) fn write(key: u8, bytes: &[u8]) -> WriteOutcome {
    let index = key as usize;
    if index >= RECORDS || bytes.len() > RECORD {
        return WriteOutcome::Failed;
    }
    let mut image = IMAGE.get();
    let stored = image.lengths[index] as usize;
    if image.present & (1 << index) != 0
        && stored == bytes.len()
        && image.slots[index][..stored] == *bytes
    {
        return WriteOutcome::Unchanged;
    }
    image.slots[index] = [0; RECORD];
    image.slots[index][..bytes.len()].copy_from_slice(bytes);
    image.lengths[index] = bytes.len() as u8;
    image.present |= 1 << index;
    IMAGE.set(image);
    WriteOutcome::Written
}

/// 清空模拟存储，等价于「恢复出厂」。
pub(super) fn wipe() {
    IMAGE.set(Image::new());
}

/// 序列化开关。
fn save_switch(buffer: &mut [u8]) -> usize {
    buffer[0] = DEMO_SWITCH.get() as u8;
    1
}

/// 反序列化开关：只认 0 与 1。
fn load_switch(bytes: &[u8]) -> bool {
    match bytes {
        [0] => {
            DEMO_SWITCH.set(false);
            true
        }
        [1] => {
            DEMO_SWITCH.set(true);
            true
        }
        _ => false,
    }
}

/// 序列化分段档位。
fn save_level(buffer: &mut [u8]) -> usize {
    buffer[0] = LEVEL.get();
    1
}

/// 反序列化分段档位：越界就当坏数据。
fn load_level(bytes: &[u8]) -> bool {
    match bytes {
        [value] if (*value as usize) < CHIP_LEVEL.levels.len() => {
            LEVEL.set(*value);
            true
        }
        _ => false,
    }
}

/// 默认的开关字节：关。
static SWITCH_DEFAULT: [u8; 1] = [0];
/// 默认的档位字节：中。
static LEVEL_DEFAULT: [u8; 1] = [1];

/// 落盘描述表：开关与分段档位。
pub(super) static SETTINGS: [SettingDesc; 2] = [
    SettingDesc {
        key: 1,
        save: save_switch,
        load: load_switch,
        default: &SWITCH_DEFAULT,
    },
    SettingDesc {
        key: 2,
        save: save_level,
        load: load_level,
        default: &LEVEL_DEFAULT,
    },
];

/// 设置项的键，用来在演示页上查状态。
pub(super) const KEY_SWITCH: u8 = 1;
/// 设置项的键：分段档位。
pub(super) const KEY_LEVEL: u8 = 2;
