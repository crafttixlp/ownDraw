//! ODT schreiben, Teil 1: Eigenschaften als XML (Zeichen, Absatz, Umrandung, Spalten, Listen, Seitenvorlagen),
//! Zähler für automatische Vorlagen, Schriftverzeichnis.

use super::util::*;
use crate::ownwrite::fonts;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use std::collections::{BTreeSet, HashMap};

/// Namensräume für alle XML-Dateien des Pakets.
pub const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:number="urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" xmlns:od="urn:owndraw:writer:1.0""#;

/// Verwendete Schriften (Austauschnamen) für `office:font-face-decls`.
#[derive(Default)]
pub struct Fonts(pub BTreeSet<String>);

impl Fonts {
    /// Austauschname der Schrift (z. B. „Liberation Sans“) und merkt ihn für die Schriftliste vor.
    pub fn use_font(&mut self, name: &str) -> String {
        let e = fonts::family_of(name).export_name().to_string();
        self.0.insert(e.clone());
        e
    }
    /// `office:font-face-decls`.
    pub fn decls(&self) -> String {
        let mut o = String::from("<office:font-face-decls>");
        for f in &self.0 {
            let generic = match crate::ownwrite::otl::split_font(f).0 {
                "Liberation Sans" | "Carlito" => "swiss",
                "Liberation Mono" => "modern",
                _ => "roman",
            };
            let pitch = if crate::ownwrite::otl::split_font(f).0 == "Liberation Mono" { "fixed" } else { "variable" };
            let fe = super::util::esc(f);
            o.push_str(&format!("<style:font-face style:name=\"{fe}\" svg:font-family=\"'{fe}'\" style:font-family-generic=\"{generic}\" style:font-pitch=\"{pitch}\"/>"));
        }
        o.push_str("</office:font-face-decls>");
        o
    }
}

/// Automatische Vorlagen einer XML-Datei (content.xml oder styles.xml).
#[derive(Default)]
pub struct Auto {
    pub items: Vec<String>,
    map: HashMap<String, String>,
    counters: HashMap<String, usize>,
    pub data: HashMap<(String, bool), String>,
}

impl Auto {
    /// Legt eine automatische Vorlage an (oder findet die gleiche) und liefert ihren Namen.
    pub fn get(&mut self, prefix: &str, family: &str, parent: &str, attrs: &str, inner: &str) -> String {
        let key = format!("{family}|{parent}|{attrs}|{inner}");
        if let Some(n) = self.map.get(&key) {
            return n.clone();
        }
        let c = self.counters.entry(prefix.to_string()).or_insert(0);
        *c += 1;
        let name = format!("{prefix}{c}");
        let par = if parent.is_empty() { String::new() } else { format!(" style:parent-style-name=\"{}\"", esc(parent)) };
        let body = if inner.is_empty() { format!("<style:style style:name=\"{name}\" style:family=\"{family}\"{par}{attrs}/>") } else { format!("<style:style style:name=\"{name}\" style:family=\"{family}\"{par}{attrs}>{inner}</style:style>") };
        self.items.push(body);
        self.map.insert(key, name.clone());
        name
    }
    /// Neuer fortlaufender Name (für Listen, Datumsformate).
    pub fn next_name(&mut self, prefix: &str) -> String {
        let c = self.counters.entry(prefix.to_string()).or_insert(0);
        *c += 1;
        format!("{prefix}{c}")
    }
    /// Name des Datums-/Zeitformats für `fmt` (legt es beim ersten Gebrauch an).
    pub fn data_style(&mut self, fmt: &str, time: bool) -> String {
        if let Some(n) = self.data.get(&(fmt.to_string(), time)) {
            return n.clone();
        }
        let name = self.next_name("N");
        self.items.push(data_style_xml(&name, fmt, time));
        self.data.insert((fmt.to_string(), time), name.clone());
        name
    }
}

/// ODT-Standardname (kodiert) einer Vorlage.
pub fn odf_name(f: Fam, ours: &str) -> String {
    match de_to_std(f, ours) {
        Some(en) => enc_name(&en),
        None => enc_name(ours),
    }
}

/// Anzeigename als Attribut, wenn er vom kodierten Namen abweicht.
pub fn display_attr(f: Fam, ours: &str) -> String {
    if odf_name(f, ours) != ours {
        format!(" style:display-name=\"{}\"", esc(ours))
    } else {
        String::new()
    }
}

