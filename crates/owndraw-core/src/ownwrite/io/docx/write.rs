//! Word schreiben: Paket, Formatvorlagen, Nummerierung, Einstellungen, Abschnitte, Noten, Kommentare.
//! Absätze, Felder, Rahmen und Tabellen stehen in `wpara.rs` (derselbe `W`).

use super::util::*;
use crate::ownwrite::fonts;
use crate::ownwrite::io::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

pub(super) const RT: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const CT_MAIN: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml";
const CT_TEMPLATE: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml";
const CT_WML: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";

/// Beziehungen eines Pakets-Teils.
#[derive(Default, Clone)]
pub(super) struct Rels {
    items: Vec<(String, String, String, bool)>,
}

impl Rels {
    /// Legt eine Beziehung an (oder liefert die vorhandene gleiche) und gibt die ID zurück.
    pub(super) fn add(&mut self, ty: &str, target: &str, ext: bool) -> String {
        if let Some(r) = self.items.iter().find(|r| r.1 == ty && r.2 == target && r.3 == ext) {
            return r.0.clone();
        }
        let id = format!("rId{}", self.items.len() + 1);
        self.items.push((id.clone(), ty.to_string(), target.to_string(), ext));
        id
    }
    fn xml(&self) -> String {
        let mut o = format!(r#"{XML_HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
        for (id, ty, t, ext) in &self.items {
            o.push_str(&format!(r#"<Relationship Id="{id}" Type="{ty}" Target="{}"{}/>"#, esc(t), if *ext { r#" TargetMode="External""# } else { "" }));
        }
        o.push_str("</Relationships>");
        o
    }
}

struct Part {
    path: String,
    ct: Option<String>,
    data: Vec<u8>,
    rels: Option<Rels>,
}

/// Zustand eines Abschnitts beim Schreiben.
#[derive(Clone)]
pub(super) struct Sect {
    pub style: String,
    pub cols: Columns,
    /// Seitennummer ab hier neu (0 = fortlaufend).
    pub start: u32,
    /// Wie der Abschnitt beginnt: „nextPage“ oder „continuous“.
    pub ty: &'static str,
}

/// Schreibzustand.
pub(super) struct W<'a> {
    pub doc: &'a Doc,
    pub imgs: &'a Images,
    /// Als Dokumentvorlage (.dotx) schreiben.
    pub as_template: bool,
    pub rels: Rels,
    pub media: Vec<(String, Vec<u8>)>,
    pub media_of: HashMap<String, String>,
    parts: Vec<Part>,
    pub ann: u32,
    pub docpr: u32,
    pub sdt: u32,
    pub para_ids: HashMap<String, String>,
    pub char_ids: HashMap<String, String>,
    abstracts: Vec<String>,
    /// Instanzen: (abstractNum-Index, Neubeginn (Ebene, Wert)).
    nums: Vec<(usize, Option<(u8, u32)>)>,
    pub cur_num: HashMap<String, u32>,
    base_num: HashMap<String, u32>,
    /// (unsere ID, Word-ID, Endnote?)
    pub notes: Vec<(u32, u32, bool)>,
    pub note_word: HashMap<u32, u32>,
    /// Kommentar-ID → Word-IDs (Kommentar und seine Antworten).
    pub cmt_word: HashMap<u32, Vec<u32>>,
    pub bm_names: HashMap<String, String>,
    pub bm_ids: HashMap<String, u32>,
    pub bm_with_end: HashSet<String>,
    pub ref_paras: HashSet<u32>,
    pub ref_notes: HashSet<u32>,
    pub bm_text: HashMap<String, String>,
    pub para_text: HashMap<u32, String>,
    pub seq: HashMap<String, u32>,
    hf_cache: HashMap<(u32, bool, bool), String>,
    hf_count: u32,
    pub even_odd: bool,
    pub mirror: bool,
    pub pending_break: Break,
    /// Läufe, die der nächste Absatz an den Anfang bekommt (Wasserzeichen, Notenzeichen, Seitenrahmen).
    pub lead_runs: Option<String>,
    pub depth: usize,
    /// Eigene Objekte (Medien, Tabellendokumente) für die Begleitdatei `customXml/ownwrite-objekte.json`.
    pub owobj: Vec<serde_json::Value>,
    /// Zusätzliche Paketteile: (Pfad, Medientyp, Inhalt).
    pub extra_parts: Vec<(String, String, Vec<u8>)>,
    /// Verknüpfung für die nächste Zeichnung (Beziehungs-ID).
    pub hlink: Option<String>,
}

/// Schriftname für Word: eigene Schriften auf die maßgleichen verbreiteten abbilden, fremde Namen behalten.
pub(super) fn font_word(name: &str) -> String {
    // Merkmale am Namen („…:smcp“) schreibt Word als eigene Elemente
    let name = crate::ownwrite::otl::split_font(name).0;
    if fonts::names().iter().any(|n| n.eq_ignore_ascii_case(name.trim())) {
        fonts::family_of(name).export_name().to_string()
    } else {
        name.to_string()
    }
}

/// Zeit (ISO „JJJJ-MM-TTTHH:MM“) → W3CDTF für Word.
pub(super) fn w3c(t: &str) -> String {
    let t = t.trim();
    match t.len() {
        16 => format!("{t}:00Z"),
        10 => format!("{t}T00:00:00Z"),
        19 => format!("{t}Z"),
        _ => t.to_string(),
    }
}

pub(super) fn tog(name: &str, on: bool) -> String {
    if on {
        format!("<w:{name}/>")
    } else {
        format!(r#"<w:{name} w:val="0"/>"#)
    }
}

/// Gleiche Spalteneinstellung?
fn cols_eq(a: &Columns, b: &Columns) -> bool {
    a.n.max(1) == b.n.max(1) && (a.gap - b.gap).abs() < 0.2 && a.sep.visible() == b.sep.visible() && a.widths.len() == b.widths.len() && a.widths.iter().zip(&b.widths).all(|(x, y)| (x - y).abs() < 0.01)
}

impl<'a> W<'a> {
    fn new(doc: &'a Doc, imgs: &'a Images) -> W<'a> {
        let mut w = W {
            doc,
            imgs,
            as_template: false,
            rels: Rels::default(),
            media: Vec::new(),
            media_of: HashMap::new(),
            parts: Vec::new(),
            ann: 100,
            docpr: 0,
            sdt: 1000,
            para_ids: HashMap::new(),
            char_ids: HashMap::new(),
            abstracts: Vec::new(),
            nums: Vec::new(),
            cur_num: HashMap::new(),
            base_num: HashMap::new(),
            notes: Vec::new(),
            note_word: HashMap::new(),
            cmt_word: HashMap::new(),
            bm_names: HashMap::new(),
            bm_ids: HashMap::new(),
            bm_with_end: HashSet::new(),
            ref_paras: HashSet::new(),
            ref_notes: HashSet::new(),
            bm_text: HashMap::new(),
            para_text: HashMap::new(),
            seq: HashMap::new(),
            hf_cache: HashMap::new(),
            hf_count: 0,
            even_odd: false,
            mirror: false,
            pending_break: Break::None,
            lead_runs: None,
            depth: 0,
            owobj: Vec::new(),
            extra_parts: Vec::new(),
            hlink: None,
        };
        // Vorlagen-IDs eindeutig vergeben
        let mut used: HashSet<String> = HashSet::new();
        for s in &doc.styles.para {
            let id = match para_to_word(&s.name) {
                Some((id, _)) => id,
                None => ascii_id(&s.name),
            };
            let id = unique(&mut used, id);
            w.para_ids.insert(s.name.clone(), id);
        }
        for s in &doc.styles.chr {
            let id = match char_to_word(&s.name) {
                Some((id, _)) => id,
                None => ascii_id(&s.name),
            };
            let id = unique(&mut used, id);
            w.char_ids.insert(s.name.clone(), id);
        }
        // Kommentare: Word-IDs fortlaufend, Antworten gleich dahinter
        let mut n = 0u32;
        for c in &doc.comments {
            let mut v = vec![n];
            n += 1;
            for _ in &c.replies {
                v.push(n);
                n += 1;
            }
            w.cmt_word.insert(c.id, v);
        }
        w
    }

    /// Durchsucht das Dokument nach Verweiszielen, Textmarken-Enden und Textmarken-Inhalten.
    fn prescan(&mut self) {
        let doc = self.doc;
        let mut inlined: HashSet<u32> = HashSet::new();
        for st in doc.stories.values() {
            for blk in &st.blocks {
                let Block::Para(p) = blk else { continue };
                let mut open: Vec<(String, String)> = Vec::new();
                for r in &p.runs {
                    match &r.a.inl {
                        Some(Inline::Field(Field::Ref { target, .. })) => match target {
                            RefTarget::Para(i) => {
                                self.ref_paras.insert(*i);
                            }
                            RefTarget::Note(i) => {
                                self.ref_notes.insert(*i);
                            }
                            RefTarget::Bookmark(_) => {}
                        },
                        Some(Inline::BookmarkEnd(n)) => {
                            self.bm_with_end.insert(n.clone());
                            if let Some(i) = open.iter().rposition(|(m, _)| m == n) {
                                let (_, t) = open.remove(i);
                                self.bm_text.entry(n.clone()).or_insert(t);
                            }
                        }
                        Some(Inline::Bookmark(n)) => open.push((n.clone(), String::new())),
                        Some(Inline::Frame(id)) => {
                            inlined.insert(*id);
                        }
                        None => {
                            for (_, t) in open.iter_mut() {
                                t.push_str(&r.t);
                            }
                        }
                        _ => {}
                    }
                }
                if p.id != 0 {
                    self.para_text.insert(p.id, p.text().replace(OBJ, ""));
                }
            }
        }
        // Rahmen an der Seite ohne Anker im Text
        let lead: Vec<u32> = doc.frames.iter().filter(|(id, f)| f.anchor == Anchor::Page && !inlined.contains(id)).map(|(id, _)| *id).collect();
        if !lead.is_empty() {
            let mut s = String::new();
            for id in lead {
                let rpr = String::new();
                s.push_str(&self.frame_run(id, &rpr));
            }
            self.lead_runs = Some(s);
        }
    }

    // ------------------------------------------------------------ Textmarken

    /// Word-Textmarkenname zu unserem Namen (eindeutig).
    pub(super) fn bm_name(&mut self, name: &str) -> String {
        if let Some(n) = self.bm_names.get(name) {
            return n.clone();
        }
        let base = bookmark_name(name);
        let mut n = base.clone();
        let mut i = 2;
        while self.bm_names.values().any(|v| *v == n) {
            n = format!("{}_{i}", base.chars().take(36).collect::<String>());
            i += 1;
        }
        self.bm_names.insert(name.to_string(), n.clone());
        n
    }

    pub(super) fn next_ann(&mut self) -> u32 {
        self.ann += 1;
        self.ann
    }

    // ------------------------------------------------------------ Nummerierung

    /// Erste (unveränderte) Nummerinstanz einer Listenvorlage, falls schon angelegt.
    pub(super) fn base_num(&self, list: &str) -> Option<u32> {
        self.base_num.get(list).copied()
    }

    /// Erste Nummerinstanz einer Listenvorlage (wird bei Bedarf angelegt).
    fn base_id(&mut self, list: &str) -> Option<u32> {
        if let Some(i) = self.base_num.get(list) {
            return Some(*i);
        }
        self.doc.styles.list_style(list)?;
        let ai = match self.abstracts.iter().position(|a| a == list) {
            Some(i) => i,
            None => {
                self.abstracts.push(list.to_string());
                self.abstracts.len() - 1
            }
        };
        self.nums.push((ai, None));
        let id = self.nums.len() as u32;
        self.base_num.insert(list.to_string(), id);
        self.cur_num.entry(list.to_string()).or_insert(id);
        Some(id)
    }

    /// Nummer-ID (numId) für Listenvorlage und Absatz; bei `restart > 0` eine neue Instanz mit Neubeginn auf Ebene `lvl`.
    pub(super) fn num_for_list(&mut self, list: &str, restart: u32, lvl: u8) -> Option<u32> {
        let base = self.base_id(list)?;
        if restart > 0 {
            let ai = self.nums[base as usize - 1].0;
            self.nums.push((ai, Some((lvl.min(8), restart))));
            let id = self.nums.len() as u32;
            self.cur_num.insert(list.to_string(), id);
            return Some(id);
        }
        Some(self.cur_num.get(list).copied().unwrap_or(base))
    }

    /// Nummer-ID, die eine Vorlage über `numPr` bekommt (immer die erste Instanz).
    fn style_num_id(&mut self, list: &str) -> Option<u32> {
        self.base_id(list)
    }

    fn numbering_xml(&self) -> String {
        let doc = self.doc;
        let outline = &doc.set.outline_list;
        let mut o = format!(r#"{XML_HEAD}<w:numbering {ROOT_NS}>"#);
        for (i, name) in self.abstracts.iter().enumerate() {
            let Some(ls) = doc.styles.list_style(name) else { continue };
            let multi = ls.levels.iter().any(|l| l.show_levels > 1);
            o.push_str(&format!(r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="{}"/><w:name w:val="{}"/>"#, if multi { "multilevel" } else { "hybridMultilevel" }, esc(name)));
            for l in 0..9u8 {
                let lv = ls.level(l);
                o.push_str(&format!(r#"<w:lvl w:ilvl="{l}"><w:start w:val="{}"/><w:numFmt w:val="{}"/>"#, lv.start, num_fmt_word(&lv.kind)));
                if name == outline {
                    if let Some(sid) = self.para_ids.get(&format!("Überschrift {}", l + 1)) {
                        o.push_str(&format!(r#"<w:pStyle w:val="{sid}"/>"#));
                    }
                }
                o.push_str(&format!(r#"<w:suff w:val="{}"/>"#, match lv.follow { Follow::Tab => "tab", Follow::Space => "space", Follow::Nothing => "nothing" }));
                // Text der Ebene: Präfix, Platzhalter der angezeigten Ebenen, Suffix
                let text = match &lv.kind {
                    NumKind::Bullet(c) => c.to_string(),
                    NumKind::None => String::new(),
                    _ => {
                        let n = lv.show_levels.max(1).min(l + 1);
                        let first = l + 2 - n;
                        let nums: Vec<String> = (first..=l + 1).map(|k| format!("%{k}")).collect();
                        format!("{}{}{}", lv.prefix, nums.join("."), lv.suffix)
                    }
                };
                o.push_str(&format!(r#"<w:lvlText w:val="{}"/><w:lvlJc w:val="{}"/>"#, esc(&text), match lv.align { Align::Center => "center", Align::Right => "right", _ => "left" }));
                let hang = lv.text_at - lv.label_at;
                let ind = if hang >= 0.0 { format!(r#"w:left="{}" w:hanging="{}""#, tw(lv.text_at), tw(hang)) } else { format!(r#"w:left="{}" w:firstLine="{}""#, tw(lv.text_at), tw(-hang)) };
                o.push_str(&format!(r#"<w:pPr><w:ind {ind}/></w:pPr>"#));
                if let NumKind::Bullet(_) = lv.kind {
                    o.push_str(r#"<w:rPr><w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans" w:cs="Liberation Sans" w:hint="default"/></w:rPr>"#);
                }
                o.push_str("</w:lvl>");
            }
            o.push_str("</w:abstractNum>");
        }
        for (i, (ai, ov)) in self.nums.iter().enumerate() {
            o.push_str(&format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{ai}"/>"#, i + 1));
            if let Some((l, v)) = ov {
                o.push_str(&format!(r#"<w:lvlOverride w:ilvl="{l}"><w:startOverride w:val="{v}"/></w:lvlOverride>"#));
            }
            o.push_str("</w:num>");
        }
        o.push_str("</w:numbering>");
        o
    }

    // ------------------------------------------------------------ Formatvorlagen

    fn styles_xml(&mut self) -> String {
        let doc = self.doc;
        let base = CharFmt::default();
        let std_pf = ParaFmt::default();
        let _ = std_pf;
        let mut o = format!(r#"{XML_HEAD}<w:styles {ROOT_NS}>"#);
        let lang = if doc.set.lang.is_empty() { "de-DE".to_string() } else { doc.set.lang.clone() };
        let f = font_word(&base.font);
        o.push_str(&format!(
            r#"<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="{f}" w:hAnsi="{f}" w:eastAsia="{f}" w:cs="{f}"/><w:sz w:val="{}"/><w:szCs w:val="{}"/><w:lang w:val="{lang}" w:eastAsia="{lang}" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>"#,
            (base.size * 2.0).round() as i64,
            (base.size * 2.0).round() as i64
        ));
        o.push_str(r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#);
        o.push_str(r#"<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style>"#);
        o.push_str(r#"<w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style>"#);
        for s in &doc.styles.para {
            let id = self.para_ids.get(&s.name).cloned().unwrap_or_default();
            let word = para_to_word(&s.name);
            let name = word.as_ref().map(|w| w.1.clone()).unwrap_or_else(|| s.name.clone());
            let default = s.name == "Standard";
            o.push_str(&format!(r#"<w:style w:type="paragraph"{}{} w:styleId="{id}"><w:name w:val="{}"/>"#, if default { r#" w:default="1""# } else { "" }, if word.is_none() { r#" w:customStyle="1""# } else { "" }, esc(&name)));
            if !s.parent.is_empty() {
                if let Some(pid) = self.para_ids.get(&s.parent) {
                    o.push_str(&format!(r#"<w:basedOn w:val="{pid}"/>"#));
                }
            }
            if !s.next.is_empty() && s.next != s.name {
                if let Some(nid) = self.para_ids.get(&s.next) {
                    o.push_str(&format!(r#"<w:next w:val="{nid}"/>"#));
                }
            }
            if s.hidden {
                o.push_str("<w:semiHidden/>");
            } else {
                o.push_str("<w:qFormat/>");
            }
            let mut pp = s.p.clone();
            // Liste der Vorlage → numPr
            let mut num = None;
            if let Some(l) = pp.list.clone().filter(|l| !l.is_empty()) {
                num = self.style_num_id(&l).map(|n| (n, 0u8));
            }
            if !doc.set.outline_list.is_empty() && s.name.starts_with("Überschrift ") && pp.outline_level.is_some_and(|l| (1..=9).contains(&l)) {
                let lv = pp.outline_level.unwrap_or(1) - 1;
                num = self.style_num_id(&doc.set.outline_list.clone()).map(|n| (n, lv));
            }
            pp.list = None;
            let pbb = pp.break_before == Some(Break::Page);
            let ppr = self.ppr_inner(&pp, num, pbb);
            if !ppr.is_empty() {
                o.push_str(&format!("<w:pPr>{ppr}</w:pPr>"));
            }
            let rpr = rpr_inner(&s.c);
            if !rpr.is_empty() {
                o.push_str(&format!("<w:rPr>{rpr}</w:rPr>"));
            }
            o.push_str("</w:style>");
        }
        for s in &doc.styles.chr {
            let id = self.char_ids.get(&s.name).cloned().unwrap_or_default();
            let word = char_to_word(&s.name);
            let name = word.as_ref().map(|w| w.1.clone()).unwrap_or_else(|| s.name.clone());
            o.push_str(&format!(r#"<w:style w:type="character"{} w:styleId="{id}"><w:name w:val="{}"/><w:basedOn w:val="DefaultParagraphFont"/>"#, if word.is_none() { r#" w:customStyle="1""# } else { "" }, esc(&name)));
            o.push_str(if s.hidden { "<w:semiHidden/>" } else { "<w:qFormat/>" });
            let rpr = rpr_inner(&s.c);
            if !rpr.is_empty() {
                o.push_str(&format!("<w:rPr>{rpr}</w:rPr>"));
            }
            o.push_str("</w:style>");
        }
        o.push_str(r#"<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/><w:uiPriority w:val="39"/><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style>"#);
        o.push_str("</w:styles>");
        o
    }

    // ------------------------------------------------------------ Abschnitte

    /// Textbereich-Spalten, die für den Block gelten (Bereich oder Seitenvorlage).
    fn block_cols(&self, b: &Block, style: &str) -> Columns {
        let sec = b.sec();
        if sec != 0 {
            if let Some(s) = self.doc.sections.get(&sec) {
                return s.cols.clone();
            }
        }
        self.doc.styles.page_or_default(style).p.cols
    }

    /// (Seitenvorlage, Seitennummer, Umbruch davor) eines Blocks.
    fn block_page(&self, b: &Block) -> (String, u32, Break) {
        match b {
            Block::Para(p) => {
                let f = self.doc.styles.para_fmt(p);
                (f.page_style, f.page_number, f.break_before)
            }
            Block::Table(t) => (t.p.page_style.clone(), 0, t.p.break_before),
        }
    }

    fn state_first(&self, b: &Block) -> (Sect, bool) {
        let doc = self.doc;
        let (ps, pn, _) = self.block_page(b);
        let mut style = if doc.styles.page_style(&doc.set.first_page_style).is_some() { doc.set.first_page_style.clone() } else { "Standard".to_string() };
        let mut suppress = false;
        if !ps.is_empty() && doc.styles.page_style(&ps).is_some() {
            style = ps;
            suppress = true;
        }
        let cols = self.block_cols(b, &style);
        (Sect { style, cols, start: pn, ty: "nextPage" }, suppress)
    }

    /// Wenn vor `b` ein neuer Abschnitt beginnen muss: der neue Zustand und ob der Umbruch dadurch schon erledigt ist.
    fn need_section(&self, b: &Block, cur: &Sect) -> Option<(Sect, bool)> {
        let (ps, pn, brk) = self.block_page(b);
        let exists = !ps.is_empty() && self.doc.styles.page_style(&ps).is_some();
        let switch = (exists && ps != cur.style) || (pn > 0 && (brk == Break::Page || exists));
        if switch {
            let style = if exists { ps } else { cur.style.clone() };
            let cols = self.block_cols(b, &style);
            return Some((Sect { style, cols, start: pn, ty: "nextPage" }, true));
        }
        let cols = self.block_cols(b, &cur.style);
        if !cols_eq(&cols, &cur.cols) {
            return Some((Sect { style: cur.style.clone(), cols, start: 0, ty: "continuous" }, false));
        }
        None
    }

    fn cols_xml(&self, c: &Columns, content_w: f32) -> String {
        let n = c.n.max(1);
        if n == 1 {
            return r#"<w:cols w:space="708"/>"#.to_string();
        }
        let sep = if c.sep.visible() { r#" w:sep="1""# } else { "" };
        if c.widths.len() == n as usize && c.widths.iter().all(|w| *w > 0.0) {
            let sum: f32 = c.widths.iter().sum();
            let avail = (content_w - c.gap * (n as f32 - 1.0)).max(36.0);
            let mut s = format!(r#"<w:cols w:num="{n}" w:space="{}" w:equalWidth="0"{sep}>"#, tw(c.gap));
            for (i, w) in c.widths.iter().enumerate() {
                let sp = if i + 1 < n as usize { format!(r#" w:space="{}""#, tw(c.gap)) } else { String::new() };
                s.push_str(&format!(r#"<w:col w:w="{}"{sp}/>"#, tw(avail * w / sum)));
            }
            s.push_str("</w:cols>");
            s
        } else {
            format!(r#"<w:cols w:num="{n}" w:space="{}"{sep}/>"#, tw(c.gap))
        }
    }

    /// Kopf-/Fußzeilenteil schreiben (einmal je Inhalt) und seine Beziehungs-ID im Dokument liefern.
    fn hf_part(&mut self, story: u32, footer: bool, wm: bool) -> String {
        let key = (story, footer, wm);
        if let Some(id) = self.hf_cache.get(&key) {
            return id.clone();
        }
        self.hf_count += 1;
        let (tag, file, rty, ct) = if footer { ("ftr", format!("footer{}.xml", self.hf_count), "footer", "footer+xml") } else { ("hdr", format!("header{}.xml", self.hf_count), "header", "header+xml") };
        let saved_rels = std::mem::take(&mut self.rels);
        let saved_lead = self.lead_runs.take();
        self.lead_runs = if wm && !footer { Some(self.watermark_run()) } else { None };
        let mut body = String::new();
        if story == 0 {
            let st = Story::with_style(if footer { "Fußzeile" } else { "Kopfzeile" });
            self.blocks_of(&st, &mut body);
        } else {
            self.story_blocks(story, &mut body);
        }
        self.lead_runs = saved_lead;
        let rels = std::mem::replace(&mut self.rels, saved_rels);
        let xml = format!(r#"{XML_HEAD}<w:{tag} {ROOT_NS}>{body}</w:{tag}>"#);
        self.parts.push(Part { path: format!("word/{file}"), ct: Some(format!("{CT_WML}{ct}")), data: xml.into_bytes(), rels: Some(rels) });
        let id = self.rels.add(&format!("{RT}{rty}"), &file, false);
        self.hf_cache.insert(key, id.clone());
        id
    }

    /// Wasserzeichen als VML-Textpfad (wie von Word erzeugt).
    fn watermark_run(&self) -> String {
        let wm = &self.doc.set.watermark;
        let rot = ((360.0 - wm.angle) % 360.0 + 360.0) % 360.0;
        let font = font_word(&wm.font);
        let color = if wm.color == 0 { "silver".to_string() } else { format!("#{}", hex6(wm.color)) };
        let opacity = (1.0 - wm.transparency.min(100) as f32 / 100.0).clamp(0.0, 1.0);
        format!(
            r##"<w:r><w:rPr><w:noProof/></w:rPr><w:pict><v:shapetype id="_x0000_t136" coordsize="21600,21600" o:spt="136" adj="10800" path="m@7,l@8,m@5,21600l@6,21600e"><v:formulas><v:f eqn="sum #0 0 10800"/><v:f eqn="prod #0 2 1"/><v:f eqn="sum 21600 0 @1"/><v:f eqn="sum 0 0 @2"/><v:f eqn="sum 21600 0 @3"/><v:f eqn="if @0 @3 0"/><v:f eqn="if @0 21600 @1"/><v:f eqn="if @0 0 @2"/><v:f eqn="if @0 @4 21600"/><v:f eqn="mid @5 @6"/><v:f eqn="mid @8 @5"/><v:f eqn="mid @7 @8"/><v:f eqn="mid @6 @7"/><v:f eqn="sum @6 0 @5"/></v:formulas><v:path textpathok="t" o:connecttype="custom" o:connectlocs="@9,0;@10,10800;@11,21600;@12,10800" o:connectangles="270,180,90,0"/><v:textpath on="t" fitshape="t"/><v:handles><v:h position="#0,bottomRight" xrange="6629,14971"/></v:handles><o:lock v:ext="edit" text="t" shapetype="t"/></v:shapetype><v:shape id="PowerPlusWaterMarkObject1" o:spid="_x0000_s2049" type="#_x0000_t136" style="position:absolute;margin-left:0;margin-top:0;width:430pt;height:107pt;rotation:{rot};z-index:-251658752;mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin" o:allowincell="f" fillcolor="{color}" stroked="f"><v:fill opacity="{opacity:.2}"/><v:textpath style="font-family:&quot;{}&quot;;font-size:1pt" string="{}"/></v:shape></w:pict></w:r>"##,
            esc(&font),
            esc(&wm.text)
        )
    }

    /// `w:sectPr` für den Abschnitt (Kopf-/Fußzeilen werden bei Bedarf als Teile angelegt).
    fn sect_xml(&mut self, s: &Sect) -> String {
        let doc = self.doc;
        let ps = doc.styles.page_or_default(&s.style);
        let p = &ps.p;
        let wm = !doc.set.watermark.text.is_empty();
        let mut o = String::from("<w:sectPr>");
        let title_pg = (p.header.on && !p.header.same_first) || (p.footer.on && !p.footer.same_first);
        if !p.header.same_lr && p.header.on || !p.footer.same_lr && p.footer.on {
            self.even_odd = true;
        }
        if p.layout == PageLayout::Mirrored {
            self.mirror = true;
        }
        // Kopfzeilen
        // Ohne eigene Kopf-/Fußzeile erbt ein Abschnitt die vorige; gibt es sonst welche, schreiben wir leere.
        let any_h = doc.styles.page.iter().any(|x| x.p.header.on);
        let any_f = doc.styles.page.iter().any(|x| x.p.footer.on);
        let hdef = if p.header.on || wm || any_h { Some(self.hf_part(if p.header.on { p.header.story } else { 0 }, false, wm)) } else { None };
        let fdef = if p.footer.on || any_f { Some(self.hf_part(if p.footer.on { p.footer.story } else { 0 }, true, false)) } else { None };
        if let Some(id) = &hdef {
            o.push_str(&format!(r#"<w:headerReference w:type="default" r:id="{id}"/>"#));
        }
        if p.header.on && !p.header.same_lr {
            let id = self.hf_part(p.header.story_left, false, wm);
            o.push_str(&format!(r#"<w:headerReference w:type="even" r:id="{id}"/>"#));
        }
        if title_pg {
            let id = if p.header.on && !p.header.same_first {
                Some(self.hf_part(p.header.story_first, false, wm))
            } else {
                hdef.clone()
            };
            if let Some(id) = id {
                o.push_str(&format!(r#"<w:headerReference w:type="first" r:id="{id}"/>"#));
            }
        }
        if let Some(id) = &fdef {
            o.push_str(&format!(r#"<w:footerReference w:type="default" r:id="{id}"/>"#));
        }
        if p.footer.on && !p.footer.same_lr {
            let id = self.hf_part(p.footer.story_left, true, false);
            o.push_str(&format!(r#"<w:footerReference w:type="even" r:id="{id}"/>"#));
        }
        if title_pg {
            let id = if p.footer.on && !p.footer.same_first { Some(self.hf_part(p.footer.story_first, true, false)) } else { fdef.clone() };
            if let Some(id) = id {
                o.push_str(&format!(r#"<w:footerReference w:type="first" r:id="{id}"/>"#));
            }
        }
        if s.ty != "nextPage" {
            o.push_str(&format!(r#"<w:type w:val="{}"/>"#, s.ty));
        }
        let top = p.mt + if p.header.on { p.header.height + p.header.spacing } else { 0.0 };
        let bottom = p.mb + if p.footer.on { p.footer.height + p.footer.spacing } else { 0.0 };
        o.push_str(&format!(r#"<w:pgSz w:w="{}" w:h="{}"{}/>"#, tw(p.w), tw(p.h), if p.w > p.h { r#" w:orient="landscape""# } else { "" }));
        o.push_str(&format!(r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="{}"/>"#, tw(top), tw(p.mr), tw(bottom), tw(p.ml), tw(p.mt), tw(p.mb), tw(p.gutter)));
        let tray_no: String = p.tray.chars().filter(|c| c.is_ascii_digit()).take(6).collect();
        if !tray_no.is_empty() {
            o.push_str(&format!(r#"<w:paperSrc w:first="{tray_no}" w:other="{tray_no}"/>"#));
        }
        if p.borders.any() {
            o.push_str(r#"<w:pgBorders w:offsetFrom="text">"#);
            for (n, b, i) in [("top", &p.borders.t, 2), ("left", &p.borders.l, 0), ("bottom", &p.borders.b, 3), ("right", &p.borders.r, 1)] {
                o.push_str(&format!("<w:{n} {}/>", border_attrs(b, p.borders.pad[i], false)));
            }
            o.push_str("</w:pgBorders>");
        }
        if doc.set.line_numbers {
            let o2 = &doc.set.line_num;
            o.push_str(&format!(r#"<w:lnNumType w:countBy="{}" w:distance="{}" w:restart="{}"/>"#, doc.set.line_numbers_every.max(1), tw(o2.dist), if o2.restart_page { "newPage" } else { "continuous" }));
        }
        let fmt = match p.num {
            NumKind::Arabic | NumKind::None | NumKind::Bullet(_) => "decimal",
            ref k => num_fmt_word(k),
        };
        if fmt != "decimal" || s.start > 0 {
            o.push_str(&format!(r#"<w:pgNumType w:fmt="{fmt}"{}/>"#, if s.start > 0 { format!(r#" w:start="{}""#, s.start) } else { String::new() }));
        }
        o.push_str(&self.cols_xml(&s.cols, p.content_w()));
        if title_pg {
            o.push_str("<w:titlePg/>");
        }
        if p.dir == TextDir::Ttb {
            o.push_str(r#"<w:textDirection w:val="tbRl"/>"#);
        }
        if p.grid.mode != GridMode::None {
            let body_h = (p.h - p.mt - p.mb).max(20.0);
            let pitch = body_h / p.grid.lines.max(1) as f32;
            let ty = if p.grid.mode == GridMode::Chars { "linesAndChars" } else { "lines" };
            o.push_str(&format!(r#"<w:docGrid w:type="{ty}" w:linePitch="{}"/>"#, tw(pitch)));
        }
        o.push_str("</w:sectPr>");
        o
    }

    /// Haupttext samt Abschnittswechseln.
    fn body_xml(&mut self) -> String {
        let doc = self.doc;
        let st = doc.body();
        let mut out = String::new();
        let first = match st.blocks.first() {
            Some(b) => b,
            None => return out,
        };
        let (mut cur, mut suppress) = self.state_first(first);
        for (i, blk) in st.blocks.iter().enumerate() {
            let next = st.blocks.get(i + 1).and_then(|b| self.need_section(b, &cur));
            let sect = next.as_ref().map(|_| self.sect_xml(&cur));
            match blk {
                Block::Para(p) => self.para(p, sect.as_deref(), suppress, &mut out),
                Block::Table(t) => {
                    self.table(t, suppress, &mut out);
                    if let Some(s) = &sect {
                        out.push_str(&format!("<w:p><w:pPr>{s}</w:pPr></w:p>"));
                    }
                }
            }
            suppress = false;
            if let Some((n, sup)) = next {
                cur = n;
                suppress = sup;
            }
        }
        out.push_str(&self.sect_xml(&cur));
        out
    }

    // ------------------------------------------------------------ Noten, Kommentare

    fn notes_xml(&mut self, end: bool) -> String {
        let (tag, sep) = if end { ("endnotes", "endnote") } else { ("footnotes", "footnote") };
        let mut o = format!(r#"{XML_HEAD}<w:{tag} {ROOT_NS}>"#);
        o.push_str(&format!(r#"<w:{sep} w:type="separator" w:id="-1"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:separator/></w:r></w:p></w:{sep}>"#));
        o.push_str(&format!(r#"<w:{sep} w:type="continuationSeparator" w:id="0"><w:p><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:r><w:continuationSeparator/></w:r></w:p></w:{sep}>"#));
        let mut i = 0;
        let saved_rels = std::mem::take(&mut self.rels);
        let mut done = 0;
        while i < self.notes.len() {
            let (our, wid, e) = self.notes[i];
            i += 1;
            if e != end {
                continue;
            }
            done += 1;
            let Some(n) = self.doc.notes.get(&our) else { continue };
            let sty = self.char_ids.get(if end { "Endnotenanker" } else { "Fußnotenanker" }).cloned().unwrap_or_default();
            let rs = if sty.is_empty() { String::new() } else { format!(r#"<w:rPr><w:rStyle w:val="{sty}"/></w:rPr>"#) };
            let mark = if end { "endnoteRef" } else { "footnoteRef" };
            let saved_lead = self.lead_runs.take();
            self.lead_runs = Some(if n.label.is_empty() { format!(r#"<w:r>{rs}<w:{mark}/></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>"#) } else { format!(r#"<w:r>{rs}<w:t>{}</w:t></w:r><w:r><w:t xml:space="preserve"> </w:t></w:r>"#, esc(&n.label)) });
            let mut body = String::new();
            self.story_blocks(n.story, &mut body);
            self.lead_runs = saved_lead;
            o.push_str(&format!(r#"<w:{sep} w:id="{wid}">{body}</w:{sep}>"#));
        }
        let _ = done;
        let rels = std::mem::replace(&mut self.rels, saved_rels);
        o.push_str(&format!("</w:{tag}>"));
        // Beziehungen des Teils merken
        self.parts.push(Part { path: format!("word/{tag}.xml"), ct: Some(format!("{CT_WML}{tag}+xml")), data: o.clone().into_bytes(), rels: Some(rels) });
        o
    }

    fn comments_xml(&mut self) -> (String, String) {
        let doc = self.doc;
        let saved_rels = std::mem::take(&mut self.rels);
        let mut o = format!(r#"{XML_HEAD}<w:comments {ROOT_NS}>"#);
        let mut ex = format!(r#"{XML_HEAD}<w15:commentsEx {ROOT_NS}>"#);
        let para_id = |wid: u32| format!("{:08X}", 0x1A00_0000u32 + wid);
        for c in &doc.comments {
            let ids = self.cmt_word.get(&c.id).cloned().unwrap_or_default();
            let Some(&main) = ids.first() else { continue };
            let one = |o: &mut String, ex: &mut String, wid: u32, parent: Option<u32>, author: &str, time: &str, text: &str, done: bool| {
                let ini: String = author.split_whitespace().filter_map(|w| w.chars().next()).take(3).collect();
                let d = if time.is_empty() { String::new() } else { format!(r#" w:date="{}""#, esc(&w3c(time))) };
                o.push_str(&format!(r#"<w:comment w:id="{wid}" w:author="{}"{d} w:initials="{}">"#, esc(author), esc(&ini)));
                let lines: Vec<&str> = text.split('\n').collect();
                let mut lead = true;
                for (li, line) in lines.iter().enumerate() {
                    let last = li + 1 == lines.len();
                    let pid = if last { format!(r#" w14:paraId="{}""#, para_id(wid)) } else { String::new() };
                    let annot = if lead { r#"<w:r><w:annotationRef/></w:r>"# } else { "" };
                    lead = false;
                    let runs: String = crate::ownwrite::richtext::parse(line)
                        .iter()
                        .map(|sp| {
                            let mut rpr = String::new();
                            if sp.bold {
                                rpr.push_str("<w:b/>");
                            }
                            if sp.italic {
                                rpr.push_str("<w:i/>");
                            }
                            if sp.underline {
                                rpr.push_str(r#"<w:u w:val="single"/>"#);
                            }
                            let rpr = if rpr.is_empty() { String::new() } else { format!("<w:rPr>{rpr}</w:rPr>") };
                            format!(r#"<w:r>{rpr}<w:t xml:space="preserve">{}</w:t></w:r>"#, esc(&sp.text))
                        })
                        .collect();
                    let runs = if runs.is_empty() { r#"<w:r><w:t xml:space="preserve"></w:t></w:r>"#.to_string() } else { runs };
                    o.push_str(&format!(r#"<w:p{pid}><w:pPr/>{annot}{runs}</w:p>"#));
                }
                let par = parent.map(|p| format!(r#" w15:paraIdParent="{}""#, para_id(p))).unwrap_or_default();
                ex.push_str(&format!(r#"<w15:commentEx w15:paraId="{}"{par} w15:done="{}"/>"#, para_id(wid), if done { 1 } else { 0 }));
                o.push_str("</w:comment>");
            };
            one(&mut o, &mut ex, main, None, &c.author, &c.time, &c.text, c.done);
            for (i, r) in c.replies.iter().enumerate() {
                if let Some(&wid) = ids.get(i + 1) {
                    one(&mut o, &mut ex, wid, Some(main), &r.author, &r.time, &r.text, c.done);
                }
            }
        }
        o.push_str("</w:comments>");
        ex.push_str("</w15:commentsEx>");
        let rels = std::mem::replace(&mut self.rels, saved_rels);
        self.parts.push(Part { path: "word/comments.xml".into(), ct: Some(format!("{CT_WML}comments+xml")), data: o.clone().into_bytes(), rels: if rels.items.is_empty() { None } else { Some(rels) } });
        (o, ex)
    }

    // ------------------------------------------------------------ Einstellungen, Eigenschaften

    fn settings_xml(&self) -> String {
        let doc = self.doc;
        let s = &doc.set;
        let mut o = format!(r#"{XML_HEAD}<w:settings {ROOT_NS}><w:zoom w:percent="100"/>"#);
        if doc.styles.page_style(&s.first_page_style).is_some_and(|p| p.p.bg != 0) || doc.styles.page_style("Standard").is_some_and(|p| p.p.bg != 0) {
            o.push_str("<w:displayBackgroundShape/>");
        }
        if self.mirror {
            o.push_str("<w:mirrorMargins/>");
        }
        if s.track {
            o.push_str("<w:trackRevisions/>");
        }
        if !s.protect.is_empty() {
            let edit = match s.protect_mode {
                1 => "comments",
                2 => "trackedChanges",
                3 => "forms",
                _ => "readOnly",
            };
            o.push_str(&format!(r#"<w:documentProtection w:edit="{edit}" w:enforcement="1"/>"#));
        }
        o.push_str(&format!(r#"<w:defaultTabStop w:val="{}"/>"#, tw(s.tab.max(1.0))));
        if doc.styles.para_style_fmt("Standard").hyphenate {
            o.push_str("<w:autoHyphenation/>");
        }
        if self.even_odd {
            o.push_str("<w:evenAndOddHeaders/>");
        }
        o.push_str(r#"<w:characterSpacingControl w:val="doNotCompress"/>"#);
        for (tag, ns, sep) in [("footnotePr", &s.footnotes, "footnote"), ("endnotePr", &s.endnotes, "endnote")] {
            let pos = if tag == "footnotePr" && ns.at_end { r#"<w:pos w:val="docEnd"/>"# } else { "" };
            o.push_str(&format!(r#"<w:{tag}>{pos}<w:numFmt w:val="{}"/><w:numStart w:val="{}"/><w:numRestart w:val="{}"/><w:{sep} w:id="-1"/><w:{sep} w:id="0"/></w:{tag}>"#, match &ns.num { NumKind::Arabic | NumKind::None | NumKind::Bullet(_) => "decimal", k => num_fmt_word(k) }, ns.start.max(1), if ns.per_page && !ns.at_end { "eachPage" } else { "continuous" }));
        }
        let lang = if s.lang.is_empty() { "de-DE" } else { &s.lang };
        o.push_str(r#"<w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat>"#);
        o.push_str(&format!(r#"<w:themeFontLang w:val="{lang}"/><w:decimalSymbol w:val=","/><w:listSeparator w:val=";"/></w:settings>"#));
        o
    }

    fn core_xml(&self) -> String {
        let m = &self.doc.meta;
        let mut o = format!(r#"{XML_HEAD}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:dcterms="http://purl.org/dc/terms/" xmlns:dcmitype="http://purl.org/dc/dcmitype/" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">"#);
        o.push_str(&format!("<dc:title>{}</dc:title><dc:subject>{}</dc:subject><dc:creator>{}</dc:creator><cp:keywords>{}</cp:keywords><dc:description>{}</dc:description><cp:lastModifiedBy>{}</cp:lastModifiedBy>", esc(&m.title), esc(&m.subject), esc(&m.author), esc(&m.keywords), esc(&m.description), esc(&m.author)));
        if !m.created.is_empty() {
            o.push_str(&format!(r#"<dcterms:created xsi:type="dcterms:W3CDTF">{}</dcterms:created>"#, esc(&w3c(&m.created))));
        }
        if !m.modified.is_empty() {
            o.push_str(&format!(r#"<dcterms:modified xsi:type="dcterms:W3CDTF">{}</dcterms:modified>"#, esc(&w3c(&m.modified))));
        }
        o.push_str("</cp:coreProperties>");
        o
    }

    fn app_xml(&self) -> String {
        format!(r#"{XML_HEAD}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes"><Application>OwnWrite</Application><AppVersion>{}</AppVersion><DocSecurity>0</DocSecurity></Properties>"#, env!("CARGO_PKG_VERSION").split('.').take(2).collect::<Vec<_>>().join("."))
    }

    fn custom_xml(&self) -> Option<String> {
        let c = &self.doc.meta.custom;
        if c.is_empty() {
            return None;
        }
        let mut o = format!(r#"{XML_HEAD}<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/custom-properties" xmlns:vt="http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes">"#);
        for (i, (k, v)) in c.iter().enumerate() {
            o.push_str(&format!(r#"<property fmtid="{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}" pid="{}" name="{}"><vt:lpwstr>{}</vt:lpwstr></property>"#, i + 2, esc(k), esc(v)));
        }
        o.push_str("</Properties>");
        Some(o)
    }

    /// Literaturquellen als benutzerdefiniertes XML (Word-Literaturverwaltung).
    fn sources_xml(&self) -> Option<String> {
        let src = &self.doc.sources;
        if src.is_empty() {
            return None;
        }
        let mut o = format!(r#"{XML_HEAD}<b:Sources SelectedStyle="" xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography" xmlns="http://schemas.openxmlformats.org/officeDocument/2006/bibliography">"#);
        for s in src {
            o.push_str("<b:Source>");
            o.push_str(&format!("<b:Tag>{}</b:Tag><b:SourceType>{}</b:SourceType>", esc(&s.key), esc(if s.kind.is_empty() { "Book" } else { &s.kind })));
            if !s.author.is_empty() {
                let (first, last) = match s.author.trim().rsplit_once(' ') {
                    Some((f, l)) => (f.to_string(), l.to_string()),
                    None => (String::new(), s.author.trim().to_string()),
                };
                o.push_str(&format!("<b:Author><b:Author><b:NameList><b:Person><b:Last>{}</b:Last><b:First>{}</b:First></b:Person></b:NameList></b:Author></b:Author>", esc(&last), esc(&first)));
            }
            for (tag, v) in [("Title", &s.title), ("Year", &s.year), ("Publisher", &s.publisher), ("City", &s.place), ("Pages", &s.pages), ("URL", &s.url)] {
                if !v.is_empty() {
                    o.push_str(&format!("<b:{tag}>{}</b:{tag}>", esc(v)));
                }
            }
            o.push_str("</b:Source>");
        }
        o.push_str("</b:Sources>");
        Some(o)
    }

    /// Legt ein Diagramm (`word/charts/chartN.xml`) samt eingebetteter Tabelle an; liefert die Beziehungs-ID im aktuellen Teil.
    pub(super) fn add_chart(&mut self, build: impl FnOnce(bool) -> String, xlsx: Vec<u8>) -> String {
        let n = self.parts.iter().filter(|p| p.path.starts_with("word/charts/chart")).count() + 1;
        let with_data = !xlsx.is_empty();
        let xml = build(with_data);
        let mut rels = None;
        if with_data {
            let file = format!("Microsoft_Excel_Sheet{n}.xlsx");
            let mut r = Rels::default();
            r.add(&format!("{RT}package"), &format!("../embeddings/{file}"), false);
            rels = Some(r);
            self.parts.push(Part { path: format!("word/embeddings/{file}"), ct: None, data: xlsx, rels: None });
        }
        self.parts.push(Part { path: format!("word/charts/chart{n}.xml"), ct: Some("application/vnd.openxmlformats-officedocument.drawingml.chart+xml".to_string()), data: xml.into_bytes(), rels });
        self.rels.add(&format!("{RT}chart"), &format!("charts/chart{n}.xml"), false)
    }

    fn add_part(&mut self, path: &str, ct: Option<&str>, data: String) {
        self.parts.push(Part { path: path.to_string(), ct: ct.map(String::from), data: data.into_bytes(), rels: None });
    }

    // ------------------------------------------------------------ Paket

    fn finish(mut self) -> Result<Vec<u8>, String> {
        let doc = self.doc;
        self.prescan();
        // Vorlagen mit Liste vorab nummerieren, damit styles.xml die IDs kennt
        let body = self.body_xml();
        let foot = self.notes_xml(false);
        let endn = self.notes_xml(true);
        let _ = (foot, endn);
        let (_cm, cmx) = self.comments_xml();
        let styles = self.styles_xml();
        let numbering = self.numbering_xml();
        let settings = self.settings_xml();
        let bg = doc.styles.page_style("Standard").map(|p| p.p.bg).filter(|c| *c != 0).map(|c| format!(r#"<w:background w:color="{}"/>"#, hex6(c))).unwrap_or_default();
        let document = format!(r#"{XML_HEAD}<w:document {ROOT_NS}>{bg}<w:body>{body}</w:body></w:document>"#);
        let mut rels = std::mem::take(&mut self.rels);
        rels.add(&format!("{RT}styles"), "styles.xml", false);
        rels.add(&format!("{RT}numbering"), "numbering.xml", false);
        rels.add(&format!("{RT}settings"), "settings.xml", false);
        rels.add(&format!("{RT}footnotes"), "footnotes.xml", false);
        rels.add(&format!("{RT}endnotes"), "endnotes.xml", false);
        rels.add(&format!("{RT}comments"), "comments.xml", false);
        rels.add("http://schemas.microsoft.com/office/2011/relationships/commentsExtended", "commentsExtended.xml", false);
        let sources = self.sources_xml();
        if sources.is_some() {
            rels.add(&format!("{RT}customXml"), "../customXml/item1.xml", false);
        }
        self.parts.push(Part { path: "word/document.xml".into(), ct: Some((if self.as_template { CT_TEMPLATE } else { CT_MAIN }).into()), data: document.into_bytes(), rels: Some(rels) });
        self.add_part("word/styles.xml", Some(&format!("{CT_WML}styles+xml")), styles);
        self.add_part("word/numbering.xml", Some(&format!("{CT_WML}numbering+xml")), numbering);
        self.add_part("word/settings.xml", Some(&format!("{CT_WML}settings+xml")), settings);
        self.add_part("word/commentsExtended.xml", Some("application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml"), cmx);
        let core = self.core_xml();
        self.add_part("docProps/core.xml", Some("application/vnd.openxmlformats-package.core-properties+xml"), core);
        let app = self.app_xml();
        self.add_part("docProps/app.xml", Some("application/vnd.openxmlformats-officedocument.extended-properties+xml"), app);
        let mut root = Rels::default();
        root.add(&format!("{RT}officeDocument"), "word/document.xml", false);
        root.add("http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties", "docProps/core.xml", false);
        root.add(&format!("{RT}extended-properties"), "docProps/app.xml", false);
        if let Some(c) = self.custom_xml() {
            self.add_part("docProps/custom.xml", Some("application/vnd.openxmlformats-officedocument.custom-properties+xml"), c);
            root.add(&format!("{RT}custom-properties"), "docProps/custom.xml", false);
        }
        if let Some(s) = sources {
            self.add_part("customXml/item1.xml", Some("application/xml"), s);
            self.add_part("customXml/itemProps1.xml", Some("application/vnd.openxmlformats-officedocument.customXmlProperties+xml"), format!(r#"{XML_HEAD}<ds:datastoreItem ds:itemID="{{B1B2C3D4-0000-4000-8000-000000000001}}" xmlns:ds="http://schemas.openxmlformats.org/officeDocument/2006/customXml"><ds:schemaRefs><ds:schemaRef ds:uri="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"/></ds:schemaRefs></ds:datastoreItem>"#));
            let mut r = Rels::default();
            r.add(&format!("{RT}customXmlProps"), "itemProps1.xml", false);
            if let Some(p) = self.parts.iter_mut().find(|p| p.path == "customXml/item1.xml") {
                p.rels = Some(r);
            }
        }
        if !self.owobj.is_empty() {
            let json = serde_json::to_string(&self.owobj).unwrap_or_default();
            self.add_part("customXml/ownwrite-objekte.json", Some("application/json"), json);
            for (path, ct, data) in std::mem::take(&mut self.extra_parts) {
                self.parts.push(Part { path, ct: Some(ct), data, rels: None });
            }
        }
        // Inhaltstypen
        let mut ct = format!(r#"{XML_HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#);
        let mut exts: Vec<String> = Vec::new();
        for (n, _) in &self.media {
            let e = ext_of(n);
            if !exts.contains(&e) {
                exts.push(e);
            }
        }
        for e in &exts {
            let m = match e.as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "gif" => "image/gif",
                "bmp" => "image/bmp",
                "tif" | "tiff" => "image/tiff",
                _ => "application/octet-stream",
            };
            ct.push_str(&format!(r#"<Default Extension="{e}" ContentType="{m}"/>"#));
        }
        if self.parts.iter().any(|p| p.path.ends_with(".xlsx")) {
            ct.push_str(r#"<Default Extension="xlsx" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/>"#);
        }
        for p in &self.parts {
            if let Some(c) = &p.ct {
                ct.push_str(&format!(r#"<Override PartName="/{}" ContentType="{c}"/>"#, p.path));
            }
        }
        ct.push_str("</Types>");
        // Zip
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        let put = |z: &mut zip::ZipWriter<Cursor<Vec<u8>>>, name: &str, data: &[u8]| -> Result<(), String> {
            z.start_file(name, opt).map_err(|e| e.to_string())?;
            z.write_all(data).map_err(|e| e.to_string())
        };
        put(&mut z, "[Content_Types].xml", ct.as_bytes())?;
        put(&mut z, "_rels/.rels", root.xml().as_bytes())?;
        for p in &self.parts {
            put(&mut z, &p.path, &p.data)?;
            if let Some(r) = &p.rels {
                let (dir, file) = p.path.rsplit_once('/').unwrap_or(("", &p.path));
                put(&mut z, &format!("{dir}/_rels/{file}.rels"), r.xml().as_bytes())?;
            }
        }
        for (n, b) in &self.media {
            put(&mut z, &format!("word/media/{n}"), b)?;
        }
        Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
    }
}

fn unique(used: &mut HashSet<String>, id: String) -> String {
    let mut n = id.clone();
    let mut i = 2;
    while !used.insert(n.clone()) {
        n = format!("{id}{i}");
        i += 1;
    }
    n
}

/// Attribute einer Rahmenlinie (`w:val`, `w:sz`, `w:space`, `w:color`).
pub(super) fn border_attrs(b: &Border, space: f32, shadow: bool) -> String {
    let val = if !b.visible() {
        "nil"
    } else {
        match b.style {
            BorderStyle::Solid => "single",
            BorderStyle::Dotted => "dotted",
            BorderStyle::Dashed => "dashed",
            BorderStyle::Double => "double",
        }
    };
    let sz = ((b.w * 8.0).round() as i64).clamp(2, 96);
    let color = if (b.color >> 24) == 0 { "auto".to_string() } else { hex6(b.color) };
    format!(r#"w:val="{val}" w:sz="{sz}" w:space="{}" w:color="{color}"{}"#, (space.round() as i64).clamp(0, 31), if shadow { r#" w:shadow="1""# } else { "" })
}

/// Inhalt von `w:rPr` in Schemareihenfolge (ohne `rStyle` und `rPrChange`).
pub(super) fn rpr_inner(p: &CharProps) -> String {
    let mut s = String::new();
    if let Some(f) = &p.font {
        let n = esc(&font_word(f));
        s.push_str(&format!(r#"<w:rFonts w:ascii="{n}" w:hAnsi="{n}" w:eastAsia="{n}" w:cs="{n}"/>"#));
    }
    if let Some(b) = p.bold {
        s.push_str(&tog("b", b));
        s.push_str(&tog("bCs", b));
    }
    if let Some(i) = p.italic {
        s.push_str(&tog("i", i));
        s.push_str(&tog("iCs", i));
    }
    match p.caps {
        Some(Caps::Upper) => s.push_str("<w:caps/>"),
        Some(Caps::Small) => s.push_str("<w:smallCaps/>"),
        Some(Caps::None) => s.push_str(r#"<w:caps w:val="0"/><w:smallCaps w:val="0"/>"#),
        _ => {}
    }
    match p.strike {
        Some(Strike::None) => s.push_str(r#"<w:strike w:val="0"/><w:dstrike w:val="0"/>"#),
        Some(Strike::Double) => s.push_str("<w:dstrike/>"),
        Some(_) => s.push_str("<w:strike/>"),
        None => {}
    }
    if let Some(o) = p.outline {
        s.push_str(&tog("outline", o));
    }
    if let Some(o) = p.shadow {
        s.push_str(&tog("shadow", o));
    }
    match p.relief {
        Some(Relief::Raised) => s.push_str("<w:emboss/>"),
        Some(Relief::Engraved) => s.push_str("<w:imprint/>"),
        _ => {}
    }
    if let Some(o) = p.hidden {
        s.push_str(&tog("vanish", o));
    }
    if let Some(c) = p.color {
        s.push_str(&format!(r#"<w:color w:val="{}"/>"#, if (c >> 24) == 0 { "auto".to_string() } else { hex6(c) }));
    }
    if let Some(sp) = p.spacing {
        s.push_str(&format!(r#"<w:spacing w:val="{}"/>"#, tw(sp)));
    }
    if let Some(w) = p.scale_w {
        s.push_str(&format!(r#"<w:w w:val="{}"/>"#, (w.round() as i64).clamp(1, 600)));
    }
    if let Some(k) = p.kerning {
        s.push_str(&format!(r#"<w:kern w:val="{}"/>"#, if k { 1 } else { 0 }));
    }
    if let Some(sz) = p.size {
        let h = (sz * 2.0).round() as i64;
        s.push_str(&format!(r#"<w:sz w:val="{h}"/><w:szCs w:val="{h}"/>"#));
    }
    if let Some(u) = p.underline {
        let val = match u {
            LineKind::None => "none",
            LineKind::Single if p.words_only == Some(true) => "words",
            LineKind::Single => "single",
            LineKind::Double => "double",
            LineKind::Bold => "thick",
            LineKind::Dotted => "dotted",
            LineKind::Dash => "dash",
            LineKind::Wave => "wave",
        };
        let col = match p.underline_color {
            Some(c) if (c >> 24) != 0 => format!(r#" w:color="{}""#, hex6(c)),
            _ => String::new(),
        };
        s.push_str(&format!(r#"<w:u w:val="{val}"{col}/>"#));
    }
    if p.blink == Some(true) {
        s.push_str(r#"<w:effect w:val="blinkBackground"/>"#);
    }
    if let Some(b) = p.char_border.filter(|b| b.visible()) {
        s.push_str(&format!("<w:bdr {}/>", border_attrs(&b, p.char_border_pad.unwrap_or(1.0), p.char_border_shadow.unwrap_or(0.0) > 0.0)));
    }
    if let Some(h) = p.highlight {
        s.push_str(&format!(r#"<w:shd w:val="clear" w:color="auto" w:fill="{}"/>"#, if (h >> 24) == 0 { "auto".to_string() } else { hex6(h) }));
    }
    match p.pos {
        Some(VPos::Sup) => s.push_str(r#"<w:vertAlign w:val="superscript"/>"#),
        Some(VPos::Sub) => s.push_str(r#"<w:vertAlign w:val="subscript"/>"#),
        Some(VPos::Base) => s.push_str(r#"<w:vertAlign w:val="baseline"/>"#),
        None => {}
    }
    match (p.emphasis, p.emphasis_below == Some(true)) {
        (Some(Emphasis::Dot | Emphasis::Disc), false) => s.push_str(r#"<w:em w:val="dot"/>"#),
        (Some(Emphasis::Dot | Emphasis::Disc), true) => s.push_str(r#"<w:em w:val="underDot"/>"#),
        (Some(Emphasis::Circle), false) => s.push_str(r#"<w:em w:val="circle"/>"#),
        (Some(Emphasis::Circle), true) => s.push_str(r#"<w:em w:val="underDot"/>"#),
        (Some(Emphasis::Accent), _) => s.push_str(r#"<w:em w:val="comma"/>"#),
        (Some(Emphasis::None), _) => s.push_str(r#"<w:em w:val="none"/>"#),
        _ => {}
    }
    if let Some(l) = &p.lang {
        if !l.is_empty() {
            s.push_str(&format!(r#"<w:lang w:val="{0}" w:eastAsia="{0}"/>"#, esc(l)));
        }
    }
    if p.two_lines == Some(true) {
        let br = match p.two_brackets.unwrap_or(0) {
            1 => "round",
            2 => "square",
            3 => "angle",
            4 => "curly",
            _ => "none",
        };
        s.push_str(&format!(r#"<w:eastAsianLayout w:id="1" w:combine="1" w:combineBrackets="{br}"/>"#));
    }
    // OpenType-Merkmale (Word 2010)
    s.push_str(&crate::ownwrite::otl::docx_rpr(&crate::ownwrite::otl::of_props(p)));
    s
}

/// Schreibt ein Textdokument als Word-Datei (.docx).
pub(super) fn export(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    W::new(doc, imgs).finish()
}

/// Schreibt ein Textdokument als Word-Dokumentvorlage (.dotx).
pub(super) fn export_template(doc: &Doc, imgs: &Images) -> Result<Vec<u8>, String> {
    let mut w = W::new(doc, imgs);
    w.as_template = true;
    w.finish()
}
