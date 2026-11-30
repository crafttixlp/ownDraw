//! Kopfzeile mit Menüleiste, Kontextmenü und Befehlssuche.
//!
//! - [`show`]: eine ruhige Leiste (Zurück, Name, Menüs, Speicherstand, Suche, Hilfe); schmal: Knopf „Menü“ mit
//!   Akkordeon; Vollbild: flache Leiste, die am oberen Rand aufklappt; Druckvorschau: eigene Vorschau-Leiste.
//! - [`item`], [`tree`]: Menüeinträge und ganze Menübäume (auch für Aufklappmenüs der Symbolleisten).
//! - [`context`]: Kontextmenü der Dokumentansicht, je nach Stelle kurz und passend.
//! - [`palette`]: Befehlssuche (Strg+Umschalt+P).

#![allow(dead_code)]

use super::cmd::{self, Cmd, Icon, CMDS, M};
use super::{dialogs, exec, icons, narrow, Writer};
use crate::app::Shared;
use crate::autosave::AutosaveStatus;
use crate::style::{self, c, fs, pal, sp};
use egui::{Align, Align2, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, Sense, Stroke, Vec2};
use owndraw_core::ownwrite::{edit, lang, nav, track, Anchor, ImageFilter, ImageMode, Wrap};
use std::sync::OnceLock;

/// Zustand der Menüleiste.
#[derive(Default)]
pub struct State {
    /// Zuletzt benutzte Befehle (neuester zuerst, höchstens 8).
    recent: Vec<Cmd>,
    /// Ausgewählte Zeile der Befehlssuche und der Suchtext, zu dem sie gehört.
    pal_sel: usize,
    pal_q: String,
    pal_scroll: bool,
    /// Textfeld zum Umbenennen hat schon den Fokus bekommen.
    rename_focus: bool,
    /// Vollbild: Kopfzeile ist eingeblendet.
    full_open: bool,
    /// Aufgeklappter Menüname im schmalen Menü.
    acc: Option<&'static str>,
    /// Lage der Menünamen am Bildschirm (letztes Bild; für Tests).
    tabs: Vec<(&'static str, Rect)>,
}

impl State {
    /// Merkt einen Befehl für „Zuletzt benutzt“.
    fn remember(&mut self, c: Cmd) {
        if c == Cmd::Palette {
            return;
        }
        self.recent.retain(|x| *x != c);
        self.recent.insert(0, c);
        self.recent.truncate(8);
    }
}

// ---------------------------------------------------------------- Zeichenhilfen

/// Breite eines Textes in Punkten.
fn measure(ui: &egui::Ui, text: &str, size: f32) -> f32 {
    ui.fonts_mut(|f| f.layout_no_wrap(text.to_string(), FontId::proportional(size), Color32::WHITE).size().x)
}

/// Gemalter Haken.
fn paint_check(p: &egui::Painter, r: Rect, col: Color32) {
    let (x, y) = (r.left(), r.top());
    let s = r.width() / 18.0;
    p.add(egui::Shape::line(vec![Pos2::new(x + 3.0 * s, y + 9.5 * s), Pos2::new(x + 7.0 * s, y + 13.5 * s), Pos2::new(x + 15.0 * s, y + 4.5 * s)], Stroke::new(2.0, col)));
}

/// Gemalter Pfeil (Untermenü: nach rechts, Akkordeon: nach unten bzw. oben).
fn paint_chevron(p: &egui::Painter, center: Pos2, dir: Vec2, col: Color32) {
    let perp = Vec2::new(-dir.y, dir.x);
    let a = center - dir * 3.0 + perp * 4.5;
    let b = center + dir * 3.0;
    let d = center - dir * 3.0 - perp * 4.5;
    p.add(egui::Shape::line(vec![a, b, d], Stroke::new(1.6, col)));
}

/// Gemalte Menü-Striche (drei Linien).
fn paint_burger(p: &egui::Painter, r: Rect, col: Color32) {
    for k in -1..=1 {
        let y = r.center().y + k as f32 * 5.0;
        p.line_segment([Pos2::new(r.center().x - 8.0, y), Pos2::new(r.center().x + 8.0, y)], Stroke::new(1.8, col));
    }
}

/// Beschreibung einer Menüzeile.
struct Row<'a> {
    icon: Icon,
    check: bool,
    label: &'a str,
    keys: &'a str,
    enabled: bool,
    /// Untermenü (Pfeil rechts).
    sub: bool,
    bold: bool,
    /// Akkordeon: `Some(offen)` malt einen Pfeil nach unten/oben statt nach rechts.
    open: Option<bool>,
}

impl<'a> Row<'a> {
    fn new(label: &'a str) -> Row<'a> {
        Row { icon: Icon::None, check: false, label, keys: "", enabled: true, sub: false, bold: false, open: None }
    }
}

/// Eine Menüzeile über die volle Breite: Icon oder Haken, Beschriftung, Kürzel rechts.
fn row(ui: &mut egui::Ui, nar: bool, r: Row) -> egui::Response {
    let p = pal();
    let h = if nar { 40.0 } else { 30.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    if ui.is_rect_visible(rect) {
        let pt = ui.painter();
        if r.enabled && (resp.hovered() || resp.has_focus() || resp.is_pointer_button_down_on()) {
            pt.rect_filled(rect.shrink2(Vec2::new(2.0, 0.0)), CornerRadius::same(style::btn_r().min(8)), c(if resp.is_pointer_button_down_on() { p.press } else { p.hover }));
        }
        let col = c(if r.enabled { p.text } else { p.disabled });
        let ir = Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(18.0));
        if r.check {
            paint_check(pt, ir, if r.enabled { c(p.accent) } else { c(p.disabled) });
        } else if r.icon != Icon::None {
            icons::paint(pt, ir, r.icon, if r.enabled { c(p.dim) } else { c(p.disabled) });
        }
        let font = FontId::proportional(fs::BODY);
        let g = pt.layout_no_wrap(r.label.to_string(), font, col);
        let tx = rect.left() + 38.0;
        if r.bold {
            pt.galley(Pos2::new(tx + 0.6, rect.center().y - g.size().y / 2.0), g.clone(), col);
        }
        pt.galley(Pos2::new(tx, rect.center().y - g.size().y / 2.0), g, col);
        let mut right = rect.right() - 10.0;
        if r.sub {
            paint_chevron(pt, Pos2::new(right - 4.0, rect.center().y), Vec2::X, c(p.dim));
        } else if let Some(open) = r.open {
            paint_chevron(pt, Pos2::new(right - 5.0, rect.center().y), if open { -Vec2::Y } else { Vec2::Y }, c(p.dim));
        } else if !r.keys.is_empty() {
            let kc = if r.enabled { c(p.dim) } else { c(p.disabled) };
            let g = pt.layout_no_wrap(r.keys.to_string(), FontId::proportional(fs::CAPTION), kc);
            right -= g.size().x;
            pt.galley(Pos2::new(right, rect.center().y - g.size().y / 2.0), g, kc);
        }
    }
    resp
}

/// Flacher Symbolknopf mit Hinweistext.
fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str, on: bool, enabled: bool) -> egui::Response {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    if on || resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same(style::btn_r()), c(if on { p.active } else { p.hover }));
    }
    let col = if !enabled { p.disabled } else if on { p.accent } else { p.text };
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(20.0)), icon, c(col));
    resp.on_hover_text(tip)
}

