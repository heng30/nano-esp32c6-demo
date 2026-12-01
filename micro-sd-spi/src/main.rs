#![no_std]
#![no_main]

//! microSD 卡（SPI 模式）上的 FAT32：不是 FAT32 就先格式化再建一套测试文件，
//! 本来就是 FAT32 就直接报大小并列出全部目录与文件。
//!
//! 卡的初始化、块读写、目录与文件操作都由 embedded-sdmmc 完成；它没有格式化，
//! 那一小段布局写在 [`fat32`] 里。

mod diagnose;
mod fat32;

use core::cell::RefCell;
use core::ops::ControlFlow;

use defmt::{info, warn};
use embedded_hal_bus::spi::RefCellDevice;
use embedded_sdmmc::{
    BlockDevice, DirEntry, Directory, Mode, SdCard, ShortFileName, TimeSource, Timestamp,
    VolumeIdx, VolumeManager,
};
use esp_hal::{
    delay::Delay,
    gpio::Flex,
    spi::master::{Config as SpiConfig, Spi},
    time::Rate,
};
use panic_rtt_target as _;
use rtt_target::rtt_init_defmt;

esp_bootloader_esp_idf::esp_app_desc!();

/// 开卡时钟：SD 规范要求识别阶段不超过 400 kHz
const INIT_KHZ: u32 = 400;
/// 工作时钟：格式化要连写几兆字节 FAT，低速等不起
const WORK_MHZ: u32 = 20;
/// 上电后卡要先看到 ≥74 个时钟才理 CMD0
const WARMUP_BYTES: usize = 10;
/// 每层目录最多记住多少个子目录
const MAX_SUBDIRS: usize = 8;
/// 递归深度上限：embedded-sdmmc 默认只允许同时打开 4 个目录
const MAX_DEPTH: u8 = 3;

/// 空时钟：板子没有 RTC，文件时间戳固定一个值
struct ZeroClock;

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

/// 8.3 短名最长 12 字符（8 + 点 + 3）
const NAME_LEN: usize = 12;

/// 栈上的定长文本：只用来把 `ShortFileName` 的 Display 结果转成 defmt 能打的 `&str`
struct Text {
    bytes: [u8; NAME_LEN],
    len: usize,
}

