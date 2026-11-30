//! ODT lesen, Teil 1: Paket öffnen, Vorlagen, Seitenvorlagen, Listenvorlagen, Metadaten, Einstellungen.
//! Der Text (Absätze, Tabellen, Rahmen, Felder …) steht in `odt_rtext.rs`.

use super::rprops::*;
use super::util::*;
use crate::ownwrite::io::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read};

/// Höchste Verschachtelungstiefe beim Lesen (Schutz vor Stapelüberlauf).
pub(super) const MAX_DEPTH: usize = 40;
/// Größenbegrenzung beim Entpacken (ZIP-Bomben).
const MAX_ENTRY: u64 = 256 << 20;
const MAX_IMAGES_TOTAL: usize = 512 << 20;

#[derive(Clone, Copy)]
pub(super) enum RegKind {
    Ins,
    Del,
    Fmt,
}

/// Nachverfolgte Änderung aus `text:changed-region`.
pub(super) struct Region<'a> {
    pub kind: RegKind,
    pub rev: u32,
    pub node: N<'a>,
}

/// Lesezustand.
pub(super) struct Rd<'a> {
    pub zip: Option<RefCell<zip::ZipArchive<Cursor<&'a [u8]>>>>,
    pub doc: Doc,
    pub imgs: Images,
    pub img_files: HashMap<String, String>,
    pub img_total: usize,
    pub fonts: HashMap<String, String>,
    /// Vorlagen nach (Familie, Name): [0] = styles.xml (bzw. flache Datei), [1] = content.xml.
    pub styles: [HashMap<(String, String), (N<'a>, bool)>; 2],
    /// Benannte Vorlagen von Tabelle 0 in Dateireihenfolge.
    pub order: Vec<(String, String)>,
    pub defaults: HashMap<String, N<'a>>,
    pub lists: [HashMap<String, (N<'a>, bool)>; 2],
    pub list_order: Vec<String>,
    pub list_names: HashMap<(usize, String), String>,
    pub list_taken: HashMap<String, (usize, String)>,
    pub layouts: HashMap<String, N<'a>>,
    pub master_nodes: HashMap<String, N<'a>>,
    pub master_order: Vec<String>,
    pub data_styles: HashMap<String, N<'a>>,
    pub scope: usize,
    pub text_w: f32,
    pub ann_ends: HashSet<String>,
    pub ann_by_name: HashMap<String, usize>,
    pub cmt_open: Vec<(String, u32)>,
    pub regions: HashMap<String, Region<'a>>,
    pub ins_cur: u32,
    pub fmt_cur: u32,
    pub ref_ids: HashMap<String, u32>,
    pub note_ids: HashMap<String, u32>,
    pub list_seen: HashSet<String>,
    pub user_fields: Vec<(String, String)>,
    pub cur_link: String,
    /// Verkettete Textrahmen: Rahmen → Name des Folgerahmens (`draw:chain-next-name`).
    pub chains: Vec<(u32, String)>,
    pub depth: usize,
    pub extra: Option<serde_json::Value>,
}

fn parse_xml(s: &str) -> Result<roxmltree::Document<'_>, String> {
    let opt = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 8_000_000 };
    roxmltree::Document::parse_with_options(s, opt).map_err(|e| format!("Der Text der Datei ist beschädigt: {e}"))
}

/// Text aus Bytes: UTF-8 (mit/ohne BOM), UTF-16 mit BOM.
fn decode(b: &[u8]) -> String {
    if let Some(r) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(r).into_owned();
    }
    for (bom, le) in [(&[0xFF, 0xFE], true), (&[0xFE, 0xFF], false)] {
        if let Some(r) = b.strip_prefix(bom) {
            let u = r.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
            return char::decode_utf16(u).map(|c| c.unwrap_or('\u{FFFD}')).collect();
        }
    }
    String::from_utf8_lossy(b).into_owned()
}

fn read_entry(z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut e = z.by_name(name).ok()?;
    let mut v = Vec::new();
    e.by_ref().take(MAX_ENTRY).read_to_end(&mut v).ok()?;
    Some(decode(&v))
}

/// Liest ein ODT-Paket oder eine flache `.fodt`-Datei.
pub(super) fn run(bytes: &[u8]) -> Result<(Doc, Images), String> {
    let head = bytes.iter().skip_while(|b| b.is_ascii_whitespace() || **b == 0xEF || **b == 0xBB || **b == 0xBF).copied().next();
    let (mut flat, mut content, mut styles, mut meta, mut settings) = (None, None, None, None, None);
    let mut zip = None;
    if bytes.starts_with(b"PK") {
        let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Das ist keine OpenDocument-Datei (.odt): das Paket lässt sich nicht öffnen.".to_string())?;
        if z.len() > 20_000 {
            return Err("Die Datei enthält unplausibel viele Einträge.".into());
        }
        if let Some(mt) = read_entry(&mut z, "mimetype") {
            if !mt.trim().starts_with("application/vnd.oasis.opendocument.text") {
                return Err("Das ist keine OpenDocument-Textdatei (falscher Dateityp im Paket).".into());
            }
        }
        content = Some(read_entry(&mut z, "content.xml").ok_or("In der Datei fehlt der Text (content.xml).")?);
        styles = read_entry(&mut z, "styles.xml");
        meta = read_entry(&mut z, "meta.xml");
        settings = read_entry(&mut z, "settings.xml");
        zip = Some(RefCell::new(z));
    } else if head == Some(b'<') {
        flat = Some(decode(bytes));
    } else {
        return Err("Das ist keine OpenDocument-Datei (.odt, .ott oder .fodt).".into());
    }
    let main = parse_xml(flat.as_deref().or(content.as_deref()).unwrap_or(""))?;
    let sdoc = styles.as_deref().and_then(|s| parse_xml(s).ok());
    let mdoc = meta.as_deref().and_then(|s| parse_xml(s).ok());
    let setdoc = settings.as_deref().and_then(|s| parse_xml(s).ok());
    let mut rd = Rd::new(zip);
    let mroot = main.root_element();
    let xf = crate::ownwrite::xforms::read_odf(mroot);
    if let Some(sd) = &sdoc {
        rd.load_fonts(sd.root_element());
        rd.load_styles(sd.root_element(), 0);
    }
    rd.load_fonts(mroot);
    rd.load_styles(mroot, if sdoc.is_some() { 1 } else { 0 });
    if let Some(sd) = &sdoc {
        rd.build_all(Some(sd.root_element()), mroot);
    } else {
        rd.build_all(Some(mroot), mroot);
    }
    if let Some(m) = &mdoc {
        rd.read_meta(m.root_element());
    } else if flat.is_some() {
        rd.read_meta(mroot);
    }
    if let Some(s) = &setdoc {
        rd.read_settings(s.root_element());
    } else if flat.is_some() {
        rd.read_settings(mroot);
    }
    rd.scope = 1;
    rd.scan(mroot);
    rd.body(mroot);
    let (mut d, imgs) = rd.finish();
    d.xforms = xf;
    Ok((d, imgs))
}

