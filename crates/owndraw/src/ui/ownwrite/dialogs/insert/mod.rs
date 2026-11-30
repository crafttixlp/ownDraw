//! Dialoge „Einfügen und Verweise“: Hyperlink, Textmarke, Querverweis, Sonderzeichen, Fuß-/Endnote, Verzeichnisse,
//! Literatur, Feldbefehle, Kommentar, Seriendruckfeld.

mod auto;
mod cite;
mod fields;
mod index;
mod link;
mod notes;
mod refs;
mod special;

use super::super::widgets;
use super::super::{Cmd, Dialog, Writer};
use crate::app::Shared;
use crate::style::{c, fs, pal};
pub use auto::auto_caption;
pub use cite::GlobalSourcesDlg;
use egui::Ui;
use owndraw_core::ownwrite::numbering::Numbers;
use owndraw_core::ownwrite::Inline;

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    match c {
        Cmd::Link | Cmd::EditLink => Some(Box::new(link::LinkDlg::new(w, c == Cmd::EditLink))),
        Cmd::Bookmark => Some(Box::new(link::BookmarkDlg::new(w))),
        Cmd::CrossRef => Some(Box::new(refs::CrossRefDlg::new(w))),
        Cmd::Special => Some(Box::new(special::SpecialDlg::new(w, sh))),
        Cmd::NoteDialog => Some(Box::new(notes::NoteDlg::new(w, false))),
        Cmd::EditNote => match w.cur_note() {
            Some(_) => Some(Box::new(notes::NoteDlg::new(w, true))),
            None => {
                sh.toast("Hier steht keine Fuß- oder Endnote.");
                None
            }
        },
        Cmd::Comment => Some(Box::new(notes::CommentDlg::new(w, sh, false))),
        Cmd::CommentEdit => match w.cur_comment() {
            Some(_) => Some(Box::new(notes::CommentDlg::new(w, sh, false))),
            None => {
                sh.toast("Hier steht kein Kommentar.");
                None
            }
        },
        Cmd::CommentReply => match w.cur_comment() {
            Some(_) => Some(Box::new(notes::CommentDlg::new(w, sh, true))),
            None => {
                sh.toast("Hier steht kein Kommentar.");
                None
            }
        },
        Cmd::Index => Some(Box::new(index::IndexDlg::new(w))),
        Cmd::IndexMark => Some(Box::new(index::IndexMarkDlg::new(w, false))),
        Cmd::EditIndexMark => match w.inline_near() {
            Some((_, Inline::IndexMark { .. })) => Some(Box::new(index::IndexMarkDlg::new(w, true))),
            _ => {
                sh.toast("Hier steht kein Verzeichniseintrag.");
                None
            }
        },
        Cmd::Cite => Some(Box::new(cite::CiteDlg::new(w))),
        Cmd::Sources => Some(Box::new(cite::SourcesDlg::new(w))),
        Cmd::Fields => Some(Box::new(fields::FieldsDlg::new(w, false))),
        Cmd::EditField => match w.inline_near() {
            Some((_, Inline::Field(_))) => Some(Box::new(fields::FieldsDlg::new(w, true))),
            _ => {
                sh.toast("Hier steht kein Feldbefehl.");
                None
            }
        },
        Cmd::MergeField => Some(Box::new(fields::MergeFieldDlg::new(w))),
        Cmd::EditCite => match cite::EditCiteDlg::new(w) {
            Some(d) => Some(Box::new(d)),
            None => {
                sh.toast("Hier steht kein Literaturverweis.");
                None
            }
        },
        Cmd::AutoCaption => Some(Box::new(auto::AutoCaptionDlg::new(w, sh))),
        _ => None,
    }
}

/// Dialogbreite: gewünschte Breite, am Handy die ganze Bildschirmbreite.
pub(super) fn width(ctx: &egui::Context, want: f32) -> f32 {
    if super::super::narrow(ctx) {
        ctx.content_rect().width()
    } else {
        want
    }
}

/// Aktuelle Zeit als „JJJJ-MM-TTTHH:MM“ (Format der Kommentare).
pub(super) fn now_iso() -> String {
    crate::session::rfc3339_now().chars().take(16).collect()
}

/// Text auf `n` Zeichen kürzen (einzeilig, mit „…“).
pub(super) fn snippet(s: &str, n: usize) -> String {
    let one: String = s.chars().map(|ch| if ch.is_control() || ch == owndraw_core::ownwrite::OBJ { ' ' } else { ch }).collect();
    let one = one.trim();
    if one.chars().count() > n {
        format!("{}…", one.chars().take(n).collect::<String>().trim_end())
    } else {
        one.to_string()
    }
}

