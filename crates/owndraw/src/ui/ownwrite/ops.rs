//! Bearbeiten: Auswahl, Rückgängig, Tippen, Tasten, IME, Zwischenablage, Formatieren, Suchen.
//! Alles, was das Dokument ändert, läuft über `begin` … `changed`, damit Verlauf, Satz und Speichern stimmen.

use super::{Cmd, Writer};
use crate::app::Shared;
use crate::session;
use egui::{Key, Modifiers};
use std::rc::Rc;
use owndraw_core::ownwrite::edit::{self, Fragment};
use owndraw_core::ownwrite::{find, forms, frames, lang, styleops, lists, nav, table, track};
use owndraw_core::ownwrite::{ordered, Anchor, Attr, CharProps, Doc, Field, Inline, Owner, ParaProps, Pos, ShapeKind, OBJ};

/// Art einer Änderung (gleiche Art kurz hintereinander = ein Rückgängig-Schritt).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Edit {
    Type,
    Delete,
    Other,
}

/// Stand für Rückgängig.
#[derive(Clone)]
pub struct Snap {
    d: Doc,
    cur: Pos,
    anchor: Pos,
    cells: Option<CellSel>,
    frame: Option<u32>,
    /// Beschreibung des Schritts (für die Rückgängig-Liste).
    desc: String,
}

/// Ausgewählter Zellbereich: von der Ankerzelle (`ar`, `ac`) bis zur Zelle der Schreibmarke (`r`, `c`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct CellSel {
    /// Story und Block der Tabelle.
    pub story: u32,
    pub b: usize,
    pub ar: usize,
    pub ac: usize,
    pub r: usize,
    pub c: usize,
}

impl CellSel {
    /// (r0, c0, r1, c1), sortiert.
    pub fn rect(&self) -> (usize, usize, usize, usize) {
        (self.ar.min(self.r), self.ac.min(self.c), self.ar.max(self.r), self.ac.max(self.c))
    }
}

/// Bewegungen der Schreibmarke.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Nav {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
    PageUp,
    PageDown,
    ParaUp,
    ParaDown,
}

/// Was als Nächstes mit der Maus auf der Seite aufgezogen wird.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum DrawTool {
    /// Leerer Rahmen.
    Frame,
    TextBox,
    Shape(ShapeKind),
    /// Polygon (Klicks) oder Kurve (Klicken und ziehen).
    Poly { curve: bool },
}

/// Format an der Auswahl, einmal je Zustand berechnet (für Leisten, Menüs, Seitenleiste).
#[derive(Clone, Debug, Default)]
pub struct Fmt {
    /// Aufgelöstes Zeichenformat (Feld gesetzt = in der ganzen Auswahl gleich).
    pub ch: CharProps,
    /// Aufgelöstes Absatzformat.
    pub pa: ParaProps,
    /// Absatzvorlage (None = gemischt).
    pub pstyle: Option<String>,
    /// Zeichenvorlage (None = gemischt, leer = keine).
    pub cstyle: Option<String>,
    /// Liste an der Schreibmarke: Listenvorlage und Ebene.
    pub list: Option<(String, u8)>,
}

pub(crate) type FmtKey = (u64, Pos, Pos, Option<CellSel>, Option<u32>, Option<Attr>);

/// Name für Kommentare und Änderungen: Einstellung, sonst Kontoname, sonst „Ich“.
pub fn author(sh: &Shared) -> String {
    if let Some(n) = sh.settings.extra.get("writer_author").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        return n.trim().to_string();
    }
    crate::net::with(|n| n.me.as_ref().map(|m| if m.name.is_empty() { m.email.clone() } else { m.name.clone() })).filter(|s| !s.is_empty()).unwrap_or_else(|| "Ich".into())
}

impl Writer {
    // ------------------------------------------------------------ Auswahl

    /// Textauswahl, sortiert (gleich = nur Schreibmarke).
    pub fn sel(&self) -> (Pos, Pos) {
        ordered(self.anchor, self.cur)
    }

    /// Text markiert (ohne Zellbereich und Objekt)?
    pub fn has_text_sel(&self) -> bool {
        self.cells.is_none() && self.frame.is_none() && self.anchor != self.cur
    }

    /// Irgendetwas ausgewählt (Text, Zellen oder Objekt)?
    pub fn has_sel(&self) -> bool {
        self.cells.is_some() || self.frame.is_some() || self.anchor != self.cur || !self.zu.extra.is_empty()
    }

    /// Ausgewähltes Objekt (Bild, Rahmen, Form …).
    pub fn sel_frame(&self) -> Option<u32> {
        self.frame.filter(|id| self.d.frames.contains_key(id))
    }

    /// Objekt auswählen; die Schreibmarke wandert an seinen Anker.
    pub fn select_frame(&mut self, id: u32) {
        if !self.d.frames.contains_key(&id) {
            return;
        }
        if let Some(p) = frames::frame_pos(&self.d, id) {
            self.cur = p;
            self.anchor = p;
            self.origin = p;
        }
        self.frame = Some(id);
        self.frame_extra.clear();
        if self.d.frames.get(&id).is_none_or(|f| f.group != self.group_open) {
            self.group_open = 0;
        }
        self.cells = None;
        self.pend = None;
    }

    /// Schreibmarke setzen; `extend` = Auswahl vom Ursprung bis hierher (auch über Zellen und Tabellen hinweg).
    pub fn set_cur(&mut self, p: Pos, extend: bool) {
        let p = nav::fix_pos(&self.d, self.d.clamp(p));
        self.frame = None;
        self.frame_extra.clear();
        self.group_open = 0;
        self.pend = None;
        self.goal_x = None;
        if !extend {
            self.cur = p;
            self.anchor = p;
            self.origin = p;
            self.cells = None;
            if self.sel_mode != 2 {
                self.zu.extra.clear();
                self.zu.block = None;
            }
            return;
        }
        let o = self.origin;
        if o.s == p.s {
            self.anchor = o;
            self.cur = p;
            self.cells = None;
            return;
        }
        // verschiedene Zellen derselben Tabelle → Zellbereich
        let (ca, cb) = (self.cell_chain(o.s), self.cell_chain(p.s));
        for a in &ca {
            for b in &cb {
                if a.story == b.story && a.b == b.b && (a.r, a.c) != (b.r, b.c) {
                    self.cells = Some(CellSel { story: a.story, b: a.b, ar: a.r, ac: a.c, r: b.r, c: b.c });
                    self.cur = p;
                    self.anchor = p;
                    return;
                }
            }
        }
        if let Some((a, b)) = nav::common_story(&self.d, o, p) {
            self.anchor = a;
            self.cur = b;
            self.cells = None;
        }
    }

    /// Zellen, in denen die Story `s` steckt (innerste zuerst).
    fn cell_chain(&self, mut s: u32) -> Vec<nav::CellRef> {
        let mut v = Vec::new();
        for _ in 0..16 {
            match self.d.owner(s) {
                Owner::Cell { story, b, r, c } => {
                    v.push(nav::CellRef { story, b, r, c });
                    s = story;
                }
                _ => break,
            }
        }
        v
    }

    /// Bereich markieren (beide in derselben Story).
    pub fn select(&mut self, a: Pos, b: Pos) {
        self.set_cur(a, false);
        self.set_cur(b, true);
    }

    /// Zellbereich markieren.
    pub fn select_cells(&mut self, story: u32, b: usize, r0: usize, c0: usize, r1: usize, c1: usize) {
        let Some(t) = self.d.table(story, b) else { return };
        let (r1, c1) = (r1.min(t.nrows().saturating_sub(1)), c1.min(t.ncols().saturating_sub(1)));
        self.cells = Some(CellSel { story, b, ar: r0.min(r1), ac: c0.min(c1), r: r1, c: c1 });
        self.frame = None;
        if let Some(p) = nav::cell_start(&self.d, &nav::CellRef { story, b, r: r1, c: c1 }) {
            self.cur = p;
            self.anchor = p;
        }
    }

