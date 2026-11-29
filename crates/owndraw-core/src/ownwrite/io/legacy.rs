//! Übernahme von Textdokumenten der Versionen 4.51–4.53 (`text.json` mit „paras“).
//!
//! Das alte Modell ([`crate::office::TextDoc`]) wird gelesen und in ein neues [`Doc`] umgebaut, das im neuen Satz
//! möglichst genauso aussieht: Grundschrift, Größen, Abstände und Farben der alten Absatzarten wandern in die
//! Vorlagen („Standard“, „Textkörper“, „Titel“, „Überschrift 1–3“, „Zitat“, „Beschriftung“ …), Bilder und Objekte
//! werden verankerte Rahmen, Tabellen echte Tabellen, Fußnoten eigene Stories. Kommentare, Änderungen, Quellen und
//! Versionen (`data` bleibt altes JSON, [`Doc::from_json`] erkennt es später wieder) werden übernommen.
//! Die Umwandlung stürzt bei beliebigem JSON nicht ab (kaputte Teile werden ausgelassen).

use crate::office::fonts::Family;
use crate::office::layout::{para_style, PStyle, INDENT, INK, LINE};
use crate::office::model::{Align as OAlign, CStyle, Kind, Para as OPara, Run as ORun, TextDoc, VAlign as OVAlign};
use crate::office::objects::{ChartKind as OChart, Field as OField, Obj, ObjKind, RefShow as ORef, Shape, Table as OTable, Wrap as OWrap, OBJ as OOBJ};
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::{ParaStyle, LIST_BULLET, LIST_NUMBER, SANS, SERIF};
use serde_json::Value;

/// Abstand der Textspalten im alten Satz (pt).
const COL_GAP: f32 = 18.0;
/// Innenabstand der Tabellenzellen im alten Satz (pt).
const CELL_PAD: f32 = 4.0;
/// Abstand der Zeilen einer Liste im alten Satz (pt).
const LIST_AFTER: f32 = 3.0;
/// Schriftgröße von Text in Formen und Textfeldern im alten Satz.
const SHAPE_TEXT: f32 = 11.0;

/// Wandelt ein altes `text.json` in das neue Modell um.
pub fn from_old_json(v: &Value) -> Doc {
    let td = TextDoc::from_json(v);
    let mut cv = Conv::new(&td);
    cv.styles();
    cv.page();
    cv.body();
    cv.extras();
    cv.header_footer();
    let mut doc = cv.doc;
    doc.repair();
    doc
}

fn font_name(f: Family) -> &'static str {
    match f {
        Family::Serif => SERIF,
        Family::Sans => SANS,
    }
}

fn map_align(a: OAlign) -> Align {
    match a {
        OAlign::Left => Align::Left,
        OAlign::Center => Align::Center,
        OAlign::Right => Align::Right,
        OAlign::Justify => Align::Justify,
    }
}

/// Zeichenformat des alten Modells als direkte Formatierung.
fn char_props(st: &CStyle) -> CharProps {
    let mut c = CharProps::default();
    if st.b {
        c.bold = Some(true);
    }
    if st.i {
        c.italic = Some(true);
    }
    if st.u {
        c.underline = Some(LineKind::Single);
    }
    if st.s {
        c.strike = Some(Strike::Single);
    }
    c.size = st.size;
    if st.color != 0 {
        c.color = Some(st.color);
    }
    if st.hl != 0 {
        c.highlight = Some(st.hl);
    }
    c.font = st.fam.map(|f| font_name(f).to_string());
    match st.va {
        OVAlign::Sup => c.pos = Some(VPos::Sup),
        OVAlign::Sub => c.pos = Some(VPos::Sub),
        OVAlign::Base => {}
    }
    c
}

/// Datum „TT.MM.JJJJ“ (oder schon ISO) als „JJJJ-MM-TT“, falls erkennbar.
fn iso_date(d: &str) -> Option<String> {
    let d = d.trim();
    let num = |s: &str, max: usize| (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    let (y, m, day) = if let [a, b, c] = d.split('.').collect::<Vec<_>>()[..] {
        (num(c, 4).filter(|_| c.len() == 4)?, num(b, 2)?, num(a, 2)?)
    } else if let [a, b, c] = d.split('-').collect::<Vec<_>>()[..] {
        (num(a, 4).filter(|_| a.len() == 4)?, num(b, 2)?, num(c, 2)?)
    } else {
        return None;
    };
    ((1..=12).contains(&m) && (1..=31).contains(&day)).then(|| format!("{y:04}-{m:02}-{day:02}"))
}

/// Text ohne Steuerzeichen (Tabulator bleibt).
fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\t').filter(|c| *c != OBJ).collect()
}

struct Conv<'a> {
    td: &'a TextDoc,
    doc: Doc,
    /// Breite einer Textspalte und Höhe des Textbereichs im alten Satz.
    col_w: f32,
    text_h: f32,
}

