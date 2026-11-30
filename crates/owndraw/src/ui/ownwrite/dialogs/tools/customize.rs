//! Extras ▸ Anpassen: Symbolleisten (Knöpfe, Reihenfolge, Trenner, eigene Leisten, Andocken, Sperren), Menüs,
//! Kontextmenüs, Ereignisse (Befehlsfolge beim Öffnen, Speichern, Drucken) und Makros. Alles wird sofort wirksam und in
//! den Einstellungen gespeichert. Dazu die kleinen Dialoge zum Speichern und Abspielen von Makros und die Rückfrage
//! vor dem Speichern mit Änderungen.

use super::*;
use crate::ui::ownwrite::cmd::Icon;
use crate::ui::ownwrite::custom::{self, Dock, Event, SubCfg, MACRO_PREFIX};
use crate::ui::ownwrite::menubar;
use crate::ui::ownwrite::toolbar;
use std::collections::HashMap;

const PAGES: [&str; 5] = ["Symbolleisten", "Menüs", "Kontextmenüs", "Ereignisse", "Makros"];
/// Karte „Makros“.
pub const PAGE_MACROS: usize = 4;

pub struct CustomizeDlg {
    bars: Vec<(&'static str, &'static str, Vec<(String, String)>)>,
    page: usize,
    sel: usize,
    item: usize,
    filter: String,
    add_sel: usize,
    new_name: String,
    menu: usize,
    /// Eingabepuffer der Beschriftungen (Befehlsname → Text).
    names: HashMap<String, String>,
    sub_add: String,
    ev: usize,
    ev_item: usize,
    ev_filter: String,
    mac: usize,
    mac_item: usize,
    mac_name: String,
}

impl Default for CustomizeDlg {
    fn default() -> Self {
        CustomizeDlg { bars: toolbar::bar_list(), page: 0, sel: 0, item: 0, filter: String::new(), add_sel: 0, new_name: String::new(), menu: 0, names: HashMap::new(), sub_add: String::new(), ev: 0, ev_item: 0, ev_filter: String::new(), mac: 0, mac_item: 0, mac_name: String::new() }
    }
}

impl CustomizeDlg {
    /// Mit dieser Karte öffnen.
    pub fn at(mut self, page: usize) -> Self {
        self.page = page.min(PAGES.len() - 1);
        self
    }
}

/// Befehle, die zu einem Filtertext passen (Beschriftung, Name, Suchwörter), höchstens `max`.
fn matching(filter: &str, keys: &[String], max: usize) -> Vec<String> {
    let f = filter.trim().to_lowercase();
    keys.iter().filter(|k| f.is_empty() || toolbar::key_label(k).to_lowercase().contains(&f) || k.to_lowercase().contains(&f)).take(max).cloned().collect()
}

/// Auswahlliste mit Filterfeld: liefert den gewählten Schlüssel, wenn „Hinzufügen“ gedrückt wurde.
fn picker(ui: &mut egui::Ui, id: &str, filter: &mut String, sel: &mut usize, keys: &[String]) -> Option<String> {
    widgets::text(ui, filter, "Befehl suchen …");
    let hits = matching(filter, keys, 60);
    let labels: Vec<String> = hits.iter().map(|k| toolbar::key_label(k)).collect();
    *sel = (*sel).min(hits.len().saturating_sub(1));
    widgets::list_box(ui, id, &labels, sel, 110.0);
    let mut out = None;
    if style::outline_btn(ui, "Hinzufügen", 28.0).clicked() {
        out = hits.get(*sel).cloned();
    }
    out
}

