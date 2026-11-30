//! Reiner Text mit wählbarer Kodierung und Zeilenende (Export „Text kodiert“).

use super::text::export_text;
use crate::ownwrite::model::Doc;

/// Zeichenkodierung des Textexports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    #[default]
    Utf8,
    /// UTF-8 mit Byte-Order-Marke (für ältere Windows-Programme).
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Iso8859_1,
}

impl Encoding {
    pub const ALL: [Encoding; 6] = [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Windows1252, Encoding::Iso8859_1];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "Unicode (UTF-8)",
            Encoding::Utf8Bom => "Unicode (UTF-8 mit Signatur)",
            Encoding::Utf16Le => "Unicode (UTF-16, Little Endian)",
            Encoding::Utf16Be => "Unicode (UTF-16, Big Endian)",
            Encoding::Windows1252 => "Westeuropäisch (Windows-1252)",
            Encoding::Iso8859_1 => "Westeuropäisch (ISO-8859-1)",
        }
    }
}

/// Zeilenende.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eol {
    /// Zeilenvorschub (Linux, macOS, Web).
    #[default]
    Lf,
    /// Wagenrücklauf und Zeilenvorschub (Windows).
    CrLf,
    /// Wagenrücklauf (alte Mac-Systeme).
    Cr,
}

impl Eol {
    pub const ALL: [Eol; 3] = [Eol::Lf, Eol::CrLf, Eol::Cr];

    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "Unix/Linux/macOS (LF)",
            Eol::CrLf => "Windows (CR+LF)",
            Eol::Cr => "Altes Mac-OS (CR)",
        }
    }
}

/// Zeichenkodierung beim Öffnen einer Textdatei.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadEnc {
    /// Erkennen: Signatur (BOM), gültiges UTF-8, sonst Windows-1252.
    #[default]
    Auto,
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
    Iso8859_1,
    Iso8859_15,
    /// Mitteleuropäisch (Latein 2).
    Iso8859_2,
    Windows1250,
    /// Kyrillisch.
    Iso8859_5,
    Windows1251,
    Koi8R,
    Iso8859_7,
    /// Türkisch.
    Iso8859_9,
}

impl ReadEnc {
    pub const ALL: [ReadEnc; 14] = [
        ReadEnc::Auto,
        ReadEnc::Utf8,
        ReadEnc::Utf16Le,
        ReadEnc::Utf16Be,
        ReadEnc::Windows1252,
        ReadEnc::Iso8859_1,
        ReadEnc::Iso8859_15,
        ReadEnc::Iso8859_2,
        ReadEnc::Windows1250,
        ReadEnc::Iso8859_5,
        ReadEnc::Windows1251,
        ReadEnc::Koi8R,
        ReadEnc::Iso8859_7,
        ReadEnc::Iso8859_9,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ReadEnc::Auto => "Automatisch erkennen",
            ReadEnc::Utf8 => "Unicode (UTF-8)",
            ReadEnc::Utf16Le => "Unicode (UTF-16, Little Endian)",
            ReadEnc::Utf16Be => "Unicode (UTF-16, Big Endian)",
            ReadEnc::Windows1252 => "Westeuropäisch (Windows-1252)",
            ReadEnc::Iso8859_1 => "Westeuropäisch (ISO-8859-1)",
            ReadEnc::Iso8859_15 => "Westeuropäisch mit Euro (ISO-8859-15)",
            ReadEnc::Iso8859_2 => "Mitteleuropäisch (ISO-8859-2)",
            ReadEnc::Windows1250 => "Mitteleuropäisch (Windows-1250)",
            ReadEnc::Iso8859_5 => "Kyrillisch (ISO-8859-5)",
            ReadEnc::Windows1251 => "Kyrillisch (Windows-1251)",
            ReadEnc::Koi8R => "Kyrillisch (KOI8-R)",
            ReadEnc::Iso8859_7 => "Griechisch (ISO-8859-7)",
            ReadEnc::Iso8859_9 => "Türkisch (ISO-8859-9)",
        }
    }
}

/// Zeilenende beim Öffnen: welche Zeichenfolge einen Absatz beendet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadEol {
    /// Alle üblichen Formen (LF, CR+LF, CR).
    #[default]
    Auto,
    Lf,
    CrLf,
    Cr,
}

