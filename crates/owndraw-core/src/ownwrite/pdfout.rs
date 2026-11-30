//! PDF-Ausgabe und Druck von OwnWrite: Seitenbereich, Seiten pro Blatt, Broschüre, Kommentare (Anmerkungen, Randspalte,
//! Liste am Ende), Lesezeichen aus Überschriften, Links (Hyperlinks und Querverweise), Formularfelder, Öffnen-Einstellungen
//! und Bildqualität; wahlweise PDF/A-2b, Tagged PDF (Strukturbaum aus Absätzen, Überschriften, Tabellen und Bildern),
//! eingebettete Schriften statt Umrissen und Kennwortschutz. Baut auf [`super::render`] und [`crate::export::pdfv`] auf.

use super::layout::{self, Item, Layout};
use super::lists;
use super::model::*;
use super::notes;
use super::objects::{rect_op, transform_ops, Images};
use super::printing::{self, CommentPrint, Plan};
use super::render;
use super::richtext;
use crate::canvas::VOp;
use crate::export::pdfv::{self, PdfCrypt, PdfField, PdfLayout, PdfLink, PdfMark, PdfNote, PdfOpts, PdfOutline, PdfStruct, PdfTarget, PdfText, PdfZoom};
use std::collections::HashMap;
use std::collections::HashSet;
use tiny_skia::{PathBuilder, Rect as SkRect, Transform};

/// Wie Kommentare ins PDF kommen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommentsOut {
    #[default]
    None,
    /// Als Anmerkung (Sprechblase) an der Textstelle.
    Annot,
    /// Seite verkleinert mit Randspalte.
    Margin,
    /// Liste auf zusätzlichen Seiten am Ende.
    End,
}

/// Einstellungen für PDF-Export und Druck.
#[derive(Clone, Debug)]
pub struct PdfExport {
    pub bookmarks: bool,
    pub links: bool,
    pub comments: CommentsOut,
    /// Formularfelder als PDF-Formular.
    pub forms: bool,
    /// JPEG-Qualität 1–100, 0 = verlustfrei.
    pub jpeg: u8,
    /// Höchste Bildauflösung (dpi), 0 = unbegrenzt.
    pub max_dpi: u32,
    /// Beim Öffnen: Seite ab 1 (0/1 = erste).
    pub first_page: usize,
    pub zoom: PdfZoom,
    pub layout: PdfLayout,
    pub show_outline: bool,
    pub fit_window: bool,
    /// PDF/A-2b (Archiv); schließt den Kennwortschutz aus.
    pub pdfa: bool,
    /// Tagged PDF (Struktur für Vorlesehilfen und Umfließen).
    pub tagged: bool,
    /// Schriften einbetten (echter, kopierbarer Text) statt Umrissen.
    pub embed_fonts: bool,
    /// Kennwort zum Öffnen (leer = keins) und für die Rechte (leer = wie zum Öffnen).
    pub user_pw: String,
    pub owner_pw: String,
    /// Rechte bei Kennwortschutz.
    pub allow_print: bool,
    pub allow_copy: bool,
    pub allow_modify: bool,
    pub allow_annot: bool,
}

impl PdfExport {
    /// Kennwortschutz eingestellt (und nicht durch PDF/A ausgeschlossen)?
    pub fn encrypted(&self) -> bool {
        !self.pdfa && (!self.user_pw.is_empty() || !self.owner_pw.is_empty())
    }
}

impl Default for PdfExport {
    fn default() -> Self {
        PdfExport {
            bookmarks: true,
            links: true,
            comments: CommentsOut::None,
            forms: false,
            jpeg: 0,
            max_dpi: 0,
            first_page: 1,
            zoom: PdfZoom::Standard,
            layout: PdfLayout::Standard,
            show_outline: true,
            fit_window: false,
            pdfa: false,
            tagged: true,
            embed_fonts: false,
            user_pw: String::new(),
            owner_pw: String::new(),
            allow_print: true,
            allow_copy: true,
            allow_modify: true,
            allow_annot: true,
        }
    }
}

