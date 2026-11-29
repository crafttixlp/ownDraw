//! Dialog „Zeichen“ und die Zeichen-Karten (werden auch vom Vorlagen-Dialog benutzt).

use super::{color0, dw, lang_combo, reset_btn, Ed};
use crate::app::Shared;
use crate::style::{c, fs, pal, sp};
use crate::ui::ownwrite::canvas::font_id;
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use egui::{vec2, Ui};
use owndraw_core::ownwrite::fonts::FontKey;
use owndraw_core::ownwrite::{edit, Caps, CharFmt, CharProps, LineKind, Strike, VPos};

/// Namen der Zeichen-Karten (Reihenfolge = `char_card`).
pub const CHAR_TABS: [&str; 4] = ["Schrift", "Schrifteffekte", "Position", "Hervorhebung"];

fn some<T: Default>() -> Option<T> {
    Some(T::default())
}

/// Felder je Karte (für „Zurücksetzen“).
fn mask(card: usize) -> CharProps {
    match card {
        0 => CharProps { font: some(), size: some(), bold: some(), italic: some(), lang: some(), ..Default::default() },
        1 => CharProps { color: some(), overline: some(), strike: some(), underline: some(), underline_color: some(), words_only: some(), caps: some(), outline: some(), shadow: some(), hidden: some(), ..Default::default() },
        2 => CharProps { pos: some(), pos_raise: some(), pos_scale: some(), scale_w: some(), spacing: some(), kerning: some(), ..Default::default() },
        _ => CharProps { highlight: some(), ..Default::default() },
    }
}

/// Zeichnet die Karte `card` (0 Schrift, 1 Schrifteffekte, 2 Position, 3 Hervorhebung); `reset` = Beschriftung des Zurücksetzen-Knopfs.
pub fn char_card(ui: &mut Ui, card: usize, ed: &mut Ed<CharProps>, reset: &str) {
    match card {
        0 => {
            widgets::group(ui, "Schrift", |ui| {
                widgets::row(ui, "Schriftart", |ui| fld!(ed, font, String::new(), |v| widgets::font_combo(ui, "cd-font", &mut v, 220.0)));
                widgets::row(ui, "Schnitt", |ui| {
                    flag!(ui, ed, bold, "Fett");
                    flag!(ui, ed, italic, "Kursiv");
                });
                widgets::row(ui, "Größe", |ui| fld!(ed, size, 12.0, |v| widgets::size_combo(ui, "cd-size", &mut v, 96.0)));
                widgets::row(ui, "Sprache", |ui| fld!(ed, lang, String::new(), |v| lang_combo(ui, "cd-lang", &mut v)));
            });
        }
        1 => {
            widgets::group(ui, "Farbe", |ui| {
                widgets::row(ui, "Schriftfarbe", |ui| fld!(ed, color, 0u32, |v| color0(ui, "cd-col", &mut v, "Automatisch")));
            });
            widgets::group(ui, "Linien", |ui| {
                let lines = [(LineKind::None, "Ohne"), (LineKind::Single, "Einfach"), (LineKind::Double, "Doppelt"), (LineKind::Bold, "Fett"), (LineKind::Dotted, "Gepunktet"), (LineKind::Dash, "Gestrichelt"), (LineKind::Wave, "Wellig")];
                widgets::row(ui, "Überstreichung", |ui| fld!(ed, overline, LineKind::None, |v| widgets::combo(ui, "cd-over", &mut v, &lines)));
                widgets::row(ui, "Unterstreichung", |ui| fld!(ed, underline, LineKind::None, |v| widgets::combo(ui, "cd-under", &mut v, &lines)));
                widgets::row(ui, "Farbe der Linie", |ui| fld!(ed, underline_color, 0u32, |v| color0(ui, "cd-ucol", &mut v, "Wie der Text")));
                let strikes = [(Strike::None, "Ohne"), (Strike::Single, "Einfach"), (Strike::Double, "Doppelt"), (Strike::Bold, "Fett"), (Strike::Slash, "Mit „/“"), (Strike::Cross, "Mit „X“")];
                widgets::row(ui, "Durchstreichung", |ui| fld!(ed, strike, Strike::None, |v| widgets::combo(ui, "cd-strike", &mut v, &strikes)));
                flag!(ui, ed, words_only, "Nur Wörter (Leerzeichen auslassen)");
            });
            widgets::group(ui, "Effekte", |ui| {
                let caps = [(Caps::None, "Keine"), (Caps::Upper, "GROSSBUCHSTABEN"), (Caps::Lower, "kleinbuchstaben"), (Caps::Title, "Jedes Wort Groß"), (Caps::Small, "Kapitälchen")];
                widgets::row(ui, "Schreibung", |ui| fld!(ed, caps, Caps::None, |v| widgets::combo(ui, "cd-caps", &mut v, &caps)));
                ui.horizontal_wrapped(|ui| {
                    flag!(ui, ed, outline, "Kontur");
                    flag!(ui, ed, shadow, "Schatten");
                    flag!(ui, ed, hidden, "Verborgen");
                });
            });
        }
        2 => {
            widgets::group(ui, "Hoch- und Tiefstellung", |ui| {
                widgets::row(ui, "Stellung", |ui| fld!(ed, pos, VPos::Base, |v| widgets::seg(ui, &mut v, &[(VPos::Sup, "Hoch"), (VPos::Base, "Normal"), (VPos::Sub, "Tief")])));
                if ed.cur.pos.unwrap_or(VPos::Base) != VPos::Base {
                    widgets::row(ui, "Verschiebung", |ui| fld!(ed, pos_raise, 33.0, |v| widgets::num(ui, &mut v, 1.0..=100.0, 1.0, 0, "%").changed()));
                    widgets::row(ui, "Relative Größe", |ui| fld!(ed, pos_scale, 58.0, |v| widgets::num(ui, &mut v, 10.0..=100.0, 1.0, 0, "%").changed()));
                }
            });
            widgets::group(ui, "Abstand und Breite", |ui| {
                widgets::row(ui, "Breite skalieren", |ui| fld!(ed, scale_w, 100.0, |v| widgets::num(ui, &mut v, 10.0..=400.0, 1.0, 0, "%").changed()));
                widgets::row(ui, "Laufweite", |ui| fld!(ed, spacing, 0.0, |v| widgets::num(ui, &mut v, -10.0..=50.0, 0.1, 1, "pt").changed()));
                flag!(ui, ed, kerning, "Paarweise Unterschneidung");
            });
            super::unavailable(ui, "Drehung der Zeichen");
        }
        _ => {
            widgets::group(ui, "Hervorhebung", |ui| {
                let mut col = ed.cur.highlight.map(|h| if h == 0 { None } else { Some(h) }).unwrap_or(None);
                if widgets::color_grid(ui, "cd-hl", &mut col, "Keine") {
                    ed.cur.highlight = Some(col.unwrap_or(0));
                    ed.set.highlight = Some(col.unwrap_or(0));
                }
            });
        }
    }
    super::gap(ui);
    reset_btn(ui, ed, mask(card), reset);
}

