//! Dialog „AutoText“: Textbausteine einfügen, aus der Auswahl anlegen, umbenennen, löschen.

use super::dw;
use crate::app::Shared;
use crate::style::{self, c, fs, pal};
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use owndraw_core::ownwrite::edit::Fragment;
use owndraw_core::ownwrite::{Attr, Block, Field, Inline, Para, Run};
use serde_json::{json, Value};

const KEY: &str = "writer_autotext";

/// Ein Baustein.
struct Entry {
    name: String,
    short: String,
    cat: String,
    frag: Fragment,
    builtin: bool,
}

/// Ausschnitt aus Absätzen mit der Vorlage „Textkörper“.
fn frag(text: &str) -> Fragment {
    Fragment { blocks: text.split('\n').map(|l| Block::Para(std::sync::Arc::new(Para::with_text("Textkörper", l)))).collect(), ..Default::default() }
}

/// Die sechs eingebauten Bausteine.
fn builtins() -> Vec<Entry> {
    let b = |name: &str, short: &str, cat: &str, frag: Fragment| Entry { name: name.into(), short: short.into(), cat: cat.into(), frag, builtin: true };
    let mut date = Para::with_text("Textkörper", "");
    date.runs = vec![Run::inline(Inline::Field(Field::Date { fixed: None, fmt: "TT.MM.JJJJ".into() }), Attr::default())];
    vec![
        b("Mit freundlichen Grüßen", "mfg", "Grußformeln", frag("Mit freundlichen Grüßen")),
        b("Sehr geehrte Damen und Herren", "sgdh", "Grußformeln", frag("Sehr geehrte Damen und Herren,")),
        b("Datum", "dat", "Felder", Fragment { blocks: vec![Block::Para(std::sync::Arc::new(date))], ..Default::default() }),
        b("Lorem ipsum", "lorem", "Blindtext", frag("Lorem ipsum dolor sit amet, consetetur sadipscing elitr, sed diam nonumy eirmod tempor invidunt ut labore et dolore magna aliquyam erat, sed diam voluptua.")),
        b("Signatur", "sig", "Brief", frag("Vorname Nachname\nStraße 1\n12345 Ort\nTelefon · E-Mail")),
        b("Briefkopf", "bk", "Brief", frag("Absender, Straße 1, 12345 Ort\n\nEmpfänger\nStraße 2\n54321 Stadt\n")),
    ]
}

/// Klartext eines Ausschnitts für die Vorschau.
fn plain(f: &Fragment) -> String {
    let t: Vec<String> = f.blocks.iter().map(|b| if let Block::Para(p) = b { p.text().replace('\u{FFFC}', "‹Feld›") } else { "[Tabelle]".into() }).collect();
    t.join("\n")
}

/// Baustein mit diesem Kürzel (eingebaute und eigene), für „AutoText ausschreiben“ (F3).
pub fn lookup(sh: &Shared, short: &str) -> Option<Fragment> {
    if short.is_empty() {
        return None;
    }
    if let Some(a) = sh.settings.extra.get(KEY).and_then(|v| v.as_array()) {
        for e in a {
            if e.get("short").and_then(|x| x.as_str()) == Some(short) {
                if let Some(f) = e.get("frag").and_then(|f| serde_json::from_value::<Fragment>(f.clone()).ok()) {
                    return Some(f);
                }
            }
        }
    }
    builtins().into_iter().find(|e| e.short == short).map(|e| e.frag)
}

/// Dialog „AutoText“.
pub struct AutoTextDlg {
    items: Vec<Entry>,
    sel: usize,
    /// Auswahl im Dokument (zum Anlegen eines Bausteins).
    from_sel: Option<(String, Fragment)>,
}

impl AutoTextDlg {
    /// Öffnet den Dialog mit den eingebauten und den eigenen Bausteinen.
    pub fn new(w: &Writer, sh: &Shared) -> Self {
        let mut items = builtins();
        if let Some(a) = sh.settings.extra.get(KEY).and_then(|v| v.as_array()) {
            for e in a {
                let s = |k: &str| e.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
                if let Some(f) = e.get("frag").and_then(|f| serde_json::from_value::<Fragment>(f.clone()).ok()) {
                    items.push(Entry { name: s("name"), short: s("short"), cat: if s("cat").is_empty() { "Eigene".into() } else { s("cat") }, frag: f, builtin: false });
                }
            }
        }
        AutoTextDlg { items, sel: 0, from_sel: if w.has_sel() { w.sel_fragment().filter(|(t, _)| !t.trim().is_empty()) } else { None } }
    }