    /// Alles auswählen: in einer Zelle erst die Zelle, dann die Tabelle, dann die ganze Story.
    pub fn select_all(&mut self) {
        if let Some(c) = self.cell() {
            let (a, b) = (nav::story_start(&self.d, self.cur.s), self.d.end(self.cur.s));
            if self.cells.is_none() && self.sel() != (a, b) && a != b {
                self.anchor = a;
                self.cur = b;
                self.origin = a;
                return;
            }
            let full = self.d.table(c.story, c.b).map(|t| (t.nrows().saturating_sub(1), t.ncols().saturating_sub(1))).unwrap_or((0, 0));
            if self.cells.map(|x| x.rect()) != Some((0, 0, full.0, full.1)) {
                self.select_cells(c.story, c.b, 0, 0, full.0, full.1);
                return;
            }
        }
        let s = self.d.root_owner(self.cur.s).0;
        let (a, b) = (Pos::new(s, 0, 0), self.d.end(s));
        self.cells = None;
        self.frame = None;
        self.origin = a;
        self.anchor = a;
        self.cur = b;
    }

    /// Zelle, in der die Schreibmarke steht.
    pub fn cell(&self) -> Option<nav::CellRef> {
        nav::cell_of(&self.d, self.cur.s)
    }

    /// Tabelle und Zellbereich, auf den Tabellenbefehle wirken: (Story, Block, r0, c0, r1, c1).
    pub fn table_ctx(&self) -> Option<(u32, usize, usize, usize, usize, usize)> {
        if let Some(cs) = self.cells {
            let (r0, c0, r1, c1) = cs.rect();
            return Some((cs.story, cs.b, r0, c0, r1, c1));
        }
        self.cell().map(|c| (c.story, c.b, c.r, c.c, c.r, c.c))
    }

    /// Bereiche, auf die Formatierung wirkt: Textauswahl, Inhalt der markierten Zellen oder Text des gewählten Rahmens.
    pub fn ranges(&self) -> Vec<(Pos, Pos)> {
        if let Some(cs) = self.cells {
            let (r0, c0, r1, c1) = cs.rect();
            return table::cell_ranges(&self.d, cs.story, cs.b, r0, c0, r1, c1);
        }
        if let Some(id) = self.sel_frame() {
            return match self.d.frames.get(&id).and_then(|f| f.story()) {
                Some(s) if s != 0 => vec![(nav::story_start(&self.d, s), self.d.end(s))],
                _ => Vec::new(),
            };
        }
        if !self.zu.extra.is_empty() {
            return self.multi_ranges();
        }
        vec![self.sel()]
    }

    /// Auswahl nach einer Änderung wieder gültig machen.
    pub fn fix_sel(&mut self) {
        if !self.d.stories.contains_key(&self.cur.s) {
            self.cur = nav::story_start(&self.d, owndraw_core::ownwrite::BODY);
            self.anchor = self.cur;
        }
        if !self.d.stories.contains_key(&self.anchor.s) || self.anchor.s != self.cur.s {
            self.anchor = self.cur;
        }
        self.cur = nav::fix_pos(&self.d, self.d.clamp(self.cur));
        self.anchor = nav::fix_pos(&self.d, self.d.clamp(self.anchor));
        if !self.d.stories.contains_key(&self.origin.s) {
            self.origin = self.anchor;
        }
        self.origin = self.d.clamp(self.origin);
        if let Some(id) = self.frame {
            if !self.d.frames.contains_key(&id) {
                self.frame = None;
            }
        }
        if let Some(cs) = self.cells {
            match self.d.table(cs.story, cs.b) {
                Some(t) if cs.ar.max(cs.r) < t.nrows() && cs.ac.max(cs.c) < t.ncols() => {}
                _ => self.cells = None,
            }
        }
    }

    // ------------------------------------------------------------ Verlauf

    fn snap(&self) -> Snap {
        Snap { d: self.d.clone(), cur: self.cur, anchor: self.anchor, cells: self.cells, frame: self.frame, desc: String::new() }
    }

    /// Beschreibung einer Änderung: Name des laufenden Befehls, sonst nach Art.
    fn describe(&self, kind: Edit) -> String {
        if !self.zu.label.is_empty() {
            return self.zu.label.clone();
        }
        match kind {
            Edit::Type => "Eingeben",
            Edit::Delete => "Löschen",
            Edit::Other => "Änderung",
        }
        .to_string()
    }

