//! Seitenleiste „Navigator“: Überschriften, Tabellen, Bilder, Textmarken, Kommentare … zum Springen und Umordnen.
//!
//! Oben das Seitenfeld, die Knöpfe (nur Überschriften, Ebenen, Kapitel verschieben und stufen) und das Suchfeld, darunter der
//! Baum mit einklappbaren Kategorien. Ein Klick springt hin, Doppelklick auf eine Überschrift markiert das ganze Kapitel,
//! am Griff rechts lassen sich Überschriften samt Unterkapiteln umsortieren. Rechtsklick bzw. langes Drücken öffnet das Menü,
//! Pfeile wählen, Enter springt, Entf löscht. Die Liste wird nur neu gebaut, wenn sich das Dokument geändert hat; Zeilen
//! außerhalb des sichtbaren Bereichs werden nur als Platz reserviert.

use super::super::cmd::Icon;
use super::super::{icons, widgets, Cmd, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{pos2, vec2, CornerRadius, FontId, Id, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui};
use owndraw_core::ownwrite::numbering::Numbers;
use owndraw_core::ownwrite::{edit, fields, frames, index, lists, notes, table, Block, Doc, Field, FrameKind, Inline, Owner, Pos, RefShow, RefTarget, BODY, LINE_BREAK, OBJ};
use std::collections::{BTreeSet, HashMap};

/// Kategorien in der Reihenfolge der Anzeige: Name und Icon.
const CATS: [(&str, Icon); 16] = [
    ("Überschriften", Icon::ParaDlg),
    ("Tabellen", Icon::Table),
    ("Rahmen", Icon::Frame),
    ("Bilder", Icon::Image),
    ("Objekte", Icon::Chart),
    ("Seiten", Icon::PageDeck),
    ("Textmarken", Icon::Bookmark),
    ("Bereiche", Icon::Section),
    ("Hyperlinks", Icon::Link),
    ("Querverweise", Icon::CrossRef),
    ("Verzeichnisse", Icon::Toc),
    ("Kommentare", Icon::Comment),
    ("Felder", Icon::Field),
    ("Fußnoten", Icon::Footnote),
    ("Endnoten", Icon::Endnote),
    ("Zeichnungsobjekte", Icon::Draw),
];
const C_HEAD: usize = 0;
const C_TABLE: usize = 1;
const C_FRAME: usize = 2;
const C_IMAGE: usize = 3;
const C_OBJECT: usize = 4;
const C_PAGE: usize = 5;
const C_MARK: usize = 6;
const C_SECTION: usize = 7;
const C_LINK: usize = 8;
const C_REF: usize = 9;
const C_INDEX: usize = 10;
const C_COMMENT: usize = 11;
const C_FIELD: usize = 12;
const C_FOOT: usize = 13;
const C_END: usize = 14;
const C_DRAW: usize = 15;

/// Auswahl der angezeigten Überschriftenebenen.
const LEVELS: [(u8, &str); 10] = [(1, "Bis Ebene 1"), (2, "Bis Ebene 2"), (3, "Bis Ebene 3"), (4, "Bis Ebene 4"), (5, "Bis Ebene 5"), (6, "Bis Ebene 6"), (7, "Bis Ebene 7"), (8, "Bis Ebene 8"), (9, "Bis Ebene 9"), (10, "Alle Ebenen")];

const ROW_H: f32 = 28.0;
const CAT_H: f32 = 32.0;
const GRIP_W: f32 = 26.0;

/// Was ein Eintrag ist (bestimmt Sprung, Menü und Löschen).
#[derive(Clone, Debug, PartialEq)]
enum Kind {
    /// Überschrift mit Blockindex im Haupttext.
    Heading(usize),
    /// Tabelle: Story und Block.
    Table(u32, usize),
    Frame(u32),
    /// Seite (0-basiert).
    Page(usize),
    Bookmark(String),
    Section(u32),
    Link,
    Field,
    Ref,
    Index(u32),
    Comment(u32),
    Note(u32),
}

/// Ein Eintrag der Liste.
#[derive(Clone, Debug)]
struct Item {
    kind: Kind,
    label: String,
    /// Zusatz rechts (gedämpft).
    sub: String,
    /// Kleingeschriebener Suchtext.
    key: String,
    /// Überschriftenebene (0 = keine Einrückung).
    level: u8,
    /// Sprungziel und Ende des Bereichs (gleich bei Punkten).
    pos: Pos,
    end: Pos,
}

/// Zustand dieses Bereichs.
#[derive(Default)]
pub struct State {
    /// Eingabe im Seitenfeld.
    page: String,
    /// Nur Überschriften zeigen.
    only_headings: bool,
    /// Angezeigte Überschriftenebenen (0 = alle).
    levels: u8,
    /// Suchtext.
    query: String,
    /// Eingeklappte Kategorien.
    closed: BTreeSet<usize>,
    init: bool,
    /// Stand des Dokuments (`Writer::rev`), für den die Liste gebaut ist.
    built: Option<u64>,
    items: Vec<Vec<Item>>,
    /// Überschriften: Blockindex und Ebene (gleiche Reihenfolge wie die erste Kategorie).
    heads: Vec<(usize, u8)>,
    /// Gerade umbenannt: Kategorie, Eintrag, Text.
    rename: Option<(usize, usize, String)>,
    rename_focus: bool,
    /// Gerade gezogene Überschrift (Index in `heads`).
    drag: Option<usize>,
    last_active: Option<(usize, usize)>,
    /// Zeile (Index in der Zeilenliste), die in Sicht gerollt werden soll.
    focus_scroll: Option<usize>,
    /// Seitenfeld beim nächsten Bild fokussieren (Strg+Umschalt+F5).
    pub focus_page: bool,
    /// Ziehmodus: 0 Hyperlink, 1 Verweis, 2 Kopie (siehe `ziehen::Mode`).
    drag_mode: u8,
    /// Schreibmarke nicht verfolgen.
    no_follow: bool,
    /// Zugeklappte Kapitel (Blockindex der Überschrift): ihre Unterkapitel sind ausgeblendet.
    closed_chap: BTreeSet<usize>,
    /// Einträge, auf denen die Schreibmarke gerade steht (Kategorie, Eintrag), und der Stand, für den sie berechnet sind.
    track: Vec<(usize, usize)>,
    track_key: Option<(Pos, u64)>,
}

/// Aktion aus der Oberfläche; wird nach dem Zeichnen ausgeführt (je Bild höchstens eine).
enum Act {
    Go(usize, usize),
    Select(usize, usize),
    Rename(usize, usize),
    RenameDone(usize, usize, String),
    Delete(usize, usize),
    DeleteChapter(usize),
    Move(usize, i32),
    Shift(usize, i32),
    Drop(usize, usize),
    Update(usize, usize),
    Edit(usize, usize),
    Props(usize, usize),
    Page(usize),
    /// Kapitel zu-/aufklappen: Überschrift (Index in `heads`).
    Fold(usize),
    /// Zu diesem geöffneten Textdokument wechseln.
    Doc(usize),
    /// Alle Kapitel zuklappen (true) oder aufklappen (false).
    FoldAll(bool),
}

/// Zeile der sichtbaren Liste.
#[derive(Clone, Copy)]
enum Line {
    Cat(usize, usize),
    Item(usize, usize),
}

// ------------------------------------------------------------------------------------------------ Hilfen

/// Kürzt Text auf `n` Zeichen und ersetzt Umbrüche und Objektzeichen durch Leerzeichen.
fn clip(s: &str, n: usize) -> String {
    let t: String = s.chars().map(|ch| if ch == OBJ || ch == LINE_BREAK || ch == '\n' || ch == '\t' { ' ' } else { ch }).collect();
    let t = t.trim();
    if t.chars().count() > n {
        format!("{}…", t.chars().take(n).collect::<String>().trim_end())
    } else {
        t.to_string()
    }
}

/// Block im Haupttext, zu dem eine Position gehört (auch aus Zellen, Rahmen und Noten heraus).
fn body_block(d: &Doc, mut pos: Pos) -> Option<usize> {
    for _ in 0..32 {
        if pos.s == BODY {
            return Some(pos.b);
        }
        match d.owner(pos.s) {
            Owner::Cell { story, b, .. } => pos = Pos::new(story, b, 0),
            Owner::Frame(id) => pos = frames::frame_pos(d, id)?,
            Owner::Note(id) => pos = notes::note_anchor(d, id)?,
            _ => return None,
        }
    }
    None
}

/// Ende (exklusiv) des Kapitels der Überschrift `i`: nächste Überschrift gleicher oder höherer Ebene (`with_sub`) bzw. irgendeine.
fn chapter_end(heads: &[(usize, u8)], i: usize, with_sub: bool, len: usize) -> usize {
    let lv = heads.get(i).map_or(0, |h| h.1);
    heads.iter().skip(i + 1).find(|h| !with_sub || h.1 <= lv).map_or(len, |h| h.0)
}

/// Verschiebt die Blöcke `b..e` des Haupttexts vor den Block `at` (Ziel außerhalb von `b..=e`). Liefert den neuen Index von `b`.
fn move_range(d: &mut Doc, b: usize, e: usize, at: usize) -> Option<usize> {
    let body = d.stories.get_mut(&BODY)?;
    if (at >= b && at <= e) || e > body.blocks.len() || at > body.blocks.len() || b >= e {
        return None;
    }
    let mut v = body.blocks.clone();
    let seg: Vec<Block> = v.drain(b..e).collect();
    let at2 = if at > e { at - (e - b) } else { at };
    v.splice(at2..at2, seg);
    body.blocks = v;
    body.fix();
    Some(at2)
}

/// Alle Tabellen unter Story `s` (verschachtelte eingeschlossen): Story, Block, Zeilen, Spalten.
fn collect_tables(d: &Doc, s: u32, depth: u8, out: &mut Vec<(u32, usize, usize, usize)>) {
    if depth > 6 {
        return;
    }
    for (b, blk) in d.story(s).blocks.iter().enumerate() {
        if let Block::Table(t) = blk {
            out.push((s, b, t.nrows(), t.ncols()));
            for r in &t.rows {
                for cell in &r.cells {
                    if !cell.covered && cell.story != 0 {
                        collect_tables(d, cell.story, depth + 1, out);
                    }
                }
            }
        }
    }
}

/// Baut alle Listen neu auf.
fn build(w: &mut Writer, st: &mut State) {
    let pages: Vec<(String, String)> = w.layout().pages.iter().map(|p| (p.label.clone(), p.style.clone())).collect();
    let d = &w.d;
    let nums = Numbers::new(d);
    let mut cats: Vec<Vec<Item>> = (0..CATS.len()).map(|_| Vec::new()).collect();
    let mut heads = Vec::new();
    let mk = |kind: Kind, label: String, sub: String, level: u8, pos: Pos, end: Pos| {
        let key = format!("{label} {sub}").to_lowercase();
        Item { kind, label, sub, key, level, pos, end }
    };
    // Überschriften
    for h in nums.headings() {
        heads.push((h.b, h.level));
        let t = if h.text.is_empty() { "(leer)".to_string() } else { clip(&h.text, 80) };
        let label = if h.number.is_empty() { t } else { format!("{} {}", h.number, t) };
        let p = Pos::body(h.b, 0);
        cats[C_HEAD].push(mk(Kind::Heading(h.b), label, String::new(), h.level, p, p));
    }
    // Tabellen
    let mut tabs = Vec::new();
    collect_tables(d, BODY, 0, &mut tabs);
    for (n, (s, b, r, co)) in tabs.into_iter().enumerate() {
        let p = Pos::new(s, b, 0);
        let name = d.table(s, b).map(|t| t.p.name.trim().to_string()).unwrap_or_default();
        let label = if name.is_empty() { format!("Tabelle {}", n + 1) } else { name };
        cats[C_TABLE].push(mk(Kind::Table(s, b), label, format!("{r} Zeilen, {co} Spalten"), 0, p, p));
    }
    // Rahmen, Bilder, Objekte, Zeichnungen
    for id in frames::frames_in_order(d) {
        let Some(f) = d.frames.get(&id) else { continue };
        let ci = match &f.kind {
            FrameKind::Text { .. } => C_FRAME,
            FrameKind::Image(_) => C_IMAGE,
            FrameKind::Chart { .. } | FrameKind::Formula { .. } | FrameKind::Media { .. } | FrameKind::Sheet { .. } | FrameKind::Fontwork { .. } | FrameKind::Code { .. } | FrameKind::Signature { .. } | FrameKind::Path { .. } | FrameKind::Clip { .. } | FrameKind::Floating { .. } => C_OBJECT,
            FrameKind::Shape { .. } | FrameKind::Drawing { .. } => C_DRAW,
        };
        let (label, sub) = if f.name.is_empty() { (f.label().to_string(), String::new()) } else { (f.name.clone(), f.label().to_string()) };
        let p = frames::frame_pos(d, id).unwrap_or_default();
        cats[ci].push(mk(Kind::Frame(id), label, sub, 0, p, p));
    }
    // Seiten
    for (i, (label, style)) in pages.into_iter().enumerate() {
        let sub = if style == "Standard" { String::new() } else { style };
        cats[C_PAGE].push(mk(Kind::Page(i), format!("Seite {}", if label.is_empty() { (i + 1).to_string() } else { label }), sub, 0, Pos::default(), Pos::default()));
    }
    // Textmarken
    for (name, p) in notes::bookmarks(d) {
        let end = notes::bookmark_range(d, &name).map_or(p, |r| r.1);
        let start = notes::bookmark_range(d, &name).map_or(p, |r| r.0);
        cats[C_MARK].push(mk(Kind::Bookmark(name.clone()), name, String::new(), 0, start, end));
    }
    // Bereiche und Verzeichnisse
    for (id, sec) in &d.sections {
        let Some((s, a, z)) = notes::section_range(d, *id) else { continue };
        let (p, e) = (Pos::new(s, a, 0), Pos::new(s, z, d.story(s).blocks.get(z).map_or(0, Block::len)));
        match &sec.index {
            None => cats[C_SECTION].push(mk(Kind::Section(*id), sec.name.clone(), if sec.hidden { "ausgeblendet".into() } else { String::new() }, 0, p, e)),
            Some(def) => {
                let kind = match def.kind {
                    owndraw_core::ownwrite::IndexKind::Toc => "Inhalt",
                    owndraw_core::ownwrite::IndexKind::Alphabetical => "Stichwort",
                    owndraw_core::ownwrite::IndexKind::Figures => "Abbildungen",
                    owndraw_core::ownwrite::IndexKind::Tables => "Tabellen",
                    owndraw_core::ownwrite::IndexKind::User => "Benutzer",
                    owndraw_core::ownwrite::IndexKind::Bibliography => "Literatur",
                    owndraw_core::ownwrite::IndexKind::Objects => "Objekte",
                };
                let title = if def.title.trim().is_empty() { kind.to_string() } else { def.title.clone() };
                cats[C_INDEX].push(mk(Kind::Index(*id), title, kind.to_string(), 0, p, e));
            }
        }
    }
    // Hyperlinks (aufeinanderfolgende Stücke mit gleichem Ziel zählen als einer) und Texte der Absätze mit Kennung
    let mut para_text: HashMap<u32, String> = HashMap::new();
    let flush = |cats: &mut Vec<Vec<Item>>, cur: &mut Option<(String, Pos, usize, String)>| {
        if let Some((url, a, end, text)) = cur.take() {
            let label = if text.trim().is_empty() { url.clone() } else { clip(&text, 60) };
            cats[C_LINK].push(mk(Kind::Link, label, clip(&url, 40), 0, a, Pos::new(a.s, a.b, end)));
        }
    };
    for (s, b) in d.reading_order() {
        let Some(p) = d.story(s).para(b) else { continue };
        if p.id != 0 && s == BODY {
            para_text.insert(p.id, clip(&p.text(), 60));
        }
        let mut cur: Option<(String, Pos, usize, String)> = None;
        let mut o = 0;
        for r in &p.runs {
            let n = r.len();
            if !r.a.link.is_empty() && r.a.inl.is_none() {
                match &mut cur {
                    Some(c) if c.0 == r.a.link => {
                        c.2 = o + n;
                        c.3.push_str(&r.t);
                    }
                    _ => {
                        flush(&mut cats, &mut cur);
                        cur = Some((r.a.link.clone(), Pos::new(s, b, o), o + n, r.t.clone()));
                    }
                }
            } else {
                flush(&mut cats, &mut cur);
            }
            o += n;
        }
        flush(&mut cats, &mut cur);
    }
    // Felder und Querverweise
    for (p, f) in fields::fields_in_order(d) {
        let end = Pos::new(p.s, p.b, p.o + 1);
        if let Field::Ref { target, show } = &f {
            let label = match target {
                RefTarget::Para(id) => para_text.get(id).cloned().filter(|t| !t.is_empty()).unwrap_or_else(|| "Absatz".into()),
                RefTarget::Bookmark(n) => n.clone(),
                RefTarget::Note(id) => format!("Fußnote {}", nums.note(*id)),
            };
            let sub = match show {
                RefShow::Page => "Seite",
                RefShow::PageStyle => "Seite (wie Seitenvorlage)",
                RefShow::Number => "Nummer",
                RefShow::Text => "Text",
                RefShow::Label => "Kategorie",
                RefShow::Caption => "Beschriftung",
                RefShow::AboveBelow => "oben/unten",
                RefShow::NumberNoContext => "Nummer (ohne Kontext)",
                RefShow::NumberFull => "Nummer (vollständig)",
            };
            cats[C_REF].push(mk(Kind::Ref, label, sub.to_string(), 0, p, end));
        } else {
            let name = fields::field_name(&f);
            let label = match &f {
                Field::SetVar { name: n, .. } | Field::GetVar { name: n, .. } | Field::Merge { name: n } => format!("{name}: {n}"),
                Field::Input { hint, .. } | Field::Placeholder { hint, .. } if !hint.is_empty() => format!("{name}: {hint}"),
                _ => name.to_string(),
            };
            cats[C_FIELD].push(mk(Kind::Field, label, String::new(), 0, p, end));
        }
    }
    // Kommentare
    for id in notes::comments_in_order(d) {
        let Some(cm) = d.comments.iter().find(|x| x.id == id) else { continue };
        let (a, z) = notes::comment_range(d, id).unwrap_or_default();
        let plain = owndraw_core::ownwrite::richtext::plain(&cm.text);
        let t = if plain.trim().is_empty() { "(leer)".to_string() } else { clip(&plain, 50) };
        cats[C_COMMENT].push(mk(Kind::Comment(id), format!("{}: {}", cm.author, t), if cm.done { "erledigt".into() } else { String::new() }, 0, a, z));
    }
    // Fuß- und Endnoten
    for (end, ci) in [(false, C_FOOT), (true, C_END)] {
        for id in notes::notes_in_order(d, end) {
            let Some(n) = d.notes.get(&id) else { continue };
            let p = notes::note_anchor(d, id).unwrap_or_default();
            let t = clip(&d.story(n.story).plain(), 60);
            cats[ci].push(mk(Kind::Note(id), format!("{}  {}", nums.note(id), if t.is_empty() { "(leer)" } else { &t }), String::new(), 0, p, p));
        }
    }
    st.items = cats;
    st.heads = heads;
}

// ------------------------------------------------------------------------------------------------ Zeichnen

/// Menüzeile im Kontextmenü (28 pt hoch). true, wenn gewählt.
fn menu_item(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let r = ui.add_enabled(enabled, egui::Button::new(label).frame(false).min_size(vec2(200.0, 28.0)));
    if r.clicked() {
        ui.close();
        return true;
    }
    false
}

/// Malt eine Kategorie-Kopfzeile.
fn paint_cat(ui: &Ui, rect: Rect, resp: &Response, ci: usize, count: usize, open: bool) {
    let p = pal();
    let pt = ui.painter();
    if resp.hovered() || resp.has_focus() {
        pt.rect_filled(rect, CornerRadius::same(style::btn_r()), c(p.hover));
    }
    if resp.has_focus() {
        pt.rect_stroke(rect, CornerRadius::same(style::btn_r()), Stroke::new(1.5, c(p.accent)), StrokeKind::Inside);
    }
    let m = pos2(rect.left() + 12.0, rect.center().y);
    let pts = if open { vec![m + vec2(-4.5, -2.5), m + vec2(4.5, -2.5), m + vec2(0.0, 3.0)] } else { vec![m + vec2(-2.5, -4.5), m + vec2(-2.5, 4.5), m + vec2(3.0, 0.0)] };
    pt.add(Shape::convex_polygon(pts, c(p.dim), Stroke::NONE));
    icons::paint(pt, Rect::from_center_size(pos2(rect.left() + 34.0, rect.center().y), vec2(16.0, 16.0)), CATS[ci].1, c(p.dim));
    pt.text(pos2(rect.left() + 50.0, rect.center().y), egui::Align2::LEFT_CENTER, CATS[ci].0, FontId::proportional(fs::SECTION), c(p.text));
    pt.text(pos2(rect.right() - 8.0, rect.center().y), egui::Align2::RIGHT_CENTER, count.to_string(), FontId::proportional(fs::SMALL), c(p.dim));
}

/// Malt eine Eintragszeile (`grip` = Ziehgriff rechts).
fn paint_item(ui: &Ui, rect: Rect, resp: &Response, it: &Item, active: bool, grip: bool, fold: Option<bool>) {
    let p = pal();
    let pt = ui.painter();
    let rr = CornerRadius::same(style::btn_r());
    if active {
        pt.rect_filled(rect, rr, c(p.active));
    } else if resp.hovered() {
        pt.rect_filled(rect, rr, c(p.hover));
    }
    if resp.has_focus() {
        pt.rect_stroke(rect, rr, Stroke::new(1.5, c(p.accent)), StrokeKind::Inside);
    }
    let x = rect.left() + 10.0 + if it.level > 0 { 12.0 + it.level.saturating_sub(1).min(6) as f32 * 12.0 } else { 0.0 } + if it.level == 0 { 14.0 } else { 0.0 };
    if let Some(open) = fold {
        let m = pos2(x - 8.0, rect.center().y);
        let pts = if open { vec![m + vec2(-3.5, -2.0), m + vec2(3.5, -2.0), m + vec2(0.0, 2.5)] } else { vec![m + vec2(-2.0, -3.5), m + vec2(-2.0, 3.5), m + vec2(2.5, 0.0)] };
        pt.add(Shape::convex_polygon(pts, c(p.dim), Stroke::NONE));
    }
    let mut right = rect.right() - 6.0;
    if grip {
        right -= GRIP_W - 4.0;
        // Griff: zwei Spalten mit drei Punkten
        for dx in [-3.0, 3.0] {
            for dy in [-5.0, 0.0, 5.0] {
                pt.circle_filled(pos2(rect.right() - GRIP_W / 2.0 + dx, rect.center().y + dy), 1.4, c(if resp.hovered() || active { p.dim } else { p.disabled }));
            }
        }
    }
    if !it.sub.is_empty() {
        let g = pt.layout_no_wrap(it.sub.clone(), FontId::proportional(fs::CAPTION), c(p.dim));
        let sw = g.size().x.min(rect.width() * 0.4);
        let r = Rect::from_min_max(pos2(right - sw, rect.top()), pos2(right, rect.bottom()));
        pt.with_clip_rect(r).galley(pos2(right - sw, rect.center().y - g.size().y / 2.0), g, c(p.dim));
        right -= sw + 8.0;
    }
    let clipr = Rect::from_min_max(pos2(x, rect.top()), pos2(right.max(x), rect.bottom()));
    pt.with_clip_rect(clipr).text(pos2(x, rect.center().y), egui::Align2::LEFT_CENTER, &it.label, FontId::proportional(fs::BODY), c(if active { p.accent } else { p.text }));
}

/// Kontextmenü eines Eintrags.
fn item_menu(ui: &mut Ui, ci: usize, i: usize, it: &Item, ro: bool, acts: &mut Vec<Act>) {
    if menu_item(ui, "Gehe zu", true) {
        acts.push(Act::Go(ci, i));
    }
    if !matches!(it.kind, Kind::Page(_)) && menu_item(ui, "Auswählen", true) {
        acts.push(Act::Select(ci, i));
    }
    match &it.kind {
        Kind::Heading(_) => {
            if menu_item(ui, "Kapitel höher stufen", !ro && it.level > 1) {
                acts.push(Act::Shift(i, -1));
            }
            if menu_item(ui, "Kapitel tiefer stufen", !ro && it.level < 10) {
                acts.push(Act::Shift(i, 1));
            }
            if menu_item(ui, "Kapitel nach oben", !ro) {
                acts.push(Act::Move(i, -1));
            }
            if menu_item(ui, "Kapitel nach unten", !ro) {
                acts.push(Act::Move(i, 1));
            }
            if menu_item(ui, "Überschrift löschen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
            if menu_item(ui, "Kapitel löschen", !ro) {
                acts.push(Act::DeleteChapter(i));
            }
            ui.separator();
            if menu_item(ui, "Unterkapitel zu-/aufklappen", true) {
                acts.push(Act::Fold(i));
            }
            if menu_item(ui, "Alle Kapitel zuklappen", true) {
                acts.push(Act::FoldAll(true));
            }
            if menu_item(ui, "Alle Kapitel aufklappen", true) {
                acts.push(Act::FoldAll(false));
            }
        }
        Kind::Frame(_) => {
            if menu_item(ui, "Umbenennen", !ro) {
                acts.push(Act::Rename(ci, i));
            }
            if menu_item(ui, "Eigenschaften …", !ro) {
                acts.push(Act::Props(ci, i));
            }
            if menu_item(ui, "Löschen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
        Kind::Bookmark(_) => {
            if menu_item(ui, "Umbenennen", !ro) {
                acts.push(Act::Rename(ci, i));
            }
            if menu_item(ui, "Löschen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
        Kind::Section(_) => {
            if menu_item(ui, "Umbenennen", !ro) {
                acts.push(Act::Rename(ci, i));
            }
            if menu_item(ui, "Bereich aufheben (Text bleibt)", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
        Kind::Index(_) => {
            if menu_item(ui, "Umbenennen", !ro) {
                acts.push(Act::Rename(ci, i));
            }
            if menu_item(ui, "Aktualisieren", !ro) {
                acts.push(Act::Update(ci, i));
            }
            if menu_item(ui, "Bearbeiten …", !ro) {
                acts.push(Act::Edit(ci, i));
            }
            if menu_item(ui, "Löschen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
        Kind::Link => {
            if menu_item(ui, "Link entfernen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
        Kind::Page(_) => {}
        Kind::Table(..) => {
            if menu_item(ui, "Umbenennen", !ro) {
                acts.push(Act::Rename(ci, i));
            }
            if menu_item(ui, "Löschen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
        Kind::Field | Kind::Ref | Kind::Comment(_) | Kind::Note(_) => {
            if menu_item(ui, "Löschen", !ro) {
                acts.push(Act::Delete(ci, i));
            }
        }
    }
}

/// Kopfbereich: Seitenfeld, Knöpfe, Suchfeld.
fn header(w: &mut Writer, st: &mut State, ui: &mut Ui, ro: bool, cur_h: Option<usize>, acts: &mut Vec<Act>) {
    let p = pal();
    let npages = w.lay().pages.len();
    let cur_page = w.cur_page() + 1;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = sp::S;
        ui.label(egui::RichText::new("Gehe zu Seite").size(fs::SMALL).color(c(p.dim)));
        let r = ui.allocate_ui(vec2(64.0, 28.0), |ui| widgets::text(ui, &mut st.page, &cur_page.to_string())).inner;
        r.clone().on_hover_text("Seitennummer eingeben und Enter drücken");
        if std::mem::take(&mut st.focus_page) {
            r.request_focus();
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Ok(n) = st.page.trim().parse::<usize>() {
                acts.push(Act::Page(n.clamp(1, npages.max(1)) - 1));
            }
            st.page.clear();
        }
        ui.label(egui::RichText::new(format!("von {npages}")).size(fs::SMALL).color(c(p.dim)));
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        let tip = if st.only_headings { "Alle Einträge zeigen" } else { "Nur Überschriften zeigen" };
        if widgets::icon_btn(ui, Icon::Toc, tip, st.only_headings, true).clicked() {
            st.only_headings = !st.only_headings;
        }
        let mut lv = if st.levels == 0 { 10 } else { st.levels.min(10) };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if widgets::combo(ui, "w-nav-levels", &mut lv, &LEVELS) {
                st.levels = if lv >= 10 { 0 } else { lv };
            }
        });
        ui.add_space(sp::XS);
        let can = cur_h.is_some() && !ro;
        let h = cur_h.unwrap_or(0);
        let lvl = cur_h.and_then(|h| st.heads.get(h)).map_or(0, |x| x.1);
        if widgets::icon_btn(ui, Icon::MoveUp, "Kapitel nach oben", false, can).clicked() {
            acts.push(Act::Move(h, -1));
        }
        if widgets::icon_btn(ui, Icon::MoveDown, "Kapitel nach unten", false, can).clicked() {
            acts.push(Act::Move(h, 1));
        }
        if widgets::icon_btn(ui, Icon::ListPromote, "Ebene höher (Kapitel samt Unterkapiteln)", false, can && lvl > 1).clicked() {
            acts.push(Act::Shift(h, -1));
        }
        if widgets::icon_btn(ui, Icon::ListDemote, "Ebene niedriger (Kapitel samt Unterkapiteln)", false, can && lvl < 10).clicked() {
            acts.push(Act::Shift(h, 1));
        }
    });
    // Mehrere Textdokumente: Dokument wechseln
    if w.cu.docs.len() > 1 {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Dokument").size(fs::SMALL).color(c(p.dim)));
            let names: Vec<String> = w.cu.docs.clone();
            let mut cur = names.get(w.cu.doc_at).cloned().unwrap_or_default();
            if widgets::combo_str(ui, "w-nav-docs", &mut cur, &names, 200.0) {
                if let Some(n) = names.iter().position(|x| *x == cur) {
                    acts.push(Act::Doc(n));
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(egui::RichText::new("Ziehen:").size(fs::SMALL).color(c(p.dim)));
        widgets::combo(ui, "w-nav-dragmode", &mut st.drag_mode, &super::super::ziehen::Mode::ALL);
        let mut follow = !st.no_follow;
        if widgets::check(ui, &mut follow, "Schreibmarke folgen") {
            st.no_follow = !follow;
        }
    });
    widgets::text(ui, &mut st.query, "Einträge suchen …");
    ui.add_space(sp::XS);
}

// ------------------------------------------------------------------------------------------------ Gesamtansicht

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    if super::globalnav::show(w, ui, sh) {
        return;
    }
    let ctx = ui.ctx().clone();
    let mut st = std::mem::take(&mut w.side.navigator);
    if !st.init {
        st.init = true;
        st.closed.insert(C_PAGE);
    }
    if st.built != Some(w.rev) || st.items.len() != CATS.len() {
        build(w, &mut st);
        st.built = Some(w.rev);
        if st.rename.as_ref().is_some_and(|r| st.items.get(r.0).is_none_or(|v| r.1 >= v.len())) {
            st.rename = None;
        }
    }
    let ro = w.read_only();
    let len = w.d.body().blocks.len();
    let maxlv = if st.levels == 0 { 10 } else { st.levels };
    let cb = body_block(&w.d, w.cur);
    let cur_h = cb.and_then(|cb| st.heads.iter().rposition(|h| h.0 <= cb));
    // Hervorgehobene Überschrift: die letzte sichtbare vor der Schreibmarke
    let active_h = cb.and_then(|cb| st.heads.iter().rposition(|h| h.0 <= cb && h.1 <= maxlv));
    let sel_frame = w.sel_frame();
    let mut acts: Vec<Act> = Vec::new();
    // Einträge unter der Schreibmarke (für alle Arten), nur neu berechnen, wenn sich Marke oder Dokument ändern
    let mut track_changed = false;
    if !st.no_follow && st.track_key != Some((w.cur, w.rev)) {
        let t = track_items(w, &st);
        track_changed = t != st.track;
        st.track = t;
        st.track_key = Some((w.cur, w.rev));
    }
    let track: Vec<(usize, usize)> = if st.no_follow { Vec::new() } else { st.track.clone() };
    // Unter zugeklappten Kapiteln ausgeblendete Überschriften
    let mut hidden = vec![false; st.items[C_HEAD].len()];
    let mut skip: Option<u8> = None;
    for (i, it) in st.items[C_HEAD].iter().enumerate() {
        if let Some(l) = skip {
            if it.level > l {
                hidden[i] = true;
                continue;
            }
            skip = None;
        }
        if let Kind::Heading(b) = it.kind {
            if st.closed_chap.contains(&b) {
                skip = Some(it.level);
            }
        }
    }

    header(w, &mut st, ui, ro, cur_h, &mut acts);

    // ---- sichtbare Zeilen
    let q = st.query.trim().to_lowercase();
    let mut lines: Vec<Line> = Vec::new();
    for ci in 0..CATS.len() {
        if st.only_headings && ci != C_HEAD {
            continue;
        }
        let hit: Vec<usize> = st.items[ci].iter().enumerate().filter(|(i, it)| (ci != C_HEAD || (it.level <= maxlv && (!q.is_empty() || !hidden.get(*i).copied().unwrap_or(false)))) && (q.is_empty() || it.key.contains(&q))).map(|(i, _)| i).collect();
        if hit.is_empty() {
            continue;
        }
        lines.push(Line::Cat(ci, hit.len()));
        if !q.is_empty() || !st.closed.contains(&ci) {
            lines.extend(hit.into_iter().map(|i| Line::Item(ci, i)));
        }
    }
    if lines.is_empty() {
        widgets::hint(ui, if q.is_empty() { "Im Dokument gibt es noch nichts zum Anzeigen." } else { "Nichts gefunden." });
    }

    // ---- Liste zeichnen (nur sichtbare Zeilen, die anderen reservieren Platz)
    let items = std::mem::take(&mut st.items);
    let mut rename = st.rename.take();
    let rename_focus = std::mem::take(&mut st.rename_focus);
    let active_now = active_h.map(|i| (C_HEAD, i));
    let scroll_active = active_now.is_some() && st.last_active != active_now;
    st.last_active = active_now;
    let clip_r = ui.clip_rect();
    let width = ui.available_width();
    let mut ids: Vec<Id> = Vec::with_capacity(lines.len());
    let mut hrects: Vec<(Rect, usize)> = Vec::new();
    let mut toggle: Option<usize> = None;
    let mut scroll_line = st.focus_scroll.take();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for (li, line) in lines.iter().enumerate() {
            let h = if matches!(line, Line::Cat(..)) { CAT_H } else { ROW_H };
            let (_, rect) = ui.allocate_space(vec2(width, h));
            let id = match line {
                Line::Cat(ci, _) => ui.make_persistent_id(("w-nav-cat", ci)),
                Line::Item(ci, i) => ui.make_persistent_id(("w-nav-item", ci, i)),
            };
            ids.push(id);
            let active = match line {
                Line::Item(ci, i) if *ci == C_HEAD => active_now == Some((*ci, *i)),
                Line::Item(ci, i) => matches!(&items[*ci][*i].kind, Kind::Frame(f) if Some(*f) == sel_frame) || track.contains(&(*ci, *i)),
                _ => false,
            };
            if let Line::Item(ci, i) = line {
                if *ci == C_HEAD {
                    hrects.push((rect, *i));
                }
            }
            if (active && *line_ci(line) == C_HEAD && scroll_active) || scroll_line == Some(li) || (track_changed && active && *line_ci(line) != C_HEAD) {
                ui.scroll_to_rect(rect, None);
                if scroll_line == Some(li) {
                    scroll_line = None;
                }
            }
            if !rect.intersects(clip_r) {
                continue;
            }
            match *line {
                Line::Cat(ci, n) => {
                    let r = ui.interact(rect, id, Sense::click());
                    let open = !q.is_empty() || !st.closed.contains(&ci);
                    paint_cat(ui, rect, &r, ci, n, open);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, CATS[ci].0));
                    if r.clicked() && q.is_empty() {
                        toggle = Some(ci);
                    }
                }
                Line::Item(ci, i) => {
                    let it = &items[ci][i];
                    // Umbenennen: Textfeld statt Zeile
                    if let Some((rc, ri, buf)) = rename.as_mut().filter(|r| r.0 == ci && r.1 == i) {
                        let _ = (rc, ri);
                        let te = egui::TextEdit::singleline(buf).font(FontId::proportional(fs::BODY)).desired_width(rect.width() - 8.0);
                        let r = ui.put(rect.shrink2(vec2(4.0, 1.0)), te);
                        if rename_focus {
                            r.request_focus();
                        }
                        if r.lost_focus() {
                            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                                acts.push(Act::RenameDone(ci, i, String::new()));
                            } else {
                                acts.push(Act::RenameDone(ci, i, buf.clone()));
                            }
                        }
                        continue;
                    }
                    let r = ui.interact(rect, id, Sense::click_and_drag());
                    let grip = matches!(it.kind, Kind::Heading(_)) && !ro;
                    let kids = ci == C_HEAD && items[C_HEAD].get(i + 1).is_some_and(|n| n.level > it.level);
                    let closed = matches!(it.kind, Kind::Heading(b) if st.closed_chap.contains(&b));
                    paint_item(ui, rect, &r, it, active, grip, kids.then_some(!closed));
                    if kids && q.is_empty() {
                        let x = rect.left() + 22.0 + it.level.saturating_sub(1).min(6) as f32 * 12.0;
                        let fr = ui.interact(Rect::from_min_max(pos2(x - 18.0, rect.top()), pos2(x, rect.bottom())), id.with("fold"), Sense::click());
                        if fr.clicked() {
                            acts.push(Act::Fold(i));
                        }
                        fr.on_hover_text(if closed { "Unterkapitel aufklappen" } else { "Unterkapitel zuklappen" });
                    }
                    if r.drag_started() && !r.dragged_by(egui::PointerButton::Secondary) {
                        let hpos = ui.input(|inp| inp.pointer.press_origin());
                        let on_grip = grip && hpos.is_some_and(|pp| pp.x >= rect.right() - GRIP_W);
                        if !on_grip {
                            let nd = nav_drag(&w.d, &st.heads, it, len);
                            w.cu.drag = Some(super::super::ziehen::DragJob { label: nd.text.clone(), payload: super::super::ziehen::Payload::Nav(nd), mode: super::super::ziehen::Mode::from_index(st.drag_mode) });
                        }
                    }
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &it.label));
                    if grip {
                        let gr = ui.interact(Rect::from_min_max(pos2(rect.right() - GRIP_W, rect.top()), rect.max), id.with("grip"), Sense::drag());
                        if gr.hovered() || gr.dragged() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        if gr.drag_started() {
                            st.drag = Some(i);
                        }
                        gr.on_hover_text("Ziehen, um das Kapitel samt Unterkapiteln zu verschieben");
                    }
                    if r.double_clicked() && ci == C_HEAD {
                        acts.push(Act::Select(ci, i));
                    } else if r.clicked() && !ui.input(|inp| inp.pointer.press_origin()).is_some_and(|pp| kids && q.is_empty() && pp.x < rect.left() + 22.0 + it.level.saturating_sub(1).min(6) as f32 * 12.0) {
                        acts.push(Act::Go(ci, i));
                    }
                    r.context_menu(|ui| item_menu(ui, ci, i, it, ro, &mut acts));
                }
            }
        }
    });
    if let Some(ci) = toggle {
        if !st.closed.remove(&ci) {
            st.closed.insert(ci);
        }
    }

    // ---- Ziehen: Einfügelinie und Ablegen
    if let Some(from) = st.drag {
        let (pointer, down, esc) = ui.input(|i| (i.pointer.latest_pos(), i.pointer.any_down(), i.key_pressed(egui::Key::Escape)));
        let (fb, fe) = (st.heads.get(from).map_or(0, |h| h.0), chapter_end(&st.heads, from, true, len));
        let mut slot: Option<(usize, f32, Rect)> = None;
        if let (Some(pp), false) = (pointer, hrects.is_empty()) {
            slot = match hrects.iter().find(|(r, _)| pp.y < r.center().y) {
                Some((r, hi)) => Some((st.heads[*hi].0, r.top(), *r)),
                None => hrects.last().map(|(r, hi)| (chapter_end(&st.heads, *hi, true, len), r.bottom(), *r)),
            };
            slot = slot.filter(|(at, ..)| !(*at >= fb && *at <= fe));
            if pp.y < clip_r.top() + 24.0 {
                ui.scroll_with_delta(vec2(0.0, 10.0));
            } else if pp.y > clip_r.bottom() - 24.0 {
                ui.scroll_with_delta(vec2(0.0, -10.0));
            }
        }
        if down && !esc {
            let p = pal();
            if let Some((_, y, r)) = slot {
                ui.painter().line_segment([pos2(r.left() + 4.0, y), pos2(r.right() - 4.0, y)], Stroke::new(2.5, c(p.accent)));
                ui.painter().circle_filled(pos2(r.left() + 4.0, y), 3.5, c(p.accent));
            }
            if let (Some(pp), Some(it)) = (pointer, items[C_HEAD].get(from)) {
                let lp = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, ui.make_persistent_id("w-nav-drag")));
                let g = lp.layout_no_wrap(it.label.clone(), FontId::proportional(fs::SMALL), c(p.on_accent));
                let r = Rect::from_min_size(pp + vec2(12.0, 8.0), g.size() + vec2(14.0, 8.0));
                lp.rect_filled(r, CornerRadius::same(6), c(p.accent));
                lp.galley(r.min + vec2(7.0, 4.0), g, c(p.on_accent));
            }
            ctx.request_repaint();
        } else {
            st.drag = None;
            if !esc {
                if let Some((at, ..)) = slot {
                    acts.push(Act::Drop(from, at));
                }
            }
        }
    }

    // ---- Tastatur: Pfeile bewegen den Fokus, Entf löscht
    if rename.is_none() && st.drag.is_none() {
        let f = ui.memory(|m| m.focused());
        if let Some(li) = f.and_then(|f| ids.iter().position(|i| *i == f)) {
            let (down, up, del) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)));
            let next = if down { Some((li + 1).min(ids.len() - 1)) } else if up { Some(li.saturating_sub(1)) } else { None };
            if let Some(n) = next {
                ui.memory_mut(|m| m.request_focus(ids[n]));
                st.focus_scroll = Some(n);
            }
            if del && !ro {
                if let Line::Item(ci, i) = lines[li] {
                    acts.push(Act::Delete(ci, i));
                }
            }
        }
    }
    st.items = items;
    st.rename = rename;

    // ---- Aktion ausführen (höchstens eine je Bild)
    if let Some(a) = acts.into_iter().next() {
        run(w, &mut st, sh, &ctx, a, len);
    }
    w.side.navigator = st;
}

