//! Hilfe: Direkthilfe (Erklärung zu einem angeklickten Befehl), Tipp des Tages, Lizenzinformationen, Feedback senden,
//! Nach Updates suchen. Die Texte stammen aus der Anleitung (`crates/owndraw/tutorial.json`).

use super::*;
use crate::ui::tutorial;

const LICENSE: &str = include_str!("../../../../../../../LICENSE");
const FONT_LICENSE: &str = include_str!("../../../../../../owndraw-core/fonts/OFL.txt");

fn dw(ctx: &egui::Context, w: f32) -> f32 {
    w.min(ctx.content_rect().width() - 24.0)
}

/// Eintrag der Anleitung zu einem Befehl (`covers: ownwrite:<Name>`).
fn entry_of(c: Cmd) -> Option<&'static tutorial::Entry> {
    let name = cmd::info(c)?.name;
    let key = format!("ownwrite:{name}");
    tutorial::data().categories.iter().flat_map(|k| k.entries.iter()).find(|e| e.covers.iter().any(|x| *x == key))
}

/// Direkthilfe: erklärt den Befehl `c` statt ihn auszuführen.
pub fn explain(w: &mut Writer, c: Cmd) {
    let info = cmd::info(c);
    let label = info.map(|i| i.label.trim_end_matches('…').trim().to_string()).unwrap_or_default();
    let keys = info.map(cmd::keys_of).unwrap_or("").to_string();
    let d = match entry_of(c) {
        Some(e) => ExplainDlg { title: label, head: e.title.clone(), text: e.text.clone(), how: e.how.clone(), keys },
        None => ExplainDlg { title: label, head: String::new(), text: "Zu diesem Befehl gibt es noch keine Beschreibung in der Anleitung.".into(), how: Vec::new(), keys },
    };
    w.dlg = Some(Box::new(d));
}

/// Erklärung eines Befehls (Direkthilfe).
pub struct ExplainDlg {
    title: String,
    head: String,
    text: String,
    how: Vec<String>,
    keys: String,
}

impl Dialog for ExplainDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, _sh: &mut Shared) -> bool {
        let t = format!("Direkthilfe: {}", self.title);
        let done = widgets::Dlg::new("w-explain", &t).width(dw(ctx, 520.0)).ok("").cancel("Schließen").show(ctx, |ui| {
            if !self.head.is_empty() {
                ui.label(RichText::new(&self.head).size(fs::SECTION).strong().color(c(pal().text)));
            }
            ui.label(RichText::new(&self.text).size(fs::BODY).color(c(pal().text)));
            if !self.keys.is_empty() {
                ui.label(RichText::new(format!("Tastenkürzel: {}", self.keys)).size(fs::BODY).strong().color(c(pal().accent)));
            }
            if !self.how.is_empty() {
                widgets::group(ui, "So geht es", |ui| {
                    for h in &self.how {
                        ui.label(RichText::new(format!("• {h}")).size(fs::SMALL).color(c(pal().dim)));
                    }
                });
            }
        });
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}

/// Alle Tipps: Titel und Text der Einträge zu OwnWrite.
pub fn tips() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    for k in &tutorial::data().categories {
        if k.id == "textdokument" || k.id == "tipps" {
            for e in &k.entries {
                if k.id == "tipps" && !e.id.contains("text") {
                    continue;
                }
                v.push((e.title.clone(), e.text.clone()));
            }
        }
    }
    v
}

/// Tipp des Tages: ein Tipp aus der Anleitung, „Nächster Tipp“, beim Start abschaltbar.
pub struct TipDlg {
    idx: usize,
    tips: Vec<(String, String)>,
    on: bool,
    /// Beim Start als Karte am Rand gezeigt: nicht modal, das Dokument bleibt bedienbar (Tippen geht in den Text).
    card: bool,
}

impl TipDlg {
    pub fn new(w: &Writer) -> Self {
        let tips = tips();
        let idx = if tips.is_empty() { 0 } else { w.opts.tip_index as usize % tips.len() };
        TipDlg { idx, tips, on: w.opts.tip_start, card: false }
    }

