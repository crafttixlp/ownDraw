//! Text bearbeiten innerhalb einer Story: einfügen, löschen, teilen, kopieren (Fragment), Zeichen- und Absatzformat, Vorlagen zuweisen.
//!
//! Alle Funktionen sind frei und arbeiten auf einem [`Doc`]. Bereiche `(a, b)` liegen in **einer** Story (sonst
//! geschieht nichts) und werden intern sortiert. Positionen werden mit [`Doc::clamp`] begrenzt und mit
//! [`nav::fix_pos`] zu Cursorpositionen gemacht. Liegt eine ganze Tabelle im Bereich, wirken die Formatfunktionen
//! rekursiv auf alle Zellinhalte. Jede Funktion hält die Invarianten aus [`super::model`] ein.

use super::model::*;
use super::nav;
use super::props::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------- Bereiche (intern, auch für find/track/lists)

/// Bereich in einer vorhandenen Story, begrenzt und sortiert; `None` bei verschiedenen Stories oder unbekannter Story.
pub(crate) fn span(doc: &Doc, a: Pos, b: Pos) -> Option<(Pos, Pos)> {
    if a.s != b.s || !doc.stories.contains_key(&a.s) {
        return None;
    }
    Some(ordered(doc.clamp(a), doc.clamp(b)))
}

/// Liegt die Tabelle im Block `k` ganz im (sortierten) Bereich?
pub(crate) fn table_in(a: Pos, b: Pos, k: usize) -> bool {
    (a.b < k || (a.b == k && a.o == 0)) && (b.b > k || (b.b == k && b.o >= 1))
}

/// Normalisiert einen sortierten Bereich: Anfang hinter einer Tabelle → Anfang des folgenden Absatzes, Ende vor einer
/// Tabelle → Ende des Blocks davor. `None`, wenn nichts übrig bleibt.
pub(crate) fn norm(doc: &Doc, a: Pos, b: Pos) -> Option<(Pos, Pos)> {
    let st = doc.story(a.s);
    let (mut a, mut b) = (a, b);
    if st.blocks.get(a.b).is_some_and(Block::is_table) && a.o >= 1 {
        if a.b + 1 >= st.blocks.len() {
            return None;
        }
        a = Pos::new(a.s, a.b + 1, 0);
    }
    if st.blocks.get(b.b).is_some_and(Block::is_table) && b.o == 0 {
        if b.b == 0 {
            return None;
        }
        b = Pos::new(b.s, b.b - 1, st.blocks[b.b - 1].len());
    }
    ((a.b, a.o) < (b.b, b.o)).then_some((a, b))
}

/// Alle Absätze einer Story samt verschachtelter Tabellen (ganz).
fn story_paras(doc: &Doc, s: u32, out: &mut Vec<(u32, usize, usize, usize)>, seen: &mut BTreeSet<u32>) {
    if !seen.insert(s) {
        return;
    }
    let Some(st) = doc.stories.get(&s) else { return };
    for (k, blk) in st.blocks.iter().enumerate() {
        match blk {
            Block::Para(p) => out.push((s, k, 0, p.len())),
            Block::Table(t) => {
                for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
                    story_paras(doc, c.story, out, seen);
                }
            }
        }
    }
}

/// Alle vom Bereich berührten Absätze als (Story, Block, von, bis); ganz enthaltene Tabellen rekursiv mit allen
/// Zellabsätzen. Bei `a == b` der Absatz an der Position (leerer Bereich).
pub(crate) fn deep_paras(doc: &Doc, a: Pos, b: Pos) -> Vec<(u32, usize, usize, usize)> {
    let Some((a, b)) = span(doc, a, b) else { return Vec::new() };
    let (a, b) = if a == b {
        let p = nav::fix_pos(doc, a);
        (p, p)
    } else {
        (a, b)
    };
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    seen.insert(a.s);
    let st = doc.story(a.s);
    for k in a.b..=b.b.min(st.blocks.len().saturating_sub(1)) {
        match &st.blocks[k] {
            Block::Para(p) => {
                let lo = if k == a.b { a.o.min(p.len()) } else { 0 };
                let hi = if k == b.b { b.o.min(p.len()) } else { p.len() };
                out.push((a.s, k, lo, hi.max(lo)));
            }
            Block::Table(t) => {
                if table_in(a, b, k) {
                    for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
                        story_paras(doc, c.story, &mut out, &mut seen);
                    }
                }
            }
        }
    }
    out
}

/// Verbindet zwei Absätze: der erste behält seine Vorlage, außer er ist leer – dann gilt die des zweiten.
pub(crate) fn merge_paras(h: Para, t: &Para) -> Para {
    if h.len() == 0 {
        let mut r = t.clone();
        r.sec = h.sec;
        if r.id == 0 {
            r.id = h.id;
        }
        r
    } else {
        let mut r = h;
        r.append(t);
        if r.id == 0 {
            r.id = t.id;
        }
        r
    }
}

/// Text ohne Steuerzeichen, die nicht in einen Absatz gehören.
fn clean(s: &str) -> String {
    s.chars().filter(|c| *c != '\r' && *c != '\n' && *c != OBJ).collect()
}

/// Fügt Runs bei `o` ein (leere Runs werden ausgelassen); liefert die Zahl eingefügter Zeichen.
fn insert_runs(p: &mut Para, o: usize, runs: &[Run]) -> usize {
    let i = p.split_run(o.min(p.len()));
    let rs: Vec<Run> = runs.iter().filter(|r| !r.t.is_empty()).cloned().collect();
    let n = rs.iter().map(Run::len).sum();
    p.runs.splice(i..i, rs);
    p.normalize();
    n
}

// ---------------------------------------------------------------- Fragment

/// Ausschnitt eines Dokuments (Zwischenablage, Ziehen): Blöcke samt aller Stories, Rahmen und Noten, auf die sie
/// verweisen (unter ihren alten IDs).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fragment {
    pub blocks: Vec<Block>,
    pub stories: BTreeMap<u32, Story>,
    pub frames: BTreeMap<u32, Frame>,
    pub notes: BTreeMap<u32, Note>,
}

fn blocks_text(blocks: &[Block], stories: &BTreeMap<u32, Story>, seen: &mut BTreeSet<u32>) -> String {
    let mut out: Vec<String> = Vec::new();
    for blk in blocks {
        match blk {
            Block::Para(p) => out.push(p.text().chars().filter(|c| *c != OBJ).map(|c| if c == LINE_BREAK { '\n' } else { c }).collect()),
            Block::Table(t) => {
                let rows: Vec<String> = t
                    .rows
                    .iter()
                    .map(|r| {
                        r.cells
                            .iter()
                            .map(|c| match stories.get(&c.story) {
                                Some(st) if !c.covered && seen.insert(c.story) => blocks_text(&st.blocks, stories, seen).replace('\n', " "),
                                _ => String::new(),
                            })
                            .collect::<Vec<_>>()
                            .join("\t")
                    })
                    .collect();
                out.push(rows.join("\n"));
            }
        }
    }
    out.join("\n")
}

impl Fragment {
    /// Fragment aus reinem Text: jede Zeile ein Absatz der Vorlage „Standard“.
    pub fn from_text(s: &str) -> Fragment {
        let blocks = s.split('\n').map(|l| Block::para(Para::with_text("Standard", &clean(l)))).collect();
        Fragment { blocks, ..Default::default() }
    }
    /// Reiner Text: Absätze mit Zeilenumbruch, Tabellenzellen mit Tabulator, Zeilen mit Umbruch; Felder und Objekte
    /// ausgelassen.
    pub fn to_text(&self) -> String {
        blocks_text(&self.blocks, &self.stories, &mut BTreeSet::new())
    }
    /// Als JSON (eigenes Zwischenablageformat).
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    /// Aus JSON; `None` bei ungültigen Daten (Verweise werden erst beim Einfügen geprüft).
    pub fn from_json(s: &str) -> Option<Fragment> {
        serde_json::from_str(s).ok()
    }
    /// Genau ein Absatz (wird beim Einfügen in den Text eingesetzt, ohne Absätze zu teilen).
    pub fn is_inline(&self) -> bool {
        self.blocks.len() == 1 && !self.blocks[0].is_table()
    }
}

