//! Gemeinsame Hilfen für Lesen und Schreiben von Word-Dateien: XML, Einheiten, Farben, Namenszuordnung.

use crate::ownwrite::props::*;
use std::collections::HashMap;
use std::sync::OnceLock;

/// XML-Namensräume der Wurzelelemente (alle Teile deklarieren dieselben).
pub const ROOT_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml" xmlns:w15="http://schemas.microsoft.com/office/word/2012/wordml" xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" mc:Ignorable="w14 w15""#;
pub const XML_HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
pub const MAX_PART: u64 = 64 << 20;
pub const MAX_TOTAL: u64 = 256 << 20;
pub const MAX_ENTRIES: usize = 20_000;
/// Größte Schachtelungstiefe (Tabellen in Tabellen, Textfelder, Fußnoten …) beim Lesen.
pub const MAX_DEPTH: usize = 24;

/// Maskiert Text für XML (Steuerzeichen außer Tabulator/Zeilenumbruch fallen weg).
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

/// Farbe als sechsstelliges Hex (ohne Alpha).
pub fn hex6(c: u32) -> String {
    format!("{:06X}", c & 0xFF_FFFF)
}

/// Punkt → Twips (1/20 pt).
pub fn tw(pt: f32) -> i64 {
    (pt as f64 * 20.0).round() as i64
}

/// Punkt → EMU (12700 je pt).
pub fn emu(pt: f32) -> i64 {
    (pt as f64 * 12700.0).round() as i64
}

/// Twips → Punkt.
pub fn pt_of_tw(v: f64) -> f32 {
    (v / 20.0) as f32
}

/// EMU → Punkt.
pub fn pt_of_emu(v: f64) -> f32 {
    (v / 12700.0) as f32
}

/// Sechsstellige Hexfarbe (oder „auto“) → `0xAARRGGBB`; 0 = automatisch/unbekannt.
pub fn color_from_hex(s: &str) -> u32 {
    let s = s.trim().trim_start_matches('#');
    if s.len() == 6 {
        if let Ok(c) = u32::from_str_radix(s, 16) {
            return 0xFF00_0000 | c;
        }
    }
    0
}

/// Farbe eines Farbnamens (VML und Hervorhebung) oder `#RRGGBB`.
pub fn named_color(n: &str) -> u32 {
    let n = n.trim();
    if let Some(h) = n.strip_prefix('#') {
        return color_from_hex(h);
    }
    let v = match n {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "green" | "lime" => 0x00FF00,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        "gray" | "grey" | "darkGray" => 0x808080,
        "silver" | "lightGray" => 0xC0C0C0,
        "darkBlue" | "navy" => 0x000080,
        "darkCyan" | "teal" => 0x008080,
        "darkGreen" => 0x008000,
        "darkMagenta" | "purple" => 0x800080,
        "darkRed" | "maroon" => 0x800000,
        "darkYellow" | "olive" => 0x808000,
        "orange" => 0xFFA500,
        _ => return 0,
    };
    0xFF00_0000 | v
}

/// Wahr, wenn der Wert eines Ein-/Aus-Attributs „an“ bedeutet (fehlender Wert = an).
pub fn truthy(v: Option<&str>) -> bool {
    !matches!(v, Some("0" | "false" | "off" | "none"))
}

// ---------------------------------------------------------------- Namenszuordnung Vorlagen

