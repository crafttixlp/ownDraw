//! Gemeinsame Bedienelemente von OwnWrite (Maßfelder, Farbwahl, Schriftwahl, Linienwahl, Dialograhmen …).
//!
//! Alle Längen im Modell sind Punkt (1/72 Zoll, f32), Farben 0xAARRGGBB. Aussehen nur über `crate::style`.
#![allow(dead_code)]

use super::cmd::Icon;
use super::icons;
use crate::style::{self, btn_r, c, fs, pal, sp};
use egui::{
    Align, Color32, Context, CornerRadius, FontId, Frame, Id, Layout, Margin, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2, pos2, vec2,
};
use owndraw_core::ownwrite::fonts;
use owndraw_core::ownwrite::{Border, BorderStyle, Borders};
use std::ops::RangeInclusive;

/// Höhe aller Felder und Knöpfe.
const H: f32 = 28.0;

// ------------------------------------------------------------------------------------------------ Maßeinheit

/// Maßeinheit der Längenfelder.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Unit {
    Cm,
    Mm,
    Inch,
    Pt,
}

impl Unit {
    /// Alle Einheiten in Anzeigereihenfolge.
    pub const ALL: [Unit; 4] = [Unit::Cm, Unit::Mm, Unit::Inch, Unit::Pt];

    /// Kurzname („cm“, „mm“, „in“, „pt“).
    pub fn label(self) -> &'static str {
        match self {
            Unit::Cm => "cm",
            Unit::Mm => "mm",
            Unit::Inch => "in",
            Unit::Pt => "pt",
        }
    }

    /// Punkte je Einheit (1 cm = 28,3465 pt; Länge in pt = Wert × `per_pt()`).
    pub fn per_pt(self) -> f32 {
        match self {
            Unit::Cm => 72.0 / 2.54,
            Unit::Mm => 72.0 / 25.4,
            Unit::Inch => 72.0,
            Unit::Pt => 1.0,
        }
    }

    /// Nachkommastellen der Anzeige.
    fn decimals(self) -> usize {
        match self {
            Unit::Cm | Unit::Inch => 2,
            Unit::Mm | Unit::Pt => 1,
        }
    }

    /// Schrittweite der Pfeile (in dieser Einheit).
    fn step(self) -> f32 {
        match self {
            Unit::Cm => 0.1,
            Unit::Mm | Unit::Pt => 1.0,
            Unit::Inch => 0.05,
        }
    }
}

fn unit_id() -> Id {
    Id::unique("owd_writer_unit")
}

/// Aktuelle Einheit (im egui-Speicher des Kontexts abgelegt, Vorgabe cm).
pub fn unit(ctx: &Context) -> Unit {
    ctx.data(|d| d.get_temp::<Unit>(unit_id())).unwrap_or(Unit::Cm)
}

/// Setzt die aktuelle Einheit.
pub fn set_unit(ctx: &Context, u: Unit) {
    ctx.data_mut(|d| d.insert_temp(unit_id(), u));
}

/// Zahl mit deutschem Komma und fester Zahl Nachkommastellen („-0“ wird zu „0“).
fn fmt_num(v: f32, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, v).replace('.', ",");
    if s.starts_with('-') && s[1..].chars().all(|ch| ch == '0' || ch == ',') { s[1..].to_string() } else { s }
}

/// Zahl ohne überflüssige Nachkommastellen (höchstens `max`), z. B. „10,5“ oder „12“.
fn fmt_short(v: f32, max: usize) -> String {
    let s = fmt_num(v, max);
    if s.contains(',') { s.trim_end_matches('0').trim_end_matches(',').to_string() } else { s }
}

/// „2,50 cm“ – deutsches Komma, 2 Nachkommastellen (pt: 1, mm: 1).
pub fn fmt_len(pt: f32, u: Unit) -> String {
    format!("{} {}", fmt_num(pt / u.per_pt(), u.decimals()), u.label())
}

/// Liest „2,5“, „2.5 cm“, „12pt“, „1 in“, „10mm“, „1″“; ohne Einheit gilt `u`. Ergebnis in pt.
pub fn parse_len(s: &str, u: Unit) -> Option<f32> {
    let s = s.trim().to_lowercase().replace(',', ".");
    let mut unit = u;
    let mut num = s.as_str();
    for (suf, un) in [("inch", Unit::Inch), ("zoll", Unit::Inch), ("cm", Unit::Cm), ("mm", Unit::Mm), ("pt", Unit::Pt), ("in", Unit::Inch), ("″", Unit::Inch), ("\"", Unit::Inch), ("”", Unit::Inch)] {
        if let Some(rest) = num.strip_suffix(suf) {
            num = rest;
            unit = un;
            break;
        }
    }
    let x: f32 = num.trim().parse().ok()?;
    if !x.is_finite() {
        return None;
    }
    Some(x * unit.per_pt())
}

/// Liest eine Zahl mit Komma oder Punkt; ein angehängtes `suffix` („%“, „pt“ …) wird ignoriert.
fn parse_f(s: &str, suffix: &str) -> Option<f32> {
    let mut s = s.trim().replace(',', ".");
    let suf = suffix.trim();
    if !suf.is_empty() {
        if let Some(r) = s.strip_suffix(suf) {
            s = r.trim().to_string();
        }
    }
    let x: f32 = s.parse().ok()?;
    x.is_finite().then_some(x)
}

// ------------------------------------------------------------------------------------------------ Malhilfen

fn rr() -> CornerRadius {
    CornerRadius::same(btn_r())
}

/// Vertieftes Eingabefeld (Fläche, Rahmen; Akzent bei Fokus, kräftiger bei Mausberührung).
fn field_box(ui: &Ui, rect: Rect, focused: bool, hovered: bool) {
    let p = pal();
    let col = if focused { p.accent } else if hovered { p.dim } else { p.line };
    ui.painter().rect_filled(rect, rr(), c(p.sunken));
    ui.painter().rect_stroke(rect, rr(), Stroke::new(if focused { 1.5 } else { 1.0 }, c(col)), StrokeKind::Inside);
}

/// Kleines gefülltes Dreieck (Pfeil) um `ctr`.
fn paint_arrow(p: &Painter, ctr: Pos2, half: f32, up: bool, col: Color32) {
    let (dy, tip) = if up { (half * 0.5, -half * 0.5) } else { (-half * 0.5, half * 0.5) };
    p.add(Shape::convex_polygon(vec![pos2(ctr.x - half, ctr.y + dy), pos2(ctr.x + half, ctr.y + dy), pos2(ctr.x, ctr.y + tip)], col, Stroke::NONE));
}

/// Häkchen in `r`.
fn paint_check(p: &Painter, r: Rect, col: Color32) {
    let q = |fx: f32, fy: f32| pos2(r.left() + r.width() * fx, r.top() + r.height() * fy);
    p.add(Shape::line(vec![q(0.22, 0.52), q(0.42, 0.72), q(0.78, 0.30)], Stroke::new(2.0, col)));
}

/// Kreuz in `r`.
fn paint_cross(p: &Painter, r: Rect, col: Color32, w: f32) {
    p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(w, col));
    p.line_segment([r.right_top(), r.left_bottom()], Stroke::new(w, col));
}

fn body_font() -> FontId {
    FontId::proportional(fs::BODY)
}

fn text_w(ui: &Ui, s: &str) -> f32 {
    ui.painter().layout_no_wrap(s.to_string(), body_font(), Color32::WHITE).size().x
}

// ------------------------------------------------------------------------------------------------ Zahlenfelder

#[derive(PartialEq, Clone, Copy)]
enum EditKind {
    /// Kleine Pfeile hoch/runter.
    Spin,
    /// Ein Pfeil nach unten (öffnet eine Liste).
    Drop,
}

struct EditOut {
    /// Ganzes Feld (zum Anhängen von `changed`).
    resp: Response,
    /// Getippter Text, der übernommen werden soll (Enter/Fokusverlust).
    commit: Option<String>,
    /// Schritte durch Pfeiltasten, Mausrad und Pfeilknöpfe (+1 hoch).
    steps: i32,
    /// Klick auf den Listenpfeil.
    drop: bool,
    id: Id,
}

/// Gemeinsamer Kern aller Textfelder mit Pfeilen. Der getippte Zwischenstand liegt im egui-Speicher, damit man „2,“ tippen kann.
fn edit_box(ui: &mut Ui, shown: &str, hint: &str, width: f32, kind: EditKind, popup_open: bool) -> EditOut {
    let id = ui.next_auto_id();
    let tmp = id.with("tmp");
    let te_id = id.with("te");
    let w = width.min(ui.available_width()).max(64.0);
    let (rect, _) = ui.allocate_exact_size(vec2(w, H), Sense::hover());
    let arrow_w = if kind == EditKind::Spin { 20.0 } else { 26.0 };
    let text_rect = Rect::from_min_max(rect.min + vec2(2.0, 0.0), pos2(rect.max.x - arrow_w, rect.max.y));
    let focused = ui.memory(|m| m.has_focus(te_id));
    let hovered = ui.rect_contains_pointer(rect);
    field_box(ui, rect, focused || popup_open, hovered);
    let mut buf = ui.data(|d| d.get_temp::<String>(tmp)).unwrap_or_else(|| shown.to_string());
    let mut child = ui.new_child(UiBuilder::new().max_rect(text_rect).layout(Layout::left_to_right(Align::Center)));
    let r = child.add(
        TextEdit::singleline(&mut buf)
            .id(te_id)
            .frame(Frame::NONE)
            .font(body_font())
            .hint_text(egui::RichText::new(hint).color(c(pal().disabled)))
            .margin(Margin::symmetric(8, 0))
            .desired_width(text_rect.width())
            .align(egui::Align2::LEFT_CENTER),
    );
    if r.gained_focus() {
        if let Some(mut st) = TextEdit::load_state(ui.ctx(), te_id) {
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(buf.chars().count()))));
            st.store(ui.ctx(), te_id);
        }
    }
    let had_tmp = ui.data(|d| d.get_temp::<String>(tmp)).is_some();
    let typed = had_tmp || r.changed();
    let mut commit = None;
    if r.lost_focus() {
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if typed && !esc {
            commit = Some(buf.clone());
        }
        ui.data_mut(|d| d.remove_temp::<String>(tmp));
    } else if r.has_focus() {
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(tmp, buf.clone()));
        }
    } else if had_tmp {
        ui.data_mut(|d| d.remove_temp::<String>(tmp));
    }
    let mut steps = 0;
    let mut drop = false;
    let p = pal();
    let ar = |col_hover: bool| if col_hover { p.text } else { p.dim };
    match kind {
        EditKind::Spin => {
            if focused {
                ui.input_mut(|i| {
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                        steps += 1;
                    }
                    if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                        steps -= 1;
                    }
                    if hovered {
                        let dy: f32 = i.events.iter().map(|e| if let egui::Event::MouseWheel { delta, .. } = e { delta.y } else { 0.0 }).sum();
                        if dy != 0.0 {
                            steps += if dy > 0.0 { 1 } else { -1 };
                            i.smooth_scroll_delta = Vec2::ZERO;
                        }
                    }
                });
            }
            let ax0 = rect.max.x - arrow_w;
            let up = Rect::from_min_max(pos2(ax0, rect.min.y + 1.0), pos2(rect.max.x - 1.0, rect.center().y));
            let dn = Rect::from_min_max(pos2(ax0, rect.center().y), pos2(rect.max.x - 1.0, rect.max.y - 1.0));
            for (rc, is_up) in [(up, true), (dn, false)] {
                let rs = ui.interact(rc, id.with(if is_up { "up" } else { "dn" }), Sense::click());
                if rs.hovered() || rs.is_pointer_button_down_on() {
                    ui.painter().rect_filled(rc.shrink(1.0), CornerRadius::same(4), c(if rs.is_pointer_button_down_on() { p.press } else { p.hover }));
                }
                paint_arrow(ui.painter(), rc.center(), 3.5, is_up, c(ar(rs.hovered())));
                if rs.clicked() {
                    steps += if is_up { 1 } else { -1 };
                }
                let _ = rs.on_hover_text(if is_up { "Größer" } else { "Kleiner" });
            }
        }
        EditKind::Drop => {
            let rc = Rect::from_min_max(pos2(rect.max.x - arrow_w, rect.min.y), rect.max);
            let rs = ui.interact(rc, id.with("drop"), Sense::click());
            if rs.hovered() {
                ui.painter().rect_filled(rc.shrink(2.0), CornerRadius::same(4), c(p.hover));
            }
            paint_arrow(ui.painter(), rc.center(), 4.0, false, c(ar(rs.hovered())));
            drop = rs.clicked();
            let _ = rs.on_hover_text("Liste öffnen");
        }
    }
    if steps != 0 {
        ui.data_mut(|d| d.remove_temp::<String>(tmp));
    }
    let resp = ui.interact(rect, id.with("outer"), Sense::hover());
    EditOut { resp, commit, steps, drop, id }
}