fn collect(doc: &Doc, blocks: &[Block], f: &mut Fragment) {
    for blk in blocks {
        match blk {
            Block::Para(p) => {
                for r in &p.runs {
                    match &r.a.inl {
                        Some(Inline::Frame(id)) => {
                            if let Some(fr) = doc.frames.get(id) {
                                if !f.frames.contains_key(id) {
                                    f.frames.insert(*id, fr.clone());
                                    if let Some(s) = fr.story() {
                                        collect_story(doc, s, f);
                                    }
                                }
                            }
                        }
                        Some(Inline::Note(id)) => {
                            if let Some(n) = doc.notes.get(id) {
                                if !f.notes.contains_key(id) {
                                    f.notes.insert(*id, n.clone());
                                    collect_story(doc, n.story, f);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Block::Table(t) => {
                for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
                    collect_story(doc, c.story, f);
                }
            }
        }
    }
}

fn collect_story(doc: &Doc, s: u32, f: &mut Fragment) {
    if f.stories.contains_key(&s) {
        return;
    }
    let Some(st) = doc.stories.get(&s) else { return };
    f.stories.insert(s, st.clone());
    collect(doc, &st.blocks, f);
}

/// Fragment aus Blöcken eines Dokuments samt allem, worauf sie verweisen.
pub(crate) fn fragment_of_blocks(doc: &Doc, blocks: Vec<Block>) -> Fragment {
    let mut f = Fragment { blocks, ..Default::default() };
    let b = std::mem::take(&mut f.blocks);
    collect(doc, &b, &mut f);
    f.blocks = b;
    f
}

/// Übernimmt Stories, Rahmen und Noten eines Fragments mit neuen IDs ins Dokument (jedes Stück höchstens einmal,
/// Verweise angepasst; fehlende Zell-/Rahmenstories werden leer angelegt, Verweise auf fehlende Rahmen/Noten
/// entfernt). `strip` entfernt Kommentar- und Änderungsmarken.
struct Importer<'f> {
    f: &'f Fragment,
    used: BTreeSet<u32>,
    used_f: BTreeSet<u32>,
    used_n: BTreeSet<u32>,
    ids: BTreeSet<u32>,
    strip: bool,
}

impl Importer<'_> {
    fn story(&mut self, doc: &mut Doc, old: u32, style: &str, depth: usize) -> u32 {
        let id = doc.id();
        let blocks = match self.f.stories.get(&old) {
            Some(st) if depth < 32 && self.used.insert(old) => self.blocks(doc, &st.blocks, depth + 1),
            _ => Vec::new(),
        };
        let mut st = if blocks.is_empty() { Story::with_style(style) } else { Story { blocks } };
        st.fix();
        doc.stories.insert(id, st);
        id
    }
    fn blocks(&mut self, doc: &mut Doc, blocks: &[Block], depth: usize) -> Vec<Block> {
        let mut out = Vec::with_capacity(blocks.len());
        for blk in blocks {
            match blk {
                Block::Para(p) => {
                    let mut q = (**p).clone();
                    let mut runs = Vec::with_capacity(q.runs.len());
                    for mut r in std::mem::take(&mut q.runs) {
                        if self.strip {
                            r.a.cmt = 0;
                            r.a.ins = 0;
                            r.a.del = 0;
                            r.a.fmt = 0;
                        }
                        match r.a.inl.clone() {
                            None => {
                                r.t = r.t.chars().filter(|c| *c != OBJ).collect();
                            }
                            Some(inl) => {
                                r.t = OBJ.to_string();
                                match inl {
                                    Inline::Frame(old) => {
                                        let Some(fr) = self.f.frames.get(&old).filter(|_| self.used_f.insert(old)) else { continue };
                                        let mut fr = fr.clone();
                                        let nid = doc.id();
                                        match &mut fr.kind {
                                            FrameKind::Text { story, .. } => *story = self.story(doc, *story, "Rahmeninhalt", depth),
                                            FrameKind::Shape { story, .. } if *story != 0 => *story = self.story(doc, *story, "Rahmeninhalt", depth),
                                            _ => {}
                                        }
                                        doc.frames.insert(nid, fr);
                                        r.a.inl = Some(Inline::Frame(nid));
                                    }
                                    Inline::Note(old) => {
                                        let Some(n) = self.f.notes.get(&old).filter(|_| self.used_n.insert(old)) else { continue };
                                        let mut n = n.clone();
                                        let nid = doc.id();
                                        let style = if n.end { doc.set.endnotes.para_style.clone() } else { doc.set.footnotes.para_style.clone() };
                                        n.story = self.story(doc, n.story, &style, depth);
                                        doc.notes.insert(nid, n);
                                        r.a.inl = Some(Inline::Note(nid));
                                    }
                                    Inline::Comment(_) if self.strip => continue,
                                    _ => {}
                                }
                            }
                        }
                        runs.push(r);
                    }
                    q.runs = runs;
                    q.normalize();
                    if q.id != 0 && !self.ids.insert(q.id) {
                        q.id = 0;
                    }
                    if !doc.sections.contains_key(&q.sec) {
                        q.sec = 0;
                    }
                    out.push(Block::para(q));
                }
                Block::Table(t) => {
                    let mut t = (**t).clone();
                    for row in &mut t.rows {
                        for c in &mut row.cells {
                            c.story = self.story(doc, c.story, "Tabelleninhalt", depth);
                        }
                    }
                    if t.id != 0 && !self.ids.insert(t.id) {
                        t.id = 0;
                    }
                    if !doc.sections.contains_key(&t.sec) {
                        t.sec = 0;
                    }
                    out.push(Block::table(t));
                }
            }
        }
        out
    }
}

/// Übernimmt ein Fragment ins Dokument (neue IDs) und liefert dessen Blöcke (ohne zwei Tabellen hintereinander).
pub(crate) fn import_fragment(doc: &mut Doc, f: &Fragment, strip: bool) -> Vec<Block> {
    let mut ids = BTreeSet::new();
    for st in doc.stories.values() {
        for blk in &st.blocks {
            match blk {
                Block::Para(p) if p.id != 0 => {
                    ids.insert(p.id);
                }
                Block::Table(t) if t.id != 0 => {
                    ids.insert(t.id);
                }
                _ => {}
            }
        }
    }
    let mut im = Importer { f, used: BTreeSet::new(), used_f: BTreeSet::new(), used_n: BTreeSet::new(), ids, strip };
    let blocks = im.blocks(doc, &f.blocks, 0);
    // keine zwei Tabellen hintereinander
    let mut out: Vec<Block> = Vec::with_capacity(blocks.len());
    for blk in blocks {
        if blk.is_table() && out.last().is_some_and(Block::is_table) {
            out.push(Block::para(Para::default()));
        }
        out.push(blk);
    }
    out
}

// ---------------------------------------------------------------- Einfügen, Teilen, Löschen

/// Fügt Text ein: '\n' beginnt einen neuen Absatz gleicher Vorlage, '\r' wird ignoriert, '\t' und
/// [`LINE_BREAK`] bleiben Zeichen. Liefert die Position hinter dem Text.
pub fn insert_text(doc: &mut Doc, pos: Pos, s: &str, a: &Attr) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let mut p = nav::fix_pos(doc, pos);
    let a = a.for_typing();
    for (i, line) in s.split('\n').enumerate() {
        if i > 0 {
            p = split_para(doc, p);
        }
        let t = clean(line);
        if t.is_empty() {
            continue;
        }
        let n = t.chars().count();
        if let Some(q) = doc.stories.get_mut(&p.s).and_then(|st| st.para_mut(p.b)) {
            q.insert(p.o, &t, &a);
            p.o += n;
        }
    }
    p
}

/// Fügt ein eingebettetes Element (ein Zeichen [`OBJ`]) ein; liefert die Position dahinter.
pub fn insert_inline(doc: &mut Doc, pos: Pos, inl: Inline, a: &Attr) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    match doc.stories.get_mut(&p.s).and_then(|st| st.para_mut(p.b)) {
        Some(q) => {
            q.insert_inline(p.o, inl, a);
            Pos::new(p.s, p.b, p.o + 1)
        }
        None => p,
    }
}

/// Teilt den Absatz an der Position (beide Teile mit gleicher Vorlage); liefert den Anfang des zweiten Teils.
pub fn split_para(doc: &mut Doc, pos: Pos) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    let Some(st) = doc.stories.get_mut(&p.s) else { return p };
    let Some(q) = st.para_mut(p.b) else { return p };
    let tail = q.split_off(p.o);
    st.blocks.insert(p.b + 1, Block::para(tail));
    Pos::new(p.s, p.b + 1, 0)
}

/// Löscht Seitenumbruch, Seitenvorlage, Seitennummer, Kennung und Listenneubeginn (der neue Absatz erbt sie nie).
fn fresh(p: &mut Para) {
    p.p.break_before = None;
    p.p.page_style = None;
    p.p.page_number = None;
    p.id = 0;
    p.restart = 0;
}

/// Enter-Taste: teilt den Absatz. Am Absatzende bekommt der neue Absatz die Folgevorlage; am Absatzanfang entsteht
/// ein leerer Absatz davor (der Absatz behält Kennung und Umbruch). Ein leerer Listenabsatz wird stattdessen eine
/// Ebene höher gestellt bzw. auf Ebene 0 aus der Liste genommen. Liefert die neue Cursorposition.
pub fn enter(doc: &mut Doc, pos: Pos) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    let Some(para) = doc.para(p).cloned() else { return p };
    let fmt = doc.styles.para_fmt(&para);
    if para.len() == 0 && !fmt.list.is_empty() {
        let style_list = doc.styles.para_style_fmt(&para.style).list;
        if let Some(q) = doc.para_mut(p) {
            if q.level > 0 {
                q.level -= 1;
            } else {
                q.p.list = if style_list.is_empty() { None } else { Some(String::new()) };
                q.no_num = false;
            }
        }
        return p;
    }
    let len = para.len();
    let st = doc.stories.get_mut(&p.s).expect("Story geprüft");
    if p.o == 0 && len > 0 {
        let mut n = Para { runs: vec![Run { t: String::new(), a: para.attr_at(0) }], ..para.clone() };
        fresh(&mut n);
        st.blocks.insert(p.b, Block::para(n));
        return Pos::new(p.s, p.b + 1, 0);
    }
    let next_style = doc.styles.next_para_style(&para.style);
    let st = doc.stories.get_mut(&p.s).expect("Story geprüft");
    let Some(q) = st.para_mut(p.b) else { return p };
    let mut tail = q.split_off(p.o);
    fresh(&mut tail);
    for r in &mut tail.runs {
        if r.t.is_empty() {
            r.a.link.clear();
            r.a.cmt = 0;
            r.a.ins = 0;
            r.a.del = 0;
            r.a.fmt = 0;
        }
    }
    if p.o >= len && next_style != para.style {
        tail.style = next_style;
        tail.p = ParaProps::default();
        tail.level = 0;
        tail.no_num = false;
        tail.runs = vec![Run::default()];
    }
    st.blocks.insert(p.b + 1, Block::para(tail));
    Pos::new(p.s, p.b + 1, 0)
}

/// Löscht den Bereich: verschmilzt die Randabsätze (der erste behält seine Vorlage, außer er ist leer), entfernt
/// ganz enthaltene Tabellen und räumt verwaiste Stories/Rahmen/Noten auf. Liefert die Cursorposition.
pub fn delete(doc: &mut Doc, a: Pos, b: Pos) -> Pos {
    let Some((a0, b0)) = span(doc, a, b) else { return a };
    let Some((a, b)) = norm(doc, a0, b0) else { return nav::fix_pos(doc, a0) };
    let s = a.s;
    let st = doc.story(s);
    let cur;
    if a.b == b.b && st.para(a.b).is_some() {
        let Some(q) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(a.b)) else { return nav::fix_pos(doc, a) };
        q.delete(a.o, b.o);
        cur = a;
    } else {
        let head = st.para(a.b).map(|p| {
            let mut h = p.clone();
            h.delete(a.o, h.len());
            h
        });
        let tail = st.para(b.b).map(|p| {
            let mut t = p.clone();
            t.delete(0, b.o);
            t
        });
        let off = head.as_ref().map(Para::len).unwrap_or(0);
        let merged = match (head, tail) {
            (Some(h), Some(t)) => Some(merge_paras(h, &t)),
            (Some(h), None) => Some(h),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        };
        let st = doc.stories.get_mut(&s).expect("Story geprüft");
        let end = b.b.min(st.blocks.len() - 1);
        st.blocks.splice(a.b..=end, merged.map(Block::para));
        st.fix();
        cur = Pos::new(s, a.b, off);
    }
    doc.gc();
    nav::fix_pos(doc, cur)
}

