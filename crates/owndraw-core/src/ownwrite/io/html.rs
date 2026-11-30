//! HTML lesen und schreiben (auch Zwischenablage).
//!
//! Export: eigenständige HTML5-Datei mit semantischen Elementen, Formatvorlagen als CSS-Klassen (`s-…` für Absatz-, `c-…`
//! für Zeichenvorlagen; `data-style`/`data-cs` nennen den echten Namen), direkter Formatierung als `style`, Bildern als
//! `data:`-URI und Fußnoten als Abschnitt am Ende. Import: tolerant gegenüber beliebigem HTML (Browser, Word, ODT-Programme,
//! Google Docs) mit eigenem Zerleger und einer kleinen CSS-Auswertung (Element-, Klassen- und ID-Selektoren).

use super::text::*;
use super::Images;
use crate::ownwrite::fonts::{family_of, Family};
use crate::ownwrite::style::{LIST_BULLET, LIST_NUMBER};
use crate::ownwrite::*;
use std::collections::{BTreeSet, HashMap};

// ------------------------------------------------------------------ Hilfen

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' => {}
            c => o.push(c),
        }
    }
    o
}

/// Klassenname aus einem Vorlagennamen: „Überschrift 1“ → „ueberschrift-1“.
fn slug(name: &str) -> String {
    let mut o = String::new();
    for c in name.chars() {
        match c {
            'ä' | 'Ä' => o.push_str("ae"),
            'ö' | 'Ö' => o.push_str("oe"),
            'ü' | 'Ü' => o.push_str("ue"),
            'ß' => o.push_str("ss"),
            c if c.is_ascii_alphanumeric() => o.push(c.to_ascii_lowercase()),
            _ => {
                if !o.ends_with('-') && !o.is_empty() {
                    o.push('-');
                }
            }
        }
    }
    o.trim_end_matches('-').to_string()
}

fn pt(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn css_font(name: &str) -> String {
    let f = family_of(name);
    format!("'{}',{}", f.export_name(), f.generic())
}

fn border_css(b: &Border) -> String {
    if !b.visible() {
        return "none".into();
    }
    let st = match b.style {
        BorderStyle::Solid => "solid",
        BorderStyle::Dotted => "dotted",
        BorderStyle::Dashed => "dashed",
        BorderStyle::Double => "double",
    };
    format!("{}pt {} {}", pt(b.w), st, hex6(b.color))
}

fn char_css(c: &CharProps) -> String {
    let mut s = String::new();
    let mut put = |k: &str, v: String| {
        s.push_str(k);
        s.push(':');
        s.push_str(&v);
        s.push(';');
    };
    if let Some(f) = &c.font {
        put("font-family", css_font(f));
    }
    if let Some(v) = c.size {
        put("font-size", format!("{}pt", pt(v)));
    }
    if let Some(v) = c.bold {
        put("font-weight", if v { "bold" } else { "normal" }.into());
    }
    if let Some(v) = c.italic {
        put("font-style", if v { "italic" } else { "normal" }.into());
    }
    if let Some(v) = c.color.filter(|v| *v >> 24 != 0) {
        put("color", hex6(v));
    }
    if let Some(v) = c.highlight.filter(|v| *v >> 24 != 0) {
        put("background-color", hex6(v));
    }
    let mut dec = Vec::new();
    if c.underline.is_some_and(|u| u != LineKind::None) {
        dec.push("underline");
    }
    if c.overline.is_some_and(|u| u != LineKind::None) {
        dec.push("overline");
    }
    if c.strike.is_some_and(|u| u != Strike::None) {
        dec.push("line-through");
    }
    if !dec.is_empty() {
        put("text-decoration", dec.join(" "));
        match c.underline {
            Some(LineKind::Double) => put("text-decoration-style", "double".into()),
            Some(LineKind::Dotted) => put("text-decoration-style", "dotted".into()),
            Some(LineKind::Dash) => put("text-decoration-style", "dashed".into()),
            Some(LineKind::Wave) => put("text-decoration-style", "wavy".into()),
            _ => {}
        }
        if let Some(u) = c.underline_color.filter(|u| *u >> 24 != 0) {
            put("text-decoration-color", hex6(u));
        }
    } else if c.underline == Some(LineKind::None) || c.strike == Some(Strike::None) {
        put("text-decoration", "none".into());
    }
    match c.caps {
        Some(Caps::Upper) => put("text-transform", "uppercase".into()),
        Some(Caps::Lower) => put("text-transform", "lowercase".into()),
        Some(Caps::Title) => put("text-transform", "capitalize".into()),
        Some(Caps::Small) => put("font-variant", "small-caps".into()),
        _ => {}
    }
    match c.pos {
        Some(VPos::Sup) => put("vertical-align", "super".into()),
        Some(VPos::Sub) => put("vertical-align", "sub".into()),
        _ => {}
    }
    if let Some(v) = c.spacing.filter(|v| *v != 0.0) {
        put("letter-spacing", format!("{}pt", pt(v)));
    }
    if c.hidden == Some(true) {
        put("display", "none".into());
    }
    s
}

fn para_css(p: &ParaProps) -> String {
    let mut s = String::new();
    let mut put = |k: &str, v: String| {
        s.push_str(k);
        s.push(':');
        s.push_str(&v);
        s.push(';');
    };
    if let Some(a) = p.align {
        put("text-align", match a {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "justify",
        }
        .into());
    }
    if let Some(v) = p.indent_left {
        put("margin-left", format!("{}pt", pt(v)));
    }
    if let Some(v) = p.indent_right {
        put("margin-right", format!("{}pt", pt(v)));
    }
    if let Some(v) = p.indent_first {
        put("text-indent", format!("{}pt", pt(v)));
    }
    if let Some(v) = p.space_before {
        put("margin-top", format!("{}pt", pt(v)));
    }
    if let Some(v) = p.space_after {
        put("margin-bottom", format!("{}pt", pt(v)));
    }
    match p.line_spacing {
        Some(LineSpacing::Prop(x)) => put("line-height", pt(x)),
        Some(LineSpacing::AtLeast(x)) | Some(LineSpacing::Fixed(x)) => put("line-height", format!("{}pt", pt(x))),
        _ => {}
    }
    if let Some(v) = p.bg.filter(|v| *v >> 24 != 0) {
        put("background-color", hex6(v));
    }
    if let Some(b) = &p.borders {
        if b.l.visible() && b.r.visible() && b.t.visible() && b.b.visible() && b.l == b.r && b.l == b.t && b.l == b.b {
            put("border", border_css(&b.l));
        } else {
            for (n, x) in [("left", &b.l), ("right", &b.r), ("top", &b.t), ("bottom", &b.b)] {
                if x.visible() {
                    put(&format!("border-{n}"), border_css(x));
                }
            }
        }
        if b.any() && b.pad.iter().any(|v| *v != 0.0) {
            put("padding", b.pad.iter().map(|v| format!("{}pt", pt(*v))).collect::<Vec<_>>().join(" ").replace("  ", " "));
        }
    }
    match p.break_before {
        Some(Break::Page) => put("page-break-before", "always".into()),
        Some(Break::Column) => put("break-before", "column".into()),
        _ => {}
    }
    match p.break_after {
        Some(Break::Page) => put("page-break-after", "always".into()),
        Some(Break::Column) => put("break-after", "column".into()),
        _ => {}
    }
    if p.keep_together == Some(true) {
        put("page-break-inside", "avoid".into());
    }
    s
}

fn list_type(k: &NumKind) -> (bool, String) {
    match k {
        NumKind::Bullet('•') | NumKind::None => (false, "disc".into()),
        NumKind::Bullet('◦') => (false, "circle".into()),
        NumKind::Bullet('▪') => (false, "square".into()),
        NumKind::Bullet(c) => (false, format!("\"{c} \"")),
        NumKind::Arabic => (true, "decimal".into()),
        NumKind::AlphaUpper => (true, "upper-alpha".into()),
        NumKind::AlphaLower => (true, "lower-alpha".into()),
        NumKind::RomanUpper => (true, "upper-roman".into()),
        NumKind::RomanLower => (true, "lower-roman".into()),
    }
}

// ------------------------------------------------------------------ Export

struct H<'a> {
    ex: Ex<'a>,
    used_p: BTreeSet<String>,
    used_c: BTreeSet<String>,
}

impl<'a> H<'a> {
    /// ` class="…" data-style="…" style="…"` für Absatz-Elemente.
    fn pattrs(&mut self, p: &Para, expected: &str) -> String {
        let mut s = String::new();
        if self.ex.doc.styles.para_style(&p.style).is_some() {
            self.used_p.insert(p.style.clone());
            s.push_str(&format!(" class=\"s-{}\"", slug(&p.style)));
        }
        if p.style != expected {
            s.push_str(&format!(" data-style=\"{}\"", esc(&p.style)));
        }
        let css = para_css(&p.p);
        if !css.is_empty() {
            s.push_str(&format!(" style=\"{css}\""));
        }
        s
    }

    fn inl(&mut self, inl: &Inline, a: &Attr, post: &mut String) -> String {
        let doc = self.ex.doc;
        match inl {
            Inline::Field(f) => {
                let t = esc(&self.ex.fx.text(doc, f));
                let kind = match f {
                    Field::PageNumber { .. } => "page",
                    Field::PageCount => "pages",
                    Field::Date { .. } => "date",
                    Field::Time { .. } => "time",
                    _ => return t,
                };
                format!("<span class=\"field\" data-field=\"{kind}\">{t}</span>")
            }
            Inline::Note(id) => {
                let (Some(n), Some(label)) = (doc.notes.get(id), self.ex.notes.get(id)) else { return String::new() };
                let no = self.ex.note_no(*id);
                let (k, cls) = if n.end { ("en", "en") } else { ("fn", "fn") };
                format!("<sup class=\"{cls}\"><a id=\"{k}ref{no}\" href=\"#{k}{no}\">{}</a></sup>", esc(label))
            }
            Inline::Frame(id) => {
                let Some(fr) = doc.frames.get(id) else { return String::new() };
                if let Some(s) = fr.story() {
                    if matches!(fr.kind, FrameKind::Text { .. }) {
                        let mut inner = String::new();
                        self.blocks(doc.story(s), &mut inner, 1);
                        post.push_str(&format!("<div class=\"frame\" style=\"width:{}pt\">\n{inner}</div>\n", pt(fr.w)));
                        return String::new();
                    }
                }
                if let FrameKind::Floating { src, name, scroll, border, space, .. } = &fr.kind {
                    let mut a = format!(" src=\"{}\" style=\"width:{}pt;height:{}pt\"", esc(src), pt(fr.w), pt(fr.h));
                    if !name.trim().is_empty() {
                        a.push_str(&format!(" name=\"{}\"", esc(name.trim())));
                    }
                    if !fr.title.is_empty() || !fr.alt.is_empty() {
                        a.push_str(&format!(" title=\"{}\"", esc(if fr.title.is_empty() { &fr.alt } else { &fr.title })));
                    }
                    match scroll {
                        1 => a.push_str(" scrolling=\"yes\""),
                        2 => a.push_str(" scrolling=\"no\""),
                        _ => {}
                    }
                    a.push_str(if *border == 2 { " frameborder=\"0\"" } else { " frameborder=\"1\"" });
                    if let Some([mw, mh]) = space {
                        a.push_str(&format!(" marginwidth=\"{}\" marginheight=\"{}\"", mw.max(0.0).round() as i64, mh.max(0.0).round() as i64));
                    }
                    return format!("<iframe{a}></iframe>");
                }
                if let FrameKind::Media { kind, file, src, mime, opts, name, .. } = &fr.kind {
                    let tag = if *kind == crate::ownwrite::media::MediaKind::Video { "video" } else { "audio" };
                    let url = match self.ex.imgs.get(file) {
                        Some(b) if !file.is_empty() => format!("data:{};base64,{}", esc(mime), b64_enc(b)),
                        _ => esc(src),
                    };
                    let mut at = String::new();
                    if opts.controls {
                        at.push_str(" controls");
                    }
                    if opts.autoplay {
                        at.push_str(" autoplay");
                    }
                    if opts.repeat {
                        at.push_str(" loop");
                    }
                    let size = if tag == "video" { format!(" width=\"{}\" height=\"{}\"", (fr.w * 4.0 / 3.0).round(), (fr.h * 4.0 / 3.0).round()) } else { String::new() };
                    return format!("<{tag} src=\"{url}\"{at}{size} title=\"{}\">{}</{tag}>", esc(name), esc(name));
                }
                if let FrameKind::Sheet { sheet } = &fr.kind {
                    let sh = sheet.shown();
                    let mut o = String::from("<table class=\"sheet\" border=\"1\" style=\"border-collapse:collapse\">");
                    for (r, row) in sh.text.iter().enumerate() {
                        o.push_str("<tr>");
                        for (c, t) in row.iter().enumerate() {
                            let tag = if sheet.head_row && r == 0 { "th" } else { "td" };
                            let right = if sh.right[r][c] { " style=\"text-align:right\"" } else { "" };
                            o.push_str(&format!("<{tag}{right}>{}</{tag}>", esc(t)));
                        }
                        o.push_str("</tr>");
                    }
                    o.push_str("</table>");
                    return o;
                }
                match frame_bytes(doc, fr, self.ex.imgs) {
                    Some(b) => {
                        let alt = if fr.alt.is_empty() { &fr.title } else { &fr.alt };
                        let title = if fr.title.is_empty() { String::new() } else { format!(" title=\"{}\"", esc(&fr.title)) };
                        // ImageMap: Bereiche als <map> hinter dem Bild (Koordinaten in Bildschirmpunkten, 1 pt = 4/3 px)
                        let map = match &fr.kind {
                            FrameKind::Image(im) if im.map.iter().any(|a| a.is_valid()) => Some(format!("bildmap{id}")),
                            _ => None,
                        };
                        let usemap = map.as_ref().map(|n| format!(" usemap=\"#{n}\"")).unwrap_or_default();
                        let areas = match (&map, &fr.kind) {
                            (Some(n), FrameKind::Image(im)) => super::super::gfx::html_map(&im.map, n, fr.w * 4.0 / 3.0, fr.h * 4.0 / 3.0),
                            _ => String::new(),
                        };
                        format!("<img src=\"data:{};base64,{}\" alt=\"{}\"{}{} style=\"width:{}pt;height:{}pt\">{areas}", sniff(&b).0, b64_enc(&b), esc(alt), title, usemap, pt(fr.w), pt(fr.h))
                    }
                    None => {
                        let t = frame_text(fr);
                        if t.is_empty() && !matches!(fr.kind, FrameKind::Image(_)) {
                            esc("[Objekt]")
                        } else {
                            esc(&t)
                        }
                    }
                }
            }
            Inline::Bookmark(n) => format!("<a id=\"{}\"></a>", esc(n)),
            Inline::Comment(id) => {
                let Some(c) = doc.comments.iter().find(|c| c.id == *id) else { return String::new() };
                format!("<mark class=\"comment\" data-author=\"{}\" data-time=\"{}\" title=\"{}\"></mark>", esc(&c.author), esc(&c.time), esc(&c.text))
            }
            Inline::Control(c) => match c.kind {
                ControlKind::Check => format!("<input type=\"checkbox\" disabled{}>", if c.value == "1" { " checked" } else { "" }),
                ControlKind::Text | ControlKind::Number | ControlKind::Date => format!("<input type=\"text\" value=\"{}\" readonly>", esc(&c.value)),
                _ => esc(&if c.value.is_empty() { c.label.clone() } else { c.value.clone() }),
            },
            _ => {
                let _ = a;
                String::new()
            }
        }
    }

    fn wrap_fmt(&mut self, s: String, a: &Attr) -> String {
        let mut p = a.p.clone();
        let mut o = s;
        let wrap = |o: &mut String, tag: &str| *o = format!("<{tag}>{o}</{tag}>");
        if p.bold == Some(true) {
            p.bold = None;
            wrap(&mut o, "strong");
        }
        if p.italic == Some(true) {
            p.italic = None;
            wrap(&mut o, "em");
        }
        if p.underline == Some(LineKind::Single) {
            p.underline = None;
            wrap(&mut o, "u");
        }
        if p.strike == Some(Strike::Single) {
            p.strike = None;
            wrap(&mut o, "s");
        }
        match p.pos {
            Some(VPos::Sup) => {
                p.pos = None;
                wrap(&mut o, "sup");
            }
            Some(VPos::Sub) => {
                p.pos = None;
                wrap(&mut o, "sub");
            }
            _ => {}
        }
        let css = char_css(&p);
        let mut at = String::new();
        if !a.cs.is_empty() && self.ex.doc.styles.char_style(&a.cs).is_some() {
            self.used_c.insert(a.cs.clone());
            at.push_str(&format!(" class=\"c-{}\" data-cs=\"{}\"", slug(&a.cs), esc(&a.cs)));
        }
        if !css.is_empty() {
            at.push_str(&format!(" style=\"{css}\""));
        }
        if !at.is_empty() {
            o = format!("<span{at}>{o}</span>");
        }
        o
    }

    fn run_html(&mut self, r: &Run, post: &mut String) -> String {
        let doc = self.ex.doc;
        let a = &r.a;
        let mut s = match &a.inl {
            None => {
                let mut o = String::new();
                for (i, part) in r.t.replace(OBJ, "").split(LINE_BREAK).enumerate() {
                    if i > 0 {
                        o.push_str("<br>");
                    }
                    o.push_str(&esc(part));
                }
                o
            }
            Some(i) => self.inl(i, a, post),
        };
        if s.is_empty() {
            return s;
        }
        if a.inl.is_none() || matches!(a.inl, Some(Inline::Field(_))) {
            s = self.wrap_fmt(s, a);
        }
        if a.cmt > 0 {
            if let Some(c) = doc.comments.iter().find(|c| c.id == a.cmt) {
                s = format!("<mark class=\"comment\" data-author=\"{}\" data-time=\"{}\" title=\"{}\">{s}</mark>", esc(&c.author), esc(&c.time), esc(&c.text));
            }
        }
        for (id, tag) in [(a.ins, "ins"), (a.del, "del")] {
            if id > 0 {
                let rev = doc.revs.iter().find(|r| r.id == id);
                s = format!("<{tag} data-author=\"{}\" datetime=\"{}\">{s}</{tag}>", esc(rev.map(|r| r.author.as_str()).unwrap_or("")), esc(rev.map(|r| r.time.as_str()).unwrap_or("")));
            }
        }
        s
    }

    /// Inhalt eines Absatzes; Rahmen mit Text landen in `post` (hinter dem Absatz).
    fn inline_html(&mut self, p: &Para, post: &mut String) -> String {
        let mut o = String::new();
        let mut i = 0;
        while i < p.runs.len() {
            let link = p.runs[i].a.link.clone();
            if link.is_empty() || p.runs[i].a.inl.is_some() {
                o.push_str(&self.run_html(&p.runs[i], post));
                i += 1;
                continue;
            }
            let mut inner = String::new();
            let mut j = i;
            while j < p.runs.len() && p.runs[j].a.link == link && p.runs[j].a.inl.is_none() {
                inner.push_str(&self.run_html(&p.runs[j], post));
                j += 1;
            }
            let href = if let Some(h) = link.strip_prefix("#|") { format!("#{h}") } else { link.clone() };
            o.push_str(&format!("<a href=\"{}\">{inner}</a>", esc(&href)));
            i = j;
        }
        if o.is_empty() {
            o.push_str("<br>");
        }
        o
    }

    fn para_el(&mut self, p: &Para, tag: &str, expected: &str, out: &mut String) {
        let mut post = String::new();
        let inner = self.inline_html(p, &mut post);
        let at = self.pattrs(p, expected);
        out.push_str(&format!("<{tag}{at}>{inner}</{tag}>\n"));
        out.push_str(&post);
    }