/// Textknopf mit optionalem Icon (Druckvorschau-Leiste, Hinweiszeile).
fn text_button(ui: &mut egui::Ui, icon: Icon, label: &str, primary: bool) -> egui::Response {
    let p = pal();
    let tw = measure(ui, label, fs::BODY);
    let iw = if icon == Icon::None { 0.0 } else { 26.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(tw + iw + 24.0, 32.0), Sense::click());
    let bg = if primary { Some(if resp.hovered() { p.press.max(p.accent) } else { p.accent }) } else if resp.hovered() || resp.has_focus() { Some(p.hover) } else { None };
    if primary {
        ui.painter().rect_filled(rect, CornerRadius::same(style::btn_r()), c(p.accent));
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(style::btn_r()), Color32::from_white_alpha(28));
        }
    } else if let Some(b) = bg {
        ui.painter().rect_filled(rect, CornerRadius::same(style::btn_r()), c(b));
    }
    let col = if primary { c(p.on_accent) } else { c(p.text) };
    let mut x = rect.left() + 12.0;
    if icon != Icon::None {
        icons::paint(ui.painter(), Rect::from_center_size(Pos2::new(x + 9.0, rect.center().y), Vec2::splat(18.0)), icon, col);
        x += 26.0;
    }
    ui.painter().text(Pos2::new(x, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(fs::BODY), col);
    resp
}

// ---------------------------------------------------------------- Menüeinträge und Menübäume

/// Ein Menüeintrag für einen Befehl (Icon, Beschriftung, Tastenkürzel rechts, Haken, grau wenn nicht möglich). true = geklickt und ausgeführt.
pub fn item(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, c: Cmd) -> bool {
    let Some(i) = cmd::info(c) else { return false };
    let nar = narrow(ui.ctx());
    let en = exec::enabled(w, c);
    let ck = exec::checked(w, c);
    // Zuletzt benutzte Dokumente tragen ihren Namen
    let text: String = match c {
        Cmd::OpenRecent(n) => w.recent_docs.get(n.max(0) as usize).map(|e| e.0.clone()).unwrap_or_else(|| i.label.to_string()),
        Cmd::WindowDoc(n) => w.cu.docs.get(n.max(0) as usize).cloned().unwrap_or_else(|| i.label.to_string()),
        _ => cfg_of(w).name_of(i.name).unwrap_or(i.label).to_string(),
    };
    let r = row(ui, nar, Row { icon: i.icon, check: ck, label: &text, keys: cmd::keys_of(i), enabled: en, ..Row::new(&text) });
    if r.clicked() && en {
        w.menu.remember(c);
        ui.close();
        let ctx = ui.ctx().clone();
        w.run(c, sh, &ctx);
        return true;
    }
    false
}

/// Anpassung des gerade gezeigten Menüs (Menüleiste oder Kontextmenü).
fn cfg_of(w: &Writer) -> &super::custom::MenuCfg {
    if w.cu.in_ctx {
        &w.opts.custom.ctx
    } else {
        &w.opts.custom.menus
    }
}

/// Eigene Untermenüs, die an das Menü `title` (im Kontextmenü: leer) angehängt sind.
fn custom_subs(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, title: &str) {
    let subs: Vec<super::custom::SubCfg> = cfg_of(w).subs.iter().filter(|s| s.menu == title && !s.title.trim().is_empty()).cloned().collect();
    for s in subs {
        let items: Vec<M> = s.cmds.iter().filter_map(|n| if n == "|" { Some(M::Sep) } else { super::custom::cmd_by_name(n).map(M::C) }).collect();
        if visible(w, &items, false) {
            style::separator(ui);
            sub(w, ui, sh, &s.title, &items, false);
        }
    }
}

/// Ein Befehl im Menü sichtbar? Gesperrte nie; nicht mögliche nur, wenn `hide` nicht gesetzt ist.
fn shown(w: &Writer, c: Cmd, hide: bool) -> bool {
    if let Cmd::OpenRecent(n) = c {
        return !exec::locked(c) && (n.max(0) as usize) < w.recent_docs.len();
    }
    if let Cmd::WindowDoc(n) = c {
        return (n.max(0) as usize) < w.cu.docs.len() && w.cu.docs.len() > 1;
    }
    // vom Benutzer ausgeblendet (nie die Wege zurück in die Anpassung)
    if !matches!(c, Cmd::CustomizeBars | Cmd::Options | Cmd::Palette) && cmd::info(c).is_some_and(|i| cfg_of(w).is_hidden(i.name)) {
        return false;
    }
    !exec::locked(c) && (!hide || exec::enabled(w, c))
}

/// Zeigt der Baum mindestens einen Eintrag?
fn visible(w: &Writer, items: &[M], hide: bool) -> bool {
    items.iter().any(|m| match m {
        M::C(c) => shown(w, *c, hide),
        M::Sub(_, s) => visible(w, s, hide),
        M::Sep => false,
    })
}

/// Trennlinien nur zwischen sichtbaren Einträgen, nie doppelt oder am Rand.
#[derive(Default)]
struct Seps {
    any: bool,
    pend: bool,
}

impl Seps {
    /// Vor einem sichtbaren Eintrag aufrufen.
    fn pre(&mut self, ui: &mut egui::Ui) {
        if self.pend && self.any {
            style::separator(ui);
        }
        self.pend = false;
        self.any = true;
    }
}

/// Breite, die ein Menü für seine Einträge braucht.
fn tree_width(ui: &egui::Ui, w: &Writer, items: &[M], hide: bool) -> f32 {
    let mut best = 240.0_f32;
    for m in items {
        match m {
            M::C(c) if shown(w, *c, hide) => {
                if let Some(i) = cmd::info(*c) {
                    let k = if cmd::keys_of(i).is_empty() { 0.0 } else { measure(ui, cmd::keys_of(i), fs::CAPTION) + 24.0 };
                    best = best.max(38.0 + measure(ui, i.label, fs::BODY) + 16.0 + k + 10.0);
                }
            }
            M::Sub(t, s) if visible(w, s, hide) => best = best.max(38.0 + measure(ui, t, fs::BODY) + 34.0),
            _ => {}
        }
    }
    best.min(ui.ctx().content_rect().width() - 24.0)
}

/// Untermenü: wide = seitlich aufklappend, schmal = Akkordeon mit Einzug.
fn sub(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, title: &str, items: &[M], hide: bool) {
    let nar = narrow(ui.ctx());
    if nar {
        let id = ui.scope_id().with(("w-sub", title));
        let open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        let r = row(ui, true, Row { open: Some(open), ..Row::new(title) });
        if r.clicked() {
            ui.data_mut(|d| d.insert_temp(id, !open));
        }
        if open {
            ui.indent(id, |ui| walk(w, ui, sh, items, hide, &mut Seps::default()));
        }
    } else {
        let r = row(ui, false, Row { sub: true, ..Row::new(title) });
        let width = tree_width(ui, w, items, hide);
        egui::containers::menu::SubMenu::new().show(ui, &r, |ui| {
            ui.set_width(width);
            walk(w, ui, sh, items, hide, &mut Seps::default());
        });
    }
}

fn walk(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, items: &[M], hide: bool, st: &mut Seps) {
    for m in items {
        match m {
            M::Sep => st.pend = true,
            M::C(c) => {
                if shown(w, *c, hide) {
                    st.pre(ui);
                    item(w, ui, sh, *c);
                }
            }
            M::Sub(t, s) => {
                if visible(w, s, hide) {
                    st.pre(ui);
                    sub(w, ui, sh, t, s, hide);
                }
            }
        }
    }
}

/// Ein ganzer Menübaum (`&[M]`) – auch für Aufklappmenüs der Symbolleisten.
pub fn tree(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, items: &[M]) {
    if !narrow(ui.ctx()) {
        let width = tree_width(ui, w, items, false);
        ui.set_width(width);
    }
    walk(w, ui, sh, items, false, &mut Seps::default());
}

/// Alle Befehle eines Menübaums in Reihenfolge (ohne Untermenü-Titel).
pub fn menu_commands(items: &[M]) -> Vec<Cmd> {
    let mut v = Vec::new();
    for m in items {
        match m {
            M::C(c) => v.push(*c),
            M::Sub(_, s) => v.extend(menu_commands(s)),
            M::Sep => {}
        }
    }
    v
}

