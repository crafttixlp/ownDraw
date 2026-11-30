//! Befehle und Hilfen für Ansicht, Hilfe, Leisten, Extras und Vorlagen, die ohne eigenes Fenster auskommen:
//! Vorlagen hervorheben, Kapitel falten, Navigation nach Elementart, Wortergänzung, Direkt-Cursor, AutoText mit
//! F3, AutoKorrektur anwenden, Optionen wirksam machen.

use super::cmd::NavKind;
use super::{dialogs, opts, Cmd, Writer};
use crate::app::Shared;
use owndraw_core::ownwrite::edit;
use owndraw_core::ownwrite::track;
use owndraw_core::ownwrite::{lists, nav, Block, Doc, Field, Inline, Pos, Section, BODY, OBJ};

/// Befehle, die das Dokument nicht ändern (auch bei Schreibschutz möglich).
pub fn passive(c: Cmd) -> bool {
    use Cmd::*;
    super::objekte::passive(c) || matches!(c, SpotPara | SpotChar | FoldAll | UnfoldAll | DirectCursor | WordComplete | Ui(_) | CustomizeBars | BarNav | BarInsert | BarMerge | BarTextObj | BarLists | BarAlign | Nav(..) | TipOfDay | License | Feedback | CheckUpdate | Options | AccessCheck | DeckAccess | DeckChanges | DeckDesign | ManageTemplates | LetterWizard | BusinessCards | NewFax | NewAgenda | HfEdit(_) | RedactAuto | Redact | UpdatePage | UpdateLinks | UpdateCharts)
}

/// Zustand der neuen Schalter (Haken im Menü).
pub fn checked(w: &Writer, c: Cmd) -> Option<bool> {
    use Cmd::*;
    Some(match c {
        SpotPara => w.view.spot_para,
        SpotChar => w.view.spot_char,
        WhatsThis => w.whats_this,
        DirectCursor => w.opts.direct_cursor,
        WordComplete => w.opts.word_complete,
        Ui(n) => w.opts.ui_mode as i32 == n,
        BarNav => w.view.bar(super::Bar::Nav),
        BarInsert => w.view.bar(super::Bar::Insert),
        BarMerge => w.view.bar(super::Bar::Merge),
        BarTextObj => w.view.bar(super::Bar::TextObj),
        BarLists => w.view.bar(super::Bar::Lists),
        BarAlign => w.view.bar(super::Bar::Align),
        DeckAccess => w.view.sidebar && w.view.deck == super::Deck::Access,
        DeckChanges => w.view.sidebar && w.view.deck == super::Deck::Changes,
        DeckDesign => w.view.sidebar && w.view.deck == super::Deck::Design,
        _ => return super::objekte::checked(w, c),
    })
}

/// Ob der Befehl jetzt möglich ist (`None` = nicht meine Entscheidung).
pub fn enabled(w: &Writer, c: Cmd) -> Option<bool> {
    use Cmd::*;
    Some(match c {
        HfDelete(_) | HfEdit(_) => true,
        AutoTextExpand => word_before(w).is_some(),
        FoldAll | UnfoldAll => !lists::headings(&w.d).is_empty(),
        Nav(kind, _) => !targets(&w.d, w, kind).is_empty(),
        _ => return super::objekte::enabled(w, c),
    })
}

