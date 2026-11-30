//! Schriften von OwnWrite: fünf eingebettete Familien, je normal, kursiv, fett und fett-kursiv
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
//! Die Teilmengen behalten Unterschneidung (GPOS) und die OpenType-Merkmale (GSUB, ausgewertet in [`super::otl`]);
//! erzeugt werden sie mit `tools/schriften/teilmenge.py`.
//!
//! Im Dokument steht der Schriftname als Text ([`super::props::CharProps::font`]); unbekannte Namen (aus Word- oder
//! ODT-Dateien) bleiben erhalten und werden über [`family_of`] auf die passende Familie abgebildet.
//! Fehlende Zeichen kommen zuerst aus den eingebauten Schriftschnitten für Hebräisch (Noto Sans Hebrew) und Arabisch
//! (Noto Sans Arabic, mit den Präsentationsformen U+FB50–U+FEFF, die [`super::bidi`] erzeugt), beide normal und fett
//! (Teilmengen unter SIL OFL 1.1, siehe `fonts/OFL.txt`), dann aus den vom Benutzer geladenen Schriften (Extras ▸
//! Optionen ▸ Schriftarten), zuletzt aus der Ausweichschrift von [`crate::text`] (Emoji u. a.).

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
    // angehängte OpenType-Merkmale („Carlito:smcp“) gehören nicht zum Namen
    let name = super::otl::split_font(name).0;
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

// ---------------------------------------------------------------- Eingebaute Ausweichschriften (Hebräisch, Arabisch)

/// Rohdaten der Ausweichschriften: Hebräisch normal/fett, Arabisch normal/fett.
const SCRIPT_DATA: [&[u8]; 4] = [
    include_bytes!("../../fonts/NotoSansHebrew-Regular.ttf"),
    include_bytes!("../../fonts/NotoSansHebrew-Bold.ttf"),
    include_bytes!("../../fonts/NotoSansArabic-Regular.ttf"),
    include_bytes!("../../fonts/NotoSansArabic-Bold.ttf"),
];
const SCRIPT_IDS: [&str; 4] = ["od-hebrew", "od-hebrew-b", "od-arabic", "od-arabic-b"];

thread_local! {
    static SCRIPT_FACES: Vec<Option<Face<'static>>> = SCRIPT_DATA.iter().map(|d| Face::parse(d, 0).ok()).collect();
}

/// Eine eingebaute Ausweichschrift (Hebräisch oder Arabisch, normal oder fett).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScriptFont(u8);

impl ScriptFont {
    /// Alle vier Ausweichschriften.
    pub fn all() -> [ScriptFont; 4] {
        [ScriptFont(0), ScriptFont(1), ScriptFont(2), ScriptFont(3)]
    }
    /// Rohdaten (für Bildschirm und PDF-Einbettung).
    pub fn data(self) -> &'static [u8] {
        SCRIPT_DATA[self.0 as usize & 3]
    }
    /// Stabiler Name (z. B. als egui-Schriftname).
    pub fn id(self) -> &'static str {
        SCRIPT_IDS[self.0 as usize & 3]
    }
    /// Fetter Schnitt?
    pub fn bold(self) -> bool {
        self.0 & 1 == 1
    }
}

/// Ausweichschrift für `ch` passend zum Schnitt von `k` (fett → fette Ausweichschrift), falls eine das Zeichen hat.
pub fn script_font(k: FontKey, ch: char) -> Option<ScriptFont> {
    if (ch as u32) < 0x0590 {
        return None;
    }
    let order: [u8; 4] = if k.bold { [1, 3, 0, 2] } else { [0, 2, 1, 3] };
    SCRIPT_FACES.with(|v| order.into_iter().find(|&i| v.get(i as usize).and_then(Option::as_ref).is_some_and(|f| f.glyph_index(ch).is_some())).map(ScriptFont))
}