    /// Live-Zusammenarbeit: fremde Operationen `r` (gelten für den aktuellen Stand) in die Rückgängig- und
    /// Wiederherstellen-Stände übernehmen, damit Rückgängig nur eigene Schritte zurücknimmt. Höchstens `keep`
    /// Rückgängig-Schritte bleiben erhalten.
    pub(crate) fn live_rebase_history(&mut self, r: &[owndraw_core::ownwrite::collab::TOp], keep: usize) {
        use owndraw_core::ownwrite::collab as ow;
        if self.undo.len() > keep {
            self.undo.drain(..self.undo.len() - keep);
        }
        let cur = &self.d;
        for s in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            s.d = ow::rebase(&s.d, cur, r);
            s.cur = ow::clamp_pos(&s.d, ow::map_pos(r, s.cur, false));
            s.anchor = ow::clamp_pos(&s.d, ow::map_pos(r, s.anchor, false));
        }
    }

    /// Beschreibungen der Rückgängig-Schritte, der jüngste zuerst.
    pub fn undo_steps(&self) -> Vec<String> {
        self.undo.iter().rev().map(|s| s.desc.clone()).collect()
    }

    /// Beschreibungen der Wiederherstellen-Schritte, der nächste zuerst.
    pub fn redo_steps(&self) -> Vec<String> {
        self.redo.iter().rev().map(|s| s.desc.clone()).collect()
    }

    /// Macht `n` Schritte auf einmal rückgängig.
    pub fn undo_n(&mut self, n: usize, now: f64) {
        for _ in 0..n.min(self.undo.len()) {
            self.step(false, now);
        }
    }

    /// Stellt `n` Schritte auf einmal wieder her.
    pub fn redo_n(&mut self, n: usize, now: f64) {
        for _ in 0..n.min(self.redo.len()) {
            self.step(true, now);
        }
    }

    /// Vor einer Änderung: Stand für Rückgängig sichern. Tippen/Löschen kurz hintereinander zählt als ein Schritt.
    pub fn begin(&mut self, kind: Edit, now: f64) {
        let merge = kind != Edit::Other && self.last.0 == kind && now - self.last.1 < 2.0 && self.last.2 == self.cur && !self.undo.is_empty() && self.redo.is_empty();
        if !merge {
            let mut sn = self.snap();
            sn.desc = self.describe(kind);
            self.undo.push(sn);
            if self.undo.len() > 300 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = (kind, now, self.cur);
        self.began = true;
    }

    /// Nach einer Änderung: Auswahl prüfen, neu setzen, speichern, Schreibmarke zeigen.
    pub fn changed(&mut self, now: f64) {
        // Geschützte Bereiche: Änderung zurücknehmen (außer beim Aktualisieren von Verzeichnissen und Verknüpfungen)
        let began = std::mem::take(&mut self.began);
        if !std::mem::take(&mut self.prot_ok) && began {
            let viol = self.undo.last().and_then(|s| owndraw_core::ownwrite::notes::protected_changed(&s.d, &self.d, s.cur));
            if let Some(id) = viol {
                if let Some(s) = self.undo.pop() {
                    self.d = s.d;
                    self.cur = s.cur;
                    self.anchor = s.anchor;
                    self.origin = s.anchor;
                    self.cells = s.cells;
                    self.frame = s.frame;
                    self.last = (Edit::Other, now, self.cur);
                    let name = self.d.sections.get(&id).map(|x| x.name.clone()).unwrap_or_default();
                    self.prot_hint = Some(format!("Der Bereich „{name}“ ist geschützt und kann nicht geändert werden (Format ▸ Bereiche …)."));
                    self.fix_sel();
                    self.touch(now);
                    return;
                }
            }
        }
        self.fix_sel();
        self.fix_folds();
        self.fix_numbers();
        if !self.d.xforms.is_empty() {
            owndraw_core::ownwrite::xforms::sync_from_controls(&mut self.d);
        }
        self.multi_fix();
        self.find.mark_all = false;
        self.last.1 = now;
        self.last.2 = self.cur;
        self.reveal = true;
        self.touch(now);
    }

    /// Eine Änderung am Dokument als ein Rückgängig-Schritt.
    pub fn apply<R>(&mut self, now: f64, f: impl FnOnce(&mut Doc) -> R) -> R {
        self.begin(Edit::Other, now);
        let r = f(&mut self.d);
        self.changed(now);
        r
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self, now: f64) {
        self.step(false, now);
    }

    pub fn redo(&mut self, now: f64) {
        self.step(true, now);
    }

    fn step(&mut self, redo: bool, now: f64) {
        let mut cur = self.snap();
        let (from, to) = if redo { (&mut self.redo, &mut self.undo) } else { (&mut self.undo, &mut self.redo) };
        let Some(s) = from.pop() else { return };
        cur.desc = s.desc.clone();
        to.push(cur);
        self.d = s.d;
        self.cur = s.cur;
        self.anchor = s.anchor;
        self.origin = s.anchor;
        self.cells = s.cells;
        self.frame = s.frame;
        self.pend = None;
        self.preedit = None;
        self.last = (Edit::Other, now, self.cur);
        self.prot_ok = true;
        if self.ac_seen.is_some() {
            self.ac_seen = Some(u32::MAX);
        }
        self.changed(now);
    }

    // ------------------------------------------------------------ Tippen und Löschen

    /// Format, mit dem an der Schreibmarke getippt wird.
    pub fn type_attr(&self) -> Attr {
        self.pend.clone().unwrap_or_else(|| edit::attr_at(&self.d, self.cur).for_typing())
    }

    /// Änderungs-ID, wenn aufgezeichnet wird (sonst 0).
    pub fn rev_id(&mut self) -> u32 {
        if self.d.set.track || self.protect_mode() == Some(2) {
            track::new_rev(&mut self.d, &self.author, &session::rfc3339_now())
        } else {
            0
        }
    }

    pub(crate) fn place(&mut self, p: Pos) {
        self.zu.extra.clear();
        self.zu.block = None;
        self.cur = p;
        self.anchor = p;
        self.origin = p;
        self.cells = None;
        self.frame = None;
    }

    /// Löscht die Auswahl (ohne Verlauf); `true`, wenn etwas ausgewählt war.
    pub(crate) fn delete_sel(&mut self) -> bool {
        if let Some(id) = self.frame.take() {
            if let Some(p) = frames::remove_frame(&mut self.d, id) {
                self.place(p);
            }
            return true;
        }
        if let Some(cs) = self.cells.take() {
            let (r0, c0, r1, c1) = cs.rect();
            table::clear_cells(&mut self.d, cs.story, cs.b, r0, c0, r1, c1);
            return true;
        }
        if !self.zu.extra.is_empty() {
            return self.delete_multi();
        }
        let (a, b) = self.sel();
        if a == b {
            return false;
        }
        let rev = self.rev_id();
        let p = if rev != 0 { track::delete(&mut self.d, a, b, rev) } else { edit::delete(&mut self.d, a, b) };
        self.place(p);
        true
    }

    /// Text vor der Schreibmarke im selben Absatz (höchstens `n` Zeichen).
    pub fn text_before(&self, n: usize) -> String {
        let Some(p) = self.d.para(self.cur) else { return String::new() };
        let t: Vec<char> = p.text().chars().collect();
        let o = self.cur.o.min(t.len());
        t[o.saturating_sub(n)..o].iter().filter(|c| **c != OBJ).collect()
    }

    /// Text tippen (ersetzt die Auswahl; beachtet Überschreiben, AutoKorrektur, Änderungen aufzeichnen).
    pub fn type_text(&mut self, s: &str, now: f64) {
        if self.read_only() || self.cell_locked() || s.is_empty() {
            return;
        }
        let single = s.chars().count() == 1;
        let kind = if single && !s.chars().all(char::is_whitespace) && !self.has_sel() { Edit::Type } else { Edit::Other };
        self.begin(kind, now);
        let a = self.type_attr();
        let had = self.delete_sel();
        let mut text = s.to_string();
        if single && !had && self.view.auto_correct && self.preedit.is_none() {
            let ch = s.chars().next().unwrap_or(' ');
            if self.auto_format(ch, &a, now) {
                text.clear();
            }
            let before = self.text_before(48);
            // eigene Ersetzungen gehen vor: das Wort vor der Schreibmarke wird an einer Wortgrenze ersetzt
            // Sprache der Textstelle: wählt die Ersetzungstabelle (eigene Einträge je Sprache, Tippfehlertabelle)
            let boundary = ch.is_whitespace() || ".,;:!?)".contains(ch);
            let code = if boundary {
                let sp = lang::doc::para_scopes(&self.d, self.cur);
                match lang::doc::scope_in(&sp, self.cur.o.saturating_sub(1)) {
                    lang::Scope::Lang(l) => l.code(),
                    _ => "",
                }
            } else {
                ""
            };
            let tok = boundary.then(|| before.rsplit(char::is_whitespace).next().unwrap_or("")).filter(|t| !t.is_empty());
            let own = tok
                .and_then(|t| {
                    let by_lang = self.ac_lang.iter().find(|(l, k, _)| !code.is_empty() && l == code && k == t).map(|(_, k, v)| (k, v));
                    by_lang.or_else(|| self.ac_user.as_ref()?.iter().find(|(k, _)| k == t).map(|(k, v)| (k, v)))
                })
                .map(|(k, v)| lang::Correction { remove: k.chars().count(), insert: v.clone(), consume_typed: false });
            let acx;
            let ac = if code.is_empty() {
                &self.ac
            } else {
                acx = lang::AcOpts { lang: code.to_string(), ..self.ac.clone() };
                &acx
            };
            if let Some(c) = own.or_else(|| lang::autocorrect_with(&before, ch, ac)) {
                let mut p0 = self.cur;
                p0.o = p0.o.saturating_sub(c.remove);
                let p = edit::delete(&mut self.d, p0, self.cur);
                let p = edit::insert_text(&mut self.d, p, &c.insert, &a);
                self.place(p);
                if c.consume_typed {
                    text.clear();
                }
            }
        }
        if self.overwrite && !had && single {
            let len = self.d.para(self.cur).map(|p| p.len()).unwrap_or(0);
            if self.cur.o < len {
                let mut e = self.cur;
                e.o += 1;
                edit::delete(&mut self.d, self.cur, e);
            }
        }
        if !text.is_empty() {
            let rev = self.rev_id();
            let p = if rev != 0 { track::insert(&mut self.d, self.cur, &text, &a, rev) } else { edit::insert_text(&mut self.d, self.cur, &text, &a) };
            self.place(p);
        }
        self.pend = None;
        self.changed(now);
    }

    /// Enter: neuer Absatz (Folgevorlage, Listen beenden …).
    pub fn enter(&mut self, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        self.begin(Edit::Other, now);
        let a = self.type_attr();
        self.delete_sel();
        let rev = self.rev_id();
        let p = if rev != 0 { track::insert(&mut self.d, self.cur, "\n", &a, rev) } else { edit::enter(&mut self.d, self.cur) };
        self.place(p);
        self.changed(now);
    }

    /// Rücktaste (`word` = ganzes Wort).
    pub fn backspace(&mut self, word: bool, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        self.begin(if self.has_sel() { Edit::Other } else { Edit::Delete }, now);
        if !self.delete_sel() {
            let rev = self.rev_id();
            let cur = self.cur;
            let p = if rev != 0 || word {
                let a = if word { nav::word_left(&self.d, cur) } else { nav::prev(&self.d, cur) };
                if a.s != cur.s || a == cur {
                    cur
                } else if rev != 0 {
                    track::delete_dir(&mut self.d, a, cur, rev, true)
                } else {
                    edit::delete(&mut self.d, a, cur)
                }
            } else {
                edit::backspace(&mut self.d, cur)
            };
            self.place(p);
        }
        self.changed(now);
    }

    /// Entf (`word` = ganzes Wort).
    pub fn delete_fwd(&mut self, word: bool, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        self.begin(if self.has_sel() { Edit::Other } else { Edit::Delete }, now);
        if !self.delete_sel() {
            let rev = self.rev_id();
            let cur = self.cur;
            let p = if rev != 0 || word {
                let b = if word { nav::word_right(&self.d, cur) } else { nav::next(&self.d, cur) };
                if b.s != cur.s || b == cur {
                    cur
                } else if rev != 0 {
                    track::delete_dir(&mut self.d, cur, b, rev, false)
                } else {
                    edit::delete(&mut self.d, cur, b)
                }
            } else {
                edit::delete_forward(&mut self.d, cur)
            };
            self.place(p);
        }
        self.changed(now);
    }

    /// Zeichen-Element (Feld, Textmarke …) an der Schreibmarke einfügen.
    pub fn insert_inline(&mut self, inl: Inline, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        self.begin(Edit::Other, now);
        let a = self.type_attr();
        self.delete_sel();
        let p = edit::insert_inline(&mut self.d, self.cur, inl, &a);
        self.place(p);
        self.changed(now);
    }

    /// Feld einfügen.
    pub fn insert_field(&mut self, f: Field, now: f64) {
        self.insert_inline(Inline::Field(f), now);
    }

    /// Tabulator: in Tabellen nächste/vorige Zelle (am Ende neue Zeile), am Anfang eines Listenabsatzes Ebene ändern,
    /// sonst Tabulatorzeichen.
    pub fn tab(&mut self, back: bool, now: f64) {
        // Formular: Tab springt in Aktivierungsreihenfolge von Steuerelement zu Steuerelement
        if self.tab_control(back) {
            return;
        }
        if let Some(c) = self.cell() {
            let next = if back { nav::prev_cell(&self.d, &c) } else { nav::next_cell(&self.d, &c) };
            let next = match next {
                Some(n) => Some(n),
                None if !back && !self.read_only() => {
                    let cp = table::CellPos { story: c.story, b: c.b, r: c.r, c: c.c };
                    self.begin(Edit::Other, now);
                    table::insert_rows(&mut self.d, &cp, 1, true);
                    self.touch(now);
                    nav::next_cell(&self.d, &c)
                }
                None => None,
            };
            if let Some(n) = next {
                if let Some(p) = nav::cell_start(&self.d, &n) {
                    let s = p.s;
                    self.set_cur(p, false);
                    // Inhalt der Zelle markieren
                    let e = self.d.end(s);
                    if e != p && e.s == p.s {
                        self.set_cur(e, true);
                    }
                    self.reveal = true;
                }
            }
            return;
        }
        if self.read_only() {
            return;
        }
        if self.cur.o == 0 && !self.has_text_sel() && lists::list_of(&self.d, self.cur).is_some() {
            let cur = self.cur;
            self.apply(now, |d| lists::set_level(d, cur, cur, if back { -1 } else { 1 }));
            return;
        }
        if !back {
            self.type_text("\t", now);
        }
    }

    /// Steuerelement, das genau markiert ist (Auswahl = das eine Zeichen).
    fn selected_control(&self) -> Option<Pos> {
        let (a, b) = self.sel();
        if a.s != b.s || a.b != b.b || b.o != a.o + 1 {
            return None;
        }
        matches!(self.d.para(a)?.inline_at(a.o), Some(Inline::Control(_))).then_some(a)
    }

    /// Tab im Formular: Ist ein Steuerelement markiert, geht es zum nächsten in Aktivierungsreihenfolge (Umschalt+Tab zum
    /// vorigen). Mit „Automatischer Steuerelement-Fokus“ springt Tab aus dem Text auch zum ersten Steuerelement.
    /// `true` = Taste verbraucht.
    fn tab_control(&mut self, back: bool) -> bool {
        let from = self.selected_control();
        if from.is_none() && !(self.d.set.form.auto_focus && !self.has_text_sel() && self.cell().is_none()) {
            return false;
        }
        match forms::next_control(&self.d, from, back) {
            Some(f) => {
                super::canvas::forms::focus(self, f.pos);
                true
            }
            None => false,
        }
    }

    // ------------------------------------------------------------ Bewegen

    /// Schreibmarke bewegen (`extend` = markieren).
    pub fn nav(&mut self, n: Nav, extend: bool) {
        let extend = extend || self.sel_mode == 1;
        if let (true, Some(cs)) = (extend, self.cells) {
            if self.nav_cells(cs, n) {
                return;
            }
        }
        if !extend && self.has_text_sel() && matches!(n, Nav::Left | Nav::Right) {
            let (a, b) = self.sel();
            self.set_cur(if n == Nav::Left { a } else { b }, false);
            self.reveal = true;
            return;
        }
        let cur = self.cur;
        let mut goal = None;
        let p = match n {
            // gemischte bzw. rechts-nach-links-Schrift: optisch bewegen
            Nav::Left | Nav::Right => {
                let dir = if n == Nav::Left { -1 } else { 1 };
                let lay = self.layout();
                let (vm, rtl) = (lay.visual_move(cur, dir), lay.line_rtl(cur));
                vm.unwrap_or_else(|| if (dir < 0) != rtl { nav::prev(&self.d, cur) } else { nav::next(&self.d, cur) })
            }
            Nav::WordLeft => nav::word_left(&self.d, cur),
            Nav::WordRight => nav::word_right(&self.d, cur),
            Nav::LineStart => self.layout().line_bounds(cur).0,
            Nav::LineEnd => self.layout().line_bounds(cur).1,
            Nav::DocStart => {
                let s = if nav::story_start(&self.d, cur.s) == cur { self.d.root_owner(cur.s).0 } else { cur.s };
                nav::story_start(&self.d, s)
            }
            Nav::DocEnd => {
                let s = if self.d.end(cur.s) == cur { self.d.root_owner(cur.s).0 } else { cur.s };
                self.d.end(s)
            }
            Nav::Up | Nav::Down | Nav::PageUp | Nav::PageDown => {
                let gx = self.goal_x.or_else(|| self.layout().caret(cur).map(|c| c.x)).unwrap_or(0.0);
                goal = Some(gx);
                let dir = if matches!(n, Nav::Up | Nav::PageUp) { -1 } else { 1 };
                let steps = if matches!(n, Nav::PageUp | Nav::PageDown) { self.lines_per_view() } else { 1 };
                let mut p = cur;
                for _ in 0..steps {
                    match self.layout().vertical(p, gx, dir) {
                        Some(q) if q != p => p = q,
                        _ => break,
                    }
                }
                if p == cur {
                    // oberste/unterste Zeile: an Zeilenanfang bzw. -ende
                    let lb = self.layout().line_bounds(cur);
                    if dir < 0 { lb.0 } else { lb.1 }
                } else {
                    p
                }
            }
            Nav::ParaUp => {
                if cur.o > 0 {
                    Pos::new(cur.s, cur.b, 0)
                } else {
                    let q = nav::prev(&self.d, cur);
                    if q.s == cur.s { Pos::new(q.s, q.b, 0) } else { q }
                }
            }
            Nav::ParaDown => {
                let e = nav::para_bounds(&self.d, cur).1;
                nav::next(&self.d, e)
            }
        };
        self.set_cur(p, extend);
        self.goal_x = goal;
        self.reveal = true;
    }

    /// Zellauswahl mit Umschalt+Pfeil erweitern.
    fn nav_cells(&mut self, mut cs: CellSel, n: Nav) -> bool {
        let Some(t) = self.d.table(cs.story, cs.b) else { return false };
        let (nr, nc) = (t.nrows(), t.ncols());
        match n {
            Nav::Left | Nav::WordLeft if cs.c > 0 => cs.c -= 1,
            Nav::Right | Nav::WordRight if cs.c + 1 < nc => cs.c += 1,
            Nav::Up if cs.r > 0 => cs.r -= 1,
            Nav::Down if cs.r + 1 < nr => cs.r += 1,
            Nav::LineStart => cs.c = 0,
            Nav::LineEnd => cs.c = nc.saturating_sub(1),
            Nav::Left | Nav::Right | Nav::Up | Nav::Down | Nav::WordLeft | Nav::WordRight => return true,
            _ => return false,
        }
        self.cells = Some(cs);
        if let Some(p) = nav::cell_start(&self.d, &nav::CellRef { story: cs.story, b: cs.b, r: cs.r, c: cs.c }) {
            self.cur = p;
            self.anchor = p;
        }
        self.reveal = true;
        true
    }

    fn lines_per_view(&self) -> usize {
        let h = if self.geo.view.is_positive() { self.geo.view.height() } else { 600.0 };
        ((h / (self.geo.k.max(0.1) * 16.0)) as usize).clamp(4, 80)
    }

    /// Zu einer Stelle springen (Navigator, Verweise, Suche).
    pub fn goto(&mut self, p: Pos) {
        self.set_cur(p, false);
        self.reveal = true;
    }

    /// Seite, auf der die Schreibmarke steht (0-basiert).
    pub fn cur_page(&mut self) -> usize {
        let cur = self.cur;
        self.layout().page_of(cur)
    }

    /// Name der Seitenvorlage an der Schreibmarke.
    pub fn cur_page_style(&mut self) -> String {
        let cur = self.cur;
        let lay = self.layout();
        lay.pages.get(lay.page_of(cur)).map(|p| p.style.clone()).unwrap_or_else(|| "Standard".into())
    }

    /// Verarbeitet eine Taste in der Dokumentansicht (Bewegen, Löschen, Enter, Tab, Esc). `true` = verbraucht.
    pub fn key(&mut self, key: Key, m: Modifiers, sh: &mut Shared, ctx: &egui::Context) -> bool {
        let now = sh.now;
        // Wortergänzung: Enter übernimmt den Vorschlag
        if matches!(key, Key::Enter | Key::Tab) && !m.any() && super::extra::accept_completion(self, now, key) {
            return true;
        }
        if m.alt && matches!(key, Key::ArrowDown | Key::ArrowUp) && super::extra::cycle_completion(self, key == Key::ArrowDown) {
            return true;
        }
        let (cmd, shift) = (m.command, m.shift);
        // Polygon/Kurve zeichnen: Enter beendet, Rücktaste nimmt den letzten Punkt zurück
        if !self.poly.is_empty() && matches!(self.draw_tool, Some(DrawTool::Poly { .. })) {
            match key {
                Key::Enter => {
                    self.finish_poly(false, now);
                    return true;
                }
                Key::Backspace | Key::Delete => {
                    self.poly.pop();
                    return true;
                }
                _ => {}
            }
        }
        // Punkte bearbeiten: Entf löscht den gewählten Knoten
        if self.edit_pts.is_some() && matches!(key, Key::Delete | Key::Backspace) {
            return self.node_delete(now);
        }
        // Objekt ausgewählt: Pfeile schieben, Enter geht in den Text, Esc hebt auf
        if let Some(id) = self.sel_frame() {
            let step = if m.alt { 0.5 } else { 3.0 };
            let d = match key {
                Key::ArrowLeft => Some((-step, 0.0)),
                Key::ArrowRight => Some((step, 0.0)),
                Key::ArrowUp => Some((0.0, -step)),
                Key::ArrowDown => Some((0.0, step)),
                _ => None,
            };
            if let Some((dx, dy)) = d {
                if !self.read_only() && self.d.frames.get(&id).is_some_and(|f| f.anchor != Anchor::AsChar && !f.protect[1]) {
                    self.begin(Edit::Delete, now);
                    if let Some(f) = self.d.frames.get_mut(&id) {
                        f.x += dx;
                        f.y += dy;
                    }
                    self.fix_sel();
                    self.touch(now);
                }
                return true;
            }
            match key {
                Key::Enter => {
                    if let Some(s) = self.d.frames.get(&id).and_then(|f| f.story()).filter(|s| *s != 0) {
                        let p = nav::story_start(&self.d, s);
                        self.set_cur(p, false);
                    } else {
                        self.run(Cmd::EditObject, sh, ctx);
                    }
                    return true;
                }
                Key::Escape => {
                    let p = self.cur;
                    self.set_cur(p, false);
                    return true;
                }
                _ => {}
            }
        }
        match key {
            Key::ArrowLeft => self.nav(if cmd { Nav::WordLeft } else { Nav::Left }, shift),
            Key::ArrowRight => self.nav(if cmd { Nav::WordRight } else { Nav::Right }, shift),
            Key::ArrowUp => self.nav(if cmd { Nav::ParaUp } else { Nav::Up }, shift),
            Key::ArrowDown => self.nav(if cmd { Nav::ParaDown } else { Nav::Down }, shift),
            Key::Home => self.nav(if cmd { Nav::DocStart } else { Nav::LineStart }, shift),
            Key::End => self.nav(if cmd { Nav::DocEnd } else { Nav::LineEnd }, shift),
            Key::PageUp => self.nav(Nav::PageUp, shift),
            Key::PageDown => self.nav(Nav::PageDown, shift),
            Key::Enter => {
                if !self.auto_rule(now) {
                    self.enter(now)
                }
            }
            Key::Backspace => self.backspace(cmd, now),
            Key::Delete => self.delete_fwd(cmd, now),
            Key::Tab => self.tab(shift, now),
            Key::Insert => self.overwrite = !self.overwrite,
            Key::Escape => {
                if self.brush.take().is_some() || self.draw_tool.take().is_some() || self.edit_pts.take().is_some() {
                    self.poly.clear();
                    self.brush_multi = false;
                    self.brush_para = None;
                } else if self.find.open {
                    self.find.open = false;
                } else if self.sel_mode != 0 || !self.zu.extra.is_empty() {
                    self.sel_mode = 0;
                    self.zu.extra.clear();
                    self.zu.block = None;
                } else if self.has_sel() {
                    let p = self.cur;
                    self.set_cur(p, false);
                } else if self.cur.s != owndraw_core::ownwrite::BODY {
                    // aus Kopfzeile, Fußnote, Rahmen zurück in den Text
                    self.leave_story();
                } else if self.view.fullscreen {
                    self.run(Cmd::FullScreen, sh, ctx);
                } else {
                    return false;
                }
            }
            _ => return false,
        }
        true
    }

    /// Aus Kopf-/Fußzeile, Note oder Rahmen zurück an die Ankerstelle im umgebenden Text.
    pub fn leave_story(&mut self) {
        let (root, owner) = self.d.root_owner(self.cur.s);
        let p = match owner {
            Owner::Frame(id) => {
                self.select_frame(id);
                return;
            }
            Owner::Note(id) => owndraw_core::ownwrite::notes::note_anchor(&self.d, id).map(|p| nav::next(&self.d, p)),
            Owner::Header(_) | Owner::Footer(_) => {
                // erste Zeile des Haupttexts auf der aktuellen Seite
                let page = self.cur_page();
                self.lay().pages.get(page).and_then(|pg| pg.lines().find(|l| l.root == owndraw_core::ownwrite::BODY)).map(|l| Pos::new(l.story, l.b, l.start))
            }
            _ if root != self.cur.s => Some(nav::story_start(&self.d, root)),
            _ => None,
        };
        let p = p.unwrap_or_else(|| nav::story_start(&self.d, owndraw_core::ownwrite::BODY));
        self.goto(p);
    }

    // ------------------------------------------------------------ IME / Bildschirmtastatur

    fn clear_preedit(&mut self) {
        if let Some((a, b)) = self.preedit.take() {
            let p = edit::delete(&mut self.d, a, b);
            self.place(p);
            self.rev += 1;
        }
    }

    /// IME-Ereignis (Wortvorschläge der Bildschirmtastatur, asiatische Eingabe).
    pub fn ime(&mut self, ime: &egui::ImeEvent, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        match ime {
            egui::ImeEvent::Preedit { text, .. } => {
                if text.is_empty() && self.preedit.is_none() {
                    return;
                }
                if self.preedit.is_none() && self.has_sel() {
                    self.begin(Edit::Other, now);
                    self.delete_sel();
                }
                let a = self.type_attr();
                self.clear_preedit();
                if !text.is_empty() {
                    let s = self.cur;
                    let e = edit::insert_text(&mut self.d, s, &text.replace('\n', " "), &a);
                    self.preedit = Some((s, e));
                    self.place(e);
                    self.rev += 1;
                }
            }
            egui::ImeEvent::Commit(t) => {
                if t.is_empty() && self.preedit.is_none() {
                    return;
                }
                self.clear_preedit();
                if t != "\n" && !t.is_empty() {
                    self.type_text(t, now);
                }
            }
            egui::ImeEvent::DeleteSurrounding { before_chars, after_chars } => {
                self.clear_preedit();
                let (mut a, mut b) = (self.cur, self.cur);
                a.o = a.o.saturating_sub(*before_chars);
                b.o = (b.o + *after_chars).min(self.d.para(b).map(|p| p.len()).unwrap_or(0));
                if a != b {
                    self.begin(Edit::Delete, now);
                    let p = edit::delete(&mut self.d, a, b);
                    self.place(p);
                    self.changed(now);
                }
            }
            _ => {}
        }
    }

    /// Unterstrichener IME-Vorschlag (für die Anzeige).
    pub fn preedit(&self) -> Option<(Pos, Pos)> {
        self.preedit
    }

    // ------------------------------------------------------------ Zwischenablage

    /// Ausschnitt der Auswahl samt reinem Text.
    pub fn sel_fragment(&self) -> Option<(String, Fragment)> {
        if let Some(id) = self.sel_frame() {
            let p = frames::frame_pos(&self.d, id)?;
            let f = edit::copy(&self.d, p, Pos::new(p.s, p.b, p.o + 1));
            return Some((String::new(), f));
        }
        if let Some(cs) = self.cells {
            // Teil-Tabelle: Kopie des Dokuments auf den Bereich zuschneiden
            let (r0, c0, r1, c1) = cs.rect();
            let mut d = self.d.clone();
            let (nr, nc) = d.table(cs.story, cs.b).map(|t| (t.nrows(), t.ncols()))?;
            if r1 + 1 < nr {
                table::delete_rows(&mut d, cs.story, cs.b, r1 + 1, nr - 1);
            }
            if r0 > 0 {
                table::delete_rows(&mut d, cs.story, cs.b, 0, r0 - 1);
            }
            if c1 + 1 < nc {
                table::delete_cols(&mut d, cs.story, cs.b, c1 + 1, nc - 1);
            }
            if c0 > 0 {
                table::delete_cols(&mut d, cs.story, cs.b, 0, c0 - 1);
            }
            let f = edit::copy(&d, Pos::new(cs.story, cs.b, 0), Pos::new(cs.story, cs.b + 1, 0));
            let t = f.to_text();
            return Some((t, f));
        }
        if !self.zu.extra.is_empty() {
            let t = self.sel_text();
            return Some((t.clone(), Fragment::from_text(&t)));
        }
        let (a, b) = self.sel();
        if a == b {
            return None;
        }
        let f = edit::copy(&self.d, a, b);
        Some((f.to_text(), f))
    }

    /// Reiner Text der Auswahl.
    pub fn sel_text(&self) -> String {
        let (a, b) = self.sel();
        if self.cells.is_some() || self.frame.is_some() {
            return self.sel_fragment().map(|x| x.0).unwrap_or_default();
        }
        if !self.zu.extra.is_empty() {
            return self.multi_ranges().iter().map(|(x, y)| edit::text_of(&self.d, *x, *y)).collect::<Vec<_>>().join("\n");
        }
        edit::text_of(&self.d, a, b)
    }

    pub fn copy(&mut self, ctx: &egui::Context) {
        if let Some((t, f)) = self.sel_fragment() {
            // Objekte haben keinen Text: Platzhalter, damit das Einfügen sie wiedererkennt
            let t = if t.is_empty() { "\u{FFFC}".to_string() } else { t };
            ctx.copy_text(t.clone());
            self.clip = Some((t, f));
        }
    }

    /// Die Auswahl als HTML (für andere Programme beim Kopieren).
    pub fn sel_html(&self, f: &Fragment) -> String {
        let mut d = owndraw_core::ownwrite::io::text::import_text("");
        d.styles = self.d.styles.clone();
        let p = owndraw_core::ownwrite::Pos::new(owndraw_core::ownwrite::BODY, 0, 0);
        edit::insert_fragment(&mut d, p, f);
        owndraw_core::ownwrite::io::html::export(&d, &self.doc.images.files, "")
    }

    /// Kopieren in die System-Zwischenablage: Text und, wo die Plattform es kann, zusätzlich HTML mit Formaten.
    pub fn copy_rich(&mut self, ctx: &egui::Context, sh: &Shared) {
        if let Some((t, f)) = self.sel_fragment() {
            let t = if t.is_empty() { "\u{FFFC}".to_string() } else { t };
            let html = self.sel_html(&f);
            if !sh.platform.clipboard_set_html(&html, &t) {
                ctx.copy_text(t.clone());
            }
            self.clip = Some((t, f));
        }
    }

    /// Ausschneiden mit [`Self::copy_rich`].
    pub fn cut_rich(&mut self, ctx: &egui::Context, sh: &Shared, now: f64) {
        if self.read_only() || self.cell_locked() || !self.has_sel() {
            return;
        }
        self.copy_rich(ctx, sh);
        self.begin(Edit::Other, now);
        self.delete_sel();
        self.changed(now);
    }

    pub fn cut(&mut self, ctx: &egui::Context, now: f64) {
        if self.read_only() || self.cell_locked() || !self.has_sel() {
            return;
        }
        self.copy(ctx);
        self.begin(Edit::Other, now);
        self.delete_sel();
        self.changed(now);
    }

    /// Text aus der System-Zwischenablage einfügen; stammt er von hier, kommt er mit Formaten und Objekten zurück.
    pub fn paste_text(&mut self, s: &str, now: f64) {
        let norm = |t: &str| t.replace("\r\n", "\n").trim_end().to_string();
        if let Some((t, f)) = &self.clip {
            if norm(t) == norm(s) {
                let f = f.clone();
                self.paste_fragment(&f, now);
                return;
            }
        }
        self.paste_plain(s, now);
    }

    /// Einfügen aus dem Menü, wenn die System-Zwischenablage nicht gelesen werden kann.
    pub fn paste_internal(&mut self, plain: bool, now: f64) -> bool {
        let Some((t, f)) = self.clip.clone() else { return false };
        if plain {
            self.paste_plain(&t, now);
        } else {
            self.paste_fragment(&f, now);
        }
        true
    }

    /// Unformatierten Text einfügen.
    pub fn paste_plain(&mut self, s: &str, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        let s: String = s.replace("\r\n", "\n").replace('\r', "\n").chars().filter(|c| *c != OBJ).collect();
        if s.is_empty() {
            return;
        }
        self.clear_preedit();
        self.begin(Edit::Other, now);
        let a = self.type_attr();
        self.delete_sel();
        let rev = self.rev_id();
        let p = if rev != 0 { track::insert(&mut self.d, self.cur, &s, &a, rev) } else { edit::insert_text(&mut self.d, self.cur, &s, &a) };
        self.place(p);
        self.changed(now);
    }

    /// Ausschnitt mit Formaten einfügen.
    pub fn paste_fragment(&mut self, f: &Fragment, now: f64) {
        if self.read_only() || self.cell_locked() {
            return;
        }
        self.clear_preedit();
        self.begin(Edit::Other, now);
        self.delete_sel();
        let p = edit::insert_fragment(&mut self.d, self.cur, f);
        self.place(p);
        self.changed(now);
    }

    // ------------------------------------------------------------ Formatieren

    /// Format an der Auswahl (zwischengespeichert, solange sich nichts ändert).
    pub fn fmt(&self) -> Rc<Fmt> {
        let key: FmtKey = (self.rev, self.cur, self.anchor, self.cells, self.frame, self.pend.clone());
        if let Some((k, f)) = &*self.fmt_cache.borrow() {
            if *k == key {
                return f.clone();
            }
        }
        let f = Rc::new(Fmt { ch: self.char_now(), pa: self.para_now(), pstyle: self.para_style_now(), cstyle: self.char_style_now(), list: lists::list_of(&self.d, self.cur) });
        *self.fmt_cache.borrow_mut() = Some((key, f.clone()));
        f
    }

    /// Bereich für Zeichenformat: Auswahl, sonst das Wort unter der Schreibmarke (wenn sie mitten darin steht).
    fn char_ranges(&self) -> Option<Vec<(Pos, Pos)>> {
        if self.has_sel() {
            return Some(self.ranges());
        }
        let (a, b) = nav::word_at(&self.d, self.cur);
        if a.s == self.cur.s && a.b == self.cur.b && b.b == self.cur.b && a.o < self.cur.o && self.cur.o < b.o {
            return Some(vec![(a, b)]);
        }
        None
    }

    /// Zeichenformat setzen (Auswahl, Wort oder – ohne beides – für den nächsten getippten Text).
    pub fn set_char(&mut self, set: &CharProps, now: f64) {
        if self.read_only() {
            return;
        }
        match self.char_ranges() {
            Some(rs) => {
                self.begin(Edit::Other, now);
                for (a, b) in rs {
                    edit::set_char(&mut self.d, a, b, set);
                    styleops::auto_update(&mut self.d, a, b);
                }
                self.changed(now);
            }
            None => {
                let mut a = self.type_attr();
                a.p.apply(set);
                self.pend = Some(a);
            }
        }
    }

    /// Direkte Zeichenformatierung der in `which` gesetzten Felder entfernen.
    pub fn unset_char(&mut self, which: &CharProps, now: f64) {
        if self.read_only() {
            return;
        }
        match self.char_ranges() {
            Some(rs) => {
                self.begin(Edit::Other, now);
                for (a, b) in rs {
                    edit::unset_char(&mut self.d, a, b, which);
                }
                self.changed(now);
            }
            None => {
                let mut a = self.type_attr();
                a.p.unset(which);
                self.pend = Some(a);
            }
        }
    }

    /// Schalter (Fett, Kursiv …): `get` liest den Zustand aus dem aufgelösten Format, `set` schreibt ihn.
    pub fn toggle_char(&mut self, get: fn(&CharProps) -> Option<bool>, set: fn(&mut CharProps, bool), now: f64) {
        let on = get(&self.char_now()).unwrap_or(false);
        let mut p = CharProps::default();
        set(&mut p, !on);
        self.set_char(&p, now);
    }

    /// Aufgelöstes Zeichenformat der Auswahl (Feld gesetzt = überall gleich) für Leisten und Dialoge.
    pub fn char_now(&self) -> CharProps {
        let rs = self.char_ranges().unwrap_or_else(|| vec![(self.cur, self.cur)]);
        let mut it = rs.iter();
        let Some(&(a, b)) = it.next() else { return CharProps::default() };
        let mut c = edit::common_char(&self.d, a, b);
        for &(a, b) in it.take(200) {
            c.common(&edit::common_char(&self.d, a, b));
        }
        if let (false, Some(p)) = (self.has_sel(), &self.pend) {
            c.apply(&p.p);
        }
        c
    }

    /// Aufgelöstes Absatzformat der Auswahl.
    pub fn para_now(&self) -> ParaProps {
        let rs = self.para_ranges();
        let mut it = rs.iter();
        let Some(&(a, b)) = it.next() else { return ParaProps::default() };
        let mut c = edit::common_para(&self.d, a, b);
        for &(a, b) in it.take(200) {
            c.common(&edit::common_para(&self.d, a, b));
        }
        c
    }

    fn para_ranges(&self) -> Vec<(Pos, Pos)> {
        let r = self.ranges();
        if r.is_empty() { vec![(self.cur, self.cur)] } else { r }
    }

    /// Absatzvorlage der Auswahl (None = gemischt).
    pub fn para_style_now(&self) -> Option<String> {
        let (a, b) = self.para_ranges().first().copied().unwrap_or((self.cur, self.cur));
        edit::para_style_of(&self.d, a, b)
    }

    /// Zeichenvorlage der Auswahl (None = gemischt, leer = keine).
    pub fn char_style_now(&self) -> Option<String> {
        if let (false, Some(p)) = (self.has_sel(), &self.pend) {
            return Some(p.cs.clone());
        }
        let (a, b) = self.sel();
        edit::char_style_of(&self.d, a, b)
    }

    /// Absatzformat setzen (alle berührten Absätze).
    pub fn set_para(&mut self, set: &ParaProps, now: f64) {
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        for (a, b) in self.para_ranges() {
            edit::set_para(&mut self.d, a, b, set);
            styleops::auto_update(&mut self.d, a, b);
        }
        self.changed(now);
    }

    pub fn unset_para(&mut self, which: &ParaProps, now: f64) {
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        for (a, b) in self.para_ranges() {
            edit::unset_para(&mut self.d, a, b, which);
        }
        self.changed(now);
    }

    pub fn set_para_style(&mut self, name: &str, now: f64) {
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        for (a, b) in self.para_ranges() {
            edit::set_para_style(&mut self.d, a, b, name);
        }
        self.changed(now);
    }

    /// Zeichenvorlage setzen (leer = keine).
    pub fn set_char_style(&mut self, name: &str, now: f64) {
        if self.read_only() {
            return;
        }
        match self.char_ranges() {
            Some(rs) => {
                self.begin(Edit::Other, now);
                for (a, b) in rs {
                    edit::set_char_style(&mut self.d, a, b, name);
                }
                self.changed(now);
            }
            None => {
                let mut a = self.type_attr();
                a.cs = name.to_string();
                self.pend = Some(a);
            }
        }
    }

    /// Direkte Formatierung entfernen (Zeichen; bei ganzen Absätzen auch Absatzformat).
    pub fn clear_format(&mut self, now: f64) {
        if self.read_only() {
            return;
        }
        if !self.has_sel() {
            self.pend = Some(Attr::default());
        }
        self.begin(Edit::Other, now);
        for (a, b) in self.para_ranges() {
            edit::clear_direct(&mut self.d, a, b);
            edit::clear_para_direct(&mut self.d, a, b);
        }
        self.changed(now);
    }

    /// Liste ein-/ausschalten (Listenvorlage `style`).
    pub fn toggle_list(&mut self, style: &str, now: f64) {
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        for (a, b) in self.para_ranges() {
            lists::toggle_list(&mut self.d, a, b, style);
        }
        self.changed(now);
    }

    /// Listenebene ändern.
    pub fn list_level(&mut self, delta: i32, now: f64) {
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        for (a, b) in self.para_ranges() {
            lists::set_level(&mut self.d, a, b, delta);
        }
        self.changed(now);
    }

    /// „Format übertragen“: aufgenommenes Format auf die Auswahl anwenden (ruft die Dokumentansicht nach dem Markieren).
    pub fn apply_brush(&mut self, now: f64) {
        let Some((attr, style)) = (if self.brush_multi { self.brush.clone() } else { self.brush.take() }) else { return };
        let para = self.brush_para.clone();
        if !self.brush_multi {
            self.brush_para = None;
        }
        if self.read_only() {
            return;
        }
        self.begin(Edit::Other, now);
        let rs = self.char_ranges();
        match rs {
            Some(rs) => {
                if let (Some(p), Some(first), Some(last)) = (&para, rs.first(), rs.last()) {
                    edit::set_para_style(&mut self.d, first.0, last.1, &style);
                    edit::clear_para_direct(&mut self.d, first.0, last.1);
                    edit::set_para(&mut self.d, first.0, last.1, p);
                }
                for (a, b) in rs {
                    edit::clear_direct(&mut self.d, a, b);
                    edit::set_char(&mut self.d, a, b, &attr.p);
                    edit::set_char_style(&mut self.d, a, b, &attr.cs);
                }
            }
            None => {
                let cur = self.cur;
                edit::set_para_style(&mut self.d, cur, cur, &style);
                if let Some(p) = &para {
                    edit::clear_para_direct(&mut self.d, cur, cur);
                    edit::set_para(&mut self.d, cur, cur, p);
                }
            }
        }
        self.changed(now);
    }

    // ------------------------------------------------------------ Suchen

    fn find_key(&self) -> String {
        let o = &self.find.o;
        format!("{}\u{1}{}{}{}{}{}\u{1}{:?}\u{1}{:?}\u{1}{:?}{:?}", self.find.q, o.case as u8, o.whole_word as u8, o.regex as u8, o.all_stories as u8, o.wildcards as u8, o.para_style, o.range, o.similar, o.attrs)
    }

    /// Trefferliste auf den Stand von Suchtext und Dokument bringen.
    pub fn update_find(&mut self) {
        let key = self.find_key();
        if self.find.rev == self.rev && self.find.key == key {
            return;
        }
        if self.find.key != key {
            self.find.mark_all = false;
        }
        self.find.hits = if self.find.q.is_empty() && self.find.o.para_style.is_none() && self.find.o.attrs.is_empty() { Vec::new() } else { find::find_all(&self.d, &self.find.q, &self.find.o) };
        self.find.rev = self.rev;
        self.find.key = key;
        self.find.at = self.find.at.min(self.find.hits.len().saturating_sub(1));
    }

    /// Nächster (1) / voriger (−1) Treffer ab der Schreibmarke; markiert ihn. `false` = nichts gefunden.
    pub fn find_step(&mut self, dir: i32) -> bool {
        self.update_find();
        let n = self.find.hits.len();
        if n == 0 {
            return false;
        }
        let order = self.d.reading_order();
        let rank = |p: Pos| (order.iter().position(|x| *x == (p.s, p.b)).unwrap_or(usize::MAX), p.o);
        let (sa, sb) = self.sel();
        let i = if dir >= 0 {
            let from = rank(sb);
            self.find.hits.iter().position(|h| rank(h.0) >= from && (h.0, h.1) != (sa, sb)).unwrap_or(0)
        } else {
            let from = rank(sa);
            self.find.hits.iter().rposition(|h| rank(h.0) < from).unwrap_or(n - 1)
        };
        self.find.at = i;
        let (a, b) = self.find.hits[i];
        self.set_cur(a, false);
        self.set_cur(b, true);
        self.reveal = true;
        true
    }

    /// Ersetzt den markierten Treffer und springt zum nächsten. `false` = kein Treffer markiert.
    pub fn replace_one(&mut self, now: f64) -> bool {
        if self.read_only() {
            return false;
        }
        self.update_find();
        let sel = self.sel();
        if !self.find.hits.contains(&sel) {
            return self.find_step(1) && false;
        }
        self.begin(Edit::Other, now);
        let rev = self.rev_id();
        let (q, with, o) = (self.find.q.clone(), self.find.with.clone(), self.find.o.clone());
        let p = find::replace(&mut self.d, sel, &with, &q, &o, rev);
        self.place(p);
        self.changed(now);
        self.find_step(1);
        true
    }

    /// Ersetzt alle Treffer; Anzahl.
    pub fn replace_all(&mut self, now: f64) -> usize {
        if self.read_only() {
            return 0;
        }
        self.begin(Edit::Other, now);
        let rev = self.rev_id();
        let (q, with, o) = (self.find.q.clone(), self.find.with.clone(), self.find.o.clone());
        let n = find::replace_all(&mut self.d, &q, &with, &o, rev);
        self.changed(now);
        n
    }

    // ------------------------------------------------------------ Bilder

    /// Bild-Datei (PNG, JPEG …) an der Einfügestelle einfügen: höchstens 2048 px, als PNG im Dokument.
    pub fn insert_image_bytes(&mut self, bytes: &[u8], now: f64) -> Result<(), String> {
        if self.read_only() {
            return Err("Das Dokument ist schreibgeschützt".into());
        }
        let img = image::load_from_memory(bytes).map_err(|e| format!("Bild konnte nicht geladen werden: {e}"))?;
        let img = if img.width().max(img.height()) > 2048 { img.resize(2048, 2048, image::imageops::FilterType::Triangle) } else { img };
        let mut png = Vec::new();
        image::DynamicImage::ImageRgba8(img.to_rgba8()).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| e.to_string())?;
        let name = self.doc.images.add(png, "png");
        // 96 dpi → pt, höchstens Textbreite
        let (w, h) = (img.width() as f32 * 0.75, img.height() as f32 * 0.75);
        let max_w = self.text_width();
        self.begin(Edit::Other, now);
        self.delete_sel();
        let id = frames::insert_image(&mut self.d, self.cur, &name, w, h, max_w);
        self.changed(now);
        self.select_frame(id);
        Ok(())
    }

    /// Breite des Textbereichs an der Schreibmarke (pt).
    pub fn text_width(&mut self) -> f32 {
        let cur = self.cur;
        let lay = self.layout();
        let pg = lay.pages.get(lay.page_of(cur));
        pg.map(|p| p.cols.first().map(|c| c.w).unwrap_or(p.body.w)).filter(|w| *w > 20.0).unwrap_or(450.0)
    }
}
