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
    fn dokument_als_text() {
        let d = crate::ownwrite::io::text::import_text("Eins\nZwei");
        assert_eq!(export(&d, Encoding::Utf8, Eol::CrLf), b"Eins\r\nZwei\r\n");
    }
}