/// Führt einen der Befehle aus; `false`, wenn der Befehl nicht hierher gehört.
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    use Cmd::*;
    let now = sh.now;
    match c {
        SpotPara => w.view.spot_para = !w.view.spot_para,
        SpotChar => w.view.spot_char = !w.view.spot_char,
        FoldAll => {
            w.folds = lists::headings(&w.d).into_iter().map(|h| h.0).collect();
            w.fix_folds();
            w.relayout();
        }
        UnfoldAll => {
            w.folds.clear();
            w.relayout();
        }
        DirectCursor => {
            w.opts.direct_cursor = !w.opts.direct_cursor;
            w.opts.save(sh);
        }
        WordComplete => {
            w.opts.word_complete = !w.opts.word_complete;
            w.opts.save(sh);
        }
        Ui(n) => {
            w.opts.ui_mode = n.clamp(0, 3) as u8;
            if n == 3 {
                w.view.sidebar = true;
            }
            w.opts.save(sh);
        }
        BarNav => w.view.bars[super::Bar::Nav as usize] ^= true,
        BarInsert => w.view.bars[super::Bar::Insert as usize] ^= true,
        BarMerge => w.view.bars[super::Bar::Merge as usize] ^= true,
        BarTextObj => w.view.bars[super::Bar::TextObj as usize] ^= true,
        BarLists => w.view.bars[super::Bar::Lists as usize] ^= true,
        BarAlign => w.view.bars[super::Bar::Align as usize] ^= true,
        DeckAccess => w.toggle_deck(super::Deck::Access),
        DeckChanges => w.toggle_deck(super::Deck::Changes),
        DeckDesign => w.toggle_deck(super::Deck::Design),
        Nav(kind, dir) => {
            if !w.nav_step(kind, dir) {
                sh.toast(&format!("Keine {} im Dokument", plural(kind)));
            }
        }
        HfEdit(footer) => {
            w.enter_header(footer, true, now);
        }
        HfDelete(footer) => {
            w.run(if footer { Cmd::Footer } else { Cmd::Header }, sh, ctx);
        }
        AutoTextExpand => {
            if !w.autotext_expand(sh) {
                sh.toast("Vor der Schreibmarke steht kein AutoText-Kürzel.");
            }
        }
        AutoCorrectApply => {
            let n = w.autocorrect_apply(sh, false);
            sh.toast(&if n == 0 { "AutoKorrektur: nichts zu ersetzen.".to_string() } else { format!("AutoKorrektur: {n} Ersetzungen.") });
        }
        AutoCorrectReview => {
            let n = w.autocorrect_apply(sh, true);
            if n == 0 {
                sh.toast("AutoKorrektur: nichts zu ersetzen.");
            } else if let Some(d) = dialogs::open(Cmd::TrackManage, w, sh) {
                w.dlg = Some(d);
            }
        }
        UpdatePage => {
            w.engine.reset();
            w.relayout();
            sh.toast("Seitenformatierung aktualisiert.");
        }
        UpdateLinks => {
            let total = w.d.sections.values().filter(|s| !s.link.trim().is_empty()).count() + w.d.frames.values().filter(|f| matches!(&f.kind, owndraw_core::ownwrite::FrameKind::Image(im) if !im.src.trim().is_empty())).count();
            if total == 0 {
                sh.toast("Das Dokument hat keine Verknüpfungen zu Dateien (Bereiche oder Bilder).");
            } else if w.read_only() {
                sh.toast("Das Dokument ist schreibgeschützt.");
            } else {
                let (n, errs) = super::files::update_all_links(w, sh);
                w.relayout();
                sh.toast_for(&if errs.is_empty() { format!("{n} Verknüpfungen aus ihren Dateien aktualisiert.") } else { format!("{n} aktualisiert, {} fehlgeschlagen: {}", errs.len(), errs[0]) }, 4.0);
            }
        }
        SyncLabels => {
            let n = w.apply(now, |d| owndraw_core::ownwrite::templates::sync_cells(d));
            sh.toast(&if n == 0 { "Hier gibt es keine Etiketten oder Visitenkarten zum Abgleichen.".to_string() } else { format!("{n} Felder mit dem ersten abgeglichen.") });
        }
        UpdateCharts => {
            w.engine.reset();
            w.relayout();
            let n = w.d.frames.values().filter(|f| matches!(f.kind, owndraw_core::ownwrite::FrameKind::Chart { .. })).count();
            sh.toast(&if n == 0 { "Das Dokument enthält keine Diagramme.".to_string() } else { format!("{n} Diagramme neu gezeichnet.") });
        }
        _ => return super::objekte::run(w, c, sh, ctx),
    }
    true
}

fn plural(k: NavKind) -> &'static str {
    match k {
        NavKind::Heading => "Überschriften",
        NavKind::Table => "Tabellen",
        NavKind::Frame => "Rahmen",
        NavKind::Image => "Bilder",
        NavKind::Bookmark => "Textmarken",
        NavKind::Comment => "Kommentare",
        NavKind::Field => "Felder",
        NavKind::Footnote => "Fußnoten",
        NavKind::Section => "Bereiche",
        NavKind::Link => "Hyperlinks",
        NavKind::Index => "Verzeichnisse",
        NavKind::Endnote => "Endnoten",
        NavKind::Drawing => "Zeichnungen",
        NavKind::CrossRef => "Querverweise",
    }
}

// ---------------------------------------------------------------- Kapitel falten

/// Bereich (Blockindizes `von..bis` im Haupttext) hinter der Überschrift `b`, der beim Einklappen verschwindet.
pub fn fold_range(d: &Doc, b: usize) -> Option<(usize, usize)> {
    let heads = lists::headings(d);
    let i = heads.iter().position(|h| h.0 == b)?;
    let lv = heads[i].1;
    let end = heads[i + 1..].iter().find(|h| h.1 <= lv).map(|h| h.0).unwrap_or(d.body().blocks.len());
    (end > b + 1).then_some((b + 1, end))
}

/// Kopie des Dokuments, in der die eingeklappten Kapitel in einem ausgeblendeten Bereich liegen (nur für den Satz
/// auf dem Bildschirm). `None`, wenn nichts eingeklappt ist.
pub fn folded_view(d: &Doc, folds: &[usize]) -> Option<Doc> {
    let ranges: Vec<(usize, usize)> = folds.iter().filter_map(|b| fold_range(d, *b)).collect();
    if ranges.is_empty() {
        return None;
    }
    let mut c = d.clone();
    let id = c.next_id.saturating_add(1);
    c.sections.insert(id, Section { name: "Eingeklappt".into(), hidden: true, ..Section::default() });
    let st = c.story_mut(BODY);
    for (a, e) in ranges {
        for k in a..e.min(st.blocks.len()) {
            if let Some(p) = st.para_mut(k) {
                p.sec = id;
            } else if let Some(t) = st.table_mut(k) {
                t.sec = id;
            }
        }
    }
    Some(c)
}

