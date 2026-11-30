//! Strichcodes: EAN-13, EAN-8, UPC-A, Code 128 (Zeichensatz B, Ziffernpaare in C) und Code 39.
//! Ergebnis ist eine Folge von Modulen (`true` = Strich) samt lesbarem Text.

use serde::{Deserialize, Serialize};

/// Art des Codes (Strichcodes und QR-Code).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeKind {
    #[default]
    Qr,
    Ean13,
    Ean8,
    Code128,
    Code39,
    UpcA,
}

impl CodeKind {
    pub const ALL: [CodeKind; 6] = [CodeKind::Qr, CodeKind::Ean13, CodeKind::Ean8, CodeKind::Code128, CodeKind::Code39, CodeKind::UpcA];
    pub fn label(self) -> &'static str {
        match self {
            CodeKind::Qr => "QR-Code",
            CodeKind::Ean13 => "EAN-13",
            CodeKind::Ean8 => "EAN-8",
            CodeKind::Code128 => "Code 128",
            CodeKind::Code39 => "Code 39",
            CodeKind::UpcA => "UPC-A",
        }
    }
    pub fn is_qr(self) -> bool {
        self == CodeKind::Qr
    }
    /// Beispielinhalt für einen neuen Code.
    pub fn sample(self) -> &'static str {
        match self {
            CodeKind::Qr => "https://example.org",
            CodeKind::Ean13 => "400638133393",
            CodeKind::Ean8 => "9638507",
            CodeKind::Code128 => "OwnWrite-2026",
            CodeKind::Code39 => "OWNWRITE",
            CodeKind::UpcA => "03600029145",
        }
    }
    /// Hinweis zu erlaubten Eingaben.
    pub fn hint(self) -> &'static str {
        match self {
            CodeKind::Qr => "Beliebiger Text, Adresse oder Daten (bis etwa 2900 Zeichen).",
            CodeKind::Ean13 => "12 Ziffern; die 13. (Prüfziffer) wird ergänzt, oder 13 Ziffern mit richtiger Prüfziffer.",
            CodeKind::Ean8 => "7 Ziffern; die 8. (Prüfziffer) wird ergänzt, oder 8 Ziffern mit richtiger Prüfziffer.",
            CodeKind::Code128 => "Beliebige druckbare ASCII-Zeichen.",
            CodeKind::Code39 => "Großbuchstaben, Ziffern und - . Leerzeichen $ / + %.",
            CodeKind::UpcA => "11 Ziffern; die 12. (Prüfziffer) wird ergänzt, oder 12 Ziffern mit richtiger Prüfziffer.",
        }
    }
}

/// Ein Strichcode.
#[derive(Clone, Debug, PartialEq)]
pub struct Bars {
    /// Module von links nach rechts, `true` = Strich.
    pub modules: Vec<bool>,
    /// Lesbarer Text unter dem Code.
    pub text: String,
}

const L_CODE: [u8; 10] = [0b0001101, 0b0011001, 0b0010011, 0b0111101, 0b0100011, 0b0110001, 0b0101111, 0b0111011, 0b0110111, 0b0001011];
const PARITY: [&str; 10] = ["LLLLLL", "LLGLGG", "LLGGLG", "LLGGGL", "LGLLGG", "LGGLLG", "LGGGLL", "LGLGLG", "LGLGGL", "LGGLGL"];

fn push_bits(v: &mut Vec<bool>, code: u8, n: usize) {
    for i in (0..n).rev() {
        v.push((code >> i) & 1 != 0);
    }
}

fn digit_code(d: u8, set: char) -> u8 {
    let l = L_CODE[d as usize];
    match set {
        'L' => l,
        'R' => !l & 0x7F,
        _ => {
            // G = R rückwärts
            let r = !l & 0x7F;
            (0..7).fold(0u8, |a, i| a | (((r >> i) & 1) << (6 - i)))
        }
    }
}

/// Prüfziffer für Ziffern ohne Prüfziffer; `odd_weight3` = Gewicht 3 an der ersten Stelle.
pub fn check_digit(digits: &[u8], first_weight3: bool) -> u8 {
    let sum: u32 = digits.iter().enumerate().map(|(i, d)| *d as u32 * if (i % 2 == 0) == first_weight3 { 3 } else { 1 }).sum();
    ((10 - sum % 10) % 10) as u8
}

fn digits_of(s: &str) -> Result<Vec<u8>, String> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) {
        return Err("Es sind nur Ziffern erlaubt.".into());
    }
    Ok(s.bytes().map(|b| b - b'0').collect())
}

