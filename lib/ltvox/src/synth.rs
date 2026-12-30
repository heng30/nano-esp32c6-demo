//! ltvox 的定点声学模型与声码器推理（纯 Rust 端口）。

use crate::fixed::*;
use crate::model::*;

pub const MAX_PHONES: usize = 128;
const PANEL: usize = 32;

#[derive(Clone, Copy)]
pub struct View<'a> {
    pub x: &'a [i8],
    pub scale: i32,
}
impl<'a> View<'a> {
    pub fn zero() -> Self {
        Self { x: &[], scale: 0 }
    }
    pub fn get(&self, j: usize) -> i32 {
        if j < self.x.len() { self.x[j] as i32 * self.scale } else { 0 }
    }
}

#[derive(Clone, Copy)]
pub struct Row<const N: usize> {
    pub x: [i8; N],
    pub scale: i32,
}
impl<const N: usize> Default for Row<N> {
    fn default() -> Self {
        Self { x: [0; N], scale: 0 }
    }
}
impl<const N: usize> Row<N> {
    pub fn zero() -> Self {
        Self::default()
    }
    pub fn view(&self) -> View<'_> {
        View { x: &self.x, scale: self.scale }
    }
    pub fn pack_sym(&mut self, src: &[i32], n: usize) {
        let mut hi = 0i32;
        let mut lo = 0i32;
        for &v in &src[..n] {
            if v > hi { hi = v; }
            if v < lo { lo = v; }
        }
        let peak = if hi > -lo { hi } else { -lo };
        let scale = if (peak + 63) / 127 < 1 { 1 } else { (peak + 63) / 127 };
        self.scale = scale;
        let recip = ((1i64 << 34) + (scale as i64) / 2) / scale as i64;
        for j in 0..n {
            let q = clip(rsh(src[j] as i64 * recip, 34), -127, 127);
            self.x[j] = q as i8;
        }
        for j in n..N {
            self.x[j] = 0;
        }
    }
}

/// 合并多路点积并做 Q26 缩放；`ways` 路输入各自带缩放。
#[inline]
fn finish_multi(out: &mut [i32], bias: &[u8], scale: &[u8], dots: &[&[i32]; 3], ways: usize, scales: &[i32; 3], n: usize) {
    for j in 0..n {
        let mut d = 0i64;
        for w in 0..ways {
            d = d.wrapping_add(dots[w][j] as i64 * scales[w] as i64);
        }
        let s = i32_at(scale, j);
        out[j] = i32_at(bias, j).wrapping_add(rescale(d, s));
    }
}

#[inline]
fn dot_panel(a: &mut [i32], x: &[i8], w: &[u8], k: usize, n: usize) {
    for v in &mut a[..n] {
        *v = 0;
    }
    if x.len() < k {
        return;
    }
    let groups = k >> 2;
    unsafe {
        let xp = x.as_ptr();
        let wp = w.as_ptr();
        let ap = a.as_mut_ptr();
        let mut j = 0usize;
        while j + 4 <= n {
            let mut c0 = 0i32;
            let mut c1 = 0i32;
            let mut c2 = 0i32;
            let mut c3 = 0i32;
            let mut g = 0usize;
            while g < groups {
                let x0 = *xp.add(g * 4) as i32;
                let x1 = *xp.add(g * 4 + 1) as i32;
                let x2 = *xp.add(g * 4 + 2) as i32;
                let x3 = *xp.add(g * 4 + 3) as i32;
                let p = wp.add(g * n * 4 + j * 4);
                let w0 = *p as i8 as i32;
                let w1 = *p.add(1) as i8 as i32;
                let w2 = *p.add(2) as i8 as i32;
                let w3 = *p.add(3) as i8 as i32;
                let w4 = *p.add(4) as i8 as i32;
                let w5 = *p.add(5) as i8 as i32;
                let w6 = *p.add(6) as i8 as i32;
                let w7 = *p.add(7) as i8 as i32;
                let w8 = *p.add(8) as i8 as i32;
                let w9 = *p.add(9) as i8 as i32;
                let w10 = *p.add(10) as i8 as i32;
                let w11 = *p.add(11) as i8 as i32;
                let w12 = *p.add(12) as i8 as i32;
                let w13 = *p.add(13) as i8 as i32;
                let w14 = *p.add(14) as i8 as i32;
                let w15 = *p.add(15) as i8 as i32;
                c0 += x0 * w0 + x1 * w1 + x2 * w2 + x3 * w3;
                c1 += x0 * w4 + x1 * w5 + x2 * w6 + x3 * w7;
                c2 += x0 * w8 + x1 * w9 + x2 * w10 + x3 * w11;
                c3 += x0 * w12 + x1 * w13 + x2 * w14 + x3 * w15;
                g += 1;
            }
            *ap.add(j) = c0;
            *ap.add(j + 1) = c1;
            *ap.add(j + 2) = c2;
            *ap.add(j + 3) = c3;
            j += 4;
        }
        while j < n {
            let mut c = 0i32;
            let mut g = 0usize;
            while g < groups {
                let x0 = *xp.add(g * 4) as i32;
                let x1 = *xp.add(g * 4 + 1) as i32;
                let x2 = *xp.add(g * 4 + 2) as i32;
                let x3 = *xp.add(g * 4 + 3) as i32;
                let p = wp.add(g * n * 4 + j * 4);
                c += x0 * (*p as i8 as i32)
                    + x1 * (*p.add(1) as i8 as i32)
                    + x2 * (*p.add(2) as i8 as i32)
                    + x3 * (*p.add(3) as i8 as i32);
                g += 1;
            }
            *ap.add(j) = c;
            j += 1;
        }
    }
}

#[inline]
fn dot_pair(a: &mut [i32], b: &mut [i32], x: &[i8], y: &[i8], w: &[u8], k: usize, n: usize) {
    for j in 0..n {
        a[j] = 0;
        b[j] = 0;
    }
    let mut wi = 0usize;
    let mut i = 0usize;
    while i < k {
        let x0 = x[i] as i32;
        let x1 = x[i + 1] as i32;
        let x2 = x[i + 2] as i32;
        let x3 = x[i + 3] as i32;
        let y0 = y[i] as i32;
        let y1 = y[i + 1] as i32;
        let y2 = y[i + 2] as i32;
        let y3 = y[i + 3] as i32;
        for j in 0..n {
            let p = w[wi] as i8 as i32;
            let q = w[wi + 1] as i8 as i32;
            let r = w[wi + 2] as i8 as i32;
            let s = w[wi + 3] as i8 as i32;
            a[j] += x0 * p + x1 * q + x2 * r + x3 * s;
            b[j] += y0 * p + y1 * q + y2 * r + y3 * s;
            wi += 4;
        }
        i += 4;
    }
}

/// 单路 Affine（模型权重按 32 输出一块、块内单路行主序存放）。
fn affine_apply(m: &AffineRef, dst: &mut [i32], x: &View, _n_in: usize) {
    if (m.n & 3) != 0 {
        for j in 0..m.o {
            let row = &m.w[j * m.n..j * m.n + m.n];
            let mut d = 0i32;
            for i in 0..m.n {
                d = d.wrapping_add(x.x.get(i).copied().unwrap_or(0) as i32 * row[i] as i8 as i32);
            }
            dst[j] = m.bias_at(j).wrapping_add(rescale(d as i64 * x.scale as i64, m.scale_at(j)));
        }
        return;
    }
    let mut tmp = [0i32; PANEL];
    let mut j = 0usize;
    while j < m.o {
        let width = imin(PANEL as i32, (m.o - j) as i32) as usize;
        let off = j * m.n;
        dot_panel(&mut tmp[..width], x.x, &m.w[off..], m.n, width);
        let d = [&tmp[..width], &[][..], &[][..]];
        let scales = [x.scale, 0, 0];
        finish_multi(&mut dst[j..j + width], &m.bias[j * 4..], &m.scale[j * 4..], &d, 1, &scales, width);
        j += PANEL;
    }
}

