//! 定点数学与 FFT：与上游 ltvox 的 Q19/Q30 整数算法保持一致。

use crate::tables::{CDF_LUT, SIG_LUT, SINE_LUT};

pub const Q: u32 = 19;
pub const WB: u32 = 26;
pub const ONE: i32 = 1 << Q;
pub const LN2: i32 = 363_409;

#[inline]
pub fn clip(x: i32, lo: i32, hi: i32) -> i32 {
    if x < lo { lo } else if x > hi { hi } else { x }
}

#[inline]
pub fn imin(a: i32, b: i32) -> i32 {
    if a < b { a } else { b }
}

#[inline]
pub fn imax(a: i32, b: i32) -> i32 {
    if a > b { a } else { b }
}

#[inline]
pub fn absq(x: i32) -> i32 {
    if x < 0 { -x } else { x }
}

#[inline]
pub fn sat(x: i64) -> i32 {
    if x > i32::MAX as i64 {
        i32::MAX
    } else if x < -(i32::MAX as i64) {
        -(i32::MAX as i64) as i32
    } else {
        x as i32
    }
}

#[inline]
pub fn rsh(x: i64, n: u32) -> i32 {
    ((x.wrapping_add(1i64 << (n - 1))) >> n) as i32
}

#[inline]
pub fn divround(a: i64, b: i64) -> i32 {
    let bias = if a < 0 { -(b / 2) } else { b / 2 };
    (a.wrapping_add(bias) / b) as i32
}

#[inline]
pub fn ratio(a: i64, b: i64) -> i32 {
    divround(a.wrapping_mul(ONE as i64), b)
}

#[inline]
pub fn mul(a: i32, b: i32) -> i32 {
    rsh((a as i64).wrapping_mul(b as i64), Q)
}

#[inline]
pub fn sq(a: i32) -> i32 {
    mul(a, a)
}

#[inline]
pub fn to10(x: i32) -> i16 {
    clip(rsh(x as i64, Q - 10), -32768, 32767) as i16
}

#[inline]
pub fn from10(x: i16) -> i32 {
    x as i32 * (1 << (Q - 10))
}

#[inline]
pub fn nearest(x: i32) -> i32 {
    let n = x >> Q;
    let r = x & (ONE - 1);
    n + if r > ONE / 2 || (r == ONE / 2 && (n & 1) != 0) { 1 } else { 0 }
}

#[inline]
pub fn isqrt(x: u64) -> u32 {
    if x == 0 {
        return 0;
    }
    let bits = 64 - x.leading_zeros();
    let mut y = 1u64 << ((bits + 1) / 2);
    loop {
        let z = (y + x / y) >> 1;
        if z >= y {
            return y as u32;
        }
        y = z;
    }
}

#[inline]
pub fn lnq(x: i32) -> i32 {
    if x <= 0 {
        return -16 * ONE;
    }
    let mut x = x;
    let mut k = 0i32;
    while x < ONE {
        x *= 2;
        k -= 1;
    }
    while x >= 2 * ONE {
        x >>= 1;
        k += 1;
    }
    let y = ratio((x - ONE) as i64, (x + ONE) as i64);
    let y2 = sq(y);
    let mut term = y;
    let mut t = y;
    let mut i = 3;
    while i <= 13 {
        term = mul(term, y2);
        t = t.wrapping_add(divround(term as i64, i as i64));
        i += 2;
    }
    k.wrapping_mul(LN2).wrapping_add(2i32.wrapping_mul(t))
}

const fn rsh_const(x: i64, n: u32) -> i32 {
    ((x.wrapping_add(1i64 << (n - 1))) >> n) as i32
}

const fn exp_step32(r: i32, mut z: i32, mut n: i32) -> i32 {
    while n >= 1 {
        let d = rsh_const((r as i64).wrapping_mul(z as i64), 30);
        let q = if n == 1 {
            d
        } else if n == 8 {
            (d.wrapping_add(4).wrapping_add(d >> 31)) >> 3
        } else if n == 4 {
            (d.wrapping_add(2).wrapping_add(d >> 31)) >> 2
        } else if n == 2 {
            (d.wrapping_add(1).wrapping_add(d >> 31)) >> 1
        } else {
            let half = n / 2;
            let num = if d < 0 { d.wrapping_sub(half) } else { d.wrapping_add(half) };
            num / n
        };
        z = (1i32 << 30).wrapping_add(q);
        n -= 1;
    }
    z
}