/// Der gezogene Eintrag für `ziehen`.
fn nav_drag(d: &Doc, heads: &[(usize, u8)], it: &Item, len: usize) -> super::super::ziehen::NavDrag {
    use super::super::ziehen::{DKind, NavDrag};
    let (kind, text) = match &it.kind {
        Kind::Heading(b) => {
            let h = heads.iter().position(|x| x.0 == *b).unwrap_or(0);
            let t = d.para(Pos::body(*b, 0)).map(|p| clip(&p.text(), 80)).filter(|t| !t.is_empty()).unwrap_or_else(|| it.label.clone());
            (DKind::Heading(*b, chapter_end(heads, h, true, len)), t)
        }
        Kind::Table(s, b) => (DKind::Table(*s, *b), it.label.clone()),
        Kind::Frame(_) => (DKind::Frame, it.label.clone()),
        Kind::Page(_) => (DKind::Page, it.label.clone()),
        Kind::Bookmark(n) => (DKind::Bookmark(n.clone()), it.label.clone()),
        Kind::Section(_) => (DKind::Section, it.label.clone()),
        Kind::Link => (DKind::Link(d.para(it.pos).map(|p| p.attr_at(it.pos.o + 1).link.clone()).unwrap_or_default()), it.label.clone()),
        Kind::Field | Kind::Ref => (DKind::Field, it.label.clone()),
        Kind::Index(_) => (DKind::Index, it.label.clone()),
        Kind::Comment(_) => (DKind::Comment, it.label.clone()),
        Kind::Note(id) => (DKind::Note(*id), it.label.clone()),
    };
    NavDrag { text, kind, pos: it.pos, end: it.end }
}