    /// Inhalt: Tipp, Zähler, Schalter „beim Start zeigen“.
    fn body(&mut self, ui: &mut egui::Ui) {
        match self.tips.get(self.idx) {
            Some((t, x)) => {
                ui.label(RichText::new(t).size(fs::SECTION).strong().color(c(pal().text)));
                ui.label(RichText::new(x).size(fs::BODY).color(c(pal().text)));
                dim(ui, &format!("Tipp {} von {}", self.idx + 1, self.tips.len()));
            }
            None => widgets::hint(ui, "Es gibt keine Tipps."),
        }
        ui.add_space(sp::S);
        widgets::check(ui, &mut self.on, "Tipp des Tages beim Start zeigen");
    }

    /// Karte unten rechts (ohne Abdunkeln, ohne Fokus). Liefert dasselbe wie der Dialog.
    fn show_card(&mut self, ctx: &egui::Context) -> widgets::Done {
        let mut done = widgets::Done::Open;
        let width = dw(ctx, 380.0);
        egui::Window::new("Tipp des Tages")
            .id(egui::Id::unique("w-tip-card"))
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .frame(style::card().inner_margin(egui::Margin::same(sp::L as i8)))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -40.0))
            .fixed_size(egui::vec2(width, 0.0))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = sp::S;
                ui.label(RichText::new("Tipp des Tages").size(fs::SECTION + 2.0).strong().color(c(pal().text)));
                self.body(ui);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = sp::S;
                    if style::outline_btn(ui, "Nächster Tipp", 30.0).clicked() {
                        done = widgets::Done::Extra(0);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if style::primary_btn(ui, "Schließen", 30.0).clicked() {
                            done = widgets::Done::Ok;
                        }
                    });
                });
            });
        done
    }
}

/// Tipp des Tages beim Öffnen eines Dokuments: als Karte, die das Schreiben nicht blockiert.
pub fn tip_card(w: &Writer) -> Box<dyn Dialog> {
    Box::new(TipDlg { card: true, ..TipDlg::new(w) })
}

impl Dialog for TipDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let done = if self.card {
            self.show_card(ctx)
        } else {
            let mut body = |ui: &mut egui::Ui| self.body(ui);
            widgets::Dlg::new("w-tip", "Tipp des Tages").width(dw(ctx, 520.0)).ok("Schließen").cancel("").extra(&["Nächster Tipp"]).show(ctx, |ui| body(ui))
        };
        let keep = match done {
            widgets::Done::Open => true,
            widgets::Done::Extra(_) => {
                if !self.tips.is_empty() {
                    self.idx = (self.idx + 1) % self.tips.len();
                }
                true
            }
            _ => false,
        };
        if w.opts.tip_start != self.on || !keep {
            w.opts.tip_start = self.on;
            w.opts.tip_index = ((self.idx + if keep { 0 } else { 1 }) % self.tips.len().max(1)) as u32;
            w.opts.save(sh);
        }
        keep
    }
}

/// Lizenzinformationen.
pub struct LicenseDlg {
    tab: usize,
}

impl Default for LicenseDlg {
    fn default() -> Self {
        LicenseDlg { tab: 0 }
    }
}

impl Dialog for LicenseDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, _sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-license", "Lizenzinformationen").width(dw(ctx, 640.0)).ok("").cancel("Schließen").show(ctx, |ui| {
            ui.label(RichText::new(format!("OwnWrite (OwnDraw {})", env!("CARGO_PKG_VERSION"))).size(fs::SECTION).strong().color(c(pal().text)));
            widgets::tabs(ui, &mut self.tab, &["Programm", "Schriften"]);
            let (text, note) = if self.tab == 0 { (LICENSE, "Das Programm steht unter der folgenden Lizenz:") } else { (FONT_LICENSE, "Die eingebauten Schriften (OwnDraw Serif, Sans, Mono, Antiqua, Office) stehen unter der SIL Open Font License:") };
            dim(ui, note);
            egui::ScrollArea::vertical().id_salt(("w-license-text", self.tab)).max_height(320.0).show(ui, |ui| {
                ui.label(RichText::new(text).size(fs::SMALL).monospace().color(c(pal().text)));
            });
        });
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}

/// Prozentkodierung für Adressteile.
pub fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

