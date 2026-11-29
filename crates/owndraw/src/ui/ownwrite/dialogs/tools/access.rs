//! Barrierefreiheitsprüfung: Befunde auflisten, anspringen und beheben.

use super::*;
use owndraw_core::ownwrite::access::{self, Issue, Kind, Target};

/// Springt zur Stelle des Befundes.
pub fn jump(w: &mut Writer, t: Target) {
    match t {
        Target::Text(a, b) => w.select(a, b),
        Target::Frame(id) => w.select_frame(id),
        Target::Table(s, b) => w.goto(owndraw_core::ownwrite::Pos { s, b, o: 0 }),
        Target::Doc => {}
    }
}

/// Eine Zeile mit Befund: Text, „Gehe zu“, „Beheben“. Liefert (springen, beheben).
pub fn issue_row(ui: &mut egui::Ui, i: &Issue, input: &mut String) -> (bool, bool) {
    let (mut go, mut fix) = (false, false);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(i.kind.label()).size(fs::SMALL).strong().color(c(pal().dim)));
        ui.label(RichText::new(&i.msg).size(fs::BODY).color(c(pal().text)));
    });
    ui.horizontal(|ui| {
        if i.kind.needs_input() {
            widgets::text(ui, input, "Text");
        }
        if !matches!(i.target, Target::Doc) {
            go = btn(ui, "Gehe zu", false, true);
        }
        fix = btn(ui, i.kind.fix_label(), false, !i.kind.needs_input() || !input.trim().is_empty());
    });
    ui.separator();
    (go, fix)
}

/// Fenster der Prüfung (bleibt offen, rechnet nach jeder Änderung neu).
#[derive(Default)]
pub struct AccessDlg {
    cache: Option<(u64, Vec<Issue>)>,
    input: String,
}

impl Dialog for AccessDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        if self.cache.as_ref().map(|c| c.0) != Some(w.rev) {
            self.cache = Some((w.rev, access::check(&w.d)));
        }
        let issues = self.cache.as_ref().map(|c| c.1.clone()).unwrap_or_default();
        let mut act: Option<(usize, bool)> = None;
        let close = float(ctx, "access", "Barrierefreiheitsprüfung", 480.0, |ui| {
            if issues.is_empty() {
                widgets::hint(ui, "Keine Probleme gefunden.");
            } else {
                dim(ui, &format!("{} Hinweise", issues.len()));
            }
            for (n, i) in issues.iter().enumerate().take(60) {
                let (go, fix) = issue_row(ui, i, &mut self.input);
                if go {
                    act = Some((n, false));
                }
                if fix {
                    act = Some((n, true));
                }
            }
        });
        if let Some((n, fix)) = act {
            let i = &issues[n];
            jump(w, i.target);
            if fix {
                let inp = std::mem::take(&mut self.input);
                let ok = w.apply(sh.now, |d| access::fix(d, i, &inp));
                if !ok {
                    sh.toast("Das lässt sich nicht automatisch beheben.");
                }
                self.cache = None;
            }
        }
        let _ = Kind::Title;
        !close
    }
}
