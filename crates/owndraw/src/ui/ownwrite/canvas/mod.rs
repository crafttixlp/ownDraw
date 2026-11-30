//! Dokumentansicht: Seiten zeichnen, Schreibmarke, Auswahl, Zeiger (Maus, Finger, Stift), Tastatur- und IME-Eingabe.
//!
//! Aufbau: `mod.rs` Zustand, Seitenanordnung, Maßstab und Rollen; `paint.rs` zeichnet Seiten, Objekte und alles
//! darüber (Auswahl, Schreibmarke, Griffe, Kommentarspalte); `input.rs` verarbeitet Zeiger und Tastatur.
//! Gezeichnet wird mit denselben Maßen wie im PDF (`owndraw_core::ownwrite::render`): Text Zeichen für Zeichen nach
//! `fonts::advance`, damit Schreibmarke und Text genau übereinanderliegen.

pub(super) mod forms;
mod input;
mod paint;
mod tplus;

use super::{Writer, ZoomMode};
use crate::app::Shared;
use egui::{FontFamily, FontId, Pos2, Rect, Vec2};
use owndraw_core::ownwrite::fonts::FontKey;
use owndraw_core::ownwrite::Pos;
use std::collections::HashMap;

/// Abstand zwischen den Seiten (Bildschirmpunkte).
const GAP: f32 = 16.0;
/// Breite der Kommentarspalte (Bildschirmpunkte).
const SIDE_W: f32 = 236.0;
/// Bildschirmpunkte je pt bei 100 % (96 dpi).
const PX_PER_PT: f32 = 96.0 / 72.0;

/// Laufendes Ziehen mit Maus oder Finger.
#[derive(Clone, Debug)]
pub(crate) enum Drag {
    /// Text markieren; `unit` 0 = Zeichen, 1 = Wort, 2 = Absatz, 3 = Satz; `base` = zuerst markierter Bereich.
    Text { unit: u8, base: (Pos, Pos) },
    /// Blockauswahl aufziehen (Seite und Startpunkt in pt).
    Block { page: usize, x: f32, y: f32 },
    /// Markierten Text ziehen (verschieben, mit Strg kopieren); `moving` erst nach ein paar Punkten Bewegung.
    DropText { start: Pos2, moving: bool, copy: bool },
    /// Objekt verschieben (startet erst nach ein paar Punkten Bewegung). `base` = Rahmen-x/y bei Versatz 0.
    Move { id: u32, start: Pos2, moving: bool, base: Option<(f32, f32)>, as_char: bool },
    /// Größe ändern an Griff `h` (0..8: Ecken oben links, oben rechts, unten rechts, unten links, dann Kanten oben,
    /// rechts, unten, links). `r0` = Rahmen beim Start (pt), `base` wie bei `Move`.
    Resize { id: u32, h: u8, start: Pos2, r0: owndraw_core::ownwrite::layout::Rect, base: Option<(f32, f32)>, begun: bool },
    /// Drehen um die Mitte `c` (Bildschirm).
    Rotate { id: u32, c: Pos2, rot0: f32, a0: f32, begun: bool },
    /// Zuschneiden an Griff `h`.
    Crop { id: u32, h: u8, start: Pos2, crop0: [f32; 4], w: f32, h0: f32, begun: bool },
    /// Spaltengrenze einer Tabelle; `last` = letzte x-Position in pt.
    Col { story: u32, b: usize, edge: usize, last: f32 },
    /// Zeilengrenze; `top` = Oberkante der Zeile in pt.
    Row { story: u32, b: usize, r: usize, top: f32 },
    /// Rahmen oder Form aufziehen: Startpunkt auf Seite `page` in pt.
    Draw { page: usize, x: f32, y: f32, start: Pos2 },
    /// Griff des letzten Kurvenpunkts ziehen.
    PolyHandle,
    /// Gelben Ziehpunkt einer Form ziehen.
    Adj { id: u32 },
    /// Knoten oder Griff eines Pfads ziehen (`which`: 0 Knoten, 1 Griff davor, 2 Griff danach).
    Node { id: u32, idx: usize, which: u8 },
    /// Anfasser einer Auswahl (Finger): `end` = das Ende der Schreibmarke wird gezogen, sonst der Anker.
    Handle { end: bool },
    /// Steuerelement im Entwurfsmodus: Verschieben (Modus 0) bzw. Größe ändern (1 Ecke, 2 Breite, 3 Höhe); `w0`/`h0` = Größe
    /// beim Start (pt).
    Ctl { pos: owndraw_core::ownwrite::Pos, start: egui::Pos2, mode: u8, w0: f32, h0: f32, moving: bool },
}

