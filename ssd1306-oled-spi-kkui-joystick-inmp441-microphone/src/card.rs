//! SD 卡：块设备、卷挂载、目录扫描、文件读写与格式化。
//!
//! 卡上是 MBR + FAT32 卷（见 [`fat32`]），文件名只认 8.3 短名——`embedded-sdmmc 0.10`
//! 的长名支持只到「读」，写不了长名目录项。所以上位机上传前要把名字压成 8.3。
//!
//! 全部接口都是同步阻塞的，只在同一个执行器线程上调用，且不跨 await 持有：
//! 主循环、播放任务、CDC 任务共用同一个卷管理器槽位。

use core::ops::ControlFlow;

use defmt::warn;
use embedded_sdmmc::{
    Block, BlockCount, BlockDevice, BlockIdx, Directory, File as SdFile, Mode, SdCard,
    ShortFileName, TimeSource, Timestamp, Volume, VolumeIdx, VolumeManager,
};
use esp_hal::{delay::Delay, time::Rate};

use crate::{bus::BusDevice, fat32, shared::Shared};

/// 一个目录里最多记住多少条，超出部分不显示。
pub const MAX_ENTRIES: usize = 32;
/// 名字缓冲长度（字节）：`NAME.EXT` 最长 12 个字符。
pub const NAME_LEN: usize = 13;
/// 路径最多几层：`embedded-sdmmc` 同时只能开 4 个目录，根算一层。
pub const MAX_DEPTH: usize = 3;
/// 同时打开的目录上限（根 + 三层子目录）。
const MAX_DIRS: usize = 4;
/// 同时打开的文件上限：播放一个、上传一个、下载一个，再加一格余量。
const MAX_FILES: usize = 4;
/// 同时挂载的卷上限。
const MAX_VOLUMES: usize = 1;
/// 录音目录名（卡根下固定这一个）。
pub const REC_DIR: &str = "REC";
/// 录音文件名的前缀，后面跟 4 位序号。
const REC_PREFIX: &str = "REC";
/// 开卡时钟：SD 规范要求识别阶段不超过 400 kHz。
const INIT_KHZ: u32 = 400;
/// 工作时钟：读写 FAT 表与文件都靠它。
pub const WORK_MHZ: u32 = 20;

/// SD 卡的目标时钟，开卡阶段会被压到 400 kHz。
pub static SD_FREQ: Shared<Rate> = Shared::new(Rate::from_khz(INIT_KHZ));
/// 屏的事务时钟。
pub static SCREEN_FREQ: Shared<Rate> = Shared::new(Rate::from_mhz(8));

/// 卡本体。
static CARD: Shared<Option<&'static Card>> = Shared::new(None);
/// 卷管理器。
static MANAGER: Shared<Option<VolumeManager<&'static Card, ZeroClock>>> = Shared::new(None);
/// 已打开的卷：`Volume` 没有 `Drop`，只能在挂载时开一次、格式化时丢掉。
static VOLUME: Shared<
    Option<Volume<'static, &'static Card, ZeroClock, MAX_DIRS, MAX_FILES, MAX_VOLUMES>>,
> = Shared::new(None);
/// 文件打开期间留着的目录：`embedded_sdmmc` 关盘时要写回目录项，
/// 目录先被关掉的话会踩到相邻条目（实测上传后会丢掉卡上原有的目录）。
static OPEN_DIR: Shared<Option<Dir>> = Shared::new(None);
/// 当前目录的每一层名字。
static CWD: Shared<[Option<ShortFileName>; MAX_DEPTH]> = Shared::new([None; MAX_DEPTH]);
/// 当前目录深度：0 表示根。
static DEPTH: Shared<usize> = Shared::new(0);
/// 目录内容变化（`cd` / 上传 / 删除）后置位，UI 看到就重扫。
static DIRTY: Shared<bool> = Shared::new(true);

/// 目录的完整类型。
type Dir = Directory<'static, &'static Card, ZeroClock, MAX_DIRS, MAX_FILES, MAX_VOLUMES>;

/// 文件的完整类型。
pub type File = SdFile<'static, &'static Card, ZeroClock, MAX_DIRS, MAX_FILES, MAX_VOLUMES>;

/// 空时钟：板子没有 RTC，文件时间戳固定一个值。
pub struct ZeroClock;

impl TimeSource for ZeroClock {
    fn get_timestamp(&self) -> Timestamp {
        Timestamp {
            year_since_1970: 56,
            zero_indexed_month: 0,
            zero_indexed_day: 0,
            hours: 0,
            minutes: 0,
            seconds: 0,
        }
    }
}