/// Breite der Zahlenfelder.
const NUM_W: f32 = 112.0;

fn finish(mut o: EditOut, changed: bool) -> Response {
    if changed {
        o.resp.mark_changed();
    }
    o.resp
}

/// Länge in aktueller Einheit (Wert und Bereich in pt); Schritt 0,1 cm / 1 mm / 0,05 in / 1 pt.
pub fn len(ui: &mut Ui, v: &mut f32, range: RangeInclusive<f32>) -> Response {
    let u = unit(ui.ctx());
    let o = edit_box(ui, &fmt_len(*v, u), "", NUM_W + 10.0, EditKind::Spin, false);
    let old = *v;
    if let Some(t) = &o.commit {
        if let Some(x) = parse_len(t, u) {
            *v = x.clamp(*range.start(), *range.end());
        }
    }
    if o.steps != 0 {
        let q = ((*v / u.per_pt() + o.steps as f32 * u.step()) * 100.0).round() / 100.0;
        *v = (q * u.per_pt()).clamp(*range.start(), *range.end());
    }
    let ch = (*v - old).abs() > 1e-4;
    finish(o, ch)
}

/// Zahl mit Schrittweite, Nachkommastellen und Einheit hinter der Zahl (z. B. „pt“, „°“).
pub fn num(ui: &mut Ui, v: &mut f32, range: RangeInclusive<f32>, step: f32, decimals: usize, suffix: &str) -> Response {
    let shown = if suffix.is_empty() { fmt_num(*v, decimals) } else { format!("{} {}", fmt_num(*v, decimals), suffix.trim()) };
    let o = edit_box(ui, &shown, "", NUM_W, EditKind::Spin, false);
    let old = *v;
    if let Some(t) = &o.commit {
        if let Some(x) = parse_f(t, suffix) {
            *v = x.clamp(*range.start(), *range.end());
        }
    }
    if o.steps != 0 {
        *v = (((*v + o.steps as f32 * step) * 1e4).round() / 1e4).clamp(*range.start(), *range.end());
    }
    let ch = (*v - old).abs() > 1e-6;
    finish(o, ch)
}

/// Ganze Zahl mit Pfeilen.
pub fn int(ui: &mut Ui, v: &mut i32, range: RangeInclusive<i32>) -> Response {
    let o = edit_box(ui, &v.to_string(), "", NUM_W, EditKind::Spin, false);
    let old = *v;
    if let Some(t) = &o.commit {
        if let Some(x) = parse_f(t, "") {
            *v = (x.round() as i32).clamp(*range.start(), *range.end());
        }
    }
    if o.steps != 0 {
        *v = (*v + o.steps).clamp(*range.start(), *range.end());
    }
    let ch = *v != old;
    finish(o, ch)
}

/// Prozent (v = 1,0 entspricht „100 %“).
pub fn percent(ui: &mut Ui, v: &mut f32, range: RangeInclusive<f32>) -> Response {
    let o = edit_box(ui, &format!("{} %", fmt_short(*v * 100.0, 1)), "", NUM_W, EditKind::Spin, false);
    let old = *v;
    if let Some(t) = &o.commit {
        if let Some(x) = parse_f(t, "%") {
            *v = (x / 100.0).clamp(*range.start(), *range.end());
        }
    }
    if o.steps != 0 {
        *v = ((((*v * 100.0).round() + o.steps as f32) * 1e-2 * 1e4).round() / 1e4).clamp(*range.start(), *range.end());
    }
    let ch = (*v - old).abs() > 1e-6;
    finish(o, ch)
}

/// Länge, die auch „nicht gesetzt“ sein kann (leeres Feld = None; zeigt `placeholder` grau).
pub fn opt_len(ui: &mut Ui, v: &mut Option<f32>, range: RangeInclusive<f32>, placeholder: f32) -> Response {
    let u = unit(ui.ctx());
    let shown = v.map(|x| fmt_len(x, u)).unwrap_or_default();
    let o = edit_box(ui, &shown, &fmt_len(placeholder, u), NUM_W + 10.0, EditKind::Spin, false);
    let old = *v;
    if let Some(t) = &o.commit {
        if t.trim().is_empty() {
            *v = None;
        } else if let Some(x) = parse_len(t, u) {
            *v = Some(x.clamp(*range.start(), *range.end()));
        }
    }
    if o.steps != 0 {
        let base = v.unwrap_or(placeholder);
        let q = ((base / u.per_pt() + o.steps as f32 * u.step()) * 100.0).round() / 100.0;
        *v = Some((q * u.per_pt()).clamp(*range.start(), *range.end()));
    }
    let ch = *v != old;
    finish(o, ch)
}

// ------------------------------------------------------------------------------------------------ Popups

fn popup_frame(ui: &Ui) -> Frame {
    let p = pal();
    Frame::new().fill(c(p.card)).stroke(Stroke::new(1.0, c(p.line))).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(8)).shadow(ui.style().visuals.popup_shadow)
}

/// Popup unter `anchor`; `toggle` öffnet/schließt. Liefert Some, solange offen.
pub fn popup_at<R>(ui: &Ui, anchor: &Response, pid: Id, toggle: bool, behavior: egui::PopupCloseBehavior, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    egui::Popup::from_response(anchor)
        .id(pid)
        .open_memory(toggle.then_some(egui::SetOpenCommand::Toggle))
        .close_behavior(behavior)
        .frame(popup_frame(ui))
        .gap(4.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            body(ui)
        })
        .map(|r| r.inner)
}

/// Kleines verankertes Popup unter einem Knopf (für Farbraster, Tabellenraster, Formenwahl): öffnet/schließt per Klick auf `anchor`, schließt bei Klick daneben/Esc.
/// Liefert Some(R), solange offen. `close_popup(ui.ctx())` schließt von innen.
pub fn popup<R>(ui: &Ui, anchor: &Response, id: &str, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let pid = ui.make_persistent_id(id);
    popup_at(ui, anchor, pid, anchor.clicked(), egui::PopupCloseBehavior::CloseOnClickOutside, body)
}

/// Schließt das offene Popup (von innen aufrufbar).
pub fn close_popup(ctx: &Context) {
    egui::Popup::close_all(ctx);
}

// ------------------------------------------------------------------------------------------------ Auswahl

/// Zeile in einer Auswahlliste (Treffer: Klick).
fn menu_item(ui: &mut Ui, selected: bool, w: f32, paint: impl FnOnce(&Painter, Rect, Color32)) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(w.max(ui.available_width()), 30.0), Sense::click());
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(6), c(p.active));
    } else if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), c(p.hover));
    }
    paint(ui.painter(), Rect::from_min_max(rect.min + vec2(10.0, 0.0), rect.max - vec2(10.0, 0.0)), c(if selected { p.accent } else { p.text }));
    resp
}

fn menu_text(ui: &mut Ui, selected: bool, w: f32, label: &str) -> Response {
    let label = label.to_string();
    menu_item(ui, selected, w, move |pt, r, col| {
        pt.text(pos2(r.left(), r.center().y), egui::Align2::LEFT_CENTER, label, body_font(), col);
    })
}

/// Auswahlknopf mit gemaltem Inhalt und Pfeil; öffnet beim Klick ein Popup mit `list`. Liefert das Ergebnis der Liste.
fn dropdown<R>(ui: &mut Ui, id: &str, width: f32, content: impl FnOnce(&Painter, Rect, Color32), list: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let pid = ui.make_persistent_id(id);
    let open = egui::Popup::is_id_open(ui.ctx(), pid);
    let w = width.min(ui.available_width()).max(64.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
    let p = pal();
    field_box(ui, rect, open || resp.has_focus(), resp.hovered());
    content(&ui.painter().with_clip_rect(Rect::from_min_max(rect.min, pos2(rect.max.x - 22.0, rect.max.y))), Rect::from_min_max(rect.min + vec2(10.0, 0.0), pos2(rect.max.x - 24.0, rect.max.y)), c(p.text));
    paint_arrow(ui.painter(), pos2(rect.max.x - 13.0, rect.center().y), 4.0, false, c(if resp.hovered() { p.text } else { p.dim }));
    let min_w = rect.width();
    popup_at(ui, &resp, pid, resp.clicked(), egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(min_w - 16.0);
        egui::ScrollArea::vertical().max_height(300.0).auto_shrink([true, true]).show(ui, list).inner
    })
}

/// Breite einer Auswahl: `width` oder (bei 0) nach dem längsten Eintrag.
fn auto_w(ui: &Ui, width: f32, labels: impl Iterator<Item = String>) -> f32 {
    if width > 0.0 {
        return width;
    }
    (labels.map(|l| text_w(ui, &l)).fold(0.0f32, f32::max) + 44.0).clamp(90.0, 320.0)
}

/// Aufklappliste. `items`: (Wert, Beschriftung). true, wenn geändert.
pub fn combo<T: PartialEq + Copy>(ui: &mut Ui, id: &str, v: &mut T, items: &[(T, &str)]) -> bool {
    let cur = items.iter().find(|(x, _)| x == v).map(|(_, l)| l.to_string()).unwrap_or_default();
    let w = auto_w(ui, 0.0, items.iter().map(|(_, l)| l.to_string()));
    let mut changed = false;
    dropdown(
        ui,
        id,
        w,
        |pt, r, col| {
            pt.text(pos2(r.left(), r.center().y), egui::Align2::LEFT_CENTER, cur, body_font(), col);
        },
        |ui| {
            for (val, l) in items {
                if menu_text(ui, val == v, w - 16.0, l).clicked() {
                    *v = *val;
                    changed = true;
                }
            }
        },
    );
    changed
}

/// Aufklappliste über Zeichenketten (z. B. Vorlagennamen); `width` 0 = automatisch.
pub fn combo_str(ui: &mut Ui, id: &str, v: &mut String, items: &[String], width: f32) -> bool {
    let w = auto_w(ui, width, items.iter().cloned().chain(std::iter::once(v.clone())));
    let cur = v.clone();
    let mut pick = None;
    dropdown(
        ui,
        id,
        w,
        |pt, r, col| {
            pt.text(pos2(r.left(), r.center().y), egui::Align2::LEFT_CENTER, cur, body_font(), col);
        },
        |ui| {
            for it in items {
                if menu_text(ui, it == v, w - 16.0, it).clicked() {
                    pick = Some(it.clone());
                }
            }
        },
    );
    if let Some(s) = pick {
        let ch = *v != s;
        *v = s;
        return ch;
    }
    false
}

