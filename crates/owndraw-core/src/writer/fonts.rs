//! Schriften der Textverarbeitung: fünf eingebettete Familien, je normal, kursiv, fett und fett-kursiv
//! (Teilmengen freier Schriften unter SIL OFL 1.1, siehe `fonts/OFL.txt`):
//!
//! | Name            | Vorlage          | maßgleich zu      |
//! |-----------------|------------------|-------------------|
//! | OwnDraw Serif   | Liberation Serif | Times New Roman   |
//! | OwnDraw Sans    | Liberation Sans  | Arial             |
//! | OwnDraw Mono    | Liberation Mono  | Courier New       |
//! | OwnDraw Office  | Carlito          | Calibri           |
//! | OwnDraw Antiqua | Caladea          | Cambria           |
//!
//! Im Dokument steht der Schriftname als Text ([`super::props::CharProps::font`]); unbekannte Namen (aus Word- oder
//! LibreOffice-Dateien) bleiben erhalten und werden über [`family_of`] auf die passende Familie abgebildet.
//! Fehlende Zeichen (Emoji, andere Schriftsysteme) kommen aus der Ausweichschrift von [`crate::text`].

use tiny_skia::PathBuilder;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// Eingebettete Schriftfamilie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Family {
    #[default]
    Serif,
    Sans,
    Mono,
    Office,
    Antiqua,
}

impl Family {
    pub const ALL: [Family; 5] = [Family::Serif, Family::Sans, Family::Mono, Family::Office, Family::Antiqua];
    /// Schriftname im Dokument und in der Oberfläche.
    pub fn name(self) -> &'static str {
        match self {
            Family::Serif => "OwnDraw Serif",
            Family::Sans => "OwnDraw Sans",
            Family::Mono => "OwnDraw Mono",
            Family::Office => "OwnDraw Office",
            Family::Antiqua => "OwnDraw Antiqua",
        }
    }
    /// Name der maßgleichen verbreiteten Schrift (für DOCX/ODT/RTF/HTML-Export).
    pub fn export_name(self) -> &'static str {
        match self {
            Family::Serif => "Liberation Serif",
            Family::Sans => "Liberation Sans",
            Family::Mono => "Liberation Mono",
            Family::Office => "Carlito",
            Family::Antiqua => "Caladea",
        }
    }
    /// Allgemeine CSS-Familie.
    pub fn generic(self) -> &'static str {
        match self {
            Family::Serif | Family::Antiqua => "serif",
            Family::Sans | Family::Office => "sans-serif",
            Family::Mono => "monospace",
        }
    }
    fn idx(self) -> usize {
        match self {
            Family::Serif => 0,
            Family::Sans => 1,
            Family::Mono => 2,
            Family::Office => 3,
            Family::Antiqua => 4,
        }
    }
}

/// Schriftnamen, die die Oberfläche anbietet.
pub fn names() -> [&'static str; 5] {
    [Family::Serif.name(), Family::Sans.name(), Family::Mono.name(), Family::Office.name(), Family::Antiqua.name()]
}

/// Bildet einen beliebigen Schriftnamen auf eine eingebettete Familie ab.
pub fn family_of(name: &str) -> Family {
    let n = name.trim().trim_matches(|c| c == '\'' || c == '"').to_lowercase();
    for f in Family::ALL {
        if n == f.name().to_lowercase() || n == f.export_name().to_lowercase() {
            return f;
        }
    }
    let has = |keys: &[&str]| keys.iter().any(|k| n.contains(k));
    if has(&["mono", "courier", "consol", "code", "typewriter", "menlo", "cousine", "fixed", "terminal"]) {
        Family::Mono
    } else if has(&["calibri", "carlito", "segoe", "tahoma", "verdana", "open sans", "roboto", "noto sans", "lato", "ubuntu", "candara", "corbel", "trebuchet", "source sans"]) {
        Family::Office
    } else if has(&["cambria", "caladea", "georgia", "garamond", "palatino", "book antiqua", "constantia", "baskerville", "charter"]) {
        Family::Antiqua
    } else if has(&["sans", "arial", "helvet", "arimo", "gothic", "grotesk", "dejavu sans", "futura", "century gothic", "impact", "system-ui"]) {
        Family::Sans
    } else if has(&["serif", "times", "tinos", "roman", "minion", "century", "bookman"]) {
        Family::Serif
    } else if n.is_empty() {
        Family::Serif
    } else {
        Family::Sans
    }
}

