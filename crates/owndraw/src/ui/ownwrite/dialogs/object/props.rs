//! Eigenschaften von Bild, Rahmen, Form und anderen Objekten (ein gemeinsamer Dialog mit Karten) und „Rahmen einfügen“.

use super::{dw, fit, paint_tex, tex_for, Cache};
use crate::style::{c, fs, pal, sp};
use crate::ui::ownwrite::widgets::{self as wd, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use crate::app::Shared;
use egui::{pos2, vec2, Rect, Stroke, StrokeKind, Ui};
use owndraw_core::ownwrite::{frames, imgfx, objects, Anchor, Arrow, Border, Columns, Doc, Frame, FrameKind, HAlign, ImageFilter, ImageMode, Pos, RelTo, StrokeStyle, VAlign, VAlignF, Wrap};

/// Karten des Dialogs.
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Pos,
    Wrap,
    Crop,
    Image,
    Color,
    Border,
    Fill,
    Cols,
    Extra,
    Link,
    /// Makros an Ereignissen (Klick, Maus darüber/verlässt, Laden).
    Macro,
    /// Schwebender Rahmen: Inhalt (Adresse, Name, Rollbalken, Rand, Abstand).
    Floating,
}

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::Pos => "Position und Größe",
            Tab::Wrap => "Umlauf",
            Tab::Crop => "Zuschneiden",
            Tab::Image => "Bild",
            Tab::Color => "Farbe und Filter",
            Tab::Border => "Umrandung",
            Tab::Fill => "Fläche",
            Tab::Cols => "Spalten",
            Tab::Extra => "Zusätze",
            Tab::Link => "Hyperlink",
            Tab::Macro => "Makro",
            Tab::Floating => "Inhalt",
        }
    }
}

const RELS: [(RelTo, &str); 4] = [(RelTo::Para, "Absatzbereich"), (RelTo::PageText, "Seitentextbereich"), (RelTo::Page, "Ganze Seite"), (RelTo::Char, "Zeichen")];

/// Verankerung ändern wie im Kern (`frames::set_anchor`), aber auf der Dialogkopie.
fn reanchor(f: &mut Frame, a: Anchor) {
    let mut d = Doc::new();
    d.frames.insert(1, f.clone());
    frames::set_anchor(&mut d, 1, a);
    if let Some(n) = d.frames.remove(&1) {
        *f = n;
    }
}

/// Dialog „Bild-/Rahmeneigenschaften“ und „Rahmen einfügen“.
pub struct FramePropsDlg {
    /// None = neuer Textrahmen.
    id: Option<u32>,
    at: Pos,
    title: &'static str,
    f: Frame,
    orig: Frame,
    tab: usize,
    tabs: Vec<Tab>,
    ratio: f32,
    rel_w: bool,
    rel_h: bool,
    text_w: f32,
    text_h: f32,
    fill_tr: f32,
    /// Bearbeitete Fläche (Form: Füllung der Form, sonst Hintergrund).
    fill_ed: owndraw_core::ownwrite::Fill,
    imgs: std::sync::Arc<owndraw_core::ownwrite::io::Images>,
    taken: Vec<String>,
    /// Aufgelöste Rahmenvorlagen (für die Auswahl der verknüpften Vorlage).
    fstyles: Vec<owndraw_core::ownwrite::style::FrameStyle>,
    tex: Cache,
    /// Makros aus Extras ▸ Makros: Name und Befehlsfolge.
    macros: Vec<(String, Vec<String>)>,
}

impl FramePropsDlg {
    /// Eigenschaften des Rahmens `id`.
    pub fn edit(w: &mut Writer, id: u32) -> Self {
        let f = w.d.frames.get(&id).cloned().unwrap_or_default();
        let title = match &f.kind {
            FrameKind::Image(_) => "Bild",
            FrameKind::Text { .. } => "Rahmen",
            FrameKind::Shape { .. } => "Form",
            _ => "Objekt",
        };
        let taken = w.d.frames.iter().filter(|(k, _)| **k != id).map(|(_, x)| x.name.clone()).filter(|n| !n.is_empty()).collect();
        Self::build(w, Some(id), f, title, taken)
    }

    /// „Schwebender Rahmen einfügen“: neuer schwebender Rahmen (Karte „Inhalt“ zuerst).
    pub fn new_floating(w: &mut Writer) -> Self {
        let n = (1..).map(|i| format!("Rahmen{i}")).find(|n| !w.d.frames.values().any(|f| &f.name == n)).unwrap_or_default();
        let f = Frame { kind: FrameKind::Floating { src: String::new(), name: n.clone(), scroll: 0, border: 0, space: None, preview: String::new() }, w: 340.0, h: 200.0, anchor: Anchor::Para, wrap: Wrap::None, name: n, ..Default::default() };
        let taken = w.d.frames.values().map(|x| x.name.clone()).filter(|n| !n.is_empty()).collect();
        Self::build(w, None, f, "Schwebender Rahmen", taken)
    }

    /// Karte „Inhalt“ des schwebenden Rahmens.
    fn tab_floating(&mut self, ui: &mut Ui) {
        let FrameKind::Floating { src, name, scroll, border, space, preview } = &mut self.f.kind else { return };
        wd::group(ui, "Inhalt", |ui| {
            wd::row(ui, "Name", |ui| wd::text(ui, name, "Zielname für Links (target)"));
            wd::row(ui, "Adresse/Datei", |ui| {
                if wd::text(ui, src, "https://… oder Pfad einer Datei").changed() {
                    preview.clear();
                }
            });
            wd::hint(ui, "Eine Textdatei (.odt, .docx, .owndraw …) zeigt nach dem Einfügen ihren Anfang als Vorschau; Webseiten erscheinen im HTML-Export als <iframe>.");
        });
        wd::group(ui, "Rollbalken", |ui| {
            wd::combo(ui, "w-ff-scroll", scroll, &[(0u8, "Automatisch"), (1, "Ein"), (2, "Aus")]);
        });
        wd::group(ui, "Rand", |ui| {
            wd::combo(ui, "w-ff-border", border, &[(0u8, "Automatisch"), (1, "Ein"), (2, "Aus")]);
        });
        wd::group(ui, "Abstand zum Inhalt", |ui| {
            let mut std = space.is_none();
            if wd::check(ui, &mut std, "Standard") {
                *space = if std { None } else { Some([8.0, 8.0]) };
            }
            if let Some(sp2) = space {
                wd::row(ui, "Breite (px)", |ui| ui.add(egui::DragValue::new(&mut sp2[0]).range(0.0..=200.0).speed(1.0)));
                wd::row(ui, "Höhe (px)", |ui| ui.add(egui::DragValue::new(&mut sp2[1]).range(0.0..=200.0).speed(1.0)));
            }
        });
    }