/// 8.3 短名的可读文本（`NAME.EXT`），定长 UTF-8。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    /// 有效字节。
    bytes: [u8; NAME_LEN],
    /// 有效字节数。
    len: u8,
}

impl Name {
    /// 空名字。
    pub const EMPTY: Self = Self {
        bytes: [0; NAME_LEN],
        len: 0,
    };

    /// 把短名写成可读文本。
    pub fn from_short(name: &ShortFileName) -> Self {
        let mut name_text = Self::EMPTY;
        let mut writer = Writer {
            bytes: &mut name_text.bytes,
            len: 0,
        };
        let _ = core::fmt::write(&mut writer, format_args!("{}", name));
        name_text.len = writer.len as u8;
        name_text
    }

    /// 借用成 `&str`。
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or("")
    }
}

/// 一条目录项。
#[derive(Clone, Copy)]
pub struct Entry {
    /// 8.3 短名。
    pub name: ShortFileName,
    /// 文件大小（字节）；目录为 0。
    pub size: u32,
    /// 是不是目录。
    pub dir: bool,
}

impl Entry {
    /// 空条目，用来初始化数组。
    pub const EMPTY: Self = Self {
        name: ShortFileName::this_dir(),
        size: 0,
        dir: false,
    };
}

/// SD 卡句柄。
pub struct Card {
    /// embedded-sdmmc 的卡驱动。
    inner: SdCard<BusDevice, Delay>,
}

impl Card {
    /// 用已经配好片选的总线设备建卡。
    pub fn new(device: BusDevice) -> Self {
        Self {
            inner: SdCard::new(device, Delay::new()),
        }
    }

    /// 块数（每块 512 字节）。
    pub fn blocks(&self) -> Result<u32, &'static str> {
        match self.inner.num_blocks() {
            Ok(count) => Ok(count.0),
            Err(error) => {
                warn!("sd init failed: {}", error);
                Err("sd card not found")
            }
        }
    }
}

impl BlockDevice for Card {
    type Error = <SdCard<BusDevice, Delay> as BlockDevice>::Error;

    fn read(&self, blocks: &mut [Block], start_block_idx: BlockIdx) -> Result<(), Self::Error> {
        self.inner.read(blocks, start_block_idx)
    }

    fn write(&self, blocks: &[Block], start_block_idx: BlockIdx) -> Result<(), Self::Error> {
        self.inner.write(blocks, start_block_idx)
    }

    fn num_blocks(&self) -> Result<BlockCount, Self::Error> {
        self.inner.num_blocks()
    }
}

impl BlockDevice for &'static Card {
    type Error = <Card as BlockDevice>::Error;

    fn read(&self, blocks: &mut [Block], start_block_idx: BlockIdx) -> Result<(), Self::Error> {
        Card::read(self, blocks, start_block_idx)
    }

    fn write(&self, blocks: &[Block], start_block_idx: BlockIdx) -> Result<(), Self::Error> {
        Card::write(self, blocks, start_block_idx)
    }

    fn num_blocks(&self) -> Result<BlockCount, Self::Error> {
        Card::num_blocks(self)
    }
}

/// 借用已打开的卷，拿一个与程序同寿命的句柄。
///
/// SAFETY: 与 [`manager`] 同一条约定——单线程、同步阻塞、不重入。
fn volume() -> Result<
    &'static Volume<'static, &'static Card, ZeroClock, MAX_DIRS, MAX_FILES, MAX_VOLUMES>,
    &'static str,
> {
    VOLUME.with(|slot| match slot.as_ref() {
        Some(volume) => {
            // SAFETY: 见函数文档。
            Ok(unsafe {
                &*(volume
                    as *const Volume<
                        'static,
                        &'static Card,
                        ZeroClock,
                        MAX_DIRS,
                        MAX_FILES,
                        MAX_VOLUMES,
                    >)
            })
        }
        None => Err("no volume"),
    })
}

