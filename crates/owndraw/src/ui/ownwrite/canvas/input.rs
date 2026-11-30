//! Eingabe der Dokumentansicht: Fokus, Maus (Klick, Mehrfachklick, Ziehen, Objekte, Tabellengrenzen, Rahmen
//! aufziehen), Finger (Tippen, Doppeltippen, langes Drücken, Anfasser), Tastatur und IME.

use super::paint::{self, Handles};
use super::{Drag, State};
use crate::app::Shared;
use crate::style::{self, c};
use crate::ui::ownwrite::auswahl::Block;
use crate::ui::ownwrite::{Cmd, DrawTool, Edit, Writer};
use egui::{CursorIcon, Event, Pos2, Rect, Sense, Stroke, Vec2};
use owndraw_core::ownwrite::layout::{Hit, RegionKind};
use owndraw_core::ownwrite::{edit, fields, frames, nav, notes, table, Anchor, BtnAction, ControlKind, Field, Frame, FrameKind, HAlign, Inline, PlaceholderKind, Pos, RowHeight, VAlignF};

/// Öffnet einen Hyperlink: Sprungziele im Dokument („#Textmarke“, „#|Überschrift“, „#p<Kennung>“) oder eine Adresse.
pub(crate) fn open_link(w: &mut Writer, sh: &mut Shared, url: &str) {
    let url = url.trim();
    if url.is_empty() {
        return;
    }
    if url.starts_with('#') {
        match notes::resolve_link(&w.d, url) {
            Some(p) => w.goto(p),
            None => sh.toast("Sprungziel nicht gefunden"),
        }
    } else {
        sh.platform.open_url(url);
    }
}

/// Eingebettetes Element unter dem Zeiger (an der Trefferstelle oder direkt davor).
fn inline_hit(w: &Writer, pos: Pos) -> Option<(Pos, Inline)> {
    let p = w.d.para(pos)?;
    if let Some(i) = p.inline_at(pos.o) {
        return Some((pos, i.clone()));
    }
    let q = Pos { o: pos.o.checked_sub(1)?, ..pos };
    p.inline_at(q.o).map(|i| (q, i.clone()))
}

/// Klick auf ein Feld mit eigener Wirkung: Eingabeliste (Auswahl öffnet sich), Platzhalter (wählt aus bzw. fügt ein),
/// Schaltfläche mit Link (öffnet ihn). `true` = erledigt.
fn click_field(w: &mut Writer, sh: &mut Shared, ctx: &egui::Context, pos: Pos, at: Pos2, ro: bool) -> bool {
    let Some((ip, inl)) = inline_hit(w, pos) else { return false };
    match inl {
        Inline::Field(Field::DropDown { items, .. }) if !ro && !items.is_empty() => {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("w-dropdown"), (ip.s, ip.b, ip.o, at.x, at.y)));
            w.set_cur(Pos { o: ip.o + 1, ..ip }, false);
            true
        }
        Inline::Field(Field::Placeholder { kind, .. }) if !ro => {
            if kind == PlaceholderKind::Text {
                // überschreiben: Platzhalter auswählen
                w.select(ip, Pos { o: ip.o + 1, ..ip });
            } else {
                w.apply(sh.now, |d| edit::delete(d, ip, Pos { o: ip.o + 1, ..ip }));
                w.set_cur(ip, false);
                let cmd = match kind {
                    PlaceholderKind::Table => Cmd::Table,
                    PlaceholderKind::Image => Cmd::Image,
                    PlaceholderKind::Frame => Cmd::Frame,
                    _ => Cmd::Chart,
                };
                w.run(cmd, sh, ctx);
            }
            true
        }
        _ => false,
    }
}

/// Auswahlliste einer angeklickten Eingabeliste.
fn dropdown_popup(w: &mut Writer, ui: &egui::Ui, sh: &mut Shared) {
    let key = egui::Id::unique("w-dropdown");
    let Some((s, b, o, x, y)) = ui.ctx().data(|d| d.get_temp::<(u32, usize, usize, f32, f32)>(key)) else { return };
    let pos = Pos::new(s, b, o);
    let Some((items, value)) = w.d.para(pos).and_then(|p| p.inline_at(o)).and_then(|i| if let Inline::Field(Field::DropDown { items, value, .. }) = i { Some((items.clone(), value.clone())) } else { None }) else {
        ui.ctx().data_mut(|d| d.remove::<(u32, usize, usize, f32, f32)>(key));
        return;
    };
    let mut pick = None;
    let mut close = false;
    let area = egui::Area::new(key.with("area")).order(egui::Order::Foreground).fixed_pos(egui::pos2(x, y + 6.0)).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_min_width(140.0);
            for it in &items {
                if ui.selectable_label(*it == value, it).clicked() {
                    pick = Some(it.clone());
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        });
    });
    let outside = ui.input(|i| i.pointer.any_pressed()) && !area.response.hovered() && !area.response.contains_pointer();
    let picked = pick.is_some();
    if let Some(v) = pick {
        if let Some(Inline::Field(Field::DropDown { name, items, .. })) = w.d.para(pos).and_then(|p| p.inline_at(o)).cloned() {
            w.apply(sh.now, |d| fields::set_field(d, pos, Field::DropDown { name, items, value: v }));
        }
        close = true;
    }
    if close || (outside && !picked && ui.ctx().data(|d| d.get_temp::<f64>(key.with("t"))).is_some_and(|t| sh.now - t > 0.2)) {
        ui.ctx().data_mut(|d| {
            d.remove::<(u32, usize, usize, f32, f32)>(key);
            d.remove::<f64>(key.with("t"));
        });
    } else if ui.ctx().data(|d| d.get_temp::<f64>(key.with("t"))).is_none() {
        let now = sh.now;
        ui.ctx().data_mut(|d| d.insert_temp(key.with("t"), now));
    }
}

/// Hinweis beim Überfahren: Ziel eines Links, Art eines Felds.
fn hover_tip(w: &mut Writer, resp: &egui::Response, p: Pos2) {
    let Some((_, _, _, h)) = hit_at(w, p) else { return };
    let tip = if let Some(fid) = h.frame.filter(|f| !is_text_frame(w, *f)) {
        let (_, px, py) = w.geo.to_page(p);
        let area_link = match (w.d.frames.get(&fid), w.lay().frame_box(fid)) {
            (Some(f), Some((_, fb))) => match &f.kind {
                FrameKind::Image(im) if !im.map.is_empty() && fb.r.w > 0.0 && fb.r.h > 0.0 => owndraw_core::ownwrite::gfx::map_hit(&im.map, (px - fb.r.x) / fb.r.w, (py - fb.r.y) / fb.r.h, fb.r.w, fb.r.h).map(|a| a.href.trim().to_string()).filter(|l| !l.is_empty()),
                _ => None,
            },
            _ => None,
        };
        area_link.or_else(|| w.d.frames.get(&fid).map(|f| f.link.trim().to_string()).filter(|l| !l.is_empty())).map(|l| format!("Strg+Klick öffnet: {l}"))
    } else if !h.on_text {
        None
    } else if let Some((_, _, url)) = edit::link_at(&w.d, h.pos) {
        Some(format!("Strg+Klick öffnet: {url}"))
    } else {
        match w.d.para(h.pos).and_then(|q| q.inline_at(h.pos.o)) {
            Some(Inline::Field(f)) => Some(fields::field_tip(f)),
            Some(Inline::Control(c)) if matches!(c.kind, ControlKind::Button | ControlKind::ImageButton) && c.action == BtnAction::Link && !c.target.trim().is_empty() => Some(format!("Klick öffnet: {}", c.target.trim())),
            _ => None,
        }
    };
    if let Some(t) = tip {
        let _ = resp.clone().on_hover_text_at_pointer(t);
    }
}

