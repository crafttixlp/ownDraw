//! Seitenleiste „Datennavigator“ des XML-Formulars: Modelle, Instanzen (Werte und XML), Bindungen (Pfad, Datentyp,
//! Pflicht, Schreibschutz, Bedingung, Gültigkeit, Berechnung) und Übermittlungen bearbeiten; Steuerelemente zu einer
//! Bindung einfügen; Übermitteln; Prüfergebnis.

use super::super::{globaldok, widgets, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use owndraw_core::ownwrite::xforms::{self, XBind, XInstance, XModel, XNode, XSubmission, TYPES};
use owndraw_core::ownwrite::{Control, ControlKind, Inline};

/// Zustand des Bereichs.
#[derive(Default)]
pub struct State {
    model: usize,
    tab: usize,
    new_el: String,
    /// XML-Bearbeitung einer Instanz: (Instanz, Text, Fehler).
    xml: Option<(usize, String, String)>,
}

const TABS: [&str; 3] = ["Instanzen", "Bindungen", "Übermittlungen"];

/// Steuerelementart passend zum Datentyp.
fn kind_for(typ: &str) -> ControlKind {
    match typ.rsplit(':').next().unwrap_or("") {
        "boolean" => ControlKind::Check,
        "integer" | "int" | "long" | "short" | "decimal" | "double" | "float" | "nonNegativeInteger" | "positiveInteger" => ControlKind::Number,
        "date" => ControlKind::Date,
        "time" => ControlKind::Time,
        _ => ControlKind::Text,
    }
}

fn node_ui(ui: &mut egui::Ui, n: &mut XNode, depth: usize, path: &str) {
    if depth > 24 {
        return;
    }
    let pad = depth as f32 * 12.0;
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.label(egui::RichText::new(format!("<{}>", n.name)).size(fs::SMALL).strong());
        if n.kids.is_empty() {
            let r = ui.add(egui::TextEdit::singleline(&mut n.text).desired_width(150.0).hint_text("Wert"));
            r.on_hover_text(format!("{path}/{}", n.name));
        }
    });
    for (k, v) in n.attrs.iter_mut() {
        ui.horizontal(|ui| {
            ui.add_space(pad + 12.0);
            ui.label(egui::RichText::new(format!("@{k}")).size(fs::SMALL));
            ui.add(egui::TextEdit::singleline(v).desired_width(130.0));
        });
    }
    let p = format!("{path}/{}", n.name);
    for k in n.kids.iter_mut() {
        node_ui(ui, k, depth + 1, &p);
    }
}