/// 面板批量点积：同时算 `R` 行输入对同一权重面板的输出（权重只读一遍）。
fn dot_panel_batch<const R: usize>(
    out: &mut [[i32; PANEL]; R],
    rows: &[View],
    w: &[u8],
    k: usize,
    n: usize,
) {
    for r in 0..R {
        out[r][..n].fill(0);
    }
    let groups = k >> 2;
    let zero = [0i8; 160];
    let mut xp = [core::ptr::null::<i8>(); R];
    for r in 0..R {
        let x = &rows[r].x;
        xp[r] = if x.len() >= k { x.as_ptr() } else { zero.as_ptr() };
    }
    unsafe {
        let wp = w.as_ptr();
        let mut j = 0usize;
        while j + 4 <= n {
            let mut c = [[0i32; 4]; R];
            for g in 0..groups {
                let p = wp.add(g * n * 4 + j * 4);
                let w0 = *p as i8 as i32;
                let w1 = *p.add(1) as i8 as i32;
                let w2 = *p.add(2) as i8 as i32;
                let w3 = *p.add(3) as i8 as i32;
                let w4 = *p.add(4) as i8 as i32;
                let w5 = *p.add(5) as i8 as i32;
                let w6 = *p.add(6) as i8 as i32;
                let w7 = *p.add(7) as i8 as i32;
                let w8 = *p.add(8) as i8 as i32;
                let w9 = *p.add(9) as i8 as i32;
                let w10 = *p.add(10) as i8 as i32;
                let w11 = *p.add(11) as i8 as i32;
                let w12 = *p.add(12) as i8 as i32;
                let w13 = *p.add(13) as i8 as i32;
                let w14 = *p.add(14) as i8 as i32;
                let w15 = *p.add(15) as i8 as i32;
                for r in 0..R {
                    let x = xp[r].add(g * 4);
                    let x0 = *x as i32;
                    let x1 = *x.add(1) as i32;
                    let x2 = *x.add(2) as i32;
                    let x3 = *x.add(3) as i32;
                    c[r][0] += x0 * w0 + x1 * w1 + x2 * w2 + x3 * w3;
                    c[r][1] += x0 * w4 + x1 * w5 + x2 * w6 + x3 * w7;
                    c[r][2] += x0 * w8 + x1 * w9 + x2 * w10 + x3 * w11;
                    c[r][3] += x0 * w12 + x1 * w13 + x2 * w14 + x3 * w15;
                }
            }
            for r in 0..R {
                out[r][j..j + 4].copy_from_slice(&c[r]);
            }
            j += 4;
        }
        while j < n {
            let mut c = [0i32; R];
            for g in 0..groups {
                let p = wp.add(g * n * 4 + j * 4);
                let w0 = *p as i8 as i32;
                let w1 = *p.add(1) as i8 as i32;
                let w2 = *p.add(2) as i8 as i32;
                let w3 = *p.add(3) as i8 as i32;
                for r in 0..R {
                    let x = xp[r].add(g * 4);
                    c[r] += *x as i32 * w0
                        + *x.add(1) as i32 * w1
                        + *x.add(2) as i32 * w2
                        + *x.add(3) as i32 * w3;
                }
            }
            for r in 0..R {
                out[r][j] = c[r];
            }
            j += 1;
        }
    }
}

fn affine_batch_r<const R: usize>(
    m: &AffineRef,
    dst: &mut [i32],
    dst_stride: usize,
    rows: &[View],
) {
    let mut tmp = [[0i32; PANEL]; R];
    let mut j = 0usize;
    while j < m.o {
        let width = imin(PANEL as i32, (m.o - j) as i32) as usize;
        dot_panel_batch::<R>(&mut tmp, rows, &m.w[j * m.n..], m.n, width);
        for r in 0..R {
            let d = [&tmp[r][..width], &[][..], &[][..]];
            let scales = [rows[r].scale, 0, 0];
            finish_multi(
                &mut dst[r * dst_stride + j..],
                &m.bias[j * 4..],
                &m.scale[j * 4..],
                &d,
                1,
                &scales,
                width,
            );
        }
        j += PANEL;
    }
}

/// 批量单路 Affine：输出按行主序写到 `dst`，行距 `dst_stride`。
fn affine_batch_apply(m: &AffineRef, dst: &mut [i32], dst_stride: usize, rows: &[View]) {
    if rows.is_empty() {
        return;
    }
    if (m.n & 3) != 0 {
        for (r, view) in rows.iter().enumerate() {
            affine_apply(m, &mut dst[r * dst_stride..], view, m.n);
        }
        return;
    }
    let mut at = 0usize;
    while at < rows.len() {
        let rem = rows.len() - at;
        let off = at * dst_stride;
        if rem >= 8 {
            affine_batch_r::<8>(m, &mut dst[off..], dst_stride, &rows[at..at + 8]);
            at += 8;
        } else if rem >= 4 {
            affine_batch_r::<4>(m, &mut dst[off..], dst_stride, &rows[at..at + 4]);
            at += 4;
        } else if rem >= 2 {
            affine_batch_r::<2>(m, &mut dst[off..], dst_stride, &rows[at..at + 2]);
            at += 2;
        } else {
            affine_apply(m, &mut dst[off..off + m.o], &rows[at], m.n);
            at += 1;
        }
    }
}

/// 三路 Affine（编码器残差上投影）：权重按面板内 lane 分块。
fn affine_triple(m: &AffineRef, dst: &mut [i32], a: &View, b: &View, c: &View, k: usize) {
    let mut x = [0i32; PANEL];
    let mut y = [0i32; PANEL];
    let mut z = [0i32; PANEL];
    let mut j = 0usize;
    while j < m.o {
        let width = imin(PANEL as i32, (m.o - j) as i32) as usize;
        let p = &m.w[j * m.n..];
        dot_panel(&mut x[..width], a.x, p, k, width);
        dot_panel(&mut y[..width], b.x, &p[width * k..], k, width);
        dot_panel(&mut z[..width], c.x, &p[2 * width * k..], k, width);
        let d = [&x[..width], &y[..width], &z[..width]];
        let scales = [a.scale, b.scale, c.scale];
        finish_multi(&mut dst[j..j + width], &m.bias[j * 4..], &m.scale[j * 4..], &d, 3, &scales, width);
        j += PANEL;
    }
}

/// 两路投影（proj: 128 + 24 列），保持面板内 lane 布局。
fn affine_proj(m: &AffineRef, dst: &mut [i32], st: &View, rel: &View, k1: usize, k2: usize) {
    let mut cached = [0i32; PANEL];
    let mut y = [0i32; PANEL];
    let mut j = 0usize;
    while j < m.o {
        let width = imin(PANEL as i32, (m.o - j) as i32) as usize;
        let p = &m.w[j * m.n..];
        dot_panel(&mut cached[..width], st.x, p, k1, width);
        dot_panel(&mut y[..width], rel.x, &p[width * k1..], k2, width);
        let d = [&cached[..width], &y[..width], &[][..]];
        let scales = [st.scale, rel.scale, 0];
        finish_multi(&mut dst[j..j + width], &m.bias[j * 4..], &m.scale[j * 4..], &d, 2, &scales, width);
        j += PANEL;
    }
}

fn norm_apply(m: &NormRef, a: &mut [i32]) {
    let n = m.n;
    let mut sum = 0i64;
    for v in &mut a[..n] {
        let lim = 128 * ONE;
        if *v > lim {
            *v = lim;
        } else if *v < -lim {
            *v = -lim;
        }
        sum += *v as i64;
    }
    let mean = divround(sum, n as i64);
    let mut var = 0i64;
    for v in &mut a[..n] {
        *v -= mean;
        var += (*v as i64) * (*v as i64) as i64;
    }
    let stdev = isqrt((var / n as i64) as u64 + 2_748_779) as i32;
    let inv = ((1i64 << (Q + 25)) + stdev as i64 / 2) / stdev as i64;
    for j in 0..n {
        let h = rsh(a[j] as i64 * inv, 25);
        let g = m.gamma[j] as i8 as i32;
        a[j] = h + rsh(h as i64 * g as i64 * m.scale as i64, WB) + m.beta_at(j);
    }
}

fn normalize_into(m: &NormRef, x: &View, vec: &mut [i32], out: &mut Row<144>) {
    for j in 0..m.n {
        vec[j] = x.x[j] as i32 * x.scale;
    }
    norm_apply(m, &mut vec[..m.n]);
    out.pack_sym(&vec[..m.n], m.n);
}

fn normalize(m: &NormRef, x: &View, out: &mut Row<144>) {
    let mut vec = [0i32; 160];
    normalize_into(m, x, &mut vec, out);
}

#[inline]
fn qc(n: i64, d: i64) -> i32 {
    ratio_const(n, d)
}

pub fn profile_at<'a>(m: &'a AcousticModel<'a>, style: usize) -> &'a Profile {
    if style == 0 { &m.common } else { &m.styles[style - 1] }
}