impl Text {
    fn new() -> Self {
        Self {
            bytes: [0; NAME_LEN],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("?")
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// 递归列出目录内容，缩进表示层级
fn list<D: BlockDevice, T: TimeSource>(dir: &Directory<'_, D, T, 4, 4, 1>, depth: u8) {
    let mut subdirs: [Option<ShortFileName>; MAX_SUBDIRS] = [None; MAX_SUBDIRS];
    let mut count = 0;
    let result = dir.iterate_dir(|entry: &DirEntry| {
        // "." 与 ".." 也是真实目录项，跟着进去会绕圈
        if entry.name == ShortFileName::this_dir() || entry.name == ShortFileName::parent_dir() {
            return ControlFlow::Continue(());
        }
        let mut text = Text::new();
        let _ = core::fmt::write(&mut text, format_args!("{}", entry.name));
        let name = text.as_str();
        if entry.attributes.is_directory() {
            info!("{}{} [dir]", indent(depth), name);
            if count < MAX_SUBDIRS {
                subdirs[count] = Some(entry.name);
                count += 1;
            }
        } else {
            info!("{}{} {} bytes", indent(depth), name, entry.size);
        }
        ControlFlow::Continue(())
    });
    if result.is_err() {
        warn!("{}read directory failed", indent(depth));
        return;
    }
    if depth >= MAX_DEPTH {
        return;
    }
    for name in subdirs[..count].iter().flatten() {
        match dir.open_dir(*name) {
            Ok(sub) => {
                list(&sub, depth + 1);
                let _ = sub.close();
            }
            Err(_) => warn!("{}{} open failed", indent(depth), name),
        }
    }
}

/// 新建并写入一个文件
fn write_file<D: BlockDevice, T: TimeSource>(
    dir: &Directory<'_, D, T, 4, 4, 1>,
    name: &str,
    data: &[u8],
) {
    match dir.open_file_in_dir(name, Mode::ReadWriteCreate) {
        Ok(file) => {
            if file.write(data).is_err() || file.flush().is_err() {
                warn!("write {} failed", name);
            }
            let _ = file.close();
        }
        Err(_) => warn!("create {} failed", name),
    }
}

/// 格式化后建一套测试目录与文件
fn create_test_tree<D: BlockDevice, T: TimeSource>(root: &Directory<'_, D, T, 4, 4, 1>) {
    if root.make_dir_in_dir("TESTDIR").is_err() {
        warn!("create TESTDIR failed");
    }
    write_file(root, "HELLO.TXT", b"hello from esp32c6\n");
    match root.open_dir("TESTDIR") {
        Ok(sub) => {
            write_file(&sub, "NESTED.TXT", b"nested file inside TESTDIR\n");
            if sub.make_dir_in_dir("DEEP").is_err() {
                warn!("create TESTDIR/DEEP failed");
            }
            if let Ok(deep) = sub.open_dir("DEEP") {
                write_file(&deep, "LEAF.TXT", b"deep leaf\n");
                let _ = deep.close();
            }
            let _ = sub.close();
        }
        Err(_) => warn!("open TESTDIR failed"),
    }
    info!("test files and directories created");
}

/// 每层缩进两格
fn indent(depth: u8) -> &'static str {
    const SPACES: &str = "            ";
    &SPACES[..(depth as usize * 2).min(SPACES.len())]
}

/// 出错后不再碰卡，只保持心跳
fn idle(delay: &Delay) -> ! {
    loop {
        delay.delay_millis(1000);
    }
}

#[esp_hal::main]
fn main() -> ! {
    rtt_init_defmt!();
    let peripherals = esp_hal::init(esp_hal::Config::default());
    let delay = Delay::new();

    // 先用软 SPI 发一条 CMD0：成功说明接线与供电没问题，失败说明问题在硬件侧
    let mut lines = diagnose::Lines::new(
        Flex::new(peripherals.GPIO20),
        Flex::new(peripherals.GPIO21),
        Flex::new(peripherals.GPIO22),
        Flex::new(peripherals.GPIO23),
    );
    let levels = lines.levels();
    info!(
        "line levels sck={} mosi={} miso={} cs={}",
        levels[0], levels[1], levels[2], levels[3]
    );
    let response = lines.cmd0(&delay);
    info!(
        "bitbang cmd0: response=0x{:02x} miso_idle={}",
        response,
        lines.miso_high()
    );
    let diagnose::Lines {
        sck,
        mosi,
        miso,
        cs,
    } = lines;

    let spi = Spi::new(
        peripherals.SPI2,
        SpiConfig::default().with_frequency(Rate::from_khz(INIT_KHZ)),
    )
    .expect("spi init failed")
    .with_sck(sck)
    .with_mosi(mosi)
    .with_miso(miso);
    let bus = RefCell::new(spi);
    bus.borrow_mut()
        .write(&[0xFF; WARMUP_BYTES])
        .expect("sd warmup clocks failed");

    let device = RefCellDevice::new(&bus, cs, delay).expect("sd spi device init failed");
    let card = SdCard::new(device, delay);
    let blocks = match card.num_blocks() {
        Ok(count) => count.0,
        Err(error) => {
            warn!("sd card init failed: {}", error);
            idle(&delay)
        }
    };
    info!("sd card: {} blocks", blocks);

    bus.borrow_mut()
        .apply_config(&SpiConfig::default().with_frequency(Rate::from_mhz(WORK_MHZ)))
        .expect("spi clock switch failed");

    let mut formatted = false;
    let geometry = match fat32::read(&card) {
        // 裸卷（没有 MBR 分区表）embedded-sdmmc 挂不上，按需要格式化处理
        Ok(geometry) if geometry.is_fat32() && geometry.start_lba != 0 => {
            info!("existing fat32 volume");
            geometry
        }
        other => {
            match &other {
                Ok(geometry) => warn!(
                    "volume is not fat32 (sectors_per_cluster={} fat_sectors={})",
                    geometry.sectors_per_cluster, geometry.fat_sectors
                ),
                Err(reason) => warn!("no usable boot sector ({})", reason),
            }
            warn!("formatting card, all data will be lost");
            let planned = match fat32::plan(u64::from(blocks) * 512) {
                Ok(planned) => planned,
                Err(reason) => {
                    warn!("cannot format: {}", reason);
                    idle(&delay)
                }
            };
            if let Err(reason) = fat32::format(&card, &planned, &mut |_, _| {}) {
                warn!("format failed: {}", reason);
                idle(&delay)
            }
            formatted = true;
            fat32::read(&card).expect("formatted volume is not readable")
        }
    };
    info!(
        "filesystem: {} bytes total ({} clusters of {} bytes)",
        geometry.total_bytes(),
        geometry.clusters(),
        geometry.cluster_bytes()
    );

    let manager = VolumeManager::new(card, ZeroClock);
    let volume = manager
        .open_volume(VolumeIdx(0))
        .expect("open volume failed");
    let root = volume.open_root_dir().expect("open root dir failed");
    if formatted {
        create_test_tree(&root);
    }
    info!("listing:");
    list(&root, 0);
    let _ = root.close();
    info!("done");
    idle(&delay)
}