/// Zeile mit Knöpfen „hoch“, „runter“, „entfernen“ für eine Liste. Liefert die Aktion.
fn list_buttons(ui: &mut egui::Ui, sel: usize, len: usize, remove_label: &str) -> Option<char> {
    let mut act = None;
    ui.horizontal(|ui| {
        if ui.add_enabled(sel > 0 && sel < len, egui::Button::new("Hoch")).clicked() {
            act = Some('u');
        }
        if ui.add_enabled(sel + 1 < len, egui::Button::new("Runter")).clicked() {
            act = Some('d');
        }
        if ui.add_enabled(sel < len, egui::Button::new(remove_label)).clicked() {
            act = Some('x');
        }
    });
    act
}

impl Dialog for CustomizeDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut changed = false;
        let done = widgets::Dlg::new("w-customize", "Anpassen").width(help_width(ctx, 640.0)).ok("").cancel("Schließen").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (i, n) in PAGES.iter().enumerate() {
                    if style::chip(ui, n, self.page == i, 28.0).clicked() {
                        self.page = i;
                    }
                }
            });
            ui.add_space(sp::XS);
            changed = match self.page {
                0 => self.bars_page(ui, w),
                1 => self.menus_page(ui, w, false),
                2 => self.menus_page(ui, w, true),
                3 => self.events_page(ui, w),
                _ => self.macros_page(ui, w, sh),
            };
        });
        if changed {
            w.opts.save(sh);
            w.relayout();
        }
        !matches!(done, widgets::Done::Cancel | widgets::Done::Ok)
    }
}

impl CustomizeDlg {
    // ---------------------------------------------------------------- Leisten