impl Writer {
    /// Kapitel mit der Überschrift in Block `b` ein- oder ausklappen.
    pub fn toggle_fold(&mut self, b: usize) {
        if let Some(i) = self.folds.iter().position(|x| *x == b) {
            self.folds.remove(i);
        } else if let Some((a, e)) = fold_range(&self.d, b) {
            self.folds.push(b);
            if self.cur.s == BODY && self.cur.b >= a && self.cur.b < e {
                self.set_cur(Pos::body(b, 0), false);
            }
        }
        self.fix_folds();
        self.relayout();
    }

    /// Eingeklappte Überschriften, die es nicht mehr gibt, vergessen; steht die Schreibmarke im verborgenen Teil,
    /// wird das Kapitel wieder ausgeklappt.
    pub fn fix_folds(&mut self) {
        if self.folds.is_empty() {
            return;
        }
        let d = &self.d;
        self.folds.retain(|b| fold_range(d, *b).is_some());
        let cur = self.cur;
        if cur.s == BODY {
            let open: Vec<usize> = self.folds.iter().copied().filter(|b| fold_range(&self.d, *b).is_some_and(|(a, e)| cur.b >= a && cur.b < e)).collect();
            self.folds.retain(|b| !open.contains(b));
        }
    }

    /// Zahlenerkennung in Tabellen (Option): Wird der Inhalt einer Zelle zu einer Zahl, steht sie rechtsbündig.
    pub fn fix_numbers(&mut self) {
        if !self.opts.tbl_numbers || self.cur.s == BODY || !matches!(self.d.owner(self.cur.s), owndraw_core::ownwrite::Owner::Cell { .. }) {
            return;
        }
        let pos = self.cur;
        if let Some(p) = self.d.para_mut(pos) {
            if p.p.align.is_none() && looks_numeric(&p.text()) {
                p.p.align = Some(owndraw_core::ownwrite::Align::Right);
            }
        }
    }

    // ---------------------------------------------------------------- Navigation

    /// Zum nächsten/vorherigen Element der Art; `false`, wenn es keines gibt.
    pub fn nav_step(&mut self, kind: NavKind, dir: i32) -> bool {
        if matches!(kind, NavKind::Frame | NavKind::Image | NavKind::Drawing) {
            let ids = frame_order(self, kind);
            if ids.is_empty() {
                return false;
            }
            let cur = self.sel_frame().and_then(|f| ids.iter().position(|x| *x == f));
            let i = match (cur, dir >= 0) {
                (Some(i), true) => (i + 1) % ids.len(),
                (Some(i), false) => (i + ids.len() - 1) % ids.len(),
                (None, true) => 0,
                (None, false) => ids.len() - 1,
            };
            self.select_frame(ids[i]);
            self.reveal = true;
            return true;
        }
        let ts = targets(&self.d, self, kind);
        if ts.is_empty() {
            return false;
        }
        let order = self.d.reading_order();
        let rank = |p: Pos| (order.iter().position(|x| *x == (p.s, p.b)).unwrap_or(usize::MAX), p.o);
        let here = rank(self.cur);
        let pick = if dir >= 0 { ts.iter().find(|p| rank(**p) > here).or(ts.first()) } else { ts.iter().rev().find(|p| rank(**p) < here).or(ts.last()) };
        match pick.copied() {
            Some(p) => {
                self.goto(p);
                true
            }
            None => false,
        }
    }

    // ---------------------------------------------------------------- AutoText mit F3

    /// Das Kürzel vor der Schreibmarke durch den AutoText ersetzen.
    pub fn autotext_expand(&mut self, sh: &mut Shared) -> bool {
        let Some(word) = word_before(self) else { return false };
        let Some(frag) = dialogs::format::autotext_lookup(sh, &word) else { return false };
        if self.read_only() {
            return false;
        }
        let n = word.chars().count();
        let mut a = self.cur;
        a.o = a.o.saturating_sub(n);
        self.begin(super::Edit::Other, sh.now);
        let p = edit::delete(&mut self.d, a, self.cur);
        self.place(p);
        self.changed(sh.now);
        self.paste_fragment(&frag, sh.now);
        true
    }

    /// Steht vor der Schreibmarke ein Kürzel eines AutoText-Bausteins?
    pub fn autotext_ready(&self, sh: &Shared) -> bool {
        word_before(self).is_some_and(|wd| dialogs::format::autotext_lookup(sh, &wd).is_some())
    }

    // ---------------------------------------------------------------- AutoKorrektur anwenden