/// Ergänzt die Prüfziffer (oder prüft sie) und liefert alle Ziffern.
fn with_check(s: &str, n: usize, first_weight3: bool) -> Result<Vec<u8>, String> {
    let mut d = digits_of(s)?;
    if d.len() == n - 1 {
        let c = check_digit(&d, first_weight3);
        d.push(c);
    } else if d.len() == n {
        let c = check_digit(&d[..n - 1], first_weight3);
        if c != d[n - 1] {
            return Err(format!("Die Prüfziffer stimmt nicht (richtig wäre {c})."));
        }
    } else {
        return Err(format!("Es müssen {} oder {n} Ziffern sein.", n - 1));
    }
    Ok(d)
}

fn ean13_modules(d: &[u8]) -> Vec<bool> {
    let mut v = vec![true, false, true];
    let par = PARITY[d[0] as usize].as_bytes();
    for i in 0..6 {
        push_bits(&mut v, digit_code(d[1 + i], par[i] as char), 7);
    }
    v.extend([false, true, false, true, false]);
    for i in 0..6 {
        push_bits(&mut v, digit_code(d[7 + i], 'R'), 7);
    }
    v.extend([true, false, true]);
    v
}

fn ean8_modules(d: &[u8]) -> Vec<bool> {
    let mut v = vec![true, false, true];
    for x in &d[..4] {
        push_bits(&mut v, digit_code(*x, 'L'), 7);
    }
    v.extend([false, true, false, true, false]);
    for x in &d[4..8] {
        push_bits(&mut v, digit_code(*x, 'R'), 7);
    }
    v.extend([true, false, true]);
    v
}

/// Code 128: Muster als Breiten (Strich, Lücke, …; Summe 11), Wert 0..=105, danach Stopp.
const C128: [&str; 107] = [
    "212222", "222122", "222221", "121223", "121322", "131222", "122213", "122312", "132212", "221213", "221312", "231212", "112232", "122132", "122231", "113222", "123122", "123221", "223211", "221132", "221231", "213212", "223112", "312131", "311222", "321122", "321221", "312212", "322112", "322211", "212123", "212321", "232121", "111323", "131123", "131321", "112313", "132113", "132311", "211313", "231113", "231311", "112133", "112331", "132131", "113123", "113321", "133121", "313121", "211331", "231131", "213113", "213311", "213131", "311123", "311321", "331121", "312113", "312311", "332111", "314111", "221411", "431111", "111224", "111422", "121124", "121421", "141122", "141221", "112214", "112412", "122114", "122411", "142112", "142211", "241211", "221114", "413111", "241112", "134111", "111242", "121142", "121241", "114212", "124112", "124211", "411212", "421112", "421211", "212141", "214121", "412121", "111143", "111341", "131141", "114113", "114311", "411113", "411311", "113141", "114131", "311141", "411131", "211412", "211214", "211232", "2331112",
];

fn widths_to_modules(w: &str, v: &mut Vec<bool>) {
    let mut bar = true;
    for c in w.bytes() {
        for _ in 0..(c - b'0') {
            v.push(bar);
        }
        bar = !bar;
    }
}

/// Werte für Code 128 (Zeichensatz B mit Ziffernpaaren in C).
fn c128_values(s: &str) -> Result<Vec<u32>, String> {
    let b: Vec<u8> = s.bytes().collect();
    if b.is_empty() {
        return Err("Der Inhalt ist leer.".into());
    }
    if b.iter().any(|c| !(32..=126).contains(c)) {
        return Err("Es sind nur druckbare ASCII-Zeichen erlaubt.".into());
    }
    let mut vals = Vec::new();
    let mut i = 0;
    let digits_run = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    // Start: C, wenn mit mindestens 4 Ziffern (oder nur 2) begonnen wird
    let mut mode_c = false;
    let d0 = digits_run(0);
    if d0 >= 4 || (d0 == b.len() && d0 >= 2 && d0 % 2 == 0) {
        vals.push(105);
        mode_c = true;
    } else {
        vals.push(104);
    }
    while i < b.len() {
        if mode_c {
            let run = digits_run(i);
            if run >= 2 {
                vals.push(((b[i] - b'0') * 10 + (b[i + 1] - b'0')) as u32);
                i += 2;
            } else {
                vals.push(100); // Umschalten auf B
                mode_c = false;
            }
        } else {
            let run = digits_run(i);
            if run >= 4 || (run >= 2 && i + run == b.len() && run % 2 == 0) {
                vals.push(99); // Umschalten auf C
                mode_c = true;
            } else {
                vals.push((b[i] - 32) as u32);
                i += 1;
            }
        }
    }
    let mut sum = vals[0];
    for (k, v) in vals.iter().enumerate().skip(1) {
        sum += *v * k as u32;
    }
    vals.push(sum % 103);
    Ok(vals)
}

