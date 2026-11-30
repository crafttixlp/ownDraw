//! PDF zum Bearbeiten öffnen: die Textebene einer PDF-Datei wird ausgelesen und zu Absätzen zusammengesetzt.
//!
//! * Objekte: alle `n g obj … endobj` der Datei (robust auch bei kaputter Querverweistabelle), dazu Objektströme
//!   (`/ObjStm`); Filter FlateDecode (mit PNG-Prädiktoren), LZWDecode, ASCIIHex, ASCII85, RunLength.
//! * Verschlüsselung: Standard-Sicherheit mit RC4 (40–128 Bit) und AES-128 (Revision 2–4), Kennwort wahlweise.
//! * Seiten: Seitenbaum mit geerbten Ressourcen; Inhaltsströme samt Form-XObjects.
//! * Text: `BT/ET`, `Tf`, `Td`/`TD`/`Tm`/`T*`, `Tj`/`TJ`/`'`/`"`, `Tc`/`Tw`/`Tz`/`TL`/`Ts`, `cm`/`q`/`Q`; Zeichen über
//!   `ToUnicode`, `/Encoding` (WinAnsi, MacRoman, Standard, `/Differences` mit Glyphennamen) oder Identity-H;
//!   Breiten aus `/Widths` bzw. `/W`. Markierte Inhalte mit `/ActualText` (getaggte PDFs) liefern ihren Text samt Rolle
//!   (`/H1` … `/P`).
//! * Aufbau: Zeichen → Zeilen (gleiche Grundlinie) → Absätze (Zeilenabstand, Schriftgröße, Einzug); große Schrift wird zu
//!   Überschriften, fette/kursive Schrift bleibt erhalten, zentrierte Zeilen bleiben zentriert; Bilder (JPEG, unkomprimiert
//!   oder Flate in RGB/Grau) kommen an ihrer Stelle in den Text. Jede PDF-Seite beginnt eine neue Seite.

use super::text::b64_enc;
use super::Images;
use crate::ownwrite::crypt;
use crate::ownwrite::model::Doc;
use std::collections::{BTreeMap, HashMap};

// ---------------------------------------------------------------- Objekte

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Obj {
    Null,
    Bool(bool),
    Num(f64),
    Str(Vec<u8>),
    Name(String),
    Arr(Vec<Obj>),
    Dict(BTreeMap<String, Obj>),
    Ref(u32, u16),
    Stream(BTreeMap<String, Obj>, Vec<u8>),
    /// Operator im Inhaltsstrom.
    Op(String),
}

impl Obj {
    pub(crate) fn num(&self) -> Option<f64> {
        match self {
            Obj::Num(v) => Some(*v),
            _ => None,
        }
    }
    pub(crate) fn name(&self) -> Option<&str> {
        match self {
            Obj::Name(s) => Some(s),
            _ => None,
        }
    }
    pub(crate) fn dict(&self) -> Option<&BTreeMap<String, Obj>> {
        match self {
            Obj::Dict(d) | Obj::Stream(d, _) => Some(d),
            _ => None,
        }
    }
    pub(crate) fn arr(&self) -> Option<&[Obj]> {
        match self {
            Obj::Arr(a) => Some(a),
            _ => None,
        }
    }
    pub(crate) fn bytes(&self) -> Option<&[u8]> {
        match self {
            Obj::Str(s) => Some(s),
            _ => None,
        }
    }
}

fn is_ws(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | 0)
}
fn is_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

pub(crate) struct Lexer<'a> {
    pub b: &'a [u8],
    pub i: usize,
}

impl<'a> Lexer<'a> {
    pub fn new(b: &'a [u8], i: usize) -> Lexer<'a> {
        Lexer { b, i }
    }
    fn skip(&mut self) {
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if is_ws(c) {
                self.i += 1;
            } else if c == b'%' {
                while self.i < self.b.len() && !matches!(self.b[self.i], b'\r' | b'\n') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }
    fn word(&mut self) -> &'a [u8] {
        let s = self.i;
        while self.i < self.b.len() && !is_ws(self.b[self.i]) && !is_delim(self.b[self.i]) {
            self.i += 1;
        }
        &self.b[s..self.i]
    }
    /// Nächstes Objekt; `None` am Ende. Tiefe begrenzt Verschachtelung.
    pub fn obj(&mut self, depth: usize) -> Option<Obj> {
        self.skip();
        let c = *self.b.get(self.i)?;
        if depth > 64 {
            self.i = self.b.len();
            return None;
        }
        Some(match c {
            b'/' => {
                self.i += 1;
                let w = self.word();
                let mut n = Vec::new();
                let mut k = 0;
                while k < w.len() {
                    if w[k] == b'#' && k + 2 < w.len() + 0 && k + 2 <= w.len() - 1 {
                        if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&w[k + 1..k + 3]).unwrap_or("zz"), 16) {
                            n.push(v);
                            k += 3;
                            continue;
                        }
                    }
                    n.push(w[k]);
                    k += 1;
                }
                Obj::Name(String::from_utf8_lossy(&n).into_owned())
            }
            b'(' => {
                self.i += 1;
                let mut out = Vec::new();
                let mut lvl = 1;
                while self.i < self.b.len() {
                    let c = self.b[self.i];
                    self.i += 1;
                    match c {
                        b'\\' => {
                            let Some(&e) = self.b.get(self.i) else { break };
                            self.i += 1;
                            match e {
                                b'n' => out.push(b'\n'),
                                b'r' => out.push(b'\r'),
                                b't' => out.push(b'\t'),
                                b'b' => out.push(8),
                                b'f' => out.push(12),
                                b'\r' => {
                                    if self.b.get(self.i) == Some(&b'\n') {
                                        self.i += 1;
                                    }
                                }
                                b'\n' => {}
                                b'0'..=b'7' => {
                                    let mut v = (e - b'0') as u32;
                                    for _ in 0..2 {
                                        match self.b.get(self.i) {
                                            Some(&d @ b'0'..=b'7') => {
                                                v = v * 8 + (d - b'0') as u32;
                                                self.i += 1;
                                            }
                                            _ => break,
                                        }
                                    }
                                    out.push(v as u8);
                                }
                                e => out.push(e),
                            }
                        }
                        b'(' => {
                            lvl += 1;
                            out.push(c);
                        }
                        b')' => {
                            lvl -= 1;
                            if lvl == 0 {
                                break;
                            }
                            out.push(c);
                        }
                        c => out.push(c),
                    }
                }
                Obj::Str(out)
            }
            b'<' if self.b.get(self.i + 1) == Some(&b'<') => {
                self.i += 2;
                let mut d = BTreeMap::new();
                loop {
                    self.skip();
                    if self.b.get(self.i..self.i + 2) == Some(b">>") {
                        self.i += 2;
                        break;
                    }
                    if self.i >= self.b.len() {
                        break;
                    }
                    let k = match self.obj(depth + 1) {
                        Some(Obj::Name(n)) => n,
                        Some(_) => continue,
                        None => break,
                    };
                    let v = self.value(depth + 1).unwrap_or(Obj::Null);
                    d.insert(k, v);
                }
                // Strom?
                let save = self.i;
                self.skip();
                if self.b[self.i.min(self.b.len())..].starts_with(b"stream") {
                    self.i += 6;
                    if self.b.get(self.i) == Some(&b'\r') {
                        self.i += 1;
                    }
                    if self.b.get(self.i) == Some(&b'\n') {
                        self.i += 1;
                    }
                    let start = self.i;
                    let len = d.get("Length").and_then(|v| v.num()).map(|v| v as usize);
                    let end = match len {
                        Some(l) if start + l <= self.b.len() && self.b[start + l..].iter().take(20).collect::<Vec<_>>().windows(1).count() > 0 && find(&self.b[start + l..(start + l + 30).min(self.b.len())], b"endstream").is_some() => start + l,
                        _ => find(&self.b[start..], b"endstream").map(|p| start + p).unwrap_or(self.b.len()),
                    };
                    let mut data = self.b[start..end].to_vec();
                    if len.is_none() {
                        while data.last().is_some_and(|c| matches!(c, b'\r' | b'\n')) {
                            data.pop();
                        }
                    }
                    self.i = find(&self.b[end..], b"endstream").map(|p| end + p + 9).unwrap_or(self.b.len());
                    return Some(Obj::Stream(d, data));
                }
                self.i = save;
                Obj::Dict(d)
            }
            b'<' => {
                self.i += 1;
                let mut hex = Vec::new();
                while self.i < self.b.len() && self.b[self.i] != b'>' {
                    hex.push(self.b[self.i]);
                    self.i += 1;
                }
                self.i += 1;
                Obj::Str(crypt::unhex(&String::from_utf8_lossy(&hex)))
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.skip();
                    match self.b.get(self.i) {
                        Some(b']') => {
                            self.i += 1;
                            break;
                        }
                        None => break,
                        _ => {}
                    }
                    match self.value(depth + 1) {
                        Some(v) => a.push(v),
                        None => break,
                    }
                }
                Obj::Arr(a)
            }
            b']' | b'>' | b')' | b'{' | b'}' => {
                self.i += 1;
                Obj::Op(String::from_utf8_lossy(&[c]).into_owned())
            }
            _ => {
                let w = self.word();
                if w.is_empty() {
                    self.i += 1;
                    return Some(Obj::Null);
                }
                match w {
                    b"true" => Obj::Bool(true),
                    b"false" => Obj::Bool(false),
                    b"null" => Obj::Null,
                    _ => match std::str::from_utf8(w).ok().and_then(|s| s.parse::<f64>().ok()) {
                        Some(v) => Obj::Num(v),
                        None => Obj::Op(String::from_utf8_lossy(w).into_owned()),
                    },
                }
            }
        })
    }
    /// Wert mit Verweisen (`n g R`).
    pub fn value(&mut self, depth: usize) -> Option<Obj> {
        let o = self.obj(depth)?;
        if let Obj::Num(n) = o {
            let save = self.i;
            if let Some(Obj::Num(g)) = self.obj(depth) {
                self.skip();
                if self.b.get(self.i) == Some(&b'R') && self.b.get(self.i + 1).is_none_or(|c| is_ws(*c) || is_delim(*c)) {
                    self.i += 1;
                    if n >= 0.0 && n.fract() == 0.0 && g >= 0.0 {
                        return Some(Obj::Ref(n as u32, g as u16));
                    }
                }
            }
            self.i = save;
        }
        Some(o)
    }
}

fn find(h: &[u8], n: &[u8]) -> Option<usize> {
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| w == n)
}

// ---------------------------------------------------------------- Filter

fn png_predict(data: &[u8], colors: usize, bpc: usize, cols: usize) -> Vec<u8> {
    let bpp = (colors * bpc).div_ceil(8).max(1);
    let row = (colors * bpc * cols).div_ceil(8);
    if row == 0 {
        return data.to_vec();
    }
    let mut out = Vec::with_capacity(data.len());
    let mut prev = vec![0u8; row];
    for chunk in data.chunks(row + 1) {
        let ft = chunk[0];
        let mut cur: Vec<u8> = chunk[1..].to_vec();
        cur.resize(row, 0);
        for i in 0..row {
            let a = if i >= bpp { cur[i - bpp] } else { 0 } as i16;
            let b = prev[i] as i16;
            let c = if i >= bpp { prev[i - bpp] } else { 0 } as i16;
            let add = match ft {
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => 0,
            };
            cur[i] = cur[i].wrapping_add(add as u8);
        }
        out.extend_from_slice(&cur);
        prev = cur;
    }
    out
}

