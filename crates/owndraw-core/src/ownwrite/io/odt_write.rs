//! ODT schreiben, Teil 2: content.xml (Text), styles.xml, meta.xml, settings.xml, Manifest und Paket.

use super::util::*;
use super::wstyle::*;
use crate::ownwrite::io::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

const MAX_DEPTH: usize = 24;

/// Rendert Diagramme, Zeichnungen, Formeln und Schriftgrafik als PNG (doppelte Auflösung).
fn object_png(doc: &Doc, frame: &Frame, imgs: &Images) -> Option<Vec<u8>> {
    crate::ownwrite::objects::frame_png(doc, frame, 2.0, imgs)
}

fn iso_out(s: &str) -> String {
    if s.len() == 16 && s.contains('T') {
        format!("{s}:00")
    } else {
        s.to_string()
    }
}

fn a(k: &str, v: &str) -> String {
    format!(" {k}=\"{}\"", esc(v))
}

fn sniff(b: &[u8]) -> (&'static str, &'static str) {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        ("image/png", "png")
    } else if b.starts_with(&[0xFF, 0xD8]) {
        ("image/jpeg", "jpg")
    } else if b.starts_with(b"GIF8") {
        ("image/gif", "gif")
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        ("image/webp", "webp")
    } else if b.starts_with(b"BM") {
        ("image/bmp", "bmp")
    } else if b.starts_with(b"<svg") || b.starts_with(b"<?xml") {
        ("image/svg+xml", "svg")
    } else {
        ("image/png", "png")
    }
}

/// Zustand der offenen Listen beim Schreiben einer Blockfolge.
#[derive(Default)]
struct LState {
    /// Je offener Ebene: 0 = kein Eintrag offen, 1 = Eintrag, 2 = Kopfeintrag.
    kinds: Vec<u8>,
    style: String,
}

struct W<'a> {
    doc: &'a Doc,
    imgs: &'a Images,
    fonts: Fonts,
    auto: Auto,
    auto_s: Auto,
    pics: Vec<(String, Vec<u8>)>,
    pic_map: HashMap<String, String>,
    regions: String,
    n_reg: usize,
    seq: BTreeMap<String, u32>,
    notes_n: [u32; 2],
    ref_paras: HashSet<u32>,
    seq_refs: HashMap<u32, String>,
    bm_ends: HashSet<String>,
    vars: BTreeSet<String>,
    users: BTreeSet<String>,
    names: HashSet<String>,
    /// Vergebene Rahmennamen (für Verweise wie `draw:chain-next-name`).
    fnames: HashMap<u32, String>,
    cur_pid: u32,
    list_seen: HashSet<String>,
    depth: usize,
    n_sec: usize,
    n_tbl: usize,
    first_done: bool,
}

/// Teile des Dokuments als XML und die Bilder.
struct Parts {
    styles: String,
    content: String,
    meta: String,
    settings: String,
    pics: Vec<(String, Vec<u8>)>,
}

fn build(doc: &Doc, imgs: &Images) -> Parts {
    let mut w = W {
        doc,
        imgs,
        fonts: Fonts::default(),
        auto: Auto::default(),
        auto_s: Auto::default(),
        pics: Vec::new(),
        pic_map: HashMap::new(),
        regions: String::new(),
        n_reg: 0,
        seq: BTreeMap::new(),
        notes_n: [0; 2],
        ref_paras: HashSet::new(),
        seq_refs: HashMap::new(),
        bm_ends: HashSet::new(),
        vars: BTreeSet::new(),
        users: BTreeSet::new(),
        names: HashSet::new(),
        fnames: HashMap::new(),
        cur_pid: 0,
        list_seen: HashSet::new(),
        depth: 0,
        n_sec: 0,
        n_tbl: 0,
        first_done: false,
    };
    w.prepass();
    let styles = w.styles_xml();
    let content = w.content_xml();
    let meta = w.meta_xml();
    let settings = w.settings_xml();
    Parts { styles, content, meta, settings, pics: w.pics }
}

/// Medientyp normaler Textdokumente und der Vorlagen.
pub(super) const MIME_TEXT: &str = "application/vnd.oasis.opendocument.text";
pub(super) const MIME_TEMPLATE: &str = "application/vnd.oasis.opendocument.text-template";
/// Medientyp des Globaldokuments (.odm).
pub(super) const MIME_MASTER: &str = "application/vnd.oasis.opendocument.text-master";

/// Schreibt das Paket.
pub(super) fn run(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    run_as(doc, imgs, MIME_TEXT)
}

