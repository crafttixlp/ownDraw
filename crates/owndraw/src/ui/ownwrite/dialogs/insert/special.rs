//! Sonderzeichen: Raster nach Blöcken, Suche, zuletzt verwendet, Favoriten.

use super::super::super::canvas::font_id;
use super::super::super::widgets::{self, Done};
use super::super::super::{Dialog, Writer};
use super::{caption, width};
use crate::app::Shared;
use crate::style::{c, fs, pal};
use egui::{pos2, vec2, Align2, Sense};
use owndraw_core::ownwrite::fonts::{self, FontKey};

/// Blöcke: Name und Bereiche.
const BLOCKS: &[(&str, &[(u32, u32)])] = &[
    ("Lateinisch", &[(0x20, 0x7E), (0xA0, 0x17F)]),
    ("Interpunktion", &[(0xA1, 0xA1), (0xBF, 0xBF), (0xAB, 0xAB), (0xBB, 0xBB), (0x2010, 0x2027), (0x2030, 0x205E)]),
    ("Währung", &[(0x24, 0x24), (0xA2, 0xA5), (0x20A0, 0x20C0)]),
    ("Pfeile", &[(0x2190, 0x21FF), (0x27F0, 0x27FF)]),
    ("Mathematik", &[(0xB1, 0xB1), (0xD7, 0xD7), (0xF7, 0xF7), (0xAC, 0xAC), (0x2200, 0x22FF), (0x2070, 0x209F)]),
    ("Griechisch", &[(0x370, 0x3FF)]),
    ("Kyrillisch", &[(0x400, 0x4FF)]),
    ("Rahmen und Formen", &[(0x2500, 0x25FF)]),
    ("Symbole", &[(0xA7, 0xA7), (0xA9, 0xA9), (0xAE, 0xAE), (0xB0, 0xB0), (0xB6, 0xB6), (0x2100, 0x214F), (0x2600, 0x26FF), (0x2700, 0x27BF)]),
    ("Hebräisch", &[(0x591, 0x5F4), (0xFB1D, 0xFB4F)]),
    ("Arabisch", &[(0x600, 0x6FF), (0x750, 0x77F)]),
];

/// Einige Namen zum Suchen (klein geschrieben, mit Stichwörtern).
const NAMES: &[(char, &str)] = &[
    ('€', "euro währung"), ('£', "pfund währung"), ('¥', "yen währung"), ('¢', "cent währung"), ('$', "dollar währung"),
    ('©', "copyright urheberrecht"), ('®', "registriert marke"), ('™', "trademark marke"), ('°', "grad temperatur"),
    ('±', "plusminus"), ('×', "mal multiplikation kreuz"), ('÷', "geteilt division"), ('≠', "ungleich"), ('≤', "kleiner gleich"),
    ('≥', "größer gleich"), ('≈', "ungefähr gleich"), ('∞', "unendlich"), ('√', "wurzel"), ('∑', "summe"), ('∫', "integral"),
    ('∂', "partielle ableitung"), ('∆', "delta differenz"), ('∈', "element von"), ('∅', "leere menge"), ('∧', "und logisch"), ('∨', "oder logisch"),
    ('→', "pfeil rechts"), ('←', "pfeil links"), ('↑', "pfeil hoch oben"), ('↓', "pfeil runter unten"), ('↔', "pfeil links rechts"), ('⇒', "doppelpfeil folgt"),
    ('⇔', "doppelpfeil genau dann"), ('•', "punkt aufzählung"), ('…', "auslassungspunkte punkte"), ('–', "gedankenstrich halbgeviertstrich bis"),
    ('—', "geviertstrich gedankenstrich"), ('„', "anführungszeichen unten deutsch"), ('“', "anführungszeichen oben deutsch"), ('‚', "einfaches anführungszeichen unten"),
    ('‘', "einfaches anführungszeichen oben"), ('»', "guillemet spitze anführungszeichen"), ('«', "guillemet spitze anführungszeichen"),
    ('§', "paragraph"), ('¶', "absatzzeichen"), ('†', "kreuz dolch"), ('‡', "doppelkreuz"), ('‰', "promille"), ('µ', "mikro my"),
    ('²', "hoch zwei quadrat"), ('³', "hoch drei kubik"), ('½', "ein halb bruch"), ('¼', "ein viertel bruch"), ('¾', "drei viertel bruch"),
    ('✓', "haken häkchen"), ('✗', "kreuz falsch"), ('★', "stern"), ('☆', "stern leer"), ('♥', "herz"), ('♦', "karo"), ('♠', "pik"), ('♣', "kreuz"),
    ('☺', "smiley lächeln"), ('☎', "telefon"), ('✉', "brief umschlag"), ('✂', "schere"), ('☀', "sonne"), ('☂', "regenschirm"), ('♪', "note musik"),
    ('ä', "a umlaut"), ('ö', "o umlaut"), ('ü', "u umlaut"), ('Ä', "a umlaut groß"), ('Ö', "o umlaut groß"), ('Ü', "u umlaut groß"), ('ß', "eszett scharfes s"),
    ('é', "e akut"), ('è', "e gravis"), ('ê', "e zirkumflex"), ('à', "a gravis"), ('â', "a zirkumflex"), ('ç', "c cedille"), ('ñ', "n tilde"),
    ('å', "a ring"), ('ø', "o durchgestrichen"), ('æ', "ae"), ('œ', "oe"), ('ł', "l durchgestrichen"), ('č', "c hatschek"), ('ž', "z hatschek"),
    ('α', "alpha"), ('β', "beta"), ('γ', "gamma"), ('δ', "delta"), ('ε', "epsilon"), ('ζ', "zeta"), ('η', "eta"), ('θ', "theta"), ('ι', "iota"),
    ('κ', "kappa"), ('λ', "lambda"), ('μ', "my mu"), ('ν', "ny nu"), ('ξ', "xi"), ('ο', "omikron"), ('π', "pi"), ('ρ', "rho"), ('σ', "sigma"),
    ('τ', "tau"), ('υ', "ypsilon"), ('φ', "phi"), ('χ', "chi"), ('ψ', "psi"), ('ω', "omega"), ('Ω', "omega groß ohm"), ('Δ', "delta groß"), ('Σ', "sigma groß"), ('Π', "pi groß"),
];

