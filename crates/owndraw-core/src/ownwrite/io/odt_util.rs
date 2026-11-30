//! Hilfen für ODT: Längen, Farben, Namenskodierung (`_20_`), XML-Maskierung, Namenstabellen ODT-Standard ↔ OwnDraw,
//! Datums-/Zeitformate und eine kleine MathML-Umwandlung.

use crate::ownwrite::props::NumKind;

/// Attribut `od:ow-fill` für eine erweiterte Fläche (leer, wenn keine gesetzt ist).
pub fn fill_attr(f: &crate::ownwrite::fill::Fill) -> String {
    if f.is_set() {
        format!(" od:ow-fill=\"{}\"", esc(&serde_json::to_string(f).unwrap_or_default()))
    } else {
        String::new()
    }
}

/// Erweiterte Fläche aus dem Wert von `od:ow-fill`.
pub fn fill_from(j: Option<&str>) -> crate::ownwrite::fill::Fill {
    j.and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default()
}

/// 1 cm in pt (wie im Modell).
pub const CM: f32 = 28.3465;

/// Maskiert Text für XML (Inhalt und Attributwerte); ungültige Steuerzeichen entfallen.
pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\n' => o.push_str("&#10;"),
            '\r' => o.push_str("&#13;"),
            '\t' => o.push_str("&#9;"),
            c if (c as u32) < 0x20 => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => o.push(c),
        }
    }
    o
}

/// Zahl mit höchstens `dec` Nachkommastellen ohne überflüssige Nullen.
pub fn num(v: f32, dec: usize) -> String {
    if !v.is_finite() {
        return "0".into();
    }
    let mut s = format!("{:.*}", dec, v);
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// Länge in cm mit vier Nachkommastellen.
pub fn cm(pt: f32) -> String {
    format!("{}cm", num(pt / CM, 4))
}

/// Länge in pt.
pub fn pts(v: f32) -> String {
    format!("{}pt", num(v, 3))
}

/// Farbe als `#rrggbb`.
pub fn hex(c: u32) -> String {
    format!("#{:06x}", c & 0xFF_FFFF)
}

/// Farbe `#rgb`/`#rrggbb`/`transparent` → `0xAARRGGBB` (`transparent` = 0).
pub fn color(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Some(0);
    }
    let h = s.strip_prefix('#')?;
    match h.len() {
        3 => {
            let v = u32::from_str_radix(h, 16).ok()?;
            Some(0xFF00_0000 | (((v >> 8) & 15) * 17) << 16 | (((v >> 4) & 15) * 17) << 8 | (v & 15) * 17)
        }
        6 => Some(0xFF00_0000 | u32::from_str_radix(h, 16).ok()?),
        _ => None,
    }
}

/// Länge mit Einheit (cm, mm, in, pt, pc, px) in pt; Prozent und relative Einheiten ergeben `None`.
pub fn len_pt(s: &str) -> Option<f32> {
    let s = s.trim();
    let i = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(s.len());
    let v: f32 = s[..i].parse().ok()?;
    if !v.is_finite() {
        return None;
    }
    let k = match s[i..].trim() {
        "cm" => CM,
        "mm" => CM / 10.0,
        "in" => 72.0,
        "pc" => 12.0,
        "px" => 0.75,
        "pt" | "" => 1.0,
        _ => return None,
    };
    Some(v * k)
}

/// Zeit aus der Datei in unsere Form („JJJJ-MM-TTTHH:MM“ statt mit „:00“ Sekunden).
pub fn iso_in(s: &str) -> String {
    let s = s.trim();
    if s.len() == 19 && s.ends_with(":00") && s.contains('T') {
        s[..16].to_string()
    } else {
        s.to_string()
    }
}

/// Prozentwert („115%“ → 115.0).
pub fn pct(s: &str) -> Option<f32> {
    let v: f32 = s.trim().strip_suffix('%')?.trim().parse().ok()?;
    v.is_finite().then_some(v)
}

/// Kodiert einen Vorlagennamen als gültigen XML-Namen (`Text body` → `Text_20_body`).
pub fn enc_name(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 4);
    for (i, c) in s.chars().enumerate() {
        let ok = c.is_ascii_alphanumeric() || (!c.is_ascii() && c.is_alphabetic()) || (c == '-' && i > 0);
        if ok && !(i == 0 && c.is_ascii_digit()) {
            o.push(c);
        } else {
            o.push_str(&format!("_{:x}_", c as u32));
        }
    }
    if o.is_empty() {
        o.push_str("_5f_");
    }
    o
}

