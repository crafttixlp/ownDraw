//! Word lesen: Paket, Vorlagen, Nummerierung, Einstellungen, Absätze, Läufe, Tabellen, Abschnitte.
//! Felder stehen in `rfields.rs`, Zeichnungen/VML/Formeln in `rdraw.rs` (derselbe `R`).

use super::util::*;
use crate::ownwrite::fonts::Family;
use crate::ownwrite::io::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::*;
use roxmltree::Node;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};
use std::sync::Arc;

pub(super) type N<'a, 'i> = Node<'a, 'i>;

// ---------------------------------------------------------------- XML-Hilfen

/// Attribut nach lokalem Namen (nicht aus dem Beziehungs-Namensraum).
pub(super) fn wa<'a, 'i>(n: N<'a, 'i>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name && !a.namespace().is_some_and(|ns| ns.ends_with("/relationships"))).map(|a| a.value())
}

/// Attribut aus dem Beziehungs-Namensraum (`r:id`, `r:embed`).
pub(super) fn ra<'a, 'i>(n: N<'a, 'i>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name && a.namespace().is_some_and(|ns| ns.ends_with("/relationships"))).map(|a| a.value())
}

/// Erstes Kindelement nach lokalem Namen.
pub(super) fn ch<'a, 'i>(n: N<'a, 'i>, name: &str) -> Option<N<'a, 'i>> {
    n.children().find(|c| c.is_element() && c.tag_name().name() == name)
}

/// `w:val` eines Kindelements.
pub(super) fn cv<'a, 'i>(n: N<'a, 'i>, name: &str) -> Option<&'a str> {
    ch(n, name).and_then(|c| wa(c, "val"))
}

/// Zahl aus einem Attribut.
pub(super) fn an(n: N, name: &str) -> Option<f64> {
    wa(n, name).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite())
}

/// Zeit aus Word (`2024-05-01T10:20:00Z`) → „JJJJ-MM-TTTHH:MM“.
pub(super) fn iso(t: &str) -> String {
    let t = t.trim();
    let b = t.as_bytes();
    if b.len() >= 16 && b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' {
        return t.chars().take(16).collect();
    }
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        return format!("{}T00:00", &t[..10]);
    }
    t.to_string()
}

/// Reiner Text eines Elements (Absätze durch Zeilenumbruch getrennt).
pub(super) fn plain_text(n: N) -> String {
    let mut out: Vec<String> = Vec::new();
    for p in n.descendants().filter(|d| d.is_element() && d.tag_name().name() == "p") {
        let mut s = String::new();
        for d in p.descendants().filter(|d| d.is_element()) {
            match d.tag_name().name() {
                "t" | "delText" => s.push_str(d.text().unwrap_or("")),
                "tab" => s.push('\t'),
                "br" | "cr" => s.push('\n'),
                _ => {}
            }
        }
        out.push(s);
    }
    out.join("\n")
}

/// Wie [`plain_text`], aber Fett, Kursiv und Unterstrichen bleiben als Marken erhalten (Kommentare).
pub(super) fn marked_text(n: N) -> String {
    use crate::ownwrite::richtext::{join, Span};
    let on = |r: N, tag: &str| r.children().find(|x| x.is_element() && x.tag_name().name() == "rPr").and_then(|pr| pr.children().find(|x| x.is_element() && x.tag_name().name() == tag)).is_some_and(|e| !matches!(wa(e, "val"), Some("0" | "false" | "none")));
    let mut out: Vec<String> = Vec::new();
    for p in n.descendants().filter(|d| d.is_element() && d.tag_name().name() == "p") {
        let mut spans: Vec<Span> = Vec::new();
        for r in p.children().filter(|d| d.is_element() && d.tag_name().name() == "r") {
            let mut s = String::new();
            for d in r.children().filter(|d| d.is_element()) {
                match d.tag_name().name() {
                    "t" | "delText" => s.push_str(d.text().unwrap_or("")),
                    "tab" => s.push('\t'),
                    "br" | "cr" => s.push('\n'),
                    _ => {}
                }
            }
            if !s.is_empty() {
                spans.push(Span { text: s, bold: on(r, "b"), italic: on(r, "i"), underline: on(r, "u") });
            }
        }
        out.push(join(&spans));
    }
    out.join("\n")
}

fn font_ours(name: &str) -> String {
    match Family::ALL.iter().find(|f| f.export_name().eq_ignore_ascii_case(name.trim())) {
        Some(f) => f.name().to_string(),
        None => name.trim().to_string(),
    }
}

/// Rahmenlinie und Abstand (`w:space`) aus einem Rahmenelement.
pub(super) fn border_of(n: N) -> (Border, f32) {
    let v = wa(n, "val").unwrap_or("single");
    let space = an(n, "space").unwrap_or(0.0) as f32;
    if matches!(v, "nil" | "none") {
        return (Border::NONE, space);
    }
    let w = (an(n, "sz").unwrap_or(4.0) / 8.0).clamp(0.25, 12.0) as f32;
    let style = match v {
        "dotted" => BorderStyle::Dotted,
        "dashed" | "dashSmallGap" | "dotDash" | "dotDotDash" | "dashDotStroked" => BorderStyle::Dashed,
        "double" | "triple" | "thinThickSmallGap" | "thickThinSmallGap" | "thinThickThinSmallGap" | "thinThickMediumGap" | "thickThinMediumGap" | "thinThickThinMediumGap" | "thinThickLargeGap" | "thickThinLargeGap" | "thinThickThinLargeGap" => BorderStyle::Double,
        _ => BorderStyle::Solid,
    };
    let color = match wa(n, "color") {
        Some("auto") | None => 0xFF00_0000,
        Some(c) => Some(color_from_hex(c)).filter(|c| *c != 0).unwrap_or(0xFF00_0000),
    };
    (Border { w, style, color }, space)
}

// ---------------------------------------------------------------- Datenstrukturen

#[derive(Clone, Default)]
pub(super) struct Rel {
    pub ty: String,
    pub target: String,
    pub ext: bool,
}

#[derive(Default)]
pub(super) struct Theme {
    pub major: String,
    pub minor: String,
    pub colors: HashMap<String, u32>,
}

/// Bedingte Formatierung einer Tabellenvorlage.
#[derive(Clone, Default)]
pub(super) struct Cond {
    pub shd: u32,
    pub borders: [Option<Border>; 4],
    pub rpr: CharProps,
}

/// Tabellenvorlage von Word.
#[derive(Clone, Default)]
pub(super) struct TblStyle {
    pub based: String,
    /// oben, links, unten, rechts, innen waagerecht, innen senkrecht
    pub borders: [Option<Border>; 6],
    pub shd: u32,
    pub mar: Option<[f32; 4]>,
    pub rpr: CharProps,
    pub ppr: ParaProps,
    pub conds: HashMap<String, Cond>,
}

#[derive(Clone, Default)]
struct AbsLvl {
    fmt: String,
    text: String,
    start: u32,
    suff: String,
    left: Option<f32>,
    hang: f32,
    first: f32,
    jc: String,
}

#[derive(Clone, Default)]
struct Abs {
    name: String,
    lvls: Vec<Option<AbsLvl>>,
}

#[derive(Clone, Default)]
struct NumInst {
    abs: String,
    over: HashMap<u8, u32>,
}

/// Abschnittseigenschaften (`w:sectPr`).
#[derive(Clone, Default)]
pub(super) struct SectInfo {
    pub w: f32,
    pub h: f32,
    pub mt: f32,
    pub mb: f32,
    pub ml: f32,
    pub mr: f32,
    pub gutter: f32,
    pub tray: String,
    pub hdr_d: f32,
    pub ftr_d: f32,
    pub cols: Columns,
    pub num: NumKind,
    pub start: u32,
    pub title_pg: bool,
    /// Textrichtung des Abschnitts (`w:textDirection`).
    pub dir: TextDir,
    pub ty: String,
    /// Teilepfade: Standard, erste Seite, gerade Seiten
    pub hdr: [Option<String>; 3],
    pub ftr: [Option<String>; 3],
    pub borders: Borders,
    pub ln: Option<u8>,
    /// Zeilennummern: Abstand zum Text, je Seite neu beginnen.
    pub ln_dist: Option<f32>,
    pub ln_page: bool,
    /// Textgitter: Art und Zeilenabstand (pt).
    pub grid: Option<(GridMode, f32)>,
    pub fnote: Option<(NumKind, u32, bool)>,
    pub enote: Option<(NumKind, u32, bool)>,
}

/// Block-Puffer: die Blöcke der gerade gelesenen Story.
#[derive(Default)]
pub(super) struct Buf {
    pub blocks: Vec<Block>,
    pub pending: Break,
    pub marks: Vec<(usize, SectInfo)>,
    pub dropcap: Option<(String, DropCap)>,
}

/// Aufbau eines Absatzes während des Lesens.
#[derive(Default)]
pub(super) struct PB {
    pub cur: Vec<Run>,
    pub segs: Vec<(Break, Vec<Run>)>,
    pub brk: Break,
    pub had_break: bool,
}

impl PB {
    pub(super) fn brk(&mut self, b: Break) {
        let cur = std::mem::take(&mut self.cur);
        self.segs.push((self.brk, cur));
        self.brk = b;
        self.had_break = true;
    }
}

/// Einstellungen eines Absatzes aus `w:pPr`.
#[derive(Default)]
struct PPr {
    props: ParaProps,
    style: String,
    num_id: Option<String>,
    ilvl: Option<u8>,
    sect: Option<SectInfo>,
    drop: Option<(DropCap, bool)>,
    mark: CharProps,
    pbb: bool,
}

pub(super) struct R<'a> {
    pub doc: Doc,
    pub imgs: Images,
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
    read_total: u64,
    pub rels: HashMap<String, Rel>,
    pub part_dir: String,
    pub pstyle: HashMap<String, String>,
    pub cstyle: HashMap<String, String>,
    pub tstyles: HashMap<String, TblStyle>,
    pub theme: Theme,
    abs: HashMap<String, Abs>,
    nums: HashMap<String, NumInst>,
    lists: HashMap<String, String>,
    num_seen: HashSet<String>,
    pub bufs: Vec<Buf>,
    pub fields: Vec<super::rfields::FieldFrame>,
    pub pending_secs: Vec<(usize, usize, IndexDef)>,
    pub cur_link: String,
    pub cur_ins: u32,
    pub cur_del: u32,
    pub cmt_wid: HashMap<String, (u32, bool)>,
    pub cmt_open: Vec<(String, u32)>,
    pub cmt_seen: HashSet<String>,
    pub revs: HashMap<(String, String), u32>,
    pub bm_by_id: HashMap<String, String>,
    pub notes_fn: HashMap<String, u32>,
    pub notes_en: HashMap<String, u32>,
    pub vars: HashSet<String>,
    even_odd: bool,
    mirror: bool,
    pub wm: Option<Watermark>,
    pub media_cache: HashMap<String, Option<(String, f32, f32)>>,
    dc_r: CharProps,
    dc_p: ParaProps,
    bg: u32,
    pub nodes: usize,
    /// Eigene Objekte aus der Begleitdatei (Kennung → Name, Art).
    pub ow_objs: Option<HashMap<String, (String, FrameKind)>>,
}

impl<'a> R<'a> {
    fn new(zip: zip::ZipArchive<Cursor<&'a [u8]>>) -> R<'a> {
        R {
            doc: Doc::default(),
            imgs: Images::new(),
            zip,
            read_total: 0,
            rels: HashMap::new(),
            part_dir: "word/".into(),
            pstyle: HashMap::new(),
            cstyle: HashMap::new(),
            tstyles: HashMap::new(),
            theme: Theme::default(),
            abs: HashMap::new(),
            nums: HashMap::new(),
            lists: HashMap::new(),
            num_seen: HashSet::new(),
            bufs: Vec::new(),
            fields: Vec::new(),
            pending_secs: Vec::new(),
            cur_link: String::new(),
            cur_ins: 0,
            cur_del: 0,
            cmt_wid: HashMap::new(),
            cmt_open: Vec::new(),
            cmt_seen: HashSet::new(),
            revs: HashMap::new(),
            bm_by_id: HashMap::new(),
            notes_fn: HashMap::new(),
            notes_en: HashMap::new(),
            vars: HashSet::new(),
            even_odd: false,
            mirror: false,
            wm: None,
            media_cache: HashMap::new(),
            dc_r: CharProps::default(),
            dc_p: ParaProps::default(),
            bg: 0,
            nodes: 0,
            ow_objs: None,
        }
    }

    // ------------------------------------------------------------ Paket

    /// Pfad innerhalb des Pakets zu einem Beziehungsziel des gerade gelesenen Teils.
    pub(super) fn resolve(&self, target: &str) -> String {
        let t = target.trim();
        let joined = if let Some(a) = t.strip_prefix('/') { a.to_string() } else { format!("{}{}", self.part_dir, t) };
        let mut parts: Vec<&str> = Vec::new();
        for s in joined.split('/') {
            match s {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        parts.join("/")
    }

    pub(super) fn read_bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        if self.read_total > MAX_TOTAL {
            return None;
        }
        let name = self.zip.file_names().filter_map(|n| n.ok()).find(|n| n.eq_ignore_ascii_case(path))?.into_owned();
        let mut e = self.zip.by_name(&name).ok()?;
        let mut buf = Vec::new();
        e.by_ref().take(MAX_PART).read_to_end(&mut buf).ok()?;
        self.read_total += buf.len() as u64;
        Some(buf)
    }

    pub(super) fn read_xml(&mut self, path: &str) -> Option<String> {
        let b = self.read_bytes(path)?;
        let s = String::from_utf8_lossy(&b).into_owned();
        Some(s.strip_prefix('\u{FEFF}').map(String::from).unwrap_or(s))
    }

    pub(super) fn parse(xml: &str) -> Option<roxmltree::Document<'_>> {
        let opt = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 4_000_000 };
        roxmltree::Document::parse_with_options(xml, opt).ok()
    }

    fn load_rels(&mut self, part: &str) -> HashMap<String, Rel> {
        let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let mut m = HashMap::new();
        if let Some(x) = self.read_xml(&path) {
            if let Some(d) = Self::parse(&x) {
                for r in d.descendants().filter(|n| n.is_element() && n.tag_name().name() == "Relationship") {
                    if let (Some(id), Some(t)) = (r.attribute("Id"), r.attribute("Target")) {
                        m.insert(id.to_string(), Rel { ty: r.attribute("Type").unwrap_or("").to_string(), target: t.to_string(), ext: r.attribute("TargetMode") == Some("External") });
                    }
                }
            }
        }
        m
    }