    /// Karte „Makro“: je Ereignis ein Makro aus Extras ▸ Makros (die Befehlsfolge wird ins Dokument kopiert).
    fn tab_macro(&mut self, ui: &mut Ui) {
        let mut names: Vec<String> = vec!["(keins)".to_string()];
        names.extend(self.macros.iter().map(|m| m.0.clone()));
        wd::group(ui, "Ereignisse", |ui| {
            for (i, (label, _)) in owndraw_core::ownwrite::FrameEvents::ALL.iter().enumerate() {
                let cur = self.f.events.get(i).clone();
                let mut sel = if cur.is_empty() { names[0].clone() } else { cur.name.clone() };
                let mut opts = names.clone();
                if !cur.is_empty() && !opts.contains(&cur.name) {
                    opts.push(cur.name.clone());
                }
                let changed = wd::row(ui, label, |ui| wd::combo_str(ui, &format!("w-fp-mac{i}"), &mut sel, &opts, 240.0));
                if changed {
                    *self.f.events.get_mut(i) = if sel == names[0] {
                        Default::default()
                    } else {
                        let cmds = self.macros.iter().find(|m| m.0 == sel).map(|m| m.1.clone()).unwrap_or(cur.cmds);
                        owndraw_core::ownwrite::MacroRef { name: sel, cmds }
                    };
                }
            }
        });
        if self.macros.is_empty() {
            wd::hint(ui, "Es gibt noch keine Makros. Zeichne eins auf unter Extras ▸ Makros ▸ Befehle aufzeichnen.");
        }
        wd::hint(ui, "Die Makros laufen im Lesemodus bzw. mit Strg+Klick; „Objekt geladen“ beim Öffnen des Dokuments. Die Befehlsfolge wird ins Dokument kopiert.");
    }

    /// „Rahmen einfügen“: neuer Textrahmen mit den Vorgaben der Rahmenvorlage.
    pub fn new_textbox(w: &mut Writer) -> Self {
        let fs = w.d.styles.frame_style("Rahmen").cloned().unwrap_or_default();
        let f = Frame { kind: FrameKind::Text { story: 0, cols: Columns::default() }, w: 170.0, h: 70.0, anchor: fs.anchor, wrap: fs.wrap, halign: fs.halign, valign: fs.valign, margin: fs.margin, borders: fs.borders, bg: fs.bg, ..Default::default() };
        let taken = w.d.frames.values().map(|x| x.name.clone()).filter(|n| !n.is_empty()).collect();
        Self::build(w, None, f, "Rahmen einfügen", taken)
    }

    fn build(w: &mut Writer, id: Option<u32>, f: Frame, title: &'static str, taken: Vec<String>) -> Self {
        let text_w = w.text_width().max(50.0);
        let pname = w.cur_page_style();
        let ps = w.d.styles.page_or_default(&pname);
        let text_h = (ps.p.h - ps.p.mt - ps.p.mb).max(50.0);
        let mut tabs = if matches!(f.kind, FrameKind::Floating { .. }) { vec![Tab::Floating, Tab::Pos, Tab::Wrap] } else { vec![Tab::Pos, Tab::Wrap] };
        match &f.kind {
            FrameKind::Image(_) => tabs.extend([Tab::Crop, Tab::Image, Tab::Color]),
            _ => {}
        }
        tabs.extend([Tab::Border, Tab::Fill]);
        if matches!(f.kind, FrameKind::Text { .. }) {
            tabs.push(Tab::Cols);
        }
        tabs.extend([Tab::Extra, Tab::Link, Tab::Macro]);
        let macros = w.opts.custom.macros.iter().map(|m| (m.name.clone(), m.cmds.clone())).collect();
        let mut d = FramePropsDlg { id, at: super::ins_pos(w), title, orig: f.clone(), f, tab: 0, tabs, ratio: 1.0, rel_w: false, rel_h: false, text_w, text_h, fill_tr: 0.0, fill_ed: Default::default(), imgs: std::sync::Arc::new(w.doc.images.files.clone()), taken, fstyles: w.d.styles.frame.iter().filter_map(|s| w.d.styles.frame_style_resolved(&s.name)).collect(), tex: None, macros };
        d.sync();
        d
    }

    /// Hilfswerte aus `f` neu ableiten (Seitenverhältnis, Füll-Transparenz).
    fn sync(&mut self) {
        self.ratio = if self.f.w > 0.0 { self.f.h / self.f.w } else { 1.0 };
        let a = self.f.bg >> 24;
        self.fill_tr = if a == 0 { 0.0 } else { 100.0 - a as f32 * 100.0 / 255.0 };
        let legacy = match &self.f.kind {
            FrameKind::Shape { fill, .. } | FrameKind::Path { fill, .. } => *fill,
            _ => self.f.bg,
        };
        self.fill_ed = owndraw_core::ownwrite::Fill::eff(legacy, &self.f.fill);
    }

    /// Bearbeitete Fläche in den Rahmen übernehmen (altes Farbfeld und erweiterte Fläche).
    fn store_fill(&mut self) {
        let (legacy, fl) = self.fill_ed.clone().store();
        self.f.fill = fl;
        match &mut self.f.kind {
            FrameKind::Shape { fill, .. } | FrameKind::Path { fill, .. } => *fill = legacy,
            _ => self.f.bg = legacy,
        }
    }

    fn sync_tr(&mut self) {
        let a = self.f.bg >> 24;
        self.fill_tr = if a == 0 { 0.0 } else { 100.0 - a as f32 * 100.0 / 255.0 };
    }

    fn name_taken(&self) -> bool {
        let n = self.f.name.trim();
        !n.is_empty() && self.taken.iter().any(|t| t == n)
    }

    fn set_w(&mut self, v: f32) {
        self.f.w = v.clamp(6.0, 5000.0);
        if self.f.keep_ratio {
            self.f.h = (self.f.w * self.ratio).clamp(6.0, 5000.0);
        }
    }

