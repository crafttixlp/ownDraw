//! Seriendruck (Datenquelle, Serienbriefe erzeugen), Briefumschlag und Etiketten.

use super::*;
use owndraw_core::ownwrite::io::Images;
use owndraw_core::ownwrite::{mailout, merge};
use owndraw_core::ownwrite::{Block, Doc, Field, LineSpacing, MergeData, Para, RowHeight, Story, BODY};
use std::sync::Arc;

const CM: f32 = 28.3465;
const MM: f32 = 72.0 / 25.4;

// ---------------------------------------------------------------- Datenquelle

/// Tabelle als Text (Trenner „;“, Anführungszeichen bei Bedarf).
fn to_text(d: &MergeData) -> String {
    let q = |s: &String| if s.contains([';', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.clone() };
    let mut out = String::new();
    for row in std::iter::once(&d.head).chain(d.rows.iter()) {
        out.push_str(&row.iter().map(q).collect::<Vec<_>>().join(";"));
        out.push('\n');
    }
    if d.head.is_empty() {
        out.clear();
    }
    out
}

/// Dialog „Seriendruck: Datenquelle“.
pub struct MergeDataDlg {
    text: String,
    parsed_from: String,
    parsed: MergeData,
    seen: Option<MergeData>,
}

impl MergeDataDlg {
    /// Zeigt die vorhandene Datenquelle als Text.
    pub fn new(w: &Writer) -> Self {
        let text = w.d.merge.as_ref().map(to_text).unwrap_or_default();
        MergeDataDlg { parsed: w.d.merge.clone().unwrap_or_default(), parsed_from: text.clone(), text, seen: w.d.merge.clone() }
    }
}

impl Dialog for MergeDataDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        // Hat eine geladene CSV-Datei die Datenquelle ersetzt?
        if w.d.merge != self.seen {
            self.seen = w.d.merge.clone();
            self.text = w.d.merge.as_ref().map(to_text).unwrap_or_default();
        }
        if self.parsed_from != self.text {
            self.parsed = MergeData::from_csv(&self.text);
            self.parsed_from = self.text.clone();
        }
        let ok = !self.parsed.head.is_empty();
        let done = widgets::Dlg::new("w-mergedata", "Seriendruck: Datenquelle").width(640.0).extra(&["Datenquelle entfernen"]).ok_enabled(ok).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "CSV-Datei wählen …", false, true) {
                    files::pick_merge_data(sh);
                }
                if btn(ui, "Beispiel einfügen", false, true) {
                    self.text = "Anrede;Vorname;Nachname;Straße;Ort\nHerr;Max;Mustermann;Hauptstraße 1;12345 Musterstadt\nFrau;Erika;Beispiel;Gartenweg 7;54321 Beispielort\n".into();
                }
            });
            widgets::group(ui, "Tabelle", |ui| {
                widgets::text_multi(ui, &mut self.text, "Erste Zeile: Feldnamen. Dann ein Datensatz je Zeile, Spalten durch Semikolon, Komma oder Tab getrennt. Du kannst auch aus einer Tabellenkalkulation einfügen.", 7);
            });
            widgets::group(ui, "Vorschau", |ui| {
                if !ok {
                    widgets::hint(ui, "Noch keine Daten.");
                    return;
                }
                dim(ui, &format!("{} Datensätze, {} Felder", self.parsed.rows.len(), self.parsed.head.len()));
                egui::ScrollArea::horizontal().id_salt("md-prev").show(ui, |ui| {
                    egui::Grid::new("md-grid").striped(true).spacing([sp::L, 4.0]).show(ui, |ui| {
                        for h in &self.parsed.head {
                            ui.label(RichText::new(h).size(fs::SMALL).strong().color(c(pal().accent)));
                        }
                        ui.end_row();
                        for r in self.parsed.rows.iter().take(6) {
                            for i in 0..self.parsed.head.len() {
                                ui.label(RichText::new(r.get(i).map(|s| s.trim()).unwrap_or("")).size(fs::SMALL).color(c(pal().text)));
                            }
                            ui.end_row();
                        }
                    });
                });
                if self.parsed.rows.len() > 6 {
                    dim(ui, &format!("… und {} weitere", self.parsed.rows.len() - 6));
                }
            });
        });
        match done {
            widgets::Done::Ok => {
                let data = self.parsed.clone();
                w.apply(sh.now, |d| d.merge = Some(data));
                sh.toast("Datenquelle übernommen");
                false
            }
            widgets::Done::Extra(_) => {
                w.apply(sh.now, |d| d.merge = None);
                false
            }
            widgets::Done::Cancel => false,
            widgets::Done::Open => true,
        }
    }
}

