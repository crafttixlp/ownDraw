//! ODT lesen: Eigenschaften (`style:text-properties`, `style:paragraph-properties`, Umrandungen, Spalten, Listenebenen)
//! in die Eigenschaftstypen des Modells übersetzen. Reine Funktionen ohne Zustand.

use super::util::*;
use crate::ownwrite::fonts::Family;
use crate::ownwrite::props::*;
use std::collections::HashMap;

pub type N<'a> = roxmltree::Node<'a, 'a>;

/// Attributwert nach lokalem Namen (ohne Namensraum).
pub fn at<'a>(n: N<'a>, k: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == k).map(|a| a.value())
}

/// Lokaler Elementname.
pub fn ln<'a>(n: N<'a>) -> &'a str {
    n.tag_name().name()
}

/// Erstes Kindelement mit diesem lokalen Namen.
pub fn child<'a>(n: N<'a>, k: &str) -> Option<N<'a>> {
    n.children().find(|c| c.is_element() && ln(*c) == k)
}

/// Ganzzahl-Attribut.
pub fn at_u<T: std::str::FromStr>(n: N, k: &str) -> Option<T> {
    at(n, k).and_then(|v| v.trim().parse().ok())
}

/// Wahrheitswert-Attribut („true“/„false“).
pub fn at_b(n: N, k: &str) -> Option<bool> {
    at(n, k).map(|v| v.trim() == "true")
}

/// Länge in pt aus einem Attribut.
pub fn at_len(n: N, k: &str) -> Option<f32> {
    at(n, k).and_then(len_pt)
}

/// Quelle für Attribute: ein Element oder die zusammengefasste Kette aus Vorlage und Elternvorlagen.
pub trait Attrs {
    fn g(&self, k: &str) -> Option<&str>;
    fn gl(&self, k: &str) -> Option<f32> {
        self.g(k).and_then(len_pt)
    }
}

impl<'a> Attrs for N<'a> {
    fn g(&self, k: &str) -> Option<&str> {
        at(*self, k)
    }
}

/// Eigenschaftselemente einer Vorlagenkette (Wurzel zuerst); spätere Werte überschreiben frühere.
pub struct Chain<'a>(pub Vec<N<'a>>);

impl<'a> Attrs for Chain<'a> {
    fn g(&self, k: &str) -> Option<&str> {
        self.0.iter().rev().find_map(|n| at(*n, k))
    }
}

impl<'a> Chain<'a> {
    /// Letztes Kindelement dieses Namens in der Kette.
    pub fn child(&self, k: &str) -> Option<N<'a>> {
        self.0.iter().rev().find_map(|n| child(*n, k))
    }
}

/// Schriftname vereinheitlichen: bekannte Austauschnamen werden zum eigenen Namen („Liberation Serif“ → „OwnDraw Serif“).
pub fn canon_font(name: &str) -> String {
    let n = name.split(',').next().unwrap_or("").trim().trim_matches(|c| c == '\'' || c == '"').trim().to_string();
    for f in Family::ALL {
        if n.eq_ignore_ascii_case(f.export_name()) || n.eq_ignore_ascii_case(f.name()) {
            return f.name().to_string();
        }
    }
    n
}

/// BCP-47 aus `fo:language`/`fo:script`/`fo:country`.
fn lang_of(n: N) -> Option<String> {
    let l = at(n, "language")?;
    if l == "zxx" || l == "none" || l.is_empty() {
        return Some("zxx".into());
    }
    let mut s = l.to_string();
    if let Some(sc) = at(n, "script").filter(|c| !c.is_empty() && *c != "none") {
        s.push('-');
        s.push_str(sc);
    }
    if let Some(c) = at(n, "country").filter(|c| !c.is_empty() && *c != "none") {
        s.push('-');
        s.push_str(c);
    }
    Some(s)
}