impl<'a> Rd<'a> {
    fn new(zip: Option<RefCell<zip::ZipArchive<Cursor<&'a [u8]>>>>) -> Rd<'a> {
        Rd {
            zip,
            doc: Doc::default(),
            imgs: Images::new(),
            img_files: HashMap::new(),
            img_total: 0,
            fonts: HashMap::new(),
            styles: [HashMap::new(), HashMap::new()],
            order: Vec::new(),
            defaults: HashMap::new(),
            lists: [HashMap::new(), HashMap::new()],
            list_order: Vec::new(),
            list_names: HashMap::new(),
            list_taken: HashMap::new(),
            layouts: HashMap::new(),
            master_nodes: HashMap::new(),
            master_order: Vec::new(),
            data_styles: HashMap::new(),
            scope: 0,
            text_w: 481.9,
            ann_ends: HashSet::new(),
            ann_by_name: HashMap::new(),
            cmt_open: Vec::new(),
            regions: HashMap::new(),
            ins_cur: 0,
            fmt_cur: 0,
            ref_ids: HashMap::new(),
            note_ids: HashMap::new(),
            list_seen: HashSet::new(),
            user_fields: Vec::new(),
            cur_link: String::new(),
            chains: Vec::new(),
            depth: 0,
            extra: None,
        }
    }

    /// Entpackte Datei aus dem Paket (mit Größenbegrenzung).
    pub fn entry_bytes(&mut self, name: &str) -> Option<Vec<u8>> {
        let name = name.trim_start_matches("./").trim_start_matches('/');
        let z = self.zip.as_ref()?;
        let mut z = z.borrow_mut();
        let mut e = z.by_name(name).ok()?;
        let mut v = Vec::new();
        e.by_ref().take(64 << 20).read_to_end(&mut v).ok()?;
        drop(e);
        self.img_total += v.len();
        if self.img_total > MAX_IMAGES_TOTAL {
            return None;
        }
        Some(v)
    }

    /// Inhalt einer Teildatei als Text (für eingebettete Objekte).
    pub fn entry_text(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches("./").trim_start_matches('/');
        let z = self.zip.as_ref()?;
        let mut z = z.borrow_mut();
        read_entry(&mut z, name)
    }

    fn load_fonts(&mut self, root: N<'a>) {
        for f in root.descendants().filter(|n| n.is_element() && ln(*n) == "font-face") {
            if let (Some(name), Some(fam)) = (at(f, "name"), at(f, "font-family")) {
                self.fonts.insert(name.to_string(), fam.to_string());
            }
        }
    }

    fn load_styles(&mut self, root: N<'a>, table: usize) {
        for n in root.descendants().filter(|n| n.is_element()) {
            let parent_name = n.parent().map(|p| ln(p)).unwrap_or("");
            match ln(n) {
                "style" if matches!(parent_name, "styles" | "automatic-styles" | "master-styles") => {
                    if let (Some(fam), Some(name)) = (at(n, "family"), at(n, "name")) {
                        let auto = parent_name == "automatic-styles";
                        self.styles[table].insert((fam.to_string(), name.to_string()), (n, auto));
                        if !auto && table == 0 {
                            self.order.push((fam.to_string(), name.to_string()));
                        }
                    }
                }
                "default-style" if parent_name == "styles" => {
                    if let Some(f) = at(n, "family") {
                        self.defaults.insert(f.to_string(), n);
                    }
                }
                "list-style" if matches!(parent_name, "styles" | "automatic-styles") => {
                    if let Some(name) = at(n, "name") {
                        self.lists[table].insert(name.to_string(), (n, parent_name == "automatic-styles"));
                        if parent_name == "styles" && table == 0 {
                            self.list_order.push(name.to_string());
                        }
                    }
                }
                "date-style" | "time-style" if matches!(parent_name, "styles" | "automatic-styles") => {
                    if let Some(name) = at(n, "name") {
                        self.data_styles.insert(name.to_string(), n);
                    }
                }
                "page-layout" => {
                    if let Some(name) = at(n, "name") {
                        self.layouts.insert(name.to_string(), n);
                    }
                }
                _ => {}
            }
        }
    }

    /// Vorlage nach Familie und Name; der Inhaltsbereich sieht auch die Vorlagen aus styles.xml.
    pub fn lookup(&self, fam: &str, raw: &str) -> Option<(N<'a>, bool)> {
        let k = (fam.to_string(), raw.to_string());
        self.styles[self.scope].get(&k).or_else(|| self.styles[0].get(&k)).copied()
    }

    /// Eigenschaftskette (Wurzel zuerst) der Vorlage und ihrer Eltern für ein Eigenschaftselement.
    pub fn chain(&self, fam: &str, raw: &str, tag: &str) -> Chain<'a> {
        let mut nodes = Vec::new();
        let mut cur = raw.to_string();
        for _ in 0..16 {
            let Some((n, _)) = self.lookup(fam, &cur) else { break };
            if let Some(p) = child(n, tag) {
                nodes.push(p);
            }
            match at(n, "parent-style-name") {
                Some(p) if !p.is_empty() => cur = p.to_string(),
                _ => break,
            }
        }
        nodes.reverse();
        Chain(nodes)
    }