/// Absatzvorlagen: (Word-ID, Word-Name, unser Name).
const PARA_FIXED: &[(&str, &str, &str)] = &[
    ("Normal", "Normal", "Standard"),
    ("BodyText", "Body Text", "Textkörper"),
    ("BodyTextIndent", "Body Text Indent", "Textkörper Einzug"),
    ("BodyTextFirstIndent", "Body Text First Indent", "Textkörper Einrückung"),
    ("Heading", "Heading", "Überschrift"),
    ("Title", "Title", "Titel"),
    ("Subtitle", "Subtitle", "Untertitel"),
    ("Quote", "Quote", "Zitat"),
    ("Caption", "caption", "Beschriftung"),
    ("Header", "header", "Kopfzeile"),
    ("Footer", "footer", "Fußzeile"),
    ("HeaderandFooter", "Header and Footer", "Kopf- und Fußzeile"),
    ("FootnoteText", "footnote text", "Fußnote"),
    ("EndnoteText", "endnote text", "Endnote"),
    ("TOCHeading", "TOC Heading", "Inhaltsverzeichnis Überschrift"),
    ("ListParagraph", "List Paragraph", "Liste"),
    ("TableContents", "Table Contents", "Tabelleninhalt"),
    ("TableHeading", "Table Heading", "Tabellenüberschrift"),
    ("Closing", "Closing", "Grußformel"),
    ("Signature", "Signature", "Unterschrift"),
    ("PreformattedText", "Preformatted Text", "Vorformatierter Text"),
    ("HorizontalLine", "Horizontal Line", "Horizontale Linie"),
    ("IndexHeading", "index heading", "Stichwortverzeichnis Überschrift"),
    ("Index1", "index 1", "Stichwortverzeichnis 1"),
    ("Index", "Index", "Verzeichnis"),
    ("TableofFigures", "table of figures", "Abbildungsverzeichnis 1"),
    ("Bibliography", "Bibliography", "Literaturverzeichnis 1"),
    ("FrameContents", "Frame Contents", "Rahmeninhalt"),
    ("Marginalia", "Marginalia", "Marginalie"),
    ("EnvelopeAddress", "envelope address", "Empfänger"),
    ("EnvelopeReturn", "envelope return", "Absender"),
];

/// Nur beim Lesen: weitere Namen (ODT-Standard, deutsches Word) → unser Name; Schlüssel normalisiert.
const PARA_ALIAS: &[(&str, &str)] = &[
    ("textkörper", "Textkörper"),
    ("textkoerper", "Textkörper"),
    ("textkörpereinzug", "Textkörper Einzug"),
    ("textkörpererstzeileneinzug", "Textkörper Einrückung"),
    ("titel", "Titel"),
    ("untertitel", "Untertitel"),
    ("zitat", "Zitat"),
    ("beschriftung", "Beschriftung"),
    ("kopfzeile", "Kopfzeile"),
    ("fußzeile", "Fußzeile"),
    ("fusszeile", "Fußzeile"),
    ("fußnotentext", "Fußnote"),
    ("endnotentext", "Endnote"),
    ("listenabsatz", "Liste"),
    ("inhaltsverzeichnisüberschrift", "Inhaltsverzeichnis Überschrift"),
    ("verzeichnisüberschrift", "Inhaltsverzeichnis Überschrift"),
    ("contentsheading", "Inhaltsverzeichnis Überschrift"),
    ("illustration", "Abbildung"),
    ("table", "Tabelle"),
    ("drawing", "Zeichnung"),
    ("htmlpreformatted", "Vorformatierter Text"),
    ("htmlvorformatiert", "Vorformatierter Text"),
    ("standard", "Standard"),
    ("überschrift", "Überschrift"),
    ("grußformel", "Grußformel"),
    ("unterschrift", "Unterschrift"),
    ("tabelleninhalt", "Tabelleninhalt"),
    ("tabellenüberschrift", "Tabellenüberschrift"),
    ("rahmeninhalt", "Rahmeninhalt"),
    ("textbody", "Textkörper"),
    ("firstlineindent", "Textkörper Einrückung"),
    ("listcontents", "Liste"),
    ("list", "Liste"),
    ("quotations", "Zitat"),
    ("sender", "Absender"),
    ("addressee", "Empfänger"),
];