/// Rücktaste: löscht das Zeichen davor bzw. verbindet mit dem vorigen Absatz. Am Anfang eines Listenabsatzes wird
/// zuerst die Nummer, dann die Liste entfernt. Neben einer Tabelle und am Story-Anfang geschieht nichts.
pub fn backspace(doc: &mut Doc, pos: Pos) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    if p.o > 0 {
        return delete(doc, Pos::new(p.s, p.b, p.o - 1), p);
    }
    if let Some(para) = doc.para(p) {
        if !doc.styles.para_fmt(para).list.is_empty() {
            let style_list = doc.styles.para_style_fmt(&para.style).list;
            if let Some(q) = doc.para_mut(p) {
                if !q.no_num {
                    q.no_num = true;
                } else {
                    q.no_num = false;
                    q.p.list = if style_list.is_empty() { None } else { Some(String::new()) };
                }
            }
            return p;
        }
    }
    if p.b == 0 {
        return p;
    }
    match doc.story(p.s).blocks.get(p.b - 1) {
        Some(Block::Para(q)) => {
            let len = q.len();
            delete(doc, Pos::new(p.s, p.b - 1, len), p)
        }
        _ => p,
    }
}

/// Entf-Taste: löscht das Zeichen dahinter bzw. holt den nächsten Absatz heran (nie in eine Tabelle hinein).
pub fn delete_forward(doc: &mut Doc, pos: Pos) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    let len = doc.para(p).map(Para::len).unwrap_or(0);
    if p.o < len {
        return delete(doc, p, Pos::new(p.s, p.b, p.o + 1));
    }
    match doc.story(p.s).blocks.get(p.b + 1) {
        Some(Block::Para(_)) => delete(doc, p, Pos::new(p.s, p.b + 1, 0)),
        _ => p,
    }
}

/// Strg+Rücktaste: löscht bis zum Wortanfang links (am Absatzanfang wie Rücktaste).
pub fn delete_word_left(doc: &mut Doc, pos: Pos) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    if p.o == 0 {
        return backspace(doc, p);
    }
    let ch: Vec<char> = doc.para(p).map(|q| q.text().chars().collect()).unwrap_or_default();
    let t = nav::word_left_in(&ch, p.o);
    delete(doc, Pos::new(p.s, p.b, t), p)
}

/// Strg+Entf: löscht bis zum Anfang des nächsten Worts (am Absatzende wie Entf).
pub fn delete_word_right(doc: &mut Doc, pos: Pos) -> Pos {
    if !doc.stories.contains_key(&pos.s) {
        return pos;
    }
    let p = nav::fix_pos(doc, pos);
    let ch: Vec<char> = doc.para(p).map(|q| q.text().chars().collect()).unwrap_or_default();
    if p.o >= ch.len() {
        return delete_forward(doc, p);
    }
    let t = nav::word_right_in(&ch, p.o);
    delete(doc, p, Pos::new(p.s, p.b, t))
}

// ---------------------------------------------------------------- Kopieren und Einfügen

/// Kopiert den Bereich als Fragment (mit allen Stories, Rahmen und Noten, auf die er verweist).
pub fn copy(doc: &Doc, a: Pos, b: Pos) -> Fragment {
    let Some((a, b)) = span(doc, a, b).and_then(|(a, b)| norm(doc, a, b)) else { return Fragment::default() };
    let st = doc.story(a.s);
    let mut blocks = Vec::new();
    if let (true, Some(p)) = (a.b == b.b, st.para(a.b)) {
        blocks.push(Block::para(p.slice(a.o, b.o)));
    } else {
        for k in a.b..=b.b.min(st.blocks.len() - 1) {
            match &st.blocks[k] {
                Block::Para(p) if k == a.b => blocks.push(Block::para(p.slice(a.o, p.len()))),
                Block::Para(p) if k == b.b => blocks.push(Block::para(p.slice(0, b.o))),
                blk => blocks.push(blk.clone()),
            }
        }
    }
    fragment_of_blocks(doc, blocks)
}

/// Fügt ein Fragment ein wie in üblichen Textprogrammen: der erste Absatz verschmilzt mit dem Text vor `pos`, der letzte mit
/// dem Text danach; beginnt oder endet das Fragment mit einer Tabelle, wird der Absatz geteilt. Stories, Rahmen und
/// Noten bekommen neue IDs, schon vergebene Absatzkennungen werden 0, Kommentar- und Änderungsmarken entfallen.
/// Liefert die Position hinter dem eingefügten Inhalt.
pub fn insert_fragment(doc: &mut Doc, pos: Pos, f: &Fragment) -> Pos {
    if !doc.stories.contains_key(&pos.s) || f.blocks.is_empty() {
        return pos;
    }
    let pos = nav::fix_pos(doc, pos);
    let Some(p) = doc.para(pos).cloned() else { return pos };
    let mut blocks = import_fragment(doc, f, true);
    for blk in &mut blocks {
        match blk {
            Block::Para(q) => std::sync::Arc::make_mut(q).sec = p.sec,
            Block::Table(t) => std::sync::Arc::make_mut(t).sec = p.sec,
        }
    }
    if blocks.last().is_some_and(Block::is_table) {
        blocks.push(Block::para(Para { sec: p.sec, ..Para::default() }));
    }
    let s = pos.s;
    if blocks.len() == 1 {
        let runs = blocks[0].as_para().map(|q| q.runs.clone()).unwrap_or_default();
        let Some(q) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(pos.b)) else { return pos };
        let n = insert_runs(q, pos.o, &runs);
        doc.gc();
        return Pos::new(s, pos.b, pos.o + n);
    }
    let (left, right) = if pos.o == 0 {
        (Para { runs: vec![Run { t: String::new(), a: p.attr_at(0) }], id: 0, ..p.clone() }, p.clone())
    } else {
        let mut l = p.clone();
        let r = l.split_off(pos.o);
        (l, r)
    };
    let n = blocks.len();
    let mut out: Vec<Block> = Vec::with_capacity(n + 1);
    match &blocks[0] {
        Block::Para(f0) => out.push(Block::para(merge_paras(left, f0))),
        Block::Table(_) => {
            let prev_table = pos.b > 0 && doc.story(s).blocks.get(pos.b - 1).is_some_and(Block::is_table);
            if pos.o > 0 || prev_table {
                out.push(Block::para(left));
            }
            out.push(blocks[0].clone());
        }
    }
    out.extend(blocks[1..n - 1].iter().cloned());
    let last = blocks[n - 1].as_para().cloned().unwrap_or_default();
    let off = last.len();
    out.push(Block::para(merge_paras(last, &right)));
    let cur = Pos::new(s, pos.b + out.len() - 1, off);
    let st = doc.stories.get_mut(&s).expect("Story geprüft");
    st.blocks.splice(pos.b..=pos.b, out);
    st.fix();
    doc.gc();
    nav::fix_pos(doc, cur)
}

// ---------------------------------------------------------------- Zeichenformat

/// Ändert die Attribute aller Zeichen im Bereich (leere Absätze: ihr Format für neu getippten Text).
fn restyle(doc: &mut Doc, a: Pos, b: Pos, f: &dyn Fn(&mut Attr)) {
    for (s, k, lo, hi) in deep_paras(doc, a, b) {
        let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) else { continue };
        if p.len() == 0 {
            if let Some(r) = p.runs.first_mut() {
                f(&mut r.a);
            }
        } else if lo < hi {
            p.restyle(lo, hi, &mut |x: &mut Attr| f(x));
        }
    }
}

/// Setzt direkte Zeicheneigenschaften (alle in `set` gesetzten Felder).
pub fn set_char(doc: &mut Doc, a: Pos, b: Pos, set: &CharProps) {
    restyle(doc, a, b, &|x| x.p.apply(set));
}

/// Nimmt direkte Zeicheneigenschaften zurück (alle in `which` gesetzten Felder).
pub fn unset_char(doc: &mut Doc, a: Pos, b: Pos, which: &CharProps) {
    restyle(doc, a, b, &|x| x.p.unset(which));
}

/// Entfernt direkte Zeichenformatierung und Zeichenvorlage (Link, Element und Kommentar bleiben).
pub fn clear_direct(doc: &mut Doc, a: Pos, b: Pos) {
    restyle(doc, a, b, &|x| {
        x.p = CharProps::default();
        x.cs.clear();
    });
}

/// Weist eine Zeichenvorlage zu (leer = keine; unbekannte Namen werden ignoriert).
pub fn set_char_style(doc: &mut Doc, a: Pos, b: Pos, name: &str) {
    if !name.is_empty() && doc.styles.char_style(name).is_none() {
        return;
    }
    restyle(doc, a, b, &|x| x.cs = name.to_string());
}

/// Setzt einen Hyperlink (leer = entfernen).
pub fn set_link(doc: &mut Doc, a: Pos, b: Pos, url: &str) {
    restyle(doc, a, b, &|x| x.link = url.to_string());
}

/// Setzt den Zielrahmen eines Hyperlinks („_blank“, „_self“; leer = Standard).
pub fn set_link_target(doc: &mut Doc, a: Pos, b: Pos, target: &str) {
    restyle(doc, a, b, &|x| x.link_target = target.to_string());
}

// ---------------------------------------------------------------- Absatzformat

fn repara(doc: &mut Doc, a: Pos, b: Pos, f: &dyn Fn(&mut Para)) {
    for (s, k, _, _) in deep_paras(doc, a, b) {
        if let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) {
            f(p);
        }
    }
}

/// Setzt direkte Absatzeigenschaften in allen berührten Absätzen.
pub fn set_para(doc: &mut Doc, a: Pos, b: Pos, set: &ParaProps) {
    repara(doc, a, b, &|p| p.p.apply(set));
}

/// Nimmt direkte Absatzeigenschaften zurück.
pub fn unset_para(doc: &mut Doc, a: Pos, b: Pos, which: &ParaProps) {
    repara(doc, a, b, &|p| p.p.unset(which));
}

/// Entfernt die direkte Absatzformatierung (die Listenzugehörigkeit bleibt).
pub fn clear_para_direct(doc: &mut Doc, a: Pos, b: Pos) {
    repara(doc, a, b, &|p| {
        let list = p.p.list.take();
        p.p = ParaProps { list, ..ParaProps::default() };
    });
}

