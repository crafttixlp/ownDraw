//! Statusleiste: Seite, Wörter, Seitenvorlage, Sprache, Modi, Ansichtslayout, Maßstab.

use super::cmd::{Cmd, Icon};
use super::{exec, icons, narrow, Writer};
use crate::app::Shared;
use crate::style::{c, fs, pal, sp};
use egui::{Align, Color32, FontId, Id, Layout, Pos2, Rect, Sense, Stroke, Vec2};
use owndraw_core::ownwrite::{stats, Block, Owner, Table};

/// Höhe der Leiste.
const H: f32 = 26.0;

/// Zahl mit deutschem Tausenderpunkt („1.204“).
pub fn de_num(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

/// „1 Wort“ / „2 Wörter“ mit Tausenderpunkt.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", de_num(n), if n == 1 { one } else { many })
}

/// Anzeigename einer Sprache („de-DE“ → „Deutsch (Deutschland)“); Unbekanntes bleibt als Kürzel stehen.
pub fn lang_name(code: &str) -> String {
    let code = code.trim().replace('_', "-");
    if code.is_empty() {
        return "Keine Sprache".into();
    }
    let mut it = code.split('-');
    let l = it.next().unwrap_or("").to_lowercase();
    let r = it.next().unwrap_or("").to_uppercase();
    let lang = match l.as_str() {
        "de" => "Deutsch",
        "en" => "Englisch",
        "fr" => "Französisch",
        "es" => "Spanisch",
        "it" => "Italienisch",
        "nl" => "Niederländisch",
        "pt" => "Portugiesisch",
        "pl" => "Polnisch",
        "ru" => "Russisch",
        "sv" => "Schwedisch",
        "da" => "Dänisch",
        "nb" | "no" => "Norwegisch",
        "fi" => "Finnisch",
        "cs" => "Tschechisch",
        "tr" => "Türkisch",
        "uk" => "Ukrainisch",
        "el" => "Griechisch",
        "hu" => "Ungarisch",
        "ja" => "Japanisch",
        "zh" => "Chinesisch",
        "ar" => "Arabisch",
        "zxx" => return "Keine Sprache".into(),
        _ => return code,
    };
    let region = match r.as_str() {
        "" => return lang.into(),
        "DE" => "Deutschland",
        "AT" => "Österreich",
        "CH" => "Schweiz",
        "US" => "USA",
        "GB" => "Großbritannien",
        "AU" => "Australien",
        "CA" => "Kanada",
        "FR" => "Frankreich",
        "ES" => "Spanien",
        "IT" => "Italien",
        "NL" => "Niederlande",
        "BE" => "Belgien",
        "PT" => "Portugal",
        "BR" => "Brasilien",
        "PL" => "Polen",
        "RU" => "Russland",
        "SE" => "Schweden",
        "DK" => "Dänemark",
        "NO" => "Norwegen",
        "FI" => "Finnland",
        "CZ" => "Tschechien",
        "TR" => "Türkei",
        "UA" => "Ukraine",
        "GR" => "Griechenland",
        "HU" => "Ungarn",
        "JP" => "Japan",
        "CN" => "China",
        _ => return format!("{lang} ({r})"),
    };
    format!("{lang} ({region})")
}

/// Name der Tabelle im Block `b` („Tabelle2“: zweite Tabelle der Story) samt Zelle („B3“).
pub fn table_where(blocks: &[Block], b: usize, r: usize, col: usize) -> String {
    let n = blocks.iter().take(b).filter(|x| matches!(x, Block::Table(_))).count() + 1;
    format!("Tabelle{n}:{}", Table::cell_name(r, col))
}

/// Gezählte Werte, nach Änderungszähler und Auswahl zwischengespeichert.
#[derive(Clone)]
struct Cache {
    key: (u64, owndraw_core::ownwrite::Pos, owndraw_core::ownwrite::Pos, bool, Option<u32>),
    all: stats::Stats,
    sel: Option<stats::Stats>,
}