    fn blocks(&mut self, st: &Story, out: &mut String, depth: usize) {
        let doc = self.ex.doc;
        let labels = list_labels(doc, st);
        let mut lists: Vec<(bool, String, String)> = Vec::new();
        let n = st.blocks.len();
        let mut b = 0;
        while b < n {
            let lab = match (&st.blocks[b], &labels[b]) {
                (Block::Para(_), Some(l)) if !l.chapter => Some(l.clone()),
                _ => None,
            };
            if lab.is_none() {
                while !lists.is_empty() {
                    let (o, _, _) = lists.pop().unwrap_or((false, String::new(), String::new()));
                    out.push_str(if o { "</li>\n</ol>\n" } else { "</li>\n</ul>\n" });
                }
            }
            match &st.blocks[b] {
                Block::Table(t) => {
                    self.table(t, None, out, depth);
                    b += 1;
                }
                Block::Para(p) => {
                    let f = doc.styles.para_fmt(p);
                    if let Some(l) = lab {
                        self.list_item(p, &l, &mut lists, out);
                        b += 1;
                        continue;
                    }
                    let style = p.style.as_str();
                    let next_para = |k: usize| matches!(st.blocks.get(k), Some(Block::Para(q)) if q.style == style && doc.styles.para_fmt(q).break_before != Break::Page && labels[k].is_none());
                    if style == "Vorformatierter Text" {
                        let mut lines = Vec::new();
                        let mut k = b;
                        while k < n && (k == b || next_para(k)) {
                            if let Block::Para(q) = &st.blocks[k] {
                                let mut post = String::new();
                                let mut t = self.inline_html(q, &mut post);
                                if t == "<br>" {
                                    t.clear();
                                }
                                lines.push(t);
                            }
                            k += 1;
                        }
                        let at = self.pattrs(p, "Vorformatierter Text");
                        out.push_str(&format!("<pre{at}>{}</pre>\n", lines.join("\n")));
                        b = k;
                        continue;
                    }
                    if style == "Zitat" {
                        out.push_str("<blockquote>\n");
                        let mut k = b;
                        while k < n && (k == b || next_para(k)) {
                            if let Block::Para(q) = &st.blocks[k] {
                                self.para_el(q, "p", "Zitat", out);
                            }
                            k += 1;
                        }
                        out.push_str("</blockquote>\n");
                        b = k;
                        continue;
                    }
                    if style == "Horizontale Linie" {
                        let at = self.pattrs(p, "Horizontale Linie");
                        out.push_str(&format!("<hr{at}>\n"));
                        b += 1;
                        continue;
                    }
                    // Bild mit Beschriftung
                    let only_img = p.runs.iter().filter(|r| !r.is_empty()).count() == 1 && matches!(p.runs.iter().find(|r| !r.is_empty()).and_then(|r| r.a.inl.as_ref()), Some(Inline::Frame(id)) if doc.frames.get(id).is_some_and(|f| matches!(f.kind, FrameKind::Image(_))));
                    if only_img {
                        if let Some(Block::Para(c)) = st.blocks.get(b + 1) {
                            if matches!(c.style.as_str(), "Abbildung" | "Zeichnung" | "Beschriftung") && labels[b + 1].is_none() {
                                let mut post = String::new();
                                let img = self.inline_html(p, &mut post);
                                let css = para_css(&ParaProps { align: Some(f.align), ..ParaProps::default() });
                                let cap = self.inline_html(c, &mut post);
                                let at = self.pattrs(c, "Abbildung");
                                out.push_str(&format!("<figure style=\"{css}\">{img}<figcaption{at}>{cap}</figcaption></figure>\n"));
                                b += 2;
                                continue;
                            }
                        }
                    }
                    if style == "Tabelle" {
                        if let Some(Block::Table(t)) = st.blocks.get(b + 1) {
                            let mut post = String::new();
                            let cap = self.inline_html(p, &mut post);
                            let at = self.pattrs(p, "Tabelle");
                            self.table(t, Some(format!("<caption{at}>{cap}</caption>")), out, depth);
                            b += 2;
                            continue;
                        }
                    }
                    let level = if style == "Titel" { 1 } else { f.outline_level.min(6) };
                    if level > 0 {
                        self.para_el(p, &format!("h{level}"), &format!("Überschrift {level}"), out);
                    } else {
                        self.para_el(p, "p", "Textkörper", out);
                    }
                    b += 1;
                }
            }
        }
        while let Some((o, _, _)) = lists.pop() {
            out.push_str(if o { "</li>\n</ol>\n" } else { "</li>\n</ul>\n" });
        }
    }

    fn list_item(&mut self, p: &Para, l: &ListLab, lists: &mut Vec<(bool, String, String)>, out: &mut String) {
        let (ord, ty) = list_type(&l.kind);
        let eff = (l.level as usize).min(lists.len());
        while lists.len() > eff + 1 {
            let (o, _, _) = lists.pop().unwrap_or((false, String::new(), String::new()));
            out.push_str(if o { "</li>\n</ol>\n" } else { "</li>\n</ul>\n" });
        }
        if lists.len() == eff + 1 {
            if lists[eff].0 == ord && lists[eff].1 == ty && lists[eff].2 == l.list {
                out.push_str("</li>\n");
            } else {
                let (o, _, _) = lists.pop().unwrap_or((false, String::new(), String::new()));
                out.push_str(if o { "</li>\n</ol>\n" } else { "</li>\n</ul>\n" });
            }
        }
        let mut first = false;
        if lists.len() < eff + 1 {
            let start = if ord && l.value != 1 && !l.no_num { format!(" start=\"{}\"", l.value) } else { String::new() };
            let tag = if ord { "ol" } else { "ul" };
            out.push_str(&format!("<{tag} data-list=\"{}\" style=\"list-style-type:{}\"{start}>\n", esc(&l.list), ty.replace('"', "'")));
            lists.push((ord, ty.clone(), l.list.clone()));
            first = true;
        }
        let mut post = String::new();
        let inner = self.inline_html(p, &mut post);
        let mut at = self.pattrs(p, "Liste");
        let mut extra = String::new();
        if l.no_num {
            extra.push_str("list-style-type:none;");
        }
        if p.restart > 0 && !first {
            at.push_str(&format!(" value=\"{}\"", p.restart));
        }
        if !extra.is_empty() {
            if let Some(i) = at.find(" style=\"") {
                at.insert_str(i + 8, &extra);
            } else {
                at.push_str(&format!(" style=\"{extra}\""));
            }
        }
        out.push_str(&format!("<li{at}>{inner}{post}"));
    }

    fn table(&mut self, t: &Table, caption: Option<String>, out: &mut String, depth: usize) {
        let doc = self.ex.doc;
        if t.rows.is_empty() || depth > 6 {
            return;
        }
        let mut css = String::new();
        if t.p.collapse {
            css.push_str("border-collapse:collapse;");
        }
        if t.width() > 0.0 {
            css.push_str(&format!("width:{}pt;", pt(t.width())));
        }
        match t.p.align {
            TableAlign::Center => css.push_str("margin-left:auto;margin-right:auto;"),
            TableAlign::Right => css.push_str("margin-left:auto;"),
            TableAlign::FromLeft | TableAlign::Manual => css.push_str(&format!("margin-left:{}pt;", pt(t.p.margin_l))),
            _ => {}
        }
        if t.p.bg >> 24 != 0 {
            css.push_str(&format!("background-color:{};", hex6(t.p.bg)));
        }
        out.push_str(&format!("<table style=\"{css}\">\n"));
        if let Some(c) = caption {
            out.push_str(&c);
            out.push('\n');
        }
        out.push_str("<colgroup>");
        for w in &t.cols {
            out.push_str(&format!("<col style=\"width:{}pt\">", pt(*w)));
        }
        out.push_str("</colgroup>\n");
        let hdr = (t.p.header_rows as usize).min(t.rows.len());
        for (ri, row) in t.rows.iter().enumerate() {
            if ri == 0 && hdr > 0 {
                out.push_str("<thead>\n");
            }
            if ri == hdr {
                out.push_str("<tbody>\n");
            }
            if row.bg >> 24 != 0 {
                out.push_str(&format!("<tr style=\"background-color:{}\">", hex6(row.bg)));
            } else {
                out.push_str("<tr>");
            }
            for c in row.cells.iter().filter(|c| !c.covered) {
                let is_h = ri < hdr;
                let tag = if is_h { "th" } else { "td" };
                let mut at = String::new();
                if c.cs > 1 {
                    at.push_str(&format!(" colspan=\"{}\"", c.cs));
                }
                if c.rs > 1 {
                    at.push_str(&format!(" rowspan=\"{}\"", c.rs));
                }
                let mut cs = String::new();
                if c.p.bg >> 24 != 0 {
                    cs.push_str(&format!("background-color:{};", hex6(c.p.bg)));
                }
                let bs = [("left", &c.p.l), ("right", &c.p.r), ("top", &c.p.t), ("bottom", &c.p.b)];
                if bs.iter().all(|(_, b)| **b == c.p.l) {
                    cs.push_str(&format!("border:{};", border_css(&c.p.l)));
                } else {
                    for (n, b) in bs {
                        cs.push_str(&format!("border-{n}:{};", border_css(b)));
                    }
                }
                if c.p.pad.iter().any(|v| (*v - 2.8).abs() > 0.01) {
                    cs.push_str(&format!("padding:{}pt {}pt {}pt {}pt;", pt(c.p.pad[2]), pt(c.p.pad[1]), pt(c.p.pad[3]), pt(c.p.pad[0])));
                }
                match c.p.valign {
                    VAlign::Center => cs.push_str("vertical-align:middle;"),
                    VAlign::Bottom => cs.push_str("vertical-align:bottom;"),
                    _ => {}
                }
                let st = doc.story(c.story);
                let default = if is_h { "Tabellenüberschrift" } else { "Tabelleninhalt" };
                let single = match st.blocks.as_slice() {
                    [Block::Para(p)] if p.style == default && p.p.align.is_none() => Some(p),
                    [Block::Para(p)] if p.style == default && p.p.align.is_some() && p.p == (ParaProps { align: p.p.align, ..ParaProps::default() }) => {
                        cs.push_str(&para_css(&p.p));
                        Some(p)
                    }
                    _ => None,
                };
                // Absatz mit Liste o. Ä. nicht auspacken
                let single = single.filter(|p| doc.styles.para_fmt(p).list.is_empty());
                if cs.is_empty() {
                    out.push_str(&format!("<{tag}{at}>"));
                } else {
                    out.push_str(&format!("<{tag}{at} style=\"{cs}\">"));
                }
                match single {
                    Some(p) => {
                        let mut post = String::new();
                        let s = self.inline_html(p, &mut post);
                        out.push_str(if s == "<br>" { "" } else { &s });
                        out.push_str(&post);
                    }
                    None => {
                        out.push('\n');
                        self.blocks(st, out, depth + 1);
                    }
                }
                out.push_str(&format!("</{tag}>"));
            }
            out.push_str("</tr>\n");
            if ri + 1 == hdr {
                out.push_str("</thead>\n");
            }
        }
        if hdr < t.rows.len() {
            out.push_str("</tbody>\n");
        }
        out.push_str("</table>\n");
    }

    fn notes_html(&mut self, out: &mut String) {
        let doc = self.ex.doc;
        for end in [false, true] {
            let ids: Vec<u32> = self.ex.order.iter().copied().filter(|id| doc.notes.get(id).is_some_and(|n| n.end == end)).collect();
            if ids.is_empty() {
                continue;
            }
            let (k, cls) = if end { ("en", "endnotes") } else { ("fn", "footnotes") };
            out.push_str(&format!("<section class=\"{cls}\">\n<ol>\n"));
            for id in ids {
                let Some(n) = doc.notes.get(&id) else { continue };
                let no = self.ex.note_no(id);
                let st = doc.story(n.story);
                let back = format!("<a class=\"back\" href=\"#{k}ref{no}\">↩</a>");
                let one = match st.blocks.as_slice() {
                    [Block::Para(p)] if p.p.is_empty() => Some(p),
                    _ => None,
                };
                match one {
                    Some(p) => {
                        let mut post = String::new();
                        let s = self.inline_html(p, &mut post);
                        let at = self.pattrs(p, "Liste");
                        out.push_str(&format!("<li id=\"{k}{no}\"{at}>{s} {back}</li>\n"));
                    }
                    None => {
                        out.push_str(&format!("<li id=\"{k}{no}\">\n"));
                        self.blocks(st, out, 1);
                        out.push_str(&format!("{back}</li>\n"));
                    }
                }
            }
            out.push_str("</ol>\n</section>\n");
        }
    }
}

fn meta_tag(name: &str, v: &str) -> String {
    if v.is_empty() {
        String::new()
    } else {
        format!("<meta name=\"{name}\" content=\"{}\">\n", esc(v))
    }
}

/// Schreibt das Dokument als eigenständige HTML5-Datei (Bilder als `data:`-URIs, Vorlagen als CSS-Klassen, Fußnoten am Ende,
/// nachverfolgte Änderungen als `<ins>`/`<del>`, Kommentare als `<mark title>`).
pub fn export(doc: &Doc, imgs: &Images, title: &str) -> String {
    let mut h = H { ex: Ex::new(doc, imgs), used_p: BTreeSet::new(), used_c: BTreeSet::new() };
    let ps = doc.styles.page_or_default("Standard").p;
    let mut body = String::new();
    if ps.header.on && ps.header.story != 0 {
        body.push_str("<header class=\"owndraw-header\">\n");
        h.blocks(doc.story(ps.header.story), &mut body, 1);
        body.push_str("</header>\n");
    }
    h.blocks(doc.body(), &mut body, 0);
    h.notes_html(&mut body);
    if ps.footer.on && ps.footer.story != 0 {
        body.push_str("<footer class=\"owndraw-footer\">\n");
        h.blocks(doc.story(ps.footer.story), &mut body, 1);
        body.push_str("</footer>\n");
    }
    let std_char = doc.styles.para_style_char("Standard");
    let mut css = String::new();
    css.push_str(&format!("@page{{size:{}pt {}pt;margin:{}pt {}pt {}pt {}pt}}\n", pt(ps.w), pt(ps.h), pt(ps.mt), pt(ps.mr), pt(ps.mb), pt(ps.ml)));
    css.push_str(&format!("body{{font-family:{};font-size:{}pt;width:{}pt;max-width:100%;margin:{}pt auto {}pt auto}}\n", css_font(&std_char.font), pt(std_char.size), pt(ps.content_w()), pt(ps.mt), pt(ps.mb)));
    css.push_str("@media print{body{margin:0;width:auto}}\n");
    css.push_str("p,h1,h2,h3,h4,h5,h6,blockquote,pre,figure,figcaption,li,td,th,caption{margin:0;padding:0;font-size:inherit;font-weight:inherit;white-space:pre-wrap}\n");
    css.push_str("pre{white-space:pre}\nul,ol{margin:0;padding-left:36pt}\ntable{border-collapse:collapse}\ntd,th{vertical-align:top}\nfigure{margin:0}\nsection.footnotes,section.endnotes{border-top:0.5pt solid #808080;margin-top:14pt;padding-top:4pt}\n");
    let link = doc.styles.char_style_props("Internetverknüpfung");
    let lcss = char_css(&link);
    if !lcss.is_empty() {
        css.push_str(&format!("a{{{lcss}}}\n"));
    }
    for name in &h.used_p {
        let mut cp = doc.styles.para_style_char(name).to_props();
        cp.prune(&std_char);
        let mut pp = doc.styles.para_style_fmt(name).to_props();
        pp.prune(&ParaFmt::default());
        pp.outline_level = None;
        let d = format!("{}{}", char_css(&cp), para_css(&pp));
        if !d.is_empty() {
            css.push_str(&format!(".s-{}{{{d}}}\n", slug(name)));
        }
    }
    for name in &h.used_c {
        let d = char_css(&doc.styles.char_style_props(name));
        if !d.is_empty() {
            css.push_str(&format!(".c-{}{{{d}}}\n", slug(name)));
        }
    }
    let t = if title.is_empty() { doc.meta.title.as_str() } else { title };
    let mut o = String::new();
    o.push_str("<!DOCTYPE html>\n");
    o.push_str(&format!("<html lang=\"{}\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"generator\" content=\"OwnWrite\">\n", esc(if doc.set.lang.is_empty() { "de" } else { &doc.set.lang })));
    o.push_str(&format!("<title>{}</title>\n", esc(t)));
    o.push_str(&meta_tag("author", &doc.meta.author));
    o.push_str(&meta_tag("description", &doc.meta.description));
    o.push_str(&meta_tag("keywords", &doc.meta.keywords));
    o.push_str(&format!("<style>\n{css}</style>\n</head>\n<body>\n{body}</body>\n</html>\n"));
    o
}

// ------------------------------------------------------------------ Import: Zerlegen

enum Tok {
    Text(String),
    Open(String, Vec<(String, String)>),
    Close(String),
}

const ENT_LATIN1: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf", "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro", "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest", "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute", "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute", "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute", "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil", "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde", "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc", "uuml", "yacute", "thorn", "yuml",
];

const ENT_MISC: &[(&str, char)] = &[
    ("amp", '&'), ("lt", '<'), ("gt", '>'), ("quot", '"'), ("apos", '\''), ("euro", '€'), ("hellip", '…'), ("ndash", '–'), ("mdash", '—'), ("lsquo", '‘'), ("rsquo", '’'), ("sbquo", '‚'), ("ldquo", '“'), ("rdquo", '”'), ("bdquo", '„'), ("dagger", '†'), ("Dagger", '‡'), ("bull", '•'), ("permil", '‰'), ("lsaquo", '‹'), ("rsaquo", '›'), ("trade", '™'), ("larr", '←'), ("uarr", '↑'), ("rarr", '→'), ("darr", '↓'), ("harr", '↔'), ("lArr", '⇐'), ("rArr", '⇒'), ("hArr", '⇔'), ("forall", '∀'), ("part", '∂'), ("exist", '∃'), ("empty", '∅'), ("nabla", '∇'), ("isin", '∈'), ("notin", '∉'), ("prod", '∏'), ("sum", '∑'), ("minus", '−'), ("radic", '√'), ("infin", '∞'), ("ang", '∠'), ("and", '∧'), ("or", '∨'), ("cap", '∩'), ("cup", '∪'), ("int", '∫'), ("there4", '∴'), ("sim", '∼'), ("cong", '≅'), ("asymp", '≈'), ("ne", '≠'), ("equiv", '≡'), ("le", '≤'), ("ge", '≥'), ("sub", '⊂'), ("sup", '⊃'), ("sube", '⊆'), ("supe", '⊇'), ("oplus", '⊕'), ("otimes", '⊗'), ("perp", '⊥'), ("sdot", '⋅'), ("ensp", '\u{2002}'), ("emsp", '\u{2003}'), ("thinsp", '\u{2009}'), ("zwnj", '\u{200c}'), ("zwj", '\u{200d}'), ("lrm", '\u{200e}'), ("rlm", '\u{200f}'), ("OElig", 'Œ'), ("oelig", 'œ'), ("Scaron", 'Š'), ("scaron", 'š'),
];

const ENT_GREEK: [&str; 25] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa", "lambda", "mu", "nu", "xi", "omicron", "pi", "rho", "sigmaf", "sigma", "tau", "upsilon", "phi", "chi", "psi", "omega"];

