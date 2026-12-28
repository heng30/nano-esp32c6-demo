//! 固件 OTA：把 HTTP 上传的镜像流式写入另一 OTA 槽并在校验后切换启动分区。

use defmt::{info, warn};

use crate::storage;

/// 4KB flash 扇区大小。
const SECTOR: u32 = 4096;
/// 最小合法 ESP app 镜像长度（头 24 字节 + 校验/哈希）。
const MIN_IMAGE: u32 = 32;
/// ESP app 镜像魔数。
const IMAGE_MAGIC: u8 = 0xE9;

/// 目标 OTA 槽。
#[derive(Clone, Copy)]
pub struct OtaTarget {
    /// 槽在整片 flash 的字节偏移。
    pub offset: u32,
    /// 槽字节容量。
    pub size: u32,
}

/// 固件上传写入器。
pub struct OtaWriter {
    target: OtaTarget,
    written: u32,
    first_byte: Option<u8>,
}

/// 计算下一 OTA 槽并返回其地址范围。
pub fn prepare() -> Result<OtaTarget, &'static str> {
    use esp_bootloader_esp_idf::{
        ota_updater::OtaUpdater,
        partitions::{AppPartitionSubType, PARTITION_TABLE_MAX_LEN, read_partition_table},
    };

    let result = storage::with_flash(|flash| {
        let mut buf = [0u8; PARTITION_TABLE_MAX_LEN];
        let selected = {
            let mut updater = OtaUpdater::new(flash, &mut buf).map_err(|_| "no ota slots")?;
            updater
                .selected_partition()
                .map_err(|_| "no ota selection")?
        };
        let (next, label) = match selected {
            AppPartitionSubType::Ota0 => (AppPartitionSubType::Ota1, "ota_1"),
            AppPartitionSubType::Ota1 => (AppPartitionSubType::Ota0, "ota_0"),
            _ => (AppPartitionSubType::Ota0, "ota_0"),
        };
        let table =
            read_partition_table(flash, &mut buf).map_err(|_| "partition table read failed")?;
        for entry in table.iter() {
            if entry.label_as_str() == label
                && entry.partition_type()
                    == esp_bootloader_esp_idf::partitions::PartitionType::App(next)
            {
                return Ok(OtaTarget {
                    offset: entry.offset(),
                    size: entry.len(),
                });
            }
        }
        Err("ota partition missing")
    });
    match result {
        Some(Ok(target)) => {
            info!(
                "ota: target {:#x} ({} KB)",
                target.offset,
                target.size / 1024
            );
            Ok(target)
        }
        Some(Err(error)) => Err(error),
        None => Err("flash not initialized"),
    }
}

impl OtaWriter {
    /// 开始一次固件上传。
    pub fn start() -> Result<Self, &'static str> {
        let target = prepare()?;
        Ok(Self {
            target,
            written: 0,
            first_byte: None,
        })
    }

    /// 顺序写入一段固件字节；按需擦除扇区。
    pub fn write(&mut self, data: &[u8]) -> Result<(), &'static str> {
        if data.is_empty() {
            return Ok(());
        }
        if self.first_byte.is_none() {
            self.first_byte = Some(data[0]);
        }
        if u64::from(self.written) + data.len() as u64 > u64::from(self.target.size) {
            return Err("image too large");
        }
        let mut pos = 0usize;
        while pos < data.len() {
            let addr = self.target.offset + self.written + pos as u32;
            let sector_start = addr & !(SECTOR - 1);
            let sector_end = sector_start + SECTOR;
            if addr == sector_start {
                storage::flash_erase(sector_start, sector_end).map_err(|_| "flash erase failed")?;
            }
            let take = (data.len() - pos).min((sector_end - addr) as usize);
            storage::flash_write(addr, &data[pos..pos + take]).map_err(|_| "flash write failed")?;
            pos += take;
        }
        self.written += data.len() as u32;
        Ok(())
    }

    /// 校验并激活槽位；返回写入字节数。
    pub fn finish(self) -> Result<u32, &'static str> {
        if self.written < MIN_IMAGE {
            return Err("image too small");
        }
        if self.first_byte != Some(IMAGE_MAGIC) {
            return Err("bad image magic");
        }
        let ok = storage::with_flash(|flash| {
            use esp_bootloader_esp_idf::{
                ota::OtaImageState, ota_updater::OtaUpdater, partitions::PARTITION_TABLE_MAX_LEN,
            };
            let mut buf = [0u8; PARTITION_TABLE_MAX_LEN];
            let mut updater = OtaUpdater::new(flash, &mut buf).map_err(|_| "no ota slots")?;
            updater
                .activate_next_partition()
                .map_err(|_| "activate failed")?;
            updater
                .set_current_ota_state(OtaImageState::New)
                .map_err(|_| "ota state failed")?;
            Ok(())
        });
        match ok {
            Some(Ok(())) => {
                info!("ota: image {} bytes staged", self.written);
                Ok(self.written)
            }
            Some(Err(error)) => {
                warn!("ota: {}", error);
                Err(error)
            }
            None => Err("flash not initialized"),
        }
    }
}
