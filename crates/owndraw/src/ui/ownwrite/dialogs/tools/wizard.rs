//! Vorlagen verwalten, Brief-Assistent und Visitenkarten.

use super::*;
use owndraw_core::ownwrite::io::Images;
use owndraw_core::ownwrite::templates::{self, LetterOpts};

/// „Kategorie / Name“ zusammensetzen.
fn join_name(cat: &str, name: &str) -> String {
    let (c, n) = (cat.trim(), name.trim());
    if c.is_empty() || c == "Eigene" {
        n.to_string()
    } else {
        format!("{c} / {n}")
    }
}

/// Vorlagen verwalten: umbenennen, Kategorie ändern, bearbeiten, löschen und als Standard für „Neu“ festlegen.
#[derive(Default)]
pub struct ManageTemplatesDlg {
    sel: usize,
    name: String,
    cat: String,
    loaded: Option<String>,
}

impl ManageTemplatesDlg {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Dialog for ManageTemplatesDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let user = files::user_templates(sh);
        let builtin: Vec<String> = templates::TEMPLATES.iter().map(|(n, _)| n.to_string()).collect();
        let all: Vec<String> = builtin.iter().cloned().chain(user.iter().cloned()).collect();
        self.sel = self.sel.min(all.len().saturating_sub(1));
        let cur = all.get(self.sel).cloned().unwrap_or_default();
        let is_user = self.sel >= builtin.len();
        if self.loaded.as_deref() != Some(cur.as_str()) {
            let (c, n) = match cur.split_once(" / ") {
                Some((c, n)) if is_user => (c.to_string(), n.to_string()),
                _ => ("Eigene".to_string(), cur.clone()),
            };
            self.name = n;
            self.cat = c;
            self.loaded = Some(cur.clone());
        }
        let is_default = w.opts.default_template == cur;
        let labels: Vec<String> = all.iter().map(|n| if w.opts.default_template == *n { format!("{n}  (Standard für Neu)") } else { n.clone() }).collect();
        let mut act = 0u8;
        let done = widgets::Dlg::new("w-tplmgr", "Vorlagen verwalten").width(help_width(ctx, 560.0)).ok("").cancel("Schließen").show(ctx, |ui| {
            widgets::list_box(ui, "tplmgr-list", &labels, &mut self.sel, 220.0);
            if is_user {
                field(ui, "Name", &mut self.name, "");
                widgets::row(ui, "Kategorie", |ui| widgets::text(ui, &mut self.cat, "Eigene"));
            } else {
                dim(ui, "Eingebaute Vorlagen lassen sich nicht umbenennen oder löschen.");
            }
            ui.horizontal_wrapped(|ui| {
                if btn(ui, if is_default { "Standard aufheben" } else { "Als Standard für „Neu“" }, false, !cur.is_empty()) {
                    act = 1;
                }
                if btn(ui, "Umbenennen oder verschieben", false, is_user && !self.name.trim().is_empty()) {
                    act = 2;
                }
                if btn(ui, "Bearbeiten", false, !cur.is_empty()) {
                    act = 3;
                }
                if btn(ui, "Löschen", false, is_user) {
                    act = 4;
                }
            });
            dim(ui, "Bearbeiten öffnet die Vorlage als Dokument. Speichere sie danach mit „Als Vorlage speichern“ unter demselben Namen.");
        });
        match act {
            1 => {
                w.opts.default_template = if is_default { String::new() } else { cur.clone() };
                w.opts.save(sh);
            }
            2 => {
                let new = join_name(&self.cat, &self.name);
                if new != cur {
                    if let Some(d) = files::user_template(sh, &cur) {
                        let tmp = Writer::open(files::document(d, Images::new(), &cur), None);
                        match files::save_template(&tmp, sh, &new) {
                            Ok(()) => {
                                files::delete_template(sh, &cur);
                                if w.opts.default_template == cur {
                                    w.opts.default_template = new.clone();
                                    w.opts.save(sh);
                                }
                                self.loaded = None;
                            }
                            Err(e) => sh.toast_for(&format!("Nicht gespeichert: {e}"), 4.0),
                        }
                    }
                }
            }
            3 => {
                let doc = if is_user {
                    files::user_template(sh, &cur)
                } else {
                    let today = crate::session::rfc3339_now();
                    Some(templates::template(&cur, &w.author, today.get(..10).unwrap_or("2026-01-01")))
                };
                if let Some(d) = doc {
                    files::new_from_doc(sh, d, Images::new(), &cur);
                }
            }
            4 => {
                files::delete_template(sh, &cur);
                if w.opts.default_template == cur {
                    w.opts.default_template.clear();
                    w.opts.save(sh);
                }
                self.loaded = None;
            }
            _ => {}
        }
        matches!(done, widgets::Done::Open | widgets::Done::Extra(_)) || act != 0
    }
}