/// Zeichen einer benannten oder numerischen Entität (ohne `&` und `;`).
pub(crate) fn entity(n: &str) -> Option<char> {
    if let Some(h) = n.strip_prefix('#') {
        let v = match h.strip_prefix(['x', 'X']) {
            Some(x) => u32::from_str_radix(x, 16),
            None => h.parse(),
        };
        return v.ok().and_then(|v| if v == 0 { None } else { char::from_u32(v) });
    }
    if let Some(i) = ENT_LATIN1.iter().position(|x| *x == n) {
        return char::from_u32(160 + i as u32);
    }
    if let Some((_, c)) = ENT_MISC.iter().find(|(k, _)| *k == n) {
        return Some(*c);
    }
    let lower = ENT_GREEK.iter().position(|x| *x == n);
    if let Some(i) = lower {
        return char::from_u32(0x3b1 + i as u32);
    }
    let low = n.to_lowercase();
    if n.chars().next().is_some_and(|c| c.is_uppercase()) {
        if let Some(i) = ENT_GREEK.iter().position(|x| *x == low) {
            if i != 17 {
                return char::from_u32(0x391 + i as u32 + u32::from(i > 17));
            }
        }
    }
    None
}

/// Ersetzt Entitäten (benannt und numerisch) durch ihre Zeichen.
pub(crate) fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(p) = rest.find('&') {
        o.push_str(&rest[..p]);
        rest = &rest[p..];
        if let Some(e) = rest[1..].find(';').filter(|e| *e <= 10) {
            if let Some(c) = entity(&rest[1..1 + e]) {
                o.push(c);
                rest = &rest[e + 2..];
                continue;
            }
        }
        o.push('&');
        rest = &rest[1..];
    }
    o.push_str(rest);
    o
}

const VOID: [&str; 15] = ["br", "img", "hr", "meta", "link", "input", "col", "wbr", "area", "base", "embed", "param", "source", "track", "basefont"];

/// Zerlegt den Inhalt eines Tags (ohne `<` und `>`): (Name, schließend, Attribute, selbstschließend).
fn parse_tag_full(inner: &str) -> Option<(String, bool, Vec<(String, String)>, bool)> {
    let closing = inner.starts_with('/');
    let mut t = inner.trim_start_matches('/').trim();
    let selfclose = t.ends_with('/');
    if selfclose {
        t = t[..t.len() - 1].trim_end();
    }
    let b = t.as_bytes();
    let end = b.iter().position(|c| c.is_ascii_whitespace() || *c == b'/').unwrap_or(b.len());
    let name = t[..end].to_ascii_lowercase();
    if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let mut attrs = Vec::new();
    if !closing {
        let mut i = end;
        while i < b.len() {
            while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'/') {
                i += 1;
            }
            let k0 = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'=' && b[i] != b'/' {
                i += 1;
            }
            let key = t[k0..i].to_ascii_lowercase();
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            let mut val = String::new();
            if i < b.len() && b[i] == b'=' {
                i += 1;
                while i < b.len() && b[i].is_ascii_whitespace() {
                    i += 1;
                }
                if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
                    let q = b[i];
                    let v0 = i + 1;
                    i = v0;
                    while i < b.len() && b[i] != q {
                        i += 1;
                    }
                    val = unescape(&t[v0..i]);
                    i = (i + 1).min(b.len());
                } else {
                    let v0 = i;
                    while i < b.len() && !b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    val = unescape(&t[v0..i]);
                }
            }
            if !key.is_empty() {
                attrs.push((key, val));
            }
        }
    }
    Some((name, closing, attrs, selfclose))
}

/// Tag-Inhalt für andere Leser (Markdown): (Name, schließend, Attribute).
pub(crate) fn parse_tag_inner(inner: &str) -> Option<(String, bool, Vec<(String, String)>)> {
    parse_tag_full(inner).map(|(n, c, a, _)| (n, c, a))
}

fn tokenize(s: &str) -> Vec<Tok> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut ts) = (0, 0);
    let text = |out: &mut Vec<Tok>, a: usize, z: usize| {
        if z > a {
            out.push(Tok::Text(unescape(&s[a..z])));
        }
    };
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &s[i..];
        if rest.starts_with("<!--") {
            text(&mut out, ts, i);
            i = rest.find("-->").map(|e| i + e + 3).unwrap_or(b.len());
            ts = i;
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            text(&mut out, ts, i);
            i = rest.find('>').map(|e| i + e + 1).unwrap_or(b.len());
            ts = i;
            continue;
        }
        let nb = b.get(i + 1).copied().unwrap_or(0);
        if !(nb.is_ascii_alphabetic() || nb == b'/') {
            i += 1;
            continue;
        }
        text(&mut out, ts, i);
        let mut j = i + 1;
        let mut q = 0u8;
        while j < b.len() {
            let c = b[j];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                q = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let inner = &s[i + 1..j.min(b.len())];
        i = (j + 1).min(b.len());
        ts = i;
        if let Some((name, closing, attrs, selfclose)) = parse_tag_full(inner) {
            if closing {
                out.push(Tok::Close(name));
            } else {
                let void = VOID.contains(&name.as_str());
                let raw = name == "script" || name == "style";
                out.push(Tok::Open(name.clone(), attrs));
                if selfclose && !void {
                    out.push(Tok::Close(name.clone()));
                }
                if raw && !selfclose {
                    let lower = s[i..].to_ascii_lowercase();
                    let end = lower.find(&format!("</{name}")).map(|e| i + e).unwrap_or(b.len());
                    i = end;
                    ts = i;
                }
            }
        }
    }
    text(&mut out, ts, b.len());
    out
}

fn attr<'a>(a: &'a [(String, String)], k: &str) -> Option<&'a str> {
    a.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
}

// ------------------------------------------------------------------ Import: CSS

#[derive(Clone, Copy, Debug)]
enum Dim {
    Pt(f32),
    Pct(f32),
}

