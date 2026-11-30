//! Seitenleiste „Eigenschaften“: Vorlage, Zeichen, Absatz, Tabelle, Bild/Rahmen/Form – je nachdem, wo die Schreibmarke steht.
//! Alle Werte ändern sofort das Dokument; Zahlenfelder schreiben erst beim Bestätigen (ein Rückgängig-Schritt je Eingabe).
//! Die kleinen Bausteine (`section`, `field`, `cmd_btn` …) benutzt auch `page.rs`.

use super::super::cmd::{self, Icon};
use super::super::{exec, widgets, Cmd, Writer};
use crate::app::Shared;
use crate::style::{self, btn_r, c, fs, pal, sp};
use egui::{pos2, vec2, Align, CornerRadius, Layout, Rect, RichText, Sense, Shape, Stroke, Ui};
use owndraw_core::ownwrite::table::{self, BorderSet};
use owndraw_core::ownwrite::{Anchor, Border, CharProps, Frame, FrameKind, ImageFilter, ImageMode, LineSpacing, ParaProps, RowHeight, Wrap};
use std::ops::RangeInclusive;

/// Zustand dieses Bereichs (nur Eingaben, die zwischen zwei Bildern leben müssen).
pub struct State {
    /// Linienbreite und -farbe der Tabellen-Umrandungs-Schnellwahl.
    pub line_w: f32,
    pub line_col: Option<u32>,
    /// Schieberegler „Transparenz“ während des Ziehens: (Rahmen, Wert in %).
    transp: Option<(u32, f32)>,
    /// Alternativtext während des Tippens: (Rahmen, Text), und ob das Feld gerade den Fokus hat.
    alt: (u32, String),
    alt_focus: bool,
}

impl Default for State {
    fn default() -> Self {
        State { line_w: 0.75, line_col: Some(0xFF00_0000), transp: None, alt: (0, String::new()), alt_focus: false }
    }
}

// ------------------------------------------------------------------------------------------------ Bausteine

/// Breite der Beschriftung in `field`.
const FIELD_W: f32 = 96.0;

/// Einklappbarer Abschnitt mit Überschrift; `more` zeigt rechts den Knopf „Mehr …“ (liefert dann true, wenn er gedrückt wurde).
pub fn section(ui: &mut Ui, id: &str, title: &str, more: bool, open_default: bool, body: impl FnOnce(&mut Ui)) -> bool {
    let p = pal();
    let key = ui.make_persistent_id(("w-sec", id));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(open_default);
    ui.add_space(sp::XS);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    let more_w = if more { 64.0 } else { 0.0 };
    let more_rect = Rect::from_min_max(pos2(rect.right() - more_w, rect.top() + 2.0), pos2(rect.right(), rect.bottom() - 2.0));
    let mr = more.then(|| ui.interact(more_rect, key.with("more"), Sense::click()));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(btn_r()), c(p.hover));
    }
    // Pfeil (selbst gemalt): zu = nach rechts, offen = nach unten
    let m = pos2(rect.left() + 12.0, rect.center().y);
    let pts = if open { vec![m + vec2(-4.5, -2.5), m + vec2(4.5, -2.5), m + vec2(0.0, 3.0)] } else { vec![m + vec2(-2.5, -4.5), m + vec2(-2.5, 4.5), m + vec2(3.0, 0.0)] };
    ui.painter().add(Shape::convex_polygon(pts, c(p.dim), Stroke::NONE));
    ui.painter().text(pos2(rect.left() + 26.0, rect.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(fs::SECTION), c(p.text));
    let mut more_hit = false;
    if let Some(mr) = mr {
        if mr.hovered() {
            ui.painter().rect_filled(more_rect, CornerRadius::same(btn_r()), c(p.active));
        }
        ui.painter().text(more_rect.center(), egui::Align2::CENTER_CENTER, "Mehr …", egui::FontId::proportional(fs::SMALL), c(p.accent));
        more_hit = mr.on_hover_text("Alle Einstellungen im Dialog").clicked();
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if resp.clicked() && !more_hit {
        open = !open;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    if open {
        ui.add_space(sp::XS);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = vec2(sp::XS, sp::S);
            body(ui)
        });
        ui.add_space(sp::XS);
    }
    let y = ui.cursor().top();
    ui.painter().line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, c(p.line)));
    ui.add_space(sp::XS);
    more_hit
}

/// Zeile „Beschriftung … Bedienelement“ (schmal: Beschriftung 96 pt breit, Element daneben).
pub fn field<R>(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.allocate_ui_with_layout(vec2(FIELD_W, 28.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(vec2(FIELD_W, 28.0));
            ui.add(egui::Label::new(RichText::new(label).size(fs::BODY)).truncate());
        });
        body(ui)
    })
    .inner
}

/// Umbrechende Reihe dicht nebeneinander liegender Knöpfe.
pub fn btn_row(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        body(ui)
    });
}

/// Hinweistext eines Befehls: Beschriftung ohne „…“, mit Tastenkürzel.
fn tip(i: &cmd::Info) -> String {
    let l = i.label.trim_end_matches('…').trim();
    if i.keys.is_empty() { l.to_string() } else { format!("{l} ({})", i.keys) }
}

