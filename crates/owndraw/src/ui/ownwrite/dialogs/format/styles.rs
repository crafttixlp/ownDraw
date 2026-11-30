//! Dialoge „Vorlage bearbeiten“ und „Neue Vorlage“: Verwalten + alle Karten aus Zeichen und Absatz.

use super::chars::{char_card, char_preview, CHAR_TABS};
use super::lists::{level_custom, level_pick, level_pos, levels_preview, ten};
use super::para::{para_card, para_preview, summary, ParaState, PARA_TABS};
use super::{dw, name_combo, Ed, Names};
use crate::app::Shared;
use crate::style::{c, fs, pal, sp};
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Cmd, Dialog, Writer};
use owndraw_core::ownwrite::style::{SizeMode, CondCtx, StyleCat, StyleCond, FS_ALL, FS_ANCHOR, FS_BG, FS_BORDERS, FS_HALIGN, FS_MARGIN, FS_FILL, FS_POS, FS_SIZE, FS_TRANS, FS_VALIGN, FS_WRAP};
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{Anchor, CharFmt, CharProps, HAlign, ListLevel, ParaFmt, ParaProps, VAlignF, Wrap};

/// Dialog zum Bearbeiten oder Anlegen einer Formatvorlage.
pub struct StyleDlg {
    kind: StyleKind,
    new: bool,
    /// Neue Vorlage aus der Formatierung der Auswahl anlegen.
    from_sel: bool,
    orig: String,
    name: String,
    user: bool,
    parent: String,
    next: String,
    cat: StyleCat,
    ced: Ed<CharProps>,
    ped: Ed<ParaProps>,
    names: Names,
    st: ParaState,
    tab: usize,
    levels: Vec<ListLevel>,
    lvl: usize,
    all: bool,
    frame: owndraw_core::ownwrite::style::FrameStyle,
    table: owndraw_core::ownwrite::style::TableStyle,
    go_page: bool,
    err: String,
    /// „Automatisch aktualisieren“ (Absatz-/Zeichenvorlage).
    auto: bool,
    /// Bedingungen der Absatzvorlage (Karte „Bedingung“).
    conds: Vec<StyleCond>,
    /// Ausgeblendet (Rahmenvorlage).
    hidden: bool,
}

/// Führt `anc` über die Elternkette der Rahmenvorlage `name` ein (Zyklus-Schutz)?
fn frame_descends(w: &Writer, name: &str, anc: &str) -> bool {
    let mut cur = name.to_string();
    for _ in 0..50 {
        if cur == anc {
            return true;
        }
        match w.d.styles.frame_style(&cur) {
            Some(s) if !s.parent.is_empty() => cur = s.parent.clone(),
            _ => return false,
        }
    }
    true
}

/// Führt `anc` über die Elternkette von `name` ein (Zyklus-Schutz für „basiert auf“)?
fn descends(w: &Writer, kind: StyleKind, name: &str, anc: &str) -> bool {
    let mut cur = name.to_string();
    for _ in 0..50 {
        let p = match kind {
            StyleKind::Para => w.d.styles.para_style(&cur).map(|s| s.parent.clone()),
            _ => w.d.styles.char_style(&cur).map(|s| s.parent.clone()),
        };
        match p {
            Some(p) if !p.is_empty() => {
                if p == anc {
                    return true;
                }
                cur = p;
            }
            _ => return false,
        }
    }
    false
}

