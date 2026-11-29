//! Dialoge „Aufzählung und Nummerierung“ und „Kapitelnummerierung“ samt den Ebenen-Karten (auch für Listenvorlagen).

use super::{dw, name_combo, Names};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::FileKind;
use crate::style::{c, fs, pal, sp};
use crate::ui::ownwrite::canvas::font_id;
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::files::Pick;
use crate::ui::ownwrite::{Dialog, Writer};
use egui::{pos2, vec2, Rect, Sense, Stroke, Ui};
use owndraw_core::ownwrite::fonts::FontKey;
use owndraw_core::ownwrite::numbering::format_num;
use owndraw_core::ownwrite::style::{builtin, ListStyle, LIST_BULLET, LIST_OUTLINE};
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{Align, Follow, ListLevel, NumKind, ParaProps};

/// Anzahl Ebenen einer Liste.
const N: usize = 10;

/// Bringt eine Ebenenliste auf genau zehn Ebenen.
pub(super) fn ten(mut v: Vec<ListLevel>) -> Vec<ListLevel> {
    if v.is_empty() {
        v = builtin().list[0].levels.clone();
    }
    while v.len() < N {
        let mut l = v.last().cloned().unwrap_or_default();
        l.label_at += 18.0;
        l.text_at += 18.0;
        v.push(l);
    }
    v.truncate(N);
    v
}

/// Eine Ebene: Zeichenart, Vorsatz, Nachsatz, angezeigte Ebenen, Einzüge nach Art der Vorlage.
fn mk(kind: NumKind, prefix: &str, suffix: &str, show: u8, l: usize) -> ListLevel {
    let bullet = matches!(kind, NumKind::Bullet(_));
    let label_at = 18.0 * (l as f32 + 1.0);
    ListLevel { kind, prefix: prefix.into(), suffix: suffix.into(), show_levels: show, label_at, text_at: label_at + if bullet { 18.0 } else { 24.0 }, ..Default::default() }
}

/// Fertige Ebenenfolgen für die Raster (Name, Ebenen).
fn presets(tab: usize) -> Vec<Vec<ListLevel>> {
    let bul = |cs: [char; 3]| (0..N).map(|l| mk(NumKind::Bullet(cs[l % 3]), "", "", 1, l)).collect::<Vec<_>>();
    let seq = |ks: [(NumKind, &str, &str); 3]| (0..N).map(|l| mk(ks[l % 3].0.clone(), "", ks[l % 3].2, 1, l).with_prefix(ks[l % 3].1)).collect::<Vec<_>>();
    match tab {
        0 => vec![bul(['•', '◦', '▪']), bul(['◦', '▪', '•']), bul(['▪', '■', '•']), bul(['■', '□', '•']), bul(['–', '•', '◦']), bul(['►', '▻', '•']), bul(['◆', '◇', '•']), bul(['○', '●', '◦'])],
        1 => vec![
            seq([(NumKind::Arabic, "", "."), (NumKind::AlphaLower, "", "."), (NumKind::RomanLower, "", ".")]),
            seq([(NumKind::Arabic, "", ")"), (NumKind::AlphaLower, "", ")"), (NumKind::RomanLower, "", ")")]),
            seq([(NumKind::Arabic, "(", ")"), (NumKind::AlphaLower, "(", ")"), (NumKind::RomanLower, "(", ")")]),
            seq([(NumKind::AlphaUpper, "", "."), (NumKind::Arabic, "", "."), (NumKind::AlphaLower, "", ".")]),
            seq([(NumKind::AlphaLower, "", ")"), (NumKind::Arabic, "", ")"), (NumKind::RomanLower, "", ")")]),
            seq([(NumKind::RomanUpper, "", "."), (NumKind::AlphaUpper, "", "."), (NumKind::Arabic, "", ".")]),
            seq([(NumKind::RomanLower, "", "."), (NumKind::AlphaLower, "", "."), (NumKind::Arabic, "", ".")]),
            seq([(NumKind::Arabic, "", ""), (NumKind::AlphaLower, "", ""), (NumKind::RomanLower, "", "")]),
        ],
        _ => {
            let deep = |kinds: [NumKind; 4], suf: &str, pre: &str| (0..N).map(|l| ListLevel { show_levels: (l as u8 + 1).min(if matches!(kinds[0], NumKind::Arabic) { 4 } else { 1 }), kind: kinds[l.min(3)].clone(), prefix: pre.into(), suffix: suf.into(), label_at: 0.0, text_at: 0.0, follow: Follow::Space, ..Default::default() }).collect::<Vec<_>>();
            use NumKind::*;
            vec![
                deep([Arabic, Arabic, Arabic, Arabic], "", ""),
                deep([RomanUpper, AlphaUpper, Arabic, AlphaLower], ".", ""),
                deep([Arabic, AlphaLower, RomanLower, Arabic], ")", ""),
                deep([Arabic, Arabic, Arabic, Arabic], ".", ""),
                deep([AlphaUpper, Arabic, AlphaLower, RomanLower], ".", ""),
                deep([Arabic, Arabic, Arabic, Arabic], "", "Kapitel "),
                deep([Arabic, Arabic, Arabic, Arabic], "", "§ "),
                (0..N).map(|l| mk(NumKind::Bullet(['•', '◦', '▪'][l % 3]), "", "", 1, l)).collect(),
            ]
        }
    }
}