/// Zeichenvorlagen: (Word-ID, Word-Name, unser Name).
const CHAR_FIXED: &[(&str, &str, &str)] = &[
    ("Hyperlink", "Hyperlink", "Internetverknüpfung"),
    ("FollowedHyperlink", "FollowedHyperlink", "Besuchte Internetverknüpfung"),
    ("Emphasis", "Emphasis", "Betont"),
    ("Strong", "Strong", "Stark betont"),
    ("FootnoteReference", "footnote reference", "Fußnotenanker"),
    ("EndnoteReference", "endnote reference", "Endnotenanker"),
    ("PageNumber", "page number", "Seitennummer"),
    ("SourceText", "Source Text", "Quelltext"),
    ("LineNumber", "line number", "Zeilennummerierung"),
    ("QuoteChar", "Quote Char", "Zitat"),
    ("FootnoteCharacters", "Footnote Characters", "Fußnotenzeichen"),
    ("EndnoteCharacters", "Endnote Characters", "Endnotenzeichen"),
    ("NumberingSymbols", "Numbering Symbols", "Nummerierungszeichen"),
    ("BulletSymbols", "Bullet Symbols", "Aufzählungszeichen"),
    ("Example", "Example", "Beispiel"),
    ("DropCaps", "Drop Caps", "Initialen"),
];

const CHAR_ALIAS: &[(&str, &str)] = &[
    ("internetlink", "Internetverknüpfung"),
    ("visitedinternetlink", "Besuchte Internetverknüpfung"),
    ("besuchterlink", "Besuchte Internetverknüpfung"),
    ("betont", "Betont"),
    ("fett", "Stark betont"),
    ("htmlcode", "Quelltext"),
    ("htmlsample", "Beispiel"),
    ("htmlkeyboard", "Tastatureingabe"),
    ("htmlvariable", "Variable"),
    ("htmldefinition", "Definition"),
    ("htmlcite", "Zitat"),
    ("seitenzahl", "Seitennummer"),
    ("fußnotenzeichen", "Fußnotenanker"),
    ("endnotenzeichen", "Endnotenanker"),
    ("indexlink", "Verzeichnissprung"),
    ("placeholder", "Platzhalter"),
];

fn norm(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, ' ' | '-' | '_' | '\u{AD}')).flat_map(|c| c.to_lowercase()).collect()
}

fn para_pairs() -> Vec<(String, String, String)> {
    let mut v: Vec<(String, String, String)> = PARA_FIXED.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect();
    for i in 1..=9 {
        v.push((format!("Heading{i}"), format!("heading {i}"), format!("Überschrift {i}")));
        v.push((format!("TOC{i}"), format!("toc {i}"), format!("Inhaltsverzeichnis {i}")));
    }
    v
}

fn para_map() -> &'static HashMap<String, String> {
    static M: OnceLock<HashMap<String, String>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = HashMap::new();
        for (id, name, ours) in para_pairs() {
            m.insert(norm(&id), ours.clone());
            m.insert(norm(&name), ours.clone());
        }
        for i in 1..=9 {
            m.insert(norm(&format!("Contents {i}")), format!("Inhaltsverzeichnis {i}"));
            m.insert(norm(&format!("Überschrift {i}")), format!("Überschrift {i}"));
            m.insert(norm(&format!("Verzeichnis {i}")), format!("Inhaltsverzeichnis {i}"));
        }
        for (k, v) in PARA_ALIAS {
            m.insert(norm(k), v.to_string());
        }
        m
    })
}

fn char_map() -> &'static HashMap<String, String> {
    static M: OnceLock<HashMap<String, String>> = OnceLock::new();
    M.get_or_init(|| {
        let mut m = HashMap::new();
        for (id, name, ours) in CHAR_FIXED {
            m.insert(norm(id), ours.to_string());
            m.insert(norm(name), ours.to_string());
        }
        for (k, v) in CHAR_ALIAS {
            m.insert(norm(k), v.to_string());
        }
        m
    })
}

/// Unser Absatzvorlagenname zu einer Word-Vorlage (ID oder Name), falls es eine Entsprechung gibt.
pub fn para_from_word(id: &str, name: &str) -> Option<String> {
    let m = para_map();
    m.get(&norm(id)).or_else(|| m.get(&norm(name))).cloned()
}

/// Unser Zeichenvorlagenname zu einer Word-Vorlage, falls es eine Entsprechung gibt.
pub fn char_from_word(id: &str, name: &str) -> Option<String> {
    let m = char_map();
    m.get(&norm(id)).or_else(|| m.get(&norm(name))).cloned()
}

/// Word-ID und -Name einer unserer Absatzvorlagen, falls es ein Word-Gegenstück gibt.
pub fn para_to_word(ours: &str) -> Option<(String, String)> {
    para_pairs().into_iter().find(|(_, _, o)| o == ours).map(|(a, b, _)| (a, b))
}