/// Treffer unter einem Bildschirmpunkt: (Seite, x, y in pt, Treffer).
fn hit_at(w: &mut Writer, p: Pos2) -> Option<(usize, f32, f32, Hit)> {
    if w.geo.pages.is_empty() {
        return None;
    }
    let (pg, x, y) = w.geo.to_page(p);
    let h = w.layout().hit(pg, x, y)?;
    Some((pg, x, y, h))
}

/// Ist der Rahmen ein Textrahmen (Klick hinein setzt die Schreibmarke)?
fn is_text_frame(w: &Writer, id: u32) -> bool {
    w.d.frames.get(&id).is_some_and(|f| matches!(f.kind, FrameKind::Text { .. }))
}

/// Stellt die Position eines Rahmens auf „Abstand von links/oben“ um und liefert x/y bei Versatz 0
/// (damit Ziehen genau dem Zeiger folgt). Vorher muss `begin` gelaufen sein.
fn to_from(w: &mut Writer, id: u32) -> Option<(f32, f32)> {
    let r0 = w.layout().frame_box(id)?.1.r;
    {
        let f = w.d.frames.get_mut(&id)?;
        if f.anchor == Anchor::AsChar {
            return None;
        }
        f.halign = HAlign::From;
        f.valign = VAlignF::From;
    }
    w.relayout();
    let r1 = w.layout().frame_box(id)?.1.r;
    let f = w.d.frames.get(&id)?;
    Some((f.x + r0.x - r1.x, f.y + r0.y - r1.y))
}

/// Die anderen Rahmen der Gruppe von `id`, die beim Ziehen mitgehen (leer, wenn die Gruppe betreten ist).
fn group_mates(w: &Writer, id: u32) -> Vec<u32> {
    match w.d.frames.get(&id) {
        Some(f) if f.group != 0 && f.group != w.group_open => frames::group_members(&w.d, id).into_iter().filter(|m| *m != id).collect(),
        _ => Vec::new(),
    }
}

/// Schaltet Kästchen/Optionsfeld an `pos` um. `true` = es war eins.
pub(super) fn toggle_control(w: &mut Writer, pos: Pos, now: f64) -> bool {
    let Some(Inline::Control(ctl)) = w.d.para(pos).and_then(|p| p.inline_at(pos.o)).cloned() else { return false };
    if !matches!(ctl.kind, ControlKind::Check | ControlKind::Radio) || !w.forms_ok() {
        return false;
    }
    let on = matches!(ctl.value.trim(), "1" | "true" | "ja");
    w.begin(Edit::Other, now);
    let set = |p: &mut owndraw_core::ownwrite::Para, o: usize, v: &str| {
        let i = p.split_run(o);
        p.split_run(o + 1);
        if let Some(Inline::Control(x)) = p.runs.get_mut(i).and_then(|r| r.a.inl.as_mut()) {
            x.value = v.into();
        }
    };
    if ctl.kind == ControlKind::Radio {
        // andere Optionsfelder derselben Gruppe in dieser Story ausschalten
        let n = w.d.story(pos.s).blocks.len();
        for b in 0..n {
            let Some(p) = w.d.para_mut(Pos::new(pos.s, b, 0)) else { continue };
            let hits: Vec<usize> = p.chars().iter().enumerate().map(|(o, _)| o).filter(|o| matches!(p.inline_at(*o), Some(Inline::Control(x)) if x.kind == ControlKind::Radio && x.group == ctl.group && !ctl.group.is_empty())).collect();
            for o in hits {
                set(p, o, "0");
            }
        }
        if let Some(p) = w.d.para_mut(pos) {
            set(p, pos.o, "1");
        }
    } else if let Some(p) = w.d.para_mut(pos) {
        set(p, pos.o, if on { "0" } else { "1" });
    }
    w.changed(now);
    w.reveal = false;
    true
}

/// Mauszeiger für einen Griff (0..4 Ecken, 4..8 Kanten).
fn handle_cursor(h: u8) -> CursorIcon {
    match h {
        0 | 2 => CursorIcon::ResizeNwSe,
        1 | 3 => CursorIcon::ResizeNeSw,
        4 | 6 => CursorIcon::ResizeVertical,
        _ => CursorIcon::ResizeHorizontal,
    }
}

