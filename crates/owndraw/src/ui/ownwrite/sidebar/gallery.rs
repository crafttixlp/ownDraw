//! Seitenleiste „Galerie“: Formen, Symbole und Bausteine zum Einfügen.
//!
//! Oben ein Suchfeld und die Kategorien als Chips, darunter ein Raster mit Vorschaubildern (Kacheln von etwa 84 pt). Ein Klick
//! fügt das Element sofort in Standardgröße an der Schreibmarke ein (ein Rückgängig-Schritt). Formen werden mit
//! `objects::shape_path` in der Akzentfarbe gemalt, Diagramme und Schriftbanner kommen aus `objects::frame_pixmap`; die
//! Vorschaubilder liegen als Texturen im `State`. „Eigene Bilder“ zeigt alle Bilder, die schon im Dokument vorkommen.

use super::super::cmd::Icon;
use super::super::{icons, widgets, Cmd, Edit, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{pos2, vec2, Color32, ColorImage, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui};
use owndraw_core::tiny_skia::{FillRule, Paint, Pixmap, Transform};
use owndraw_core::ownwrite::{edit, frames, objects, templates, Attr, Border, BorderStyle, Borders, ChartKind, Doc, Frame, FrameKind, ParaProps, Pos, ShapeKind};
use std::collections::HashMap;

/// Kategorien (Chips).
const CATS: [&str; 10] = ["Formen", "Pfeile", "Sterne und Banner", "Flussdiagramm", "Sprechblasen", "Symbole", "Diagramme", "Schmuck", "Textbausteine", "Eigene Bilder"];
const C_CHART: usize = 6;
const C_RULE: usize = 7;
const C_TEXT: usize = 8;
const C_IMAGES: usize = 9;

/// Kantenlänge einer Kachel (pt).
const TILE: f32 = 84.0;

/// Trennlinien (Schmuck).
#[derive(Clone, Copy, PartialEq, Debug)]
enum Rule {
    Fine,
    Single,
    Thick,
    Double,
    Dotted,
    Dashed,
}

impl Rule {
    /// Linienart und Breite in pt.
    fn border(self) -> (BorderStyle, f32) {
        match self {
            Rule::Fine => (BorderStyle::Solid, 0.5),
            Rule::Single => (BorderStyle::Solid, 1.0),
            Rule::Thick => (BorderStyle::Solid, 3.0),
            Rule::Double => (BorderStyle::Double, 1.5),
            Rule::Dotted => (BorderStyle::Dotted, 1.5),
            Rule::Dashed => (BorderStyle::Dashed, 1.5),
        }
    }
}

/// Textbausteine.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Snip {
    Title,
    TextBox,
    Quote,
    Note,
    Date,
    Page,
}

/// Was eine Kachel einfügt.
#[derive(Clone, PartialEq, Debug)]
enum Entry {
    Shape(ShapeKind),
    Chart(ChartKind),
    /// Schriftbanner mit Krümmung in Hundertsteln.
    Banner(i32),
    Rule(Rule),
    Snip(Snip),
    /// Bilddatei im Dokument.
    Image(String),
}

impl Entry {
    /// Eindeutiger Schlüssel (Textur-Zwischenspeicher).
    fn key(&self) -> String {
        match self {
            Entry::Shape(k) => format!("s-{k:?}"),
            Entry::Chart(k) => format!("c-{k:?}"),
            Entry::Banner(v) => format!("b-{v}"),
            Entry::Rule(r) => format!("r-{r:?}"),
            Entry::Snip(s) => format!("t-{s:?}"),
            Entry::Image(f) => format!("i-{f}"),
        }
    }
}

/// Eine Kachel: Name und Inhalt.
struct Tile {
    name: String,
    entry: Entry,
}

/// Zustand dieses Bereichs.
#[derive(Default)]
pub struct State {
    /// Gewählte Kategorie.
    cat: usize,
    /// Suchtext (durchsucht alle Kategorien).
    query: String,
    /// Vorschaubilder (Schlüssel → Textur), gültig für `thumb_key` (Akzentfarbe, dunkel).
    thumbs: HashMap<String, TextureHandle>,
    thumb_key: (u32, bool),
    /// Vorschaubilder der Dokumentbilder: Dateiname und Größe → Textur und Originalgröße in Pixeln.
    imgs: HashMap<String, Option<(TextureHandle, u32, u32)>>,
}

