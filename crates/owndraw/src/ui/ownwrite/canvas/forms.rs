//! Formularfelder im Blatt bedienen: Klick auf ein Steuerelement öffnet je nach Art Eingabe, Liste oder Kalender;
//! Schaltflächen führen ihre Aktion aus. Im Entwurfsmodus wählt der Klick das Steuerelement, Doppelklick öffnet die
//! Eigenschaften.

use super::super::files::Pick;
use super::super::{cmd::Cmd, dialogs, exec, CtlEdit, Edit, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::FileKind;
use crate::style::{c, pal};
use egui::{pos2, vec2, Pos2, Rect};
use owndraw_core::ownwrite::forms;
use owndraw_core::ownwrite::numfmt;
use owndraw_core::ownwrite::{BtnAction, Control, ControlKind, Inline, Pos};

/// Steuerelement an `pos` (Kopie).
fn control_at(w: &Writer, pos: Pos) -> Option<Control> {
    match w.d.para(pos).and_then(|p| p.inline_at(pos.o)) {
        Some(Inline::Control(c)) => Some(c.clone()),
        _ => None,
    }
}

/// Schreibt den Wert des Steuerelements (ein Rückgängig-Schritt).
pub fn set_value(w: &mut Writer, pos: Pos, value: String, now: f64) {
    w.begin(Edit::Other, now);
    forms::edit_control(&mut w.d, pos, |c| c.value = value);
    w.changed(now);
}

/// Anzeigefläche des Steuerelements auf dem Bildschirm.
fn screen_rect(w: &mut Writer, pos: Pos) -> Option<Rect> {
    w.relayout();
    let (pg, r) = w.layout().control_box(pos)?;
    let page = w.geo.pages.get(pg)?;
    let k = w.geo.k;
    Some(Rect::from_min_size(pos2(page.min.x + r.x * k, page.min.y + r.y * k), vec2(r.w * k, r.h * k)))
}

/// Seriennummer von heute.
fn today() -> f64 {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    (secs / 86_400) as f64 + 25_569.0
}

/// Klick auf ein Steuerelement. `true` = der Klick gehörte dem Steuerelement.
pub fn click(w: &mut Writer, sh: &mut Shared, p: Pos2, count: u8, ctx: &egui::Context) -> bool {
    if w.geo.pages.is_empty() {
        return false;
    }
    let (pg, x, y) = w.geo.to_page(p);
    let Some((pos, r)) = w.layout().control_at(pg, x, y) else { return false };
    let Some(ctl) = control_at(w, pos) else { return false };
    let now = sh.now;
    if w.view.design {
        // Entwurfsmodus: Steuerelement markieren (lässt sich dann ausschneiden, kopieren, verschieben)
        w.select(pos, Pos { o: pos.o + 1, ..pos });
        w.ctl_edit = None;
        if count >= 2 {
            if let Some(d) = dialogs::open(Cmd::ControlProps, w, sh) {
                w.dlg = Some(d);
            }
        }
        return true;
    }
    // Schaltfläche mit Hyperlink: öffnet auch beim Lesen und in geschützten Dokumenten
    if matches!(ctl.kind, ControlKind::Button | ControlKind::ImageButton) && ctl.action == BtnAction::Link {
        run_action(w, sh, &ctl, pos, ctx);
        return true;
    }
    if !w.forms_ok() {
        w.notice = Some(if w.protected() { "Das Dokument ist geschützt. Formularfelder lassen sich in dieser Schutzstufe nicht ausfüllen.".into() } else { "Das Dokument ist schreibgeschützt.".into() });
        return true;
    }
    let k = ctl.kind;
    if ctl.readonly && !matches!(k, ControlKind::Label | ControlKind::Group) {
        w.notice = Some("Dieses Feld ist schreibgeschützt.".into());
        return true;
    }
    // Maus im Feld: Anteil von links / oben
    let fx = ((x - r.x) / r.w.max(1.0)).clamp(0.0, 1.0);
    let fy = ((y - r.y) / r.h.max(1.0)).clamp(0.0, 1.0);
    match k {
        ControlKind::Check | ControlKind::Radio => {
            super::input::toggle_control(w, pos, now);
        }
        ControlKind::Button | ControlKind::ImageButton => run_action(w, sh, &ctl, pos, ctx),
        ControlKind::Spin => {
            let v = forms::step(&ctl, if fy < 0.5 { 1 } else { -1 });
            set_value(w, pos, v, now);
        }
        ControlKind::Scroll => {
            let v = forms::from_fraction(&ctl, fx);
            set_value(w, pos, v, now);
        }
        ControlKind::Image => {
            w.ctl_pick = Some(pos);
            sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::ControlImage), kinds: vec![FileKind::Image] });
        }
        ControlKind::File => {
            w.ctl_pick = Some(pos);
            sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::ControlFile), kinds: vec![FileKind::Any] });
        }
        ControlKind::Label | ControlKind::Group => {}
        _ => {
            let anchor = screen_rect(w, pos).unwrap_or_else(|| Rect::from_min_size(p, vec2(120.0, 20.0)));
            let cal = {
                let v = numfmt::recognize(&ctl.value).map(|r| r.v).unwrap_or_else(today);
                let (yy, mm, _) = numfmt::ymd_of(v);
                (yy as i32, mm)
            };
            w.ctl_edit = Some(CtlEdit { pos, text: ctl.value.clone(), anchor, focus: true, err: String::new(), cal });
        }
    }
    true
}