impl StyleDlg {
    /// Öffnet den Dialog; das Ziel liefert die Seitenleiste (`w.side.styles.target`), sonst die Absatzvorlage an der Schreibmarke.
    pub fn new(w: &mut Writer, new: bool) -> Self {
        let target = w.side.styles.target.take();
        let from_sel = new && target.is_none();
        let (kind, base) = target.unwrap_or_else(|| (StyleKind::Para, w.fmt().pstyle.clone().unwrap_or_else(|| "Standard".into())));
        let d = &w.d;
        let names = Names::of(w);
        let (mut ced, mut ped) = (CharProps::default(), ParaProps::default());
        let (mut parent, mut next, mut cat, mut user) = (String::new(), String::new(), StyleCat::Custom, true);
        let mut levels = Vec::new();
        let (mut frame, mut table) = (Default::default(), Default::default());
        let (mut auto, mut conds, mut hidden) = (false, Vec::new(), false);
        let src = base.as_str();
        match kind {
            StyleKind::Para => {
                if let Some(s) = d.styles.para_style(src) {
                    next = if new { String::new() } else { s.next.clone() };
                    parent = if new { src.to_string() } else { s.parent.clone() };
                    cat = if new { StyleCat::Custom } else { s.cat };
                    user = s.user;
                    if !new {
                        auto = s.auto_update;
                        conds = s.conds.clone();
                    }
                }
                if from_sel {
                    let f = w.fmt();
                    (ced, ped) = (f.ch.clone(), f.pa.clone());
                } else {
                    ced = d.styles.para_style_char(src).to_props();
                    ped = d.styles.para_style_fmt(src).to_props();
                }
            }
            StyleKind::Char => {
                if let Some(s) = d.styles.char_style(src) {
                    parent = if new { src.to_string() } else { s.parent.clone() };
                    user = s.user;
                    auto = !new && s.auto_update;
                }
                ced = if from_sel { w.fmt().ch.clone() } else { d.styles.char_style_props(src) };
            }
            StyleKind::Page => {
                if let Some(s) = d.styles.page_style(src) {
                    next = s.next.clone();
                    user = s.user;
                }
            }
            StyleKind::List => {
                if let Some(s) = d.styles.list_style(src) {
                    user = s.user;
                    levels = s.levels.clone();
                }
            }
            StyleKind::Frame => {
                if let Some(s) = d.styles.frame_style(src) {
                    user = s.user;
                    if new {
                        // „Neu auf dieser Basis“: verknüpft, alle Werte kommen von der Basis
                        frame = d.styles.frame_style_resolved(src).unwrap_or_else(|| s.clone());
                        frame.parent = src.to_string();
                        frame.own = 0;
                        frame.hidden = false;
                    } else {
                        frame = d.styles.frame_style_resolved(src).unwrap_or_else(|| s.clone());
                        frame.parent = s.parent.clone();
                        frame.own = s.own;
                    }
                    hidden = frame.hidden;
                }
            }
            StyleKind::Table => {
                if let Some(s) = d.styles.table_style(src) {
                    table = s.clone();
                    user = s.user;
                }
            }
        }
        let name = if new { d.styles.free_name(&format!("{} neu", base), &|n| styleops::exists(d, kind, n)) } else { base.clone() };
        StyleDlg {
            kind,
            new,
            from_sel,
            orig: base,
            name,
            user: user || new,
            parent,
            next,
            cat,
            ced: Ed::new(ced),
            ped: Ed::new(ped),
            names,
            st: ParaState::default(),
            tab: 0,
            levels: ten(levels),
            lvl: 0,
            all: false,
            frame,
            table,
            go_page: false,
            err: String::new(),
            auto,
            conds,
            hidden,
        }
    }

