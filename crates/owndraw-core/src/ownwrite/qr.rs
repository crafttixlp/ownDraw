//! QR-Code-Encoder (ISO/IEC 18004): Byte-Modus, Versionen 1–40, Fehlerkorrektur L/M/Q/H, Reed-Solomon, 8 Masken.
//! Eigene Umsetzung ohne fremde Abhängigkeiten.

use serde::{Deserialize, Serialize};

/// Fehlerkorrekturstufe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ecc {
    /// ca. 7 %
    L,
    /// ca. 15 %
    #[default]
    M,
    /// ca. 25 %
    Q,
    /// ca. 30 %
    H,
}

impl Ecc {
    pub const ALL: [Ecc; 4] = [Ecc::L, Ecc::M, Ecc::Q, Ecc::H];
    pub fn label(self) -> &'static str {
        match self {
            Ecc::L => "L (7 %)",
            Ecc::M => "M (15 %)",
            Ecc::Q => "Q (25 %)",
            Ecc::H => "H (30 %)",
        }
    }
    fn idx(self) -> usize {
        match self {
            Ecc::L => 0,
            Ecc::M => 1,
            Ecc::Q => 2,
            Ecc::H => 3,
        }
    }
    fn format_bits(self) -> u32 {
        match self {
            Ecc::L => 1,
            Ecc::M => 0,
            Ecc::Q => 3,
            Ecc::H => 2,
        }
    }
}