/// Zustand der Dokumentansicht.
#[derive(Default)]
pub struct State {
    /// Oberste sichtbare Seite (0-basiert); liest die Statusleiste und „Nächste/Vorherige Seite“.
    pub top_page: usize,
    started: bool,
    /// Letzte Eingabe kam vom Finger.
    pub(crate) touch: bool,
    /// Umrechnung egui-Schriftgröße → Dokumentschrift (gleiche Breite wie im Satz).
    fscale: Option<f32>,
    /// Rastertexturen der Objekte: ID → (Schlüssel, Textur).
    tex: HashMap<u32, (u64, egui::TextureHandle)>,
    /// Texturen der Flächen (Verlauf, Bild, Muster, Schraffur): Schlüssel aus Fläche und Größe.
    fill_tex: HashMap<u64, egui::TextureHandle>,
    /// Dekodierte Bilder nach Dateiname (`None` = nicht lesbar).
    imgs: HashMap<String, Option<egui::TextureHandle>>,
    /// Rastertexturen gedrehter Gruppen: (Seite, Gruppe) → (Schlüssel, Textur, ungedrehtes Rechteck).
    rot_tex: HashMap<(usize, usize), (u64, egui::TextureHandle, owndraw_core::ownwrite::layout::Rect)>,
    /// Rechtschreibung je Absatz: Text → falsche Wörter.
    spell: HashMap<(u32, usize), (String, Vec<(usize, usize)>)>,
    pub(crate) drag: Option<Drag>,
    /// Zeit der letzten Eingabe (Schreibmarke sofort sichtbar).
    blink: f64,
    last_cur: (Pos, u64),
    /// Rollziel für das nächste Bild (Inhaltskoordinaten).
    scroll_to: Option<Vec2>,
    /// Zusätzlich rollen (Ziehen am Rand).
    scroll_by: Vec2,
    /// Sichtbarer Bereich des letzten Bilds in Inhaltskoordinaten.
    vp: Option<Rect>,
    /// Inhaltsursprung des letzten Bilds auf dem Bildschirm.
    origin: Pos2,
    /// Mehrfachklick: Zeit, Ort, Anzahl.
    clicks: (f64, Pos2, u8),
    last_k: f32,
    /// Kärtchen der Kommentarspalte aus dem letzten Bild.
    cards: Vec<(u32, Rect)>,
}

/// Meldet die Dokumentschriften bei egui an (einmal; wirksam ab dem nächsten Bild).
pub fn ensure_fonts(ctx: &egui::Context) {
    sync_user_fonts(ctx);
    let want = FontFamily::Name(FontKey::default().id().into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&want)) {
        return;
    }
    for k in FontKey::all() {
        ctx.add_font(egui::epaint::text::FontInsert::new(
            &k.id(),
            egui::FontData::from_static(k.data()),
            vec![egui::epaint::text::InsertFontFamily { family: FontFamily::Name(k.id().into()), priority: egui::epaint::text::FontPriority::Highest }],
        ));
    }
    // Ausweichschriften für Hebräisch und Arabisch direkt hinter jeder Dokumentschrift (passender Schnitt zuerst)
    for s in owndraw_core::ownwrite::fonts::ScriptFont::all() {
        let low = egui::epaint::text::FontPriority::Lowest;
        let mut fams: Vec<_> = FontKey::all().into_iter().filter(|k| k.bold == s.bold()).map(|k| egui::epaint::text::InsertFontFamily { family: FontFamily::Name(k.id().into()), priority: low }).collect();
        if !s.bold() {
            // auch in Eingabefeldern der Oberfläche lesbar
            fams.push(egui::epaint::text::InsertFontFamily { family: FontFamily::Proportional, priority: low });
            fams.push(egui::epaint::text::InsertFontFamily { family: FontFamily::Monospace, priority: low });
        }
        ctx.add_font(egui::epaint::text::FontInsert::new(s.id(), egui::FontData::from_static(s.data()), fams));
    }
}