/// Aufklappliste mit Eingabefeld (frei tippen oder aus Liste wählen), z. B. Schriftgröße. true bei Übernahme.
pub fn combo_edit(ui: &mut Ui, id: &str, text: &mut String, items: &[String], width: f32) -> bool {
    let pid = ui.make_persistent_id(id);
    let open = egui::Popup::is_id_open(ui.ctx(), pid);
    let w = auto_w(ui, width, items.iter().cloned());
    let o = edit_box(ui, text, "", w, EditKind::Drop, open);
    let mut changed = false;
    if let Some(t) = &o.commit {
        if *t != *text {
            *text = t.trim().to_string();
            changed = true;
        }
    }
    let mut pick = None;
    let rect = o.resp.rect;
    let anchor = o.resp.clone();
    let cur = text.clone();
    popup_at(ui, &anchor, pid, o.drop, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(rect.width() - 16.0);
        egui::ScrollArea::vertical().max_height(300.0).auto_shrink([true, true]).show(ui, |ui| {
            for it in items {
                if menu_text(ui, *it == cur, rect.width() - 16.0, it).clicked() {
                    pick = Some(it.clone());
                }
            }
        });
    });
    if let Some(s) = pick {
        *text = s;
        changed = true;
        ui.data_mut(|d| d.remove_temp::<String>(o.id.with("tmp")));
    }
    changed
}

/// Umschalter nebeneinander (segmentiert), z. B. Ausrichtung.
pub fn seg<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, items: &[(T, &str)]) -> bool {
    let ws: Vec<f32> = items.iter().map(|(_, l)| (text_w(ui, l) + 22.0).max(40.0)).collect();
    seg_core(ui, v, items.len(), &ws, |i| items[i].0, |i, pt, r, sel, col| {
        let _ = sel;
        pt.text(r.center(), egui::Align2::CENTER_CENTER, items[i].1, body_font(), col);
    }, |_| String::new())
}

/// Wie `seg`, aber mit Icons und Hinweistext.
pub fn seg_icon<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, items: &[(T, Icon, &str)]) -> bool {
    let ws = vec![34.0; items.len()];
    seg_core(ui, v, items.len(), &ws, |i| items[i].0, |i, pt, r, _, col| icons::paint(pt, Rect::from_center_size(r.center(), Vec2::splat(18.0)), items[i].1, col), |i| items[i].2.to_string())
}

fn seg_core<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, n: usize, ws: &[f32], val: impl Fn(usize) -> T, paint: impl Fn(usize, &Painter, Rect, bool, Color32), tip: impl Fn(usize) -> String) -> bool {
    let p = pal();
    let id = ui.next_auto_id();
    let total: f32 = ws.iter().sum::<f32>() + 4.0;
    let (rect, _) = ui.allocate_exact_size(vec2(total, H), Sense::hover());
    ui.painter().rect_filled(rect, rr(), c(p.sunken));
    ui.painter().rect_stroke(rect, rr(), Stroke::new(1.0, c(p.line)), StrokeKind::Inside);
    let mut x = rect.left() + 2.0;
    let mut changed = false;
    for i in 0..n {
        let cell = Rect::from_min_size(pos2(x, rect.top() + 2.0), vec2(ws[i], H - 4.0));
        x += ws[i];
        let mut rs = ui.interact(cell, id.with(i), Sense::click());
        let sel = *v == val(i);
        let r6 = CornerRadius::same(btn_r().saturating_sub(2).max(4));
        if sel {
            ui.painter().rect_filled(cell, r6, c(p.active));
            ui.painter().rect_stroke(cell, r6, Stroke::new(1.0, c(p.accent)), StrokeKind::Inside);
        } else if rs.hovered() {
            ui.painter().rect_filled(cell, r6, c(p.hover));
        }
        paint(i, ui.painter(), cell, sel, c(if sel { p.accent } else { p.text }));
        let t = tip(i);
        if !t.is_empty() {
            rs = rs.on_hover_text(t);
        }
        if rs.clicked() && !sel {
            *v = val(i);
            changed = true;
        }
    }
    changed
}

/// Allgemeines Kästchen mit Beschriftung; `paint_box` malt die Füllung/Marke in das 18×18-Kästchen.
fn toggle_row(ui: &mut Ui, label: &str, round: bool, state: u8, paint_mark: impl Fn(&Painter, Rect, Color32)) -> Response {
    let p = pal();
    let avail = ui.available_width();
    let lw = (avail - 28.0).max(60.0);
    let g = ui.painter().layout(label.to_string(), body_font(), c(p.text), lw);
    let h = (g.size().y + 8.0).max(H);
    let w = (26.0 + g.size().x + 6.0).min(avail.max(60.0));
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let bx = Rect::from_min_size(pos2(rect.left() + 1.0, rect.center().y - 9.0), Vec2::splat(18.0));
    let rad = CornerRadius::same(if round { 9 } else { 5 });
    let on = state != 0;
    if on {
        ui.painter().rect_filled(bx, rad, c(p.accent));
    } else {
        ui.painter().rect_filled(bx, rad, c(p.sunken));
        ui.painter().rect_stroke(bx, rad, Stroke::new(1.0, c(if resp.hovered() { p.dim } else { p.line })), StrokeKind::Inside);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(bx.expand(2.0), CornerRadius::same(if round { 11 } else { 7 }), Stroke::new(1.5, c(p.accent)), StrokeKind::Outside);
    }
    if on {
        paint_mark(ui.painter(), bx, c(p.on_accent));
    }
    ui.painter().galley(pos2(rect.left() + 26.0, rect.center().y - g.size().y / 2.0), g, c(p.text));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::CheckBox, ui.is_enabled(), label));
    resp
}

/// Kontrollkästchen.
pub fn check(ui: &mut Ui, v: &mut bool, label: &str) -> bool {
    let r = toggle_row(ui, label, false, *v as u8, |pt, bx, col| paint_check(pt, bx, col));
    if r.clicked() {
        *v = !*v;
        return true;
    }
    false
}

/// Dreiwertiges Kästchen: None = „gemischt/nicht gesetzt“ (Strich), Klick: None→Some(true)→Some(false)→None.
pub fn tri(ui: &mut Ui, v: &mut Option<bool>, label: &str) -> bool {
    let st = match v {
        Some(true) => 1,
        None => 2,
        Some(false) => 0,
    };
    let r = toggle_row(ui, label, false, st, |pt, bx, col| {
        if st == 1 {
            paint_check(pt, bx, col);
        } else {
            pt.line_segment([pos2(bx.left() + 4.5, bx.center().y), pos2(bx.right() - 4.5, bx.center().y)], Stroke::new(2.0, col));
        }
    });
    if r.clicked() {
        *v = match v {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
        return true;
    }
    false
}

/// Optionsfeld: setzt `v` auf `val`.
pub fn radio<T: PartialEq + Copy>(ui: &mut Ui, v: &mut T, val: T, label: &str) -> bool {
    let sel = *v == val;
    let r = toggle_row(ui, label, true, sel as u8, |pt, bx, col| {
        pt.circle_filled(bx.center(), 4.0, col);
    });
    if r.clicked() && !sel {
        *v = val;
        return true;
    }
    false
}

/// Schriftwahl (Namen aus `owndraw_core::ownwrite::fonts::names()`), Breite `width`; der Name ist auch frei tippbar.
pub fn font_combo(ui: &mut Ui, id: &str, name: &mut String, width: f32) -> bool {
    let items: Vec<String> = fonts::names().iter().map(|s| s.to_string()).collect();
    combo_edit(ui, id, name, &items, if width > 0.0 { width } else { 180.0 })
}

/// Gängige Schriftgrößen (pt).
pub const SIZES: [f32; 29] = [6.0, 7.0, 8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 13.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 32.0, 36.0, 40.0, 44.0, 48.0, 54.0, 60.0, 66.0, 72.0, 80.0, 88.0, 96.0];

/// Schriftgröße in pt (frei tippbar; Liste 6 … 96), Komma als Dezimalzeichen, Bereich 2–999.
pub fn size_combo(ui: &mut Ui, id: &str, size: &mut f32, width: f32) -> bool {
    let items: Vec<String> = SIZES.iter().map(|s| fmt_short(*s, 1)).collect();
    let mut t = fmt_short(*size, 1);
    if combo_edit(ui, id, &mut t, &items, if width > 0.0 { width } else { 84.0 }) {
        if let Some(x) = parse_f(&t, "pt") {
            let x = ((x.clamp(2.0, 999.0)) * 10.0).round() / 10.0;
            if (x - *size).abs() > 1e-4 {
                *size = x;
                return true;
            }
        }
    }
    false
}

fn field_stroke(ui: &Ui, r: &Response) {
    let p = pal();
    let f = r.has_focus();
    ui.painter().rect_stroke(r.rect, rr(), Stroke::new(if f { 1.5 } else { 1.0 }, c(if f { p.accent } else { p.line })), StrokeKind::Inside);
}

/// Einzeiliges Textfeld über die verfügbare Breite, mit grauem Hinweis.
pub fn text(ui: &mut Ui, v: &mut String, hint: &str) -> Response {
    let r = ui.add(
        TextEdit::singleline(v)
            .desired_width(f32::INFINITY)
            .font(body_font())
            .background_color(c(pal().sunken))
            .hint_text(egui::RichText::new(hint).color(c(pal().disabled)))
            .margin(Margin::symmetric(10, 5))
            .min_size(vec2(0.0, H)),
    );
    field_stroke(ui, &r);
    r
}

/// Mehrzeiliges Textfeld.
pub fn text_multi(ui: &mut Ui, v: &mut String, hint: &str, rows: usize) -> Response {
    let r = ui.add(
        TextEdit::multiline(v)
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .font(body_font())
            .background_color(c(pal().sunken))
            .hint_text(egui::RichText::new(hint).color(c(pal().disabled)))
            .margin(Margin::symmetric(10, 6)),
    );
    if r.has_focus() {
        ui.data_mut(|d| d.insert_temp(Id::unique("owd_multi_focus"), true));
    }
    field_stroke(ui, &r);
    r
}

/// Listenfeld mit fester Höhe und Rollbalken; Klick wählt. Rückgabe: (geändert, doppelt geklickt).
pub fn list_box(ui: &mut Ui, id: &str, items: &[String], sel: &mut usize, height: f32) -> (bool, bool) {
    let p = pal();
    let (mut changed, mut dbl) = (false, false);
    Frame::new().fill(c(p.sunken)).stroke(Stroke::new(1.0, c(p.line))).corner_radius(rr()).inner_margin(Margin::same(3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 1.0;
        egui::ScrollArea::vertical().id_salt(id).max_height(height).min_scrolled_height(height).auto_shrink([false, false]).show(ui, |ui| {
            for (i, it) in items.iter().enumerate() {
                let r = menu_text(ui, i == *sel, 0.0, it);
                if i == *sel && changed {
                    r.scroll_to_me(None);
                }
                if r.clicked() && i != *sel {
                    *sel = i;
                    changed = true;
                }
                if r.double_clicked() {
                    *sel = i;
                    dbl = true;
                }
            }
        });
    });
    (changed, dbl)
}

// ------------------------------------------------------------------------------------------------ Farbe

const fn mix(c: u32, towards: u32, pct: u32) -> u32 {
    // pct Prozent in Richtung `towards` (0 = schwarz, 255 = weiß)
    ((c * (100 - pct)) + towards * pct) / 100
}

const fn build_palette() -> [u32; 120] {
    let grays: [u32; 12] = [0x000000, 0x111111, 0x1C1C1C, 0x333333, 0x666666, 0x808080, 0x999999, 0xB2B2B2, 0xCCCCCC, 0xDDDDDD, 0xEEEEEE, 0xFFFFFF];
    let base: [u32; 12] = [0xFFFF00, 0xFFBF00, 0xFF8000, 0xFF4000, 0xFF0000, 0xBF0041, 0x800080, 0x55308D, 0x2A6099, 0x158466, 0x00A933, 0x81D41A];
    let light: [u32; 4] = [80, 60, 40, 20];
    let dark: [u32; 4] = [20, 40, 55, 70];
    let mut out = [0u32; 120];
    let mut i = 0;
    while i < 12 {
        out[i] = 0xFF000000 | grays[i];
        out[12 + i] = 0xFF000000 | base[i];
        let mut k = 0;
        while k < 4 {
            let col = base[i];
            let (r, g, b) = ((col >> 16) & 255, (col >> 8) & 255, col & 255);
            let l = (mix(r, 255, light[k]) << 16) | (mix(g, 255, light[k]) << 8) | mix(b, 255, light[k]);
            let d = (mix(r, 0, dark[k]) << 16) | (mix(g, 0, dark[k]) << 8) | mix(b, 0, dark[k]);
            out[24 + k * 12 + i] = 0xFF000000 | l;
            out[72 + k * 12 + i] = 0xFF000000 | d;
            k += 1;
        }
        i += 1;
    }
    out
}

const PALETTE_DATA: [u32; 120] = build_palette();

/// Standardpalette (12 Spalten × 10 Zeilen: Grautöne, Grundfarben, je 4 helle und 4 dunkle Abstufungen).
pub const PALETTE: &[u32] = &PALETTE_DATA;

fn recent_id() -> Id {
    Id::unique("owd_writer_recent_colors")
}

/// Zuletzt benutzte Farben (egui-Speicher, höchstens 12).
pub fn recent_colors(ctx: &Context) -> Vec<u32> {
    ctx.data(|d| d.get_temp::<Vec<u32>>(recent_id())).unwrap_or_default()
}

/// Merkt sich eine Farbe als zuletzt benutzt (ganz vorn, ohne Doppelte).
pub fn push_recent_color(ctx: &Context, col: u32) {
    let mut v = recent_colors(ctx);
    v.retain(|x| *x != col);
    v.insert(0, col);
    v.truncate(12);
    ctx.data_mut(|d| d.insert_temp(recent_id(), v));
}

fn hex6(argb: u32) -> String {
    format!("{:06X}", argb & 0x00FF_FFFF)
}

/// Ein Farbfeld; `selected` zeichnet einen Akzentring.
fn swatch(ui: &mut Ui, argb: u32, selected: bool) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
    let r = rect.shrink(1.5);
    ui.painter().rect_filled(r, CornerRadius::same(4), c(argb));
    ui.painter().rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, c(p.line)), StrokeKind::Inside);
    if selected {
        ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(2.0, c(p.accent)), StrokeKind::Inside);
    } else if resp.hovered() {
        ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(1.5, c(p.dim)), StrokeKind::Inside);
    }
    resp.on_hover_text(format!("#{}", hex6(argb)))
}

