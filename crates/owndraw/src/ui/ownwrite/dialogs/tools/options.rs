//! Dialog „OwnWrite-Optionen“ (Extras ▸ OwnWrite-Optionen): Ansicht, Formatierungshilfen, Grundschriften, Drucken,
//! Tabelle, Änderungen, Vergleichen, AutoKorrektur, Benutzerdaten, Laden und Speichern.

use super::*;
use crate::ui::ownwrite::opts::{Opts, BASE_FONTS};

/// Karte „Benutzerdaten“.
pub const USER_PAGE: usize = 8;

const PAGES: [&str; 17] = ["Ansicht", "Formatierungshilfen", "Grundschriften", "Drucken", "Tabelle", "Änderungen", "Vergleichen", "AutoKorrektur", "Benutzerdaten", "Laden und Speichern", "Raster", "Farben", "Kompatibilität", "Sicherheit", "Barrierefreiheit", "Sprache", "Schriftarten"];

/// Sprachen für Dokumente und Gebietsschemas.
const LANGS: [(&str, &str); 8] = [("de-DE", "Deutsch (Deutschland)"), ("de-AT", "Deutsch (Österreich)"), ("de-CH", "Deutsch (Schweiz)"), ("en-GB", "Englisch (Vereinigtes Königreich)"), ("en-US", "Englisch (USA)"), ("fr-FR", "Französisch"), ("es-ES", "Spanisch"), ("it-IT", "Italienisch")];

fn dw(ctx: &egui::Context, w: f32) -> f32 {
    w.min(ctx.content_rect().width() - 24.0)
}

pub struct OptionsDlg {
    o: Opts,
    page: usize,
    /// Grundschriften auf dieses Dokument anwenden.
    apply_fonts: bool,
    /// Danach die AutoKorrektur-Optionen öffnen.
    open_ac: bool,
    track_col: Option<u32>,
    /// Anwendungsfarben als Auswahl: Textbegrenzung, Feldschattierung, Kommentare.
    cols: [Option<u32>; 3],
    /// Sprache auch auf dieses Dokument anwenden.
    apply_lang: bool,
    /// Dialog, der aus einer Karte heraus geöffnet werden soll (Neues Zertifikat); die Optionen werden vorher übernommen.
    next: Option<Box<dyn Dialog>>,
}

impl OptionsDlg {
    pub fn new(w: &Writer) -> Self {
        let o = w.opts.clone();
        let track_col = (o.track_color != 0).then_some(o.track_color);
        let cols = [(o.col_bounds != 0).then_some(o.col_bounds), (o.col_fields != 0).then_some(o.col_fields), (o.col_comment != 0).then_some(o.col_comment)];
        OptionsDlg { o, page: 0, apply_fonts: false, open_ac: false, track_col, cols, apply_lang: false, next: None }
    }

    /// Mit dieser Karte öffnen.
    pub fn at(mut self, page: usize) -> Self {
        self.page = page.min(PAGES.len() - 1);
        self
    }
}