/// 解析并投影一个语段的所有音素（P8 只读），然后跑 4 层编码器与时长/风格头。
pub fn encode_part(
    model: &AcousticModel,
    work: &mut SynthWork,
    phones: &[u8],
    count: usize,
    en: bool,
    style: usize,
) -> bool {
    if count < 3 || count > MAX_PHONES {
        return false;
    }
    let lang = if en { &model.eng } else { &model.zh };
    let m = &model.shared;
    for i in 0..count {
        let ph = parse_phone(&phones[i * 212..]);
        if ph.id == 0 || ph.id as usize >= if en { 45 } else { 80 } || ph.tone > 5 || (ph.forced as i32) > 128 {
            return false;
        }
        for j in 0..104 {
            let v = ph.p[j];
            if (v < 0 && !(!en && j == 4 && (ph.id == 28 || ph.id == 29) && v == -6554)) || v > 16384 {
                return false;
            }
        }
        let feat = PhoneFeatures::read(&ph, en);
        let mut src = [0i32; 104];
        for j in 0..104 {
            src[j] = (ph.p[j] as i32) << (Q - 12);
        }
        let mut r104 = Row::<104>::default();
        r104.pack_sym(&src, 104);
        let mut vec = [0i32; 160];
        affine_apply(&lang.pos, &mut vec[..128], &r104.view(), 104);
        for k in 0..128 {
            let pe = lang.phone[ph.id as usize * 128 + k] as i8 as i32;
            let te = m.tone[ph.tone as usize * 128 + k] as i8 as i32;
            let pscale = i32_at(lang.phone_scale, k);
            let tscale = i32_at(m.tone_scale, k);
            let val = pe as i64 * pscale as i64 + te as i64 * tscale as i64;
            vec[k] = vec[k].wrapping_add(rsh(val, WB - Q));
        }
        work.seq[i].feat = feat;
        work.seq[i].state.pack_sym(&vec[..128], 128);
    }
    // 4 层编码器残差卷积（逐行，带滑动标准化环）。
    for layer in m.enc.iter() {
        let g = layer.gap;
        let mut have: isize = -1;
        for i in 0..count {
            let lim = (i + g).min(count - 1) as isize;
            while have < lim {
                have += 1;
                let pos = have as usize;
                let src = work.seq[pos].state.view();
                let mut row = Row::<144>::default();
                normalize(&layer.norm, &src, &mut row);
                work.enc_ring[pos & 7] = row;
            }
            let left = if i < g { View::zero() } else { work.enc_ring[(i - g) & 7].view() };
            let center = work.enc_ring[i & 7].view();
            let right = if i + g >= count { View::zero() } else { work.enc_ring[(i + g) & 7].view() };
            affine_triple(&layer.up, &mut work.enc_vec[..144], &left, &center, &right, 128);
            for j in 0..144 {
                work.enc_vec[j] = silu(work.enc_vec[j]);
            }
            let mut uprow = Row::<144>::default();
            uprow.pack_sym(&work.enc_vec[..144], 144);
            affine_apply(&layer.down, &mut work.enc_tmp[..128], &uprow.view(), 144);
            let skip = work.seq[i].state;
            for j in 0..128 {
                work.enc_tmp[j] = work.enc_tmp[j].wrapping_add(skip.x[j] as i32 * skip.scale);
            }
            work.seq[i].state.pack_sym(&work.enc_tmp[..128], 128);
        }
    }
    // 时长与风格头。
    for i in 0..count {
        let state = work.seq[i].state;
        let mut norm = [0i32; 160];
        let mut row = Row::<144>::default();
        normalize_into(&m.encnorm, &state.view(), &mut norm, &mut row);
        let mut v = [0i32; 64];
        affine_apply(&m.dur0, &mut v, &row.view(), 128);
        for x in v.iter_mut() {
            *x = silu(*x);
        }
        let mut r64 = Row::<64>::default();
        r64.pack_sym(&v, 64);
        let mut ld = [0i32; 1];
        affine_apply(&m.dur2, &mut ld, &r64.view(), 64);
        work.seq[i].time.ld = ld[0];
        let mut sv = [0i32; 64];
        affine_apply(&m.style0, &mut sv, &row.view(), 128);
        for x in sv.iter_mut() {
            *x = silu(*x);
        }
        let mut s64 = Row::<64>::default();
        s64.pack_sym(&sv, 64);
        let mut st = [0i32; 3];
        affine_apply(&m.style2, &mut st, &s64.view(), 64);
        let mut r3 = Row::<4>::default();
        r3.pack_sym(&st, 3);
        let mut mix_out = [0i32; 128];
        affine_apply(&m.mix, &mut mix_out, &r3.view(), 3);
        for k in 0..128 {
            norm[k] = norm[k].wrapping_add(mul(mix_out[k], qc(4, 10)));
        }
        work.seq[i].state.pack_sym(&norm[..128], 128);
    }
    let _ = style;
    true
}

#[derive(Clone, Copy, Default)]
pub struct PhoneFeatures {
    pub id: u8,
    pub tone: u8,
    pub forced: u8,
    pub kind: u8,
    pub flags: u32,
    pub detail: [i16; 4],
}
impl PhoneFeatures {
    fn read(p: &PhoneRow, en: bool) -> Self {
        let mut f = Self {
            id: p.id,
            tone: p.tone,
            forced: p.forced as u8,
            kind: if en { 1 } else { 0 },
            flags: 0,
            detail: [p.p[74], p.p[78], p.p[79], p.p[80]],
        };
        let start = if en { 58 } else { 72 };
        for j in start..90 {
            if p.p[j] != 0 {
                f.flags |= 1u32 << (j - 58);
            }
        }
        f
    }
    #[inline]
    pub fn at(&self, j: usize) -> i32 {
        if j == 74 {
            return (self.detail[0] as i32) << (Q - 12);
        }
        if (78..=80).contains(&j) {
            return (self.detail[j - 77] as i32) << (Q - 12);
        }
        let scale = if self.kind != 0 {
            ONE
        } else if j == 84 {
            4 * ONE
        } else if (72..=76).contains(&j) {
            2 * ONE
        } else {
            ONE
        };
        if (self.flags & (1u32 << (j - 58))) != 0 { scale } else { 0 }
    }
    pub fn initial(&self) -> bool {
        self.id >= 4 && self.id < 25
    }
    pub fn fric(&self) -> bool {
        self.id == 7 || (14..=20).contains(&self.id) || (22..=24).contains(&self.id)
    }
    pub fn eng_consonant(&self) -> bool {
        matches!(self.id, 19 | 26 | 22 | 8 | 23 | 21 | 12 | 17 | 10 | 20 | 5 | 11 | 27 | 7)
    }
}

#[derive(Clone, Copy)]
pub struct PhoneRow {
    pub id: u8,
    pub tone: u8,
    pub forced: i16,
    pub p: [i16; 104],
}
impl Default for PhoneRow {
    fn default() -> Self {
        Self { id: 0, tone: 0, forced: 0, p: [0; 104] }
    }
}

pub fn parse_phone(bytes: &[u8]) -> PhoneRow {
    let mut p = [0i16; 104];
    for j in 0..104 {
        p[j] = i16_at(&bytes[4..], j);
    }
    PhoneRow { id: bytes[0], tone: bytes[1], forced: i16_at(bytes, 1), p }
}

#[derive(Clone, Copy, Default)]
pub struct Timeline {
    pub ld: i32,
    pub d: i32,
    pub start: u16,
    pub left: u16,
    pub width: u16,
    pub begin: u16,
    pub end: u16,
    pub count: u8,
    pub first: u8,
}

#[derive(Clone, Copy)]
pub struct Encoded {
    pub feat: PhoneFeatures,
    pub state: Row<128>,
    pub time: Timeline,
}
impl Default for Encoded {
    fn default() -> Self {
        Self { feat: PhoneFeatures::default(), state: Row::default(), time: Timeline::default() }
    }
}

struct RelTables {
    duration: [i32; 129],
    width: [[i32; 129]; 2],
    decay: [i32; 42],
}
impl RelTables {
    fn new() -> Self {
        let mut duration = [0i32; 129];
        let mut width = [[0i32; 129]; 2];
        for i in 0..=128 {
            duration[i] = lnq(ratio(i as i64, 10));
            width[0][i] = lnq(ratio(i as i64, 14));
            width[1][i] = lnq(ratio(i as i64, 20));
        }
        let mut decay = [0i32; 42];
        for i in 0..42 {
            decay[i] = expq(-ratio((2 * i + 1) as i64, 6));
        }
        Self { duration, width, decay }
    }
    fn decay32(&self, distance: i32) -> i32 {
        if (distance as u32) < 84 {
            self.decay[(distance >> 1) as usize]
        } else {
            0
        }
    }
}

const VBATCH: usize = 8;

#[derive(Clone, Copy)]
struct VocBatchScratch {
    env: [[i32; 514]; VBATCH],
    corr: [[i32; 384]; VBATCH],
    hidden: [[i32; 96]; VBATCH],
    buf: [[i32; 128]; VBATCH],
    r36: [Row<36>; VBATCH],
    r96: [Row<96>; VBATCH],
    r120: [Row<120>; VBATCH],
    r128: [Row<128>; VBATCH],
    inputs: [[i32; 40]; VBATCH + 2],
    hz: [i32; VBATCH + 1],
    voiced: [i32; VBATCH],
}

const _: () = assert!(
    core::mem::size_of::<VocBatchScratch>()
        <= core::mem::size_of::<[Row<144>; 96]>() * 3
);

#[repr(C)]
pub struct SynthWork {
    pub seq: [Encoded; MAX_PHONES],
    pub count: usize,
    pub total: usize,
    rel: RelTables,
    /// 解码器分块缓冲（按 64 帧输出，输入域最多 +20 行）。
    dec_a: [Row<144>; 96],
    dec_b: [Row<144>; 96],
    dec_norm: [Row<144>; 96],
    raw_v: [[i32; 39]; 96],
    raw_stress: [i32; 96],
    raw_gain: [i32; 96],
    raw_phone: [u16; 96],
    enc_ring: [Row<144>; 8],
    enc_vec: [i32; 160],
    enc_tmp: [i32; 160],
    item_rows: [Row<144>; 96],
    voc_in: [[i32; 40]; 3],
    voc_hidden: [i32; 96],
    voc_buf: [i32; 128],
    voc_corr: [i32; 384],
    voc_env: [i32; 514],
    voc_fft: [Cplx; 512],
    voc_wave: [i32; 514],
}

impl SynthWork {
    pub fn count_used(&self) -> usize {
        self.count
    }
    /// 在指定内存原地零初始化（避免在栈上构造 ~120 KB 的大结构）。
    ///
    /// # Safety
    /// `p` 必须指向有效的、未初始化的 `SynthWork` 内存。
    pub unsafe fn init_in_place(p: *mut SynthWork) {
        unsafe {
            core::ptr::write_bytes(p, 0, 1);
            (*p).rel = RelTables::new();
        }
    }
    pub fn new() -> Self {
        Self {
            seq: [Encoded::default(); MAX_PHONES],
            count: 0,
            total: 0,
            rel: RelTables::new(),
            dec_a: [Row::default(); 96],
            dec_b: [Row::default(); 96],
            dec_norm: [Row::default(); 96],
            raw_v: [[0; 39]; 96],
            raw_stress: [0; 96],
            raw_gain: [0; 96],
            raw_phone: [0; 96],
            enc_ring: [Row::default(); 8],
            enc_vec: [0; 160],
            enc_tmp: [0; 160],
            item_rows: [Row::default(); 96],
            voc_in: [[0; 40]; 3],
            voc_hidden: [0; 96],
            voc_buf: [0; 128],
            voc_corr: [0; 384],
            voc_env: [0; 514],
            voc_fft: [Cplx::default(); 512],
            voc_wave: [0; 514],
        }
    }
}