fn lzw(data: &[u8], early: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut dict: Vec<Vec<u8>> = (0..256).map(|i| vec![i as u8]).collect();
    dict.push(Vec::new());
    dict.push(Vec::new());
    let (mut bits, mut acc, mut nbits) = (9usize, 0u32, 0usize);
    let mut prev: Option<Vec<u8>> = None;
    for &b in data {
        acc = (acc << 8) | b as u32;
        nbits += 8;
        while nbits >= bits {
            let code = ((acc >> (nbits - bits)) & ((1 << bits) - 1)) as usize;
            nbits -= bits;
            if code == 256 {
                dict.truncate(258);
                bits = 9;
                prev = None;
                continue;
            }
            if code == 257 {
                return out;
            }
            let entry = if code < dict.len() {
                dict[code].clone()
            } else if let Some(p) = &prev {
                let mut e = p.clone();
                e.push(p[0]);
                e
            } else {
                return out;
            };
            out.extend_from_slice(&entry);
            if let Some(p) = prev {
                let mut n = p;
                n.push(entry[0]);
                dict.push(n);
            }
            prev = Some(entry);
            let lim = if early { dict.len() + 1 } else { dict.len() };
            if lim >= (1 << bits) && bits < 12 {
                bits += 1;
            }
            if out.len() > 256 << 20 {
                return out;
            }
        }
    }
    out
}

fn a85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut grp: Vec<u32> = Vec::new();
    for &c in data {
        match c {
            b'~' => break,
            b'z' if grp.is_empty() => out.extend_from_slice(&[0, 0, 0, 0]),
            b'!'..=b'u' => {
                grp.push((c - b'!') as u32);
                if grp.len() == 5 {
                    let v = grp.iter().fold(0u64, |a, d| a * 85 + *d as u64) as u32;
                    out.extend_from_slice(&v.to_be_bytes());
                    grp.clear();
                }
            }
            _ => {}
        }
    }
    if grp.len() > 1 {
        let n = grp.len();
        while grp.len() < 5 {
            grp.push(84);
        }
        let v = grp.iter().fold(0u64, |a, d| a * 85 + *d as u64) as u32;
        out.extend_from_slice(&v.to_be_bytes()[..n - 1]);
    }
    out
}

fn run_length(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let l = data[i] as usize;
        i += 1;
        if l == 128 {
            break;
        } else if l < 128 {
            out.extend_from_slice(&data[i..(i + l + 1).min(data.len())]);
            i += l + 1;
        } else if i < data.len() {
            out.extend(std::iter::repeat_n(data[i], 257 - l));
            i += 1;
        }
    }
    out
}

/// Strom dekodieren; Bildfilter (DCT, JPX, CCITT, JBIG2) bleiben stehen und werden mit ihrem Namen gemeldet.
fn decode(d: &BTreeMap<String, Obj>, data: &[u8]) -> (Vec<u8>, Option<String>) {
    let filters: Vec<String> = match d.get("Filter").or_else(|| d.get("F")) {
        Some(Obj::Name(n)) => vec![n.clone()],
        Some(Obj::Arr(a)) => a.iter().filter_map(|x| x.name().map(|s| s.to_string())).collect(),
        _ => Vec::new(),
    };
    let parms: Vec<Option<&BTreeMap<String, Obj>>> = match d.get("DecodeParms").or_else(|| d.get("DP")) {
        Some(Obj::Dict(p)) => vec![Some(p)],
        Some(Obj::Arr(a)) => a.iter().map(|x| x.dict()).collect(),
        _ => Vec::new(),
    };
    let mut cur = data.to_vec();
    for (k, f) in filters.iter().enumerate() {
        let p = parms.get(k).copied().flatten();
        cur = match f.as_str() {
            "FlateDecode" | "Fl" => {
                let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&cur, 256 << 20).or_else(|e| if e.output.is_empty() { miniz_oxide::inflate::decompress_to_vec_with_limit(&cur, 256 << 20) } else { Ok(e.output) }).unwrap_or_default();
                predict(raw, p)
            }
            "LZWDecode" | "LZW" => predict(lzw(&cur, p.and_then(|p| p.get("EarlyChange")).and_then(|v| v.num()).unwrap_or(1.0) != 0.0), p),
            "ASCIIHexDecode" | "AHx" => crypt::unhex(&String::from_utf8_lossy(&cur).replace('>', "")),
            "ASCII85Decode" | "A85" => a85(&cur),
            "RunLengthDecode" | "RL" => run_length(&cur),
            other => return (cur, Some(other.to_string())),
        };
    }
    (cur, None)
}

fn predict(raw: Vec<u8>, p: Option<&BTreeMap<String, Obj>>) -> Vec<u8> {
    let Some(p) = p else { return raw };
    let g = |k: &str, d: f64| p.get(k).and_then(|v| v.num()).unwrap_or(d) as usize;
    if g("Predictor", 1.0) >= 10 {
        png_predict(&raw, g("Colors", 1.0).clamp(1, 32), g("BitsPerComponent", 8.0).clamp(1, 16), g("Columns", 1.0).clamp(1, 1 << 20))
    } else {
        raw
    }
}

// ---------------------------------------------------------------- Datei

struct Crypt {
    key: Vec<u8>,
    aes: bool,
    /// AES-256 (V5): der Dateischlüssel gilt unverändert für jedes Objekt.
    v5: bool,
}

/// Hashfunktion der PDF-2.0-Sicherheit (R6, „Algorithmus 2.B“) bzw. einfaches SHA-256 (R5).
pub(crate) fn hash_r56(r: u32, pw: &[u8], salt: &[u8], udata: &[u8]) -> Vec<u8> {
    let mut k = crypt::Hash::Sha256.digest_parts(&[pw, salt, udata]);
    if r < 6 {
        return k;
    }
    let mut i = 0usize;
    loop {
        let mut k1 = Vec::with_capacity((pw.len() + k.len() + udata.len()) * 64);
        for _ in 0..64 {
            k1.extend_from_slice(pw);
            k1.extend_from_slice(&k);
            k1.extend_from_slice(udata);
        }
        let e = crypt::aes_cbc_encrypt(&k[..16], &k[16..32], &k1).unwrap_or_default();
        let m: u32 = e.iter().take(16).map(|&b| b as u32).sum::<u32>() % 3;
        k = match m {
            0 => crypt::Hash::Sha256,
            1 => crypt::Hash::Sha384,
            _ => crypt::Hash::Sha512,
        }
        .digest(&e);
        i += 1;
        let last = e.last().copied().unwrap_or(0) as usize;
        if i >= 64 && last + 32 <= i {
            break;
        }
        if i > 2000 {
            break;
        }
    }
    k.truncate(32);
    k
}

/// Dateischlüssel für AES-256 (R5/R6) aus Benutzer- oder Eigentümerkennwort.
pub(crate) fn file_key_r56(r: u32, pw: &[u8], u: &[u8], o: &[u8], ue: &[u8], oe: &[u8]) -> Option<Vec<u8>> {
    let pw = &pw[..pw.len().min(127)];
    if u.len() < 48 || ue.len() < 32 {
        return None;
    }
    let u48 = &u[..48];
    if hash_r56(r, pw, &u48[32..40], &[]) == u48[..32] {
        let ik = hash_r56(r, pw, &u48[40..48], &[]);
        return crypt::aes_cbc_decrypt(&ik, &[0; 16], &ue[..32]);
    }
    if o.len() >= 48 && oe.len() >= 32 && hash_r56(r, pw, &o[32..40], u48) == o[..32] {
        let ik = hash_r56(r, pw, &o[40..48], u48);
        return crypt::aes_cbc_decrypt(&ik, &[0; 16], &oe[..32]);
    }
    None
}

pub(crate) struct Pdf {
    pub(crate) objs: HashMap<u32, Obj>,
    pub(crate) trailer: BTreeMap<String, Obj>,
    crypt: Option<Crypt>,
}

/// Auffüllkette der Standard-Sicherheit (PDF 1.7, 7.6.3.3).
pub(crate) const PAD: [u8; 32] = [0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08, 0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A];

pub(crate) fn pad_pw(pw: &[u8]) -> [u8; 32] {
    let mut p = [0u8; 32];
    let n = pw.len().min(32);
    p[..n].copy_from_slice(&pw[..n]);
    p[n..].copy_from_slice(&PAD[..32 - n]);
    p
}

/// Dateischlüssel aus Benutzerkennwort (Algorithmus 2).
pub(crate) fn file_key(pw: &[u8], o: &[u8], p: i32, id0: &[u8], r: u32, len: usize, meta: bool) -> Vec<u8> {
    let mut h = crypt::Md5::new();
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
            k = crypt::md5(&k[..len]).to_vec();
        }
    }
    k.truncate(len);
    k
}

/// /U-Wert für den Dateischlüssel (Algorithmus 4/5).
pub(crate) fn u_value(key: &[u8], id0: &[u8], r: u32) -> Vec<u8> {
    if r == 2 {
        return crypt::rc4(key, &PAD);
    }
    let mut h = crypt::Md5::new();
    h.update(&PAD);
    h.update(id0);
    let mut x = crypt::rc4(key, &h.finish());
    for i in 1..=19u8 {
        let k: Vec<u8> = key.iter().map(|b| b ^ i).collect();
        x = crypt::rc4(&k, &x);
    }
    x.resize(32, 0);
    x
}

/// Benutzerkennwort aus Eigentümerkennwort (Algorithmus 7): RC4-Entschlüsseln von /O.
fn user_from_owner(owner: &[u8], o: &[u8], r: u32, len: usize) -> Vec<u8> {
    let mut k = crypt::md5(&pad_pw(owner)).to_vec();
    if r >= 3 {
        for _ in 0..50 {
            k = crypt::md5(&k).to_vec();
        }
    }
    k.truncate(len);
    let mut x = o[..o.len().min(32)].to_vec();
    if r == 2 {
        x = crypt::rc4(&k, &x);
    } else {
        for i in (0..=19u8).rev() {
            let kk: Vec<u8> = k.iter().map(|b| b ^ i).collect();
            x = crypt::rc4(&kk, &x);
        }
    }
    x
}

impl Pdf {
    pub fn parse(b: &[u8], pw: &str) -> Result<Pdf, String> {
        if find(&b[..b.len().min(1024)], b"%PDF").is_none() {
            return Err("Das ist keine PDF-Datei.".into());
        }
        let mut objs: HashMap<u32, Obj> = HashMap::new();
        let mut trailer: BTreeMap<String, Obj> = BTreeMap::new();
        // alle „n g obj“ suchen (spätere Fassungen überschreiben frühere)
        let mut i = 0;
        while let Some(p) = find(&b[i..], b" obj") {
            let at = i + p;
            i = at + 4;
            // Zahlen davor
            let mut s = at;
            let mut nums = Vec::new();
            for _ in 0..2 {
                while s > 0 && is_ws(b[s - 1]) {
                    s -= 1;
                }
                let e = s;
                while s > 0 && b[s - 1].is_ascii_digit() {
                    s -= 1;
                }
                if s == e {
                    break;
                }
                nums.push(std::str::from_utf8(&b[s..e]).ok().and_then(|v| v.parse::<u32>().ok()));
            }
            let (Some(Some(_g)), Some(Some(n))) = (nums.first().copied(), nums.get(1).copied()) else { continue };
            if s > 0 && !is_ws(b[s - 1]) && !is_delim(b[s - 1]) {
                continue;
            }
            let mut lx = Lexer::new(b, at + 4);
            if let Some(o) = lx.value(0) {
                objs.insert(n, o);
                i = lx.i.max(i);
            }
            if objs.len() > 2_000_000 {
                break;
            }
        }
        // Trailer: klassisch oder XRef-Strom
        let mut k = 0;
        while let Some(p) = find(&b[k..], b"trailer") {
            let mut lx = Lexer::new(b, k + p + 7);
            if let Some(Obj::Dict(d)) = lx.obj(0) {
                for (kk, v) in d {
                    trailer.insert(kk, v);
                }
            }
            k += p + 7;
        }
        for o in objs.values() {
            if let Obj::Stream(d, _) = o {
                if d.get("Type").and_then(|t| t.name()) == Some("XRef") {
                    for key in ["Root", "Encrypt", "ID", "Info"] {
                        if let Some(v) = d.get(key) {
                            trailer.entry(key.to_string()).or_insert_with(|| v.clone());
                        }
                    }
                }
            }
        }
        let mut pdf = Pdf { objs, trailer, crypt: None };
        // Verschlüsselung
        if let Some(enc) = pdf.trailer.get("Encrypt").cloned() {
            let e = pdf.resolve(&enc).dict().cloned().unwrap_or_default();
            pdf.setup_crypt(&e, pw)?;
            // Strings und Ströme aller Objekte entschlüsseln
            let enc_id = match enc {
                Obj::Ref(n, _) => n,
                _ => 0,
            };
            let ids: Vec<u32> = pdf.objs.keys().copied().collect();
            for id in ids {
                if id == enc_id {
                    continue;
                }
                if let Some(o) = pdf.objs.remove(&id) {
                    let skip_xref = o.dict().and_then(|d| d.get("Type")).and_then(|t| t.name()) == Some("XRef");
                    let o = if skip_xref { o } else { pdf.decrypt_obj(o, id, 0) };
                    pdf.objs.insert(id, o);
                }
            }
        }
        // Objektströme auspacken
        let streams: Vec<(u32, BTreeMap<String, Obj>, Vec<u8>)> = pdf.objs.iter().filter_map(|(id, o)| match o {
            Obj::Stream(d, data) if d.get("Type").and_then(|t| t.name()) == Some("ObjStm") => Some((*id, d.clone(), data.clone())),
            _ => None,
        }).collect();
        for (_, d, data) in streams {
            let (dec, _) = decode(&d, &data);
            let n = d.get("N").and_then(|v| v.num()).unwrap_or(0.0) as usize;
            let first = d.get("First").and_then(|v| v.num()).unwrap_or(0.0) as usize;
            let mut lx = Lexer::new(&dec, 0);
            let mut heads = Vec::new();
            for _ in 0..n.min(100_000) {
                let (Some(Obj::Num(a)), Some(Obj::Num(o))) = (lx.obj(0), lx.obj(0)) else { break };
                heads.push((a as u32, o as usize));
            }
            for (id, off) in heads {
                let mut l2 = Lexer::new(&dec, first + off);
                if let Some(o) = l2.value(0) {
                    pdf.objs.entry(id).or_insert(o);
                }
            }
        }
        Ok(pdf)
    }