/// Word-ID und -Name einer unserer Zeichenvorlagen, falls es ein Word-Gegenstück gibt.
pub fn char_to_word(ours: &str) -> Option<(String, String)> {
    CHAR_FIXED.iter().find(|(_, _, o)| *o == ours).map(|(a, b, _)| (a.to_string(), b.to_string()))
}

/// Gültige Vorlagen-ID aus einem beliebigen Namen (nur ASCII-Buchstaben und Ziffern).
pub fn ascii_id(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        match c {
            'ä' => s.push_str("ae"),
            'ö' => s.push_str("oe"),
            'ü' => s.push_str("ue"),
            'Ä' => s.push_str("Ae"),
            'Ö' => s.push_str("Oe"),
            'Ü' => s.push_str("Ue"),
            'ß' => s.push_str("ss"),
            c if c.is_ascii_alphanumeric() => s.push(c),
            _ => {}
        }
    }
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, 'S');
    }
    s
}

/// Gültiger Textmarkenname (Buchstaben, Ziffern, Unterstrich; beginnt mit Buchstabe oder Unterstrich; höchstens 40 Zeichen).
pub fn bookmark_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        s.insert(0, '_');
    }
    s.chars().take(40).collect()
}

// ---------------------------------------------------------------- Zahlenformate, Felder

/// Zählweise → Word-`numFmt`.
pub fn num_fmt_word(k: &NumKind) -> &'static str {
    match k {
        NumKind::None => "none",
        NumKind::Bullet(_) => "bullet",
        NumKind::Arabic => "decimal",
        NumKind::AlphaUpper => "upperLetter",
        NumKind::AlphaLower => "lowerLetter",
        NumKind::RomanUpper => "upperRoman",
        NumKind::RomanLower => "lowerRoman",
    }
}

/// Word-`numFmt` → Zählweise (das Aufzählungszeichen setzt der Aufrufer).
pub fn num_fmt_from_word(f: &str) -> NumKind {
    match f {
        "none" => NumKind::None,
        "bullet" => NumKind::Bullet('•'),
        "upperLetter" => NumKind::AlphaUpper,
        "lowerLetter" => NumKind::AlphaLower,
        "upperRoman" => NumKind::RomanUpper,
        "lowerRoman" => NumKind::RomanLower,
        _ => NumKind::Arabic,
    }
}

/// Aufzählungszeichen aus Symbolschriften (Private-Use-Zeichen) in echtes Unicode übersetzen.
pub fn bullet_char(s: &str) -> char {
    let c = s.chars().next().unwrap_or('•');
    match c {
        '\u{F0B7}' | '\u{2022}' => '•',
        '\u{F0A7}' | '\u{25AA}' => '▪',
        '\u{F076}' => '❖',
        '\u{F0D8}' => '➢',
        '\u{F0FC}' => '✓',
        '\u{F0A8}' => '◦',
        '\u{F0E0}' => '→',
        'o' => '◦',
        '\u{F06E}' => '■',
        '\u{F06C}' => '●',
        c if (0xF000..=0xF0FF).contains(&(c as u32)) => '•',
        c => c,
    }
}

/// Unser Datums-/Zeitformat („TT.MM.JJJJ“, „HH:MM“) → Word-Bildformat („dd.MM.yyyy“, „HH:mm“).
pub fn fmt_to_word(f: &str, time: bool) -> String {
    let cs: Vec<char> = f.chars().collect();
    let mut o = String::new();
    let mut i = 0;
    let mut prev: char = ' ';
    while i < cs.len() {
        let c = cs[i];
        let mut n = 1;
        while i + n < cs.len() && cs[i + n] == c {
            n += 1;
        }
        let rep = |s: &str, k: usize| s.repeat(k.min(4));
        match c {
            'T' => o.push_str(&rep("d", n)),
            'J' => o.push_str(if n >= 3 { "yyyy" } else { "yy" }),
            'M' => {
                if time || prev == ':' {
                    o.push_str(&rep("m", n))
                } else {
                    o.push_str(&rep("M", n))
                }
            }
            'S' => o.push_str(&rep("s", n)),
            'N' => o.push_str(if n >= 3 { "dddd" } else { "ddd" }),
            c => {
                for _ in 0..n {
                    o.push(c);
                }
            }
        }
        prev = c;
        i += n;
    }
    o
}