/// Inhalt des Bereichs.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let mut st = std::mem::take(&mut w.side.xforms);
    let ro = w.read_only();
    if w.d.xforms.is_empty() {
        widgets::hint(ui, "Dieses Dokument hat noch kein XML-Formular. Ein Datenmodell beschreibt die Daten (Instanz als XML), die Steuerelemente über Bindungen ausfüllen.");
        if ui.add_enabled_ui(!ro, |ui| style::outline_btn(ui, "Datenmodell anlegen", 30.0)).inner.clicked() {
            w.apply(sh.now, |d| d.xforms.push(XModel::new(1)));
        }
        w.side.xforms = st;
        return;
    }
    st.model = st.model.min(w.d.xforms.len() - 1);
    let ids: Vec<String> = w.d.xforms.iter().map(|m| m.id.clone()).collect();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Modell").size(fs::SMALL).color(c(p.dim)));
        let mut cur = ids[st.model].clone();
        if widgets::combo_str(ui, "w-xf-model", &mut cur, &ids, 150.0) {
            st.model = ids.iter().position(|x| *x == cur).unwrap_or(0);
        }
    });
    ui.add_enabled_ui(!ro, |ui| {
        ui.horizontal_wrapped(|ui| {
            if style::plain_btn(ui, "Modell hinzufügen", 26.0).clicked() {
                let n = w.d.xforms.len() + 1;
                w.apply(sh.now, |d| d.xforms.push(XModel::new(n)));
                st.model = w.d.xforms.len() - 1;
            }
            if style::plain_btn(ui, "Modell löschen", 26.0).clicked() {
                let mi = st.model;
                w.apply(sh.now, |d| {
                    if mi < d.xforms.len() {
                        d.xforms.remove(mi);
                    }
                });
                st.model = 0;
            }
        });
    });
    if w.d.xforms.is_empty() {
        w.side.xforms = st;
        return;
    }
    let mi = st.model;
    let orig = w.d.xforms[mi].clone();
    let mut m = orig.clone();
    let mut insert_ctl: Option<Control> = None;
    let mut submit: Option<usize> = None;
    ui.add_enabled_ui(!ro, |ui| {
        widgets::row(ui, "Name", |ui| widgets::text(ui, &mut m.id, "Modell1"));
        widgets::tabs(ui, &mut st.tab, &TABS);
        ui.add_space(sp::XS);
        match st.tab {
            0 => {
                let n_inst = m.instances.len();
                let mut del = None;
                for (ii, inst) in m.instances.iter_mut().enumerate() {
                    widgets::group(ui, &format!("Instanz {}", ii + 1), |ui| {
                        widgets::row(ui, "Kennung", |ui| widgets::text(ui, &mut inst.id, "Instanz1"));
                        match &mut st.xml {
                            Some((xi, text, err)) if *xi == ii => {
                                widgets::text_multi(ui, text, "<daten/>", 8);
                                if !err.is_empty() {
                                    ui.label(egui::RichText::new(err.as_str()).size(fs::SMALL).color(c(p.danger_text)));
                                }
                                let mut close = false;
                                ui.horizontal(|ui| {
                                    if style::plain_btn(ui, "Übernehmen", 26.0).clicked() {
                                        match XNode::parse(text) {
                                            Ok(r) => {
                                                inst.root = r;
                                                close = true;
                                            }
                                            Err(e) => *err = e,
                                        }
                                    }
                                    if style::plain_btn(ui, "Abbrechen", 26.0).clicked() {
                                        close = true;
                                    }
                                });
                                if close {
                                    st.xml = None;
                                }
                            }
                            _ => {
                                let root = inst.root.name.clone();
                                node_ui(ui, &mut inst.root, 0, "");
                                ui.horizontal_wrapped(|ui| {
                                    if style::plain_btn(ui, "Als XML bearbeiten", 26.0).clicked() {
                                        st.xml = Some((ii, inst.root.to_xml(), String::new()));
                                    }
                                    if n_inst > 1 && style::plain_btn(ui, "Löschen", 26.0).clicked() {
                                        del = Some(ii);
                                    }
                                });
                                let _ = root;
                            }
                        }
                    });
                }
                if let Some(i) = del {
                    m.instances.remove(i);
                }
                widgets::group(ui, "Element hinzufügen", |ui| {
                    widgets::row(ui, "Name", |ui| widgets::text(ui, &mut st.new_el, "z. B. vorname"));
                    if style::plain_btn(ui, "Element und Bindung anlegen", 26.0).clicked() && !st.new_el.trim().is_empty() {
                        m.add_field(&st.new_el);
                        st.new_el.clear();
                    }
                });
                if style::plain_btn(ui, "Instanz hinzufügen", 26.0).clicked() {
                    let id = format!("Instanz{}", m.instances.len() + 1);
                    m.instances.push(XInstance { id, root: XNode::elem("daten"), src: String::new() });
                }
            }
            1 => {
                let mut del = None;
                let many = w.d.xforms.len() > 1;
                for (bi, b) in m.binds.iter_mut().enumerate() {
                    let value = orig.binds.get(bi).and_then(|ob| orig.bind_loc(ob)).and_then(|l| orig.value_at(&l)).unwrap_or_default();
                    egui::CollapsingHeader::new(format!("{}  =  {}", if b.id.is_empty() { "(ohne Kennung)" } else { &b.id }, value)).id_salt(("w-xf-bind", mi, bi)).show(ui, |ui| {
                        widgets::row(ui, "Kennung", |ui| widgets::text(ui, &mut b.id, "name"));
                        widgets::row(ui, "Pfad", |ui| widgets::text(ui, &mut b.path, "/daten/name"));
                        let items: Vec<(usize, &str)> = TYPES.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
                        let mut ti = TYPES.iter().position(|(t, _)| *t == b.typ).unwrap_or(0);
                        if widgets::row(ui, "Datentyp", |ui| widgets::combo(ui, &format!("w-xf-typ{bi}"), &mut ti, &items)) {
                            b.typ = TYPES[ti.min(TYPES.len() - 1)].0.to_string();
                        }
                        widgets::check(ui, &mut b.required, "Pflichtangabe");
                        widgets::check(ui, &mut b.readonly, "Schreibgeschützt");
                        widgets::row(ui, "Bedingung", |ui| widgets::text(ui, &mut b.relevant, "z. B. ../art = 'privat'"));
                        widgets::row(ui, "Gültig, wenn", |ui| widgets::text(ui, &mut b.constraint, "z. B. . > 0"));
                        widgets::row(ui, "Berechnung", |ui| widgets::text(ui, &mut b.calculate, "z. B. ../menge * ../preis"));
                        ui.horizontal_wrapped(|ui| {
                            if style::plain_btn(ui, "Steuerelement einfügen", 26.0).on_hover_text("An der Schreibmarke ein Steuerelement mit dieser Bindung einfügen").clicked() {
                                let key = if many { format!("{}/{}", orig.id, b.id) } else { b.id.clone() };
                                insert_ctl = Some(Control { kind: kind_for(&b.typ), name: b.id.clone(), label: b.id.clone(), bind: key, value: value.clone(), ..Default::default() });
                            }
                            if style::plain_btn(ui, "Löschen", 26.0).clicked() {
                                del = Some(bi);
                            }
                        });
                    });
                }
                if let Some(i) = del {
                    m.binds.remove(i);
                }
                if style::plain_btn(ui, "Bindung hinzufügen", 26.0).clicked() {
                    let root = m.instances.first().map(|i| i.root.name.clone()).unwrap_or_else(|| "daten".into());
                    let n = m.binds.len() + 1;
                    m.binds.push(XBind { id: format!("bindung{n}"), path: format!("/{root}/feld{n}"), typ: "xsd:string".into(), ..Default::default() });
                }
                widgets::hint(ui, "Ausdrücke: Pfade (., ../x, /daten/x, @attr), Vergleiche = != < > <= >=, and, or, not(), Rechnen + - * div.");
            }
            _ => {
                let mut del = None;
                for (si, s) in m.subs.iter_mut().enumerate() {
                    widgets::group(ui, &format!("Übermittlung {}", si + 1), |ui| {
                        widgets::row(ui, "Kennung", |ui| widgets::text(ui, &mut s.id, "Übermittlung1"));
                        widgets::row(ui, "Ziel", |ui| widgets::text(ui, &mut s.action, "https://… oder daten.xml"));
                        let methods = ["post".to_string(), "put".to_string(), "get".to_string()];
                        widgets::row(ui, "Methode", |ui| widgets::combo_str(ui, &format!("w-xf-met{si}"), &mut s.method, &methods, 120.0));
                        widgets::row(ui, "Teilbaum", |ui| widgets::text(ui, &mut s.path, "leer = ganze Instanz"));
                        widgets::row(ui, "Bindung", |ui| widgets::text(ui, &mut s.bind, "statt Teilbaum"));
                        let repl = ["none".to_string(), "all".to_string(), "instance".to_string()];
                        widgets::row(ui, "Antwort ersetzt", |ui| widgets::combo_str(ui, &format!("w-xf-rep{si}"), &mut s.replace, &repl, 120.0));
                        ui.horizontal_wrapped(|ui| {
                            if style::outline_btn(ui, "Übermitteln", 28.0).clicked() {
                                submit = Some(si);
                            }
                            if style::plain_btn(ui, "Löschen", 26.0).clicked() {
                                del = Some(si);
                            }
                        });
                    });
                }
                if let Some(i) = del {
                    m.subs.remove(i);
                }
                if style::plain_btn(ui, "Übermittlung hinzufügen", 26.0).clicked() {
                    let n = m.subs.len() + 1;
                    m.subs.push(XSubmission { id: format!("Übermittlung{n}"), action: "daten.xml".into(), method: "post".into(), replace: "none".into(), ..Default::default() });
                }
                widgets::hint(ui, "Mit http/https-Adresse sendet OwnWrite die Instanz als XML (am Desktop und unter Android); sonst wird sie als Datei gespeichert.");
            }
        }
    });
    if m != orig {
        w.apply(sh.now, |d| {
            if let Some(x) = d.xforms.get_mut(mi) {
                *x = m;
                x.recalc();
            }
            xforms::sync_to_controls(d);
        });
    }
    if let Some(ctl) = insert_ctl {
        w.insert_inline(Inline::Control(ctl), sh.now);
    }
    if let Some(si) = submit {
        globaldok::submit(w, sh, mi, si);
    }
    // Prüfergebnis
    if let Some(m) = w.d.xforms.get(mi) {
        let errs = m.validate();
        ui.add_space(sp::S);
        if errs.is_empty() {
            ui.label(egui::RichText::new("Alle Bindungen gültig.").size(fs::SMALL).color(c(p.dim)));
        } else {
            for (b, t) in errs.iter().take(8) {
                ui.label(egui::RichText::new(format!("{b}: {t}")).size(fs::SMALL).color(c(p.danger_text)));
            }
        }
    }
    w.side.xforms = st;
}
