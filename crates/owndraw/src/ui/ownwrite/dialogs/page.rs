//! Dialoge: Seitenvorlage, Spalten, Bereiche, Titelseite, Wasserzeichen, Umbruch, Seitennummern, Fuß-/Endnoten-Einstellungen, Maßstab, Gehe zu Seite.
//!
//! Jeder Dialog arbeitet auf einer Kopie der Werte und schreibt erst bei „OK“ (ein Rückgängig-Schritt über `w.apply`).
//! Die eigentlichen Änderungen am Dokument stecken in freien Funktionen (`apply_*`), die ohne Oberfläche testbar sind.

use super::super::widgets::{self, Done};
use super::super::{Cmd, Dialog, Edit, Writer, ZoomMode};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui};
use owndraw_core::ownwrite::notes::{self, HfSlot};
use owndraw_core::ownwrite::numbering::format_num;
use owndraw_core::ownwrite::style::PageStyle;
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{edit, templates};
use owndraw_core::ownwrite::{Align as TAlign, Attr, Block, Break, BreakClear, Columns, GridMode, Doc, Field, GutterPos, HeaderFooter, Inline, NumKind, PageLayout, VAlign, PageProps, Para, ParaProps, Pos, Section, BODY, LINE_BREAK, TextDir};
use std::sync::Arc;

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    match c {
        Cmd::PageDialog => {
            let name = w.cur_page_style();
            let ps = w.d.styles.page_or_default(&name);
            let names = styleops::names(&w.d, StyleKind::Page);
            let paras = styleops::names(&w.d, StyleKind::Para);
            Some(Box::new(PageDialog { orig: ps.clone(), ps, tab: 1, names, paras }))
        }
        Cmd::Columns => {
            let name = w.cur_page_style();
            let cols = w.d.styles.page_or_default(&name).p.cols;
            let sec = if w.cur.s == BODY { notes::section_at(&w.d, w.cur) } else { None };
            let target = if sec.is_some() { 2 } else { 0 };
            Some(Box::new(ColumnsDialog { cols, target, sec, style: name, body: w.cur.s == BODY }))
        }
        Cmd::Section => {
            if w.cur.s != BODY {
                sh.toast("Bereiche gibt es nur im Haupttext.");
                return None;
            }
            let names = w.d.sections.values().map(|s| s.name.clone()).collect();
            Some(Box::new(SectionDialog { sec: Section::default(), tab: 0, names }))
        }
        Cmd::Sections => {
            if w.d.sections.is_empty() {
                sh.toast("Das Dokument hat noch keine Bereiche (Einfügen ▸ Bereich).");
                return None;
            }
            let items: Vec<(u32, Section)> = w.d.sections.iter().map(|(i, s)| (*i, s.clone())).collect();
            let at = if w.cur.s == BODY { notes::section_at(&w.d, w.cur) } else { None };
            let sel = at.and_then(|id| items.iter().position(|(i, _)| *i == id)).unwrap_or(0);
            Some(Box::new(SectionsDialog { items, removed: Vec::new(), deleted: Vec::new(), sel, tab: 0 }))
        }
        Cmd::TitlePage => {
            let pages = w.layout().pages.len().max(1) as i32;
            let names = styleops::names(&w.d, StyleKind::Page);
            let title = if w.d.meta.title.is_empty() { "Titel".to_string() } else { w.d.meta.title.clone() };
            let author = if w.d.meta.author.is_empty() { w.author.clone() } else { w.d.meta.author.clone() };
            Some(Box::new(TitlePageDialog { o: TitleOpts { convert: false, count: 1, at_start: true, page_n: 2.min(pages as usize), restart: true, number: 1, style: "Erste Seite".into(), title, sub: String::new(), author, date: String::new() }, names, pages }))
        }
        Cmd::Watermark => Some(Box::new(WatermarkDialog { wm: w.d.set.watermark.clone(), orig: w.d.set.watermark.clone() })),
        Cmd::BreakDialog => {
            let names = styleops::names(&w.d, StyleKind::Page);
            Some(Box::new(BreakDialog { kind: BreakKind::Page, clear: BreakClear::None, style: String::new(), change_no: false, number: 1, names, body: w.cur.s == BODY }))
        }
        Cmd::PageNumbers => {
            let name = w.cur_page_style();
            let ps = w.d.styles.page_or_default(&name);
            let footer = !(ps.p.header.on && !ps.p.footer.on);
            Some(Box::new(PageNumbersDialog { o: PnOpts { footer, align: TAlign::Center, kind: num_idx(&ps.p.num), x_of_y: false, skip_first: false, outer: false }, style: name }))
        }
        Cmd::NoteSettings => Some(Box::new(NoteSettingsDialog { foot: w.d.set.footnotes.clone(), end: w.d.set.endnotes.clone(), orig: (w.d.set.footnotes.clone(), w.d.set.endnotes.clone()), tab: 0, paras: styleops::names(&w.d, StyleKind::Para), chars: styleops::names(&w.d, StyleKind::Char), pages: styleops::names(&w.d, StyleKind::Page) })),
        Cmd::ZoomDialog => {
            let v = &w.view;
            let kind = match v.zoom_mode {
                ZoomMode::Optimal => ZKind::Optimal,
                ZoomMode::Page => ZKind::Page,
                ZoomMode::Width => ZKind::Width,
                ZoomMode::Manual if (v.zoom - 1.0).abs() < 0.005 => ZKind::Hundred,
                ZoomMode::Manual => ZKind::Custom,
            };
            Some(Box::new(ZoomDialog { kind, zoom: v.zoom, page_view: v.page_view, cols: v.page_cols as i32 }))
        }
        Cmd::GotoPage => {
            let max = w.layout().pages.len().max(1) as i32;
            let n = (w.cur_page() as i32 + 1).clamp(1, max);
            Some(Box::new(GotoPageDialog { n, max, first: true }))
        }
        _ => None,
    }
}

// ------------------------------------------------------------------------------------------------ Gemeinsames

/// 1 cm in pt.
const CM: f32 = 28.3465;

/// Dialogbreite: Wunschbreite, am Handy die ganze Breite.
fn dlg_w(ctx: &egui::Context, want: f32) -> f32 {
    if super::super::narrow(ctx) {
        ctx.content_rect().width()
    } else {
        want
    }
}

/// Farbknopf auf einer Farbe, bei der 0 „keine“ heißt.
fn col0(ui: &mut Ui, id: &str, v: &mut u32, none: &str) -> bool {
    let mut o = if *v == 0 { None } else { Some(*v) };
    let ch = widgets::color_btn(ui, id, &mut o, none);
    *v = o.unwrap_or(0);
    ch
}

/// Farbknopf auf einer Farbe, die immer gesetzt ist (ohne „keine“).
fn col_set(ui: &mut Ui, id: &str, v: &mut u32) -> bool {
    let mut o = Some(*v);
    let ch = widgets::color_btn(ui, id, &mut o, "");
    if let Some(x) = o {
        *v = x;
    }
    ch
}

/// Zählweisen für Seiten und Noten.
const NUMS: [(usize, &str); 5] = [(0, "1, 2, 3"), (1, "A, B, C"), (2, "a, b, c"), (3, "I, II, III"), (4, "i, ii, iii")];

/// Index der Zählweise in [`NUMS`].
fn num_idx(k: &NumKind) -> usize {
    match k {
        NumKind::AlphaUpper => 1,
        NumKind::AlphaLower => 2,
        NumKind::RomanUpper => 3,
        NumKind::RomanLower => 4,
        _ => 0,
    }
}

/// Zählweise zum Index in [`NUMS`].
fn num_from(i: usize) -> NumKind {
    [NumKind::Arabic, NumKind::AlphaUpper, NumKind::AlphaLower, NumKind::RomanUpper, NumKind::RomanLower][i.min(4)].clone()
}

/// Aufklappliste für die Zählweise.
fn num_combo(ui: &mut Ui, id: &str, k: &mut NumKind) -> bool {
    let mut i = num_idx(k);
    let ch = widgets::combo(ui, id, &mut i, &NUMS);
    if ch {
        *k = num_from(i);
    }
    ch
}

/// Papierformate (Name, Breite, Höhe in pt, hoch).
const FORMATS: [(&str, f32, f32); 6] = [("A3", 841.89, 1190.55), ("A4", 595.28, 841.89), ("A5", 419.53, 595.28), ("B5", 498.9, 708.66), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0)];
const FORMAT_ITEMS: [(usize, &str); 7] = [(0, "A3"), (1, "A4"), (2, "A5"), (3, "B5"), (4, "Letter (US)"), (5, "Legal (US)"), (6, "Benutzerdefiniert")];

/// Index des Papierformats (6 = benutzerdefiniert), Ausrichtung egal.
fn format_idx(p: &PageProps) -> usize {
    let (a, b) = (p.w.min(p.h), p.w.max(p.h));
    FORMATS.iter().position(|(_, w, h)| (w - a).abs() < 1.5 && (h - b).abs() < 1.5).unwrap_or(6)
}

/// Spaltenbreiten wie im Satz: (x, Breite) je Spalte.
fn col_widths(w: f32, n: usize, gap: f32, props: &[f32]) -> Vec<(f32, f32)> {
    let n = n.max(1);
    let gap = gap.max(0.0).min(((w - 20.0 * n as f32) / (n.max(2) - 1) as f32).max(0.0));
    let avail = (w - gap * (n - 1) as f32).max(1.0);
    let ok = props.len() == n && props.iter().all(|v| v.is_finite() && *v > 0.0);
    let sum: f32 = if ok { props.iter().sum() } else { n as f32 };
    let mut x = 0.0;
    (0..n)
        .map(|i| {
            let cw = (avail * if ok { props[i] } else { 1.0 } / sum).max(4.0);
            let r = (x, cw);
            x += cw + gap;
            r
        })
        .collect()
}

/// Malt Textzeilen als graue Striche in `r`.
fn ink_lines(pt: &egui::Painter, r: Rect, step: f32, ink: Color32) {
    let step = step.max(3.0);
    let mut y = r.top() + step * 0.6;
    let mut i = 0;
    while y < r.bottom() - 1.0 {
        let w = if i % 7 == 6 { r.width() * 0.55 } else { r.width() };
        pt.line_segment([pos2(r.left(), y), pos2(r.left() + w, y)], Stroke::new(1.0, ink));
        y += step;
        i += 1;
    }
}

/// Malt den Textbereich mit Spalten und Trennlinien; `k` = Bildschirmpunkte je pt.
fn paint_cols(pt: &egui::Painter, body: Rect, cols: &Columns, k: f32, ink: Color32) {
    let n = (cols.n as usize).clamp(1, 32);
    let ws = col_widths(body.width() / k, n, cols.gap, &cols.widths);
    for (i, (x, cw)) in ws.iter().enumerate() {
        let r = Rect::from_min_size(pos2(body.left() + x * k, body.top()), vec2(cw * k, body.height()));
        ink_lines(pt, r, 11.0 * k, ink);
        if i + 1 < n && cols.sep.visible() {
            let mx = r.right() + (ws[i + 1].0 - x - cw) * k * 0.5;
            let (y0, y1) = cols.sep_span(body.top(), body.bottom());
            pt.line_segment([pos2(mx, y0), pos2(mx, y1)], Stroke::new((cols.sep.w * k).clamp(1.0, 3.0), c(pal().dim)));
        }
    }
}