const fn make_exp_table32() -> [i32; 721] {
    let mut t = [0i32; 721];
    let mut j = -360i32;
    while j <= 360 {
        t[(j + 360) as usize] = exp_step32(j.wrapping_shl(20), 1i32 << 30, 8);
        j += 1;
    }
    t
}

static EXP_TABLE32: [i32; 721] = make_exp_table32();

/// 与上游 `exp32.inc` 相同的查表快速路径 + 精确回退。
#[inline]
pub fn expq(x: i32) -> i32 {
    if x <= -14 * ONE {
        return 0;
    }
    let x = imin(x, 8 * ONE);
    let k = (x + if x < 0 { -(LN2 / 2) } else { LN2 / 2 }) / LN2;
    let r = (x as u32)
        .wrapping_mul(2048)
        .wrapping_sub((k as u32).wrapping_mul(744_261_118)) as i32;
    if k < 6 {
        let j = (r + (1 << 19)) >> 20;
        let d = r.wrapping_sub(j.wrapping_shl(20));
        let b = EXP_TABLE32[(j + 360) as usize];
        let dd = (d as i64).wrapping_add(rsh((d as i64).wrapping_mul(d as i64), 31) as i64);
        let z = b.wrapping_add(rsh((b as i64).wrapping_mul(dd), 30));
        let shift = (11 - k) as u32;
        let unit = 1u32 << shift;
        let v = (z as u32).wrapping_add(unit >> 1);
        if ((v & unit.wrapping_sub(1)).wrapping_sub(16)) < unit.wrapping_sub(32) {
            return (v >> shift) as i32;
        }
    }
    // 精确回退（与旧的 Horner 级数一致）。
    let mut z = 1i64 << 30;
    let mut j = 8;
    while j >= 1 {
        let d = rsh((r as i64).wrapping_mul(z), 30);
        let q = divround(d as i64, j as i64) as i64;
        z = (1i64 << 30) + q;
        j -= 1;
    }
    if k >= 11 {
        z.wrapping_shl((k - 11) as u32) as i32
    } else {
        rsh(z, (11 - k) as u32)
    }
}

#[inline]
pub fn powq(a: i32, k: i32) -> i32 {
    if a <= 0 {
        0
    } else {
        expq(mul(lnq(a), k))
    }
}

#[inline]
pub fn transfer(x: i32, table: &[i32], cap: i32) -> i32 {
    let a = absq(x);
    let k = a >> (Q - 5);
    let y = if k >= cap {
        ONE
    } else {
        table[k as usize]
            + rsh(
                (table[k as usize + 1] - table[k as usize]) as i64
                    * (a & ((1 << (Q - 5)) - 1)) as i64,
                Q - 5,
            )
    };
    if x < 0 { ONE - y } else { y }
}

#[inline]
pub fn sigmoid(x: i32) -> i32 {
    transfer(x, &SIG_LUT, 448)
}

#[inline]
pub fn silu(x: i32) -> i32 {
    mul(x, sigmoid(x))
}

#[inline]
pub fn gelu(x: i32) -> i32 {
    mul(x, transfer(x, &CDF_LUT, 192))
}

/// 正弦表插值，满周期 = 2^32，返回 Q30。
#[inline]
pub fn sin30(x: u32) -> i32 {
    let mut u = x & 0x3fff_ffff;
    if x & 0x4000_0000 != 0 {
        u = 0x4000_0000 - u;
    }
    let k = (u >> 20) as usize;
    let mut y = SINE_LUT[k];
    if k < 1024 {
        y += rsh(
            (SINE_LUT[k + 1] - y) as i64 * (u & 0x000f_ffff) as i64,
            20,
        );
    }
    if x & 0x8000_0000 != 0 { -y } else { y }
}

