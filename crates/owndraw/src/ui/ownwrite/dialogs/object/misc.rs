//! Kleine Dialoge: Name und Beschreibung, Beschriftung, Galerie („Aus Galerie“) und Steuerelement-Eigenschaften.

use super::dw;
use crate::app::Shared;
use crate::style::{c, fs, pal};
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use egui::{pos2, vec2, Pos2, Sense, Stroke, StrokeKind};
use owndraw_core::tiny_skia::PathSegment;
use owndraw_core::ownwrite::numbering::format_num;
use owndraw_core::ownwrite::{frames, notes, objects, BtnAction, Control, ControlKind, Doc, Field, FrameKind, Inline, NumKind, Pos, SeqDecl, ShapeKind};

// ------------------------------------------------------------------------------------------------ Name und Beschreibung

/// „Name und Beschreibung“ eines Objekts.
pub struct NameDlg {
    id: u32,
    name: String,
    alt: String,
    desc: String,
    taken: Vec<String>,
}

impl NameDlg {
    /// Öffnet mit den Werten des Rahmens `id`.
    pub fn new(w: &Writer, id: u32) -> Self {
        let f = w.d.frames.get(&id).cloned().unwrap_or_default();
        let taken = w.d.frames.iter().filter(|(k, _)| **k != id).map(|(_, x)| x.name.clone()).filter(|n| !n.is_empty()).collect();
        NameDlg { id, name: f.name, alt: f.alt, desc: f.title, taken }
    }
}

