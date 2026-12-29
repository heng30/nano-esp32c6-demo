//! 模型与声线文件的解析：不复制权重，只保存指向内嵌资源的切片。

#[inline]
pub fn le_u16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
#[inline]
pub fn le_u32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
#[inline]
pub fn le_i32(b: &[u8]) -> i32 {
    i32::from_le_bytes([b[0], b[1], b[2], b[3]])
}
#[inline]
pub fn i32_at(b: &[u8], idx: usize) -> i32 {
    le_i32(&b[idx * 4..idx * 4 + 4])
}
#[inline]
pub fn i16_at(b: &[u8], idx: usize) -> i16 {
    i16::from_le_bytes([b[idx * 2], b[idx * 2 + 1]])
}

pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
    ok: bool,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8], sig: &[u8; 8]) -> Self {
        let ok = data.len() >= 8 && &data[..8] == sig;
        Self { data, pos: if ok { 8 } else { 0 }, ok }
    }
    pub fn is_ok(&self) -> bool {
        self.ok
    }
    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }
    pub fn done(&self) -> bool {
        self.ok && self.pos == self.data.len()
    }
    fn take(&mut self, bytes: usize) -> &'a [u8] {
        let size = (bytes + 3) & !3;
        if !self.ok || size > self.remaining() {
            self.ok = false;
            return &[];
        }
        let s = &self.data[self.pos..self.pos + bytes];
        self.pos += size;
        s
    }
    pub fn bytes(&mut self, n: usize) -> &'a [u8] {
        self.take(n)
    }
    pub fn ints(&mut self, n: usize) -> &'a [u8] {
        self.take(n * 4)
    }
    pub fn integer(&mut self) -> i32 {
        let s = self.ints(1);
        if s.len() == 4 { le_i32(s) } else { 0 }
    }
}

#[derive(Clone, Copy)]
pub struct NormRef<'a> {
    pub n: usize,
    pub gamma: &'a [u8],
    pub scale: i32,
    pub beta: &'a [u8],
}

impl<'a> NormRef<'a> {
    fn load(r: &mut Reader<'a>, n: usize) -> Self {
        let gamma = r.bytes(n);
        let scale = r.integer();
        let beta = r.ints(n);
        Self { gamma, scale, beta, n }
    }
    #[inline]
    pub fn beta_at(&self, j: usize) -> i32 {
        i32_at(self.beta, j)
    }
    #[inline]
    pub fn gamma_at(&self, j: usize) -> i32 {
        self.gamma[j] as i8 as i32
    }
}

#[derive(Clone, Copy)]
pub struct AffineRef<'a> {
    pub n: usize,
    pub o: usize,
    pub w: &'a [u8],
    pub scale: &'a [u8],
    pub bias: &'a [u8],
}

impl<'a> AffineRef<'a> {
    fn load_plain(r: &mut Reader<'a>, n: usize, o: usize) -> Self {
        let w = r.bytes(n * o);
        let scale = r.ints(o);
        let bias = r.ints(o);
        Self { n, o, w, scale, bias }
    }
    fn load_speech(r: &mut Reader<'a>, spk: &mut Reader<'a>, n: usize, o: usize) -> Self {
        let w = r.bytes(n * o);
        let scale = r.ints(o);
        let bias = spk.ints(o);
        Self { n, o, w, scale, bias }
    }
    #[inline]
    pub fn scale_at(&self, j: usize) -> i32 {
        i32_at(self.scale, j)
    }
    #[inline]
    pub fn bias_at(&self, j: usize) -> i32 {
        i32_at(self.bias, j)
    }
    pub fn with_bias(self, bias: &'a [u8]) -> Self {
        Self { bias, ..self }
    }
    #[inline]
    pub fn wt(&self, o: usize, k: usize) -> i32 {
        self.w[o * self.n + k] as i8 as i32
    }
}