/// Farbraster zum Einbetten (Popup der Symbolleiste, Seitenleiste): oben Knopf `none_label` (z. B. „Automatisch“, „Keine Füllung“; leer = kein Knopf) → setzt None,
/// dann Palette, „Zuletzt benutzt“ und „Eigene Farbe …“ (klappt egui-Farbwähler + Hex-Feld auf). true, wenn gewählt (dann auch `push_recent_color`).
pub fn color_grid(ui: &mut Ui, id: &str, color: &mut Option<u32>, none_label: &str) -> bool {
    let p = pal();
    let sid = ui.make_persistent_id(id);
    let mut changed = false;
    let cur = color.map(|x| x | 0xFF00_0000);
    let grid_w = 12.0 * 26.0 - 2.0;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
        ui.set_min_width(grid_w);
        if !none_label.is_empty() {
            let (rect, resp) = ui.allocate_exact_size(vec2(grid_w, 30.0), Sense::click());
            let sel = color.is_none();
            if sel {
                ui.painter().rect_filled(rect, CornerRadius::same(6), c(p.active));
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(6), c(p.hover));
            }
            let sw = Rect::from_min_size(pos2(rect.left() + 6.0, rect.center().y - 9.0), Vec2::splat(18.0));
            paint_none_swatch(ui.painter(), sw);
            ui.painter().text(pos2(rect.left() + 32.0, rect.center().y), egui::Align2::LEFT_CENTER, none_label, body_font(), c(if sel { p.accent } else { p.text }));
            if resp.clicked() {
                *color = None;
                changed = true;
            }
        }
        for row in PALETTE.chunks(12) {
            ui.horizontal(|ui| {
                for &col in row {
                    if swatch(ui, col, cur == Some(col)).clicked() {
                        *color = Some(col);
                        push_recent_color(ui.ctx(), col);
                        changed = true;
                    }
                }
            });
        }
        let recent = recent_colors(ui.ctx());
        if !recent.is_empty() {
            style::caption(ui, "Zuletzt benutzt");
            ui.horizontal(|ui| {
                for col in recent {
                    if swatch(ui, col, cur == Some(col)).clicked() {
                        *color = Some(col);
                        push_recent_color(ui.ctx(), col);
                        changed = true;
                    }
                }
            });
        }
        ui.add_space(sp::XS);
        let open_id = sid.with("custom_open");
        let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        if style::chip(ui, if open { "Eigene Farbe schließen" } else { "Eigene Farbe …" }, open, H).clicked() {
            if !open {
                // Start mit der aktuellen Farbe
                ui.data_mut(|d| {
                    d.insert_temp(sid.with("hex"), hex6(color.unwrap_or(0xFFFFFFFF)));
                    d.insert_temp(sid.with("pick"), c(color.unwrap_or(0xFFFFFFFF) | 0xFF00_0000));
                });
            }
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
        if open {
            let mut pick = ui.data(|d| d.get_temp::<Color32>(sid.with("pick"))).unwrap_or(Color32::WHITE);
            let mut hex = ui.data(|d| d.get_temp::<String>(sid.with("hex"))).unwrap_or_default();
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.spacing_mut().slider_width = grid_w - 60.0;
            if egui::color_picker::color_picker_color32(ui, &mut pick, egui::color_picker::Alpha::Opaque) {
                hex = format!("{:02X}{:02X}{:02X}", pick.r(), pick.g(), pick.b());
            }
            ui.horizontal(|ui| {
                ui.label("#");
                let r = ui.add(TextEdit::singleline(&mut hex).desired_width(90.0).font(body_font()).background_color(c(p.sunken)).margin(Margin::symmetric(8, 5)).char_limit(6));
                if r.changed() {
                    if let Ok(x) = u32::from_str_radix(hex.trim(), 16) {
                        if hex.trim().len() == 6 {
                            pick = Color32::from_rgb((x >> 16) as u8, (x >> 8) as u8, x as u8);
                        }
                    }
                }
                if style::primary_btn(ui, "Übernehmen", H).clicked() {
                    let argb = 0xFF00_0000 | ((pick.r() as u32) << 16) | ((pick.g() as u32) << 8) | pick.b() as u32;
                    *color = Some(argb);
                    push_recent_color(ui.ctx(), argb);
                    changed = true;
                }
            });
            ui.data_mut(|d| {
                d.insert_temp(sid.with("pick"), pick);
                d.insert_temp(sid.with("hex"), hex);
            });
        }
    });
    changed
}

/// „Keine Farbe“: weißes Feld mit rotem Schrägstrich.
fn paint_none_swatch(pt: &Painter, r: Rect) {
    let p = pal();
    pt.rect_filled(r, CornerRadius::same(4), Color32::WHITE);
    pt.rect_stroke(r, CornerRadius::same(4), Stroke::new(1.0, c(p.line)), StrokeKind::Inside);
    pt.line_segment([r.left_bottom() + vec2(2.0, -2.0), r.right_top() + vec2(-2.0, 2.0)], Stroke::new(1.5, c(p.danger)));
}

/// Farbknopf (Farbfeld + kleiner Pfeil), der ein Popup mit `color_grid` öffnet. true, wenn geändert.
pub fn color_btn(ui: &mut Ui, id: &str, color: &mut Option<u32>, none_label: &str) -> bool {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(48.0, H), Sense::click());
    let open = egui::Popup::is_id_open(ui.ctx(), ui.make_persistent_id(id));
    style::btn_bg(ui, rect, &resp, open);
    let sw = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 9.0), Vec2::splat(18.0));
    match color {
        Some(col) => {
            ui.painter().rect_filled(sw, CornerRadius::same(4), c(*col | 0xFF00_0000));
            ui.painter().rect_stroke(sw, CornerRadius::same(4), Stroke::new(1.0, c(p.line)), StrokeKind::Inside);
        }
        None => paint_none_swatch(ui.painter(), sw),
    }
    paint_arrow(ui.painter(), pos2(rect.right() - 11.0, rect.center().y), 3.5, false, c(p.dim));
    let resp = resp.on_hover_text("Farbe wählen");
    let mut changed = false;
    if let Some(ch) = popup(ui, &resp, id, |ui| color_grid(ui, id, color, none_label)) {
        if ch {
            changed = true;
            close_popup(ui.ctx());
        }
    }
    changed
}

// ------------------------------------------------------------------------------------------------ Linien und Umrandung

/// Linienstile mit Namen.
const STYLES: [(BorderStyle, &str); 4] = [(BorderStyle::Solid, "Durchgezogen"), (BorderStyle::Dotted, "Gepunktet"), (BorderStyle::Dashed, "Gestrichelt"), (BorderStyle::Double, "Doppelt")];

/// Typische Linienbreiten (pt).
const WIDTHS: [f32; 9] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.25, 3.0, 4.5, 6.0];

/// Malt eine Linie von `a` nach `b` im Stil `st` mit Strichstärke `w` (Bildschirmpunkte).
fn paint_line(pt: &Painter, a: Pos2, b: Pos2, st: BorderStyle, w: f32, col: Color32) {
    let w = w.max(1.0);
    match st {
        BorderStyle::Solid => {
            pt.line_segment([a, b], Stroke::new(w, col));
        }
        BorderStyle::Dotted => {
            pt.extend(Shape::dashed_line(&[a, b], Stroke::new(w, col), w.max(1.2), w.max(1.2) * 1.8));
        }
        BorderStyle::Dashed => {
            pt.extend(Shape::dashed_line(&[a, b], Stroke::new(w, col), 4.0 * w.max(1.0), 3.0 * w.max(1.0)));
        }
        BorderStyle::Double => {
            let d = (b - a).normalized();
            let n = vec2(-d.y, d.x) * (w * 0.5 + 1.0);
            let sw = (w * 0.5).max(1.0);
            pt.line_segment([a + n, b + n], Stroke::new(sw, col));
            pt.line_segment([a - n, b - n], Stroke::new(sw, col));
        }
    }
}

fn line_preview(pt: &Painter, r: Rect, st: BorderStyle, w: f32, col: Color32) {
    paint_line(pt, pos2(r.left() + 2.0, r.center().y), pos2(r.right() - 2.0, r.center().y), st, w, col);
}

pub fn line_style_combo(ui: &mut Ui, id: &str, v: &mut BorderStyle) -> bool {
    let cur = *v;
    let mut pick = None;
    dropdown(ui, id, 150.0, |pt, r, col| line_preview(pt, r, cur, 1.5, col), |ui| {
        for (st, name) in STYLES {
            let sel = st == cur;
            let rs = menu_item(ui, sel, 150.0, |pt, r, col| {
                line_preview(pt, Rect::from_min_max(r.min, pos2(r.left() + 70.0, r.max.y)), st, 1.5, col);
                pt.text(pos2(r.left() + 82.0, r.center().y), egui::Align2::LEFT_CENTER, name, body_font(), col);
            });
            if rs.clicked() {
                pick = Some(st);
            }
        }
    });
    if let Some(s) = pick {
        let ch = s != *v;
        *v = s;
        return ch;
    }
    false
}

/// Breite einer Linie in Punkt („0,75 pt“).
fn fmt_w(w: f32) -> String {
    format!("{} pt", fmt_short(w, 2))
}

pub fn line_width_combo(ui: &mut Ui, id: &str, v: &mut f32) -> bool {
    let cur = *v;
    let mut pick = None;
    dropdown(
        ui,
        id,
        150.0,
        |pt, r, col| {
            line_preview(pt, Rect::from_min_max(r.min, pos2(r.left() + 36.0, r.max.y)), BorderStyle::Solid, (cur * 1.2).clamp(1.0, 6.0), col);
            pt.text(pos2(r.left() + 46.0, r.center().y), egui::Align2::LEFT_CENTER, fmt_w(cur), body_font(), col);
        },
        |ui| {
            for w in WIDTHS {
                let rs = menu_item(ui, (w - cur).abs() < 0.01, 150.0, |pt, r, col| {
                    line_preview(pt, Rect::from_min_max(r.min, pos2(r.left() + 36.0, r.max.y)), BorderStyle::Solid, (w * 1.2).clamp(1.0, 6.0), col);
                    pt.text(pos2(r.left() + 46.0, r.center().y), egui::Align2::LEFT_CENTER, fmt_w(w), body_font(), col);
                });
                if rs.clicked() {
                    pick = Some(w);
                }
            }
        },
    );
    if let Some(w) = pick {
        let ch = (w - *v).abs() > 1e-4;
        *v = w;
        return ch;
    }
    false
}