impl ReadEol {
    pub const ALL: [ReadEol; 4] = [ReadEol::Auto, ReadEol::Lf, ReadEol::CrLf, ReadEol::Cr];

    pub fn label(self) -> &'static str {
        match self {
            ReadEol::Auto => "Automatisch erkennen",
            ReadEol::Lf => "Unix/Linux/macOS (LF)",
            ReadEol::CrLf => "Windows (CR+LF)",
            ReadEol::Cr => "Altes Mac-OS (CR)",
        }
    }
}

/// Die oberen 96 Zeichen (0xA0–0xFF) von ISO-8859-2 (Latein 2); Windows-1250 teilt 0xC0–0xFF damit.
const LATIN2: [u16; 96] = [
    0x00A0, 0x0104, 0x02D8, 0x0141, 0x00A4, 0x013D, 0x015A, 0x00A7, 0x00A8, 0x0160, 0x015E, 0x0164, 0x0179, 0x00AD, 0x017D, 0x017B, 0x00B0, 0x0105, 0x02DB, 0x0142, 0x00B4, 0x013E, 0x015B, 0x02C7, 0x00B8, 0x0161, 0x015F, 0x0165, 0x017A, 0x02DD, 0x017E, 0x017C, 0x0154, 0x00C1, 0x00C2, 0x0102, 0x00C4, 0x0139, 0x0106, 0x00C7, 0x010C, 0x00C9, 0x0118, 0x00CB, 0x011A, 0x00CD, 0x00CE, 0x010E, 0x0110, 0x0143, 0x0147, 0x00D3, 0x00D4, 0x0150, 0x00D6, 0x00D7, 0x0158, 0x016E, 0x00DA, 0x0170, 0x00DC, 0x00DD, 0x0162, 0x00DF, 0x0155, 0x00E1, 0x00E2, 0x0103, 0x00E4, 0x013A, 0x0107, 0x00E7, 0x010D, 0x00E9, 0x0119, 0x00EB, 0x011B, 0x00ED, 0x00EE, 0x010F, 0x0111, 0x0144, 0x0148, 0x00F3, 0x00F4, 0x0151, 0x00F6, 0x00F7, 0x0159, 0x016F, 0x00FA, 0x0171, 0x00FC, 0x00FD, 0x0163, 0x02D9,
];

/// Zeichen 0x80–0x9F von Windows-1250 (0 = unbelegt).
const WIN1250_HI: [u16; 32] = [
    0x20AC, 0, 0x201A, 0, 0x201E, 0x2026, 0x2020, 0x2021, 0, 0x2030, 0x0160, 0x2039, 0x015A, 0x0164, 0x017D, 0x0179, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0, 0x2122, 0x0161, 0x203A, 0x015B, 0x0165, 0x017E, 0x017A,
];

/// Windows-1250, 0xA0–0xBF (darüber wie Latein 2).
const WIN1250_A: [u16; 32] = [
    0x00A0, 0x02C7, 0x02D8, 0x0141, 0x00A4, 0x0104, 0x00A6, 0x00A7, 0x00A8, 0x00A9, 0x015E, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x017B, 0x00B0, 0x00B1, 0x02DB, 0x0142, 0x00B4, 0x00B5, 0x00B6, 0x00B7, 0x00B8, 0x0105, 0x015F, 0x00BB, 0x013D, 0x02DD, 0x013E, 0x017C,
];

/// Windows-1251, 0x80–0xBF.
const WIN1251_LO: [u16; 64] = [
    0x0402, 0x0403, 0x201A, 0x0453, 0x201E, 0x2026, 0x2020, 0x2021, 0x20AC, 0x2030, 0x0409, 0x2039, 0x040A, 0x040C, 0x040B, 0x040F, 0x0452, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0, 0x2122, 0x0459, 0x203A, 0x045A, 0x045C, 0x045B, 0x045F, 0x00A0, 0x040E, 0x045E, 0x0408, 0x00A4, 0x0490, 0x00A6, 0x00A7, 0x0401, 0x00A9, 0x0404, 0x00AB, 0x00AC, 0x00AD, 0x00AE, 0x0407, 0x00B0, 0x00B1, 0x0406, 0x0456, 0x0491, 0x00B5, 0x00B6, 0x00B7, 0x0451, 0x2116, 0x0454, 0x00BB, 0x0458, 0x0405, 0x0455, 0x0457,
];

