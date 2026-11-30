//! Druck- und PDF-Dialoge: „Drucken“ (Seitenbereich, Exemplare, mehrere Seiten je Blatt, Broschüre, Kommentare) und die
//! PDF-Optionen (Seiten, Bildqualität, Lesezeichen, Verknüpfungen, Kommentare, Formularfelder, Ansicht beim Öffnen,
//! PDF/A, Tagged PDF, eingebettete Schriften und Kennwortschutz).

use super::*;
use owndraw_core::export::pdfv::{PdfLayout, PdfZoom};
use files::{ExportOpts, PrintJob};
use owndraw_core::ownwrite::pdfout::CommentsOut;
use owndraw_core::ownwrite::printing::{self, CommentPrint, Parity, Plan};

/// Welche Seiten gedruckt werden.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Range {
    All,
    Current,
    Pages,
    Selection,
}

/// Dialog „Drucken“.
pub struct PrintDlg {
    range: Range,
    pages: String,
    parity: Parity,
    copies: i32,
    reverse: bool,
    per_sheet: u8,
    booklet: bool,
    comments: CommentPrint,
    hidden: bool,
    placeholders: bool,
    final_draft: bool,
    /// Installierte Drucker (leer = keine Liste vom System) und Standarddrucker.
    printers: Vec<String>,
    default_printer: Option<String>,
    total: usize,
    has_comments: bool,
    err: String,
    scanned: bool,
}

impl PrintDlg {
    /// Druckerliste vom System lesen (beim Öffnen und auf Wunsch).
    fn scan(&mut self, sh: &Shared) {
        self.printers = sh.platform.printers();
        self.default_printer = sh.platform.default_printer();
    }

    pub fn new(w: &mut Writer) -> Self {
        let total = w.layout().pages.len().max(1);
        PrintDlg {
            range: if w.has_text_sel() { Range::Selection } else { Range::All },
            pages: String::new(),
            // Vorgaben aus den Optionen (Drucken): nur ungerade/gerade Seiten, Endfassung
            parity: match w.opts.print_pages {
                1 => Parity::Odd,
                2 => Parity::Even,
                _ => Parity::All,
            },
            copies: 1,
            reverse: false,
            per_sheet: 1,
            booklet: false,
            comments: CommentPrint::None,
            hidden: false,
            placeholders: false,
            final_draft: w.opts.print_final,
            printers: Vec::new(),
            default_printer: None,
            total,
            has_comments: !w.d.comments.is_empty(),
            err: String::new(),
            scanned: false,
        }
    }

    /// Seiten (ab 0) laut Bereichswahl; leer = alle.
    fn page_list(&self, w: &mut Writer) -> Result<Vec<usize>, String> {
        Ok(match self.range {
            Range::All => Vec::new(),
            Range::Current => vec![w.cur_page()],
            Range::Pages => {
                if self.pages.trim().is_empty() {
                    return Err("Bitte Seiten angeben, z. B. „1-3,5“.".into());
                }
                printing::parse_pages(&self.pages, self.total)?
            }
            Range::Selection => {
                let (a, b) = w.sel();
                let lay = w.layout();
                let (pa, pb) = (lay.page_of(a), lay.page_of(b));
                (pa.min(pb)..=pa.max(pb)).collect()
            }
        })
    }

    fn plan(&self, w: &mut Writer) -> Result<Plan, String> {
        Ok(Plan { pages: self.page_list(w)?, parity: self.parity, copies: self.copies.clamp(1, 99) as u32, reverse: self.reverse, per_sheet: if self.booklet { 2 } else { self.per_sheet }, booklet: self.booklet })
    }
}

