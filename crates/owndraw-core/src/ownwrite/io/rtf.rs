//! Rich Text Format (RTF) lesen und schreiben.
//!
//! Export: reines ASCII (Unicode als `\uN?`), Schrift-, Farb- und Formatvorlagentabelle, Absatz- und Zeicheneigenschaften,
//! Listen (`\pntext`/`\*\pn`), Tabellen mit verbundenen Zellen, PNG/JPEG-Bilder, Kopf-/Fußzeilen, Fuß-/Endnoten, Felder, Links.
//! Eigene Vorlagen werden als Unterschied zu den Grundwerten geschrieben, die eingebauten Vorlagen tragen die englischen
//! Namen („Normal“, „heading 1“ …) und werden beim Lesen wieder auf die deutschen Namen abgebildet.
//!
//! Import: Gruppenzustand wie in der Spezifikation (`{`/`}` sichern Zeichen-, Absatz- und Unicode-Zustand), unbekannte
//! Ziele (`\*`) werden übersprungen, abgeschnittene oder kaputte Eingaben ergeben trotzdem ein gültiges Dokument.

use super::text::*;
use super::Images;
use crate::ownwrite::fonts::Family;
use crate::ownwrite::style::{CharStyle, ParaStyle, LIST_BULLET, LIST_NUMBER};
use crate::ownwrite::*;
use std::collections::HashMap;
use std::sync::Arc;

// ------------------------------------------------------------------ Hilfen

/// pt → Twips.
fn tw(pt: f32) -> i32 {
    (pt * 20.0).round().clamp(-2_000_000.0, 2_000_000.0) as i32
}

/// Twips → pt.
fn pt(tw: i32) -> f32 {
    tw as f32 / 20.0
}

/// Eingebaute Vorlagen: deutscher Name ↔ englischer RTF-Name.
const NAMES: [(&str, &str); 19] = [
    ("Standard", "Normal"),
    ("Titel", "Title"),
    ("Untertitel", "Subtitle"),
    ("Textkörper", "Body Text"),
    ("Zitat", "Quote"),
    ("Vorformatierter Text", "Plain Text"),
    ("Beschriftung", "caption"),
    ("Kopfzeile", "header"),
    ("Fußzeile", "footer"),
    ("Fußnote", "footnote text"),
    ("Internetverknüpfung", "Hyperlink"),
    ("Liste", "List"),
    ("Überschrift 1", "heading 1"),
    ("Überschrift 2", "heading 2"),
    ("Überschrift 3", "heading 3"),
    ("Überschrift 4", "heading 4"),
    ("Überschrift 5", "heading 5"),
    ("Überschrift 6", "heading 6"),
    ("Überschrift 7", "heading 7"),
];

fn to_rtf_name(n: &str) -> String {
    let n = NAMES.iter().find(|(d, _)| *d == n).map(|(_, e)| *e).unwrap_or(n);
    n.replace(';', ",")
}

fn from_rtf_name(n: &str) -> String {
    let n = n.trim();
    if let Some(h) = n.strip_prefix("heading ").or_else(|| n.strip_prefix("Heading ")) {
        if let Ok(l @ 1..=9) = h.trim().parse::<u8>() {
            return format!("Überschrift {l}");
        }
    }
    NAMES.iter().find(|(_, e)| e.eq_ignore_ascii_case(n)).map(|(d, _)| d.to_string()).unwrap_or_else(|| n.to_string())
}

/// Schriftname für die Ausgabe: eingebaute Schriften unter ihrem Austauschnamen.
fn rtf_font(name: &str) -> String {
    match Family::ALL.iter().find(|f| f.name() == name) {
        Some(f) => f.export_name().to_string(),
        None => name.replace([';', '{', '}', '\\'], " "),
    }
}

/// Schreibt Text als RTF (ASCII, Unicode als `\uN?`).
fn esc(out: &mut String, s: &str) {
    for c in s.chars() {
        match c {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            '\t' => out.push_str("\\tab "),
            '\n' | LINE_BREAK => out.push_str("\\line "),
            '\u{c}' => out.push_str("\\page "),
            '\u{a0}' => out.push_str("\\~"),
            '\u{ad}' => out.push_str("\\-"),
            '\u{2011}' => out.push_str("\\_"),
            c if (c as u32) < 0x20 || c == OBJ => {}
            c if (c as u32) < 0x80 => out.push(c),
            c => {
                let mut b = [0u16; 2];
                for u in c.encode_utf16(&mut b) {
                    out.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
}

fn hex_enc(d: &[u8]) -> String {
    let mut s = String::with_capacity(d.len() * 2 + d.len() / 32 + 2);
    for (i, b) in d.iter().enumerate() {
        s.push_str(&format!("{b:02x}"));
        if i % 32 == 31 {
            s.push('\n');
        }
    }
    s
}

/// Bild als PNG oder JPEG-Bytes (andere Rasterformate werden nach PNG umgewandelt).
fn blip(bytes: &[u8]) -> Option<(&'static str, Vec<u8>, u32, u32)> {
    let (w, h) = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => Some(("pngblip", bytes.to_vec(), w, h)),
        image::ImageFormat::Jpeg => Some(("jpegblip", bytes.to_vec(), w, h)),
        _ => {
            if w == 0 || h == 0 || w > 12000 || h > 12000 {
                return None;
            }
            let img = image::load_from_memory(bytes).ok()?;
            let mut v = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut v), image::ImageFormat::Png).ok()?;
            Some(("pngblip", v, w, h))
        }
    }
}

// ------------------------------------------------------------------ Export

struct W<'a> {
    ex: Ex<'a>,
    fonts: Vec<String>,
    colors: Vec<u32>,
    pnum: HashMap<String, usize>,
    cnum: HashMap<String, usize>,
}

impl<'a> W<'a> {
    fn font(&mut self, name: &str) -> usize {
        let n = rtf_font(name);
        if let Some(i) = self.fonts.iter().position(|f| *f == n) {
            return i;
        }
        self.fonts.push(n);
        self.fonts.len() - 1
    }

    /// Farbtabellen-Nummer (0 = automatisch).
    fn color(&mut self, c: u32) -> usize {
        if c == 0 {
            return 0;
        }
        let c = c & 0xFF_FFFF;
        match self.colors.iter().position(|x| *x == c) {
            Some(i) => i + 1,
            None => {
                self.colors.push(c);
                self.colors.len()
            }
        }
    }

    /// Zeichenwörter (jeweils mit `\`), ohne abschließendes Leerzeichen.
    fn char_props(&mut self, c: &CharProps) -> String {
        let mut s = String::new();
        let flag = |s: &mut String, name: &str, v: Option<bool>| {
            if let Some(v) = v {
                s.push('\\');
                s.push_str(name);
                if !v {
                    s.push('0');
                }
            }
        };
        if let Some(f) = &c.font {
            let i = self.font(f);
            s.push_str(&format!("\\f{i}"));
        }
        if let Some(z) = c.size {
            s.push_str(&format!("\\fs{}", (z * 2.0).round().clamp(2.0, 3000.0) as i32));
        }
        flag(&mut s, "b", c.bold);
        flag(&mut s, "i", c.italic);
        if let Some(u) = c.underline {
            s.push_str(match u {
                LineKind::None => "\\ulnone",
                LineKind::Single => "\\ul",
                LineKind::Double => "\\uldb",
                LineKind::Bold => "\\ulth",
                LineKind::Dotted => "\\uld",
                LineKind::Dash => "\\uldash",
                LineKind::Wave => "\\ulwave",
            });
        }
        if let Some(k) = c.underline_color.filter(|k| *k != 0) {
            let i = self.color(k);
            s.push_str(&format!("\\ulc{i}"));
        }
        flag(&mut s, "ulw", c.words_only);
        if let Some(k) = c.strike {
            s.push_str(match k {
                Strike::None => "\\strike0",
                Strike::Double => "\\striked1",
                _ => "\\strike",
            });
        }
        if let Some(k) = c.caps {
            s.push_str(match k {
                Caps::Upper => "\\caps",
                Caps::Small => "\\scaps",
                _ => "\\caps0\\scaps0",
            });
        }
        if let Some(p) = c.pos {
            s.push_str(match p {
                VPos::Base => "\\nosupersub",
                VPos::Sup => "\\super",
                VPos::Sub => "\\sub",
            });
        }
        if let Some(k) = c.color {
            let i = self.color(k);
            s.push_str(&format!("\\cf{i}"));
        }
        if let Some(k) = c.highlight {
            let i = self.color(k);
            s.push_str(&format!("\\highlight{i}"));
        }
        if let Some(w) = c.scale_w {
            s.push_str(&format!("\\charscalex{}", w.round().clamp(1.0, 600.0) as i32));
        }
        if let Some(w) = c.spacing {
            s.push_str(&format!("\\expndtw{}", tw(w)));
        }
        flag(&mut s, "shad", c.shadow);
        flag(&mut s, "outl", c.outline);
        flag(&mut s, "v", c.hidden);
        s
    }

    fn border(&mut self, side: &str, b: &Border, pad: f32) -> String {
        if !b.visible() {
            return format!("\\brdr{side}\\brdrnone");
        }
        let st = match b.style {
            BorderStyle::Solid => "\\brdrs",
            BorderStyle::Dotted => "\\brdrdot",
            BorderStyle::Dashed => "\\brdrdash",
            BorderStyle::Double => "\\brdrdb",
        };
        let cf = self.color(b.color);
        format!("\\brdr{side}{st}\\brdrw{}\\brdrcf{cf}\\brsp{}", tw(b.w).clamp(1, 75), tw(pad).clamp(0, 31 * 20))
    }

    /// Absatzwörter (ohne Listen).
    fn para_props(&mut self, p: &ParaProps) -> String {
        let mut s = String::new();
        if let Some(a) = p.align {
            s.push_str(match a {
                Align::Left => "\\ql",
                Align::Center => "\\qc",
                Align::Right => "\\qr",
                Align::Justify => "\\qj",
            });
        }
        if let Some(v) = p.indent_left {
            s.push_str(&format!("\\li{}", tw(v)));
        }
        if let Some(v) = p.indent_right {
            s.push_str(&format!("\\ri{}", tw(v)));
        }
        if let Some(v) = p.indent_first {
            s.push_str(&format!("\\fi{}", tw(v)));
        }
        if let Some(v) = p.space_before {
            s.push_str(&format!("\\sb{}", tw(v).max(0)));
        }
        if let Some(v) = p.space_after {
            s.push_str(&format!("\\sa{}", tw(v).max(0)));
        }
        if let Some(l) = p.line_spacing {
            match l {
                LineSpacing::Prop(f) => s.push_str(&format!("\\sl{}\\slmult1", (f * 240.0).round().clamp(20.0, 24000.0) as i32)),
                LineSpacing::AtLeast(v) => s.push_str(&format!("\\sl{}\\slmult0", tw(v).max(1))),
                LineSpacing::Fixed(v) => s.push_str(&format!("\\sl-{}\\slmult0", tw(v).max(1))),
                LineSpacing::Leading(v) => s.push_str(&format!("\\sl{}\\slmult1", ((1.0 + v / 12.0) * 240.0).round().clamp(20.0, 24000.0) as i32)),
            }
        }
        if p.keep_next == Some(true) {
            s.push_str("\\keepn");
        }
        if p.keep_together == Some(true) {
            s.push_str("\\keep");
        }
        match p.widows.or(p.orphans) {
            Some(0) => s.push_str("\\nowidctlpar"),
            Some(_) => s.push_str("\\widctlpar"),
            None => {}
        }
        if p.break_before == Some(Break::Page) {
            s.push_str("\\pagebb");
        }
        if p.hyphenate == Some(true) {
            s.push_str("\\hyphpar");
        }
        if let Some(o) = p.outline_level.filter(|o| *o > 0) {
            s.push_str(&format!("\\outlinelevel{}", (o - 1).min(8)));
        }
        if let Some(b) = p.borders {
            let pad = b.pad;
            s.push_str(&self.border("t", &b.t, pad[2]));
            s.push_str(&self.border("l", &b.l, pad[0]));
            s.push_str(&self.border("b", &b.b, pad[3]));
            s.push_str(&self.border("r", &b.r, pad[1]));
        }
        if let Some(k) = p.bg.filter(|k| *k != 0) {
            let i = self.color(k);
            s.push_str(&format!("\\cbpat{i}"));
        }
        if let Some(tabs) = &p.tabs {
            for t in tabs.iter().take(40) {
                s.push_str(match t.kind {
                    TabKind::Left => "",
                    TabKind::Right => "\\tqr",
                    TabKind::Center => "\\tqc",
                    TabKind::Decimal => "\\tqdec",
                });
                match t.fill {
                    Some('.') => s.push_str("\\tldot"),
                    Some('-') => s.push_str("\\tlhyph"),
                    Some('_') => s.push_str("\\tlul"),
                    _ => {}
                }
                s.push_str(&format!("\\tx{}", tw(t.pos).max(0)));
            }
        }
        s
    }

    fn stylesheet(&mut self) -> String {
        let doc = self.ex.doc;
        let mut order: Vec<&ParaStyle> = doc.styles.para.iter().collect();
        order.sort_by_key(|s| s.name != "Standard");
        for (i, s) in order.iter().enumerate() {
            self.pnum.insert(s.name.clone(), i);
        }
        for (i, s) in doc.styles.chr.iter().enumerate() {
            self.cnum.insert(s.name.clone(), 1000 + i);
        }
        let mut out = String::from("{\\stylesheet");
        for (i, s) in order.iter().enumerate() {
            out.push_str(&format!("{{\\s{i}"));
            if let Some(b) = self.pnum.get(&s.parent) {
                out.push_str(&format!("\\sbasedon{b}"));
            }
            if let Some(n) = self.pnum.get(&s.next) {
                out.push_str(&format!("\\snext{n}"));
            }
            let c = self.char_props(&s.c);
            let p = self.para_props(&s.p);
            out.push_str(&c);
            out.push_str(&p);
            out.push(' ');
            esc(&mut out, &to_rtf_name(&s.name));
            out.push_str(";}\n");
        }
        for (i, s) in doc.styles.chr.iter().enumerate() {
            out.push_str(&format!("{{\\*\\cs{}\\additive", 1000 + i));
            if let Some(b) = self.cnum.get(&s.parent) {
                out.push_str(&format!("\\sbasedon{b}"));
            }
            let c = self.char_props(&s.c);
            out.push_str(&c);
            out.push(' ');
            esc(&mut out, &to_rtf_name(&s.name));
            out.push_str(";}\n");
        }
        out.push_str("}\n");
        out
    }