    fn set_h(&mut self, v: f32) {
        self.f.h = v.clamp(6.0, 5000.0);
        if self.f.keep_ratio && self.ratio > 0.0 {
            self.f.w = (self.f.h / self.ratio).clamp(6.0, 5000.0);
        }
    }

    // ---------------------------------------------------------------- Position und Größe

    fn tab_pos(&mut self, ui: &mut Ui) {
        let img = matches!(self.f.kind, FrameKind::Image(_));
        let text = matches!(self.f.kind, FrameKind::Text { .. });
        if !self.fstyles.is_empty() {
            wd::group(ui, "Rahmenvorlage", |ui| {
                let cur = self.f.style.clone();
                let mut names: Vec<String> = self.fstyles.iter().filter(|s| !s.hidden || s.name == cur).map(|s| s.name.clone()).collect();
                names.sort_by_key(|n| n.to_lowercase());
                let mut pick = cur.clone();
                wd::row(ui, "Verknüpft mit", |ui| super::super::format::name_combo(ui, "w-fp-style", &mut pick, &names, "Keine"));
                if pick != cur {
                    match self.fstyles.iter().find(|s| s.name == pick).cloned() {
                        Some(st) => {
                            // Werte der Vorlage übernehmen (sichtbar in den Reitern); abweichende Werte danach bleiben eigene
                            self.f.style = st.name.clone();
                            self.f.anchor = st.anchor;
                            self.f.wrap = st.wrap;
                            self.f.halign = st.halign;
                            self.f.valign = st.valign;
                            self.f.margin = st.margin;
                            self.f.borders = st.borders;
                            self.f.bg = st.bg;
                            self.f.x = st.x;
                            self.f.y = st.y;
                        }
                        None => self.f.style.clear(),
                    }
                }
                if let Some(st) = self.fstyles.iter().find(|s| s.name == self.f.style) {
                    let diff = self.f.anchor != st.anchor || self.f.wrap != st.wrap || self.f.halign != st.halign || self.f.valign != st.valign || self.f.margin != st.margin || self.f.borders != st.borders || self.f.bg != st.bg || self.f.x != st.x || self.f.y != st.y;
                    wd::hint(ui, if diff { "Einige Werte weichen von der Vorlage ab und bleiben bei Änderungen der Vorlage erhalten." } else { "Alle Werte kommen aus der Vorlage; Änderungen der Vorlage wirken hier." });
                }
            });
        }
        wd::group(ui, "Größe", |ui| {
            wd::row(ui, "Breite", |ui| {
                if self.rel_w {
                    let mut p = self.f.w / self.text_w;
                    if wd::percent(ui, &mut p, 0.01..=10.0).changed() {
                        self.set_w(p * self.text_w);
                    }
                } else {
                    let mut v = self.f.w;
                    if wd::len(ui, &mut v, 6.0..=5000.0).changed() {
                        self.set_w(v);
                    }
                }
                wd::check(ui, &mut self.rel_w, "relativ zur Textbreite");
            });
            wd::row(ui, "Höhe", |ui| {
                if text && self.f.auto_h {
                    ui.label("automatisch");
                } else if self.rel_h {
                    let mut p = self.f.h / self.text_h;
                    if wd::percent(ui, &mut p, 0.01..=10.0).changed() {
                        self.set_h(p * self.text_h);
                    }
                } else {
                    let mut v = self.f.h;
                    if wd::len(ui, &mut v, 6.0..=5000.0).changed() {
                        self.set_h(v);
                    }
                }
                if !(text && self.f.auto_h) {
                    wd::check(ui, &mut self.rel_h, "relativ zur Seitenhöhe");
                }
            });
            if text {
                wd::check(ui, &mut self.f.auto_h, "Höhe automatisch an den Inhalt anpassen");
            }
            if wd::check(ui, &mut self.f.keep_ratio, "Seitenverhältnis beibehalten") {
                self.ratio = if self.f.w > 0.0 { self.f.h / self.f.w } else { 1.0 };
            }
            if img {
                if let FrameKind::Image(im) = &self.f.kind {
                    let (nw, nh) = (im.nat_w, im.nat_h);
                    if nw > 0.0 && nh > 0.0 && crate::style::outline_btn(ui, "Originalgröße", 28.0).clicked() {
                        let (vw, vh) = (1.0 - im.crop[0] - im.crop[2], 1.0 - im.crop[1] - im.crop[3]);
                        self.f.w = (nw * vw).max(6.0);
                        self.f.h = (nh * vh).max(6.0);
                        self.ratio = self.f.h / self.f.w;
                    }
                }
            } else if !matches!(self.f.kind, FrameKind::Image(_)) {
                wd::row(ui, "Drehwinkel", |ui| {
                    wd::num(ui, &mut self.f.rot, -360.0..=360.0, 1.0, 0, "°");
                });
            }
        });
        wd::group(ui, "Verankerung", |ui| {
            let mut a = self.f.anchor;
            if wd::seg(ui, &mut a, &[(Anchor::AsChar, "Als Zeichen"), (Anchor::Char, "Am Zeichen"), (Anchor::Para, "Am Absatz"), (Anchor::Frame, "Am Rahmen"), (Anchor::Page, "An der Seite")]) {
                reanchor(&mut self.f, a);
            }
            if self.f.anchor == Anchor::Page {
                wd::row(ui, "Seite", |ui| {
                    let mut p = self.f.page.max(1) as i32;
                    if wd::int(ui, &mut p, 1..=9999).changed() {
                        self.f.page = p as u32;
                    }
                });
            }
        });
        if self.f.anchor == Anchor::AsChar {
            wd::hint(ui, "Das Objekt steht wie ein Buchstabe in der Zeile. Wähle „Am Zeichen“, „Am Absatz“ oder „An der Seite“, um es frei zu platzieren.");
        } else {
            wd::group(ui, "Waagerecht", |ui| {
                wd::row(ui, "Ausrichtung", |ui| {
                    wd::seg(ui, &mut self.f.halign, &[(HAlign::Left, "Links"), (HAlign::Center, "Mitte"), (HAlign::Right, "Rechts"), (HAlign::From, "Von links")]);
                });
                if self.f.halign == HAlign::From {
                    wd::row(ui, "Abstand", |ui| {
                        wd::len(ui, &mut self.f.x, -5000.0..=5000.0);
                    });
                }
                wd::row(ui, "Bezug", |ui| {
                    wd::combo(ui, "w-fp-hrel", &mut self.f.hrel, &RELS);
                });
            });
            wd::group(ui, "Senkrecht", |ui| {
                wd::row(ui, "Ausrichtung", |ui| {
                    wd::seg(ui, &mut self.f.valign, &[(VAlignF::Top, "Oben"), (VAlignF::Center, "Mitte"), (VAlignF::Bottom, "Unten"), (VAlignF::From, "Von oben")]);
                });
                if self.f.valign == VAlignF::From {
                    wd::row(ui, "Abstand", |ui| {
                        wd::len(ui, &mut self.f.y, -5000.0..=5000.0);
                    });
                }
                wd::row(ui, "Bezug", |ui| {
                    wd::combo(ui, "w-fp-vrel", &mut self.f.vrel, &RELS);
                });
            });
        }
        let mut lock = self.f.protect[1] && self.f.protect[2];
        if wd::check(ui, &mut lock, "Position und Größe schützen") {
            self.f.protect[1] = lock;
            self.f.protect[2] = lock;
        }
    }