fn a(k: &str, v: &str) -> String {
    format!(" {k}=\"{}\"", esc(v))
}

fn line_attrs(p: &str, k: Option<LineKind>, col: Option<u32>) -> String {
    let mut o = String::new();
    if let Some(k) = k {
        let (style, ty, w) = match k {
            LineKind::None => ("none", "none", "auto"),
            LineKind::Single => ("solid", "single", "auto"),
            LineKind::Double => ("solid", "double", "auto"),
            LineKind::Bold => ("solid", "single", "bold"),
            LineKind::Dotted => ("dotted", "single", "auto"),
            LineKind::Dash => ("dash", "single", "auto"),
            LineKind::Wave => ("wave", "single", "auto"),
        };
        o.push_str(&a(&format!("style:text-{p}-style"), style));
        o.push_str(&a(&format!("style:text-{p}-type"), ty));
        o.push_str(&a(&format!("style:text-{p}-width"), w));
    }
    if let Some(c) = col {
        o.push_str(&a(&format!("style:text-{p}-color"), &if c == 0 { "font-color".to_string() } else { hex(c) }));
    }
    o
}

/// BCP-47 → (Sprache, Schrift, Land).
fn lang_parts(l: &str) -> (String, Option<String>, Option<String>) {
    let mut it = l.split(['-', '_']);
    let lang = it.next().unwrap_or("").to_string();
    let (mut script, mut country) = (None, None);
    for p in it {
        if p.len() == 4 && p.chars().all(|c| c.is_ascii_alphabetic()) {
            script = Some(p.to_string());
        } else if p.len() == 2 || p.len() == 3 {
            country = Some(p.to_string());
        }
    }
    (lang, script, country)
}