fn line_kind(n: N, p: &str) -> Option<LineKind> {
    let style = at(n, &format!("text-{p}-style"));
    let ty = at(n, &format!("text-{p}-type"));
    let w = at(n, &format!("text-{p}-width"));
    if style.is_none() && ty.is_none() {
        return None;
    }
    if style == Some("none") || ty == Some("none") {
        return Some(LineKind::None);
    }
    let base = match style {
        Some("dotted") => LineKind::Dotted,
        Some("dash") | Some("long-dash") | Some("dot-dash") | Some("dot-dot-dash") => LineKind::Dash,
        Some("wave") => LineKind::Wave,
        _ => LineKind::Single,
    };
    if base == LineKind::Single {
        if ty == Some("double") {
            return Some(LineKind::Double);
        }
        if matches!(w, Some("bold") | Some("thick") | Some("bold-dotted") | Some("bold-dash")) {
            return Some(LineKind::Bold);
        }
    }
    Some(base)
}

fn line_color(n: N, p: &str) -> Option<u32> {
    match at(n, &format!("text-{p}-color")) {
        Some("font-color") => Some(0),
        Some(c) => color(c),
        None => None,
    }
}

/// `style:text-properties` → Zeicheneigenschaften. `fonts` bildet `style:font-name` auf die Schriftfamilie ab.
pub fn char_props(n: N, fonts: &HashMap<String, String>) -> CharProps {
    let mut c = CharProps::default();
    if let Some(f) = at(n, "font-name").map(|f| fonts.get(f).cloned().unwrap_or_else(|| f.to_string())).or_else(|| at(n, "font-family").map(str::to_string)) {
        // OpenType-Merkmale am Schriftnamen („Carlito:smcp&onum“)
        let (name, feats) = crate::ownwrite::otl::split_font(&f);
        let feats = crate::ownwrite::otl::parse(feats);
        let f = canon_font(name);
        if !f.is_empty() {
            c.font = Some(f);
        }
        if !feats.is_empty() {
            crate::ownwrite::otl::put_props(&mut c, &feats);
        }
    }
    if let Some(s) = at_len(n, "font-size") {
        if s > 0.0 {
            c.size = Some(s);
        }
    }
    if let Some(w) = at(n, "font-weight") {
        c.bold = Some(w == "bold" || w.parse::<u32>().is_ok_and(|v| v >= 600));
    }
    if let Some(s) = at(n, "font-style") {
        c.italic = Some(s == "italic" || s == "oblique");
    }
    c.underline = line_kind(n, "underline");
    c.underline_color = line_color(n, "underline");
    c.overline = line_kind(n, "overline");
    c.overline_color = line_color(n, "overline");
    c.strike_color = line_color(n, "line-through");
    c.strike = match (at(n, "text-line-through-style"), at(n, "text-line-through-type")) {
        (None, None) => None,
        (Some("none"), _) | (_, Some("none")) => Some(Strike::None),
        (st, ty) => {
            let txt = at(n, "text-line-through-text").unwrap_or("");
            Some(if txt.starts_with('/') {
                Strike::Slash
            } else if txt.starts_with('X') || txt.starts_with('x') {
                Strike::Cross
            } else if ty == Some("double") {
                Strike::Double
            } else if matches!(at(n, "text-line-through-width"), Some("bold") | Some("thick")) && st != Some("dotted") {
                Strike::Bold
            } else {
                Strike::Single
            })
        }
    };
    let modes: Vec<&str> = ["text-underline-mode", "text-overline-mode", "text-line-through-mode"].iter().filter_map(|k| at(n, k)).collect();
    if !modes.is_empty() {
        c.words_only = Some(modes.contains(&"skip-white-space"));
    }
    if at_b(n, "use-window-font-color") == Some(true) {
        c.color = Some(0);
    } else if let Some(v) = at(n, "color").and_then(color) {
        c.color = Some(v);
    }
    if let Some(v) = at(n, "background-color").and_then(color) {
        c.highlight = Some(v);
    }
    let variant = at(n, "font-variant");
    let tt = at(n, "text-transform");
    if variant.is_some() || tt.is_some() {
        c.caps = Some(if variant == Some("small-caps") {
            Caps::Small
        } else {
            match tt {
                Some("uppercase") => Caps::Upper,
                Some("lowercase") => Caps::Lower,
                Some("capitalize") => Caps::Title,
                _ => Caps::None,
            }
        });
    }
    if let Some(p) = at(n, "text-position") {
        let mut it = p.split_whitespace();
        let first = it.next().unwrap_or("");
        let (pos, raise) = match first {
            "super" => (VPos::Sup, 33.0),
            "sub" => (VPos::Sub, 33.0),
            f => match pct(f) {
                Some(v) if v > 0.0 => (VPos::Sup, v),
                Some(v) if v < 0.0 => (VPos::Sub, -v),
                _ => (VPos::Base, 33.0),
            },
        };
        c.pos = Some(pos);
        if pos != VPos::Base && (raise - 33.0).abs() > 0.01 {
            c.pos_raise = Some(raise);
        }
        if let Some(sc) = it.next().and_then(pct) {
            if pos != VPos::Base && (sc - 58.0).abs() > 0.01 && sc > 0.0 {
                c.pos_scale = Some(sc);
            }
        }
    }
    if let Some(s) = at(n, "text-scale").and_then(pct) {
        if s > 0.0 {
            c.scale_w = Some(s);
        }
    }
    if let Some(s) = at(n, "letter-spacing") {
        c.spacing = Some(if s == "normal" { 0.0 } else { len_pt(s).unwrap_or(0.0) });
    }
    if let Some(k) = at_b(n, "letter-kerning") {
        c.kerning = Some(k);
    }
    if let Some(s) = at(n, "text-shadow") {
        c.shadow = Some(s != "none");
    }
    if let Some(o) = at_b(n, "text-outline") {
        c.outline = Some(o);
    }
    if let Some(d) = at(n, "display") {
        c.hidden = Some(d == "none");
    }
    match at(n, "font-relief") {
        Some("embossed") => c.relief = Some(Relief::Raised),
        Some("engraved") => c.relief = Some(Relief::Engraved),
        Some("none") => c.relief = Some(Relief::None),
        _ => {}
    }
    if let Some(e) = at(n, "text-emphasize") {
        let mut it = e.split_whitespace();
        let kind = match it.next() {
            Some("dot") => Emphasis::Dot,
            Some("circle") => Emphasis::Circle,
            Some("disc") => Emphasis::Disc,
            Some("accent") => Emphasis::Accent,
            _ => Emphasis::None,
        };
        c.emphasis = Some(kind);
        if kind != Emphasis::None {
            c.emphasis_below = Some(it.next() == Some("below"));
        }
    }
    if let Some(b) = at_b(n, "text-blinking") {
        c.blink = Some(b);
    }
    if let Some(a) = at(n, "text-rotation-angle").and_then(|v| v.parse::<f32>().ok()) {
        let a = a.rem_euclid(360.0).round() as u16;
        c.rotate = Some(if a == 90 || a == 270 { a } else { 0 });
        if let Some(s) = at(n, "text-rotation-scale") {
            c.rotate_fit = Some(s == "line-height");
        }
    }
    if let Some(f) = at(n, "font-features") {
        let v = crate::ownwrite::otl::parse(f);
        let on = |k: &str| crate::ownwrite::otl::get(&v, k).is_some_and(|x| x > 0);
        c.feat_liga = Some(on("liga"));
        c.feat_frac = Some(on("frac"));
        c.feat_tabular = Some(on("tnum"));
        crate::ownwrite::otl::put_props(&mut c, &v);
    }
    if let Some(tc) = at(n, "text-combine") {
        let on = tc == "lines";
        c.two_lines = Some(on);
        if on {
            c.two_brackets = Some(match at(n, "text-combine-start-char") {
                Some("(") => 1,
                Some("[") => 2,
                Some("<") => 3,
                Some("{") => 4,
                _ => 0,
            });
        }
    }
    if let Some(b) = at(n, "border").and_then(border) {
        if b.visible() {
            c.char_border = Some(b);
            if let Some(p) = at_len(n, "padding") {
                c.char_border_pad = Some(p);
            }
            if let Some(sh) = at(n, "char-border-shadow") {
                let mut off = 0.0f32;
                for t in sh.split_whitespace() {
                    if let Some(col) = color(t) {
                        c.char_border_shadow_color = Some(col);
                    } else if let Some(l) = len_pt(t) {
                        off = off.max(l.abs());
                    }
                }
                if off > 0.0 {
                    c.char_border_shadow = Some(off.min(50.0));
                }
            }
        }
    }
    if let Some(t) = at(n, "char-transparency").and_then(pct) {
        c.transparency = Some(t.clamp(0.0, 100.0));
    }
    c.lang = lang_of(n);
    c
}

