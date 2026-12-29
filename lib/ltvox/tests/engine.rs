use ltvox::assets;
use ltvox::text::{text_plan, TextScratch};
use ltvox::Engine;

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xedb88320u32 & (0u32.wrapping_sub(c & 1)));
        }
    }
    !c
}

fn synth(text: &str) -> (usize, i32, usize, u32) {
    let mut scratch = TextScratch::new();
    let mut plan = vec![0u8; 54768];
    let (len, st) = text_plan(&mut scratch, assets::LEXICON, text, 3, &mut plan).expect("plan");
    let mut eng = Engine::new(
        assets::ACOUSTIC,
        assets::VOCODER,
        assets::SPEAKER01,
        assets::SPEAKER_SIGS[0],
        assets::LEXICON,
    )
    .expect("load");
    let mut pcm: Vec<i16> = Vec::new();
    assert!(eng.say_plan(&plan[..len], &mut |c| pcm.extend_from_slice(c)));
    let bytes: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    (len, st.phones, pcm.len(), crc32(&bytes))
}

#[test]
fn chinese_golden() {
    // 与 ltvox-esp32c3 上游 C 引擎（C3 优化构建）逐样本一致。
    let (len, phones, samples, crc) = synth("今天重庆多云。");
    assert_eq!((len, phones, samples, crc), (2792, 13, 20200, 0xf5bd64e4));
}

#[test]
fn english_golden() {
    let (len, phones, samples, crc) = synth("Keep the wings level.");
    assert_eq!((len, phones, samples, crc), (3428, 16, 22200, 0x6b0114df));
}

#[test]
fn numbers_golden() {
    let (len, phones, samples, crc) = synth("今年是2026年，温度23.5度。");
    assert_eq!((len, phones, samples, crc), (6396, 30, 48200, 0x7f16403d));
    // 计划字节本身也应与上游 text8.cpp 一致（CRC 由 2026-12 的 C 端 dump_plan 交叉核对）。
    let mut scratch = TextScratch::new();
    let mut plan = vec![0u8; 54768];
    let (n, _) = text_plan(&mut scratch, assets::LEXICON, "今年是2026年，温度23.5度。", 3, &mut plan).unwrap();
    let mut c = !0u32;
    for &b in &plan[..n] {
        c ^= b as u32;
        for _ in 0..8 { c = (c >> 1) ^ (0xedb88320u32 & (0u32.wrapping_sub(c & 1))); }
    }
    assert_eq!(!c, 0x8000_b1e6);
}
