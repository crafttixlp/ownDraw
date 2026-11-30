//! Serienbrief als E-Mail: einzelne .eml-Dateien (auch als ZIP) oder „mailto:“-Verweis, ohne SMTP. Dazu Hilfen für
//! Adressblock und geschlechtsabhängige Anrede als berechnete Datenspalten.

use super::model::*;
use std::io::{Cursor, Write};

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 (mit Auffüllung).
pub fn b64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for ch in data.chunks(3) {
        let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if ch.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if ch.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Kopfzeilenwert: reines ASCII bleibt, sonst „=?UTF-8?B?…?=“ (Zeilenumbrüche werden zu Leerzeichen).
pub fn encode_header(s: &str) -> String {
    let s: String = s.chars().map(|c| if c == '\r' || c == '\n' { ' ' } else { c }).collect();
    if s.is_ascii() {
        s
    } else {
        format!("=?UTF-8?B?{}?=", b64(s.as_bytes()))
    }
}

/// Eine E-Mail im Format .eml (Nur-Text, UTF-8). `X-Unsent` lässt Mailprogramme sie als Entwurf öffnen.
pub fn eml(from: &str, to: &str, subject: &str, body: &str) -> String {
    let mut h = String::new();
    if !from.trim().is_empty() {
        h.push_str(&format!("From: {}\r\n", encode_header(from.trim())));
    }
    h.push_str(&format!("To: {}\r\n", encode_header(to.trim())));
    h.push_str(&format!("Subject: {}\r\n", encode_header(subject)));
    h.push_str("MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\nX-Unsent: 1\r\n\r\n");
    let enc = b64(body.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
    for chunk in enc.as_bytes().chunks(76) {
        h.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        h.push_str("\r\n");
    }
    h
}

/// Prozentkodierung für Teile eines Verweises.
fn pct(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// „mailto:“-Verweis mit Betreff und Text (für das Mailprogramm).
pub fn mailto(to: &str, subject: &str, body: &str) -> String {
    format!("mailto:{}?subject={}&body={}", pct(to.trim()), pct(subject), pct(&body.replace("\r\n", "\n").replace('\n', "\r\n")))
}

/// Dateiname aus beliebigem Text (ohne Pfadzeichen, begrenzt).
pub fn safe_name(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') { c } else { '_' }).collect();
    let t = t.trim_matches('_');
    if t.is_empty() { "Mail".into() } else { t.chars().take(60).collect() }
}

/// Packt Dateien (Name, Inhalt) in ein ZIP; Namen werden bei Doppelten durchnummeriert.
pub fn zip_files(files: &[(String, String)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut seen: Vec<String> = Vec::new();
    for (name, data) in files {
        let mut n = name.clone();
        let mut k = 2;
        while seen.contains(&n) {
            n = match name.rsplit_once('.') {
                Some((a, e)) => format!("{a} ({k}).{e}"),
                None => format!("{name} ({k})"),
            };
            k += 1;
        }
        seen.push(n.clone());
        if z.start_file(n, opt).is_ok() {
            let _ = z.write_all(data.as_bytes());
        }
    }
    z.finish().map(|c| c.into_inner()).unwrap_or_default()
}

/// Reiner Text des Haupttexts (ein Absatz je Zeile; Objekte entfallen).
pub fn doc_text(doc: &Doc) -> String {
    doc.body().blocks.iter().filter_map(|b| b.as_para()).map(|p| p.text().replace(OBJ, "")).collect::<Vec<_>>().join("\n")
}

/// Muster der Anrede je Geschlecht; `{Vorname}` und `{Nachname}` werden ersetzt.
#[derive(Clone, Debug, PartialEq)]
pub struct Salutation {
    pub female: String,
    pub male: String,
    pub neutral: String,
}

impl Default for Salutation {
    fn default() -> Self {
        Salutation { female: "Sehr geehrte Frau {Nachname},".into(), male: "Sehr geehrter Herr {Nachname},".into(), neutral: "Guten Tag {Vorname} {Nachname},".into() }
    }
}

/// 0 = weiblich, 1 = männlich, 2 = unbekannt (aus „Frau“, „w“, „weiblich“ … bzw. „Herr“, „m“ …).
pub fn gender_of(v: &str) -> u8 {
    let v = v.trim().to_lowercase();
    if v.is_empty() {
        return 2;
    }
    if v.starts_with("frau") || v.starts_with("weib") || v == "w" || v == "f" || v.starts_with("female") {
        0
    } else if v.starts_with("herr") || v.starts_with("männ") || v.starts_with("maenn") || v == "m" || v.starts_with("male") {
        1
    } else {
        2
    }
}

fn col(d: &MergeData, name: &str) -> Option<usize> {
    d.head.iter().position(|h| h.eq_ignore_ascii_case(name.trim()))
}

/// Hängt die Spalte `target` an die Datenquelle: je Datensatz die Anrede nach dem Geschlecht aus `gender_col`
/// (leer = es gibt keine Spalte, dann immer neutral). Vorhandene Spalte gleichen Namens wird ersetzt.
/// Liefert `false`, wenn Vor- oder Nachnamenspalte unbekannt ist.
pub fn add_salutation(d: &mut MergeData, target: &str, gender_col: &str, first_col: &str, last_col: &str, s: &Salutation) -> bool {
    let (Some(fi), Some(li)) = (col(d, first_col), col(d, last_col)) else { return false };
    let gi = col(d, gender_col);
    let vals: Vec<String> = d
        .rows
        .iter()
        .map(|r| {
            let g = gi.and_then(|i| r.get(i)).map(|v| gender_of(v)).unwrap_or(2);
            let pat = [&s.female, &s.male, &s.neutral][g as usize];
            pat.replace("{Vorname}", r.get(fi).map(|v| v.trim()).unwrap_or("")).replace("{Nachname}", r.get(li).map(|v| v.trim()).unwrap_or("")).replace("  ", " ").replace(" ,", ",")
        })
        .collect();
    set_column(d, target, vals);
    true
}

/// Setzt (oder ersetzt) eine Spalte.
pub fn set_column(d: &mut MergeData, name: &str, vals: Vec<String>) {
    let idx = match col(d, name) {
        Some(i) => i,
        None => {
            d.head.push(name.to_string());
            for r in d.rows.iter_mut() {
                r.push(String::new());
            }
            d.head.len() - 1
        }
    };
    for (r, v) in d.rows.iter_mut().zip(vals) {
        while r.len() <= idx {
            r.push(String::new());
        }
        r[idx] = v;
    }
}

/// Zeilen des Adressblocks als Feldnamen: je Zeile eine Liste von Feldern, die mit Leerzeichen verbunden werden.
/// `roles` ordnet die Rollen (Anrede, Vorname, Nachname, Firma, Straße, PLZ, Ort) Spalten zu (leer = nicht belegt).
pub fn address_pattern(kind: usize, roles: &[String; 7]) -> Vec<Vec<String>> {
    let [anrede, vor, nach, firma, strasse, plz, ort] = roles.clone();
    let pick = |v: Vec<&String>| -> Vec<String> { v.into_iter().filter(|s| !s.trim().is_empty()).cloned().collect() };
    let rows: Vec<Vec<String>> = match kind {
        0 => vec![pick(vec![&firma]), pick(vec![&anrede]), pick(vec![&vor, &nach]), pick(vec![&strasse]), pick(vec![&plz, &ort])],
        1 => vec![pick(vec![&anrede, &vor, &nach]), pick(vec![&firma]), pick(vec![&strasse]), pick(vec![&plz, &ort])],
        _ => vec![pick(vec![&vor, &nach]), pick(vec![&strasse]), pick(vec![&plz, &ort])],
    };
    rows.into_iter().filter(|r| !r.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_und_kopfzeilen() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(encode_header("Hallo"), "Hallo");
        assert!(encode_header("Grüße").starts_with("=?UTF-8?B?"));
        assert_eq!(encode_header("a\nb"), "a b");
    }

    #[test]
    fn eml_hat_pflichtzeilen_und_umbrueche() {
        let m = eml("ich@example.org", "du@example.org", "Einladung", "Hallo\nWelt");
        assert!(m.starts_with("From: ich@example.org\r\nTo: du@example.org\r\nSubject: Einladung\r\n"));
        assert!(m.contains("\r\n\r\n"));
        assert!(m.ends_with("\r\n"));
        let body = m.split("\r\n\r\n").nth(1).unwrap().replace("\r\n", "");
        assert_eq!(body, b64("Hallo\r\nWelt".as_bytes()));
        let ohne = eml("", "x@y.z", "", "");
        assert!(!ohne.contains("From:"));
    }

    #[test]
    fn mailto_kodiert_sonderzeichen() {
        let u = mailto("a@b.de", "Grüße & mehr", "Zeile1\nZeile2");
        assert_eq!(u, "mailto:a%40b.de?subject=Gr%C3%BC%C3%9Fe%20%26%20mehr&body=Zeile1%0D%0AZeile2");
    }

    #[test]
    fn zip_mit_doppelten_namen() {
        let z = zip_files(&[("a.eml".into(), "1".into()), ("a.eml".into(), "2".into()), ("b.eml".into(), "3".into())]);
        let mut r = zip::ZipArchive::new(Cursor::new(z)).unwrap();
        let names: Vec<String> = (0..r.len()).map(|i| String::from_utf8_lossy(r.by_index(i).unwrap().name_raw()).into_owned()).collect();
        assert_eq!(names, ["a.eml", "a (2).eml", "b.eml"]);
        assert!(zip_files(&[]).len() > 10);
        assert_eq!(safe_name("Müller/Max <x>"), "Müller_Max__x");
        assert_eq!(safe_name("///"), "Mail");
    }

    #[test]
    fn anrede_nach_geschlecht() {
        assert_eq!((gender_of("Frau"), gender_of("Herr"), gender_of("w"), gender_of("M"), gender_of(""), gender_of("divers")), (0, 1, 0, 1, 2, 2));
        let mut d = MergeData { name: String::new(), head: vec!["Anrede".into(), "Vorname".into(), "Nachname".into()], rows: vec![vec!["Frau".into(), "Eva".into(), "Kern".into()], vec!["Herr".into(), "Max".into(), "Muster".into()], vec!["".into(), "Sam".into(), "Rot".into()]], skip: Vec::new() };
        assert!(add_salutation(&mut d, "Briefanrede", "Anrede", "Vorname", "Nachname", &Salutation::default()));
        assert_eq!(d.head.last().unwrap(), "Briefanrede");
        let v: Vec<&str> = d.rows.iter().map(|r| r.last().unwrap().as_str()).collect();
        assert_eq!(v, ["Sehr geehrte Frau Kern,", "Sehr geehrter Herr Muster,", "Guten Tag Sam Rot,"]);
        // zweites Mal ersetzt die Spalte
        assert!(add_salutation(&mut d, "Briefanrede", "", "Vorname", "Nachname", &Salutation::default()));
        assert_eq!(d.head.len(), 4);
        assert_eq!(d.rows[0][3], "Guten Tag Eva Kern,");
        assert!(!add_salutation(&mut d, "X", "", "gibtsnicht", "Nachname", &Salutation::default()));
        let mut leer = MergeData::default();
        assert!(!add_salutation(&mut leer, "X", "", "a", "b", &Salutation::default()));
    }

    #[test]
    fn adressblock_laesst_leere_rollen_weg() {
        let roles = ["Anrede".to_string(), "Vorname".into(), "Nachname".into(), String::new(), "Straße".into(), "PLZ".into(), "Ort".into()];
        let p = address_pattern(0, &roles);
        assert_eq!(p, vec![vec!["Anrede"], vec!["Vorname", "Nachname"], vec!["Straße"], vec!["PLZ", "Ort"]]);
        assert_eq!(address_pattern(2, &Default::default()), Vec::<Vec<String>>::new());
    }

    #[test]
    fn doc_text_einfach() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Eins"), Para::with_text("Standard", "Zwei")]));
        assert_eq!(doc_text(&d), "Eins\nZwei");
    }
}