/// Dekodiert `_xx_`-Folgen (`Text_20_body` → `Text body`).
pub fn dec_name(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut o = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == '_' {
            let mut j = i + 1;
            while j < b.len() && j - i - 1 < 6 && b[j].is_ascii_hexdigit() {
                j += 1;
            }
            if j < b.len() && b[j] == '_' && j - i - 1 >= 2 {
                let h: String = b[i + 1..j].iter().collect();
                if let Some(c) = u32::from_str_radix(&h, 16).ok().and_then(char::from_u32) {
                    o.push(c);
                    i = j + 1;
                    continue;
                }
            }
        }
        o.push(b[i]);
        i += 1;
    }
    o
}

/// Familie einer Vorlage für die Namenstabellen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Fam {
    Para,
    Char,
    Page,
    List,
    Frame,
}

const PARA: &[(&str, &str)] = &[
    ("Standard", "Standard"),
    ("Text body", "Textkörper"),
    ("First line indent", "Textkörper Einrückung"),
    ("Text body indent", "Textkörper Einzug"),
    ("Hanging indent", "Hängender Einzug"),
    ("Salutation", "Grußformel"),
    ("Signature", "Unterschrift"),
    ("Marginalia", "Marginalie"),
    ("Heading", "Überschrift"),
    ("Title", "Titel"),
    ("Subtitle", "Untertitel"),
    ("Quotations", "Zitat"),
    ("Preformatted Text", "Vorformatierter Text"),
    ("Horizontal Line", "Horizontale Linie"),
    ("List", "Liste"),
    ("Header and Footer", "Kopf- und Fußzeile"),
    ("Header", "Kopfzeile"),
    ("Footer", "Fußzeile"),
    ("Footnote", "Fußnote"),
    ("Endnote", "Endnote"),
    ("Caption", "Beschriftung"),
    ("Illustration", "Abbildung"),
    ("Table", "Tabelle"),
    ("Drawing", "Zeichnung"),
    ("Text", "Text"),
    ("Table Contents", "Tabelleninhalt"),
    ("Table Heading", "Tabellenüberschrift"),
    ("Frame contents", "Rahmeninhalt"),
    ("Sender", "Absender"),
    ("Addressee", "Empfänger"),
    ("Index", "Verzeichnis"),
    ("Contents Heading", "Inhaltsverzeichnis Überschrift"),
    ("Index Heading", "Stichwortverzeichnis Überschrift"),
    ("Index 1", "Stichwortverzeichnis 1"),
    ("Index Separator", "Stichwortverzeichnis Trenner"),
    ("Illustration Index Heading", "Abbildungsverzeichnis Überschrift"),
    ("Illustration Index 1", "Abbildungsverzeichnis 1"),
    ("Table Index Heading", "Tabellenverzeichnis Überschrift"),
    ("Table Index 1", "Tabellenverzeichnis 1"),
    ("Bibliography Heading", "Literaturverzeichnis Überschrift"),
    ("Bibliography 1", "Literaturverzeichnis 1"),
    ("User Index Heading", "Benutzerverzeichnis Überschrift"),
    ("User Index 1", "Benutzerverzeichnis 1"),
];
const PARA_IN: &[(&str, &str)] = &[("Default Paragraph Style", "Standard"), ("List Bullet", "Liste"), ("List Number", "Liste")];

const CHAR: &[(&str, &str)] = &[
    ("Emphasis", "Betont"),
    ("Strong Emphasis", "Stark betont"),
    ("Quotation", "Zitat"),
    ("Source Text", "Quelltext"),
    ("Example", "Beispiel"),
    ("Teletype", "Tastatureingabe"),
    ("Variable", "Variable"),
    ("Definition", "Definition"),
    ("Internet link", "Internetverknüpfung"),
    ("Visited Internet Link", "Besuchte Internetverknüpfung"),
    ("Footnote Symbol", "Fußnotenzeichen"),
    ("Footnote anchor", "Fußnotenanker"),
    ("Endnote Symbol", "Endnotenzeichen"),
    ("Endnote anchor", "Endnotenanker"),
    ("Page Number", "Seitennummer"),
    ("Numbering Symbols", "Nummerierungszeichen"),
    ("Bullet Symbols", "Aufzählungszeichen"),
    ("Line numbering", "Zeilennummerierung"),
    ("Placeholder", "Platzhalter"),
    ("Main index entry", "Stichwortverzeichnis Haupteintrag"),
    ("Index Link", "Verzeichnissprung"),
    ("Drop Caps", "Initialen"),
];
const CHAR_IN: &[(&str, &str)] = &[("Default Paragraph Font", ""), ("Default Paragraph Style", "")];