/// Word-Bildformat → unser Format (Gegenstück zu [`fmt_to_word`]).
pub fn fmt_from_word(f: &str) -> String {
    let cs: Vec<char> = f.chars().collect();
    let mut o = String::new();
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let mut n = 1;
        while i + n < cs.len() && cs[i + n] == c {
            n += 1;
        }
        let rep = |s: &str, k: usize| s.repeat(k.min(4));
        match c {
            'd' if n >= 4 => o.push_str("NNN"),
            'd' if n == 3 => o.push_str("NN"),
            'd' => o.push_str(&rep("T", n)),
            'y' | 'Y' => o.push_str(if n >= 3 { "JJJJ" } else { "JJ" }),
            'm' | 'M' => o.push_str(&rep("M", n)),
            's' => o.push_str(&rep("S", n)),
            'h' | 'H' => o.push_str(&rep("H", n)),
            c => {
                for _ in 0..n {
                    o.push(c);
                }
            }
        }
        i += n;
    }
    o
}

/// Teilt einen Feldbefehl in Wörter; Anführungszeichen fassen zusammen (ohne die Zeichen selbst).
pub fn instr_words(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    let mut had = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' | '\u{201C}' | '\u{201D}' => {
                q = !q;
                had = true;
            }
            '\\' if q => {
                if it.peek() == Some(&'"') {
                    cur.push('"');
                    it.next();
                } else {
                    cur.push(c);
                }
            }
            c if c.is_whitespace() && !q => {
                if !cur.is_empty() || had {
                    v.push(std::mem::take(&mut cur));
                    had = false;
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() || had {
        v.push(cur);
    }
    v
}

// ---------------------------------------------------------------- Tabellenformeln

/// Unsere Tabellenformel („=sum(<A1:B2>)“, „=<C3>*1,19“) → Word („SUM(A1:B2)“, „C3*1.19“).
pub fn formula_to_word(f: &str) -> String {
    let mut o = String::new();
    let mut ident = String::new();
    let mut it = f.trim().trim_start_matches('=').chars();
    while let Some(c) = it.next() {
        if c.is_alphabetic() {
            ident.push(c);
            continue;
        }
        o.push_str(&ident.to_uppercase());
        ident.clear();
        match c {
            '<' => {
                for d in it.by_ref() {
                    if d == '>' {
                        break;
                    }
                    o.push(d.to_ascii_uppercase());
                }
            }
            ';' | '|' => o.push(','),
            ',' => o.push('.'),
            c => o.push(c),
        }
    }
    o.push_str(&ident.to_uppercase());
    o
}

/// Word-Tabellenformel („SUM(ABOVE)“, „A1*1,19“) → unsere Schreibweise; `ABOVE` usw. bleiben als Marken
/// `\u{1}ABOVE\u{1}` stehen (sie werden erst gesetzt, wenn die Tabellengröße bekannt ist).
pub fn formula_from_word(f: &str) -> String {
    let f = f.trim().trim_start_matches('=').trim();
    let german = f.contains(';');
    let cs: Vec<char> = f.chars().collect();
    let mut o = String::from("=");
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if c.is_ascii_alphabetic() {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            let w: String = cs[st..i].iter().collect();
            let up = w.to_ascii_uppercase();
            let letters = w.chars().take_while(|c| c.is_ascii_alphabetic()).count();
            let is_cell = (1..=2).contains(&letters) && letters < w.len() && w[letters..].chars().all(|c| c.is_ascii_digit()) && !(i < cs.len() && cs[i] == '(');
            if matches!(up.as_str(), "ABOVE" | "BELOW" | "LEFT" | "RIGHT") {
                o.push_str(&format!("<\u{1}{up}\u{1}>"));
            } else if is_cell {
                if i < cs.len() && cs[i] == ':' {
                    let mut j = i + 1;
                    while j < cs.len() && cs[j].is_ascii_alphanumeric() {
                        j += 1;
                    }
                    let w2: String = cs[i + 1..j].iter().collect();
                    o.push_str(&format!("<{up}:{}>", w2.to_ascii_uppercase()));
                    i = j;
                } else {
                    o.push_str(&format!("<{up}>"));
                }
            } else {
                o.push_str(&w.to_ascii_lowercase());
            }
            continue;
        }
        match c {
            ',' if german => o.push(','),
            ',' => o.push(';'),
            '.' if !german => o.push(','),
            c => o.push(c),
        }
        i += 1;
    }
    o
}

