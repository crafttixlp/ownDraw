//! Kryptografische Grundbausteine für Verschlüsseln, Kennwörter und Signaturen (ohne zusätzliche Abhängigkeiten):
//! SHA-1, MD5, SHA-256/384/512 (über `sha2`), HMAC, PBKDF2, AES-128/192/256 (ECB, CBC), Blowfish (CFB, nur für ältere
//! OpenDocument-Dateien), RC4 (ältere PDF-Verschlüsselung) und Zufallsbytes.
//!
//! Alle Funktionen arbeiten auf Bytes und dürfen bei beliebigen Eingaben nicht abstürzen. Die Konstanten (S-Box, Pi-Ziffern
//! für Blowfish, MD5-Sinustabelle) werden beim ersten Gebrauch berechnet statt abgetippt; die Tests prüfen sie mit den
//! veröffentlichten Testvektoren (FIPS 180, FIPS 197, RFC 1321, RFC 2202, RFC 6070, Schneier).

use sha2::Digest;
use std::sync::OnceLock;

// ---------------------------------------------------------------- Hashfunktionen

/// Hashverfahren für HMAC, PBKDF2 und Signaturen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Md5,
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    /// Länge des Hashwerts in Byte.
    pub fn len(self) -> usize {
        match self {
            Hash::Md5 => 16,
            Hash::Sha1 => 20,
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }
    /// Blocklänge in Byte (für HMAC).
    pub fn block(self) -> usize {
        match self {
            Hash::Sha384 | Hash::Sha512 => 128,
            _ => 64,
        }
    }
    /// Hashwert über mehrere Teile.
    pub fn digest_parts(self, parts: &[&[u8]]) -> Vec<u8> {
        match self {
            Hash::Md5 => {
                let mut h = Md5::new();
                for p in parts {
                    h.update(p);
                }
                h.finish().to_vec()
            }
            Hash::Sha1 => {
                let mut h = Sha1::new();
                for p in parts {
                    h.update(p);
                }
                h.finish().to_vec()
            }
            Hash::Sha256 => {
                let mut h = sha2::Sha256::new();
                for p in parts {
                    h.update(p);
                }
                h.finalize().to_vec()
            }
            Hash::Sha384 => {
                let mut h = sha2::Sha384::new();
                for p in parts {
                    h.update(p);
                }
                h.finalize().to_vec()
            }
            Hash::Sha512 => {
                let mut h = sha2::Sha512::new();
                for p in parts {
                    h.update(p);
                }
                h.finalize().to_vec()
            }
        }
    }
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        self.digest_parts(&[data])
    }
    /// Verfahren aus einem Namen („SHA512“, „sha-256“, „SHA1“ …).
    pub fn from_name(s: &str) -> Option<Hash> {
        let n: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        Some(match n.as_str() {
            "md5" => Hash::Md5,
            "sha1" => Hash::Sha1,
            "sha256" => Hash::Sha256,
            "sha384" => Hash::Sha384,
            "sha512" => Hash::Sha512,
            _ => return None,
        })
    }
}

/// SHA-256 als Feld.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    sha2::Sha256::digest(data).into()
}

/// SHA-1 (FIPS 180-4), schrittweise.
#[derive(Clone)]
pub struct Sha1 {
    h: [u32; 5],
    buf: Vec<u8>,
    len: u64,
}

