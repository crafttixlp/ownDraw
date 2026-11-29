//! „Dokument schützen“, „Version speichern“, „Versionen“ und „Änderungen verwalten“.

use super::*;
use crate::session;
use owndraw_core::office::objects::protect_hash;
use owndraw_core::ownwrite::track::{self, Change, ChangeKind, Which};
use owndraw_core::ownwrite::{nav, BODY};

/// Passwortfeld im Stil der anderen Textfelder.
fn password(ui: &mut egui::Ui, v: &mut String, hint: &str) {
    let r = ui.add(
        egui::TextEdit::singleline(v)
            .password(true)
            .desired_width(f32::INFINITY)
            .font(egui::FontId::proportional(fs::BODY))
            .background_color(c(pal().sunken))
            .hint_text(RichText::new(hint).color(c(pal().disabled)))
            .margin(egui::Margin::symmetric(10, 5))
            .min_size(egui::vec2(0.0, 28.0)),
    );
    ui.painter().rect_stroke(r.rect, egui::CornerRadius::same(style::btn_r()), egui::Stroke::new(1.0, c(pal().line)), egui::StrokeKind::Inside);
}

// ---------------------------------------------------------------- Dokument schützen

/// Dialog „Dokument schützen“.
pub struct ProtectDlg {
    on: bool,
    pw: String,
    pw2: String,
    /// Stufe: 0 nur lesen, 1 nur Kommentare, 2 nur Änderungen aufzeichnen, 3 nur Formulare ausfüllen.
    mode: u8,
}

impl ProtectDlg {
    /// Merkt, ob das Dokument schon geschützt ist.
    pub fn new(w: &Writer) -> Self {
        ProtectDlg { on: !w.d.set.protect.is_empty(), pw: String::new(), pw2: String::new(), mode: 0 }
    }
}