/// Zählung für Dokument und Auswahl; rechnet nur neu, wenn sich Text oder Auswahl geändert haben.
fn counts(w: &Writer, ctx: &egui::Context, id: Id) -> (stats::Stats, Option<stats::Stats>) {
    let key = (w.rev, w.cur, w.anchor, w.cells.is_some(), w.frame);
    if let Some(ca) = ctx.data(|d| d.get_temp::<Cache>(id)) {
        if ca.key == key {
            return (ca.all, ca.sel);
        }
    }
    // das ganze Dokument nur bei geändertem Text neu zählen
    let old = ctx.data(|d| d.get_temp::<Cache>(id)).filter(|ca| ca.key.0 == w.rev);
    let all = old.map(|ca| ca.all).unwrap_or_else(|| stats::doc_stats(&w.d));
    let sel = if w.cells.is_some() || w.has_text_sel() {
        let mut t = stats::Stats::default();
        for (a, b) in w.ranges() {
            let s = stats::range_stats(&w.d, a, b);
            t.words += s.words;
            t.chars += s.chars;
        }
        Some(t)
    } else {
        None
    };
    ctx.data_mut(|d| d.insert_temp(id, Cache { key, all, sel }));
    (all, sel)
}

/// Ort der Schreibmarke: „Tabelle1:B3“, Objektname, „Kopfzeile“, „Fußnote“, Bereichsname – sonst leer.
fn place(w: &Writer) -> String {
    if let Some(id) = w.sel_frame() {
        let n = w.d.frames.get(&id).map(|f| f.name.clone()).unwrap_or_default();
        let n = if n.is_empty() { "Objekt".to_string() } else { n };
        return match object_geometry(w, id) {
            Some(g) => format!("{n}  {g}"),
            None => n,
        };
    }
    match w.d.owner(w.cur.s) {
        Owner::Cell { story, b, r, c } => table_where(&w.d.story(story).blocks, b, r, c),
        Owner::Header(_) => "Kopfzeile".into(),
        Owner::Footer(_) => "Fußzeile".into(),
        Owner::Note(id) => if w.d.notes.get(&id).is_some_and(|n| n.end) { "Endnote".into() } else { "Fußnote".into() },
        Owner::Frame(id) => {
            let n = w.d.frames.get(&id).map(|f| f.name.clone()).unwrap_or_default();
            if n.is_empty() { "Rahmen".into() } else { n }
        }
        _ => owndraw_core::ownwrite::notes::section_at(&w.d, w.cur).and_then(|s| w.d.sections.get(&s)).map(|s| s.name.clone()).unwrap_or_default(),
    }
}

/// Länge in pt als „x,xx cm“.
pub fn cm_txt(pt: f32) -> String {
    format!("{:.2} cm", pt / 28.3465).replace('.', ",")
}

/// Position und Größe des ausgewählten Objekts auf der Seite: „x 3,00 cm  y 4,50 cm  8,00 × 5,00 cm“.
fn object_geometry(w: &Writer, id: u32) -> Option<String> {
    let (_, fb) = w.lay().frame_box(id)?;
    let r = fb.r;
    Some(format!("x {}  y {}  {} × {}", cm_txt(r.x), cm_txt(r.y), cm_txt(r.w), cm_txt(r.h)))
}

/// Ein anklickbares Textfeld der Leiste mit feiner Trennlinie dahinter.
fn field(ui: &mut egui::Ui, text: &str, tip: &str, active: bool) -> egui::Response {
    let p = pal();
    let font = FontId::proportional(fs::SMALL);
    let g = ui.painter().layout_no_wrap(text.to_string(), font, c(p.dim));
    let (rect, r) = ui.allocate_exact_size(Vec2::new(g.size().x + 2.0 * sp::S, H), Sense::click());
    let r = r.on_hover_text(tip);
    if r.hovered() || active {
        ui.painter().rect_filled(rect.shrink2(Vec2::new(1.0, 3.0)), crate::style::btn_r(), c(if active { p.active } else { p.hover }));
    }
    let col = if r.hovered() || active { c(p.text) } else { c(p.dim) };
    ui.painter().galley(Pos2::new(rect.left() + sp::S, rect.center().y - g.size().y / 2.0), g, col);
    sep(ui, rect);
    r
}

/// Feine senkrechte Trennlinie am rechten Rand eines Feldes.
fn sep(ui: &egui::Ui, rect: Rect) {
    let x = rect.right();
    ui.painter().line_segment([Pos2::new(x, rect.center().y - 7.0), Pos2::new(x, rect.center().y + 7.0)], Stroke::new(1.0, c(pal().line)));
}