/// Schrift, mit der `ch` tatsächlich gesetzt wird, als Rohdaten: eingebaute Schrift oder Ausweichschrift für Hebräisch
/// bzw. Arabisch. `None` = das Zeichen kommt aus einer geladenen Schrift oder der allgemeinen Ausweichschrift.
pub fn face_data_for(k: FontKey, ch: char) -> Option<(&'static str, &'static [u8])> {
    if has(k, ch) {
        return Some((k.id(), k.data()));
    }
    script_font(k, ch).map(|s| (s.id(), s.data()))
}

fn with_script_face<R>(s: ScriptFont, f: impl FnOnce(&Face<'static>) -> R) -> Option<R> {
    SCRIPT_FACES.with(|v| v.get(s.0 as usize).and_then(Option::as_ref).map(f))
}

// ---------------------------------------------------------------- Vom Benutzer geladene Schriften

/// Eine geladene Schrift: Anzeigename und Dateiinhalt.
struct UserFont {
    name: String,
    data: &'static [u8],
}

static USER: std::sync::RwLock<Vec<UserFont>> = std::sync::RwLock::new(Vec::new());
static USER_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

thread_local! {
    /// Je Faden zerlegte Benutzerschriften, zusammen mit der Fassung, für die sie gelten.
    static USER_FACES: std::cell::RefCell<(u64, Vec<Face<'static>>)> = const { std::cell::RefCell::new((0, Vec::new())) };
}

/// Größtmögliche Schriftdatei (Byte).
pub const MAX_USER_FONT: usize = 12 << 20;

/// Zählt jede Änderung der Benutzerschriften (Oberfläche und Zwischenspeicher gleichen sich damit ab).
pub fn user_generation() -> u64 {
    USER_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// Lädt eine Schrift (TrueType/OpenType). Fehler, wenn die Datei keine lesbare Schrift ist. Gibt den Namen zurück.
pub fn add_user_font(file_name: &str, data: Vec<u8>) -> Result<String, String> {
    if data.len() > MAX_USER_FONT {
        return Err("Die Schriftdatei ist zu groß (höchstens 12 MB).".into());
    }
    let data: &'static [u8] = Box::leak(data.into_boxed_slice());
    let face = Face::parse(data, 0).map_err(|_| "Das ist keine lesbare Schriftdatei (TrueType oder OpenType).".to_string())?;
    let fam = face.names().into_iter().find(|n| n.name_id == ttf_parser::name_id::FULL_NAME || n.name_id == ttf_parser::name_id::FAMILY).and_then(|n| n.to_string());
    let name = fam.unwrap_or_else(|| file_name.rsplit_once('.').map_or(file_name, |x| x.0).to_string());
    let mut v = USER.write().unwrap_or_else(|e| e.into_inner());
    if v.iter().any(|f| f.name == name) {
        return Err(format!("Die Schrift „{name}“ ist schon geladen."));
    }
    v.push(UserFont { name: name.clone(), data });
    drop(v);
    USER_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Ok(name)
}

/// Entfernt eine geladene Schrift.
pub fn remove_user_font(name: &str) -> bool {
    let mut v = USER.write().unwrap_or_else(|e| e.into_inner());
    let n = v.len();
    v.retain(|f| f.name != name);
    let gone = v.len() != n;
    drop(v);
    if gone {
        USER_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    gone
}

/// Namen und Rohdaten der geladenen Schriften.
pub fn user_fonts() -> Vec<(String, &'static [u8])> {
    USER.read().unwrap_or_else(|e| e.into_inner()).iter().map(|f| (f.name.clone(), f.data)).collect()
}

fn with_user_faces<R>(f: impl FnOnce(&[Face<'static>]) -> R) -> R {
    let gen = user_generation();
    USER_FACES.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != gen {
            c.1 = USER.read().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|u| Face::parse(u.data, 0).ok()).collect();
            c.0 = gen;
        }
        f(&c.1)
    })
}

/// Erste geladene Schrift, die `ch` enthält: Vorschub (pt) bei Größe `size`.
fn user_advance(ch: char, size: f32) -> Option<f32> {
    with_user_faces(|v| v.iter().find_map(|f| f.glyph_index(ch).map(|g| f.glyph_hor_advance(g).unwrap_or(0) as f32 * size / f.units_per_em() as f32)))
}

/// Gibt es für `ch` irgendwo eine Glyphe (eingebaute Schrift, geladene Schriften oder Ausweichschrift)? Sonst zeichnet
/// der Satz nur einen Platzhalter.
pub fn has_glyph(k: FontKey, ch: char) -> bool {
    has(k, ch) || script_font(k, ch).is_some() || with_user_faces(|v| v.iter().any(|f| f.glyph_index(ch).is_some())) || crate::text::has_glyph(ch)
}

pub(crate) fn with_face<R>(k: FontKey, f: impl FnOnce(Option<&Face<'static>>) -> R) -> R {
    FACES.with(|v| f(v.get(k.idx()).and_then(Option::as_ref)))
}

/// Glyphe für `ch` in `f`: über die cmap, sonst – für Ersatz-Glyphen der OpenType-Merkmale im Privatbereich
/// ([`super::otl::glyph_char`]) – direkt über die Glyphennummer.
pub fn glyph_id(f: &Face<'_>, ch: char) -> Option<u16> {
    f.glyph_index(ch).map(|g| g.0).or_else(|| super::otl::char_glyph(ch).filter(|&g| g < f.number_of_glyphs()))
}

/// Hat die Schrift ein eigenes Zeichen für `ch`?
pub fn has(k: FontKey, ch: char) -> bool {
    with_face(k, |f| f.and_then(|f| glyph_id(f, ch)).is_some())
}

/// Vorschub eines Zeichens in pt bei Größe `size`.
pub fn advance(k: FontKey, ch: char, size: f32) -> f32 {
    with_face(k, |f| {
        if let Some(f) = f {
            if let Some(g) = glyph_id(f, ch).map(GlyphId) {
                return f.glyph_hor_advance(g).unwrap_or(0) as f32 * size / f.units_per_em() as f32;
            }
        }
        if ch.is_control() {
            0.0
        } else if let Some(a) = script_font(k, ch).and_then(|s| with_script_face(s, |f| f.glyph_index(ch).map(|g| f.glyph_hor_advance(g).unwrap_or(0) as f32 * size / f.units_per_em() as f32)).flatten()) {
            a
        } else if let Some(a) = user_advance(ch, size) {
            a
        } else {
            crate::text::measure(&ch.to_string(), size)
        }
    })
}

/// Unterschneidungswerte einer Schrift aus der GPOS-Tabelle (Merkmal „kern“) bzw. der alten kern-Tabelle, in
/// Schrifteinheiten; zwischengespeichert je Zeichenpaar.
fn kern_units(f: &Face<'static>, a: char, b: char) -> i32 {
    let (Some(ga), Some(gb)) = (glyph_id(f, a).map(GlyphId), glyph_id(f, b).map(GlyphId)) else { return 0 };
    if let Some(gpos) = f.tables().gpos {
        use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
        let mut lookups: Vec<u16> = Vec::new();
        for feat in gpos.features {
            if feat.tag == ttf_parser::Tag::from_bytes(b"kern") {
                for li in feat.lookup_indices {
                    if !lookups.contains(&li) {
                        lookups.push(li);
                    }
                }
            }
        }
        let mut sum = 0i32;
        let mut found = false;
        for li in lookups {
            let Some(lk) = gpos.lookups.get(li) else { continue };
            for si in 0..lk.subtables.len() {
                let Some(PositioningSubtable::Pair(pa)) = lk.subtables.get::<PositioningSubtable>(si) else { continue };
                let v = match pa {
                    PairAdjustment::Format1 { coverage, sets } => coverage.get(ga).and_then(|i| sets.get(i)).and_then(|set| set.get(gb)).map(|(r, _)| r.x_advance),
                    PairAdjustment::Format2 { coverage, classes, matrix } => {
                        if coverage.get(ga).is_some() {
                            matrix.get((classes.0.get(ga), classes.1.get(gb))).map(|(r, _)| r.x_advance)
                        } else {
                            None
                        }
                    }
                };
                if let Some(v) = v {
                    sum += v as i32;
                    found = true;
                    break;
                }
            }
        }
        if found {
            return sum;
        }
    }
    if let Some(kt) = f.tables().kern {
        for st in kt.subtables {
            if st.horizontal && !st.variable {
                if let Some(v) = st.glyphs_kerning(ga, gb) {
                    return v as i32;
                }
            }
        }
    }
    0
}

thread_local! {
    static KERN: std::cell::RefCell<std::collections::HashMap<(u8, char, char), i16>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Paarweise Unterschneidung zwischen `a` und `b` in pt bei Größe `size` (negativ = enger). Leerraum, Steuerzeichen
/// und Zeichen ohne eigenes Zeichen in der Schrift ergeben 0.
pub fn kern(k: FontKey, a: char, b: char, size: f32) -> f32 {
    if a.is_whitespace() || b.is_whitespace() || a.is_control() || b.is_control() || !size.is_finite() {
        return 0.0;
    }
    let key = (k.idx() as u8, a, b);
    let u = KERN.with(|m| m.borrow().get(&key).copied());
    let u = match u {
        Some(u) => u,
        None => {
            let u = with_face(k, |f| f.map(|f| kern_units(f, a, b)).unwrap_or(0)).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
            KERN.with(|m| {
                let mut m = m.borrow_mut();
                if m.len() > 200_000 {
                    m.clear();
                }
                m.insert(key, u);
            });
            u
        }
    };
    if u == 0 {
        return 0.0;
    }
    with_face(k, |f| f.map(|f| u as f32 * size / f.units_per_em() as f32).unwrap_or(0.0))
}

/// Breite eines Textes mit Unterschneidung (Summe der Vorschübe und Paarwerte).
pub fn width_kerned(k: FontKey, s: &str, size: f32) -> f32 {
    let mut w = 0.0;
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if let Some(p) = prev {
            w += kern(k, p, c, size);
        }
        w += advance(k, c, size);
        prev = Some(c);
    }
    w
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
        let Some(g) = glyph_id(f, ch).map(GlyphId) else { return false };
        let mut sink = Sink { pb, k: size / f.units_per_em() as f32, ox: x, oy: y };
        let _ = f.outline_glyph(GlyphId(g.0), &mut sink);
        true
    });
    if done || ch.is_whitespace() || ch.is_control() {
        return;
    }
    if let Some(sf) = script_font(k, ch) {
        let ok = with_script_face(sf, |f| {
            let Some(g) = f.glyph_index(ch) else { return false };
            let mut sink = Sink { pb: &mut *pb, k: size / f.units_per_em() as f32, ox: x, oy: y };
            let _ = f.outline_glyph(GlyphId(g.0), &mut sink);
            true
        });
        if ok == Some(true) {
            return;
        }
    }
    let user = with_user_faces(|v| {
        let Some((f, g)) = v.iter().find_map(|f| f.glyph_index(ch).map(|g| (f, g))) else { return false };
        let mut sink = Sink { pb, k: size / f.units_per_em() as f32, ox: x, oy: y };
        let _ = f.outline_glyph(GlyphId(g.0), &mut sink);
        true
    });
    if !user {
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

    #[test]
    fn benutzerschrift_laden_und_fuer_fehlende_zeichen_nutzen() {
        assert!(add_user_font("kaputt.ttf", vec![1, 2, 3]).is_err());
        // eine Schrift mit Zeichen, die die eingebauten nicht haben (Emoji)
        let emoji = epaint_default_fonts::NOTO_EMOJI_REGULAR.to_vec();
        let name = add_user_font("emoji.ttf", emoji.clone()).expect("lesbar");
        assert!(add_user_font("emoji.ttf", emoji).is_err(), "doppelt");
        assert!(user_fonts().iter().any(|f| f.0 == name));
        let k = FontKey::default();
        assert!(!has(k, '😀'));
        assert!(user_advance('😀', 10.0).is_some_and(|a| a > 1.0));
        assert!(has_glyph(k, '😀'));
        let mut pb = PathBuilder::new();
        outline(&mut pb, k, '😀', 0.0, 10.0, 10.0);
        assert!(pb.finish().is_some());
        assert!(remove_user_font(&name));
        assert!(!remove_user_font(&name));
        // ein Zeichen ohne jede Glyphe (Privatbereich)
        assert!(!has_glyph(k, '\u{F8FF}'));
    }

    #[test]
    fn hebraeisch_und_arabisch_aus_den_ausweichschriften() {
        for k in FontKey::all() {
            // Hebräisch (Alef, Schin, Punkt), Arabisch (Grundbuchstaben und Präsentationsformen, Lam-Alef)
            for ch in ['א', 'ש', '\u{05B0}', 'ب', 'ع', '\u{FE8F}', '\u{FE91}', '\u{FEFB}', '\u{FB56}', '٣'] {
                assert!(!has(k, ch), "{ch} in {}", k.id());
                let sf = script_font(k, ch).unwrap_or_else(|| panic!("keine Ausweichschrift für {ch:?}"));
                assert_eq!(sf.bold(), k.bold, "Schnitt passt zu {}", k.id());
                assert!(has_glyph(k, ch));
                if !ch.is_ascii() && ch != '\u{05B0}' {
                    assert!(advance(k, ch, 12.0) > 1.0, "{ch:?}");
                    let mut pb = PathBuilder::new();
                    outline(&mut pb, k, ch, 0.0, 12.0, 12.0);
                    assert!(pb.finish().is_some(), "Umriss {ch:?}");
                }
                assert_eq!(face_data_for(k, ch).map(|x| x.0), Some(sf.id()));
            }
            assert!(script_font(k, 'a').is_none() && script_font(k, '\u{10FFFF}').is_none());
        }
        for s in ScriptFont::all() {
            assert!(Face::parse(s.data(), 0).is_ok(), "{}", s.id());
        }
        let total: usize = ScriptFont::all().iter().map(|s| s.data().len()).sum();
        assert!(total < 1 << 20, "Ausweichschriften zusammen unter 1 MB: {total}");
    }

    #[test]
    fn unterschneidung_aus_den_schriften() {
        let sans = FontKey { fam: Family::Sans, bold: false, italic: false };
        let serif = FontKey::default();
        // „AV“ und „To“ werden in den Proportionalschriften enger gesetzt
        assert!(kern(sans, 'A', 'V', 12.0) < -0.1, "{}", kern(sans, 'A', 'V', 12.0));
        assert!(kern(serif, 'T', 'o', 12.0) < -0.1, "{}", kern(serif, 'T', 'o', 12.0));
        assert!(width_kerned(sans, "AV", 12.0) < width(sans, "AV", 12.0));
        // Leerraum und Unsinn
        assert_eq!(kern(sans, ' ', 'V', 12.0), 0.0);
        assert_eq!(kern(sans, 'A', '\n', 12.0), 0.0);
        assert_eq!(kern(sans, 'A', 'V', f32::NAN), 0.0);
        let _ = kern(sans, '\u{10FFFF}', '😀', 12.0);
        // Größe skaliert linear
        let a = kern(sans, 'A', 'V', 10.0);
        assert!((kern(sans, 'A', 'V', 20.0) - 2.0 * a).abs() < 1e-4);
    }
}