/// Attribute von `style:text-properties` (ohne Silbentrennung).
pub fn char_attrs(c: &CharProps, f: &mut Fonts) -> String {
    let mut o = String::new();
    if let Some(n) = &c.font {
        let mut e = f.use_font(n);
        // OpenType-Merkmale am Schriftnamen („Carlito:smcp&onum“, wie es andere Textverarbeitungen lesen)
        let feats = crate::ownwrite::otl::format(&crate::ownwrite::otl::of_props(c).into_iter().filter(|x| x.val > 0).collect::<Vec<_>>());
        if !feats.is_empty() {
            e = format!("{e}:{feats}");
            f.0.insert(e.clone());
        }
        o.push_str(&a("style:font-name", &e));
        o.push_str(&a("fo:font-family", &format!("'{e}'")));
    }
    if let Some(s) = c.size {
        o.push_str(&a("fo:font-size", &pts(s)));
    }
    if let Some(b) = c.bold {
        o.push_str(&a("fo:font-weight", if b { "bold" } else { "normal" }));
    }
    if let Some(i) = c.italic {
        o.push_str(&a("fo:font-style", if i { "italic" } else { "normal" }));
    }
    o.push_str(&line_attrs("underline", c.underline, c.underline_color));
    o.push_str(&line_attrs("overline", c.overline, c.overline_color));
    if let Some(s) = c.strike {
        let (style, ty, w, txt) = match s {
            Strike::None => ("none", "none", "auto", ""),
            Strike::Single => ("solid", "single", "auto", ""),
            Strike::Double => ("solid", "double", "auto", ""),
            Strike::Bold => ("solid", "single", "bold", ""),
            Strike::Slash => ("solid", "single", "auto", "/"),
            Strike::Cross => ("solid", "single", "auto", "X"),
        };
        o.push_str(&a("style:text-line-through-style", style));
        o.push_str(&a("style:text-line-through-type", ty));
        o.push_str(&a("style:text-line-through-width", w));
        if !txt.is_empty() {
            o.push_str(&a("style:text-line-through-text", txt));
        }
    }
    if let Some(w) = c.words_only {
        let m = if w { "skip-white-space" } else { "continuous" };
        for k in ["underline", "overline", "line-through"] {
            o.push_str(&a(&format!("style:text-{k}-mode"), m));
        }
    }
    if let Some(col) = c.color {
        if col == 0 {
            o.push_str(&a("style:use-window-font-color", "true"));
        } else {
            o.push_str(&a("fo:color", &hex(col)));
        }
    }
    if let Some(h) = c.highlight {
        o.push_str(&a("fo:background-color", &if h == 0 { "transparent".to_string() } else { hex(h) }));
    }
    if let Some(cp) = c.caps {
        let (tt, fv) = match cp {
            Caps::None => ("none", "normal"),
            Caps::Upper => ("uppercase", "normal"),
            Caps::Lower => ("lowercase", "normal"),
            Caps::Title => ("capitalize", "normal"),
            Caps::Small => ("none", "small-caps"),
        };
        o.push_str(&a("fo:text-transform", tt));
        o.push_str(&a("fo:font-variant", fv));
    }
    if let Some(p) = c.pos {
        let raise = c.pos_raise.unwrap_or(33.0);
        let scale = c.pos_scale.unwrap_or(58.0);
        o.push_str(&a(
            "style:text-position",
            &match p {
                VPos::Base => "0% 100%".to_string(),
                VPos::Sup => format!("{}% {}%", num(raise, 2), num(scale, 2)),
                VPos::Sub => format!("-{}% {}%", num(raise, 2), num(scale, 2)),
            },
        ));
    }
    if let Some(s) = c.scale_w {
        o.push_str(&a("style:text-scale", &format!("{}%", num(s, 2))));
    }
    if let Some(s) = c.spacing {
        o.push_str(&a("fo:letter-spacing", &pts(s)));
    }
    if let Some(k) = c.kerning {
        o.push_str(&a("style:letter-kerning", if k { "true" } else { "false" }));
    }
    if let Some(s) = c.shadow {
        o.push_str(&a("fo:text-shadow", if s { "1pt 1pt" } else { "none" }));
    }
    if let Some(s) = c.outline {
        o.push_str(&a("style:text-outline", if s { "true" } else { "false" }));
    }
    if let Some(h) = c.hidden {
        o.push_str(&a("text:display", if h { "none" } else { "true" }));
    }
    if let Some(col) = c.strike_color {
        o.push_str(&a("style:text-line-through-color", &if col == 0 { "font-color".to_string() } else { hex(col) }));
    }
    if let Some(r) = c.relief {
        o.push_str(&a("style:font-relief", match r {
            Relief::None => "none",
            Relief::Raised => "embossed",
            Relief::Engraved => "engraved",
        }));
    }
    if c.emphasis.is_some() || c.emphasis_below.is_some() {
        let e = match c.emphasis.unwrap_or(Emphasis::None) {
            Emphasis::None => "none",
            Emphasis::Dot => "dot",
            Emphasis::Circle => "circle",
            Emphasis::Disc => "disc",
            Emphasis::Accent => "accent",
        };
        let v = if e == "none" { "none".to_string() } else { format!("{e} {}", if c.emphasis_below == Some(true) { "below" } else { "above" }) };
        o.push_str(&a("style:text-emphasize", &v));
    }
    if let Some(b) = c.blink {
        o.push_str(&a("style:text-blinking", if b { "true" } else { "false" }));
    }
    if let Some(r) = c.rotate {
        o.push_str(&a("style:text-rotation-angle", &r.to_string()));
        if let Some(fit) = c.rotate_fit {
            o.push_str(&a("style:text-rotation-scale", if fit { "line-height" } else { "fixed" }));
        }
    }
    if c.feat_liga.is_some() || c.feat_frac.is_some() || c.feat_tabular.is_some() || c.font_features.is_some() {
        // Erweiterung: „Merkmale…“ als OpenType-Kennungen („liga,smcp,salt=2,dlig=0“); dazu stehen sie am Schriftnamen
        let v = crate::ownwrite::otl::of_props(c);
        let f: Vec<String> = v.iter().filter(|f| f.val > 0 || !matches!(f.name().as_str(), "liga" | "frac" | "tnum")).map(|f| if f.val == 1 { f.name() } else { format!("{}={}", f.name(), f.val) }).collect();
        o.push_str(&a("od:font-features", &f.join(",")));
    }
    if let Some(tl) = c.two_lines {
        o.push_str(&a("style:text-combine", if tl { "lines" } else { "none" }));
        if tl {
            let (s, e) = match c.two_brackets.unwrap_or(0) {
                1 => ("(", ")"),
                2 => ("[", "]"),
                3 => ("<", ">"),
                4 => ("{", "}"),
                _ => ("", ""),
            };
            if !s.is_empty() {
                o.push_str(&a("style:text-combine-start-char", s));
                o.push_str(&a("style:text-combine-end-char", e));
            }
        }
    }
    if let Some(b) = &c.char_border {
        o.push_str(&a("fo:border", &border_str(b)));
        if let Some(p) = c.char_border_pad {
            o.push_str(&a("fo:padding", &pts(p)));
        }
        if let Some(sh) = c.char_border_shadow.filter(|s| *s > 0.0) {
            // Erweiterung (kein ODF-Attribut für Zeichen): Versatz und Farbe des Rahmenschattens
            o.push_str(&a("od:char-border-shadow", &format!("{} {}", hex(c.char_border_shadow_color.unwrap_or(0xFF808080)), pts(sh))));
        }
    }
    if let Some(t) = c.transparency.filter(|t| *t > 0.0) {
        // Erweiterung (kein ODF-Attribut): bleibt in OwnWrite-Dateien erhalten
        o.push_str(&a("od:char-transparency", &format!("{}%", num(t, 1))));
    }
    if let Some(l) = c.lang.as_ref().filter(|l| !l.is_empty()) {
        if l == "zxx" {
            o.push_str(&a("fo:language", "zxx"));
            o.push_str(&a("fo:country", "none"));
        } else {
            let (lang, script, country) = lang_parts(l);
            o.push_str(&a("fo:language", &lang));
            if let Some(s) = script {
                o.push_str(&a("fo:script", &s));
            }
            if let Some(c) = country {
                o.push_str(&a("fo:country", &c));
            }
        }
    }
    o
}