const PAGE: &[(&str, &str)] = &[
    ("Standard", "Standard"),
    ("First Page", "Erste Seite"),
    ("Left Page", "Linke Seite"),
    ("Right Page", "Rechte Seite"),
    ("Landscape", "Querformat"),
    ("Envelope", "Umschlag"),
    ("Index", "Verzeichnis"),
    ("Footnote", "Fußnote"),
    ("Endnote", "Endnote"),
    ("HTML", "HTML"),
];

const LIST: &[(&str, &str)] = &[
    ("Numbering 123", "Nummerierung 123"),
    ("Numbering ABC", "Nummerierung ABC"),
    ("Numbering abc", "Nummerierung abc"),
    ("Numbering IVX", "Nummerierung IVX"),
    ("Numbering ivx", "Nummerierung ivx"),
    ("List 1", "Aufzählung •"),
    ("List 2", "Aufzählung –"),
    ("List 3", "Aufzählung ▪"),
    ("List 4", "Aufzählung →"),
];

const FRAME: &[(&str, &str)] = &[("Frame", "Rahmen"), ("Graphics", "Bild"), ("OLE", "OLE"), ("Formula", "Formel"), ("Marginalia", "Marginalie"), ("Watermark", "Wasserzeichen"), ("Labels", "Etiketten")];

fn table(f: Fam) -> (&'static [(&'static str, &'static str)], &'static [(&'static str, &'static str)]) {
    match f {
        Fam::Para => (PARA, PARA_IN),
        Fam::Char => (CHAR, CHAR_IN),
        Fam::Page => (PAGE, &[]),
        Fam::List => (LIST, &[]),
        Fam::Frame => (FRAME, &[]),
    }
}

/// Bildet einen (dekodierten) ODT-Standardnamen auf unseren deutschen Vorlagennamen ab (`None` = unbekannt).
/// „Heading 3“ → „Überschrift 3“, „Contents 2“ → „Inhaltsverzeichnis 2“ (nur Absatzvorlagen).
pub fn std_to_de(f: Fam, english: &str) -> Option<String> {
    let (t, tin) = table(f);
    for (en, de) in t.iter().chain(tin.iter()) {
        if en.eq_ignore_ascii_case(english) {
            return Some((*de).to_string());
        }
    }
    if f == Fam::Para {
        for (pre, de) in [("Heading ", "Überschrift "), ("Contents ", "Inhaltsverzeichnis ")] {
            if let Some(n) = english.strip_prefix(pre).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=10).contains(n)) {
                return Some(format!("{de}{n}"));
            }
        }
    }
    None
}

/// Umkehrung von [`std_to_de`]: deutscher Vorlagenname → englischer ODT-Standardname (dekodiert).
pub fn de_to_std(f: Fam, german: &str) -> Option<String> {
    let (t, _) = table(f);
    for (en, de) in t {
        if *de == german {
            return Some((*en).to_string());
        }
    }
    if f == Fam::Para {
        for (pre, de) in [("Heading ", "Überschrift "), ("Contents ", "Inhaltsverzeichnis ")] {
            if let Some(n) = german.strip_prefix(de).and_then(|n| n.parse::<u8>().ok()).filter(|n| (1..=10).contains(n)) {
                return Some(format!("{pre}{n}"));
            }
        }
    }
    None
}

/// Zählweise ↔ ODF-Formatzeichen (`style:num-format`).
pub fn num_format(k: &NumKind) -> &'static str {
    match k {
        NumKind::None => "",
        NumKind::Bullet(_) => "",
        NumKind::Arabic => "1",
        NumKind::AlphaUpper => "A",
        NumKind::AlphaLower => "a",
        NumKind::RomanUpper => "I",
        NumKind::RomanLower => "i",
    }
}

/// ODF-Formatzeichen → Zählweise (unbekannte Formate = arabisch, leer = ohne Nummer).
pub fn parse_num_format(s: &str) -> NumKind {
    match s.trim() {
        "" => NumKind::None,
        "A" => NumKind::AlphaUpper,
        "a" => NumKind::AlphaLower,
        "I" => NumKind::RomanUpper,
        "i" => NumKind::RomanLower,
        _ => NumKind::Arabic,
    }
}

// ---------------------------------------------------------------- Datum und Uhrzeit

/// Teile eines Formattexts („TT.MM.JJJJ“): (Zeichen, Anzahl) oder Text.
#[derive(Debug, PartialEq)]
pub enum FmtPart {
    Year(bool),
    Month(u8),
    Day(bool),
    Weekday(bool),
    Hour(bool),
    Minute(bool),
    Second(bool),
    AmPm,
    Text(String),
}

