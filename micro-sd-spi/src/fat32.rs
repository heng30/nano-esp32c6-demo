//! FAT32 卷的识别与格式化。embedded-sdmmc 只做挂载后的读写，没有格式化，
//! 所以这里补两件事：判断当前卷是不是 FAT32、写一个 MBR + 空 FAT32 分区。

use embedded_sdmmc::{Block, BlockDevice, BlockIdx};

/// 逻辑扇区固定 512 字节（embedded-sdmmc 的块就是扇区）
const SECTOR_BYTES: u32 = 512;
/// 分区起始扇区：1 MiB 对齐，PC 与相机都认
const PARTITION_START: u32 = 2048;
/// MBR 分区项里的「FAT32 LBA」类型
const PARTITION_TYPE_FAT32_LBA: u8 = 0x0C;
/// 分区表第一项在 MBR 里的偏移
const PARTITION_ENTRY: usize = 446;
/// 保留扇区数：引导扇区 + FSInfo + 备份区
const RESERVED_SECTORS: u32 = 32;
/// FAT 副本数
const NUM_FATS: u32 = 2;
/// 根目录固定从 2 号簇开始
const ROOT_CLUSTER: u32 = 2;
/// FAT32 最少簇数，低于它会被当成 FAT12/16
const MIN_CLUSTERS: u32 = 65_525;
/// 簇数上限：再多写一遍 FAT 表的等待时间就不可接受了
const MAX_CLUSTERS: u32 = 1 << 20;
/// 一次写多少个扇区（8 KiB 缓冲）
const CHUNK_BLOCKS: usize = 16;
/// 每写这么多扇区（32 KiB）回调一次进度：再稀就看出卡顿了
const PROGRESS_BLOCKS: u32 = 64;
/// 卷标（11 字节，空格填充）
const LABEL: &[u8; 11] = b"MICROSD    ";

/// 卷几何参数
#[derive(Clone, Copy)]
pub struct Geometry {
    /// 分区（卷）起始块
    pub start_lba: u32,
    /// 每簇扇区数
    pub sectors_per_cluster: u32,
    /// 每个 FAT 占的扇区数；0 表示当前卷不是 FAT32
    pub fat_sectors: u32,
    /// 卷内总扇区数
    pub total_sectors: u32,
}

impl Geometry {
    /// 数据区相对分区起点的扇区偏移
    fn data_start(&self) -> u32 {
        RESERVED_SECTORS + NUM_FATS * self.fat_sectors
    }

    /// 卷内簇数
    pub fn clusters(&self) -> u32 {
        (self.total_sectors - self.data_start()) / self.sectors_per_cluster
    }

    /// 每簇字节数
    pub fn cluster_bytes(&self) -> u32 {
        self.sectors_per_cluster * SECTOR_BYTES
    }

    /// 数据区总字节数（文件系统大小）
    pub fn total_bytes(&self) -> u64 {
        u64::from(self.clusters()) * u64::from(self.cluster_bytes())
    }

    /// 引导扇区里是不是 FAT32
    pub fn is_fat32(&self) -> bool {
        self.fat_sectors != 0
    }
}

/// 引导扇区特征：跳转指令 + 0x55AA 结尾
fn is_boot_sector(bytes: &[u8]) -> bool {
    (bytes[0] == 0xEB || bytes[0] == 0xE9) && bytes[510] == 0x55 && bytes[511] == 0xAA
}

/// MBR 里第一个 FAT 分区的起始扇区
fn fat_partition(mbr: &[u8]) -> Option<u32> {
    (0..4).find_map(|index| {
        let at = PARTITION_ENTRY + index * 16;
        match mbr[at + 4] {
            0x0B | 0x0C | 0x04 | 0x06 | 0x0E => Some(u32::from_le_bytes([
                mbr[at + 8],
                mbr[at + 9],
                mbr[at + 10],
                mbr[at + 11],
            ])),
            _ => None,
        }
    })
}

