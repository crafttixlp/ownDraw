//! Dialoge: Suchen und Ersetzen, Wörter zählen, Eigenschaften, Rechtschreibung, Schutz, Versionen, Änderungen,
//! Tastenkürzel, Speichern unter, Export, Einfügen, Vorlagen, Seriendruck, Umschlag, Etiketten.
//!
//! Aufteilung: `find` (Suchen und Ersetzen), `stats` (Wörter zählen, Eigenschaften), `spell` (Rechtschreibung),
//! `review` (Schutz, Versionen, Änderungen verwalten), `export` (Speichern unter, Export, Inhalte einfügen,
//! Tastenkürzel, Über), `templates` (Neu aus Vorlage, Als Vorlage speichern), `mail` (Seriendruck, Umschlag, Etiketten).

mod access;
pub mod dicts;
pub mod customize;
pub mod dataswap;
mod druck;
mod export;
mod find;
mod help;
mod mail;
pub mod options;
mod redact;
mod review;
mod shortcuts;
mod spell;
mod stats;
mod templates;
mod wizard;
mod versand;

use super::super::{cmd, files, narrow, widgets, Cmd, Dialog, Edit, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{Align, Layout, RichText};

/// Öffnet den Dialog zu `c`, wenn er in diese Gruppe gehört.
pub fn open(c: Cmd, w: &mut Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    let d: Box<dyn Dialog> = match c {
        Cmd::Replace => Box::new(find::ReplaceDlg::new(w)),
        Cmd::WordCount => Box::new(stats::WordCountDlg::default()),
        Cmd::DocProps => Box::new(stats::DocPropsDlg::new(w)),
        Cmd::Spelling => Box::new(spell::SpellDlg::new(w, sh)),
        Cmd::Thesaurus => Box::new(spell::ThesaurusDlg::new(w)),
        Cmd::Dictionaries => Box::new(dicts::DictsDlg::default()),
        Cmd::Protect => Box::new(review::ProtectDlg::new(w)),
        Cmd::SaveVersion => Box::new(review::SaveVersionDlg::new(w)),
        Cmd::Versions => Box::new(review::VersionsDlg::default()),
        Cmd::TrackManage => Box::new(review::TrackManageDlg::default()),
        Cmd::Shortcuts => Box::new(shortcuts::ShortcutsDlg::default()),
        Cmd::CustomizeBars => Box::new(customize::CustomizeDlg::default()),
        Cmd::AccessCheck => Box::new(access::AccessDlg::default()),
        Cmd::Redact => Box::new(redact::RedactDlg::new()),
        Cmd::RedactAuto => Box::new(redact::RedactAutoDlg::new()),
        Cmd::ManageTemplates => Box::new(wizard::ManageTemplatesDlg::new()),
        Cmd::LetterWizard => Box::new(wizard::LetterWizardDlg::new(w)),
        Cmd::BusinessCards => Box::new(wizard::CardsDlg::new(w)),
        Cmd::NewFax => Box::new(wizard::FaxWizardDlg::new(w)),
        Cmd::NewAgenda => Box::new(wizard::AgendaWizardDlg::new(w)),
        Cmd::TipOfDay => {
            // die Karte vom Start weicht dem Dialog
            w.tip = None;
            Box::new(help::TipDlg::new(w))
        }
        Cmd::License => Box::new(help::LicenseDlg::default()),
        Cmd::Feedback => Box::new(help::FeedbackDlg::default()),
        Cmd::CheckUpdate => Box::new(help::UpdateDlg),
        Cmd::Options => Box::new(options::OptionsDlg::new(w)),
        // Benutzerdaten: dieselbe Karte wie in den Optionen (eine Quelle für Absender, Briefe, Kommentare, Änderungen)
        Cmd::UserData => Box::new(options::OptionsDlg::new(w).at(options::USER_PAGE)),
        Cmd::About => Box::new(export::AboutDlg),
        Cmd::SaveAs => Box::new(export::ExportDlg::new(w, true)),
        Cmd::Export => Box::new(export::ExportDlg::new(w, false)),
        Cmd::PasteSpecial => Box::new(export::PasteSpecialDlg::new(w, sh)),
        Cmd::DocConverter => Box::new(export::ConvertDlg::default()),
        Cmd::EditLinks => Box::new(export::LinksDlg),
        Cmd::NewFromTemplate => Box::new(templates::NewFromTemplateDlg::default()),
        Cmd::SaveAsTemplate => Box::new(templates::SaveAsTemplateDlg::new(sh)),
        Cmd::MergeData => Box::new(mail::MergeDataDlg::new(w)),
        Cmd::MergeRun => Box::new(mail::MergeRunDlg::new(w)),
        Cmd::Envelope => Box::new(mail::EnvelopeDlg::new(w)),
        Cmd::Labels => Box::new(mail::LabelsDlg::new(w)),
        Cmd::Print => Box::new(druck::PrintDlg::new(w)),
        Cmd::ExportPdf => Box::new(druck::PdfOptDlg::new(w)),
        Cmd::SendMail => Box::new(versand::SendMailDlg::new(w)),
        Cmd::AutoAbstract => Box::new(versand::AutoAbstractDlg::default()),
        Cmd::HtmlDocs => Box::new(versand::HtmlDocsDlg::default()),
        Cmd::CommentsDeleteBy => Box::new(versand::DeleteByAuthorDlg::new(w)),
        Cmd::RevComment => Box::new(versand::RevCommentDlg::new(w)?),
        _ => return None,
    };
    Some(d)
}

/// Breite eines Dialogs, auf den Bildschirm begrenzt.
pub(super) fn help_width(ctx: &egui::Context, w: f32) -> f32 {
    w.min(ctx.content_rect().width() - 24.0).max(200.0)
}

pub use access::{issue_row, jump};
pub use help::{explain, tip_card};
pub use spell::{load_settings as load_spell_settings, save_settings as save_spell_settings, synonyms_at, GrammarInfoDlg};
pub use wizard::LoadStylesDlg;
pub use export::ConvertDlg;

/// „Eigenschaften“ auf der Karte „Sicherheit“ (Schreibschutz aufheben).
pub fn security_dlg(w: &mut Writer) -> impl Dialog {
    stats::DocPropsDlg::security(w)
}

/// Nicht abdunkelndes, verschiebbares Fenster für Dialoge, die offen bleiben (Suchen, Zählen, Rechtschreibung …).
/// Unten steht „Schließen“. Liefert `true`, wenn es geschlossen werden soll (Knopf, Kreuz oder Esc).
/// (`widgets::Dlg` ist immer modal; darum hier ein eigener Rahmen.)
pub(super) fn float(ctx: &egui::Context, id: &str, title: &str, width: f32, body: impl FnOnce(&mut egui::Ui)) -> bool {
    let screen = ctx.content_rect();
    let nar = narrow(ctx);
    let w = if nar { screen.width() - 16.0 } else { width.min(screen.width() - 24.0) };
    let inner = w - 2.0 * sp::L;
    let max_h = (screen.height() - 190.0).max(120.0);
    let mut open = true;
    let mut close = false;
    let win = egui::Window::new(RichText::new(title).size(fs::SECTION + 3.0).strong().color(c(pal().text)))
        .id(egui::Id::unique(("owd_tool", id)))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .frame(style::card().inner_margin(egui::Margin::same(sp::L as i8)));
    let win = if nar { win.anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -8.0)) } else { win.default_pos(egui::pos2((screen.right() - w - 24.0).max(8.0), screen.top() + 84.0)) };
    win.show(ctx, |ui| {
        ui.set_width(inner);
        ui.spacing_mut().item_spacing.y = sp::S;
        egui::ScrollArea::vertical().id_salt(("owd_tool_body", id)).max_height(max_h).auto_shrink([false, true]).show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
        ui.add_space(sp::XS);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if style::plain_btn(ui, "Schließen", 34.0).clicked() {
                close = true;
            }
        });
    });
    !open || close || ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