/// Seitenvorschau (Papier mit Rändern, Kopf-/Fußzeile, Spalten, Umrandung, optional Fußnotenbereich) in einem vertieften Kasten der Höhe `h`.
fn page_preview(ui: &mut Ui, p: &PageProps, h: f32, foot: bool) {
    let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), h));
    let k = ((rect.width() - 20.0) / p.w.max(1.0)).min((rect.height() - 20.0) / p.h.max(1.0)).max(0.01);
    let pr = Rect::from_center_size(rect.center(), vec2(p.w * k, p.h * k));
    pt.rect_filled(pr.translate(vec2(2.0, 3.0)), CornerRadius::ZERO, Color32::from_black_alpha(45));
    let pbg = owndraw_core::ownwrite::Fill::eff(p.bg, &p.fill).approx();
    let paper = if pbg >> 24 != 0 { c(pbg | 0xFF00_0000) } else { Color32::WHITE };
    pt.rect_filled(pr, CornerRadius::ZERO, paper);
    pt.rect_stroke(pr, CornerRadius::ZERO, Stroke::new(1.0, c(pal().line)), StrokeKind::Inside);
    let ink = Color32::from_rgb(170, 176, 186);
    let (gl, gt) = if p.gutter_pos == GutterPos::Top { (0.0, p.gutter) } else { (p.gutter, 0.0) };
    let mut body = Rect::from_min_max(pr.min + vec2((p.ml + gl) * k, (p.mt + gt) * k), pr.max - vec2(p.mr * k, p.mb * k));
    if body.width() < 4.0 || body.height() < 4.0 {
        return;
    }
    pt.rect_stroke(body, CornerRadius::ZERO, Stroke::new(1.0, c(pal().accent).gamma_multiply(0.45)), StrokeKind::Inside);
    for (hf, head) in [(&p.header, true), (&p.footer, false)] {
        if !hf.on {
            continue;
        }
        let hh = (hf.height * k).clamp(3.0, body.height() * 0.4);
        let x0 = (body.left() + hf.margin_l * k).min(body.right() - 4.0);
        let x1 = (body.right() - hf.margin_r * k).max(x0 + 4.0);
        let y = if head { body.top() } else { body.bottom() - hh };
        let r = Rect::from_min_max(pos2(x0, y), pos2(x1, y + hh));
        pt.rect_filled(r, CornerRadius::ZERO, if hf.bg != 0 { c(hf.bg | 0xFF00_0000) } else { c(pal().accent_soft) });
        ink_lines(&pt, r.shrink2(vec2(1.0, 0.0)), 5.0, c(pal().accent).gamma_multiply(0.6));
        let d = (hh + hf.spacing * k).min(body.height() * 0.5);
        if head {
            body.min.y += d;
        } else {
            body.max.y -= d;
        }
    }
    if foot {
        let fh = if p.footnote.max_h > 0.0 { p.footnote.max_h * k } else { body.height() * 0.2 }.min(body.height() * 0.5);
        let fr = Rect::from_min_max(pos2(body.left(), body.bottom() - fh), body.max);
        pt.rect_filled(fr, CornerRadius::ZERO, c(pal().accent_soft));
        let sy = fr.top() + (p.footnote.gap * k).min(fh * 0.5);
        let sl = fr.width() * p.footnote.sep_len / 100.0;
        let sx = match p.footnote.sep_align {
            TAlign::Center => fr.left() + (fr.width() - sl) / 2.0,
            TAlign::Right => fr.right() - sl,
            _ => fr.left(),
        };
        pt.line_segment([pos2(sx, sy), pos2(sx + sl, sy)], Stroke::new((p.footnote.sep.w * k).clamp(1.0, 3.0), c(pal().text)));
        ink_lines(&pt, Rect::from_min_max(pos2(fr.left(), sy + 3.0), fr.max), 5.0, ink);
        body.max.y -= fh;
    }
    if body.height() > 4.0 {
        paint_cols(&pt, body, &p.cols, k, ink);
    }
    for (b, a, b2) in [(&p.borders.l, pr.left_top(), pr.left_bottom()), (&p.borders.r, pr.right_top(), pr.right_bottom()), (&p.borders.t, pr.left_top(), pr.right_top()), (&p.borders.b, pr.left_bottom(), pr.right_bottom())] {
        if b.visible() {
            let d = if a.x == b2.x { vec2(if a.x < pr.center().x { 1.0 } else { -1.0 }, 0.0) } else { vec2(0.0, if a.y < pr.center().y { 1.0 } else { -1.0 }) } * 4.0;
            pt.line_segment([a + d, b2 + d], Stroke::new((b.w * k).clamp(1.0, 3.0), c(b.color | 0xFF00_0000)));
        }
    }
}

// ------------------------------------------------------------------------------------------------ Karten für Seitenvorlage und Spalten

/// Karte „Verwalten“.
fn card_manage(ui: &mut Ui, ps: &mut PageStyle, names: &[String], orig: &str) {
    widgets::group(ui, "Seitenvorlage", |ui| {
        widgets::row(ui, "Name", |ui| {
            ui.add_enabled_ui(ps.user, |ui| {
                widgets::text(ui, &mut ps.name, "Name der Vorlage");
            });
        });
        if !ps.user {
            widgets::hint(ui, "Mitgelieferte Vorlagen lassen sich nicht umbenennen.");
        } else if ps.name.trim().is_empty() {
            widgets::hint(ui, "Der Name darf nicht leer sein.");
        } else if ps.name != orig && names.contains(&ps.name) {
            widgets::hint(ui, "Diesen Namen gibt es schon.");
        }
        widgets::row(ui, "Folgevorlage", |ui| {
            let mut cur = if ps.next.is_empty() { orig.to_string() } else { ps.next.clone() };
            if widgets::combo_str(ui, "pg-next", &mut cur, names, 220.0) {
                ps.next = cur;
            }
        });
        widgets::hint(ui, "Die Folgevorlage gilt für die Seite nach einem Seitenumbruch.");
        widgets::row(ui, "Kategorie", |ui| {
            let mut cat = ps.p.category.clone();
            let items: Vec<String> = ["", "Briefe", "Berichte", "Titelseiten", "Eigene"].iter().map(|s| s.to_string()).collect();
            let mut shown = if cat.is_empty() { "Keine".to_string() } else { cat.clone() };
            let mut shown_items = items.clone();
            shown_items[0] = "Keine".to_string();
            if !shown_items.contains(&shown) {
                shown_items.push(shown.clone());
            }
            if widgets::combo_str(ui, "pg-cat", &mut shown, &shown_items, 220.0) {
                cat = if shown == "Keine" { String::new() } else { shown };
                ps.p.category = cat;
            }
        });
        widgets::row(ui, "Eigene Kategorie", |ui| {
            let mut cat = ps.p.category.clone();
            if widgets::text(ui, &mut cat, "Name der Kategorie").changed() {
                ps.p.category = cat;
            }
        });
        widgets::hint(ui, "Die Kategorie ordnet Seitenvorlagen (z. B. „Briefe“); sie wird mit der Vorlage gespeichert.");
    });
}

/// Karte „Seite“: Format, Ränder, Layout.
fn card_page(ui: &mut Ui, p: &mut PageProps, paras: &[String]) {
    widgets::group(ui, "Papierformat", |ui| {
        let mut f = format_idx(p);
        widgets::row(ui, "Format", |ui| {
            if widgets::combo(ui, "pg-fmt", &mut f, &FORMAT_ITEMS) && f < 6 {
                let (_, w, h) = FORMATS[f];
                if p.landscape() {
                    (p.w, p.h) = (h, w);
                } else {
                    (p.w, p.h) = (w, h);
                }
            }
        });
        widgets::row(ui, "Breite", |ui| widgets::len(ui, &mut p.w, 36.0..=5000.0));
        widgets::row(ui, "Höhe", |ui| widgets::len(ui, &mut p.h, 36.0..=5000.0));
        widgets::row(ui, "Ausrichtung", |ui| {
            let mut land = p.landscape();
            if widgets::seg(ui, &mut land, &[(false, "Hochformat"), (true, "Querformat")]) && land != p.landscape() {
                std::mem::swap(&mut p.w, &mut p.h);
            }
        });
        widgets::row(ui, "Papierschacht", |ui| {
            let mut items: Vec<String> = vec![String::new(), "Schacht 1".into(), "Schacht 2".into(), "Schacht 3".into(), "Manueller Einzug".into()];
            if !items.contains(&p.tray) {
                items.push(p.tray.clone());
            }
            widgets::combo_str(ui, "pg-tray", &mut p.tray, &items, 150.0)
        });
    });
    widgets::group(ui, "Ränder", |ui| {
        widgets::row(ui, "Links", |ui| widgets::len(ui, &mut p.ml, 0.0..=1000.0));
        widgets::row(ui, "Rechts", |ui| widgets::len(ui, &mut p.mr, 0.0..=1000.0));
        widgets::row(ui, "Oben", |ui| widgets::len(ui, &mut p.mt, 0.0..=1000.0));
        widgets::row(ui, "Unten", |ui| widgets::len(ui, &mut p.mb, 0.0..=1000.0));
        widgets::row(ui, "Bundsteg", |ui| widgets::len(ui, &mut p.gutter, 0.0..=500.0));
        ui.add_enabled_ui(p.gutter > 0.0, |ui| {
            let inner = p.layout == PageLayout::Mirrored;
            widgets::row(ui, "Lage des Bundstegs", |ui| widgets::seg(ui, &mut p.gutter_pos, &[(GutterPos::Left, if inner { "Innen" } else { "Links" }), (GutterPos::Top, "Oben")]));
        });
        if p.gutter > 0.0 && p.layout == PageLayout::Mirrored && p.gutter_pos == GutterPos::Left {
            widgets::hint(ui, "Bei gespiegelten Seiten liegt der Bundsteg innen (rechte Seiten links, linke Seiten rechts).");
        }
    });
    widgets::group(ui, "Layout", |ui| {
        widgets::row(ui, "Seitenlayout", |ui| widgets::combo(ui, "pg-layout", &mut p.layout, &[(PageLayout::Both, "Rechts und links"), (PageLayout::Mirrored, "Gespiegelt"), (PageLayout::OnlyRight, "Nur rechts"), (PageLayout::OnlyLeft, "Nur links")]));
        widgets::row(ui, "Seitennummern", |ui| num_combo(ui, "pg-num", &mut p.num));
        widgets::row(ui, "Textrichtung", |ui| widgets::combo(ui, "pg-dir", &mut p.dir, &[(TextDir::Inherit, "Wie im Dokument (links nach rechts)"), (TextDir::Ltr, "Von links nach rechts"), (TextDir::Rtl, "Von rechts nach links"), (TextDir::Ttb, "Oben nach unten")]));
        widgets::check(ui, &mut p.register, "Registerhaltigkeit");
        ui.add_enabled_ui(p.register, |ui| {
            widgets::row(ui, "Referenzvorlage", |ui| {
                let mut cur = p.register_style.clone();
                if widgets::combo_str(ui, "pg-reg", &mut cur, paras, 220.0) {
                    p.register_style = cur;
                }
            });
        });
        widgets::hint(ui, "Absätze mit „Registerhaltigkeit“ (Absatz → Einzüge und Abstände) stehen auf dem Zeilenraster der Referenzvorlage, so dass Zeilen auf Vorder- und Rückseite deckungsgleich sind.");
    });
}