impl Default for Sha1 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha1 {
    pub fn new() -> Sha1 {
        Sha1 { h: [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0], buf: Vec::with_capacity(64), len: 0 }
    }
    fn block(&mut self, b: &[u8]) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut bb, mut c, mut d, mut e] = self.h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i / 20 {
                0 => ((bb & c) | (!bb & d), 0x5A827999),
                1 => (bb ^ c ^ d, 0x6ED9EBA1),
                2 => ((bb & c) | (bb & d) | (c & d), 0x8F1BBCDC),
                _ => (bb ^ c ^ d, 0xCA62C1D6u32),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = bb.rotate_left(30);
            bb = a;
            a = t;
        }
        for (h, v) in self.h.iter_mut().zip([a, bb, c, d, e]) {
            *h = h.wrapping_add(v);
        }
    }
    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if !self.buf.is_empty() {
            let need = 64 - self.buf.len();
            let take = need.min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() == 64 {
                let b = std::mem::take(&mut self.buf);
                self.block(&b);
                self.buf = b;
                self.buf.clear();
            }
        }
        while data.len() >= 64 {
            self.block(&data[..64]);
            data = &data[64..];
        }
        self.buf.extend_from_slice(data);
    }
    pub fn finish(mut self) -> [u8; 20] {
        let bits = self.len.wrapping_mul(8);
        let mut pad = vec![0x80u8];
        while (self.buf.len() + pad.len()) % 64 != 56 {
            pad.push(0);
        }
        pad.extend_from_slice(&bits.to_be_bytes());
        let len = self.len;
        self.update(&pad);
        self.len = len;
        let mut o = [0u8; 20];
        for (i, h) in self.h.iter().enumerate() {
            o[4 * i..4 * i + 4].copy_from_slice(&h.to_be_bytes());
        }
        o
    }
}

/// SHA-1 eines Puffers.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h = Sha1::new();
    h.update(data);
    h.finish()
}

fn md5_k() -> &'static [u32; 64] {
    static K: OnceLock<[u32; 64]> = OnceLock::new();
    K.get_or_init(|| {
        let mut k = [0u32; 64];
        for (i, v) in k.iter_mut().enumerate() {
            *v = (((i + 1) as f64).sin().abs() * 4294967296.0).floor() as u32;
        }
        k
    })
}

/// MD5 (RFC 1321), schrittweise. Nur für die ältere PDF-Verschlüsselung, nicht für neue Sicherheit.
#[derive(Clone)]
pub struct Md5 {
    h: [u32; 4],
    buf: Vec<u8>,
    len: u64,
}

impl Default for Md5 {
    fn default() -> Self {
        Self::new()
    }
}

impl Md5 {
    pub fn new() -> Md5 {
        Md5 { h: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], buf: Vec::with_capacity(64), len: 0 }
    }
    fn block(&mut self, b: &[u8]) {
        const R: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
        let k = md5_k();
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([b[4 * i], b[4 * i + 1], b[4 * i + 2], b[4 * i + 3]]);
        }
        let [mut a, mut bb, mut c, mut d] = self.h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((bb & c) | (!bb & d), i),
                1 => ((d & bb) | (!d & c), (5 * i + 1) % 16),
                2 => (bb ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (bb | !d), (7 * i) % 16),
            };
            let t = d;
            d = c;
            c = bb;
            bb = bb.wrapping_add(a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]).rotate_left(R[(i / 16) * 4 + i % 4]));
            a = t;
        }
        for (h, v) in self.h.iter_mut().zip([a, bb, c, d]) {
            *h = h.wrapping_add(v);
        }
    }
    pub fn update(&mut self, mut data: &[u8]) {
        self.len = self.len.wrapping_add(data.len() as u64);
        if !self.buf.is_empty() {
            let take = (64 - self.buf.len()).min(data.len());
            self.buf.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.buf.len() == 64 {
                let b = std::mem::take(&mut self.buf);
                self.block(&b);
                self.buf = b;
                self.buf.clear();
            }
        }
        while data.len() >= 64 {
            self.block(&data[..64]);
            data = &data[64..];
        }
        self.buf.extend_from_slice(data);
    }
    pub fn finish(mut self) -> [u8; 16] {
        let bits = self.len.wrapping_mul(8);
        let mut pad = vec![0x80u8];
        while (self.buf.len() + pad.len()) % 64 != 56 {
            pad.push(0);
        }
        pad.extend_from_slice(&bits.to_le_bytes());
        self.update(&pad);
        let mut o = [0u8; 16];
        for (i, h) in self.h.iter().enumerate() {
            o[4 * i..4 * i + 4].copy_from_slice(&h.to_le_bytes());
        }
        o
    }
}

/// MD5 eines Puffers.
pub fn md5(data: &[u8]) -> [u8; 16] {
    let mut h = Md5::new();
    h.update(data);
    h.finish()
}