/// Standardlinie für neu eingeschaltete Seiten.
fn default_line() -> Border {
    Border::solid(0.75, 0xFF000000)
}

/// Vollständiger Umrandungs-Editor im Stil eines Registers „Umrandung“: Schnellwahl, klickbare Vorschau der Seiten, Linie (Stil, Breite, Farbe),
/// Abstand zum Inhalt (4 Längen + „gleich“) und Schatten. `inner` ist für Tabellen gedacht; `Borders` kennt keine Innenlinien, daher ändert es hier nichts.
pub fn borders_edit(ui: &mut Ui, id: &str, b: &mut Borders, inner: bool) -> bool {
    let _ = inner;
    let p = pal();
    let sid = ui.make_persistent_id(id);
    let mut changed = false;
    let sides_vis = |b: &Borders| [b.l.visible(), b.r.visible(), b.t.visible(), b.b.visible()];
    // Ziel der Linienbearbeitung: 0 alle, 1 links, 2 rechts, 3 oben, 4 unten
    let tgt_id = sid.with("target");
    let mut target = ui.data(|d| d.get_temp::<usize>(tgt_id)).unwrap_or(0);
    let same_id = sid.with("same");
    let mut same = ui.data(|d| d.get_temp::<bool>(same_id)).unwrap_or_else(|| b.pad.iter().all(|x| (x - b.pad[0]).abs() < 1e-3));
    let cur_line = |b: &Borders| [b.l, b.r, b.t, b.b].into_iter().find(|x| x.visible()).unwrap_or(default_line());
    let line = cur_line(b);
    let with_w = |l: Border| if l.w > 0.0 { l } else { Border { w: default_line().w, ..l } };

    group(ui, "Linienanordnung", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(sp::S, sp::S);
            let on = with_w(line);
            let off = |l: Border| Border { w: 0.0, ..l };
            let quick: [(&str, [bool; 4]); 7] = [
                ("Keine", [false; 4]),
                ("Kasten", [true; 4]),
                ("Oben und unten", [false, false, true, true]),
                ("Nur links", [true, false, false, false]),
                ("Nur rechts", [false, true, false, false]),
                ("Nur oben", [false, false, true, false]),
                ("Nur unten", [false, false, false, true]),
            ];
            let now = sides_vis(b);
            for (name, set) in quick {
                if style::chip(ui, name, now == set, H).clicked() {
                    b.l = if set[0] { on } else { off(b.l) };
                    b.r = if set[1] { on } else { off(b.r) };
                    b.t = if set[2] { on } else { off(b.t) };
                    b.b = if set[3] { on } else { off(b.b) };
                    changed = true;
                }
            }
        });
        // klickbare Vorschau
        let (rect, painter) = preview(ui, vec2(180.0, 124.0));
        let page = Rect::from_center_size(rect.center(), vec2(104.0, 80.0));
        let sh = if b.shadow > 0.0 { (b.shadow * 1.2).clamp(2.0, 8.0) } else { 0.0 };
        if sh > 0.0 {
            painter.rect_filled(page.translate(vec2(sh, sh)), 0.0, c(b.shadow_color | 0xFF00_0000));
        }
        painter.rect_filled(page, 0.0, Color32::WHITE);
        for k in 0..4 {
            let y = page.top() + 18.0 + k as f32 * 11.0;
            painter.line_segment([pos2(page.left() + 16.0, y), pos2(page.right() - 16.0 - (k % 2) as f32 * 14.0, y)], Stroke::new(3.0, Color32::from_gray(0xDD)));
        }
        let sides = [(&mut b.l, 0usize), (&mut b.r, 1), (&mut b.t, 2), (&mut b.b, 3)];
        let zones = [
            Rect::from_min_max(pos2(page.left() - 10.0, page.top() - 10.0), pos2(page.left() + 10.0, page.bottom() + 10.0)),
            Rect::from_min_max(pos2(page.right() - 10.0, page.top() - 10.0), pos2(page.right() + 10.0, page.bottom() + 10.0)),
            Rect::from_min_max(pos2(page.left() - 10.0, page.top() - 10.0), pos2(page.right() + 10.0, page.top() + 10.0)),
            Rect::from_min_max(pos2(page.left() - 10.0, page.bottom() - 10.0), pos2(page.right() + 10.0, page.bottom() + 10.0)),
        ];
        let ends = [(page.left_top(), page.left_bottom()), (page.right_top(), page.right_bottom()), (page.left_top(), page.right_top()), (page.left_bottom(), page.right_bottom())];
        let names = ["links", "rechts", "oben", "unten"];
        let on = with_w(line);
        for (side, i) in sides {
            let rs = ui.interact(zones[i], sid.with(("edge", i)), Sense::click());
            if rs.hovered() {
                painter.rect_filled(zones[i], 4.0, c(p.accent_soft));
            }
            if side.visible() {
                paint_line(&painter, ends[i].0, ends[i].1, side.style, (side.w * 1.2).clamp(1.0, 5.0), c(side.color));
            } else {
                painter.extend(Shape::dashed_line(&[ends[i].0, ends[i].1], Stroke::new(1.0, c(p.disabled)), 3.0, 3.0));
            }
            if rs.clicked() {
                *side = if side.visible() { Border { w: 0.0, ..*side } } else { on };
                changed = true;
            }
            let _ = rs.on_hover_text(format!("Linie {} ein-/ausschalten", names[i]));
        }
        hint(ui, "Klicke auf eine Seite der Vorschau, um die Linie ein- oder auszuschalten.");
    });

    group(ui, "Linie", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(sp::S, sp::S);
            for (i, n) in ["Alle Seiten", "Links", "Rechts", "Oben", "Unten"].iter().enumerate() {
                if style::chip(ui, n, target == i, H).clicked() {
                    target = i;
                }
            }
        });
        let sel: Vec<usize> = if target == 0 { vec![0, 1, 2, 3] } else { vec![target - 1] };
        let get = |b: &Borders, i: usize| [b.l, b.r, b.t, b.b][i];
        let refb = sel.iter().map(|&i| get(b, i)).find(|x| x.visible()).unwrap_or_else(|| get(b, sel[0]));
        let (mut st, mut w, mut col) = (refb.style, if refb.w > 0.0 { refb.w } else { default_line().w }, Some(refb.color));
        let any_vis = sel.iter().any(|&i| get(b, i).visible());
        let mut apply = |f: &dyn Fn(&mut Border)| {
            for &i in &sel {
                let s = match i {
                    0 => &mut b.l,
                    1 => &mut b.r,
                    2 => &mut b.t,
                    _ => &mut b.b,
                };
                f(s);
            }
            changed = true;
        };
        row(ui, "Stil", |ui| {
            if line_style_combo(ui, &format!("{id}_st"), &mut st) {
                apply(&|s| s.style = st);
            }
        });
        row(ui, "Breite", |ui| {
            if line_width_combo(ui, &format!("{id}_w"), &mut w) {
                apply(&|s| {
                    if s.visible() || !any_vis {
                        s.w = w
                    }
                });
            }
        });
        row(ui, "Farbe", |ui| {
            if color_btn(ui, &format!("{id}_col"), &mut col, "") {
                if let Some(cc) = col {
                    apply(&|s| s.color = cc | 0xFF00_0000);
                }
            }
        });
    });
    ui.data_mut(|d| d.insert_temp(tgt_id, target));

    group(ui, "Abstand zum Inhalt", |ui| {
        if check(ui, &mut same, "Auf allen Seiten gleich") && same {
            b.pad = [b.pad[0]; 4];
            changed = true;
        }
        let names = ["Links", "Rechts", "Oben", "Unten"];
        if same {
            row(ui, "Abstand", |ui| {
                let mut v = b.pad[0];
                if len(ui, &mut v, 0.0..=144.0).changed() {
                    b.pad = [v; 4];
                    changed = true;
                }
            });
        } else {
            for (i, n) in names.iter().enumerate() {
                row(ui, n, |ui| {
                    if len(ui, &mut b.pad[i], 0.0..=144.0).changed() {
                        changed = true;
                    }
                });
            }
        }
    });
    ui.data_mut(|d| d.insert_temp(same_id, same));

    group(ui, "Schatten", |ui| {
        row(ui, "Versatz", |ui| {
            if len(ui, &mut b.shadow, 0.0..=36.0).changed() {
                changed = true;
            }
        });
        if b.shadow > 0.0 {
            row(ui, "Farbe", |ui| {
                let mut col = Some(b.shadow_color);
                if color_btn(ui, &format!("{id}_shcol"), &mut col, "") {
                    if let Some(cc) = col {
                        b.shadow_color = cc | 0xFF00_0000;
                        changed = true;
                    }
                }
            });
        }
    });
    changed
}

// ------------------------------------------------------------------------------------------------ Anordnung

/// Breite der Beschriftung in `row`.
pub const LABEL_W: f32 = 150.0;

/// Gruppe mit Überschrift (leicht: Überschrift in Akzentfarbe, darunter der Inhalt).
pub fn group<R>(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_space(sp::S);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(title).size(fs::SMALL).strong().color(c(pal().accent)));
        let y = ui.cursor().center().y;
        let (x0, x1) = (ui.cursor().left() + sp::XS, ui.max_rect().right());
        if x1 > x0 {
            ui.painter().line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, c(pal().line)));
        }
    });
    ui.add_space(sp::XS);
    let r = ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = sp::S;
        body(ui)
    });
    ui.add_space(sp::XS);
    r.inner
}

/// Zeile „Beschriftung …… Bedienelement“: Beschriftung links mit fester Breite `LABEL_W` (unter 420 pt Breite über dem Element).
pub fn row<R>(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui) -> R) -> R {
    let lab = egui::RichText::new(label).size(fs::BODY).color(c(pal().text));
    if ui.available_width() < 420.0 {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(egui::RichText::new(label).size(fs::SMALL).color(c(pal().dim)));
            body(ui)
        })
        .inner
    } else {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(LABEL_W, H), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_size(vec2(LABEL_W, H));
                ui.add(egui::Label::new(lab).truncate());
            });
            body(ui)
        })
        .inner
    }
}

/// Registerleiste (Reiter). Bei Platzmangel waagrecht rollbar. true, wenn gewechselt.
pub fn tabs(ui: &mut Ui, cur: &mut usize, names: &[&str]) -> bool {
    let p = pal();
    let mut changed = false;
    let line_y = ui.cursor().top() + 34.0;
    let (x0, x1) = (ui.max_rect().left(), ui.max_rect().right());
    ui.painter().line_segment([pos2(x0, line_y), pos2(x1, line_y)], Stroke::new(1.0, c(p.line)));
    egui::ScrollArea::horizontal().id_salt(names.join("|")).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, n) in names.iter().enumerate() {
                let w = text_w(ui, n) + 24.0;
                let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
                let sel = *cur == i;
                if resp.hovered() && !sel {
                    ui.painter().rect_filled(Rect::from_min_max(rect.min, rect.max - vec2(0.0, 3.0)), CornerRadius::same(6), c(p.hover));
                }
                ui.painter().text(pos2(rect.center().x, rect.center().y - 1.0), egui::Align2::CENTER_CENTER, n, body_font(), c(if sel { p.accent } else { p.text }));
                if sel {
                    ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 3.0), pos2(rect.right() - 6.0, rect.bottom())), CornerRadius::same(2), c(p.accent));
                }
                if resp.clicked() && !sel {
                    *cur = i;
                    changed = true;
                }
            }
        });
    });
    ui.add_space(sp::XS);
    changed
}