#[derive(Clone, Copy)]
pub struct ResidualRef<'a> {
    pub norm: NormRef<'a>,
    pub up: AffineRef<'a>,
    pub down: AffineRef<'a>,
    pub gap: usize,
    /// 解码器深度可分离卷积参数：3 taps × 144 i8 + 144 个 i32 缩放。
    pub dw: &'a [u8],
}

impl<'a> ResidualRef<'a> {
    fn load(
        r: &mut Reader<'a>,
        spk: &mut Reader<'a>,
        dim: usize,
        width: usize,
        g: usize,
        decoder: bool,
    ) -> Self {
        let norm = NormRef::load(spk, dim);
        let (dw, up) = if decoder {
            let dw = r.bytes(144 * 7);
            let up = AffineRef::load_speech(r, spk, 144, width);
            (dw, up)
        } else {
            let up = AffineRef::load_plain(r, dim * 3, width);
            (&[][..], up)
        };
        let down = AffineRef::load_plain(r, width, dim);
        Self { norm, up, down, gap: g, dw }
    }
    pub fn dw_scale_at(&self, k: usize) -> i32 {
        i32_at(&self.dw[3 * 144..], k)
    }
    pub fn dw_weight(&self, tap: usize, ch: usize) -> i32 {
        self.dw[tap * 144 + ch] as i8 as i32
    }
}

#[derive(Clone, Copy, Default)]
pub struct Profile {
    pub quiet: i32,
    pub speed: i32,
    pub pitch: i32,
    pub clarity: i32,
    pub express: i32,
    pub protect: i32,
    pub pause: i32,
    pub latent: i32,
    pub bright: i32,
    pub soft: i32,
    pub cadence: i32,
    pub swing: i32,
    pub joy: i32,
    pub tint: i32,
    pub air: i32,
}