/// Karte „Textgitter“: kein Gitter, nur Zeilen oder Zeilen und Zeichen.
fn card_grid(ui: &mut Ui, p: &mut PageProps) {
    let body_h = (p.h - p.mt - p.mb).max(20.0);
    let body_w = p.content_w();
    let g = &mut p.grid;
    widgets::group(ui, "Gitter", |ui| {
        widgets::radio(ui, &mut g.mode, GridMode::None, "Kein Gitter");
        widgets::radio(ui, &mut g.mode, GridMode::Lines, "Gitter (nur Zeilen)");
        widgets::radio(ui, &mut g.mode, GridMode::Chars, "Gitter (Zeilen und Zeichen)");
    });
    let on = g.mode != GridMode::None;
    ui.add_enabled_ui(on, |ui| {
        widgets::group(ui, "Gitterlayout", |ui| {
            let mut n = g.lines as i32;
            widgets::row(ui, "Zeilen je Seite", |ui| {
                if widgets::int(ui, &mut n, 1..=500).changed() {
                    g.lines = n.clamp(1, 500) as u16;
                }
            });
            let u = widgets::unit(ui.ctx());
            widgets::hint(ui, &format!("Zeilenhöhe {} (ohne Kopf- und Fußzeile).", widgets::fmt_len(body_h / g.lines.max(1) as f32, u)));
            if g.mode == GridMode::Chars {
                let mut c = g.chars as i32;
                widgets::row(ui, "Zeichen je Zeile", |ui| {
                    if widgets::int(ui, &mut c, 1..=500).changed() {
                        g.chars = c.clamp(1, 500) as u16;
                    }
                });
                widgets::hint(ui, &format!("Zeichenbreite {}; breite Zeichen (Chinesisch, Japanisch, Koreanisch) füllen ganze Zellen.", widgets::fmt_len(body_w / g.chars.max(1) as f32, u)));
            }
        });
        widgets::group(ui, "Gitterlinien", |ui| {
            widgets::check(ui, &mut g.show, "Gitter anzeigen");
            widgets::check(ui, &mut g.print, "Gitter drucken");
            widgets::row(ui, "Farbe", |ui| col_set(ui, "pg-grid-col", &mut g.color));
        });
        widgets::hint(ui, "Absätze richten sich am Gitter aus, solange „Am Textgitter ausrichten“ (Absatz → Ausrichtung) an ist.");
    });
}

/// Karte „Fläche“.
fn card_fill(ui: &mut Ui, p: &mut PageProps) {
    widgets::group(ui, "Hintergrund", |ui| {
        widgets::fill_field(ui, "pg-fill", &mut p.bg, &mut p.fill);
        widgets::hint(ui, "Die Fläche füllt die ganze Seite, auch hinter Kopf- und Fußzeile.");
    });
}

/// Karte „Kopfzeile“ bzw. „Fußzeile“.
fn card_hf(ui: &mut Ui, hf: &mut HeaderFooter, footer: bool) {
    let (name, id) = if footer { ("Fußzeile", "pg-f") } else { ("Kopfzeile", "pg-h") };
    widgets::group(ui, name, |ui| {
        widgets::check(ui, &mut hf.on, &format!("{name} einschalten"));
    });
    ui.add_enabled_ui(hf.on, |ui| {
        widgets::group(ui, "Inhalt", |ui| {
            widgets::check(ui, &mut hf.same_lr, "Gleicher Inhalt links und rechts");
            widgets::check(ui, &mut hf.same_first, "Gleicher Inhalt auf der ersten Seite");
        });
        widgets::group(ui, "Abstände", |ui| {
            widgets::row(ui, "Rand links", |ui| widgets::len(ui, &mut hf.margin_l, 0.0..=1000.0));
            widgets::row(ui, "Rand rechts", |ui| widgets::len(ui, &mut hf.margin_r, 0.0..=1000.0));
            widgets::row(ui, "Abstand zum Text", |ui| widgets::len(ui, &mut hf.spacing, 0.0..=500.0));
            widgets::row(ui, if hf.auto_height { "Mindesthöhe" } else { "Höhe" }, |ui| widgets::len(ui, &mut hf.height, 1.0..=1000.0));
            widgets::check(ui, &mut hf.auto_height, "Höhe automatisch anpassen");
        });
        widgets::group(ui, "Fläche", |ui| {
            widgets::fill_field(ui, &format!("{id}-fill"), &mut hf.bg, &mut hf.fill);
        });
        widgets::group(ui, "Umrandung", |ui| {
            widgets::borders_edit(ui, &format!("{id}-b"), &mut hf.borders, false);
        });
    });
}

/// Gleich oder ungleich?
fn same_w(a: &[f32], b: &[f32]) -> bool {
    if b.is_empty() {
        return a.is_empty();
    }
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

/// Schnellwahl: fünf Bilder (1, 2, 3 Spalten, links schmal, rechts schmal).
fn col_presets(ui: &mut Ui, cols: &mut Columns) -> bool {
    const THIRD: f32 = 1.0 / 3.0;
    let list: [(u8, &[f32], &str); 5] = [(1, &[], "Eine Spalte"), (2, &[], "Zwei Spalten"), (3, &[], "Drei Spalten"), (2, &[THIRD, 2.0 * THIRD], "Zwei Spalten, links schmal"), (2, &[2.0 * THIRD, THIRD], "Zwei Spalten, rechts schmal")];
    let mut ch = false;
    ui.horizontal_wrapped(|ui| {
        for (n, ws, tip) in list {
            let (rect, resp) = ui.allocate_exact_size(vec2(56.0, 48.0), Sense::click());
            let active = cols.n == n && same_w(&cols.widths, ws);
            style::btn_bg(ui, rect, &resp, active);
            let page = Rect::from_center_size(rect.center(), vec2(30.0, 38.0));
            let col = c(if active { pal().accent } else { pal().dim });
            let pt = ui.painter();
            pt.rect_stroke(page, CornerRadius::same(2), Stroke::new(1.2, col), StrokeKind::Inside);
            let inner = page.shrink(4.0);
            for (x, w) in col_widths(inner.width(), n as usize, 2.5, ws) {
                pt.rect_filled(Rect::from_min_size(pos2(inner.left() + x, inner.top()), vec2(w, inner.height())), CornerRadius::same(1), col.gamma_multiply(0.5));
            }
            if resp.on_hover_text(tip).clicked() {
                cols.n = n;
                cols.widths = ws.to_vec();
                ch = true;
            }
        }
    });
    ch
}

/// Spalteneditor (Schnellwahl, Anzahl, Abstand, Breiten, Trennlinie); `preview` zeigt ein kleines Blatt.
fn cols_card(ui: &mut Ui, id: &str, cols: &mut Columns, preview: bool) {
    widgets::group(ui, "Spalten", |ui| {
        col_presets(ui, cols);
        let mut n = cols.n as i32;
        widgets::row(ui, "Anzahl", |ui| {
            if widgets::int(ui, &mut n, 1..=10).changed() {
                cols.n = n as u8;
                if cols.widths.len() != n as usize {
                    cols.widths.clear();
                }
            }
        });
        widgets::row(ui, "Abstand", |ui| widgets::len(ui, &mut cols.gap, 0.0..=300.0));
        let mut equal = cols.widths.is_empty();
        if cols.n > 1 && widgets::check(ui, &mut equal, "Gleiche Breite") {
            cols.widths = if equal { Vec::new() } else { vec![1.0 / cols.n as f32; cols.n as usize] };
        }
        if !cols.widths.is_empty() && cols.n > 1 {
            let sum: f32 = cols.widths.iter().sum::<f32>().max(0.001);
            for i in 0..cols.widths.len() {
                let mut v = cols.widths[i] / sum;
                if widgets::row(ui, &format!("Breite Spalte {}", i + 1), |ui| widgets::percent(ui, &mut v, 0.05..=0.9)).changed() {
                    let others: f32 = cols.widths.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, x)| *x).sum::<f32>().max(0.001);
                    let f = (1.0 - v) / (others / sum).max(0.001) / sum;
                    for (j, x) in cols.widths.iter_mut().enumerate() {
                        *x = if j == i { v } else { *x * f };
                    }
                }
            }
        }
    });
    widgets::group(ui, "Trennlinie", |ui| {
        let mut on = cols.sep.w > 0.0;
        if widgets::check(ui, &mut on, "Trennlinie zwischen den Spalten") {
            cols.sep.w = if on { 0.5 } else { 0.0 };
            if on && cols.sep.color >> 24 == 0 {
                cols.sep.color = 0xFF000000;
            }
        }
        ui.add_enabled_ui(on, |ui| {
            widgets::row(ui, "Art", |ui| widgets::line_style_combo(ui, &format!("{id}-sty"), &mut cols.sep.style));
            widgets::row(ui, "Breite", |ui| widgets::line_width_combo(ui, &format!("{id}-w"), &mut cols.sep.w));
            widgets::row(ui, "Farbe", |ui| col_set(ui, &format!("{id}-col"), &mut cols.sep.color));
        });
        ui.add_enabled_ui(on, |ui| {
            let mut h = (cols.sep_h / 100.0).clamp(0.1, 1.0);
            if widgets::row(ui, "Höhe", |ui| widgets::percent(ui, &mut h, 0.1..=1.0)).changed() {
                cols.sep_h = (h * 100.0).clamp(10.0, 100.0);
            }
            widgets::row(ui, "Position", |ui| widgets::combo(ui, &format!("{id}-pos"), &mut cols.sep_pos, &[(VAlign::Top, "Oben"), (VAlign::Center, "Mitte"), (VAlign::Bottom, "Unten")]));
        });
    });
    if preview {
        let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), 120.0));
        let paper = Rect::from_center_size(rect.center(), vec2(170.0, 100.0));
        pt.rect_filled(paper, CornerRadius::ZERO, Color32::WHITE);
        paint_cols(&pt, paper.shrink(8.0), cols, 0.45, Color32::from_rgb(170, 176, 186));
    }
}