    fn tab_names(&self) -> Vec<&'static str> {
        let mut t = vec!["Verwalten"];
        match self.kind {
            StyleKind::Para => {
                t.extend(CHAR_TABS);
                t.extend(PARA_TABS);
                t.push("Bedingung");
            }
            StyleKind::Char => t.extend(CHAR_TABS),
            StyleKind::List => t.extend(["Position", "Anpassen"]),
            StyleKind::Frame => t.extend(["Aussehen", "Fläche", "Größe"]),
            StyleKind::Table => t.push("Aussehen"),
            StyleKind::Page => {}
        }
        t
    }

    /// Karte „Verwalten“.
    fn manage(&mut self, ui: &mut egui::Ui, w: &Writer) {
        widgets::group(ui, "Verwalten", |ui| {
            ui.add_enabled_ui(self.user, |ui| {
                widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.name, "Name der Vorlage").changed());
            });
            if !self.user {
                widgets::hint(ui, "Mitgelieferte Vorlagen lassen sich nicht umbenennen.");
            }
            if self.new {
                widgets::check(ui, &mut self.from_sel, "Formatierung der Auswahl übernehmen");
            }
            match self.kind {
                StyleKind::Para | StyleKind::Char => {
                    let ex: Vec<String> = if self.kind == StyleKind::Para { self.names.para.clone() } else { self.names.chr.clone() };
                    let ex: Vec<String> = ex.into_iter().filter(|n| *n != self.orig && !(!self.new && descends(w, self.kind, n, &self.orig))).collect();
                    widgets::row(ui, "Basiert auf", |ui| name_combo(ui, "sd-parent", &mut self.parent, &ex, "Keine (Grundwerte)"));
                    if self.kind == StyleKind::Para {
                        widgets::row(ui, "Folgevorlage", |ui| name_combo(ui, "sd-next", &mut self.next, &self.names.para, "Dieselbe Vorlage"));
                        let cats = [(StyleCat::Text, "Textvorlagen"), (StyleCat::Chapter, "Kapitelvorlagen"), (StyleCat::List, "Listenvorlagen"), (StyleCat::Index, "Verzeichnisvorlagen"), (StyleCat::Special, "Sondervorlagen"), (StyleCat::Html, "HTML-Vorlagen"), (StyleCat::Custom, "Benutzervorlagen")];
                        widgets::row(ui, "Kategorie", |ui| widgets::combo(ui, "sd-cat", &mut self.cat, &cats));
                    }
                }
                StyleKind::Page => {
                    widgets::row(ui, "Folgevorlage", |ui| name_combo(ui, "sd-next", &mut self.next, &self.names.page, "Dieselbe Vorlage"));
                }
                _ => {}
            }
        });
        if matches!(self.kind, StyleKind::Para | StyleKind::Char) {
            let mut cp = self.ced.cur.clone();
            cp.apply(&self.ced.set);
            let (mut cf, mut pf) = (CharFmt::default(), ParaFmt::default());
            cf.apply(&cp);
            let mut pp = self.ped.cur.clone();
            pp.apply(&self.ped.set);
            pf.apply(&pp);
            widgets::group(ui, "Enthält", |ui| {
                widgets::hint(ui, &if self.kind == StyleKind::Para { summary(&cf, &pf) } else { format!("{}, {} pt{}{}", cf.font, cf.size, if cf.bold { ", fett" } else { "" }, if cf.italic { ", kursiv" } else { "" }) });
                widgets::check(ui, &mut self.auto, "Automatisch aktualisieren");
                widgets::hint(ui, "Formatierst du Text oder Absätze mit dieser Vorlage direkt, wird die Formatierung in die Vorlage übernommen.");
            });
        }
        if self.kind == StyleKind::Page {
            widgets::group(ui, "Seite", |ui| {
                if crate::style::outline_btn(ui, "Seiteneigenschaften …", 32.0).clicked() {
                    self.go_page = true;
                }
                widgets::hint(ui, "Ränder, Papier, Kopf- und Fußzeile ändern.");
            });
        }
    }

    /// Karte „Bedingung“ der Absatzvorlage: in einem Zusammenhang gilt statt dieser Vorlage eine andere.
    fn cond_card(&mut self, ui: &mut egui::Ui) {
        widgets::group(ui, "Bedingung", |ui| {
            widgets::hint(ui, "Steht ein Absatz mit dieser Vorlage in einem der Zusammenhänge, wird er mit der genannten Vorlage gesetzt. Die erste passende Zeile gilt.");
            let mut del = None;
            for (i, cnd) in self.conds.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let items: Vec<(CondCtx, &str)> = CondCtx::ALL.iter().map(|x| (*x, x.label())).collect();
                    widgets::combo(ui, &format!("sd-cctx{i}"), &mut cnd.ctx, &items);
                    if cnd.ctx == CondCtx::Outline {
                        let mut l = cnd.level.clamp(1, 10) as i32;
                        if widgets::int(ui, &mut l, 1..=10).changed() {
                            cnd.level = l as u8;
                        }
                    }
                    ui.label("gilt");
                    name_combo(ui, &format!("sd-cst{i}"), &mut cnd.style, &self.names.para, "Vorlage wählen");
                    if crate::style::outline_btn(ui, "Entfernen", 28.0).clicked() {
                        del = Some(i);
                    }
                });
            }
            if let Some(i) = del {
                self.conds.remove(i);
            }
            if crate::style::outline_btn(ui, "Bedingung hinzufügen", 28.0).clicked() {
                self.conds.push(StyleCond::default());
            }
        });
    }

    /// Wert der Basisvorlage zeigen, wenn die Vorlage den Wert nicht selbst festlegt; Rückgabe: ob die Vorlage verknüpft ist.
    fn frame_inherit(&mut self, w: &Writer, bit: u16) -> bool {
        let linked = !self.frame.parent.is_empty();
        if linked && self.frame.own & bit == 0 {
            if let Some(b) = w.d.styles.frame_style_resolved(&self.frame.parent) {
                let f = &mut self.frame;
                match bit {
                    FS_BG => {
                        f.bg = b.bg;
                        f.fill = b.fill.clone();
                        f.transparency = b.transparency;
                    }
                    _ => (f.w_mode, f.w, f.h_mode, f.h) = (b.w_mode, b.w, b.h_mode, b.h),
                }
            }
        }
        linked
    }

    fn frame_own_box(&mut self, ui: &mut egui::Ui, linked: bool, bit: u16) {
        if linked {
            let mut on = self.frame.own & bit != 0;
            if widgets::check(ui, &mut on, "Eigener Wert") {
                if on {
                    self.frame.own |= bit;
                } else {
                    self.frame.own &= !bit;
                }
            }
        }
    }

    /// Karte „Fläche“ der Rahmenvorlagen: Füllung (einfarbig, Verlauf, Bild, Muster, Schraffur) und Transparenz.
    fn frame_fill(&mut self, ui: &mut egui::Ui, w: &Writer) {
        let linked = self.frame_inherit(w, FS_BG);
        widgets::group(ui, "Fläche", |ui| {
            self.frame_own_box(ui, linked, FS_BG);
            // Füllung und Transparenz gehören zusammen: ein gemeinsamer Haken
            if self.frame.own & FS_BG != 0 {
                self.frame.own |= FS_FILL | FS_TRANS;
            } else {
                self.frame.own &= !(FS_FILL | FS_TRANS);
            }
            let on = !linked || self.frame.own & FS_BG != 0;
            ui.add_enabled_ui(on, |ui| {
                let f = &mut self.frame;
                widgets::fill_field(ui, "sd-ffill", &mut f.bg, &mut f.fill);
                widgets::row(ui, "Transparenz", |ui| {
                    let mut t = f.transparency as f32;
                    if widgets::num(ui, &mut t, 0.0..=100.0, 1.0, 0, " %").changed() {
                        f.transparency = t.round().clamp(0.0, 100.0) as u8;
                    }
                });
            });
        });
    }

    /// Karte „Größe“ der Rahmenvorlagen: Breite und Höhe absolut, relativ zum Textbereich oder (Höhe) automatisch.
    fn frame_size(&mut self, ui: &mut egui::Ui, w: &Writer) {
        let linked = self.frame_inherit(w, FS_SIZE);
        widgets::group(ui, "Größe", |ui| {
            self.frame_own_box(ui, linked, FS_SIZE);
            let on = !linked || self.frame.own & FS_SIZE != 0;
            ui.add_enabled_ui(on, |ui| {
                let f = &mut self.frame;
                let modes = [(SizeMode::Keep, "Unverändert"), (SizeMode::Abs, "Absolut"), (SizeMode::Rel, "Relativ")];
                widgets::row(ui, "Breite", |ui| widgets::combo(ui, "sd-fwm", &mut f.w_mode, &modes));
                if matches!(f.w_mode, SizeMode::Abs | SizeMode::Rel) {
                    let rel = f.w_mode == SizeMode::Rel;
                    widgets::row(ui, if rel { "Breite in % des Textbereichs" } else { "Breite" }, |ui| if rel { widgets::num(ui, &mut f.w, 1.0..=1000.0, 1.0, 0, " %").changed() } else { widgets::len(ui, &mut f.w, 1.0..=5000.0).changed() });
                }
                let hmodes = [(SizeMode::Keep, "Unverändert"), (SizeMode::Abs, "Absolut"), (SizeMode::Rel, "Relativ"), (SizeMode::Auto, "Automatisch (nach Inhalt)")];
                widgets::row(ui, "Höhe", |ui| widgets::combo(ui, "sd-fhm", &mut f.h_mode, &hmodes));
                if matches!(f.h_mode, SizeMode::Abs | SizeMode::Rel) {
                    let rel = f.h_mode == SizeMode::Rel;
                    widgets::row(ui, if rel { "Höhe in % des Textbereichs" } else { "Höhe" }, |ui| if rel { widgets::num(ui, &mut f.h, 1.0..=1000.0, 1.0, 0, " %").changed() } else { widgets::len(ui, &mut f.h, 1.0..=5000.0).changed() });
                }
            });
            widgets::hint(ui, "Die Größe gilt beim Anwenden der Vorlage auf einen Rahmen. „Unverändert“ lässt die Größe des Rahmens, wie sie ist.");
        });
    }

    /// Karte „Aussehen“ der Rahmen- und Tabellenvorlagen.
    fn look(&mut self, ui: &mut egui::Ui, w: &Writer) {
        if self.kind == StyleKind::Frame {
            // verknüpfte Vorlagen: Haken „eigener Wert“ je Zeile, sonst kommt der Wert von der Basis
            let others: Vec<String> = styleops::names(&w.d, StyleKind::Frame).into_iter().filter(|n| *n != self.orig && !frame_descends(w, n, &self.orig)).collect();
            widgets::group(ui, "Verknüpfung", |ui| {
                widgets::row(ui, "Basiert auf", |ui| {
                    let before = self.frame.parent.clone();
                    name_combo(ui, "sd-fparent", &mut self.frame.parent, &others, "Keine (eigenständig)");
                    if self.frame.parent != before {
                        self.frame.own = if self.frame.parent.is_empty() { 0 } else { FS_ALL };
                    }
                });
                if !self.frame.parent.is_empty() {
                    widgets::hint(ui, "Mit Haken legt diese Vorlage den Wert selbst fest, ohne Haken gilt der Wert der Basis.");
                }
                widgets::check(ui, &mut self.hidden, "In der Liste ausblenden");
            });
            let linked = !self.frame.parent.is_empty();
            let base = if linked { w.d.styles.frame_style_resolved(&self.frame.parent) } else { None };
            // Bei geerbten Werten zeigt die Zeile den Wert der Basis (nicht änderbar).
            if let Some(b) = &base {
                let o = self.frame.own;
                let f = &mut self.frame;
                if o & FS_ANCHOR == 0 {
                    f.anchor = b.anchor;
                }
                if o & FS_WRAP == 0 {
                    f.wrap = b.wrap;
                }
                if o & FS_HALIGN == 0 {
                    f.halign = b.halign;
                }
                if o & FS_VALIGN == 0 {
                    f.valign = b.valign;
                }
                if o & FS_POS == 0 {
                    f.x = b.x;
                    f.y = b.y;
                }
                if o & FS_MARGIN == 0 {
                    f.margin = b.margin;
                }
                if o & FS_BORDERS == 0 {
                    f.borders = b.borders;
                }
                if o & FS_BG == 0 {
                    f.bg = b.bg;
                }
                if o & FS_FILL == 0 {
                    f.fill = b.fill.clone();
                }
                if o & FS_TRANS == 0 {
                    f.transparency = b.transparency;
                }
                if o & FS_SIZE == 0 {
                    (f.w_mode, f.w, f.h_mode, f.h) = (b.w_mode, b.w, b.h_mode, b.h);
                }
            }
            let own_box = |ui: &mut egui::Ui, own: &mut u16, bit: u16| {
                if linked {
                    let mut on = *own & bit != 0;
                    if widgets::check(ui, &mut on, "Eigener Wert") {
                        if on {
                            *own |= bit;
                        } else {
                            *own &= !bit;
                        }
                    }
                }
            };
            let own = self.frame.own;
            let enabled = |bit: u16| !linked || own & bit != 0;
            let mut own_edit = own;
            widgets::group(ui, "Verankerung und Lage", |ui| {
                own_box(ui, &mut own_edit, FS_ANCHOR);
                ui.add_enabled_ui(enabled(FS_ANCHOR), |ui| {
                    widgets::row(ui, "Verankerung", |ui| {
                        widgets::combo(ui, "sd-fanchor", &mut self.frame.anchor, &[(Anchor::AsChar, "Als Zeichen"), (Anchor::Char, "Am Zeichen"), (Anchor::Para, "Am Absatz"), (Anchor::Frame, "Am Rahmen"), (Anchor::Page, "An der Seite")]);
                    });
                });
                own_box(ui, &mut own_edit, FS_HALIGN);
                ui.add_enabled_ui(enabled(FS_HALIGN), |ui| {
                    widgets::row(ui, "Waagerecht", |ui| {
                        widgets::seg(ui, &mut self.frame.halign, &[(HAlign::Left, "Links"), (HAlign::Center, "Mitte"), (HAlign::Right, "Rechts"), (HAlign::From, "Von links")]);
                    });
                });
                own_box(ui, &mut own_edit, FS_VALIGN);
                ui.add_enabled_ui(enabled(FS_VALIGN), |ui| {
                    widgets::row(ui, "Senkrecht", |ui| {
                        widgets::seg(ui, &mut self.frame.valign, &[(VAlignF::Top, "Oben"), (VAlignF::Center, "Mitte"), (VAlignF::Bottom, "Unten"), (VAlignF::From, "Von oben")]);
                    });
                });
                own_box(ui, &mut own_edit, FS_POS);
                ui.add_enabled_ui(enabled(FS_POS), |ui| {
                    widgets::row(ui, "Abstand von links", |ui| widgets::len(ui, &mut self.frame.x, -5000.0..=5000.0).changed());
                    widgets::row(ui, "Abstand von oben", |ui| widgets::len(ui, &mut self.frame.y, -5000.0..=5000.0).changed());
                });
            });
            widgets::group(ui, "Rahmen", |ui| {
                own_box(ui, &mut own_edit, FS_WRAP);
                ui.add_enabled_ui(enabled(FS_WRAP), |ui| {
                    widgets::row(ui, "Textumlauf", |ui| widgets::combo(ui, "sd-wrap", &mut self.frame.wrap, &[(Wrap::None, "Kein"), (Wrap::Before, "Davor"), (Wrap::After, "Dahinter"), (Wrap::Parallel, "Parallel"), (Wrap::Optimal, "Dynamisch"), (Wrap::Through, "Durchlauf")]));
                });
                own_box(ui, &mut own_edit, FS_MARGIN);
                ui.add_enabled_ui(enabled(FS_MARGIN), |ui| {
                    for (i, n) in ["Abstand links", "Abstand rechts", "Abstand oben", "Abstand unten"].iter().enumerate() {
                        widgets::row(ui, n, |ui| widgets::len(ui, &mut self.frame.margin[i], 0.0..=200.0).changed());
                    }
                });
            });
            own_box(ui, &mut own_edit, FS_BORDERS);
            ui.add_enabled_ui(enabled(FS_BORDERS), |ui| {
                widgets::borders_edit(ui, "sd-fbord", &mut self.frame.borders, false);
            });
            self.frame.own = own_edit;
        } else {
            let t = &mut self.table;
            widgets::group(ui, "Tabellenkörper", |ui| {
                widgets::row(ui, "Füllung", |ui| super::color0(ui, "sd-tbg", &mut t.body.bg, "Keine"));
                widgets::row(ui, "Schriftfarbe", |ui| super::color0(ui, "sd-tcol", &mut t.body.color, "Automatisch"));
                widgets::row(ui, "Schriftart", |ui| widgets::font_combo(ui, "sd-tfont", &mut t.body.font, 200.0));
                widgets::row(ui, "Schriftgröße", |ui| {
                    widgets::num(ui, &mut t.body.size, 0.0..=96.0, 0.5, 1, " pt");
                    ui.label(egui::RichText::new("0 = wie der Text").size(crate::style::fs::SMALL).color(crate::style::c(crate::style::pal().dim)));
                });
                widgets::check(ui, &mut t.body.italic, "Kursiv");
            });
            widgets::group(ui, "Kopfzeile", |ui| {
                widgets::row(ui, "Füllung", |ui| super::color0(ui, "sd-hbg", &mut t.head.bg, "Keine"));
                widgets::row(ui, "Schriftfarbe", |ui| super::color0(ui, "sd-hcol", &mut t.head.color, "Automatisch"));
                widgets::row(ui, "Schriftart", |ui| widgets::font_combo(ui, "sd-hfont", &mut t.head.font, 200.0));
                widgets::row(ui, "Schriftgröße", |ui| widgets::num(ui, &mut t.head.size, 0.0..=96.0, 0.5, 1, " pt"));
                widgets::check(ui, &mut t.head.bold, "Fett");
                widgets::check(ui, &mut t.head.italic, "Kursiv");
            });
        }
    }

    /// Schreibt alles ins Dokument; liefert eine Fehlermeldung.
    fn write(&mut self, w: &mut Writer, sh: &mut Shared) -> Result<(), String> {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            return Err("Der Name fehlt.".into());
        }
        if (self.new || name != self.orig) && styleops::exists(&w.d, self.kind, &name) {
            return Err("Der Name ist schon vergeben.".into());
        }
        let (kind, new, from_sel, orig, pos) = (self.kind, self.new, self.from_sel, self.orig.clone(), w.cur);
        let ced = self.ced.clone();
        let mut ped = self.ped.clone();
        if let Some(t) = &mut ped.set.tabs {
            t.sort_by(|a, b| a.pos.total_cmp(&b.pos));
        }
        let (parent, next, cat) = (self.parent.clone(), self.next.clone(), self.cat);
        let (levels, mut frame, table) = (self.levels.clone(), self.frame.clone(), self.table.clone());
        frame.hidden = self.hidden;
        if frame.parent == name {
            frame.parent.clear();
        }
        let (auto, conds) = (self.auto, self.conds.iter().filter(|c| !c.style.is_empty()).cloned().collect::<Vec<_>>());
        let mut res: Result<(), String> = Ok(());
        w.apply(sh.now, |d| {
            let snap = owndraw_core::ownwrite::frames::style_snapshot(d);
            if new {
                let r = if from_sel && kind != StyleKind::Page { styleops::new_from_selection(d, kind, &name, pos) } else { styleops::new_style(d, kind, &name, &parent) };
                if let Err(e) = r {
                    res = Err(e);
                    return;
                }
            } else if name != orig {
                if let Err(e) = styleops::rename(d, kind, &orig, &name) {
                    res = Err(e);
                    return;
                }
            }
            let s = &mut d.styles;
            match kind {
                StyleKind::Para => {
                    if let Some(x) = s.para.iter_mut().find(|x| x.name == name) {
                        if !from_sel || !new {
                            x.parent = parent.clone();
                        }
                        x.next = next.clone();
                        x.cat = cat;
                        x.c.unset(&ced.unset);
                        x.c.apply(&ced.set);
                        x.p.unset(&ped.unset);
                        x.p.apply(&ped.set);
                        x.auto_update = auto;
                        x.conds = conds.clone();
                    }
                }
                StyleKind::Char => {
                    if let Some(x) = s.chr.iter_mut().find(|x| x.name == name) {
                        if !from_sel || !new {
                            x.parent = parent.clone();
                        }
                        x.c.unset(&ced.unset);
                        x.c.apply(&ced.set);
                        x.auto_update = auto;
                    }
                }
                StyleKind::Page => {
                    if let Some(x) = s.page.iter_mut().find(|x| x.name == name) {
                        x.next = next.clone();
                    }
                }
                StyleKind::List => {
                    if let Some(x) = s.list.iter_mut().find(|x| x.name == name) {
                        x.levels = levels.clone();
                    }
                }
                StyleKind::Frame => {
                    if let Some(x) = s.frame.iter_mut().find(|x| x.name == name) {
                        let user = x.user;
                        *x = frame.clone();
                        x.name = name.clone();
                        x.user = user;
                    }
                }
                StyleKind::Table => {
                    if let Some(x) = s.table.iter_mut().find(|x| x.name == name) {
                        let user = x.user;
                        *x = table.clone();
                        x.name = name.clone();
                        x.user = user;
                    }
                }
            }
            if kind == StyleKind::Frame {
                owndraw_core::ownwrite::frames::propagate_styles(d, &snap);
            }
        });
        res
    }
}