const C39: [(char, &str); 44] = [
    ('0', "nnnwwnwnn"), ('1', "wnnwnnnnw"), ('2', "nnwwnnnnw"), ('3', "wnwwnnnnn"), ('4', "nnnwwnnnw"), ('5', "wnnwwnnnn"), ('6', "nnwwwnnnn"), ('7', "nnnwnnwnw"), ('8', "wnnwnnwnn"), ('9', "nnwwnnwnn"),
    ('A', "wnnnnwnnw"), ('B', "nnwnnwnnw"), ('C', "wnwnnwnnn"), ('D', "nnnnwwnnw"), ('E', "wnnnwwnnn"), ('F', "nnwnwwnnn"), ('G', "nnnnnwwnw"), ('H', "wnnnnwwnn"), ('I', "nnwnnwwnn"), ('J', "nnnnwwwnn"),
    ('K', "wnnnnnnww"), ('L', "nnwnnnnww"), ('M', "wnwnnnnwn"), ('N', "nnnnwnnww"), ('O', "wnnnwnnwn"), ('P', "nnwnwnnwn"), ('Q', "nnnnnnwww"), ('R', "wnnnnnwwn"), ('S', "nnwnnnwwn"), ('T', "nnnnwnwwn"),
    ('U', "wwnnnnnnw"), ('V', "nwwnnnnnw"), ('W', "wwwnnnnnn"), ('X', "nwnnwnnnw"), ('Y', "wwnnwnnnn"), ('Z', "nwwnwnnnn"), ('-', "nwnnnnwnw"), ('.', "wwnnnnwnn"), (' ', "nwwnnnwnn"), ('*', "nwnnwnwnn"),
    ('$', "nwnwnwnnn"), ('/', "nwnwnnnwn"), ('+', "nwnnnwnwn"), ('%', "nnnwnwnwn"),
];

fn c39_modules(s: &str) -> Result<Vec<bool>, String> {
    let s = s.to_uppercase();
    if s.is_empty() {
        return Err("Der Inhalt ist leer.".into());
    }
    let mut v = Vec::new();
    let full = format!("*{s}*");
    for (k, ch) in full.chars().enumerate() {
        if ch == '*' && k != 0 && k != full.chars().count() - 1 {
            return Err("Das Zeichen * ist nicht erlaubt.".into());
        }
        let Some((_, pat)) = C39.iter().find(|(c, _)| *c == ch) else {
            return Err(format!("Das Zeichen „{ch}“ ist bei Code 39 nicht erlaubt."));
        };
        if k > 0 {
            v.push(false);
        }
        let mut bar = true;
        for e in pat.chars() {
            let n = if e == 'w' { 3 } else { 1 };
            for _ in 0..n {
                v.push(bar);
            }
            bar = !bar;
        }
    }
    Ok(v)
}

