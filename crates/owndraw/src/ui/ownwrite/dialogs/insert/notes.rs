//! Fuß-/Endnote und Kommentar.

use super::super::super::ops::author;
use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Edit, Writer};
use super::{caption, now_iso, snippet, width};
use crate::app::Shared;
use crate::style::{c, fs, pal};
use owndraw_core::ownwrite::numbering::Numbers;
use owndraw_core::ownwrite::{notes, richtext, Pos};

/// Dialog „Fuß- oder Endnote“ (einfügen) bzw. „Fuß-/Endnote bearbeiten“.
pub struct NoteDlg {
    edit: bool,
    id: u32,
    end: bool,
    auto: bool,
    label: String,
}

impl NoteDlg {
    /// `edit`: Note an der Schreibmarke ändern, sonst neue einfügen.
    pub fn new(w: &Writer, edit: bool) -> NoteDlg {
        let mut d = NoteDlg { edit, id: 0, end: false, auto: true, label: String::new() };
        if edit {
            if let Some(id) = w.cur_note() {
                d.load(w, id);
            }
        }
        d
    }

    fn load(&mut self, w: &Writer, id: u32) {
        if let Some(n) = w.d.notes.get(&id) {
            self.id = id;
            self.end = n.end;
            self.auto = n.label.is_empty();
            self.label = n.label.clone();
        }
    }

    /// Schreibt die Änderungen an der bearbeiteten Note.
    fn save(&self, w: &mut Writer, now: f64) {
        let (id, end, label) = (self.id, self.end, if self.auto { String::new() } else { self.label.clone() });
        w.apply(now, |d| {
            if let Some(n) = d.notes.get_mut(&id) {
                n.label = label;
                if n.end != end {
                    notes::convert_note(d, id, end);
                }
            }
        });
    }

    /// Springt zur vorigen/nächsten Note derselben Art.
    fn step(&mut self, w: &mut Writer, dir: i32) {
        let order = notes::notes_in_order(&w.d, self.end);
        let Some(i) = order.iter().position(|x| *x == self.id) else { return };
        let j = i as i32 + dir;
        if j < 0 || j as usize >= order.len() {
            return;
        }
        let id = order[j as usize];
        if let Some(a) = notes::note_anchor(&w.d, id) {
            w.goto(Pos::new(a.s, a.b, a.o + 1));
            self.load(w, id);
        }
    }
}