fn split_top(s: &str, sep: char) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    let mut q = '\0';
    for c in s.chars() {
        if q != '\0' {
            if c == q {
                q = '\0';
            }
            cur.push(c);
        } else if c == '"' || c == '\'' {
            q = c;
            cur.push(c);
        } else if c == '(' {
            depth += 1;
            cur.push(c);
        } else if c == ')' {
            depth -= 1;
            cur.push(c);
        } else if c == sep && depth <= 0 {
            v.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    v.push(cur);
    v
}

fn split_ws(s: &str) -> Vec<String> {
    let mut v = Vec::new();
    let mut cur = String::new();
    let mut depth = 0;
    for c in s.chars() {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        }
        if c.is_whitespace() && depth <= 0 {
            if !cur.is_empty() {
                v.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        v.push(cur);
    }
    v
}

fn split_decls(s: &str) -> Vec<(String, String)> {
    split_top(s, ';')
        .into_iter()
        .filter_map(|d| {
            let (k, v) = d.split_once(':')?;
            let v = v.trim();
            let v = v.strip_suffix("!important").unwrap_or(v).trim();
            let k = k.trim().to_ascii_lowercase();
            (!k.is_empty()).then(|| (k, v.to_string()))
        })
        .collect()
}

struct Rule {
    tag: Option<String>,
    classes: Vec<String>,
    id: Option<String>,
    spec: u32,
    decls: Vec<(String, String)>,
}

fn parse_selector(sel: &str) -> Option<(Option<String>, Vec<String>, Option<String>)> {
    let sel = sel.trim();
    if sel.is_empty() || sel.contains(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~' | '[' | ':' | '*' | '(')) {
        return None;
    }
    let mut tag = None;
    let mut classes = Vec::new();
    let mut id = None;
    let mut cur = String::new();
    let mut kind = 't';
    let commit = |kind: char, cur: &mut String, tag: &mut Option<String>, classes: &mut Vec<String>, id: &mut Option<String>| {
        if cur.is_empty() {
            return;
        }
        let s = std::mem::take(cur);
        match kind {
            't' => *tag = Some(s.to_ascii_lowercase()),
            '.' => classes.push(s.replace('\\', "")),
            _ => *id = Some(s),
        }
    };
    for c in sel.chars() {
        if c == '.' || c == '#' {
            commit(kind, &mut cur, &mut tag, &mut classes, &mut id);
            kind = c;
        } else {
            cur.push(c);
        }
    }
    commit(kind, &mut cur, &mut tag, &mut classes, &mut id);
    if tag.is_none() && classes.is_empty() && id.is_none() {
        return None;
    }
    Some((tag, classes, id))
}

fn strip_css_comments(css: &str) -> String {
    let mut o = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(p) = rest.find("/*") {
        o.push_str(&rest[..p]);
        rest = match rest[p + 2..].find("*/") {
            Some(e) => &rest[p + 2 + e + 2..],
            None => "",
        };
    }
    o.push_str(rest);
    o.replace("<!--", " ").replace("-->", " ")
}

fn parse_css(css: &str, rules: &mut Vec<Rule>, page: &mut Vec<(String, String)>) {
    let css = strip_css_comments(css);
    let b = css.as_bytes();
    let mut pos = 0;
    while pos < b.len() {
        let Some(open) = css[pos..].find('{').map(|x| pos + x) else { break };
        let prelude = css[pos..open].trim();
        let mut depth = 1;
        let mut k = open + 1;
        while k < b.len() && depth > 0 {
            match b[k] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            k += 1;
        }
        let body_end = if depth == 0 { k - 1 } else { k };
        let body = &css[open + 1..body_end.max(open + 1)];
        pos = k;
        // Anweisungen vor dem Prelude (z. B. @import ...;) abschneiden
        let prelude = prelude.rsplit(';').next().unwrap_or(prelude).trim();
        if prelude.starts_with('@') {
            if prelude.starts_with("@page") {
                // benannte Abschnittsseiten (`@page ow-sec2`, aus .doc-Abschnitten): Schlüssel „name|eigenschaft“
                match prelude["@page".len()..].trim().strip_prefix("ow-sec") {
                    Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => page.extend(split_decls(body).into_iter().map(|(k, v)| (format!("ow-sec{n}|{k}"), v))),
                    _ => page.extend(split_decls(body)),
                }
            }
            continue;
        }
        let decls = split_decls(body);
        if decls.is_empty() {
            continue;
        }
        for sel in prelude.split(',') {
            if let Some((tag, classes, id)) = parse_selector(sel) {
                let spec = if id.is_some() { 100 } else { 0 } + classes.len() as u32 * 10 + u32::from(tag.is_some());
                rules.push(Rule { tag, classes, id, spec, decls: decls.clone() });
            }
        }
    }
}

/// Alle `<style>`-Inhalte des Dokuments hintereinander.
fn extract_styles(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut o = String::new();
    let mut pos = 0;
    while let Some(a) = lower[pos..].find("<style") {
        let a = pos + a;
        let Some(gt) = lower[a..].find('>').map(|x| a + x + 1) else { break };
        let end = lower[gt..].find("</style").map(|x| gt + x).unwrap_or(html.len());
        o.push_str(&html[gt..end]);
        o.push('\n');
        pos = end.max(gt);
    }
    o
}

fn named_color(s: &str) -> Option<u32> {
    let rgb = |r: u32, g: u32, b: u32| Some(0xFF00_0000 | (r << 16) | (g << 8) | b);
    match s {
        "black" => rgb(0, 0, 0),
        "white" => rgb(255, 255, 255),
        "red" => rgb(255, 0, 0),
        "green" => rgb(0, 128, 0),
        "lime" => rgb(0, 255, 0),
        "blue" => rgb(0, 0, 255),
        "yellow" => rgb(255, 255, 0),
        "gray" | "grey" => rgb(128, 128, 128),
        "silver" => rgb(192, 192, 192),
        "orange" => rgb(255, 165, 0),
        "purple" => rgb(128, 0, 128),
        "fuchsia" | "magenta" => rgb(255, 0, 255),
        "aqua" | "cyan" => rgb(0, 255, 255),
        "maroon" => rgb(128, 0, 0),
        "olive" => rgb(128, 128, 0),
        "teal" => rgb(0, 128, 128),
        "navy" => rgb(0, 0, 128),
        "brown" => rgb(165, 42, 42),
        "pink" => rgb(255, 192, 203),
        "gold" => rgb(255, 215, 0),
        "darkgray" | "darkgrey" => rgb(169, 169, 169),
        "lightgray" | "lightgrey" => rgb(211, 211, 211),
        "darkblue" => rgb(0, 0, 139),
        "darkgreen" => rgb(0, 100, 0),
        "darkred" => rgb(139, 0, 0),
        "lightblue" => rgb(173, 216, 230),
        "lightgreen" => rgb(144, 238, 144),
        "lightyellow" => rgb(255, 255, 224),
        "crimson" => rgb(220, 20, 60),
        "indigo" => rgb(75, 0, 130),
        "violet" => rgb(238, 130, 238),
        "coral" => rgb(255, 127, 80),
        "salmon" => rgb(250, 128, 114),
        "turquoise" => rgb(64, 224, 208),
        "tan" => rgb(210, 180, 140),
        "beige" => rgb(245, 245, 220),
        "ivory" => rgb(255, 255, 240),
        "khaki" => rgb(240, 230, 140),
        "lavender" => rgb(230, 230, 250),
        "skyblue" => rgb(135, 206, 235),
        "steelblue" => rgb(70, 130, 180),
        "royalblue" => rgb(65, 105, 225),
        "tomato" => rgb(255, 99, 71),
        "orangered" => rgb(255, 69, 0),
        "chocolate" => rgb(210, 105, 30),
        "dimgray" | "dimgrey" => rgb(105, 105, 105),
        "whitesmoke" => rgb(245, 245, 245),
        "gainsboro" => rgb(220, 220, 220),
        _ => None,
    }
}

/// `#rgb`, `#rrggbb`, `rgb()`/`rgba()` (auch mit Leerzeichen-Syntax) oder Farbname → ARGB; durchsichtig → `None`.
fn parse_color(s: &str) -> Option<u32> {
    let s = s.trim().to_ascii_lowercase();
    let rgb = |r: u32, g: u32, b: u32| Some(0xFF00_0000 | (r << 16) | (g << 8) | b);
    if let Some(h) = s.strip_prefix('#') {
        return match h.len() {
            3 | 4 => {
                let v = u32::from_str_radix(&h[..3], 16).ok()?;
                rgb(((v >> 8) & 15) * 17, ((v >> 4) & 15) * 17, (v & 15) * 17)
            }
            6 | 8 => {
                let v = u32::from_str_radix(&h[..6], 16).ok()?;
                if h.len() == 8 && u32::from_str_radix(&h[6..], 16).ok()? == 0 {
                    return None;
                }
                Some(0xFF00_0000 | v)
            }
            _ => None,
        };
    }
    if let Some(r) = s.strip_prefix("rgba(").or_else(|| s.strip_prefix("rgb(")) {
        let r = r.trim_end_matches(')').replace(['/', ','], " ");
        let parts: Vec<&str> = r.split_whitespace().collect();
        if parts.len() < 3 {
            return None;
        }
        let ch = |x: &str| -> Option<u32> {
            if let Some(p) = x.strip_suffix('%') {
                p.parse::<f32>().ok().map(|v| (v * 2.55).clamp(0.0, 255.0) as u32)
            } else {
                x.parse::<f32>().ok().map(|v| v.clamp(0.0, 255.0) as u32)
            }
        };
        if let Some(a) = parts.get(3) {
            let av = if let Some(p) = a.strip_suffix('%') { p.parse::<f32>().ok()? / 100.0 } else { a.parse::<f32>().ok()? };
            if av <= 0.0 {
                return None;
            }
        }
        return rgb(ch(parts[0])?, ch(parts[1])?, ch(parts[2])?);
    }
    named_color(&s)
}

/// Länge in pt (cm, mm, in, pt, pc, px, em, rem); Prozent und Unbekanntes → `None`. Zahl ohne Einheit gilt als px,
/// wenn `bare_px`, sonst als pt.
fn parse_len(s: &str, em: f32, bare_px: bool) -> Option<f32> {
    let s = s.trim();
    let i = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(s.len());
    let v: f32 = s[..i].parse().ok()?;
    let k = match s[i..].trim().to_ascii_lowercase().as_str() {
        "cm" => CM,
        "mm" => CM / 10.0,
        "q" => CM / 40.0,
        "in" => 72.0,
        "pc" => 12.0,
        "px" => 0.75,
        "pt" => 1.0,
        "em" => em,
        "rem" => 12.0,
        "ex" => em / 2.0,
        "" => {
            if bare_px {
                0.75
            } else {
                1.0
            }
        }
        _ => return None,
    };
    let r = v * k;
    r.is_finite().then_some(r)
}

fn parse_dim(s: &str, bare_px: bool) -> Option<Dim> {
    let s = s.trim();
    if let Some(p) = s.strip_suffix('%') {
        return p.trim().parse::<f32>().ok().filter(|v| *v >= 0.0).map(Dim::Pct);
    }
    parse_len(s, 12.0, bare_px).filter(|v| *v >= 0.0).map(Dim::Pt)
}

fn parse_size(v: &str, psize: f32) -> Option<f32> {
    let l = v.trim().to_ascii_lowercase();
    let r = match l.as_str() {
        "xx-small" => 7.0,
        "x-small" => 7.5,
        "small" => 10.0,
        "medium" => 12.0,
        "large" => 13.5,
        "x-large" => 18.0,
        "xx-large" => 24.0,
        "smaller" => psize * 0.83,
        "larger" => psize * 1.2,
        _ => {
            if let Some(p) = l.strip_suffix('%') {
                psize * p.trim().parse::<f32>().ok()? / 100.0
            } else {
                parse_len(&l, psize, false)?
            }
        }
    };
    (1.0..=400.0).contains(&r).then_some(r)
}

fn parse_family(v: &str) -> Option<String> {
    let first = split_top(v, ',').into_iter().next()?;
    let f = first.trim().trim_matches(|c| c == '\'' || c == '"').trim().to_string();
    let l = f.to_ascii_lowercase();
    match l.as_str() {
        "" | "inherit" | "initial" | "unset" => None,
        "serif" => Some(Family::Serif.name().into()),
        "sans-serif" | "system-ui" | "ui-sans-serif" => Some(Family::Sans.name().into()),
        "monospace" | "ui-monospace" => Some(Family::Mono.name().into()),
        "cursive" | "fantasy" => None,
        _ => Some(canon_font(&f)),
    }
}

fn parse_border(v: &str) -> Option<Border> {
    let mut w = None;
    let mut style = None;
    let mut color = None;
    for t in split_ws(v) {
        let l = t.to_ascii_lowercase();
        match l.as_str() {
            "none" | "hidden" => style = Some(None),
            "solid" | "inset" | "outset" | "groove" | "ridge" => style = Some(Some(BorderStyle::Solid)),
            "dotted" => style = Some(Some(BorderStyle::Dotted)),
            "dashed" => style = Some(Some(BorderStyle::Dashed)),
            "double" => style = Some(Some(BorderStyle::Double)),
            "thin" => w = Some(0.75),
            "medium" => w = Some(1.5),
            "thick" => w = Some(3.0),
            _ => {
                if let Some(c) = parse_color(&l) {
                    color = Some(c);
                } else if let Some(x) = parse_len(&l, 12.0, true) {
                    w = Some(x);
                } else if l == "transparent" {
                    color = Some(0);
                }
            }
        }
    }
    match style {
        Some(None) => Some(Border::NONE),
        Some(Some(st)) => Some(Border { w: w.unwrap_or(0.75).max(0.25), style: st, color: color.unwrap_or(0xFF000000) }),
        None => {
            if w.is_some() || color.is_some() {
                Some(Border { w: w.unwrap_or(0.75), style: BorderStyle::Solid, color: color.unwrap_or(0xFF000000) })
            } else {
                None
            }
        }
    }
}

/// Werte eines Kurzschreibwerts mit 1–4 Angaben als [oben, rechts, unten, links].
fn box4<T: Copy>(v: &[T]) -> Option<[T; 4]> {
    match v.len() {
        1 => Some([v[0]; 4]),
        2 => Some([v[0], v[1], v[0], v[1]]),
        3 => Some([v[0], v[1], v[2], v[1]]),
        4 => Some([v[0], v[1], v[2], v[3]]),
        _ => None,
    }
}

// ------------------------------------------------------------------ Import: Zustand

/// Vererbte Eigenschaften.
#[derive(Clone, Default)]
struct Inh {
    c: CharProps,
    cs: String,
    link: String,
    ins: u32,
    del: u32,
    cmt: u32,
    pre: bool,
    pre_elem: bool,
    align: Option<Align>,
    lh: Option<LineSpacing>,
}

#[derive(Clone, Default)]
struct LInfo {
    ordered: bool,
    name: String,
    start: u32,
    first: bool,
}

#[derive(Clone, Default)]
struct Item {
    level: u8,
    name: String,
    restart: u32,
    no_num: bool,
    used: bool,
    mso: bool,
}

#[derive(Clone, Default)]
struct Elem {
    name: String,
    inh: Inh,
    pstyle: Option<String>,
    pp: ParaProps,
    ind: f32,
    ind_r: f32,
    list: Option<LInfo>,
    list_type: Option<String>,
    item: Option<Item>,
    ctx: bool,
    skip: bool,
    cap_skip: bool,
    bg: u32,
    width: Option<Dim>,
    height: Option<Dim>,
    borders: [Option<Border>; 4],
    pad: [Option<f32>; 4],
    valign: Option<VAlign>,
    pushed0: usize,
    comment: u32,
    center_auto: [bool; 2],
}

#[derive(PartialEq)]
enum CK {
    Body,
    Cell,
    Note,
    Header,
    Footer,
}

struct Pend {
    style: String,
    pp: ParaProps,
    level: u8,
    list: Option<String>,
    restart: u32,
    no_num: bool,
    force: bool,
    br: bool,
}

struct Ctx {
    blocks: Vec<Block>,
    runs: Vec<Run>,
    pend: Option<Pend>,
    base: usize,
    kind: CK,
    story: u32,
}

impl Ctx {
    fn new(kind: CK, base: usize, story: u32) -> Ctx {
        Ctx { blocks: Vec::new(), runs: Vec::new(), pend: None, base, kind, story }
    }
}

struct CellB {
    blocks: Vec<Block>,
    cs: usize,
    rs: usize,
    bg: u32,
    borders: [Option<Border>; 4],
    pad: [Option<f32>; 4],
    valign: Option<VAlign>,
    width: Option<Dim>,
    th: bool,
}

struct RowB {
    cells: Vec<CellB>,
    bg: u32,
    header: bool,
}

struct TableB {
    rows: Vec<RowB>,
    cur_row: Option<RowB>,
    cur_cell: Option<CellB>,
    cols: Vec<Option<Dim>>,
    in_thead: bool,
    width: Option<Dim>,
    border: Option<Border>,
    bg: u32,
    align: TableAlign,
    margin_l: f32,
    pad: Option<f32>,
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

fn is_block(n: &str) -> bool {
    matches!(
        n,
        "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "pre" | "ul" | "ol" | "li" | "table" | "section" | "article" | "header" | "footer" | "main" | "nav" | "aside" | "form" | "fieldset" | "address" | "dl" | "dt" | "dd" | "center" | "figure" | "figcaption" | "caption" | "details" | "summary" | "hgroup" | "body" | "legend" | "menu" | "dir"
    )
}

fn note_kind(key: &str) -> Option<bool> {
    for (p, end) in [("ftn", false), ("fn", false), ("etn", true), ("edn", true), ("en", true)] {
        if let Some(r) = key.strip_prefix(p) {
            if !r.is_empty() && r.chars().all(|c| c.is_ascii_digit()) {
                return Some(end);
            }
        }
    }
    None
}

fn is_backref(key: &str) -> bool {
    ["fnref", "ftnref", "enref", "etnref", "ednref"].iter().any(|p| key.strip_prefix(p).is_some_and(|r| !r.is_empty() && r.chars().all(|c| c.is_ascii_digit())))
}

fn norm_key(s: &str) -> String {
    s.trim().trim_start_matches('#').trim_start_matches('_').to_string()
}

fn list_name(ordered: bool, ty: Option<&str>, data: Option<&str>, doc: &Doc) -> String {
    if let Some(d) = data {
        if doc.styles.list_style(d).is_some() {
            return d.to_string();
        }
    }
    let raw = ty.unwrap_or("").trim();
    let t = if raw.chars().count() > 1 { raw.to_lowercase() } else { raw.to_string() };
    if t == "none" {
        return String::new();
    }
    if ordered {
        match t.as_str() {
            "a" | "lower-alpha" | "lower-latin" => "Nummerierung abc",
            "A" | "upper-alpha" | "upper-latin" => "Nummerierung ABC",
            "i" | "lower-roman" => "Nummerierung ivx",
            "I" | "upper-roman" => "Nummerierung IVX",
            _ => LIST_NUMBER,
        }
        .to_string()
    } else {
        match t.as_str() {
            "square" => "Aufzählung ▪".to_string(),
            s if s.starts_with('"') || s.starts_with('\'') => match s.chars().nth(1) {
                Some('–') | Some('-') => "Aufzählung –".to_string(),
                Some('→') => "Aufzählung →".to_string(),
                Some('▪') => "Aufzählung ▪".to_string(),
                _ => LIST_BULLET.to_string(),
            },
            _ => LIST_BULLET.to_string(),
        }
    }
}

fn apply_decl(e: &mut Elem, k: &str, v: &str, psize: f32) {
    let lv = v.trim().to_ascii_lowercase();
    if matches!(lv.as_str(), "inherit" | "initial" | "unset" | "revert" | "") {
        return;
    }
    let name = e.name.as_str();
    let is_cell = matches!(name, "td" | "th");
    let is_table = name == "table";
    let is_row = name == "tr";
    let in_list = matches!(name, "ul" | "ol" | "li");
    let blockish = is_block(name) && !in_list && !is_table;
    match k {
        "font-family" => {
            if let Some(f) = parse_family(v) {
                e.inh.c.font = Some(f);
            }
        }
        "font-size" => {
            if let Some(s) = parse_size(v, psize) {
                e.inh.c.size = Some(s);
            }
        }
        "font-weight" => {
            e.inh.c.bold = match lv.as_str() {
                "bold" | "bolder" => Some(true),
                "normal" | "lighter" => Some(false),
                n => n.parse::<u32>().ok().map(|n| n >= 600),
            }
            .or(e.inh.c.bold)
        }
        "font-style" => {
            e.inh.c.italic = match lv.as_str() {
                "italic" | "oblique" => Some(true),
                "normal" => Some(false),
                _ => e.inh.c.italic,
            }
        }
        "font" => {
            let toks = split_ws(v);
            let mut fam_from = toks.len();
            for (i, t) in toks.iter().enumerate() {
                let tl = t.to_ascii_lowercase();
                let (sz, lh) = match tl.split_once('/') {
                    Some((a, b)) => (a.to_string(), Some(b.to_string())),
                    None => (tl.clone(), None),
                };
                if i > 0 || toks.len() > 1 {
                    if let Some(s) = parse_size(&sz, psize).filter(|_| sz.chars().next().is_some_and(|c| c.is_ascii_digit()) || sz.contains('-') || matches!(sz.as_str(), "small" | "medium" | "large" | "smaller" | "larger")) {
                        e.inh.c.size = Some(s);
                        if let Some(l) = lh {
                            apply_decl(e, "line-height", &l, psize);
                        }
                        fam_from = i + 1;
                        break;
                    }
                }
                match tl.as_str() {
                    "italic" | "oblique" => e.inh.c.italic = Some(true),
                    "bold" | "bolder" => e.inh.c.bold = Some(true),
                    "normal" | "small-caps" => {}
                    n => {
                        if let Ok(w) = n.parse::<u32>() {
                            e.inh.c.bold = Some(w >= 600);
                        }
                    }
                }
            }
            if fam_from < toks.len() {
                if let Some(f) = parse_family(&toks[fam_from..].join(" ")) {
                    e.inh.c.font = Some(f);
                }
            }
        }
        "text-decoration" | "text-decoration-line" => {
            if lv.contains("none") {
                e.inh.c.underline = Some(LineKind::None);
                e.inh.c.strike = Some(Strike::None);
            } else {
                if lv.contains("underline") {
                    e.inh.c.underline = Some(LineKind::Single);
                }
                if lv.contains("line-through") {
                    e.inh.c.strike = Some(Strike::Single);
                }
                if lv.contains("overline") {
                    e.inh.c.overline = Some(LineKind::Single);
                }
                if e.inh.c.underline == Some(LineKind::Single) {
                    for (w, kd) in [("double", LineKind::Double), ("dotted", LineKind::Dotted), ("dashed", LineKind::Dash), ("wavy", LineKind::Wave)] {
                        if lv.contains(w) {
                            e.inh.c.underline = Some(kd);
                        }
                    }
                }
            }
        }
        "text-decoration-style" => {
            if e.inh.c.underline.is_some_and(|u| u != LineKind::None) {
                e.inh.c.underline = Some(match lv.as_str() {
                    "double" => LineKind::Double,
                    "dotted" => LineKind::Dotted,
                    "dashed" => LineKind::Dash,
                    "wavy" => LineKind::Wave,
                    _ => LineKind::Single,
                });
            }
        }
        "text-decoration-color" => {
            if let Some(c) = parse_color(&lv) {
                e.inh.c.underline_color = Some(c);
            }
        }
        "color" => {
            if let Some(c) = parse_color(&lv) {
                e.inh.c.color = Some(c);
            }
        }
        "background-color" | "background" => {
            let c = split_ws(&lv).iter().find_map(|t| parse_color(t));
            if let Some(c) = c {
                if is_cell || is_table || is_row {
                    e.bg = c;
                } else if blockish {
                    e.pp.bg = Some(c);
                } else if name != "body" && name != "html" {
                    e.inh.c.highlight = Some(c);
                }
            }
        }
        "text-align" => {
            e.inh.align = match lv.as_str() {
                "left" | "start" => Some(Align::Left),
                "right" | "end" => Some(Align::Right),
                "center" | "-webkit-center" | "-moz-center" => Some(Align::Center),
                "justify" => Some(Align::Justify),
                _ => e.inh.align,
            }
        }
        "margin" | "margin-left" | "margin-right" | "margin-top" | "margin-bottom" => {
            let parse = |x: &str| -> Option<f32> { if x == "auto" { None } else { parse_len(x, psize, false).map(|v| v.clamp(-500.0, 3000.0)) } };
            let sides: [Option<f32>; 4] = if k == "margin" {
                let t = split_ws(&lv);
                let vals: Vec<Option<f32>> = t.iter().map(|x| parse(x)).collect();
                let autos: Vec<bool> = t.iter().map(|x| x == "auto").collect();
                match box4(&vals) {
                    Some(b) => {
                        if let Some(a) = box4(&autos) {
                            e.center_auto = [a[3], a[1]];
                        }
                        b
                    }
                    None => return,
                }
            } else {
                let mut s = [None; 4];
                let idx = match k {
                    "margin-top" => 0,
                    "margin-right" => 1,
                    "margin-bottom" => 2,
                    _ => 3,
                };
                s[idx] = parse(&lv);
                if lv == "auto" {
                    if idx == 3 {
                        e.center_auto[0] = true;
                    } else if idx == 1 {
                        e.center_auto[1] = true;
                    }
                }
                s
            };
            if blockish {
                if let Some(v) = sides[0] {
                    e.pp.space_before = Some(v.max(0.0));
                }
                if let Some(v) = sides[2] {
                    e.pp.space_after = Some(v.max(0.0));
                }
                if let Some(v) = sides[3] {
                    e.ind = v;
                }
                if let Some(v) = sides[1] {
                    e.ind_r = v;
                }
            } else if is_table {
                if let Some(v) = sides[3] {
                    e.pad[0] = Some(v);
                }
            }
        }
        "padding" | "padding-left" | "padding-right" | "padding-top" | "padding-bottom" => {
            if is_cell || is_table {
                let vals: Vec<Option<f32>> = if k == "padding" { split_ws(&lv).iter().map(|x| parse_len(x, psize, false)).collect() } else { vec![parse_len(&lv, psize, false)] };
                if k == "padding" {
                    if let Some(b) = box4(&vals) {
                        // [oben, rechts, unten, links] → [links, rechts, oben, unten]
                        e.pad = [b[3], b[1], b[0], b[2]];
                    }
                } else if let Some(v) = vals[0] {
                    let idx = match k {
                        "padding-left" => 0,
                        "padding-right" => 1,
                        "padding-top" => 2,
                        _ => 3,
                    };
                    e.pad[idx] = Some(v);
                }
            }
        }
        "text-indent" => {
            if blockish {
                if let Some(v) = parse_len(&lv, psize, false) {
                    e.pp.indent_first = Some(v.clamp(-500.0, 1000.0));
                }
            }
        }
        "tab-stops" => {
            // Tabulatoren wie in Word-HTML: `tab-stops: 36pt right dotted 300pt center 150pt`
            if blockish {
                let mut tabs: Vec<Tab> = Vec::new();
                let (mut kind, mut fill) = (TabKind::Left, None);
                for t in split_ws(&lv) {
                    match t.as_str() {
                        "left" => kind = TabKind::Left,
                        "right" => kind = TabKind::Right,
                        "center" => kind = TabKind::Center,
                        "decimal" => kind = TabKind::Decimal,
                        "dotted" => fill = Some('.'),
                        "dashed" => fill = Some('-'),
                        "lined" | "heavy" => fill = Some('_'),
                        t => {
                            if let Some(p) = parse_len(t, psize, false).filter(|p| *p >= 0.0) {
                                tabs.push(Tab { pos: p.min(5000.0), kind, fill, dec: None });
                            }
                            (kind, fill) = (TabKind::Left, None);
                        }
                    }
                }
                tabs.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                tabs.truncate(64);
                if !tabs.is_empty() {
                    e.pp.tabs = Some(tabs);
                }
            }
        }
        "line-height" => {
            e.inh.lh = if let Ok(n) = lv.parse::<f32>() {
                Some(LineSpacing::Prop(n.clamp(0.5, 10.0)))
            } else if let Some(p) = lv.strip_suffix('%') {
                p.trim().parse::<f32>().ok().map(|p| LineSpacing::Prop((p / 100.0).clamp(0.5, 10.0)))
            } else if lv == "normal" {
                None
            } else {
                parse_len(&lv, psize, false).map(|v| LineSpacing::Fixed(v.clamp(1.0, 500.0)))
            }
            .or(e.inh.lh)
        }
        "vertical-align" => {
            if is_cell {
                e.valign = match lv.as_str() {
                    "middle" | "center" => Some(VAlign::Center),
                    "bottom" => Some(VAlign::Bottom),
                    "top" => Some(VAlign::Top),
                    _ => e.valign,
                };
            } else {
                e.inh.c.pos = match lv.as_str() {
                    "super" => Some(VPos::Sup),
                    "sub" => Some(VPos::Sub),
                    "baseline" => Some(VPos::Base),
                    _ => e.inh.c.pos,
                };
            }
        }
        "white-space" => match lv.as_str() {
            "pre" | "pre-wrap" | "break-spaces" | "pre-line" => e.inh.pre = true,
            "normal" | "nowrap" => e.inh.pre = false,
            _ => {}
        },
        "text-transform" => {
            e.inh.c.caps = match lv.as_str() {
                "uppercase" => Some(Caps::Upper),
                "lowercase" => Some(Caps::Lower),
                "capitalize" => Some(Caps::Title),
                "none" => Some(Caps::None),
                _ => e.inh.c.caps,
            }
        }
        "font-variant" | "font-variant-caps" => {
            if lv.contains("small-caps") {
                e.inh.c.caps = Some(Caps::Small);
            } else if lv == "normal" && e.inh.c.caps == Some(Caps::Small) {
                e.inh.c.caps = Some(Caps::None);
            }
        }
        "letter-spacing" => {
            if lv == "normal" {
                e.inh.c.spacing = Some(0.0);
            } else if let Some(v) = parse_len(&lv, psize, false) {
                e.inh.c.spacing = Some(v.clamp(-20.0, 50.0));
            }
        }
        "display" => {
            if lv == "none" {
                e.inh.c.hidden = Some(true);
            }
        }
        "width" => e.width = parse_dim(&lv, false),
        "height" => e.height = parse_dim(&lv, false),
        "page-break-before" | "break-before" => match lv.as_str() {
            "always" | "page" | "left" | "right" | "recto" | "verso" => e.pp.break_before = Some(Break::Page),
            "column" => e.pp.break_before = Some(Break::Column),
            _ => {}
        },
        "page-break-after" | "break-after" => match lv.as_str() {
            "always" | "page" | "left" | "right" => e.pp.break_after = Some(Break::Page),
            "column" => e.pp.break_after = Some(Break::Column),
            _ => {}
        },
        "page-break-inside" | "break-inside" => {
            if lv == "avoid" && blockish {
                e.pp.keep_together = Some(true);
            }
        }
        "border" | "border-left" | "border-right" | "border-top" | "border-bottom" | "border-width" | "border-style" | "border-color" => {
            let sides: Vec<usize> = match k {
                "border-top" => vec![2],
                "border-bottom" => vec![3],
                "border-left" => vec![0],
                "border-right" => vec![1],
                _ => vec![0, 1, 2, 3],
            };
            let first = split_ws(&lv).into_iter().next().unwrap_or_default();
            let cur = |e: &Elem, s: usize| -> Option<Border> { if is_cell || is_table { e.borders[s] } else { e.pp.borders.map(|b| [b.l, b.r, b.t, b.b][s]) } };
            let mut nb: Vec<(usize, Border)> = Vec::new();
            for s in sides {
                let b = match k {
                    "border-width" => parse_len(&first, psize, true).map(|w| Border { w, ..cur(e, s).unwrap_or(Border::solid(0.75, 0xFF000000)) }),
                    "border-style" => {
                        let base = cur(e, s).unwrap_or(Border::solid(0.75, 0xFF000000));
                        parse_border(&first).map(|x| if x.w == 0.0 { Border::NONE } else { Border { w: base.w, style: x.style, color: base.color } })
                    }
                    "border-color" => parse_color(&first).map(|c| Border { color: c, ..cur(e, s).unwrap_or(Border::solid(0.75, 0xFF000000)) }),
                    _ => parse_border(&lv),
                };
                if let Some(b) = b {
                    nb.push((s, b));
                }
            }
            if is_cell || is_table {
                for (s, b) in nb {
                    e.borders[s] = Some(b);
                }
            } else if blockish && !matches!(name, "body") {
                let mut bs = e.pp.borders.unwrap_or_default();
                for (s, b) in nb {
                    match s {
                        0 => bs.l = b,
                        1 => bs.r = b,
                        2 => bs.t = b,
                        _ => bs.b = b,
                    }
                }
                if bs.pad == [0.0; 4] && bs.any() {
                    bs.pad = [2.0; 4];
                }
                e.pp.borders = Some(bs);
            }
        }
        _ => {}
    }
}

struct Imp {
    b: Build,
    rules: Vec<Rule>,
    full: bool,
    stack: Vec<Elem>,
    ctxs: Vec<Ctx>,
    tables: Vec<TableB>,
    skip: usize,
    cap_skip: usize,
    skip_buf: String,
    in_head: bool,
    capture_title: bool,
    title_buf: String,
    pushed: usize,
    note_keys: HashMap<String, u32>,
    page_decls: Vec<(String, String)>,
    header: Option<u32>,
    footer: Option<u32>,
    /// Name der Abschnittsseite (`data-page`) der gerade gelesenen Kopf-/Fußzeile und die fertigen Zuordnungen (Name, Kopfzeile?, Geschichte).
    hf_name: Option<String>,
    sec_hf: Vec<(String, bool, u32)>,
    just_pre: bool,
    meta: Vec<(String, String)>,
}

impl Imp {
    fn new(full: bool) -> Imp {
        Imp { b: Build::new(), rules: Vec::new(), full, stack: Vec::new(), ctxs: vec![Ctx::new(CK::Body, 0, BODY)], tables: Vec::new(), skip: 0, cap_skip: 0, skip_buf: String::new(), in_head: false, capture_title: false, title_buf: String::new(), pushed: 0, note_keys: HashMap::new(), page_decls: Vec::new(), header: None, footer: None, hf_name: None, sec_hf: Vec::new(), just_pre: false, meta: Vec::new() }
    }

    fn attr_now(&self) -> Attr {
        match self.stack.last() {
            Some(e) => Attr { p: e.inh.c.clone(), cs: e.inh.cs.clone(), link: e.inh.link.clone(), cmt: e.inh.cmt, ins: e.inh.ins, del: e.inh.del, ..Attr::default() },
            None => Attr::default(),
        }
    }

    fn compute_pend(&mut self) -> Pend {
        let base = self.ctxs.last().map(|c| c.base).unwrap_or(0);
        let mut style: Option<String> = None;
        let mut pp = ParaProps::default();
        let (mut ind, mut ind_r) = (0.0f32, 0.0f32);
        let mut item_idx = None;
        for (i, e) in self.stack.iter().enumerate().skip(base) {
            if let Some(s) = &e.pstyle {
                style = Some(s.clone());
            }
            pp.apply(&e.pp);
            ind += e.ind;
            ind_r += e.ind_r;
            if e.item.is_some() {
                item_idx = Some(i);
            }
        }
        if let Some(top) = self.stack.last() {
            if let Some(a) = top.inh.align {
                pp.align = Some(a);
            }
            if let Some(l) = top.inh.lh {
                pp.line_spacing = Some(l);
            }
        }
        if ind != 0.0 {
            pp.indent_left = Some(ind);
        }
        if ind_r != 0.0 {
            pp.indent_right = Some(ind_r);
        }
        let (mut level, mut list, mut restart, mut no_num) = (0, None, 0, false);
        if let Some(i) = item_idx {
            if let Some(it) = self.stack[i].item.as_mut() {
                level = it.level;
                if !it.name.is_empty() {
                    list = Some(it.name.clone());
                }
                if it.used {
                    no_num = true;
                } else {
                    it.used = true;
                    restart = it.restart;
                    no_num = it.no_num;
                }
            }
        }
        let style = style.filter(|s| self.b.doc.styles.para_style(s).is_some()).unwrap_or_else(|| "Textkörper".to_string());
        Pend { style, pp, level, list, restart, no_num, force: false, br: false }
    }

    fn ensure_para(&mut self) {
        if self.ctxs.last().is_none_or(|c| c.pend.is_some()) {
            return;
        }
        let p = self.compute_pend();
        if let Some(c) = self.ctxs.last_mut() {
            c.pend = Some(p);
        }
    }

    fn last_is_space(&self) -> bool {
        match self.ctxs.last().and_then(|c| c.runs.last()) {
            None => true,
            Some(r) => r.a.inl.is_none() && (r.t.ends_with(' ') || r.t.ends_with(LINE_BREAK)),
        }
    }

    fn push_text(&mut self, t: &str) {
        if t.is_empty() {
            return;
        }
        self.ensure_para();
        let a = self.attr_now();
        self.pushed += 1;
        if let Some(c) = self.ctxs.last_mut() {
            match c.runs.last_mut() {
                Some(l) if l.a.inl.is_none() && l.a == a => l.t.push_str(t),
                _ => c.runs.push(Run { t: t.to_string(), a }),
            }
        }
    }

    fn push_inline(&mut self, i: Inline) {
        self.ensure_para();
        let mut a = self.attr_now();
        if !matches!(i, Inline::Note(_) | Inline::Frame(_)) {
            a.link.clear();
        }
        self.pushed += 1;
        if let Some(c) = self.ctxs.last_mut() {
            c.runs.push(Run::inline(i, a));
        }
    }

    fn force_para(&mut self) {
        self.ensure_para();
        if let Some(p) = self.ctxs.last_mut().and_then(|c| c.pend.as_mut()) {
            p.force = true;
        }
    }

    fn flush(&mut self) {
        let Some(c) = self.ctxs.last_mut() else { return };
        let pend = c.pend.take();
        let mut runs = std::mem::take(&mut c.runs);
        let Some(pend) = pend else { return };
        // Leerraum am Ende und ein letzter Zeilenumbruch fallen weg
        let trim = |runs: &mut Vec<Run>| {
            while let Some(l) = runs.last_mut() {
                if l.a.inl.is_some() {
                    break;
                }
                l.t = l.t.trim_end_matches(' ').to_string();
                if l.t.is_empty() {
                    runs.pop();
                } else {
                    break;
                }
            }
        };
        trim(&mut runs);
        if runs.last().is_some_and(|l| l.a.inl.is_none() && l.t.ends_with(LINE_BREAK)) {
            if let Some(l) = runs.last_mut() {
                l.t.pop();
            }
            if runs.last().is_some_and(|l| l.t.is_empty()) {
                runs.pop();
            }
            trim(&mut runs);
        }
        if runs.is_empty() && !pend.force && !pend.br {
            return;
        }
        let mut p = text_para(&pend.style, runs);
        p.p = pend.pp;
        if let Some(l) = pend.list {
            p.p.list = Some(l);
            p.level = pend.level.min(9);
            p.restart = pend.restart;
            p.no_num = pend.no_num;
        }
        c.blocks.push(Block::para(p));
    }

    fn text(&mut self, raw: &str) {
        if self.in_head {
            if self.capture_title {
                self.title_buf.push_str(raw);
            }
            return;
        }
        if self.skip > 0 {
            if self.cap_skip > 0 {
                self.skip_buf.push_str(raw);
            }
            return;
        }
        let (pre, pre_elem) = self.stack.last().map(|e| (e.inh.pre, e.inh.pre_elem)).unwrap_or((false, false));
        if pre {
            let raw = raw.replace('\r', "");
            let mut raw = raw.as_str();
            if self.just_pre {
                raw = raw.strip_prefix('\n').unwrap_or(raw);
            }
            self.just_pre = false;
            if pre_elem {
                let parts: Vec<&str> = raw.split('\n').collect();
                for (k, seg) in parts.iter().enumerate() {
                    if k > 0 {
                        self.flush();
                    }
                    if seg.is_empty() {
                        if k + 1 < parts.len() {
                            self.force_para();
                        }
                    } else {
                        self.push_text(seg);
                    }
                }
            } else {
                // Leerraum zwischen Blöcken ohne Absatz entfällt
                if raw.chars().all(is_ws) && self.ctxs.last().is_none_or(|c| c.runs.is_empty()) {
                    return;
                }
                for (k, seg) in raw.split('\n').enumerate() {
                    if k > 0 {
                        self.push_text(&LINE_BREAK.to_string());
                    }
                    self.push_text(seg);
                }
            }
            return;
        }
        self.just_pre = false;
        let mut out = String::with_capacity(raw.len());
        let mut ls = self.last_is_space();
        for ch in raw.chars() {
            if is_ws(ch) {
                if !ls {
                    out.push(' ');
                    ls = true;
                }
            } else if ch == '\u{200b}' || (ch as u32) < 0x20 {
                continue;
            } else {
                out.push(ch);
                ls = false;
            }
        }
        self.push_text(&out);
    }

    // ---- Gerüst: Elemente

    fn decls_for(&self, name: &str, attrs: &[(String, String)]) -> Vec<(String, String)> {
        let classes: Vec<&str> = attr(attrs, "class").map(|c| c.split_whitespace().collect()).unwrap_or_default();
        let id = attr(attrs, "id");
        let has_cs = attr(attrs, "data-cs").is_some_and(|c| self.b.doc.styles.char_style(c).is_some());
        let href = attr(attrs, "href").is_some();
        let mut out = Vec::new();
        for r in &self.rules {
            if let Some(t) = &r.tag {
                if t != name {
                    continue;
                }
            }
            if r.classes.iter().any(|c| !classes.contains(&c.as_str())) {
                continue;
            }
            if let Some(i) = &r.id {
                if Some(i.as_str()) != id {
                    continue;
                }
            }
            if has_cs && r.classes.iter().any(|c| c.starts_with("c-")) {
                continue;
            }
            if name == "a" && href && r.tag.as_deref() == Some("a") && r.classes.is_empty() && r.id.is_none() {
                continue;
            }
            out.extend(r.decls.iter().cloned());
        }
        if let Some(s) = attr(attrs, "style") {
            out.extend(split_decls(s));
        }
        out
    }

    fn rev(&mut self, attrs: &[(String, String)]) -> Option<u32> {
        if attr(attrs, "data-author").is_none() && attr(attrs, "datetime").is_none() {
            return None;
        }
        let id = self.b.doc.id();
        self.b.doc.revs.push(Rev { id, author: attr(attrs, "data-author").unwrap_or("").to_string(), time: attr(attrs, "datetime").unwrap_or("").to_string(), comment: String::new() });
        Some(id)
    }

    fn new_elem(&mut self, name: &str, attrs: &[(String, String)]) -> Elem {
        let mut e = Elem { name: name.to_string(), inh: self.stack.last().map(|p| p.inh.clone()).unwrap_or_default(), ..Elem::default() };
        e.inh.pre_elem = false;
        let psize = e.inh.c.size.unwrap_or(12.0);
        match name {
            "b" | "strong" => e.inh.c.bold = Some(true),
            "i" | "em" | "cite" | "dfn" | "var" => e.inh.c.italic = Some(true),
            "u" => e.inh.c.underline = Some(LineKind::Single),
            "ins" => {
                if let Some(id) = self.rev(attrs) {
                    e.inh.ins = id;
                } else {
                    e.inh.c.underline = Some(LineKind::Single);
                }
            }
            "s" | "strike" => e.inh.c.strike = Some(Strike::Single),
            "del" => {
                if let Some(id) = self.rev(attrs) {
                    e.inh.del = id;
                } else {
                    e.inh.c.strike = Some(Strike::Single);
                }
            }
            "sup" => e.inh.c.pos = Some(VPos::Sup),
            "sub" => e.inh.c.pos = Some(VPos::Sub),
            "code" | "tt" | "kbd" | "samp" => {
                if e.inh.cs.is_empty() {
                    e.inh.cs = "Quelltext".into();
                }
            }
            "small" => e.inh.c.size = Some((psize * 0.83).max(1.0)),
            "big" => e.inh.c.size = Some((psize * 1.2).min(400.0)),
            "mark" => {
                if attr(attrs, "class").is_some_and(|c| c.contains("comment")) || attr(attrs, "data-author").is_some() {
                    let id = self.b.doc.id();
                    self.b.doc.comments.push(Comment { id, author: attr(attrs, "data-author").unwrap_or("").to_string(), time: attr(attrs, "data-time").unwrap_or("").to_string(), text: attr(attrs, "title").unwrap_or("").to_string(), ..Comment::default() });
                    e.inh.cmt = id;
                    e.comment = id;
                } else {
                    e.inh.c.highlight = Some(0xFFFFFF00);
                }
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => e.pstyle = Some(format!("Überschrift {}", &name[1..])),
            "blockquote" => e.pstyle = Some("Zitat".into()),
            "pre" => {
                e.pstyle = Some("Vorformatierter Text".into());
                e.inh.pre = true;
                e.inh.pre_elem = true;
            }
            "li" => e.pstyle = Some("Liste".into()),
            "td" => e.pstyle = Some("Tabelleninhalt".into()),
            "th" => e.pstyle = Some("Tabellenüberschrift".into()),
            "caption" => e.pstyle = Some("Tabelle".into()),
            "figcaption" => e.pstyle = Some("Abbildung".into()),
            "center" => e.inh.align = Some(Align::Center),
            "dd" => e.ind = 36.0,
            "a" => {
                if let Some(h) = attr(attrs, "href") {
                    if !h.trim().to_ascii_lowercase().starts_with("javascript:") && !h.trim().is_empty() {
                        e.inh.link = h.trim().to_string();
                    }
                }
            }
            "font" => {
                if let Some(f) = attr(attrs, "face").and_then(parse_family) {
                    e.inh.c.font = Some(f);
                }
                if let Some(c) = attr(attrs, "color").and_then(parse_color) {
                    e.inh.c.color = Some(c);
                }
                if let Some(sz) = attr(attrs, "size") {
                    let t = sz.trim();
                    let n = if let Some(r) = t.strip_prefix('+') { r.parse::<i32>().ok().map(|v| 3 + v) } else if t.starts_with('-') { t.parse::<i32>().ok().map(|v| 3 + v) } else { t.parse::<i32>().ok() };
                    if let Some(n) = n {
                        e.inh.c.size = Some([7.5, 10.0, 12.0, 13.5, 18.0, 24.0, 36.0][(n.clamp(1, 7) - 1) as usize]);
                    }
                }
            }
            _ => {}
        }
        // Darstellungsattribute
        if let Some(a) = attr(attrs, "align") {
            let al = match a.to_ascii_lowercase().as_str() {
                "left" => Some(Align::Left),
                "right" => Some(Align::Right),
                "center" | "middle" => Some(Align::Center),
                "justify" => Some(Align::Justify),
                _ => None,
            };
            if name != "table" && name != "img" {
                if al.is_some() {
                    e.inh.align = al;
                }
            }
        }
        if let Some(c) = attr(attrs, "bgcolor").and_then(parse_color) {
            match name {
                "td" | "th" | "tr" | "table" => e.bg = c,
                _ => {}
            }
        }
        if let Some(w) = attr(attrs, "width") {
            e.width = parse_dim(w, true);
        }
        if let Some(w) = attr(attrs, "height") {
            e.height = parse_dim(w, true);
        }
        if let Some(v) = attr(attrs, "valign") {
            e.valign = match v.to_ascii_lowercase().as_str() {
                "middle" => Some(VAlign::Center),
                "bottom" => Some(VAlign::Bottom),
                "top" => Some(VAlign::Top),
                _ => None,
            };
        }
        if attr(attrs, "hidden").is_some() {
            e.inh.c.hidden = Some(true);
        }
        for (k, v) in self.decls_for(name, attrs) {
            if k == "mso-list" {
                let l = v.to_ascii_lowercase();
                if l.contains("ignore") {
                    e.cap_skip = true;
                } else if l != "none" {
                    let level = l.split_whitespace().find_map(|t| t.strip_prefix("level")).and_then(|n| n.parse::<u8>().ok()).unwrap_or(1).clamp(1, 10) - 1;
                    e.item = Some(Item { level, name: LIST_BULLET.into(), mso: true, ..Item::default() });
                }
                continue;
            }
            apply_decl(&mut e, &k, &v, psize);
        }
        if matches!(name, "p" | "div" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "blockquote" | "td" | "th" | "figcaption" | "caption" | "dd" | "dt" | "section" | "article" | "hr") {
            if let Some(s) = attr(attrs, "data-style").filter(|s| self.b.doc.styles.para_style(s).is_some()) {
                e.pstyle = Some(s.to_string());
            }
        }
        if let Some(c) = attr(attrs, "data-cs").filter(|c| self.b.doc.styles.char_style(c).is_some()) {
            e.inh.cs = c.to_string();
        }
        e
    }

    fn table_idx(&self) -> Option<usize> {
        self.stack.iter().rposition(|e| e.name == "table")
    }

    fn pop_to(&mut self, i: usize) {
        while self.stack.len() > i {
            self.pop_elem();
        }
    }

    fn close_in_table(&mut self, names: &[&str]) {
        let Some(ti) = self.table_idx() else { return };
        if let Some(i) = (ti + 1..self.stack.len()).rev().find(|&i| names.contains(&self.stack[i].name.as_str())) {
            self.pop_to(i);
        }
    }

    fn note_style(&self, end: bool) -> String {
        if end { self.b.doc.set.endnotes.para_style.clone() } else { self.b.doc.set.footnotes.para_style.clone() }
    }

    fn open(&mut self, name: &str, attrs: &[(String, String)]) {
        if self.in_head {
            match name {
                "title" => {
                    self.capture_title = true;
                    self.title_buf.clear();
                    return;
                }
                "meta" => {
                    if let (Some(n), Some(c)) = (attr(attrs, "name"), attr(attrs, "content")) {
                        self.meta.push((n.to_ascii_lowercase(), c.to_string()));
                    }
                    return;
                }
                "body" => self.in_head = false,
                n if is_block(n) || matches!(n, "span" | "b" | "i" | "u" | "font" | "br" | "img" | "a") => self.in_head = false,
                _ => return,
            }
        }
        if self.stack.len() > 400 {
            return;
        }
        match name {
            "html" | "script" | "style" | "link" | "base" | "colgroup" | "tbody_" | "noscript" | "meta" | "title" | "form_" => return,
            "head" => {
                self.in_head = true;
                return;
            }
            "body" => {
                // Seitenrand-Angaben des body werden nicht übernommen
                return;
            }
            "br" => {
                self.ensure_para();
                if self.skip == 0 {
                    self.push_text(&LINE_BREAK.to_string());
                    if let Some(p) = self.ctxs.last_mut().and_then(|c| c.pend.as_mut()) {
                        p.br = true;
                    }
                }
                return;
            }
            "wbr" | "area" | "embed" | "param" | "source" | "track" | "basefont" => return,
            "col" => {
                let e = self.new_elem(name, attrs);
                if let Some(tb) = self.tables.last_mut() {
                    let span = attr(attrs, "span").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).clamp(1, 64);
                    for _ in 0..span {
                        if tb.cols.len() < 64 {
                            tb.cols.push(e.width);
                        }
                    }
                }
                return;
            }
            "hr" => {
                if self.skip > 0 {
                    return;
                }
                self.flush();
                let e = self.new_elem("hr", attrs);
                let style = e.pstyle.clone().filter(|s| s != "Textkörper").unwrap_or_else(|| "Horizontale Linie".to_string());
                if let Some(c) = self.ctxs.last_mut() {
                    c.blocks.push(Block::para(Para::new(&style)));
                }
                return;
            }
            "img" => {
                if self.skip > 0 {
                    return;
                }
                let e = self.new_elem("img", attrs);
                let w = match e.width {
                    Some(Dim::Pt(v)) => Some(v),
                    _ => None,
                };
                let h = match e.height {
                    Some(Dim::Pt(v)) => Some(v),
                    _ => None,
                };
                let alt = attr(attrs, "alt").unwrap_or("").to_string();
                let bytes = attr(attrs, "src").and_then(|s| {
                    let rest = s.trim().strip_prefix("data:")?;
                    let (head, data) = rest.split_once(',')?;
                    if head.contains("base64") { b64_dec(data) } else { None }
                });
                let id = bytes.and_then(|b| self.b.add_image(b, w, h, &alt));
                match id {
                    Some(id) => {
                        if let Some(t) = attr(attrs, "title") {
                            if let Some(f) = self.b.doc.frames.get_mut(&id) {
                                f.title = t.to_string();
                            }
                        }
                        self.push_inline(Inline::Frame(id));
                    }
                    None => {
                        if !alt.trim().is_empty() {
                            self.push_text(&format!("[Bild: {}]", alt.trim()));
                        }
                    }
                }
                return;
            }
            "audio" | "video" => {
                if self.skip > 0 {
                    return;
                }
                let kind = if name == "video" { crate::ownwrite::media::MediaKind::Video } else { crate::ownwrite::media::MediaKind::Audio };
                let src = attr(attrs, "src").unwrap_or("").trim().to_string();
                let title = attr(attrs, "title").unwrap_or("").to_string();
                let (bytes, link) = match src.strip_prefix("data:") {
                    Some(rest) => (rest.split_once(',').and_then(|(head, data)| if head.contains("base64") { b64_dec(data) } else { None }), String::new()),
                    None => (None, src.clone()),
                };
                if bytes.is_some() || !link.is_empty() {
                    let nm = if title.is_empty() { crate::ownwrite::media::base_name(&link) } else { title };
                    let id = self.b.add_media(kind, bytes, &link, &nm);
                    if let (Some(Dim::Pt(w)), true) = (self.new_elem("video", attrs).width, name == "video") {
                        if let Some(f) = self.b.doc.frames.get_mut(&id) {
                            f.h = (f.h * w / f.w.max(1.0)).clamp(4.0, 5000.0);
                            f.w = w.clamp(4.0, 5000.0);
                        }
                    }
                    if let Some(crate::ownwrite::model::Frame { kind: FrameKind::Media { opts, .. }, .. }) = self.b.doc.frames.get_mut(&id) {
                        opts.controls = attr(attrs, "controls").is_some();
                        opts.autoplay = attr(attrs, "autoplay").is_some();
                        opts.repeat = attr(attrs, "loop").is_some();
                    }
                    self.push_inline(Inline::Frame(id));
                }
                return;
            }
            "input" => {
                if self.skip > 0 {
                    return;
                }
                let ty = attr(attrs, "type").unwrap_or("text").to_ascii_lowercase();
                match ty.as_str() {
                    "checkbox" => {
                        let c = Control { kind: ControlKind::Check, value: if attr(attrs, "checked").is_some() { "1".into() } else { "0".into() }, ..Control::default() };
                        self.push_inline(Inline::Control(c));
                    }
                    "text" | "number" | "date" | "email" | "search" | "url" => {
                        let kind = match ty.as_str() {
                            "number" => ControlKind::Number,
                            "date" => ControlKind::Date,
                            _ => ControlKind::Text,
                        };
                        let c = Control { kind, value: attr(attrs, "value").unwrap_or("").to_string(), name: attr(attrs, "name").unwrap_or("").to_string(), ..Control::default() };
                        self.push_inline(Inline::Control(c));
                    }
                    _ => {}
                }
                return;
            }
            "o:p" | "template" => {
                self.force_para();
                self.skip += 1;
                let mut e = Elem { name: name.to_string(), skip: true, ..Elem::default() };
                e.inh = self.stack.last().map(|p| p.inh.clone()).unwrap_or_default();
                self.stack.push(e);
                return;
            }
            _ => {}
        }
        // implizites Schließen
        match name {
            "p" => {
                let mut k = self.stack.len();
                let base = self.ctxs.last().map(|c| c.base).unwrap_or(0);
                while k > base {
                    k -= 1;
                    let n = self.stack[k].name.as_str();
                    if n == "p" {
                        self.pop_to(k);
                        break;
                    }
                    if matches!(n, "table" | "td" | "th" | "ul" | "ol" | "li" | "blockquote" | "figure") {
                        break;
                    }
                }
            }
            "li" => {
                let mut k = self.stack.len();
                let base = self.ctxs.last().map(|c| c.base).unwrap_or(0);
                while k > base {
                    k -= 1;
                    let n = self.stack[k].name.as_str();
                    if n == "li" {
                        self.pop_to(k);
                        break;
                    }
                    if matches!(n, "ul" | "ol" | "table" | "td" | "th") {
                        break;
                    }
                }
            }
            "td" | "th" => self.close_in_table(&["td", "th"]),
            "tr" => self.close_in_table(&["td", "th", "tr"]),
            "thead" | "tbody" | "tfoot" => self.close_in_table(&["td", "th", "tr", "thead", "tbody", "tfoot"]),
            _ => {}
        }
        let mut e = self.new_elem(name, attrs);
        let blockish = is_block(name);
        if blockish {
            self.flush();
        }
        match name {
            "ul" | "ol" => {
                let ordered = name == "ol";
                let ty = e.list_type.clone().or_else(|| attr(attrs, "type").map(String::from)).or_else(|| {
                    self.decls_for(name, attrs).into_iter().rev().find(|(k, _)| k == "list-style-type" || k == "list-style").map(|(_, v)| v.split_whitespace().next().unwrap_or("").to_string())
                });
                let nm = list_name(ordered, ty.as_deref(), attr(attrs, "data-list"), &self.b.doc);
                let start = attr(attrs, "start").and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(1);
                e.list = Some(LInfo { ordered, name: nm, start, first: true });
            }
            "li" => {
                let depth = self.stack.iter().filter(|x| x.list.is_some()).count();
                let id = attr(attrs, "id").map(norm_key);
                let in_note = id.as_ref().is_some_and(|k| self.note_keys.contains_key(k));
                if !in_note {
                    let mut item = Item { level: depth.saturating_sub(1).min(9) as u8, ..Item::default() };
                    if let Some(l) = self.stack.iter_mut().rev().find_map(|x| x.list.as_mut()) {
                        item.name = l.name.clone();
                        if l.ordered && !l.name.is_empty() {
                            if l.first {
                                item.restart = l.start;
                            }
                        }
                        l.first = false;
                    }
                    if depth == 0 {
                        // Listeneintrag ohne Liste: als Aufzählung
                        item.name = LIST_BULLET.into();
                    }
                    if let Some(v) = attr(attrs, "value").and_then(|v| v.trim().parse::<u32>().ok()) {
                        item.restart = v;
                    }
                    let decls = self.decls_for(name, attrs);
                    if decls.iter().any(|(k, v)| (k == "list-style-type" || k == "list-style") && v.trim().starts_with("none")) {
                        item.no_num = true;
                    }
                    e.item = Some(item);
                }
            }
            "table" => {
                let border = attr(attrs, "border").and_then(|b| b.trim().parse::<f32>().ok()).filter(|b| *b > 0.0).map(|b| Border::solid(b.min(3.0) * 0.75, 0xFF000000));
                let border = e.borders.iter().flatten().next().copied().or(border);
                let align = if e.center_auto[0] && e.center_auto[1] {
                    TableAlign::Center
                } else if e.center_auto[0] {
                    TableAlign::Right
                } else {
                    match attr(attrs, "align").map(|a| a.to_ascii_lowercase()).as_deref() {
                        Some("center") => TableAlign::Center,
                        Some("right") => TableAlign::Right,
                        _ => TableAlign::Auto,
                    }
                };
                let pad = attr(attrs, "cellpadding").and_then(|p| p.trim().parse::<f32>().ok()).map(|p| p * 0.75);
                self.tables.push(TableB { rows: Vec::new(), cur_row: None, cur_cell: None, cols: Vec::new(), in_thead: false, width: e.width, border, bg: e.bg, align, margin_l: e.pad[0].unwrap_or(0.0), pad });
            }
            "thead" => {
                if let Some(tb) = self.tables.last_mut() {
                    tb.in_thead = true;
                }
            }
            "tr" => {
                if let Some(tb) = self.tables.last_mut() {
                    if let Some(r) = tb.cur_row.take() {
                        tb.rows.push(r);
                    }
                    tb.cur_row = Some(RowB { cells: Vec::new(), bg: e.bg, header: false });
                }
            }
            "td" | "th" => {
                if self.tables.is_empty() || self.table_idx().is_none() {
                    // Zelle ohne Tabelle: Inhalt läuft weiter
                } else {
                    let span = |k: &str| attr(attrs, k).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 64);
                    if let Some(tb) = self.tables.last_mut() {
                        if tb.cur_row.is_none() {
                            tb.cur_row = Some(RowB { cells: Vec::new(), bg: 0, header: false });
                        }
                        let mut borders = e.borders;
                        if let Some(b) = tb.border {
                            for x in borders.iter_mut() {
                                if x.is_none() {
                                    *x = Some(b);
                                }
                            }
                        }
                        let mut pad = e.pad;
                        if let Some(p) = tb.pad {
                            for x in pad.iter_mut() {
                                if x.is_none() {
                                    *x = Some(p);
                                }
                            }
                        }
                        tb.cur_cell = Some(CellB { blocks: Vec::new(), cs: span("colspan"), rs: span("rowspan"), bg: e.bg, borders, pad, valign: e.valign, width: e.width, th: name == "th" });
                    }
                    e.ctx = true;
                }
            }
            "a" => {
                let href = attr(attrs, "href").map(norm_key);
                match href {
                    Some(key) if note_kind(&key).is_some() && attr(attrs, "href").is_some() => {
                        if self.skip == 0 {
                            let end = note_kind(&key).unwrap_or(false);
                            let nid = match self.note_keys.get(&key) {
                                Some(n) => *n,
                                None => {
                                    let (nid, _) = self.b.new_note(end);
                                    self.note_keys.insert(key, nid);
                                    nid
                                }
                            };
                            self.push_inline(Inline::Note(nid));
                        }
                        e.skip = true;
                        self.skip += 1;
                    }
                    Some(key) if is_backref(&key) => {
                        e.skip = true;
                        self.skip += 1;
                    }
                    Some(_) => {}
                    None => {
                        if self.skip == 0 {
                            if let Some(n) = attr(attrs, "name").or_else(|| attr(attrs, "id")).filter(|n| !n.is_empty()) {
                                self.push_inline(Inline::Bookmark(n.to_string()));
                            }
                        }
                    }
                }
            }
            "header" | "footer" if self.full && self.stack.iter().all(|x| !matches!(x.name.as_str(), "header" | "footer")) && attr(attrs, "class").is_some_and(|c| c.contains("owndraw-")) => {
                let kind = if name == "header" { CK::Header } else { CK::Footer };
                let style = if name == "header" { "Kopfzeile" } else { "Fußzeile" };
                let story = self.b.doc.new_story(style);
                self.hf_name = attr(attrs, "data-page").filter(|n| n.starts_with("ow-sec")).map(str::to_string);
                e.pstyle = Some(style.into());
                e.ctx = true;
                let base = self.stack.len();
                self.stack.push(e);
                self.ctxs.push(Ctx::new(kind, base, story));
                self.pushed += 0;
                return;
            }
            _ => {}
        }
        // Fußnotentext?
        if let Some(key) = attr(attrs, "id").map(norm_key) {
            if let Some(&nid) = self.note_keys.get(&key) {
                if !e.ctx && matches!(name, "li" | "div" | "p" | "section" | "span") {
                    if let Some(n) = self.b.doc.notes.get(&nid).cloned() {
                        let style = self.note_style(n.end);
                        if attr(attrs, "data-style").is_none_or(|s| self.b.doc.styles.para_style(s).is_none()) {
                            e.pstyle = Some(style);
                        }
                        e.ctx = true;
                        e.item = None;
                        let base = self.stack.len();
                        self.stack.push(e);
                        self.ctxs.push(Ctx::new(CK::Note, base, n.story));
                        return;
                    }
                }
            }
        }
        if e.cap_skip {
            e.skip = true;
            self.skip += 1;
            self.cap_skip += 1;
            self.skip_buf.clear();
        }
        e.pushed0 = self.pushed;
        if name == "pre" {
            self.just_pre = true;
        }
        let is_cell_ctx = e.ctx && matches!(name, "td" | "th");
        let base = self.stack.len();
        self.stack.push(e);
        if is_cell_ctx {
            self.ctxs.push(Ctx::new(CK::Cell, base, 0));
        }
    }

    fn close(&mut self, name: &str) {
        if self.in_head {
            match name {
                "title" => {
                    self.capture_title = false;
                    let t = self.title_buf.split_whitespace().collect::<Vec<_>>().join(" ");
                    if !t.is_empty() {
                        self.meta.push(("title".into(), t));
                    }
                    return;
                }
                "head" => {
                    self.in_head = false;
                    return;
                }
                _ => return,
            }
        }
        match name {
            "td" | "th" | "tr" | "thead" | "tbody" | "tfoot" => {
                if let Some(ti) = self.table_idx() {
                    if let Some(i) = (ti + 1..self.stack.len()).rev().find(|&i| self.stack[i].name == name) {
                        self.pop_to(i);
                    }
                }
            }
            "table" => {
                if let Some(ti) = self.table_idx() {
                    self.pop_to(ti);
                }
            }
            "br" => self.open("br", &[]),
            "head" | "html" | "body" | "title" => {}
            _ => {
                let base = self.ctxs.last().map(|c| c.base).unwrap_or(0);
                if let Some(i) = (base..self.stack.len()).rev().find(|&i| self.stack[i].name == name) {
                    self.pop_to(i);
                }
            }
        }
    }

    fn pop_elem(&mut self) {
        let Some(e) = self.stack.pop() else { return };
        if e.skip {
            self.skip = self.skip.saturating_sub(1);
        }
        if e.cap_skip {
            self.cap_skip = self.cap_skip.saturating_sub(1);
            if self.skip_buf.chars().any(|c| c.is_alphanumeric()) {
                if let Some(it) = self.stack.iter_mut().rev().find_map(|x| x.item.as_mut().filter(|i| i.mso)) {
                    it.name = LIST_NUMBER.into();
                }
            }
            self.skip_buf.clear();
        }
        let name = e.name.as_str();
        match name {
            "td" | "th" if e.ctx => self.close_cell(),
            "tr" => self.close_row(),
            "table" => self.close_table(),
            "thead" => {
                self.close_row();
                if let Some(tb) = self.tables.last_mut() {
                    tb.in_thead = false;
                }
            }
            "li" => {
                if e.item.as_ref().is_some_and(|i| !i.used) && !e.ctx {
                    // leerer Listeneintrag
                    self.flush();
                    self.stack.push(e.clone());
                    self.force_para();
                    self.flush();
                    self.stack.pop();
                }
                self.flush();
            }
            "mark" => {
                if e.comment > 0 && self.pushed == e.pushed0 && self.skip == 0 {
                    self.push_inline(Inline::Comment(e.comment));
                }
            }
            n if is_block(n) && !e.ctx => self.flush(),
            _ => {}
        }
        if e.ctx && !matches!(name, "td" | "th") {
            self.flush();
            if let Some(c) = self.ctxs.pop() {
                self.finish_ctx(c);
            }
        } else if e.ctx && matches!(name, "td" | "th") && self.ctxs.last().is_some_and(|c| c.kind == CK::Cell) {
            // bereits in close_cell
        }
    }

    fn finish_ctx(&mut self, c: Ctx) {
        let mut blocks = c.blocks;
        if blocks.is_empty() {
            let st = match c.kind {
                CK::Header => "Kopfzeile",
                CK::Footer => "Fußzeile",
                _ => "Textkörper",
            };
            blocks.push(Block::para(Para::new(st)));
        }
        match c.kind {
            CK::Note | CK::Header | CK::Footer => {
                let mut story = Story { blocks };
                story.fix();
                self.b.doc.stories.insert(c.story, story);
                match (c.kind, self.hf_name.take()) {
                    (CK::Header, Some(n)) => self.sec_hf.push((n, true, c.story)),
                    (CK::Footer, Some(n)) => self.sec_hf.push((n, false, c.story)),
                    (CK::Header, None) => self.header = Some(c.story),
                    (CK::Footer, None) => self.footer = Some(c.story),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn close_cell(&mut self) {
        self.flush();
        if !self.ctxs.last().is_some_and(|c| c.kind == CK::Cell) {
            return;
        }
        let Some(ctx) = self.ctxs.pop() else { return };
        if let Some(tb) = self.tables.last_mut() {
            if let Some(mut cell) = tb.cur_cell.take() {
                cell.blocks = ctx.blocks;
                if let Some(r) = tb.cur_row.as_mut() {
                    r.cells.push(cell);
                }
            }
        }
    }

    fn close_row(&mut self) {
        if let Some(tb) = self.tables.last_mut() {
            if let Some(mut r) = tb.cur_row.take() {
                r.header = tb.in_thead || (!r.cells.is_empty() && r.cells.iter().all(|c| c.th));
                tb.rows.push(r);
            }
        }
    }

    fn close_table(&mut self) {
        self.close_row();
        let Some(tb) = self.tables.pop() else { return };
        self.flush();
        if let Some(t) = self.build_table(tb) {
            if let Some(c) = self.ctxs.last_mut() {
                c.blocks.push(Block::table(t));
            }
        }
    }

    fn build_table(&mut self, tb: TableB) -> Option<Table> {
        let mut rows = tb.rows;
        rows.truncate(2000);
        let nr = rows.len();
        if nr == 0 {
            return None;
        }
        let mut occ = vec![[false; 64]; nr];
        let mut places: Vec<(usize, usize, usize, usize, usize)> = Vec::new();
        let mut ncols = 1;
        for r in 0..nr {
            let mut c = 0;
            for (idx, cell) in rows[r].cells.iter().enumerate() {
                while c < 64 && occ[r][c] {
                    c += 1;
                }
                if c >= 64 {
                    break;
                }
                let cs = cell.cs.clamp(1, 64 - c);
                let rs = cell.rs.clamp(1, nr - r);
                for row in occ.iter_mut().skip(r).take(rs) {
                    for x in row.iter_mut().skip(c).take(cs) {
                        *x = true;
                    }
                }
                places.push((r, c, cs, rs, idx));
                ncols = ncols.max(c + cs);
                c += cs;
            }
        }
        let content = PageProps::default().content_w();
        let total = match tb.width {
            Some(Dim::Pt(v)) if v > 10.0 => v,
            Some(Dim::Pct(p)) if p > 0.0 => content * p.min(100.0) / 100.0,
            _ => content,
        };
        let mut widths: Vec<Option<f32>> = vec![None; ncols];
        let dim_pt = |d: Dim| match d {
            Dim::Pt(v) => v,
            Dim::Pct(p) => total * p / 100.0,
        };
        for (i, w) in tb.cols.iter().enumerate().take(ncols) {
            widths[i] = w.map(dim_pt).filter(|v| *v > 0.0);
        }
        for &(r, c, cs, _, idx) in &places {
            if cs == 1 && widths[c].is_none() {
                widths[c] = rows[r].cells[idx].width.map(dim_pt).filter(|v| *v > 0.0);
            }
        }
        let known: f32 = widths.iter().flatten().sum();
        let unknown = widths.iter().filter(|w| w.is_none()).count();
        let each = if unknown == 0 {
            0.0
        } else {
            let rem = total - known;
            if rem > 20.0 * unknown as f32 { rem / unknown as f32 } else { 40.0 }
        };
        let mut cols: Vec<f32> = widths.iter().map(|w| w.unwrap_or(each).clamp(8.0, 2000.0)).collect();
        let sum: f32 = cols.iter().sum();
        if sum > content * 1.02 {
            for w in cols.iter_mut() {
                *w *= content / sum;
            }
        }
        let mut grid: Vec<Vec<Option<Cell>>> = vec![vec![None; ncols]; nr];
        let default_border = tb.border.unwrap_or(Border::NONE);
        let mut cellp = |cell: &CellB| {
            let b = |i: usize| cell.borders[i].unwrap_or(default_border);
            let d = CellProps::default();
            CellProps { bg: cell.bg, l: b(0), r: b(1), t: b(2), b: b(3), pad: [cell.pad[0].unwrap_or(d.pad[0]), cell.pad[1].unwrap_or(d.pad[1]), cell.pad[2].unwrap_or(d.pad[2]), cell.pad[3].unwrap_or(d.pad[3])], valign: cell.valign.unwrap_or(VAlign::Top), ..d }
        };
        for &(r, c, cs, rs, idx) in &places {
            let cell = &mut rows[r].cells[idx];
            let props = cellp(cell);
            let story = self.b.doc.new_story("Tabelleninhalt");
            let mut st = Story { blocks: std::mem::take(&mut cell.blocks) };
            if st.blocks.is_empty() {
                st = Story::with_style(if cell.th { "Tabellenüberschrift" } else { "Tabelleninhalt" });
            }
            st.fix();
            self.b.doc.stories.insert(story, st);
            for rr in r..r + rs {
                for cc in c..c + cs {
                    if (rr, cc) != (r, c) {
                        let s = self.b.doc.new_story("Tabelleninhalt");
                        grid[rr][cc] = Some(Cell { story: s, covered: true, p: props.clone(), ..Cell::default() });
                    }
                }
            }
            grid[r][c] = Some(Cell { story, cs: cs as u16, rs: rs as u16, covered: false, p: props });
        }
        let mut out_rows = Vec::new();
        let mut header_rows = 0;
        let mut still_head = true;
        for (r, row) in grid.into_iter().enumerate() {
            let cells: Vec<Cell> = row.into_iter().map(|c| c.unwrap_or_else(|| Cell { story: self.b.doc.new_story("Tabelleninhalt"), ..Cell::default() })).collect();
            if still_head && rows[r].header {
                header_rows += 1;
            } else {
                still_head = false;
            }
            out_rows.push(Row { cells, bg: rows[r].bg, ..Row::default() });
        }
        let _ = &mut cellp;
        Some(Table { p: TableProps { header_rows: header_rows.min(255) as u8, align: tb.align, margin_l: tb.margin_l, bg: tb.bg, ..TableProps::default() }, cols, rows: out_rows, ..Table::default() })
    }

    fn run(&mut self, toks: Vec<Tok>) {
        for t in toks {
            match t {
                Tok::Text(s) => self.text(&s),
                Tok::Open(n, a) => self.open(&n, &a),
                Tok::Close(n) => self.close(&n),
            }
        }
        while !self.stack.is_empty() {
            self.pop_elem();
        }
        while self.ctxs.len() > 1 {
            self.flush();
            if let Some(c) = self.ctxs.pop() {
                self.finish_ctx(c);
            }
        }
        self.flush();
    }

    fn finish(mut self) -> (Doc, Images) {
        let blocks = self.ctxs.pop().map(|c| c.blocks).unwrap_or_default();
        let mut blocks = blocks;
        if blocks.is_empty() {
            blocks.push(Block::para(Para::new("Textkörper")));
        }
        for (k, v) in std::mem::take(&mut self.meta) {
            match k.as_str() {
                "title" => self.b.doc.meta.title = v,
                "author" => self.b.doc.meta.author = v,
                "description" => self.b.doc.meta.description = v,
                "keywords" => self.b.doc.meta.keywords = v,
                _ => {}
            }
        }
        if self.full {
            let mut decls = std::mem::take(&mut self.page_decls);
            let named: Vec<(String, String)> = decls.iter().filter(|(k, _)| k.contains('|')).cloned().collect();
            decls.retain(|(k, _)| !k.contains('|'));
            let hdr = self.header;
            let ftr = self.footer;
            if let Some(ps) = self.b.doc.styles.page_style_mut("Standard") {
                apply_page(&mut ps.p, &decls);
                if let Some(s) = hdr {
                    ps.p.header.on = true;
                    ps.p.header.story = s;
                }
                if let Some(s) = ftr {
                    ps.p.footer.on = true;
                    ps.p.footer.story = s;
                }
            }
            // Abschnittsseiten: eigene Seitenvorlagen „Abschnitt N“ mit eigenem Format und eigenen Kopf-/Fußzeilen
            let mut names: Vec<String> = Vec::new();
            for (k, _) in &named {
                let n = k.split('|').next().unwrap_or("").to_string();
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            let base = self.b.doc.styles.page_style("Standard").map(|ps| ps.p.clone());
            if let Some(base) = base {
                for n in names {
                    let mut p = base.clone();
                    let d: Vec<(String, String)> = named.iter().filter_map(|(k, v)| k.strip_prefix(&format!("{n}|")).map(|k| (k.to_string(), v.clone()))).collect();
                    apply_page(&mut p, &d);
                    let find = |hdr: bool| self.sec_hf.iter().find(|(m, h, _)| *m == n && *h == hdr).map(|x| x.2);
                    (p.header.on, p.header.story) = find(true).map_or((false, 0), |s| (true, s));
                    (p.footer.on, p.footer.story) = find(false).map_or((false, 0), |s| (true, s));
                    let name = format!("Abschnitt {}", n.trim_start_matches("ow-sec"));
                    self.b.doc.styles.page.push(crate::ownwrite::style::PageStyle { name, next: String::new(), p, user: true, hidden: false });
                }
            }
        }
        self.b.finish(blocks)
    }
}

/// `@page`-Angaben (Größe, Ränder) in die Seiteneigenschaften übernehmen.
fn apply_page(p: &mut PageProps, decls: &[(String, String)]) {
    for (k, v) in decls {
        let lv = v.to_ascii_lowercase();
        match k.as_str() {
            "size" => {
                let toks = split_ws(&lv);
                let mut dims = Vec::new();
                let mut landscape = false;
                for t in &toks {
                    match t.as_str() {
                        "landscape" => landscape = true,
                        "portrait" => {}
                        "a4" => dims = vec![595.28, 841.89],
                        "a5" => dims = vec![419.53, 595.28],
                        "a3" => dims = vec![841.89, 1190.55],
                        "letter" => dims = vec![612.0, 792.0],
                        "legal" => dims = vec![612.0, 1008.0],
                        t => {
                            if let Some(x) = parse_len(t, 12.0, true) {
                                dims.push(x);
                            }
                        }
                    }
                }
                if dims.len() == 1 {
                    dims.push(dims[0]);
                }
                if dims.len() >= 2 && dims[0] >= 72.0 && dims[1] >= 72.0 && dims[0] <= 5000.0 && dims[1] <= 5000.0 {
                    let (mut w, mut h) = (dims[0], dims[1]);
                    if landscape && w < h {
                        std::mem::swap(&mut w, &mut h);
                    }
                    p.w = w;
                    p.h = h;
                }
            }
            "margin" => {
                let vals: Vec<f32> = split_ws(&lv).iter().filter_map(|t| parse_len(t, 12.0, true)).collect();
                if let Some(b) = box4(&vals) {
                    p.mt = b[0].clamp(0.0, 1000.0);
                    p.mr = b[1].clamp(0.0, 1000.0);
                    p.mb = b[2].clamp(0.0, 1000.0);
                    p.ml = b[3].clamp(0.0, 1000.0);
                }
            }
            "margin-top" => p.mt = parse_len(&lv, 12.0, true).unwrap_or(p.mt).clamp(0.0, 1000.0),
            "margin-right" => p.mr = parse_len(&lv, 12.0, true).unwrap_or(p.mr).clamp(0.0, 1000.0),
            "margin-bottom" => p.mb = parse_len(&lv, 12.0, true).unwrap_or(p.mb).clamp(0.0, 1000.0),
            "margin-left" => p.ml = parse_len(&lv, 12.0, true).unwrap_or(p.ml).clamp(0.0, 1000.0),
            _ => {}
        }
    }
}

fn run_import(html: &str, full: bool) -> (Doc, Images) {
    let mut imp = Imp::new(full);
    let mut rules = Vec::new();
    let mut page = Vec::new();
    parse_css(&extract_styles(html), &mut rules, &mut page);
    // Reihenfolge nach Spezifität, bei Gleichstand nach Auftreten
    let mut idx: Vec<usize> = (0..rules.len()).collect();
    idx.sort_by_key(|i| (rules[*i].spec, *i));
    let mut slots: Vec<Option<Rule>> = rules.into_iter().map(Some).collect();
    imp.rules = idx.into_iter().filter_map(|i| slots[i].take()).collect();
    imp.page_decls = page;
    let toks = tokenize(html);
    imp.run(toks);
    imp.finish()
}

/// Liest beliebiges HTML (auch Zwischenablage-HTML aus Browsern, Word, ODT-Programmen, Google Docs): Blöcke, Listen, Tabellen mit
/// verbundenen Zellen, Inline-Formatierung, CSS aus `style`-Attributen und `<style>`-Regeln, Bilder als `data:`-URI, Links,
/// Fußnoten, nachverfolgte Änderungen. Überschriften → „Überschrift N“, Absätze → „Textkörper“.
pub fn import(html: &str) -> (Doc, Images) {
    run_import(html, true)
}

/// Wie [`import`] für Zwischenablage-Ausschnitte: beachtet `<!--StartFragment-->`/`<!--EndFragment-->`, übernimmt keine
/// Seiteneinstellungen und keine Kopf-/Fußzeilen.
pub fn import_fragment(html: &str) -> (Doc, Images) {
    let styles = extract_styles(html);
    let body = match html.find("<!--StartFragment-->") {
        Some(a) => {
            let from = a + "<!--StartFragment-->".len();
            let to = html[from..].find("<!--EndFragment-->").map(|e| from + e).unwrap_or(html.len());
            &html[from..to]
        }
        None => html,
    };
    if body.len() == html.len() {
        return run_import(html, false);
    }
    let joined = format!("<style>{styles}</style>{body}");
    run_import(&joined, false)
}

#[cfg(test)]
mod tests {
    use super::super::text::fixtures::*;
    use super::*;

    fn paras(d: &Doc) -> Vec<&Para> {
        d.body().blocks.iter().filter_map(Block::as_para).collect()
    }

    fn imp(h: &str) -> Doc {
        let (d, _) = import(h);
        check(&d);
        d
    }

    #[test]
    fn entitaeten() {
        assert_eq!(unescape("a &amp; b &lt;c&gt; &quot;d&quot; &#65;&#x42; &nbsp;|&euro;|&auml;"), "a & b <c> \"d\" AB \u{a0}|€|ä");
        assert_eq!(unescape("&unbekannt; &#xZZ; &#; & &amp"), "&unbekannt; &#xZZ; &#; & &amp");
        assert!(!unescape("&#99999999999;&#0;&#xD800;").contains('\0'));
    }

    #[test]
    fn tag_zerlegen() {
        let (n, close, at) = parse_tag_inner("a href=\"x y\" title='t' data-x=1 disabled").unwrap();
        assert_eq!((n.as_str(), close), ("a", false));
        assert!(at.contains(&("href".to_string(), "x y".to_string())));
        assert!(at.contains(&("title".to_string(), "t".to_string())));
        assert!(at.contains(&("data-x".to_string(), "1".to_string())));
        assert!(at.iter().any(|(k, _)| k == "disabled"));
        let (n, close, _) = parse_tag_inner("/P").unwrap();
        assert_eq!((n.as_str(), close), ("p", true));
        assert!(parse_tag_inner("").is_none());
    }

    #[test]
    fn export_ist_vollstaendiges_dokument() {
        let (d, imgs) = rich_doc();
        let h = export(&d, &imgs, "Mein <Titel>");
        assert!(h.starts_with("<!DOCTYPE html>"), "{}", &h[..h.len().min(80)]);
        assert!(h.contains("<title>Mein &lt;Titel&gt;</title>"));
        assert!(h.contains("<meta charset=\"utf-8\">"));
        assert!(h.contains("</html>"));
        assert!(h.contains("<h1"), "Überschrift");
        assert!(h.contains("<strong>") || h.contains("font-weight:bold") || h.contains("<b>"));
        assert!(h.contains("href=\"https://example.org/x?a=1&amp;b=2\""), "Link maskiert");
        assert!(h.contains("<ol") && h.contains("<li"));
        assert!(h.contains("<table") && h.contains("colspan=\"2\""));
        assert!(h.contains("<img") && h.contains("data:image/png;base64,"));
        assert!(h.contains("Text der Fußnote"));
        assert!(h.contains("&lt;&amp;&gt;"), "Sonderzeichen maskiert");
        assert!(!h.contains('\u{fffc}'));
    }

    #[test]
    fn rundlauf_reiches_dokument() {
        let (d, imgs) = rich_doc();
        let h = export(&d, &imgs, "T");
        let (d2, imgs2) = import(&h);
        check(&d2);
        let p = para_with(&d2, "Hauptüberschrift").expect("Überschrift");
        assert_eq!(p.style, "Überschrift 1");
        assert_eq!(run_with(&d2, "fett").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d2, "kursiv").unwrap().a.p.italic, Some(true));
        assert_eq!(run_with(&d2, "Link").unwrap().a.link, "https://example.org/x?a=1&b=2");
        assert!(all_text(&d2).contains("<&> ÄÖÜß €"));
        // Fußnote
        assert_eq!(d2.notes.len(), 1);
        assert!(all_text(&d2).contains("Text der Fußnote"));
        // Liste mit zwei Ebenen
        let a = para_with(&d2, "Erster Punkt").unwrap();
        let u = para_with(&d2, "Unterpunkt").unwrap();
        let z = para_with(&d2, "Zweiter Punkt").unwrap();
        assert_eq!((a.level, u.level, z.level), (0, 1, 0));
        assert!(!d2.styles.para_fmt(a).list.is_empty());
        // Tabelle mit verbundener Zelle
        let t = first_table(&d2).expect("Tabelle");
        assert_eq!((t.rows.len(), t.cols.len()), (3, 3));
        assert_eq!(t.p.header_rows, 1);
        let c = &t.rows[1].cells[0];
        assert_eq!(c.cs, 2);
        assert!(t.rows[1].cells[1].covered);
        assert_eq!(d2.story(c.story).plain(), "verbunden");
        // Bild
        assert_eq!(d2.frames.len(), 1);
        let fr = d2.frames.values().next().unwrap();
        assert!(matches!(&fr.kind, FrameKind::Image(i) if imgs2.contains_key(&i.file)));
        assert_eq!(fr.alt, "Rotes Bild");
        assert!((fr.w - 60.0).abs() < 1.0 && (fr.h - 30.0).abs() < 1.0, "{} x {}", fr.w, fr.h);
    }

    #[test]
    fn rundlauf_zweiter_durchgang_ist_stabil() {
        let (d, imgs) = rich_doc();
        let h1 = export(&d, &imgs, "T");
        let (d2, i2) = import(&h1);
        let h2 = export(&d2, &i2, "T");
        let (d3, _) = import(&h2);
        assert_eq!(all_text(&d2), all_text(&d3));
        assert_eq!(d2.body().blocks.len(), d3.body().blocks.len());
    }

    #[test]
    fn rundlauf_absatzformate_und_zeichenformate() {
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
            Run::new("unter", attr(&|p| p.underline = Some(LineKind::Single))),
            Run::plain(" "),
            Run::new("durch", attr(&|p| p.strike = Some(Strike::Single))),
            Run::plain(" "),
            Run::new("hoch", attr(&|p| p.pos = Some(VPos::Sup))),
            Run::plain(" "),
            Run::new("tief", attr(&|p| p.pos = Some(VPos::Sub))),
            Run::plain(" "),
            Run::new("gross", attr(&|p| p.size = Some(24.0))),
            Run::plain(" "),
            Run::new("mono", attr(&|p| p.font = Some("OwnDraw Mono".into()))),
        ];
        let mut p = Para { style: "Textkörper".into(), runs, ..Para::default() };
        p.p.align = Some(Align::Center);
        p.p.space_after = Some(20.0);
        p.p.indent_left = Some(36.0);
        doc.stories.insert(BODY, Story { blocks: vec![Block::para(p)] });
        doc.repair();
        let h = export(&doc, &Images::new(), "");
        let d = imp(&h);
        assert_eq!(run_with(&d, "rot").unwrap().a.p.color, Some(0xFFFF0000));
        assert_eq!(run_with(&d, "gelb").unwrap().a.p.highlight, Some(0xFFFFFF00));
        assert_eq!(run_with(&d, "unter").unwrap().a.p.underline, Some(LineKind::Single));
        assert!(run_with(&d, "durch").unwrap().a.p.strike.is_some());
        assert_eq!(run_with(&d, "hoch").unwrap().a.p.pos, Some(VPos::Sup));
        assert_eq!(run_with(&d, "tief").unwrap().a.p.pos, Some(VPos::Sub));
        assert_eq!(run_with(&d, "gross").unwrap().a.p.size, Some(24.0));
        let m = run_with(&d, "mono").unwrap();
        assert!(m.a.p.font.is_some(), "Schrift fehlt");
        let q = paras(&d)[0];
        assert_eq!(q.p.align, Some(Align::Center));
        assert!(q.p.space_after.is_some_and(|v| (v - 20.0).abs() < 0.6));
        assert!(q.p.indent_left.is_some_and(|v| (v - 36.0).abs() < 0.6));
    }

    #[test]
    fn rundlauf_vorlagen_und_zeichenvorlagen() {
        let mut doc = Doc::new();
        let mut a = Attr::default();
        a.cs = "Quelltext".into();
        let p = Para { style: "Zitat".into(), runs: vec![Run::plain("Zitiert "), Run::new("Code", a)], ..Para::default() };
        let h2 = Para::with_text("Überschrift 2", "Unter");
        let v = Para::with_text("Vorformatierter Text", "  eingerückt\nzeile");
        doc.stories.insert(BODY, Story { blocks: vec![Block::para(p), Block::para(h2), Block::para(v)] });
        doc.repair();
        let h = export(&doc, &Images::new(), "");
        let d = imp(&h);
        assert_eq!(para_with(&d, "Zitiert").unwrap().style, "Zitat");
        assert_eq!(run_with(&d, "Code").unwrap().a.cs, "Quelltext");
        assert_eq!(para_with(&d, "Unter").unwrap().style, "Überschrift 2");
        let pre = para_with(&d, "eingerückt").unwrap();
        assert_eq!(pre.style, "Vorformatierter Text");
        assert!(pre.text().contains("  eingerückt"));
    }

    #[test]
    fn rundlauf_ungeordnete_liste_und_endnote() {
        let mut doc = Doc::new();
        let mut blocks = Vec::new();
        for t in ["eins", "zwei"] {
            let mut p = Para::with_text("Liste", t);
            p.p.list = Some(LIST_BULLET.to_string());
            blocks.push(Block::para(p));
        }
        doc.stories.insert(BODY, Story { blocks });
        doc.repair();
        let h = export(&doc, &Images::new(), "");
        assert!(h.contains("<ul"), "{h}");
        let d = imp(&h);
        let e = para_with(&d, "eins").unwrap();
        assert_eq!(d.styles.para_fmt(e).list, LIST_BULLET);
    }

    #[test]
    fn export_leeres_dokument() {
        let h = export(&Doc::new(), &Images::new(), "");
        assert!(h.contains("<body"));
        check(&imp(&h));
    }

    #[test]
    fn export_ist_wohlgeformt_geschachtelt() {
        let (d, imgs) = rich_doc();
        let h = export(&d, &imgs, "T");
        // einfache Prüfung: Öffnen/Schließen der wichtigsten Elemente gleich oft
        for tag in ["table", "tr", "ol", "ul", "p", "h1", "figure", "section"] {
            let o = h.matches(&format!("<{tag}>")).count() + h.matches(&format!("<{tag} ")).count();
            let c = h.matches(&format!("</{tag}>")).count();
            assert_eq!(o, c, "<{tag}> ungleich: {o} offen, {c} zu");
        }
    }

    // ---------------------------------------------------------------- Zwischenablage / fremdes HTML

    #[test]
    fn chrome_zwischenablage() {
        let h = "<meta charset='utf-8'><!--StartFragment--><span style=\"color: rgb(255, 0, 0); font-family: Arial, sans-serif; font-size: 16px; font-style: normal; font-weight: 400; letter-spacing: normal; text-indent: 0px; text-transform: none; white-space: normal; word-spacing: 0px; background-color: rgb(255, 255, 255); display: inline !important; float: none;\">Rot und Arial</span><!--EndFragment-->";
        let (d, _) = import_fragment(h);
        check(&d);
        let r = run_with(&d, "Rot und Arial").unwrap();
        assert_eq!(r.a.p.color, Some(0xFFFF0000));
        assert_eq!(d.body().plain().trim(), "Rot und Arial");
        // 16px = 12pt = Standardgröße: keine direkte Größe nötig, aber falls gesetzt, dann 12
        assert!(r.a.p.size.is_none_or(|s| (s - 12.0).abs() < 0.1));
    }

    #[test]
    fn chrome_absaetze_und_listen() {
        let h = "<html><body><!--StartFragment--><h2 style=\"font-size: 1.5em;\">Titel</h2><p>Erster <b>fette</b> <i>kursive</i> <u>unterstrichene</u> <a href=\"https://x.org/\">Linktext</a></p><ul><li>A</li><li>B<ul><li>B1</li></ul></li></ul><ol start=\"3\"><li>C</li><li>D</li></ol><!--EndFragment--></body></html>";
        let d = imp(h);
        assert_eq!(para_with(&d, "Titel").unwrap().style, "Überschrift 2");
        assert_eq!(run_with(&d, "fette").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d, "kursive").unwrap().a.p.italic, Some(true));
        assert_eq!(run_with(&d, "unterstrichene").unwrap().a.p.underline, Some(LineKind::Single));
        assert_eq!(run_with(&d, "Linktext").unwrap().a.link, "https://x.org/");
        let a = para_with(&d, "A").unwrap();
        let b1 = para_with(&d, "B1").unwrap();
        assert_eq!((a.level, b1.level), (0, 1));
        assert_eq!(d.styles.para_fmt(a).list, LIST_BULLET);
        let c = para_with(&d, "C").unwrap();
        assert_eq!(d.styles.para_fmt(c).list, LIST_NUMBER);
        assert_eq!(c.restart, 3);
        assert_eq!(para_with(&d, "D").unwrap().restart, 0);
    }

    #[test]
    fn word_zwischenablage() {
        let h = r#"<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w="urn:schemas-microsoft-com:office:word" xmlns="http://www.w3.org/TR/REC-html40">
<head><meta http-equiv=Content-Type content="text/html; charset=utf-8"><meta name=ProgId content=Word.Document><meta name=Generator content="Microsoft Word 15">
<!--[if gte mso 9]><xml><w:WordDocument><w:View>Normal</w:View></w:WordDocument></xml><![endif]-->
<style>
<!--
 /* Font Definitions */
 @font-face {font-family:"Cambria Math"; panose-1:2 4 5 3 5 4 6 3 2 4;}
 /* Style Definitions */
 p.MsoNormal, li.MsoNormal, div.MsoNormal {margin:0cm; font-size:11.0pt; font-family:"Calibri",sans-serif;}
 h1 {mso-style-priority:9; margin-top:12.0pt; margin-bottom:0cm; font-size:16.0pt; font-family:"Calibri Light",sans-serif; color:#2F5496;}
 p.MsoListParagraph {margin-left:36.0pt; mso-add-space:auto;}
 @page WordSection1 {size:595.3pt 841.9pt; margin:70.85pt 70.85pt 56.7pt 70.85pt;}
 div.WordSection1 {page:WordSection1;}
-->
</style></head>
<body lang=DE style='tab-interval:35.4pt'><div class=WordSection1>
<!--StartFragment-->
<h1>Überschrift Eins<o:p></o:p></h1>
<p class=MsoNormal>Normaler Text mit <b style='mso-bidi-font-weight:normal'>fett</b> und <span style='color:red'>rot</span><o:p></o:p></p>
<p class=MsoListParagraphCxSpFirst style='text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span style='font-family:Symbol;mso-fareast-font-family:Symbol;mso-bidi-font-family:Symbol'><span style='mso-list:Ignore'>·<span style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; </span></span></span><![endif]>Punkt eins<o:p></o:p></p>
<p class=MsoListParagraphCxSpLast style='text-indent:-18.0pt;mso-list:l0 level1 lfo1'><![if !supportLists]><span style='font-family:Symbol'><span style='mso-list:Ignore'>·<span style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp;&nbsp; </span></span></span><![endif]>Punkt zwei<o:p></o:p></p>
<table class=MsoTableGrid border=1 cellspacing=0 cellpadding=0 style='border-collapse:collapse;border:none'>
 <tr><td width=150 valign=top style='width:112.3pt;border:solid windowtext 1.0pt;padding:0cm 5.4pt 0cm 5.4pt'><p class=MsoNormal>Z1</p></td><td width=150 valign=top style='width:112.3pt;border:solid windowtext 1.0pt;border-left:none;padding:0cm 5.4pt 0cm 5.4pt'><p class=MsoNormal>Z2</p></td></tr>
 <tr><td width=300 colspan=2 valign=top style='width:224.6pt;border:solid windowtext 1.0pt;border-top:none;padding:0cm 5.4pt 0cm 5.4pt'><p class=MsoNormal>breit<o:p></o:p></p></td></tr>
</table>
<!--EndFragment-->
</div></body></html>"#;
        let d = imp(h);
        assert_eq!(para_with(&d, "Überschrift Eins").unwrap().style, "Überschrift 1");
        assert!(!all_text(&d).contains("o:p"));
        assert!(!all_text(&d).contains("supportLists"), "{}", all_text(&d));
        assert_eq!(run_with(&d, "fett").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d, "rot").unwrap().a.p.color, Some(0xFFFF0000));
        let p1 = para_with(&d, "Punkt eins").expect("Listenpunkt");
        assert!(!d.styles.para_fmt(p1).list.is_empty(), "keine Liste: {:?}", p1);
        assert!(!p1.text().contains('·'), "Aufzählungszeichen im Text: {:?}", p1.text());
        let t = first_table(&d).expect("Tabelle");
        assert_eq!((t.rows.len(), t.cols.len()), (2, 2));
        assert_eq!(t.rows[1].cells[0].cs, 2);
        assert!(t.rows[1].cells[1].covered);
        assert!(all_text(&d).contains("Z1") && all_text(&d).contains("breit"));
        // Rand der Tabellenzelle wurde übernommen
        assert!(t.rows[0].cells[0].p.t.visible());
        // Seitenformat A4 aus @page
        let pg = d.styles.page_or_default("Standard");
        assert!((pg.p.w - 595.3).abs() < 1.0, "{}", pg.p.w);
    }

    #[test]
    fn google_docs_zwischenablage() {
        let h = r#"<meta charset='utf-8'><meta charset="utf-8"><b style="font-weight:normal;" id="docs-internal-guid-1234-abcd"><p dir="ltr" style="line-height:1.38;margin-top:0pt;margin-bottom:0pt;"><span style="font-size:11pt;font-family:Arial,sans-serif;color:#000000;background-color:transparent;font-weight:700;font-style:normal;font-variant:normal;text-decoration:none;vertical-align:baseline;white-space:pre;white-space:pre-wrap;">Fett</span><span style="font-size:11pt;font-family:Arial,sans-serif;color:#000000;background-color:transparent;font-weight:400;font-style:italic;font-variant:normal;text-decoration:underline;vertical-align:baseline;white-space:pre;white-space:pre-wrap;"> kursiv unterstrichen</span></p><br /><ul style="margin-top:0;margin-bottom:0;padding-inline-start:48px;"><li dir="ltr" style="list-style-type:disc;font-size:11pt;font-family:Arial,sans-serif;" aria-level="1"><p dir="ltr" role="presentation"><span style="font-size:11pt;">Listenpunkt</span></p></li></ul></b>"#;
        let d = imp(h);
        assert_eq!(run_with(&d, "Fett").unwrap().a.p.bold, Some(true));
        let k = run_with(&d, "kursiv").unwrap();
        assert_eq!(k.a.p.italic, Some(true));
        assert_eq!(k.a.p.underline, Some(LineKind::Single));
        assert!(!d.body().plain().contains("docs-internal"));
        let l = para_with(&d, "Listenpunkt").unwrap();
        assert_eq!(d.styles.para_fmt(l).list, LIST_BULLET);
        // der äußere <b style="font-weight:normal"> macht nicht alles fett
        assert_ne!(run_with(&d, "Listenpunkt").unwrap().a.p.bold, Some(true));
    }

    #[test]
    fn odt_zwischenablage() {
        let h = r##"<!DOCTYPE HTML PUBLIC "-//W3C//DTD HTML 4.01//EN" "http://www.w3.org/TR/html4/strict.dtd">
<html><head><meta http-equiv="content-type" content="text/html; charset=utf-8"/><title></title><meta name="generator" content="Office 7.5 (Linux)"/>
<style type="text/css">
 @page { size: 21cm 29.7cm; margin: 2cm }
 p { line-height: 115%; margin-bottom: 0.25cm; background: transparent }
 h1 { margin-top: 0.42cm; margin-bottom: 0.21cm; background: transparent; page-break-after: avoid }
 h1.western { font-family: "Liberation Sans", sans-serif; font-size: 18pt; font-weight: bold }
 a:link { color: #000080; so-language: zxx; text-decoration: underline }
</style></head>
<body lang="de-DE" link="#000080" vlink="#800000" dir="ltr"><h1 class="western">Kapitel</h1>
<p style="margin-bottom: 0cm"><font face="Liberation Serif, serif"><font size="3">Text in <b>Fett</b> und </font><font size="5">groß</font></font></p>
<p align="center" style="margin-bottom: 0cm"><font color="#ff0000">zentriert rot</font></p>
<table width="100%" cellpadding="4" cellspacing="0"><col width="128*"/><col width="128*"/><tr valign="top"><td width="50%" style="border: 1px solid #000000; padding: 0.1cm"><p>x</p></td><td width="50%" style="border: 1px solid #000000; padding: 0.1cm"><p>y</p></td></tr></table>
</body></html>"##;
        let d = imp(h);
        assert_eq!(para_with(&d, "Kapitel").unwrap().style, "Überschrift 1");
        assert_eq!(run_with(&d, "Fett").unwrap().a.p.bold, Some(true));
        let g = run_with(&d, "groß").unwrap();
        assert!(g.a.p.size.is_some_and(|s| s > 14.0), "{:?}", g.a.p.size);
        let z = para_with(&d, "zentriert").unwrap();
        assert_eq!(z.p.align, Some(Align::Center));
        assert_eq!(run_with(&d, "zentriert").unwrap().a.p.color, Some(0xFFFF0000));
        let t = first_table(&d).expect("Tabelle");
        assert_eq!((t.rows.len(), t.cols.len()), (1, 2));
        let pg = d.styles.page_or_default("Standard");
        assert!((pg.p.w - 595.3).abs() < 2.0, "{}", pg.p.w);
    }

    #[test]
    fn browser_seite_mit_skripten_und_styles() {
        let h = "<!doctype html><html><head><title>Seite</title><style>.rot{color:#f00;font-weight:bold} #x{font-style:italic} p.k{text-align:right}</style><script>var x = '<p>nicht anzeigen</p>';</script></head><body><nav>Menü</nav><p class=\"rot\">klassisch</p><p id=\"x\">per Id</p><p class=\"k\">rechts</p><noscript>kein JS</noscript><template><p>Vorlage</p></template></body></html>";
        let d = imp(h);
        let t = all_text(&d);
        assert!(!t.contains("nicht anzeigen"), "Skript im Text: {t}");
        assert!(!t.contains("Vorlage"));
        let r = run_with(&d, "klassisch").unwrap();
        assert_eq!(r.a.p.color, Some(0xFFFF0000));
        assert_eq!(r.a.p.bold, Some(true));
        assert_eq!(run_with(&d, "per Id").unwrap().a.p.italic, Some(true));
        assert_eq!(para_with(&d, "rechts").unwrap().p.align, Some(Align::Right));
        assert_eq!(d.meta.title, "Seite");
    }

    #[test]
    fn bild_aus_data_uri_und_ohne_quelle() {
        let uri = format!("data:image/png;base64,{}", b64_enc(&png(10, 10)));
        let h = format!("<p>vor <img src=\"{uri}\" width=\"40\" height=\"20\" alt=\"Bildchen\"> nach <img src=\"http://nicht.da/x.png\" alt=\"extern\"></p>");
        let (d, imgs) = import(&h);
        check(&d);
        assert_eq!(d.frames.len(), 1);
        assert_eq!(imgs.len(), 1);
        let fr = d.frames.values().next().unwrap();
        assert_eq!(fr.alt, "Bildchen");
        assert!((fr.w - 30.0).abs() < 0.6, "40px = 30pt, war {}", fr.w);
        assert!((fr.h - 15.0).abs() < 0.6);
        assert!(all_text(&d).contains("extern"), "Alternativtext als Ersatz");
    }

    #[test]
    fn tabellen_thead_rowspan_und_verschachtelt() {
        let h = "<table><thead><tr><th>K1</th><th>K2</th></tr></thead><tbody><tr><td rowspan=\"2\">hoch</td><td>a</td></tr><tr><td>b</td></tr><tr><td colspan=\"2\"><table><tr><td>innen</td></tr></table></td></tr></tbody></table>";
        let d = imp(h);
        let t = first_table(&d).unwrap();
        assert_eq!(t.cols.len(), 2);
        assert_eq!(t.rows.len(), 4);
        assert_eq!(t.p.header_rows, 1);
        assert_eq!(t.rows[1].cells[0].rs, 2);
        assert!(t.rows[2].cells[0].covered);
        let last = &t.rows[3].cells[0];
        assert_eq!(last.cs, 2);
        assert!(d.story(last.story).blocks.iter().any(Block::is_table), "verschachtelte Tabelle fehlt");
    }

    #[test]
    fn tabelle_unregelmaessige_zeilen_werden_rechteckig() {
        let d = imp("<table><tr><td>1<td>2<td>3<tr><td>a<tr><td>x<td>y</table>");
        let t = first_table(&d).unwrap();
        assert_eq!((t.rows.len(), t.cols.len()), (3, 3));
    }

    #[test]
    fn whitespace_wird_zusammengefasst() {
        let d = imp("<p>  a \n\t b   <b> c </b>  d  </p><pre>  x\n  y</pre>");
        assert_eq!(paras(&d)[0].text().trim(), "a b c d");
        assert!(!paras(&d)[0].text().contains("  "));
        let pre = para_with(&d, "x").unwrap();
        assert!(pre.text().contains("  x"));
        assert!(all_text(&d).contains("  y"));
    }

    #[test]
    fn zeilenumbruch_und_linie() {
        let d = imp("<p>a<br>b<br/>c</p><hr><p>d</p>");
        let p = para_with(&d, "a").unwrap();
        assert_eq!(p.text(), format!("a{LINE_BREAK}b{LINE_BREAK}c"));
        assert!(paras(&d).iter().any(|p| p.style == "Horizontale Linie"));
    }

    #[test]
    fn fragment_hat_kein_dokument_drumherum() {
        let (d, _) = import_fragment("nur <b>Text</b>");
        check(&d);
        assert_eq!(d.body().plain(), "nur Text");
        assert!(d.notes.is_empty() && d.frames.is_empty());
    }

    #[test]
    fn kommentare_ueberspringen_cdata_und_doctype() {
        let d = imp("<!DOCTYPE html><!-- <p>weg</p> --><p>da</p><![CDATA[auch weg]]><?xml version='1.0'?><p>da2</p>");
        let t = all_text(&d);
        assert!(!t.contains("weg"), "{t}");
        assert!(t.contains("da") && t.contains("da2"));
    }

    // ---------------------------------------------------------------- Kaputte Eingaben

    #[test]
    fn kaputtes_html_ohne_absturz() {
        let cases = [
            "",
            "<",
            "<<<>>>",
            "<p",
            "<p class=\"offen",
            "<p style=\"color:",
            "<b><i>falsch</b></i>",
            "</p></div></table>",
            "<table><td>ohne tr</table>",
            "<table><tr><td><table><tr><td><table><tr><td>tief",
            "<ul><li>a<li>b<ol><li>c</ul>",
            "<a href=>x</a>",
            "<img src=\"data:image/png;base64,@@@@\">",
            "<img src=\"data:image/png;base64,\">",
            "<img>",
            "&",
            "&#",
            "&#x",
            "<style>p{",
            "<style>@page{size:",
            "<style>}}}{{{</style><p>x</p>",
            "<script>",
            "<!--",
            "<![CDATA[",
            "<p style='font-size:999999999999pt'>x</p>",
            "<p style='margin-left:-9e99pt;width:NaN'>x</p>",
            "<td colspan=99999999 rowspan=99999999>x</td>",
            "<table><tr><td colspan=0 rowspan=0>x</td></tr></table>",
            "<h7>x</h7><h0>y</h0>",
            "<p>\u{0}\u{1}\u{ffff}\u{fffe}</p>",
            "<font size=-5 color=#12>x</font>",
            "<ol start=99999999999999><li>x</li></ol>",
            "<span style=\"color:rgb(1,2\">x</span>",
            "<a name=\"\">x</a>",
            "<div><div><div><div><div><div><div><div>tief",
        ];
        for c in cases {
            let (d, _) = import(c);
            check(&d);
            let (d, _) = import_fragment(c);
            check(&d);
        }
    }

    #[test]
    fn extrem_tiefe_verschachtelung() {
        let h = format!("{}x{}", "<div><span><b>".repeat(3000), "</b></span></div>".repeat(3000));
        check(&imp(&h));
        let h = format!("{}x", "<ul><li>".repeat(2000));
        check(&imp(&h));
        let h = format!("{}x", "<table><tr><td>".repeat(500));
        check(&imp(&h));
        let h = "<p>".repeat(50000);
        check(&imp(&h));
    }

    #[test]
    fn zufallsbytes_ohne_absturz() {
        for s in 0..40 {
            let h = String::from_utf8_lossy(&noise(s, 600)).to_string();
            check(&imp(&h));
        }
    }

    #[test]
    fn zufall_aus_html_bausteinen_ohne_absturz() {
        let toks = ["<p>", "</p>", "<b>", "</b>", "<table>", "<tr>", "<td colspan=2>", "</td>", "</table>", "<ul>", "<li>", "</ul>", "<ol>", "text ", "&amp;", "&#x41;", "<br>", "<a href=\"x\">", "</a>", "<style>p{color:red}</style>", "<img src=\"data:image/png;base64,iVBOR\">", "<span style=\"font-size:20pt\">", "</span>", "<h1>", "</h1>", "<pre>", "</pre>", "<!--", "-->", "<", ">", "\"", "'"];
        for s in 0..80u64 {
            let r = noise(s + 7, 120);
            let h: String = r.iter().map(|b| toks[*b as usize % toks.len()]).collect();
            check(&imp(&h));
        }
    }

    #[test]
    fn abgeschnittene_exporte_ohne_absturz() {
        let (d, imgs) = rich_doc();
        let h = export(&d, &imgs, "T");
        let mut n = 0;
        let mut i = 0;
        while i < h.len() {
            if h.is_char_boundary(i) {
                check(&imp(&h[..i]));
                n += 1;
            }
            i += 97;
        }
        assert!(n > 10);
    }

    #[test]
    fn export_mit_zufallsmodell_ohne_absturz() {
        // Dokument mit allerlei Sonderfällen: leere Absätze, Inline-Objekte, unbekannte Vorlagen, Kommentare
        let mut doc = Doc::new();
        let mut p = Para::with_text("Gibt es nicht", "x");
        p.p.list = Some("Unbekannte Liste".into());
        p.level = 9;
        let mut q = Para::default();
        q.runs = vec![Run::inline(Inline::Frame(999), Attr::default()), Run::inline(Inline::Note(888), Attr::default()), Run::inline(Inline::Bookmark("m".into()), Attr::default()), Run::inline(Inline::BookmarkEnd("m".into()), Attr::default()), Run::inline(Inline::Comment(77), Attr::default())];
        doc.stories.insert(BODY, Story { blocks: vec![Block::para(p), Block::para(q)] });
        let h = export(&doc, &Images::new(), "t");
        check(&imp(&h));
    }
}
