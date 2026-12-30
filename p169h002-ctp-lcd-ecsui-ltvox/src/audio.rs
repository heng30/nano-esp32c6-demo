//! MAX98357A I2S 输出：16 kHz 单声道 PCM 复制左右声道，写进 32 KB 环形 DMA 缓冲。

use esp_hal::{
    Blocking,
    dma::{
        BurstConfig, DmaDescriptor, DmaTxBuffer, Owner, Preparation,
        aligned::{DmaAlignedMut, InternalMemory},
    },
    i2s::master::{I2sTx, I2sTxDmaTransfer},
};

/// 输出采样率（Hz）。
pub const SAMPLE_RATE: u32 = 16_000;
/// 环形 DMA 缓冲字节数（左右声道各 16 bit）：32 KB = 0.512 s。
pub const RING_BYTES: usize = 8 * 1024;
/// 环形缓冲可容纳的立体声帧数。
pub const RING_SAMPLES: usize = RING_BYTES / 4;
/// 每个 DMA 描述符搬运的字节数。
const CHUNK_BYTES: usize = 1024;
/// 环形描述符个数。
const CHUNKS: usize = RING_BYTES / CHUNK_BYTES;
/// 写指针相对估算播放头的安全余量（采样点，128 ms）。
pub const RING_SAFETY_SAMPLES: usize = 256;

/// 由多个首尾相接描述符组成的环形发送缓冲。
pub struct LoopRing {
    descriptors: DmaAlignedMut<'static, [DmaDescriptor]>,
    buffer: DmaAlignedMut<'static, [u8]>,
}

impl LoopRing {
    fn new(
        mut descriptors: DmaAlignedMut<'static, [DmaDescriptor]>,
        mut buffer: DmaAlignedMut<'static, [u8]>,
    ) -> Self {
        assert!(descriptors.len() >= CHUNKS && buffer.len() >= RING_BYTES);
        let base = buffer.as_mut_ptr();
        let head = descriptors.as_mut_ptr();
        unsafe {
            for i in 0..CHUNKS {
                let d = &mut *head.add(i);
                d.set_owner(Owner::Dma);
                d.set_suc_eof(false);
                d.set_size(CHUNK_BYTES);
                d.set_length(CHUNK_BYTES);
                d.buffer = base.add(i * CHUNK_BYTES);
                d.next = head.add((i + 1) % CHUNKS);
            }
        }
        Self { descriptors, buffer }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.buffer[..RING_BYTES]
    }
}

unsafe impl DmaTxBuffer for LoopRing {
    type View = Self;
    type Final = Self;

    fn prepare(&mut self) -> Preparation {
        Preparation {
            start: self.descriptors.as_mut_ptr(),
            burst_transfer: BurstConfig::DEFAULT,
            check_owner: Some(false),
            auto_write_back: false,
        }
    }

    fn into_view(self) -> Self::View {
        self
    }

    fn from_view(view: Self::View) -> Self::Final {
        view
    }
}

fn static_ring() -> LoopRing {
    static mut BUF: InternalMemory<[u8; RING_BYTES]> = InternalMemory::new([0; RING_BYTES]);
    static mut DESC: InternalMemory<[DmaDescriptor; CHUNKS]> =
        InternalMemory::new([DmaDescriptor::EMPTY; CHUNKS]);
    unsafe {
        let buf = &mut *core::ptr::addr_of_mut!(BUF);
        let desc = &mut *core::ptr::addr_of_mut!(DESC);
        let buf: DmaAlignedMut<'static, [u8]> = buf.get_mut().unsize();
        let desc: DmaAlignedMut<'static, [DmaDescriptor]> = desc.get_mut().unsize();
        LoopRing::new(desc, buf)
    }
}

/// 环形 DMA 播放器：整段只听 `write` 一次，之后往环里补数据。
pub struct Speaker<'d> {
    tx: Option<I2sTx<'d, Blocking>>,
    ring: Option<LoopRing>,
    xfer: Option<I2sTxDmaTransfer<'d, Blocking, LoopRing>>,
}

impl<'d> Speaker<'d> {
    pub fn new(tx: I2sTx<'d, Blocking>) -> Self {
        Self {
            tx: Some(tx),
            ring: Some(static_ring()),
            xfer: None,
        }
    }

    /// 写单声道 PCM 到环形缓冲的绝对采样位置，左右声道复制。
    pub fn write_pcm(&mut self, abs_start: usize, pcm: &[i16]) {
        let bytes = self.buffer_mut();
        for (i, &s) in pcm.iter().enumerate() {
            let off = ((abs_start + i) % RING_SAMPLES) * 4;
            let b = s.to_le_bytes();
            bytes[off] = b[0];
            bytes[off + 1] = b[1];
            bytes[off + 2] = b[0];
            bytes[off + 3] = b[1];
        }
    }

    /// 把从 `abs_start` 开始的 `count` 个采样点写成静音。
    pub fn write_silence(&mut self, abs_start: usize, count: usize) {
        let bytes = self.buffer_mut();
        for i in 0..count {
            let off = ((abs_start + i) % RING_SAMPLES) * 4;
            bytes[off..off + 4].fill(0);
        }
    }

    pub fn start(&mut self) {
        let tx = self.tx.take().expect("i2s tx");
        let ring = self.ring.take().expect("loop ring");
        match tx.write(ring) {
            Ok(tr) => self.xfer = Some(tr),
            Err((_, tx, ring)) => {
                self.tx = Some(tx);
                self.ring = Some(ring);
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(tr) = self.xfer.take() {
            let (tx, ring) = tr.stop();
            self.tx = Some(tx);
            self.ring = Some(ring);
        }
    }

    fn buffer_mut(&mut self) -> &mut [u8] {
        if let Some(tr) = self.xfer.as_mut() {
            tr.bytes_mut()
        } else {
            self.ring.as_mut().expect("loop ring").bytes_mut()
        }
    }
}
