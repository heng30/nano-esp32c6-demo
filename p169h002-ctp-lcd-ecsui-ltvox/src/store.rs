//! 板端推理产出的 PCM 以 IMA ADPCM 形式写入 flash 原始区，播放时流式解码。

use alloc::vec;
use alloc::vec::Vec;

use esp_storage::FlashStorage;

/// 音频缓存使用的 flash 绝对偏移（16 MB flash 末尾留 4 MB，避开 app 镜像）。
pub const AUDIO_FLASH_OFFSET: u32 = 0xC0_0000;
/// flash 扇区大小。
const SECTOR: usize = 4096;
/// 播放读取 flash 的块大小。
const READ_CHUNK: usize = 256;

const STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
const INDEX_ADJ: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];

fn update(nibble: u8, pred: i32, index: i32) -> (i32, i32) {
    let step = STEP[index as usize];
    let mut delta = step >> 3;
    if nibble & 4 != 0 {
        delta += step;
    }
    if nibble & 2 != 0 {
        delta += step >> 1;
    }
    if nibble & 1 != 0 {
        delta += step >> 2;
    }
    let pred = if nibble & 8 != 0 { pred - delta } else { pred + delta };
    let pred = pred.clamp(-32768, 32767);
    let index = (index + INDEX_ADJ[nibble as usize]).clamp(0, 88);
    (pred, index)
}

/// 推理阶段的 ADPCM 写入器：按扇区擦写 flash。
pub struct Writer {
    sector: Vec<u32>,
    len: usize,
    addr: u32,
    pred: i32,
    index: i32,
    pending: u8,
    has_pending: bool,
    /// 已产出的 PCM 采样点数。
    pub samples: u32,
}

impl Writer {
    pub fn new() -> Self {
        Self {
            sector: vec![0u32; SECTOR / 4],
            len: 0,
            addr: AUDIO_FLASH_OFFSET,
            pred: 0,
            index: 0,
            pending: 0,
            has_pending: false,
            samples: 0,
        }
    }

    fn encode(&mut self, sample: i16) -> u8 {
        let step = STEP[self.index as usize];
        let diff = i32::from(sample) - self.pred;
        let mut nibble = 0u8;
        let mut delta = if diff < 0 {
            nibble |= 8;
            -diff
        } else {
            diff
        };
        if delta >= step {
            nibble |= 4;
            delta -= step;
        }
        if delta >= step >> 1 {
            nibble |= 2;
            delta -= step >> 1;
        }
        if delta >= step >> 2 {
            nibble |= 1;
        }
        let (p, i) = update(nibble, self.pred, self.index);
        self.pred = p;
        self.index = i;
        nibble
    }

    fn sector_bytes(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.sector.as_mut_ptr().cast::<u8>(), SECTOR) }
    }

    fn flush_sector(&mut self, flash: &mut FlashStorage<'static>, fill: bool) -> Result<(), ()> {
        let len = self.len;
        let addr = self.addr;
        let bytes = self.sector_bytes();
        if fill {
            bytes[len..].fill(0xFF);
        }
        flash.erase(addr, addr + SECTOR as u32).map_err(|_| ())?;
        flash.write_nor(addr, bytes).map_err(|_| ())?;
        self.addr += SECTOR as u32;
        self.len = 0;
        Ok(())
    }

    fn put_byte(&mut self, flash: &mut FlashStorage<'static>, b: u8) -> Result<(), ()> {
        let at = self.len;
        self.sector_bytes()[at] = b;
        self.len += 1;
        if self.len == SECTOR {
            self.flush_sector(flash, false)?;
        }
        Ok(())
    }

    /// 写入一段 PCM，并把对应的 ADPCM 字节攒进扇区缓冲。
    pub fn push(
        &mut self,
        flash: &mut FlashStorage<'static>,
        pcm: &[i16],
    ) -> Result<(), ()> {
        for &sample in pcm {
            let nibble = self.encode(sample);
            self.samples = self.samples.wrapping_add(1);
            if self.has_pending {
                let byte = self.pending | (nibble << 4);
                self.has_pending = false;
                self.put_byte(flash, byte)?;
            } else {
                self.pending = nibble;
                self.has_pending = true;
            }
        }
        Ok(())
    }

    /// 收尾：补最后一个半字节并把残留扇区写进 flash。
    pub fn finish(&mut self, flash: &mut FlashStorage<'static>) -> Result<(), ()> {
        if self.has_pending {
            let byte = self.pending;
            self.has_pending = false;
            self.put_byte(flash, byte)?;
        }
        if self.len > 0 {
            self.flush_sector(flash, true)?;
        }
        Ok(())
    }
}

/// 播放阶段从 flash 流式读 ADPCM 并解码。
pub struct Reader<'a> {
    flash: &'a mut FlashStorage<'static>,
    next_addr: u32,
    buf: [u32; READ_CHUNK / 4],
    buf_len: usize,
    buf_pos: usize,
    pred: i32,
    index: i32,
    remaining: u32,
    cur_byte: u8,
    high: bool,
}

impl<'a> Reader<'a> {
    pub fn new(flash: &'a mut FlashStorage<'static>, samples: u32) -> Self {
        Self {
            flash,
            next_addr: AUDIO_FLASH_OFFSET,
            buf: [0; READ_CHUNK / 4],
            buf_len: 0,
            buf_pos: 0,
            pred: 0,
            index: 0,
            remaining: samples,
            cur_byte: 0,
            high: false,
        }
    }

    fn next_byte(&mut self) -> u8 {
        if self.buf_pos >= self.buf_len {
            let bytes = unsafe {
                core::slice::from_raw_parts_mut(self.buf.as_mut_ptr().cast::<u8>(), READ_CHUNK)
            };
            if self.flash.read_nor(self.next_addr, bytes).is_err() {
                self.buf_len = 0;
                self.buf_pos = 0;
                return 0xFF;
            }
            self.next_addr += READ_CHUNK as u32;
            self.buf_len = READ_CHUNK;
            self.buf_pos = 0;
        }
        let b = self.buf[self.buf_pos / 4].to_le_bytes()[self.buf_pos % 4];
        self.buf_pos += 1;
        b
    }

    /// 解出最多 `out.len()` 个采样点，返回实际写入数量。
    pub fn decode(&mut self, out: &mut [i16]) -> usize {
        let n = out.len().min(self.remaining as usize);
        for slot in &mut out[..n] {
            let nibble = if !self.high {
                self.cur_byte = self.next_byte();
                self.high = true;
                self.cur_byte & 0x0F
            } else {
                self.high = false;
                self.cur_byte >> 4
            };
            let (p, i) = update(nibble, self.pred, self.index);
            self.pred = p;
            self.index = i;
            *slot = p as i16;
        }
        self.remaining -= n as u32;
        n
    }
}