fn name_of(ch: char) -> String {
    NAMES.iter().find(|(x, _)| *x == ch).map(|(_, n)| n.to_string()).unwrap_or_default()
}

const RECENT_KEY: &str = "writer_recent_chars";
const FAV_KEY: &str = "writer_fav_chars";

fn load(sh: &Shared, key: &str) -> Vec<char> {
    sh.settings.extra.get(key).and_then(|v| v.as_str()).map(|s| s.chars().collect()).unwrap_or_default()
}

fn save(sh: &mut Shared, key: &str, v: &[char]) {
    sh.settings.extra.insert(key.into(), serde_json::json!(v.iter().collect::<String>()));
}

/// Dialog „Sonderzeichen“.
pub struct SpecialDlg {
    font: String,
    block: usize,
    search: String,
    sel: Option<char>,
    recent: Vec<char>,
    fav: Vec<char>,
}

impl SpecialDlg {
    /// Schrift der Schreibmarke, zuletzt verwendete und Favoriten aus den Einstellungen.
    pub fn new(w: &Writer, sh: &Shared) -> SpecialDlg {
        let font = w.fmt().ch.font.clone().unwrap_or_else(|| fonts::Family::Serif.name().to_string());
        SpecialDlg { font, block: 0, search: String::new(), sel: None, recent: load(sh, RECENT_KEY), fav: load(sh, FAV_KEY) }
    }

    fn key(&self) -> FontKey {
        FontKey::new(&self.font, false, false)
    }

    /// Zeichen des Blocks bzw. der Suche, nur solche, die die Schrift hat.
    fn chars(&self) -> Vec<char> {
        let k = self.key();
        let q = self.search.trim().to_lowercase();
        let ok = |ch: char| !ch.is_control() && (fonts::has(k, ch) || fonts::script_font(k, ch).is_some());
        if q.is_empty() {
            return BLOCKS[self.block].1.iter().flat_map(|(a, b)| (*a..=*b).filter_map(char::from_u32)).filter(|c| ok(*c)).collect();
        }
        let hex = q.trim_start_matches("u+").trim_start_matches("0x");
        if hex.len() >= 2 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            if let Some(ch) = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32) {
                return vec![ch].into_iter().filter(|c| ok(*c)).collect();
            }
        }
        if q.chars().count() == 1 {
            return q.chars().chain(self.search.trim().chars()).filter(|c| ok(*c)).fold(Vec::new(), |mut v, c| {
                if !v.contains(&c) {
                    v.push(c);
                }
                v
            });
        }
        NAMES.iter().filter(|(_, n)| n.contains(&q)).map(|(c, _)| *c).filter(|c| ok(*c)).collect()
    }

    fn insert(&mut self, ch: char, w: &mut Writer, sh: &mut Shared) {
        w.type_text(&ch.to_string(), sh.now);
        self.recent.retain(|x| *x != ch);
        self.recent.insert(0, ch);
        self.recent.truncate(32);
        save(sh, RECENT_KEY, &self.recent);
    }

    /// Raster mit Zeichen; Rückgabe: Zeichen, das doppelt geklickt wurde.
    fn grid(&mut self, ui: &mut egui::Ui, chars: &[char], cols: usize, cell: f32, height: f32, id: &str) -> Option<char> {
        let p = pal();
        let key = self.key();
        let mut dbl = None;
        let rows = chars.len().div_ceil(cols).max(1);
        egui::ScrollArea::vertical().id_salt(id).max_height(height).auto_shrink([false, true]).show_rows(ui, cell, rows, |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for r in range {
                ui.horizontal(|ui| {
                    for ci in 0..cols {
                        let Some(&ch) = chars.get(r * cols + ci) else { break };
                        let (rect, resp) = ui.allocate_exact_size(vec2(cell, cell), Sense::click());
                        let sel = self.sel == Some(ch);
                        if sel {
                            ui.painter().rect_filled(rect.shrink(1.0), 4, c(p.accent));
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect.shrink(1.0), 4, c(p.hover));
                        }
                        ui.painter().text(rect.center(), Align2::CENTER_CENTER, ch.to_string(), font_id(key, (cell * 0.55).clamp(14.0, 22.0)), c(if sel { p.on_accent } else { p.text }));
                        if self.fav.contains(&ch) {
                            ui.painter().circle_filled(pos2(rect.right() - 5.0, rect.top() + 5.0), 2.0, c(if sel { p.on_accent } else { p.accent }));
                        }
                        if resp.clicked() {
                            self.sel = Some(ch);
                        }
                        if resp.double_clicked() {
                            dbl = Some(ch);
                        }
                        resp.on_hover_text(format!("U+{:04X} {}", ch as u32, name_of(ch)).trim_end());
                    }
                });
            }
        });
        dbl
    }
}

