//! Absatzumbruch: die Zeichen eines Absatzes werden einmal gemessen ([`Prep`]) und daraus Zeilen gebaut ([`PLine`]).
//! Alle Maße sind relativ: x ab dem linken Rand des Absatzbereichs (vor den Einzügen), y ab der Zeilenoberkante.
//! Die Lage auf der Seite bestimmt erst der Textfluss ([`super::flow`]).

use super::engine::rev_color;
use super::{CharFx, Cx, Seg};
use crate::ownwrite::fields;
use crate::ownwrite::fonts::{self, FontKey};
use crate::ownwrite::model::*;
use crate::ownwrite::numbering::{ListLabel, Numbers};
use crate::ownwrite::props::*;

pub(super) const BLACK: u32 = 0xFF000000;
pub(super) const WHITE: u32 = 0xFFFFFFFF;

/// Endlicher Wert oder Ersatz.
pub(super) fn fin(v: f32, d: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        d
    }
}

/// Ist die Farbe so dunkel, dass automatische Schrift weiß sein soll?
pub(super) fn is_dark(c: u32) -> bool {
    if c >> 24 < 0x80 {
        return false;
    }
    let (r, g, b) = (((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32);
    0.299 * r + 0.587 * g + 0.114 * b < 110.0
}

/// Aussehen eines Zeichens (Vorlage für [`Seg`]) samt Ober-/Unterlänge.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Sty {
    pub font: FontKey,
    pub size: f32,
    pub color: u32,
    pub bg: u32,
    pub dy: f32,
    pub under: LineKind,
    pub line_color: u32,
    pub over: LineKind,
    pub strike: Strike,
    pub scale_x: f32,
    pub spacing: f32,
    pub shadow: bool,
    pub outline: bool,
    pub link: bool,
    pub ins: u32,
    pub del: u32,
    pub cmt: u32,
    pub field: bool,
    /// Paarweise Unterschneidung.
    pub kern: bool,
    pub fx: CharFx,
    pub asc: f32,
    pub desc: f32,
    /// Sprache für die Silbentrennung.
    pub scope: crate::ownwrite::lang::Scope,
    /// Gewählte OpenType-Merkmale ([`crate::ownwrite::otl`]).
    pub ot: Vec<crate::ownwrite::otl::Feat>,
}

impl Sty {
    /// Vorschub eines Zeichens samt Breitenskalierung und Zeichenabstand (nie negativ).
    pub(super) fn adv(&self, c: char) -> f32 {
        (fonts::advance(self.font, c, self.size) * self.scale_x + self.spacing).max(0.0)
    }
    /// Breite eines Textes (mit Unterschneidung zwischen seinen Zeichen, falls eingeschaltet).
    pub(super) fn width(&self, s: &str) -> f32 {
        let mut w: f32 = s.chars().map(|c| self.adv(c)).sum();
        if self.kern {
            let v: Vec<char> = s.chars().collect();
            for p in v.windows(2) {
                w += self.kern_w(p[0], p[1]);
            }
        }
        w
    }
    /// Unterschneidung zwischen zwei Zeichen samt Breitenskalierung (0, wenn aus).
    pub(super) fn kern_w(&self, a: char, b: char) -> f32 {
        if self.kern {
            fonts::kern(self.font, a, b, self.size) * self.scale_x
        } else {
            0.0
        }
    }
    /// Textstück in diesem Aussehen.
    pub(super) fn seg(&self, x: f32, w: f32, text: String, start: usize, len: usize) -> Seg {
        Seg { x, w, text, start, len, font: self.font, size: self.size, color: self.color, bg: self.bg, dy: self.dy, under: self.under, line_color: self.line_color, over: self.over, strike: self.strike, scale_x: self.scale_x, spacing: self.spacing, shadow: self.shadow, outline: self.outline, link: self.link, ins: self.ins, del: self.del, cmt: self.cmt, field: self.field, kern: self.kern, fx: self.fx, img: None }
    }
}

/// Zeichenformat → Aussehen. `small` = Kapitälchen-Variante (80 %), `space` = Leerzeichen bei „nur Wörter“.
#[allow(clippy::too_many_arguments)]
pub(super) fn sty_of(doc: &Doc, cx: &Cx, f: &CharFmt, a: &Attr, dark: bool, field: bool, small: bool, space: bool) -> Sty {
    let size0 = fin(f.size, 12.0).clamp(1.0, 2000.0);
    let raise = fin(f.pos_raise, 33.0).clamp(-500.0, 500.0);
    let scale = fin(f.pos_scale, 58.0).clamp(1.0, 500.0);
    let (mut size, dy) = match f.pos {
        VPos::Base => (size0, 0.0),
        VPos::Sup => (size0 * scale / 100.0, -size0 * raise / 100.0),
        VPos::Sub => (size0 * scale / 100.0, size0 * raise / 100.0),
    };
    if small {
        size *= 0.8;
    }
    let font = FontKey::new(&f.font, f.bold, f.italic);
    let ins = a.ins != 0 && cx.show_changes;
    let del = a.del != 0 && cx.show_changes;
    let auto = if dark { WHITE } else { BLACK };
    let color = if del {
        rev_color(doc, a.del)
    } else if ins {
        rev_color(doc, a.ins)
    } else if f.color == 0 || f.color >> 24 == 0 {
        auto
    } else {
        f.color
    };
    let mut under = f.underline;
    if ins && under == LineKind::None {
        under = LineKind::Single;
    }
    let mut strike = f.strike;
    if del && strike == Strike::None {
        strike = Strike::Single;
    }
    let mut over = f.overline;
    if space && f.words_only {
        under = LineKind::None;
        strike = Strike::None;
        over = LineKind::None;
    }
    let line_color = if f.underline_color != 0 && !ins { f.underline_color } else { color };
    let (asc, desc) = fonts::metrics(font, size);
    let ot = crate::ownwrite::otl::of_fmt(f);
    let on = |t: &str| crate::ownwrite::otl::get(&ot, t).is_some_and(|v| v > 0);
    let fx = CharFx {
        relief: f.relief,
        emph: f.emphasis,
        emph_below: f.emphasis_below,
        alpha: 1.0 - fin(f.transparency, 0.0).clamp(0.0, 100.0) / 100.0,
        border: f.char_border,
        border_pad: fin(f.char_border_pad, 1.0).clamp(0.0, 50.0),
        border_shadow: fin(f.char_border_shadow, 0.0).clamp(0.0, 50.0),
        border_shadow_color: f.char_border_shadow_color,
        blink: f.blink,
        strike_color: if f.strike_color != 0 && !del { f.strike_color } else { color },
        over_color: if f.overline_color != 0 { f.overline_color } else { line_color },
        rot: if matches!(f.rotate, 90 | 270) { f.rotate } else { 0 },
        fit: f.rotate_fit,
        two: if f.two_lines { 1 + f.two_brackets.min(4) } else { 0 },
        feat: u8::from(on("liga")) | (u8::from(on("frac")) << 1) | (u8::from(on("tnum")) << 2),
    };
    Sty {
        font,
        size,
        color,
        bg: f.highlight,
        dy,
        under,
        line_color,
        over,
        strike,
        scale_x: (fin(f.scale_w, 100.0) / 100.0).clamp(0.01, 10.0),
        spacing: fin(f.spacing, 0.0).clamp(-size, 1000.0),
        shadow: f.shadow,
        outline: f.outline,
        link: !a.link.is_empty(),
        ins: a.ins,
        del: a.del,
        cmt: a.cmt,
        field,
        kern: f.kerning,
        fx,
        asc,
        desc,
        scope: crate::ownwrite::lang::Scope::from_tag(if f.lang.trim().is_empty() { &doc.set.lang } else { &f.lang }),
        ot,
    }
}

/// Art eines gemessenen Zeichens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum K {
    Text,
    Space,
    Nbsp,
    Tab,
    Break,
    /// Weiches Trennzeichen.
    Soft,
    /// Unsichtbar (ausgeblendet, gelöscht, Textmarke …): Breite 0, kein Textstück.
    Zero,
    Field,
    Note(u32),
    /// Rahmenanker: ID, als Zeichen verankert.
    Frame(u32, bool),
    Control,
}