/// Eine Umrandungslinie („0.5pt solid #000000“, „none“).
pub fn border(s: &str) -> Option<Border> {
    let mut b = Border { w: -1.0, style: BorderStyle::Solid, color: 0xFF000000 };
    let mut any = false;
    for t in s.split_whitespace() {
        any = true;
        match t {
            "none" | "hidden" => return Some(Border::NONE),
            "solid" | "groove" | "ridge" | "inset" | "outset" => b.style = BorderStyle::Solid,
            "dotted" => b.style = BorderStyle::Dotted,
            "dashed" | "dash" => b.style = BorderStyle::Dashed,
            "double" => b.style = BorderStyle::Double,
            t => {
                if let Some(c) = color(t) {
                    b.color = if c == 0 { 0xFF000000 } else { c };
                } else if let Some(w) = len_pt(t) {
                    b.w = w;
                }
            }
        }
    }
    if !any {
        return None;
    }
    if b.w < 0.0 {
        b.w = 0.75;
    }
    Some(b)
}

/// Umrandung, Innenabstand und Schatten eines Kastens (`None`, wenn nichts davon angegeben ist).
pub fn borders(n: &dyn Attrs) -> Option<Borders> {
    let keys = ["border", "border-left", "border-right", "border-top", "border-bottom", "padding", "padding-left", "padding-right", "padding-top", "padding-bottom", "shadow"];
    if !keys.iter().any(|k| n.g(k).is_some()) {
        return None;
    }
    let mut b = Borders::default();
    if let Some(x) = n.g("border").and_then(border) {
        b.l = x;
        b.r = x;
        b.t = x;
        b.b = x;
    }
    for (k, side) in [("border-left", 0), ("border-right", 1), ("border-top", 2), ("border-bottom", 3)] {
        if let Some(x) = n.g(k).and_then(border) {
            match side {
                0 => b.l = x,
                1 => b.r = x,
                2 => b.t = x,
                _ => b.b = x,
            }
        }
    }
    if let Some(p) = n.gl("padding") {
        b.pad = [p; 4];
    }
    for (i, k) in ["padding-left", "padding-right", "padding-top", "padding-bottom"].iter().enumerate() {
        if let Some(p) = n.gl(k) {
            b.pad[i] = p;
        }
    }
    if let Some(s) = n.g("shadow") {
        if s != "none" {
            let mut off = 0.0f32;
            for t in s.split_whitespace() {
                if let Some(c) = color(t) {
                    b.shadow_color = c;
                } else if let Some(l) = len_pt(t) {
                    off = off.max(l.abs());
                }
            }
            b.shadow = off;
        }
    }
    Some(b)
}

