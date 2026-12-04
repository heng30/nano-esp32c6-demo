//! NEC 红外协议的编解码（标准 NEC，8 位地址 + 8 位命令）。
//!
//! 只算「载波段 / 静默段」的微秒时长：不产生载波、不碰引脚，收发交给硬件。
//! ESP32 上把 [`Pulse`] 塞进 RMT 的 `PulseCode` 就能发，收到的一串电平用
//! [`pulses_from_spans`] 规整后交给 [`decode`]。
//!
//! # 帧格式
//!
//! 引导 9000 µs 载波 + 4500 µs 静默，之后 32 位每位是 560 µs 载波加 560 µs（bit 0）
//! 或 1690 µs（bit 1）静默，最后补一个 560 µs 载波段。载荷是
//! `address / !address / command / !command`，每字节 LSB 在前。
//!
//! # 例子
//!
//! ```ignore
//! let pulses = ir_nec::encode(0x00, 0x45);
//! // 把 pulses 交给 RMT（载波 38 kHz）发出去；收回来时：
//! let count = ir_nec::pulses_from_spans(&spans, &mut buf);
//! match ir_nec::decode(&buf[..count]) {
//!     Some(frame) => { /* frame.address / frame.command */ }
//!     None => { /* 结构不对、校验不对，或这是重复帧 */ }
//! }
//! ```

#![no_std]
#![deny(unsafe_code)]
#![deny(missing_docs)]

/// 载波频率（Hz）：NEC 规定 38 kHz。
///
/// 载波占空比取 1/3（约 8.8 µs 亮 / 17.5 µs 灭）。注意这**不是**功率许可：
/// IR333-A 的 1 A 峰值电流只在脉宽 ≤100 µs、占空比 ≤1% 时允许，38 kHz / 1/3 占空
/// 按连续 100 mA 算，驱动电阻按 GPIO 直推约 20 mA 取。
pub const CARRIER_HZ: u32 = 38_000;
/// 一帧的脉冲对数：引导 + 32 位 + 收尾载波段。
pub const FRAME_PULSES: usize = 34;

/// 引导载波段宽度（µs）。
const LEAD_MARK_US: u16 = 9_000;
/// 引导静默段宽度（µs）。
const LEAD_SPACE_US: u16 = 4_500;
/// 每一位的载波段宽度（µs）。
const BIT_MARK_US: u16 = 560;
/// bit 0 的静默段宽度（µs）。
const ZERO_SPACE_US: u16 = 560;
/// bit 1 的静默段宽度（µs）。
const ONE_SPACE_US: u16 = 1_690;
/// 引导段的容差（百分比）。
const LEAD_TOL: u16 = 20;
/// 数据段的容差（百分比）：遥控器与一体接收头的脉宽离散更大。
const DATA_TOL: u16 = 25;
/// 接收端认定引导的最小载波段宽度（µs）。
const LEAD_MIN_US: u16 = 4_000;
/// 短于这个宽度的反向段当接收头 AGC 漏的毛刺丢掉（µs）。
const GLITCH_MIN_US: u16 = 300;

/// 一对「载波段 + 静默段」的时长，单位微秒；`space_us` 为 0 表示帧尾最后一个载波段。
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Pulse {
    /// 载波段宽度（µs），红外灯亮着。
    pub mark_us: u16,
    /// 静默段宽度（µs），红外灯灭着。
    pub space_us: u16,
}

/// 一帧 NEC 命令。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Frame {
    /// 设备地址（标准 NEC 是 8 位）。
    pub address: u8,
    /// 按键码。
    pub command: u8,
}

/// 采集到的一段电平。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    /// 线上电平是否高于阈值；极性由使用者定，规整时按引导段自行对齐。
    pub high: bool,
    /// 宽度（µs）。
    pub us: u16,
}

/// 把一帧命令编成脉冲对。收尾那个载波段的 `space_us` 是 0。
pub fn encode(address: u8, command: u8) -> [Pulse; FRAME_PULSES] {
    // 每字节 LSB 在前，拼成 u32：bit 0–7 地址、8–15 反码、16–23 命令、24–31 反码。
    let raw = u32::from_le_bytes([address, !address, command, !command]);

    let mut pulses = [Pulse {
        mark_us: LEAD_MARK_US,
        space_us: LEAD_SPACE_US,
    }; FRAME_PULSES];
    for bit in 0..32 {
        pulses[bit + 1] = Pulse {
            mark_us: BIT_MARK_US,
            space_us: if raw & (1 << bit) != 0 {
                ONE_SPACE_US
            } else {
                ZERO_SPACE_US
            },
        };
    }
    // 不发这一段，最后一位的静默就会和帧尾空闲合并成一段，接收端把最后一位读成 1。
    pulses[FRAME_PULSES - 1] = Pulse {
        mark_us: BIT_MARK_US,
        space_us: 0,
    };
    pulses
}