impl Profile {
    fn load(r: &mut Reader<'_>) -> Self {
        let s = r.ints(15);
        Self {
            quiet: i32_at(s, 0),
            speed: i32_at(s, 1),
            pitch: i32_at(s, 2),
            clarity: i32_at(s, 3),
            express: i32_at(s, 4),
            protect: i32_at(s, 5),
            pause: i32_at(s, 6),
            latent: i32_at(s, 7),
            bright: i32_at(s, 8),
            soft: i32_at(s, 9),
            cadence: i32_at(s, 10),
            swing: i32_at(s, 11),
            joy: i32_at(s, 12),
            tint: i32_at(s, 13),
            air: i32_at(s, 14),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct English {
    pub rate: i32,
    pub protect: i32,
    pub stress: i32,
    pub pitch_center: i32,
    pub contrast: i32,
    pub detail: i32,
    pub consonants: i32,
    pub curve: i32,
    pub level: i32,
    pub soft: i32,
    pub emphasis: i32,
    pub gap: i32,
    pub minstart: i32,
    pub short_scale: i32,
    pub short_comma: i32,
    pub swing: i32,
    pub min_ng: i32,
}

#[derive(Clone, Copy)]
pub struct LanguageInput<'a> {
    pub prior: &'a [u8],
    pub phone_scale: &'a [u8],
    pub phone: &'a [u8],
    pub pos: AffineRef<'a>,
}

#[derive(Clone, Copy)]
pub struct ModelPart<'a> {
    pub width: usize,
    pub blocks: usize,
    pub mean: &'a [u8],
    pub sd: &'a [u8],
    pub tone_scale: &'a [u8],
    pub vuv_gain: i32,
    pub tone: &'a [u8],
    pub dur0: AffineRef<'a>,
    pub dur2: AffineRef<'a>,
    pub style0: AffineRef<'a>,
    pub style2: AffineRef<'a>,
    pub mix: AffineRef<'a>,
    pub proj: AffineRef<'a>,
    pub head: AffineRef<'a>,
    pub encnorm: NormRef<'a>,
    pub decnorm: NormRef<'a>,
    pub enc: [ResidualRef<'a>; 4],
    pub dec: [ResidualRef<'a>; 5],
}

pub struct AcousticModel<'a> {
    pub common: Profile,
    pub styles: [Profile; 3],
    pub en: English,
    pub shared: ModelPart<'a>,
    pub zh: LanguageInput<'a>,
    pub eng: LanguageInput<'a>,
}

impl<'a> AcousticModel<'a> {
    pub fn load(
        acoustic: &'a [u8],
        speaker: &'a [u8],
        signature: &[u8; 8],
    ) -> Option<Self> {
        if acoustic.len() != 441_484 {
            return None;
        }
        let mut r = Reader::new(acoustic, b"D64R1033");
        let mut spk = Reader::new(speaker, signature);
        if !r.is_ok() || !spk.is_ok() {
            return None;
        }
        let common = Profile::load(&mut r);
        let mut styles = [Profile::default(); 3];
        for s in styles.iter_mut() {
            *s = Profile::load(&mut spk);
        }
        let controls = spk.ints(15);
        let common_en = r.ints(36);
        let en = English {
            rate: i32_at(controls, 0),
            protect: i32_at(controls, 1),
            stress: i32_at(controls, 2),
            pitch_center: i32_at(controls, 3),
            contrast: i32_at(controls, 4),
            detail: i32_at(controls, 5),
            consonants: i32_at(controls, 6),
            curve: i32_at(controls, 7),
            level: i32_at(controls, 8),
            soft: i32_at(controls, 9),
            emphasis: i32_at(controls, 10),
            gap: i32_at(controls, 11),
            minstart: i32_at(controls, 12),
            short_scale: i32_at(controls, 13),
            short_comma: i32_at(controls, 14),
            swing: i32_at(common_en, 0),
            min_ng: i32_at(common_en, 1),
        };
        if !r.is_ok() || !spk.is_ok() {
            return None;
        }
        let mut zh = LanguageInput {
            prior: &[],
            phone_scale: &[],
            phone: &[],
            pos: zero_affine(),
        };
        let shared = ModelPart::load(&mut r, &mut spk, &mut zh)?;
        if !spk.done() || !r.is_ok() {
            return None;
        }
        let eng = LanguageInput {
            prior: r.ints(80),
            phone_scale: &[],
            phone: &[],
            pos: zero_affine(),
        };
        let eng = LanguageInput {
            prior: eng.prior,
            phone: r.bytes(45 * 128),
            phone_scale: r.ints(128),
            pos: AffineRef::load_plain(&mut r, 104, 128),
        };
        if !r.done() {
            return None;
        }
        Some(Self { common, styles, en, shared, zh, eng })
    }
}

fn zero_affine<'a>() -> AffineRef<'a> {
    AffineRef { n: 0, o: 0, w: &[], scale: &[], bias: &[] }
}

impl<'a> ModelPart<'a> {
    fn load(
        r: &mut Reader<'a>,
        spk: &mut Reader<'a>,
        zh: &mut LanguageInput<'a>,
    ) -> Option<Self> {
        let d = 128usize;
        let width = d;
        let blocks = 5usize;
        let mean = r.ints(39);
        let sd = r.ints(39);
        zh.prior = r.ints(80);
        zh.phone = r.bytes(80 * d);
        zh.phone_scale = r.ints(d);
        let tone = r.bytes(6 * d);
        let tone_scale = r.ints(d);
        zh.pos = AffineRef::load_speech(r, spk, 104, d);
        let gaps_e = [1usize, 2, 3, 1];
        let gaps_c = [1usize, 2, 4, 2, 1];
        let dummy = ResidualRef {
            norm: NormRef { n: 0, gamma: &[], scale: 0, beta: &[] },
            up: zero_affine(),
            down: zero_affine(),
            gap: 0,
            dw: &[],
        };
        let mut enc = [dummy; 4];
        for j in 0..4 {
            enc[j] = ResidualRef::load(r, spk, d, d + 16, gaps_e[j], false);
        }
        let encnorm = NormRef::load(spk, d);
        let dur0 = AffineRef::load_speech(r, spk, d, 64);
        let dur2 = AffineRef::load_speech(r, spk, 64, 1);
        let style0 = AffineRef::load_speech(r, spk, d, 64);
        let style2 = AffineRef::load_speech(r, spk, 64, 3);
        let mix = AffineRef::load_plain(r, 3, d);
        let proj = AffineRef::load_speech(r, spk, d + 24, 144);
        let mut dec = [dummy; 5];
        let owners = [0usize, 0, 0, 3, 3];
        for j in 0..blocks {
            if owners[j] == j {
                dec[j] = ResidualRef::load(r, spk, 144, 64, gaps_c[j], true);
            } else {
                let from = dec[owners[j]];
                let norm = NormRef::load(spk, 144);
                let up_bias = spk.ints(64);
                let down_bias = r.ints(144);
                dec[j] = ResidualRef {
                    norm,
                    up: from.up.with_bias(up_bias),
                    down: from.down.with_bias(down_bias),
                    gap: gaps_c[j],
                    dw: from.dw,
                };
            }
        }
        let decnorm = NormRef::load(spk, 144);
        let head = AffineRef::load_speech(r, spk, 144, 39);
        let vuv_gain = r.integer();
        if !r.is_ok() || !spk.is_ok() {
            return None;
        }
        Some(Self {
            width,
            blocks,
            mean,
            sd,
            tone_scale,
            vuv_gain,
            tone,
            dur0,
            dur2,
            style0,
            style2,
            mix,
            proj,
            head,
            encnorm,
            decnorm,
            enc,
            dec,
        })
    }
}

/// 声码器模型（N16V32V1）。
pub struct VocModel<'a> {
    pub mu: &'a [u8],
    pub inv: &'a [u8],
    pub stem: AffineRef<'a>,
    pub block: [VocBlock<'a>; 2],
    pub norm: NormRef<'a>,
    pub head: AffineRef<'a>,
    pub basis: AffineRef<'a>,
    pub damp: &'a [u8],
    pub win: &'a [u8],
    pub pulse: &'a [u8],
    pub noise: i32,
}

#[derive(Clone, Copy)]
pub struct VocBlock<'a> {
    pub norm: NormRef<'a>,
    pub up: AffineRef<'a>,
    pub down: AffineRef<'a>,
}

impl<'a> VocModel<'a> {
    pub fn load(data: &'a [u8]) -> Option<Self> {
        let mut r = Reader::new(data, b"N16V32V1");
        if !r.is_ok() {
            return None;
        }
        let mu = r.ints(3);
        let inv = r.ints(3);
        let stem = AffineRef::load_plain(&mut r, 120, 96);
        let mk_block = |r: &mut Reader<'a>| {
            let norm = NormRef::load(r, 96);
            let up = AffineRef::load_plain(r, 96, 128);
            let down = AffineRef::load_plain(r, 128, 96);
            VocBlock { norm, up, down }
        };
        let block = [mk_block(&mut r), mk_block(&mut r)];
        let norm = NormRef::load(&mut r, 96);
        let head = AffineRef::load_plain(&mut r, 96, 384);
        let basis = AffineRef::load_plain(&mut r, 36, 514);
        let damp = r.ints(257);
        let win = r.ints(400);
        let pulse = r.ints(1025);
        let noise = r.integer();
        if !r.done() {
            return None;
        }
        Some(Self { mu, inv, stem, block, norm, head, basis, damp, win, pulse, noise })
    }
    #[inline]
    pub fn mu_at(&self, i: usize) -> i32 {
        i32_at(self.mu, i)
    }
    #[inline]
    pub fn inv_at(&self, i: usize) -> i32 {
        i32_at(self.inv, i)
    }
    #[inline]
    pub fn damp_at(&self, i: usize) -> i32 {
        i32_at(self.damp, i)
    }
    #[inline]
    pub fn win_at(&self, i: usize) -> i32 {
        i32_at(self.win, i)
    }
    #[inline]
    pub fn pulse_at(&self, i: usize) -> i32 {
        i32_at(self.pulse, i)
    }
}