trait WithPrefix {
    fn with_prefix(self, p: &str) -> Self;
}
impl WithPrefix for ListLevel {
    fn with_prefix(mut self, p: &str) -> Self {
        self.prefix = p.into();
        self
    }
}

/// Beispielnummer der Ebene `l` (alle Zähler = 1).
fn label(lv: &[ListLevel], l: usize) -> String {
    let x = &lv[l];
    if let NumKind::Bullet(ch) = x.kind {
        return ch.to_string();
    }
    if x.kind == NumKind::None {
        return String::new();
    }
    let n = (x.show_levels.max(1) as usize).min(l + 1);
    let parts: Vec<String> = (l + 1 - n..=l).map(|i| format_num(&lv[i].kind, 1)).collect();
    format!("{}{}{}", x.prefix, parts.join("."), x.suffix)
}

/// Raster mit acht Vorgaben; liefert die gewählte Ebenenfolge.
fn preset_grid(ui: &mut Ui, tab: usize, cur: &[ListLevel]) -> Option<Vec<ListLevel>> {
    let all = presets(tab);
    let p = pal();
    let mut pick = None;
    let key = FontKey::default();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(sp::S, sp::S);
        for (i, lv) in all.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(112.0, 74.0), Sense::click());
            let same = (0..3).all(|k| lv[k].kind == cur[k].kind && lv[k].prefix == cur[k].prefix && lv[k].suffix == cur[k].suffix && lv[k].show_levels == cur[k].show_levels);
            let bg = if resp.hovered() { p.hover } else { p.sunken };
            ui.painter().rect_filled(rect, 8.0, c(bg));
            ui.painter().rect_stroke(rect, 8.0, Stroke::new(if same { 2.0 } else { 1.0 }, c(if same { p.accent } else { p.line })), egui::StrokeKind::Inside);
            for k in 0..3 {
                let y = rect.top() + 14.0 + k as f32 * 20.0;
                let x = rect.left() + 8.0 + k as f32 * 10.0;
                ui.painter().text(pos2(x, y), egui::Align2::LEFT_CENTER, label(lv, k), font_id(key, 12.0), c(p.text));
                ui.painter().rect_filled(Rect::from_min_size(pos2(x + 22.0, y - 2.0), vec2(40.0 - k as f32 * 6.0, 4.0)), 2.0, c(p.line));
            }
            if resp.on_hover_text(format!("Vorgabe {}", i + 1)).clicked() {
                pick = Some(lv.clone());
            }
        }
    });
    pick
}

/// Vorschau aller zehn Ebenen mit Einzügen; die gewählte Ebene ist hervorgehoben.
pub(super) fn levels_preview(ui: &mut Ui, lv: &[ListLevel], sel: usize) {
    let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), 160.0));
    let p = pal();
    let scale = 0.8;
    let key = FontKey::default();
    for l in 0..N {
        let y = rect.top() + 11.0 + l as f32 * 14.5;
        if l == sel {
            pt.rect_filled(Rect::from_min_max(pos2(rect.left() + 2.0, y - 7.0), pos2(rect.right() - 2.0, y + 7.0)), 3.0, c(p.accent).gamma_multiply(0.2));
        }
        let x = &lv[l];
        let lx = rect.left() + 10.0 + x.label_at * scale;
        let tx = rect.left() + 10.0 + x.text_at.max(x.label_at) * scale;
        let lab = label(lv, l);
        let galley = pt.layout_no_wrap(lab, font_id(key, 11.0), c(p.text));
        let w = galley.size().x;
        let lx = match x.align {
            Align::Right => lx - w,
            Align::Center => lx - w / 2.0,
            _ => lx,
        };
        pt.galley(pos2(lx, y - galley.size().y / 2.0), galley, c(p.text));
        let tx = match x.follow {
            Follow::Tab => tx.max(lx + w + 4.0),
            Follow::Space => lx + w + 4.0,
            Follow::Nothing => lx + w,
        };
        pt.rect_filled(Rect::from_min_size(pos2(tx, y - 2.0), vec2(70.0, 4.0)), 2.0, c(p.line));
    }
}