    /// Unser Name für eine Vorlage (Anzeigename, bekannte ODT-Standardnamen auf deutsche abgebildet).
    pub fn map_style(&self, fam: Fam, ofam: &str, raw: &str) -> String {
        let dec = dec_name(raw);
        if let Some(de) = std_to_de(fam, &dec) {
            return de;
        }
        if let Some((n, _)) = self.lookup(ofam, raw) {
            if let Some(d) = at(n, "display-name").filter(|d| !d.is_empty()) {
                return d.to_string();
            }
        }
        dec
    }

    pub fn map_page(&self, raw: &str) -> String {
        let dec = dec_name(raw);
        if let Some(de) = std_to_de(Fam::Page, &dec) {
            return de;
        }
        self.masters_display(raw).unwrap_or(dec)
    }

    fn masters_display(&self, raw: &str) -> Option<String> {
        self.master_nodes.get(raw).and_then(|n| at(*n, "display-name")).filter(|d| !d.is_empty()).map(str::to_string)
    }

    // ------------------------------------------------------------ Aufbau der Vorlagen

    fn build_all(&mut self, styles_root: Option<N<'a>>, content_root: N<'a>) {
        let _ = content_root;
        self.scope = 0;
        if let Some(root) = styles_root {
            self.collect_masters(root);
        }
        // Standard-Tabulatorabstand und Sprache aus den Vorgaben
        if let Some(d) = self.defaults.get("paragraph").copied() {
            if let Some(pp) = child(d, "paragraph-properties") {
                if let Some(t) = at_len(pp, "tab-stop-distance").filter(|t| *t > 1.0) {
                    self.doc.set.tab = t;
                }
            }
        }
        if let Some(tp) = self.defaults.get("paragraph").and_then(|d| child(*d, "text-properties")) {
            if let Some(l) = char_props(tp, &self.fonts).lang.filter(|l| !l.is_empty() && l != "zxx") {
                self.doc.set.lang = l;
            }
        }
        if let Some(root) = styles_root {
            self.build_pages(root);
        }
        self.build_named();
        if let Some(root) = styles_root {
            self.build_outline(root);
            self.build_config(root);
        }
    }

    fn collect_masters(&mut self, root: N<'a>) {
        self.master_nodes.clear();
        for m in root.descendants().filter(|n| n.is_element() && ln(*n) == "master-page") {
            if let Some(name) = at(m, "name") {
                self.master_nodes.insert(name.to_string(), m);
                self.master_order.push(name.to_string());
            }
        }
    }

