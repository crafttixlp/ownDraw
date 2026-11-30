//! Seitenleiste „Seite“: Format, Ausrichtung, Ränder, Seitenvorlagen, Kopf-/Fußzeile, Spalten und Hintergrund der aktuellen Seitenvorlage.
//! Die Werte gehören der Seitenvorlage der Seite, auf der die Schreibmarke steht, und gelten sofort (ein Rückgängig-Schritt je Eingabe).

use super::super::{widgets, Cmd, Writer};
use super::props::{btn_row, field, section, text_cmd};
use crate::app::Shared;
use crate::style::{self, c, fs, pal};
use egui::{pos2, vec2, Rect, RichText, Sense, Stroke, Ui};
use owndraw_core::ownwrite::notes::{self, HfSlot};
use owndraw_core::ownwrite::{styleops, Border, PageLayout, PageProps};

/// Seitenformate: Name, kurze und lange Seite in pt.
const SIZES: [(&str, f32, f32); 6] = [("A3", 841.89, 1190.55), ("A4", 595.28, 841.89), ("A5", 419.53, 595.28), ("B5", 498.9, 708.66), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0)];

/// Randvorlagen: Name, links (innen), rechts (außen), oben, unten, gespiegelt.
const MARGINS: [(&str, f32, f32, f32, f32, bool); 4] = [("Schmal", 36.0, 36.0, 36.0, 36.0, false), ("Normal", 56.69, 56.69, 56.69, 56.69, false), ("Breit", 72.0, 72.0, 72.0, 72.0, false), ("Gespiegelt", 90.0, 72.0, 72.0, 72.0, true)];

/// Spaltenanordnungen: Name, Anzahl, Breitenanteile (leer = gleich).
const COLS: [(&str, u8, &[f32]); 5] = [("Eine Spalte", 1, &[]), ("Zwei Spalten", 2, &[]), ("Drei Spalten", 3, &[]), ("Zwei Spalten, links schmal", 2, &[1.0 / 3.0, 2.0 / 3.0]), ("Zwei Spalten, rechts schmal", 2, &[2.0 / 3.0, 1.0 / 3.0])];

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

/// Welche Spaltenanordnung hat die Seite (Index in `COLS`)?
fn cols_idx(p: &PageProps) -> Option<usize> {
    let ws = &p.cols.widths;
    COLS.iter().position(|(_, n, w)| *n == p.cols.n.max(1) && (w.len() == ws.len() && w.iter().zip(ws).all(|(a, b)| (a - b).abs() < 0.02) || (w.is_empty() && ws.is_empty())))
}

/// Bildknopf einer Spaltenanordnung: Seitenumriss mit Spaltenblöcken.
fn col_btn(ui: &mut Ui, idx: usize, active: bool) -> bool {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    style::btn_bg(ui, rect, &resp, active);
    let col = c(if active { p.accent } else { p.text });
    let page = Rect::from_center_size(rect.center(), vec2(20.0, 24.0));
    ui.painter().rect_stroke(page, 2.0, Stroke::new(1.0, col), egui::StrokeKind::Inside);
    let inner = page.shrink2(vec2(3.0, 3.5));
    let (_, n, ws) = COLS[idx];
    let gap = 2.0;
    let total = inner.width() - gap * (n as f32 - 1.0);
    let mut x = inner.left();
    for i in 0..n as usize {
        let share = ws.get(i).copied().unwrap_or(1.0 / n as f32);
        let wd = total * share;
        ui.painter().rect_filled(Rect::from_min_size(pos2(x, inner.top()), vec2(wd, inner.height())), 1.0, col.gamma_multiply(0.55));
        x += wd + gap;
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, COLS[idx].0));
    resp.on_hover_text(COLS[idx].0).clicked()
}

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let now = sh.now;
    let cur_style = w.cur_page_style();
    let ps = w.d.styles.page_or_default(&cur_style);
    let name = ps.name.clone();
    let orig = ps.p.clone();
    let mut p = orig.clone();
    // Änderungen, die schon selbst ins Dokument geschrieben wurden (Kopfzeile anlegen …): das veraltete `p` nicht mehr schreiben
    let mut skip = false;
    let ro = w.read_only();
    ui.add_enabled_ui(!ro, |ui| {
        format_section(w, ui, sh, &mut p);
        layout_section(ui, &mut p);
        styles_section(w, ui, sh, &name);
        hf_section(w, ui, sh, &mut p, &name, false, &mut skip);
        hf_section(w, ui, sh, &mut p, &name, true, &mut skip);
        columns_section(w, ui, sh, &mut p);
        background_section(w, ui, sh, &mut p);
    });
    if !skip && p != orig {
        w.apply(now, |d| {
            if let Some(s) = d.styles.page_style_mut(&name) {
                s.p = p;
            }
        });
    }
}