/// Aktion einer Schaltfläche ausführen.
fn run_action(w: &mut Writer, sh: &mut Shared, ctl: &Control, _pos: Pos, ctx: &egui::Context) {
    let now = sh.now;
    match ctl.action {
        BtnAction::None => {
            sh.toast("Diese Schaltfläche hat keine Aktion. Stelle sie im Entwurfsmodus unter „Eigenschaften“ ein.");
        }
        BtnAction::Link => {
            // Sprungziele wie bei Hyperlinks: #Textmarke, #|Überschrift, #p<Absatz> oder eine Adresse
            if ctl.target.trim().is_empty() {
                sh.toast("Die Schaltfläche hat kein Ziel.");
            } else {
                super::input::open_link(w, sh, &ctl.target);
            }
        }
        BtnAction::Print => {
            exec::run(w, Cmd::Print, sh, ctx);
        }
        BtnAction::Pdf => {
            exec::run(w, Cmd::ExportPdf, sh, ctx);
        }
        BtnAction::Reset => {
            let n = w.apply(now, forms::reset_all);
            sh.toast(&if n == 0 { "Das Formular ist schon im Ausgangszustand.".to_string() } else { format!("Formular zurückgesetzt ({n} Felder)") });
        }
        BtnAction::Submit => submit(w, sh),
    }
}

/// Formular absenden: Pflichtfelder prüfen, dann E-Mail öffnen, Adresse aufrufen oder Daten speichern.
pub fn submit(w: &mut Writer, sh: &mut Shared) {
    let missing = forms::missing_required(&w.d);
    if let Some(m) = missing.first() {
        sh.toast_for(&format!("Pflichtfeld „{}“ ist noch leer.", forms::title(&m.ctl)), 4.0);
        w.goto(m.pos);
        return;
    }
    let f = w.d.set.form.clone();
    if !f.mail.trim().is_empty() {
        sh.platform.open_url(&forms::mailto(&w.d));
    } else if !f.url.trim().is_empty() {
        sh.platform.open_url(f.url.trim());
        sh.toast("Adresse geöffnet. Die Daten lassen sich über „Formular-Eigenschaften“ als Datei speichern.");
    } else {
        let (_, ext) = forms::export(&w.d);
        let name = format!("{}.{ext}", crate::app::safe_file_name(if f.name.trim().is_empty() { w.name() } else { f.name.trim() }));
        sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::FormData), name, kind: FileKind::Any });
    }
}

/// Hilfetext des Steuerelements unter dem Zeiger als Tipp zeigen.
fn hover_help(w: &mut Writer, ctx: &egui::Context) {
    if w.geo.pages.is_empty() || ctx.input(|i| i.pointer.any_down()) {
        return;
    }
    let Some(hp) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    if !w.geo.pages.iter().any(|r| r.contains(hp)) {
        return;
    }
    let (pg, x, y) = w.geo.to_page(hp);
    let Some((pos, _)) = w.layout().control_at(pg, x, y) else { return };
    let Some(ctl) = control_at(w, pos) else { return };
    let mut text = ctl.help.clone();
    if ctl.required && !w.view.design {
        text = if text.is_empty() { "Pflichtfeld".into() } else { format!("{text} (Pflichtfeld)") };
    }
    if text.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("w-ctl-tip")).order(egui::Order::Tooltip).fixed_pos(hp + vec2(12.0, 16.0)).interactable(false).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_max_width(280.0);
            ui.label(text);
        });
    });
}