/// Die Befehle des Kontextmenüs (zum Anpassen).
pub fn context_commands() -> Vec<Cmd> {
    let mut v = vec![Cmd::Spelling];
    for l in [CLIP, TEXT, REVIEW, LISTS, THINGS, CHANGES, COMMENT, TABLE_SUBS, TABLE_CMDS, OBJ_PROPS_IMG, OBJ_PROPS_FRAME, OBJ_SUBS, OBJ_CMDS] {
        v.extend(menu_commands(l));
    }
    v.extend([Cmd::HfDelete(false), Cmd::HfDelete(true), Cmd::PageDialog, Cmd::PageNumbers, Cmd::EditLink, Cmd::RemoveLink, Cmd::Link]);
    let mut seen = Vec::new();
    v.retain(|c| {
        let new = !seen.contains(c);
        seen.push(*c);
        new
    });
    v
}

// ---------------------------------------------------------------- Kopfzeile

/// Speicherstand als Text und ob er ein Fehler ist.
fn save_text(w: &Writer) -> (&'static str, bool) {
    if w.doc.meta.read_only {
        return ("Schreibgeschützt", false);
    }
    match w.autosave.status() {
        AutosaveStatus::Error(_) => ("Speichern fehlgeschlagen", true),
        AutosaveStatus::Dirty | AutosaveStatus::Saving => ("Wird gespeichert …", false),
        AutosaveStatus::Saved(_) => ("Gespeichert", false),
        AutosaveStatus::Idle => ("", false),
    }
}

/// Gelbe Farben der Hinweiszeile (Hintergrund, Text).
fn warn_colors() -> (Color32, Color32) {
    if pal().dark { (Color32::from_rgb(0x4A, 0x3B, 0x12), Color32::from_rgb(0xFD, 0xE6, 0x8A)) } else { (Color32::from_rgb(0xFE, 0xF3, 0xC7), Color32::from_rgb(0x78, 0x35, 0x0F)) }
}

/// Kopfzeile (Zurück, Name, Menüs, Speicherstand) als oberste Leiste.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let p = pal();
    if w.view.fullscreen && !w.view.preview {
        full_bar(w, ui, sh);
    } else {
        w.menu.full_open = false;
        let frame = Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(sp::S as i8, 0));
        egui::Panel::top("w-menu").exact_size(40.0).frame(frame).show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().line_segment([Pos2::new(r.left() - 20.0, r.bottom() - 0.5), Pos2::new(r.right() + 20.0, r.bottom() - 0.5)], Stroke::new(1.0, c(p.line)));
            bar(w, ui, sh);
        });
    }
    notice(w, ui, sh, &ctx);
}

/// Hinweiszeile unter der Leiste: Dokumentschutz oder Schreibschutz.
fn notice(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, ctx: &egui::Context) {
    if w.view.preview || w.view.fullscreen {
        return;
    }
    let protect = !w.d.set.protect.is_empty();
    if !(protect || w.doc.meta.read_only || w.view.read_only) {
        return;
    }
    let (bg, fg) = warn_colors();
    egui::Panel::top("w-menu-note").exact_size(34.0).frame(Frame::new().fill(bg).inner_margin(Margin::symmetric(sp::M as i8, 0))).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            let (text, button) = if protect { ("Dieses Dokument ist geschützt.", Some(("Schutz aufheben …", Cmd::Protect))) } else if w.view.read_only { ("Du siehst das Dokument nur zum Lesen.", Some(("Bearbeiten", Cmd::EditMode))) } else { ("Diese Datei ist schreibgeschützt.", None) };
            ui.label(egui::RichText::new(text).size(fs::SMALL).color(fg));
            if let Some((label, c)) = button {
                let tw = measure(ui, label, fs::SMALL);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(tw + 20.0, 28.0), Sense::click());
                ui.painter().rect_stroke(rect, CornerRadius::same(style::btn_r()), Stroke::new(1.0, fg), egui::StrokeKind::Inside);
                if resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(style::btn_r()), fg.gamma_multiply(0.15));
                }
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(fs::SMALL), fg);
                if resp.clicked() {
                    w.run(c, sh, ctx);
                }
            }
        });
    });
}

/// Vollbild: flache Leiste; Mausberührung am oberen Rand blendet die Kopfzeile ein.
fn full_bar(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let p = pal();
    let y = ctx.pointer_hover_pos().map(|q| q.y);
    let busy = egui::Popup::is_any_open(&ctx) || w.rename.is_some();
    let hot = y.is_some_and(|y| y < if w.menu.full_open { 52.0 } else { 4.0 });
    w.menu.full_open = hot || (w.menu.full_open && busy);
    egui::Panel::top("w-menu").exact_size(3.0).frame(Frame::new().fill(c(p.accent_soft))).show(ui, |_| {});
    let screen = ctx.content_rect();
    if w.menu.full_open {
        egui::Area::new(egui::Id::unique("w-menu-full")).order(egui::Order::Foreground).fixed_pos(screen.min).show(&ctx, |ui| {
            let frame = Frame::new().fill(c(p.card)).inner_margin(Margin::symmetric(sp::S as i8, 0)).stroke(Stroke::new(1.0, c(p.line)));
            frame.show(ui, |ui| {
                ui.set_width(screen.width() - 18.0);
                ui.set_height(40.0);
                ui.horizontal_centered(|ui| bar_inner(w, ui, sh, true));
            });
        });
    } else {
        egui::Area::new(egui::Id::unique("w-menu-full-end")).order(egui::Order::Foreground).anchor(Align2::RIGHT_TOP, Vec2::new(-8.0, 8.0)).show(&ctx, |ui| {
            let r = text_button(ui, Icon::FullScreen, "Vollbild beenden", false);
            ui.painter().rect_stroke(r.rect, CornerRadius::same(style::btn_r()), Stroke::new(1.0, c(p.line)), egui::StrokeKind::Inside);
            if r.clicked() {
                w.run(Cmd::FullScreen, sh, &ctx);
            }
        });
    }
}

/// Inhalt der Leiste (Normalfall, Vorschau oder Vollbild eingeblendet).
fn bar(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    ui.horizontal_centered(|ui| bar_inner(w, ui, sh, false));
}

fn bar_inner(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, full: bool) {
    let ctx = ui.ctx().clone();
    let nar = narrow(&ctx);
    let p = pal();
    if icon_button(ui, Icon::Back, "Zur Startseite", false, true).clicked() {
        w.run(Cmd::Back, sh, &ctx);
    }
    if w.view.preview {
        preview_bar(w, ui, sh, nar);
        return;
    }
    // Menüs
    if nar {
        menu_button_narrow(w, ui, sh);
    } else {
        menus(w, ui, sh);
    }
    ui.add_space(sp::S);
    // Name (links vom rechten Block, gekürzt)
    let right_w = if nar { 90.0 } else { 300.0 } + if full { 140.0 } else { 0.0 };
    let maxw = (ui.available_width() - right_w).clamp(60.0, 360.0);
    name(w, ui, sh, maxw);
    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        if full && text_button(ui, Icon::FullScreen, "Vollbild beenden", false).clicked() {
            w.run(Cmd::FullScreen, sh, &ctx);
        }
        if icon_button(ui, Icon::Help, "Anleitung und Tipps (F1)", false, true).clicked() {
            w.run(Cmd::Help, sh, &ctx);
        }
        let tip = format!("Befehle suchen ({})", cmd::info(Cmd::Palette).map(cmd::keys_of).filter(|k| !k.is_empty()).unwrap_or("Strg+Umschalt+P"));
        if icon_button(ui, Icon::Search, &tip, w.palette.is_some(), true).clicked() {
            w.run(Cmd::Palette, sh, &ctx);
        }
        if !nar {
            let (t, err) = save_text(w);
            if !t.is_empty() {
                ui.label(egui::RichText::new(t).size(fs::CAPTION).color(c(if err { p.danger_text } else { p.dim })));
            }
        }
    });
}