impl<'a> Conv<'a> {
    fn new(td: &'a TextDoc) -> Conv<'a> {
        let mut doc = Doc::new();
        // Zähler über alle alten IDs heben (Absätze, Kommentare, Änderungen, Quellen)
        let mut max = td.ex.next_id;
        max = max.max(td.paras.iter().map(|p| p.id).max().unwrap_or(0));
        max = max.max(td.ex.comments.iter().map(|c| c.id).max().unwrap_or(0));
        max = max.max(td.ex.revs.iter().map(|r| r.id).max().unwrap_or(0));
        max = max.max(td.ex.sources.iter().map(|s| s.id).max().unwrap_or(0));
        doc.next_id = max;
        let pg = td.page;
        let ncol = (td.ex.cols as usize).clamp(1, 3);
        let col_w = ((pg.content_w() - COL_GAP * (ncol - 1) as f32) / ncol as f32).max(36.0);
        let text_h = (pg.h - pg.mt - pg.mb).max(24.0);
        Conv { td, doc, col_w, text_h }
    }

    fn para_style_mut(&mut self, name: &str) -> Option<&mut ParaStyle> {
        self.doc.styles.para.iter_mut().find(|s| s.name == name)
    }

    /// Schrift, Größe, Auszeichnung, Farbe und Abstände einer alten Absatzart in eine Vorlage übertragen.
    fn apply_pstyle(&mut self, name: &str, ps: &PStyle) {
        if let Some(s) = self.para_style_mut(name) {
            s.c.font = Some(font_name(ps.fam).into());
            s.c.size = Some(ps.size);
            s.c.bold = Some(ps.bold);
            s.c.italic = Some(ps.italic);
            s.c.color = Some(ps.color);
            s.p.space_before = Some(ps.before);
            s.p.space_after = Some(ps.after);
        }
    }

    /// Vorlagen so einstellen, dass die alten Absatzarten wie vorher aussehen.
    fn styles(&mut self) {
        let td = self.td;
        let body = para_style(td, Kind::Body);
        if let Some(s) = self.para_style_mut("Standard") {
            s.c.font = Some(font_name(body.fam).into());
            s.c.size = Some(body.size);
            s.c.color = Some(INK);
            s.p.line_spacing = Some(LineSpacing::Prop(LINE));
            if td.ex.hyph {
                s.p.hyphenate = Some(true);
            }
        }
        if let Some(s) = self.para_style_mut("Textkörper") {
            s.p.space_before = Some(body.before);
            s.p.space_after = Some(body.after);
            s.p.line_spacing = Some(LineSpacing::Prop(LINE));
        }
        // Überschriften: Schrift und Farbe des Designs auch für Ebene 4–10 und Verzeichnisüberschriften
        let head = para_style(td, Kind::H1);
        if let Some(s) = self.para_style_mut("Überschrift") {
            s.c.font = Some(font_name(head.fam).into());
            s.c.color = Some(head.color);
        }
        self.apply_pstyle("Titel", &para_style(td, Kind::Title));
        if let Some(s) = self.para_style_mut("Titel") {
            s.p.align = Some(Align::Left);
        }
        for (name, k) in [("Überschrift 1", Kind::H1), ("Überschrift 2", Kind::H2), ("Überschrift 3", Kind::H3)] {
            self.apply_pstyle(name, &para_style(td, k));
        }
        self.apply_pstyle("Zitat", &para_style(td, Kind::Quote));
        if let Some(s) = self.para_style_mut("Zitat") {
            s.p.indent_left = Some(18.0);
            s.p.indent_right = Some(0.0);
        }
        self.apply_pstyle("Beschriftung", &para_style(td, Kind::Caption));
        // Fußnoten (9 pt), Kopf-/Fußzeile (Sans 9 pt grau; Fußzeile zentriert)
        if let Some(s) = self.para_style_mut("Fußnote") {
            s.c.size = Some(crate::office::layout::NOTE_SIZE);
        }
        if let Some(s) = self.para_style_mut("Kopf- und Fußzeile") {
            s.c.font = Some(SANS.into());
            s.c.size = Some(9.0);
            s.c.color = Some(0xFF6B6B78);
        }
        if let Some(s) = self.para_style_mut("Fußzeile") {
            s.p.align = Some(Align::Center);
        }
        // Nummerierung wie im alten Satz: 1.  a)  i.
        if let Some(l) = self.doc.styles.list.iter_mut().find(|l| l.name == LIST_NUMBER) {
            for (i, lv) in l.levels.iter_mut().enumerate() {
                (lv.kind, lv.suffix) = match i % 3 {
                    0 => (NumKind::Arabic, ".".into()),
                    1 => (NumKind::AlphaLower, ")".into()),
                    _ => (NumKind::RomanLower, ".".into()),
                };
            }
        }
    }

    /// Seitenvorlage „Standard“: Größe, Ränder, Spalten.
    fn page(&mut self) {
        let (pg, ncol) = (self.td.page, (self.td.ex.cols as usize).clamp(1, 3) as u8);
        if let Some(ps) = self.doc.styles.page_style_mut("Standard") {
            ps.p.w = pg.w;
            ps.p.h = pg.h;
            ps.p.ml = pg.ml;
            ps.p.mr = pg.mr;
            ps.p.mt = pg.mt;
            ps.p.mb = pg.mb;
            ps.p.cols = Columns { n: ncol, gap: COL_GAP, ..Columns::default() };
        }
    }

    /// Kommentare, Änderungen, Quellen, Versionen, Wasserzeichen, Schutz, Seriendruck.
    fn extras(&mut self) {
        let ex = &self.td.ex;
        let d = &mut self.doc;
        d.comments = ex.comments.iter().map(|c| Comment { id: c.id, author: c.author.clone(), time: c.time.clone(), text: c.text.clone(), replies: c.replies.iter().map(|r| Reply { author: r.author.clone(), time: r.time.clone(), text: r.text.clone() }).collect(), done: c.done }).collect();
        d.revs = ex.revs.iter().map(|r| Rev { id: r.id, author: r.author.clone(), time: r.time.clone(), comment: String::new() }).collect();
        d.sources = ex
            .sources
            .iter()
            .map(|s| Source { id: s.id, key: s.cite().trim_matches(|c| c == '(' || c == ')').to_string(), author: s.author.clone(), title: s.title.clone(), year: s.year.clone(), publisher: s.publisher.clone(), url: s.url.clone(), ..Source::default() })
            .collect();
        d.versions = ex.versions.iter().map(|v| Version { name: v.name.clone(), time: v.time.clone(), author: String::new(), data: v.data.clone() }).collect();
        d.merge = ex.merge.as_ref().map(|m| MergeData { head: m.head.clone(), rows: m.rows.clone(), ..MergeData::default() });
        d.set.track = ex.track;
        d.set.protect = ex.protect.clone();
        d.set.watermark.text = ex.watermark.clone();
    }

    /// Kopf- und Fußzeile mit den Platzhaltern `{seite}` und `{seiten}`.
    fn header_footer(&mut self) {
        let (h, f) = (self.hf_story(&self.td.header.clone(), "Kopfzeile"), self.hf_story(&self.td.footer.clone(), "Fußzeile"));
        if let Some(ps) = self.doc.styles.page_style_mut("Standard") {
            if let Some(s) = h {
                ps.p.header = HeaderFooter { on: true, story: s, ..HeaderFooter::default() };
            }
            if let Some(s) = f {
                ps.p.footer = HeaderFooter { on: true, story: s, ..HeaderFooter::default() };
            }
        }
    }

    fn hf_story(&mut self, src: &str, style: &str) -> Option<u32> {
        if src.trim().is_empty() {
            return None;
        }
        let mut runs = Vec::new();
        let mut rest = src;
        loop {
            let a = rest.find("{seite}").map(|i| (i, "{seite}", Field::PageNumber { offset: 0 }));
            let b = rest.find("{seiten}").map(|i| (i, "{seiten}", Field::PageCount));
            let hit = match (a, b) {
                (Some(x), Some(y)) => Some(if x.0 <= y.0 { x } else { y }),
                (x, y) => x.or(y),
            };
            let Some((i, pat, field)) = hit else { break };
            if i > 0 {
                runs.push(Run::plain(&clean(&rest[..i])));
            }
            runs.push(Run::inline(Inline::Field(field), Attr::default()));
            rest = &rest[i + pat.len()..];
        }
        if !rest.is_empty() {
            runs.push(Run::plain(&clean(rest)));
        }
        let mut p = Para { style: style.into(), runs, ..Para::default() };
        p.normalize();
        Some(self.story(vec![p]))
    }

    fn story(&mut self, paras: Vec<Para>) -> u32 {
        let id = self.doc.id();
        self.doc.stories.insert(id, Story::from_paras(paras));
        id
    }

    /// Absätze aus reinem Text (Zeilenumbruch = neuer Absatz).
    fn plain_paras(&self, text: &str, style: &str, p: &ParaProps, c: &CharProps) -> Vec<Para> {
        let mut v: Vec<Para> = text.replace('\r', "").split('\n').map(|l| Para { style: style.into(), p: p.clone(), runs: vec![Run::new(&clean(l), Attr { p: c.clone(), ..Attr::default() })], ..Para::default() }).collect();
        if v.is_empty() {
            v.push(Para::new(style));
        }
        v
    }

    /// Alte Läufe als neue Runs; Felder werden zu eingebetteten Elementen.
    fn runs(&mut self, old: &[ORun], style: &str) -> Vec<Run> {
        let base = self.doc.styles.para_style_char(style);
        let mut out: Vec<Run> = Vec::new();
        for r in old {
            let mut cp = char_props(&r.st);
            cp.prune(&base);
            let attr = Attr { p: cp, link: r.st.link.clone().unwrap_or_default(), cmt: r.st.cmt, ins: r.st.ins, del: r.st.del, ..Attr::default() };
            let mut buf = String::new();
            for c in r.text.chars() {
                if c == OOBJ {
                    if !buf.is_empty() {
                        out.push(Run::new(&std::mem::take(&mut buf), attr.clone()));
                    }
                    if let Some(inl) = r.st.field.as_ref().and_then(|f| self.inline(f)) {
                        let mut a = attr.clone();
                        if matches!(inl, Inline::Note(_)) {
                            a.cs = "Fußnotenanker".into();
                        }
                        out.push(Run::inline(inl, a));
                    }
                } else if c == '\t' || !c.is_control() {
                    buf.push(c);
                }
            }
            if !buf.is_empty() {
                out.push(Run::new(&buf, attr));
            }
        }
        if out.is_empty() {
            out.push(Run::default());
        }
        out
    }

    /// Altes Feld → eingebettetes Element.
    fn inline(&mut self, f: &OField) -> Option<Inline> {
        Some(match f {
            OField::Page => Inline::Field(Field::PageNumber { offset: 0 }),
            OField::Pages => Inline::Field(Field::PageCount),
            OField::Date(d) => Inline::Field(Field::Date { fixed: iso_date(d), fmt: "TT.MM.JJJJ".into() }),
            OField::Ref(id, show) => Inline::Field(Field::Ref {
                target: RefTarget::Para(*id),
                show: match show {
                    ORef::Label => RefShow::Label,
                    ORef::Page => RefShow::Page,
                    ORef::Text => RefShow::Text,
                },
            }),
            OField::Cite(id) => Inline::Field(Field::Cite { source: *id }),
            OField::Merge(n) => Inline::Field(Field::Merge { name: n.clone() }),
            OField::Check(b) => Inline::Control(Control { kind: ControlKind::Check, value: if *b { "1" } else { "0" }.into(), ..Control::default() }),
            OField::Choice(o, i) => Inline::Control(Control { kind: ControlKind::List, items: o.clone(), value: o.get(*i).cloned().unwrap_or_default(), ..Control::default() }),
            OField::Index(t) => Inline::IndexMark { entry: t.clone(), key: String::new(), index: String::new(), level: 0, key2: String::new(), main: false },
            OField::Note(t) => {
                let paras = self.plain_paras(t, "Fußnote", &ParaProps::default(), &CharProps::default());
                let story = self.story(paras);
                let id = self.doc.id();
                self.doc.notes.insert(id, Note { end: false, story, label: String::new() });
                Inline::Note(id)
            }
        })
    }

    /// Größe so verkleinert, wie der alte Satz sie darstellte (passt in Spalte und Seite, nie vergrößert).
    fn fit(&self, w: f32, h: f32) -> (f32, f32) {
        let k = (self.col_w / w.max(1.0)).min(self.text_h / h.max(1.0)).min(1.0);
        (w * k, h * k)
    }

    fn body(&mut self) {
        let td = self.td;
        let mut blocks: Vec<Block> = Vec::new();
        let mut pending = false;
        for p in &td.paras {
            if p.kind == Kind::PageBreak {
                if pending {
                    blocks.push(Block::para(Para { style: "Textkörper".into(), p: ParaProps { break_before: Some(Break::Page), ..ParaProps::default() }, ..Para::default() }));
                }
                pending = true;
                continue;
            }
            let first = blocks.len();
            match p.kind {
                Kind::Table => match &p.table {
                    Some(t) => blocks.push(self.table(t, p)),
                    None => blocks.push(Block::para(Para::new("Textkörper"))),
                },
                Kind::Image => blocks.push(Block::para(self.image(p))),
                Kind::Object => blocks.push(Block::para(self.object(p))),
                _ => blocks.push(Block::para(self.text_para(p))),
            }
            if pending {
                pending = false;
                match blocks.get_mut(first) {
                    Some(Block::Para(pa)) => std::sync::Arc::make_mut(pa).p.break_before = Some(Break::Page),
                    Some(Block::Table(t)) => std::sync::Arc::make_mut(t).p.break_before = Break::Page,
                    None => {}
                }
            }
        }
        if pending {
            blocks.push(Block::para(Para { style: "Textkörper".into(), p: ParaProps { break_before: Some(Break::Page), ..ParaProps::default() }, ..Para::default() }));
        }
        let mut st = Story { blocks };
        st.fix();
        self.doc.stories.insert(BODY, st);
    }

    /// Absatz mit Text: Body, Titel, Überschriften, Zitat, Listen, Beschriftung.
    fn text_para(&mut self, p: &OPara) -> Para {
        let indent = p.indent.min(9);
        let (style, level, list) = match p.kind {
            Kind::Title => ("Titel", 0, None),
            Kind::H1 => ("Überschrift 1", 0, None),
            Kind::H2 => ("Überschrift 2", 1, None),
            Kind::H3 => ("Überschrift 3", 2, None),
            Kind::Quote => ("Zitat", 0, None),
            Kind::Caption => ("Beschriftung", 0, None),
            Kind::Bullet => ("Textkörper", indent, Some(LIST_BULLET)),
            Kind::Number => ("Textkörper", indent, Some(LIST_NUMBER)),
            _ => ("Textkörper", 0, None),
        };
        let fmt = self.doc.styles.para_style_fmt(style);
        let mut pp = ParaProps::default();
        let al = map_align(p.align);
        if al != fmt.align {
            pp.align = Some(al);
        }
        match list {
            Some(l) => {
                pp.list = Some(l.into());
                if (fmt.space_after - LIST_AFTER).abs() > 0.001 {
                    pp.space_after = Some(LIST_AFTER);
                }
            }
            None if p.indent > 0 => pp.indent_left = Some(fmt.indent_left + p.indent as f32 * INDENT),
            None => {}
        }
        if p.line > 0.0 && !matches!(fmt.line_spacing, LineSpacing::Prop(x) if (x - p.line).abs() < 0.001) {
            pp.line_spacing = Some(LineSpacing::Prop(p.line));
        }
        let mut runs = self.runs(&p.runs, style);
        if p.kind == Kind::Caption {
            let cat = if p.cap.trim().is_empty() { "Abbildung".to_string() } else { clean(p.cap.trim()) };
            let mut pre = vec![Run::plain(&format!("{cat} ")), Run::inline(Inline::Field(Field::Seq { cat }), Attr::default()), Run::plain(": ")];
            pre.append(&mut runs);
            runs = pre;
        }
        let mut para = Para { style: style.into(), p: pp, runs, level, id: p.id, ..Para::default() };
        para.normalize();
        para
    }

    /// Absatz, der einen Rahmen verankert (Bild, Objekt): wie ein eigener Block im alten Satz.
    fn frame_para(&mut self, mut f: Frame, p: &OPara) -> Para {
        let float = p.wrap != OWrap::Inline && f.w < self.col_w * 0.8;
        if float {
            f.anchor = Anchor::Para;
            f.halign = if p.wrap == OWrap::Right { HAlign::Right } else { HAlign::Left };
            f.wrap = if p.wrap == OWrap::Right { Wrap::Before } else { Wrap::After };
            f.margin = if p.wrap == OWrap::Right { [8.0, 0.0, 0.0, 0.0] } else { [0.0, 8.0, 0.0, 0.0] };
        }
        let fid = self.doc.id();
        self.doc.frames.insert(fid, f);
        let mut pp = ParaProps { line_spacing: Some(LineSpacing::Prop(1.0)), ..ParaProps::default() };
        let al = map_align(p.align);
        if al != Align::Left {
            pp.align = Some(al);
        }
        (pp.space_before, pp.space_after) = if float { (Some(0.0), Some(0.0)) } else { (Some(4.0), Some(6.0)) };
        Para { style: "Textkörper".into(), p: pp, runs: vec![Run::inline(Inline::Frame(fid), Attr::default())], id: p.id, ..Para::default() }
    }

    fn image(&mut self, p: &OPara) -> Para {
        let Some(im) = &p.img else { return Para::new("Textkörper") };
        let (w, h) = self.fit(im.w, im.h);
        let f = Frame { kind: FrameKind::Image(Image { file: im.file.clone(), crop: [0.0; 4], nat_w: im.w, nat_h: im.h, flip_h: false, flip_v: false, ..Default::default() }), w, h, keep_ratio: true, ..Frame::default() };
        self.frame_para(f, p)
    }

    fn object(&mut self, p: &OPara) -> Para {
        let Some(o) = &p.obj else { return Para::new("Textkörper") };
        let f = self.obj_frame(o);
        self.frame_para(f, p)
    }

    fn obj_frame(&mut self, o: &Obj) -> Frame {
        let (w, h) = self.fit(o.w, o.h);
        let kind = match &o.kind {
            ObjKind::Shape { shape, fill, stroke, sw, text, tcol } => {
                let boxed = *shape == Shape::TextBox;
                let cp = CharProps { font: Some(SANS.into()), size: Some(SHAPE_TEXT), color: (*tcol != 0).then_some(*tcol), ..CharProps::default() };
                let pp = ParaProps { align: Some(if boxed { Align::Left } else { Align::Center }), ..ParaProps::default() };
                if boxed {
                    let paras = self.plain_paras(text, "Rahmeninhalt", &pp, &cp);
                    let story = self.story(paras);
                    let b = if *stroke != 0 && *sw > 0.0 { Borders::all(Border::solid(*sw, *stroke), 6.0) } else { Borders { pad: [6.0; 4], ..Borders::default() } };
                    return Frame { kind: FrameKind::Text { story, cols: Columns::default() }, w, h, borders: b, bg: *fill, ..Frame::default() };
                }
                let story = if text.trim().is_empty() {
                    0
                } else {
                    let paras = self.plain_paras(text, "Rahmeninhalt", &pp, &cp);
                    self.story(paras)
                };
                let sk = match shape {
                    Shape::Rect | Shape::TextBox => ShapeKind::Rect,
                    Shape::Round => ShapeKind::Round,
                    Shape::Ellipse => ShapeKind::Ellipse,
                    Shape::Triangle => ShapeKind::Triangle,
                    Shape::Diamond => ShapeKind::Diamond,
                    Shape::Arrow => ShapeKind::Arrow,
                    Shape::Star => ShapeKind::Star,
                    Shape::Line => ShapeKind::Line,
                    Shape::Callout => ShapeKind::Callout,
                };
                FrameKind::Shape { shape: sk, fill: *fill, stroke: *stroke, sw: *sw, story }
            }
            ObjKind::Drawing { strokes } => FrameKind::Drawing { strokes: strokes.iter().map(|s| Stroke { color: s.color, w: s.w, pts: s.pts.clone() }).collect() },
            ObjKind::Formula { src } => FrameKind::Formula { src: src.clone() },
            ObjKind::Chart { kind, title, data } => FrameKind::Chart {
                kind: match kind {
                    OChart::Bar => ChartKind::Bar,
                    OChart::Line => ChartKind::Line,
                    OChart::Pie => ChartKind::Pie,
                },
                title: title.clone(),
                data: data.clone(),
                legend: true,
            },
        };
        Frame { kind, w, h, ..Frame::default() }
    }

    fn table(&mut self, t: &OTable, p: &OPara) -> Block {
        let total: f32 = t.cols.iter().sum();
        let k = (self.col_w / total.max(1.0)).min(1.0);
        let line = if t.border != 0 { Border::solid(0.5, t.border) } else { Border::NONE };
        let mut rows = Vec::with_capacity(t.rows.len());
        for (ri, row) in t.rows.iter().enumerate() {
            let head = t.header && ri == 0;
            let mut cells = Vec::with_capacity(t.cols.len());
            for ci in 0..t.cols.len() {
                let c = row.get(ci).cloned().unwrap_or_default();
                let mut cp = CharProps::default();
                if c.b || head {
                    cp.bold = Some(true);
                }
                if c.i {
                    cp.italic = Some(true);
                }
                if c.color != 0 {
                    cp.color = Some(c.color);
                }
                let pp = ParaProps { align: (c.align != OAlign::Left).then(|| map_align(c.align)), ..ParaProps::default() };
                let paras = self.plain_paras(&c.text, "Tabelleninhalt", &pp, &cp);
                let story = self.story(paras);
                let bg = if c.bg != 0 {
                    c.bg
                } else if head {
                    0xFFEEF0F4
                } else if t.stripes && ri % 2 == 0 {
                    0xFFF6F7F9
                } else {
                    0
                };
                cells.push(Cell { story, p: CellProps { bg, l: line, r: line, t: line, b: line, pad: [CELL_PAD; 4], ..CellProps::default() }, ..Cell::default() });
            }
            rows.push(Row { cells, ..Row::default() });
        }
        let align = match p.align {
            OAlign::Center => TableAlign::Center,
            OAlign::Right => TableAlign::Right,
            _ => TableAlign::Left,
        };
        let props = TableProps { align, header_rows: t.header as u8, space_before: 4.0, space_after: 8.0, ..TableProps::default() };
        Block::table(Table { p: props, cols: t.cols.iter().map(|c| c * k).collect(), rows, sec: 0, id: p.id })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::model::{Img, Kind};
    use crate::office::objects::{Comment as OComment, Extras, MergeData as OMerge, Reply as OReply, Rev as ORev, Source as OSource, Version as OVersion};
    use serde_json::json;
    use std::collections::BTreeSet;

    fn run(t: &str, st: CStyle) -> ORun {
        ORun { text: t.into(), st }
    }
    fn fld(f: OField) -> ORun {
        run(&OOBJ.to_string(), CStyle { field: Some(f), ..CStyle::default() })
    }
    fn op(kind: Kind, text: &str) -> OPara {
        OPara::with_text(kind, text)
    }

    /// Altes Dokument mit allen Absatzarten, Tabelle, Bild, Objekten, Feldern, Fußnote, Kommentar, Änderung.
    fn altes_dokument() -> TextDoc {
        let mut d = TextDoc::default();
        d.family = Family::Sans;
        d.size = 10.0;
        d.header = "Kopf {seite}".into();
        d.footer = "Seite {seite} von {seiten}".into();
        d.page.ml = 60.0;
        d.ex = Extras {
            comments: vec![OComment { id: 3, author: "Anna".into(), time: "2025-01-02T10:00".into(), text: "Prüfen".into(), replies: vec![OReply { author: "Bob".into(), time: "2025-01-02T11:00".into(), text: "ok".into() }], done: true }],
            revs: vec![ORev { id: 4, author: "Bob".into(), time: "2025-01-03T09:00".into() }],
            track: true,
            sources: vec![OSource { id: 5, author: "Anna Müller".into(), title: "Buch".into(), year: "2020".into(), ..OSource::default() }],
            versions: vec![OVersion { name: "V1".into(), time: "2025-01-01T00:00".into(), data: json!({"paras": []}) }],
            watermark: "ENTWURF".into(),
            protect: "1".into(),
            merge: Some(OMerge { head: vec!["Name".into()], rows: vec![vec!["Anna".into()]] }),
            hyph: true,
            cols: 2,
            theme: 1,
            next_id: 40,
        };
        d.paras.clear();
        d.paras.push(op(Kind::Title, "Titel"));
        d.paras.push(op(Kind::H1, "Kapitel"));
        d.paras.push(OPara { id: 9, ..op(Kind::H2, "Abschnitt") });
        d.paras.push(op(Kind::H3, "Unterabschnitt"));
        d.paras.push(OPara {
            align: OAlign::Justify,
            line: 1.5,
            indent: 2,
            runs: vec![
                run("fett", CStyle { b: true, ..CStyle::default() }),
                run(" kursiv", CStyle { i: true, u: true, s: true, size: Some(14.0), color: 0xFFFF0000, hl: 0xFFFFFF00, fam: Some(Family::Serif), ..CStyle::default() }),
                run("Link", CStyle { link: Some("https://x.de".into()), va: OVAlign::Sup, ..CStyle::default() }),
                run("Kommentar", CStyle { cmt: 3, ..CStyle::default() }),
                run("eingefügt", CStyle { ins: 4, ..CStyle::default() }),
                run("gelöscht", CStyle { del: 4, ..CStyle::default() }),
                fld(OField::Page),
                fld(OField::Pages),
                fld(OField::Date("28.11.2026".into())),
                fld(OField::Ref(9, ORef::Page)),
                fld(OField::Cite(5)),
                fld(OField::Merge("Name".into())),
                fld(OField::Check(true)),
                fld(OField::Choice(vec!["a".into(), "b".into()], 1)),
                fld(OField::Index("Stichwort".into())),
                run("Ende", CStyle::default()),
                fld(OField::Note("Fußnotentext".into())),
            ],
            ..OPara::new(Kind::Body)
        });
        d.paras.push(op(Kind::Quote, "Zitat"));
        d.paras.push(OPara { indent: 1, ..op(Kind::Bullet, "Punkt") });
        d.paras.push(op(Kind::Number, "Nummer"));
        d.paras.push(OPara::new(Kind::PageBreak));
        d.paras.push(OPara { wrap: OWrap::Left, align: OAlign::Left, ..OPara::image("a.png", 100.0, 50.0) });
        d.paras.push(OPara { id: 7, cap: "Abbildung".into(), ..op(Kind::Caption, "Ein Bild") });
        d.paras.push(OPara { obj: Some(Obj::shape(Shape::Ellipse)), runs: vec![ORun::default()], ..OPara::new(Kind::Object) });
        d.paras.push(OPara { obj: Some(Obj::shape(Shape::TextBox)), ..OPara::new(Kind::Object) });
        d.paras.push(OPara { obj: Some(Obj::chart()), ..OPara::new(Kind::Object) });
        let mut t = OTable::new(3, 2, 300.0);
        t.header = true;
        t.stripes = true;
        t.rows[0][0].text = "Kopf".into();
        t.rows[1][0] = crate::office::objects::Cell { text: "zwei\nZeilen".into(), b: true, i: true, align: OAlign::Right, bg: 0xFF00FF00, color: 0xFF0000FF };
        t.rows[2][1].text = "x".into();
        d.paras.push(OPara { table: Some(t), id: 11, ..OPara::new(Kind::Table) });
        d.paras.push(op(Kind::Body, "Schluss"));
        d
    }

    fn pruefe_invarianten(d: &Doc) {
        assert!(d.stories.contains_key(&BODY));
        for (sid, st) in &d.stories {
            assert!(!st.blocks.is_empty(), "Story {sid} leer");
            assert!(matches!(st.blocks.last(), Some(Block::Para(_))), "Story {sid} endet nicht mit Absatz");
            for w in st.blocks.windows(2) {
                assert!(!(w[0].is_table() && w[1].is_table()), "zwei Tabellen hintereinander");
            }
            for b in &st.blocks {
                match b {
                    Block::Para(p) => {
                        assert!(!p.runs.is_empty());
                        for r in &p.runs {
                            assert_eq!(r.a.inl.is_some(), r.t.contains(OBJ));
                            if r.a.inl.is_some() {
                                assert_eq!(r.t.chars().count(), 1);
                            }
                            match &r.a.inl {
                                Some(Inline::Frame(id)) => assert!(d.frames.contains_key(id)),
                                Some(Inline::Note(id)) => assert!(d.notes.contains_key(id)),
                                _ => {}
                            }
                        }
                    }
                    Block::Table(t) => {
                        for row in &t.rows {
                            assert_eq!(row.cells.len(), t.cols.len());
                            for c in &row.cells {
                                assert!(d.stories.contains_key(&c.story));
                            }
                        }
                    }
                }
            }
        }
        for f in d.frames.values() {
            if let Some(s) = f.story() {
                assert!(d.stories.contains_key(&s));
            }
        }
        let ids: BTreeSet<u32> = d.stories.keys().copied().filter(|k| *k != BODY).collect();
        assert!(ids.iter().all(|k| *k <= d.next_id));
    }

    fn para(d: &Doc, i: usize) -> &Para {
        d.body().para(i).unwrap_or_else(|| panic!("Block {i} ist kein Absatz"))
    }

    #[test]
    fn alles_umwandeln() {
        let old = altes_dokument();
        let json = old.to_json();
        let d = Doc::from_json(&json);
        pruefe_invarianten(&d);
        assert_eq!(d.v, DOC_VERSION);
        // Seite und Spalten
        let pg = d.styles.page_style("Standard").unwrap();
        assert_eq!((pg.p.ml, pg.p.w, pg.p.cols.n), (60.0, old.page.w, 2));
        // Grundschrift
        let std = d.styles.para_style_char("Standard");
        assert_eq!((std.font.as_str(), std.size), (SANS, 10.0));
        assert!(d.styles.para_style_fmt("Standard").hyphenate);
        // Überschriften wie vorher (Design Blau: Sans, 0xFF1D4ED8)
        let h1 = d.styles.para_style_char("Überschrift 1");
        assert_eq!((h1.size, h1.bold, h1.color, h1.font.as_str()), (18.0, true, 0xFF1D4ED8, SANS));
        let h1f = d.styles.para_style_fmt("Überschrift 1");
        assert_eq!((h1f.space_before, h1f.space_after), (18.0, 6.0));
        let t = d.styles.para_style_char("Titel");
        assert_eq!((t.size, t.bold), (26.0, true));
        assert_eq!(d.styles.para_style_fmt("Titel").align, Align::Left);
        let q = d.styles.para_style_char("Zitat");
        assert!(q.italic);
        assert_eq!(d.styles.para_style_fmt("Zitat").indent_left, 18.0);
        // Absatzarten
        let b = d.body();
        assert_eq!(para(&d, 0).style, "Titel");
        assert_eq!((para(&d, 1).style.as_str(), para(&d, 1).level), ("Überschrift 1", 0));
        assert_eq!((para(&d, 2).style.as_str(), para(&d, 2).level, para(&d, 2).id), ("Überschrift 2", 1, 9));
        assert_eq!((para(&d, 3).style.as_str(), para(&d, 3).level), ("Überschrift 3", 2));
        assert_eq!(para(&d, 3).text(), "Unterabschnitt");
        // Fließtext mit Format, Feldern
        let p = para(&d, 4);
        assert_eq!(p.style, "Textkörper");
        assert_eq!(p.p.align, Some(Align::Justify));
        assert_eq!(p.p.indent_left, Some(48.0));
        assert_eq!(p.p.line_spacing, Some(LineSpacing::Prop(1.5)));
        let r0 = &p.runs[0];
        assert_eq!((r0.t.as_str(), r0.a.p.bold), ("fett", Some(true)));
        let r1 = &p.runs[1];
        assert_eq!((r1.a.p.italic, r1.a.p.underline, r1.a.p.strike, r1.a.p.size, r1.a.p.color, r1.a.p.highlight, r1.a.p.font.as_deref()), (Some(true), Some(LineKind::Single), Some(Strike::Single), Some(14.0), Some(0xFFFF0000), Some(0xFFFFFF00), Some(SERIF)));
        let rl = &p.runs[2];
        assert_eq!((rl.a.link.as_str(), rl.a.p.pos), ("https://x.de", Some(VPos::Sup)));
        assert_eq!(p.runs[3].a.cmt, 3);
        assert_eq!(p.runs[4].a.ins, 4);
        assert_eq!(p.runs[5].a.del, 4);
        let inl: Vec<&Inline> = p.inlines().into_iter().map(|(_, i)| i).collect();
        assert_eq!(inl[0], &Inline::Field(Field::PageNumber { offset: 0 }));
        assert_eq!(inl[1], &Inline::Field(Field::PageCount));
        assert_eq!(inl[2], &Inline::Field(Field::Date { fixed: Some("2026-11-28".into()), fmt: "TT.MM.JJJJ".into() }));
        assert_eq!(inl[3], &Inline::Field(Field::Ref { target: RefTarget::Para(9), show: RefShow::Page }));
        assert_eq!(inl[4], &Inline::Field(Field::Cite { source: 5 }));
        assert_eq!(inl[5], &Inline::Field(Field::Merge { name: "Name".into() }));
        assert!(matches!(inl[6], Inline::Control(c) if c.kind == ControlKind::Check && c.value == "1"));
        assert!(matches!(inl[7], Inline::Control(c) if c.kind == ControlKind::List && c.value == "b" && c.items.len() == 2));
        assert!(matches!(inl[8], Inline::IndexMark { entry, .. } if entry == "Stichwort"));
        let Inline::Note(nid) = inl[9] else { panic!("keine Fußnote") };
        let note = &d.notes[nid];
        assert_eq!(d.story(note.story).plain(), "Fußnotentext");
        assert_eq!(d.story(note.story).para(0).unwrap().style, "Fußnote");
        // Zitat, Listen
        assert_eq!(para(&d, 5).style, "Zitat");
        let bl = para(&d, 6);
        assert_eq!((bl.style.as_str(), bl.p.list.as_deref(), bl.level), ("Textkörper", Some(LIST_BULLET), 1));
        assert_eq!(bl.p.indent_left, None);
        let nl = para(&d, 7);
        assert_eq!((nl.p.list.as_deref(), nl.level), (Some(LIST_NUMBER), 0));
        // Seitenumbruch: nächster Block (Bild) beginnt auf neuer Seite
        let ip = para(&d, 8);
        assert_eq!(ip.p.break_before, Some(Break::Page));
        let Some(Inline::Frame(fid)) = ip.inline_at(0) else { panic!("kein Bildrahmen") };
        let f = &d.frames[fid];
        let FrameKind::Image(im) = &f.kind else { panic!("kein Bild") };
        assert_eq!((im.file.as_str(), im.nat_w, im.nat_h, f.w, f.h, f.keep_ratio), ("a.png", 100.0, 50.0, 100.0, 50.0, true));
        assert_eq!((f.anchor, f.wrap, f.halign), (Anchor::Para, Wrap::After, HAlign::Left));
        // Beschriftung
        let cp = para(&d, 9);
        assert_eq!((cp.style.as_str(), cp.id), ("Beschriftung", 7));
        assert_eq!(cp.runs[0].t, "Abbildung ");
        assert_eq!(cp.inline_at(10), Some(&Inline::Field(Field::Seq { cat: "Abbildung".into() })));
        assert_eq!(cp.text().replace(OBJ, "#"), "Abbildung #: Ein Bild");
        // Objekte
        let kinds: Vec<&'static str> = (10..13).map(|i| match para(&d, i).inline_at(0) { Some(Inline::Frame(f)) => d.frames[f].label(), _ => "?" }).collect();
        assert_eq!(kinds, ["Ellipse", "Rahmen", "Diagramm"]);
        let FrameKind::Chart { legend, .. } = &d.frames[&match para(&d, 12).inline_at(0) { Some(Inline::Frame(f)) => *f, _ => 0 }].kind else { panic!() };
        assert!(*legend);
        // Tabelle
        let Block::Table(t) = &b.blocks[13] else { panic!("keine Tabelle") };
        assert_eq!((t.id, t.p.header_rows, t.cols.len(), t.rows.len()), (11, 1, 2, 3));
        assert!((t.width() - 300.0).abs() < 0.1 || t.width() < 300.0);
        let c = &t.rows[1].cells[0];
        let s = d.story(c.story);
        assert_eq!(s.blocks.len(), 2);
        let p0 = s.para(0).unwrap();
        assert_eq!((p0.style.as_str(), p0.text().as_str(), p0.p.align), ("Tabelleninhalt", "zwei", Some(Align::Right)));
        assert_eq!((p0.runs[0].a.p.bold, p0.runs[0].a.p.italic, p0.runs[0].a.p.color), (Some(true), Some(true), Some(0xFF0000FF)));
        assert_eq!(c.p.bg, 0xFF00FF00);
        assert_eq!(d.story(t.rows[0].cells[0].story).para(0).unwrap().runs[0].a.p.bold, Some(true), "Kopfzeile fett");
        assert_eq!(t.rows[0].cells[1].p.bg, 0xFFEEF0F4);
        assert_eq!(t.rows[2].cells[0].p.bg, 0xFFF6F7F9);
        assert_eq!(t.rows[1].cells[1].p.bg, 0);
        assert_eq!(t.rows[1].cells[1].p.l, Border::solid(0.5, 0xFFB8BCC6));
        assert!(matches!(b.blocks.last(), Some(Block::Para(p)) if p.text() == "Schluss"));
        // Kopf-/Fußzeile
        let hf = &d.styles.page_style("Standard").unwrap().p;
        assert!(hf.header.on && hf.footer.on);
        let fo = d.story(hf.footer.story).para(0).unwrap();
        assert_eq!(fo.style, "Fußzeile");
        assert_eq!(fo.text().replace(OBJ, "#"), "Seite # von #");
        assert_eq!(fo.inlines().iter().map(|(_, i)| (*i).clone()).collect::<Vec<_>>(), vec![Inline::Field(Field::PageNumber { offset: 0 }), Inline::Field(Field::PageCount)]);
        assert_eq!(d.styles.para_style_fmt("Fußzeile").align, Align::Center);
        assert_eq!(d.story(hf.header.story).para(0).unwrap().style, "Kopfzeile");
        // Extras
        assert_eq!(d.comments.len(), 1);
        assert!(d.comments[0].done && d.comments[0].replies[0].text == "ok");
        assert_eq!(d.revs[0].id, 4);
        assert_eq!((d.sources[0].id, d.sources[0].key.as_str()), (5, "Müller 2020"));
        assert_eq!(d.versions[0].data, json!({"paras": []}));
        assert!(d.set.track);
        assert_eq!((d.set.protect.as_str(), d.set.watermark.text.as_str()), ("1", "ENTWURF"));
        assert_eq!(d.merge.as_ref().unwrap().head, ["Name"]);
        assert!(d.next_id >= 40);
    }

    #[test]
    fn rundreise_und_ids() {
        let d = Doc::from_json(&altes_dokument().to_json());
        let r = Doc::from_json(&d.to_json());
        assert_eq!(r, d);
        // IDs neuer Teile kollidieren nicht mit alten Absatz-IDs
        assert!(d.frames.keys().chain(d.notes.keys()).all(|k| *k > 40));
    }

    #[test]
    fn seitenumbrueche() {
        let mut t = TextDoc::default();
        t.paras = vec![op(Kind::Body, "a"), OPara::new(Kind::PageBreak), OPara::new(Kind::PageBreak), op(Kind::Body, "b"), OPara::new(Kind::PageBreak)];
        let d = from_old_json(&t.to_json());
        let st = d.body();
        assert_eq!(st.blocks.len(), 4);
        let br: Vec<bool> = (0..4).map(|i| st.para(i).unwrap().p.break_before == Some(Break::Page)).collect();
        assert_eq!(br, [false, true, true, true]);
        assert_eq!(st.para(2).unwrap().text(), "b");
        // vor einer Tabelle
        let mut t2 = TextDoc::default();
        t2.paras = vec![OPara::new(Kind::PageBreak), OPara { table: Some(OTable::new(1, 1, 100.0)), ..OPara::new(Kind::Table) }];
        let d2 = from_old_json(&t2.to_json());
        assert_eq!(d2.body().table(0).unwrap().p.break_before, Break::Page);
        pruefe_invarianten(&d2);
    }

    #[test]
    fn tabelle_ohne_rahmen_und_gross() {
        let mut t = TextDoc::default();
        let mut tb = OTable::new(2, 2, 2000.0);
        tb.border = 0;
        t.paras = vec![OPara { table: Some(tb), ..OPara::new(Kind::Table) }, OPara { img: Some(Img { file: "x.png".into(), w: 4000.0, h: 1000.0 }), ..OPara::new(Kind::Image) }];
        let d = from_old_json(&t.to_json());
        let tbl = d.body().table(0).unwrap();
        assert!(tbl.width() <= t.page.content_w() + 0.1);
        assert!(!tbl.rows[0].cells[0].p.l.visible());
        // Bild verkleinert auf Spaltenbreite, Seitenverhältnis bleibt
        let f = d.frames.values().next().unwrap();
        assert!(f.w <= t.page.content_w() + 0.1);
        assert!((f.w / f.h - 4.0).abs() < 0.01);
        pruefe_invarianten(&d);
    }

    #[test]
    fn kaputtes_json_stuerzt_nicht() {
        for v in [json!(null), json!(5), json!("x"), json!([]), json!({}), json!({"paras": 5}), json!({"paras": [null, 1, {}, {"k": "table"}, {"k": "obj", "obj": {}}, {"k": "img", "img": {}}, {"r": [{"t": "\u{FFFC}"}, {"t": "a\u{FFFC}b", "fd": {"t": "note", "v": "x\ny"}}]}]}), json!({"paras": [{"k": "pb"}], "header": "{seite", "footer": "{seiten}{seite}{"})] {
            let d = from_old_json(&v);
            pruefe_invarianten(&d);
            assert_eq!(Doc::from_json(&d.to_json()), d);
        }
        // OBJ ohne Feld verschwindet, Fußnote mit zwei Absätzen
        let d = from_old_json(&json!({"paras": [{"r": [{"t": "a\u{FFFC}b"}, {"t": "\u{FFFC}", "fd": {"t": "note", "v": "x\ny"}}]}]}));
        let p = para(&d, 0);
        assert_eq!(p.text().replace(OBJ, "#"), "ab#");
        let Some(Inline::Note(n)) = p.inline_at(2) else { panic!() };
        assert_eq!(d.story(d.notes[n].story).blocks.len(), 2);
    }

    #[test]
    fn datum_erkennen() {
        assert_eq!(iso_date("01.02.2024").as_deref(), Some("2024-02-01"));
        assert_eq!(iso_date("2024-02-01").as_deref(), Some("2024-02-01"));
        assert_eq!(iso_date("1.2.2024").as_deref(), Some("2024-02-01"));
        for s in ["", "heute", "32.01.2024", "01.13.2024", "01.02.24", "a.b.cccc"] {
            assert_eq!(iso_date(s), None, "{s}");
        }
    }
}