// ------------------------------------------------------------------------------------------------ Inhalte

fn shape(k: ShapeKind) -> Tile {
    Tile { name: k.label().to_string(), entry: Entry::Shape(k) }
}

fn named(k: ShapeKind, name: &str) -> Tile {
    Tile { name: name.to_string(), entry: Entry::Shape(k) }
}

/// Kacheln einer Kategorie.
fn tiles(cat: usize, w: &Writer) -> Vec<Tile> {
    use ShapeKind::*;
    match cat {
        0 => [Rect, Round, Ellipse, Triangle, Diamond, Pentagon, Hexagon, Line, Bracket, Brace].into_iter().map(shape).collect(),
        1 => vec![shape(Arrow), shape(ArrowLeft), shape(ArrowUp), shape(ArrowDown), shape(DoubleArrow), named(Line, "Linie")],
        2 => vec![shape(Star), shape(Plus), shape(Heart), Tile { name: "Banner".into(), entry: Entry::Banner(0) }, Tile { name: "Bogen".into(), entry: Entry::Banner(60) }, Tile { name: "Welle".into(), entry: Entry::Banner(-60) }],
        3 => vec![named(Round, "Start / Ende"), named(Rect, "Prozess"), named(Diamond, "Entscheidung"), named(Hexagon, "Vorbereitung"), named(Ellipse, "Verbinder"), named(Arrow, "Fluss nach rechts"), named(ArrowDown, "Fluss nach unten")],
        4 => vec![named(Callout, "Sprechblase"), named(Cloud, "Gedankenblase")],
        5 => vec![shape(Heart), shape(Star), shape(Plus), shape(Cloud), named(Triangle, "Warnung"), shape(Bracket), shape(Brace)],
        C_CHART => ChartKind::ALL.into_iter().map(|k| Tile { name: k.label().to_string(), entry: Entry::Chart(k) }).collect(),
        C_RULE => [("Fein", Rule::Fine), ("Einfach", Rule::Single), ("Dick", Rule::Thick), ("Doppelt", Rule::Double), ("Gepunktet", Rule::Dotted), ("Gestrichelt", Rule::Dashed)].into_iter().map(|(n, r)| Tile { name: n.into(), entry: Entry::Rule(r) }).collect(),
        C_TEXT => [("Titelseite", Snip::Title), ("Textrahmen", Snip::TextBox), ("Zitat", Snip::Quote), ("Hinweiskasten", Snip::Note), ("Datum", Snip::Date), ("Seitenzahl", Snip::Page)].into_iter().map(|(n, s)| Tile { name: n.into(), entry: Entry::Snip(s) }).collect(),
        _ => {
            // alle Bilder, die in Rahmen des Dokuments vorkommen
            let mut seen: Vec<String> = Vec::new();
            for id in frames::frames_in_order(&w.d) {
                if let Some(FrameKind::Image(im)) = w.d.frames.get(&id).map(|f| &f.kind) {
                    if w.doc.images.files.contains_key(&im.file) && !seen.contains(&im.file) {
                        seen.push(im.file.clone());
                    }
                }
            }
            seen.into_iter().enumerate().map(|(i, f)| Tile { name: format!("Bild {}", i + 1), entry: Entry::Image(f) }).collect()
        }
    }
}

/// Standardgröße einer Form in pt (wie `frames::insert_shape`).
fn shape_size(k: ShapeKind) -> (f32, f32) {
    match k {
        ShapeKind::Line => (150.0, 30.0),
        ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::DoubleArrow => (150.0, 40.0),
        ShapeKind::ArrowUp | ShapeKind::ArrowDown => (40.0, 150.0),
        ShapeKind::Rect | ShapeKind::Round | ShapeKind::Callout => (140.0, 80.0),
        ShapeKind::Ellipse | ShapeKind::Cloud => (130.0, 80.0),
        ShapeKind::Bracket | ShapeKind::Brace => (30.0, 100.0),
        _ => (100.0, 100.0),
    }
}