/// Kleiner Icon-Knopf der rechten Seite.
fn icon_btn(ui: &mut egui::Ui, icon: Icon, tip: &str, on: bool) -> egui::Response {
    let p = pal();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(28.0, H), Sense::click());
    let r = r.on_hover_text(tip);
    let inner = Rect::from_center_size(rect.center(), Vec2::splat(22.0));
    if on || r.hovered() {
        ui.painter().rect_filled(inner, crate::style::btn_r(), c(if on { p.active } else { p.hover }));
    }
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(16.0)), icon, if on { c(p.accent) } else { c(p.dim) });
    r
}

/// Knopf mit gemaltem „−“ oder „+“.
fn step_btn(ui: &mut egui::Ui, plus: bool, tip: &str) -> egui::Response {
    let p = pal();
    let (rect, r) = ui.allocate_exact_size(Vec2::new(28.0, H), Sense::click());
    let r = r.on_hover_text(tip);
    if r.hovered() {
        ui.painter().rect_filled(Rect::from_center_size(rect.center(), Vec2::splat(22.0)), crate::style::btn_r(), c(p.hover));
    }
    let m = rect.center();
    let st = Stroke::new(1.6, if r.hovered() { c(p.text) } else { c(p.dim) });
    ui.painter().line_segment([Pos2::new(m.x - 5.0, m.y), Pos2::new(m.x + 5.0, m.y)], st);
    if plus {
        ui.painter().line_segment([Pos2::new(m.x, m.y - 5.0), Pos2::new(m.x, m.y + 5.0)], st);
    }
    r
}

/// Maßstab in Prozent → Schieberegler-Wert (rastet nahe 100 % ein).
pub fn snap_zoom(pct: f32) -> f32 {
    if (pct - 100.0).abs() < 4.0 { 100.0 } else { pct.clamp(20.0, 400.0) }
}