/// Ein gemessenes Zeichen des Absatzes.
#[derive(Clone, Debug)]
pub(super) struct Atom {
    pub k: K,
    /// Angezeigtes Zeichen bzw. Text, falls es mehrere sind (Großschreibung, Feldinhalt …).
    pub ch: char,
    pub alt: Option<Box<str>>,
    pub w: f32,
    pub st: u16,
    /// Umbruch danach erlaubt; mit Trennstrich.
    pub brk: bool,
    pub hyph: bool,
    /// Höhe über der Grundlinie (als Zeichen verankerte Rahmen).
    pub up: f32,
    /// Zeilenumbruch mit „Leeren“.
    pub clear: BreakClear,
}

impl Atom {
    fn new(k: K, ch: char, w: f32, st: u16) -> Atom {
        Atom { k, ch, alt: None, w, st, brk: false, hyph: false, up: 0.0, clear: BreakClear::None }
    }
    /// Anzahl angezeigter Zeichen.
    fn nchars(&self) -> usize {
        match &self.alt {
            Some(t) => t.chars().count(),
            None => 1,
        }
    }
    fn first_char(&self) -> char {
        self.alt.as_ref().and_then(|t| t.chars().next()).unwrap_or(self.ch)
    }
    fn last_char(&self) -> char {
        self.alt.as_ref().and_then(|t| t.chars().last()).unwrap_or(self.ch)
    }
}

/// Gemessener Absatz.
#[derive(Clone, Debug)]
pub(super) struct Prep {
    pub atoms: Vec<Atom>,
    pub stys: Vec<Sty>,
    /// Aussehen für leere Zeilen.
    pub base: u16,
    /// Initialen: Anzahl Zeichen, Zeilen, Breite samt Abstand, Zeilenhöhe.
    pub drop_n: usize,
    pub drop_lines: u8,
    pub drop_w: f32,
    pub drop_lh: f32,
    /// Enthält Felder mit Seitenbezug (bei Seitenwechsel neu messen).
    pub page_fields: bool,
    /// Bidi-Klassen und Einbettungsebenen je Zeichen ([`set_dir`]); leer = alles links nach rechts.
    pub cls: Vec<crate::ownwrite::bidi::Class>,
    pub levels: Vec<u8>,
}

impl Prep {
    fn hyph_w(&self, a: &Atom) -> f32 {
        self.stys.get(a.st as usize).map(|s| s.adv('-')).unwrap_or(0.0)
    }
    fn sty(&self, i: u16) -> &Sty {
        &self.stys[(i as usize).min(self.stys.len().saturating_sub(1))]
    }
    /// Höhe einer leeren Zeile im Grundaussehen.
    pub(super) fn base_h(&self, g: &Geo) -> f32 {
        let s = self.sty(self.base);
        spaced(&g.ls, s.asc, s.desc).0.max(1.0)
    }
}

fn intern(v: &mut Vec<Sty>, s: Sty) -> u16 {
    let lo = v.len().saturating_sub(24);
    if let Some(i) = v[lo..].iter().rposition(|x| *x == s) {
        return (lo + i) as u16;
    }
    if v.len() >= u16::MAX as usize {
        return (v.len() - 1) as u16;
    }
    v.push(s);
    (v.len() - 1) as u16
}

/// Wendet die OpenType-Merkmale der Textstücke an (je Folge von Zeichen gleichen Aussehens). Kapitälchen (`smcp`)
/// ohne eigene Tabelle kommen aus `c2sc` der Großbuchstaben oder werden verkleinert nachgebildet, Hoch-/Tiefstellung
/// (`sups`/`subs`) ohne Tabelle verkleinert und verschoben. Gibt je Zeichen zurück, welche der Merkmale Ligaturen (1),
/// Brüche (2) und Tabellenziffern (4) der Satz selbst nachbilden muss.
fn opentype(atoms: &mut [Atom], stys: &mut Vec<Sty>) -> Vec<u8> {
    use crate::ownwrite::otl;
    let n = atoms.len();
    let mut synth = vec![0u8; n];
    if !stys.iter().any(|s| !s.ot.is_empty()) {
        return synth;
    }
    let mut i = 0;
    while i < n {
        if atoms[i].k != K::Text || atoms[i].alt.is_some() || stys[atoms[i].st as usize].ot.is_empty() {
            i += 1;
            continue;
        }
        let st = atoms[i].st;
        let s0 = i;
        while i < n && atoms[i].k == K::Text && atoms[i].alt.is_none() && atoms[i].st == st {
            i += 1;
        }
        let base = stys[st as usize].clone();
        let feats = base.ot.clone();
        let on = |t: &str| otl::get(&feats, t).is_some_and(|v| v > 0);
        let avail = otl::available(base.font);
        let has = |t: &str| avail.iter().any(|a| a == t);
        let mut text: Vec<char> = atoms[s0..i].iter().map(|a| a.ch).collect();
        let mut small = vec![false; text.len()];
        // Kapitälchen ohne smcp
        if on("smcp") && !has("smcp") {
            let up: Vec<char> = text.iter().map(|&c| if c.is_lowercase() { single_upper(c) } else { c }).collect();
            let sc = if has("c2sc") { otl::shape(base.font, &up, &otl::parse("c2sc")).out } else { vec![None; up.len()] };
            for k in 0..text.len() {
                if text[k].is_lowercase() {
                    match sc[k] {
                        Some(g) if otl::char_glyph(g).is_some() => text[k] = g,
                        _ => {
                            text[k] = up[k];
                            small[k] = true;
                        }
                    }
                }
            }
        }
        // Großbuchstaben als Kapitälchen ohne c2sc
        if on("c2sc") && !has("c2sc") {
            for k in 0..text.len() {
                if text[k].is_uppercase() {
                    small[k] = true;
                }
            }
        }
        let sh = otl::shape(base.font, &text, &feats);
        let miss = |t: &str| sh.missing.iter().any(|m| otl::tag_name(*m) == t);
        let bits = u8::from(on("liga") && miss("liga")) | (u8::from(on("frac") && miss("frac")) << 1) | (u8::from(on("tnum") && miss("tnum")) << 2);
        // verkleinerte bzw. hoch-/tiefgestellte Nachbildung (für Zeichen, die die Schrift nicht ersetzt)
        let shift = if on("sups") {
            -0.33
        } else if on("subs") {
            0.2
        } else {
            0.0
        };
        let alt_st = |stys: &mut Vec<Sty>, f: f32, dy: f32| {
            let size = base.size * f;
            let (asc, desc) = fonts::metrics(base.font, size);
            intern(stys, Sty { size, asc: asc.max(base.asc * 0.5), desc, dy: base.dy + dy * base.size, ot: Vec::new(), ..base.clone() })
        };
        let st_small = if small.iter().any(|&b| b) { alt_st(stys, 0.8, 0.0) } else { st };
        let st_shift = if shift != 0.0 { alt_st(stys, 0.58, shift) } else { st };
        for k in 0..text.len() {
            let a = &mut atoms[s0 + k];
            match sh.out[k] {
                None => *a = Atom::new(K::Zero, a.ch, 0.0, st),
                Some(c) => {
                    let ns = if shift != 0.0 && c == text[k] && !c.is_whitespace() {
                        st_shift
                    } else if small[k] {
                        st_small
                    } else {
                        st
                    };
                    if c != a.ch || ns != st {
                        a.ch = c;
                        a.st = ns;
                        a.w = stys[ns as usize].adv(c);
                    }
                    synth[s0 + k] = bits;
                }
            }
        }
    }
    synth
}