/// Dokumentname; Klick = umbenennen an Ort und Stelle.
fn name(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, maxw: f32) {
    let p = pal();
    if w.rename.is_none() {
        w.menu.rename_focus = false;
        let shown = crate::ui::elide(w.name(), fs::SECTION, maxw - 16.0, ui);
        let tw = measure(ui, &shown, fs::SECTION);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(tw + 16.0, 32.0), Sense::click());
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(rect, CornerRadius::same(style::btn_r()), c(p.hover));
        }
        ui.painter().text(Pos2::new(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, shown, FontId::proportional(fs::SECTION), c(p.text));
        if resp.on_hover_text("Umbenennen").clicked() {
            w.rename = Some(w.name().to_string());
        }
        return;
    }
    let mut commit = false;
    let mut cancel = false;
    if let Some(n) = w.rename.as_mut() {
        let te = ui.add(egui::TextEdit::singleline(n).desired_width(maxw.min(280.0)).font(FontId::proportional(fs::SECTION)).margin(Margin::symmetric(6, 5)));
        if !w.menu.rename_focus {
            te.request_focus();
            w.menu.rename_focus = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        } else if te.lost_focus() {
            commit = true;
        }
    }
    if cancel {
        w.rename = None;
    } else if commit {
        let n = w.rename.take().unwrap_or_default();
        w.rename_to(n, sh.now);
    }
}

/// Menünamen als flache Textknöpfe (breite Fenster).
fn menus(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let vis: Vec<(&'static str, &'static [M])> = cmd::MENUS.iter().filter(|(_, items)| visible(w, items, false)).map(|(t, i)| (*t, *i)).collect();
    let pad = 10.0;
    let total: f32 = vis.iter().map(|(t, _)| measure(ui, t, fs::BODY) + 2.0 * pad + 4.0).sum::<f32>() + 4.0;
    let style = move |s: &mut egui::Style| {
        egui::containers::menu::menu_style(s);
        s.spacing.button_padding = Vec2::new(pad, 4.0);
        s.spacing.interact_size.y = 32.0;
        s.spacing.item_spacing.x = 4.0;
        let r = CornerRadius::same(style::btn_r());
        s.visuals.widgets.hovered.weak_bg_fill = c(p.hover);
        s.visuals.widgets.hovered.corner_radius = r;
        s.visuals.widgets.open.weak_bg_fill = c(p.active);
        s.visuals.widgets.open.corner_radius = r;
        s.visuals.widgets.active.weak_bg_fill = c(p.press);
        s.visuals.widgets.active.corner_radius = r;
        s.visuals.widgets.inactive.corner_radius = r;
    };
    let mut tabs = Vec::new();
    ui.allocate_ui(Vec2::new(total, 40.0), |ui| {
        egui::containers::menu::MenuBar::new().style(style).ui(ui, |ui| {
            for (t, items) in &vis {
                let r = ui.menu_button(egui::RichText::new(*t).size(fs::BODY).color(c(p.text)), |ui| {
                    tree(w, ui, sh, items);
                    custom_subs(w, ui, sh, t);
                });
                tabs.push((*t, r.response.rect));
            }
        });
    });
    w.menu.tabs = tabs;
}

/// Schmal: ein Knopf „Menü“ mit drei Strichen; öffnet ein rollbares Blatt mit aufklappbaren Menünamen.
fn menu_button_narrow(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(34.0 + measure(ui, "Menü", fs::BODY) + 8.0, 34.0), Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect.shrink(1.0), CornerRadius::same(style::btn_r()), c(p.hover));
    }
    paint_burger(ui.painter(), Rect::from_min_size(rect.min, Vec2::splat(34.0)), c(p.text));
    ui.painter().text(Pos2::new(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, "Menü", FontId::proportional(fs::BODY), c(p.text));
    let resp = resp.on_hover_text("Menü öffnen");
    let max_h = (ui.ctx().content_rect().height() - 90.0).max(200.0);
    let width = (ui.ctx().content_rect().width() - 16.0).min(380.0);
    egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).align(egui::RectAlign::BOTTOM_START).width(width).show(|ui| {
        ui.set_width(width - 16.0);
        egui::ScrollArea::vertical().max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            for (t, items) in cmd::MENUS {
                if !visible(w, items, false) {
                    continue;
                }
                let open = w.menu.acc == Some(*t);
                let r = {
                    let nar = true;
                    row(ui, nar, Row { open: Some(open), bold: true, ..Row::new(t) })
                };
                if r.clicked() {
                    w.menu.acc = if open { None } else { Some(*t) };
                }
                if open {
                    ui.indent(("w-acc", *t), |ui| {
                        walk(w, ui, sh, items, false, &mut Seps::default());
                        custom_subs(w, ui, sh, t);
                    });
                }
            }
        });
    });
}

/// Leiste der Druckvorschau.
fn preview_bar(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, nar: bool) {
    let ctx = ui.ctx().clone();
    let p = pal();
    ui.add_space(sp::S);
    if !nar {
        ui.label(egui::RichText::new("Druckvorschau").size(fs::SECTION).strong().color(c(p.text)));
        ui.add_space(sp::M);
    }
    let go = |w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared, cmd: Cmd, nar: bool| {
        let Some(i) = cmd::info(cmd) else { return };
        if exec::locked(cmd) {
            return;
        }
        let r = if nar { icon_button(ui, i.icon, i.label, false, true) } else { text_button(ui, i.icon, i.label, false) };
        if r.clicked() {
            w.run(cmd, sh, &ctx);
        }
    };
    go(w, ui, sh, Cmd::Print, nar);
    go(w, ui, sh, Cmd::ExportPdf, nar);
    ui.add_space(sp::S);
    for (n, tip) in [(0, "Eine Seite"), (1, "Mehrere Seiten nebeneinander"), (2, "Buchansicht")] {
        let ic = cmd::info(Cmd::PageView(n)).map(|i| i.icon).unwrap_or(Icon::None);
        if icon_button(ui, ic, tip, w.view.page_view == n, true).clicked() {
            w.run(Cmd::PageView(n), sh, &ctx);
        }
    }
    ui.add_space(sp::S);
    // Seiten blättern: erste, vorherige, Seitenfeld, nächste, letzte
    let total = w.lay().pages.len().max(1);
    let at = w.canvas.top_page.min(total - 1) + 1;
    for (cmd, label, tip) in [(Cmd::FirstPage, "Erste", "Erste Seite"), (Cmd::PrevPage, "Zurück", "Vorherige Seite")] {
        if style::plain_btn(ui, label, 28.0).on_hover_text(tip).clicked() {
            w.run(cmd, sh, &ctx);
        }
    }
    {
        let field_id = ui.scope_id().with("w-prev-page");
        let editing = ui.memory(|m| m.has_focus(field_id));
        if !editing {
            w.cu.page_text = at.to_string();
        }
        let r = ui.add(egui::TextEdit::singleline(&mut w.cu.page_text).id(field_id).desired_width(36.0).align(Align2::CENTER_CENTER));
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Ok(n) = w.cu.page_text.trim().parse::<usize>() {
                w.goto_page = Some(n.clamp(1, total) - 1);
            }
        }
        r.on_hover_text("Seitenzahl eingeben und Eingabetaste drücken");
        ui.label(egui::RichText::new(format!("von {total}")).size(fs::SMALL).color(c(p.dim)));
    }
    for (cmd, label, tip) in [(Cmd::NextPage, "Weiter", "Nächste Seite"), (Cmd::LastPage, "Letzte", "Letzte Seite")] {
        if style::plain_btn(ui, label, 28.0).on_hover_text(tip).clicked() {
            w.run(cmd, sh, &ctx);
        }
    }
    ui.add_space(sp::S);
    if icon_button(ui, Icon::ZoomOut, "Verkleinern", false, true).clicked() {
        w.run(Cmd::ZoomOut, sh, &ctx);
    }
    ui.label(egui::RichText::new(format!("{} %", (w.view.zoom * 100.0).round() as i32)).size(fs::SMALL).color(c(p.dim)));
    if icon_button(ui, Icon::ZoomIn, "Vergrößern", false, true).clicked() {
        w.run(Cmd::ZoomIn, sh, &ctx);
    }
    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
        if text_button(ui, Icon::Close, if nar { "Schließen" } else { "Vorschau schließen" }, true).clicked() {
            w.run(Cmd::PrintPreview, sh, &ctx);
        }
        if icon_button(ui, Icon::FullScreen, "Vollbild", w.view.fullscreen, true).clicked() {
            w.run(Cmd::FullScreen, sh, &ctx);
        }
    });
}