/// Hängt die vom Benutzer geladenen Schriften (Extras ▸ Optionen ▸ Schriftarten) als letzte Ausweichschriften an jede
/// Dokumentschrift an; läuft bei jeder Änderung der Liste neu (erst wenn die Dokumentschriften selbst angemeldet sind).
fn sync_user_fonts(ctx: &egui::Context) {
    let gen = owndraw_core::ownwrite::fonts::user_generation();
    let id = egui::Id::new("w-userfont-gen");
    if ctx.data(|d| d.get_temp::<u64>(id)).unwrap_or(1) == gen || !fonts_ready(ctx) {
        return;
    }
    let mut defs = ctx.fonts(|f| f.definitions().clone());
    defs.font_data.retain(|k, _| !k.starts_with("userfont-"));
    for list in defs.families.values_mut() {
        list.retain(|n| !n.starts_with("userfont-"));
    }
    for (i, (_, data)) in owndraw_core::ownwrite::fonts::user_fonts().into_iter().enumerate() {
        let key = format!("userfont-{gen}-{i}");
        defs.font_data.insert(key.clone(), std::sync::Arc::new(egui::FontData::from_static(data)));
        for k in FontKey::all() {
            if let Some(list) = defs.families.get_mut(&FontFamily::Name(k.id().into())) {
                list.push(key.clone());
            }
        }
    }
    ctx.set_fonts(defs);
    ctx.data_mut(|d| d.insert_temp(id, gen));
}

/// Sind alle Dokumentschriften schon bei egui bekannt (ab dem zweiten Bild)?
fn fonts_ready(ctx: &egui::Context) -> bool {
    let want: Vec<FontFamily> = FontKey::all().into_iter().map(|k| FontFamily::Name(k.id().into())).collect();
    ctx.fonts(|f| want.iter().all(|w| f.definitions().families.contains_key(w)))
}

/// egui-Schrift zu einer Dokumentschrift.
pub fn font_id(k: FontKey, size: f32) -> FontId {
    FontId::new(size.max(1.0), FontFamily::Name(k.id().into()))
}