#[inline]
pub fn cos30(x: u32) -> i32 {
    sin30(x.wrapping_add(0x4000_0000))
}

#[inline]
pub fn sinpi(x: i32) -> i32 {
    rsh(sin30((x as u32) << (31 - Q)) as i64, 30 - Q)
}

#[inline]
pub fn cospi(x: i32) -> i32 {
    rsh(cos30((x as u32) << (31 - Q)) as i64, 30 - Q)
}

/// `rescale`: base 路径的 Q26 缩放，等价于 `rsh(((d+128)>>8)*s, 18)`。
#[inline]
pub fn rescale(d: i64, s: i32) -> i32 {
    let t = (d.wrapping_add(128)) >> 8;
    rsh(t.wrapping_mul(s as i64), WB - 8)
}

#[derive(Clone, Copy, Default)]
pub struct Cplx {
    pub r: i32,
    pub i: i32,
}

#[inline]
pub fn clip_mix(v: i64) -> i32 {
    let v = v.wrapping_add((ONE / 2) as i64);
    let hi = (v >> 32) as i32;
    let q = (v >> Q) as i32;
    if (hi as u32).wrapping_add(1u32 << (Q - 1)) >= (1u32 << Q) {
        if hi < 0 { -2147483647 } else { 2147483647 }
    } else if q == i32::MIN {
        i32::MAX
    } else {
        q
    }
}

#[inline]
pub fn add_mix(a: i32, b: i32) -> i32 {
    let v = a.wrapping_add(b);
    if ((a ^ v) & (b ^ v)) < 0 {
        if a < 0 { -2147483647 } else { 2147483647 }
    } else if v == i32::MIN {
        i32::MAX
    } else {
        v
    }
}

#[inline]
pub fn mul_safe(a: i32, b: i32) -> i32 {
    clip_mix((a as i64) * (b as i64))
}

#[inline]
pub fn product(a: Cplx, b: Cplx) -> Cplx {
    Cplx {
        r: clip_mix((a.r as i64) * (b.r as i64) - (a.i as i64) * (b.i as i64)),
        i: clip_mix((a.r as i64) * (b.i as i64) + (a.i as i64) * (b.r as i64)),
    }
}

fn reverse7() -> [u8; 128] {
    let mut a = [0u8; 128];
    for i in 0..128 {
        let mut v = i;
        let mut b = 0u32;
        for _ in 0..7 {
            b = (b << 1) | (v & 1);
            v >>= 1;
        }
        a[i as usize] = b as u8;
    }
    a
}

fn fft_reference(x: &mut [Cplx; 512], inverse: bool) {
    let mut j = 0usize;
    for i in 1..512 {
        let mut b = 256usize;
        while j & b != 0 {
            j ^= b;
            b >>= 1;
        }
        j |= b;
        if i < j {
            x.swap(i, j);
        }
    }
    let inv = inverse as i64;
    let mut span = 1usize;
    while span < 512 {
        let mut step = 0x8000_0000u32 / span as u32;
        if !inverse {
            step = 0u32.wrapping_sub(step);
        }
        let mut t = 0u32;
        for j in 0..span {
            let c = cos30(t);
            let s = sin30(t);
            let mut i = j;
            while i < 512 {
                let a = x[i];
                let b = x[i + span];
                let r = ((b.r as i64) * c as i64 - (b.i as i64) * s as i64 + (1i64 << 29)) >> 30;
                let h = ((b.r as i64) * s as i64 + (b.i as i64) * c as i64 + (1i64 << 29)) >> 30;
                x[i] = Cplx {
                    r: sat((a.r as i64 + r + inv) >> (inverse as u32)),
                    i: sat((a.i as i64 + h + inv) >> (inverse as u32)),
                };
                x[i + span] = Cplx {
                    r: sat((a.r as i64 - r + inv) >> (inverse as u32)),
                    i: sat((a.i as i64 - h + inv) >> (inverse as u32)),
                };
                i += 2 * span;
            }
            t = t.wrapping_add(step);
        }
        span <<= 1;
    }
}