/// Absatzeigenschaften; Silbentrennung steht in ODF bei den Zeicheneigenschaften (`text_n`).
pub fn para_props(n: N, text_n: Option<N>) -> ParaProps {
    let mut p = ParaProps::default();
    if let Some(a) = at(n, "text-align") {
        p.align = match a {
            "start" | "left" => Some(Align::Left),
            "end" | "right" => Some(Align::Right),
            "center" => Some(Align::Center),
            "justify" => Some(Align::Justify),
            _ => None,
        };
    }
    if let Some(wm) = at(n, "writing-mode") {
        p.dir = match wm {
            "rl-tb" | "rl" => Some(TextDir::Rtl),
            "lr-tb" | "lr" => Some(TextDir::Ltr),
            "tb-rl" | "tb-lr" | "tb" => Some(TextDir::Ttb),
            "page" => Some(TextDir::Inherit),
            _ => None,
        };
    }
    if let Some(m) = at_len(n, "margin") {
        p.indent_left = Some(m);
        p.indent_right = Some(m);
        p.space_before = Some(m);
        p.space_after = Some(m);
    }
    p.indent_left = at_len(n, "margin-left").or(p.indent_left);
    p.indent_right = at_len(n, "margin-right").or(p.indent_right);
    p.indent_first = at_len(n, "text-indent");
    p.space_before = at_len(n, "margin-top").or(p.space_before);
    p.space_after = at_len(n, "margin-bottom").or(p.space_after);
    if let Some(b) = at_b(n, "contextual-spacing") {
        p.no_space_same = Some(b);
    }
    if let Some(l) = at(n, "line-height") {
        if let Some(v) = pct(l) {
            p.line_spacing = Some(LineSpacing::Prop((v / 100.0).max(0.1)));
        } else if l == "normal" {
            p.line_spacing = Some(LineSpacing::Prop(1.0));
        } else if let Some(v) = len_pt(l) {
            p.line_spacing = Some(if v <= 0.0 { LineSpacing::Prop(1.0) } else { LineSpacing::Fixed(v) });
        }
    }
    if let Some(v) = at_len(n, "line-height-at-least").filter(|v| *v > 0.0) {
        p.line_spacing = Some(LineSpacing::AtLeast(v));
    }
    if let Some(v) = at_len(n, "line-spacing").filter(|v| *v > 0.0) {
        p.line_spacing = Some(LineSpacing::Leading(v));
    }
    if let Some(ts) = child(n, "tab-stops") {
        let mut tabs: Vec<Tab> = Vec::new();
        for t in ts.children().filter(|c| c.is_element() && ln(*c) == "tab-stop") {
            let pos = at_len(t, "position").unwrap_or(0.0);
            let kind = match at(t, "type") {
                Some("right") => TabKind::Right,
                Some("center") => TabKind::Center,
                Some("char") => TabKind::Decimal,
                _ => TabKind::Left,
            };
            let fill = at(t, "leader-text").and_then(|s| s.chars().next()).filter(|c| *c != ' ').or_else(|| match at(t, "leader-style") {
                Some("dotted") => Some('.'),
                Some("solid") => Some('_'),
                Some("dash") | Some("long-dash") => Some('-'),
                _ => None,
            });
            let dec = at(t, "char").and_then(|s| s.chars().next()).filter(|c| *c != '.' && kind == TabKind::Decimal);
            tabs.push(Tab { pos, kind, fill, dec });
        }
        tabs.sort_by(|a, b| a.pos.partial_cmp(&b.pos).unwrap_or(std::cmp::Ordering::Equal));
        p.tabs = Some(tabs);
    }
    if let Some(m) = at_b(n, "join-border") {
        p.border_merge = Some(m);
    }
    if let Some(k) = at(n, "keep-with-next") {
        p.keep_next = Some(k == "always");
    }
    if let Some(k) = at(n, "keep-together") {
        p.keep_together = Some(k == "always");
    }
    p.orphans = at_u::<u8>(n, "orphans");
    p.widows = at_u::<u8>(n, "widows");
    let brk = |v: &str| match v {
        "page" => Some(Break::Page),
        "column" => Some(Break::Column),
        "auto" => Some(Break::None),
        _ => None,
    };
    p.break_before = at(n, "break-before").and_then(brk);
    p.break_after = at(n, "break-after").and_then(brk);
    if let Some(pn) = at(n, "page-number") {
        p.page_number = Some(if pn == "auto" { 0 } else { pn.parse().unwrap_or(0) });
    }
    if let Some(t) = text_n {
        if let Some(h) = at_b(t, "hyphenate") {
            p.hyphenate = Some(h);
        }
        p.hyph_end = at_u::<u8>(t, "hyphenation-remain-char-count");
        p.hyph_start = at_u::<u8>(t, "hyphenation-push-char-count");
        p.hyph_no_caps = at_b(t, "hyphenation-no-caps");
        p.hyph_min_word = at_u::<u8>(t, "hyphenation-word-char-count");
    }
    p.align_last = at(n, "text-align-last").map(|v| match v {
        "center" => Align::Center,
        "justify" => Align::Justify,
        _ => Align::Left,
    });
    p.justify_single = at_b(n, "justify-single-word");
    p.indent_auto = at_b(n, "auto-text-indent");
    p.register = at_b(n, "register-true");
    p.snap_grid = at_b(n, "snap-to-layout-grid");
    p.line_count = at_b(n, "number-lines");
    p.line_restart = at_u::<u32>(n, "line-number");
    if let Some(v) = at(n, "hyphenation-ladder-count") {
        p.hyph_max = Some(if v == "no-limit" { 0 } else { v.parse::<u8>().unwrap_or(0) });
    }
    p.hyph_zone = at_len(n, "hyphenation-zone");
    if let Some(o) = at_u::<u8>(n, "default-outline-level") {
        p.outline_level = Some(o.min(10));
    }
    if let Some(bg) = at(n, "background-color").and_then(color) {
        p.bg = Some(bg);
    }
    if let Some(j) = at(n, "ow-fill") {
        p.fill = Some(fill_from(Some(j)));
    }
    p.borders = borders(&n);
    if let Some(d) = child(n, "drop-cap") {
        let lines = at_u::<u8>(d, "lines").unwrap_or(0);
        let (chars, word) = match at(d, "length") {
            Some("word") => (1, true),
            Some(v) => (v.parse().unwrap_or(1), false),
            None => (1, false),
        };
        p.drop_cap = Some(DropCap { lines: if lines <= 1 { 0 } else { lines }, chars, word, gap: at_len(d, "distance").unwrap_or(0.0) });
    }
    p
}