impl Dialog for NameDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let n = self.name.trim().to_string();
        let taken = !n.is_empty() && self.taken.contains(&n);
        let r = wd::Dlg::new("w-frame-name", "Name und Beschreibung").width(dw(ctx, 500.0)).ok_enabled(!taken).enter_ok(false).show(ctx, |ui| {
            wd::group(ui, "Objekt", |ui| {
                wd::row(ui, "Name", |ui| {
                    wd::text(ui, &mut self.name, "z. B. Logo");
                });
                if taken {
                    ui.label(egui::RichText::new("Diesen Namen trägt schon ein anderes Objekt.").size(fs::SMALL).color(c(pal().danger_text)));
                }
                wd::row(ui, "Alternativtext", |ui| {
                    wd::text(ui, &mut self.alt, "für Screenreader");
                });
                wd::row(ui, "Beschreibung", |ui| {
                    wd::text_multi(ui, &mut self.desc, "", 4);
                });
            });
            wd::hint(ui, "Der Alternativtext ersetzt das Objekt für Menschen, die es nicht sehen können.");
        });
        match r {
            Done::Ok => {
                let (id, alt, desc) = (self.id, self.alt.trim().to_string(), self.desc.trim().to_string());
                w.apply(sh.now, |d| {
                    if let Some(f) = d.frames.get_mut(&id) {
                        f.name = n;
                        f.alt = alt;
                        f.title = desc;
                    }
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Beschriftung

enum Target {
    Frame(u32),
    Table(u32, usize),
}

/// Trenner zwischen Nummer und Text.
const SEPS: [(usize, &str, &str); 4] = [(0, ": ", "Doppelpunkt"), (1, " – ", "Gedankenstrich"), (2, ". ", "Punkt"), (3, " ", "Leerzeichen")];

/// Ersetzt den Trenner „: “ hinter der Nummer; liefert die verschobene Textposition.
fn fix_sep(d: &mut Doc, p: Pos, sep: &str) -> Pos {
    if sep == ": " {
        return p;
    }
    let Some(para) = d.para_mut(p) else { return p };
    for r in &mut para.runs {
        if r.a.inl.is_none() && r.t.starts_with(": ") {
            r.t = format!("{sep}{}", &r.t[2..]);
            return Pos::new(p.s, p.b, p.o + sep.chars().count() - 2);
        }
    }
    p
}

/// Zählarten der Beschriftung.
pub const CAP_NUMS: [(NumKind, &str); 5] = [(NumKind::Arabic, "1, 2, 3"), (NumKind::AlphaLower, "a, b, c"), (NumKind::AlphaUpper, "A, B, C"), (NumKind::RomanLower, "i, ii, iii"), (NumKind::RomanUpper, "I, II, III")];

/// Nummerierung einer Kategorie im Dokument (Zählart, Kapitelebene, Trenner).
pub fn seq_decl(d: &Doc, cat: &str) -> SeqDecl {
    let k = cat.trim().to_lowercase();
    d.set.seq.iter().find(|x| x.cat.trim().to_lowercase() == k).cloned().unwrap_or_else(|| SeqDecl { cat: cat.trim().to_string(), ..SeqDecl::default() })
}

/// Speichert die Nummerierung einer Kategorie (Standardwerte ohne Eintrag).
pub fn set_seq_decl(d: &mut Doc, decl: SeqDecl) {
    let k = decl.cat.trim().to_lowercase();
    d.set.seq.retain(|x| x.cat.trim().to_lowercase() != k);
    let plain = decl.chapter == 0 && matches!(decl.num, NumKind::Arabic);
    if !plain && !k.is_empty() {
        d.set.seq.push(decl);
    }
}

/// „Beschriftung“ für ein Objekt oder eine Tabelle.
pub struct CaptionDlg {
    target: Target,
    text: String,
    cat: String,
    sep: usize,
    above: bool,
    decl: SeqDecl,
    decl_cat: String,
    cats: Vec<String>,
    counts: Vec<(String, usize)>,
}

impl CaptionDlg {
    /// Öffnet für das ausgewählte Objekt, sonst für die Tabelle an der Schreibmarke.
    pub fn new(w: &mut Writer) -> Option<Self> {
        let (target, cat, above) = if let Some(id) = w.sel_frame() {
            let cat = match w.d.frames.get(&id).map(|f| &f.kind) {
                Some(FrameKind::Shape { .. }) | Some(FrameKind::Drawing { .. }) => "Zeichnung",
                _ => "Abbildung",
            };
            (Target::Frame(id), cat, false)
        } else if let Some((s, b, ..)) = w.table_ctx() {
            (Target::Table(s, b), "Tabelle", true)
        } else {
            return None;
        };
        let mut counts: Vec<(String, usize)> = Vec::new();
        for (_, i) in notes::inlines_in_order(&w.d) {
            if let Inline::Field(Field::Seq { cat }) = i {
                match counts.iter_mut().find(|(k, _)| *k == cat) {
                    Some(e) => e.1 += 1,
                    None => counts.push((cat, 1)),
                }
            }
        }
        let mut cats: Vec<String> = ["Abbildung", "Tabelle", "Text", "Zeichnung"].iter().map(|s| s.to_string()).collect();
        for (k, _) in &counts {
            if !cats.contains(k) {
                cats.push(k.clone());
            }
        }
        let decl = seq_decl(&w.d, cat);
        Some(CaptionDlg { target, text: String::new(), cat: cat.into(), sep: 0, above, decl, decl_cat: cat.into(), cats, counts })
    }
}

impl Dialog for CaptionDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        // andere Kategorie: deren Nummerierung laden
        if self.cat.trim() != self.decl_cat {
            self.decl_cat = self.cat.trim().to_string();
            self.decl = seq_decl(&w.d, &self.decl_cat);
        }
        let n = self.counts.iter().find(|(k, _)| *k == self.cat.trim()).map_or(0, |e| e.1) + 1;
        let num = {
            let own = format_num(&self.decl.num, n as u32);
            if self.decl.chapter > 0 {
                let chap = vec!["1"; self.decl.chapter as usize].join(".");
                format!("{chap}{}{own}", self.decl.sep)
            } else {
                own
            }
        };
        let r = wd::Dlg::new("w-caption", "Beschriftung").width(dw(ctx, 520.0)).ok_enabled(!self.cat.trim().is_empty()).show(ctx, |ui| {
            wd::group(ui, "Beschriftung", |ui| {
                wd::row(ui, "Text", |ui| {
                    wd::text(ui, &mut self.text, "z. B. Umsatz nach Quartalen");
                });
                wd::row(ui, "Kategorie", |ui| {
                    wd::combo_edit(ui, "w-cap-cat", &mut self.cat, &self.cats, 200.0);
                });
                wd::row(ui, "Nummerierung", |ui| {
                    let mut k = self.decl.num.clone();
                    let items: Vec<(usize, &str)> = CAP_NUMS.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
                    let mut i = CAP_NUMS.iter().position(|(x, _)| *x == k).unwrap_or(0);
                    if wd::combo(ui, "w-cap-num", &mut i, &items) {
                        k = CAP_NUMS[i.min(4)].0.clone();
                        self.decl.num = k;
                    }
                });
                wd::row(ui, "Kapitelnummer bis Ebene", |ui| {
                    let mut l = self.decl.chapter as i32;
                    if wd::int(ui, &mut l, 0..=10).changed() {
                        self.decl.chapter = l.clamp(0, 10) as u8;
                    }
                });
                if self.decl.chapter > 0 {
                    wd::row(ui, "Trenner nach Kapitel", |ui| {
                        wd::text(ui, &mut self.decl.sep, ".");
                    });
                }
                wd::row(ui, "Trenner", |ui| {
                    let items: Vec<(usize, &str)> = SEPS.iter().map(|(i, _, l)| (*i, *l)).collect();
                    wd::combo(ui, "w-cap-sep", &mut self.sep, &items);
                });
                wd::row(ui, "Position", |ui| {
                    wd::seg(ui, &mut self.above, &[(true, "Oberhalb"), (false, "Unterhalb")]);
                });
            });
            wd::group(ui, "Vorschau", |ui| {
                let (rect, p) = wd::preview(ui, vec2(ui.available_width(), 44.0));
                let t = self.text.trim();
                let s = format!("{} {}{}{}", self.cat.trim(), num, if t.is_empty() { "" } else { SEPS[self.sep.min(3)].1 }, t);
                p.text(pos2(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, s, egui::FontId::proportional(fs::BODY), c(pal().text));
            });
            wd::hint(ui, "Die Nummer zählt automatisch weiter. Zählart und Kapitelnummer gelten für alle Beschriftungen dieser Kategorie; mit Kapitelnummer beginnt die Zählung in jedem Kapitel neu (0 = ohne Kapitelnummer).");
        });
        match r {
            Done::Ok => {
                let (cat, text, above) = (self.cat.trim().to_string(), self.text.trim().to_string(), self.above);
                let sep = SEPS[self.sep.min(3)].1;
                let mut decl = self.decl.clone();
                decl.cat = cat.clone();
                if decl.sep.is_empty() {
                    decl.sep = ".".into();
                }
                w.apply(sh.now, |d| set_seq_decl(d, decl));
                let pos = match self.target {
                    Target::Frame(id) => w.apply(sh.now, |d| frames::add_caption(d, id, &cat, &text, above).map(|p| fix_sep(d, p, sep))),
                    Target::Table(s, b) => w.apply(sh.now, |d| frames::add_table_caption(d, s, b, &cat, &text, above).map(|p| fix_sep(d, p, sep))),
                };
                if let Some(p) = pos {
                    w.goto(p);
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Galerie

/// Alle eingebauten Formen mit Namen (für Galerie-Dialog und Seitenleiste), geordnet nach Gruppen.
pub fn gallery_items() -> Vec<(&'static str, Vec<(ShapeKind, &'static str)>)> {
    let all = ShapeKind::ALL;
    let grp = |r: std::ops::Range<usize>| all[r].iter().map(|k| (*k, k.label())).collect::<Vec<_>>();
    let mut v = vec![("Grundformen", grp(0..11)), ("Linien und Pfeile", grp(11..17)), ("Sprechblase und Klammern", grp(17..20))];
    for cat in owndraw_core::ownwrite::shapes::Cat::ALL {
        v.push((cat.label(), owndraw_core::ownwrite::shapes::StdShape::in_cat(cat).map(|s| (ShapeKind::Std(s), s.def().label)).collect()));
    }
    v
}

/// Zeichnet den Umriss einer Form in `rect` (für Vorschaubilder).
pub fn paint_shape(p: &egui::Painter, rect: egui::Rect, kind: ShapeKind, color: egui::Color32) {
    let Some(path) = objects::shape_path(kind, rect.width().max(1.0), rect.height().max(1.0)) else { return };
    let at = |q: owndraw_core::tiny_skia::Point| pos2(rect.left() + q.x, rect.top() + q.y);
    let mut subs: Vec<Vec<Pos2>> = Vec::new();
    let mut cur: Vec<Pos2> = Vec::new();
    let mut last = pos2(0.0, 0.0);
    let flush = |subs: &mut Vec<Vec<Pos2>>, cur: &mut Vec<Pos2>| {
        if cur.len() > 1 {
            subs.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for s in path.segments() {
        match s {
            PathSegment::MoveTo(q) => {
                flush(&mut subs, &mut cur);
                last = at(q);
                cur.push(last);
            }
            PathSegment::LineTo(q) => {
                last = at(q);
                cur.push(last);
            }
            PathSegment::QuadTo(a, b) => {
                let (a, b, p0) = (at(a), at(b), last);
                for i in 1..=10 {
                    let t = i as f32 / 10.0;
                    let u = 1.0 - t;
                    cur.push(pos2(u * u * p0.x + 2.0 * u * t * a.x + t * t * b.x, u * u * p0.y + 2.0 * u * t * a.y + t * t * b.y));
                }
                last = b;
            }
            PathSegment::CubicTo(a, b, d) => {
                let (a, b, d, p0) = (at(a), at(b), at(d), last);
                for i in 1..=14 {
                    let t = i as f32 / 14.0;
                    let u = 1.0 - t;
                    let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                    cur.push(pos2(w0 * p0.x + w1 * a.x + w2 * b.x + w3 * d.x, w0 * p0.y + w1 * a.y + w2 * b.y + w3 * d.y));
                }
                last = d;
            }
            PathSegment::Close => {
                if let Some(f) = cur.first().copied() {
                    cur.push(f);
                    last = f;
                }
                flush(&mut subs, &mut cur);
            }
        }
    }
    flush(&mut subs, &mut cur);
    for pts in subs {
        p.add(egui::Shape::line(pts, Stroke::new(1.6, color)));
    }
}

/// Fügt eine Form aus der Galerie an der Schreibmarke ein und wählt sie aus. Rückgabe: ID des Rahmens (0 = nicht möglich).
pub fn insert_gallery_shape(w: &mut Writer, kind: ShapeKind, now: f64) -> u32 {
    if w.read_only() {
        return 0;
    }
    let at = w.sel().1;
    let id = w.apply(now, |d| frames::insert_shape(d, at, kind));
    if id != 0 {
        w.select_frame(id);
    }
    id
}

/// „Aus Galerie“: Raster aller Formen; ein Klick fügt ein.
pub struct GalleryDlg;

impl GalleryDlg {
    /// Neuer Galerie-Dialog.
    pub fn new() -> Self {
        GalleryDlg
    }
}

impl Dialog for GalleryDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut pick = None;
        let cols = if super::super::super::narrow(ctx) { 3 } else { 5 };
        let r = wd::Dlg::new("w-gallery", "Aus Galerie einfügen").width(dw(ctx, 560.0)).ok("").cancel("Schließen").show(ctx, |ui| {
            for (title, items) in gallery_items() {
                wd::group(ui, title, |ui| {
                    let gap = 6.0;
                    let cw = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
                    for chunk in items.chunks(cols) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (kind, label) in chunk {
                                let (r, resp) = ui.allocate_exact_size(vec2(cw, 64.0), Sense::click());
                                let pl = pal();
                                ui.painter().rect_filled(r, 8.0, c(if resp.hovered() { pl.hover } else { pl.sunken }));
                                ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, c(if resp.hovered() { pl.accent } else { pl.line })), StrokeKind::Inside);
                                let inner = egui::Rect::from_center_size(r.center(), vec2((cw - 20.0).min(64.0), 40.0));
                                paint_shape(ui.painter(), inner, *kind, c(pl.text));
                                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *label));
                                if resp.on_hover_text(*label).clicked() {
                                    pick = Some(*kind);
                                }
                            }
                        });
                    }
                });
            }
            wd::hint(ui, "Ein Klick fügt die Form an der Schreibmarke ein. Farben und Größe änderst du danach über die Rahmeneigenschaften.");
        });
        if let Some(k) = pick {
            insert_gallery_shape(w, k, sh.now);
            return false;
        }
        !matches!(r, Done::Cancel)
    }
}