/// Auswahl der Ebene (und „für alle Ebenen“).
pub(super) fn level_pick(ui: &mut Ui, lvl: &mut usize, all: &mut bool, id: &str) {
    let items: Vec<(usize, String)> = (0..N).map(|i| (i, format!("Ebene {}", i + 1))).collect();
    let it: Vec<(usize, &str)> = items.iter().map(|(i, s)| (*i, s.as_str())).collect();
    ui.horizontal_wrapped(|ui| {
        widgets::combo(ui, id, lvl, &it);
        widgets::check(ui, all, "Für alle Ebenen");
    });
}

/// Karte „Position“: Ausrichtung, Einzug, Abstand zum Text.
pub(super) fn level_pos(ui: &mut Ui, lv: &mut [ListLevel], lvl: usize, all: bool) {
    let rng = if all { 0..N } else { lvl..lvl + 1 };
    let mut x = lv[lvl].clone();
    widgets::group(ui, "Position", |ui| {
        if widgets::row(ui, "Ausrichtung der Nummer", |ui| widgets::combo(ui, "ln-align", &mut x.align, &[(Align::Left, "Links"), (Align::Center, "Zentriert"), (Align::Right, "Rechts")])) {
            rng.clone().for_each(|i| lv[i].align = x.align);
        }
        if widgets::row(ui, "Nummer ab Rand", |ui| widgets::len(ui, &mut x.label_at, 0.0..=1000.0).changed()) {
            rng.clone().for_each(|i| lv[i].label_at = x.label_at);
        }
        if widgets::row(ui, "Text ab Rand", |ui| widgets::len(ui, &mut x.text_at, 0.0..=1000.0).changed()) {
            rng.clone().for_each(|i| lv[i].text_at = x.text_at);
        }
        if widgets::row(ui, "Nach der Nummer", |ui| widgets::combo(ui, "ln-follow", &mut x.follow, &[(Follow::Tab, "Tabulator bis zum Text"), (Follow::Space, "Leerzeichen"), (Follow::Nothing, "Nichts")])) {
            rng.clone().for_each(|i| lv[i].follow = x.follow);
        }
        if x.follow == Follow::Tab {
            if widgets::row(ui, "Tabulator bei", |ui| widgets::len(ui, &mut x.tab_at, 0.0..=1000.0).changed()) {
                rng.for_each(|i| lv[i].tab_at = x.tab_at);
            }
            widgets::hint(ui, "0 = der Tabulator endet am Text-Einzug.");
        }
    });
}

/// Zeichenart für die Auswahlliste.
#[derive(Clone, Copy, PartialEq)]
enum Ks {
    None,
    Bullet,
    Arabic,
    AlphaUpper,
    AlphaLower,
    RomanUpper,
    RomanLower,
}

fn ks_of(k: &NumKind) -> Ks {
    match k {
        NumKind::None => Ks::None,
        NumKind::Bullet(_) => Ks::Bullet,
        NumKind::Arabic => Ks::Arabic,
        NumKind::AlphaUpper => Ks::AlphaUpper,
        NumKind::AlphaLower => Ks::AlphaLower,
        NumKind::RomanUpper => Ks::RomanUpper,
        NumKind::RomanLower => Ks::RomanLower,
    }
}