impl Dialog for ProtectDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ok_on = self.on || self.pw == self.pw2;
        let ok_label = if self.on { "Schutz aufheben" } else { "Schützen" };
        let done = widgets::Dlg::new("w-protect", "Dokument schützen").width(460.0).ok(ok_label).ok_enabled(ok_on).show(ctx, |ui| {
            if self.on {
                widgets::hint(ui, "Das Dokument ist geschützt. Gib das Kennwort ein, um es wieder zu bearbeiten. Ohne Kennwort: Feld leer lassen.");
                password(ui, &mut self.pw, "Kennwort");
            } else {
                widgets::group(ui, "Was ist erlaubt?", |ui| {
                    widgets::radio(ui, &mut self.mode, 0, "Nur lesen – Kopieren und Drucken bleiben möglich");
                    widgets::radio(ui, &mut self.mode, 1, "Nur Kommentare schreiben");
                    widgets::radio(ui, &mut self.mode, 2, "Nur Änderungen aufzeichnen");
                    widgets::radio(ui, &mut self.mode, 3, "Nur Formulare ausfüllen");
                    widgets::hint(ui, match self.mode {
                        1 => "Der Text bleibt gesperrt, Kommentare lassen sich einfügen und bearbeiten.",
                        2 => "Jede Änderung wird aufgezeichnet und lässt sich nicht ausschalten; Änderungen annehmen oder ablehnen ist gesperrt.",
                        3 => "Nur Formularfelder (Steuerelemente, Inhaltssteuerelemente) lassen sich ausfüllen, der übrige Text bleibt gesperrt.",
                        _ => "Das Dokument lässt sich nicht ändern.",
                    });
                });
                widgets::group(ui, "Kennwort (freiwillig)", |ui| {
                    password(ui, &mut self.pw, "Kennwort");
                    if !self.pw.is_empty() {
                        password(ui, &mut self.pw2, "Kennwort wiederholen");
                        if self.pw != self.pw2 {
                            ui.label(RichText::new("Die Kennwörter sind verschieden.").size(fs::SMALL).color(c(pal().danger_text)));
                        }
                    }
                    widgets::hint(ui, "Ohne Kennwort kann jeder den Schutz wieder aufheben. Vergessene Kennwörter lassen sich nicht wiederherstellen.");
                });
            }
        });
        match done {
            widgets::Done::Ok => {
                if self.on {
                    let cur = w.d.set.protect.clone();
                    if protect_hash(&self.pw) == cur || (self.pw.is_empty() && cur == "1") {
                        w.apply(sh.now, |d| {
                            d.set.protect.clear();
                            d.set.protect_mode = 0;
                        });
                        sh.toast("Schutz aufgehoben");
                        false
                    } else {
                        sh.toast("Falsches Kennwort");
                        self.pw.clear();
                        true
                    }
                } else {
                    let h = protect_hash(&self.pw);
                    let mode = self.mode;
                    w.apply(sh.now, |d| {
                        d.set.protect = h;
                        d.set.protect_mode = mode;
                        if mode == 2 {
                            d.set.track = true;
                        }
                    });
                    sh.toast("Dokument geschützt");
                    false
                }
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Version speichern

/// Dialog „Version speichern“.
pub struct SaveVersionDlg {
    text: String,
    count: usize,
}

impl SaveVersionDlg {
    /// Leerer Kommentar.
    pub fn new(w: &Writer) -> Self {
        SaveVersionDlg { text: String::new(), count: w.d.versions.len() }
    }
}

impl Dialog for SaveVersionDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-saveversion", "Version speichern").width(460.0).ok("Speichern").show(ctx, |ui| {
            widgets::row(ui, "Kommentar", |ui| widgets::text_multi(ui, &mut self.text, "Was ist der Stand? z. B. „Vor dem Versand“", 3));
            widgets::hint(ui, "Eine Version ist eine Sicherung des jetzigen Stands, zu der du später zurückkehren oder die du vergleichen kannst.");
            if self.count >= track::MAX_VERSIONS {
                widgets::hint(ui, &format!("Es gibt schon {} Versionen, das ist das Höchstmaß. Die älteste fällt weg.", self.count));
            }
        });
        match done {
            widgets::Done::Ok => {
                let name = if self.text.trim().is_empty() { format!("Version {}", self.count + 1) } else { self.text.trim().to_string() };
                let (author, time) = (w.author.clone(), session::rfc3339_now());
                w.apply(sh.now, |d| track::save_version(d, &name, &author, &time));
                sh.toast("Version gespeichert");
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Versionen

/// Dialog „Versionen“.
#[derive(Default)]
pub struct VersionsDlg {
    sel: usize,
}

impl Dialog for VersionsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let now = sh.now;
        let n = w.d.versions.len();
        // Anzeige: neueste zuerst; Zeile i entspricht Version n-1-i
        let items: Vec<String> = w.d.versions.iter().rev().map(|v| format!("{}   {}   {}", fmt_time(&v.time), if v.author.is_empty() { "–" } else { &v.author }, v.name)).collect();
        self.sel = self.sel.min(n.saturating_sub(1));
        let idx = n.checked_sub(1 + self.sel);
        let mut act = None;
        let ro = w.read_only();
        let done = widgets::Dlg::new("w-versions", "Versionen").width(600.0).ok("").cancel("Schließen").show(ctx, |ui| {
            if items.is_empty() {
                widgets::hint(ui, "Noch keine Versionen. Mit „Version speichern“ sicherst du den jetzigen Stand.");
            } else {
                dim(ui, "Datum        Autor        Kommentar");
                widgets::list_box(ui, "versions-list", &items, &mut self.sel, 200.0);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Öffnen", false, idx.is_some()) {
                    act = Some(0);
                }
                if btn(ui, "Vergleichen", false, idx.is_some() && !ro) {
                    act = Some(1);
                }
                if btn(ui, "Wiederherstellen", true, idx.is_some() && !ro) {
                    act = Some(2);
                }
                if btn(ui, "Löschen", false, idx.is_some() && !ro) {
                    act = Some(3);
                }
                if btn(ui, "Neue Version …", false, !ro) {
                    act = Some(4);
                }
            });
            widgets::hint(ui, "Öffnen zeigt die Version als neues Dokument. Vergleichen markiert die Unterschiede zu dieser Version als Änderungen. Beim Wiederherstellen wird der jetzige Stand vorher selbst als Version gesichert.");
        });
        let (author, time) = (w.author.clone(), session::rfc3339_now());
        match (act, idx) {
            (Some(0), Some(i)) => {
                if let Some(d) = track::version_doc(&w.d, i) {
                    let name = format!("{} ({})", w.name(), w.d.versions[i].name);
                    files::new_from_doc(sh, d, w.doc.images.files.clone(), &name);
                }
                return false;
            }
            (Some(1), Some(i)) => {
                if let Some(old) = track::version_doc(&w.d, i) {
                    w.begin(Edit::Other, now);
                    w.d = track::compare(&old, &w.d, &author, &time);
                    w.view.show_changes = true;
                    let p = nav::story_start(&w.d, BODY);
                    w.set_cur(p, false);
                    w.changed(now);
                    let k = track::changes(&w.d).len();
                    sh.toast(&if k == 0 { "Keine Unterschiede gefunden".to_string() } else { format!("{k} Unterschiede als Änderungen markiert") });
                }
                return false;
            }
            (Some(2), Some(i)) => {
                w.begin(Edit::Other, now);
                if track::restore_version(&mut w.d, i, &author, &time) {
                    let p = nav::story_start(&w.d, BODY);
                    w.set_cur(p, false);
                    sh.toast("Version wiederhergestellt");
                }
                w.changed(now);
                return false;
            }
            (Some(3), Some(i)) => {
                w.apply(now, |d| {
                    d.versions.remove(i);
                });
            }
            (Some(4), _) => {
                w.dlg = Some(Box::new(SaveVersionDlg::new(w)));
                return false;
            }
            _ => {}
        }
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}