/// 借用卷管理器，拿一个与程序同寿命的句柄。
///
/// SAFETY: 单线程；卡操作全是同步阻塞调用、不跨 await，也不在回调里重入，
/// 所以同一时刻只有一条访问路径。返回 `'static` 是为了让 [`open`] 把
/// [`File`] 带出目录闭包，供播放任务分段读。
fn manager() -> Result<&'static mut VolumeManager<&'static Card, ZeroClock>, &'static str> {
    MANAGER.with(|slot| match slot.as_mut() {
        Some(manager) => {
            // SAFETY: 见函数文档。
            Ok(unsafe { &mut *(manager as *mut VolumeManager<&'static Card, ZeroClock>) })
        }
        None => Err("no volume"),
    })
}

/// 把 `format_args!` 写进定长缓冲，返回可用的 `&str`（超长截断）。
pub fn fmt_str<'a>(buf: &'a mut [u8], args: core::fmt::Arguments<'_>) -> &'a str {
    let mut writer = Writer { bytes: buf, len: 0 };
    let _ = core::fmt::write(&mut writer, args);
    let len = writer.len;
    core::str::from_utf8(&writer.bytes[..len]).unwrap_or("")
}

/// 定长 UTF-8 写入器。
struct Writer<'a> {
    /// 目标缓冲。
    bytes: &'a mut [u8],
    /// 已写字节数。
    len: usize,
}

impl core::fmt::Write for Writer<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let room = self.bytes.len().saturating_sub(self.len);
        let n = s.len().min(room);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// 挂载卡上的卷，必要的话先格式化；返回容量（字节）与「是否刚格式化过」。
pub fn mount(card: &'static Card) -> Result<(u64, bool), &'static str> {
    CARD.with(|slot| *slot = Some(card));
    let blocks = card.blocks()?;
    let capacity = u64::from(blocks) * Block::LEN_U32 as u64;

    let mut formatted = false;
    match fat32::read(card) {
        // 裸卷（没有 MBR 分区表）embedded-sdmmc 挂不上，按需要格式化处理
        Ok(geometry) if geometry.is_fat32() && geometry.start_lba != 0 => {}
        other => {
            match &other {
                Ok(geometry) => warn!(
                    "volume is not fat32 (sectors_per_cluster={} fat_sectors={})",
                    geometry.sectors_per_cluster, geometry.fat_sectors
                ),
                Err(reason) => warn!("no usable boot sector ({})", reason),
            }
            format(card, capacity, &mut |_, _| {})?;
            formatted = true;
        }
    }

    open_manager()?;
    SD_FREQ.with(|freq| *freq = Rate::from_mhz(WORK_MHZ));
    Ok((capacity, formatted))
}

/// 重新格式化并挂上，路径回到根。
pub fn reformat() -> Result<(), &'static str> {
    let card = card()?;
    let capacity = u64::from(card.blocks()?) * Block::LEN_U32 as u64;
    format(card, capacity, &mut |_, _| {})?;
    open_manager()?;
    SD_FREQ.with(|freq| *freq = Rate::from_mhz(WORK_MHZ));
    reset_path();
    Ok(())
}

/// 重新格式化并重建一套测试内容。
pub fn format(
    card: &'static Card,
    capacity: u64,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<(), &'static str> {
    let geometry = fat32::plan(capacity)?;
    // 先把卷、目录、管理器都摘掉，否则它缓存着旧的引导扇区（`Manager` 一换，槽位跟着重置）
    OPEN_DIR.with(|slot| *slot = None);
    VOLUME.with(|slot| *slot = None);
    MANAGER.with(|slot| *slot = None);
    fat32::format(card, &geometry, progress)
}

/// 卡句柄。
pub fn card() -> Result<&'static Card, &'static str> {
    CARD.with(|slot| *slot).ok_or("no card")
}

/// 开机自检：建一个 4 KB 的 `SELFTEST.MP3`，写进去再读回来，结果打到 RTT。
///
/// 用来在 CDC 与 RTT 抢同一个 USB 的情况下单独验证「建文件 → 写 → 关 → 读」这条路。
pub fn self_test() -> Result<(), &'static str> {
    let name = valid_name("SELFTEST.MP3").ok_or("bad name")?;
    defmt::info!("selftest: create");
    let file = create(name)?;
    let data = [0x5Au8; 4096];
    // 连写 2 MB：上传路径是同样的「4 KB 一块、写几百次」，这里单独跑一遍看会不会卡
    for chunk in 0..512 {
        write(&file, &data).map_err(|reason| {
            defmt::warn!("selftest: write failed at chunk {}", chunk);
            reason
        })?;
        if chunk % 64 == 0 {
            defmt::info!("selftest: wrote {} KB", (chunk + 1) * 4);
        }
    }
    defmt::info!("selftest: write done, close");
    close(file)?;
    defmt::info!("selftest: reopen");
    let file = open(name)?;
    let mut back = [0u8; 4096];
    let n = read(&file, &mut back)?;
    let _ = close(file);
    defmt::info!(
        "selftest: read {} bytes, tail ok={}",
        n,
        n == 4096 && back[4095] == 0x5A
    );
    remove("SELFTEST.MP3")?;
    // 设置的持久化也顺手过一遍：读出来、原样写回去、再读
    let mode = crate::settings::load_repeat();
    crate::settings::save_repeat(mode);
    defmt::info!(
        "selftest: settings roundtrip -> {}",
        crate::settings::load_repeat()
    );
    Ok(())
}

