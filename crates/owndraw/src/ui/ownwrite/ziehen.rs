//! Ziehen aus Seitenleisten in den Text: Einträge des Navigators (als Hyperlink, als Verweis oder als Kopie) und
//! Felder der Datenquelle (als Seriendruckfeld). Die Seitenleiste startet das Ziehen (`Writer::cu.drag`), das Loslassen
//! über dem Dokument fügt an der Trefferstelle ein.

use super::Writer;
use crate::app::Shared;
use egui::{Align2, Color32, CornerRadius, FontId, Id, LayerId, Order, Rect};
use owndraw_core::ownwrite::edit::{self, Fragment};
use owndraw_core::ownwrite::{Attr, Doc, Field, Inline, Pos, RefShow, RefTarget, BODY};

/// Was gezogen wird.
#[derive(Clone, Debug)]
pub enum Payload {
    /// Feld der Datenquelle.
    Merge(String),
    Nav(NavDrag),
}

/// Art des gezogenen Navigator-Eintrags (nur, was fürs Einfügen nötig ist).
#[derive(Clone, Debug, PartialEq)]
pub enum DKind {
    /// Überschrift (Blockindex) und Ende des Kapitels (exklusiv).
    Heading(usize, usize),
    Bookmark(String),
    Section,
    Index,
    Table(u32, usize),
    Frame,
    Page,
    Comment,
    Note(u32),
    Link(String),
    Field,
}

/// Ein Eintrag des Navigators beim Ziehen.
#[derive(Clone, Debug)]
pub struct NavDrag {
    /// Text, der eingefügt wird (bei Überschriften ohne Nummer).
    pub text: String,
    pub kind: DKind,
    pub pos: Pos,
    pub end: Pos,
}

/// Was beim Loslassen geschieht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Link,
    Ref,
    Copy,
}

