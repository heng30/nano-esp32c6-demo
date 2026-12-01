//! SD 卡：块设备、卷挂载、目录扫描、文件读写与格式化。
//!
//! `Card` 本体留在全局槽位里：`VolumeManager` 只拿到一个 `&'static Card` 句柄
//! （[`BlockDevice`] 为 `&'static Card` 实现），这样格式化时也能直接写块。

use core::ops::ControlFlow;

use defmt::warn;
use embedded_sdmmc::{
    Block, BlockCount, BlockDevice, BlockIdx, Directory, Mode, SdCard, ShortFileName, TimeSource,
    Timestamp, VolumeIdx, VolumeManager,
};
use esp_hal::{delay::Delay, time::Rate};

use crate::{bus::BusDevice, fat32, shared::Shared};

/// 一个目录里最多记住多少条，超出部分不显示。
pub const MAX_ENTRIES: usize = 24;
/// 同时打开的目录上限（根 + 三层子目录）。
const MAX_DIRS: usize = 4;
/// 同时打开的文件上限。
const MAX_FILES: usize = 4;
/// 同时挂载的卷上限。
const MAX_VOLUMES: usize = 1;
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

/// 目录的完整类型。
type Dir<'a> = Directory<'a, &'static Card, ZeroClock, MAX_DIRS, MAX_FILES, MAX_VOLUMES>;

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

/// 把卡与卷管理器装上，必要时格式化并写示例内容。
///
/// 返回卡容量（字节）与「刚才是否格式化过」。
pub fn mount(card: &'static Card) -> Result<(u64, bool), &'static str> {
    CARD.with(|slot| *slot = Some(card));
    let blocks = card.blocks()?;
    let capacity = u64::from(blocks) * 512;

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
    if formatted {
        seed()?;
    }
    Ok((capacity, formatted))
}

/// 重新格式化并重建示例内容。
///
/// `progress` 会在写盘过程中被周期性调用，上层趁机重画 loading 弹窗。
pub fn restore(progress: &mut dyn FnMut(u32, u32)) -> Result<(), &'static str> {
    let card = card()?;
    let capacity = u64::from(card.blocks()?) * 512;
    format(card, capacity, progress)?;
    open_manager()?;
    seed()
}

/// 写一套示例文本、图片与子目录。
fn seed() -> Result<(), &'static str> {
    write_file(&[], "README.TXT", SAMPLE_TEXT.as_bytes())?;
    write_file(&[], "PIC1.BMP", include_bytes!("../assets/pic1.bmp"))?;
    write_file(&[], "PIC2.BMP", include_bytes!("../assets/pic2.bmp"))?;
    write_file(&[], "SMALL.BMP", include_bytes!("../assets/small.bmp"))?;
    write_file(&[], "BIG.BMP", include_bytes!("../assets/big.bmp"))?;
    with_dir(&[], &mut |dir| {
        dir.make_dir_in_dir("DOCS").map_err(|_| "make dir failed")
    })??;
    let docs = ShortFileName::create_from_str("DOCS").map_err(|_| "bad name")?;
    write_file(&[docs], "NOTE.TXT", NOTE_TEXT.as_bytes())?;
    Ok(())
}

/// 建卷管理器并挂上第一个分区。
fn open_manager() -> Result<(), &'static str> {
    let card = card()?;
    let manager = VolumeManager::new(card, ZeroClock);
    MANAGER.with(|slot| *slot = Some(manager));
    Ok(())
}

/// 重新格式化并重建一套测试内容。
pub fn format(
    card: &'static Card,
    capacity: u64,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<(), &'static str> {
    let geometry = fat32::plan(capacity)?;
    // 先把卷从管理器里摘掉，否则它缓存着旧的引导扇区
    MANAGER.with(|slot| *slot = None);
    fat32::format(card, &geometry, progress)?;
    Ok(())
}

/// 卡句柄。
pub fn card() -> Result<&'static Card, &'static str> {
    CARD.with(|slot| *slot).ok_or("no card")
}

/// 打开路径末端目录交给闭包；空路径表示根目录。
pub fn with_dir<R>(
    path: &[ShortFileName],
    f: &mut dyn FnMut(&Dir<'_>) -> R,
) -> Result<R, &'static str> {
    MANAGER.with(|slot| {
        let Some(manager) = slot.as_mut() else {
            return Err("no volume");
        };
        let volume = manager
            .open_volume(VolumeIdx(0))
            .map_err(|_| "open volume failed")?;
        let root = volume.open_root_dir().map_err(|_| "open root failed")?;
        descend(&root, path, f)
    })
}