    /// Führt `f` mit den Beziehungen und dem Ordner eines anderen Teils aus.
    pub(super) fn in_part<T>(&mut self, part: &str, f: impl FnOnce(&mut Self) -> T) -> T {
        let rels = self.load_rels(part);
        let saved_rels = std::mem::replace(&mut self.rels, rels);
        let dir = part.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
        let saved_dir = std::mem::replace(&mut self.part_dir, dir);
        let r = f(self);
        self.rels = saved_rels;
        self.part_dir = saved_dir;
        r
    }

    fn rel_path(&self, suffix: &str) -> Option<String> {
        self.rels.values().find(|r| !r.ext && r.ty.ends_with(suffix)).map(|r| self.resolve(&r.target))
    }

    /// Bild einer Beziehung: (Dateiname im Bildspeicher, Breite, Höhe in pt).
    pub(super) fn image_of(&mut self, rid: &str) -> Option<(String, f32, f32)> {
        let rel = self.rels.get(rid)?.clone();
        if rel.ext {
            return None;
        }
        let path = self.resolve(&rel.target);
        if let Some(c) = self.media_cache.get(&path) {
            return c.clone();
        }
        let res = (|| {
            let bytes = self.read_bytes(&path)?;
            let fmt = image::guess_format(&bytes).ok()?;
            let ext = match fmt {
                image::ImageFormat::Png => "png",
                image::ImageFormat::Jpeg => "jpg",
                image::ImageFormat::Gif => "gif",
                image::ImageFormat::Bmp => "bmp",
                image::ImageFormat::WebP => "webp",
                image::ImageFormat::Tiff => "tif",
                _ => return None,
            };
            let (w, h) = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
            let hash: String = Sha256::digest(&bytes).iter().take(20).map(|b| format!("{b:02x}")).collect();
            let name = format!("img/{hash}.{ext}");
            self.imgs.entry(name.clone()).or_insert(bytes);
            Some((name, w as f32 * 0.75, h as f32 * 0.75))
        })();
        self.media_cache.insert(path, res.clone());
        res
    }

    // ------------------------------------------------------------ Zeichen- und Absatzeigenschaften

    pub(super) fn font_of(&self, c: N) -> Option<String> {
        let theme = |t: &str| -> Option<String> {
            let f = if t.starts_with("major") { &self.theme.major } else { &self.theme.minor };
            Some(f.clone()).filter(|f| !f.is_empty())
        };
        let n = wa(c, "ascii").map(String::from).or_else(|| wa(c, "asciiTheme").and_then(theme)).or_else(|| wa(c, "hAnsi").map(String::from)).or_else(|| wa(c, "hAnsiTheme").and_then(theme))?;
        Some(font_ours(&n))
    }

    pub(super) fn color_of(&self, c: N) -> Option<u32> {
        match wa(c, "val") {
            Some("auto") => Some(0),
            Some(v) if v.len() == 6 => Some(color_from_hex(v)).filter(|c| *c != 0).or(Some(0)),
            _ => wa(c, "themeColor").and_then(|t| self.theme_color(t)),
        }
    }

    pub(super) fn theme_color(&self, name: &str) -> Option<u32> {
        let key = match name {
            "text1" | "dark1" | "tx1" => "dk1",
            "background1" | "light1" | "bg1" => "lt1",
            "text2" | "dark2" | "tx2" => "dk2",
            "background2" | "light2" | "bg2" => "lt2",
            k => k,
        };
        self.theme.colors.get(key).copied().or(match key {
            "dk1" => Some(0xFF000000),
            "lt1" => Some(0xFFFFFFFF),
            "dk2" => Some(0xFF44546A),
            "lt2" => Some(0xFFE7E6E6),
            "accent1" => Some(0xFF4472C4),
            "accent2" => Some(0xFFED7D31),
            "accent3" => Some(0xFFA5A5A5),
            "accent4" => Some(0xFFFFC000),
            "accent5" => Some(0xFF5B9BD5),
            "accent6" => Some(0xFF70AD47),
            "hlink" => Some(0xFF0563C1),
            _ => None,
        })
    }

    /// Zeichenformat aus `w:rPr` (nur gesetzte Felder).
    pub(super) fn rpr(&self, r: N) -> CharProps {
        let mut p = CharProps::default();
        let mut position: Option<f64> = None;
        let mut feats: Vec<crate::ownwrite::otl::Feat> = Vec::new();
        for c in r.children().filter(|c| c.is_element()) {
            let v = wa(c, "val");
            match c.tag_name().name() {
                n @ ("ligatures" | "numForm" | "numSpacing" | "stylisticSets" | "cntxtAlts") => {
                    let ids: Vec<u16> = c.children().filter(|x| x.is_element()).filter_map(|x| wa(x, "id").and_then(|i| i.parse().ok())).collect();
                    crate::ownwrite::otl::docx_read(&mut feats, n, v, &ids);
                }
                "rFonts" => {
                    if let Some(f) = self.font_of(c) {
                        p.font = Some(f);
                    }
                }
                "b" => p.bold = Some(truthy(v)),
                "i" => p.italic = Some(truthy(v)),
                "caps" => {
                    if truthy(v) {
                        p.caps = Some(Caps::Upper);
                    } else if p.caps.is_none() {
                        p.caps = Some(Caps::None);
                    }
                }
                "smallCaps" => {
                    if truthy(v) {
                        p.caps = Some(Caps::Small);
                    } else if p.caps.is_none() {
                        p.caps = Some(Caps::None);
                    }
                }
                "strike" => {
                    if truthy(v) {
                        p.strike = Some(Strike::Single);
                    } else if p.strike.is_none() {
                        p.strike = Some(Strike::None);
                    }
                }
                "dstrike" => {
                    if truthy(v) {
                        p.strike = Some(Strike::Double);
                    } else if p.strike.is_none() {
                        p.strike = Some(Strike::None);
                    }
                }
                "outline" => p.outline = Some(truthy(v)),
                "shadow" => p.shadow = Some(truthy(v)),
                "vanish" => p.hidden = Some(truthy(v)),
                "emboss" => {
                    if truthy(v) {
                        p.relief = Some(Relief::Raised);
                    }
                }
                "imprint" => {
                    if truthy(v) {
                        p.relief = Some(Relief::Engraved);
                    }
                }
                "effect" => {
                    if v == Some("blinkBackground") {
                        p.blink = Some(true);
                    }
                }
                "bdr" => {
                    let (b, space) = border_of(c);
                    if b.visible() {
                        p.char_border = Some(b);
                        p.char_border_pad = Some(space);
                        if wa(c, "shadow").is_some_and(|s| truthy(Some(s))) {
                            // Word kennt nur „Schatten ja/nein“ (Versatz fest, Farbe = Rahmenfarbe)
                            p.char_border_shadow = Some((b.w.max(0.5) * 2.0).clamp(1.0, 4.0));
                            if (b.color >> 24) != 0 {
                                p.char_border_shadow_color = Some(b.color);
                            }
                        }
                    }
                }
                "em" => match v {
                    Some("dot") => {
                        p.emphasis = Some(Emphasis::Dot);
                        p.emphasis_below = Some(false);
                    }
                    Some("underDot") => {
                        p.emphasis = Some(Emphasis::Dot);
                        p.emphasis_below = Some(true);
                    }
                    Some("circle") => {
                        p.emphasis = Some(Emphasis::Circle);
                        p.emphasis_below = Some(false);
                    }
                    Some("comma") => {
                        p.emphasis = Some(Emphasis::Accent);
                        p.emphasis_below = Some(false);
                    }
                    _ => {}
                },
                "eastAsianLayout" => {
                    if truthy(wa(c, "combine")) {
                        p.two_lines = Some(true);
                        p.two_brackets = Some(match wa(c, "combineBrackets") {
                            Some("round") => 1,
                            Some("square") => 2,
                            Some("angle") => 3,
                            Some("curly") => 4,
                            _ => 0,
                        });
                    }
                }
                "color" => p.color = self.color_of(c),
                "spacing" => p.spacing = an(c, "val").map(|t| pt_of_tw(t).clamp(-100.0, 400.0)),
                "w" => p.scale_w = an(c, "val").map(|w| (w as f32).clamp(1.0, 600.0)),
                "kern" => p.kerning = Some(an(c, "val").unwrap_or(1.0) > 0.0),
                "position" => position = an(c, "val"),
                "sz" => p.size = an(c, "val").map(|h| ((h / 2.0) as f32).clamp(1.0, 1000.0)),
                "highlight" => {
                    if let Some(h) = v {
                        p.highlight = Some(if h == "none" { 0 } else { named_color(h) });
                    }
                }
                "shd" => {
                    if let Some(f) = wa(c, "fill").filter(|f| *f != "auto") {
                        let col = color_from_hex(f);
                        if col != 0 {
                            p.highlight = Some(col);
                        }
                    }
                }
                "u" => {
                    let k = match v.unwrap_or("single") {
                        "none" => LineKind::None,
                        "double" => LineKind::Double,
                        "thick" => LineKind::Bold,
                        "dotted" | "dottedHeavy" => LineKind::Dotted,
                        "dash" | "dashedHeavy" | "dashLong" | "dashLongHeavy" | "dotDash" | "dashDotHeavy" | "dotDotDash" | "dashDotDotHeavy" => LineKind::Dash,
                        "wave" | "wavyHeavy" | "wavyDouble" => LineKind::Wave,
                        _ => LineKind::Single,
                    };
                    p.underline = Some(k);
                    if v == Some("words") {
                        p.words_only = Some(true);
                    }
                    if let Some(col) = wa(c, "color").filter(|c| *c != "auto").map(color_from_hex).filter(|c| *c != 0) {
                        p.underline_color = Some(col);
                    }
                }
                "vertAlign" => {
                    p.pos = Some(match v {
                        Some("superscript") => VPos::Sup,
                        Some("subscript") => VPos::Sub,
                        _ => VPos::Base,
                    })
                }
                "lang" => {
                    if let Some(l) = v {
                        p.lang = Some(l.to_string());
                    }
                }
                _ => {}
            }
        }
        if p.pos.is_none() {
            if let Some(pos) = position.filter(|p| p.abs() > 0.5) {
                let size = p.size.unwrap_or(12.0).max(1.0) as f64;
                p.pos = Some(if pos > 0.0 { VPos::Sup } else { VPos::Sub });
                p.pos_raise = Some(((pos.abs() / 2.0 / size * 100.0) as f32).clamp(1.0, 200.0));
                p.pos_scale = Some(100.0);
            }
        }
        if !feats.is_empty() {
            crate::ownwrite::otl::put_props(&mut p, &feats);
        }
        p
    }

    /// Absatzformat aus `w:pPr` (ohne Vorlage, Nummerierung, Abschnitt).
    pub(super) fn ppr_props(&self, n: N) -> ParaProps {
        let mut p = ParaProps::default();
        for c in n.children().filter(|c| c.is_element()) {
            let v = wa(c, "val");
            match c.tag_name().name() {
                "bidi" => p.dir = Some(if matches!(v, Some("0" | "false" | "off")) { TextDir::Ltr } else { TextDir::Rtl }),
                "textDirection" if matches!(v, Some("tbRl" | "tbRlV" | "tbLrV")) => p.dir = Some(TextDir::Ttb),
                "jc" => {
                    p.align = Some(match v {
                        Some("center") => Align::Center,
                        Some("right") | Some("end") => Align::Right,
                        Some("both") | Some("distribute") | Some("thaiDistribute") | Some("highKashida") => Align::Justify,
                        _ => Align::Left,
                    })
                }
                "ind" => {
                    if let Some(x) = an(c, "left").or_else(|| an(c, "start")) {
                        p.indent_left = Some(pt_of_tw(x));
                    }
                    if let Some(x) = an(c, "right").or_else(|| an(c, "end")) {
                        p.indent_right = Some(pt_of_tw(x));
                    }
                    if let Some(x) = an(c, "hanging") {
                        p.indent_first = Some(-pt_of_tw(x));
                    } else if let Some(x) = an(c, "firstLine") {
                        p.indent_first = Some(pt_of_tw(x));
                    }
                }
                "spacing" => {
                    if let Some(x) = an(c, "before") {
                        p.space_before = Some(pt_of_tw(x).max(0.0));
                    }
                    if truthy(wa(c, "beforeAutospacing")) && wa(c, "beforeAutospacing").is_some() {
                        p.space_before = Some(14.0);
                    }
                    if let Some(x) = an(c, "after") {
                        p.space_after = Some(pt_of_tw(x).max(0.0));
                    }
                    if truthy(wa(c, "afterAutospacing")) && wa(c, "afterAutospacing").is_some() {
                        p.space_after = Some(14.0);
                    }
                    if let Some(l) = an(c, "line") {
                        p.line_spacing = Some(match wa(c, "lineRule") {
                            Some("exact") => LineSpacing::Fixed(pt_of_tw(l).max(1.0)),
                            Some("atLeast") => LineSpacing::AtLeast(pt_of_tw(l).max(0.0)),
                            _ => LineSpacing::Prop((l / 240.0).clamp(0.1, 20.0) as f32),
                        });
                    }
                }
                "keepNext" => p.keep_next = Some(truthy(v)),
                "suppressLineNumbers" => p.line_count = Some(!truthy(v)),
                "snapToGrid" => p.snap_grid = Some(truthy(v)),
                "keepLines" => p.keep_together = Some(truthy(v)),
                "pageBreakBefore" => {
                    if truthy(v) {
                        p.break_before = Some(Break::Page);
                    }
                }
                "widowControl" => {
                    let on = truthy(v);
                    p.orphans = Some(if on { 2 } else { 0 });
                    p.widows = Some(if on { 2 } else { 0 });
                }
                "contextualSpacing" => p.no_space_same = Some(truthy(v)),
                "suppressAutoHyphens" => p.hyphenate = Some(!truthy(v)),
                "outlineLvl" => {
                    if let Some(l) = an(c, "val") {
                        p.outline_level = Some(if l >= 9.0 { 0 } else { l as u8 + 1 });
                    }
                }
                "shd" => {
                    if let Some(f) = wa(c, "fill") {
                        p.bg = Some(if f == "auto" { 0 } else { color_from_hex(f) });
                    }
                    if let Some(fl) = shd_to_fill(wa(c, "val").unwrap_or(""), wa(c, "color").unwrap_or("auto"), wa(c, "fill").unwrap_or("auto")) {
                        p.fill = Some(fl);
                    }
                }
                "pBdr" => {
                    let mut b = Borders::default();
                    for e in c.children().filter(|e| e.is_element()) {
                        let (bd, sp) = border_of(e);
                        let shadow = wa(e, "shadow").is_some_and(|s| truthy(Some(s)));
                        match e.tag_name().name() {
                            "top" => {
                                b.t = bd;
                                b.pad[2] = sp;
                            }
                            "left" | "start" => {
                                b.l = bd;
                                b.pad[0] = sp;
                            }
                            "bottom" => {
                                b.b = bd;
                                b.pad[3] = sp;
                            }
                            "right" | "end" => {
                                b.r = bd;
                                b.pad[1] = sp;
                            }
                            _ => continue,
                        }
                        if shadow {
                            b.shadow = 2.8;
                            b.shadow_color = 0xFF808080;
                        }
                    }
                    p.borders = Some(b);
                }
                "tabs" => {
                    let mut v: Vec<Tab> = Vec::new();
                    for t in c.children().filter(|t| t.is_element() && t.tag_name().name() == "tab") {
                        let kind = match wa(t, "val") {
                            Some("center") => TabKind::Center,
                            Some("right") | Some("end") => TabKind::Right,
                            Some("decimal") => TabKind::Decimal,
                            Some("clear") | Some("bar") | Some("num") => continue,
                            _ => TabKind::Left,
                        };
                        let fill = match wa(t, "leader") {
                            Some("dot") => Some('.'),
                            Some("hyphen") => Some('-'),
                            Some("underscore") | Some("heavy") => Some('_'),
                            Some("middleDot") => Some('·'),
                            _ => None,
                        };
                        if let Some(pos) = an(t, "pos") {
                            v.push(Tab { pos: pt_of_tw(pos), kind, fill, dec: None });
                        }
                    }
                    v.sort_by(|a, b| a.pos.partial_cmp(&b.pos).unwrap_or(std::cmp::Ordering::Equal));
                    p.tabs = Some(v);
                }
                _ => {}
            }
        }
        p
    }