    fn build_named(&mut self) {
        let order = self.order.clone();
        let builtin_names: HashSet<String> = builtin().para.iter().map(|s| s.name.clone()).collect();
        let builtin_chr: HashSet<String> = builtin().chr.iter().map(|s| s.name.clone()).collect();
        let mut done: HashSet<(String, String)> = HashSet::new();
        for (fam, raw) in order {
            let Some((node, _)) = self.styles[0].get(&(fam.clone(), raw.clone())).copied() else { continue };
            match fam.as_str() {
                "paragraph" => {
                    let name = self.map_style(Fam::Para, "paragraph", &raw);
                    if name.is_empty() || !done.insert(("p".into(), name.clone())) {
                        continue;
                    }
                    let tn = child(node, "text-properties");
                    let mut c = tn.map(|t| char_props(t, &self.fonts)).unwrap_or_default();
                    let mut p = match child(node, "paragraph-properties") {
                        Some(pn) => para_props(pn, tn),
                        None => ParaProps { hyphenate: tn.and_then(|t| at_b(t, "hyphenate")), ..Default::default() },
                    };
                    if name == "Standard" {
                        if let Some(d) = self.defaults.get("paragraph").copied() {
                            let dt = child(d, "text-properties");
                            let mut dc = dt.map(|t| char_props(t, &self.fonts)).unwrap_or_default();
                            dc.apply(&c);
                            c = dc;
                            let mut dp = child(d, "paragraph-properties").map(|pn| para_props(pn, dt)).unwrap_or_default();
                            dp.tabs = None;
                            dp.apply(&p);
                            p = dp;
                        }
                    }
                    if let Some(o) = at_u::<u8>(node, "default-outline-level") {
                        p.outline_level = Some(o.min(10));
                    }
                    if let Some(l) = at(node, "list-style-name") {
                        p.list = Some(if l.is_empty() { String::new() } else { self.list_name(l) });
                    }
                    if let Some(m) = at(node, "master-page-name").filter(|m| !m.is_empty()) {
                        p.page_style = Some(self.map_page(m));
                        if p.break_before.is_none() {
                            p.break_before = Some(Break::Page);
                        }
                    }
                    let parent = match at(node, "parent-style-name").filter(|x| !x.is_empty()) {
                        Some(pr) => self.map_style(Fam::Para, "paragraph", pr),
                        None if name != "Standard" => "Standard".to_string(),
                        None => String::new(),
                    };
                    let next = at(node, "next-style-name").map(|x| self.map_style(Fam::Para, "paragraph", x)).filter(|x| *x != name).unwrap_or_default();
                    let cat = match at(node, "class") {
                        Some("text") => StyleCat::Text,
                        Some("chapter") => StyleCat::Chapter,
                        Some("list") => StyleCat::List,
                        Some("index") => StyleCat::Index,
                        Some("extra") => StyleCat::Special,
                        Some("html") => StyleCat::Html,
                        _ => builtin().para_style(&name).map(|s| s.cat).unwrap_or(StyleCat::Custom),
                    };
                    let user = !builtin_names.contains(&name);
                    let st = ParaStyle { name: name.clone(), parent, next, c, p, cat, user, hidden: false, auto_update: at(node, "auto-update") == Some("true"), conds: at(node, "conds").and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default() };
                    match self.doc.styles.para.iter().position(|s| s.name == name) {
                        Some(i) => self.doc.styles.para[i] = st,
                        None => self.doc.styles.para.push(st),
                    }
                }
                "text" => {
                    let name = self.map_style(Fam::Char, "text", &raw);
                    if name.is_empty() || !done.insert(("c".into(), name.clone())) {
                        continue;
                    }
                    let c = child(node, "text-properties").map(|t| char_props(t, &self.fonts)).unwrap_or_default();
                    let parent = at(node, "parent-style-name").filter(|x| !x.is_empty()).map(|x| self.map_style(Fam::Char, "text", x)).unwrap_or_default();
                    let st = CharStyle { name: name.clone(), parent, c, user: !builtin_chr.contains(&name), hidden: false, auto_update: at(node, "auto-update") == Some("true") };
                    match self.doc.styles.chr.iter().position(|s| s.name == name) {
                        Some(i) => self.doc.styles.chr[i] = st,
                        None => self.doc.styles.chr.push(st),
                    }
                }
                "graphic" => {
                    let name = self.map_style(Fam::Frame, "graphic", &raw);
                    if name.is_empty() || !done.insert(("g".into(), name.clone())) {
                        continue;
                    }
                    let ch = self.chain("graphic", &raw, "graphic-properties");
                    let mut f = Frame::default();
                    f.anchor = Anchor::Para;
                    self.graphic_props(&ch, &mut f);
                    // Größe der Vorlage („Art:Wert;Art:Wert“, Erweiterung)
                    let sm = {
                        let v = at(node, "frame-size").unwrap_or("");
                        let mut it = v.split(';').map(|p| {
                            let (m, x) = p.split_once(':').unwrap_or(("0", "0"));
                            (SizeMode::from_code(m.trim().parse().unwrap_or(0)), x.trim().parse::<f32>().ok().filter(|x| x.is_finite()).unwrap_or(0.0).clamp(0.0, 5000.0))
                        });
                        let (a, b) = (it.next().unwrap_or_default(), it.next().unwrap_or_default());
                        (a.0, a.1, b.0, b.1)
                    };
                    let st = FrameStyle { name: name.clone(), anchor: f.anchor, wrap: f.wrap, halign: f.halign, valign: f.valign, margin: f.margin, borders: f.borders, bg: f.bg, user: builtin().frame_style(&name).is_none(), x: f.x, y: f.y, parent: at(node, "frame-parent").map(|x| self.map_style(Fam::Frame, "graphic", x)).filter(|x| *x != name).unwrap_or_default(), own: at(node, "frame-own").and_then(|v| v.parse::<u16>().ok()).unwrap_or(0).min(FS_ALL), hidden: at(node, "frame-hidden") == Some("true"), fill: fill_from(at(node, "frame-fill")), transparency: (100.0 - f.opacity as f32 / 2.55).round().clamp(0.0, 100.0) as u8, w_mode: sm.0, w: sm.1, h_mode: sm.2, h: sm.3 };
                    match self.doc.styles.frame.iter().position(|s| s.name == name) {
                        Some(i) => self.doc.styles.frame[i] = st,
                        None => self.doc.styles.frame.push(st),
                    }
                }
                _ => {}
            }
        }
        // benannte Listenvorlagen
        for raw in self.list_order.clone() {
            self.list_name(&raw);
        }
    }

    /// Unser Name einer Listenvorlage; wandelt sie beim ersten Zugriff um.
    pub fn list_name(&mut self, raw: &str) -> String {
        let key = (self.scope, raw.to_string());
        if let Some(n) = self.list_names.get(&key) {
            return n.clone();
        }
        let found = self.lists[self.scope].get(raw).copied().map(|x| (x, self.scope)).or_else(|| self.lists[0].get(raw).copied().map(|x| (x, 0)));
        let Some(((node, auto), sc)) = found else {
            let n = dec_name(raw);
            self.list_names.insert(key, n.clone());
            return n;
        };
        let dec = dec_name(raw);
        let mut name = std_to_de(Fam::List, &dec).or_else(|| at(node, "display-name").filter(|d| !d.is_empty()).map(str::to_string)).unwrap_or(dec);
        if let Some((s2, r2)) = self.list_taken.get(&name) {
            if *s2 != sc || r2 != raw {
                name = format!("{name} ({})", self.list_taken.len() + 1);
            }
        }
        self.list_taken.insert(name.clone(), (sc, raw.to_string()));
        self.list_names.insert(key, name.clone());
        let ls = self.convert_list(node, &name, auto);
        match self.doc.styles.list.iter().position(|s| s.name == name) {
            Some(i) => self.doc.styles.list[i] = ls,
            None => self.doc.styles.list.push(ls),
        }
        name
    }