/// HMAC (RFC 2104).
pub fn hmac(h: Hash, key: &[u8], data: &[u8]) -> Vec<u8> {
    hmac_parts(h, key, &[data])
}

/// HMAC über mehrere Teile.
pub fn hmac_parts(h: Hash, key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    let bl = h.block();
    let mut k = if key.len() > bl { h.digest(key) } else { key.to_vec() };
    k.resize(bl, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mut inner: Vec<&[u8]> = vec![&ipad];
    inner.extend_from_slice(parts);
    let ih = h.digest_parts(&inner);
    h.digest_parts(&[&opad, &ih])
}

/// PBKDF2 (RFC 8018) mit HMAC-`h`; `iter` wird auf mindestens 1 gesetzt.
pub fn pbkdf2(h: Hash, pw: &[u8], salt: &[u8], iter: u32, len: usize) -> Vec<u8> {
    let iter = iter.max(1);
    let hl = h.len();
    let mut out = Vec::with_capacity(len);
    let mut i = 1u32;
    // Schlüssel einmal vorbereiten (spart je Runde das Auffüllen)
    let bl = h.block();
    let mut k = if pw.len() > bl { h.digest(pw) } else { pw.to_vec() };
    k.resize(bl, 0);
    let ipad: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    let opad: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    let mac = |d: &[&[u8]]| {
        let mut inner: Vec<&[u8]> = vec![&ipad];
        inner.extend_from_slice(d);
        let ih = h.digest_parts(&inner);
        h.digest_parts(&[&opad, &ih])
    };
    while out.len() < len {
        let mut u = mac(&[salt, &i.to_be_bytes()]);
        let mut t = u.clone();
        for _ in 1..iter {
            u = mac(&[&u]);
            for (a, b) in t.iter_mut().zip(&u) {
                *a ^= b;
            }
        }
        let take = hl.min(len - out.len());
        out.extend_from_slice(&t[..take]);
        i = i.wrapping_add(1);
    }
    out
}

// ---------------------------------------------------------------- AES

struct AesTables {
    sbox: [u8; 256],
    inv: [u8; 256],
}

fn xtime(b: u8) -> u8 {
    (b << 1) ^ if b & 0x80 != 0 { 0x1b } else { 0 }
}

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    while b != 0 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

fn aes_tables() -> &'static AesTables {
    static T: OnceLock<AesTables> = OnceLock::new();
    T.get_or_init(|| {
        // Inverse in GF(2^8) über Logarithmen zur Basis 3
        let mut exp = [0u8; 256];
        let mut log = [0u8; 256];
        let mut x = 1u8;
        for i in 0..255 {
            exp[i] = x;
            log[x as usize] = i as u8;
            x = gmul(x, 3);
        }
        let mut sbox = [0u8; 256];
        for i in 0..256usize {
            let inv = if i == 0 { 0 } else { exp[(255 - log[i] as usize) % 255] };
            let mut s = inv;
            let mut r = inv;
            for _ in 0..4 {
                r = r.rotate_left(1);
                s ^= r;
            }
            sbox[i] = s ^ 0x63;
        }
        let mut inv = [0u8; 256];
        for (i, &s) in sbox.iter().enumerate() {
            inv[s as usize] = i as u8;
        }
        AesTables { sbox, inv }
    })
}

/// AES-Schlüssel (16, 24 oder 32 Byte) mit Rundenschlüsseln.
#[derive(Clone)]
pub struct Aes {
    rk: Vec<[u8; 16]>,
}