/// 从规整好的脉冲对里解出一帧；结构或反码对不上返回 `None`。
///
/// 重复帧（9000 µs 载波 + 2250 µs 静默，按住键时的重发）也返回 `None`。
/// shortcut: 不认重复帧与扩展 NEC 的 16 位地址，要按遥控器长按逻辑做就得加。
pub fn decode(pulses: &[Pulse]) -> Option<Frame> {
    let leader = pulses.first()?;
    if !within(leader.mark_us, LEAD_MARK_US, LEAD_TOL)
        || !within(leader.space_us, LEAD_SPACE_US, LEAD_TOL)
    {
        return None;
    }

    let mut raw = 0u32;
    for (bit, pulse) in pulses.get(1..)?[..32].iter().enumerate() {
        if !within(pulse.mark_us, BIT_MARK_US, DATA_TOL) {
            return None;
        }
        if within(pulse.space_us, ONE_SPACE_US, DATA_TOL) {
            raw |= 1 << bit;
        } else if !within(pulse.space_us, ZERO_SPACE_US, DATA_TOL) {
            return None;
        }
    }

    let address = raw as u8;
    let command = (raw >> 16) as u8;
    // 反码是 NEC 唯一的校验，对不上就当没收到。
    if (raw >> 8) as u8 != !address || (raw >> 24) as u8 != !command {
        return None;
    }
    Some(Frame { address, command })
}

/// 把「电平 + 宽度」的一串采集规整成载波段 / 静默段配对，返回写入的对数。
///
/// 引导段是最先出现的长段，它的电平就是「有载波」——接收头的输出是反的，
/// 直接按发射码表回解时又是正的，所以极性只能这么认。长段里漏出来的反向毛刺
/// （一体接收头的 AGC 会漏几十到两百微秒）直接丢掉，不并进任何一段。
pub fn pulses_from_spans(spans: &[Span], out: &mut [Pulse]) -> usize {
    match spans.iter().position(|span| span.us >= LEAD_MIN_US) {
        Some(start) => pair_from(spans, start, out),
        None => 0,
    }
}

/// 从一串电平段里解出一帧 NEC，引导段的位置与极性都由自己找。
///
/// 采集不一定从帧首开始（接收端是先挂上、再等遥控器按下去），前面常常有一段
/// 4–12 ms 的空闲段，它比引导段短而已，但足够让「第一段长电平就是载波」的判断翻掉。
/// 所以这里把每个超过引导门限的段都当一次候选起点试解。
pub fn decode_spans(spans: &[Span], out: &mut [Pulse]) -> Option<Frame> {
    let mut cursor = 0;
    while let Some(offset) = spans[cursor..]
        .iter()
        .position(|span| span.us >= LEAD_MIN_US)
    {
        let start = cursor + offset;
        let count = pair_from(spans, start, out);
        if let Some(frame) = decode(&out[..count]) {
            return Some(frame);
        }
        cursor = start + 1;
    }
    None
}

/// 从第 `start` 段开始（认定它是引导载波段）配对，返回写入的对数。
fn pair_from(spans: &[Span], start: usize, out: &mut [Pulse]) -> usize {
    let mark_high = spans[start].high;

    let mut count = 0;
    let mut width = spans[start].us;
    let mut width_is_mark = true;
    let mut half: Option<u16> = None;

    for span in &spans[start + 1..] {
        let is_mark = span.high == mark_high;
        if is_mark == width_is_mark {
            // 同极段被毛刺切开了，接着累加。
            width = width.saturating_add(span.us);
            continue;
        }
        if span.us < GLITCH_MIN_US {
            continue;
        }
        if width_is_mark {
            if half.is_some() {
                break;
            }
            half = Some(width);
        } else {
            let Some(mark) = half.take() else { break };
            if count == out.len() {
                return count;
            }
            out[count] = Pulse {
                mark_us: mark,
                space_us: width,
            };
            count += 1;
        }
        width = span.us;
        width_is_mark = is_mark;
    }

    // 帧尾：要么停在「载波 + 空白段」的后半截，要么连收尾那段载波的空白段都没等到。
    let tail = match (half, width_is_mark) {
        (Some(mark), _) => Some(Pulse {
            mark_us: mark,
            space_us: width,
        }),
        (None, true) => Some(Pulse {
            mark_us: width,
            space_us: 0,
        }),
        (None, false) => None,
    };
    if let Some(pulse) = tail
        && count < out.len()
    {
        out[count] = pulse;
        count += 1;
    }
    count
}