/// Eine Überschrift des Haupttexts (Block, Ebene, Nummer, Text).
pub(super) struct Head {
    pub b: usize,
    pub level: u8,
    pub number: String,
    pub text: String,
}

/// Alle Überschriften des Haupttexts.
pub(super) fn headings(w: &Writer) -> Vec<Head> {
    Numbers::new(&w.d).headings().iter().map(|h| Head { b: h.b, level: h.level, number: h.number.clone(), text: h.text.clone() }).collect()
}

/// Überschrift als Listenzeile („2.1  Text“, eingerückt nach Ebene).
pub(super) fn head_label(h: &Head) -> String {
    let ind = "   ".repeat(h.level.saturating_sub(1).min(4) as usize);
    if h.number.is_empty() {
        format!("{ind}{}", snippet(&h.text, 60))
    } else {
        format!("{ind}{}  {}", h.number, snippet(&h.text, 60))
    }
}

/// Auswahlliste mit Suchfeld darüber. `sel` zeigt in `items`; Rückgabe: (Auswahl geändert, Doppelklick).
pub(super) fn pick_list(ui: &mut Ui, id: &str, items: &[String], sel: &mut Option<usize>, filter: &mut String, height: f32) -> (bool, bool) {
    widgets::text(ui, filter, "Suchen …");
    let q = filter.to_lowercase();
    let idx: Vec<usize> = items.iter().enumerate().filter(|(_, s)| q.is_empty() || s.to_lowercase().contains(&q)).map(|(i, _)| i).collect();
    let labels: Vec<String> = idx.iter().map(|&i| items[i].clone()).collect();
    let mut cur = sel.and_then(|s| idx.iter().position(|&i| i == s)).unwrap_or(usize::MAX);
    let (ch, dbl) = widgets::list_box(ui, id, &labels, &mut cur, height);
    if ch || dbl {
        *sel = idx.get(cur).copied();
    }
    if labels.is_empty() {
        widgets::hint(ui, if items.is_empty() { "Noch nichts vorhanden." } else { "Nichts gefunden." });
    }
    (ch, dbl)
}

/// Kleine Beschriftung über einem Feld.
pub(super) fn caption(ui: &mut Ui, s: &str) {
    ui.label(egui::RichText::new(s).size(fs::SMALL).color(c(pal().dim)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::ownwrite::demo;
    use owndraw_core::ownwrite::{notes, Field, Pos};

    #[test]
    fn dialoge_oeffnen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let sh = &mut app.sh;
        let mut w = Writer::open(demo::sample(true), None);
        let ctx = egui::Context::default();
        w.d.sources.push(owndraw_core::ownwrite::Source { id: 1, key: "Mül20".into(), author: "Anna Müller".into(), title: "Hausbau".into(), ..Default::default() });
        w.d.merge = Some(owndraw_core::ownwrite::MergeData { head: vec!["Name".into()], rows: vec![vec!["Eva".into()]], ..Default::default() });
        notes::insert_index_mark(&mut w.d, Pos::body(1, 2), "Brücke", "", "", 0);
        notes::insert_bookmark(&mut w.d, Pos::body(1, 0), Pos::body(1, 5), "Anfang");
        w.set_cur(Pos::body(1, 3), false);
        w.insert_field(Field::PageNumber { offset: 0 }, 1.0);
        let all = [Cmd::Link, Cmd::EditLink, Cmd::Bookmark, Cmd::CrossRef, Cmd::Special, Cmd::NoteDialog, Cmd::EditNote, Cmd::Index, Cmd::IndexMark, Cmd::EditIndexMark, Cmd::Cite, Cmd::Sources, Cmd::Fields, Cmd::EditField, Cmd::Comment, Cmd::CommentReply, Cmd::MergeField, Cmd::AutoCaption, Cmd::UserData];
        let mut shown = 0;
        for cmd in all {
            let Some(mut d) = open(cmd, &mut w, sh) else { continue };
            for _ in 0..2 {
                let mut out_ = ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1000.0, 700.0))), ..Default::default() }, |ui| {
                    d.show(ui.ctx(), &mut w, sh);
                });
                out_.textures_delta.clear();
            }
            shown += 1;
        }
        assert!(shown >= 10, "nur {shown} Dialoge geöffnet");
    }
}
