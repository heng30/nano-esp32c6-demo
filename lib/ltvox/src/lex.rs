//! 词库（CH8LEX03）查询：汉字初值/词组/多音字补丁与英文查表。

use crate::model::{le_u16, le_u32};
use crate::text_tables::{CUE_COMMON, CUE_FUNCTION};

#[inline]
fn u24(b: &[u8], p: usize) -> usize {
    le_u16(&b[p..p + 2]) as usize | ((b[p + 2] as usize) << 16)
}

#[derive(Clone, Copy)]
pub struct Lex<'a> {
    pub data: &'a [u8],
    off: [usize; 5],
    base: usize,
    phr: usize,
    lex: usize,
    custom: usize,
    eng: usize,
    last: usize,
}

fn seg_matches_u16(a: &[u16], n: usize, seg: &str) -> bool {
    let mut it = seg.chars();
    for i in 0..n {
        match it.next() {
            Some(c) if (c as u32) as u16 == a[i] => {}
            _ => return false,
        }
    }
    it.next().is_none()
}

pub fn oneof_u16(a: &[u16], n: usize, dict: &str) -> bool {
    if n == 0 {
        return false;
    }
    for seg in dict.split('|') {
        if !seg.is_empty() && seg_matches_u16(a, n, seg) {
            return true;
        }
    }
    false
}

pub fn edge_u16(a: &[u16], n: usize, dict: &str, last: bool) -> bool {
    for seg in dict.split('|') {
        if seg.is_empty() {
            continue;
        }
        let k = seg.chars().count();
        if k <= n {
            let start = if last { n - k } else { 0 };
            if seg_matches_u16(&a[start..start + k], k, seg) {
                return true;
            }
        }
    }
    false
}

pub fn starts_u16(a: &[u16], n: usize, dict: &str) -> bool {
    edge_u16(a, n, dict, false)
}

pub fn ends_u16(a: &[u16], n: usize, dict: &str) -> bool {
    edge_u16(a, n, dict, true)
}

pub fn in_u16(c: u16, set: &str) -> bool {
    set.chars().any(|x| (x as u32) as u16 == c)
}

pub fn in_ascii(c: char, set: &str) -> bool {
    set.chars().any(|x| x == c)
}

fn eq_bytes(a: &[u8], b: &[u8]) -> bool {
    a == b
}

pub fn wordset(word: &[u8], dict: &str) -> bool {
    if word.is_empty() {
        return false;
    }
    for seg in dict.split('|') {
        if seg.is_empty() {
            continue;
        }
        if eq_bytes(word, seg.as_bytes()) {
            return true;
        }
    }
    false
}

impl<'a> Lex<'a> {
    pub fn load(data: &'a [u8]) -> Option<Self> {
        if data.len() < 64 || &data[..8] != b"CH8LEX03" || le_u32(&data[8..12]) as usize != data.len() {
            return None;
        }
        let mut off = [0usize; 5];
        for i in 0..5 {
            off[i] = le_u32(&data[12 + 4 * i..16 + 4 * i]) as usize;
            if off[i] >= data.len() || off[i] < 64 || (i > 0 && off[i] <= off[i - 1]) {
                return None;
            }
        }
        if off[1] - off[0] < 31626
            || off[2] - off[1] < 191696
            || off[3] - off[2] < 332
            || off[4] - off[3] < 332
            || data.len() - off[4] < 12
        {
            return None;
        }
        let eng = off[4];
        let blocks = le_u32(&data[eng..eng + 4]) as usize;
        let tablen = le_u32(&data[eng + 4..eng + 8]) as usize;
        let slots = le_u32(&data[eng + 8..eng + 12]) as usize;
        if blocks == 0
            || blocks > 65535
            || !(1024..=8192).contains(&tablen)
            || (tablen & 1) != 0
            || slots > 16384
            || (slots & 7) != 0
            || data.len() - off[4] < 12 + tablen + slots + 5 * blocks + 3 + 2
        {
            return None;
        }
        let n = data.len();
        Some(Self {
            data,
            off,
            base: off[0],
            phr: off[1],
            lex: off[2],
            custom: off[3],
            eng: off[4],
            last: n,
        })
    }