// ---------------------------------------------------------------- Serienbriefe erzeugen

/// Serienbriefe für die Datensätze `range` (1-basiert, einschließlich–einschließlich), sonst alle.
fn merged(w: &Writer, range: Option<(usize, usize)>) -> Doc {
    let mut d = w.d.clone();
    if let (Some((a, b)), Some(m)) = (range, d.merge.as_mut()) {
        let (a, b) = (a.max(1) - 1, b.min(m.rows.len()));
        m.rows = if a < b { m.rows[a..b].to_vec() } else { Vec::new() };
    }
    merge::merge_all(&d)
}

/// Dialog „Seriendruck“ mit den Schritten Datenquelle, Felder, Vorschau, Ausgabe.
pub struct MergeRunDlg {
    tab: usize,
    all: bool,
    from: i32,
    to: i32,
    /// Dokumenttyp: false Brief, true E-Mail.
    email: bool,
    /// Muster des Adressblocks (0 bis 2) und Zuordnung der Rollen zu Feldern.
    addr_kind: usize,
    roles: [String; 7],
    gender: String,
    sal: mailout::Salutation,
    mail_to: String,
    subject: String,
    from_addr: String,
    rec: i32,
}

/// Rollen des Adressblocks in der Reihenfolge von `mailout::address_pattern`.
const ROLES: [&str; 7] = ["Anrede", "Vorname", "Nachname", "Firma", "Straße", "PLZ", "Ort"];

/// Findet zu einer Rolle das passende Feld der Datenquelle (gleicher Name oder gängige Schreibweise).
fn guess_field(head: &[String], role: &str) -> String {
    let alt: &[&str] = match role {
        "Anrede" => &["anrede", "geschlecht", "titel"],
        "Vorname" => &["vorname", "firstname", "first name"],
        "Nachname" => &["nachname", "name", "familienname", "lastname", "last name"],
        "Firma" => &["firma", "unternehmen", "company"],
        "Straße" => &["straße", "strasse", "anschrift", "street"],
        "PLZ" => &["plz", "postleitzahl", "zip"],
        _ => &["ort", "stadt", "city"],
    };
    head.iter().find(|h| alt.iter().any(|a| h.trim().eq_ignore_ascii_case(a))).cloned().unwrap_or_default()
}

impl MergeRunDlg {
    /// Beginnt bei der Datenquelle (oder bei den Feldern, wenn schon eine da ist).
    pub fn new(w: &Writer) -> Self {
        let n = w.d.merge.as_ref().map(|m| m.rows.len()).unwrap_or(0) as i32;
        let head: Vec<String> = w.d.merge.as_ref().map(|m| m.head.clone()).unwrap_or_default();
        let roles: [String; 7] = std::array::from_fn(|i| guess_field(&head, ROLES[i]));
        let mail_to = head.iter().find(|h| h.to_lowercase().contains("mail")).cloned().unwrap_or_default();
        MergeRunDlg { tab: if n > 0 { 1 } else { 0 }, all: true, from: 1, to: n.max(1), email: false, addr_kind: 0, roles, gender: guess_field(&head, "Anrede"), sal: mailout::Salutation::default(), mail_to, subject: w.d.meta.subject.clone(), from_addr: w.opts.user.email.clone(), rec: 1 }
    }
}