/// `style:columns` → Spalten.
pub fn columns(n: N) -> Columns {
    let mut c = Columns { n: at_u::<u8>(n, "column-count").unwrap_or(1).clamp(1, 20), ..Columns::default() };
    let cols: Vec<N> = n.children().filter(|x| x.is_element() && ln(*x) == "column").collect();
    if let Some(g) = at_len(n, "column-gap") {
        c.gap = g;
    } else if cols.len() >= 2 {
        c.gap = at_len(cols[0], "end-padding").unwrap_or(0.0) + at_len(cols[1], "start-padding").unwrap_or(0.0);
    }
    if let Some(s) = child(n, "column-sep") {
        let st = at(s, "style").unwrap_or("solid");
        let w = at_len(s, "width").unwrap_or(0.0);
        if let Some(h) = at(s, "height").and_then(pct) {
            c.sep_h = h.clamp(0.0, 100.0);
        }
        c.sep_pos = match at(s, "vertical-align") {
            Some("middle") => VAlign::Center,
            Some("bottom") => VAlign::Bottom,
            _ => VAlign::Top,
        };
        if st != "none" && w > 0.0 {
            c.sep = Border { w, style: match st { "dotted" => BorderStyle::Dotted, "dashed" | "dash" => BorderStyle::Dashed, _ => BorderStyle::Solid }, color: at(s, "color").and_then(color).unwrap_or(0xFF000000) };
        }
    }
    let rel: Vec<f32> = cols.iter().filter_map(|x| at(*x, "rel-width").and_then(|v| v.trim().trim_end_matches('*').parse::<f32>().ok())).collect();
    if rel.len() == cols.len() && cols.len() >= 2 && rel.len() == c.n as usize {
        let sum: f32 = rel.iter().sum();
        if sum > 0.0 && rel.iter().any(|r| (r - rel[0]).abs() > 0.5) {
            c.widths = rel.iter().map(|r| r / sum).collect();
        }
    }
    c
}