impl Aes {
    /// `None` bei falscher Schlüssellänge.
    pub fn new(key: &[u8]) -> Option<Aes> {
        let nk = match key.len() {
            16 => 4,
            24 => 6,
            32 => 8,
            _ => return None,
        };
        let nr = nk + 6;
        let t = aes_tables();
        let total = 4 * (nr + 1);
        let mut w: Vec<[u8; 4]> = Vec::with_capacity(total);
        for i in 0..nk {
            w.push([key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]]);
        }
        let mut rcon = 1u8;
        for i in nk..total {
            let mut tmp = w[i - 1];
            if i % nk == 0 {
                tmp = [t.sbox[tmp[1] as usize] ^ rcon, t.sbox[tmp[2] as usize], t.sbox[tmp[3] as usize], t.sbox[tmp[0] as usize]];
                rcon = xtime(rcon);
            } else if nk > 6 && i % nk == 4 {
                tmp = [t.sbox[tmp[0] as usize], t.sbox[tmp[1] as usize], t.sbox[tmp[2] as usize], t.sbox[tmp[3] as usize]];
            }
            let p = w[i - nk];
            w.push([p[0] ^ tmp[0], p[1] ^ tmp[1], p[2] ^ tmp[2], p[3] ^ tmp[3]]);
        }
        let rk = w.chunks(4).map(|c| {
            let mut k = [0u8; 16];
            for (j, word) in c.iter().enumerate() {
                k[4 * j..4 * j + 4].copy_from_slice(word);
            }
            k
        });
        Some(Aes { rk: rk.collect() })
    }

    /// Verschlüsselt einen Block von 16 Byte.
    pub fn encrypt_block(&self, b: &mut [u8; 16]) {
        let t = aes_tables();
        let nr = self.rk.len() - 1;
        for (x, k) in b.iter_mut().zip(&self.rk[0]) {
            *x ^= k;
        }
        for r in 1..=nr {
            for x in b.iter_mut() {
                *x = t.sbox[*x as usize];
            }
            // Zeilen verschieben (Spaltenweise Ablage: Index = 4*Spalte + Zeile)
            let s = *b;
            for c in 0..4 {
                for row in 0..4 {
                    b[4 * c + row] = s[4 * ((c + row) % 4) + row];
                }
            }
            if r != nr {
                for c in 0..4 {
                    let a = [b[4 * c], b[4 * c + 1], b[4 * c + 2], b[4 * c + 3]];
                    let all = a[0] ^ a[1] ^ a[2] ^ a[3];
                    for i in 0..4 {
                        b[4 * c + i] = a[i] ^ all ^ xtime(a[i] ^ a[(i + 1) % 4]);
                    }
                }
            }
            for (x, k) in b.iter_mut().zip(&self.rk[r]) {
                *x ^= k;
            }
        }
    }

    /// Entschlüsselt einen Block von 16 Byte.
    pub fn decrypt_block(&self, b: &mut [u8; 16]) {
        let t = aes_tables();
        let nr = self.rk.len() - 1;
        for (x, k) in b.iter_mut().zip(&self.rk[nr]) {
            *x ^= k;
        }
        for r in (0..nr).rev() {
            let s = *b;
            for c in 0..4 {
                for row in 0..4 {
                    b[4 * ((c + row) % 4) + row] = s[4 * c + row];
                }
            }
            for x in b.iter_mut() {
                *x = t.inv[*x as usize];
            }
            for (x, k) in b.iter_mut().zip(&self.rk[r]) {
                *x ^= k;
            }
            if r != 0 {
                for c in 0..4 {
                    let a = [b[4 * c], b[4 * c + 1], b[4 * c + 2], b[4 * c + 3]];
                    for i in 0..4 {
                        b[4 * c + i] = gmul(a[i], 14) ^ gmul(a[(i + 1) % 4], 11) ^ gmul(a[(i + 2) % 4], 13) ^ gmul(a[(i + 3) % 4], 9);
                    }
                }
            }
        }
    }
}

/// Füllt nach PKCS#7 auf ein Vielfaches von `bs` auf (immer mindestens ein Byte).
pub fn pad_pkcs7(data: &[u8], bs: usize) -> Vec<u8> {
    let n = bs - data.len() % bs;
    let mut v = data.to_vec();
    v.extend(std::iter::repeat_n(n as u8, n));
    v
}

/// Entfernt PKCS#7-Auffüllung; ungültige Auffüllung bleibt stehen (`None`).
pub fn unpad_pkcs7(data: &[u8], bs: usize) -> Option<Vec<u8>> {
    let n = *data.last()? as usize;
    if n == 0 || n > bs || n > data.len() || !data[data.len() - n..].iter().all(|&b| b as usize == n) {
        return None;
    }
    Some(data[..data.len() - n].to_vec())
}