impl Dialog for MergeRunDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let now = sh.now;
        let rows = w.d.merge.as_ref().map(|m| m.rows.len()).unwrap_or(0);
        let head: Vec<String> = w.d.merge.as_ref().map(|m| m.head.clone()).unwrap_or_default();
        let used = merge::merge_fields(&w.d);
        let mut next: Option<Box<dyn Dialog>> = None;
        let mut out = None;
        let done = widgets::Dlg::new("w-mergerun", "Serienbrief").width(600.0).ok("").cancel("Schließen").show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["1 Datenquelle", "2 Felder", "3 Vorschau", "4 Ausgabe"]);
            match self.tab {
                0 => {
                    widgets::group(ui, "Dokumenttyp", |ui| {
                        widgets::radio(ui, &mut self.email, false, "Serienbrief (Papier oder PDF)");
                        widgets::radio(ui, &mut self.email, true, "E-Mail (einzelne Nachrichten)");
                    });
                    widgets::group(ui, "Datenquelle", |ui| {
                    if head.is_empty() {
                        widgets::hint(ui, "Es gibt noch keine Daten. Lade eine CSV-Datei oder tippe die Tabelle selbst ein.");
                    } else {
                        ui.label(RichText::new(format!("{rows} Datensätze mit den Feldern: {}", head.join(", "))).size(fs::BODY).color(c(pal().text)));
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = sp::S;
                        if btn(ui, if head.is_empty() { "Daten eingeben …" } else { "Daten bearbeiten …" }, true, true) {
                            next = Some(Box::new(MergeDataDlg::new(w)));
                        }
                        if btn(ui, "CSV-Datei wählen …", false, true) {
                            files::pick_merge_data(sh);
                        }
                    });
                    });
                }
                1 => {
                widgets::group(ui, "Felder einfügen", |ui| {
                    if head.is_empty() {
                        widgets::hint(ui, "Zuerst brauchst du eine Datenquelle (Schritt 1).");
                    } else {
                        widgets::hint(ui, "Tippe ein Feld an, um es an der Schreibmarke im Dokument einzufügen.");
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(sp::S, sp::S);
                            for h in &head {
                                if style::chip(ui, h, used.iter().any(|u| u.eq_ignore_ascii_case(h)), 32.0).clicked() {
                                    w.insert_field(Field::Merge { name: h.clone() }, now);
                                }
                            }
                        });
                    }
                    let unknown: Vec<&String> = used.iter().filter(|u| !head.iter().any(|h| h.eq_ignore_ascii_case(u))).collect();
                    if !unknown.is_empty() {
                        ui.label(RichText::new(format!("Im Dokument, aber nicht in den Daten: {}", unknown.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))).size(fs::SMALL).color(c(pal().danger_text)));
                    }
                });
                if !head.is_empty() {
                    let mut items: Vec<String> = vec![String::new()];
                    items.extend(head.iter().cloned());
                    widgets::group(ui, "Adressblock", |ui| {
                        widgets::row(ui, "Muster", |ui| widgets::combo(ui, "mr-addr", &mut self.addr_kind, &[(0usize, "Firma, Anrede, Name, Straße, Ort"), (1, "Anrede und Name, Firma, Straße, Ort"), (2, "Name, Straße, Ort")]));
                        for (i, role) in ROLES.iter().enumerate() {
                            widgets::row(ui, role, |ui| widgets::combo_str(ui, &format!("mr-role-{i}"), &mut self.roles[i], &items, 180.0));
                        }
                        if btn(ui, "Adressblock einfügen", false, true) {
                            let lines = mailout::address_pattern(self.addr_kind, &self.roles);
                            for (k, line) in lines.iter().enumerate() {
                                if k > 0 {
                                    w.enter(now);
                                }
                                for (j, f) in line.iter().enumerate() {
                                    if j > 0 {
                                        w.type_text(" ", now);
                                    }
                                    w.insert_field(Field::Merge { name: f.clone() }, now);
                                }
                            }
                        }
                    });
                    widgets::group(ui, "Anrede nach Geschlecht", |ui| {
                        widgets::row(ui, "Feld mit Geschlecht", |ui| widgets::combo_str(ui, "mr-gender", &mut self.gender, &items, 180.0));
                        field(ui, "Weiblich", &mut self.sal.female, "");
                        field(ui, "Männlich", &mut self.sal.male, "");
                        field(ui, "Sonst", &mut self.sal.neutral, "");
                        dim(ui, "{Vorname} und {Nachname} werden durch die Felder des Datensatzes ersetzt.");
                        if btn(ui, "Anrede einfügen", false, !self.roles[1].is_empty() && !self.roles[2].is_empty()) {
                            let (g, f, l, sal) = (self.gender.clone(), self.roles[1].clone(), self.roles[2].clone(), self.sal.clone());
                            let ok = w.apply(now, |d| d.merge.as_mut().is_some_and(|m| mailout::add_salutation(m, "Briefanrede", &g, &f, &l, &sal)));
                            if ok {
                                w.insert_field(Field::Merge { name: "Briefanrede".into() }, now);
                            } else {
                                sh.toast("Vor- und Nachname müssen Feldern der Datenquelle zugeordnet sein.");
                            }
                        }
                    });
                }
                }
                2 => widgets::group(ui, "Vorschau", |ui| {
                    let mut on = w.merge_row.is_some();
                    ui.add_enabled_ui(rows > 0, |ui| {
                        if widgets::check(ui, &mut on, "Datensatz im Dokument zeigen") {
                            w.merge_row = on.then_some(0);
                            w.relayout();
                        }
                    });
                    if let Some(cur) = w.merge_row {
                        let mut i = cur as i32 + 1;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = sp::S;
                            if btn(ui, "Zurück", false, cur > 0) {
                                i -= 1;
                            }
                            widgets::int(ui, &mut i, 1..=rows.max(1) as i32);
                            dim(ui, &format!("von {rows}"));
                            if btn(ui, "Weiter", false, cur + 1 < rows) {
                                i += 1;
                            }
                        });
                        let ni = (i.clamp(1, rows.max(1) as i32) - 1) as usize;
                        if ni != cur {
                            w.merge_row = Some(ni);
                            w.relayout();
                        }
                    } else if rows == 0 {
                        widgets::hint(ui, "Zuerst brauchst du eine Datenquelle (Schritt 1).");
                    }
                }),
                _ => {
                    widgets::group(ui, "Welche Datensätze?", |ui| {
                        widgets::radio(ui, &mut self.all, true, &format!("Alle ({rows})"));
                        ui.horizontal(|ui| {
                            widgets::radio(ui, &mut self.all, false, "Von");
                            widgets::int(ui, &mut self.from, 1..=rows.max(1) as i32);
                            dim(ui, "bis");
                            widgets::int(ui, &mut self.to, 1..=rows.max(1) as i32);
                        });
                    });
                    if self.email {
                        let mut items: Vec<String> = vec![String::new()];
                        items.extend(head.iter().cloned());
                        widgets::group(ui, "E-Mail", |ui| {
                            widgets::row(ui, "Adressfeld", |ui| widgets::combo_str(ui, "mr-to", &mut self.mail_to, &items, 200.0));
                            field(ui, "Betreff", &mut self.subject, "");
                            field(ui, "Absender", &mut self.from_addr, "name@example.org");
                            let on = rows > 0 && !self.mail_to.is_empty();
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = sp::S;
                                if btn(ui, "Einzelne E-Mails als ZIP speichern …", true, on) {
                                    out = Some(3);
                                }
                            });
                            ui.horizontal(|ui| {
                                widgets::int(ui, &mut self.rec, 1..=rows.max(1) as i32);
                                if btn(ui, "Datensatz im Mailprogramm öffnen", false, on) {
                                    out = Some(4);
                                }
                            });
                            widgets::hint(ui, "OwnWrite versendet nichts selbst: Die E-Mails werden als .eml-Dateien gespeichert (Doppelklick öffnet sie im Mailprogramm) oder einzeln an das Mailprogramm übergeben.");
                        });
                    }
                    widgets::group(ui, "Ausgabe", |ui| {
                        let on = rows > 0;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = sp::S;
                            if btn(ui, "Als ein PDF speichern …", false, on && self.all) {
                                out = Some(0);
                            }
                            if btn(ui, "Als neues Dokument", true, on) {
                                out = Some(1);
                            }
                            if btn(ui, "Drucken", false, on) {
                                out = Some(2);
                            }
                        });
                        if !self.all {
                            widgets::hint(ui, "Ein PDF gibt es nur für alle Datensätze. Für eine Auswahl erzeuge ein neues Dokument und exportiere es als PDF.");
                        }
                        if rows == 0 {
                            widgets::hint(ui, "Zuerst brauchst du eine Datenquelle (Schritt 1).");
                        }
                    });
                }
            }
        });
        let range = (!self.all).then(|| (self.from.max(1) as usize, self.to.max(1) as usize));
        match out {
            Some(0) => files::pick_merge_pdf(w, sh),
            Some(3) => {
                files::pick_merge_mail(w, sh, (self.mail_to.clone(), self.subject.clone(), self.from_addr.clone(), range));
                return false;
            }
            Some(4) => {
                let n = self.rec.max(1) as usize;
                let mails = files::merge_mails(w, &self.mail_to, &self.subject, &self.from_addr, Some((n, n)));
                let to = w.d.merge.as_ref().and_then(|m| Some((m.head.iter().position(|h| h.eq_ignore_ascii_case(&self.mail_to))?, m.rows.get(n - 1)?.clone()))).and_then(|(i, r)| r.get(i).cloned()).unwrap_or_default();
                if mails.is_empty() {
                    sh.toast("Dieser Datensatz hat keine Adresse.");
                } else {
                    let mut d = w.d.clone();
                    if let Some(m) = d.merge.as_mut() {
                        m.rows = vec![m.rows[n - 1].clone()];
                    }
                    let text = mailout::doc_text(&merge::merge_all(&d));
                    sh.platform.open_url(&mailout::mailto(&to, &self.subject, &text));
                }
            }
            Some(1) => {
                files::new_from_doc(sh, merged(w, range), w.doc.images.files.clone(), &format!("{} (Serienbrief)", w.name()));
                return false;
            }
            Some(2) => {
                let all = merged(w, range);
                let lay = owndraw_core::ownwrite::layout::layout(&all, &owndraw_core::ownwrite::Cx { print: true, ..w.cx() });
                let pdf = owndraw_core::ownwrite::render::pdf(&all, &lay, w.name(), &w.doc.images.files);
                match sh.platform.print_pdf(&format!("{}.pdf", crate::app::safe_file_name(w.name())), &pdf) {
                    Ok(m) => sh.toast(&m),
                    Err(e) => sh.toast_for(&e, 4.0),
                }
                return false;
            }
            _ => {}
        }
        if let Some(n) = next {
            w.dlg = Some(n);
            return false;
        }
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}