    // ---------------------------------------------------------------- Umlauf

    fn tab_wrap(&mut self, ui: &mut Ui, wr: &Writer) {
        let aschar = self.f.anchor == Anchor::AsChar;
        if aschar {
            wd::hint(ui, "Bei „Als Zeichen“ verankerte Objekte laufen mit dem Text mit; einen Umlauf gibt es nur bei freier Verankerung.");
        }
        ui.add_enabled_ui(!aschar, |ui| {
            wd::group(ui, "Umlauf", |ui| {
                for (v, l) in [(Wrap::None, "Kein Umlauf (Text nur darüber und darunter)"), (Wrap::Before, "Davor (Text links vom Objekt)"), (Wrap::After, "Dahinter (Text rechts vom Objekt)"), (Wrap::Parallel, "Parallel (Text auf beiden Seiten)"), (Wrap::Optimal, "Dynamisch (auf der breiteren Seite)"), (Wrap::Through, "Durch (Objekt liegt über dem Text)")] {
                    wd::radio(ui, &mut self.f.wrap, v, l);
                }
                ui.add_enabled_ui(self.f.wrap == Wrap::Through, |ui| {
                    wd::check(ui, &mut self.f.behind, "Im Hintergrund (hinter dem Text)");
                });
            });
        });
        wd::group(ui, "Abstand zum Text", |ui| {
            for (i, l) in ["Links", "Rechts", "Oben", "Unten"].into_iter().enumerate() {
                wd::row(ui, l, |ui| {
                    wd::len(ui, &mut self.f.margin[i], 0.0..=500.0);
                });
            }
        });
        wd::group(ui, "Optionen", |ui| {
            ui.add_enabled_ui(!aschar && self.f.wrap != Wrap::None && self.f.wrap != Wrap::Through, |ui| {
                wd::check(ui, &mut self.f.wrap_first, "Nur erster Absatz (danach läuft der Text unter dem Objekt weiter)");
                wd::check(ui, &mut self.f.contour, "Kontur (Text folgt dem Umriss statt dem Rechteck)");
                ui.add_enabled_ui(self.f.contour, |ui| {
                    wd::check(ui, &mut self.f.contour_outside, "Nur außen (keine Lücken im Umriss füllen)");
                });
            });
        });
        if self.f.contour && !aschar {
            self.contour_editor(ui, wr);
        }
    }