/// Karte „Anpassen“: Art, Start, Zeichen, davor/dahinter, Ebenen, Zeichenvorlage.
pub(super) fn level_custom(ui: &mut Ui, lv: &mut [ListLevel], lvl: usize, all: bool, chars: &[String]) {
    let rng = if all { 0..N } else { lvl..lvl + 1 };
    let mut x = lv[lvl].clone();
    widgets::group(ui, "Nummer", |ui| {
        let items = [(Ks::None, "Keine"), (Ks::Bullet, "Aufzählungszeichen"), (Ks::Arabic, "1, 2, 3 …"), (Ks::AlphaUpper, "A, B, C …"), (Ks::AlphaLower, "a, b, c …"), (Ks::RomanUpper, "I, II, III …"), (Ks::RomanLower, "i, ii, iii …")];
        let mut k = ks_of(&x.kind);
        if widgets::row(ui, "Art", |ui| widgets::combo(ui, "ln-kind", &mut k, &items)) {
            x.kind = match k {
                Ks::None => NumKind::None,
                Ks::Bullet => NumKind::Bullet('•'),
                Ks::Arabic => NumKind::Arabic,
                Ks::AlphaUpper => NumKind::AlphaUpper,
                Ks::AlphaLower => NumKind::AlphaLower,
                Ks::RomanUpper => NumKind::RomanUpper,
                Ks::RomanLower => NumKind::RomanLower,
            };
            rng.clone().for_each(|i| lv[i].kind = x.kind.clone());
        }
        if let NumKind::Bullet(ch) = x.kind {
            let mut s = ch.to_string();
            if widgets::row(ui, "Zeichen", |ui| widgets::text(ui, &mut s, "•").changed()) {
                if let Some(n) = s.chars().last() {
                    x.kind = NumKind::Bullet(n);
                    rng.clone().for_each(|i| lv[i].kind = x.kind.clone());
                }
            }
            ui.horizontal_wrapped(|ui| {
                for b in ['•', '◦', '▪', '■', '–', '►', '◆', '○'] {
                    if ui.add_sized(vec2(32.0, 30.0), egui::Button::new(egui::RichText::new(b.to_string()).font(font_id(FontKey::default(), 14.0)))).clicked() {
                        x.kind = NumKind::Bullet(b);
                        rng.clone().for_each(|i| lv[i].kind = x.kind.clone());
                    }
                }
            });
            let img_ok = ui.ctx().data(|d| d.get_temp::<bool>(egui::Id::unique("w-bullet-img-ok"))).unwrap_or(false);
            if img_ok || !x.image.is_empty() {
              widgets::row(ui, "Bild statt Zeichen", |ui| {
                if x.image.is_empty() {
                    if crate::style::outline_btn(ui, "Bild aus Datei…", 28.0).clicked() {
                        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("w-bullet-img-pick"), true));
                    }
                } else {
                    ui.label("eingebettetes Bild");
                    if crate::style::plain_btn(ui, "Entfernen", 28.0).clicked() {
                        x.image.clear();
                        rng.clone().for_each(|i| lv[i].image.clear());
                    }
                }
              });
            }
        } else if x.kind != NumKind::None {
            let mut st = x.start as i32;
            if widgets::row(ui, "Beginnen bei", |ui| widgets::int(ui, &mut st, 0..=9999).changed()) {
                x.start = st.max(0) as u32;
                rng.clone().for_each(|i| lv[i].start = x.start);
            }
        }
        if x.kind != NumKind::None {
            if widgets::row(ui, "Davor", |ui| widgets::text(ui, &mut x.prefix, "").changed()) {
                rng.clone().for_each(|i| lv[i].prefix = x.prefix.clone());
            }
            if widgets::row(ui, "Dahinter", |ui| widgets::text(ui, &mut x.suffix, "").changed()) {
                rng.clone().for_each(|i| lv[i].suffix = x.suffix.clone());
            }
        }
        if !matches!(x.kind, NumKind::Bullet(_) | NumKind::None) {
            let mut n = x.show_levels.max(1) as i32;
            if widgets::row(ui, "Ebenen anzeigen", |ui| widgets::int(ui, &mut n, 1..=(lvl as i32 + 1).max(1)).changed()) {
                x.show_levels = n as u8;
                rng.clone().for_each(|i| lv[i].show_levels = x.show_levels.min(i as u8 + 1));
            }
            widgets::hint(ui, "Mehrere Ebenen ergeben Nummern wie „1.2.3“.");
        }
        if widgets::row(ui, "Zeichenvorlage", |ui| name_combo(ui, "ln-cs", &mut x.char_style, chars, "Keine")) {
            rng.clone().for_each(|i| lv[i].char_style = x.char_style.clone());
        }
        if x.kind != NumKind::None {
            let mut col = if x.color == 0 { None } else { Some(x.color) };
            if widgets::row(ui, "Farbe", |ui| widgets::color_btn(ui, "ln-color", &mut col, "Wie Text")) {
                x.color = col.map_or(0, |v| v | 0xFF00_0000);
                rng.clone().for_each(|i| lv[i].color = x.color);
            }
            let mut sz = x.rel_size;
            if widgets::row(ui, "Relative Größe", |ui| ui.add(egui::Slider::new(&mut sz, 25.0..=400.0).suffix(" %").integer().clamping(egui::SliderClamping::Never)).changed()) {
                x.rel_size = sz.max(10.0);
                rng.for_each(|i| lv[i].rel_size = x.rel_size);
            }
        }
    });
}