/// `<style:text-properties>` (leer, wenn nichts zu schreiben ist); `hyph` ist die Silbentrennung des Absatzes.
pub fn text_props_xml(c: &CharProps, hyph: Option<bool>, f: &mut Fonts) -> String {
    text_props_xml_ex(c, hyph, &ParaProps::default(), f)
}

/// Wie [`text_props_xml`], dazu die Trennparameter des Absatzes, die ODF bei den Zeicheneigenschaften führt.
pub fn text_props_xml_ex(c: &CharProps, hyph: Option<bool>, p: &ParaProps, f: &mut Fonts) -> String {
    let mut at = char_attrs(c, f);
    if let Some(h) = hyph {
        at.push_str(&a("fo:hyphenate", if h { "true" } else { "false" }));
    }
    if let Some(v) = p.hyph_end {
        at.push_str(&a("fo:hyphenation-remain-char-count", &v.to_string()));
    }
    if let Some(v) = p.hyph_start {
        at.push_str(&a("fo:hyphenation-push-char-count", &v.to_string()));
    }
    if let Some(v) = p.hyph_no_caps {
        at.push_str(&a("loext:hyphenation-no-caps", if v { "true" } else { "false" }));
    }
    if let Some(v) = p.hyph_min_word {
        at.push_str(&a("loext:hyphenation-word-char-count", &v.to_string()));
    }
    if at.is_empty() {
        String::new()
    } else {
        format!("<style:text-properties{at}/>")
    }
}

/// Eine Linie als CSS-artiger Wert.
pub fn border_str(b: &Border) -> String {
    if !b.visible() && b.w <= 0.0 {
        return "none".into();
    }
    let st = match b.style {
        BorderStyle::Solid => "solid",
        BorderStyle::Dotted => "dotted",
        BorderStyle::Dashed => "dashed",
        BorderStyle::Double => "double",
    };
    format!("{} {st} {}", pts(b.w), hex(b.color))
}

fn line_width_str(b: &Border) -> Option<String> {
    (b.style == BorderStyle::Double && b.w > 0.0).then(|| {
        let t = b.w / 3.0;
        format!("{} {} {}", pts(t), pts(t), pts(t))
    })
}

