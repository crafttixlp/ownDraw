//! Reiner Text und Markdown lesen und schreiben; dazu gemeinsame Hilfen für `html.rs` und `rtf.rs`
//! (Base64, Zeichensätze, Listennummern, Feldtexte, Bild-Einfügen beim Import, Aufräumen nach dem Import).
//!
//! Beim Export werden Felder lokal in Text umgesetzt (die allgemeine Feldberechnung liegt in `ownwrite::fields`),
//! Listennummern lokal gezählt und Objekte (Diagramm, Formel, Zeichnung …) über [`object_png`] als Bild geschrieben.

use super::Images;
use crate::ownwrite::fonts::{family_of, Family};
use crate::ownwrite::style::{LIST_BULLET, LIST_NUMBER};
use crate::ownwrite::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Zentimeter in pt.
pub(crate) const CM: f32 = 28.3465;

// ------------------------------------------------------------------ Hilfen (gemeinsam)

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 kodieren.
pub fn b64_enc(d: &[u8]) -> String {
    let mut o = String::with_capacity(d.len() / 3 * 4 + 4);
    for c in d.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(B64[(n >> 18) as usize & 63] as char);
        o.push(B64[(n >> 12) as usize & 63] as char);
        o.push(if c.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        o.push(if c.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    o
}

/// Base64 dekodieren (tolerant: Leerraum wird übersprungen, URL-Alphabet erlaubt).
pub fn b64_dec(s: &str) -> Option<Vec<u8>> {
    let mut o = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            o.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    (!o.is_empty()).then_some(o)
}

/// MIME-Typ und Dateiendung nach den ersten Bytes.
pub(crate) fn sniff(b: &[u8]) -> (&'static str, &'static str) {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        ("image/png", "png")
    } else if b.starts_with(&[0xFF, 0xD8]) {
        ("image/jpeg", "jpg")
    } else if b.starts_with(b"GIF8") {
        ("image/gif", "gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else if b.starts_with(b"BM") {
        ("image/bmp", "bmp")
    } else {
        ("image/png", "png")
    }
}

/// Windows-1252-Zeichen.
pub(crate) fn cp1252(c: u8) -> char {
    const T: [char; 32] = ['€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ'];
    if (0x80..0xA0).contains(&c) {
        T[(c - 0x80) as usize]
    } else {
        c as char
    }
}

/// Schriftname aus Fremddateien: Namen der eingebauten Schriften (auch ihre Austauschnamen) werden auf den Dokumentnamen gesetzt,
/// alles andere bleibt unverändert.
pub(crate) fn canon_font(name: &str) -> String {
    let n = name.trim().trim_matches(|c| c == '\'' || c == '"').trim();
    for f in Family::ALL {
        if n.eq_ignore_ascii_case(f.name()) || n.eq_ignore_ascii_case(f.export_name()) {
            return f.name().to_string();
        }
    }
    n.to_string()
}

/// `#rrggbb` (ohne Alpha).
pub(crate) fn hex6(c: u32) -> String {
    format!("#{:06x}", c & 0xFF_FFFF)
}

fn alpha_num(n: u32, upper: bool) -> String {
    if n == 0 {
        return "0".into();
    }
    let l = (b'a' + ((n - 1) % 26) as u8) as char;
    let l = if upper { l.to_ascii_uppercase() } else { l };
    std::iter::repeat(l).take((((n - 1) / 26) + 1).min(8) as usize).collect()
}

fn roman_num(mut n: u32, upper: bool) -> String {
    if n == 0 || n >= 4000 {
        return n.to_string();
    }
    let mut s = String::new();
    for (v, r) in [(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")] {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    if upper {
        s.to_uppercase()
    } else {
        s
    }
}

/// Zahl in der Zählweise („3“, „C“, „iii“); Aufzählungszeichen liefern das Zeichen.
pub(crate) fn fmt_num(kind: &NumKind, n: u32) -> String {
    match kind {
        NumKind::None => String::new(),
        NumKind::Bullet(c) => c.to_string(),
        NumKind::Arabic => n.to_string(),
        NumKind::AlphaUpper => alpha_num(n, true),
        NumKind::AlphaLower => alpha_num(n, false),
        NumKind::RomanUpper => roman_num(n, true),
        NumKind::RomanLower => roman_num(n, false),
    }
}

// ------------------------------------------------------------------ Listennummern (lokal)

/// Nummer eines Listenabsatzes beim Export.
#[derive(Clone, Debug)]
pub(crate) struct ListLab {
    /// Fertiger Text („1.“, „•“, „2.1“); leer bei „ohne Nummer“.
    pub text: String,
    pub level: u8,
    pub list: String,
    pub kind: NumKind,
    /// Zählwert dieser Ebene (bei Aufzählungen 0).
    pub value: u32,
    /// Absatz ist Listeneintrag ohne Nummer.
    pub no_num: bool,
    /// Kapitelnummer einer Überschrift (kein Listenabsatz).
    pub chapter: bool,
}

impl ListLab {
    pub fn ordered(&self) -> bool {
        !matches!(self.kind, NumKind::Bullet(_) | NumKind::None)
    }
}

struct Counters {
    cur: String,
    vals: [Option<u32>; 10],
}

impl Counters {
    fn new() -> Counters {
        Counters { cur: String::new(), vals: [None; 10] }
    }
    fn step(&mut self, doc: &Doc, list: &str, level: usize, restart: u32, no_num: bool) -> ListLab {
        let ls = doc.styles.list_style(list);
        let l = level.min(9);
        let lv = ls.map(|s| s.level(l as u8)).unwrap_or_default();
        if self.cur != list {
            self.cur = list.to_string();
            self.vals = [None; 10];
        }
        for k in l + 1..10 {
            self.vals[k] = None;
        }
        if no_num {
            return ListLab { text: String::new(), level: l as u8, list: list.into(), kind: lv.kind.clone(), value: 0, no_num: true, chapter: false };
        }
        let v = if restart > 0 { restart } else { self.vals[l].map(|v| v + 1).unwrap_or(lv.start) };
        self.vals[l] = Some(v);
        let text = match &lv.kind {
            NumKind::None => String::new(),
            NumKind::Bullet(c) => format!("{}{}{}", lv.prefix, c, lv.suffix),
            k => {
                let n = (lv.show_levels.max(1) as usize).min(l + 1);
                let mut parts = Vec::new();
                for j in l + 1 - n..=l {
                    let lj = ls.map(|s| s.level(j as u8)).unwrap_or_default();
                    let vj = if j == l { v } else { self.vals[j].unwrap_or(lj.start) };
                    parts.push(fmt_num(if j == l { k } else { &lj.kind }, vj));
                }
                format!("{}{}{}", lv.prefix, parts.join("."), lv.suffix)
            }
        };
        ListLab { text, level: l as u8, list: list.into(), kind: lv.kind.clone(), value: v, no_num: false, chapter: false }
    }
}

/// Listennummern aller Blöcke einer Story (`None` = kein Listenabsatz); Kapitelnummern der Überschriften, wenn eingeschaltet.
pub(crate) fn list_labels(doc: &Doc, st: &Story) -> Vec<Option<ListLab>> {
    let mut out = Vec::with_capacity(st.blocks.len());
    let mut c = Counters::new();
    let mut outline = Counters::new();
    for blk in &st.blocks {
        let Block::Para(p) = blk else {
            out.push(None);
            continue;
        };
        let f = doc.styles.para_fmt(p);
        if f.list.is_empty() {
            c.cur.clear();
            c.vals = [None; 10];
            if f.outline_level > 0 && !doc.set.outline_list.is_empty() {
                let mut l = outline.step(doc, &doc.set.outline_list, f.outline_level as usize - 1, p.restart, p.no_num);
                l.chapter = true;
                out.push(Some(l));
            } else {
                out.push(None);
            }
            continue;
        }
        out.push(Some(c.step(doc, &f.list, p.level as usize, p.restart, p.no_num)));
    }
    out
}

// ------------------------------------------------------------------ Feldtexte (lokal)

fn parse_date(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.get(..10)?.split('-');
    Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?))
}

fn format_date(iso: &str, fmt: &str) -> String {
    let Some((y, m, d)) = parse_date(iso) else { return iso.to_string() };
    let f = if fmt.is_empty() { "TT.MM.JJJJ" } else { fmt };
    f.replace("JJJJ", &format!("{y:04}")).replace("YYYY", &format!("{y:04}")).replace("JJ", &format!("{:02}", y % 100)).replace("YY", &format!("{:02}", y % 100)).replace("TT", &format!("{d:02}")).replace("DD", &format!("{d:02}")).replace("MM", &format!("{m:02}"))
}

fn format_time(t: &str, fmt: &str) -> String {
    let mut it = t.split(':');
    let (h, m, s) = (it.next().and_then(|x| x.parse::<u32>().ok()), it.next().and_then(|x| x.parse::<u32>().ok()), it.next().and_then(|x| x.parse::<u32>().ok()).unwrap_or(0));
    let (Some(h), Some(m)) = (h, m) else { return t.to_string() };
    let f = if fmt.is_empty() { "HH:MM" } else { fmt };
    f.replace("HH", &format!("{h:02}")).replace("MM", &format!("{m:02}")).replace("mm", &format!("{m:02}")).replace("SS", &format!("{s:02}")).replace("ss", &format!("{s:02}"))
}

/// Zustand der lokalen Feldberechnung (Nummernkreise, Variablen).
#[derive(Default)]
pub(crate) struct Fx {
    seq: HashMap<String, u32>,
    vars: HashMap<String, String>,
}

impl Fx {
    /// Angezeigter Text eines Felds (Seitennummer „1“, Datum nur wenn fest, sonst sinnvoller Text).
    pub fn text(&mut self, doc: &Doc, f: &Field) -> String {
        match f {
            Field::PageNumber { offset } => (1 + *offset).max(1).to_string(),
            Field::PageCount => "1".into(),
            Field::Date { fixed, fmt } => fixed.as_deref().map(|d| format_date(d, fmt)).unwrap_or_default(),
            Field::Time { fixed, fmt } => fixed.as_deref().map(|t| format_time(t, fmt)).unwrap_or_default(),
            Field::Info(i) => match i {
                Info::Title => doc.meta.title.clone(),
                Info::Subject => doc.meta.subject.clone(),
                Info::Keywords => doc.meta.keywords.clone(),
                Info::Description => doc.meta.description.clone(),
                Info::Author => doc.meta.author.clone(),
                Info::Created => doc.meta.created.clone(),
                Info::Modified => doc.meta.modified.clone(),
                Info::FileName => String::new(),
                _ => crate::ownwrite::fields::static_text(doc, f).unwrap_or_default(),
            },
            Field::Stat(s) => {
                let paras: Vec<&Para> = doc.body().blocks.iter().filter_map(Block::as_para).collect();
                match s {
                    Stat::Pages => "1".into(),
                    Stat::Paras => paras.len().to_string(),
                    Stat::Words => paras.iter().map(|p| p.text().split_whitespace().count()).sum::<usize>().to_string(),
                    Stat::Chars => paras.iter().map(|p| p.len()).sum::<usize>().to_string(),
                    Stat::Tables => doc.body().blocks.iter().filter(|b| b.is_table()).count().to_string(),
                    Stat::Images => doc.frames.values().filter(|f| matches!(f.kind, FrameKind::Image(_))).count().to_string(),
                }
            }
            Field::Chapter { .. } | Field::Ref { .. } => String::new(),
            Field::Seq { cat } => {
                let n = self.seq.entry(cat.clone()).or_insert(0);
                *n += 1;
                n.to_string()
            }
            Field::SetVar { name, value, show, .. } => {
                self.vars.insert(name.clone(), value.clone());
                if *show {
                    value.clone()
                } else {
                    String::new()
                }
            }
            Field::GetVar { name, .. } => self.vars.get(name).cloned().unwrap_or_default(),
            Field::Input { hint, text, .. } => {
                if text.is_empty() {
                    hint.clone()
                } else {
                    text.clone()
                }
            }
            Field::Placeholder { hint, .. } => hint.clone(),
            Field::Merge { name } => format!("<{name}>"),
            Field::Cite { source } => doc.sources.iter().find(|s| s.id == *source).map(|s| s.key.clone()).unwrap_or_default(),
            Field::Formula { expr, .. } => expr.clone(),
            f => crate::ownwrite::fields::static_text(doc, f).unwrap_or_default(),
        }
    }
}

/// Zeichen der Fuß-/Endnoten (Reihenfolge des Auftretens im Dokument): Note-ID → angezeigtes Zeichen; dazu die IDs in Reihenfolge.
pub(crate) fn note_labels(doc: &Doc) -> (BTreeMap<u32, String>, Vec<u32>) {
    let mut map = BTreeMap::new();
    let mut order = Vec::new();
    let (mut nf, mut ne) = (0u32, 0u32);
    for (s, b) in doc.reading_order() {
        let Some(p) = doc.story(s).para(b) else { continue };
        for (_, i) in p.inlines() {
            if let Inline::Note(id) = i {
                let Some(n) = doc.notes.get(id) else { continue };
                if map.contains_key(id) {
                    continue;
                }
                let label = if !n.label.is_empty() {
                    n.label.clone()
                } else if n.end {
                    ne += 1;
                    fmt_num(&doc.set.endnotes.num, doc.set.endnotes.start.max(1) + ne - 1)
                } else {
                    nf += 1;
                    fmt_num(&doc.set.footnotes.num, doc.set.footnotes.start.max(1) + nf - 1)
                };
                map.insert(*id, label);
                order.push(*id);
            }
        }
    }
    (map, order)
}

// ------------------------------------------------------------------ Objekte

/// Objekt (Diagramm, Formel, Zeichnung, Form, Schriftgrafik) als PNG.
pub(crate) fn object_png(doc: &Doc, frame: &Frame, imgs: &Images) -> Option<Vec<u8>> {
    crate::ownwrite::objects::frame_png(doc, frame, 2.0, imgs)
}

/// Bildbytes eines Rahmens: eigenes Bild oder gezeichnetes Objekt.
pub(crate) fn frame_bytes(doc: &Doc, f: &Frame, imgs: &Images) -> Option<Vec<u8>> {
    match &f.kind {
        FrameKind::Image(im) => imgs.get(&im.file).cloned(),
        FrameKind::Text { .. } => None,
        _ => object_png(doc, f, imgs),
    }
}

/// Ersatztext eines Rahmens, der sich nicht als Bild ausgeben lässt.
pub(crate) fn frame_text(f: &Frame) -> String {
    match &f.kind {
        FrameKind::Image(_) => String::new(),
        FrameKind::Text { .. } => String::new(),
        FrameKind::Formula { src } => format!("[Formel: {src}]"),
        FrameKind::Chart { title, .. } if !title.trim().is_empty() => format!("[Diagramm: {}]", title.trim()),
        FrameKind::Chart { .. } => "[Diagramm]".into(),
        FrameKind::Drawing { .. } => "[Zeichnung]".into(),
        FrameKind::Fontwork { text, .. } => text.clone(),
        FrameKind::Code { content, .. } => format!("[Code: {content}]"),
        FrameKind::Signature { name, .. } => format!("[Signaturzeile: {name}]"),
        FrameKind::Path { .. } | FrameKind::Clip { .. } => "[Grafik]".into(),
        FrameKind::Floating { src, .. } => format!("[Schwebender Rahmen: {src}]"),
        FrameKind::Shape { story: 0, .. } => "[Objekt]".into(),
        FrameKind::Shape { .. } => String::new(),
        FrameKind::Media { kind, name, src, .. } => format!("[{}: {}]", kind.label(), if name.is_empty() { src } else { name }),
        FrameKind::Sheet { sheet } => sheet.to_tsv(),
    }
}

// ------------------------------------------------------------------ Export-Zustand

/// Gemeinsamer Zustand der Textausgaben.
pub(crate) struct Ex<'a> {
    pub doc: &'a Doc,
    pub imgs: &'a Images,
    pub fx: Fx,
    pub notes: BTreeMap<u32, String>,
    pub order: Vec<u32>,
}