/// Karte „Fußnote“.
fn card_footnote(ui: &mut Ui, p: &mut PageProps) {
    let f = &mut p.footnote;
    widgets::group(ui, "Bereich", |ui| {
        let mut limit = f.max_h > 0.0;
        if widgets::radio(ui, &mut limit, false, "So hoch wie nötig (bis zur Seitenhöhe)") && f.max_h > 0.0 {
            f.max_h = 0.0;
        }
        if widgets::radio(ui, &mut limit, true, "Höchstens") && f.max_h <= 0.0 {
            f.max_h = 5.0 * CM;
        }
        ui.add_enabled_ui(limit, |ui| widgets::row(ui, "Höhe des Bereichs", |ui| widgets::len(ui, &mut f.max_h, 1.0..=3000.0)));
        widgets::row(ui, "Abstand zum Text", |ui| widgets::len(ui, &mut f.gap, 0.0..=300.0));
    });
    widgets::group(ui, "Trennlinie", |ui| {
        let mut on = f.sep.w > 0.0;
        if widgets::check(ui, &mut on, "Trennlinie zeigen") {
            f.sep.w = if on { 0.5 } else { 0.0 };
        }
        ui.add_enabled_ui(on, |ui| {
            widgets::row(ui, "Art", |ui| widgets::line_style_combo(ui, "pg-fn-sty", &mut f.sep.style));
            widgets::row(ui, "Dicke", |ui| widgets::line_width_combo(ui, "pg-fn-w", &mut f.sep.w));
            widgets::row(ui, "Farbe", |ui| col_set(ui, "pg-fn-col", &mut f.sep.color));
            widgets::row(ui, "Länge", |ui| widgets::num(ui, &mut f.sep_len, 1.0..=100.0, 1.0, 0, "%"));
            widgets::row(ui, "Abstand zum Fußnotentext", |ui| widgets::len(ui, &mut f.sep_gap, 0.0..=300.0));
        });
        ui.add_enabled_ui(on, |ui| {
            widgets::row(ui, "Position", |ui| widgets::combo(ui, "pg-fn-pos", &mut f.sep_align, &[(TAlign::Left, "Links"), (TAlign::Center, "Zentriert"), (TAlign::Right, "Rechts")]));
        });
    });
}

// ------------------------------------------------------------------------------------------------ Seitenvorlage

/// Dialog „Seitenvorlage“ für die Vorlage der aktuellen Seite.
pub struct PageDialog {
    orig: PageStyle,
    ps: PageStyle,
    tab: usize,
    names: Vec<String>,
    /// Absatzvorlagen (Referenzvorlage der Registerhaltigkeit).
    paras: Vec<String>,
}

impl PageDialog {
    fn name_ok(&self) -> bool {
        let n = self.ps.name.trim();
        !n.is_empty() && (n == self.orig.name || !self.names.iter().any(|x| x == n))
    }
}