/// Vorschaufläche (vertiefter Kasten); liefert Rechteck und Zeichner mit Clip.
pub fn preview(ui: &mut Ui, size: Vec2) -> (Rect, Painter) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(8), c(pal().sunken));
    ui.painter().rect_stroke(rect, CornerRadius::same(8), Stroke::new(1.0, c(pal().line)), StrokeKind::Inside);
    (rect, ui.painter().with_clip_rect(rect.shrink(1.0)))
}

/// Knopf nur mit Icon (28 pt); `active` = eingerastet, `enabled` false = grau und ohne Wirkung.
pub fn icon_btn(ui: &mut Ui, icon: Icon, tip: &str, active: bool, enabled: bool) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(H), if enabled { Sense::click() } else { Sense::hover() });
    if enabled {
        style::btn_bg(ui, rect, &resp, active);
    }
    let col = if !enabled { p.disabled } else if active { p.accent } else { p.text };
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), icon, c(col));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    resp.on_hover_text(tip)
}

/// Icon + Text (für Menüzeilen/Seitenleiste), über die ganze Breite.
pub fn icon_text_btn(ui: &mut Ui, icon: Icon, label: &str, active: bool) -> Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    style::btn_bg(ui, rect.shrink2(vec2(-2.0, 0.0)), &resp, active);
    let col = if active { p.accent } else { p.text };
    icons::paint(ui.painter(), Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), Vec2::splat(18.0)), icon, c(if active { p.accent } else { p.dim }));
    ui.painter().text(pos2(rect.left() + 38.0, rect.center().y), egui::Align2::LEFT_CENTER, label, body_font(), c(col));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    resp
}

/// Hinweiszeile (klein, gedämpft, umbrechend).
pub fn hint(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(style::hint(text)).wrap());
}

// ------------------------------------------------------------------------------------------------ Dialograhmen

/// Ergebnis eines Dialogs je Bild.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Done {
    Open,
    Ok,
    Cancel,
    Extra(usize),
}

/// Beschreibung eines modalen Dialogs; `show` zeichnet ihn.
pub struct Dlg<'a> {
    pub id: &'a str,
    pub title: &'a str,
    /// Wunschbreite, wird auf den Bildschirm begrenzt.
    pub width: f32,
    /// "" = kein OK-Knopf.
    pub ok: &'a str,
    /// "" = nur „Schließen“.
    pub cancel: &'a str,
    /// Weitere Knöpfe links (z. B. „Zurücksetzen“, „Anwenden“).
    pub extra: &'a [&'a str],
    pub ok_enabled: bool,
    /// Enter löst OK aus.
    pub enter_ok: bool,
}

impl<'a> Dlg<'a> {
    /// Dialog mit Vorgaben: Breite 520, „OK“/„Abbrechen“, keine Zusatzknöpfe.
    pub fn new(id: &'a str, title: &'a str) -> Self {
        Dlg { id, title, width: 520.0, ok: "OK", cancel: "Abbrechen", extra: &[], ok_enabled: true, enter_ok: true }
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }
    pub fn ok(mut self, s: &'a str) -> Self {
        self.ok = s;
        self
    }
    pub fn cancel(mut self, s: &'a str) -> Self {
        self.cancel = s;
        self
    }
    pub fn extra(mut self, e: &'a [&'a str]) -> Self {
        self.extra = e;
        self
    }
    pub fn ok_enabled(mut self, b: bool) -> Self {
        self.ok_enabled = b;
        self
    }
    pub fn enter_ok(mut self, b: bool) -> Self {
        self.enter_ok = b;
        self
    }

    /// Zeigt den Dialog modal: Kopf mit Titel und Schließen-Kreuz, Inhalt in senkrechter ScrollArea (höchstens Bildschirmhöhe − 160), Fuß mit Knöpfen.
    /// Esc, Kreuz und Klick daneben ergeben `Cancel`.
    pub fn show(self, ctx: &Context, body: impl FnOnce(&mut Ui)) -> Done {
        let screen = ctx.content_rect();
        let width = self.width.min(screen.width() - 24.0).max(240.0);
        let max_body = (screen.height() - 160.0).max(120.0);
        let margin = sp::XL;
        let multi_id = Id::unique("owd_multi_focus");
        ctx.data_mut(|d| d.insert_temp(multi_id, false));
        let mut done = Done::Open;
        let label_cancel = if self.cancel.is_empty() { "Schließen" } else { self.cancel };
        let mr = egui::Modal::new(Id::unique(("owd_dlg", self.id))).frame(style::card().inner_margin(Margin::same(margin as i8))).show(ctx, |ui| {
            ui.set_width(width - 2.0 * margin - 2.0);
            ui.spacing_mut().item_spacing.y = sp::S;
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(self.title).size(fs::SECTION + 5.0).strong().color(c(pal().text)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(H), Sense::click());
                    style::btn_bg(ui, rect, &resp, false);
                    paint_cross(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(10.0)), c(pal().dim), 1.6);
                    if resp.on_hover_text("Schließen").clicked() {
                        done = Done::Cancel;
                    }
                });
            });
            ui.add_space(sp::XS);
            egui::ScrollArea::vertical().id_salt(("owd_dlg_body", self.id)).max_height(max_body).auto_shrink([false, true]).show(ui, |ui| {
                ui.set_width(ui.available_width());
                body(ui);
            });
            ui.add_space(sp::S);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                for (i, e) in self.extra.iter().enumerate() {
                    if style::outline_btn(ui, e, 34.0).clicked() {
                        done = Done::Extra(i);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = sp::S;
                    if !self.ok.is_empty() {
                        ui.add_enabled_ui(self.ok_enabled, |ui| {
                            if style::primary_btn(ui, self.ok, 34.0).clicked() {
                                done = Done::Ok;
                            }
                        });
                    }
                    if style::plain_btn(ui, label_cancel, 34.0).clicked() {
                        done = Done::Cancel;
                    }
                });
            });
        });
        if done == Done::Open {
            let multi = ctx.data(|d| d.get_temp::<bool>(multi_id)).unwrap_or(false);
            if self.enter_ok && self.ok_enabled && !self.ok.is_empty() && !multi && mr.is_top_modal && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                done = Done::Ok;
            } else if mr.should_close() {
                done = Done::Cancel;
            }
        }
        done
    }
}

// ------------------------------------------------------------------------------------------------ Tests

/// Bearbeitungspuffer mit Auszeichnung je Zeichen (Kommentare, Rich-Text-Inhaltssteuerelement). Gespeichert wird als
/// Text mit Marken (`[b]…[/b]`), siehe `richtext`.
#[derive(Clone, Debug, Default)]
pub struct RichBuf {
    pub text: String,
    pub fm: Vec<u8>,
    /// Zuletzt gesehene Auswahl (Zeichenstellen).
    pub sel: (usize, usize),
}

impl RichBuf {
    pub fn from_markup(s: &str) -> Self {
        let (text, fm) = owndraw_core::ownwrite::richtext::to_chars(s);
        RichBuf { text, fm, sel: (0, 0) }
    }

    pub fn markup(&self) -> String {
        owndraw_core::ownwrite::richtext::from_chars(&self.text, &self.fm)
    }
}