/// Knopf für einen Befehl: Icon-Knopf (eingerastet, wenn aktiv), ohne Icon ein Text-Chip mit dem Befehlsnamen.
pub fn cmd_btn(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, cmd: Cmd) {
    let Some(i) = cmd::info(cmd) else { return };
    if i.icon == Icon::None {
        chip_cmd(w, ui, sh, cmd, i.label.trim_end_matches('…').trim());
    } else if widgets::icon_btn(ui, i.icon, &tip(i), exec::checked(w, cmd), exec::enabled(w, cmd)).clicked() {
        w.run(cmd, sh, ui.ctx());
    }
}

/// Text-Chip für einen Befehl mit eigener Kurzbeschriftung (Hinweis: voller Befehlsname).
pub fn chip_cmd(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, cmd: Cmd, short: &str) {
    let Some(i) = cmd::info(cmd) else { return };
    let (on, en) = (exec::checked(w, cmd), exec::enabled(w, cmd));
    let r = ui.add_enabled_ui(en, |ui| style::chip(ui, short, on, 28.0)).inner.on_hover_text(tip(i));
    if r.clicked() {
        w.run(cmd, sh, ui.ctx());
    }
}

/// Textknopf (Nebenaktion) für einen Befehl.
pub fn text_cmd(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, cmd: Cmd, label: &str) {
    let Some(i) = cmd::info(cmd) else { return };
    let en = exec::enabled(w, cmd);
    let r = ui.add_enabled_ui(en, |ui| style::outline_btn(ui, label, 28.0)).inner.on_hover_text(tip(i));
    if r.clicked() {
        w.run(cmd, sh, ui.ctx());
    }
}

/// Schalter für einen Befehl als Kontrollkästchen.
fn check_cmd(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, cmd: Cmd) {
    let mut on = exec::checked(w, cmd);
    if widgets::check(ui, &mut on, cmd::label(cmd).trim_end_matches('…')) {
        w.run(cmd, sh, ui.ctx());
    }
}

/// „12“ oder „10,5“.
fn fmt_pt(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{}", v.round() as i32) } else { format!("{:.1}", v).replace('.', ",") }
}

/// Zahl aus Eingabe wie „10,5 pt“.
fn parse_pt(t: &str) -> Option<f32> {
    t.trim().trim_end_matches("pt").trim().replace(',', ".").parse::<f32>().ok().filter(|x| x.is_finite())
}

// ------------------------------------------------------------------------------------------------ Gesamtansicht

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ro = w.read_only();
    ui.add_enabled_ui(!ro, |ui| {
        let frame = w.sel_frame().and_then(|id| w.d.frames.get(&id).cloned().map(|f| (id, f)));
        let text_ok = frame.as_ref().is_none_or(|(_, f)| f.story().is_some());
        if let Some((id, f)) = frame {
            frame_sections(w, ui, sh, id, f);
        }
        if text_ok {
            style_section(w, ui, sh);
            char_section(w, ui, sh);
            para_section(w, ui, sh);
            if let Some(t) = w.table_ctx() {
                table_section(w, ui, sh, t);
            }
        }
    });
}

// ------------------------------------------------------------------------------------------------ Vorlage

fn style_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let f = w.fmt();
    let names: Vec<String> = w.d.styles.para.iter().filter(|s| !s.hidden || Some(&s.name) == f.pstyle.as_ref()).map(|s| s.name.clone()).collect();
    let now = sh.now;
    section(ui, "vorlage", "Vorlage", false, true, |ui| {
        let mut cur = f.pstyle.clone().unwrap_or_else(|| "(gemischt)".into());
        if widgets::combo_str(ui, "wp-pstyle", &mut cur, &names, ui.available_width()) && names.contains(&cur) {
            w.set_para_style(&cur, now);
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            text_cmd(w, ui, sh, Cmd::UpdateStyle, "Aktualisieren");
            text_cmd(w, ui, sh, Cmd::NewStyle, "Neue Vorlage …");
        });
    });
}

// ------------------------------------------------------------------------------------------------ Zeichen

/// Stufen der Laufweite (pt): Beschriftung.
const GAPS: [(f32, &str); 5] = [(-1.5, "Sehr eng"), (-0.75, "Eng"), (0.0, "Normal"), (1.5, "Weit"), (3.0, "Sehr weit")];