/// 读引导扇区判断卷类型（裸卷与 MBR 分区都认；FAT16/12 会给出 `fat_sectors = 0`）
pub fn read<D: BlockDevice>(card: &D) -> Result<Geometry, &'static str> {
    let mut block = Block::new();
    card.read(core::slice::from_mut(&mut block), BlockIdx(0))
        .map_err(|_| "read block 0 failed")?;

    let mut start_lba = 0;
    if !is_boot_sector(&block.contents) {
        start_lba = fat_partition(&block.contents).ok_or("mbr holds no fat partition")?;
        card.read(core::slice::from_mut(&mut block), BlockIdx(start_lba))
            .map_err(|_| "read partition boot sector failed")?;
        if !is_boot_sector(&block.contents) {
            return Err("partition holds no fat boot sector");
        }
    }

    let b = &block.contents;
    if u16::from_le_bytes([b[11], b[12]]) != SECTOR_BYTES as u16 || b[13] == 0 {
        return Err("unsupported sector or cluster size");
    }
    let total16 = u32::from(u16::from_le_bytes([b[19], b[20]]));
    let fat16 = u32::from(u16::from_le_bytes([b[22], b[23]]));
    Ok(Geometry {
        start_lba,
        sectors_per_cluster: u32::from(b[13]),
        fat_sectors: match fat16 {
            0 => u32::from_le_bytes([b[36], b[37], b[38], b[39]]),
            _ => 0,
        },
        total_sectors: match total16 {
            0 => u32::from_le_bytes([b[32], b[33], b[34], b[35]]),
            total => total,
        },
    })
}

/// 按卡容量规划一份 FAT32 布局：簇尽量小，但不能小到让 FAT 表写太久
pub fn plan(num_bytes: u64) -> Result<Geometry, &'static str> {
    let total = u32::try_from(num_bytes / u64::from(SECTOR_BYTES)).map_err(|_| "card too large")?;
    let partition = total.checked_sub(PARTITION_START).ok_or("card too small")?;
    let mut last = None;
    // 512 B ~ 32 KiB 簇（FAT32 的簇上限就是 32 KiB）
    for shift in 0..=6 {
        let geometry = layout(partition, 1 << shift)?;
        if geometry.clusters() < MIN_CLUSTERS {
            return Err("card too small for fat32");
        }
        last = Some(geometry);
        if geometry.clusters() <= MAX_CLUSTERS {
            return Ok(geometry);
        }
    }
    // 超大卡：32 KiB 簇也压不到上限，认了，只是格式化慢一点
    last.ok_or("card too small for fat32")
}

/// 固定每簇扇区数，解出 FAT 长度与簇数（FAT 长度影响簇数，迭代几次收敛）
fn layout(partition_sectors: u32, sectors_per_cluster: u32) -> Result<Geometry, &'static str> {
    let mut fat_sectors = 1;
    for _ in 0..4 {
        let usable = partition_sectors
            .checked_sub(RESERVED_SECTORS + NUM_FATS * fat_sectors)
            .ok_or("card too small")?;
        let clusters = usable / sectors_per_cluster;
        let needed = (clusters + 2).div_ceil(SECTOR_BYTES / 4);
        if needed == fat_sectors {
            break;
        }
        fat_sectors = needed;
    }
    Ok(Geometry {
        start_lba: PARTITION_START,
        sectors_per_cluster,
        fat_sectors,
        total_sectors: partition_sectors,
    })
}

/// 写一个 MBR + 空 FAT32 分区（引导扇区、FSInfo、两份 FAT、清空的根目录）
///
/// `progress` 在每写完一批扇区后回调一次（已完成、总数），给上层刷提示用。
pub fn format<D: BlockDevice>(
    card: &D,
    geometry: &Geometry,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<(), &'static str> {
    let base = geometry.start_lba;
    let clusters = geometry.clusters();

    let mut mbr = Block::new();
    mbr.contents[PARTITION_ENTRY + 4] = PARTITION_TYPE_FAT32_LBA;
    mbr.contents[PARTITION_ENTRY + 8..PARTITION_ENTRY + 12].copy_from_slice(&base.to_le_bytes());
    mbr.contents[PARTITION_ENTRY + 12..PARTITION_ENTRY + 16]
        .copy_from_slice(&geometry.total_sectors.to_le_bytes());
    mbr.contents[510] = 0x55;
    mbr.contents[511] = 0xAA;
    card.write(core::slice::from_ref(&mbr), BlockIdx(0))
        .map_err(|_| "write mbr failed")?;

    let total = RESERVED_SECTORS + NUM_FATS * geometry.fat_sectors + geometry.sectors_per_cluster;
    let mut done = 0;

    // 分区内保留区先整片清零，再写引导扇区与 FSInfo（含备份副本）
    write_zeros(card, base, RESERVED_SECTORS, &mut done, total, progress)?;
    let boot = boot_sector(geometry);
    let fsinfo = fsinfo_sector(clusters);
    for offset in [0, 6] {
        card.write(core::slice::from_ref(&boot), BlockIdx(base + offset))
            .map_err(|_| "write boot sector failed")?;
    }
    for offset in [1, 7] {
        card.write(core::slice::from_ref(&fsinfo), BlockIdx(base + offset))
            .map_err(|_| "write fsinfo failed")?;
    }

    // 两份 FAT：首扇区写表头，其余清零
    let mut head = Block::new();
    head.contents[0..4].copy_from_slice(&0x0FFF_FFF8u32.to_le_bytes());
    head.contents[4..8].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
    for copy in 0..NUM_FATS {
        let start = base + RESERVED_SECTORS + copy * geometry.fat_sectors;
        card.write(core::slice::from_ref(&head), BlockIdx(start))
            .map_err(|_| "write fat failed")?;
        write_zeros(
            card,
            start + 1,
            geometry.fat_sectors - 1,
            &mut done,
            total,
            progress,
        )?;
    }

    // 根目录簇清零，否则首次挂载会读到上一手残留的目录项
    let root = base + geometry.data_start() + (ROOT_CLUSTER - 2) * geometry.sectors_per_cluster;
    write_zeros(
        card,
        root,
        geometry.sectors_per_cluster,
        &mut done,
        total,
        progress,
    )
}