/// Großbuchstabe eines Zeichens, wenn er ein einzelnes Zeichen ist (sonst das Zeichen selbst).
fn single_upper(c: char) -> char {
    let mut u = c.to_uppercase();
    match (u.next(), u.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

fn upper(c: char) -> (char, Option<Box<str>>) {
    let mut it = c.to_uppercase();
    let a = it.next().unwrap_or(c);
    match it.next() {
        None => (a, None),
        Some(_) => (a, Some(c.to_uppercase().collect::<String>().into_boxed_str())),
    }
}

fn lower(c: char) -> (char, Option<Box<str>>) {
    let mut it = c.to_lowercase();
    let a = it.next().unwrap_or(c);
    match it.next() {
        None => (a, None),
        Some(_) => (a, Some(c.to_lowercase().collect::<String>().into_boxed_str())),
    }
}

/// Misst alle Zeichen eines Absatzes. `field` liefert den Inhalt eines Felds an einer Position.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(doc: &Doc, cx: &Cx, nums: &Numbers, p: &Para, s: u32, b: usize, fmt: &ParaFmt, dark: bool, field: &mut dyn FnMut(&Field, Pos) -> String) -> Prep {
    let base_c = doc.styles.para_style_char(&p.style);
    // ausgeblendete Textmarken: ihre Zeichen wie verborgener Text behandeln
    let masked;
    let p = match hidden_marks(doc, cx, nums, p, s, b) {
        Some(m) => {
            masked = m;
            &masked
        }
        None => p,
    };
    let mut stys: Vec<Sty> = Vec::new();
    let mut atoms: Vec<Atom> = Vec::with_capacity(p.len());
    let mut orig: Vec<char> = Vec::with_capacity(p.len());
    let mut base: Option<u16> = None;
    let mut first_fa: Option<(CharFmt, Attr)> = None;
    let mut page_fields = false;
    let mut prev_alnum = false;
    for run in &p.runs {
        let mut f = base_c.clone();
        doc.styles.char_over(&mut f, &run.a);
        let st = intern(&mut stys, sty_of(doc, cx, &f, &run.a, dark, false, false, false));
        if base.is_none() {
            base = Some(st);
            first_fa = Some((f.clone(), run.a.clone()));
        }
        let gone = (run.a.del != 0 && !cx.show_changes) || (f.hidden && !cx.show_hidden);
        if gone {
            for c in run.t.chars() {
                orig.push(c);
                atoms.push(Atom::new(K::Zero, c, 0.0, st));
            }
            continue;
        }
        if let Some(inl) = &run.a.inl {
            let mut first = true;
            for c in run.t.chars() {
                orig.push(c);
                if !first {
                    atoms.push(Atom::new(K::Zero, c, 0.0, st));
                    continue;
                }
                first = false;
                let pos = Pos::new(s, b, atoms.len());
                let a = match inl {
                    _ if inl.invisible() => Atom::new(K::Zero, c, 0.0, st),
                    Inline::Field(Field::Combined { text }) if !cx.field_names => {
                        // zweizeilig in halber Größe: obere Hälfte der Zeichen über der unteren
                        let fs = intern(&mut stys, sty_of(doc, cx, &f, &run.a, dark, true, false, false));
                        let full = stys[fs as usize].clone();
                        let chars: Vec<char> = text.chars().take(6).collect();
                        let k = chars.len().div_ceil(2);
                        let (top, bot): (String, String) = (chars[..k].iter().collect(), chars[k..].iter().collect());
                        let half = full.size * 0.5;
                        let (ha, hd) = fonts::metrics(full.font, half);
                        let up = Sty { size: half, asc: full.asc, desc: 0.0, dy: full.dy - (full.asc - ha) + full.asc * 0.02 - (ha + hd) * 0.5 + ha * 0.1, ..full.clone() };
                        let down = Sty { size: half, asc: ha, desc: full.desc, dy: full.dy + hd * 0.2, ..full.clone() };
                        let (iu, id) = (intern(&mut stys, up), intern(&mut stys, down));
                        let w = stys[iu as usize].width(&top).max(stys[id as usize].width(&bot)).max(1.0);
                        let alt = format!("\u{1}{id}\u{2}{top}\u{2}{bot}");
                        Atom { alt: Some(alt.into_boxed_str()), ..Atom::new(K::Field, c, w, iu) }
                    }
                    Inline::Field(fl) => {
                        if matches!(fl, Field::PageNumber { .. } | Field::PageCount | Field::Ref { .. } | Field::Stat(Stat::Pages) | Field::Chapter { .. } | Field::PageVarSet { .. } | Field::PageVarGet) {
                            page_fields = true;
                        }
                        let text = if cx.field_names { fields::field_name(fl).to_string() } else { field(fl, pos) };
                        let fs = intern(&mut stys, sty_of(doc, cx, &f, &run.a, dark, true, false, false));
                        let w = stys[fs as usize].width(&text);
                        Atom { alt: Some(text.into_boxed_str()), ..Atom::new(K::Field, c, w, fs) }
                    }
                    Inline::Note(id) => {
                        let ns = doc.notes.get(id);
                        let set = if ns.is_some_and(|n| n.end) { &doc.set.endnotes } else { &doc.set.footnotes };
                        let mut f2 = base_c.clone();
                        f2.apply(&doc.styles.char_style_props(&set.anchor_style));
                        doc.styles.char_over(&mut f2, &run.a);
                        let text = if ns.is_some() { nums.note(*id) } else { String::new() };
                        let fs = intern(&mut stys, sty_of(doc, cx, &f2, &run.a, dark, false, false, false));
                        let w = stys[fs as usize].width(&text);
                        Atom { alt: Some(text.into_boxed_str()), ..Atom::new(K::Note(*id), c, w, fs) }
                    }
                    Inline::Frame(id) => match doc.frames.get(id) {
                        Some(fr) if fr.anchor == Anchor::AsChar => {
                            let m = fr.margin.map(|v| fin(v, 0.0).clamp(0.0, 1000.0));
                            let w = fin(fr.w, 20.0).clamp(1.0, 20000.0) + m[0] + m[1];
                            let up = fin(fr.h, 20.0).clamp(1.0, 20000.0) + m[2] + m[3];
                            Atom { up, ..Atom::new(K::Frame(*id, true), c, w, st) }
                        }
                        Some(_) => Atom::new(K::Frame(*id, false), c, 0.0, st),
                        None => Atom::new(K::Zero, c, 0.0, st),
                    },
                    Inline::Control(ctl) => {
                        let sty = &stys[st as usize];
                        let lh = sty.asc + sty.desc;
                        let w = if ctl.w.is_finite() && ctl.w > 0.0 {
                            ctl.w.min(5000.0)
                        } else {
                            match ctl.kind {
                                ControlKind::Check | ControlKind::Radio => lh,
                                ControlKind::Button => (sty.width(&ctl.label) + 12.0).max(24.0),
                                ControlKind::ImageButton => 48.0,
                                ControlKind::Label => sty.width(&ctl.label) + 4.0,
                                ControlKind::Time => 70.0,
                                ControlKind::Spin => 60.0,
                                ControlKind::Currency | ControlKind::Formatted => 90.0,
                                ControlKind::Scroll => 120.0,
                                ControlKind::Group | ControlKind::Rich => 200.0,
                                ControlKind::File => 150.0,
                                ControlKind::Table => 270.0,
                                ControlKind::NavBar => 230.0,
                                ControlKind::Image => 80.0,
                                _ => 100.0,
                            }
                        };
                        let mut a = Atom::new(K::Control, c, w, st);
                        let h = if ctl.h.is_finite() && ctl.h > 0.0 {
                            ctl.h.min(2000.0)
                        } else {
                            match ctl.kind {
                                ControlKind::Group => 56.0,
                                ControlKind::Rich => 48.0,
                                ControlKind::Table => super::super::forms::table_height(ctl),
                                ControlKind::Image | ControlKind::ImageButton => 48.0,
                                _ => 0.0,
                            }
                        };
                        a.up = h;
                        a
                    }
                    _ => Atom::new(K::Zero, c, 0.0, st),
                };
                atoms.push(a);
            }
            prev_alnum = false;
            continue;
        }
        let sp = if f.words_only { intern(&mut stys, sty_of(doc, cx, &f, &run.a, dark, false, false, true)) } else { st };
        let small = if f.caps == Caps::Small { intern(&mut stys, sty_of(doc, cx, &f, &run.a, dark, false, true, false)) } else { st };
        for c in run.t.chars() {
            orig.push(c);
            let a = match c {
                ' ' => Atom { brk: true, ..Atom::new(K::Space, ' ', stys[sp as usize].adv(' '), sp) },
                '\u{A0}' | '\u{202F}' => Atom::new(K::Nbsp, ' ', stys[st as usize].adv(' ') * if c == '\u{202F}' { 0.6 } else { 1.0 }, st),
                '\t' => Atom::new(K::Tab, '\t', 0.0, st),
                LINE_BREAK | '\n' | '\r' => Atom { clear: if c == LINE_BREAK { f.break_clear } else { BreakClear::None }, ..Atom::new(K::Break, c, 0.0, st) },
                '\u{AD}' => Atom { brk: true, hyph: true, ..Atom::new(K::Soft, c, 0.0, st) },
                '\u{200B}' => Atom { brk: true, ..Atom::new(K::Zero, c, 0.0, st) },
                // Wortverbinder und Schreibrichtungsmarken: ohne Breite, ohne Umbruchmöglichkeit
                '\u{2060}' | '\u{200E}' | '\u{200F}' => Atom::new(K::Zero, c, 0.0, st),
                OBJ => Atom::new(K::Zero, c, 0.0, st),
                _ if c.is_control() => Atom::new(K::Zero, c, 0.0, st),
                _ => {
                    let (mut s2, (ch, alt)) = (st, (c, None));
                    let (ch, alt) = match f.caps {
                        Caps::None => (ch, alt),
                        Caps::Upper => upper(c),
                        Caps::Lower => lower(c),
                        Caps::Title => {
                            if prev_alnum {
                                (c, None)
                            } else {
                                upper(c)
                            }
                        }
                        Caps::Small => {
                            if c.is_lowercase() {
                                s2 = small;
                                upper(c)
                            } else {
                                (c, None)
                            }
                        }
                    };
                    let sty = &stys[s2 as usize];
                    let w = match &alt {
                        Some(t) => sty.width(t),
                        None => sty.adv(ch),
                    };
                    Atom { alt, ..Atom::new(K::Text, ch, w, s2) }
                }
            };
            prev_alnum = c.is_alphanumeric();
            atoms.push(a);
        }
    }
    let n = atoms.len();
    // OpenType-Merkmale aus der GSUB-Tabelle der Schrift; was die Schrift nicht hat, bildet der Satz nach (Bits wie
    // `CharFx::feat`: 1 Ligaturen, 2 Brüche, 4 Tabellenziffern – siehe unten)
    let synth = opentype(&mut atoms, &mut stys);
    // Nachgebildete Merkmale: Tabellenziffern, Ligaturen (fi, fl) und Brüche (1/2, 1/4, 3/4) aus vorhandenen Zeichen
    if synth.iter().any(|&b| b != 0) {
        for i in 0..n {
            if atoms[i].k != K::Text || atoms[i].alt.is_some() {
                continue;
            }
            let st = atoms[i].st;
            let feat = synth[i];
            if feat == 0 {
                continue;
            }
            let plain = |a: &Atom| a.k == K::Text && a.alt.is_none() && a.st == st;
            let sty = &stys[st as usize];
            if feat & 4 != 0 && atoms[i].ch.is_ascii_digit() {
                let widest = ('0'..='9').map(|d| sty.adv(d)).fold(0.0f32, f32::max);
                atoms[i].w = widest;
            }
            if feat & 1 != 0 && atoms[i].ch == 'f' && i + 1 < n && plain(&atoms[i + 1]) {
                let lig = match atoms[i + 1].ch {
                    'i' => '\u{FB01}',
                    'l' => '\u{FB02}',
                    _ => continue,
                };
                let w = sty.adv(lig);
                if w > 0.0 {
                    atoms[i].ch = lig;
                    atoms[i].w = w;
                    let next = atoms[i + 1].ch;
                    atoms[i + 1] = Atom::new(K::Zero, next, 0.0, st);
                }
            }
            if feat & 2 != 0 && matches!(atoms[i].ch, '1' | '3') && i + 2 < n && plain(&atoms[i + 1]) && plain(&atoms[i + 2]) && atoms[i + 1].ch == '/' {
                let before_ok = i == 0 || !atoms[i - 1].ch.is_alphanumeric();
                let after_ok = i + 3 >= n || !atoms[i + 3].ch.is_alphanumeric();
                let frac = match (atoms[i].ch, atoms[i + 2].ch) {
                    ('1', '2') => Some('\u{BD}'),
                    ('1', '4') => Some('\u{BC}'),
                    ('3', '4') => Some('\u{BE}'),
                    _ => None,
                };
                if let (true, true, Some(fc)) = (before_ok, after_ok, frac) {
                    let w = sty.adv(fc);
                    if w > 0.0 {
                        atoms[i].ch = fc;
                        atoms[i].w = w;
                        for k in 1..=2 {
                            let ch = atoms[i + k].ch;
                            atoms[i + k] = Atom::new(K::Zero, ch, 0.0, st);
                        }
                    }
                }
            }
        }
    }
    // Gedrehter Text: jedes Wort belegt die Breite der Schrifthöhe, seine Länge steht senkrecht (und macht die Zeile
    // ggf. höher); die übrigen Zeichen des Worts haben keine Breite.
    {
        let mut i = 0;
        while i < n {
            if atoms[i].k == K::Text && stys[atoms[i].st as usize].fx.rot != 0 {
                let st0 = atoms[i].st;
                let mut j = i;
                let mut len = 0.0;
                while j < n && atoms[j].k == K::Text && atoms[j].st == st0 {
                    len += atoms[j].w;
                    j += 1;
                }
                let mut s1 = stys[st0 as usize].clone();
                let cell = s1.asc + s1.desc;
                if !s1.fx.fit && len > cell {
                    s1.asc = (len - s1.desc).max(s1.asc);
                }
                let ns = intern(&mut stys, s1);
                for (k, a) in atoms[i..j].iter_mut().enumerate() {
                    a.st = ns;
                    a.w = if k == 0 { cell } else { 0.0 };
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    // Zweizeilig: bis zu 24 Zeichen mit gleichem Aussehen werden zu einem Kasten mit zwei Zeilen in halber Größe
    {
        let mut i = 0;
        while i < n {
            let text_like = |a: &Atom| matches!(a.k, K::Text | K::Space | K::Nbsp);
            let two = if text_like(&atoms[i]) { stys[atoms[i].st as usize].fx.two } else { 0 };
            if two == 0 {
                i += 1;
                continue;
            }
            let st0 = atoms[i].st;
            let mut j = i;
            let mut text = String::new();
            while j < n && j - i < 24 && text_like(&atoms[j]) && atoms[j].st == st0 {
                match &atoms[j].alt {
                    Some(t) => text.push_str(t),
                    None => text.push(atoms[j].ch),
                }
                j += 1;
            }
            let full = stys[st0 as usize].clone();
            let chars: Vec<char> = text.chars().collect();
            let k = chars.len().div_ceil(2);
            let (top, bot): (String, String) = (chars[..k].iter().collect(), chars[k..].iter().collect());
            let half = full.size * 0.5;
            let (ha, hd) = fonts::metrics(full.font, half);
            let up = Sty { size: half, asc: full.asc, desc: 0.0, dy: full.dy - (full.asc - ha) + full.asc * 0.02 - (ha + hd) * 0.5 + ha * 0.1, ..full.clone() };
            let down = Sty { size: half, asc: ha, desc: full.desc, dy: full.dy + hd * 0.2, ..full.clone() };
            let (open, close) = match two - 1 {
                1 => ("(", ")"),
                2 => ("[", "]"),
                3 => ("<", ">"),
                4 => ("{", "}"),
                _ => ("", ""),
            };
            let (ow, cw) = (full.width(open), full.width(close));
            let (iu, id, ifull) = (intern(&mut stys, up), intern(&mut stys, down), st0);
            let inner = stys[iu as usize].width(&top).max(stys[id as usize].width(&bot)).max(1.0);
            let alt = format!("\u{1}{id}\u{2}{top}\u{2}{bot}\u{2}{ifull}\u{2}{open}\u{2}{close}");
            let first = atoms[i].ch;
            atoms[i] = Atom { alt: Some(alt.into_boxed_str()), ..Atom::new(K::Field, first, ow + inner + cw, iu) };
            for a in atoms[i + 1..j].iter_mut() {
                *a = Atom::new(K::Zero, a.ch, 0.0, st0);
            }
            i = j;
        }
    }
    // Umbruch nach Bindestrich (nur vor einem Buchstaben)
    for i in 0..n.saturating_sub(1) {
        if atoms[i].k == K::Text && matches!(orig.get(i), Some('-' | '–')) && atoms[i + 1].k == K::Text && orig.get(i + 1).is_some_and(|c| c.is_alphanumeric()) {
            atoms[i].brk = true;
        }
    }
    // Initialen
    let mut drop_n = 0;
    let mut drop_w = 0.0;
    let mut drop_lh = 0.0;
    let dc = fmt.drop_cap;
    let base = base.unwrap_or_else(|| intern(&mut stys, sty_of(doc, cx, &base_c, &Attr::default(), dark, false, false, false)));
    if dc.lines >= 2 && n > 0 {
        let free: Vec<char> = fmt.drop_text.chars().take(20).collect();
        let want = if !free.is_empty() {
            free.len().min(n)
        } else if dc.word {
            atoms.iter().take_while(|a| a.k == K::Text).count()
        } else {
            (dc.chars.max(1) as usize).min(n)
        };
        drop_n = atoms.iter().take(want).take_while(|a| a.k == K::Text).count();
        if drop_n > 0 {
            // frei gewählter Text der Initiale ersetzt die Anzeige der ersten Zeichen
            for (a, c) in atoms.iter_mut().take(drop_n).zip(free.iter()) {
                a.ch = *c;
                a.alt = None;
            }
            let b0 = match (&first_fa, fmt.drop_style.is_empty()) {
                (Some((f0, a0)), false) => {
                    let mut f2 = f0.clone();
                    f2.apply(&doc.styles.char_style_props(&fmt.drop_style));
                    sty_of(doc, cx, &f2, a0, dark, false, false, false)
                }
                _ => stys[atoms[0].st as usize].clone(),
            };
            let (lh, _) = spaced(&fmt.line_spacing, b0.asc, b0.desc);
            let lines = dc.lines.min(20) as f32;
            let target = (lines - 1.0) * lh + b0.asc * 0.7;
            let size = (target / 0.7).clamp(1.0, 2000.0);
            let (asc, desc) = fonts::metrics(b0.font, size);
            let big = Sty { size, asc, desc, dy: b0.dy + (lines - 1.0) * lh, ..b0 };
            let bs = intern(&mut stys, big);
            for a in atoms.iter_mut().take(drop_n) {
                a.st = bs;
                let sty = &stys[bs as usize];
                a.w = match &a.alt {
                    Some(t) => sty.width(t),
                    None => sty.adv(a.ch),
                };
            }
            let gap = fin(dc.gap, 0.0).clamp(0.0, 500.0) + stys[bs as usize].size * 0.05;
            if let Some(a) = atoms.get_mut(drop_n - 1) {
                a.w += gap;
            }
            drop_w = atoms[..drop_n].iter().map(|a| a.w).sum();
            drop_lh = lh;
        }
    }
    // Paarweise Unterschneidung: der Paarwert zählt zur Breite des linken Zeichens
    for i in drop_n..n.saturating_sub(1) {
        if atoms[i].k == K::Text && atoms[i + 1].k == K::Text && atoms[i].st == atoms[i + 1].st {
            let sty = &stys[atoms[i].st as usize];
            // Tabellenziffern: zwischen Ziffern keine Unterschneidung (alle Ziffern bleiben gleich breit)
            let tab_digits = sty.fx.feat & 4 != 0 && atoms[i].last_char().is_ascii_digit() && atoms[i + 1].first_char().is_ascii_digit();
            if sty.kern && !tab_digits {
                let kw = sty.kern_w(atoms[i].last_char(), atoms[i + 1].first_char());
                atoms[i].w = (atoms[i].w + kw).max(0.0);
            }
        }
    }
    // Silbentrennung
    if fmt.hyphenate {
        let h_end = (fmt.hyph_end as usize).clamp(1, 30);
        let h_start = (fmt.hyph_start as usize).clamp(1, 30);
        let h_min = (fmt.hyph_min_word as usize).clamp(2, 60).max(h_end + h_start);
        let mut i = drop_n;
        while i < n {
            if atoms[i].k == K::Text && orig[i].is_alphabetic() {
                let s0 = i;
                while i < n && atoms[i].k == K::Text && orig[i].is_alphabetic() {
                    i += 1;
                }
                let caps = fmt.hyph_no_caps && orig[s0..i].iter().all(|c| !c.is_lowercase());
                if i - s0 >= h_min && !caps {
                    let w: String = orig[s0..i].iter().collect();
                    let scope = stys[atoms[s0].st as usize].scope;
                    for j in crate::ownwrite::lang::hyphenate_in(&w, scope) {
                        if j >= h_end && j + h_start <= i - s0 {
                            atoms[s0 + j - 1].brk = true;
                            atoms[s0 + j - 1].hyph = true;
                        }
                    }
                }
            } else {
                i += 1;
            }
        }
    }
    Prep { atoms, stys, base, drop_n, drop_lines: if drop_n > 0 { dc.lines.min(20) } else { 0 }, drop_w, drop_lh, page_fields, cls: Vec::new(), levels: Vec::new() }
}

/// Textrichtung des Absatzes: bestimmt die Bidi-Ebenen (nur, wenn rechts-nach-links-Text vorkommt oder der Absatz
/// rechts nach links läuft) und wählt die arabischen Präsentationsformen, sofern die Schrift sie hat.
pub(super) fn set_dir(pr: &mut Prep, rtl: bool) {
    use crate::ownwrite::bidi::{self, Class};
    pr.cls.clear();
    pr.levels.clear();
    let ctl = |c: char| matches!(c as u32, 0x200E | 0x200F | 0x061C | 0x202A..=0x202E | 0x2066..=0x2069);
    let cls: Vec<Class> = pr
        .atoms
        .iter()
        .map(|a| match a.k {
            K::Text => bidi::class(a.ch),
            K::Nbsp => Class::CS,
            K::Space | K::Break => Class::WS,
            K::Tab => Class::S,
            K::Soft => Class::BN,
            K::Zero if ctl(a.ch) => bidi::class(a.ch),
            K::Zero | K::Frame(_, false) => Class::BN,
            K::Field | K::Note(_) | K::Frame(_, true) | K::Control => Class::ON,
        })
        .collect();
    if !rtl && !bidi::needs_bidi(&cls) {
        return;
    }
    // arabische Formen (nur mit vorhandenen Zeichen der Schrift; sonst bleibt der Grundbuchstabe)
    if pr.atoms.iter().any(|a| a.k == K::Text && bidi::is_arabic_letter(a.ch)) {
        let mut i = 0;
        let n = pr.atoms.len();
        while i < n {
            if pr.atoms[i].k != K::Text || pr.atoms[i].alt.is_some() {
                i += 1;
                continue;
            }
            let s0 = i;
            while i < n && pr.atoms[i].k == K::Text && pr.atoms[i].alt.is_none() {
                i += 1;
            }
            let chars: Vec<char> = pr.atoms[s0..i].iter().map(|a| a.ch).collect();
            let mut prev_done = false;
            for (k, (c, lig)) in bidi::shape_arabic(&chars).into_iter().enumerate() {
                let a = &pr.atoms[s0 + k];
                let st = pr.sty(a.st).clone();
                if lig {
                    // Alif in einer Lam-Alif-Ligatur: nur leer, wenn das Lam wirklich ersetzt wurde
                    if prev_done {
                        let a = &mut pr.atoms[s0 + k];
                        a.alt = Some("".into());
                        a.w = 0.0;
                    }
                    prev_done = false;
                } else if c != chars[k] && fonts::has_glyph(st.font, c) {
                    let a = &mut pr.atoms[s0 + k];
                    a.ch = c;
                    a.w = st.adv(c);
                    prev_done = true;
                } else {
                    prev_done = false;
                }
            }
        }
    }
    let br: Vec<i32> = pr.atoms.iter().zip(&cls).map(|(a, c)| if *c == Class::ON && a.k == K::Text { bidi::bracket(a.ch) } else { 0 }).collect();
    pr.levels = bidi::levels(&cls, &br, u8::from(rtl));
    pr.cls = cls;
}

/// Breite Zeichen (CJK, Vollbreite) eines Textgitters mit Zeichen auf ganze Zellen der Breite `cell` bringen. Die
/// Zusatzbreite steckt im Zeichenabstand des Aussehens, damit der Zeichner dieselben Positionen erhält.
pub(super) fn snap_chars(pr: &mut Prep, cell: f32) {
    if !(cell.is_finite() && cell > 0.5) {
        return;
    }
    let wide = |c: char| matches!(c as u32, 0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA000..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6);
    for i in 0..pr.atoms.len() {
        let a = &pr.atoms[i];
        if a.k != K::Text || a.alt.is_some() || !wide(a.ch) {
            continue;
        }
        let n = (a.w / cell - 0.05).ceil().clamp(1.0, 100.0);
        let extra = n * cell - a.w;
        if extra.abs() < 0.01 {
            continue;
        }
        let mut st = pr.sty(a.st).clone();
        st.spacing += extra;
        let si = intern(&mut pr.stys, st);
        let a = &mut pr.atoms[i];
        a.st = si;
        a.w = n * cell;
    }
}
/// Absatz mit ausgeblendeten Textmarken-Bereichen als verborgenem Text; `None`, wenn nichts ausgeblendet ist.
fn hidden_marks(doc: &Doc, cx: &Cx, nums: &Numbers, p: &Para, s: u32, b: usize) -> Option<Para> {
    if cx.show_hidden || nums.prop_marks().is_empty() {
        return None;
    }
    let n = p.len();
    let mut rngs: Vec<(usize, usize)> = Vec::new();
    for (name, a, e) in nums.prop_marks() {
        if a.s != s || a.b > b || e.is_some_and(|e| e.b < b) || (e.is_none() && a.b != b) {
            continue;
        }
        if !fields::bookmark_hidden(doc, nums, cx, name, *a) {
            continue;
        }
        let from = if a.b == b { a.o + 1 } else { 0 };
        let to = match e {
            Some(e) if e.b == b => e.o,
            _ => n,
        };
        if to > from {
            rngs.push((from.min(n), to.min(n)));
        }
    }
    if rngs.is_empty() {
        return None;
    }
    let mut q = p.clone();
    for (a, e) in rngs {
        q.restyle(a, e, &mut |at| at.p.hidden = Some(true));
    }
    Some(q)
}

/// Zeilenhöhe und Grundlinie (ab Oberkante) aus Ober-/Unterlänge nach dem Zeilenabstand.
pub(super) fn spaced(ls: &LineSpacing, top: f32, bot: f32) -> (f32, f32) {
    let nat = (top + bot).max(0.1);
    let h = match *ls {
        LineSpacing::Prop(f) => nat * fin(f, 1.0).clamp(0.05, 20.0),
        LineSpacing::AtLeast(v) => nat.max(fin(v, 0.0).min(5000.0)),
        LineSpacing::Leading(v) => nat + fin(v, 0.0).clamp(0.0, 5000.0),
        LineSpacing::Fixed(v) => fin(v, nat).clamp(0.5, 5000.0),
    };
    let base = match *ls {
        LineSpacing::Prop(_) => top * h / nat,
        _ => (h - bot).max(0.0),
    };
    (h, base)
}

/// Lage der Zeilen eines Absatzes im Absatzbereich (Breite `w`, Ursprung 0).
#[derive(Clone, Debug)]
pub(super) struct Geo {
    pub w: f32,
    /// Textbeginn der Folgezeilen / der ersten Zeile, Einzug rechts.
    pub left: f32,
    pub first: f32,
    pub right: f32,
    /// Ursprung der Tabulatoren (linker Einzug).
    pub tab0: f32,
    pub tabs: Vec<Tab>,
    pub deftab: f32,
    pub align: Align,
    pub ls: LineSpacing,
    /// Listennummer bzw. Notenzeichen der ersten Zeile.
    pub label: Option<Seg>,
    /// Blocksatz: Ausrichtung der letzten Zeile, einzelnes Wort strecken.
    pub align_last: Align,
    pub justify_single: bool,
    /// Silbentrennung: Trennzone (pt) und höchstens so viele Trennungen nacheinander (0 = beliebig).
    pub hyph_zone: f32,
    pub hyph_max: u8,
    /// Rechts nach links: Einzüge, Tabulatoren und Ausrichtung gelten vom rechten Rand aus.
    pub rtl: bool,
}

/// Geometrie eines Absatzes; `list` = Listennummer, `note` = (Notenzeichen, Zeichenvorlage) vor dem ersten Absatz
/// einer Note.
#[allow(clippy::too_many_arguments)]
pub(super) fn geo(doc: &Doc, cx: &Cx, p: &Para, fmt: &ParaFmt, w: f32, list: Option<&ListLabel>, note: Option<(&str, &str)>, dark: bool) -> Geo {
    let w = fin(w, 20.0).max(20.0);
    let lim = |v: f32| fin(v, 0.0).clamp(-w, w - 10.0);
    let il = lim(fmt.indent_left);
    let ir = fin(fmt.indent_right, 0.0).clamp(-w, (w - 10.0 - il.max(0.0)).max(0.0));
    let deftab = if doc.set.tab.is_finite() && doc.set.tab >= 1.0 { doc.set.tab } else { 35.4 };
    let first = if fmt.indent_auto { il + fin(doc.styles.para_style_char(&p.style).size, 12.0).clamp(1.0, 500.0) } else { il + fin(fmt.indent_first, 0.0) };
    let mut g = Geo {
        w,
        left: il,
        first: lim(first),
        right: ir,
        tab0: if cx.tabs_from_margin { 0.0 } else { il },
        tabs: fmt.tabs.iter().filter(|t| t.pos.is_finite()).cloned().collect(),
        deftab,
        align: fmt.align,
        ls: fmt.line_spacing,
        label: None,
        align_last: fmt.align_last,
        justify_single: fmt.justify_single,
        hyph_zone: fin(fmt.hyph_zone, 0.0).clamp(0.0, 1000.0),
        hyph_max: fmt.hyph_max,
        rtl: false,
    };
    let label_sty = |cs: &str| {
        let mut f = doc.styles.para_style_char(&p.style);
        if !cs.is_empty() {
            f.apply(&doc.styles.char_style_props(cs));
        }
        sty_of(doc, cx, &f, &Attr::default(), dark, false, false, false)
    };
    if let Some(l) = list {
        let lv = &l.level;
        let text_at = lim(il + fin(lv.text_at, 0.0));
        let lab = lim(il + fin(lv.label_at, 0.0));
        g.left = text_at;
        g.first = text_at;
        if !l.text.is_empty() {
            let mut st = label_sty(&lv.char_style);
            let rs = fin(lv.rel_size, 100.0).clamp(10.0, 500.0);
            if (rs - 100.0).abs() > 0.01 {
                st.size = (st.size * rs / 100.0).clamp(1.0, 2000.0);
                let (a, d) = fonts::metrics(st.font, st.size);
                st.asc = a;
                st.desc = d;
            }
            if lv.color >> 24 != 0 {
                st.color = lv.color;
            }
            let pic = !lv.image.is_empty() && matches!(lv.kind, NumKind::Bullet(_));
            let lw = if pic { st.size } else { st.width(&l.text) };
            let lx = match lv.align {
                Align::Right => lab - lw,
                Align::Center => lab - lw / 2.0,
                _ => lab,
            };
            let end = lx + lw;
            let tab_to = if fin(lv.tab_at, 0.0) > 0.0 { lim(il + lv.tab_at) } else { text_at };
            g.first = lim(match lv.follow {
                Follow::Tab => {
                    if end <= tab_to + 0.01 {
                        tab_to
                    } else {
                        il + ((end - il) / deftab).floor() * deftab + deftab
                    }
                }
                Follow::Space => end + st.adv(' '),
                Follow::Nothing => end,
            });
            let mut sg = st.seg(lx, lw, if pic { String::new() } else { l.text.clone() }, 0, 0);
            if pic {
                sg.img = Some(lv.image.clone().into_boxed_str());
            }
            g.label = Some(sg);
        }
    } else if let Some((text, cs)) = note {
        if !text.is_empty() {
            let st = label_sty(cs);
            let lw = st.width(text);
            let lx = g.first;
            let end = lx + lw;
            g.first = lim(if end + 1.0 <= il { il } else { end + st.adv(' ') });
            g.label = Some(st.seg(lx, lw, text.to_string(), 0, 0));
        }
    }
    g
}

/// Eingebettetes Element in einer Zeile.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PObj {
    pub i: usize,
    pub x: f32,
    pub w: f32,
    pub k: K,
}

/// Umbrochene Zeile, relativ zum Absatzbereich.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PLine {
    pub start: usize,
    pub end: usize,
    /// Textbereich der Zeile (nach Einzügen).
    pub lx: f32,
    pub lw: f32,
    pub h: f32,
    pub base: f32,
    pub xs: Vec<f32>,
    pub segs: Vec<Seg>,
    pub label: Option<Seg>,
    pub first: bool,
    pub last: bool,
    /// Endet mit erzwungenem Umbruch.
    pub forced: bool,
    pub objs: Vec<PObj>,
    pub notes: Vec<u32>,
    /// Endet mit Trennstrich; Zeilenumbruch mit „Leeren“.
    pub hyph: bool,
    pub clear: BreakClear,
}

/// Breite eines Tabulators an x und sein Füllzeichen.
fn tab_w(pr: &Prep, g: &Geo, i: usize, x: f32) -> (f32, Option<char>) {
    let rel = x - g.tab0;
    let mut best: Option<(f32, TabKind, Option<char>, Option<char>)> = None;
    for t in &g.tabs {
        if t.pos > rel + 0.01 && best.is_none_or(|b| t.pos < b.0) {
            best = Some((t.pos, t.kind, t.fill, t.dec));
        }
    }
    // Hängender Einzug: der linke Einzug wirkt als Tabulator
    if rel < -0.01 && best.is_none_or(|b| b.0 > 0.0) {
        best = Some((0.0, TabKind::Left, None, None));
    }
    let (pos, kind, fill, decc) = best.unwrap_or((((rel / g.deftab).floor() + 1.0) * g.deftab, TabKind::Left, None, None));
    let target = g.tab0 + pos;
    let follow = |dec: bool| {
        let mut s = 0.0;
        for a in &pr.atoms[(i + 1).min(pr.atoms.len())..] {
            match a.k {
                K::Tab | K::Break => break,
                K::Text if dec && decc.map_or(matches!(a.ch, ',' | '.'), |d| a.ch == d) => break,
                _ => s += a.w,
            }
        }
        s
    };
    let w = match kind {
        TabKind::Left => target - x,
        TabKind::Right => target - x - follow(false),
        TabKind::Center => target - x - follow(false) / 2.0,
        TabKind::Decimal => target - x - follow(true),
    };
    (fin(w, 0.0).max(0.0), fill)
}

/// Baut eine Zeile ab Zeichen `start` (Zeile Nummer `li` des Absatzes); `bounds` begrenzt den Textbereich
/// zusätzlich (Umlauf um Rahmen). `allow_hy` = am Zeilenende darf getrennt werden.
pub(super) fn line(pr: &Prep, g: &Geo, start: usize, li: usize, bounds: (f32, f32), allow_hy: bool) -> PLine {
    let n = pr.atoms.len();
    let start = start.min(n);
    let first = start == 0;
    let mut left = if first { g.first } else { g.left };
    if pr.drop_n > 0 && li > 0 && li < pr.drop_lines as usize {
        left = left.max(g.first + pr.drop_w);
    }
    // rechts nach links: der Umlaufbereich wird gespiegelt, gesetzt wird vom Textbeginn aus
    let bounds = if g.rtl { (g.w - bounds.1, g.w - bounds.0) } else { bounds };
    let lo = left.max(bounds.0);
    let hi = (g.w - g.right).min(bounds.1).max(lo + 1.0);
    let mut ws: Vec<f32> = Vec::with_capacity(64);
    let mut fills: Vec<(usize, Option<char>)> = Vec::new();
    let mut x = lo;
    let mut end = n;
    let mut forced = false;
    let mut hy = false;
    let mut cand: Option<(usize, bool)> = None;
    // letzte Umbruchstelle ohne Trennung und Ende des Textes davor (für die Trennzone)
    let mut plain: Option<(usize, f32)> = None;
    let mut clear = BreakClear::None;
    let mut any = false;
    let mut i = start;
    while i < n {
        let a = &pr.atoms[i];
        match a.k {
            K::Break => {
                ws.push(0.0);
                end = i + 1;
                forced = true;
                clear = a.clear;
                break;
            }
            K::Space => {
                ws.push(a.w);
                if plain.is_none_or(|p| p.0 != i) {
                    plain = Some((i + 1, x));
                } else {
                    plain = plain.map(|p| (i + 1, p.1));
                }
                x += a.w;
                cand = Some((i + 1, false));
                i += 1;
                continue;
            }
            K::Zero | K::Soft | K::Frame(_, false) => {
                ws.push(0.0);
                if a.brk {
                    if !a.hyph {
                        cand = Some((i + 1, false));
                        plain = Some((i + 1, x));
                    } else if allow_hy && x + pr.hyph_w(a) <= hi + 0.01 {
                        cand = Some((i + 1, true));
                    }
                }
                i += 1;
                continue;
            }
            _ => {}
        }
        let w = if a.k == K::Tab {
            let (w, f) = tab_w(pr, g, i, x);
            fills.push((i, f));
            w
        } else {
            a.w
        };
        if any && x + w > hi + 0.01 && i >= pr.drop_n {
            match cand {
                // Trennzone: bleibt ohne Trennung höchstens so viel Platz frei, nicht trennen
                Some((_, true)) if g.hyph_zone > 0.0 && plain.is_some_and(|p| p.0 > start && hi - p.1 <= g.hyph_zone + 0.01) => {
                    end = plain.map(|p| p.0).unwrap_or(i);
                }
                Some((e, h)) => {
                    end = e;
                    hy = h;
                }
                None => end = i,
            }
            break;
        }
        ws.push(w);
        x += w;
        any = true;
        if a.brk {
            if !a.hyph {
                cand = Some((i + 1, false));
                plain = Some((i + 1, x));
            } else if allow_hy && x + pr.hyph_w(a) <= hi + 0.01 {
                cand = Some((i + 1, true));
            }
        }
        i += 1;
    }
    let end = end.clamp(start, n);
    ws.truncate(end - start);
    while ws.len() < end - start {
        ws.push(0.0);
    }
    let mut ce = end;
    while ce > start && matches!(pr.atoms[ce - 1].k, K::Space | K::Break | K::Zero | K::Soft | K::Frame(_, false)) {
        ce -= 1;
    }
    let hw = if hy && end > start { pr.hyph_w(&pr.atoms[end - 1]) } else { 0.0 };
    let cw: f32 = ws[..ce - start].iter().sum::<f32>() + hw;
    let last = end >= n && !forced;
    let free = (hi - lo - cw).max(0.0);
    let last_tab = fills.iter().filter(|t| t.0 < end).map(|t| t.0).max();
    let from = last_tab.map(|t| t + 1).unwrap_or(start);
    // Blocksatz: die letzte Zeile (und Zeilen vor einem Zeilenumbruch) nach „Letzte Zeile“ ausrichten
    let align = match g.align {
        Align::Justify if last || forced => match g.align_last {
            Align::Center => Align::Center,
            Align::Justify => Align::Justify,
            _ => Align::Left,
        },
        a => a,
    };
    // Zusatzbreite je Zeichen beim Strecken eines einzelnen Worts
    let mut letter = 0.0f32;
    let (off, stretch) = match align {
        Align::Right => (free, 0.0),
        Align::Center => (free / 2.0, 0.0),
        Align::Justify => {
            let cnt = (from..ce).filter(|&j| pr.atoms[j].k == K::Space).count();
            if cnt > 0 {
                (0.0, free / cnt as f32)
            } else {
                if (last || forced) && g.justify_single {
                    let chars: usize = (from..ce).filter(|&j| matches!(pr.atoms[j].k, K::Text | K::Nbsp)).map(|j| pr.atoms[j].nchars()).sum();
                    if chars > 1 {
                        letter = free / (chars - 1) as f32;
                    }
                }
                (0.0, 0.0)
            }
        }
        _ => (0.0, 0.0),
    };
    let last_letter = if letter > 0.0 { (from..ce).rev().find(|&j| matches!(pr.atoms[j].k, K::Text | K::Nbsp)) } else { None };
    let mut segs: Vec<Seg> = Vec::new();
    let mut objs = Vec::new();
    let mut notes = Vec::new();
    // Endbreiten der Zeichen (mit Blocksatz-Zuschlag)
    let wv: Vec<f32> = (start..end)
        .map(|i| {
            let a = &pr.atoms[i];
            let mut w = ws[i - start];
            if stretch > 0.0 && a.k == K::Space && i >= from && i < ce {
                w += stretch;
            }
            if letter > 0.0 && matches!(a.k, K::Text | K::Nbsp) && i >= from && i < ce {
                let n = a.nchars() - usize::from(Some(i) == last_letter);
                w += letter * n as f32;
            }
            w
        })
        .collect();
    // Reihenfolge vom Zeilenanfang (Textbeginn: links bzw. bei rechts nach links rechts) zum Zeilenende und
    // Einbettungsebene je Zeichen. Ohne Bidi: logische Reihenfolge.
    let para_odd = g.rtl;
    let bidi = para_odd || !pr.levels.is_empty();
    let lvl: Vec<u8> = if !pr.levels.is_empty() {
        crate::ownwrite::bidi::line_levels(&pr.cls, &pr.levels, start, end, u8::from(para_odd))
    } else {
        vec![u8::from(para_odd); end - start]
    };
    let ord: Vec<usize> = if bidi {
        let mut v: Vec<usize> = crate::ownwrite::bidi::visual(&lvl).into_iter().map(|k| k + start).collect();
        if para_odd {
            v.reverse();
        }
        v
    } else {
        (start..end).collect()
    };
    let odd_of = |i: usize| lvl.get(i - start).copied().unwrap_or(0) % 2 == 1;
    // (Aussehen, x, Breite, Text, Beginn, Länge, endet mit Leerzeichen, letztes Zeichen, rechts nach links)
    type Cur = (u16, f32, f32, String, usize, usize, bool, usize, bool);
    let mut cur: Option<Cur> = None;
    let flush = |cur: &mut Option<Cur>, segs: &mut Vec<Seg>| {
        if let Some((st, x, w, t, s0, len, _, _, _)) = cur.take() {
            // im Textfluss gesammelt; bei rechts nach links steht der Text am Bildschirm umgekehrt
            let t = if para_odd { t.chars().rev().collect() } else { t };
            segs.push(pr.sty(st).seg(x, w, t, s0, len));
        }
    };
    let mut xpos = vec![0.0f32; end - start];
    let mut x = lo + off;
    for &i in &ord {
        let a = &pr.atoms[i];
        let w = wv[i - start];
        xpos[i - start] = x;
        let odd = odd_of(i);
        match a.k {
            K::Text | K::Space | K::Nbsp => {
                let sp = a.k != K::Text;
                // Fortsetzen: gleiches Aussehen, nicht nach Leerzeichen, im Textfluss benachbart, gleiche Richtung
                let adj = |c: &Cur| if !bidi { true } else if odd == para_odd { i == c.7 + 1 } else { i + 1 == c.7 };
                let ext = matches!(&cur, Some(c) if c.0 == a.st && !(c.6 && !sp) && c.8 == odd && adj(c));
                if !ext {
                    flush(&mut cur, &mut segs);
                    cur = Some((a.st, x, 0.0, String::new(), i, 0, false, i, odd));
                }
                if let Some(c) = cur.as_mut() {
                    c.2 += w;
                    c.4 = c.4.min(i);
                    c.5 += 1;
                    c.6 = sp;
                    c.7 = i;
                    match &a.alt {
                        Some(t) => c.3.push_str(t),
                        None => c.3.push(if odd { crate::ownwrite::bidi::mirror(a.ch) } else { a.ch }),
                    }
                }
            }
            K::Tab => {
                flush(&mut cur, &mut segs);
                if let Some(fill) = fills.iter().find(|f| f.0 == i).and_then(|f| f.1) {
                    let st = pr.sty(a.st);
                    let fw = st.adv(fill);
                    if fw > 0.1 && w > fw {
                        let k = ((w / fw).floor() as usize).min(2000);
                        let fx = x + w - k as f32 * fw;
                        segs.push(st.seg(fx, k as f32 * fw, fill.to_string().repeat(k), i, 1));
                    }
                }
            }
            K::Field | K::Note(_) => {
                flush(&mut cur, &mut segs);
                if let Some(rest) = a.alt.as_deref().and_then(|t| t.strip_prefix('\u{1}')) {
                    // kombinierte Zeichen: zwei Textstücke übereinander, jedes in der Mitte der Zeichenbreite
                    let mut it = rest.split('\u{2}');
                    let down: u16 = it.next().and_then(|v| v.parse().ok()).unwrap_or(a.st);
                    let (top, bot) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                    // Zweizeilig als Zeichenformat: Vollformat und Klammern folgen
                    let full: Option<u16> = it.next().and_then(|v| v.parse().ok());
                    let (open, close) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
                    let (su, sd) = (pr.sty(a.st), pr.sty(down));
                    let (wt, wb) = (su.width(top), sd.width(bot));
                    let (ow, cw) = match full {
                        Some(f) => (pr.sty(f).width(open), pr.sty(f).width(close)),
                        None => (0.0, 0.0),
                    };
                    let (bx, bw) = (x + ow, (w - ow - cw).max(0.0));
                    if !top.is_empty() {
                        segs.push(su.seg(bx + (bw - wt) / 2.0, wt, top.to_string(), i, 1));
                    }
                    if !bot.is_empty() {
                        segs.push(sd.seg(bx + (bw - wb) / 2.0, wb, bot.to_string(), i, 0));
                    }
                    if let Some(f) = full {
                        if !open.is_empty() {
                            segs.push(pr.sty(f).seg(x, ow, open.to_string(), i, 0));
                        }
                        if !close.is_empty() {
                            segs.push(pr.sty(f).seg(x + w - cw, cw, close.to_string(), i, 0));
                        }
                    }
                } else if let Some(t) = &a.alt {
                    if !t.is_empty() {
                        segs.push(pr.sty(a.st).seg(x, w, t.to_string(), i, 1));
                    }
                }
                if let K::Note(id) = a.k {
                    notes.push(id);
                }
            }
            K::Frame(..) | K::Control => {
                flush(&mut cur, &mut segs);
                objs.push(PObj { i, x, w, k: a.k });
            }
            _ => flush(&mut cur, &mut segs),
        }
        x += w;
    }
    flush(&mut cur, &mut segs);
    // Schreibmarke vor jedem Zeichen: Kante am Textbeginn des Zeichens (gegenläufige Zeichen: die andere Kante)
    let mut xs = Vec::with_capacity(end - start + 1);
    if bidi {
        for i in start..end {
            let (x0, w) = (xpos[i - start], wv[i - start]);
            xs.push(if odd_of(i) == para_odd { x0 } else { x0 + w });
        }
        xs.push(if end > start {
            let j = end - 1;
            let (x0, w) = (xpos[j - start], wv[j - start]);
            if odd_of(j) == para_odd {
                x0 + w
            } else {
                x0
            }
        } else {
            lo + off
        });
    } else {
        xs.extend(xpos.iter().copied());
        xs.push(x);
    }
    if letter > 0.0 {
        // gestrecktes Wort: der Zeichner verteilt die Zusatzbreite über den Zeichenabstand
        for sg in segs.iter_mut() {
            if sg.len > 0 && sg.start >= from && sg.start < ce && matches!(pr.atoms.get(sg.start).map(|a| a.k), Some(K::Text | K::Nbsp)) {
                sg.spacing += letter;
            }
        }
    }
    if hy && end > start {
        let a = &pr.atoms[end - 1];
        segs.push(pr.sty(a.st).seg(x, hw, "-".into(), end, 0));
    }
    // Höhe
    let (mut top, mut bot, mut has) = (0.0f32, 0.0f32, false);
    for (i, a) in pr.atoms.iter().enumerate().take(end).skip(start) {
        if i < pr.drop_n {
            continue;
        }
        match a.k {
            K::Zero | K::Break | K::Soft | K::Frame(_, false) => continue,
            K::Frame(_, true) => {
                top = top.max(a.up);
                has = true;
                continue;
            }
            _ => {}
        }
        let st = pr.sty(a.st);
        top = top.max(st.asc - st.dy);
        bot = bot.max(st.desc + st.dy);
        if a.k == K::Control {
            top = top.max(a.up);
        }
        has = true;
    }
    if !has {
        let st = if start < n && start >= pr.drop_n { pr.sty(pr.atoms[start].st) } else { pr.sty(pr.base) };
        top = st.asc;
        bot = st.desc;
    }
    let (h, base) = spaced(&g.ls, top, bot);
    let mut label = if first { g.label.clone() } else { None };
    let mut lx = lo;
    if para_odd {
        // rechts nach links: alles am Absatzbereich spiegeln
        let gw = g.w;
        for v in xs.iter_mut() {
            *v = gw - *v;
        }
        for sg in segs.iter_mut().chain(label.iter_mut()) {
            sg.x = gw - sg.x - sg.w;
        }
        for o in objs.iter_mut() {
            o.x = gw - o.x - o.w;
        }
        lx = gw - hi;
    }
    PLine { start, end, lx, lw: hi - lo, h, base, xs, segs, label, first, last, forced, objs, notes, hyph: hy && end > start, clear }
}

/// Bricht den Absatz ab Zeichen `o` (Zeilennummer `li`) bis zum Ende in Zeilen um.
pub(super) fn break_from(pr: &Prep, g: &Geo, o: usize, li: usize) -> Vec<PLine> {
    let n = pr.atoms.len();
    let mut out = Vec::new();
    let mut o = o.min(n);
    let mut run = 0u32;
    loop {
        let allow = g.hyph_max == 0 || run < g.hyph_max as u32;
        let l = line(pr, g, o, li + out.len(), (f32::MIN, f32::MAX), allow);
        run = if l.hyph { run + 1 } else { 0 };
        let (e, last) = (l.end, l.last);
        out.push(l);
        if last || out.len() > 200_000 || (e <= o && o < n) {
            break;
        }
        o = e;
    }
    if pr.drop_n > 0 && li == 0 {
        let need = pr.drop_lines as usize;
        if out.len() < need {
            let extra = (need - out.len()) as f32 * pr.drop_lh;
            if let Some(l) = out.last_mut() {
                l.h += extra;
            }
        }
    }
    out
}

/// Bricht den ganzen Absatz in Zeilen um.
pub(super) fn break_all(pr: &Prep, g: &Geo) -> Vec<PLine> {
    break_from(pr, g, 0, 0)
}
