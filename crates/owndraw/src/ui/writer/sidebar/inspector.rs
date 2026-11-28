//! Seitenleiste „Vorlageninspektor“: zeigt, woher jede Eigenschaft an der Schreibmarke kommt.
//!
//! Drei Hauptknoten: Absatz (direkte Formatierung, Kette der Absatzvorlagen), Zeichen (direkte Formatierung,
//! Zeichenvorlagen, Zeichenwerte der Absatzvorlagen) und Ergebnis (aufgelöste Werte). Was weiter oben in der Kette
//! neu gesetzt wird, erscheint grau und durchgestrichen. Bei direkter Formatierung setzt ein „x“ die Eigenschaft zurück.

use super::super::widgets::{self, Unit};
use super::super::{Cmd, Writer};
use crate::app::Shared;
use crate::style::{self, c, fs, pal, sp};
use egui::{pos2, vec2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Ui};
use owndraw_core::writer::props::TabKind;
use owndraw_core::writer::styleops::StyleKind;
use owndraw_core::writer::{nav, Align, Break, Caps, CharProps, LineKind, LineSpacing, ParaProps, Strike, VPos};

/// Zustand dieses Bereichs.
#[derive(Default)]
pub struct State {}

/// Eine Eigenschaft: Name, Anzeige des Werts (nur wenn gesetzt), Markierung des Felds zum Zurücksetzen.
struct F<P> {
    name: &'static str,
    get: fn(&P, Unit) -> Option<String>,
    mark: fn(&mut P),
}

/// Baut die Feldtabelle einer Eigenschaftsstruktur: `Name, Feld, |wert, einheit| Anzeige`.
macro_rules! fields {
    ($ty:ty; $( $name:expr, $f:ident, |$v:ident, $u:ident| $show:expr );* $(;)?) => {
        &[ $( F::<$ty> { name: $name, get: |p, $u| { let _ = $u; p.$f.as_ref().map(|$v| $show) }, mark: |p| p.$f = Some(Default::default()) } ),* ]
    };
}

fn yn(b: &bool) -> String {
    if *b { "ja" } else { "nein" }.into()
}

/// Zahl mit deutschem Komma, ohne überflüssige Nullen.
fn num(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
}

fn pt(v: &f32) -> String {
    format!("{} pt", num(*v))
}

fn pct(v: &f32) -> String {
    format!("{} %", num(*v))
}

/// Farbe als „#RRGGBB“ (0 oder durchsichtig: Text `none`).
fn color(v: &u32, none: &str) -> String {
    if v >> 24 == 0 { none.into() } else { format!("#{:06X}", v & 0xFFFFFF) }
}

fn line(k: &LineKind) -> String {
    match k {
        LineKind::None => "keine",
        LineKind::Single => "einfach",
        LineKind::Double => "doppelt",
        LineKind::Bold => "fett",
        LineKind::Dotted => "gepunktet",
        LineKind::Dash => "gestrichelt",
        LineKind::Wave => "wellig",
    }
    .into()
}

fn brk(b: &Break) -> String {
    match b {
        Break::None => "keiner",
        Break::Page => "Seite",
        Break::Column => "Spalte",
    }
    .into()
}