impl Dialog for SpecialDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let narrow = super::super::super::narrow(ctx);
        let chars = self.chars();
        let (cols, cell) = if narrow { (8, 38.0) } else { (16, 32.0) };
        let fav_label = if self.sel.is_some_and(|s| self.fav.contains(&s)) { "Favorit entfernen" } else { "Als Favorit merken" };
        let mut dbl = None;
        let mut pick = None;
        let r = widgets::Dlg::new("w-special", "Sonderzeichen").width(width(ctx, 640.0)).ok("Einfügen").cancel("Schließen").extra(&[fav_label]).ok_enabled(self.sel.is_some()).show(ctx, |ui| {
            widgets::row(ui, "Suchen", |ui| {
                widgets::text(ui, &mut self.search, "Name, Zeichen oder Codepunkt (z. B. euro, ω, 20AC)");
            });
            widgets::row(ui, "Schrift", |ui| {
                widgets::font_combo(ui, "w-special-font", &mut self.font, 220.0);
            });
            if self.search.trim().is_empty() {
                widgets::row(ui, "Block", |ui| {
                    let items: Vec<(usize, &str)> = BLOCKS.iter().enumerate().map(|(i, (n, _))| (i, *n)).collect();
                    widgets::combo(ui, "w-special-block", &mut self.block, &items);
                });
            }
            ui.add_space(4.0);
            if chars.is_empty() {
                widgets::hint(ui, "Keine passenden Zeichen in dieser Schrift.");
            } else {
                dbl = self.grid(ui, &chars, cols, cell, 230.0, "w-special-grid");
            }
            ui.add_space(6.0);
            ui.horizontal_top(|ui| {
                let p = pal();
                let (rect, _) = ui.allocate_exact_size(vec2(86.0, 86.0), Sense::hover());
                ui.painter().rect_filled(rect, 8, c(p.sunken));
                ui.painter().rect_stroke(rect, 8, egui::Stroke::new(1.0, c(p.line)), egui::StrokeKind::Inside);
                if let Some(ch) = self.sel {
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, ch.to_string(), font_id(self.key(), 52.0), c(p.text));
                }
                ui.vertical(|ui| {
                    match self.sel {
                        Some(ch) => {
                            ui.label(egui::RichText::new(format!("U+{:04X}", ch as u32)).size(fs::SECTION).strong().color(c(p.text)));
                            let n = name_of(ch);
                            if !n.is_empty() {
                                caption(ui, &n);
                            }
                            caption(ui, "Doppelklick oder „Einfügen“ setzt das Zeichen in den Text; der Dialog bleibt offen.");
                        }
                        None => caption(ui, "Wähle ein Zeichen aus."),
                    }
                });
            });
            for (title, which) in [("Zuletzt verwendet", 0), ("Favoriten", 1)] {
                let list: Vec<char> = if which == 0 { self.recent.clone() } else { self.fav.clone() };
                if list.is_empty() {
                    continue;
                }
                widgets::group(ui, title, |ui| {
                    let ids = if which == 0 { "w-special-recent" } else { "w-special-fav" };
                    let h = 38.0 * list.len().div_ceil(cols).min(2) as f32;
                    if let Some(ch) = self.grid(ui, &list, cols, 34.0, h.max(34.0), ids) {
                        pick = Some(ch);
                    }
                });
            }
        });
        if let Some(ch) = dbl.or(pick) {
            self.sel = Some(ch);
            self.insert(ch, w, sh);
        }
        match r {
            Done::Ok => {
                if let Some(ch) = self.sel {
                    self.insert(ch, w, sh);
                }
                true
            }
            Done::Extra(_) => {
                if let Some(ch) = self.sel {
                    if self.fav.contains(&ch) {
                        self.fav.retain(|x| *x != ch);
                    } else {
                        self.fav.push(ch);
                    }
                    save(sh, FAV_KEY, &self.fav);
                }
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}