/// Ordnet Seiten an (Größen in pt, Maßstab `k` Bildschirmpunkte je pt). `mode`: 0 = untereinander, 1 = so viele
/// nebeneinander wie in `avail_w` passen, 2 = Buch (Seite 1 rechts allein, dann Paare). `side` = Platz rechts neben
/// jeder Reihe (Kommentarspalte). Liefert die Seitenrechtecke relativ zum Inhaltsursprung und die Inhaltsgröße.
pub fn arrange(sizes: &[(f32, f32)], k: f32, avail_w: f32, mode: i32, gap: f32, side: f32) -> (Vec<Rect>, Vec2) {
    let px: Vec<Vec2> = sizes.iter().map(|(w, h)| Vec2::new(w.max(1.0) * k, h.max(1.0) * k)).collect();
    let maxw = px.iter().map(|v| v.x).fold(0.0f32, f32::max);
    // Reihen bilden
    let mut rows: Vec<Vec<usize>> = Vec::new();
    match mode {
        1 => {
            let room = (avail_w - 2.0 * gap - side).max(1.0);
            let mut cur: Vec<usize> = Vec::new();
            let mut wsum = 0.0;
            for (i, v) in px.iter().enumerate() {
                let add = if cur.is_empty() { v.x } else { wsum + gap + v.x };
                if !cur.is_empty() && add > room {
                    rows.push(std::mem::take(&mut cur));
                    wsum = v.x;
                } else {
                    wsum = add;
                }
                cur.push(i);
            }
            if !cur.is_empty() {
                rows.push(cur);
            }
        }
        2 => {
            if !px.is_empty() {
                rows.push(vec![0]);
            }
            let mut i = 1;
            while i < px.len() {
                rows.push(if i + 1 < px.len() { vec![i, i + 1] } else { vec![i] });
                i += 2;
            }
        }
        m if m >= 10 => {
            let n = (m - 10).max(1) as usize;
            rows = (0..px.len()).step_by(n).map(|a| (a..(a + n).min(px.len())).collect()).collect();
        }
        _ => rows = (0..px.len()).map(|i| vec![i]).collect(),
    }
    let row_w = |r: &Vec<usize>| -> f32 {
        if mode == 2 {
            2.0 * maxw
        } else {
            r.iter().map(|i| px[*i].x).sum::<f32>() + gap * r.len().saturating_sub(1) as f32
        }
    };
    let widest = rows.iter().map(row_w).fold(0.0f32, f32::max);
    let cw = avail_w.max(widest + 2.0 * gap + side);
    let mut out = vec![Rect::NOTHING; px.len()];
    let mut y = gap;
    for r in &rows {
        let h = r.iter().map(|i| px[*i].y).fold(0.0f32, f32::max);
        if mode == 2 {
            let spine = ((cw - side) / 2.0).max(gap + maxw);
            for i in r {
                let v = px[*i];
                // ungerade Nummern (Index gerade) rechts, gerade links
                let x = if *i % 2 == 0 { spine } else { spine - v.x };
                out[*i] = Rect::from_min_size(Pos2::new(x, y), v);
            }
        } else {
            let mut x = ((cw - side - row_w(r)) / 2.0).max(gap);
            for i in r {
                let v = px[*i];
                out[*i] = Rect::from_min_size(Pos2::new(x, y), v);
                x += v.x + gap;
            }
        }
        y += h + gap;
    }
    (out, Vec2::new(cw, y.max(gap)))
}

/// Sichtbarer Bereich einer Seite bei „Leerraum ausblenden“ (pt): ab der Oberkante des Textbereichs bis zum Ende
/// des Inhalts darin (mindestens eine Zeile hoch).
pub fn page_crop(pg: &owndraw_core::ownwrite::layout::Page) -> (f32, f32) {
    use owndraw_core::ownwrite::layout::Item;
    let top = pg.body.y.max(0.0);
    let limit = pg.body.bottom().min(pg.h);
    let mut bot = top;
    for it in &pg.items {
        let (y0, y1) = match it {
            Item::Fill { r, .. } | Item::Area { r, .. } => (r.y, r.bottom()),
            Item::Line(l) => (l.y, l.y + l.h),
            Item::Frame(f) => (f.r.y, f.r.bottom()),
            Item::Inline(i) => (i.r.y, i.r.bottom()),
            Item::Stroke { y0, y1, .. } => (y0.min(*y1), y0.max(*y1)),
            _ => continue,
        };
        if y1.is_finite() && y0 < limit && y1 > top {
            bot = bot.max(y1.min(limit));
        }
    }
    let bot = (bot + 4.0).min(limit).max((top + 24.0).min(pg.h));
    (top, bot.max(top + 1.0))
}

/// Zeichnet die Dokumentansicht in den übrigen Platz und verarbeitet die Eingabe.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let mut st = std::mem::take(&mut w.canvas);
    show_inner(w, &mut st, ui, sh);
    w.canvas = st;
}