// ------------------------------------------------------------------------------------------------ Steuerelement

const KINDS: [(ControlKind, &str); 22] = ControlKind::ALLE;

/// Ändert das Steuerelement an `pos` (das Zeichen muss eins sein).
fn put_control(d: &mut Doc, pos: Pos, ctl: Control) {
    let Some(p) = d.para_mut(pos) else { return };
    let mut off = 0;
    for r in &mut p.runs {
        let n = r.len();
        if pos.o >= off && pos.o < off + n {
            if matches!(r.a.inl, Some(Inline::Control(_))) {
                r.a.inl = Some(Inline::Control(ctl));
            }
            return;
        }
        off += n;
    }
}

/// „Steuerelement-Eigenschaften“ für das Formularfeld an der Schreibmarke.
pub struct ControlDlg {
    pos: Pos,
    ctl: Control,
    orig: Control,
    items_text: String,
    others: Vec<String>,
    /// Namen der Datenquellen (für die Datenbindung).
    sources: Vec<String>,
    /// Bild wurde im Fenster entfernt.
    img_removed: bool,
}

impl ControlDlg {
    /// Öffnet für das Feld an der Schreibmarke (None, wenn dort keins steht).
    pub fn new(w: &Writer) -> Option<Self> {
        // das Feld an der Schreibmarke – steht dort etwas anderes, zählt auch das Feld direkt davor
        let before = || {
            let c = w.cur;
            let p = Pos::new(c.s, c.b, c.o.checked_sub(1)?);
            match w.d.para(p)?.inline_at(p.o)? {
                Inline::Control(k) => Some((p, k.clone())),
                _ => None,
            }
        };
        let (pos, ctl) = match w.inline_near() {
            Some((p, Inline::Control(c))) => (p, c.clone()),
            _ => before()?,
        };
        let others = notes::inlines_in_order(&w.d).into_iter().filter(|(p, _)| *p != pos).filter_map(|(_, i)| if let Inline::Control(c) = i { Some(c.name) } else { None }).collect();
        let sources = w.d.merge.iter().chain(w.d.data_sources.iter()).map(|m| m.name.clone()).filter(|n| !n.is_empty()).collect();
        Some(ControlDlg { pos, items_text: ctl.items.join("\n"), orig: ctl.clone(), ctl, others, sources, img_removed: false })
    }
}

