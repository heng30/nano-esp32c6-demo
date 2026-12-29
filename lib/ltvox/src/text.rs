//! 中英文本前端（P8 计划生成）：UTF-8 → 归一化 → 词库/声调 → 时长特征。
//! 逐行对应上游 text8.cpp / han.inc / eng.inc / normalize.inc / assistant.inc。

use crate::lex::*;
use crate::text_tables::*;

const TQ: i32 = 4096;
const MAXC: usize = 192;
const COUNT: usize = 512;
const EN_MAX: usize = 128;

#[derive(Clone, Copy, Default)]
pub struct PlanStats {
    pub phones: i32,
    pub parts: i32,
    pub spelled: i32,
    pub unknown_han: i32,
}

#[inline]
fn small(a: i32, b: i32) -> i32 {
    if a < b { a } else { b }
}
#[inline]
fn big(a: i32, b: i32) -> i32 {
    if a > b { a } else { b }
}
#[inline]
fn frac(a: i32, b: i32) -> i32 {
    (TQ * a + b / 2) / b
}
#[inline]
fn unitf(a: i32, b: i32) -> i32 {
    frac(small(a, b), b)
}
#[inline]
fn fl(b: bool) -> i32 {
    if b { TQ } else { 0 }
}
#[inline]
pub fn is_latin(c: u16) -> bool {
    (b'a' as u16..=b'z' as u16).contains(&c) || (b'A' as u16..=b'Z' as u16).contains(&c)
}
#[inline]
pub fn is_cn(c: u16) -> bool {
    (0x4e00..=0x9fff).contains(&c)
}
#[inline]
fn is_dig(c: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&c)
}
#[inline]
fn is_white(c: u16) -> bool {
    c == 32 || c == 9 || c == 13 || c == 10 || c == 0x3000
}
#[inline]
fn lower_ascii(c: u16) -> u8 {
    if c >= b'A' as u16 && c <= b'Z' as u16 { (c as u8) + 32 } else { c as u8 }
}
#[inline]
fn ch_latin(c: u16) -> bool {
    is_latin(c)
}

#[derive(Clone, Copy)]
struct Token {
    word: [u8; 34],
    ph: [i8; 48],
    n: u8,
    stop: u8,
    spelled: bool,
    func: bool,
}
impl Default for Token {
    fn default() -> Self {
        Self { word: [0; 34], ph: [0; 48], n: 0, stop: 0, spelled: false, func: false }
    }
}

pub struct TextScratch {
    src: [u16; MAXC + 2],
    norm: [u16; COUNT + 2],
    zhbuf: [u16; COUNT + 2],
    py: [u16; COUNT],
    covered: [u8; COUNT],
    score: [i32; COUNT + 1],
    words: [Token; EN_MAX],
}
impl TextScratch {
    /// 原地零初始化（所有字段零值都是合法状态）。
    ///
    /// # Safety
    /// `p` 必须指向有效的、未初始化的 `TextScratch` 内存。
    pub unsafe fn init_in_place(p: *mut TextScratch) {
        unsafe {
            core::ptr::write_bytes(p, 0, 1);
        }
    }
    pub const fn new() -> Self {
        Self {
            src: [0; MAXC + 2],
            norm: [0; COUNT + 2],
            zhbuf: [0; COUNT + 2],
            py: [0; COUNT],
            covered: [0; COUNT],
            score: [0; COUNT + 1],
            words: [Token {
                word: [0; 34],
                ph: [0; 48],
                n: 0,
                stop: 0,
                spelled: false,
                func: false,
            }; EN_MAX],
        }
    }
}

struct Builder<'b> {
    out: &'b mut [u8],
    used: usize,
    max: usize,
    parts: i32,
    err: i32,
    part_off: usize,
    part_n: i32,
    stats: PlanStats,
}