impl Dialog for OptionsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-options", "OwnWrite-Optionen").width(dw(ctx, 620.0)).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, n) in PAGES.iter().enumerate() {
                    if style::chip(ui, n, self.page == i, 28.0).clicked() {
                        self.page = i;
                    }
                }
            });
            ui.add_space(sp::XS);
            let o = &mut self.o;
            match self.page {
                0 => {
                    widgets::group(ui, "Maßeinheit", |ui| {
                        let items: Vec<(u8, &str)> = vec![(0, "Zentimeter (cm)"), (1, "Millimeter (mm)"), (2, "Zoll (in)"), (3, "Punkt (pt)")];
                        widgets::row(ui, "Einheit der Lineale und Maßfelder", |ui| widgets::combo(ui, "w-opt-unit", &mut o.unit, &items));
                    });
                    widgets::group(ui, "Bedienung", |ui| {
                        widgets::check(ui, &mut o.guides, "Hilfslinien beim Verschieben von Objekten");
                        widgets::check(ui, &mut o.direct_cursor, "Direkt-Cursor: Klick in leeren Bereich setzt Text dort (mit Tabulatoren und Absätzen)");
                        widgets::check(ui, &mut o.word_complete, "Wortergänzung: Vorschlag beim Tippen, grau hinter der Schreibmarke");
                    });
                    widgets::group(ui, "Wortergänzung", |ui| {
                        ui.add_enabled_ui(o.word_complete, |ui| {
                            let mut mn = o.wc_min as i32;
                            widgets::row(ui, "Mindestlänge des Wortanfangs", |ui| {
                                if widgets::int(ui, &mut mn, 2..=10).changed() {
                                    o.wc_min = mn.clamp(2, 10) as u32;
                                }
                            });
                            let mut cnt = o.wc_count as i32;
                            widgets::row(ui, "Anzahl der Vorschläge", |ui| {
                                if widgets::int(ui, &mut cnt, 1..=9).changed() {
                                    o.wc_count = cnt.clamp(1, 9) as u32;
                                }
                            });
                            let acc: Vec<(u8, &str)> = vec![(0, "Eingabetaste"), (1, "Tabulator"), (2, "Eingabetaste oder Tabulator")];
                            widgets::row(ui, "Vorschlag annehmen mit", |ui| widgets::combo(ui, "w-opt-wc-acc", &mut o.wc_accept, &acc));
                            widgets::check(ui, &mut o.wc_collect, "Wörter sammeln (auch aus anderen Dokumenten dieser Sitzung)");
                            if ui.button("Gesammelte Wörter löschen").clicked() {
                                super::super::super::extra::clear_collected_words();
                            }
                            widgets::hint(ui, "Bei mehreren Vorschlägen wechselt Alt+Pfeil unten/oben zwischen ihnen.");
                        });
                    });
                }
                1 => widgets::group(ui, "Diese Zeichen zeigt „Formatierungszeichen“ an", |ui| {
                    widgets::check(ui, &mut o.mk_spaces, "Leerzeichen (Punkte)");
                    widgets::check(ui, &mut o.mk_tabs, "Tabulatoren (Pfeile)");
                    widgets::check(ui, &mut o.mk_paras, "Absatzende (¶)");
                    widgets::check(ui, &mut o.mk_breaks, "Zeilenumbrüche");
                }),
                2 => widgets::group(ui, "Grundschriften für neue Dokumente", |ui| {
                    for (i, (name, _)) in BASE_FONTS.iter().enumerate() {
                        if let Some(f) = o.fonts.get_mut(i) {
                            widgets::row(ui, name, |ui| {
                                ui.horizontal(|ui| {
                                    widgets::font_combo(ui, &format!("w-opt-font{i}"), &mut f.name, 170.0);
                                    if i != 1 {
                                        let mut s = f.size;
                                        if widgets::size_combo(ui, &format!("w-opt-size{i}"), &mut s, 64.0) {
                                            f.size = s;
                                        }
                                    }
                                });
                            });
                        }
                    }
                    widgets::hint(ui, "Leer lassen = Vorgabe des Programms. Die Schriften gelten für neue, leere Dokumente; die Größe der Überschriften bleibt je Ebene.");
                    widgets::check(ui, &mut self.apply_fonts, "Auch auf dieses Dokument anwenden");
                }),
                3 => widgets::group(ui, "Drucken", |ui| {
                    let items: Vec<(u8, &str)> = vec![(0, "Alle Seiten"), (1, "Nur ungerade Seiten"), (2, "Nur gerade Seiten")];
                    widgets::row(ui, "Seiten", |ui| widgets::combo(ui, "w-opt-pp", &mut o.print_pages, &items));
                    widgets::check(ui, &mut o.print_final, "Änderungen als Endfassung drucken (ohne Markierungen)");
                }),
                4 => widgets::group(ui, "Neue Tabellen", |ui| {
                    widgets::check(ui, &mut o.tbl_header, "Erste Zeile als Kopfzeile");
                    widgets::check(ui, &mut o.tbl_borders, "Mit Rahmenlinien");
                    widgets::check(ui, &mut o.tbl_numbers, "Zahlenerkennung: Zahlen in Zellen rechtsbündig ausrichten");
                }),
                5 => widgets::group(ui, "Darstellung aufgezeichneter Änderungen", |ui| {
                    let mut by_author = self.track_col.is_none();
                    if widgets::radio(ui, &mut by_author, true, "Eine Farbe je Autor") {
                        self.track_col = None;
                    }
                    if widgets::radio(ui, &mut by_author, false, "Eine feste Farbe für alle") && self.track_col.is_none() {
                        self.track_col = Some(0xFFC2410C);
                    }
                    if self.track_col.is_some() {
                        widgets::row(ui, "Farbe", |ui| widgets::color_btn(ui, "w-opt-trk", &mut self.track_col, "Je Autor"));
                    }
                }),
                6 => widgets::group(ui, "Dokumente vergleichen", |ui| {
                    widgets::radio(ui, &mut o.compare_chars, false, "Wortweise vergleichen");
                    widgets::radio(ui, &mut o.compare_chars, true, "Zeichenweise vergleichen");
                    widgets::hint(ui, "Zeichenweise zeigt auch kleine Tippfehler-Korrekturen innerhalb eines Wortes.");
                }),
                7 => widgets::group(ui, "AutoKorrektur", |ui| {
                    widgets::hint(ui, "Ersetzungen, Ausnahmen, Schalter und Anführungszeichen stellst du im eigenen Dialog ein.");
                    if style::outline_btn(ui, "AutoKorrektur-Optionen…", 30.0).clicked() {
                        self.open_ac = true;
                    }
                }),
                8 => widgets::group(ui, "Benutzerdaten", |ui| {
                    let u = &mut o.user;
                    widgets::row(ui, "Name", |ui| widgets::text(ui, &mut u.name, "leer = Vorname Nachname"));
                    widgets::row(ui, "Vorname", |ui| widgets::text(ui, &mut u.first, ""));
                    widgets::row(ui, "Nachname", |ui| widgets::text(ui, &mut u.last, ""));
                    widgets::row(ui, "Kürzel", |ui| widgets::text(ui, &mut u.initials, ""));
                    widgets::row(ui, "Firma", |ui| widgets::text(ui, &mut u.company, ""));
                    widgets::row(ui, "Position", |ui| widgets::text(ui, &mut u.position, ""));
                    widgets::row(ui, "Straße", |ui| widgets::text(ui, &mut u.street, ""));
                    widgets::row(ui, "PLZ", |ui| widgets::text(ui, &mut u.zip, ""));
                    widgets::row(ui, "Ort", |ui| widgets::text(ui, &mut u.city, ""));
                    widgets::row(ui, "Land", |ui| widgets::text(ui, &mut u.country, ""));
                    widgets::row(ui, "Telefon", |ui| widgets::text(ui, &mut u.phone, ""));
                    widgets::row(ui, "E-Mail", |ui| widgets::text(ui, &mut u.email, ""));
                    widgets::hint(ui, "Der Name steht bei Kommentaren und Änderungen. Das Feld „Absender“ (Einfügen ▸ Feldbefehl ▸ Weitere Felder ▸ Dokument), Brief-Assistent, Briefumschlag, Visitenkarten und Serienbrief-E-Mails nehmen ihre Angaben von hier. Sie gelten für alle Dokumente auf diesem Gerät.");
                }),
                10 => {
                    widgets::group(ui, "Raster", |ui| {
                        widgets::check(ui, &mut o.grid_snap, "Objekte am Raster einrasten (beim Verschieben)");
                        widgets::check(ui, &mut o.grid_show, "Raster anzeigen");
                        widgets::row(ui, "Rasterweite", |ui| widgets::len(ui, &mut o.grid_size, 2.0..=200.0));
                        widgets::hint(ui, "Das Raster gilt für Bilder, Rahmen und Formen auf der Seite. Halte Alt beim Ziehen, um es zeitweise zu umgehen.");
                    });
                }
                11 => widgets::group(ui, "Anwendungsfarben", |ui| {
                    widgets::row(ui, "Textbegrenzung", |ui| widgets::color_btn(ui, "w-opt-col-b", &mut self.cols[0], "Standard"));
                    widgets::row(ui, "Feldschattierung", |ui| widgets::color_btn(ui, "w-opt-col-f", &mut self.cols[1], "Standard"));
                    widgets::row(ui, "Kommentare und Verbindungslinien", |ui| widgets::color_btn(ui, "w-opt-col-c", &mut self.cols[2], "Standard"));
                    widgets::row(ui, "Aufgezeichnete Änderungen", |ui| ui.label("siehe Karte „Änderungen“"));
                }),
                12 => widgets::group(ui, "Kompatibilität", |ui| {
                    widgets::check(ui, &mut o.compat.add_spacing, "Absatzabstände addieren (aus: der größere der beiden Abstände gilt)");
                    widgets::check(ui, &mut o.compat.tabs_relative, "Tabulatoren relativ zum Absatzeinzug (aus: vom Seitenrand)");
                    widgets::check(ui, &mut o.compat.top_spacing, "Abstand über dem ersten Absatz einer Seite behalten");
                    widgets::hint(ui, "Die Schalter ändern den Satz aller Dokumente auf diesem Gerät, auch beim Drucken und Exportieren.");
                }),
                13 => {
                    widgets::group(ui, "Sicherheit", |ui| {
                        widgets::check(ui, &mut o.warn_save, "Vor dem Speichern warnen, wenn Änderungen oder Kommentare enthalten sind");
                        widgets::check(ui, &mut o.strip_personal, "Beim Speichern persönliche Daten entfernen (Autor, Namen in Kommentaren und Änderungen)");
                        widgets::hint(ui, "Die Namen werden durch „Autor“ ersetzt. Das geschieht beim Speichern, Speichern unter und Exportieren.");
                    });
                    // Zertifikate für digitale Signaturen (Laden, Neues Zertifikat, Exportieren, Entfernen)
                    self.next = crate::ui::ownwrite::signatur::certs_ui(ui, w, sh).or(self.next.take());
                }
                14 => widgets::group(ui, "Barrierefreiheit", |ui| {
                    widgets::check(ui, &mut o.a11y_check, "Beim Speichern und Exportieren die Barrierefreiheit prüfen");
                    widgets::check(ui, &mut o.a11y_hints, "Hinweis mit der Zahl der Probleme anzeigen");
                    widgets::hint(ui, "Die Liste der Probleme zeigt Extras ▸ Barrierefreiheit prüfen oder die Seitenleiste „Barrierefreiheit“.");
                }),
                15 => {
                    widgets::group(ui, "Sprache", |ui| {
                        let items: Vec<(usize, &str)> = LANGS.iter().enumerate().map(|(i, l)| (i, l.1)).collect();
                        let mut li = LANGS.iter().position(|l| l.0 == o.doc_lang).unwrap_or(0);
                        widgets::row(ui, "Standardsprache neuer Dokumente", |ui| widgets::combo(ui, "w-opt-lang", &mut li, &items));
                        o.doc_lang = LANGS[li].0.to_string();
                        widgets::check(ui, &mut self.apply_lang, "Auch für dieses Dokument übernehmen");
                    });
                    widgets::group(ui, "Gebietsschema", |ui| {
                        let items: Vec<(u8, &str)> = vec![(0, "Deutschland (1.234,5 · 31.12.2026)"), (1, "Schweiz (1’234.5 · 31.12.2026)"), (2, "Österreich (1.234,5 · 31.12.2026)"), (3, "USA (1,234.5 · 12/31/2026)")];
                        widgets::row(ui, "Zahlen und Datum", |ui| widgets::combo(ui, "w-opt-locale", &mut o.locale, &items));
                        widgets::hint(ui, "Gilt für Zahlen und Datum in Statistik, Eigenschaften, Versionen und anderen Anzeigen.");
                    });
                }
                16 => super::dicts::fonts_page(ui, w, sh),
                _ => {
                    widgets::group(ui, "Speichern unter", |ui| {
                        widgets::radio(ui, &mut o.save_fmt, 0, "OwnDraw-Dokument (.owndraw)");
                        widgets::radio(ui, &mut o.save_fmt, 1, "ODT (OpenDocument)");
                        widgets::radio(ui, &mut o.save_fmt, 2, "Word (.docx)");
                    });
                    widgets::group(ui, "Automatisch speichern", |ui| {
                        let items: Vec<(u32, &str)> = vec![(0, "Sofort nach jeder Änderung"), (10, "Nach 10 Sekunden"), (30, "Nach 30 Sekunden"), (60, "Nach 1 Minute"), (300, "Nach 5 Minuten")];
                        widgets::row(ui, "Speichern", |ui| widgets::combo(ui, "w-opt-auto", &mut o.autosave_secs, &items));
                    });
                }
            }
        });
        // Neues Zertifikat aus der Karte Sicherheit: Optionen übernehmen und den Dialog öffnen
        let done = if self.next.is_some() { widgets::Done::Ok } else { done };
        match done {
            widgets::Done::Ok => {
                let mut o = self.o.clone();
                o.track_color = self.track_col.unwrap_or(0);
                o.col_bounds = self.cols[0].unwrap_or(0);
                o.col_fields = self.cols[1].unwrap_or(0);
                o.col_comment = self.cols[2].unwrap_or(0);
                // Teile, die der Dialog nicht anzeigt, bleiben erhalten
                o.hidden_btns = w.opts.hidden_btns.clone();
                o.keys = w.opts.keys.clone();
                o.ui_mode = w.opts.ui_mode;
                o.tip_start = w.opts.tip_start;
                o.tip_index = w.opts.tip_index;
                w.opts = o;
                w.opts.save(sh);
                w.apply_opts(sh, ctx);
                if self.apply_lang && !w.opts.doc_lang.is_empty() && !w.read_only() {
                    let l = w.opts.doc_lang.clone();
                    w.apply(sh.now, |d| d.set.lang = l);
                }
                if self.apply_fonts {
                    w.apply_base_fonts(sh.now);
                }
                if self.open_ac {
                    w.run(Cmd::AutoCorrectDialog, sh, ctx);
                }
                if let Some(n) = self.next.take() {
                    w.dlg = Some(n);
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => {
                if self.open_ac {
                    // Optionen sichern und den AutoKorrektur-Dialog öffnen
                    let mut o = self.o.clone();
                    o.track_color = self.track_col.unwrap_or(0);
                    o.hidden_btns = w.opts.hidden_btns.clone();
                    o.keys = w.opts.keys.clone();
                    o.ui_mode = w.opts.ui_mode;
                    w.opts = o;
                    w.opts.save(sh);
                    w.apply_opts(sh, ctx);
                    w.run(Cmd::AutoCorrectDialog, sh, ctx);
                    return false;
                }
                true
            }
        }
    }
}

