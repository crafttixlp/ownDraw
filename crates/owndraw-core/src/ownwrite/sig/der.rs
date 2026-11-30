//! ASN.1: DER/BER lesen (auch unbestimmte Längen und zusammengesetzte OCTET STRINGs, wie sie in PKCS#12-Dateien
//! vorkommen) und DER schreiben. Nur einbytige Kennungen (Nummer < 31) – mehr brauchen X.509, CMS und PKCS#12 nicht.
//! Alle Lesefunktionen sind fehlertolerant: kaputte Eingaben ergeben `None`, nie einen Absturz.

/// Ein gelesenes Element: Kennung, Inhalt und das ganze Element samt Kopf.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tlv<'a> {
    pub tag: u8,
    pub body: &'a [u8],
    pub raw: &'a [u8],
}

pub const INT: u8 = 0x02;
pub const BITS: u8 = 0x03;
pub const OCTETS: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const UTF8: u8 = 0x0C;
pub const PRINTABLE: u8 = 0x13;
pub const IA5: u8 = 0x16;
pub const UTCTIME: u8 = 0x17;
pub const GENTIME: u8 = 0x18;
pub const BMP: u8 = 0x1E;
pub const SEQ: u8 = 0x30;
pub const SET: u8 = 0x31;

/// Liest ein Element vom Anfang von `b`; zurück: Element und Rest.
pub fn parse(b: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    parse_depth(b, 0)
}

fn parse_depth(b: &[u8], depth: usize) -> Option<(Tlv<'_>, &[u8])> {
    if depth > 64 || b.len() < 2 {
        return None;
    }
    let tag = b[0];
    if tag & 0x1F == 0x1F {
        return None;
    }
    let l0 = b[1];
    let (len, head) = if l0 < 0x80 {
        (Some(l0 as usize), 2)
    } else if l0 == 0x80 {
        (None, 2)
    } else {
        let n = (l0 & 0x7F) as usize;
        if n > 4 || b.len() < 2 + n {
            return None;
        }
        let mut v = 0usize;
        for &x in &b[2..2 + n] {
            v = (v << 8) | x as usize;
        }
        (Some(v), 2 + n)
    };
    match len {
        Some(l) => {
            let end = head.checked_add(l)?;
            if end > b.len() {
                return None;
            }
            Some((Tlv { tag, body: &b[head..end], raw: &b[..end] }, &b[end..]))
        }
        None => {
            // unbestimmte Länge (BER): Kinder bis zum Endezeichen 00 00
            if tag & 0x20 == 0 {
                return None;
            }
            let mut rest = &b[head..];
            loop {
                if rest.len() >= 2 && rest[0] == 0 && rest[1] == 0 {
                    let body_len = b.len() - head - rest.len();
                    let end = head + body_len + 2;
                    return Some((Tlv { tag, body: &b[head..head + body_len], raw: &b[..end] }, &b[end..]));
                }
                let (_, r) = parse_depth(rest, depth + 1)?;
                rest = r;
            }
        }
    }
}

/// Alle Kinder eines zusammengesetzten Inhalts (bricht beim ersten Fehler ab).
pub fn children(body: &[u8]) -> Vec<Tlv<'_>> {
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() && out.len() < 100_000 {
        if rest.len() >= 2 && rest[0] == 0 && rest[1] == 0 {
            break;
        }
        match parse(rest) {
            Some((t, r)) => {
                out.push(t);
                rest = r;
            }
            None => break,
        }
    }
    out
}

impl<'a> Tlv<'a> {
    /// Kinder (für SEQUENCE, SET, zusammengesetzte Kontextelemente).
    pub fn kids(&self) -> Vec<Tlv<'a>> {
        children(self.body)
    }
    /// Kind Nummer `i`.
    pub fn kid(&self, i: usize) -> Option<Tlv<'a>> {
        self.kids().get(i).copied()
    }
    /// Inhalt einer OCTET STRING (auch zusammengesetzt, BER) bzw. eines impliziten Kontextelements.
    pub fn octets(&self) -> Vec<u8> {
        if self.tag & 0x20 == 0 {
            return self.body.to_vec();
        }
        let mut out = Vec::new();
        for k in self.kids() {
            out.extend(k.octets());
        }
        out
    }
    /// Objektkennung als Punkttext („1.2.840.113549“).
    pub fn oid(&self) -> Option<String> {
        (self.tag == OID).then(|| oid_text(self.body))
    }
    /// Kleine nichtnegative Ganzzahl.
    pub fn uint(&self) -> Option<u64> {
        if self.tag != INT || self.body.is_empty() || self.body.len() > 9 || self.body[0] & 0x80 != 0 {
            return None;
        }
        let mut v = 0u64;
        for &x in self.body {
            v = v.checked_shl(8)? | x as u64;
        }
        Some(v)
    }
    /// Textinhalt (UTF-8, Printable, IA5, BMP, T61 als Latin-1).
    pub fn text(&self) -> String {
        match self.tag {
            BMP => {
                let u: Vec<u16> = self.body.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
                String::from_utf16_lossy(&u)
            }
            0x14 => self.body.iter().map(|&b| b as char).collect(),
            _ => String::from_utf8_lossy(self.body).into_owned(),
        }
    }
    /// Bitfolge ohne das Byte mit den unbenutzten Bits.
    pub fn bits(&self) -> Option<&'a [u8]> {
        (self.tag == BITS && !self.body.is_empty()).then(|| &self.body[1..])
    }
}