/// Zeichnet die offene Eingabe (Textfeld, Liste, Kalender) unter dem Feld.
pub fn popup(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared) {
    if w.ctl_edit.is_none() {
        hover_help(w, ctx);
    }
    let Some(mut ed) = w.ctl_edit.take() else { return };
    let Some(ctl) = control_at(w, ed.pos) else { return };
    // Das Feld liegt woanders (Blatt gescrollt): Fläche nachführen
    if let Some(r) = screen_rect(w, ed.pos) {
        ed.anchor = r;
    }
    let now = sh.now;
    let p = pal();
    let mut commit: Option<String> = None;
    let mut close = false;
    let k = ctl.kind;
    let width = ed.anchor.width().clamp(180.0, 340.0);
    let area = egui::Area::new(egui::Id::unique("w-ctl-popup")).order(egui::Order::Foreground).fixed_pos(ed.anchor.left_bottom() + vec2(0.0, 2.0)).constrain(true).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(width);
            if !ctl.help.is_empty() {
                ui.label(egui::RichText::new(&ctl.help).small().color(c(p.dim)));
            }
            let multi = k == ControlKind::Rich;
            if matches!(k, ControlKind::List) {
                for item in &ctl.items {
                    if ui.selectable_label(*item == ctl.value, item).clicked() {
                        commit = Some(item.clone());
                    }
                }
                if ctl.items.is_empty() {
                    ui.label("Das Listenfeld hat keine Einträge.");
                }
                return;
            }
            let te = if multi { egui::TextEdit::multiline(&mut ed.text).desired_rows(5) } else { egui::TextEdit::singleline(&mut ed.text) };
            let r = ui.add(te.desired_width(f32::INFINITY));
            if std::mem::take(&mut ed.focus) {
                r.request_focus();
            }
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && (!multi || i.modifiers.command));
            if k == ControlKind::Pattern && !ctl.fmt.is_empty() {
                ui.label(egui::RichText::new(format!("Muster: {} (9 Ziffer, A Buchstabe, * beliebig)", ctl.fmt)).small().color(c(p.dim)));
            }
            if k == ControlKind::Combo {
                for item in &ctl.items {
                    if ui.selectable_label(*item == ed.text, item).clicked() {
                        ed.text = item.clone();
                        commit = Some(item.clone());
                    }
                }
            }
            if k == ControlKind::Date {
                calendar(ui, &mut ed, &mut commit);
            }
            if !ed.err.is_empty() {
                ui.label(egui::RichText::new(&ed.err).small().color(c(p.danger_text)));
            }
            ui.horizontal(|ui| {
                if ui.button("Übernehmen").clicked() || (enter && r.has_focus()) || (enter && r.lost_focus()) {
                    commit = Some(ed.text.clone());
                }
                if ui.button("Leeren").clicked() {
                    commit = Some(String::new());
                }
                if ui.button("Abbrechen").clicked() {
                    close = true;
                }
            });
        });
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close = true;
    }
    // Klick außerhalb schließt
    if ctx.input(|i| i.pointer.any_pressed()) {
        if let Some(pp) = ctx.input(|i| i.pointer.interact_pos()) {
            if !area.response.rect.contains(pp) && !ed.anchor.contains(pp) {
                close = true;
            }
        }
    }
    if let Some(text) = commit {
        match forms::normalize(&ctl, &text) {
            Ok(v) => {
                set_value(w, ed.pos, v, now);
                return;
            }
            Err(e) => {
                ed.err = e;
                ed.focus = true;
            }
        }
    }
    if !close {
        w.ctl_edit = Some(ed);
    }
}

/// Kalender zum Datumsfeld: Monat blättern, Tag anklicken.
fn calendar(ui: &mut egui::Ui, ed: &mut CtlEdit, commit: &mut Option<String>) {
    let (mut y, mut m) = ed.cal;
    ui.separator();
    ui.horizontal(|ui| {
        if ui.small_button("<").on_hover_text("Voriger Monat").clicked() {
            if m == 1 {
                m = 12;
                y -= 1;
            } else {
                m -= 1;
            }
        }
        const MONATE: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
        ui.label(egui::RichText::new(format!("{} {}", MONATE[(m as usize - 1).min(11)], y)).strong());
        if ui.small_button(">").on_hover_text("Nächster Monat").clicked() {
            if m == 12 {
                m = 1;
                y += 1;
            } else {
                m += 1;
            }
        }
        if ui.small_button("Heute").clicked() {
            let (yy, mm, dd) = numfmt::ymd_of(today());
            commit_date(commit, yy as i32, mm, dd);
        }
    });
    ed.cal = (y, m);
    let first = numfmt::serial_of(y as i64, m, 1);
    let Some(first) = first else { return };
    // Wochentag des 1.: 0 = Montag (Seriennummer 25569 ist der 1.1.1970, ein Donnerstag)
    let wd = ((first as i64 - 25_569 + 3).rem_euclid(7)) as usize;
    let days = (28..=31).rev().find(|d| numfmt::serial_of(y as i64, m, *d).is_some()).unwrap_or(28);
    let selected = numfmt::recognize(&ed.text).map(|r| numfmt::ymd_of(r.v));
    egui::Grid::new("w-ctl-cal").spacing(vec2(2.0, 2.0)).show(ui, |ui| {
        for n in ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"] {
            ui.label(egui::RichText::new(n).small());
        }
        ui.end_row();
        let mut col = 0;
        for _ in 0..wd {
            ui.label("");
            col += 1;
        }
        for d in 1..=days {
            let on = selected.is_some_and(|(sy, sm, sd)| sy as i32 == y && sm == m && sd == d);
            if ui.selectable_label(on, format!("{d}")).clicked() {
                commit_date(commit, y, m, d);
            }
            col += 1;
            if col == 7 {
                ui.end_row();
                col = 0;
            }
        }
    });
}

fn commit_date(commit: &mut Option<String>, y: i32, m: u32, d: u32) {
    *commit = Some(format!("{d:02}.{m:02}.{y:04}"));
}