const KOI8R_LO: &str = "юабцдефгхийклмнопярстужвьызшэщчъ";
const KOI8R_UP: &str = "ЮАБЦДЕФГХИЙКЛМНОПЯРСТУЖВЬЫЗШЭЩЧЪ";

/// Zeichen für ein Byte in einer 8-Bit-Kodierung.
fn byte_char(enc: ReadEnc, b: u8) -> char {
    let u = b as u32;
    if u < 0x80 {
        return b as char;
    }
    let from = |v: u16| char::from_u32(v as u32).filter(|_| v != 0).unwrap_or('\u{FFFD}');
    match enc {
        ReadEnc::Windows1252 | ReadEnc::Auto | ReadEnc::Utf8 | ReadEnc::Utf16Le | ReadEnc::Utf16Be => super::text::cp1252(b),
        ReadEnc::Iso8859_1 => b as char,
        ReadEnc::Iso8859_15 => match b {
            0xA4 => '€',
            0xA6 => 'Š',
            0xA8 => 'š',
            0xB4 => 'Ž',
            0xB8 => 'ž',
            0xBC => 'Œ',
            0xBD => 'œ',
            0xBE => 'Ÿ',
            _ => b as char,
        },
        ReadEnc::Iso8859_2 => {
            if u < 0xA0 {
                b as char
            } else {
                from(LATIN2[(u - 0xA0) as usize])
            }
        }
        ReadEnc::Windows1250 => {
            if u < 0xA0 {
                from(WIN1250_HI[(u - 0x80) as usize])
            } else if u < 0xC0 {
                from(WIN1250_A[(u - 0xA0) as usize])
            } else {
                from(LATIN2[(u - 0xA0) as usize])
            }
        }
        ReadEnc::Iso8859_5 => match b {
            0xA0..=0xAC | 0xAE..=0xAF => from(if b == 0xA0 { 0x00A0 } else { 0x0401 + (b as u16 - 0xA1) }),
            0xAD => '\u{AD}',
            0xF0 => '№',
            0xFD => '§',
            0xB0..=0xEF => from(0x0410 + (b as u16 - 0xB0)),
            0xF1..=0xFC | 0xFE | 0xFF => from(0x0451 + (b as u16 - 0xF1)),
            _ => b as char,
        },
        ReadEnc::Windows1251 => {
            if u < 0xC0 {
                from(WIN1251_LO[(u - 0x80) as usize])
            } else {
                from(0x0410 + (b as u16 - 0xC0))
            }
        }
        ReadEnc::Koi8R => match b {
            0xA3 => 'ё',
            0xB3 => 'Ё',
            0xC0..=0xDF => KOI8R_LO.chars().nth((b - 0xC0) as usize).unwrap_or('\u{FFFD}'),
            0xE0..=0xFF => KOI8R_UP.chars().nth((b - 0xE0) as usize).unwrap_or('\u{FFFD}'),
            _ => '\u{FFFD}',
        },
        ReadEnc::Iso8859_7 => match b {
            0xA1 => '\u{2018}',
            0xA2 => '\u{2019}',
            0xA4 => '€',
            0xA5 => '\u{20AF}',
            0xAA => '\u{037A}',
            0xAF => '\u{2015}',
            0xB4 => '\u{0384}',
            0xB5 => '\u{0385}',
            0xB6 => '\u{0386}',
            0xB8..=0xBA => from(0x0388 + (b as u16 - 0xB8)),
            0xBC => '\u{038C}',
            0xBE | 0xBF => from(0x038E + (b as u16 - 0xBE)),
            0xC0..=0xFE => from(0x0390 + (b as u16 - 0xC0)),
            0xFF => '\u{FFFD}',
            _ => b as char,
        },
        ReadEnc::Iso8859_9 => match b {
            0xD0 => 'Ğ',
            0xDD => 'İ',
            0xDE => 'Ş',
            0xF0 => 'ğ',
            0xFD => 'ı',
            0xFE => 'ş',
            _ => b as char,
        },
    }
}