    fn read_ppr(&mut self, ppr: Option<N>) -> PPr {
        let mut o = PPr { style: "Standard".into(), ..Default::default() };
        let Some(n) = ppr else { return o };
        o.props = self.ppr_props(n);
        if let Some(id) = cv(n, "pStyle") {
            o.style = self.pstyle.get(id).cloned().or_else(|| para_from_word(id, id)).unwrap_or_else(|| "Standard".into());
        }
        if let Some(np) = ch(n, "numPr") {
            o.num_id = cv(np, "numId").map(String::from);
            o.ilvl = cv(np, "ilvl").and_then(|v| v.parse::<u8>().ok());
        }
        if let Some(sp) = ch(n, "sectPr") {
            o.sect = Some(self.sect_info(sp));
        }
        if let Some(fp) = ch(n, "framePr") {
            if wa(fp, "dropCap").is_some_and(|d| d != "none") {
                let gap = an(fp, "hSpace").map(pt_of_tw).unwrap_or(0.0);
                o.drop = Some((DropCap { lines: an(fp, "lines").unwrap_or(3.0).clamp(2.0, 10.0) as u8, chars: 1, word: false, gap }, true));
            }
        }
        if let Some(r) = ch(n, "rPr") {
            o.mark = self.rpr(r);
        }
        o.pbb = o.props.break_before == Some(Break::Page);
        o.props.break_before = None;
        o
    }

    // ------------------------------------------------------------ Vorlagen