#[inline]
fn gauss(k: i32, x: i32) -> i32 {
    if absq(x) > 5 * ONE {
        0
    } else {
        expq(-mul(k, sq(x)))
    }
}

fn en_floor(id: i32) -> i32 {
    const FLOORS: [i32; 28] = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    let _ = FLOORS;
    let q = |n: i64, d: i64| qc(n, d);
    let table = [
        q(3, 1), q(3, 1), q(3, 1), q(3, 1), q(35, 10), q(5, 1), q(285, 100), q(3, 1),
        q(46, 10), q(36, 10), q(4, 1), q(46, 10), q(46, 10), q(3, 1), q(3, 1), q(3, 1),
        q(4, 1), q(44, 10), q(3, 1), q(53, 10), q(58, 10), q(32, 10), q(48, 10), q(35, 10),
        q(3, 1), q(3, 1), q(41, 10), q(46, 10),
    ];
    if id < 28 {
        table[id as usize]
    } else if id == 43 {
        q(34, 10)
    } else if id == 44 {
        q(4, 1)
    } else {
        q(48, 10)
    }
}

fn mandarin_clock(model: &AcousticModel, work: &mut SynthWork, style: usize, first: usize) {
    let cfg = *profile_at(model, style);
    let count = work.seq.iter().take_while(|s| s.feat.id != 0 || s.time.d != 0 || s.time.ld != 0 || s.time.start != 0).count();
    let _ = count;
    let weight = qc(28, 100) + mul(qc(31, 100), imin(ONE, cfg.swing));
    let gap_rate = ratio(cfg.pause as i64, powq(cfg.speed, qc(35, 100)) as i64);
    let mut prev = 0i32;
    let mut i = first;
    while i < work.count_used() {
        let p = work.seq[i].feat;
        let id = p.id as i32;
        let ld = work.seq[i].time.ld;
        let prior = i32_at(model.zh.prior, id as usize);
        let mut rawdur = expq(clip(ld, -qc(85, 100), qc(85, 100)) + prior);
        if id >= 4 {
            let swing = mul(qc(23, 100), clip(ld, -qc(65, 100), qc(55, 100)))
                - mul(qc(64, 1000), expq(-mul(p.at(79), qc(32, 10))))
                - mul(qc(24, 1000), expq(-mul(p.at(80), qc(35, 10))));
            rawdur = mul(rawdur, expq(mul(cfg.swing, swing)));
        }
        let mut floor = if p.fric() {
            qc(445, 100)
        } else if id >= 25 {
            if p.tone == 5 { qc(475, 100) } else { qc(57, 10) }
        } else {
            qc(25, 10)
        };
        if p.at(84) != 0 {
            floor = imax(floor, if p.initial() { qc(38, 10) } else { qc(98, 10) });
        }
        let mut w = imax(rawdur, mul(floor, cfg.protect));
        if id >= 25 {
            let pair = i > 0 && work.seq[i - 1].feat.initial();
            let goal = if p.at(84) != 0 {
                qc(14, 1)
            } else if p.tone == 5 {
                qc(9, 1)
            } else if pair {
                qc(114, 10)
            } else {
                qc(97, 10)
            };
            w = imax(w, mul(goal, cfg.protect) - if pair { prev } else { 0 });
        }
        prev = w;
        let mut d = clip(nearest(ratio(imin(w, if p.initial() { qc(14, 1) } else { qc(27, 1) }) as i64, cfg.speed as i64)), 2, 42);
        if id == 1 { d = 7; }
        if id == 2 { d = 12; }
        if id == 3 {
            let refv = if p.at(89) != 0 {
                qc(13, 1)
            } else if p.at(85) != 0 || p.at(86) != 0 || p.at(87) != 0 {
                qc(31, 1)
            } else {
                qc(21, 1)
            };
            // control_profile.text 在纯计划合成路径为 false，cap 固定 52。
            let cap = 52;
            d = clip(nearest(mul(gap_rate, mul(weight, clip(rawdur, qc(4, 1), qc(39, 1))) + mul(ONE - weight, refv))), 4, cap);
        }
        if i == 1 || (i > 0 && work.seq[i - 1].feat.id == 3) {
            let onset = if id == 10 || id == 6 {
                qc(6, 1)
            } else if id == 11 {
                qc(5, 1)
            } else if id == 36 && i == 1 {
                qc(14, 1)
            } else {
                0
            };
            d = imax(d, nearest(ratio(onset as i64, cfg.speed as i64)));
        }
        work.seq[i].time.d = d;
        i += 1;
    }
}

fn english_clock(model: &AcousticModel, work: &mut SynthWork, style: usize, first: usize) {
    let cfg = *profile_at(model, style);
    let o = model.en;
    let speed = ratio(cfg.speed as i64, qc(955, 1000) as i64);
    let pause = ratio(cfg.pause as i64, qc(93, 100) as i64);
    let count = work.count_used();
    let mut words = 0i32;
    for i in 0..count {
        if work.seq[i].feat.at(64) > 0 { words += 1; }
    }
    let mut start = first;
    let mut i = first;
    while i < count {
        let p = work.seq[i].feat;
        let id = p.id as i32;
        let vowel = id >= 28;
        let prior = i32_at(model.eng.prior, id as usize);
        let mut w = expq(clip(work.seq[i].time.ld, -qc(101, 100), qc(103, 100)) + prior);
        let mut floor = en_floor(id) + if vowel && p.tone == 1 { qc(6, 10) } else { 0 };
        if i > 0 && work.seq[i - 1].feat.id < 4 && p.at(64) != 0 {
            floor = imax(floor, mul(o.minstart, if vowel { qc(66, 10) } else { qc(5, 1) }));
        }
        if vowel {
            w = mul(w, expq(mul(p.at(58) - mul(qc(32, 100), p.at(60)), o.stress)));
        }
        w = imax(w, mul(floor, o.protect));
        if words <= 3 && id >= 4 {
            w = mul(w, o.short_scale);
        }
        let mut d = clip(nearest(ratio(w as i64, mul(speed, o.rate) as i64)), 2, 37);
        if id == 16 && i > 0 && i + 1 < count && work.seq[i - 1].feat.id == 37 && p.at(65) == 0
            && work.seq[i + 1].feat.id == 26 && work.seq[i + 1].feat.at(65) != 0 && o.min_ng > 0
        {
            d = imax(d, imin(d + 4, nearest(o.min_ng)));
        }
        if id == 1 { d = 8; }
        if id == 2 { d = 11; }
        if id == 3 {
            let refv = if p.at(83) != 0 { qc(29, 1) } else { qc(15, 1) };
            let mut hold = o.gap;
            if i > 0 && i + 1 < count && p.at(81) != 0
                && imin(work.seq[i - 1].feat.at(78), work.seq[i + 1].feat.at(78)) <= qc(251, 1000)
            {
                hold = mul(hold, o.short_comma);
            }
            let cap = 44;
            d = clip(nearest(mul(mul(qc(52, 100), refv) + mul(qc(48, 100), w), mul(pause, hold))), 5, cap);
        }
        work.seq[i].time.d = d;
        if p.at(64) != 0 { start = i; }
        if p.at(65) != 0 {
            let n = i + 1 - start;
            let target = if work.seq[start].feat.at(70) != 0 {
                qc(14, 1)
            } else if n == 1 {
                qc(56, 10)
            } else if n == 2 {
                qc(96, 10)
            } else if n == 3 {
                qc(123, 10)
            } else {
                0
            };
            let mut miss = nearest(ratio(mul(target, o.protect) as i64, speed as i64));
            let mut vowel_idx: isize = -1;
            for j in start..=i {
                miss -= work.seq[j].time.d;
                if vowel_idx < 0 && work.seq[j].feat.id >= 28 {
                    vowel_idx = j as isize;
                }
            }
            if miss > 0 && vowel_idx >= 0 {
                work.seq[vowel_idx as usize].time.d += miss;
            }
        }
        i += 1;
    }
}

fn schedule_part(model: &AcousticModel, work: &mut SynthWork, style: usize, en: bool, keep: usize) -> bool {
    if keep == 0 {
        if en {
            english_clock(model, work, style, 0);
        } else {
            mandarin_clock(model, work, style, 0);
        }
    }
    let count = work.count_used();
    let mut total: i32 = if keep > 0 { work.seq[keep].time.start as i32 } else { 0 };
    for i in keep..count {
        let forced = work.seq[i].feat.forced as i32;
        if forced != 0 {
            work.seq[i].time.d = forced;
        }
        let d = work.seq[i].time.d;
        if d < 1 || d > 128 {
            return false;
        }
        work.seq[i].time.start = total as u16;
        total += d;
        work.seq[i].time.left = work.seq[i].time.start;
        work.seq[i].time.width = d as u16;
        work.seq[i].time.count = 0;
    }
    work.total = total as usize;
    if en {
        let mut start = keep;
        for i in keep..count {
            if work.seq[i].feat.at(64) != 0 || work.seq[i].feat.id < 4 {
                start = i;
            }
            if work.seq[i].feat.at(65) != 0 || work.seq[i].feat.id < 4 {
                let last = work.seq[i].time.start as i32 + work.seq[i].time.d;
                let left0 = work.seq[start].time.start;
                for k in start..=i {
                    work.seq[k].time.left = left0;
                    work.seq[k].time.width = (last - left0 as i32) as u16;
                }
            }
        }
    } else {
        let mut start = 1usize;
        let mut first = -1i32;
        let mut vowels = 0i32;
        for i in 1..count {
            if work.seq[i].feat.initial() && i + 1 < count {
                work.seq[i].time.width = work.seq[i].time.width.wrapping_add(work.seq[i + 1].time.d as u16);
            }
            if work.seq[i - 1].feat.initial() {
                work.seq[i].time.left = work.seq[i].time.left.wrapping_sub(work.seq[i - 1].time.d as u16);
                work.seq[i].time.width = work.seq[i].time.width.wrapping_add(work.seq[i - 1].time.d as u16);
            }
            if work.seq[i].feat.id >= 25 {
                if first < 0 { first = i as i32; }
                vowels += 1;
            }
            if work.seq[i].feat.id == 2 || work.seq[i].feat.id == 3 {
                if vowels > 0 {
                    for k in start..i {
                        work.seq[k].time.begin = work.seq[start].time.start;
                        work.seq[k].time.end = work.seq[i].time.start;
                        work.seq[k].time.first = first as u8;
                        work.seq[k].time.count = vowels as u8;
                    }
                }
                start = i + 1;
                first = -1;
                vowels = 0;
            }
        }
    }
    true
}