fn show_inner(w: &mut Writer, st: &mut State, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    forms::popup(w, &ctx, sh);
    let avail = ui.available_rect_before_wrap();
    forms::nav_bar(w, &ctx, sh, avail);
    super::objekte::media_panel(w, &ctx, sh, avail);
    let narrow = super::narrow(&ctx);
    // Zwei-Finger-Spreizen / Strg+Mausrad: um den Zeiger zoomen
    let zd = ui.input(|i| i.zoom_delta());
    let mut zoom_anchor = None;
    if (zd - 1.0).abs() > 1e-4 {
        if let Some(p) = ui.input(|i| i.pointer.hover_pos()).filter(|p| avail.contains(*p)) {
            if !w.geo.pages.is_empty() {
                let (pg, x, y) = w.geo.to_page(p);
                zoom_anchor = Some((pg, x, y, p));
            }
            w.set_zoom(w.view.zoom * zd);
        }
    }
    let sizes: Vec<(f32, f32)> = w.layout().pages.iter().map(|p| (p.w, p.h)).collect();
    let web = w.view.web;
    let gap = if web { 0.0 } else if narrow { 8.0 } else { GAP };
    let side = if w.view.show_comments && !w.d.comments.is_empty() && !web { if narrow { 0.0 } else { SIDE_W } } else { 0.0 };
    // Maßstab
    let refp = st.top_page.min(sizes.len().saturating_sub(1));
    let (pw, ph) = sizes.get(refp).copied().unwrap_or((595.0, 842.0));
    if !st.started && narrow && w.view.zoom_mode == ZoomMode::Manual && pw * w.view.zoom * PX_PER_PT > avail.width() {
        w.view.zoom_mode = ZoomMode::Width;
    }
    let room_w = (avail.width() - 2.0 * gap - side - 14.0).max(40.0);
    let room_h = (avail.height() - 2.0 * gap).max(40.0);
    let fit = match w.view.zoom_mode {
        _ if web => None,
        ZoomMode::Manual => None,
        ZoomMode::Page => Some((room_w / pw).min(room_h / ph)),
        ZoomMode::Width => Some(room_w / pw),
        ZoomMode::Optimal => {
            let bw = w.lay().pages.get(refp).map(|p| p.body.w).filter(|v| *v > 20.0).unwrap_or(pw);
            Some(room_w / (bw + 24.0))
        }
    };
    if let Some(k) = fit {
        w.view.zoom = (k / PX_PER_PT).clamp(0.2, 6.0);
    }
    let k = w.view.zoom * PX_PER_PT;
    // Weblayout: Satzbreite folgt der Fensterbreite
    if web {
        let want = ((avail.width() - 14.0) / k).clamp(60.0, 20000.0);
        if (want - w.view.web_w).abs() > 1.0 {
            w.view.web_w = want;
            w.relayout();
            ctx.request_repaint();
        }
    }
    // -1 = automatisch (so viele Seiten nebeneinander, wie passen); mit fester Spaltenzahl ab 10 (10 + Spalten)
    let mode = if web {
        0
    } else if w.view.page_view == 1 && w.view.page_cols > 0 {
        10 + w.view.page_cols.min(8) as i32
    } else if w.view.page_view < 0 {
        1
    } else {
        w.view.page_view
    };
    // Leerraum ausblenden: je Seite nur der Bereich von der Textoberkante bis zum Ende des Inhalts
    let crop: Option<Vec<(f32, f32)>> = (w.view.hide_ws && !web && mode == 0).then(|| w.lay().pages.iter().map(page_crop).collect());
    let gap = if crop.is_some() { gap.min(4.0) } else { gap };
    let (rects, vis, content) = match &crop {
        Some(cr) => {
            let vs: Vec<(f32, f32)> = sizes.iter().zip(cr.iter()).map(|((pw, _), (t, b))| (*pw, (b - t).max(1.0))).collect();
            let (vis, content) = arrange(&vs, k, avail.width(), 0, gap, side);
            let full = vis.iter().zip(cr.iter()).zip(sizes.iter()).map(|((v, (t, _)), (pw, ph))| Rect::from_min_size(Pos2::new(v.min.x, v.min.y - t * k), Vec2::new(pw * k, ph * k))).collect();
            (full, vis, content)
        }
        None => {
            let (r, c) = arrange(&sizes, k, avail.width(), mode, gap, side);
            (r, Vec::new(), c)
        }
    };
    // Rollziele
    let vp_size = avail.size();
    if let Some((pg, x, y, p)) = zoom_anchor {
        if let Some(r) = rects.get(pg) {
            let inside = r.min + Vec2::new(x * k, y * k);
            st.scroll_to = Some(inside.to_vec2() - (p - avail.min));
        }
    }
    if w.view.zoom_mode == ZoomMode::Optimal && (st.last_k - k).abs() > 1e-3 {
        if let (Some(r), Some(pg)) = (rects.get(refp), w.lay().pages.get(refp)) {
            let cx = r.min.x + (pg.body.x + pg.body.w / 2.0) * k;
            st.scroll_to = Some(Vec2::new(cx - vp_size.x / 2.0, st.scroll_to.map(|v| v.y).unwrap_or(st.vp.map_or(0.0, |v| v.min.y))));
        }
    }
    st.last_k = k;
    if let Some(pg) = w.goto_page.take() {
        if let Some(r) = rects.get(pg) {
            st.scroll_to = Some(Vec2::new(st.vp.map_or(0.0, |v| v.min.x).max(0.0), (r.min.y - gap).max(0.0)));
        }
    }
    if w.reveal {
        w.reveal = false;
        let cur = w.cur;
        if let Some(c) = w.layout().caret(cur) {
            if let Some(r) = rects.get(c.page) {
                let a = r.min + Vec2::new(c.x * k, c.y * k);
                let cr = Rect::from_min_size(a, Vec2::new(2.0, c.h * k)).expand2(Vec2::new(32.0, 24.0));
                let vp = st.vp.filter(|v| v.is_positive()).unwrap_or(Rect::from_min_size(Pos2::ZERO, vp_size));
                let mut off = st.scroll_to.unwrap_or(vp.min.to_vec2());
                let view = Rect::from_min_size(off.to_pos2(), vp_size);
                if cr.top() < view.top() {
                    off.y = cr.top();
                } else if cr.bottom() > view.bottom() {
                    off.y = cr.bottom() - vp_size.y;
                }
                if cr.left() < view.left() {
                    off.x = cr.left();
                } else if cr.right() > view.right() {
                    off.x = cr.right() - vp_size.x;
                }
                if off != vp.min.to_vec2() {
                    st.scroll_to = Some(off.max(Vec2::ZERO));
                }
            }
        }
    }
    if st.scroll_by != Vec2::ZERO {
        let base = st.scroll_to.unwrap_or(st.vp.map_or(Vec2::ZERO, |v| v.min.to_vec2()));
        st.scroll_to = Some((base + st.scroll_by).max(Vec2::ZERO));
        st.scroll_by = Vec2::ZERO;
    }
    // Finger oder Maus?
    let (touch_ev, mouse_ev) = ui.input(|i| (i.events.iter().any(|e| matches!(e, egui::Event::Touch { .. })) || i.any_touches(), i.events.iter().any(|e| matches!(e, egui::Event::PointerMoved(_)))));
    if touch_ev || sh.platform.is_touch() || crate::platform::touch_pointer() {
        st.touch = true;
    } else if mouse_ev && st.drag.is_none() {
        st.touch = false;
    }
    let mut sa = egui::ScrollArea::both().id_salt("w-canvas-scroll").auto_shrink([false, false]);
    if let Some(o) = st.scroll_to.take() {
        let max = (content - vp_size).max(Vec2::ZERO);
        sa = sa.scroll_offset(o.min(max).max(Vec2::ZERO));
    }
    if st.drag.is_some() && !st.touch {
        sa = sa.scroll_source(egui::containers::scroll_area::ScrollSource { drag: egui::containers::scroll_area::DragScroll::Never, ..Default::default() });
    }
    sa.show_viewport(ui, |ui, vp| {
        let origin = ui.max_rect().min;
        st.vp = Some(vp);
        st.origin = origin;
        let pages: Vec<Rect> = rects.iter().map(|r| r.translate(origin.to_vec2())).collect();
        let vis: Vec<Rect> = vis.iter().map(|r| r.translate(origin.to_vec2())).collect();
        w.geo = super::Geo { k, view: ui.clip_rect(), pages, vis };
        // oberste sichtbare Seite
        st.top_page = rects.iter().position(|r| r.max.y > vp.min.y + 4.0).unwrap_or(0).min(rects.len().saturating_sub(1));
        let rect = Rect::from_min_size(origin, content.max(vp.size()));
        ui.allocate_rect(rect, egui::Sense::hover());
        input::run(w, st, ui, sh, rect, gap, side);
    });
    st.started = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    const A4: (f32, f32) = (595.0, 842.0);

    #[test]
    fn leerraum_ausblenden_und_weblayout() {
        let mut w = Writer::open(super::super::demo::sample(true), None);
        let lay = w.layout().clone();
        for pg in &lay.pages {
            let (t, b) = page_crop(pg);
            assert!(t >= pg.body.y - 0.01 && b <= pg.body.bottom() + 0.01 && b > t, "{t} {b}");
        }
        // Weblayout: der Satz folgt der eingestellten Breite, Druck behält die Seiten
        w.view.web = true;
        w.view.web_w = 300.0;
        w.relayout();
        let n = w.layout().pages.len();
        assert_eq!(n, 1);
        assert_eq!(w.layout().pages[0].w, 300.0);
        assert_eq!(w.print_layout().pages.len(), lay.pages.len());
    }

    #[test]
    fn einzelseiten_untereinander_mittig() {
        let (r, size) = arrange(&[A4, A4, A4], 1.0, 1000.0, 0, 16.0, 0.0);
        assert_eq!(r.len(), 3);
        assert!((r[0].center().x - 500.0).abs() < 0.01, "mittig");
        assert_eq!(r[0].min.y, 16.0);
        assert!((r[1].min.y - (16.0 + 842.0 + 16.0)).abs() < 0.01);
        assert_eq!(r[0].min.x, r[2].min.x);
        assert!((size.y - (16.0 * 4.0 + 842.0 * 3.0)).abs() < 0.01);
        assert_eq!(size.x, 1000.0);
        // zu schmal: Inhalt wird breiter als der Platz
        let (r, size) = arrange(&[A4], 2.0, 300.0, 0, 16.0, 0.0);
        assert_eq!(r[0].min.x, 16.0);
        assert!((size.x - (1190.0 + 32.0)).abs() < 0.01);
        // Kommentarspalte: Seite rückt nach links, Platz rechts bleibt frei
        let (r, _) = arrange(&[A4], 1.0, 1000.0, 0, 16.0, 200.0);
        assert!(r[0].max.x <= 800.0 && r[0].min.x >= 16.0);
    }

    #[test]
    fn mehrere_nebeneinander() {
        let (r, _) = arrange(&[A4; 5], 0.5, 1000.0, 1, 16.0, 0.0);
        // 297,5 breit: drei passen in 1000 − 32
        assert_eq!(r[0].min.y, r[2].min.y);
        assert!(r[3].min.y > r[2].min.y);
        assert!(r[1].min.x > r[0].max.x && r[2].min.x > r[1].max.x);
        // mindestens eine Seite je Reihe, auch wenn sie nicht passt
        let (r, _) = arrange(&[A4; 2], 3.0, 500.0, 1, 16.0, 0.0);
        assert!(r[1].min.y > r[0].max.y);
    }

    #[test]
    fn buchansicht() {
        let (r, _) = arrange(&[A4; 4], 1.0, 1400.0, 2, 16.0, 0.0);
        let spine = 700.0;
        assert!((r[0].min.x - spine).abs() < 0.01, "Seite 1 rechts");
        assert!((r[1].max.x - spine).abs() < 0.01 && (r[2].min.x - spine).abs() < 0.01, "Paar 2|3");
        assert_eq!(r[1].min.y, r[2].min.y);
        assert!(r[1].min.y > r[0].max.y);
        assert!((r[3].max.x - spine).abs() < 0.01 && r[3].min.y > r[1].max.y, "Seite 4 links");
    }

    #[test]
    fn bildschirm_und_seite() {
        let (r, _) = arrange(&[A4, A4], 1.5, 1200.0, 0, 16.0, 0.0);
        let o = Pos2::new(10.0, 50.0);
        let geo = crate::ui::ownwrite::Geo { k: 1.5, view: Rect::EVERYTHING, pages: r.iter().map(|r| r.translate(o.to_vec2())).collect(), vis: Vec::new() };
        for (pg, x, y) in [(0usize, 100.0f32, 200.0f32), (1, 590.0, 5.0)] {
            let s = geo.to_screen(pg, x, y);
            let (p2, x2, y2) = geo.to_page(s);
            assert_eq!(p2, pg);
            assert!((x2 - x).abs() < 1e-3 && (y2 - y).abs() < 1e-3);
        }
        // zwischen zwei Seiten: nächstgelegene
        let mid = Pos2::new(geo.pages[0].center().x, geo.pages[0].max.y + 3.0);
        assert_eq!(geo.to_page(mid).0, 0);
        let rr = geo.rect(1, &owndraw_core::ownwrite::layout::Rect::new(10.0, 20.0, 100.0, 50.0));
        assert!((rr.width() - 150.0).abs() < 1e-3 && (rr.min.y - (geo.pages[1].min.y + 30.0)).abs() < 1e-3);
    }

    /// Bildschirmfoto der Ansicht mit dem Beispieldokument (von Hand: `cargo test … ansicht_bild -- --ignored`).
    #[test]
    #[ignore]
    fn ansicht_bild() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let mut w = Writer::open(super::super::demo::sample(true), None);
        w.demo_side = Some(false);
        if let Some((a, b)) = owndraw_core::ownwrite::find::find_all(&w.d, "Statik, Kosten und Zeitplan", &Default::default()).first().copied() {
            w.select(a, b);
        }
        w.view.marks = std::env::var("CANVAS_MARKS").is_ok();
        if let Ok(z) = std::env::var("CANVAS_ZOOM") {
            w.set_zoom(z.parse().unwrap_or(1.0));
        }
        if let Ok(m) = std::env::var("CANVAS_MODE") {
            w.view.page_view = m.parse().unwrap_or(0);
        }
        if std::env::var("CANVAS_FRAME").is_ok() {
            if let Some(id) = w.d.frames.keys().next().copied() {
                w.select_frame(id);
            }
        }
        let page: Option<usize> = std::env::var("CANVAS_PAGE").ok().and_then(|s| s.parse().ok());
        let ctx = egui::Context::default();
        crate::style::apply(&ctx, &app.sh.settings);
        let (pw, ph) = (1400usize, 1000usize);
        let mut painter = crate::softraster::SoftPainter::new();
        for frame in 0..8 {
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(pw as f32, ph as f32))), time: Some(frame as f64 * 0.1), focused: true, ..Default::default() };
            if frame == 3 {
                w.goto_page = page;
            }
            app.sh.now = frame as f64 * 0.1;
            let out = ctx.run_ui(raw, |ui| {
                ensure_fonts(ui.ctx());
                egui::CentralPanel::default().frame(egui::Frame::new().fill(crate::style::c(0xFFEEF0F4))).show(ui, |ui| show(&mut w, ui, &mut app.sh));
            });
            let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
            let mut delta = out.textures_delta;
            painter.invalidate();
            painter.paint(pw, ph, egui::Color32::from_gray(200), &prims, 1.0, &mut delta);
        }
        let mut img = image::RgbaImage::new(pw as u32, ph as u32);
        for (i, px) in painter.pixels().iter().enumerate() {
            img.put_pixel((i % pw) as u32, (i / pw) as u32, image::Rgba(*px));
        }
        let path = std::env::var("CANVAS_PNG").unwrap_or_else(|_| "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad/canvas.png".into());
        img.save(&path).unwrap();
        assert!(!w.geo.pages.is_empty(), "Seiten angeordnet");
    }
}