/// Eine Schrift: Familie + Schnitt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FontKey {
    pub fam: Family,
    pub bold: bool,
    pub italic: bool,
}

impl FontKey {
    pub fn new(name: &str, bold: bool, italic: bool) -> FontKey {
        FontKey { fam: family_of(name), bold, italic }
    }
    fn idx(self) -> usize {
        self.fam.idx() * 4 + usize::from(self.bold) * 2 + usize::from(self.italic)
    }
    /// Rohdaten der Schrift (für die Oberfläche, die dieselbe Datei laden muss).
    pub fn data(self) -> &'static [u8] {
        DATA[self.idx()]
    }
    /// Stabiler Name der Schrift (z. B. als egui-Familienname).
    pub fn id(self) -> &'static str {
        IDS[self.idx()]
    }
    /// Alle zwanzig Schriften.
    pub fn all() -> Vec<FontKey> {
        let mut out = Vec::with_capacity(20);
        for fam in Family::ALL {
            for i in 0..4 {
                out.push(FontKey { fam, bold: i & 2 != 0, italic: i & 1 != 0 });
            }
        }
        out
    }
}

const DATA: [&[u8]; 20] = [
    include_bytes!("../../fonts/OwnDrawSerif-Regular.ttf"),
    include_bytes!("../../fonts/OwnDrawSerif-Italic.ttf"),
    include_bytes!("../../fonts/OwnDrawSerif-Bold.ttf"),
    include_bytes!("../../fonts/OwnDrawSerif-BoldItalic.ttf"),
    include_bytes!("../../fonts/OwnDrawSans-Regular.ttf"),
    include_bytes!("../../fonts/OwnDrawSans-Italic.ttf"),
    include_bytes!("../../fonts/OwnDrawSans-Bold.ttf"),
    include_bytes!("../../fonts/OwnDrawSans-BoldItalic.ttf"),
    include_bytes!("../../fonts/OwnDrawMono-Regular.ttf"),
    include_bytes!("../../fonts/OwnDrawMono-Italic.ttf"),
    include_bytes!("../../fonts/OwnDrawMono-Bold.ttf"),
    include_bytes!("../../fonts/OwnDrawMono-BoldItalic.ttf"),
    include_bytes!("../../fonts/OwnDrawOffice-Regular.ttf"),
    include_bytes!("../../fonts/OwnDrawOffice-Italic.ttf"),
    include_bytes!("../../fonts/OwnDrawOffice-Bold.ttf"),
    include_bytes!("../../fonts/OwnDrawOffice-BoldItalic.ttf"),
    include_bytes!("../../fonts/OwnDrawAntiqua-Regular.ttf"),
    include_bytes!("../../fonts/OwnDrawAntiqua-Italic.ttf"),
    include_bytes!("../../fonts/OwnDrawAntiqua-Bold.ttf"),
    include_bytes!("../../fonts/OwnDrawAntiqua-BoldItalic.ttf"),
];
const IDS: [&str; 20] = [
    "od-serif", "od-serif-i", "od-serif-b", "od-serif-bi", "od-sans", "od-sans-i", "od-sans-b", "od-sans-bi", "od-mono", "od-mono-i", "od-mono-b", "od-mono-bi", "od-office", "od-office-i", "od-office-b", "od-office-bi", "od-antiqua",
    "od-antiqua-i", "od-antiqua-b", "od-antiqua-bi",
];