    /// AutoKorrektur auf die Auswahl (sonst das ganze Dokument) anwenden; mit `track` als aufgezeichnete
    /// Änderungen. Liefert die Zahl der Ersetzungen.
    pub fn autocorrect_apply(&mut self, sh: &mut Shared, as_changes: bool) -> usize {
        if self.read_only() {
            return 0;
        }
        // Absätze mit Bereich bestimmen
        let mut parts: Vec<(u32, usize, usize, usize)> = Vec::new();
        if self.has_text_sel() {
            let (a, b) = self.sel();
            let st = self.d.story(a.s);
            for k in a.b..=b.b.min(st.blocks.len().saturating_sub(1)) {
                if let Some(p) = st.para(k) {
                    let lo = if k == a.b { a.o } else { 0 };
                    let hi = if k == b.b { b.o } else { p.len() };
                    parts.push((a.s, k, lo.min(p.len()), hi.min(p.len())));
                }
            }
        } else {
            for (s, k) in self.d.reading_order() {
                if let Some(p) = self.d.story(s).para(k) {
                    parts.push((s, k, 0, p.len()));
                }
            }
        }
        let mut subs: Vec<(Pos, usize, String)> = Vec::new();
        for (s, k, lo, hi) in parts {
            let Some(p) = self.d.story(s).para(k) else { continue };
            let text: String = p.text().chars().skip(lo).take(hi - lo).collect();
            // Absatzanfang: der Satzanfang zählt, darum den Text davor mitgeben, wenn der Bereich mittendrin beginnt
            for (o, n, ins) in owndraw_core::ownwrite::lang::autocorrect_text(&text, &self.ac) {
                subs.push((Pos::new(s, k, lo + o), n, ins));
            }
        }
        if subs.is_empty() {
            return 0;
        }
        let rev = if as_changes { track::new_rev(&mut self.d, &self.author, &crate::session::rfc3339_now()) } else { 0 };
        let rev = if rev == 0 && self.d.set.track { self.rev_id() } else { rev };
        self.begin(super::Edit::Other, sh.now);
        let n = subs.len();
        for (p, len, ins) in subs.into_iter().rev() {
            let end = Pos::new(p.s, p.b, p.o + len);
            let at = edit::attr_at(&self.d, Pos::new(p.s, p.b, (p.o + 1).min(self.d.para(p).map_or(0, |q| q.len())))).for_typing();
            if rev != 0 {
                track::delete(&mut self.d, p, end, rev);
                track::insert(&mut self.d, p, &ins, &at, rev);
            } else {
                edit::delete(&mut self.d, p, end);
                edit::insert_text(&mut self.d, p, &ins, &at);
            }
        }
        if rev != 0 && self.d.revs.iter().all(|r| r.id != rev) {
            self.d.set.track |= false;
        }
        self.changed(sh.now);
        n
    }

    // ---------------------------------------------------------------- Optionen

    /// Macht die Optionen wirksam (Einheit, Autor, Änderungsfarbe, Vergleich, AutoKorrektur …).
    pub fn apply_opts(&mut self, sh: &mut Shared, ctx: &egui::Context) {
        super::widgets::set_unit(ctx, self.opts.unit_of());
        let name = self.opts.user.full_name();
        if !name.is_empty() {
            self.author = name.clone();
            sh.settings.extra.insert("writer_author".into(), serde_json::Value::String(name));
        }
        owndraw_core::ownwrite::layout::engine::set_rev_color_override(self.opts.track_color);
        track::set_compare_chars(self.opts.compare_chars);
        super::cmd::set_key_overrides(&self.opts.keys);
        super::custom::set_locale(self.opts.locale);
        self.ac = dialogs::format::autocorrect_opts(sh);
        self.engine.reset();
        self.relayout();
    }

    /// Absatzanfang mit Grundschriften und Benutzerdaten für neue Dokumente: die Grundschriften der Optionen
    /// auf die Vorlagen dieses Dokuments anwenden.
    pub fn apply_base_fonts(&mut self, now: f64) {
        let fonts = self.opts.fonts.clone();
        self.apply(now, |d| {
            for (i, (_, styles)) in opts::BASE_FONTS.iter().enumerate() {
                let Some(f) = fonts.get(i) else { continue };
                if f.name.trim().is_empty() && f.size <= 0.0 {
                    continue;
                }
                for s in *styles {
                    if let Some(ps) = d.styles.para.iter_mut().find(|p| p.name == *s) {
                        if !f.name.trim().is_empty() {
                            ps.c.font = Some(f.name.trim().to_string());
                        }
                        if f.size > 0.0 && i != 1 {
                            ps.c.size = Some(f.size);
                        }
                    }
                }
            }
        });
    }
}

/// Ist der Text eine Zahl (auch mit Tausenderpunkt, Dezimalkomma, Vorzeichen, Prozent oder Währung)?
pub fn looks_numeric(t: &str) -> bool {
    let t = t.trim().trim_end_matches(['%', '€', '$']).trim();
    let t = t.strip_prefix(['-', '+']).unwrap_or(t);
    !t.is_empty() && t.chars().any(|c| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | ' ' | '\u{a0}'))
}