/// Dialog „Aufzählung und Nummerierung“.
pub struct BulletsDlg {
    levels: Vec<ListLevel>,
    /// Name der Liste der Auswahl (leer = keine).
    cur: String,
    /// true = neue Liste anlegen.
    new: bool,
    new_name: String,
    tab: usize,
    lvl: usize,
    all: bool,
    names: Names,
}

impl BulletsDlg {
    /// Öffnet den Dialog mit der Liste an der Schreibmarke (oder einer neuen).
    pub fn new(w: &Writer) -> Self {
        let cur = w.fmt().list.as_ref().map(|l| l.0.clone()).unwrap_or_default();
        let lvl = w.fmt().list.as_ref().map(|l| l.1 as usize).unwrap_or(0).min(N - 1);
        let levels = w.d.styles.list_style(&cur).map(|l| l.levels.clone()).unwrap_or_else(|| w.d.styles.list_style(LIST_BULLET).map(|l| l.levels.clone()).unwrap_or_default());
        let levels = ten(levels);
        let tab = if matches!(levels[0].kind, NumKind::Bullet(_)) || cur.is_empty() { 0 } else if levels[0].show_levels > 1 { 2 } else { 1 };
        let new_name = w.d.styles.free_name("Eigene Liste", &|n| styleops::exists(&w.d, StyleKind::List, n));
        BulletsDlg { levels, new: cur.is_empty(), cur, new_name, tab, lvl, all: false, names: Names::of(w) }
    }
}