    /// „Kontur bearbeiten“: Punkte ziehen, Doppelklick fügt einen Punkt ein, Rechtsklick entfernt ihn.
    fn contour_editor(&mut self, ui: &mut Ui, wr: &Writer) {
        wd::group(ui, "Kontur bearbeiten", |ui| {
            let own = self.f.contour_pts.len() >= 6;
            let auto = if own { "eigene Punkte" } else if matches!(self.f.kind, FrameKind::Shape { .. }) { "Umriss der Form" } else { "Rechteck" };
            wd::hint(ui, &format!("Aktuell: {auto}. Punkte ziehen; Doppelklick fügt einen Punkt ein, Rechtsklick entfernt einen."));
            ui.horizontal_wrapped(|ui| {
                if crate::style::plain_btn(ui, "Rechteck", 28.0).clicked() {
                    self.f.contour_pts = vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
                }
                if let FrameKind::Image(im) = &self.f.kind {
                    if crate::style::plain_btn(ui, "Aus dem Bild erzeugen", 28.0).clicked() {
                        if let Some(pm) = wr.doc.images.files.get(&im.file).and_then(|b| objects::decode(b)) {
                            let v = frames::contour_from_alpha(&pm, im.crop, im.flip_h, im.flip_v);
                            self.f.contour_pts = if v.len() >= 6 { v } else { vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0] };
                        }
                    }
                }
                if own && crate::style::plain_btn(ui, "Punkte entfernen", 28.0).clicked() {
                    self.f.contour_pts.clear();
                }
            });
            // Zeichenfläche im Seitenverhältnis des Objekts
            let aw = ui.available_width().clamp(120.0, 360.0);
            let asp = if self.f.w > 0.0 { (self.f.h / self.f.w).clamp(0.2, 3.0) } else { 1.0 };
            let (cw, ch) = if aw * asp > 220.0 { (220.0 / asp, 220.0) } else { (aw, aw * asp) };
            let (resp, pt) = ui.allocate_painter(vec2(cw + 20.0, ch + 20.0), egui::Sense::click());
            let box_r = Rect::from_min_size(resp.rect.min + vec2(10.0, 10.0), vec2(cw, ch));
            pt.rect_filled(box_r, 0.0, c(pal().card));
            pt.rect_stroke(box_r, 0.0, Stroke::new(1.0, c(pal().dim)), StrokeKind::Inside);
            let mut pts: Vec<(f32, f32)> = if own {
                self.f.contour_pts.chunks_exact(2).map(|p| (p[0], p[1])).collect()
            } else {
                frames::contour_polys(&self.f).and_then(|v| v.into_iter().max_by_key(|p| p.len())).unwrap_or_else(|| vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)])
            };
            let to = |p: (f32, f32)| pos2(box_r.left() + p.0 * cw, box_r.top() + p.1 * ch);
            let from = |q: egui::Pos2| (((q.x - box_r.left()) / cw).clamp(-0.5, 1.5), ((q.y - box_r.top()) / ch).clamp(-0.5, 1.5));
            let line: Vec<egui::Pos2> = pts.iter().map(|p| to(*p)).collect();
            if line.len() >= 2 {
                let mut closed = line.clone();
                closed.push(line[0]);
                pt.add(egui::Shape::line(closed, Stroke::new(1.5, c(pal().accent))));
            }
            let mut changed = false;
            let mut remove = None;
            for (i, q) in line.iter().enumerate() {
                let hr = Rect::from_center_size(*q, vec2(12.0, 12.0));
                let r = ui.interact(hr, egui::Id::new(("w-fp-ct", i)), egui::Sense::click_and_drag());
                if r.dragged() {
                    if let Some(m) = r.interact_pointer_pos() {
                        pts[i] = from(m);
                        changed = true;
                    }
                }
                if r.secondary_clicked() && pts.len() > 3 {
                    remove = Some(i);
                }
                pt.circle_filled(*q, if r.hovered() { 5.0 } else { 3.5 }, c(pal().accent));
            }
            if let Some(i) = remove {
                pts.remove(i);
                changed = true;
            }
            if resp.double_clicked() {
                if let Some(m) = resp.interact_pointer_pos() {
                    // auf der nächstgelegenen Kante einfügen
                    let p = from(m);
                    let n = pts.len();
                    let mut best = (f32::MAX, n);
                    for i in 0..n {
                        let (a, b) = (pts[i], pts[(i + 1) % n]);
                        let d = seg_dist(p, a, b);
                        if d < best.0 {
                            best = (d, i + 1);
                        }
                    }
                    pts.insert(best.1.min(pts.len()), p);
                    changed = true;
                }
            }
            if changed {
                self.f.contour_pts = pts.iter().flat_map(|p| [p.0, p.1]).collect();
            }
        });
    }

    // ---------------------------------------------------------------- Zuschneiden

    fn tab_crop(&mut self, ui: &mut Ui, wr: &Writer) {
        let keep = self.f.keep_ratio;
        let FrameKind::Image(im) = &mut self.f.kind else { return };
        let (fw, fh) = (&mut self.f.w, &mut self.f.h);
        let nw = if im.nat_w > 0.0 { im.nat_w } else { *fw };
        let nh = if im.nat_h > 0.0 { im.nat_h } else { *fh };
        let vw = (1.0 - im.crop[0] - im.crop[2]).max(0.05);
        let vh = (1.0 - im.crop[1] - im.crop[3]).max(0.05);
        let (mut sx, mut sy) = (*fw / (nw * vw), *fh / (nh * vh));
        let (full_w, full_h) = (nw * sx, nh * sy);
        wd::group(ui, "Zuschnitt", |ui| {
            for (i, l) in ["Links", "Rechts", "Oben", "Unten"].into_iter().enumerate() {
                // Reihenfolge der Felder: links, rechts, oben, unten; Modell: links, oben, rechts, unten
                let k = [0, 2, 1, 3][i];
                let (full, other) = if k % 2 == 0 { (full_w, im.crop[(k + 2) % 4]) } else { (full_h, im.crop[(k + 2) % 4]) };
                let mut v = im.crop[k] * full;
                wd::row(ui, l, |ui| {
                    if wd::len(ui, &mut v, 0.0..=full * 0.95).changed() {
                        im.crop[k] = (v / full.max(1.0)).clamp(0.0, 0.95 - other);
                        if k % 2 == 0 {
                            *fw = (full_w * (1.0 - im.crop[0] - im.crop[2])).max(6.0);
                        } else {
                            *fh = (full_h * (1.0 - im.crop[1] - im.crop[3])).max(6.0);
                        }
                    }
                });
            }
            if crate::style::outline_btn(ui, "Zuschnitt entfernen", 28.0).clicked() {
                im.crop = [0.0; 4];
                *fw = full_w.max(6.0);
                *fh = full_h.max(6.0);
            }
        });
        wd::group(ui, "Maßstab", |ui| {
            wd::row(ui, "Breite", |ui| {
                if wd::percent(ui, &mut sx, 0.01..=20.0).changed() {
                    *fw = (nw * sx * vw).max(6.0);
                    if keep {
                        sy = sx;
                        *fh = (nh * sy * vh).max(6.0);
                    }
                }
            });
            wd::row(ui, "Höhe", |ui| {
                if wd::percent(ui, &mut sy, 0.01..=20.0).changed() {
                    *fh = (nh * sy * vh).max(6.0);
                    if keep {
                        sx = sy;
                        *fw = (nw * sx * vw).max(6.0);
                    }
                }
            });
        });
        wd::group(ui, "Bildgröße (ohne Zuschnitt)", |ui| {
            wd::row(ui, "Breite", |ui| {
                let mut v = full_w;
                if wd::len(ui, &mut v, 6.0..=20000.0).changed() {
                    *fw = (v * vw).max(6.0);
                    if keep {
                        *fh = (*fw * (nh * vh) / (nw * vw)).max(6.0);
                    }
                }
            });
            wd::row(ui, "Höhe", |ui| {
                let mut v = full_h;
                if wd::len(ui, &mut v, 6.0..=20000.0).changed() {
                    *fh = (v * vh).max(6.0);
                    if keep {
                        *fw = (*fh * (nw * vw) / (nh * vh)).max(6.0);
                    }
                }
            });
        });
        // Vorschau mit Schnittrahmen
        let crop = im.crop;
        let file = im.file.clone();
        let ctx = ui.ctx().clone();
        let (rect, p) = wd::preview(ui, vec2(ui.available_width().min(360.0), 180.0));
        let tex = tex_for(&ctx, &mut self.tex, "w-fp-crop", file.clone(), || wr.doc.images.files.get(&file).and_then(|b| objects::decode(b)));
        match tex {
            Some(t) => {
                let r = fit(rect.shrink(8.0), nw, nh);
                paint_tex(&p, t, r);
                let cut = Rect::from_min_max(pos2(r.left() + crop[0] * r.width(), r.top() + crop[1] * r.height()), pos2(r.right() - crop[2] * r.width(), r.bottom() - crop[3] * r.height()));
                let dim = c(0x88000000);
                for q in [Rect::from_min_max(r.min, pos2(r.right(), cut.top())), Rect::from_min_max(pos2(r.left(), cut.bottom()), r.max), Rect::from_min_max(pos2(r.left(), cut.top()), pos2(cut.left(), cut.bottom())), Rect::from_min_max(pos2(cut.right(), cut.top()), pos2(r.right(), cut.bottom()))] {
                    p.rect_filled(q, 0.0, dim);
                }
                p.rect_stroke(cut, 0.0, Stroke::new(2.0, c(pal().accent)), StrokeKind::Inside);
            }
            None => {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, "Keine Vorschau", egui::FontId::proportional(fs::SMALL), c(pal().dim));
            }
        }
    }

    // ---------------------------------------------------------------- Bild

    fn tab_image(&mut self, ui: &mut Ui) {
        if let FrameKind::Image(im) = &mut self.f.kind {
            wd::group(ui, "Spiegeln", |ui| {
                wd::check(ui, &mut im.flip_h, "Waagerecht spiegeln");
                wd::check(ui, &mut im.flip_v, "Senkrecht spiegeln");
            });
        }
        wd::group(ui, "Drehung", |ui| {
            wd::row(ui, "Winkel", |ui| {
                wd::num(ui, &mut self.f.rot, -360.0..=360.0, 1.0, 0, "°");
                for (l, a) in [("-90°", -90.0), ("0°", 0.0), ("90°", 90.0)] {
                    if crate::style::plain_btn(ui, l, 28.0).clicked() {
                        self.f.rot = a;
                    }
                }
            });
        });
        self.opacity_group(ui, "Transparenz");
    }

    // ---------------------------------------------------------------- Farbe und Filter

    fn tab_color(&mut self, ui: &mut Ui, wr: &Writer) {
        let FrameKind::Image(im) = &mut self.f.kind else { return };
        let fx = &mut im.fx;
        wd::group(ui, "Farbe", |ui| {
            for (l, v) in [("Helligkeit", &mut fx.brightness), ("Kontrast", &mut fx.contrast), ("Rot", &mut fx.red), ("Grün", &mut fx.green), ("Blau", &mut fx.blue)] {
                wd::row(ui, l, |ui| {
                    ui.add(egui::Slider::new(v, -100.0..=100.0).suffix(" %").integer().clamping(egui::SliderClamping::Never));
                });
            }
            wd::row(ui, "Gamma", |ui| {
                ui.add(egui::Slider::new(&mut fx.gamma, 0.1..=5.0).logarithmic(true).clamping(egui::SliderClamping::Never));
            });
        });
        wd::group(ui, "Bildmodus", |ui| {
            wd::seg(ui, &mut fx.mode, &[(ImageMode::Standard, "Standard"), (ImageMode::Gray, "Graustufen"), (ImageMode::BlackWhite, "Schwarzweiß"), (ImageMode::Watermark, "Wasserzeichen")]);
        });
        wd::group(ui, "Filter (in der Reihenfolge des Anklickens)", |ui| {
            ui.horizontal_wrapped(|ui| {
                for f in ImageFilter::ALL {
                    let n = fx.filters.iter().filter(|x| **x == f).count();
                    let label = if n > 0 { format!("{} ({n})", f.label()) } else { f.label().to_string() };
                    if crate::style::outline_btn(ui, &label, 28.0).clicked() {
                        fx.filters.push(f);
                    }
                }
            });
            ui.horizontal(|ui| {
                if crate::style::plain_btn(ui, "Letzten Filter zurücknehmen", 28.0).clicked() {
                    fx.filters.pop();
                }
                if crate::style::plain_btn(ui, "Alle Einstellungen zurücksetzen", 28.0).clicked() {
                    *fx = Default::default();
                }
            });
            if !fx.filters.is_empty() {
                let names: Vec<&str> = fx.filters.iter().map(|f| f.label()).collect();
                wd::hint(ui, &format!("Angewendet: {}", names.join(", ")));
            }
        });
        // Vorschau mit den Einstellungen
        let (fx, file) = (fx.clone(), im.file.clone());
        let key = format!("{file}|{}", serde_json::to_string(&fx).unwrap_or_default());
        let ctx = ui.ctx().clone();
        let (rect, p) = wd::preview(ui, vec2(ui.available_width().min(360.0), 180.0));
        let tex = tex_for(&ctx, &mut self.tex, "w-fp-fx", key, || wr.doc.images.files.get(&file).and_then(|b| imgfx::decode_fx(b, &fx)));
        match tex {
            Some(t) => {
                let (nw, nh) = (t.size()[0] as f32, t.size()[1] as f32);
                paint_tex(&p, t, fit(rect.shrink(8.0), nw, nh));
            }
            None => {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, "Keine Vorschau", egui::FontId::proportional(fs::SMALL), c(pal().dim));
            }
        }
    }

    fn opacity_group(&mut self, ui: &mut Ui, title: &str) {
        wd::group(ui, title, |ui| {
            let mut tr = (255 - self.f.opacity as i32) as f32 * 100.0 / 255.0;
            wd::row(ui, "Transparenz", |ui| {
                if ui.add(egui::Slider::new(&mut tr, 0.0..=100.0).suffix(" %").integer().clamping(egui::SliderClamping::Never)).changed() {
                    self.f.opacity = (255.0 - tr.clamp(0.0, 100.0) * 2.55).round().clamp(0.0, 255.0) as u8;
                }
            });
        });
    }

    // ---------------------------------------------------------------- Umrandung, Fläche

    fn tab_fill(&mut self, ui: &mut Ui) {
        let shape = matches!(self.f.kind, FrameKind::Shape { .. } | FrameKind::Path { .. });
        if shape {
            wd::group(ui, "Füllung der Form", |ui| {
                let imgs = self.imgs.clone();
                if wd::fill_edit(ui, "w-fp-fill", &mut self.fill_ed, &imgs) {
                    self.store_fill();
                }
            });
        }
        wd::group(ui, if shape { "Hintergrund hinter der Form" } else { "Hintergrund" }, |ui| {
            if !shape {
                let imgs = self.imgs.clone();
                if wd::fill_edit(ui, "w-fp-fill", &mut self.fill_ed, &imgs) {
                    self.store_fill();
                    self.sync_tr();
                }
                return;
            }
            let mut col = if self.f.bg >> 24 == 0 { None } else { Some(self.f.bg) };
            wd::row(ui, "Farbe", |ui| {
                if wd::color_btn(ui, "w-fp-bg", &mut col, "Keine Füllung") {
                    self.f.bg = match col {
                        Some(x) => (x & 0x00FF_FFFF) | ((((100.0 - self.fill_tr) * 2.55).round().clamp(0.0, 255.0) as u32).max(1) << 24),
                        None => 0,
                    };
                }
            });
            ui.add_enabled_ui(self.f.bg >> 24 != 0, |ui| {
                wd::row(ui, "Transparenz", |ui| {
                    if ui.add(egui::Slider::new(&mut self.fill_tr, 0.0..=99.0).suffix(" %").integer().clamping(egui::SliderClamping::Never)).changed() {
                        self.f.bg = (self.f.bg & 0x00FF_FFFF) | ((((100.0 - self.fill_tr) * 2.55).round().clamp(1.0, 255.0) as u32) << 24);
                    }
                });
            });
        });
        // Ziehpunkt der Form als Regler (auf der Seite zieht man den gelben Punkt)
        if let FrameKind::Shape { shape: owndraw_core::ownwrite::ShapeKind::Std(s), .. } = &self.f.kind {
            if s.def().handle != owndraw_core::ownwrite::shapes::Handle::None {
                let a0 = s.def().a0;
                wd::group(ui, "Form anpassen", |ui| {
                    wd::row(ui, "Ziehpunkt", |ui| {
                        let mut v = self.f.adj.unwrap_or(a0) * 100.0;
                        if ui.add(egui::Slider::new(&mut v, 0.0..=100.0).suffix(" %").integer().clamping(egui::SliderClamping::Never)).changed() {
                            self.f.adj = Some(if v.is_finite() { (v / 100.0).clamp(0.0, 1.0) } else { a0 });
                        }
                        if ui.small_button("Standard").clicked() {
                            self.f.adj = None;
                        }
                    });
                });
            }
        }
        if let FrameKind::Shape { stroke, sw, .. } | FrameKind::Path { stroke, sw, .. } = &mut self.f.kind {
            wd::group(ui, "Linie", |ui| {
                let mut s = if *stroke >> 24 == 0 { None } else { Some(*stroke) };
                wd::row(ui, "Linie", |ui| {
                    if wd::color_btn(ui, "w-fp-shline", &mut s, "Keine Linie") {
                        *stroke = s.unwrap_or(0);
                    }
                });
                wd::row(ui, "Linienstärke", |ui| {
                    wd::num(ui, sw, 0.0..=40.0, 0.25, 2, "pt");
                });
            });
        }
        if matches!(self.f.kind, FrameKind::Shape { .. }) {
            wd::group(ui, "Linienart und Enden", |ui| {
                wd::row(ui, "Linienart", |ui| {
                    wd::seg(ui, &mut self.f.line, &[(StrokeStyle::Solid, "Durchgezogen"), (StrokeStyle::Dashed, "Gestrichelt"), (StrokeStyle::Dotted, "Gepunktet")]);
                });
                let items: Vec<(Arrow, &str)> = Arrow::ALL.iter().map(|a| (*a, a.label())).collect();
                wd::row(ui, "Linienanfang", |ui| {
                    wd::combo(ui, "w-fp-arr0", &mut self.f.arrow_start, &items);
                });
                wd::row(ui, "Linienende", |ui| {
                    wd::combo(ui, "w-fp-arr1", &mut self.f.arrow_end, &items);
                });
            });
        }
        if matches!(self.f.kind, FrameKind::Text { .. } | FrameKind::Shape { .. }) {
            wd::group(ui, "Inhalt im Objekt", |ui| {
                let mut v = self.f.content_valign.unwrap_or(if matches!(self.f.kind, FrameKind::Text { .. }) { VAlign::Top } else { VAlign::Center });
                wd::row(ui, "Senkrechte Ausrichtung", |ui| {
                    if wd::seg(ui, &mut v, &[(VAlign::Top, "Oben"), (VAlign::Center, "Mitte"), (VAlign::Bottom, "Unten")]) {
                        self.f.content_valign = Some(v);
                    }
                });
            });
        }
        if !matches!(self.f.kind, FrameKind::Image(_)) {
            self.opacity_group(ui, "Transparenz des ganzen Objekts");
        }
    }

    // ---------------------------------------------------------------- Spalten

    fn tab_cols(&mut self, ui: &mut Ui, wr: &Writer) {
        if !matches!(self.f.kind, FrameKind::Text { .. }) {
            return;
        }
        wd::group(ui, "Textrichtung", |ui| {
            wd::check(ui, &mut self.f.vertical, "Senkrecht (von oben nach unten)");
            wd::hint(ui, "Der Text läuft um 90 Grad gedreht von oben nach unten; die Zeilen folgen von rechts nach links.");
        });
        if let Some(id) = self.id {
            wd::group(ui, "Verkettung", |ui| {
                let name = |x: u32| wr.d.frames.get(&x).map(|f| if f.name.is_empty() { format!("Rahmen {x}") } else { f.name.clone() }).unwrap_or_default();
                let prev = frames::chain_prev(&wr.d, id);
                let next = wr.d.frames.get(&id).map(|f| f.next).filter(|n| *n != 0);
                wd::row(ui, "Vorgänger", |ui| {
                    ui.label(prev.map(name).unwrap_or_else(|| "keiner".into()));
                });
                wd::row(ui, "Nachfolger", |ui| {
                    ui.label(next.map(name).unwrap_or_else(|| "keiner".into()));
                });
                wd::hint(ui, "Verketten: Rahmen wählen, Format ▸ Rahmen und Objekt ▸ Verketten, dann den leeren Zielrahmen anklicken. Was nicht in den Rahmen passt, fließt in den nächsten.");
            });
        }
        let FrameKind::Text { cols, .. } = &mut self.f.kind else { return };
        wd::group(ui, "Spalten", |ui| {
            wd::row(ui, "Anzahl", |ui| {
                let mut n = cols.n.max(1) as i32;
                if wd::int(ui, &mut n, 1..=10).changed() {
                    cols.n = n as u8;
                    cols.widths.clear();
                }
            });
            wd::row(ui, "Abstand", |ui| {
                wd::len(ui, &mut cols.gap, 0.0..=200.0);
            });
            let n = cols.n.max(1) as usize;
            if n > 1 {
                let mut eq = cols.widths.is_empty();
                if wd::check(ui, &mut eq, "Gleich breite Spalten") {
                    cols.widths = if eq { Vec::new() } else { vec![1.0 / n as f32; n] };
                }
                if !eq {
                    cols.widths.resize(n, 1.0 / n as f32);
                    for i in 0..n {
                        wd::row(ui, &format!("Spalte {}", i + 1), |ui| {
                            wd::percent(ui, &mut cols.widths[i], 0.05..=1.0);
                        });
                    }
                    let sum: f32 = cols.widths.iter().sum();
                    wd::hint(ui, &format!("Summe: {:.0} % (die Breiten werden auf die Rahmenbreite verteilt).", sum * 100.0));
                }
            }
        });
        wd::group(ui, "Trennlinie", |ui| {
            let mut on = cols.sep.visible();
            if wd::check(ui, &mut on, "Linie zwischen den Spalten") {
                cols.sep = if on { Border::solid(0.75, 0xFF000000) } else { Border::NONE };
            }
            if on {
                wd::row(ui, "Breite", |ui| {
                    wd::line_width_combo(ui, "w-fp-colw", &mut cols.sep.w);
                });
                let mut col = Some(cols.sep.color);
                wd::row(ui, "Farbe", |ui| {
                    if wd::color_btn(ui, "w-fp-colc", &mut col, "") {
                        cols.sep.color = col.unwrap_or(0xFF000000);
                    }
                });
            }
        });
    }

    // ---------------------------------------------------------------- Zusätze, Hyperlink

    fn tab_extra(&mut self, ui: &mut Ui) {
        wd::group(ui, "Name und Beschreibung", |ui| {
            wd::row(ui, "Name", |ui| {
                wd::text(ui, &mut self.f.name, "z. B. Logo");
            });
            if self.name_taken() {
                ui.label(egui::RichText::new("Diesen Namen trägt schon ein anderes Objekt.").size(fs::SMALL).color(c(pal().danger_text)));
            }
            wd::row(ui, "Alternativtext", |ui| {
                wd::text(ui, &mut self.f.alt, "für Screenreader");
            });
            wd::row(ui, "Beschreibung", |ui| {
                wd::text_multi(ui, &mut self.f.title, "", 3);
            });
        });
        wd::group(ui, "Schützen", |ui| {
            wd::check(ui, &mut self.f.protect[0], "Inhalt schützen");
            wd::check(ui, &mut self.f.protect[1], "Position schützen");
            wd::check(ui, &mut self.f.protect[2], "Größe schützen");
        });
        wd::group(ui, "Drucken", |ui| {
            wd::check(ui, &mut self.f.no_print, "Nicht drucken (am Bildschirm sichtbar, im Ausdruck und PDF weggelassen)");
        });
    }

    fn tab_link(&mut self, ui: &mut Ui) {
        wd::group(ui, "Hyperlink", |ui| {
            wd::row(ui, "Adresse", |ui| {
                wd::text(ui, &mut self.f.link, "https://…");
            });
            if !self.f.link.is_empty() && crate::style::plain_btn(ui, "Adresse entfernen", 28.0).clicked() {
                self.f.link.clear();
            }
        });
        wd::hint(ui, "Ein Klick auf das Objekt öffnet die Adresse.");
    }
}