/// AES-CBC verschlüsseln; `data` wird mit Nullen auf volle Blöcke ergänzt (Auffüllen ist Sache des Aufrufers).
pub fn aes_cbc_encrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let mut prev = [0u8; 16];
    for (p, v) in prev.iter_mut().zip(iv) {
        *p = *v;
    }
    let mut out = Vec::with_capacity(data.len().div_ceil(16) * 16);
    for chunk in data.chunks(16) {
        let mut b = [0u8; 16];
        b[..chunk.len()].copy_from_slice(chunk);
        for (x, p) in b.iter_mut().zip(&prev) {
            *x ^= p;
        }
        aes.encrypt_block(&mut b);
        out.extend_from_slice(&b);
        prev = b;
    }
    Some(out)
}

/// AES-CBC entschlüsseln (ein unvollständiger letzter Block wird ignoriert).
pub fn aes_cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let mut prev = [0u8; 16];
    for (p, v) in prev.iter_mut().zip(iv) {
        *p = *v;
    }
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut b = [0u8; 16];
        b.copy_from_slice(chunk);
        let c = b;
        aes.decrypt_block(&mut b);
        for (x, p) in b.iter_mut().zip(&prev) {
            *x ^= p;
        }
        out.extend_from_slice(&b);
        prev = c;
    }
    Some(out)
}

/// AES-ECB (nur für ältere Word-Verschlüsselung „Standard“).
pub fn aes_ecb_decrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(16) {
        let mut b = [0u8; 16];
        b.copy_from_slice(chunk);
        aes.decrypt_block(&mut b);
        out.extend_from_slice(&b);
    }
    Some(out)
}

/// AES-ECB verschlüsseln (Nullen auf volle Blöcke).
pub fn aes_ecb_encrypt(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let mut out = Vec::with_capacity(data.len().div_ceil(16) * 16);
    for chunk in data.chunks(16) {
        let mut b = [0u8; 16];
        b[..chunk.len()].copy_from_slice(chunk);
        aes.encrypt_block(&mut b);
        out.extend_from_slice(&b);
    }
    Some(out)
}

// ---------------------------------------------------------------- Blowfish

/// Nachkommastellen von Pi hexadezimal als 32-Bit-Wörter (Anfangswerte von Blowfish), berechnet mit der Machin-Formel
/// π = 16·atan(1/5) − 4·atan(1/239) in Festkomma zur Basis 2³².
fn pi_words() -> &'static [u32] {
    static W: OnceLock<Vec<u32>> = OnceLock::new();
    W.get_or_init(|| {
        const N: usize = 18 + 1024;
        let len = N + 6; // Index 0 = Vorkommastelle, Rest Nachkommastellen, dazu Schutzwörter
        fn div(a: &mut [u32], d: u32) {
            let mut r = 0u64;
            for x in a.iter_mut() {
                let cur = (r << 32) | *x as u64;
                *x = (cur / d as u64) as u32;
                r = cur % d as u64;
            }
        }
        fn add(a: &mut [u32], b: &[u32]) {
            let mut c = 0u64;
            for i in (0..a.len()).rev() {
                let s = a[i] as u64 + b[i] as u64 + c;
                a[i] = s as u32;
                c = s >> 32;
            }
        }
        fn sub(a: &mut [u32], b: &[u32]) {
            let mut br = 0i64;
            for i in (0..a.len()).rev() {
                let mut s = a[i] as i64 - b[i] as i64 - br;
                br = 0;
                if s < 0 {
                    s += 1 << 32;
                    br = 1;
                }
                a[i] = s as u32;
            }
        }
        fn atan_inv(x: u32, len: usize) -> Vec<u32> {
            let mut sum = vec![0u32; len];
            let mut pw = vec![0u32; len];
            pw[0] = 1;
            div(&mut pw, x);
            let mut k = 0u32;
            let x2 = x * x;
            loop {
                if pw.iter().all(|&v| v == 0) {
                    break;
                }
                let mut term = pw.clone();
                div(&mut term, 2 * k + 1);
                if k % 2 == 0 {
                    add(&mut sum, &term);
                } else {
                    sub(&mut sum, &term);
                }
                div(&mut pw, x2);
                k += 1;
            }
            sum
        }
        let a = atan_inv(5, len);
        let b = atan_inv(239, len);
        // 16·a − 4·b
        let mul = |v: &[u32], m: u64| -> Vec<u32> {
            let mut o = vec![0u32; v.len()];
            let mut c = 0u64;
            for i in (0..v.len()).rev() {
                let s = v[i] as u64 * m + c;
                o[i] = s as u32;
                c = s >> 32;
            }
            o
        };
        let mut pi = mul(&a, 16);
        sub(&mut pi, &mul(&b, 4));
        pi[1..=N].to_vec()
    })
}