fn relative(work: &SynthWork, model: &AcousticModel, en: bool, idx: usize, t: i32, f: &mut [i32; 24]) {
    let p = work.seq[idx].feat;
    let a = work.seq[idx].time;
    let d = a.d;
    let start = a.start as i32;
    let left = a.left as i32;
    let width = a.width as i32;
    let st = 2 * (t - start) + 1;
    let ed = 2 * d - st;
    let (u, r) = {
        let u = (st * ONE + d) / (2 * d);
        let sr = 2 * (t - left) + 1;
        let r = if (sr as u32) <= 4095 {
            (sr * ONE + width) / (2 * width)
        } else {
            ratio(sr as i64, 2 * width as i64)
        };
        (u, r)
    };
    f[0] = u;
    f[1] = ONE - u;
    f[2] = sinpi(2 * u);
    f[3] = cospi(2 * u);
    f[4] = sinpi(u);
    f[5] = work.rel.duration[d as usize];
    f[6] = work.rel.decay32(st);
    f[7] = work.rel.decay32(ed);
    f[8] = imin(ONE, (st * ONE + 6) / 12);
    f[9] = imin(ONE, (ed * ONE + 6) / 12);
    f[10] = r;
    f[11] = ONE - r;
    f[12] = sinpi(r);
    f[13] = sinpi(2 * r);
    f[14] = cospi(2 * r);
    f[15] = if (width as u32) <= 128 {
        work.rel.width[en as usize][width as usize]
    } else {
        lnq(ratio(width as i64, if en { 20 } else { 14 }))
    };
    f[16] = if p.id as i32 >= if en { 28 } else { 25 } { ONE } else { 0 };
    if en {
        f[17] = p.at(58);
        f[18] = p.at(60);
        f[19] = p.at(69);
        f[20] = mul(2 * u - ONE, p.at(58));
        f[21] = mul(p.at(64), ONE - u);
        f[22] = mul(p.at(65), u);
        f[23] = mul(p.at(73), r);
    } else {
        let rad = 2 * r - ONE;
        f[17] = mul(p.at(84), r);
        f[18] = p.at(72) + mul(p.at(73), rad) + mul(p.at(74), sq(rad)) - mul(p.at(75), rad) - p.at(76) / 2;
        for k in 0..5 {
            f[19 + k] = mul(p.at(72 + k), rad);
        }
    }
    let _ = model;
}

fn chinese_accent(
    model: &AcousticModel,
    work: &SynthWork,
    cfg: &Profile,
    phone_idx: usize,
    t: i32,
    semis: &mut i32,
    change: &mut i32,
) {
    let _ = model;
    *semis = 0;
    *change = 0;
    let a = work.seq[phone_idx].time;
    if a.count == 0 {
        return;
    }
    let p = work.seq[phone_idx].feat;
    let question = work.seq[a.first as usize].feat.at(85);
    let excited = work.seq[a.first as usize].feat.at(86);
    let x = ratio(
        (t as i64 - a.begin as i64) * a.count as i64,
        (a.end as i64 - a.begin as i64) as i64,
    );
    let n = a.count as i32 * ONE;
    let onset = gauss(qc(86, 100), x - imin(qc(92, 100), mul(n, qc(42, 100))));
    let end = gauss(qc(97, 100), n - x - qc(23, 100));
    let peak = gauss(qc(65, 100), x - imax(n - qc(14, 10), ONE));
    let weak = if p.tone == 5 { ONE } else { 0 };
    let mut semi = mul(qc(85, 100) + mul(qc(28, 100), excited), onset)
        + mul(qc(35, 100) + mul(qc(32, 100), excited), peak)
        + mul(qc(34, 100) + mul(qc(9, 10), question) + mul(qc(7, 10), excited), end)
        + mul(qc(24, 100), cospi(x - qc(5, 10)))
        - mul(qc(32, 100), weak);
    let mut chg = mul(qc(85, 1000), onset)
        + mul(qc(68, 1000), peak)
        + mul(qc(48, 1000) + mul(qc(4, 100), excited), end)
        + mul(qc(24, 1000), cospi(x - qc(48, 100)))
        - mul(qc(26, 1000), weak);
    semi = mul(semi, cfg.joy);
    chg = mul(chg, cfg.joy);
    *semis = semi;
    *change = chg;
}

fn english_accent(
    o: &English,
    cfg: &Profile,
    p: &PhoneFeatures,
    r: i32,
    semis: &mut i32,
    change: &mut i32,
) {
    let joy = ratio(cfg.joy as i64, qc(154, 100) as i64);
    let stressed = mul(p.at(58), ONE - p.at(69) / 2);
    let shape = (stressed - qc(34, 100)) / 2
        + mul(
            mul(
                p.at(73),
                mul(p.at(79), qc(16, 10)) + mul(qc(46, 100), p.at(80)) - qc(45, 100),
            ),
            r,
        )
        + mul(p.at(72), qc(26, 100));
    let g = mul(o.curve, ratio(cfg.express as i64, qc(116, 100) as i64));
    let mut accent = mul(
        joy,
        qc(48, 100)
            + mul(qc(78, 100), stressed)
            + mul(qc(55, 100), mul(p.at(80), p.at(73)))
            + mul(qc(42, 100), ONE - p.at(74)),
    );
    let arc = sinpi(r) - qc(6, 10);
    let edge = mul(p.at(72), qc(28, 100))
        + mul(
            mul(p.at(73), p.at(79) / 2 + mul(p.at(80), qc(34, 100)) - qc(2, 10)),
            r,
        );
    let shape2 = mul(qc(48, 100) + mul(qc(52, 100), stressed), arc)
        + mul(qc(48, 100), stressed - qc(35, 100))
        + edge;
    accent += mul(mul(o.swing, ONE + joy / 4), shape2);
    let semis_v = if p.id >= 4 { mul(g, shape) + accent } else { 0 };
    let change_v = mul(o.soft, p.at(69) + mul(qc(35, 100), p.at(60)))
        + mul(joy / 8, p.at(58))
        + if p.id >= 4 { o.level } else { 0 };
    *semis = semis_v;
    *change = change_v;
}

fn standard(
    model: &AcousticModel,
    work: &SynthWork,
    style: usize,
    en: bool,
    pitch: i32,
    clarity: i32,
    phone_idx: usize,
    t: i32,
    head: &[i32; 39],
    out: &mut [i32; 39],
    stress: &mut i32,
    gain: &mut i32,
) {
    let m = &model.shared;
    let cfg = *profile_at(model, style);
    let o = model.en;
    let p = work.seq[phone_idx].feat;
    let mut h0 = head[0];
    if en {
        h0 = mul(
            h0,
            mul(ratio(cfg.express as i64, qc(116, 100) as i64), o.contrast),
        );
        let tt = work.seq[phone_idx].time;
        let position = ratio(
            (2 * (t - tt.left as i32) + 1) as i64,
            (2 * tt.width as i32) as i64,
        );
        english_accent(&o, &cfg, &p, position, stress, gain);
    } else {
        let cadence = mul(qc(15, 100), p.at(77))
            + mul(qc(24, 100), mul(p.at(78), p.at(85)))
            + mul(qc(11, 100), p.at(86));
        h0 = mul(h0, cfg.express) + mul(cadence, cfg.cadence);
        chinese_accent(model, work, &cfg, phone_idx, t, stress, gain);
    }
    out[0] = mul(h0, i32_at(m.sd, 0)) + i32_at(m.mean, 0) + pitch;
    out[1] = clip(mul(head[1], m.vuv_gain), qc(-7, 1), qc(7, 1));
    out[2] = mul(head[2], i32_at(m.sd, 2)) + i32_at(m.mean, 2);
    for j in 3..38 {
        out[j] = mul(mul(head[j], i32_at(m.sd, j)), clarity) + i32_at(m.mean, j);
    }
    out[38] = mul(head[38], i32_at(m.sd, 38)) + i32_at(m.mean, 38);
    if !en {
        let soft = if p.tone == 5 { mul(qc(55, 1000), cfg.soft) } else { 0 }
            + if p.fric() { mul(qc(52, 1000), cfg.bright) } else { 0 };
        out[2] += soft;
        out[38] += soft;
    }
}