/// `value` 是否落在 `nominal` 的 `pct` 百分比容差里。
fn within(value: u16, nominal: u16, pct: u16) -> bool {
    let tolerance = nominal / 100 * pct;
    value >= nominal.saturating_sub(tolerance) && value <= nominal.saturating_add(tolerance)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 把脉冲对摊成电平段，`inverted` 模拟接收头（有载波时输出低）。
    fn spans_of(pulses: &[Pulse], inverted: bool) -> [Span; 2 * FRAME_PULSES] {
        let mut spans = [Span { high: false, us: 0 }; 2 * FRAME_PULSES];
        let mut len = 0;
        for pulse in pulses {
            spans[len] = Span {
                high: !inverted,
                us: pulse.mark_us,
            };
            len += 1;
            if pulse.space_us != 0 {
                spans[len] = Span {
                    high: inverted,
                    us: pulse.space_us,
                };
                len += 1;
            }
        }
        assert_eq!(len, 2 * FRAME_PULSES - 1);
        spans[len] = Span {
            high: inverted,
            us: 12_000,
        };
        spans
    }

    #[test]
    fn roundtrip_several_frames() {
        for (address, command) in [(0x00, 0x45), (0x04, 0x08), (0x61, 0x10), (0xFF, 0x00)] {
            let pulses = encode(address, command);
            assert_eq!(pulses[0].mark_us, LEAD_MARK_US);
            assert_eq!(pulses[0].space_us, LEAD_SPACE_US);
            assert_eq!(decode(&pulses), Some(Frame { address, command }));
        }
    }

    #[test]
    fn receiver_polarity_is_detected() {
        let pulses = encode(0x61, 0xA4);
        for inverted in [false, true] {
            let spans = spans_of(&pulses, inverted);
            let mut buf = [Pulse::default(); FRAME_PULSES];
            let count = pulses_from_spans(&spans, &mut buf);
            assert_eq!(count, FRAME_PULSES);
            assert_eq!(
                decode(&buf[..count]),
                Some(Frame {
                    address: 0x61,
                    command: 0xA4
                })
            );
        }
    }

    #[test]
    fn agc_glitch_inside_mark_is_dropped() {
        let pulses = encode(0x00, 0x45);
        let mut spans = spans_of(&pulses, true);
        // 在引导载波段（索引 0）里插一段 120 µs 的反向毛刺。
        for index in (1..spans.len()).rev() {
            spans[index] = spans[index - 1];
        }
        spans[1] = Span {
            high: true,
            us: 120,
        };
        let mut buf = [Pulse::default(); FRAME_PULSES];
        let count = pulses_from_spans(&spans, &mut buf);
        assert_eq!(count, FRAME_PULSES);
        assert_eq!(
            decode(&buf[..count]),
            Some(Frame {
                address: 0x00,
                command: 0x45
            })
        );
    }

    #[test]
    fn leading_idle_before_leader_is_skipped() {
        let pulses = encode(0x00, 0x45);
        let spans = spans_of(&pulses, true);
        // 前面垫 5 ms 空闲（接收端先挂上、遥控器过一会儿才按），比「第一段长电平」的门限长。
        let mut shifted = [Span { high: false, us: 0 }; 2 * FRAME_PULSES];
        shifted[0] = Span {
            high: true,
            us: 5_000,
        };
        shifted[1..].copy_from_slice(&spans[..spans.len() - 1]);
        let mut buf = [Pulse::default(); FRAME_PULSES];
        assert_eq!(
            decode_spans(&shifted, &mut buf),
            Some(Frame {
                address: 0x00,
                command: 0x45,
            })
        );
    }

    #[test]
    fn broken_inverse_byte_is_rejected() {
        let mut pulses = encode(0x00, 0x45);
        // 把第 0 位（地址 LSB）翻掉，反码就对不上了。
        pulses[1].space_us = ONE_SPACE_US;
        assert_eq!(decode(&pulses), None);
    }
}