/// Text aus Bytes mit gewählter Kodierung und gewähltem Zeilenende. Eine Signatur (BOM) passend zur gewählten
/// Unicode-Kodierung wird entfernt. Zeilenenden werden zu `\n`; ungültige Bytes werden zu U+FFFD.
pub fn decode_with(bytes: &[u8], enc: ReadEnc, eol: ReadEol) -> String {
    let utf16 = |r: &[u8], le: bool| -> String {
        let u = r.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
        char::decode_utf16(u).map(|c| c.unwrap_or('\u{FFFD}')).collect()
    };
    let t = match enc {
        ReadEnc::Auto => super::text::decode_text(bytes),
        ReadEnc::Utf8 => String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)).into_owned(),
        ReadEnc::Utf16Le => utf16(bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes), true),
        ReadEnc::Utf16Be => utf16(bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes), false),
        e => bytes.iter().map(|&b| byte_char(e, b)).collect(),
    };
    match eol {
        ReadEol::Auto => t.replace("\r\n", "\n").replace('\r', "\n"),
        ReadEol::Lf => t.replace('\r', ""),
        ReadEol::Cr => t.replace('\n', "").replace('\r', "\n"),
        ReadEol::CrLf => t.replace("\r\n", "\u{1}").replace(['\r', '\n'], " ").replace('\u{1}', "\n"),
    }
}

/// Windows-1252-Byte für ein Zeichen; `None`, wenn es dort fehlt.
fn to_cp1252(c: char) -> Option<u8> {
    let u = c as u32;
    if u < 0x80 || (0xA0..=0xFF).contains(&u) {
        return Some(u as u8);
    }
    (0x80u8..0xA0).find(|b| super::text::cp1252(*b) == c && !matches!(*b, 0x81 | 0x8D | 0x8F | 0x90 | 0x9D))
}

/// Kodiert Text: Zeilenenden werden umgestellt, nicht darstellbare Zeichen werden zu „?“.
pub fn encode(text: &str, enc: Encoding, eol: Eol) -> Vec<u8> {
    let t = text.replace("\r\n", "\n").replace('\r', "\n");
    let t = match eol {
        Eol::Lf => t,
        Eol::CrLf => t.replace('\n', "\r\n"),
        Eol::Cr => t.replace('\n', "\r"),
    };
    match enc {
        Encoding::Utf8 => t.into_bytes(),
        Encoding::Utf8Bom => {
            let mut v = vec![0xEF, 0xBB, 0xBF];
            v.extend_from_slice(t.as_bytes());
            v
        }
        Encoding::Utf16Le | Encoding::Utf16Be => {
            let le = enc == Encoding::Utf16Le;
            let mut v = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
            for u in t.encode_utf16() {
                v.extend_from_slice(&if le { u.to_le_bytes() } else { u.to_be_bytes() });
            }
            v
        }
        Encoding::Windows1252 => t.chars().map(|c| to_cp1252(c).unwrap_or(b'?')).collect(),
        Encoding::Iso8859_1 => t.chars().map(|c| if (c as u32) < 0x100 { c as u32 as u8 } else { b'?' }).collect(),
    }
}