fn decoder_residual(
    block: &ResidualRef,
    left: &View,
    center: &View,
    right: &View,
    skip: &View,
) -> Row<144> {
    let mut z = [0i32; 144];
    for j in 0..144 {
        let v = (left.scale as i64) * left.x.get(j).copied().unwrap_or(0) as i64 * block.dw_weight(0, j) as i64
            + (center.scale as i64) * center.x.get(j).copied().unwrap_or(0) as i64 * block.dw_weight(1, j) as i64
            + (right.scale as i64) * right.x.get(j).copied().unwrap_or(0) as i64 * block.dw_weight(2, j) as i64;
        z[j] = rsh(v.wrapping_mul(block.dw_scale_at(j) as i64), 26);
    }
    let mut packed = Row::<144>::default();
    packed.pack_sym(&z, 144);
    let mut up = [0i32; 64];
    affine_apply(&block.up, &mut up, &packed.view(), 144);
    for x in up.iter_mut() {
        *x = silu(*x);
    }
    let mut r64 = Row::<64>::default();
    r64.pack_sym(&up, 64);
    let mut out = [0i32; 144];
    affine_apply(&block.down, &mut out, &r64.view(), 64);
    for j in 0..144 {
        out[j] = out[j].wrapping_add(skip.get(j));
    }
    let mut res = Row::<144>::default();
    res.pack_sym(&out, 144);
    res
}

fn decode_layer(
    block: &ResidualRef,
    g: usize,
    src: &[Row<144>],
    norm: &mut [Row<144>],
    dst: &mut [Row<144>],
    in_lo: usize,
    in_hi: usize,
    out_lo: usize,
    out_hi: usize,
    n_total: usize,
) {
    let in_len = in_hi - in_lo;
    for q in 0..in_len {
        let mut row = Row::<144>::default();
        normalize(&block.norm, &src[q].view(), &mut row);
        norm[q] = row;
    }
    for p in out_lo..out_hi {
        let left = if p >= g && p - g >= in_lo && p - g < in_hi {
            norm[p - g - in_lo].view()
        } else {
            View::zero()
        };
        let center = norm[p - in_lo].view();
        let right = if p + g >= in_lo && p + g < in_hi && p + g < n_total {
            norm[p + g - in_lo].view()
        } else {
            View::zero()
        };
        let skip = src[p - in_lo].view();
        dst[p - out_lo] = decoder_residual(block, &left, &center, &right, &skip);
    }
}

fn decode_finalize(
    model: &AcousticModel,
    work: &mut SynthWork,
    style: usize,
    en: bool,
    a: usize,
    b: usize,
    out: &mut [Frame; 64],
) -> usize {
    let n = work.total;
    if a >= b || b > n {
        return 0;
    }
    let cfg = *profile_at(model, style);
    let o = model.en;
    let rate = if en {
        mul(ratio(cfg.pitch as i64, qc(1026, 1000) as i64), o.pitch_center)
    } else {
        cfg.pitch
    };
    let pitch = ratio(lnq(rate) as i64, qc(32925287, 100000000) as i64);
    let clarity = if en {
        mul(ratio(cfg.clarity as i64, qc(112, 100) as i64), o.detail)
    } else {
        cfg.clarity
    };
    let high = ratio(
        (lnq(if en { 336 * ONE } else { 317 * ONE }) - qc(495309067, 100000000)) as i64,
        qc(32925287, 100000000) as i64,
    );
    let r_lo = a.saturating_sub(5);
    let r_hi = (b + 5).min(n);
    let gaps = [1usize, 2, 4, 2, 1];
    let mut out_dom = [(0usize, 0usize); 5];
    let mut in_dom = [(0usize, 0usize); 5];
    out_dom[4] = (r_lo, r_hi);
    for bi in (0..5).rev() {
        let g = gaps[bi];
        let lo = out_dom[bi].0.saturating_sub(g);
        let hi = (out_dom[bi].1 + g).min(n);
        in_dom[bi] = (lo, hi);
        if bi > 0 {
            out_dom[bi - 1] = (lo, hi);
        }
    }
    let (in_lo, in_hi) = in_dom[0];
    // 生成解码器输入 item（相对特征 + 缓存音素投影）。
    {
        let mut phone = 0usize;
        let mut cached = [0i32; 144];
        let mut prev_phone = usize::MAX;
        let mut f24 = [0i32; 24];
        let m_proj = model.shared.proj;
        for k in in_lo..in_hi {
            while phone + 1 < work.count && work.seq[phone + 1].time.start as usize <= k {
                phone += 1;
            }
            relative(work, model, en, phone, k as i32, &mut f24);
            let mut rel = Row::<24>::default();
            rel.pack_sym(&f24, 24);
            let st = work.seq[phone].state.view();
            let relv = rel.view();
            let need = phone != prev_phone || k == 0;
            prev_phone = phone;
            let mut out = [0i32; 144];
            let mut j = 0usize;
            while j < m_proj.o {
                let width = imin(PANEL as i32, (m_proj.o - j) as i32) as usize;
                let p = &m_proj.w[j * m_proj.n..];
                if need {
                    let mut cp = [0i32; PANEL];
                    dot_panel(&mut cp[..width], st.x, p, 128, width);
                    cached[j..j + width].copy_from_slice(&cp[..width]);
                }
                let mut y = [0i32; PANEL];
                dot_panel(&mut y[..width], relv.x, &p[width * 128..], 24, width);
                let d = [&cached[j..j + width], &y[..width], &[][..]];
                let scales = [st.scale, relv.scale, 0];
                finish_multi(&mut out[j..j + width], &m_proj.bias[j * 4..], &m_proj.scale[j * 4..], &d, 2, &scales, width);
                j += PANEL;
            }
            let mut item = Row::<144>::default();
            item.pack_sym(&out, 144);
            work.item_rows[k - in_lo] = item;
        }
    }
    // 5 层解码器残差卷积。
    {
        let SynthWork { item_rows, dec_a, dec_b, dec_norm, .. } = work;
        for b in 0..5 {
            let g = gaps[b];
            let (il, ih) = in_dom[b];
            let (ol, oh) = out_dom[b];
            let src_len = ih - il;
            let dst_len = oh - ol;
            if b == 0 {
                decode_layer(&model.shared.dec[b], g, &item_rows[..src_len], &mut dec_norm[..src_len], &mut dec_a[..dst_len], il, ih, ol, oh, n);
            } else if b % 2 == 1 {
                decode_layer(&model.shared.dec[b], g, &dec_a[..src_len], &mut dec_norm[..src_len], &mut dec_b[..dst_len], il, ih, ol, oh, n);
            } else {
                decode_layer(&model.shared.dec[b], g, &dec_b[..src_len], &mut dec_norm[..src_len], &mut dec_a[..dst_len], il, ih, ol, oh, n);
            }
        }
    }
    // dec_a 存最终 5 层输出（b=4 写入 dec_a）。
    let r_len = r_hi - r_lo;
    let mut head = [0i32; 39];
    for pos in r_lo..r_hi {
        let mut ph = 0usize;
        while ph + 1 < work.count && work.seq[ph + 1].time.start as usize <= pos {
            ph += 1;
        }
        let mut nvec = [0i32; 160];
        let mut nrow = Row::<144>::default();
        let final_view = work.dec_a[pos - r_lo].view();
        normalize_into(&model.shared.decnorm, &final_view, &mut nvec, &mut nrow);
        affine_apply(&model.shared.head, &mut head, &nrow.view(), 144);
        let mut out = [0i32; 39];
        let mut stress = 0;
        let mut gain = 0;
        standard(model, work, style, en, pitch, clarity, ph, pos as i32, &head, &mut out, &mut stress, &mut gain);
        work.raw_v[pos - r_lo] = out;
        work.raw_stress[pos - r_lo] = stress;
        work.raw_gain[pos - r_lo] = gain;
        work.raw_phone[pos - r_lo] = ph as u16;
    }
    let _ = r_len;
    // 平滑/整形并输出 [a, b)。
    for k in a..b {
        let total = work.total;
        let smooth = |arr: &[i32], radius: i32| -> i32 {
            let mut s = 0i64;
            for off in -radius..=radius {
                let kk = clip(k as i32 + off, 0, total as i32 - 1) as usize;
                s += (radius + 1 - absq(off)) as i64 * arr[kk - r_lo] as i64;
            }
            divround(s, ((radius + 1) * (radius + 1)) as i64)
        };
        let semi = smooth(&work.raw_stress, 5);
        let radius = if en { 3 } else { 5 };
        let mut delta = smooth(&work.raw_gain, radius);
        let phone_idx = work.raw_phone[k - r_lo] as usize;
        if en && work.seq[phone_idx].feat.eng_consonant() {
            delta += model.en.consonants;
        }
        let (rlo, rko) = (r_lo, k - r_lo);
        let _ = rlo;
        let mut shaped = work.raw_v[rko];
        let denom = 12 * qc(32925287, 100000000);
        shaped[0] += mul(semi, ratio(LN2 as i64, denom as i64));
        shaped[0] -= mul(imax(0, shaped[0] - high), if en { qc(72, 100) } else { qc(64, 100) });
        shaped[2] += ratio(delta as i64, qc(244188, 100000) as i64);
        shaped[38] += ratio(delta as i64, qc(245, 100) as i64);
        let mut x = work.raw_v[rko];
        x[0] = shaped[0];
        x[2] = shaped[2];
        x[38] = shaped[38];
        if en && work.seq[phone_idx].feat.id >= 4 {
            let u_idx = clip(k as i32 - 3, 0, total as i32 - 1) as usize - r_lo;
            let w_idx = clip(k as i32 + 3, 0, total as i32 - 1) as usize - r_lo;
            for j in 3..25 {
                let v = work.raw_v[rko][j];
                let u = work.raw_v[u_idx][j];
                let w = work.raw_v[w_idx][j];
                x[j] = v + mul(model.en.emphasis, clip(v - (u + w) / 2, -ONE, ONE));
            }
        }
        let tt = work.seq[phone_idx].time;
        let p = work.seq[phone_idx].feat;
        if p.id == 3 && tt.d >= 6 {
            let cfg = profile_at(model, style);
            let aa = k as i32 - tt.start as i32;
            let edge = imin(aa + 1, tt.d - aa);
            let w = mul(cfg.quiet, (ONE - cospi(imin(ONE, ratio((2 * edge - 1) as i64, 7)))) / 2);
            x[1] += mul(w, imin(qc(-63, 10) - x[1], 0));
            x[2] += mul(w, imin(qc(-191, 100) - x[2], 0));
            x[38] += mul(w, imin(qc(-155, 100) - x[38], 0));
            for j in 3..38 {
                x[j] = mul(x[j], ONE - mul(w, qc(84, 100)));
            }
        }
        let mut f = Frame::default();
        for j in 0..39 {
            f.v[j] = to10(x[j]);
        }
        out[k - a] = f;
    }
    b - a
}