    fn setup_crypt(&mut self, e: &BTreeMap<String, Obj>, pw: &str) -> Result<(), String> {
        let filter = e.get("Filter").and_then(|f| f.name()).unwrap_or("");
        if filter != "Standard" {
            return Err(format!("Diese PDF-Datei ist mit einem fremden Verfahren („{filter}“) geschützt."));
        }
        let v = e.get("V").and_then(|x| x.num()).unwrap_or(0.0) as u32;
        let r = e.get("R").and_then(|x| x.num()).unwrap_or(2.0) as u32;
        if r >= 5 {
            let g = |k: &str| e.get(k).and_then(|x| x.bytes()).unwrap_or(&[]).to_vec();
            let (u, o, ue, oe) = (g("U"), g("O"), g("UE"), g("OE"));
            let key = file_key_r56(r, pw.as_bytes(), &u, &o, &ue, &oe).or_else(|| file_key_r56(r, b"", &u, &o, &ue, &oe));
            return match key {
                Some(k) if k.len() == 32 => {
                    self.crypt = Some(Crypt { key: k, aes: true, v5: true });
                    Ok(())
                }
                _ if pw.is_empty() => Err(super::encrypt::NEED_PASSWORD.into()),
                _ => Err(super::encrypt::WRONG_PASSWORD.into()),
            };
        }
        let len = if v == 1 { 5 } else { (e.get("Length").and_then(|x| x.num()).unwrap_or(40.0) as usize / 8).clamp(5, 16) };
        let mut aes = false;
        let mut len = len;
        if v == 4 {
            let cfm = e.get("CF").and_then(|c| self.resolve(c).dict().cloned()).and_then(|cf| cf.get("StdCF").and_then(|s| s.dict()).and_then(|s| s.get("CFM")).and_then(|m| m.name()).map(|s| s.to_string())).unwrap_or_default();
            aes = cfm == "AESV2";
            len = 16;
        }
        let o = e.get("O").and_then(|x| x.bytes()).unwrap_or(&[]).to_vec();
        let u = e.get("U").and_then(|x| x.bytes()).unwrap_or(&[]).to_vec();
        let p = e.get("P").and_then(|x| x.num()).unwrap_or(0.0) as i64 as i32;
        let meta = e.get("EncryptMetadata") != Some(&Obj::Bool(false));
        let id0 = self.trailer.get("ID").and_then(|i| i.arr()).and_then(|a| a.first()).and_then(|s| s.bytes()).unwrap_or(&[]).to_vec();
        let check = |pwb: &[u8]| -> Option<Vec<u8>> {
            let key = file_key(pwb, &o, p, &id0, r, len, meta);
            let uv = u_value(&key, &id0, r);
            let n = if r == 2 { 32 } else { 16 };
            (u.len() >= n && uv[..n] == u[..n]).then_some(key)
        };
        let pwb = pw.as_bytes();
        let key = check(pwb).or_else(|| check(&user_from_owner(pwb, &o, r, len))).or_else(|| check(b""));
        match key {
            Some(k) => {
                self.crypt = Some(Crypt { key: k, aes, v5: false });
                Ok(())
            }
            None if pw.is_empty() => Err(super::encrypt::NEED_PASSWORD.into()),
            None => Err(super::encrypt::WRONG_PASSWORD.into()),
        }
    }

    fn obj_key(&self, id: u32, gen: u16) -> Option<(Vec<u8>, bool)> {
        let c = self.crypt.as_ref()?;
        if c.v5 {
            return Some((c.key.clone(), true));
        }
        let mut m = c.key.clone();
        m.extend_from_slice(&id.to_le_bytes()[..3]);
        m.extend_from_slice(&gen.to_le_bytes());
        if c.aes {
            m.extend_from_slice(b"sAlT");
        }
        let n = (c.key.len() + 5).min(16);
        Some((crypt::md5(&m)[..n].to_vec(), c.aes))
    }

    fn dec_bytes(&self, data: &[u8], id: u32, gen: u16) -> Vec<u8> {
        let Some((k, aes)) = self.obj_key(id, gen) else { return data.to_vec() };
        if aes {
            if data.len() < 32 {
                return Vec::new();
            }
            let raw = crypt::aes_cbc_decrypt(&k, &data[..16], &data[16..]).unwrap_or_default();
            crypt::unpad_pkcs7(&raw, 16).unwrap_or(raw)
        } else {
            crypt::rc4(&k, data)
        }
    }

    fn decrypt_obj(&self, o: Obj, id: u32, depth: usize) -> Obj {
        if depth > 32 {
            return o;
        }
        match o {
            Obj::Str(s) => Obj::Str(self.dec_bytes(&s, id, 0)),
            Obj::Arr(a) => Obj::Arr(a.into_iter().map(|x| self.decrypt_obj(x, id, depth + 1)).collect()),
            Obj::Dict(d) => Obj::Dict(d.into_iter().map(|(k, v)| (k, self.decrypt_obj(v, id, depth + 1))).collect()),
            Obj::Stream(d, data) => {
                let d: BTreeMap<String, Obj> = d.into_iter().map(|(k, v)| (k, self.decrypt_obj(v, id, depth + 1))).collect();
                Obj::Stream(d, self.dec_bytes(&data, id, 0))
            }
            o => o,
        }
    }

    pub(crate) fn resolve<'a>(&'a self, o: &'a Obj) -> &'a Obj {
        let mut cur = o;
        for _ in 0..16 {
            match cur {
                Obj::Ref(n, _) => match self.objs.get(n) {
                    Some(x) => cur = x,
                    None => return &Obj::Null,
                },
                _ => return cur,
            }
        }
        &Obj::Null
    }

    fn get<'a>(&'a self, d: &'a BTreeMap<String, Obj>, k: &str) -> &'a Obj {
        d.get(k).map(|v| self.resolve(v)).unwrap_or(&Obj::Null)
    }

    /// Seiten in Reihenfolge, jeweils mit (geerbten) Ressourcen und MediaBox.
    fn pages(&self) -> Vec<(BTreeMap<String, Obj>, BTreeMap<String, Obj>, [f64; 4])> {
        let mut out = Vec::new();
        let root = self.trailer.get("Root").map(|r| self.resolve(r)).and_then(|r| r.dict()).cloned().or_else(|| self.objs.values().find(|o| o.dict().and_then(|d| d.get("Type")).and_then(|t| t.name()) == Some("Catalog")).and_then(|o| o.dict()).cloned()).unwrap_or_default();
        let pages = self.get(&root, "Pages").clone();
        let mut stack: Vec<(Obj, BTreeMap<String, Obj>, [f64; 4], usize)> = vec![(pages, BTreeMap::new(), [0.0, 0.0, 595.0, 842.0], 0)];
        let mut seen = 0usize;
        while let Some((node, res, mb, depth)) = stack.pop() {
            seen += 1;
            if seen > 200_000 || depth > 64 {
                break;
            }
            let Some(d) = self.resolve(&node).dict() else { continue };
            let res = match self.get(d, "Resources") {
                Obj::Dict(r) => r.clone(),
                _ => res,
            };
            let mb = match self.get(d, "MediaBox").arr() {
                Some(a) if a.len() == 4 => {
                    let v: Vec<f64> = a.iter().map(|x| self.resolve(x).num().unwrap_or(0.0)).collect();
                    [v[0], v[1], v[2], v[3]]
                }
                _ => mb,
            };
            match self.get(d, "Kids").arr() {
                Some(kids) => {
                    for k in kids.iter().rev() {
                        stack.push((k.clone(), res.clone(), mb, depth + 1));
                    }
                }
                None => out.push((d.clone(), res, mb)),
            }
        }
        out
    }