fn char_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let f = w.fmt();
    let ch = &f.ch;
    let now = sh.now;
    let more = section(ui, "zeichen", "Zeichen", true, true, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let mut font = ch.font.clone().unwrap_or_default();
            if widgets::font_combo(ui, "wp-font", &mut font, (ui.available_width() - 88.0).max(90.0)) && !font.trim().is_empty() {
                w.set_font(font.trim(), now);
            }
            let sizes: Vec<String> = widgets::SIZES.iter().map(|s| fmt_pt(*s)).collect();
            let mut t = ch.size.map(fmt_pt).unwrap_or_default();
            if widgets::combo_edit(ui, "wp-size", &mut t, &sizes, 84.0) {
                if let Some(x) = parse_pt(&t) {
                    w.set_size(x, now);
                }
            }
        });
        btn_row(ui, |ui| {
            for k in [Cmd::FontDown, Cmd::FontUp, Cmd::Bold, Cmd::Italic, Cmd::Underline, Cmd::Strike, Cmd::Sup, Cmd::Sub] {
                cmd_btn(w, ui, sh, k);
            }
        });
        btn_row(ui, |ui| {
            chip_cmd(w, ui, sh, Cmd::Shadow, "Schatten");
            chip_cmd(w, ui, sh, Cmd::Outline, "Kontur");
        });
        field(ui, "Schriftfarbe", |ui| {
            let mut col = ch.color.filter(|x| *x != 0);
            if widgets::color_btn(ui, "wp-fcol", &mut col, "Automatisch") {
                w.set_font_color(col.map(|x| x | 0xFF00_0000).unwrap_or(0), now);
            }
        });
        field(ui, "Hervorhebung", |ui| {
            let mut col = ch.highlight.filter(|x| *x != 0);
            if widgets::color_btn(ui, "wp-hcol", &mut col, "Keine Hervorhebung") {
                w.set_highlight(col.map(|x| x | 0xFF00_0000).unwrap_or(0), now);
            }
        });
        field(ui, "Laufweite", |ui| {
            let cur = ch.spacing.map(|s| GAPS.iter().position(|(g, _)| (g - s).abs() < 0.01).map(|i| i as i32).unwrap_or(98)).unwrap_or(99);
            let mut sel = cur;
            let mut items: Vec<(i32, &str)> = GAPS.iter().enumerate().map(|(i, (_, l))| (i as i32, *l)).collect();
            match cur {
                98 => items.push((98, "Eigene Werte")),
                99 => items.push((99, "Gemischt")),
                _ => {}
            }
            if widgets::combo(ui, "wp-gap", &mut sel, &items) && (0..5).contains(&sel) {
                w.set_char(&CharProps { spacing: Some(GAPS[sel as usize].0), ..Default::default() }, now);
            }
        });
        if widgets::icon_text_btn(ui, Icon::ClearFormat, "Formatierung löschen", false).on_hover_text(tip(cmd::info(Cmd::ClearFormat).unwrap())).clicked() {
            w.run(Cmd::ClearFormat, sh, ui.ctx());
        }
    });
    if more {
        w.run(Cmd::CharDialog, sh, ui.ctx());
    }
}

// ------------------------------------------------------------------------------------------------ Absatz

/// Längenfeld für einen Absatzwert (leeres Feld = gemischt, ändert nichts).
fn para_len(w: &mut Writer, ui: &mut Ui, now: f64, label: &str, cur: Option<f32>, range: RangeInclusive<f32>, set: fn(&mut ParaProps, f32)) {
    field(ui, label, |ui| {
        let mut v = cur;
        if widgets::opt_len(ui, &mut v, range, 0.0).changed() {
            if let Some(x) = v {
                let mut p = ParaProps::default();
                set(&mut p, x);
                w.set_para(&p, now);
            }
        }
    });
}

/// Zahlenwert eines Zeilenabstands.
fn ls_val(l: LineSpacing) -> f32 {
    match l {
        LineSpacing::Prop(x) | LineSpacing::AtLeast(x) | LineSpacing::Leading(x) | LineSpacing::Fixed(x) => x,
    }
}