/// Blowfish-Schlüssel (für das Lesen älterer verschlüsselter OpenDocument-Dateien).
#[derive(Clone)]
pub struct Blowfish {
    p: [u32; 18],
    s: Vec<[u32; 256]>,
}

impl Blowfish {
    pub fn new(key: &[u8]) -> Blowfish {
        let pw = pi_words();
        let mut p = [0u32; 18];
        p.copy_from_slice(&pw[..18]);
        let mut s = vec![[0u32; 256]; 4];
        for (i, box_) in s.iter_mut().enumerate() {
            box_.copy_from_slice(&pw[18 + 256 * i..18 + 256 * (i + 1)]);
        }
        let mut bf = Blowfish { p, s };
        if !key.is_empty() {
            let mut j = 0;
            for i in 0..18 {
                let mut d = 0u32;
                for _ in 0..4 {
                    d = (d << 8) | key[j % key.len()] as u32;
                    j += 1;
                }
                bf.p[i] ^= d;
            }
        }
        let (mut l, mut r) = (0u32, 0u32);
        for i in (0..18).step_by(2) {
            (l, r) = bf.enc(l, r);
            bf.p[i] = l;
            bf.p[i + 1] = r;
        }
        for i in 0..4 {
            for k in (0..256).step_by(2) {
                (l, r) = bf.enc(l, r);
                bf.s[i][k] = l;
                bf.s[i][k + 1] = r;
            }
        }
        bf
    }
    fn f(&self, x: u32) -> u32 {
        let [a, b, c, d] = x.to_be_bytes();
        (self.s[0][a as usize].wrapping_add(self.s[1][b as usize]) ^ self.s[2][c as usize]).wrapping_add(self.s[3][d as usize])
    }
    fn enc(&self, mut l: u32, mut r: u32) -> (u32, u32) {
        for i in 0..16 {
            l ^= self.p[i];
            r ^= self.f(l);
            std::mem::swap(&mut l, &mut r);
        }
        std::mem::swap(&mut l, &mut r);
        r ^= self.p[16];
        l ^= self.p[17];
        (l, r)
    }
    /// Verschlüsselt einen Block von 8 Byte.
    pub fn encrypt_block(&self, b: &mut [u8; 8]) {
        let l = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let r = u32::from_be_bytes([b[4], b[5], b[6], b[7]]);
        let (l, r) = self.enc(l, r);
        b[..4].copy_from_slice(&l.to_be_bytes());
        b[4..].copy_from_slice(&r.to_be_bytes());
    }
}

/// Blowfish im CFB-Modus (64 Bit Rückkopplung) ent- oder verschlüsseln.
pub fn blowfish_cfb(key: &[u8], iv: &[u8], data: &[u8], encrypt: bool) -> Vec<u8> {
    let bf = Blowfish::new(key);
    let mut reg = [0u8; 8];
    for (r, v) in reg.iter_mut().zip(iv) {
        *r = *v;
    }
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks(8) {
        let mut ks = reg;
        bf.encrypt_block(&mut ks);
        let mut next = [0u8; 8];
        for (i, &c) in chunk.iter().enumerate() {
            let o = c ^ ks[i];
            out.push(o);
            next[i] = if encrypt { o } else { c };
        }
        reg = next;
    }
    out
}