/// Elemente einer Art in Lesereihenfolge (Positionen für Sprung und Auswahl).
pub fn targets(d: &Doc, _w: &Writer, kind: NavKind) -> Vec<Pos> {
    let mut v = Vec::new();
    match kind {
        NavKind::Heading => v.extend(lists::headings(d).into_iter().map(|h| Pos::body(h.0, 0))),
        NavKind::Table => {
            for (s, b) in d.reading_order() {
                if let Some(t) = d.story(s).table(b) {
                    if let Some(c) = t.rows.first().and_then(|r| r.cells.first()) {
                        v.push(nav::story_start(d, c.story));
                    }
                }
            }
        }
        NavKind::Frame | NavKind::Image | NavKind::Drawing => {}
        NavKind::Section | NavKind::Index => {
            for (s, b) in d.reading_order() {
                let id = d.story(s).blocks.get(b).map_or(0, Block::sec);
                if id == 0 || (b > 0 && d.story(s).blocks.get(b - 1).map_or(0, Block::sec) == id) {
                    continue;
                }
                let is_index = d.sections.get(&id).is_some_and(|x| x.index.is_some());
                if is_index == (kind == NavKind::Index) {
                    v.push(Pos::new(s, b, 0));
                }
            }
        }
        NavKind::Link => {
            for (s, b) in d.reading_order() {
                let Some(p) = d.story(s).para(b) else { continue };
                let mut o = 0;
                let mut last: Option<&str> = None;
                for r in &p.runs {
                    if !r.a.link.is_empty() && r.a.inl.is_none() {
                        if last != Some(r.a.link.as_str()) {
                            v.push(Pos::new(s, b, o));
                        }
                        last = Some(r.a.link.as_str());
                    } else {
                        last = None;
                    }
                    o += r.len();
                }
            }
        }
        NavKind::Bookmark | NavKind::Comment | NavKind::Field | NavKind::Footnote | NavKind::Endnote | NavKind::CrossRef => {
            for (s, b) in d.reading_order() {
                let Some(p) = d.story(s).para(b) else { continue };
                let mut o = 0;
                for r in &p.runs {
                    let hit = match (&r.a.inl, kind) {
                        (Some(Inline::Bookmark(_)), NavKind::Bookmark) => true,
                        (Some(Inline::Comment(_)), NavKind::Comment) => true,
                        (Some(Inline::Field(_)), NavKind::Field) => true,
                        (Some(Inline::Field(Field::Ref { .. })), NavKind::CrossRef) => true,
                        (Some(Inline::Note(n)), NavKind::Footnote) => !d.notes.get(n).is_some_and(|x| x.end),
                        (Some(Inline::Note(n)), NavKind::Endnote) => d.notes.get(n).is_some_and(|x| x.end),
                        (None, NavKind::Comment) => r.a.cmt != 0 && !p.runs.iter().take_while(|x| !std::ptr::eq(*x, r)).any(|x| x.a.cmt == r.a.cmt),
                        _ => false,
                    };
                    if hit {
                        v.push(Pos::new(s, b, o));
                    }
                    o += r.len();
                }
            }
        }
    }
    v
}

/// Rahmen einer Art, nach Seite und Lage geordnet.
fn frame_order(w: &Writer, kind: NavKind) -> Vec<u32> {
    use owndraw_core::ownwrite::FrameKind;
    let mut v: Vec<(usize, f32, f32, u32)> = Vec::new();
    for (id, f) in &w.d.frames {
        if kind == NavKind::Image && !matches!(f.kind, FrameKind::Image(_)) {
            continue;
        }
        if kind == NavKind::Drawing && !matches!(f.kind, FrameKind::Shape { .. } | FrameKind::Drawing { .. } | FrameKind::Path { .. }) {
            continue;
        }
        if let Some((pg, fb)) = w.lay().frame_box(*id) {
            v.push((pg, fb.r.y, fb.r.x, *id));
        }
    }
    v.sort_by(|a, b| (a.0, a.1, a.2).partial_cmp(&(b.0, b.1, b.2)).unwrap_or(std::cmp::Ordering::Equal));
    v.into_iter().map(|x| x.3).collect()
}

// ---------------------------------------------------------------- Wortergänzung

/// Das Wort (Buchstaben und Ziffern) unmittelbar vor der Schreibmarke.
fn word_before(w: &Writer) -> Option<String> {
    let t = w.text_before(40);
    let word: String = t.chars().rev().take_while(|c| c.is_alphanumeric()).collect::<Vec<_>>().into_iter().rev().collect();
    (!word.is_empty()).then_some(word)
}

thread_local! {
    static WORDS: std::cell::RefCell<(u64, Vec<(String, usize)>)> = const { std::cell::RefCell::new((0, Vec::new())) };
}

thread_local! {
    /// Gesammelte Wörter dieser Sitzung (Option „Wörter sammeln“) und gewählter Vorschlag.
    static COLLECTED: std::cell::RefCell<std::collections::BTreeMap<String, usize>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    static CHOICE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Löscht die gesammelten Wörter.
pub fn clear_collected_words() {
    COLLECTED.with(|c| c.borrow_mut().clear());
}

/// Alle Wörter ab `min` Buchstaben des Dokuments mit Häufigkeit (zwischengespeichert je Änderungsstand).
fn doc_words(w: &Writer) -> Vec<(String, usize)> {
    let min = (w.opts.wc_min as usize).max(2) + 1;
    WORDS.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 != w.rev || c.1.is_empty() {
            let mut map: std::collections::BTreeMap<String, usize> = Default::default();
            for (s, b) in w.d.reading_order() {
                if let Some(p) = w.d.story(s).para(b) {
                    for wd in p.text().split(|ch: char| !ch.is_alphanumeric() && ch != '-') {
                        let wd = wd.trim_matches('-');
                        if wd.chars().count() >= min && wd.chars().all(|ch| ch != OBJ) {
                            *map.entry(wd.to_string()).or_default() += 1;
                        }
                    }
                }
            }
            if w.opts.wc_collect {
                COLLECTED.with(|col| {
                    let mut col = col.borrow_mut();
                    for (k, n) in &map {
                        *col.entry(k.clone()).or_default() += n;
                    }
                    // Obergrenze: seltene Wörter fallen weg
                    if col.len() > 5000 {
                        let mut v: Vec<(String, usize)> = std::mem::take(&mut *col).into_iter().collect();
                        v.sort_by_key(|x| std::cmp::Reverse(x.1));
                        v.truncate(4000);
                        *col = v.into_iter().collect();
                    }
                });
            }
            *c = (w.rev, map.into_iter().collect());
        }
        let mut out = c.1.clone();
        if w.opts.wc_collect {
            COLLECTED.with(|col| {
                let have: std::collections::HashSet<String> = out.iter().map(|x| x.0.clone()).collect();
                out.extend(col.borrow().iter().filter(|(k, _)| !have.contains(*k) && k.chars().count() >= min).map(|(k, n)| (k.clone(), *n)));
            });
        }
        out
    })
}