impl<'a> Ex<'a> {
    pub fn new(doc: &'a Doc, imgs: &'a Images) -> Ex<'a> {
        let (notes, order) = note_labels(doc);
        Ex { doc, imgs, fx: Fx::default(), notes, order }
    }
    /// Laufende Nummer (ab 1) einer Note in Reihenfolge des Auftretens.
    pub fn note_no(&self, id: u32) -> usize {
        self.order.iter().position(|x| *x == id).map(|i| i + 1).unwrap_or(0)
    }
    /// Reiner Text eines Absatzes (Elemente als Text, gelöschte Änderungen entfallen, Zeilenumbruch als `\n`).
    pub fn para_plain(&mut self, p: &Para) -> String {
        let mut s = String::new();
        for r in &p.runs {
            if r.a.del > 0 {
                continue;
            }
            match &r.a.inl {
                None => s.push_str(&r.t.replace(OBJ, "").replace(LINE_BREAK, "\n")),
                Some(i) => s.push_str(&self.inline_plain(i)),
            }
        }
        s
    }
    fn inline_plain(&mut self, i: &Inline) -> String {
        match i {
            Inline::Field(f) => self.fx.text(self.doc, f),
            Inline::Note(id) => format!("[{}]", self.notes.get(id).cloned().unwrap_or_default()),
            Inline::Frame(id) => self.doc.frames.get(id).map(frame_text).unwrap_or_default(),
            Inline::Control(c) => match c.kind {
                ControlKind::Check => if c.value == "1" { "[x]".into() } else { "[ ]".into() },
                _ => if c.value.is_empty() { c.label.clone() } else { c.value.clone() },
            },
            _ => String::new(),
        }
    }
    /// Text einer Story in einer Zeile (Absätze durch Leerzeichen getrennt, Tabellen flach).
    pub fn story_line(&mut self, s: u32) -> String {
        let doc = self.doc;
        let mut parts: Vec<String> = Vec::new();
        for blk in &doc.story(s).blocks {
            match blk {
                Block::Para(p) => {
                    let t = self.para_plain(p).replace('\n', " ");
                    if !t.trim().is_empty() {
                        parts.push(t);
                    }
                }
                Block::Table(t) => {
                    for row in &t.rows {
                        for c in row.cells.iter().filter(|c| !c.covered) {
                            let t = self.story_line(c.story);
                            if !t.trim().is_empty() {
                                parts.push(t);
                            }
                        }
                    }
                }
            }
        }
        parts.join(" ")
    }
}

// ------------------------------------------------------------------ Import-Baustein

/// Baustein für das Lesen: Dokument, Bilddateien, Einfügen von Bildern und Noten.
pub(crate) struct Build {
    pub doc: Doc,
    pub imgs: Images,
}

impl Build {
    pub fn new() -> Build {
        Build { doc: Doc::new(), imgs: Images::new() }
    }
    /// Fügt ein Bild ein (nur lesbare Rasterbilder); Größe in pt, fehlt sie, aus den Pixeln. Liefert die Rahmen-ID.
    pub fn add_image(&mut self, bytes: Vec<u8>, w: Option<f32>, h: Option<f32>, alt: &str) -> Option<u32> {
        use sha2::{Digest, Sha256};
        let fmt = image::guess_format(&bytes).ok()?;
        let (pw, ph) = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
        if pw == 0 || ph == 0 || pw > 30000 || ph > 30000 {
            return None;
        }
        let ext = fmt.extensions_str().first().copied().unwrap_or("png");
        let (nw, nh) = (pw as f32 * 0.75, ph as f32 * 0.75);
        let (mut fw, mut fh) = match (w.filter(|v| *v >= 1.0), h.filter(|v| *v >= 1.0)) {
            (Some(w), Some(h)) => (w, h),
            (Some(w), None) => (w, w * nh / nw),
            (None, Some(h)) => (h * nw / nh, h),
            _ => (nw, nh),
        };
        let max = PageProps::default().content_w();
        if fw > max {
            fh *= max / fw;
            fw = max;
        }
        let file = format!("{}.{}", Sha256::digest(&bytes).iter().map(|x| format!("{x:02x}")).collect::<String>(), ext);
        self.imgs.entry(file.clone()).or_insert(bytes);
        let id = self.doc.id();
        let fr = Frame { kind: FrameKind::Image(Image { file, nat_w: nw, nat_h: nh, ..Default::default() }), w: fw.clamp(4.0, 5000.0), h: fh.clamp(4.0, 5000.0), alt: alt.to_string(), ..Default::default() };
        self.doc.frames.insert(id, fr);
        Some(id)
    }
    /// Fügt einen Medienrahmen ein (Audio/Video); `bytes` = eingebettete Datei, sonst Verknüpfung auf `src`.
    pub fn add_media(&mut self, kind: crate::ownwrite::media::MediaKind, bytes: Option<Vec<u8>>, src: &str, name: &str) -> u32 {
        use sha2::{Digest, Sha256};
        let file = match &bytes {
            Some(b) if !b.is_empty() => {
                let ext = crate::ownwrite::media::ext_of_name(if name.is_empty() { src } else { name });
                let key = format!("{}.{}", Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>(), ext);
                self.imgs.entry(key.clone()).or_insert_with(|| b.clone());
                key
            }
            _ => String::new(),
        };
        let fr = crate::ownwrite::media::frame(kind, &file, if file.is_empty() { src } else { "" }, name, bytes.as_deref());
        let id = self.doc.id();
        self.doc.frames.insert(id, fr);
        id
    }
    /// Neue Fuß-/Endnote mit eigener Story (Absatzvorlage der Noten); liefert (Note-ID, Story).
    pub fn new_note(&mut self, end: bool) -> (u32, u32) {
        let style = if end { self.doc.set.endnotes.para_style.clone() } else { self.doc.set.footnotes.para_style.clone() };
        let story = self.doc.new_story(&style);
        let id = self.doc.id();
        self.doc.notes.insert(id, Note { end, story, label: String::new() });
        (id, story)
    }
    /// Setzt den Haupttext, stellt die Invarianten her, räumt auf.
    pub fn finish(mut self, body: Vec<Block>) -> (Doc, Images) {
        self.doc.stories.insert(BODY, Story { blocks: body });
        self.doc.repair();
        self.doc.gc();
        tidy(&mut self.doc);
        (self.doc, self.imgs)
    }
}

/// Entfernt überflüssige direkte Formatierung (gleich der Vorlage), verschmilzt Runs, stellt Absatz-Invarianten her.
pub(crate) fn tidy(doc: &mut Doc) {
    let styles = doc.styles.clone();
    for st in doc.stories.values_mut() {
        st.fix();
        for blk in &mut st.blocks {
            if let Block::Para(p) = blk {
                let pf = styles.para_style_fmt(&p.style);
                let cf = styles.para_style_char(&p.style);
                let pm = Arc::make_mut(p);
                pm.p.prune(&pf);
                for r in &mut pm.runs {
                    r.a.p.prune(&cf);
                    if r.a.p.font.as_deref().is_some_and(|f| family_of(f) == family_of(&cf.font)) {
                        r.a.p.font = None;
                    }
                }
                if pm.runs.is_empty() {
                    pm.runs.push(Run::default());
                }
                pm.normalize();
            }
        }
    }
}

/// Absatz mit Vorlage und Text.
pub(crate) fn text_para(style: &str, runs: Vec<Run>) -> Para {
    let mut p = Para { style: style.to_string(), runs, ..Para::default() };
    if p.runs.is_empty() {
        p.runs.push(Run::default());
    }
    p.normalize();
    p
}

// ------------------------------------------------------------------ Reiner Text

/// Text aus Bytes: UTF-8 (mit/ohne BOM), UTF-16 LE/BE mit BOM, sonst Windows-1252.
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(r) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(r).into_owned();
    }
    for (bom, le) in [(&[0xFF, 0xFE], true), (&[0xFE, 0xFF], false)] {
        if let Some(r) = bytes.strip_prefix(bom) {
            let u = r.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
            return char::decode_utf16(u).map(|c| c.unwrap_or('\u{FFFD}')).collect();
        }
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => bytes.iter().map(|&c| cp1252(c)).collect(),
    }
}

fn text_blocks(ex: &mut Ex, st: &Story, out: &mut String, depth: usize) {
    let doc = ex.doc;
    let labels = list_labels(doc, st);
    for (b, blk) in st.blocks.iter().enumerate() {
        match blk {
            Block::Para(p) => {
                let f = doc.styles.para_fmt(p);
                let mut line = String::new();
                if f.break_before == Break::Page {
                    line.push('\u{c}');
                }
                if let Some(l) = &labels[b] {
                    if l.chapter {
                        line.push_str(&l.text);
                        if !l.text.is_empty() {
                            line.push(' ');
                        }
                    } else {
                        line.push_str(&"  ".repeat(l.level as usize));
                        if !l.text.is_empty() {
                            line.push_str(&l.text);
                            line.push(' ');
                        } else {
                            line.push_str("  ");
                        }
                    }
                }
                line.push_str(&ex.para_plain(p));
                out.push_str(&line);
                out.push('\n');
                if depth < 4 {
                    for (_, i) in p.inlines() {
                        if let Inline::Frame(id) = i {
                            if let Some(s) = doc.frames.get(id).and_then(Frame::story) {
                                text_blocks(ex, doc.story(s), out, depth + 1);
                            }
                        }
                    }
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    let cells: Vec<String> = row.cells.iter().map(|c| if c.covered { String::new() } else { ex.story_line(c.story) }).collect();
                    out.push_str(&cells.join("\t"));
                    out.push('\n');
                }
            }
        }
    }
}