impl Dialog for FramePropsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let names: Vec<&str> = self.tabs.iter().map(|t| t.name()).collect();
        self.tab = self.tab.min(self.tabs.len() - 1);
        let wr: &Writer = w;
        let ok = !self.name_taken();
        let r = wd::Dlg::new("w-frame-props", self.title).width(dw(ctx, 620.0)).extra(&["Zurücksetzen"]).ok_enabled(ok).enter_ok(false).show(ctx, |ui| {
            wd::tabs(ui, &mut self.tab, &names);
            ui.add_space(sp::XS);
            match self.tabs[self.tab] {
                Tab::Pos => self.tab_pos(ui),
                Tab::Wrap => self.tab_wrap(ui, wr),
                Tab::Crop => self.tab_crop(ui, wr),
                Tab::Image => self.tab_image(ui),
                Tab::Color => self.tab_color(ui, wr),
                Tab::Border => {
                    wd::borders_edit(ui, "w-fp-bd", &mut self.f.borders, false);
                }
                Tab::Fill => self.tab_fill(ui),
                Tab::Cols => self.tab_cols(ui, wr),
                Tab::Extra => self.tab_extra(ui),
                Tab::Link => self.tab_link(ui),
                Tab::Macro => self.tab_macro(ui),
                Tab::Floating => self.tab_floating(ui),
            }
        });
        match r {
            Done::Ok => {
                let mut f = self.f.clone();
                f.name = f.name.trim().to_string();
                f.link = f.link.trim().to_string();
                let floating = matches!(f.kind, FrameKind::Floating { .. });
                match self.id {
                    Some(id) => {
                        w.apply(sh.now, |d| {
                            if let Some(x) = d.frames.get_mut(&id) {
                                *x = f;
                            }
                        });
                        if floating {
                            crate::ui::ownwrite::globaldok::floating_preview(w, sh, id);
                        }
                    }
                    None => {
                        let at = self.at;
                        let id = w.apply(sh.now, |d| frames::insert_frame(d, at, f));
                        if id != 0 {
                            match w.d.frames.get(&id).and_then(|f| f.story()).filter(|s| *s != 0) {
                                Some(s) => {
                                    let p = owndraw_core::ownwrite::nav::story_start(&w.d, s);
                                    w.set_cur(p, false);
                                }
                                None => w.select_frame(id),
                            }
                            if floating {
                                crate::ui::ownwrite::globaldok::floating_preview(w, sh, id);
                            }
                        }
                    }
                }
                false
            }
            Done::Extra(_) => {
                self.f = self.orig.clone();
                self.sync();
                true
            }
            Done::Cancel => false,
            Done::Open => true,
        }
    }
}

/// Abstand eines Punkts von einer Strecke.
fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-9 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (x, y) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    (x * x + y * y).sqrt()
}