/// Brief-Assistent: Absender, Empfänger, Betreff, Anrede, Gruß, Briefkopf und Fußzeile für einen Brief nach DIN 5008.
pub struct LetterWizardDlg {
    o: LetterOpts,
}

impl LetterWizardDlg {
    pub fn new(w: &Writer) -> Self {
        let u = &w.opts.user;
        let name = u.full_name();
        let mut o = LetterOpts::new(if name.is_empty() { &w.author } else { &name });
        o.sender = u.address_lines().join("\n");
        o.logo = u.company.clone();
        let mut nu = u.clone();
        nu.normalize();
        o.place = nu.city.trim().to_string();
        LetterWizardDlg { o }
    }
}

impl Dialog for LetterWizardDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-letter", "Brief-Assistent").width(help_width(ctx, 560.0)).ok("Brief erstellen").show(ctx, |ui| {
            widgets::group(ui, "Briefkopf", |ui| {
                field(ui, "Firma oder Logo-Text", &mut self.o.logo, "oben auf der ersten Seite");
                dim(ui, "Absender (eine Zeile je Anschriftzeile)");
                widgets::text_multi(ui, &mut self.o.sender, "", 3);
            });
            widgets::group(ui, "Empfänger", |ui| {
                widgets::text_multi(ui, &mut self.o.recipient, "Name, Straße, PLZ Ort", 4);
            });
            widgets::group(ui, "Text", |ui| {
                field(ui, "Ort", &mut self.o.place, "");
                field(ui, "Betreff", &mut self.o.subject, "");
                field(ui, "Anrede", &mut self.o.salutation, "");
                field(ui, "Grußformel", &mut self.o.closing, "");
                field(ui, "Unterschrift", &mut self.o.signature, "");
            });
            widgets::group(ui, "Fußzeile", |ui| {
                widgets::text_multi(ui, &mut self.o.footer, "z. B. Bankverbindung, Steuernummer", 2);
            });
            widgets::hint(ui, "Der Brief folgt DIN 5008: Anschriftenfeld, Rücksendeangabe und Betreff stehen an den genormten Stellen.");
        });
        match done {
            widgets::Done::Ok => {
                let today = crate::session::rfc3339_now();
                let d = templates::letter(&self.o, &w.author, today.get(..10).unwrap_or("2026-01-01"));
                files::new_from_doc(sh, d, Images::new(), "Brief");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Visitenkarten: Bogen mit zehn Karten (85 × 55 mm); der Inhalt kommt aus den Benutzerdaten.
pub struct CardsDlg {
    name: String,
    title: String,
    company: String,
    street: String,
    city: String,
    phone: String,
    email: String,
}

impl CardsDlg {
    pub fn new(w: &Writer) -> Self {
        let u = &w.opts.user;
        CardsDlg { name: u.full_name(), title: u.position.clone(), company: u.company.clone(), street: u.street.clone(), city: u.place_line(), phone: u.phone.clone(), email: u.email.clone() }
    }
}

impl Dialog for CardsDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-cards", "Visitenkarten").width(help_width(ctx, 480.0)).ok("Neues Dokument erstellen").show(ctx, |ui| {
            dim(ui, "Zehn Karten (2 × 5, je 85 × 55 mm) auf einem A4-Bogen. Vorbelegt mit deinen Benutzerdaten (Extras ▸ OwnWrite-Optionen).");
            field(ui, "Name", &mut self.name, "");
            field(ui, "Funktion", &mut self.title, "");
            field(ui, "Firma", &mut self.company, "");
            field(ui, "Straße", &mut self.street, "");
            field(ui, "PLZ Ort", &mut self.city, "");
            field(ui, "Telefon", &mut self.phone, "");
            field(ui, "E-Mail", &mut self.email, "");
            widgets::hint(ui, "Wenn du eine Karte im Dokument änderst, überträgt „Extras ▸ Aktualisieren ▸ Etiketten abgleichen“ sie auf alle anderen.");
        });
        match done {
            widgets::Done::Ok => {
                let text = templates::card_text(&self.name, &self.title, &self.company, &self.street, &self.city, &self.phone, &self.email);
                files::new_from_doc(sh, templates::business_cards(&text), Images::new(), "Visitenkarten");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Vorlagen laden: Auswahl der Arten (Absatz, Zeichen, Rahmen, Seite, Liste, Tabelle) und ob gleichnamige ersetzt werden.
pub struct LoadStylesDlg {
    other: owndraw_core::ownwrite::Doc,
    kinds: [bool; 6],
    overwrite: bool,
}

impl LoadStylesDlg {
    pub fn new(other: owndraw_core::ownwrite::Doc) -> Self {
        LoadStylesDlg { other, kinds: [true; 6], overwrite: true }
    }

    /// Gewählte Arten.
    fn chosen(&self) -> Vec<owndraw_core::ownwrite::styleops::StyleKind> {
        owndraw_core::ownwrite::styleops::StyleKind::ALL.iter().zip(self.kinds).filter(|(_, on)| *on).map(|(k, _)| *k).collect()
    }
}

impl Dialog for LoadStylesDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let any = self.kinds.iter().any(|k| *k);
        let done = widgets::Dlg::new("w-loadstyles", "Vorlagen laden").width(help_width(ctx, 420.0)).ok("Laden").ok_enabled(any).show(ctx, |ui| {
            widgets::group(ui, "Vorlagenarten", |ui| {
                for (i, k) in owndraw_core::ownwrite::styleops::StyleKind::ALL.iter().enumerate() {
                    widgets::check(ui, &mut self.kinds[i], k.label());
                }
            });
            widgets::check(ui, &mut self.overwrite, "Gleichnamige Vorlagen überschreiben");
        });
        match done {
            widgets::Done::Ok => {
                let kinds = self.chosen();
                let (other, ow) = (&self.other, self.overwrite);
                let n = w.apply(sh.now, |d| owndraw_core::ownwrite::styleops::load_styles(d, other, &kinds, ow));
                sh.toast(&format!("{n} Formatvorlagen übernommen"));
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Fax-Assistent: Empfänger, Absender, Betreff und Mitteilung für ein Faxdeckblatt.
pub struct FaxWizardDlg {
    o: templates::FaxOpts,
}

impl FaxWizardDlg {
    pub fn new(w: &Writer) -> Self {
        let u = &w.opts.user;
        let name = u.full_name();
        let o = templates::FaxOpts { sender: if name.is_empty() { w.author.clone() } else { name }, phone: u.phone.clone(), ..Default::default() };
        FaxWizardDlg { o }
    }
}

impl Dialog for FaxWizardDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-fax", "Fax-Assistent").width(help_width(ctx, 520.0)).ok("Fax erstellen").show(ctx, |ui| {
            widgets::group(ui, "Empfänger", |ui| {
                field(ui, "An", &mut self.o.recipient, "Name");
                field(ui, "Faxnummer", &mut self.o.fax_no, "");
            });
            widgets::group(ui, "Absender", |ui| {
                field(ui, "Von", &mut self.o.sender, "");
                field(ui, "Telefon, Fax", &mut self.o.phone, "");
            });
            widgets::group(ui, "Sendung", |ui| {
                field(ui, "Seiten", &mut self.o.pages, "mit Deckblatt");
                field(ui, "Betreff", &mut self.o.subject, "");
                dim(ui, "Mitteilung");
                widgets::text_multi(ui, &mut self.o.message, "Text der Mitteilung", 4);
            });
            widgets::hint(ui, "Leere Felder bleiben als Platzhalter im Dokument stehen.");
        });
        match done {
            widgets::Done::Ok => {
                let today = crate::session::rfc3339_now();
                let mut d = templates::fax_with(&self.o, &w.author, today.get(..10).unwrap_or("2026-01-01"));
                d.repair();
                files::new_from_doc(sh, d, Images::new(), "Fax");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Agenda-Assistent: Titel, Ort, Zeit, Teilnehmer und Tagesordnungspunkte.
pub struct AgendaWizardDlg {
    o: templates::AgendaOpts,
}

impl AgendaWizardDlg {
    pub fn new(w: &Writer) -> Self {
        let name = w.opts.user.full_name();
        AgendaWizardDlg { o: templates::AgendaOpts { host: if name.is_empty() { w.author.clone() } else { name }, ..Default::default() } }
    }
}

impl Dialog for AgendaWizardDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-agenda", "Agenda-Assistent").width(help_width(ctx, 540.0)).ok("Agenda erstellen").show(ctx, |ui| {
            widgets::group(ui, "Sitzung", |ui| {
                field(ui, "Titel", &mut self.o.title, "Sitzung oder Veranstaltung");
                field(ui, "Ort", &mut self.o.place, "");
                field(ui, "Beginn", &mut self.o.from, "");
                field(ui, "Ende", &mut self.o.to, "");
                field(ui, "Einladung durch", &mut self.o.host, "");
            });
            widgets::group(ui, "Teilnehmer", |ui| {
                widgets::text_multi(ui, &mut self.o.attendees, "ein Name je Zeile", 3);
            });
            widgets::group(ui, "Punkte", |ui| {
                widgets::text_multi(ui, &mut self.o.items, "Zeit; Thema; Verantwortlich; Minuten – eine Zeile je Punkt", 5);
            });
            widgets::hint(ui, "Fehlende Angaben bleiben als Platzhalter im Dokument stehen.");
        });
        match done {
            widgets::Done::Ok => {
                let today = crate::session::rfc3339_now();
                let mut d = templates::agenda_with(&self.o, &w.author, today.get(..10).unwrap_or("2026-01-01"));
                d.repair();
                files::new_from_doc(sh, d, Images::new(), "Agenda");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}