/// Statusleiste als unterste Leiste.
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let p = pal();
    let ctx = ui.ctx().clone();
    let nar = narrow(&ctx);
    let cache_id = Id::unique("w-status-cache");
    w.layout();
    // ---- Werte sammeln (vor dem Zeichnen, damit w danach frei ist) ----
    let total = w.lay().pages.len().max(1);
    let tp = w.canvas.top_page.min(total - 1);
    let label = w.lay().pages.get(tp).map(|pg| pg.label.clone()).unwrap_or_default();
    let page_txt = if label.is_empty() || label == (tp + 1).to_string() { format!("Seite {} von {}", tp + 1, total) } else { format!("Seite {label} ({} von {total})", tp + 1) };
    let (all, sel) = counts(w, &ctx, cache_id);
    let words_txt = match sel {
        Some(s) => format!("{}, {} ausgewählt", count(s.words, "Wort", "Wörter"), count(s.chars, "Zeichen", "Zeichen")),
        None => format!("{}, {}", count(all.words, "Wort", "Wörter"), count(all.chars, "Zeichen", "Zeichen")),
    };
    let style = {
        let lay = w.lay();
        lay.pages.get(lay.page_of(w.cur)).map(|pg| pg.style.clone()).unwrap_or_else(|| "Standard".into())
    };
    let lang = w.fmt().ch.lang.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| w.d.set.lang.clone());
    let lang_txt = lang_name(&lang);
    let mode_txt = ["Standard", "Erweitern", "Ergänzen", "Block"][w.sel_mode.clamp(0, 3) as usize];
    let place_txt = place(w);
    let track = exec::checked(w, Cmd::TrackRecord);
    let zoom_pct = (w.view.zoom * 100.0).round();
    let page_view = w.view.page_view;
    let err = w.autosave.error().map(|s| s.to_string());
    let mut run: Option<Cmd> = None;
    let mut zoom_to: Option<f32> = None;
    let mut lang_pick: Option<String> = None;
    let modified = w.autosave.is_dirty();
    let live = super::live::status(w);
    let (sig_txt, sig_tip, sig_kind) = super::signatur::status(w);

    egui::Panel::bottom("w-status").exact_size(H).frame(egui::Frame::new().fill(c(p.card))).show(ui, |ui| {
        let full = ui.max_rect();
        ui.painter().hline(full.x_range(), full.top(), Stroke::new(1.0, c(p.line)));
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.horizontal(|ui| {
            ui.set_height(H);
            ui.add_space(sp::XS);
            // Platz für die rechte Seite lassen; was nicht passt, fällt hinten weg
            let right_w = if nar { 90.0 } else { 330.0 };
            let limit = full.right() - right_w;
            let items: Vec<(String, &str, Cmd, bool)> = if nar {
                vec![(page_txt.clone(), "Gehe zu Seite", Cmd::GotoPage, false), (words_txt.clone(), "Wörter zählen", Cmd::WordCount, false)]
            } else {
                vec![
                    (page_txt.clone(), "Gehe zu Seite", Cmd::GotoPage, false),
                    (words_txt.clone(), "Wörter und Zeichen zählen", Cmd::WordCount, false),
                    (style.clone(), "Seitenvorlage und Seitenformat ändern", Cmd::PageDialog, false),
                    (if modified { "Geändert" } else { "Gespeichert" }.to_string(), "Dokument geändert: Klick speichert jetzt", Cmd::Save, modified),
                    (lang_txt.clone(), "Sprache der Auswahl ändern", Cmd::LangSelection, false),
                    (if w.overwrite { "Über" } else { "Einfg" }.to_string(), "Einfügemodus: Klick wechselt zwischen Einfügen und Überschreiben", Cmd::Overwrite, w.overwrite),
                    (mode_txt.to_string(), "Auswahlmodus: Klick schaltet weiter (Standard, Erweitern, Ergänzen, Block)", Cmd::SelMode((w.sel_mode + 1).rem_euclid(4)), w.sel_mode != 0),
                ]
            };
            for (t, tip, cmd, act) in &items {
                let g = ui.painter().layout_no_wrap(t.clone(), FontId::proportional(fs::SMALL), Color32::WHITE);
                if ui.cursor().left() + g.size().x + 2.0 * sp::S > limit {
                    break;
                }
                let resp = field(ui, t, tip, *act);
                if *cmd == Cmd::LangSelection {
                    // Sprache als Menü: Klick öffnet die Liste
                    egui::Popup::menu(&resp).show(|ui| {
                        ui.set_min_width(220.0);
                        for (code, name) in crate::ui::ownwrite::dialogs::format::LANGS.iter().take(12) {
                            if ui.selectable_label(*code == lang, *name).clicked() {
                                lang_pick = Some(code.to_string());
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui.button("Weitere Sprachen…").clicked() {
                            run = Some(Cmd::LangSelection);
                            ui.close();
                        }
                        if ui.button("Für Absatz…").clicked() {
                            run = Some(Cmd::LangPara);
                            ui.close();
                        }
                        if ui.button("Für gesamten Text…").clicked() {
                            run = Some(Cmd::LangAll);
                            ui.close();
                        }
                    });
                } else if resp.clicked() {
                    run = Some(*cmd);
                }
            }
            if !nar {
                if ui.cursor().left() + 28.0 < limit && icon_btn(ui, Icon::TrackRecord, "Änderungen aufzeichnen", track).clicked() {
                    run = Some(Cmd::TrackRecord);
                }
                if !place_txt.is_empty() {
                    let g = ui.painter().layout_no_wrap(place_txt.clone(), FontId::proportional(fs::SMALL), Color32::WHITE);
                    if ui.cursor().left() + g.size().x + 2.0 * sp::S < limit {
                        ui.add_space(sp::S);
                        ui.label(egui::RichText::new(&place_txt).size(fs::SMALL).color(c(p.dim)));
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(sp::S);
                let r = field(ui, &format!("{} %", zoom_pct as i32), "Maßstab einstellen", false);
                if r.clicked() {
                    run = Some(Cmd::ZoomDialog);
                }
                // Live-Zusammenarbeit: Teilnehmer als farbige Kreise, Klick öffnet „Teilen und einladen“
                if let Some((t, col, tip, peers)) = &live {
                    ui.add_space(sp::S);
                    for (name, pc, role) in peers.iter().take(if nar { 2 } else { 6 }).rev() {
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(22.0, H), Sense::hover());
                        ui.painter().circle_filled(rect.center(), 8.5, *pc);
                        let ch: String = name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, ch, FontId::proportional(10.5), Color32::WHITE);
                        let role = match role.as_str() {
                            "owner" => "Besitzer",
                            "edit" => "bearbeiten",
                            _ => "ansehen",
                        };
                        resp.on_hover_text(format!("{name} ({role})"));
                    }
                    if field(ui, t, tip, false).clicked() {
                        run = Some(Cmd::LiveShare);
                    }
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, H), Sense::hover());
                    ui.painter().circle_filled(rect.center(), 4.0, c(*col));
                }
                if !nar {
                    if step_btn(ui, true, "Vergrößern").clicked() {
                        zoom_to = Some((zoom_pct + 10.0).min(400.0));
                    }
                    let mut pct = zoom_pct;
                    ui.spacing_mut().slider_width = 110.0;
                    let sl = ui.add(egui::Slider::new(&mut pct, 20.0..=400.0).logarithmic(true).show_value(false).clamping(egui::SliderClamping::Never)).on_hover_text("Maßstab: 20 bis 400 Prozent");
                    if sl.changed() {
                        zoom_to = Some(snap_zoom(pct).round());
                    }
                    if step_btn(ui, false, "Verkleinern").clicked() {
                        zoom_to = Some((zoom_pct - 10.0).max(20.0));
                    }
                    ui.add_space(sp::S);
                    for (i, (ic, tip)) in [(Icon::ViewSingle, "Einzelseite"), (Icon::ViewMulti, "Mehrere Seiten nebeneinander"), (Icon::ViewBook, "Buchansicht")].into_iter().enumerate().rev() {
                        if icon_btn(ui, ic, tip, page_view == i as i32).clicked() {
                            run = Some(Cmd::PageView(i as i32));
                        }
                    }
                    // Feld „Signatur“: Siegel und Zustand, Klick zeigt die Signaturen
                    ui.add_space(sp::S);
                    let g = ui.painter().layout_no_wrap(sig_txt.clone(), FontId::proportional(fs::SMALL), c(p.dim));
                    let tw = if sig_txt.is_empty() { 0.0 } else { g.size().x + sp::XS };
                    let (rect, r) = ui.allocate_exact_size(Vec2::new(24.0 + tw, H), Sense::click());
                    let r = r.on_hover_text(sig_tip.as_str());
                    if r.hovered() {
                        ui.painter().rect_filled(rect.shrink2(Vec2::new(1.0, 3.0)), crate::style::btn_r(), c(p.hover));
                    }
                    super::signatur::paint_seal(ui.painter(), Rect::from_center_size(Pos2::new(rect.left() + 12.0, rect.center().y), Vec2::splat(15.0)), sig_kind);
                    if !sig_txt.is_empty() {
                        ui.painter().galley(Pos2::new(rect.left() + 22.0, rect.center().y - g.size().y / 2.0), g, c(if r.hovered() { p.text } else { p.dim }));
                    }
                    if r.clicked() {
                        run = Some(Cmd::SigShow);
                    }
                    if let Some(e) = &err {
                        ui.add_space(sp::S);
                        ui.label(egui::RichText::new("Speichern fehlgeschlagen").size(fs::SMALL).color(c(p.danger_text))).on_hover_text(e.as_str());
                    }
                }
            });
        });
    });
    if let Some(z) = zoom_to {
        w.set_zoom(z / 100.0);
    }
    if let Some(code) = lang_pick {
        w.set_char(&owndraw_core::ownwrite::CharProps { lang: Some(code), ..Default::default() }, sh.now);
    }
    if let Some(cmd) = run {
        w.run(cmd, sh, &ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zahlen_mit_tausenderpunkt() {
        assert_eq!(de_num(0), "0");
        assert_eq!(de_num(999), "999");
        assert_eq!(de_num(1204), "1.204");
        assert_eq!(de_num(7930), "7.930");
        assert_eq!(de_num(1_234_567), "1.234.567");
        assert_eq!(count(1, "Wort", "Wörter"), "1 Wort");
        assert_eq!(count(12, "Wort", "Wörter"), "12 Wörter");
    }

    #[test]
    fn sprachnamen() {
        assert_eq!(lang_name("de-DE"), "Deutsch (Deutschland)");
        assert_eq!(lang_name("en-US"), "Englisch (USA)");
        assert_eq!(lang_name("fr"), "Französisch");
        assert_eq!(lang_name("xx-YY"), "xx-YY");
        assert_eq!(lang_name(""), "Keine Sprache");
    }

    #[test]
    fn zellname_und_zoom() {
        let t = || Block::table(Table::default());
        let blocks = vec![t(), Block::para(Default::default()), t()];
        assert_eq!(table_where(&blocks, 0, 2, 1), "Tabelle1:B3");
        assert_eq!(table_where(&blocks, 2, 0, 27), "Tabelle2:AB1");
        assert_eq!(snap_zoom(98.0), 100.0);
        assert_eq!(snap_zoom(150.0), 150.0);
        assert_eq!(snap_zoom(5.0), 20.0);
    }
}