// ---------------------------------------------------------------- Briefumschlag

#[derive(Clone, Copy, PartialEq)]
enum EnvFmt {
    Dl,
    C6,
    C5,
    C4,
    Custom,
}

impl EnvFmt {
    /// Größe in pt (Breite, Höhe).
    fn size(self) -> (f32, f32) {
        let (w, h) = match self {
            EnvFmt::Dl => (220.0, 110.0),
            EnvFmt::C6 => (162.0, 114.0),
            EnvFmt::C5 => (229.0, 162.0),
            EnvFmt::C4 => (324.0, 229.0),
            EnvFmt::Custom => (220.0, 110.0),
        };
        (w * MM, h * MM)
    }
}

/// Dialog „Briefumschlag“.
pub struct EnvelopeDlg {
    rec: String,
    snd: String,
    snd_on: bool,
    fmt: EnvFmt,
    last: EnvFmt,
    size: (f32, f32),
    snd_pos: (f32, f32),
    rec_pos: (f32, f32),
}

fn env_defaults(size: (f32, f32)) -> ((f32, f32), (f32, f32)) {
    ((CM, CM), (size.0 * 0.48, size.1 * 0.5))
}

impl EnvelopeDlg {
    /// Empfänger aus einer markierten Anschrift, Absender aus dem Autor.
    pub fn new(w: &Writer) -> Self {
        let t = w.sel_text();
        let rec = if w.has_text_sel() && t.lines().count() <= 6 { t.replace('\r', "") } else { String::new() };
        let size = EnvFmt::Dl.size();
        let (snd_pos, rec_pos) = env_defaults(size);
        EnvelopeDlg { rec, snd: w.d.meta.author.clone(), snd_on: true, fmt: EnvFmt::Dl, last: EnvFmt::Dl, size, snd_pos, rec_pos }
    }