/// Rückfrage „Optionen zurücksetzen“.
pub struct ResetOptionsDlg;

impl Dialog for ResetOptionsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-opt-reset", "Optionen zurücksetzen").width(dw(ctx, 440.0)).ok("Zurücksetzen").show(ctx, |ui| {
            ui.label("Alle OwnWrite-Optionen kehren zu den Vorgaben zurück. Benutzerdaten, Tastenkürzel, angepasste Leisten, Menüs und Makros bleiben erhalten.");
        });
        match r {
            widgets::Done::Ok => {
                w.opts = w.opts.reset();
                w.opts.save(sh);
                w.apply_opts(sh, ctx);
                sh.toast("Optionen zurückgesetzt.");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Hilfe ▸ Im abgesicherten Modus neu starten: Die Einstellungen der Textverarbeitung (Optionen, Leisten, Menüs,
/// Tastenkürzel) gelten vorübergehend als Vorgabe; gespeichert wird dabei nichts. Beim Wiederherstellen kehren die
/// bisherigen Einstellungen zurück, „Dauerhaft zurücksetzen“ verwirft sie.
pub struct SafeModeDlg;

impl Dialog for SafeModeDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let active = w.opts.safe.is_some();
        let dlg = widgets::Dlg::new("w-opt-safe", "Abgesicherter Modus").width(dw(ctx, 460.0));
        let r = if active {
            dlg.ok("Wiederherstellen").cancel("Im abgesicherten Modus bleiben").extra(&["Dauerhaft zurücksetzen"]).show(ctx, |ui| {
                ui.label("OwnWrite läuft gerade im abgesicherten Modus: Optionen, Leisten, Menüs und Tastenkürzel zeigen die Vorgaben. Änderungen daran werden nicht gespeichert.");
                ui.label("„Wiederherstellen“ bringt Ihre bisherigen Einstellungen zurück. „Dauerhaft zurücksetzen“ ersetzt sie endgültig durch die Vorgaben; Benutzerdaten bleiben erhalten.");
            })
        } else {
            dlg.ok("Neu starten").show(ctx, |ui| {
                ui.label("Die Einstellungen der Textverarbeitung werden vorübergehend auf die Vorgaben gesetzt, ohne Ihre gespeicherten Einstellungen zu ändern. So lässt sich prüfen, ob ein Problem an Ihren Anpassungen liegt.");
                ui.label("Über Hilfe ▸ Im abgesicherten Modus neu starten stellen Sie die bisherigen Einstellungen wieder her oder setzen sie dauerhaft zurück.");
            })
        };
        match r {
            widgets::Done::Ok if !active => {
                let real = w.opts.clone();
                let mut safe = Opts { user: real.user.clone(), ..Opts::default() };
                safe.safe = Some(Box::new(real));
                w.opts = safe;
                w.apply_opts(sh, ctx);
                sh.toast("Abgesicherter Modus: Standardeinstellungen aktiv.");
                false
            }
            widgets::Done::Ok => {
                if let Some(real) = w.opts.safe.take() {
                    w.opts = *real;
                }
                w.apply_opts(sh, ctx);
                sh.toast("Einstellungen wiederhergestellt.");
                false
            }
            widgets::Done::Extra(_) => {
                let user = w.opts.user.clone();
                w.opts = Opts { user, ..Opts::default() };
                w.opts.save(sh);
                w.apply_opts(sh, ctx);
                sh.toast("Einstellungen zurückgesetzt.");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}