/// Kleine, gedämpfte Beschriftung.
pub(super) fn dim(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t).size(fs::SMALL).color(c(pal().dim)));
}

/// Knopf mit Zustand: `primary` hervorgehoben, `on` false = grau und ohne Wirkung.
pub(super) fn btn(ui: &mut egui::Ui, label: &str, primary: bool, on: bool) -> bool {
    ui.add_enabled_ui(on, |ui| if primary { style::primary_btn(ui, label, 34.0) } else { style::outline_btn(ui, label, 34.0) }.clicked()).inner
}

/// Zeit „JJJJ-MM-TTTHH:MM…“ als „TT.MM.JJJJ HH:MM“.
pub(super) fn fmt_time(s: &str) -> String {
    let (d, t) = s.split_once('T').unwrap_or((s, ""));
    let p: Vec<&str> = d.split('-').collect();
    if p.len() != 3 {
        return if s.is_empty() { "–".into() } else { s.to_string() };
    }
    match t.get(..5) {
        Some(h) => format!("{} {}", super::super::custom::fmt_date(p[0], p[1], p[2], super::super::custom::locale()), h),
        None => super::super::custom::fmt_date(p[0], p[1], p[2], super::super::custom::locale()),
    }
}

/// Ganze Zahl mit Punkt als Tausendertrenner.
pub(super) fn thousands(n: usize) -> String {
    super::super::custom::group_digits(n, super::super::custom::locale())
}