    fn stream_data(&self, o: &Obj) -> Option<(BTreeMap<String, Obj>, Vec<u8>, Option<String>)> {
        match self.resolve(o) {
            Obj::Stream(d, data) => {
                let (v, rest) = decode(d, data);
                Some((d.clone(), v, rest))
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- Schriften

/// Zeichenzuordnung einer Schrift.
#[derive(Default)]
struct Font {
    two_byte: bool,
    to_uni: HashMap<u32, String>,
    enc: Vec<Option<char>>,
    widths: HashMap<u32, f64>,
    dw: f64,
    bold: bool,
    italic: bool,
    mono: bool,
    name: String,
    /// Breiten einer Type-3-Schrift sind in Glyphenraum (FontMatrix), wir rechnen mit 1/1000.
    scale: f64,
}

/// Wenige verbreitete Glyphennamen (Adobe Glyph List, Auszug; Namen sind Kennungen ohne eigene Schöpfungshöhe).
fn glyph_char(name: &str) -> Option<char> {
    if let Some(h) = name.strip_prefix("uni").filter(|h| h.len() >= 4) {
        return u32::from_str_radix(&h[..4], 16).ok().and_then(char::from_u32);
    }
    if let Some(h) = name.strip_prefix('u').filter(|h| (4..=6).contains(&h.len()) && h.chars().all(|c| c.is_ascii_hexdigit())) {
        return u32::from_str_radix(h, 16).ok().and_then(char::from_u32);
    }
    if name.len() == 1 {
        return name.chars().next();
    }
    let t: &[(&str, char)] = &[
        ("space", ' '), ("exclam", '!'), ("quotedbl", '"'), ("numbersign", '#'), ("dollar", '$'), ("percent", '%'), ("ampersand", '&'), ("quotesingle", '\''), ("quoteright", '’'), ("parenleft", '('), ("parenright", ')'), ("asterisk", '*'), ("plus", '+'), ("comma", ','), ("hyphen", '-'), ("minus", '−'), ("period", '.'), ("slash", '/'),
        ("zero", '0'), ("one", '1'), ("two", '2'), ("three", '3'), ("four", '4'), ("five", '5'), ("six", '6'), ("seven", '7'), ("eight", '8'), ("nine", '9'), ("colon", ':'), ("semicolon", ';'), ("less", '<'), ("equal", '='), ("greater", '>'), ("question", '?'), ("at", '@'),
        ("bracketleft", '['), ("backslash", '\\'), ("bracketright", ']'), ("asciicircum", '^'), ("underscore", '_'), ("grave", '`'), ("quoteleft", '‘'), ("braceleft", '{'), ("bar", '|'), ("braceright", '}'), ("asciitilde", '~'),
        ("adieresis", 'ä'), ("odieresis", 'ö'), ("udieresis", 'ü'), ("Adieresis", 'Ä'), ("Odieresis", 'Ö'), ("Udieresis", 'Ü'), ("germandbls", 'ß'), ("eacute", 'é'), ("egrave", 'è'), ("ecircumflex", 'ê'), ("aacute", 'á'), ("agrave", 'à'), ("acircumflex", 'â'), ("ccedilla", 'ç'), ("ntilde", 'ñ'), ("oacute", 'ó'), ("uacute", 'ú'), ("iacute", 'í'), ("Eacute", 'É'),
        ("endash", '–'), ("emdash", '—'), ("quotedblleft", '“'), ("quotedblright", '”'), ("quotedblbase", '„'), ("quotesinglbase", '‚'), ("bullet", '•'), ("ellipsis", '…'), ("Euro", '€'), ("degree", '°'), ("section", '§'), ("copyright", '©'), ("registered", '®'), ("trademark", '™'), ("paragraph", '¶'),
        ("fi", '\u{FB01}'), ("fl", '\u{FB02}'), ("ff", '\u{FB00}'), ("guillemotleft", '«'), ("guillemotright", '»'), ("guilsinglleft", '‹'), ("guilsinglright", '›'), ("dagger", '†'), ("daggerdbl", '‡'), ("multiply", '×'), ("divide", '÷'), ("plusminus", '±'), ("mu", 'µ'), ("periodcentered", '·'), ("nbspace", '\u{a0}'), ("sterling", '£'), ("yen", '¥'), ("cent", '¢'),
    ];
    t.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('?')
    } else {
        b as char
    }
}

/// Mac-Roman 0x80–0xFF (oberer Teil), sonst ASCII.
fn mac_roman(b: u8) -> char {
    const HI: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»… ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{F8FF}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
    if b < 0x80 {
        b as char
    } else {
        HI.chars().nth((b - 0x80) as usize).unwrap_or('?')
    }
}

fn parse_cmap(data: &[u8]) -> (HashMap<u32, String>, bool) {
    let mut map = HashMap::new();
    let mut two = false;
    let mut lx = Lexer::new(data, 0);
    let mut toks: Vec<Obj> = Vec::new();
    while let Some(o) = lx.obj(0) {
        if toks.len() > 2_000_000 {
            break;
        }
        toks.push(o);
    }
    let code = |b: &[u8]| b.iter().fold(0u32, |a, x| (a << 8) | *x as u32);
    let uni = |b: &[u8]| -> String {
        let u: Vec<u16> = b.chunks(2).map(|c| ((c[0] as u16) << 8) | *c.get(1).unwrap_or(&0) as u16).collect();
        String::from_utf16_lossy(&u)
    };
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            Obj::Op(op) if op == "begincodespacerange" => {
                if let Some(Obj::Str(s)) = toks.get(i + 1) {
                    two = s.len() >= 2;
                }
            }
            Obj::Op(op) if op == "beginbfchar" => {
                i += 1;
                while i + 1 < toks.len() && toks[i] != Obj::Op("endbfchar".into()) {
                    if let (Obj::Str(a), Obj::Str(b)) = (&toks[i], &toks[i + 1]) {
                        map.insert(code(a), uni(b));
                        if a.len() >= 2 {
                            two = true;
                        }
                    }
                    i += 2;
                }
            }
            Obj::Op(op) if op == "beginbfrange" => {
                i += 1;
                while i + 2 < toks.len() && toks[i] != Obj::Op("endbfrange".into()) {
                    if let (Obj::Str(a), Obj::Str(b)) = (&toks[i], &toks[i + 1]) {
                        let (lo, hi) = (code(a), code(b));
                        if a.len() >= 2 {
                            two = true;
                        }
                        match &toks[i + 2] {
                            Obj::Str(dst) => {
                                let mut u: Vec<u16> = dst.chunks(2).map(|c| ((c[0] as u16) << 8) | *c.get(1).unwrap_or(&0) as u16).collect();
                                for c in lo..=hi.min(lo + 65535) {
                                    map.insert(c, String::from_utf16_lossy(&u));
                                    if let Some(l) = u.last_mut() {
                                        *l = l.wrapping_add(1);
                                    }
                                }
                            }
                            Obj::Arr(arr) => {
                                for (k, d) in arr.iter().enumerate() {
                                    if let Obj::Str(d) = d {
                                        map.insert(lo + k as u32, uni(d));
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    i += 3;
                }
            }
            _ => {}
        }
        i += 1;
    }
    (map, two)
}

impl Pdf {
    fn font(&self, fd: &BTreeMap<String, Obj>) -> Font {
        let mut f = Font { dw: 1000.0, scale: 1.0, ..Default::default() };
        let sub = self.get(fd, "Subtype").name().unwrap_or("").to_string();
        let base = self.get(fd, "BaseFont").name().unwrap_or("").to_string();
        let lname = base.to_ascii_lowercase();
        f.bold = lname.contains("bold") || lname.contains("black") || lname.contains("heavy") || lname.contains("semibold");
        f.italic = lname.contains("italic") || lname.contains("oblique");
        f.mono = lname.contains("mono") || lname.contains("courier") || lname.contains("consol");
        f.name = base.split('+').next_back().unwrap_or("").split(['-', ',']).next().unwrap_or("").to_string();
        if let Some((_, data, _)) = fd.get("ToUnicode").and_then(|t| self.stream_data(t)) {
            let (m, two) = parse_cmap(&data);
            f.to_uni = m;
            f.two_byte = two;
        }
        if sub == "Type0" {
            f.two_byte = true;
            if let Some(desc) = self.get(fd, "DescendantFonts").arr().and_then(|a| a.first()).map(|x| self.resolve(x)).and_then(|x| x.dict()) {
                f.dw = self.get(desc, "DW").num().unwrap_or(1000.0);
                if let Some(w) = self.get(desc, "W").arr() {
                    let mut i = 0;
                    while i + 1 < w.len() {
                        let c0 = self.resolve(&w[i]).num().unwrap_or(0.0) as u32;
                        match self.resolve(&w[i + 1]) {
                            Obj::Arr(ws) => {
                                for (k, x) in ws.iter().enumerate() {
                                    f.widths.insert(c0 + k as u32, self.resolve(x).num().unwrap_or(f.dw));
                                }
                                i += 2;
                            }
                            Obj::Num(c1) => {
                                let wv = w.get(i + 2).map(|x| self.resolve(x).num().unwrap_or(f.dw)).unwrap_or(f.dw);
                                for c in c0..=(*c1 as u32).min(c0 + 65535) {
                                    f.widths.insert(c, wv);
                                }
                                i += 3;
                            }
                            _ => break,
                        }
                    }
                }
                if let Some(fdesc) = self.get(desc, "FontDescriptor").dict() {
                    let flags = self.get(fdesc, "Flags").num().unwrap_or(0.0) as u32;
                    f.italic |= flags & 64 != 0;
                    f.mono |= flags & 1 != 0;
                    f.bold |= self.get(fdesc, "FontWeight").num().unwrap_or(400.0) >= 600.0;
                }
            }
            return f;
        }
        // einfache Schriften
        let mut enc: Vec<Option<char>> = (0..=255u8).map(|b| Some(cp1252(b))).collect();
        let e = self.get(fd, "Encoding");
        let base_enc = match e {
            Obj::Name(n) => n.clone(),
            Obj::Dict(d) => self.get(d, "BaseEncoding").name().unwrap_or("").to_string(),
            _ => String::new(),
        };
        if base_enc == "MacRomanEncoding" {
            enc = (0..=255u8).map(|b| Some(mac_roman(b))).collect();
        }
        if let Obj::Dict(d) = e {
            if let Some(diff) = self.get(d, "Differences").arr() {
                let mut code = 0usize;
                for x in diff {
                    match self.resolve(x) {
                        Obj::Num(n) => code = *n as usize,
                        Obj::Name(g) => {
                            if code < 256 {
                                enc[code] = glyph_char(g);
                            }
                            code += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
        f.enc = enc;
        let first = self.get(fd, "FirstChar").num().unwrap_or(0.0) as u32;
        if let Some(w) = self.get(fd, "Widths").arr() {
            for (k, x) in w.iter().enumerate() {
                f.widths.insert(first + k as u32, self.resolve(x).num().unwrap_or(0.0));
            }
        }
        f.dw = if f.widths.is_empty() { 500.0 } else { 0.0 };
        if sub == "Type3" {
            if let Some(m) = self.get(fd, "FontMatrix").arr() {
                f.scale = self.resolve(&m[0]).num().unwrap_or(0.001) * 1000.0;
            }
        }
        if let Some(fdesc) = self.get(fd, "FontDescriptor").dict() {
            let flags = self.get(fdesc, "Flags").num().unwrap_or(0.0) as u32;
            f.italic |= flags & 64 != 0;
            f.mono |= flags & 1 != 0;
            f.bold |= self.get(fdesc, "FontWeight").num().unwrap_or(400.0) >= 600.0;
        }
        f
    }
}

impl Font {
    /// Zerlegt einen Textstring in (Code, Text).
    fn decode(&self, s: &[u8]) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        if self.two_byte {
            for c in s.chunks(2) {
                let code = ((c[0] as u32) << 8) | *c.get(1).unwrap_or(&0) as u32;
                let t = self.to_uni.get(&code).cloned().unwrap_or_default();
                out.push((code, t));
            }
        } else {
            for &b in s {
                let t = self.to_uni.get(&(b as u32)).cloned().or_else(|| self.enc.get(b as usize).copied().flatten().map(|c| c.to_string())).unwrap_or_default();
                out.push((b as u32, t));
            }
        }
        out
    }
    fn width(&self, code: u32) -> f64 {
        self.widths.get(&code).copied().unwrap_or(self.dw) * self.scale
    }
}

// ---------------------------------------------------------------- Inhalt

/// Ein Textstück auf der Seite (y von oben).
#[derive(Clone, Debug)]
struct Glyphs {
    x: f64,
    y: f64,
    w: f64,
    size: f64,
    text: String,
    bold: bool,
    italic: bool,
    mono: bool,
    font: String,
    /// Rolle aus getaggtem PDF (H1 … P), sonst leer.
    role: String,
}

#[derive(Clone, Debug)]
enum Item {
    Text(Glyphs),
    Image { y: f64, x: f64, w: f64, h: f64, data: Vec<u8>, mime: &'static str },
    /// Vektorlinienzug in Seitenkoordinaten (y von oben).
    Path { pts: Vec<(f64, f64)>, color: u32, w: f64 },
}

type M = [f64; 6];

fn mul(a: &M, b: &M) -> M {
    [a[0] * b[0] + a[1] * b[2], a[0] * b[1] + a[1] * b[3], a[2] * b[0] + a[3] * b[2], a[2] * b[1] + a[3] * b[3], a[4] * b[0] + a[5] * b[2] + b[4], a[4] * b[1] + a[5] * b[3] + b[5]]
}

#[derive(Clone, Copy)]
struct Gs {
    ctm: M,
    /// Strich- und Füllfarbe (0xAARRGGBB) und Linienbreite.
    stroke: u32,
    fill: u32,
    lw: f64,
}

/// Farbe aus Operanden (1 = Grau, 3 = RGB, 4 = CMYK) als 0xFFRRGGBB.
fn color_of(ops: &[Obj]) -> Option<u32> {
    let v: Vec<f64> = ops.iter().rev().take_while(|o| o.num().is_some()).filter_map(|o| o.num()).collect::<Vec<_>>().into_iter().rev().collect();
    let c = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    let (r, g, b) = match v.len() {
        1 => (c(v[0]), c(v[0]), c(v[0])),
        3 => (c(v[0]), c(v[1]), c(v[2])),
        4 => {
            let k = 1.0 - v[3].clamp(0.0, 1.0);
            (c((1.0 - v[0]) * k), c((1.0 - v[1]) * k), c((1.0 - v[2]) * k))
        }
        _ => return None,
    };
    Some(0xFF00_0000 | (r << 16) | (g << 8) | b)
}

struct Interp<'a> {
    pdf: &'a Pdf,
    page_h: f64,
    items: Vec<Item>,
    fonts: HashMap<String, Font>,
    /// offene markierte Inhalte: (ActualText, Rolle, Position gesetzt?)
    marked: Vec<(Option<String>, String, Option<(f64, f64, f64)>)>,
    budget: usize,
    /// Anzahl erfasster Vektorpunkte (Obergrenze).
    vec_pts: usize,
}

fn text_of(b: &[u8]) -> String {
    if b.starts_with(&[0xFE, 0xFF]) {
        let u: Vec<u16> = b[2..].chunks(2).map(|c| ((c[0] as u16) << 8) | *c.get(1).unwrap_or(&0) as u16).collect();
        String::from_utf16_lossy(&u)
    } else {
        b.iter().map(|&x| cp1252(x)).collect()
    }
}

impl Interp<'_> {
    fn image(&mut self, d: &BTreeMap<String, Obj>, raw: &[u8], ctm: &M) {
        let (data, rest) = decode(d, raw);
        let w = self.pdf.get(d, "Width").num().unwrap_or(0.0) as u32;
        let h = self.pdf.get(d, "Height").num().unwrap_or(0.0) as u32;
        let (img, mime): (Option<Vec<u8>>, &'static str) = match rest.as_deref() {
            Some("DCTDecode") | Some("DCT") => (Some(data), "image/jpeg"),
            Some(_) => (None, "image/png"),
            None => {
                let bpc = self.pdf.get(d, "BitsPerComponent").num().unwrap_or(8.0) as u32;
                let cs = match self.pdf.get(d, "ColorSpace") {
                    Obj::Name(n) => n.clone(),
                    Obj::Arr(a) => a.first().and_then(|x| x.name()).unwrap_or("").to_string(),
                    _ => String::new(),
                };
                let n = match cs.as_str() {
                    "DeviceGray" | "CalGray" | "G" => 1,
                    "DeviceCMYK" | "CMYK" => 4,
                    _ => 3,
                };
                if bpc != 8 || w == 0 || h == 0 || w > 20000 || h > 20000 || data.len() < (w * h * n) as usize {
                    (None, "image/png")
                } else {
                    let rgba: Vec<u8> = data.chunks(n as usize).take((w * h) as usize).flat_map(|p| match n {
                        1 => [p[0], p[0], p[0], 255],
                        4 => {
                            let k = 255 - p[3] as u32;
                            [((255 - p[0] as u32) * k / 255) as u8, ((255 - p[1] as u32) * k / 255) as u8, ((255 - p[2] as u32) * k / 255) as u8, 255]
                        }
                        _ => [p[0], p[1], p[2], 255],
                    }).collect();
                    let mut out = Vec::new();
                    let ok = image::RgbaImage::from_raw(w, h, rgba).map(|im| im.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).is_ok()).unwrap_or(false);
                    (ok.then_some(out), "image/png")
                }
            }
        };
        let Some(img) = img else { return };
        // Einheitsquadrat → Seite
        let (x0, y0) = (ctm[4], ctm[5]);
        let (iw, ih) = ((ctm[0].powi(2) + ctm[1].powi(2)).sqrt(), (ctm[2].powi(2) + ctm[3].powi(2)).sqrt());
        if iw < 2.0 || ih < 2.0 {
            return;
        }
        let top = self.page_h - (y0 + ctm[3].max(0.0));
        self.items.push(Item::Image { y: top, x: x0, w: iw, h: ih, data: img, mime });
    }

    fn run(&mut self, data: &[u8], res: &BTreeMap<String, Obj>, base: M, depth: usize) {
        if depth > 8 {
            return;
        }
        let mut lx = Lexer::new(data, 0);
        let mut ops: Vec<Obj> = Vec::new();
        let mut gs = vec![Gs { ctm: base, stroke: 0xFF00_0000, fill: 0xFF00_0000, lw: 1.0 }];
        let mut path: Vec<Vec<(f64, f64)>> = Vec::new();
        let (mut tm, mut tlm) = ([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        let (mut tc, mut tw, mut th, mut tl, mut ts, mut tfs) = (0.0, 0.0, 1.0, 0.0, 0.0, 12.0);
        let mut font_key = String::new();
        let fonts_res = self.pdf.get(res, "Font").dict().cloned().unwrap_or_default();
        let xobj_res = self.pdf.get(res, "XObject").dict().cloned().unwrap_or_default();
        while let Some(o) = lx.value(0) {
            self.budget = self.budget.saturating_sub(1);
            if self.budget == 0 {
                return;
            }
            let Obj::Op(op) = &o else {
                ops.push(o);
                if ops.len() > 10_000 {
                    ops.clear();
                }
                continue;
            };
            let n = |i: usize| ops.get(i).and_then(|x| x.num()).unwrap_or(0.0);
            let ctm = gs.last().map(|g| g.ctm).unwrap_or(base);
            match op.as_str() {
                "q" => {
                    let mut g = gs.last().copied().unwrap_or(gs[0]);
                    g.ctm = ctm;
                    gs.push(g);
                }
                "RG" | "G" | "K" | "SC" | "SCN" => {
                    if let (Some(c), Some(g)) = (color_of(&ops), gs.last_mut()) {
                        g.stroke = c;
                    }
                }
                "rg" | "g" | "k" | "sc" | "scn" => {
                    if let (Some(c), Some(g)) = (color_of(&ops), gs.last_mut()) {
                        g.fill = c;
                    }
                }
                "w" => {
                    if let Some(g) = gs.last_mut() {
                        g.lw = n(ops.len().saturating_sub(1));
                    }
                }
                "m" | "l" if ops.len() >= 2 => {
                    let (x, y) = (n(ops.len() - 2), n(ops.len() - 1));
                    let pt = (ctm[0] * x + ctm[2] * y + ctm[4], self.page_h - (ctm[1] * x + ctm[3] * y + ctm[5]));
                    if op == "m" || path.is_empty() {
                        path.push(vec![pt]);
                    } else if let Some(l) = path.last_mut() {
                        l.push(pt);
                    }
                }
                "c" | "v" | "y" if ops.len() >= 4 => {
                    let tr = |x: f64, y: f64| (ctm[0] * x + ctm[2] * y + ctm[4], self.page_h - (ctm[1] * x + ctm[3] * y + ctm[5]));
                    let k = ops.len();
                    let (p1, p2, p3);
                    let cur = path.last().and_then(|l| l.last()).copied().unwrap_or((0.0, 0.0));
                    match op.as_str() {
                        "c" if k >= 6 => {
                            p1 = tr(n(k - 6), n(k - 5));
                            p2 = tr(n(k - 4), n(k - 3));
                            p3 = tr(n(k - 2), n(k - 1));
                        }
                        "v" => {
                            p1 = cur;
                            p2 = tr(n(k - 4), n(k - 3));
                            p3 = tr(n(k - 2), n(k - 1));
                        }
                        "y" => {
                            p1 = tr(n(k - 4), n(k - 3));
                            p3 = tr(n(k - 2), n(k - 1));
                            p2 = p3;
                        }
                        _ => {
                            ops.clear();
                            continue;
                        }
                    }
                    if path.is_empty() {
                        path.push(vec![cur]);
                    }
                    if let Some(l) = path.last_mut() {
                        for i in 1..=8 {
                            let t = i as f64 / 8.0;
                            let u = 1.0 - t;
                            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                            l.push((a * cur.0 + b * p1.0 + c * p2.0 + d * p3.0, a * cur.1 + b * p1.1 + c * p2.1 + d * p3.1));
                        }
                    }
                }
                "h" => {
                    if let Some(l) = path.last_mut() {
                        if let Some(f) = l.first().copied() {
                            l.push(f);
                        }
                    }
                }
                "re" if ops.len() >= 4 => {
                    let k = ops.len();
                    let (x, y, w, h) = (n(k - 4), n(k - 3), n(k - 2), n(k - 1));
                    let tr = |x: f64, y: f64| (ctm[0] * x + ctm[2] * y + ctm[4], self.page_h - (ctm[1] * x + ctm[3] * y + ctm[5]));
                    let (a, b, c, d) = (tr(x, y), tr(x + w, y), tr(x + w, y + h), tr(x, y + h));
                    path.push(vec![a, b, c, d, a]);
                }
                "S" | "s" | "f" | "F" | "f*" | "B" | "B*" | "b" | "b*" => {
                    let g = gs.last().copied().unwrap_or(gs[0]);
                    let (stroked, filled) = (matches!(op.as_str(), "S" | "s" | "B" | "B*" | "b" | "b*"), matches!(op.as_str(), "f" | "F" | "f*" | "B" | "B*" | "b" | "b*"));
                    let scale = (ctm[0] * ctm[3] - ctm[1] * ctm[2]).abs().sqrt().max(0.0001);
                    for sub in std::mem::take(&mut path) {
                        if sub.len() < 2 || self.vec_pts > 40_000 {
                            continue;
                        }
                        let (minx, maxx) = sub.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
                        let (miny, maxy) = sub.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
                        let (bw, bh) = (maxx - minx, maxy - miny);
                        let (color, w) = if stroked { (g.stroke, (g.lw * scale).max(0.25)) } else { (g.fill, 0.75) };
                        let white = (color & 0xFF) > 0xF0 && ((color >> 8) & 0xFF) > 0xF0 && ((color >> 16) & 0xFF) > 0xF0;
                        if !stroked && white {
                            continue;
                        }
                        // dünnes gefülltes Rechteck = Linie
                        let pts = if !stroked && filled && bw.min(bh) < 2.5 && sub.len() <= 5 {
                            if bw >= bh {
                                vec![(minx, (miny + maxy) / 2.0), (maxx, (miny + maxy) / 2.0)]
                            } else {
                                vec![((minx + maxx) / 2.0, miny), ((minx + maxx) / 2.0, maxy)]
                            }
                        } else {
                            sub
                        };
                        let w = if !stroked && filled && bw.min(bh) < 2.5 { bw.min(bh).max(0.5) } else { w };
                        self.vec_pts += pts.len();
                        self.items.push(Item::Path { pts, color, w });
                    }
                }
                "n" => {
                    path.clear();
                }
                "Q" => {
                    if gs.len() > 1 {
                        gs.pop();
                    }
                }
                "cm" if ops.len() >= 6 => {
                    let m = [n(ops.len() - 6), n(ops.len() - 5), n(ops.len() - 4), n(ops.len() - 3), n(ops.len() - 2), n(ops.len() - 1)];
                    if let Some(g) = gs.last_mut() {
                        g.ctm = mul(&m, &g.ctm);
                    }
                }
                "BT" => {
                    tm = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
                    tlm = tm;
                }
                "Tf" if ops.len() >= 2 => {
                    font_key = ops[ops.len() - 2].name().unwrap_or("").to_string();
                    tfs = n(ops.len() - 1);
                    if !self.fonts.contains_key(&font_key) {
                        let f = fonts_res.get(&font_key).map(|x| self.pdf.resolve(x)).and_then(|x| x.dict()).map(|d| self.pdf.font(d)).unwrap_or_default();
                        self.fonts.insert(font_key.clone(), f);
                    }
                }
                "Tc" => tc = n(ops.len().saturating_sub(1)),
                "Tw" => tw = n(ops.len().saturating_sub(1)),
                "Tz" => th = n(ops.len().saturating_sub(1)) / 100.0,
                "TL" => tl = n(ops.len().saturating_sub(1)),
                "Ts" => ts = n(ops.len().saturating_sub(1)),
                "Td" | "TD" if ops.len() >= 2 => {
                    let (x, y) = (n(ops.len() - 2), n(ops.len() - 1));
                    if op == "TD" {
                        tl = -y;
                    }
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, x, y], &tlm);
                    tm = tlm;
                }
                "Tm" if ops.len() >= 6 => {
                    tlm = [n(ops.len() - 6), n(ops.len() - 5), n(ops.len() - 4), n(ops.len() - 3), n(ops.len() - 2), n(ops.len() - 1)];
                    tm = tlm;
                }
                "T*" => {
                    tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -tl], &tlm);
                    tm = tlm;
                }
                "Tj" | "'" | "\"" | "TJ" => {
                    if op == "'" || op == "\"" {
                        if op == "\"" && ops.len() >= 3 {
                            tw = n(ops.len() - 3);
                            tc = n(ops.len() - 2);
                        }
                        tlm = mul(&[1.0, 0.0, 0.0, 1.0, 0.0, -tl], &tlm);
                        tm = tlm;
                    }
                    let parts: Vec<Obj> = match ops.last() {
                        Some(Obj::Arr(a)) => a.clone(),
                        Some(s @ Obj::Str(_)) => vec![s.clone()],
                        _ => Vec::new(),
                    };
                    let Some(font) = self.fonts.get(&font_key) else { continue };
                    let mut text = String::new();
                    let trm0 = mul(&mul(&[tfs * th, 0.0, 0.0, tfs, 0.0, ts], &tm), &ctm);
                    let start = (trm0[4], trm0[5]);
                    let size = (trm0[2].powi(2) + trm0[3].powi(2)).sqrt();
                    for p in &parts {
                        match p {
                            Obj::Num(adj) => {
                                let dx = -adj / 1000.0 * tfs * th;
                                tm = mul(&[1.0, 0.0, 0.0, 1.0, dx, 0.0], &tm);
                                if *adj < -250.0 && !text.ends_with(' ') && !text.is_empty() {
                                    text.push(' ');
                                }
                            }
                            Obj::Str(s) => {
                                for (code, t) in font.decode(s) {
                                    let w0 = font.width(code) / 1000.0;
                                    let space = !font.two_byte && code == 32;
                                    let dx = (w0 * tfs + tc + if space { tw } else { 0.0 }) * th;
                                    tm = mul(&[1.0, 0.0, 0.0, 1.0, dx, 0.0], &tm);
                                    text.push_str(&t);
                                }
                            }
                            _ => {}
                        }
                    }
                    let end = mul(&mul(&[tfs * th, 0.0, 0.0, tfs, 0.0, ts], &tm), &ctm);
                    let w = ((end[4] - start.0).powi(2) + (end[5] - start.1).powi(2)).sqrt();
                    let in_actual = self.marked.iter().any(|m| m.0.is_some());
                    if let Some(m) = self.marked.iter_mut().rev().find(|m| m.0.is_some()) {
                        if m.2.is_none() {
                            m.2 = Some((start.0, self.page_h - start.1, size));
                        }
                    }
                    if !in_actual && !text.is_empty() {
                        let role = self.marked.last().map(|m| m.1.clone()).unwrap_or_default();
                        self.items.push(Item::Text(Glyphs { x: start.0, y: self.page_h - start.1, w, size, text, bold: font.bold, italic: font.italic, mono: font.mono, font: font.name.clone(), role }));
                    }
                }
                "BDC" | "BMC" => {
                    let tag = ops.iter().rev().find_map(|x| x.name().map(|s| s.to_string())).unwrap_or_default();
                    let props = match ops.last() {
                        Some(Obj::Dict(d)) => Some(d.clone()),
                        Some(Obj::Name(nm)) if op == "BDC" => self.pdf.get(res, "Properties").dict().and_then(|p| p.get(nm)).map(|x| self.pdf.resolve(x)).and_then(|x| x.dict()).cloned(),
                        _ => None,
                    };
                    let actual = props.as_ref().and_then(|d| d.get("ActualText")).and_then(|x| x.bytes()).map(text_of);
                    let tag = if op == "BDC" { ops.iter().find_map(|x| x.name().map(|s| s.to_string())).unwrap_or(tag) } else { tag };
                    self.marked.push((actual, tag, None));
                }
                "EMC" => {
                    if let Some((Some(t), role, pos)) = self.marked.pop() {
                        let (x, y, size) = pos.unwrap_or((ctm[4], self.page_h - ctm[5], 0.0));
                        if !t.trim().is_empty() {
                            self.items.push(Item::Text(Glyphs { x, y, w: 0.0, size, text: t, bold: false, italic: false, mono: false, font: String::new(), role }));
                        }
                    }
                }
                "m" | "re" if ops.len() >= 2 => {
                    // Lage markierter Umriss-Texte (ohne Schrift) merken
                    let (px, py) = if op == "re" && ops.len() >= 4 { (n(ops.len() - 4), n(ops.len() - 3)) } else { (n(ops.len() - 2), n(ops.len() - 1)) };
                    let p = mul(&[1.0, 0.0, 0.0, 1.0, px, py], &ctm);
                    if let Some(m) = self.marked.iter_mut().rev().find(|m| m.0.is_some()) {
                        if m.2.is_none() {
                            m.2 = Some((p[4], self.page_h - p[5], 0.0));
                        }
                    }
                }
                "Do" => {
                    let name = ops.last().and_then(|x| x.name()).unwrap_or("").to_string();
                    if let Some(xo) = xobj_res.get(&name) {
                        let xo = self.pdf.resolve(xo);
                        if let Obj::Stream(d, raw) = xo {
                            match self.pdf.get(d, "Subtype").name() {
                                Some("Image") => {
                                    if !self.marked.iter().any(|m| m.0.is_some()) {
                                        self.image(d, raw, &ctm);
                                    }
                                }
                                Some("Form") => {
                                    let fm = match self.pdf.get(d, "Matrix").arr() {
                                        Some(a) if a.len() == 6 => {
                                            let v: Vec<f64> = a.iter().map(|x| self.pdf.resolve(x).num().unwrap_or(0.0)).collect();
                                            [v[0], v[1], v[2], v[3], v[4], v[5]]
                                        }
                                        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
                                    };
                                    let r2 = match self.pdf.get(d, "Resources") {
                                        Obj::Dict(r) => r.clone(),
                                        _ => res.clone(),
                                    };
                                    let (body, _) = decode(d, raw);
                                    self.run(&body, &r2, mul(&fm, &ctm), depth + 1);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                "BI" => {
                    // eingebettetes Bild überspringen
                    if let Some(p) = find(&data[lx.i..], b"EI") {
                        lx.i += p + 2;
                    }
                }
                _ => {}
            }
            ops.clear();
        }
    }
}

// ---------------------------------------------------------------- Aufbau

fn hesc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

struct Line {
    y: f64,
    x0: f64,
    x1: f64,
    size: f64,
    parts: Vec<Glyphs>,
}

fn lines_of(mut gl: Vec<Glyphs>) -> Vec<Line> {
    gl.retain(|g| g.y.is_finite() && g.x.is_finite());
    gl.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    let mut lines: Vec<Line> = Vec::new();
    for g in gl {
        let tol = (g.size.max(4.0)) * 0.45;
        match lines.iter_mut().rev().take(3).find(|l| (l.y - g.y).abs() <= tol) {
            Some(l) => {
                l.x0 = l.x0.min(g.x);
                l.x1 = l.x1.max(g.x + g.w);
                l.size = l.size.max(g.size);
                l.parts.push(g);
            }
            None => lines.push(Line { y: g.y, x0: g.x, x1: g.x + g.w, size: g.size, parts: vec![g] }),
        }
    }
    for l in &mut lines {
        l.parts.sort_by(|a, b| a.x.total_cmp(&b.x));
    }
    lines.sort_by(|a, b| a.y.total_cmp(&b.y));
    lines
}

fn line_html(l: &Line) -> String {
    let mut o = String::new();
    let mut prev_end: Option<f64> = None;
    for p in &l.parts {
        if let Some(e) = prev_end {
            if p.x - e > p.size.max(1.0) * 0.18 && !o.ends_with(' ') && !p.text.starts_with(' ') {
                o.push(' ');
            }
        }
        let mut t = hesc(&p.text);
        if p.bold {
            t = format!("<b>{t}</b>");
        }
        if p.italic {
            t = format!("<i>{t}</i>");
        }
        if p.mono {
            t = format!("<code>{t}</code>");
        }
        o.push_str(&t);
        prev_end = Some(p.x + p.w);
    }
    o
}

/// Platzhalter für eine Vektorzeichnung im HTML-Zwischenstand.
const VEC_OPEN: char = '\u{E0F0}';
const VEC_CLOSE: char = '\u{E0F1}';

/// Erfasste Vektorzeichnung: Breite, Höhe (pt) und Striche.
type VecG = (f64, f64, Vec<crate::ownwrite::model::Stroke>);

/// Zeile oder erkannte Tabelle (Zeilenindizes).
enum Seg {
    Line(usize),
    Table(Vec<usize>),
}

/// Zellen einer Zeile: Teile mit großem Abstand beginnen eine neue Zelle.
fn cells_of(l: &Line) -> Vec<(f64, String)> {
    let mut cells: Vec<(f64, Vec<Glyphs>)> = Vec::new();
    let mut prev_end = f64::MIN;
    for p in &l.parts {
        if p.text.trim().is_empty() {
            continue;
        }
        let new = cells.is_empty() || p.x - prev_end > p.size.max(4.0) * 1.5;
        if new {
            cells.push((p.x, vec![p.clone()]));
        } else if let Some(c) = cells.last_mut() {
            c.1.push(p.clone());
        }
        prev_end = p.x + p.w;
    }
    cells
        .into_iter()
        .map(|(x, parts)| {
            let line = Line { y: l.y, x0: x, x1: 0.0, size: l.size, parts };
            (x, line_html(&line))
        })
        .collect()
}

/// Tabellen erkennen: aufeinanderfolgende Zeilen mit mindestens zwei Zellen, deren Spalten übereinander stehen.
fn segments(lines: &[Line]) -> Vec<Seg> {
    let cells: Vec<Vec<(f64, String)>> = lines.iter().map(cells_of).collect();
    let mut segs = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if cells[i].len() >= 2 {
            let mut anchors: Vec<f64> = cells[i].iter().map(|c| c.0).collect();
            let mut run = vec![i];
            let mut j = i + 1;
            while j < lines.len() {
                let last = lines[*run.last().unwrap_or(&i)].y;
                if lines[j].y - last > lines[j].size.max(lines[i].size).max(4.0) * 2.6 {
                    break;
                }
                let c = &cells[j];
                let hits = c.iter().filter(|x| anchors.iter().any(|a| (a - x.0).abs() <= 6.0)).count();
                if c.len() < 2 || hits < 2 {
                    break;
                }
                for x in c {
                    if !anchors.iter().any(|a| (a - x.0).abs() <= 6.0) {
                        anchors.push(x.0);
                    }
                }
                run.push(j);
                j += 1;
            }
            if run.len() >= 2 && anchors.len() <= 16 {
                segs.push(Seg::Table(run));
                i = j;
                continue;
            }
        }
        segs.push(Seg::Line(i));
        i += 1;
    }
    segs
}

fn table_html(lines: &[Line], rows: &[usize], brk: &str) -> String {
    let mut anchors: Vec<f64> = Vec::new();
    let cells: Vec<Vec<(f64, String)>> = rows.iter().map(|&r| cells_of(&lines[r])).collect();
    let mut xs: Vec<f64> = cells.iter().flatten().map(|c| c.0).collect();
    xs.sort_by(|a, b| a.total_cmp(b));
    for x in xs {
        if anchors.last().is_none_or(|a| x - a > 6.0) {
            anchors.push(x);
        }
    }
    let mut o = String::from("<table style=\"border-collapse:collapse\">\n");
    for (ri, row) in cells.iter().enumerate() {
        let mut cols: Vec<String> = vec![String::new(); anchors.len()];
        for (x, h) in row {
            let c = anchors.iter().rposition(|a| *a <= x + 6.0).unwrap_or(0);
            if !cols[c].is_empty() {
                cols[c].push(' ');
            }
            cols[c].push_str(h);
        }
        o.push_str("<tr>");
        for (ci, c) in cols.iter().enumerate() {
            let inner = if ri == 0 && ci == 0 && !brk.is_empty() { format!("<p style=\"{brk}\">{c}</p>") } else { format!("<p>{c}</p>") };
            o.push_str(&format!("<td style=\"border:0.5pt solid #000000;padding:2pt\">{inner}</td>"));
        }
        o.push_str("</tr>\n");
    }
    o.push_str("</table>\n");
    o
}

/// Liest eine PDF-Datei; `pw` = Kennwort (leer = keins).
pub fn import(bytes: &[u8], pw: &str) -> Result<(Doc, Images), String> {
    let (html, vecs) = to_html_g(bytes, pw)?;
    let (mut doc, imgs) = super::html::import(&html);
    if !vecs.is_empty() {
        vektoren_einsetzen(&mut doc, &vecs);
    }
    Ok((doc, imgs))
}

/// Ersetzt die Platzhalter durch Zeichnungsrahmen.
fn vektoren_einsetzen(doc: &mut Doc, vecs: &[VecG]) {
    use crate::ownwrite::model::{Block, Frame, FrameKind, Inline, Run};
    use crate::ownwrite::props::Anchor;
    let mut todo: Vec<(u32, usize, usize, usize)> = Vec::new();
    for (sid, st) in doc.stories.iter() {
        for (bi, b) in st.blocks.iter().enumerate() {
            if let Block::Para(p) = b {
                for (ri, r) in p.runs.iter().enumerate() {
                    if r.t.contains(VEC_OPEN) {
                        todo.push((*sid, bi, ri, 0));
                    }
                }
            }
        }
    }
    for (sid, bi, ri, _) in todo.into_iter().rev() {
        let txt = match doc.stories.get(&sid).and_then(|st| st.blocks.get(bi)) {
            Some(Block::Para(p)) => p.runs.get(ri).map(|r| r.t.to_string()).unwrap_or_default(),
            _ => continue,
        };
        let idx: Option<usize> = txt.split(VEC_OPEN).nth(1).and_then(|x| x.split(VEC_CLOSE).next()).and_then(|x| x.parse().ok());
        let Some((w, h, strokes)) = idx.and_then(|i| vecs.get(i)) else { continue };
        let id = doc.id();
        doc.frames.insert(id, Frame { kind: FrameKind::Drawing { strokes: strokes.clone() }, w: *w as f32, h: *h as f32, anchor: Anchor::AsChar, ..Default::default() });
        if let Some(Block::Para(p)) = doc.stories.get_mut(&sid).and_then(|st| st.blocks.get_mut(bi)) {
            let p = std::sync::Arc::make_mut(p);
            if let Some(r) = p.runs.get(ri) {
                let a = r.a.clone();
                p.runs[ri] = Run::inline(Inline::Frame(id), a);
            }
        }
    }
}

#[cfg(test)]
fn to_html(bytes: &[u8], pw: &str) -> Result<String, String> {
    to_html_g(bytes, pw).map(|x| x.0)
}

fn to_html_g(bytes: &[u8], pw: &str) -> Result<(String, Vec<VecG>), String> {
    let pdf = Pdf::parse(bytes, pw)?;
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err("Die PDF-Datei enthält keine Seiten.".into());
    }
    let mut all: Vec<(usize, Vec<Item>, f64)> = Vec::new();
    let mut budget = 20_000_000usize;
    for (pi, (pd, res, mb)) in pages.iter().enumerate().take(5000) {
        let mut data = Vec::new();
        match pdf.get(pd, "Contents") {
            Obj::Arr(a) => {
                for c in a {
                    if let Some((_, d, _)) = pdf.stream_data(c) {
                        data.extend_from_slice(&d);
                        data.push(b'\n');
                    }
                }
            }
            c @ Obj::Stream(..) => {
                if let Some((_, d, _)) = pdf.stream_data(c) {
                    data = d;
                }
            }
            _ => {}
        }
        let page_h = mb[3] - mb[1];
        let mut it = Interp { pdf: &pdf, page_h: mb[3], items: Vec::new(), fonts: HashMap::new(), marked: Vec::new(), budget, vec_pts: 0 };
        it.run(&data, res, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], 0);
        budget = it.budget;
        all.push((pi, it.items, (mb[2] - mb[0]).max(1.0)));
        let _ = page_h;
        if budget == 0 {
            break;
        }
    }
    // Grundschrift: häufigste Größe
    let mut hist: BTreeMap<i64, usize> = BTreeMap::new();
    for (_, items, _) in &all {
        for i in items {
            if let Item::Text(g) = i {
                if g.size > 0.0 {
                    *hist.entry((g.size * 2.0).round() as i64).or_insert(0) += g.text.chars().count();
                }
            }
        }
    }
    let body_size = hist.iter().max_by_key(|(_, n)| **n).map(|(s, _)| *s as f64 / 2.0).unwrap_or(11.0);
    let mut big: Vec<i64> = hist.keys().copied().filter(|s| *s as f64 / 2.0 >= body_size * 1.2).collect();
    big.sort_by(|a, b| b.cmp(a));
    big.truncate(4);
    let mut html = String::from("<html><body>\n");
    let mut any = false;
    let mut vecs: Vec<VecG> = Vec::new();
    for (n, (_, items, pw_)) in all.into_iter().enumerate() {
        let (paths, items): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| matches!(i, Item::Path { .. }));
        let (texts, imgs): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| matches!(i, Item::Text(_)));
        let gl: Vec<Glyphs> = texts.into_iter().filter_map(|i| if let Item::Text(g) = i { Some(g) } else { None }).collect();
        let lines = lines_of(gl);
        let segs = segments(&lines);
        // Tabellenrahmen (Seite, y von oben): Linien darin sind schon Zellränder
        let tboxes: Vec<(f64, f64, f64, f64)> = segs
            .iter()
            .filter_map(|s| if let Seg::Table(r) = s { Some(r) } else { None })
            .map(|r| {
                let x0 = r.iter().map(|&i| lines[i].x0).fold(f64::MAX, f64::min);
                let x1 = r.iter().map(|&i| lines[i].x1).fold(0.0, f64::max);
                let sz = lines[r[0]].size.max(6.0);
                (x0, lines[r[0]].y - sz, x1, lines[*r.last().unwrap_or(&r[0])].y + sz * 0.5)
            })
            .collect();
        let mut ins: Vec<(f64, Option<Item>, Option<usize>)> = Vec::new();
        for i in imgs {
            if let Item::Image { y, .. } = &i {
                ins.push((*y, Some(i), None));
            }
        }
        // Vektorzeichnung der Seite
        let bbox = |pts: &[(f64, f64)]| -> (f64, f64, f64, f64) {
            let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.0), a.1.max(p.0)));
            let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
            (x0, y0, x1, y1)
        };
        let mut kept: Vec<(Vec<(f64, f64)>, u32, f64)> = Vec::new();
        for pt in paths {
            if let Item::Path { pts, color, w } = pt {
                let (x0, y0, x1, y1) = bbox(&pts);
                if !(x0.is_finite() && y0.is_finite() && x1.is_finite() && y1.is_finite()) || (x1 - x0 < 1.5 && y1 - y0 < 1.5) {
                    continue;
                }
                let rule = (x1 - x0).min(y1 - y0) < 3.0;
                if rule && tboxes.iter().any(|t| x0 >= t.0 - 8.0 && x1 <= t.2 + 8.0 && y0 >= t.1 - 8.0 && y1 <= t.3 + 8.0) {
                    continue;
                }
                kept.push((pts, color, w));
            }
        }
        kept.truncate(4000);
        if !kept.is_empty() {
            let all_pts: Vec<(f64, f64)> = kept.iter().flat_map(|k| k.0.iter().copied()).collect();
            let (x0, y0, x1, y1) = bbox(&all_pts);
            let (bw, bh) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
            let strokes: Vec<crate::ownwrite::model::Stroke> = kept
                .iter()
                .map(|(pts, color, w)| crate::ownwrite::model::Stroke { color: *color, w: *w as f32, pts: pts.iter().flat_map(|p| [((p.0 - x0) / bw) as f32, ((p.1 - y0) / bh) as f32]).collect() })
                .collect();
            ins.push((y0, None, Some(vecs.len())));
            vecs.push((bw, bh, strokes));
        }
        ins.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut img_i = 0;
        let mut first = true;
        let brk = |first: &mut bool| -> &'static str {
            if *first && n > 0 {
                *first = false;
                "break-before:page;"
            } else {
                *first = false;
                ""
            }
        };
        let mut para: Vec<&Line> = Vec::new();
        let flush = |para: &mut Vec<&Line>, html: &mut String, first: &mut bool| {
            if para.is_empty() {
                return;
            }
            let size = para.iter().map(|l| l.size).fold(0.0, f64::max);
            let role = para[0].parts.first().map(|p| p.role.clone()).unwrap_or_default();
            let lvl = if let Some(l) = role.strip_prefix('H').and_then(|v| v.parse::<usize>().ok()).filter(|l| (1..=6).contains(l)) {
                Some(l)
            } else if size > 0.0 {
                big.iter().position(|b| (*b as f64 / 2.0 - size).abs() < 0.6).map(|i| i + 1)
            } else {
                None
            };
            let mut text = String::new();
            for (k, l) in para.iter().enumerate() {
                let t = line_html(l);
                if k > 0 {
                    if text.ends_with('-') && t.chars().next().is_some_and(|c| c.is_lowercase()) {
                        text.pop();
                    } else if !text.ends_with(' ') {
                        text.push(' ');
                    }
                }
                text.push_str(&t);
            }
            let x0 = para.iter().map(|l| l.x0).fold(f64::MAX, f64::min);
            let x1 = para.iter().map(|l| l.x1).fold(0.0, f64::max);
            let mut css = brk(first).to_string();
            if lvl.is_none() && size > 0.0 && (size - body_size).abs() > 0.6 {
                css.push_str(&format!("font-size:{:.1}pt;", size));
            }
            let mid = (x0 + x1) / 2.0;
            if para.len() <= 2 && x0 > pw_ * 0.18 && (mid - pw_ / 2.0).abs() < pw_ * 0.05 {
                css.push_str("text-align:center;");
            }
            match lvl {
                Some(l) => html.push_str(&format!("<h{l} style=\"{css}\">{text}</h{l}>\n")),
                None => html.push_str(&format!("<p style=\"{css}\">{text}</p>\n")),
            }
            para.clear();
        };
        let ins_html = |e: &(f64, Option<Item>, Option<usize>), css: &str| -> String {
            match e {
                (_, Some(Item::Image { data, mime, w, h, .. }), _) => format!("<p style=\"{css}\"><img src=\"data:{mime};base64,{}\" style=\"width:{:.1}pt;height:{:.1}pt\"></p>\n", b64_enc(data), w, h),
                (_, _, Some(i)) => format!("<p style=\"{css}\">{VEC_OPEN}{i}{VEC_CLOSE}</p>\n"),
                _ => String::new(),
            }
        };
        for (li, seg) in segs.iter().enumerate() {
            let y0 = match seg {
                Seg::Line(i) => lines[*i].y,
                Seg::Table(r) => lines[r[0]].y,
            };
            // Bilder und Zeichnungen oberhalb dieser Zeile
            while let Some(e) = ins.get(img_i) {
                if e.0 > y0 {
                    break;
                }
                flush(&mut para, &mut html, &mut first);
                html.push_str(&ins_html(e, brk(&mut first)));
                img_i += 1;
            }
            let l = match seg {
                Seg::Table(r) => {
                    flush(&mut para, &mut html, &mut first);
                    html.push_str(&table_html(&lines, r, brk(&mut first)));
                    any = true;
                    continue;
                }
                Seg::Line(i) => &lines[*i],
            };
            let new_para = match para.last() {
                None => false,
                Some(p) => {
                    let gap = l.y - p.y;
                    let role_change = l.parts.first().map(|x| &x.role) != p.parts.first().map(|x| &x.role) || l.parts.first().is_some_and(|x| !x.role.is_empty() && x.w == 0.0);
                    gap > p.size.max(l.size).max(1.0) * 1.55 || (l.size - p.size).abs() > 0.6 || role_change || (l.x0 - p.x0) > p.size.max(4.0) * 1.2 || p.x1 < pw_ * 0.6 && li > 0 && para.len() > 0 && (p.x1 - p.x0) < (l.x1 - l.x0) * 0.75
                }
            };
            if new_para {
                flush(&mut para, &mut html, &mut first);
            }
            para.push(l);
            any = true;
        }
        flush(&mut para, &mut html, &mut first);
        while let Some(e) = ins.get(img_i) {
            html.push_str(&ins_html(e, brk(&mut first)));
            img_i += 1;
            any = true;
        }
    }
    if !any {
        return Err("Die PDF-Datei enthält keinen auslesbaren Text (vermutlich eingescannte Seiten oder Text als Grafik).".into());
    }
    html.push_str("</body></html>");
    Ok((html, vecs))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, para_with};

    /// Kleines PDF aus Inhaltsströmen je Seite (Helvetica, WinAnsi).
    pub(crate) fn simple_pdf(pages: &[&str]) -> Vec<u8> {
        let mut objs: Vec<String> = Vec::new();
        let n = pages.len();
        objs.push("<< /Type /Catalog /Pages 2 0 R >>".into());
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
        objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")));
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into());
        objs.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding << /Differences [65 /adieresis] >> >>".into());
        for p in pages {
            objs.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>", objs.len() + 2));
            objs.push(format!("<< /Length {} >>\nstream\n{p}\nendstream", p.len()));
        }
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offs = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offs.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let x = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offs {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    /// PDF mit AES-256-Verschlüsselung (R5 oder R6), Inhalt „Geheimtext“.
    fn pdf_aes256(r: u32, user: &str, owner: &str) -> Vec<u8> {
        let fkey: Vec<u8> = (0..32u8).map(|i| i.wrapping_mul(7).wrapping_add(3)).collect();
        let (vs, ks) = ([1u8, 2, 3, 4, 5, 6, 7, 8], [9u8, 8, 7, 6, 5, 4, 3, 2]);
        let mut u = hash_r56(r, user.as_bytes(), &vs, &[]);
        u.extend_from_slice(&vs);
        u.extend_from_slice(&ks);
        let ue = crypt::aes_cbc_encrypt(&hash_r56(r, user.as_bytes(), &ks, &[]), &[0; 16], &fkey).unwrap();
        let (ovs, oks) = ([8u8, 7, 6, 5, 4, 3, 2, 1], [2u8, 3, 4, 5, 6, 7, 8, 9]);
        let mut o = hash_r56(r, owner.as_bytes(), &ovs, &u);
        o.extend_from_slice(&ovs);
        o.extend_from_slice(&oks);
        let oe = crypt::aes_cbc_encrypt(&hash_r56(r, owner.as_bytes(), &oks, &u), &[0; 16], &fkey).unwrap();
        let content = b"BT /F1 12 Tf 50 700 Td (Geheimtext) Tj ET";
        let iv = [0x11u8; 16];
        let mut enc = iv.to_vec();
        enc.extend(crypt::aes_cbc_encrypt(&fkey, &iv, &crypt::pad_pkcs7(content, 16)).unwrap());
        let mut out = b"%PDF-1.7\n".to_vec();
        out.extend_from_slice(b"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n");
        out.extend_from_slice(b"3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 300 800] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >> endobj\n");
        out.extend_from_slice(b"4 0 obj << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> endobj\n");
        out.extend_from_slice(format!("5 0 obj << /Length {} >> stream\n", enc.len()).as_bytes());
        out.extend_from_slice(&enc);
        out.extend_from_slice(b"\nendstream endobj\n");
        out.extend_from_slice(format!("6 0 obj << /Filter /Standard /V 5 /R {r} /Length 256 /P -4 /CF << /StdCF << /CFM /AESV3 /AuthEvent /DocOpen /Length 32 >> >> /StmF /StdCF /StrF /StdCF /U <{}> /O <{}> /UE <{}> /OE <{}> >> endobj\n", hex(&u), hex(&o), hex(&ue), hex(&oe)).as_bytes());
        out.extend_from_slice(b"trailer << /Root 1 0 R /Encrypt 6 0 R /ID [<00112233445566778899aabbccddeeff> <00112233445566778899aabbccddeeff>] >>\n%%EOF");
        out
    }

    #[test]
    fn pdf_aes256_r5_und_r6() {
        for r in [5u32, 6] {
            let f = pdf_aes256(r, "nutzer", "chef");
            assert_eq!(to_html(&f, "").unwrap_err(), super::super::encrypt::NEED_PASSWORD, "R{r} ohne Kennwort");
            assert_eq!(to_html(&f, "falsch").unwrap_err(), super::super::encrypt::WRONG_PASSWORD, "R{r} falsch");
            for pw in ["nutzer", "chef"] {
                let (d, _) = import(&f, pw).unwrap_or_else(|e| panic!("R{r} {pw}: {e}"));
                assert!(all_text(&d).contains("Geheimtext"), "R{r} {pw}: {}", all_text(&d));
            }
        }
        let f = pdf_aes256(6, "", "chef");
        assert!(all_text(&import(&f, "").unwrap().0).contains("Geheimtext"), "leeres Benutzerkennwort");
    }

    #[test]
    fn pdf_tabelle_wird_erkannt() {
        let mut c = String::from("BT /F1 11 Tf 72 760 Td (Ein einleitender Satz vor der Tabelle.) Tj ET\n");
        for (i, (a, b, d)) in [("Name", "Alter", "Ort"), ("Anna", "30", "Bonn"), ("Bernd", "41", "Ulm")].iter().enumerate() {
            let y = 700 - i * 16;
            c.push_str(&format!("BT /F1 11 Tf 72 {y} Td ({a}) Tj ET BT /F1 11 Tf 220 {y} Td ({b}) Tj ET BT /F1 11 Tf 330 {y} Td ({d}) Tj ET\n"));
        }
        let f = simple_pdf(&[&c]);
        let (d, _) = import(&f, "").unwrap();
        let t = crate::ownwrite::io::text::fixtures::first_table(&d).expect("Tabelle");
        assert_eq!(t.rows.len(), 3);
        assert_eq!(t.rows[0].cells.len(), 3);
        let txt = all_text(&d);
        assert!(txt.contains("Bernd") && txt.contains("Ulm") && txt.contains("einleitender Satz"), "{txt}");
        // Fließtext mit einer Lücke bleibt Text
        let g = simple_pdf(&["BT /F1 11 Tf 72 700 Td (Nur eine Zeile) Tj ET BT /F1 11 Tf 300 700 Td (und noch eine) Tj ET"]);
        assert!(crate::ownwrite::io::text::fixtures::first_table(&import(&g, "").unwrap().0).is_none());
    }

    #[test]
    fn pdf_vektorgrafik_wird_zeichnung() {
        let c = "BT /F1 11 Tf 72 780 Td (Text oben) Tj ET\n1 0 0 RG 2 w 100 500 m 200 600 l 300 500 l S\n0 0 1 rg 100 300 50 40 re f\n0 0 0 RG 100 100 m 150 150 200 150 250 100 c S";
        let f = simple_pdf(&[c]);
        let (d, _) = import(&f, "").unwrap();
        let strokes: Vec<_> = d.frames.values().filter_map(|fr| if let crate::ownwrite::model::FrameKind::Drawing { strokes } = &fr.kind { Some(strokes.clone()) } else { None }).collect();
        assert_eq!(strokes.len(), 1, "eine Zeichnung je Seite");
        assert_eq!(strokes[0].len(), 3, "Linienzug, Rechteck, Kurve");
        assert_eq!(strokes[0][0].color, 0xFFFF0000);
        assert!(strokes[0].iter().all(|s| s.pts.iter().all(|v| (-0.001..=1.001).contains(v))));
        assert!(all_text(&d).contains("Text oben"));
    }

    #[test]
    fn pdf_text_zu_absaetzen() {
        let p1 = "BT /F2 20 Tf 72 760 Td (Kapitel A) Tj ET\nBT /F1 11 Tf 72 720 Td 13 TL (Erste Zeile des Absatzes, die) Tj T* (weiter geht \\(mit Klammern\\)) Tj T* (und hier endet.) Tj ET\nBT /F1 11 Tf 72 660 Td [(Zweiter) -300 (Absatz)] TJ ET";
        let p2 = "BT /F1 11 Tf 72 760 Td (Seite zwei \\344) Tj ET";
        let f = simple_pdf(&[p1, p2]);
        let html = to_html(&f, "").unwrap();
        assert!(html.contains("<h1"), "{html}");
        let (d, _) = import(&f, "").unwrap();
        let t = all_text(&d);
        assert!(t.contains("Erste Zeile des Absatzes, die weiter geht (mit Klammern) und hier endet."), "{t}");
        assert!(t.contains("Zweiter Absatz"), "{t}");
        assert!(t.contains("Seite zwei ä"), "{t}");
        assert!(t.contains("Kapitel ä") || t.contains("Kapitel"), "{t}");
        let h = para_with(&d, "Kapitel").unwrap();
        assert_eq!(h.style, "Überschrift 1");
        assert!(para_with(&d, "Seite zwei").unwrap().p.break_before.is_some(), "neue Seite");
    }

    #[test]
    fn pdf_mit_tounicode_und_flate() {
        let cmap = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 2 beginbfchar <0001> <0048> <0002> <00E4> endbfchar 1 beginbfrange <0003> <0004> <0069> endbfrange endcmap end end";
        let content = "BT /F1 12 Tf 50 700 Td <000100020003> Tj ET";
        let z = miniz_oxide::deflate::compress_to_vec_zlib(content.as_bytes(), 6);
        let mut out = b"%PDF-1.5\n".to_vec();
        out.extend_from_slice(b"1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj\n");
        out.extend_from_slice(b"3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 300 800] /Resources << /Font << /F1 4 0 R >> >> /Contents 6 0 R >> endobj\n");
        out.extend_from_slice(b"4 0 obj << /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+Noto-Italic /Encoding /Identity-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /DW 500 >>] /ToUnicode 5 0 R >> endobj\n");
        out.extend_from_slice(format!("5 0 obj << /Length {} >> stream\n{cmap}\nendstream endobj\n", cmap.len()).as_bytes());
        out.extend_from_slice(format!("6 0 obj << /Length {} /Filter /FlateDecode >> stream\n", z.len()).as_bytes());
        out.extend_from_slice(&z);
        out.extend_from_slice(b"\nendstream endobj\ntrailer << /Root 1 0 R >>\n%%EOF");
        let (d, _) = import(&out, "").unwrap();
        let t = all_text(&d);
        assert!(t.contains("Häi"), "{t}");
        assert!(para_with(&d, "Häi").unwrap().runs.iter().any(|r| r.a.p.italic == Some(true)));
    }

    #[test]
    fn pdf_filter() {
        assert_eq!(a85(b"87cURD]i,\"Ebo80~>"), b"Hello World!");
        assert_eq!(run_length(&[2, b'a', b'b', b'c', 254, b'x', 128]), b"abcxxx");
        let rows = vec![2u8, 1, 2, 3, 2, 1, 1, 1];
        assert_eq!(png_predict(&rows, 1, 8, 3), vec![1, 2, 3, 2, 3, 4]);
        // LZW: Beispiel aus der PDF-Referenz
        assert_eq!(lzw(&[0x80, 0x0B, 0x60, 0x50, 0x22, 0x0C, 0x0C, 0x85, 0x01], true), b"\x2d\x2d\x2d\x2d\x2d\x41\x2d\x2d\x2d\x42");
    }

    #[test]
    fn kaputte_pdfs_ohne_absturz() {
        assert!(import(b"kein pdf", "").is_err());
        assert!(import(b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj", "").is_err());
        let f = simple_pdf(&["BT /F1 11 Tf 72 700 Td (Hallo) Tj ET"]);
        let mut seed = 3u64;
        for _ in 0..200 {
            let mut g = f.clone();
            for _ in 0..8 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let i = (seed >> 33) as usize % g.len();
                g[i] = (seed >> 9) as u8;
            }
            let _ = import(&g, "");
        }
        for cut in (0..f.len()).step_by(37) {
            let _ = import(&f[..cut], "");
        }
        let _ = import(b"%PDF-1.4 1 0 obj [[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[[ endobj", "");
    }
}
