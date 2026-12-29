use std::fs;
use std::io::Write;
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

fn write_wav(path: &str, pcm: &[i16]) {
    let data_bytes = pcm.len() * 2;
    let mut out = Vec::with_capacity(44 + data_bytes);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_bytes) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&16000u32.to_le_bytes());
    out.extend_from_slice(&32000u32.to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_bytes as u32).to_le_bytes());
    for &s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    let mut f = fs::File::create(path).unwrap();
    f.write_all(&out).unwrap();
}

fn main() {
    let out_dir = std::env::args().nth(1).unwrap_or_else(|| "/tmp/ltvox_voice_samples".into());
    fs::create_dir_all(&out_dir).unwrap();
    let text = "重庆进近，早上好。请确认今天的天气。早上好，重庆现在多云，能见度良好。Runway two zero, cleared to land.收到，准备降落。";
    let mut scratch = TextScratch::new();
    let mut plan = vec![0u8; 54768];
    let (plen, st) = text_plan(&mut scratch, assets::LEXICON, text, 3, &mut plan).expect("plan");
    println!("text len={} plan={} phones={} parts={}", text.len(), plen, st.phones, st.parts);
    let speakers = [
        ("01", assets::SPEAKER01, assets::SPEAKER_SIGS[0]),
        ("02", assets::SPEAKER02, assets::SPEAKER_SIGS[1]),
        ("03", assets::SPEAKER03, assets::SPEAKER_SIGS[2]),
    ];
    for (id, spk, sig) in speakers {
        let mut eng = Engine::new(
            assets::ACOUSTIC,
            assets::VOCODER,
            spk,
            sig,
            assets::LEXICON,
        )
        .expect("engine");
        let mut pcm = Vec::new();
        let ok = eng.say_plan(&plan[..plen], &mut |chunk| pcm.extend_from_slice(chunk));
        let bytes: Vec<u8> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
        let peak = pcm.iter().map(|v| (*v as i32).abs()).max().unwrap_or(0);
        let sumsq: f64 = pcm.iter().map(|v| (*v as f64) * (*v as f64)).sum();
        let rms = (sumsq / pcm.len().max(1) as f64).sqrt();
        let path = format!("{out_dir}/voice_{id}.wav");
        write_wav(&path, &pcm);
        println!(
            "voice {id}: ok={} samples={} duration={:.2}s peak={} rms={:.1} crc32={:08x} file={}",
            ok,
            pcm.len(),
            pcm.len() as f64 / 16000.0,
            peak,
            rms,
            crc32(&bytes),
            path
        );
    }
}