#[derive(Clone, Copy)]
pub struct Frame {
    pub v: [i16; 39],
}
impl Default for Frame {
    fn default() -> Self {
        Self { v: [0; 39] }
    }
}

pub struct VocState {
    pub phase: u32,
    pub rng: u32,
    pub time: i32,
    pub exc: [i32; 200],
    pub tail: [i32; 200],
}
impl VocState {
    pub fn new() -> Self {
        let mut s = Self { phase: 0, rng: 0x96ef_4e35, time: 0, exc: [0; 200], tail: [0; 200] };
        s.reset();
        s
    }
    pub fn reset(&mut self) {
        self.phase = 0;
        self.rng = 0x96ef_4e35;
        self.time = 0;
        self.exc = [0; 200];
        self.tail = [0; 200];
    }
    #[inline]
    fn random(&mut self) -> i32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        let t = (x & 0x00ff_00ffu32).wrapping_add((x >> 8) & 0x00ff_00ff);
        let u = t.wrapping_add(t >> 16) & 65535;
        (u as i32 - 510) * 35473
    }
}

#[inline]
fn voc_pitch(f: &Frame) -> i32 {
    expq(clip(
        mul(from10(f.v[0]), qc(32925287, 100000000)) + qc(495309067, 100000000),
        qc(385, 100),
        qc(62, 10),
    ))
}

fn voc_input(voc: &VocModel, f: &Frame, x: &mut [i32; 40]) {
    x[0] = mul(from10(f.v[0]) - voc.mu_at(0), voc.inv_at(0));
    x[1] = 2 * sigmoid(from10(f.v[1])) - ONE;
    x[2] = mul(from10(f.v[2]) - voc.mu_at(1), voc.inv_at(1));
    for k in 3..38 {
        x[k] = from10(f.v[k]);
    }
    x[38] = mul(from10(f.v[38]) - voc.mu_at(2), voc.inv_at(2));
    x[39] = 0;
}

#[inline]
fn voc_band(a: &[i32], j: usize) -> i32 {
    let idx = imin((j >> 1) as i32, 127) as usize;
    let v = a[idx];
    if (j & 1) == 0 || j >= 255 {
        v
    } else {
        (v + a[(j >> 1) + 1] + 1) >> 1
    }
}

fn voc_excite(voc: &VocModel, state: &mut VocState, start: i32, end: i32) {
    let step0 = ((start as i64 * 8192 + 8000) / 16000) as i32;
    let amp0 = isqrt((ratio(16000 * ONE as i64, start as i64) as u64) * ONE as u64) as i32;
    let step_end = ((end as i64 * 8192 + 8000) / 16000) as i32;
    let amp_end = isqrt((ratio(16000 * ONE as i64, end as i64) as u64) * ONE as u64) as i32;
    let mut step = step0;
    let mut amp = amp0;
    let ds = (step_end - step0) / 200;
    let da = (amp_end - amp0) / 200;
    let mut phase = state.phase;
    for j in 0..200 {
        step += ds;
        amp += da;
        phase = phase.wrapping_add(step as u32);
        let d = if phase > 0x8000_0000 { 0u32.wrapping_sub(phase) } else { phase };
        let mut value = 0i32;
        if d < (step as u32).wrapping_mul(8) {
            let b = (((d as u64) << 17) / step as u32 as u64) as u32;
            let i = (b >> 10) as usize;
            let x = voc.pulse_at(i);
            let y = voc.pulse_at(i + 1);
            value = mul(x + rsh((y - x) as i64 * (b & 1023) as i64, 10), amp);
        }
        state.exc[j] = value;
    }
    state.phase = phase;
}

fn voc_render(
    voc: &VocModel,
    state: &mut VocState,
    voc_fft: &mut [Cplx; 512],
    voc_wave: &mut [i32; 514],
    env: &[i32; 514],
    corr: &[i32; 384],
    hz0: i32,
    hz1: i32,
    voiced: i32,
    emit: &mut impl FnMut(&[i16]),
) {
    if state.time == 0 {
        voc_excite(voc, state, hz0, hz0);
    }
    for j in 0..200 {
        voc_wave[j] = mul(state.exc[j], voc.win_at(j));
    }
    voc_excite(voc, state, hz0, hz1);
    for j in 0..200 {
        voc_wave[j + 200] = mul(state.exc[j], voc.win_at(j + 200));
    }
    for j in 400..512 {
        voc_wave[j] = 0;
    }
    real32(voc_fft, &voc_wave[0..512]);
    let v = voiced;
    let mut bound = 0u32;
    for j in 0..257 {
        let h = mul(
            expq(clip(env[j] + voc_band(corr, j), qc(-128, 10), qc(14, 10))),
            v,
        );
        let g0 = mul(
            expq(clip(
                env[j] + voc_band(&corr[128..256], j),
                qc(-128, 10),
                qc(14, 10),
            )),
            ONE - mul(v, ONE - voc.damp_at(j)),
        );
        let g = mul(g0, voc.noise);
        let ph = env[257 + j] + voc_band(&corr[256..384], j);
        let angle = ((ph as i64 * 683565276) >> 19) as u32;
        let re = rsh(h as i64 * cos30(angle) as i64, 30);
        let im = rsh(h as i64 * sin30(angle) as i64, 30);
        let a = product(voc_fft[j], Cplx { r: re, i: im });
        let nr = state.random();
        let ni = state.random();
        let b = add_mix(a.r, mul_safe(nr, g));
        let d = add_mix(a.i, mul_safe(ni, g));
        let d = if j == 0 || j == 256 { 0 } else { d };
        voc_wave[j] = b;
        voc_wave[j + 257] = d;
        bound |= (b as u32).wrapping_add(1 << 27) | (d as u32).wrapping_add(1 << 27);
    }
    inverse32(voc_fft, &voc_wave[..], bound);
    let mut pcm = [0i16; 200];
    for j in 0..200 {
        let y = state.tail[j].wrapping_add(mul(voc_fft[j].r, voc.win_at(j)));
        state.tail[j] = mul(voc_fft[j + 200].r, voc.win_at(j + 200));
        pcm[j] = clip(rsh(y as i64, Q - 15), -32768, 32767) as i16;
    }
    state.time += 1;
    emit(&pcm);
}