// ---------------------------------------------------------------- Kontextmenü

static ST_PARA: &[M] = &[M::C(Cmd::ParaStyle("Textkörper")), M::C(Cmd::ParaStyle("Überschrift 1")), M::C(Cmd::ParaStyle("Überschrift 2")), M::C(Cmd::ParaStyle("Überschrift 3")), M::Sep, M::C(Cmd::EditStyle), M::C(Cmd::NewStyle)];
static CLIP: &[M] = &[M::C(Cmd::Cut), M::C(Cmd::Copy), M::C(Cmd::Paste), M::Sub("Inhalte einfügen", &[M::C(Cmd::PastePlain), M::C(Cmd::PasteSpecial)])];
static TEXT: &[M] = &[M::C(Cmd::CharDialog), M::C(Cmd::ParaDialog), M::C(Cmd::BulletsDialog), M::Sub("Vorlage", ST_PARA), M::C(Cmd::ClearFormat)];
static REVIEW: &[M] = &[M::C(Cmd::Comment), M::C(Cmd::Footnote)];
static LISTS: &[M] = &[M::C(Cmd::ListPromote), M::C(Cmd::ListDemote), M::C(Cmd::ListRestart)];
static THINGS: &[M] = &[M::C(Cmd::EditField), M::C(Cmd::EditNote), M::C(Cmd::EditIndexMark), M::C(Cmd::UpdateIndex)];
static CHANGES: &[M] = &[M::C(Cmd::TrackAccept), M::C(Cmd::TrackReject)];
static COMMENT: &[M] = &[M::C(Cmd::CommentEdit), M::C(Cmd::CommentReply), M::C(Cmd::CommentDone), M::C(Cmd::CommentDelete)];
static TABLE_SUBS: &[M] = &[
    M::Sub("Einfügen", &[M::C(Cmd::RowAbove), M::C(Cmd::RowBelow), M::Sep, M::C(Cmd::ColBefore), M::C(Cmd::ColAfter)]),
    M::Sub("Löschen", &[M::C(Cmd::DelRows), M::C(Cmd::DelCols), M::C(Cmd::DelTable)]),
    M::Sub("Auswählen", &[M::C(Cmd::SelCell), M::C(Cmd::SelRow), M::C(Cmd::SelCol), M::C(Cmd::SelTable)]),
    M::Sub("Größe", &[M::C(Cmd::RowHeight), M::C(Cmd::RowOptimal), M::C(Cmd::RowsDistribute), M::Sep, M::C(Cmd::ColWidth), M::C(Cmd::ColOptimal), M::C(Cmd::ColsDistribute)]),
];
static TABLE_CMDS: &[M] = &[M::C(Cmd::MergeCells), M::C(Cmd::SplitCells), M::Sep, M::C(Cmd::TableProps), M::C(Cmd::TableCaption)];
static IMG_MODES: &[M] = &[M::C(Cmd::ImageModeSet(ImageMode::Standard)), M::C(Cmd::ImageModeSet(ImageMode::Gray)), M::C(Cmd::ImageModeSet(ImageMode::BlackWhite)), M::C(Cmd::ImageModeSet(ImageMode::Watermark))];
static IMG_FILTERS: &[M] = &[
    M::C(Cmd::ImageFilterToggle(ImageFilter::Invert)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Blur)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Sharpen)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Denoise)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Mosaic)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Relief)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::PopArt)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Aging)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Woodcut)),
    M::C(Cmd::ImageFilterToggle(ImageFilter::Poster)),
    M::Sep,
    M::C(Cmd::ImageFxReset),
];
static OBJ_PROPS_IMG: &[M] = &[M::C(Cmd::ImageProps), M::C(Cmd::Crop), M::C(Cmd::ReplaceImage), M::C(Cmd::SaveImage), M::C(Cmd::ImageCompress), M::Sub("Bildmodus", IMG_MODES), M::Sub("Bildfilter", IMG_FILTERS)];
static OBJ_PROPS_FRAME: &[M] = &[M::C(Cmd::FrameProps)];
static OBJ_SUBS: &[M] = &[
    M::Sub("Verankerung", &[M::C(Cmd::AnchorTo(Anchor::Page)), M::C(Cmd::AnchorTo(Anchor::Para)), M::C(Cmd::AnchorTo(Anchor::Char)), M::C(Cmd::AnchorTo(Anchor::AsChar)), M::C(Cmd::AnchorTo(Anchor::Frame))]),
    M::Sub("Umlauf", &[M::C(Cmd::WrapTo(Wrap::None)), M::C(Cmd::WrapTo(Wrap::Parallel)), M::C(Cmd::WrapTo(Wrap::Optimal)), M::C(Cmd::WrapTo(Wrap::Before)), M::C(Cmd::WrapTo(Wrap::After)), M::C(Cmd::WrapTo(Wrap::Through)), M::C(Cmd::WrapBehind)]),
    M::Sub("Anordnen", &[M::C(Cmd::ZFront), M::C(Cmd::ZForward), M::C(Cmd::ZBackward), M::C(Cmd::ZBack)]),
    M::Sub("Drehen und Spiegeln", &[M::C(Cmd::RotateLeft), M::C(Cmd::RotateRight), M::C(Cmd::FlipH), M::C(Cmd::FlipV)]),
    M::Sub("Ausrichten", &[M::C(Cmd::ObjAlign(0)), M::C(Cmd::ObjAlign(1)), M::C(Cmd::ObjAlign(2)), M::C(Cmd::ObjAlign(3)), M::C(Cmd::ObjAlign(4)), M::C(Cmd::ObjAlign(5)), M::Sep, M::C(Cmd::ObjDistribute(0)), M::C(Cmd::ObjDistribute(1))]),
    M::Sub("Gruppe", &[M::C(Cmd::ObjGroup), M::C(Cmd::ObjUngroup), M::C(Cmd::ObjGroupEnter), M::C(Cmd::ObjGroupLeave)]),
];
static OBJ_CMDS: &[M] = &[M::C(Cmd::Caption), M::C(Cmd::FrameName), M::C(Cmd::EditObject)];

/// Falsch geschriebenes Wort unter der Schreibmarke: (Anfang, Ende, Wort).
fn misspelled_at(w: &Writer) -> Option<(owndraw_core::ownwrite::Pos, owndraw_core::ownwrite::Pos, String)> {
    if !w.view.auto_spell || w.read_only() || w.sel_frame().is_some() || w.cells.is_some() {
        return None;
    }
    let (a, b) = nav::word_at(&w.d, w.cur);
    if a.s != b.s || a.b != b.b || a.o >= b.o {
        return None;
    }
    let t = edit::text_of(&w.d, a, b);
    let word = t.trim().to_string();
    let sc = lang::Scope::from_tag(&lang::doc::tag_at(&w.d, a));
    if word.is_empty() || !word.chars().next().is_some_and(|c| c.is_alphabetic()) || lang::is_correct_in(&word, sc) {
        return None;
    }
    Some((a, b, word))
}