const CHAR_FIELDS: &[F<CharProps>] = fields![CharProps;
    "Schrift", font, |v, _u| v.clone();
    "Schriftgröße", size, |v, _u| pt(v);
    "Fett", bold, |v, _u| yn(v);
    "Kursiv", italic, |v, _u| yn(v);
    "Unterstreichung", underline, |v, _u| line(v);
    "Farbe der Unterstreichung", underline_color, |v, _u| color(v, "wie Text");
    "Überstreichung", overline, |v, _u| line(v);
    "Durchstreichung", strike, |v, _u| match v {
        Strike::None => "keine", Strike::Single => "einfach", Strike::Double => "doppelt", Strike::Bold => "fett", Strike::Slash => "Schrägstrich", Strike::Cross => "Kreuz",
    }.into();
    "Nur Wörter streichen", words_only, |v, _u| yn(v);
    "Schriftfarbe", color, |v, _u| color(v, "automatisch");
    "Hervorhebung", highlight, |v, _u| color(v, "keine");
    "Großschreibung", caps, |v, _u| match v {
        Caps::None => "normal", Caps::Upper => "GROSS", Caps::Lower => "klein", Caps::Title => "Wortanfänge", Caps::Small => "Kapitälchen",
    }.into();
    "Hoch-/Tiefstellung", pos, |v, _u| match v { VPos::Base => "normal", VPos::Sup => "hochgestellt", VPos::Sub => "tiefgestellt" }.into();
    "Hoch-/Tiefstellung um", pos_raise, |v, _u| pct(v);
    "Größe beim Hoch-/Tiefstellen", pos_scale, |v, _u| pct(v);
    "Zeichenbreite", scale_w, |v, _u| pct(v);
    "Zeichenabstand", spacing, |v, _u| pt(v);
    "Kerning", kerning, |v, _u| yn(v);
    "Schatten", shadow, |v, _u| yn(v);
    "Kontur", outline, |v, _u| yn(v);
    "Ausgeblendet", hidden, |v, _u| yn(v);
    "Sprache", lang, |v, _u| if v.is_empty() { "automatisch".into() } else if v == "zxx" { "keine Prüfung".to_string() } else { v.clone() };
];

const PARA_FIELDS: &[F<ParaProps>] = fields![ParaProps;
    "Ausrichtung", align, |v, _u| match v { Align::Left => "links", Align::Center => "zentriert", Align::Right => "rechts", Align::Justify => "Blocksatz" }.into();
    "Einzug links", indent_left, |v, u| widgets::fmt_len(*v, u);
    "Einzug rechts", indent_right, |v, u| widgets::fmt_len(*v, u);
    "Einzug erste Zeile", indent_first, |v, u| widgets::fmt_len(*v, u);
    "Abstand über Absatz", space_before, |v, u| widgets::fmt_len(*v, u);
    "Abstand unter Absatz", space_after, |v, u| widgets::fmt_len(*v, u);
    "Kein Abstand zu gleicher Vorlage", no_space_same, |v, _u| yn(v);
    "Zeilenabstand", line_spacing, |v, u| match v {
        LineSpacing::Prop(f) => format!("{} %", num(f * 100.0)),
        LineSpacing::AtLeast(x) => format!("mindestens {}", widgets::fmt_len(*x, u)),
        LineSpacing::Leading(x) => format!("Durchschuss {}", widgets::fmt_len(*x, u)),
        LineSpacing::Fixed(x) => format!("fest {}", widgets::fmt_len(*x, u)),
    };
    "Tabulatoren", tabs, |v, u| {
        if v.is_empty() {
            "keine".to_string()
        } else {
            let k = |t: &TabKind| match t { TabKind::Left => "links", TabKind::Right => "rechts", TabKind::Center => "mittig", TabKind::Decimal => "Dezimal" };
            let mut s: Vec<String> = v.iter().take(3).map(|t| format!("{} {}", widgets::fmt_len(t.pos, u), k(&t.kind))).collect();
            if v.len() > 3 {
                s.push(format!("+{}", v.len() - 3));
            }
            s.join(", ")
        }
    };
    "Mit nächstem Absatz", keep_next, |v, _u| yn(v);
    "Absatz nicht trennen", keep_together, |v, _u| yn(v);
    "Schusterjungen (Zeilen)", orphans, |v, _u| v.to_string();
    "Hurenkinder (Zeilen)", widows, |v, _u| v.to_string();
    "Umbruch davor", break_before, |v, _u| brk(v);
    "Umbruch danach", break_after, |v, _u| brk(v);
    "Seitenvorlage beim Umbruch", page_style, |v, _u| if v.is_empty() { "keine".to_string() } else { v.clone() };
    "Neue Seitennummer", page_number, |v, _u| if *v == 0 { "fortlaufend".to_string() } else { v.to_string() };
    "Silbentrennung", hyphenate, |v, _u| yn(v);
    "Gliederungsebene", outline_level, |v, _u| if *v == 0 { "Textkörper".to_string() } else { v.to_string() };
    "Hintergrund", bg, |v, _u| color(v, "keiner");
    "Umrandung", borders, |v, u| {
        if v.any() {
            let mut s: Vec<&str> = Vec::new();
            for (b, n) in [(&v.t, "oben"), (&v.b, "unten"), (&v.l, "links"), (&v.r, "rechts")] {
                if b.visible() {
                    s.push(n);
                }
            }
            let w = [v.t, v.b, v.l, v.r].iter().find(|b| b.visible()).map_or(0.0, |b| b.w);
            format!("{}, {}", s.join("/"), widgets::fmt_len(w, u))
        } else {
            "keine".to_string()
        }
    };
    "Initiale", drop_cap, |v, _u| if v.lines > 1 { format!("{} Zeilen", v.lines) } else { "aus".to_string() };
    "Liste", list, |v, _u| if v.is_empty() { "keine".to_string() } else { v.clone() };
];