    /// Inhalt eines Absatzes (Läufe, Felder, Noten, Bilder).
    fn content(&mut self, p: &Para, out: &mut String) {
        let mut link = String::new();
        for r in &p.runs {
            if r.a.del > 0 {
                continue;
            }
            if r.a.link != link {
                if !link.is_empty() {
                    out.push_str("}}");
                }
                link = r.a.link.clone();
                if !link.is_empty() {
                    out.push_str("{\\field{\\*\\fldinst HYPERLINK \"");
                    esc(out, &link.replace('"', "%22"));
                    out.push_str("\"}{\\fldrslt ");
                }
            }
            match &r.a.inl {
                Some(i) => self.inline(i, &r.a, out),
                None => {
                    let t = r.t.replace(OBJ, "");
                    if t.is_empty() {
                        continue;
                    }
                    let mut props = self.char_props(&r.a.p);
                    if !r.a.cs.is_empty() {
                        if let Some(n) = self.cnum.get(&r.a.cs) {
                            props = format!("\\cs{n}{props}");
                        }
                    }
                    if props.is_empty() {
                        esc(out, &t);
                    } else {
                        out.push('{');
                        out.push_str(&props);
                        out.push(' ');
                        esc(out, &t);
                        out.push('}');
                    }
                }
            }
        }
        if !link.is_empty() {
            out.push_str("}}");
        }
    }

    fn inline(&mut self, i: &Inline, a: &Attr, out: &mut String) {
        let props = self.char_props(&a.p);
        let group = |out: &mut String, props: &str, text: &str| {
            if props.is_empty() {
                esc(out, text);
            } else {
                out.push('{');
                out.push_str(props);
                out.push(' ');
                esc(out, text);
                out.push('}');
            }
        };
        match i {
            Inline::Field(f) => {
                let instr = match f {
                    Field::PageNumber { .. } => Some("PAGE".to_string()),
                    Field::PageCount => Some("NUMPAGES".to_string()),
                    Field::Date { fixed: None, .. } => Some("DATE \\\\@ \"dd.MM.yyyy\"".to_string()),
                    Field::Time { fixed: None, .. } => Some("TIME \\\\@ \"HH:mm\"".to_string()),
                    _ => None,
                };
                let text = self.ex.fx.text(self.ex.doc, f);
                match instr {
                    Some(ins) => {
                        out.push_str(&format!("{{\\field{{\\*\\fldinst {ins}}}{{\\fldrslt "));
                        group(out, &props, &text);
                        out.push_str("}}");
                    }
                    None => group(out, &props, &text),
                }
            }
            Inline::Note(id) => {
                let Some(n) = self.ex.doc.notes.get(id) else { return };
                let (story, end) = (n.story, n.end);
                out.push_str("{\\super\\chftn}{\\footnote");
                if end {
                    out.push_str("\\ftnalt");
                }
                out.push(' ');
                self.blocks(story, out, false, "\\par\n", "{\\super\\chftn } ");
                out.push_str("}\n");
            }
            Inline::Frame(id) => {
                let Some(fr) = self.ex.doc.frames.get(id) else { return };
                match frame_bytes(self.ex.doc, fr, self.ex.imgs).and_then(|b| blip(&b)) {
                    Some((kind, data, pw, ph)) => {
                        out.push_str("{\\pict");
                        if !fr.alt.is_empty() {
                            out.push_str("{\\*\\picprop{\\sp{\\sn wzDescription}{\\sv ");
                            esc(out, &fr.alt);
                            out.push_str("}}}");
                        }
                        out.push_str(&format!("\\{kind}\\picw{pw}\\pich{ph}\\picwgoal{}\\pichgoal{} ", tw(fr.w).max(20), tw(fr.h).max(20)));
                        out.push_str(&hex_enc(&data));
                        out.push_str("}\n");
                    }
                    None => {
                        let mut t = frame_text(fr);
                        if let Some(s) = fr.story() {
                            t = self.ex.story_line(s);
                        }
                        if t.is_empty() && !fr.alt.is_empty() {
                            t = format!("[Bild: {}]", fr.alt);
                        }
                        group(out, &props, &t);
                    }
                }
            }
            Inline::Control(_) => {
                let t = self.ex.para_plain(&Para { runs: vec![Run::inline(i.clone(), Attr::default())], ..Para::default() });
                group(out, &props, &t);
            }
            Inline::Bookmark(_) | Inline::BookmarkEnd(_) | Inline::IndexMark { .. } | Inline::Comment(_) => {}
        }
    }

    /// Ein Absatz; `end` schließt ihn (`\par` oder `\cell`).
    fn para(&mut self, p: &Para, lab: Option<&ListLab>, intbl: bool, prefix: &str, end: &str, out: &mut String) {
        let doc = self.ex.doc;
        out.push_str("\\pard\\plain");
        if intbl {
            out.push_str("\\intbl");
        }
        if let Some(n) = self.pnum.get(&p.style) {
            out.push_str(&format!("\\s{n}"));
        }
        let mut pp = p.p.clone();
        let lab = lab.filter(|l| !l.chapter && !l.no_num && l.kind != NumKind::None);
        if let Some(l) = lab {
            let ls = doc.styles.list_style(&l.list);
            let lv = ls.map(|s| s.level(l.level)).unwrap_or_default();
            if pp.indent_left.is_none() {
                pp.indent_left = Some(lv.text_at);
            }
            if pp.indent_first.is_none() {
                pp.indent_first = Some(lv.label_at - lv.text_at);
            }
            out.push_str(&format!("\\ilvl{}", l.level));
        }
        let props = self.para_props(&pp);
        out.push_str(&props);
        if let Some(l) = lab {
            let ls = doc.styles.list_style(&l.list);
            let lv = ls.map(|s| s.level(l.level)).unwrap_or_default();
            out.push_str("{\\pntext ");
            esc(out, &l.text);
            out.push_str("\\tab }{\\*\\pn");
            match &l.kind {
                NumKind::Bullet(c) => {
                    out.push_str(&format!("\\pnlvlblt\\pnindent{}{{\\pntxtb ", tw(lv.text_at - lv.label_at).max(0)));
                    esc(out, &c.to_string());
                    out.push('}');
                }
                k => {
                    out.push_str("\\pnlvlbody");
                    out.push_str(match k {
                        NumKind::AlphaUpper => "\\pnucltr",
                        NumKind::AlphaLower => "\\pnlcltr",
                        NumKind::RomanUpper => "\\pnucrm",
                        NumKind::RomanLower => "\\pnlcrm",
                        _ => "\\pndec",
                    });
                    out.push_str(&format!("\\pnstart{}\\pnindent{}", l.value.max(1), tw(lv.text_at - lv.label_at).max(0)));
                    if !lv.prefix.is_empty() {
                        out.push_str("{\\pntxtb ");
                        esc(out, &lv.prefix);
                        out.push('}');
                    }
                    if !lv.suffix.is_empty() {
                        out.push_str("{\\pntxta ");
                        esc(out, &lv.suffix);
                        out.push('}');
                    }
                }
            }
            out.push('}');
        }
        if lab.is_none() {
            out.push(' ');
        }
        out.push_str(prefix);
        self.content(p, out);
        out.push_str(end);
    }

    /// Alle Blöcke einer Story; der letzte Absatz endet mit `end_last`.
    fn blocks(&mut self, story: u32, out: &mut String, intbl: bool, end_last: &str, prefix: &str) {
        let doc = self.ex.doc;
        let st = doc.story(story);
        let labs = list_labels(doc, st);
        let n = st.blocks.len();
        let mut first = true;
        let mut prev_table = false;
        for (i, blk) in st.blocks.iter().enumerate() {
            match blk {
                Block::Para(p) => {
                    let end = if i + 1 == n { end_last } else { "\\par\n" };
                    let pre = if std::mem::take(&mut first) { prefix } else { "" };
                    self.para(p, labs.get(i).and_then(|l| l.as_ref()), intbl, pre, end, out);
                    prev_table = false;
                }
                Block::Table(t) => {
                    if prev_table {
                        out.push_str("\\pard\\plain\\par\n");
                    }
                    if intbl {
                        self.flat_table(t, out);
                    } else {
                        self.table(t, out);
                    }
                    prev_table = true;
                    first = false;
                }
            }
        }
        if n == 0 {
            out.push_str(&format!("\\pard\\plain{}", end_last));
        }
    }

    /// Verschachtelte Tabelle: als Absätze (RTF-Tabellen in Tabellen werden nicht geschrieben).
    fn flat_table(&mut self, t: &Table, out: &mut String) {
        for row in &t.rows {
            for c in row.cells.iter().filter(|c| !c.covered) {
                self.blocks(c.story, out, true, "\\par\n", "");
            }
        }
    }

    fn table(&mut self, t: &Table, out: &mut String) {
        let n = t.cols.len();
        let mut xs = Vec::with_capacity(n);
        let mut x = 0.0f32;
        for w in &t.cols {
            x += w.max(1.0);
            xs.push(tw(x));
        }
        for (ri, row) in t.rows.iter().enumerate() {
            let pad = row.cells.first().map(|c| c.p.pad).unwrap_or([2.8; 4]);
            out.push_str("\\trowd");
            out.push_str(match t.p.align {
                TableAlign::Center => "\\trqc",
                TableAlign::Right => "\\trqr",
                _ => "\\trql",
            });
            out.push_str(&format!("\\trgaph{}\\trleft{}", tw(pad[0]), -tw(pad[0])));
            out.push_str(&format!("\\trpaddl{}\\trpaddr{}\\trpaddt{}\\trpaddb{}\\trpaddfl3\\trpaddfr3\\trpaddft3\\trpaddfb3", tw(pad[0]), tw(pad[1]), tw(pad[2]), tw(pad[3])));
            if ri < t.p.header_rows as usize {
                out.push_str("\\trhdr");
            }
            if row.no_split {
                out.push_str("\\trkeep");
            }
            match row.h {
                RowHeight::Auto => {}
                RowHeight::AtLeast(h) => out.push_str(&format!("\\trrh{}", tw(h).max(1))),
                RowHeight::Fixed(h) => out.push_str(&format!("\\trrh-{}", tw(h).max(1))),
            }
            if row.bg != 0 {
                let i = self.color(row.bg);
                out.push_str(&format!("\\trcbpat{i}"));
            }
            for (ci, c) in row.cells.iter().enumerate() {
                let (or, oc) = t.origin(ri, ci);
                let org = t.cell(or, oc).cloned().unwrap_or_default();
                if ci > oc {
                    out.push_str("\\clmrg");
                } else if org.cs > 1 {
                    out.push_str("\\clmgf");
                }
                if ri > or {
                    out.push_str("\\clvmrg");
                } else if org.rs > 1 {
                    out.push_str("\\clvmgf");
                }
                for (side, b) in [("t", &c.p.t), ("l", &c.p.l), ("b", &c.p.b), ("r", &c.p.r)] {
                    let w = self.border(side, b, 0.0);
                    out.push_str(&w.replacen("\\brdr", "\\clbrdr", 1));
                }
                if c.p.bg != 0 {
                    let i = self.color(c.p.bg);
                    out.push_str(&format!("\\clcbpat{i}"));
                }
                out.push_str(match c.p.valign {
                    VAlign::Top => "\\clvertalt",
                    VAlign::Center => "\\clvertalc",
                    VAlign::Bottom => "\\clvertalb",
                });
                out.push_str(&format!("\\cellx{}\n", xs.get(ci).copied().unwrap_or(0)));
            }
            for c in &row.cells {
                self.blocks(c.story, out, true, "\\cell\n", "");
            }
            out.push_str("\\row\n");
        }
    }

    fn header_footer(&mut self, tag: &str, story: u32, out: &mut String) {
        out.push_str(&format!("{{\\{tag} "));
        self.blocks(story, out, false, "\\par\n", "");
        out.push_str("}\n");
    }
}

