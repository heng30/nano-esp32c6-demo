//! 40-bit 哈希 blocklist 的 flash 索引、缓存与二分查找。
//!
//! 文件格式与 `esp32-c3-adblock` 一致：按升序排列的 5 字节（40-bit）FNV-1a 哈希。
//! 常驻 RAM 的只有一级索引（20 KB）、范围缓冲与 256 项直接映射缓存。

use core::sync::atomic::{AtomicU32, Ordering};

use alloc::string::String;
use defmt::info;

use crate::{
    state::{self, HASH_BYTES, fnv40},
    storage::{self, FsFile, SyncCell},
};

/// blocklist 文件路径。
pub const BLOCKLIST_PATH: &str = "/blocklist.bin";
/// 上传/远端下载先写的临时文件。
pub const NEW_BLOCKLIST_PATH: &str = "/blocklist.new";
/// 一级索引抽样哈希个数（每个 5 字节）。
/// 默认约 112k 域名分摊到 1024 桶约 110 个/桶，仍在 MAX_RANGE=256 内。
pub const INDEX_ENTRIES: usize = 1024;
/// 每个一级桶最多扫描的哈希数。
pub const MAX_RANGE: usize = 256;
/// 直接映射缓存槽位，必须是 2 的幂。
const CACHE_SIZE: usize = 256;

/// 常驻 RAM 的哈希索引与缓存。
struct BlockIndex {
    /// 一级索引抽样的原始 5 字节哈希。
    index: [[u8; HASH_BYTES]; INDEX_ENTRIES],
    /// 缓存槽的哈希键。
    cache_key: [[u8; HASH_BYTES]; CACHE_SIZE],
    /// 缓存槽的结果：0 未命中，1 命中。
    cache_res: [u8; CACHE_SIZE],
    /// 缓存槽是否有效。
    cache_valid: [u8; CACHE_SIZE],
    /// 二级扫描缓冲。
    range: [[u8; HASH_BYTES]; MAX_RANGE],
}

impl BlockIndex {
    fn clear_cache(&mut self) {
        self.cache_valid.fill(0);
    }
}

static INDEX: SyncCell<BlockIndex> = SyncCell::new();
static BLOCK_FILE: SyncCell<FsFile> = SyncCell::new();
static NUM_HASHES: AtomicU32 = AtomicU32::new(0);

/// 当前 blocklist 的域名数（哈希条目数）。
pub fn num_hashes() -> u32 {
    NUM_HASHES.load(Ordering::Relaxed)
}

fn unpack(bytes: &[u8; HASH_BYTES]) -> u64 {
    let mut v = 0u64;
    for (shift, &byte) in bytes.iter().enumerate() {
        v |= u64::from(byte) << (shift * 8);
    }
    v
}

fn pack(hash: u64) -> [u8; HASH_BYTES] {
    let mut out = [0u8; HASH_BYTES];
    let mut h = hash;
    for byte in &mut out {
        *byte = h as u8;
        h >>= 8;
    }
    out
}

/// 首次初始化索引单元；在任何 blocklist 查找之前调用一次。
pub fn init_index() {
    INDEX.init_zeroed();
}

/// 重新打开 `/blocklist.bin` 并重建索引与缓存（文件被替换后调用）。
pub fn reopen() {
    BLOCK_FILE.clear();
    let Some(file) = storage::open_read(BLOCKLIST_PATH) else {
        NUM_HASHES.store(0, Ordering::Relaxed);
        return;
    };
    let count = file.size() / HASH_BYTES as u32;
    INDEX.with_mut(|idx| {
        idx.clear_cache();
        if count == 0 {
            return;
        }
        for i in 0..INDEX_ENTRIES {
            let pos = (i as u64 * u64::from(count - 1) / (INDEX_ENTRIES as u64 - 1)) as u32;
            let mut slot = [0u8; HASH_BYTES];
            if storage::read_at(&file, pos * HASH_BYTES as u32, &mut slot).is_some() {
                idx.index[i] = slot;
            }
        }
    });
    BLOCK_FILE.set(file);
    NUM_HASHES.store(count, Ordering::Relaxed);
    info!("blocklist: {} domains", count);
}

/// 一级索引查找结果。
enum Lookup {
    Hit,
    Miss,
    Range(u32, u32),
}