impl Dialog for PageDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ok = self.name_ok();
        let Self { orig, ps, tab, names, paras } = self;
        let res = widgets::Dlg::new("w-page", "Seitenvorlage").width(dlg_w(ctx, 640.0)).extra(&["Zurücksetzen"]).ok_enabled(ok).show(ctx, |ui| {
            widgets::tabs(ui, tab, &["Verwalten", "Seite", "Fläche", "Kopfzeile", "Fußzeile", "Umrandung", "Spalten", "Fußnote", "Textgitter"]);
            if *tab > 0 {
                page_preview(ui, &ps.p, if *tab == 1 { 230.0 } else { 150.0 }, *tab == 7);
            }
            match *tab {
                0 => card_manage(ui, ps, names, &orig.name),
                1 => card_page(ui, &mut ps.p, paras),
                2 => card_fill(ui, &mut ps.p),
                3 => card_hf(ui, &mut ps.p.header, false),
                4 => card_hf(ui, &mut ps.p.footer, true),
                5 => {
                    widgets::group(ui, "Umrandung der Seite", |ui| {
                        widgets::borders_edit(ui, "pg-borders", &mut ps.p.borders, false);
                    });
                }
                6 => cols_card(ui, "pg-cols", &mut ps.p.cols, false),
                7 => card_footnote(ui, &mut ps.p),
                _ => card_grid(ui, &mut ps.p),
            }
        });
        match res {
            Done::Ok => {
                let (old, mut new) = (orig.name.clone(), ps.clone());
                new.name = new.name.trim().to_string();
                if new.next == old {
                    new.next = new.name.clone();
                }
                w.apply(sh.now, |d| {
                    if new.name != old {
                        let _ = styleops::rename(d, StyleKind::Page, &old, &new.name);
                    }
                    if let Some(s) = d.styles.page_style_mut(&new.name) {
                        s.p = new.p.clone();
                        s.next = new.next.clone();
                    }
                });
                false
            }
            Done::Cancel => false,
            Done::Extra(_) => {
                *ps = orig.clone();
                true
            }
            Done::Open => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Spalten

/// Dialog „Spalten“ mit „Anwenden auf“: Seitenvorlage, Auswahl (legt einen Bereich an) oder aktueller Bereich.
pub struct ColumnsDialog {
    cols: Columns,
    /// 0 Seitenvorlage, 1 Auswahl, 2 aktueller Bereich.
    target: u8,
    sec: Option<u32>,
    style: String,
    body: bool,
}

/// Setzt die Spalten der Seitenvorlage, der Auswahl (neuer Bereich) oder eines Bereichs.
pub fn apply_columns(d: &mut Doc, target: u8, cols: &Columns, style: &str, sel: (Pos, Pos), sec: Option<u32>) {
    match target {
        0 => {
            if let Some(s) = d.styles.page_style_mut(style) {
                s.p.cols = cols.clone();
            }
        }
        1 => {
            notes::insert_section(d, sel.0, sel.1, Section { cols: cols.clone(), ..Section::default() });
        }
        _ => {
            if let Some(s) = sec.and_then(|id| d.sections.get_mut(&id)) {
                s.cols = cols.clone();
            }
        }
    }
}

impl Dialog for ColumnsDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Self { cols, target, sec, style, body } = self;
        let ok = *target != 2 || sec.is_some();
        let res = widgets::Dlg::new("w-cols", "Spalten").width(dlg_w(ctx, 520.0)).ok_enabled(ok).show(ctx, |ui| {
            widgets::group(ui, "Anwenden auf", |ui| {
                widgets::radio(ui, target, 0, &format!("Seitenvorlage „{style}“"));
                ui.add_enabled_ui(*body, |ui| widgets::radio(ui, target, 1, "Auswahl (legt einen Bereich an)"));
                ui.add_enabled_ui(sec.is_some(), |ui| widgets::radio(ui, target, 2, "Aktueller Bereich"));
            });
            cols_card(ui, "cols", cols, true);
        });
        match res {
            Done::Ok => {
                let (cols, target, style, sec, sel) = (cols.clone(), *target, style.clone(), *sec, w.sel());
                w.apply(sh.now, |d| apply_columns(d, target, &cols, &style, sel, sec));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Bereiche

/// Wunsch aus dem Bereichsformular, der den Dialog braucht.
#[derive(Clone, Copy, PartialEq)]
enum SecAct {
    None,
    /// Datei für die Verknüpfung wählen.
    PickLink,
    /// Verknüpfte Datei neu einlesen.
    UpdateLink,
}

/// Formular eines Bereichs: Karten Bereich, Spalten, Einzüge, Hintergrund, Noten.
fn section_form(ui: &mut Ui, sec: &mut Section, tab: &mut usize, id: &str) -> SecAct {
    let mut act = SecAct::None;
    widgets::tabs(ui, tab, &["Bereich", "Spalten", "Einzüge", "Hintergrund", "Noten"]);
    match *tab {
        0 => {
            widgets::group(ui, "Bereich", |ui| {
                widgets::row(ui, "Name", |ui| widgets::text(ui, &mut sec.name, "z. B. Zusammenfassung"));
                widgets::row(ui, "Textrichtung", |ui| widgets::combo(ui, &format!("{id}-dir"), &mut sec.dir, &[(TextDir::Inherit, "Wie die Seite"), (TextDir::Ltr, "Von links nach rechts"), (TextDir::Rtl, "Von rechts nach links"), (TextDir::Ttb, "Oben nach unten")]));
            });
            widgets::group(ui, "Verknüpfung", |ui| {
                widgets::row(ui, "Datei", |ui| widgets::text(ui, &mut sec.link, "keine – Inhalt steht im Dokument"));
                ui.horizontal_wrapped(|ui| {
                    if style::outline_btn(ui, "Datei wählen …", 30.0).clicked() {
                        act = SecAct::PickLink;
                    }
                    if ui.add_enabled_ui(!sec.link.trim().is_empty(), |ui| style::outline_btn(ui, "Aktualisieren", 30.0)).inner.clicked() {
                        act = SecAct::UpdateLink;
                    }
                });
                super::insert::caption(ui, "Der Bereich zeigt den Text der Datei; „Aktualisieren“ liest sie neu ein und ersetzt den Inhalt. Bilder der Datei werden nicht übernommen.");
            });
            widgets::group(ui, "Schreibschutz", |ui| {
                let key = egui::Id::unique((id, "w-sec-pw"));
                let mut pw: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
                let locked = !sec.password.is_empty() && owndraw_core::office::objects::protect_hash(&pw) != sec.password;
                ui.add_enabled_ui(!(locked && sec.protect), |ui| widgets::check(ui, &mut sec.protect, "Vor Änderungen schützen"));
                if sec.password.is_empty() {
                    widgets::row(ui, "Kennwort", |ui| widgets::text(ui, &mut pw, "leer = ohne Kennwort"));
                    if ui.add_enabled_ui(!pw.is_empty(), |ui| style::outline_btn(ui, "Mit Kennwort schützen", 30.0)).inner.clicked() {
                        sec.password = owndraw_core::office::objects::protect_hash(&pw);
                        sec.protect = true;
                        pw.clear();
                    }
                } else {
                    widgets::row(ui, "Kennwort", |ui| widgets::text(ui, &mut pw, "zum Aufheben eingeben"));
                    if locked {
                        widgets::hint(ui, "Der Schutz hat ein Kennwort. Gib es ein, um den Schutz aufzuheben.");
                    } else if style::outline_btn(ui, "Kennwort entfernen", 30.0).clicked() {
                        sec.password.clear();
                        pw.clear();
                    }
                }
                ui.data_mut(|d| d.insert_temp(key, pw));
            });
            widgets::group(ui, "Ausblenden", |ui| {
                widgets::check(ui, &mut sec.hidden, "Bereich ausblenden");
                widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut sec.cond, "z. B. Kunde == \"Firma\""));
                super::insert::caption(ui, "Ist die Bedingung erfüllt, wird der Bereich ausgeblendet. Namen sind Variablen, Benutzerfelder, Eingabefelder und im Seriendruck die Spalten; z. B. Anzahl > 3 AND Ort == \"Bonn\".");
            });
        }
        1 => cols_card(ui, &format!("{id}-cols"), &mut sec.cols, true),
        2 => {
            widgets::group(ui, "Einzug", |ui| {
                widgets::row(ui, "Vor dem Bereich", |ui| widgets::len(ui, &mut sec.indent_l, 0.0..=1000.0));
                widgets::row(ui, "Hinter dem Bereich", |ui| widgets::len(ui, &mut sec.indent_r, 0.0..=1000.0));
            });
        }
        3 => {
            widgets::group(ui, "Hintergrund", |ui| {
                widgets::fill_field(ui, &format!("{id}-fill"), &mut sec.bg, &mut sec.fill);
            });
        }
        _ => {
            widgets::group(ui, "Fuß- und Endnoten", |ui| {
                widgets::check(ui, &mut sec.foot_end, "Fußnoten am Ende des Bereichs sammeln");
                widgets::check(ui, &mut sec.end_end, "Endnoten am Ende des Bereichs sammeln");
                super::insert::caption(ui, "Gesammelte Noten stehen unter einer kurzen Linie direkt hinter dem letzten Absatz des Bereichs.");
            });
        }
    }
    act
}

/// Dialog „Bereich einfügen“: macht die markierten Absätze zu einem Bereich.
pub struct SectionDialog {
    sec: Section,
    tab: usize,
    names: Vec<String>,
}

impl Dialog for SectionDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let name = self.sec.name.trim().to_string();
        let dup = !name.is_empty() && self.names.contains(&name);
        let Self { sec, tab, .. } = self;
        let mut act = SecAct::None;
        let res = widgets::Dlg::new("w-section", "Bereich einfügen").width(dlg_w(ctx, 560.0)).ok("Einfügen").ok_enabled(!dup).show(ctx, |ui| {
            act = section_form(ui, sec, tab, "sec");
            if dup {
                widgets::hint(ui, "Diesen Namen gibt es schon.");
            }
        });
        if act != SecAct::None && !dup {
            // Verknüpfen: erst den Bereich anlegen, dann die Datei wählen bzw. einlesen
            let mut s = sec.clone();
            s.name = name;
            let (a, b) = w.sel();
            let id = w.apply(sh.now, |d| notes::insert_section(d, a, b, s));
            if id != 0 {
                section_link(w, sh, id, act);
            }
            return false;
        }
        match res {
            Done::Ok => {
                let mut s = sec.clone();
                s.name = name;
                let (a, b) = w.sel();
                w.apply(sh.now, |d| notes::insert_section(d, a, b, s));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// Dialog „Bereiche bearbeiten“: links die Liste, rechts die Felder, dazu „Aufheben“.
pub struct SectionsDialog {
    items: Vec<(u32, Section)>,
    removed: Vec<u32>,
    deleted: Vec<u32>,
    sel: usize,
    tab: usize,
}

impl SectionsDialog {
    /// Fehler in den Namen (leer oder doppelt)?
    fn bad_name(&self) -> Option<String> {
        for (i, (_, s)) in self.items.iter().enumerate() {
            let n = s.name.trim();
            if n.is_empty() {
                return Some("Ein Bereich hat keinen Namen.".into());
            }
            if self.items.iter().enumerate().any(|(j, (_, t))| j != i && t.name.trim() == n) {
                return Some(format!("Der Name „{n}“ kommt doppelt vor."));
            }
        }
        None
    }
}

/// Schreibt bearbeitete Bereiche zurück, hebt `removed` auf und löscht `deleted` samt Inhalt.
pub fn apply_sections(d: &mut Doc, items: &[(u32, Section)], removed: &[u32], deleted: &[u32]) {
    for id in deleted {
        notes::delete_section(d, *id);
    }
    for id in removed {
        notes::remove_section(d, *id);
    }
    for (id, s) in items {
        if let Some(t) = d.sections.get_mut(id) {
            let mut s = s.clone();
            s.name = s.name.trim().to_string();
            *t = s;
        }
    }
}

impl Dialog for SectionsDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let bad = self.bad_name();
        let narrow = super::super::narrow(ctx);
        let Self { items, removed, deleted, sel, tab } = self;
        let mut act = 0;
        let mut link_act = SecAct::None;
        let res = widgets::Dlg::new("w-sections", "Bereiche bearbeiten").width(dlg_w(ctx, 760.0)).ok_enabled(bad.is_none()).show(ctx, |ui| {
            let names: Vec<String> = items.iter().map(|(_, s)| s.name.clone()).collect();
            let prot: Vec<bool> = items.iter().map(|(_, s)| s.protect).collect();
            let list = |ui: &mut Ui, sel: &mut usize, act: &mut i32| {
                widgets::list_box(ui, "w-sections-list", &names, sel, if narrow { 110.0 } else { 260.0 });
                ui.horizontal_wrapped(|ui| {
                    if style::outline_btn(ui, "Aufheben", 34.0).on_hover_text("Der Inhalt bleibt, nur der Bereich fällt weg.").clicked() {
                        *act = 1;
                    }
                    if style::danger_btn(ui, "Löschen", 34.0).on_hover_text("Löscht den Bereich samt Inhalt.").clicked() {
                        *act = 2;
                    }
                });
                if prot.get(*sel).copied().unwrap_or(false) && *act != 0 {
                    *act = 3;
                }
            };
            let sel_i = (*sel).min(items.len().saturating_sub(1));
            *sel = sel_i;
            if narrow {
                list(ui, sel, &mut act);
                if let Some((_, s)) = items.get_mut(sel_i) {
                    link_act = section_form(ui, s, tab, "secs");
                }
            } else {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(200.0);
                        list(ui, sel, &mut act);
                    });
                    ui.vertical(|ui| {
                        if let Some((_, s)) = items.get_mut(sel_i) {
                            link_act = section_form(ui, s, tab, "secs");
                        }
                    });
                });
            }
            if let Some(m) = &bad {
                widgets::hint(ui, m);
            }
            if items.is_empty() {
                widgets::hint(ui, "Keine Bereiche mehr.");
            }
        });
        if act == 3 {
            sh.toast("Der Bereich ist geschützt. Hebe zuerst den Schreibschutz auf.");
            act = 0;
        }
        if link_act != SecAct::None && bad.is_none() {
            // Verknüpfen: Änderungen übernehmen, dann die Datei wählen bzw. einlesen
            let id = items.get(*sel).map(|(id, _)| *id);
            let (items, removed, deleted) = (items.clone(), removed.clone(), deleted.clone());
            w.apply(sh.now, |d| apply_sections(d, &items, &removed, &deleted));
            if let Some(id) = id {
                section_link(w, sh, id, link_act);
            }
            return false;
        }
        if act != 0 && *sel < items.len() {
            let (id, _) = items.remove(*sel);
            if act == 1 {
                removed.push(id);
            } else {
                deleted.push(id);
            }
        }
        match res {
            Done::Ok => {
                let (items, removed, deleted) = (items.clone(), removed.clone(), deleted.clone());
                w.apply(sh.now, |d| apply_sections(d, &items, &removed, &deleted));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// Bereichsverknüpfung: Datei wählen oder neu einlesen.
fn section_link(w: &mut Writer, sh: &mut Shared, id: u32, act: SecAct) {
    match act {
        SecAct::PickLink => sh.reqs.push(crate::app::Req::PickOpen { purpose: crate::app::PickPurpose::Writer(super::super::files::Pick::SectionLink(id)), kinds: vec![crate::platform::FileKind::Any] }),
        SecAct::UpdateLink => match super::super::files::update_section_link(w, sh, id) {
            Ok(()) => sh.toast("Bereich aktualisiert"),
            Err(e) => sh.toast_for(&e, 5.0),
        },
        SecAct::None => {}
    }
}

// ------------------------------------------------------------------------------------------------ Titelseite

/// Einstellungen der Titelseite.
#[derive(Clone, Debug)]
pub struct TitleOpts {
    /// Vorhandene Seiten umwandeln (statt neue einzufügen).
    pub convert: bool,
    /// Anzahl der Titelseiten.
    pub count: usize,
    /// Neue Seiten am Dokumentanfang (sonst vor Seite `page_n`).
    pub at_start: bool,
    pub page_n: usize,
    /// Seitennummerierung danach neu beginnen bei `number`.
    pub restart: bool,
    pub number: u32,
    pub style: String,
    pub title: String,
    pub sub: String,
    pub author: String,
    pub date: String,
}

/// Seitenvorlage für Titelseiten anlegen, falls es sie noch nicht gibt (Ränder von „Standard“, ohne Kopf-/Fußzeile).
fn ensure_title_style(d: &mut Doc, name: &str) {
    if styleops::exists(d, StyleKind::Page, name) {
        return;
    }
    let std = d.styles.page_or_default("Standard").p;
    let p = PageProps { header: HeaderFooter::default(), footer: HeaderFooter::default(), layout: PageLayout::Both, ..std };
    d.styles.page.push(PageStyle { name: name.into(), next: "Standard".into(), p, user: true, hidden: false });
}

/// Der Block `b` beginnt eine neue Seite mit `style` (und Seitennummer `number`, 0 = fortlaufend). Rückgabe: Zahl eingefügter Blöcke.
fn page_start_at(d: &mut Doc, b: usize, style: &str, number: u32) -> usize {
    let st = d.story_mut(BODY);
    match st.blocks.get_mut(b) {
        Some(Block::Para(p)) => {
            let p = Arc::make_mut(p);
            p.p.break_before = Some(Break::Page);
            p.p.page_style = Some(style.into());
            p.p.page_number = (number > 0).then_some(number);
            0
        }
        Some(Block::Table(t)) => {
            if number > 0 {
                let mut p = Para::default();
                p.p.break_before = Some(Break::Page);
                p.p.page_style = Some(style.into());
                p.p.page_number = Some(number);
                st.blocks.insert(b, Block::para(p));
                1
            } else {
                let t = Arc::make_mut(t);
                t.p.break_before = Break::Page;
                t.p.page_style = style.into();
                0
            }
        }
        None => 0,
    }
}

/// Absätze der Titelseite (wie `templates::title_page`).
fn title_paras(o: &TitleOpts) -> Vec<Para> {
    let mut v = Vec::new();
    let mut p = Para::with_text("Titel", &o.title);
    p.p.space_before = Some(170.0);
    p.p.align = Some(TAlign::Center);
    v.push(p);
    if !o.sub.trim().is_empty() {
        let mut p = Para::with_text("Untertitel", &o.sub);
        p.p.align = Some(TAlign::Center);
        v.push(p);
    }
    for (t, before) in [(&o.author, 90.0), (&o.date, 6.0)] {
        if !t.trim().is_empty() {
            let mut p = Para::with_text("Standard", t);
            p.p.align = Some(TAlign::Center);
            p.p.space_before = Some(before);
            v.push(p);
        }
    }
    v
}

/// Legt Titelseiten an. `starts`: erster Absatz (Block, Zeichen) je Seite des Haupttexts, `page_styles`: Seitenvorlage je Seite.
pub fn apply_title(d: &mut Doc, o: &TitleOpts, starts: &[Option<(usize, usize)>], page_styles: &[String]) {
    ensure_title_style(d, &o.style);
    let num = if o.restart { o.number.max(1) } else { 0 };
    let n = starts.len();
    if o.convert {
        if o.count < n {
            if let Some((b, _)) = starts[o.count] {
                let old = page_styles.get(o.count).filter(|s| **s != o.style).cloned().unwrap_or_else(|| "Standard".into());
                page_start_at(d, b, &old, num);
            }
        }
        for i in (1..o.count.min(n)).rev() {
            if let Some((b, _)) = starts[i] {
                page_start_at(d, b, &o.style, 0);
            }
        }
        d.set.first_page_style = o.style.clone();
        return;
    }
    if o.at_start && o.count == 1 && o.style == "Erste Seite" && (!o.restart || o.number == 1) {
        templates::title_page(d, &o.title, &o.sub, &o.author, &o.date, o.restart);
        return;
    }
    let (idx, old) = if o.at_start {
        let first = d.set.first_page_style.clone();
        (0, if first == o.style { "Standard".to_string() } else { first })
    } else {
        let i = o.page_n.max(2) - 1;
        match starts.get(i).copied().flatten() {
            Some((b, off)) => (if off > 0 { b + 1 } else { b }, page_styles.get(i).cloned().unwrap_or_else(|| "Standard".into())),
            None => (d.story(BODY).blocks.len(), "Standard".into()),
        }
    };
    let mut paras = title_paras(o);
    if idx > 0 {
        paras[0].p.break_before = Some(Break::Page);
        paras[0].p.page_style = Some(o.style.clone());
    }
    for _ in 1..o.count.max(1) {
        let mut p = Para::default();
        p.p.break_before = Some(Break::Page);
        p.p.page_style = Some(o.style.clone());
        paras.push(p);
    }
    let added = paras.len();
    let st = d.story_mut(BODY);
    st.blocks.splice(idx..idx, paras.into_iter().map(Block::para));
    st.fix();
    page_start_at(d, idx + added, &old, num);
    if idx == 0 {
        d.set.first_page_style = o.style.clone();
    }
}

/// Dialog „Titelseite“.
pub struct TitlePageDialog {
    o: TitleOpts,
    names: Vec<String>,
    pages: i32,
}

/// Kleine Vorschau des Deckblatts.
fn title_preview(ui: &mut Ui, o: &TitleOpts) {
    let (rect, pt) = widgets::preview(ui, vec2(150.0, 200.0));
    let page = Rect::from_center_size(rect.center(), vec2(104.0, 147.0));
    pt.rect_filled(page.translate(vec2(2.0, 3.0)), CornerRadius::ZERO, Color32::from_black_alpha(45));
    pt.rect_filled(page, CornerRadius::ZERO, Color32::WHITE);
    let k = page.width() / 595.0;
    let mid = page.center().x;
    let ink = Color32::from_rgb(40, 44, 52);
    let mut y = page.top() + 170.0 * k;
    let mut line = |text: &str, size: f32, col: Color32, gap: f32| {
        if text.trim().is_empty() {
            return;
        }
        let g = pt.layout_no_wrap(text.to_string(), egui::FontId::proportional((size * k * 1.6).max(4.0)), col);
        let s = (page.width() - 8.0) / g.size().x.max(1.0);
        let g = if s < 1.0 { pt.layout_no_wrap(text.to_string(), egui::FontId::proportional((size * k * 1.6 * s).max(3.0)), col) } else { g };
        y += gap * k;
        pt.galley(pos2(mid - g.size().x / 2.0, y), g.clone(), col);
        y += g.size().y;
    };
    line(&o.title, 26.0, ink, 0.0);
    line(&o.sub, 14.0, Color32::from_rgb(110, 116, 126), 8.0);
    line(&o.author, 11.0, ink, 60.0);
    line(&o.date, 11.0, ink, 6.0);
}

impl Dialog for TitlePageDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Self { o, names, pages } = self;
        let ok = !o.style.trim().is_empty();
        let mut styles = names.clone();
        if !styles.contains(&o.style) {
            styles.push(o.style.clone());
        }
        let res = widgets::Dlg::new("w-title", "Titelseite").width(dlg_w(ctx, 620.0)).ok_enabled(ok).show(ctx, |ui| {
            widgets::group(ui, "Was soll geschehen?", |ui| {
                widgets::radio(ui, &mut o.convert, false, "Neue Titelseite einfügen");
                widgets::radio(ui, &mut o.convert, true, "Vorhandene Seiten in Titelseiten umwandeln");
                let mut n = o.count as i32;
                widgets::row(ui, "Anzahl der Seiten", |ui| widgets::int(ui, &mut n, 1..=if o.convert { (*pages).max(1) } else { 10 }));
                o.count = n as usize;
            });
            if !o.convert {
                widgets::group(ui, "Position", |ui| {
                    widgets::radio(ui, &mut o.at_start, true, "Am Dokumentanfang");
                    ui.add_enabled_ui(*pages > 1, |ui| widgets::radio(ui, &mut o.at_start, false, "Vor einer späteren Seite"));
                    if !o.at_start {
                        let mut n = o.page_n as i32;
                        widgets::row(ui, "Vor Seite", |ui| widgets::int(ui, &mut n, 2..=(*pages).max(2)));
                        o.page_n = n as usize;
                    }
                });
            }
            widgets::group(ui, "Seitennummern", |ui| {
                widgets::check(ui, &mut o.restart, "Nach der Titelseite neu beginnen");
                ui.add_enabled_ui(o.restart, |ui| {
                    let mut n = o.number as i32;
                    widgets::row(ui, "Beginnen bei", |ui| widgets::int(ui, &mut n, 1..=9999));
                    o.number = n as u32;
                });
                widgets::row(ui, "Seitenvorlage", |ui| widgets::combo_str(ui, "w-title-style", &mut o.style, &styles, 220.0));
                if !names.contains(&o.style) {
                    widgets::hint(ui, "Diese Seitenvorlage wird neu angelegt (ohne Kopf- und Fußzeile).");
                }
            });
            if !o.convert {
                widgets::group(ui, "Deckblatt", |ui| {
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 170.0).max(200.0));
                            widgets::row(ui, "Titel", |ui| widgets::text(ui, &mut o.title, "Titel"));
                            widgets::row(ui, "Untertitel", |ui| widgets::text(ui, &mut o.sub, "Untertitel"));
                            widgets::row(ui, "Autor", |ui| widgets::text(ui, &mut o.author, "Name"));
                            widgets::row(ui, "Datum", |ui| widgets::text(ui, &mut o.date, "z. B. 28. November 2026"));
                        });
                        title_preview(ui, o);
                    });
                });
            } else {
                widgets::hint(ui, "Die ersten Seiten behalten ihren Inhalt und bekommen die gewählte Seitenvorlage.");
            }
        });
        match res {
            Done::Ok => {
                let o = o.clone();
                let lay = w.layout();
                let starts: Vec<Option<(usize, usize)>> = lay.pages.iter().map(|p| p.lines().find(|l| l.story == BODY).map(|l| (l.b, l.start))).collect();
                let styles: Vec<String> = lay.pages.iter().map(|p| p.style.clone()).collect();
                w.apply(sh.now, |d| apply_title(d, &o, &starts, &styles));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Wasserzeichen

/// Dialog „Wasserzeichen“.
pub struct WatermarkDialog {
    wm: owndraw_core::ownwrite::Watermark,
    orig: owndraw_core::ownwrite::Watermark,
}

/// Vorschau eines Wasserzeichens auf einem Blatt.
fn wm_preview(ui: &mut Ui, wm: &owndraw_core::ownwrite::Watermark) {
    let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), 190.0));
    let page = Rect::from_center_size(rect.center(), vec2(120.0, 170.0));
    pt.rect_filled(page.translate(vec2(2.0, 3.0)), CornerRadius::ZERO, Color32::from_black_alpha(45));
    pt.rect_filled(page, CornerRadius::ZERO, Color32::WHITE);
    ink_lines(&pt, page.shrink(10.0), 7.0, Color32::from_rgb(200, 204, 210));
    let text = wm.text.trim();
    if text.is_empty() {
        return;
    }
    let base = if wm.color == 0 { 0xFFC0C0C0 } else { wm.color };
    let a = ((base >> 24) as f32 * (100 - wm.transparency.min(100)) as f32 / 100.0).round() as u8;
    let col = Color32::from_rgba_unmultiplied((base >> 16) as u8, (base >> 8) as u8, base as u8, a);
    let g100 = pt.layout_no_wrap(text.to_string(), egui::FontId::proportional(100.0), col);
    let ang = wm.angle.to_radians();
    let avail = if wm.angle.abs() % 180.0 < 1.0 { page.width() * 0.8 } else { page.width().hypot(page.height()) * 0.6 };
    let size = (100.0 * avail / g100.size().x.max(1.0)).clamp(4.0, 60.0);
    let g = pt.layout_no_wrap(text.to_string(), egui::FontId::proportional(size), col);
    let (hw, hh) = (g.size().x / 2.0, g.size().y / 2.0);
    // Drehung um die Mitte (Winkel gegen den Uhrzeigersinn, egui dreht im Uhrzeigersinn)
    let th = -ang;
    let off = vec2(hw * th.cos() - hh * th.sin(), hw * th.sin() + hh * th.cos());
    pt.add(egui::epaint::TextShape::new(page.center() - off, g, col).with_angle(th));
}