/// Offene Formen werden nur als Linie gemalt.
fn is_open(k: ShapeKind) -> bool {
    matches!(k, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::ArrowUp | ShapeKind::ArrowDown | ShapeKind::DoubleArrow | ShapeKind::Bracket | ShapeKind::Brace)
}

fn paint_of(argb: u32, alpha: u8) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8((argb >> 16) as u8, (argb >> 8) as u8, argb as u8, alpha);
    p.anti_alias = true;
    p
}

/// Vorschau einer Form in der Akzentfarbe (128 × 80 Pixel).
fn shape_pixmap(k: ShapeKind, accent: u32) -> Option<Pixmap> {
    let (bw, bh) = (128.0f32, 80.0f32);
    let (dw, dh) = shape_size(k);
    let s = ((bw - 16.0) / dw).min((bh - 16.0) / dh);
    let (pw, ph) = (dw * s, dh * s);
    let path = objects::shape_path(k, pw, ph)?;
    let mut pm = Pixmap::new(bw as u32, bh as u32)?;
    let ts = Transform::from_translate((bw - pw) / 2.0, (bh - ph) / 2.0);
    if !is_open(k) {
        pm.fill_path(&path, &paint_of(accent, 80), FillRule::Winding, ts, None);
    }
    let stroke = owndraw_core::tiny_skia::Stroke { width: 3.0, line_cap: owndraw_core::tiny_skia::LineCap::Round, line_join: owndraw_core::tiny_skia::LineJoin::Round, ..Default::default() };
    pm.stroke_path(&path, &paint_of(accent, 255), &stroke, ts, None);
    Some(pm)
}

/// Beispiel-Diagramm für die Vorschau.
fn chart_frame(kind: ChartKind) -> Frame {
    let d = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let data = vec![d(&["", "A", "B"]), d(&["1", "12", "15"]), d(&["2", "18", "21"]), d(&["3", "9", "14"]), d(&["4", "22", "26"])];
    Frame { kind: FrameKind::Chart { kind, title: String::new(), data, legend: false }, w: 160.0, h: 100.0, ..Default::default() }
}

/// Schriftbanner für die Vorschau.
fn banner_frame(curve: i32, accent: u32) -> Frame {
    Frame { kind: FrameKind::Fontwork { text: "Text".into(), font: "OwnDraw Sans".into(), fill: accent | 0xFF00_0000, stroke: 0, curve: curve as f32 / 100.0 }, w: 160.0, h: 80.0, ..Default::default() }
}

fn to_texture(ctx: &egui::Context, name: String, pm: &Pixmap) -> TextureHandle {
    ctx.load_texture(name, ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data()), TextureOptions::LINEAR)
}

/// Vorschau-Textur für Formen, Diagramme und Banner (zwischengespeichert).
fn thumb(st: &mut State, ctx: &egui::Context, d: &Doc, imgs: &objects::Images, e: &Entry, accent: u32) -> Option<TextureHandle> {
    let key = e.key();
    if let Some(t) = st.thumbs.get(&key) {
        return Some(t.clone());
    }
    let pm = match e {
        Entry::Shape(k) => shape_pixmap(*k, accent)?,
        Entry::Chart(k) => objects::frame_pixmap(d, &chart_frame(*k), 0.8, imgs)?,
        Entry::Banner(v) => objects::frame_pixmap(d, &banner_frame(*v, accent), 0.8, imgs)?,
        _ => return None,
    };
    let t = to_texture(ctx, format!("wgal-{key}"), &pm);
    st.thumbs.insert(key, t.clone());
    Some(t)
}

/// Verkleinerte Textur eines Dokumentbilds samt Originalgröße.
fn image_thumb(st: &mut State, ctx: &egui::Context, imgs: &objects::Images, file: &str) -> Option<(TextureHandle, u32, u32)> {
    let bytes = imgs.get(file)?;
    let key = format!("{file}#{}", bytes.len());
    st.imgs
        .entry(key.clone())
        .or_insert_with(|| {
            let im = image::load_from_memory(bytes).ok()?;
            let (ow, oh) = (im.width(), im.height());
            let th = im.thumbnail(160, 160).to_rgba8();
            let ci = ColorImage::from_rgba_unmultiplied([th.width() as usize, th.height() as usize], th.as_raw());
            Some((ctx.load_texture(format!("wgal-img-{key}"), ci, TextureOptions::LINEAR), ow, oh))
        })
        .clone()
}

