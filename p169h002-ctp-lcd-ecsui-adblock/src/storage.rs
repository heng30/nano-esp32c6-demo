//! Flash 分区、LittleFS 挂载与文件辅助。
//!
//! C6 只有一块 flash，配置/blocklist 都在 `littlefs` 分区里；这里把 esp-storage 的
//! 扇区读写包成 `littlefs_rust::Storage`，并在启动时单次挂载（挂不上就格式化一次）。

use core::{
    cell::UnsafeCell,
    mem::MaybeUninit,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

use alloc::{boxed::Box, string::String, vec::Vec};
use defmt::{info, warn};
use esp_storage::FlashStorage;
use littlefs_rust::{
    Config, Error as LfsError, Filesystem, OpenFlags, SeekFrom, Storage as LfsStorage,
};

/// 分区表占用的 flash 字节数（C6 固定 0xC00）。
const PARTITION_TABLE_LEN: usize = 0xC00;
/// LittleFS 块大小（与 flash 扇区一致）。
const BLOCK_SIZE: u32 = 4096;
/// 分区表里缺失时回退到 16MB flash 末段（避开 espflash 默认 app）。
const FALLBACK_OFFSET: u32 = 0x420000;
/// 回退分区大小。
const FALLBACK_SIZE: u32 = 0x400000;

/// 单线程执行器上的全局可变单元：所有访问都同步完成、不跨 await。
pub struct SyncCell<T> {
    cell: UnsafeCell<MaybeUninit<T>>,
    initialized: AtomicBool,
}

unsafe impl<T> Sync for SyncCell<T> {}

impl<T> SyncCell<T> {
    /// 空单元。
    pub const fn new() -> Self {
        Self {
            cell: UnsafeCell::new(MaybeUninit::uninit()),
            initialized: AtomicBool::new(false),
        }
    }

    /// 放入值。
    pub fn set(&self, value: T) {
        unsafe { self.cell.get().write(MaybeUninit::new(value)) };
        self.initialized.store(true, Ordering::Release);
    }

    /// 把整块存储清零并标记为已初始化（仅适用于全零即合法初值的类型）。
    pub fn init_zeroed(&self) {
        unsafe {
            core::ptr::write_bytes(self.cell.get().cast::<u8>(), 0, core::mem::size_of::<T>());
        }
        self.initialized.store(true, Ordering::Release);
    }

    /// 借出可变引用；未设置时返回 `None`。
    pub fn with_mut<R>(&self, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        if !self.initialized.load(Ordering::Acquire) {
            return None;
        }
        Some(f(unsafe { &mut *self.cell.get().cast::<T>() }))
    }

    /// 借出不可变引用；未设置时返回 `None`。
    pub fn with_ref<R>(&self, f: impl FnOnce(&T) -> R) -> Option<R> {
        if !self.initialized.load(Ordering::Acquire) {
            return None;
        }
        Some(f(unsafe { &*self.cell.get().cast::<T>() }))
    }

    /// 清空。
    pub fn clear(&self) {
        self.initialized.store(false, Ordering::Release);
    }
}

static FLASH: SyncCell<FlashStorage<'static>> = SyncCell::new();
static FS_ADDR: AtomicUsize = AtomicUsize::new(0);

/// 分区内相对偏移的 LittleFS 块设备。
pub struct PartitionStorage {
    offset: u32,
}

impl LfsStorage for PartitionStorage {
    fn read(&mut self, block: u32, offset: u32, buf: &mut [u8]) -> Result<(), LfsError> {
        flash_read(self.offset + block * BLOCK_SIZE + offset, buf).map_err(|_| LfsError::Io)
    }

    fn write(&mut self, block: u32, offset: u32, data: &[u8]) -> Result<(), LfsError> {
        flash_write(self.offset + block * BLOCK_SIZE + offset, data).map_err(|_| LfsError::Io)
    }

    fn erase(&mut self, block: u32) -> Result<(), LfsError> {
        let from = self.offset + block * BLOCK_SIZE;
        flash_erase(from, from + BLOCK_SIZE).map_err(|_| LfsError::Io)
    }
}

/// LittleFS 真类型。
pub type Fs = Filesystem<PartitionStorage>;
/// 打开的文件（绑定到泄漏到 `'static` 的 Fs）。
pub type FsFile = littlefs_rust::File<'static, PartitionStorage>;

/// 初始化 flash 与 LittleFS，找到 `littlefs`（找不到时用 `spiffs` 或回退区间）。
pub fn init(flash: FlashStorage<'static>) {
    let capacity = flash.capacity() as u32;
    FLASH.set(flash);

    let mut table_buf = [0u8; PARTITION_TABLE_LEN];
    let mut partition = None;
    match with_flash(|flash| {
        esp_bootloader_esp_idf::partitions::read_partition_table(flash, &mut table_buf)
    }) {
        Some(Ok(table)) => {
            for entry in table.iter() {
                let label = entry.label_as_str();
                if label == "littlefs" || label == "spiffs" {
                    partition = Some((entry.offset(), entry.len()));
                    break;
                }
            }
        }
        _ => warn!("fs: partition table read failed"),
    }
    let (offset, size) = match partition {
        Some(pair) => pair,
        None if capacity >= FALLBACK_OFFSET + FALLBACK_SIZE => {
            warn!(
                "fs: no littlefs partition, using fallback {:#x}",
                FALLBACK_OFFSET
            );
            (FALLBACK_OFFSET, FALLBACK_SIZE)
        }
        None => {
            warn!("fs: no usable flash partition");
            return;
        }
    };
    let block_count = size / BLOCK_SIZE;
    if block_count < 4 {
        warn!("fs: partition too small: {} bytes", size);
        return;
    }

    let storage = PartitionStorage { offset };
    let fs = match Fs::mount(storage, fs_config(block_count)) {
        Ok(fs) => fs,
        Err((_error, mut storage)) => {
            warn!("fs: mount failed, formatting");
            if let Err(_error) = Fs::format(&mut storage, &fs_config(block_count)) {
                warn!("fs: format failed");
                return;
            }
            match Fs::mount(storage, fs_config(block_count)) {
                Ok(fs) => fs,
                Err((_error, _)) => {
                    warn!("fs: mount after format failed");
                    return;
                }
            }
        }
    };
    let leaked: &'static Fs = Box::leak(Box::new(fs));
    FS_ADDR.store(leaked as *const Fs as usize, Ordering::Release);
    info!(
        "fs: littlefs {} KB at {:#x} ({} blocks)",
        size / 1024,
        offset,
        block_count
    );
}

fn fs_config(block_count: u32) -> Config {
    let mut cfg = Config::new(BLOCK_SIZE, block_count);
    // 512 B 缓存/预读足够（块仍是 4 KB），堆里省下约 14 KB 给 TLS 拉取 blocklist。
    cfg.cache_size = 512;
    cfg.lookahead_size = 512;
    cfg.block_cycles = 500;
    cfg
}

/// 借出全局文件系统；未初始化返回 `None`。
pub fn with_fs<R>(f: impl FnOnce(&'static Fs) -> R) -> Option<R> {
    let addr = FS_ADDR.load(Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    Some(f(unsafe { &*(addr as *const Fs) }))
}

/// 读整个文件，不存在或失败返回 `None`。
pub fn read_file(path: &str) -> Option<Vec<u8>> {
    with_fs(|fs| fs.read_to_vec(path).ok()).flatten()
}

/// 写整个文件（覆盖）。
pub fn write_file(path: &str, data: &[u8]) -> bool {
    with_fs(|fs| fs.write_file(path, data).is_ok()) == Some(true)
}

/// 删除文件；不存在也算成功。
pub fn remove_file(path: &str) -> bool {
    with_fs(|fs| match fs.remove(path) {
        Ok(()) => true,
        Err(LfsError::NoEntry) => true,
        Err(_) => false,
    }) == Some(true)
}

/// 改名（覆盖目标前由调用方先删除）。
pub fn rename(from: &str, to: &str) -> bool {
    with_fs(|fs| fs.rename(from, to).is_ok()) == Some(true)
}

/// 删除并重新创建空文件，返回可写的打开文件。
pub fn open_write(path: &str) -> Option<FsFile> {
    let _ = remove_file(path);
    with_fs(|fs| {
        fs.open(
            path,
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNC,
        )
    })
    .and_then(|result| result.ok())
}

/// 只读打开文件。
pub fn open_read(path: &str) -> Option<FsFile> {
    with_fs(|fs| fs.open(path, OpenFlags::READ)).and_then(|result| result.ok())
}

/// 从文件读指定偏移的若干字节，返回实际读到的长度。
pub fn read_at(file: &FsFile, offset: u32, buf: &mut [u8]) -> Option<usize> {
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return None;
    }
    let mut got = 0;
    while got < buf.len() {
        match file.read(&mut buf[got..]) {
            Ok(0) => break,
            Ok(n) => got += n as usize,
            Err(_) => return None,
        }
    }
    Some(got)
}

/// 追加写一块数据。
pub fn write_some(file: &FsFile, data: &[u8]) -> bool {
    let mut pos = 0;
    while pos < data.len() {
        match file.write(&data[pos..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => pos += n as usize,
        }
    }
    true
}

pub fn with_flash<R>(f: impl FnOnce(&mut FlashStorage<'static>) -> R) -> Option<R> {
    FLASH.with_mut(f)
}

/// 从 flash 绝对地址读任意长度字节。
pub fn flash_read(addr: u32, buf: &mut [u8]) -> Result<(), ()> {
    let mut tmp = [0u32; 16];
    let mut pos = 0usize;
    while pos < buf.len() {
        let cur = addr + pos as u32;
        let word_base = cur & !3;
        let skip = (cur - word_base) as usize;
        let take = (buf.len() - pos).min(64 - skip);
        let words = (skip + take + 3) / 4;
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(tmp.as_mut_ptr().cast::<u8>(), words * 4) };
        with_flash(|flash| flash.read_nor(word_base, bytes))
            .ok_or(())?
            .map_err(|_| ())?;
        buf[pos..pos + take].copy_from_slice(&bytes[skip..skip + take]);
        pos += take;
    }
    Ok(())
}

/// 从 flash 绝对地址写任意长度字节（调用方保证已擦除）。
pub fn flash_write(addr: u32, data: &[u8]) -> Result<(), ()> {
    let mut tmp = [0u32; 16];
    let mut pos = 0usize;
    while pos < data.len() {
        let cur = addr + pos as u32;
        let word_base = cur & !3;
        let skip = (cur - word_base) as usize;
        let take = (data.len() - pos).min(64 - skip);
        let words = (skip + take + 3) / 4;
        let bytes =
            unsafe { core::slice::from_raw_parts_mut(tmp.as_mut_ptr().cast::<u8>(), words * 4) };
        // 非整字首尾要保留原字节，避免把邻近数据写成 FF。
        if skip != 0 || take < words * 4 {
            let _ = with_flash(|flash| flash.read_nor(word_base, bytes));
        } else {
            bytes.fill(0xFF);
        }
        bytes[skip..skip + take].copy_from_slice(&data[pos..pos + take]);
        with_flash(|flash| flash.write_nor(word_base, &bytes[..words * 4]))
            .ok_or(())?
            .map_err(|_| ())?;
        pos += take;
    }
    Ok(())
}

/// 擦除 `[from, to)`（必须是 4KB 对齐）。
pub fn flash_erase(from: u32, to: u32) -> Result<(), ()> {
    with_flash(|flash| flash.erase(from, to))
        .ok_or(())?
        .map_err(|_| ())
}

/// 区分配置用的文本行读取：去掉末尾 CR/LF 与空白。
pub fn read_text_lines(path: &str) -> Vec<String> {
    let Some(data) = read_file(path) else {
        return Vec::new();
    };
    let text = core::str::from_utf8(&data).unwrap_or("");
    text.lines()
        .map(|line| String::from(line.trim()))
        .filter(|line| !line.is_empty())
        .collect()
}

/// 把多行文本写回文件（每行末尾 `\n`）。
pub fn write_text_lines(path: &str, lines: &[String]) -> bool {
    let mut data = Vec::new();
    for line in lines {
        data.extend_from_slice(line.as_bytes());
        data.push(b'\n');
    }
    write_file(path, &data)
}