/// Schreibt das Paket mit dem Medientyp `mime` (Dokument oder Vorlage).
pub(super) fn run_as(doc: &Doc, imgs: &Images, mime: &str) -> Result<Vec<u8>, String> {
    let Parts { styles, content, meta, settings, pics } = build(doc, imgs);
    let mut manifest = format!(r#"<?xml version="1.0" encoding="UTF-8"?><manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:version="1.3" manifest:media-type="{mime}"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="styles.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="meta.xml" manifest:media-type="text/xml"/><manifest:file-entry manifest:full-path="settings.xml" manifest:media-type="text/xml"/>"#);
    for (n, b) in &pics {
        let mt = if n.starts_with("Media/") { crate::ownwrite::media::mime_of(n) } else { sniff(b).0 };
        manifest.push_str(&format!(r#"<manifest:file-entry manifest:full-path="{}" manifest:media-type="{}"/>"#, esc(n), mt));
    }
    manifest.push_str("</manifest:manifest>");
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, data: &[u8], opt: SimpleFileOptions| -> Result<(), String> {
        z.start_file(name, opt).map_err(|e| e.to_string())?;
        z.write_all(data).map_err(|e| e.to_string())
    };
    put("mimetype", mime.as_bytes(), stored)?;
    put("META-INF/manifest.xml", manifest.as_bytes(), deflated)?;
    put("content.xml", content.as_bytes(), deflated)?;
    put("styles.xml", styles.as_bytes(), deflated)?;
    put("meta.xml", meta.as_bytes(), deflated)?;
    put("settings.xml", settings.as_bytes(), deflated)?;
    for (n, b) in &pics {
        put(n, b, stored)?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Inneres eines Elements `<tag>…</tag>` (leer bei `<tag/>` oder wenn es fehlt).
fn inner<'a>(xml: &'a str, tag: &str) -> &'a str {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    match (xml.find(&open), xml.rfind(&close)) {
        (Some(a), Some(b)) if a + open.len() <= b => &xml[a + open.len()..b],
        _ => "",
    }
}

/// Schreibt eine flache XML-Datei (.fodt): alles in einem Dokument, Bilder als Base64.
pub(super) fn run_flat(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    let Parts { styles, content, meta, settings, pics } = build(doc, imgs);
    // Schriften: die des Inhalts (zuletzt gesammelt, enthalten die der Vorlagen)
    let fonts = inner(&content, "office:font-face-decls");
    let auto = format!("{}{}", inner(&styles, "office:automatic-styles"), inner(&content, "office:automatic-styles"));
    let mut body = inner(&content, "office:body").to_string();
    // Bilder einbetten: <draw:image xlink:href="Pictures/x" …/> → <draw:image><office:binary-data>…
    for (name, bytes) in &pics {
        let key = format!("<draw:image xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>", esc(name));
        let b64 = crate::ownwrite::io::text::b64_enc(bytes);
        body = body.replace(&key, &format!("<draw:image><office:binary-data>{b64}</office:binary-data></draw:image>"));
    }
    let out = format!(
        "{HEAD}<office:document {NS} office:version=\"1.3\" office:mimetype=\"{MIME_TEXT}\"><office:meta>{}</office:meta><office:settings>{}</office:settings><office:font-face-decls>{fonts}</office:font-face-decls><office:styles>{}</office:styles><office:automatic-styles>{auto}</office:automatic-styles><office:master-styles>{}</office:master-styles><office:body>{body}</office:body></office:document>",
        inner(&meta, "office:meta"),
        inner(&settings, "office:settings"),
        inner(&styles, "office:styles"),
        inner(&styles, "office:master-styles"),
    );
    Ok(out.into_bytes())
}

const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;

impl<'a> W<'a> {
    /// Vorarbeit: Ziele von Querverweisen, Bereichsmarken.
    fn prepass(&mut self) {
        for st in self.doc.stories.values() {
            for b in &st.blocks {
                let Block::Para(p) = b else { continue };
                let mut seq: Option<String> = None;
                for r in &p.runs {
                    match &r.a.inl {
                        Some(Inline::Field(Field::Ref { target: RefTarget::Para(id), .. })) => {
                            self.ref_paras.insert(*id);
                        }
                        Some(Inline::Field(Field::Seq { cat })) if seq.is_none() => seq = Some(cat.clone()),
                        Some(Inline::BookmarkEnd(n)) => {
                            self.bm_ends.insert(n.clone());
                        }
                        _ => {}
                    }
                }
                if let (true, Some(c)) = (p.id != 0, seq) {
                    self.seq_refs.insert(p.id, c);
                }
            }
        }
    }

    /// Name eines Rahmens, einmal vergeben und danach gleich.
    fn frame_name(&mut self, id: u32) -> String {
        if let Some(n) = self.fnames.get(&id) {
            return n.clone();
        }
        let base = self.doc.frames.get(&id).map(|f| f.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| format!("Frame{id}"));
        let n = self.unique(&base, id);
        self.fnames.insert(id, n.clone());
        n
    }

    fn unique(&mut self, base: &str, id: u32) -> String {
        if self.names.insert(base.to_string()) {
            return base.to_string();
        }
        let n = format!("{base}_{id}");
        self.names.insert(n.clone());
        n
    }

    // ------------------------------------------------------------ content.xml

    fn content_xml(&mut self) -> String {
        self.depth = 0;
        let mut body = String::new();
        let page_frames: Vec<u32> = self.doc.frames.iter().filter(|(_, f)| f.anchor == Anchor::Page).map(|(i, _)| *i).collect();
        for id in page_frames {
            body.push_str(&self.frame_xml(id));
        }
        let blocks: Vec<Block> = self.doc.body().blocks.clone();
        body.push_str(&self.blocks_xml(&blocks, true));
        let mut decls = String::new();
        if !self.doc.xforms.is_empty() {
            decls.push_str(&format!("<office:forms>{}</office:forms>", crate::ownwrite::xforms::to_odf(&self.doc.xforms)));
        }
        if !self.regions.is_empty() || self.doc.set.track {
            decls.push_str(&format!("<text:tracked-changes text:track-changes=\"{}\">{}</text:tracked-changes>", self.doc.set.track, self.regions));
        }
        if !self.vars.is_empty() {
            decls.push_str("<text:variable-decls>");
            for v in &self.vars {
                decls.push_str(&format!("<text:variable-decl office:value-type=\"string\" text:name=\"{}\"/>", esc(v)));
            }
            decls.push_str("</text:variable-decls>");
        }
        if !self.users.is_empty() || !self.doc.user_fields.is_empty() {
            decls.push_str("<text:user-field-decls>");
            for u in &self.doc.user_fields {
                if u.num {
                    let v = crate::ownwrite::cond::parse_num(&u.value).unwrap_or(0.0);
                    decls.push_str(&format!("<text:user-field-decl office:value-type=\"float\" office:value=\"{v}\" text:name=\"{}\"/>", esc(&u.name)));
                } else {
                    decls.push_str(&format!("<text:user-field-decl office:value-type=\"string\" office:string-value=\"{}\" text:name=\"{}\"/>", esc(&u.value), esc(&u.name)));
                }
            }
            decls.push_str("</text:user-field-decls>");
        }
        if !self.seq.is_empty() {
            decls.push_str("<text:sequence-decls>");
            for c in self.seq.keys() {
                decls.push_str(&format!("<text:sequence-decl text:display-outline-level=\"0\" text:name=\"{}\"/>", esc(c)));
            }
            decls.push_str("</text:sequence-decls>");
        }
        format!("{HEAD}<office:document-content {NS} office:version=\"1.3\">{}<office:automatic-styles>{}</office:automatic-styles><office:body><office:text>{decls}{body}</office:text></office:body></office:document-content>", self.fonts.decls(), self.auto.items.join(""))
    }

    // ------------------------------------------------------------ Blöcke

    fn story_xml(&mut self, sid: u32, default_style: &str) -> String {
        if self.depth >= MAX_DEPTH {
            return String::new();
        }
        self.depth += 1;
        let blocks: Vec<Block> = self.doc.story(sid).blocks.clone();
        let mut o = self.blocks_xml(&blocks, false);
        if o.is_empty() {
            o = format!("<text:p text:style-name=\"{}\"/>", odf_name(Fam::Para, default_style));
        }
        self.depth -= 1;
        o
    }

    /// Blockfolge mit Bereichen; `body` = Haupttext (erste Seitenvorlage am ersten Absatz).
    fn blocks_xml(&mut self, blocks: &[Block], body: bool) -> String {
        let mut o = String::new();
        let mut i = 0;
        while i < blocks.len() {
            let sec = blocks[i].sec();
            let mut j = i + 1;
            while j < blocks.len() && blocks[j].sec() == sec && sec != 0 {
                j += 1;
            }
            if sec == 0 || !self.doc.sections.contains_key(&sec) {
                let end = if sec == 0 { j } else { i + 1 };
                o.push_str(&self.blocks_plain(&blocks[i..end], body && i == 0));
                i = end;
                continue;
            }
            o.push_str(&self.section_xml(sec, &blocks[i..j], body && i == 0));
            i = j;
        }
        o
    }

    fn section_xml(&mut self, id: u32, blocks: &[Block], first_body: bool) -> String {
        let Some(s) = self.doc.sections.get(&id).cloned() else { return self.blocks_plain(blocks, first_body) };
        self.n_sec += 1;
        let name = self.unique(&if s.name.is_empty() { format!("Section{}", self.n_sec) } else { s.name.clone() }, id);
        let mut props = String::new();
        if s.protect {
            props.push_str(&a("style:editable", "false"));
        }
        if s.bg != 0 || s.fill.is_set() {
            props.push_str(&a("fo:background-color", &hex(if s.fill.is_set() { s.fill.approx() } else { s.bg })));
            props.push_str(&fill_attr(&s.fill));
        }
        if s.indent_l != 0.0 {
            props.push_str(&a("fo:margin-left", &cm(s.indent_l)));
        }
        if s.indent_r != 0.0 {
            props.push_str(&a("fo:margin-right", &cm(s.indent_r)));
        }
        match s.dir {
            TextDir::Rtl => props.push_str(&a("style:writing-mode", "rl-tb")),
            TextDir::Ltr => props.push_str(&a("style:writing-mode", "lr-tb")),
            TextDir::Ttb => props.push_str(&a("style:writing-mode", "tb-rl")),
            TextDir::Inherit => {}
        }
        let cols = columns_xml(&s.cols);
        let sty = self.auto.get("Sect", "section", "", "", &format!("<style:section-properties{props} text:dont-balance-text-columns=\"false\">{cols}</style:section-properties>"));
        let Some(def) = &s.index else {
            let inner = self.blocks_plain(blocks, first_body);
            let mut at = format!(" text:style-name=\"{sty}\" text:name=\"{}\"", esc(&name));
            if s.hidden {
                at.push_str(" text:display=\"none\"");
            }
            if s.protect {
                at.push_str(" text:protected=\"true\"");
            }
            if !s.password.is_empty() {
                at.push_str(&format!(" text:protection-key=\"{}\"", esc(&s.password)));
            }
            if !s.cond.trim().is_empty() && !s.hidden {
                at.push_str(&format!(" text:display=\"condition\" text:condition=\"ooow:{}\"", esc(s.cond.trim())));
            }
            let src = if s.link.is_empty() { String::new() } else { format!("<text:section-source xlink:href=\"{}\" xlink:type=\"simple\"/>", esc(&s.link)) };
            return format!("<text:section{at}>{src}{inner}</text:section>");
        };
        // Verzeichnis: Titelabsatz in `text:index-title`
        let title_idx = match blocks.first() {
            Some(Block::Para(p)) if p.style.ends_with("verzeichnis Überschrift") => Some(0),
            _ => None,
        };
        let body = if title_idx.is_some() {
            let first = self.blocks_plain(&blocks[..1], false);
            let rest = self.blocks_plain(&blocks[1..], false);
            format!("<text:index-title text:style-name=\"{sty}\" text:name=\"{}_Head\">{first}</text:index-title>{rest}", esc(&name))
        } else {
            self.blocks_plain(blocks, first_body)
        };
        let (tag, src) = match def.kind {
            IndexKind::Toc => ("text:table-of-content", "text:table-of-content-source"),
            IndexKind::Alphabetical => ("text:alphabetical-index", "text:alphabetical-index-source"),
            IndexKind::Figures => ("text:illustration-index", "text:illustration-index-source"),
            IndexKind::Objects => ("text:object-index", "text:object-index-source"),
            IndexKind::Tables => ("text:table-index", "text:table-index-source"),
            IndexKind::User => ("text:user-index", "text:user-index-source"),
            IndexKind::Bibliography => ("text:bibliography", "text:bibliography-source"),
        };
        let source = self.index_source(def, src);
        format!("<{tag} text:style-name=\"{sty}\" text:protected=\"{}\" text:name=\"{}\">{source}<text:index-body>{body}</text:index-body></{tag}>", def.protect, esc(&name))
    }

    fn index_source(&mut self, d: &IndexDef, tag: &str) -> String {
        let (head, entry, estyle, base) = match d.kind {
            IndexKind::Toc => ("Contents Heading", "text:table-of-content-entry-template", "Contents ", "Contents"),
            IndexKind::Alphabetical => ("Index Heading", "text:alphabetical-index-entry-template", "Index ", "Index"),
            IndexKind::Figures => ("Illustration Index Heading", "text:illustration-index-entry-template", "Illustration Index ", "Illustration Index"),
            IndexKind::Objects => ("Object index heading", "text:object-index-entry-template", "Object index ", "Object index"),
            IndexKind::Tables => ("Table Index Heading", "text:table-index-entry-template", "Table Index ", "Table Index"),
            IndexKind::User => ("User Index Heading", "text:user-index-entry-template", "User Index ", "User Index"),
            IndexKind::Bibliography => ("Bibliography Heading", "text:bibliography-entry-template", "Bibliography ", "Bibliography"),
        };
        let _ = base;
        let mut at = String::from(" text:index-scope=\"document\" text:relative-tab-stop-position=\"true\"");
        match d.kind {
            IndexKind::Toc => {
                at.push_str(&format!(" text:outline-level=\"{}\" text:use-outline-level=\"{}\" text:use-index-marks=\"{}\" text:use-index-source-styles=\"{}\"", d.levels.clamp(1, 10), d.from_outline, d.from_marks, !d.from_styles.is_empty()));
            }
            IndexKind::Alphabetical => {
                at.push_str(" text:alphabetical-separators=\"true\"");
                if d.case_sensitive {
                    at.push_str(" text:ignore-case=\"false\"");
                }
                if d.main_bold {
                    at.push_str(" text:main-entry-style-name=\"Main_20_index_20_entry\"");
                }
                if d.no_merge || d.pages_ff || d.key_case != 0 || d.keys_as_entries {
                    at.push_str(&format!(" od:index-opts=\"{}{}{}{}\"", d.no_merge as u8, d.pages_ff as u8, d.key_case.min(2), d.keys_as_entries as u8));
                }
            }
            IndexKind::Objects => {
                at.push_str(&format!(" text:use-math-objects=\"{}\" text:use-chart-objects=\"{}\" text:use-draw-objects=\"{}\" text:use-spreadsheet-objects=\"false\" text:use-other-objects=\"false\"", d.objects[0], d.objects[1], d.objects[2]));
            }
            IndexKind::Figures | IndexKind::Tables => {
                let cat = if d.cat.is_empty() { if d.kind == IndexKind::Figures { "Illustration" } else { "Table" } } else { d.cat.as_str() };
                at.push_str(&format!(" text:use-caption=\"true\" text:caption-sequence-name=\"{}\" text:caption-sequence-format=\"caption\"", esc(cat)));
            }
            IndexKind::User => at.push_str(&format!(" text:index-name=\"{}\" text:use-index-marks=\"true\"", esc(&d.name))),
            IndexKind::Bibliography => {}
        }
        let mut o = format!("<{tag}{at}>");
        o.push_str(&format!("<text:index-title-template text:style-name=\"{}\">{}</text:index-title-template>", odf_name(Fam::Para, &format!("{}", de_name_for(head))), esc(&d.title)));
        let leader = if d.leader == ' ' { " ".to_string() } else { d.leader.to_string() };
        let _ = &leader;
        // Reiter „Vorlagen“: gewählte Absatzvorlage der Ebene statt der Standardvorlage
        let lvl_style = |l: usize, default: String| -> String { d.level_styles.get(l.wrapping_sub(1)).filter(|s| !s.trim().is_empty()).map(|s| odf_name(Fam::Para, s)).unwrap_or(default) };
        let tpl = |lvl: String, style: String| -> String {
            use crate::ownwrite::index::{structure_for, Token};
            let mut t = format!("<{entry}{} text:style-name=\"{style}\">", if lvl.is_empty() { String::new() } else { format!(" text:outline-level=\"{lvl}\"") });
            for tok in structure_for(d, lvl.parse().unwrap_or(1)) {
                match tok {
                    Token::LinkStart => t.push_str("<text:index-entry-link-start/>"),
                    Token::LinkEnd => t.push_str("<text:index-entry-link-end/>"),
                    Token::Chapter => t.push_str("<text:index-entry-chapter/>"),
                    Token::Entry => t.push_str("<text:index-entry-text/>"),
                    Token::Page => t.push_str("<text:index-entry-page-number/>"),
                    Token::Tab(fill) => t.push_str(&format!("<text:index-entry-tab-stop style:type=\"right\" style:leader-char=\"{}\"/>", esc(&fill.unwrap_or(' ').to_string()))),
                    Token::Text(s) => t.push_str(&format!("<text:index-entry-span>{}</text:index-entry-span>", esc(&s))),
                }
            }
            t.push_str(&format!("</{entry}>"));
            t
        };
        match d.kind {
            IndexKind::Toc => {
                for l in 1..=d.levels.clamp(1, 10) {
                    o.push_str(&tpl(l.to_string(), lvl_style(l as usize, enc_name(&format!("{estyle}{l}")))));
                }
                let mut lv: Vec<u8> = d.from_styles.iter().map(|x| x.1).collect();
                lv.sort();
                lv.dedup();
                for l in lv {
                    o.push_str(&format!("<text:index-source-styles text:outline-level=\"{l}\">"));
                    for (n, _) in d.from_styles.iter().filter(|x| x.1 == l) {
                        o.push_str(&format!("<text:index-source-style text:style-name=\"{}\"/>", odf_name(Fam::Para, n)));
                    }
                    o.push_str("</text:index-source-styles>");
                }
            }
            IndexKind::Bibliography => {}
            _ => o.push_str(&tpl(if matches!(d.kind, IndexKind::Alphabetical | IndexKind::User) { "1".into() } else { String::new() }, lvl_style(1, enc_name(&format!("{estyle}1"))))),
        }
        o.push_str(&format!("</{tag}>"));
        o
    }

    fn blocks_plain(&mut self, blocks: &[Block], first_body: bool) -> String {
        let mut o = String::new();
        let mut ls = LState::default();
        for (i, b) in blocks.iter().enumerate() {
            match b {
                Block::Para(p) => self.para_listed(p, first_body && i == 0, &mut ls, &mut o),
                Block::Table(t) => {
                    self.close_lists(&mut ls, &mut o, 0);
                    let t = self.table_xml(t);
                    o.push_str(&t);
                }
            }
        }
        self.close_lists(&mut ls, &mut o, 0);
        o
    }

    fn close_lists(&mut self, ls: &mut LState, o: &mut String, keep: usize) {
        while ls.kinds.len() > keep {
            match ls.kinds.pop() {
                Some(1) => o.push_str("</text:list-item>"),
                Some(2) => o.push_str("</text:list-header>"),
                _ => {}
            }
            o.push_str("</text:list>");
        }
        if ls.kinds.is_empty() {
            ls.style.clear();
        }
    }

    fn close_item(ls: &mut LState, o: &mut String) {
        if let Some(k) = ls.kinds.last_mut() {
            match *k {
                1 => o.push_str("</text:list-item>"),
                2 => o.push_str("</text:list-header>"),
                _ => {}
            }
            *k = 0;
        }
    }

    fn para_listed(&mut self, p: &Para, first: bool, ls: &mut LState, o: &mut String) {
        let eff = self.doc.styles.para_fmt(p).list;
        let is_outline = !self.doc.set.outline_list.is_empty() && eff == self.doc.set.outline_list;
        if eff.is_empty() || is_outline {
            self.close_lists(ls, o, 0);
            let x = self.para(p, first);
            o.push_str(&x);
            return;
        }
        let lvl = (p.level as usize).min(9);
        let want = lvl + 1;
        if !ls.kinds.is_empty() && (ls.style != eff || (p.restart > 0 && lvl == 0)) {
            self.close_lists(ls, o, 0);
        }
        // tiefer verschachtelte Listen schließen
        if ls.kinds.len() > want {
            self.close_lists(ls, o, want);
        }
        let continuing = ls.kinds.len() == want && ls.kinds.last().copied().unwrap_or(0) != 0;
        if continuing && p.no_num {
            // weiterer Absatz im selben Eintrag
            let x = self.para(p, first);
            o.push_str(&x);
            return;
        }
        if ls.kinds.len() == want {
            Self::close_item(ls, o);
        }
        while ls.kinds.len() < want {
            if let Some(par) = ls.kinds.last_mut() {
                if *par == 0 {
                    o.push_str("<text:list-item>");
                    *par = 1;
                }
            }
            let mut at = String::new();
            if ls.kinds.is_empty() {
                at.push_str(&format!(" text:style-name=\"{}\"", odf_name(Fam::List, &eff)));
                if p.restart == 0 && self.list_seen.contains(&eff) {
                    at.push_str(" text:continue-numbering=\"true\"");
                }
                self.list_seen.insert(eff.clone());
                ls.style = eff.clone();
            }
            o.push_str(&format!("<text:list{at}>"));
            ls.kinds.push(0);
        }
        let start = if p.restart > 0 { format!(" text:start-value=\"{}\"", p.restart) } else { String::new() };
        let header = p.no_num;
        if header {
            o.push_str("<text:list-header>");
        } else {
            o.push_str(&format!("<text:list-item{start}>"));
        }
        if let Some(k) = ls.kinds.last_mut() {
            *k = if header { 2 } else { 1 };
        }
        let x = self.para(p, first);
        o.push_str(&x);
    }

    // ------------------------------------------------------------ Absätze

    fn para(&mut self, p: &Para, first: bool) -> String {
        let fmt = self.doc.styles.para_fmt(p);
        let mut pp = p.p.clone();
        pp.list = None;
        let hyph = pp.hyphenate.take();
        pp.outline_level = None;
        let mut master = pp.page_style.take().filter(|m| !m.is_empty());
        if first && !self.first_done {
            self.first_done = true;
            if master.is_none() && self.doc.set.first_page_style != "Standard" && !self.doc.set.first_page_style.is_empty() {
                master = Some(self.doc.set.first_page_style.clone());
            }
        }
        let parent = odf_name(Fam::Para, &p.style);
        let mut extra = String::new();
        if let Some(m) = &master {
            extra.push_str(&a("style:master-page-name", &odf_name(Fam::Page, m)));
        }
        let ppx = para_props_xml(&pp);
        let tpx = text_props_xml_ex(&CharProps::default(), hyph, &pp, &mut self.fonts);
        let name = if ppx.is_empty() && tpx.is_empty() && extra.is_empty() { parent } else { self.auto.get("P", "paragraph", &parent, &extra, &format!("{ppx}{tpx}")) };
        self.cur_pid = p.id;
        let mut inner = self.runs_xml(p);
        if p.id != 0 && self.ref_paras.contains(&p.id) && !self.seq_refs.contains_key(&p.id) {
            inner = format!("<text:bookmark-start text:name=\"__RefPara{0}\"/>{inner}<text:bookmark-end text:name=\"__RefPara{0}\"/>", p.id);
        }
        self.cur_pid = 0;
        let tag = if fmt.outline_level > 0 { format!("text:h text:style-name=\"{name}\" text:outline-level=\"{}\"", fmt.outline_level.min(10)) } else { format!("text:p text:style-name=\"{name}\"") };
        let close = if fmt.outline_level > 0 { "text:h" } else { "text:p" };
        if inner.is_empty() {
            format!("<{tag}/>")
        } else {
            format!("<{tag}>{inner}</{close}>")
        }
    }

    fn region(&mut self, kind: &str, rev: u32, content: &str) -> String {
        self.n_reg += 1;
        let id = format!("ct{}", self.n_reg);
        let r = self.doc.revs.iter().find(|r| r.id == rev);
        let (author, time) = r.map(|r| (r.author.clone(), iso_out(&r.time))).unwrap_or_default();
        let comment = r.map(|r| r.comment.clone()).unwrap_or_default();
        let date = if time.is_empty() { String::new() } else { format!("<dc:date>{}</dc:date>", esc(&time)) };
        let cm_ = if comment.is_empty() { String::new() } else { comment.split('\n').map(|l| format!("<text:p>{}</text:p>", esc(l))).collect() };
        self.regions.push_str(&format!("<text:changed-region text:id=\"{id}\"><text:{kind}><office:change-info><dc:creator>{}</dc:creator>{date}{cm_}</office:change-info>{content}</text:{kind}></text:changed-region>", esc(&author)));
        id
    }

    fn flush_del(&mut self, del: &mut Option<(u32, String)>, o: &mut String) {
        if let Some((rev, text)) = del.take() {
            let content: String = if text.is_empty() { String::new() } else { text.split(LINE_BREAK).map(|l| format!("<text:p text:style-name=\"Standard\">{}</text:p>", self.plain_text(l))).collect() };
            let id = self.region("deletion", rev, &content);
            o.push_str(&format!("<text:change text:change-id=\"{id}\"/>"));
        }
    }

    fn plain_text(&self, s: &str) -> String {
        let mut prev = true;
        text_xml(s, &mut prev)
    }

    fn runs_xml(&mut self, p: &Para) -> String {
        let mut o = String::new();
        let mut prev = true;
        let (mut cur_cmt, mut cur_ins, mut cur_fmt) = (0u32, 0u32, 0u32);
        let (mut ins_id, mut fmt_id) = (String::new(), String::new());
        let mut del: Option<(u32, String)> = None;
        for r in &p.runs {
            let at = &r.a;
            if at.del != 0 {
                let text = if at.inl.is_some() { String::new() } else { r.t.clone() };
                match &mut del {
                    Some((id, buf)) if *id == at.del => buf.push_str(&text),
                    _ => {
                        self.flush_del(&mut del, &mut o);
                        del = Some((at.del, text));
                    }
                }
                continue;
            }
            self.flush_del(&mut del, &mut o);
            if at.cmt != cur_cmt {
                if cur_cmt != 0 {
                    o.push_str(&format!("<office:annotation-end office:name=\"__Annotation__{cur_cmt}\"/>"));
                }
                if at.cmt != 0 {
                    o.push_str(&self.annotation_xml(at.cmt));
                }
                cur_cmt = at.cmt;
            }
            if at.ins != cur_ins {
                if cur_ins != 0 {
                    o.push_str(&format!("<text:change-end text:change-id=\"{ins_id}\"/>"));
                }
                if at.ins != 0 {
                    ins_id = self.region("insertion", at.ins, "");
                    o.push_str(&format!("<text:change-start text:change-id=\"{ins_id}\"/>"));
                }
                cur_ins = at.ins;
            }
            if at.fmt != cur_fmt {
                if cur_fmt != 0 {
                    o.push_str(&format!("<text:change-end text:change-id=\"{fmt_id}\"/>"));
                }
                if at.fmt != 0 {
                    fmt_id = self.region("format-change", at.fmt, "");
                    o.push_str(&format!("<text:change-start text:change-id=\"{fmt_id}\"/>"));
                }
                cur_fmt = at.fmt;
            }
            let mut s = match &at.inl {
                Some(i) => self.inline_xml(i, &mut prev),
                None => text_xml(&r.t, &mut prev),
            };
            if at.inl.is_none() && !s.is_empty() {
                if let Some(sp) = self.span_name(at) {
                    s = format!("<text:span text:style-name=\"{sp}\">{s}</text:span>");
                }
            }
            if !at.link.is_empty() && !s.is_empty() {
                s = format!("<text:a xlink:type=\"simple\" xlink:href=\"{}\" text:style-name=\"{}\" text:visited-style-name=\"{}\">{s}</text:a>", esc(&at.link), odf_name(Fam::Char, "Internetverknüpfung"), odf_name(Fam::Char, "Besuchte Internetverknüpfung"));
            }
            o.push_str(&s);
        }
        self.flush_del(&mut del, &mut o);
        if cur_cmt != 0 {
            o.push_str(&format!("<office:annotation-end office:name=\"__Annotation__{cur_cmt}\"/>"));
        }
        if cur_ins != 0 {
            o.push_str(&format!("<text:change-end text:change-id=\"{ins_id}\"/>"));
        }
        if cur_fmt != 0 {
            o.push_str(&format!("<text:change-end text:change-id=\"{fmt_id}\"/>"));
        }
        o
    }

    fn span_name(&mut self, at: &Attr) -> Option<String> {
        let cs = if at.cs.is_empty() { String::new() } else { odf_name(Fam::Char, &at.cs) };
        if at.p.is_empty() {
            return (!cs.is_empty()).then_some(cs);
        }
        let inner = text_props_xml(&at.p, None, &mut self.fonts);
        if inner.is_empty() {
            return (!cs.is_empty()).then_some(cs);
        }
        Some(self.auto.get("T", "text", &cs, "", &inner))
    }

    /// Absatz eines Kommentars mit Marken als `text:p` mit `text:span` (Fett, Kursiv, Unterstrichen als automatische Vorlagen).
    fn comment_para_xml(&mut self, line: &str) -> String {
        use crate::ownwrite::richtext;
        let mut o = String::new();
        for sp in richtext::parse(line) {
            let mut prev = true;
            let t = text_xml(&sp.text, &mut prev);
            if !(sp.bold || sp.italic || sp.underline) {
                o.push_str(&t);
                continue;
            }
            let mut inner = String::from("<style:text-properties");
            if sp.bold {
                inner.push_str(" fo:font-weight=\"bold\" style:font-weight-asian=\"bold\" style:font-weight-complex=\"bold\"");
            }
            if sp.italic {
                inner.push_str(" fo:font-style=\"italic\" style:font-style-asian=\"italic\" style:font-style-complex=\"italic\"");
            }
            if sp.underline {
                inner.push_str(" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"");
            }
            inner.push_str("/>");
            let name = self.auto.get("T", "text", "", "", &inner);
            o.push_str(&format!("<text:span text:style-name=\"{name}\">{t}</text:span>"));
        }
        // Absatzvorlage „Kommentar“ (falls das Dokument sie hat)
        let sn = if self.doc.styles.para_style("Kommentar").is_some() { odf_name(Fam::Para, "Kommentar") } else { "Standard".to_string() };
        format!("<text:p text:style-name=\"{sn}\">{o}</text:p>")
    }

    fn annotation_xml(&mut self, id: u32) -> String {
        let Some(c) = self.doc.comments.iter().find(|c| c.id == id).cloned() else { return String::new() };
        let paras = |me: &mut Self, t: &str| -> String { t.split('\n').map(|l| me.comment_para_xml(l)).collect() };
        let name = format!("__Annotation__{id}");
        let date = |t: &str| if t.is_empty() { String::new() } else { format!("<dc:date>{}</dc:date>", esc(&iso_out(t))) };
        let body = paras(self, &c.text);
        let mut o = format!("<office:annotation office:name=\"{name}\"{}><dc:creator>{}</dc:creator>{}{}</office:annotation>", if c.done { " loext:resolved=\"true\"" } else { "" }, esc(&c.author), date(&c.time), body);
        for (i, r) in c.replies.iter().enumerate() {
            let body = paras(self, &r.text);
            o.push_str(&format!("<office:annotation office:name=\"{name}_r{i}\" loext:parent=\"{name}\"><dc:creator>{}</dc:creator>{}{}</office:annotation>", esc(&r.author), date(&r.time), body));
        }
        o
    }

    // ------------------------------------------------------------ eingebettete Elemente

    fn inline_xml(&mut self, i: &Inline, prev: &mut bool) -> String {
        *prev = false;
        match i {
            Inline::Field(f) => self.field_xml(f),
            Inline::Note(id) => self.note_xml(*id),
            Inline::Frame(id) => self.frame_xml(*id),
            Inline::Bookmark(n) => {
                if self.bm_ends.contains(n) {
                    format!("<text:bookmark-start text:name=\"{}\"/>", esc(n))
                } else {
                    format!("<text:bookmark text:name=\"{}\"/>", esc(n))
                }
            }
            Inline::BookmarkEnd(n) => format!("<text:bookmark-end text:name=\"{}\"/>", esc(n)),
            Inline::IndexMark { entry, key, index, level, key2, main } => {
                if index == "toc" {
                    format!("<text:toc-mark text:string-value=\"{}\" text:outline-level=\"{}\"/>", esc(entry), (*level).max(1))
                } else if !index.is_empty() {
                    format!("<text:user-index-mark text:string-value=\"{}\" text:index-name=\"{}\" text:outline-level=\"{}\"/>", esc(entry), esc(index), (*level).max(1))
                } else {
                    let mut k = if key.is_empty() { String::new() } else { format!(" text:key1=\"{}\"", esc(key)) };
                    if !key2.is_empty() {
                        k.push_str(&format!(" text:key2=\"{}\"", esc(key2)));
                    }
                    if *main {
                        k.push_str(" text:main-entry=\"true\"");
                    }
                    format!("<text:alphabetical-index-mark text:string-value=\"{}\"{k}/>", esc(entry))
                }
            }
            Inline::Comment(id) => self.annotation_xml(*id),
            Inline::Control(c) => {
                let json = serde_json::to_string(c).unwrap_or_default();
                format!("<text:text-input text:description=\"{}\" od:control=\"{}\">{}</text:text-input>", esc(&c.label), esc(&json), esc(&c.value))
            }
        }
    }

    fn note_xml(&mut self, id: u32) -> String {
        let Some(n) = self.doc.notes.get(&id).cloned() else { return String::new() };
        let (class, pre, k) = if n.end { ("endnote", "edn", 1) } else { ("footnote", "ftn", 0) };
        self.notes_n[k] += 1;
        let cite = if n.label.is_empty() { self.notes_n[k].to_string() } else { n.label.clone() };
        let lab = if n.label.is_empty() { String::new() } else { a("text:label", &n.label) };
        let body = self.story_xml(n.story, if n.end { "Endnote" } else { "Fußnote" });
        format!("<text:note text:id=\"{pre}{id}\" text:note-class=\"{class}\"><text:note-citation{lab}>{}</text:note-citation><text:note-body>{body}</text:note-body></text:note>", esc(&cite))
    }

    fn field_xml(&mut self, f: &Field) -> String {
        let meta = &self.doc.meta;
        let simple = |tag: &str, v: &str| format!("<text:{tag}>{}</text:{tag}>", esc(v));
        match f {
            Field::PageNumber { offset } => {
                let adj = if *offset != 0 { format!(" text:page-adjust=\"{offset}\"") } else { String::new() };
                format!("<text:page-number text:select-page=\"current\"{adj}>1</text:page-number>")
            }
            Field::PageCount => "<text:page-count>1</text:page-count>".into(),
            Field::Date { fixed, fmt } => {
                let st = self.cur_auto().data_style(fmt, false);
                match fixed {
                    Some(d) => format!("<text:date style:data-style-name=\"{st}\" text:date-value=\"{}\" text:fixed=\"true\">{}</text:date>", esc(d), esc(&format_dt(d, fmt, false))),
                    None => format!("<text:date style:data-style-name=\"{st}\" text:fixed=\"false\"></text:date>"),
                }
            }
            Field::Time { fixed, fmt } => {
                let st = self.cur_auto().data_style(fmt, true);
                match fixed {
                    Some(t) => format!("<text:time style:data-style-name=\"{st}\" text:time-value=\"{}\" text:fixed=\"true\">{}</text:time>", esc(t), esc(&format_dt(t, fmt, true))),
                    None => format!("<text:time style:data-style-name=\"{st}\" text:fixed=\"false\"></text:time>"),
                }
            }
            Field::Info(i) => match i {
                Info::Title => simple("title", &meta.title),
                Info::Subject => simple("subject", &meta.subject),
                Info::Keywords => simple("keywords", &meta.keywords),
                Info::Description => simple("description", &meta.description),
                Info::Author => simple("author-name", &meta.author),
                Info::Created => simple("creation-date", &meta.created.chars().take(10).collect::<String>()),
                Info::Modified => simple("modification-date", &meta.modified.chars().take(10).collect::<String>()),
                Info::FileName => "<text:file-name text:display=\"name-and-extension\"/>".into(),
                Info::EditTime => format!("<text:editing-duration>{}</text:editing-duration>", esc(&crate::ownwrite::fields::edit_time(meta.edit_secs))),
                Info::Printed => simple("print-date", &meta.printed.chars().take(10).collect::<String>()),
                Info::Revision => simple("editing-cycles", &meta.revision.to_string()),
                Info::Template => format!("<text:template-name text:display=\"title\">{}</text:template-name>", esc(&meta.template)),
            },
            Field::Stat(s) => match s {
                Stat::Pages => "<text:page-count>1</text:page-count>".into(),
                Stat::Paras => simple("paragraph-count", "0"),
                Stat::Words => simple("word-count", "0"),
                Stat::Chars => simple("character-count", "0"),
                Stat::Tables => simple("table-count", "0"),
                Stat::Images => simple("image-count", "0"),
            },
            Field::Chapter { level, show } => {
                let d = match show {
                    ChapterShow::Name => "name",
                    ChapterShow::Number => "number",
                    ChapterShow::Both => "number-and-name",
                };
                format!("<text:chapter text:display=\"{d}\" text:outline-level=\"{}\"></text:chapter>", (*level).clamp(1, 10))
            }
            Field::Ref { target, show } => {
                let fmt = match show {
                    RefShow::Page => "page",
                    RefShow::PageStyle => "page-style",
                    RefShow::Number => "chapter",
                    RefShow::Text => "text",
                    RefShow::Label => "category-and-value",
                    RefShow::Caption => "caption",
                    RefShow::AboveBelow => "direction",
                    RefShow::NumberNoContext => "number-no-superior",
                    RefShow::NumberFull => "number-all-superior",
                };
                match target {
                    RefTarget::Bookmark(n) => format!("<text:bookmark-ref text:reference-format=\"{}\" text:ref-name=\"{}\"></text:bookmark-ref>", if matches!(show, RefShow::Number) { "number" } else if matches!(show, RefShow::Label | RefShow::Caption) { "text" } else { fmt }, esc(n)),
                    RefTarget::Note(id) => {
                        let (class, pre) = match self.doc.notes.get(id) {
                            Some(n) if n.end => ("endnote", "edn"),
                            _ => ("footnote", "ftn"),
                        };
                        format!("<text:note-ref text:note-class=\"{class}\" text:reference-format=\"{}\" text:ref-name=\"{pre}{id}\"></text:note-ref>", if matches!(show, RefShow::Page) { "page" } else { "value" })
                    }
                    RefTarget::Para(id) => match self.seq_refs.get(id) {
                        Some(cat) => format!("<text:sequence-ref text:reference-format=\"{}\" text:ref-name=\"ref{}{id}\"></text:sequence-ref>", if matches!(show, RefShow::Number) { "value" } else { fmt }, esc(&enc_name(cat))),
                        None => format!("<text:bookmark-ref text:reference-format=\"{}\" text:ref-name=\"__RefPara{id}\"></text:bookmark-ref>", if matches!(show, RefShow::Number) { "number" } else if matches!(show, RefShow::Label | RefShow::Caption) { "text" } else { fmt }),
                    },
                }
            }
            Field::Seq { cat } => {
                let n = self.seq.entry(cat.clone()).or_insert(0);
                *n += 1;
                let n = *n;
                let rn = if self.cur_pid != 0 && self.seq_refs.get(&self.cur_pid) == Some(cat) && self.ref_paras.contains(&self.cur_pid) { format!(" text:ref-name=\"ref{}{}\"", esc(&enc_name(cat)), self.cur_pid) } else { String::new() };
                format!("<text:sequence text:name=\"{0}\" text:formula=\"{0}+1\" style:num-format=\"1\"{rn}>{n}</text:sequence>", esc(cat))
            }
            Field::SetVar { name, value, show, .. } => {
                self.vars.insert(name.clone());
                format!("<text:variable-set text:name=\"{}\" text:display=\"{}\" office:value-type=\"string\" office:string-value=\"{}\">{}</text:variable-set>", esc(name), if *show { "value" } else { "none" }, esc(value), if *show { esc(value) } else { String::new() })
            }
            Field::GetVar { name, .. } => {
                self.vars.insert(name.clone());
                format!("<text:variable-get text:name=\"{}\" text:display=\"value\" office:value-type=\"string\"></text:variable-get>", esc(name))
            }
            Field::Input { hint, text, var } if !var.trim().is_empty() => {
                self.vars.insert(var.trim().to_string());
                format!("<text:variable-input text:name=\"{}\" text:description=\"{}\" office:value-type=\"string\">{}</text:variable-input>", esc(var.trim()), esc(hint), esc(text))
            }
            Field::Input { hint, text, .. } => format!("<text:text-input text:description=\"{}\">{}</text:text-input>", esc(hint), esc(text)),
            Field::Placeholder { hint, kind } => {
                let t = match kind {
                    PlaceholderKind::Text => "text",
                    PlaceholderKind::Table => "table",
                    PlaceholderKind::Image => "image",
                    PlaceholderKind::Frame => "text-box",
                    PlaceholderKind::Object => "object",
                };
                format!("<text:placeholder text:placeholder-type=\"{t}\" text:description=\"{0}\">&lt;{0}&gt;</text:placeholder>", esc(hint))
            }
            Field::Merge { name } => format!("<text:database-display text:table-name=\"\" text:table-type=\"table\" text:database-name=\"\" text:column-name=\"{0}\">&lt;{0}&gt;</text:database-display>", esc(name)),
            Field::Cite { source } => match self.doc.sources.iter().find(|s| s.id == *source) {
                Some(s) => {
                    let mut at = format!(" text:bibliography-type=\"{}\" text:identifier=\"{}\"", esc(if s.kind.is_empty() { "book" } else { &s.kind }), esc(&s.key));
                    for (k, v) in [
                        ("author", &s.author),
                        ("title", &s.title),
                        ("year", &s.year),
                        ("publisher", &s.publisher),
                        ("address", &s.place),
                        ("pages", &s.pages),
                        ("url", &s.url),
                        ("editor", &s.editor),
                        ("edition", &s.edition),
                        ("isbn", &s.isbn),
                        ("series", &s.series),
                        ("volume", &s.volume),
                        ("month", &s.month),
                        ("journal", &s.journal),
                        ("institution", &s.institution),
                        ("note", &s.note),
                        ("custom1", &s.doi),
                    ] {
                        if !v.is_empty() {
                            at.push_str(&format!(" text:{k}=\"{}\"", esc(v)));
                        }
                    }
                    format!("<text:bibliography-mark{at}>[{}]</text:bibliography-mark>", esc(&s.key))
                }
                None => String::new(),
            },
            Field::Formula { expr, .. } => format!("<text:expression text:formula=\"ooow:{}\" office:value-type=\"float\" office:value=\"0\" text:display=\"formula\">{}</text:expression>", esc(expr.trim_start_matches('=')), esc(expr)),
            Field::Hidden { text, hidden, cond } => {
                let c = if cond.trim().is_empty() { String::new() } else { format!("ooow:{}", cond.trim()) };
                format!("<text:hidden-text text:condition=\"{}\" text:string-value=\"{}\" text:is-hidden=\"{hidden}\">{}</text:hidden-text>", esc(&c), esc(text), if *hidden { String::new() } else { esc(text) })
            }
            Field::Cond { cond, then, other } => format!("<text:conditional-text text:condition=\"ooow:{}\" text:string-value-if-true=\"{}\" text:string-value-if-false=\"{}\" text:current-value=\"true\">{}</text:conditional-text>", esc(cond.trim()), esc(then), esc(other), esc(then)),
            Field::HiddenPara { cond } => format!("<text:hidden-paragraph text:condition=\"ooow:{}\" text:is-hidden=\"true\"/>", esc(if cond.trim().is_empty() { "TRUE" } else { cond.trim() })),
            Field::DropDown { name, items, value } => {
                let labels: String = items.iter().map(|i| format!("<text:label text:value=\"{}\"{}/>", esc(i), if i == value { " text:current-selected=\"true\"" } else { "" })).collect();
                format!("<text:drop-down text:name=\"{}\">{labels}{}</text:drop-down>", esc(name), esc(value))
            }
            Field::Combined { text } => esc(&text.chars().take(6).collect::<String>()),
            Field::CustomInfo { name } => {
                let v = meta.custom.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()).unwrap_or_default();
                format!("<text:user-defined text:name=\"{}\">{}</text:user-defined>", esc(name), esc(&v))
            }
            Field::Sender { part } => {
                let tag = match part.as_str() {
                    "nachname" => "sender-lastname",
                    "kuerzel" => "sender-initials",
                    "firma" => "sender-company",
                    "position" => "sender-position",
                    "strasse" => "sender-street",
                    "plz" => "sender-postal-code",
                    "ort" => "sender-city",
                    "land" => "sender-country",
                    "telefon" => "sender-phone-work",
                    "email" => "sender-email",
                    _ => "sender-firstname",
                };
                format!("<text:{tag} text:fixed=\"false\"></text:{tag}>")
            }
            Field::User { name } => {
                self.users.insert(name.clone());
                format!("<text:user-field-get text:name=\"{}\">{}</text:user-field-get>", esc(name), esc(&crate::ownwrite::fields::user_field_text(self.doc, name)))
            }
            Field::PageVarSet { on, offset } => format!("<text:page-variable-set text:active=\"{on}\" text:page-adjust=\"{offset}\"/>"),
            Field::PageVarGet => "<text:page-variable-get style:num-format=\"1\"></text:page-variable-get>".into(),
            Field::RecordNumber => "<text:database-row-number text:table-name=\"\" text:database-name=\"\" style:num-format=\"1\" text:value=\"1\">1</text:database-row-number>".into(),
            Field::NextRecord { cond } => format!("<text:database-next text:table-name=\"\" text:database-name=\"\" text:condition=\"{}\"/>", esc(&if cond.trim().is_empty() { String::new() } else { format!("ooow:{}", cond.trim()) })),
            Field::AnyRecord { cond, num } => format!("<text:database-row-select text:table-name=\"\" text:database-name=\"\" text:condition=\"{}\" text:row-number=\"{num}\"/>", esc(&if cond.trim().is_empty() { String::new() } else { format!("ooow:{}", cond.trim()) })),
            Field::Macro { name, cmds, .. } => {
                let j = if cmds.is_empty() { String::new() } else { format!(" od:cmds=\"{}\"", esc(&serde_json::to_string(cmds).unwrap_or_default())) };
                format!("<text:execute-macro text:name=\"{}\"{j}>{}</text:execute-macro>", esc(name), esc(&crate::ownwrite::fields::macro_label(f)))
            }
            Field::DbName => format!("<text:database-name text:table-name=\"\" text:database-name=\"{0}\">{0}</text:database-name>", esc(self.doc.merge.as_ref().map(|m| m.name.as_str()).unwrap_or(""))),
        }
    }

    /// Automatische Vorlagen der Datei, in die gerade geschrieben wird (content.xml; in Kopfzeilen styles.xml).
    fn cur_auto(&mut self) -> &mut Auto {
        &mut self.auto
    }

    // ------------------------------------------------------------ Rahmen

    fn pic(&mut self, file: &str) -> Option<String> {
        if let Some(p) = self.pic_map.get(file) {
            return Some(p.clone());
        }
        let b = self.imgs.get(file)?.clone();
        let path = format!("Pictures/pic{}.{}", self.pics.len() + 1, sniff(&b).1);
        self.pic_map.insert(file.to_string(), path.clone());
        self.pics.push((path.clone(), b));
        Some(path)
    }

    fn graphic_attrs(&self, f: &Frame, image: Option<&Image>) -> String {
        let mut o = String::new();
        o.push_str(&a(
            "style:wrap",
            match f.wrap {
                Wrap::None => "none",
                Wrap::Before => "left",
                Wrap::After => "right",
                Wrap::Parallel => "parallel",
                Wrap::Optimal => "dynamic",
                Wrap::Through => "run-through",
            },
        ));
        if f.wrap == Wrap::Through {
            o.push_str(&a("style:run-through", if f.behind { "background" } else { "foreground" }));
        }
        if f.contour && !matches!(f.wrap, Wrap::None | Wrap::Through) {
            o.push_str(&a("style:wrap-contour", "true"));
            o.push_str(&a("style:wrap-contour-mode", if f.contour_outside { "outside" } else { "full" }));
        }
        if f.vertical && matches!(f.kind, FrameKind::Text { .. }) {
            o.push_str(&a("style:writing-mode", "tb-rl"));
        }
        o.push_str(&a(
            "style:horizontal-pos",
            match f.halign {
                HAlign::Left => "left",
                HAlign::Center => "center",
                HAlign::Right => "right",
                HAlign::From => "from-left",
            },
        ));
        let rel = |r: RelTo, v: bool| match r {
            RelTo::Para => "paragraph",
            RelTo::PageText => "page-content",
            RelTo::Page => "page",
            RelTo::Char => {
                if v && f.anchor == Anchor::AsChar {
                    "baseline"
                } else {
                    "char"
                }
            }
        };
        o.push_str(&a("style:horizontal-rel", rel(f.hrel, false)));
        o.push_str(&a(
            "style:vertical-pos",
            match f.valign {
                VAlignF::Top => "top",
                VAlignF::Center => "middle",
                VAlignF::Bottom => "bottom",
                VAlignF::From => "from-top",
            },
        ));
        o.push_str(&a("style:vertical-rel", rel(f.vrel, true)));
        o.push_str(&a("fo:margin-left", &cm(f.margin[0])));
        o.push_str(&a("fo:margin-right", &cm(f.margin[1])));
        o.push_str(&a("fo:margin-top", &cm(f.margin[2])));
        o.push_str(&a("fo:margin-bottom", &cm(f.margin[3])));
        o.push_str(&border_attrs(&f.borders, true));
        o.push_str(&a("fo:background-color", &if f.bg == 0 { "transparent".to_string() } else { hex(f.bg) }));
        if f.opacity < 255 {
            o.push_str(&a("draw:opacity", &format!("{}%", num(f.opacity as f32 / 255.0 * 100.0, 1))));
        }
        let mut prot: Vec<&str> = Vec::new();
        for (i, k) in ["content", "position", "size"].iter().enumerate() {
            if f.protect[i] {
                prot.push(k);
            }
        }
        o.push_str(&a("style:protect", &if prot.is_empty() { "none".to_string() } else { prot.join(" ") }));
        if let Some(im) = image {
            let m = match (im.flip_h, im.flip_v) {
                (true, true) => "horizontal vertical",
                (true, false) => "horizontal",
                (false, true) => "vertical",
                _ => "none",
            };
            o.push_str(&a("style:mirror", m));
            if im.crop.iter().any(|c| *c > 0.0) {
                let (l, t, r, b) = (im.crop[0] * im.nat_w, im.crop[1] * im.nat_h, im.crop[2] * im.nat_w, im.crop[3] * im.nat_h);
                o.push_str(&a("fo:clip", &format!("rect({}, {}, {}, {})", cm(t), cm(r), cm(b), cm(l))));
            }
            if !im.map.is_empty() {
                if let Ok(j) = serde_json::to_string(&im.map) {
                    o.push_str(&a("od:image-map", &j));
                }
            }
            if !im.src.is_empty() {
                o.push_str(&a("od:image-src", &im.src));
            }
            if !im.fx.is_plain() {
                // Erweiterung: Farbkorrektur, Modus und Filter bleiben beim Speichern erhalten
                if let Ok(j) = serde_json::to_string(&im.fx) {
                    o.push_str(&a("od:image-fx", &j));
                }
            }
        }
        if f.no_print {
            o.push_str(&a("style:print-content", "false"));
        }
        if let Some(v) = f.content_valign {
            o.push_str(&a("draw:textarea-vertical-align", match v {
                VAlign::Top => "top",
                VAlign::Center => "middle",
                VAlign::Bottom => "bottom",
            }));
        }
        if f.wrap_first {
            o.push_str(&a("od:wrap-first", "true"));
        }
        if !f.style.is_empty() {
            o.push_str(&a("od:frame-style", &f.style));
        }
        if f.group != 0 {
            o.push_str(&a("od:group", &f.group.to_string()));
        }
        if !f.line.is_solid() {
            o.push_str(&a("od:line-style", if f.line == StrokeStyle::Dashed { "dashed" } else { "dotted" }));
        }
        for (k, ar) in [("od:arrow-start", f.arrow_start), ("od:arrow-end", f.arrow_end)] {
            if !ar.is_none() {
                o.push_str(&a(k, &serde_json::to_string(&ar).unwrap_or_default().trim_matches('"').to_string()));
            }
        }
        o
    }

    fn frame_xml(&mut self, id: u32) -> String {
        if self.depth >= MAX_DEPTH {
            return String::new();
        }
        let Some(f) = self.doc.frames.get(&id).cloned() else { return String::new() };
        self.depth += 1;
        let r = self.frame_inner(id, &f);
        self.depth -= 1;
        if f.link.is_empty() {
            r
        } else {
            format!("<draw:a xlink:type=\"simple\" xlink:href=\"{}\">{r}</draw:a>", esc(&f.link))
        }
    }

    fn frame_inner(&mut self, id: u32, f: &Frame) -> String {
        let name = self.frame_name(id);
        let anchor = match f.anchor {
            Anchor::AsChar => "as-char",
            Anchor::Para => "paragraph",
            Anchor::Char => "char",
            Anchor::Page => "page",
            Anchor::Frame => "frame",
        };
        let mut fr = f.clone();
        let mut kind_json = String::new();
        let mut inner = String::new();
        let mut shape: Option<String> = None;
        let mut image: Option<Image> = None;
        let mut text_box = false;
        match &f.kind {
            FrameKind::Image(im) => match self.pic(&im.file) {
                Some(p) => {
                    image = Some(im.clone());
                    inner = format!("<draw:image xlink:href=\"{p}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>");
                }
                None => {
                    inner = self.placeholder(&mut fr, "Bild fehlt");
                    text_box = true;
                }
            },
            FrameKind::Text { story, cols } => {
                let body = self.story_xml(*story, "Rahmeninhalt");
                // verkettet: der Text steht im ersten Rahmen, die Folgerahmen sind leer
                let chain = if f.next != 0 && self.doc.frames.contains_key(&f.next) { a("draw:chain-next-name", &self.frame_name(f.next)) } else { String::new() };
                inner = format!("<draw:text-box{chain}>{body}</draw:text-box>");
                let _ = cols;
                text_box = true;
            }
            FrameKind::Shape { shape: sk, fill, stroke, sw, story } => {
                let dt_std: String;
                let dt = match sk {
                    ShapeKind::Rect => "rectangle",
                    ShapeKind::Round => "round-rectangle",
                    ShapeKind::Ellipse => "ellipse",
                    ShapeKind::Triangle => "isosceles-triangle",
                    ShapeKind::Diamond => "diamond",
                    ShapeKind::Arrow => "right-arrow",
                    ShapeKind::Star => "star5",
                    ShapeKind::Line => "line",
                    ShapeKind::Callout => "ooxml-wedgeRectCallout",
                    ShapeKind::Pentagon => "ooxml-regularPentagon",
                    ShapeKind::Hexagon => "ooxml-hexagon",
                    ShapeKind::Heart => "ooxml-heart",
                    ShapeKind::Cloud => "ooxml-cloud",
                    ShapeKind::ArrowLeft => "left-arrow",
                    ShapeKind::ArrowUp => "up-arrow",
                    ShapeKind::ArrowDown => "down-arrow",
                    ShapeKind::DoubleArrow => "left-right-arrow",
                    ShapeKind::Plus => "ooxml-plus",
                    ShapeKind::Bracket => "ooxml-leftBracket",
                    ShapeKind::Brace => "ooxml-leftBrace",
                    ShapeKind::Std(s) if !s.def().ooxml.is_empty() => {
                        dt_std = format!("ooxml-{}", s.def().ooxml);
                        dt_std.as_str()
                    }
                    ShapeKind::Std(_) => "rectangle",
                };
                let mut st = String::new();
                st.push_str(&a("draw:fill", if *fill == 0 { "none" } else { "solid" }));
                if *fill != 0 {
                    st.push_str(&a("draw:fill-color", &hex(*fill)));
                }
                st.push_str(&a("draw:stroke", if *stroke == 0 { "none" } else { "solid" }));
                if *stroke != 0 {
                    st.push_str(&a("svg:stroke-color", &hex(*stroke)));
                    st.push_str(&a("svg:stroke-width", &pts(*sw)));
                }
                if *story != 0 {
                    let paras = self.shape_text(*story);
                    inner = paras;
                }
                shape = Some(st);
                inner = format!("{inner}{}", if *sk == ShapeKind::Line { String::new() } else { format!("<draw:enhanced-geometry svg:viewBox=\"0 0 21600 21600\" draw:type=\"{dt}\"/>") });
            }
            FrameKind::Floating { src, name: fname, .. } => {
                kind_json = serde_json::to_string(&f.kind).unwrap_or_default();
                let nm = if fname.trim().is_empty() { String::new() } else { a("draw:frame-name", fname) };
                inner = format!("<draw:floating-frame xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"{nm}/>", esc(src));
            }
            FrameKind::Media { file, src, mime, name, .. } => {
                let mut jk = f.kind.clone();
                let href = if !file.is_empty() && self.imgs.contains_key(file) {
                    let ext = crate::ownwrite::media::ext_for_mime(mime);
                    let path = format!("Media/media{}.{}", self.pics.len() + 1, if ext == "bin" { crate::ownwrite::media::ext_of_name(name) } else { ext.to_string() });
                    if let Some(b) = self.imgs.get(file) {
                        self.pics.push((path.clone(), b.clone()));
                    }
                    path
                } else {
                    if let FrameKind::Media { file, .. } = &mut jk {
                        file.clear();
                    }
                    src.clone()
                };
                kind_json = serde_json::to_string(&jk).unwrap_or_default();
                let plugin = format!("<draw:plugin xlink:href=\"{}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\" draw:mime-type=\"{}\"/>", esc(&href), esc(mime));
                match object_png(self.doc, f, self.imgs) {
                    Some(png) => {
                        let path = format!("Pictures/obj{}.png", self.pics.len() + 1);
                        self.pics.push((path.clone(), png));
                        inner = format!("{plugin}<draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>");
                    }
                    None => inner = plugin,
                }
            }
            other => {
                kind_json = serde_json::to_string(other).unwrap_or_default();
                match object_png(self.doc, f, self.imgs) {
                    Some(png) => {
                        let path = format!("Pictures/obj{}.png", self.pics.len() + 1);
                        self.pics.push((path.clone(), png));
                        inner = format!("<draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>");
                    }
                    None => {
                        inner = self.placeholder(&mut fr, f.label());
                        text_box = true;
                    }
                }
            }
        }
        // Größe, Position, Drehung
        let mut at = String::new();
        let sty = {
            let mut gattrs = self.graphic_attrs(&fr, image.as_ref());
            let mut kids = String::new();
            if let (FrameKind::Text { cols, .. }, true) = (&f.kind, text_box) {
                kids = columns_xml(cols);
            }
            if let Some(st) = &shape {
                gattrs = gattrs.replace(" fo:background-color=\"transparent\"", "");
                gattrs.push_str(st);
            }
            if let FrameKind::Floating { scroll, border, space, .. } = &f.kind {
                if *scroll != 0 {
                    gattrs.push_str(&a("draw:frame-display-scrollbar", if *scroll == 1 { "true" } else { "false" }));
                }
                if *border != 0 {
                    gattrs.push_str(&a("draw:frame-display-border", if *border == 1 { "true" } else { "false" }));
                }
                if let Some([mw, mh]) = space {
                    gattrs.push_str(&a("draw:frame-margin-horizontal", &format!("{}px", mw.max(0.0).round() as i64)));
                    gattrs.push_str(&a("draw:frame-margin-vertical", &format!("{}px", mh.max(0.0).round() as i64)));
                }
            }
            self.auto.get("fr", "graphic", "", "", &format!("<style:graphic-properties{gattrs}>{kids}</style:graphic-properties>"))
        };
        at.push_str(&format!(" draw:style-name=\"{sty}\" draw:name=\"{}\" text:anchor-type=\"{anchor}\"", esc(&name)));
        if f.anchor == Anchor::Page {
            at.push_str(&format!(" text:anchor-page-number=\"{}\"", f.page.max(1)));
        }
        if f.z != 0 {
            at.push_str(&format!(" draw:z-index=\"{}\"", f.z.max(0)));
        }
        let is_line = matches!(&f.kind, FrameKind::Shape { shape: ShapeKind::Line, .. });
        let (x, y) = (if f.halign == HAlign::From { Some(f.x) } else { None }, if f.valign == VAlignF::From { Some(f.y) } else { None });
        if is_line {
            let (x0, y0) = (x.unwrap_or(0.0), y.unwrap_or(0.0));
            at.push_str(&format!(" svg:x1=\"{}\" svg:y1=\"{}\" svg:x2=\"{}\" svg:y2=\"{}\"", cm(x0), cm(y0), cm(x0 + f.w), cm(y0 + f.h)));
        } else {
            if f.rot != 0.0 {
                let rad = -f.rot.to_radians();
                let (sn, cs) = rad.sin_cos();
                let (cx, cy) = (f.w / 2.0, f.h / 2.0);
                let (rx, ry) = (cx * cs + cy * sn, -cx * sn + cy * cs);
                let (px, py) = (x.unwrap_or(0.0) + cx - rx, y.unwrap_or(0.0) + cy - ry);
                at.push_str(&format!(" draw:transform=\"rotate ({}) translate ({} {})\"", num(rad, 5), cm(px), cm(py)));
            } else {
                if let Some(x) = x {
                    at.push_str(&format!(" svg:x=\"{}\"", cm(x)));
                }
                if let Some(y) = y {
                    at.push_str(&format!(" svg:y=\"{}\"", cm(y)));
                }
            }
            at.push_str(&format!(" svg:width=\"{}\"", cm(f.w)));
            if f.auto_h {
                at.push_str(&format!(" fo:min-height=\"{}\"", cm(f.h)));
            } else {
                at.push_str(&format!(" svg:height=\"{}\"", cm(f.h)));
            }
        }
        if f.keep_ratio {
            at.push_str(" od:keep-ratio=\"true\"");
        }
        if !kind_json.is_empty() {
            at.push_str(&a("od:object", &kind_json));
        }
        if f.fill.is_set() {
            at.push_str(&a("od:frame-fill", &serde_json::to_string(&f.fill).unwrap_or_default()));
        }
        if !f.fw.is_plain() {
            at.push_str(&a("od:fw", f.fw.id()));
        }
        if !f.chart.is_default() {
            at.push_str(&a("od:chart-opts", &serde_json::to_string(&f.chart).unwrap_or_default()));
        }
        if let Some(v) = f.adj.filter(|v| v.is_finite()) {
            at.push_str(&a("od:shape-adj", &num(v, 4)));
        }
        let title = if f.title.is_empty() { String::new() } else { format!("<svg:title>{}</svg:title>", esc(&f.title)) };
        let desc = if f.alt.is_empty() { String::new() } else { format!("<svg:desc>{}</svg:desc>", esc(&f.alt)) };
        match (&f.kind, &shape) {
            (FrameKind::Shape { shape: sk, .. }, Some(_)) => {
                let tag = if *sk == ShapeKind::Line { "draw:line" } else { "draw:custom-shape" };
                let js = match sk {
                    ShapeKind::Std(s) => format!("std:{}", s.def().id),
                    _ => serde_json::to_value(sk).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default(),
                };
                let poly = contour_polygon_xml(f);
                format!("<{tag}{at} od:shape=\"{js}\">{title}{desc}{inner}{poly}</{tag}>")
            }
            _ => {
                let poly = contour_polygon_xml(f);
                let ev = events_xml(&f.events);
                format!("<draw:frame{at}>{inner}{title}{desc}{poly}{ev}</draw:frame>")
            }
        }
    }

    /// Absätze einer Form (Tabellen darin werden ausgelassen).
    fn shape_text(&mut self, story: u32) -> String {
        let blocks: Vec<Block> = self.doc.story(story).blocks.iter().filter(|b| !b.is_table()).cloned().collect();
        let empty = blocks.iter().all(|b| b.as_para().is_some_and(|p| p.is_empty()));
        if empty {
            return String::new();
        }
        self.blocks_plain(&blocks, false)
    }

    /// Grauer Platzhalterrahmen mit Beschriftung.
    fn placeholder(&mut self, f: &mut Frame, label: &str) -> String {
        f.bg = 0xFFD9D9D9;
        f.borders = Borders::all(Border::solid(0.5, 0xFF808080), 2.0);
        format!("<draw:text-box><text:p text:style-name=\"{}\">[{}]</text:p></draw:text-box>", odf_name(Fam::Para, "Rahmeninhalt"), esc(label))
    }

    // ------------------------------------------------------------ Tabellen

    fn table_xml(&mut self, t: &Table) -> String {
        if self.depth >= MAX_DEPTH {
            return String::new();
        }
        self.depth += 1;
        self.n_tbl += 1;
        let tname = self.unique(&if t.p.name.is_empty() { format!("Table{}", self.n_tbl) } else { t.p.name.clone() }, self.n_tbl as u32);
        let p = &t.p;
        let mut at = String::new();
        at.push_str(&a("style:width", &cm(t.width())));
        at.push_str(&a("table:align", match p.align {
            TableAlign::Auto | TableAlign::Manual => "margins",
            TableAlign::Left | TableAlign::FromLeft => "left",
            TableAlign::Center => "center",
            TableAlign::Right => "right",
        }));
        if matches!(p.align, TableAlign::FromLeft | TableAlign::Manual) {
            at.push_str(&a("fo:margin-left", &cm(p.margin_l)));
        }
        if matches!(p.align, TableAlign::Manual) {
            at.push_str(&a("fo:margin-right", &cm(p.margin_r)));
        }
        at.push_str(&a("fo:margin-top", &cm(p.space_before)));
        at.push_str(&a("fo:margin-bottom", &cm(p.space_after)));
        if p.break_before != Break::None {
            at.push_str(&a("fo:break-before", if p.break_before == Break::Page { "page" } else { "column" }));
        }
        if p.keep_next {
            at.push_str(&a("fo:keep-with-next", "always"));
        }
        if p.bg != 0 {
            at.push_str(&a("fo:background-color", &hex(p.bg)));
        }
        at.push_str(&a("style:may-break-between-rows", if p.split { "true" } else { "false" }));
        at.push_str(&a("table:border-model", if p.collapse { "collapsing" } else { "separating" }));
        if !p.style.is_empty() {
            at.push_str(&a("od:autoformat", &p.style));
        }
        let master = if p.page_style.is_empty() { String::new() } else { a("style:master-page-name", &odf_name(Fam::Page, &p.page_style)) };
        let tsty = self.auto.get("Tbl", "table", "", &master, &format!("<style:table-properties{at}/>"));
        let mut o = format!("<table:table table:name=\"{}\" table:style-name=\"{tsty}\">", esc(&tname));
        for w in &t.cols {
            let cs = self.auto.get("TCol", "table-column", "", "", &format!("<style:table-column-properties style:column-width=\"{}\"/>", cm(*w)));
            o.push_str(&format!("<table:table-column table:style-name=\"{cs}\"/>"));
        }
        let hdr = (p.header_rows as usize).min(t.rows.len());
        if hdr > 0 {
            o.push_str("<table:table-header-rows>");
        }
        for (ri, row) in t.rows.iter().enumerate() {
            if ri == hdr && hdr > 0 {
                o.push_str("</table:table-header-rows>");
            }
            let mut rp = String::new();
            match row.h {
                RowHeight::Auto => rp.push_str(&a("style:use-optimal-row-height", "true")),
                RowHeight::AtLeast(h) => rp.push_str(&a("style:min-row-height", &cm(h))),
                RowHeight::Fixed(h) => {
                    rp.push_str(&a("style:row-height", &cm(h)));
                    rp.push_str(&a("style:use-optimal-row-height", "false"));
                }
            }
            if row.no_split || !p.row_split {
                rp.push_str(&a("fo:keep-together", "always"));
            }
            if row.bg != 0 {
                rp.push_str(&a("fo:background-color", &hex(row.bg)));
            }
            let rs = self.auto.get("TRow", "table-row", "", "", &format!("<style:table-row-properties{rp}/>"));
            o.push_str(&format!("<table:table-row table:style-name=\"{rs}\">"));
            for c in &row.cells {
                if c.covered {
                    o.push_str("<table:covered-table-cell/>");
                    continue;
                }
                let mut cp = String::new();
                if c.p.bg != 0 || c.p.fill.is_set() {
                    cp.push_str(&a("fo:background-color", &hex(if c.p.fill.is_set() { c.p.fill.approx() } else { c.p.bg })));
                    cp.push_str(&fill_attr(&c.p.fill));
                }
                let b = Borders { l: c.p.l, r: c.p.r, t: c.p.t, b: c.p.b, pad: c.p.pad, shadow: 0.0, shadow_color: 0xFF808080 };
                let mut ba = border_attrs(&b, true);
                ba = ba.replace(" style:shadow=\"none\"", "");
                cp.push_str(&ba);
                cp.push_str(&a("style:vertical-align", match c.p.valign {
                    VAlign::Top => "top",
                    VAlign::Center => "middle",
                    VAlign::Bottom => "bottom",
                }));
                if c.p.protect {
                    cp.push_str(&a("style:cell-protect", "protected"));
                }
                if c.p.rot == 90 || c.p.rot == 270 {
                    cp.push_str(&a("style:rotation-angle", &c.p.rot.to_string()));
                    cp.push_str(&a("style:rotation-align", "none"));
                }
                match c.p.dir {
                    TextDir::Rtl => cp.push_str(&a("style:writing-mode", "rl-tb")),
                    TextDir::Ltr => cp.push_str(&a("style:writing-mode", "lr-tb")),
                    TextDir::Ttb => cp.push_str(&a("style:writing-mode", "tb-rl")),
                    TextDir::Inherit => {}
                }
                let cs = self.auto.get("TCell", "table-cell", "", "", &format!("<style:table-cell-properties{cp}/>"));
                let mut cat = format!(" table:style-name=\"{cs}\"");
                if c.cs > 1 {
                    cat.push_str(&format!(" table:number-columns-spanned=\"{}\"", c.cs));
                }
                if c.rs > 1 {
                    cat.push_str(&format!(" table:number-rows-spanned=\"{}\"", c.rs));
                }
                let content = self.story_xml(c.story, "Tabelleninhalt");
                if !c.p.formula.is_empty() {
                    cat.push_str(&a("table:formula", &format!("ooow:{}", c.p.formula.trim_start_matches('='))));
                }
                if let Some(v) = c.p.val.filter(|v| v.is_finite()) {
                    cat.push_str(&value_attrs(v, &c.p.numfmt));
                    if !c.p.numfmt.is_standard() {
                        cat.push_str(&a("od:numfmt", &c.p.numfmt.code));
                    }
                    cat.push_str(&a("od:val", &format!("{v}")));
                } else if !c.p.formula.is_empty() {
                    let txt = self.doc.story(c.story).plain().replace(',', ".");
                    match txt.trim().parse::<f64>() {
                        Ok(v) => cat.push_str(&format!(" office:value-type=\"float\" office:value=\"{v}\"")),
                        Err(_) => cat.push_str(" office:value-type=\"string\""),
                    }
                } else {
                    cat.push_str(" office:value-type=\"string\"");
                    if !c.p.numfmt.is_standard() {
                        cat.push_str(&a("od:numfmt", &c.p.numfmt.code));
                    }
                }
                o.push_str(&format!("<table:table-cell{cat}>{content}</table:table-cell>"));
            }
            o.push_str("</table:table-row>");
        }
        if hdr > 0 && hdr >= t.rows.len() {
            o.push_str("</table:table-header-rows>");
        }
        o.push_str("</table:table>");
        self.depth -= 1;
        o
    }

    // ------------------------------------------------------------ styles.xml

    fn styles_xml(&mut self) -> String {
        let doc = self.doc;
        let mut st = String::new();
        st.push_str(&default_styles_xml(&doc.set, &mut self.fonts));
        for s in &doc.styles.para {
            let mut at = format!(" style:name=\"{}\"{} style:family=\"paragraph\"", odf_name(Fam::Para, &s.name), display_attr(Fam::Para, &s.name));
            if !s.parent.is_empty() {
                at.push_str(&a("style:parent-style-name", &odf_name(Fam::Para, &s.parent)));
            }
            if !s.next.is_empty() {
                at.push_str(&a("style:next-style-name", &odf_name(Fam::Para, &s.next)));
            }
            if s.auto_update {
                at.push_str(" style:auto-update=\"true\"");
            }
            if !s.conds.is_empty() {
                if let Ok(j) = serde_json::to_string(&s.conds) {
                    at.push_str(&a("od:conds", &j));
                }
            }
            let class = match s.cat {
                StyleCat::Text => "text",
                StyleCat::Chapter => "chapter",
                StyleCat::List => "list",
                StyleCat::Index => "index",
                StyleCat::Special => "extra",
                StyleCat::Html => "html",
                StyleCat::Custom => "",
            };
            if !class.is_empty() {
                at.push_str(&a("style:class", class));
            }
            if let Some(o) = s.p.outline_level.filter(|o| *o > 0) {
                at.push_str(&format!(" style:default-outline-level=\"{o}\""));
            }
            if let Some(l) = &s.p.list {
                if !l.is_empty() {
                    at.push_str(&a("style:list-style-name", &odf_name(Fam::List, l)));
                }
            }
            if let Some(m) = s.p.page_style.as_ref().filter(|m| !m.is_empty()) {
                at.push_str(&a("style:master-page-name", &odf_name(Fam::Page, m)));
            }
            let mut pp = s.p.clone();
            let hyph = pp.hyphenate.take();
            pp.list = None;
            pp.page_style = None;
            pp.outline_level = None;
            let inner = format!("{}{}", para_props_xml(&pp), text_props_xml_ex(&s.c, hyph, &pp, &mut self.fonts));
            st.push_str(&if inner.is_empty() { format!("<style:style{at}/>") } else { format!("<style:style{at}>{inner}</style:style>") });
        }
        for s in &doc.styles.chr {
            let mut at = format!(" style:name=\"{}\"{} style:family=\"text\"", odf_name(Fam::Char, &s.name), display_attr(Fam::Char, &s.name));
            if !s.parent.is_empty() {
                at.push_str(&a("style:parent-style-name", &odf_name(Fam::Char, &s.parent)));
            }
            if s.auto_update {
                at.push_str(" style:auto-update=\"true\"");
            }
            let inner = text_props_xml(&s.c, None, &mut self.fonts);
            st.push_str(&if inner.is_empty() { format!("<style:style{at}/>") } else { format!("<style:style{at}>{inner}</style:style>") });
        }
        for s in &doc.styles.frame {
            let mut f = Frame { anchor: s.anchor, wrap: s.wrap, halign: s.halign, valign: s.valign, margin: s.margin, borders: s.borders, bg: if s.fill.is_set() { s.fill.approx() } else { s.bg }, ..Frame::default() };
            f.opacity = s.opacity();
            let g = self.graphic_attrs(&f, None);
            let anchor = match s.anchor {
                Anchor::AsChar => "as-char",
                Anchor::Para => "paragraph",
                Anchor::Char => "char",
                Anchor::Page => "page",
                Anchor::Frame => "frame",
            };
            let mut ext = String::new();
            if !s.parent.is_empty() {
                ext.push_str(&a("od:frame-parent", &odf_name(Fam::Frame, &s.parent)));
                ext.push_str(&a("od:frame-own", &s.own.to_string()));
            }
            if s.hidden {
                ext.push_str(" od:frame-hidden=\"true\"");
            }
            if s.fill.is_set() {
                ext.push_str(&fill_attr(&s.fill).replace("od:ow-fill", "od:frame-fill"));
            }
            if !s.w_mode.is_keep() || !s.h_mode.is_keep() {
                ext.push_str(&a("od:frame-size", &format!("{}:{};{}:{}", s.w_mode.code(), num(s.w, 2), s.h_mode.code(), num(s.h, 2))));
            }
            st.push_str(&format!("<style:style style:name=\"{}\"{} style:family=\"graphic\" style:parent-style-name=\"Graphics\"{ext}><style:graphic-properties text:anchor-type=\"{anchor}\"{g}/></style:style>", odf_name(Fam::Frame, &s.name), display_attr(Fam::Frame, &s.name)));
        }
        let cname = |n: &str| odf_name(Fam::Char, n);
        for l in &doc.styles.list {
            let mut x = format!("<text:list-style style:name=\"{}\"{}>", odf_name(Fam::List, &l.name), display_attr(Fam::List, &l.name));
            for (i, lv) in l.levels.iter().enumerate().take(10) {
                x.push_str(&list_level_xml(i, lv, None, &cname));
            }
            x.push_str("</text:list-style>");
            st.push_str(&x);
        }
        if let Some(l) = doc.styles.list_style(&doc.set.outline_list).filter(|_| !doc.set.outline_list.is_empty()) {
            st.push_str("<text:outline-style style:name=\"Outline\">");
            for (i, lv) in l.levels.iter().enumerate().take(10) {
                let mut lv = lv.clone();
                if matches!(lv.kind, NumKind::Bullet(_)) {
                    lv.kind = NumKind::None;
                }
                st.push_str(&list_level_xml(i, &lv, Some("text:outline-level-style"), &cname));
            }
            st.push_str("</text:outline-style>");
        }
        for (class, n, foot) in [("footnote", &doc.set.footnotes, true), ("endnote", &doc.set.endnotes, false)] {
            let mut x = format!("<text:notes-configuration text:note-class=\"{class}\" style:num-format=\"{}\" text:start-value=\"{}\"", num_format(&n.num).max("1"), n.start.saturating_sub(1));
            let at_num = if n.per_page && foot && !n.at_end { "page" } else if n.per_chapter { "chapter" } else { "document" };
            if foot {
                x.push_str(&format!(" text:footnotes-position=\"{}\" text:start-numbering-at=\"{at_num}\"", if n.at_end { "document" } else { "page" }));
            } else if n.per_chapter {
                x.push_str(" text:start-numbering-at=\"chapter\"");
            }
            if !n.page_style.is_empty() {
                x.push_str(&a("text:master-page-name", &odf_name(Fam::Page, &n.page_style)));
            }
            if !n.prefix.is_empty() {
                x.push_str(&a("style:num-prefix", &n.prefix));
            }
            if !n.suffix.is_empty() {
                x.push_str(&a("style:num-suffix", &n.suffix));
            }
            if !n.para_style.is_empty() {
                x.push_str(&a("text:default-style-name", &odf_name(Fam::Para, &n.para_style)));
            }
            if !n.anchor_style.is_empty() {
                x.push_str(&a("text:citation-body-style-name", &cname(&n.anchor_style)));
            }
            if !n.label_style.is_empty() {
                x.push_str(&a("text:citation-style-name", &cname(&n.label_style)));
            }
            if foot && n.cont_on {
                x.push_str(&format!("><text:note-continuation-notice-forward>{}</text:note-continuation-notice-forward><text:note-continuation-notice-backward>{}</text:note-continuation-notice-backward></text:notes-configuration>", esc(&n.cont_end), esc(&n.cont_start)));
            } else {
                x.push_str("/>");
            }
            st.push_str(&x);
        }
        {
            let o = &doc.set.line_num;
            let pos = match o.pos {
                LineNumPos::Left => "left",
                LineNumPos::Right => "right",
                LineNumPos::Inner => "inner",
                LineNumPos::Outer => "outer",
            };
            let cs = if o.char_style.is_empty() { String::new() } else { format!(" text:style-name=\"{}\"", cname(&o.char_style)) };
            let mut x = format!(
                "<text:linenumbering-configuration text:number-lines=\"{}\" text:increment=\"{}\" style:num-format=\"{}\"{cs} text:number-position=\"{pos}\" text:offset=\"{}\" text:count-empty-lines=\"{}\" text:count-in-text-boxes=\"{}\" text:restart-on-page=\"{}\"",
                doc.set.line_numbers,
                doc.set.line_numbers_every.max(1),
                num_format(&o.num).max("1"),
                cm(o.dist),
                o.count_empty,
                o.count_frames,
                o.restart_page
            );
            if o.sep.is_empty() || o.sep_every == 0 {
                x.push_str("/>");
            } else {
                x.push_str(&format!("><text:linenumbering-separator text:increment=\"{}\">{}</text:linenumbering-separator></text:linenumbering-configuration>", o.sep_every, esc(&o.sep)));
            }
            st.push_str(&x);
        }
        // Seitenvorlagen: erste Seite zuerst
        let mut order: Vec<&PageStyle> = Vec::new();
        if let Some(f) = doc.styles.page_style(&doc.set.first_page_style) {
            order.push(f);
        }
        for p in &doc.styles.page {
            if !order.iter().any(|o| o.name == p.name) {
                order.push(p);
            }
        }
        // Kopf-/Fußzeilen schreiben in die automatischen Vorlagen von styles.xml
        std::mem::swap(&mut self.auto, &mut self.auto_s);
        let saved_depth = self.depth;
        self.depth = 0;
        let mut layouts = String::new();
        let mut masters = String::new();
        for (i, ps) in order.iter().enumerate() {
            let lname = format!("Mpm{}", i + 1);
            layouts.push_str(&page_layout_xml(&lname, &ps.p));
            let mut m = format!("<style:master-page style:name=\"{}\"{} style:page-layout-name=\"{lname}\"", odf_name(Fam::Page, &ps.name), display_attr(Fam::Page, &ps.name));
            if !ps.next.is_empty() {
                m.push_str(&a("style:next-style-name", &odf_name(Fam::Page, &ps.next)));
            }
            m.push('>');
            for (hf, tag, sty) in [(&ps.p.header, "header", "Kopfzeile"), (&ps.p.footer, "footer", "Fußzeile")] {
                if !hf.on {
                    continue;
                }
                let part = |this: &mut Self, sid: u32| -> String {
                    if sid == 0 {
                        format!("<text:p text:style-name=\"{}\"/>", odf_name(Fam::Para, sty))
                    } else {
                        this.story_xml(sid, sty)
                    }
                };
                m.push_str(&format!("<style:{tag}>{}</style:{tag}>", part(self, hf.story)));
                if !hf.same_lr {
                    m.push_str(&format!("<style:{tag}-left>{}</style:{tag}-left>", part(self, hf.story_left)));
                }
                if !hf.same_first {
                    m.push_str(&format!("<style:{tag}-first>{}</style:{tag}-first>", part(self, hf.story_first)));
                }
            }
            m.push_str("</style:master-page>");
            masters.push_str(&m);
        }
        self.depth = saved_depth;
        std::mem::swap(&mut self.auto, &mut self.auto_s);
        format!("{HEAD}<office:document-styles {NS} office:version=\"1.3\">{}<office:styles>{st}</office:styles><office:automatic-styles>{layouts}{}</office:automatic-styles><office:master-styles>{masters}</office:master-styles></office:document-styles>", self.fonts.decls(), self.auto_s.items.join(""))
    }

    // ------------------------------------------------------------ meta.xml und settings.xml

    fn meta_xml(&self) -> String {
        let m = &self.doc.meta;
        let mut o = String::from("<meta:generator>OwnDraw</meta:generator>");
        let mut add = |tag: &str, v: &str| {
            if !v.is_empty() {
                o.push_str(&format!("<{tag}>{}</{tag}>", esc(v)));
            }
        };
        add("dc:title", &m.title);
        add("dc:subject", &m.subject);
        add("dc:description", &m.description);
        for k in m.keywords.split(',').map(str::trim).filter(|k| !k.is_empty()) {
            add("meta:keyword", k);
        }
        add("meta:initial-creator", &m.author);
        add("dc:creator", &m.author);
        add("meta:creation-date", &iso_out(&m.created));
        add("dc:date", &iso_out(&m.modified));
        add("dc:language", &self.doc.set.lang);
        for (k, v) in &m.custom {
            o.push_str(&format!("<meta:user-defined meta:name=\"{}\">{}</meta:user-defined>", esc(k), esc(v)));
        }
        format!("{HEAD}<office:document-meta {NS} office:version=\"1.3\"><office:meta>{o}</office:meta></office:document-meta>")
    }

    fn settings_xml(&self) -> String {
        let doc = self.doc;
        let mut extra = serde_json::Map::new();
        let builtin_t = builtin().table;
        let custom: Vec<&TableStyle> = doc.styles.table.iter().filter(|t| !builtin_t.iter().any(|b| b == *t)).collect();
        if !custom.is_empty() {
            extra.insert("table_styles".into(), serde_json::to_value(&custom).unwrap_or_default());
        }
        if !doc.set.watermark.text.is_empty() {
            extra.insert("watermark".into(), serde_json::to_value(&doc.set.watermark).unwrap_or_default());
        }
        if let Some(m) = &doc.merge {
            extra.insert("merge".into(), serde_json::to_value(m).unwrap_or_default());
        }
        if !doc.bookmark_props.is_empty() {
            extra.insert("bookmark_props".into(), serde_json::to_value(&doc.bookmark_props).unwrap_or_default());
        }
        if !doc.set.protect.is_empty() {
            extra.insert("protect".into(), serde_json::Value::String(doc.set.protect.clone()));
            extra.insert("protect_mode".into(), serde_json::Value::from(doc.set.protect_mode));
        }
        if doc.set.num_recognize {
            extra.insert("num_recognize".into(), serde_json::Value::Bool(true));
        }
        if doc.set.form != FormSettings::default() {
            extra.insert("form".into(), serde_json::to_value(&doc.set.form).unwrap_or_default());
        }
        let mut items = format!("<config:config-item config:name=\"RecordChanges\" config:type=\"boolean\">{}</config:config-item>", doc.set.track);
        if !extra.is_empty() {
            items.push_str(&format!("<config:config-item config:name=\"OwnDrawExtra\" config:type=\"string\">{}</config:config-item>", esc(&serde_json::Value::Object(extra).to_string())));
        }
        format!("{HEAD}<office:document-settings {NS} office:version=\"1.3\"><office:settings><config:config-item-set config:name=\"ooo:configuration-settings\">{items}</config:config-item-set></office:settings></office:document-settings>")
    }
}

/// Makros an Ereignissen eines Rahmens als `office:event-listeners` (Sprache „ownwrite:befehle“, Befehlsfolge als JSON).
fn events_xml(ev: &FrameEvents) -> String {
    if ev.is_empty() {
        return String::new();
    }
    let mut o = String::from("<office:event-listeners>");
    for (i, (_, odf)) in FrameEvents::ALL.iter().enumerate() {
        let m = ev.get(i);
        if m.is_empty() {
            continue;
        }
        o.push_str(&format!(
            "<script:event-listener xmlns:script=\"urn:oasis:names:tc:opendocument:xmlns:script:1.0\" script:language=\"ownwrite:befehle\" script:event-name=\"{odf}\" script:macro-name=\"{}\" od:cmds=\"{}\"/>",
            esc(&m.name),
            esc(&serde_json::to_string(&m.cmds).unwrap_or_default())
        ));
    }
    o.push_str("</office:event-listeners>");
    o
}

/// Deutscher Name der Überschriftsvorlage zu einem ODT-Standardnamen.
fn de_name_for(en: &str) -> String {
    std_to_de(Fam::Para, en).unwrap_or_else(|| en.to_string())
}

/// Text mit ODF-Leerraumregeln: Leerzeichenfolgen als `text:s`, Tabulator, Zeilenumbruch.
fn text_xml(s: &str, prev: &mut bool) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut o = String::with_capacity(s.len() + 8);
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            ' ' => {
                let mut k = 0;
                while i + k < c.len() && c[i + k] == ' ' {
                    k += 1;
                }
                if *prev {
                    o.push_str(&format!("<text:s text:c=\"{k}\"/>"));
                    *prev = false;
                } else {
                    o.push(' ');
                    *prev = true;
                    if k > 1 {
                        o.push_str(&format!("<text:s text:c=\"{}\"/>", k - 1));
                        *prev = false;
                    }
                }
                i += k;
                continue;
            }
            '\t' => {
                o.push_str("<text:tab/>");
                *prev = true;
            }
            LINE_BREAK | '\n' => {
                o.push_str("<text:line-break/>");
                *prev = true;
            }
            OBJ | '\r' => {}
            ch => {
                match ch {
                    '&' => o.push_str("&amp;"),
                    '<' => o.push_str("&lt;"),
                    '>' => o.push_str("&gt;"),
                    ch if (ch as u32) < 0x20 || ch == '\u{FFFE}' || ch == '\u{FFFF}' => {}
                    ch => o.push(ch),
                }
                *prev = false;
            }
        }
        i += 1;
    }
    o
}