/// 从 `start` 起清零 `count` 个扇区；每攒够一批扇区回调一次进度
fn write_zeros<D: BlockDevice>(
    card: &D,
    mut start: u32,
    mut count: u32,
    done: &mut u32,
    total: u32,
    progress: &mut dyn FnMut(u32, u32),
) -> Result<(), &'static str> {
    let zeros: [Block; CHUNK_BLOCKS] = core::array::from_fn(|_| Block::new());
    while count > 0 {
        let n = count.min(CHUNK_BLOCKS as u32);
        card.write(&zeros[..n as usize], BlockIdx(start))
            .map_err(|_| "write zeros failed")?;
        start += n;
        count -= n;
        *done += n;
        if *done % PROGRESS_BLOCKS < n {
            progress(*done, total);
        }
    }
    Ok(())
}

/// FAT32 引导扇区（同时用作 6 号扇区的备份）
fn boot_sector(geo: &Geometry) -> Block {
    let mut block = Block::new();
    let b = &mut block.contents;
    b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
    b[3..11].copy_from_slice(b"MSWIN4.1");
    b[11..13].copy_from_slice(&(SECTOR_BYTES as u16).to_le_bytes());
    b[13] = geo.sectors_per_cluster as u8;
    b[14..16].copy_from_slice(&(RESERVED_SECTORS as u16).to_le_bytes());
    b[16] = NUM_FATS as u8;
    // 根目录项数与 FAT 长度都走 32 位字段，16 位版本留 0
    b[17..19].copy_from_slice(&0u16.to_le_bytes());
    b[19..21].copy_from_slice(&0u16.to_le_bytes());
    b[21] = 0xF8;
    b[22..24].copy_from_slice(&0u16.to_le_bytes());
    // 每道扇区数与磁头数只给 CHS 用，填标准值
    b[24..26].copy_from_slice(&63u16.to_le_bytes());
    b[26..28].copy_from_slice(&255u16.to_le_bytes());
    b[28..32].copy_from_slice(&0u32.to_le_bytes());
    b[32..36].copy_from_slice(&geo.total_sectors.to_le_bytes());
    b[36..40].copy_from_slice(&geo.fat_sectors.to_le_bytes());
    b[40..42].copy_from_slice(&0u16.to_le_bytes());
    b[42..44].copy_from_slice(&0u16.to_le_bytes());
    b[44..48].copy_from_slice(&ROOT_CLUSTER.to_le_bytes());
    b[48..50].copy_from_slice(&1u16.to_le_bytes());
    b[50..52].copy_from_slice(&6u16.to_le_bytes());
    b[64] = 0x80;
    b[66] = 0x29;
    b[67..71].copy_from_slice(&0x2026_0601u32.to_le_bytes());
    b[71..82].copy_from_slice(LABEL);
    b[82..90].copy_from_slice(b"FAT32   ");
    b[510] = 0x55;
    b[511] = 0xAA;
    block
}

/// FSInfo 扇区（同时用作 7 号扇区的备份）
fn fsinfo_sector(clusters: u32) -> Block {
    let mut block = Block::new();
    let b = &mut block.contents;
    b[0..4].copy_from_slice(&0x4161_5252u32.to_le_bytes());
    b[484..488].copy_from_slice(&0x6141_7272u32.to_le_bytes());
    b[488..492].copy_from_slice(&(clusters - 1).to_le_bytes());
    b[492..496].copy_from_slice(&(ROOT_CLUSTER + 1).to_le_bytes());
    b[510] = 0x55;
    b[511] = 0xAA;
    block
}