fn para_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared) {
    let f = w.fmt();
    let pa = &f.pa;
    let now = sh.now;
    let lists: Vec<String> = std::iter::once("Keine Liste".to_string()).chain(w.d.styles.list.iter().filter(|s| !s.hidden).map(|s| s.name.clone())).collect();
    let more = section(ui, "absatz", "Absatz", true, true, |ui| {
        btn_row(ui, |ui| {
            for k in [Cmd::AlignLeft, Cmd::AlignCenter, Cmd::AlignRight, Cmd::AlignJustify] {
                cmd_btn(w, ui, sh, k);
            }
        });
        btn_row(ui, |ui| {
            for k in [Cmd::Bullets, Cmd::Numbers, Cmd::ListPromote, Cmd::ListDemote, Cmd::Outdent, Cmd::Indent, Cmd::ParaSpaceDown, Cmd::ParaSpaceUp] {
                cmd_btn(w, ui, sh, k);
            }
        });
        let mut cur = f.list.as_ref().map(|(n, _)| n.clone()).unwrap_or_else(|| "Keine Liste".into());
        if widgets::combo_str(ui, "wp-list", &mut cur, &lists, ui.available_width()) {
            if cur == "Keine Liste" {
                w.run(Cmd::NoList, sh, ui.ctx());
            } else {
                w.set_para(&ParaProps { list: Some(cur), ..Default::default() }, now);
            }
        }
        field(ui, "Hintergrund", |ui| {
            let mut col = pa.bg.filter(|x| *x != 0);
            if widgets::color_btn(ui, "wp-pbg", &mut col, "Keine Füllung") {
                w.set_para_bg(col.map(|x| x | 0xFF00_0000).unwrap_or(0), now);
            }
        });
        ui.collapsing("Fläche: Verlauf, Bild, Muster …", |ui| {
            let none = owndraw_core::ownwrite::Fill::default();
            let mut fe = owndraw_core::ownwrite::Fill::eff(pa.bg.unwrap_or(0), pa.fill.as_ref().unwrap_or(&none));
            if widgets::fill_edit_ctx(ui, "wp-pfill-ed", &mut fe) {
                let (b, fl) = fe.store();
                w.set_para(&ParaProps { bg: Some(b), fill: Some(fl), ..Default::default() }, now);
            }
        });
        para_len(w, ui, now, "Abstand über", pa.space_before, 0.0..=720.0, |p, x| p.space_before = Some(x));
        para_len(w, ui, now, "Abstand unter", pa.space_after, 0.0..=720.0, |p, x| p.space_after = Some(x));
        para_len(w, ui, now, "Einzug vor", pa.indent_left, -720.0..=1440.0, |p, x| p.indent_left = Some(x));
        para_len(w, ui, now, "Einzug hinter", pa.indent_right, -720.0..=1440.0, |p, x| p.indent_right = Some(x));
        para_len(w, ui, now, "Erste Zeile", pa.indent_first, -720.0..=1440.0, |p, x| p.indent_first = Some(x));
        // Zeilenabstand: Art + Wert
        let ls = pa.line_spacing;
        let near = |x: f32, y: f32| (x - y).abs() < 0.005;
        let idx = match ls {
            None => 99,
            Some(LineSpacing::Prop(x)) => [1.0, 1.15, 1.5, 2.0].iter().position(|y| near(x, *y)).map(|i| i as i32).unwrap_or(4),
            Some(LineSpacing::AtLeast(_)) => 5,
            Some(LineSpacing::Fixed(_)) => 6,
            Some(LineSpacing::Leading(_)) => 7,
        };
        field(ui, "Zeilenabstand", |ui| {
            let mut items: Vec<(i32, &str)> = vec![(0, "Einfach"), (1, "1,15"), (2, "1,5"), (3, "Doppelt"), (4, "Proportional"), (5, "Mindestens"), (6, "Fest"), (7, "Durchschuss")];
            if idx == 99 {
                items.push((99, "Gemischt"));
            }
            let mut sel = idx;
            if widgets::combo(ui, "wp-ls", &mut sel, &items) {
                let v = ls.map(ls_val);
                let prop = |d: f32| match ls {
                    Some(LineSpacing::Prop(x)) => x,
                    _ => d,
                };
                let new = match sel {
                    0..=3 => LineSpacing::Prop([1.0, 1.15, 1.5, 2.0][sel as usize]),
                    4 => LineSpacing::Prop(prop(1.0)),
                    5 => LineSpacing::AtLeast(v.filter(|_| !matches!(ls, Some(LineSpacing::Prop(_)))).unwrap_or(12.0)),
                    6 => LineSpacing::Fixed(v.filter(|_| !matches!(ls, Some(LineSpacing::Prop(_)))).unwrap_or(14.0)),
                    _ => LineSpacing::Leading(v.filter(|_| !matches!(ls, Some(LineSpacing::Prop(_)))).unwrap_or(2.0)),
                };
                w.set_para(&ParaProps { line_spacing: Some(new), ..Default::default() }, now);
            }
        });
        if let Some(l) = ls.filter(|_| idx >= 4) {
            field(ui, "Wert", |ui| {
                let mut v = ls_val(l);
                let ch = match l {
                    LineSpacing::Prop(_) => widgets::percent(ui, &mut v, 0.1..=10.0).changed(),
                    _ => widgets::len(ui, &mut v, 0.0..=720.0).changed(),
                };
                if ch {
                    let new = match l {
                        LineSpacing::Prop(_) => LineSpacing::Prop(v),
                        LineSpacing::AtLeast(_) => LineSpacing::AtLeast(v),
                        LineSpacing::Fixed(_) => LineSpacing::Fixed(v),
                        LineSpacing::Leading(_) => LineSpacing::Leading(v),
                    };
                    w.set_para(&ParaProps { line_spacing: Some(new), ..Default::default() }, now);
                }
            });
        }
    });
    if more {
        w.run(Cmd::ParaDialog, sh, ui.ctx());
    }
}

// ------------------------------------------------------------------------------------------------ Tabelle