/// Objektkennung (Inhalt) als Punkttext.
pub fn oid_text(b: &[u8]) -> String {
    let mut parts: Vec<u64> = Vec::new();
    let mut v = 0u64;
    for (i, &x) in b.iter().enumerate() {
        v = (v << 7) | (x & 0x7F) as u64;
        if x & 0x80 == 0 {
            if parts.is_empty() {
                let (a, c) = if v < 40 { (0, v) } else if v < 80 { (1, v - 40) } else { (2, v - 80) };
                parts.push(a);
                parts.push(c);
            } else {
                parts.push(v);
            }
            v = 0;
        }
        if i > 64 {
            break;
        }
    }
    parts.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(".")
}

// ---------------------------------------------------------------- Schreiben

fn len_bytes(n: usize) -> Vec<u8> {
    if n < 0x80 {
        return vec![n as u8];
    }
    let b = (n as u64).to_be_bytes();
    let s = b.iter().position(|&x| x != 0).unwrap_or(7);
    let mut out = vec![0x80 | (8 - s) as u8];
    out.extend_from_slice(&b[s..]);
    out
}

/// Element mit Kennung und Inhalt.
pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    out.extend(len_bytes(content.len()));
    out.extend_from_slice(content);
    out
}

/// SEQUENCE aus fertigen Elementen.
pub fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(SEQ, &parts.concat())
}

/// SET OF (DER: nach Kodierung sortiert).
pub fn set(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut v = parts.to_vec();
    v.sort();
    tlv(SET, &v.concat())
}

/// Kontextelement `[n]`, zusammengesetzt (EXPLICIT bzw. IMPLICIT über zusammengesetztem Typ).
pub fn ctx(n: u8, content: &[u8]) -> Vec<u8> {
    tlv(0xA0 | (n & 0x1F), content)
}

/// Kontextelement `[n]`, einfach (IMPLICIT über einfachem Typ).
pub fn ctx_prim(n: u8, content: &[u8]) -> Vec<u8> {
    tlv(0x80 | (n & 0x1F), content)
}

/// Positive Ganzzahl aus Big-Endian-Bytes.
pub fn uint_bytes(b: &[u8]) -> Vec<u8> {
    let s = b.iter().position(|&x| x != 0).unwrap_or(b.len().saturating_sub(1));
    let b = if b.is_empty() { &[0u8][..] } else { &b[s..] };
    let mut c = Vec::with_capacity(b.len() + 1);
    if b[0] & 0x80 != 0 {
        c.push(0);
    }
    c.extend_from_slice(b);
    tlv(INT, &c)
}

pub fn uint(v: u64) -> Vec<u8> {
    uint_bytes(&v.to_be_bytes())
}

pub fn octets(b: &[u8]) -> Vec<u8> {
    tlv(OCTETS, b)
}

pub fn bits(b: &[u8]) -> Vec<u8> {
    let mut c = vec![0u8];
    c.extend_from_slice(b);
    tlv(BITS, &c)
}

pub fn null() -> Vec<u8> {
    vec![NULL, 0]
}

pub fn utf8(s: &str) -> Vec<u8> {
    tlv(UTF8, s.as_bytes())
}

pub fn boolean(v: bool) -> Vec<u8> {
    vec![0x01, 1, if v { 0xFF } else { 0 }]
}

/// Objektkennung aus Punkttext (ungültige Teile werden zu 0).
pub fn oid(s: &str) -> Vec<u8> {
    let p: Vec<u64> = s.split('.').map(|x| x.parse().unwrap_or(0)).collect();
    let mut c = Vec::new();
    if p.len() >= 2 {
        enc_base128(&mut c, p[0].min(2) * 40 + p[1]);
        for &v in &p[2..] {
            enc_base128(&mut c, v);
        }
    }
    tlv(OID, &c)
}