/// Schreibt das Dokument als RTF (reines ASCII; Bilder als PNG/JPEG; Objekte als Bild, soweit [`object_png`] sie liefert).
pub fn export(doc: &Doc, imgs: &Images) -> Vec<u8> {
    let mut w = W { ex: Ex::new(doc, imgs), fonts: Vec::new(), colors: Vec::new(), pnum: HashMap::new(), cnum: HashMap::new() };
    w.font(crate::ownwrite::style::SERIF);
    let sheet = w.stylesheet();
    let page = doc.styles.page_or_default("Standard");
    let pp = &page.p;
    let mut head = String::new();
    head.push_str("{\\info");
    for (k, v) in [("title", &doc.meta.title), ("author", &doc.meta.author), ("subject", &doc.meta.subject), ("keywords", &doc.meta.keywords), ("doccomm", &doc.meta.description)] {
        if !v.is_empty() {
            head.push_str(&format!("{{\\{k} "));
            esc(&mut head, v);
            head.push('}');
        }
    }
    head.push_str("}\n");
    head.push_str(&format!("\\paperw{}\\paperh{}\\margl{}\\margr{}\\margt{}\\margb{}\\gutter{}", tw(pp.w), tw(pp.h), tw(pp.ml), tw(pp.mr), tw(pp.mt), tw(pp.mb), tw(pp.gutter)));
    if pp.landscape() {
        head.push_str("\\landscape");
    }
    let (hd, ft) = (&pp.header, &pp.footer);
    if (hd.on && !hd.same_lr && hd.story_left != 0) || (ft.on && !ft.same_lr && ft.story_left != 0) {
        head.push_str("\\facingp");
    }
    if (hd.on && !hd.same_first && hd.story_first != 0) || (ft.on && !ft.same_first && ft.story_first != 0) {
        head.push_str("\\titlepg");
    }
    head.push('\n');
    for (hf, name) in [(hd, "header"), (ft, "footer")] {
        if !hf.on {
            continue;
        }
        let facing = !hf.same_lr && hf.story_left != 0;
        if hf.story != 0 {
            w.header_footer(&format!("{name}{}", if facing { "r" } else { "" }), hf.story, &mut head);
        }
        if facing {
            w.header_footer(&format!("{name}l"), hf.story_left, &mut head);
        }
        if !hf.same_first && hf.story_first != 0 {
            w.header_footer(&format!("{name}f"), hf.story_first, &mut head);
        }
    }
    let mut body = String::new();
    w.blocks(BODY, &mut body, false, "\\par\n", "");
    let mut out = String::from("{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0\\deflang1031\n{\\fonttbl");
    for (i, f) in w.fonts.iter().enumerate() {
        let fam = match Family::ALL.iter().find(|x| x.export_name() == f) {
            Some(Family::Mono) => "\\fmodern",
            Some(Family::Sans) | Some(Family::Office) => "\\fswiss",
            Some(_) => "\\froman",
            None => "\\fnil",
        };
        out.push_str(&format!("{{\\f{i}{fam}\\fcharset0 {f};}}"));
    }
    out.push_str("}\n{\\colortbl;");
    for c in &w.colors {
        out.push_str(&format!("\\red{}\\green{}\\blue{};", (c >> 16) & 255, (c >> 8) & 255, c & 255));
    }
    out.push_str("}\n");
    out.push_str(&sheet);
    out.push_str(&head);
    out.push_str(&body);
    out.push_str("}\n");
    out.into_bytes()
}

// ------------------------------------------------------------------ Import

#[derive(Clone, Copy, PartialEq, Debug)]
enum Dest {
    Normal,
    Skip,
    FontTbl,
    ColorTbl,
    StyleSheet,
    StyleDef,
    Info,
    InfoField(u8),
    Pict,
    PicProp,
    SpName,
    SpVal,
    Field,
    FldInst,
    FldRslt,
    Pn,
    ListText,
}

/// Zustand einer Gruppe (wird bei `{` gesichert und bei `}` wiederhergestellt).
#[derive(Clone)]
struct St {
    dest: Dest,
    c: CharProps,
    cs: String,
    link: String,
    p: ParaProps,
    pstyle: String,
    intbl: bool,
    ilvl: u8,
    ls: i32,
    uc: usize,
    /// Gewählte Absatzränder (Bits: oben 1, links 2, unten 4, rechts 8) bzw. Zellränder.
    brd: u8,
    cbrd: u8,
    sl: i32,
    slmult: i32,
    tab_kind: TabKind,
    tab_fill: Option<char>,
    ctx_pop: bool,
}

impl St {
    fn new() -> St {
        St { dest: Dest::Normal, c: CharProps::default(), cs: String::new(), link: String::new(), p: ParaProps::default(), pstyle: String::new(), intbl: false, ilvl: 0, ls: 0, uc: 1, brd: 0, cbrd: 0, sl: 0, slmult: 0, tab_kind: TabKind::Left, tab_fill: None, ctx_pop: false }
    }
}

#[derive(Clone, Default)]
struct SDef {
    /// 1 Absatz, 2 Zeichen, 3 anderes (Tabellen-/Abschnittsvorlage).
    kind: u8,
    num: i32,
    based: Option<i32>,
    next: Option<i32>,
    name: String,
    c: CharProps,
    p: ParaProps,
}

#[derive(Clone)]
struct CellDef {
    /// Mit der vorigen Zelle verbunden (`\clmrg`).
    hm: bool,
    /// 1 = beginnt senkrechte Verbindung, 2 = setzt sie fort.
    vm: u8,
    /// Ränder oben, links, unten, rechts.
    b: [Border; 4],
    bg: u32,
    valign: VAlign,
    right: i32,
}

impl Default for CellDef {
    fn default() -> Self {
        CellDef { hm: false, vm: 0, b: [Border::NONE; 4], bg: 0, valign: VAlign::Top, right: 0 }
    }
}

#[derive(Clone, Default)]
struct RowDef {
    cells: Vec<CellDef>,
    pend: CellDef,
    hdr: bool,
    h: RowHeight,
    bg: u32,
    pad: [Option<f32>; 4],
    gap: Option<f32>,
    align: TableAlign,
    keep: bool,
}

struct RawRow {
    def: RowDef,
    cells: Vec<Vec<Block>>,
}

#[derive(Default)]
struct TblB {
    rows: Vec<RawRow>,
    cell: Vec<Block>,
    cells: Vec<Vec<Block>>,
}

#[derive(PartialEq)]
enum CK {
    Body,
    Note,
    Header,
}

struct Ctx {
    story: u32,
    kind: CK,
    blocks: Vec<Block>,
    cur: Option<Para>,
    tbl: Option<TblB>,
    row: RowDef,
    /// Kopf-/Fußzeile: (Fußzeile?, Art).
    hf: (bool, char),
}

impl Ctx {
    fn new(story: u32, kind: CK) -> Ctx {
        Ctx { story, kind, blocks: Vec::new(), cur: None, tbl: None, row: RowDef::default(), hf: (false, ' ') }
    }
}

struct Pn {
    bullet: bool,
    start: Option<u32>,
}

#[derive(Default)]
struct PictB {
    hex: String,
    bin: Vec<u8>,
    wgoal: i32,
    hgoal: i32,
    sx: i32,
    sy: i32,
    alt: String,
}

struct Imp {
    b: Build,
    st: Vec<St>,
    over: usize,
    ctxs: Vec<Ctx>,
    fonts: HashMap<i32, String>,
    cur_font: i32,
    colors: Vec<u32>,
    col: [Option<i32>; 3],
    sdefs: Vec<SDef>,
    sd: SDef,
    pnames: HashMap<i32, String>,
    cnames: HashMap<i32, String>,
    txt: String,
    pn: Option<Pn>,
    pn_last: [Option<u32>; 10],
    lt: Option<bool>,
    pict: PictB,
    fld: String,
    sn: String,
    skipn: usize,
    hi: Option<u16>,
    brk: bool,
    page: [i32; 7],
    hf: Vec<(bool, char, u32)>,
    meta: Vec<(u8, String)>,
}

/// Hex-Text → Bytes (Nicht-Hex-Zeichen werden übergangen, ein halbes Byte am Ende entfällt).
fn hex_dec(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() / 2);
    let mut hi: Option<u8> = None;
    for c in s.bytes() {
        let v = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            b'A'..=b'F' => c - b'A' + 10,
            _ => continue,
        };
        match hi.take() {
            Some(h) => out.push(h << 4 | v),
            None => hi = Some(v),
        }
    }
    out
}

fn lang_tag(id: i32) -> Option<&'static str> {
    Some(match id {
        1031 => "de-DE",
        3079 => "de-AT",
        2055 => "de-CH",
        1033 => "en-US",
        2057 => "en-GB",
        1036 => "fr-FR",
        1034 | 3082 => "es-ES",
        1040 => "it-IT",
        1043 => "nl-NL",
        1024 => "zxx",
        _ => return None,
    })
}

impl Imp {
    fn new() -> Imp {
        Imp {
            b: Build::new(),
            st: vec![St::new()],
            over: 0,
            ctxs: vec![Ctx::new(BODY, CK::Body)],
            fonts: HashMap::new(),
            cur_font: 0,
            colors: Vec::new(),
            col: [None; 3],
            sdefs: Vec::new(),
            sd: SDef::default(),
            pnames: HashMap::new(),
            cnames: HashMap::new(),
            txt: String::new(),
            pn: None,
            pn_last: [None; 10],
            lt: None,
            pict: PictB::default(),
            fld: String::new(),
            sn: String::new(),
            skipn: 0,
            hi: None,
            brk: false,
            page: [0; 7],
            hf: Vec::new(),
            meta: Vec::new(),
        }
    }

    fn st(&mut self) -> &mut St {
        let n = self.st.len() - 1;
        &mut self.st[n]
    }

    fn cx(&mut self) -> &mut Ctx {
        let n = self.ctxs.len() - 1;
        &mut self.ctxs[n]
    }

    fn color(&self, n: i32) -> u32 {
        if n <= 0 {
            return 0;
        }
        self.colors.get(n as usize).copied().unwrap_or(0)
    }

    // ---------------------------------------------------------- Tokenizer

    fn run(&mut self, d: &[u8]) {
        let n = d.len();
        let mut i = 0;
        let mut star = false;
        let mut buf = String::new();
        while i < n {
            let c = d[i];
            match c {
                b'{' => {
                    self.flush(&mut buf);
                    self.open();
                    star = false;
                    i += 1;
                }
                b'}' => {
                    self.flush(&mut buf);
                    self.close();
                    i += 1;
                }
                b'\r' | b'\n' => i += 1,
                b'\\' => {
                    self.flush(&mut buf);
                    i = self.control(d, i + 1, &mut star);
                }
                _ => {
                    buf.push(cp1252(c));
                    i += 1;
                }
            }
        }
        self.flush(&mut buf);
    }

    fn flush(&mut self, buf: &mut String) {
        if !buf.is_empty() {
            let s = std::mem::take(buf);
            self.text(&s);
        }
    }

    /// Liest ein Steuerwort/-symbol ab `i` (nach dem `\`); liefert die nächste Leseposition.
    fn control(&mut self, d: &[u8], mut i: usize, star: &mut bool) -> usize {
        let n = d.len();
        let Some(&c) = d.get(i) else { return n };
        if c.is_ascii_alphabetic() {
            let s = i;
            while i < n && d[i].is_ascii_alphabetic() && i - s < 32 {
                i += 1;
            }
            let w = String::from_utf8_lossy(&d[s..i]).into_owned();
            let mut num = None;
            if i < n && (d[i] == b'-' || d[i].is_ascii_digit()) {
                let neg = d[i] == b'-';
                if neg {
                    i += 1;
                }
                let ds = i;
                let mut v: i64 = 0;
                while i < n && d[i].is_ascii_digit() {
                    if i - ds < 10 {
                        v = v * 10 + (d[i] - b'0') as i64;
                    }
                    i += 1;
                }
                if i > ds {
                    let v = if neg { -v } else { v };
                    num = Some(v.clamp(-2_000_000_000, 2_000_000_000) as i32);
                }
            }
            if i < n && d[i] == b' ' {
                i += 1;
            }
            if w == "bin" {
                let len = num.unwrap_or(0).max(0) as usize;
                let end = i.saturating_add(len).min(n);
                if self.st.last().is_some_and(|s| s.dest == Dest::Pict) {
                    self.pict.bin = d[i..end].to_vec();
                }
                return end;
            }
            let st = std::mem::take(star);
            self.word(&w, num, st);
            return i;
        }
        i += 1;
        match c {
            b'\'' => {
                let hex = |b: u8| (b as char).to_digit(16);
                if let (Some(h), Some(l)) = (d.get(i).and_then(|b| hex(*b)), d.get(i + 1).and_then(|b| hex(*b))) {
                    i += 2;
                    let ch = cp1252((h * 16 + l) as u8);
                    self.text(&ch.to_string());
                }
            }
            b'\\' | b'{' | b'}' => self.text(&(c as char).to_string()),
            b'*' => *star = true,
            b'~' => self.text("\u{a0}"),
            b'_' => self.text("\u{2011}"),
            b'\r' | b'\n' => self.word("par", None, false),
            _ => {}
        }
        i
    }

    fn open(&mut self) {
        if self.over > 0 || self.st.len() >= 200 {
            self.over += 1;
            return;
        }
        let mut s = self.st.last().cloned().unwrap_or_else(St::new);
        s.ctx_pop = false;
        if s.dest == Dest::StyleSheet {
            s.dest = Dest::StyleDef;
            s.c = CharProps::default();
            s.p = ParaProps::default();
            s.cs.clear();
            s.pstyle.clear();
            self.sd = SDef::default();
            self.txt.clear();
        }
        self.st.push(s);
    }

    fn close(&mut self) {
        if self.over > 0 {
            self.over -= 1;
            return;
        }
        if self.st.len() <= 1 {
            return;
        }
        let Some(s) = self.st.pop() else { return };
        let parent = self.st.last().map(|p| p.dest).unwrap_or(Dest::Normal);
        if s.dest != parent {
            match s.dest {
                Dest::Pict => self.finish_pict(),
                Dest::StyleSheet => self.install_styles(),
                Dest::InfoField(k) => {
                    let t = std::mem::take(&mut self.txt).trim().to_string();
                    self.meta.push((k, t));
                }
                Dest::FldInst => self.fld = std::mem::take(&mut self.txt).trim().to_string(),
                Dest::SpName => self.sn = std::mem::take(&mut self.txt).trim().to_string(),
                Dest::SpVal => {
                    let t = std::mem::take(&mut self.txt);
                    if self.sn == "wzDescription" {
                        self.pict.alt = t.trim().to_string();
                    }
                }
                Dest::ListText => {
                    let t = std::mem::take(&mut self.txt);
                    if !t.trim().is_empty() {
                        self.lt = Some(!t.chars().any(|c| c.is_alphanumeric()));
                    }
                }
                Dest::Field => self.fld.clear(),
                _ => {}
            }
        }
        if s.ctx_pop {
            self.pop_ctx();
        }
    }