impl Dialog for NoteDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let extra: &[&str] = if self.edit { &["Vorherige", "Nächste"] } else { &[] };
        let ok_enabled = self.auto || !self.label.trim().is_empty();
        let shown = if self.edit { Numbers::new(&w.d).note(self.id) } else { String::new() };
        let r = widgets::Dlg::new("w-note", if self.edit { "Fuß-/Endnote bearbeiten" } else { "Fuß- oder Endnote" }).width(width(ctx, 440.0)).ok(if self.edit { "Übernehmen" } else { "Einfügen" }).extra(extra).ok_enabled(ok_enabled).show(ctx, |ui| {
            widgets::group(ui, "Nummerierung", |ui| {
                widgets::radio(ui, &mut self.auto, true, "Automatisch");
                widgets::radio(ui, &mut self.auto, false, "Eigenes Zeichen");
                if !self.auto {
                    widgets::row(ui, "Zeichen", |ui| widgets::text(ui, &mut self.label, "z. B. * oder †"));
                }
                if self.edit && self.auto {
                    caption(ui, &format!("Angezeigt wird: {shown}"));
                }
            });
            widgets::group(ui, "Art", |ui| {
                widgets::radio(ui, &mut self.end, false, "Fußnote (unten auf der Seite)");
                widgets::radio(ui, &mut self.end, true, "Endnote (am Ende des Dokuments)");
            });
        });
        match r {
            Done::Ok => {
                if self.edit {
                    self.save(w, sh.now);
                } else {
                    let label = if self.auto { String::new() } else { self.label.trim().to_string() };
                    w.begin(Edit::Other, sh.now);
                    let at = if w.has_text_sel() { w.sel().1 } else { w.sel().0 };
                    let (id, p) = notes::insert_note(&mut w.d, at, self.end, &label);
                    if id == 0 {
                        sh.toast("Hier kann keine Note stehen.");
                    }
                    w.set_cur(p, false);
                    w.changed(sh.now);
                }
                false
            }
            Done::Extra(i) => {
                self.save(w, sh.now);
                self.step(w, if i == 0 { -1 } else { 1 });
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

/// „TT.MM.JJJJ HH:MM“ aus „JJJJ-MM-TTTHH:MM“.
fn show_time(t: &str) -> String {
    match (t.get(0..4), t.get(5..7), t.get(8..10), t.get(11..16)) {
        (Some(y), Some(m), Some(d), Some(hm)) => format!("{d}.{m}.{y} {hm}"),
        _ => t.to_string(),
    }
}

/// Dialog „Kommentar“ (neu, bearbeiten) bzw. Antwort.
pub struct CommentDlg {
    reply: bool,
    id: Option<u32>,
    text: String,
    author: String,
    time: String,
    /// Markierung im Eingabefeld (Zeichenstellen).
    sel: (usize, usize),
}

impl CommentDlg {
    /// `reply`: Antwort auf den Kommentar an der Schreibmarke.
    pub fn new(w: &Writer, sh: &Shared, reply: bool) -> CommentDlg {
        let id = w.cur_comment();
        let mut d = CommentDlg { reply, id: if reply { id } else { None }, text: String::new(), author: author(sh), time: now_iso(), sel: (0, 0) };
        if !reply {
            if let Some(id) = id {
                d.id = Some(id);
                d.text = w.d.comments.iter().find(|x| x.id == id).map(|x| x.text.clone()).unwrap_or_default();
            }
        }
        d
    }
}

impl Dialog for CommentDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let editing = !self.reply && self.id.is_some();
        let (title, ok) = if self.reply { ("Antworten", "Antworten") } else if editing { ("Kommentar bearbeiten", "Speichern") } else { ("Kommentar", "Einfügen") };
        let orig = if self.reply { self.id.and_then(|id| w.d.comments.iter().find(|x| x.id == id)).cloned() } else { None };
        let sel_text = if !self.reply && !editing && w.has_text_sel() { snippet(&owndraw_core::ownwrite::edit::text_of(&w.d, w.sel().0, w.sel().1), 60) } else { String::new() };
        let enabled = !self.text.trim().is_empty();
        let r = widgets::Dlg::new("w-comment", title).width(width(ctx, 480.0)).ok(ok).ok_enabled(enabled).enter_ok(false).show(ctx, |ui| {
            if let Some(o) = &orig {
                widgets::group(ui, "Ursprünglicher Kommentar", |ui| {
                    ui.label(egui::RichText::new(format!("{} · {}", o.author, show_time(&o.time))).size(fs::SMALL).color(c(pal().dim)));
                    widgets::rich_label(ui, &o.text, fs::BODY, c(pal().text));
                    for r in &o.replies {
                        ui.add_space(4.0);
                        ui.label(egui::RichText::new(format!("{} · {}", r.author, show_time(&r.time))).size(fs::SMALL).color(c(pal().dim)));
                        widgets::rich_label(ui, &r.text, fs::BODY, c(pal().text));
                    }
                });
            }
            if !sel_text.is_empty() {
                widgets::group(ui, "Bezieht sich auf", |ui| {
                    caption(ui, &format!("„{sel_text}“"));
                });
            }
            widgets::group(ui, if self.reply { "Deine Antwort" } else { "Kommentar" }, |ui| {
                let r = widgets::text_multi(ui, &mut self.text, if self.reply { "Deine Antwort …" } else { "Dein Kommentar …" }, 5);
                if !r.has_focus() && self.text.is_empty() {
                    r.request_focus();
                }
                // Auszeichnung der markierten Stelle: fett, kursiv, unterstrichen
                let sel = egui::text_edit::TextEditState::load(ui.ctx(), r.id).and_then(|st| st.cursor.char_range()).map(|cr| (cr.primary.index.0, cr.secondary.index.0));
                if let Some(s) = sel {
                    self.sel = s;
                }
                ui.horizontal(|ui| {
                    for (label, kind) in [("Fett", 0u8), ("Kursiv", 1), ("Unterstrichen", 2)] {
                        if crate::style::outline_btn(ui, label, 30.0).clicked() {
                            let (a, b) = (richtext::plain_index(&self.text, self.sel.0.min(self.sel.1)), richtext::plain_index(&self.text, self.sel.0.max(self.sel.1)));
                            self.text = richtext::toggle(&self.text, a, b, kind);
                        }
                    }
                });
                caption(ui, "Markierten Text auszeichnen: erscheint als [b]fett[/b], [i]kursiv[/i], [u]unterstrichen[/u] und wird im Kommentar so angezeigt.");
                caption(ui, &format!("{} · {}", self.author, show_time(&self.time)));
            });
        });
        match r {
            Done::Ok => {
                let (a, b) = w.sel();
                let (text, au, time, id) = (self.text.trim().to_string(), self.author.clone(), self.time.clone(), self.id);
                let reply = self.reply;
                w.apply(sh.now, |d| match id {
                    Some(id) if reply => notes::reply(d, id, &au, &time, &text),
                    Some(id) => notes::edit_comment(d, id, &text),
                    None => {
                        notes::add_comment(d, a, b, &au, &time, &text);
                    }
                });
                if !reply && id.is_none() {
                    w.view.show_comments = true;
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}