/// Umrandung, Innenabstand und Schatten als Attribute.
pub fn border_attrs(b: &Borders, with_pad: bool) -> String {
    let mut o = String::new();
    let sides = [&b.l, &b.r, &b.t, &b.b];
    if sides.iter().all(|s| **s == *sides[0]) {
        o.push_str(&a("fo:border", &border_str(sides[0])));
        if let Some(w) = line_width_str(sides[0]) {
            o.push_str(&a("style:border-line-width", &w));
        }
    } else {
        for (k, s) in [("left", &b.l), ("right", &b.r), ("top", &b.t), ("bottom", &b.b)] {
            o.push_str(&a(&format!("fo:border-{k}"), &border_str(s)));
            if let Some(w) = line_width_str(s) {
                o.push_str(&a(&format!("style:border-line-width-{k}"), &w));
            }
        }
    }
    if with_pad {
        if b.pad.iter().all(|p| *p == b.pad[0]) {
            o.push_str(&a("fo:padding", &cm(b.pad[0])));
        } else {
            for (k, p) in ["left", "right", "top", "bottom"].iter().zip(b.pad) {
                o.push_str(&a(&format!("fo:padding-{k}"), &cm(p)));
            }
        }
    }
    if b.shadow > 0.0 {
        o.push_str(&a("style:shadow", &format!("{} {} {}", hex(b.shadow_color), cm(b.shadow), cm(b.shadow))));
    } else {
        o.push_str(&a("style:shadow", "none"));
    }
    o
}

/// Fertige `<style:paragraph-properties>` (leer, wenn nichts gesetzt ist). Liste, Seitenvorlage und Gliederungsebene
/// gehören an das `style:style`-Element und stehen nicht hier.
pub fn para_props_xml(p: &ParaProps) -> String {
    let mut o = String::new();
    if let Some(al) = p.align {
        o.push_str(&a("fo:text-align", match al {
            Align::Left => "start",
            Align::Right => "end",
            Align::Center => "center",
            Align::Justify => "justify",
        }));
    }
    match p.dir {
        Some(TextDir::Rtl) => o.push_str(&a("style:writing-mode", "rl-tb")),
        Some(TextDir::Ltr) => o.push_str(&a("style:writing-mode", "lr-tb")),
        Some(TextDir::Ttb) => o.push_str(&a("style:writing-mode", "tb-rl")),
        Some(TextDir::Inherit) => o.push_str(&a("style:writing-mode", "page")),
        None => {}
    }
    for (k, v) in [("fo:margin-left", p.indent_left), ("fo:margin-right", p.indent_right), ("fo:text-indent", p.indent_first), ("fo:margin-top", p.space_before), ("fo:margin-bottom", p.space_after)] {
        if let Some(v) = v {
            o.push_str(&a(k, &cm(v)));
        }
    }
    if let Some(b) = p.no_space_same {
        o.push_str(&a("style:contextual-spacing", if b { "true" } else { "false" }));
    }
    if let Some(l) = p.line_spacing {
        match l {
            LineSpacing::Prop(v) => o.push_str(&a("fo:line-height", &format!("{}%", num(v * 100.0, 2)))),
            LineSpacing::AtLeast(v) => o.push_str(&a("style:line-height-at-least", &cm(v))),
            LineSpacing::Leading(v) => o.push_str(&a("style:line-spacing", &cm(v))),
            LineSpacing::Fixed(v) => o.push_str(&a("fo:line-height", &cm(v))),
        }
    }
    if let Some(k) = p.keep_next {
        o.push_str(&a("fo:keep-with-next", if k { "always" } else { "auto" }));
    }
    if let Some(k) = p.keep_together {
        o.push_str(&a("fo:keep-together", if k { "always" } else { "auto" }));
    }
    if let Some(v) = p.orphans {
        o.push_str(&a("fo:orphans", &v.to_string()));
    }
    if let Some(v) = p.widows {
        o.push_str(&a("fo:widows", &v.to_string()));
    }
    let brk = |b: Break| match b {
        Break::None => "auto",
        Break::Page => "page",
        Break::Column => "column",
    };
    if let Some(b) = p.break_before {
        o.push_str(&a("fo:break-before", brk(b)));
    }
    if let Some(b) = p.break_after {
        o.push_str(&a("fo:break-after", brk(b)));
    }
    if let Some(n) = p.page_number {
        o.push_str(&a("style:page-number", &if n == 0 { "auto".to_string() } else { n.to_string() }));
    }
    if let Some(f) = p.fill.as_ref().filter(|f| f.is_set()) {
        o.push_str(&a("fo:background-color", &hex(f.approx())));
        o.push_str(&fill_attr(f));
    } else if let Some(bg) = p.bg {
        o.push_str(&a("fo:background-color", &if bg == 0 { "transparent".to_string() } else { hex(bg) }));
    }
    if let Some(b) = &p.borders {
        o.push_str(&border_attrs(b, true));
    }
    if let Some(al) = p.align_last {
        o.push_str(&a("fo:text-align-last", match al {
            Align::Center => "center",
            Align::Justify => "justify",
            _ => "start",
        }));
    }
    if let Some(v) = p.justify_single {
        o.push_str(&a("style:justify-single-word", if v { "true" } else { "false" }));
    }
    if let Some(v) = p.indent_auto {
        o.push_str(&a("style:auto-text-indent", if v { "true" } else { "false" }));
    }
    if let Some(v) = p.register {
        o.push_str(&a("style:register-true", if v { "true" } else { "false" }));
    }
    if let Some(v) = p.snap_grid {
        o.push_str(&a("style:snap-to-layout-grid", if v { "true" } else { "false" }));
    }
    if let Some(v) = p.line_count {
        o.push_str(&a("text:number-lines", if v { "true" } else { "false" }));
    }
    if let Some(v) = p.line_restart {
        o.push_str(&a("text:line-number", &v.to_string()));
    }
    if let Some(v) = p.hyph_max {
        o.push_str(&a("fo:hyphenation-ladder-count", &if v == 0 { "no-limit".to_string() } else { v.to_string() }));
    }
    if let Some(v) = p.hyph_zone {
        o.push_str(&a("loext:hyphenation-zone", &cm(v)));
    }
    if let Some(m) = p.border_merge {
        o.push_str(&a("style:join-border", if m { "true" } else { "false" }));
    }
    let mut kids = String::new();
    if let Some(tabs) = &p.tabs {
        kids.push_str("<style:tab-stops>");
        for t in tabs {
            let ty = match t.kind {
                TabKind::Left => "left",
                TabKind::Right => "right",
                TabKind::Center => "center",
                TabKind::Decimal => "char",
            };
            let mut s = format!("<style:tab-stop style:position=\"{}\" style:type=\"{ty}\"", cm(t.pos));
            if t.kind == TabKind::Decimal {
                s.push_str(&format!(" style:char=\"{}\"", esc(&t.dec.unwrap_or('.').to_string())));
            }
            if let Some(fc) = t.fill {
                let ls = match fc {
                    '.' => "dotted",
                    '_' => "solid",
                    '-' => "dash",
                    _ => "solid",
                };
                s.push_str(&format!(" style:leader-style=\"{ls}\" style:leader-text=\"{}\"", esc(&fc.to_string())));
            }
            s.push_str("/>");
            kids.push_str(&s);
        }
        kids.push_str("</style:tab-stops>");
    }
    if let Some(d) = &p.drop_cap {
        let len = if d.word { "word".to_string() } else { d.chars.to_string() };
        kids.push_str(&format!("<style:drop-cap style:lines=\"{}\" style:length=\"{len}\" style:distance=\"{}\"/>", d.lines.max(1), cm(d.gap)));
    }
    if o.is_empty() && kids.is_empty() {
        return String::new();
    }
    format!("<style:paragraph-properties{o}>{kids}</style:paragraph-properties>")
}

