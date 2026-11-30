//! Verschlüsselung für den PDF-Export (Kennwortschutz, AES-128 nach PDF 1.7 / Standard-Sicherheit R4):
//! MD5, AES-CBC, RC4 (nur für die /O- und /U-Werte) und Zufallsbytes ohne zusätzliche Abhängigkeiten.
#![allow(dead_code)]

use sha2::Digest;
use std::sync::OnceLock;

// ---------------------------------------------------------------- MD5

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
        out.extend_from_slice(&sha2::Sha256::digest([&seed[..], &k.to_le_bytes()].concat()));
        k += 1;
    }
    out.truncate(n);
    out
}


// ---------------------------------------------------------------- Standard-Sicherheit (PDF 1.7, 7.6.3)

/// Auffüllkette der Standard-Sicherheit (PDF 1.7, 7.6.3.3).
pub const PAD: [u8; 32] = [0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A];

pub fn pad_pw(pw: &[u8]) -> [u8; 32] {
    let mut p = [0u8; 32];
    let n = pw.len().min(32);
    p[..n].copy_from_slice(&pw[..n]);
    p[n..].copy_from_slice(&PAD[..32 - n]);
    p
}

/// Dateischlüssel aus Benutzerkennwort (Algorithmus 2).
pub fn file_key(pw: &[u8], o: &[u8], p: i32, id0: &[u8], r: u32, len: usize, meta: bool) -> Vec<u8> {
    let mut h = Md5::new();
    h.update(&pad_pw(pw));
    h.update(&o[..o.len().min(32)]);
    h.update(&p.to_le_bytes());
    h.update(id0);
    if r >= 4 && !meta {
        h.update(&[0xFF; 4]);
    }
    let mut k = h.finish().to_vec();
    if r >= 3 {
        for _ in 0..50 {
            k = md5(&k[..len]).to_vec();
        }
    }
    k.truncate(len);
    k
}

/// /U-Wert für den Dateischlüssel (Algorithmus 4/5).
pub fn u_value(key: &[u8], id0: &[u8], r: u32) -> Vec<u8> {
    if r == 2 {
        return rc4(key, &PAD);
    }
    let mut h = Md5::new();
    h.update(&PAD);
    h.update(id0);
    let mut x = rc4(key, &h.finish());
    for i in 1..=19u8 {
        let k: Vec<u8> = key.iter().map(|b| b ^ i).collect();
        x = rc4(&k, &x);
    }
    x.resize(32, 0);
    x
}