    pub fn lex_off(&self) -> usize { self.lex }
    pub fn custom_off(&self) -> usize { self.custom }
    pub fn initial(&self, ch: u16) -> u16 {
        let bit = (ch as u32 - 0x4e00) * 11;
        let p = self.base + 2760 + (bit >> 3) as usize;
        let packed = le_u16(&self.data[p..p + 2]) as u32 | ((self.data[p + 2] as u32) << 16);
        let idx = ((packed >> (bit & 7)) & 2047) as usize;
        le_u16(&self.data[self.base + 2 * idx..self.base + 2 * idx + 2])
    }

    pub fn phrase(&self, s: &[u16], n: usize, mut py: Option<&mut [u16]>) -> u32 {
        if n < 2 {
            return 0;
        }
        let h = s[0] as i32 - 0x4e00;
        let phr = self.phr;
        let index = phr + 4214;
        let data = index + 3939;
        let pos = index + 3 * ((h >> 4) as usize);
        let mut p = data + u24(self.data, pos);
        let mut stop = data + u24(self.data, pos + 3);
        let mut answer = 0u32;
        while p < stop {
            let item = le_u16(&self.data[p..p + 2]) as i32;
            p += 2;
            let id = item & 15;
            if id > (h & 15) {
                return 0;
            }
            let mut size = item >> 4;
            if size == 4095 {
                size = le_u16(&self.data[p..p + 2]) as i32;
                p += 2;
            }
            if id != (h & 15) {
                p += size as usize;
                continue;
            }
            stop = p + size as usize;
            let mut second = 0x4e00i32;
            let mut best = 0usize;
            let mut count = 0usize;
            let mut sub = 0usize;
            while p < stop {
                let op = self.data[p] as i32;
                p += 1;
                let tag;
                if op < 96 {
                    second += op / 6;
                    tag = op % 6;
                } else if op < 246 {
                    let k = self.data[p] as i32;
                    p += 1;
                    second += ((op - 96) << 5) | (k >> 3);
                    tag = k & 7;
                } else {
                    second += le_u16(&self.data[p..p + 2]) as i32;
                    p += 2;
                    tag = op - 246;
                }
                if second > s[1] as i32 {
                    break;
                }
                let fmt = if tag == 8 {
                    let v = self.data[p] as i32;
                    p += 1;
                    v
                } else {
                    self.data[phr + 4206 + tag as usize] as i32
                };
                let length = fmt & 15;
                let num = fmt >> 4;
                let mut m = second == s[1] as i32 && length as usize <= n;
                for j in 2..length as usize {
                    let a = self.data[p] as i32;
                    p += 1;
                    if a >= 174 {
                        let cp = 0x4e00 + ((a - 174) << 8) + self.data[p] as i32;
                        p += 1;
                        if m && s[j] as i32 != cp {
                            m = false;
                        }
                    } else if m && s[j] != le_u16(&self.data[phr + 2 * a as usize..phr + 2 * a as usize + 2]) {
                        m = false;
                    }
                }
                if m {
                    if length <= 5 {
                        answer |= 1u32 << length;
                    }
                    if length as usize > best {
                        best = length as usize;
                        count = num as usize;
                        sub = p;
                    }
                }
                for _ in 0..num {
                    let step = if self.data[p] < 250 { 1 } else { 2 };
                    p += step;
                }
            }
            if let Some(ref mut pyv) = py {
                for _ in 0..count {
                    let mut sp = sub;
                    let x = self.data[sp] as i32;
                    sp += 1;
                    let id = if x < 250 {
                        x
                    } else {
                        let hi = (x - 250) << 8;
                        let lo = self.data[sp] as i32;
                        sp += 1;
                        hi + lo
                    };
                    let edit = phr + 348 + 3 * id as usize;
                    let idx = self.data[edit] as usize;
                    pyv[idx] = le_u16(&self.data[edit + 1..edit + 3]);
                }
            }
            return best as u32;
        }
        0
    }

    fn lengths(&self, s: &[u16], n: usize, z: usize, bits: u32) -> u32 {
        let data = z + 4 * (1 + (20992usize >> bits));
        let block = ((s[0] as usize - 0x4e00) >> bits) as usize;
        let head = (s[0] as usize) & ((1usize << bits) - 1);
        let mut c = data + le_u32(&self.data[z + block * 4..z + block * 4 + 4]) as usize;
        let stop = data + le_u32(&self.data[z + block * 4 + 4..z + block * 4 + 8]) as usize;
        let mut answer = 0u32;
        while c < stop && self.data[c] as usize <= head {
            let f = self.data[c] as usize;
            let l = (self.data[c + 1] & 15) as usize;
            let m = (self.data[c + 1] >> 4) as usize;
            c += 2;
            if f == head && l >= 2 && l <= 5 && l <= n {
                let mut j = 1;
                while j < l
                    && s[j] == le_u16(&self.data[c + (j - 1) * 2..c + (j - 1) * 2 + 2])
                {
                    j += 1;
                }
                if j == l {
                    answer |= 1u32 << l;
                }
            }
            c += 2 * (l - 1) + 3 * m;
        }
        answer
    }

