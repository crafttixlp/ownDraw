//! Schwärzen: Auswahl oder Treffer einer Wortliste in einer Kopie des Dokuments durch Blöcke ersetzen.
//! Die Kopie enthält den Text nicht mehr (auch nicht im PDF-Export).

use super::*;
use owndraw_core::ownwrite::redact;

/// „Schwärzen“: die Auswahl in einer Kopie schwärzen.
pub struct RedactDlg {
    scrub: bool,
}

impl RedactDlg {
    pub fn new() -> Self {
        RedactDlg { scrub: true }
    }
}

impl Dialog for RedactDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let has = w.has_text_sel();
        let done = widgets::Dlg::new("w-redact", "Schwärzen").width(help_width(ctx, 480.0)).ok("Geschwärzte Kopie erstellen").cancel("Abbrechen").ok_enabled(has).show(ctx, |ui| {
            dim(ui, "Der markierte Text wird in einer Kopie durch schwarze Blöcke ersetzt; das Original bleibt unverändert.");
            if !has {
                widgets::hint(ui, "Markiere zuerst den Text, der geschwärzt werden soll.");
            }
            widgets::check(ui, &mut self.scrub, "Kommentare, Versionen und Änderungen aus der Kopie entfernen");
            widgets::hint(ui, "Die Kopie lässt sich anschließend als PDF exportieren; der geschwärzte Text ist darin nicht mehr enthalten.");
        });
        if matches!(done, widgets::Done::Ok) {
            let (a, b) = w.sel();
            let mut d = w.d.clone();
            let n = redact::redact_range(&mut d, a, b);
            if self.scrub {
                redact::scrub(&mut d);
            }
            files::new_from_doc(sh, d, w.doc.images.files.clone(), &format!("{} (geschwärzt)", w.name()));
            sh.toast(&format!("{n} Zeichen geschwärzt."));
            return false;
        }
        matches!(done, widgets::Done::Open)
    }
}

/// „Automatisch schwärzen“: Wortliste oder regulärer Ausdruck.
pub struct RedactAutoDlg {
    words: String,
    regex: bool,
    case: bool,
    scrub: bool,
}

impl RedactAutoDlg {
    pub fn new() -> Self {
        RedactAutoDlg { words: String::new(), regex: false, case: false, scrub: true }
    }
}

impl Dialog for RedactAutoDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ok = !self.words.trim().is_empty();
        let done = widgets::Dlg::new("w-redact-auto", "Automatisch schwärzen").width(help_width(ctx, 480.0)).ok("Geschwärzte Kopie erstellen").cancel("Abbrechen").ok_enabled(ok).show(ctx, |ui| {
            dim(ui, if self.regex { "Regulärer Ausdruck" } else { "Wortliste (ein Begriff je Zeile)" });
            widgets::text_multi(ui, &mut self.words, "", 6);
            widgets::check(ui, &mut self.regex, "Als regulären Ausdruck behandeln");
            widgets::check(ui, &mut self.case, "Groß-/Kleinschreibung beachten");
            widgets::check(ui, &mut self.scrub, "Kommentare, Versionen und Änderungen aus der Kopie entfernen");
        });
        if matches!(done, widgets::Done::Ok) {
            let mut d = w.d.clone();
            let n = redact::redact_pattern(&mut d, &self.words, self.regex, self.case);
            if self.scrub {
                redact::scrub(&mut d);
            }
            files::new_from_doc(sh, d, w.doc.images.files.clone(), &format!("{} (geschwärzt)", w.name()));
            sh.toast(&format!("{n} Treffer geschwärzt."));
            return false;
        }
        matches!(done, widgets::Done::Open)
    }
}