/// Aktion aus dem Inspektor (nach dem Zeichnen ausgeführt).
enum Act {
    UnsetPara(fn(&mut ParaProps)),
    UnsetChar(fn(&mut CharProps)),
    Edit(StyleKind, String),
}

/// Zeile „Name … Wert“; `over` = überschrieben (grau, durchgestrichen); `x` = Knopf zum Zurücksetzen. true, wenn „x“ geklickt.
fn row(ui: &mut Ui, name: &str, val: &str, over: bool, x: bool) -> bool {
    let p = pal();
    let h = if x { 28.0 } else { 24.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let xw = if x { 28.0 } else { 0.0 };
    let colw = ((rect.width() - xw) * 0.46).floor();
    let font = FontId::proportional(fs::SMALL);
    let (cn, cv) = (c(if over { p.disabled } else { p.dim }), c(if over { p.disabled } else { p.text }));
    let y = rect.center().y;
    let strike = Stroke::new(1.0, cn);
    // Name
    let g = ui.painter().layout_no_wrap(name.to_string(), font.clone(), cn);
    let nw = g.size().x.min(colw - 6.0);
    ui.painter().with_clip_rect(Rect::from_min_size(rect.min, vec2(colw - 6.0, h))).galley(pos2(rect.left() + 2.0, y - g.size().y / 2.0), g, cn);
    if over {
        ui.painter().line_segment([pos2(rect.left() + 2.0, y), pos2(rect.left() + 2.0 + nw, y)], strike);
    }
    // Wert (Farbfeld vor „#RRGGBB“)
    let mut vx = rect.left() + colw;
    if val.len() == 7 && val.starts_with('#') {
        if let Ok(rgb) = u32::from_str_radix(&val[1..], 16) {
            let sw = Rect::from_center_size(pos2(vx + 7.0, y), vec2(14.0, 14.0));
            ui.painter().rect_filled(sw, CornerRadius::same(3), Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8));
            ui.painter().rect_stroke(sw, CornerRadius::same(3), Stroke::new(1.0, c(p.line)), egui::StrokeKind::Inside);
            vx += 20.0;
        }
    }
    let vr = Rect::from_min_max(pos2(vx, rect.top()), pos2(rect.right() - xw, rect.bottom()));
    let g = ui.painter().layout_no_wrap(val.to_string(), font, cv);
    let vw = g.size().x.min(vr.width());
    ui.painter().with_clip_rect(vr).galley(pos2(vx, y - g.size().y / 2.0), g, cv);
    if over {
        ui.painter().line_segment([pos2(vx, y), pos2(vx + vw, y)], Stroke::new(1.0, cv));
    }
    let hover_id = ui.make_persistent_id(("w-insp-row", name, rect.top() as i32));
    ui.interact(Rect::from_min_max(rect.min, pos2(rect.right() - xw, rect.bottom())), hover_id, Sense::hover()).on_hover_text(format!("{name}: {val}"));
    if !x {
        return false;
    }
    let xr = Rect::from_min_size(pos2(rect.right() - 28.0, rect.top()), vec2(28.0, 28.0));
    let r = ui.interact(xr, hover_id.with("x"), Sense::click());
    style::btn_bg(ui, xr.shrink(2.0), &r, false);
    let k = Rect::from_center_size(xr.center(), vec2(9.0, 9.0));
    let col = c(if r.hovered() { p.danger_text } else { p.dim });
    ui.painter().line_segment([k.left_top(), k.right_bottom()], Stroke::new(1.5, col));
    ui.painter().line_segment([k.right_top(), k.left_bottom()], Stroke::new(1.5, col));
    r.on_hover_text("Diese Eigenschaft zurücksetzen").clicked()
}