/// 卡容量（字节）。
pub fn capacity() -> u64 {
    CARD.with(|slot| {
        slot.and_then(|card| card.blocks().ok())
            .map_or(0, |blocks| u64::from(blocks) * Block::LEN_U32 as u64)
    })
}

/// 建卷管理器并挂上第一个分区。
fn open_manager() -> Result<(), &'static str> {
    let card = card()?;
    let fresh = VolumeManager::new(card, ZeroClock);
    MANAGER.with(|slot| *slot = Some(fresh));
    let opened = manager()?
        .open_volume(VolumeIdx(0))
        .map_err(|_| "open volume failed")?;
    VOLUME.with(|slot| *slot = Some(opened));
    reset_path();
    Ok(())
}

/// 标一次「目录内容变了」。
pub fn dirty() {
    DIRTY.with(|dirty| *dirty = true);
}

/// 取走「目录内容变了」标记。
pub fn take_dirty() -> bool {
    DIRTY.with(|dirty| core::mem::replace(dirty, false))
}

/// 当前目录路径（已经从根到当前层）。
fn current_path<'a>(names: &'a mut [ShortFileName; MAX_DEPTH]) -> (&'a [ShortFileName], usize) {
    let depth = DEPTH.with(|depth| *depth);
    CWD.with(|cwd| {
        for (slot, name) in names.iter_mut().zip(cwd.iter()) {
            *slot = name.unwrap_or_else(ShortFileName::this_dir);
        }
    });
    (&names[..depth], depth)
}

/// 当前路径（`/A/B`），超长截断。
pub fn path_str<'a>(buf: &'a mut [u8]) -> &'a str {
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, _) = current_path(&mut names);
    let mut writer = Writer { bytes: buf, len: 0 };
    for name in path {
        let _ = core::fmt::write(&mut writer, format_args!("/{}", name));
    }
    let len = writer.len;
    core::str::from_utf8(&writer.bytes[..len]).unwrap_or("")
}

/// 逐层打开到 `path`，返回叶子目录；路径上每一层用完就释放，免得占满 `MAX_DIRS`。
///
/// 返回的目录与程序同寿命，调用方决定什么时候关（写文件时要留到 `close` 之后）。
fn leaf_dir(path: &[ShortFileName]) -> Result<Dir, &'static str> {
    let mut dir = volume()?.open_root_dir().map_err(|_| "open root failed")?;
    for name in path {
        let sub = dir.open_dir(*name).map_err(|_| "open dir failed")?;
        dir = sub;
    }
    Ok(dir)
}

/// 把用户给的名字转成 8.3 短名，非法就 `None`。
pub fn valid_name(name: &str) -> Option<ShortFileName> {
    if name.is_empty() || name.len() > NAME_LEN {
        return None;
    }
    ShortFileName::create_from_str(name).ok()
}

/// 扫描当前目录里的子目录与 MP3，返回条数。
pub fn scan(out: &mut [Entry]) -> usize {
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, _) = current_path(&mut names);
    let dir = match leaf_dir(path) {
        Ok(dir) => dir,
        Err(reason) => {
            warn!("scan failed: {}", reason);
            return 0;
        }
    };
    let mut count = 0;
    let result = dir.iterate_dir(|entry| {
        if entry.name == ShortFileName::this_dir()
            || entry.name == ShortFileName::parent_dir()
            || count >= out.len()
        {
            return ControlFlow::Continue(());
        }
        let is_dir = entry.attributes.is_directory();
        if is_dir || is_audio(&entry.name) {
            out[count] = Entry {
                name: entry.name,
                size: entry.size,
                dir: is_dir,
            };
            count += 1;
        }
        ControlFlow::Continue(())
    });
    if result.is_err() {
        warn!("read directory failed");
    }
    count
}