    fn load_theme(&mut self) {
        let Some(path) = self.rel_path("/theme") else {
            self.theme.major = "Calibri Light".into();
            self.theme.minor = "Calibri".into();
            return;
        };
        let Some(xml) = self.read_xml(&path) else { return };
        let Some(d) = Self::parse(&xml) else { return };
        for f in d.descendants().filter(|n| n.is_element()) {
            match f.tag_name().name() {
                "majorFont" => self.theme.major = ch(f, "latin").and_then(|l| l.attribute("typeface")).unwrap_or("").to_string(),
                "minorFont" => self.theme.minor = ch(f, "latin").and_then(|l| l.attribute("typeface")).unwrap_or("").to_string(),
                "clrScheme" => {
                    for c in f.children().filter(|c| c.is_element()) {
                        let col = c.children().find(|x| x.is_element()).and_then(|x| x.attribute("val").filter(|_| x.tag_name().name() == "srgbClr").or_else(|| x.attribute("lastClr")));
                        if let Some(v) = col {
                            self.theme.colors.insert(c.tag_name().name().to_string(), color_from_hex(v));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn load_styles(&mut self) {
        let Some(path) = self.rel_path("/styles") else { return };
        let Some(xml) = self.read_xml(&path) else { return };
        let Some(d) = Self::parse(&xml) else { return };
        let root = d.root_element();
        if let Some(dd) = ch(root, "docDefaults") {
            if let Some(r) = ch(dd, "rPrDefault").and_then(|x| ch(x, "rPr")) {
                self.dc_r = self.rpr(r);
                if let Some(l) = cv(r, "lang").filter(|l| !l.is_empty()) {
                    self.doc.set.lang = l.to_string();
                }
            }
            if let Some(p) = ch(dd, "pPrDefault").and_then(|x| ch(x, "pPr")) {
                self.dc_p = self.ppr_props(p);
            }
        }
        if self.dc_r.size.is_none() {
            self.dc_r.size = Some(10.0);
        }
        let styles: Vec<N> = root.children().filter(|c| c.is_element() && c.tag_name().name() == "style").collect();
        // erster Durchgang: Namen zuordnen
        let mut kinds: HashMap<String, String> = HashMap::new();
        for s in &styles {
            let Some(id) = wa(*s, "styleId") else { continue };
            let ty = wa(*s, "type").unwrap_or("paragraph");
            let name = cv(*s, "name").unwrap_or(id);
            kinds.insert(id.to_string(), ty.to_string());
            match ty {
                "paragraph" => {
                    let default = wa(*s, "default").is_some_and(|d| truthy(Some(d)));
                    let ours = if default { "Standard".to_string() } else { para_from_word(id, name).unwrap_or_else(|| name.to_string()) };
                    self.pstyle.insert(id.to_string(), ours);
                }
                "character" => {
                    if wa(*s, "default").is_some() {
                        continue;
                    }
                    let ours = char_from_word(id, name).unwrap_or_else(|| name.to_string());
                    self.cstyle.insert(id.to_string(), ours);
                }
                _ => {}
            }
        }
        // zweiter Durchgang: Vorlagen anlegen
        for s in &styles {
            let Some(id) = wa(*s, "styleId") else { continue };
            let ty = wa(*s, "type").unwrap_or("paragraph");
            let based = cv(*s, "basedOn");
            match ty {
                "paragraph" => {
                    let name = self.pstyle.get(id).cloned().unwrap_or_default();
                    if name.is_empty() {
                        continue;
                    }
                    let mut c = ch(*s, "rPr").map(|r| self.rpr(r)).unwrap_or_default();
                    let mut p = ch(*s, "pPr").map(|r| self.ppr_props(r)).unwrap_or_default();
                    let mut parent = based.and_then(|b| self.pstyle.get(b)).cloned().filter(|b| *b != name).unwrap_or_default();
                    if kinds.get(based.unwrap_or("")).is_some_and(|k| k != "paragraph") {
                        parent.clear();
                    }
                    if parent.is_empty() {
                        let mut base_c = self.dc_r.clone();
                        base_c.apply(&c);
                        c = base_c;
                        let mut base_p = self.dc_p.clone();
                        base_p.apply(&p);
                        p = base_p;
                    }
                    // Liste
                    let heading = name.starts_with("Überschrift ") || name == "Überschrift";
                    if let Some(np) = ch(*s, "pPr").and_then(|x| ch(x, "numPr")) {
                        if let Some(nid) = cv(np, "numId") {
                            if nid == "0" {
                                p.list = Some(String::new());
                            } else if let Some(l) = self.list_of_num(nid) {
                                if heading {
                                    self.doc.set.outline_list = l;
                                } else {
                                    p.list = Some(l);
                                }
                            }
                        }
                    }
                    if heading {
                        if let Some(n) = name.strip_prefix("Überschrift ").and_then(|n| n.parse::<u8>().ok()) {
                            if p.outline_level.is_none() {
                                p.outline_level = Some(n);
                            }
                        }
                    }
                    let next = cv(*s, "next").and_then(|n| self.pstyle.get(n)).cloned().filter(|n| *n != name).unwrap_or_default();
                    let builtin = builtin();
                    let b = builtin.para_style(&name);
                    let st = ParaStyle { name: name.clone(), parent, next, c, p, cat: b.map(|b| b.cat).unwrap_or(StyleCat::Custom), user: b.is_none(), hidden: false, auto_update: false, conds: Vec::new() };
                    match self.doc.styles.para.iter_mut().find(|x| x.name == name) {
                        Some(x) => *x = st,
                        None => self.doc.styles.para.push(st),
                    }
                }
                "character" => {
                    let Some(name) = self.cstyle.get(id).cloned() else { continue };
                    // verknüpfte Zeichenvorlagen von Absatzvorlagen („Überschrift 1 Zchn“) überspringen
                    if let Some(l) = cv(*s, "link") {
                        if kinds.get(l).is_some_and(|k| k == "paragraph") {
                            continue;
                        }
                    }
                    let c = ch(*s, "rPr").map(|r| self.rpr(r)).unwrap_or_default();
                    let parent = based.and_then(|b| self.cstyle.get(b)).cloned().filter(|b| *b != name).unwrap_or_default();
                    let builtin = builtin();
                    let st = CharStyle { name: name.clone(), parent, c, user: builtin.char_style(&name).is_none(), hidden: false, auto_update: false };
                    match self.doc.styles.chr.iter_mut().find(|x| x.name == name) {
                        Some(x) => *x = st,
                        None => self.doc.styles.chr.push(st),
                    }
                }
                "table" => {
                    let mut t = TblStyle { based: based.unwrap_or("").to_string(), ..Default::default() };
                    if let Some(r) = ch(*s, "rPr") {
                        t.rpr = self.rpr(r);
                    }
                    if let Some(p) = ch(*s, "pPr") {
                        t.ppr = self.ppr_props(p);
                    }
                    if let Some(tp) = ch(*s, "tblPr") {
                        self.tbl_pr_style(tp, &mut t);
                    }
                    if let Some(tc) = ch(*s, "tcPr") {
                        t.shd = shd_of(tc);
                    }
                    for sp in s.children().filter(|c| c.is_element() && c.tag_name().name() == "tblStylePr") {
                        let Some(ty) = wa(sp, "type") else { continue };
                        let mut c = Cond::default();
                        if let Some(r) = ch(sp, "rPr") {
                            c.rpr = self.rpr(r);
                        }
                        if let Some(tc) = ch(sp, "tcPr") {
                            c.shd = shd_of(tc);
                            if let Some(b) = ch(tc, "tcBorders") {
                                c.borders = cell_borders(b);
                            }
                        }
                        t.conds.insert(ty.to_string(), c);
                    }
                    self.tstyles.insert(id.to_string(), t);
                }
                _ => {}
            }
        }
        if self.doc.styles.para_style("Standard").is_none() {
            // Datei ohne Standardvorlage: Grundwerte aus docDefaults
            let st = ParaStyle { name: "Standard".into(), c: self.dc_r.clone(), p: self.dc_p.clone(), ..Default::default() };
            self.doc.styles.para.push(st);
        }
    }

    fn tbl_pr_style(&self, tp: N, t: &mut TblStyle) {
        if let Some(b) = ch(tp, "tblBorders") {
            for e in b.children().filter(|e| e.is_element()) {
                let i = match e.tag_name().name() {
                    "top" => 0,
                    "left" | "start" => 1,
                    "bottom" => 2,
                    "right" | "end" => 3,
                    "insideH" => 4,
                    "insideV" => 5,
                    _ => continue,
                };
                t.borders[i] = Some(border_of(e).0);
            }
        }
        if let Some(m) = ch(tp, "tblCellMar") {
            t.mar = Some(mar_of(m, [5.4, 5.4, 0.0, 0.0]));
        }
        if let Some(s) = wa_shd(tp) {
            t.shd = s;
        }
    }

    // ------------------------------------------------------------ Nummerierung

    fn load_numbering(&mut self) {
        let Some(path) = self.rel_path("/numbering") else { return };
        let Some(xml) = self.read_xml(&path) else { return };
        let Some(d) = Self::parse(&xml) else { return };
        for a in d.descendants().filter(|n| n.is_element() && n.tag_name().name() == "abstractNum") {
            let Some(id) = wa(a, "abstractNumId") else { continue };
            let mut ab = Abs { name: cv(a, "name").unwrap_or("").to_string(), lvls: vec![None; 9] };
            for l in a.children().filter(|l| l.is_element() && l.tag_name().name() == "lvl") {
                let i = an(l, "ilvl").unwrap_or(0.0).clamp(0.0, 8.0) as usize;
                let ind = ch(l, "pPr").and_then(|p| ch(p, "ind"));
                ab.lvls[i] = Some(AbsLvl {
                    fmt: cv(l, "numFmt").unwrap_or("decimal").to_string(),
                    text: cv(l, "lvlText").unwrap_or("").to_string(),
                    start: cv(l, "start").and_then(|s| s.parse::<u32>().ok()).unwrap_or(1),
                    suff: cv(l, "suff").unwrap_or("tab").to_string(),
                    left: ind.and_then(|i| an(i, "left").or_else(|| an(i, "start"))).map(pt_of_tw),
                    hang: ind.and_then(|i| an(i, "hanging")).map(pt_of_tw).unwrap_or(0.0),
                    first: ind.and_then(|i| an(i, "firstLine")).map(pt_of_tw).unwrap_or(0.0),
                    jc: cv(l, "lvlJc").unwrap_or("left").to_string(),
                });
            }
            self.abs.insert(id.to_string(), ab);
        }
        for n in d.descendants().filter(|n| n.is_element() && n.tag_name().name() == "num") {
            let Some(id) = wa(n, "numId") else { continue };
            let mut inst = NumInst { abs: cv(n, "abstractNumId").unwrap_or("").to_string(), over: HashMap::new() };
            for o in n.children().filter(|o| o.is_element() && o.tag_name().name() == "lvlOverride") {
                if let (Some(l), Some(s)) = (an(o, "ilvl"), cv(o, "startOverride").and_then(|s| s.parse::<u32>().ok())) {
                    inst.over.insert(l as u8, s);
                }
            }
            self.nums.insert(id.to_string(), inst);
        }
    }

    fn list_level(l: &AbsLvl, idx: u8) -> ListLevel {
        let step = 0.635 * 28.3465;
        let mut kind = num_fmt_from_word(&l.fmt);
        let mut prefix = String::new();
        let mut suffix = String::new();
        let mut show = 1u8;
        if let NumKind::Bullet(_) = kind {
            kind = NumKind::Bullet(bullet_char(&l.text));
        } else if !matches!(kind, NumKind::None) {
            let cs: Vec<char> = l.text.chars().collect();
            let mut i = 0;
            let mut count = 0u8;
            let mut last_end = 0usize;
            let mut first_pos: Option<usize> = None;
            while i < cs.len() {
                if cs[i] == '%' && i + 1 < cs.len() && cs[i + 1].is_ascii_digit() {
                    first_pos.get_or_insert(i);
                    count += 1;
                    i += 2;
                    last_end = i;
                } else {
                    i += 1;
                }
            }
            match first_pos {
                Some(f) => {
                    prefix = cs[..f].iter().collect();
                    suffix = cs[last_end..].iter().collect();
                    show = count.clamp(1, 10);
                }
                None => {
                    // fester Text ohne Nummer
                    kind = NumKind::None;
                    prefix = l.text.clone();
                }
            }
        }
        let text_at = l.left.unwrap_or(step * (idx as f32 + 2.0));
        let label_at = if l.hang > 0.0 { text_at - l.hang } else if l.first > 0.0 { text_at + l.first } else { l.left.map(|x| x).unwrap_or(step * (idx as f32 + 1.0)) };
        ListLevel {
            kind,
            prefix,
            suffix,
            show_levels: show,
            start: l.start,
            char_style: String::new(),
            label_at: label_at.max(0.0),
            text_at: text_at.max(0.0),
            follow: match l.suff.as_str() {
                "space" => Follow::Space,
                "nothing" => Follow::Nothing,
                _ => Follow::Tab,
            },
            align: match l.jc.as_str() {
                "center" => Align::Center,
                "right" | "end" => Align::Right,
                _ => Align::Left,
            },
            ..Default::default()
        }
    }

    fn lvl_same(a: &ListLevel, b: &ListLevel) -> bool {
        a.kind == b.kind && a.prefix == b.prefix && a.suffix == b.suffix && a.show_levels == b.show_levels && a.start == b.start && a.follow == b.follow && a.align == b.align && (a.label_at - b.label_at).abs() < 1.0 && (a.text_at - b.text_at).abs() < 1.0
    }

    /// Listenvorlage zu einer Nummer-ID (`w:numId`); legt sie bei Bedarf an.
    fn list_of_num(&mut self, num_id: &str) -> Option<String> {
        let abs_id = self.nums.get(num_id)?.abs.clone();
        if let Some(n) = self.lists.get(&abs_id) {
            return Some(n.clone());
        }
        let ab = self.abs.get(&abs_id)?.clone();
        let levels: Vec<ListLevel> = (0..9u8).map(|i| Self::list_level(ab.lvls[i as usize].as_ref().unwrap_or(&AbsLvl { fmt: "decimal".into(), text: format!("%{}.", i + 1), start: 1, suff: "tab".into(), jc: "left".into(), ..Default::default() }), i)).collect();
        // gleiche Definition schon vorhanden (mitgelieferte oder bereits gelesene Vorlage)?
        let found = self.doc.styles.list.iter().find(|ls| ls.levels.len() >= 9 && (0..9).all(|i| Self::lvl_same(&ls.levels[i], &levels[i]))).map(|ls| ls.name.clone());
        let name = match found {
            Some(n) => n,
            None => {
                let name = if !ab.name.is_empty() && self.doc.styles.list_style(&ab.name).is_none() {
                    ab.name.clone()
                } else {
                    (1..).map(|i| format!("Liste {i}")).find(|n| self.doc.styles.list_style(n).is_none()).unwrap_or_else(|| "Liste".into())
                };
                self.doc.styles.list.push(ListStyle { name: name.clone(), levels, user: true, hidden: false });
                name
            }
        };
        self.lists.insert(abs_id, name.clone());
        Some(name)
    }

    // ------------------------------------------------------------ Einstellungen, Eigenschaften

    fn load_settings(&mut self) {
        let Some(path) = self.rel_path("/settings") else { return };
        let Some(xml) = self.read_xml(&path) else { return };
        let Some(d) = Self::parse(&xml) else { return };
        let r = d.root_element();
        let s = &mut self.doc.set;
        if let Some(n) = ch(r, "trackRevisions") {
            s.track = truthy(wa(n, "val"));
        }
        if let Some(n) = ch(r, "defaultTabStop") {
            if let Some(v) = an(n, "val") {
                s.tab = pt_of_tw(v).clamp(1.0, 500.0);
            }
        }
        if let Some(n) = ch(r, "documentProtection") {
            if truthy(wa(n, "enforcement")) && wa(n, "enforcement").is_some() {
                s.protect = "docx".into();
                s.protect_mode = match wa(n, "edit") {
                    Some("comments") => 1,
                    Some("trackedChanges") => 2,
                    Some("forms") => 3,
                    _ => 0,
                };
                if s.protect_mode == 2 {
                    s.track = true;
                }
            }
        }
        if let Some(n) = ch(r, "themeFontLang") {
            if let Some(v) = wa(n, "val").filter(|v| !v.is_empty()) {
                if s.lang.is_empty() || s.lang == "de-DE" {
                    s.lang = v.to_string();
                }
            }
        }
        self.even_odd = ch(r, "evenAndOddHeaders").is_some_and(|n| truthy(wa(n, "val")));
        self.mirror = ch(r, "mirrorMargins").is_some_and(|n| truthy(wa(n, "val")));
        let hy = ch(r, "autoHyphenation").is_some_and(|n| truthy(wa(n, "val")));
        if hy {
            if let Some(st) = self.doc.styles.para.iter_mut().find(|x| x.name == "Standard") {
                if st.p.hyphenate.is_none() {
                    st.p.hyphenate = Some(true);
                }
            }
        }
        for (tag, end) in [("footnotePr", false), ("endnotePr", true)] {
            if let Some(n) = ch(r, tag) {
                let ns = note_settings(n);
                self.apply_note_settings(end, ns);
                if !end && cv(n, "pos") == Some("docEnd") {
                    self.doc.set.footnotes.at_end = true;
                    self.doc.set.footnotes.per_page = false;
                }
            }
        }
    }

    fn apply_note_settings(&mut self, end: bool, ns: (NumKind, u32, bool)) {
        let t = if end { &mut self.doc.set.endnotes } else { &mut self.doc.set.footnotes };
        t.num = ns.0;
        t.start = ns.1;
        t.per_page = ns.2;
    }

    fn load_meta(&mut self) {
        let Some(x) = self.read_xml("docProps/core.xml") else { return };
        let Some(d) = Self::parse(&x) else { return };
        for n in d.root_element().children().filter(|n| n.is_element()) {
            let t = n.text().unwrap_or("").trim().to_string();
            let m = &mut self.doc.meta;
            match n.tag_name().name() {
                "title" => m.title = t,
                "subject" => m.subject = t,
                "creator" => m.author = t,
                "keywords" => m.keywords = t,
                "description" => m.description = t,
                "created" => m.created = iso(&t),
                "modified" => m.modified = iso(&t),
                _ => {}
            }
        }
        if let Some(x) = self.read_xml("docProps/custom.xml") {
            if let Some(d) = Self::parse(&x) {
                for p in d.descendants().filter(|n| n.is_element() && n.tag_name().name() == "property") {
                    if let Some(name) = p.attribute("name") {
                        let v = p.children().find(|c| c.is_element()).and_then(|c| c.text()).unwrap_or("").to_string();
                        self.doc.meta.custom.push((name.to_string(), v));
                    }
                }
            }
        }
    }

    /// Literaturquellen aus benutzerdefiniertem XML (`b:Sources`).
    fn load_sources(&mut self) {
        let names: Vec<String> = self.rels.values().filter(|r| !r.ext && r.ty.ends_with("/customXml")).map(|r| self.resolve(&r.target)).collect();
        for p in names {
            let Some(x) = self.read_xml(&p) else { continue };
            let Some(d) = Self::parse(&x) else { continue };
            if d.root_element().tag_name().name() != "Sources" {
                continue;
            }
            for s in d.root_element().children().filter(|c| c.is_element() && c.tag_name().name() == "Source") {
                let t = |n: &str| ch(s, n).and_then(|c| c.text()).unwrap_or("").trim().to_string();
                let author = s
                    .descendants()
                    .filter(|p| p.is_element() && p.tag_name().name() == "Person")
                    .map(|p| {
                        let f = ch(p, "First").and_then(|c| c.text()).unwrap_or("").trim();
                        let l = ch(p, "Last").and_then(|c| c.text()).unwrap_or("").trim();
                        format!("{f} {l}").trim().to_string()
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                let id = self.doc.id();
                self.doc.sources.push(Source { id, key: t("Tag"), kind: t("SourceType"), author, title: t("Title"), year: t("Year"), publisher: t("Publisher"), place: t("City"), pages: t("Pages"), url: t("URL"), ..Source::default()});
            }
        }
    }

    // ------------------------------------------------------------ Kommentare, Noten, Änderungen

    fn load_comments(&mut self) {
        let Some(path) = self.rel_path("/comments") else { return };
        let Some(xml) = self.read_xml(&path) else { return };
        let Some(d) = Self::parse(&xml) else { return };
        // commentsExtended: Absatz-ID → (Eltern-Absatz-ID, erledigt)
        let mut ext: HashMap<String, (Option<String>, bool)> = HashMap::new();
        let ext_path = self.rels.values().find(|r| !r.ext && r.ty.ends_with("/commentsExtended")).map(|r| self.resolve(&r.target));
        if let Some(ep) = ext_path {
            if let Some(ex) = self.read_xml(&ep) {
                if let Some(ed) = Self::parse(&ex) {
                    for c in ed.descendants().filter(|n| n.is_element() && n.tag_name().name() == "commentEx") {
                        if let Some(pid) = wa(c, "paraId") {
                            ext.insert(pid.to_string(), (wa(c, "paraIdParent").map(String::from), wa(c, "done").is_some_and(|v| truthy(Some(v)))));
                        }
                    }
                }
            }
        }
        struct Raw {
            wid: String,
            author: String,
            time: String,
            text: String,
            pid: Option<String>,
        }
        let mut raws: Vec<Raw> = Vec::new();
        for c in d.root_element().children().filter(|n| n.is_element() && n.tag_name().name() == "comment") {
            let Some(wid) = wa(c, "id") else { continue };
            let pid = c.children().filter(|p| p.is_element() && p.tag_name().name() == "p").last().and_then(|p| wa(p, "paraId")).map(String::from);
            raws.push(Raw { wid: wid.to_string(), author: wa(c, "author").unwrap_or("").to_string(), time: iso(wa(c, "date").unwrap_or("")), text: marked_text(c), pid });
        }
        let by_pid: HashMap<String, usize> = raws.iter().enumerate().filter_map(|(i, r)| r.pid.clone().map(|p| (p, i))).collect();
        let parent_of = |i: usize| -> Option<usize> { raws[i].pid.as_ref().and_then(|p| ext.get(p)).and_then(|(par, _)| par.as_ref()).and_then(|p| by_pid.get(p)).copied().filter(|j| *j != i) };
        let mut our: HashMap<usize, u32> = HashMap::new();
        for i in 0..raws.len() {
            if parent_of(i).is_none() {
                let id = self.doc.id();
                let done = raws[i].pid.as_ref().and_then(|p| ext.get(p)).map(|e| e.1).unwrap_or(false);
                self.doc.comments.push(Comment { id, author: raws[i].author.clone(), time: raws[i].time.clone(), text: raws[i].text.clone(), replies: Vec::new(), done });
                our.insert(i, id);
                self.cmt_wid.insert(raws[i].wid.clone(), (id, false));
            }
        }
        for i in 0..raws.len() {
            if let Some(mut p) = parent_of(i) {
                // Antwort auf Antwort: bis zum Hauptkommentar hochgehen (begrenzt)
                for _ in 0..8 {
                    match parent_of(p) {
                        Some(q) => p = q,
                        None => break,
                    }
                }
                if let Some(pid) = our.get(&p).copied() {
                    if let Some(c) = self.doc.comments.iter_mut().find(|c| c.id == pid) {
                        c.replies.push(Reply { author: raws[i].author.clone(), time: raws[i].time.clone(), text: raws[i].text.clone() });
                    }
                    self.cmt_wid.insert(raws[i].wid.clone(), (pid, true));
                }
            }
        }
    }

    pub(super) fn rev_id(&mut self, n: N) -> u32 {
        let author = wa(n, "author").unwrap_or("").to_string();
        let time = iso(wa(n, "date").unwrap_or(""));
        let key = (author.clone(), time.clone());
        if let Some(i) = self.revs.get(&key) {
            return *i;
        }
        let id = self.doc.id();
        self.doc.revs.push(Rev { id, author, time, comment: String::new() });
        self.revs.insert(key, id);
        id
    }

    fn load_notes(&mut self, end: bool) {
        let Some(path) = self.rel_path(if end { "/endnotes" } else { "/footnotes" }) else { return };
        let Some(xml) = self.read_xml(&path) else { return };
        let Some(d) = Self::parse(&xml) else { return };
        let tag = if end { "endnote" } else { "footnote" };
        self.in_part(&path, |r| {
            for n in d.root_element().children().filter(|c| c.is_element() && c.tag_name().name() == tag) {
                if wa(n, "type").is_some_and(|t| t != "normal") {
                    continue;
                }
                let Some(wid) = wa(n, "id") else { continue };
                let blocks = r.blocks(n, 1);
                let mut st = Story { blocks };
                st.fix();
                // führendes Leerzeichen hinter dem Notenzeichen entfernen
                if let Some(Block::Para(p)) = st.blocks.first_mut() {
                    let p = Arc::make_mut(p);
                    if let Some(run) = p.runs.first_mut() {
                        if run.a.inl.is_none() && run.t.starts_with(' ') {
                            run.t.remove(0);
                        }
                    }
                    p.normalize();
                }
                let sid = r.doc.id();
                r.doc.stories.insert(sid, st);
                let nid = r.doc.id();
                r.doc.notes.insert(nid, Note { end, story: sid, label: String::new() });
                if end {
                    r.notes_en.insert(wid.to_string(), nid);
                } else {
                    r.notes_fn.insert(wid.to_string(), nid);
                }
            }
        });
    }

    // ------------------------------------------------------------ Blöcke

    /// Liest die Blockkinder (Absätze, Tabellen, Steuerelemente) von `parent` in einen eigenen Puffer.
    pub(super) fn blocks(&mut self, parent: N, depth: usize) -> Vec<Block> {
        self.buf_blocks(parent, depth).blocks
    }

    pub(super) fn buf_blocks(&mut self, parent: N, depth: usize) -> Buf {
        if depth > MAX_DEPTH {
            return Buf::default();
        }
        self.bufs.push(Buf::default());
        let saved = std::mem::take(&mut self.fields);
        self.block_children(parent, depth);
        self.fields = saved;
        self.bufs.pop().unwrap_or_default()
    }

    fn block_children(&mut self, parent: N, depth: usize) {
        for c in parent.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "p" => self.para(c, depth),
                "tbl" => self.table(c, depth),
                "sdt" => {
                    if let Some(content) = ch(c, "sdtContent") {
                        self.block_children(content, depth);
                    }
                }
                "sdtContent" | "customXml" | "ins" | "del" | "moveTo" | "moveFrom" | "smartTag" => self.block_children(c, depth),
                "AlternateContent" => {
                    if let Some(x) = alt_choice(c) {
                        self.block_children(x, depth);
                    }
                }
                _ => {}
            }
        }
    }

    pub(super) fn push_block(&mut self, b: Block) {
        if let Some(buf) = self.bufs.last_mut() {
            buf.blocks.push(b);
        }
        self.settle_sections();
    }

    /// Fertige Verzeichnis-Bereiche (Felder, die im letzten Absatz endeten) den Blöcken zuweisen.
    fn settle_sections(&mut self) {
        let depth = self.bufs.len();
        let mut i = 0;
        while i < self.pending_secs.len() {
            if self.pending_secs[i].0 != depth || self.pending_secs[i].2.kind == IndexKind::Toc && false {
                i += 1;
                continue;
            }
            let (_, start, def) = self.pending_secs.remove(i);
            let id = self.doc.id();
            let Some(buf) = self.bufs.last_mut() else { continue };
            let mut end = buf.blocks.len();
            // leerer Schlussabsatz, der nur das Feldende trug
            if end > start + 1 && buf.blocks.last().and_then(Block::as_para).is_some_and(|p| p.is_empty() && p.sec == 0) {
                buf.blocks.pop();
                end -= 1;
            }
            if end <= start {
                continue;
            }
            for b in &mut buf.blocks[start..end] {
                match b {
                    Block::Para(p) => {
                        if p.sec == 0 {
                            Arc::make_mut(p).sec = id;
                        }
                    }
                    Block::Table(t) => {
                        if t.sec == 0 {
                            Arc::make_mut(t).sec = id;
                        }
                    }
                }
            }
            self.doc.sections.insert(id, Section { name: String::new(), protect: def.protect, index: Some(def), ..Default::default() });
        }
    }

    fn para(&mut self, p: N, depth: usize) {
        let ppr = self.read_ppr(ch(p, "pPr"));
        let mut pb = PB::default();
        self.nodes += 1;
        if self.nodes > 3_000_000 {
            return;
        }
        self.para_children(&mut pb, p, depth);
        let mut segs = std::mem::take(&mut pb.segs);
        segs.push((pb.brk, std::mem::take(&mut pb.cur)));
        let n = segs.len();
        let had_break = pb.had_break;
        let mut carry = self.bufs.last_mut().map(|b| std::mem::take(&mut b.pending)).unwrap_or_default();
        let mut created = 0;
        for (k, (b, runs)) in segs.into_iter().enumerate() {
            if b != Break::None {
                carry = b;
            }
            if k == 0 && ppr.pbb {
                carry = Break::Page;
            }
            let empty = runs.iter().all(|r| r.t.is_empty() && r.a.inl.is_none());
            if had_break && empty && n > 1 {
                continue;
            }
            let mut para = Para { style: ppr.style.clone(), p: ppr.props.clone(), runs, ..Default::default() };
            if para.runs.is_empty() {
                para.runs.push(Run::default());
            }
            if carry != Break::None {
                para.p.break_before = Some(carry);
                carry = Break::None;
            }
            if created == 0 {
                self.apply_numbering(&mut para, &ppr);
            } else if let Some(l) = para.p.list.clone() {
                para.p.list = Some(l);
            }
            if para.is_empty() && para.runs[0].a.inl.is_none() && !ppr.mark.is_empty() {
                para.runs[0].a.p = ppr.mark.clone();
            }
            // Initialen: ein Absatz nur mit dem Buchstaben (Rahmen) wird dem nächsten Absatz vorangestellt
            if let Some((dc, _)) = &ppr.drop {
                let text = para.text();
                if created == 0 && !text.is_empty() && text.chars().count() <= 8 && !text.contains(OBJ) && ppr.sect.is_none() {
                    if let Some(buf) = self.bufs.last_mut() {
                        buf.dropcap = Some((text, *dc));
                    }
                    created += 1;
                    continue;
                }
            }
            if let Some((text, mut dc)) = self.bufs.last_mut().and_then(|b| b.dropcap.take()) {
                let a = para.runs.first().map(|r| r.a.for_typing()).unwrap_or_default();
                dc.chars = text.chars().count().clamp(1, 8) as u8;
                para.runs.insert(0, Run::new(&text, a));
                para.p.drop_cap = Some(dc);
            }
            para.normalize();
            created += 1;
            self.push_block(Block::para(para));
        }
        if let Some(buf) = self.bufs.last_mut() {
            buf.pending = carry;
            if let Some(s) = ppr.sect {
                let end = buf.blocks.len();
                buf.marks.push((end, s));
            }
        }
    }

    fn apply_numbering(&mut self, para: &mut Para, ppr: &PPr) {
        if let Some(lv) = ppr.ilvl {
            para.level = lv.min(9);
        }
        match ppr.num_id.as_deref() {
            Some("0") => {
                para.p.list = Some(String::new());
            }
            Some(id) => {
                if let Some(name) = self.list_of_num(id) {
                    para.p.list = Some(name);
                    if self.num_seen.insert(id.to_string()) {
                        if let Some(v) = self.nums.get(id).and_then(|n| n.over.get(&para.level.min(8)).copied()) {
                            para.restart = v.max(1);
                        }
                    }
                }
            }
            None => {}
        }
    }

    // ------------------------------------------------------------ Läufe

    pub(super) fn attr_of(&mut self, run: N) -> Attr {
        let mut a = Attr::default();
        if let Some(r) = ch(run, "rPr") {
            a.p = self.rpr(r);
            if let Some(id) = cv(r, "rStyle") {
                if let Some(n) = self.cstyle.get(id).cloned().or_else(|| char_from_word(id, id)) {
                    if self.doc.styles.char_style(&n).is_some() {
                        a.cs = n;
                    }
                }
            }
            if let Some(c) = ch(r, "rPrChange") {
                a.fmt = self.rev_id(c);
            }
        }
        a
    }

    /// Hängt einen Lauf an den Absatz, dabei gelten Link, Änderung, Kommentar und offene Felder.
    pub(super) fn push_run(&mut self, pb: &mut PB, mut run: Run) {
        let link = self.fields.iter().rev().find(|f| f.result && f.link.is_some()).and_then(|f| f.link.clone());
        if run.a.link.is_empty() {
            if !self.cur_link.is_empty() {
                run.a.link = self.cur_link.clone();
            } else if let Some(l) = link {
                run.a.link = l;
            }
        }
        if run.a.ins == 0 {
            run.a.ins = self.cur_ins;
        }
        if run.a.del == 0 {
            run.a.del = self.cur_del;
        }
        if run.a.cmt == 0 {
            if let Some((_, id)) = self.cmt_open.last() {
                run.a.cmt = *id;
            }
        }
        if run.a.link == "" {
        } else if run.a.cs == "Internetverknüpfung" {
            run.a.cs.clear();
        }
        for f in self.fields.iter_mut().rev() {
            if f.capture && f.result {
                f.runs.push(run);
                return;
            }
        }
        if self.fields.iter().any(|f| f.discard()) {
            return;
        }
        pb.cur.push(run);
    }

    fn run(&mut self, pb: &mut PB, r: N, depth: usize) {
        let attr = self.attr_of(r);
        let mut text = String::new();
        self.run_children(pb, r, &attr, &mut text, depth);
        self.flush(pb, &mut text, &attr);
    }

    pub(super) fn flush(&mut self, pb: &mut PB, text: &mut String, attr: &Attr) {
        if !text.is_empty() {
            let t = std::mem::take(text);
            self.push_run(pb, Run::new(&t, attr.clone()));
        }
    }

    pub(super) fn push_inline(&mut self, pb: &mut PB, i: Inline, attr: &Attr) {
        let mut a = attr.clone();
        a.inl = None;
        self.push_run(pb, Run::inline(i, a));
    }

    fn run_children(&mut self, pb: &mut PB, r: N, attr: &Attr, text: &mut String, depth: usize) {
        for c in r.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "t" | "delText" => text.push_str(c.text().unwrap_or("")),
                "tab" | "ptab" => text.push('\t'),
                "cr" => text.push(LINE_BREAK),
                "br" => match wa(c, "type") {
                    Some("page") => {
                        self.flush(pb, text, attr);
                        pb.brk(Break::Page);
                    }
                    Some("column") => {
                        self.flush(pb, text, attr);
                        pb.brk(Break::Column);
                    }
                    _ => {
                        let clear = match wa(c, "clear") {
                            Some("left") => BreakClear::Left,
                            Some("right") => BreakClear::Right,
                            Some("all") => BreakClear::All,
                            _ => BreakClear::None,
                        };
                        if clear == BreakClear::None {
                            text.push(LINE_BREAK);
                        } else {
                            // Zeilenumbruch mit „Leeren“ als eigener Lauf
                            self.flush(pb, text, attr);
                            let mut a2 = attr.clone();
                            a2.p.break_clear = Some(clear);
                            text.push(LINE_BREAK);
                            self.flush(pb, text, &a2);
                        }
                    }
                },
                "noBreakHyphen" => text.push('\u{2011}'),
                "softHyphen" => text.push('\u{AD}'),
                "sym" => text.push(sym_char(wa(c, "font").unwrap_or(""), wa(c, "char").unwrap_or(""))),
                "fldChar" => {
                    self.flush(pb, text, attr);
                    self.fld_char(pb, c, attr);
                }
                "instrText" | "delInstrText" => self.fld_instr(c.text().unwrap_or("")),
                "footnoteReference" | "endnoteReference" => {
                    self.flush(pb, text, attr);
                    let end = c.tag_name().name() == "endnoteReference";
                    let id = wa(c, "id").unwrap_or("");
                    let nid = if end { self.notes_en.get(id) } else { self.notes_fn.get(id) }.copied();
                    if let Some(nid) = nid {
                        if wa(c, "customMarkFollows").is_some_and(|v| truthy(Some(v))) {
                            // eigenes Zeichen: der folgende Text im Lauf ist das Zeichen
                            let label: String = r.children().filter(|x| x.is_element() && x.tag_name().name() == "t").filter_map(|x| x.text()).collect();
                            if let Some(n) = self.doc.notes.get_mut(&nid) {
                                n.label = label;
                            }
                            self.push_inline(pb, Inline::Note(nid), attr);
                            return;
                        }
                        self.push_inline(pb, Inline::Note(nid), attr);
                    }
                }
                "commentReference" => {
                    self.flush(pb, text, attr);
                    let wid = wa(c, "id").unwrap_or("").to_string();
                    if let Some((id, reply)) = self.cmt_wid.get(&wid).copied() {
                        if !reply && !self.cmt_seen.contains(&wid) {
                            self.cmt_seen.insert(wid);
                            self.push_inline(pb, Inline::Comment(id), attr);
                        }
                    }
                }
                "drawing" => {
                    self.flush(pb, text, attr);
                    self.drawing(pb, c, attr, depth);
                }
                "pict" | "object" => {
                    self.flush(pb, text, attr);
                    self.pict(pb, c, attr, depth);
                }
                "pgNum" => {
                    self.flush(pb, text, attr);
                    self.push_inline(pb, Inline::Field(Field::PageNumber { offset: 0 }), attr);
                }
                "ruby" => {
                    if let Some(b) = ch(c, "rubyBase") {
                        for x in b.children().filter(|x| x.is_element() && x.tag_name().name() == "r") {
                            let a2 = self.attr_of(x);
                            let mut t2 = String::new();
                            self.run_children(pb, x, &a2, &mut t2, depth);
                            self.flush(pb, &mut t2, &a2);
                        }
                    }
                }
                "AlternateContent" => {
                    if let Some(x) = alt_choice(c) {
                        self.run_children(pb, x, attr, text, depth);
                    }
                }
                _ => {}
            }
        }
    }

    /// Kinder eines Absatzes (oder eines Hyperlinks, Änderungsbereichs …).
    pub(super) fn para_children(&mut self, pb: &mut PB, p: N, depth: usize) {
        for c in p.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "r" => self.run(pb, c, depth),
                "hyperlink" => {
                    let saved = std::mem::take(&mut self.cur_link);
                    let link = if let Some(a) = wa(c, "anchor") {
                        format!("#{a}")
                    } else if let Some(rid) = ra(c, "id") {
                        self.rels.get(rid).map(|r| r.target.clone()).unwrap_or_default()
                    } else {
                        String::new()
                    };
                    self.cur_link = link;
                    self.para_children(pb, c, depth);
                    self.cur_link = saved;
                }
                "fldSimple" => {
                    let a = ch(c, "r").map(|r| self.attr_of(r)).unwrap_or_default();
                    self.begin_field(wa(c, "instr").unwrap_or(""), &a, false);
                    self.para_children(pb, c, depth);
                    self.end_field(pb);
                }
                "ins" | "moveTo" => {
                    let saved = self.cur_ins;
                    self.cur_ins = self.rev_id(c);
                    self.para_children(pb, c, depth);
                    self.cur_ins = saved;
                }
                "del" | "moveFrom" => {
                    let saved = self.cur_del;
                    self.cur_del = self.rev_id(c);
                    self.para_children(pb, c, depth);
                    self.cur_del = saved;
                }
                "bookmarkStart" => {
                    let (Some(id), Some(name)) = (wa(c, "id"), wa(c, "name")) else { continue };
                    if name == "_GoBack" {
                        continue;
                    }
                    self.bm_by_id.insert(id.to_string(), name.to_string());
                    let a = Attr::default();
                    self.push_inline(pb, Inline::Bookmark(name.to_string()), &a);
                }
                "bookmarkEnd" => {
                    if let Some(name) = wa(c, "id").and_then(|id| self.bm_by_id.get(id)).cloned() {
                        let a = Attr::default();
                        self.push_inline(pb, Inline::BookmarkEnd(name), &a);
                    }
                }
                "commentRangeStart" => {
                    let wid = wa(c, "id").unwrap_or("").to_string();
                    if let Some((id, false)) = self.cmt_wid.get(&wid).copied() {
                        self.cmt_seen.insert(wid.clone());
                        self.cmt_open.push((wid, id));
                    }
                }
                "commentRangeEnd" => {
                    let wid = wa(c, "id").unwrap_or("");
                    self.cmt_open.retain(|(w, _)| w != wid);
                }
                "sdt" => self.sdt_inline(pb, c, depth),
                "sdtContent" | "smartTag" | "customXml" | "dir" | "bdo" => self.para_children(pb, c, depth),
                "oMath" | "oMathPara" => self.math(pb, c),
                "AlternateContent" => {
                    if let Some(x) = alt_choice(c) {
                        self.para_children(pb, x, depth);
                    }
                }
                _ => {}
            }
        }
    }

    /// Inhaltssteuerelement im Text.
    fn sdt_inline(&mut self, pb: &mut PB, c: N, depth: usize) {
        let Some(content) = ch(c, "sdtContent") else { return };
        let pr = ch(c, "sdtPr");
        let kind = pr.and_then(|p| {
            p.children().filter(|x| x.is_element()).find_map(|x| match x.tag_name().name() {
                "text" => Some(if wa(x, "multiLine").is_some_and(|v| truthy(Some(v))) { ControlKind::Rich } else { ControlKind::Text }),
                "comboBox" => Some(ControlKind::Combo),
                "dropDownList" => Some(ControlKind::List),
                "date" => Some(ControlKind::Date),
                "checkbox" => Some(ControlKind::Check),
                _ => None,
            })
        });
        let Some(kind) = kind else {
            self.para_children(pb, content, depth);
            return;
        };
        let pr = pr.unwrap_or(c);
        let value_text: String = content.descendants().filter(|d| d.is_element() && matches!(d.tag_name().name(), "t" | "delText")).filter_map(|d| d.text()).collect();
        let attr = content.descendants().find(|d| d.is_element() && d.tag_name().name() == "r").map(|r| self.attr_of(r)).unwrap_or_default();
        if ch(pr, "showingPlcHdr").is_some() && kind != ControlKind::Check {
            self.push_inline(pb, Inline::Field(Field::Placeholder { hint: value_text, kind: PlaceholderKind::Text }), &attr);
            return;
        }
        let mut ctl = Control { kind, name: cv(pr, "tag").unwrap_or("").to_string(), label: cv(pr, "alias").unwrap_or("").to_string(), value: value_text, ..Default::default() };
        for li in pr.descendants().filter(|d| d.is_element() && d.tag_name().name() == "listItem") {
            if let Some(t) = wa(li, "displayText").or_else(|| wa(li, "value")) {
                ctl.items.push(t.to_string());
            }
        }
        if ch(pr, "lock").and_then(|l| wa(l, "val")).is_some_and(|v| v.contains("ContentLocked") || v == "sdtContentLocked") {
            ctl.readonly = true;
        }
        if kind == ControlKind::Check {
            let on = pr.descendants().find(|d| d.is_element() && d.tag_name().name() == "checked").and_then(|d| wa(d, "val")).is_some_and(|v| truthy(Some(v)) && v != "0");
            ctl.value = if on { "1".into() } else { "0".into() };
        }
        self.push_inline(pb, Inline::Control(ctl), &attr);
    }

    // ------------------------------------------------------------ Tabellen

    fn cell_story(&mut self, tc: N, depth: usize) -> u32 {
        let blocks = self.blocks(tc, depth + 1);
        let mut st = Story { blocks };
        if st.blocks.is_empty() {
            st.blocks.push(Block::para(Para::new("Standard")));
        }
        st.fix();
        let id = self.doc.id();
        self.doc.stories.insert(id, st);
        id
    }

    fn empty_story(&mut self) -> u32 {
        let id = self.doc.id();
        self.doc.stories.insert(id, Story::with_style("Standard"));
        id
    }

    fn table(&mut self, tbl: N, depth: usize) {
        if depth >= MAX_DEPTH {
            return;
        }
        struct Raw {
            cell: Cell,
            vm: u8, // 0 keine, 1 Anfang, 2 Fortsetzung
            bord: [Option<Border>; 4],
            shd: Option<u32>,
            pad: Option<[f32; 4]>,
        }
        let tpr = ch(tbl, "tblPr");
        let mut tstyle = TblStyle::default();
        let mut look = (true, false, false, false, false, false); // firstRow, lastRow, firstCol, lastCol, noHBand, noVBand
        if let Some(tp) = tpr {
            if let Some(sid) = cv(tp, "tblStyle") {
                tstyle = self.resolve_tbl_style(sid);
            }
            if let Some(l) = ch(tp, "tblLook") {
                let flag = |name: &str, bit: u32| -> bool {
                    match wa(l, name) {
                        Some(v) => truthy(Some(v)),
                        None => an(l, "val").map(|v| (v as u32) & bit != 0).unwrap_or(false),
                    }
                };
                look = (flag("firstRow", 0x20), flag("lastRow", 0x40), flag("firstColumn", 0x80), flag("lastColumn", 0x100), flag("noHBand", 0x200), flag("noVBand", 0x400));
            }
        }
        // Tabelleneigenschaften
        let mut props = TableProps::default();
        let mut tborders = tstyle.borders.clone();
        let mut cell_mar = tstyle.mar.unwrap_or([5.4, 5.4, 0.0, 0.0]);
        let mut tbl_shd = tstyle.shd;
        if let Some(tp) = tpr {
            let mut tmp = TblStyle { borders: tborders.clone(), mar: Some(cell_mar), shd: tbl_shd, ..Default::default() };
            self.tbl_pr_style(tp, &mut tmp);
            tborders = tmp.borders;
            cell_mar = tmp.mar.unwrap_or(cell_mar);
            tbl_shd = tmp.shd;
            let ind = ch(tp, "tblInd").and_then(|i| an(i, "w")).map(pt_of_tw).unwrap_or(0.0);
            props.align = match cv(tp, "jc") {
                Some("center") => TableAlign::Center,
                Some("right") | Some("end") => TableAlign::Right,
                _ if ind.abs() > 0.5 => TableAlign::FromLeft,
                _ => TableAlign::Left,
            };
            if ind.abs() > 0.5 {
                props.margin_l = ind;
            }
            if let Some(c) = cv(tp, "tblCaption") {
                props.name = c.to_string();
            }
        }
        props.bg = if tpr.and_then(wa_shd).is_some() { tbl_shd } else { 0 };
        props.collapse = true;
        // Raster
        let mut cols: Vec<f32> = Vec::new();
        if let Some(g) = ch(tbl, "tblGrid") {
            for gc in g.children().filter(|c| c.is_element() && c.tag_name().name() == "gridCol") {
                cols.push(an(gc, "w").map(pt_of_tw).unwrap_or(0.0).max(0.0));
                if cols.len() >= 200 {
                    break;
                }
            }
        }
        let rows_n: Vec<N> = tbl.children().filter(|c| c.is_element() && c.tag_name().name() == "tr").collect();
        let mut raws: Vec<Vec<Raw>> = Vec::new();
        let mut rows_meta: Vec<(RowHeight, bool, bool)> = Vec::new();
        for tr in rows_n.iter() {
            let mut line: Vec<Raw> = Vec::new();
            let trpr = ch(*tr, "trPr");
            let mut h = RowHeight::Auto;
            let mut no_split = false;
            let mut header = false;
            let mut grid_before = 0usize;
            let mut grid_after = 0usize;
            if let Some(tp) = trpr {
                if let Some(x) = ch(tp, "trHeight") {
                    if let Some(v) = an(x, "val") {
                        h = match wa(x, "hRule") {
                            Some("exact") => RowHeight::Fixed(pt_of_tw(v).max(1.0)),
                            Some("auto") => RowHeight::Auto,
                            _ => RowHeight::AtLeast(pt_of_tw(v).max(0.0)),
                        };
                    }
                }
                no_split = ch(tp, "cantSplit").is_some_and(|c| truthy(wa(c, "val")));
                header = ch(tp, "tblHeader").is_some_and(|c| truthy(wa(c, "val")));
                grid_before = cv(tp, "gridBefore").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(200);
                grid_after = cv(tp, "gridAfter").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(200);
            }
            for _ in 0..grid_before {
                let s = self.empty_story();
                let mut cp = CellProps::default();
                cp.t = Border::NONE;
                cp.b = Border::NONE;
                cp.l = Border::NONE;
                cp.r = Border::NONE;
                line.push(Raw { cell: Cell { story: s, p: cp, ..Default::default() }, vm: 0, bord: [Some(Border::NONE); 4], shd: None, pad: None });
            }
            let tcs: Vec<N> = tr.children().filter(|c| c.is_element()).flat_map(|c| if c.tag_name().name() == "sdt" { ch(c, "sdtContent").map(|x| x.children().filter(|y| y.is_element() && y.tag_name().name() == "tc").collect::<Vec<_>>()).unwrap_or_default() } else if c.tag_name().name() == "tc" { vec![c] } else { vec![] }).collect();
            for tc in tcs {
                if line.len() >= 200 {
                    break;
                }
                let pr = ch(tc, "tcPr");
                let span = pr.and_then(|p| cv(p, "gridSpan")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 200);
                let vm = match pr.and_then(|p| ch(p, "vMerge")) {
                    Some(v) if wa(v, "val") == Some("restart") => 1,
                    Some(_) => 2,
                    None => 0,
                };
                let hm = pr.and_then(|p| ch(p, "hMerge")).map(|v| wa(v, "val") != Some("restart")).unwrap_or(false);
                let mut cp = CellProps::default();
                let mut bord: [Option<Border>; 4] = [None; 4];
                let mut shd = None;
                let mut pad = None;
                if let Some(p) = pr {
                    if let Some(b) = ch(p, "tcBorders") {
                        bord = cell_borders(b);
                    }
                    if let Some(s) = wa_shd(p) {
                        shd = Some(s);
                    }
                    if let Some(sh) = ch(p, "shd") {
                        if let Some(fl) = shd_to_fill(wa(sh, "val").unwrap_or(""), wa(sh, "color").unwrap_or("auto"), wa(sh, "fill").unwrap_or("auto")) {
                            cp.fill = fl;
                        }
                    }
                    if let Some(m) = ch(p, "tcMar") {
                        pad = Some(mar_of(m, cell_mar));
                    }
                    cp.valign = match cv(p, "vAlign") {
                        Some("center") => VAlign::Center,
                        Some("bottom") => VAlign::Bottom,
                        _ => VAlign::Top,
                    };
                    cp.rot = match cv(p, "textDirection") {
                        Some("btLr") => 90,
                        Some("tbRl" | "tbRlV") => 270,
                        _ => 0,
                    };
                }
                if hm {
                    // Fortsetzung einer waagerecht verbundenen Zelle
                    if let Some(last) = line.last_mut() {
                        last.cell.cs = last.cell.cs.saturating_add(1);
                    }
                    let s = self.empty_story();
                    line.push(Raw { cell: Cell { story: s, covered: true, ..Default::default() }, vm: 0, bord: [None; 4], shd: None, pad: None });
                    continue;
                }
                let story = if vm == 2 {
                    self.empty_story()
                } else {
                    self.cell_story(tc, depth)
                };
                let cell = Cell { story, cs: span as u16, rs: 1, covered: vm == 2, p: cp };
                line.push(Raw { cell, vm, bord, shd, pad });
                for _ in 1..span {
                    let s = self.empty_story();
                    line.push(Raw { cell: Cell { story: s, covered: true, ..Default::default() }, vm: 0, bord: [None; 4], shd: None, pad: None });
                }
            }
            for _ in 0..grid_after {
                let s = self.empty_story();
                let mut cp = CellProps::default();
                cp.t = Border::NONE;
                cp.b = Border::NONE;
                cp.l = Border::NONE;
                cp.r = Border::NONE;
                line.push(Raw { cell: Cell { story: s, p: cp, ..Default::default() }, vm: 0, bord: [Some(Border::NONE); 4], shd: None, pad: None });
            }
            raws.push(line);
            rows_meta.push((h, no_split, header));
        }
        if raws.is_empty() {
            return;
        }
        let ncols = raws.iter().map(|r| r.len()).max().unwrap_or(1).max(cols.len()).max(1);
        // Spaltenbreiten ergänzen
        if cols.len() < ncols {
            let known: f32 = cols.iter().sum();
            let fill = if cols.is_empty() { 72.0 } else { (known / cols.len() as f32).max(18.0) };
            while cols.len() < ncols {
                cols.push(fill);
            }
        }
        // Zeilen auffüllen
        for line in raws.iter_mut() {
            while line.len() < ncols {
                let s = self.empty_story();
                let mut cp = CellProps::default();
                cp.t = Border::NONE;
                cp.b = Border::NONE;
                cp.l = Border::NONE;
                cp.r = Border::NONE;
                line.push(Raw { cell: Cell { story: s, p: cp, ..Default::default() }, vm: 0, bord: [Some(Border::NONE); 4], shd: None, pad: None });
            }
        }
        // senkrechte Verbindungen auflösen
        let nrows = raws.len();
        for r in 1..nrows {
            for c in 0..ncols {
                if raws[r][c].vm == 2 {
                    let mut rr = r;
                    while rr > 0 {
                        rr -= 1;
                        if raws[rr][c].vm != 2 {
                            break;
                        }
                    }
                    if raws[rr][c].vm != 2 && !raws[rr][c].cell.covered {
                        let span = (r - rr + 1) as u16;
                        if raws[rr][c].cell.rs < span {
                            raws[rr][c].cell.rs = span;
                        }
                    } else {
                        raws[r][c].cell.covered = false;
                    }
                }
            }
        }
        // Rahmenlinien, Füllung, Vorlage auflösen
        let look_band = !look.4;
        let hdr_rows = rows_meta.iter().take_while(|m| m.2).count();
        let mut table_rows: Vec<Row> = Vec::new();
        for (r, line) in raws.into_iter().enumerate() {
            let mut cells = Vec::new();
            for (c, mut raw) in line.into_iter().enumerate() {
                let cs = raw.cell.cs as usize;
                let rs = raw.cell.rs as usize;
                if !raw.cell.covered {
                    let mut conds: Vec<&Cond> = Vec::new();
                    if let Some(x) = tstyle.conds.get("wholeTable") {
                        conds.push(x);
                    }
                    if look_band {
                        let band_row = if look.0 { r.saturating_sub(1) } else { r };
                        if r >= usize::from(look.0) {
                            if band_row % 2 == 0 {
                                if let Some(x) = tstyle.conds.get("band1Horz") {
                                    conds.push(x);
                                }
                            } else if let Some(x) = tstyle.conds.get("band2Horz") {
                                conds.push(x);
                            }
                        }
                    }
                    if look.2 && c == 0 {
                        if let Some(x) = tstyle.conds.get("firstCol") {
                            conds.push(x);
                        }
                    }
                    if look.3 && c + cs >= ncols {
                        if let Some(x) = tstyle.conds.get("lastCol") {
                            conds.push(x);
                        }
                    }
                    if look.1 && r + rs >= nrows {
                        if let Some(x) = tstyle.conds.get("lastRow") {
                            conds.push(x);
                        }
                    }
                    if look.0 && r == 0 {
                        if let Some(x) = tstyle.conds.get("firstRow") {
                            conds.push(x);
                        }
                    }
                    let edge = [r == 0, c == 0, r + rs >= nrows, c + cs >= ncols];
                    let table_b = |i: usize, inner: usize| -> Option<Border> { if edge[i] { tborders[i] } else { tborders[inner] } };
                    let sides = [table_b(0, 4), table_b(1, 5), table_b(2, 4), table_b(3, 5)];
                    let mut bg = tbl_shd_for_cell(&tstyle);
                    let mut sb = sides;
                    for cd in &conds {
                        if cd.shd != 0 {
                            bg = cd.shd;
                        }
                        for i in 0..4 {
                            if cd.borders[i].is_some() {
                                sb[i] = cd.borders[i];
                            }
                        }
                    }
                    let cp = &mut raw.cell.p;
                    let pick = |direct: Option<Border>, inh: Option<Border>| direct.or(inh).unwrap_or(Border::NONE);
                    cp.t = pick(raw.bord[0], sb[0]);
                    cp.l = pick(raw.bord[1], sb[1]);
                    cp.b = pick(raw.bord[2], sb[2]);
                    cp.r = pick(raw.bord[3], sb[3]);
                    cp.bg = raw.shd.unwrap_or(bg);
                    cp.pad = raw.pad.unwrap_or(cell_mar);
                    // Textformat aus der Vorlage
                    let mut rpr = tstyle.rpr.clone();
                    for cd in &conds {
                        rpr.apply(&cd.rpr);
                    }
                    self.apply_cell_text(raw.cell.story, &rpr, &tstyle.ppr);
                }
                if !raw.cell.covered {
                    self.cell_formula(&mut raw.cell, r, c, nrows, ncols);
                }
                cells.push(raw.cell);
            }
            let (h, no_split, _) = rows_meta[r];
            table_rows.push(Row { h, cells, no_split, bg: 0 });
        }
        props.header_rows = hdr_rows.min(10) as u8;
        // Umbruch vor der Tabelle
        let carry = self.bufs.last_mut().map(|b| std::mem::take(&mut b.pending)).unwrap_or_default();
        props.break_before = carry;
        // Seitenumbruch im ersten Absatz der ersten Zelle gehört zur Tabelle
        if let Some(first) = table_rows.first().and_then(|r| r.cells.first()) {
            if let Some(Block::Para(p)) = self.doc.stories.get_mut(&first.story).and_then(|s| s.blocks.first_mut()) {
                if p.p.break_before == Some(Break::Page) {
                    Arc::make_mut(p).p.break_before = None;
                    props.break_before = Break::Page;
                }
            }
        }
        let t = Table { p: props, cols, rows: table_rows, sec: 0, id: 0 };
        self.push_block(Block::table(t));
    }

    /// Zelle, die nur aus einem Formelfeld besteht: Formel als Zelleigenschaft (mit aufgelösten ABOVE/LEFT …).
    fn cell_formula(&mut self, cell: &mut Cell, r: usize, c: usize, nrows: usize, ncols: usize) {
        let Some(Block::Para(p)) = self.doc.stories.get_mut(&cell.story).and_then(|s| s.blocks.first_mut()) else { return };
        let Some(idx) = p.runs.iter().position(|x| matches!(&x.a.inl, Some(Inline::Field(Field::Formula { .. })))) else { return };
        if p.runs.iter().enumerate().any(|(i, x)| i != idx && !x.t.replace(OBJ, "").trim().is_empty()) {
            return;
        }
        let Some(Inline::Field(Field::Formula { expr, .. })) = p.runs[idx].a.inl.clone() else { return };
        let letters = |mut i: usize| -> String {
            let mut s = String::new();
            loop {
                s.insert(0, (b'A' + (i % 26) as u8) as char);
                if i < 26 {
                    break;
                }
                i = i / 26 - 1;
            }
            s
        };
        let range = |c1: usize, r1: usize, c2: usize, r2: usize| -> String {
            if (c1, r1) == (c2, r2) {
                format!("<{}{}>", letters(c1), r1 + 1)
            } else {
                format!("<{}{}:{}{}>", letters(c1), r1 + 1, letters(c2), r2 + 1)
            }
        };
        let mut e = expr;
        if e.contains('\u{1}') {
            let above = if r > 0 { range(c, 0, c, r - 1) } else { String::new() };
            let below = if r + 1 < nrows { range(c, r + 1, c, nrows - 1) } else { String::new() };
            let left = if c > 0 { range(0, r, c - 1, r) } else { String::new() };
            let right = if c + 1 < ncols { range(c + 1, r, ncols - 1, r) } else { String::new() };
            e = e.replace("<\u{1}ABOVE\u{1}>", &above).replace("<\u{1}BELOW\u{1}>", &below).replace("<\u{1}LEFT\u{1}>", &left).replace("<\u{1}RIGHT\u{1}>", &right);
        }
        cell.p.formula = e;
        let p = Arc::make_mut(p);
        p.runs.remove(idx);
        if p.runs.is_empty() {
            p.runs.push(Run::default());
        }
    }

    /// Textformat der Tabellenvorlage in die Absätze einer Zelle eintragen (nur nicht gesetzte Werte).
    fn apply_cell_text(&mut self, story: u32, rpr: &CharProps, ppr: &ParaProps) {
        if rpr.is_empty() && ppr.space_before.is_none() && ppr.space_after.is_none() && ppr.line_spacing.is_none() {
            return;
        }
        let Some(st) = self.doc.stories.get_mut(&story) else { return };
        for b in st.blocks.iter_mut() {
            if let Block::Para(p) = b {
                let p = Arc::make_mut(p);
                if p.p.space_before.is_none() {
                    p.p.space_before = ppr.space_before;
                }
                if p.p.space_after.is_none() {
                    p.p.space_after = ppr.space_after;
                }
                if p.p.line_spacing.is_none() {
                    p.p.line_spacing = ppr.line_spacing;
                }
                for r in p.runs.iter_mut() {
                    let mut x = rpr.clone();
                    x.apply(&r.a.p);
                    // nur Auszeichnungen übernehmen, die die Vorlage setzt
                    let keep = CharProps { bold: x.bold, italic: x.italic, color: x.color, size: x.size, font: x.font.clone(), ..r.a.p.clone() };
                    r.a.p = keep;
                }
            }
        }
    }

    fn resolve_tbl_style(&self, id: &str) -> TblStyle {
        let mut chain: Vec<&TblStyle> = Vec::new();
        let mut cur = id;
        while let Some(s) = self.tstyles.get(cur) {
            chain.push(s);
            if chain.len() > 8 || s.based.is_empty() {
                break;
            }
            cur = &s.based;
        }
        let mut out = TblStyle::default();
        for s in chain.into_iter().rev() {
            for i in 0..6 {
                if s.borders[i].is_some() {
                    out.borders[i] = s.borders[i];
                }
            }
            if s.shd != 0 {
                out.shd = s.shd;
            }
            if s.mar.is_some() {
                out.mar = s.mar;
            }
            out.rpr.apply(&s.rpr);
            out.ppr.apply(&s.ppr);
            for (k, v) in &s.conds {
                out.conds.insert(k.clone(), v.clone());
            }
        }
        out
    }

    // ------------------------------------------------------------ Abschnitte

    fn sect_info(&self, sp: N) -> SectInfo {
        let mut s = SectInfo { w: 595.3, h: 841.9, mt: 72.0, mb: 72.0, ml: 72.0, mr: 72.0, hdr_d: 36.0, ftr_d: 36.0, ty: "nextPage".into(), num: NumKind::Arabic, ..Default::default() };
        if let Some(z) = ch(sp, "pgSz") {
            s.w = an(z, "w").map(pt_of_tw).filter(|v| *v >= 36.0).unwrap_or(s.w);
            s.h = an(z, "h").map(pt_of_tw).filter(|v| *v >= 36.0).unwrap_or(s.h);
            if wa(z, "orient") == Some("landscape") && s.w < s.h {
                std::mem::swap(&mut s.w, &mut s.h);
            }
        }
        if let Some(m) = ch(sp, "pgMar") {
            let g = |k: &str, d: f32| an(m, k).map(|v| pt_of_tw(v.abs()).min(1000.0)).unwrap_or(d);
            s.mt = g("top", s.mt);
            s.mb = g("bottom", s.mb);
            s.ml = g("left", s.ml);
            s.mr = g("right", s.mr);
            s.hdr_d = g("header", s.hdr_d);
            s.ftr_d = g("footer", s.ftr_d);
            s.gutter = g("gutter", 0.0);
        }
        if let Some(ps) = ch(sp, "paperSrc") {
            if let Some(n) = wa(ps, "first").or_else(|| wa(ps, "other")).and_then(|v| v.trim().parse::<u32>().ok()) {
                s.tray = format!("Schacht {n}");
            }
        }
        if let Some(c) = ch(sp, "cols") {
            let n = an(c, "num").unwrap_or(1.0).clamp(1.0, 12.0) as u8;
            let gap = an(c, "space").map(pt_of_tw).unwrap_or(35.4);
            let sep = if wa(c, "sep").is_some_and(|v| truthy(Some(v))) { Border::solid(0.5, 0xFF000000) } else { Border::NONE };
            let widths: Vec<f32> = c.children().filter(|x| x.is_element() && x.tag_name().name() == "col").filter_map(|x| an(x, "w")).map(|v| v as f32).collect();
            let equal = wa(c, "equalWidth").map(|v| truthy(Some(v))).unwrap_or(true);
            let widths = if !equal && widths.len() == n as usize && widths.iter().all(|w| *w > 0.0) {
                let sum: f32 = widths.iter().sum();
                widths.iter().map(|w| w / sum).collect()
            } else {
                Vec::new()
            };
            s.cols = Columns { n, gap, sep, widths, ..Default::default() };
        }
        if let Some(p) = ch(sp, "pgNumType") {
            if let Some(f) = wa(p, "fmt") {
                s.num = num_fmt_from_word(f);
                if matches!(s.num, NumKind::Bullet(_)) {
                    s.num = NumKind::Arabic;
                }
            }
            s.start = an(p, "start").map(|v| v.max(0.0) as u32).unwrap_or(0);
        }
        s.title_pg = ch(sp, "titlePg").is_some_and(|n| truthy(wa(n, "val")));
        if cv(sp, "textDirection").is_some_and(|v| matches!(v, "tbRl" | "tbRlV" | "tbLrV")) {
            s.dir = TextDir::Ttb;
        }
        if let Some(t) = cv(sp, "type") {
            s.ty = t.to_string();
        }
        for (tag, is_h) in [("headerReference", true), ("footerReference", false)] {
            for h in sp.children().filter(|c| c.is_element() && c.tag_name().name() == tag) {
                let (Some(rid), ty) = (ra(h, "id"), wa(h, "type").unwrap_or("default")) else { continue };
                let Some(rel) = self.rels.get(rid) else { continue };
                let path = self.resolve(&rel.target);
                let i = match ty {
                    "first" => 1,
                    "even" => 2,
                    _ => 0,
                };
                if is_h {
                    s.hdr[i] = Some(path);
                } else {
                    s.ftr[i] = Some(path);
                }
            }
        }
        if let Some(b) = ch(sp, "pgBorders") {
            let mut bs = Borders::default();
            for e in b.children().filter(|e| e.is_element()) {
                let (bd, sp) = border_of(e);
                match e.tag_name().name() {
                    "top" => {
                        bs.t = bd;
                        bs.pad[2] = sp;
                    }
                    "left" => {
                        bs.l = bd;
                        bs.pad[0] = sp;
                    }
                    "bottom" => {
                        bs.b = bd;
                        bs.pad[3] = sp;
                    }
                    "right" => {
                        bs.r = bd;
                        bs.pad[1] = sp;
                    }
                    _ => {}
                }
            }
            s.borders = bs;
        }
        if let Some(l) = ch(sp, "lnNumType") {
            s.ln = Some(an(l, "countBy").unwrap_or(1.0).clamp(1.0, 100.0) as u8);
            s.ln_dist = an(l, "distance").map(|d| pt_of_tw(d));
            s.ln_page = wa(l, "restart") == Some("newPage");
        }
        if let Some(g) = ch(sp, "docGrid") {
            s.grid = match wa(g, "type") {
                Some("lines") => Some((GridMode::Lines, an(g, "linePitch").map(|v| pt_of_tw(v)).unwrap_or(0.0))),
                Some("linesAndChars") | Some("snapToChars") => Some((GridMode::Chars, an(g, "linePitch").map(|v| pt_of_tw(v)).unwrap_or(0.0))),
                _ => None,
            };
        }
        if let Some(n) = ch(sp, "footnotePr") {
            s.fnote = Some(note_settings(n));
        }
        if let Some(n) = ch(sp, "endnotePr") {
            s.enote = Some(note_settings(n));
        }
        s
    }

    fn part_story(&mut self, path: &str, style: &str) -> Option<u32> {
        let xml = self.read_xml(path)?;
        let d = Self::parse(&xml)?;
        let wm_before = self.wm.is_some();
        let blocks = self.in_part(path, |r| r.blocks(d.root_element(), 1));
        let _ = wm_before;
        let mut st = Story { blocks };
        if st.blocks.is_empty() {
            st.blocks.push(Block::para(Para::new(style)));
        }
        st.fix();
        let id = self.doc.id();
        self.doc.stories.insert(id, st);
        Some(id)
    }

    fn story_has_content(&self, s: u32) -> bool {
        self.doc.story(s).blocks.iter().any(|b| match b {
            Block::Table(_) => true,
            Block::Para(p) => p.runs.iter().any(|r| !r.t.trim().is_empty() || r.a.inl.is_some()),
        })
    }

    fn page_props(&mut self, s: &SectInfo, hdr: &[Option<String>; 3], ftr: &[Option<String>; 3]) -> PageProps {
        let mut p = PageProps { w: s.w, h: s.h, ml: s.ml, mr: s.mr, gutter: s.gutter, tray: s.tray.clone(), dir: s.dir, num: s.num.clone(), borders: s.borders, cols: s.cols.clone(), bg: self.bg, ..Default::default() };
        if self.mirror {
            p.layout = PageLayout::Mirrored;
        }
        if let Some((mode, pitch)) = s.grid {
            p.grid.mode = mode;
            if pitch.is_finite() && pitch > 1.0 {
                p.grid.lines = (((s.h - s.mt - s.mb).max(20.0) / pitch).floor() as u16).clamp(1, 500);
            }
        }
        // Kopfzeile
        let mut hstories = [0u32; 3];
        let mut fstories = [0u32; 3];
        let mut h_on = false;
        let mut f_on = false;
        for i in 0..3 {
            if let Some(path) = &hdr[i] {
                if let Some(id) = self.part_story(path, "Kopfzeile") {
                    hstories[i] = id;
                    if self.story_has_content(id) {
                        h_on = true;
                    }
                }
            }
            if let Some(path) = &ftr[i] {
                if let Some(id) = self.part_story(path, "Fußzeile") {
                    fstories[i] = id;
                    if self.story_has_content(id) {
                        f_on = true;
                    }
                }
            }
        }
        let same_lr = !self.even_odd;
        let same_first = !s.title_pg;
        let mk = |this: &mut Self, st: [u32; 3], on: bool, style: &str| -> HeaderFooter {
            let mut hf = HeaderFooter { on, same_lr, same_first, spacing: 0.0, auto_height: true, ..Default::default() };
            if on {
                let blank = |t: &mut Self| t.doc.new_story(style);
                hf.story = if st[0] != 0 { st[0] } else { blank(this) };
                if !same_lr {
                    hf.story_left = if st[2] != 0 { st[2] } else { blank(this) };
                }
                if !same_first {
                    hf.story_first = if st[1] != 0 { st[1] } else { blank(this) };
                }
            }
            hf
        };
        p.header = mk(self, hstories, h_on, "Kopfzeile");
        p.footer = mk(self, fstories, f_on, "Fußzeile");
        // Ränder: Word-Rand oben = Kopfzeilenabstand + Kopfzeilenhöhe
        if h_on {
            p.mt = s.hdr_d.min(s.mt);
            p.header.height = (s.mt - p.mt).max(0.0);
        } else {
            p.mt = s.mt;
        }
        if f_on {
            p.mb = s.ftr_d.min(s.mb);
            p.footer.height = (s.mb - p.mb).max(0.0);
        } else {
            p.mb = s.mb;
        }
        p
    }

    /// Abschnitte (Seitenvorlagen, Spalten, Seitennummern) auf die Blöcke des Haupttexts anwenden.
    fn finish_sections(&mut self, buf: &mut Buf, last: Option<SectInfo>) {
        let mut marks: Vec<(usize, SectInfo)> = std::mem::take(&mut buf.marks);
        let n = buf.blocks.len();
        marks.push((n, last.unwrap_or_else(|| SectInfo { w: 595.3, h: 841.9, mt: 72.0, mb: 72.0, ml: 72.0, mr: 72.0, hdr_d: 36.0, ftr_d: 36.0, ty: "nextPage".into(), num: NumKind::Arabic, ..Default::default() })));
        let mut start = 0usize;
        let mut eff_h: [Option<String>; 3] = [None, None, None];
        let mut eff_f: [Option<String>; 3] = [None, None, None];
        let mut sigs: HashMap<String, String> = HashMap::new();
        let mut cur_style = "Standard".to_string();
        let mut style_cols: HashMap<String, Columns> = HashMap::new();
        let mut counter = 0;
        let mut prev_sec_ids: Vec<u32> = Vec::new();
        let _ = &mut prev_sec_ids;
        for (i, (end, s)) in marks.iter().enumerate() {
            let end = (*end).min(n);
            for k in 0..3 {
                if s.hdr[k].is_some() {
                    eff_h[k] = s.hdr[k].clone();
                }
                if s.ftr[k].is_some() {
                    eff_f[k] = s.ftr[k].clone();
                }
            }
            let sig = format!("{:.1}/{:.1}/{:.1}/{:.1}/{:.1}/{:.1}/{:.1}/{:?}/{}/{:?}/{:?}/{:?}/{:?}", s.w, s.h, s.mt, s.mb, s.ml, s.mr, s.gutter, s.num, s.title_pg, eff_h, eff_f, s.borders.any(), s.dir);
            let mut brk_style: Option<String> = None;
            if i == 0 {
                let props = self.page_props(s, &eff_h.clone(), &eff_f.clone());
                if let Some(ps) = self.doc.styles.page_style_mut("Standard") {
                    ps.p = props;
                }
                sigs.insert(sig.clone(), "Standard".into());
                style_cols.insert("Standard".into(), s.cols.clone());
                cur_style = "Standard".into();
                if let Some(l) = s.ln {
                    self.doc.set.line_numbers = true;
                    self.doc.set.line_numbers_every = l;
                    if let Some(d) = s.ln_dist.filter(|d| d.is_finite()) {
                        self.doc.set.line_num.dist = d;
                    }
                    self.doc.set.line_num.restart_page = s.ln_page;
                }
                if let Some(f) = &s.fnote {
                    self.apply_note_settings(false, f.clone());
                }
                if let Some(f) = &s.enote {
                    self.apply_note_settings(true, f.clone());
                }
            } else {
                let name = match sigs.get(&sig) {
                    Some(nm) => nm.clone(),
                    None => {
                        counter += 1;
                        let nm = (counter..).map(|c| format!("Konvertiert {c}")).find(|nm| self.doc.styles.page_style(nm).is_none()).unwrap_or_else(|| "Konvertiert".into());
                        let props = self.page_props(s, &eff_h.clone(), &eff_f.clone());
                        self.doc.styles.page.push(PageStyle { name: nm.clone(), next: String::new(), p: props, user: true, hidden: false });
                        sigs.insert(sig.clone(), nm.clone());
                        style_cols.insert(nm.clone(), s.cols.clone());
                        nm
                    }
                };
                if name != cur_style {
                    brk_style = Some(name.clone());
                    cur_style = name;
                }
            }
            // Blöcke start..end
            if start < end {
                let base_cols = style_cols.get(&cur_style).cloned().unwrap_or_default();
                let cols_differ = !(base_cols.n.max(1) == s.cols.n.max(1) && (base_cols.gap - s.cols.gap).abs() < 0.2 && base_cols.widths == s.cols.widths);
                if cols_differ {
                    let id = self.doc.id();
                    self.doc.sections.insert(id, Section { cols: s.cols.clone(), ..Default::default() });
                    for b in &mut buf.blocks[start..end] {
                        match b {
                            Block::Para(p) if p.sec == 0 => Arc::make_mut(p).sec = id,
                            Block::Table(t) if t.sec == 0 => Arc::make_mut(t).sec = id,
                            _ => {}
                        }
                    }
                }
                if i > 0 && (brk_style.is_some() || s.ty != "continuous" || s.start > 0) {
                    let page_num = s.start;
                    let continuous = s.ty == "continuous" && brk_style.is_none() && page_num == 0;
                    if !continuous {
                        match &mut buf.blocks[start] {
                            Block::Para(p) => {
                                let p = Arc::make_mut(p);
                                p.p.break_before = Some(Break::Page);
                                if let Some(st) = &brk_style {
                                    p.p.page_style = Some(st.clone());
                                }
                                if page_num > 0 {
                                    p.p.page_number = Some(page_num);
                                }
                            }
                            Block::Table(t) => {
                                let t = Arc::make_mut(t);
                                t.p.break_before = Break::Page;
                                if let Some(st) = &brk_style {
                                    t.p.page_style = st.clone();
                                }
                            }
                        }
                    }
                } else if i == 0 && s.start > 0 {
                    if let Block::Para(p) = &mut buf.blocks[start] {
                        Arc::make_mut(p).p.page_number = Some(s.start);
                    }
                }
            }
            start = end;
        }
    }

    // ------------------------------------------------------------ Gesamtablauf

    fn main_part(&mut self) -> String {
        let rels = self.load_rels("");
        // `_rels/.rels` liegt im Stamm: load_rels("") sucht „_rels/.rels“
        rels.values().find(|r| !r.ext && r.ty.ends_with("/officeDocument")).map(|r| r.target.trim_start_matches('/').to_string()).unwrap_or_else(|| "word/document.xml".into())
    }

    fn run_import(&mut self) -> Result<(), String> {
        let main = self.main_part();
        let xml = self.read_xml(&main).ok_or("In der Datei fehlt der Text (word/document.xml).")?;
        let d = Self::parse(&xml).ok_or("Die Word-Datei ist beschädigt (document.xml lässt sich nicht lesen).")?;
        let root = d.root_element();
        let body = ch(root, "body").ok_or("Die Word-Datei enthält keinen Text.")?;
        let dir = main.rsplit_once('/').map(|(d, _)| format!("{d}/")).unwrap_or_default();
        self.part_dir = dir;
        self.rels = self.load_rels(&main);
        self.load_theme();
        self.load_styles();
        self.load_numbering();
        self.load_settings();
        self.load_meta();
        self.load_sources();
        self.load_comments();
        self.load_notes(false);
        self.load_notes(true);
        if let Some(b) = ch(root, "background").and_then(|b| wa(b, "color")) {
            self.bg = color_from_hex(b);
        }
        let mut buf = self.buf_blocks(body, 0);
        let last = ch(body, "sectPr").map(|sp| self.sect_info(sp));
        self.finish_sections(&mut buf, last);
        // Absatz offenen Umbruchs am Ende verwerfen
        let mut st = Story { blocks: std::mem::take(&mut buf.blocks) };
        if st.blocks.is_empty() {
            st.blocks.push(Block::para(Para::new("Standard")));
        }
        st.fix();
        self.doc.stories.insert(BODY, st);
        // Kommentare, die im Text keinen Anker haben, bleiben als Kommentare der Liste erhalten
        if let Some(w) = self.wm.take() {
            self.doc.set.watermark = w;
        }
        self.fit_tables();
        self.doc.gc();
        self.doc.repair();
        Ok(())
    }

    /// Tabellen, die breiter als der Textbereich sind, auf diesen verkleinern.
    fn fit_tables(&mut self) {
        let cw = self.doc.styles.page_or_default("Standard").p.content_w();
        for st in self.doc.stories.values_mut() {
            for b in st.blocks.iter_mut() {
                if let Block::Table(t) = b {
                    let w = t.width();
                    if w > cw * 1.03 + 20.0 && w > 0.0 {
                        let k = cw / w;
                        Arc::make_mut(t).cols.iter_mut().for_each(|c| *c *= k);
                    }
                }
            }
        }
    }
}

fn tbl_shd_for_cell(t: &TblStyle) -> u32 {
    t.shd
}

/// Füllfarbe aus `w:shd` (0 = keine/automatisch).
fn shd_of(n: N) -> u32 {
    wa_shd(n).unwrap_or(0)
}

/// Füllfarbe des `w:shd`-Kindes, falls es eines gibt.
pub(super) fn wa_shd(n: N) -> Option<u32> {
    let s = ch(n, "shd")?;
    match wa(s, "fill") {
        Some("auto") | None => Some(0),
        Some(f) => Some(color_from_hex(f)),
    }
}

fn cell_borders(b: N) -> [Option<Border>; 4] {
    let mut out = [None; 4];
    for e in b.children().filter(|e| e.is_element()) {
        let i = match e.tag_name().name() {
            "top" => 0,
            "left" | "start" => 1,
            "bottom" => 2,
            "right" | "end" => 3,
            _ => continue,
        };
        out[i] = Some(border_of(e).0);
    }
    out
}

fn mar_of(m: N, base: [f32; 4]) -> [f32; 4] {
    let mut p = base;
    for e in m.children().filter(|e| e.is_element()) {
        let v = an(e, "w").map(pt_of_tw).unwrap_or(0.0);
        match e.tag_name().name() {
            "left" | "start" => p[0] = v,
            "right" | "end" => p[1] = v,
            "top" => p[2] = v,
            "bottom" => p[3] = v,
            _ => {}
        }
    }
    p
}

fn note_settings(n: N) -> (NumKind, u32, bool) {
    let kind = match cv(n, "numFmt") {
        Some(f) => {
            let k = num_fmt_from_word(f);
            if matches!(k, NumKind::Bullet(_)) {
                NumKind::Arabic
            } else {
                k
            }
        }
        None => NumKind::Arabic,
    };
    (kind, cv(n, "numStart").and_then(|v| v.parse::<u32>().ok()).unwrap_or(1).max(1), cv(n, "numRestart") == Some("eachPage"))
}

/// Gewählter Zweig von `mc:AlternateContent` (erstes `mc:Choice`, sonst `mc:Fallback`).
pub(super) fn alt_choice<'a, 'i>(n: N<'a, 'i>) -> Option<N<'a, 'i>> {
    ch(n, "Choice").or_else(|| ch(n, "Fallback"))
}

/// Zeichen eines `w:sym`-Elements (Symbolschriften nach Unicode).
fn sym_char(font: &str, code: &str) -> char {
    let Ok(v) = u32::from_str_radix(code.trim(), 16) else { return '•' };
    let c = if (0xF000..=0xF0FF).contains(&v) { v - 0xF000 } else { v };
    let f = font.to_ascii_lowercase();
    if f.contains("symbol") && !f.contains("wingdings") {
        let greek = "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ";
        let low = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ";
        return match c {
            0x41..=0x5A => greek.chars().nth((c - 0x41) as usize).unwrap_or('•'),
            0x61..=0x7A => low.chars().nth((c - 0x61) as usize).unwrap_or('•'),
            0xB7 => '•',
            0xB1 => '±',
            0xB4 => '×',
            0xA5 => '∞',
            0xD6 => '√',
            0xB9 => '≠',
            0xA3 => '≤',
            0xB3 => '≥',
            0xAE => '→',
            0xAC => '←',
            0xE5 => '∑',
            _ => char::from_u32(c).filter(|c| !c.is_control()).unwrap_or('•'),
        };
    }
    if f.contains("wingdings") {
        return match c {
            0x6C => '●',
            0x6E => '■',
            0x71 => '❑',
            0x76 => '❖',
            0xD8 => '➢',
            0xFC => '✓',
            0xFB => '✗',
            0xFE => '☑',
            0xA8 | 0x6F => '☐',
            0x4A => '☺',
            0x4C => '☹',
            0xE0 => '➔',
            _ => '•',
        };
    }
    char::from_u32(v).filter(|c| !c.is_control()).unwrap_or('•')
}

/// Liest eine Word-Datei (.docx/.dotx).
pub(super) fn import(bytes: &[u8]) -> Result<(Doc, Images), String> {
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Das ist keine Word-Datei (.docx oder .dotx).".to_string())?;
    if zip.len() > MAX_ENTRIES {
        return Err("Die Word-Datei enthält zu viele Teile.".into());
    }
    let mut r = R::new(zip);
    r.run_import()?;
    r.resolve_linked_txbx();
    Ok((r.doc, r.imgs))
}