/// Vorschläge für die Wortergänzung (volle Wörter, häufigste zuerst, höchstens `wc_count`).
pub fn candidates(w: &Writer) -> Vec<String> {
    if !w.opts.word_complete || w.has_sel() || w.read_only() {
        return Vec::new();
    }
    // nur am Wortende
    if let Some(p) = w.d.para(w.cur) {
        let next = p.text().chars().nth(w.cur.o);
        if next.is_some_and(|c| c.is_alphanumeric()) {
            return Vec::new();
        }
    }
    let Some(pre) = word_before(w) else { return Vec::new() };
    let plen = pre.chars().count();
    if plen < (w.opts.wc_min as usize).max(2) || !pre.chars().all(|c| c.is_alphabetic() || c == '-') {
        return Vec::new();
    }
    let lp = pre.to_lowercase();
    let mut cand: Vec<(String, usize)> = doc_words(w).into_iter().filter(|(wd, _)| wd.chars().count() > plen && wd.to_lowercase().starts_with(&lp)).collect();
    cand.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.chars().count().cmp(&b.0.chars().count())).then(a.0.cmp(&b.0)));
    cand.into_iter().take(w.opts.wc_count.clamp(1, 9) as usize).map(|x| x.0).collect()
}

/// Vorschlag für die Wortergänzung: der Rest des Wortes hinter der Schreibmarke.
pub fn completion(w: &Writer) -> Option<String> {
    let c = candidates(w);
    let pre = word_before(w)?;
    let i = CHOICE.with(|x| x.get()).min(c.len().saturating_sub(1));
    let wd = c.get(i)?;
    Some(wd.chars().skip(pre.chars().count()).collect())
}

/// Wechselt zum nächsten oder vorigen Vorschlag. `true` = Taste verbraucht.
pub fn cycle_completion(w: &Writer, forward: bool) -> bool {
    let n = candidates(w).len();
    if n < 2 {
        return false;
    }
    CHOICE.with(|x| x.set(if forward { (x.get() + 1) % n } else { (x.get() + n - 1) % n }));
    true
}

/// Enter oder Tab übernimmt den Vorschlag (je nach Option). `true` = Taste verbraucht.
pub fn accept_completion(w: &mut Writer, now: f64, key: egui::Key) -> bool {
    let ok = match (w.opts.wc_accept, key) {
        (0, egui::Key::Enter) | (1, egui::Key::Tab) | (2, _) => true,
        _ => false,
    };
    if !ok {
        return false;
    }
    match completion(w) {
        Some(rest) => {
            w.type_text(&rest, now);
            CHOICE.with(|x| x.set(0));
            true
        }
        None => false,
    }
}

/// Zeichnet den Vorschlag grau hinter der Schreibmarke.
pub fn paint_completion(w: &Writer, ui: &egui::Ui, caret: Option<egui::Rect>) {
    let (Some(r), Some(rest)) = (caret, completion(w)) else { return };
    let pal = crate::style::pal();
    let size = (r.height() * 0.78).clamp(8.0, 60.0);
    let fid = egui::FontId::proportional(size);
    let p = ui.painter_at(ui.clip_rect());
    let col = crate::style::c(pal.dim);
    let g = p.layout_no_wrap(rest.clone(), fid, col);
    let pos = egui::pos2(r.right() + 1.0, r.center().y - g.size().y / 2.0);
    p.galley(pos, g, col);
    // weitere Vorschläge als kleine Liste unter der Schreibmarke
    let all = candidates(w);
    if all.len() > 1 {
        let cur = CHOICE.with(|x| x.get()).min(all.len() - 1);
        let line: String = all.iter().enumerate().map(|(i, s)| if i == cur { format!("[{s}]") } else { s.clone() }).collect::<Vec<_>>().join("   ");
        let sg = p.layout_no_wrap(line, egui::FontId::proportional((size * 0.7).max(8.0)), crate::style::c(pal.text));
        let rect = egui::Rect::from_min_size(egui::pos2(r.left(), r.bottom() + 2.0), sg.size() + egui::vec2(10.0, 4.0));
        p.rect_filled(rect, 4.0, crate::style::c(pal.sunken));
        p.rect_stroke(rect, 4.0, egui::Stroke::new(1.0, crate::style::c(pal.line)), egui::StrokeKind::Inside);
        p.galley(rect.min + egui::vec2(5.0, 2.0), sg, crate::style::c(pal.text));
    }
}