/// Dokument aus Textzeilen für Kommentarseiten: Seite `w × h`, Rand `m`, Schriftgröße `size`.
fn text_doc(lines: &[String], w: f32, h: f32, m: f32, size: f32) -> Doc {
    let mut d = super::io::text::import_text(&lines.join("\n"));
    if let Some(ps) = d.styles.page_style_mut("Standard") {
        ps.p.w = w;
        ps.p.h = h;
        ps.p.ml = m;
        ps.p.mr = m;
        ps.p.mt = m;
        ps.p.mb = m;
    }
    for s in d.styles.para.iter_mut().filter(|s| s.name == "Standard") {
        s.c.size = Some(size);
    }
    d
}

/// Kommentar-IDs, die auf der Seite stehen (Reihenfolge des ersten Auftretens).
fn comments_on(lay: &Layout, page: usize) -> Vec<u32> {
    let mut v = Vec::new();
    if let Some(p) = lay.pages.get(page) {
        for l in p.lines() {
            for s in &l.segs {
                if s.cmt != 0 && !v.contains(&s.cmt) {
                    v.push(s.cmt);
                }
            }
        }
    }
    v
}

/// Ziel eines Links: URL oder Stelle im Dokument.
fn resolve(doc: &Doc, lay: &Layout, link: &str, map: &dyn Fn(usize, f32) -> Option<(usize, f32)>) -> Option<PdfTarget> {
    if link.is_empty() {
        return None;
    }
    let Some(name) = link.strip_prefix('#') else { return Some(PdfTarget::Uri(link.to_string())) };
    let pos = if let Some(id) = name.strip_prefix('p').and_then(|n| n.parse::<u32>().ok()) {
        doc.reading_order().into_iter().find(|(s, b)| doc.story(*s).para(*b).is_some_and(|p| p.id == id)).map(|(s, b)| Pos::new(s, b, 0))
    } else if let Some(h) = name.strip_prefix('|') {
        lists::headings(doc).into_iter().find(|(_, _, t)| t == h.trim()).map(|(b, _, _)| Pos::new(BODY, b, 0))
    } else {
        notes::bookmark_range(doc, name).map(|(a, _)| a)
    }?;
    let c = lay.caret(pos)?;
    let (page, y) = map(c.page, c.y)?;
    Some(PdfTarget::Page { page, y })
}