// ------------------------------------------------------------------------------------------------ Format

/// Abschnitt „Layout“: für welche Seiten die Vorlage gilt (rechts und links, gespiegelt, nur rechte, nur linke Seiten).
fn layout_section(ui: &mut Ui, p: &mut PageProps) {
    section(ui, "p-layout", "Layout", false, false, |ui| {
        field(ui, "Seitenlayout", |ui| {
            widgets::combo(ui, "wpg-layout", &mut p.layout, &[(PageLayout::Both, "Rechts und links"), (PageLayout::Mirrored, "Gespiegelt"), (PageLayout::OnlyRight, "Nur rechts"), (PageLayout::OnlyLeft, "Nur links")]);
        });
    });
}

fn format_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, p: &mut PageProps) {
    let more = section(ui, "p-format", "Format", true, true, |ui| {
        field(ui, "Größe", |ui| {
            let (short, long) = (p.w.min(p.h), p.w.max(p.h));
            let cur = SIZES.iter().position(|(_, s, l)| near(short, *s) && near(long, *l)).unwrap_or(6) as i32;
            let mut sel = cur;
            let mut items: Vec<(i32, &str)> = SIZES.iter().enumerate().map(|(i, (n, _, _))| (i as i32, *n)).collect();
            items.push((6, "Benutzer"));
            if widgets::combo(ui, "wpg-size", &mut sel, &items) && (0..6).contains(&sel) {
                let (_, s, l) = SIZES[sel as usize];
                (p.w, p.h) = if p.landscape() { (l, s) } else { (s, l) };
            }
        });
        field(ui, "Breite", |ui| {
            widgets::len(ui, &mut p.w, 72.0..=5670.0);
        });
        field(ui, "Höhe", |ui| {
            widgets::len(ui, &mut p.h, 72.0..=5670.0);
        });
        field(ui, "Ausrichtung", |ui| {
            let mut land = p.landscape();
            if widgets::seg(ui, &mut land, &[(false, "Hoch"), (true, "Quer")]) {
                std::mem::swap(&mut p.w, &mut p.h);
            }
        });
        ui.label(RichText::new("Ränder").size(fs::SMALL).color(c(pal().dim)));
        btn_row(ui, |ui| {
            for (n, l, r, t, b, mir) in MARGINS {
                let all = near(p.ml, l) && near(p.mr, r) && near(p.mt, t) && near(p.mb, b);
                let sel = all && (p.layout == PageLayout::Mirrored) == mir;
                if style::chip(ui, n, sel, 28.0).on_hover_text(if mir { "Innen 3,18 cm, außen 2,54 cm" } else { "Alle vier Ränder gleich" }).clicked() {
                    (p.ml, p.mr, p.mt, p.mb) = (l, r, t, b);
                    p.layout = if mir { PageLayout::Mirrored } else if p.layout == PageLayout::Mirrored { PageLayout::Both } else { p.layout };
                }
            }
        });
        let side_max = (p.w * 0.5 - 18.0).max(0.0);
        let top_max = (p.h * 0.5 - 18.0).max(0.0);
        let mirrored = p.layout == PageLayout::Mirrored;
        field(ui, "Oben", |ui| {
            widgets::len(ui, &mut p.mt, 0.0..=top_max);
        });
        field(ui, "Unten", |ui| {
            widgets::len(ui, &mut p.mb, 0.0..=top_max);
        });
        field(ui, if mirrored { "Innen" } else { "Links" }, |ui| {
            widgets::len(ui, &mut p.ml, 0.0..=side_max);
        });
        field(ui, if mirrored { "Außen" } else { "Rechts" }, |ui| {
            widgets::len(ui, &mut p.mr, 0.0..=side_max);
        });
    });
    if more {
        w.run(Cmd::PageDialog, sh, ui.ctx());
    }
}

// ------------------------------------------------------------------------------------------------ Vorlagen

fn styles_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, name: &str) {
    let now = sh.now;
    let names: Vec<String> = w.d.styles.page.iter().filter(|s| !s.hidden || s.name == name).map(|s| s.name.clone()).collect();
    section(ui, "p-vorlagen", "Seitenvorlagen", false, true, |ui| {
        widgets::hint(ui, &format!("Diese Seite nutzt „{name}“."));
        let mut sel = names.iter().position(|n| n == name).unwrap_or(usize::MAX);
        for (i, n) in names.iter().enumerate() {
            if widgets::radio(ui, &mut sel, i, n) {
                let cur = w.cur;
                let n = n.clone();
                w.apply(now, |d| styleops::apply_page_style(d, cur, &n));
            }
        }
        widgets::hint(ui, "Die Vorlage gilt ab dem Absatz an der Schreibmarke, am Dokumentanfang schon für die erste Seite.");
    });
}