/// 逐层打开子目录；`Directory` 借用管理器，所以递归结束后才关最后一级。
fn descend<R>(
    dir: &Dir<'_>,
    path: &[ShortFileName],
    f: &mut dyn FnMut(&Dir<'_>) -> R,
) -> Result<R, &'static str> {
    match path.split_first() {
        None => Ok(f(dir)),
        Some((name, rest)) => {
            let sub = dir.open_dir(*name).map_err(|_| "open dir failed")?;
            let result = descend(&sub, rest, f);
            let _ = sub.close();
            result
        }
    }
}

/// 扫描目录，返回条数；`.` 与 `..` 不列。
pub fn scan(path: &[ShortFileName], out: &mut [Entry]) -> Result<usize, &'static str> {
    let mut count = 0;
    with_dir(path, &mut |dir| {
        let result = dir.iterate_dir(|entry| {
            if entry.name == ShortFileName::this_dir() || entry.name == ShortFileName::parent_dir()
            {
                return ControlFlow::Continue(());
            }
            if count < out.len() {
                out[count] = Entry {
                    name: entry.name,
                    size: entry.size,
                    dir: entry.attributes.is_directory(),
                };
                count += 1;
            }
            ControlFlow::Continue(())
        });
        if result.is_err() {
            warn!("read directory failed");
        }
    })?;
    Ok(count)
}

/// 读整个文件；返回读到的字节数，超出 `out` 的部分丢掉。
pub fn read_file(
    path: &[ShortFileName],
    name: &ShortFileName,
    out: &mut [u8],
) -> Result<usize, &'static str> {
    with_dir(path, &mut |dir| {
        let file = dir
            .open_file_in_dir(*name, Mode::ReadOnly)
            .map_err(|_| "open file failed")?;
        let mut total = 0;
        let mut error = false;
        while total < out.len() {
            match file.read(&mut out[total..]) {
                Ok(0) => break,
                Ok(n) => total += n,
                Err(_) => {
                    error = true;
                    break;
                }
            }
        }
        let _ = file.close();
        if error {
            Err("read file failed")
        } else {
            Ok(total)
        }
    })?
}

/// 新建（或覆盖）并写入一个文件。
pub fn write_file(path: &[ShortFileName], name: &str, data: &[u8]) -> Result<(), &'static str> {
    with_dir(path, &mut |dir| {
        let file = dir
            .open_file_in_dir(name, Mode::ReadWriteCreate)
            .map_err(|_| "create file failed")?;
        let written = file.write(data).is_ok() && file.flush().is_ok();
        let _ = file.close();
        if written {
            Ok(())
        } else {
            Err("write file failed")
        }
    })?
}

/// 删除一个文件或空目录。
pub fn delete_entry(path: &[ShortFileName], name: &ShortFileName) -> Result<(), &'static str> {
    with_dir(path, &mut |dir| {
        dir.delete_entry_in_dir(*name).map_err(|_| "delete failed")
    })?
}

/// 格式化后写进 `README.TXT` 的示例文本，故意超过一屏好试滚动条。
const SAMPLE_TEXT: &str = "ESP32-C6 SD card demo\n\
\n\
This file lives on the microSD card and is read through SPI.\n\
\n\
kk-ui-rs draws the list, the text page and the scrollbar.\n\
SCLK=GPIO6, MOSI=GPIO7, MISO=GPIO22, CS=GPIO23.\n\
\n\
\u{4e2d}\u{6587}\u{6bb5}\u{843d}\u{4e5f}\u{80fd}\u{663e}\u{793a}\u{ff1a}\u{8fd9}\u{662f}\u{4e00}\u{4e2a}\u{7528}\u{5355}\u{7247}\u{673a}\u{8bfb}\u{53d6}\u{5361}\u{4e0a}\u{6587}\u{4ef6}\u{7684}\u{4f8b}\u{5b50}\u{3002}\n\
\u{6ed1}\u{52a8}\u{6761}\u{5728}\u{53f3}\u{4fa7}\u{ff0c}\u{957f}\u{6309}\u{786e}\u{5b9a}\u{8fd4}\u{56de}\u{5217}\u{8868}\u{3002}\n\
\n\
line 01\nline 02\nline 03\nline 04\nline 05\nline 06\n\
line 07\nline 08\nline 09\nline 10\nline 11\nline 12\n\
\n\
End of file.\n";

/// 子目录里的短文本。
const NOTE_TEXT: &str = "DOCS/NOTE.TXT\n\
\n\
Short file to show directory navigation.\n";