// ---------------------------------------------------------------- Automatisch formatieren beim Tippen

impl Writer {
    /// Formatiert beim Tippen eines Trennzeichens das Wort davor: Internetadresse → Link, `*fett*`/`_unterstrichen_`,
    /// Ordnungszahl hochstellen, Aufzählung bei „- “ und „1. “ am Absatzanfang. Liefert `true`, wenn das getippte
    /// Zeichen verbraucht ist (Aufzählung).
    pub fn auto_format(&mut self, typed: char, a: &owndraw_core::ownwrite::Attr, now: f64) -> bool {
        use owndraw_core::ownwrite::style::{LIST_BULLET, LIST_NUMBER};
        use owndraw_core::ownwrite::CharProps;
        let o = self.ac.clone();
        if !(typed.is_whitespace() || ".,;:!?)".contains(typed)) {
            return false;
        }
        let Some(p) = self.d.para(self.cur) else { return false };
        let upto: String = p.text().chars().take(self.cur.o).collect();
        // Aufzählung: „- “, „* “, „1. “
        if typed == ' ' && o.list && self.d.styles.para_fmt(p).list.is_empty() && p.p.list.is_none() {
            let bullet = matches!(upto.as_str(), "-" | "*" | "•");
            let numbered = !upto.is_empty() && upto.len() <= 3 && upto.chars().take(upto.chars().count() - 1).all(|c| c.is_ascii_digit()) && upto.ends_with(['.', ')']) && upto.chars().count() >= 2;
            if bullet || numbered {
                let start = Pos::new(self.cur.s, self.cur.b, 0);
                self.begin(super::Edit::Other, now);
                let p0 = edit::delete(&mut self.d, start, self.cur);
                self.place(p0);
                self.changed(now);
                self.toggle_list(if bullet { LIST_BULLET } else { LIST_NUMBER }, now);
                return true;
            }
        }
        let tok_start = upto.rfind(char::is_whitespace).map(|i| i + upto[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0);
        let tok = &upto[tok_start..];
        let n = tok.chars().count();
        if n < 2 {
            return false;
        }
        let (cs, cb) = (self.cur.s, self.cur.b);
        let at = move |k: usize| Pos::new(cs, cb, k);
        let from = self.cur.o - n;
        let mut trimmed = tok;
        // Satzzeichen am Ende gehören nicht zur Adresse
        while trimmed.ends_with(['.', ',', ';', ':', '!', '?', ')']) {
            trimmed = &trimmed[..trimmed.len() - 1];
        }
        let tn = trimmed.chars().count();
        let low = trimmed.to_lowercase();
        // Internetadresse oder E-Mail-Adresse
        if o.url && edit::link_at(&self.d, at(from + 1)).is_none() {
            let url = if low.starts_with("http://") || low.starts_with("https://") {
                Some(trimmed.to_string())
            } else if low.starts_with("www.") && low.matches('.').count() >= 2 {
                Some(format!("https://{trimmed}"))
            } else if trimmed.contains('@') && !trimmed.starts_with('@') && trimmed.rsplit('@').next().is_some_and(|d| d.contains('.') && !d.ends_with('.')) && !trimmed.contains("//") {
                Some(format!("mailto:{trimmed}"))
            } else {
                None
            };
            if let Some(u) = url {
                self.begin(super::Edit::Other, now);
                edit::set_link(&mut self.d, at(from), at(from + tn), &u);
                self.changed(now);
                return false;
            }
        }
        // *fett* und _unterstrichen_
        if o.bold && tn >= 3 {
            let cs: Vec<char> = trimmed.chars().collect();
            let (first, last) = (cs[0], cs[tn - 1]);
            if (first == '*' || first == '_') && last == first && cs[1..tn - 1].iter().all(|c| *c != first) && !cs[1].is_whitespace() && !cs[tn - 2].is_whitespace() {
                let inner: String = cs[1..tn - 1].iter().collect();
                self.begin(super::Edit::Other, now);
                let attr = a.for_typing();
                edit::delete(&mut self.d, at(from), at(from + tn));
                let end = edit::insert_text(&mut self.d, at(from), &inner, &attr);
                let set = if first == '*' { CharProps { bold: Some(true), ..Default::default() } } else { CharProps { underline: Some(owndraw_core::ownwrite::LineKind::Single), ..Default::default() } };
                edit::set_char(&mut self.d, at(from), end, &set);
                self.place(Pos::new(end.s, end.b, from + inner.chars().count() + (tok.chars().count() - tn)));
                self.changed(now);
                return false;
            }
        }
        // 1st, 2nd, 3rd, 4th hochstellen
        if o.ordinal {
            for suf in ["st", "nd", "rd", "th"] {
                if let Some(num) = low.strip_suffix(suf) {
                    if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                        self.begin(super::Edit::Other, now);
                        let nl = num.chars().count();
                        edit::set_char(&mut self.d, at(from + nl), at(from + tn), &CharProps { pos: Some(owndraw_core::ownwrite::VPos::Sup), ..Default::default() });
                        self.changed(now);
                        return false;
                    }
                }
            }
        }
        false
    }