/// 当前目录里 `after` 之后的下一个音频文件；到末尾回绕，一个都没有返回 `None`。
pub fn next_track(after: &ShortFileName) -> Option<ShortFileName> {
    let mut entries = [Entry::EMPTY; MAX_ENTRIES];
    let count = scan(&mut entries);
    let mut list = [ShortFileName::this_dir(); MAX_ENTRIES];
    let mut total = 0;
    for entry in &entries[..count] {
        if !entry.dir {
            list[total] = entry.name;
            total += 1;
        }
    }
    if total == 0 {
        return None;
    }
    let at = list[..total]
        .iter()
        .position(|name| name == after)
        .unwrap_or(total - 1);
    Some(list[(at + 1) % total])
}

/// 当前目录里上一个音频文件，到头部回绕。
pub fn prev_track(before: &ShortFileName) -> Option<ShortFileName> {
    let mut entries = [Entry::EMPTY; MAX_ENTRIES];
    let count = scan(&mut entries);
    let mut list = [ShortFileName::this_dir(); MAX_ENTRIES];
    let mut total = 0;
    for entry in &entries[..count] {
        if !entry.dir {
            list[total] = entry.name;
            total += 1;
        }
    }
    if total == 0 {
        return None;
    }
    let at = list[..total]
        .iter()
        .position(|name| name == before)
        .unwrap_or(0);
    Some(list[(at + total - 1) % total])
}

/// 当前目录里随机一首音频；`avoid` 是刚播完的那首，只有它一首时就重播它。
pub fn random_track(seed: u32, avoid: &ShortFileName) -> Option<ShortFileName> {
    let mut entries = [Entry::EMPTY; MAX_ENTRIES];
    let count = scan(&mut entries);
    let mut list = [ShortFileName::this_dir(); MAX_ENTRIES];
    let mut total = 0;
    for entry in &entries[..count] {
        if !entry.dir && entry.name != *avoid {
            list[total] = entry.name;
            total += 1;
        }
    }
    if total == 0 {
        return Some(*avoid);
    }
    Some(list[(seed as usize) % total])
}

/// 扩展名是不是能播的格式：`MP3` 或 `WAV`（大小写不敏感）。
fn is_audio(name: &ShortFileName) -> bool {
    let extension = name.extension();
    extension.len() == 3
        && (extension.eq_ignore_ascii_case(b"MP3") || extension.eq_ignore_ascii_case(b"WAV"))
}

/// 进入子目录。
pub fn enter(name: &str) -> Result<(), &'static str> {
    let short = valid_name(name).ok_or("bad name")?;
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, depth) = current_path(&mut names);
    if depth + 1 >= MAX_DIRS {
        return Err("path too deep");
    }
    // 先真的开一次，确认目录存在
    let mut deeper = [ShortFileName::this_dir(); MAX_DEPTH];
    deeper[..depth].copy_from_slice(path);
    deeper[depth] = short;
    drop(leaf_dir(&deeper[..=depth])?);
    CWD.with(|cwd| cwd[depth] = Some(short));
    DEPTH.with(|depth| *depth = *depth + 1);
    dirty();
    Ok(())
}

/// 退回上一级；已经在根目录时返回 `false`。
pub fn leave() -> bool {
    let depth = DEPTH.with(|depth| *depth);
    if depth == 0 {
        return false;
    }
    CWD.with(|cwd| cwd[depth - 1] = None);
    DEPTH.with(|depth| *depth -= 1);
    dirty();
    true
}

/// 回到根目录。
pub fn reset_path() {
    CWD.with(|cwd| *cwd = [None; MAX_DEPTH]);
    DEPTH.with(|depth| *depth = 0);
    dirty();
}

/// 打开当前目录里的文件（只读）；目录留到 [`close`]。
pub fn open(name: ShortFileName) -> Result<File, &'static str> {
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, _) = current_path(&mut names);
    let dir = leaf_dir(path)?;
    let file = dir
        .open_file_in_dir(name, Mode::ReadOnly)
        .map_err(|_| "open file failed")?;
    OPEN_DIR.with(|slot| *slot = Some(dir));
    Ok(file)
}