/// Eine Ebene einer Listenvorlage: (Ebene 1..=10, Werte, Name der Zeichenvorlage unübersetzt).
pub fn list_level(n: N) -> (usize, ListLevel, String) {
    let level = at_u::<usize>(n, "level").unwrap_or(1).clamp(1, 10);
    let mut l = ListLevel::default();
    let bullet = matches!(ln(n), "list-level-style-bullet" | "list-level-style-image");
    if bullet {
        l.kind = NumKind::Bullet(at(n, "bullet-char").and_then(|s| s.chars().next()).unwrap_or('•'));
        l.suffix = String::new();
        l.prefix = String::new();
    } else {
        l.kind = parse_num_format(at(n, "num-format").unwrap_or("1"));
        l.prefix = at(n, "num-prefix").unwrap_or("").to_string();
        l.suffix = at(n, "num-suffix").unwrap_or("").to_string();
        l.show_levels = at_u::<u8>(n, "display-levels").unwrap_or(1).clamp(1, 10);
        l.start = at_u::<u32>(n, "start-value").unwrap_or(1);
    }
    let cs = at(n, "style-name").unwrap_or("").to_string();
    if let Some(pp) = child(n, "list-level-properties") {
        if let Some(la) = child(pp, "list-level-label-alignment") {
            let ml = at_len(la, "margin-left").unwrap_or(0.0);
            let ti = at_len(la, "text-indent").unwrap_or(0.0);
            l.label_at = ml + ti;
            l.text_at = ml;
            if let Some(t) = at_len(la, "list-tab-stop-position").filter(|t| (*t - ml).abs() > 0.5) {
                l.tab_at = t;
            }
            l.follow = match at(la, "label-followed-by") {
                Some("space") => Follow::Space,
                Some("nothing") => Follow::Nothing,
                _ => Follow::Tab,
            };
        } else {
            let sb = at_len(pp, "space-before").unwrap_or(0.0);
            l.label_at = sb;
            l.text_at = sb + at_len(pp, "min-label-width").unwrap_or(0.0);
            l.follow = Follow::Tab;
        }
        l.align = match at(pp, "text-align") {
            Some("end") | Some("right") => Align::Right,
            Some("center") => Align::Center,
            _ => Align::Left,
        };
    }
    if let Some(tp) = child(n, "text-properties") {
        if let Some(c) = at(tp, "color").and_then(color) {
            l.color = c;
        }
        if let Some(p) = at(tp, "font-size").and_then(pct).filter(|p| *p > 0.0) {
            l.rel_size = p;
        }
    }
    (level, l, cs)
}