    pub fn boundaries(&self, s: &[u16], n: usize, cue: &mut [u8], score: &mut [i32]) {
        score[n] = 0;
        for i in (0..n).rev() {
            let mut best = score[i + 1] + if in_u16(s[i], CUE_FUNCTION) { 6 } else { 0 };
            let mut jump = 1usize;
            let a = self.lengths(&s[i..n], n - i, self.lex, 8);
            let b = self.phrase(&s[i..n], n - i, None);
            let maxj = (5usize).min(n - i);
            for j in 2..=maxj {
                let val = if (a & (1u32 << j)) != 0 || oneof_u16(&s[i..i + j], j, CUE_COMMON) {
                    if j == 2 { 125 } else if j == 3 { 245 } else { 325 }
                } else if (b & (1u32 << j)) != 0 {
                    if j == 2 { 88 } else if j == 3 { 168 } else { 288 }
                } else if j == 2 && s[i] == s[i + 1] {
                    90
                } else {
                    continue;
                };
                let val = val + score[i + j];
                if val > best {
                    best = val;
                    jump = j;
                }
            }
            score[i] = best;
            cue[i] = jump as u8;
        }
        let mut i = 0usize;
        while i < n {
            let jump = cue[i] as usize;
            for j in 0..jump {
                cue[i + j] = ((j == 0) as u8) + 2 * ((j + 1 == jump) as u8) + 4 * (3usize.min(jump - 1)) as u8;
            }
            i += jump;
        }
    }

    pub fn patch(
        &self,
        s: &[u16],
        n: usize,
        py: &mut [u16],
        z: usize,
        bits: u32,
        mut covered: Option<&mut [u8]>,
    ) {
        let data = z + 4 * (1 + (20992usize >> bits));
        let mut i = 0usize;
        while i < n {
            let block = ((s[i] as usize - 0x4e00) >> bits) as usize;
            let head = (s[i] as usize) & ((1usize << bits) - 1);
            let mut c = data + le_u32(&self.data[z + block * 4..z + block * 4 + 4]) as usize;
            let stop = data + le_u32(&self.data[z + block * 4 + 4..z + block * 4 + 8]) as usize;
            let mut best = 0usize;
            let mut num = 0usize;
            let mut sub = 0usize;
            while c < stop && self.data[c] as usize <= head {
                let f = self.data[c] as usize;
                let l = (self.data[c + 1] & 15) as usize;
                let m = (self.data[c + 1] >> 4) as usize;
                c += 2;
                if f == head && l > best && i + l <= n {
                    let mut j = 1;
                    while j < l
                        && s[i + j] == le_u16(&self.data[c + (j - 1) * 2..c + (j - 1) * 2 + 2])
                    {
                        j += 1;
                    }
                    if j == l {
                        best = l;
                        num = m;
                        sub = c + (l - 1) * 2;
                    }
                }
                c += 2 * (l - 1) + 3 * m;
            }
            for k in 0..num {
                let s0 = self.data[sub + 3 * k] as usize;
                py[i + s0] = le_u16(&self.data[sub + 3 * k + 1..sub + 3 * k + 3]);
            }
            if let Some(ref mut cov) = covered {
                for j in 0..best {
                    cov[i + j] = 1;
                }
            }
            i += if best > 0 { best } else { 1 };
        }
    }