/// Textexport des Dokuments mit Kodierung und Zeilenende.
pub fn export(doc: &Doc, enc: Encoding, eol: Eol) -> Vec<u8> {
    encode(&export_text(doc), enc, eol)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::decode_text;

    #[test]
    fn kodierungen_und_zeilenenden() {
        let t = "Äpfel €5\nzwei – „drei“\n日本";
        assert_eq!(encode(t, Encoding::Utf8, Eol::Lf), t.as_bytes());
        assert_eq!(&encode(t, Encoding::Utf8Bom, Eol::Lf)[..3], &[0xEF, 0xBB, 0xBF]);
        let w = encode(t, Encoding::Windows1252, Eol::CrLf);
        assert_eq!(w[0], 0xC4);
        assert!(w.windows(2).any(|x| x == b"\r\n"));
        assert!(w.contains(&0x80), "Euro");
        assert!(w.contains(&0x96), "Gedankenstrich");
        assert!(w.ends_with(b"??"), "nicht darstellbar");
        let i = encode(t, Encoding::Iso8859_1, Eol::Lf);
        assert_eq!(i[0], 0xC4);
        assert!(!i.contains(&0x80) && i.contains(&b'?'));
        assert_eq!(encode("a\nb", Encoding::Utf8, Eol::Cr), b"a\rb");
        // Rundreise über die Erkennung
        for e in [Encoding::Utf8Bom, Encoding::Utf16Le, Encoding::Utf16Be] {
            assert_eq!(decode_text(&encode(t, e, Eol::Lf)), t, "{e:?}");
        }
        assert_eq!(decode_text(&encode("Äpfel", Encoding::Windows1252, Eol::Lf)), "Äpfel");
        assert_eq!(encode("", Encoding::Utf16Le, Eol::Lf), vec![0xFF, 0xFE]);
    }

    #[test]
    fn lesen_mit_kodierung_und_zeilenende() {
        // Windows-1252 / ISO-8859-1 / ISO-8859-15
        assert_eq!(decode_with(&[0xC4, 0x80, 0xA4], ReadEnc::Windows1252, ReadEol::Auto), "Ä€¤");
        assert_eq!(decode_with(&[0xC4, 0xA4], ReadEnc::Iso8859_15, ReadEol::Auto), "Ä€");
        assert_eq!(decode_with(&[0xE9], ReadEnc::Iso8859_1, ReadEol::Auto), "é");
        // Mitteleuropäisch: „Zażółć“ in ISO-8859-2 und Windows-1250
        let z = [b'Z', b'a', 0xBF, 0xF3, 0xB3, 0xE6];
        assert_eq!(decode_with(&z, ReadEnc::Iso8859_2, ReadEol::Auto), "Zażółć");
        assert_eq!(decode_with(&z, ReadEnc::Windows1250, ReadEol::Auto).chars().take(2).collect::<String>(), "Za");
        assert_eq!(decode_with(&[0xB9, 0x9C], ReadEnc::Windows1250, ReadEol::Auto), "ąś");
        // Kyrillisch: „Привет“
        let w1251 = [0xCF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2];
        assert_eq!(decode_with(&w1251, ReadEnc::Windows1251, ReadEol::Auto), "Привет");
        let koi = [0xF0, 0xD2, 0xC9, 0xD7, 0xC5, 0xD4];
        assert_eq!(decode_with(&koi, ReadEnc::Koi8R, ReadEol::Auto), "Привет");
        let iso5 = [0xBF, 0xE0, 0xD8, 0xD2, 0xD5, 0xE2];
        assert_eq!(decode_with(&iso5, ReadEnc::Iso8859_5, ReadEol::Auto), "Привет");
        // Griechisch: „Αθήνα“ in ISO-8859-7
        let el = [0xC1, 0xE8, 0xDE, 0xED, 0xE1];
        assert_eq!(decode_with(&el, ReadEnc::Iso8859_7, ReadEol::Auto), "Αθήνα");
        // Türkisch
        assert_eq!(decode_with(&[0xDD, 0xFE, 0xFD], ReadEnc::Iso8859_9, ReadEol::Auto), "İşı");
        // Unicode mit Signatur
        assert_eq!(decode_with(&encode("Äö", Encoding::Utf16Be, Eol::Lf), ReadEnc::Utf16Be, ReadEol::Auto), "Äö");
        assert_eq!(decode_with(&encode("Äö", Encoding::Utf8Bom, Eol::Lf), ReadEnc::Utf8, ReadEol::Auto), "Äö");
        assert_eq!(decode_with("Ä".as_bytes(), ReadEnc::Auto, ReadEol::Auto), "Ä");
        // Zeilenenden
        assert_eq!(decode_with(b"a\r\nb\rc\nd", ReadEnc::Utf8, ReadEol::Auto), "a\nb\nc\nd");
        assert_eq!(decode_with(b"a\r\nb\rc\nd", ReadEnc::Utf8, ReadEol::Lf), "a\nb\nc\nd".replace("b\nc", "bc"));
        assert_eq!(decode_with(b"a\r\nb\rc\nd", ReadEnc::Utf8, ReadEol::CrLf), "a\nb c d");
        assert_eq!(decode_with(b"a\r\nb\rc", ReadEnc::Utf8, ReadEol::Cr), "a\nb\nc".replace("a\n", "a\n"));
        // jede Kodierung verträgt beliebige Bytes
        let all: Vec<u8> = (0..=255).collect();
        for e in ReadEnc::ALL {
            let _ = decode_with(&all, e, ReadEol::Auto);
        }
    }

    #[test]
    fn dokument_als_text() {
        let d = crate::ownwrite::io::text::import_text("Eins\nZwei");
        assert_eq!(export(&d, Encoding::Utf8, Eol::CrLf), b"Eins\r\nZwei\r\n");
    }
}