/// Zerlegt ein Format wie „TT.MM.JJJJ“ oder „HH:MM:SS“; `time` entscheidet, ob „MM“ Minuten sind.
pub fn fmt_parts(fmt: &str, time: bool) -> Vec<FmtPart> {
    let c: Vec<char> = fmt.chars().collect();
    let mut out: Vec<FmtPart> = Vec::new();
    let mut i = 0;
    let run = |i: usize, ch: char| c[i..].iter().take_while(|x| **x == ch).count();
    let push_text = |out: &mut Vec<FmtPart>, ch: char| match out.last_mut() {
        Some(FmtPart::Text(t)) => t.push(ch),
        _ => out.push(FmtPart::Text(ch.to_string())),
    };
    while i < c.len() {
        let ch = c[i];
        let n = run(i, ch);
        match ch {
            'J' | 'Y' | 'y' | 'j' => {
                out.push(FmtPart::Year(n >= 3));
                i += n;
            }
            'T' | 'D' | 'd' | 't' => {
                out.push(FmtPart::Day(n >= 2));
                i += n;
            }
            'N' => {
                out.push(FmtPart::Weekday(n >= 4));
                i += n;
            }
            'W' => {
                out.push(FmtPart::Weekday(n >= 4));
                i += n;
            }
            'M' | 'm' if !time => {
                out.push(FmtPart::Month(n.min(4) as u8));
                i += n;
            }
            'M' | 'm' => {
                out.push(FmtPart::Minute(n >= 2));
                i += n;
            }
            'H' | 'h' => {
                out.push(FmtPart::Hour(n >= 2));
                i += n;
            }
            'S' | 's' => {
                out.push(FmtPart::Second(n >= 2));
                i += n;
            }
            'A' if c[i..].starts_with(&['A', 'M', '/', 'P', 'M']) => {
                out.push(FmtPart::AmPm);
                i += 5;
            }
            _ => {
                push_text(&mut out, ch);
                i += 1;
            }
        }
    }
    out
}

const MONTHS: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
const DAYS: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];

/// Wochentag (0 = Montag) nach Zeller/Sakamoto.
fn weekday(y: i32, m: u32, d: u32) -> usize {
    let t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let yy = if m < 3 { y - 1 } else { y };
    let w = (yy + yy / 4 - yy / 100 + yy / 400 + t[(m.clamp(1, 12) - 1) as usize] + d as i32).rem_euclid(7);
    ((w + 6) % 7) as usize
}

/// Formatiert ein ISO-Datum/-Zeit („2024-05-01“, „2024-05-01T10:20:30“, „10:20:30“) nach `fmt`.
pub fn format_dt(iso: &str, fmt: &str, time: bool) -> String {
    let (d, t) = match iso.split_once('T') {
        Some((d, t)) => (d, t),
        None if iso.contains(':') => ("", iso),
        None => (iso, ""),
    };
    let dn: Vec<u32> = d.split('-').filter_map(|x| x.parse().ok()).collect();
    let tn: Vec<u32> = t.split(|c| c == ':' || c == '.').take(3).filter_map(|x| x.trim_end_matches('Z').parse().ok()).collect();
    let (y, mo, da) = (dn.first().copied().unwrap_or(0) as i32, dn.get(1).copied().unwrap_or(1).clamp(1, 12), dn.get(2).copied().unwrap_or(1).clamp(1, 31));
    let (h, mi, s) = (tn.first().copied().unwrap_or(0), tn.get(1).copied().unwrap_or(0), tn.get(2).copied().unwrap_or(0));
    let mut o = String::new();
    for p in fmt_parts(fmt, time) {
        match p {
            FmtPart::Year(long) => o.push_str(&if long { format!("{y:04}") } else { format!("{:02}", y.rem_euclid(100)) }),
            FmtPart::Month(n) => match n {
                1 => o.push_str(&mo.to_string()),
                2 => o.push_str(&format!("{mo:02}")),
                3 => o.push_str(&MONTHS[mo as usize - 1].chars().take(3).collect::<String>()),
                _ => o.push_str(MONTHS[mo as usize - 1]),
            },
            FmtPart::Day(long) => o.push_str(&if long { format!("{da:02}") } else { da.to_string() }),
            FmtPart::Weekday(long) => {
                let n = DAYS[weekday(y, mo, da)];
                o.push_str(&if long { n.to_string() } else { n.chars().take(2).collect() });
            }
            FmtPart::Hour(long) => o.push_str(&if long { format!("{h:02}") } else { h.to_string() }),
            FmtPart::Minute(long) => o.push_str(&if long { format!("{mi:02}") } else { mi.to_string() }),
            FmtPart::Second(long) => o.push_str(&if long { format!("{s:02}") } else { s.to_string() }),
            FmtPart::AmPm => o.push_str(if h >= 12 { "PM" } else { "AM" }),
            FmtPart::Text(t) => o.push_str(&t),
        }
    }
    o
}

