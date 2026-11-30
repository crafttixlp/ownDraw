//! Der Satz selbst: Seiten (Vorlagenwechsel, gespiegelte Ränder, Spalten), Kopf-/Fußzeilen, Fuß- und Endnoten,
//! Felder mit Seitenbezug (weitere Durchläufe), Zwischenspeicher für unveränderte Absätze.
//!
//! Aufteilung: Absatzumbruch in [`super::para`], Textfluss/Bereiche/Rahmen in [`super::flow`], Tabellen in
//! [`super::table`]. Ablauf eines Durchlaufs ([`Pass::run`]): erste Seite anlegen → Haupttext setzen (dabei neue
//! Seiten samt Kopf-/Fußzeile und Seitenrahmen) → Endnoten → Seiten abschließen (Fußnoten, Spaltenlinien,
//! Seitenrand) → [`Layout::finish`].

use super::flow::{box_shadow, box_strokes, col_widths, insets, Excl, Flow, FrameRef, Sink};
use super::flow::Setup;
use super::para::{fin, is_dark};
use super::*;
use crate::ownwrite::fields::{self, FieldCx};
use crate::ownwrite::model::*;
use crate::ownwrite::numbering::{self, Numbers};
use crate::ownwrite::props::*;
use crate::ownwrite::style::{PageStyle, StyleSheet};
use std::cell::{Cell as StdCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Höchstzahl der Seiten eines Satzes.
pub(super) const MAX_PAGES: usize = 5000;

/// Weblayout: Höhe der einen Seite während des Satzes (danach auf den Inhalt gekürzt) und Ränder.
const WEB_H: f32 = 500_000.0;
const WEB_M: f32 = 14.17;

/// Unterkante aller Elemente einer Ausgabe.
fn content_bottom(sk: &Sink) -> f32 {
    let mut y = 0.0f32;
    for it in sk.back.iter().chain(sk.main.iter()).chain(sk.front.iter()) {
        let b = match it {
            Item::Fill { r, .. } | Item::Area { r, .. } => r.bottom(),
            Item::Stroke { y0, y1, .. } => y0.max(*y1),
            Item::Line(l) => l.y + l.h,
            Item::Frame(f) => f.r.bottom(),
            Item::Inline(i) => i.r.bottom(),
            _ => 0.0,
        };
        if b.is_finite() {
            y = y.max(b);
        }
    }
    y
}

static REV_OVERRIDE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Eine feste Farbe `0xAARRGGBB` für alle Änderungen (Optionen ▸ Änderungen); 0 = Farbe je Autor. Danach den
/// Zwischenspeicher des Satzes leeren ([`Engine::reset`]).
pub fn set_rev_color_override(c: u32) {
    REV_OVERRIDE.store(c, std::sync::atomic::Ordering::Relaxed);
}

/// Farbe der Änderungen eines Autors (feste Palette in der Reihenfolge, in der die Autoren in `doc.revs` auftreten).
pub fn rev_color(doc: &Doc, rev: u32) -> u32 {
    let o = REV_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
    if o != 0 {
        return o;
    }
    const PAL: [u32; 8] = [0xFFC2410C, 0xFF7C3AED, 0xFF0E7490, 0xFFBE185D, 0xFF4D7C0F, 0xFF1D4ED8, 0xFFB45309, 0xFF9F1239];
    let Some(r) = doc.revs.iter().find(|r| r.id == rev) else { return PAL[0] };
    let mut authors: Vec<&str> = Vec::new();
    for x in &doc.revs {
        if !authors.contains(&x.author.as_str()) {
            authors.push(&x.author);
        }
    }
    let i = authors.iter().position(|a| *a == r.author).unwrap_or(0);
    PAL[i % PAL.len()]
}

/// Zwischengespeicherter Umbruch eines Absatzes.
pub(super) struct CEntry {
    /// Hält den Absatz fest, damit seine Adresse nicht neu vergeben wird.
    pub para: Arc<Para>,
    pub setup: Arc<Setup>,
    pub gen: u32,
}

/// Zwischenspeicher: (Adresse des Absatzes, Bereichsbreite, Nummer/Notenzeichen/Hintergrund) → Format, Geometrie, Zeilen.
#[derive(Default)]
pub(super) struct Cache {
    pub map: HashMap<(usize, u32, u64), CEntry>,
    pub gen: u32,
    pub hits: usize,
}

/// Seitenwerte aus dem vorigen Durchlauf: Seitenzahl und formatierte Seitennummern von Verweiszielen.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Prev {
    pub pages: u32,
    pub targets: HashMap<String, String>,
    /// Seitennummer jedes Felds „Seitenvariable setzen“.
    pub pv: HashMap<Pos, u32>,
}

/// Satzmaschine mit Zwischenspeicher: unveränderte Absätze (gleicher `Arc`, gleiche Breite) werden nicht neu
/// umbrochen. Für jede offene Dokumentansicht eine Instanz behalten.
#[derive(Default)]
pub struct Engine {
    styles: Option<StyleSheet>,
    set: Option<Settings>,
    view: Option<(bool, bool, bool, Option<usize>, Option<u32>)>,
    user: Vec<(String, String)>,
    /// Textmarken-Eigenschaften und Benutzerfelder (ändern sie sich, gilt der Zwischenspeicher nicht mehr).
    marks: Option<(std::collections::BTreeMap<String, BookmarkProps>, Vec<UserField>)>,
    pub(super) cache: Cache,
    prev: Prev,
}

fn tkey(t: &RefTarget) -> String {
    format!("{t:?}")
}

/// Position eines Verweisziels.
fn find_target(doc: &Doc, t: &RefTarget) -> Option<Pos> {
    for (s, st) in &doc.stories {
        for (b, blk) in st.blocks.iter().enumerate() {
            match (blk, t) {
                (Block::Para(p), RefTarget::Para(id)) if p.id == *id && *id != 0 => return Some(Pos::new(*s, b, 0)),
                (Block::Table(tb), RefTarget::Para(id)) if tb.id == *id && *id != 0 => return Some(Pos::new(*s, b, 0)),
                (Block::Para(p), RefTarget::Bookmark(name)) => {
                    if let Some((o, _)) = p.inlines().into_iter().find(|(_, i)| matches!(i, Inline::Bookmark(n) if n == name)) {
                        return Some(Pos::new(*s, b, o));
                    }
                }
                (Block::Para(p), RefTarget::Note(id)) => {
                    if let Some((o, _)) = p.inlines().into_iter().find(|(_, i)| matches!(i, Inline::Note(n) if n == id)) {
                        return Some(Pos::new(*s, b, o));
                    }
                }
                _ => {}
            }
        }
    }
    None
}

impl Engine {
    pub fn new() -> Engine {
        Engine::default()
    }
    /// Verwirft den Zwischenspeicher (nach Änderungen an globalen Darstellungswerten).
    pub fn reset(&mut self) {
        self.cache.map.clear();
    }
    /// Setzt das ganze Dokument.
    pub fn layout(&mut self, doc: &Doc, cx: &Cx) -> Layout {
        let view = Some((cx.show_changes, cx.show_hidden, cx.field_names, cx.merge_row, cx.web.map(f32::to_bits)));
        if self.styles.as_ref() != Some(&doc.styles) || self.set.as_ref() != Some(&doc.set) || self.view != view || self.user != cx.user || self.marks.as_ref().is_none_or(|m| m.0 != doc.bookmark_props || m.1 != doc.user_fields) {
            self.cache.map.clear();
            self.user = cx.user.clone();
            self.marks = Some((doc.bookmark_props.clone(), doc.user_fields.clone()));
            self.styles = Some(doc.styles.clone());
            self.set = Some(doc.set.clone());
            self.view = view;
        }
        self.cache.gen = self.cache.gen.wrapping_add(1);
        let mut nums = Numbers::new(doc);
        let mut prev = self.prev.clone();
        let mut out = Layout::default();
        for _ in 0..3 {
            let mut pass = Pass::new(doc, cx, &nums, &mut self.cache, &prev);
            let lay = pass.run();
            let used_pages = pass.used_pages.get();
            let used: Vec<RefTarget> = pass.used_targets.take();
            let pv = pass.pv_pages.take();
            let note_pages = std::mem::take(&mut pass.note_pages);
            drop(pass);
            // Fußnoten je Seite neu zählen: Nummern aus den Seiten dieses Durchlaufs
            let renum = doc.set.footnotes.per_page && !doc.set.footnotes.at_end && nums.number_notes_by_page(doc, &note_pages);
            let n = lay.pages.len() as u32;
            let mut targets = HashMap::new();
            for t in &used {
                let k = tkey(t);
                if targets.contains_key(&k) {
                    continue;
                }
                if let Some(pos) = find_target(doc, t) {
                    if let Some(p) = lay.pages.get(lay.page_of(pos)) {
                        targets.insert(format!("{k}#"), p.number.to_string());
                        targets.insert(k, p.label.clone());
                    }
                }
            }
            let stable = !renum && (!used_pages || prev.pages == n) && used.iter().all(|t| prev.targets.get(&tkey(t)) == targets.get(&tkey(t))) && pass_pv_ok(&prev.pv, &pv);
            prev = Prev { pages: n, targets, pv };
            out = lay;
            if stable {
                break;
            }
        }
        self.prev = prev;
        let gen = self.cache.gen;
        self.cache.map.retain(|_, e| e.gen == gen);
        out
    }
}

/// Haben sich die Seiten der Seitenvariablen gegenüber dem vorigen Durchlauf nicht geändert?
fn pass_pv_ok(old: &HashMap<Pos, u32>, new: &HashMap<Pos, u32>) -> bool {
    new.is_empty() || old == new
}

/// Einmaliger Satz ohne Zwischenspeicher (Export, Tests).
pub fn layout(doc: &Doc, cx: &Cx) -> Layout {
    Engine::new().layout(doc, cx)
}

/// Seite im Aufbau.
pub(super) struct PB {
    pub page: Page,
    pub sink: Sink,
    pub props: PageProps,
    /// Fußnoten je Spalte und ihre Höhe samt Trennlinie.
    pub notes: Vec<Vec<u32>>,
    pub note_h: Vec<f32>,
    /// Unterkante je Spalte (ohne Fußnoten).
    pub col_bottom: Vec<f32>,
    /// Sperrflächen der an der Seite verankerten Rahmen.
    pub excl: Vec<Excl>,
    pub has_body: bool,
    /// Fläche der Seitenumrandung.
    pub border_rect: Rect,
    /// Geteilte Fußnoten: ID → (von, bis) in der Höhe des Notentexts.
    pub note_cut: HashMap<u32, (f32, f32)>,
}

/// Ein Satzdurchlauf.
pub(super) struct Pass<'a> {
    pub doc: &'a Doc,
    pub cx: &'a Cx,
    pub nums: &'a Numbers,
    pub cache: &'a mut Cache,
    pub prev: &'a Prev,
    pub pages: Vec<PB>,
    /// Stories, die gerade gesetzt werden (Zyklen abbrechen).
    pub visiting: Vec<u32>,
    /// Inhaltsbereiche (Breite, Höhe) der Rahmen, in denen gerade gesetzt wird (für „Am Rahmen“ verankerte Objekte).
    pub hosts: Vec<(f32, f32)>,
    /// Im Text verankerte Rahmen; bereits platzierte Rahmen.
    pub frame_refs: HashSet<u32>,
    pub placed: HashSet<u32>,
    /// Endnoten in Reihenfolge ihrer Anker.
    pub endnotes: Vec<u32>,
    pub end_seen: HashSet<u32>,
    /// Gesetzte Noten: ID → (Breite als Bits, Ausgabe, Höhe).
    pub notes_memo: HashMap<u32, (u32, Sink, f32)>,
    pub used_pages: StdCell<bool>,
    pub used_targets: RefCell<Vec<RefTarget>>,
    /// Seiten der Felder „Seitenvariable setzen“ in diesem Durchlauf.
    pub pv_pages: RefCell<HashMap<Pos, u32>>,
    /// Bereiche, die ihre Fuß-/Endnoten am Ende sammeln: (Bereich, Fußnoten, Endnoten, gesammelte Noten).
    pub collect: Vec<(u32, bool, bool, Vec<u32>)>,
    /// Textrichtung der Umgebung für ungepagte Flüsse (Zellen, Rahmen, Kopf-/Fußzeilen): rechts nach links.
    pub rtl_env: Vec<bool>,
    /// Nächster ungepagter Fluss beginnt hier (Block, Zeichen) – Fortsetzung in verketteten Rahmen.
    pub cont_from: Option<(usize, usize)>,
    /// Schon aufgeteilte Inhalte verketteter Rahmen (Rahmen → Ausgabe, Höhe).
    pub chain_memo: HashMap<u32, (Sink, f32)>,
    /// Seite (Index) jeder Fußnote in diesem Durchlauf (für „je Seite neu zählen“).
    pub note_pages: HashMap<u32, usize>,
    /// Fußnoten, deren Rest auf der nächsten Seite weitergeht: (ID, schon gesetzte Höhe).
    pub carry: Vec<(u32, f32)>,
    /// Unterkante der gerade ausgegebenen Zeile (für Fußnoten, die nicht mehr ganz passen).
    pub line_bot: f32,
}

