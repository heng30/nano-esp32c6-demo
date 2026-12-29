use std::fs;
use std::io::Write;
use ltvox::assets;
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let plan = fs::read(&args[1]).unwrap();
    let out = args.get(2).cloned();
    let mut eng = Engine::new(
        assets::ACOUSTIC,
        assets::VOCODER,
        assets::SPEAKER01,
        assets::SPEAKER_SIGS[0],
        assets::LEXICON,
    )
    .expect("load models");
    let mut pcm: Vec<i16> = Vec::new();
    let ok = eng.say_plan(&plan, &mut |chunk| pcm.extend_from_slice(chunk));
    let bytes: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    println!("ok={} samples={} crc32={:08x}", ok, pcm.len(), crc32(&bytes));
    if let Some(path) = out {
        let mut f = fs::File::create(path).unwrap();
        f.write_all(&bytes).unwrap();
    }
}
