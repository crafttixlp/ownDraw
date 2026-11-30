//! Formularfelder im Blatt bedienen: Klick auf ein Steuerelement öffnet je nach Art Eingabe, Liste oder Kalender;
//! Schaltflächen führen ihre Aktion aus. Im Entwurfsmodus wählt der Klick das Steuerelement, Doppelklick öffnet die
//! Eigenschaften.

use super::super::files::Pick;
use super::super::{cmd::Cmd, dialogs, exec, CtlEdit, Edit, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::FileKind;
use crate::style::{c, pal};
use super::Drag;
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

/// Schreibt den formatierten Inhalt (Text mit Marken) eines Rich-Text-Steuerelements.
pub fn set_rich_value(w: &mut Writer, pos: Pos, markup: &str, now: f64) {
    w.begin(Edit::Other, now);
    forms::edit_control(&mut w.d, pos, |c| forms::set_rich(c, markup));
    w.changed(now);
}

/// Schreibt die Zeilen eines Tabellen-Steuerelements; die Höhe wächst mit den Zeilen.
pub fn set_table(w: &mut Writer, pos: Pos, rows: &[Vec<String>], now: f64) {
    w.begin(Edit::Other, now);
    forms::edit_control(&mut w.d, pos, |c| {
        forms::table_set_exact(c, rows);
        if c.h > 0.0 {
            c.h = c.h.max(forms::table_height(c));
        }
    });
    // Datenbindung: Änderungen gehen in die Datenquelle
    if let Some(c) = control_at(w, pos).filter(|c| c.db_bind) {
        forms::write_back_bound(&mut w.d, &c.bind_src, rows);
    }
    w.changed(now);
}

/// Setzt den Fokus auf das Steuerelement an `pos`: markiert es, rollt es ins Bild und öffnet bei Eingabefeldern gleich die
/// Eingabe (im Entwurfsmodus nur markieren).
pub fn focus(w: &mut Writer, pos: Pos) {
    let Some(ctl) = control_at(w, pos) else { return };
    w.select(pos, Pos { o: pos.o + 1, ..pos });
    w.reveal = true;
    w.ctl_edit = None;
    if w.view.design || !w.forms_ok() || ctl.readonly {
        return;
    }
    let opens = ctl.kind.is_input() || matches!(ctl.kind, ControlKind::List | ControlKind::Table);
    if opens {
        let anchor = screen_rect(w, pos).unwrap_or_else(|| Rect::from_min_size(pos2(40.0, 120.0), vec2(160.0, 20.0)));
        w.ctl_edit = Some(new_edit(pos, &ctl, anchor));
    }
}

/// Ausgangszustand der Eingabe für `ctl`.
fn new_edit(pos: Pos, ctl: &Control, anchor: Rect) -> CtlEdit {
    let cal = {
        let v = numfmt::recognize(&ctl.value).map(|r| r.v).unwrap_or_else(today);
        let (yy, mm, _) = numfmt::ymd_of(v);
        (yy as i32, mm)
    };
    let rich = (ctl.kind == ControlKind::Rich).then(|| super::super::widgets::RichBuf::from_markup(&forms::rich_markup(ctl)));
    let grid = if ctl.kind == ControlKind::Table { forms::table_rows(ctl) } else { Vec::new() };
    CtlEdit { pos, text: ctl.value.clone(), anchor, focus: true, err: String::new(), cal, rich, grid }
}

/// Springt zum ersten Steuerelement in Aktivierungsreihenfolge (automatischer Fokus beim Öffnen).
pub fn focus_first(w: &mut Writer) {
    if let Some(f) = forms::next_control(&w.d, None, false) {
        focus(w, f.pos);
    }
}

/// Zeigt Datensatz `i` der Datenquelle im Formular: Die gleichnamigen Steuerelemente bekommen seine Werte.
pub fn goto_record(w: &mut Writer, i: usize, now: f64) {
    let Some(m) = w.d.merge.clone() else { return };
    let i = i.min(m.rows.len().saturating_sub(1));
    w.form_rec = Some(i);
    let row = m.rows.get(i).cloned().unwrap_or_default();
    w.apply(now, |d| forms::fill_from_record(d, &m.head, &row));
    if w.merge_row.is_some() {
        w.merge_row = Some(i);
    }
}

/// Navigationsleiste für Datensätze (Datenquelle des Seriendrucks) oben im Blatt: erster, voriger, nächster, letzter
/// Datensatz, Eingaben in den Datensatz zurückschreiben, Empfänger ausschließen.
pub fn nav_bar(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared, avail: Rect) {
    let Some(rec) = w.form_rec else { return };
    if w.form_inline {
        return;
    }
    let (n, skipped) = match w.d.merge.as_ref() {
        Some(m) if !m.rows.is_empty() => (m.rows.len(), m.skip.contains(&rec.min(m.rows.len() - 1))),
        _ => {
            w.form_rec = None;
            return;
        }
    };
    let rec = rec.min(n - 1);
    let now = sh.now;
    let (mut target, mut write, mut skip) = (None, false, false);
    egui::Area::new(egui::Id::new("w-form-recbar")).order(egui::Order::Foreground).fixed_pos(pos2(avail.center().x - 230.0, avail.min.y + 8.0)).constrain(true).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.add_enabled(rec > 0, egui::Button::new("Erster")).clicked() {
                    target = Some(0);
                }
                if ui.add_enabled(rec > 0, egui::Button::new("Zurück")).on_hover_text("Voriger Datensatz").clicked() {
                    target = Some(rec - 1);
                }
                ui.label(egui::RichText::new(format!("Datensatz {} von {}{}", rec + 1, n, if skipped { " (ausgeschlossen)" } else { "" })).strong());
                if ui.add_enabled(rec + 1 < n, egui::Button::new("Weiter")).on_hover_text("Nächster Datensatz").clicked() {
                    target = Some(rec + 1);
                }
                if ui.add_enabled(rec + 1 < n, egui::Button::new("Letzter")).clicked() {
                    target = Some(n - 1);
                }
                ui.separator();
                if ui.button("In Datensatz speichern").on_hover_text("Die Eingaben im Formular in diesen Datensatz der Datenquelle übernehmen").clicked() {
                    write = true;
                }
                if ui.button(if skipped { "Wieder aufnehmen" } else { "Ausschließen" }).on_hover_text("Diesen Empfänger vom Serienbrief ausnehmen bzw. wieder aufnehmen").clicked() {
                    skip = true;
                }
            });
        });
    });
    if let Some(t) = target {
        goto_record(w, t, now);
    }
    if write {
        let k = w.apply(now, |d| forms::write_to_record(d, rec));
        sh.toast(&format!("{k} Werte in Datensatz {} übernommen", rec + 1));
    }
    if skip {
        w.apply(now, |d| {
            if let Some(m) = d.merge.as_mut() {
                match m.skip.iter().position(|x| *x == rec) {
                    Some(i) => {
                        m.skip.remove(i);
                    }
                    None => m.skip.push(rec),
                }
            }
        });
    }
}

