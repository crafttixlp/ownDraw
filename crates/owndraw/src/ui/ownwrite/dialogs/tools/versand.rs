//! Dialoge zu Senden und Auswerten: „E-Mail senden“, „AutoAbstract“, „HTML-Dokument erzeugen“,
//! „Kommentare eines Autors löschen“ und „Änderungskommentar“.

use super::*;
use files::{Pick, TextFmt};
use owndraw_core::ownwrite::{abstracts, lists, notes, track};

// ---------------------------------------------------------------- E-Mail

/// Dialog „Senden: E-Mail“: Empfänger, Betreff und Format des Anhangs.
pub struct SendMailDlg {
    to: String,
    subject: String,
    fmt: TextFmt,
}

impl SendMailDlg {
    pub fn new(w: &Writer) -> Self {
        SendMailDlg { to: String::new(), subject: w.name().to_string(), fmt: TextFmt::Pdf }
    }
}

impl Dialog for SendMailDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-sendmail", "Dokument per E-Mail senden").width(520.0).ok("Senden").show(ctx, |ui| {
            widgets::row(ui, "An", |ui| widgets::text(ui, &mut self.to, "Empfänger (optional)"));
            widgets::row(ui, "Betreff", |ui| widgets::text(ui, &mut self.subject, "Betreff"));
            widgets::group(ui, "Anhang", |ui| {
                for f in [TextFmt::Odt, TextFmt::Docx, TextFmt::Pdf].into_iter().filter(|f| !f.locked()) {
                    widgets::radio(ui, &mut self.fmt, f, f.label());
                }
            });
            widgets::hint(ui, "Das Dokument wird an das Teilen-Menü des Systems oder an dein Mailprogramm übergeben. Kann dein System keine Anhänge übergeben, öffnet sich eine leere Mail und der Speicherort der Datei wird angezeigt.");
        });
        match done {
            widgets::Done::Ok => {
                files::send_mail(w, sh, self.fmt, &self.to, &self.subject);
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- AutoAbstract

/// Dialog „AutoAbstract“: Überschriften bis zu einer Ebene mit den ersten Absätzen darunter.
pub struct AutoAbstractDlg {
    levels: i32,
    paras: i32,
    to_clip: bool,
}

impl Default for AutoAbstractDlg {
    fn default() -> Self {
        AutoAbstractDlg { levels: 3, paras: 1, to_clip: false }
    }
}

impl Dialog for AutoAbstractDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let max_level = lists::headings(&w.d).iter().map(|h| h.1).max().unwrap_or(1).max(1) as i32;
        let done = widgets::Dlg::new("w-autoabstract", "AutoAbstract").width(480.0).ok("Erzeugen").show(ctx, |ui| {
            widgets::row(ui, "Überschriftenebenen", |ui| widgets::int(ui, &mut self.levels, 1..=10));
            widgets::row(ui, "Absätze je Ebene", |ui| widgets::int(ui, &mut self.paras, 0..=20));
            widgets::group(ui, "Ergebnis", |ui| {
                widgets::radio(ui, &mut self.to_clip, false, "Als neues Dokument öffnen");
                widgets::radio(ui, &mut self.to_clip, true, "In die Zwischenablage kopieren");
            });
            widgets::hint(ui, &format!("Dein Dokument hat Überschriften bis Ebene {max_level}. Mit 0 Absätzen entsteht nur die Gliederung."));
        });
        match done {
            widgets::Done::Ok => {
                let d = abstracts::auto_abstract(&w.d, self.levels.clamp(1, 10) as u8, self.paras.max(0) as usize);
                if self.to_clip {
                    ctx.copy_text(owndraw_core::ownwrite::io::text::export_text(&d));
                    sh.toast("AutoAbstract in die Zwischenablage kopiert");
                } else {
                    let name = format!("{} (Abstract)", w.name());
                    files::new_from_doc(sh, d, w.doc.images.files.clone(), &name);
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- HTML-Dokument aus Kapiteln

/// Dialog „HTML-Dokument erzeugen“: eine HTML-Datei je Kapitel, zusammen als ZIP.
pub struct HtmlDocsDlg {
    level: i32,
}

impl Default for HtmlDocsDlg {
    fn default() -> Self {
        HtmlDocsDlg { level: 1 }
    }
}

impl Dialog for HtmlDocsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let n = owndraw_core::ownwrite::io::web::split_chapters(&w.d, self.level.clamp(1, 9) as u8).len();
        let done = widgets::Dlg::new("w-htmldocs", "HTML-Dokument erzeugen").width(480.0).ok("Speichern …").show(ctx, |ui| {
            widgets::row(ui, "Neue Datei ab Überschrift-Ebene", |ui| widgets::int(ui, &mut self.level, 1..=9));
            dim(ui, &format!("Ergibt {} {} samt Inhaltsverzeichnis (ZIP).", n, if n == 1 { "Kapitel" } else { "Kapitel" }));
            widgets::hint(ui, "Jedes Kapitel wird eine eigene HTML-Datei; Bilder liegen daneben. Eine Startseite verlinkt alle Kapitel.");
        });
        match done {
            widgets::Done::Ok => {
                let level = self.level.clamp(1, 9) as u8;
                sh.reqs.push(crate::app::Req::PickSave {
                    purpose: crate::app::PickPurpose::Writer(Pick::HtmlDocs(level)),
                    name: format!("{} (HTML).zip", crate::app::safe_file_name(w.name())),
                    kind: crate::platform::FileKind::Zip,
                });
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Kommentare eines Autors löschen

/// Dialog: alle Kommentare eines Autors löschen.
pub struct DeleteByAuthorDlg {
    author: String,
}

impl DeleteByAuthorDlg {
    pub fn new(w: &Writer) -> Self {
        let authors = notes::comment_authors(&w.d);
        let author = if authors.contains(&w.author) { w.author.clone() } else { authors.first().cloned().unwrap_or_default() };
        DeleteByAuthorDlg { author }
    }
}

impl Dialog for DeleteByAuthorDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let authors = notes::comment_authors(&w.d);
        let n = w.d.comments.iter().filter(|c| c.author == self.author).count();
        let done = widgets::Dlg::new("w-delbyauthor", "Kommentare eines Autors löschen").width(460.0).ok("Löschen").ok_enabled(n > 0).show(ctx, |ui| {
            widgets::row(ui, "Autor", |ui| widgets::combo_str(ui, "delby-author", &mut self.author, &authors, 0.0));
            dim(ui, &format!("{} {} werden samt Antworten gelöscht.", n, if n == 1 { "Kommentar" } else { "Kommentare" }));
        });
        match done {
            widgets::Done::Ok => {
                let who = self.author.clone();
                let k = w.apply(sh.now, |d| notes::delete_comments_by(d, &who));
                sh.toast(&format!("{k} Kommentare gelöscht"));
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Änderungskommentar

/// Dialog „Änderungskommentar“: Begründung zur Änderung an der Schreibmarke bzw. in der Auswahl.
pub struct RevCommentDlg {
    rev: u32,
    text: String,
    what: String,
}

impl RevCommentDlg {
    /// `None`, wenn an der Stelle keine Änderung ist.
    pub fn new(w: &Writer) -> Option<Self> {
        let ch = track::change_at(&w.d, if w.has_text_sel() { w.sel().0 } else { w.cur })?;
        Some(RevCommentDlg { rev: ch.rev, text: track::rev_comment(&w.d, ch.rev), what: ch.text })
    }
}

impl Dialog for RevCommentDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-revcomment", "Änderungskommentar").width(500.0).ok("Speichern").enter_ok(false).show(ctx, |ui| {
            let t = self.what.replace('\n', " ");
            dim(ui, &format!("Änderung: {}", if t.trim().is_empty() { "(Absatzwechsel oder Format)" } else { t.trim() }));
            widgets::text_multi(ui, &mut self.text, "Warum wurde das geändert?", 4);
        });
        match done {
            widgets::Done::Ok => {
                let (rev, text) = (self.rev, self.text.clone());
                w.apply(sh.now, |d| track::set_rev_comment(d, rev, &text));
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autor_loeschen_zaehlt_kommentare() {
        let w = Writer::open(super::super::super::super::demo::sample(true), None);
        let d = DeleteByAuthorDlg::new(&w);
        let n = w.d.comments.iter().filter(|c| c.author == d.author).count();
        assert!(n > 0 || w.d.comments.is_empty());
    }

    #[test]
    fn aenderungskommentar_ohne_aenderung_gibt_keinen_dialog() {
        let w = Writer::open(super::super::super::super::demo::sample(false), None);
        assert!(RevCommentDlg::new(&w).is_none() || !w.d.revs.is_empty());
    }
}