fn voc_process_batch(
    voc: &VocModel,
    state: &mut VocState,
    work: &mut SynthWork,
    prev: Option<&Frame>,
    frames: &[Frame],
    next: Option<&Frame>,
    emit: &mut impl FnMut(&[i16]),
) {
    let w = frames.len();
    if w == 0 {
        return;
    }
    let wp = work as *mut SynthWork;
    let scratch: &mut VocBatchScratch =
        unsafe { &mut *core::ptr::addr_of_mut!((*wp).dec_a).cast::<VocBatchScratch>() };
    let VocBatchScratch {
        env,
        corr,
        hidden,
        buf,
        r36,
        r96,
        r120,
        r128,
        inputs,
        hz,
        voiced,
    } = scratch;
    for i in 0..w + 2 {
        let f = if i == 0 {
            prev
        } else if i <= w {
            Some(&frames[i - 1])
        } else {
            next
        };
        if let Some(f) = f {
            voc_input(voc, f, &mut inputs[i]);
        } else {
            inputs[i] = [0; 40];
        }
    }
    for i in 0..w {
        hz[i] = voc_pitch(&frames[i]);
        voiced[i] = (inputs[i + 1][1] + ONE) / 2;
    }
    hz[w] = match next {
        Some(f) => voc_pitch(f),
        None => hz[w - 1],
    };

    {
        for i in 0..w {
            r36[i].pack_sym(&inputs[i + 1][2..38], 36);
        }
        let mut views = [View::zero(); VBATCH];
        for i in 0..w {
            views[i] = r36[i].view();
        }
        let env_flat =
            unsafe { core::slice::from_raw_parts_mut(env.as_mut_ptr().cast::<i32>(), w * 514) };
        affine_batch_apply(&voc.basis, env_flat, 514, &views[..w]);
    }

    let mut buf120 = [0i32; 120];
    {
        for i in 0..w {
            for k in 0..3 {
                for j in 0..40 {
                    buf120[40 * k + j] = clip(inputs[i + k][j], -5 * ONE, 5 * ONE);
                }
            }
            r120[i].pack_sym(&buf120, 120);
        }
        let mut views = [View::zero(); VBATCH];
        for i in 0..w {
            views[i] = r120[i].view();
        }
        let hidden_flat =
            unsafe { core::slice::from_raw_parts_mut(hidden.as_mut_ptr().cast::<i32>(), w * 96) };
        affine_batch_apply(&voc.stem, hidden_flat, 96, &views[..w]);
    }

    for block in voc.block.iter() {
        {
            for i in 0..w {
                buf[i][..96].copy_from_slice(&hidden[i]);
                norm_apply(&block.norm, &mut buf[i][..96]);
                r96[i].pack_sym(&buf[i][..96], 96);
            }
            let mut views = [View::zero(); VBATCH];
            for i in 0..w {
                views[i] = r96[i].view();
            }
            let buf_up =
                unsafe { core::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<i32>(), w * 128) };
            affine_batch_apply(&block.up, buf_up, 128, &views[..w]);
        }
        {
            for i in 0..w {
                for x in buf[i].iter_mut() {
                    *x = silu(*x);
                }
                r128[i].pack_sym(&buf[i], 128);
            }
            let mut views = [View::zero(); VBATCH];
            for i in 0..w {
                views[i] = r128[i].view();
            }
            let buf_dn =
                unsafe { core::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<i32>(), w * 96) };
            affine_batch_apply(&block.down, buf_dn, 96, &views[..w]);
            for i in 0..w {
                for j in 0..96 {
                    hidden[i][j] = hidden[i][j].wrapping_add(buf_dn[i * 96 + j]);
                }
            }
        }
    }
    {
        for i in 0..w {
            norm_apply(&voc.norm, &mut hidden[i]);
            r96[i].pack_sym(&hidden[i], 96);
        }
        let mut views = [View::zero(); VBATCH];
        for i in 0..w {
            views[i] = r96[i].view();
        }
        let corr_flat =
            unsafe { core::slice::from_raw_parts_mut(corr.as_mut_ptr().cast::<i32>(), w * 384) };
        affine_batch_apply(&voc.head, corr_flat, 384, &views[..w]);
    }

    let voc_fft = unsafe { &mut *core::ptr::addr_of_mut!((*wp).voc_fft) };
    let voc_wave = unsafe { &mut *core::ptr::addr_of_mut!((*wp).voc_wave) };
    for i in 0..w {
        voc_render(
            voc,
            state,
            voc_fft,
            voc_wave,
            &env[i],
            &corr[i],
            hz[i],
            hz[i + 1],
            voiced[i],
            emit,
        );
    }
}

pub struct Engine<'a> {
    pub model: AcousticModel<'a>,
    pub voc: VocModel<'a>,
    pub work: SynthWork,
    pub lex: &'a [u8],
    pub scratch: crate::text::TextScratch,
    pub vs: VocState,
    voc_prev: Option<Frame>,
    voc_buf: [Frame; VBATCH],
    voc_len: usize,
}

impl<'a> Engine<'a> {
    pub fn new(
        acoustic: &'a [u8],
        vocoder: &'a [u8],
        speaker: &'a [u8],
        signature: &[u8; 8],
        lexicon: &'a [u8],
    ) -> Option<Self> {
        Some(Self {
            model: AcousticModel::load(acoustic, speaker, signature)?,
            voc: VocModel::load(vocoder)?,
            work: SynthWork::new(),
            lex: lexicon,
            scratch: crate::text::TextScratch::new(),
            vs: VocState::new(),
            voc_prev: None,
            voc_buf: [Frame::default(); VBATCH],
            voc_len: 0,
        })
    }

    /// 在提供的堆内存里原地初始化引擎，避免在栈上临时构造大对象。
    ///
    /// # Safety
    /// `dst` 必须指向有效的、未初始化的 `MaybeUninit<Engine>`。
    pub unsafe fn init_in_place(
        dst: *mut core::mem::MaybeUninit<Engine<'a>>,
        acoustic: &'a [u8],
        vocoder: &'a [u8],
        speaker: &'a [u8],
        signature: &[u8; 8],
        lexicon: &'a [u8],
    ) -> Option<&'a mut Engine<'a>> {
        let model = AcousticModel::load(acoustic, speaker, signature)?;
        let voc = VocModel::load(vocoder)?;
        unsafe {
            let base = dst as *mut Engine<'a>;
            core::ptr::addr_of_mut!((*base).model).write(model);
            core::ptr::addr_of_mut!((*base).voc).write(voc);
            SynthWork::init_in_place(core::ptr::addr_of_mut!((*base).work));
            core::ptr::addr_of_mut!((*base).lex).write(lexicon);
            crate::text::TextScratch::init_in_place(core::ptr::addr_of_mut!((*base).scratch));
            core::ptr::addr_of_mut!((*base).vs).write(VocState::new());
            core::ptr::addr_of_mut!((*base).voc_prev).write(None);
            core::ptr::addr_of_mut!((*base).voc_buf).write([Frame::default(); VBATCH]);
            core::ptr::addr_of_mut!((*base).voc_len).write(0);
            Some(&mut *base)
        }
    }

    fn voc_push<F: FnMut(&[i16])>(&mut self, f: Frame, emit: &mut F) {
        if self.voc_len == VBATCH {
            let frames = self.voc_buf;
            let prev = self.voc_prev;
            voc_process_batch(&self.voc, &mut self.vs, &mut self.work, prev.as_ref(), &frames, Some(&f), emit);
            self.voc_prev = Some(frames[VBATCH - 1]);
            self.voc_buf[0] = f;
            self.voc_len = 1;
        } else {
            self.voc_buf[self.voc_len] = f;
            self.voc_len += 1;
        }
    }

    fn voc_finish<F: FnMut(&[i16])>(&mut self, emit: &mut F) {
        if self.voc_len > 0 {
            let frames = self.voc_buf;
            let len = self.voc_len;
            let prev = self.voc_prev;
            voc_process_batch(&self.voc, &mut self.vs, &mut self.work, prev.as_ref(), &frames[..len], None, emit);
            self.voc_prev = Some(frames[len - 1]);
            self.voc_len = 0;
        }
    }

    /// 合成一个 P8 计划，把 PCM 以 200 点为一块交给 `emit`。
    pub fn say_plan<F: FnMut(&[i16])>(&mut self, plan: &[u8], emit: &mut F) -> bool {
        if plan.len() < 16 || &plan[..8] != b"CH8P0001" {
            return false;
        }
        let style = le_i32(&plan[8..12]);
        let parts = le_i32(&plan[12..16]);
        if !(0..=3).contains(&style) || parts < 1 {
            return false;
        }
        self.vs.reset();
        self.voc_prev = None;
        self.voc_len = 0;
        let mut off = 16usize;
        let mut last_of_part: Option<Frame> = None;
        let mut frames = [Frame::default(); 64];
        for pidx in 0..parts as usize {
            if off + 20 > plan.len() {
                return false;
            }
            let en = le_i32(&plan[off..off + 4]) != 0;
            let _left = le_i32(&plan[off + 4..off + 8]);
            let _right = le_i32(&plan[off + 8..off + 12]);
            let pause = le_i32(&plan[off + 12..off + 16]);
            let n = le_i32(&plan[off + 16..off + 20]);
            off += 20;
            if n < 3 || n as usize > MAX_PHONES || off + n as usize * 212 > plan.len() {
                return false;
            }
            let phones = &plan[off..off + n as usize * 212];
            off += n as usize * 212;
            if !encode_part(&self.model, &mut self.work, phones, n as usize, en, style as usize) {
                return false;
            }
            self.work.count = n as usize;
            if !schedule_part(&self.model, &mut self.work, style as usize, en, 0) {
                return false;
            }
            let total = self.work.total;
            let cfg = *profile_at(&self.model, style as usize);
            let pending = if pidx > 0 {
                imax(0, nearest(pause.wrapping_mul(cfg.pause)) - 4)
            } else {
                0
            };
            let mut pos = 0usize;
            while pos < total {
                let b = (pos + 64).min(total);
                let cnt = decode_finalize(
                    &self.model,
                    &mut self.work,
                    style as usize,
                    en,
                    pos,
                    b,
                    &mut frames,
                );
                if cnt == 0 {
                    return false;
                }
                if pos == 0 && pending > 0 {
                    if let Some(prev) = last_of_part {
                        let f0 = frames[0];
                        for j in 0..pending as usize {
                            let u = ratio((j + 1) as i64, (pending + 1) as i64);
                            let mut join = Frame::default();
                            for k in 0..39 {
                                let mut y = mul(ONE - u, from10(prev.v[k]))
                                    + mul(u, from10(f0.v[k]));
                                if k == 1 {
                                    y = qc(-7, 1);
                                } else if k == 2 {
                                    y = qc(-18, 10);
                                } else if k == 38 {
                                    y = qc(-165, 100);
                                } else if k >= 3 {
                                    y = mul(y, qc(1, 10));
                                }
                                join.v[k] = to10(y);
                            }
                            // 不能在 decode_end 期间重借 work：先暂存再推入。
                            frames[63] = join;
                            let join_frame = frames[63];
                            self.voc_push(join_frame, emit);
                        }
                    }
                }
                for idx in 0..cnt {
                    let f = frames[idx];
                    self.voc_push(f, emit);
                    if idx + 1 == cnt && pos + idx + 1 == total {
                        last_of_part = Some(f);
                    }
                }
                pos = b;
            }
            if pos == total {
                // 最后一块已处理；下一段插值用该段最后帧（已记录）。
            }
        }
        self.voc_finish(emit);
        true
    }
}
