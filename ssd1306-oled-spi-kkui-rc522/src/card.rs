//! 一轮读卡会话：没有卡时只探测，按下确定键时才认证并读 / 写 / 清空。
//!
//! 驱动用 crates.io 的 `mfrc522 0.8`（embedded-hal 1.0 的 `SpiDevice`），这里只编排
//! 一次会话：结果整块塞进 [`app::VIEW`]，页面只负责画。

use mfrc522::{Error, Initialized, Mfrc522, Uid, comm::Interface};

use crate::app::{self, Mode, OpResult};

/// 读写的块号：MIFARE Classic 1K 扇区 0 的块 1。
///
/// 块 0 是厂商块不能写，块 3 是扇区尾存密钥，块 1/2 才是用户数据。
const BLOCK: u8 = 1;
/// MIFARE Classic 出厂默认密钥 A（6 字节 0xFF）。
const KEY: mfrc522::MifareKey = [0xFF; 6];
/// 清空写进去的内容。
const BLANK: [u8; 16] = [0; 16];
/// 一轮里寻卡最多试几次：失败一次要等 25 ms 硬件超时，试两次足够。
const PROBE_TRIES: u8 = 2;
/// 读 / 写完成后界面动画持续多久（毫秒），平时是静止的。
const ANIM_HOLD_MS: u32 = 900;

/// 跑一轮：没卡时只探测，有卡且按下确定键时才认证并读 / 写 / 清空。
pub fn session<COMM>(reader: &mut Mfrc522<COMM, Initialized>, now: u32)
where
    COMM: Interface,
{
    let mut view = app::VIEW.get();
    // 请求只生效一次：卡不在场也算用掉了，免得回头插一张卡就被动写一遍。
    let request = app::REQ.get();
    app::REQ.set(None);

    // 清空先清本地缓存和 UID 显示：卡上那块清不掉时，手里的东西也已经丢了。
    if request == Some(Mode::Clear) {
        view.saved = false;
        view.block = BLANK;
        view.uid = [0; 4];
        view.uid_valid = false;
    }

    // 上一轮读过的卡停在 ACTIVE、Crypto1 还开着，不 HALT 就寻不到它。
    let _ = reader.hlta();
    let _ = reader.stop_crypto1();

    let Some(uid) = select(reader) else {
        // 卡被拿走：屏上立刻回到「没卡」，UID 和缓存的内容都不再显示。
        view.present = false;
        view.uid_valid = false;
        view.result = OpResult::NoCard;
        view.detail = "timeout";
        app::VIEW.set(view);
        return;
    };
    view.present = true;
    view.detail = "";
    // 探测成功只代表卡在位，不算一次操作结果，状态词回到「卡在位」。
    if view.result == OpResult::NoCard {
        view.result = OpResult::Idle;
    }
    let bytes = uid.as_bytes();
    view.uid = [bytes[0], bytes[1], bytes[2], bytes[3]];
    view.uid_valid = true;

    // 没按键就只是探测：HALT 掉让卡回到能再次应答的状态，块内容一个字节都不读。
    if request.is_none() {
        let _ = reader.hlta();
        let _ = reader.stop_crypto1();
        app::VIEW.set(view);
        return;
    }

    if let Err(error) = reader.mf_authenticate(&uid, BLOCK, &KEY) {
        view.result = OpResult::Auth;
        view.detail = label(&error);
        let _ = reader.hlta();
        let _ = reader.stop_crypto1();
        app::VIEW.set(view);
        return;
    }

    // 只有真的读写才让界面动起来，平时保持静止。
    view.anim_until = now.wrapping_add(ANIM_HOLD_MS);

    match request {
        Some(Mode::Write) => {
            // 有缓存就写缓存，一次都没读到过就写一串随机值。
            let payload = if view.saved {
                view.block
            } else {
                random_payload(now)
            };
            view.result = match reader.mf_write(BLOCK, payload) {
                Ok(()) => {
                    view.block = payload;
                    view.saved = true;
                    OpResult::Written
                }
                Err(error) => fail(&error),
            };
        }
        Some(Mode::Clear) => {
            view.result = match reader.mf_write(BLOCK, BLANK) {
                Ok(()) => {
                    view.block = BLANK;
                    OpResult::Cleared
                }
                Err(error) => fail(&error),
            };
        }
        _ => {
            view.result = match reader.mf_read(BLOCK) {
                Ok(block) => {
                    view.block = block;
                    view.saved = true;
                    OpResult::Read
                }
                Err(error) => fail(&error),
            };
        }
    }

    let _ = reader.hlta();
    let _ = reader.stop_crypto1();
    app::VIEW.set(view);
}

/// 寻一张卡；场里没有卡时返回 `None`。
fn select<COMM>(reader: &mut Mfrc522<COMM, Initialized>) -> Option<Uid>
where
    COMM: Interface,
{
    for _ in 0..PROBE_TRIES {
        // WUPA 对 IDLE / ACTIVE / HALT 三种状态都应答；REQA 只认 IDLE 的卡，
        // 所以 WUPA 超时就再问一遍。
        let atqa = match reader.wupa() {
            Ok(atqa) => Ok(atqa),
            Err(_) => reader.reqa(),
        };
        if let Ok(uid) = atqa.and_then(|atqa| reader.select(&atqa)) {
            return Some(uid);
        }
    }
    None
}

/// 没有缓存时写进去的内容：用当前毫秒做种子的 xorshift32，演示够用。
fn random_payload(now: u32) -> [u8; 16] {
    let mut state = now | 1;
    let mut out = [0u8; 16];
    for slot in out.iter_mut() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *slot = state as u8;
    }
    out
}

/// 读 / 写失败。
fn fail<E>(error: &Error<E>) -> OpResult {
    match error {
        Error::Timeout => OpResult::NoCard,
        _ => OpResult::Failed,
    }
}

/// 错误名，打日志用：`Error` 本身没实现 defmt。
fn label<E>(error: &Error<E>) -> &'static str {
    match error {
        Error::Bcc => "bcc",
        Error::BufferOverflow => "fifo overflow",
        Error::Collision => "collision",
        Error::Crc => "crc",
        Error::IncompleteFrame => "incomplete frame",
        Error::Overheating => "overheating",
        Error::Parity => "parity",
        Error::Protocol => "protocol",
        Error::Timeout => "timeout",
        Error::Wr => "fifo write",
        Error::Nak => "nak",
        Error::NoRoom => "no room",
        Error::Proprietary => "proprietary",
        Error::Comm(_) => "spi",
    }
}