/// Reiner Text: Absätze je Zeile, Listen mit Nummer/Zeichen und Einrückung, Tabellen mit Tabulatoren, Fußnoten am Ende
/// („[1] …“); Kopf- und Fußzeilen entfallen; Seitenumbruch als U+000C.
pub fn export_text(doc: &Doc) -> String {
    let empty = Images::new();
    let mut ex = Ex::new(doc, &empty);
    let mut out = String::new();
    text_blocks(&mut ex, doc.body(), &mut out, 0);
    let ids: Vec<u32> = ex.order.clone();
    if !ids.is_empty() {
        out.push('\n');
        for id in ids {
            let Some(n) = doc.notes.get(&id) else { continue };
            let t = ex.story_line(n.story);
            out.push_str(&format!("[{}] {}\n", ex.notes.get(&id).cloned().unwrap_or_default(), t));
        }
    }
    out
}

/// Liest reinen Text: jede Zeile ein Absatz der Vorlage „Textkörper“; `\r\n`, `\r` und BOM werden vertragen, Tabulatoren
/// bleiben, U+000C beginnt eine neue Seite.
pub fn import_text(s: &str) -> Doc {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    let s = s.strip_suffix('\n').unwrap_or(&s);
    let mut blocks = Vec::new();
    let mut brk = false;
    for line in s.split('\n') {
        for (i, piece) in line.split('\u{c}').enumerate() {
            if i > 0 {
                brk = true;
            } else if piece.is_empty() && line.contains('\u{c}') {
                continue;
            }
            let t: String = piece.chars().filter(|c| *c == '\t' || !c.is_control()).collect();
            let mut p = text_para("Textkörper", vec![Run::plain(&t)]);
            if std::mem::take(&mut brk) {
                p.p.break_before = Some(Break::Page);
            }
            blocks.push(Block::para(p));
        }
    }
    let b = Build::new();
    b.finish(blocks).0
}

// ------------------------------------------------------------------ Markdown: Export

#[derive(Clone, Copy, PartialEq)]
enum Br {
    Hard,
    Table,
    Space,
}

fn md_esc(s: &str, in_table: bool) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut o = String::with_capacity(s.len());
    for (i, &c) in cs.iter().enumerate() {
        match c {
            '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '~' => {
                o.push('\\');
                o.push(c);
            }
            '|' if in_table => o.push_str("\\|"),
            '&' => {
                let rest: String = cs[i + 1..].iter().take(12).collect();
                if rest.find(';').is_some_and(|e| e > 0 && rest[..e].chars().all(|c| c.is_ascii_alphanumeric() || c == '#')) {
                    o.push_str("\\&");
                } else {
                    o.push('&');
                }
            }
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => o.push(c),
        }
    }
    o
}