/// `style:columns` (leer bei einer Spalte ohne Linie).
pub fn columns_xml(c: &Columns) -> String {
    if c.n <= 1 {
        return String::new();
    }
    let n = c.n as usize;
    let widths: Vec<f32> = if c.widths.len() == n { c.widths.clone() } else { vec![1.0 / n as f32; n] };
    let mut o = format!("<style:columns fo:column-count=\"{n}\" fo:column-gap=\"{}\">", cm(c.gap));
    if c.sep.w > 0.0 {
        let st = match c.sep.style {
            BorderStyle::Dotted => "dotted",
            BorderStyle::Dashed => "dashed",
            _ => "solid",
        };
        o.push_str(&format!("<style:column-sep style:width=\"{}\" style:color=\"{}\" style:style=\"{st}\" style:height=\"{}%\" style:vertical-align=\"{}\"/>", pts(c.sep.w), hex(c.sep.color), num(if c.sep_h.is_finite() { c.sep_h.clamp(0.0, 100.0) } else { 100.0 }, 1), match c.sep_pos { VAlign::Top => "top", VAlign::Center => "middle", VAlign::Bottom => "bottom" }));
    }
    for (i, w) in widths.iter().enumerate() {
        let (sp, ep) = (if i == 0 { 0.0 } else { c.gap / 2.0 }, if i + 1 == n { 0.0 } else { c.gap / 2.0 });
        o.push_str(&format!("<style:column style:rel-width=\"{}*\" fo:start-padding=\"{}\" fo:end-padding=\"{}\"/>", (w * 10000.0).round().max(1.0), cm(sp), cm(ep)));
    }
    o.push_str("</style:columns>");
    o
}

