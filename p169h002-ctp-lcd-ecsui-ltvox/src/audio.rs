//! MAX98357A I2S 输出：16 kHz 单声道 PCM 复制成左右声道，一次 DMA 播一块、同时合成下一块。

use esp_hal::{
    Blocking,
    dma::DmaTxBuf,
    i2s::master::{I2sTx, I2sTxDmaTransfer},
};

/// ltvox 输出采样率（Hz）。
pub const SAMPLE_RATE: u32 = 16_000;
/// 每个 DMA 块的采样点数（200 点的整数倍，0.1 s）。
pub const BLOCK_SAMPLES: usize = 1600;
/// 每个 DMA 块的字节数：左右声道各 16 bit。
pub const BLOCK_BYTES: usize = BLOCK_SAMPLES * 4;

/// 双缓冲 I2S 播放器。
pub struct Speaker<'d> {
    tx: Option<I2sTx<'d, Blocking>>,
    xfer: Option<I2sTxDmaTransfer<'d, Blocking, DmaTxBuf>>,
    work: Option<DmaTxBuf>,
    other: Option<DmaTxBuf>,
    filled: usize,
}

impl<'d> Speaker<'d> {
    pub fn new(tx: I2sTx<'d, Blocking>, a: DmaTxBuf, b: DmaTxBuf) -> Self {
        Self {
            tx: Some(tx),
            xfer: None,
            work: Some(a),
            other: Some(b),
            filled: 0,
        }
    }

    fn submit(&mut self) {
        if self.filled == 0 {
            return;
        }
        if let Some(x) = self.xfer.take() {
            let (res, tx, old) = x.wait();
            res.expect("i2s dma");
            self.tx = Some(tx);
            self.other = Some(old);
        }
        let mut buf = self.work.take().expect("work dma buffer");
        buf.set_length(self.filled * 4);
        let tx = self.tx.take().expect("i2s tx");
        match tx.write(buf) {
            Ok(tr) => self.xfer = Some(tr),
            Err((_, tx, buf)) => {
                self.tx = Some(tx);
                self.work = Some(buf);
                self.filled = 0;
                return;
            }
        }
        self.work = self.other.take();
        self.filled = 0;
    }

    /// 追加一块单声道 PCM（200 点或其整数倍，满块自动递交）。
    pub fn push(&mut self, pcm: &[i16]) {
        let mut at = 0usize;
        while at < pcm.len() {
            let room = BLOCK_SAMPLES - self.filled;
            let take = (pcm.len() - at).min(room);
            if let Some(buf) = self.work.as_mut() {
                let bytes = buf.as_mut_slice();
                for &s in &pcm[at..at + take] {
                    let off = self.filled * 4;
                    let b = s.to_le_bytes();
                    bytes[off] = b[0];
                    bytes[off + 1] = b[1];
                    bytes[off + 2] = b[0];
                    bytes[off + 3] = b[1];
                    self.filled += 1;
                }
            }
            at += take;
            if self.filled == BLOCK_SAMPLES {
                self.submit();
            }
        }
    }

    /// 把不足一块的残留送完，并等最后一块 DMA 播完。
    pub fn finish(&mut self) {
        self.submit();
        if let Some(x) = self.xfer.take() {
            let (res, tx, old) = x.wait();
            res.expect("i2s dma");
            self.tx = Some(tx);
            self.other = Some(old);
        }
        // 恢复两块空闲缓冲，下一次播放可直接复用。
        if self.work.is_none() {
            self.work = self.other.take();
        }
    }
}
