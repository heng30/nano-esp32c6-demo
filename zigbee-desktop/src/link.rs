//! 与板子的 UART0（板载 CH343）链路：长度前缀的 802.15.4 MAC 帧 / 信道通知。
//!
//! 帧格式与 `ssd1306-oled-spi-kkui-zigbee/src/link.rs` 必须一致：
//! `[0xA5, kind, len, payload... ]`，`kind` 0 = MAC 帧（两边都有），1 = 信道通知（只板子发）。

use std::io::{Read, Write};

use serialport::SerialPort;

/// 帧头。
pub const SOF: u8 = 0xA5;
/// 载荷是 802.15.4 MAC 帧（不带 FCS）。
pub const KIND_FRAME: u8 = 0;
/// 载荷是 1 字节信道号：协调器换信道时下发，虚拟媒介跟着改。
pub const KIND_CHANNEL: u8 = 1;
/// 帧头长度。
pub const HEADER: usize = 3;
/// 最大载荷：802.15.4 的 aMaxPHYPacketSize。
pub const MAX_PAYLOAD: usize = 125;

/// 串口链路。
pub struct Link {
    /// 板子的 CH343 口（UART0）。
    port: Box<dyn SerialPort>,
    /// 尚未解析完的字节。
    rx: Vec<u8>,
    /// 最近一次收到的信道通知。
    channel: Option<u8>,
}

impl Link {
    /// 打开串口；波特率必须与固件的 `UART_BAUD` 一致（UART 不是摆设）。
    pub fn open(path: &str, baud: u32) -> std::io::Result<Self> {
        let port = serialport::new(path, baud)
            .timeout(std::time::Duration::from_millis(5))
            .open()?;
        Ok(Self {
            port,
            rx: Vec::new(),
            channel: None,
        })
    }

    /// 把一个 MAC 帧发给板子。
    pub fn send_frame(&mut self, frame: &[u8]) {
        self.send(KIND_FRAME, frame);
    }

    /// 取走板子下发的信道变更。
    pub fn take_channel(&mut self) -> Option<u8> {
        self.fill();
        self.channel.take()
    }

    /// 取一帧发往虚拟节点的 MAC 帧。
    pub fn take_frame(&mut self, out: &mut [u8]) -> Option<usize> {
        self.fill();
        loop {
            match decode(&mut self.rx, out) {
                Some((KIND_FRAME, len)) => return Some(len),
                Some((KIND_CHANNEL, 1)) => self.channel = Some(out[0]),
                Some(_) => {}
                None => return None,
            }
        }
    }

    fn send(&mut self, kind: u8, payload: &[u8]) {
        let mut buf = [0u8; HEADER + MAX_PAYLOAD];
        buf[0] = SOF;
        buf[1] = kind;
        buf[2] = payload.len() as u8;
        buf[HEADER..HEADER + payload.len()].copy_from_slice(payload);
        // 不 flush：serialport 的 flush 是 tcdrain，会把每一帧都同步等到内核缓冲排空。
        let _ = self.port.write_all(&buf[..HEADER + payload.len()]);
    }

    fn fill(&mut self) {
        let mut buf = [0u8; 256];
        if let Ok(n) = self.port.read(&mut buf) {
            self.rx.extend_from_slice(&buf[..n]);
        }
    }
}

/// 从 `rx` 里切出下一个完整条目：`Some((kind, len))`，`out` 里放好载荷。
///
/// 不足一个帧时原样留着等下一批字节；长度字段非法的帧丢掉一个字节重新找帧头。
fn decode(rx: &mut Vec<u8>, out: &mut [u8]) -> Option<(u8, usize)> {
    loop {
        let start = rx.iter().position(|b| *b == SOF)?;
        rx.drain(..start);
        if rx.len() < HEADER {
            return None;
        }
        let kind = rx[1];
        let len = rx[2] as usize;
        if len > MAX_PAYLOAD || out.len() < len {
            rx.drain(..1);
            continue;
        }
        if rx.len() < HEADER + len {
            return None;
        }
        out[..len].copy_from_slice(&rx[HEADER..HEADER + len]);
        rx.drain(..HEADER + len);
        return Some((kind, len));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_frame_with_noise_in_front() {
        let mut rx = vec![0x00, 0xFF, SOF, KIND_FRAME, 3, 1, 2, 3];
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(decode(&mut rx, &mut out), Some((KIND_FRAME, 3)));
        assert_eq!(&out[..3], &[1, 2, 3]);
        assert!(rx.is_empty());
    }

    #[test]
    fn waits_for_the_rest_of_a_split_frame() {
        let mut rx = vec![SOF, KIND_FRAME, 4, 1, 2];
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(decode(&mut rx, &mut out), None);
        rx.extend_from_slice(&[3, 4]);
        assert_eq!(decode(&mut rx, &mut out), Some((KIND_FRAME, 4)));
        assert_eq!(&out[..4], &[1, 2, 3, 4]);
    }

    #[test]
    fn resyncs_after_a_bogus_length() {
        let mut rx = vec![SOF, KIND_FRAME, 200, 0xAA, SOF, KIND_CHANNEL, 1, 15];
        let mut out = [0u8; MAX_PAYLOAD];
        assert_eq!(decode(&mut rx, &mut out), Some((KIND_CHANNEL, 1)));
        assert_eq!(out[0], 15);
    }
}