    fn convert_list(&mut self, node: N<'a>, name: &str, auto: bool) -> ListStyle {
        let mut levels: Vec<Option<ListLevel>> = vec![None; 10];
        for c in node.children().filter(|c| c.is_element() && matches!(ln(*c), "list-level-style-bullet" | "list-level-style-number" | "list-level-style-image")) {
            let (lv, mut l, cs) = list_level(c);
            if !cs.is_empty() {
                l.char_style = self.map_style(Fam::Char, "text", &cs);
            }
            levels[lv - 1] = Some(l);
        }
        let mut out: Vec<ListLevel> = Vec::with_capacity(10);
        for (i, l) in levels.into_iter().enumerate() {
            out.push(l.unwrap_or_else(|| {
                let prev = out.last().cloned().unwrap_or_default();
                ListLevel { label_at: prev.label_at + 18.0, text_at: prev.text_at + 18.0, ..prev }
            }));
            let _ = i;
        }
        ListStyle { name: name.to_string(), levels: out, user: !auto && builtin().list_style(name).is_none(), hidden: false }
    }

    /// Kapitelnummerierung (`text:outline-style`).
    fn build_outline(&mut self, root: N<'a>) {
        let Some(o) = root.descendants().find(|n| n.is_element() && ln(*n) == "outline-style") else { return };
        let mut levels: Vec<Option<ListLevel>> = vec![None; 10];
        let mut any = false;
        for c in o.children().filter(|c| c.is_element() && ln(*c) == "outline-level-style") {
            let (lv, mut l, cs) = list_level(c);
            if !cs.is_empty() {
                l.char_style = self.map_style(Fam::Char, "text", &cs);
            }
            any |= !matches!(l.kind, NumKind::None);
            levels[lv - 1] = Some(l);
        }
        if !any {
            return;
        }
        let mut out: Vec<ListLevel> = Vec::new();
        for l in levels {
            out.push(l.unwrap_or_else(|| out.last().cloned().unwrap_or_default()));
        }
        let ls = ListStyle { name: LIST_OUTLINE.to_string(), levels: out, user: false, hidden: false };
        match self.doc.styles.list.iter().position(|s| s.name == LIST_OUTLINE) {
            Some(i) => self.doc.styles.list[i] = ls,
            None => self.doc.styles.list.push(ls),
        }
        self.doc.set.outline_list = LIST_OUTLINE.to_string();
    }