/// Erzeugt `number:date-style`/`number:time-style` für `fmt` (Name `name`).
pub fn data_style_xml(name: &str, fmt: &str, time: bool) -> String {
    let mut inner = String::new();
    for p in fmt_parts(fmt, time) {
        match p {
            FmtPart::Year(l) => inner.push_str(&format!("<number:year{}/>", if l { " number:style=\"long\"" } else { "" })),
            FmtPart::Month(n) => inner.push_str(&match n {
                1 => "<number:month/>".to_string(),
                2 => "<number:month number:style=\"long\"/>".to_string(),
                3 => "<number:month number:textual=\"true\"/>".to_string(),
                _ => "<number:month number:textual=\"true\" number:style=\"long\"/>".to_string(),
            }),
            FmtPart::Day(l) => inner.push_str(&format!("<number:day{}/>", if l { " number:style=\"long\"" } else { "" })),
            FmtPart::Weekday(l) => inner.push_str(&format!("<number:day-of-week{}/>", if l { " number:style=\"long\"" } else { "" })),
            FmtPart::Hour(l) => inner.push_str(&format!("<number:hours{}/>", if l { " number:style=\"long\"" } else { "" })),
            FmtPart::Minute(l) => inner.push_str(&format!("<number:minutes{}/>", if l { " number:style=\"long\"" } else { "" })),
            FmtPart::Second(l) => inner.push_str(&format!("<number:seconds{}/>", if l { " number:style=\"long\"" } else { "" })),
            FmtPart::AmPm => inner.push_str("<number:am-pm/>"),
            FmtPart::Text(t) => inner.push_str(&format!("<number:text>{}</number:text>", esc(&t))),
        }
    }
    let tag = if time { "time-style" } else { "date-style" };
    format!("<number:{tag} style:name=\"{name}\" number:language=\"de\" number:country=\"DE\">{inner}</number:{tag}>")
}

// ---------------------------------------------------------------- MathML