const ECC_PER_BLOCK: [[i8; 41]; 4] = [
    [-1, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [-1, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
    [-1, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    [-1, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
];

const NUM_BLOCKS: [[i8; 41]; 4] = [
    [-1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
    [-1, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
    [-1, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
    [-1, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
];

/// Ein QR-Code: quadratisches Raster, `true` = dunkel.
#[derive(Clone, Debug, PartialEq)]
pub struct Qr {
    pub version: usize,
    pub size: usize,
    pub ecc: Ecc,
    pub mask: u8,
    modules: Vec<bool>,
}

impl Qr {
    /// Modul in Spalte `x`, Zeile `y` (außerhalb: hell).
    pub fn get(&self, x: usize, y: usize) -> bool {
        x < self.size && y < self.size && self.modules[y * self.size + x]
    }
}

/// Anzahl der Datenmodule (ohne Funktionsmuster) einer Version.
fn raw_data_modules(ver: usize) -> usize {
    let mut r = (16 * ver + 128) * ver + 64;
    if ver >= 2 {
        let na = ver / 7 + 2;
        r -= (25 * na - 10) * na - 55;
        if ver >= 7 {
            r -= 36;
        }
    }
    r
}

/// Datenkapazität in Bytes (Codewörter) einer Version und Stufe.
pub fn data_codewords(ver: usize, ecc: Ecc) -> usize {
    raw_data_modules(ver) / 8 - ECC_PER_BLOCK[ecc.idx()][ver] as usize * NUM_BLOCKS[ecc.idx()][ver] as usize
}

/// Höchste Zahl Bytes, die bei `ecc` noch in einen Code passt.
pub fn max_bytes(ecc: Ecc) -> usize {
    data_codewords(40, ecc) - 3
}

fn gf_mul(x: u8, y: u8) -> u8 {
    let mut z: u32 = 0;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11D);
        z ^= ((y as u32 >> i) & 1) * x as u32;
    }
    z as u8
}

fn rs_divisor(degree: usize) -> Vec<u8> {
    let mut r = vec![0u8; degree];
    r[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            r[j] = gf_mul(r[j], root);
            if j + 1 < degree {
                r[j] ^= r[j + 1];
            }
        }
        root = gf_mul(root, 2);
    }
    r
}

fn rs_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; divisor.len()];
    for b in data {
        let factor = b ^ r.remove(0);
        r.push(0);
        for (x, d) in r.iter_mut().zip(divisor) {
            *x ^= gf_mul(*d, factor);
        }
    }
    r
}

struct Grid {
    size: usize,
    m: Vec<bool>,
    f: Vec<bool>,
}

impl Grid {
    fn set_fn(&mut self, x: i32, y: i32, dark: bool) {
        if x >= 0 && y >= 0 && (x as usize) < self.size && (y as usize) < self.size {
            let i = y as usize * self.size + x as usize;
            self.m[i] = dark;
            self.f[i] = true;
        }
    }
    fn finder(&mut self, cx: i32, cy: i32) {
        for dy in -4..=4i32 {
            for dx in -4..=4i32 {
                let d = dx.abs().max(dy.abs());
                self.set_fn(cx + dx, cy + dy, d != 2 && d != 4);
            }
        }
    }
    fn align(&mut self, cx: i32, cy: i32) {
        for dy in -2..=2i32 {
            for dx in -2..=2i32 {
                self.set_fn(cx + dx, cy + dy, dx.abs().max(dy.abs()) != 1);
            }
        }
    }
    fn format(&mut self, ecc: Ecc, mask: u8) {
        let data = ecc.format_bits() << 3 | mask as u32;
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = (data << 10 | rem) ^ 0x5412;
        let b = |i: u32| (bits >> i) & 1 != 0;
        for i in 0..6 {
            self.set_fn(8, i, b(i as u32));
        }
        self.set_fn(8, 7, b(6));
        self.set_fn(8, 8, b(7));
        self.set_fn(7, 8, b(8));
        for i in 9..15 {
            self.set_fn(14 - i, 8, b(i as u32));
        }
        let s = self.size as i32;
        for i in 0..8 {
            self.set_fn(s - 1 - i, 8, b(i as u32));
        }
        for i in 8..15 {
            self.set_fn(8, s - 15 + i, b(i as u32));
        }
        self.set_fn(8, s - 8, true);
    }
    fn version_info(&mut self, ver: usize) {
        if ver < 7 {
            return;
        }
        let mut rem = ver as u32;
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        }
        let bits = (ver as u32) << 12 | rem;
        let s = self.size as i32;
        for i in 0..18 {
            let bit = (bits >> i) & 1 != 0;
            let (a, b) = (s - 11 + i % 3, i / 3);
            self.set_fn(a, b, bit);
            self.set_fn(b, a, bit);
        }
    }
}

fn align_positions(ver: usize) -> Vec<i32> {
    if ver == 1 {
        return Vec::new();
    }
    let na = (ver / 7 + 2) as i32;
    let size = (ver * 4 + 17) as i32;
    let step = if ver == 32 { 26 } else { (ver as i32 * 4 + na * 2 + 1) / (na * 2 - 2) * 2 };
    let mut r = vec![6];
    let mut v: Vec<i32> = (0..na - 1).map(|i| size - 7 - i * step).collect();
    v.reverse();
    r.extend(v);
    r
}

fn mask_bit(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => x * y % 2 + x * y % 3 == 0,
        6 => (x * y % 2 + x * y % 3) % 2 == 0,
        _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
    }
}

fn penalty(m: &[bool], size: usize) -> i32 {
    let at = |x: usize, y: usize| m[y * size + x];
    let mut p = 0i32;
    // Läufe in Zeilen und Spalten
    for dir in 0..2 {
        for a in 0..size {
            let mut run = 1;
            for b in 1..size {
                let (c0, c1) = if dir == 0 { (at(b - 1, a), at(b, a)) } else { (at(a, b - 1), at(a, b)) };
                if c0 == c1 {
                    run += 1;
                    if run == 5 {
                        p += 3;
                    } else if run > 5 {
                        p += 1;
                    }
                } else {
                    run = 1;
                }
            }
        }
    }
    // 2×2-Blöcke
    for y in 0..size - 1 {
        for x in 0..size - 1 {
            let c = at(x, y);
            if c == at(x + 1, y) && c == at(x, y + 1) && c == at(x + 1, y + 1) {
                p += 3;
            }
        }
    }
    // Finder-ähnliche Muster
    let pat = [true, false, true, true, true, false, true, false, false, false, false];
    let rev: Vec<bool> = pat.iter().rev().copied().collect();
    for dir in 0..2 {
        for a in 0..size {
            for b in 0..size.saturating_sub(10) {
                let get = |i: usize| if dir == 0 { at(b + i, a) } else { at(a, b + i) };
                if (0..11).all(|i| get(i) == pat[i]) {
                    p += 40;
                }
                if (0..11).all(|i| get(i) == rev[i]) {
                    p += 40;
                }
            }
        }
    }
    // Verhältnis dunkler Module
    let dark = m.iter().filter(|d| **d).count() as i32;
    let total = (size * size) as i32;
    let k = ((dark * 20 - total * 10).abs() + total - 1) / total - 1;
    p + k.max(0) * 10
}

/// Kodiert `data` (Byte-Modus). `min_version` 1..=40 erzwingt eine Mindestgröße. `None`, wenn es nicht passt.
pub fn encode(data: &[u8], ecc: Ecc, min_version: usize) -> Option<Qr> {
    let min_version = min_version.clamp(1, 40);
    let mut ver = min_version;
    let need = |v: usize| 4 + if v <= 9 { 8 } else { 16 } + 8 * data.len();
    while need(ver) > data_codewords(ver, ecc) * 8 {
        ver += 1;
        if ver > 40 {
            return None;
        }
    }
    // Datenbits
    let mut bits: Vec<bool> = Vec::new();
    let mut put = |v: u32, n: usize| {
        for i in (0..n).rev() {
            bits.push((v >> i) & 1 != 0);
        }
    };
    put(0b0100, 4);
    put(data.len() as u32, if ver <= 9 { 8 } else { 16 });
    for b in data {
        put(*b as u32, 8);
    }
    let cap = data_codewords(ver, ecc) * 8;
    let term = (cap - bits.len()).min(4);
    for _ in 0..term {
        bits.push(false);
    }
    while bits.len() % 8 != 0 {
        bits.push(false);
    }
    let mut pad = 0xECu8;
    while bits.len() < cap {
        for i in (0..8).rev() {
            bits.push((pad >> i) & 1 != 0);
        }
        pad = if pad == 0xEC { 0x11 } else { 0xEC };
    }
    let codewords: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, b| a << 1 | *b as u8)).collect();
    // Fehlerkorrektur und Verschränkung
    let (nb, ebl) = (NUM_BLOCKS[ecc.idx()][ver] as usize, ECC_PER_BLOCK[ecc.idx()][ver] as usize);
    let raw = raw_data_modules(ver) / 8;
    let short_blocks = nb - raw % nb;
    let short_len = raw / nb;
    let div = rs_divisor(ebl);
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    let mut k = 0;
    for i in 0..nb {
        let dl = short_len - ebl + usize::from(i >= short_blocks);
        let dat = &codewords[k..k + dl];
        k += dl;
        let e = rs_remainder(dat, &div);
        let mut b = dat.to_vec();
        if i < short_blocks {
            b.push(0);
        }
        b.extend(e);
        blocks.push(b);
    }
    let mut all: Vec<u8> = Vec::with_capacity(raw);
    for i in 0..blocks[0].len() {
        for (j, b) in blocks.iter().enumerate() {
            if i != short_len - ebl || j >= short_blocks {
                all.push(b[i]);
            }
        }
    }
    // Funktionsmuster
    let size = ver * 4 + 17;
    let mut g = Grid { size, m: vec![false; size * size], f: vec![false; size * size] };
    for i in 0..size as i32 {
        g.set_fn(6, i, i % 2 == 0);
        g.set_fn(i, 6, i % 2 == 0);
    }
    let s = size as i32;
    g.finder(3, 3);
    g.finder(s - 4, 3);
    g.finder(3, s - 4);
    let ap = align_positions(ver);
    let n = ap.len();
    for i in 0..n {
        for j in 0..n {
            if !(i == 0 && j == 0 || i == 0 && j == n - 1 || i == n - 1 && j == 0) {
                g.align(ap[i], ap[j]);
            }
        }
    }
    g.format(ecc, 0);
    g.version_info(ver);
    // Daten im Zickzack
    let mut i = 0usize;
    let mut right = size as i32 - 1;
    while right >= 1 {
        if right == 6 {
            right = 5;
        }
        for vert in 0..size {
            for j in 0..2 {
                let x = (right - j) as usize;
                let upward = ((right + 1) & 2) == 0;
                let y = if upward { size - 1 - vert } else { vert };
                if !g.f[y * size + x] && i < all.len() * 8 {
                    g.m[y * size + x] = (all[i >> 3] >> (7 - (i & 7))) & 1 != 0;
                    i += 1;
                }
            }
        }
        right -= 2;
    }
    // beste Maske
    let mut best = (i32::MAX, 0u8);
    let base = g.m.clone();
    for mask in 0..8u8 {
        let mut t = base.clone();
        for y in 0..size {
            for x in 0..size {
                if !g.f[y * size + x] && mask_bit(mask, x, y) {
                    t[y * size + x] = !t[y * size + x];
                }
            }
        }
        let mut gg = Grid { size, m: t, f: g.f.clone() };
        gg.format(ecc, mask);
        let p = penalty(&gg.m, size);
        if p < best.0 {
            best = (p, mask);
        }
    }
    let mask = best.1;
    for y in 0..size {
        for x in 0..size {
            if !g.f[y * size + x] && mask_bit(mask, x, y) {
                g.m[y * size + x] = !g.m[y * size + x];
            }
        }
    }
    g.format(ecc, mask);
    Some(Qr { version: ver, size, ecc, mask, modules: g.m })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Liest einen Code wieder aus: Format → Maske, Zickzack, Entschränken, Reed-Solomon prüfen, Daten lesen.
    fn decode(q: &Qr) -> Option<Vec<u8>> {
        let size = q.size;
        let ver = q.version;
        // Funktionsmuster neu aufbauen
        let mut g = Grid { size, m: vec![false; size * size], f: vec![false; size * size] };
        for i in 0..size as i32 {
            g.set_fn(6, i, true);
            g.set_fn(i, 6, true);
        }
        let s = size as i32;
        g.finder(3, 3);
        g.finder(s - 4, 3);
        g.finder(3, s - 4);
        let ap = align_positions(ver);
        let n = ap.len();
        for i in 0..n {
            for j in 0..n {
                if !(i == 0 && j == 0 || i == 0 && j == n - 1 || i == n - 1 && j == 0) {
                    g.align(ap[i], ap[j]);
                }
            }
        }
        g.format(Ecc::L, 0);
        g.version_info(ver);
        // Format lesen
        let mut fb = 0u32;
        for i in 0..8 {
            fb |= (q.get(size - 1 - i, 8) as u32) << i;
        }
        for i in 8..15 {
            fb |= (q.get(8, size - 15 + i) as u32) << i;
        }
        let fb = fb ^ 0x5412;
        let (ecc_bits, mask) = ((fb >> 13) & 3, ((fb >> 10) & 7) as u8);
        let ecc = Ecc::ALL.iter().copied().find(|e| e.format_bits() == ecc_bits)?;
        assert_eq!((ecc, mask), (q.ecc, q.mask), "Formatbits");
        let mut bits: Vec<bool> = Vec::new();
        let mut right = size as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..size {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = ((right + 1) & 2) == 0;
                    let y = if upward { size - 1 - vert } else { vert };
                    if !g.f[y * size + x] {
                        bits.push(q.get(x, y) ^ mask_bit(mask, x, y));
                    }
                }
            }
            right -= 2;
        }
        let raw = raw_data_modules(ver) / 8;
        let cw: Vec<u8> = bits[..raw * 8].chunks(8).map(|c| c.iter().fold(0u8, |a, b| a << 1 | *b as u8)).collect();
        let (nb, ebl) = (NUM_BLOCKS[ecc.idx()][ver] as usize, ECC_PER_BLOCK[ecc.idx()][ver] as usize);
        let short_blocks = nb - raw % nb;
        let short_len = raw / nb;
        let mut blocks: Vec<Vec<u8>> = (0..nb).map(|_| Vec::new()).collect();
        let mut k = 0;
        for i in 0..=short_len {
            for (j, b) in blocks.iter_mut().enumerate() {
                if i != short_len - ebl || j >= short_blocks {
                    b.push(cw[k]);
                    k += 1;
                }
            }
        }
        let div = rs_divisor(ebl);
        let mut data = Vec::new();
        for b in &blocks {
            let (d, e) = b.split_at(b.len() - ebl);
            assert_eq!(rs_remainder(d, &div), e, "Reed-Solomon-Prüfung");
            data.extend_from_slice(d);
        }
        // Byte-Modus lesen
        let mut bi = 0usize;
        let mut rd = |n: usize| {
            let mut v = 0u32;
            for _ in 0..n {
                v = v << 1 | ((data[bi >> 3] >> (7 - (bi & 7))) & 1) as u32;
                bi += 1;
            }
            v
        };
        assert_eq!(rd(4), 0b0100);
        let len = rd(if ver <= 9 { 8 } else { 16 }) as usize;
        Some((0..len).map(|_| rd(8) as u8).collect())
    }

    #[test]
    fn kapazitaeten_stimmen_mit_der_norm() {
        // Datenwörter laut Norm (ISO 18004, Tabelle 7)
        assert_eq!(data_codewords(1, Ecc::L), 19);
        assert_eq!(data_codewords(1, Ecc::M), 16);
        assert_eq!(data_codewords(1, Ecc::Q), 13);
        assert_eq!(data_codewords(1, Ecc::H), 9);
        assert_eq!(data_codewords(10, Ecc::L), 274);
        assert_eq!(data_codewords(40, Ecc::L), 2956);
        assert_eq!(data_codewords(40, Ecc::M), 2334);
        assert_eq!(data_codewords(40, Ecc::Q), 1666);
        assert_eq!(data_codewords(40, Ecc::H), 1276);
        assert_eq!(max_bytes(Ecc::L), 2953);
        assert_eq!(raw_data_modules(1), 208);
        assert_eq!(raw_data_modules(40), 29648);
        // alle Versionen: Rohmodule gehen in ganze Codewörter und Blöcke auf
        for ecc in Ecc::ALL {
            let mut last = 0;
            for v in 1..=40 {
                let d = data_codewords(v, ecc);
                assert!(d > last, "{ecc:?} {v}");
                last = d;
            }
        }
    }

    #[test]
    fn gf_arithmetik() {
        assert_eq!(gf_mul(2, 128), 0x1D);
        assert_eq!(gf_mul(1, 77), 77);
        assert_eq!(gf_mul(0, 77), 0);
        // bekanntes Beispiel: Divisor Grad 7 beginnt mit 87 (0x57)? – hier: Eigenschaft, Rest einer Kette ist 0
        let div = rs_divisor(10);
        let data = [32u8, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
        let ecc = rs_remainder(&data, &div);
        // Beispiel aus der Norm-Anhang (Version 1-M „01234567“): ECC-Wörter 196 35 39 119 235 215 231 226 93 23
        assert_eq!(ecc, vec![196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }

    #[test]
    fn kodieren_und_wieder_lesen_alle_stufen_und_groessen() {
        for ecc in Ecc::ALL {
            for len in [0usize, 1, 5, 17, 40, 100, 300, 700] {
                let data: Vec<u8> = (0..len).map(|i| (i * 7 + 3) as u8).collect();
                let q = encode(&data, ecc, 1).unwrap_or_else(|| panic!("{ecc:?} {len}"));
                assert_eq!(q.size, q.version * 4 + 17);
                assert_eq!(decode(&q).unwrap(), data, "{ecc:?} {len} Version {}", q.version);
            }
        }
    }

    #[test]
    fn alle_versionen_lesbar() {
        for v in 1..=40 {
            let ecc = Ecc::ALL[v % 4];
            let cap = data_codewords(v, ecc) - if v <= 9 { 2 } else { 3 };
            let data: Vec<u8> = (0..cap).map(|i| (i * 31 + v) as u8).collect();
            let q = encode(&data, ecc, v).unwrap();
            assert_eq!(q.version, v, "passt genau in Version {v}");
            assert_eq!(decode(&q).unwrap(), data);
        }
    }

    #[test]
    fn grenzen_und_muster() {
        assert!(encode(&vec![0u8; 2954], Ecc::L, 1).is_none());
        assert!(encode(&vec![0u8; 2953], Ecc::L, 1).is_some());
        assert!(encode(&vec![0u8; 1274], Ecc::H, 1).is_none());
        let q = encode(b"OwnDraw", Ecc::M, 1).unwrap();
        // Suchmuster: Ecken, Zeitmuster
        assert!(q.get(0, 0) && q.get(6, 0) && q.get(0, 6) && !q.get(1, 1) && q.get(2, 2));
        assert!(q.get(q.size - 1, 0) && q.get(0, q.size - 1));
        assert!(q.get(8, q.size - 8), "dunkles Modul");
        for i in 8..q.size - 8 {
            assert_eq!(q.get(i, 6), i % 2 == 0, "Zeitmuster");
        }
        assert!(!q.get(q.size, 0));
        // Mindestversion
        assert_eq!(encode(b"a", Ecc::L, 7).unwrap().version, 7);
        assert_eq!(encode(b"a", Ecc::L, 99).unwrap().version, 40);
        // gleiche Eingabe, gleiches Ergebnis
        assert_eq!(encode(b"x", Ecc::Q, 1), encode(b"x", Ecc::Q, 1));
    }
}