    /// Das Umschlag-Dokument nach den Eingaben.
    fn build(&self) -> Doc {
        let mut d = merge::envelope(if self.snd_on { &self.snd } else { "" }, &self.rec);
        let (pw, ph) = self.size;
        if let Some(ps) = d.styles.page_style_mut("Umschlag") {
            ps.p.w = pw;
            ps.p.h = ph;
            ps.p.ml = self.snd_pos.0;
            ps.p.mt = self.snd_pos.1;
            ps.p.mr = CM;
            ps.p.mb = CM;
        }
        if let Some(s) = d.styles.para.iter_mut().find(|s| s.name == "Empfänger") {
            s.p.indent_left = Some((self.rec_pos.0 - self.snd_pos.0).max(0.0));
        }
        let n_snd = if self.snd_on { self.snd.lines().filter(|l| !l.trim().is_empty()).count() } else { 0 };
        let sb = (self.rec_pos.1 - self.snd_pos.1 - n_snd as f32 * 11.0).max(0.0);
        for b in &mut d.story_mut(BODY).blocks {
            if let Block::Para(p) = b {
                if p.style == "Empfänger" {
                    Arc::make_mut(p).p.space_before = Some(sb);
                    break;
                }
            }
        }
        d
    }
}

/// Zeichnet eine Seite mit Textzeilen als Platzhaltern (`lines` = (x, y, Zeilenzahl, Zeilenhöhe pt)).
fn sketch(ui: &mut egui::Ui, page: (f32, f32), height: f32, boxes: &[(f32, f32, usize, f32)]) {
    let avail = ui.available_width();
    let (rect, painter) = widgets::preview(ui, egui::vec2(avail, height));
    let k = ((rect.width() - 16.0) / page.0).min((rect.height() - 16.0) / page.1);
    let r = egui::Rect::from_center_size(rect.center(), egui::vec2(page.0 * k, page.1 * k));
    painter.rect_filled(r, 2.0, egui::Color32::WHITE);
    painter.rect_stroke(r, 2.0, egui::Stroke::new(1.0, c(pal().line)), egui::StrokeKind::Outside);
    for (x, y, n, lh) in boxes {
        for i in 0..*n {
            let a = r.min + egui::vec2(x * k, (y + i as f32 * lh) * k);
            let wd = (70.0 - i as f32 * 9.0).max(30.0) * k;
            let lr = egui::Rect::from_min_size(a, egui::vec2(wd, (lh * 0.5 * k).max(1.5)));
            painter.rect_filled(lr, 1.0, egui::Color32::from_gray(150));
        }
    }
}