/// Kennwortfeld „Beschriftung – ••••“.
pub(super) fn pw_field(ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str) -> egui::Response {
    widgets::row(ui, label, |ui| ui.add(egui::TextEdit::singleline(v).password(true).desired_width(f32::INFINITY).hint_text(hint)))
}

/// Einzeiliges Feld „Beschriftung – Text“.
pub(super) fn field(ui: &mut egui::Ui, label: &str, v: &mut String, hint: &str) -> egui::Response {
    widgets::row(ui, label, |ui| widgets::text(ui, v, hint))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use crate::settings::Settings;

    #[test]
    fn zeit_und_zahlen() {
        assert_eq!(fmt_time("2026-11-28T10:20:30+01:00"), "28.11.2026 10:20");
        assert_eq!(fmt_time("2026-11-28"), "28.11.2026");
        assert_eq!(fmt_time(""), "–");
        assert_eq!(thousands(1234567), "1.234.567");
        assert_eq!(thousands(12), "12");
    }

    /// Jeder Dialog der Gruppe lässt sich öffnen und einmal zeichnen.
    #[test]
    fn dialoge_oeffnen() {
        let base = tempfile::tempdir().unwrap();
        let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(base.path().to_path_buf())), Settings::default(), None);
        let cmds = [
            Cmd::Replace, Cmd::WordCount, Cmd::DocProps, Cmd::Spelling, Cmd::Thesaurus, Cmd::Protect, Cmd::SaveVersion, Cmd::Versions, Cmd::TrackManage, Cmd::Shortcuts, Cmd::ManageTemplates, Cmd::LetterWizard, Cmd::BusinessCards, Cmd::NewFax, Cmd::NewAgenda, Cmd::CustomizeBars, Cmd::AccessCheck, Cmd::Redact, Cmd::RedactAuto, Cmd::TipOfDay, Cmd::License, Cmd::Feedback, Cmd::CheckUpdate, Cmd::Options, Cmd::About, Cmd::SaveAs, Cmd::Export, Cmd::PasteSpecial, Cmd::NewFromTemplate,
            Cmd::SaveAsTemplate, Cmd::MergeData, Cmd::MergeRun, Cmd::Envelope, Cmd::Labels, Cmd::Print, Cmd::ExportPdf, Cmd::SendMail, Cmd::AutoAbstract, Cmd::HtmlDocs, Cmd::CommentsDeleteBy,
            Cmd::DocConverter, Cmd::EditLinks,
        ];
        for narrow_screen in [false, true] {
            for cm in cmds {
                let mut w = Writer::open(super::super::super::demo::sample(true), None);
                let a = w.cur;
                let mut b = a;
                b.o = 8;
                w.select(a, b);
                let mut d = open(cm, &mut w, &mut app.sh).unwrap_or_else(|| panic!("{cm:?}"));
                let ctx = egui::Context::default();
                for i in 0..3 {
                    let size = if narrow_screen { egui::vec2(400.0, 700.0) } else { egui::vec2(1100.0, 800.0) };
                    let raw = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(i as f64 * 0.1), ..Default::default() };
                    let mut out_ = ctx.run_ui(raw, |ui| {
                        crate::style::apply(ui.ctx(), &app.sh.settings);
                        d.show(ui.ctx(), &mut w, &mut app.sh);
                    });
                    out_.textures_delta.clear();
                }
            }
        }
    }
}