    /// Eigene Bausteine dauerhaft speichern.
    fn save(&self, sh: &mut Shared) {
        let v: Vec<Value> = self.items.iter().filter(|e| !e.builtin).map(|e| json!({ "name": e.name, "short": e.short, "cat": e.cat, "frag": e.frag })).collect();
        sh.settings.extra.insert(KEY.into(), Value::Array(v));
        let _ = sh.settings.save(&*sh.platform);
    }
}

impl Dialog for AutoTextDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        self.sel = self.sel.min(self.items.len().saturating_sub(1));
        let labels: Vec<String> = self.items.iter().map(|e| if e.short.is_empty() { format!("{} · {}", e.cat, e.name) } else { format!("{} · {}  ({})", e.cat, e.name, e.short) }).collect();
        let mut save = false;
        let can_new = self.from_sel.is_some();
        let mut del = false;
        let r = widgets::Dlg::new("w-autotext", "AutoText").width(dw(ctx, 600.0)).ok("Einfügen").cancel("Schließen").extra(&["Neu aus Auswahl", "Importieren …", "Exportieren …"]).show(ctx, |ui| {
            widgets::list_box(ui, "at-list", &labels, &mut self.sel, 170.0);
            if let Some(e) = self.items.get_mut(self.sel) {
                widgets::group(ui, "Vorschau", |ui| {
                    let (rect, pt) = widgets::preview(ui, egui::vec2(ui.available_width(), 96.0));
                    let g = pt.layout(plain(&e.frag), egui::FontId::proportional(fs::BODY), c(pal().text), rect.width() - 20.0);
                    pt.galley(rect.min + egui::vec2(10.0, 8.0), g, c(pal().text));
                });
                if !e.builtin {
                    widgets::group(ui, "Baustein", |ui| {
                        save |= widgets::row(ui, "Name", |ui| widgets::text(ui, &mut e.name, "Name").changed());
                        save |= widgets::row(ui, "Kürzel", |ui| widgets::text(ui, &mut e.short, "z. B. mfg").changed());
                        save |= widgets::row(ui, "Kategorie", |ui| widgets::text(ui, &mut e.cat, "Eigene").changed());
                        if style::danger_btn(ui, "Baustein löschen", 30.0).clicked() {
                            del = true;
                        }
                    });
                } else {
                    widgets::hint(ui, "Eingebaute Bausteine lassen sich nicht ändern. Markiere Text und wähle „Neu aus Auswahl“ für eigene.");
                }
            }
            if !can_new {
                widgets::hint(ui, "„Neu aus Auswahl“ ist möglich, wenn im Dokument Text markiert ist.");
            }
        });
        if del && self.sel < self.items.len() && !self.items[self.sel].builtin {
            self.items.remove(self.sel);
            save = true;
        }
        if save {
            self.save(sh);
        }
        match r {
            Done::Ok => {
                if let Some(e) = self.items.get(self.sel) {
                    let f = e.frag.clone();
                    w.paste_fragment(&f, sh.now);
                }
                false
            }
            Done::Cancel => false,
            Done::Extra(i) if i > 0 => {
                // Datei-Austausch: der Dialog schließt, die eigenen Bausteine sind bereits gespeichert
                w.run(if i == 1 { crate::ui::ownwrite::Cmd::AutoTextImport } else { crate::ui::ownwrite::Cmd::AutoTextExport }, sh, ctx);
                false
            }
            Done::Extra(_) => {
                {
                    if let Some((t, f)) = self.from_sel.clone() {
                        let name: String = t.trim().chars().take(28).collect::<String>().replace('\n', " ");
                        self.items.push(Entry { name, short: String::new(), cat: "Eigene".into(), frag: f, builtin: false });
                        self.sel = self.items.len() - 1;
                        self.save(sh);
                    } else {
                        sh.toast("Markiere zuerst Text im Dokument.");
                    }
                }
                true
            }
            Done::Open => true,
        }
    }
}