impl Dialog for StyleDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let title = format!("{} {}", if self.new { "Neue" } else { "Bearbeiten:" }, if self.new { match self.kind { StyleKind::Para => "Absatzvorlage", StyleKind::Char => "Zeichenvorlage", StyleKind::Page => "Seitenvorlage", StyleKind::List => "Listenvorlage", StyleKind::Frame => "Rahmenvorlage", StyleKind::Table => "Tabellenvorlage" } } else { self.orig.as_str() });
        let tabs = self.tab_names();
        let r = widgets::Dlg::new("w-style", &title).width(dw(ctx, 640.0)).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &tabs);
            self.tab = self.tab.min(tabs.len() - 1);
            let reset = "Auf Elternvorlage zurücksetzen";
            let nc = CHAR_TABS.len();
            match (self.kind, self.tab) {
                (_, 0) => self.manage(ui, w),
                (StyleKind::Para | StyleKind::Char, t) if t <= nc => char_card(ui, t - 1, &mut self.ced, reset),
                (StyleKind::Para, t) if t == tabs.len() - 1 => self.cond_card(ui),
                (StyleKind::Para, t) => para_card(ui, t - 1 - nc, &mut self.ped, &self.names, &mut self.st, reset),
                (StyleKind::List, 1) => {
                    level_pick(ui, &mut self.lvl, &mut self.all, "sd-lvl");
                    level_pos(ui, &mut self.levels, self.lvl, self.all);
                }
                (StyleKind::List, _) => {
                    level_pick(ui, &mut self.lvl, &mut self.all, "sd-lvl2");
                    level_custom(ui, &mut self.levels, self.lvl, self.all, &self.names.chr);
                }
                (StyleKind::Frame, 2) => self.frame_fill(ui, w),
                (StyleKind::Frame, 3) => self.frame_size(ui, w),
                _ => self.look(ui, w),
            }
            if !self.err.is_empty() {
                ui.label(egui::RichText::new(&self.err).size(fs::SMALL).color(c(pal().danger)));
            }
            ui.add_space(sp::M);
            match (self.kind, self.tab) {
                (StyleKind::Para | StyleKind::Char, t) if t >= 1 && !(self.kind == StyleKind::Para && t == tabs.len() - 1) => {
                    ui.label(egui::RichText::new("Vorschau").size(fs::SMALL).color(c(pal().dim)));
                    if self.kind == StyleKind::Para && t > nc {
                        let mut p = self.ped.cur.clone();
                        p.apply(&self.ped.set);
                        para_preview(ui, &p);
                    } else {
                        let mut p = self.ced.cur.clone();
                        p.apply(&self.ced.set);
                        char_preview(ui, &p);
                    }
                }
                (StyleKind::List, t) if t >= 1 => levels_preview(ui, &self.levels, self.lvl),
                _ => {}
            }
        });
        if self.go_page {
            w.side.styles.target = Some((StyleKind::Page, self.orig.clone()));
            w.run(Cmd::PageDialog, sh, ctx);
            return false;
        }
        match r {
            Done::Ok => match self.write(w, sh) {
                Ok(()) => false,
                Err(e) => {
                    self.err = e;
                    true
                }
            },
            Done::Cancel => false,
            Done::Extra(_) => {
                self.ced.reset();
                self.ped.reset();
                true
            }
            Done::Open => true,
        }
    }
}