// ------------------------------------------------------------------------------------------------ Kopf- und Fußzeile

/// Legt den Inhalt der Kopf-/Fußzeile für linke Seiten bzw. die erste Seite an (schaltet „gleicher Inhalt“ aus).
fn ensure(w: &mut Writer, now: f64, name: &str, footer: bool, slot: HfSlot) {
    w.apply(now, |d| if footer { notes::ensure_footer(d, name, slot) } else { notes::ensure_header(d, name, slot) });
}

fn hf_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, p: &mut PageProps, name: &str, footer: bool, skip: &mut bool) {
    let now = sh.now;
    let (id, title, on_label) = if footer { ("p-footer", "Fußzeile", "Fußzeile einschalten") } else { ("p-header", "Kopfzeile", "Kopfzeile einschalten") };
    let h = if footer { &mut p.footer } else { &mut p.header };
    let more = section(ui, id, title, true, false, |ui| {
        let mut on = h.on;
        if widgets::check(ui, &mut on, on_label) {
            if on {
                w.enter_header(footer, true, now);
            } else {
                w.apply(now, |d| if footer { notes::set_footer_on(d, name, false) } else { notes::set_header_on(d, name, false) });
            }
            *skip = true;
        }
        if !h.on {
            return;
        }
        if style::outline_btn(ui, if footer { "Fußzeile bearbeiten" } else { "Kopfzeile bearbeiten" }, 28.0).clicked() {
            w.enter_header(footer, true, now);
            *skip = true;
        }
        field(ui, "Abstand", |ui| {
            widgets::len(ui, &mut h.spacing, 0.0..=300.0);
        });
        widgets::check(ui, &mut h.auto_height, "Höhe passt sich an");
        field(ui, if h.auto_height { "Mindesthöhe" } else { "Höhe" }, |ui| {
            widgets::len(ui, &mut h.height, 6.0..=600.0);
        });
        field(ui, "Rand links", |ui| {
            widgets::len(ui, &mut h.margin_l, 0.0..=300.0);
        });
        field(ui, "Rand rechts", |ui| {
            widgets::len(ui, &mut h.margin_r, 0.0..=300.0);
        });
        let mut same = h.same_lr;
        if widgets::check(ui, &mut same, "Gleicher Inhalt links und rechts") {
            if same {
                h.same_lr = true;
            } else {
                ensure(w, now, name, footer, HfSlot::Left);
                *skip = true;
            }
        }
        let mut diff = !h.same_first;
        if widgets::check(ui, &mut diff, "Erste Seite anders") {
            if diff {
                ensure(w, now, name, footer, HfSlot::First);
                *skip = true;
            } else {
                h.same_first = true;
            }
        }
    });
    if more {
        w.run(Cmd::PageDialog, sh, ui.ctx());
    }
}

// ------------------------------------------------------------------------------------------------ Spalten

fn columns_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, p: &mut PageProps) {
    let more = section(ui, "p-cols", "Spalten", true, false, |ui| {
        let cur = cols_idx(p);
        btn_row(ui, |ui| {
            for i in 0..COLS.len() {
                if col_btn(ui, i, cur == Some(i)) {
                    p.cols.n = COLS[i].1;
                    p.cols.widths = COLS[i].2.to_vec();
                }
            }
        });
        if p.cols.n > 1 {
            field(ui, "Abstand", |ui| {
                widgets::len(ui, &mut p.cols.gap, 0.0..=200.0);
            });
            let mut line = p.cols.sep.visible();
            if widgets::check(ui, &mut line, "Trennlinie") {
                p.cols.sep = if line { Border::solid(0.5, 0xFF00_0000) } else { Border::NONE };
            }
        }
    });
    if more {
        w.run(Cmd::Columns, sh, ui.ctx());
    }
}

// ------------------------------------------------------------------------------------------------ Hintergrund

fn background_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, p: &mut PageProps) {
    section(ui, "p-bg", "Hintergrund", false, false, |ui| {
        field(ui, "Seitenfarbe", |ui| {
            let mut col = Some(p.bg).filter(|x| *x != 0);
            if widgets::color_btn(ui, "wpg-bg", &mut col, "Keine Füllung") {
                p.bg = col.map(|x| x | 0xFF00_0000).unwrap_or(0);
                p.fill = Default::default();
            }
        });
        ui.collapsing("Fläche: Verlauf, Bild, Muster …", |ui| {
            widgets::fill_field(ui, "wpg-fill-ed", &mut p.bg, &mut p.fill);
        });
        text_cmd(w, ui, sh, Cmd::Watermark, "Wasserzeichen …");
    });
}