/// Grammatikhinweis unter der Schreibmarke: (Absatzanfang, Absatztext, Hinweis).
fn grammar_at(w: &Writer) -> Option<(owndraw_core::ownwrite::Pos, String, owndraw_core::ownwrite::grammar::Issue)> {
    if !w.view.auto_spell || w.read_only() || w.sel_frame().is_some() || w.cells.is_some() {
        return None;
    }
    let p0 = owndraw_core::ownwrite::Pos::new(w.cur.s, w.cur.b, 0);
    let text = w.d.para(p0)?.text();
    let spans = lang::doc::para_scopes(&w.d, p0);
    let first = text.chars().position(|c| c.is_alphabetic()).unwrap_or(0);
    let lang::Scope::Lang(l) = lang::doc::scope_in(&spans, first) else { return None };
    let o = w.cur.o;
    let issue = owndraw_core::ownwrite::grammar::check(&text, l).into_iter().find(|i| o >= i.start && o <= i.end.max(i.start + 1))?;
    Some((p0, text, issue))
}

/// Inhalt des Kontextmenüs der Dokumentansicht (Rechtsklick, langes Drücken).
pub fn context(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    w.cu.in_ctx = true;
    context_inner(w, ui, sh);
    custom_subs(w, ui, sh, "");
    w.cu.in_ctx = false;
}

fn context_inner(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let nar = narrow(ui.ctx());
    let mut st = Seps::default();
    let ctx = ui.ctx().clone();
    // Rechtschreibung
    if let Some((a, b, word)) = misspelled_at(w) {
        let sc = lang::Scope::from_tag(&lang::doc::tag_at(&w.d, a));
        let sugg = lang::suggest_in(&word, 5, sc);
        let width = sugg.iter().map(|s| 38.0 + measure(ui, s, fs::BODY) + 20.0).fold(260.0_f32, f32::max).min(ctx.content_rect().width() - 24.0);
        ui.set_width(width);
        for s in &sugg {
            st.pre(ui);
            if row(ui, nar, Row { bold: true, ..Row::new(s) }).clicked() {
                ui.close();
                w.select(a, b);
                w.type_text(s, sh.now);
            }
        }
        st.pre(ui);
        if row(ui, nar, Row::new("Zum Wörterbuch hinzufügen")).clicked() {
            ui.close();
            lang::add_user_word(&word);
            w.relayout();
        }
        if shown(w, Cmd::Spelling, true) {
            st.pre(ui);
            item(w, ui, sh, Cmd::Spelling);
        }
        st.pend = true;
    }
    // Grammatik: Hinweis an der Schreibmarke mit Vorschlag, „Regel ignorieren“ und „Erklärung“
    if let Some((a, text, issue)) = grammar_at(w) {
        st.pre(ui);
        ui.set_width(ui.available_width().max(280.0));
        ui.label(egui::RichText::new(&issue.msg).size(fs::SMALL).color(c(pal().dim)));
        if let (Some(f), Some(sug)) = (issue.fix.clone(), issue.suggestion(&text)) {
            if row(ui, nar, Row { bold: true, ..Row::new(&sug) }).clicked() {
                ui.close();
                let now = sh.now;
                w.apply(now, |d| {
                    let (p0, p1) = (owndraw_core::ownwrite::Pos::new(a.s, a.b, f.start), owndraw_core::ownwrite::Pos::new(a.s, a.b, f.end));
                    let at = d.para(p0).map(|p| p.attr_at(p0.o)).unwrap_or_default();
                    let p = owndraw_core::ownwrite::edit::delete(d, p0, p1);
                    if !f.text.is_empty() {
                        owndraw_core::ownwrite::edit::insert_text(d, p, &f.text, &at);
                    }
                });
            }
        }
        if row(ui, nar, Row::new("Regel ignorieren")).clicked() {
            ui.close();
            owndraw_core::ownwrite::grammar::set_rule_enabled(issue.rule, false);
            dialogs::tools::save_spell_settings(sh);
            w.relayout();
        }
        if row(ui, nar, Row::new("Erklärung")).clicked() {
            ui.close();
            w.dlg = Some(Box::new(dialogs::tools::GrammarInfoDlg { rule: issue.rule }));
        }
        st.pend = true;
    }
    // Synonyme zum Wort unter der Schreibmarke
    if let Some((a, b, word, entry)) = dialogs::tools::synonyms_at(w).filter(|_| !w.read_only() && w.sel_frame().is_none() && w.cells.is_none()) {
        st.pre(ui);
        ui.menu_button("Synonyme", |ui| {
            let mut shown_n = 0;
            for g in &entry.groups {
                for syn in g.words.iter().take(4) {
                    if shown_n >= 10 {
                        break;
                    }
                    shown_n += 1;
                    if row(ui, nar, Row::new(syn)).clicked() {
                        ui.close();
                        w.select(a, b);
                        let text = owndraw_core::ownwrite::thes::fit_case(&word, syn);
                        let ac = std::mem::replace(&mut w.view.auto_correct, false);
                        w.type_text(&text, sh.now);
                        w.view.auto_correct = ac;
                    }
                }
            }
            if row(ui, nar, Row::new("Thesaurus…")).clicked() {
                ui.close();
                let ctx = ui.ctx().clone();
                w.run(Cmd::Thesaurus, sh, &ctx);
            }
        });
        st.pend = true;
    }
    // Zwischenablage: immer da, nicht mögliche grau
    walk(w, ui, sh, CLIP, false, &mut st);
    st.pend = true;
    if w.sel_frame().is_some() {
        walk(w, ui, sh, if w.sel_image().is_some() { OBJ_PROPS_IMG } else { OBJ_PROPS_FRAME }, true, &mut st);
        st.pend = true;
        walk(w, ui, sh, OBJ_SUBS, true, &mut st);
        st.pend = true;
        walk(w, ui, sh, OBJ_CMDS, true, &mut st);
        return;
    }
    // Kopf- und Fußzeile: bearbeiten, löschen, Seitenvorlage, Seitennummer
    if let Some(footer) = match w.d.owner(w.cur.s) {
        owndraw_core::ownwrite::Owner::Header(_) => Some(false),
        owndraw_core::ownwrite::Owner::Footer(_) => Some(true),
        _ => None,
    } {
        let del = if footer { Cmd::HfDelete(true) } else { Cmd::HfDelete(false) };
        walk(w, ui, sh, &[M::C(del), M::C(Cmd::PageDialog), M::C(Cmd::PageNumbers)], true, &mut st);
        st.pend = true;
    }
    walk(w, ui, sh, TEXT, true, &mut st);
    st.pend = true;
    // Hyperlink: bearbeiten/entfernen oder neu
    if exec::enabled(w, Cmd::EditLink) {
        walk(w, ui, sh, &[M::C(Cmd::EditLink), M::C(Cmd::RemoveLink)], true, &mut st);
    } else {
        walk(w, ui, sh, &[M::C(Cmd::Link)], true, &mut st);
    }
    walk(w, ui, sh, REVIEW, true, &mut st);
    st.pend = true;
    if w.fmt().list.is_some() {
        walk(w, ui, sh, LISTS, true, &mut st);
        st.pend = true;
    }
    walk(w, ui, sh, THINGS, true, &mut st);
    st.pend = true;
    if track::change_at(&w.d, w.cur).is_some() {
        walk(w, ui, sh, CHANGES, true, &mut st);
        st.pend = true;
    }
    if w.cur_comment().is_some() {
        walk(w, ui, sh, COMMENT, true, &mut st);
        st.pend = true;
    }
    if w.table_ctx().is_some() {
        walk(w, ui, sh, TABLE_SUBS, true, &mut st);
        st.pend = true;
        walk(w, ui, sh, TABLE_CMDS, true, &mut st);
    }
}

// ---------------------------------------------------------------- Befehlssuche

/// Zeichen für die Suche vereinfachen: klein, ohne Akzente und Umlaut-Punkte.
fn fold(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars().flat_map(char::to_lowercase) {
        match ch {
            'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' => o.push('a'),
            'ö' | 'ó' | 'ò' | 'ô' | 'õ' => o.push('o'),
            'ü' | 'ú' | 'ù' | 'û' => o.push('u'),
            'é' | 'è' | 'ê' | 'ë' => o.push('e'),
            'í' | 'ì' | 'î' | 'ï' => o.push('i'),
            'ç' => o.push('c'),
            'ñ' => o.push('n'),
            'ß' => o.push_str("ss"),
            _ => o.push(ch),
        }
    }
    o
}