/// Zeigt alle in `p` gesetzten Felder; `seen` merkt Felder, die weiter oben schon gesetzt waren (dann überschrieben).
/// Liefert das angeklickte „x“ (Index in `table`).
fn rows<P>(ui: &mut Ui, table: &[F<P>], p: &P, unit: Unit, seen: &mut [bool], resettable: bool) -> Option<usize> {
    let mut hit = None;
    let mut any = false;
    for (i, f) in table.iter().enumerate() {
        let Some(v) = (f.get)(p, unit) else { continue };
        any = true;
        if row(ui, f.name, &v, seen[i], resettable) {
            hit = Some(i);
        }
        seen[i] = true;
    }
    if !any {
        widgets::hint(ui, "Nichts gesetzt.");
    }
    hit
}

/// Kleine Zwischenüberschrift.
fn caption(ui: &mut Ui, text: &str) {
    ui.add_space(sp::XS);
    ui.label(egui::RichText::new(text).size(fs::SMALL).strong().color(c(pal().dim)));
}

/// Vorlagenname als Knopf (öffnet „Vorlage bearbeiten“) mit Art rechts. true bei Klick.
fn style_link(ui: &mut Ui, name: &str, what: &str) -> bool {
    let p = pal();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let r = ui.interact(rect, ui.make_persistent_id(("w-insp-style", name, what)), Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), c(p.hover));
    }
    let g = ui.painter().layout_no_wrap(what.to_string(), FontId::proportional(fs::CAPTION), c(p.dim));
    ui.painter().galley(pos2(rect.right() - 4.0 - g.size().x, rect.center().y - g.size().y / 2.0), g.clone(), c(p.dim));
    let clip = Rect::from_min_max(rect.min, pos2(rect.right() - g.size().x - 10.0, rect.bottom()));
    ui.painter().with_clip_rect(clip).text(pos2(rect.left() + 4.0, rect.center().y), egui::Align2::LEFT_CENTER, name, FontId::proportional(fs::BODY), c(p.accent));
    r.on_hover_text("Vorlage bearbeiten").clicked()
}

/// Knoten der obersten Ebene (aufklappbar, 28 pt hoch).
fn node<R>(ui: &mut Ui, title: &str, open: bool, body: impl FnOnce(&mut Ui) -> R) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 28.0;
        egui::CollapsingHeader::new(egui::RichText::new(title).size(fs::SECTION).strong()).id_salt(("w-insp", title)).default_open(open).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            body(ui)
        });
    });
}