/// Größtes Rechteck der Größe `w` × `h` (Seitenverhältnis), das mittig in `r` passt.
fn fit(r: Rect, w: f32, h: f32) -> Rect {
    let s = (r.width() / w.max(1.0)).min(r.height() / h.max(1.0));
    Rect::from_center_size(r.center(), vec2(w * s, h * s))
}

// ------------------------------------------------------------------------------------------------ Kacheln

/// Malt Vorschau und Beschriftung einer Kachel.
fn paint_tile(ui: &mut Ui, st: &mut State, w: &Writer, rect: Rect, hovered: bool, enabled: bool, t: &Tile) {
    let p = pal();
    let ctx = ui.ctx().clone();
    let rr = CornerRadius::same(style::btn_r().min(10));
    ui.painter().rect_filled(rect, rr, c(p.sunken));
    ui.painter().rect_stroke(rect, rr, Stroke::new(if hovered && enabled { 1.5 } else { 1.0 }, c(if hovered && enabled { p.accent } else { p.line })), StrokeKind::Inside);
    let area = Rect::from_min_max(rect.min + vec2(6.0, 6.0), pos2(rect.right() - 6.0, rect.bottom() - 22.0));
    let tint = if enabled { Color32::WHITE } else { Color32::from_white_alpha(110) };
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    match &t.entry {
        Entry::Shape(_) | Entry::Banner(_) | Entry::Chart(_) => {
            if matches!(t.entry, Entry::Chart(_)) {
                // Diagramme haben dunkle Schrift: helle Fläche wie ein Blatt Papier
                ui.painter().rect_filled(area, CornerRadius::same(4), Color32::from_rgb(250, 250, 252));
            }
            if let Some(tex) = thumb(st, &ctx, &w.d, &w.doc.images.files, &t.entry, p.accent) {
                let sz = tex.size_vec2();
                ui.painter().image(tex.id(), fit(area, sz.x, sz.y), uv, tint);
            }
        }
        Entry::Image(f) => {
            if let Some((tex, ow, oh)) = image_thumb(st, &ctx, &w.doc.images.files, f) {
                ui.painter().image(tex.id(), fit(area, ow as f32, oh as f32), uv, tint);
            }
        }
        Entry::Rule(r) => {
            let col = c(if enabled { p.text } else { p.disabled });
            let (x0, x1, y) = (area.left() + 4.0, area.right() - 4.0, area.center().y);
            let pt = ui.painter();
            match r {
                Rule::Fine => {
                    pt.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(0.7, col));
                }
                Rule::Single => {
                    pt.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.3, col));
                }
                Rule::Thick => {
                    pt.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(3.5, col));
                }
                Rule::Double => {
                    pt.line_segment([pos2(x0, y - 2.0), pos2(x1, y - 2.0)], Stroke::new(1.2, col));
                    pt.line_segment([pos2(x0, y + 2.0), pos2(x1, y + 2.0)], Stroke::new(1.2, col));
                }
                Rule::Dotted => {
                    let mut x = x0;
                    while x <= x1 {
                        pt.circle_filled(pos2(x, y), 1.4, col);
                        x += 5.0;
                    }
                }
                Rule::Dashed => {
                    let mut x = x0;
                    while x < x1 {
                        pt.line_segment([pos2(x, y), pos2((x + 7.0).min(x1), y)], Stroke::new(1.5, col));
                        x += 11.0;
                    }
                }
            }
        }
        Entry::Snip(s) => {
            let icon = match s {
                Snip::Title => Icon::Template,
                Snip::TextBox => Icon::TextBox,
                Snip::Quote => Icon::ParaDlg,
                Snip::Note => Icon::Comment,
                Snip::Date => Icon::Field,
                Snip::Page => Icon::PageNum,
            };
            icons::paint(ui.painter(), Rect::from_center_size(area.center(), vec2(30.0, 30.0)), icon, c(if enabled { p.accent } else { p.disabled }));
        }
    }
    let lab = Rect::from_min_max(pos2(rect.left() + 4.0, rect.bottom() - 20.0), pos2(rect.right() - 4.0, rect.bottom() - 2.0));
    let name = crate::ui::elide(&t.name, fs::CAPTION, lab.width(), ui);
    ui.painter().with_clip_rect(lab).text(lab.center(), egui::Align2::CENTER_CENTER, &name, FontId::proportional(fs::CAPTION), c(if enabled { p.text } else { p.disabled }));
}