/// Trennzeichen im Menüpfad.
const PATH_SEP: &str = " › ";

fn collect_paths(prefix: &str, items: &[M], out: &mut Vec<(Cmd, String)>) {
    for m in items {
        match m {
            M::C(c) => {
                if !out.iter().any(|(x, _)| x == c) {
                    out.push((*c, prefix.to_string()));
                }
            }
            M::Sub(t, s) => collect_paths(&format!("{prefix}{PATH_SEP}{t}"), s, out),
            M::Sep => {}
        }
    }
}

/// Tabelle Befehl → Menüpfad („Format › Text“), einmal aus `MENUS` gebaut.
fn paths() -> &'static [(Cmd, String)] {
    static P: OnceLock<Vec<(Cmd, String)>> = OnceLock::new();
    P.get_or_init(|| {
        let mut v = Vec::new();
        for (t, items) in cmd::MENUS {
            collect_paths(t, items, &mut v);
        }
        v
    })
}

fn path_of(c: Cmd) -> &'static str {
    paths().iter().find(|(x, _)| *x == c).map(|(_, p)| p.as_str()).unwrap_or("")
}

/// Suchbarer Eintrag.
struct Hay {
    cmd: Cmd,
    label: String,
    name: String,
    all: String,
}

fn hays() -> &'static [Hay] {
    static H: OnceLock<Vec<Hay>> = OnceLock::new();
    H.get_or_init(|| {
        CMDS.iter()
            .map(|i| Hay { cmd: i.cmd, label: fold(i.label), name: fold(i.name), all: fold(&format!("{} {} {} {}", i.label, i.name, i.find, path_of(i.cmd))) })
            .collect()
    })
}

/// Treffer für einen Suchtext, beste zuerst (Anfangstreffer im Namen vor Wortanfang vor Teiltreffer). Gesperrte fehlen.
fn search(q: &str) -> Vec<Cmd> {
    let q = fold(q);
    let q = q.trim();
    let toks: Vec<&str> = q.split_whitespace().collect();
    if toks.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u8, Cmd)> = hays()
        .iter()
        .filter(|h| !exec::locked(h.cmd) && toks.iter().all(|t| h.all.contains(t)))
        .map(|h| {
            let starts = |s: &str| s.starts_with(q);
            let word_start = |s: &str| s.split(|c: char| !c.is_alphanumeric()).any(|wd| wd.starts_with(toks[0]));
            let score = if starts(&h.name) || starts(&h.label) { 0 } else if word_start(&h.name) || word_start(&h.label) { 1 } else if h.name.contains(toks[0]) || h.label.contains(toks[0]) { 2 } else { 3 };
            (score, h.cmd)
        })
        .collect();
    hits.sort_by_key(|(s, _)| *s);
    hits.into_iter().map(|(_, c)| c).collect()
}

/// Häufige Befehle für die leere Suche.
const COMMON: &[Cmd] = &[Cmd::Save, Cmd::Print, Cmd::ExportPdf, Cmd::Find, Cmd::Replace, Cmd::Table, Cmd::Image, Cmd::PageBreak, Cmd::Link, Cmd::CharDialog, Cmd::ParaDialog, Cmd::PageDialog, Cmd::Spelling, Cmd::WordCount, Cmd::Header, Cmd::PageNumbers, Cmd::FullScreen, Cmd::Help];

/// Zeilen der Befehlssuche: (Befehl, Gruppenüberschrift).
fn entries(w: &Writer, q: &str) -> Vec<(Cmd, &'static str)> {
    if !q.trim().is_empty() {
        return search(q).into_iter().map(|c| (c, "")).collect();
    }
    let mut v: Vec<(Cmd, &'static str)> = w.menu.recent.iter().filter(|c| !exec::locked(**c)).map(|c| (*c, "Zuletzt benutzt")).collect();
    for c in COMMON {
        if !exec::locked(*c) && !v.iter().any(|(x, _)| x == c) {
            v.push((*c, "Häufig gebraucht"));
        }
    }
    v
}

/// Befehlssuche (wenn `w.palette` gesetzt ist).
pub fn palette(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
    let Some(mut q) = w.palette.clone() else { return };
    let p = pal();
    let nar = narrow(ctx);
    let list = entries(w, &q);
    if q != w.menu.pal_q {
        w.menu.pal_q = q.clone();
        w.menu.pal_sel = 0;
        w.menu.pal_scroll = true;
    }
    let mut sel = w.menu.pal_sel.min(list.len().saturating_sub(1));
    // Pfeiltasten und Enter vor dem Textfeld abfangen
    let (down, up, enter, esc) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::Enter), i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)));
    if down && !list.is_empty() {
        sel = (sel + 1).min(list.len() - 1);
        w.menu.pal_scroll = true;
    }
    if up {
        sel = sel.saturating_sub(1);
        w.menu.pal_scroll = true;
    }
    let row_h = if nar { 44.0 } else { 34.0 };
    let width = (ctx.content_rect().width() - 24.0).min(560.0);
    let mut run: Option<Cmd> = None;
    let mut close = esc;
    let id = egui::Id::unique("w-palette");
    let area = egui::Modal::default_area(id).anchor(Align2::CENTER_TOP, Vec2::new(0.0, if nar { 24.0 } else { 80.0 }));
    let frame = style::card().inner_margin(Margin::same(sp::M as i8));
    let scroll = std::mem::take(&mut w.menu.pal_scroll);
    let m = egui::Modal::new(id).area(area).frame(frame).show(ctx, |ui| {
        ui.set_width(width);
        let te = ui.add(egui::TextEdit::singleline(&mut q).hint_text("Befehl suchen, z. B. „fett“ oder „pdf“").desired_width(f32::INFINITY).font(FontId::proportional(fs::SECTION)).margin(Margin::symmetric(8, 8)));
        te.request_focus();
        ui.add_space(sp::S);
        egui::ScrollArea::vertical().max_height(row_h * 12.0).auto_shrink([false, true]).show(ui, |ui| {
            let mut last = "";
            for (i, (c, group)) in list.iter().enumerate() {
                if *group != last {
                    last = group;
                    ui.add_space(if i == 0 { 0.0 } else { sp::XS });
                    ui.label(egui::RichText::new(*group).size(fs::CAPTION).color(c_dim()));
                }
                let Some(info) = cmd::info(*c) else { continue };
                let en = exec::enabled(w, *c);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                let on = i == sel;
                if on || resp.hovered() {
                    ui.painter().rect_filled(rect, CornerRadius::same(style::btn_r().min(8)), rgb(if on { p.active } else { p.hover }));
                }
                let col = if en { rgb(p.text) } else { rgb(p.disabled) };
                let ir = Rect::from_center_size(Pos2::new(rect.left() + 20.0, rect.center().y), Vec2::splat(18.0));
                icons::paint(ui.painter(), ir, info.icon, if en { rgb(p.dim) } else { rgb(p.disabled) });
                let mut right = rect.right() - 12.0;
                let dim = if en { rgb(p.dim) } else { rgb(p.disabled) };
                if !cmd::keys_of(info).is_empty() {
                    let g = ui.painter().layout_no_wrap(cmd::keys_of(info).to_string(), FontId::proportional(fs::CAPTION), dim);
                    right -= g.size().x;
                    ui.painter().galley(Pos2::new(right, rect.center().y - g.size().y / 2.0), g, dim);
                    right -= 12.0;
                }
                let g = ui.painter().layout_no_wrap(info.label.to_string(), FontId::proportional(fs::BODY), col);
                let tx = rect.left() + 40.0;
                let tw = g.size().x;
                ui.painter().galley(Pos2::new(tx, rect.center().y - g.size().y / 2.0), g, col);
                let path = path_of(*c);
                if !path.is_empty() && !nar {
                    let clip = Rect::from_min_max(Pos2::new(tx + tw + 10.0, rect.top()), Pos2::new(right, rect.bottom()));
                    if clip.width() > 20.0 {
                        let pt = ui.painter().with_clip_rect(clip);
                        pt.text(Pos2::new(clip.left(), rect.center().y), Align2::LEFT_CENTER, path, FontId::proportional(fs::CAPTION), dim);
                    }
                }
                if resp.clicked() && en {
                    run = Some(*c);
                }
                if on && scroll {
                    resp.scroll_to_me(None);
                }
            }
            if list.is_empty() {
                ui.add_space(sp::S);
                ui.label(style::hint("Nichts gefunden. Versuche ein anderes Wort."));
            }
        });
    });
    if m.backdrop_response.clicked() {
        close = true;
    }
    if enter {
        if let Some((c, _)) = list.get(sel) {
            if exec::enabled(w, *c) {
                run = Some(*c);
            }
        }
    }
    w.menu.pal_sel = sel;
    if let Some(c) = run {
        w.palette = None;
        w.menu.remember(c);
        w.run(c, sh, ctx);
    } else if close {
        w.palette = None;
    } else {
        w.palette = Some(q);
    }
}