    /// Enter nach „---“, „___“ oder „===“ allein im Absatz: Absatz wird zur horizontalen Linie.
    pub fn auto_rule(&mut self, now: f64) -> bool {
        if !self.ac.rule || !self.view.auto_correct || self.read_only() || self.has_sel() {
            return false;
        }
        let Some(p) = self.d.para(self.cur) else { return false };
        let t = p.text();
        let ok = t.chars().count() >= 3 && self.cur.o == t.chars().count() && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '_') || t.chars().all(|c| c == '='));
        if !ok {
            return false;
        }
        let a = Pos::new(self.cur.s, self.cur.b, 0);
        self.begin(super::Edit::Other, now);
        edit::delete(&mut self.d, a, self.cur);
        edit::set_para_style(&mut self.d, a, a, "Horizontale Linie");
        let q = edit::split_para(&mut self.d, a);
        edit::set_para_style(&mut self.d, q, q, "Textkörper");
        self.set_cur(q, false);
        self.changed(now);
        true
    }
}

// ---------------------------------------------------------------- Direkt-Cursor

/// Klick in Leerraum: mit Tabulatoren (rechts vom Zeilenende) und leeren Absätzen (unter dem Textende) bis zur
/// Klickstelle füllen. `page`, `x`, `y` in pt auf der Seite.
pub fn direct_cursor(w: &mut Writer, page: usize, x: f32, y: f32, now: f64) {
    if w.read_only() || w.cur.s != BODY && !matches!(w.d.root_owner(w.cur.s).1, owndraw_core::ownwrite::Owner::Body) {
        return;
    }
    let cur = w.cur;
    let Some(c) = w.layout().caret(cur) else { return };
    if c.page != page {
        return;
    }
    let cur = w.cur;
    let Some(p) = w.d.para(cur) else { return };
    let at_end = cur.o >= p.len();
    let line_h = c.h.max(8.0);
    let st_len = w.d.story(cur.s).blocks.len();
    let below = y > c.y + c.h + line_h * 0.6 && cur.b + 1 == st_len && at_end;
    let beside = y >= c.y - 2.0 && y <= c.y + c.h + line_h * 0.6 && x > c.x + 14.0 && at_end;
    if !below && !beside {
        return;
    }
    let tab = w.d.set.tab.max(10.0);
    let body_x = w.lay().pages.get(page).map(|pg| pg.body.x).unwrap_or(c.x);
    let (empties, base_x) = if below { ((((y - (c.y + c.h)) / (line_h * 1.3)).floor() as usize).clamp(1, 60), body_x) } else { (0, c.x) };
    let tabs = (((x - base_x) / tab).round() as isize).clamp(0, 40) as usize;
    if empties == 0 && tabs == 0 {
        return;
    }
    w.begin(super::Edit::Other, now);
    let at = edit::attr_at(&w.d, cur).for_typing();
    let mut pos = cur;
    for _ in 0..empties {
        pos = edit::enter(&mut w.d, pos);
    }
    if tabs > 0 {
        pos = edit::insert_text(&mut w.d, pos, &"\t".repeat(tabs), &at);
    }
    w.place(pos);
    w.changed(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zahlenerkennung() {
        for t in ["12", "1.234,50", "-3", "45 %", "12,5 €", "1 000"] {
            assert!(looks_numeric(t), "{t}");
        }
        for t in ["", "abc", "12a", "-", "%", "..."] {
            assert!(!looks_numeric(t), "{t}");
        }
    }

    #[test]
    fn kapitel_falten_bereich() {
        let w = Writer::open(super::super::demo::sample(true), None);
        let heads = lists::headings(&w.d);
        assert!(!heads.is_empty());
        for (b, _, _) in &heads {
            if let Some((a, e)) = fold_range(&w.d, *b) {
                assert!(a == *b + 1 && e > a && e <= w.d.body().blocks.len());
            }
        }
        // ohne Falten keine Kopie, mit Falten ein ausgeblendeter Bereich
        assert!(folded_view(&w.d, &[]).is_none());
        let foldable = heads.iter().find(|h| fold_range(&w.d, h.0).is_some()).map(|h| h.0);
        if let Some(b) = foldable {
            let v = folded_view(&w.d, &[b]).expect("Kopie");
            assert!(v.sections.values().any(|s| s.hidden));
        }
        // Unsinn stürzt nicht ab
        assert!(fold_range(&w.d, 99_999).is_none());
        assert!(folded_view(&w.d, &[99_999]).is_none());
    }

    #[test]
    fn navigation_springt_in_lesereihenfolge() {
        let w = Writer::open(super::super::demo::sample(true), None);
        let t = targets(&w.d, &w, NavKind::Heading);
        let mut sorted = t.clone();
        sorted.sort_by_key(|p| (p.b, p.o));
        assert_eq!(t, sorted);
        for k in [NavKind::Table, NavKind::Frame, NavKind::Image, NavKind::Bookmark, NavKind::Comment, NavKind::Field, NavKind::Footnote] {
            let _ = targets(&w.d, &w, k);
        }
    }
}
