//! UART0（板载 CH343）上的分帧：`[0xA5, kind, len, payload...]`。
//!
//! 帧格式与宿主机 [`zigbee-desktop`](../../zigbee-desktop) 的 `src/link.rs` 必须一致：
//! `kind` 0 = 802.15.4 MAC 帧（不带 FCS），1 = 信道上调（只板子发）。
//!
//! 走 CH343（UART0 = GPIO16/17）而不是原生 USB CDC：CDC 与 RTT 共用 `USB_SERIAL_JTAG`，
//! 一初始化就把探针踢下线、日志全丢；UART0 两边互不影响。

use esp_hal::{Blocking, uart::Uart};

/// 帧头。
pub const SOF: u8 = 0xA5;
/// 载荷是 MAC 帧。
pub const KIND_FRAME: u8 = 0;
/// 载荷是信道号。
pub const KIND_CHANNEL: u8 = 1;
/// 帧头长度。
pub const HEADER: usize = 3;
/// 最大载荷：aMaxPHYPacketSize。
pub const MAX_PAYLOAD: usize = 125;
/// 待解析缓冲：装得下两帧。
const RX_CAP: usize = 256;

/// 串口链路。
pub struct Link<'d> {
    /// UART0（CH343）。
    uart: Uart<'d, Blocking>,
    /// 尚未解析完的字节。
    buf: heapless::Vec<u8, RX_CAP>,
}

impl<'d> Link<'d> {
    /// 接管 UART0。
    pub fn new(uart: Uart<'d, Blocking>) -> Self {
        Self {
            uart,
            buf: heapless::Vec::new(),
        }
    }

    /// 发一个 MAC 帧给上位机。
    pub fn send_frame(&mut self, frame: &[u8]) {
        self.send(KIND_FRAME, frame);
    }

    /// 告知上位机协调器换了信道（虚拟媒介要跟着改，否则帧全被丢掉）。
    pub fn send_channel(&mut self, channel: u8) {
        self.send(KIND_CHANNEL, &[channel]);
    }

    /// 取一帧上位机发来的 MAC 帧；非阻塞。
    pub fn take_frame(&mut self, out: &mut [u8]) -> Option<usize> {
        self.fill();
        loop {
            let start = self.buf.iter().position(|b| *b == SOF)?;
            if start > 0 {
                self.buf.drain(..start);
            }
            if self.buf.len() < HEADER {
                return None;
            }
            let kind = self.buf[1];
            let len = self.buf[2] as usize;
            if len > MAX_PAYLOAD {
                self.buf.drain(..1);
                continue;
            }
            if self.buf.len() < HEADER + len {
                return None;
            }
            if kind == KIND_FRAME {
                out[..len].copy_from_slice(&self.buf[HEADER..HEADER + len]);
                self.buf.drain(..HEADER + len);
                return Some(len);
            }
            self.buf.drain(..HEADER + len);
        }
    }

    fn send(&mut self, kind: u8, payload: &[u8]) {
        let mut buf = [0u8; HEADER + MAX_PAYLOAD];
        buf[0] = SOF;
        buf[1] = kind;
        buf[2] = payload.len() as u8;
        buf[HEADER..HEADER + payload.len()].copy_from_slice(payload);
        let mut written = 0;
        while written < HEADER + payload.len() {
            match self.uart.write(&buf[written..HEADER + payload.len()]) {
                Ok(0) | Err(_) => return,
                Ok(n) => written += n,
            }
        }
    }

    fn fill(&mut self) {
        let mut chunk = [0u8; 64];
        while self.uart.read_ready() {
            match self.uart.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => {
                    for byte in &chunk[..n] {
                        if self.buf.push(*byte).is_err() {
                            self.buf.clear();
                        }
                    }
                }
            }
        }
    }
}