fn rgb(argb: u32) -> Color32 {
    c(argb)
}

fn c_dim() -> Color32 {
    c(pal().dim)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk_all(items: &[M], out: &mut Vec<Cmd>) {
        for m in items {
            match m {
                M::C(c) => out.push(*c),
                M::Sub(_, s) => walk_all(s, out),
                M::Sep => {}
            }
        }
    }

    #[test]
    fn pfad_fuer_jeden_menuebefehl() {
        let mut all = Vec::new();
        for (_, items) in cmd::MENUS {
            walk_all(items, &mut all);
        }
        for c in all {
            assert!(!path_of(c).is_empty(), "Menüpfad fehlt: {c:?}");
        }
        assert_eq!(path_of(Cmd::Bold), "Format › Text");
    }

    #[test]
    fn suche_findet_befehle() {
        assert!(search("fett").contains(&Cmd::Bold));
        let pdf = search("pdf");
        assert!(pdf.iter().take(3).any(|c| *c == Cmd::ExportPdf), "{pdf:?}");
        assert!(search("schliessen").contains(&Cmd::Close));
        assert!(search("fuss").contains(&Cmd::Footnote));
        assert!(search("fett kursiv").is_empty());
        assert!(search("   ").is_empty());
        assert_eq!(search("Druckvorschau").first(), Some(&Cmd::PrintPreview));
    }

    #[test]
    fn fold_vereinfacht() {
        assert_eq!(fold("Größe Änderung é"), "grosse anderung e");
    }

    /// Rendert die Oberfläche in PNG-Dateien (Sichtprüfung): `cargo test -p owndraw --lib ui::ownwrite::menubar -- --ignored`.
    #[test]
    #[ignore]
    fn menue_bild() {
        use crate::app::App;
        use crate::settings::{Settings, Theme};
        use crate::softraster::SoftPainter;
        let dir = "/tmp/claude-0/-home-user/7e8828ad-9ff2-59f6-bd97-0d80db1aae9b/scratchpad";
        let base = tempfile::tempdir().unwrap();
        for (name, dark, width) in [("menubar", false, 1280.0_f32), ("menubar_dunkel", true, 1280.0), ("menubar_schmal", false, 420.0)] {
            let mut settings = Settings::default();
            settings.theme = if dark { Theme::Dark } else { Theme::Light };
            let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(base.path().to_path_buf())), settings, None);
            let mut w = Writer::open(super::super::demo::sample(true), None);
            let ctx = egui::Context::default();
            let size = Vec2::new(width, 620.0);
            let mut sp = SoftPainter::new();
            let mut t = 0.0;
            let mut frame = |sp: &mut SoftPainter, w: &mut Writer, app: &mut App, ev: Vec<egui::Event>| {
                t += 0.05;
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(t), focused: true, events: ev, ..Default::default() };
                let out = ctx.run_ui(raw, |ui| {
                    crate::style::apply(ui.ctx(), &app.sh.settings);
                    app.sh.now = t;
                    w.ui(ui, &mut app.sh);
                });
                let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
                let mut d = out.textures_delta;
                let bg = if dark { Color32::from_rgb(20, 20, 24) } else { Color32::from_rgb(240, 240, 244) };
                sp.paint(size.x as usize, size.y as usize, bg, &prims, 1.0, &mut d);
            };
            let save = |sp: &SoftPainter, file: &str| {
                let flat: Vec<u8> = sp.pixels().iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
                image::RgbaImage::from_raw(size.x as u32, size.y as u32, flat).unwrap().save(format!("{dir}/{file}.png")).unwrap();
            };
            for _ in 0..4 {
                frame(&mut sp, &mut w, &mut app, vec![]);
            }
            let click = |p: Pos2| -> Vec<Vec<egui::Event>> {
                vec![vec![egui::Event::PointerMoved(p)], vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }], vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }]]
            };
            if width > 700.0 {
                let r = w.menu.tabs.iter().find(|(t, _)| *t == "Format").map(|(_, r)| *r).expect("Menü Format");
                for ev in click(r.center()) {
                    frame(&mut sp, &mut w, &mut app, ev);
                }
                for _ in 0..3 {
                    frame(&mut sp, &mut w, &mut app, vec![]);
                }
                // Untermenü „Text“ per Maus darüber
                let q = Pos2::new(r.left() + 70.0, r.bottom() + 24.0);
                frame(&mut sp, &mut w, &mut app, vec![egui::Event::PointerMoved(q)]);
                for _ in 0..4 {
                    frame(&mut sp, &mut w, &mut app, vec![egui::Event::PointerMoved(q + Vec2::new(1.0, 0.0))]);
                }
                save(&sp, name);
            } else {
                // schmal: Menü öffnen
                for ev in click(Pos2::new(60.0, 20.0)) {
                    frame(&mut sp, &mut w, &mut app, ev);
                }
                for _ in 0..3 {
                    frame(&mut sp, &mut w, &mut app, vec![]);
                }
                for ev in click(Pos2::new(60.0, 62.0 + 40.0)) {
                    frame(&mut sp, &mut w, &mut app, ev);
                }
                for _ in 0..3 {
                    frame(&mut sp, &mut w, &mut app, vec![]);
                }
                save(&sp, name);
            }
            if width > 700.0 {
                // Befehlssuche
                let mut app2 = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(base.path().to_path_buf())), { let mut s = Settings::default(); s.theme = if dark { Theme::Dark } else { Theme::Light }; s }, None);
                let mut w2 = Writer::open(super::super::demo::sample(true), None);
                w2.palette = Some("ta".into());
                w2.menu.remember(Cmd::Bold);
                for _ in 0..5 {
                    frame(&mut sp, &mut w2, &mut app2, vec![]);
                }
                save(&sp, &format!("{name}_suche"));
                w2.palette = Some(String::new());
                for _ in 0..5 {
                    frame(&mut sp, &mut w2, &mut app2, vec![]);
                }
                save(&sp, &format!("{name}_suche_leer"));
                // Vorschau
                w2.palette = None;
                w2.view.preview = true;
                w2.doc.meta.read_only = false;
                for _ in 0..4 {
                    frame(&mut sp, &mut w2, &mut app2, vec![]);
                }
                save(&sp, &format!("{name}_vorschau"));
                // Schutz
                w2.view.preview = false;
                w2.view.read_only = true;
                for _ in 0..4 {
                    frame(&mut sp, &mut w2, &mut app2, vec![]);
                }
                save(&sp, &format!("{name}_lesen"));
            }
        }
    }
}