/// Kodiert `text` als Strichcode der Art `kind` (nicht QR).
pub fn encode(kind: CodeKind, text: &str) -> Result<Bars, String> {
    match kind {
        CodeKind::Qr => Err("Der QR-Code ist kein Strichcode.".into()),
        CodeKind::Ean13 => {
            let d = with_check(text, 13, false)?;
            Ok(Bars { modules: ean13_modules(&d), text: d.iter().map(|x| (b'0' + x) as char).collect() })
        }
        CodeKind::UpcA => {
            let d = with_check(text, 12, true)?;
            let mut e = vec![0u8];
            e.extend(&d);
            Ok(Bars { modules: ean13_modules(&e), text: d.iter().map(|x| (b'0' + x) as char).collect() })
        }
        CodeKind::Ean8 => {
            let d = with_check(text, 8, true)?;
            Ok(Bars { modules: ean8_modules(&d), text: d.iter().map(|x| (b'0' + x) as char).collect() })
        }
        CodeKind::Code128 => {
            let vals = c128_values(text)?;
            let mut v = Vec::new();
            for x in vals {
                widths_to_modules(C128[x as usize], &mut v);
            }
            widths_to_modules(C128[106], &mut v);
            Ok(Bars { modules: v, text: text.to_string() })
        }
        CodeKind::Code39 => Ok(Bars { modules: c39_modules(text)?, text: text.to_uppercase() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pruefziffern() {
        // bekannte Beispiele
        assert_eq!(check_digit(&[4, 0, 0, 6, 3, 8, 1, 3, 3, 3, 9, 3], false), 1);
        assert_eq!(check_digit(&[9, 6, 3, 8, 5, 0, 7], true), 4);
        assert_eq!(check_digit(&[0, 3, 6, 0, 0, 0, 2, 9, 1, 4, 5], true), 2);
    }

    #[test]
    fn ean13_aufbau_und_laenge() {
        let b = encode(CodeKind::Ean13, "4006381333931").unwrap();
        assert_eq!(b.modules.len(), 95);
        assert_eq!(b.text, "4006381333931");
        assert_eq!(&b.modules[..3], &[true, false, true]);
        assert_eq!(&b.modules[45..50], &[false, true, false, true, false]);
        assert_eq!(&b.modules[92..], &[true, false, true]);
        // ohne Prüfziffer wird ergänzt
        assert_eq!(encode(CodeKind::Ean13, "400638133393").unwrap(), b);
        // falsche Prüfziffer, falsche Länge, Buchstaben
        assert!(encode(CodeKind::Ean13, "4006381333932").is_err());
        assert!(encode(CodeKind::Ean13, "123").is_err());
        assert!(encode(CodeKind::Ean13, "40063813339a").is_err());
        // die erste Ziffer steckt nur in der Parität: erste Ziffern-Gruppe für 4 (LGLLGG): 0 → L-Code
        let d = digit_code(4, 'L');
        assert_eq!(d, 0b0100011);
        assert_eq!(digit_code(4, 'R'), 0b1011100);
        assert_eq!(digit_code(4, 'G'), 0b0011101);
    }

    #[test]
    fn ean8_upc_laengen() {
        let b = encode(CodeKind::Ean8, "96385074").unwrap();
        assert_eq!(b.modules.len(), 67);
        assert_eq!(encode(CodeKind::Ean8, "9638507").unwrap(), b);
        let u = encode(CodeKind::UpcA, "036000291452").unwrap();
        assert_eq!(u.modules.len(), 95);
        assert_eq!(u.text, "036000291452");
        assert_eq!(encode(CodeKind::UpcA, "03600029145").unwrap(), u);
        assert!(encode(CodeKind::UpcA, "036000291451").is_err());
    }

    #[test]
    fn code128_tabelle_und_pruefsumme() {
        for (i, p) in C128.iter().enumerate() {
            let sum: u32 = p.bytes().map(|c| (c - b'0') as u32).sum();
            assert_eq!(sum, if i == 106 { 13 } else { 11 }, "Muster {i}");
        }
        let mut seen: Vec<&str> = C128.to_vec();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 107);
        // „PJJ123C“ aus dem bekannten Beispiel (Wikipedia): Start B, Prüfsumme 879 mod 103 = 55
        let v = c128_values("PJJ123C").unwrap();
        assert_eq!(v[0], 104);
        assert_eq!(*v.last().unwrap(), 55);
        // Ziffern: Zeichensatz C
        let v = c128_values("123456").unwrap();
        assert_eq!(&v[..4], &[105, 12, 34, 56]);
        // Gesamtbreite: (Zeichen + Start + Prüf) * 11 + 13
        let b = encode(CodeKind::Code128, "Hallo").unwrap();
        assert_eq!(b.modules.len(), (5 + 2) * 11 + 13);
        assert!(encode(CodeKind::Code128, "ä").is_err() && encode(CodeKind::Code128, "").is_err());
        // gemischt
        let b = encode(CodeKind::Code128, "AB1234567890").unwrap();
        assert!(b.modules.len() > 100);
    }

    #[test]
    fn code39_muster() {
        for (c, p) in C39 {
            assert_eq!(p.len(), 9, "{c}");
            assert_eq!(p.chars().filter(|x| *x == 'w').count(), 3, "{c}");
        }
        let b = encode(CodeKind::Code39, "ab 1").unwrap();
        assert_eq!(b.text, "AB 1");
        // 6 Zeichen (mit * *) à 15 Module (3 breite à 3, 6 schmale à 1) + 5 Lücken
        assert_eq!(b.modules.len(), 6 * 15 + 5);
        assert!(encode(CodeKind::Code39, "a*b").is_err() && encode(CodeKind::Code39, "ä").is_err());
        assert!(encode(CodeKind::Qr, "x").is_err());
    }

    #[test]
    fn beispiele_sind_gueltig() {
        for k in CodeKind::ALL {
            if !k.is_qr() {
                assert!(encode(k, k.sample()).is_ok(), "{k:?}");
            }
            assert!(!k.hint().is_empty() && !k.label().is_empty());
        }
    }
}