/// Mehrzeiliges Bearbeitungsfeld mit Knöpfen Fett, Kursiv, Unterstrichen, die die Auszeichnung der markierten Stelle
/// umschalten. Der Text erscheint im Feld schon formatiert (Fett: Farbe und weiterer Abstand, weil die
/// Oberflächenschrift keinen Fettschnitt hat). Rückgabe: Antwort des Textfelds.
pub fn rich_edit(ui: &mut Ui, id: &str, buf: &mut RichBuf, hint: &str, rows: usize) -> Response {
    use owndraw_core::ownwrite::richtext as rt;
    let old = buf.text.clone();
    let fm = buf.fm.clone();
    let (txt, strong) = (c(pal().text), ui.visuals().strong_text_color());
    let mut layouter = move |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| -> std::sync::Arc<egui::Galley> {
        let text = text.as_str();
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = wrap;
        let mut cur = String::new();
        let mut cf = 0u8;
        let flush = |job: &mut egui::text::LayoutJob, cur: &mut String, f: u8| {
            if cur.is_empty() {
                return;
            }
            let col = if f & rt::FETT != 0 { strong } else { txt };
            let mut tf = egui::TextFormat::simple(FontId::proportional(fs::BODY), col);
            tf.italics = f & rt::KURSIV != 0;
            if f & rt::UNTERSTRICHEN != 0 {
                tf.underline = Stroke::new(1.0, col);
            }
            if f & rt::FETT != 0 {
                tf.extra_letter_spacing = 0.35;
            }
            job.append(cur, 0.0, tf);
            cur.clear();
        };
        for (i, ch) in text.chars().enumerate() {
            let f = fm.get(i).copied().unwrap_or(0);
            if f != cf {
                flush(&mut job, &mut cur, cf);
                cf = f;
            }
            cur.push(ch);
        }
        flush(&mut job, &mut cur, cf);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let r = ui.add(
        TextEdit::multiline(&mut buf.text)
            .id_salt(id)
            .desired_width(f32::INFINITY)
            .desired_rows(rows)
            .layouter(&mut layouter)
            .background_color(c(pal().sunken))
            .hint_text(egui::RichText::new(hint).color(c(pal().disabled)))
            .margin(Margin::symmetric(10, 6)),
    );
    field_stroke(ui, &r);
    if buf.text != old {
        buf.fm = rt::adjust(&old, &buf.text, &buf.fm);
    }
    if let Some(cr) = egui::text_edit::TextEditState::load(ui.ctx(), r.id).and_then(|st| st.cursor.char_range()) {
        buf.sel = (cr.primary.index.0, cr.secondary.index.0);
    }
    ui.horizontal(|ui| {
        for (label, bit) in [("Fett", rt::FETT), ("Kursiv", rt::KURSIV), ("Unterstrichen", rt::UNTERSTRICHEN)] {
            if style::outline_btn(ui, label, 30.0).clicked() {
                let (a, b) = (buf.sel.0.min(buf.sel.1), buf.sel.0.max(buf.sel.1));
                rt::toggle_chars(&mut buf.fm, a, b, bit);
            }
        }
    });
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_parse_roundtrip() {
        for u in Unit::ALL {
            for pt in [0.0f32, 7.2, 36.0, 72.0, 141.7, 595.0] {
                let s = fmt_len(pt, u);
                let back = parse_len(&s, u).unwrap_or_else(|| panic!("{s}"));
                // Genauigkeit der Anzeige (halbe letzte Stelle) umgerechnet in pt
                let tol = 0.5 * 10f32.powi(-(u.decimals() as i32)) * u.per_pt() + 1e-3;
                assert!((back - pt).abs() <= tol, "{s}: {back} vs {pt}");
                // Anzeige in einer anderen Standardeinheit liest dasselbe
                assert_eq!(parse_len(&s, Unit::Pt), Some(back));
            }
        }
        assert_eq!(fmt_len(70.866, Unit::Cm), "2,50 cm");
        assert_eq!(fmt_len(36.0, Unit::Pt), "36,0 pt");
        assert_eq!(fmt_len(-0.001, Unit::Cm), "0,00 cm");
    }

    #[test]
    fn parse_variants() {
        let cm = |x: f32| x * 72.0 / 2.54;
        let near = |a: Option<f32>, b: f32| (a.unwrap() - b).abs() < 0.01;
        assert!(near(parse_len("2,5", Unit::Cm), cm(2.5)));
        assert!(near(parse_len("2.5 cm", Unit::Pt), cm(2.5)));
        assert!(near(parse_len("12pt", Unit::Cm), 12.0));
        assert!(near(parse_len("1 in", Unit::Cm), 72.0));
        assert!(near(parse_len("10mm", Unit::Cm), cm(1.0)));
        assert!(near(parse_len("1″", Unit::Cm), 72.0));
        assert!(near(parse_len("  3 ", Unit::Mm), 3.0 * 72.0 / 25.4));
        assert!(near(parse_len("-1,5cm", Unit::Mm), -cm(1.5)));
        for bad in ["", "abc", "cm", "1.2.3", "2 xx", "--1", "1,5,5 cm", "NaN", "inf"] {
            assert_eq!(parse_len(bad, Unit::Cm), None, "{bad}");
        }
    }

    #[test]
    fn palette_and_sizes() {
        assert_eq!(PALETTE.len(), 120);
        assert_eq!(PALETTE[0], 0xFF000000);
        assert_eq!(PALETTE[11], 0xFFFFFFFF);
        assert!(PALETTE.iter().all(|c| c >> 24 == 0xFF));
        assert!(SIZES.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(SIZES.len(), 29);
        assert_eq!(fmt_short(10.5, 1), "10,5");
        assert_eq!(fmt_short(12.0, 1), "12");
        assert_eq!(parse_f("10,5 pt", "pt"), Some(10.5));
    }

    #[test]
    fn recent_and_unit_in_context() {
        let ctx = Context::default();
        assert_eq!(unit(&ctx), Unit::Cm);
        set_unit(&ctx, Unit::Inch);
        assert_eq!(unit(&ctx), Unit::Inch);
        for i in 0..20u32 {
            push_recent_color(&ctx, 0xFF000000 | i);
        }
        push_recent_color(&ctx, 0xFF000005);
        let r = recent_colors(&ctx);
        assert_eq!(r.len(), 12);
        assert_eq!(r[0], 0xFF000005);
        assert_eq!(r.iter().filter(|x| **x == 0xFF000005).count(), 1);
    }

    /// Rendert ein Musterblatt aller Elemente (hell) und einen Dialog mit Umrandungs-Editor als PNG in den Scratchpad.
    #[test]
    #[ignore]
    fn widgets_blatt() {
        use crate::softraster::SoftPainter;
        use egui::{Event, RawInput, ViewportId};
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        let ppp = 1.25f32;
        let mut settings = crate::settings::Settings::default();
        settings.theme = crate::settings::Theme::Light;
        let render = |name: &str, w: usize, h: usize, mut ui_fn: Box<dyn FnMut(&Context)>| {
            let ctx = Context::default();
            style::apply(&ctx, &settings);
            let mut sp = SoftPainter::new();
            let mut last = vec![];
            for frame in 0..4 {
                let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32 / ppp, h as f32 / ppp))), ..Default::default() };
                raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(ppp);
                raw.time = Some(frame as f64 * 0.1);
                if frame == 0 {
                    raw.events.push(Event::PointerMoved(pos2(5.0, 5.0)));
                }
                let out = ctx.run_ui(raw, |ui| {
                    ui_fn(ui.ctx());
                });
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                let mut d = out.textures_delta;
                sp.paint(w, h, c(pal().bg), &prims, ppp, &mut d);
                last = sp.pixels().to_vec();
            }
            let mut pm = owndraw_core::tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
            for (i, px) in last.iter().enumerate() {
                pm.data_mut()[i * 4..i * 4 + 4].copy_from_slice(px);
            }
            pm.save_png(format!("{dir}/{name}")).unwrap();
        };
        // Musterblatt
        let (mut l, mut n, mut i, mut pc, mut ol) = (72.0f32, 1.5f32, 3i32, 1.0f32, None::<f32>);
        let (mut cb, mut tr, mut rd) = (true, None::<bool>, 1);
        let (mut al, mut sa) = (0usize, 1usize);
        let mut font = "Serif".to_string();
        let mut size = 11.5f32;
        let mut col = Some(0xFF2A6099u32);
        let mut col_none = None::<u32>;
        let mut bs = BorderStyle::Dashed;
        let mut bw = 1.5f32;
        let mut cur_tab = 1usize;
        let mut name = "Vorlage".to_string();
        let mut multi = String::new();
        let mut lst = 1usize;
        let mut cg = Some(0xFFFF8000u32);
        let mut cs = "Zwei".to_string();
        let items: Vec<String> = ["Eins", "Zwei", "Drei", "Vier", "Fünf"].iter().map(|s| s.to_string()).collect();
        let mut chosen = 2u8;
        render(
            "widgets.png",
            860,
            1500,
            Box::new(move |ctx| {
                push_recent_color(ctx, 0xFFFF0000);
                push_recent_color(ctx, 0xFF00A933);
                egui::Area::new(Id::unique("sheet")).fixed_pos(pos2(12.0, 8.0)).show(ctx, |ui| {
                    ui.set_width(660.0);
                    tabs(ui, &mut cur_tab, &["Format", "Absatz", "Schrift", "Umrandung", "Hintergrund"]);
                    group(ui, "Zahlenfelder", |ui| {
                        row(ui, "Länge", |ui| {
                            len(ui, &mut l, 0.0..=1000.0);
                        });
                        row(ui, "Länge (leer)", |ui| {
                            opt_len(ui, &mut ol, 0.0..=1000.0, 56.7);
                        });
                        row(ui, "Zahl", |ui| {
                            num(ui, &mut n, 0.0..=10.0, 0.1, 1, "pt");
                        });
                        row(ui, "Ganzzahl / Prozent", |ui| {
                            int(ui, &mut i, 0..=9);
                            percent(ui, &mut pc, 0.1..=5.0);
                        });
                    });
                    group(ui, "Auswahl", |ui| {
                        row(ui, "Schrift, Größe", |ui| {
                            font_combo(ui, "f", &mut font, 160.0);
                            size_combo(ui, "s", &mut size, 80.0);
                        });
                        row(ui, "Aufklappliste", |ui| {
                            combo(ui, "c1", &mut chosen, &[(1u8, "Links"), (2, "Mitte"), (3, "Rechts")]);
                            combo_str(ui, "c2", &mut cs, &items, 0.0);
                        });
                        row(ui, "Umschalter", |ui| {
                            seg(ui, &mut al, &[(0usize, "Links"), (1, "Zentriert"), (2, "Rechts"), (3, "Block")]);
                        });
                        row(ui, "Mit Icons", |ui| {
                            seg_icon(ui, &mut sa, &[(0usize, Icon::Save, "Eins"), (1, Icon::Open, "Zwei"), (2, Icon::Close, "Drei")]);
                            icon_btn(ui, Icon::Save, "Speichern", false, true);
                            icon_btn(ui, Icon::Open, "Offen", true, true);
                            icon_btn(ui, Icon::Close, "Aus", false, false);
                        });
                        ui.horizontal(|ui| {
                            check(ui, &mut cb, "Kästchen");
                            tri(ui, &mut tr, "Dreiwertig");
                            radio(ui, &mut rd, 1, "Option A");
                            radio(ui, &mut rd, 2, "Option B");
                        });
                        text(ui, &mut name, "Name");
                        text_multi(ui, &mut multi, "Mehrzeiliger Hinweis", 2);
                        list_box(ui, "lst", &items, &mut lst, 90.0);
                        icon_text_btn(ui, Icon::Save, "Icon mit Text", false);
                        icon_text_btn(ui, Icon::Open, "Aktiv", true);
                        hint(ui, "Das ist eine Hinweiszeile. Sie ist klein, gedämpft und bricht um, wenn der Platz nicht reicht.");
                    });
                    group(ui, "Farbe und Linien", |ui| {
                        row(ui, "Farbknöpfe", |ui| {
                            color_btn(ui, "cb1", &mut col, "Automatisch");
                            color_btn(ui, "cb2", &mut col_none, "Keine Füllung");
                        });
                        row(ui, "Linie", |ui| {
                            line_style_combo(ui, "ls", &mut bs);
                            line_width_combo(ui, "lw", &mut bw);
                        });
                        color_grid(ui, "grid", &mut cg, "Automatisch");
                    });
                });
            }),
        );
        // Dialog mit Umrandungseditor
        let mut b = Borders::all(Border { w: 1.5, style: BorderStyle::Dashed, color: 0xFF2A6099 }, 4.0);
        b.b = Border::solid(3.0, 0xFFD93F3F);
        b.shadow = 4.0;
        b.pad = [6.0, 6.0, 4.0, 4.0];
        render(
            "widgets_dialog.png",
            760,
            1000,
            Box::new(move |ctx| {
                let d = Dlg::new("t", "Absatz: Umrandung").width(560.0).extra(&["Zurücksetzen"]).show(ctx, |ui| {
                    borders_edit(ui, "be", &mut b, false);
                });
                let _ = d;
            }),
        );
    }
}

/// Text mit den Marken `[b]`, `[i]`, `[u]` (Kommentare) als formatierter Text. Fett wird durch Farbe und etwas weiteren
/// Abstand angedeutet, weil die Oberflächenschrift keinen Fettschnitt hat.
pub fn rich_label(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for sp in owndraw_core::ownwrite::richtext::parse(text) {
        let col = if sp.bold { ui.visuals().strong_text_color() } else { color };
        let mut f = egui::TextFormat::simple(egui::FontId::proportional(size), col);
        f.italics = sp.italic;
        if sp.underline {
            f.underline = egui::Stroke::new(1.0, col);
        }
        if sp.bold {
            f.extra_letter_spacing = 0.35;
        }
        job.append(&sp.text, 0.0, f);
    }
    ui.label(job)
}

// ------------------------------------------------------------------------------------------------ Fläche