/// Knopf der Umrandungs-Schnellwahl: Vorschau eines Quadrats mit den Linien, die gesetzt werden.
fn border_btn(ui: &mut Ui, which: BorderSet, tip: &str) -> bool {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    style::btn_bg(ui, rect, &resp, false);
    let q = Rect::from_center_size(rect.center(), vec2(16.0, 16.0));
    let (faint, bold) = (Stroke::new(1.0, c(p.disabled)), Stroke::new(2.0, c(p.text)));
    let m = q.center();
    let edges = [([q.left_top(), q.right_top()], BorderSet::Top), ([q.left_bottom(), q.right_bottom()], BorderSet::Bottom), ([q.left_top(), q.left_bottom()], BorderSet::Left), ([q.right_top(), q.right_bottom()], BorderSet::Right)];
    let hmid = [pos2(q.left(), m.y), pos2(q.right(), m.y)];
    let vmid = [pos2(m.x, q.top()), pos2(m.x, q.bottom())];
    let pt = ui.painter();
    for (seg, _) in &edges {
        pt.line_segment(*seg, faint);
    }
    pt.line_segment(hmid, faint);
    pt.line_segment(vmid, faint);
    let outer = matches!(which, BorderSet::Box | BorderSet::All);
    for (seg, side) in &edges {
        if outer || *side == which {
            pt.line_segment(*seg, bold);
        }
    }
    if matches!(which, BorderSet::All | BorderSet::Inner | BorderSet::InnerH) {
        pt.line_segment(hmid, bold);
    }
    if matches!(which, BorderSet::All | BorderSet::Inner | BorderSet::InnerV) {
        pt.line_segment(vmid, bold);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    resp.on_hover_text(tip).clicked()
}

fn table_section(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, t: (u32, usize, usize, usize, usize, usize)) {
    let (s, b, r0, c0, r1, c1) = t;
    let now = sh.now;
    let (row_h, col_w, bg) = match w.d.table(s, b) {
        Some(tb) => (tb.rows.get(r0).map(|r| r.h), tb.cols.get(c0).copied(), tb.cell(r0, c0).map(|cl| cl.p.bg).unwrap_or(0)),
        None => (None, None, 0),
    };
    let more = section(ui, "tabelle", "Tabelle", true, true, |ui| {
        btn_row(ui, |ui| {
            for k in [Cmd::RowAbove, Cmd::RowBelow, Cmd::ColBefore, Cmd::ColAfter] {
                cmd_btn(w, ui, sh, k);
            }
            ui.add_space(sp::S);
            for k in [Cmd::DelRows, Cmd::DelCols, Cmd::DelTable] {
                cmd_btn(w, ui, sh, k);
            }
        });
        btn_row(ui, |ui| {
            cmd_btn(w, ui, sh, Cmd::MergeCells);
            cmd_btn(w, ui, sh, Cmd::SplitCells);
            ui.add_space(sp::S);
            for k in [Cmd::CellVAlign(0), Cmd::CellVAlign(1), Cmd::CellVAlign(2)] {
                cmd_btn(w, ui, sh, k);
            }
        });
        ui.label(RichText::new("Auswählen").size(fs::SMALL).color(c(pal().dim)));
        btn_row(ui, |ui| {
            for (k, l) in [(Cmd::SelCell, "Zelle"), (Cmd::SelRow, "Zeile"), (Cmd::SelCol, "Spalte"), (Cmd::SelTable, "Tabelle")] {
                chip_cmd(w, ui, sh, k, l);
            }
        });
        field(ui, "Zeilenhöhe", |ui| {
            let mut v = match row_h {
                Some(RowHeight::AtLeast(x)) | Some(RowHeight::Fixed(x)) => Some(x),
                _ => None,
            };
            if widgets::opt_len(ui, &mut v, 6.0..=1200.0, 0.0).changed() {
                let new = match (v, row_h) {
                    (None, _) => RowHeight::Auto,
                    (Some(x), Some(RowHeight::Fixed(_))) => RowHeight::Fixed(x),
                    (Some(x), _) => RowHeight::AtLeast(x),
                };
                w.apply(now, |d| (r0..=r1).for_each(|r| table::set_row_height(d, s, b, r, new)));
            }
        });
        widgets::hint(ui, "Leere Höhe = passt sich dem Inhalt an.");
        field(ui, "Spaltenbreite", |ui| {
            let mut v = col_w.unwrap_or(0.0);
            if widgets::len(ui, &mut v, 12.0..=2000.0).changed() {
                w.apply(now, |d| (c0..=c1).for_each(|cc| table::set_col_width(d, s, b, cc, v)));
            }
        });
        btn_row(ui, |ui| {
            for (k, l) in [(Cmd::RowOptimal, "Optimale Höhe"), (Cmd::ColOptimal, "Optimale Breite"), (Cmd::RowsDistribute, "Zeilen verteilen"), (Cmd::ColsDistribute, "Spalten verteilen")] {
                text_cmd(w, ui, sh, k, l);
            }
        });
        field(ui, "Zellhintergrund", |ui| {
            let mut col = Some(bg).filter(|x| *x != 0);
            if widgets::color_btn(ui, "wp-cbg", &mut col, "Keine Füllung") {
                w.set_cell_bg(col.map(|x| x | 0xFF00_0000).unwrap_or(0), now);
            }
        });
        ui.label(RichText::new("Umrandung").size(fs::SMALL).color(c(pal().dim)));
        let (lw, lc) = (w.side.props.line_w, w.side.props.line_col);
        let line = Border::solid(lw, lc.map(|x| x | 0xFF00_0000).unwrap_or(0xFF00_0000));
        btn_row(ui, |ui| {
            let sets = [(BorderSet::None, "Keine Linien"), (BorderSet::Box, "Außenrahmen"), (BorderSet::All, "Alle Linien"), (BorderSet::Inner, "Innenlinien"), (BorderSet::Left, "Links"), (BorderSet::Right, "Rechts"), (BorderSet::Top, "Oben"), (BorderSet::Bottom, "Unten")];
            for (k, tp) in sets {
                if border_btn(ui, k, tp) {
                    w.set_cell_borders(k, if k == BorderSet::None { Border::NONE } else { line }, now);
                }
            }
        });
        field(ui, "Linienbreite", |ui| {
            widgets::line_width_combo(ui, "wp-lw", &mut w.side.props.line_w);
        });
        field(ui, "Linienfarbe", |ui| {
            widgets::color_btn(ui, "wp-lc", &mut w.side.props.line_col, "Automatisch");
        });
        check_cmd(w, ui, sh, Cmd::RepeatHeader);
        check_cmd(w, ui, sh, Cmd::RowSplit);
    });
    if more {
        w.run(Cmd::TableProps, sh, ui.ctx());
    }
}

// ------------------------------------------------------------------------------------------------ Bild / Rahmen / Form

/// Färbt eine Zahl zwischen 0 und 100 (Prozent Transparenz) aus der Deckkraft 0..=255 zurück und umgekehrt.
fn transparency(opacity: u8) -> f32 {
    (100.0 - opacity as f32 / 255.0 * 100.0).round()
}

fn frame_sections(w: &mut Writer, ui: &mut Ui, sh: &mut Shared, id: u32, f: Frame) {
    let now = sh.now;
    let orig = f.clone();
    let mut fr = f;
    let is_img = matches!(fr.kind, FrameKind::Image(_));
    let title = match fr.kind {
        FrameKind::Image(_) => "Bild: Position und Größe",
        FrameKind::Shape { .. } => "Form: Position und Größe",
        _ => "Position und Größe",
    };
    let more = section(ui, "f-pos", title, true, true, |ui| {
        field(ui, "Breite", |ui| {
            let mut v = fr.w;
            if widgets::len(ui, &mut v, 6.0..=4000.0).changed() {
                if fr.keep_ratio && fr.w > 0.0 {
                    fr.h = (fr.h * v / fr.w).clamp(6.0, 4000.0);
                }
                fr.w = v;
            }
        });
        field(ui, "Höhe", |ui| {
            let mut v = fr.h;
            if widgets::len(ui, &mut v, 6.0..=4000.0).changed() {
                if fr.keep_ratio && fr.h > 0.0 {
                    fr.w = (fr.w * v / fr.h).clamp(6.0, 4000.0);
                }
                fr.h = v;
            }
        });
        widgets::check(ui, &mut fr.keep_ratio, "Seitenverhältnis halten");
        field(ui, "Drehung", |ui| {
            let mut r = fr.rot;
            if widgets::num(ui, &mut r, 0.0..=360.0, 1.0, 0, "°").changed() {
                fr.rot = r.rem_euclid(360.0);
            }
        });
        btn_row(ui, |ui| {
            for k in [Cmd::RotateLeft, Cmd::RotateRight, Cmd::FlipH, Cmd::FlipV] {
                cmd_btn(w, ui, sh, k);
            }
        });
        // Beschreibung für Screenreader: erst beim Verlassen des Feldes schreiben
        if w.side.props.alt.0 != id || !w.side.props.alt_focus {
            w.side.props.alt = (id, fr.alt.clone());
        }
        field(ui, "Beschreibung", |ui| {
            let r = widgets::text(ui, &mut w.side.props.alt.1, "Alternativtext");
            w.side.props.alt_focus = r.has_focus();
            if r.lost_focus() {
                fr.alt = w.side.props.alt.1.clone();
            }
        });
        if is_img {
            btn_row(ui, |ui| {
                chip_cmd(w, ui, sh, Cmd::Crop, "Zuschneiden");
                text_cmd(w, ui, sh, Cmd::ReplaceImage, "Ersetzen …");
                text_cmd(w, ui, sh, Cmd::OriginalSize, "Originalgröße");
            });
        } else {
            let label = if matches!(fr.kind, FrameKind::Text { .. } | FrameKind::Shape { .. }) { "Text bearbeiten" } else { "Bearbeiten …" };
            text_cmd(w, ui, sh, Cmd::EditObject, label);
        }
    });
    if more {
        w.run(if is_img { Cmd::ImageProps } else { Cmd::FrameProps }, sh, ui.ctx());
    }
    section(ui, "f-wrap", "Umlauf", false, true, |ui| {
        btn_row(ui, |ui| {
            for k in [Wrap::None, Wrap::Parallel, Wrap::Optimal, Wrap::Before, Wrap::After, Wrap::Through] {
                cmd_btn(w, ui, sh, Cmd::WrapTo(k));
            }
        });
        if fr.wrap == Wrap::Through {
            check_cmd(w, ui, sh, Cmd::WrapBehind);
        }
        field(ui, "Abstand seitlich", |ui| {
            let mut v = fr.margin[0];
            if widgets::len(ui, &mut v, 0.0..=300.0).changed() {
                fr.margin[0] = v;
                fr.margin[1] = v;
            }
        });
        field(ui, "Oben und unten", |ui| {
            let mut v = fr.margin[2];
            if widgets::len(ui, &mut v, 0.0..=300.0).changed() {
                fr.margin[2] = v;
                fr.margin[3] = v;
            }
        });
    });
    section(ui, "f-shadow", "Schatten", false, true, |ui| {
        field(ui, "Versatz", |ui| {
            let mut v = fr.borders.shadow;
            if widgets::len(ui, &mut v, 0.0..=36.0).changed() {
                fr.borders.shadow = v.max(0.0);
            }
        });
        if fr.borders.shadow > 0.0 {
            field(ui, "Farbe", |ui| {
                let mut col = Some(if fr.borders.shadow_color >> 24 == 0 { 0xFF80_8080 } else { fr.borders.shadow_color });
                if widgets::color_btn(ui, "wp-fshadow", &mut col, "") {
                    if let Some(cc) = col {
                        fr.borders.shadow_color = cc | 0xFF00_0000;
                    }
                }
            });
        }
    });
    section(ui, "f-anchor", "Verankerung", false, true, |ui| {
        btn_row(ui, |ui| {
            for (a, l) in [(Anchor::Page, "Seite"), (Anchor::Para, "Absatz"), (Anchor::Frame, "Rahmen"), (Anchor::Char, "Zeichen"), (Anchor::AsChar, "Als Zeichen")] {
                chip_cmd(w, ui, sh, Cmd::AnchorTo(a), l);
            }
        });
    });
    section(ui, "f-order", "Anordnen", false, true, |ui| {
        btn_row(ui, |ui| {
            for k in [Cmd::ZFront, Cmd::ZForward, Cmd::ZBackward, Cmd::ZBack] {
                cmd_btn(w, ui, sh, k);
            }
        });
        btn_row(ui, |ui| {
            for (n, l) in [(0, "Links"), (1, "Mitte"), (2, "Rechts")] {
                chip_cmd(w, ui, sh, Cmd::ObjAlign(n), l);
            }
        });
        btn_row(ui, |ui| {
            for (n, l) in [(3, "Oben"), (4, "Mittig"), (5, "Unten")] {
                chip_cmd(w, ui, sh, Cmd::ObjAlign(n), l);
            }
        });
        btn_row(ui, |ui| {
            chip_cmd(w, ui, sh, Cmd::ObjDistribute(0), "Waagerecht verteilen");
            chip_cmd(w, ui, sh, Cmd::ObjDistribute(1), "Senkrecht verteilen");
        });
        btn_row(ui, |ui| {
            chip_cmd(w, ui, sh, Cmd::ObjGroup, "Gruppieren");
            chip_cmd(w, ui, sh, Cmd::ObjUngroup, "Aufheben");
            chip_cmd(w, ui, sh, Cmd::ObjGroupEnter, "Betreten");
            chip_cmd(w, ui, sh, Cmd::ObjGroupLeave, "Verlassen");
        });
    });
    if is_img {
        section(ui, "f-imgfx", "Bild: Farbe und Filter", false, false, |ui| {
            if let FrameKind::Image(im) = &mut fr.kind {
                field(ui, "Helligkeit", |ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
                    ui.add(egui::Slider::new(&mut im.fx.brightness, -100.0..=100.0).suffix(" %").integer().clamping(egui::SliderClamping::Never));
                });
                field(ui, "Kontrast", |ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
                    ui.add(egui::Slider::new(&mut im.fx.contrast, -100.0..=100.0).suffix(" %").integer().clamping(egui::SliderClamping::Never));
                });
            }
            btn_row(ui, |ui| {
                chip_cmd(w, ui, sh, Cmd::ImageModeSet(ImageMode::Standard), "Standard");
                chip_cmd(w, ui, sh, Cmd::ImageModeSet(ImageMode::Gray), "Graustufen");
                chip_cmd(w, ui, sh, Cmd::ImageModeSet(ImageMode::BlackWhite), "Schwarzweiß");
                chip_cmd(w, ui, sh, Cmd::ImageModeSet(ImageMode::Watermark), "Wasserzeichen");
            });
            btn_row(ui, |ui| {
                for f in ImageFilter::ALL {
                    chip_cmd(w, ui, sh, Cmd::ImageFilterToggle(f), f.label());
                }
            });
            btn_row(ui, |ui| {
                text_cmd(w, ui, sh, Cmd::ImageFxReset, "Zurücksetzen");
                text_cmd(w, ui, sh, Cmd::ImageCompress, "Komprimieren …");
            });
        });
    }
    section(ui, "f-fill", "Fläche", false, true, |ui| {
        field(ui, "Farbe", |ui| {
            let cur = match &fr.kind {
                FrameKind::Shape { fill, .. } | FrameKind::Path { fill, .. } => *fill,
                _ => fr.bg,
            };
            let cur = if fr.fill.is_set() { fr.fill.approx() } else { cur };
            let mut col = Some(cur).filter(|x| *x != 0);
            if widgets::color_btn(ui, "wp-ffill", &mut col, "Keine Füllung") {
                let v = col.map(|x| x | 0xFF00_0000).unwrap_or(0);
                fr.fill = Default::default();
                match &mut fr.kind {
                    FrameKind::Shape { fill, .. } | FrameKind::Path { fill, .. } => *fill = v,
                    _ => fr.bg = v,
                }
            }
        });
        ui.collapsing("Verlauf, Bild, Muster, Schraffur …", |ui| {
            let legacy = match &fr.kind {
                FrameKind::Shape { fill, .. } | FrameKind::Path { fill, .. } => *fill,
                _ => fr.bg,
            };
            let mut fe = owndraw_core::ownwrite::Fill::eff(legacy, &fr.fill);
            if widgets::fill_edit_ctx(ui, "wp-ffill-ed", &mut fe) {
                let (b, fl) = fe.store();
                fr.fill = fl;
                match &mut fr.kind {
                    FrameKind::Shape { fill, .. } | FrameKind::Path { fill, .. } => *fill = b,
                    _ => fr.bg = b,
                }
            }
        });
        field(ui, "Transparenz", |ui| {
            let cur = transparency(fr.opacity);
            let mut t = match w.side.props.transp {
                Some((i, v)) if i == id => v,
                _ => cur,
            };
            ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(60.0);
            let r = ui.add(egui::Slider::new(&mut t, 0.0..=100.0).suffix(" %").clamping(egui::SliderClamping::Never).integer());
            if r.changed() {
                w.side.props.transp = Some((id, t));
            }
            if r.drag_stopped() || (r.changed() && !r.dragged()) {
                fr.opacity = ((100.0 - t.clamp(0.0, 100.0)) / 100.0 * 255.0).round() as u8;
                w.side.props.transp = None;
            }
        });
    });
    section(ui, "f-line", "Linie", false, false, |ui| {
        // Form: eigene Linie in der Art; sonst Umrandung des Rahmens (alle vier Seiten gleich)
        let (mut col, mut wd, mut st) = match &fr.kind {
            FrameKind::Shape { stroke, sw, .. } => (Some(*stroke).filter(|x| *x != 0 && *sw > 0.0), if *sw > 0.0 { *sw } else { 0.75 }, owndraw_core::ownwrite::BorderStyle::Solid),
            _ => {
                let b = fr.borders.t;
                (Some(b.color).filter(|_| b.visible()), if b.visible() { b.w } else { 0.75 }, b.style)
            }
        };
        let is_shape = matches!(fr.kind, FrameKind::Shape { .. });
        let mut ch = false;
        field(ui, "Farbe", |ui| {
            ch |= widgets::color_btn(ui, "wp-lcol", &mut col, "Keine Linie");
        });
        let mut dim = false;
        field(ui, "Breite", |ui| {
            dim |= widgets::line_width_combo(ui, "wp-lwid", &mut wd);
        });
        if !is_shape {
            field(ui, "Art", |ui| {
                dim |= widgets::line_style_combo(ui, "wp-lsty", &mut st);
            });
        }
        if dim && col.is_none() {
            col = Some(0xFF00_0000);
            ch = true;
        }
        if ch || dim {
            let color = col.map(|x| x | 0xFF00_0000);
            match &mut fr.kind {
                FrameKind::Shape { stroke, sw, .. } => {
                    *stroke = color.unwrap_or(0);
                    *sw = if color.is_some() { wd } else { 0.0 };
                }
                _ => {
                    let nb = color.map(|c| Border { w: wd, style: st, color: c }).unwrap_or(Border::NONE);
                    fr.borders.l = nb;
                    fr.borders.r = nb;
                    fr.borders.t = nb;
                    fr.borders.b = nb;
                }
            }
        }
    });
    if fr != orig {
        w.edit_frame(now, move |f| *f = fr);
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{demo, Writer};
    use egui::{Color32, Pos2, Rect, Vec2};

    /// Rendert die Seitenleiste in PNG-Dateien (Sichtprüfung): `cargo test -p owndraw --lib ui::ownwrite::sidebar::props -- --ignored`.
    #[test]
    #[ignore]
    fn seitenleiste_bild() {
        use crate::app::App;
        use crate::settings::{Settings, Theme};
        use crate::softraster::SoftPainter;
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        let base = tempfile::tempdir().unwrap();
        let cases: [(&str, bool, f32, &[&str]); 6] = [
            ("sprops_text", false, 1280.0, &["wside=props", "wsel"]),
            ("sprops_tabelle", true, 1280.0, &["wside=props", "wtable"]),
            ("sprops_rahmen", false, 1280.0, &["wside=props", "wframe"]),
            ("sprops_seite", false, 1280.0, &["wside=page"]),
            ("sprops_seite_dunkel", true, 1280.0, &["wside=page"]),
            ("sprops_schmal", false, 390.0, &["wside=props", "wsel"]),
        ];
        for (name, dark, width, tokens) in cases {
            let mut settings = Settings::default();
            settings.theme = if dark { Theme::Dark } else { Theme::Light };
            let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(base.path().to_path_buf())), settings, None);
            let mut w = Writer::open(demo::sample(true), None);
            demo::apply(&mut w, tokens);
            let ctx = egui::Context::default();
            let size = Vec2::new(width, 1500.0);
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
            image::RgbaImage::from_raw(size.x as u32, size.y as u32, flat).unwrap().save(format!("{dir}/{name}.png")).unwrap();
        }
    }
}