fn enc_base128(out: &mut Vec<u8>, v: u64) {
    let mut tmp = vec![(v & 0x7F) as u8];
    let mut v = v >> 7;
    while v > 0 {
        tmp.push(0x80 | (v & 0x7F) as u8);
        v >>= 7;
    }
    tmp.reverse();
    out.extend(tmp);
}

/// AlgorithmIdentifier ohne bzw. mit NULL-Parameter.
pub fn alg(oid_s: &str, with_null: bool) -> Vec<u8> {
    if with_null { seq(&[oid(oid_s), null()]) } else { seq(&[oid(oid_s)]) }
}

/// Zeit (Unix-Sekunden) als UTCTime (bis 2049) bzw. GeneralizedTime.
pub fn time(secs: i64) -> Vec<u8> {
    let (y, mo, d, h, mi, s) = civil(secs);
    if (1950..2050).contains(&y) {
        tlv(UTCTIME, format!("{:02}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z", y % 100).as_bytes())
    } else {
        tlv(GENTIME, format!("{y:04}{mo:02}{d:02}{h:02}{mi:02}{s:02}Z").as_bytes())
    }
}

/// Unix-Sekunden -> (Jahr, Monat, Tag, Stunde, Minute, Sekunde), UTC.
pub fn civil(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m as u32, d as u32, (rem / 3600) as u32, (rem % 3600 / 60) as u32, (rem % 60) as u32)
}

/// UTCTime/GeneralizedTime -> ISO-Text „2026-11-30T12:00:00Z“ (leer bei Unsinn).
pub fn time_text(t: &Tlv) -> String {
    let s = String::from_utf8_lossy(t.body);
    let d: String = s.chars().filter(|c| c.is_ascii_digit()).collect();
    let (y, rest) = match t.tag {
        UTCTIME if d.len() >= 10 => {
            let yy: i64 = d[0..2].parse().unwrap_or(0);
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &d[2..])
        }
        GENTIME if d.len() >= 12 => (d[0..4].parse().unwrap_or(0), &d[4..]),
        _ => return String::new(),
    };
    let g = |i: usize| rest.get(i..i + 2).unwrap_or("00");
    format!("{y:04}-{}-{}T{}:{}:{}Z", g(0), g(2), g(4), g(6), g(8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oid_hin_und_zurueck() {
        for s in ["1.2.840.113549.1.1.11", "2.5.4.3", "2.16.840.1.101.3.4.2.1", "1.2.840.10045.3.1.7"] {
            let e = oid(s);
            let (t, rest) = parse(&e).unwrap();
            assert!(rest.is_empty());
            assert_eq!(t.oid().unwrap(), s);
        }
    }

    #[test]
    fn laengen_ganzzahlen_und_ber() {
        let big = vec![7u8; 300];
        let e = octets(&big);
        assert_eq!(&e[..4], &[0x04, 0x82, 0x01, 0x2C]);
        assert_eq!(parse(&e).unwrap().0.body, &big[..]);
        assert_eq!(uint(0), vec![2, 1, 0]);
        assert_eq!(uint(128), vec![2, 2, 0, 128]);
        assert_eq!(parse(&uint(65537)).unwrap().0.uint(), Some(65537));
        // unbestimmte Länge mit zusammengesetzter OCTET STRING
        let ber = [0x30, 0x80, 0x24, 0x80, 0x04, 0x02, b'a', b'b', 0x04, 0x01, b'c', 0, 0, 0, 0, 0x05, 0x00];
        let (t, rest) = parse(&ber).unwrap();
        assert_eq!(rest, &[0x05, 0x00]);
        assert_eq!(t.kid(0).unwrap().octets(), b"abc");
        // Unsinn stürzt nicht ab
        for b in [&[][..], &[0x30], &[0x30, 0x85, 1, 1, 1, 1, 1], &[0x30, 0x80, 0x04], &[0x1F, 0x01, 0x00], &[0x30, 0x05, 0x01]] {
            let _ = parse(b);
            let _ = children(b);
        }
    }

    #[test]
    fn zeiten() {
        let t = time(1_796_000_000);
        let (p, _) = parse(&t).unwrap();
        assert_eq!(p.tag, UTCTIME);
        assert_eq!(time_text(&p), crate::doc::rfc3339(1_796_000_000_000));
        let g = time(4_102_444_800 + 86400);
        let (p, _) = parse(&g).unwrap();
        assert_eq!(p.tag, GENTIME);
        assert_eq!(time_text(&p), "2100-01-02T00:00:00Z");
    }
}