/// Weist eine Absatzvorlage zu; bei Vorlagen mit Gliederungsebene n wird `Para::level = n − 1`. Unbekannte Namen
/// werden ignoriert.
pub fn set_para_style(doc: &mut Doc, a: Pos, b: Pos, name: &str) {
    if doc.styles.para_style(name).is_none() {
        return;
    }
    let ol = doc.styles.para_style_fmt(name).outline_level;
    repara(doc, a, b, &|p| {
        p.style = name.to_string();
        if ol > 0 {
            p.level = (ol - 1).min(9);
        }
    });
}

// ---------------------------------------------------------------- Abfragen

/// Attribute, mit denen an der Position getippt würde.
pub fn attr_at(doc: &Doc, pos: Pos) -> Attr {
    let p = nav::fix_pos(doc, pos);
    doc.para(p).map(|q| q.attr_at(p.o)).unwrap_or_default()
}

/// Ruft `f(Vorlage, Attr)` für jeden Run mit Zeichen im Bereich auf; liefert, ob es welche gab.
fn each_run(doc: &Doc, a: Pos, b: Pos, f: &mut dyn FnMut(&str, &Attr)) -> bool {
    let mut any = false;
    if a == b {
        return false;
    }
    for (s, k, lo, hi) in deep_paras(doc, a, b) {
        let Some(p) = doc.story(s).para(k) else { continue };
        let mut o = 0;
        for r in &p.runs {
            let n = r.len();
            if o + n > lo && o < hi && n > 0 {
                f(&p.style, &r.a);
                any = true;
            }
            o += n;
        }
    }
    any
}

/// Gemeinsames aufgelöstes Zeichenformat des Bereichs: ein Feld ist `Some`, wenn es überall gleich ist. Bei
/// `a == b` das Format, mit dem dort getippt würde.
pub fn common_char(doc: &Doc, a: Pos, b: Pos) -> CharProps {
    let mut out: Option<CharProps> = None;
    let st = &doc.styles;
    each_run(doc, a, b, &mut |style, at| {
        let cp = st.char_fmt(style, at).to_props();
        match &mut out {
            Some(o) => o.common(&cp),
            None => out = Some(cp),
        }
    });
    out.unwrap_or_else(|| {
        let p = nav::fix_pos(doc, if a.s == b.s { ordered(a, b).0 } else { a });
        let style = doc.para(p).map(|q| q.style.clone()).unwrap_or_default();
        doc.styles.char_fmt(&style, &attr_at(doc, p)).to_props()
    })
}

/// Gemeinsames aufgelöstes Absatzformat aller berührten Absätze.
pub fn common_para(doc: &Doc, a: Pos, b: Pos) -> ParaProps {
    let mut out: Option<ParaProps> = None;
    for (s, k, _, _) in deep_paras(doc, a, b) {
        if let Some(p) = doc.story(s).para(k) {
            let pp = doc.styles.para_fmt(p).to_props();
            match &mut out {
                Some(o) => o.common(&pp),
                None => out = Some(pp),
            }
        }
    }
    out.unwrap_or_default()
}

/// Absatzvorlage, wenn alle berührten Absätze dieselbe haben.
pub fn para_style_of(doc: &Doc, a: Pos, b: Pos) -> Option<String> {
    let mut out: Option<String> = None;
    for (s, k, _, _) in deep_paras(doc, a, b) {
        let p = doc.story(s).para(k)?;
        match &out {
            Some(x) if *x != p.style => return None,
            Some(_) => {}
            None => out = Some(p.style.clone()),
        }
    }
    out
}

/// Zeichenvorlage, wenn sie im ganzen Bereich gleich ist (`Some("")` = einheitlich keine).
pub fn char_style_of(doc: &Doc, a: Pos, b: Pos) -> Option<String> {
    let mut out: Option<Option<String>> = None;
    let any = each_run(doc, a, b, &mut |_, at| match &out {
        Some(Some(x)) if *x != at.cs => out = Some(None),
        Some(_) => {}
        None => out = Some(Some(at.cs.clone())),
    });
    if !any {
        let p = if a.s == b.s { ordered(a, b).0 } else { a };
        return Some(attr_at(doc, p).cs);
    }
    out.flatten()
}

/// Ganzer zusammenhängender Link an der Position: (Anfang, Ende, Ziel).
pub fn link_at(doc: &Doc, pos: Pos) -> Option<(Pos, Pos, String)> {
    let p = nav::fix_pos(doc, pos);
    let q = doc.para(p)?;
    let n = q.len();
    let link_of = |o: usize| q.attr_of(o).map(|a| a.link.clone()).filter(|l| !l.is_empty());
    let o = if link_of(p.o).is_some() { p.o } else if p.o > 0 && link_of(p.o - 1).is_some() { p.o - 1 } else { return None };
    let url = link_of(o)?;
    let (mut a, mut b) = (o, o + 1);
    while a > 0 && link_of(a - 1).as_ref() == Some(&url) {
        a -= 1;
    }
    while b < n && link_of(b).as_ref() == Some(&url) {
        b += 1;
    }
    Some((Pos::new(p.s, p.b, a), Pos::new(p.s, p.b, b), url))
}

/// Reiner Text des Bereichs (Absätze mit '\n', Tabellenzellen mit Tabulator; Felder/Objekte ausgelassen).
pub fn text_of(doc: &Doc, a: Pos, b: Pos) -> String {
    copy(doc, a, b).to_text()
}

// ---------------------------------------------------------------- Groß-/Kleinschreibung

/// Art der Umwandlung (Format ▸ Groß-/Kleinschreibung).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    /// GROSSBUCHSTABEN
    Upper,
    /// kleinbuchstaben
    Lower,
    /// Jedes Wort Großschreiben
    Title,
    /// Satzanfang groß
    Sentence,
    /// gROSS/kLEIN uMKEHREN
    Toggle,
}

/// Wandelt den Text des Bereichs um (die Formatierung bleibt erhalten).
pub fn change_case(doc: &mut Doc, a: Pos, b: Pos, case: Case) {
    for (s, k, lo, hi) in deep_paras(doc, a, b) {
        if lo >= hi {
            continue;
        }
        let Some(p) = doc.stories.get_mut(&s).and_then(|st| st.para_mut(k)) else { continue };
        let chars = p.chars();
        let hi = hi.min(chars.len());
        // Zustand aus dem Text davor
        let mut prev_word = lo > 0 && nav::is_word(chars[lo - 1].0);
        let mut sent = {
            let mut j = lo;
            while j > 0 && chars[j - 1].0.is_whitespace() {
                j -= 1;
            }
            j == 0 || matches!(chars[j - 1].0, '.' | '!' | '?')
        };
        let mut texts: Vec<String> = vec![String::new(); p.runs.len()];
        for (i, &(c, ri)) in chars.iter().enumerate() {
            if i < lo || i >= hi || p.runs[ri].a.inl.is_some() {
                texts[ri].push(c);
                continue;
            }
            let up = |c: char| c.to_uppercase().collect::<String>();
            let low = |c: char| c.to_lowercase().collect::<String>();
            let m = match case {
                Case::Upper => up(c),
                Case::Lower => low(c),
                Case::Toggle => {
                    if c.is_uppercase() {
                        low(c)
                    } else if c.is_lowercase() {
                        up(c)
                    } else {
                        c.to_string()
                    }
                }
                Case::Title => {
                    if nav::is_word(c) && !prev_word {
                        up(c)
                    } else {
                        low(c)
                    }
                }
                Case::Sentence => {
                    if c.is_alphabetic() {
                        let r = if sent { up(c) } else { low(c) };
                        sent = false;
                        r
                    } else {
                        if matches!(c, '.' | '!' | '?') {
                            sent = true;
                        } else if c.is_alphanumeric() {
                            sent = false;
                        }
                        c.to_string()
                    }
                }
            };
            prev_word = nav::is_word(c);
            texts[ri].push_str(&m);
        }
        for (r, t) in p.runs.iter_mut().zip(texts) {
            r.t = t;
        }
        p.normalize();
    }
}

// ---------------------------------------------------------------- Absätze verschieben