/// Lesezeichen, Links, Anmerkungen und Felder. `map` rechnet (Seite, y) des Satzes in (Ausgabeseite, y) um und liefert
/// `None` für nicht ausgegebene Seiten; `k` ist der Maßstab der Seite in der Ausgabe.
fn extras(doc: &Doc, lay: &Layout, o: &PdfExport, map: &dyn Fn(usize, f32) -> Option<(usize, f32)>, k: f32) -> PdfOpts {
    let mut r = PdfOpts::default();
    if o.bookmarks {
        for (b, lv, t) in lists::headings(doc) {
            if t.is_empty() {
                continue;
            }
            if let Some(c) = lay.caret(Pos::new(BODY, b, 0)) {
                if let Some((page, y)) = map(c.page, c.y * k) {
                    r.outline.push(PdfOutline { level: lv.clamp(1, 10), title: t, page, y });
                }
            }
        }
    }
    let mut seen_cmt: HashSet<u32> = HashSet::new();
    let mut names: HashSet<String> = HashSet::new();
    for (pi, pg) in lay.pages.iter().enumerate() {
        for it in &pg.items {
            match it {
                Item::Line(l) => {
                    for s in &l.segs {
                        let (out_page, y) = match map(pi, l.y * k) {
                            Some(v) => v,
                            None => continue,
                        };
                        if o.links {
                            let at = Pos::new(l.story, l.b, s.start);
                            let para = doc.para(at);
                            let mut target = None;
                            if s.link {
                                target = para.and_then(|p| p.attr_of(s.start)).and_then(|a| resolve(doc, lay, &a.link, map));
                            } else if s.field {
                                if let Some(Inline::Field(Field::Ref { target: t, .. })) = para.and_then(|p| p.inline_at(s.start)) {
                                    let pos = match t {
                                        RefTarget::Para(id) => doc.reading_order().into_iter().find(|(st, b)| doc.story(*st).para(*b).is_some_and(|p| p.id == *id)).map(|(st, b)| Pos::new(st, b, 0)),
                                        RefTarget::Bookmark(n) => notes::bookmark_range(doc, n).map(|(a, _)| a),
                                        RefTarget::Note(id) => notes::note_anchor(doc, *id),
                                    };
                                    target = pos.and_then(|p| lay.caret(p)).and_then(|c| map(c.page, c.y * k)).map(|(page, y)| PdfTarget::Page { page, y });
                                }
                            }
                            if let Some(target) = target {
                                r.links.push(PdfLink { page: out_page, x: s.x * k, y, w: s.w * k, h: l.h * k, target });
                            }
                        }
                        if o.comments == CommentsOut::Annot && s.cmt != 0 && seen_cmt.insert(s.cmt) {
                            if let Some(c) = doc.comments.iter().find(|c| c.id == s.cmt) {
                                let mut text = richtext::plain(&c.text);
                                for rp in &c.replies {
                                    text.push_str(&format!("\n{}: {}", rp.author, richtext::plain(&rp.text)));
                                }
                                r.notes.push(PdfNote { page: out_page, x: s.x * k, y, author: c.author.clone(), text });
                            }
                        }
                    }
                }
                Item::Inline(ib) if o.forms => {
                    if let Some(Inline::Control(c)) = doc.para(doc.clamp(ib.pos)).and_then(|p| p.inline_at(ib.pos.o)) {
                        let check = matches!(c.kind, ControlKind::Check | ControlKind::Radio);
                        if check || matches!(c.kind, ControlKind::Text | ControlKind::Number | ControlKind::Date | ControlKind::Combo | ControlKind::List) {
                            if let Some((page, y)) = map(pi, ib.r.y * k) {
                                let mut name = if c.name.is_empty() { format!("Feld{}", names.len() + 1) } else { c.name.clone() };
                                while !names.insert(name.clone()) {
                                    name.push('_');
                                }
                                r.fields.push(PdfField { page, x: ib.r.x * k, y, w: ib.r.w * k, h: ib.r.h * k, name, value: c.value.clone(), check });
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    r
}

fn apply_open(r: &mut PdfOpts, o: &PdfExport, pages: usize) {
    r.first_page = o.first_page.saturating_sub(1).min(pages.saturating_sub(1));
    r.zoom = o.zoom;
    r.layout = o.layout;
    r.show_outline = o.show_outline;
    r.fit_window = o.fit_window;
    r.jpeg = o.jpeg;
    r.max_dpi = o.max_dpi;
    r.lang = "de-DE".into();
    if o.encrypted() {
        r.crypt = Some(PdfCrypt { user: o.user_pw.clone(), owner: o.owner_pw.clone(), print: o.allow_print, copy: o.allow_copy, modify: o.allow_modify, annotate: o.allow_annot });
    }
}

/// Zellen aller Tabellen: Story der Zelle → (Tabelle, Zeile, Spalte, Kopfzeile).
fn cell_map(doc: &Doc) -> HashMap<u32, (usize, usize, usize, bool)> {
    let mut m = HashMap::new();
    let mut n = 0usize;
    for st in doc.stories.values() {
        for b in &st.blocks {
            if let Block::Table(t) = b {
                for (ri, row) in t.rows.iter().enumerate() {
                    for (ci, c) in row.cells.iter().enumerate() {
                        m.insert(c.story, (n, ri, ci, ri < t.p.header_rows as usize));
                    }
                }
                n += 1;
            }
        }
    }
    m
}

/// Sammelt Tags und eingebetteten Text für eine Ausgabeseite (`out`), deren Befehle bei `offset` beginnen.
struct Tagger<'a> {
    doc: &'a Doc,
    cells: HashMap<u32, (usize, usize, usize, bool)>,
    paras: HashMap<(u32, usize), usize>,
    tables: HashMap<usize, usize>,
    rows: HashMap<(usize, usize), usize>,
    tds: HashMap<(usize, usize, usize), usize>,
    /// Eingebettete Schriften (stabiler Name, Index wie in `PdfOpts::fonts`).
    fonts: Vec<&'static str>,
}

impl<'a> Tagger<'a> {
    fn new(doc: &'a Doc) -> Self {
        Tagger { doc, cells: cell_map(doc), paras: HashMap::new(), tables: HashMap::new(), rows: HashMap::new(), tds: HashMap::new(), fonts: Vec::new() }
    }

    fn elem(r: &mut PdfOpts, role: &str, alt: &str, parent: Option<usize>) -> usize {
        r.structs.push(PdfStruct { role: role.into(), alt: alt.into(), parent });
        r.structs.len() - 1
    }

    /// Element für einen Absatz (legt Tabelle, Zeile und Zelle bei Bedarf an).
    fn para_elem(&mut self, r: &mut PdfOpts, story: u32, b: usize) -> usize {
        if let Some(&e) = self.paras.get(&(story, b)) {
            return e;
        }
        let parent = match self.cells.get(&story).copied() {
            Some((t, row, col, head)) => {
                let te = match self.tables.get(&t) {
                    Some(&e) => e,
                    None => {
                        let e = Self::elem(r, "Table", "", None);
                        self.tables.insert(t, e);
                        e
                    }
                };
                let re = match self.rows.get(&(t, row)) {
                    Some(&e) => e,
                    None => {
                        let e = Self::elem(r, "TR", "", Some(te));
                        self.rows.insert((t, row), e);
                        e
                    }
                };
                Some(match self.tds.get(&(t, row, col)) {
                    Some(&e) => e,
                    None => {
                        let e = Self::elem(r, if head { "TH" } else { "TD" }, "", Some(re));
                        self.tds.insert((t, row, col), e);
                        e
                    }
                })
            }
            None => None,
        };
        let role = match self.doc.story(story).para(b) {
            Some(p) => match self.doc.styles.para_fmt(p).outline_level {
                0 => "P".to_string(),
                lv => format!("H{}", lv.min(6)),
            },
            None => "P".into(),
        };
        let e = Self::elem(r, &role, "", parent);
        self.paras.insert((story, b), e);
        e
    }

    fn page(&mut self, r: &mut PdfOpts, o: &PdfExport, out: usize, offset: usize, rec: &render::OpRec) {
        if o.tagged {
            for &(story, b, a, e) in &rec.lines {
                if a >= e {
                    continue;
                }
                let root_ok = self.doc.stories.get(&story).is_some();
                if !root_ok {
                    continue;
                }
                let el = self.para_elem(r, story, b);
                r.marks.push(PdfMark { page: out, start: a + offset, end: e + offset, elem: el });
            }
            for &(id, a, e) in &rec.frames {
                let Some(f) = self.doc.frames.get(&id) else { continue };
                if a >= e || !matches!(f.kind, FrameKind::Image(_)) {
                    continue;
                }
                let alt = if f.alt.is_empty() { f.name.clone() } else { f.alt.clone() };
                let el = Self::elem(r, "Figure", &alt, None);
                r.marks.push(PdfMark { page: out, start: a + offset, end: e + offset, elem: el });
            }
        }
        if o.embed_fonts {
            for run in &rec.runs {
                // Schrift des Laufs: die Dokumentschrift oder – wenn alle Zeichen aus derselben Ausweichschrift für
                // Hebräisch/Arabisch kommen – diese; gemischte Läufe bleiben Umrisse.
                let mut face: Option<(&'static str, &'static [u8])> = None;
                let mut ok = true;
                for (c, _) in &run.chars {
                    if c.is_whitespace() || c.is_control() {
                        continue;
                    }
                    match super::fonts::face_data_for(run.font, *c) {
                        Some(f) if face.is_none_or(|g| g.0 == f.0) => face = Some(f),
                        _ => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    continue;
                }
                let (fid, fdata) = face.unwrap_or((run.font.id(), run.font.data()));
                let fi = match self.fonts.iter().position(|k| *k == fid) {
                    Some(i) => i,
                    None => {
                        self.fonts.push(fid);
                        r.fonts.push(fdata);
                        self.fonts.len() - 1
                    }
                };
                r.texts.push(PdfText { page: out, op: run.op + offset, font: fi, size: run.size, sx: run.sx, color: run.color, base: run.base, chars: run.chars.clone() });
            }
        }
    }
}

/// Rechteck um eine Seite (Hilfslinie beim Mehrfachdruck).
fn frame_op(ops: &mut Vec<VOp>, x: f32, y: f32, w: f32, h: f32) {
    let mut pb = PathBuilder::new();
    if let Some(rc) = SkRect::from_xywh(x, y, w, h) {
        pb.push_rect(rc);
    }
    if let Some(path) = pb.finish() {
        ops.push(VOp::Stroke { path, color: 0xFF909090, width: 0.5, round_cap: false, dash: None });
    }
}

/// PDF für Export und Druck. `plan` bestimmt Seiten und Anordnung; `None` = alle Seiten, eine je Blatt.
/// `lay` gehört zu `doc` (für den Druck ggf. mit eingeblendetem versteckten Text gesetzt, siehe [`printing::prepare_doc`]).
pub fn render_pdf(doc: &Doc, lay: &Layout, title: &str, imgs: &Images, o: &PdfExport, plan: Option<&Plan>, cp: CommentPrint) -> Vec<u8> {
    let total = lay.pages.len();
    let default_plan = Plan::default();
    let plan = plan.unwrap_or(&default_plan);
    let comments = match (cp, o.comments) {
        (CommentPrint::Margin, _) | (_, CommentsOut::Margin) => CommentsOut::Margin,
        (CommentPrint::End, _) | (_, CommentsOut::End) => CommentsOut::End,
        (_, c) => c,
    };
    let o = &PdfExport { comments, ..o.clone() };
    let order = printing::page_order(total, plan);
    let simple = plan.per_sheet <= 1 && !plan.booklet && plan.copies <= 1;
    if simple {
        let k = if comments == CommentsOut::Margin { 0.72 } else { 1.0 };
        let mut pages: Vec<(Vec<VOp>, f32, f32)> = Vec::new();
        let rich = (o.tagged || o.embed_fonts) && comments != CommentsOut::Margin;
        let mut tagger = Tagger::new(doc);
        let mut tags = PdfOpts::default();
        for &i in &order {
            if rich {
                let Some(pg) = lay.pages.get(i) else { continue };
                let mut ops = Vec::new();
                rect_op(&mut ops, 0.0, 0.0, pg.w, pg.h, 0xFFFF_FFFF);
                let offset = ops.len();
                let (pops, rec) = render::page_ops_rec(doc, lay, i, imgs);
                ops.extend(pops);
                tagger.page(&mut tags, o, pages.len(), offset, &rec);
                pages.push((ops, pg.w, pg.h));
                continue;
            }
            let Some((ops, w, h)) = render::paper_ops(doc, lay, i, imgs) else { continue };
            if comments == CommentsOut::Margin {
                let ids = comments_on(lay, i);
                let mut v = vec![VOp::Save];
                v.extend(transform_ops(ops, Transform::from_scale(k, k)));
                v.push(VOp::Restore);
                let mw = w - w * k - 6.0;
                if !ids.is_empty() && mw > 40.0 {
                    let td = text_doc(&printing::comment_lines(doc, &ids), mw, h, 3.0, 7.0);
                    let tl = layout::layout(&td, &layout::Cx::default());
                    if let Some(tp) = render::paper_ops(&td, &tl, 0, &Images::new()) {
                        // weißes Papier der Textseite weglassen: nur Text, rechts neben der verkleinerten Seite
                        let t_ops: Vec<VOp> = render::page_ops(&td, &tl, 0, &Images::new());
                        let _ = tp;
                        v.extend(transform_ops(t_ops, Transform::from_translate(w * k + 3.0, 0.0)));
                    }
                }
                pages.push((v, w, h));
            } else {
                pages.push((ops, w, h));
            }
        }
        if comments == CommentsOut::End {
            let ids = notes::comments_in_order(doc);
            if !ids.is_empty() {
                let (w, h) = pages.last().map(|p| (p.1, p.2)).unwrap_or((595.28, 841.89));
                let mut lines = vec!["Kommentare".to_string(), String::new()];
                lines.extend(printing::comment_lines(doc, &ids));
                let td = text_doc(&lines, w, h, 56.7, 10.0);
                let tl = layout::layout(&td, &layout::Cx::default());
                for i in 0..tl.pages.len() {
                    if let Some(p) = render::paper_ops(&td, &tl, i, &Images::new()) {
                        pages.push(p);
                    }
                }
            }
        }
        let n = pages.len();
        let first_of: Vec<usize> = order.clone();
        let map = move |p: usize, y: f32| first_of.iter().position(|x| *x == p).map(|i| (i, y));
        let mut ex = extras(doc, lay, o, &map, k);
        apply_open(&mut ex, o, n);
        ex.structs = tags.structs;
        ex.marks = tags.marks;
        ex.texts = tags.texts;
        ex.fonts = tags.fonts;
        return pdfv::pdf_ex(&pages, o.pdfa, title, &ex);
    }
    // Mehrere Seiten je Blatt oder Broschüre
    let sheets = printing::sheets(total, plan);
    let base = order.first().and_then(|i| lay.pages.get(*i)).map(|p| (p.w, p.h)).unwrap_or((595.28, 841.89));
    let mut out: Vec<(Vec<VOp>, f32, f32)> = Vec::new();
    for sh in &sheets {
        let landscape = sh.cols > sh.rows;
        let (sw, shh) = if landscape { (base.0.max(base.1), base.0.min(base.1)) } else { base };
        let (cw, ch) = (sw / sh.cols as f32, shh / sh.rows as f32);
        let mut ops = Vec::new();
        rect_op(&mut ops, 0.0, 0.0, sw, shh, 0xFFFF_FFFF);
        for (n, cell) in sh.cells.iter().enumerate() {
            let Some(pi) = cell else { continue };
            let Some((pops, pw, ph)) = render::paper_ops(doc, lay, *pi, imgs) else { continue };
            let m = if plan.booklet { 0.0 } else { 6.0 };
            let s = ((cw - 2.0 * m) / pw).min((ch - 2.0 * m) / ph).max(0.01);
            let (tx, ty) = ((n % sh.cols) as f32 * cw + (cw - pw * s) / 2.0, (n / sh.cols) as f32 * ch + (ch - ph * s) / 2.0);
            ops.push(VOp::Save);
            ops.extend(transform_ops(pops, Transform::from_row(s, 0.0, 0.0, s, tx, ty)));
            ops.push(VOp::Restore);
            if !plan.booklet && sh.cells.len() > 1 {
                frame_op(&mut ops, tx, ty, pw * s, ph * s);
            }
        }
        out.push((ops, sw, shh));
    }
    let mut ex = PdfOpts::default();
    apply_open(&mut ex, o, out.len());
    ex.jpeg = o.jpeg;
    ex.max_dpi = o.max_dpi;
    pdfv::pdf_ex(&out, o.pdfa, title, &ex)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit;
    use crate::ownwrite::Break;
    use crate::ownwrite::layout::{layout, Cx};

    fn doc_with_pages(n: usize) -> Doc {
        let mut text = String::new();
        for i in 0..n {
            if i > 0 {
                text.push('\n');
            }
            text.push_str(&format!("Seite {}", i + 1));
        }
        let mut d = super::super::io::text::import_text(&text);
        for b in 1..n {
            if let Some(p) = d.story_mut(BODY).para_mut(b) {
                p.p.break_before = Some(Break::Page);
            }
        }
        d
    }

    fn count(b: &[u8], pat: &str) -> usize {
        String::from_utf8_lossy(b).matches(pat).count()
    }

    #[test]
    fn seitenbereich_und_blatt() {
        let d = doc_with_pages(5);
        let lay = layout(&d, &Cx::default());
        assert_eq!(lay.pages.len(), 5);
        let imgs = Images::new();
        let all = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), None, CommentPrint::None);
        assert_eq!(count(&all, "/Type /Page /Parent"), 5);
        let plan = Plan { pages: vec![0, 1, 2], parity: printing::Parity::Odd, ..Plan::default() };
        let p = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), Some(&plan), CommentPrint::None);
        assert_eq!(count(&p, "/Type /Page /Parent"), 2);
        let plan = Plan { per_sheet: 4, ..Plan::default() };
        let p = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), Some(&plan), CommentPrint::None);
        assert_eq!(count(&p, "/Type /Page /Parent"), 2);
        let plan = Plan { booklet: true, ..Plan::default() };
        let p = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), Some(&plan), CommentPrint::None);
        assert_eq!(count(&p, "/Type /Page /Parent"), 4);
        let plan = Plan { copies: 3, ..Plan::default() };
        let p = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), Some(&plan), CommentPrint::None);
        assert_eq!(count(&p, "/Type /Page /Parent"), 15);
    }

    #[test]
    fn lesezeichen_links_und_anmerkungen() {
        let mut d = doc_with_pages(3);
        for b in 0..3 {
            edit::set_para_style(&mut d, Pos::body(b, 0), Pos::body(b, 0), "Überschrift 1");
        }
        edit::set_link(&mut d, Pos::body(0, 0), Pos::body(0, 5), "https://example.org/");
        edit::set_link(&mut d, Pos::body(1, 0), Pos::body(1, 5), "#|Seite 3");
        notes::add_comment(&mut d, Pos::body(2, 0), Pos::body(2, 5), "Anna", "2026-01-01T10:00", "Ein [b]Kommentar[/b]");
        let lay = layout(&d, &Cx::default());
        let o = PdfExport { comments: CommentsOut::Annot, show_outline: true, first_page: 2, zoom: PdfZoom::FitPage, ..PdfExport::default() };
        let p = render_pdf(&d, &lay, "T", &Images::new(), &o, None, CommentPrint::None);
        assert_eq!(count(&p, "/Type /Outlines"), 1);
        assert_eq!(count(&p, "/Title (Seite "), 3);
        assert!(count(&p, "/URI (https://example.org/)") == 1);
        assert!(count(&p, "/Subtype /Link") >= 2);
        assert!(count(&p, "/Dest [") >= 4);
        assert_eq!(count(&p, "/Subtype /Text"), 1);
        assert!(String::from_utf8_lossy(&p).contains("/Contents (Ein Kommentar)"));
        assert!(count(&p, "/OpenAction [") == 1 && count(&p, "/PageMode /UseOutlines") == 1);
        // ohne Optionen keine Zusätze
        let o = PdfExport { bookmarks: false, links: false, ..PdfExport::default() };
        let q = render_pdf(&d, &lay, "T", &Images::new(), &o, None, CommentPrint::None);
        assert_eq!(count(&q, "/Type /Outlines") + count(&q, "/Subtype /Link"), 0);
    }

    #[test]
    fn kommentare_am_rand_und_am_ende() {
        let mut d = doc_with_pages(2);
        notes::add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 5), "Anna", "2026-01-01T10:00", "Bitte prüfen");
        let lay = layout(&d, &Cx::default());
        let imgs = Images::new();
        let end = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), None, CommentPrint::End);
        assert_eq!(count(&end, "/Type /Page /Parent"), 3);
        let m = render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), None, CommentPrint::Margin);
        assert_eq!(count(&m, "/Type /Page /Parent"), 2);
        assert!(m.len() > render_pdf(&d, &lay, "T", &imgs, &PdfExport::default(), None, CommentPrint::None).len());
    }

    #[test]
    fn leeres_dokument_und_bildoptionen() {
        let d = Doc::default();
        let lay = layout(&d, &Cx::default());
        let o = PdfExport { jpeg: 70, max_dpi: 150, forms: true, ..PdfExport::default() };
        let p = render_pdf(&d, &lay, "", &Images::new(), &o, Some(&Plan { pages: vec![7], ..Plan::default() }), CommentPrint::End);
        assert!(p.starts_with(b"%PDF-"));
    }

    #[test]
    fn rtl_absatz_hebraeisch_arabisch_ohne_platzhalter_und_eingebettet() {
        let mut d = super::super::io::text::import_text("שלום עולם\nمرحبا بالعالم لا");
        d.repair();
        for b in 0..2 {
            if let Some(p) = d.story_mut(BODY).para_mut(b) {
                p.p.dir = Some(crate::ownwrite::props::TextDir::Rtl);
            }
        }
        let lay = layout(&d, &Cx::default());
        let (_, rec) = render::page_ops_rec(&d, &lay, 0, &Images::new());
        let mut seen = 0;
        for run in &rec.runs {
            for (c, _) in &run.chars {
                if c.is_whitespace() || c.is_control() {
                    continue;
                }
                seen += 1;
                assert!(super::super::fonts::face_data_for(run.font, *c).is_some(), "keine Glyphe (.notdef) für {c:?} U+{:04X}", *c as u32);
            }
        }
        assert!(seen >= 15, "Zeichen gesetzt: {seen}");
        // Arabisch wird in Präsentationsformen gesetzt
        assert!(rec.runs.iter().any(|r| r.chars.iter().any(|(c, _)| ('\u{FE70}'..='\u{FEFF}').contains(c))));
        let o = PdfExport { embed_fonts: true, ..PdfExport::default() };
        let b = render_pdf(&d, &lay, "T", &Images::new(), &o, None, CommentPrint::None);
        assert!(count(&b, "/CIDFontType2") >= 2, "Hebräisch und Arabisch als eingebettete Schriften");
    }

    #[test]
    fn pdf_tagged_schriften_kennwort() {
        let mut d = super::super::io::text::fixtures::rich_doc().0;
        d.repair();
        let lay = layout(&d, &Cx::default());
        let o = PdfExport { tagged: true, embed_fonts: true, ..PdfExport::default() };
        let b = render_pdf(&d, &lay, "T", &Images::new(), &o, None, CommentPrint::None);
        assert!(count(&b, "/Type /StructTreeRoot") == 1, "Strukturbaum");
        assert!(count(&b, "/S /H1") >= 1 && count(&b, "/S /P ") >= 1);
        assert!(count(&b, "/S /Table") >= 1 && count(&b, "/S /TD") >= 1);
        // Inhaltsströme entpacken und die Markierungen zählen
        let mut content = String::new();
        let mut rest = &b[..];
        while let Some(i) = rest.windows(7).position(|w| w == b"stream\n") {
            let body = &rest[i + 7..];
            let Some(e) = body.windows(10).position(|w| w == b"\nendstream") else { break };
            if let Ok(v) = miniz_oxide::inflate::decompress_to_vec_zlib(&body[..e]) {
                content.push_str(&String::from_utf8_lossy(&v));
            }
            rest = &body[e..];
        }
        assert!(content.matches("BDC").count() >= 3, "markierte Inhalte");
        assert_eq!(content.matches("BDC").count(), content.matches("EMC").count());
        assert!(content.contains("Tf") && content.contains("Tj"), "echter Text");
        assert!(count(&b, "/Type /MCR") >= 3);
        assert!(count(&b, "/CIDFontType2") >= 1);
        let (back, _) = super::super::io::pdfin::import(&b, "").unwrap();
        let text: String = back.body().blocks.iter().filter_map(|b| if let Block::Para(p) = b { Some(p.text()) } else { None }).collect::<Vec<_>>().join(" ");
        assert!(text.contains("Hauptüberschrift"), "{text}");
        // PDF/A und Kennwort
        let a = render_pdf(&d, &lay, "T", &Images::new(), &PdfExport { pdfa: true, ..PdfExport::default() }, None, CommentPrint::None);
        assert!(count(&a, "GTS_PDFA1") == 1);
        let o = PdfExport { user_pw: "x".into(), allow_copy: false, embed_fonts: true, ..PdfExport::default() };
        assert!(o.encrypted());
        let e = render_pdf(&d, &lay, "T", &Images::new(), &o, None, CommentPrint::None);
        assert!(count(&e, "/Encrypt ") == 1);
        assert!(super::super::io::pdfin::import(&e, "").is_err());
        assert!(super::super::io::pdfin::import(&e, "x").is_ok());
    }
}
