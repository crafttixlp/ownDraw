//! Dialog „Zeichen“ und die Zeichen-Karten (werden auch vom Vorlagen-Dialog benutzt).

use super::{color0, dw, lang_combo, reset_btn, Ed};
use crate::app::Shared;
use crate::style::{c, fs, pal, sp};
use crate::ui::ownwrite::canvas::font_id;
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use egui::{vec2, Ui};
use owndraw_core::ownwrite::fonts::FontKey;
use owndraw_core::ownwrite::otl;
use owndraw_core::ownwrite::{edit, Border, BorderStyle, Caps, CharFmt, CharProps, Emphasis, LineKind, Relief, Strike, VPos};

/// Namen der Zeichen-Karten (Reihenfolge = `char_card`).
pub const CHAR_TABS: [&str; 7] = ["Schrift", "Schrifteffekte", "Position", "Hervorhebung", "Umrandung", "Asiatisches Layout", "Merkmale"];

fn some<T: Default>() -> Option<T> {
    Some(T::default())
}

/// Felder je Karte (für „Zurücksetzen“).
fn mask(card: usize) -> CharProps {
    match card {
        0 => CharProps { font: some(), size: some(), bold: some(), italic: some(), lang: some(), ..Default::default() },
        1 => CharProps { color: some(), overline: some(), strike: some(), underline: some(), underline_color: some(), strike_color: some(), overline_color: some(), words_only: some(), caps: some(), outline: some(), shadow: some(), hidden: some(), relief: some(), emphasis: some(), emphasis_below: some(), transparency: some(), blink: some(), ..Default::default() },
        2 => CharProps { pos: some(), pos_raise: some(), pos_scale: some(), scale_w: some(), spacing: some(), kerning: some(), rotate: some(), rotate_fit: some(), ..Default::default() },
        3 => CharProps { highlight: some(), ..Default::default() },
        5 => CharProps { two_lines: some(), two_brackets: some(), ..Default::default() },
        6 => CharProps { feat_liga: some(), feat_frac: some(), feat_tabular: some(), font_features: some(), ..Default::default() },
        _ => CharProps { char_border: some(), char_border_pad: some(), char_border_shadow: some(), char_border_shadow_color: some(), ..Default::default() },
    }
}