impl Dialog for ControlDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let pos = self.pos;
        let mut pick: Option<crate::ui::ownwrite::files::Pick> = None;
        let bind_keys = owndraw_core::ownwrite::xforms::bind_keys(&w.d);
        let r = wd::Dlg::new("w-control", "Steuerelement-Eigenschaften").width(dw(ctx, 560.0)).extra(&["Zurücksetzen"]).enter_ok(false).show(ctx, |ui| {
            let k = self.ctl.kind;
            wd::group(ui, "Allgemein", |ui| {
                wd::row(ui, "Art", |ui| {
                    wd::combo(ui, "w-ctl-kind", &mut self.ctl.kind, &KINDS);
                });
                wd::row(ui, "Name", |ui| {
                    wd::text(ui, &mut self.ctl.name, "z. B. Vorname");
                });
                if !self.ctl.name.is_empty() && self.others.contains(&self.ctl.name) {
                    ui.label(egui::RichText::new("Ein anderes Feld heißt schon so.").size(fs::SMALL).color(c(pal().danger_text)));
                }
                if matches!(k, ControlKind::Check | ControlKind::Radio | ControlKind::Button | ControlKind::Label | ControlKind::Group | ControlKind::ImageButton) {
                    wd::row(ui, if k == ControlKind::Group { "Titel" } else { "Beschriftung" }, |ui| {
                        wd::text(ui, &mut self.ctl.label, "");
                    });
                }
                if k == ControlKind::Radio {
                    wd::row(ui, "Gruppe", |ui| {
                        wd::text(ui, &mut self.ctl.group, "Gruppe1");
                    });
                    wd::hint(ui, "Optionsfelder mit derselben Gruppe schließen sich gegenseitig aus.");
                }
                if !matches!(k, ControlKind::Check | ControlKind::Radio) {
                    wd::row(ui, "Breite", |ui| {
                        wd::len(ui, &mut self.ctl.w, 0.0..=1000.0);
                        ui.label(egui::RichText::new("0 = automatisch").size(fs::SMALL).color(c(pal().dim)));
                    });
                }
                if matches!(k, ControlKind::Group | ControlKind::Rich | ControlKind::Image | ControlKind::ImageButton | ControlKind::Scroll | ControlKind::List | ControlKind::Table) {
                    wd::row(ui, "Höhe", |ui| {
                        wd::len(ui, &mut self.ctl.h, 0.0..=1000.0);
                        ui.label(egui::RichText::new("0 = Zeilenhöhe").size(fs::SMALL).color(c(pal().dim)));
                    });
                }
            });
            match k {
                ControlKind::Check | ControlKind::Radio => wd::group(ui, "Vorgabe", |ui| {
                    let mut on = self.ctl.value == "1";
                    if wd::check(ui, &mut on, "Angekreuzt") {
                        self.ctl.value = if on { "1" } else { "0" }.into();
                    }
                }),
                ControlKind::List | ControlKind::Combo => wd::group(ui, "Einträge", |ui| {
                    wd::text_multi(ui, &mut self.items_text, "Ein Eintrag pro Zeile", 5);
                    let items: Vec<String> = self.items_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
                    wd::row(ui, "Vorgabewert", |ui| {
                        if k == ControlKind::List {
                            wd::combo_str(ui, "w-ctl-val", &mut self.ctl.value, &items, 200.0);
                        } else {
                            wd::combo_edit(ui, "w-ctl-val", &mut self.ctl.value, &items, 200.0);
                        }
                    });
                }),
                ControlKind::Table => wd::group(ui, "Spalten", |ui| {
                    wd::text_multi(ui, &mut self.items_text, "Ein Spaltentitel pro Zeile (höchstens 12)", 4);
                    wd::hint(ui, "Beim Ausfüllen trägt man in das Raster Zeilen ein und fügt mit „Zeile hinzufügen“ weitere an.");
                    wd::check(ui, &mut self.ctl.db_bind, "An eine Datenquelle binden");
                    if self.ctl.db_bind {
                        wd::row(ui, "Datenquelle", |ui| {
                            let mut idx = self.sources.iter().position(|n| *n == self.ctl.bind_src).map_or(0, |i| i + 1);
                            let mut items: Vec<(usize, String)> = vec![(0, "Aktive Datenquelle".to_string())];
                            items.extend(self.sources.iter().enumerate().map(|(i, n)| (i + 1, n.clone())));
                            let refs: Vec<(usize, &str)> = items.iter().map(|(i, n)| (*i, n.as_str())).collect();
                            if wd::combo(ui, "w-ctl-bind", &mut idx, &refs) {
                                self.ctl.bind_src = if idx == 0 { String::new() } else { self.sources.get(idx - 1).cloned().unwrap_or_default() };
                            }
                        });
                        wd::hint(ui, "Spalten sind die Felder der Datenquelle, Zeilen die Datensätze (höchstens 200). Änderungen im Raster gehen zurück in die Datenquelle. Die Spaltentitel oben werden dabei von der Datenquelle bestimmt.");
                    }
                }),
                ControlKind::Rich => wd::group(ui, "Vorgabe", |ui| {
                    wd::hint(ui, "Der Inhalt (mit Fett, Kursiv, Unterstrichen) wird beim Ausfüllen im Dokument eingegeben.");
                }),
                ControlKind::Button | ControlKind::Label | ControlKind::Group | ControlKind::ImageButton | ControlKind::Image | ControlKind::File => {}
                _ => wd::group(ui, "Vorgabe", |ui| {
                    wd::row(ui, "Vorgabewert", |ui| {
                        wd::text(ui, &mut self.ctl.value, match k {
                            ControlKind::Number | ControlKind::Spin | ControlKind::Scroll => "z. B. 0",
                            ControlKind::Date => "z. B. 24.12.2026",
                            ControlKind::Time => "z. B. 08:30",
                            ControlKind::Currency => "z. B. 19,90",
                            _ => "",
                        });
                    });
                }),
            }
            if matches!(k, ControlKind::Time | ControlKind::Currency | ControlKind::Formatted | ControlKind::Pattern | ControlKind::Date) {
                wd::group(ui, if k == ControlKind::Pattern { "Muster" } else { "Anzeigeformat" }, |ui| {
                    wd::row(ui, if k == ControlKind::Pattern { "Maske" } else { "Formatcode" }, |ui| {
                        wd::text(ui, &mut self.ctl.fmt, match k {
                            ControlKind::Pattern => "z. B. 99999 oder AA-9999",
                            ControlKind::Time => "hh:mm",
                            ControlKind::Currency => "#.##0,00 €",
                            ControlKind::Date => "TT.MM.JJJJ",
                            _ => "z. B. 0,00 oder 0,0%",
                        });
                    });
                    if k == ControlKind::Pattern {
                        wd::hint(ui, "9 = Ziffer, A = Buchstabe, * = beliebiges Zeichen, alles andere ist fester Text.");
                    } else {
                        wd::hint(ui, "Leer = Standardformat der Art. Zeichen wie bei „Tabelle ▸ Zahlenformat“.");
                    }
                });
            }
            if matches!(k, ControlKind::Number | ControlKind::Spin | ControlKind::Scroll | ControlKind::Currency) {
                wd::group(ui, "Grenzen", |ui| {
                    let (mut lo, mut hi, mut st) = (self.ctl.min as f32, self.ctl.max as f32, self.ctl.step as f32);
                    wd::row(ui, "Kleinster Wert", |ui| wd::num(ui, &mut lo, -1.0e9..=1.0e9, 1.0, 2, ""));
                    wd::row(ui, "Größter Wert", |ui| wd::num(ui, &mut hi, -1.0e9..=1.0e9, 1.0, 2, ""));
                    wd::row(ui, "Schrittweite", |ui| wd::num(ui, &mut st, 0.0..=1.0e6, 0.5, 2, ""));
                    self.ctl.min = lo as f64;
                    self.ctl.max = hi as f64;
                    self.ctl.step = st as f64;
                    wd::hint(ui, "Kleinster und größter Wert gleich = keine Grenzen. Schrittweite 0 = 1.");
                });
            }
            if matches!(k, ControlKind::Button | ControlKind::ImageButton) {
                wd::group(ui, "Aktion", |ui| {
                    wd::row(ui, "Beim Klick", |ui| {
                        wd::combo(ui, "w-ctl-act", &mut self.ctl.action, &[(BtnAction::None, "Nichts"), (BtnAction::Link, "Hyperlink öffnen"), (BtnAction::Print, "Dokument drucken"), (BtnAction::Pdf, "Als PDF exportieren"), (BtnAction::Reset, "Formular zurücksetzen"), (BtnAction::Submit, "Formular absenden")]);
                    });
                    if self.ctl.action == BtnAction::Link {
                        wd::row(ui, "Ziel", |ui| {
                            wd::text(ui, &mut self.ctl.target, "https://… oder #Textmarke");
                        });
                    }
                    if self.ctl.action == BtnAction::Submit {
                        wd::hint(ui, "Ziel und Datenformat stehen unter „Formular ▸ Formular-Eigenschaften“.");
                    }
                });
            }
            if matches!(k, ControlKind::Image | ControlKind::ImageButton) {
                wd::group(ui, "Bild", |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("Bild wählen…").clicked() {
                            pick = Some(crate::ui::ownwrite::files::Pick::ControlImage);
                        }
                        if !self.ctl.img.is_empty() && ui.button("Bild entfernen").clicked() {
                            self.ctl.img.clear();
                            self.img_removed = true;
                        }
                    });
                    wd::hint(ui, if self.ctl.img.is_empty() { "Noch kein Bild gewählt." } else { "Das Bild ist im Dokument gespeichert." });
                });
            }
            wd::group(ui, "Eigenschaften", |ui| {
                wd::check(ui, &mut self.ctl.required, "Pflichtfeld (muss ausgefüllt werden)");
                wd::check(ui, &mut self.ctl.readonly, "Schreibgeschützt (nicht ausfüllbar)");
                let mut print = !self.ctl.noprint;
                if wd::check(ui, &mut print, "Beim Drucken und im PDF zeigen") {
                    self.ctl.noprint = !print;
                }
                wd::row(ui, "Hilfetext", |ui| {
                    wd::text(ui, &mut self.ctl.help, "erscheint als Tipp");
                });
                if !bind_keys.is_empty() || !self.ctl.bind.is_empty() {
                    wd::row(ui, "Bindung (XML-Formular)", |ui| {
                        wd::combo_edit(ui, "w-ctl-bind", &mut self.ctl.bind, &bind_keys, 220.0);
                    });
                    ui.label(egui::RichText::new("Der Wert wird in die Instanz geschrieben; Pflicht und Schreibschutz kommen von der Bindung (Datennavigator).").size(fs::SMALL).color(c(pal().dim)));
                }
                wd::row(ui, "Reihenfolge", |ui| {
                    let mut t = self.ctl.tab as i32;
                    if wd::int(ui, &mut t, 0..=999).changed() {
                        self.ctl.tab = t.max(0) as u32;
                    }
                    ui.label(egui::RichText::new("0 = nach Textreihenfolge").size(fs::SMALL).color(c(pal().dim)));
                });
            });
            wd::group(ui, "Schrift und Farbe", |ui| {
                wd::row(ui, "Schrift", |ui| {
                    wd::text(ui, &mut self.ctl.font, "wie der Text");
                });
                wd::row(ui, "Größe", |ui| {
                    wd::num(ui, &mut self.ctl.size, 0.0..=96.0, 0.5, 1, " pt");
                    ui.label(egui::RichText::new("0 = wie der Text").size(fs::SMALL).color(c(pal().dim)));
                });
                let mut col = if self.ctl.color == 0 { None } else { Some(self.ctl.color) };
                wd::row(ui, "Farbe", |ui| {
                    if wd::color_btn(ui, "w-ctl-color", &mut col, "Automatisch") {
                        self.ctl.color = col.unwrap_or(0);
                    }
                });
            });
        });
        if let Some(p) = pick {
            w.ctl_pick = Some(pos);
            sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(p), kinds: vec![crate::platform::FileKind::Image] });
        }
        match r {
            Done::Ok => {
                let mut ctl = self.ctl.clone();
                ctl.items = if matches!(ctl.kind, ControlKind::List | ControlKind::Combo | ControlKind::Table) { self.items_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect() } else { Vec::new() };
                if ctl.kind == ControlKind::List && !ctl.items.contains(&ctl.value) {
                    ctl.value = ctl.items.first().cloned().unwrap_or_default();
                }
                if ctl.kind == ControlKind::Radio && ctl.group.trim().is_empty() {
                    ctl.group = "Gruppe1".into();
                }
                // Ein inzwischen gewähltes Bild (Dateiwahl bei offenem Fenster) nicht überschreiben
                if ctl.img == self.orig.img && !self.img_removed {
                    if let Some(Inline::Control(cur)) = w.d.para(pos).and_then(|p| p.inline_at(pos.o)) {
                        ctl.img = cur.img.clone();
                    }
                }
                // Vorgabewert für „Formular zurücksetzen“
                if ctl.value != self.orig.value {
                    ctl.init = ctl.value.clone();
                }
                let bound = ctl.db_bind && ctl.kind == ControlKind::Table;
                w.apply(sh.now, |d| {
                    put_control(d, pos, ctl);
                    if bound {
                        owndraw_core::ownwrite::forms::sync_bound(d);
                    }
                });
                false
            }
            Done::Extra(_) => {
                self.ctl = self.orig.clone();
                self.items_text = self.ctl.items.join("\n");
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Steuerelement-Assistent

/// Das Steuerelement an der Schreibmarke (oder direkt davor) mit seiner Position.
fn control_near(w: &Writer) -> Option<(Pos, Control)> {
    let before = || {
        let c = w.cur;
        let p = Pos::new(c.s, c.b, c.o.checked_sub(1)?);
        match w.d.para(p)?.inline_at(p.o)? {
            Inline::Control(k) => Some((p, k.clone())),
            _ => None,
        }
    };
    match w.inline_near() {
        Some((p, Inline::Control(c))) => Some((p, c.clone())),
        _ => before(),
    }
}

/// „Steuerelement-Assistent“: führt beim Einfügen von Listen-, Kombinations-, Gruppierungsfeld und Tabellen-Steuerelement
/// durch die Schritte Einträge (bzw. Titel, Spalten), Vorgabe (bzw. Größe, Zeilen) und Name.
pub struct ControlWizardDlg {
    pos: Pos,
    ctl: Control,
    step: usize,
    /// Einträge bzw. Spaltentitel, je Zeile einer.
    items_text: String,
    /// Anzahl Anfangszeilen (Tabellen-Steuerelement).
    rows: i32,
    others: Vec<String>,
}

impl ControlWizardDlg {
    pub fn new(w: &Writer) -> Option<Self> {
        let (pos, ctl) = control_near(w)?;
        let others = owndraw_core::ownwrite::forms::controls(&w.d).into_iter().filter(|f| f.pos != pos).map(|f| f.ctl.name).collect();
        let rows = owndraw_core::ownwrite::forms::table_rows(&ctl).len() as i32;
        Some(ControlWizardDlg { pos, items_text: ctl.items.join("\n"), ctl, step: 0, rows: rows.max(3), others })
    }

    fn steps(&self) -> &'static [&'static str] {
        match self.ctl.kind {
            ControlKind::List | ControlKind::Combo => &["Einträge", "Vorgabe", "Name"],
            ControlKind::Group => &["Titel", "Größe", "Name"],
            ControlKind::Table => &["Spalten", "Zeilen", "Name"],
            _ => &["Name"],
        }
    }

    fn items(&self) -> Vec<String> {
        self.items_text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
    }
}

impl Dialog for ControlWizardDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let steps = self.steps();
        let n = steps.len();
        let last = self.step + 1 >= n;
        let title = format!("Steuerelement-Assistent – {} (Schritt {} von {})", self.ctl.kind.name(), self.step + 1, n);
        let items = self.items();
        let kind = self.ctl.kind;
        let step_name = steps[self.step.min(n - 1)];
        let ok_ok = match step_name {
            "Einträge" | "Spalten" => !items.is_empty(),
            "Name" => !self.ctl.name.trim().is_empty() && !self.others.contains(&self.ctl.name),
            _ => true,
        };
        let back: &[&str] = if self.step > 0 { &["Zurück"] } else { &[] };
        let r = wd::Dlg::new("w-ctl-wizard", &title).width(dw(ctx, 480.0)).ok(if last { "Fertig" } else { "Weiter" }).ok_enabled(ok_ok).extra(back).enter_ok(false).show(ctx, |ui| {
            wd::group(ui, step_name, |ui| match step_name {
                "Einträge" => {
                    wd::hint(ui, "Welche Einträge soll die Auswahl bieten? Ein Eintrag pro Zeile.");
                    wd::text_multi(ui, &mut self.items_text, "Eintrag 1\nEintrag 2", 6);
                }
                "Vorgabe" => {
                    wd::hint(ui, "Welcher Eintrag ist beim Öffnen und nach „Formular zurücksetzen“ gewählt?");
                    wd::row(ui, "Vorgabewert", |ui| {
                        if kind == ControlKind::List {
                            wd::combo_str(ui, "w-wiz-val", &mut self.ctl.value, &items, 220.0);
                        } else {
                            wd::combo_edit(ui, "w-wiz-val", &mut self.ctl.value, &items, 220.0);
                        }
                    });
                }
                "Titel" => {
                    wd::hint(ui, "Der Titel steht oben links im Gruppierungsrahmen.");
                    wd::row(ui, "Titel", |ui| {
                        wd::text(ui, &mut self.ctl.label, "Gruppe");
                    });
                }
                "Größe" => {
                    wd::row(ui, "Breite", |ui| {
                        wd::len(ui, &mut self.ctl.w, 20.0..=1000.0);
                    });
                    wd::row(ui, "Höhe", |ui| {
                        wd::len(ui, &mut self.ctl.h, 10.0..=1000.0);
                    });
                }
                "Spalten" => {
                    wd::hint(ui, "Welche Spalten hat das Raster? Ein Spaltentitel pro Zeile.");
                    wd::text_multi(ui, &mut self.items_text, "Art\nMenge\nPreis", 5);
                }
                "Zeilen" => {
                    wd::hint(ui, "Wie viele Zeilen sind anfangs sichtbar? Beim Ausfüllen kommen weitere mit „Zeile hinzufügen“.");
                    wd::row(ui, "Zeilen", |ui| {
                        wd::int(ui, &mut self.rows, 1..=40);
                    });
                }
                _ => {
                    wd::hint(ui, "Unter diesem Namen erscheint das Feld im Formular-Navigator, in den Daten und im Seriendruck.");
                    wd::row(ui, "Name", |ui| {
                        wd::text(ui, &mut self.ctl.name, "z. B. Auswahl");
                    });
                    if self.others.contains(&self.ctl.name) {
                        ui.label(egui::RichText::new("Ein anderes Feld heißt schon so.").size(fs::SMALL).color(c(pal().danger_text)));
                    }
                }
            });
        });
        match r {
            Done::Ok if !last => {
                self.step += 1;
                // Vorgabe sinnvoll vorbelegen
                if steps[self.step] == "Vorgabe" {
                    let it = self.items();
                    if !it.contains(&self.ctl.value) {
                        self.ctl.value = if kind == ControlKind::List { it.first().cloned().unwrap_or_default() } else { String::new() };
                    }
                }
                true
            }
            Done::Ok => {
                let mut ctl = self.ctl.clone();
                if matches!(kind, ControlKind::List | ControlKind::Combo | ControlKind::Table) {
                    ctl.items = self.items();
                    if kind == ControlKind::Table {
                        ctl.items.truncate(12);
                        let cols = owndraw_core::ownwrite::forms::table_cols(&ctl);
                        ctl.value = (0..self.rows.clamp(1, 40)).map(|_| "\t".repeat(cols - 1)).collect::<Vec<_>>().join("\n");
                        ctl.h = (ctl.h).max(self.rows.clamp(1, 40) as f32 * 14.0 + 16.0);
                    } else if kind == ControlKind::List && !ctl.items.contains(&ctl.value) {
                        ctl.value = ctl.items.first().cloned().unwrap_or_default();
                    }
                }
                ctl.init = if kind == ControlKind::Table { String::new() } else { ctl.value.clone() };
                let pos = self.pos;
                w.apply(sh.now, |d| put_control(d, pos, ctl));
                false
            }
            Done::Extra(_) => {
                self.step = self.step.saturating_sub(1);
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