/// Vorschau eines Zeichenformats („Beispieltext“ in Schrift, Größe, Farbe, Linien …).
pub fn char_preview(ui: &mut Ui, p: &CharProps) {
    let mut f = CharFmt::default();
    f.apply(p);
    let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), 72.0));
    let key = FontKey::new(&f.font, f.bold, f.italic);
    let mut size = f.size.clamp(8.0, 30.0);
    let mut dy = 0.0;
    if f.pos != VPos::Base {
        dy = if f.pos == VPos::Sup { -size * 0.3 } else { size * 0.2 };
        size *= (f.pos_scale / 100.0).clamp(0.3, 1.0);
    }
    let base = "Beispieltext AaBbYyZz";
    let text = match f.caps {
        Caps::Upper | Caps::Small => base.to_uppercase(),
        Caps::Lower => base.to_lowercase(),
        _ => base.to_string(),
    };
    let size = if f.caps == Caps::Small { size * 0.85 } else { size };
    let col = if f.color == 0 { c(pal().text) } else { c(f.color | 0xFF00_0000) };
    let fid = font_id(key, size);
    let galley = pt.layout_no_wrap(text, fid, col);
    let sz = galley.size() * vec2((f.scale_w / 100.0).clamp(0.5, 1.5), 1.0);
    let at = rect.center() - sz / 2.0 + vec2(0.0, dy);
    if f.highlight != 0 {
        pt.rect_filled(egui::Rect::from_min_size(at, sz).expand2(vec2(2.0, 1.0)), 2.0, c(f.highlight | 0xFF00_0000));
    }
    if f.shadow {
        pt.galley_with_override_text_color(at + vec2(1.5, 1.5), galley.clone(), c(0x80000000));
    }
    let hidden = f.hidden;
    if hidden {
        pt.galley_with_override_text_color(at, galley.clone(), c(pal().disabled));
    } else if f.outline {
        pt.galley_with_override_text_color(at + vec2(0.8, 0.0), galley.clone(), col);
        pt.galley_with_override_text_color(at - vec2(0.8, 0.0), galley.clone(), col);
        pt.galley_with_override_text_color(at, galley.clone(), c(pal().sunken));
    } else {
        pt.galley(at, galley.clone(), col);
    }
    let lc = if f.underline_color == 0 { col } else { c(f.underline_color | 0xFF00_0000) };
    let (x0, x1) = (at.x, at.x + sz.x);
    let line = |y: f32, w: f32, col: egui::Color32| { pt.line_segment([egui::pos2(x0, y), egui::pos2(x1, y)], egui::Stroke::new(w, col)); };
    let by = at.y + sz.y * 0.88;
    match f.underline {
        LineKind::None => {}
        LineKind::Double => {
            line(by, 1.0, lc);
            line(by + 2.5, 1.0, lc);
        }
        LineKind::Bold => line(by, 2.2, lc),
        _ => line(by, 1.0, lc),
    }
    if f.overline != LineKind::None {
        line(at.y + 1.0, 1.0, col);
    }
    let my = at.y + sz.y * 0.55;
    match f.strike {
        Strike::None => {}
        Strike::Double => {
            line(my - 1.5, 1.0, col);
            line(my + 1.5, 1.0, col);
        }
        Strike::Bold => line(my, 2.2, col),
        _ => line(my, 1.0, col),
    }
}