/// Inhalt des Bereichs (steht in einer senkrechten ScrollArea, Breite = verfügbare Breite).
pub fn show(w: &mut Writer, ui: &mut egui::Ui, sh: &mut Shared) {
    let ctx = ui.ctx().clone();
    let unit = widgets::unit(&ctx);
    let ro = w.read_only();
    let pos = nav::fix_pos(&w.d, w.cur);
    let mut act: Option<Act> = None;
    {
        let d = &w.d;
        let Some(para) = d.para(pos) else {
            widgets::hint(ui, "Setze die Schreibmarke in einen Text, um zu sehen, woher die Formatierung kommt.");
            return;
        };
        let attr = para.attr_at(pos.o);
        let st = &d.styles;
        // Ketten (aktuelle → Eltern), mit Zyklenschutz
        let mut pchain = Vec::new();
        let mut cur = para.style.as_str();
        while let Some(s) = st.para_style(cur) {
            if pchain.len() > 32 || pchain.iter().any(|x: &&owndraw_core::writer::style::ParaStyle| x.name == s.name) {
                break;
            }
            pchain.push(s);
            if s.parent.is_empty() {
                break;
            }
            cur = &s.parent;
        }
        let mut cchain = Vec::new();
        let mut cur = attr.cs.as_str();
        while let Some(s) = st.char_style(cur) {
            if cchain.len() > 32 || cchain.iter().any(|x: &&owndraw_core::writer::style::CharStyle| x.name == s.name) {
                break;
            }
            cchain.push(s);
            if s.parent.is_empty() {
                break;
            }
            cur = &s.parent;
        }
        let link = (!attr.link.is_empty()).then(|| st.char_style("Internetverknüpfung")).flatten();

        node(ui, "Absatz", true, |ui| {
            let mut seen = vec![false; PARA_FIELDS.len()];
            caption(ui, "Direkte Formatierung");
            if let Some(i) = rows(ui, PARA_FIELDS, &para.p, unit, &mut seen, !ro) {
                act = Some(Act::UnsetPara(PARA_FIELDS[i].mark));
            }
            if pchain.is_empty() {
                widgets::hint(ui, "Die Absatzvorlage dieses Absatzes gibt es nicht (mehr).");
            }
            for s in &pchain {
                if style_link(ui, &s.name, "Absatzvorlage") {
                    act = Some(Act::Edit(StyleKind::Para, s.name.clone()));
                }
                rows(ui, PARA_FIELDS, &s.p, unit, &mut seen, false);
            }
        });
        node(ui, "Zeichen", true, |ui| {
            let mut seen = vec![false; CHAR_FIELDS.len()];
            caption(ui, "Direkte Formatierung");
            if let Some(i) = rows(ui, CHAR_FIELDS, &attr.p, unit, &mut seen, !ro) {
                act = Some(Act::UnsetChar(CHAR_FIELDS[i].mark));
            }
            for s in &cchain {
                if style_link(ui, &s.name, "Zeichenvorlage") {
                    act = Some(Act::Edit(StyleKind::Char, s.name.clone()));
                }
                rows(ui, CHAR_FIELDS, &s.c, unit, &mut seen, false);
            }
            if let Some(s) = link {
                if style_link(ui, &s.name, "Zeichenvorlage") {
                    act = Some(Act::Edit(StyleKind::Char, s.name.clone()));
                }
                rows(ui, CHAR_FIELDS, &s.c, unit, &mut seen, false);
            }
            for s in &pchain {
                if style_link(ui, &s.name, "Absatzvorlage") {
                    act = Some(Act::Edit(StyleKind::Para, s.name.clone()));
                }
                rows(ui, CHAR_FIELDS, &s.c, unit, &mut seen, false);
            }
        });
        node(ui, "Ergebnis", false, |ui| {
            caption(ui, "Absatz");
            let mut none = vec![false; PARA_FIELDS.len()];
            rows(ui, PARA_FIELDS, &st.para_fmt(para).to_props(), unit, &mut none, false);
            caption(ui, "Zeichen");
            let mut none = vec![false; CHAR_FIELDS.len()];
            rows(ui, CHAR_FIELDS, &st.char_fmt(&para.style, &attr).to_props(), unit, &mut none, false);
        });
    }
    match act {
        Some(Act::UnsetPara(mark)) => {
            let mut p = ParaProps::default();
            mark(&mut p);
            w.unset_para(&p, sh.now);
        }
        Some(Act::UnsetChar(mark)) => {
            let mut p = CharProps::default();
            mark(&mut p);
            w.unset_char(&p, sh.now);
        }
        Some(Act::Edit(kind, name)) => {
            w.side.styles.target = Some((kind, name));
            w.run(Cmd::EditStyle, sh, &ctx);
        }
        None => {}
    }
}
