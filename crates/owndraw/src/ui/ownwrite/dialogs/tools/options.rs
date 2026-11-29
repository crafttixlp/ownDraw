//! Dialog „OwnWrite-Optionen“ (Extras ▸ OwnWrite-Optionen): Ansicht, Formatierungshilfen, Grundschriften, Drucken,
//! Tabelle, Änderungen, Vergleichen, AutoKorrektur, Benutzerdaten, Laden und Speichern.

use super::*;
use crate::ui::ownwrite::opts::{Opts, BASE_FONTS};

/// Karte „Benutzerdaten“.
pub const USER_PAGE: usize = 8;

const PAGES: [&str; 10] = ["Ansicht", "Formatierungshilfen", "Grundschriften", "Drucken", "Tabelle", "Änderungen", "Vergleichen", "AutoKorrektur", "Benutzerdaten", "Laden und Speichern"];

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
}

impl OptionsDlg {
    pub fn new(w: &Writer) -> Self {
        let o = w.opts.clone();
        let track_col = (o.track_color != 0).then_some(o.track_color);
        OptionsDlg { o, page: 0, apply_fonts: false, open_ac: false, track_col }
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
        match done {
            widgets::Done::Ok => {
                let mut o = self.o.clone();
                o.track_color = self.track_col.unwrap_or(0);
                // Teile, die der Dialog nicht anzeigt, bleiben erhalten
                o.hidden_btns = w.opts.hidden_btns.clone();
                o.keys = w.opts.keys.clone();
                o.ui_mode = w.opts.ui_mode;
                o.tip_start = w.opts.tip_start;
                o.tip_index = w.opts.tip_index;
                w.opts = o;
                w.opts.save(sh);
                w.apply_opts(sh, ctx);
                if self.apply_fonts {
                    w.apply_base_fonts(sh.now);
                }
                if self.open_ac {
                    w.run(Cmd::AutoCorrectDialog, sh, ctx);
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