/// Eine Ebene einer Listenvorlage.
pub fn list_level_xml(i: usize, l: &ListLevel, tag_override: Option<&str>, f: &dyn Fn(&str) -> String) -> String {
    let bullet = matches!(l.kind, NumKind::Bullet(_));
    let tag = tag_override.unwrap_or(if bullet { "text:list-level-style-bullet" } else { "text:list-level-style-number" });
    let mut at = format!(" text:level=\"{}\"", i + 1);
    if !l.char_style.is_empty() {
        at.push_str(&a("text:style-name", &f(&l.char_style)));
    }
    match &l.kind {
        NumKind::Bullet(c) => at.push_str(&a("text:bullet-char", &c.to_string())),
        k => {
            if !l.prefix.is_empty() {
                at.push_str(&a("style:num-prefix", &l.prefix));
            }
            if !l.suffix.is_empty() {
                at.push_str(&a("style:num-suffix", &l.suffix));
            }
            at.push_str(&a("style:num-format", num_format(k)));
            at.push_str(&format!(" text:display-levels=\"{}\" text:start-value=\"{}\"", l.show_levels.max(1), l.start));
        }
    }
    let follow = match l.follow {
        Follow::Tab => "listtab",
        Follow::Space => "space",
        Follow::Nothing => "nothing",
    };
    let tabpos = if l.follow == Follow::Tab { format!(" text:list-tab-stop-position=\"{}\"", cm(if l.tab_at > 0.0 { l.tab_at } else { l.text_at })) } else { String::new() };
    let mut tp = String::new();
    if l.color != 0 {
        tp.push_str(&a("fo:color", &hex(l.color)));
    }
    if (l.rel_size - 100.0).abs() > 0.5 && l.rel_size > 0.0 {
        tp.push_str(&a("fo:font-size", &format!("{}%", num(l.rel_size, 1))));
    }
    let tp = if tp.is_empty() { String::new() } else { format!("<style:text-properties{tp}/>") };
    let al = match l.align {
        Align::Right => " fo:text-align=\"end\"",
        Align::Center => " fo:text-align=\"center\"",
        _ => "",
    };
    format!(
        "<{tag}{at}><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"{al}><style:list-level-label-alignment text:label-followed-by=\"{follow}\"{tabpos} fo:text-indent=\"{}\" fo:margin-left=\"{}\"/></style:list-level-properties>{tp}</{tag}>",
        cm(l.label_at - l.text_at),
        cm(l.text_at)
    )
}

/// Kopf-/Fußzeilen-Eigenschaften (`style:header-style` bzw. `footer-style`).
pub fn hf_style_xml(h: &HeaderFooter, header: bool) -> String {
    let tag = if header { "style:header-style" } else { "style:footer-style" };
    if !h.on {
        return format!("<{tag}/>");
    }
    let mut at = String::new();
    at.push_str(&a(if h.auto_height { "fo:min-height" } else { "svg:height" }, &cm(h.height)));
    at.push_str(&a("fo:margin-left", &cm(h.margin_l)));
    at.push_str(&a("fo:margin-right", &cm(h.margin_r)));
    at.push_str(&a(if header { "fo:margin-bottom" } else { "fo:margin-top" }, &cm(h.spacing)));
    at.push_str(&a("style:dynamic-spacing", "false"));
    if h.bg != 0 || h.fill.is_set() {
        at.push_str(&a("fo:background-color", &hex(if h.fill.is_set() { h.fill.approx() } else { h.bg })));
        at.push_str(&fill_attr(&h.fill));
    }
    at.push_str(&border_attrs(&h.borders, true));
    format!("<{tag}><style:header-footer-properties{at}/></{tag}>")
}