/// Adresse für ein neues GitHub-Anliegen mit Titel und Text; `None` ohne bekannte Projektadresse.
pub fn feedback_url(repo: &str, title: &str, body: &str) -> Option<String> {
    let repo = repo.trim().trim_matches('/');
    if repo.is_empty() || !repo.contains('/') {
        return None;
    }
    let b: String = body.chars().take(3000).collect();
    Some(format!("https://github.com/{repo}/issues/new?title={}&body={}", url_encode(title), url_encode(&b)))
}

/// Feedback senden: Text schreiben, danach öffnet sich die Meldeseite des Projekts (Web-App mit Server: das
/// bestehende „Fehler melden“).
pub struct FeedbackDlg {
    kind: usize,
    text: String,
}

impl Default for FeedbackDlg {
    fn default() -> Self {
        FeedbackDlg { kind: 0, text: String::new() }
    }
}

impl Dialog for FeedbackDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let kinds = ["Fehler", "Wunsch", "Lob"];
        let ok = !self.text.trim().is_empty();
        let done = widgets::Dlg::new("w-feedback", "Feedback senden").width(dw(ctx, 520.0)).ok("Senden").cancel("Abbrechen").ok_enabled(ok).show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, k) in kinds.iter().enumerate() {
                    if style::chip(ui, k, self.kind == i, 30.0).clicked() {
                        self.kind = i;
                    }
                }
            });
            widgets::text_multi(ui, &mut self.text, "Was ist dir aufgefallen?", 7);
            widgets::hint(ui, "Beim Senden öffnet sich die Meldeseite des Projekts mit deinem Text. Versionsangabe und Betriebssystem werden angehängt, kein Dokumentinhalt.");
        });
        match done {
            widgets::Done::Ok => {
                if crate::ui::bug_report_available() {
                    crate::ui::open_bug_report(sh);
                } else {
                    let os = std::env::consts::OS;
                    let body = format!("{}\n\n---\nOwnWrite, OwnDraw {} ({os})", self.text.trim(), env!("CARGO_PKG_VERSION"));
                    let title = format!("{}: {}", kinds[self.kind], self.text.trim().lines().next().unwrap_or("").chars().take(60).collect::<String>());
                    match feedback_url(&sh.settings.update_repo, &title, &body) {
                        Some(u) => sh.platform.open_url(&u),
                        None => {
                            ctx.copy_text(body);
                            sh.toast_for("Es ist keine Projektadresse eingestellt. Der Text liegt in der Zwischenablage.", 4.0);
                        }
                    }
                }
                let _ = w;
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Nach Updates suchen (der bestehende Bereich „Updates“ der Einstellungen im Fenster).
pub struct UpdateDlg;

impl Dialog for UpdateDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-update", "Nach Updates suchen").width(dw(ctx, 560.0)).ok("").cancel("Schließen").show(ctx, |ui| {
            #[cfg(not(target_arch = "wasm32"))]
            crate::ui::update::section(ui, &mut sh.settings, &*sh.platform);
            #[cfg(target_arch = "wasm32")]
            {
                let _ = &sh;
                widgets::hint(ui, "Die Web-App aktualisiert sich selbst: Lade die Seite neu, um die neueste Version zu bekommen.");
            }
        });
        matches!(done, widgets::Done::Open | widgets::Done::Ok | widgets::Done::Extra(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse_fuer_rueckmeldung() {
        assert_eq!(url_encode("a b&ä"), "a%20b%26%C3%A4");
        let u = feedback_url("eigner/projekt", "Fehler: x", "Text y").unwrap();
        assert!(u.starts_with("https://github.com/eigner/projekt/issues/new?title=Fehler%3A%20x&body=Text%20y"), "{u}");
        assert!(feedback_url("", "a", "b").is_none());
        assert!(feedback_url("ohne-schraegstrich", "a", "b").is_none());
    }

    #[test]
    fn tipps_und_erklaerung_vorhanden() {
        assert!(tips().len() >= 20);
        // jeder Befehl mit Anleitungseintrag liefert ihn
        assert!(entry_of(Cmd::Bold).is_some());
        assert!(entry_of(Cmd::Help).is_some());
    }

    #[test]
    fn lizenztexte_nicht_leer() {
        assert!(LICENSE.contains("License") && FONT_LICENSE.contains("OFL") || FONT_LICENSE.contains("Open Font License"));
    }
}