/// Form aus dem `draw:type` einer benutzerdefinierten Form (Namen aus ODF und OOXML).
pub fn shape_of(t: &str) -> ShapeKindName {
    let t = t.trim().to_ascii_lowercase();
    let t = t.strip_prefix("ooxml-").unwrap_or(&t).to_string();
    let k = match t.as_str() {
        "rectangle" | "rect" | "quadrat" => "rect",
        "round-rectangle" | "round-quadrate" | "roundrect" => "round",
        "ellipse" | "circle" => "ellipse",
        "isosceles-triangle" | "right-triangle" | "triangle" | "rttriangle" => "triangle",
        "diamond" => "diamond",
        "right-arrow" | "rightarrow" | "arrow" => "arrow",
        "left-arrow" | "leftarrow" => "arrowleft",
        "up-arrow" | "uparrow" => "arrowup",
        "down-arrow" | "downarrow" => "arrowdown",
        "left-right-arrow" | "leftrightarrow" => "doublearrow",
        "cloud" => "cloud",
        "heart" => "heart",
        "pentagon" | "regularpentagon" | "pentagon-right" => "pentagon",
        "hexagon" => "hexagon",
        "plus" | "mathplus" | "cross" => "plus",
        "left-bracket" | "bracket-pair" | "leftbracket" | "right-bracket" => "bracket",
        "left-brace" | "brace-pair" | "leftbrace" | "right-brace" => "brace",
        t if t.starts_with("star") => "star",
        t if t.contains("callout") => "callout",
        "line" => "line",
        _ => "rect",
    };
    ShapeKindName(k)
}

/// Form zu einem `draw:type` (Namen aus ODF und OOXML), auch die weiteren Formen aus `shapes.rs`.
pub fn shape_kind_of(t: &str) -> crate::ownwrite::model::ShapeKind {
    use crate::ownwrite::model::ShapeKind;
    let raw = t.trim();
    let name = raw.strip_prefix("ooxml-").unwrap_or(raw);
    if let Some(s) = crate::ownwrite::shapes::StdShape::by_ooxml(name) {
        // ältere Namen behalten ihre ursprüngliche Form (z. B. „star5“, „heart“)
        let old = shape_of(raw);
        if old.0 == "rect" || old.0 == "star" && name != "star5" || old.0 == "callout" && name != "wedgeRectCallout" || old.0 == "pentagon" && name == "homePlate" || old.0 == "triangle" && name == "rtTriangle" || old.0 == "round" && name != "roundRect" || old.0 == "arrow" && name != "rightArrow" || old.0 == "ellipse" && name == "donut" || old.0 == "doublearrow" && name == "upDownArrow" {
            return ShapeKind::Std(s);
        }
    }
    shape_of(raw).kind()
}

/// Name einer Form im Modell (kleingeschrieben wie in serde).
pub struct ShapeKindName(pub &'static str);

impl ShapeKindName {
    pub fn kind(&self) -> crate::ownwrite::model::ShapeKind {
        use crate::ownwrite::model::ShapeKind as S;
        S::ALL.iter().copied().find(|k| serde_json::to_value(k).ok().and_then(|v| v.as_str().map(|s| s == self.0)).unwrap_or(false)).unwrap_or(S::Rect)
    }
}
