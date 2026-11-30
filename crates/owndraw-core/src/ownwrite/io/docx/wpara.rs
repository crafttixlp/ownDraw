//! Word schreiben, zweiter Teil: Absätze, Läufe, Felder, Rahmen/Bilder, Tabellen, Steuerelemente.

use super::util::*;
use super::write::{border_attrs, rpr_inner, tog, w3c, W, RT};
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use std::io::Cursor;

const URI_PIC: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
const URI_WPS: &str = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape";

/// Text eines Laufs als `w:r` (Tabulator, Umbruch, Trennstriche als eigene Elemente).
fn text_xml(t: &str, rpr: &str, del: bool) -> String {
    let tag = if del { "w:delText" } else { "w:t" };
    let mut inner = String::new();
    let mut buf = String::new();
    fn flush(buf: &mut String, inner: &mut String, tag: &str) {
        if !buf.is_empty() {
            inner.push_str(&format!(r#"<{tag} xml:space="preserve">{}</{tag}>"#, esc(buf)));
            buf.clear();
        }
    }
    for c in t.chars() {
        match c {
            '\t' => {
                flush(&mut buf, &mut inner, tag);
                inner.push_str("<w:tab/>");
            }
            LINE_BREAK | '\n' => {
                flush(&mut buf, &mut inner, tag);
                inner.push_str("<w:br/>");
            }
            '\u{AD}' => {
                flush(&mut buf, &mut inner, tag);
                inner.push_str("<w:softHyphen/>");
            }
            '\u{2011}' => {
                flush(&mut buf, &mut inner, tag);
                inner.push_str("<w:noBreakHyphen/>");
            }
            OBJ => {}
            c if (c as u32) < 0x20 => {}
            c => buf.push(c),
        }
    }
    flush(&mut buf, &mut inner, tag);
    if inner.is_empty() {
        return String::new();
    }
    format!("<w:r>{rpr}{inner}</w:r>")
}

/// Komplexes Feld: Beginn, Befehl, Trenner, Ergebnis, Ende.
fn fld(rpr: &str, instr: &str, result: &str) -> String {
    let mut o = String::new();
    o.push_str(&format!(r#"<w:r>{rpr}<w:fldChar w:fldCharType="begin"/></w:r><w:r>{rpr}<w:instrText xml:space="preserve"> {} </w:instrText></w:r><w:r>{rpr}<w:fldChar w:fldCharType="separate"/></w:r>"#, esc(instr)));
    o.push_str(&text_xml(result, rpr, false));
    o.push_str(&format!(r#"<w:r>{rpr}<w:fldChar w:fldCharType="end"/></w:r>"#));
    o
}

fn quote_arg(s: &str) -> String {
    if s.contains(char::is_whitespace) || s.is_empty() {
        format!("\"{}\"", s.replace('"', "'"))
    } else {
        s.to_string()
    }
}

fn jc_word(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
    }
}

fn prst_of(s: ShapeKind) -> &'static str {
    match s {
        ShapeKind::Rect => "rect",
        ShapeKind::Round => "roundRect",
        ShapeKind::Ellipse => "ellipse",
        ShapeKind::Triangle => "triangle",
        ShapeKind::Diamond => "diamond",
        ShapeKind::Arrow => "rightArrow",
        ShapeKind::Star => "star5",
        ShapeKind::Line => "line",
        ShapeKind::Callout => "wedgeRectCallout",
        ShapeKind::Pentagon => "homePlate",
        ShapeKind::Hexagon => "hexagon",
        ShapeKind::Heart => "heart",
        ShapeKind::Cloud => "cloud",
        ShapeKind::ArrowLeft => "leftArrow",
        ShapeKind::ArrowUp => "upArrow",
        ShapeKind::ArrowDown => "downArrow",
        ShapeKind::DoubleArrow => "leftRightArrow",
        ShapeKind::Plus => "mathPlus",
        ShapeKind::Bracket => "bracketPair",
        ShapeKind::Brace => "bracePair",
        ShapeKind::Std(s) => if s.def().ooxml.is_empty() { "rect" } else { s.def().ooxml },
    }
}

/// Bilddaten für Word: PNG, JPEG, GIF, BMP, TIFF bleiben; andere Formate werden zu PNG.
fn media_bytes(bytes: &[u8]) -> (Vec<u8>, String) {
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Png) => (bytes.to_vec(), "png".into()),
        Ok(image::ImageFormat::Jpeg) => (bytes.to_vec(), "jpeg".into()),
        Ok(image::ImageFormat::Gif) => (bytes.to_vec(), "gif".into()),
        Ok(image::ImageFormat::Bmp) => (bytes.to_vec(), "bmp".into()),
        Ok(image::ImageFormat::Tiff) => (bytes.to_vec(), "tiff".into()),
        _ => {
            if let Ok(img) = image::load_from_memory(bytes) {
                let mut buf = Vec::new();
                if img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png).is_ok() {
                    return (buf, "png".into());
                }
            }
            (bytes.to_vec(), "png".into())
        }
    }
}

fn solid(c: u32, extra_alpha: u8) -> String {
    let a = (((c >> 24) as u32) * extra_alpha as u32 / 255).min(255);
    if a >= 255 {
        format!(r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#, hex6(c))
    } else {
        format!(r#"<a:solidFill><a:srgbClr val="{}"><a:alpha val="{}"/></a:srgbClr></a:solidFill>"#, hex6(c), a * 100000 / 255)
    }
}

fn ln_xml(c: u32, w: f32, style: BorderStyle) -> String {
    if (c >> 24) == 0 || w <= 0.0 {
        return "<a:ln><a:noFill/></a:ln>".into();
    }
    let dash = match style {
        BorderStyle::Dotted => r#"<a:prstDash val="sysDot"/>"#,
        BorderStyle::Dashed => r#"<a:prstDash val="dash"/>"#,
        _ => "",
    };
    let cmpd = if style == BorderStyle::Double { r#" cmpd="dbl""# } else { "" };
    format!(r#"<a:ln w="{}"{cmpd}>{}{dash}</a:ln>"#, emu(w), solid(c, 255))
}

impl W<'_> {
    // ------------------------------------------------------------ Blöcke

    /// Blöcke einer Story schreiben.
    pub(super) fn blocks_of(&mut self, st: &Story, out: &mut String) {
        if self.depth >= MAX_DEPTH {
            out.push_str("<w:p/>");
            return;
        }
        self.depth += 1;
        for blk in &st.blocks {
            match blk {
                Block::Para(p) => self.para(p, None, false, out),
                Block::Table(t) => self.table(t, false, out),
            }
        }
        if st.blocks.last().is_none_or(Block::is_table) {
            out.push_str("<w:p/>");
        }
        self.depth -= 1;
    }

    /// Eine Story (Zelle, Kopfzeile, Note, Textfeld) schreiben.
    pub(super) fn story_blocks(&mut self, s: u32, out: &mut String) {
        let doc = self.doc;
        self.blocks_of(doc.story(s), out);
    }

    // ------------------------------------------------------------ Absatz

    /// Inhalt von `w:pPr` in Schemareihenfolge (ohne `pStyle`, `rPr`, `sectPr`).
    pub(super) fn ppr_inner(&mut self, pp: &ParaProps, num: Option<(u32, u8)>, pbb: bool) -> String {
        let mut s = String::new();
        if let Some(v) = pp.keep_next {
            s.push_str(&tog("keepNext", v));
        }
        if let Some(v) = pp.keep_together {
            s.push_str(&tog("keepLines", v));
        }
        if pbb {
            s.push_str("<w:pageBreakBefore/>");
        }
        if pp.orphans.is_some() || pp.widows.is_some() {
            let on = pp.orphans.unwrap_or(2) > 0 || pp.widows.unwrap_or(2) > 0;
            s.push_str(&tog("widowControl", on));
        }
        if let Some((id, lvl)) = num {
            s.push_str(&format!(r#"<w:numPr><w:ilvl w:val="{lvl}"/><w:numId w:val="{id}"/></w:numPr>"#));
        }
        if let Some(v) = pp.line_count {
            s.push_str(&tog("suppressLineNumbers", !v));
        }
        if let Some(b) = &pp.borders {
            if b.any() {
                let sh = b.shadow > 0.0;
                s.push_str("<w:pBdr>");
                for (n, bd, i) in [("top", &b.t, 2), ("left", &b.l, 0), ("bottom", &b.b, 3), ("right", &b.r, 1)] {
                    s.push_str(&format!("<w:{n} {}/>", border_attrs(bd, b.pad[i], sh && bd.visible())));
                }
                s.push_str("</w:pBdr>");
            }
        }
        if let Some(f) = pp.fill.as_ref().filter(|f| f.is_set()) {
            let (v, fg, bg) = fill_to_shd(f);
            s.push_str(&format!(r#"<w:shd w:val="{v}" w:color="{fg}" w:fill="{bg}"/>"#));
        } else if let Some(bg) = pp.bg {
            s.push_str(&format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, if (bg >> 24) == 0 { "auto".to_string() } else { hex6(bg) }));
        }
        if let Some(tabs) = &pp.tabs {
            if !tabs.is_empty() {
                s.push_str("<w:tabs>");
                for t in tabs {
                    let val = match t.kind {
                        TabKind::Left => "left",
                        TabKind::Center => "center",
                        TabKind::Right => "right",
                        TabKind::Decimal => "decimal",
                    };
                    let lead = match t.fill {
                        Some('.') => r#" w:leader="dot""#,
                        Some('-') => r#" w:leader="hyphen""#,
                        Some('_') => r#" w:leader="underscore""#,
                        Some('·') => r#" w:leader="middleDot""#,
                        Some(c) if !c.is_whitespace() => r#" w:leader="dot""#,
                        _ => "",
                    };
                    s.push_str(&format!(r#"<w:tab w:val="{val}"{lead} w:pos="{}"/>"#, tw(t.pos)));
                }
                s.push_str("</w:tabs>");
            }
        }
        if let Some(h) = pp.hyphenate {
            s.push_str(&tog("suppressAutoHyphens", !h));
        }
        match pp.dir {
            Some(TextDir::Rtl) => s.push_str(&tog("bidi", true)),
            Some(TextDir::Ltr) => s.push_str(&tog("bidi", false)),
            _ => {}
        }
        if let Some(v) = pp.snap_grid {
            s.push_str(&tog("snapToGrid", v));
        }
        let mut sp = String::new();
        if let Some(v) = pp.space_before {
            sp.push_str(&format!(r#" w:before="{}""#, tw(v)));
        }
        if let Some(v) = pp.space_after {
            sp.push_str(&format!(r#" w:after="{}""#, tw(v)));
        }
        match pp.line_spacing {
            Some(LineSpacing::Prop(f)) => sp.push_str(&format!(r#" w:line="{}" w:lineRule="auto""#, (f * 240.0).round() as i64)),
            Some(LineSpacing::AtLeast(v)) => sp.push_str(&format!(r#" w:line="{}" w:lineRule="atLeast""#, tw(v))),
            Some(LineSpacing::Fixed(v)) => sp.push_str(&format!(r#" w:line="{}" w:lineRule="exact""#, tw(v))),
            Some(LineSpacing::Leading(v)) => sp.push_str(&format!(r#" w:line="{}" w:lineRule="auto""#, ((1.0 + v / 12.0) * 240.0).round() as i64)),
            None => {}
        }
        if !sp.is_empty() {
            s.push_str(&format!("<w:spacing{sp}/>"));
        }
        let mut ind = String::new();
        if let Some(v) = pp.indent_left {
            ind.push_str(&format!(r#" w:left="{}""#, tw(v)));
        }
        if let Some(v) = pp.indent_right {
            ind.push_str(&format!(r#" w:right="{}""#, tw(v)));
        }
        if let Some(v) = pp.indent_first {
            if v < 0.0 {
                ind.push_str(&format!(r#" w:hanging="{}""#, tw(-v)));
            } else {
                ind.push_str(&format!(r#" w:firstLine="{}""#, tw(v)));
            }
        }
        if !ind.is_empty() {
            s.push_str(&format!("<w:ind{ind}/>"));
        }
        if let Some(v) = pp.no_space_same {
            s.push_str(&tog("contextualSpacing", v));
        }
        if let Some(a) = pp.align {
            s.push_str(&format!(r#"<w:jc w:val="{}"/>"#, jc_word(a)));
        }
        if pp.dir == Some(TextDir::Ttb) {
            s.push_str(r#"<w:textDirection w:val="tbRl"/>"#);
        }
        if let Some(l) = pp.outline_level {
            s.push_str(&format!(r#"<w:outlineLvl w:val="{}"/>"#, if l == 0 { 9 } else { (l - 1).min(8) }));
        }
        s
    }

    /// Initialen: die ersten Zeichen als eigener Rahmenabsatz (wie Word).
    fn drop_cap_para(&mut self, p: &Para, d: DropCap, cap: &str, out: &mut String) {
        let doc = self.doc;
        let a = p.attr_of(0).cloned().unwrap_or_default();
        let f = doc.styles.char_fmt(&p.style, &a);
        let lines = d.lines.clamp(2, 10) as f32;
        let size = (f.size * lines * 1.25).clamp(8.0, 400.0);
        let mut ap = a.p.clone();
        ap.size = Some(size);
        let rpr = rpr_inner(&ap);
        let pos = -((size * 0.3 * 2.0).round() as i64);
        let line = tw(f.size * 1.2 * lines);
        let sid = self.para_ids.get(&p.style).filter(|_| p.style != "Standard").map(|i| format!(r#"<w:pStyle w:val="{i}"/>"#)).unwrap_or_default();
        out.push_str(&format!(
            r#"<w:p><w:pPr>{sid}<w:keepNext/><w:framePr w:dropCap="drop" w:lines="{}" w:hSpace="{}" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/><w:spacing w:before="0" w:after="0" w:line="{line}" w:lineRule="exact"/><w:textAlignment w:val="baseline"/></w:pPr><w:r><w:rPr>{rpr}<w:position w:val="{pos}"/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
            lines as u32,
            tw(d.gap),
            esc(cap)
        ));
    }

    /// Schreibt einen Absatz; `sect` ist ein `w:sectPr` für das Absatzende, `suppress` unterdrückt Umbrüche davor.
    pub(super) fn para(&mut self, p: &Para, sect: Option<&str>, suppress: bool, out: &mut String) {
        let doc = self.doc;
        let carry = std::mem::replace(&mut self.pending_break, Break::None);
        let direct = p.p.break_before.unwrap_or(Break::None);
        let brk = if suppress {
            Break::None
        } else if direct != Break::None {
            direct
        } else {
            carry
        };
        // Initialen abspalten
        let owned;
        let mut p = p;
        if let Some(d) = p.p.drop_cap.filter(|d| d.lines >= 2) {
            let text = p.text();
            let n = if d.word { text.chars().take_while(|c| !c.is_whitespace()).count() } else { d.chars.max(1) as usize };
            let cap: String = text.chars().take(n).collect();
            if n > 0 && n < p.len() && !cap.contains(OBJ) && !cap.contains(LINE_BREAK) {
                self.drop_cap_para(p, d, &cap, out);
                let mut rest = p.slice(n, p.len());
                rest.p.drop_cap = None;
                owned = rest;
                p = &owned;
            }
        }
        let mut ppr = String::new();
        if p.style != "Standard" {
            if let Some(id) = self.para_ids.get(&p.style) {
                ppr.push_str(&format!(r#"<w:pStyle w:val="{id}"/>"#));
            }
        }
        // Nummerierung
        let style_list = doc.styles.para_style_fmt(&p.style).list;
        let mut num: Option<(u32, u8)> = None;
        match &p.p.list {
            Some(l) if l.is_empty() => num = Some((0, 0)),
            other => {
                let name = other.clone().or(if style_list.is_empty() { None } else { Some(style_list) });
                if let Some(l) = name {
                    if let Some(id) = self.num_for_list(&l, p.restart, p.level) {
                        let base = self.base_num(&l);
                        if p.p.list.is_some() || p.level > 0 || p.restart > 0 || p.no_num || Some(id) != base {
                            num = Some((id, p.level.min(8)));
                        }
                        if p.no_num {
                            num = Some((0, 0));
                        }
                    }
                }
            }
        }
        ppr.push_str(&self.ppr_inner(&p.p, num, brk == Break::Page));
        if p.is_empty() && p.runs.first().is_some_and(|r| r.a.inl.is_none()) {
            let r = rpr_inner(&p.runs[0].a.p);
            if !r.is_empty() {
                ppr.push_str(&format!("<w:rPr>{r}</w:rPr>"));
            }
        }
        if let Some(s) = sect {
            ppr.push_str(s);
        }
        let mut content = String::new();
        if let Some(l) = self.lead_runs.take() {
            content.push_str(&l);
        }
        if brk == Break::Column {
            content.push_str(r#"<w:r><w:br w:type="column"/></w:r>"#);
        }
        let bm = if p.id != 0 && self.ref_paras.contains(&p.id) {
            let n = self.next_ann();
            content.push_str(&format!(r#"<w:bookmarkStart w:id="{n}" w:name="_RefP{}"/>"#, p.id));
            Some(n)
        } else {
            None
        };
        self.runs(p, &mut content);
        if let Some(n) = bm {
            content.push_str(&format!(r#"<w:bookmarkEnd w:id="{n}"/>"#));
        }
        if p.p.break_after.is_some_and(|b| b != Break::None) {
            self.pending_break = p.p.break_after.unwrap_or(Break::None);
        }
        let ppr = if ppr.is_empty() { String::new() } else { format!("<w:pPr>{ppr}</w:pPr>") };
        out.push_str(&format!("<w:p>{ppr}{content}</w:p>"));
    }

    // ------------------------------------------------------------ Läufe

    fn rev_attrs(&mut self, id: u32) -> String {
        let n = self.next_ann();
        let rev = self.doc.revs.iter().find(|r| r.id == id);
        let author = rev.map(|r| r.author.as_str()).filter(|a| !a.is_empty()).unwrap_or("Unbekannt");
        let date = rev.map(|r| r.time.as_str()).filter(|t| !t.is_empty()).map(|t| format!(r#" w:date="{}""#, esc(&w3c(t)))).unwrap_or_default();
        format!(r#"w:id="{n}" w:author="{}"{date}"#, esc(author))
    }

    /// `w:rPr` eines Laufs (Zeichenvorlage, direkte Formatierung, Formatänderung).
    fn rpr_for(&mut self, a: &Attr, link: bool) -> String {
        let mut s = String::new();
        let cs = if !a.cs.is_empty() {
            self.char_ids.get(&a.cs).cloned()
        } else if link {
            self.char_ids.get("Internetverknüpfung").cloned()
        } else {
            None
        };
        if let Some(id) = cs {
            s.push_str(&format!(r#"<w:rStyle w:val="{id}"/>"#));
        }
        s.push_str(&rpr_inner(&a.p));
        if a.fmt > 0 {
            let at = self.rev_attrs(a.fmt);
            s.push_str(&format!("<w:rPrChange {at}><w:rPr/></w:rPrChange>"));
        }
        if s.is_empty() {
            String::new()
        } else {
            format!("<w:rPr>{s}</w:rPr>")
        }
    }

    fn cmt_open(&self, c: u32, out: &mut String) {
        for w in self.cmt_word.get(&c).into_iter().flatten() {
            out.push_str(&format!(r#"<w:commentRangeStart w:id="{w}"/>"#));
        }
    }

    fn cmt_close(&self, c: u32, out: &mut String) {
        for w in self.cmt_word.get(&c).into_iter().flatten() {
            out.push_str(&format!(r#"<w:commentRangeEnd w:id="{w}"/><w:r><w:commentReference w:id="{w}"/></w:r>"#));
        }
    }

    /// Textstücke eines Absatzes: Links, Kommentarbereiche, Änderungen, Elemente.
    fn runs(&mut self, p: &Para, out: &mut String) {
        let mut cur_cmt = 0u32;
        let mut i = 0;
        while i < p.runs.len() {
            let r = &p.runs[i];
            let c = if self.cmt_word.contains_key(&r.a.cmt) { r.a.cmt } else { 0 };
            if c != cur_cmt {
                self.cmt_close(cur_cmt, out);
                self.cmt_open(c, out);
                cur_cmt = c;
            }
            let link = r.a.link.clone();
            let opened = if link.is_empty() { None } else { self.link_open(&link) };
            if let Some(tag) = opened {
                out.push_str(&tag);
                while i < p.runs.len() && p.runs[i].a.link == link && (if self.cmt_word.contains_key(&p.runs[i].a.cmt) { p.runs[i].a.cmt } else { 0 }) == cur_cmt {
                    self.one_run(&p.runs[i], out);
                    i += 1;
                }
                out.push_str("</w:hyperlink>");
            } else {
                self.one_run(r, out);
                i += 1;
            }
        }
        self.cmt_close(cur_cmt, out);
    }

    fn link_open(&mut self, link: &str) -> Option<String> {
        if let Some(a) = link.strip_prefix('#') {
            if a.starts_with('|') || a.is_empty() {
                return None;
            }
            let bm = self.bm_name(a);
            return Some(format!(r#"<w:hyperlink w:anchor="{}" w:history="1">"#, esc(&bm)));
        }
        let id = self.rels.add(&format!("{RT}hyperlink"), link, true);
        Some(format!(r#"<w:hyperlink r:id="{id}" w:history="1">"#))
    }

    fn one_run(&mut self, r: &Run, out: &mut String) {
        let a = &r.a;
        let rpr = self.rpr_for(a, !a.link.is_empty());
        let inner = match &a.inl {
            None => {
                let x = text_xml(&r.t, &rpr, a.del > 0);
                // Zeilenumbruch mit „Leeren“
                match a.p.break_clear {
                    Some(BreakClear::Left) => x.replace("<w:br/>", r#"<w:br w:type="textWrapping" w:clear="left"/>"#),
                    Some(BreakClear::Right) => x.replace("<w:br/>", r#"<w:br w:type="textWrapping" w:clear="right"/>"#),
                    Some(BreakClear::All) => x.replace("<w:br/>", r#"<w:br w:type="textWrapping" w:clear="all"/>"#),
                    _ => x,
                }
            }
            Some(inl) => self.inline(inl, a, &rpr),
        };
        if inner.is_empty() {
            return;
        }
        if a.del > 0 {
            let at = self.rev_attrs(a.del);
            out.push_str(&format!("<w:del {at}>{inner}</w:del>"));
        } else if a.ins > 0 {
            let at = self.rev_attrs(a.ins);
            out.push_str(&format!("<w:ins {at}>{inner}</w:ins>"));
        } else {
            out.push_str(&inner);
        }
    }

    fn inline(&mut self, inl: &Inline, a: &Attr, rpr: &str) -> String {
        match inl {
            Inline::Field(f) => {
                if a.del > 0 {
                    return text_xml(&self.field_result(f), rpr, true);
                }
                self.field(f, rpr)
            }
            Inline::Note(id) => self.note_ref(*id),
            Inline::Frame(id) => self.frame_run(*id, rpr),
            Inline::Bookmark(name) => {
                let bm = self.bm_name(name);
                let n = self.next_ann();
                let mut s = format!(r#"<w:bookmarkStart w:id="{n}" w:name="{}"/>"#, esc(&bm));
                if self.bm_with_end.contains(name) {
                    self.bm_ids.insert(name.clone(), n);
                } else {
                    s.push_str(&format!(r#"<w:bookmarkEnd w:id="{n}"/>"#));
                }
                s
            }
            Inline::BookmarkEnd(name) => match self.bm_ids.remove(name) {
                Some(n) => format!(r#"<w:bookmarkEnd w:id="{n}"/>"#),
                None => String::new(),
            },
            Inline::IndexMark { entry, key, key2, main, index, level } => {
                let instr = if index == "toc" {
                    format!("TC \"{}\" \\l {}", entry.replace('"', "'"), (*level).max(1))
                } else {
                    let mut e = String::new();
                    for k in [key, key2] {
                        if !k.is_empty() {
                            e.push_str(&k.replace(['"', ':'], "'"));
                            e.push(':');
                        }
                    }
                    e.push_str(&entry.replace('"', "'"));
                    let b = if *main { " \\b" } else { "" };
                    if index.is_empty() {
                        format!("XE \"{e}\"{b}")
                    } else {
                        format!("XE \"{e}\"{b} \\f \"{}\"", index.replace('"', "'"))
                    }
                };
                format!(
                    r#"<w:r><w:rPr><w:vanish/></w:rPr><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:instrText xml:space="preserve"> {} </w:instrText></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:fldChar w:fldCharType="end"/></w:r>"#,
                    esc(&instr)
                )
            }
            Inline::Comment(id) => {
                let mut s = String::new();
                self.cmt_open(*id, &mut s);
                self.cmt_close(*id, &mut s);
                s
            }
            Inline::Control(c) => self.control(c, rpr),
        }
    }

    fn note_ref(&mut self, id: u32) -> String {
        let doc = self.doc;
        let Some(n) = doc.notes.get(&id) else { return String::new() };
        let wid = match self.note_word.get(&id) {
            Some(w) => *w,
            None => {
                let k = self.notes.iter().filter(|x| x.2 == n.end).count() as u32 + 1;
                self.notes.push((id, k, n.end));
                self.note_word.insert(id, k);
                k
            }
        };
        let (anchor, tag) = if n.end { ("Endnotenanker", "endnoteReference") } else { ("Fußnotenanker", "footnoteReference") };
        let sty = self.char_ids.get(anchor).map(|s| format!(r#"<w:rPr><w:rStyle w:val="{s}"/></w:rPr>"#)).unwrap_or_default();
        let custom = if n.label.is_empty() { String::new() } else { r#" w:customMarkFollows="1""#.to_string() };
        let label = if n.label.is_empty() { String::new() } else { format!("<w:t>{}</w:t>", esc(&n.label)) };
        let run = format!(r#"<w:r>{sty}<w:{tag}{custom} w:id="{wid}"/>{label}</w:r>"#);
        if self.ref_notes.contains(&id) {
            let b = self.next_ann();
            format!(r#"<w:bookmarkStart w:id="{b}" w:name="_RefN{id}"/>{run}<w:bookmarkEnd w:id="{b}"/>"#)
        } else {
            run
        }
    }

    // ------------------------------------------------------------ Felder

    /// Angezeigter Text eines Felds (Zwischenergebnis in der Datei; andere Programme berechnen neu).
    fn field_result(&mut self, f: &Field) -> String {
        let m = &self.doc.meta;
        match f {
            Field::PageNumber { .. } | Field::PageCount => "1".into(),
            Field::Date { fixed, .. } | Field::Time { fixed, .. } => fixed.clone().unwrap_or_default(),
            Field::Info(i) => match i {
                Info::Title => m.title.clone(),
                Info::Subject => m.subject.clone(),
                Info::Keywords => m.keywords.clone(),
                Info::Description => m.description.clone(),
                Info::Author => m.author.clone(),
                Info::Created => m.created.clone(),
                Info::Modified => m.modified.clone(),
                Info::FileName => String::new(),
                _ => crate::ownwrite::fields::static_text(self.doc, f).unwrap_or_default(),
            },
            Field::Stat(_) => "1".into(),
            Field::Chapter { .. } => String::new(),
            Field::Ref { target, show } => match (target, show) {
                (_, RefShow::Page | RefShow::PageStyle) => "1".into(),
                (RefTarget::Bookmark(n), _) => self.bm_text.get(n).cloned().unwrap_or_default(),
                (RefTarget::Para(i), _) => self.para_text.get(i).cloned().unwrap_or_default(),
                (RefTarget::Note(_), _) => "1".into(),
            },
            Field::Seq { cat } => {
                let n = self.seq.entry(cat.clone()).or_insert(0);
                *n += 1;
                n.to_string()
            }
            Field::SetVar { value, show, .. } => if *show { value.clone() } else { String::new() },
            Field::GetVar { .. } => String::new(),
            Field::Input { text, .. } => text.clone(),
            Field::Placeholder { hint, .. } => hint.clone(),
            Field::Merge { name } => format!("«{name}»"),
            Field::Cite { source } => self.doc.sources.iter().find(|s| s.id == *source).map(|s| format!("({})", s.key)).unwrap_or_default(),
            Field::Formula { .. } => String::new(),
            f => crate::ownwrite::fields::static_text(self.doc, f).unwrap_or_default(),
        }
    }

    fn field(&mut self, f: &Field, rpr: &str) -> String {
        let res = self.field_result(f);
        match f {
            Field::PageNumber { offset } if *offset != 0 => {
                // { = { PAGE } + n }
                let r = |inner: &str| format!("<w:r>{rpr}{inner}</w:r>");
                let mut o = r(r#"<w:fldChar w:fldCharType="begin"/>"#);
                o.push_str(&r(r#"<w:instrText xml:space="preserve"> = </w:instrText>"#));
                o.push_str(&fld(rpr, "PAGE", "1"));
                o.push_str(&r(&format!(r#"<w:instrText xml:space="preserve"> {}{} </w:instrText>"#, if *offset >= 0 { "+ " } else { "- " }, offset.unsigned_abs())));
                o.push_str(&r(r#"<w:fldChar w:fldCharType="separate"/>"#));
                o.push_str(&text_xml("1", rpr, false));
                o.push_str(&r(r#"<w:fldChar w:fldCharType="end"/>"#));
                o
            }
            Field::PageNumber { .. } => fld(rpr, "PAGE", &res),
            Field::PageCount => fld(rpr, "NUMPAGES", &res),
            Field::Date { fixed: Some(v), .. } | Field::Time { fixed: Some(v), .. } => text_xml(v, rpr, false),
            Field::Date { fmt, .. } => fld(rpr, &format!("DATE \\@ \"{}\"", fmt_to_word(if fmt.is_empty() { "TT.MM.JJJJ" } else { fmt }, false)), &res),
            Field::Time { fmt, .. } => fld(rpr, &format!("TIME \\@ \"{}\"", fmt_to_word(if fmt.is_empty() { "HH:MM" } else { fmt }, true)), &res),
            Field::Info(i) => {
                let k = match i {
                    Info::Title => "TITLE",
                    Info::Subject => "SUBJECT",
                    Info::Keywords => "KEYWORDS",
                    Info::Description => "COMMENTS",
                    Info::Author => "AUTHOR",
                    Info::Created => "CREATEDATE \\@ \"dd.MM.yyyy\"",
                    Info::Modified => "SAVEDATE \\@ \"dd.MM.yyyy\"",
                    Info::FileName => "FILENAME",
                    Info::EditTime => "EDITTIME",
                    Info::Printed => "PRINTDATE \\@ \"dd.MM.yyyy\"",
                    Info::Revision => "REVNUM",
                    Info::Template => "TEMPLATE",
                };
                fld(rpr, k, &res)
            }
            Field::Stat(s) => match s {
                Stat::Pages => fld(rpr, "NUMPAGES", "1"),
                Stat::Words => fld(rpr, "NUMWORDS", "1"),
                Stat::Chars => fld(rpr, "NUMCHARS", "1"),
                Stat::Paras => fld(rpr, "DOCPROPERTY Paragraphs", "1"),
                Stat::Tables | Stat::Images => text_xml("0", rpr, false),
            },
            Field::Chapter { level, show } => {
                let sty = format!("STYLEREF \"heading {}\"", (*level).clamp(1, 9));
                match show {
                    ChapterShow::Name => fld(rpr, &sty, &res),
                    ChapterShow::Number => fld(rpr, &format!("{sty} \\n"), &res),
                    ChapterShow::Both => format!("{}{}{}", fld(rpr, &format!("{sty} \\n"), ""), text_xml(" ", rpr, false), fld(rpr, &sty, "")),
                }
            }
            Field::Ref { target, show } => {
                let bm = match target {
                    RefTarget::Bookmark(n) => self.bm_name(n),
                    RefTarget::Para(i) => format!("_RefP{i}"),
                    RefTarget::Note(i) => format!("_RefN{i}"),
                };
                let instr = match (target, show) {
                    (_, RefShow::Page) => format!("PAGEREF {bm} \\h \\# \"0\""),
                    (_, RefShow::PageStyle) => format!("PAGEREF {bm} \\h"),
                    (RefTarget::Note(_), _) => format!("NOTEREF {bm} \\h"),
                    (_, RefShow::Number) => format!("REF {bm} \\r \\h"),
                    (_, RefShow::NumberNoContext) => format!("REF {bm} \\n \\h"),
                    (_, RefShow::NumberFull) => format!("REF {bm} \\w \\h"),
                    (_, RefShow::AboveBelow) => format!("REF {bm} \\p"),
                    _ => format!("REF {bm} \\h"),
                };
                fld(rpr, &instr, &res)
            }
            Field::Seq { cat } => fld(rpr, &format!("SEQ {} \\* ARABIC", quote_arg(cat)), &res),
            Field::SetVar { name, value, show, .. } => {
                let mut o = fld(rpr, &format!("SET {} \"{}\"", bookmark_name(name), value.replace('"', "'")), "");
                if *show {
                    o.push_str(&text_xml(value, rpr, false));
                }
                o
            }
            Field::GetVar { name, .. } => fld(rpr, &format!("REF {}", bookmark_name(name)), &res),
            Field::Input { hint, text, .. } => fld(rpr, &format!("FILLIN \"{}\" \\d \"{}\"", hint.replace('"', "'"), text.replace('"', "'")), &res),
            Field::Placeholder { hint, .. } => fld(rpr, "MACROBUTTON NoMacro", hint),
            Field::Merge { name } => fld(rpr, &format!("MERGEFIELD {}", quote_arg(name)), &res),
            Field::Cite { source } => {
                let key = self.doc.sources.iter().find(|s| s.id == *source).map(|s| s.key.clone()).unwrap_or_default();
                fld(rpr, &format!("CITATION {} \\l 1031", quote_arg(&key)), &res)
            }
            Field::Formula { expr, .. } => fld(rpr, &format!("= {}", formula_to_word(expr)), &res),
            Field::Hidden { text, .. } => {
                if res.is_empty() {
                    text_xml(text, "<w:rPr><w:vanish/></w:rPr>", false)
                } else {
                    text_xml(text, rpr, false)
                }
            }
            Field::Cond { cond, then, other } => {
                fld(rpr, &format!("IF {} \"{}\" \"{}\"", cond.replace('"', "'"), then.replace('"', "'"), other.replace('"', "'")), &res)
            }
            Field::CustomInfo { name } => fld(rpr, &format!("DOCPROPERTY {}", quote_arg(name)), &res),
            Field::User { name } => fld(rpr, &format!("DOCVARIABLE {}", quote_arg(name)), &res),
            Field::RecordNumber => fld(rpr, "MERGEREC", &res),
            Field::NextRecord { cond } if cond.trim().is_empty() => fld(rpr, "NEXT", ""),
            Field::NextRecord { cond } => fld(rpr, &format!("NEXTIF {}", cond.replace('"', "'")), ""),
            Field::AnyRecord { .. } | Field::HiddenPara { .. } | Field::PageVarSet { .. } => String::new(),
            _ => text_xml(&res, rpr, false),
        }
    }

    // ------------------------------------------------------------ Steuerelemente

    /// Altes Formularfeld (FORMTEXT, FORMCHECKBOX, FORMDROPDOWN) als komplexes Feld mit `w:ffData`.
    fn legacy_control(&self, c: &Control, rpr: &str) -> Option<String> {
        let (cmd, data, shown) = match c.kind {
            ControlKind::Check => {
                let on = matches!(c.value.as_str(), "1" | "true" | "ja");
                let init = matches!(c.init.as_str(), "1" | "true" | "ja");
                ("FORMCHECKBOX", format!(r#"<w:checkBox><w:sizeAuto/><w:default w:val="{}"/><w:checked w:val="{}"/></w:checkBox>"#, init as u8, on as u8), String::new())
            }
            ControlKind::List | ControlKind::Combo => {
                let sel = c.items.iter().position(|i| *i == c.value).unwrap_or(0);
                let mut d = format!(r#"<w:ddList><w:result w:val="{sel}"/>"#);
                for it in &c.items {
                    d.push_str(&format!(r#"<w:listEntry w:val="{}"/>"#, esc(it)));
                }
                d.push_str("</w:ddList>");
                ("FORMDROPDOWN", d, c.items.get(sel).cloned().unwrap_or_default())
            }
            ControlKind::Text | ControlKind::Rich | ControlKind::Number | ControlKind::Date | ControlKind::Time | ControlKind::Currency | ControlKind::Formatted | ControlKind::Pattern => {
                let def = if c.init.is_empty() { String::new() } else { format!(r#"<w:default w:val="{}"/>"#, esc(&c.init)) };
                ("FORMTEXT", format!("<w:textInput>{def}</w:textInput>"), if c.value.is_empty() { "\u{2002}".repeat(5) } else { c.value.clone() })
            }
            _ => return None,
        };
        let name = if c.name.is_empty() { String::new() } else { format!(r#"<w:name w:val="{}"/>"#, esc(&c.name)) };
        let help = if c.help.is_empty() { String::new() } else { format!(r#"<w:helpText w:type="text" w:val="{}"/>"#, esc(&c.help)) };
        let enabled = if c.readonly { r#"<w:enabled w:val="0"/>"# } else { "<w:enabled/>" };
        let mut out = format!(r#"<w:r>{rpr}<w:fldChar w:fldCharType="begin"><w:ffData>{name}{enabled}<w:calcOnExit w:val="0"/>{help}{data}</w:ffData></w:fldChar></w:r>"#);
        out.push_str(&format!(r#"<w:r>{rpr}<w:instrText xml:space="preserve"> {cmd} </w:instrText></w:r><w:r>{rpr}<w:fldChar w:fldCharType="separate"/></w:r>"#));
        out.push_str(&text_xml(&shown, rpr, false));
        out.push_str(&format!(r#"<w:r>{rpr}<w:fldChar w:fldCharType="end"/></w:r>"#));
        Some(out)
    }

    fn control(&mut self, c: &Control, rpr: &str) -> String {
        if c.legacy {
            if let Some(x) = self.legacy_control(c, rpr) {
                return x;
            }
        }
        self.sdt += 1;
        let id = self.sdt;
        let mut pr = String::new();
        if !c.label.is_empty() {
            pr.push_str(&format!(r#"<w:alias w:val="{}"/>"#, esc(&c.label)));
        }
        if !c.name.is_empty() {
            pr.push_str(&format!(r#"<w:tag w:val="{}"/>"#, esc(&c.name)));
        }
        pr.push_str(&format!(r#"<w:id w:val="{id}"/>"#));
        if c.readonly {
            pr.push_str(r#"<w:lock w:val="sdtContentLocked"/>"#);
        }
        let content;
        match c.kind {
            ControlKind::Label => return text_xml(if c.value.is_empty() { &c.label } else { &c.value }, rpr, false),
            ControlKind::Check => {
                let on = matches!(c.value.as_str(), "1" | "true" | "ja");
                pr.push_str(&format!(r#"<w14:checkbox><w14:checked w14:val="{}"/><w14:checkedState w14:val="2612" w14:font="MS Gothic"/><w14:uncheckedState w14:val="2610" w14:font="MS Gothic"/></w14:checkbox>"#, if on { 1 } else { 0 }));
                content = text_xml(if on { "\u{2612}" } else { "\u{2610}" }, rpr, false);
            }
            ControlKind::List | ControlKind::Combo => {
                let tag = if c.kind == ControlKind::List { "dropDownList" } else { "comboBox" };
                pr.push_str(&format!("<w:{tag}>"));
                for it in &c.items {
                    pr.push_str(&format!(r#"<w:listItem w:displayText="{0}" w:value="{0}"/>"#, esc(it)));
                }
                pr.push_str(&format!("</w:{tag}>"));
                content = text_xml(&c.value, rpr, false);
            }
            ControlKind::Date => {
                pr.push_str(r#"<w:date><w:dateFormat w:val="dd.MM.yyyy"/><w:lid w:val="de-DE"/><w:storeMappedDataAs w:val="dateTime"/><w:calendar w:val="gregorian"/></w:date>"#);
                content = text_xml(&c.value, rpr, false);
            }
            ControlKind::Rich => {
                pr.push_str(r#"<w:text w:multiLine="1"/>"#);
                content = text_xml(&c.value, rpr, false);
            }
            ControlKind::Group => return text_xml(&c.label, rpr, false),
            _ => {
                pr.push_str("<w:text/>");
                content = text_xml(&c.value, rpr, false);
            }
        }
        let content = if content.is_empty() { format!("<w:r>{rpr}<w:t xml:space=\"preserve\"> </w:t></w:r>") } else { content };
        format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>")
    }

    // ------------------------------------------------------------ Rahmen und Bilder

    fn add_media(&mut self, key: &str) -> Option<String> {
        let path = match self.media_of.get(key) {
            Some(p) => p.clone(),
            None => {
                let bytes = self.imgs.get(key)?;
                let (data, ext) = media_bytes(bytes);
                let name = format!("image{}.{ext}", self.media.len() + 1);
                self.media.push((name.clone(), data));
                self.media_of.insert(key.to_string(), name.clone());
                name
            }
        };
        Some(self.rels.add(&format!("{RT}image"), &format!("media/{path}"), false))
    }

    fn add_media_png(&mut self, data: Vec<u8>) -> String {
        let name = format!("image{}.png", self.media.len() + 1);
        self.media.push((name.clone(), data));
        self.rels.add(&format!("{RT}image"), &format!("media/{name}"), false)
    }

    fn xfrm(fr: &Frame, flip: bool) -> String {
        let mut a = String::new();
        if fr.rot.abs() > 0.01 {
            a.push_str(&format!(r#" rot="{}""#, (((fr.rot % 360.0) + 360.0) % 360.0 * 60000.0).round() as i64));
        }
        if flip {
            if let FrameKind::Image(im) = &fr.kind {
                if im.flip_h {
                    a.push_str(r#" flipH="1""#);
                }
                if im.flip_v {
                    a.push_str(r#" flipV="1""#);
                }
            }
        }
        format!(r#"<a:xfrm{a}><a:off x="0" y="0"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#, emu(fr.w.max(1.0)), emu(fr.h.max(1.0)))
    }

    fn border_line(fr: &Frame) -> String {
        let b = &fr.borders;
        for bd in [&b.t, &b.l, &b.b, &b.r] {
            if bd.visible() {
                return ln_xml(bd.color, bd.w, bd.style);
            }
        }
        String::new()
    }

    fn pic_graphic(&mut self, fr: &Frame, rid: &str, n: u32, name: &str, crop: [f32; 4]) -> String {
        let src = if crop.iter().any(|c| c.abs() > 1e-4) { format!(r#"<a:srcRect l="{}" t="{}" r="{}" b="{}"/>"#, (crop[0] * 100000.0).round() as i64, (crop[1] * 100000.0).round() as i64, (crop[2] * 100000.0).round() as i64, (crop[3] * 100000.0).round() as i64) } else { String::new() };
        format!(
            r#"<a:graphic><a:graphicData uri="{URI_PIC}"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="{}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/>{src}<a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>{}</pic:spPr></pic:pic></a:graphicData></a:graphic>"#,
            esc(name),
            Self::xfrm(fr, true),
            Self::border_line(fr)
        )
    }

    /// `link`: verkettete Textfelder – (Kennung der Kette, Stelle); Stelle 0 trägt den Text, die übrigen verweisen darauf.
    #[allow(clippy::too_many_arguments)]
    fn wsp(&mut self, fr: &Frame, prst: &str, fill: u32, line: &str, story: u32, txbox: bool, ncols: u8, link: Option<(u32, u32)>) -> String {
        let fillx = if fr.fill.is_set() && !fr.fill.is_empty() {
            fill_dml(&fr.fill, fr.opacity)
        } else if (fill >> 24) == 0 {
            "<a:noFill/>".to_string()
        } else {
            solid(fill, fr.opacity)
        };
        let txt = if let Some((lid, seq)) = link.filter(|l| l.1 > 0) {
            format!(r#"<wps:linkedTxbx id="{lid}" seq="{seq}"/>"#)
        } else if story != 0 {
            let mut inner = String::new();
            self.story_blocks(story, &mut inner);
            let idattr = link.map(|(lid, _)| format!(r#" id="{lid}""#)).unwrap_or_default();
            format!("<wps:txbx{idattr}><w:txbxContent>{inner}</w:txbxContent></wps:txbx>")
        } else {
            String::new()
        };
        let pad = fr.borders.pad;
        let fit = if fr.auto_h { "<a:spAutoFit/>" } else { "<a:noAutofit/>" };
        let cols = if ncols > 1 { format!(r#" numCol="{ncols}""#) } else { String::new() };
        format!(
            r#"<a:graphic><a:graphicData uri="{URI_WPS}"><wps:wsp><wps:cNvSpPr{}/><wps:spPr>{}<a:prstGeom prst="{prst}"><a:avLst/></a:prstGeom>{fillx}{line}</wps:spPr>{txt}<wps:bodyPr rot="0" vert="horz" wrap="square" lIns="{}" tIns="{}" rIns="{}" bIns="{}"{cols} anchor="t" anchorCtr="0">{fit}</wps:bodyPr></wps:wsp></a:graphicData></a:graphic>"#,
            if txbox { r#" txBox="1""# } else { "" },
            Self::xfrm(fr, false),
            emu(pad[0]),
            emu(pad[2]),
            emu(pad[1]),
            emu(pad[3])
        )
    }

    /// Einfügebereich der Zeichnung: eingebettet oder verankert (Position, Umlauf, Abstand).
    fn wrap_drawing(&self, fr: &Frame, n: u32, name: &str, graphic: &str) -> String {
        let cx = emu(fr.w.max(1.0));
        let cy = emu(fr.h.max(1.0));
        let descr = if fr.alt.is_empty() { String::new() } else { format!(r#" descr="{}""#, esc(&fr.alt)) };
        let title = if fr.title.is_empty() { String::new() } else { format!(r#" title="{}""#, esc(&fr.title)) };
        let link = self.hlink.as_ref().map(|r| format!(r#"<a:hlinkClick r:id="{r}"/>"#)).unwrap_or_default();
        let docpr = if link.is_empty() { format!(r#"<wp:docPr id="{n}" name="{}"{descr}{title}/><wp:cNvGraphicFramePr/>"#, esc(name)) } else { format!(r#"<wp:docPr id="{n}" name="{}"{descr}{title}>{link}</wp:docPr><wp:cNvGraphicFramePr/>"#, esc(name)) };
        if fr.anchor == Anchor::AsChar {
            return format!(r#"<w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{docpr}{graphic}</wp:inline></w:drawing>"#);
        }
        let hrel = match fr.hrel {
            RelTo::Para => "column",
            RelTo::PageText => "margin",
            RelTo::Page => "page",
            RelTo::Char => "character",
        };
        let vrel = match fr.vrel {
            RelTo::Para => "paragraph",
            RelTo::PageText => "margin",
            RelTo::Page => "page",
            RelTo::Char => "line",
        };
        let h = match fr.halign {
            HAlign::Left => "<wp:align>left</wp:align>".to_string(),
            HAlign::Center => "<wp:align>center</wp:align>".to_string(),
            HAlign::Right => "<wp:align>right</wp:align>".to_string(),
            HAlign::From => format!("<wp:posOffset>{}</wp:posOffset>", emu(fr.x)),
        };
        let v = match fr.valign {
            VAlignF::Top => "<wp:align>top</wp:align>".to_string(),
            VAlignF::Center => "<wp:align>center</wp:align>".to_string(),
            VAlignF::Bottom => "<wp:align>bottom</wp:align>".to_string(),
            VAlignF::From => format!("<wp:posOffset>{}</wp:posOffset>", emu(fr.y)),
        };
        let wrap = match fr.wrap {
            Wrap::None => "<wp:wrapTopAndBottom/>".to_string(),
            Wrap::Before => r#"<wp:wrapSquare wrapText="left"/>"#.to_string(),
            Wrap::After => r#"<wp:wrapSquare wrapText="right"/>"#.to_string(),
            Wrap::Parallel => r#"<wp:wrapSquare wrapText="bothSides"/>"#.to_string(),
            Wrap::Optimal => r#"<wp:wrapSquare wrapText="largest"/>"#.to_string(),
            Wrap::Through => "<wp:wrapNone/>".to_string(),
        };
        let behind = fr.behind && fr.wrap == Wrap::Through;
        let m = fr.margin;
        format!(
            r#"<w:drawing><wp:anchor distT="{}" distB="{}" distL="{}" distR="{}" simplePos="0" relativeHeight="{}" behindDoc="{}" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="{hrel}">{h}</wp:positionH><wp:positionV relativeFrom="{vrel}">{v}</wp:positionV><wp:extent cx="{cx}" cy="{cy}"/><wp:effectExtent l="0" t="0" r="0" b="0"/>{wrap}{docpr}{graphic}</wp:anchor></w:drawing>"#,
            emu(m[2]),
            emu(m[3]),
            emu(m[0]),
            emu(m[1]),
            251_658_240i64 + fr.z.max(0) as i64,
            if behind { 1 } else { 0 }
        )
    }

    /// Ein Rahmen als Lauf mit `w:drawing`.
    pub(super) fn frame_run(&mut self, id: u32, rpr: &str) -> String {
        let doc = self.doc;
        let Some(fr) = doc.frames.get(&id) else { return String::new() };
        if self.depth >= MAX_DEPTH {
            return String::new();
        }
        self.docpr += 1;
        let n = self.docpr;
        let mut name = if fr.name.is_empty() { format!("{} {n}", fr.label()) } else { fr.name.clone() };
        self.hlink = None;
        if let FrameKind::Media { .. } | FrameKind::Sheet { .. } = &fr.kind {
            // Bild mit eigenen Daten: Die Daten stehen in der Begleitdatei, das Bild trägt die Kennung.
            let tag = format!("OWOBJ{n}");
            let mut kind = fr.kind.clone();
            if let FrameKind::Media { file, src, mime, name: mname, .. } = &mut kind {
                if !file.is_empty() {
                    if let Some(b) = self.imgs.get(file.as_str()) {
                        let ext = crate::ownwrite::media::ext_of_name(mname);
                        let path = format!("customXml/medien/m{}.{ext}", self.extra_parts.len() + 1);
                        self.extra_parts.push((path.clone(), mime.clone(), b.clone()));
                        *file = path;
                    } else {
                        file.clear();
                    }
                } else if !src.is_empty() {
                    // verknüpfte Datei: Bild mit Link
                    self.hlink = Some(self.rels.add(&format!("{RT}hyperlink"), src, true));
                }
            }
            self.owobj.push(serde_json::json!({ "id": tag, "name": fr.name, "kind": kind }));
            name = tag;
        }
        let graphic = match &fr.kind {
            FrameKind::Image(im) => match self.add_media(&im.file) {
                Some(rid) => self.pic_graphic(fr, &rid, n, &name, im.crop),
                None => self.placeholder(fr),
            },
            FrameKind::Text { story, cols } => {
                let line = Self::border_line(fr);
                // Verkettung: Kennung = Nummer der Kette (Kopfrahmen), Stelle in der Kette
                let head = crate::ownwrite::frames::chain_head(doc, id);
                let chain = crate::ownwrite::frames::chain_of(doc, head);
                let link = if chain.len() > 1 { chain.iter().position(|x| *x == id).map(|k| ((head % 8_000_000).max(1), k as u32)) } else { None };
                self.wsp(fr, "rect", fr.bg, &line, *story, true, cols.n, link)
            }
            FrameKind::Shape { shape, fill, stroke, sw, story } => {
                let line = ln_xml(*stroke, *sw, BorderStyle::Solid);
                self.wsp(fr, prst_of(*shape), *fill, &line, *story, *story != 0, 1, None)
            }
            FrameKind::Chart { kind, title, data, legend } => {
                let (kind, title, legend) = (*kind, title.clone(), *legend);
                let opts = fr.chart.clone();
                let d2 = data.clone();
                let rid = self.add_chart(|wd| super::wnative::chart_xml(kind, &title, &d2, legend, &opts, wd), super::wnative::chart_xlsx(data));
                format!(r#"<a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="{rid}"/></a:graphicData></a:graphic>"#)
            }
            FrameKind::Formula { src } => {
                if let Some(m) = super::wnative::formula_omml(src) {
                    if fr.anchor == Anchor::AsChar {
                        return m;
                    }
                    // verankerte Formel: durchsichtiges Textfeld mit `m:oMathPara`, damit Word sie nativ bearbeiten kann
                    let g = self.wsp(fr, "rect", 0, r#"<a:ln><a:noFill/></a:ln>"#, 0, true, 1, None);
                    let txt = format!(r#"<wps:txbx><w:txbxContent><w:p><w:pPr><w:jc w:val="center"/></w:pPr><m:oMathPara>{m}</m:oMathPara></w:p></w:txbxContent></wps:txbx>"#);
                    let graphic = g.replacen("<wps:bodyPr", &format!("{txt}<wps:bodyPr"), 1);
                    let d = self.wrap_drawing(fr, n, &name, &graphic);
                    return format!("<w:r>{rpr}{d}</w:r>");
                }
                match super::object_png(doc, fr, self.imgs) {
                    Some(png) => {
                        let rid = self.add_media_png(png);
                        self.pic_graphic(fr, &rid, n, &name, [0.0; 4])
                    }
                    None => self.placeholder(fr),
                }
            }
            FrameKind::Fontwork { text, font, fill, stroke, curve } if !text.trim().is_empty() => self.wordart(fr, text, font, *fill, *stroke, *curve),
            _ => match super::object_png(doc, fr, self.imgs) {
                Some(png) => {
                    let rid = self.add_media_png(png);
                    self.pic_graphic(fr, &rid, n, &name, [0.0; 4])
                }
                None => self.placeholder(fr),
            },
        };
        let d = self.wrap_drawing(fr, n, &name, &graphic);
        format!("<w:r>{rpr}{d}</w:r>")
    }

    /// Schriftgrafik als WordArt: Textfeld mit Textverformung (`a:prstTxWarp`), Füllung und Umriss als `w14:textFill`/`w14:textOutline`.
    fn wordart(&mut self, fr: &Frame, text: &str, font: &str, fill: u32, stroke: u32, curve: f32) -> String {
        let (prst, adj) = super::wnative::warp_of(curve);
        let fnt = if font.trim().is_empty() { String::new() } else { format!(r#"<w:rFonts w:ascii="{0}" w:hAnsi="{0}" w:cs="{0}"/>"#, esc(&super::write::font_word(font))) };
        let col = |c: u32| format!(r#"<w14:solidFill><w14:srgbClr w14:val="{}"/></w14:solidFill>"#, hex6(c));
        let outline = if (stroke >> 24) != 0 { format!(r#"<w14:textOutline w14:w="12700" w14:cap="flat" w14:cmpd="sng" w14:algn="ctr">{}<w14:prstDash w14:val="solid"/><w14:round/></w14:textOutline>"#, col(stroke)) } else { String::new() };
        let filx = if (fill >> 24) != 0 { format!("<w14:textFill>{}</w14:textFill>", col(fill)) } else { String::new() };
        let rpr = format!(r#"<w:rPr>{fnt}<w:b/><w:sz w:val="72"/><w:szCs w:val="72"/>{outline}{filx}</w:rPr>"#);
        let mut paras = String::new();
        for l in text.split('\n') {
            paras.push_str(&format!(r#"<w:p><w:pPr><w:jc w:val="center"/></w:pPr><w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r></w:p>"#, esc(l)));
        }
        let gd = if adj > 0 { format!(r#"<a:gd name="adj" fmla="val {adj}"/>"#) } else { String::new() };
        format!(
            r#"<a:graphic><a:graphicData uri="{URI_WPS}"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></wps:spPr><wps:txbx><w:txbxContent>{paras}</w:txbxContent></wps:txbx><wps:bodyPr rot="0" vert="horz" wrap="none" lIns="0" tIns="0" rIns="0" bIns="0" anchor="ctr" anchorCtr="0" fromWordArt="1"><a:prstTxWarp prst="{prst}"><a:avLst>{gd}</a:avLst></a:prstTxWarp><a:noAutofit/></wps:bodyPr></wps:wsp></a:graphicData></a:graphic>"#,
            Self::xfrm(fr, false)
        )
    }

    /// Graues Rechteck für Objekte ohne Bild.
    fn placeholder(&mut self, fr: &Frame) -> String {
        self.wsp(fr, "rect", 0xFFD9D9D9, &ln_xml(0xFF808080, 0.75, BorderStyle::Solid), 0, false, 1, None)
    }

    // ------------------------------------------------------------ Tabellen

    /// Füllfarbe aus der Tabellenvorlage für Zeile `r` (0 = keine).
    fn style_bg(&self, t: &Table, r: usize) -> u32 {
        let Some(ts) = self.doc.styles.table_style(&t.p.style) else { return 0 };
        let hr = (t.p.header_rows as usize).max(1);
        if r < hr {
            return ts.head.bg;
        }
        if (r - hr) % 2 == 1 {
            if let Some(e) = &ts.even {
                return e.bg;
            }
        }
        ts.body.bg
    }

    /// Tabelle als `w:tbl`.
    pub(super) fn table(&mut self, t: &Table, suppress: bool, out: &mut String) {
        let doc = self.doc;
        let nc = t.cols.len();
        if nc == 0 || t.rows.is_empty() || self.depth >= MAX_DEPTH {
            out.push_str("<w:p/>");
            return;
        }
        if !suppress && t.p.break_before != Break::None {
            self.pending_break = t.p.break_before;
        }
        self.depth += 1;
        let total: i64 = t.cols.iter().map(|c| tw(*c)).sum();
        let mut pr = format!(r#"<w:tblW w:w="{total}" w:type="dxa"/>"#);
        match t.p.align {
            TableAlign::Center => pr.push_str(r#"<w:jc w:val="center"/>"#),
            TableAlign::Right => pr.push_str(r#"<w:jc w:val="right"/>"#),
            TableAlign::Left => pr.push_str(r#"<w:jc w:val="left"/>"#),
            _ => {}
        }
        if matches!(t.p.align, TableAlign::FromLeft | TableAlign::Manual) && t.p.margin_l != 0.0 {
            pr.push_str(&format!(r#"<w:tblInd w:w="{}" w:type="dxa"/>"#, tw(t.p.margin_l)));
        }
        pr.push_str(r#"<w:tblBorders><w:top w:val="nil"/><w:left w:val="nil"/><w:bottom w:val="nil"/><w:right w:val="nil"/><w:insideH w:val="nil"/><w:insideV w:val="nil"/></w:tblBorders>"#);
        if (t.p.bg >> 24) != 0 {
            pr.push_str(&format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex6(t.p.bg)));
        }
        let pad = t.rows.first().and_then(|r| r.cells.first()).map(|c| c.p.pad).unwrap_or([5.4, 5.4, 0.0, 0.0]);
        pr.push_str(&format!(r#"<w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="{}" w:type="dxa"/><w:left w:w="{}" w:type="dxa"/><w:bottom w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tblCellMar>"#, tw(pad[2]), tw(pad[0]), tw(pad[3]), tw(pad[1])));
        let hr = t.p.header_rows > 0;
        pr.push_str(&format!(r#"<w:tblLook w:val="{}" w:firstRow="{}" w:lastRow="0" w:firstColumn="0" w:lastColumn="0" w:noHBand="1" w:noVBand="1"/>"#, if hr { "0620" } else { "0600" }, if hr { 1 } else { 0 }));
        if !t.p.name.is_empty() {
            pr.push_str(&format!(r#"<w:tblCaption w:val="{}"/>"#, esc(&t.p.name)));
        }
        out.push_str(&format!("<w:tbl><w:tblPr>{pr}</w:tblPr><w:tblGrid>"));
        for c in &t.cols {
            out.push_str(&format!(r#"<w:gridCol w:w="{}"/>"#, tw(*c)));
        }
        out.push_str("</w:tblGrid>");
        for (r, row) in t.rows.iter().enumerate() {
            out.push_str("<w:tr>");
            let mut trpr = String::new();
            if row.no_split {
                trpr.push_str("<w:cantSplit/>");
            }
            match row.h {
                RowHeight::AtLeast(h) => trpr.push_str(&format!(r#"<w:trHeight w:val="{}" w:hRule="atLeast"/>"#, tw(h))),
                RowHeight::Fixed(h) => trpr.push_str(&format!(r#"<w:trHeight w:val="{}" w:hRule="exact"/>"#, tw(h))),
                RowHeight::Auto => {}
            }
            if r < t.p.header_rows as usize {
                trpr.push_str("<w:tblHeader/>");
            }
            if !trpr.is_empty() {
                out.push_str(&format!("<w:trPr>{trpr}</w:trPr>"));
            }
            for c in 0..nc {
                let Some(cell) = row.cells.get(c) else { continue };
                let (or, oc) = if cell.covered { t.origin(r, c) } else { (r, c) };
                let resolved = (or, oc) != (r, c);
                if cell.covered && resolved && (or == r || oc != c) {
                    continue;
                }
                let origin = if cell.covered && resolved { t.cell(or, oc).unwrap_or(cell) } else { cell };
                let cs = (origin.cs as usize).clamp(1, nc - c);
                let w: i64 = t.cols[c..c + cs].iter().map(|x| tw(*x)).sum();
                let mut tc = format!(r#"<w:tcW w:w="{w}" w:type="dxa"/>"#);
                if cs > 1 {
                    tc.push_str(&format!(r#"<w:gridSpan w:val="{cs}"/>"#));
                }
                let continuation = cell.covered && resolved;
                if continuation {
                    tc.push_str("<w:vMerge/>");
                } else if cell.rs > 1 && r + 1 < t.rows.len() {
                    tc.push_str(r#"<w:vMerge w:val="restart"/>"#);
                }
                let cp = &origin.p;
                tc.push_str("<w:tcBorders>");
                for (n, b) in [("top", &cp.t), ("left", &cp.l), ("bottom", &cp.b), ("right", &cp.r)] {
                    tc.push_str(&format!("<w:{n} {}/>", border_attrs(b, 0.0, false)));
                }
                tc.push_str("</w:tcBorders>");
                let bg = if (cp.bg >> 24) != 0 {
                    cp.bg
                } else if (row.bg >> 24) != 0 {
                    row.bg
                } else {
                    self.style_bg(t, r)
                };
                if cp.fill.is_set() {
                    let (v, fg, bgc) = fill_to_shd(&cp.fill);
                    tc.push_str(&format!(r#"<w:shd w:val="{v}" w:color="{fg}" w:fill="{bgc}"/>"#));
                } else if (bg >> 24) != 0 {
                    tc.push_str(&format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, hex6(bg)));
                }
                tc.push_str(&format!(r#"<w:tcMar><w:top w:w="{}" w:type="dxa"/><w:left w:w="{}" w:type="dxa"/><w:bottom w:w="{}" w:type="dxa"/><w:right w:w="{}" w:type="dxa"/></w:tcMar>"#, tw(cp.pad[2]), tw(cp.pad[0]), tw(cp.pad[3]), tw(cp.pad[1])));
                match cp.valign {
                    VAlign::Center => tc.push_str(r#"<w:vAlign w:val="center"/>"#),
                    VAlign::Bottom => tc.push_str(r#"<w:vAlign w:val="bottom"/>"#),
                    VAlign::Top => {}
                }
                match cp.rot {
                    90 => tc.push_str(r#"<w:textDirection w:val="btLr"/>"#),
                    270 => tc.push_str(r#"<w:textDirection w:val="tbRl"/>"#),
                    _ => {}
                }
                out.push_str(&format!("<w:tc><w:tcPr>{tc}</w:tcPr>"));
                if continuation {
                    out.push_str("<w:p/>");
                } else if cp.formula.trim_start().starts_with('=') {
                    let st = doc.story(cell.story);
                    let first = st.blocks.iter().find_map(Block::as_para);
                    let text = first.map(|p| p.text().replace(OBJ, "")).unwrap_or_default();
                    let sid = first.and_then(|p| self.para_ids.get(&p.style).filter(|_| p.style != "Standard").cloned()).map(|i| format!(r#"<w:pPr><w:pStyle w:val="{i}"/></w:pPr>"#)).unwrap_or_default();
                    out.push_str(&format!("<w:p>{sid}{}</w:p>", fld("", &format!("= {}", formula_to_word(cp.formula.trim())), &text)));
                } else {
                    self.story_blocks(cell.story, out);
                }
                out.push_str("</w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        self.depth -= 1;
    }
}
