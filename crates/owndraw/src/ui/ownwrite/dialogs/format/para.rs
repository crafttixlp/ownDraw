//! Dialog „Absatz“ und die Absatz-Karten (werden auch vom Vorlagen-Dialog benutzt).

use super::{dw, name_combo, reset_btn, Ed, Names};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use crate::ui::ownwrite::widgets::{self, Done};
use crate::ui::ownwrite::{Dialog, Writer};
use egui::{pos2, vec2, Rect, Stroke, Ui};
use owndraw_core::ownwrite::{lists, Align, Borders, Break, DropCap, LineSpacing, ParaFmt, ParaProps, Tab, TabKind, TextDir};

/// Namen der Absatz-Karten (Reihenfolge = `para_card`).
pub const PARA_TABS: [&str; 8] = ["Einzüge und Abstände", "Ausrichtung", "Textfluss", "Gliederung und Liste", "Tabulatoren", "Initialen", "Umrandung", "Fläche"];

/// Zustand der Karten, der nicht ins Dokument gehört.
#[derive(Default)]
pub struct ParaState {
    pub tab_sel: usize,
    /// Nummerierung am Absatz neu beginnen (nur Absatzdialog).
    pub restart: bool,
    pub restart_val: i32,
    /// Ob „Nummerierung neu beginnen“ angeboten wird.
    pub allow_restart: bool,
}

fn some<T: Default>() -> Option<T> {
    Some(T::default())
}