    // ---------------------------------------------------------- Text

    fn text(&mut self, s: &str) {
        let mut out = String::with_capacity(s.len());
        for ch in s.chars() {
            if self.skipn > 0 {
                self.skipn -= 1;
                continue;
            }
            out.push(ch);
        }
        self.emit(&out);
    }

    fn uni(&mut self, n: i32) {
        let u = (n as i64).rem_euclid(65536) as u16;
        let ch = if (0xD800..0xDC00).contains(&u) {
            self.hi = Some(u);
            None
        } else if (0xDC00..0xE000).contains(&u) {
            Some(match self.hi.take() {
                Some(h) => char::decode_utf16([h, u]).next().and_then(|r| r.ok()).unwrap_or('\u{fffd}'),
                None => '\u{fffd}',
            })
        } else {
            Some(char::from_u32(u as u32).unwrap_or('\u{fffd}'))
        };
        if let Some(c) = ch {
            self.emit(&c.to_string());
        }
        self.skipn = self.st.last().map(|s| s.uc).unwrap_or(1);
    }

    fn emit(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        let dest = self.st.last().map(|s| s.dest).unwrap_or(Dest::Normal);
        match dest {
            Dest::Normal | Dest::FldRslt => {
                let t: String = t.chars().filter(|c| *c >= ' ' || *c == '\t').collect();
                if !t.is_empty() {
                    self.add_text(&t);
                }
            }
            Dest::FontTbl => {
                for c in t.chars() {
                    if c == ';' {
                        let name = std::mem::take(&mut self.txt).trim().to_string();
                        if !name.is_empty() {
                            if self.fonts.len() < 2000 {
                                self.fonts.insert(self.cur_font, name);
                            }
                        }
                    } else {
                        self.txt.push(c);
                    }
                }
            }
            Dest::StyleDef => {
                for c in t.chars() {
                    if c == ';' {
                        let (cc, pp) = {
                            let s = self.st();
                            (s.c.clone(), s.p.clone())
                        };
                        let mut sd = std::mem::take(&mut self.sd);
                        sd.c = cc;
                        sd.p = pp;
                        sd.name = std::mem::take(&mut self.txt).trim().to_string();
                        if self.sdefs.len() < 500 {
                            self.sdefs.push(sd);
                        }
                    } else {
                        self.txt.push(c);
                    }
                }
            }
            Dest::ColorTbl => {
                for c in t.chars() {
                    if c == ';' {
                        let [r, g, b] = self.col;
                        let any = r.is_some() || g.is_some() || b.is_some();
                        let v = if !any && self.colors.is_empty() { 0 } else { 0xFF00_0000 | ((r.unwrap_or(0) as u32 & 255) << 16) | ((g.unwrap_or(0) as u32 & 255) << 8) | (b.unwrap_or(0) as u32 & 255) };
                        if self.colors.len() < 1000 {
                            self.colors.push(v);
                        }
                        self.col = [None; 3];
                    }
                }
            }
            Dest::Pict => self.pict.hex.extend(t.chars().filter(|c| c.is_ascii_hexdigit())),
            Dest::InfoField(_) | Dest::FldInst | Dest::SpName | Dest::SpVal | Dest::ListText => {
                if self.txt.len() < 100_000 {
                    self.txt.push_str(t);
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------- Absätze

    fn attr(&self) -> Attr {
        match self.st.last() {
            Some(s) => Attr { p: s.c.clone(), cs: s.cs.clone(), link: s.link.clone(), ..Attr::default() },
            None => Attr::default(),
        }
    }

    fn new_para(&mut self) -> Para {
        let (intbl, pstyle, mut pp, ilvl) = {
            let s = self.st();
            (s.intbl, s.pstyle.clone(), s.p.clone(), s.ilvl)
        };
        let doc = &self.b.doc;
        let kind = &self.ctxs[self.ctxs.len() - 1];
        let style = if !pstyle.is_empty() {
            pstyle
        } else if kind.kind == CK::Note {
            doc.set.footnotes.para_style.clone()
        } else if kind.kind == CK::Header {
            (if kind.hf.0 { "Fußzeile" } else { "Kopfzeile" }).to_string()
        } else if intbl {
            "Tabelleninhalt".to_string()
        } else {
            "Standard".to_string()
        };
        let mut p = Para { style, ..Para::default() };
        if self.brk {
            self.brk = false;
            pp.break_before = Some(Break::Page);
        }
        let ls = self.st.last().map(|s| s.ls).unwrap_or(0);
        let lt = self.lt.take();
        let eff = match &self.pn {
            Some(p) => Some(Pn { bullet: p.bullet, start: p.start }),
            None => lt.filter(|_| ls > 0).map(|bullet| Pn { bullet, start: None }),
        };
        match &eff {
            Some(pn) => {
                let lvl = (ilvl as usize).min(9);
                let list = if pn.bullet { LIST_BULLET } else { LIST_NUMBER };
                p.level = lvl as u8;
                if !pn.bullet {
                    let ok = match self.pn_last[lvl] {
                        Some(v) => pn.start == Some(v + 1) || pn.start.is_none(),
                        None => pn.start.is_none() || pn.start == Some(1),
                    };
                    let v = match pn.start {
                        Some(s) => {
                            if !ok {
                                p.restart = s.min(100_000);
                            }
                            s
                        }
                        None => self.pn_last[lvl].map(|v| v + 1).unwrap_or(1),
                    };
                    self.pn_last[lvl] = Some(v);
                } else {
                    self.pn_last[lvl] = None;
                }
                for j in lvl + 1..10 {
                    self.pn_last[j] = None;
                }
                let lv = doc.styles.list_style(list).map(|s| s.level(lvl as u8)).unwrap_or_default();
                if pp.indent_left.is_some_and(|v| (v - lv.text_at).abs() < 0.6) {
                    pp.indent_left = None;
                }
                if pp.indent_first.is_some_and(|v| (v - (lv.label_at - lv.text_at)).abs() < 0.6) {
                    pp.indent_first = None;
                }
                pp.list = Some(list.to_string());
            }
            None => self.pn_last = [None; 10],
        }
        p.p = pp;
        p
    }

    fn ensure_para(&mut self) {
        if self.cx().cur.is_none() {
            let p = self.new_para();
            self.cx().cur = Some(p);
        }
    }

    fn add_text(&mut self, t: &str) {
        self.ensure_para();
        let a = self.attr();
        if let Some(p) = self.cx().cur.as_mut() {
            p.runs.push(Run::new(t, a));
        }
    }

    fn push_inline(&mut self, i: Inline) {
        self.ensure_para();
        let a = self.attr();
        if let Some(p) = self.cx().cur.as_mut() {
            p.runs.push(Run::inline(i, a));
        }
    }

    /// Beendet den aktuellen Absatz; `intbl`: in die Tabellenzelle, sonst in den Textfluss.
    fn end_para(&mut self, intbl: bool) {
        let p = match self.cx().cur.take() {
            Some(p) => p,
            None => self.new_para(),
        };
        let mut p = p;
        p.normalize();
        let blk = Block::para(p);
        if intbl {
            self.cx().tbl.get_or_insert_with(TblB::default).cell.push(blk);
        } else {
            self.flush_table();
            self.cx().blocks.push(blk);
        }
    }

    fn flush_table(&mut self) {
        let Some(t) = self.cx().tbl.take() else { return };
        if t.rows.is_empty() {
            return;
        }
        if let Some(tb) = self.build_table(t.rows) {
            self.cx().blocks.push(Block::table(tb));
        }
    }

    fn build_table(&mut self, rows: Vec<RawRow>) -> Option<Table> {
        struct Rc {
            l: i32,
            r: i32,
            def: CellDef,
            blocks: Vec<Block>,
        }
        let mut nr: Vec<(RowDef, Vec<Rc>)> = Vec::new();
        for row in rows {
            let mut cells: Vec<Rc> = Vec::new();
            let mut left = 0;
            for (i, def) in row.def.cells.iter().enumerate() {
                let blocks = row.cells.get(i).cloned().unwrap_or_default();
                let right = def.right.max(left + 1);
                match cells.last_mut() {
                    Some(last) if def.hm => last.r = right,
                    _ => cells.push(Rc { l: left, r: right, def: def.clone(), blocks }),
                }
                left = right;
            }
            if !cells.is_empty() {
                nr.push((row.def, cells));
            }
        }
        if nr.is_empty() {
            return None;
        }
        let mut xs: Vec<i32> = vec![0];
        let mut all: Vec<i32> = nr.iter().flat_map(|(_, c)| c.iter().flat_map(|x| [x.l, x.r])).collect();
        all.sort_unstable();
        for x in all {
            if x - xs[xs.len() - 1] > 3 {
                xs.push(x);
            }
        }
        xs.truncate(65);
        if xs.len() < 2 {
            return None;
        }
        let ncols = xs.len() - 1;
        let col_of = |x: i32| xs.iter().enumerate().min_by_key(|(_, v)| (**v - x).abs()).map(|(i, _)| i).unwrap_or(0);
        let nrows = nr.len();
        let mut grid: Vec<Vec<Option<Cell>>> = vec![vec![None; ncols]; nrows];
        let mut origin: Vec<Vec<(usize, usize)>> = vec![vec![(0, 0); ncols]; nrows];
        let mut pads: Vec<[f32; 4]> = Vec::new();
        for (rd, _) in &nr {
            let g = rd.gap;
            pads.push([rd.pad[0].or(g).unwrap_or(2.8), rd.pad[1].or(g).unwrap_or(2.8), rd.pad[2].unwrap_or(2.8), rd.pad[3].unwrap_or(2.8)]);
        }
        let covered = |s: &mut Imp| {
            let story = s.b.doc.new_story("Tabelleninhalt");
            Cell { story, covered: true, ..Cell::default() }
        };
        let mut defs: Vec<RowDef> = Vec::new();
        for (ri, (rd, cells)) in nr.into_iter().enumerate() {
            let pad = pads[ri];
            for rc in cells {
                let ci = col_of(rc.l);
                let cj = col_of(rc.r).max(ci + 1).min(ncols);
                if ci >= ncols || grid[ri][ci].is_some() {
                    continue;
                }
                if rc.def.vm == 2 && ri > 0 {
                    let (or, oc) = origin[ri - 1][ci];
                    let ok = oc == ci && grid[or][oc].as_ref().is_some_and(|c| !c.covered && or + c.rs as usize == ri && c.cs as usize == cj - ci);
                    if ok {
                        if let Some(c) = grid[or][oc].as_mut() {
                            c.rs += 1;
                        }
                        for c in ci..cj {
                            let cv = covered(self);
                            grid[ri][c] = Some(cv);
                            origin[ri][c] = (or, oc);
                        }
                        continue;
                    }
                }
                let story = self.b.doc.new_story("Tabelleninhalt");
                if !rc.blocks.is_empty() {
                    self.b.doc.stories.insert(story, Story { blocks: rc.blocks });
                }
                let d = &rc.def;
                let p = CellProps { bg: d.bg, t: d.b[0], l: d.b[1], b: d.b[2], r: d.b[3], pad, valign: d.valign, ..CellProps::default() };
                grid[ri][ci] = Some(Cell { story, cs: (cj - ci) as u16, rs: 1, covered: false, p });
                for c in ci..cj {
                    origin[ri][c] = (ri, ci);
                }
                for c in ci + 1..cj {
                    let cv = covered(self);
                    grid[ri][c] = Some(cv);
                }
            }
            defs.push(rd);
        }
        let mut out_rows = Vec::with_capacity(nrows);
        for (ri, g) in grid.into_iter().enumerate() {
            let mut cells = Vec::with_capacity(ncols);
            for c in g {
                cells.push(match c {
                    Some(c) => c,
                    None => {
                        let story = self.b.doc.new_story("Tabelleninhalt");
                        Cell { story, p: CellProps { t: Border::NONE, l: Border::NONE, b: Border::NONE, r: Border::NONE, pad: pads[ri], ..CellProps::default() }, ..Cell::default() }
                    }
                });
            }
            let d = &defs[ri];
            out_rows.push(Row { h: d.h, cells, no_split: d.keep, bg: d.bg });
        }
        let header_rows = defs.iter().take_while(|d| d.hdr).count().min(255) as u8;
        let cols: Vec<f32> = (0..ncols).map(|i| pt(xs[i + 1] - xs[i]).max(1.0)).collect();
        let total: f32 = cols.iter().sum();
        let align = match defs[0].align {
            TableAlign::Center | TableAlign::Right => defs[0].align,
            _ if total >= PageProps::default().content_w() - 2.0 => TableAlign::Auto,
            _ => TableAlign::Left,
        };
        Some(Table { p: TableProps { header_rows, align, ..TableProps::default() }, cols, rows: out_rows, ..Table::default() })
    }

    fn pop_ctx(&mut self) {
        if self.ctxs.len() <= 1 {
            return;
        }
        if self.cx().cur.is_some() {
            let intbl = false;
            self.end_para(intbl);
        }
        self.flush_table();
        let Some(mut c) = self.ctxs.pop() else { return };
        if c.kind == CK::Note {
            // Das Leerzeichen hinter der Notenmarke gehört nicht zum Text.
            if let Some(Block::Para(p)) = c.blocks.first_mut() {
                let p = Arc::make_mut(p);
                if let Some(r) = p.runs.iter_mut().find(|r| r.a.inl.is_none() && !r.t.is_empty()) {
                    if let Some(t) = r.t.strip_prefix(' ') {
                        r.t = t.to_string();
                    }
                }
            }
        }
        self.b.doc.stories.insert(c.story, Story { blocks: c.blocks });
        if c.kind == CK::Header {
            self.hf.push((c.hf.0, c.hf.1, c.story));
        }
        self.pn = None;
    }

    fn reset_state(&mut self) {
        let s = self.st();
        s.p = ParaProps::default();
        s.pstyle.clear();
        s.c = CharProps::default();
        s.cs.clear();
        s.link.clear();
        s.intbl = false;
        s.ctx_pop = true;
    }

    fn begin_note(&mut self) {
        if self.st().ctx_pop {
            return;
        }
        let (id, story) = self.b.new_note(false);
        self.push_inline(Inline::Note(id));
        self.ctxs.push(Ctx::new(story, CK::Note));
        self.reset_state();
        self.pn = None;
    }

    fn begin_hf(&mut self, footer: bool, kind: char) {
        if self.st().ctx_pop {
            return;
        }
        let story = self.b.doc.new_story(if footer { "Fußzeile" } else { "Kopfzeile" });
        let mut c = Ctx::new(story, CK::Header);
        c.hf = (footer, if kind == 'r' { ' ' } else { kind });
        self.ctxs.push(c);
        self.reset_state();
        self.pn = None;
    }

    fn finish_pict(&mut self) {
        let p = std::mem::take(&mut self.pict);
        let bytes = if p.bin.is_empty() { hex_dec(&p.hex) } else { p.bin };
        if bytes.is_empty() {
            return;
        }
        let sx = if p.sx > 0 { p.sx } else { 100 } as f32 / 100.0;
        let sy = if p.sy > 0 { p.sy } else { 100 } as f32 / 100.0;
        let w = (p.wgoal > 0).then(|| pt(p.wgoal) * sx);
        let h = (p.hgoal > 0).then(|| pt(p.hgoal) * sy);
        if let Some(id) = self.b.add_image(bytes, w, h, &p.alt) {
            self.push_inline(Inline::Frame(id));
        }
    }

    fn install_styles(&mut self) {
        let sdefs = std::mem::take(&mut self.sdefs);
        self.pnames.clear();
        self.cnames.clear();
        for sd in &sdefs {
            let n = from_rtf_name(&sd.name);
            match sd.kind {
                1 => {
                    self.pnames.insert(sd.num, n);
                }
                2 => {
                    self.cnames.insert(sd.num, n);
                }
                _ => {}
            }
        }
        self.pnames.entry(0).or_insert_with(|| "Standard".to_string());
        for sd in sdefs {
            let name = from_rtf_name(&sd.name);
            if name.is_empty() {
                continue;
            }
            let names = if sd.kind == 1 { &self.pnames } else { &self.cnames };
            let parent = sd.based.and_then(|b| names.get(&b)).filter(|p| **p != name).cloned();
            let next = sd.next.and_then(|b| self.pnames.get(&b)).filter(|p| **p != name).cloned();
            let styles = &mut self.b.doc.styles;
            match sd.kind {
                1 => {
                    let mut p = sd.p;
                    if let Some(l) = name.strip_prefix("Überschrift ").and_then(|x| x.parse::<u8>().ok()) {
                        if p.outline_level.is_none() {
                            p.outline_level = Some(l);
                        }
                    }
                    match styles.para.iter_mut().find(|s| s.name == name) {
                        Some(e) => {
                            e.c = sd.c;
                            e.p = p;
                            if let Some(par) = parent.filter(|_| name != "Standard") {
                                e.parent = par;
                            }
                            if let Some(nx) = next {
                                e.next = nx;
                            }
                        }
                        None => styles.para.push(ParaStyle { parent: parent.unwrap_or_else(|| "Standard".into()), next: next.unwrap_or_default(), c: sd.c, p, user: true, name, ..ParaStyle::default() }),
                    }
                }
                2 => match styles.chr.iter_mut().find(|s| s.name == name) {
                    Some(e) => {
                        e.c = sd.c;
                        if let Some(par) = parent {
                            e.parent = par;
                        }
                    }
                    None => styles.chr.push(CharStyle { name, parent: parent.unwrap_or_default(), c: sd.c, user: true, hidden: false, auto_update: false }),
                },
                _ => {}
            }
        }
    }

    // ---------------------------------------------------------- Steuerwörter

    fn dest_word(w: &str, here: Dest) -> Option<Dest> {
        Some(match w {
            "fonttbl" => Dest::FontTbl,
            "colortbl" => Dest::ColorTbl,
            "stylesheet" => Dest::StyleSheet,
            "info" => Dest::Info,
            "pict" => Dest::Pict,
            "nonshppict" | "filetbl" | "revtbl" | "listtable" | "listoverridetable" | "rsidtbl" | "themedata" | "colorschememapping" | "datastore" | "latentstyles" | "pgptbl" | "xmlnstbl" | "mmathPr" | "shpinst" | "shp" | "object" => Dest::Skip,
            "field" => Dest::Field,
            "fldinst" => Dest::FldInst,
            "fldrslt" => Dest::FldRslt,
            "pn" => Dest::Pn,
            "pntext" | "listtext" => Dest::ListText,
            "picprop" => Dest::PicProp,
            "sp" if here == Dest::PicProp => Dest::PicProp,
            "sn" if here == Dest::PicProp => Dest::SpName,
            "sv" if here == Dest::PicProp => Dest::SpVal,
            "title" if here == Dest::Info => Dest::InfoField(0),
            "author" if here == Dest::Info => Dest::InfoField(1),
            "subject" if here == Dest::Info => Dest::InfoField(2),
            "keywords" if here == Dest::Info => Dest::InfoField(3),
            "doccomm" if here == Dest::Info => Dest::InfoField(4),
            _ => return None,
        })
    }

    fn enter(&mut self, d: Dest) {
        self.st().dest = d;
        match d {
            Dest::FontTbl | Dest::InfoField(_) | Dest::FldInst | Dest::SpName | Dest::SpVal | Dest::ListText => self.txt.clear(),
            Dest::Pict => {
                self.pict = PictB { sx: 100, sy: 100, ..PictB::default() };
            }
            Dest::FldRslt => {
                let inst = self.fld.clone();
                let mut it = inst.split_whitespace();
                match it.next().map(|s| s.to_ascii_uppercase()).as_deref() {
                    Some("HYPERLINK") => {
                        let url = match inst.split('"').nth(1) {
                            Some(u) if inst.contains("\\l ") || inst.contains("\\l\t") => format!("#{u}"),
                            Some(u) => u.to_string(),
                            None => it.find(|t| !t.starts_with('\\')).unwrap_or("").to_string(),
                        };
                        self.st().link = url;
                    }
                    Some("PAGE") => {
                        self.push_inline(Inline::Field(Field::PageNumber { offset: 0 }));
                        self.st().dest = Dest::Skip;
                    }
                    Some("NUMPAGES") => {
                        self.push_inline(Inline::Field(Field::PageCount));
                        self.st().dest = Dest::Skip;
                    }
                    Some("DATE") => {
                        self.push_inline(Inline::Field(Field::Date { fixed: None, fmt: String::new() }));
                        self.st().dest = Dest::Skip;
                    }
                    Some("TIME") => {
                        self.push_inline(Inline::Field(Field::Time { fixed: None, fmt: String::new() }));
                        self.st().dest = Dest::Skip;
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Wendet ein Rahmenlinien-Wort auf die gewählten Seiten an.
    fn border_edit(&mut self, f: &dyn Fn(&mut Border)) {
        let (brd, cbrd) = {
            let s = self.st();
            (s.brd, s.cbrd)
        };
        // Reihenfolge der Bits: oben, links, unten, rechts
        if cbrd != 0 {
            let row = &mut self.cx().row;
            for i in 0..4 {
                if cbrd & (1 << i) != 0 {
                    f(&mut row.pend.b[i]);
                }
            }
        } else if brd != 0 {
            let s = self.st();
            let bs = s.p.borders.get_or_insert_with(Borders::default);
            for i in 0..4 {
                if brd & (1 << i) != 0 {
                    let b = match i {
                        0 => &mut bs.t,
                        1 => &mut bs.l,
                        2 => &mut bs.b,
                        _ => &mut bs.r,
                    };
                    f(b);
                }
            }
        }
    }

    fn word(&mut self, w: &str, n: Option<i32>, star: bool) {
        let dest = self.st().dest;
        if dest == Dest::Skip {
            return;
        }
        if w == "shppict" {
            return;
        }
        if dest != Dest::StyleDef {
            if let Some(d) = Self::dest_word(w, dest) {
                self.enter(d);
                return;
            }
            if star {
                self.st().dest = Dest::Skip;
                return;
            }
        }
        let nv = n.unwrap_or(0);
        match dest {
            Dest::FontTbl => {
                if w == "f" {
                    self.cur_font = nv;
                }
                return;
            }
            Dest::ColorTbl => {
                match w {
                    "red" => self.col[0] = Some(nv),
                    "green" => self.col[1] = Some(nv),
                    "blue" => self.col[2] = Some(nv),
                    _ => {}
                }
                return;
            }
            Dest::Pict | Dest::PicProp => {
                match w {
                    "picwgoal" => self.pict.wgoal = nv,
                    "pichgoal" => self.pict.hgoal = nv,
                    "picscalex" => self.pict.sx = nv,
                    "picscaley" => self.pict.sy = nv,
                    _ => {}
                }
                return;
            }
            Dest::Pn => {
                match w {
                    "pnlvlblt" => self.pn = Some(Pn { bullet: true, start: None }),
                    "pnlvlbody" | "pndec" | "pnucltr" | "pnlcltr" | "pnucrm" | "pnlcrm" | "pnord" | "pnordt" | "pncard" => {
                        let start = self.pn.as_ref().and_then(|p| p.start);
                        self.pn = Some(Pn { bullet: false, start });
                    }
                    "pnstart" => {
                        let s = nv.clamp(0, 1_000_000) as u32;
                        match self.pn.as_mut() {
                            Some(p) => p.start = Some(s),
                            None => self.pn = Some(Pn { bullet: false, start: Some(s) }),
                        }
                    }
                    "pnlvl" => self.st().ilvl = (nv - 1).clamp(0, 9) as u8,
                    _ => {}
                }
                return;
            }
            Dest::Normal | Dest::FldRslt | Dest::StyleDef => {}
            _ => return,
        }
        let on = n != Some(0);
        let live = dest != Dest::StyleDef;
        match w {
            // ---- Zeichen
            "f" => {
                let name = self.fonts.get(&nv).map(|x| canon_font(x));
                self.st().c.font = name;
            }
            "fs" => self.st().c.size = Some((nv as f32 / 2.0).clamp(1.0, 1500.0)),
            "b" => self.st().c.bold = Some(on),
            "i" => self.st().c.italic = Some(on),
            "ul" | "uld" | "uldb" | "ulth" | "uldash" | "ulwave" | "ulnone" | "ulw" => {
                let k = if !on || w == "ulnone" {
                    LineKind::None
                } else {
                    match w {
                        "uldb" => LineKind::Double,
                        "ulth" => LineKind::Bold,
                        "uld" => LineKind::Dotted,
                        "uldash" => LineKind::Dash,
                        "ulwave" => LineKind::Wave,
                        _ => LineKind::Single,
                    }
                };
                let c = &mut self.st().c;
                if w == "ulw" {
                    c.words_only = Some(on);
                    c.underline = Some(if on { LineKind::Single } else { LineKind::None });
                } else {
                    c.underline = Some(k);
                }
            }
            "ulc" => {
                let k = self.color(nv);
                self.st().c.underline_color = Some(k);
            }
            "strike" => self.st().c.strike = Some(if on { Strike::Single } else { Strike::None }),
            "striked" => self.st().c.strike = Some(if on { Strike::Double } else { Strike::None }),
            "caps" => self.st().c.caps = Some(if on { Caps::Upper } else { Caps::None }),
            "scaps" => self.st().c.caps = Some(if on { Caps::Small } else { Caps::None }),
            "super" => self.st().c.pos = Some(if on { VPos::Sup } else { VPos::Base }),
            "sub" => self.st().c.pos = Some(if on { VPos::Sub } else { VPos::Base }),
            "nosupersub" => self.st().c.pos = Some(VPos::Base),
            "up" => self.st().c.pos = Some(if nv > 0 { VPos::Sup } else { VPos::Base }),
            "dn" => self.st().c.pos = Some(if nv > 0 { VPos::Sub } else { VPos::Base }),
            "cf" => {
                let k = self.color(nv);
                self.st().c.color = Some(k);
            }
            "highlight" | "chcbpat" => {
                let k = self.color(nv);
                self.st().c.highlight = Some(k);
            }
            "expndtw" => self.st().c.spacing = Some(pt(nv).clamp(-100.0, 100.0)),
            "expnd" => self.st().c.spacing = Some((nv as f32 / 4.0).clamp(-100.0, 100.0)),
            "charscalex" => self.st().c.scale_w = Some(nv.clamp(1, 600) as f32),
            "shad" => self.st().c.shadow = Some(on),
            "outl" => self.st().c.outline = Some(on),
            "v" => self.st().c.hidden = Some(on),
            "lang" => {
                if let Some(t) = lang_tag(nv) {
                    self.st().c.lang = Some(t.to_string());
                }
            }
            "plain" => {
                let s = self.st();
                s.c = CharProps::default();
                s.cs.clear();
            }
            "cs" if dest == Dest::StyleDef => {
                self.sd.kind = 2;
                self.sd.num = nv;
            }
            "cs" => {
                let name = self.cnames.get(&nv).cloned().unwrap_or_default();
                self.st().cs = name;
            }
            "uc" => self.st().uc = nv.clamp(0, 8) as usize,
            "u" if live => self.uni(nv),
            // ---- Absatz
            "pard" if live => {
                let s = self.st();
                s.p = ParaProps::default();
                s.pstyle.clear();
                s.intbl = false;
                s.ilvl = 0;
                s.ls = 0;
                s.brd = 0;
                s.cbrd = 0;
                s.sl = 0;
                s.slmult = 0;
                self.pn = None;
            }
            "s" if dest == Dest::StyleDef => {
                self.sd.kind = 1;
                self.sd.num = nv;
            }
            "s" => {
                let name = self.pnames.get(&nv).cloned().unwrap_or_default();
                self.st().pstyle = if name == "Standard" { String::new() } else { name };
            }
            "ds" | "ts" if dest == Dest::StyleDef => {
                self.sd.kind = 3;
                self.sd.num = nv;
            }
            "sbasedon" if dest == Dest::StyleDef => self.sd.based = Some(nv),
            "snext" if dest == Dest::StyleDef => self.sd.next = Some(nv),
            "ql" => self.st().p.align = Some(Align::Left),
            "qc" => self.st().p.align = Some(Align::Center),
            "qr" => self.st().p.align = Some(Align::Right),
            "qj" => self.st().p.align = Some(Align::Justify),
            "li" => self.st().p.indent_left = Some(pt(nv)),
            "ri" => self.st().p.indent_right = Some(pt(nv)),
            "fi" => self.st().p.indent_first = Some(pt(nv)),
            "sb" => self.st().p.space_before = Some(pt(nv).max(0.0)),
            "sa" => self.st().p.space_after = Some(pt(nv).max(0.0)),
            "sl" | "slmult" => {
                let s = self.st();
                if w == "sl" {
                    s.sl = nv;
                } else {
                    s.slmult = nv;
                }
                let v = s.sl;
                s.p.line_spacing = Some(if v == 0 {
                    LineSpacing::Prop(1.0)
                } else if s.slmult == 1 {
                    LineSpacing::Prop((v.abs() as f32 / 240.0).clamp(0.1, 100.0))
                } else if v < 0 {
                    LineSpacing::Fixed(pt(-v))
                } else {
                    LineSpacing::AtLeast(pt(v))
                });
            }
            "keep" => self.st().p.keep_together = Some(on),
            "keepn" => self.st().p.keep_next = Some(on),
            "pagebb" => self.st().p.break_before = Some(if on { Break::Page } else { Break::None }),
            "widctlpar" => {
                let p = &mut self.st().p;
                p.widows = Some(2);
                p.orphans = Some(2);
            }
            "nowidctlpar" => {
                let p = &mut self.st().p;
                p.widows = Some(0);
                p.orphans = Some(0);
            }
            "hyphpar" => self.st().p.hyphenate = Some(on),
            "outlinelevel" => self.st().p.outline_level = Some((nv.clamp(0, 8) + 1) as u8),
            "cbpat" => {
                let k = self.color(nv);
                self.st().p.bg = Some(k);
            }
            "tqr" => self.st().tab_kind = TabKind::Right,
            "tqc" => self.st().tab_kind = TabKind::Center,
            "tqdec" => self.st().tab_kind = TabKind::Decimal,
            "tldot" => self.st().tab_fill = Some('.'),
            "tlhyph" => self.st().tab_fill = Some('-'),
            "tlul" => self.st().tab_fill = Some('_'),
            "tx" => {
                let s = self.st();
                let t = Tab { pos: pt(nv).max(0.0), kind: s.tab_kind, fill: s.tab_fill, dec: None };
                s.tab_kind = TabKind::Left;
                s.tab_fill = None;
                let v = s.p.tabs.get_or_insert_with(Vec::new);
                if v.len() < 64 {
                    v.push(t);
                }
            }
            "intbl" => self.st().intbl = true,
            "ilvl" => self.st().ilvl = nv.clamp(0, 9) as u8,
            "ls" => self.st().ls = nv,
            "brdrt" | "brdrl" | "brdrb" | "brdrr" | "box" => {
                let bits = match w {
                    "brdrt" => 1,
                    "brdrl" => 2,
                    "brdrb" => 4,
                    "brdrr" => 8,
                    _ => 15,
                };
                let s = self.st();
                s.brd = bits;
                s.cbrd = 0;
            }
            "clbrdrt" | "clbrdrl" | "clbrdrb" | "clbrdrr" => {
                let bits = match w {
                    "clbrdrt" => 1,
                    "clbrdrl" => 2,
                    "clbrdrb" => 4,
                    _ => 8,
                };
                let s = self.st();
                s.cbrd = bits;
                s.brd = 0;
            }
            "brdrs" | "brdrdot" | "brdrdash" | "brdrdb" | "brdrth" | "brdrnone" | "brdrnil" => {
                let (style, none) = match w {
                    "brdrdot" => (BorderStyle::Dotted, false),
                    "brdrdash" => (BorderStyle::Dashed, false),
                    "brdrdb" => (BorderStyle::Double, false),
                    "brdrnone" | "brdrnil" => (BorderStyle::Solid, true),
                    _ => (BorderStyle::Solid, false),
                };
                self.border_edit(&|b: &mut Border| {
                    b.style = style;
                    if none {
                        b.w = 0.0;
                    } else if b.w <= 0.0 {
                        b.w = 0.5;
                    }
                });
            }
            "brdrw" => {
                let v = pt(nv).clamp(0.25, 6.0);
                self.border_edit(&|b: &mut Border| b.w = v);
            }
            "brdrcf" => {
                let k = self.color(nv);
                let k = if k == 0 { 0xFF00_0000 } else { k };
                self.border_edit(&|b: &mut Border| b.color = k);
            }
            "brsp" => {
                let (brd, v) = (self.st().brd, pt(nv).clamp(0.0, 31.0));
                if brd != 0 {
                    let bs = self.st().p.borders.get_or_insert_with(Borders::default);
                    for (i, idx) in [(0, 2usize), (1, 0), (2, 3), (3, 1)] {
                        if brd & (1 << i) != 0 {
                            bs.pad[idx] = v;
                        }
                    }
                }
            }
            // ---- Tabellen
            "trowd" if live => {
                self.cx().row = RowDef::default();
                self.st().cbrd = 0;
            }
            "trgaph" => self.cx().row.gap = Some(pt(nv).max(0.0)),
            "trpaddl" => self.cx().row.pad[0] = Some(pt(nv).max(0.0)),
            "trpaddr" => self.cx().row.pad[1] = Some(pt(nv).max(0.0)),
            "trpaddt" => self.cx().row.pad[2] = Some(pt(nv).max(0.0)),
            "trpaddb" => self.cx().row.pad[3] = Some(pt(nv).max(0.0)),
            "trrh" => self.cx().row.h = if nv > 0 { RowHeight::AtLeast(pt(nv)) } else if nv < 0 { RowHeight::Fixed(pt(-nv)) } else { RowHeight::Auto },
            "trhdr" => self.cx().row.hdr = true,
            "trkeep" => self.cx().row.keep = true,
            "trqc" => self.cx().row.align = TableAlign::Center,
            "trqr" => self.cx().row.align = TableAlign::Right,
            "trql" => self.cx().row.align = TableAlign::Left,
            "trcbpat" => {
                let k = self.color(nv);
                self.cx().row.bg = k;
            }
            "clmrg" => self.cx().row.pend.hm = true,
            "clvmgf" => self.cx().row.pend.vm = 1,
            "clvmrg" => self.cx().row.pend.vm = 2,
            "clvertalt" => self.cx().row.pend.valign = VAlign::Top,
            "clvertalc" => self.cx().row.pend.valign = VAlign::Center,
            "clvertalb" => self.cx().row.pend.valign = VAlign::Bottom,
            "clcbpat" => {
                let k = self.color(nv);
                self.cx().row.pend.bg = k;
            }
            "cellx" if live => {
                self.st().cbrd = 0;
                let row = &mut self.cx().row;
                if row.cells.len() < 64 {
                    let mut c = std::mem::take(&mut row.pend);
                    c.right = nv;
                    row.cells.push(c);
                }
            }
            "cell" if live => {
                if self.cx().cur.is_some() || self.cx().tbl.as_ref().is_none_or(|t| t.cell.is_empty()) {
                    self.end_para(true);
                }
                let t = self.cx().tbl.get_or_insert_with(TblB::default);
                let c = std::mem::take(&mut t.cell);
                if t.cells.len() < 64 {
                    t.cells.push(c);
                }
            }
            "row" if live => {
                if self.cx().cur.is_some() {
                    self.end_para(true);
                }
                let cx = self.cx();
                let def = cx.row.clone();
                let t = cx.tbl.get_or_insert_with(TblB::default);
                let cells = std::mem::take(&mut t.cells);
                t.cell.clear();
                if def.cells.is_empty() {
                    let blocks: Vec<Block> = cells.into_iter().flatten().collect();
                    cx.blocks.extend(blocks);
                } else if t.rows.len() < 5000 {
                    t.rows.push(RawRow { def, cells });
                }
            }
            // ---- Text
            "par" | "sect" if live && w == "par" => {
                let intbl = self.st().intbl;
                self.end_para(intbl);
            }
            "line" if live => self.emit("\u{2028}"),
            "tab" if live => self.emit("\t"),
            "page" if live => {
                if self.cx().cur.as_ref().is_some_and(|p| p.runs.is_empty()) {
                    if let Some(p) = self.cx().cur.as_mut() {
                        p.p.break_before = Some(Break::Page);
                    }
                } else {
                    self.brk = true;
                }
            }
            "emdash" if live => self.emit("—"),
            "endash" if live => self.emit("–"),
            "emspace" if live => self.emit("\u{2003}"),
            "enspace" if live => self.emit("\u{2002}"),
            "qmspace" if live => self.emit("\u{2005}"),
            "bullet" if live => self.emit("•"),
            "lquote" if live => self.emit("‘"),
            "rquote" if live => self.emit("’"),
            "ldblquote" if live => self.emit("“"),
            "rdblquote" if live => self.emit("”"),
            "chpgn" if live => self.push_inline(Inline::Field(Field::PageNumber { offset: 0 })),
            "ftnalt" => {
                if let Some(c) = self.ctxs.last() {
                    if c.kind == CK::Note {
                        let story = c.story;
                        if let Some(nt) = self.b.doc.notes.values_mut().find(|x| x.story == story) {
                            nt.end = true;
                        }
                    }
                }
            }
            "footnote" if live => self.begin_note(),
            "header" | "headerr" | "headerl" | "headerf" | "footer" | "footerr" | "footerl" | "footerf" if live => {
                let footer = w.starts_with("footer");
                let kind = w.chars().last().filter(|c| matches!(c, 'l' | 'r' | 'f')).filter(|_| w.len() > 6).unwrap_or(' ');
                self.begin_hf(footer, kind);
            }
            "paperw" => self.page[0] = nv,
            "paperh" => self.page[1] = nv,
            "margl" => self.page[2] = nv,
            "margr" => self.page[3] = nv,
            "margt" => self.page[4] = nv,
            "margb" => self.page[5] = nv,
            "gutter" => self.page[6] = nv,
            _ => {}
        }
    }

    fn finish(mut self) -> (Doc, Images) {
        self.over = 0;
        while self.st.len() > 1 {
            self.close();
        }
        while self.ctxs.len() > 1 {
            self.pop_ctx();
        }
        if self.cx().cur.is_some() {
            self.end_para(false);
        }
        self.flush_table();
        let blocks = std::mem::take(&mut self.cx().blocks);
        for (k, v) in std::mem::take(&mut self.meta) {
            let m = &mut self.b.doc.meta;
            match k {
                0 => m.title = v,
                1 => m.author = v,
                2 => m.subject = v,
                3 => m.keywords = v,
                _ => m.description = v,
            }
        }
        let pg = self.page;
        let hf = std::mem::take(&mut self.hf);
        if let Some(ps) = self.b.doc.styles.page_style_mut("Standard") {
            let p = &mut ps.p;
            let ok = |v: i32, lo: i32, hi: i32| (lo..=hi).contains(&v);
            if ok(pg[0], 200, 400_000) && ok(pg[1], 200, 400_000) {
                p.w = pt(pg[0]);
                p.h = pt(pg[1]);
            }
            let (w, h) = (p.w, p.h);
            for (i, dst, lim) in [(2, 0usize, w), (3, 1, w), (4, 2, h), (5, 3, h)] {
                if pg[i] > 0 || (pg[i] == 0 && pg[0] > 0) {
                    let v = pt(pg[i]).clamp(0.0, lim / 3.0);
                    match dst {
                        0 => p.ml = v,
                        1 => p.mr = v,
                        2 => p.mt = v,
                        _ => p.mb = v,
                    }
                }
            }
            if pg[6] >= 0 && pg[0] > 0 {
                p.gutter = pt(pg[6]).clamp(0.0, w / 3.0);
            }
            let mut seen: Vec<(bool, char)> = Vec::new();
            for (footer, kind, story) in hf {
                if seen.contains(&(footer, kind)) {
                    continue;
                }
                seen.push((footer, kind));
                let h = if footer { &mut p.footer } else { &mut p.header };
                h.on = true;
                match kind {
                    'l' => {
                        h.story_left = story;
                        h.same_lr = false;
                    }
                    'f' => {
                        h.story_first = story;
                        h.same_first = false;
                    }
                    _ => h.story = story,
                }
            }
        }
        self.b.finish(blocks)
    }
}

/// Liest RTF (Zeichensatz Windows-1252 und Unicode-Escapes); Tabellen, Listen, Bilder (PNG/JPEG), Noten, Kopf-/Fußzeilen, Felder.
/// Fehler nur, wenn die Daten nicht mit `{\rtf` beginnen; abgeschnittene Dateien werden so weit wie möglich gelesen.
pub fn import(bytes: &[u8]) -> Result<(Doc, Images), String> {
    let mut s = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    while let Some((c, rest)) = s.split_first() {
        if c.is_ascii_whitespace() {
            s = rest;
        } else {
            break;
        }
    }
    if !s.starts_with(b"{\\rtf") {
        return Err("Keine RTF-Datei".to_string());
    }
    let mut im = Imp::new();
    im.run(s);
    Ok(im.finish())
}


#[cfg(test)]
mod tests {
    use super::super::text::fixtures::*;
    use super::*;

    fn imp(b: &[u8]) -> Doc {
        let (d, _) = import(b).expect("RTF");
        check(&d);
        d
    }

    fn s(b: &[u8]) -> String {
        String::from_utf8_lossy(b).into_owned()
    }

    #[test]
    fn export_ist_ascii_und_wohlgeformt() {
        let (d, imgs) = rich_doc();
        let b = export(&d, &imgs);
        assert!(b.starts_with(b"{\\rtf1\\ansi"));
        assert!(b.iter().all(|c| *c < 0x80), "Nicht-ASCII im RTF");
        let t = s(&b);
        let (mut depth, mut i) = (0i32, 0);
        let by = t.as_bytes();
        while i < by.len() {
            match by[i] {
                b'\\' => i += 1,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    assert!(depth >= 0, "überzählige Klammer bei {i}");
                }
                _ => {}
            }
            i += 1;
        }
        assert_eq!(depth, 0, "Klammern nicht ausgeglichen");
        for w in ["\\fonttbl", "\\colortbl", "\\stylesheet", "\\trowd", "\\clmgf", "\\clmrg", "\\pngblip", "\\footnote", "HYPERLINK", "\\pntext", "\\u"] {
            assert!(t.contains(w), "{w} fehlt");
        }
    }

    #[test]
    fn rundlauf_reiches_dokument() {
        let (d, imgs) = rich_doc();
        let b = export(&d, &imgs);
        let (d2, imgs2) = import(&b).unwrap();
        check(&d2);
        assert_eq!(para_with(&d2, "Hauptüberschrift").unwrap().style, "Überschrift 1");
        assert_eq!(run_with(&d2, "fett").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d2, "kursiv").unwrap().a.p.italic, Some(true));
        assert_eq!(run_with(&d2, "Link").unwrap().a.link, "https://example.org/x?a=1&b=2");
        assert!(all_text(&d2).contains("<&> ÄÖÜß €"), "{}", all_text(&d2));
        assert_eq!(d2.notes.len(), 1);
        assert!(all_text(&d2).contains("Text der Fußnote"));
        let (a, u, z) = (para_with(&d2, "Erster Punkt").unwrap(), para_with(&d2, "Unterpunkt").unwrap(), para_with(&d2, "Zweiter Punkt").unwrap());
        assert_eq!((a.level, u.level, z.level), (0, 1, 0));
        assert_eq!(d2.styles.para_fmt(a).list, LIST_NUMBER);
        assert_eq!(a.restart, 0);
        assert_eq!(z.restart, 0, "Zählung läuft weiter");
        let t = first_table(&d2).expect("Tabelle");
        assert_eq!((t.rows.len(), t.cols.len()), (3, 3));
        assert_eq!(t.p.header_rows, 1);
        let c = &t.rows[1].cells[0];
        assert_eq!(c.cs, 2);
        assert!(t.rows[1].cells[1].covered);
        assert_eq!(d2.story(c.story).plain(), "verbunden");
        assert_eq!(d2.story(t.rows[1].cells[2].story).plain(), "rechts");
        assert_eq!(d2.frames.len(), 1);
        let fr = d2.frames.values().next().unwrap();
        assert!(matches!(&fr.kind, FrameKind::Image(i) if imgs2.contains_key(&i.file)));
        assert_eq!(fr.alt, "Rotes Bild");
        assert!((fr.w - 60.0).abs() < 1.0 && (fr.h - 30.0).abs() < 1.0, "{}x{}", fr.w, fr.h);
    }

    #[test]
    fn rundlauf_zweiter_durchgang_stabil() {
        let (d, imgs) = rich_doc();
        let (d2, i2) = import(&export(&d, &imgs)).unwrap();
        let (d3, _) = import(&export(&d2, &i2)).unwrap();
        assert_eq!(all_text(&d2), all_text(&d3));
        assert_eq!(d2.body().blocks.len(), d3.body().blocks.len());
    }

    #[test]
    fn rundlauf_zeichenformate_und_absatzformate() {
        let mut doc = Doc::new();
        let attr = |f: &dyn Fn(&mut CharProps)| {
            let mut a = Attr::default();
            f(&mut a.p);
            a
        };
        let runs = vec![
            Run::new("rot", attr(&|p| p.color = Some(0xFFFF0000))),
            Run::plain(" "),
            Run::new("gelb", attr(&|p| p.highlight = Some(0xFFFFFF00))),
            Run::plain(" "),
            Run::new("unter", attr(&|p| p.underline = Some(LineKind::Double))),
            Run::plain(" "),
            Run::new("durch", attr(&|p| p.strike = Some(Strike::Single))),
            Run::plain(" "),
            Run::new("hoch", attr(&|p| p.pos = Some(VPos::Sup))),
            Run::plain(" "),
            Run::new("gross", attr(&|p| p.size = Some(24.0))),
            Run::plain(" "),
            Run::new("mono", attr(&|p| p.font = Some("OwnDraw Mono".into()))),
            Run::plain(" "),
            Run::new("kap", attr(&|p| p.caps = Some(Caps::Small))),
        ];
        let mut p = Para { style: "Textkörper".into(), runs, ..Para::default() };
        p.p.align = Some(Align::Center);
        p.p.space_after = Some(20.0);
        p.p.indent_left = Some(36.0);
        p.p.line_spacing = Some(LineSpacing::Prop(1.5));
        p.p.tabs = Some(vec![Tab { pos: 100.0, kind: TabKind::Right, fill: Some('.'), dec: None }]);
        p.p.borders = Some(Borders::all(Border::solid(1.0, 0xFF0000FF), 3.0));
        p.p.bg = Some(0xFFEEEEEE);
        doc.stories.insert(BODY, Story { blocks: vec![Block::para(p)] });
        doc.repair();
        let d = imp(&export(&doc, &Images::new()));
        assert_eq!(run_with(&d, "rot").unwrap().a.p.color, Some(0xFFFF0000));
        assert_eq!(run_with(&d, "gelb").unwrap().a.p.highlight, Some(0xFFFFFF00));
        assert_eq!(run_with(&d, "unter").unwrap().a.p.underline, Some(LineKind::Double));
        assert_eq!(run_with(&d, "durch").unwrap().a.p.strike, Some(Strike::Single));
        assert_eq!(run_with(&d, "hoch").unwrap().a.p.pos, Some(VPos::Sup));
        assert_eq!(run_with(&d, "gross").unwrap().a.p.size, Some(24.0));
        assert!(run_with(&d, "mono").unwrap().a.p.font.is_some());
        assert_eq!(run_with(&d, "kap").unwrap().a.p.caps, Some(Caps::Small));
        let q = para_with(&d, "rot").unwrap();
        assert_eq!(q.p.align, Some(Align::Center));
        assert_eq!(q.p.space_after, Some(20.0));
        assert_eq!(q.p.indent_left, Some(36.0));
        assert_eq!(q.p.line_spacing, Some(LineSpacing::Prop(1.5)));
        let tabs = q.p.tabs.clone().unwrap();
        assert_eq!((tabs[0].pos, tabs[0].kind, tabs[0].fill), (100.0, TabKind::Right, Some('.')));
        let b = q.p.borders.unwrap();
        assert!(b.t.visible() && b.l.visible() && b.b.visible() && b.r.visible());
        assert_eq!(b.t.color & 0xFFFFFF, 0x0000FF);
        assert_eq!(q.p.bg, Some(0xFFEEEEEE));
    }

    #[test]
    fn rundlauf_vorlagen() {
        let mut doc = Doc::new();
        doc.styles.para.push(ParaStyle { name: "Meine Vorlage".into(), parent: "Textkörper".into(), c: CharProps { bold: Some(true), color: Some(0xFF008000), ..Default::default() }, p: ParaProps { align: Some(Align::Right), ..Default::default() }, user: true, ..ParaStyle::default() });
        doc.styles.chr.push(CharStyle { name: "Meine Zeichen".into(), parent: String::new(), c: CharProps { italic: Some(true), ..Default::default() }, user: true, hidden: false, auto_update: false });
        let mut a = Attr::default();
        a.cs = "Meine Zeichen".into();
        let p = Para { style: "Meine Vorlage".into(), runs: vec![Run::plain("A "), Run::new("B", a)], ..Para::default() };
        doc.stories.insert(BODY, Story { blocks: vec![Block::para(p), Block::para(Para::with_text("Überschrift 2", "H2"))] });
        doc.repair();
        let d = imp(&export(&doc, &Images::new()));
        let p = para_with(&d, "A ").unwrap();
        assert_eq!(p.style, "Meine Vorlage");
        let st = d.styles.para_style("Meine Vorlage").unwrap();
        assert_eq!(st.parent, "Textkörper");
        assert_eq!(st.c.bold, Some(true));
        assert_eq!(st.p.align, Some(Align::Right));
        assert_eq!(run_with(&d, "B").unwrap().a.cs, "Meine Zeichen");
        assert_eq!(d.styles.char_style("Meine Zeichen").unwrap().c.italic, Some(true));
        assert_eq!(para_with(&d, "H2").unwrap().style, "Überschrift 2");
        assert_eq!(d.styles.para_style("Überschrift 2").unwrap().p.outline_level, Some(2));
    }

    #[test]
    fn rundlauf_aufzaehlung_und_kopf_fusszeile() {
        let mut doc = Doc::new();
        let mut blocks = Vec::new();
        for t in ["eins", "zwei"] {
            let mut p = Para::with_text("Liste", t);
            p.p.list = Some(LIST_BULLET.to_string());
            blocks.push(Block::para(p));
        }
        let h = doc.new_story("Kopfzeile");
        doc.stories.insert(h, Story { blocks: vec![Block::para(Para::with_text("Kopfzeile", "Kopftext"))] });
        let f = doc.new_story("Fußzeile");
        let fp = Para { style: "Fußzeile".into(), runs: vec![Run::plain("Seite "), Run::inline(Inline::Field(Field::PageNumber { offset: 0 }), Attr::default())], ..Para::default() };
        doc.stories.insert(f, Story { blocks: vec![Block::para(fp)] });
        {
            let ps = doc.styles.page_style_mut("Standard").unwrap();
            ps.p.header.on = true;
            ps.p.header.story = h;
            ps.p.footer.on = true;
            ps.p.footer.story = f;
            ps.p.w = 420.0;
            ps.p.h = 595.0;
            ps.p.ml = 40.0;
        }
        doc.stories.insert(BODY, Story { blocks });
        doc.repair();
        let d = imp(&export(&doc, &Images::new()));
        let e = para_with(&d, "eins").unwrap();
        assert_eq!(d.styles.para_fmt(e).list, LIST_BULLET);
        let pg = d.styles.page_or_default("Standard");
        assert!(pg.p.header.on && pg.p.footer.on);
        assert_eq!(d.story(pg.p.header.story).plain(), "Kopftext");
        let fs = d.story(pg.p.footer.story);
        let fpara = fs.para(0).unwrap();
        assert!(fpara.runs.iter().any(|r| matches!(r.a.inl, Some(Inline::Field(Field::PageNumber { .. })))));
        assert!(fpara.text().starts_with("Seite"));
        assert_eq!((pg.p.w, pg.p.h, pg.p.ml), (420.0, 595.0, 40.0));
    }

    #[test]
    fn export_leer_und_seltsam() {
        let b = export(&Doc::new(), &Images::new());
        check(&imp(&b));
        let mut doc = Doc::new();
        let mut p = Para::with_text("Gibt es nicht", "x");
        p.p.list = Some("Unbekannte Liste".into());
        p.level = 9;
        let q = Para { runs: vec![Run::inline(Inline::Frame(999), Attr::default()), Run::inline(Inline::Note(888), Attr::default()), Run::inline(Inline::Comment(7), Attr::default())], ..Para::default() };
        doc.stories.insert(BODY, Story { blocks: vec![Block::para(p), Block::para(q)] });
        check(&imp(&export(&doc, &Images::new())));
    }

    // ---------------------------------------------------------------- fremde Dateien

    #[test]
    fn einfaches_rtf_wordpad_stil() {
        let r = br"{\rtf1\ansi\ansicpg1252\deff0\nouicompat\deflang1031{\fonttbl{\f0\fnil\fcharset0 Calibri;}{\f1\fswiss\fcharset0 Arial;}}
{\colortbl ;\red255\green0\blue0;\red0\green0\blue255;}
{\*\generator Riched20 10.0.19041}\viewkind4\uc1
\pard\sa200\sl276\slmult1\f0\fs22\lang7 Hallo \b Welt\b0  mit \cf1 rot\cf0  und \i kursiv\i0 .\par
\pard\qc\f1 Zentriert \'e4\'f6\'fc \u8364? \u228?\par
}";
        let d = imp(r);
        assert_eq!(para_with(&d, "Hallo").unwrap().text(), "Hallo Welt mit rot und kursiv.");
        assert_eq!(run_with(&d, "Welt").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d, "rot").unwrap().a.p.color, Some(0xFFFF0000));
        assert_eq!(run_with(&d, "kursiv").unwrap().a.p.italic, Some(true));
        let z = para_with(&d, "Zentriert").unwrap();
        assert_eq!(z.text(), "Zentriert äöü € ä");
        assert_eq!(z.p.align, Some(Align::Center));
        assert_eq!(d.body().blocks.len(), 2, "kein überzähliger Absatz nach dem letzten \\par");
    }

    #[test]
    fn word_stil_mit_stylesheet_liste_und_tabelle() {
        let r = br"{\rtf1\ansi\ansicpg1252\deff0\deflang1031
{\fonttbl{\f0\fswiss\fprq2\fcharset0 Calibri;}{\f1\fnil\fcharset2 Symbol;}}
{\colortbl;\red0\green0\blue0;\red47\green84\blue150;}
{\stylesheet{\ql \li0\ri0\sa160\sl259\slmult1\widctlpar\wrapdefault\aspalpha\aspnum\faauto\adjustright\rin0\lin0\itap0 \rtlch\fcs1 \af0\afs22\alang1025 \ltrch\fcs0 \f0\fs22\lang1031\langfe1031\cgrid\langnp1031\langfenp1031 \snext0 \sqformat \spriority0 Normal;}
{\s1\ql \li0\ri0\sb240\sa0\sl259\slmult1\keepn\widctlpar\outlinelevel0 \f0\fs32\cf2 \sbasedon0 \snext0 \sqformat \spriority9 heading 1;}
{\*\cs10 \additive \ssemihidden \sunhideused \spriority1 Default Paragraph Font;}
{\*\cs15 \additive \b \sbasedon10 Strong;}
{\*\ts11\tsrowd\trftsWidthB3\trpaddl108\trpaddr108 \ql \li0 \sbasedon0 \snext11 Normal Table;}}
\pard\plain \s1\ql \li0\ri0\sb240\sa0\keepn\widctlpar\outlinelevel0 \f0\fs32\cf2 Kapitel Eins\par
\pard\plain \ql \li0\ri0\sa160 \f0\fs22 Text mit {\cs15\b stark}.\par
{\listtext\pard\plain\f1\fs20 \'b7\tab}\pard\plain \ql \fi-360\li720\ri0\sa0\widctlpar\ls1\ilvl0 \f0\fs22 Punkt A\par
{\listtext\pard\plain\f0\fs22 1.\tab}\pard\plain \ql \fi-360\li720\ri0\widctlpar\ls2\ilvl0 \f0\fs22 Nummer\par
\trowd \trgaph108\trleft-108\trbrdrt\brdrs\brdrw10 \clbrdrt\brdrs\brdrw10 \clbrdrl\brdrs\brdrw10 \clbrdrb\brdrs\brdrw10 \clbrdrr\brdrs\brdrw10 \cellx3000\clbrdrt\brdrs\brdrw10 \clbrdrb\brdrs\brdrw10 \cellx6000
\pard\plain \intbl\ql \f0\fs22 L1\cell L2\cell \row
\trowd \trgaph108\trleft-108\clmgf\cellx3000\clmrg\cellx6000
\pard\plain \intbl\ql \f0\fs22 breit\cell \cell \row
\pard\plain \ql \f0\fs22 Nach der Tabelle\par}";
        let d = imp(r);
        let h = para_with(&d, "Kapitel Eins").unwrap();
        assert_eq!(h.style, "Überschrift 1");
        assert_eq!(d.styles.para_style("Überschrift 1").unwrap().p.outline_level, Some(1));
        assert_eq!(run_with(&d, "stark").unwrap().a.cs, "Strong");
        let a = para_with(&d, "Punkt A").unwrap();
        assert_eq!(d.styles.para_fmt(a).list, LIST_BULLET);
        let n = para_with(&d, "Nummer").unwrap();
        assert_eq!(d.styles.para_fmt(n).list, LIST_NUMBER);
        let t = first_table(&d).expect("Tabelle");
        assert_eq!((t.rows.len(), t.cols.len()), (2, 2));
        assert_eq!(t.rows[1].cells[0].cs, 2);
        assert!(t.rows[1].cells[1].covered);
        assert!(t.rows[0].cells[0].p.l.visible());
        assert!(!t.rows[0].cells[1].p.l.visible());
        assert_eq!(d.story(t.rows[0].cells[1].story).plain(), "L2");
        assert!((t.cols[0] - 150.0).abs() < 0.5);
        assert!(para_with(&d, "Nach der Tabelle").is_some());
        assert_eq!(d.body().blocks.iter().filter(|b| b.is_table()).count(), 1);
    }

    #[test]
    fn senkrecht_verbundene_zellen() {
        let r = br"{\rtf1\ansi
\trowd \clvmgf\cellx1000\cellx2000
\pard\intbl oben\cell zwei\cell \row
\trowd \clvmrg\cellx1000\cellx2000
\pard\intbl\cell drei\cell \row
\pard fertig\par}";
        let d = imp(r);
        let t = first_table(&d).unwrap();
        assert_eq!((t.rows.len(), t.cols.len()), (2, 2));
        assert_eq!(t.rows[0].cells[0].rs, 2);
        assert!(t.rows[1].cells[0].covered);
        assert_eq!(d.story(t.rows[1].cells[1].story).plain(), "drei");
    }

    #[test]
    fn bild_hex_und_binaer_und_nonshppict() {
        let png = png(6, 3);
        let hex = hex_enc(&png);
        let r = format!("{{\\rtf1\\ansi {{\\*\\shppict{{\\pict\\pngblip\\picwgoal600\\pichgoal300 {hex}}}}}{{\\nonshppict{{\\pict\\wmetafile8 0102030405}}}} text\\par}}");
        let (d, imgs) = import(r.as_bytes()).unwrap();
        check(&d);
        assert_eq!(d.frames.len(), 1);
        assert_eq!(imgs.len(), 1);
        let f = d.frames.values().next().unwrap();
        assert!((f.w - 30.0).abs() < 0.5 && (f.h - 15.0).abs() < 0.5);
        let mut b = format!("{{\\rtf1 {{\\pict\\pngblip\\bin{} ", png.len()).into_bytes();
        b.extend(&png);
        b.extend(b"}\\par}");
        let (d2, _) = import(&b).unwrap();
        check(&d2);
        assert_eq!(d2.frames.len(), 1);
    }

    #[test]
    fn fussnote_endnote_und_felder() {
        let r = br#"{\rtf1\ansi Satz{\super\chftn}{\footnote\pard\plain\s1 {\super\chftn} Die Notiz.\par} und{\footnote\ftnalt Ende} \par
Seite {\field{\*\fldinst PAGE}{\fldrslt 7}} von {\field{\*\fldinst NUMPAGES}{\fldrslt 9}}, {\field{\*\fldinst HYPERLINK "http://x.y/z"}{\fldrslt {\ul\cf1 Link}}}\par}"#;
        let d = imp(r);
        assert_eq!(d.notes.len(), 2);
        let ends: Vec<bool> = d.notes.values().map(|n| n.end).collect();
        assert!(ends.contains(&true) && ends.contains(&false));
        assert!(all_text(&d).contains("Die Notiz."));
        let p = para_with(&d, "Seite").unwrap();
        let fields: Vec<&Inline> = p.runs.iter().filter_map(|r| r.a.inl.as_ref()).collect();
        assert!(fields.iter().any(|i| matches!(i, Inline::Field(Field::PageNumber { .. }))));
        assert!(fields.iter().any(|i| matches!(i, Inline::Field(Field::PageCount))));
        assert!(!p.text().contains('7') && !p.text().contains('9'));
        assert_eq!(run_with(&d, "Link").unwrap().a.link, "http://x.y/z");
    }

    #[test]
    fn unicode_ersatzzeichen_und_surrogate() {
        let r = br"{\rtf1\ansi\uc2 a\u8364?? b\u-10179?\u-8704?x \uc1\u55357?\u56832?!\par}";
        let d = imp(r);
        let t = d.body().plain();
        assert!(t.starts_with("a€ b"), "{t}");
        assert!(t.contains('\u{1F600}'), "{t}");
    }

    #[test]
    fn info_und_seitenformat() {
        let r = br"{\rtf1\ansi{\info{\title Mein Titel}{\author Ich}}\paperw11906\paperh16838\margl1417\margr1417\margt1134\margb1134 Text\par}";
        let d = imp(r);
        assert_eq!(d.meta.title, "Mein Titel");
        assert_eq!(d.meta.author, "Ich");
        let p = d.styles.page_or_default("Standard").p;
        assert!((p.w - 595.3).abs() < 0.1 && (p.h - 841.9).abs() < 0.1);
        assert!((p.ml - 70.85).abs() < 0.1 && (p.mt - 56.7).abs() < 0.1);
    }

    #[test]
    fn keine_rtf_datei() {
        assert_eq!(import(b"hallo").unwrap_err(), "Keine RTF-Datei");
        assert!(import(b"").is_err());
        assert!(import(b"{\\rt").is_err());
        assert!(import(b"  \n{\\rtf1 ok}").is_ok());
        assert!(import(&[0xEF, 0xBB, 0xBF, b'{', b'\\', b'r', b't', b'f']).is_ok());
    }

    // ---------------------------------------------------------------- Kaputte Eingaben

    #[test]
    fn kaputtes_rtf_ohne_absturz() {
        let cases: Vec<&[u8]> = vec![
            b"{\\rtf1",
            b"{\\rtf1 {",
            b"{\\rtf1 }}}}",
            b"{\\rtf1 \\",
            b"{\\rtf1 \\'",
            b"{\\rtf1 \\'z",
            b"{\\rtf1 \\u",
            b"{\\rtf1 \\u99999999999999?",
            b"{\\rtf1 \\fs-",
            b"{\\rtf1 \\bin99999999 abc",
            b"{\\rtf1 {\\pict\\pngblip 89504e47}}",
            b"{\\rtf1 {\\pict\\pngblip zz}}",
            b"{\\rtf1 {\\fonttbl{\\f0 Arial;",
            b"{\\rtf1 {\\colortbl;\\red999999999\\green-5\\blue",
            b"{\\rtf1 {\\stylesheet{\\s1 A;}{\\s2\\sbasedon2 B;}{\\s3\\sbasedon3\\snext3 C;}}\\s2 x\\s3 y\\par}",
            b"{\\rtf1 \\trowd\\cellx0\\cellx-5\\cellx100 \\cell\\cell\\cell\\row \\row \\cell \\cellx",
            b"{\\rtf1 \\trowd\\clmrg\\cellx10\\clmrg\\cellx20\\clvmrg\\cellx30 a\\cell b\\cell\\row",
            b"{\\rtf1 \\trowd\\clvmrg\\cellx10 \\intbl a\\cell\\row \\trowd\\clvmrg\\cellx10 \\intbl b\\cell\\row}",
            b"{\\rtf1 {\\footnote {\\footnote {\\footnote x}}}}",
            b"{\\rtf1 {\\header {\\header text}}{\\footer}}",
            b"{\\rtf1 {\\field{\\*\\fldinst HYPERLINK \"}{\\fldrslt x}}}",
            b"{\\rtf1 {\\*\\unknown {\\nested \\par text}} ok}",
            b"{\\rtf1 \\pn\\pnlvlblt\\pnstart99999999999 {\\*\\pn\\pnlvlbody\\pnstart-3}x\\par}",
            b"{\\rtf1 \\ilvl99\\ls5 x\\par}",
            b"{\\rtf1 \\brdrt\\brdrs\\brdrw99999\\brsp-4 x\\par}",
            b"{\\rtf1 \\paperw-5\\paperh0\\margl99999999 x}",
            b"{\\rtf1 \\sl-99999999\\slmult1 \\fs0 \\charscalex0 x\\par}",
        ];
        for c in cases {
            let (d, _) = import(c).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(c)));
            check(&d);
        }
    }

    #[test]
    fn tiefe_verschachtelung_ohne_absturz() {
        let mut b = b"{\\rtf1 ".to_vec();
        b.extend("{\\b ".repeat(5000).as_bytes());
        b.extend(b"text");
        b.extend("}".repeat(5000).as_bytes());
        b.extend(b"\\par}");
        check(&import(&b).unwrap().0);
        let mut b = b"{\\rtf1 ".to_vec();
        b.extend("{\\footnote x".repeat(300).as_bytes());
        check(&import(&b).unwrap().0);
        let mut b = b"{\\rtf1 \\trowd".to_vec();
        for i in 0..300 {
            b.extend(format!("\\cellx{}", i * 10).as_bytes());
        }
        b.extend(b" a\\cell\\row x\\par}");
        check(&import(&b).unwrap().0);
    }

    #[test]
    fn zufallsbytes_ohne_absturz() {
        for sd in 0..60 {
            let mut b = b"{\\rtf1 ".to_vec();
            b.extend(noise(sd, 500));
            check(&import(&b).unwrap().0);
        }
    }

    #[test]
    fn zufall_aus_rtf_bausteinen_ohne_absturz() {
        let toks: [&str; 40] = ["{", "}", "\\par ", "\\b ", "\\b0 ", "text ", "\\trowd", "\\cellx1000", "\\cellx2000", "\\cell ", "\\row ", "\\intbl ", "\\clmrg", "\\clvmgf", "\\clvmrg", "{\\footnote ", "{\\header ", "{\\pict\\pngblip ", "\\bin3 abc", "\\'e4", "\\u228?", "\\u-3?", "\\uc0", "{\\*\\x ", "{\\fonttbl{\\f0 A;}}", "{\\colortbl;\\red1\\green2\\blue3;}", "\\cf1 ", "\\f0 ", "\\s1 ", "{\\stylesheet{\\s1 N;}}", "\\pard", "\\plain", "\\ls1\\ilvl1 ", "{\\pntext 1.\\tab}", "{\\*\\pn\\pnlvlbody\\pnstart3}", "{\\field{\\*\\fldinst PAGE}{\\fldrslt 1}}", "\\brdrt\\brdrs\\brdrw10 ", "\\clbrdrl\\brdrs ", "\\li-100 ", "\\tx500 "];
        for sd in 0..200u64 {
            let r = noise(sd + 11, 80);
            let mut t = String::from("{\\rtf1 ");
            for b in r {
                t.push_str(toks[b as usize % toks.len()]);
            }
            check(&import(t.as_bytes()).unwrap().0);
        }
    }

    #[test]
    fn abgeschnittene_exporte_ohne_absturz() {
        let (d, imgs) = rich_doc();
        let b = export(&d, &imgs);
        let mut i = 5;
        let mut n = 0;
        while i < b.len() {
            check(&import(&b[..i]).unwrap().0);
            i += 61;
            n += 1;
        }
        assert!(n > 10);
    }
}