impl Dialog for EnvelopeDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let ok = !self.rec.trim().is_empty() || (self.snd_on && !self.snd.trim().is_empty());
        let done = widgets::Dlg::new("w-envelope", "Briefumschlag").width(620.0).ok("Neues Dokument erstellen").ok_enabled(ok).show(ctx, |ui| {
            widgets::group(ui, "Anschriften", |ui| {
                widgets::row(ui, "Empfänger", |ui| widgets::text_multi(ui, &mut self.rec, "Name\nStraße Nr.\nPLZ Ort", 4));
                widgets::check(ui, &mut self.snd_on, "Absender aufdrucken");
                if self.snd_on {
                    widgets::row(ui, "Absender", |ui| widgets::text_multi(ui, &mut self.snd, "Name, Straße, PLZ Ort", 3));
                }
            });
            widgets::group(ui, "Format", |ui| {
                widgets::row(ui, "Umschlag", |ui| widgets::combo(ui, "env-fmt", &mut self.fmt, &[(EnvFmt::Dl, "DL (22 × 11 cm)"), (EnvFmt::C6, "C6 (16,2 × 11,4 cm)"), (EnvFmt::C5, "C5 (22,9 × 16,2 cm)"), (EnvFmt::C4, "C4 (32,4 × 22,9 cm)"), (EnvFmt::Custom, "Benutzerdefiniert")]));
                if self.fmt != self.last {
                    if self.fmt != EnvFmt::Custom {
                        self.size = self.fmt.size();
                    }
                    let (s, r) = env_defaults(self.size);
                    self.snd_pos = s;
                    self.rec_pos = r;
                    self.last = self.fmt;
                }
                if self.fmt == EnvFmt::Custom {
                    widgets::row(ui, "Breite", |ui| widgets::len(ui, &mut self.size.0, 100.0..=1200.0));
                    widgets::row(ui, "Höhe", |ui| widgets::len(ui, &mut self.size.1, 100.0..=900.0));
                }
            });
            widgets::group(ui, "Position (vom linken und oberen Rand)", |ui| {
                if self.snd_on {
                    widgets::row(ui, "Absender, von links", |ui| widgets::len(ui, &mut self.snd_pos.0, 0.0..=self.size.0));
                    widgets::row(ui, "Absender, von oben", |ui| widgets::len(ui, &mut self.snd_pos.1, 0.0..=self.size.1));
                }
                widgets::row(ui, "Empfänger, von links", |ui| widgets::len(ui, &mut self.rec_pos.0, 0.0..=self.size.0));
                widgets::row(ui, "Empfänger, von oben", |ui| widgets::len(ui, &mut self.rec_pos.1, 0.0..=self.size.1));
                let n_snd = self.snd.lines().filter(|l| !l.trim().is_empty()).count().max(1);
                let n_rec = self.rec.lines().filter(|l| !l.trim().is_empty()).count().max(3);
                let mut boxes = vec![(self.rec_pos.0, self.rec_pos.1, n_rec, 14.0)];
                if self.snd_on {
                    boxes.push((self.snd_pos.0, self.snd_pos.1, n_snd, 11.0));
                }
                sketch(ui, self.size, 150.0, &boxes);
            });
        });
        match done {
            widgets::Done::Ok => {
                files::new_from_doc(sh, self.build(), Images::new(), "Briefumschlag");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Etiketten

/// Ein Etikettenbogen: Name, Spalten, Zeilen, Breite, Höhe, linker und oberer Rand, Abstand quer und längs (alles in mm).
struct Sheet(&'static str, usize, usize, f32, f32, f32, f32, f32, f32);

const SHEETS: &[Sheet] = &[
    Sheet("3 × 8 (70 × 35 mm)", 3, 8, 70.0, 35.0, 0.0, 8.5, 0.0, 0.0),
    Sheet("3 × 7 (70 × 42,3 mm)", 3, 7, 70.0, 42.3, 0.0, 0.5, 0.0, 0.0),
    Sheet("3 × 10 (70 × 25,4 mm)", 3, 10, 70.0, 25.4, 0.0, 21.5, 0.0, 0.0),
    Sheet("2 × 7 (99,1 × 38,1 mm)", 2, 7, 99.1, 38.1, 5.9, 15.1, 0.0, 0.0),
    Sheet("2 × 8 (99,1 × 33,9 mm)", 2, 8, 99.1, 33.9, 4.6, 12.9, 0.0, 0.0),
    Sheet("2 × 4 (99,1 × 67,7 mm)", 2, 4, 99.1, 67.7, 4.6, 13.1, 0.0, 0.0),
    Sheet("4 × 11 (48,5 × 25,4 mm)", 4, 11, 48.5, 25.4, 8.0, 8.8, 0.0, 0.0),
    // Maße gängiger Markenbögen (nur die Abmessungen, ohne Markenzeichen)
    Sheet("Avery Zweckform 3474 (70 × 36 mm)", 3, 8, 70.0, 36.0, 0.0, 4.5, 0.0, 0.0),
    Sheet("Avery Zweckform L7160 (63,5 × 38,1 mm)", 3, 7, 63.5, 38.1, 7.2, 15.1, 2.5, 0.0),
    Sheet("Avery Zweckform L7163 (99,1 × 38,1 mm)", 2, 7, 99.1, 38.1, 4.7, 15.1, 2.5, 0.0),
    Sheet("Zweckform 3422 (70 × 35 mm)", 3, 8, 70.0, 35.0, 0.0, 8.5, 0.0, 0.0),
    Sheet("Herma 4201 (70 × 37 mm)", 3, 8, 70.0, 37.0, 0.0, 0.5, 0.0, 0.0),
    Sheet("Herma 4200 (70 × 42,3 mm)", 3, 7, 70.0, 42.3, 0.0, 0.5, 0.0, 0.0),
];

/// Dialog „Etiketten“.
pub struct LabelsDlg {
    text: String,
    /// Index in `SHEETS`; `SHEETS.len()` = benutzerdefiniert.
    sheet: usize,
    cols: i32,
    rows: i32,
    /// Breite, Höhe, linker Rand, oberer Rand, Abstand quer, Abstand längs (pt).
    geo: [f32; 6],
    single: bool,
    at: (i32, i32),
}

impl LabelsDlg {
    /// Text aus einer markierten Anschrift.
    pub fn new(w: &Writer) -> Self {
        let t = w.sel_text();
        let text = if w.has_text_sel() && t.lines().count() <= 8 { t.replace('\r', "") } else { String::new() };
        let mut d = LabelsDlg { text, sheet: 0, cols: 3, rows: 8, geo: [0.0; 6], single: false, at: (1, 1) };
        d.load();
        d
    }

    fn load(&mut self) {
        if let Some(s) = SHEETS.get(self.sheet) {
            self.cols = s.1 as i32;
            self.rows = s.2 as i32;
            self.geo = [s.3 * MM, s.4 * MM, s.5 * MM, s.6 * MM, s.7 * MM, s.8 * MM];
        }
    }

    /// Das Etiketten-Dokument nach den Eingaben.
    fn build(&self) -> Doc {
        let (cols, rows) = (self.cols.clamp(1, 10) as usize, self.rows.clamp(1, 30) as usize);
        let mut d = merge::labels(&self.text, cols, rows);
        let [lw, lh, ml, mt, gx, gy] = self.geo;
        let page_h = d.styles.page_or_default("Standard").p.h;
        if let Some(ps) = d.styles.page_style_mut("Standard") {
            ps.p.ml = ml;
            ps.p.mr = 0.0;
            ps.p.mt = mt;
            ps.p.mb = 0.0;
        }
        let pitch_w = lw + gx;
        let pitch_h = (lh + gy).min(((page_h - mt - 3.0) / rows as f32).floor());
        let mut cells = Vec::new();
        let body = d.story_mut(BODY);
        if let Some(Block::Table(t)) = body.blocks.first_mut() {
            let t = Arc::make_mut(t);
            t.cols = vec![pitch_w; cols];
            for (ri, r) in t.rows.iter_mut().enumerate() {
                r.h = RowHeight::Fixed(pitch_h);
                for (ci, c) in r.cells.iter().enumerate() {
                    cells.push((ri, ci, c.story));
                }
            }
        }
        // winziger Schlussabsatz hinter der Tabelle, damit keine leere zweite Seite entsteht
        if let Some(Block::Para(p)) = body.blocks.last_mut() {
            let p = Arc::make_mut(p);
            p.p.line_spacing = Some(LineSpacing::Fixed(1.0));
            p.p.space_before = Some(0.0);
            p.p.space_after = Some(0.0);
        }
        if self.single {
            for (ri, ci, story) in cells {
                if (ri as i32 + 1, ci as i32 + 1) != self.at {
                    d.stories.insert(story, Story::from_paras(vec![Para::new("Tabelleninhalt")]));
                }
            }
        }
        d
    }
}

impl Dialog for LabelsDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let custom = self.sheet >= SHEETS.len();
        let done = widgets::Dlg::new("w-labels", "Etiketten").width(620.0).ok("Neues Dokument erstellen").show(ctx, |ui| {
            widgets::group(ui, "Inhalt", |ui| {
                widgets::text_multi(ui, &mut self.text, "Text auf dem Etikett, z. B. die Anschrift", 4);
            });
            widgets::group(ui, "Etikettenbogen (A4)", |ui| {
                let mut items: Vec<(usize, &str)> = SHEETS.iter().enumerate().map(|(i, s)| (i, s.0)).collect();
                items.push((SHEETS.len(), "Benutzerdefiniert"));
                if widgets::row(ui, "Raster", |ui| widgets::combo(ui, "lbl-sheet", &mut self.sheet, &items)) {
                    self.load();
                }
                if custom {
                    widgets::row(ui, "Spalten, Zeilen", |ui| {
                        widgets::int(ui, &mut self.cols, 1..=10);
                        widgets::int(ui, &mut self.rows, 1..=30);
                    });
                    widgets::row(ui, "Breite, Höhe", |ui| {
                        widgets::len(ui, &mut self.geo[0], 10.0..=595.0);
                        widgets::len(ui, &mut self.geo[1], 10.0..=842.0);
                    });
                    widgets::row(ui, "Rand links, oben", |ui| {
                        widgets::len(ui, &mut self.geo[2], 0.0..=300.0);
                        widgets::len(ui, &mut self.geo[3], 0.0..=300.0);
                    });
                    widgets::row(ui, "Abstand quer, längs", |ui| {
                        widgets::len(ui, &mut self.geo[4], 0.0..=100.0);
                        widgets::len(ui, &mut self.geo[5], 0.0..=100.0);
                    });
                }
            });
            widgets::hint(ui, "Die Bögen von Avery Zweckform, Zweckform und Herma sind mit ihren Abmessungen eingetragen. Prüfe sie bei Abweichungen am Bogen und passe sie unter „Benutzerdefiniert“ an.");
            widgets::group(ui, "Was drucken?", |ui| {
                widgets::radio(ui, &mut self.single, false, "Ganze Seite mit demselben Etikett");
                widgets::radio(ui, &mut self.single, true, "Nur ein einzelnes Etikett (für angebrochene Bögen)");
                if self.single {
                    widgets::row(ui, "Zeile, Spalte", |ui| {
                        widgets::int(ui, &mut self.at.0, 1..=self.rows.max(1));
                        widgets::int(ui, &mut self.at.1, 1..=self.cols.max(1));
                    });
                }
            });
            // Vorschau des Bogens
            let (cols, rows) = (self.cols.clamp(1, 10) as usize, self.rows.clamp(1, 30) as usize);
            let [lw, lh, ml, mt, gx, gy] = self.geo;
            let page = (595.28, 841.89);
            let avail = ui.available_width();
            let (rect, painter) = widgets::preview(ui, egui::vec2(avail, 190.0));
            let k = ((rect.width() - 16.0) / page.0).min((rect.height() - 16.0) / page.1);
            let r = egui::Rect::from_center_size(rect.center(), egui::vec2(page.0 * k, page.1 * k));
            painter.rect_filled(r, 2.0, egui::Color32::WHITE);
            for ri in 0..rows {
                for ci in 0..cols {
                    let a = r.min + egui::vec2((ml + ci as f32 * (lw + gx)) * k, (mt + ri as f32 * (lh + gy)) * k);
                    let lr = egui::Rect::from_min_size(a, egui::vec2(lw * k, lh * k)).shrink(0.5);
                    let on = !self.single || (ri as i32 + 1, ci as i32 + 1) == self.at;
                    painter.rect_filled(lr, 2.0, if on { c(pal().accent_soft) } else { egui::Color32::from_gray(238) });
                    painter.rect_stroke(lr, 2.0, egui::Stroke::new(0.5, egui::Color32::from_gray(190)), egui::StrokeKind::Inside);
                }
            }
        });
        match done {
            widgets::Done::Ok => {
                files::new_from_doc(sh, self.build(), Images::new(), "Etiketten");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}