/// Felder je Karte (für „Zurücksetzen“).
fn mask(card: usize) -> ParaProps {
    match card {
        0 => ParaProps { indent_left: some(), indent_right: some(), indent_first: some(), space_before: some(), space_after: some(), no_space_same: some(), line_spacing: some(), indent_auto: some(), register: some(), ..Default::default() },
        1 => ParaProps { align: some(), align_last: some(), justify_single: some(), snap_grid: some(), ..Default::default() },
        2 => ParaProps { hyphenate: some(), hyph_end: some(), hyph_start: some(), hyph_min_word: some(), hyph_max: some(), hyph_no_caps: some(), hyph_zone: some(), break_before: some(), break_after: some(), page_style: some(), page_number: some(), keep_next: some(), keep_together: some(), orphans: some(), widows: some(), ..Default::default() },
        3 => ParaProps { outline_level: some(), list: some(), line_count: some(), line_restart: some(), ..Default::default() },
        4 => ParaProps { tabs: some(), ..Default::default() },
        5 => ParaProps { drop_cap: some(), drop_text: some(), drop_style: some(), ..Default::default() },
        6 => ParaProps { borders: some(), border_merge: some(), ..Default::default() },
        _ => ParaProps { bg: some(), ..Default::default() },
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ls {
    One,
    P115,
    P150,
    Two,
    Prop,
    AtLeast,
    Leading,
    Fixed,
}

fn ls_kind(l: LineSpacing) -> Ls {
    match l {
        LineSpacing::Prop(x) if (x - 1.0).abs() < 1e-3 => Ls::One,
        LineSpacing::Prop(x) if (x - 1.15).abs() < 1e-3 => Ls::P115,
        LineSpacing::Prop(x) if (x - 1.5).abs() < 1e-3 => Ls::P150,
        LineSpacing::Prop(x) if (x - 2.0).abs() < 1e-3 => Ls::Two,
        LineSpacing::Prop(_) => Ls::Prop,
        LineSpacing::AtLeast(_) => Ls::AtLeast,
        LineSpacing::Leading(_) => Ls::Leading,
        LineSpacing::Fixed(_) => Ls::Fixed,
    }
}

/// Zeilenabstand: Art und (wo nötig) Wert.
fn line_spacing_ui(ui: &mut Ui, v: &mut LineSpacing) -> bool {
    let items = [(Ls::One, "Einzeilig"), (Ls::P115, "1,15 Zeilen"), (Ls::P150, "1,5 Zeilen"), (Ls::Two, "Doppelt"), (Ls::Prop, "Proportional"), (Ls::AtLeast, "Mindestens"), (Ls::Leading, "Durchschuss"), (Ls::Fixed, "Fest")];
    let mut k = ls_kind(*v);
    let mut ch = false;
    if widgets::combo(ui, "pd-ls", &mut k, &items) {
        let old = match *v {
            LineSpacing::Prop(x) | LineSpacing::AtLeast(x) | LineSpacing::Leading(x) | LineSpacing::Fixed(x) => x,
        };
        let is_prop = matches!(*v, LineSpacing::Prop(_));
        *v = match k {
            Ls::One => LineSpacing::Prop(1.0),
            Ls::P115 => LineSpacing::Prop(1.15),
            Ls::P150 => LineSpacing::Prop(1.5),
            Ls::Two => LineSpacing::Prop(2.0),
            Ls::Prop => LineSpacing::Prop(if is_prop { old } else { 1.0 }),
            Ls::AtLeast => LineSpacing::AtLeast(if is_prop { 14.0 } else { old }),
            Ls::Leading => LineSpacing::Leading(if is_prop { 2.0 } else { old }),
            Ls::Fixed => LineSpacing::Fixed(if is_prop { 14.0 } else { old }),
        };
        ch = true;
    }
    match v {
        LineSpacing::Prop(x) if k == Ls::Prop => ch |= widgets::percent(ui, x, 0.1..=10.0).changed(),
        LineSpacing::AtLeast(x) | LineSpacing::Leading(x) | LineSpacing::Fixed(x) => ch |= widgets::len(ui, x, 0.0..=1000.0).changed(),
        _ => {}
    }
    ch
}

/// Tabulatoren der Karte bearbeiten.
fn tabs_card(ui: &mut Ui, ed: &mut Ed<ParaProps>, st: &mut ParaState) {
    let mut tabs = ed.cur.tabs.clone().unwrap_or_default();
    let u = widgets::unit(ui.ctx());
    let kind_l = |k: TabKind| match k {
        TabKind::Left => "links",
        TabKind::Right => "rechts",
        TabKind::Center => "zentriert",
        TabKind::Decimal => "dezimal",
    };
    let items: Vec<String> = tabs.iter().map(|t| format!("{} – {}{}{}", widgets::fmt_len(t.pos, u), kind_l(t.kind), t.dec.map(|d| format!(" „{d}“")).unwrap_or_default(), t.fill.map(|f| format!(", Füllzeichen „{f}“")).unwrap_or_default())).collect();
    st.tab_sel = st.tab_sel.min(tabs.len().saturating_sub(1));
    let mut changed = false;
    widgets::group(ui, "Tabulatoren", |ui| {
        widgets::list_box(ui, "pd-tabs", &items, &mut st.tab_sel, 110.0);
        if let Some(t) = tabs.get_mut(st.tab_sel) {
            widgets::row(ui, "Position", |ui| changed |= widgets::len(ui, &mut t.pos, 0.0..=2000.0).changed());
            widgets::row(ui, "Art", |ui| changed |= widgets::seg(ui, &mut t.kind, &[(TabKind::Left, "Links"), (TabKind::Right, "Rechts"), (TabKind::Center, "Mitte"), (TabKind::Decimal, "Dezimal")]));
            let mut fills: Vec<(Option<char>, String)> = vec![(None, "Ohne".into()), (Some('.'), "Punkte ......".into()), (Some('-'), "Striche ------".into()), (Some('_'), "Linie ______".into())];
            if let Some(ch) = t.fill.filter(|ch| !matches!(ch, '.' | '-' | '_')) {
                fills.push((Some(ch), format!("Eigenes Zeichen „{ch}“")));
            }
            let fi: Vec<(Option<char>, &str)> = fills.iter().map(|(k, l)| (*k, l.as_str())).collect();
            widgets::row(ui, "Füllzeichen", |ui| changed |= widgets::combo(ui, "pd-fill", &mut t.fill, &fi));
            widgets::row(ui, "Eigenes Füllzeichen", |ui| {
                let mut txt = t.fill.map(|ch| ch.to_string()).unwrap_or_default();
                if widgets::text(ui, &mut txt, "Ein Zeichen, z. B. *").changed() {
                    t.fill = txt.chars().rev().find(|ch| !ch.is_control());
                    changed = true;
                }
            });
            if t.kind == TabKind::Decimal {
                widgets::row(ui, "Dezimalzeichen", |ui| {
                    let mut txt = t.dec.map(|ch| ch.to_string()).unwrap_or_default();
                    if widgets::text(ui, &mut txt, "Leer = Komma und Punkt").changed() {
                        t.dec = txt.chars().rev().find(|ch| !ch.is_control() && !ch.is_whitespace());
                        changed = true;
                    }
                });
            }
        }
        ui.horizontal_wrapped(|ui| {
            if style::outline_btn(ui, "Neu", 30.0).clicked() {
                let pos = tabs.iter().map(|t| t.pos).fold(0.0, f32::max) + 36.0;
                tabs.push(Tab { pos, ..Default::default() });
                tabs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                st.tab_sel = tabs.iter().position(|t| t.pos == pos).unwrap_or(0);
                changed = true;
            }
            if style::outline_btn(ui, "Löschen", 30.0).clicked() && st.tab_sel < tabs.len() {
                tabs.remove(st.tab_sel);
                changed = true;
            }
            if style::outline_btn(ui, "Alle löschen", 30.0).clicked() && !tabs.is_empty() {
                tabs.clear();
                changed = true;
            }
        });
    });
    if changed {
        ed.cur.tabs = Some(tabs.clone());
        ed.set.tabs = Some(tabs);
    }
}

/// Zeichnet die Karte `card` (siehe `PARA_TABS`).
pub fn para_card(ui: &mut Ui, card: usize, ed: &mut Ed<ParaProps>, names: &Names, st: &mut ParaState, reset: &str) {
    match card {
        0 => {
            widgets::group(ui, "Einzug", |ui| {
                widgets::row(ui, "Vor dem Text", |ui| fld!(ed, indent_left, 0.0, |v| widgets::len(ui, &mut v, 0.0..=1500.0).changed()));
                widgets::row(ui, "Hinter dem Text", |ui| fld!(ed, indent_right, 0.0, |v| widgets::len(ui, &mut v, 0.0..=1500.0).changed()));
                ui.add_enabled_ui(ed.cur.indent_auto != Some(true), |ui| {
                    widgets::row(ui, "Erste Zeile", |ui| fld!(ed, indent_first, 0.0, |v| widgets::len(ui, &mut v, -1500.0..=1500.0).changed()));
                });
                flag!(ui, ed, indent_auto, "Erste Zeile automatisch einrücken");
            });
            widgets::group(ui, "Abstand", |ui| {
                widgets::row(ui, "Über dem Absatz", |ui| fld!(ed, space_before, 0.0, |v| widgets::len(ui, &mut v, 0.0..=1000.0).changed()));
                widgets::row(ui, "Unter dem Absatz", |ui| fld!(ed, space_after, 0.0, |v| widgets::len(ui, &mut v, 0.0..=1000.0).changed()));
                flag!(ui, ed, no_space_same, "Kein Abstand zwischen Absätzen gleicher Vorlage");
            });
            widgets::group(ui, "Zeilenabstand", |ui| {
                widgets::row(ui, "Zeilenabstand", |ui| fld!(ed, line_spacing, LineSpacing::Prop(1.0), |v| line_spacing_ui(ui, &mut v)));
                flag!(ui, ed, register, "Registerhaltigkeit");
                widgets::hint(ui, "Registerhaltigkeit wirkt, wenn sie in der Seitenvorlage eingeschaltet ist: die Zeilen stehen dann auf dem Raster der Referenzvorlage.");
            });
        }
        1 => {
            widgets::group(ui, "Ausrichtung", |ui| {
                // in Absätzen von rechts nach links heißt „links“ Anfang (rechter Rand) und „rechts“ Ende
                let rtl = ed.cur.dir == Some(TextDir::Rtl);
                let (l0, r0) = if rtl { ("Anfang", "Ende") } else { ("Links", "Rechts") };
                fld!(ed, align, Align::Left, |v| widgets::seg(ui, &mut v, &[(Align::Left, l0), (Align::Center, "Zentriert"), (Align::Right, r0), (Align::Justify, "Blocksatz")]));
                ui.add_enabled_ui(ed.cur.align == Some(Align::Justify), |ui| {
                    widgets::row(ui, "Letzte Zeile", |ui| fld!(ed, align_last, Align::Left, |v| widgets::combo(ui, "pd-alast", &mut v, &[(Align::Left, "Links"), (Align::Center, "Zentriert"), (Align::Justify, "Blocksatz")])));
                    ui.add_enabled_ui(ed.cur.align_last == Some(Align::Justify), |ui| {
                        flag!(ui, ed, justify_single, "Einzelnes Wort strecken");
                    });
                });
            });
            widgets::group(ui, "Textrichtung", |ui| {
                widgets::row(ui, "Textrichtung", |ui| fld!(ed, dir, TextDir::Inherit, |v| widgets::combo(ui, "pd-dir", &mut v, &[(TextDir::Inherit, "Einstellungen des übergeordneten Objekts verwenden"), (TextDir::Ltr, "Von links nach rechts"), (TextDir::Rtl, "Von rechts nach links"), (TextDir::Ttb, "Oben nach unten")])));
                widgets::hint(ui, "Oben nach unten: senkrechter Text, die Spalten laufen von rechts nach links; im Haupttext stehen die Zeilen um 90° gedreht. Von rechts nach links: für Hebräisch und Arabisch. Zahlen und lateinische Wörter behalten ihre Leserichtung; „Anfang“ und „Ende“ der Ausrichtung richten sich nach der Textrichtung.");
            });
            widgets::group(ui, "Eigenschaften", |ui| {
                flag!(ui, ed, snap_grid, "Am Textgitter ausrichten (falls aktiviert)");
            });
        }
        2 => {
            widgets::group(ui, "Silbentrennung", |ui| {
                flag!(ui, ed, hyphenate, "Automatisch trennen");
                ui.add_enabled_ui(ed.cur.hyphenate != Some(false), |ui| {
                    flag!(ui, ed, hyph_no_caps, "Wörter in Großbuchstaben nicht trennen");
                    widgets::row(ui, "Zeichen am Zeilenende", |ui| fld!(ed, hyph_end, 2u8, |v| zahl(ui, &mut v, 1..=20)));
                    widgets::row(ui, "Zeichen am Zeilenanfang", |ui| fld!(ed, hyph_start, 2u8, |v| zahl(ui, &mut v, 1..=20)));
                    widgets::row(ui, "Mindestwortlänge", |ui| fld!(ed, hyph_min_word, 5u8, |v| zahl(ui, &mut v, 2..=40)));
                    widgets::row(ui, "Höchstens aufeinanderfolgende Trennungen", |ui| fld!(ed, hyph_max, 0u8, |v| zahl(ui, &mut v, 0..=99)));
                    widgets::row(ui, "Silbentrennzone", |ui| fld!(ed, hyph_zone, 0.0, |v| widgets::len(ui, &mut v, 0.0..=200.0).changed()));
                    widgets::hint(ui, "0 Trennungen = beliebig viele. In der Silbentrennzone wird nicht getrennt: bleibt am Zeilenende höchstens so viel Platz frei, kommt das Wort ganz in die nächste Zeile.");
                });
            });
            widgets::group(ui, "Umbruch", |ui| {
                let brk = [(Break::None, "Kein"), (Break::Page, "Seite"), (Break::Column, "Spalte")];
                widgets::row(ui, "Davor", |ui| fld!(ed, break_before, Break::None, |v| widgets::combo(ui, "pd-bb", &mut v, &brk)));
                widgets::row(ui, "Danach", |ui| fld!(ed, break_after, Break::None, |v| widgets::combo(ui, "pd-ba", &mut v, &brk)));
                if ed.cur.break_before == Some(Break::Page) || ed.cur.break_after == Some(Break::Page) {
                    widgets::row(ui, "Mit Seitenvorlage", |ui| fld!(ed, page_style, String::new(), |v| name_combo(ui, "pd-ps", &mut v, &names.page, "Wie bisher")));
                    widgets::row(ui, "Seitennummer", |ui| {
                        fld!(ed, page_number, 0u32, |v| {
                            let mut i = v as i32;
                            let ch = widgets::int(ui, &mut i, 0..=9999).changed();
                            v = i.max(0) as u32;
                            ch
                        })
                    });
                    widgets::hint(ui, "Seitennummer 0 = fortlaufend zählen.");
                }
            });
            widgets::group(ui, "Zusammenhalten", |ui| {
                flag!(ui, ed, keep_together, "Absatz nicht trennen");
                flag!(ui, ed, keep_next, "Mit folgendem Absatz zusammenhalten");
                widgets::row(ui, "Zeilen am Seitenanfang", |ui| fld!(ed, widows, 2u8, |v| zeilen(ui, &mut v)));
                widgets::row(ui, "Zeilen am Seitenende", |ui| fld!(ed, orphans, 2u8, |v| zeilen(ui, &mut v)));
                widgets::hint(ui, "Hurenkinder und Schusterjungen: 0 = aus.");
            });
        }
        3 => {
            widgets::group(ui, "Gliederung", |ui| {
                let mut items: Vec<(u8, String)> = vec![(0, "Textkörper".into())];
                items.extend((1..=10u8).map(|i| (i, format!("Ebene {i}"))));
                let it: Vec<(u8, &str)> = items.iter().map(|(k, l)| (*k, l.as_str())).collect();
                widgets::row(ui, "Gliederungsebene", |ui| fld!(ed, outline_level, 0u8, |v| widgets::combo(ui, "pd-ol", &mut v, &it)));
            });
            widgets::group(ui, "Liste", |ui| {
                widgets::row(ui, "Listenvorlage", |ui| fld!(ed, list, String::new(), |v| name_combo(ui, "pd-list", &mut v, &names.list, "Keine Liste")));
                if st.allow_restart {
                    widgets::check(ui, &mut st.restart, "Nummerierung neu beginnen");
                    if st.restart {
                        widgets::row(ui, "Beginnen mit", |ui| widgets::int(ui, &mut st.restart_val, 1..=9999).changed());
                    }
                }
            });
            widgets::group(ui, "Zeilennummerierung", |ui| {
                flag!(ui, ed, line_count, "In Zeilennummerierung einbeziehen");
                ui.add_enabled_ui(ed.cur.line_count != Some(false), |ui| {
                    fld!(ed, line_restart, 0u32, |v| {
                        let mut on = v > 0;
                        let mut ch = widgets::check(ui, &mut on, "Neu beginnen mit");
                        if ch {
                            v = if on { 1 } else { 0 };
                        }
                        if on {
                            let mut i = v.max(1) as i32;
                            widgets::row(ui, "Beginnen mit", |ui| {
                                if widgets::int(ui, &mut i, 1..=99999).changed() {
                                    v = i.max(1) as u32;
                                    ch = true;
                                }
                            });
                        }
                        ch
                    });
                });
            });
        }
        4 => tabs_card(ui, ed, st),
        5 => {
            widgets::group(ui, "Initialen", |ui| {
                fld!(ed, drop_cap, DropCap::default(), |v| {
                    let mut ch = false;
                    let mut on = v.lines >= 2;
                    if widgets::check(ui, &mut on, "Initialen anzeigen") {
                        v.lines = if on { 3 } else { 0 };
                        ch = true;
                    }
                    if v.lines >= 2 {
                        let mut n = v.chars as i32;
                        widgets::row(ui, "Zeichen", |ui| {
                            if widgets::int(ui, &mut n, 1..=9).changed() {
                                v.chars = n as u8;
                                ch = true;
                            }
                        });
                        let mut l = v.lines as i32;
                        widgets::row(ui, "Zeilen", |ui| {
                            if widgets::int(ui, &mut l, 2..=9).changed() {
                                v.lines = l as u8;
                                ch = true;
                            }
                        });
                        widgets::row(ui, "Abstand zum Text", |ui| ch |= widgets::len(ui, &mut v.gap, 0.0..=100.0).changed());
                        ch |= widgets::check(ui, &mut v.word, "Ganzes Wort");
                    }
                    ch
                });
                if ed.cur.drop_cap.is_some_and(|d| d.lines >= 2) {
                    widgets::row(ui, "Text", |ui| fld!(ed, drop_text, String::new(), |v| {
                        let ch = widgets::text(ui, &mut v, "Leer = erste Zeichen des Absatzes").changed();
                        if v.chars().count() > 20 {
                            v = v.chars().take(20).collect();
                        }
                        ch
                    }));
                    widgets::row(ui, "Zeichenvorlage", |ui| fld!(ed, drop_style, String::new(), |v| name_combo(ui, "pd-dcs", &mut v, &names.chr, "Keine")));
                    widgets::hint(ui, "Ein frei gewählter Text ersetzt nur die Anzeige der ersten Zeichen; der Absatztext bleibt unverändert. Die Zeichenvorlage (z. B. „Initialen“) gilt für den vergrößerten Text.");
                }
            });
        }
        6 => {
            fld!(ed, borders, Borders::default(), |v| widgets::borders_edit(ui, "pd-bord", &mut v, false));
            widgets::group(ui, "Benachbarte Absätze", |ui| {
                flag!(ui, ed, border_merge, "Mit nächstem Absatz verbinden");
                widgets::hint(ui, "Aufeinanderfolgende Absätze mit gleicher Umrandung und gleichen Einzügen bilden einen gemeinsamen Kasten. Ohne Haken bekommt der Absatz einen eigenen Kasten.");
            });
        }
        _ => {
            widgets::group(ui, "Hintergrund", |ui| {
                let none = owndraw_core::ownwrite::Fill::default();
                let mut f = owndraw_core::ownwrite::Fill::eff(ed.cur.bg.unwrap_or(0), ed.cur.fill.as_ref().unwrap_or(&none));
                if widgets::fill_edit(ui, "pd-fill", &mut f, &names.imgs) {
                    let (bg, fl) = f.store();
                    ed.cur.bg = Some(bg);
                    ed.set.bg = Some(bg);
                    ed.cur.fill = Some(fl.clone());
                    ed.set.fill = Some(fl);
                }
            });
        }
    }
    super::gap(ui);
    reset_btn(ui, ed, mask(card), reset);
}

/// Kleine Zahl in einem Bereich.
fn zahl(ui: &mut Ui, v: &mut u8, r: std::ops::RangeInclusive<i32>) -> bool {
    let mut i = *v as i32;
    let ch = widgets::int(ui, &mut i, r.clone()).changed();
    *v = i.clamp(*r.start(), *r.end()).clamp(0, 255) as u8;
    ch
}

/// Zeilenzahl (0 = aus).
fn zeilen(ui: &mut Ui, v: &mut u8) -> bool {
    let mut i = *v as i32;
    let ch = widgets::int(ui, &mut i, 0..=9).changed();
    *v = i as u8;
    ch
}

/// Vorschau eines Absatzformats: graue Balken davor und danach, der Absatz selbst in Akzentfarbe.
pub fn para_preview(ui: &mut Ui, p: &ParaProps) {
    let mut f = ParaFmt::default();
    f.apply(p);
    let (rect, pt) = widgets::preview(ui, vec2(ui.available_width(), 110.0));
    let inner = rect.shrink2(vec2(14.0, 8.0));
    let scale = (inner.width() / 400.0).clamp(0.3, 1.0);
    let (x0, x1) = (inner.left(), inner.right());
    let bar = |y: f32, xa: f32, xb: f32, col: egui::Color32| {
        if xb > xa {
            pt.rect_filled(Rect::from_min_max(pos2(xa, y), pos2(xb, y + 4.0)), 2.0, col);
        }
    };
    let grey = c(pal().line);
    let acc = c(pal().accent);
    let mut y = inner.top();
    for _ in 0..2 {
        bar(y, x0, x1, grey);
        y += 9.0;
    }
    y += (f.space_before * scale * 0.5).min(20.0);
    let (il, ir) = ((f.indent_left * scale * 0.5).min(inner.width() * 0.6), (f.indent_right * scale * 0.5).min(inner.width() * 0.6));
    if f.bg != 0 {
        pt.rect_filled(Rect::from_min_max(pos2(x0, y - 3.0), pos2(x1, y + 3.0 * 12.0 + 2.0)), 2.0, c(f.bg | 0xFF00_0000).gamma_multiply(0.5));
    }
    if f.borders.any() {
        pt.rect_stroke(Rect::from_min_max(pos2(x0, y - 3.0), pos2(x1, y + 3.0 * 12.0 + 2.0)), 0.0, Stroke::new(1.0, c(pal().text)), egui::StrokeKind::Inside);
    }
    for i in 0..3 {
        let first = i == 0;
        let (mut xa, mut xb) = (x0 + il + if first { (f.indent_first * scale * 0.5).clamp(-il, 200.0) } else { 0.0 }, x1 - ir);
        let full = i < 2;
        let wdt = xb - xa;
        if !full {
            xb = xa + wdt * 0.55;
        }
        match f.align {
            Align::Right if !full || f.align == Align::Right => {
                let d = (x1 - ir) - xb;
                xa += d;
                xb += d;
            }
            Align::Center => {
                let d = ((x1 - ir) - xb) / 2.0;
                xa += d;
                xb += d;
            }
            _ => {}
        }
        bar(y, xa, xb, acc);
        y += 12.0 * (match f.line_spacing {
            LineSpacing::Prop(x) => x,
            _ => 1.2,
        })
        .clamp(0.8, 2.5);
    }
    y += (f.space_after * scale * 0.5).min(20.0);
    for _ in 0..2 {
        if y + 4.0 < inner.bottom() + 6.0 {
            bar(y, x0, x1, grey);
        }
        y += 9.0;
    }
}

/// Dialog „Absatz“.
pub struct ParaDlg {
    ed: Ed<ParaProps>,
    names: Names,
    tab: usize,
    st: ParaState,
}

impl ParaDlg {
    /// Öffnet den Dialog mit dem Absatzformat der Auswahl.
    pub fn new(w: &Writer) -> Self {
        let st = ParaState { allow_restart: true, restart_val: 1, ..Default::default() };
        ParaDlg { ed: Ed::new(w.fmt().pa.clone()), names: Names::of(w), tab: 0, st }
    }
}

impl Dialog for ParaDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-para", "Absatz").width(dw(ctx, 620.0)).extra(&["Zurücksetzen"]).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &PARA_TABS);
            para_card(ui, self.tab, &mut self.ed, &self.names, &mut self.st, "Auf Vorlage zurücksetzen");
            ui.add_space(sp::M);
            let mut p = self.ed.cur.clone();
            p.apply(&self.ed.set);
            ui.label(egui::RichText::new("Vorschau").size(fs::SMALL).color(c(pal().dim)));
            para_preview(ui, &p);
        });
        match r {
            Done::Ok => {
                if !self.ed.unset.is_empty() {
                    w.unset_para(&self.ed.unset, sh.now);
                }
                if !self.ed.set.is_empty() {
                    let mut s = self.ed.set.clone();
                    if let Some(t) = &mut s.tabs {
                        t.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                    }
                    w.set_para(&s, sh.now);
                }
                if self.st.restart {
                    let (pos, v) = (w.cur, self.st.restart_val.max(1) as u32);
                    w.apply(sh.now, |d| lists::restart(d, pos, Some(v)));
                }
                false
            }
            Done::Cancel => false,
            Done::Extra(_) => {
                self.ed.reset();
                self.st.restart = false;
                true
            }
            Done::Open => true,
        }
    }
}

/// Zusammenfassung „enthält“ eines Absatz- und Zeichenformats in Worten.
pub fn summary(c: &owndraw_core::ownwrite::CharFmt, p: &ParaFmt) -> String {
    let al = match p.align {
        Align::Left => "linksbündig",
        Align::Center => "zentriert",
        Align::Right => "rechtsbündig",
        Align::Justify => "Blocksatz",
    };
    let mut s = format!("{}, {} pt", c.font, (c.size * 10.0).round() / 10.0);
    if c.bold {
        s.push_str(", fett");
    }
    if c.italic {
        s.push_str(", kursiv");
    }
    s.push_str(&format!(", {al}"));
    if p.space_before > 0.0 || p.space_after > 0.0 {
        s.push_str(&format!(", Abstand {}/{} pt", p.space_before.round(), p.space_after.round()));
    }
    if p.outline_level > 0 {
        s.push_str(&format!(", Gliederungsebene {}", p.outline_level));
    }
    if !p.list.is_empty() {
        s.push_str(&format!(", Liste „{}“", p.list));
    }
    s
}