/// Kleine MathML-Umwandlung in LaTeX-artigen Quelltext; leer, wenn nichts Brauchbares herauskommt.
pub fn mathml_to_src(n: roxmltree::Node) -> String {
    fn sym(s: &str) -> String {
        match s {
            "∑" => "\\sum ".into(),
            "∏" => "\\prod ".into(),
            "∫" => "\\int ".into(),
            "×" => "\\times ".into(),
            "·" | "⋅" => "\\cdot ".into(),
            "÷" => "\\div ".into(),
            "±" => "\\pm ".into(),
            "≤" => "\\leq ".into(),
            "≥" => "\\geq ".into(),
            "≠" => "\\neq ".into(),
            "≈" => "\\approx ".into(),
            "∞" => "\\infty ".into(),
            "→" => "\\rightarrow ".into(),
            "∈" => "\\in ".into(),
            "∂" => "\\partial ".into(),
            "√" => "\\sqrt ".into(),
            "α" => "\\alpha ".into(),
            "β" => "\\beta ".into(),
            "γ" => "\\gamma ".into(),
            "δ" => "\\delta ".into(),
            "ε" => "\\epsilon ".into(),
            "θ" => "\\theta ".into(),
            "λ" => "\\lambda ".into(),
            "μ" => "\\mu ".into(),
            "π" => "\\pi ".into(),
            "σ" => "\\sigma ".into(),
            "φ" => "\\phi ".into(),
            "ω" => "\\omega ".into(),
            "Δ" => "\\Delta ".into(),
            "Σ" => "\\Sigma ".into(),
            "Ω" => "\\Omega ".into(),
            "ζ" => "\\zeta ".into(),
            "η" => "\\eta ".into(),
            "ι" => "\\iota ".into(),
            "κ" => "\\kappa ".into(),
            "ν" => "\\nu ".into(),
            "ξ" => "\\xi ".into(),
            "ρ" => "\\rho ".into(),
            "τ" => "\\tau ".into(),
            "υ" => "\\upsilon ".into(),
            "χ" => "\\chi ".into(),
            "ψ" => "\\psi ".into(),
            "Γ" => "\\Gamma ".into(),
            "Θ" => "\\Theta ".into(),
            "Λ" => "\\Lambda ".into(),
            "Ξ" => "\\Xi ".into(),
            "Π" => "\\Pi ".into(),
            "Φ" => "\\Phi ".into(),
            "Ψ" => "\\Psi ".into(),
            "\u{2212}" => "-".into(),
            "∗" => "\\ast ".into(),
            "∘" => "\\circ ".into(),
            "∪" => "\\cup ".into(),
            "∩" => "\\cap ".into(),
            "∖" => "\\setminus ".into(),
            "∧" => "\\land ".into(),
            "∨" => "\\lor ".into(),
            "⊕" => "\\oplus ".into(),
            "⊗" => "\\otimes ".into(),
            "≡" => "\\equiv ".into(),
            "∼" => "\\sim ".into(),
            "≅" => "\\cong ".into(),
            "∝" => "\\propto ".into(),
            "≪" => "\\ll ".into(),
            "≫" => "\\gg ".into(),
            "∉" => "\\notin ".into(),
            "⊂" => "\\subset ".into(),
            "⊃" => "\\supset ".into(),
            "⊆" => "\\subseteq ".into(),
            "⊇" => "\\supseteq ".into(),
            "⟂" | "⊥" => "\\perp ".into(),
            "←" => "\\gets ".into(),
            "↔" => "\\leftrightarrow ".into(),
            "⇒" => "\\implies ".into(),
            "⇔" => "\\iff ".into(),
            "↦" => "\\mapsto ".into(),
            "∀" => "\\forall ".into(),
            "∃" => "\\exists ".into(),
            "∅" => "\\varnothing ".into(),
            "∇" => "\\nabla ".into(),
            "…" | "⋯" => "\\dots ".into(),
            "°" => "\\degree ".into(),
            "′" => "\\prime ".into(),
            "ℏ" => "\\hbar ".into(),
            "⟨" | "〈" => "\\langle ".into(),
            "⟩" | "〉" => "\\rangle ".into(),
            "⌊" => "\\lfloor ".into(),
            "⌋" => "\\rfloor ".into(),
            "⌈" => "\\lceil ".into(),
            "⌉" => "\\rceil ".into(),
            "∮" => "\\oint ".into(),
            "∬" => "\\iint ".into(),
            "∭" => "\\iiint ".into(),
            "⋃" => "\\bigcup ".into(),
            "⋂" => "\\bigcap ".into(),
            "{" => "\\{".into(),
            "}" => "\\}".into(),
            "\u{2062}" | "\u{2061}" | "\u{2063}" | "\u{2064}" => String::new(),
            s => s.to_string(),
        }
    }
    fn is_fn(s: &str) -> bool {
        matches!(s, "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos" | "arctan" | "sinh" | "cosh" | "tanh" | "coth" | "log" | "ln" | "lg" | "exp" | "lim" | "max" | "min" | "sup" | "inf" | "det" | "dim" | "ker" | "gcd" | "arg")
    }
    fn fence(c: &str) -> String {
        match c {
            "" => ".".into(),
            "{" => "\\{".into(),
            "}" => "\\}".into(),
            "⟨" | "〈" => "\\langle".into(),
            "⟩" | "〉" => "\\rangle".into(),
            "⌊" => "\\lfloor".into(),
            "⌋" => "\\rfloor".into(),
            "⌈" => "\\lceil".into(),
            "⌉" => "\\rceil".into(),
            "‖" => "\\|".into(),
            c => c.to_string(),
        }
    }
    /// Zusammengesetzter Ausdruck als Index/Basis: mehrteilig → in Klammern setzen.
    fn base_of(n: Option<roxmltree::Node>, depth: usize) -> String {
        let Some(n) = n else { return String::new() };
        let multi = matches!(n.tag_name().name(), "mrow" | "mstyle") && n.children().filter(|c| c.is_element()).count() > 1;
        let t = conv(n, depth + 1);
        if multi {
            format!("{{{t}}}")
        } else {
            t
        }
    }
    fn accent_cmd(c: &str) -> Option<&'static str> {
        Some(match c {
            "^" | "\u{302}" | "ˆ" => "hat",
            "~" | "\u{303}" | "˜" => "tilde",
            "¯" | "\u{304}" | "\u{305}" | "‾" | "_" => "bar",
            "\u{307}" | "˙" => "dot",
            "\u{308}" | "¨" => "ddot",
            "→" | "\u{20D7}" => "vec",
            _ => return None,
        })
    }
    fn kids(n: roxmltree::Node, depth: usize) -> Vec<String> {
        n.children().filter(|c| c.is_element()).map(|c| conv(c, depth + 1)).collect()
    }
    fn braced(s: String) -> String {
        format!("{{{s}}}")
    }
    fn conv(n: roxmltree::Node, depth: usize) -> String {
        if depth > 60 {
            return String::new();
        }
        let el: Vec<roxmltree::Node> = n.children().filter(|c| c.is_element()).collect();
        let k = kids(n, depth);
        let get = |i: usize| k.get(i).cloned().unwrap_or_default();
        let text = |c: Option<&roxmltree::Node>| c.map(|c| c.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim().to_string()).unwrap_or_default();
        match n.tag_name().name() {
            "mi" => {
                let t = n.text().unwrap_or("").trim();
                if t.chars().count() > 1 && is_fn(t) {
                    format!("\\{t} ")
                } else {
                    sym(t)
                }
            }
            "mn" | "mtext" => {
                let t = n.text().unwrap_or("");
                if n.tag_name().name() == "mtext" && t.trim().chars().count() > 1 {
                    format!("\\text{{{}}}", t.replace('{', "(").replace('}', ")"))
                } else {
                    sym(t.trim())
                }
            }
            "mo" => sym(n.text().unwrap_or("").trim()),
            "mspace" => " ".into(),
            "mfrac" => format!("\\frac{}{}", braced(get(0)), braced(get(1))),
            "msup" => format!("{}^{}", base_of(el.first().copied(), depth), braced(get(1))),
            "msub" => format!("{}_{}", base_of(el.first().copied(), depth), braced(get(1))),
            "msubsup" => format!("{}_{}^{}", base_of(el.first().copied(), depth), braced(get(1)), braced(get(2))),
            "munder" => {
                let acc = el.get(1).and_then(|e| accent_cmd(&text(Some(e))));
                match (acc, text(el.get(1)).as_str()) {
                    (_, "_") | (_, "\u{332}") | (_, "¯") => format!("\\underline{}", braced(get(0))),
                    _ => format!("{}_{}", base_of(el.first().copied(), depth), braced(get(1))),
                }
            }
            "mover" => match el.get(1).and_then(|e| accent_cmd(&text(Some(e)))) {
                Some("bar") => format!("\\overline{}", braced(get(0))),
                Some(cmd) => format!("\\{cmd}{}", braced(get(0))),
                None => format!("{}^{}", base_of(el.first().copied(), depth), braced(get(1))),
            },
            "munderover" => format!("{}_{}^{}", base_of(el.first().copied(), depth), braced(get(1)), braced(get(2))),
            "msqrt" => format!("\\sqrt{}", braced(k.concat())),
            "mroot" => format!("\\sqrt[{}]{}", get(1), braced(get(0))),
            "mfenced" => {
                let o = n.attribute("open").unwrap_or("(");
                let c = n.attribute("close").unwrap_or(")");
                let sep = n.attribute("separators").unwrap_or(",").chars().next().map(|c| c.to_string()).unwrap_or_default();
                format!("\\left{} {} \\right{}", fence(o), k.join(&sep), fence(c))
            }
            "mtable" => {
                let rows: Vec<String> = el.iter().filter(|r| r.tag_name().name() == "mtr" || r.tag_name().name() == "mlabeledtr").map(|r| r.children().filter(|c| c.is_element() && c.tag_name().name() == "mtd").map(|c| conv(c, depth + 1)).collect::<Vec<_>>().join(" & ")).collect();
                format!("\\begin{{matrix}} {} \\end{{matrix}}", rows.join(" \\\\ "))
            }
            "mtd" | "mrow" | "mstyle" | "mpadded" | "mphantom" | "menclose" | "semantics" | "math" | "merror" => {
                if n.tag_name().name() == "semantics" {
                    // nur der erste Kindknoten ist der Ausdruck; Anmerkungen (z. B. StarMath) bleiben weg
                    return el.first().map(|c| conv(*c, depth + 1)).unwrap_or_default();
                }
                k.concat()
            }
            "mmultiscripts" => format!("{}_{}^{}", base_of(el.first().copied(), depth), braced(get(1)), braced(get(2))),
            "annotation" | "annotation-xml" => String::new(),
            _ => k.concat(),
        }
    }
    let m = if n.tag_name().name() == "math" { Some(n) } else { n.descendants().find(|d| d.is_element() && d.tag_name().name() == "math") };
    match m {
        Some(m) => {
            let s: String = m.children().filter(|c| c.is_element()).map(|c| conv(c, 0)).collect();
            s.trim().to_string()
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn namen_kodieren() {
        assert_eq!(enc_name("Text body"), "Text_20_body");
        assert_eq!(dec_name("Text_20_body"), "Text body");
        assert_eq!(enc_name("Überschrift 1"), "Überschrift_20_1");
        assert_eq!(dec_name(&enc_name("Aufzählung •")), "Aufzählung •");
        assert_eq!(dec_name(&enc_name("a_b_c 1.2")), "a_b_c 1.2");
        assert!(enc_name("1x").starts_with("_31_"));
        assert_eq!(dec_name("_zz_"), "_zz_");
    }

    #[test]
    fn laengen_und_farben() {
        assert!((len_pt("1cm").unwrap() - CM).abs() < 1e-3);
        assert!((len_pt("2.54cm").unwrap() - 72.0).abs() < 0.05);
        assert_eq!(len_pt("1in"), Some(72.0));
        assert_eq!(len_pt("10mm").map(|v| (v * 10.0).round()), Some((CM * 10.0).round()));
        assert_eq!(len_pt("12"), Some(12.0));
        assert_eq!(len_pt("abc"), None);
        assert_eq!(len_pt("50%"), None);
        assert_eq!(color("#ff8000"), Some(0xFFFF8000));
        assert_eq!(color("transparent"), Some(0));
        assert_eq!(color("#f80"), Some(0xFFFF8800));
        assert_eq!(hex(0xFF123456), "#123456");
        assert_eq!(cm(CM * 2.0), "2cm");
        assert_eq!(pct("115%"), Some(115.0));
    }

    #[test]
    fn datum_formatieren() {
        assert_eq!(format_dt("2024-05-01", "TT.MM.JJJJ", false), "01.05.2024");
        assert_eq!(format_dt("2024-05-01", "NNNN, T. MMMM JJJJ", false), "Mittwoch, 1. Mai 2024");
        assert_eq!(format_dt("10:05:09", "HH:MM:SS", true), "10:05:09");
        let p = fmt_parts("TT.MM.JJJJ", false);
        assert_eq!(p.len(), 5);
    }

    #[test]
    fn namenstabellen() {
        assert_eq!(std_to_de(Fam::Para, "Heading 3").as_deref(), Some("Überschrift 3"));
        assert_eq!(de_to_std(Fam::Para, "Überschrift 3").as_deref(), Some("Heading 3"));
        assert_eq!(std_to_de(Fam::Para, "Text body").as_deref(), Some("Textkörper"));
        assert_eq!(std_to_de(Fam::Char, "Default Paragraph Font").as_deref(), Some(""));
        assert_eq!(de_to_std(Fam::Page, "Erste Seite").as_deref(), Some("First Page"));
    }

    #[test]
    fn mathml_erweitert() {
        let m = |x: &str| {
            let t = format!("<math xmlns='http://www.w3.org/1998/Math/MathML'>{x}</math>");
            let d = roxmltree::Document::parse(&t).unwrap();
            let r = mathml_to_src(d.root_element());
            r
        };
        assert_eq!(m("<mrow><mi>sin</mi><mo>&#x2061;</mo><mi>x</mi></mrow>"), "\\sin x");
        assert_eq!(m("<msup><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mn>2</mn></msup>"), "{a+b}^{2}");
        assert_eq!(m("<mfenced open='[' close=']'><mi>a</mi><mi>b</mi></mfenced>"), "\\left[ a,b \\right]");
        assert_eq!(m("<mfenced open='{' close=''><mi>x</mi></mfenced>"), "\\left\\{ x \\right.");
        assert_eq!(m("<mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>2</mn></mtd></mtr><mtr><mtd><mn>3</mn></mtd><mtd><mn>4</mn></mtd></mtr></mtable>"), "\\begin{matrix} 1 & 2 \\\\ 3 & 4 \\end{matrix}");
        assert_eq!(m("<mover><mi>v</mi><mo>&#x2192;</mo></mover>"), "\\vec{v}");
        assert_eq!(m("<mover><mi>x</mi><mo>&#xAF;</mo></mover>"), "\\overline{x}");
        assert_eq!(m("<munderover><mo>&#x2211;</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover><msub><mi>x</mi><mi>i</mi></msub>"), "\\sum _{i=1}^{n}x_{i}");
        assert_eq!(m("<mi>&#x3C1;</mi><mo>&#x2212;</mo><mi>&#x3C4;</mi>"), "\\rho -\\tau");
        assert_eq!(m("<semantics><mrow><mi>a</mi></mrow><annotation encoding='StarMath 5.0'>a</annotation></semantics>"), "a");
        // alles Gelieferte ist für den Formelsatz lesbar
        let src = m("<mfrac><mrow><mo>&#x2212;</mo><mi>b</mi><mo>&#xB1;</mo><msqrt><mrow><msup><mi>b</mi><mn>2</mn></msup><mo>&#x2212;</mo><mn>4</mn><mi>a</mi><mi>c</mi></mrow></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac>");
        assert!(crate::math::parse(&src).errors.is_empty(), "{src}");
    }

    #[test]
    fn mathml_einfach() {
        let d = roxmltree::Document::parse("<math xmlns='http://www.w3.org/1998/Math/MathML'><mfrac><mi>a</mi><mn>2</mn></mfrac><mo>+</mo><msup><mi>x</mi><mn>2</mn></msup></math>").unwrap();
        assert_eq!(mathml_to_src(d.root_element()), "\\frac{a}{2}+x^{2}");
    }
}