// ---------------------------------------------------------------- Änderungen verwalten

/// Dialog „Änderungen verwalten“: bleibt offen.
#[derive(Default)]
pub struct TrackManageDlg {
    author: String,
    kind: u8,
    date: u8,
    sel: Option<usize>,
    cache: Option<(u64, Vec<Change>)>,
    /// Kommentar zur gewählten Änderung (Eingabe) und die Änderung, zu der er gehört.
    rc: String,
    rc_rev: u32,
}

fn kind_label(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Ins => "Eingefügt",
        ChangeKind::Del => "Gelöscht",
        ChangeKind::Fmt => "Formatiert",
    }
}

impl Dialog for TrackManageDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let now = sh.now;
        if self.cache.as_ref().map(|c| c.0) != Some(w.rev) {
            self.cache = Some((w.rev, track::changes(&w.d)));
        }
        let all: Vec<Change> = self.cache.as_ref().map(|c| c.1.clone()).unwrap_or_default();
        let rev_info = |id: u32| w.d.revs.iter().find(|r| r.id == id).map(|r| (r.author.clone(), r.time.clone())).unwrap_or_default();
        let today = session::rfc3339_now();
        let any_author = "Alle Autoren".to_string();
        if self.author.is_empty() {
            self.author = any_author.clone();
        }
        let mut authors = vec![any_author.clone()];
        for r in &w.d.revs {
            if !r.author.is_empty() && !authors.contains(&r.author) && all.iter().any(|c| c.rev == r.id) {
                authors.push(r.author.clone());
            }
        }
        let pass = |c: &Change| {
            let (a, t) = rev_info(c.rev);
            (self.author == any_author || a == self.author)
                && match self.kind {
                    1 => c.kind == ChangeKind::Ins,
                    2 => c.kind == ChangeKind::Del,
                    3 => c.kind == ChangeKind::Fmt,
                    _ => true,
                }
                && match self.date {
                    1 => t.get(..10) == today.get(..10),
                    2 => t.get(..7) == today.get(..7),
                    3 => t.get(..4) == today.get(..4),
                    _ => true,
                }
        };
        let shown: Vec<Change> = all.iter().filter(|c| pass(c)).cloned().collect();
        let filtered = self.author != any_author || self.kind != 0 || self.date != 0;
        let ro = w.read_only();
        let mut act = None;
        let mut jump = None;
        let mut save_note: Option<(u32, String)> = None;
        let closed = float(ctx, "trackmanage", "Änderungen verwalten", 460.0, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                widgets::combo_str(ui, "tm-author", &mut self.author, &authors, 0.0);
                widgets::combo(ui, "tm-kind", &mut self.kind, &[(0u8, "Alle Aktionen"), (1, "Eingefügt"), (2, "Gelöscht"), (3, "Formatiert")]);
                widgets::combo(ui, "tm-date", &mut self.date, &[(0u8, "Jederzeit"), (1, "Heute"), (2, "Dieser Monat"), (3, "Dieses Jahr")]);
            });
            dim(ui, &if all.is_empty() { "Keine Änderungen".to_string() } else if filtered { format!("{} von {} Änderungen", shown.len(), all.len()) } else { format!("{} Änderungen", all.len()) });
            if all.is_empty() {
                widgets::hint(ui, "Schalte „Änderungen aufzeichnen“ ein – dann wird jede Änderung farbig markiert und erscheint hier.");
            }
            let p = pal();
            for (i, ch) in shown.iter().enumerate() {
                let (who, when) = rev_info(ch.rev);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::click());
                let selected = self.sel == Some(i);
                if selected || resp.hovered() {
                    ui.painter().rect_filled(rect, egui::CornerRadius::same(style::btn_r()), c(if selected { p.accent_soft } else { p.hover }));
                }
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))));
                child.spacing_mut().item_spacing.y = 2.0;
                child.horizontal(|ui| {
                    let col = match ch.kind {
                        ChangeKind::Ins => p.accent,
                        ChangeKind::Del => p.danger_text,
                        ChangeKind::Fmt => p.dim,
                    };
                    ui.label(RichText::new(kind_label(ch.kind)).size(fs::SMALL).strong().color(c(col)));
                    let note = track::rev_comment(&w.d, ch.rev);
                    let note = if note.is_empty() { String::new() } else { format!("  „{}“", note.replace('\n', " ")) };
                    ui.add(egui::Label::new(RichText::new(format!("{}  {}{}", if who.is_empty() { "–" } else { &who }, fmt_time(&when), note)).size(fs::SMALL).color(c(p.dim))).truncate());
                });
                let t = ch.text.replace('\n', " ");
                let t = if t.trim().is_empty() { "(Absatzwechsel oder Format)".to_string() } else { t };
                let rt = RichText::new(t).size(fs::BODY).color(c(p.text));
                child.add(egui::Label::new(if ch.kind == ChangeKind::Del { rt.strikethrough() } else { rt }).truncate());
                if resp.clicked() {
                    self.sel = Some(i);
                    jump = Some(i);
                }
            }
            // Kommentar zur gewählten Änderung
            if let Some(ch) = self.sel.and_then(|i| shown.get(i)) {
                if self.rc_rev != ch.rev {
                    self.rc_rev = ch.rev;
                    self.rc = track::rev_comment(&w.d, ch.rev);
                }
                ui.add_space(sp::S);
                widgets::text_multi(ui, &mut self.rc, "Kommentar zur Änderung (Warum?)", 2);
                if btn(ui, "Kommentar speichern", false, !ro && self.rc.trim() != track::rev_comment(&w.d, ch.rev)) {
                    save_note = Some((ch.rev, self.rc.clone()));
                }
            }
            ui.add_space(sp::S);
            let one = self.sel.is_some_and(|i| i < shown.len()) && !ro;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = sp::S;
                if btn(ui, "Annehmen", true, one) {
                    act = Some(0);
                }
                if btn(ui, "Ablehnen", false, one) {
                    act = Some(1);
                }
                if btn(ui, if filtered { "Alle angezeigten annehmen" } else { "Alle annehmen" }, false, !shown.is_empty() && !ro) {
                    act = Some(2);
                }
                if btn(ui, if filtered { "Alle angezeigten ablehnen" } else { "Alle ablehnen" }, false, !shown.is_empty() && !ro) {
                    act = Some(3);
                }
            });
        });
        if let Some((rev, text)) = save_note {
            w.apply(now, |d| track::set_rev_comment(d, rev, &text));
        }
        if let Some(i) = jump {
            if let Some(ch) = shown.get(i) {
                w.select(ch.a, ch.b);
                w.reveal = true;
            }
        }
        if let Some(a) = act {
            let accept = a == 0 || a == 2;
            w.begin(Edit::Other, now);
            let run = |d: &mut owndraw_core::ownwrite::Doc, wh: Which| if accept { track::accept(d, wh) } else { track::reject(d, wh) };
            match a {
                0 | 1 => {
                    if let Some(ch) = self.sel.and_then(|i| shown.get(i)) {
                        run(&mut w.d, Which::Range(ch.a, ch.b));
                    }
                }
                _ if !filtered => {
                    run(&mut w.d, Which::All);
                }
                _ => {
                    // von hinten nach vorn, damit frühere Stellen gültig bleiben
                    for ch in shown.iter().rev() {
                        run(&mut w.d, Which::Range(ch.a, ch.b));
                    }
                }
            }
            w.changed(now);
            self.sel = None;
        }
        !closed
    }
}