    pub fn english(&self, word: &[u8], out: &mut [i8; 48]) -> i32 {
        let eng = self.eng;
        let blocks = le_u32(&self.data[eng..eng + 4]) as usize;
        let tablen = le_u32(&self.data[eng + 4..eng + 8]) as usize;
        let slots = le_u32(&self.data[eng + 8..eng + 12]) as usize;
        let tab = eng + 12;
        let dict = tab + tablen;
        let keys = dict + slots;
        let offsets = keys + 2 * blocks;
        let stream = offsets + 3 * (blocks + 1);
        let offset = |b: usize| -> usize {
            let v = offsets + 3 * b;
            le_u16(&self.data[v..v + 2]) as usize | ((self.data[v + 2] as usize) << 16)
        };
        let mut key = 0u32;
        for i in 0..3 {
            if word[i] == 0 {
                break;
            }
            let c = if word[i] == b'\'' {
                1u32
            } else {
                word[i] as u32 - b'a' as u32 + 2
            };
            key |= c << (10 - i * 5);
        }
        let probe = |b: usize, first: bool, out: &mut [i8; 48]| -> i32 {
            let lo = offset(b);
            let hi = offset(b + 1);
            if lo >= hi || hi > self.last - stream - 2 {
                return -2;
            }
            let mut p = stream + lo;
            let end = stream + hi;
            let mut bit = 0u32;
            let mut name = [0u8; 34];
            let mut wa = 0usize;
            let mut pa = 0usize;
            while p < end {
                if p + 2 >= self.data.len() {
                    return -2;
                }
                let data = ((self.data[p] as u32) << 16)
                    | ((self.data[p + 1] as u32) << 8)
                    | self.data[p + 2] as u32;
                let window = (data >> (9 - bit)) & 32767;
                let mut item = le_u16(&self.data[tab + 2 * ((window >> 6) as usize)..tab + 2 * ((window >> 6) as usize) + 2]) as u32;
                if item & 0x8000 != 0 {
                    let len = 1 + ((item >> 12) & 7);
                    if len > 6 {
                        return -2;
                    }
                    let ix = (item & 4095) + ((window & 63) >> (6 - len));
                    if 2 * ix as usize >= tablen {
                        return -2;
                    }
                    item = le_u16(&self.data[tab + 2 * ix as usize..tab + 2 * ix as usize + 2]) as u32;
                }
                let used = item >> 11;
                let slot = ((item & 2047) * 8) as usize;
                if used == 0 || used > 15 || slot >= slots {
                    return -2;
                }
                bit += used;
                p += (bit >> 3) as usize;
                bit &= 7;
                if p > end || (p == end && bit != 0) {
                    return -2;
                }
                let t = dict + slot;
                let a = self.data[t] as i32;
                let c = self.data[t + 1] as i32;
                if a >= 128 {
                    name[wa] = 0;
                    let mut j = 0usize;
                    while name[j] != 0 && name[j] == word[j] {
                        j += 1;
                    }
                    if name[j] == word[j] {
                        return pa as i32;
                    }
                    if name[j] > word[j] {
                        return -1;
                    }
                    if first || a == 255 {
                        return 0;
                    }
                    if (a - 128) as usize > wa || c as usize > pa {
                        return -2;
                    }
                    wa = (a - 128) as usize;
                    pa = c as usize;
                } else {
                    if a > 3 || c > 3 || wa + a as usize > 33 || pa + c as usize > 48 {
                        return -2;
                    }
                    for i in 0..a as usize {
                        name[wa + i] = self.data[t + 2 + i];
                    }
                    wa += a as usize;
                    for i in 0..c as usize {
                        out[pa + i] = self.data[t + 5 + i] as i8;
                    }
                    pa += c as usize;
                }
            }
            -2
        };
        let mut a = 0usize;
        let mut b = blocks;
        let mut out_tmp = [0i8; 48];
        while a < b {
            let mid = (a + b) >> 1;
            let head = le_u16(&self.data[keys + mid * 2..keys + mid * 2 + 2]) as u32;
            if head != key {
                if head > key {
                    b = mid;
                } else {
                    a = mid + 1;
                }
                continue;
            }
            let k = probe(mid, true, &mut out_tmp);
            if k > 0 {
                out.copy_from_slice(&out_tmp);
                return k;
            }
            if k == -2 {
                return -1;
            }
            if k < 0 {
                b = mid;
            } else {
                a = mid + 1;
            }
        }
        if a == 0 {
            return 0;
        }
        let k = probe(a - 1, false, &mut out_tmp);
        if k == -2 {
            return -1;
        }
        if k > 0 {
            out.copy_from_slice(&out_tmp);
        }
        if k > 0 { k } else { 0 }
    }
}

fn imin_i(a: i32, b: i32) -> i32 {
    if a < b { a } else { b }
}