/// Bild-Erweiterung aus dem Dateinamen (klein, höchstens vier Zeichen; sonst „png“).
pub fn ext_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, e)) if !e.is_empty() && e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()) => e.to_ascii_lowercase(),
        _ => "png".into(),
    }
}

// ---------------------------------------------------------------- Flächen (Fill) ↔ Word

use crate::ownwrite::fill::{Fill, FillKind, GradKind, HatchKind};

/// `w:shd` (Muster, Vorder- und Hintergrundfarbe) → Fläche; `None` bei einfarbig/ohne Muster.
pub fn shd_to_fill(val: &str, color: &str, fill: &str) -> Option<Fill> {
    let fg = if color == "auto" || color.is_empty() { 0xFF000000 } else { color_from_hex(color) | 0xFF000000 };
    let bg = if fill == "auto" || fill.is_empty() { 0 } else { color_from_hex(fill) | 0xFF000000 };
    let hatch = |kind: HatchKind, angle: f32| Fill { kind: FillKind::Hatch, color: fg, color2: bg, hatch: kind, angle, hatch_gap: 3.0, ..Fill::default() };
    let pct = |n: u32| {
        let idx = if n <= 7 { 0 } else if n <= 15 { 1 } else if n <= 37 { 2 } else { 3 };
        Fill { kind: FillKind::Pattern, color: fg, color2: bg, pattern: crate::ownwrite::fill::PATTERNS[idx].1, ..Fill::default() }
    };
    match val {
        "" | "clear" | "solid" | "nil" => None,
        "horzStripe" | "thinHorzStripe" => Some(hatch(HatchKind::Single, 0.0)),
        "vertStripe" | "thinVertStripe" => Some(hatch(HatchKind::Single, 90.0)),
        "diagStripe" | "thinDiagStripe" => Some(hatch(HatchKind::Single, 135.0)),
        "reverseDiagStripe" | "thinReverseDiagStripe" => Some(hatch(HatchKind::Single, 45.0)),
        "horzCross" | "thinHorzCross" => Some(hatch(HatchKind::Double, 0.0)),
        "diagCross" | "thinDiagCross" => Some(hatch(HatchKind::Double, 45.0)),
        v => v.strip_prefix("pct").and_then(|n| n.parse::<u32>().ok()).map(pct),
    }
}

/// Fläche → Werte für `w:shd` (Muster, Vordergrund, Hintergrund) – nur so weit Word es kennt, sonst ungefähre Farbe.
pub fn fill_to_shd(f: &Fill) -> (&'static str, String, String) {
    let col = |c: u32| if c >> 24 == 0 { "auto".to_string() } else { hex6(c) };
    match f.kind {
        FillKind::Pattern => {
            let on = f.pattern.count_ones();
            let v = if on <= 4 { "pct5" } else if on <= 10 { "pct10" } else if on <= 20 { "pct25" } else { "pct50" };
            (v, col(f.color), col(f.color2))
        }
        FillKind::Hatch => {
            let a = f.angle.rem_euclid(180.0);
            let v = match f.hatch {
                HatchKind::Single => {
                    if a < 22.5 || a >= 157.5 { "thinHorzStripe" } else if (67.5..112.5).contains(&a) { "thinVertStripe" } else if a < 90.0 { "thinReverseDiagStripe" } else { "thinDiagStripe" }
                }
                HatchKind::Double => {
                    if a < 22.5 || a >= 157.5 || (67.5..112.5).contains(&a) { "thinHorzCross" } else { "thinDiagCross" }
                }
                HatchKind::Triple => "thinDiagCross",
            };
            (v, col(f.color), col(f.color2))
        }
        _ => ("clear", "auto".to_string(), col(f.approx())),
    }
}