/// Entwurfsmodus: Ziehen an einem Steuerelement. Am rechten/unteren Rand ändert es die Größe (Modus 1 Ecke, 2 Breite,
/// 3 Höhe), sonst verschiebt es das Zeichen an die Stelle, an der man loslässt (Modus 0).
pub fn design_drag(w: &mut Writer, p: Pos2) -> Option<Drag> {
    if w.geo.pages.is_empty() {
        return None;
    }
    let (pg, x, y) = w.geo.to_page(p);
    let (pos, r) = w.layout().control_at(pg, x, y)?;
    let ctl = control_at(w, pos)?;
    let k = w.geo.k.max(0.1);
    let (nx, ny) = ((6.0 / k).min(r.w * 0.3), (6.0 / k).min(r.h * 0.3));
    let (rx, ry) = (r.x + r.w - x, r.y + r.h - y);
    let sizable = !matches!(ctl.kind, ControlKind::Check | ControlKind::Radio);
    let mode = match (sizable, rx < nx, ry < ny) {
        (true, true, true) => 1,
        (true, true, false) => 2,
        (true, false, true) => 3,
        _ => 0,
    };
    Some(Drag::Ctl { pos, start: p, mode, w0: r.w, h0: r.h, moving: false })
}

/// Ein Schritt beim Ziehen im Entwurfsmodus. Rückgabe: der neue Zustand des Ziehens.
pub fn drag_ctl(w: &mut Writer, d: (Pos, Pos2, u8, f32, f32, bool), p: Pos2, target: Option<Pos>, k: f32, now: f64) -> Drag {
    let (pos, start, mode, w0, h0, moving) = d;
    let same = Drag::Ctl { pos, start, mode, w0, h0, moving };
    if !moving && (p - start).length() < 4.0 {
        return same;
    }
    if mode == 0 {
        w.zu.drop = target;
    } else {
        if !moving {
            w.begin(Edit::Other, now);
        }
        let dv = (p - start) / k.max(0.1);
        forms::edit_control(&mut w.d, pos, |c| {
            if mode != 3 {
                c.w = (w0 + dv.x).clamp(8.0, 2000.0);
            }
            if mode != 2 {
                c.h = (h0 + dv.y).clamp(8.0, 2000.0);
            }
        });
        w.changed(now);
    }
    Drag::Ctl { pos, start, mode, w0, h0, moving: true }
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
        ControlKind::NavBar => {
            let n = w.d.merge.as_ref().map_or(0, |m| m.rows.len());
            if n == 0 {
                sh.toast("Es gibt keine Datenquelle. Lade eine unter Serienbrief ▸ Datenquelle.");
            } else {
                let bw = (r.h * 1.4).min(r.w / 5.0).max(6.0);
                let cur = w.form_rec.unwrap_or(0).min(n - 1);
                let x = x - r.x;
                let t = if x < bw { Some(0) } else if x < 2.0 * bw { Some(cur.saturating_sub(1)) } else if x > r.w - bw { Some(n - 1) } else if x > r.w - 2.0 * bw { Some((cur + 1).min(n - 1)) } else { None };
                if let Some(t) = t {
                    w.form_inline = true;
                    goto_record(w, t, now);
                }
            }
        }
        ControlKind::Label | ControlKind::Group => {}
        _ => {
            let anchor = screen_rect(w, pos).unwrap_or_else(|| Rect::from_min_size(p, vec2(120.0, 20.0)));
            w.ctl_edit = Some(new_edit(pos, &ctl, anchor));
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
    let mut commit_rich: Option<String> = None;
    let mut commit_grid = false;
    let mut close = false;
    let k = ctl.kind;
    let width = if k == ControlKind::Table { (forms::table_cols(&ctl) as f32 * 96.0 + 80.0).clamp(300.0, 640.0) } else { ed.anchor.width().clamp(180.0, 340.0) };
    // Tab springt zum nächsten Steuerelement in Aktivierungsreihenfolge (Umschalt+Tab zum vorigen); im Raster bleibt Tab
    // beim Wechsel zwischen den Zellen
    let go_next: Option<bool> = if k == ControlKind::Table {
        None
    } else {
        ctx.input_mut(|i| if i.consume_key(egui::Modifiers::SHIFT, egui::Key::Tab) { Some(true) } else if i.consume_key(egui::Modifiers::NONE, egui::Key::Tab) { Some(false) } else { None })
    };
    let area = egui::Area::new(egui::Id::unique("w-ctl-popup")).order(egui::Order::Foreground).fixed_pos(ed.anchor.left_bottom() + vec2(0.0, 2.0)).constrain(true).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(width);
            if !ctl.help.is_empty() {
                ui.label(egui::RichText::new(&ctl.help).small().color(c(p.dim)));
            }
            if k == ControlKind::Rich {
                let rb = ed.rich.get_or_insert_with(Default::default);
                let r = super::super::widgets::rich_edit(ui, "w-ctl-rich", rb, &ctl.label, 6);
                if std::mem::take(&mut ed.focus) {
                    r.request_focus();
                }
                ui.horizontal(|ui| {
                    if ui.button("Übernehmen").clicked() {
                        commit_rich = Some(rb.markup());
                    }
                    if ui.button("Leeren").clicked() {
                        commit_rich = Some(String::new());
                    }
                    if ui.button("Abbrechen").clicked() {
                        close = true;
                    }
                });
                return;
            }
            if k == ControlKind::Table {
                table_ui(ui, &ctl, &mut ed, &mut commit_grid, &mut close);
                return;
            }
            let multi = false;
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
    // Tab: Eingabe übernehmen und weiter zum nächsten Feld
    let mut commit_rich = commit_rich;
    if go_next.is_some() && commit.is_none() && commit_rich.is_none() {
        match k {
            ControlKind::Rich => commit_rich = ed.rich.as_ref().map(|r| r.markup()),
            ControlKind::List => {}
            _ => commit = Some(ed.text.clone()),
        }
    }
    let next_pos = |w: &Writer, back: bool| forms::next_control(&w.d, Some(ed.pos), back).map(|f| f.pos);
    if let Some(m) = commit_rich {
        set_rich_value(w, ed.pos, &m, now);
        if let Some(np) = go_next.and_then(|b| next_pos(w, b)) {
            focus(w, np);
        }
        return;
    }
    if commit_grid {
        let rows = ed.grid.clone();
        set_table(w, ed.pos, &rows, now);
        return;
    }
    if go_next.is_some() && commit.is_none() {
        // Listenfeld o. Ä.: nur weiterspringen
        if let Some(np) = go_next.and_then(|b| next_pos(w, b)) {
            focus(w, np);
            return;
        }
    }
    if let Some(text) = commit {
        match forms::normalize(&ctl, &text) {
            Ok(v) => {
                set_value(w, ed.pos, v, now);
                if let Some(np) = go_next.and_then(|b| next_pos(w, b)) {
                    focus(w, np);
                }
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

/// Eingabe des Tabellen-Steuerelements: Raster mit Spaltentiteln, Zeilen eintragen, hinzufügen und entfernen.
fn table_ui(ui: &mut egui::Ui, ctl: &Control, ed: &mut CtlEdit, commit: &mut bool, close: &mut bool) {
    let cols = forms::table_cols(ctl);
    for row in ed.grid.iter_mut() {
        row.resize(cols, String::new());
    }
    if ed.grid.is_empty() {
        ed.grid.push(vec![String::new(); cols]);
    }
    let mut del = None;
    egui::ScrollArea::vertical().max_height(240.0).auto_shrink([false, true]).show(ui, |ui| {
        egui::Grid::new("w-ctl-grid").striped(true).spacing([4.0, 3.0]).show(ui, |ui| {
            for k in 0..cols {
                ui.label(egui::RichText::new(forms::table_col_title(ctl, k)).strong().small());
            }
            ui.label("");
            ui.end_row();
            for (r, row) in ed.grid.iter_mut().enumerate() {
                for cell in row.iter_mut() {
                    ui.add(egui::TextEdit::singleline(cell).desired_width(88.0));
                }
                if ui.small_button("Entfernen").clicked() {
                    del = Some(r);
                }
                ui.end_row();
            }
        });
    });
    if let Some(r) = del {
        if ed.grid.len() > 1 {
            ed.grid.remove(r);
        } else {
            ed.grid[0] = vec![String::new(); cols];
        }
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(ed.grid.len() < 200, egui::Button::new("Zeile hinzufügen")).clicked() {
            ed.grid.push(vec![String::new(); cols]);
        }
        if ui.button("Übernehmen").clicked() {
            *commit = true;
        }
        if ui.button("Abbrechen").clicked() {
            *close = true;
        }
    });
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
