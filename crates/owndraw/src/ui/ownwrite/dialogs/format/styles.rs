//! Dialoge „Vorlage bearbeiten“ und „Neue Vorlage“: Verwalten + alle Karten aus Zeichen und Absatz.

use super::chars::{char_card, char_preview, CHAR_TABS};
use super::lists::{level_custom, level_pick, level_pos, levels_preview, ten};
use super::para::{para_card, para_preview, summary, ParaState, PARA_TABS};
use super::{dw, name_combo, Ed, Names};
use crate::app::Shared;
use crate::style::{c, fs, pal, sp};
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Cmd, Dialog, Writer};
use owndraw_core::ownwrite::style::StyleCat;
use owndraw_core::ownwrite::styleops::{self, StyleKind};
use owndraw_core::ownwrite::{CharFmt, CharProps, ListLevel, ParaFmt, ParaProps, Wrap};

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
        let src = base.as_str();
        match kind {
            StyleKind::Para => {
                if let Some(s) = d.styles.para_style(src) {
                    next = if new { String::new() } else { s.next.clone() };
                    parent = if new { src.to_string() } else { s.parent.clone() };
                    cat = if new { StyleCat::Custom } else { s.cat };
                    user = s.user;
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
                    frame = s.clone();
                    user = s.user;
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
        }
    }

    fn tab_names(&self) -> Vec<&'static str> {
        let mut t = vec!["Verwalten"];
        match self.kind {
            StyleKind::Para => {
                t.extend(CHAR_TABS);
                t.extend(PARA_TABS);
            }
            StyleKind::Char => t.extend(CHAR_TABS),
            StyleKind::List => t.extend(["Position", "Anpassen"]),
            StyleKind::Frame | StyleKind::Table => t.push("Aussehen"),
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
                super::unavailable(ui, "Automatisch aktualisieren");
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

    /// Karte „Aussehen“ der Rahmen- und Tabellenvorlagen.
    fn look(&mut self, ui: &mut egui::Ui) {
        if self.kind == StyleKind::Frame {
            widgets::group(ui, "Rahmen", |ui| {
                widgets::row(ui, "Textumlauf", |ui| widgets::combo(ui, "sd-wrap", &mut self.frame.wrap, &[(Wrap::None, "Kein"), (Wrap::Before, "Davor"), (Wrap::After, "Dahinter"), (Wrap::Parallel, "Parallel"), (Wrap::Optimal, "Dynamisch"), (Wrap::Through, "Durchlauf")]));
                widgets::row(ui, "Füllung", |ui| super::color0(ui, "sd-fbg", &mut self.frame.bg, "Keine"));
                for (i, n) in ["Abstand links", "Abstand rechts", "Abstand oben", "Abstand unten"].iter().enumerate() {
                    widgets::row(ui, n, |ui| widgets::len(ui, &mut self.frame.margin[i], 0.0..=200.0).changed());
                }
            });
            widgets::borders_edit(ui, "sd-fbord", &mut self.frame.borders, false);
        } else {
            let t = &mut self.table;
            widgets::group(ui, "Tabellenkörper", |ui| {
                widgets::row(ui, "Füllung", |ui| super::color0(ui, "sd-tbg", &mut t.body.bg, "Keine"));
                widgets::row(ui, "Schriftfarbe", |ui| super::color0(ui, "sd-tcol", &mut t.body.color, "Automatisch"));
            });
            widgets::group(ui, "Kopfzeile", |ui| {
                widgets::row(ui, "Füllung", |ui| super::color0(ui, "sd-hbg", &mut t.head.bg, "Keine"));
                widgets::row(ui, "Schriftfarbe", |ui| super::color0(ui, "sd-hcol", &mut t.head.color, "Automatisch"));
                widgets::check(ui, &mut t.head.bold, "Fett");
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
        let (levels, frame, table) = (self.levels.clone(), self.frame.clone(), self.table.clone());
        let mut res: Result<(), String> = Ok(());
        w.apply(sh.now, |d| {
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
                    }
                }
                StyleKind::Char => {
                    if let Some(x) = s.chr.iter_mut().find(|x| x.name == name) {
                        if !from_sel || !new {
                            x.parent = parent.clone();
                        }
                        x.c.unset(&ced.unset);
                        x.c.apply(&ced.set);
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
                (StyleKind::Para, t) => para_card(ui, t - 1 - nc, &mut self.ped, &self.names, &mut self.st, reset),
                (StyleKind::List, 1) => {
                    level_pick(ui, &mut self.lvl, &mut self.all, "sd-lvl");
                    level_pos(ui, &mut self.levels, self.lvl, self.all);
                }
                (StyleKind::List, _) => {
                    level_pick(ui, &mut self.lvl, &mut self.all, "sd-lvl2");
                    level_custom(ui, &mut self.levels, self.lvl, self.all, &self.names.chr);
                }
                _ => self.look(ui),
            }
            if !self.err.is_empty() {
                ui.label(egui::RichText::new(&self.err).size(fs::SMALL).color(c(pal().danger)));
            }
            ui.add_space(sp::M);
            match (self.kind, self.tab) {
                (StyleKind::Para | StyleKind::Char, t) if t >= 1 => {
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