/// 新建（覆盖）当前目录里的文件；目录留到 [`close`]。
///
/// 不用 `ReadWriteCreateOrTruncate`：`embedded-sdmmc 0.10` 在覆盖一个 0 字节文件时
/// 会卡在截断路径里（实测整块板子不再响应），先删再建最稳。
pub fn create(name: ShortFileName) -> Result<File, &'static str> {
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, _) = current_path(&mut names);
    let dir = leaf_dir(path)?;
    let _ = dir.delete_entry_in_dir(name);
    let file = dir
        .open_file_in_dir(name, Mode::ReadWriteCreate)
        .map_err(|_| "create file failed")?;
    OPEN_DIR.with(|slot| *slot = Some(dir));
    Ok(file)
}

/// 读一段。
pub fn read(file: &File, buf: &mut [u8]) -> Result<usize, &'static str> {
    file.read(buf).map_err(|_| "read file failed")
}

/// 写一段：`File::write` 是全有全无的，出错就整段失败。
pub fn write(file: &File, buf: &[u8]) -> Result<(), &'static str> {
    file.write(buf).map_err(|_| "write file failed")
}

/// 关文件（大小与 FAT 链在这里落盘，然后才放掉目录）。
pub fn close(file: File) -> Result<(), &'static str> {
    let result = file.close().map_err(|_| "close file failed");
    OPEN_DIR.with(|slot| *slot = None);
    result
}

/// 文件大小（字节）。
pub fn size(file: &File) -> u32 {
    file.length()
}

/// 卡根下的录音目录（`/REC`），不在就建一个。
pub fn rec_dir() -> Result<Dir, &'static str> {
    let short = valid_name(REC_DIR).ok_or("bad name")?;
    if let Ok(dir) = leaf_dir(&[short]) {
        return Ok(dir);
    }
    let root = volume()?.open_root_dir().map_err(|_| "open root failed")?;
    let _ = root.make_dir_in_dir(short);
    drop(root);
    leaf_dir(&[short])
}

/// 下一份录音的名字：`REC0001.WAV`，按 `/REC` 里已有的最大序号递增。
pub fn next_recording_name() -> Result<ShortFileName, &'static str> {
    let dir = rec_dir()?;
    let mut max = 0u16;
    let _ = dir.iterate_dir(|entry| {
        if let Some(index) = parse_recording(&entry.name) {
            max = max.max(index);
        }
        ControlFlow::Continue(())
    });
    drop(dir);
    if max >= 9999 {
        return Err("recordings full");
    }
    let mut buf = [0u8; NAME_LEN];
    let text = fmt_str(&mut buf, format_args!("{}{:04}.WAV", REC_PREFIX, max + 1));
    valid_name(text).ok_or("bad name")
}

/// 在 `/REC` 里新建（覆盖）一个录音文件；目录留到 [`close`]。
pub fn create_recording(name: ShortFileName) -> Result<File, &'static str> {
    let dir = rec_dir()?;
    let _ = dir.delete_entry_in_dir(name);
    let file = dir
        .open_file_in_dir(name, Mode::ReadWriteCreate)
        .map_err(|_| "create file failed")?;
    OPEN_DIR.with(|slot| *slot = Some(dir));
    Ok(file)
}

/// 把文件读指针移到 `offset`。
pub fn seek(file: &File, offset: u32) -> Result<(), &'static str> {
    file.seek_from_start(offset).map_err(|_| "seek failed")
}

/// `RECnnnn.WAV` 里的序号。
fn parse_recording(name: &ShortFileName) -> Option<u16> {
    let text = Name::from_short(name);
    let text = text.as_str();
    let digits = text.strip_prefix(REC_PREFIX)?.strip_suffix(".WAV")?;
    digits.parse().ok()
}

/// 在当前目录里建一个空子目录。
pub fn make_dir(name: &str) -> Result<(), &'static str> {
    let short = valid_name(name).ok_or("bad name")?;
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, _) = current_path(&mut names);
    let dir = leaf_dir(path)?;
    dir.make_dir_in_dir(short)
        .map_err(|_| "make dir failed")?;
    dirty();
    Ok(())
}

/// 删除当前目录里的文件或空目录；非空目录 `embedded-sdmmc` 不让删。
pub fn remove(name: &str) -> Result<(), &'static str> {
    let short = valid_name(name).ok_or("bad name")?;
    let mut names = [ShortFileName::this_dir(); MAX_DEPTH];
    let (path, _) = current_path(&mut names);
    let dir = leaf_dir(path)?;
    match dir.delete_entry_in_dir(short) {
        Ok(()) => {
            dirty();
            Ok(())
        }
        Err(embedded_sdmmc::Error::DeleteNonEmptyDir) => Err("directory not empty"),
        Err(_) => Err("remove failed"),
    }
}