impl Dialog for BulletsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let tabs = ["Unsortiert", "Sortiert", "Gliederung", "Position", "Anpassen"];
        // Bild für das Aufzählungszeichen: gewählte Datei übernehmen bzw. Auswahl anfordern
        if let Some(name) = w.bullet_img.take() {
            let rng = if self.all { 0..N } else { self.lvl..self.lvl + 1 };
            for i in rng {
                self.levels[i].image = name.clone();
                if !matches!(self.levels[i].kind, NumKind::Bullet(_)) {
                    self.levels[i].kind = NumKind::Bullet('•');
                }
            }
        }
        if ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("w-bullet-img-pick"))).unwrap_or(false) {
            sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::BulletImage), kinds: vec![FileKind::Image] });
        }
        let ok_ok = !self.new || !self.new_name.trim().is_empty() && !styleops::exists(&w.d, StyleKind::List, self.new_name.trim());
        ctx.data_mut(|d| d.insert_temp(egui::Id::unique("w-bullet-img-ok"), true));
        let r = widgets::Dlg::new("w-bullets", "Aufzählung und Nummerierung").width(dw(ctx, 600.0)).ok_enabled(ok_ok).show(ctx, |ui| {
            widgets::group(ui, "Speichern als", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(!self.cur.is_empty(), |ui| {
                        if widgets::radio(ui, &mut self.new, false, &format!("Liste „{}“ ändern", self.cur)) && self.cur.is_empty() {
                            self.new = true;
                        }
                    });
                    widgets::radio(ui, &mut self.new, true, "Neue Liste anlegen");
                });
                if self.new {
                    widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.new_name, "Name der neuen Liste").changed());
                    if !ok_ok {
                        widgets::hint(ui, "Der Name fehlt oder ist schon vergeben.");
                    }
                }
            });
            widgets::tabs(ui, &mut self.tab, &tabs);
            match self.tab {
                0..=2 => {
                    if let Some(l) = preset_grid(ui, self.tab, &self.levels) {
                        self.levels = l;
                    }
                    widgets::hint(ui, "Wähle eine Vorgabe. Unter „Position“ und „Anpassen“ kannst du jede Ebene verfeinern.");
                }
                3 => {
                    level_pick(ui, &mut self.lvl, &mut self.all, "bd-lvl");
                    level_pos(ui, &mut self.levels, self.lvl, self.all);
                }
                _ => {
                    level_pick(ui, &mut self.lvl, &mut self.all, "bd-lvl2");
                    level_custom(ui, &mut self.levels, self.lvl, self.all, &self.names.chr);
                }
            }
            ui.add_space(sp::M);
            ui.label(egui::RichText::new("Vorschau").size(fs::SMALL).color(c(pal().dim)));
            levels_preview(ui, &self.levels, self.lvl);
        });
        ctx.data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("w-bullet-img-ok")));
        match r {
            Done::Ok => {
                let levels = self.levels.clone();
                let name = if self.new { self.new_name.trim().to_string() } else { self.cur.clone() };
                let new = self.new;
                let assign = new || w.fmt().list.is_none();
                w.apply(sh.now, |d| {
                    if new || d.styles.list_style(&name).is_none() {
                        let base = if d.styles.list_style(&name).is_some() { name.clone() } else { String::new() };
                        let _ = styleops::new_style(d, StyleKind::List, &name, &base);
                    }
                    if let Some(l) = d.styles.list.iter_mut().find(|l| l.name == name) {
                        l.levels = levels;
                    }
                });
                if assign {
                    w.set_para(&ParaProps { list: Some(name), ..Default::default() }, sh.now);
                }
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

/// Dialog „Kapitelnummerierung“.
pub struct OutlineDlg {
    levels: Vec<ListLevel>,
    /// Absatzvorlage je Ebene (leer = keine).
    styles: Vec<String>,
    styles0: Vec<String>,
    list: String,
    tab: usize,
    lvl: usize,
    names: Names,
}

impl OutlineDlg {
    /// Öffnet den Dialog mit der Kapitelnummerierung des Dokuments.
    pub fn new(w: &Writer) -> Self {
        let list = if w.d.set.outline_list.is_empty() { LIST_OUTLINE.to_string() } else { w.d.set.outline_list.clone() };
        let levels = ten(w.d.styles.list_style(&list).map(|l| l.levels.clone()).unwrap_or_else(|| builtin().list_style(LIST_OUTLINE).map(|l| l.levels.clone()).unwrap_or_default()));
        let styles: Vec<String> = (1..=N as u8)
            .map(|l| {
                let want = format!("Überschrift {l}");
                let by_level = |s: &&owndraw_core::ownwrite::style::ParaStyle| s.p.outline_level == Some(l);
                if w.d.styles.para.iter().any(|s| s.name == want && by_level(&s)) { want } else { w.d.styles.para.iter().find(by_level).map(|s| s.name.clone()).unwrap_or_default() }
            })
            .collect();
        OutlineDlg { levels, styles0: styles.clone(), styles, list, tab: 0, lvl: 0, names: Names::of(w) }
    }
}

impl Dialog for OutlineDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-outline", "Kapitelnummerierung").width(dw(ctx, 600.0)).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Nummerierung", "Position"]);
            let items: Vec<(usize, String)> = (0..N).map(|i| (i, format!("Ebene {}", i + 1))).collect();
            let it: Vec<(usize, &str)> = items.iter().map(|(i, s)| (*i, s.as_str())).collect();
            widgets::combo(ui, "ol-lvl", &mut self.lvl, &it);
            if self.tab == 0 {
                widgets::group(ui, "Absatzvorlage", |ui| {
                    widgets::row(ui, "Vorlage dieser Ebene", |ui| name_combo(ui, "ol-style", &mut self.styles[self.lvl], &self.names.para, "Keine"));
                });
                level_custom(ui, &mut self.levels, self.lvl, false, &self.names.chr);
            } else {
                level_pos(ui, &mut self.levels, self.lvl, false);
            }
            ui.add_space(sp::M);
            ui.label(egui::RichText::new("Vorschau").size(fs::SMALL).color(c(pal().dim)));
            levels_preview(ui, &self.levels, self.lvl);
        });
        match r {
            Done::Ok => {
                let (levels, list, sty, sty0) = (self.levels.clone(), self.list.clone(), self.styles.clone(), self.styles0.clone());
                w.apply(sh.now, |d| {
                    match d.styles.list.iter_mut().find(|l| l.name == list) {
                        Some(l) => l.levels = levels,
                        None => d.styles.list.push(ListStyle { name: list.clone(), levels, user: false, hidden: false }),
                    }
                    d.set.outline_list = list;
                    for (i, (new, old)) in sty.iter().zip(&sty0).enumerate() {
                        if new == old {
                            continue;
                        }
                        let lv = i as u8 + 1;
                        if let Some(s) = d.styles.para.iter_mut().find(|s| &s.name == old && s.p.outline_level == Some(lv)) {
                            s.p.outline_level = None;
                        }
                        if let Some(s) = d.styles.para.iter_mut().find(|s| &s.name == new) {
                            s.p.outline_level = Some(lv);
                        }
                    }
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}