impl Mode {
    pub const ALL: [(u8, &'static str); 3] = [(0, "Als Hyperlink"), (1, "Als Verweis"), (2, "Als Kopie")];

    pub fn from_index(n: u8) -> Mode {
        match n {
            1 => Mode::Ref,
            2 => Mode::Copy,
            _ => Mode::Link,
        }
    }
}

/// Laufendes Ziehen.
#[derive(Clone, Debug)]
pub struct DragJob {
    pub payload: Payload,
    pub mode: Mode,
    /// Beschriftung am Zeiger.
    pub label: String,
}

/// Kennung des Absatzes an `pos` (vergibt bei Bedarf eine).
fn para_id(d: &mut Doc, pos: Pos) -> Option<u32> {
    let have = d.para(pos)?.id;
    if have != 0 {
        return Some(have);
    }
    let id = d.id();
    d.para_mut(pos)?.id = id;
    Some(id)
}

/// Ziel eines Dokument-Links zum Eintrag („#Textmarke“, „#p<Kennung>“) oder die Adresse eines Hyperlinks.
pub fn link_for(d: &mut Doc, nd: &NavDrag) -> Option<String> {
    match &nd.kind {
        DKind::Bookmark(n) => Some(format!("#{n}")),
        DKind::Link(u) => Some(u.clone()),
        DKind::Heading(b, _) => para_id(d, Pos::body(*b, 0)).map(|id| format!("#p{id}")),
        DKind::Section | DKind::Index | DKind::Comment | DKind::Field => para_id(d, Pos::new(nd.pos.s, nd.pos.b, 0)).map(|id| format!("#p{id}")),
        _ => None,
    }
}

/// Ziel eines Querverweises zum Eintrag.
pub fn ref_for(d: &mut Doc, nd: &NavDrag) -> Option<RefTarget> {
    match &nd.kind {
        DKind::Bookmark(n) => Some(RefTarget::Bookmark(n.clone())),
        DKind::Note(id) => Some(RefTarget::Note(*id)),
        DKind::Heading(b, _) => para_id(d, Pos::body(*b, 0)).map(RefTarget::Para),
        _ => None,
    }
}

/// Inhalt des Eintrags als Ausschnitt (Kapitel, Tabelle, Bereich, Textmarke …).
pub fn copy_for(d: &Doc, nd: &NavDrag) -> Option<Fragment> {
    match &nd.kind {
        DKind::Heading(b, e) => {
            let len = d.body().blocks.len();
            let z = if *e < len { Pos::body(*e, 0) } else { d.end(BODY) };
            Some(edit::copy(d, Pos::body(*b, 0), z))
        }
        DKind::Table(s, b) => {
            let n = d.story(*s).blocks.len();
            let z = if b + 1 < n { Pos::new(*s, b + 1, 0) } else { d.end(*s) };
            Some(edit::copy(d, Pos::new(*s, *b, 0), z))
        }
        DKind::Frame | DKind::Page => None,
        _ if nd.pos != nd.end && nd.pos.s == nd.end.s => Some(edit::copy(d, nd.pos, nd.end)),
        _ => None,
    }
}

/// Textattribute für eingefügten Text an `at` (ohne Verknüpfungen, Kommentare und Änderungen).
fn plain_attr(d: &Doc, at: Pos) -> Attr {
    let mut a = edit::attr_at(d, at);
    a.link.clear();
    a.inl = None;
    a
}

/// Fügt den Eintrag in der gewählten Art bei `at` ein. Liefert die Position dahinter oder den Grund, warum es nicht geht.
pub fn insert(d: &mut Doc, at: Pos, nd: &NavDrag, mode: Mode) -> Result<Pos, String> {
    match mode {
        Mode::Link => {
            let Some(url) = link_for(d, nd) else {
                return Err("Als Hyperlink gehen Überschriften, Textmarken, Bereiche, Verzeichnisse, Kommentare, Felder und andere Hyperlinks. Wähle „Als Kopie“ oder „Als Verweis“.".into());
            };
            let text = if nd.text.trim().is_empty() { url.clone() } else { nd.text.trim().to_string() };
            let a = plain_attr(d, at);
            let p = edit::insert_text(d, at, &text, &a);
            edit::set_link(d, at, p, &url);
            Ok(p)
        }
        Mode::Ref => {
            let Some(target) = ref_for(d, nd) else {
                return Err("Als Verweis gehen Überschriften, Textmarken und Noten. Wähle „Als Hyperlink“ oder „Als Kopie“.".into());
            };
            let a = plain_attr(d, at);
            Ok(edit::insert_inline(d, at, Inline::Field(Field::Ref { target, show: RefShow::Text }), &a))
        }
        Mode::Copy => match copy_for(d, nd) {
            Some(f) => Ok(edit::insert_fragment(d, at, &f)),
            None => Err("Diesen Eintrag kann man nicht kopieren. Wähle „Als Hyperlink“ oder „Als Verweis“.".into()),
        },
    }
}

/// Zeichnet das Ziehen und führt es beim Loslassen über dem Dokument aus (einmal je Bild am Ende aufrufen).
pub fn finish(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
    let Some(job) = w.cu.drag.clone() else { return };
    let (pos, down, esc) = ctx.input(|i| (i.pointer.latest_pos(), i.pointer.any_down(), i.key_pressed(egui::Key::Escape)));
    if esc {
        w.cu.drag = None;
        return;
    }
    if down {
        if let Some(p) = pos {
            let pal = crate::style::pal();
            let over = w.geo.view.contains(p);
            let lp = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("w-drag-label")));
            let text = format!("{} · {}", job.label, if over { match job.payload { Payload::Merge(_) => "als Feld einfügen", Payload::Nav(_) => match job.mode { Mode::Link => "als Hyperlink einfügen", Mode::Ref => "als Verweis einfügen", Mode::Copy => "als Kopie einfügen" } } } else { "in den Text ziehen" });
            let g = lp.layout_no_wrap(text, FontId::proportional(crate::style::fs::SMALL), Color32::WHITE);
            let r = Rect::from_min_size(p + egui::vec2(12.0, 8.0), g.size() + egui::vec2(14.0, 8.0));
            lp.rect_filled(r, CornerRadius::same(6), crate::style::c(if over { pal.accent } else { pal.dim }));
            lp.galley(r.min + egui::vec2(7.0, 4.0), g, Color32::WHITE);
            let _ = Align2::LEFT_TOP;
            // Einfügemarke an der Trefferstelle
            if over {
                if let Some(at) = hit_pos(w, p) {
                    if let Some(c) = w.lay().caret(at) {
                        if let Some(pr) = w.geo.pages.get(c.page) {
                            let x = pr.min.x + c.x * w.geo.k;
                            let y = pr.min.y + c.y * w.geo.k;
                            lp.line_segment([egui::pos2(x, y), egui::pos2(x, y + c.h * w.geo.k)], egui::Stroke::new(2.0, crate::style::c(pal.accent)));
                        }
                    }
                }
            }
        }
        ctx.request_repaint();
        return;
    }
    w.cu.drag = None;
    let Some(p) = pos else { return };
    if !w.geo.view.contains(p) || w.read_only() {
        return;
    }
    let Some(at) = hit_pos(w, p) else { return };
    let now = sh.now;
    match job.payload {
        Payload::Merge(name) => {
            w.set_cur(at, false);
            w.insert_field(Field::Merge { name }, now);
        }
        Payload::Nav(nd) => {
            let mut err = None;
            let q = {
                let mode = job.mode;
                let mut res = None;
                w.apply(now, |d| {
                    match insert(d, at, &nd, mode) {
                        Ok(p) => res = Some(p),
                        Err(e) => err = Some(e),
                    }
                    res.unwrap_or(at)
                });
                res
            };
            if let Some(e) = err {
                sh.toast_for(&e, 5.0);
            } else if let Some(q) = q {
                w.set_cur(q, false);
            }
        }
    }
    w.refocus = true;
}