impl Dialog for WatermarkDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Self { wm, orig } = self;
        let res = widgets::Dlg::new("w-wm", "Wasserzeichen").width(dlg_w(ctx, 520.0)).extra(&["Entfernen", "Zurücksetzen"]).show(ctx, |ui| {
            wm_preview(ui, wm);
            widgets::group(ui, "Text", |ui| {
                widgets::row(ui, "Text", |ui| widgets::text(ui, &mut wm.text, "z. B. ENTWURF"));
                ui.horizontal_wrapped(|ui| {
                    for t in ["ENTWURF", "VERTRAULICH", "MUSTER", "KOPIE"] {
                        if style::chip(ui, t, wm.text == t, 28.0).clicked() {
                            wm.text = t.into();
                        }
                    }
                });
                widgets::row(ui, "Schrift", |ui| widgets::font_combo(ui, "w-wm-font", &mut wm.font, 220.0));
            });
            widgets::group(ui, "Aussehen", |ui| {
                widgets::row(ui, "Winkel", |ui| widgets::num(ui, &mut wm.angle, -180.0..=180.0, 5.0, 0, "°"));
                let mut t = wm.transparency as f32;
                if widgets::row(ui, "Transparenz", |ui| widgets::num(ui, &mut t, 0.0..=100.0, 5.0, 0, "%")).changed() {
                    wm.transparency = t.round().clamp(0.0, 100.0) as u8;
                }
                widgets::row(ui, "Farbe", |ui| col_set(ui, "w-wm-col", &mut wm.color));
            });
        });
        match res {
            Done::Ok => {
                let wm = wm.clone();
                w.apply(sh.now, |d| d.set.watermark = wm);
                false
            }
            Done::Extra(0) => {
                w.apply(sh.now, |d| d.set.watermark.text.clear());
                false
            }
            Done::Extra(_) => {
                *wm = orig.clone();
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Manueller Umbruch

/// Art des manuellen Umbruchs.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BreakKind {
    Line,
    Column,
    Page,
}

/// Dialog „Manueller Umbruch“.
pub struct BreakDialog {
    kind: BreakKind,
    /// Zeilenumbruch: „Leeren“ (unter umfließenden Rahmen fortsetzen).
    clear: BreakClear,
    style: String,
    change_no: bool,
    number: i32,
    names: Vec<String>,
    body: bool,
}

impl Dialog for BreakDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Self { kind, clear, style, change_no, number, names, body } = self;
        if !*body {
            *kind = BreakKind::Line;
        }
        let res = widgets::Dlg::new("w-break", "Manueller Umbruch").width(dlg_w(ctx, 440.0)).ok("Einfügen").show(ctx, |ui| {
            widgets::group(ui, "Art", |ui| {
                widgets::radio(ui, kind, BreakKind::Line, "Zeilenumbruch");
                ui.add_enabled_ui(*body, |ui| {
                    widgets::radio(ui, kind, BreakKind::Column, "Spaltenumbruch");
                    widgets::radio(ui, kind, BreakKind::Page, "Seitenumbruch");
                });
                if !*body {
                    widgets::hint(ui, "Spalten- und Seitenumbrüche gibt es nur im Haupttext.");
                }
            });
            if *kind == BreakKind::Line {
                widgets::group(ui, "Leeren", |ui| {
                    widgets::row(ui, "Fortsetzen", |ui| widgets::combo(ui, "w-break-clear", clear, &[(BreakClear::None, "Nächste Zeile"), (BreakClear::Left, "Unter Rahmen links"), (BreakClear::Right, "Unter Rahmen rechts"), (BreakClear::All, "Unter allen Rahmen")]));
                    widgets::hint(ui, "Steht der Umbruch neben einem umflossenen Rahmen, beginnt die nächste Zeile erst unter diesem Rahmen.");
                });
            }
            if *kind == BreakKind::Page {
                widgets::group(ui, "Neue Seite", |ui| {
                    let mut items = vec![String::new()];
                    items.extend(names.iter().cloned());
                    widgets::row(ui, "Seitenvorlage", |ui| {
                        let mut cur = style.clone();
                        if widgets::combo_str(ui, "w-break-style", &mut cur, &items, 220.0) {
                            *style = cur;
                        }
                    });
                    widgets::hint(ui, "Leer = die Folgevorlage der bisherigen Seite.");
                    widgets::check(ui, change_no, "Seitennummer ändern");
                    ui.add_enabled_ui(*change_no, |ui| widgets::row(ui, "Neue Seitennummer", |ui| widgets::int(ui, number, 1..=9999)));
                });
            }
        });
        match res {
            Done::Ok => {
                let now = sh.now;
                match *kind {
                    BreakKind::Line if *clear == BreakClear::None => w.type_text(&LINE_BREAK.to_string(), now),
                    BreakKind::Line => {
                        w.begin(Edit::Other, now);
                        let mut a = w.type_attr();
                        a.p.break_clear = Some(*clear);
                        w.delete_sel();
                        let p = edit::insert_text(&mut w.d, w.cur, &LINE_BREAK.to_string(), &a);
                        w.set_cur(p, false);
                        w.changed(now);
                    }
                    k => {
                        w.begin(Edit::Other, now);
                        w.delete_sel();
                        let p = if k == BreakKind::Page { owndraw_core::ownwrite::styleops::page_break(&mut w.d, w.cur, Some(style.as_str()).filter(|s| !s.is_empty()), (*change_no).then_some(*number as u32)) } else { styleops::column_break(&mut w.d, w.cur) };
                        w.set_cur(p, false);
                        w.changed(now);
                    }
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Seitennummern

/// Einstellungen für Seitennummern.
#[derive(Clone, Debug)]
pub struct PnOpts {
    /// In der Fußzeile (sonst Kopfzeile).
    pub footer: bool,
    pub align: TAlign,
    /// Index der Zählweise (siehe `NUMS`).
    pub kind: usize,
    /// „Seite x von y“.
    pub x_of_y: bool,
    pub skip_first: bool,
    /// Auf gespiegelten Seiten außen.
    pub outer: bool,
}

/// Schreibt die Seitennummer in die Story der Kopf-/Fußzeile (in den leeren letzten Absatz oder einen neuen).
fn put_number(d: &mut Doc, story: u32, style_name: &str, align: TAlign, x_of_y: bool) {
    let st = d.story_mut(story);
    let reuse = st.blocks.last().and_then(|b| b.as_para()).is_some_and(|p| p.is_empty());
    if !reuse {
        st.blocks.push(Block::para(Para::with_text(style_name, "")));
        st.fix();
    }
    let b = d.story(story).blocks.len() - 1;
    let at = Pos::new(story, b, 0);
    edit::set_para(d, at, at, &ParaProps { align: Some(align), ..Default::default() });
    let a = Attr::default();
    let mut pos = at;
    if x_of_y {
        pos = edit::insert_text(d, pos, "Seite ", &a);
    }
    pos = edit::insert_inline(d, pos, Inline::Field(Field::PageNumber { offset: 0 }), &a);
    if x_of_y {
        pos = edit::insert_text(d, pos, " von ", &a);
        edit::insert_inline(d, pos, Inline::Field(Field::PageCount), &a);
    }
}

/// Legt Kopf- bzw. Fußzeile der Seitenvorlage `style` an und fügt die Seitennummer ein.
pub fn apply_page_numbers(d: &mut Doc, style: &str, o: &PnOpts) {
    let Some(ps) = d.styles.page_style(style) else { return };
    let had_first = if o.footer { ps.p.footer.story_first } else { ps.p.header.story_first } != 0;
    let ensure = |d: &mut Doc, slot| if o.footer { notes::ensure_footer(d, style, slot) } else { notes::ensure_header(d, style, slot) };
    let Some(main) = ensure(d, HfSlot::All) else { return };
    let left = if o.outer { ensure(d, HfSlot::Left) } else { None };
    if o.skip_first && !had_first {
        ensure(d, HfSlot::First);
    }
    let hs = if o.footer { "Fußzeile" } else { "Kopfzeile" };
    let (main_al, left_al) = if o.outer { (TAlign::Right, TAlign::Left) } else { (o.align, o.align) };
    put_number(d, main, hs, main_al, o.x_of_y);
    if let Some(l) = left {
        put_number(d, l, hs, left_al, o.x_of_y);
    }
    if let Some(ps) = d.styles.page_style_mut(style) {
        ps.p.num = num_from(o.kind);
        if o.outer && ps.p.layout == PageLayout::Both {
            ps.p.layout = PageLayout::Mirrored;
        }
        let hf = if o.footer { &mut ps.p.footer } else { &mut ps.p.header };
        if o.skip_first && !had_first {
            // die Kopie für die erste Seite soll keine Nummer zeigen
            hf.same_first = false;
        }
    }
    // erste Seite ohne Nummer: Inhalt der Kopie leeren
    if o.skip_first && !had_first {
        let first = d.styles.page_style(style).map(|ps| if o.footer { ps.p.footer.story_first } else { ps.p.header.story_first }).unwrap_or(0);
        if first != 0 && d.stories.contains_key(&first) {
            let st = d.story_mut(first);
            st.blocks = vec![Block::para(Para::with_text(hs, ""))];
        }
    }
}

/// Dialog „Seitennummern“.
pub struct PageNumbersDialog {
    o: PnOpts,
    style: String,
}

/// Vorschau: Blatt mit der Nummer oben oder unten.
fn pn_preview(ui: &mut Ui, o: &PnOpts) {
    let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), 130.0));
    let page = Rect::from_center_size(rect.center(), vec2(190.0, 110.0));
    pt.rect_filled(page, CornerRadius::ZERO, Color32::WHITE);
    ink_lines(&pt, page.shrink2(vec2(10.0, 22.0)), 6.0, Color32::from_rgb(200, 204, 210));
    let kind = num_from(o.kind);
    let n = format_num(&kind, 3);
    let t = if o.x_of_y { format!("Seite {n} von {}", format_num(&kind, 12)) } else { n };
    let (al, x) = match o.align {
        TAlign::Left => (egui::Align2::LEFT_CENTER, page.left() + 10.0),
        TAlign::Right => (egui::Align2::RIGHT_CENTER, page.right() - 10.0),
        _ => (egui::Align2::CENTER_CENTER, page.center().x),
    };
    let y = if o.footer { page.bottom() - 11.0 } else { page.top() + 11.0 };
    pt.text(pos2(x, y), al, t, egui::FontId::proportional(11.0), Color32::from_rgb(60, 64, 72));
}

impl Dialog for PageNumbersDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Self { o, style } = self;
        let res = widgets::Dlg::new("w-pnum", "Seitennummern").width(dlg_w(ctx, 480.0)).ok("Einfügen").show(ctx, |ui| {
            pn_preview(ui, o);
            widgets::group(ui, "Stelle", |ui| {
                widgets::row(ui, "Position", |ui| widgets::seg(ui, &mut o.footer, &[(false, "Kopfzeile"), (true, "Fußzeile")]));
                ui.add_enabled_ui(!o.outer, |ui| widgets::row(ui, "Ausrichtung", |ui| widgets::seg(ui, &mut o.align, &[(TAlign::Left, "Links"), (TAlign::Center, "Mitte"), (TAlign::Right, "Rechts")])));
                widgets::check(ui, &mut o.outer, "Auf gespiegelten Seiten außen");
            });
            widgets::group(ui, "Aussehen", |ui| {
                widgets::row(ui, "Format", |ui| widgets::combo(ui, "w-pnum-fmt", &mut o.kind, &NUMS));
                widgets::check(ui, &mut o.x_of_y, "„Seite x von y“ schreiben");
                widgets::check(ui, &mut o.skip_first, "Auf der ersten Seite nicht zeigen");
            });
            widgets::hint(ui, &format!("Gilt für die Seitenvorlage „{style}“."));
        });
        match res {
            Done::Ok => {
                let (o, st) = (o.clone(), style.clone());
                w.apply(sh.now, |d| apply_page_numbers(d, &st, &o));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Fuß-/Endnoten

/// Dialog „Fuß-/Endnoten-Einstellungen“.
pub struct NoteSettingsDialog {
    foot: owndraw_core::ownwrite::NoteSettings,
    end: owndraw_core::ownwrite::NoteSettings,
    orig: (owndraw_core::ownwrite::NoteSettings, owndraw_core::ownwrite::NoteSettings),
    tab: usize,
    paras: Vec<String>,
    chars: Vec<String>,
    pages: Vec<String>,
}

/// Eine Karte für Fuß- oder Endnoten.
#[allow(clippy::too_many_arguments)]
fn note_card(ui: &mut Ui, id: &str, n: &mut owndraw_core::ownwrite::NoteSettings, end: bool, paras: &[String], chars: &[String], pages: &[String]) {
    widgets::group(ui, "Zählung", |ui| {
        widgets::row(ui, "Format", |ui| num_combo(ui, &format!("{id}-fmt"), &mut n.num));
        let mut s = n.start as i32;
        widgets::row(ui, "Beginnen bei", |ui| widgets::int(ui, &mut s, 1..=9999));
        n.start = s as u32;
        // 0 = durchgehend, 1 = je Seite, 2 = je Kapitel
        let mut how = if n.per_page { 1 } else if n.per_chapter { 2 } else { 0 };
        widgets::row(ui, "Zählen", |ui| {
            ui.vertical(|ui| {
                widgets::radio(ui, &mut how, 0, "Im ganzen Dokument durchgehend");
                ui.add_enabled_ui(!end && !n.at_end, |ui| widgets::radio(ui, &mut how, 1, "Auf jeder Seite neu"));
                widgets::radio(ui, &mut how, 2, "In jedem Kapitel neu");
            })
        });
        n.per_page = how == 1 && !end && !n.at_end;
        n.per_chapter = how == 2;
        widgets::hint(ui, "Ein Kapitel beginnt mit jeder Überschrift der Gliederungsebene 1.");
        widgets::row(ui, "Text davor", |ui| widgets::text(ui, &mut n.prefix, "z. B. ["));
        widgets::row(ui, "Text dahinter", |ui| widgets::text(ui, &mut n.suffix, "z. B. ]"));
    });
    widgets::group(ui, "Vorlagen", |ui| {
        widgets::row(ui, "Absatz (Notentext)", |ui| widgets::combo_str(ui, &format!("{id}-para"), &mut n.para_style, paras, 220.0));
        widgets::row(ui, "Zeichen im Text", |ui| widgets::combo_str(ui, &format!("{id}-anchor"), &mut n.anchor_style, chars, 220.0));
        widgets::row(ui, "Zeichen in der Note", |ui| widgets::combo_str(ui, &format!("{id}-label"), &mut n.label_style, chars, 220.0));
        let mut list = vec![String::new()];
        list.extend(pages.iter().cloned());
        widgets::row(ui, "Seitenvorlage", |ui| widgets::combo_str(ui, &format!("{id}-page"), &mut n.page_style, &list, 220.0));
        widgets::hint(ui, "Seitenvorlage der Seiten mit den Noten am Dokumentende; leer = Vorlage „Endnote“, falls vorhanden.");
    });
    widgets::group(ui, "Position", |ui| {
        if end {
            widgets::hint(ui, "Die Endnoten stehen am Ende des Dokuments.");
        } else {
            widgets::row(ui, "Position", |ui| widgets::seg(ui, &mut n.at_end, &[(false, "Seitenende"), (true, "Dokumentende")]));
            if n.at_end {
                n.per_page = false;
            }
            widgets::hint(ui, "Am Seitenende: Größe und Trennlinie stellt die Seitenvorlage ein (Karte „Fußnote“).");
            ui.add_enabled_ui(!n.at_end, |ui| {
                widgets::check(ui, &mut n.cont_on, "Fortsetzungshinweis anzeigen");
                ui.add_enabled_ui(n.cont_on, |ui| {
                    widgets::row(ui, "Am Seitenende", |ui| widgets::text(ui, &mut n.cont_end, "Fortsetzung auf der nächsten Seite"));
                    widgets::row(ui, "Auf der Folgeseite", |ui| widgets::text(ui, &mut n.cont_start, "Fortsetzung von der vorigen Seite"));
                });
                widgets::hint(ui, "Passt eine lange Fußnote nicht mehr auf die Seite, wird sie auf der nächsten Seite fortgesetzt; der Hinweis steht dann am Ende bzw. Anfang des geteilten Teils.");
            });
        }
    });
}

impl Dialog for NoteSettingsDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Self { foot, end, orig, tab, paras, chars, pages } = self;
        let res = widgets::Dlg::new("w-notes", "Fuß-/Endnoten-Einstellungen").width(dlg_w(ctx, 560.0)).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, tab, &["Fußnoten", "Endnoten"]);
            if *tab == 0 {
                note_card(ui, "fn", foot, false, paras, chars, pages);
            } else {
                note_card(ui, "en", end, true, paras, chars, pages);
            }
        });
        match res {
            Done::Ok => {
                let (f, e) = (foot.clone(), end.clone());
                w.apply(sh.now, |d| {
                    d.set.footnotes = f;
                    d.set.endnotes = e;
                });
                false
            }
            Done::Extra(_) => {
                (*foot, *end) = orig.clone();
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Maßstab

/// Art des Maßstabs im Dialog.
#[derive(Clone, Copy, PartialEq, Debug)]
enum ZKind {
    Optimal,
    Page,
    Width,
    Hundred,
    Custom,
}

/// Dialog „Maßstab und Ansichtslayout“.
pub struct ZoomDialog {
    kind: ZKind,
    zoom: f32,
    page_view: i32,
    /// Feste Spaltenzahl bei „Mehrere Seiten“ (0 = so viele, wie passen).
    cols: i32,
}

impl Dialog for ZoomDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, _sh: &mut Shared) -> bool {
        let Self { kind, zoom, page_view, cols } = self;
        let res = widgets::Dlg::new("w-zoom", "Maßstab und Ansichtslayout").width(dlg_w(ctx, 460.0)).show(ctx, |ui| {
            widgets::group(ui, "Maßstab", |ui| {
                widgets::radio(ui, kind, ZKind::Optimal, "Optimal (Textbreite)");
                widgets::radio(ui, kind, ZKind::Page, "Breite und Höhe (ganze Seite)");
                widgets::radio(ui, kind, ZKind::Width, "Seitenbreite");
                widgets::radio(ui, kind, ZKind::Hundred, "100 %");
                widgets::radio(ui, kind, ZKind::Custom, "Stufenlos");
                ui.add_enabled_ui(*kind == ZKind::Custom, |ui| widgets::row(ui, "Wert", |ui| widgets::percent(ui, zoom, 0.2..=6.0)));
            });
            widgets::group(ui, "Ansichtslayout", |ui| {
                widgets::radio(ui, page_view, -1, "Automatisch");
                widgets::radio(ui, page_view, 0, "Einzelne Seite");
                widgets::radio(ui, page_view, 1, "Mehrere Seiten nebeneinander");
                ui.add_enabled_ui(*page_view == 1, |ui| {
                    widgets::row(ui, "Spaltenzahl (0 = automatisch)", |ui| widgets::int(ui, cols, 0..=8));
                });
                widgets::radio(ui, page_view, 2, "Buchmodus");
            });
        });
        match res {
            Done::Ok => {
                match *kind {
                    ZKind::Optimal => w.view.zoom_mode = ZoomMode::Optimal,
                    ZKind::Page => w.view.zoom_mode = ZoomMode::Page,
                    ZKind::Width => w.view.zoom_mode = ZoomMode::Width,
                    ZKind::Hundred => w.set_zoom(1.0),
                    ZKind::Custom => w.set_zoom(*zoom),
                }
                w.view.page_view = *page_view;
                w.view.page_cols = (*cols).clamp(0, 8) as u32;
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Gehe zu Seite

/// Dialog „Gehe zu Seite“.
pub struct GotoPageDialog {
    n: i32,
    max: i32,
    first: bool,
}

impl Dialog for GotoPageDialog {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, _sh: &mut Shared) -> bool {
        let Self { n, max, first } = self;
        let res = widgets::Dlg::new("w-goto", "Gehe zu Seite").width(dlg_w(ctx, 360.0)).ok("Gehen").show(ctx, |ui| {
            widgets::row(ui, "Seitenzahl", |ui| {
                let r = widgets::int(ui, n, 1..=*max);
                if *first {
                    r.request_focus();
                    *first = false;
                }
            });
            ui.label(egui::RichText::new(format!("Das Dokument hat {max} Seite{}.", if *max == 1 { "" } else { "n" })).size(fs::SMALL).color(c(pal().dim)));
            ui.add_space(sp::XS);
        });
        match res {
            Done::Ok => {
                w.goto_page = Some((*n).clamp(1, *max) as usize - 1);
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ------------------------------------------------------------------------------------------------ Tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ownwrite::demo;
    use owndraw_core::ownwrite::Layout;

    fn writer() -> Writer {
        Writer::open(demo::sample(true), None)
    }

    fn app() -> (tempfile::TempDir, crate::app::App) {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        (dir, app)
    }

    fn input(t: f64) -> egui::RawInput {
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))), time: Some(t), focused: true, ..Default::default() }
    }

    #[test]
    fn dialoge_oeffnen() {
        let (_dir, mut app) = app();
        let mut w = writer();
        // einen Bereich anlegen, damit „Bereiche“ etwas zeigt
        let (a, b) = (w.cur, w.cur);
        w.apply(0.0, |d| notes::insert_section(d, a, b, Section::default()));
        let ctx = egui::Context::default();
        let mut t = 0.0;
        for cmd in [Cmd::PageDialog, Cmd::Columns, Cmd::Section, Cmd::Sections, Cmd::TitlePage, Cmd::Watermark, Cmd::BreakDialog, Cmd::PageNumbers, Cmd::NoteSettings, Cmd::ZoomDialog, Cmd::GotoPage] {
            let mut dlg = open(cmd, &mut w, &mut app.sh).unwrap_or_else(|| panic!("{cmd:?} öffnet nicht"));
            for _ in 0..3 {
                t += 0.05;
                let mut out_ = ctx.run_ui(input(t), |ui| {
                    dlg.show(ui.ctx(), &mut w, &mut app.sh);
                });
                out_.textures_delta.clear();
            }
        }
    }

    #[test]
    fn titelseite_einfuegen() {
        let mut w = writer();
        let n0 = w.d.story(BODY).blocks.len();
        let mut o = TitleOpts { convert: false, count: 1, at_start: true, page_n: 2, restart: true, number: 1, style: "Erste Seite".into(), title: "Mein Titel".into(), sub: "Unter".into(), author: "Ich".into(), date: String::new() };
        let lay: &Layout = w.layout();
        let starts: Vec<_> = lay.pages.iter().map(|p| p.lines().find(|l| l.story == BODY).map(|l| (l.b, l.start))).collect();
        let styles: Vec<_> = lay.pages.iter().map(|p| p.style.clone()).collect();
        let mut d = w.d.clone();
        apply_title(&mut d, &o, &starts, &styles);
        assert_eq!(d.set.first_page_style, "Erste Seite");
        assert_eq!(d.story(BODY).blocks.len(), n0 + 3);
        // zwei Seiten, eigene Startnummer
        o.count = 2;
        o.number = 5;
        let mut d = w.d.clone();
        apply_title(&mut d, &o, &starts, &styles);
        let blocks = &d.story(BODY).blocks;
        let first_break = blocks.iter().filter_map(|b| b.as_para()).filter(|p| p.p.break_before == Some(Break::Page)).count();
        assert!(first_break >= 2);
        assert!(blocks.iter().filter_map(|b| b.as_para()).any(|p| p.p.page_number == Some(5)));
        // umwandeln
        o.convert = true;
        o.count = 1;
        let mut d = w.d.clone();
        apply_title(&mut d, &o, &starts, &styles);
        assert_eq!(d.set.first_page_style, "Erste Seite");
    }

    #[test]
    fn seitennummern_und_spalten() {
        let w = writer();
        let mut d = w.d.clone();
        let o = PnOpts { footer: true, align: TAlign::Right, kind: 3, x_of_y: true, skip_first: true, outer: true };
        apply_page_numbers(&mut d, "Standard", &o);
        let ps = d.styles.page_style("Standard").unwrap();
        assert!(ps.p.footer.on && ps.p.footer.story != 0 && ps.p.footer.story_left != 0);
        assert_eq!(ps.p.num, NumKind::RomanUpper);
        assert_eq!(ps.p.layout, PageLayout::Mirrored);
        assert!(!ps.p.footer.same_first);
        // Spalten für die Vorlage
        let cols = Columns { n: 2, ..Columns::default() };
        apply_columns(&mut d, 0, &cols, "Standard", (w.cur, w.cur), None);
        assert_eq!(d.styles.page_style("Standard").unwrap().p.cols.n, 2);
        // Auswahl wird ein Bereich
        apply_columns(&mut d, 1, &cols, "Standard", (w.cur, w.cur), None);
        assert_eq!(d.sections.len(), 1);
        let items: Vec<(u32, Section)> = d.sections.iter().map(|(i, s)| (*i, Section { name: "Neu".into(), ..s.clone() })).collect();
        apply_sections(&mut d, &items, &[], &[]);
        assert_eq!(d.sections.values().next().unwrap().name, "Neu");
        let id = items[0].0;
        apply_sections(&mut d, &[], &[id], &[]);
        assert!(d.sections.is_empty());
    }

    #[test]
    fn hilfsfunktionen() {
        assert_eq!(format_idx(&PageProps::default()), 1);
        let ws = col_widths(400.0, 2, 20.0, &[]);
        assert!((ws[0].1 - 190.0).abs() < 0.01 && (ws[1].0 - 210.0).abs() < 0.01);
        for i in 0..5 {
            assert_eq!(num_idx(&num_from(i)), i);
        }
    }
}