    fn bars_page(&mut self, ui: &mut egui::Ui, w: &mut Writer) -> bool {
        let mut ch = false;
        // Liste: eingebaute und eigene Leisten
        let mut all: Vec<(String, String)> = self.bars.iter().filter(|b| b.0 != "ribbon").map(|b| (b.0.to_string(), b.1.to_string())).collect();
        all.extend(w.opts.custom.own().map(|b| (b.id.clone(), b.name.clone())));
        self.sel = self.sel.min(all.len().saturating_sub(1));
        let names: Vec<String> = all.iter().map(|b| b.1.clone()).collect();
        let mut cur = names.get(self.sel).cloned().unwrap_or_default();
        widgets::row(ui, "Leiste", |ui| widgets::combo_str(ui, "w-customize-bar", &mut cur, &names, 260.0));
        let new_sel = names.iter().position(|n| *n == cur).unwrap_or(0);
        if new_sel != self.sel {
            self.sel = new_sel;
            self.item = 0;
        }
        let Some((id, title)) = all.get(self.sel).cloned() else { return false };
        let own = id.starts_with("own:");
        // Anzeigen, Andocken
        ui.horizontal_wrapped(|ui| {
            if let Some(b) = toolbar::bar_of(&id) {
                let mut on = w.view.bars[b as usize];
                if widgets::check(ui, &mut on, "Leiste anzeigen") {
                    w.view.bars[b as usize] = on;
                }
            } else if own {
                let mut on = w.opts.custom.cfg(&id).is_some_and(|c| c.on);
                if widgets::check(ui, &mut on, "Leiste anzeigen") {
                    w.opts.custom.cfg_mut(&id).on = on;
                    ch = true;
                }
            }
        });
        let mut dock = w.opts.custom.dock_of(&id);
        widgets::row(ui, "Andocken", |ui| widgets::combo(ui, "w-customize-dock", &mut dock, &Dock::ALL));
        if dock != w.opts.custom.dock_of(&id) {
            w.opts.custom.cfg_mut(&id).dock = dock;
            ch = true;
        }
        if widgets::check(ui, &mut w.opts.custom.locked, "Leisten sperren (nicht verschieben oder andocken)") {
            ch = true;
        }
        // Eigene Leisten
        widgets::group(ui, "Eigene Leisten", |ui| {
            ui.horizontal(|ui| {
                widgets::text(ui, &mut self.new_name, "Name der neuen Leiste");
                if style::outline_btn(ui, "Neue Leiste", 28.0).clicked() {
                    let nid = w.opts.custom.new_bar(&self.new_name);
                    self.new_name.clear();
                    let n_builtin = self.bars.iter().filter(|b| b.0 != "ribbon").count();
                    self.sel = n_builtin + w.opts.custom.own().position(|b| b.id == nid).unwrap_or(0);
                    self.item = 0;
                    ch = true;
                }
            });
            if own {
                let mut name = title.clone();
                ui.horizontal(|ui| {
                    if widgets::text(ui, &mut name, "Name").changed() {
                        w.opts.custom.cfg_mut(&id).name = name.clone();
                        ch = true;
                    }
                    if style::outline_btn(ui, "Leiste löschen", 28.0).clicked() {
                        w.opts.custom.delete_bar(&id);
                        self.sel = 0;
                        ch = true;
                    }
                });
            } else {
                widgets::hint(ui, "Eine eigene Leiste beginnt leer; füge unten Knöpfe hinzu.");
            }
        });
        if ch && !w.opts.custom.bars.iter().any(|b| b.id == id) && own {
            return true;
        }
        // Knöpfe der Leiste
        let default = toolbar::default_keys(&id);
        let mut keys: Vec<String> = match w.opts.custom.cfg(&id) {
            Some(c) if !c.items.is_empty() || own => c.items.clone(),
            _ => default.clone(),
        };
        let mut edit = false;
        widgets::group(ui, "Knöpfe in dieser Leiste", |ui| {
            let hidden_mark = |k: &str| !own && w.opts.hidden(&id, k);
            let labels: Vec<String> = keys.iter().map(|k| format!("{}{}", toolbar::key_label(k), if hidden_mark(k) { "  (ausgeblendet)" } else { "" })).collect();
            self.item = self.item.min(labels.len().saturating_sub(1));
            if labels.is_empty() {
                widgets::hint(ui, "Die Leiste hat noch keine Knöpfe.");
            } else {
                widgets::list_box(ui, "w-customize-items", &labels, &mut self.item, 170.0);
            }
            let sel = self.item;
            let len = keys.len();
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(sel > 0 && sel < len, egui::Button::new("Hoch")).clicked() {
                    custom::move_item(&mut keys, sel, sel - 1);
                    self.item = sel - 1;
                    edit = true;
                }
                if ui.add_enabled(sel + 1 < len, egui::Button::new("Runter")).clicked() {
                    custom::move_item(&mut keys, sel, sel + 1);
                    self.item = sel + 1;
                    edit = true;
                }
                if ui.add_enabled(sel < len, egui::Button::new("Entfernen")).clicked() {
                    keys.remove(sel);
                    edit = true;
                }
                if ui.button("Trenner einfügen").clicked() {
                    custom::insert_item(&mut keys, if len == 0 { None } else { Some(sel) }, "|");
                    edit = true;
                }
                if let Some(k) = keys.get(sel).filter(|k| !own && k.as_str() != "|") {
                    let hid = w.opts.hidden(&id, k);
                    if ui.button(if hid { "Einblenden" } else { "Ausblenden" }).clicked() {
                        let k = k.clone();
                        w.opts.set_hidden(&id, &k, !hid);
                        ch = true;
                    }
                }
            });
            // Symbolbild des gewählten Knopfes
            if let Some(k) = keys.get(sel).filter(|k| matches!(toolbar::resolve_key(k), Some(toolbar::It::C(_) | toolbar::It::I(..)))).cloned() {
                ui.add_space(sp::XS);
                ui.label(egui::RichText::new(format!("Symbolbild von „{}“", toolbar::key_label(&k))).size(fs::SMALL).color(c(pal().dim)));
                let cur = w.opts.custom.cfg(&id).and_then(|b| b.icon_of(&k));
                let mut pick: Option<Option<Icon>> = None;
                if ui.add_enabled(cur.is_some(), egui::Button::new("Standardsymbol")).clicked() {
                    pick = Some(None);
                }
                egui::ScrollArea::vertical().id_salt("w-customize-icons").max_height(110.0).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for i in custom::all_icons() {
                            if widgets::icon_btn(ui, i, &custom::icon_name(i), cur == Some(i), true).clicked() {
                                pick = Some(Some(i));
                            }
                        }
                    });
                });
                if let Some(p) = pick {
                    w.opts.custom.cfg_mut(&id).set_icon(&k, p);
                    ch = true;
                }
            }
            ui.add_space(sp::XS);
            ui.label(egui::RichText::new("Knopf hinzufügen").size(fs::SMALL).color(c(pal().dim)));
            let addable = toolbar::addable_keys();
            if let Some(k) = picker(ui, "w-customize-add", &mut self.filter, &mut self.add_sel, &addable) {
                custom::insert_item(&mut keys, if len == 0 { None } else { Some(sel) }, &k);
                self.item = if len == 0 { 0 } else { sel + 1 };
                edit = true;
            }
        });
        if edit {
            custom::tidy_seps(&mut keys);
            // gleich der Vorgabe: Anpassung entfällt
            let c = w.opts.custom.cfg_mut(&id);
            c.items = if !own && keys == default { Vec::new() } else { keys };
            ch = true;
        }
        ui.horizontal(|ui| {
            if style::outline_btn(ui, "Diese Leiste zurücksetzen", 28.0).clicked() {
                if own {
                    let c = w.opts.custom.cfg_mut(&id);
                    c.items.clear();
                    c.icons.clear();
                } else {
                    let c = w.opts.custom.cfg_mut(&id);
                    c.items.clear();
                    c.icons.clear();
                    c.dock = Dock::Top;
                    w.opts.hidden_btns.retain(|h| !h.starts_with(&format!("{id}/")));
                }
                ch = true;
            }
            if style::outline_btn(ui, "Alle einblenden", 28.0).clicked() {
                w.opts.hidden_btns.clear();
                ch = true;
            }
        });
        ch
    }

    // ---------------------------------------------------------------- Menüs

    fn menus_page(&mut self, ui: &mut egui::Ui, w: &mut Writer, ctx_menu: bool) -> bool {
        let mut ch = false;
        let titles: Vec<String> = crate::ui::ownwrite::cmd::MENUS.iter().map(|m| m.0.to_string()).collect();
        let title = if ctx_menu {
            String::new()
        } else {
            self.menu = self.menu.min(titles.len() - 1);
            let mut cur = titles[self.menu].clone();
            widgets::row(ui, "Menü", |ui| widgets::combo_str(ui, "w-customize-menu", &mut cur, &titles, 200.0));
            self.menu = titles.iter().position(|t| *t == cur).unwrap_or(0);
            cur
        };
        let cmds: Vec<crate::ui::ownwrite::Cmd> = if ctx_menu { menubar::context_commands() } else { crate::ui::ownwrite::cmd::MENUS.iter().find(|m| m.0 == title).map(|m| menubar::menu_commands(m.1)).unwrap_or_default() };
        let cmds: Vec<_> = cmds.into_iter().filter(|c| !matches!(c, crate::ui::ownwrite::Cmd::OpenRecent(_) | crate::ui::ownwrite::Cmd::WindowDoc(_))).collect();
        dim(ui, "Haken = Eintrag zeigen. Im Textfeld gibst du eine eigene Beschriftung ein (leer = Standard).");
        egui::ScrollArea::vertical().id_salt(("w-customize-menu-list", ctx_menu, self.menu)).max_height(230.0).auto_shrink([false, true]).show(ui, |ui| {
            for c in &cmds {
                let Some(i) = cmd::info(*c) else { continue };
                let always = matches!(c, crate::ui::ownwrite::Cmd::CustomizeBars | crate::ui::ownwrite::Cmd::Options | crate::ui::ownwrite::Cmd::Palette);
                let cfg = if ctx_menu { &mut w.opts.custom.ctx } else { &mut w.opts.custom.menus };
                ui.horizontal(|ui| {
                    let mut on = !cfg.is_hidden(i.name);
                    ui.add_enabled_ui(!always, |ui| {
                        if widgets::check(ui, &mut on, "") {
                            cfg.set_hidden(i.name, !on);
                            ch = true;
                        }
                    });
                    let key = format!("{}{}", if ctx_menu { "k:" } else { "m:" }, i.name);
                    let buf = self.names.entry(key).or_insert_with(|| cfg.name_of(i.name).unwrap_or("").to_string());
                    ui.allocate_ui(egui::vec2(ui.available_width().min(380.0), 26.0), |ui| {
                        if widgets::text(ui, buf, i.label).changed() {
                            cfg.set_name(i.name, buf);
                            ch = true;
                        }
                    });
                });
            }
        });
        // Eigene Untermenüs
        let cfg_subs: Vec<(usize, SubCfg)> = {
            let cfg = if ctx_menu { &w.opts.custom.ctx } else { &w.opts.custom.menus };
            cfg.subs.iter().cloned().enumerate().filter(|(_, s)| s.menu == title).collect()
        };
        widgets::group(ui, "Eigene Untermenüs", |ui| {
            let all: Vec<String> = cmd::CMDS.iter().filter(|i| !matches!(i.cmd, crate::ui::ownwrite::Cmd::OpenRecent(_) | crate::ui::ownwrite::Cmd::WindowDoc(_))).map(|i| i.name.to_string()).collect();
            let mut del: Option<usize> = None;
            for (idx, s) in &cfg_subs {
                ui.push_id(("sub", idx), |ui| {
                    let mut t = s.title.clone();
                    let mut cm = s.cmds.clone();
                    let mut edited = false;
                    ui.horizontal(|ui| {
                        if widgets::text(ui, &mut t, "Titel des Untermenüs").changed() {
                            edited = true;
                        }
                        if style::outline_btn(ui, "Untermenü löschen", 26.0).clicked() {
                            del = Some(*idx);
                        }
                    });
                    let mut rm = None;
                    let mut up = None;
                    for (n, k) in cm.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(if k == "|" { "——  Trennlinie".to_string() } else { toolbar::key_label(k) });
                            if ui.small_button("Entfernen").clicked() {
                                rm = Some(n);
                            }
                            if n > 0 && ui.small_button("Hoch").clicked() {
                                up = Some(n);
                            }
                        });
                    }
                    if let Some(n) = up {
                        custom::move_item(&mut cm, n, n - 1);
                        edited = true;
                    }
                    if let Some(n) = rm {
                        if n < cm.len() {
                            cm.remove(n);
                        }
                        edited = true;
                    }
                    let mut sel = 0usize;
                    if let Some(k) = picker(ui, "w-customize-subadd", &mut self.sub_add, &mut sel, &all) {
                        cm.push(k);
                        edited = true;
                    }
                    if ui.small_button("Trennlinie anfügen").clicked() {
                        cm.push("|".into());
                        edited = true;
                    }
                    if edited {
                        let cfg = if ctx_menu { &mut w.opts.custom.ctx } else { &mut w.opts.custom.menus };
                        if let Some(x) = cfg.subs.get_mut(*idx) {
                            x.title = t;
                            x.cmds = cm;
                        }
                        ch = true;
                    }
                });
                ui.separator();
            }
            if let Some(i) = del {
                let cfg = if ctx_menu { &mut w.opts.custom.ctx } else { &mut w.opts.custom.menus };
                if i < cfg.subs.len() {
                    cfg.subs.remove(i);
                }
                ch = true;
            }
            if style::outline_btn(ui, "Neues Untermenü", 28.0).clicked() {
                let cfg = if ctx_menu { &mut w.opts.custom.ctx } else { &mut w.opts.custom.menus };
                cfg.subs.push(SubCfg { menu: title.clone(), title: "Eigenes Untermenü".into(), cmds: Vec::new() });
                ch = true;
            }
        });
        if style::outline_btn(ui, if ctx_menu { "Kontextmenüs zurücksetzen" } else { "Alle Menüs zurücksetzen" }, 28.0).clicked() {
            if ctx_menu {
                w.opts.custom.ctx = Default::default();
            } else {
                w.opts.custom.menus = Default::default();
            }
            self.names.clear();
            ch = true;
        }
        ch
    }

    // ---------------------------------------------------------------- Ereignisse

    fn events_page(&mut self, ui: &mut egui::Ui, w: &mut Writer) -> bool {
        let mut ch = false;
        let items: Vec<(usize, &str)> = Event::ALL.iter().enumerate().map(|(i, e)| (i, e.1)).collect();
        let mut ev = self.ev;
        widgets::row(ui, "Ereignis", |ui| widgets::combo(ui, "w-customize-event", &mut ev, &items));
        if ev != self.ev {
            self.ev = ev;
            self.ev_item = 0;
        }
        let e = Event::ALL[self.ev].0;
        dim(ui, "Die Befehle laufen nacheinander, bevor das Ereignis selbst ausgeführt wird. Ein Makro ruft die ganze aufgezeichnete Folge auf.");
        let mut list = w.opts.custom.events.of(e).clone();
        let labels: Vec<String> = list.iter().map(|k| if let Some(m) = k.strip_prefix(MACRO_PREFIX) { format!("Makro: {m}") } else { toolbar::key_label(k) }).collect();
        self.ev_item = self.ev_item.min(labels.len().saturating_sub(1));
        if labels.is_empty() {
            widgets::hint(ui, "Keine Befehle: bei diesem Ereignis passiert nichts Zusätzliches.");
        } else {
            widgets::list_box(ui, "w-customize-ev-list", &labels, &mut self.ev_item, 150.0);
        }
        let sel = self.ev_item;
        let mut edit = false;
        match list_buttons(ui, sel, list.len(), "Entfernen") {
            Some('u') => {
                custom::move_item(&mut list, sel, sel - 1);
                self.ev_item = sel - 1;
                edit = true;
            }
            Some('d') => {
                custom::move_item(&mut list, sel, sel + 1);
                self.ev_item = sel + 1;
                edit = true;
            }
            Some('x') => {
                list.remove(sel);
                edit = true;
            }
            _ => {}
        }
        let mut keys: Vec<String> = cmd::CMDS.iter().filter(|i| custom::recordable(i.cmd)).map(|i| i.name.to_string()).collect();
        keys.extend(w.opts.custom.macros.iter().map(|m| format!("{MACRO_PREFIX}{}", m.name)));
        let mut asel = 0usize;
        widgets::group(ui, "Befehl oder Makro hinzufügen", |ui| {
            if let Some(k) = picker(ui, "w-customize-ev-add", &mut self.ev_filter, &mut asel, &keys) {
                list.push(k);
                edit = true;
            }
        });
        if edit {
            *w.opts.custom.events.of_mut(e) = list;
            ch = true;
        }
        ch
    }

    // ---------------------------------------------------------------- Makros

    fn macros_page(&mut self, ui: &mut egui::Ui, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut ch = false;
        match &w.cu.rec {
            Some(r) => {
                ui.label(egui::RichText::new(format!("Aufzeichnung läuft: {} Befehle bisher.", r.len())).color(c(pal().danger_text)));
            }
            None => {
                if style::primary_btn(ui, "Aufzeichnung starten", 30.0).clicked() {
                    w.cu.rec = Some(Vec::new());
                    sh.toast("Aufzeichnung läuft. Beende sie mit Extras ▸ Makros ▸ Befehle aufzeichnen.");
                    // der Dialog schließt, damit der Text bearbeitet werden kann
                    return false;
                }
            }
        }
        let names: Vec<String> = w.opts.custom.macros.iter().map(|m| m.name.clone()).collect();
        if names.is_empty() {
            widgets::hint(ui, "Noch keine Makros. Zeichne Befehle auf (Extras ▸ Makros ▸ Befehle aufzeichnen) und speichere sie unter einem Namen.");
            return false;
        }
        self.mac = self.mac.min(names.len() - 1);
        let before = self.mac;
        widgets::list_box(ui, "w-customize-macros", &names, &mut self.mac, 110.0);
        if before != self.mac {
            self.mac_item = 0;
            self.mac_name.clear();
        }
        let m = self.mac;
        ui.horizontal(|ui| {
            if self.mac_name.is_empty() {
                self.mac_name = names[m].clone();
            }
            widgets::text(ui, &mut self.mac_name, "Name");
            if style::outline_btn(ui, "Umbenennen", 28.0).clicked() {
                let n = self.mac_name.trim().to_string();
                if !n.is_empty() && !n.contains(['|', ':']) && !names.iter().enumerate().any(|(i, x)| i != m && *x == n) {
                    let old = names[m].clone();
                    w.opts.custom.macros[m].name = n.clone();
                    // Aufrufe in Ereignissen mitziehen
                    for e in [Event::Open, Event::Save, Event::Print] {
                        for k in w.opts.custom.events.of_mut(e) {
                            if *k == format!("{MACRO_PREFIX}{old}") {
                                *k = format!("{MACRO_PREFIX}{n}");
                            }
                        }
                    }
                    ch = true;
                } else {
                    sh.toast("Der Name ist leer, enthält | oder : oder ist schon vergeben.");
                }
            }
            if style::outline_btn(ui, "Löschen", 28.0).clicked() {
                let old = w.opts.custom.macros.remove(m).name;
                for e in [Event::Open, Event::Save, Event::Print] {
                    w.opts.custom.events.of_mut(e).retain(|k| *k != format!("{MACRO_PREFIX}{old}"));
                }
                self.mac_name.clear();
                ch = true;
            }
        });
        if let Some(mac) = w.opts.custom.macros.get(m).cloned() {
            let labels: Vec<String> = mac.cmds.iter().map(|k| toolbar::key_label(k)).collect();
            self.mac_item = self.mac_item.min(labels.len().saturating_sub(1));
            widgets::group(ui, "Schritte", |ui| {
                widgets::list_box(ui, "w-customize-macro-steps", &labels, &mut self.mac_item, 130.0);
                let sel = self.mac_item;
                let mut cm = mac.cmds.clone();
                let mut edit = false;
                match list_buttons(ui, sel, cm.len(), "Schritt entfernen") {
                    Some('u') => {
                        custom::move_item(&mut cm, sel, sel - 1);
                        self.mac_item = sel - 1;
                        edit = true;
                    }
                    Some('d') => {
                        custom::move_item(&mut cm, sel, sel + 1);
                        self.mac_item = sel + 1;
                        edit = true;
                    }
                    Some('x') => {
                        cm.remove(sel);
                        edit = true;
                    }
                    _ => {}
                }
                if edit {
                    if cm.is_empty() {
                        sh.toast("Ein Makro braucht mindestens einen Schritt; lösche es stattdessen.");
                    } else {
                        w.opts.custom.macros[m].cmds = cm;
                        ch = true;
                    }
                }
            });
        }
        ch
    }
}