// ------------------------------------------------------------------------------------------------ Einfügen

/// Fügt eine Trennlinie (Absatz der Vorlage „Horizontale Linie“ mit eigener Linienart) an der Schreibmarke ein.
fn insert_rule(w: &mut Writer, r: Rule, now: f64) {
    w.begin(Edit::Other, now);
    w.delete_sel();
    let mut p = w.cur;
    if w.d.para(p).is_some_and(|q| !q.is_empty()) {
        p = edit::split_para(&mut w.d, p);
    }
    edit::set_para_style(&mut w.d, p, p, "Horizontale Linie");
    let (style, width) = r.border();
    let b = Border { w: width, style, color: 0xFF80_8080 };
    edit::set_para(&mut w.d, p, p, &ParaProps { borders: Some(Borders { b, ..Borders::default() }), ..Default::default() });
    let q = edit::split_para(&mut w.d, p);
    edit::set_para_style(&mut w.d, q, q, "Textkörper");
    w.set_cur(q, false);
    w.changed(now);
}

/// Fügt ein Zitat (Absatzvorlage „Zitat“) mit markiertem Platzhaltertext ein.
fn insert_quote(w: &mut Writer, now: f64) {
    w.begin(Edit::Other, now);
    w.delete_sel();
    let mut p = w.cur;
    if w.d.para(p).is_some_and(|q| !q.is_empty()) {
        p = edit::split_para(&mut w.d, p);
    }
    edit::set_para_style(&mut w.d, p, p, "Zitat");
    let end = edit::insert_text(&mut w.d, p, "Hier steht dein Zitat.", &Attr::default());
    let q = edit::split_para(&mut w.d, end);
    edit::set_para_style(&mut w.d, q, q, "Textkörper");
    w.changed(now);
    w.select(p, end);
}

/// Fügt das Element einer Kachel ein.
fn insert(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context, e: &Entry) {
    if w.read_only() {
        sh.toast("Das Dokument ist schreibgeschützt.");
        return;
    }
    let now = sh.now;
    let at = w.sel().1;
    let id = match e {
        Entry::Shape(k) => w.apply(now, |d| frames::insert_shape(d, at, *k)),
        Entry::Chart(k) => w.apply(now, |d| frames::insert_chart(d, at, *k)),
        Entry::Banner(v) => w.apply(now, |d| {
            let id = frames::insert_fontwork(d, at, "Text");
            if let Some(Frame { kind: FrameKind::Fontwork { curve, .. }, .. }) = d.frames.get_mut(&id) {
                *curve = *v as f32 / 100.0;
            }
            id
        }),
        Entry::Image(f) => {
            let Some((nw, nh)) = w.doc.images.files.get(f).and_then(|b| image::load_from_memory(b).ok()).map(|im| (im.width() as f32 * 0.75, im.height() as f32 * 0.75)) else {
                sh.toast("Das Bild konnte nicht geladen werden.");
                return;
            };
            let max_w = w.text_width();
            w.apply(now, |d| frames::insert_image(d, at, f, nw, nh, max_w))
        }
        Entry::Rule(r) => {
            insert_rule(w, *r, now);
            0
        }
        Entry::Snip(Snip::Quote) => {
            insert_quote(w, now);
            0
        }
        Entry::Snip(Snip::Title) => {
            let (author, today) = (w.author.clone(), w.cx().today);
            w.apply(now, |d| templates::title_page(d, "Titel", "Untertitel", &author, &today, false));
            w.goto(Pos::body(0, 0));
            w.goto_page = Some(0);
            0
        }
        Entry::Snip(Snip::TextBox) => {
            w.run(Cmd::TextBox, sh, ctx);
            0
        }
        Entry::Snip(Snip::Note) => w.apply(now, |d| {
            let id = frames::insert_textbox(d, at, 220.0, 60.0);
            let story = d.frames.get(&id).and_then(|f| f.story()).filter(|s| *s != 0);
            let edge = Border { w: 1.0, style: BorderStyle::Solid, color: 0xFFF5_9E0B };
            if let Some(f) = d.frames.get_mut(&id) {
                f.bg = 0xFFFE_F3C7;
                f.borders = Borders { l: edge, r: edge, t: edge, b: edge, pad: [6.0; 4], ..Borders::default() };
            }
            if let Some(s) = story {
                edit::insert_text(d, Pos::new(s, 0, 0), "Hinweis: Hier steht dein Text.", &Attr::default());
            }
            id
        }),
        Entry::Snip(Snip::Date) => {
            w.run(Cmd::FieldDate, sh, ctx);
            0
        }
        Entry::Snip(Snip::Page) => {
            w.run(Cmd::FieldPage, sh, ctx);
            0
        }
    };
    if id != 0 {
        w.select_frame(id);
    }
}