/// ODF-Wertattribute einer Zelle mit Zahlenwert (Zahl, Prozent, Währung, Datum, Uhrzeit, Wahrheitswert).
fn value_attrs(v: f64, f: &crate::ownwrite::numfmt::NumFmt) -> String {
    use crate::ownwrite::numfmt::{ymd_of, NumCat};
    match f.cat {
        NumCat::Prozent => format!(" office:value-type=\"percentage\" office:value=\"{v}\""),
        NumCat::Waehrung => format!(" office:value-type=\"currency\" office:value=\"{v}\" office:currency=\"{}\"", if f.currency == "€" { "EUR".to_string() } else if f.currency == "$" { "USD".to_string() } else { esc(&f.currency) }),
        NumCat::Datum => {
            let (y, m, d) = ymd_of(v);
            let secs = ((v - v.floor()) * 86400.0).round() as i64;
            if secs > 0 {
                format!(" office:value-type=\"date\" office:date-value=\"{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}\"", secs / 3600, (secs / 60) % 60, secs % 60)
            } else {
                format!(" office:value-type=\"date\" office:date-value=\"{y:04}-{m:02}-{d:02}\"")
            }
        }
        NumCat::Uhrzeit => {
            let secs = ((v - v.floor()) * 86400.0).round() as i64;
            format!(" office:value-type=\"time\" office:time-value=\"PT{:02}H{:02}M{:02}S\"", secs / 3600, (secs / 60) % 60, secs % 60)
        }
        NumCat::Wahrheitswert => format!(" office:value-type=\"boolean\" office:boolean-value=\"{}\"", v != 0.0),
        _ => format!(" office:value-type=\"float\" office:value=\"{v}\""),
    }
}

/// Eigene Kontur als `draw:contour-polygon` (Anteile × 10000 im viewBox); leer ohne eigene Punkte.
fn contour_polygon_xml(f: &Frame) -> String {
    if !f.contour || f.contour_pts.len() < 6 {
        return String::new();
    }
    let pts: Vec<String> = f.contour_pts.chunks_exact(2).filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| format!("{},{}", (p[0].clamp(-1.0, 2.0) * 10000.0).round() as i32, (p[1].clamp(-1.0, 2.0) * 10000.0).round() as i32)).collect();
    if pts.len() < 3 {
        return String::new();
    }
    format!("<draw:contour-polygon svg:width=\"{}\" svg:height=\"{}\" svg:viewBox=\"0 0 10000 10000\" draw:points=\"{}\" draw:recreate-on-edit=\"false\"/>", cm(f.w), cm(f.h), pts.join(" "))
}
