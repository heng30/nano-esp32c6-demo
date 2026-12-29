use std::fs;
use std::io::Write;
use ltvox::assets;
use ltvox::text::{text_plan, TextScratch};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let text = if args[1].starts_with('@') {
        fs::read_to_string(&args[1][1..]).unwrap()
    } else {
        args[1].clone()
    };
    let style: i32 = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(3);
    let outpath = args.get(3).cloned();
    let mut scratch = TextScratch::new();
    let mut plan = vec![0u8; 54768];
    match text_plan(&mut scratch, assets::LEXICON, &text, style, &mut plan) {
        Ok((len, st)) => {
            println!("plan={} phones={} parts={} spelled={} unknown={}", len, st.phones, st.parts, st.spelled, st.unknown_han);
            if let Some(p) = outpath {
                let mut f = fs::File::create(p).unwrap();
                f.write_all(&plan[..len]).unwrap();
            }
        }
        Err(e) => {
            println!("plan={}", e);
            std::process::exit(2);
        }
    }
}