/// Liegt `p` im Bereich `a..=z` (gleiche Story)?
fn in_range(p: Pos, a: Pos, z: Pos) -> bool {
    p.s == a.s && a.s == z.s && (p.b, p.o) >= (a.b, a.o) && (p.b, p.o) <= (z.b, z.o)
}

/// Einträge, auf denen die Schreibmarke steht: je Kategorie höchstens einer (der innerste bzw. genaueste).
fn track_items(w: &Writer, st: &State) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let cur = w.cur;
    for (ci, list) in st.items.iter().enumerate() {
        let found: Option<usize> = match ci {
            C_TABLE => {
                // innerste Tabelle um die Schreibmarke
                let mut s = cur.s;
                let mut tbl = None;
                for _ in 0..16 {
                    match w.d.owner(s) {
                        Owner::Cell { story, b, .. } => {
                            tbl = Some((story, b));
                            break;
                        }
                        Owner::Frame(id) => match frames::frame_pos(&w.d, id) {
                            Some(p) => s = p.s,
                            None => break,
                        },
                        _ => break,
                    }
                }
                tbl.and_then(|(s, b)| list.iter().position(|it| matches!(it.kind, Kind::Table(ts, tb) if ts == s && tb == b)))
            }
            C_MARK | C_LINK | C_SECTION | C_INDEX => {
                // bei mehreren der Eintrag mit dem spätesten Anfang (innerster)
                list.iter().enumerate().filter(|(_, it)| in_range(cur, it.pos, it.end)).max_by_key(|(_, it)| (it.pos.b, it.pos.o)).map(|(i, _)| i)
            }
            C_COMMENT => w.cur_comment().and_then(|id| list.iter().position(|it| matches!(it.kind, Kind::Comment(c) if c == id))),
            C_FOOT | C_END => w.cur_note().and_then(|id| list.iter().position(|it| matches!(it.kind, Kind::Note(n) if n == id))),
            C_FIELD | C_REF => w.inline_near().and_then(|(p, inl)| matches!(inl, Inline::Field(_)).then_some(p)).and_then(|p| list.iter().position(|it| it.pos == p)),
            _ => None,
        };
        if let Some(i) = found {
            out.push((ci, i));
        }
    }
    out
}