/// Liste der OpenType-Merkmale, die die gewählte Schrift hat (dazu die nachgebildeten), und das Feld als Text.
fn feature_list(ui: &mut Ui, ed: &mut Ed<CharProps>) {
    let font = ed.cur.font.clone().unwrap_or_default();
    let key = FontKey::new(&font, ed.cur.bold.unwrap_or(false), ed.cur.italic.unwrap_or(false));
    let avail = otl::available(key);
    let suffix = otl::parse(otl::split_font(&font).1);
    let mut list = otl::parse(ed.cur.font_features.as_deref().unwrap_or(""));
    let mut changed = false;
    widgets::group(ui, "OpenType-Merkmale der Schrift", |ui| {
        let hidden = ["liga", "frac", "tnum", "locl", "ccmp", "numr", "dnom", "rlig", "rvrn", "mark", "mkmk", "kern"];
        let mut tags: Vec<(String, bool)> = avail.iter().filter(|t| !hidden.contains(&t.as_str())).map(|t| (t.clone(), true)).collect();
        for t in ["smcp", "c2sc", "sups", "subs"] {
            if !avail.iter().any(|a| a == t) {
                tags.push((t.to_string(), false));
            }
        }
        egui::ScrollArea::vertical().id_salt("cd-otl").max_height(220.0).show(ui, |ui| {
            for (t, real) in &tags {
                let val = otl::get(&list, t).or_else(|| otl::get(&suffix, t)).unwrap_or(0);
                let mut on = val > 0;
                let label = if *real { format!("{} ({t})", otl::describe(t)) } else { format!("{} ({t}, nachgebildet)", otl::describe(t)) };
                ui.horizontal(|ui| {
                    if widgets::check(ui, &mut on, &label) {
                        if on {
                            otl::set(&mut list, otl::Feat::new(t, 1).unwrap());
                        } else if otl::get(&suffix, t).is_some_and(|v| v > 0) {
                            otl::set(&mut list, otl::Feat::new(t, 0).unwrap());
                        } else {
                            list.retain(|f| !f.is(t));
                        }
                        changed = true;
                    }
                    if on && matches!(t.as_str(), "salt" | "aalt") {
                        let mut n = val.max(1) as f32;
                        if widgets::num(ui, &mut n, 1.0..=50.0, 1.0, 0, "").changed() {
                            otl::set(&mut list, otl::Feat::new(t, n.round().clamp(1.0, 50.0) as u16).unwrap());
                            changed = true;
                        }
                        ui.label("Alternative");
                    }
                });
            }
            if tags.is_empty() {
                widgets::hint(ui, "Diese Schrift hat keine weiteren OpenType-Merkmale.");
            }
        });
        // Entwurf beim Tippen behalten (sonst verschwände ein angefangenes „&“)
        let tid = egui::Id::new("cd-otl-text");
        let mut txt = ui.data(|d| d.get_temp::<String>(tid)).unwrap_or_else(|| otl::format(&list));
        widgets::row(ui, "Als Text", |ui| {
            let r = widgets::text(ui, &mut txt, "z. B. smcp&onum&ss01");
            if r.changed() {
                list = otl::parse(&txt);
                changed = true;
            }
            if r.has_focus() {
                ui.data_mut(|d| d.insert_temp(tid, txt.clone()));
            } else {
                ui.data_mut(|d| d.remove::<String>(tid));
            }
        });
        widgets::hint(ui, "Die Merkmale wirken über die OpenType-Tabellen der Schrift (am meisten hat OwnDraw Office: Mediäval- und Proportionalziffern, Stilsätze, stilistische Alternativen, Hoch- und Tiefstellung …). Fehlen Ligaturen, Brüche, Tabellenziffern, Kapitälchen oder Hoch-/Tiefstellung in der Schrift, bildet der Satz sie nach. Merkmale können auch am Schriftnamen stehen, z. B. „OwnDraw Office:smcp&onum“. Gewöhnliche Kapitälchen findest du bei den Schrifteffekten.");
    });
    if changed {
        let v = otl::format(&list);
        ed.cur.font_features = Some(v.clone());
        ed.set.font_features = Some(v);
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
                widgets::row(ui, "Transparenz", |ui| fld!(ed, transparency, 0.0f32, |v| widgets::num(ui, &mut v, 0.0..=100.0, 1.0, 0, "%").changed()));
            });
            widgets::group(ui, "Linien", |ui| {
                let lines = [(LineKind::None, "Ohne"), (LineKind::Single, "Einfach"), (LineKind::Double, "Doppelt"), (LineKind::Bold, "Fett"), (LineKind::Dotted, "Gepunktet"), (LineKind::Dash, "Gestrichelt"), (LineKind::Wave, "Wellig")];
                widgets::row(ui, "Überstreichung", |ui| fld!(ed, overline, LineKind::None, |v| widgets::combo(ui, "cd-over", &mut v, &lines)));
                widgets::row(ui, "Unterstreichung", |ui| fld!(ed, underline, LineKind::None, |v| widgets::combo(ui, "cd-under", &mut v, &lines)));
                widgets::row(ui, "Farbe der Linie", |ui| fld!(ed, underline_color, 0u32, |v| color0(ui, "cd-ucol", &mut v, "Wie der Text")));
                let strikes = [(Strike::None, "Ohne"), (Strike::Single, "Einfach"), (Strike::Double, "Doppelt"), (Strike::Bold, "Fett"), (Strike::Slash, "Mit „/“"), (Strike::Cross, "Mit „X“")];
                widgets::row(ui, "Farbe der Überstreichung", |ui| fld!(ed, overline_color, 0u32, |v| color0(ui, "cd-ocol", &mut v, "Wie die Linie")));
                widgets::row(ui, "Durchstreichung", |ui| fld!(ed, strike, Strike::None, |v| widgets::combo(ui, "cd-strike", &mut v, &strikes)));
                widgets::row(ui, "Farbe der Durchstreichung", |ui| fld!(ed, strike_color, 0u32, |v| color0(ui, "cd-scol", &mut v, "Wie der Text")));
                flag!(ui, ed, words_only, "Nur Wörter (Leerzeichen auslassen)");
            });
            widgets::group(ui, "Effekte", |ui| {
                let caps = [(Caps::None, "Keine"), (Caps::Upper, "GROSSBUCHSTABEN"), (Caps::Lower, "kleinbuchstaben"), (Caps::Title, "Jedes Wort Groß"), (Caps::Small, "Kapitälchen")];
                widgets::row(ui, "Schreibung", |ui| fld!(ed, caps, Caps::None, |v| widgets::combo(ui, "cd-caps", &mut v, &caps)));
                widgets::row(ui, "Relief", |ui| fld!(ed, relief, Relief::None, |v| widgets::combo(ui, "cd-relief", &mut v, &[(Relief::None, "Ohne"), (Relief::Raised, "Erhaben"), (Relief::Engraved, "Vertieft")])));
                widgets::row(ui, "Betonungszeichen", |ui| fld!(ed, emphasis, Emphasis::None, |v| widgets::combo(ui, "cd-emph", &mut v, &[(Emphasis::None, "Ohne"), (Emphasis::Dot, "Punkt"), (Emphasis::Circle, "Kreis"), (Emphasis::Disc, "Ausgefüllter Kreis"), (Emphasis::Accent, "Akzent")])));
                if ed.cur.emphasis.unwrap_or(Emphasis::None) != Emphasis::None {
                    widgets::row(ui, "Stellung", |ui| fld!(ed, emphasis_below, false, |v| widgets::seg(ui, &mut v, &[(false, "Über dem Text"), (true, "Unter dem Text")])));
                }
                ui.horizontal_wrapped(|ui| {
                    flag!(ui, ed, outline, "Kontur");
                    flag!(ui, ed, shadow, "Schatten");
                    flag!(ui, ed, hidden, "Verborgen");
                    flag!(ui, ed, blink, "Blinkend");
                });
                if ed.cur.blink == Some(true) {
                    widgets::hint(ui, "Blinkender Text blinkt nur am Bildschirm; im Druck und im PDF steht er normal.");
                }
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
            widgets::group(ui, "Drehung", |ui| {
                widgets::row(ui, "Drehung", |ui| fld!(ed, rotate, 0u16, |v| widgets::seg(ui, &mut v, &[(0u16, "0°"), (90u16, "90°"), (270u16, "270°")])));
                if ed.cur.rotate.unwrap_or(0) != 0 {
                    flag!(ui, ed, rotate_fit, "An Zeile anpassen");
                    widgets::hint(ui, "Gedrehte Wörter stehen senkrecht in der Zeile (90° von unten nach oben, 270° von oben nach unten). Ohne Anpassung wird die Zeile so hoch wie das Wort; mit Anpassung wird das Wort gestaucht. Linien fehlen bei gedrehtem Text.");
                }
            });
        }
        4 => {
            widgets::group(ui, "Rand", |ui| {
                let mut b = ed.cur.char_border.unwrap_or(Border::NONE);
                let mut on = b.w > 0.0;
                let mut ch = false;
                if widgets::check(ui, &mut on, "Zeichen umranden") {
                    b.w = if on { 0.5 } else { 0.0 };
                    if on && b.color >> 24 == 0 {
                        b.color = 0xFF000000;
                    }
                    ch = true;
                }
                ui.add_enabled_ui(on, |ui| {
                    widgets::row(ui, "Art", |ui| ch |= widgets::line_style_combo(ui, "cd-bsty", &mut b.style));
                    widgets::row(ui, "Breite", |ui| ch |= widgets::line_width_combo(ui, "cd-bw", &mut b.w));
                    widgets::row(ui, "Farbe", |ui| {
                        let mut col = b.color;
                        if color0(ui, "cd-bcol", &mut col, "Schwarz") {
                            b.color = if col == 0 { 0xFF000000 } else { col | 0xFF00_0000 };
                            ch = true;
                        }
                    });
                });
                if ch {
                    ed.cur.char_border = Some(b);
                    ed.set.char_border = Some(b);
                }
                ui.add_enabled_ui(on, |ui| widgets::row(ui, "Abstand zum Text", |ui| fld!(ed, char_border_pad, 1.0f32, |v| widgets::len(ui, &mut v, 0.0..=20.0).changed())));
            });
            widgets::group(ui, "Schatten", |ui| {
                widgets::row(ui, "Versatz", |ui| fld!(ed, char_border_shadow, 0.0f32, |v| widgets::len(ui, &mut v, 0.0..=20.0).changed()));
                ui.add_enabled_ui(ed.cur.char_border_shadow.unwrap_or(0.0) > 0.0, |ui| widgets::row(ui, "Farbe", |ui| fld!(ed, char_border_shadow_color, 0xFF808080u32, |v| color0(ui, "cd-bscol", &mut v, "Grau"))));
                widgets::hint(ui, "Der Schatten gehört zur Umrandung und erscheint nur, wenn die Zeichen umrandet sind.");
            });
            let _ = BorderStyle::Solid;
        }
        5 => {
            widgets::group(ui, "Zweizeilig", |ui| {
                flag!(ui, ed, two_lines, "Zwei Zeilen in einer");
                if ed.cur.two_lines == Some(true) {
                    widgets::row(ui, "Einschließen mit", |ui| fld!(ed, two_brackets, 0u8, |v| widgets::combo(ui, "cd-twob", &mut v, &[(0u8, "Keine Klammern"), (1, "( )"), (2, "[ ]"), (3, "< >"), (4, "{ }")])));
                }
                widgets::hint(ui, "Der markierte Text steht in halber Größe auf zwei Zeilen innerhalb einer Textzeile (bis zu 24 Zeichen am Stück), z. B. für Anmerkungen.");
            });
        }
        6 => {
            widgets::group(ui, "Merkmale", |ui| {
                flag!(ui, ed, feat_liga, "Ligaturen (fi, fl)");
                flag!(ui, ed, feat_frac, "Brüche (1/2, 1/4, 3/4)");
                flag!(ui, ed, feat_tabular, "Tabellenziffern (alle Ziffern gleich breit)");
            });
            feature_list(ui, ed);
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
    let feats = otl::of_fmt(&f);
    let base = if feats.is_empty() { "Beispieltext AaBbYyZz" } else { "Beispieltext AaBb fi 1/2 2024" };
    let text = match f.caps {
        Caps::Upper | Caps::Small => base.to_uppercase(),
        Caps::Lower => base.to_lowercase(),
        _ => base.to_string(),
    };
    // OpenType-Merkmale der Schrift (die Ersatz-Glyphen kennt egui über die cmap der mitgelieferten Schriften)
    let text: String = if feats.is_empty() {
        text
    } else {
        let cs: Vec<char> = text.chars().collect();
        otl::shape(key, &cs, &feats).out.into_iter().flatten().collect()
    };
    let size = if f.caps == Caps::Small { size * 0.85 } else { size };
    let a = 1.0 - (f.transparency / 100.0).clamp(0.0, 1.0);
    let col = (if f.color == 0 { c(pal().text) } else { c(f.color | 0xFF00_0000) }).gamma_multiply(a);
    let fid = font_id(key, size);
    let galley = pt.layout_no_wrap(text.clone(), fid, col);
    let sz = galley.size() * vec2((f.scale_w / 100.0).clamp(0.5, 1.5), 1.0);
    let at = rect.center() - sz / 2.0 + vec2(0.0, dy);
    if f.highlight != 0 {
        pt.rect_filled(egui::Rect::from_min_size(at, sz).expand2(vec2(2.0, 1.0)), 2.0, c(f.highlight | 0xFF00_0000));
    }
    if f.char_border.visible() {
        let pad = f.char_border_pad.clamp(0.0, 20.0);
        let r = egui::Rect::from_min_size(at, sz).expand(pad);
        if f.char_border_shadow > 0.0 {
            pt.rect_filled(r.translate(vec2(f.char_border_shadow.min(8.0), f.char_border_shadow.min(8.0))), 0.0, c(if f.char_border_shadow_color == 0 { 0xFF808080 } else { f.char_border_shadow_color | 0xFF00_0000 }));
        }
        pt.rect_stroke(r, 0.0, egui::Stroke::new(f.char_border.w.clamp(0.5, 4.0), c(f.char_border.color | 0xFF00_0000)), egui::StrokeKind::Middle);
    }
    match f.relief {
        Relief::None => {}
        Relief::Raised => {
            pt.galley_with_override_text_color(at + vec2(1.0, 1.0), galley.clone(), c(0xFF808080));
            pt.galley_with_override_text_color(at - vec2(1.0, 1.0), galley.clone(), egui::Color32::WHITE);
        }
        Relief::Engraved => {
            pt.galley_with_override_text_color(at - vec2(1.0, 1.0), galley.clone(), c(0xFF808080));
            pt.galley_with_override_text_color(at + vec2(1.0, 1.0), galley.clone(), egui::Color32::WHITE);
        }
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
    if f.emphasis != Emphasis::None {
        let n = base.chars().filter(|ch| !ch.is_whitespace()).count().max(1) as f32;
        let _ = n;
        let y = if f.emphasis_below { at.y + sz.y + 2.0 } else { at.y - 2.0 };
        let mut x = at.x;
        for ch in text.chars() {
            let wch = sz.x / text.chars().count().max(1) as f32;
            if !ch.is_whitespace() {
                let p0 = egui::pos2(x + wch / 2.0, y);
                match f.emphasis {
                    Emphasis::Dot => { pt.circle_filled(p0, 1.4, col); }
                    Emphasis::Disc => { pt.circle_filled(p0, 2.2, col); }
                    Emphasis::Circle => { pt.circle_stroke(p0, 2.2, egui::Stroke::new(0.9, col)); }
                    _ => { pt.line_segment([p0 + vec2(-1.5, 1.5), p0 + vec2(1.5, -1.5)], egui::Stroke::new(1.2, col)); }
                }
            }
            x += wch;
        }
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
        line(at.y + 1.0, 1.0, if f.overline_color == 0 { lc } else { c(f.overline_color | 0xFF00_0000) });
    }
    let my = at.y + sz.y * 0.55;
    let sc = if f.strike_color == 0 { col } else { c(f.strike_color | 0xFF00_0000) };
    match f.strike {
        Strike::None => {}
        Strike::Double => {
            line(my - 1.5, 1.0, sc);
            line(my + 1.5, 1.0, sc);
        }
        Strike::Bold => line(my, 2.2, sc),
        _ => line(my, 1.0, sc),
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
        let tabs = ["Schrift", "Schrifteffekte", "Position", "Hyperlink", "Hervorhebung", "Umrandung", "Asiatisches Layout", "Merkmale"];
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
                4 => char_card(ui, 3, &mut self.ed, "Auf Vorlage zurücksetzen"),
                5 => char_card(ui, 4, &mut self.ed, "Auf Vorlage zurücksetzen"),
                6 => char_card(ui, 5, &mut self.ed, "Auf Vorlage zurücksetzen"),
                _ => char_card(ui, 6, &mut self.ed, "Auf Vorlage zurücksetzen"),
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