/// Dokumentansicht: Fokus, Zeiger, Tastatur, Zeichnen, Kommentarspalte, Kontextmenü.
pub(super) fn run(w: &mut Writer, st: &mut State, ui: &mut egui::Ui, sh: &mut Shared, rect: Rect, gap: f32, _side: f32) {
    let ctx = ui.ctx().clone();
    let now = sh.now;
    let id = ui.make_persistent_id("w-canvas");
    let ro = w.read_only();
    let sense = if st.touch && w.draw_tool.is_none() { Sense::click() } else { Sense::click_and_drag() };
    let resp = ui.interact(rect.intersect(ui.clip_rect()), id, sense);
    let blocked = w.dlg.is_some() || w.palette.is_some() || w.rename.is_some();
    let foreign = ui.memory(|m| m.focused()).is_some_and(|f| f != id);
    let refocus = w.refocus && !foreign && !blocked;
    if refocus {
        w.refocus = false;
    }
    if (!st.started || refocus) && !blocked && !foreign {
        ui.memory_mut(|m| m.request_focus(id));
    }
    // Kärtchen der Kommentarspalte fangen Klicks ab (Knöpfe darauf liegen noch höher)
    let mut card_click = None;
    for (cid, r) in std::mem::take(&mut st.cards) {
        if ui.interact(r, id.with(("card", cid)), Sense::click()).clicked() {
            card_click = Some(cid);
        }
    }
    // Griffe des ausgewählten Objekts als eigene Flächen über der Seite
    let hs = paint::handles(w, st.touch);
    if let Some(h) = &hs {
        frame_widgets(w, st, ui, sh, id, h, ro);
    }
    // Anfasser der Textauswahl (Finger)
    if st.touch && w.has_text_sel() {
        for (end, p) in paint::sel_handles(w) {
            let r = ui.interact(Rect::from_center_size(p, Vec2::splat(36.0)), id.with(("sel-h", end)), Sense::drag()).on_hover_text("Ziehen ändert die Auswahl");
            if r.drag_started() {
                st.drag = Some(Drag::Handle { end });
            }
        }
    }
    pointer(w, st, ui, sh, &resp, id, ro);
    dropdown_popup(w, ui, sh);
    let focused = !blocked && ui.memory(|m| m.has_focus(id));
    w.doc_focus = focused;
    if focused {
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        keys(w, ui, sh);
    }
    w.layout();
    let mut out = paint::pages(w, st, ui, focused, now);
    if let Some(b) = out.fold_toggle.take() {
        w.toggle_fold(b);
    }
    paint::comments(w, ui, &mut out, gap);
    st.cards = std::mem::take(&mut out.cards);
    if let Some((cid, text)) = out.comment_edit.take() {
        if !w.read_only() || w.protect_mode() == Some(1) {
            w.apply(now, |d| notes::edit_comment(d, cid, &text));
        }
    }
    if out.comment.is_none() {
        out.comment = card_click.map(|c| (c, None));
    }
    ghost(w, st, ui);
    if !ro && st.drag.is_none() && !blocked {
        super::tplus::paint(w, ui, ui.input(|i| i.pointer.hover_pos()));
    }
    super::super::extra::paint_completion(w, ui, out.caret);
    if focused {
        if let Some(cr) = out.caret {
            ctx.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: Default::default(), rect: ui.clip_rect(), cursor_rect: cr, should_interrupt_composition: false }));
        }
    }
    // Kommentarspalte: Schreibmarke in den Kommentar, dann Befehl
    if let Some((cid, cmd)) = out.comment {
        if let Some((a, b)) = notes::comment_range(&w.d, cid) {
            for p in [Pos { o: a.o + 1, ..a }, a] {
                if p.o <= b.o.max(a.o + 1) {
                    w.set_cur(p, false);
                    if w.cur_comment() == Some(cid) {
                        break;
                    }
                }
            }
            if let Some(c) = cmd {
                w.run(c, sh, &ctx);
            }
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    // Rechtsklick außerhalb der Auswahl setzt erst die Schreibmarke bzw. wählt das Objekt
    if resp.secondary_clicked() || resp.long_touched() {
        if let Some(p) = resp.interact_pointer_pos() {
            if let Some((_, _, _, h)) = hit_at(w, p) {
                match h.frame.filter(|f| !is_text_frame(w, *f)) {
                    Some(fid) => w.select_frame(fid),
                    None => {
                        let (a, b) = w.sel();
                        let inside = w.has_text_sel() && h.pos.s == a.s && (h.pos.b, h.pos.o) >= (a.b, a.o) && (h.pos.b, h.pos.o) <= (b.b, b.o);
                        if !inside && w.cells.is_none() {
                            w.set_cur(h.pos, false);
                            if resp.long_touched() {
                                let (a, b) = nav::word_at(&w.d, w.cur);
                                if a != b {
                                    w.select(a, b);
                                }
                            }
                        }
                    }
                }
            }
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    resp.context_menu(|ui| crate::ui::ownwrite::menubar::context(w, ui, sh));
}

/// Flächen für Objekt, Griffe und Drehgriff.
fn frame_widgets(w: &mut Writer, st: &mut State, ui: &mut egui::Ui, sh: &mut Shared, id: egui::Id, h: &Handles, ro: bool) {
    let Some(f) = w.d.frames.get(&h.id).cloned() else { return };
    let ctx = ui.ctx().clone();
    let pos_locked = ro || f.protect[1];
    let size_locked = ro || f.protect[2];
    // Objekt selbst (Textrahmen bleiben für Klicks in den Text frei)
    if !matches!(f.kind, FrameKind::Text { .. }) {
        let bb = Rect::from_points(&h.quad);
        let body = ui.interact(bb, id.with("frame-body"), Sense::click_and_drag()).on_hover_cursor(if pos_locked { CursorIcon::Default } else { CursorIcon::Move });
        if body.double_clicked() {
            w.run(Cmd::EditObject, sh, &ctx);
        }
        if body.drag_started() && !pos_locked {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(h.center);
            st.drag = Some(Drag::Move { id: h.id, start, moving: false, base: None, as_char: f.anchor == Anchor::AsChar });
        }
        body.context_menu(|ui| crate::ui::ownwrite::menubar::context(w, ui, sh));
    }
    if size_locked {
        return;
    }
    let s = h.size + 8.0;
    for (i, p) in &h.pts {
        let r = ui.interact(Rect::from_center_size(*p, Vec2::splat(s)), id.with(("frame-h", *i)), Sense::drag()).on_hover_cursor(handle_cursor(*i)).on_hover_text(if w.crop == Some(h.id) { "Ziehen schneidet das Bild zu" } else { "Ziehen ändert die Größe" });
        if r.drag_started() {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(*p);
            let Some(fr) = w.d.frames.get(&h.id) else { continue };
            if w.crop == Some(h.id) {
                if let FrameKind::Image(im) = &fr.kind {
                    st.drag = Some(Drag::Crop { id: h.id, h: *i, start, crop0: im.crop, w: fr.w, h0: fr.h, begun: false });
                }
            } else {
                st.drag = Some(Drag::Resize { id: h.id, h: *i, start, r0: h.r, base: None, begun: false });
            }
        }
    }
    if let Some(rp) = h.rot {
        let r = ui.interact(Rect::from_center_size(rp, Vec2::splat(s + 4.0)), id.with("frame-rot"), Sense::drag()).on_hover_cursor(CursorIcon::Alias).on_hover_text("Ziehen dreht das Objekt (Umschalt: in 15°-Schritten)");
        if r.drag_started() {
            let p = ui.input(|i| i.pointer.press_origin()).unwrap_or(rp);
            st.drag = Some(Drag::Rotate { id: h.id, c: h.center, rot0: f.rot, a0: (p - h.center).angle(), begun: false });
        }
    }
}

/// Zeiger: Drücken, Ziehen, Loslassen, Finger-Tippen, Mauszeiger.
fn pointer(w: &mut Writer, st: &mut State, ui: &mut egui::Ui, sh: &mut Shared, resp: &egui::Response, id: egui::Id, ro: bool) {
    let ctx = ui.ctx().clone();
    let now = sh.now;
    let mods = ui.input(|i| i.modifiers);
    let k = w.geo.k.max(0.01);
    let pressed = ui.input(|i| i.pointer.primary_pressed()) && resp.hovered() && st.drag.is_none();
    let mouse_like = !st.touch || w.draw_tool.is_some();
    if pressed && mouse_like {
        if let Some(p) = ui.input(|i| i.pointer.interact_pos()) {
            ui.memory_mut(|m| m.request_focus(id));
            let (t, lp, n) = st.clicks;
            let count = if now - t < 0.45 && (p - lp).length() < 6.0 { n % 4 + 1 } else { 1 };
            st.clicks = (now, p, count);
            press(w, st, sh, &ctx, p, count, mods, ro, k);
        }
    }
    // Finger: Tippen setzt die Schreibmarke, Doppeltippen markiert das Wort
    if st.touch && w.draw_tool.is_none() {
        if resp.clicked() {
            if let Some(p) = resp.interact_pointer_pos() {
                ui.memory_mut(|m| m.request_focus(id));
                if let Some((_, _, _, h)) = hit_at(w, p) {
                    match h.frame.filter(|f| !is_text_frame(w, *f)) {
                        Some(fid) => w.select_frame(fid),
                        None => {
                            let ro = w.read_only();
                            if !(h.on_text && click_field(w, sh, &ctx, h.pos, p, ro)) && !super::forms::click(w, sh, p, 1, &ctx) {
                                w.set_cur(h.pos, false);
                            }
                            if w.brush.is_some() {
                                w.apply_brush(now);
                            }
                        }
                    }
                }
            }
        }
        if resp.double_clicked() {
            let (a, b) = nav::word_at(&w.d, w.cur);
            if a != b {
                w.select(a, b);
            }
        }
    }
    // Laufendes Ziehen
    if let Some(d) = st.drag.clone() {
        let down = ui.input(|i| i.pointer.primary_down() || i.pointer.any_down());
        let p = ui.input(|i| i.pointer.interact_pos().or(i.pointer.latest_pos()));
        if let Some(p) = p {
            drag_step(w, st, ui, sh, d, p, mods, k);
        }
        if !down {
            if let Some(d) = st.drag.take() {
                drag_end(w, st, sh, d, p, now);
            }
        }
    }
    // Mauszeiger
    let cursor = match &st.drag {
        Some(Drag::Col { .. }) => Some(CursorIcon::ResizeColumn),
        Some(Drag::Row { .. }) => Some(CursorIcon::ResizeRow),
        Some(Drag::Move { .. }) => Some(CursorIcon::Grabbing),
        Some(Drag::DropText { moving: true, copy, .. }) => Some(if *copy { CursorIcon::Copy } else { CursorIcon::Grabbing }),
        Some(Drag::Block { .. }) => Some(CursorIcon::Crosshair),
        Some(Drag::Resize { h, .. }) | Some(Drag::Crop { h, .. }) => Some(handle_cursor(*h)),
        Some(Drag::Draw { .. }) => Some(CursorIcon::Crosshair),
        Some(Drag::Ctl { mode, .. }) => Some(match mode {
            0 => CursorIcon::Grabbing,
            1 => CursorIcon::ResizeNwSe,
            2 => CursorIcon::ResizeHorizontal,
            _ => CursorIcon::ResizeVertical,
        }),
        Some(Drag::Text { .. }) => Some(CursorIcon::Text),
        _ => None,
    };
    // Lesemodus: Makros „Maus über/verlässt Objekt“
    if ro && !st.touch && st.drag.is_none() {
        let fid = if resp.hovered() { resp.hover_pos().and_then(|p| hit_at(w, p)).and_then(|(_, _, _, h)| h.frame) } else { None };
        super::super::globaldok::frame_hover(w, sh, &ctx, fid);
    }
    if let Some(cu) = cursor {
        ctx.set_cursor_icon(cu);
    } else if resp.hovered() && !st.touch {
        if let Some(p) = resp.hover_pos() {
            if w.draw_tool.is_none() && ui.input(|i| i.pointer.velocity().length() < 30.0) {
                hover_tip(w, resp, p);
            }
        }
        if w.draw_tool.is_some() && !ro {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
        } else if let Some(p) = resp.hover_pos() {
            let (pg, x, y) = w.geo.to_page(p);
            let edge = if ro { None } else { w.layout().grid_edge(pg, x, y, 4.0 / k) };
            let cu = match edge {
                Some(e) if e.col.is_some() => CursorIcon::ResizeColumn,
                Some(_) => CursorIcon::ResizeRow,
                None => match hit_at(w, p) {
                    Some((_, _, _, h)) if (mods.command || ro) && h.frame.is_some_and(|f| !is_text_frame(w, f) && w.d.frames.get(&f).is_some_and(|x| !x.link.trim().is_empty())) => CursorIcon::PointingHand,
                    Some((_, _, _, h)) if h.frame.is_some_and(|f| !is_text_frame(w, f)) => CursorIcon::Default,
                    Some((_, _, _, h)) if (mods.command || ro) && h.on_text && edit::link_at(&w.d, h.pos).is_some() => CursorIcon::PointingHand,
                    Some((_, _, _, h)) if h.region.is_none() && !h.on_text => CursorIcon::Default,
                    _ => CursorIcon::Text,
                },
            };
            ctx.set_cursor_icon(cu);
        }
    }
}

/// Maustaste gedrückt (oder Finger mit Zeichenwerkzeug).
#[allow(clippy::too_many_arguments)]
fn press(w: &mut Writer, st: &mut State, sh: &mut Shared, ctx: &egui::Context, p: Pos2, count: u8, mods: egui::Modifiers, ro: bool, k: f32) {
    let now = sh.now;
    let Some((pg, x, y, h)) = hit_at(w, p) else { return };
    if let Some(curve) = w.poly_tool().filter(|_| !ro) {
        // Doppelklick beendet den offenen Pfad (der erste Klick hat schon einen Punkt gesetzt)
        if count >= 2 {
            w.finish_poly(false, now);
            return;
        }
        if !w.poly_click(pg, x, y, k, now) && curve {
            st.drag = Some(Drag::PolyHandle);
        }
        return;
    }
    if w.draw_tool.is_some() && !ro {
        st.drag = Some(Drag::Draw { page: pg, x, y, start: p });
        return;
    }
    // „Verketten“: Klick auf den Zielrahmen
    if let Some(a) = w.chain_from.take() {
        let target = w.lay().pages.get(pg).and_then(|pp| pp.frames().filter(|f| f.r.contains(x, y)).map(|f| f.id).filter(|id| is_text_frame(w, *id) && *id != a).last());
        match target {
            Some(b) if !ro => match owndraw_core::ownwrite::frames::can_chain(&w.d, a, b) {
                Ok(()) => {
                    w.apply(now, |d| owndraw_core::ownwrite::frames::chain(d, a, b));
                    w.select_frame(a);
                    sh.toast("Rahmen verkettet.");
                }
                Err(e) => sh.toast(e),
            },
            _ => sh.toast("Verketten abgebrochen."),
        }
        return;
    }
    // „Plus“-Griff am Tabellenrand: Zeile bzw. Spalte an dieser Stelle einfügen
    if !ro && count == 1 {
        if let Some(pl) = super::tplus::find(w, pg, x, y, k) {
            if super::tplus::apply(w, pl, now) {
                w.reveal = false;
            }
            return;
        }
    }
    // Gelber Ziehpunkt einer Form
    if !ro {
        if let Some((id, pi, (hx, hy))) = w.adj_handle() {
            let org = w.geo.pages.get(pi).map(|r| r.min).unwrap_or(egui::Pos2::ZERO);
            if (org + egui::vec2(hx, hy) * k - p).length() < 9.0 {
                w.begin(Edit::Other, now);
                st.drag = Some(Drag::Adj { id });
                return;
            }
        }
    }
    // Punkte bearbeiten: Knoten oder Griffe anfassen
    if let Some((id, _)) = w.edit_pts.filter(|_| !ro) {
        if let Some((pi, pts)) = w.node_points(id) {
            let org = w.geo.pages.get(pi).map(|r| r.min).unwrap_or(egui::Pos2::ZERO);
            let scr = |q: (f32, f32)| org + egui::vec2(q.0, q.1) * k;
            let sel = w.edit_pts.map(|e| e.1).unwrap_or(0);
            let mut best: Option<(f32, usize, u8)> = None;
            for (i, n) in pts.iter().enumerate() {
                for which in [0u8, 1, 2] {
                    // Griffe nur am gewählten Knoten (und nur, wenn sie vom Knoten abweichen)
                    if which > 0 && (i != sel || n[which as usize] == n[0]) {
                        continue;
                    }
                    let d = (scr(n[which as usize]) - p).length();
                    if d < 9.0 && best.is_none_or(|b| d < b.0) {
                        best = Some((d, i, which));
                    }
                }
            }
            if let Some((_, idx, which)) = best {
                w.edit_pts = Some((id, idx));
                w.begin(Edit::Other, now);
                st.drag = Some(Drag::Node { id, idx, which });
                return;
            }
        }
    }
    // Tabellengrenzen
    if !ro && h.frame.is_none_or(|f| is_text_frame(w, f)) {
        if let Some(e) = w.layout().grid_edge(pg, x, y, 4.0 / k) {
            if let Some(col) = e.col {
                st.drag = Some(Drag::Col { story: e.story, b: e.b, edge: col, last: x });
                w.begin(Edit::Other, now);
                return;
            }
            if let Some(r) = e.row {
                let top = w.lay().pages.get(pg).and_then(|pp| pp.grids.iter().find(|g| g.story == e.story && g.b == e.b)).and_then(|g| g.rows.iter().find(|row| row.0 == r)).map(|row| row.1);
                if let Some(top) = top {
                    st.drag = Some(Drag::Row { story: e.story, b: e.b, r, top });
                    w.begin(Edit::Other, now);
                    return;
                }
            }
        }
    }
    // Objekt
    if let Some(fid) = h.frame {
        let text = is_text_frame(w, fid);
        let near_edge = w.lay().frame_box(fid).is_some_and(|(_, fb)| {
            let r = fb.r;
            let d = (x - r.x).abs().min((x - r.right()).abs()).min((y - r.y).abs()).min((y - r.bottom()).abs());
            d < 5.0 / k
        });
        // Makro am Objekt: Strg+Klick (bzw. Klick beim Lesen) führt es aus
        if !text && count == 1 && (mods.command || ro) && super::super::globaldok::frame_click(w, sh, ctx, fid) {
            return;
        }
        // Objekt mit Hyperlink: Strg+Klick (bzw. Klick beim Lesen) öffnet ihn
        let mut flink = w.d.frames.get(&fid).map(|f| f.link.trim().to_string()).unwrap_or_default();
        // ImageMap: ein Bereich des Bilds hat Vorrang vor dem Link des ganzen Bilds
        if let (Some(f), Some((_, fb))) = (w.d.frames.get(&fid), w.lay().frame_box(fid)) {
            if let FrameKind::Image(im) = &f.kind {
                if !im.map.is_empty() && fb.r.w > 0.0 && fb.r.h > 0.0 {
                    let (fx, fy) = ((x - fb.r.x) / fb.r.w, (y - fb.r.y) / fb.r.h);
                    if let Some(a) = owndraw_core::ownwrite::gfx::map_hit(&im.map, fx, fy, fb.r.w, fb.r.h) {
                        if !a.href.trim().is_empty() {
                            flink = a.href.trim().to_string();
                        }
                    }
                }
            }
        }
        if !flink.is_empty() && !text && count == 1 && (mods.command || ro) {
            open_link(w, sh, &flink);
            return;
        }
        if !text || near_edge || mods.alt {
            if mods.shift && !ro && w.sel_frame().is_some_and(|c| c != fid) {
                // Umschalt+Klick: Objekt zur Auswahl hinzufügen oder daraus nehmen
                if let Some(i) = w.frame_extra.iter().position(|x| *x == fid) {
                    w.frame_extra.remove(i);
                } else {
                    w.frame_extra.push(fid);
                }
                return;
            }
            w.select_frame(fid);
            if count == 2 && !text {
                w.run(Cmd::EditObject, sh, ctx);
            } else if !ro && w.d.frames.get(&fid).is_some_and(|f| !f.protect[1]) {
                st.drag = Some(Drag::Move { id: fid, start: p, moving: false, base: None, as_char: w.d.frames.get(&fid).is_some_and(|f| f.anchor == Anchor::AsChar) });
            }
            return;
        }
    }
    // Kopf-/Fußbereich: leere Fläche nur per Doppelklick
    if matches!(h.region, Some(RegionKind::Header | RegionKind::Footer)) && h.pos.s != w.cur.s && count < 2 && !h.on_text {
        return;
    }
    // Strg+Klick auf Link (beim Lesen ein einfacher Klick)
    if (mods.command || ro) && h.on_text && count == 1 {
        if let Some((_, _, url)) = edit::link_at(&w.d, h.pos) {
            open_link(w, sh, &url);
            return;
        }
    }
    // Makrofeld: Doppelklick (Strg+Klick, beim Lesen Klick) führt das Makro aus
    if h.on_text && !mods.shift && (count == 2 || (count == 1 && (mods.command || ro))) && super::super::globaldok::field_click(w, sh, ctx, h.pos) {
        return;
    }
    // Eingabeliste, Platzhalter, Schaltfläche mit Link
    if count == 1 && h.on_text && !mods.shift && click_field(w, sh, ctx, h.pos, p, ro) {
        return;
    }
    // Linker Seitenrand: ganze Zeile
    let left = w.lay().pages.get(pg).map(|pp| pp.body.x).unwrap_or(0.0);
    if x < left - 4.0 && count == 1 && matches!(h.region, None | Some(RegionKind::Body { .. })) {
        let (a, b) = w.layout().line_bounds(h.pos);
        let b = if b.o == a.o { b } else { Pos { o: (b.o + 1).min(w.d.para(b).map(|q| q.len()).unwrap_or(b.o)), ..b } };
        w.select(a, b);
        st.drag = Some(Drag::Text { unit: 0, base: (a, b) });
        return;
    }
    // Formularfelder (Kästchen, Listen, Schaltflächen …) bedienen bzw. im Entwurfsmodus wählen
    if !mods.shift && super::forms::click(w, sh, p, count, ctx) {
        // Entwurfsmodus: Ziehen verschiebt das Steuerelement bzw. ändert die Größe
        if w.view.design && count == 1 && !ro {
            st.drag = super::forms::design_drag(w, p);
        }
        return;
    }
    // Blockauswahl: Rechteck aufziehen
    if w.sel_mode == 3 && count == 1 {
        w.clear_multi();
        w.set_cur(h.pos, false);
        w.zu.block = Some(Block { page: pg, x0: x, y0: y, x1: x, y1: y });
        st.drag = Some(Drag::Block { page: pg, x, y });
        return;
    }
    // markierten Text anfassen: ziehen verschiebt (Strg: kopiert), einfaches Loslassen setzt die Schreibmarke
    if count == 1 && !ro && !mods.shift && h.on_text && w.sel_mode == 0 && w.has_text_sel() && w.zu.extra.is_empty() {
        let (a, b) = w.sel();
        if h.pos.s == a.s && h.pos >= a && h.pos <= b {
            st.drag = Some(Drag::DropText { start: p, moving: false, copy: mods.command });
            return;
        }
    }
    // Ergänzen (Auswahlmodus oder Strg gedrückt): die bisherige Auswahl bleibt, eine neue beginnt;
    // sonst fällt jede Mehrfachauswahl weg
    if w.sel_mode == 2 || (mods.command && !mods.shift && !ro) {
        w.add_range_start();
    } else {
        w.clear_multi();
    }
    let base = match count {
        1 => {
            w.set_cur(h.pos, mods.shift);
            if w.opts.direct_cursor && !mods.shift && !ro && !h.on_text {
                super::super::extra::direct_cursor(w, pg, x, y, now);
            }
            (w.cur, w.cur)
        }
        2 => {
            let (a, b) = nav::word_at(&w.d, h.pos);
            w.select(a, b);
            (a, b)
        }
        3 => {
            let (a, b) = nav::sentence_at(&w.d, h.pos);
            w.select(a, b);
            (a, b)
        }
        _ => {
            let (a, b) = nav::para_bounds(&w.d, h.pos);
            w.select(a, b);
            (a, b)
        }
    };
    let unit = match count {
        1 => 0,
        2 => 1,
        3 => 3,
        _ => 2,
    };
    st.drag = Some(Drag::Text { unit, base });
}

/// Ein Schritt beim Ziehen (Zeiger bei `p`).
#[allow(clippy::too_many_arguments)]
fn drag_step(w: &mut Writer, st: &mut State, ui: &egui::Ui, sh: &mut Shared, d: Drag, p: Pos2, mods: egui::Modifiers, k: f32) {
    let now = sh.now;
    match d {
        Drag::Text { unit, base } => {
            if let Some((_, _, _, h)) = hit_at(w, p) {
                match unit {
                    0 => {
                        if h.pos != w.cur {
                            w.set_cur(h.pos, true);
                        }
                    }
                    _ => {
                        let (a, b) = match unit {
                            1 => nav::word_at(&w.d, h.pos),
                            3 => nav::sentence_at(&w.d, h.pos),
                            _ => nav::para_bounds(&w.d, h.pos),
                        };
                        let back = h.pos.s == base.0.s && (h.pos.b, h.pos.o) < (base.0.b, base.0.o);
                        if back {
                            w.set_cur(base.1, false);
                            w.set_cur(a, true);
                        } else {
                            w.set_cur(base.0, false);
                            w.set_cur(b, true);
                        }
                    }
                }
            }
            edge_scroll(st, ui, p);
        }
        Drag::Handle { end } => {
            if let Some((_, _, _, h)) = hit_at(w, p - Vec2::new(0.0, 24.0)) {
                let (a, b) = w.sel();
                let fixed = if end { if w.cur == b { a } else { b } } else if w.cur == b { b } else { a };
                if fixed.s == h.pos.s && h.pos != fixed {
                    w.set_cur(fixed, false);
                    w.set_cur(h.pos, true);
                    st.drag = Some(Drag::Handle { end: true });
                }
            }
            edge_scroll(st, ui, p);
        }
        Drag::Move { id, start, moving, base, as_char } => {
            if !moving && (p - start).length() < 3.0 {
                return;
            }
            let mut base = base;
            if !moving {
                w.begin(Edit::Other, now);
                if !as_char {
                    base = to_from(w, id);
                    for m in group_mates(w, id) {
                        to_from(w, m);
                    }
                }
            }
            if let (false, Some((bx, by))) = (as_char, base) {
                let dv = (p - start) / k;
                let alt = w.d.frames.get(&id).map(|f| [f.x, f.y, f.w, f.h]);
                let (snap, g) = (w.opts.grid_snap && !mods.alt, w.opts.grid_size.max(2.0));
                if let Some(f) = w.d.frames.get_mut(&id) {
                    f.x = bx + dv.x;
                    f.y = by + dv.y;
                    // am Raster einrasten (Alt hält es zurück)
                    if snap {
                        f.x = (f.x / g).round() * g;
                        f.y = (f.y / g).round() * g;
                    }
                }
                if let (Some(alt), Some(f)) = (alt, w.d.frames.get(&id)) {
                    let neu = [f.x, f.y, f.w, f.h];
                    if !group_mates(w, id).is_empty() {
                        frames::group_follow(&mut w.d, id, alt, neu);
                    }
                }
                w.changed(now);
                w.reveal = false;
            }
            st.drag = Some(Drag::Move { id, start, moving: true, base, as_char });
        }
        Drag::Resize { id, h, start, r0, base, begun } => {
            let Some(f) = w.d.frames.get(&id).cloned() else { return };
            let mut base = base;
            if !begun {
                w.begin(Edit::Other, now);
                base = to_from(w, id);
            }
            // Verschiebung im (ungedrehten) Rahmen
            let dv = (p - start) / k;
            let (s, co) = (-f.rot).to_radians().sin_cos();
            let (dx, dy) = (dv.x * co - dv.y * s, dv.x * s + dv.y * co);
            let (mut x0, mut y0, mut x1, mut y1) = (r0.x, r0.y, r0.right(), r0.bottom());
            let (left, right, top, bottom) = (matches!(h, 0 | 3 | 7), matches!(h, 1 | 2 | 5), matches!(h, 0 | 1 | 4), matches!(h, 2 | 3 | 6));
            if left {
                x0 = (x0 + dx).min(x1 - 6.0);
            }
            if right {
                x1 = (x1 + dx).max(x0 + 6.0);
            }
            if top {
                y0 = (y0 + dy).min(y1 - 6.0);
            }
            if bottom {
                y1 = (y1 + dy).max(y0 + 6.0);
            }
            let (mut nw, mut nh) = (x1 - x0, y1 - y0);
            if h < 4 && (f.keep_ratio || mods.shift) && r0.h > 0.1 {
                let ratio = r0.w / r0.h;
                if (nw / r0.w.max(0.1)) > (nh / r0.h) {
                    nh = nw / ratio;
                } else {
                    nw = nh * ratio;
                }
                if left {
                    x0 = x1 - nw;
                }
                if top {
                    y0 = y1 - nh;
                }
            }
            let mates = if begun { Vec::new() } else { group_mates(w, id) };
            for m in &mates {
                to_from(w, *m);
            }
            let alt = [f.x, f.y, f.w, f.h];
            frames::resize(&mut w.d, id, nw, nh);
            if let Some((bx, by)) = base {
                if let Some(f) = w.d.frames.get_mut(&id) {
                    f.x = bx + (x0 - r0.x);
                    f.y = by + (y0 - r0.y);
                }
            }
            if !group_mates(w, id).is_empty() {
                if let Some(f) = w.d.frames.get(&id) {
                    let neu = [f.x, f.y, f.w, f.h];
                    frames::group_follow(&mut w.d, id, alt, neu);
                }
            }
            w.changed(now);
            w.reveal = false;
            st.drag = Some(Drag::Resize { id, h, start, r0, base, begun: true });
        }
        Drag::Rotate { id, c: cen, rot0, a0, begun } => {
            if !begun {
                w.begin(Edit::Other, now);
                st.drag = Some(Drag::Rotate { id, c: cen, rot0, a0, begun: true });
            }
            let mut r = rot0 + ((p - cen).angle() - a0).to_degrees();
            if mods.shift {
                r = (r / 15.0).round() * 15.0;
            }
            let r = r.rem_euclid(360.0);
            if let Some(f) = w.d.frames.get_mut(&id) {
                f.rot = if (r - 360.0).abs() < 0.01 { 0.0 } else { r };
            }
            w.changed(now);
            w.reveal = false;
        }
        Drag::Crop { id, h, start, crop0, w: fw, h0, begun } => {
            if !begun {
                w.begin(Edit::Other, now);
                st.drag = Some(Drag::Crop { id, h, start, crop0, w: fw, h0, begun: true });
            }
            let dv = (p - start) / k;
            let (vw, vh) = ((1.0 - crop0[0] - crop0[2]).max(0.01), (1.0 - crop0[1] - crop0[3]).max(0.01));
            let (fx, fy) = (dv.x / fw.max(1.0) * vw, dv.y / h0.max(1.0) * vh);
            let mut cr = crop0;
            if matches!(h, 0 | 3 | 7) {
                cr[0] = crop0[0] + fx;
            }
            if matches!(h, 1 | 2 | 5) {
                cr[2] = crop0[2] - fx;
            }
            if matches!(h, 0 | 1 | 4) {
                cr[1] = crop0[1] + fy;
            }
            if matches!(h, 2 | 3 | 6) {
                cr[3] = crop0[3] - fy;
            }
            for v in cr.iter_mut() {
                *v = v.clamp(0.0, 0.95);
            }
            if cr[0] + cr[2] > 0.95 || cr[1] + cr[3] > 0.95 {
                return;
            }
            if let Some(FrameKind::Image(im)) = w.d.frames.get_mut(&id).map(|f| &mut f.kind) {
                im.crop = cr;
            }
            w.changed(now);
            w.reveal = false;
        }
        Drag::Block { page, x, y } => {
            if let Some((pg2, x2, y2, _)) = hit_at(w, p) {
                if pg2 == page {
                    w.set_block(Block { page, x0: x, y0: y, x1: x2, y1: y2 });
                }
            }
            edge_scroll(st, ui, p);
        }
        Drag::DropText { start, moving, .. } => {
            if !moving && (p - start).length() < 4.0 {
                return;
            }
            if let Some((_, _, _, h)) = hit_at(w, p) {
                w.zu.drop = Some(h.pos);
            }
            st.drag = Some(Drag::DropText { start, moving: true, copy: mods.command });
            ui.ctx().request_repaint();
            edge_scroll(st, ui, p);
        }
        Drag::Ctl { pos, start, mode, w0, h0, moving } => {
            let target = if mode == 0 { hit_at(w, p).map(|(_, _, _, h)| h.pos) } else { None };
            st.drag = Some(super::forms::drag_ctl(w, (pos, start, mode, w0, h0, moving), p, target, k, now));
            ui.ctx().request_repaint();
        }
        Drag::Col { story, b, edge, last } => {
            let (_, x, _) = w.geo.to_page(p);
            if (x - last).abs() > 0.05 {
                table::move_col_edge(&mut w.d, story, b, edge, x - last);
                w.changed(now);
                w.reveal = false;
                st.drag = Some(Drag::Col { story, b, edge, last: x });
            }
        }
        Drag::Row { story, b, r, top } => {
            let (_, _, y) = w.geo.to_page(p);
            table::set_row_height(&mut w.d, story, b, r, RowHeight::AtLeast((y - top).max(6.0)));
            w.changed(now);
            w.reveal = false;
        }
        Drag::Draw { .. } => ui.ctx().request_repaint(),
        Drag::Adj { id } => {
            let (_, x, _) = w.geo.to_page(p);
            w.adj_set(id, x);
            w.relayout();
        }
        Drag::PolyHandle => {
            let (_, x, y) = w.geo.to_page(p);
            w.poly_drag(x, y);
        }
        Drag::Node { id, idx, which } => {
            let (_, x, y) = w.geo.to_page(p);
            w.node_move(id, idx, which, x, y);
            w.relayout();
        }
    }
}

/// Beim Markieren am Rand weiter rollen.
fn edge_scroll(st: &mut State, ui: &egui::Ui, p: Pos2) {
    let r = ui.clip_rect();
    let mut d = Vec2::ZERO;
    if p.y > r.max.y - 24.0 {
        d.y = 14.0;
    } else if p.y < r.min.y + 24.0 {
        d.y = -14.0;
    }
    if p.x > r.max.x - 16.0 {
        d.x = 12.0;
    } else if p.x < r.min.x + 16.0 {
        d.x = -12.0;
    }
    if d != Vec2::ZERO {
        st.scroll_by += d;
        ui.ctx().request_repaint();
    }
}

/// Ziehen beendet.
fn drag_end(w: &mut Writer, st: &mut State, sh: &mut Shared, d: Drag, p: Option<Pos2>, now: f64) {
    let _ = st;
    match d {
        Drag::Text { .. } | Drag::Handle { .. } => {
            if w.brush.is_some() {
                w.apply_brush(now);
            }
        }
        Drag::Move { id, moving: true, as_char: true, .. } => {
            if let Some((_, _, _, h)) = p.and_then(|p| hit_at(w, p)) {
                let to = h.pos;
                let ok = frames::move_anchor(&mut w.d, id, to);
                w.changed(now);
                if !ok {
                    sh.toast("Hierhin lässt sich das Objekt nicht verschieben");
                }
                w.select_frame(id);
            }
        }
        Drag::DropText { start, moving, copy } => {
            w.zu.drop = None;
            let target = p.and_then(|p| hit_at(w, p)).map(|(_, _, _, h)| h.pos);
            match (moving, target) {
                (true, Some(t)) => {
                    if !w.move_text(t, copy, now) {
                        sh.toast("Hierhin lässt sich der Text nicht ziehen");
                    }
                }
                _ => {
                    // nur geklickt: Schreibmarke dorthin
                    if let Some((_, _, _, h)) = hit_at(w, start) {
                        w.set_cur(h.pos, false);
                    }
                }
            }
        }
        Drag::Ctl { mode: 0, moving: true, .. } => {
            w.zu.drop = None;
            if let Some(t) = p.and_then(|p| hit_at(w, p)).map(|(_, _, _, h)| h.pos) {
                if !w.move_text(t, false, now) {
                    sh.toast("Hierhin lässt sich das Steuerelement nicht ziehen");
                }
            }
        }
        Drag::Ctl { .. } => w.zu.drop = None,
        Drag::Block { .. } => {}
        Drag::Node { .. } | Drag::Adj { .. } => w.changed(now),
        Drag::Draw { page, x, y, start } => {
            let Some(tool) = w.draw_tool.take() else { return };
            let p = p.unwrap_or(start);
            let (_, x2, y2) = w.geo.to_page(p);
            let (x0, y0) = (x.min(x2), y.min(y2));
            let (dw, dh) = ((x2 - x).abs(), (y2 - y).abs());
            let big = dw > 4.0 && dh > 4.0;
            let Some(h) = w.layout().hit(page, x, y) else { return };
            // am Absatz verankern
            let pos = Pos { o: 0, ..h.pos };
            w.begin(Edit::Other, now);
            let textbox = matches!(tool, DrawTool::TextBox);
            let fid = match tool {
                DrawTool::Frame => frames::insert_frame(&mut w.d, pos, Frame { w: if big { dw } else { 113.4 }, h: if big { dh } else { 56.7 }, anchor: Anchor::Para, ..Default::default() }),
                DrawTool::TextBox => frames::insert_textbox(&mut w.d, pos, if big { dw } else { 0.0 }, if big { dh } else { 0.0 }),
                DrawTool::Shape(kind) => frames::insert_shape(&mut w.d, pos, kind),
                DrawTool::Poly { .. } => 0,
            };
            if fid == 0 {
                w.changed(now);
                return;
            }
            if let Some(f) = w.d.frames.get_mut(&fid) {
                if big {
                    f.w = dw;
                    f.h = dh;
                }
                f.anchor = Anchor::Para;
                f.halign = HAlign::From;
                f.valign = VAlignF::From;
                f.x = 0.0;
                f.y = 0.0;
            }
            w.relayout();
            if let Some((_, fb)) = w.layout().frame_box(fid) {
                let r = fb.r;
                if let Some(f) = w.d.frames.get_mut(&fid) {
                    f.x = x0 - r.x;
                    f.y = y0 - r.y;
                }
            }
            w.changed(now);
            // ein Textfeld wird gleich beschrieben, alles andere bleibt gewählt
            match w.d.frames.get(&fid).and_then(|f| f.story()).filter(|s| textbox && *s != 0) {
                Some(s) => {
                    let p = owndraw_core::ownwrite::nav::story_start(&w.d, s);
                    w.set_cur(p, false);
                }
                None => w.select_frame(fid),
            }
        }
        _ => {}
    }
}

/// Gummiband beim Aufziehen und Umriss beim Verschieben eines Zeichen-Objekts.
fn ghost(w: &Writer, st: &State, ui: &egui::Ui) {
    let pal = style::pal();
    let Some(p) = ui.input(|i| i.pointer.interact_pos()) else { return };
    let pt = ui.painter_at(ui.clip_rect());
    let dashed = |r: Rect| {
        let q = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        pt.extend(egui::Shape::dashed_line(&q, Stroke::new(1.5, c(pal.accent)), 5.0, 3.0));
    };
    // Polygon/Kurve im Entstehen und Knoten beim Bearbeiten
    if !w.poly.is_empty() {
        if let Some(pr) = w.geo.pages.get(w.poly_page) {
            let k = w.geo.k;
            let scr = |x: f32, y: f32| pr.min + Vec2::new(x, y) * k;
            let mut pts: Vec<Pos2> = w.poly.iter().map(|n| scr(n.x, n.y)).collect();
            pts.push(p);
            pt.add(egui::Shape::line(pts, Stroke::new(1.5, c(pal.accent))));
            for (i, n) in w.poly.iter().enumerate() {
                let q = scr(n.x, n.y);
                pt.circle(q, if i == 0 { 5.0 } else { 3.5 }, c(0xFFFFFFFF), Stroke::new(1.5, c(pal.accent)));
                if n.has_handles() {
                    pt.line_segment([q, scr(n.x + n.ox, n.y + n.oy)], Stroke::new(1.0, c(pal.accent)));
                    pt.circle_filled(scr(n.x + n.ox, n.y + n.oy), 2.5, c(pal.accent));
                }
            }
        }
    }
    if let Some((_, pi, (hx, hy))) = w.adj_handle() {
        if let Some(pr) = w.geo.pages.get(pi) {
            let q = pr.min + Vec2::new(hx, hy) * w.geo.k;
            pt.add(egui::Shape::convex_polygon(vec![q + Vec2::new(0.0, -6.0), q + Vec2::new(6.0, 0.0), q + Vec2::new(0.0, 6.0), q + Vec2::new(-6.0, 0.0)], c(0xFFFACC15), Stroke::new(1.0, c(0xFF92400E))));
        }
    }
    if let Some((id, sel)) = w.edit_pts.filter(|(id, _)| w.sel_frame() == Some(*id)) {
        if let Some((pi, pts)) = w.node_points(id) {
            if let Some(pr) = w.geo.pages.get(pi) {
                let k = w.geo.k;
                let scr = |q: (f32, f32)| pr.min + Vec2::new(q.0, q.1) * k;
                for (i, n) in pts.iter().enumerate() {
                    let q = scr(n[0]);
                    if i == sel {
                        for h in [n[1], n[2]] {
                            if h != n[0] {
                                pt.line_segment([q, scr(h)], Stroke::new(1.0, c(pal.accent)));
                                pt.circle(scr(h), 3.5, c(pal.accent), Stroke::new(1.0, c(0xFFFFFFFF)));
                            }
                        }
                    }
                    let r = Rect::from_center_size(q, Vec2::splat(if i == sel { 9.0 } else { 7.0 }));
                    pt.rect(r, egui::CornerRadius::ZERO, if i == sel { c(pal.accent) } else { c(0xFFFFFFFF) }, Stroke::new(1.5, c(pal.accent)), egui::StrokeKind::Inside);
                }
            }
        }
    }
    match &st.drag {
        Some(Drag::Draw { start, .. }) => {
            let r = Rect::from_two_pos(*start, p);
            pt.rect_filled(r, egui::CornerRadius::ZERO, c((pal.accent & 0x00FF_FFFF) | 0x22 << 24));
            dashed(r);
        }
        Some(Drag::Move { id, start, moving: true, as_char: true, .. }) => {
            if let Some((pi, fb)) = w.lay().frame_box(*id) {
                if let Some(pr) = w.geo.pages.get(pi) {
                    let r = Rect::from_min_size(pr.min + Vec2::new(fb.r.x, fb.r.y) * w.geo.k, Vec2::new(fb.r.w, fb.r.h) * w.geo.k);
                    dashed(r.translate(p - *start));
                }
            }
        }
        _ => {}
    }
}

/// Tastatur und IME, wenn die Ansicht den Fokus hat.
fn keys(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let now = sh.now;
    let events = ui.input(|i| i.events.clone());
    for ev in events {
        match ev {
            Event::Text(t) => {
                let t: String = t.chars().filter(|c| !c.is_control()).collect();
                if !t.is_empty() {
                    w.type_text(&t, now);
                }
            }
            Event::Paste(s) => {
                if std::mem::take(&mut w.paste_plain) {
                    w.paste_plain(&s, now);
                } else {
                    w.paste_text(&s, now);
                }
            }
            Event::Copy => w.run(Cmd::Copy, sh, &ctx),
            Event::Cut => w.run(Cmd::Cut, sh, &ctx),
            Event::Ime(e) => w.ime(&e, now),
            Event::Key { key, pressed: true, modifiers, .. } => {
                w.key(key, modifiers, sh, &ctx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use owndraw_core::ownwrite::{Para, Section, Story, BODY};

    fn app() -> (tempfile::TempDir, crate::app::App) {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        (dir, app)
    }

    fn writer(paras: &[(&str, &str)]) -> Writer {
        let mut w = Writer::open(crate::ui::ownwrite::demo::sample(false), None);
        w.d.stories.insert(BODY, Story::from_paras(paras.iter().map(|(s, t)| Para::with_text(s, t)).collect()));
        w.set_cur(Pos::body(0, 0), false);
        w
    }

    #[test]
    fn link_spruenge_auf_ueberschrift_kennung_und_textmarke() {
        let (_dir, mut app) = app();
        let sh = &mut app.sh;
        let mut w = writer(&[("Standard", "Vorn"), ("Überschrift 1", "Ziel"), ("Standard", "Text hier")]);
        w.d.story_mut(BODY).para_mut(2).unwrap().id = 77;
        notes::insert_bookmark(&mut w.d, Pos::body(2, 0), Pos::body(2, 4), "marke");
        open_link(&mut w, sh, "#|Ziel");
        assert_eq!(w.cur.b, 1);
        w.set_cur(Pos::body(0, 0), false);
        open_link(&mut w, sh, "#p77");
        assert_eq!(w.cur.b, 2);
        w.set_cur(Pos::body(0, 0), false);
        open_link(&mut w, sh, "#marke");
        assert_eq!(w.cur.b, 2);
        w.set_cur(Pos::body(0, 0), false);
        open_link(&mut w, sh, "#fehlt");
        assert_eq!(w.cur.b, 0);
    }

    #[test]
    fn klick_auf_platzhalter_und_eingabeliste() {
        let (_dir, mut app) = app();
        let sh = &mut app.sh;
        let ctx = egui::Context::default();
        let mut w = writer(&[("Standard", "Name: ")]);
        w.set_cur(Pos::body(0, 6), false);
        w.insert_field(Field::Placeholder { hint: "Name".into(), kind: PlaceholderKind::Text }, 1.0);
        assert!(click_field(&mut w, sh, &ctx, Pos::body(0, 6), Pos2::ZERO, false));
        assert_eq!(w.sel(), (Pos::body(0, 6), Pos::body(0, 7)));
        // Tippen ersetzt den Platzhalter
        w.type_text("Eva", 2.0);
        assert_eq!(w.d.para(Pos::body(0, 0)).unwrap().text(), "Name: Eva");
        // Eingabeliste merkt sich die Stelle für die Auswahl
        w.set_cur(Pos::body(0, 0), false);
        w.insert_field(Field::DropDown { name: String::new(), items: vec!["a".into(), "b".into()], value: String::new() }, 3.0);
        assert!(click_field(&mut w, sh, &ctx, Pos::body(0, 0), Pos2::ZERO, false));
        assert!(ctx.data(|d| d.get_temp::<(u32, usize, usize, f32, f32)>(egui::Id::unique("w-dropdown"))).is_some());
        // beim Lesen keine Auswahl
        assert!(!click_field(&mut w, sh, &ctx, Pos::body(0, 0), Pos2::ZERO, true));
    }

    #[test]
    fn geschuetzter_bereich_nimmt_aenderung_zurueck() {
        let mut w = writer(&[("Standard", "frei"), ("Standard", "geschützt"), ("Standard", "frei")]);
        w.d.story_mut(BODY).para_mut(1).unwrap().sec = 9;
        w.d.sections.insert(9, Section { name: "Vertrag".into(), protect: true, ..Default::default() });
        w.set_cur(Pos::body(1, 3), false);
        w.type_text("x", 1.0);
        assert_eq!(w.d.para(Pos::body(1, 0)).unwrap().text(), "geschützt");
        assert!(w.prot_hint.take().is_some_and(|m| m.contains("Vertrag")));
        // außerhalb geht es
        w.set_cur(Pos::body(0, 4), false);
        w.type_text("!", 2.0);
        assert_eq!(w.d.para(Pos::body(0, 0)).unwrap().text().to_lowercase(), "frei!");
        // Rückgängig nach einer Änderung im Bereich, die erlaubt war (Verzeichnis aktualisieren)
        w.prot_ok = true;
        let p = Pos::body(1, 0);
        w.apply(3.0, |d| d.para_mut(p).unwrap().insert(0, "A", &Default::default()));
        assert!(w.d.para(p).unwrap().text().starts_with('A'));
        w.undo(4.0);
        assert_eq!(w.d.para(p).unwrap().text(), "geschützt");
    }
}