/// Kategorie einer Zeile.
fn line_ci(l: &Line) -> &usize {
    match l {
        Line::Cat(ci, _) | Line::Item(ci, _) => ci,
    }
}

/// Springt zu einem Eintrag.
fn go(w: &mut Writer, it: &Item) {
    match &it.kind {
        Kind::Frame(id) => {
            w.select_frame(*id);
            w.reveal = true;
        }
        Kind::Page(i) => w.goto_page = Some(*i),
        _ => w.goto(it.pos),
    }
}

/// Führt eine Aktion aus.
fn run(w: &mut Writer, st: &mut State, sh: &mut Shared, ctx: &egui::Context, a: Act, len: usize) {
    let now = sh.now;
    let item = |st: &State, ci: usize, i: usize| st.items.get(ci).and_then(|v| v.get(i)).cloned();
    let ro = w.read_only();
    match a {
        Act::Page(n) => w.goto_page = Some(n),
        Act::Doc(n) => sh.reqs.push(crate::app::Req::SwitchDoc(n)),
        Act::Fold(h) => {
            if let Some(b) = st.heads.get(h).map(|x| x.0) {
                if !st.closed_chap.remove(&b) {
                    st.closed_chap.insert(b);
                }
            }
        }
        Act::FoldAll(close) => {
            st.closed_chap.clear();
            if close {
                for h in 0..st.heads.len() {
                    if st.heads.get(h + 1).is_some_and(|n| n.1 > st.heads[h].1) {
                        st.closed_chap.insert(st.heads[h].0);
                    }
                }
            }
        }
        Act::Go(ci, i) => {
            if let Some(it) = item(st, ci, i) {
                go(w, &it);
            }
        }
        Act::Select(ci, i) => {
            let Some(it) = item(st, ci, i) else { return };
            match &it.kind {
                Kind::Heading(b) => {
                    let Some(h) = st.heads.iter().position(|h| h.0 == *b) else { return };
                    let e = chapter_end(&st.heads, h, true, len);
                    let z = if e < len { Pos::body(e, 0) } else { w.d.end(BODY) };
                    w.select(Pos::body(*b, 0), z);
                    w.reveal = true;
                }
                Kind::Table(s, b) => {
                    if let Some((r, co)) = w.d.table(*s, *b).map(|t| (t.nrows(), t.ncols())) {
                        w.select_cells(*s, *b, 0, 0, r.saturating_sub(1), co.saturating_sub(1));
                        w.reveal = true;
                    }
                }
                Kind::Frame(_) | Kind::Page(_) => go(w, &it),
                _ => {
                    if it.pos != it.end && it.pos.s == it.end.s {
                        w.select(it.pos, it.end);
                    } else {
                        w.goto(it.pos);
                    }
                    w.reveal = true;
                }
            }
        }
        Act::Rename(ci, i) => {
            if let (false, Some(it)) = (ro, item(st, ci, i)) {
                let cur = match &it.kind {
                    Kind::Frame(id) => w.d.frames.get(id).map(|f| f.name.clone()).unwrap_or_default(),
                    Kind::Table(s, b) => w.d.table(*s, *b).map(|t| t.p.name.clone()).unwrap_or_default(),
                    Kind::Index(id) => w.d.sections.get(id).and_then(|x| x.index.as_ref()).map(|d| d.title.clone()).unwrap_or_default(),
                    _ => it.label.clone(),
                };
                st.rename = Some((ci, i, cur));
                st.rename_focus = true;
            }
        }
        Act::RenameDone(ci, i, text) => {
            st.rename = None;
            let new = text.trim().to_string();
            let Some(it) = item(st, ci, i) else { return };
            if new.is_empty() || ro {
                return;
            }
            match it.kind {
                Kind::Frame(id) => {
                    w.apply(now, |d| {
                        if let Some(f) = d.frames.get_mut(&id) {
                            f.name = new.clone();
                        }
                    });
                }
                Kind::Bookmark(old) => {
                    if notes::bookmark_locked(&w.d, &old) {
                        sh.toast("Die Textmarke ist durch ein Kennwort geschützt (Einfügen ▸ Textmarke).");
                    } else if new != old && !w.apply(now, |d| notes::rename_bookmark(d, &old, &new)) {
                        sh.toast("Der Name ist ungültig oder schon vergeben.");
                    }
                }
                Kind::Table(s, b) => {
                    let taken = (0..w.d.stories.len() + 1).count() > 0 && w.d.stories.values().flat_map(|st| st.blocks.iter()).any(|bl| matches!(bl, Block::Table(t) if t.p.name == new));
                    let same = w.d.table(s, b).is_some_and(|t| t.p.name == new);
                    if taken && !same {
                        sh.toast("Diesen Tabellennamen gibt es schon.");
                    } else {
                        w.apply(now, |d| {
                            if let Some(t) = d.table_mut(s, b) {
                                t.p.name = new.clone();
                            }
                        });
                    }
                }
                Kind::Index(id) => {
                    w.apply(now, |d| {
                        if let Some(def) = d.sections.get_mut(&id).and_then(|x| x.index.as_mut()) {
                            def.title = new.clone();
                        }
                    });
                }
                Kind::Section(id) => {
                    if w.d.sections.iter().any(|(k, s)| *k != id && s.name == new) {
                        sh.toast("Diesen Namen gibt es schon.");
                    } else {
                        w.apply(now, |d| {
                            if let Some(s) = d.sections.get_mut(&id) {
                                s.name = new.clone();
                            }
                        });
                    }
                }
                _ => {}
            }
        }
        Act::Delete(ci, i) => {
            if ro {
                return;
            }
            let Some(it) = item(st, ci, i) else { return };
            let at = Pos::new(it.pos.s, it.pos.b, it.pos.o + 1);
            let after: Option<Pos> = match it.kind {
                Kind::Heading(b) => {
                    let plen = w.d.para(Pos::body(b, 0)).map_or(0, |p| p.len());
                    Some(w.apply(now, |d| {
                        if b + 1 < d.body().blocks.len() {
                            edit::delete(d, Pos::body(b, 0), Pos::body(b + 1, 0))
                        } else {
                            let p = edit::delete(d, Pos::body(b, 0), Pos::body(b, plen));
                            edit::set_para_style(d, Pos::body(b, 0), Pos::body(b, 0), "Textkörper");
                            p
                        }
                    }))
                }
                Kind::Table(s, b) => Some(w.apply(now, |d| table::delete_table(d, s, b))),
                Kind::Frame(id) => {
                    w.frame = None;
                    w.apply(now, |d| frames::remove_frame(d, id))
                }
                Kind::Bookmark(n) => {
                    if notes::bookmark_locked(&w.d, &n) {
                        sh.toast("Die Textmarke ist durch ein Kennwort geschützt (Einfügen ▸ Textmarke).");
                    } else {
                        w.apply(now, |d| notes::remove_bookmark(d, &n));
                    }
                    None
                }
                Kind::Section(id) => {
                    w.apply(now, |d| notes::remove_section(d, id));
                    None
                }
                Kind::Index(id) => {
                    w.apply(now, |d| index::remove_index(d, id, false));
                    None
                }
                Kind::Link => {
                    w.apply(now, |d| edit::set_link(d, it.pos, it.end, ""));
                    None
                }
                Kind::Field | Kind::Ref => Some(w.apply(now, |d| edit::delete(d, it.pos, at))),
                Kind::Comment(id) => {
                    w.apply(now, |d| notes::delete_comment(d, id));
                    None
                }
                Kind::Note(id) => w.apply(now, |d| notes::remove_note(d, id)),
                Kind::Page(_) => None,
            };
            if let Some(p) = after {
                w.set_cur(p, false);
            }
        }
        Act::DeleteChapter(h) => {
            if ro || h >= st.heads.len() {
                return;
            }
            let b = st.heads[h].0;
            let e = chapter_end(&st.heads, h, true, len);
            let p = w.apply(now, |d| {
                if e < d.body().blocks.len() {
                    edit::delete(d, Pos::body(b, 0), Pos::body(e, 0))
                } else {
                    let end = d.end(BODY);
                    let p = edit::delete(d, Pos::body(b, 0), end);
                    edit::set_para_style(d, Pos::body(b, 0), Pos::body(b, 0), "Textkörper");
                    p
                }
            });
            w.set_cur(p, false);
        }
        Act::Move(h, dir) => {
            if ro || h >= st.heads.len() {
                return;
            }
            let b = st.heads[h].0;
            if lists::move_chapter(&mut w.d.clone(), b, dir, true).is_none() {
                sh.toast("Weiter geht es nicht: Es gibt kein Nachbarkapitel gleicher Ebene.");
                return;
            }
            if let Some(nb) = w.apply(now, |d| lists::move_chapter(d, b, dir, true)) {
                w.set_cur(Pos::body(nb, 0), false);
                w.reveal = true;
            }
        }
        Act::Shift(h, delta) => {
            if ro || h >= st.heads.len() {
                return;
            }
            let b = st.heads[h].0;
            let e = chapter_end(&st.heads, h, true, len).max(b + 1);
            w.apply(now, |d| lists::shift_outline(d, Pos::body(b, 0), Pos::body(e - 1, 0), delta));
        }
        Act::Drop(h, at) => {
            if ro || h >= st.heads.len() {
                return;
            }
            let b = st.heads[h].0;
            let e = chapter_end(&st.heads, h, true, len);
            if let Some(nb) = w.apply(now, |d| move_range(d, b, e, at)) {
                w.set_cur(Pos::body(nb, 0), false);
                w.reveal = true;
            }
        }
        Act::Update(ci, i) => {
            if let Some(it) = item(st, ci, i) {
                w.goto(it.pos);
                w.run(Cmd::UpdateIndex, sh, ctx);
            }
        }
        Act::Edit(ci, i) => {
            if let Some(it) = item(st, ci, i) {
                w.goto(it.pos);
                w.run(Cmd::Index, sh, ctx);
            }
        }
        Act::Props(ci, i) => {
            if let Some(it) = item(st, ci, i) {
                go(w, &it);
                w.run(Cmd::FrameProps, sh, ctx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Deck, Writer};
    use super::*;
    use crate::app::App;
    use crate::settings::{Settings, Theme};
    use crate::softraster::SoftPainter;
    use egui::{Color32, Pos2, Vec2};
    use owndraw_core::ownwrite::{Para, Story};

    fn doc_of(spec: &[(&str, &str)]) -> Doc {
        let mut d = Doc::new();
        *d.story_mut(BODY) = Story::from_paras(spec.iter().map(|(s, t)| Para::with_text(s, t)).collect());
        d
    }

    #[test]
    fn kapitelende_mit_und_ohne_unterkapitel() {
        let heads = [(0, 1), (2, 2), (4, 2), (6, 1)];
        assert_eq!(chapter_end(&heads, 0, true, 9), 6);
        assert_eq!(chapter_end(&heads, 0, false, 9), 2);
        assert_eq!(chapter_end(&heads, 3, true, 9), 9);
        assert_eq!(chapter_end(&heads, 1, true, 9), 4);
    }

    #[test]
    fn bloecke_verschieben() {
        let mut d = doc_of(&[("Überschrift 1", "A"), ("Textkörper", "a"), ("Überschrift 1", "B"), ("Textkörper", "b"), ("Überschrift 1", "C")]);
        let texts = |d: &Doc| d.body().blocks.iter().filter_map(|b| b.as_para()).map(|p| p.text()).collect::<Vec<_>>().join("");
        // Kapitel A (0..2) hinter B (vor Block 4)
        assert_eq!(move_range(&mut d, 0, 2, 4), Some(2));
        assert_eq!(texts(&d), "BbAaC");
        // Ziel innerhalb des Kapitels ändert nichts
        assert_eq!(move_range(&mut d, 2, 4, 3), None);
        assert_eq!(move_range(&mut d, 2, 4, 4), None);
        // nach vorn
        assert_eq!(move_range(&mut d, 4, 5, 0), Some(0));
        assert_eq!(texts(&d), "CBbAa");
    }

    #[test]
    fn text_kuerzen() {
        assert_eq!(clip("  kurz  ", 10), "kurz");
        assert_eq!(clip("abcdefghij", 4), "abcd…");
        assert_eq!(clip("a\u{2028}b", 10), "a b");
    }

    #[test]
    fn liste_aus_beispieldokument() {
        let mut w = Writer::open(super::super::super::demo::sample(true), None);
        let mut st = State::default();
        build(&mut w, &mut st);
        assert_eq!(st.items.len(), CATS.len());
        assert!(!st.items[C_HEAD].is_empty());
        assert_eq!(st.items[C_HEAD].len(), st.heads.len());
        assert!(!st.items[C_PAGE].is_empty());
        assert!(!st.items[C_LINK].is_empty());
    }

    /// Rendert Navigator und Galerie in PNG-Dateien (Sichtprüfung): `cargo test -p owndraw --lib sidebar::navigator -- --ignored`.
    #[test]
    #[ignore]
    fn seitenleiste_bild() {
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        let base = tempfile::tempdir().unwrap();
        for (name, dark, deck) in [("navigator", false, Deck::Navigator), ("navigator_dunkel", true, Deck::Navigator), ("galerie", false, Deck::Gallery), ("galerie_dunkel", true, Deck::Gallery)] {
            let mut settings = Settings::default();
            settings.theme = if dark { Theme::Dark } else { Theme::Light };
            let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(base.path().to_path_buf())), settings, None);
            let mut w = Writer::open(super::super::super::demo::sample(true), None);
            w.view.sidebar = true;
            w.view.deck = deck;
            w.set_cur(Pos::new(BODY, 5, 3), false);
            let ctx = egui::Context::default();
            let size = Vec2::new(1280.0, 800.0);
            let mut sp = SoftPainter::new();
            let mut t = 0.0;
            for _ in 0..6 {
                t += 0.05;
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), focused: true, ..Default::default() };
                let out = ctx.run_ui(raw, |ui| {
                    crate::style::apply(ui.ctx(), &app.sh.settings);
                    app.sh.now = t;
                    w.ui(ui, &mut app.sh);
                });
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                let mut d = out.textures_delta;
                let bg = if dark { Color32::from_rgb(20, 20, 24) } else { Color32::from_rgb(240, 240, 244) };
                sp.paint(size.x as usize, size.y as usize, bg, &prims, 1.0, &mut d);
            }
            let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
            image::RgbaImage::from_raw(size.x as u32, size.y as u32, flat).unwrap().save(format!("{dir}/sb_{name}.png")).unwrap();
        }
    }
}