/// Dialog: aufgezeichnete Befehle unter einem Namen speichern.
pub struct MacroSaveDlg {
    cmds: Vec<String>,
    name: String,
}

impl MacroSaveDlg {
    pub fn new(cmds: Vec<String>) -> Self {
        MacroSaveDlg { cmds, name: String::new() }
    }
}

impl Dialog for MacroSaveDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let ok = !self.name.trim().is_empty() && !self.name.contains(['|', ':']);
        let r = widgets::Dlg::new("w-macro-save", "Makro speichern").width(help_width(ctx, 440.0)).ok("Speichern").ok_enabled(ok).show(ctx, |ui| {
            dim(ui, &format!("{} aufgezeichnete Befehle.", self.cmds.len()));
            let r = widgets::text(ui, &mut self.name, "Name des Makros");
            if self.name.is_empty() {
                r.request_focus();
            }
            let steps: Vec<String> = self.cmds.iter().map(|k| toolbar::key_label(k)).collect();
            dim(ui, &steps.join(", "));
        });
        match r {
            widgets::Done::Ok => {
                if w.opts.custom.save_macro(&self.name, std::mem::take(&mut self.cmds)) {
                    w.opts.save(sh);
                    sh.toast("Makro gespeichert.");
                }
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Dialog: Makro auswählen und abspielen (auch mehrfach).
#[derive(Default)]
pub struct MacroPlayDlg {
    sel: usize,
    times: i32,
}

impl Dialog for MacroPlayDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        if self.times == 0 {
            self.times = 1;
        }
        let names: Vec<String> = w.opts.custom.macros.iter().map(|m| m.name.clone()).collect();
        self.sel = self.sel.min(names.len().saturating_sub(1));
        let r = widgets::Dlg::new("w-macro-play", "Makro abspielen").width(help_width(ctx, 440.0)).ok("Abspielen").ok_enabled(!names.is_empty()).show(ctx, |ui| {
            if names.is_empty() {
                widgets::hint(ui, "Es gibt noch keine Makros.");
            } else {
                widgets::list_box(ui, "w-macro-play-list", &names, &mut self.sel, 140.0);
                widgets::row(ui, "Wiederholungen", |ui| widgets::int(ui, &mut self.times, 1..=100));
            }
        });
        match r {
            widgets::Done::Ok => {
                let cmds = w.opts.custom.macros.get(self.sel).map(|m| custom::resolve(&m.cmds)).unwrap_or_default();
                // den Dialog erst schließen: die Befehle sollen auf das Dokument wirken
                w.dlg = None;
                let mut n = 0;
                for _ in 0..self.times.clamp(1, 100) {
                    n += custom::play(w, &cmds, sh, ctx);
                }
                sh.toast(&format!("Makro: {n} Befehle ausgeführt."));
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Rückfrage vor dem Speichern, wenn das Dokument Änderungen oder Kommentare enthält.
pub struct SaveWarnDlg {
    pub cmd: crate::ui::ownwrite::Cmd,
    pub revs: usize,
    pub cms: usize,
}

impl Dialog for SaveWarnDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut off = false;
        let r = widgets::Dlg::new("w-save-warn", "Dokument enthält Überarbeitungen").width(help_width(ctx, 460.0)).ok("Trotzdem fortfahren").cancel("Abbrechen").extra(&["Warnung ausschalten"]).show(ctx, |ui| {
            let mut parts = Vec::new();
            if self.revs > 0 {
                parts.push(format!("{} aufgezeichnete Änderungen", self.revs));
            }
            if self.cms > 0 {
                parts.push(format!("{} Kommentare", self.cms));
            }
            ui.label(format!("Das Dokument enthält {}. Sie werden mitgespeichert und sind für Empfänger sichtbar.", parts.join(" und ")));
            dim(ui, "Tipp: Extras ▸ Änderungen verwalten, um sie anzunehmen oder zu verwerfen.");
        });
        if let widgets::Done::Extra(_) = r {
            off = true;
        }
        if off {
            w.opts.warn_save = false;
            w.opts.save(sh);
        }
        match r {
            widgets::Done::Ok | widgets::Done::Extra(_) => {
                w.dlg = None;
                custom::after_check(w, sh);
                w.cu.save_ok = true;
                let c = self.cmd;
                w.run(c, sh, ctx);
                w.cu.save_ok = false;
                false
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}