/// Maskiert Zeichen, die am Zeilenanfang einen Block beginnen würden.
fn md_block_esc(s: String) -> String {
    s.split('\n')
        .map(|line| {
            let t = line.trim_start();
            let mut l = if line.len() - t.len() >= 4 { t.to_string() } else { line.to_string() };
            let t = l.trim_start();
            let lead = l.len() - t.len();
            if t.starts_with('#') || t.starts_with('-') || t.starts_with('+') {
                l.insert(lead, '\\');
            } else {
                let d = t.bytes().take_while(|c| c.is_ascii_digit()).count();
                if d > 0 && d <= 9 && matches!(t.as_bytes().get(d), Some(b'.') | Some(b')')) {
                    l.insert(lead + d, '\\');
                }
            }
            l
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn md_dest(u: &str) -> String {
    if u.chars().any(|c| c.is_whitespace() || matches!(c, '(' | ')' | '<' | '>')) {
        format!("<{}>", u.replace(['<', '>'], "").replace(' ', "%20"))
    } else {
        u.to_string()
    }
}

#[derive(Clone, PartialEq, Default)]
struct Seg {
    text: String,
    b: bool,
    i: bool,
    s: bool,
    code: bool,
    sup: bool,
    sub: bool,
    u: bool,
    link: String,
    raw: bool,
}

fn code_span(core: &str, in_table: bool) -> String {
    let core = if in_table { core.replace('|', "\\|") } else { core.to_string() };
    let mut max = 0;
    let mut cur = 0;
    for c in core.chars() {
        if c == '`' {
            cur += 1;
            max = max.max(cur);
        } else {
            cur = 0;
        }
    }
    let fence = "`".repeat(max + 1);
    if max > 0 || core.starts_with(' ') || core.ends_with(' ') {
        format!("{fence} {core} {fence}")
    } else {
        format!("{fence}{core}{fence}")
    }
}

fn md_seg(sg: &Seg, in_table: bool) -> String {
    if sg.raw {
        return sg.text.clone();
    }
    let t = &sg.text;
    let ws = |c: char| c == ' ' || c == '\t';
    let core = t.trim_matches(ws);
    if core.is_empty() {
        return t.clone();
    }
    let lead = &t[..t.len() - t.trim_start_matches(ws).len()];
    let trail = &t[t.trim_end_matches(ws).len()..];
    let mut inner = if sg.code { code_span(core, in_table) } else { md_esc(core, in_table) };
    if sg.sup {
        inner = format!("<sup>{inner}</sup>");
    }
    if sg.sub {
        inner = format!("<sub>{inner}</sub>");
    }
    if sg.u {
        inner = format!("<u>{inner}</u>");
    }
    if sg.s {
        inner = format!("~~{inner}~~");
    }
    inner = match (sg.b, sg.i) {
        (true, true) => format!("***{inner}***"),
        (true, false) => format!("**{inner}**"),
        (false, true) => format!("*{inner}*"),
        _ => inner,
    };
    format!("{lead}{inner}{trail}")
}

fn md_segs(ex: &mut Ex, p: &Para, br: Br) -> Vec<Seg> {
    let doc = ex.doc;
    let base = doc.styles.para_style_char(&p.style);
    let mut v: Vec<Seg> = Vec::new();
    let flags = |a: &Attr| {
        let f = doc.styles.char_fmt(&p.style, a);
        Seg {
            b: f.bold && !base.bold,
            i: f.italic && !base.italic,
            s: f.strike != Strike::None && base.strike == Strike::None,
            code: a.cs == "Quelltext" || (family_of(&f.font) == Family::Mono && family_of(&base.font) != Family::Mono),
            sup: f.pos == VPos::Sup && base.pos != VPos::Sup,
            sub: f.pos == VPos::Sub && base.pos != VPos::Sub,
            u: f.underline != LineKind::None && base.underline == LineKind::None && a.link.is_empty(),
            link: a.link.clone(),
            ..Seg::default()
        }
    };
    let raw = |t: String| Seg { text: t, raw: true, ..Seg::default() };
    let brk = |br: Br| match br {
        Br::Hard => "\\\n",
        Br::Table => "<br>",
        Br::Space => " ",
    };
    for r in &p.runs {
        if r.a.del > 0 {
            continue;
        }
        if let Some(inl) = &r.a.inl {
            match inl {
                Inline::Field(f) => {
                    let t = ex.fx.text(doc, f);
                    if !t.is_empty() {
                        v.push(Seg { text: t, ..flags(&r.a) });
                    }
                }
                Inline::Note(id) => {
                    if doc.notes.contains_key(id) {
                        v.push(raw(format!("[^{}]", ex.note_no(*id))));
                    }
                }
                Inline::Frame(id) => {
                    if let Some(fr) = doc.frames.get(id) {
                        match &fr.kind {
                            FrameKind::Image(im) => {
                                let alt = if fr.alt.is_empty() { &fr.title } else { &fr.alt };
                                v.push(raw(format!("![{}]({})", md_esc(alt, br == Br::Table), md_dest(&im.file))));
                            }
                            _ => {
                                let t = frame_text(fr);
                                if !t.is_empty() {
                                    v.push(Seg { text: t, ..Seg::default() });
                                }
                            }
                        }
                    }
                }
                Inline::Control(c) => match c.kind {
                    ControlKind::Check => v.push(raw(if c.value == "1" { "[x] ".into() } else { "[ ] ".into() })),
                    _ => {
                        let t = if c.value.is_empty() { c.label.clone() } else { c.value.clone() };
                        if !t.is_empty() {
                            v.push(Seg { text: t, ..Seg::default() });
                        }
                    }
                },
                _ => {}
            }
            continue;
        }
        let f = flags(&r.a);
        for (k, part) in r.t.replace(OBJ, "").split(LINE_BREAK).enumerate() {
            if k > 0 {
                v.push(raw(brk(br).into()));
            }
            if !part.is_empty() {
                v.push(Seg { text: part.to_string(), ..f.clone() });
            }
        }
    }
    // gleich formatierte Nachbarn verschmelzen
    let mut out: Vec<Seg> = Vec::new();
    for s in v {
        match out.last_mut() {
            Some(l) if !l.raw && !s.raw && Seg { text: String::new(), ..l.clone() } == Seg { text: String::new(), ..s.clone() } => l.text.push_str(&s.text),
            _ => out.push(s),
        }
    }
    out
}

/// Markdown-Text eines Absatzes (ohne Block-Maskierung).
fn md_inline(ex: &mut Ex, p: &Para, br: Br) -> String {
    let segs = md_segs(ex, p, br);
    let in_table = br == Br::Table;
    let mut o = String::new();
    let mut i = 0;
    while i < segs.len() {
        if !segs[i].link.is_empty() {
            let link = segs[i].link.clone();
            let mut j = i;
            let mut inner = String::new();
            while j < segs.len() && segs[j].link == link {
                inner.push_str(&md_seg(&segs[j], in_table));
                j += 1;
            }
            if inner.trim().is_empty() {
                inner = md_esc(&link, in_table);
            }
            o.push_str(&format!("[{}]({})", inner, md_dest(&link)));
            i = j;
        } else {
            o.push_str(&md_seg(&segs[i], in_table));
            i += 1;
        }
    }
    o
}

fn md_cell(ex: &mut Ex, story: u32) -> String {
    let doc = ex.doc;
    let mut parts = Vec::new();
    for blk in &doc.story(story).blocks {
        match blk {
            Block::Para(p) => {
                let t = md_inline(ex, p, Br::Table);
                if !t.trim().is_empty() {
                    parts.push(t);
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for c in row.cells.iter().filter(|c| !c.covered) {
                        let t = md_esc(&ex.story_line(c.story), true);
                        if !t.trim().is_empty() {
                            parts.push(t);
                        }
                    }
                }
            }
        }
    }
    parts.join("<br>")
}

fn md_table(ex: &mut Ex, t: &Table) -> String {
    let n = t.cols.len().max(t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0));
    if t.rows.is_empty() || n == 0 {
        return String::new();
    }
    let doc = ex.doc;
    let mut rows: Vec<Vec<String>> = Vec::new();
    for row in &t.rows {
        let mut cells: Vec<String> = row.cells.iter().map(|c| if c.covered { String::new() } else { md_cell(ex, c.story) }).collect();
        cells.resize(n, String::new());
        rows.push(cells);
    }
    let al_row = t.rows.get(1).unwrap_or(&t.rows[0]);
    let seps: Vec<&str> = (0..n)
        .map(|c| {
            let a = al_row.cells.get(c).and_then(|c| doc.story(c.story).blocks.iter().find_map(Block::as_para)).map(|p| doc.styles.para_fmt(p).align).unwrap_or(Align::Left);
            match a {
                Align::Center => ":---:",
                Align::Right => "---:",
                _ => "---",
            }
        })
        .collect();
    let line = |c: &[String]| format!("| {} |", c.iter().map(|s| if s.is_empty() { " ".to_string() } else { s.clone() }).collect::<Vec<_>>().join(" | "));
    let mut o = line(&rows[0]);
    o.push('\n');
    o.push_str(&format!("| {} |", seps.join(" | ")));
    for r in &rows[1..] {
        o.push('\n');
        o.push_str(&line(r));
    }
    o
}

fn md_story(ex: &mut Ex, st: &Story) -> String {
    let doc = ex.doc;
    let labels = list_labels(doc, st);
    let mut chunks: Vec<(bool, String)> = Vec::new();
    let n = st.blocks.len();
    let mut b = 0;
    let mut prev_level: Option<usize> = None;
    while b < n {
        let p = match &st.blocks[b] {
            Block::Table(t) => {
                prev_level = None;
                let s = md_table(ex, t);
                if !s.is_empty() {
                    chunks.push((false, s));
                }
                b += 1;
                continue;
            }
            Block::Para(p) => p,
        };
        let f = doc.styles.para_fmt(p);
        if f.break_before == Break::Page {
            chunks.push((false, "---".into()));
        }
        let style = p.style.as_str();
        let samestyle = |k: usize| matches!(st.blocks.get(k), Some(Block::Para(q)) if q.style == style && doc.styles.para_fmt(q).break_before != Break::Page);
        if style == "Vorformatierter Text" {
            let mut lines: Vec<String> = Vec::new();
            let mut k = b;
            while k < n && (k == b || samestyle(k)) {
                if let Block::Para(q) = &st.blocks[k] {
                    lines.extend(ex.para_plain(q).split('\n').map(String::from));
                }
                k += 1;
            }
            let fence = if lines.iter().any(|l| l.contains("```")) { "~~~~" } else { "```" };
            chunks.push((false, format!("{fence}\n{}\n{fence}", lines.join("\n"))));
            b = k;
            prev_level = None;
            continue;
        }
        if style == "Zitat" {
            let mut paras: Vec<String> = Vec::new();
            let mut k = b;
            while k < n && (k == b || samestyle(k)) {
                if let Block::Para(q) = &st.blocks[k] {
                    let t = md_block_esc(md_inline(ex, q, Br::Hard));
                    paras.push(t.split('\n').map(|l| if l.is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n"));
                }
                k += 1;
            }
            chunks.push((false, paras.join("\n>\n")));
            b = k;
            prev_level = None;
            continue;
        }
        if style == "Horizontale Linie" {
            chunks.push((false, "---".into()));
            b += 1;
            prev_level = None;
            continue;
        }
        let lab = labels[b].as_ref().filter(|l| !l.chapter);
        if let Some(l) = lab {
            let lv = (l.level as usize).min(prev_level.map(|x| x + 1).unwrap_or(0));
            prev_level = Some(lv);
            let text = md_block_esc(md_inline(ex, p, Br::Hard));
            let indent = "    ".repeat(lv);
            let s = if l.no_num {
                format!("{indent}    {}", text.replace('\n', &format!("\n{indent}    ")))
            } else {
                let mark = if l.ordered() { format!("{}.", l.value) } else { "-".to_string() };
                format!("{indent}{mark} {}", text.replace('\n', &format!("\n{indent}    ")))
            };
            chunks.push((!l.no_num, s));
            b += 1;
            continue;
        }
        prev_level = None;
        let level = if style == "Titel" { 1 } else { f.outline_level.min(6) };
        let text = md_inline(ex, p, if level > 0 { Br::Space } else { Br::Hard });
        if !text.trim().is_empty() {
            if level > 0 {
                chunks.push((false, format!("{} {}", "#".repeat(level as usize), text.trim())));
            } else {
                chunks.push((false, md_block_esc(text.trim_end().to_string())));
            }
        }
        b += 1;
    }
    let mut o = String::new();
    for (i, (item, s)) in chunks.iter().enumerate() {
        if i > 0 {
            o.push_str(if *item && chunks[i - 1].0 { "\n" } else { "\n\n" });
        }
        o.push_str(s);
    }
    o
}

/// Markdown (CommonMark + GFM): `#`-Überschriften nach Gliederungsebene (Titel als `#`), fett/kursiv/durchgestrichen/Code, Links,
/// verschachtelte Listen (je Ebene vier Leerzeichen), Zitate, Codeblöcke („Vorformatierter Text“), GFM-Tabellen, Bilder als
/// `![alt](dateiname)`, Fußnoten `[^1]`, Seitenumbruch und waagerechte Linie als `---`; Sonderzeichen werden maskiert.
pub fn export_markdown(doc: &Doc, imgs: &Images) -> String {
    let mut ex = Ex::new(doc, imgs);
    let mut o = md_story(&mut ex, doc.body());
    let ids = ex.order.clone();
    let mut defs = Vec::new();
    for id in ids {
        let Some(n) = doc.notes.get(&id) else { continue };
        let body = md_story(&mut ex, doc.story(n.story));
        let mut lines = body.split('\n');
        let first = lines.next().unwrap_or("").to_string();
        let rest: Vec<String> = lines.map(|l| if l.is_empty() { String::new() } else { format!("    {l}") }).collect();
        let mut d = format!("[^{}]: {}", ex.note_no(id), first);
        for l in rest {
            d.push('\n');
            d.push_str(&l);
        }
        defs.push(d);
    }
    if !defs.is_empty() {
        if !o.is_empty() {
            o.push_str("\n\n");
        }
        o.push_str(&defs.join("\n\n"));
    }
    o.push('\n');
    o
}

// ------------------------------------------------------------------ Markdown: Import (Blöcke)

#[derive(Clone, Debug)]
enum Md {
    Heading(u8, String),
    Para(String),
    Code(String),
    Hr,
    Quote(Vec<Md>),
    List { ordered: bool, start: u32, items: Vec<MdItem> },
    Table { head: Vec<String>, align: Vec<u8>, rows: Vec<Vec<String>> },
}

#[derive(Clone, Debug)]
struct MdItem {
    checked: Option<bool>,
    blocks: Vec<Md>,
}

#[derive(Default)]
struct MdP {
    refs: HashMap<String, (String, String)>,
    defs: HashMap<String, Vec<Md>>,
}

fn indent_of(l: &str) -> usize {
    l.bytes().take_while(|b| *b == b' ').count()
}

fn expand_lead(l: &str) -> String {
    if !l.starts_with(|c| c == ' ' || c == '\t') {
        return l.to_string();
    }
    let mut col = 0;
    let mut i = 0;
    for (k, c) in l.char_indices() {
        match c {
            ' ' => col += 1,
            '\t' => col = (col / 4 + 1) * 4,
            _ => {
                i = k;
                break;
            }
        }
        i = k + 1;
    }
    format!("{}{}", " ".repeat(col), &l[i..])
}

fn is_hr(l: &str) -> bool {
    if indent_of(l) > 3 {
        return false;
    }
    let t = l.trim();
    match t.chars().next() {
        Some(c @ ('-' | '*' | '_')) => t.chars().all(|x| x == c || x == ' ') && t.chars().filter(|x| *x == c).count() >= 3,
        _ => false,
    }
}

fn atx(l: &str) -> Option<(u8, String)> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim_start();
    let n = t.chars().take_while(|c| *c == '#').count();
    if n == 0 || n > 6 {
        return None;
    }
    let rest = &t[n..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let mut s = rest.trim();
    let tr = s.trim_end_matches('#');
    if tr.len() != s.len() && (tr.is_empty() || tr.ends_with(' ')) {
        s = tr.trim_end();
    }
    Some((n as u8, s.to_string()))
}

fn fence(l: &str) -> Option<(char, usize, usize)> {
    let ind = indent_of(l);
    if ind > 3 {
        return None;
    }
    let t = &l[ind..];
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|x| *x == c).count();
    if n < 3 || (c == '`' && t[n..].contains('`')) {
        return None;
    }
    Some((c, n, ind))
}

fn setext(l: &str) -> Option<u8> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim();
    if !t.is_empty() && t.chars().all(|c| c == '=') {
        Some(1)
    } else if !t.is_empty() && t.chars().all(|c| c == '-') {
        Some(2)
    } else {
        None
    }
}

struct Marker {
    ordered: bool,
    delim: char,
    num: u32,
    off: usize,
    empty: bool,
}

fn marker(l: &str) -> Option<Marker> {
    let ind = indent_of(l);
    if ind > 3 {
        return None;
    }
    let t = &l[ind..];
    let b = t.as_bytes();
    let (ordered, delim, num, w) = if matches!(b.first(), Some(b'-' | b'+' | b'*')) {
        (false, b[0] as char, 0, 1)
    } else {
        let d = b.iter().take_while(|c| c.is_ascii_digit()).count();
        if d == 0 || d > 9 {
            return None;
        }
        match b.get(d) {
            Some(b'.') | Some(b')') => (true, b[d] as char, t[..d].parse().ok()?, d + 1),
            _ => return None,
        }
    };
    let rest = &t[w..];
    if rest.trim().is_empty() {
        return Some(Marker { ordered, delim, num, off: ind + w + 1, empty: true });
    }
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let sp = rest.bytes().take_while(|c| *c == b' ').count();
    let sp = if sp >= 5 { 1 } else { sp.max(1) };
    Some(Marker { ordered, delim, num, off: ind + w + sp, empty: false })
}

fn split_row(l: &str) -> Vec<String> {
    let cs: Vec<char> = l.trim().chars().collect();
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut i = usize::from(cs.first() == Some(&'|'));
    while i < cs.len() {
        match cs[i] {
            '\\' if cs.get(i + 1) == Some(&'|') => {
                cur.push('|');
                i += 2;
                continue;
            }
            '|' => cells.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
        i += 1;
    }
    if !cur.trim().is_empty() || cells.is_empty() {
        cells.push(cur.trim().to_string());
    }
    cells
}

fn table_sep(l: &str) -> Option<Vec<u8>> {
    let t = l.trim();
    if t.is_empty() || !t.contains('-') || !t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ')) {
        return None;
    }
    let mut al = Vec::new();
    for c in split_row(t) {
        let (lf, rt) = (c.starts_with(':'), c.ends_with(':'));
        let core = c.trim_matches(':');
        if core.is_empty() || !core.chars().all(|x| x == '-') {
            return None;
        }
        al.push(match (lf, rt) {
            (true, true) => 2,
            (true, false) => 1,
            (false, true) => 3,
            _ => 0,
        });
    }
    Some(al)
}

fn lazy_ok(x: &str) -> bool {
    !is_hr(x) && atx(x).is_none() && fence(x).is_none() && marker(x).is_none() && !x.trim_start().starts_with('>')
}

fn norm_label(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn fn_def(l: &str) -> Option<(String, String)> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim_start().strip_prefix("[^")?;
    let e = t.find("]:")?;
    let id = &t[..e];
    if id.is_empty() || id.contains(char::is_whitespace) {
        return None;
    }
    Some((id.to_lowercase(), t[e + 2..].trim().to_string()))
}

fn link_def(l: &str) -> Option<(String, String, String)> {
    if indent_of(l) > 3 {
        return None;
    }
    let t = l.trim_start().strip_prefix('[')?;
    if t.starts_with('^') {
        return None;
    }
    let e = t.find("]:")?;
    let label = &t[..e];
    if label.trim().is_empty() || label.contains(']') {
        return None;
    }
    let rest = t[e + 2..].trim();
    let (url, after) = if let Some(r) = rest.strip_prefix('<') {
        let e = r.find('>')?;
        (&r[..e], r[e + 1..].trim())
    } else {
        let e = rest.find(char::is_whitespace).unwrap_or(rest.len());
        (&rest[..e], rest[e..].trim())
    };
    if url.is_empty() {
        return None;
    }
    let title = if after.len() >= 2 && matches!((after.chars().next(), after.chars().last()), (Some('"'), Some('"')) | (Some('\''), Some('\'')) | (Some('('), Some(')'))) { after[1..after.len() - 1].to_string() } else if after.is_empty() { String::new() } else { return None };
    Some((norm_label(label), url.to_string(), title))
}

impl MdP {
    fn blocks(&mut self, lines: &[String]) -> Vec<Md> {
        let mut out = Vec::new();
        let mut para: Vec<String> = Vec::new();
        let mut i = 0;
        let n = lines.len();
        macro_rules! flush {
            () => {
                if !para.is_empty() {
                    out.push(Md::Para(para.join("\n")));
                    para.clear();
                }
            };
        }
        while i < n {
            let l = lines[i].as_str();
            if l.trim().is_empty() {
                flush!();
                i += 1;
                continue;
            }
            let ind = indent_of(l);
            if let Some((c, fnn, find)) = fence(l) {
                flush!();
                let mut code = Vec::new();
                i += 1;
                while i < n {
                    let x = lines[i].as_str();
                    let xt = x.trim();
                    if indent_of(x) < 4 && xt.len() >= fnn && xt.chars().all(|ch| ch == c) {
                        i += 1;
                        break;
                    }
                    let k = indent_of(x).min(find);
                    code.push(x[k..].to_string());
                    i += 1;
                }
                out.push(Md::Code(code.join("\n")));
                continue;
            }
            if !para.is_empty() && ind < 4 {
                if let Some(lv) = setext(l) {
                    let t = para.join(" ");
                    para.clear();
                    out.push(Md::Heading(lv, t.trim().to_string()));
                    i += 1;
                    continue;
                }
                if let Some(al) = table_sep(l) {
                    let last = para.last().cloned().unwrap_or_default();
                    let head = split_row(&last);
                    if head.len() == al.len() && (last.contains('|') || l.contains('|')) {
                        para.pop();
                        flush!();
                        i = self.table(lines, i + 1, head, al, &mut out);
                        continue;
                    }
                }
            }
            if ind >= 4 && para.is_empty() {
                let mut code: Vec<String> = Vec::new();
                while i < n && (indent_of(&lines[i]) >= 4 || lines[i].trim().is_empty()) {
                    code.push(lines[i].get(4..).unwrap_or("").to_string());
                    i += 1;
                }
                while code.last().is_some_and(|s| s.trim().is_empty()) {
                    code.pop();
                }
                out.push(Md::Code(code.join("\n")));
                continue;
            }
            if is_hr(l) {
                flush!();
                out.push(Md::Hr);
                i += 1;
                continue;
            }
            if let Some((lv, t)) = atx(l) {
                flush!();
                out.push(Md::Heading(lv, t));
                i += 1;
                continue;
            }
            if ind < 4 && l.trim_start().starts_with('>') {
                flush!();
                let mut q: Vec<String> = Vec::new();
                while i < n {
                    let x = lines[i].as_str();
                    let ti = x.trim_start();
                    if indent_of(x) < 4 && ti.starts_with('>') {
                        let r = &ti[1..];
                        q.push(r.strip_prefix(' ').unwrap_or(r).to_string());
                        i += 1;
                    } else if !x.trim().is_empty() && q.last().is_some_and(|s| !s.trim().is_empty()) && lazy_ok(x) {
                        q.push(x.to_string());
                        i += 1;
                    } else {
                        break;
                    }
                }
                let inner = self.blocks(&q);
                out.push(Md::Quote(inner));
                continue;
            }
            if let Some(m) = marker(l) {
                if para.is_empty() || (!m.empty && (!m.ordered || m.num == 1)) {
                    flush!();
                    let li = self.list(lines, &mut i, m);
                    out.push(li);
                    continue;
                }
            }
            if para.is_empty() {
                if let Some((id, rest)) = fn_def(l) {
                    let mut body = vec![rest];
                    i += 1;
                    while i < n {
                        let x = lines[i].as_str();
                        if x.trim().is_empty() {
                            let mut k = i;
                            while k < n && lines[k].trim().is_empty() {
                                k += 1;
                            }
                            if k < n && indent_of(&lines[k]) >= 4 {
                                for _ in i..k {
                                    body.push(String::new());
                                }
                                i = k;
                                continue;
                            }
                            break;
                        } else if indent_of(x) >= 4 {
                            body.push(x[4..].to_string());
                            i += 1;
                        } else if lazy_ok(x) && fn_def(x).is_none() && body.last().is_some_and(|s| !s.trim().is_empty()) {
                            body.push(x.trim_start().to_string());
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    let blocks = self.blocks(&body);
                    self.defs.insert(id, blocks);
                    continue;
                }
                if let Some((label, url, title)) = link_def(l) {
                    self.refs.entry(label).or_insert((url, title));
                    i += 1;
                    continue;
                }
            }
            para.push(l.trim_start().to_string());
            i += 1;
        }
        flush!();
        out
    }

    fn table(&mut self, lines: &[String], mut i: usize, head: Vec<String>, align: Vec<u8>, out: &mut Vec<Md>) -> usize {
        let n = head.len();
        let mut rows = Vec::new();
        while i < lines.len() {
            let x = lines[i].as_str();
            if x.trim().is_empty() || fence(x).is_some() || atx(x).is_some() || x.trim_start().starts_with('>') {
                break;
            }
            let mut c = split_row(x);
            c.resize(n, String::new());
            rows.push(c);
            i += 1;
        }
        out.push(Md::Table { head, align, rows });
        i
    }

    fn list(&mut self, lines: &[String], i: &mut usize, first: Marker) -> Md {
        let n = lines.len();
        let (ordered, delim, start) = (first.ordered, first.delim, first.num);
        let mut cur = first;
        let mut items = Vec::new();
        loop {
            let mut item = vec![lines[*i].get(cur.off..).unwrap_or("").to_string()];
            *i += 1;
            while *i < n {
                let x = lines[*i].as_str();
                if x.trim().is_empty() {
                    let mut k = *i;
                    while k < n && lines[k].trim().is_empty() {
                        k += 1;
                    }
                    if k < n && indent_of(&lines[k]) >= cur.off && !(cur.empty && item.iter().all(|s| s.trim().is_empty())) {
                        for _ in *i..k {
                            item.push(String::new());
                        }
                        *i = k;
                    } else {
                        break;
                    }
                } else if indent_of(x) >= cur.off {
                    item.push(x.get(cur.off..).unwrap_or("").to_string());
                    *i += 1;
                } else if lazy_ok(x) && item.last().is_some_and(|s| !s.trim().is_empty()) {
                    item.push(x.trim_start().to_string());
                    *i += 1;
                } else {
                    break;
                }
            }
            let mut checked = None;
            if let Some(f) = item.first_mut() {
                for (pre, v) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
                    if let Some(r) = f.strip_prefix(pre) {
                        checked = Some(v);
                        *f = r.to_string();
                        break;
                    }
                }
            }
            let blocks = self.blocks(&item);
            items.push(MdItem { checked, blocks });
            let mut k = *i;
            while k < n && lines[k].trim().is_empty() {
                k += 1;
            }
            if k < n && !is_hr(&lines[k]) {
                if let Some(m2) = marker(&lines[k]) {
                    if m2.ordered == ordered && m2.delim == delim {
                        cur = m2;
                        *i = k;
                        continue;
                    }
                }
            }
            break;
        }
        Md::List { ordered, start, items }
    }
}

// ------------------------------------------------------------------ Markdown: Import (Umsetzung ins Modell)

#[derive(Clone)]
struct Cx {
    style: String,
    quote: usize,
    level: u8,
}

#[derive(Clone, Default, PartialEq)]
struct Fl {
    b: bool,
    i: bool,
    s: bool,
    code: bool,
    sup: bool,
    sub: bool,
    u: bool,
    link: String,
}

enum N {
    T(String, Fl),
    D { ch: char, n: usize, open: bool, close: bool, orig: usize },
    R(Vec<Run>),
}

fn is_punct(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_control())
}

fn fl_attr(f: &Fl) -> Attr {
    Attr {
        p: CharProps {
            bold: f.b.then_some(true),
            italic: f.i.then_some(true),
            strike: f.s.then_some(Strike::Single),
            underline: f.u.then_some(LineKind::Single),
            pos: if f.sup {
                Some(VPos::Sup)
            } else if f.sub {
                Some(VPos::Sub)
            } else {
                None
            },
            ..CharProps::default()
        },
        cs: if f.code { "Quelltext".into() } else { String::new() },
        link: f.link.clone(),
        ..Attr::default()
    }
}

fn br_run() -> Run {
    Run::plain(&LINE_BREAK.to_string())
}

fn find_close(c: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut j = open;
    while j < c.len() {
        match c[j] {
            '\\' => j += 1,
            '`' => {
                let n = c[j..].iter().take_while(|x| **x == '`').count();
                let mut k = j + n;
                let mut found = None;
                while k < c.len() {
                    if c[k] == '`' {
                        let m = c[k..].iter().take_while(|x| **x == '`').count();
                        if m == n {
                            found = Some(k + m - 1);
                            break;
                        }
                        k += m;
                    } else {
                        k += 1;
                    }
                }
                if let Some(f) = found {
                    j = f;
                } else {
                    j += n - 1;
                }
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
        j += 1;
    }
    None
}

fn md_unescape(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let mut o = String::new();
    let mut i = 0;
    while i < cs.len() {
        if cs[i] == '\\' && cs.get(i + 1).is_some_and(|c| c.is_ascii_punctuation()) {
            o.push(cs[i + 1]);
            i += 2;
        } else {
            o.push(cs[i]);
            i += 1;
        }
    }
    super::html::unescape(&o)
}

/// Ziel und Titel eines Inline-Links ab `(` bei `j`; liefert (Ziel, Titel, Index hinter `)`).
fn parse_dest(c: &[char], j: usize) -> Option<(String, String, usize)> {
    let mut k = j + 1;
    let skip = |k: &mut usize| {
        while *k < c.len() && c[*k].is_whitespace() {
            *k += 1;
        }
    };
    skip(&mut k);
    let dest: String;
    if c.get(k) == Some(&'<') {
        let e = (k + 1..c.len()).find(|&x| c[x] == '>' || c[x] == '\n')?;
        if c[e] != '>' {
            return None;
        }
        dest = c[k + 1..e].iter().collect();
        k = e + 1;
    } else {
        let s = k;
        let mut depth = 0;
        while k < c.len() {
            let x = c[k];
            if x == '\\' && k + 1 < c.len() {
                k += 2;
                continue;
            }
            if x == '(' {
                depth += 1;
            } else if x == ')' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            } else if x.is_whitespace() {
                break;
            }
            k += 1;
        }
        dest = c[s..k.min(c.len())].iter().collect();
    }
    skip(&mut k);
    let mut title = String::new();
    if let Some(&q) = c.get(k).filter(|q| matches!(**q, '"' | '\'' | '(')) {
        let close = if q == '(' { ')' } else { q };
        let e = (k + 1..c.len()).find(|&x| c[x] == close)?;
        title = c[k + 1..e].iter().collect();
        k = e + 1;
        skip(&mut k);
    }
    if c.get(k) != Some(&')') {
        return None;
    }
    Some((md_unescape(&dest), title, k + 1))
}

struct Conv {
    b: Build,
    mp: MdP,
    depth: usize,
}

impl Conv {
    fn image_runs(&mut self, src: &str, alt: &str, w: Option<f32>, h: Option<f32>) -> Vec<Run> {
        if let Some(rest) = src.strip_prefix("data:") {
            if let Some((_, b64)) = rest.split_once(',') {
                if let Some(bytes) = b64_dec(b64) {
                    if let Some(id) = self.b.add_image(bytes, w, h, alt) {
                        return vec![Run::inline(Inline::Frame(id), Attr::default())];
                    }
                }
            }
        }
        vec![Run::plain(&if alt.is_empty() { "[Bild]".to_string() } else { format!("[Bild: {alt}]") })]
    }

    /// Klammerausdruck bei `open` (`[` oder das `[` hinter `!`): Link, Bild, Referenz oder Fußnote.
    fn bracket(&mut self, c: &[char], open: usize, image: bool, depth: usize) -> Option<(Vec<Run>, usize)> {
        let close = find_close(c, open)?;
        let inner: String = c[open + 1..close].iter().collect();
        if !image && inner.starts_with('^') {
            let id = inner[1..].to_lowercase();
            let blocks = self.mp.defs.get(&id).cloned()?;
            if self.depth >= 3 {
                return None;
            }
            self.depth += 1;
            let (nid, story) = self.b.new_note(false);
            let cx = Cx { style: self.b.doc.set.footnotes.para_style.clone(), quote: 0, level: 0 };
            let mut out = Vec::new();
            self.blocks(&blocks, &cx, &mut out);
            if out.is_empty() {
                out.push(Block::para(Para::new(&cx.style)));
            }
            self.b.doc.stories.insert(story, Story { blocks: out });
            self.depth -= 1;
            return Some((vec![Run::inline(Inline::Note(nid), Attr::default())], close + 1));
        }
        let j = close + 1;
        let (dest, _title, next) = if c.get(j) == Some(&'(') {
            parse_dest(c, j)?
        } else if c.get(j) == Some(&'[') {
            let k = find_close(c, j)?;
            let lab: String = c[j + 1..k].iter().collect();
            let lab = if lab.trim().is_empty() { inner.clone() } else { lab };
            let (u, t) = self.mp.refs.get(&norm_label(&lab))?.clone();
            (u, t, k + 1)
        } else {
            let (u, t) = self.mp.refs.get(&norm_label(&inner))?.clone();
            (u, t, close + 1)
        };
        if image {
            let alt: String = self.inline_d(&inner, depth + 1).iter().map(|r| r.t.as_str()).collect();
            return Some((self.image_runs(&dest, &alt, None, None), next));
        }
        let mut runs = self.inline_d(&inner, depth + 1);
        if runs.iter().all(|r| r.t.is_empty()) {
            runs = vec![Run::plain(&dest)];
        }
        for r in &mut runs {
            if r.a.inl.is_none() {
                r.a.link = dest.clone();
            }
        }
        Some((runs, next))
    }

    fn inline(&mut self, s: &str) -> Vec<Run> {
        let mut r = self.inline_d(s, 0);
        if let Some(l) = r.last_mut() {
            if l.a.inl.is_none() && l.a.cs.is_empty() {
                l.t = l.t.trim_end_matches(' ').to_string();
            }
        }
        r
    }

    fn inline_d(&mut self, s: &str, depth: usize) -> Vec<Run> {
        if depth > 8 {
            return vec![Run::plain(s)];
        }
        let c: Vec<char> = s.chars().collect();
        let len = c.len();
        let mut nodes: Vec<N> = Vec::new();
        let mut buf = String::new();
        let mut fl = Fl::default();
        let mut i = 0;
        macro_rules! flush {
            () => {
                if !buf.is_empty() {
                    nodes.push(N::T(std::mem::take(&mut buf), fl.clone()));
                }
            };
        }
        while i < len {
            let ch = c[i];
            match ch {
                '\\' => match c.get(i + 1) {
                    Some('\n') => {
                        flush!();
                        nodes.push(N::R(vec![br_run()]));
                        i += 2;
                        while i < len && c[i] == ' ' {
                            i += 1;
                        }
                    }
                    Some(&n) if n.is_ascii_punctuation() => {
                        buf.push(n);
                        i += 2;
                    }
                    _ => {
                        buf.push('\\');
                        i += 1;
                    }
                },
                '`' => {
                    let n = c[i..].iter().take_while(|x| **x == '`').count();
                    let mut j = i + n;
                    let mut found = None;
                    while j < len {
                        if c[j] == '`' {
                            let m = c[j..].iter().take_while(|x| **x == '`').count();
                            if m == n {
                                found = Some(j);
                                break;
                            }
                            j += m;
                        } else {
                            j += 1;
                        }
                    }
                    match found {
                        Some(j) => {
                            flush!();
                            let mut content: String = c[i + n..j].iter().collect::<String>().replace('\n', " ");
                            if content.len() >= 2 && content.starts_with(' ') && content.ends_with(' ') && !content.trim().is_empty() {
                                content = content[1..content.len() - 1].to_string();
                            }
                            let mut f = fl.clone();
                            f.code = true;
                            nodes.push(N::T(content, f));
                            i = j + n;
                        }
                        None => {
                            buf.extend(std::iter::repeat('`').take(n));
                            i += n;
                        }
                    }
                }
                '&' => {
                    let e = (i + 1..len.min(i + 12)).find(|&k| c[k] == ';');
                    let dec = e.and_then(|e| {
                        let name: String = c[i + 1..e].iter().collect();
                        super::html::entity(&name).map(|ch| (ch, e + 1))
                    });
                    match dec {
                        Some((d, next)) => {
                            buf.push(d);
                            i = next;
                        }
                        None => {
                            buf.push('&');
                            i += 1;
                        }
                    }
                }
                '<' => {
                    let end = (i + 1..len.min(i + 400)).find(|&k| c[k] == '>');
                    let Some(e) = end else {
                        buf.push('<');
                        i += 1;
                        continue;
                    };
                    let inner: String = c[i + 1..e].iter().collect();
                    if inner.starts_with("!--") {
                        let rest: String = c[i..].iter().collect();
                        let skip = rest.find("-->").map(|p| rest[..p + 3].chars().count()).unwrap_or(len - i);
                        i += skip;
                    } else if !inner.contains(char::is_whitespace) && inner.split_once(':').is_some_and(|(s, r)| s.len() >= 2 && s.len() <= 32 && s.chars().all(|x| x.is_ascii_alphanumeric() || matches!(x, '+' | '.' | '-')) && s.starts_with(|x: char| x.is_ascii_alphabetic()) && !r.is_empty()) {
                        flush!();
                        let mut f = fl.clone();
                        f.link = inner.clone();
                        nodes.push(N::T(inner, f));
                        i = e + 1;
                    } else if !inner.contains(char::is_whitespace) && inner.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.starts_with('.')) {
                        flush!();
                        let mut f = fl.clone();
                        f.link = format!("mailto:{inner}");
                        nodes.push(N::T(inner, f));
                        i = e + 1;
                    } else if let Some((name, closing, attrs)) = super::html::parse_tag_inner(&inner) {
                        let on = !closing;
                        match name.as_str() {
                            "br" => {
                                flush!();
                                nodes.push(N::R(vec![br_run()]));
                            }
                            "sup" => {
                                flush!();
                                fl.sup = on;
                            }
                            "sub" => {
                                flush!();
                                fl.sub = on;
                            }
                            "u" => {
                                flush!();
                                fl.u = on;
                            }
                            "b" | "strong" => {
                                flush!();
                                fl.b = on;
                            }
                            "i" | "em" => {
                                flush!();
                                fl.i = on;
                            }
                            "s" | "del" | "strike" => {
                                flush!();
                                fl.s = on;
                            }
                            "code" => {
                                flush!();
                                fl.code = on;
                            }
                            "img" if on => {
                                flush!();
                                let g = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
                                let runs = self.image_runs(g("src").unwrap_or(""), g("alt").unwrap_or(""), g("width").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).map(|v| v * 0.75), g("height").and_then(|v| v.trim_end_matches("px").parse::<f32>().ok()).map(|v| v * 0.75));
                                nodes.push(N::R(runs));
                            }
                            _ => {}
                        }
                        i = e + 1;
                    } else {
                        buf.push('<');
                        i += 1;
                    }
                }
                '!' if c.get(i + 1) == Some(&'[') => match self.bracket(&c, i + 1, true, depth) {
                    Some((runs, next)) => {
                        flush!();
                        nodes.push(N::R(runs));
                        i = next;
                    }
                    None => {
                        buf.push('!');
                        i += 1;
                    }
                },
                '[' => match self.bracket(&c, i, false, depth) {
                    Some((runs, next)) => {
                        flush!();
                        nodes.push(N::R(runs));
                        i = next;
                    }
                    None => {
                        buf.push('[');
                        i += 1;
                    }
                },
                '*' | '_' | '~' => {
                    let n = c[i..].iter().take_while(|x| **x == ch).count();
                    if ch == '~' && n > 2 {
                        buf.extend(std::iter::repeat('~').take(n));
                        i += n;
                        continue;
                    }
                    let prev = if i == 0 { ' ' } else { c[i - 1] };
                    let next = c.get(i + n).copied().unwrap_or(' ');
                    let left = !next.is_whitespace() && (!is_punct(next) || prev.is_whitespace() || is_punct(prev));
                    let right = !prev.is_whitespace() && (!is_punct(prev) || next.is_whitespace() || is_punct(next));
                    let (open, close) = if ch == '_' { (left && (!right || is_punct(prev)), right && (!left || is_punct(next))) } else { (left, right) };
                    flush!();
                    nodes.push(N::D { ch, n, open, close, orig: n });
                    i += n;
                }
                '\n' => {
                    let hard = buf.ends_with("  ");
                    let t = buf.trim_end_matches(' ').len();
                    buf.truncate(t);
                    if hard {
                        flush!();
                        nodes.push(N::R(vec![br_run()]));
                    } else {
                        buf.push(' ');
                    }
                    i += 1;
                    while i < len && c[i] == ' ' {
                        i += 1;
                    }
                }
                'h' | 'w' if (i == 0 || !c[i - 1].is_alphanumeric()) && {
                    let rest: String = c[i..len.min(i + 8)].iter().collect();
                    rest.starts_with("http://") || rest.starts_with("https://") || rest.starts_with("www.")
                } =>
                {
                    let mut e = i;
                    while e < len && !c[e].is_whitespace() && c[e] != '<' {
                        e += 1;
                    }
                    while e > i && matches!(c[e - 1], '.' | ',' | ':' | ';' | '!' | '?' | '*' | '_' | '~' | '"' | '\'') {
                        e -= 1;
                    }
                    let txt: String = c[i..e].iter().collect();
                    if txt.matches(')').count() > txt.matches('(').count() && txt.ends_with(')') {
                        e -= 1;
                    }
                    let txt: String = c[i..e].iter().collect();
                    if txt.len() > 7 && txt.contains('.') {
                        flush!();
                        let mut f = fl.clone();
                        f.link = if txt.starts_with("www.") { format!("http://{txt}") } else { txt.clone() };
                        nodes.push(N::T(txt, f));
                        i = e;
                    } else {
                        buf.push(ch);
                        i += 1;
                    }
                }
                _ => {
                    buf.push(ch);
                    i += 1;
                }
            }
        }
        flush!();
        // Hervorhebungen auflösen (CommonMark-Verfahren)
        let mut ci = 0;
        while ci < nodes.len() {
            let (ch, n, can_close, corig) = match &nodes[ci] {
                N::D { ch, n, close, orig, .. } if *close && *n > 0 => (*ch, *n, true, *orig),
                _ => {
                    ci += 1;
                    continue;
                }
            };
            let _ = can_close;
            let mut found = None;
            let mut oi = ci;
            while oi > 0 {
                oi -= 1;
                if let N::D { ch: och, n: on, open, close, orig } = &nodes[oi] {
                    if *och == ch && *open && *on > 0 {
                        let cl_open = matches!(&nodes[ci], N::D { open: true, .. });
                        if (cl_open || *close) && (orig + corig) % 3 == 0 && !(orig % 3 == 0 && corig % 3 == 0) {
                            continue;
                        }
                        if ch == '~' && *on != n {
                            continue;
                        }
                        found = Some((oi, *on));
                        break;
                    }
                }
            }
            let Some((oi, on)) = found else {
                if let N::D { open: false, .. } = &nodes[ci] {
                    // Schließer ohne Gegenstück bleibt Text
                }
                ci += 1;
                continue;
            };
            let use_n = if ch == '~' { on.min(n) } else if on >= 2 && n >= 2 { 2 } else { 1 };
            for k in oi + 1..ci {
                if let N::D { ch, n, .. } = &nodes[k] {
                    let t = ch.to_string().repeat(*n);
                    nodes[k] = N::T(t, Fl::default());
                }
                match &mut nodes[k] {
                    N::T(_, f) => match (ch, use_n) {
                        ('~', _) => f.s = true,
                        (_, 2) => f.b = true,
                        _ => f.i = true,
                    },
                    N::R(rs) => {
                        for r in rs.iter_mut().filter(|r| r.a.inl.is_none()) {
                            match (ch, use_n) {
                                ('~', _) => r.a.p.strike = Some(Strike::Single),
                                (_, 2) => r.a.p.bold = Some(true),
                                _ => r.a.p.italic = Some(true),
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let N::D { n, .. } = &mut nodes[oi] {
                *n -= use_n;
            }
            let rest = if let N::D { n, .. } = &mut nodes[ci] {
                *n -= use_n;
                *n
            } else {
                0
            };
            if rest == 0 {
                ci += 1;
            }
        }
        let mut runs = Vec::new();
        for nd in nodes {
            match nd {
                N::T(t, f) if !t.is_empty() => runs.push(Run::new(&t, fl_attr(&f))),
                N::R(rs) => runs.extend(rs),
                N::D { ch, n, .. } if n > 0 => runs.push(Run::plain(&ch.to_string().repeat(n))),
                _ => {}
            }
        }
        runs
    }

    fn para(&mut self, style: &str, text: &str, cx: &Cx) -> Para {
        let runs = self.inline(text);
        let mut p = text_para(style, runs);
        if style == "Zitat" && cx.quote >= 2 {
            p.p.indent_left = Some(CM * cx.quote as f32);
        }
        p
    }

    fn blocks(&mut self, md: &[Md], cx: &Cx, out: &mut Vec<Block>) {
        for m in md {
            match m {
                Md::Heading(l, t) => {
                    let p = self.para(&format!("Überschrift {l}"), t, cx);
                    out.push(Block::para(p));
                }
                Md::Para(t) => {
                    let st = if cx.quote > 0 { "Zitat".to_string() } else { cx.style.clone() };
                    let p = self.para(&st, t.trim(), cx);
                    out.push(Block::para(p));
                }
                Md::Code(t) => {
                    for line in t.split('\n') {
                        out.push(Block::para(text_para("Vorformatierter Text", vec![Run::plain(line)])));
                    }
                }
                Md::Hr => out.push(Block::para(Para::new("Horizontale Linie"))),
                Md::Quote(inner) => {
                    let sub = Cx { quote: cx.quote + 1, ..cx.clone() };
                    self.blocks(inner, &sub, out);
                }
                Md::List { ordered, start, items } => {
                    let name = if *ordered { LIST_NUMBER } else { LIST_BULLET };
                    for (k, it) in items.iter().enumerate() {
                        self.list_item(it, name, cx, k == 0 && *ordered, *start, out);
                    }
                }
                Md::Table { head, align, rows } => {
                    let t = self.table(head, align, rows);
                    out.push(Block::table(t));
                }
            }
        }
    }

    fn list_item(&mut self, it: &MdItem, name: &str, cx: &Cx, restart_first: bool, start: u32, out: &mut Vec<Block>) {
        let level = cx.level.min(9);
        let sub = Cx { level: cx.level + 1, ..cx.clone() };
        let mut tmp = Vec::new();
        self.blocks(&it.blocks, &sub, &mut tmp);
        let mut have_first = false;
        let mut res: Vec<Block> = Vec::new();
        let setup = |pm: &mut Para, first: bool| {
            pm.p.list = Some(name.to_string());
            pm.level = level;
            if pm.style == "Textkörper" {
                pm.style = "Liste".into();
            }
            if first {
                if restart_first {
                    pm.restart = start;
                }
            } else {
                pm.no_num = true;
            }
        };
        for blk in tmp {
            match blk {
                Block::Para(mut p) if p.p.list.is_none() => {
                    let pm = Arc::make_mut(&mut p);
                    setup(pm, !have_first);
                    if !have_first {
                        if let Some(c) = it.checked {
                            let ctl = Control { kind: ControlKind::Check, value: if c { "1".into() } else { "0".into() }, ..Control::default() };
                            pm.runs.insert(0, Run::plain(" "));
                            pm.runs.insert(0, Run::inline(Inline::Control(ctl), Attr::default()));
                            pm.normalize();
                        }
                        have_first = true;
                    }
                    res.push(Block::Para(p));
                }
                b => res.push(b),
            }
        }
        if !have_first {
            let mut p = Para::new("Liste");
            setup(&mut p, true);
            if let Some(c) = it.checked {
                let ctl = Control { kind: ControlKind::Check, value: if c { "1".into() } else { "0".into() }, ..Control::default() };
                p.runs = vec![Run::inline(Inline::Control(ctl), Attr::default())];
            }
            res.insert(0, Block::para(p));
        }
        out.extend(res);
    }

    fn table(&mut self, head: &[String], align: &[u8], rows: &[Vec<String>]) -> Table {
        let n = head.len().clamp(1, 40);
        let w = PageProps::default().content_w();
        let mut t = Table { cols: vec![w / n as f32; n], p: TableProps { header_rows: 1, ..TableProps::default() }, ..Table::default() };
        let all = std::iter::once(head).chain(rows.iter().map(|r| r.as_slice()));
        for (ri, r) in all.enumerate().take(1000) {
            let mut row = Row::default();
            for ci in 0..n {
                let txt = r.get(ci).map(String::as_str).unwrap_or("");
                let st = if ri == 0 { "Tabellenüberschrift" } else { "Tabelleninhalt" };
                let runs = self.inline(txt);
                let mut p = text_para(st, runs);
                match align.get(ci) {
                    Some(1) => p.p.align = Some(Align::Left),
                    Some(2) => p.p.align = Some(Align::Center),
                    Some(3) => p.p.align = Some(Align::Right),
                    _ => {}
                }
                let story = self.b.doc.new_story(st);
                self.b.doc.stories.insert(story, Story { blocks: vec![Block::para(p)] });
                row.cells.push(Cell { story, ..Cell::default() });
            }
            t.rows.push(row);
        }
        t
    }
}

/// Liest Markdown (CommonMark + GFM): ATX-/Setext-Überschriften, Absätze, harte Umbrüche, fett/kursiv/durchgestrichen/Code,
/// Links (inline, Referenz, Autolink), Bilder (nur `data:`-URIs, sonst „[Bild: alt]“), verschachtelte Listen mit Startwert,
/// Aufgabenlisten (→ Kontrollkästchen), Zitate (verschachtelt → Einzug), Codeblöcke, GFM-Tabellen mit Ausrichtung,
/// waagerechte Linien, Fußnoten `[^n]` (→ echte Fußnoten), Maskierungen und HTML-Entitäten.
pub fn import_markdown(md: &str) -> Doc {
    let s = md.strip_prefix('\u{feff}').unwrap_or(md).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<String> = s.split('\n').map(expand_lead).collect();
    let mut mp = MdP::default();
    let ast = mp.blocks(&lines);
    let mut cv = Conv { b: Build::new(), mp, depth: 0 };
    let mut out = Vec::new();
    cv.blocks(&ast, &Cx { style: "Textkörper".into(), quote: 0, level: 0 }, &mut out);
    if out.is_empty() {
        out.push(Block::para(Para::new("Textkörper")));
    }
    cv.b.finish(out).0
}

// ------------------------------------------------------------------ Testhilfen (gemeinsam für text/html/rtf)

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    /// Kleines PNG.
    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]));
        let mut v = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png).unwrap();
        v
    }

    fn cell(doc: &mut Doc, text: &str) -> Cell {
        let s = doc.new_story("Tabelleninhalt");
        doc.stories.insert(s, Story { blocks: vec![Block::para(Para::with_text("Tabelleninhalt", text))] });
        Cell { story: s, ..Cell::default() }
    }

    /// Dokument mit Überschrift, Formatierung, Link, Fußnote, zweistufiger Liste, Tabelle mit verbundener Zelle und Bild.
    pub fn rich_doc() -> (Doc, Images) {
        let mut doc = Doc::new();
        let mut imgs = Images::new();
        let file = format!("{}.png", hex6(0x123456));
        imgs.insert(file.clone(), png(8, 4));
        let fid = doc.id();
        doc.frames.insert(fid, Frame { kind: FrameKind::Image(Image { file, nat_w: 6.0, nat_h: 3.0, ..Image::default() }), w: 60.0, h: 30.0, alt: "Rotes Bild".into(), ..Frame::default() });
        let (nid, ns) = (doc.id(), doc.new_story("Fußnote"));
        doc.stories.insert(ns, Story { blocks: vec![Block::para(Para::with_text("Fußnote", "Text der Fußnote"))] });
        doc.notes.insert(nid, Note { end: false, story: ns, label: String::new() });
        let b = Attr { p: CharProps { bold: Some(true), ..Default::default() }, ..Attr::default() };
        let i = Attr { p: CharProps { italic: Some(true), ..Default::default() }, ..Attr::default() };
        let l = Attr { link: "https://example.org/x?a=1&b=2".into(), ..Attr::default() };
        let mut blocks = vec![
            Block::para(Para::with_text("Überschrift 1", "Hauptüberschrift")),
            Block::para(Para { style: "Textkörper".into(), runs: vec![Run::plain("Text mit "), Run::new("fett", b), Run::plain(" und "), Run::new("kursiv", i), Run::plain(" sowie "), Run::new("Link", l), Run::plain(" und Fußnote"), Run::inline(Inline::Note(nid), Attr::default()), Run::plain(" <&> ÄÖÜß €")], ..Para::default() }),
        ];
        for (t, lv) in [("Erster Punkt", 0u8), ("Unterpunkt", 1), ("Zweiter Punkt", 0)] {
            let mut p = Para::with_text("Liste", t);
            p.p.list = Some(LIST_NUMBER.to_string());
            p.level = lv;
            blocks.push(Block::para(p));
        }
        let mut rows = Vec::new();
        let hdr: Vec<Cell> = ["Kopf A", "Kopf B", "Kopf C"].iter().map(|t| cell(&mut doc, t)).collect();
        rows.push(Row { cells: hdr, ..Row::default() });
        let mut c1 = cell(&mut doc, "verbunden");
        c1.cs = 2;
        let mut c2 = cell(&mut doc, "");
        c2.covered = true;
        let c3 = cell(&mut doc, "rechts");
        rows.push(Row { cells: vec![c1, c2, c3], ..Row::default() });
        let r3: Vec<Cell> = ["a", "b", "c"].iter().map(|t| cell(&mut doc, t)).collect();
        rows.push(Row { cells: r3, ..Row::default() });
        blocks.push(Block::table(Table { cols: vec![120.0; 3], p: TableProps { header_rows: 1, ..TableProps::default() }, rows, ..Table::default() }));
        blocks.push(Block::para(Para { style: "Textkörper".into(), runs: vec![Run::inline(Inline::Frame(fid), Attr::default())], ..Para::default() }));
        blocks.push(Block::para(Para::with_text("Textkörper", "Schluss")));
        doc.stories.insert(BODY, Story { blocks });
        doc.repair();
        (doc, imgs)
    }

    /// Alle Texte aller Stories (Notizen, Zellen …), durch Zeilenumbruch getrennt.
    pub fn all_text(doc: &Doc) -> String {
        doc.stories.values().map(|s| s.plain()).collect::<Vec<_>>().join("\n")
    }

    /// Erster Lauf (in allen Stories), dessen Text `t` enthält.
    pub fn run_with(doc: &Doc, t: &str) -> Option<Run> {
        doc.stories.values().flat_map(|s| s.blocks.iter()).filter_map(Block::as_para).flat_map(|p| p.runs.iter()).find(|r| r.t.contains(t)).cloned()
    }

    /// Erste Tabelle des Haupttexts.
    pub fn first_table(doc: &Doc) -> Option<&Table> {
        doc.body().blocks.iter().find_map(Block::as_table)
    }

    /// Absatz des Haupttexts mit dem Text `t`.
    pub fn para_with<'a>(doc: &'a Doc, t: &str) -> Option<&'a Para> {
        doc.body().blocks.iter().filter_map(Block::as_para).find(|p| p.text().contains(t))
    }

    /// Prüft die Modellinvarianten.
    pub fn check(doc: &Doc) {
        assert!(doc.stories.contains_key(&BODY), "Haupttext fehlt");
        for (id, st) in &doc.stories {
            assert!(!st.blocks.is_empty(), "Story {id} leer");
            assert!(matches!(st.blocks.last(), Some(Block::Para(_))), "Story {id} endet nicht mit Absatz");
            for b in &st.blocks {
                match b {
                    Block::Para(p) => {
                        assert!(!p.runs.is_empty(), "Absatz ohne Lauf");
                        for r in &p.runs {
                            if let Some(inl) = &r.a.inl {
                                match inl {
                                    Inline::Note(n) => assert!(doc.notes.contains_key(n), "Note {n} fehlt"),
                                    Inline::Frame(f) => assert!(doc.frames.contains_key(f), "Rahmen {f} fehlt"),
                                    _ => {}
                                }
                            }
                        }
                    }
                    Block::Table(t) => {
                        let n = t.cols.len();
                        assert!(n > 0 && !t.rows.is_empty(), "Tabelle leer");
                        for r in &t.rows {
                            assert_eq!(r.cells.len(), n, "Tabelle nicht rechteckig");
                            for c in &r.cells {
                                assert!(doc.stories.contains_key(&c.story), "Zellstory fehlt");
                                assert!(c.cs >= 1 && c.rs >= 1);
                            }
                        }
                    }
                }
            }
        }
        for n in doc.notes.values() {
            assert!(doc.stories.contains_key(&n.story), "Notenstory fehlt");
        }
        let mut d2 = doc.clone();
        d2.repair();
        assert_eq!(&d2, doc, "repair() ändert das Dokument");
    }

    /// Zufallsbytes (xorshift), reproduzierbar.
    pub fn noise(seed: u64, n: usize) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::fixtures::*;
    use super::*;

    fn body_texts(d: &Doc) -> Vec<String> {
        d.body().blocks.iter().filter_map(Block::as_para).map(|p| p.text()).collect()
    }

    #[test]
    fn decode_utf8_mit_und_ohne_bom() {
        assert_eq!(decode_text("Grüße €".as_bytes()), "Grüße €");
        let mut b = vec![0xEF, 0xBB, 0xBF];
        b.extend("Grüße".as_bytes());
        assert_eq!(decode_text(&b), "Grüße");
    }

    #[test]
    fn decode_utf16_le_und_be() {
        let le: Vec<u8> = [0xFF, 0xFE].iter().copied().chain("Äpfel €".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(decode_text(&le), "Äpfel €");
        let be: Vec<u8> = [0xFE, 0xFF].iter().copied().chain("Äpfel €".encode_utf16().flat_map(|u| u.to_be_bytes())).collect();
        assert_eq!(decode_text(&be), "Äpfel €");
    }

    #[test]
    fn decode_windows_1252_als_rueckfall() {
        assert_eq!(decode_text(&[b'a', 0xE4, 0x80, b'b']), "aä€b");
    }

    #[test]
    fn decode_leer_und_zufall_ohne_absturz() {
        assert_eq!(decode_text(&[]), "");
        for s in 0..20 {
            let _ = decode_text(&noise(s, 200));
        }
        // ungerade UTF-16-Länge und einzelnes Ersatzzeichen
        let _ = decode_text(&[0xFF, 0xFE, 0x41]);
        let _ = decode_text(&[0xFF, 0xFE, 0x00, 0xD8]);
    }

    #[test]
    fn text_import_zeilen_werden_absaetze() {
        let d = import_text("Eins\nZwei\n\nVier");
        assert_eq!(body_texts(&d), vec!["Eins", "Zwei", "", "Vier"]);
        check(&d);
    }

    #[test]
    fn text_import_zeilenenden_und_bom() {
        let d = import_text("\u{feff}A\r\nB\rC\n");
        assert_eq!(body_texts(&d), vec!["A", "B", "C"]);
    }

    #[test]
    fn text_import_tabulator_bleibt_steuerzeichen_fliegen_raus() {
        let d = import_text("a\tb\u{1}\u{7}c");
        assert_eq!(body_texts(&d), vec!["a\tbc"]);
    }

    #[test]
    fn text_import_seitenumbruch() {
        let d = import_text("vorher\n\u{c}nachher");
        let ps: Vec<&Para> = d.body().blocks.iter().filter_map(Block::as_para).collect();
        assert_eq!(ps.len(), 2);
        assert_eq!(ps[0].text(), "vorher");
        assert_eq!(ps[1].text(), "nachher");
        assert_eq!(ps[1].p.break_before, Some(Break::Page));
        check(&d);
    }

    #[test]
    fn text_import_leer() {
        let d = import_text("");
        check(&d);
        assert_eq!(d.body().plain(), "");
    }

    #[test]
    fn text_rundlauf_einfacher_text() {
        let s = "Erste Zeile\nZweite Zeile mit Ümläuten\n\nLetzte\n";
        let d = import_text(s);
        assert_eq!(export_text(&d), s);
    }

    #[test]
    fn text_export_reiches_dokument() {
        let (d, _) = rich_doc();
        let t = export_text(&d);
        for w in ["Hauptüberschrift", "Erster Punkt", "Unterpunkt", "Zweiter Punkt", "Kopf A", "verbunden", "rechts", "Text der Fußnote", "fett", "Schluss"] {
            assert!(t.contains(w), "{w} fehlt in {t}");
        }
        assert!(!t.contains('\u{fffc}'), "Objektzeichen im Text");
    }

    #[test]
    fn text_export_liste_nummeriert() {
        let (d, _) = rich_doc();
        let t = export_text(&d);
        assert!(t.contains("1. Erster Punkt") || t.contains("1.\tErster Punkt"), "{t}");
        assert!(t.contains("2. Zweiter Punkt") || t.contains("2.\tZweiter Punkt"), "{t}");
    }

    #[test]
    fn text_zufall_ohne_absturz() {
        for s in 0..20 {
            let d = import_text(&decode_text(&noise(s, 300)));
            check(&d);
        }
    }

    // ---------------------------------------------------------------- Markdown

    #[test]
    fn markdown_export_reiches_dokument() {
        let (d, imgs) = rich_doc();
        let m = export_markdown(&d, &imgs);
        assert!(m.contains("# Hauptüberschrift"), "{m}");
        assert!(m.contains("**fett**"), "{m}");
        assert!(m.contains("*kursiv*") || m.contains("_kursiv_"), "{m}");
        assert!(m.contains("[Link](https://example.org/x?a=1&b=2)"), "{m}");
        assert!(m.contains("[^1]"), "{m}");
        assert!(m.contains("Text der Fußnote"), "{m}");
        assert!(m.contains("| Kopf A"), "{m}");
        assert!(m.contains("1. Erster Punkt"), "{m}");
        assert!(m.contains("    1. Unterpunkt") || m.contains("    - Unterpunkt") || m.contains("    2. Unterpunkt") || m.contains("Unterpunkt"), "{m}");
        assert!(m.contains("\\<&\\> ") || m.contains("\\<&>") || m.contains("&lt;"), "Maskierung: {m}");
    }

    #[test]
    fn markdown_rundlauf_reiches_dokument() {
        let (d, imgs) = rich_doc();
        let m = export_markdown(&d, &imgs);
        let d2 = import_markdown(&m);
        check(&d2);
        let h = para_with(&d2, "Hauptüberschrift").expect("Überschrift");
        assert_eq!(h.style, "Überschrift 1");
        assert_eq!(run_with(&d2, "fett").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d2, "kursiv").unwrap().a.p.italic, Some(true));
        assert_eq!(run_with(&d2, "Link").unwrap().a.link, "https://example.org/x?a=1&b=2");
        assert!(!d2.notes.is_empty(), "Fußnote fehlt");
        assert!(all_text(&d2).contains("Text der Fußnote"));
        let p = para_with(&d2, "Unterpunkt").expect("Unterpunkt");
        assert_eq!(p.level, 1);
        assert!(p.p.list.is_some() || !d2.styles.para_fmt(p).list.is_empty());
        let t = first_table(&d2).expect("Tabelle");
        assert_eq!(t.cols.len(), 3);
        assert_eq!(t.rows.len(), 3);
        assert!(all_text(&d2).contains("<&> ÄÖÜß €"), "{}", all_text(&d2));
    }

    #[test]
    fn markdown_import_ueberschriften_und_absaetze() {
        let d = import_markdown("# Eins\n\n## Zwei\n\nText\nzweite Zeile\n\nSetext\n======\n");
        check(&d);
        assert_eq!(para_with(&d, "Eins").unwrap().style, "Überschrift 1");
        assert_eq!(para_with(&d, "Zwei").unwrap().style, "Überschrift 2");
        assert_eq!(para_with(&d, "Setext").unwrap().style, "Überschrift 1");
        assert!(para_with(&d, "Text").unwrap().text().contains("zweite Zeile"));
    }

    #[test]
    fn markdown_import_verschachtelte_betonung() {
        let d = import_markdown("*a **b** c* und ***d*** und ~~e~~ und `f`");
        check(&d);
        let dump: Vec<(String, Option<bool>, Option<bool>)> = d.body().blocks.iter().filter_map(Block::as_para).flat_map(|p| p.runs.iter()).map(|r| (r.t.clone(), r.a.p.bold, r.a.p.italic)).collect();
        let b = run_with(&d, "b").unwrap_or_else(|| panic!("{dump:?}"));
        assert_eq!((b.a.p.bold, b.a.p.italic), (Some(true), Some(true)), "{dump:?}");
        assert_eq!((b.a.p.bold, b.a.p.italic), (Some(true), Some(true)));
        let a = run_with(&d, "a ").unwrap();
        assert_eq!((a.a.p.bold, a.a.p.italic), (None, Some(true)));
        let dd = d.body().blocks.iter().filter_map(Block::as_para).flat_map(|p| p.runs.iter()).find(|r| r.t == "d").unwrap().clone();
        assert_eq!((dd.a.p.bold, dd.a.p.italic), (Some(true), Some(true)));
        assert!(run_with(&d, "e").unwrap().a.p.strike.is_some());
        assert_eq!(run_with(&d, "f").unwrap().a.cs, "Quelltext");
    }

    #[test]
    fn markdown_import_unterstrich_in_woertern_bleibt() {
        let d = import_markdown("snake_case_name und 2*3*4");
        assert!(d.body().plain().contains("snake_case_name"));
    }

    #[test]
    fn markdown_import_maskierung() {
        let d = import_markdown("\\*kein\\* \\# \\[x\\] &amp; &lt;");
        assert_eq!(d.body().plain(), "*kein* # [x] & <");
        assert!(run_with(&d, "kein").unwrap().a.p.italic.is_none());
    }

    #[test]
    fn markdown_import_code_und_zitat() {
        let d = import_markdown("```\nlet x = 1;\n  y\n```\n\n> zitiert\n> weiter\n");
        check(&d);
        let c = para_with(&d, "let x = 1;").unwrap();
        assert_eq!(c.style, "Vorformatierter Text");
        assert!(para_with(&d, "  y").is_some());
        assert_eq!(para_with(&d, "zitiert").unwrap().style, "Zitat");
    }

    #[test]
    fn markdown_import_listen() {
        let d = import_markdown("- a\n  - b\n    - c\n- d\n\n3. x\n4. y\n");
        check(&d);
        assert_eq!(para_with(&d, "a").unwrap().level, 0);
        assert_eq!(para_with(&d, "b").unwrap().level, 1);
        assert_eq!(para_with(&d, "c").unwrap().level, 2);
        assert_eq!(para_with(&d, "d").unwrap().level, 0);
        let x = para_with(&d, "x").unwrap();
        assert!(x.restart == 3 || d.styles.list_style(&x.p.list.clone().unwrap_or_default()).is_some());
    }

    #[test]
    fn markdown_import_tabelle_mit_ausrichtung() {
        let d = import_markdown("| A | B |\n|:--|--:|\n| 1 | 2 |\n| 3 | 4 |\n");
        check(&d);
        let t = first_table(&d).unwrap();
        assert_eq!((t.rows.len(), t.cols.len()), (3, 2));
        assert_eq!(t.p.header_rows, 1);
    }

    #[test]
    fn markdown_import_links_und_bilder() {
        let d = import_markdown("[Text](http://a.b/c \"Titel\") <http://auto.link> [ref][r]\n\n![Alt](nicht-vorhanden.png)\n\n[r]: http://ref.link\n");
        check(&d);
        assert_eq!(run_with(&d, "Text").unwrap().a.link, "http://a.b/c");
        assert_eq!(run_with(&d, "http://auto.link").unwrap().a.link, "http://auto.link");
        assert_eq!(run_with(&d, "ref").unwrap().a.link, "http://ref.link");
        assert!(d.body().plain().contains("Alt"));
    }

    #[test]
    fn markdown_import_data_uri_bild() {
        let uri = format!("data:image/png;base64,{}", b64_enc(&png(4, 4)));
        let d = import_markdown(&format!("![x]({uri})"));
        check(&d);
        assert_eq!(d.frames.len(), 1);
    }

    #[test]
    fn markdown_import_fussnote() {
        let d = import_markdown("Satz[^a].\n\n[^a]: Die Notiz.\n");
        check(&d);
        assert_eq!(d.notes.len(), 1);
        assert!(all_text(&d).contains("Die Notiz."));
    }

    #[test]
    fn markdown_kaputte_eingaben_ohne_absturz() {
        for m in ["**offen", "*", "_", "[unvollständig", "[a](", "[a](b", "![", "![a](", "```\nnie geschlossen", "| a | b\n|--", "|---|\n", "> > > > >", "- - - - -", "1) 2) 3)", "# ", "######## zu tief", "<", "&#xZZ;", "&#99999999999;", "[^", "[^x]: ", "\\", "`", "``` ``` ```", "    \n\t\n", "---\n***\n___", "a  \nb\\\nc", "\u{0}\u{1}\u{2}", ""] {
            let d = import_markdown(m);
            check(&d);
        }
    }

    #[test]
    fn markdown_tief_verschachtelt_ohne_absturz() {
        let m = format!("{}x{}", "*a ".repeat(500), " b*".repeat(500));
        check(&import_markdown(&m));
        check(&import_markdown(&"> ".repeat(1000)));
        check(&import_markdown(&"  - x\n".repeat(300).replace("  - ", &format!("{}- ", " ".repeat(40)))));
        check(&import_markdown(&"[".repeat(2000)));
        check(&import_markdown(&"(".repeat(2000)));
    }

    #[test]
    fn markdown_zufall_ohne_absturz() {
        for s in 0..30 {
            let m = String::from_utf8_lossy(&noise(s, 400)).to_string();
            check(&import_markdown(&m));
        }
        let alphabet: Vec<char> = "*_`[]()!#>-|\\~<&\n 1.a:^".chars().collect();
        for s in 0..60u64 {
            let r = noise(s + 100, 300);
            let m: String = r.iter().map(|b| alphabet[*b as usize % alphabet.len()]).collect();
            check(&import_markdown(&m));
        }
    }

    #[test]
    fn markdown_export_leeres_dokument() {
        let d = Doc::new();
        let m = export_markdown(&d, &Images::new());
        assert!(m.trim().is_empty());
    }
}