// ---------------------------------------------------------------- RC4

/// RC4 (ver- und entschlüsseln sind gleich). Nur für ältere PDF-Dateien.
pub fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut s: Vec<u8> = (0..=255).collect();
    if !key.is_empty() {
        let mut j = 0u8;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, j as usize);
        }
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|&b| {
            i = i.wrapping_add(1);
            j = j.wrapping_add(s[i as usize]);
            s.swap(i as usize, j as usize);
            b ^ s[s[i as usize].wrapping_add(s[j as usize]) as usize]
        })
        .collect()
}

// ---------------------------------------------------------------- Zufall

/// Zufallsbytes: vom Betriebssystem (`/dev/urandom`), sonst aus mehreren zufällig verschlüsselten Hash-Zuständen der
/// Standardbibliothek und der Uhr gemischt (im Browser mit `Math.random`).
pub fn random_bytes(n: usize) -> Vec<u8> {
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    {
        use std::io::Read;
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let mut v = vec![0u8; n];
            if f.read_exact(&mut v).is_ok() {
                return v;
            }
        }
    }
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static CTR: AtomicU64 = AtomicU64::new(0);
    let mut seed = Vec::new();
    for i in 0..8u64 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(i);
        h.write_i64(crate::store::now_ms());
        h.write_u64(CTR.fetch_add(1, Ordering::Relaxed));
        seed.extend_from_slice(&h.finish().to_le_bytes());
    }
    seed.extend_from_slice(crate::store::random_hex(32).as_bytes());
    let mut out = Vec::with_capacity(n + 32);
    let mut k = 0u64;
    while out.len() < n {
        out.extend_from_slice(&sha256(&[&seed[..], &k.to_le_bytes()].concat()));
        k += 1;
    }
    out.truncate(n);
    out
}

/// Bytes als Hex-Text (klein).
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Hex-Text als Bytes (Leerraum wird übersprungen; ungerade Länge: letzte Ziffer zählt als `x0`).
pub fn unhex(s: &str) -> Vec<u8> {
    let d: Vec<u8> = s.bytes().filter_map(|c| (c as char).to_digit(16).map(|v| v as u8)).collect();
    d.chunks(2).map(|c| (c[0] << 4) | c.get(1).copied().unwrap_or(0)).collect()
}