impl Dialog for PrintDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let has_sel = w.has_text_sel();
        if self.range == Range::Selection && !has_sel {
            self.range = Range::All;
        }
        let sheets = match self.plan(w) {
            Ok(p) => {
                self.err.clear();
                Some(printing::sheets(self.total, &p).len())
            }
            Err(e) => {
                self.err = e;
                None
            }
        };
        if !self.scanned {
            self.scanned = true;
            self.scan(sh);
        }
        let can_pick = sh.platform.can_pick_printer();
        let mut rescan = false;
        let done = widgets::Dlg::new("w-print", "Drucken").width(540.0).ok("Drucken").enter_ok(false).ok_enabled(sheets.is_some()).show(ctx, |ui| {
            widgets::group(ui, "Seiten", |ui| {
                widgets::radio(ui, &mut self.range, Range::All, &format!("Alle Seiten ({})", self.total));
                widgets::radio(ui, &mut self.range, Range::Current, "Aktuelle Seite");
                ui.horizontal(|ui| {
                    widgets::radio(ui, &mut self.range, Range::Pages, "Seiten");
                    ui.add_enabled_ui(self.range == Range::Pages, |ui| widgets::text(ui, &mut self.pages, "z. B. 1-3,5"));
                });
                ui.add_enabled_ui(has_sel, |ui| widgets::radio(ui, &mut self.range, Range::Selection, "Auswahl (die Seiten, auf denen sie liegt)"));
                widgets::row(ui, "Welche", |ui| widgets::combo(ui, "print-parity", &mut self.parity, &[(Parity::All, "Alle Seiten"), (Parity::Odd, "Nur ungerade Seiten"), (Parity::Even, "Nur gerade Seiten")]));
                if !self.err.is_empty() {
                    ui.label(RichText::new(&self.err).size(fs::SMALL).color(c(pal().danger_text)));
                }
            });
            if can_pick {
                widgets::group(ui, "Drucker", |ui| {
                    let mut items: Vec<String> = vec![String::new()];
                    items.extend(self.printers.iter().cloned());
                    if !items.contains(&w.opts.print_printer) {
                        items.push(w.opts.print_printer.clone());
                    }
                    let std = self.default_printer.clone().map_or("Standarddrucker".to_string(), |d| format!("Standarddrucker ({d})"));
                    let mut at = items.iter().position(|i| *i == w.opts.print_printer).unwrap_or(0);
                    let labels: Vec<(usize, &str)> = items.iter().enumerate().map(|(n, i)| (n, if i.is_empty() { std.as_str() } else { i.as_str() })).collect();
                    if widgets::row(ui, "Drucker", |ui| widgets::combo(ui, "print-printer", &mut at, &labels)) {
                        w.opts.print_printer = items[at].clone();
                    }
                    if self.printers.is_empty() {
                        widgets::hint(ui, "Das System meldet keine Drucker; gedruckt wird auf dem Standarddrucker.");
                    }
                    if ui.button("Druckerliste aktualisieren").clicked() {
                        rescan = true;
                    }
                    widgets::row(ui, "Beidseitig", |ui| widgets::combo(ui, "print-duplex", &mut w.opts.print_duplex, &[(0u8, "Vorgabe des Druckers"), (1, "Einseitig"), (2, "Beidseitig, lange Kante wenden"), (3, "Beidseitig, kurze Kante wenden")]));
                    widgets::row(ui, "Farbe", |ui| widgets::combo(ui, "print-color", &mut w.opts.print_color, &[(0u8, "Vorgabe des Druckers"), (1, "Farbe"), (2, "Graustufen")]));
                    widgets::hint(ui, "Der Papierschacht kommt aus der Seitenvorlage (Format ▸ Seite ▸ Papierschacht).");
                });
            }
            widgets::group(ui, "Exemplare", |ui| {
                widgets::row(ui, "Anzahl", |ui| widgets::int(ui, &mut self.copies, 1..=99));
                widgets::check(ui, &mut self.reverse, "Umgekehrte Reihenfolge (letzte Seite zuerst)");
            });
            widgets::group(ui, "Layout", |ui| {
                ui.add_enabled_ui(!self.booklet, |ui| {
                    widgets::row(ui, "Seiten je Blatt", |ui| widgets::combo(ui, "print-nup", &mut self.per_sheet, &[(1u8, "1"), (2, "2"), (4, "4"), (6, "6"), (9, "9"), (16, "16")]))
                });
                widgets::check(ui, &mut self.booklet, "Broschüre (zwei Seiten je Blatt, zum Falten)");
                widgets::hint(ui, "Bei der Broschüre erst alle Vorderseiten drucken, dann das Papier wenden und die Rückseiten drucken.");
            });
            widgets::group(ui, "Inhalt", |ui| {
                ui.add_enabled_ui(self.has_comments, |ui| {
                    widgets::row(ui, "Kommentare", |ui| widgets::combo(ui, "print-comments", &mut self.comments, &[(CommentPrint::None, "Nicht drucken"), (CommentPrint::Margin, "Am Rand"), (CommentPrint::End, "Am Ende des Dokuments")]))
                });
                widgets::check(ui, &mut self.hidden, "Ausgeblendeten Text mitdrucken");
                widgets::check(ui, &mut self.placeholders, "Platzhalter-Felder mitdrucken");
                widgets::check(ui, &mut self.final_draft, "Änderungen als Endfassung drucken (ohne Markierungen)");
            });
            if let Some(n) = sheets {
                dim(ui, &format!("{} {} werden gedruckt.", n, if n == 1 { "Blatt" } else { "Blätter" }));
            }
        });
        if rescan {
            self.scan(sh);
        }
        match done {
            widgets::Done::Ok => {
                if let Ok(plan) = self.plan(w) {
                    use owndraw_core::ownwrite::printers::{ColorMode, Duplex, PrintProps};
                    let props = PrintProps {
                        printer: w.opts.print_printer.clone(),
                        tray: String::new(),
                        duplex: match w.opts.print_duplex {
                            1 => Duplex::Off,
                            2 => Duplex::LongEdge,
                            3 => Duplex::ShortEdge,
                            _ => Duplex::Default,
                        },
                        color: match w.opts.print_color {
                            1 => ColorMode::Color,
                            2 => ColorMode::Gray,
                            _ => ColorMode::Default,
                        },
                    };
                    w.opts.save(sh);
                    let job = PrintJob { plan, comments: self.comments, hidden: self.hidden, placeholders: self.placeholders, final_draft: self.final_draft, props };
                    files::print_job(w, sh, &job);
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Optionen des PDF-Exports; gemeinsam für den Dialog „PDF-Export“ und das Fenster „Exportieren“.
pub fn pdf_options(ui: &mut egui::Ui, xo: &mut ExportOpts, pages: usize, has_comments: bool, has_forms: bool) {
    let o = &mut xo.pdf;
    widgets::group(ui, "Seiten", |ui| {
        widgets::row(ui, "Seitenbereich", |ui| widgets::text(ui, &mut xo.pdf_range, &format!("alle ({pages}), oder z. B. 1-3,5")));
    });
    widgets::group(ui, "Bilder", |ui| {
        let mut lossy = o.jpeg > 0;
        if widgets::check(ui, &mut lossy, "Als JPEG komprimieren (kleinere Datei)") {
            o.jpeg = if lossy { 85 } else { 0 };
        }
        if lossy {
            let mut q = o.jpeg as i32;
            widgets::row(ui, "Qualität", |ui| widgets::int(ui, &mut q, 1..=100));
            o.jpeg = q.clamp(1, 100) as u8;
        }
        let mut dpi = o.max_dpi as i32;
        let mut limit = o.max_dpi > 0;
        if widgets::check(ui, &mut limit, "Auflösung der Bilder begrenzen") {
            dpi = if limit { 300 } else { 0 };
        }
        if limit {
            widgets::row(ui, "Höchstens (dpi)", |ui| widgets::int(ui, &mut dpi, 36..=1200));
        }
        o.max_dpi = if limit { dpi.clamp(36, 1200) as u32 } else { 0 };
    });
    widgets::group(ui, "Inhalt", |ui| {
        widgets::check(ui, &mut o.bookmarks, "Lesezeichen aus Überschriften");
        widgets::check(ui, &mut o.links, "Verknüpfungen und Querverweise als PDF-Links");
        ui.add_enabled_ui(has_forms || o.forms, |ui| widgets::check(ui, &mut o.forms, "Formularfelder als PDF-Formular"));
        ui.add_enabled_ui(has_comments, |ui| {
            widgets::row(ui, "Kommentare", |ui| {
                widgets::combo(ui, "pdf-comments", &mut o.comments, &[(CommentsOut::None, "Nicht exportieren"), (CommentsOut::Annot, "Als PDF-Anmerkungen"), (CommentsOut::Margin, "Als Randnotizen"), (CommentsOut::End, "Am Ende des Dokuments")])
            })
        });
    });
    widgets::group(ui, "Beim Öffnen", |ui| {
        let mut first = o.first_page.max(1) as i32;
        widgets::row(ui, "Erste Seite", |ui| widgets::int(ui, &mut first, 1..=pages.max(1) as i32));
        o.first_page = first.max(1) as usize;
        widgets::row(ui, "Vergrößerung", |ui| widgets::combo(ui, "pdf-zoom", &mut o.zoom, &[(PdfZoom::Standard, "Vorgabe des Betrachters"), (PdfZoom::FitPage, "Ganze Seite"), (PdfZoom::FitWidth, "Seitenbreite"), (PdfZoom::Percent(100.0), "100 %")]));
        widgets::row(ui, "Seitenlayout", |ui| {
            widgets::combo(ui, "pdf-layout", &mut o.layout, &[(PdfLayout::Standard, "Vorgabe des Betrachters"), (PdfLayout::Single, "Einzelne Seite"), (PdfLayout::Continuous, "Fortlaufend"), (PdfLayout::TwoLeft, "Zwei Spalten"), (PdfLayout::TwoRight, "Zwei Spalten, wie ein Buch")])
        });
        widgets::check(ui, &mut o.show_outline, "Lesezeichen-Leiste anzeigen");
        widgets::check(ui, &mut o.fit_window, "Fenster an die Seite anpassen");
    });
    widgets::group(ui, "Archiv und Barrierefreiheit", |ui| {
        widgets::check(ui, &mut o.pdfa, "PDF/A-2b (für die Langzeitarchivierung)");
        widgets::check(ui, &mut o.tagged, "Tagged PDF (Struktur für Vorlesehilfen: Überschriften, Absätze, Tabellen, Bilder mit Alternativtext)");
        widgets::check(ui, &mut o.embed_fonts, "Schriften einbetten (Text bleibt im PDF markier- und durchsuchbar)");
        if !o.embed_fonts {
            widgets::hint(ui, "Ohne eingebettete Schriften wird Text als Umriss gezeichnet: sieht überall gleich aus, lässt sich aber nicht kopieren.");
        }
    });
    widgets::group(ui, "Sicherheit", |ui| {
        if o.pdfa {
            widgets::hint(ui, "PDF/A erlaubt keinen Kennwortschutz. Schalte PDF/A aus, um ein Kennwort zu setzen.");
            return;
        }
        super::pw_field(ui, "Kennwort zum Öffnen", &mut o.user_pw, "leer = ohne Kennwort");
        super::pw_field(ui, "Kennwort für Rechte", &mut o.owner_pw, "leer = wie zum Öffnen");
        if !o.user_pw.is_empty() || !o.owner_pw.is_empty() {
            widgets::check(ui, &mut o.allow_print, "Drucken erlauben");
            widgets::check(ui, &mut o.allow_copy, "Kopieren von Text und Bildern erlauben");
            widgets::check(ui, &mut o.allow_modify, "Ändern erlauben");
            widgets::check(ui, &mut o.allow_annot, "Kommentare und Formulare erlauben");
            widgets::hint(ui, "Verschlüsselt mit AES-128. Die Kennwörter werden nicht gespeichert.");
        }
    });
}

/// Dialog „Als PDF exportieren“ mit allen PDF-Optionen.
pub struct PdfOptDlg {
    pages: usize,
    has_comments: bool,
    has_forms: bool,
}

impl PdfOptDlg {
    pub fn new(w: &mut Writer) -> Self {
        let pages = w.layout().pages.len().max(1);
        PdfOptDlg { pages, has_comments: !w.d.comments.is_empty(), has_forms: has_forms(w) }
    }
}

/// Gibt es Formularfelder im Dokument?
pub fn has_forms(w: &Writer) -> bool {
    w.d.reading_order().iter().any(|(s, k)| w.d.story(*s).para(*k).is_some_and(|p| p.runs.iter().any(|r| matches!(r.a.inl, Some(owndraw_core::ownwrite::Inline::Control(_))))))
}

impl Dialog for PdfOptDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut xo = w.zu.xo.clone();
        let bad = !xo.pdf_range.trim().is_empty() && printing::parse_pages(&xo.pdf_range, self.pages).is_err();
        let done = widgets::Dlg::new("w-pdfopt", "Als PDF exportieren").width(560.0).ok("Exportieren …").enter_ok(false).ok_enabled(!bad).show(ctx, |ui| {
            pdf_options(ui, &mut xo, self.pages, self.has_comments, self.has_forms);
            if bad {
                ui.label(RichText::new("Der Seitenbereich ist ungültig.").size(fs::SMALL).color(c(pal().danger_text)));
            }
        });
        w.zu.xo = xo;
        match done {
            widgets::Done::Ok => {
                files::pick_export(w, sh, files::TextFmt::Pdf);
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
    fn druckdialog_plan_aus_eingaben() {
        let mut w = Writer::open(super::super::super::super::demo::sample(true), None);
        let mut d = PrintDlg::new(&mut w);
        d.range = Range::Pages;
        d.pages = "1".into();
        d.copies = 2;
        d.reverse = true;
        let p = d.plan(&mut w).expect("Plan");
        assert_eq!(p.pages, vec![0]);
        assert_eq!(p.copies, 2);
        assert!(p.reverse);
        d.pages = "0".into();
        assert!(d.plan(&mut w).is_err());
        d.pages = "99".into();
        assert!(d.plan(&mut w).is_err(), "Seite hinter dem Ende");
        d.range = Range::Current;
        assert_eq!(d.plan(&mut w).unwrap().pages.len(), 1);
        d.booklet = true;
        assert_eq!(d.plan(&mut w).unwrap().per_sheet, 2);
    }
}