/// 在 flash blocklist 中查 40 位哈希。
fn in_flash(hash: u64) -> bool {
    let count = NUM_HASHES.load(Ordering::Relaxed);
    if count == 0 {
        return false;
    }
    let Some(lookup) = INDEX.with_mut(|idx| {
        let first = unpack(&idx.index[0]);
        let last = unpack(&idx.index[INDEX_ENTRIES - 1]);
        if hash < first || hash > last {
            return Lookup::Miss;
        }
        let mut lo: i32 = 0;
        let mut hi: i32 = INDEX_ENTRIES as i32 - 2;
        let mut seg = 0u32;
        while lo <= hi {
            let mid = ((lo + hi) >> 1) as usize;
            let midv = unpack(&idx.index[mid]);
            if midv < hash {
                seg = mid as u32;
                lo = mid as i32 + 1;
            } else if midv > hash {
                hi = mid as i32 - 1;
            } else {
                return Lookup::Hit;
            }
        }
        let start = (u64::from(seg) * u64::from(count - 1) / (INDEX_ENTRIES as u64 - 1)) as u32;
        let mut end =
            (u64::from(seg + 1) * u64::from(count - 1) / (INDEX_ENTRIES as u64 - 1)) as u32;
        if end >= count {
            end = count - 1;
        }
        let mut bucket = end - start + 1;
        if bucket > MAX_RANGE as u32 {
            bucket = MAX_RANGE as u32;
        }
        Lookup::Range(start, bucket)
    }) else {
        return false;
    };
    let (start, bucket) = match lookup {
        Lookup::Hit => return true,
        Lookup::Miss => return false,
        Lookup::Range(start, bucket) => (start, bucket),
    };
    INDEX
        .with_mut(|idx| {
            let byte_len = bucket as usize * HASH_BYTES;
            let bytes = unsafe {
                core::slice::from_raw_parts_mut(idx.range.as_mut_ptr().cast::<u8>(), byte_len)
            };
            let read_ok = BLOCK_FILE.with_mut(|file| {
                storage::read_at(file, start * HASH_BYTES as u32, bytes).is_some()
            }) == Some(true);
            if !read_ok {
                return false;
            }
            for chunk in bytes.chunks_exact(HASH_BYTES) {
                let array: &[u8; HASH_BYTES] = chunk.try_into().unwrap();
                let value = unpack(array);
                if value == hash {
                    return true;
                }
                if value > hash {
                    break;
                }
            }
            false
        })
        .unwrap_or(false)
}

/// 查哈希是否被拦截（自定义优先，再用 flash 缓存）。
fn is_blocked_hash(hash: u64) -> bool {
    if state::custom_contains(hash) {
        return true;
    }
    let slot = (hash as usize) & (CACHE_SIZE - 1);
    if let Some(hit) = INDEX.with_ref(|idx| {
        if idx.cache_valid[slot] == 1 && unpack(&idx.cache_key[slot]) == hash {
            Some(idx.cache_res[slot] != 0)
        } else {
            None
        }
    }) {
        if let Some(result) = hit {
            return result;
        }
    }
    let result = in_flash(hash);
    INDEX.with_mut(|idx| {
        idx.cache_valid[slot] = 1;
        idx.cache_res[slot] = result as u8;
        idx.cache_key[slot] = pack(hash);
    });
    result
}

/// 域名及其父后缀是否命中拦截表；domain 需已小写且去掉 `www.`。
pub fn is_blocked(domain: &str) -> bool {
    let mut current = domain;
    loop {
        if is_blocked_hash(fnv40(current)) {
            return true;
        }
        match current.find('.') {
            Some(dot) => {
                let rest = &current[dot + 1..];
                if !rest.contains('.') {
                    break;
                }
                current = rest;
            }
            None => break,
        }
    }
    false
}

/// 删除旧的临时文件 `/blocklist.new`。
pub fn discard_new() {
    let _ = storage::remove_file(NEW_BLOCKLIST_PATH);
}

/// 校验 `/blocklist.new`：非空、5 字节整数倍、长度符合预期、严格升序。
pub fn validate_new(expected_size: Option<u32>) -> Result<u32, String> {
    let Some(file) = storage::open_read(NEW_BLOCKLIST_PATH) else {
        return Err(String::from("missing"));
    };
    let size = file.size();
    if size == 0 || size % HASH_BYTES as u32 != 0 {
        return Err(alloc::format!(
            "size {} not a multiple of {}",
            size,
            HASH_BYTES
        ));
    }
    if let Some(expect) = expected_size {
        if expect != 0 && size != expect {
            return Err(alloc::format!("truncated ({}/{} B)", size, expect));
        }
    }
    let mut buf = [0u8; HASH_BYTES * 100];
    let mut prev = 0u64;
    let mut first = true;
    let mut idx = 0u32;
    let mut offset = 0u32;
    while offset < size {
        let want = ((size - offset) as usize).min(buf.len());
        let Some(got) = storage::read_at(&file, offset, &mut buf[..want]) else {
            return Err(String::from("read failed"));
        };
        if got < want {
            return Err(String::from("short read"));
        }
        for chunk in buf[..got].chunks_exact(HASH_BYTES) {
            let array: &[u8; HASH_BYTES] = chunk.try_into().unwrap();
            let value = unpack(array);
            if !first && value <= prev {
                return Err(alloc::format!("not a sorted blocklist (entry {})", idx));
            }
            prev = value;
            first = false;
            idx += 1;
        }
        offset += got as u32;
    }
    Ok(size / HASH_BYTES as u32)
}

/// 校验通过后原子替换正式 blocklist 并重建索引。
pub fn commit_new(expected_size: Option<u32>) -> Result<u32, String> {
    let count = match validate_new(expected_size) {
        Ok(count) => count,
        Err(why) => {
            discard_new();
            return Err(why);
        }
    };
    // shortcut: 始终保留旧表直到新表校验通过；空间紧到放不下两个文件时上传/更新会失败（原版会先释放旧表）。
    BLOCK_FILE.clear();
    let _ = storage::remove_file(BLOCKLIST_PATH);
    if !storage::rename(NEW_BLOCKLIST_PATH, BLOCKLIST_PATH) {
        reopen();
        return Err(String::from("rename failed"));
    }
    reopen();
    Ok(count)
}