pub fn real32_slow(x: &mut [Cplx; 512], real: &[i32]) {
    for j in 0..512 {
        x[j] = Cplx { r: real[j], i: 0 };
    }
    fft_reference(x, false);
}

pub fn real32(x: &mut [Cplx; 512], real: &[i32]) {
    let mut room = (1u32 << 29) - 2048;
    for &v in real[..512].iter() {
        let mag = if v < 0 { 0u32.wrapping_sub(v as u32) } else { v as u32 };
        if mag > room {
            return real32_slow(x, real);
        }
        room -= mag;
    }
    let rev = reverse7();
    for j in 0..128 {
        let base = rev[j] as usize;
        let a = real[base];
        let b = real[base + 256];
        let c = real[base + 128];
        let d = real[base + 384];
        let e = a + b;
        let f = a - b;
        let g = c + d;
        x[j * 4] = Cplx { r: e + g, i: 0 };
        x[j * 4 + 1] = Cplx { r: f, i: d - c };
        x[j * 4 + 2] = Cplx { r: e - g, i: 0 };
    }
    let mut span = 4usize;
    let mut step = 512usize;
    while span < 512 {
        let half = span >> 1;
        let mut i = 0usize;
        while i < 512 {
            let a = x[i].r;
            let b = x[i + span].r;
            x[i].r = a + b;
            x[i + span] = Cplx { r: a - b, i: 0 };
            x[i + half].i = -x[i + span + half].r;
            i += 2 * span;
        }
        for j in 1..half {
            let t = j * step;
            let c = SINE_LUT[1024 - t];
            let s = SINE_LUT[t];
            let mut i = j;
            while i < 512 {
                let a = x[i];
                let b = x[i + span];
                let p = (b.r << 2) as i64;
                let q = (b.i << 2) as i64;
                let y = p * c as i64 + q * s as i64;
                let w = q * c as i64 - p * s as i64;
                if (y as u64 & 0xffff_ffff) == 0x8000_0000u64 {
                    return real32_slow(x, real);
                }
                let r = ((y >> 32) as i32).wrapping_add(((y as u64 & 0xffff_ffff) >> 31) as i32);
                let h = ((w >> 32) as i32).wrapping_add(((w as u64 & 0xffff_ffff) >> 31) as i32);
                x[i] = Cplx { r: a.r + r, i: a.i + h };
                x[i + span - 2 * j] = Cplx { r: a.r - r, i: h - a.i };
                i += 2 * span;
            }
        }
        span <<= 1;
        step >>= 1;
    }
}

fn half32_add(a: Cplx, b: Cplx) -> Cplx {
    Cplx {
        r: (a.r + b.r + 1) >> 1,
        i: (a.i + b.i + 1) >> 1,
    }
}

fn half32_sub(a: Cplx, b: Cplx) -> Cplx {
    Cplx {
        r: (a.r - b.r + 1) >> 1,
        i: (a.i - b.i + 1) >> 1,
    }
}

fn inverse32_head(p: &mut [Cplx], a: Cplx, b: Cplx, c: Cplx, d: Cplx) {
    let e = half32_add(a, b);
    let f = half32_sub(a, b);
    let g = half32_add(c, d);
    let h = half32_sub(c, d);
    p[0] = half32_add(e, g);
    p[2] = half32_sub(e, g);
    p[1] = half32_add(f, Cplx { r: -h.i, i: h.r });
    p[3] = half32_sub(f, Cplx { r: -h.i, i: h.r });
}

fn inverse32_slow(x: &mut [Cplx; 512], bins: &[i32]) {
    for j in 0..=256 {
        x[j] = Cplx { r: bins[j], i: bins[j + 257] };
        if j > 0 && j < 256 {
            x[512 - j] = Cplx { r: x[j].r, i: -x[j].i };
        }
    }
    fft_reference(x, true);
}

fn inverse_pair(a: &mut i32, b: &mut i32, hi: i32) {
    let t = a.wrapping_mul(2);
    *a = ((t as i64 + hi as i64 + 3) >> 2) as i32;
    *b = ((t as i64 - hi as i64 + 2) >> 2) as i32;
}