/// Textstelle unter einem Bildschirmpunkt.
fn hit_pos(w: &mut Writer, p: egui::Pos2) -> Option<Pos> {
    if w.geo.pages.is_empty() {
        return None;
    }
    let (pg, x, y) = w.geo.to_page(p);
    w.layout().hit(pg, x, y).map(|h| h.pos)
}

#[cfg(test)]
mod tests {
    use super::*;
    use owndraw_core::ownwrite::lists;

    fn doc() -> Doc {
        Writer::open(super::super::demo::sample(true), None).d
    }

    fn first_heading(d: &Doc) -> NavDrag {
        let hs = lists::headings(d);
        let (b, _, t) = hs[0].clone();
        let e = hs.get(1).map_or(d.body().blocks.len(), |h| h.0);
        NavDrag { text: t, kind: DKind::Heading(b, e), pos: Pos::body(b, 0), end: Pos::body(b, 0) }
    }

    #[test]
    fn ueberschrift_als_hyperlink_mit_zielkennung() {
        let mut d = doc();
        let nd = first_heading(&d);
        let at = d.end(BODY);
        let q = insert(&mut d, at, &nd, Mode::Link).unwrap();
        assert!(q.o > at.o);
        // der Link löst auf die Überschrift auf
        let b = if let DKind::Heading(b, _) = nd.kind { b } else { unreachable!() };
        let id = d.para(Pos::body(b, 0)).unwrap().id;
        assert_ne!(id, 0);
        let link = edit::attr_at(&d, Pos::new(at.s, at.b, at.o + 1)).link;
        assert_eq!(link, format!("#p{id}"));
        assert_eq!(owndraw_core::ownwrite::notes::resolve_link(&d, &link), Some(Pos::body(b, 0)));
    }

    #[test]
    fn ueberschrift_als_verweis_und_kopie() {
        let mut d = doc();
        let nd = first_heading(&d);
        let at = d.end(BODY);
        let n0 = d.body().blocks.len();
        insert(&mut d, at, &nd, Mode::Ref).unwrap();
        let has = fields_ref_count(&d);
        assert!(has >= 1);
        let at2 = d.end(BODY);
        insert(&mut d, at2, &nd, Mode::Copy).unwrap();
        assert!(d.body().blocks.len() > n0);
        // beschädigt nichts
        let mut d2 = d.clone();
        d2.repair();
        assert_eq!(d2.to_json(), d.to_json());
    }

    fn fields_ref_count(d: &Doc) -> usize {
        owndraw_core::ownwrite::fields::fields_in_order(d).iter().filter(|(_, f)| matches!(f, Field::Ref { .. })).count()
    }

    #[test]
    fn nicht_unterstuetzte_arten_melden_den_grund() {
        let mut d = doc();
        let nd = NavDrag { text: "Seite 1".into(), kind: DKind::Page, pos: Pos::default(), end: Pos::default() };
        let at = d.end(BODY);
        assert!(insert(&mut d, at, &nd, Mode::Link).is_err());
        assert!(insert(&mut d, at, &nd, Mode::Ref).is_err());
        assert!(insert(&mut d, at, &nd, Mode::Copy).is_err());
        let bm = NavDrag { text: "m".into(), kind: DKind::Bookmark("m".into()), pos: at, end: at };
        // Textmarke: Link und Verweis gehen, Kopie einer leeren Marke nicht
        assert!(insert(&mut d, at, &bm, Mode::Link).is_ok());
        let at = d.end(BODY);
        assert!(insert(&mut d, at, &bm, Mode::Ref).is_ok());
        let at = d.end(BODY);
        assert!(insert(&mut d, at, &bm, Mode::Copy).is_err());
    }

    #[test]
    fn modus_aus_nummer() {
        assert_eq!(Mode::from_index(0), Mode::Link);
        assert_eq!(Mode::from_index(1), Mode::Ref);
        assert_eq!(Mode::from_index(2), Mode::Copy);
        assert_eq!(Mode::from_index(77), Mode::Link);
    }
}