impl<'b> Builder<'b> {
    fn init(out: &'b mut [u8], style: i32) -> Self {
        let mut b = Self {
            out,
            used: 16,
            max: 0,
            parts: 0,
            err: 0,
            part_off: 0,
            part_n: 0,
            stats: PlanStats::default(),
        };
        b.max = b.out.len();
        if b.max >= 16 {
            b.out[..8].copy_from_slice(b"CH8P0001");
            b.out[8..12].copy_from_slice(&style.to_le_bytes());
            b.out[12..16].copy_from_slice(&0i32.to_le_bytes());
        }
        b
    }
    fn write_i32(&mut self, off: usize, v: i32) {
        if off + 4 <= self.out.len() {
            self.out[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    fn add_phone(&mut self, p: i32, t: i32) -> Option<usize> {
        if self.stats.phones >= 256 {
            self.err = -4;
            return None;
        }
        if self.used + 212 > self.max {
            self.err = -6;
            return None;
        }
        let off = self.used;
        for b in &mut self.out[off..off + 212] {
            *b = 0;
        }
        self.out[off] = p as u8;
        self.out[off + 1] = t as u8;
        self.used += 212;
        self.part_n += 1;
        self.stats.phones += 1;
        self.write_i32(self.part_off + 16, self.part_n);
        Some(off)
    }
    fn begin(&mut self, en: bool, mix: bool, pause: i32) -> bool {
        if self.parts >= 24 {
            self.err = -4;
            return false;
        }
        if self.used + 20 > self.max {
            self.err = -6;
            return false;
        }
        let part_off = self.used;
        let left = if mix { if self.parts > 0 { 2 } else { 7 } } else { -1 };
        let right = if mix { 2 } else { -1 };
        self.write_i32(part_off, en as i32);
        self.write_i32(part_off + 4, left);
        self.write_i32(part_off + 8, right);
        self.write_i32(part_off + 12, pause);
        self.write_i32(part_off + 16, 0);
        self.used += 20;
        self.parts += 1;
        self.stats.parts += 1;
        self.part_off = part_off;
        self.part_n = 0;
        self.add_phone(1, 0).is_some()
    }
    fn finish(&mut self, mix: bool) -> i32 {
        if self.parts == 0 {
            return -5;
        }
        if mix {
            self.write_i32(self.part_off + 8, 12);
        }
        self.write_i32(12, self.parts);
        if self.err != 0 {
            return self.err;
        }
        self.used as i32
    }
}

struct Front<'a, 's> {
    dict: &'a Lex<'a>,
    b: Builder<'s>,
    src: &'s mut [u16; MAXC + 2],
    norm: &'s mut [u16; COUNT + 2],
    zhbuf: &'s mut [u16; COUNT + 2],
    py: &'s mut [u16; COUNT],
    covered: &'s mut [u8; COUNT],
    score: &'s mut [i32; COUNT + 1],
    words: &'s mut [Token; EN_MAX],
    nw: usize,
    nout: usize,
}

impl<'a, 's> Front<'a, 's> {
    fn put(&mut self, c: u16) -> bool {
        if self.nout >= COUNT {
            self.b.err = -4;
            return false;
        }
        self.norm[self.nout] = c;
        self.nout += 1;
        true
    }
    fn literal_str(&mut self, s: &str) {
        for c in s.chars() {
            if !self.put(c as u32 as u16) {
                break;
            }
        }
    }
    fn literal_cstr(&mut self, s: &[u16]) {
        let mut i = 0;
        while i < s.len() && s[i] != 0 {
            if !self.put(s[i]) {
                break;
            }
            i += 1;
        }
    }
    fn set_p(&mut self, row: usize, j: usize, v: i32) {
        let off = row + 4 + 2 * j;
        if off + 2 <= self.b.out.len() {
            self.b.out[off..off + 2].copy_from_slice(&(v as i16).to_le_bytes());
        }
    }
    fn get_p(&self, row: usize, j: usize) -> i32 {
        let off = row + 4 + 2 * j;
        if off + 2 <= self.b.out.len() {
            i16::from_le_bytes([self.b.out[off], self.b.out[off + 1]]) as i32
        } else {
            0
        }
    }
    fn add(&mut self, p: i32, t: i32) -> Option<usize> {
        self.b.add_phone(p, t)
    }

    fn decode(&mut self, p: &[u8]) -> i32 {
        let mut pos = 0usize;
        let mut i = 0usize;
        while i < p.len() {
            let mut v = p[i] as u32;
            i += 1;
            let mut extra = 0u32;
            if v >= 128 {
                if v < 194 || v > 244 {
                    return -2;
                }
                extra = if v < 224 { 1 } else if v < 240 { 2 } else { 3 };
                v &= 127 >> (extra + 1);
                if p.len() - i < extra as usize {
                    return -2;
                }
                for _ in 0..extra {
                    let low = p[i] as u32;
                    i += 1;
                    if (low & 0xc0) != 0x80 {
                        return -2;
                    }
                    v = (v << 6) | (low & 0x3f);
                }
                if (extra == 2 && v < 2048)
                    || (extra == 3 && v < 65536)
                    || (0xd800..=0xdfff).contains(&v)
                    || v > 0x10ffff
                {
                    return -2;
                }
            }
            if v == 0 {
                return -2;
            }
            if (0x3400..=0x4dbf).contains(&v) || (0xf900..=0xfaff).contains(&v) {
                return -5;
            }
            if v == 0xfeff {
                continue;
            }
            if v > 65535 {
                if (0x20000..0x32400).contains(&v) {
                    return -5;
                }
                v = 32;
            }
            if (0xff01..=0xff5e).contains(&v) {
                v -= 0xfee0;
            }
            if v == 0x2019 || v == 0x2018 {
                v = b'\'' as u32;
            }
            if v == 0x2212 || v == 0x2013 || v == 0x2014 {
                v = b'-' as u32;
            }
            if pos >= MAXC {
                return -4;
            }
            self.src[pos] = v as u16;
            pos += 1;
        }
        self.src[pos] = 0;
        if pos + 1 < self.src.len() {
            self.src[pos + 1] = 0;
        }
        pos as i32
    }

    fn chinesenum(&mut self, s: &[u16], n: usize, digits: bool) {
        if n == 0 {
            self.put(0x96f6);
            return;
        }
        let zhnums = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
        if digits || n > 12 || (n > 1 && s[0] == b'0' as u16) {
            for i in 0..n {
                let d = (s[i] - b'0' as u16) as usize;
                self.put(zhnums[d] as u32 as u16);
            }
            return;
        }
        let mut written = false;
        let mut gap = false;
        let mut unitgroup: i32 = -1;
        for i in 0..n {
            let k = (n - 1 - i) as i32;
            let x = (s[i] - b'0' as u16) as i32;
            if x == 0 {
                gap = written;
                continue;
            }
            if gap && !(unitgroup == k / 4 + 1 && k % 4 == 3) {
                self.put(0x96f6);
            }
            unitgroup = k / 4;
            gap = false;
            if x != 1 || written || k % 4 != 1 {
                self.put(zhnums[x as usize] as u32 as u16);
            }
            if k % 4 != 0 {
                let unit = ['零', '十', '百', '千'][(k % 4) as usize];
                self.put(unit as u32 as u16);
            }
            written = true;
            if k / 4 != 0 {
                let mut j = 1;
                while j <= k % 4 && i + (j as usize) < n && s[i + j as usize] == b'0' as u16 {
                    j += 1;
                }
                if j > k % 4 {
                    let unit = if k / 4 == 1 { '万' } else { '亿' };
                    self.put(unit as u32 as u16);
                }
            }
        }
        if !written {
            self.put(0x96f6);
        }
    }

    fn englishnum(&mut self, k: i32) {
        let ones = [
            "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
            "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen",
            "eighteen", "nineteen",
        ];
        let tens = ["zero", "ten", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
        if k < 20 {
            self.literal_str(ones[k as usize]);
            self.put(b' ' as u16);
            return;
        }
        if k < 100 {
            self.literal_str(tens[(k / 10) as usize]);
            self.put(b' ' as u16);
            if k % 10 != 0 {
                self.englishnum(k % 10);
            }
            return;
        }
        let div = if k < 1000 { 100 } else { 1000 };
        self.englishnum(k / div);
        self.literal_str(if k < 1000 { "hundred " } else { "thousand " });
        if k % div != 0 {
            self.englishnum(k % div);
        }
    }

    fn decimal(&mut self, s: &[u16], n: usize, english: bool) {
        let mut dot = 0usize;
        while dot < n && is_dig(s[dot]) {
            dot += 1;
        }
        if english {
            self.put(b' ' as u16);
            if dot > 4 || s[0] == b'0' as u16 {
                for i in 0..dot {
                    self.englishnum((s[i] - b'0' as u16) as i32);
                }
            } else {
                let mut val = 0i32;
                for i in 0..dot {
                    val = val * 10 + (s[i] - b'0' as u16) as i32;
                }
                self.englishnum(val);
            }
            if dot < n {
                self.literal_str("point ");
                for j in dot + 1..n {
                    self.englishnum((s[j] - b'0' as u16) as i32);
                }
            }
        } else {
            self.chinesenum(&s[..dot], dot, false);
            if dot < n {
                self.put(0x70b9); // 点
                self.chinesenum(&s[dot + 1..n], n - dot - 1, true);
            }
        }
    }

    fn chinesenum_slice(&mut self, s: &[u16], n: usize, digits: bool) {
        let mut tmp = [0u16; MAXC + 2];
        let len = n.min(MAXC);
        tmp[..len].copy_from_slice(&s[..len]);
        self.chinesenum(&tmp[..len], len, digits);
    }
    fn decimal_slice(&mut self, s: &[u16], n: usize, english: bool) {
        let mut tmp = [0u16; MAXC + 2];
        let len = n.min(MAXC);
        tmp[..len].copy_from_slice(&s[..len]);
        self.decimal(&tmp[..len], len, english);
    }

    fn normal(&mut self, n: usize) -> i32 {
        self.nout = 0;
        let src = *self.src;
        let src = &src[..];
        let mut haszh = false;
        let mut hasen = false;
        let mut i = 0usize;
        while i < n {
            haszh |= is_cn(src[i]);
            if src[i] == '°' as u16 {
                let j = skipspace(src, i + 1, n);
                if j < n && in_u16(src[j], "cCfF") {
                    i = j;
                    continue;
                }
            }
            hasen |= is_latin(src[i]);
            i += 1;
        }
        let pure = hasen && !haszh;
        let mut enrun = pure;
        let mut zhbuf = [0u16; MAXC + 2];
        let mut i = 0usize;
        while i < n && self.b.err == 0 {
            let mut c = src[i];
            let prev = if i > 0 { src[i - 1] } else { 0 };
            if is_white(c) {
                let j = skipspace(src, i, n);
                if self.nout > 0
                    && j < n
                    && !((is_cn(prev)
                        && (is_dig(src[j])
                            || (in_u16(src[j], "+-") && j + 1 < n && is_dig(src[j + 1]))))
                        || ((is_dig(prev) || prev == '%' as u16)
                            && is_cn(src[j])
                            && !enrun))
                {
                    self.put(b' ' as u16);
                }
                i = j;
                continue;
            }
            if c == '°' as u16 || c == '℃' as u16 || c == '℉' as u16 {
                let j = skipspace(src, i + 1, n);
                let q = if c == '°' as u16 && j < n { src[j] } else { c };
                let cel = in_u16(q, "cC℃");
                let fahr = in_u16(q, "fF℉");
                if pure {
                    self.literal_str(if cel {
                        " degrees Celsius "
                    } else if fahr {
                        " degrees Fahrenheit "
                    } else {
                        " degrees "
                    });
                } else {
                    self.literal_str(if cel {
                        "摄氏度"
                    } else if fahr {
                        "华氏度"
                    } else {
                        "度"
                    });
                    enrun = false;
                }
                i = if c == '°' as u16 && (cel || fahr) { j + 1 } else { i + 1 };
                continue;
            }
            if is_latin(c) {
                enrun = true;
                if !is_latin(prev)
                    && c >= 'A' as u16
                    && c <= 'Z' as u16
                    && i + 2 < n
                    && src[i + 1] == '.' as u16
                    && src[i + 2] >= 'A' as u16
                    && src[i + 2] <= 'Z' as u16
                {
                    while i + 2 < n
                        && src[i + 1] == '.' as u16
                        && src[i + 2] >= 'A' as u16
                        && src[i + 2] <= 'Z' as u16
                    {
                        self.put(src[i]);
                        i += 2;
                    }
                    self.put(src[i]);
                    i += 1;
                    if i + 1 < n && src[i] == '.' as u16 {
                        i += 1;
                    }
                    continue;
                }
                if !is_latin(prev)
                    && i + 5 <= n
                    && isword(src, i, 2, "wi")
                    && in_u16(src[i + 2], "- ")
                    && isword(src, i + 3, 2, "fi")
                    && (i + 5 >= n || !is_latin(src[i + 5]))
                {
                    self.literal_str("wifi");
                    i += 5;
                    continue;
                }
                if !is_latin(prev)
                    && i + 6 <= n
                    && lower_ascii(c) == b'e'
                    && in_u16(src[i + 1], "- ")
                    && isword(src, i + 2, 4, "mail")
                    && (i + 6 >= n || !is_latin(src[i + 6]))
                {
                    self.literal_str("email");
                    i += 6;
                    continue;
                }
                if !is_latin(prev) && lower_ascii(c) == b'c' && i + 1 < n && src[i + 1] == '#' as u16 {
                    self.literal_str("C sharp ");
                    i += 2;
                    continue;
                }
                if i + 7 <= n && (isword(src, i, 3, "rtx") || isword(src, i, 3, "gtx")) {
                    let j = i + 3 + if in_u16(src[i + 3], "- ") { 1 } else { 0 };
                    if readnum(src, j, n) == j + 4
                        && j + 3 < n
                        && src[j] != '0' as u16
                        && src[j + 2] != '0' as u16
                    {
                        for k in 0..3 {
                            self.put(src[i + k]);
                        }
                        self.decimal_slice(&src[j..], 2, true);
                        self.decimal_slice(&src[j + 2..], 2, true);
                        i = j + 4;
                        continue;
                    }
                }
                self.put(c);
                i += 1;
                continue;
            }
            let sign = in_u16(c, "+-") && i + 1 < n && is_dig(src[i + 1]) && !isname(prev);
            if is_dig(c) || sign {
                let mobile = if c == '1' as u16 || c == '+' as u16 {
                    mobile_end(src, i, n, pure)
                } else {
                    0
                };
                if mobile > 0 {
                    if sign {
                        self.literal_str("加八六、");
                        i += 3;
                    }
                    let mut count = 0;
                    while i < mobile {
                        if is_dig(src[i]) {
                            if count == 3 || count == 7 {
                                self.put('、' as u32 as u16);
                            }
                            let d = if src[i] == '1' as u16 {
                                '幺' as u32 as u16
                            } else {
                                ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九']
                                    [(src[i] - '0' as u16) as usize] as u32 as u16
                            };
                            self.put(d);
                            count += 1;
                        }
                        i += 1;
                    }
                    enrun = false;
                    continue;
                }
                let a = i + if sign { 1 } else { 0 };
                let mut j = readnum(src, a, n);
                let l = j - a;
                if !pure
                    && !is_latin(prev)
                    && l == 4
                    && j < n
                    && in_u16(src[j], "-/.")
                {
                    let m = readnum(src, j + 1, n);
                    if m > j + 1 && m <= j + 3 && m < n && in_u16(src[m], "-/.") {
                        let d = readnum(src, m + 1, n);
                        if d > m + 1 && d <= m + 3 {
                            self.chinesenum_slice(&src[a..a + l], l, true);
                            self.put('年' as u32 as u16);
                            let s0 = j + 1 + if j + 1 < n && src[j + 1] == '0' as u16 && m > j + 2 { 1 } else { 0 };
                            self.chinesenum_slice(&src[s0..m], m - s0, false);
                            self.put('月' as u32 as u16);
                            let s1 = m + 1 + if m + 1 < n && src[m + 1] == '0' as u16 && d > m + 2 { 1 } else { 0 };
                            self.chinesenum_slice(&src[s1..d], d - s1, false);
                            self.put('日' as u32 as u16);
                            enrun = false;
                            i = d;
                            continue;
                        }
                    }
                }
                if l <= 2
                    && j < n
                    && toint(src, a, l) < 24
                    && src[j] == ':' as u16
                    && readnum(src, j + 1, n) == j + 3
                    && src[j + 1] < '6' as u16
                {
                    let mut end = j + 3;
                    let h = toint(src, a, l);
                    let mi = toint(src, j + 1, 2);
                    if pure {
                        self.put(b' ' as u16);
                        self.englishnum(h);
                        if mi == 0 {
                            self.literal_str("o'clock ");
                        } else {
                            if mi < 10 {
                                self.literal_str("oh ");
                            }
                            self.englishnum(mi);
                        }
                    } else {
                        let s0 = a + if l == 2 && src[a] == '0' as u16 { 1 } else { 0 };
                        self.chinesenum_slice(&src[s0..j], j - s0, false);
                        self.put('点' as u32 as u16);
                        let sec = end < n
                            && src[end] == ':' as u16
                            && readnum(src, end + 1, n) == end + 3
                            && src[end + 1] < '6' as u16;
                        if !sec && mi == 0 {
                            self.put('整' as u32 as u16);
                        } else {
                            let count = if sec { 2 } else { 1 };
                            for k in 0..count {
                                let t = j + 1 + k * 3;
                                if t + 1 < n && src[t] == '0' as u16 && src[t + 1] == '0' as u16 {
                                    self.put('零' as u32 as u16);
                                } else if t + 2 <= n {
                                    self.chinesenum_slice(&src[t..t + 2], 2, false);
                                }
                                self.put(if k > 0 { '秒' as u32 as u16 } else { '分' as u32 as u16 });
                            }
                        }
                        if sec {
                            end += 3;
                        }
                        enrun = false;
                    }
                    i = end;
                    continue;
                }
                if !pure
                    && !is_latin(prev)
                    && j < n
                    && src[j] == '/' as u16
                    && j + 1 < n
                    && is_dig(src[j + 1])
                {
                    let e = readnum(src, j + 1, n);
                    self.chinesenum_slice(&src[j + 1..e], e - j - 1, false);
                    self.literal_str("分之");
                    self.chinesenum_slice(&src[a..a + l], l, false);
                    enrun = false;
                    i = e;
                    continue;
                }
                let mut size = 0usize;
                for k in a..j {
                    zhbuf[size] = src[k];
                    size += 1;
                }
                while j + 1 < n
                    && src[j] == ',' as u16
                    && readnum(src, j + 1, n) == j + 4
                {
                    for k in 1..=3 {
                        zhbuf[size] = src[j + k];
                        size += 1;
                    }
                    j += 4;
                }
                if j + 1 < n && src[j] == '.' as u16 && is_dig(src[j + 1]) {
                    let e = readnum(src, j + 1, n);
                    while j < e {
                        zhbuf[size] = src[j];
                        size += 1;
                        j += 1;
                    }
                }
                let m = skipspace(src, j, n);
                let mut e = m;
                while e < n && is_latin(src[e]) {
                    e += 1;
                }
                let zh_number = !pure && chinese_context(&self.norm[..self.nout], self.nout);
                let have_unit = m != e && (e >= n || !is_dig(src[e])) && (!is_latin(prev) || zh_number);
                let chinese = if have_unit && zh_number {
                    zh_unit(src, m, e - m)
                } else {
                    None
                };
                let unit = if have_unit && !zh_number {
                    unitname(src, m, e - m, size == 1 && c == '1' as u16)
                } else {
                    None
                };
                let percent = m < n && src[m] == '%' as u16;
                let product = (is_latin(prev) && !zh_number)
                    || (size == 1 && in_u16(c, "23458") && e == m + 1 && m < n && in_u16(src[m], "dkDKgG"));
                let field = m < n && in_u16(src[m], "年月日点分秒度米个次台元千万百℃°℉");
                let speak_en = pure || unit.is_some() || product || (!zh_number && enrun && !field && !percent);
                if !speak_en && percent {
                    self.literal_str("百分之");
                }
                if sign {
                    if speak_en {
                        self.literal_str(if c == '+' as u16 { " plus " } else { " minus " });
                    } else {
                        self.put(if c == '+' as u16 { '正' as u32 as u16 } else { '负' as u32 as u16 });
                    }
                }
                let zh_copy = zhbuf;
                if !speak_en
                    && size == l
                    && (((l == 3 || l == 4) && m < n && src[m] == '年' as u16)
                        || hasfield(src, i)
                        || (l >= 7
                            && (m >= n || !in_u16(src[m], "万亿年月日个次米元人辆台张秒"))))
                {
                    self.chinesenum_slice(&zh_copy[..size], l, true);
                } else {
                    self.decimal_slice(&zh_copy[..size], size, speak_en);
                }
                if percent && speak_en {
                    self.literal_str(" percent ");
                }
                if let Some(ch) = chinese {
                    self.literal_str(ch);
                }
                if let Some(u) = unit {
                    self.literal_str(u);
                    self.put(b' ' as u16);
                }
                enrun = speak_en;
                i = if unit.is_some() || chinese.is_some() {
                    e
                } else if percent {
                    m + 1
                } else {
                    j
                };
                continue;
            }
            if is_cn(c) {
                enrun = false;
            }
            if c == '~' as u16 || c == '至' as u16 {
                if is_dig(prev)
                    && i + 1 < n
                    && (is_dig(src[i + 1]) || in_u16(src[i + 1], "+-"))
                    && !pure
                {
                    c = '到' as u16;
                }
            }
            if enrun && c == '&' as u16 {
                self.literal_str(" and ");
            } else if enrun && c == '+' as u16 {
                self.literal_str(" plus ");
            } else {
                self.put(c);
            }
            if !pure && in_u16(c, "。?!;:") {
                enrun = false;
            }
            i += 1;
        }
        while self.nout > 0 && is_white(self.norm[self.nout - 1]) {
            self.nout -= 1;
        }
        self.norm[self.nout] = 0;
        if self.nout + 1 < self.norm.len() {
            self.norm[self.nout + 1] = 0;
        }
        if self.b.err != 0 { self.b.err } else { self.nout as i32 }
    }

    fn assistant_run(&mut self, n: usize) -> usize {
        let src = *self.norm;
        let mut out = [0u16; COUNT + 2];
        let mut marker = [0u16; COUNT + 2];
        let mut w = 0usize;
        let mut i = 0usize;
        while i < n {
            let r = i + 2;
            if r <= n && src[i] == 'A' as u16 && src[i + 1] == 'I' as u16
                && (i == 0 || (!is_latin(src[i - 1]) && !is_dig(src[i - 1])))
            {
                let mut rr = r;
                while rr < n && is_white(src[rr]) {
                    rr += 1;
                }
                let mut l = w;
                while l > 0 && is_white(out[l - 1]) {
                    l -= 1;
                }
                if rr + 1 < n
                    && src[rr] == '助' as u16
                    && src[rr + 1] == '理' as u16
                    && (l == 0 || (!is_latin(out[l - 1]) && !is_dig(out[l - 1])))
                {
                    if l > 0 && is_cn(out[l - 1]) {
                        w = l;
                    }
                    marker[w] = 1;
                    out[w] = '诶' as u32 as u16;
                    w += 1;
                    marker[w] = 2;
                    out[w] = '爱' as u32 as u16;
                    w += 1;
                    i = rr;
                    continue;
                }
            }
            marker[w] = 0;
            out[w] = src[i];
            w += 1;
            i += 1;
        }
        self.norm[..w].copy_from_slice(&out[..w]);
        self.norm[w] = 0;
        self.zhbuf[..w].copy_from_slice(&marker[..w]);
        self.zhbuf[w] = 0;
        w
    }
}

#[inline]
fn word_slice(w: &[u8; 34]) -> &[u8] {
    let n = w.iter().position(|&c| c == 0).unwrap_or(34);
    &w[..n]
}
fn isword(p: &[u16], i: usize, n: usize, s: &str) -> bool {
    let mut k = 0usize;
    for b in s.bytes() {
        if k == n || i + k >= p.len() || !is_latin(p[i + k]) || lower_ascii(p[i + k]) != b {
            return false;
        }
        k += 1;
    }
    k == n
}
fn isword_slice(p: &[u16], n: usize, s: &str) -> bool {
    let mut k = 0usize;
    for b in s.bytes() {
        if k == n || k >= p.len() || !is_latin(p[k]) || lower_ascii(p[k]) != b {
            return false;
        }
        k += 1;
    }
    k == n
}
fn chinese_context(s: &[u16], mut n: usize) -> bool {
    while n > 0 && (is_white(s[n - 1]) || in_u16(s[n - 1], ":,、;=<>~/(【“\"")) {
        n -= 1;
    }
    if n >= 2 && (isword_slice(&s[n - 2..n], 2, "fm") || isword_slice(&s[n - 2..n], 2, "am")) {
        n -= 2;
        while n > 0 && is_white(s[n - 1]) {
            n -= 1;
        }
    }
    n > 0 && is_cn(s[n - 1])
}
fn zh_unit(p: &[u16], start: usize, n: usize) -> Option<&'static str> {
    let units: [(&str, &str); 26] = [
        ("hz", "赫兹"), ("khz", "千赫"), ("mhz", "兆赫"), ("ghz", "吉赫"),
        ("kb", "千字节"), ("mb", "兆字节"), ("gb", "吉字节"), ("tb", "太字节"),
        ("kbps", "千比特每秒"), ("mbps", "兆比特每秒"), ("gbps", "吉比特每秒"),
        ("ms", "毫秒"), ("fps", "帧每秒"), ("db", "分贝"), ("v", "伏"), ("mv", "毫伏"),
        ("a", "安培"), ("ma", "毫安"), ("mah", "毫安时"), ("w", "瓦"), ("kw", "千瓦"),
        ("kg", "千克"), ("km", "千米"), ("cm", "厘米"), ("mm", "毫米"), ("mm", ""),
    ];
    let sub = &p[start..start + n];
    for (k, name) in units.iter() {
        if *name != "" && isword_slice(sub, n, k) {
            return Some(name);
        }
    }
    None
}
fn unitname(p: &[u16], start: usize, n: usize, one: bool) -> Option<&'static str> {
    let units: [(&str, &str, Option<&str>); 11] = [
        ("hz", "hertz", None), ("khz", "kilohertz", None), ("mhz", "megahertz", None),
        ("ghz", "gigahertz", None), ("kb", "kilobytes", Some("kilobyte")),
        ("mb", "megabytes", Some("megabyte")), ("gb", "gigabytes", Some("gigabyte")),
        ("mbps", "megabits per second", Some("megabit per second")),
        ("gbps", "gigabits per second", Some("gigabit per second")),
        ("fps", "frames per second", Some("frame per second")),
        ("ms", "milliseconds", Some("millisecond")),
    ];
    let sub = &p[start..start + n];
    for (k, name, single) in units.iter() {
        if isword_slice(sub, n, k) {
            return Some(if one { single.unwrap_or(name) } else { name });
        }
    }
    None
}
fn skipspace(s: &[u16], mut i: usize, n: usize) -> usize {
    while i < n && is_white(s[i]) {
        i += 1;
    }
    i
}
fn readnum(s: &[u16], mut i: usize, n: usize) -> usize {
    while i < n && is_dig(s[i]) {
        i += 1;
    }
    i
}
fn isname(c: u16) -> bool {
    is_dig(c) || is_latin(c)
}
fn caps(c: u16) -> bool {
    c >= 'A' as u16 && c <= 'Z' as u16
}
fn toint(s: &[u16], a: usize, l: usize) -> i32 {
    let mut v = 0i32;
    for i in 0..l {
        v = v * 10 + (s[a + i] - '0' as u16) as i32;
    }
    v
}
fn hasfield(s: &[u16], n: usize) -> bool {
    let mut n = n;
    while n > 0 && (is_white(s[n - 1]) || in_u16(s[n - 1], "为是:")) {
        n -= 1;
    }
    ends_u16(&s[..n], n, "号码|尾号|编号|型号|验证码|电话|密码|序列号|门牌号|房间号")
}
fn mobile_end(s: &[u16], i: usize, n: usize, pure: bool) -> usize {
    if pure || (i > 0 && isname(s[i - 1])) {
        return 0;
    }
    let a = i;
    let mut i = i;
    if i + 3 <= n && s[i] == '+' as u16 && s[i + 1] == '8' as u16 && s[i + 2] == '6' as u16 {
        i = skipspace(s, i + 3, n);
        if i < n && s[i] == '-' as u16 {
            i += 1;
        }
    }
    if n - i < 11 || s[i] != '1' as u16 || s[i + 1] < '3' as u16 || s[i + 1] > '9' as u16 {
        return 0;
    }
    let mut prefix = a;
    while prefix > 0 && (is_white(s[prefix - 1]) || in_u16(s[prefix - 1], "为是:")) {
        prefix -= 1;
    }
    let named = ends_u16(&s[..prefix], prefix, "手机|手机号|手机号码|电话号码|电话|联系电话|联系方式|拨打|拨通|热线");
    if !named
        && (hasfield(s, a)
            || ends_u16(&s[..prefix], prefix, "订单号|订单|卡号|账号|单号|学号|工号|快递号|流水号|身份证号"))
    {
        return 0;
    }
    let mut j = readnum(s, i, n);
    if j == i + 3 {
        for _ in 0..2 {
            if j < n && s[j] == '-' as u16 {
                j += 1;
            } else if j < n && is_white(s[j]) {
                j = skipspace(s, j, n);
            } else {
                return 0;
            }
            let end = readnum(s, j, n);
            if end - j != 4 {
                return 0;
            }
            j = end;
        }
    } else if j != i + 11 {
        return 0;
    }
    let m = skipspace(s, j, n);
    if (j < n && isname(s[j]))
        || (m > j && m < n && is_latin(s[m]) && !named)
        || (j + 1 < n && s[j] == '.' as u16 && is_dig(s[j + 1]))
        || (j + 1 < n && s[j] == ',' as u16 && readnum(s, j + 1, n) == j + 4)
        || (m < n && in_u16(s[m], "%万亿年月日个次米元人辆台张秒度件吨块斤℃°℉"))
    {
        return 0;
    }
    j
}

fn zeng_shen(tail: &[u16]) -> bool {
    !starts_u16(tail, tail.len().min(COUNT), "加|与|观|考|选|赛|军|谋|政|演|展|会|战|拜|阅|照|看|议|股|训|访|建|透|悟|事|评|拍|天|见|禅|编|审")
}

fn family_reading(lex: &Lex, s: &[u16], i: usize, n: usize) -> u16 {
    let c = s[i];
    let left = n - i - 1;
    let tail = &s[i + 1..n];
    if c == '参' as u16 && i > 0 && s[i - 1] == '曾' as u16 && zeng_shen(tail) {
        return lex.initial('深' as u16);
    }
    if c == '令' as u16 && left > 0 && tail[0] == '狐' as u16 {
        return lex.initial('灵' as u16);
    }
    if !in_u16(c, "乐单区仇解曾查") {
        return 0;
    }
    let prev = if i > 0 { s[i - 1] } else { 0 };
    let intro = ends_u16(&s[..i], i, "叫|名叫|名为|请|给|向|问|谢谢|联系|欢迎|有请|这位|那位|请问|介绍|说起|提到|关于|认识|嘉宾|同学|您好");
    let surname = ends_u16(&s[..i], i, "姓")
        && (left == 0 || starts_u16(tail, left, "名|叫|的"));
    let title = starts_u16(tail, left, "先生|女士|小姐|老师|教授|博士|医生|主任|经理|师傅|总监|将军|校长|院长|主任医师|律师|护士|警官|师父|同学|工长");
    let mut fixed = false;
    let mut block = false;
    match c as u32 {
        0x4e50 => {
            // 乐
            block = in_u16(prev, "快欢娱可安喜游享取玩逗俱康伯");
            fixed = starts_u16(tail, left, "毅|羊|广|进");
            if left > 0
                && tail[0] == '进' as u16
                && starts_u16(tail, left, "进步|进行|进入|进程|进度|进展|进场|进来|进去|进门")
                && !ends_u16(&s[..i], i, "主帅|名将|武将|将军|魏将|曹魏|曹操|部将|先锋|令|派")
            {
                fixed = false;
            }
        }
        0x5355 => {
            // 单
            block = in_u16(prev, "名清账简订表传菜保买双库床孤");
            fixed = starts_u16(tail, left, "雄信|田芳|霁翔|士元");
            if starts_u16(tail, left, "文")
                && !starts_u16(tail, left, "文件|文本|文档|文字|文化|文献|文书")
            {
                fixed = intro || i == 0 || ends_u16(&s[..i], i, "是|了|读|念|记住|记得|写着|知道|一下|说到|把");
            }
        }
        0x533a => {
            // 区
            block = in_u16(prev, "小社景校地园分市街新管特片赛城军战辖病选郊");
        }
        0x4ec7 => {
            // 仇
            block = in_u16(prev, "报复世恩寻");
            fixed = starts_u16(tail, left, "英|远|兆鳌");
        }
        0x89e3 => {
            // 解
            fixed = starts_u16(tail, left, "缙|思深");
            block = prev == '了' as u16
                && !fixed
                && !ends_u16(&s[..i], i, "到了|见了|提了|讲了|问了|请了|读了|选了|叫了|介绍了|认识了|拜访了|联系了|采访了|邀请了|通知了|听说了");
        }
        0x66fe => {
            // 曾
            fixed = starts_u16(tail, left, "国藩|国荃|巩|子曰|仕强|纪泽|荫权|宪梓|公亮|庆红|国祥|小贤|国华|雪麟");
            if starts_u16(tail, left, "明")
                && ends_u16(&s[..i], i, "名叫|名字叫|我叫|他叫|她叫")
            {
                fixed = true;
            }
            if left > 0 && tail[0] == '参' as u16 {
                fixed = zeng_shen(&tail[1..left]);
            }
        }
        0x67e5 => {
            // 查
            block = in_u16(prev, "调检复审核巡排搜督观勘抽普");
            fixed = starts_u16(tail, left, "良镛|良铮|慎行");
        }
        _ => {}
    }
    if !surname && (!(fixed || title) || (block && !intro)) {
        return 0;
    }
    match c as u32 {
        0x4e50 => lex.initial('月' as u16),
        0x5355 => lex.initial('善' as u16),
        0x533a => lex.initial('欧' as u16),
        0x4ec7 => lex.initial('求' as u16),
        0x89e3 => lex.initial('谢' as u16),
        0x66fe => lex.initial('增' as u16),
        0x67e5 => lex.initial('渣' as u16),
        _ => 0,
    }
}

#[inline]
fn ztone(v: u16) -> i32 {
    ((v >> 12) & 7) as i32
}
#[inline]
fn tone(v: u16, t: i32) -> u16 {
    (v & 0x8fff) | ((t as u16) << 12)
}
fn zstop(c: u16) -> i32 {
    if c == '?' as u16 { 1 }
    else if c == '!' as u16 { 2 }
    else if c == '。' as u16 || c == '.' as u16 { 3 }
    else if c == ';' as u16 || c == ':' as u16 || c == '、' as u16 { 5 }
    else { 4 }
}

impl<'a, 's> Front<'a, 's> {
    fn readzh(&mut self, s: &[u16], n: usize, mark: i32, base_off: usize) -> bool {
        if n == 0 || n > COUNT {
            self.b.err = -4;
            return false;
        }
        let dict = *self.dict;
        let mut py = [0u16; COUNT];
        let mut covered = [0u8; COUNT];
        let mut score = [0i32; COUNT + 1];
        let mut markers = [0u16; COUNT];
        markers[..n].copy_from_slice(&self.zhbuf[base_off..base_off + n]);
        for i in 0..n {
            py[i] = dict.initial(s[i]);
        }
        let mut i = 0usize;
        while i < n {
            let r = dict.phrase(&s[i..n], n - i, Some(&mut py[i..n])) as i32;
            i += big(1, r) as usize;
        }
        dict.patch(s, n, &mut py, dict.lex_off(), 8, Some(&mut covered));
        for i in 0..n {
            let c = s[i];
            let t = if i + 1 < n { s[i + 1] } else { 0 };
            let prev = if i > 0 { s[i - 1] } else { 0 };
            let pre = |set: &str| ends_u16(&s[..i], i, set);
            let after = |set: &str| starts_u16(&s[i + 1..n], n - i - 1, set);
            let name = family_reading(&dict, s, i, n);
            if name != 0 {
                py[i] = name;
                if c == '解' as u16
                    && prev == '了' as u16
                    && i > 1
                    && ends_u16(&s[..i - 1], i - 1, "到|见|提|讲|问|请|读|选|叫|介绍|认识|拜访|联系|采访|邀请|通知|找到|听说")
                {
                    py[i - 1] = Z_le5;
                }
            } else if c == '儿' as u16 {
                let lex = i == 0
                    || ends_u16(&s[..i + 1], i + 1, LEXICAL)
                    || starts_u16(&s[i..n], n - i, LEXICAL);
                py[i] = if !lex && pre(SUFFIX) {
                    0x8000 | tone(Z_er2, 5)
                } else {
                    Z_er2
                };
            } else if c == '谁' as u16 {
                py[i] = Z_shei2;
            } else if c == '地' as u16
                && t != 0
                && pre("兴高采烈|悠闲|积极|敏锐|认真|不断|清晰|主动|不住|大胆|熟练|耐心|热情|有趣|细心|大方|温柔|自然|快乐|不停|正确|仔细|流利|飞快|卖力|愉快|平静|努力|响亮|大声|缓慢|一朵|一个一个|一字一句")
            {
                py[i] = Z_de5;
            } else if c == '弹' as u16
                && !in_u16(prev, "子炮枪导炸核榴飞空霰实")
                && (after("回|出|起|开|力|簧|性|跳|拨|射|指|琴|吉他|唱|钢琴|到|向|动|响|飞|进|起来|上")
                    || pre("反|回|轻轻|会|按一下就"))
            {
                py[i] = Z_tan2;
            } else if c == '铺' as u16
                && !in_u16(prev, "床门店商当上下卧钱药")
                && (after("路|设|在|开|着|床|上|到|好|平|满|地|成|垫|了")
                    || pre("新|刚|重新|准备|正|正在|修|先"))
            {
                py[i] = Z_pu1;
            } else if c == '还' as u16 {
                let back = in_u16(prev, "归偿返退交送奉");
                let mut also = false;
                if t == '给' as u16 && !back && !s[big(0, i as i32 - 10) as usize..i].contains(&('把' as u32 as u16)) {
                    let start = i + 2;
                    let end = small(i as i32 + 9, n as i32) as usize;
                    if start < end {
                        for j in start..end {
                            if starts_u16(&s[j..n], n - j, "看了|演示|拍了|念了|表演|录了|播放|做了|举了|展示|解释|带|寄|送|做|买|留|画|唱|准备|发了|介绍|讲|推荐|写|读|设计|安排|倒了|订|选|添|修") {
                                also = true;
                            }
                        }
                    }
                }
                if also || after(STILL) {
                    py[i] = Z_hai2;
                } else if back
                    || pre("还不")
                    || after("了|完|清|回去|房贷|车贷|信用卡|欠款|借款|贷款|债务|债|利息|本金|钱|书|款|不还")
                {
                    py[i] = Z_huan2;
                } else if t == 0 || after("给|过|上|完|回去|回来|掉|到|吧|呢|吗") {
                    let mut give = t == 0
                        && pre("得|能|要|就|快|会|必须|该|该不该|赶紧|还没|还不|已经|没有|一直没|忘了|记得|记着|马上|及时|尽快|明天|下周|下次|按时|按期");
                    let lo = big(i as i32 - 12, 0) as usize;
                    for j in lo..i {
                        if j + 1 < i && (in_u16(s[j], "把将") || starts_u16(&s[j..n], i - j, "借的|借来|借走")) {
                            give = true;
                        }
                        if j + 7 >= i
                            && in_u16(s[j], "书伞钱款账费债车卡笔票杯球包盘碟")
                            && i - j <= 5
                        {
                            give = true;
                        }
                    }
                    if give
                        || pre("图册|杂志|钥匙|借条|手机|电脑|电池|相机|充电器|耳机|东西|贷款|本子|工具|杯子|玩具|衣服|行李|雨衣")
                    {
                        py[i] = Z_huan2;
                    }
                }
            } else if c == '得' as u16
                && after("了奖|了第|了分|到|知|出结论|以|名|益")
                && !pre("看|听|觉|来|记|受|找|说")
            {
                py[i] = Z_de2;
            } else if c == '为' as u16
                && after("您|你|大家|你们|这个|他|她|孩子|我们|您们")
                && !in_u16(prev, "以认成作设分改")
            {
                py[i] = Z_wei4;
            } else if c == '扎' as u16 && after("起|辫子|头发|马尾|好|成|了起来") {
                py[i] = Z_za1;
            } else if covered[i] != 0 {
                continue;
            } else if c == '长' as u16
                && pre("很|太|有点|真|这么|好|多|比较|更|特别|不算|那么|挺")
                && !after("大|高|出|满|成|得|个子")
            {
                py[i] = Z_chang2;
            } else if c == '得' as u16
                && after("了|过奖")
                && !in_u16(prev, "觉显记来值干做听看要使受认玩说办跑")
            {
                py[i] = Z_de2;
            } else if c == '得' as u16
                && t != 0
                && pre("可能|早上|晚上|下午|中午|恐怕|一会儿|明儿|待会儿|还真|以后|之前|到时候")
            {
                py[i] = Z_dei3;
            } else if c == '了' as u16 && after("当初|当前|当天|当地|当年") && !pre("一目|明|直截") {
                py[i] = Z_le5;
            } else if c == '为' as u16
                && t != 0
                && s[big(i as i32 - 14, 0) as usize..i].contains(&('以' as u32 as u16))
                && after("标准|主要|择偶|品牌|基础|中心|目标|核心")
            {
                py[i] = Z_wei2;
            } else if c == '地' as u16
                && t != 0
                && i > 0
                && ((i >= 2 && s[i - 1] == s[i - 2])
                    || pre("飞快|开心|仔细|清楚|突然|认真|悄悄|轻声|耐心|高兴|开心|特别|慢慢|大声|温柔|顺利|自由|安静|愉快|正确|用力|准确|兴奋|起劲|自信|静静|轻轻|高声|好奇|迅速|仔细|小心|平稳|使劲|清晰|大方|尽情|清楚|快乐|熟练|缓慢|紧张|好好|着急|不慌不忙|自在|不断|欢快|卖力"))
            {
                py[i] = Z_de5;
            } else if c == '为' as u16 && pre("温度|度|数值|总数|电量|气温|称") {
                py[i] = Z_wei2;
            } else if c == '得' as u16 {
                if t != 0
                    && (i == 0
                        || pre("我|你|他|她|们|还|可|就|真|先|也|非|都|没准|恐怕|明天|早晨|总|今天|大概|不行")
                        || after("去一趟|去|把|再|赶快|赶紧|出门|抓紧|坐车|回家|小心点|带上|记住|准备一下|提前|注意|按时"))
                    && !pre("吓|急|快|跑|逼|忘|弄|害|写|干|认|说|听|看")
                {
                    py[i] = Z_dei3;
                } else if !pre("取|获|赢|求|习|记") {
                    py[i] = Z_de5;
                }
            } else if in_u16(c, "吗呢吧么呀嘛啦们着") && (t == 0 || in_u16(c, "们着么")) {
                py[i] = tone(py[i], 5);
            } else if c == '了' as u16 && t == 0 {
                py[i] = Z_le5;
            } else if c == '个' as u16 && in_u16(prev, "这那个哪几每一两三四五六七八九十上整") {
                py[i] = Z_ge5;
            } else if c == '行' as u16
                && in_u16(prev, "一两几二三四五六七八九十每各这那换按")
                && !after("动|走|进|驶|为|人|业|星")
            {
                py[i] = Z_hang2;
            } else if c == '一' as u16 {
                py[i] = Z_yi1;
            } else if c == '不' as u16 {
                py[i] = Z_bu4;
            } else if c == prev && in_u16(c, "爸妈爷奶姐哥弟妹叔宝娃") {
                py[i] = tone(py[i], 5);
            }
            // 注意上面的 continue 在循环内只对当前 i 生效。
            if i >= n {
                break;
            }
        }
        dict.patch(s, n, &mut py, dict.custom_off(), 8, None);
        let digits = "零一二三四五六七八九";
        dict.boundaries(s, n, &mut covered, &mut score);
        let mut total = 0i32;
        for i in 0..n {
            let p = py[i];
            let rid = ((p >> 5) & 127) as usize;
            if rid < 25
                || rid >= RHYMES.len()
                || ztone(p) == 0
                || (p & 31) > 24
            {
                self.b.stats.unknown_han += 1;
                self.b.err = -5;
                return false;
            }
            if p & 32768 == 0 {
                total += 1;
            }
            if i + 1 == n {
                continue;
            }
            let mut tt = ztone(p);
            let v1 = ztone(py[i + 1]);
            let c = s[i];
            if in_u16(c, "一不") && i > 0 && s[i - 1] == s[i + 1] && !in_u16(s[i + 1], digits) {
                tt = 5;
            } else if c == '不' as u16 && v1 == 4 {
                tt = 2;
            } else if c == '一' as u16
                && (i == 0 || s[i - 1] != '第' as u16)
                && !in_u16(s[i + 1], digits)
                && (i == 0 || !in_u16(s[i - 1], digits))
            {
                if v1 == 4 || s[i + 1] == '个' as u16 {
                    tt = 2;
                } else if (1..=3).contains(&v1) {
                    tt = 4;
                }
            }
            if tt == 3 && v1 == 3 {
                tt = 2;
            }
            py[i] = tone(p, tt);
        }
        let mut j = 0i32;
        for i in 0..n {
            if py[i] & 32768 != 0 {
                continue;
            }
            let rest = total - 1 - j;
            let cc = (py[i] & 31) as usize;
            let v = ((py[i] >> 5) & 127) as usize;
            let t = ztone(py[i]);
            let q_start = if cc != 0 { 0 } else { 1 };
            for q in q_start..2 {
                let (pid, ptone) = if q != 0 { (v as i32, t) } else { (cc as i32, 0) };
                let row = match self.add(pid, ptone) {
                    Some(r) => r,
                    None => return false,
                };
                let p0 = py[i];
                let cue = covered[i];
                let next_er = i + 1 < n && (py[i + 1] & 32768) != 0;
                self.set_p(row, 5, fl(cue & 1 != 0));
                self.set_p(row, 6, fl((cue & 2) != 0 || next_er));
                self.set_p(row, 7, ((cue >> 2) as i32) * (TQ / 2));
                let f85 = frac(8, 5);
                self.set_p(row, 4 + cc, f85);
                self.set_p(row, 4 + v, f85);
                self.set_p(row, 71 + t as usize, 2 * TQ);
                let ai = markers[i];
                if ai != 0 {
                    self.set_p(row, 4, -f85);
                    self.set_p(row, 5, fl(ai == 1));
                    self.set_p(row, 6, fl(ai == 2));
                    self.set_p(row, 7, TQ / 2);
                }
                self.set_p(row, 77, fl(j == 0));
                self.set_p(row, 78, fl(rest == 0));
                self.set_p(row, 79, unitf(j, 4));
                self.set_p(row, 80, unitf(rest, 4));
                self.set_p(row, 81, fl(q == 0));
                self.set_p(row, 82, fl(cc == 0));
                self.set_p(row, 83, fl(t == 5));
                self.set_p(row, 84, 4 * fl(next_er));
                if (1..=5).contains(&mark) {
                    self.set_p(row, 84 + mark as usize, TQ);
                }
                self.set_p(row, 90, frac(small(total, 18), 12));
                self.set_p(row, 91, fl(in_u16(s[i], "的地得到是和们了过把被再也又在就都吗呢着吧给个要会很将把向从上下一不这那并还而让对你我他她它去来")));
                self.set_p(row, 92, fl(in_u16(s[i], "零一幺二三四五六七八九两百千万亿点")));
                let ini = INITIALS[cc];
                let rhy = RHYMES[v];
                for k in 0..5 {
                    self.set_p(row, 93 + k, fl((ini & (1 << k)) != 0));
                    self.set_p(row, 98 + k, fl((rhy & (1 << k)) != 0));
                }
                self.set_p(row, 103, frac(1, rest + 1));
                let _ = p0;
            }
            j += 1;
        }
        true
    }

    fn zh(&mut self, s: &[u16], n: usize, base_off: usize) -> bool {
        let mut i = 0usize;
        let mut prev = -1i32;
        while i < n {
            while i < n && !is_cn(s[i]) {
                i += 1;
            }
            if i == n {
                break;
            }
            let l = i;
            while i < n && is_cn(s[i]) {
                i += 1;
            }
            let end = i;
            let mut mark = 0i32;
            while i < n && !is_cn(s[i]) {
                let k = zstop(s[i]);
                if mark == 0 || k < mark || (k == 5 && mark == 4) {
                    mark = k;
                }
                i += 1;
            }
            if prev >= 0 {
                let row = match self.add(3, 0) {
                    Some(r) => r,
                    None => return false,
                };
                if (1..=5).contains(&prev) {
                    self.set_p(row, 84 + prev as usize, TQ);
                }
            }
            if !self.readzh(&s[l..end], end - l, mark, base_off + l) {
                return false;
            }
            prev = mark;
        }
        if prev < 0 {
            self.b.err = -5;
            return false;
        }
        if self.add(2, 0).is_none() {
            return false;
        }
        let nn = self.b.part_n;
        let mut start = 0i32;
        let mut to = 0i32;
        for k in 0..nn {
            let row = self.b.part_off + 20 + (k as usize) * 212;
            let pid = self.b.out[row] as i32;
            if pid < 4 {
                start = k;
                to = k + 1;
                while to < nn {
                    let r2 = self.b.part_off + 20 + (to as usize) * 212;
                    if (self.b.out[r2] as i32) < 4 {
                        break;
                    }
                    to += 1;
                }
            }
            let left = k - start;
            let right = if pid < 4 { 0 } else { to - k };
            let r = self.b.part_off + 20 + (k as usize) * 212;
            self.set_p(r, 0, unitf(left, 6));
            self.set_p(r, 1, unitf(right, 6));
            self.set_p(r, 2, frac(left, big(1, left + right)));
            self.set_p(r, 3, frac(k, big(1, nn - 1)));
        }
        true
    }
}

#[inline]
fn eid(x: u8) -> i32 {
    let x = x as i32;
    if x < 24 { x + 4 } else if x == 32 { 43 } else if x == 47 { 44 } else { 28 + (x - 24) / 3 }
}
#[inline]
fn estress(x: u8) -> i32 {
    let x = x as i32;
    if x < 24 { 0 } else { (x - 24) % 3 + 1 }
}
fn assign(w: &mut Token, vals: &[i8]) {
    w.n = vals.len() as u8;
    for (i, v) in vals.iter().enumerate() {
        w.ph[i] = *v;
    }
}
fn eq_word(w: &[u8], s: &str) -> bool {
    w == s.as_bytes()
}

impl<'a, 's> Front<'a, 's> {
    fn spell(&mut self, ch: u8) -> bool {
        if !(b'a'..=b'z').contains(&ch) {
            return true;
        }
        if self.nw >= EN_MAX {
            self.b.err = -4;
            return false;
        }
        let idx = self.nw;
        let mut t = Token::default();
        t.word[0] = b':';
        t.word[1] = ch;
        t.word[2] = 0;
        t.n = 0;
        t.stop = 0;
        let v = &ABC[8 * (ch - b'a') as usize..8 * (ch - b'a') as usize + 8];
        while (t.n as usize) < 8 && v[t.n as usize] != 255 {
            t.ph[t.n as usize] = v[t.n as usize] as i8;
            t.n += 1;
        }
        t.spelled = true;
        t.func = false;
        self.words[idx] = t;
        self.nw += 1;
        true
    }

    fn addtoken(&mut self, s: &[u16], l: usize, mut camel: bool) -> bool {
        if l < 1 {
            return true;
        }
        if self.nw >= EN_MAX {
            self.b.err = -4;
            return false;
        }
        let mut w = Token::default();
        let mut upper = true;
        let mut k = 0i32;
        let mut special = false;
        if l <= 32 {
            for j in 0..l {
                w.word[j] = lower_ascii(s[j]);
                if s[j] >= 'a' as u16 && s[j] <= 'z' as u16 {
                    upper = false;
                }
            }
            w.word[l] = 0;
            let mut ph = [0i8; 48];
            k = self.dict.english(&w.word, &mut ph);
            if k < 0 {
                self.b.err = -3;
                return false;
            }
            if k > 0 {
                w.ph = ph;
            }
            let ws = word_slice(&w.word);
            special = wordset(ws, ACR)
                || (upper && l == 1 && s[0] == 'A' as u16)
                || (upper
                    && l > 1
                    && l <= 4
                    && !wordset(ws, LEX)
                    && (k == 0 || wordset(ws, "uk|us|it|eu|usa|cd|ny|ai|ad|hp|diy|dvd|am|pm")));
            if k != 0 && (!special || wordset(ws, LEX) || wordset(ws, CUSTOM)) {
                w.spelled = false;
                w.func = wordset(ws, FUNCS);
                w.stop = 0;
                w.n = k as u8;
                self.words[self.nw] = w;
                self.nw += 1;
                return true;
            }
            if special {
                camel = false;
            }
        }
        if camel && !(0..l).any(|i| s[i] == '\'' as u16) {
            let mut a = 0usize;
            let mut i = 1usize;
            while i < l {
                if s[i] >= 'A' as u16
                    && s[i] <= 'Z' as u16
                    && (s[i - 1] >= 'a' as u16 || (i + 1 < l && s[i + 1] >= 'a' as u16))
                {
                    if !self.addtoken(&s[a..i], i - a, false) {
                        return false;
                    }
                    a = i;
                }
                i += 1;
            }
            if a != 0 {
                return self.addtoken(&s[a..l], l - a, false);
            }
        }
        let ws = word_slice(&w.word);
        if k == 0 && (l > 32 || (!wordset(ws, ACR) && (l > 4 || !upper))) {
            self.b.stats.spelled += 1;
        }
        for i in 0..l {
            if !self.spell(lower_ascii(s[i])) {
                return false;
            }
        }
        true
    }

    fn en(&mut self, s: &[u16], n: usize) -> bool {
        self.nw = 0;
        let mut yesterday = false;
        let mut i = 0usize;
        while i < n {
            let c = s[i];
            if is_latin(c) {
                let mut j = i + 1;
                while j < n && (is_latin(s[j]) || (s[j] == '\'' as u16 && j + 1 < n && is_latin(s[j + 1]))) {
                    j += 1;
                }
                if !self.addtoken(&s[i..j], j - i, true) {
                    return false;
                }
                if self.nw > 0 && eq_word(word_slice(&self.words[self.nw - 1].word), "yesterday") {
                    yesterday = true;
                }
                i = j;
            } else {
                let m = if c == '。' as u16 {
                    b'.'
                } else if c == '、' as u16 {
                    b','
                } else if c < 128 {
                    c as u8
                } else {
                    0
                };
                if self.nw > 0
                    && m != 0
                    && in_ascii(m as char, ".,:;!?")
                    && (self.words[self.nw - 1].stop == 0 || m == b'!' || m == b'?')
                {
                    self.words[self.nw - 1].stop = m;
                }
                i += 1;
            }
        }
        if self.nw == 0 {
            self.b.err = -5;
            return false;
        }
        let nw = self.nw;
        for i in 0..nw {
            let mut w = self.words[i];
            if w.spelled || wordset(word_slice(&w.word), CUSTOM) {
                continue;
            }
            let end = w.stop != 0 || i + 1 == nw;
            let prev_w = if i > 0 && self.words[i - 1].stop == 0 {
                self.words[i - 1].word
            } else {
                [0u8; 34]
            };
            let next_w = if !end { self.words[i + 1].word } else { [0u8; 34] };
            let next_ph0 = if !end { self.words[i + 1].ph[0] } else { 0 };
            let k = word_slice(&w.word);
            let prev = word_slice(&prev_w);
            let nxt = word_slice(&next_w);
            let v = !end && (next_ph0 as u8) >= 24;
            if eq_word(k, "a") && (end || wordset(prev, "letter|capital|type|press|key|plan|grade")) {
                assign(&mut w, &[48]);
            } else if eq_word(k, "the") && v {
                assign(&mut w, &[3, 56]);
            } else if eq_word(k, "to") && !end && !v {
                assign(&mut w, &[17, 32]);
            } else if eq_word(k, "for") && !end {
                assign(&mut w, &[4, 47]);
            } else if eq_word(k, "of") && !end {
                assign(&mut w, &[32, 19]);
            } else if eq_word(k, "was") && !end {
                assign(&mut w, &[20, 32, 22]);
            } else if eq_word(k, "can") && !end && wordset(prev, "i|we|they|you|she|he|it|who") {
                assign(&mut w, &[8, 32, 11]);
            } else if eq_word(k, "and") && (prev.is_empty() || end) {
                assign(&mut w, &[27, 11, 2]);
            } else if eq_word(k, "read") && eq_word(nxt, "me") {
                assign(&mut w, &[14, 54, 2]);
            } else if eq_word(k, "read")
                && (wordset(prev, "already|has|have|had|just|i've|we've") || yesterday)
            {
                assign(&mut w, &[14, 42, 2]);
            } else if eq_word(k, "live")
                && (wordset(nxt, "music|show|concert|broadcast|stream|video|performance|recording")
                    || wordset(prev, "go|going|watch"))
            {
                assign(&mut w, &[9, 39, 19]);
            } else if eq_word(k, "record")
                && wordset(prev, "the|a|my|your|new|his|our|her|world")
            {
                assign(&mut w, &[14, 42, 8, 47, 2]);
            } else if eq_word(k, "close") {
                assign(
                    &mut w,
                    &[8, 9, 57, if wordset(nxt, "to|by|enough|together|friends")
                        || (end && wordset(prev, "too|very|so|pretty|quite|come|stay"))
                    { 15 } else { 22 }],
                );
            } else if eq_word(k, "use") {
                assign(
                    &mut w,
                    &[21, 66, if wordset(prev, "of|in|for|the|no|good|its") { 15 } else { 22 }],
                );
            } else if eq_word(k, "wind") {
                assign(&mut w, &[20, if wordset(nxt, "up|the|down") { 39 } else { 51 }, 11, 2]);
            } else if eq_word(k, "lives") && wordset(prev, "their|our|your|many") {
                assign(&mut w, &[9, 39, 19, 22]);
            } else if eq_word(k, "lead") {
                assign(&mut w, &[9, if wordset(nxt, "pencil|pipe|paint|weight") { 42 } else { 54 }, 2]);
            } else if eq_word(k, "minute") && eq_word(nxt, "detail") {
                assign(&mut w, &[10, 41, 11, 66, 17]);
            } else if eq_word(k, "present") && wordset(prev, "to|please|will|can|could") {
                assign(&mut w, &[13, 14, 53, 22, 42, 11, 17]);
            } else if eq_word(k, "bow") {
                assign(&mut w, &[0, if wordset(prev, "take|to|a") && !wordset(nxt, "tie|and") { 36 } else { 57 }]);
            } else if eq_word(k, "second") && eq_word(nxt, "hand") {
                assign(&mut w, &[15, 42, 8, 32, 11, 2]);
            }
            self.words[i] = w;
        }
        let mut left = 0usize;
        let mut end = 0usize;
        for i in 0..nw {
            if i == end {
                left = i;
                loop {
                    end += 1;
                    if end >= nw || self.words[end - 1].stop != 0 {
                        break;
                    }
                }
            }
            let w = self.words[i];
            let l = w.n as usize;
            let mark = if self.words[end - 1].stop != 0 {
                self.words[end - 1].stop
            } else {
                b'.'
            };
            let mut vc = 0i32;
            for j in 0..l {
                if w.ph[j] as u8 >= 24 {
                    vc += 1;
                }
            }
            for j in 0..l {
                let mut v = -1i32;
                let mut best = 255i32;
                for k in 0..l {
                    if w.ph[k] as u8 >= 24 {
                        let err = if k < j { 2 * (j - k) as i32 + 1 } else { 2 * (k - j) as i32 };
                        if err < best {
                            best = err;
                            v = k as i32;
                        }
                    }
                }
                let id = eid(w.ph[j] as u8);
                let mut tn = estress(w.ph[j] as u8);
                if tn == 0 {
                    tn = if v > j as i32 { 4 } else { 5 };
                }
                let row = match self.add(id, tn) {
                    Some(r) => r,
                    None => return false,
                };
                self.set_p(row, (id - 4) as usize, TQ);
                if v >= 0 {
                    let vv = w.ph[v as usize] as u8;
                    self.set_p(row, (41 + eid(vv) - 28) as usize, TQ);
                    self.set_p(row, 57 + estress(vv) as usize, TQ);
                    self.set_p(row, 61, fl(v < j as i32));
                    self.set_p(row, 62, fl(v == j as i32));
                    self.set_p(row, 63, fl(v > j as i32));
                }
                self.set_p(row, 64, fl(j == 0));
                self.set_p(row, 65, fl(j + 1 == l));
                self.set_p(row, 66, frac(j as i32, big(l as i32 - 1, 1)));
                self.set_p(row, 67, unitf(l as i32, 7));
                self.set_p(row, 68, unitf(vc, 3));
                self.set_p(row, 69, fl(w.func));
                self.set_p(row, 70, fl(w.spelled));
                self.set_p(row, 71, fl(nw == 1));
                self.set_p(row, 72, fl(i == left));
                self.set_p(row, 73, fl(i == end - 1));
                self.set_p(row, 74, unitf((i - left) as i32, 4));
                self.set_p(row, 75, unitf((end - i - 1) as i32, 4));
                self.set_p(row, 76, frac((i - left) as i32, big((end - 1 - left) as i32, 1)));
                self.set_p(row, 77, frac(i as i32, big(nw as i32 - 1, 1)));
                self.set_p(row, 78, unitf((end - left) as i32, 12));
                self.set_p(row, 79, fl(mark == b'?'));
                self.set_p(row, 80, fl(mark == b'!'));
                self.set_p(row, 81, fl(in_ascii(mark as char, ",:;")));
                self.set_p(row, 82, fl(end == nw));
                self.set_p(row, 83, fl(left == 0));
                self.set_p(row, 84, fl(i + 1 < nw && self.words[i + 1].func));
                self.set_p(row, 85, fl(i > 0 && self.words[i - 1].func));
                self.set_p(row, 86, fl(i + 1 == nw && j + 1 == l));
                let idu = id as usize;
                let cm = if idu < CLASSMASK.len() { CLASSMASK[idu] } else { 0 };
                for k in 0..17 {
                    self.set_p(row, 87 + k, fl((cm & (1u32 << k)) != 0));
                }
            }
            if w.stop != 0 && i + 1 < nw {
                let row = match self.add(3, 0) {
                    Some(r) => r,
                    None => return false,
                };
                self.set_p(row, 79, fl(mark == b'?'));
                self.set_p(row, 80, fl(mark == b'!'));
                self.set_p(row, 81, fl(in_ascii(mark as char, ",:;")));
                self.set_p(row, 82, TQ);
                self.set_p(row, 83, fl(in_ascii(mark as char, ".!?;")));
            }
        }
        if self.add(2, 0).is_none() {
            return false;
        }
        let last = self.b.part_n - 1;
        for j in 79..82 {
            let r0 = self.b.part_off + 20;
            let r1 = r0 + 212;
            let v1 = self.get_p(r1, j);
            self.set_p(r0, j, v1);
            let rl = self.b.part_off + 20 + (last as usize) * 212;
            let rlm1 = self.b.part_off + 20 + ((last - 1) as usize) * 212;
            let vm1 = self.get_p(rlm1, j);
            self.set_p(rl, j, vm1);
        }
        true
    }

    fn route(&mut self, n: usize, mix: bool) -> i32 {
        let norm = *self.norm;
        let mut pause = 0i32;
        let mut i = 0usize;
        while i < n {
            while i < n && !is_latin(norm[i]) && !is_cn(norm[i]) {
                i += 1;
            }
            if i == n {
                break;
            }
            let english = is_latin(norm[i]);
            let first = i;
            i += 1;
            while i < n && !(if english { is_cn(norm[i]) } else { is_latin(norm[i]) }) {
                i += 1;
            }
            let mut end = i;
            while end > first && is_white(norm[end - 1]) {
                end -= 1;
            }
            if !self.b.begin(english, mix, pause) {
                return self.b.err;
            }
            let sl = &norm[first..end];
            let ok = if english {
                self.en(sl, end - first)
            } else {
                self.zh(sl, end - first, first)
            };
            if !ok {
                return self.b.err;
            }
            while end > first && in_u16(norm[end - 1], "”’\"') ]】") {
                end -= 1;
            }
            let c = if end > first { norm[end - 1] } else { 0 };
            pause = if in_u16(c, "!?。.") {
                27
            } else if in_u16(c, ",;:…") {
                15
            } else if c == '、' as u16 {
                9
            } else {
                0
            };
        }
        self.b.finish(mix)
    }
}

pub fn text_plan(
    scratch: &mut TextScratch,
    lex_data: &[u8],
    text: &str,
    style: i32,
    out: &mut [u8],
) -> Result<(usize, PlanStats), i32> {
    if !(0..=3).contains(&style) || out.len() < 16 {
        return Err(-1);
    }
    let lex = match Lex::load(lex_data) {
        Some(l) => l,
        None => return Err(-3),
    };
    let b = Builder::init(out, style);
    let mut f = Front {
        dict: &lex,
        b,
        src: &mut scratch.src,
        norm: &mut scratch.norm,
        zhbuf: &mut scratch.zhbuf,
        py: &mut scratch.py,
        covered: &mut scratch.covered,
        score: &mut scratch.score,
        words: &mut scratch.words,
        nw: 0,
        nout: 0,
    };
    let n = f.decode(text.as_bytes());
    if n < 0 {
        return Err(n);
    }
    let n = f.normal(n as usize);
    if n < 0 {
        return Err(n);
    }
    let n = f.assistant_run(n as usize);
    let mut mix = false;
    for i in 0..n {
        mix |= is_latin(f.norm[i]);
    }
    let res = f.route(n, mix);
    if res < 0 {
        return Err(res);
    }
    let stats = f.b.stats;
    Ok((res as usize, stats))
}