/// Bearbeitet eine Fläche (keine, einfarbig, Verlauf, Bild, Muster, Schraffur, Transparenz) mit Vorschau.
/// `imgs` sind die Bilder des Dokuments (Auswahl für Bildflächen). true, wenn etwas geändert wurde.
/// „Aus Datei …“ meldet den Wunsch über `ctx`; `Writer::ui` fragt die Datei an und gibt den Namen zurück.
pub fn fill_edit(ui: &mut Ui, id: &str, f: &mut owndraw_core::ownwrite::Fill, imgs: &owndraw_core::ownwrite::io::Images) -> bool {
    use owndraw_core::ownwrite::{fill, FillImageMode, FillKind, GradKind, HatchKind};
    let ctx = ui.ctx().clone();
    let mut changed = false;
    // Datei, die für diese Fläche gewählt wurde
    let armed = Id::new(("w-fill-armed", id));
    if let Some(name) = ctx.data_mut(|d| d.remove_temp::<String>(Id::new("w-fill-img-new"))) {
        if ctx.data(|d| d.get_temp::<bool>(armed)).unwrap_or(false) {
            f.kind = FillKind::Image;
            f.image = name;
            ctx.data_mut(|d| d.remove_temp::<bool>(armed));
            changed = true;
        } else {
            ctx.data_mut(|d| d.insert_temp(Id::new("w-fill-img-new"), name));
        }
    }
    // Art
    let kinds = [(FillKind::None, "Keine"), (FillKind::Solid, "Farbe"), (FillKind::Gradient, "Verlauf"), (FillKind::Image, "Bild"), (FillKind::Pattern, "Muster"), (FillKind::Hatch, "Schraffur")];
    row(ui, "Art", |ui| {
        let old = f.kind;
        if combo(ui, &format!("{id}-kind"), &mut f.kind, &kinds) && old != f.kind {
            // sinnvolle Vorgaben beim Wechsel
            if f.kind == FillKind::Solid && f.color >> 24 == 0 {
                f.color = 0xFFCCCCCC;
            }
            changed = true;
        }
    });
    let opt = |v: u32| if v >> 24 == 0 { None } else { Some(v) };
    match f.kind {
        FillKind::None => {}
        FillKind::Solid => row(ui, "Farbe", |ui| {
            let mut o = opt(f.color);
            if color_btn(ui, &format!("{id}-c1"), &mut o, "") {
                f.color = o.map(|x| x | 0xFF00_0000).unwrap_or(0xFFCCCCCC);
                changed = true;
            }
        }),
        FillKind::Gradient => {
            row(ui, "Von", |ui| {
                let mut o = opt(f.color);
                if color_btn(ui, &format!("{id}-c1"), &mut o, "") {
                    f.color = o.map(|x| x | 0xFF00_0000).unwrap_or(0xFFCCCCCC);
                    changed = true;
                }
                ui.label(egui::RichText::new("nach").size(fs::SMALL).color(c(pal().dim)));
                let mut o2 = opt(f.color2);
                if color_btn(ui, &format!("{id}-c2"), &mut o2, "") {
                    f.color2 = o2.map(|x| x | 0xFF00_0000).unwrap_or(0xFFFFFFFF);
                    changed = true;
                }
            });
            let gk: Vec<(GradKind, &str)> = GradKind::ALL.iter().map(|g| (*g, g.label())).collect();
            row(ui, "Form", |ui| {
                changed |= combo(ui, &format!("{id}-grad"), &mut f.grad, &gk);
            });
            row(ui, "Winkel", |ui| {
                changed |= ui.add(egui::Slider::new(&mut f.angle, 0.0..=360.0).clamping(egui::SliderClamping::Never).suffix("°")).changed();
                f.angle = if f.angle.is_finite() { f.angle.clamp(-3600.0, 3600.0) } else { 0.0 };
            });
            row(ui, "Rand", |ui| {
                changed |= ui.add(egui::Slider::new(&mut f.border, 0.0..=50.0).clamping(egui::SliderClamping::Never).suffix(" %")).changed();
                f.border = if f.border.is_finite() { f.border.clamp(0.0, 50.0) } else { 0.0 };
            });
            if !matches!(f.grad, GradKind::Linear | GradKind::Axial) {
                row(ui, "Mitte", |ui| {
                    changed |= ui.add(egui::Slider::new(&mut f.cx, 0.0..=100.0).clamping(egui::SliderClamping::Never).suffix(" % x")).changed();
                    changed |= ui.add(egui::Slider::new(&mut f.cy, 0.0..=100.0).clamping(egui::SliderClamping::Never).suffix(" % y")).changed();
                    f.cx = if f.cx.is_finite() { f.cx.clamp(0.0, 100.0) } else { 50.0 };
                    f.cy = if f.cy.is_finite() { f.cy.clamp(0.0, 100.0) } else { 50.0 };
                });
            }
        }
        FillKind::Image => {
            let mut names: Vec<String> = imgs.keys().cloned().collect();
            names.sort();
            row(ui, "Bild", |ui| {
                if names.is_empty() {
                    ui.label(egui::RichText::new("Im Dokument ist noch kein Bild.").size(fs::SMALL).color(c(pal().dim)));
                } else {
                    let mut cur = f.image.clone();
                    if combo_str(ui, &format!("{id}-img"), &mut cur, &names, 180.0) && cur != f.image {
                        f.image = cur;
                        changed = true;
                    }
                }
                if ui.add(egui::Button::new("Aus Datei …")).clicked() {
                    ctx.data_mut(|d| {
                        d.insert_temp(Id::new("w-fill-img-pick"), true);
                        d.insert_temp(armed, true);
                    });
                }
            });
            let modes: Vec<(FillImageMode, &str)> = FillImageMode::ALL.iter().map(|m| (*m, m.label())).collect();
            row(ui, "Anordnung", |ui| {
                changed |= combo(ui, &format!("{id}-imode"), &mut f.image_mode, &modes);
            });
        }
        FillKind::Pattern => {
            row(ui, "Muster", |ui| {
                ui.vertical(|ui| {
                    // 8×8-Raster zum Malen
                    let cell = 16.0;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell * 8.0), Sense::click_and_drag());
                    let p = ui.painter_at(rect);
                    p.rect_filled(rect, CornerRadius::ZERO, c(if f.color2 >> 24 == 0 { 0xFFFFFFFF } else { f.color2 }));
                    for y in 0..8 {
                        for x in 0..8 {
                            let r = Rect::from_min_size(rect.min + vec2(x as f32, y as f32) * cell, Vec2::splat(cell));
                            if f.pattern_bit(x, y) {
                                p.rect_filled(r, CornerRadius::ZERO, c(f.color | 0xFF00_0000));
                            }
                            p.rect_stroke(r, CornerRadius::ZERO, Stroke::new(0.5, c(pal().line)), StrokeKind::Inside);
                        }
                    }
                    if resp.dragged() || resp.clicked() {
                        if let Some(q) = resp.interact_pointer_pos() {
                            let (x, y) = (((q.x - rect.min.x) / cell).floor() as i32, ((q.y - rect.min.y) / cell).floor() as i32);
                            if (0..8).contains(&x) && (0..8).contains(&y) {
                                // Klick kippt, Ziehen malt mit dem Zustand des ersten Feldes
                                let key = Id::new(("w-fill-paint", id));
                                let on = if resp.drag_started() || resp.clicked() {
                                    let v = !f.pattern_bit(x as usize, y as usize);
                                    ctx.data_mut(|d| d.insert_temp(key, v));
                                    v
                                } else {
                                    ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(true)
                                };
                                if f.pattern_bit(x as usize, y as usize) != on {
                                    f.set_pattern_bit(x as usize, y as usize, on);
                                    changed = true;
                                }
                            }
                        }
                    }
                });
            });
            row(ui, "Vorlagen", |ui| {
                let names: Vec<String> = fill::PATTERNS.iter().map(|(n, _)| n.to_string()).collect();
                let mut cur = fill::PATTERNS.iter().find(|(_, b)| *b == f.pattern).map(|(n, _)| n.to_string()).unwrap_or_else(|| "Eigenes".into());
                let mut all = names.clone();
                all.push("Eigenes".into());
                if combo_str(ui, &format!("{id}-pat"), &mut cur, &all, 150.0) {
                    if let Some((_, b)) = fill::PATTERNS.iter().find(|(n, _)| *n == cur) {
                        f.pattern = *b;
                        changed = true;
                    }
                }
            });
            row(ui, "Vordergrund", |ui| {
                let mut o = opt(f.color);
                if color_btn(ui, &format!("{id}-c1"), &mut o, "") {
                    f.color = o.map(|x| x | 0xFF00_0000).unwrap_or(0xFF000000);
                    changed = true;
                }
                ui.label(egui::RichText::new("Hintergrund").size(fs::SMALL).color(c(pal().dim)));
                let mut o2 = opt(f.color2);
                if color_btn(ui, &format!("{id}-c2"), &mut o2, "Durchsichtig") {
                    f.color2 = o2.map(|x| x | 0xFF00_0000).unwrap_or(0);
                    changed = true;
                }
            });
        }
        FillKind::Hatch => {
            let hk: Vec<(HatchKind, &str)> = HatchKind::ALL.iter().map(|h| (*h, h.label())).collect();
            row(ui, "Linien", |ui| {
                changed |= combo(ui, &format!("{id}-hatch"), &mut f.hatch, &hk);
            });
            row(ui, "Abstand", |ui| {
                changed |= ui.add(egui::Slider::new(&mut f.hatch_gap, 1.0..=40.0).clamping(egui::SliderClamping::Never).suffix(" pt")).changed();
                f.hatch_gap = if f.hatch_gap.is_finite() { f.hatch_gap.clamp(1.0, 200.0) } else { 6.0 };
            });
            row(ui, "Winkel", |ui| {
                changed |= ui.add(egui::Slider::new(&mut f.angle, 0.0..=180.0).clamping(egui::SliderClamping::Never).suffix("°")).changed();
                f.angle = if f.angle.is_finite() { f.angle.clamp(-3600.0, 3600.0) } else { 0.0 };
            });
            row(ui, "Linienfarbe", |ui| {
                let mut o = opt(f.color);
                if color_btn(ui, &format!("{id}-c1"), &mut o, "") {
                    f.color = o.map(|x| x | 0xFF00_0000).unwrap_or(0xFF000000);
                    changed = true;
                }
                ui.label(egui::RichText::new("Hintergrund").size(fs::SMALL).color(c(pal().dim)));
                let mut o2 = opt(f.color2);
                if color_btn(ui, &format!("{id}-c2"), &mut o2, "Durchsichtig") {
                    f.color2 = o2.map(|x| x | 0xFF00_0000).unwrap_or(0);
                    changed = true;
                }
            });
        }
    }
    if f.kind != FillKind::None {
        row(ui, "Transparenz", |ui| {
            let mut t = f.transp as f32;
            if ui.add(egui::Slider::new(&mut t, 0.0..=100.0).clamping(egui::SliderClamping::Never).suffix(" %")).changed() {
                f.transp = if t.is_finite() { t.clamp(0.0, 100.0).round() as u8 } else { 0 };
                changed = true;
            }
        });
        if f.kind == FillKind::Gradient {
            row(ui, "Transparenzverlauf", |ui| {
                let mut on = f.transp_end.is_some();
                if check(ui, &mut on, "bis") {
                    f.transp_end = if on { Some(f.transp.max(50)) } else { None };
                    changed = true;
                }
                if let Some(e) = f.transp_end {
                    let mut t = e as f32;
                    if ui.add(egui::Slider::new(&mut t, 0.0..=100.0).clamping(egui::SliderClamping::Never).suffix(" %")).changed() {
                        f.transp_end = Some(if t.is_finite() { t.clamp(0.0, 100.0).round() as u8 } else { 0 });
                        changed = true;
                    }
                }
            });
        }
        // Vorschau
        let (rect, p) = preview(ui, vec2(ui.available_width().min(260.0), 54.0));
        p.rect_filled(rect, CornerRadius::ZERO, c(0xFFFFFFFF));
        // Schachbrett hinter durchsichtigen Flächen
        for i in 0..((rect.width() / 9.0) as i32 + 1) {
            for j in 0..((rect.height() / 9.0) as i32 + 1) {
                if (i + j) % 2 == 0 {
                    let r = Rect::from_min_size(rect.min + vec2(i as f32, j as f32) * 9.0, Vec2::splat(9.0)).intersect(rect);
                    p.rect_filled(r, CornerRadius::ZERO, c(0xFFE5E7EB));
                }
            }
        }
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{f:?}{}", imgs.get(&f.image).map(|b| b.len()).unwrap_or(0)).hash(&mut h);
            h.finish()
        };
        let tid = Id::new(("w-fill-tex", id));
        let cached: Option<(u64, egui::TextureHandle)> = ctx.data(|d| d.get_temp(tid));
        let tex = match cached {
            Some((k, t)) if k == key => Some(t),
            _ => fill::render_pixmap(f, rect.width(), rect.height(), 1.0, imgs).map(|pm| {
                let img = egui::ColorImage::from_rgba_premultiplied([pm.width() as usize, pm.height() as usize], pm.data());
                let t = ctx.load_texture("w-fill-preview", img, egui::TextureOptions::LINEAR);
                ctx.data_mut(|d| d.insert_temp(tid, (key, t.clone())));
                t
            }),
        };
        if let Some(t) = tex {
            p.image(t.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    }
    changed
}

/// Wie [`fill_edit`], die Bilder des Dokuments kommen aus dem Speicher von `ctx` (von `Writer::ui` bereitgestellt).
pub fn fill_edit_ctx(ui: &mut Ui, id: &str, f: &mut owndraw_core::ownwrite::Fill) -> bool {
    let imgs: std::sync::Arc<owndraw_core::ownwrite::io::Images> = ui.ctx().data(|d| d.get_temp(Id::new("w-doc-images"))).unwrap_or_default();
    fill_edit(ui, id, f, &imgs)
}

/// Fläche mit altem Farbfeld `bg`: bearbeitet die wirksame Fläche und schreibt sie zurück (`bg` und `fill`).
pub fn fill_field(ui: &mut Ui, id: &str, bg: &mut u32, fill: &mut owndraw_core::ownwrite::Fill) -> bool {
    let mut f = owndraw_core::ownwrite::Fill::eff(*bg, fill);
    if fill_edit_ctx(ui, id, &mut f) {
        let (b, fl) = f.store();
        *bg = b;
        *fill = fl;
        true
    } else {
        false
    }
}