pub fn inverse32(x: &mut [Cplx; 512], bins: &[i32], bound: u32) {
    if bound >= (1u32 << 28) {
        return inverse32_slow(x, bins);
    }
    let r = &bins[..];
    let u = &bins[257..];
    inverse32_head(
        x,
        Cplx { r: r[0], i: u[0] },
        Cplx { r: r[256], i: u[256] },
        Cplx { r: r[128], i: u[128] },
        Cplx { r: r[128], i: -u[128] },
    );
    let rev = reverse7();
    for j in 1..128 {
        let s = rev[j] as usize;
        let mut p = [Cplx::default(); 4];
        inverse32_head(
            &mut p,
            Cplx { r: r[s], i: u[s] },
            Cplx { r: r[256 - s], i: -u[256 - s] },
            Cplx { r: r[128 + s], i: u[128 + s] },
            Cplx { r: r[128 - s], i: -u[128 - s] },
        );
        for k in 0..4 {
            x[4 * j + k] = p[k];
        }
    }
    let mut span = 4usize;
    let mut step = 64usize;
    while span < 512 {
        let half = span >> 1;
        let mut i = 0usize;
        while i < 512 {
            let mut b = x[i + span];
            let (br, bi) = (b.r, b.i);
            let mut ai = x[i];
            butterfly_inv(&mut ai, &mut b, br, bi);
            x[i] = ai;
            x[i + span] = b;
            let mut c = x[i + span + half];
            let (cr, ci) = (c.r, c.i);
            let mut ah = x[i + half];
            butterfly_inv(&mut ah, &mut c, -ci, cr);
            x[i + half] = ah;
            x[i + span + half] = c;
            i += 2 * span;
        }
        for j in 1..span {
            if j == half {
                continue;
            }
            let root = inverse_root(j * step);
            let c = root.r;
            let s = root.i;
            let mut xj_r = x[j].r;
            let mut b_r = x[j + span].r;
            let b_i = x[j + span].i;
            let r0 = (((b_r as i64 * 8) * c as i64 - (b_i as i64 * 8) * s as i64) >> 32) as i32;
            inverse_pair(&mut xj_r, &mut b_r, r0);
            x[j].r = xj_r;
            x[j + span].r = b_r;
            let mut i = j + 2 * span;
            while i < 512 {
                let v_r = x[i + span].r;
                let v_i = x[i + span].i;
                let p = v_r as i64 * 8;
                let q = v_i as i64 * 8;
                let re = ((p * c as i64 - q * s as i64) >> 32) as i32;
                let im = ((p * s as i64 + q * c as i64) >> 32) as i32;
                let mut xi_r = x[i].r;
                let mut xi_i = x[i].i;
                let mut vr = v_r;
                let mut vi = v_i;
                inverse_pair(&mut xi_r, &mut vr, re);
                inverse_pair(&mut xi_i, &mut vi, im);
                x[i].r = xi_r;
                x[i].i = xi_i;
                x[i + span].r = vr;
                x[i + span].i = vi;
                i += 2 * span;
            }
        }
        span <<= 1;
        step >>= 1;
    }
}

fn butterfly_inv(p: &mut Cplx, q: &mut Cplx, r: i32, h: i32) {
    let a = p.r;
    let b = p.i;
    let p_new = Cplx { r: (a + r + 1) >> 1, i: (b + h + 1) >> 1 };
    let q_new = Cplx { r: (a - r + 1) >> 1, i: (b - h + 1) >> 1 };
    *p = p_new;
    *q = q_new;
}

fn inverse_root(index: usize) -> Cplx {
    let t = index * 8;
    if t <= 1024 {
        Cplx { r: SINE_LUT[1024 - t], i: SINE_LUT[t] }
    } else {
        Cplx { r: -SINE_LUT[t - 1024], i: SINE_LUT[2048 - t] }
    }
}

/// 编译期构造定点常量（与 C++ `operator""_q` 同样的 divround 规则）。
pub const fn ratio_const(n: i64, d: i64) -> i32 {
    let a = n * ONE as i64;
    let bias = if a < 0 { -(d / 2) } else { d / 2 };
    ((a + bias) / d) as i32
}