// ------------------------------------------------------------------------------------------------ Gesamtansicht

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let p = pal();
    let ro = w.read_only();
    let mut st = std::mem::take(&mut w.side.gallery);
    if st.thumb_key != (p.accent, p.dark) {
        st.thumbs.clear();
        st.thumb_key = (p.accent, p.dark);
    }
    st.cat = st.cat.min(CATS.len() - 1);

    widgets::text(ui, &mut st.query, "Galerie durchsuchen …");
    let q = st.query.trim().to_lowercase();
    ui.add_space(sp::XS);
    if q.is_empty() {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (i, n) in CATS.iter().enumerate() {
                if style::chip(ui, n, st.cat == i, 28.0).clicked() {
                    st.cat = i;
                }
            }
        });
        ui.add_space(sp::XS);
    }

    // Kacheln der Kategorie bzw. aller Kategorien bei Suche
    let list: Vec<Tile> = if q.is_empty() {
        tiles(st.cat, w)
    } else {
        let mut v: Vec<Tile> = Vec::new();
        for ci in 0..CATS.len() {
            for t in tiles(ci, w) {
                if t.name.to_lowercase().contains(&q) && !v.iter().any(|x| x.entry == t.entry && x.name == t.name) {
                    v.push(t);
                }
            }
        }
        v
    };
    if list.is_empty() {
        let msg = if !q.is_empty() {
            "Nichts gefunden."
        } else if st.cat == C_IMAGES {
            "Im Dokument gibt es noch keine Bilder. Füge zuerst ein Bild ein, dann kannst du es hier wiederverwenden."
        } else {
            "Hier gibt es nichts."
        };
        widgets::hint(ui, msg);
    }
    if ro && !list.is_empty() {
        widgets::hint(ui, "Das Dokument ist schreibgeschützt.");
    }

    let gap = sp::S;
    let avail = ui.available_width();
    let cols = (((avail + gap) / (TILE + gap)).floor() as usize).max(1);
    let tw = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(40.0);
    let mut pick: Option<Entry> = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for row in list.chunks(cols) {
            ui.horizontal(|ui| {
                for t in row {
                    let (rect, resp) = ui.allocate_exact_size(vec2(tw, TILE), if ro { Sense::hover() } else { Sense::click() });
                    if ui.is_rect_visible(rect) {
                        paint_tile(ui, &mut st, w, rect, resp.hovered() || resp.has_focus(), !ro, t);
                    }
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !ro, &t.name));
                    if resp.on_hover_text(format!("{} einfügen", t.name)).clicked() {
                        pick = Some(t.entry.clone());
                    }
                }
            });
        }
    });
    w.side.gallery = st;
    if let Some(e) = pick {
        insert(w, sh, &ctx, &e);
    }
}