impl<'a> Pass<'a> {
    pub(super) fn new(doc: &'a Doc, cx: &'a Cx, nums: &'a Numbers, cache: &'a mut Cache, prev: &'a Prev) -> Pass<'a> {
        Pass { doc, cx, nums, cache, prev, pages: Vec::new(), visiting: vec![BODY], hosts: Vec::new(), frame_refs: HashSet::new(), placed: HashSet::new(), endnotes: Vec::new(), end_seen: HashSet::new(), notes_memo: HashMap::new(), used_pages: StdCell::new(false), used_targets: RefCell::new(Vec::new()), pv_pages: RefCell::new(HashMap::new()), collect: Vec::new(), rtl_env: Vec::new(), cont_from: None, chain_memo: HashMap::new(), note_pages: HashMap::new(), carry: Vec::new(), line_bot: 0.0 }
    }

    /// Ganzer Durchlauf.
    pub(super) fn run(&mut self) -> Layout {
        let doc = self.doc;
        for st in doc.stories.values() {
            for blk in &st.blocks {
                if let Block::Para(p) = blk {
                    for r in &p.runs {
                        if let Some(Inline::Frame(id)) = &r.a.inl {
                            self.frame_refs.insert(*id);
                        }
                    }
                }
            }
        }
        self.new_page(&doc.set.first_page_style, 0);
        let mut fl = Flow::paged();
        self.enter_page(&mut fl, 0);
        fl.doc_start = true;
        let n = doc.body().blocks.len();
        self.place_blocks(&mut fl, BODY, 0, n);
        // geteilte Fußnoten am Dokumentende: Folgeseiten für die Reste
        let mut guard = 0;
        while !self.carry.is_empty() && guard < 50 && self.cx.web.is_none() {
            guard += 1;
            let before = self.pages.len();
            self.advance(&mut fl, Break::Page, "", 0);
            if self.pages.len() == before {
                self.carry.clear();
            }
        }
        self.end_deco(&mut fl);
        self.place_endnotes(&mut fl);
        self.flush(&mut fl);
        // An einer nicht vorhandenen Seite verankerte Rahmen: auf die letzte Seite
        let rest: Vec<u32> = doc.frames.iter().filter(|(id, f)| f.anchor == Anchor::Page && !self.frame_refs.contains(id) && !self.placed.contains(id)).map(|(id, _)| *id).collect();
        if let Some(last) = self.pages.len().checked_sub(1) {
            for id in rest {
                self.page_frame(last, id);
            }
        }
        self.finish_pages()
    }

    /// Feldinhalt an `pos` auf der Seite `page`.
    pub(super) fn eval_field(&self, f: &Field, pos: Pos, page: u32, label: &str) -> String {
        if matches!(f, Field::PageCount | Field::Stat(Stat::Pages)) {
            self.used_pages.set(true);
        }
        let pages = if self.prev.pages > 0 { self.prev.pages } else { (self.pages.len() as u32).max(1) };
        let page_of = |t: &RefTarget| {
            self.used_targets.borrow_mut().push(t.clone());
            self.prev.targets.get(&tkey(t)).cloned()
        };
        match f {
            Field::PageVarSet { .. } => {
                self.pv_pages.borrow_mut().insert(pos, page);
                return String::new();
            }
            Field::PageVarGet => {
                self.used_pages.set(true);
                return match self.nums.page_var_before(pos) {
                    Some((at, true, offset)) => {
                        let set = self.pv_pages.borrow().get(&at).copied().or_else(|| self.prev.pv.get(&at).copied()).unwrap_or(page);
                        (page as i64 - set as i64 + 1 + offset as i64).to_string()
                    }
                    _ => String::new(),
                };
            }
            _ => {}
        }
        let page_no_of = |t: &RefTarget| {
            self.used_targets.borrow_mut().push(t.clone());
            self.prev.targets.get(&format!("{}#", tkey(t))).cloned()
        };
        let fx = FieldCx { doc: self.doc, nums: self.nums, cx: self.cx, pos, page, page_label: label, pages, page_of: &page_of, page_no_of: &page_no_of };
        fields::field_text(f, &fx)
    }

    /// Steht die Note am Dokumentende (Endnote oder Fußnote mit „am Dokumentende“)?
    pub(super) fn at_end(&self, id: u32) -> bool {
        self.doc.notes.get(&id).is_some_and(|n| n.end || self.doc.set.footnotes.at_end)
    }

    /// Höhe einer Zeile mit Fortsetzungshinweis (0, wenn die Hinweise aus sind).
    fn cont_h(&self) -> f32 {
        let set = &self.doc.set.footnotes;
        if !set.cont_on {
            return 0.0;
        }
        let cf = self.doc.styles.para_style_char(&set.para_style);
        let font = crate::ownwrite::fonts::FontKey::new(&cf.font, cf.bold, true);
        let (a, d) = crate::ownwrite::fonts::metrics(font, (fin(cf.size, 10.0) * 0.85).clamp(4.0, 72.0));
        (a + d) * 1.15
    }

    /// Wie `notes_extra`, aber passt eine einzelne Note nicht mehr in `room`, zählt nur ihr erstes teilbares Stück
    /// (der Rest läuft auf der nächsten Seite weiter).
    pub(super) fn notes_extra_split(&mut self, fl: &Flow, ids: &[u32], seen: &mut Vec<u32>, room: f32) -> f32 {
        let fresh: Vec<u32> = ids.iter().copied().filter(|id| !seen.contains(id)).collect();
        let full = self.notes_extra(fl, ids, seen);
        if full <= room + 0.01 || fresh.len() != 1 || self.cx.web.is_some() || !fl.paged {
            return full;
        }
        let id = fresh[0];
        if self.at_end(id) || self.collecting(id).is_some() {
            return full;
        }
        let w = self.note_w(fl);
        let (pno, label) = (fl.page_no, fl.page_label.clone());
        let h = self.note_layout(id, w, pno, &label);
        let Some((_, sk, _)) = self.notes_memo.get(&id) else { return full };
        let first = sk.breaks.iter().copied().filter(|b| *b > 0.5 && *b < h - 0.5).min_by(|a, b| a.total_cmp(b));
        match first {
            Some(b) => (full - h + b + self.cont_h()).min(full),
            None => full,
        }
    }

    /// Größte Schnittstelle einer Note im Bereich `(from, lim]`.
    fn note_break_below(&self, id: u32, from: f32, lim: f32) -> Option<f32> {
        let (_, sk, h) = self.notes_memo.get(&id)?;
        if *h <= lim + 0.01 {
            return Some(*h);
        }
        sk.breaks.iter().copied().filter(|b| *b > from + 0.5 && *b <= lim + 0.01 && *b < *h - 0.01).max_by(|a, b| a.total_cmp(b))
    }

    /// Fußnotenreste von der vorigen Seite in die aktuelle Spalte übernehmen (nach einem Seitenwechsel).
    pub(super) fn place_carry(&mut self, fl: &mut Flow) {
        if self.carry.is_empty() || !fl.paged {
            return;
        }
        let carry = std::mem::take(&mut self.carry);
        let w = self.note_w(fl);
        let (pno, label) = (fl.page_no, fl.page_label.clone());
        let ch = self.cont_h();
        for (id, from) in carry {
            let total = self.note_layout(id, w, pno, &label);
            let first = self.pages.get(fl.page).and_then(|pb| pb.notes.get(fl.col)).is_none_or(|v| v.is_empty());
            let sep = if first { self.sep_h(fl.page) } else { 0.0 };
            // höchstens drei Viertel der Spalte für fortgesetzte Noten
            let room = ((fl.bottom - fl.top) * 0.75 - sep - ch * 2.0).max(10.0);
            let to = if total - from <= room + 0.01 { total } else { self.note_break_below(id, from, from + room).unwrap_or(total) };
            let more = to < total - 0.01;
            let ex = sep + (to - from) + ch + if more { ch } else { 0.0 };
            let Some(pb) = self.pages.get_mut(fl.page) else { continue };
            while pb.notes.len() <= fl.col {
                pb.notes.push(Vec::new());
                pb.note_h.push(0.0);
            }
            pb.notes[fl.col].insert(0, id);
            pb.note_cut.insert(id, (from, to));
            pb.note_h[fl.col] += ex;
            fl.note_h += ex;
            fl.bottom -= ex;
            if more {
                self.carry.push((id, to));
            }
        }
    }

    /// Sammelt ein Bereich mit „Noten am Bereichsende“ diese Note? Dann wird sie dort gemerkt.
    pub(super) fn collect_note(&mut self, id: u32) -> bool {
        let Some(i) = self.collecting(id) else { return false };
        let c = &mut self.collect[i];
        if !c.3.contains(&id) {
            c.3.push(id);
        }
        true
    }

    /// Welcher offene Bereich (Index in `collect`) sammelt diese Note?
    fn collecting(&self, id: u32) -> Option<usize> {
        let end = self.doc.notes.get(&id)?.end;
        self.collect.iter().rposition(|c| (end && c.2) || (!end && c.1))
    }

    /// Setzt Noten als normalen Text in den Fluss (am Bereichs- bzw. Dokumentende).
    pub(super) fn place_note_list(&mut self, fl: &mut Flow, ids: &[u32]) {
        let doc = self.doc;
        let root = fl.root;
        for &id in ids.iter().take(10_000) {
            let Some(note) = doc.notes.get(&id) else { continue };
            if self.visiting.contains(&note.story) {
                continue;
            }
            fl.root = note.story;
            fl.note_label = Some(id);
            fl.track = Some((id, note.story, Vec::new()));
            fl.prev_after = 0.0;
            fl.prev_style = None;
            self.visiting.push(note.story);
            let n = doc.story(note.story).blocks.len();
            self.place_blocks(fl, note.story, 0, n);
            self.visiting.pop();
            self.end_deco(fl);
            if let Some((nid, story, rects)) = fl.track.take() {
                for (pi, r) in rects {
                    let reg = Region { r, story, kind: RegionKind::Note(nid), depth: 1 };
                    if pi == fl.page {
                        fl.sink.regions.push(reg);
                    } else if let Some(pb) = self.pages.get_mut(pi) {
                        pb.sink.regions.push(reg);
                    }
                }
            }
        }
        fl.root = root;
        fl.note_label = None;
    }

    // ------------------------------------------------------------ Seiten

    /// Folgevorlage der Seite `idx`.
    pub(super) fn next_style(&self, idx: usize) -> String {
        let name = self.pages.get(idx).map(|p| p.page.style.clone()).unwrap_or_default();
        let ps = self.doc.styles.page_or_default(&name);
        if ps.next.is_empty() {
            ps.name
        } else {
            ps.next
        }
    }

    /// Legt eine neue Seite an (bei „nur rechts/links“ ggf. mit Leerseite davor). `false` bei der Höchstzahl.
    pub(super) fn new_page(&mut self, style: &str, restart: u32) -> bool {
        if self.pages.len() >= MAX_PAGES {
            return false;
        }
        let ps = self.doc.styles.page_or_default(style);
        let prev = self.pages.last();
        let mut number = if restart > 0 { restart } else { prev.map(|p| p.page.number.saturating_add(1)).unwrap_or(1) };
        let mut first = prev.is_none_or(|p| p.page.style != ps.name) || restart > 0;
        let wrong = match ps.p.layout {
            PageLayout::OnlyRight => number % 2 == 0,
            PageLayout::OnlyLeft => number % 2 == 1,
            _ => false,
        };
        if wrong && self.pages.len() + 1 < MAX_PAGES {
            let blank = self.make_page(&ps, number, true, first);
            self.pages.push(blank);
            number = number.saturating_add(1);
            first = false;
        }
        let pb = self.make_page(&ps, number, false, first);
        self.pages.push(pb);
        let idx = self.pages.len() - 1;
        let doc = self.doc;
        let ids: Vec<u32> = doc.frames.iter().filter(|(id, f)| f.anchor == Anchor::Page && !self.frame_refs.contains(id) && f.page.max(1) as usize == idx + 1).map(|(id, _)| *id).collect();
        for id in ids {
            self.page_frame(idx, id);
        }
        true
    }

    /// Platziert einen an der Seite verankerten Rahmen auf Seite `idx`.
    fn page_frame(&mut self, idx: usize, id: u32) {
        let Some(pb) = self.pages.get(idx) else { return };
        let body = pb.page.body;
        let rf = FrameRef { ax: body.x, aw: body.w, ay: body.y, chr: None, inline: None, page: Some((Rect::new(0.0, 0.0, pb.page.w, pb.page.h), body)), depth: 0, pno: pb.page.number, plabel: pb.page.label.clone() };
        let mut sink = std::mem::take(&mut self.pages[idx].sink);
        let mut ex = std::mem::take(&mut self.pages[idx].excl);
        self.place_frame(id, Pos::default(), &rf, &mut sink, &mut ex);
        self.pages[idx].sink = sink;
        self.pages[idx].excl = ex;
    }

    /// Baut eine Seite: Ränder, Kopf-/Fußzeile, Spalten, Regionen.
    fn make_page(&mut self, ps: &PageStyle, number: u32, blank: bool, first: bool) -> PB {
        // Weblayout: eine Seite in Fensterbreite, schmale Ränder, ohne Kopf-/Fußzeile und Spalten
        let web_p;
        let p = match self.cx.web {
            Some(ww) => {
                let mut q = ps.p.clone();
                q.w = fin(ww, 595.28).clamp(60.0, 20000.0);
                q.h = WEB_H;
                (q.ml, q.mr, q.mt, q.mb, q.gutter) = (WEB_M, WEB_M, WEB_M, WEB_M, 0.0);
                q.layout = PageLayout::Both;
                q.header.on = false;
                q.footer.on = false;
                q.cols = Columns::default();
                q.borders = Borders::default();
                web_p = q;
                &web_p
            }
            None => &ps.p,
        };
        let pw = if self.cx.web.is_some() { p.w } else { fin(p.w, 595.28).clamp(36.0, 20000.0) };
        let ph = if self.cx.web.is_some() { WEB_H } else { fin(p.h, 841.89).clamp(36.0, 20000.0) };
        let left = number % 2 == 0;
        let m = |v: f32| fin(v, 0.0).clamp(0.0, 10000.0);
        let (mut ml, mut mr) = (m(p.ml), m(p.mr));
        let mirrored = p.layout == PageLayout::Mirrored;
        if mirrored && left {
            std::mem::swap(&mut ml, &mut mr);
        }
        let mut mt = m(p.mt);
        if p.gutter_pos == GutterPos::Top {
            mt += m(p.gutter);
        } else if mirrored && left {
            mr += m(p.gutter);
        } else {
            ml += m(p.gutter);
        }
        let mb = m(p.mb);
        let mut body = Rect::new(ml, mt, (pw - ml - mr).max(20.0), (ph - mt - mb).max(20.0));
        let border_rect = body;
        let label = numbering::format_num(&p.num, number);
        let mut sink = Sink::default();
        let mut regions = Vec::new();
        let (mut header, mut footer) = (None, None);
        if !blank {
            for head in [true, false] {
                let hf = if head { &p.header } else { &p.footer };
                if !hf.on {
                    continue;
                }
                let sid = if first && !hf.same_first {
                    hf.story_first
                } else if left && !hf.same_lr {
                    hf.story_left
                } else {
                    hf.story
                };
                let x = body.x + fin(hf.margin_l, 0.0).clamp(0.0, body.w);
                let w = (body.w - fin(hf.margin_l, 0.0).clamp(0.0, body.w) - fin(hf.margin_r, 0.0).clamp(0.0, body.w)).max(20.0);
                let ins = insets(&hf.borders);
                let iw = (w - ins[0] - ins[1]).max(20.0);
                self.rtl_env.push(p.dir == TextDir::Rtl);
                let (mut sk, ch) = if sid != 0 { self.layout_story(sid, iw, sid, 0, is_dark(if hf.fill.is_set() { hf.fill.approx() } else { hf.bg }), number, &label, None) } else { (Sink::default(), 0.0) };
                self.rtl_env.pop();
                let min_h = fin(hf.height, 14.2).clamp(1.0, 10000.0);
                let hh = if hf.auto_height { min_h.max(ch + ins[2] + ins[3]) } else { min_h };
                let y = if head { body.y } else { body.bottom() - hh };
                let r = Rect::new(x, y, w, hh);
                sk.translate(x + ins[0], y + ins[2]);
                let at = sink.back.len();
                box_shadow(&mut sink.back, at, r, &hf.borders, hf.bg != 0 || hf.fill.is_set());
                if let Some(it) = Item::area(r, hf.bg, &hf.fill) {
                    sink.back.push(it);
                }
                box_strokes(&mut sink.back, r, &hf.borders, true, true);
                let clip = ch + ins[2] + ins[3] > hh + 0.5;
                for (dst, src) in [(&mut sink.back, std::mem::take(&mut sk.back)), (&mut sink.main, std::mem::take(&mut sk.main)), (&mut sink.front, std::mem::take(&mut sk.front))] {
                    if src.is_empty() {
                        continue;
                    }
                    if clip {
                        dst.push(Item::ClipStart(r));
                    }
                    dst.extend(src);
                    if clip {
                        dst.push(Item::ClipEnd);
                    }
                }
                if sid != 0 {
                    regions.push(Region { r, story: sid, kind: if head { RegionKind::Header } else { RegionKind::Footer }, depth: 0 });
                }
                sink.regions.append(&mut sk.regions);
                sink.grids.append(&mut sk.grids);
                let sp = fin(hf.spacing, 0.0).clamp(0.0, 10000.0);
                if head {
                    body.y += hh + sp;
                    header = Some(r);
                }
                body.h = (body.h - hh - sp).max(20.0);
                if !head {
                    footer = Some(r);
                }
            }
        }
        let n = if blank { 1 } else { (p.cols.n as usize).clamp(1, 32) };
        let cols: Vec<Rect> = if n == 1 { vec![body] } else { col_widths(body.w, n, p.cols.gap, &p.cols.widths).into_iter().map(|(x, w)| Rect::new(body.x + x, body.y, w, body.h)).collect() };
        for (i, c) in cols.iter().enumerate() {
            regions.push(Region { r: *c, story: BODY, kind: RegionKind::Body { col: i }, depth: 0 });
        }
        let ncols = cols.len();
        let col_bottom = cols.iter().map(|c| c.bottom()).collect();
        let page = Page { w: pw, h: ph, style: ps.name.clone(), number, label, left, body, cols, header, footer, bg: p.bg, bg_fill: p.fill.clone(), items: Vec::new(), regions, grids: Vec::new(), numbers: Vec::new(), text_grid: None, rots: Vec::new() };
        PB { page, sink, props: p.clone(), notes: vec![Vec::new(); ncols], note_h: vec![0.0; ncols], col_bottom, excl: Vec::new(), has_body: false, border_rect, note_cut: HashMap::new() }
    }

    // ------------------------------------------------------------ Fuß- und Endnoten

    /// Höhe des Trennbereichs über den Fußnoten.
    fn sep_h(&self, page: usize) -> f32 {
        let Some(pb) = self.pages.get(page) else { return 0.0 };
        let fa = &pb.props.footnote;
        fin(fa.gap, 0.0).clamp(0.0, 1000.0) + if fa.sep.visible() { fin(fa.sep.w, 0.0).clamp(0.0, 100.0) } else { 0.0 } + fin(fa.sep_gap, 0.0).clamp(0.0, 1000.0)
    }

    /// Setzt eine Note in Breite `w` (zwischengespeichert je Durchlauf); liefert die Höhe.
    pub(super) fn note_layout(&mut self, id: u32, w: f32, pno: u32, label: &str) -> f32 {
        if let Some((wb, _, h)) = self.notes_memo.get(&id) {
            if *wb == w.to_bits() {
                return *h;
            }
        }
        let Some(n) = self.doc.notes.get(&id) else { return 0.0 };
        let (sk, h) = self.layout_story(n.story, w, n.story, 1, false, pno, label, Some(id));
        self.notes_memo.insert(id, (w.to_bits(), sk, h));
        h
    }

    /// Breite der Fußnoten in der aktuellen Spalte.
    fn note_w(&self, fl: &Flow) -> f32 {
        self.pages.get(fl.page).map_or(fl.w, |pb| pb.page.cols.get(fl.col).map_or(pb.page.body.w, |c| c.w))
    }

    /// Zusätzliche Höhe, die die (neuen) Fußnoten `ids` in der aktuellen Spalte bräuchten.
    pub(super) fn notes_extra(&mut self, fl: &Flow, ids: &[u32], seen: &mut Vec<u32>) -> f32 {
        if !fl.paged {
            return 0.0;
        }
        let w = self.note_w(fl);
        let (pno, label) = (fl.page_no, fl.page_label.clone());
        let mut sum = 0.0;
        for &id in ids {
            if self.doc.notes.get(&id).is_none() || self.at_end(id) || seen.contains(&id) || self.collecting(id).is_some() {
                continue;
            }
            let placed = self.pages.get(fl.page).and_then(|pb| pb.notes.get(fl.col));
            if placed.is_some_and(|v| v.contains(&id)) {
                continue;
            }
            if placed.is_none_or(|v| v.is_empty()) && seen.is_empty() {
                sum += self.sep_h(fl.page);
            }
            sum += self.note_layout(id, w, pno, &label);
            seen.push(id);
        }
        sum
    }

    /// Ein Notenanker wurde gesetzt.
    pub(super) fn note_ref(&mut self, fl: &mut Flow, id: u32, y: f32) {
        if self.collect_note(id) {
            return;
        }
        if self.doc.notes.get(&id).is_none() {
            return;
        }
        if self.at_end(id) {
            if self.end_seen.insert(id) {
                self.endnotes.push(id);
            }
            return;
        }
        if fl.paged {
            self.add_note(fl, id);
        } else {
            fl.sink.notes.push((y, id));
        }
    }

    /// Fußnote in die aktuelle Spalte aufnehmen (der Textbereich schrumpft).
    pub(super) fn add_note(&mut self, fl: &mut Flow, id: u32) {
        if self.collect_note(id) {
            return;
        }
        if self.doc.notes.get(&id).is_none() || self.at_end(id) {
            if self.doc.notes.contains_key(&id) && self.end_seen.insert(id) {
                self.endnotes.push(id);
            }
            return;
        }
        if fl.paged {
            self.note_pages.insert(id, fl.page);
        }
        if self.pages.get(fl.page).and_then(|pb| pb.notes.get(fl.col)).is_some_and(|v| v.contains(&id)) {
            return;
        }
        let ex = self.notes_extra(fl, &[id], &mut Vec::new());
        // passt die Note nicht mehr ganz unter die Zeile, wird sie geteilt und auf der nächsten Seite fortgesetzt
        let avail = fl.bottom - self.line_bot.max(fl.y);
        let mut cut: Option<(f32, f32)> = None;
        if fl.paged && self.cx.web.is_none() && ex > avail + 0.01 {
            let first = self.pages.get(fl.page).and_then(|pb| pb.notes.get(fl.col)).is_none_or(|v| v.is_empty());
            let sep = if first { self.sep_h(fl.page) } else { 0.0 };
            let ch = self.cont_h();
            if let Some(b) = self.note_break_below(id, 0.0, avail - sep - ch) {
                if b < ex - sep - 0.01 {
                    cut = Some((b, sep + b + ch));
                }
            }
        }
        let Some(pb) = self.pages.get_mut(fl.page) else { return };
        while pb.notes.len() <= fl.col {
            pb.notes.push(Vec::new());
            pb.note_h.push(0.0);
        }
        pb.notes[fl.col].push(id);
        let ex = match cut {
            Some((b, part)) => {
                pb.note_cut.insert(id, (0.0, b));
                self.carry.push((id, b));
                part
            }
            None => ex,
        };
        pb.note_h[fl.col] += ex;
        fl.note_h += ex;
        fl.bottom -= ex;
    }

    /// Zeile mit einem Fortsetzungshinweis (kursiv, etwas kleiner; `right` = rechtsbündig).
    fn notice_line(&self, text: &str, x: f32, y: f32, w: f32, h: f32, right: bool) -> Line {
        let set = &self.doc.set.footnotes;
        let mut cf = self.doc.styles.para_style_char(&set.para_style);
        cf.italic = true;
        cf.size = (fin(cf.size, 10.0) * 0.85).clamp(4.0, 72.0);
        let sty = super::para::sty_of(self.doc, self.cx, &cf, &Attr::default(), false, false, false, false);
        let tw = sty.width(text).min(w);
        let sx = if right { x + w - tw } else { x };
        let base = y + sty.asc + (h - sty.asc - sty.desc).max(0.0) / 2.0;
        let seg = sty.seg(sx, tw, text.to_string(), 0, 0);
        Line { story: u32::MAX, b: 0, root: u32::MAX, start: 0, end: 0, x, y, w, h, base, xs: vec![sx], segs: vec![seg], label: None, first: true, last: true }
    }

    /// Endnoten gesammelt am Dokumentende auf neuer Seite.
    fn place_endnotes(&mut self, fl: &mut Flow) {
        if self.endnotes.is_empty() {
            return;
        }
        let doc = self.doc;
        // Fußnoten am Dokumentende vor den Endnoten
        let (foot, end): (Vec<u32>, Vec<u32>) = std::mem::take(&mut self.endnotes).into_iter().partition(|id| doc.notes.get(id).is_some_and(|n| !n.end));
        let first_set = if foot.is_empty() { &doc.set.endnotes } else { &doc.set.footnotes };
        let style = if !first_set.page_style.is_empty() && doc.styles.page_style(&first_set.page_style).is_some() {
            first_set.page_style.as_str()
        } else if doc.styles.page_style("Endnote").is_some() {
            "Endnote"
        } else {
            ""
        };
        self.endnotes = foot;
        self.endnotes.extend(end);
        self.advance(fl, Break::Page, style, 0);
        let mut i = 0;
        while i < self.endnotes.len() && i < 10_000 {
            let id = self.endnotes[i];
            i += 1;
            let Some(note) = doc.notes.get(&id) else { continue };
            if self.visiting.contains(&note.story) {
                continue;
            }
            fl.root = note.story;
            fl.note_label = Some(id);
            fl.track = Some((id, note.story, Vec::new()));
            fl.prev_after = 0.0;
            fl.prev_style = None;
            self.visiting.push(note.story);
            let n = doc.story(note.story).blocks.len();
            self.place_blocks(fl, note.story, 0, n);
            self.visiting.pop();
            self.end_deco(fl);
            if let Some((nid, story, rects)) = fl.track.take() {
                for (pi, r) in rects {
                    let reg = Region { r, story, kind: RegionKind::Note(nid), depth: 1 };
                    if pi == fl.page {
                        fl.sink.regions.push(reg);
                    } else if let Some(pb) = self.pages.get_mut(pi) {
                        pb.sink.regions.push(reg);
                    }
                }
            }
        }
        fl.root = BODY;
    }

    /// Schließt alle Seiten ab: Fußnoten, Spaltentrennlinien, Seitenumrandung, Zeichenreihenfolge.
    fn finish_pages(&mut self) -> Layout {
        let mut pages = std::mem::take(&mut self.pages);
        for pb in pages.iter_mut() {
            for ci in 0..pb.notes.len() {
                if pb.notes[ci].is_empty() {
                    continue;
                }
                let col = pb.page.cols.get(ci).copied().unwrap_or(pb.page.body);
                let fa = pb.props.footnote.clone();
                let total = pb.note_h.get(ci).copied().unwrap_or(0.0);
                // im Weblayout folgen die Fußnoten direkt dem Text
                let bottom = if self.cx.web.is_some() { content_bottom(&pb.sink) + total } else { pb.col_bottom.get(ci).copied().unwrap_or(col.bottom()) };
                let mut y = bottom - total + fin(fa.gap, 0.0).clamp(0.0, 1000.0);
                if fa.sep.visible() {
                    let sw = fin(fa.sep.w, 0.0).clamp(0.0, 100.0);
                    let len = col.w * fin(fa.sep_len, 25.0).clamp(0.0, 100.0) / 100.0;
                    let sx = match fa.sep_align {
                        Align::Center => col.x + (col.w - len) / 2.0,
                        Align::Right => col.x + col.w - len,
                        _ => col.x,
                    };
                    pb.sink.main.push(Item::Stroke { x0: sx, y0: y + sw / 2.0, x1: sx + len, y1: y + sw / 2.0, w: sw, color: fa.sep.color, style: fa.sep.style });
                    y += sw;
                }
                y += fin(fa.sep_gap, 0.0).clamp(0.0, 1000.0);
                for id in pb.notes[ci].clone() {
                    let Some(n) = self.doc.notes.get(&id) else { continue };
                    let full = self.note_layout(id, col.w, pb.page.number, &pb.page.label.clone());
                    let Some((_, sk, _)) = self.notes_memo.get(&id) else { continue };
                    let mut sk = sk.clone();
                    let mut h = full;
                    if let Some(&(a, b)) = pb.note_cut.get(&id) {
                        // geteilte Note: nur der Teil a..b, mit Fortsetzungshinweisen
                        let (_, rest) = sk.split(a);
                        let (mid, _) = rest.split(b);
                        sk = mid;
                        sk.translate(0.0, -a);
                        h = (b - a).max(0.0);
                        let ch = self.cont_h();
                        if a > 0.01 && ch > 0.0 {
                            let t = self.doc.set.footnotes.cont_start.clone();
                            pb.page.numbers.push(self.notice_line(&t, col.x, y, col.w, ch, false));
                            y += ch;
                        }
                        if b < full - 0.01 && ch > 0.0 {
                            let t = self.doc.set.footnotes.cont_end.clone();
                            pb.page.numbers.push(self.notice_line(&t, col.x, y + h, col.w, ch, true));
                        }
                    }
                    sk.translate(col.x, y);
                    sk.notes.clear();
                    sk.breaks.clear();
                    pb.sink.regions.push(Region { r: Rect::new(col.x, y, col.w, h), story: n.story, kind: RegionKind::Note(id), depth: 1 });
                    pb.sink.append(sk);
                    y += h;
                    if pb.note_cut.get(&id).is_some_and(|&(_, b)| b < full - 0.01) {
                        y += self.cont_h();
                    }
                }
            }
            let p = &pb.props;
            if p.cols.n > 1 && p.cols.sep.visible() {
                let cols = &pb.page.cols;
                for i in 0..cols.len().saturating_sub(1) {
                    let x = (cols[i].right() + cols[i + 1].x) / 2.0;
                    let (sy0, sy1) = p.cols.sep_span(pb.page.body.y, pb.page.body.bottom());
                    pb.sink.back.push(Item::Stroke { x0: x, y0: sy0, x1: x, y1: sy1, w: p.cols.sep.w, color: p.cols.sep.color, style: p.cols.sep.style });
                }
            }
            if p.borders.any() {
                let r = pb.border_rect;
                box_strokes(&mut pb.sink.back, r, &p.borders, true, true);
                // Schatten der Seitenumrandung ganz hinten
                box_shadow(&mut pb.sink.back, 0, r, &p.borders, false);
            }
            let sk = std::mem::take(&mut pb.sink);
            let mut items = Vec::with_capacity(sk.back.len() + sk.main.len() + sk.front.len());
            items.extend(sk.back);
            items.extend(sk.main);
            items.extend(sk.front);
            pb.page.items = items;
            pb.page.regions.extend(sk.regions);
            pb.page.grids = sk.grids;
            // Textgitter
            let gr = &pb.props.grid;
            if gr.mode != GridMode::None && self.cx.web.is_none() {
                let body = pb.page.body;
                let lines = gr.lines.clamp(1, 500) as f32;
                let char_w = if gr.mode == GridMode::Chars { body.w / gr.chars.clamp(1, 500) as f32 } else { 0.0 };
                pb.page.text_grid = Some(GridLines { r: body, pitch: body.h / lines, char_w, color: if gr.color == 0 { 0xFFB0B0B0 } else { gr.color }, show: gr.show, print: gr.print });
            }
        }
        if self.cx.web.is_some() {
            for pb in pages.iter_mut() {
                web_shrink(&mut pb.page);
            }
        }
        if self.doc.set.line_numbers {
            line_numbers(self.doc, self.cx, &mut pages);
        }
        Layout { pages: pages.into_iter().map(|pb| pb.page).collect(), index: Default::default() }.finish()
    }
}

/// Weblayout: Seite auf den Inhalt kürzen.
fn web_shrink(pg: &mut Page) {
    let mut y = pg.body.y;
    for it in &pg.items {
        let b = match it {
            Item::Fill { r, .. } | Item::Area { r, .. } => r.bottom(),
            Item::Stroke { y0, y1, .. } => y0.max(*y1),
            Item::Line(l) => l.y + l.h,
            Item::Frame(f) => f.r.bottom(),
            Item::Inline(i) => i.r.bottom(),
            _ => 0.0,
        };
        if b.is_finite() && b < WEB_H {
            y = y.max(b);
        }
    }
    let h = (y + WEB_M).max(pg.body.y + 40.0);
    pg.h = h;
    pg.body.h = (h - WEB_M - pg.body.y).max(20.0);
    for c in &mut pg.cols {
        c.h = pg.body.h;
    }
    for r in &mut pg.regions {
        if matches!(r.kind, RegionKind::Body { .. }) {
            r.r.h = pg.body.h;
        }
    }
}

/// Zeilennummern aller Seiten (Haupttext, auf Wunsch auch Textrahmen; nicht in Tabellen, Kopf-/Fußzeilen, Noten).
fn line_numbers(doc: &Doc, cx: &Cx, pages: &mut [PB]) {
    let o = &doc.set.line_num;
    let every = doc.set.line_numbers_every.max(1) as u32;
    let sep_every = o.sep_every as u32;
    let sep = o.sep.trim_end_matches(['\n', '\r']).to_string();
    let dist = fin(o.dist, 14.15).clamp(0.0, 500.0);
    // Schrift: Grundschrift von „Standard“, darüber die Zeichenvorlage
    let mut cf = doc.styles.para_style_char("Standard");
    if !o.char_style.is_empty() {
        cf.apply(&doc.styles.char_style_props(&o.char_style));
    }
    let sty = super::para::sty_of(doc, cx, &cf, &Attr::default(), false, false, false, false);
    // Textrahmen: Story → Rahmen
    let frame_of: HashMap<u32, u32> = doc.frames.iter().filter_map(|(id, f)| match f.kind {
        FrameKind::Text { story, .. } => Some((story, *id)),
        FrameKind::Shape { story, .. } if story != 0 => Some((story, *id)),
        _ => None,
    }).collect();
    let mut fmts: HashMap<(u32, usize), (bool, u32)> = HashMap::new();
    let mut body_n = 0u32;
    let mut frame_n: HashMap<u32, u32> = HashMap::new();
    for pb in pages.iter_mut() {
        if o.restart_page {
            body_n = 0;
        }
        let pg = &mut pb.page;
        let mut out: Vec<Line> = Vec::new();
        for it in &pg.items {
            let Item::Line(l) = it else { continue };
            let in_body = l.root == BODY && l.story == BODY;
            let frame = if !in_body && o.count_frames && l.story == l.root { frame_of.get(&l.root).copied() } else { None };
            if !in_body && frame.is_none() {
                continue;
            }
            let (count, restart) = *fmts.entry((l.story, l.b)).or_insert_with(|| match doc.story(l.story).blocks.get(l.b) {
                Some(Block::Para(p)) => {
                    let f = doc.styles.para_fmt(p);
                    (f.line_count, f.line_restart)
                }
                _ => (false, 0),
            });
            if !count {
                continue;
            }
            let empty = l.start == l.end && l.first && l.last && l.segs.is_empty();
            if empty && !o.count_empty {
                continue;
            }
            let n = if in_body { &mut body_n } else { frame_n.entry(l.root).or_insert(0) };
            if l.first && restart > 0 {
                *n = restart - 1;
            }
            *n = n.saturating_add(1);
            let text = if *n % every == 0 {
                numbering::format_num(&o.num, *n)
            } else if sep_every > 0 && !sep.is_empty() && *n % sep_every == 0 {
                sep.clone()
            } else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            // Bezugsfläche: Textbereich der Seite bzw. der Rahmen
            let area = match frame {
                Some(id) => pg.frames().find(|f| f.id == id).map(|f| f.r).unwrap_or(pg.body),
                None => pg.body,
            };
            let right = match o.pos {
                LineNumPos::Left => false,
                LineNumPos::Right => true,
                // linke Seiten (gerade Nummer): innen = rechts
                LineNumPos::Inner => pg.left,
                LineNumPos::Outer => !pg.left,
            };
            let w = sty.width(&text);
            let x = if right { area.right() + dist } else { area.x - dist - w };
            let seg = sty.seg(x, w, text, l.start, 0);
            out.push(Line { story: l.story, b: l.b, root: l.root, start: l.start, end: l.start, x, y: l.y, w, h: l.h, base: l.base, xs: vec![x], segs: vec![seg], label: None, first: false, last: false });
        }
        pg.numbers = out;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cx() -> Cx {
        Cx::default()
    }

    fn doc_with(paras: Vec<Para>) -> Doc {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(paras));
        d
    }

    fn text(n: usize) -> String {
        let w = ["Lorem", "ipsum", "dolor", "sit", "amet,", "consetetur", "sadipscing", "elitr,", "sed", "diam", "nonumy", "eirmod", "tempor"];
        (0..n).map(|i| w[i % w.len()]).collect::<Vec<_>>().join(" ")
    }

    fn all_lines(l: &Layout) -> Vec<(usize, &Line)> {
        l.pages.iter().enumerate().flat_map(|(i, p)| p.lines().map(move |x| (i, x))).collect()
    }

    fn check_lines(l: &Layout) {
        for (_, ln) in all_lines(l) {
            assert_eq!(ln.xs.len(), ln.end - ln.start + 1, "xs-Länge {:?}", (ln.story, ln.b, ln.start, ln.end));
            for w in ln.xs.windows(2) {
                assert!(w[1] >= w[0] - 0.001, "xs nicht monoton: {:?}", ln.xs);
            }
            assert!(ln.h > 0.0 && ln.h.is_finite());
        }
    }

    /// Zeilen eines Absatzes decken 0..=len lückenlos ab (wiederholte Kopfzeilen werden übersprungen).
    fn check_cover(d: &Doc, l: &Layout) {
        for (s, st) in &d.stories {
            for (b, blk) in st.blocks.iter().enumerate() {
                let Block::Para(p) = blk else { continue };
                let ls = l.lines_of(*s, b);
                if ls.is_empty() {
                    continue;
                }
                let mut o = 0;
                let mut done = false;
                for (_, ln) in &ls {
                    if done {
                        break;
                    }
                    assert_eq!(ln.start, o, "Lücke in Absatz {s}/{b}");
                    o = ln.end;
                    done = ln.last;
                }
                assert!(done && o == p.len(), "Absatz {s}/{b} nicht ganz gesetzt");
            }
        }
    }

    #[test]
    fn leeres_dokument_eine_seite_eine_zeile() {
        let d = Doc::new();
        let l = layout(&d, &cx());
        assert_eq!(l.pages.len(), 1);
        let lines: Vec<_> = l.pages[0].lines().collect();
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].start, lines[0].end, lines[0].xs.len()), (0, 0, 1));
        assert!(lines[0].first && lines[0].last);
        assert!(l.caret(Pos::body(0, 0)).is_some());
        assert_eq!(l.pages[0].label, "1");
    }

    #[test]
    fn umbruch_und_blocksatz() {
        let mut p = Para::with_text("Standard", &text(120));
        p.p.align = Some(Align::Justify);
        let d = doc_with(vec![p]);
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let lines: Vec<&Line> = l.pages[0].lines().collect();
        assert!(lines.len() > 3);
        for ln in &lines[..lines.len() - 1] {
            let last = ln.segs.last().unwrap();
            // Blocksatz: letztes Wort endet am rechten Rand (ohne folgende Leerzeichen)
            let word_end = last.x + crate::ownwrite::fonts::width(last.font, last.text.trim_end(), last.size);
            assert!((word_end - (ln.x + ln.w)).abs() < 0.6, "Blocksatz {word_end} vs {}", ln.x + ln.w);
            assert!(ln.segs.iter().all(|s| s.text.trim_end().split(' ').count() == 1), "Seg mit mehreren Wörtern");
        }
        let last = lines.last().unwrap();
        let end = last.segs.last().unwrap();
        assert!(end.x + end.w < last.x + last.w - 5.0, "letzte Zeile nicht im Blocksatz");
        // Rechtsbündig
        let mut p = Para::with_text("Standard", "kurz");
        p.p.align = Some(Align::Right);
        let l = layout(&doc_with(vec![p]), &cx());
        let ln = l.pages[0].lines().next().unwrap();
        assert!((ln.xs.last().unwrap() - (ln.x + ln.w)).abs() < 0.01);
    }

    #[test]
    fn harte_umbrueche_trennzeichen_und_ueberlange_woerter() {
        let s = format!("eins{LINE_BREAK}zwei");
        let d = doc_with(vec![Para::with_text("Standard", &s)]);
        let l = layout(&d, &cx());
        let lines: Vec<&Line> = l.pages[0].lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].start, lines[0].end, lines[1].start, lines[1].end), (0, 5, 5, 9));
        // Ein überlanges Wort wird mitten im Wort getrennt
        let d = doc_with(vec![Para::with_text("Standard", &"x".repeat(400))]);
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        assert!(l.pages[0].lines().count() > 1);
        // Weiches Trennzeichen: Trennstrich nur am Zeilenende
        let word = "Donau\u{AD}dampf\u{AD}schiff\u{AD}fahrts\u{AD}gesellschaft";
        let s = vec![word; 30].join(" ");
        let d = doc_with(vec![Para::with_text("Standard", &s)]);
        let l = layout(&d, &cx());
        check_lines(&l);
        let hy = all_lines(&l).iter().filter(|(_, ln)| ln.segs.last().is_some_and(|s| s.text == "-" && s.len == 0)).count();
        assert!(hy > 0, "kein Trennstrich am Zeilenende");
        // Geschütztes Leerzeichen trennt nicht
        for k in 0..40 {
            let s = format!("{}a\u{A0}b", "x ".repeat(150 + k));
            let d = doc_with(vec![Para::with_text("Standard", &s)]);
            let l = layout(&d, &cx());
            let n = d.body().para(0).unwrap().len();
            for (_, ln) in all_lines(&l) {
                assert!(ln.end != n - 1 && ln.end != n - 2, "Umbruch am geschützten Leerzeichen");
            }
        }
    }

    #[test]
    fn silbentrennung() {
        let mut p = Para::with_text("Standard", &vec!["Silbentrennungsmöglichkeiten"; 40].join(" "));
        p.p.hyphenate = Some(true);
        let d = doc_with(vec![p]);
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let hy = all_lines(&l).iter().filter(|(_, ln)| ln.segs.last().is_some_and(|s| s.text == "-" && s.len == 0)).count();
        assert!(hy > 0);
    }

    #[test]
    fn tabulatoren() {
        let mut p = Para::with_text("Standard", "a\tb\tc\td\t12,5");
        p.p.tabs = Some(vec![Tab { pos: 100.0, kind: TabKind::Left, fill: None, dec: None }, Tab { pos: 200.0, kind: TabKind::Right, fill: Some('.'), dec: None }, Tab { pos: 300.0, kind: TabKind::Center, fill: None, dec: None }, Tab { pos: 400.0, kind: TabKind::Decimal, fill: None, dec: None }]);
        p.p.indent_left = Some(10.0);
        let d = doc_with(vec![p]);
        let l = layout(&d, &cx());
        check_lines(&l);
        let ln = l.pages[0].lines().next().unwrap();
        let x0 = l.pages[0].body.x + 10.0;
        let seg = |t: &str| ln.segs.iter().find(|s| s.text == t).unwrap().clone();
        assert!((seg("b").x - (x0 + 100.0)).abs() < 0.01);
        let c = seg("c");
        assert!((c.x + c.w - (x0 + 200.0)).abs() < 0.01, "rechter Tab");
        let dd = seg("d");
        assert!((dd.x + dd.w / 2.0 - (x0 + 300.0)).abs() < 0.01, "zentrierter Tab");
        // Dezimaltab: Komma steht am Tabulator
        let num = seg("12,5");
        let k = crate::ownwrite::fonts::width(num.font, "12", num.size);
        assert!((num.x + k - (x0 + 400.0)).abs() < 0.01, "Dezimaltab");
        // Füllzeichen als eigener Seg (len 1)
        assert!(ln.segs.iter().any(|s| s.text.starts_with("..") && s.len == 1));
        // Standardraster
        let d = doc_with(vec![Para::with_text("Standard", "\tx")]);
        let l = layout(&d, &cx());
        let ln = l.pages[0].lines().next().unwrap();
        assert!((ln.xs[1] - (l.pages[0].body.x + d.set.tab)).abs() < 0.01);
    }

    #[test]
    fn seitenumbruch_keep_next_und_schusterjungen() {
        let paras: Vec<Para> = (0..80).map(|i| Para::with_text("Standard", &format!("Absatz {i} {}", text(30)))).collect();
        let d = doc_with(paras);
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 2);
        check_lines(&l);
        check_cover(&d, &l);
        for p in &l.pages {
            for ln in p.lines() {
                assert!(ln.y + ln.h <= p.body.bottom() + 0.01, "Zeile unter dem Textbereich");
            }
        }
        assert_eq!(l.pages[1].number, 2);
        // Seitenumbruch davor
        let mut ps: Vec<Para> = (0..3).map(|i| Para::with_text("Standard", &format!("P{i}"))).collect();
        ps[1].p.break_before = Some(Break::Page);
        let l = layout(&doc_with(ps), &cx());
        assert_eq!(l.pages.len(), 2);
        assert_eq!(l.page_of(Pos::body(1, 0)), 1);
        // Überschrift mit keep_next wandert mit dem Folgeabsatz auf die nächste Seite
        let filler = Para::with_text("Standard", &text(10));
        let probe = layout(&doc_with(vec![filler.clone()]), &cx());
        let lh = probe.pages[0].lines().next().unwrap().h;
        let body_h = probe.pages[0].body.h;
        let hp = layout(&doc_with(vec![Para::with_text("Überschrift 1", "Kapitel")]), &cx());
        let need = hp.pages[0].lines().next().unwrap().h + 12.0;
        let n = ((body_h - need - lh) / lh).floor() as usize;
        let mut ps: Vec<Para> = (0..n).map(|_| filler.clone()).collect();
        ps.push(Para::with_text("Überschrift 1", "Kapitel"));
        ps.push(Para::with_text("Standard", &text(60)));
        let d = doc_with(ps.clone());
        let l = layout(&d, &cx());
        assert_eq!(l.page_of(Pos::body(n, 0)), 1, "Überschrift nicht mitgenommen");
        assert_eq!(l.page_of(Pos::body(n + 1, 0)), 1);
        ps[n].p.keep_next = Some(false);
        let l = layout(&doc_with(ps), &cx());
        assert_eq!(l.page_of(Pos::body(n, 0)), 0);
        let n = (body_h / lh).floor() as usize - 1;
        // Schusterjunge: nur eine Zeile passt noch → ganzer Absatz auf die nächste Seite
        let mut ps: Vec<Para> = (0..n).map(|_| filler.clone()).collect();
        ps.push(Para::with_text("Standard", &text(60)));
        let d = doc_with(ps);
        let l = layout(&d, &cx());
        let lines = l.lines_of(BODY, n);
        let first_page = lines[0].0;
        let on_first = lines.iter().filter(|(p, _)| *p == first_page).count();
        assert!(on_first >= 2 || first_page == 1, "Schusterjunge");
        // Hurenkind: am Seitenanfang mindestens zwei Zeilen
        let on_last = lines.iter().filter(|(p, _)| *p == lines.last().unwrap().0).count();
        assert!(on_last >= 2);
    }

    fn cell_story(d: &mut Doc, t: &str) -> u32 {
        let s = d.new_story("Tabelleninhalt");
        d.story_mut(s).para_mut(0).unwrap().insert(0, t, &Attr::default());
        s
    }

    fn table(d: &mut Doc, rows: usize, cols: usize, f: &dyn Fn(usize, usize) -> String) -> Table {
        let mut t = Table { cols: vec![100.0; cols], ..Default::default() };
        for r in 0..rows {
            let mut row = Row::default();
            for c in 0..cols {
                let s = cell_story(d, &f(r, c));
                row.cells.push(Cell { story: s, ..Default::default() });
            }
            t.rows.push(row);
        }
        t
    }

    #[test]
    fn tabelle_ueber_zwei_seiten_mit_kopfzeile() {
        let mut d = Doc::new();
        let mut t = table(&mut d, 80, 3, &|r, c| if r == 0 { format!("Kopf {c}") } else { format!("Zelle {r}/{c}") });
        t.p.header_rows = 1;
        d.story_mut(BODY).blocks.insert(0, Block::table(t));
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 2);
        check_lines(&l);
        let grids = l.grids(BODY, 0);
        assert!(grids.len() >= 2);
        assert_eq!(grids[1].1.rows[0].0, 0, "Kopfzeile nicht wiederholt");
        assert!(grids[1].1.rows.len() > 1);
        let head = d.table(BODY, 0).unwrap().rows[0].cells[0].story;
        assert!(l.lines_of(head, 0).iter().any(|(p, _)| *p == 1), "Zeilen der Kopfzeile auf Seite 2");
        assert!(!l.cell_rects(BODY, 0, 0, 0).is_empty() && l.cell_rects(BODY, 0, 0, 0).iter().any(|(p, _)| *p == 1));
        // Zeilen zusammenhängend: jede Datenzeile genau einmal
        let mut seen = std::collections::BTreeSet::new();
        for (_, g) in &grids {
            for (r, y0, y1) in &g.rows {
                assert!(y1 > y0);
                if *r > 0 {
                    assert!(seen.insert(*r), "Zeile {r} doppelt");
                }
            }
            assert_eq!(g.xs.len(), 4);
        }
        assert_eq!(seen.len(), 79);
        for p in &l.pages {
            for g in &p.grids {
                assert!(g.rect().bottom() <= p.body.bottom() + 0.01);
            }
        }
        // Zusammengeführte Kanten: keine doppelten Linien
        let strokes: Vec<_> = l.pages[0].items.iter().filter_map(|i| match i { Item::Stroke { x0, y0, x1, y1, .. } => Some(((x0 * 10.0) as i64, (y0 * 10.0) as i64, (x1 * 10.0) as i64, (y1 * 10.0) as i64)), _ => None }).collect();
        let set: std::collections::BTreeSet<_> = strokes.iter().collect();
        assert_eq!(set.len(), strokes.len());
    }

    #[test]
    fn hohe_zeile_wird_geteilt() {
        let mut d = Doc::new();
        let mut t = table(&mut d, 1, 2, &|_, _| String::new());
        let s = t.rows[0].cells[0].story;
        let paras: Vec<Para> = (0..120).map(|i| Para::with_text("Tabelleninhalt", &format!("Zeile {i}"))).collect();
        d.stories.insert(s, Story::from_paras(paras));
        t.rows[0].cells[1].p.bg = 0xFF203040;
        d.story_mut(BODY).blocks.insert(0, Block::table(t));
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 2);
        check_lines(&l);
        check_cover(&d, &l);
        assert!(l.cell_rects(BODY, 0, 0, 0).len() >= 2);
        for p in &l.pages {
            for ln in p.lines() {
                assert!(ln.y + ln.h <= p.body.bottom() + 0.01);
            }
        }
        // dunkler Zellhintergrund → weiße Schrift
        let s2 = d.table(BODY, 0).unwrap().rows[0].cells[1].story;
        d.story_mut(s2).para_mut(0).unwrap().insert(0, "weiß", &Attr::default());
        let l = layout(&d, &cx());
        let (_, ln) = l.lines_of(s2, 0)[0];
        assert_eq!(ln.segs[0].color, 0xFFFFFFFF);
    }

    #[test]
    fn tabelle_in_zelle_und_verbundene_zellen() {
        let mut d = Doc::new();
        let inner = table(&mut d, 2, 2, &|r, c| format!("i{r}{c}"));
        let mut outer = table(&mut d, 2, 2, &|r, c| format!("o{r}{c}"));
        let s = outer.rows[0].cells[0].story;
        d.story_mut(s).blocks.insert(0, Block::table(inner));
        outer.rows[0].cells[0].cs = 2;
        outer.rows[0].cells[1].covered = true;
        outer.rows[1].cells[1].rs = 1;
        d.story_mut(BODY).blocks.insert(0, Block::table(outer));
        let l = layout(&d, &cx());
        check_lines(&l);
        let p = &l.pages[0];
        let g_in = p.grids.iter().find(|g| g.story == s).expect("innere Tabelle");
        let g_out = p.grids.iter().find(|g| g.story == BODY).unwrap();
        assert_eq!((g_out.depth, g_in.depth), (0, 1));
        let r_in = p.regions.iter().find(|r| matches!(r.kind, RegionKind::Cell { story, .. } if story == s)).unwrap();
        assert_eq!(r_in.depth, 2);
        let merged = l.cell_rects(BODY, 0, 0, 0)[0].1;
        assert!((merged.w - g_out.rect().w).abs() < 0.01, "Spaltenspanne");
        assert!(l.cell_rects(BODY, 0, 0, 1).is_empty(), "überdeckte Zelle");
        let inner_cell = d.table(s, 0).unwrap().rows[1].cells[1].story;
        let (_, ln) = l.lines_of(inner_cell, 0)[0];
        assert!(merged.contains(ln.x + 1.0, ln.y + 1.0));
        assert_eq!(ln.root, BODY);
        // Zelle verweist auf sich selbst: kein Absturz
        let mut d2 = Doc::new();
        let mut t = table(&mut d2, 1, 1, &|_, _| "x".into());
        let cs = t.rows[0].cells[0].story;
        let copy = t.clone();
        t.rows[0].cells[0].story = cs;
        d2.story_mut(cs).blocks.insert(0, Block::table(copy));
        d2.story_mut(BODY).blocks.insert(0, Block::table(t));
        let l = layout(&d2, &cx());
        assert!(!l.pages.is_empty());
    }

    fn footer_doc(pages: usize) -> Doc {
        let mut d = Doc::new();
        let fs = d.new_story("Fußzeile");
        d.story_mut(fs).para_mut(0).unwrap().insert(0, "Seite ", &Attr::default());
        d.story_mut(fs).para_mut(0).unwrap().insert_inline(6, Inline::Field(Field::PageNumber { offset: 0 }), &Attr::default());
        let hs = d.new_story("Kopfzeile");
        d.story_mut(hs).para_mut(0).unwrap().insert(0, "Kopf", &Attr::default());
        let ps = d.styles.page_style_mut("Standard").unwrap();
        ps.p.footer.on = true;
        ps.p.footer.story = fs;
        ps.p.header.on = true;
        ps.p.header.story = hs;
        ps.p.header.bg = 0xFFEEEEEE;
        let mut paras = Vec::new();
        for i in 0..pages {
            let mut p = Para::with_text("Standard", &format!("Seite {i}"));
            if i > 0 {
                p.p.break_before = Some(Break::Page);
            }
            paras.push(p);
        }
        d.stories.insert(BODY, Story::from_paras(paras));
        d
    }

    #[test]
    fn kopf_und_fusszeile_mit_seitennummer() {
        let d = footer_doc(3);
        let l = layout(&d, &cx());
        assert_eq!(l.pages.len(), 3);
        let fs = d.styles.page_style("Standard").unwrap().p.footer.story;
        let hs = d.styles.page_style("Standard").unwrap().p.header.story;
        for (i, p) in l.pages.iter().enumerate() {
            let f = p.footer.unwrap();
            let h = p.header.unwrap();
            assert!(h.bottom() <= p.body.y && f.y >= p.body.bottom());
            let ln = p.lines().find(|ln| ln.story == fs).unwrap();
            assert_eq!(ln.root, fs);
            let field = ln.segs.iter().find(|s| s.field).unwrap();
            assert_eq!(field.text, format!("{}", i + 1));
            assert!(p.lines().any(|ln| ln.story == hs));
            assert!(p.regions.iter().any(|r| r.kind == RegionKind::Footer && r.story == fs));
            assert!(p.items.iter().any(|it| matches!(it, Item::Fill { color: 0xFFEEEEEE, .. })));
            assert!(p.lines().filter(|ln| ln.story == BODY).all(|ln| ln.y >= p.body.y));
        }
        // Erste Seite eigener Inhalt
        let mut d = d;
        let first = d.new_story("Kopfzeile");
        d.story_mut(first).para_mut(0).unwrap().insert(0, "Erste", &Attr::default());
        let ps = d.styles.page_style_mut("Standard").unwrap();
        ps.p.header.same_first = false;
        ps.p.header.story_first = first;
        let l = layout(&d, &cx());
        assert!(l.pages[0].lines().any(|ln| ln.story == first));
        assert!(!l.pages[1].lines().any(|ln| ln.story == first));
    }

    #[test]
    fn seitenanzahl_im_zweiten_durchlauf() {
        let mut d = footer_doc(4);
        let fs = d.styles.page_style("Standard").unwrap().p.footer.story;
        let n = d.story(fs).para(0).unwrap().len();
        d.story_mut(fs).para_mut(0).unwrap().insert_inline(n, Inline::Field(Field::PageCount), &Attr::default());
        let l = layout(&d, &cx());
        for p in &l.pages {
            let ln = p.lines().find(|ln| ln.story == fs).unwrap();
            assert_eq!(ln.segs.iter().filter(|s| s.field).last().unwrap().text, "4");
        }
    }

    fn add_note(d: &mut Doc, b: usize, o: usize, text: &str, end: bool) -> u32 {
        let s = d.new_story(if end { "Endnote" } else { "Fußnote" });
        d.story_mut(s).para_mut(0).unwrap().insert(0, text, &Attr::default());
        let id = d.id();
        d.notes.insert(id, Note { end, story: s, label: String::new() });
        d.story_mut(BODY).para_mut(b).unwrap().insert_inline(o, Inline::Note(id), &Attr::default());
        id
    }

    #[test]
    fn fussnote_unten_auf_der_seite() {
        let mut d = doc_with(vec![Para::with_text("Standard", "Text mit Note"), Para::with_text("Standard", "weiter")]);
        let id = add_note(&mut d, 0, 4, "Der Notentext", false);
        let l = layout(&d, &cx());
        check_lines(&l);
        let p = &l.pages[0];
        let ns = d.notes[&id].story;
        let ln = p.lines().find(|ln| ln.story == ns).expect("Notenzeile");
        assert_eq!(ln.root, ns);
        assert!(ln.y > p.body.bottom() - 60.0, "Note nicht unten");
        assert!(ln.y + ln.h <= p.body.bottom() + 0.01);
        assert!(ln.label.as_ref().is_some_and(|s| s.text == "1"));
        assert!(p.regions.iter().any(|r| r.kind == RegionKind::Note(id)));
        // Anker hochgestellt
        let (_, al) = l.lines_of(BODY, 0)[0];
        let anchor = al.segs.iter().find(|s| s.start == 4 && s.len == 1).unwrap();
        assert!(anchor.dy < 0.0);
        // Trennlinie
        assert!(p.items.iter().any(|it| matches!(it, Item::Stroke { y0, .. } if *y0 < ln.y && *y0 > ln.y - 20.0)));
        // Fußnoten am Seitenende schieben den Text auf die nächste Seite
        let mut paras: Vec<Para> = (0..60).map(|i| Para::with_text("Standard", &format!("Zeile {i}"))).collect();
        paras[40] = Para::with_text("Standard", "Anker");
        let mut d = doc_with(paras);
        for k in 0..8 {
            add_note(&mut d, 40, 0, &text(40 + k), false);
        }
        let l = layout(&d, &cx());
        check_lines(&l);
        for p in &l.pages {
            let body_bottom = p.lines().filter(|ln| ln.root == BODY).map(|ln| ln.y + ln.h).fold(0.0, f32::max);
            let note_top = p.lines().filter(|ln| ln.root != BODY).map(|ln| ln.y).fold(f32::MAX, f32::min);
            assert!(body_bottom <= note_top + 0.01, "Text überlappt Fußnoten");
        }
        // Endnoten am Ende auf eigener Seite
        let mut d = doc_with(vec![Para::with_text("Standard", "Text")]);
        let id = add_note(&mut d, 0, 4, "Endnotentext", true);
        let l = layout(&d, &cx());
        assert_eq!(l.pages.len(), 2);
        let ns = d.notes[&id].story;
        assert!(l.pages[1].lines().any(|ln| ln.story == ns && ln.root == ns));
        assert!(l.pages[1].regions.iter().any(|r| r.kind == RegionKind::Note(id)));
    }

    fn add_frame(d: &mut Doc, b: usize, o: usize, f: Frame) -> u32 {
        let id = d.id();
        d.frames.insert(id, f);
        d.story_mut(BODY).para_mut(b).unwrap().insert_inline(o, Inline::Frame(id), &Attr::default());
        id
    }

    #[test]
    fn rahmen_mit_umlauf() {
        let mut d = doc_with(vec![Para::with_text("Standard", &text(200)), Para::with_text("Standard", &text(50))]);
        let fs = d.new_story("Rahmeninhalt");
        d.story_mut(fs).para_mut(0).unwrap().insert(0, "Im Rahmen", &Attr::default());
        let f = Frame { kind: FrameKind::Text { story: fs, cols: Columns::default() }, w: 150.0, h: 100.0, anchor: Anchor::Para, wrap: Wrap::After, halign: HAlign::Left, margin: [0.0, 10.0, 0.0, 5.0], bg: 0xFFDDEEFF, borders: Borders::all(Border::solid(1.0, 0xFF000000), 2.0), ..Default::default() };
        let id = add_frame(&mut d, 0, 0, f);
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let (pi, fb) = l.frame_box(id).unwrap();
        assert_eq!(pi, 0);
        let p = &l.pages[0];
        let fr = fb.r;
        for ln in p.lines().filter(|ln| ln.story == BODY) {
            if ln.y < fr.bottom() + 5.0 && ln.y + ln.h > fr.y {
                assert!(ln.x >= fr.right() + 10.0 - 0.01, "Zeile im Rahmen: {} < {}", ln.x, fr.right());
            }
        }
        assert!(p.lines().any(|ln| ln.story == BODY && ln.y > fr.bottom() + 5.0 && ln.x < fr.x + 1.0), "Text unter dem Rahmen wieder volle Breite");
        let inner = p.lines().find(|ln| ln.story == fs).unwrap();
        assert!(fr.contains(inner.x, inner.y) && inner.root == fs);
        assert!(p.regions.iter().any(|r| r.kind == RegionKind::Frame(id) && r.story == fs));
        assert!(p.items.iter().any(|it| matches!(it, Item::Fill { color: 0xFFDDEEFF, .. })));
        // Reihenfolge: Rahmen vor dem Text liegt hinter den Zeilen
        let fi = p.items.iter().position(|it| matches!(it, Item::Frame(_))).unwrap();
        let li = p.items.iter().position(|it| matches!(it, Item::Line(l) if l.story == BODY)).unwrap();
        assert!(fi > li);
        // Kein Umlauf: Zeilen nur darüber/darunter
        let mut d2 = d.clone();
        d2.frames.get_mut(&id).unwrap().wrap = Wrap::None;
        let l = layout(&d2, &cx());
        let (_, fb) = l.frame_box(id).unwrap();
        for ln in l.pages[0].lines().filter(|ln| ln.story == BODY) {
            assert!(ln.y + ln.h <= fb.r.y + 0.01 || ln.y >= fb.r.bottom() - 0.01, "Zeile neben Rahmen ohne Umlauf");
        }
        // Als Zeichen
        let mut d3 = doc_with(vec![Para::with_text("Standard", "ab")]);
        let id3 = add_frame(&mut d3, 0, 1, Frame { kind: FrameKind::Image(Image::default()), w: 40.0, h: 30.0, ..Default::default() });
        let l = layout(&d3, &cx());
        let (_, fb) = l.frame_box(id3).unwrap();
        let ln = l.pages[0].lines().next().unwrap();
        assert!(fb.inline && (fb.r.bottom() - ln.base).abs() < 0.01 && ln.h >= 30.0);
        assert!((ln.xs[2] - ln.xs[1] - 40.0).abs() < 0.01);
        // Rahmen in sich selbst: kein Absturz
        let mut d4 = doc_with(vec![Para::with_text("Standard", "x")]);
        let s4 = d4.new_story("Rahmeninhalt");
        let id4 = d4.id();
        d4.frames.insert(id4, Frame { kind: FrameKind::Text { story: s4, cols: Columns::default() }, ..Default::default() });
        d4.story_mut(s4).para_mut(0).unwrap().insert_inline(0, Inline::Frame(id4), &Attr::default());
        d4.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Frame(id4), &Attr::default());
        let l = layout(&d4, &cx());
        assert!(l.frame_box(id4).is_some());
        // An der Seite verankert
        let mut d5 = doc_with(vec![Para::with_text("Standard", &text(30))]);
        let id5 = d5.id();
        d5.frames.insert(id5, Frame { kind: FrameKind::Image(Image::default()), anchor: Anchor::Page, page: 1, hrel: RelTo::Page, vrel: RelTo::Page, halign: HAlign::From, valign: VAlignF::From, x: 300.0, y: 50.0, wrap: Wrap::Through, ..Default::default() });
        let l = layout(&d5, &cx());
        let (pi, fb) = l.frame_box(id5).unwrap();
        assert_eq!((pi, fb.r.x, fb.r.y), (0, 300.0, 50.0));
    }

    #[test]
    fn zwei_spalten() {
        let mut d = doc_with((0..120).map(|i| Para::with_text("Standard", &format!("Absatz {i} {}", text(8)))).collect());
        let ps = d.styles.page_style_mut("Standard").unwrap();
        ps.p.cols = Columns { n: 2, gap: 20.0, sep: Border::solid(0.5, 0xFF000000), widths: Vec::new(), ..Default::default() };
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let p = &l.pages[0];
        assert_eq!(p.cols.len(), 2);
        assert!(p.cols[1].x >= p.cols[0].right() + 19.9);
        assert!(p.lines().any(|ln| ln.x >= p.cols[1].x - 0.01));
        for ln in p.lines() {
            assert!(ln.x + ln.w <= p.cols[0].right() + 0.01 || ln.x >= p.cols[1].x - 0.01, "Zeile über beide Spalten");
        }
        assert!(p.regions.iter().any(|r| r.kind == RegionKind::Body { col: 1 }));
        assert!(p.items.iter().any(|it| matches!(it, Item::Stroke { x0, .. } if *x0 > p.cols[0].right() && *x0 < p.cols[1].x)));
        // Lesereihenfolge: erste Spalte zuerst
        let ys: Vec<f32> = p.lines().map(|l| l.x).collect();
        let first_right = ys.iter().position(|x| *x >= p.cols[1].x - 0.01).unwrap();
        assert!(ys[first_right..].iter().all(|x| *x >= p.cols[1].x - 0.01));
    }

    #[test]
    fn bereich_mit_ausgeglichenen_spalten() {
        let mut paras: Vec<Para> = (0..20).map(|i| Para::with_text("Standard", &format!("Bereich {i}"))).collect();
        for p in &mut paras[2..18] {
            p.sec = 77;
        }
        let mut d = doc_with(paras);
        d.sections.insert(77, Section { name: "B".into(), cols: Columns { n: 2, ..Default::default() }, bg: 0xFFFFF0C0, ..Default::default() });
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let p = &l.pages[0];
        let xs: Vec<f32> = (2..18).map(|b| l.lines_of(BODY, b)[0].1.x).collect();
        let left = xs.iter().filter(|x| **x < p.body.x + 1.0).count();
        assert_eq!(left, 8, "Spalten nicht ausgeglichen: {xs:?}");
        let after = l.lines_of(BODY, 18)[0].1;
        let last_in = (2..18).map(|b| l.lines_of(BODY, b)[0].1).map(|ln| ln.y + ln.h).fold(0.0, f32::max);
        assert!(after.y >= last_in - 0.01 && after.x < p.body.x + 1.0);
        assert!(p.items.iter().any(|it| matches!(it, Item::Fill { color: 0xFFFFF0C0, .. })));
        // Ausgeblendeter Bereich
        d.sections.get_mut(&77).unwrap().hidden = true;
        let l = layout(&d, &cx());
        assert!(l.lines_of(BODY, 5).is_empty() && !l.lines_of(BODY, 18).is_empty());
        let l = layout(&d, &Cx { show_hidden: true, ..cx() });
        assert!(!l.lines_of(BODY, 5).is_empty());
    }

    #[test]
    fn listen_initialen_kasten_und_effekte() {
        let mut d = Doc::new();
        let mut p = Para::with_text("Standard", "Eintrag");
        p.p.list = Some(crate::ownwrite::style::LIST_NUMBER.into());
        let mut dc = Para::with_text("Standard", &text(80));
        dc.p.drop_cap = Some(DropCap { lines: 3, chars: 1, word: false, gap: 2.0 });
        let mut boxed1 = Para::with_text("Standard", "Kasten eins");
        boxed1.p.borders = Some(Borders::all(Border::solid(1.0, 0xFF000000), 3.0));
        boxed1.p.bg = Some(0xFF101010);
        let boxed2 = boxed1.clone();
        let caps = Para { runs: vec![Run::new("klein", Attr { p: CharProps { caps: Some(Caps::Small), ..Default::default() }, ..Default::default() }), Run::new("x", Attr { p: CharProps { pos: Some(VPos::Sup), ..Default::default() }, ..Default::default() }), Run::new("weg", Attr { p: CharProps { hidden: Some(true), ..Default::default() }, ..Default::default() })], ..Para::default() };
        d.stories.insert(BODY, Story::from_paras(vec![p, dc, boxed1, boxed2, caps]));
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        // Initiale: Folgezeilen eingerückt
        let dl = l.lines_of(BODY, 1);
        assert!(dl[1].1.x > dl[3].1.x + 5.0 && dl[2].1.x > dl[3].1.x + 5.0);
        assert!(dl[0].1.segs[0].size > 24.0 && dl[0].1.segs[0].dy > 0.0);
        // Gemeinsamer Kasten: eine Fläche, weiße Schrift
        let fills = l.pages[0].items.iter().filter(|it| matches!(it, Item::Fill { color: 0xFF101010, .. })).count();
        assert_eq!(fills, 1);
        assert_eq!(l.lines_of(BODY, 2)[0].1.segs[0].color, 0xFFFFFFFF);
        // Kapitälchen, Hochstellung, ausgeblendet
        let (_, cl) = l.lines_of(BODY, 4)[0];
        assert_eq!(cl.segs[0].text, "KLEIN");
        assert!(cl.segs[1].dy < 0.0 && cl.segs[1].size < 12.0);
        assert_eq!(cl.segs.len(), 2);
        assert_eq!(cl.xs[6], cl.xs[9]);
        // Änderungen: gelöschter Text nur bei show_changes
        let mut d = doc_with(vec![Para { runs: vec![Run::plain("a"), Run::new("bc", Attr { del: 5, ..Default::default() }), Run::new("d", Attr { ins: 6, ..Default::default() })], ..Para::default() }]);
        d.revs.push(Rev { id: 5, author: "A".into(), ..Default::default() });
        d.revs.push(Rev { id: 6, author: "B".into(), ..Default::default() });
        let l = layout(&d, &cx());
        let ln = l.pages[0].lines().next().unwrap();
        let del = ln.segs.iter().find(|s| s.del == 5).unwrap();
        assert_eq!((del.strike, del.color), (Strike::Single, rev_color(&d, 5)));
        let ins = ln.segs.iter().find(|s| s.ins == 6).unwrap();
        assert_eq!(ins.under, LineKind::Single);
        assert_ne!(rev_color(&d, 5), rev_color(&d, 6));
        let l = layout(&d, &Cx { show_changes: false, ..cx() });
        let ln = l.pages[0].lines().next().unwrap();
        assert!(ln.segs.iter().all(|s| s.del == 0));
        assert_eq!(ln.xs[1], ln.xs[3]);
    }

    #[test]
    fn seitenvorlagen_gespiegelt_und_nummern() {
        let mut d = doc_with((0..4).map(|i| Para::with_text("Standard", &format!("S{i}"))).collect());
        for b in 1..4 {
            d.story_mut(BODY).para_mut(b).unwrap().p.break_before = Some(Break::Page);
        }
        {
            let ps = d.styles.page_style_mut("Standard").unwrap();
            ps.p.layout = PageLayout::Mirrored;
            ps.p.ml = 80.0;
            ps.p.mr = 40.0;
            ps.p.num = NumKind::RomanLower;
        }
        d.story_mut(BODY).para_mut(2).unwrap().p.page_style = Some("Querformat".into());
        d.story_mut(BODY).para_mut(2).unwrap().p.page_number = Some(10);
        let l = layout(&d, &cx());
        assert_eq!(l.pages.len(), 4);
        assert_eq!(l.pages[0].body.x, 80.0);
        assert_eq!(l.pages[1].body.x, 40.0);
        assert!(l.pages[1].left && !l.pages[0].left);
        assert_eq!(l.pages[2].style, "Querformat");
        assert!(l.pages[2].w > l.pages[2].h);
        assert_eq!((l.pages[2].number, l.pages[3].number), (10, 11));
        // Erste Seite mit eigener Vorlage am Dokumentanfang
        let mut d = doc_with(vec![Para::with_text("Standard", "a")]);
        d.story_mut(BODY).para_mut(0).unwrap().p.page_style = Some("Erste Seite".into());
        let l = layout(&d, &cx());
        assert_eq!((l.pages.len(), l.pages[0].style.as_str()), (1, "Erste Seite"));
    }

    #[test]
    fn caret_hit_rundreise() {
        let mut d = Doc::new();
        let t = table(&mut d, 3, 2, &|r, c| format!("Zelle {r} {c} {}", text(r * 3)));
        let mut list = Para::with_text("Standard", "Listenpunkt mit etwas Text");
        list.p.list = Some(crate::ownwrite::style::LIST_BULLET.into());
        let mut paras = vec![Para::with_text("Standard", &text(60)), list, Para::with_text("Standard", "Danach")];
        paras[2].p.align = Some(Align::Center);
        d.stories.insert(BODY, Story::from_paras(paras));
        d.story_mut(BODY).blocks.insert(2, Block::table(t));
        let fs = d.new_story("Rahmeninhalt");
        d.story_mut(fs).para_mut(0).unwrap().insert(0, &text(12), &Attr::default());
        add_frame(&mut d, 3, 0, Frame { kind: FrameKind::Text { story: fs, cols: Columns::default() }, w: 120.0, h: 60.0, auto_h: true, anchor: Anchor::Para, wrap: Wrap::None, halign: HAlign::Right, ..Default::default() });
        d.story_mut(BODY).para_mut(3).unwrap().insert(1, "Text am Rahmen", &Attr::default());
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let mut n = 0;
        for (s, b) in d.reading_order() {
            let Some(p) = d.story(s).para(b) else { continue };
            for o in 0..=p.len() {
                let pos = Pos::new(s, b, o);
                let c = l.caret(pos).unwrap_or_else(|| panic!("kein Cursor für {pos:?}"));
                let h = l.hit(c.page, c.x + 0.01, c.y + c.h / 2.0).unwrap();
                let back = l.caret(h.pos).unwrap();
                assert!(h.pos == pos || (back.x - c.x).abs() < 0.02 && back.y == c.y, "{pos:?} → {:?}", h.pos);
                n += 1;
            }
        }
        assert!(n > 200);
    }

    #[test]
    fn zwischenspeicher_gleich_frischem_satz() {
        let mut d = doc_with((0..200).map(|i| Para::with_text("Textkörper", &format!("{i} {}", text(25 + i % 17)))).collect());
        let mut t = Doc::new();
        let tb = table(&mut t, 4, 3, &|r, c| format!("{r}{c}"));
        for (k, v) in t.stories {
            if k != BODY {
                d.stories.insert(k, v);
            }
        }
        d.next_id = t.next_id + 10;
        d.story_mut(BODY).blocks.insert(50, Block::table(tb));
        let mut e = Engine::new();
        let a = e.layout(&d, &cx());
        let fresh = layout(&d, &cx());
        assert_eq!(a.pages, fresh.pages);
        e.cache.hits = 0;
        let b = e.layout(&d, &cx());
        assert_eq!(b.pages, fresh.pages);
        assert!(e.cache.hits > 150, "Zwischenspeicher ungenutzt: {}", e.cache.hits);
        // Änderung in einem Absatz
        d.story_mut(BODY).para_mut(3).unwrap().insert(0, "Neu eingefügter längerer Text ", &Attr::default());
        let c = e.layout(&d, &cx());
        assert_eq!(c.pages, layout(&d, &cx()).pages);
        // Vorlagenänderung leert den Speicher
        d.styles.para.iter_mut().find(|s| s.name == "Textkörper").unwrap().c.size = Some(14.0);
        let c = e.layout(&d, &cx());
        assert_eq!(c.pages, layout(&d, &cx()).pages);
    }

    #[test]
    fn robust_bei_unsinnigen_werten() {
        let mut d = doc_with(vec![Para::with_text("Standard", &text(50)), Para::with_text("Standard", "")]);
        {
            let p = d.story_mut(BODY).para_mut(0).unwrap();
            p.p.indent_left = Some(f32::NAN);
            p.p.indent_right = Some(1.0e9);
            p.p.line_spacing = Some(LineSpacing::Fixed(-5.0));
            p.p.space_before = Some(f32::INFINITY);
            p.p.tabs = Some(vec![Tab { pos: f32::NAN, ..Default::default() }]);
        }
        let ps = d.styles.page_style_mut("Standard").unwrap();
        ps.p.w = 5.0;
        ps.p.ml = 1.0e6;
        ps.p.cols.n = 200;
        let mut t = Table::default();
        t.rows.push(Row { cells: vec![Cell { story: 999, cs: 50, rs: 9, ..Default::default() }], h: RowHeight::Fixed(f32::NAN), ..Default::default() });
        d.story_mut(BODY).blocks.insert(1, Block::table(t));
        let l = layout(&d, &cx());
        assert!(!l.pages.is_empty() && l.pages.len() < 5000);
        check_lines(&l);
        // Riesige Schrift: Inhalt höher als die Seite
        let mut d = doc_with(vec![Para { runs: vec![Run::new("Riesig", Attr { p: CharProps { size: Some(1500.0), ..Default::default() }, ..Default::default() })], ..Para::default() }, Para::with_text("Standard", "danach")]);
        d.story_mut(BODY).para_mut(1).unwrap().p.keep_together = Some(true);
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 1 && !l.lines_of(BODY, 1).is_empty());
    }

    #[test]
    fn steuerelemente_und_feldnamen() {
        let mut d = doc_with(vec![Para::with_text("Standard", "ab")]);
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(1, Inline::Control(Control { kind: ControlKind::Text, ..Default::default() }), &Attr::default());
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Field(Field::PageNumber { offset: 0 }), &Attr::default());
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Bookmark("m".into()), &Attr::default());
        let l = layout(&d, &cx());
        check_lines(&l);
        let p = &l.pages[0];
        let ib = p.items.iter().find_map(|it| match it { Item::Inline(b) => Some(b.clone()), _ => None }).expect("Steuerelement");
        assert_eq!((ib.r.w, ib.pos), (100.0, Pos::body(0, 3)));
        let ln = p.lines().next().unwrap();
        assert_eq!(ln.xs[0], ln.xs[1], "Textmarke ohne Breite");
        let f = ln.segs.iter().find(|s| s.field).unwrap();
        assert_eq!((f.text.as_str(), f.start, f.len), ("1", 1, 1));
        let l = layout(&d, &Cx { field_names: true, ..cx() });
        let ln = l.pages[0].lines().next().unwrap();
        assert_eq!(ln.segs.iter().find(|s| s.field).unwrap().text, "Seitennummer");
    }

    fn body_lines(l: &Layout) -> Vec<(usize, &Line)> {
        all_lines(l).into_iter().filter(|(_, ln)| ln.story == BODY).collect()
    }

    #[test]
    fn zeilennummern_position_intervall_und_trenner() {
        let mut d = doc_with((0..30).map(|i| Para::with_text("Standard", &format!("{i} {}", text(30)))).collect());
        d.set.line_numbers = true;
        d.set.line_numbers_every = 5;
        let l = layout(&d, &cx());
        let pg = &l.pages[0];
        let n = body_lines(&l).iter().filter(|(p, _)| *p == 0).count();
        assert!(n > 20);
        assert_eq!(pg.numbers.len(), n / 5);
        let first = &pg.numbers[0];
        assert_eq!(first.segs[0].text, "5");
        // links vom Textbereich, Grundlinie der fünften Zeile
        let fifth = pg.lines().filter(|ln| ln.story == BODY).nth(4).unwrap();
        assert!((first.base - fifth.base).abs() < 0.01);
        assert!(first.segs[0].x + first.segs[0].w <= pg.body.x - 10.0);
        // Nummern stören Cursor und Treffer nicht
        assert!(pg.items.iter().all(|it| !matches!(it, Item::Line(ln) if ln.segs.iter().any(|s| s.text == "5" && s.len == 0))));
        // rechts, römisch, Trenner
        d.set.line_num.pos = LineNumPos::Right;
        d.set.line_num.num = NumKind::RomanLower;
        d.set.line_num.sep = "·".into();
        d.set.line_num.sep_every = 1;
        let l = layout(&d, &cx());
        let pg = &l.pages[0];
        assert_eq!(pg.numbers.len(), n);
        assert_eq!(pg.numbers[4].segs[0].text, "v");
        assert_eq!(pg.numbers[0].segs[0].text, "·");
        assert!(pg.numbers.iter().all(|ln| ln.segs[0].x >= pg.body.right() + 10.0));
        // innen/außen auf linker Seite (Seite 2)
        d.set.line_num.pos = LineNumPos::Inner;
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 2 && l.pages[1].left);
        assert!(l.pages[1].numbers.iter().all(|ln| ln.segs[0].x >= l.pages[1].body.right()));
        assert!(l.pages[0].numbers.iter().all(|ln| ln.segs[0].x < l.pages[0].body.x));
        // im PDF/Vektor mitgezeichnet
        let ops = crate::ownwrite::render::page_ops(&d, &l, 0, &Default::default());
        let mut d2 = d.clone();
        d2.set.line_numbers = false;
        let l2 = layout(&d2, &cx());
        assert!(ops.len() > crate::ownwrite::render::page_ops(&d2, &l2, 0, &Default::default()).len());
    }

    #[test]
    fn zeilennummern_absatz_ausnehmen_neu_beginnen_und_je_seite() {
        let mut paras: Vec<Para> = (0..60).map(|i| Para::with_text("Standard", &format!("Zeile {i}"))).collect();
        paras[3].p.line_count = Some(false);
        paras[10].p.line_restart = Some(100);
        paras.insert(5, Para::with_text("Standard", ""));
        let mut d = doc_with(paras);
        d.set.line_numbers = true;
        d.set.line_numbers_every = 1;
        let l = layout(&d, &cx());
        let nums: Vec<String> = l.pages[0].numbers.iter().map(|ln| ln.segs[0].text.clone()).collect();
        // Absatz 3 ausgenommen: Nummern 1,2,3 dann Absatz 4 = 4
        assert_eq!(&nums[..4], &["1", "2", "3", "4"]);
        // Leerzeile mitgezählt (Standard), Absatz 10 (jetzt Block 11) beginnt bei 100
        let b11 = l.pages[0].numbers.iter().find(|ln| ln.b == 11).unwrap();
        assert_eq!(b11.segs[0].text, "100");
        d.set.line_num.count_empty = false;
        let l = layout(&d, &cx());
        assert!(l.pages[0].numbers.iter().all(|ln| ln.b != 5));
        // je Seite neu
        let mut d = doc_with((0..120).map(|i| Para::with_text("Standard", &format!("Zeile {i}"))).collect());
        d.set.line_numbers = true;
        d.set.line_numbers_every = 1;
        d.set.line_num.restart_page = true;
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 2);
        assert_eq!(l.pages[1].numbers[0].segs[0].text, "1");
        d.set.line_num.restart_page = false;
        let l = layout(&d, &cx());
        assert_ne!(l.pages[1].numbers[0].segs[0].text, "1");
        // Zeilen in Textrahmen: je Rahmen ab 1
        let mut d = doc_with(vec![Para::with_text("Standard", &text(40))]);
        let fs = d.new_story("Rahmeninhalt");
        d.story_mut(fs).para_mut(0).unwrap().insert(0, "Im Rahmen", &Attr::default());
        let id = add_frame(&mut d, 0, 0, Frame { kind: FrameKind::Text { story: fs, cols: Columns::default() }, w: 150.0, h: 60.0, anchor: Anchor::Para, wrap: Wrap::None, ..Default::default() });
        d.set.line_numbers = true;
        d.set.line_numbers_every = 1;
        let l = layout(&d, &cx());
        assert!(l.pages[0].numbers.iter().all(|ln| ln.root == BODY));
        d.set.line_num.count_frames = true;
        let l = layout(&d, &cx());
        let fl = l.pages[0].numbers.iter().find(|ln| ln.root == fs).unwrap();
        assert_eq!(fl.segs[0].text, "1");
        let (_, fb) = l.frame_box(id).unwrap();
        assert!(fl.segs[0].x < fb.r.x);
    }

    #[test]
    fn unterschneidung_im_satz() {
        let mut d = doc_with(vec![Para::with_text("Standard", "AVAVAVAV Tower")]);
        d.styles.para.iter_mut().find(|s| s.name == "Standard").unwrap().c.font = Some("OwnDraw Sans".into());
        let l = layout(&d, &cx());
        let ln = l.pages[0].lines().next().unwrap();
        let kerned = ln.xs[8] - ln.xs[0];
        assert!(ln.segs[0].kern);
        // aus: Zeichenformat ohne Unterschneidung
        d.styles.para.iter_mut().find(|s| s.name == "Standard").unwrap().c.kerning = Some(false);
        let l2 = layout(&d, &cx());
        let ln2 = l2.pages[0].lines().next().unwrap();
        let plain = ln2.xs[8] - ln2.xs[0];
        assert!(kerned < plain - 1.0, "{kerned} {plain}");
        assert!(!ln2.segs[0].kern);
        // Breite des Textstücks = Summe mit Paarwerten (so zeichnet auch render.rs)
        let sg = &ln.segs[0];
        let w = crate::ownwrite::fonts::width_kerned(sg.font, sg.text.trim_end(), sg.size);
        let trail = crate::ownwrite::fonts::advance(sg.font, ' ', sg.size) * (sg.text.len() - sg.text.trim_end().len()) as f32;
        assert!((sg.w - w - trail).abs() < 0.05, "{} vs {}", sg.w, w + trail);
    }

    #[test]
    fn blocksatz_letzte_zeile_und_einzelnes_wort() {
        let mk = |last: Align, single: bool, t: &str| {
            let mut p = Para::with_text("Standard", t);
            p.p.align = Some(Align::Justify);
            p.p.align_last = Some(last);
            p.p.justify_single = Some(single);
            let d = doc_with(vec![p]);
            let l = layout(&d, &cx());
            check_lines(&l);
            check_cover(&d, &l);
            l
        };
        let t = text(60);
        // zentriert
        let l = mk(Align::Center, false, &t);
        let last = l.pages[0].lines().last().unwrap().clone();
        let left = last.xs[0] - last.x;
        let right = last.x + last.w - last.segs.last().map(|s| s.x + crate::ownwrite::fonts::width(s.font, s.text.trim_end(), s.size)).unwrap();
        assert!(left > 5.0 && (left - right).abs() < 3.0, "{left} {right}");
        // Blocksatz in der letzten Zeile
        let l = mk(Align::Justify, false, &t);
        let last = l.pages[0].lines().last().unwrap();
        let end = last.segs.iter().rev().find(|s| !s.text.trim().is_empty()).unwrap();
        let we = end.x + crate::ownwrite::fonts::width(end.font, end.text.trim_end(), end.size);
        assert!((we - (last.x + last.w)).abs() < 0.6, "{we} vs {}", last.x + last.w);
        // einzelnes Wort: nur mit „strecken“
        let l = mk(Align::Justify, false, "Wort");
        let ln = l.pages[0].lines().next().unwrap();
        assert!(ln.xs[4] < ln.x + ln.w - 50.0);
        let l = mk(Align::Justify, true, "Wort");
        let ln = l.pages[0].lines().next().unwrap();
        assert!((ln.xs[4] - (ln.x + ln.w)).abs() < 0.6, "{} {}", ln.xs[4], ln.x + ln.w);
        assert!(ln.segs[0].spacing > 10.0);
        // Zeichner und Satz sind sich einig: letzter Buchstabe am rechten Rand
        let sg = &ln.segs[0];
        let mut pen = sg.x;
        let cs: Vec<char> = sg.text.chars().collect();
        for i in 0..3 {
            pen += crate::ownwrite::fonts::advance(sg.font, cs[i], sg.size) * sg.scale_x + sg.spacing;
            if sg.kern {
                pen += crate::ownwrite::fonts::kern(sg.font, cs[i], cs[i + 1], sg.size) * sg.scale_x;
            }
        }
        assert!((pen - ln.xs[3]).abs() < 0.05);
    }

    #[test]
    fn silbentrennung_parameter() {
        let words = vec!["Silbentrennungsmöglichkeiten"; 60].join(" ");
        let hy = |f: &dyn Fn(&mut ParaProps)| {
            let mut p = Para::with_text("Standard", &words);
            p.p.hyphenate = Some(true);
            f(&mut p.p);
            let d = doc_with(vec![p]);
            let l = layout(&d, &cx());
            check_lines(&l);
            check_cover(&d, &l);
            all_lines(&l).iter().map(|(_, ln)| ln.segs.last().is_some_and(|s| s.text == "-" && s.len == 0)).collect::<Vec<bool>>()
        };
        let base = hy(&|_| {});
        assert!(base.iter().filter(|h| **h).count() > 3);
        // Mindestwortlänge größer als das Wort: keine Trennung
        assert!(!hy(&|p| p.hyph_min_word = Some(40)).iter().any(|h| *h));
        // Großbuchstaben
        let mut p = Para::with_text("Standard", &vec!["SILBENTRENNUNGSMÖGLICHKEITEN"; 40].join(" "));
        p.p.hyphenate = Some(true);
        p.p.hyph_no_caps = Some(true);
        let l = layout(&doc_with(vec![p]), &cx());
        assert!(!all_lines(&l).iter().any(|(_, ln)| ln.segs.last().is_some_and(|s| s.text == "-" && s.len == 0)));
        // höchstens eine Trennung nacheinander
        let v = hy(&|p| p.hyph_max = Some(1));
        assert!(v.windows(2).all(|w| !(w[0] && w[1])));
        assert!(v.iter().any(|h| *h));
        // Zeichen am Zeilenende: Trennstrich nie früher als nach 6 Zeichen
        let mut p = Para::with_text("Standard", &words);
        p.p.hyphenate = Some(true);
        p.p.hyph_end = Some(6);
        p.p.hyph_start = Some(6);
        let d = doc_with(vec![p]);
        let l = layout(&d, &cx());
        let txt: Vec<char> = d.body().para(0).unwrap().text().chars().collect();
        for (_, ln) in all_lines(&l) {
            if ln.segs.last().is_some_and(|s| s.text == "-" && s.len == 0) {
                let ws = txt[..ln.end].iter().rposition(|c| *c == ' ').map(|i| i + 1).unwrap_or(0);
                assert!(ln.end - ws >= 6);
                let we = txt[ln.end..].iter().position(|c| *c == ' ').unwrap_or(txt.len() - ln.end);
                assert!(we >= 6);
            }
        }
        // Trennzone: großer Wert verhindert die Trennung
        assert!(hy(&|p| p.hyph_zone = Some(500.0)).iter().filter(|h| **h).count() < base.iter().filter(|h| **h).count());
    }

    #[test]
    fn erste_zeile_automatisch_einruecken() {
        let mut p = Para::with_text("Standard", &text(40));
        p.p.indent_auto = Some(true);
        p.p.indent_first = Some(100.0);
        let l = layout(&doc_with(vec![p]), &cx());
        let lines: Vec<&Line> = l.pages[0].lines().collect();
        // Einzug = Schriftgröße (12 pt), der eingestellte Wert zählt nicht
        assert!((lines[0].xs[0] - lines[1].xs[0] - 12.0).abs() < 0.01, "{} {}", lines[0].xs[0], lines[1].xs[0]);
    }

    #[test]
    fn zeilenumbruch_mit_leeren() {
        for (clear, expect_below) in [(BreakClear::None, false), (BreakClear::Left, true), (BreakClear::Right, false), (BreakClear::All, true)] {
            let mut d = doc_with(vec![Para::with_text("Standard", "kurz")]);
            {
                let p = d.story_mut(BODY).para_mut(0).unwrap();
                let a = Attr { p: CharProps { break_clear: Some(clear), ..Default::default() }, ..Default::default() };
                p.insert(4, &LINE_BREAK.to_string(), &a);
                p.insert(5, &text(20), &Attr::default());
            }
            let id = add_frame(&mut d, 0, 0, Frame { kind: FrameKind::Image(Image::default()), w: 150.0, h: 120.0, anchor: Anchor::Para, wrap: Wrap::After, halign: HAlign::Left, ..Default::default() });
            let l = layout(&d, &cx());
            check_lines(&l);
            check_cover(&d, &l);
            let (_, fb) = l.frame_box(id).unwrap();
            // Rahmenanker an Stelle 0: der Umbruch steht bei 5, die zweite Zeile beginnt bei 6
            let second = l.pages[0].lines().filter(|ln| ln.story == BODY).find(|ln| ln.start == 6).unwrap();
            assert_eq!(second.y >= fb.r.bottom() - 0.01, expect_below, "{clear:?}: {} {}", second.y, fb.r.bottom());
        }
    }

    #[test]
    fn weblayout_ohne_seiten() {
        let mut paras: Vec<Para> = (0..80).map(|i| Para::with_text("Standard", &format!("{i} {}", text(20)))).collect();
        paras[10].p.break_before = Some(Break::Page);
        let d = doc_with(paras);
        let l = layout(&d, &Cx { web: Some(400.0), ..cx() });
        check_lines(&l);
        check_cover(&d, &l);
        assert_eq!(l.pages.len(), 1);
        let pg = &l.pages[0];
        assert_eq!(pg.w, 400.0);
        let bottom = pg.lines().map(|ln| ln.y + ln.h).fold(0.0, f32::max);
        assert!(pg.h >= bottom && pg.h < bottom + 40.0, "{} {bottom}", pg.h);
        assert!(pg.lines().all(|ln| ln.x + ln.w <= 400.0 - 10.0));
        // schmaler = mehr Zeilen
        let l2 = layout(&d, &Cx { web: Some(250.0), ..cx() });
        assert!(l2.pages[0].lines().count() > pg.lines().count());
        // Engine merkt die Breite
        let mut e = Engine::new();
        let a = e.layout(&d, &Cx { web: Some(400.0), ..cx() }).pages[0].lines().count();
        let b = e.layout(&d, &Cx { web: Some(250.0), ..cx() }).pages[0].lines().count();
        assert!(b > a);
        assert!(e.layout(&d, &cx()).pages.len() > 1);
        // Unsinn
        for w in [f32::NAN, -5.0, 1.0e9, 0.0] {
            let l = layout(&d, &Cx { web: Some(w), ..cx() });
            assert_eq!(l.pages.len(), 1);
        }
    }

    #[test]
    fn registerhaltigkeit_zeilen_auf_raster() {
        let mut paras: Vec<Para> = Vec::new();
        for i in 0..40 {
            let mut p = Para::with_text(if i % 3 == 0 { "Überschrift 2" } else { "Textkörper" }, &format!("{i} {}", text(15 + i % 7)));
            p.p.register = Some(true);
            paras.push(p);
        }
        let mut d = doc_with(paras);
        d.styles.page_style_mut("Standard").unwrap().p.register = true;
        d.styles.page_style_mut("Standard").unwrap().p.register_style = "Textkörper".into();
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let rf = d.styles.para_style_fmt("Textkörper");
        let cf = d.styles.para_style_char("Textkörper");
        let (asc, desc) = crate::ownwrite::fonts::metrics(crate::ownwrite::fonts::FontKey::new(&cf.font, cf.bold, cf.italic), cf.size);
        let (pitch, rbase) = super::para::spaced(&rf.line_spacing, asc, desc);
        for (pi, ln) in body_lines(&l) {
            let top = l.pages[pi].body.y;
            let k = (ln.y - top) / pitch;
            assert!((k - k.round()).abs() < 1e-3, "Zeile nicht auf dem Raster: {k}");
            let kb = (ln.base - top - rbase) / pitch;
            assert!((kb - kb.round()).abs() < 1e-3, "Grundlinie nicht auf dem Raster: {kb}");
        }
        // ohne Seitenvorlagen-Schalter: kein Raster
        d.styles.page_style_mut("Standard").unwrap().p.register = false;
        let l = layout(&d, &cx());
        assert!(body_lines(&l).iter().any(|(pi, ln)| {
            let k = (ln.y - l.pages[*pi].body.y) / pitch;
            (k - k.round()).abs() > 1e-2
        }));
    }

    #[test]
    fn textgitter_zeilen_und_zeichen() {
        let mut d = doc_with((0..60).map(|i| Para::with_text("Standard", &format!("{i} {}", text(12)))).collect());
        {
            let ps = d.styles.page_style_mut("Standard").unwrap();
            ps.p.grid.mode = GridMode::Lines;
            ps.p.grid.lines = 30;
        }
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
        let pg = &l.pages[0];
        let g = pg.text_grid.as_ref().unwrap();
        assert!((g.pitch - pg.body.h / 30.0).abs() < 1e-3);
        assert!(g.show && !g.print);
        // höchstens 30 Zeilen je Seite, alle auf dem Raster
        assert!(pg.lines().filter(|ln| ln.story == BODY).count() <= 30);
        for (pi, ln) in body_lines(&l) {
            let k = (ln.y - l.pages[pi].body.y) / g.pitch;
            assert!((k - k.round()).abs() < 1e-3);
        }
        assert_eq!(g.strokes().len(), 31);
        // Absatz ohne „am Raster ausrichten“
        let mut d2 = d.clone();
        for b in 0..60 {
            d2.story_mut(BODY).para_mut(b).unwrap().p.snap_grid = Some(false);
        }
        let l2 = layout(&d2, &cx());
        assert!(l2.pages[0].lines().filter(|ln| ln.story == BODY).count() > 30);
        // Zeilen und Zeichen: breite Zeichen füllen Zellen
        let mut d3 = doc_with(vec![Para::with_text("Standard", "漢字かな漢字かな")]);
        {
            let ps = d3.styles.page_style_mut("Standard").unwrap();
            ps.p.grid.mode = GridMode::Chars;
            ps.p.grid.chars = 20;
            ps.p.grid.print = true;
        }
        let l3 = layout(&d3, &cx());
        let pg = &l3.pages[0];
        let cell = pg.body.w / 20.0;
        let ln = pg.lines().next().unwrap();
        for i in 0..8 {
            let w = ln.xs[i + 1] - ln.xs[i];
            assert!((w / cell - (w / cell).round()).abs() < 1e-3 && w > 0.0, "{w} {cell}");
        }
        assert!(pg.text_grid.as_ref().unwrap().char_w > 0.0);
        let ops = crate::ownwrite::render::page_ops(&d3, &l3, 0, &Default::default());
        assert!(!ops.is_empty());
    }

    #[test]
    fn satzoptionen_robust_bei_unsinn() {
        let mut p = Para::with_text("Standard", &format!("{}{LINE_BREAK}x", text(80)));
        p.p.hyphenate = Some(true);
        p.p.hyph_end = Some(0);
        p.p.hyph_start = Some(255);
        p.p.hyph_min_word = Some(0);
        p.p.hyph_max = Some(255);
        p.p.hyph_zone = Some(f32::NAN);
        p.p.align = Some(Align::Justify);
        p.p.align_last = Some(Align::Right);
        p.p.justify_single = Some(true);
        p.p.indent_auto = Some(true);
        p.p.register = Some(true);
        p.p.line_restart = Some(u32::MAX);
        let mut d = doc_with(vec![p, Para::with_text("Standard", ""), Para::with_text("Standard", "a")]);
        d.set.line_numbers = true;
        d.set.line_numbers_every = 0;
        d.set.line_num.dist = f32::NAN;
        d.set.line_num.sep = "\n".into();
        d.set.line_num.sep_every = 255;
        d.set.line_num.char_style = "gibt es nicht".into();
        for mode in [GridMode::Lines, GridMode::Chars] {
            let ps = d.styles.page_style_mut("Standard").unwrap();
            ps.p.register = true;
            ps.p.register_style = "gibt es nicht".into();
            ps.p.grid.mode = mode;
            ps.p.grid.lines = 0;
            ps.p.grid.chars = 0;
            let l = layout(&d, &cx());
            check_lines(&l);
            check_cover(&d, &l);
            let _ = crate::ownwrite::render::page_ops(&d, &l, 0, &Default::default());
        }
    }
    // ---------------------------------------------------------------- Paket 2: Zeichen, Absatz, Seite, Listen, Objekte

    fn fx_para(cp: CharProps, t: &str) -> Para {
        Para { runs: vec![Run::new(t, Attr { p: cp, ..Default::default() })], ..Para::default() }
    }

    #[test]
    fn zeicheneffekte_erreichen_das_textstueck() {
        let cp = CharProps { relief: Some(Relief::Raised), emphasis: Some(Emphasis::Circle), emphasis_below: Some(true), transparency: Some(40.0), char_border: Some(Border::solid(1.0, 0xFF112233)), char_border_pad: Some(3.0), char_border_shadow: Some(2.0), blink: Some(true), strike_color: Some(0xFFFF0000), overline_color: Some(0xFF00FF00), strike: Some(Strike::Single), overline: Some(LineKind::Single), ..Default::default() };
        let l = layout(&doc_with(vec![fx_para(cp, "Wort")]), &cx());
        let s = &l.pages[0].lines().next().unwrap().segs[0];
        assert_eq!((s.fx.relief, s.fx.emph, s.fx.emph_below), (Relief::Raised, Emphasis::Circle, true));
        assert!((s.fx.alpha - 0.6).abs() < 1e-5);
        assert_eq!((s.fx.border.color, s.fx.border_pad, s.fx.border_shadow, s.fx.blink), (0xFF112233, 3.0, 2.0, true));
        assert_eq!((s.fx.strike_color, s.fx.over_color), (0xFFFF0000, 0xFF00FF00));
        let (marks, r) = s.fx.emph_marks(s, 10.0);
        assert_eq!(marks.len(), 4);
        assert!(r > 0.0 && marks.iter().all(|m| m.1 > 10.0), "Betonung steht unter der Grundlinie");
        // ohne Effekte: Standardwerte
        let l = layout(&doc_with(vec![Para::with_text("Standard", "x")]), &cx());
        assert_eq!(l.pages[0].lines().next().unwrap().segs[0].fx.alpha, 1.0);
        // Unsinn stürzt nicht ab
        let bad = CharProps { transparency: Some(f32::NAN), char_border_pad: Some(f32::INFINITY), rotate: Some(45), ..Default::default() };
        let l = layout(&doc_with(vec![fx_para(bad, "x y")]), &cx());
        assert_eq!(l.pages[0].lines().next().unwrap().segs[0].fx.rot, 0);
    }

    #[test]
    fn gedrehter_text_macht_zeile_hoeher_oder_passt_sich_an() {
        let norm = layout(&doc_with(vec![Para::with_text("Standard", "Donaudampfschiff")]), &cx());
        let h0 = norm.pages[0].lines().next().unwrap().h;
        let rot = CharProps { rotate: Some(90), ..Default::default() };
        let l = layout(&doc_with(vec![fx_para(rot, "Donaudampfschiff")]), &cx());
        let ln = l.pages[0].lines().next().unwrap();
        let seg = &ln.segs[0];
        assert_eq!(seg.fx.rot, 90);
        assert!(ln.h > h0 * 3.0, "Zeile wächst auf die Wortlänge: {} vs {h0}", ln.h);
        assert!(seg.w < 20.0, "Wort belegt nur die Schrifthöhe in der Breite: {}", seg.w);
        let fit = CharProps { rotate: Some(270), rotate_fit: Some(true), ..Default::default() };
        let l = layout(&doc_with(vec![fx_para(fit, "Donaudampfschiff")]), &cx());
        let ln = l.pages[0].lines().next().unwrap();
        assert!((ln.h - h0).abs() < 0.5, "angepasst: Zeilenhöhe bleibt");
        check_lines(&l);
        // mehrere Wörter, Umbruch bleibt lückenlos
        let d = doc_with(vec![fx_para(CharProps { rotate: Some(90), ..Default::default() }, &text(40))]);
        let l = layout(&d, &cx());
        check_lines(&l);
        check_cover(&d, &l);
    }

    #[test]
    fn merkmale_ligatur_bruch_und_tabellenziffern() {
        let seg_text = |cp: CharProps, t: &str| -> (String, f32) {
            let l = layout(&doc_with(vec![fx_para(cp, t)]), &cx());
            let ln = l.pages[0].lines().next().unwrap();
            (ln.segs.iter().map(|s| s.text.as_str()).collect::<String>(), ln.segs.iter().map(|s| s.w).sum())
        };
        let (plain, _) = seg_text(CharProps::default(), "fish 1/2 flat");
        assert_eq!(plain, "fish 1/2 flat");
        let (t, _) = seg_text(CharProps { feat_liga: Some(true), ..Default::default() }, "fish flat");
        assert!(t.contains('\u{FB01}') && t.contains('\u{FB02}') && !t.contains("fi"), "{t:?}");
        let (t, _) = seg_text(CharProps { feat_frac: Some(true), ..Default::default() }, "x 1/2 und 3/4 und 21/2");
        assert!(t.contains('\u{BD}') && t.contains('\u{BE}') && t.contains("21/2"), "{t:?}");
        // Tabellenziffern: „111“ und „888“ gleich breit
        let tab = CharProps { feat_tabular: Some(true), ..Default::default() };
        let (_, w1) = seg_text(tab.clone(), "111");
        let (_, w8) = seg_text(tab, "888");
        assert!((w1 - w8).abs() < 0.01, "{w1} vs {w8}");
        let (_, p1) = seg_text(CharProps::default(), "111");
        let (_, p8) = seg_text(CharProps::default(), "888");
        assert!(p1 <= p8);
    }

    #[test]
    fn opentype_merkmale_im_satz_echt_und_nachgebildet() {
        use crate::ownwrite::otl;
        let segs = |cp: CharProps, t: &str| -> Vec<Seg> {
            let l = layout(&doc_with(vec![fx_para(cp, t)]), &cx());
            let ln = l.pages[0].lines().next().unwrap();
            check_lines(&l);
            ln.segs.clone()
        };
        let text = |v: &[Seg]| v.iter().map(|s| s.text.as_str()).collect::<String>();
        let office = |f: &str| CharProps { font: Some("OwnDraw Office".into()), font_features: Some(f.into()), ..Default::default() };
        // Mediävalziffern aus der GSUB-Tabelle: Ersatz-Glyphen im Privatbereich
        let t = text(&segs(office("onum"), "Jahr 2024"));
        assert!(t.starts_with("Jahr ") && t.chars().filter(|c| otl::char_glyph(*c).is_some()).count() == 4, "{t:?}");
        // dasselbe über den Schriftnamen
        let t2 = text(&segs(CharProps { font: Some("OwnDraw Office:onum".into()), ..Default::default() }, "Jahr 2024"));
        assert_eq!(t, t2);
        // ausgeschaltet bleibt alles beim Alten
        assert_eq!(text(&segs(office("onum=0"), "Jahr 2024")), "Jahr 2024");
        // Ligaturen aus der Schrift (fi wird eine Glyphe, i verschwindet)
        let t = text(&segs(office("liga"), "fish"));
        assert_eq!(t.chars().count(), 3, "{t:?}");
        // Hochgestellt aus der Schrift: andere Glyphen in voller Größe
        let v = segs(office("sups"), "x2");
        assert!(text(&v).chars().all(|c| otl::char_glyph(c).is_some()) && v.iter().all(|s| (s.size - 12.0).abs() < 0.01), "{:?}", text(&v));
        // Mono hat keine Kapitälchen: nachgebildet (Großbuchstaben, kleiner)
        let mono = |f: &str| CharProps { font: Some("OwnDraw Mono".into()), font_features: Some(f.into()), ..Default::default() };
        let v = segs(mono("smcp"), "Abc");
        assert_eq!(text(&v), "ABC");
        let big = v.iter().find(|s| s.text.contains('A')).unwrap().size;
        let small = v.iter().find(|s| s.text.contains('B')).unwrap().size;
        assert!(small < big * 0.9, "{small} vs {big}");
        // Hochstellung nachgebildet: kleiner und angehoben
        let v = segs(mono("sups"), "xy");
        assert!(v.iter().all(|s| s.size < 10.0 && s.dy < 0.0), "{:?}", v.iter().map(|s| (s.size, s.dy)).collect::<Vec<_>>());
        // Stilsätze, Alternativen und Unsinn stürzen nicht ab
        for f in ["ss01&ss02&ss03&ss04&salt=3&case&dlig&lnum&pnum&tnum&frac&subs&sups&c2sc", "zzzz&-liga&salt=65535"] {
            let _ = segs(office(f), "Fiffi 1/2 3/4 2024 ÄÖÜ ß AV To");
            let _ = segs(mono(f), "Fiffi 1/2");
        }
    }

    #[test]
    fn zweizeiliger_text_steht_halb_gross_uebereinander_mit_klammern() {
        let norm = layout(&doc_with(vec![Para::with_text("Standard", "ABCDEF")]), &cx());
        let sw = norm.pages[0].lines().next().unwrap().segs[0].size;
        let two = CharProps { two_lines: Some(true), two_brackets: Some(1), ..Default::default() };
        let l = layout(&doc_with(vec![fx_para(two, "ABCDEF")]), &cx());
        let ln = l.pages[0].lines().next().unwrap();
        let texts: Vec<&str> = ln.segs.iter().map(|s| s.text.as_str()).collect();
        assert!(texts.contains(&"ABC") && texts.contains(&"DEF"), "{texts:?}");
        assert!(texts.contains(&"(") && texts.contains(&")"), "Klammern: {texts:?}");
        let half = ln.segs.iter().find(|s| s.text == "ABC").unwrap();
        assert!((half.size - sw / 2.0).abs() < 0.01, "halbe Größe: {} vs {sw}", half.size);
        let (up, down) = (ln.segs.iter().find(|s| s.text == "ABC").unwrap(), ln.segs.iter().find(|s| s.text == "DEF").unwrap());
        assert!(up.dy < down.dy, "obere Zeile liegt über der unteren");
        check_lines(&l);
        // ohne Klammern, ungerade Länge, kein Absturz bei sehr langem Text
        let two = CharProps { two_lines: Some(true), ..Default::default() };
        let l = layout(&doc_with(vec![fx_para(two, "ABCDE")]), &cx());
        let t: Vec<String> = l.pages[0].lines().next().unwrap().segs.iter().map(|s| s.text.clone()).collect();
        assert!(t.contains(&"ABC".to_string()) && t.contains(&"DE".to_string()), "{t:?}");
        let d = doc_with(vec![fx_para(CharProps { two_lines: Some(true), two_brackets: Some(9), ..Default::default() }, &text(200))]);
        let l = layout(&d, &cx());
        check_lines(&l);
    }

    #[test]
    fn absatzumrandung_verbinden_oder_trennen() {
        let mk = |merge: bool| {
            let bd = Borders::all(Border::solid(1.0, 0xFF000000), 2.0);
            let p = |t: &str| Para { p: ParaProps { borders: Some(bd), border_merge: Some(merge), ..Default::default() }, ..Para::with_text("Standard", t) };
            let l = layout(&doc_with(vec![p("eins"), p("zwei")]), &cx());
            l.pages[0].items.iter().filter(|it| matches!(it, Item::Stroke { y0, y1, .. } if (y0 - y1).abs() < 0.01)).count()
        };
        assert_eq!(mk(true), 2, "ein Kasten: oben und unten");
        assert_eq!(mk(false), 4, "zwei Kästen");
    }

    #[test]
    fn bundsteg_oben_verkleinert_den_textbereich_von_oben() {
        let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
        let ps = d.styles.page_style_mut("Standard").unwrap();
        ps.p.gutter = 30.0;
        let (ml, mt) = (ps.p.ml, ps.p.mt);
        let l = layout(&d, &cx());
        assert!((l.pages[0].body.x - (ml + 30.0)).abs() < 0.01 && (l.pages[0].body.y - mt).abs() < 0.01);
        d.styles.page_style_mut("Standard").unwrap().p.gutter_pos = GutterPos::Top;
        let l = layout(&d, &cx());
        assert!((l.pages[0].body.x - ml).abs() < 0.01 && (l.pages[0].body.y - (mt + 30.0)).abs() < 0.01);
    }

    #[test]
    fn spaltentrennlinie_hoehe_und_lage() {
        let mut d = doc_with((0..120).map(|i| Para::with_text("Standard", &format!("Absatz {i} {}", text(8)))).collect());
        d.styles.page_style_mut("Standard").unwrap().p.cols = Columns { n: 2, gap: 20.0, sep: Border::solid(0.5, 0xFF000000), sep_h: 50.0, sep_pos: VAlign::Bottom, ..Default::default() };
        let l = layout(&d, &cx());
        let p = &l.pages[0];
        let (y0, y1) = p.items.iter().find_map(|it| match it {
            Item::Stroke { x0, y0, y1, .. } if *x0 > p.cols[0].right() && *x0 < p.cols[1].x => Some((*y0, *y1)),
            _ => None,
        }).unwrap();
        assert!((y1 - p.body.bottom()).abs() < 0.01 && ((y1 - y0) - p.body.h / 2.0).abs() < 0.01, "halbe Höhe, unten");
        let c = Columns { sep_h: 50.0, sep_pos: VAlign::Center, ..Default::default() };
        assert_eq!(c.sep_span(0.0, 100.0), (25.0, 75.0));
        assert_eq!(Columns { sep_h: f32::NAN, ..Default::default() }.sep_span(0.0, 10.0), (0.0, 10.0));
    }

    #[test]
    fn dezimaltabulator_mit_eigenem_zeichen() {
        let mk = |dec: Option<char>| {
            let mut p = Para::with_text("Standard", "\t12:34");
            p.p.tabs = Some(vec![Tab { pos: 100.0, kind: TabKind::Decimal, fill: None, dec }]);
            let l = layout(&doc_with(vec![p]), &cx());
            let ln = l.pages[0].lines().next().unwrap().clone();
            let s = ln.segs.iter().find(|s| s.text.starts_with("12")).unwrap().clone();
            (s.x - ln.x, crate::ownwrite::fonts::width(s.font, "12", s.size), crate::ownwrite::fonts::width(s.font, "12:34", s.size))
        };
        let (x, w12, _) = mk(Some(':'));
        assert!((x + w12 - 100.0).abs() < 0.5, "Doppelpunkt steht an der Tabulatorposition: {x} {w12}");
        let (x2, _, w_all) = mk(None);
        assert!((x2 + w_all - 100.0).abs() < 0.5, "ohne Dezimalzeichen: Zahl endet am Tabulator (Standard , .)");
    }

    #[test]
    fn initiale_mit_freiem_text_und_zeichenvorlage() {
        let mut p = Para::with_text("Standard", "Anfang des Textes mit mehreren Zeilen. ".repeat(12).as_str());
        p.p.drop_cap = Some(DropCap { lines: 3, chars: 1, word: false, gap: 2.0 });
        let d0 = doc_with(vec![p.clone()]);
        let l0 = layout(&d0, &cx());
        let big0 = l0.pages[0].lines().next().unwrap().segs[0].clone();
        assert_eq!(big0.text, "A");
        p.p.drop_text = Some("Zw".into());
        let l1 = layout(&doc_with(vec![p.clone()]), &cx());
        let big1 = &l1.pages[0].lines().next().unwrap().segs[0];
        assert_eq!(big1.text, "Zw", "frei gewählter Text");
        assert!(big1.size > 20.0);
        let mut d2 = doc_with(vec![p.clone()]);
        d2.styles.chr.push(crate::ownwrite::style::CharStyle { name: "Zierbuchstabe".into(), c: CharProps { color: Some(0xFFAA0000), bold: Some(true), ..Default::default() }, ..Default::default() });
        d2.story_mut(BODY).para_mut(0).unwrap().p.drop_style = Some("Zierbuchstabe".into());
        d2.story_mut(BODY).para_mut(0).unwrap().p.drop_text = None;
        let l2 = layout(&d2, &cx());
        let big2 = &l2.pages[0].lines().next().unwrap().segs[0];
        assert_eq!((big2.color, big2.font.bold), (0xFFAA0000, true), "Zeichenvorlage der Initiale");
        assert!(l2.pages[0].lines().skip(1).take(2).all(|ln| ln.segs.iter().all(|s| s.color != 0xFFAA0000)));
    }

    #[test]
    fn aufzaehlungszeichen_farbe_groesse_bild_und_tabposition() {
        use crate::ownwrite::style::LIST_BULLET;
        let mk = |f: &dyn Fn(&mut ListLevel)| {
            let mut d = doc_with(vec![Para::with_text("Standard", "Eintrag")]);
            d.story_mut(BODY).para_mut(0).unwrap().p.list = Some(LIST_BULLET.into());
            let ls = d.styles.list.iter_mut().find(|l| l.name == LIST_BULLET).unwrap();
            f(&mut ls.levels[0]);
            let l = layout(&d, &cx());
            let ln = l.pages[0].lines().next().unwrap().clone();
            let text_x = ln.segs.iter().find(|s| s.text == "Eintrag").unwrap().x;
            (ln.label.clone().unwrap(), text_x)
        };
        let (plain, x0) = mk(&|_| {});
        let (col, _) = mk(&|lv| lv.color = 0xFF00AA00);
        assert_eq!(col.color, 0xFF00AA00);
        let (big, _) = mk(&|lv| lv.rel_size = 200.0);
        assert!((big.size - plain.size * 2.0).abs() < 0.01 && big.w > plain.w);
        let (pic, _) = mk(&|lv| lv.image = "img/punkt.png".into());
        assert_eq!(pic.img.as_deref(), Some("img/punkt.png"));
        assert!(pic.text.is_empty() && (pic.w - pic.size).abs() < 0.01);
        let (_, xt) = mk(&|lv| lv.tab_at = 80.0);
        assert!(xt > x0 + 20.0, "Tabposition je Ebene verschiebt den Text der ersten Zeile: {xt} vs {x0}");
        let (nan, _) = mk(&|lv| lv.rel_size = f32::NAN);
        assert_eq!(nan.size, plain.size);
    }

    #[test]
    fn umlauf_nur_erster_absatz() {
        let mk = |first: bool| {
            let mut d = doc_with(vec![Para::with_text("Standard", "kurz"), Para::with_text("Standard", &text(120))]);
            let f = Frame { kind: FrameKind::Image(Image::default()), w: 150.0, h: 120.0, anchor: Anchor::Para, wrap: Wrap::After, halign: HAlign::Left, wrap_first: first, ..Default::default() };
            add_frame(&mut d, 0, 0, f);
            let l = layout(&d, &cx());
            let body = l.pages[0].body;
            let narrow = l.lines_of(BODY, 1).iter().any(|(_, ln)| ln.w < body.w - 50.0);
            narrow
        };
        assert!(mk(false), "mit Umlauf werden Zeilen des zweiten Absatzes schmaler");
        assert!(!mk(true), "nur der erste Absatz weicht aus");
    }

    #[test]
    fn senkrechte_ausrichtung_im_textrahmen() {
        let mk = |va: Option<VAlign>| {
            let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
            let fs = d.new_story("Rahmeninhalt");
            d.story_mut(fs).para_mut(0).unwrap().insert(0, "Inhalt", &Attr::default());
            let f = Frame { kind: FrameKind::Text { story: fs, cols: Columns::default() }, w: 120.0, h: 120.0, anchor: Anchor::Para, wrap: Wrap::None, content_valign: va, ..Default::default() };
            let id = add_frame(&mut d, 0, 0, f);
            let l = layout(&d, &cx());
            let (_, fb) = l.frame_box(id).unwrap();
            let ln = l.pages[0].lines().find(|ln| ln.story == fs).unwrap();
            ln.y - fb.r.y
        };
        let (top, mid, bot) = (mk(None), mk(Some(VAlign::Center)), mk(Some(VAlign::Bottom)));
        assert!(top < 1.0 && mid > 40.0 && mid < 70.0 && bot > 90.0, "{top} {mid} {bot}");
    }

    #[test]
    fn nicht_drucken_laesst_rahmen_im_druck_weg() {
        let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
        let f = Frame { kind: FrameKind::Image(Image::default()), w: 50.0, h: 50.0, anchor: Anchor::Para, no_print: true, ..Default::default() };
        let id = add_frame(&mut d, 0, 0, f);
        assert!(layout(&d, &cx()).frame_box(id).is_some(), "am Bildschirm sichtbar");
        let l = layout(&d, &Cx { print: true, ..cx() });
        assert!(l.frame_box(id).is_none(), "im Druck weggelassen");
        d.frames.get_mut(&id).unwrap().no_print = false;
        assert!(layout(&d, &Cx { print: true, ..cx() }).frame_box(id).is_some());
    }

    #[test]
    fn verankerung_am_rahmen_bezieht_sich_auf_den_textrahmen() {
        let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
        let fs = d.new_story("Rahmeninhalt");
        d.story_mut(fs).para_mut(0).unwrap().insert(0, "Text", &Attr::default());
        let host = Frame { kind: FrameKind::Text { story: fs, cols: Columns::default() }, w: 200.0, h: 120.0, anchor: Anchor::Para, wrap: Wrap::None, ..Default::default() };
        let hid = add_frame(&mut d, 0, 0, host);
        let child = Frame { kind: FrameKind::Image(Image::default()), w: 40.0, h: 30.0, anchor: Anchor::Frame, hrel: RelTo::PageText, vrel: RelTo::PageText, halign: HAlign::Right, valign: VAlignF::Bottom, wrap: Wrap::Through, ..Default::default() };
        let cid = d.id();
        d.frames.insert(cid, child);
        d.story_mut(fs).para_mut(0).unwrap().insert_inline(0, Inline::Frame(cid), &Attr::default());
        let l = layout(&d, &cx());
        let (_, h) = l.frame_box(hid).unwrap();
        let (_, c) = l.frame_box(cid).unwrap();
        assert!((c.r.right() - h.r.right()).abs() < 0.01 && (c.r.bottom() - h.r.bottom()).abs() < 0.01, "{:?} in {:?}", c.r, h.r);
    }

    #[test]
    fn getrennte_listeninstanzen_zaehlen_ueber_text_hinweg() {
        use crate::ownwrite::style::LIST_NUMBER;
        let mut ps: Vec<Para> = ["a", "Text", "b"].iter().map(|t| Para::with_text("Standard", t)).collect();
        ps[0].p.list = Some(LIST_NUMBER.into());
        ps[2].p.list = Some(LIST_NUMBER.into());
        let l = layout(&doc_with(ps.clone()), &cx());
        assert_eq!(l.lines_of(BODY, 2)[0].1.label.as_ref().unwrap().text, "1.");
        ps[0].list_id = 7;
        ps[2].list_id = 7;
        let l = layout(&doc_with(ps), &cx());
        assert_eq!(l.lines_of(BODY, 2)[0].1.label.as_ref().unwrap().text, "2.");
    }

    #[test]
    #[ignore]
    fn zeitmessung_3000_absaetze() {
        let d = doc_with((0..3000).map(|i| Para::with_text("Textkörper", &format!("{i} {}", text(30 + i % 23)))).collect());
        let t0 = std::time::Instant::now();
        let mut e = Engine::new();
        let l = e.layout(&d, &cx());
        let first = t0.elapsed();
        let mut d2 = d.clone();
        d2.story_mut(BODY).para_mut(1500).unwrap().insert(3, "x", &Attr::default());
        let t1 = std::time::Instant::now();
        let l2 = e.layout(&d2, &cx());
        let again = t1.elapsed();
        let t2 = std::time::Instant::now();
        for _ in 0..10 {
            let _ = e.layout(&d2, &cx());
        }
        eprintln!("unverändert im Mittel {:?}", t2.elapsed() / 10);
        let lines: usize = l.pages.iter().map(|p| p.lines().count()).sum();
        let segs: usize = l.pages.iter().flat_map(|p| p.lines()).map(|l| l.segs.len()).sum();
        eprintln!("{lines} Zeilen, {segs} Textstücke");
        eprintln!("3000 Absätze, {} Seiten: erster Satz {first:?}, nach Tippen {again:?}", l.pages.len());
        assert_eq!(l2.pages.len(), l.pages.len());
    }

    fn seg_texts(l: &Layout, b: usize) -> Vec<String> {
        l.lines_of(BODY, b).iter().flat_map(|(_, ln)| ln.segs.iter().map(|s| s.text.clone())).collect()
    }

    #[test]
    fn versteckter_absatz_und_bereich_mit_bedingung() {
        let mut d = doc_with(vec![Para::with_text("Standard", "A"), Para::with_text("Standard", "B"), Para::with_text("Standard", "C")]);
        d.story_mut(BODY).para_mut(1).unwrap().insert_inline(0, Inline::Field(Field::HiddenPara { cond: String::new() }), &Attr::default());
        let l = layout(&d, &cx());
        assert!(l.lines_of(BODY, 1).is_empty() && !l.lines_of(BODY, 2).is_empty());
        let l = layout(&d, &Cx { show_hidden: true, ..cx() });
        assert!(!l.lines_of(BODY, 1).is_empty());
        // Bedingung nicht erfüllt: Absatz bleibt
        d.story_mut(BODY).para_mut(1).unwrap().insert_inline(0, Inline::Field(Field::HiddenPara { cond: "1 > 2".into() }), &Attr::default());
        let mut d2 = d.clone();
        d2.story_mut(BODY).para_mut(1).unwrap().delete(1, 2);
        let l = layout(&d2, &cx());
        assert!(!l.lines_of(BODY, 1).is_empty());
        // Bereich mit Bedingung
        let mut d = doc_with(vec![Para::with_text("Standard", "A"), Para::with_text("Standard", "B"), Para::with_text("Standard", "C")]);
        d.story_mut(BODY).para_mut(1).unwrap().sec = 5;
        d.sections.insert(5, Section { name: "S".into(), cond: "1 == 1".into(), ..Default::default() });
        let l = layout(&d, &cx());
        assert!(l.lines_of(BODY, 1).is_empty() && !l.lines_of(BODY, 2).is_empty());
        d.sections.get_mut(&5).unwrap().cond = "1 == 2".into();
        let l = layout(&d, &cx());
        assert!(!l.lines_of(BODY, 1).is_empty());
    }

    #[test]
    fn bereich_sammelt_fussnoten_am_ende() {
        let mut d = doc_with(vec![Para::with_text("Standard", "Vor"), Para::with_text("Standard", "Im Bereich"), Para::with_text("Standard", "Nach")]);
        d.story_mut(BODY).para_mut(1).unwrap().sec = 9;
        d.sections.insert(9, Section { name: "N".into(), foot_end: true, ..Default::default() });
        let id = add_note(&mut d, 1, 2, "Notentext im Bereich", false);
        let l = layout(&d, &cx());
        check_lines(&l);
        let ns = d.notes[&id].story;
        let p = &l.pages[0];
        let ln = p.lines().find(|ln| ln.story == ns).expect("Notenzeile");
        let after = l.lines_of(BODY, 2)[0].1;
        assert!(ln.y < after.y, "Note nicht am Bereichsende");
        assert!(ln.y > l.lines_of(BODY, 1)[0].1.y);
    }

    #[test]
    fn seitenvariable_kombinierte_zeichen_versteckte_textmarke() {
        let mut d = footer_doc(3);
        let fs = d.styles.page_style("Standard").unwrap().p.footer.story;
        let n = d.story(fs).para(0).unwrap().len();
        d.story_mut(fs).para_mut(0).unwrap().insert_inline(n, Inline::Field(Field::PageVarGet), &Attr::default());
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Field(Field::PageVarSet { on: true, offset: 0 }), &Attr::default());
        let l = layout(&d, &cx());
        let got: Vec<String> = l.pages.iter().map(|p| p.lines().find(|ln| ln.story == fs).unwrap().segs.iter().filter(|s| s.field).last().unwrap().text.clone()).collect();
        assert_eq!(got, ["1", "2", "3"]);
        // Kombinierte Zeichen: zwei Zeilen übereinander
        let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(1, Inline::Field(Field::Combined { text: "abcd".into() }), &Attr::default());
        let l = layout(&d, &cx());
        let segs: Vec<&Seg> = l.lines_of(BODY, 0)[0].1.segs.iter().collect();
        let top = segs.iter().find(|s| s.text == "ab").expect("obere Hälfte");
        let bot = segs.iter().find(|s| s.text == "cd").expect("untere Hälfte");
        assert!(top.dy < bot.dy && (top.size - bot.size).abs() < 0.01);
        // Ausgeblendete Textmarke
        let mut d = doc_with(vec![Para::with_text("Standard", "offen ")]);
        let p = d.story_mut(BODY).para_mut(0).unwrap();
        p.insert_inline(6, Inline::Bookmark("m".into()), &Attr::default());
        p.insert(7, "geheim", &Attr::default());
        p.insert_inline(13, Inline::BookmarkEnd("m".into()), &Attr::default());
        p.insert(14, " Ende", &Attr::default());
        assert!(seg_texts(&layout(&d, &cx()), 0).concat().contains("geheim"));
        d.bookmark_props.insert("m".into(), BookmarkProps { hidden: true, ..Default::default() });
        let t = seg_texts(&layout(&d, &cx()), 0).concat();
        assert!(!t.contains("geheim") && t.contains("Ende"), "{t}");
        d.bookmark_props.insert("m".into(), BookmarkProps { hidden: true, cond: "1 == 2".into(), ..Default::default() });
        assert!(seg_texts(&layout(&d, &cx()), 0).concat().contains("geheim"));
    }

    // ---------------------------------------------------------------- Q1: Schreibrichtung, senkrechter Text, Verkettung, Kontur, Schatten, Noten

    fn rtl_para(t: &str) -> Para {
        let mut p = Para::with_text("Standard", t);
        p.p.dir = Some(TextDir::Rtl);
        p
    }

    #[test]
    fn absatz_von_rechts_nach_links() {
        let d = doc_with(vec![rtl_para("שלום עולם"), Para::with_text("Standard", "abc שלום def")]);
        let l = layout(&d, &cx());
        let (_, ln) = l.lines_of(BODY, 0)[0];
        // Absatz rechts-nach-links: erstes Zeichen rechts, am rechten Rand (Ausrichtung „Anfang“)
        assert!(ln.xs[0] > ln.xs[ln.xs.len() - 1], "{:?}", ln.xs);
        let body = l.pages[0].body;
        assert!((ln.xs[0] - body.right()).abs() < 2.0, "Anfang rechts: {} vs {}", ln.xs[0], body.right());
        assert!(l.line_rtl(Pos::new(BODY, 0, 0)));
        // optisch nach links = logisch weiter
        assert_eq!(l.visual_move(Pos::new(BODY, 0, 0), -1), Some(Pos::new(BODY, 0, 1)));
        // gemischter Text im Links-nach-rechts-Absatz: das hebräische Wort steht umgekehrt
        let (_, ln) = l.lines_of(BODY, 1)[0];
        assert!(ln.xs[0] < ln.xs[4], "lateinisch vorn");
        assert!(ln.xs[4] > ln.xs[7], "hebräisch umgekehrt: {:?}", ln.xs);
        assert!(ln.xs[9] > ln.xs[4], "lateinisch dahinter");
        assert!(!l.line_rtl(Pos::new(BODY, 1, 0)));
        // Auswahl über ein gemischtes Stück liefert Flächen ohne Absturz
        assert!(!l.sel_rects(Pos::new(BODY, 1, 2), Pos::new(BODY, 1, 6)).is_empty());
        // Treffer: Klick rechts im RTL-Absatz trifft den Anfang
        let h = l.hit(0, body.right() - 1.0, ln.y + 2.0).unwrap();
        let _ = h;
        // Seitenvorlage rechts-nach-links vererbt sich
        let mut d = doc_with(vec![Para::with_text("Standard", "שלום")]);
        let mut ps = d.styles.page_or_default("Standard").clone();
        ps.p.dir = TextDir::Rtl;
        if let Some(x) = d.styles.page_style_mut("Standard") {
            *x = ps;
        }
        let l = layout(&d, &cx());
        let (_, ln) = l.lines_of(BODY, 0)[0];
        assert!(ln.xs[0] > ln.xs[ln.xs.len() - 1]);
    }

    #[test]
    fn senkrechte_zelle_und_textrahmen() {
        let mut d = doc_with(vec![Para::with_text("Standard", "vor")]);
        let pos = crate::ownwrite::table::insert_table(&mut d, Pos::new(BODY, 0, 3), 1, 2, &crate::ownwrite::table::TableOpts::default());
        let tb = (0..d.story(BODY).blocks.len()).find(|b| matches!(d.story(BODY).blocks[*b], Block::Table(_))).unwrap();
        let cs = {
            let t = d.table_mut(BODY, tb).unwrap();
            t.rows[0].cells[0].p.rot = 270;
            t.rows[0].cells[0].story
        };
        d.story_mut(cs).para_mut(0).unwrap().insert(0, "Senkrecht", &Attr::default());
        let _ = pos;
        let l = layout(&d, &cx());
        let pg = &l.pages[0];
        assert!(!pg.rots.is_empty(), "gedrehte Gruppe");
        let z = &pg.rots[0];
        assert!((z.deg - 90.0).abs() < 0.01);
        assert!(z.r.h > z.r.w, "hochkant: {:?}", z.r);
        assert!(l.caret_zone(Pos::new(cs, 0, 2)).is_some());
        // Treffer in der gedrehten Zelle landen in deren Text
        let (cx0, cy0) = (z.r.x + z.r.w / 2.0, z.r.y + z.r.h / 2.0);
        let h = l.hit(0, cx0, cy0).unwrap();
        assert_eq!(h.pos.s, cs);
        // Textrahmen senkrecht
        let mut d = doc_with(vec![Para::with_text("Standard", &text(20))]);
        let fs = d.new_story("Rahmeninhalt");
        d.story_mut(fs).para_mut(0).unwrap().insert(0, "Oben nach unten", &Attr::default());
        let f = Frame { kind: FrameKind::Text { story: fs, cols: Columns::default() }, w: 60.0, h: 200.0, anchor: Anchor::Para, vertical: true, ..Default::default() };
        add_frame(&mut d, 0, 0, f);
        let l = layout(&d, &cx());
        assert!(l.pages[0].rots.iter().any(|z| z.story == fs));
    }

    #[test]
    fn senkrechter_absatz_wird_gedreht_gesetzt() {
        let mut d = doc_with(vec![Para::with_text("Standard", "vor"), Para::with_text("Standard", &text(30)), Para::with_text("Standard", "nach")]);
        d.story_mut(BODY).para_mut(1).unwrap().p.dir = Some(TextDir::Ttb);
        let l = layout(&d, &cx());
        // der senkrechte Absatz steht auf einer eigenen Seite
        let pi = l.pages.iter().position(|p| p.rots.iter().any(|z| z.story == BODY)).expect("gedrehte Gruppe");
        assert!(pi >= 1);
        let pg = &l.pages[pi];
        let z = pg.rots.iter().find(|z| z.story == BODY).unwrap();
        assert!((z.deg - 90.0).abs() < 0.01);
        // die Spalte ist so hoch wie der Textbereich, nicht breiter als die Seite
        assert!(z.r.h > z.r.w, "hochkant: {:?}", z.r);
        assert!(z.r.right() <= pg.body.right() + 1.0, "{:?} {:?}", z.r, pg.body);
        // der Text davor und danach bleibt waagerecht und erscheint nicht in der Gruppe
        let (_, vor) = l.lines_of(BODY, 0)[0];
        assert!(vor.w > 5.0);
        assert!(l.caret_zone(Pos::new(BODY, 1, 3)).is_some());
        assert!(l.caret_zone(Pos::new(BODY, 0, 1)).is_none());
        let (cx0, cy0) = (z.r.x + z.r.w / 2.0, z.r.y + z.r.h / 2.0);
        assert_eq!(l.hit(pi, cx0, cy0).unwrap().pos.b, 1);
    }

    #[test]
    fn senkrechte_seitenvorlage_und_bereich() {
        // Seitenvorlage: alle Absätze senkrecht, viel Text läuft auf weitere Seiten
        let mut d = doc_with((0..40).map(|_| Para::with_text("Standard", &text(60))).collect());
        if let Some(x) = d.styles.page_style_mut("Standard") {
            x.p.dir = TextDir::Ttb;
        }
        let l = layout(&d, &cx());
        assert!(l.pages.len() >= 2, "{}", l.pages.len());
        assert!(l.pages.iter().all(|p| p.rots.iter().any(|z| z.story == BODY)));
        // Bereich: nur sein Inhalt ist senkrecht
        let mut d = doc_with(vec![Para::with_text("Standard", "waagerecht"), Para::with_text("Standard", "senkrecht")]);
        let id = d.id();
        d.sections.insert(id, Section { name: "S".into(), dir: TextDir::Ttb, ..Default::default() });
        d.story_mut(BODY).para_mut(1).unwrap().sec = id;
        let l = layout(&d, &cx());
        assert_eq!(l.pages.iter().map(|p| p.rots.len()).sum::<usize>(), 1);
        assert!(l.caret_zone(Pos::new(BODY, 0, 2)).is_none());
        assert!(l.caret_zone(Pos::new(BODY, 1, 2)).is_some());
        // ausdrücklich waagerecht im senkrechten Bereich bleibt waagerecht
        d.story_mut(BODY).para_mut(1).unwrap().p.dir = Some(TextDir::Ltr);
        assert!(layout(&d, &cx()).pages.iter().all(|p| p.rots.is_empty()));
    }

    #[test]
    fn verkettete_rahmen_fliessen_weiter() {
        let mut d = doc_with(vec![Para::with_text("Standard", "Text"), Para::with_text("Standard", "mehr")]);
        let sa = d.new_story("Rahmeninhalt");
        d.story_mut(sa).para_mut(0).unwrap().insert(0, &text(120), &Attr::default());
        let sb = d.new_story("Rahmeninhalt");
        let fa = Frame { kind: FrameKind::Text { story: sa, cols: Columns::default() }, w: 150.0, h: 60.0, anchor: Anchor::Para, wrap: Wrap::None, ..Default::default() };
        let fb = Frame { kind: FrameKind::Text { story: sb, cols: Columns::default() }, w: 150.0, h: 300.0, anchor: Anchor::Para, wrap: Wrap::None, ..Default::default() };
        let a = add_frame(&mut d, 0, 0, fa);
        let b = add_frame(&mut d, 1, 0, fb);
        assert!(crate::ownwrite::frames::chain(&mut d, a, b));
        let l = layout(&d, &cx());
        let (_, ra) = l.frame_box(a).unwrap();
        let (_, rb) = l.frame_box(b).unwrap();
        let lines: Vec<&Line> = l.pages.iter().flat_map(|p| p.lines()).filter(|ln| ln.story == sa).collect();
        assert!(lines.iter().any(|ln| ra.r.contains(ln.x + 1.0, ln.y + 1.0)), "Anfang im ersten Rahmen");
        assert!(lines.iter().any(|ln| rb.r.contains(ln.x + 1.0, ln.y + 1.0)), "Fortsetzung im zweiten Rahmen");
        assert!(lines.iter().all(|ln| ln.y + ln.h <= ra.r.bottom() + 0.5 || ln.y >= rb.r.y - 0.5), "nichts übersteht den ersten Rahmen");
        // ganzer Text gesetzt
        let ends: Vec<usize> = lines.iter().map(|ln| ln.end).collect();
        assert_eq!(ends.iter().max().copied(), Some(d.story(sa).para(0).unwrap().len()));
    }

    #[test]
    fn umlauf_kontur_gibt_mehr_platz() {
        let mk = |contour: bool| {
            let mut d = doc_with(vec![Para::with_text("Standard", &text(300))]);
            let f = Frame { kind: FrameKind::Shape { shape: ShapeKind::Ellipse, fill: 0xFF000000, stroke: 0, sw: 0.0, story: 0 }, w: 200.0, h: 200.0, anchor: Anchor::Para, wrap: Wrap::Parallel, halign: HAlign::Center, contour, ..Default::default() };
            let id = add_frame(&mut d, 0, 0, f);
            let l = layout(&d, &cx());
            let (_, fb) = l.frame_box(id).unwrap();
            let r = fb.r;
            let w: f32 = l.pages[0].lines().filter(|ln| ln.story == BODY && ln.y >= r.y && ln.y + ln.h <= r.y + r.h * 0.25).map(|ln| ln.xs.last().copied().unwrap_or(0.0) - ln.xs[0]).sum();
            (w, l.pages[0].lines().count())
        };
        let (rect, _) = mk(false);
        let (cont, _) = mk(true);
        assert!(cont > rect + 1.0, "Kontur {cont} gegen Rechteck {rect}");
    }

    #[test]
    fn schatten_der_umrandung() {
        let mut p = Para::with_text("Standard", "Mit Schatten");
        let mut bd = Borders::all(Border::solid(1.0, 0xFF000000), 2.0);
        bd.shadow = 4.0;
        p.p.borders = Some(bd);
        let d = doc_with(vec![p]);
        let l = layout(&d, &cx());
        assert!(l.pages[0].items.iter().any(|it| matches!(it, Item::Fill { color: 0xFF808080, .. })), "Schattenstreifen");
        // Seitenumrandung mit Schatten
        let mut d = doc_with(vec![Para::with_text("Standard", "x")]);
        if let Some(ps) = d.styles.page_style_mut("Standard") {
            ps.p.borders = Borders::all(Border::solid(1.0, 0xFF000000), 0.0);
            ps.p.borders.shadow = 3.0;
            ps.p.borders.shadow_color = 0xFF112233;
        }
        let l = layout(&d, &cx());
        assert!(l.pages[0].items.iter().any(|it| matches!(it, Item::Fill { color: 0xFF112233, .. })));
    }

    fn note_labels(l: &Layout, d: &Doc) -> Vec<(usize, String)> {
        let mut v = Vec::new();
        for (pi, p) in l.pages.iter().enumerate() {
            for ln in p.lines() {
                if d.notes.values().any(|n| n.story == ln.story) && ln.first {
                    if let Some(lb) = &ln.label {
                        v.push((pi, lb.text.clone()));
                    }
                }
            }
        }
        v
    }

    #[test]
    fn fussnoten_je_seite_kapitel_und_dokumentende() {
        // je Seite neu
        let mut b = Para::with_text("Standard", "Zweite Seite");
        b.p.break_before = Some(Break::Page);
        let mut d = doc_with(vec![Para::with_text("Standard", "Erste Seite"), b]);
        add_note(&mut d, 0, 0, "eins", false);
        add_note(&mut d, 0, 0, "zwei", false);
        add_note(&mut d, 1, 0, "drei", false);
        d.set.footnotes.per_page = true;
        let l = layout(&d, &cx());
        let labs = note_labels(&l, &d);
        assert!(labs.contains(&(1, "1".to_string())), "{labs:?}");
        assert!(labs.iter().filter(|x| x.0 == 0).count() == 2);
        // je Kapitel neu
        let mut d = doc_with(vec![Para::with_text("Überschrift 1", "Kapitel A"), Para::with_text("Standard", "Text"), Para::with_text("Überschrift 1", "Kapitel B"), Para::with_text("Standard", "Text")]);
        add_note(&mut d, 1, 0, "a", false);
        add_note(&mut d, 1, 0, "b", false);
        add_note(&mut d, 3, 0, "c", false);
        d.set.footnotes.per_chapter = true;
        let l = layout(&d, &cx());
        let labs: Vec<String> = note_labels(&l, &d).into_iter().map(|x| x.1).collect();
        assert_eq!(labs.iter().filter(|x| *x == "1").count(), 2, "{labs:?}");
        // am Dokumentende
        let mut d = doc_with(vec![Para::with_text("Standard", "Text")]);
        let id = add_note(&mut d, 0, 4, "am Ende", false);
        d.set.footnotes.at_end = true;
        let l = layout(&d, &cx());
        assert_eq!(l.pages.len(), 2);
        let ns = d.notes[&id].story;
        assert!(l.pages[1].lines().any(|ln| ln.story == ns));
        assert!(!l.pages[0].lines().any(|ln| ln.story == ns));
    }

    #[test]
    fn lange_fussnote_wird_fortgesetzt() {
        let mut paras: Vec<Para> = (0..30).map(|i| Para::with_text("Standard", &format!("Zeile {i}"))).collect();
        paras.push(Para::with_text("Standard", "Ende"));
        let mut d = doc_with(paras);
        let id = add_note(&mut d, 20, 0, &text(900), false);
        d.set.footnotes.cont_on = true;
        let l = layout(&d, &cx());
        let ns = d.notes[&id].story;
        let pages: Vec<usize> = l.pages.iter().enumerate().filter(|(_, p)| p.lines().any(|ln| ln.story == ns)).map(|(i, _)| i).collect();
        assert!(pages.len() >= 2, "Note auf mehreren Seiten: {pages:?}");
        let notice = |p: &Page, t: &str| p.numbers.iter().any(|ln| ln.segs.iter().any(|s| s.text.contains(t)));
        assert!(notice(&l.pages[pages[0]], "Fortsetzung auf"), "Hinweis am Seitenende");
        assert!(notice(&l.pages[pages[1]], "Fortsetzung von"), "Hinweis auf der Folgeseite");
        // jede Notenzeile genau einmal
        let mut seen = std::collections::HashSet::new();
        for p in &l.pages {
            for ln in p.lines().filter(|ln| ln.story == ns) {
                assert!(seen.insert((ln.b, ln.start)), "Zeile doppelt");
            }
        }
        for p in &l.pages {
            let body_bottom = p.lines().filter(|ln| ln.root == BODY).map(|ln| ln.y + ln.h).fold(0.0, f32::max);
            let note_top = p.lines().filter(|ln| ln.root != BODY).map(|ln| ln.y).fold(f32::MAX, f32::min);
            assert!(body_bottom <= note_top + 0.01, "Text überlappt Fußnoten");
        }
    }
}