/// DrawingML-Füllung (`a:solidFill`, `a:gradFill`, `a:pattFill`) für eine Fläche; Bilder werden zur ungefähren Farbe.
pub fn fill_dml(f: &Fill, extra_alpha: u8) -> String {
    let clr = |c: u32, alpha: u32| {
        let a = ((c >> 24) * alpha / 255).min(255);
        if a >= 255 {
            format!(r#"<a:srgbClr val="{}"/>"#, hex6(c))
        } else {
            format!(r#"<a:srgbClr val="{}"><a:alpha val="{}"/></a:srgbClr>"#, hex6(c), a * 100000 / 255)
        }
    };
    let ea = extra_alpha as u32;
    match f.kind {
        FillKind::Gradient => {
            let a0 = f.alpha_at(0.0) * ea / 255;
            let a1 = f.alpha_at(1.0) * ea / 255;
            let c0 = (f.color & 0x00FF_FFFF) | (a0.min(255) << 24);
            let c1 = (f.color2 & 0x00FF_FFFF) | (a1.min(255) << 24);
            let stops = match f.grad {
                GradKind::Axial => format!(r#"<a:gs pos="0">{}</a:gs><a:gs pos="50000">{}</a:gs><a:gs pos="100000">{}</a:gs>"#, clr(c0, 255), clr(c1, 255), clr(c0, 255)),
                GradKind::Linear => format!(r#"<a:gs pos="0">{}</a:gs><a:gs pos="100000">{}</a:gs>"#, clr(c0, 255), clr(c1, 255)),
                // „von“ = Rand, „nach“ = Mitte: in DrawingML läuft pos 0 von der Mitte nach außen
                _ => format!(r#"<a:gs pos="0">{}</a:gs><a:gs pos="100000">{}</a:gs>"#, clr(c1, 255), clr(c0, 255)),
            };
            let geo = match f.grad {
                GradKind::Linear | GradKind::Axial => {
                    // 0° = nach unten (DrawingML: 90° = nach unten, im Uhrzeigersinn)
                    let ang = ((f.angle + 90.0).rem_euclid(360.0) * 60000.0).round() as i64;
                    format!(r#"<a:lin ang="{ang}" scaled="0"/>"#)
                }
                g => {
                    let path = if g == GradKind::Square { "rect" } else { "circle" };
                    let (cx, cy) = ((f.cx.clamp(0.0, 100.0) * 1000.0) as i64, (f.cy.clamp(0.0, 100.0) * 1000.0) as i64);
                    format!(r#"<a:path path="{path}"><a:fillToRect l="{cx}" t="{cy}" r="{}" b="{}"/></a:path>"#, 100000 - cx, 100000 - cy)
                }
            };
            format!(r#"<a:gradFill rotWithShape="1"><a:gsLst>{stops}</a:gsLst>{geo}</a:gradFill>"#)
        }
        FillKind::Pattern | FillKind::Hatch => {
            let (v, fg, bg) = fill_to_shd(f);
            let prst = match v {
                "pct5" => "pct5",
                "pct10" => "pct10",
                "pct25" => "pct25",
                "thinHorzStripe" => "narHorz",
                "thinVertStripe" => "narVert",
                "thinReverseDiagStripe" => "ltUpDiag",
                "thinDiagStripe" => "ltDnDiag",
                "thinHorzCross" => "smGrid",
                "thinDiagCross" => "smCheck",
                _ => "pct50",
            };
            let fgc = if fg == "auto" { "000000".to_string() } else { fg };
            let bgc = if bg == "auto" { "FFFFFF".to_string() } else { bg };
            format!(r#"<a:pattFill prst="{prst}"><a:fgClr><a:srgbClr val="{fgc}"/></a:fgClr><a:bgClr><a:srgbClr val="{bgc}"/></a:bgClr></a:pattFill>"#)
        }
        _ => format!("<a:solidFill>{}</a:solidFill>", clr(f.approx(), ea)),
    }
}