thread_local! {
    static FACES: Vec<Option<Face<'static>>> = DATA.iter().map(|d| Face::parse(d, 0).ok()).collect();
}

fn with_face<R>(k: FontKey, f: impl FnOnce(Option<&Face<'static>>) -> R) -> R {
    FACES.with(|v| f(v.get(k.idx()).and_then(Option::as_ref)))
}

/// Hat die Schrift ein eigenes Zeichen für `ch`?
pub fn has(k: FontKey, ch: char) -> bool {
    with_face(k, |f| f.and_then(|f| f.glyph_index(ch)).is_some())
}

/// Vorschub eines Zeichens in pt bei Größe `size`.
pub fn advance(k: FontKey, ch: char, size: f32) -> f32 {
    with_face(k, |f| {
        if let Some(f) = f {
            if let Some(g) = f.glyph_index(ch) {
                return f.glyph_hor_advance(g).unwrap_or(0) as f32 * size / f.units_per_em() as f32;
            }
        }
        if ch.is_control() {
            0.0
        } else {
            crate::text::measure(&ch.to_string(), size)
        }
    })
}

/// Breite eines Textes in pt (Summe der Vorschübe).
pub fn width(k: FontKey, s: &str, size: f32) -> f32 {
    s.chars().map(|c| advance(k, c, size)).sum()
}

/// (Oberlänge, Unterlänge) in pt, beide positiv.
pub fn metrics(k: FontKey, size: f32) -> (f32, f32) {
    with_face(k, |f| match f {
        Some(f) => {
            let s = size / f.units_per_em() as f32;
            (f.ascender() as f32 * s, -(f.descender() as f32) * s)
        }
        None => (size * 0.9, size * 0.22),
    })
}

struct Sink<'a> {
    pb: &'a mut PathBuilder,
    k: f32,
    ox: f32,
    oy: f32,
}

impl OutlineBuilder for Sink<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pb.move_to(self.ox + x * self.k, self.oy - y * self.k);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pb.line_to(self.ox + x * self.k, self.oy - y * self.k);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.pb.quad_to(self.ox + x1 * self.k, self.oy - y1 * self.k, self.ox + x * self.k, self.oy - y * self.k);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.pb.cubic_to(self.ox + x1 * self.k, self.oy - y1 * self.k, self.ox + x2 * self.k, self.oy - y2 * self.k, self.ox + x * self.k, self.oy - y * self.k);
    }
    fn close(&mut self) {
        self.pb.close();
    }
}

/// Hängt den Umriss von `ch` an (Grundlinie bei `y`).
pub fn outline(pb: &mut PathBuilder, k: FontKey, ch: char, x: f32, y: f32, size: f32) {
    let done = with_face(k, |f| {
        let Some(f) = f else { return false };
        let Some(g) = f.glyph_index(ch) else { return false };
        let mut sink = Sink { pb, k: size / f.units_per_em() as f32, ox: x, oy: y };
        let _ = f.outline_glyph(GlyphId(g.0), &mut sink);
        true
    });
    if !done && !ch.is_whitespace() && !ch.is_control() {
        crate::text::append_text(pb, &ch.to_string(), x, y, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schriften_laden_und_zuordnen() {
        for k in FontKey::all() {
            assert!(has(k, 'ä') && has(k, '€'), "{}", k.id());
            assert!(advance(k, 'm', 12.0) > 3.0);
        }
        assert_eq!(family_of("Courier New"), Family::Mono);
        assert_eq!(family_of("Calibri"), Family::Office);
        assert_eq!(family_of("Times New Roman"), Family::Serif);
        assert_eq!(family_of("Arial"), Family::Sans);
        assert_eq!(family_of("Cambria"), Family::Antiqua);
        assert_eq!(family_of("OwnDraw Mono"), Family::Mono);
        let m = FontKey { fam: Family::Mono, bold: false, italic: false };
        assert_eq!(advance(m, 'i', 10.0), advance(m, 'W', 10.0));
    }
}