    /// Fuß-/Endnoten- und Zeilennummerierungseinstellungen.
    fn build_config(&mut self, root: N<'a>) {
        for n in root.descendants().filter(|n| n.is_element()) {
            match ln(n) {
                "notes-configuration" => {
                    let end = at(n, "note-class") == Some("endnote");
                    let mut s = if end { self.doc.set.endnotes.clone() } else { self.doc.set.footnotes.clone() };
                    if let Some(f) = at(n, "num-format") {
                        s.num = parse_num_format(f);
                        if matches!(s.num, NumKind::None) {
                            s.num = NumKind::Arabic;
                        }
                    }
                    s.prefix = at(n, "num-prefix").unwrap_or("").to_string();
                    s.suffix = at(n, "num-suffix").unwrap_or("").to_string();
                    if let Some(v) = at_u::<u32>(n, "start-value") {
                        s.start = v + 1;
                    }
                    s.per_page = !end && at(n, "start-numbering-at") == Some("page");
                    s.per_chapter = at(n, "start-numbering-at") == Some("chapter");
                    if !end {
                        s.at_end = at(n, "footnotes-position") == Some("document");
                        if s.at_end {
                            s.per_page = false;
                        }
                    }
                    if let Some(m) = at(n, "master-page-name").filter(|m| !m.is_empty()) {
                        s.page_style = self.map_page(m);
                    }
                    let notice = |tag: &str| n.children().find(|c| c.is_element() && c.tag_name().name() == tag).map(|c| c.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>());
                    let fwd = notice("note-continuation-notice-forward");
                    let back = notice("note-continuation-notice-backward");
                    if fwd.is_some() || back.is_some() {
                        s.cont_on = true;
                        if let Some(t) = fwd.filter(|t| !t.trim().is_empty()) {
                            s.cont_end = t;
                        }
                        if let Some(t) = back.filter(|t| !t.trim().is_empty()) {
                            s.cont_start = t;
                        }
                    }
                    if let Some(x) = at(n, "default-style-name") {
                        s.para_style = self.map_style(Fam::Para, "paragraph", x);
                    }
                    if let Some(x) = at(n, "citation-body-style-name") {
                        s.anchor_style = self.map_style(Fam::Char, "text", x);
                    }
                    if let Some(x) = at(n, "citation-style-name") {
                        s.label_style = self.map_style(Fam::Char, "text", x);
                    }
                    if end {
                        self.doc.set.endnotes = s;
                    } else {
                        self.doc.set.footnotes = s;
                    }
                }
                "linenumbering-configuration" => {
                    self.doc.set.line_numbers = at(n, "number-lines") != Some("false");
                    if let Some(i) = at_u::<u8>(n, "increment") {
                        self.doc.set.line_numbers_every = i.max(1);
                    }
                    let o = &mut self.doc.set.line_num;
                    o.pos = match at(n, "number-position") {
                        Some("right") => LineNumPos::Right,
                        Some("inner") => LineNumPos::Inner,
                        Some("outer") => LineNumPos::Outer,
                        _ => LineNumPos::Left,
                    };
                    if let Some(d) = at_len(n, "offset") {
                        o.dist = d;
                    }
                    if let Some(f) = at(n, "num-format") {
                        o.num = match parse_num_format(f) {
                            NumKind::None | NumKind::Bullet(_) => NumKind::Arabic,
                            k => k,
                        };
                    }
                    o.count_empty = at(n, "count-empty-lines") != Some("false");
                    o.count_frames = at(n, "count-in-text-boxes") == Some("true");
                    o.restart_page = at(n, "restart-on-page") == Some("true");
                    if let Some(sp) = child(n, "linenumbering-separator") {
                        o.sep = sp.text().unwrap_or("").to_string();
                        o.sep_every = at_u::<u8>(sp, "increment").unwrap_or(3);
                    } else {
                        o.sep.clear();
                    }
                    if let Some(x) = at(n, "style-name") {
                        let cs = self.map_style(Fam::Char, "text", x);
                        self.doc.set.line_num.char_style = cs;
                    }
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ Seitenvorlagen

    fn build_pages(&mut self, _root: N<'a>) {
        let names = self.master_order.clone();
        let mut first: Option<String> = None;
        for raw in names {
            let Some(m) = self.master_nodes.get(&raw).copied() else { continue };
            let name = self.map_page(&raw);
            if first.is_none() || name == "Standard" && first.as_deref() != Some("Standard") {
                first = Some(name.clone());
            }
            let next = at(m, "next-style-name").map(|x| self.map_page(x)).filter(|x| *x != name).unwrap_or_default();
            let p = self.page_props(m);
            if name == "Standard" || first.as_deref() == Some(name.as_str()) && self.doc.styles.page_style("Standard").is_none() {
                self.text_w = p.content_w();
            }
            let st = PageStyle { name: name.clone(), next, p, user: builtin().page_style(&name).is_none(), hidden: false };
            match self.doc.styles.page.iter().position(|s| s.name == name) {
                Some(i) => self.doc.styles.page[i] = st,
                None => self.doc.styles.page.push(st),
            }
        }
        if let Some(f) = first {
            self.doc.set.first_page_style = f;
        }
    }

    fn page_props(&mut self, m: N<'a>) -> PageProps {
        let mut p = PageProps::default();
        let lay = at(m, "page-layout-name").and_then(|l| self.layouts.get(l)).copied();
        if let Some(lay) = lay {
            if let Some(pl) = child(lay, "page-layout-properties") {
                if let Some(w) = at_len(pl, "page-width").filter(|w| *w >= 36.0) {
                    p.w = w;
                }
                if let Some(h) = at_len(pl, "page-height").filter(|h| *h >= 36.0) {
                    p.h = h;
                }
                if let Some(mg) = at_len(pl, "margin") {
                    p.ml = mg;
                    p.mr = mg;
                    p.mt = mg;
                    p.mb = mg;
                }
                p.ml = at_len(pl, "margin-left").unwrap_or(p.ml);
                p.mr = at_len(pl, "margin-right").unwrap_or(p.mr);
                p.mt = at_len(pl, "margin-top").unwrap_or(p.mt);
                p.mb = at_len(pl, "margin-bottom").unwrap_or(p.mb);
                p.gutter = at_len(pl, "margin-gutter").unwrap_or(0.0);
                if let Some(t) = at(pl, "paper-tray-name") {
                    p.tray = t.to_string();
                }
                if at(pl, "gutter-pos") == Some("top") {
                    p.gutter_pos = GutterPos::Top;
                }
                p.layout = match at(pl, "page-usage") {
                    Some("mirrored") => PageLayout::Mirrored,
                    Some("left") => PageLayout::OnlyLeft,
                    Some("right") => PageLayout::OnlyRight,
                    _ => PageLayout::Both,
                };
                if let Some(f) = at(pl, "num-format") {
                    p.num = parse_num_format(f);
                    if matches!(p.num, NumKind::None) {
                        p.num = NumKind::Arabic;
                    }
                }
                p.bg = at(pl, "background-color").and_then(color).unwrap_or(0);
                p.fill = fill_from(at(pl, "ow-fill"));
                p.borders = borders(&pl).unwrap_or_default();
                if let Some(c) = child(pl, "columns") {
                    p.cols = columns(c);
                }
                if let Some(fs) = child(pl, "footnote-sep") {
                    let w = at_len(fs, "width").unwrap_or(0.5);
                    let vis = at(fs, "line-style") != Some("none") && w > 0.0;
                    p.footnote.sep = if vis { Border { w, style: BorderStyle::Solid, color: at(fs, "color").and_then(color).unwrap_or(0xFF000000) } } else { Border::NONE };
                    if let Some(r) = at(fs, "rel-width").and_then(pct) {
                        p.footnote.sep_len = r;
                    }
                    p.footnote.sep_align = match at(fs, "adjustment") {
                        Some("center") => Align::Center,
                        Some("right") => Align::Right,
                        _ => Align::Left,
                    };
                    p.footnote.gap = at_len(fs, "distance-before-sep").unwrap_or(p.footnote.gap);
                    p.footnote.sep_gap = at_len(fs, "distance-after-sep").unwrap_or(p.footnote.sep_gap);
                }
                if let Some(h) = at_len(pl, "footnote-max-height") {
                    p.footnote.max_h = h;
                }
                match at(pl, "writing-mode") {
                    Some("rl-tb" | "rl") => p.dir = TextDir::Rtl,
                    Some("tb-rl" | "tb-lr" | "tb") => p.dir = TextDir::Ttb,
                    _ => {}
                }
                if let Some(r) = at(pl, "register-truth-ref-style-name") {
                    p.register = true;
                    p.register_style = self.map_style(Fam::Para, "paragraph", r);
                }
                if let Some(m) = at(pl, "layout-grid-mode") {
                    p.grid.mode = match m {
                        "line" => GridMode::Lines,
                        "both" => GridMode::Chars,
                        _ => GridMode::None,
                    };
                    if let Some(l) = at_u::<u16>(pl, "layout-grid-lines").filter(|l| *l > 0) {
                        p.grid.lines = l.min(500);
                    }
                    if let Some(bw) = at_len(pl, "layout-grid-base-width").filter(|v| *v > 0.5) {
                        p.grid.chars = ((p.content_w() / bw).round() as u16).clamp(1, 500);
                    }
                    if let Some(v) = at_b(pl, "layout-grid-display") {
                        p.grid.show = v;
                    }
                    if let Some(v) = at_b(pl, "layout-grid-print") {
                        p.grid.print = v;
                    }
                    if let Some(c) = at(pl, "layout-grid-color").and_then(color) {
                        p.grid.color = c;
                    }
                }
            }
        }
        p.header = self.header_footer(m, lay, true);
        p.footer = self.header_footer(m, lay, false);
        p
    }

    fn header_footer(&mut self, m: N<'a>, lay: Option<N<'a>>, header: bool) -> HeaderFooter {
        let tag = if header { "header" } else { "footer" };
        let main = child(m, tag);
        let left = child(m, &format!("{tag}-left")).filter(|n| at(*n, "display") != Some("false"));
        let first = child(m, &format!("{tag}-first")).filter(|n| at(*n, "display") != Some("false"));
        let mut h = HeaderFooter::default();
        h.on = main.is_some_and(|n| at(n, "display") != Some("false")) || left.is_some() || first.is_some();
        if !h.on {
            return h;
        }
        h.same_lr = left.is_none();
        h.same_first = first.is_none();
        let sty = if header { "Kopfzeile" } else { "Fußzeile" };
        if let Some(n) = main {
            h.story = self.story_from(n, sty);
        } else {
            h.story = self.story_from(m, sty);
        }
        if let Some(n) = left {
            h.story_left = self.story_from(n, sty);
        }
        if let Some(n) = first {
            h.story_first = self.story_from(n, sty);
        }
        let props = lay.and_then(|l| child(l, if header { "header-style" } else { "footer-style" })).and_then(|s| child(s, "header-footer-properties"));
        if let Some(pp) = props {
            if let Some(v) = at_len(pp, "min-height") {
                h.height = v;
                h.auto_height = true;
            } else if let Some(v) = at_len(pp, "height") {
                h.height = v;
                h.auto_height = false;
            }
            if let Some(v) = at_len(pp, if header { "margin-bottom" } else { "margin-top" }) {
                h.spacing = v;
            }
            h.margin_l = at_len(pp, "margin-left").unwrap_or(0.0);
            h.margin_r = at_len(pp, "margin-right").unwrap_or(0.0);
            h.bg = at(pp, "background-color").and_then(color).unwrap_or(0);
            h.fill = fill_from(at(pp, "ow-fill"));
            h.borders = borders(&pp).unwrap_or_default();
        }
        h
    }

    // ------------------------------------------------------------ Metadaten und Einstellungen

    fn read_meta(&mut self, root: N<'a>) {
        let Some(m) = root.descendants().find(|n| n.is_element() && ln(*n) == "meta" && n.parent().is_some_and(|p| ln(p) == "document-meta" || ln(p) == "document")) else { return };
        let txt = |n: N| n.text().unwrap_or("").trim().to_string();
        let mut kw: Vec<String> = Vec::new();
        let mut creator = String::new();
        for c in m.children().filter(|c| c.is_element()) {
            match ln(c) {
                "title" => self.doc.meta.title = txt(c),
                "subject" => self.doc.meta.subject = txt(c),
                "description" => self.doc.meta.description = txt(c),
                "keyword" => kw.push(txt(c)),
                "initial-creator" => self.doc.meta.author = txt(c),
                "creator" => creator = txt(c),
                "creation-date" => self.doc.meta.created = iso_in(&txt(c)),
                "date" => self.doc.meta.modified = iso_in(&txt(c)),
                "language" => {
                    let l = txt(c);
                    if !l.is_empty() && self.defaults.get("paragraph").is_none() {
                        self.doc.set.lang = l;
                    }
                }
                "user-defined" => {
                    if let Some(name) = at(c, "name") {
                        self.doc.meta.custom.push((name.to_string(), txt(c)));
                    }
                }
                _ => {}
            }
        }
        if self.doc.meta.author.is_empty() {
            self.doc.meta.author = creator;
        }
        self.doc.meta.keywords = kw.join(", ");
    }

    fn read_settings(&mut self, root: N<'a>) {
        for c in root.descendants().filter(|n| n.is_element() && ln(*n) == "config-item") {
            match at(c, "name") {
                Some("RecordChanges") => self.doc.set.track = c.text().map(str::trim) == Some("true"),
                Some("OwnDrawExtra") => {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(c.text().unwrap_or("")) {
                        self.extra = Some(v);
                    }
                }
                _ => {}
            }
        }
    }

    /// Vorarbeiten für den Text: Kommentarbereiche und nachverfolgte Änderungen.
    fn scan(&mut self, root: N<'a>) {
        for n in root.descendants().filter(|n| n.is_element()) {
            match ln(n) {
                "annotation-end" => {
                    if let Some(name) = at(n, "name") {
                        self.ann_ends.insert(name.to_string());
                    }
                }
                "tracked-changes" => {
                    self.doc.set.track = at(n, "track-changes") != Some("false");
                    for r in n.children().filter(|c| c.is_element() && ln(*c) == "changed-region") {
                        let Some(id) = at(r, "id") else { continue };
                        let Some(k) = r.children().find(|c| c.is_element() && matches!(ln(*c), "insertion" | "deletion" | "format-change")) else { continue };
                        let kind = match ln(k) {
                            "insertion" => RegKind::Ins,
                            "deletion" => RegKind::Del,
                            _ => RegKind::Fmt,
                        };
                        let info = child(k, "change-info");
                        let get = |t: &str| info.and_then(|i| child(i, t)).and_then(|x| x.text()).unwrap_or("").trim().to_string();
                        let rev = self.doc.id();
                        let time = iso_in(&get("date"));
                        let comment = info.map(|i| i.children().filter(|c| c.is_element() && ln(*c) == "p").map(|p| p.text().unwrap_or("").to_string()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                        self.doc.revs.push(Rev { id: rev, author: get("creator"), time, comment });
                        self.regions.insert(id.to_string(), Region { kind, rev, node: k });
                    }
                }
                _ => {}
            }
        }
    }

    /// Letzte Arbeiten: Verweise, Vorlagen, erste Seitenvorlage, Zusatzdaten.
    fn finish(mut self) -> (Doc, Images) {
        // Rahmenverkettung über die Namen auflösen
        for (id, next) in std::mem::take(&mut self.chains) {
            let target = self.doc.frames.iter().find(|(k, f)| **k != id && f.name == next && matches!(f.kind, FrameKind::Text { .. })).map(|(k, _)| *k);
            if let Some(t) = target {
                if crate::ownwrite::frames::can_chain(&self.doc, id, t).is_ok() {
                    if let Some(f) = self.doc.frames.get_mut(&id) {
                        f.next = t;
                    }
                }
            }
        }
        // Benutzerfelder
        for (name, value) in std::mem::take(&mut self.user_fields) {
            if !self.doc.user_fields.iter().any(|u| u.name == name) {
                let num = crate::ownwrite::cond::parse_num(&value).is_some();
                self.doc.user_fields.push(UserField { name, value, num, fmt: String::new() });
            }
        }
        // Seitenvorlagenwechsel: erster Absatz bestimmt die erste Seite, sonst Umbruch ergänzen
        let mut first_done = false;
        let ids: Vec<u32> = self.doc.stories.keys().copied().collect();
        for sid in ids {
            let Some(st) = self.doc.stories.get_mut(&sid) else { continue };
            for b in 0..st.blocks.len() {
                let is_first = sid == BODY && b == 0 && !first_done;
                if is_first {
                    first_done = true;
                }
                let mut fp: Option<String> = None;
                if let Some(p) = st.para_mut(b) {
                    if let Some(ps) = p.p.page_style.clone() {
                        if is_first {
                            fp = Some(ps);
                            p.p.page_style = None;
                            p.p.break_before = None;
                        } else if p.p.break_before.is_none() {
                            p.p.break_before = Some(Break::Page);
                        }
                    }
                } else if let Some(t) = st.table_mut(b) {
                    if !t.p.page_style.is_empty() {
                        if is_first {
                            fp = Some(std::mem::take(&mut t.p.page_style));
                            t.p.break_before = Break::None;
                        } else if t.p.break_before == Break::None {
                            t.p.break_before = Break::Page;
                        }
                    }
                }
                if let Some(f) = fp {
                    self.doc.set.first_page_style = f;
                }
            }
        }
        // Verweise auf unbekannte Vorlagen bereinigen
        let st = self.doc.styles.clone();
        for s in self.doc.stories.values_mut() {
            for b in 0..s.blocks.len() {
                if let Some(p) = s.para_mut(b) {
                    if st.para_style(&p.style).is_none() {
                        p.style = "Standard".into();
                    }
                    if p.p.list.as_ref().is_some_and(|l| !l.is_empty() && st.list_style(l).is_none()) {
                        p.p.list = Some(LIST_BULLET.to_string());
                    }
                    for r in &mut p.runs {
                        if !r.a.cs.is_empty() && st.char_style(&r.a.cs).is_none() {
                            r.a.cs.clear();
                        }
                    }
                    p.normalize();
                }
            }
        }
        if self.doc.styles.page_style(&self.doc.set.first_page_style).is_none() {
            self.doc.set.first_page_style = "Standard".into();
        }
        if let Some(x) = self.extra.take() {
            self.apply_extra(&x);
        }
        self.doc.repair();
        (self.doc, self.imgs)
    }

    fn apply_extra(&mut self, x: &serde_json::Value) {
        if let Some(v) = x.get("table_styles").and_then(|v| serde_json::from_value::<Vec<TableStyle>>(v.clone()).ok()) {
            for t in v {
                match self.doc.styles.table.iter().position(|s| s.name == t.name) {
                    Some(i) => self.doc.styles.table[i] = t,
                    None => self.doc.styles.table.push(t),
                }
            }
        }
        if let Some(v) = x.get("watermark").and_then(|v| serde_json::from_value::<Watermark>(v.clone()).ok()) {
            self.doc.set.watermark = v;
        }
        if let Some(v) = x.get("merge").and_then(|v| serde_json::from_value::<MergeData>(v.clone()).ok()) {
            self.doc.merge = Some(v);
        }
        if let Some(v) = x.get("protect").and_then(|v| v.as_str()) {
            self.doc.set.protect = v.to_string();
        }
        if let Some(v) = x.get("protect_mode").and_then(|v| v.as_u64()) {
            self.doc.set.protect_mode = v.min(3) as u8;
        }
        if x.get("num_recognize").and_then(|v| v.as_bool()) == Some(true) {
            self.doc.set.num_recognize = true;
        }
        if let Some(v) = x.get("form").and_then(|v| serde_json::from_value::<FormSettings>(v.clone()).ok()) {
            self.doc.set.form = v;
        }
        if let Some(v) = x.get("bookmark_props").and_then(|v| serde_json::from_value::<std::collections::BTreeMap<String, BookmarkProps>>(v.clone()).ok()) {
            self.doc.bookmark_props = v;
        }
    }
}