/// Vergleich in konstanter Zeit.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_und_md5_testvektoren() {
        assert_eq!(hex(&sha1(b"abc")), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(hex(&sha1(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")), "84983e441c3bd26ebaae4aa1f95129e5e54670f1");
        let mut h = Sha1::new();
        for _ in 0..1000 {
            h.update(&[b'a'; 1000]);
        }
        assert_eq!(hex(&h.finish()), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
        assert_eq!(hex(&md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(&md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(hex(&md5(b"12345678901234567890123456789012345678901234567890123456789012345678901234567890")), "57edf4a22be3c955ac49da2e2107b67a");
        assert_eq!(hex(&Hash::Sha256.digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn hmac_und_pbkdf2_testvektoren() {
        // RFC 2202
        assert_eq!(hex(&hmac(Hash::Sha1, &[0x0b; 20], b"Hi There")), "b617318655057264e28bc0b6fb378c8ef146be00");
        assert_eq!(hex(&hmac(Hash::Md5, b"Jefe", b"what do ya want for nothing?")), "750c783e6ab0b503eaa86e310a5db738");
        // RFC 4231
        assert_eq!(hex(&hmac(Hash::Sha256, b"Jefe", b"what do ya want for nothing?")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        // RFC 6070
        assert_eq!(hex(&pbkdf2(Hash::Sha1, b"password", b"salt", 1, 20)), "0c60c80f961f0e71f3a9b524af6012062fe037a6");
        assert_eq!(hex(&pbkdf2(Hash::Sha1, b"password", b"salt", 2, 20)), "ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957");
        assert_eq!(hex(&pbkdf2(Hash::Sha1, b"password", b"salt", 4096, 20)), "4b007901b765489abead49d926f721d065a429c1");
        assert_eq!(hex(&pbkdf2(Hash::Sha1, b"passwordPASSWORDpassword", b"saltSALTsaltSALTsaltSALTsaltSALTsalt", 4096, 25)), "3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038");
        assert!(pbkdf2(Hash::Sha1, b"", b"", 0, 0).is_empty());
    }

    #[test]
    fn aes_testvektoren() {
        // FIPS 197, Anhang C
        let pt = unhex("00112233445566778899aabbccddeeff");
        for (key, ct) in [
            ("000102030405060708090a0b0c0d0e0f", "69c4e0d86a7b0430d8cdb78070b4c55a"),
            ("000102030405060708090a0b0c0d0e0f1011121314151617", "dda97ca4864cdfe06eaf70a0ec0d7191"),
            ("000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f", "8ea2b7ca516745bfeafc49904b496089"),
        ] {
            let aes = Aes::new(&unhex(key)).unwrap();
            let mut b = [0u8; 16];
            b.copy_from_slice(&pt);
            aes.encrypt_block(&mut b);
            assert_eq!(hex(&b), ct);
            aes.decrypt_block(&mut b);
            assert_eq!(b.to_vec(), pt);
        }
        assert!(Aes::new(&[0; 5]).is_none());
        // NIST SP 800-38A F.2.1 (CBC-AES128)
        let key = unhex("2b7e151628aed2a6abf7158809cf4f3c");
        let iv = unhex("000102030405060708090a0b0c0d0e0f");
        let p = unhex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51");
        let c = aes_cbc_encrypt(&key, &iv, &p).unwrap();
        assert_eq!(hex(&c), "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2");
        assert_eq!(aes_cbc_decrypt(&key, &iv, &c).unwrap(), p);
        let padded = pad_pkcs7(b"Hallo", 16);
        assert_eq!(padded.len(), 16);
        assert_eq!(unpad_pkcs7(&padded, 16).unwrap(), b"Hallo");
        assert!(unpad_pkcs7(&[1, 2, 3], 16).is_none());
        assert_eq!(aes_ecb_decrypt(&key, &aes_ecb_encrypt(&key, &p).unwrap()).unwrap(), p);
    }

    #[test]
    fn blowfish_und_rc4_testvektoren() {
        let pw = pi_words();
        assert_eq!(pw[0], 0x243F6A88);
        assert_eq!(pw[1], 0x85A308D3);
        assert_eq!(pw[17], 0x8979FB1B);
        assert_eq!(pw[18], 0xD1310BA6);
        assert_eq!(pw[1041], 0x3AC372E6, "letztes Wort der S-Box 4");
        let mut b = [0u8; 8];
        Blowfish::new(&[0; 8]).encrypt_block(&mut b);
        assert_eq!(hex(&b), "4ef997456198dd78");
        let mut b = [0xFFu8; 8];
        Blowfish::new(&[0xFF; 8]).encrypt_block(&mut b);
        assert_eq!(hex(&b), "51866fd5b85ecb8a");
        let c = blowfish_cfb(b"Schl", b"12345678", b"Ein laengerer Klartext ueber Bloecke", true);
        assert_eq!(blowfish_cfb(b"Schl", b"12345678", &c, false), b"Ein laengerer Klartext ueber Bloecke");
        assert_eq!(hex(&rc4(b"Key", b"Plaintext")), "bbf316e8d940af0ad3");
        assert_eq!(hex(&rc4(b"Wiki", b"pedia")), "1021bf0420");
        assert_eq!(rc4(b"", b"ab").len(), 2);
    }

    #[test]
    fn zufall_und_hilfen() {
        let a = random_bytes(32);
        let b = random_bytes(32);
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert!(random_bytes(0).is_empty());
        assert_eq!(unhex("0a ff"), vec![10, 255]);
        assert!(ct_eq(b"ab", b"ab") && !ct_eq(b"ab", b"ac") && !ct_eq(b"a", b"ab"));
        assert_eq!(Hash::from_name("SHA-512"), Some(Hash::Sha512));
        assert_eq!(Hash::from_name("xyz"), None);
    }
}