/// `style:page-layout` einer Seitenvorlage.
pub fn page_layout_xml(name: &str, p: &PageProps) -> String {
    let usage = match p.layout {
        PageLayout::Both => "all",
        PageLayout::Mirrored => "mirrored",
        PageLayout::OnlyLeft => "left",
        PageLayout::OnlyRight => "right",
    };
    let mut at = String::new();
    at.push_str(&a("fo:page-width", &cm(p.w)));
    at.push_str(&a("fo:page-height", &cm(p.h)));
    at.push_str(&a("style:num-format", num_format(&p.num).max("1")));
    at.push_str(&a("style:print-orientation", if p.landscape() { "landscape" } else { "portrait" }));
    if !p.tray.is_empty() {
        at.push_str(&a("style:paper-tray-name", &p.tray));
    }
    at.push_str(&a("fo:margin-top", &cm(p.mt)));
    at.push_str(&a("fo:margin-bottom", &cm(p.mb)));
    at.push_str(&a("fo:margin-left", &cm(p.ml)));
    at.push_str(&a("fo:margin-right", &cm(p.mr)));
    if p.gutter != 0.0 {
        at.push_str(&a("loext:margin-gutter", &cm(p.gutter)));
        if p.gutter_pos == GutterPos::Top {
            at.push_str(&a("od:gutter-pos", "top"));
        }
    }
    if p.bg != 0 || p.fill.is_set() {
        at.push_str(&a("fo:background-color", &hex(if p.fill.is_set() { p.fill.approx() } else { p.bg })));
        at.push_str(&fill_attr(&p.fill));
    }
    at.push_str(&border_attrs(&p.borders, true));
    at.push_str(&a("style:writing-mode", match p.dir { TextDir::Rtl => "rl-tb", TextDir::Ttb => "tb-rl", _ => "lr-tb" }));
    at.push_str(&a("style:footnote-max-height", &cm(p.footnote.max_h)));
    if p.register && !p.register_style.is_empty() {
        at.push_str(&a("style:register-truth-ref-style-name", &odf_name(Fam::Para, &p.register_style)));
    }
    let g = &p.grid;
    if g.mode != GridMode::None {
        let lines = g.lines.max(1);
        let body_h = (p.h - p.mt - p.mb).max(20.0);
        at.push_str(&a("style:layout-grid-mode", if g.mode == GridMode::Chars { "both" } else { "line" }));
        at.push_str(&a("style:layout-grid-lines", &lines.to_string()));
        at.push_str(&a("style:layout-grid-base-height", &cm(body_h / lines as f32)));
        at.push_str(&a("style:layout-grid-ruby-height", "0cm"));
        if g.mode == GridMode::Chars {
            at.push_str(&a("style:layout-grid-base-width", &cm(p.content_w() / g.chars.max(1) as f32)));
        }
        at.push_str(&a("style:layout-grid-display", if g.show { "true" } else { "false" }));
        at.push_str(&a("style:layout-grid-print", if g.print { "true" } else { "false" }));
        at.push_str(&a("style:layout-grid-color", &hex(g.color)));
    }
    let sep = &p.footnote.sep;
    let fs = format!(
        "<style:footnote-sep style:width=\"{}\" style:distance-before-sep=\"{}\" style:distance-after-sep=\"{}\" style:line-style=\"{}\" style:adjustment=\"{}\" style:rel-width=\"{}%\" style:color=\"{}\"/>",
        pts(sep.w.max(0.0)),
        cm(p.footnote.gap),
        cm(p.footnote.sep_gap),
        if sep.w > 0.0 { "solid" } else { "none" },
        match p.footnote.sep_align {
            Align::Center => "center",
            Align::Right => "right",
            _ => "left",
        },
        num(p.footnote.sep_len, 2),
        hex(sep.color)
    );
    format!("<style:page-layout style:name=\"{name}\" style:page-usage=\"{usage}\"><style:page-layout-properties{at}>{}{fs}</style:page-layout-properties>{}{}</style:page-layout>", columns_xml(&p.cols), hf_style_xml(&p.header, true), hf_style_xml(&p.footer, false))
}

/// Grundwerte unseres Modells als `style:default-style` (damit Vorlagen ohne Elternvorlage gleich aussehen).
pub fn default_styles_xml(set: &Settings, f: &mut Fonts) -> String {
    let base = CharFmt::default();
    let c = CharProps { font: Some(base.font.clone()), size: Some(base.size), lang: Some(set.lang.clone()), ..Default::default() };
    let tp = text_props_xml(&c, None, f);
    format!(
        "<style:default-style style:family=\"paragraph\"><style:paragraph-properties style:tab-stop-distance=\"{}\"/>{tp}</style:default-style><style:default-style style:family=\"graphic\"><style:graphic-properties draw:fill=\"none\" draw:stroke=\"none\"/></style:default-style>",
        cm(set.tab)
    )
}