/// Verschiebt die Blöcke des Bereichs um einen Block nach oben (`dir < 0`) bzw. unten; liefert die neuen
/// Bereichsgrenzen. `None`, wenn es nicht geht (Story-Rand oder die Regeln für Tabellen würden verletzt).
pub fn move_blocks(doc: &mut Doc, a: Pos, b: Pos, dir: i32) -> Option<(Pos, Pos)> {
    let (oa, ob) = (a, b);
    let (a, b) = span(doc, a, b)?;
    let lo = a.b;
    let hi = if b.o == 0 && b.b > a.b && !doc.story(b.s).blocks.get(b.b).is_some_and(Block::is_table) { b.b - 1 } else { b.b };
    let st = doc.story(a.s);
    let n = st.blocks.len();
    if dir == 0 || hi >= n {
        return None;
    }
    let mut v = st.blocks.clone();
    let nlo = if dir < 0 {
        if lo == 0 {
            return None;
        }
        let blk = v.remove(lo - 1);
        v.insert(hi, blk);
        lo - 1
    } else {
        if hi + 1 >= n {
            return None;
        }
        let blk = v.remove(hi + 1);
        v.insert(lo, blk);
        lo + 1
    };
    if v.last().is_none_or(Block::is_table) || v.windows(2).any(|w| w[0].is_table() && w[1].is_table()) {
        return None;
    }
    doc.stories.get_mut(&a.s)?.blocks = v;
    let (ra, rb) = if (oa.b, oa.o) <= (ob.b, ob.o) { (a, b) } else { (b, a) };
    let shift = |p: Pos| doc.clamp(Pos::new(p.s, (p.b + nlo).saturating_sub(lo), p.o));
    Some((shift(ra), shift(rb)))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ownwrite::style::{LIST_BULLET, LIST_NUMBER};

    /// Prüft alle Invarianten aus dem Kopf von `model.rs`.
    pub(crate) fn check(doc: &Doc) {
        let mut refs: BTreeMap<u32, usize> = BTreeMap::new();
        assert!(doc.stories.contains_key(&BODY), "Haupttext fehlt");
        for (sid, st) in &doc.stories {
            assert!(!st.blocks.is_empty(), "Story {sid} leer");
            assert!(!st.blocks.last().unwrap().is_table(), "Story {sid} endet mit Tabelle");
            for w in st.blocks.windows(2) {
                assert!(!(w[0].is_table() && w[1].is_table()), "Story {sid}: zwei Tabellen hintereinander");
            }
            for blk in &st.blocks {
                match blk {
                    Block::Para(p) => {
                        assert!(!p.runs.is_empty(), "Story {sid}: Absatz ohne Run");
                        for r in &p.runs {
                            match &r.a.inl {
                                Some(i) => {
                                    assert_eq!(r.t, OBJ.to_string(), "Inline-Run ohne genau ein OBJ");
                                    match i {
                                        Inline::Frame(id) => {
                                            let f = doc.frames.get(id).unwrap_or_else(|| panic!("Rahmen {id} fehlt"));
                                            if let Some(fs) = f.story() {
                                                assert!(doc.stories.contains_key(&fs), "Rahmenstory {fs} fehlt");
                                                *refs.entry(fs).or_default() += 1;
                                            }
                                        }
                                        Inline::Note(id) => {
                                            let n = doc.notes.get(id).unwrap_or_else(|| panic!("Note {id} fehlt"));
                                            assert!(doc.stories.contains_key(&n.story), "Notenstory fehlt");
                                            *refs.entry(n.story).or_default() += 1;
                                        }
                                        _ => {}
                                    }
                                }
                                None => assert!(!r.t.contains(OBJ), "OBJ in normalem Run"),
                            }
                        }
                    }
                    Block::Table(t) => {
                        for row in &t.rows {
                            assert_eq!(row.cells.len(), t.cols.len(), "Zeile mit falscher Zellenzahl");
                            for c in &row.cells {
                                assert!(doc.stories.contains_key(&c.story), "Zellstory {} fehlt", c.story);
                                *refs.entry(c.story).or_default() += 1;
                            }
                        }
                    }
                }
            }
        }
        for (s, n) in refs {
            assert_eq!(n, 1, "Story {s} mehrfach verwendet");
            assert_ne!(s, BODY);
        }
    }

    /// Dokument mit Absätzen der Vorlage „Standard“.
    pub(crate) fn doc_of(paras: &[&str]) -> Doc {
        let mut d = Doc::new();
        d.story_mut(BODY).blocks = paras.iter().map(|t| Block::para(Para::with_text("Standard", t))).collect();
        d.story_mut(BODY).fix();
        d
    }

    /// Fügt eine Tabelle `rows × cols` bei Block `b` der Story `s` ein (Zelltext „A1“, „B1“ …); liefert die
    /// Zellstories zeilenweise.
    pub(crate) fn table_at(d: &mut Doc, s: u32, b: usize, rows: usize, cols: usize) -> Vec<u32> {
        let mut ids = Vec::new();
        let mut t = Table { cols: vec![50.0; cols], ..Default::default() };
        for r in 0..rows {
            let mut row = Row::default();
            for c in 0..cols {
                let id = d.new_story("Tabelleninhalt");
                d.story_mut(id).para_mut(0).unwrap().insert(0, &Table::cell_name(r, c), &Attr::default());
                ids.push(id);
                row.cells.push(Cell { story: id, ..Default::default() });
            }
            t.rows.push(row);
        }
        let st = d.story_mut(s);
        st.blocks.insert(b.min(st.blocks.len()), Block::table(t));
        st.fix();
        ids
    }

    /// Fügt einen Textrahmen mit Text als Zeichen an `pos` ein; liefert seine Story.
    pub(crate) fn frame_at(d: &mut Doc, pos: Pos, text: &str) -> u32 {
        let s = d.new_story("Rahmeninhalt");
        d.story_mut(s).para_mut(0).unwrap().insert(0, text, &Attr::default());
        let id = d.id();
        d.frames.insert(id, Frame { kind: FrameKind::Text { story: s, cols: Columns::default() }, ..Default::default() });
        insert_inline(d, pos, Inline::Frame(id), &Attr::default());
        s
    }

    fn texts(d: &Doc, s: u32) -> Vec<String> {
        d.story(s).blocks.iter().map(|b| b.as_para().map(Para::text).unwrap_or_else(|| "<T>".into())).collect()
    }

    fn bold() -> Attr {
        Attr { p: CharProps { bold: Some(true), ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn text_einfuegen() {
        let mut d = doc_of(&["Hallo"]);
        let p = insert_text(&mut d, Pos::body(0, 5), " Welt\r\nzwei\tTab\u{2028}x\u{FFFC}", &Attr::default());
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["Hallo Welt", "zwei\tTab\u{2028}x"]);
        assert_eq!(p, Pos::body(1, 10));
        assert_eq!(d.story(BODY).para(1).unwrap().style, "Standard");
        // Format
        let p = insert_text(&mut d, Pos::body(0, 0), "B", &bold());
        assert_eq!(p, Pos::body(0, 1));
        assert_eq!(attr_at(&d, Pos::body(0, 1)), bold());
        // Unbekannte Story und Position außerhalb
        assert_eq!(insert_text(&mut d, Pos::new(77, 0, 0), "x", &Attr::default()), Pos::new(77, 0, 0));
        assert!(!d.stories.contains_key(&77));
        let p = insert_text(&mut d, Pos::body(99, 99), "!", &Attr::default());
        assert_eq!(p, Pos::body(1, 11));
        check(&d);
    }

    #[test]
    fn text_in_zelle_und_auf_tabelle() {
        let mut d = doc_of(&["", "nach"]);
        let c = table_at(&mut d, BODY, 1, 1, 2);
        // Position auf der Tabelle (davor) → erste Zelle
        let p = insert_text(&mut d, Pos::body(1, 0), "x", &Attr::default());
        assert_eq!(p, Pos::new(c[0], 0, 1));
        assert_eq!(texts(&d, c[0]), vec!["xA1"]);
        let p = insert_text(&mut d, Pos::body(1, 1), "y", &Attr::default());
        assert_eq!(p, Pos::body(2, 1));
        let p = insert_text(&mut d, Pos::new(c[1], 0, 2), "\nneu", &Attr::default());
        assert_eq!(p, Pos::new(c[1], 1, 3));
        check(&d);
    }

    #[test]
    fn element_einfuegen() {
        let mut d = doc_of(&["ab"]);
        let p = insert_inline(&mut d, Pos::body(0, 1), Inline::Field(Field::PageCount), &bold());
        assert_eq!(p, Pos::body(0, 2));
        let q = d.story(BODY).para(0).unwrap();
        assert_eq!(q.runs.len(), 3);
        assert!(q.inline_at(1).is_some());
        assert_eq!(q.runs[1].a.p.bold, Some(true));
        check(&d);
    }

    #[test]
    fn absatz_teilen_und_enter() {
        let mut d = doc_of(&["Kapitel", "Text"]);
        d.story_mut(BODY).para_mut(0).unwrap().style = "Überschrift 1".into();
        {
            let p = d.story_mut(BODY).para_mut(0).unwrap();
            p.p.break_before = Some(Break::Page);
            p.p.page_style = Some("Standard".into());
            p.p.align = Some(Align::Center);
            p.id = 42;
            p.restart = 3;
        }
        // Enter am Ende: Folgevorlage, keine Übernahme
        let p = enter(&mut d, Pos::body(0, 7));
        assert_eq!(p, Pos::body(1, 0));
        let n = d.story(BODY).para(1).unwrap();
        assert_eq!((n.style.as_str(), n.id, n.restart, n.p.break_before.is_none(), n.p.align.is_none()), ("Textkörper", 0, 0, true, true));
        // Enter in der Mitte: gleiche Vorlage, Absatzformat ohne Umbruch/Kennung
        let p = enter(&mut d, Pos::body(0, 3));
        assert_eq!(texts(&d, BODY), vec!["Kap", "itel", "", "Text"]);
        let n = d.story(BODY).para(1).unwrap();
        assert_eq!((n.style.as_str(), n.id, n.p.align, n.p.break_before), ("Überschrift 1", 0, Some(Align::Center), None));
        assert_eq!(p, Pos::body(1, 0));
        let o = d.story(BODY).para(0).unwrap();
        assert_eq!((o.id, o.p.break_before), (42, Some(Break::Page)));
        // Enter am Anfang: leerer Absatz davor, der Absatz behält Kennung
        d.story_mut(BODY).para_mut(3).unwrap().id = 7;
        let p = enter(&mut d, Pos::body(3, 0));
        assert_eq!(p, Pos::body(4, 0));
        assert_eq!(texts(&d, BODY), vec!["Kap", "itel", "", "", "Text"]);
        assert_eq!((d.story(BODY).para(3).unwrap().id, d.story(BODY).para(4).unwrap().id), (0, 7));
        // split_para schlicht
        let p = split_para(&mut d, Pos::body(4, 2));
        assert_eq!(texts(&d, BODY)[4..], ["Te".to_string(), "xt".to_string()]);
        assert_eq!(p, Pos::body(5, 0));
        check(&d);
    }

    #[test]
    fn enter_in_liste() {
        let mut d = doc_of(&["eins", ""]);
        set_para(&mut d, Pos::body(0, 0), Pos::body(1, 0), &ParaProps { list: Some(LIST_NUMBER.into()), ..Default::default() });
        d.story_mut(BODY).para_mut(1).unwrap().level = 1;
        // leerer Listenabsatz Ebene 1 → Ebene 0
        assert_eq!(enter(&mut d, Pos::body(1, 0)), Pos::body(1, 0));
        assert_eq!(d.story(BODY).para(1).unwrap().level, 0);
        // Ebene 0 → Liste beendet
        enter(&mut d, Pos::body(1, 0));
        assert_eq!(d.story(BODY).blocks.len(), 2);
        assert!(crate::ownwrite::lists::list_of(&d, Pos::body(1, 0)).is_none());
        // nicht leer: neuer Listenpunkt
        enter(&mut d, Pos::body(0, 4));
        assert_eq!(crate::ownwrite::lists::list_of(&d, Pos::body(1, 0)), Some((LIST_NUMBER.to_string(), 0)));
        // Liste aus der Absatzvorlage beenden
        d.styles.para.iter_mut().find(|s| s.name == "Liste").unwrap().p.list = Some(LIST_BULLET.into());
        let mut d2 = doc_of(&[""]);
        d2.styles = d.styles.clone();
        d2.story_mut(BODY).para_mut(0).unwrap().style = "Liste".into();
        enter(&mut d2, Pos::body(0, 0));
        assert_eq!(d2.story(BODY).para(0).unwrap().p.list, Some(String::new()));
        assert!(crate::ownwrite::lists::list_of(&d2, Pos::body(0, 0)).is_none());
        check(&d);
        check(&d2);
    }

    #[test]
    fn loeschen_ueber_absaetze() {
        let mut d = doc_of(&["Hallo", "schöne", "Welt"]);
        d.story_mut(BODY).para_mut(2).unwrap().style = "Textkörper".into();
        let p = delete(&mut d, Pos::body(2, 1), Pos::body(0, 2));
        assert_eq!(p, Pos::body(0, 2));
        assert_eq!(texts(&d, BODY), vec!["Haelt"]);
        assert_eq!(d.story(BODY).para(0).unwrap().style, "Standard");
        // erster leer → Vorlage des zweiten
        let mut d = doc_of(&["", "Text"]);
        d.story_mut(BODY).para_mut(1).unwrap().style = "Textkörper".into();
        delete(&mut d, Pos::body(0, 0), Pos::body(1, 0));
        assert_eq!(d.story(BODY).para(0).unwrap().style, "Textkörper");
        // anderer Story: nichts
        let mut d = doc_of(&["abc"]);
        assert_eq!(delete(&mut d, Pos::body(0, 1), Pos::new(5, 0, 0)), Pos::body(0, 1));
        assert_eq!(texts(&d, BODY), vec!["abc"]);
        // a == b
        assert_eq!(delete(&mut d, Pos::body(0, 1), Pos::body(0, 1)), Pos::body(0, 1));
        check(&d);
    }

    #[test]
    fn loeschen_mit_tabellen() {
        // vor | T | mitte | T | nach
        let mut d = doc_of(&["vor", "mitte", "nach"]);
        table_at(&mut d, BODY, 1, 2, 2);
        table_at(&mut d, BODY, 3, 1, 1);
        let n_stories = d.stories.len();
        assert_eq!(n_stories, 6);
        // nur erste Tabelle ganz: (1,0)..(1,1)
        let p = delete(&mut d, Pos::body(1, 0), Pos::body(1, 1));
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["vor", "mitte", "<T>", "nach"]);
        assert_eq!(p, Pos::body(1, 0));
        assert_eq!(d.stories.len(), 2);
        // über Tabelle hinweg: "vo|r" .. "na|ch"
        let p = delete(&mut d, Pos::body(0, 2), Pos::body(3, 2));
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["voch"]);
        assert_eq!(p, Pos::body(0, 2));
        assert_eq!(d.stories.len(), 1);
        // Bereich endet hinter Tabelle
        let mut d = doc_of(&["ab", "cd"]);
        table_at(&mut d, BODY, 1, 1, 1);
        let p = delete(&mut d, Pos::body(0, 1), Pos::body(1, 1));
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["a", "cd"]);
        assert_eq!(p, Pos::body(0, 1));
        // Bereich beginnt vor Tabelle am Story-Anfang
        let mut d = doc_of(&["ab"]);
        table_at(&mut d, BODY, 0, 1, 1);
        let p = delete(&mut d, Pos::body(0, 0), Pos::body(1, 1));
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["b"]);
        assert_eq!(p, Pos::body(0, 0));
        // Bereich nur hinter der Tabelle bis Anfang nächster Absatz: nichts
        let mut d = doc_of(&["ab", "cd"]);
        table_at(&mut d, BODY, 1, 1, 1);
        let before = d.clone();
        delete(&mut d, Pos::body(1, 1), Pos::body(2, 0));
        assert_eq!(d, before);
    }

    #[test]
    fn loeschen_in_zelle_und_rahmen_aufraeumen() {
        let mut d = doc_of(&["a", "b"]);
        let c = table_at(&mut d, BODY, 1, 1, 1);
        let inner = table_at(&mut d, c[0], 1, 1, 1);
        check(&d);
        // in der Zelle die innere Tabelle löschen
        delete(&mut d, Pos::new(c[0], 0, 2), Pos::new(c[0], 2, 0));
        check(&d);
        assert!(!d.stories.contains_key(&inner[0]));
        assert_eq!(texts(&d, c[0]), vec!["A1"]);
        // Rahmen löschen
        let fs = frame_at(&mut d, Pos::body(0, 1), "Rahmen");
        assert_eq!(d.frames.len(), 1);
        check(&d);
        backspace(&mut d, Pos::body(0, 2));
        check(&d);
        assert!(d.frames.is_empty() && !d.stories.contains_key(&fs));
    }

    #[test]
    fn ruecktaste_und_entf() {
        let mut d = doc_of(&["ab", "cd"]);
        assert_eq!(backspace(&mut d, Pos::body(1, 0)), Pos::body(0, 2));
        assert_eq!(texts(&d, BODY), vec!["abcd"]);
        assert_eq!(backspace(&mut d, Pos::body(0, 0)), Pos::body(0, 0));
        assert_eq!(backspace(&mut d, Pos::body(0, 4)), Pos::body(0, 3));
        assert_eq!(delete_forward(&mut d, Pos::body(0, 0)), Pos::body(0, 0));
        assert_eq!(texts(&d, BODY), vec!["bc"]);
        assert_eq!(delete_forward(&mut d, Pos::body(0, 2)), Pos::body(0, 2));
        split_para(&mut d, Pos::body(0, 1));
        assert_eq!(delete_forward(&mut d, Pos::body(0, 1)), Pos::body(0, 1));
        assert_eq!(texts(&d, BODY), vec!["bc"]);
        check(&d);
    }

    #[test]
    fn ruecktaste_neben_tabelle() {
        let mut d = doc_of(&["ab", "cd"]);
        let c = table_at(&mut d, BODY, 1, 1, 1);
        let before = d.clone();
        assert_eq!(backspace(&mut d, Pos::body(2, 0)), Pos::body(2, 0));
        assert_eq!(delete_forward(&mut d, Pos::body(0, 2)), Pos::body(0, 2));
        assert_eq!(backspace(&mut d, Pos::new(c[0], 0, 0)), Pos::new(c[0], 0, 0));
        assert_eq!(delete_forward(&mut d, Pos::new(c[0], 0, 2)), Pos::new(c[0], 0, 2));
        assert_eq!(d, before);
        check(&d);
    }

    #[test]
    fn ruecktaste_in_liste() {
        let mut d = doc_of(&["a", "b"]);
        set_para(&mut d, Pos::body(1, 0), Pos::body(1, 0), &ParaProps { list: Some(LIST_BULLET.into()), ..Default::default() });
        backspace(&mut d, Pos::body(1, 0));
        assert!(d.story(BODY).para(1).unwrap().no_num);
        backspace(&mut d, Pos::body(1, 0));
        let p = d.story(BODY).para(1).unwrap();
        assert!(!p.no_num && p.p.list.is_none());
        assert_eq!(backspace(&mut d, Pos::body(1, 0)), Pos::body(0, 1));
        assert_eq!(texts(&d, BODY), vec!["ab"]);
        check(&d);
    }

    #[test]
    fn woerter_loeschen() {
        let mut d = doc_of(&["eins zwei drei", "x"]);
        assert_eq!(delete_word_left(&mut d, Pos::body(0, 9)), Pos::body(0, 5));
        assert_eq!(texts(&d, BODY)[0], "eins  drei");
        assert_eq!(delete_word_right(&mut d, Pos::body(0, 0)), Pos::body(0, 0));
        assert_eq!(texts(&d, BODY)[0], "drei");
        assert_eq!(delete_word_right(&mut d, Pos::body(0, 4)), Pos::body(0, 4));
        assert_eq!(texts(&d, BODY), vec!["dreix"]);
        assert_eq!(delete_word_left(&mut d, Pos::body(0, 0)), Pos::body(0, 0));
        check(&d);
    }

    #[test]
    fn kopieren_und_einfuegen_text() {
        let mut d = doc_of(&["Hallo Welt", "zwei", "drei"]);
        d.story_mut(BODY).para_mut(1).unwrap().style = "Textkörper".into();
        let f = copy(&d, Pos::body(0, 6), Pos::body(2, 2));
        assert_eq!(f.blocks.len(), 3);
        assert_eq!(f.to_text(), "Welt\nzwei\ndr");
        assert!(!f.is_inline());
        // in "drei" bei 1 einfügen: d|rei
        let p = insert_fragment(&mut d, Pos::body(2, 1), &f);
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["Hallo Welt", "zwei", "dWelt", "zwei", "drrei"]);
        assert_eq!(p, Pos::body(4, 2));
        assert_eq!(d.story(BODY).para(3).unwrap().style, "Textkörper");
        // inline
        let f = copy(&d, Pos::body(0, 0), Pos::body(0, 5));
        assert!(f.is_inline());
        let p = insert_fragment(&mut d, Pos::body(1, 2), &f);
        assert_eq!(p, Pos::body(1, 7));
        assert_eq!(texts(&d, BODY)[1], "zwHalloei");
        // leeres Fragment
        assert_eq!(insert_fragment(&mut d, Pos::body(0, 0), &Fragment::default()), Pos::body(0, 0));
        // Text-Fragment, JSON
        let f = Fragment::from_text("a\r\nb\u{FFFC}");
        assert_eq!(f.to_text(), "a\nb");
        assert_eq!(Fragment::from_json(&f.to_json()), Some(f.clone()));
        assert_eq!(Fragment::from_json("kaputt"), None);
        // in leeren Absatz am Anfang: erster bekommt Vorlage des Fragments
        let mut e = doc_of(&[""]);
        let mut g = Fragment::from_text("x\ny");
        std::sync::Arc::make_mut(match &mut g.blocks[0] {
            Block::Para(p) => p,
            _ => unreachable!(),
        })
        .style = "Zitat".into();
        let p = insert_fragment(&mut e, Pos::body(0, 0), &g);
        assert_eq!(texts(&e, BODY), vec!["x", "y"]);
        assert_eq!(e.story(BODY).para(0).unwrap().style, "Zitat");
        assert_eq!(p, Pos::body(1, 1));
        check(&e);
    }

    #[test]
    fn kopieren_und_einfuegen_tabellen_rahmen() {
        let mut d = doc_of(&["vor", "nach"]);
        let c = table_at(&mut d, BODY, 1, 1, 2);
        table_at(&mut d, c[1], 0, 1, 1);
        frame_at(&mut d, Pos::new(c[0], 0, 0), "R");
        d.story_mut(BODY).para_mut(0).unwrap().id = 5;
        check(&d);
        let f = copy(&d, Pos::body(0, 1), Pos::body(2, 2));
        assert_eq!(f.stories.len(), 4, "2 Zellen + innere Zelle + Rahmenstory");
        assert_eq!(f.frames.len(), 1);
        let txt = f.to_text();
        assert_eq!(txt, "or\nA1\tA1 B1\nna");
        // ans Ende einfügen
        let n0 = d.stories.len();
        let p = insert_fragment(&mut d, Pos::body(2, 4), &f);
        check(&d);
        assert_eq!(texts(&d, BODY), vec!["vor", "<T>", "nachor", "<T>", "na"]);
        assert_eq!(p, Pos::body(4, 2));
        assert_eq!(d.stories.len(), n0 + 4);
        assert_eq!(d.frames.len(), 2);
        // Kennung schon vergeben → 0
        let mut e = d.clone();
        let f = copy(&e, Pos::body(0, 0), Pos::body(2, 0));
        assert_eq!(f.blocks.len(), 3);
        insert_fragment(&mut e, Pos::body(4, 0), &f);
        check(&e);
        assert_eq!(e.story(BODY).para(0).unwrap().id, 5);
        assert_eq!(e.story(BODY).blocks.iter().filter_map(Block::as_para).filter(|p| p.id == 5).count(), 1);
        assert_eq!(texts(&e, BODY), vec!["vor", "<T>", "nachor", "<T>", "vor", "<T>", "na"]);
        // Fragment, das mit Tabelle beginnt, am Absatzanfang
        let f = copy(&d, Pos::body(1, 0), Pos::body(2, 2));
        assert_eq!(f.blocks.len(), 2);
        let p = insert_fragment(&mut d, Pos::body(0, 0), &f);
        check(&d);
        assert_eq!(texts(&d, BODY)[..3], ["<T>".to_string(), "navor".to_string(), "<T>".to_string()]);
        assert_eq!(p, Pos::body(1, 2));
        // nur Tabelle mitten im Absatz
        let f = copy(&d, Pos::body(0, 0), Pos::body(0, 1));
        let p = insert_fragment(&mut d, Pos::body(1, 2), &f);
        check(&d);
        assert_eq!(texts(&d, BODY)[..5], ["<T>".to_string(), "na".to_string(), "<T>".to_string(), "vor".to_string(), "<T>".to_string()]);
        assert_eq!(p, Pos::body(3, 0));
        // in eine Zelle einfügen
        let f = copy(&d, Pos::body(0, 0), Pos::body(1, 1));
        let cell = d.story(BODY).table(0).unwrap().rows[0].cells[0].story;
        insert_fragment(&mut d, Pos::new(cell, 0, 0), &f);
        check(&d);
        // fehlerhaftes Fragment: Verweis auf unbekannten Rahmen, Zelle ohne Story, zwei Tabellen
        let bad = Fragment {
            blocks: vec![
                Block::para(Para { runs: vec![Run::inline(Inline::Frame(999), Attr::default()), Run::plain("x\u{FFFC}")], ..Para::default() }),
                Block::table(Table { cols: vec![1.0], rows: vec![Row { cells: vec![Cell { story: 12345, ..Default::default() }], ..Default::default() }], ..Default::default() }),
                Block::table(Table { cols: vec![1.0], rows: vec![Row { cells: vec![Cell { story: 12345, ..Default::default() }], ..Default::default() }], ..Default::default() }),
            ],
            ..Default::default()
        };
        insert_fragment(&mut d, Pos::body(1, 1), &bad);
        check(&d);
    }

    #[test]
    fn einfuegen_entfernt_marken() {
        let mut d = doc_of(&["ab"]);
        d.story_mut(BODY).para_mut(0).unwrap().restyle(0, 2, &mut |a| {
            a.cmt = 3;
            a.ins = 4;
        });
        insert_inline(&mut d, Pos::body(0, 1), Inline::Comment(3), &Attr::default());
        let f = copy(&d, Pos::body(0, 0), Pos::body(0, 3));
        insert_fragment(&mut d, Pos::body(0, 3), &f);
        let p = d.story(BODY).para(0).unwrap();
        assert_eq!(p.text(), "a\u{FFFC}bab");
        assert!(p.runs.last().unwrap().a == Attr::default());
        check(&d);
    }

    #[test]
    fn zeichenformat() {
        let mut d = doc_of(&["Hallo Welt", "zwei", ""]);
        let c = table_at(&mut d, BODY, 2, 1, 1);
        set_char(&mut d, Pos::body(0, 6), Pos::body(4, 0), &CharProps { bold: Some(true), ..Default::default() });
        check(&d);
        assert_eq!(common_char(&d, Pos::body(0, 6), Pos::body(1, 4)).bold, Some(true));
        assert_eq!(common_char(&d, Pos::body(0, 0), Pos::body(1, 4)).bold, None);
        assert_eq!(common_char(&d, Pos::new(c[0], 0, 0), Pos::new(c[0], 0, 2)).bold, Some(true));
        assert_eq!(common_char(&d, Pos::body(0, 0), Pos::body(0, 3)).size, Some(12.0));
        // leerer Absatz: Format für das Tippen
        assert_eq!(attr_at(&d, Pos::body(3, 0)).p.bold, Some(true));
        assert_eq!(common_char(&d, Pos::body(0, 8), Pos::body(0, 8)).bold, Some(true));
        unset_char(&mut d, Pos::body(0, 0), Pos::body(0, 8), &CharProps { bold: Some(false), ..Default::default() });
        assert_eq!(common_char(&d, Pos::body(0, 0), Pos::body(0, 8)).bold, Some(false));
        set_char_style(&mut d, Pos::body(1, 0), Pos::body(1, 2), "Betont");
        assert_eq!(char_style_of(&d, Pos::body(1, 0), Pos::body(1, 2)), Some("Betont".into()));
        assert_eq!(char_style_of(&d, Pos::body(1, 0), Pos::body(1, 3)), None);
        assert_eq!(char_style_of(&d, Pos::body(0, 0), Pos::body(0, 3)), Some(String::new()));
        assert_eq!(common_char(&d, Pos::body(1, 0), Pos::body(1, 2)).italic, Some(true));
        set_char_style(&mut d, Pos::body(1, 0), Pos::body(1, 2), "Gibt es nicht");
        assert_eq!(char_style_of(&d, Pos::body(1, 0), Pos::body(1, 2)), Some("Betont".into()));
        set_link(&mut d, Pos::body(1, 1), Pos::body(1, 3), "https://x");
        assert_eq!(link_at(&d, Pos::body(1, 2)), Some((Pos::body(1, 1), Pos::body(1, 3), "https://x".into())));
        assert_eq!(link_at(&d, Pos::body(1, 3)), Some((Pos::body(1, 1), Pos::body(1, 3), "https://x".into())));
        assert_eq!(link_at(&d, Pos::body(1, 0)), None);
        clear_direct(&mut d, Pos::body(0, 0), Pos::body(1, 4));
        let p = d.story(BODY).para(1).unwrap();
        assert!(p.runs.iter().all(|r| r.a.p.is_empty() && r.a.cs.is_empty()));
        assert!(link_at(&d, Pos::body(1, 2)).is_some());
        set_link(&mut d, Pos::body(1, 0), Pos::body(1, 4), "");
        assert!(link_at(&d, Pos::body(1, 2)).is_none());
        assert_eq!(d.story(BODY).para(1).unwrap().runs.len(), 1);
        check(&d);
    }

    #[test]
    fn absatzformat_und_vorlagen() {
        let mut d = doc_of(&["a", "b", "c"]);
        let c = table_at(&mut d, BODY, 1, 1, 2);
        set_para(&mut d, Pos::body(0, 0), Pos::body(3, 0), &ParaProps { align: Some(Align::Right), ..Default::default() });
        assert_eq!(common_para(&d, Pos::body(0, 0), Pos::body(3, 1)).align, Some(Align::Right));
        assert_eq!(common_para(&d, Pos::new(c[1], 0, 0), Pos::new(c[1], 0, 0)).align, Some(Align::Right));
        // nur berührte: Bereich endet vor der Tabelle
        set_para(&mut d, Pos::body(0, 0), Pos::body(1, 0), &ParaProps { indent_left: Some(10.0), ..Default::default() });
        assert_eq!(common_para(&d, Pos::new(c[0], 0, 0), Pos::new(c[0], 0, 0)).indent_left, Some(0.0));
        assert_eq!(common_para(&d, Pos::body(0, 0), Pos::body(3, 0)).indent_left, None);
        unset_para(&mut d, Pos::body(0, 0), Pos::body(0, 0), &ParaProps { indent_left: Some(0.0), ..Default::default() });
        assert!(d.story(BODY).para(0).unwrap().p.indent_left.is_none());
        set_para_style(&mut d, Pos::body(0, 0), Pos::body(0, 1), "Überschrift 3");
        let p = d.story(BODY).para(0).unwrap();
        assert_eq!((p.style.as_str(), p.level), ("Überschrift 3", 2));
        assert_eq!(para_style_of(&d, Pos::body(0, 0), Pos::body(0, 0)), Some("Überschrift 3".into()));
        assert_eq!(para_style_of(&d, Pos::body(0, 0), Pos::body(2, 0)), None);
        set_para_style(&mut d, Pos::body(0, 0), Pos::body(2, 1), "Zitat");
        assert_eq!(para_style_of(&d, Pos::body(0, 0), Pos::body(2, 1)), Some("Zitat".into()));
        assert_eq!(para_style_of(&d, Pos::new(c[0], 0, 0), Pos::new(c[0], 0, 0)), Some("Zitat".into()));
        set_para_style(&mut d, Pos::body(0, 0), Pos::body(2, 1), "Unbekannt");
        assert_eq!(para_style_of(&d, Pos::body(0, 0), Pos::body(2, 1)), Some("Zitat".into()));
        set_para(&mut d, Pos::body(0, 0), Pos::body(0, 0), &ParaProps { list: Some(LIST_BULLET.into()), bg: Some(5), ..Default::default() });
        clear_para_direct(&mut d, Pos::body(0, 0), Pos::body(0, 0));
        let p = d.story(BODY).para(0).unwrap();
        assert_eq!(p.p, ParaProps { list: Some(LIST_BULLET.into()), ..Default::default() });
        check(&d);
    }

    #[test]
    fn gross_klein() {
        let mut d = doc_of(&["hallo WELT. noch ein satz", "straße"]);
        change_case(&mut d, Pos::body(0, 0), Pos::body(0, 25), Case::Title);
        assert_eq!(texts(&d, BODY)[0], "Hallo Welt. Noch Ein Satz");
        change_case(&mut d, Pos::body(0, 0), Pos::body(0, 25), Case::Sentence);
        assert_eq!(texts(&d, BODY)[0], "Hallo welt. Noch ein satz");
        change_case(&mut d, Pos::body(0, 0), Pos::body(0, 5), Case::Toggle);
        assert_eq!(texts(&d, BODY)[0], "hALLO welt. Noch ein satz");
        change_case(&mut d, Pos::body(0, 6), Pos::body(1, 6), Case::Upper);
        assert_eq!(texts(&d, BODY), vec!["hALLO WELT. NOCH EIN SATZ", "STRASSE"]);
        change_case(&mut d, Pos::body(0, 0), Pos::body(1, 7), Case::Lower);
        assert_eq!(texts(&d, BODY), vec!["hallo welt. noch ein satz", "strasse"]);
        // Satzanfang aus dem Kontext: mitten im Satz bleibt klein
        change_case(&mut d, Pos::body(0, 6), Pos::body(0, 10), Case::Sentence);
        assert_eq!(texts(&d, BODY)[0], "hallo welt. noch ein satz");
        change_case(&mut d, Pos::body(0, 12), Pos::body(0, 16), Case::Sentence);
        assert_eq!(texts(&d, BODY)[0], "hallo welt. Noch ein satz");
        // Format bleibt
        set_char(&mut d, Pos::body(1, 0), Pos::body(1, 3), &CharProps { bold: Some(true), ..Default::default() });
        change_case(&mut d, Pos::body(1, 0), Pos::body(1, 7), Case::Upper);
        assert_eq!(attr_at(&d, Pos::body(1, 3)).p.bold, Some(true));
        assert_eq!(attr_at(&d, Pos::body(1, 4)).p.bold, None);
        check(&d);
    }

    #[test]
    fn bloecke_verschieben() {
        let mut d = doc_of(&["a", "b", "c", "d"]);
        let r = move_blocks(&mut d, Pos::body(1, 0), Pos::body(2, 1), -1);
        assert_eq!(texts(&d, BODY), vec!["b", "c", "a", "d"]);
        assert_eq!(r, Some((Pos::body(0, 0), Pos::body(1, 1))));
        assert_eq!(move_blocks(&mut d, Pos::body(0, 0), Pos::body(1, 1), -1), None);
        let r = move_blocks(&mut d, Pos::body(0, 0), Pos::body(1, 1), 1);
        assert_eq!(texts(&d, BODY), vec!["a", "b", "c", "d"]);
        assert_eq!(r, Some((Pos::body(1, 0), Pos::body(2, 1))));
        // Ende am Anfang eines Absatzes: der gehört nicht dazu
        let r = move_blocks(&mut d, Pos::body(0, 0), Pos::body(1, 0), 1);
        assert_eq!(texts(&d, BODY), vec!["b", "a", "c", "d"]);
        assert_eq!(r, Some((Pos::body(1, 0), Pos::body(2, 0))));
        assert_eq!(move_blocks(&mut d, Pos::body(3, 0), Pos::body(3, 0), 1), None);
        // Tabelle darf nicht ans Ende
        let mut d = doc_of(&["a", "b"]);
        table_at(&mut d, BODY, 1, 1, 1);
        assert_eq!(move_blocks(&mut d, Pos::body(1, 0), Pos::body(1, 1), 1), None);
        assert!(move_blocks(&mut d, Pos::body(1, 0), Pos::body(1, 1), -1).is_some());
        assert_eq!(texts(&d, BODY), vec!["<T>", "a", "b"]);
        check(&d);
    }

    #[test]
    fn text_des_bereichs() {
        let mut d = doc_of(&["ab", "cd"]);
        table_at(&mut d, BODY, 1, 2, 2);
        insert_inline(&mut d, Pos::body(0, 1), Inline::Field(Field::PageCount), &Attr::default());
        assert_eq!(text_of(&d, Pos::body(0, 0), Pos::body(2, 1)), "ab\nA1\tB1\nA2\tB2\nc");
        assert_eq!(text_of(&d, Pos::body(0, 0), Pos::new(9, 0, 0)), "");
    }

    /// Kleiner Zufallsgenerator (xorshift), fester Startwert.
    pub(crate) struct Rng(pub u64);
    impl Rng {
        pub fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        pub fn n(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    /// Zufällige Position in einer zufälligen Story (auch auf Tabellen und außerhalb).
    pub(crate) fn rand_pos(d: &Doc, r: &mut Rng) -> Pos {
        let keys: Vec<u32> = d.stories.keys().copied().collect();
        let s = keys[r.n(keys.len())];
        let st = d.story(s);
        let b = r.n(st.blocks.len() + 1);
        let len = st.blocks.get(b).map(Block::len).unwrap_or(3);
        Pos::new(s, b, r.n(len + 2))
    }

    #[test]
    fn zufallstest() {
        let mut r = Rng(std::env::var("SEED").ok().and_then(|x| x.parse().ok()).unwrap_or(0x9E37_79B9_7F4A_7C15));
        let mut d = doc_of(&["Erster Absatz mit Text.", "Zweiter", "", "Dritter Absatz"]);
        table_at(&mut d, BODY, 1, 2, 2);
        let mut clip = Fragment::from_text("Zwischen\nablage");
        for _ in 0..4000 {
            let a = rand_pos(&d, &mut r);
            let b = if r.n(3) == 0 { rand_pos(&d, &mut r) } else { Pos::new(a.s, a.b + r.n(3), r.n(6)) };
            match r.n(26) {
                0 | 1 => {
                    insert_text(&mut d, a, ["x", "Wort ", "\n", "a\nb", "\t", "\u{2028}"][r.n(6)], &Attr::default());
                }
                2 => {
                    enter(&mut d, a);
                }
                3 => {
                    backspace(&mut d, a);
                }
                4 => {
                    delete_forward(&mut d, a);
                }
                5 | 6 => {
                    delete(&mut d, a, b);
                }
                7 => {
                    set_char(&mut d, a, b, &CharProps { bold: Some(r.n(2) == 0), ..Default::default() });
                }
                8 => {
                    set_para(&mut d, a, b, &ParaProps { align: Some(Align::Center), ..Default::default() });
                }
                9 => clip = copy(&d, a, b),
                10 => {
                    insert_fragment(&mut d, a, &clip);
                }
                11 => {
                    move_blocks(&mut d, a, b, if r.n(2) == 0 { -1 } else { 1 });
                }
                12 => change_case(&mut d, a, b, [Case::Upper, Case::Lower, Case::Title, Case::Sentence, Case::Toggle][r.n(5)]),
                13 => {
                    let n = d.story(a.s).blocks.len();
                    if d.stories.contains_key(&a.s) && d.stories.len() < 60 {
                        table_at(&mut d, a.s, r.n(n + 1), 1 + r.n(2), 1 + r.n(2));
                    }
                }
                14 => {
                    if d.stories.contains_key(&a.s) && d.frames.len() < 6 {
                        frame_at(&mut d, a, "Rahmen");
                    }
                }
                15 => {
                    delete_word_left(&mut d, a);
                }
                16 => {
                    delete_word_right(&mut d, a);
                }
                17 => crate::ownwrite::lists::toggle_list(&mut d, a, b, LIST_NUMBER),
                18 => crate::ownwrite::lists::set_level(&mut d, a, b, if r.n(2) == 0 { -1 } else { 1 }),
                19 => {
                    split_para(&mut d, a);
                }
                20 => {
                    insert_inline(&mut d, a, Inline::Field(Field::PageNumber { offset: 0 }), &Attr::default());
                }
                21 => {
                    // Cursorbewegungen landen immer in einem Absatz derselben oder einer verbundenen Story
                    if d.stories.contains_key(&a.s) {
                        for q in [nav::next(&d, a), nav::prev(&d, a), nav::word_left(&d, a), nav::word_right(&d, a), nav::fix_pos(&d, a), nav::story_start(&d, a.s), nav::story_end(&d, a.s)] {
                            assert!(d.story(q.s).para(q.b).is_some_and(|p| q.o <= p.len()), "{q:?}");
                        }
                    }
                    let _ = (nav::next(&d, a), nav::prev(&d, a), nav::word_at(&d, a), nav::sentence_at(&d, a), nav::common_story(&d, a, b), common_char(&d, a, b), common_para(&d, a, b), link_at(&d, a), text_of(&d, a, b));
                }
                22 => set_para_style(&mut d, a, b, ["Überschrift 2", "Standard", "Liste"][r.n(3)]),
                23 => {
                    let rev = crate::ownwrite::track::new_rev(&mut d, "A", "2026-01-01T10:00");
                    if r.n(2) == 0 {
                        crate::ownwrite::track::insert(&mut d, a, "neu", &Attr::default(), rev);
                    } else {
                        crate::ownwrite::track::delete(&mut d, a, b, rev);
                    }
                }
                24 => {
                    if r.n(2) == 0 {
                        crate::ownwrite::track::accept(&mut d, crate::ownwrite::track::Which::All);
                    } else {
                        crate::ownwrite::track::reject(&mut d, crate::ownwrite::track::Which::Range(a, b));
                    }
                }
                _ => {
                    let o = crate::ownwrite::find::FindOpts { regex: true, ..Default::default() };
                    crate::ownwrite::find::replace_all(&mut d, ["(ab|x)+", "e{2,}", "\\bWort\\b"][r.n(3)], ["$1", "e", ""][r.n(3)], &o, 0);
                }
            }
            check(&d);
            // Texte nicht explodieren lassen
            let chars: usize = d.stories.values().flat_map(|st| st.blocks.iter()).map(Block::len).sum();
            if d.body().blocks.len() > 80 || d.stories.len() > 80 || chars > 4000 {
                let e = d.end(BODY);
                delete(&mut d, Pos::body(0, 0), e);
                check(&d);
            }
        }
    }
}