/// Dialog „Zeichen“.
pub struct CharDlg {
    ed: Ed<CharProps>,
    tab: usize,
    link: String,
    link0: String,
    /// Adresse ändern ist nur bei markiertem Text möglich.
    can_link: bool,
}

impl CharDlg {
    /// Öffnet den Dialog mit dem Zeichenformat der Auswahl.
    pub fn new(w: &Writer) -> Self {
        let link = if w.has_text_sel() { String::new() } else { edit::link_at(&w.d, w.cur).map(|l| l.2).unwrap_or_default() };
        let link = if link.is_empty() && w.has_text_sel() { edit::link_at(&w.d, w.sel().0).map(|l| l.2).unwrap_or_default() } else { link };
        CharDlg { ed: Ed::new(w.fmt().ch.clone()), tab: 0, link0: link.clone(), link, can_link: w.has_text_sel() || edit::link_at(&w.d, w.cur).is_some() }
    }
}

impl Dialog for CharDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let tabs = ["Schrift", "Schrifteffekte", "Position", "Hyperlink", "Hervorhebung"];
        let r = widgets::Dlg::new("w-char", "Zeichen").width(dw(ctx, 600.0)).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &tabs);
            match self.tab {
                0 | 1 | 2 => char_card(ui, self.tab, &mut self.ed, "Auf Vorlage zurücksetzen"),
                3 => {
                    widgets::group(ui, "Hyperlink", |ui| {
                        ui.add_enabled_ui(self.can_link, |ui| {
                            widgets::row(ui, "Adresse", |ui| widgets::text(ui, &mut self.link, "https://… oder #Textmarke").changed());
                        });
                        if !self.can_link {
                            widgets::hint(ui, "Markiere zuerst den Text, der ein Link werden soll.");
                        } else {
                            widgets::hint(ui, "Leer lassen entfernt den Link.");
                        }
                    });
                }
                _ => char_card(ui, 3, &mut self.ed, "Auf Vorlage zurücksetzen"),
            }
            ui.add_space(sp::M);
            let mut p = self.ed.cur.clone();
            p.apply(&self.ed.set);
            ui.label(egui::RichText::new("Vorschau").size(fs::SMALL).color(c(pal().dim)));
            char_preview(ui, &p);
        });
        match r {
            Done::Ok => {
                if !self.ed.unset.is_empty() {
                    w.unset_char(&self.ed.unset, sh.now);
                }
                if !self.ed.set.is_empty() {
                    w.set_char(&self.ed.set, sh.now);
                }
                if self.can_link && self.link != self.link0 {
                    let (a, b) = if w.has_text_sel() { w.sel() } else { edit::link_at(&w.d, w.cur).map(|l| (l.0, l.1)).unwrap_or((w.cur, w.cur)) };
                    let url = self.link.trim().to_string();
                    w.apply(sh.now, |d| edit::set_link(d, a, b, &url));
                }
                false
            }
            Done::Cancel => false,
            Done::Extra(_) => {
                self.ed.reset();
                self.link = self.link0.clone();
                true
            }
            Done::Open => true,
        }
    }
}
