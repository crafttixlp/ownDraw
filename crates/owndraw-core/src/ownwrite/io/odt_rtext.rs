//! ODT lesen, Teil 2: Text – Absätze, Spannen, Felder, Listen, Tabellen, Bereiche, Verzeichnisse, Rahmen, Noten, Kommentare.

use super::read::*;
use super::rprops::*;
use super::util::*;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::*;
use std::sync::Arc;

/// Absatzaufbau: Runs, Leerzeichen-Zustand (ODF fasst Leerraum zusammen).
pub(super) struct Pb {
    pub runs: Vec<Run>,
    pub last_space: bool,
    pub ref_names: Vec<String>,
}

impl Pb {
    fn new() -> Pb {
        Pb { runs: Vec::new(), last_space: true, ref_names: Vec::new() }
    }
    fn push(&mut self, t: &str, a: &Attr) {
        if t.is_empty() {
            return;
        }
        if let Some(l) = self.runs.last_mut() {
            if l.a.inl.is_none() && l.a == *a {
                l.t.push_str(t);
                return;
            }
        }
        self.runs.push(Run { t: t.to_string(), a: a.clone() });
    }
    /// Text mit ODF-Leerraumregel (Folgen von Leerzeichen/Tabulator/Umbruch = ein Leerzeichen, am Anfang keines).
    fn text(&mut self, s: &str, a: &Attr) {
        let mut o = String::with_capacity(s.len());
        for ch in s.chars() {
            if matches!(ch, ' ' | '\t' | '\n' | '\r') {
                if !self.last_space {
                    o.push(' ');
                    self.last_space = true;
                }
            } else if ch != OBJ && ch != LINE_BREAK {
                o.push(ch);
                self.last_space = false;
            }
        }
        self.push(&o, a);
    }
    fn raw(&mut self, s: &str, a: &Attr, space_after: bool) {
        self.push(s, a);
        self.last_space = space_after;
    }
    fn inline(&mut self, i: Inline, a: &Attr) {
        let mut a = a.clone();
        a.inl = None;
        self.runs.push(Run::inline(i, a));
        self.last_space = false;
    }
}

fn anchor_of(s: &str) -> Anchor {
    match s {
        "as-char" => Anchor::AsChar,
        "char" => Anchor::Char,
        "page" => Anchor::Page,
        "frame" => Anchor::Frame,
        _ => Anchor::Para,
    }
}

fn rel_of(s: &str) -> RelTo {
    match s {
        "page" => RelTo::Page,
        "page-content" | "page-start-margin" | "page-end-margin" => RelTo::PageText,
        "char" | "line" | "baseline" | "text" => RelTo::Char,
        _ => RelTo::Para,
    }
}

/// `draw:transform` → (Drehwinkel in Bogenmaß gegen den Uhrzeigersinn, Verschiebung).
fn parse_transform(t: &str) -> (f32, Option<(f32, f32)>) {
    let mut rot = 0.0;
    let mut tr = None;
    for part in t.split(')') {
        let Some((name, args)) = part.split_once('(') else { continue };
        let nums: Vec<f32> = args.split(|c: char| c == ' ' || c == ',').filter(|x| !x.is_empty()).filter_map(len_pt).collect();
        match name.trim() {
            "rotate" => {
                if let Some(v) = args.trim().parse::<f32>().ok() {
                    rot = v;
                }
            }
            "translate" if nums.len() >= 2 => tr = Some((nums[0], nums[1])),
            _ => {}
        }
    }
    (rot, tr)
}

fn b64_dec(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        } as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn sniff_ext(b: &[u8], href: &str) -> &'static str {
    if b.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if b.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if b.starts_with(b"GIF8") {
        "gif"
    } else if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        "webp"
    } else if b.starts_with(b"BM") {
        "bmp"
    } else if b.starts_with(b"<svg") || b.starts_with(b"<?xml") {
        "svg"
    } else {
        match href.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
            Some("jpeg") | Some("jpg") => "jpg",
            Some("gif") => "gif",
            Some("svg") => "svg",
            Some("emf") => "emf",
            Some("wmf") => "wmf",
            _ => "png",
        }
    }
}

/// Formel in unserer Schreibweise: ODF-Formeln (`of:=SUM([.A1:.B2])`, `ooow:sum <A1:B2>`) → „=…“.
pub(super) fn formula_in(s: &str) -> String {
    let s = s.trim();
    if let Some(r) = s.strip_prefix("ooow:") {
        let r = r.trim();
        return if r.starts_with('=') { r.to_string() } else { format!("={r}") };
    }
    let r = s.strip_prefix("of:").or_else(|| s.strip_prefix("oooc:")).unwrap_or(s);
    let r = r.replace("[.", "<").replace(":.", ":").replace(']', ">");
    if r.starts_with('=') {
        r
    } else {
        format!("={r}")
    }
}

impl<'a> Rd<'a> {
    // ------------------------------------------------------------ Rahmenbedingungen

    /// Text des Dokuments (`office:text`) lesen.
    pub fn body(&mut self, root: N<'a>) {
        let Some(t) = root.descendants().find(|n| n.is_element() && ln(*n) == "text" && n.parent().is_some_and(|p| ln(p) == "body")) else { return };
        let mut blocks = Vec::new();
        self.blocks(t, &mut blocks);
        if blocks.is_empty() {
            blocks.push(Block::para(Para::default()));
        }
        let mut st = Story { blocks };
        st.fix();
        self.doc.stories.insert(BODY, st);
    }

    /// Neue Story aus den Blöcken unter `n`.
    pub fn story_from(&mut self, n: N<'a>, default_style: &str) -> u32 {
        let id = self.doc.id();
        let mut blocks = Vec::new();
        self.blocks(n, &mut blocks);
        if blocks.is_empty() {
            blocks.push(Block::para(Para::new(default_style)));
        }
        let mut st = Story { blocks };
        st.fix();
        self.doc.stories.insert(id, st);
        id
    }

    fn plain(&self, n: N<'a>) -> String {
        let mut s = String::new();
        fn rec(n: roxmltree::Node, s: &mut String, d: usize) {
            if d > 40 {
                return;
            }
            for c in n.children() {
                if c.is_text() {
                    s.push_str(c.text().unwrap_or(""));
                } else if c.is_element() {
                    match c.tag_name().name() {
                        "s" => s.push_str(&" ".repeat(c.attribute((c.tag_name().namespace().unwrap_or(""), "c")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(1000))),
                        "tab" => s.push('\t'),
                        "line-break" => s.push('\n'),
                        "annotation" | "note" | "tracked-changes" => {}
                        _ => rec(c, s, d + 1),
                    }
                }
            }
        }
        rec(n, &mut s, 0);
        s
    }

    // ------------------------------------------------------------ Blöcke

    pub fn blocks(&mut self, n: N<'a>, out: &mut Vec<Block>) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        for c in n.children().filter(|c| c.is_element()) {
            self.block(c, out);
        }
        self.depth -= 1;
    }

    fn block(&mut self, c: N<'a>, out: &mut Vec<Block>) {
        let name = ln(c);
        match name {
            "p" | "h" => {
                let p = self.para(c);
                out.push(Block::para(p));
            }
            "list" => self.list(c, 0, "", true, out),
            "numbered-paragraph" => {
                for x in c.children().filter(|x| x.is_element() && matches!(ln(*x), "p" | "h")) {
                    let mut p = self.para(x);
                    p.p.list = Some(at(c, "style-name").map(|l| self.list_name(l)).unwrap_or_else(|| LIST_NUMBER.into()));
                    p.level = at_u::<u8>(c, "level").unwrap_or(1).clamp(1, 10) - 1;
                    out.push(Block::para(p));
                }
            }
            "table" => self.table(c, out),
            "section" => self.section(c, out),
            "table-of-content" | "alphabetical-index" | "illustration-index" | "table-index" | "user-index" | "object-index" | "bibliography" => self.index(c, out),
            "frame" | "custom-shape" | "rect" | "ellipse" | "circle" | "line" | "connector" | "polygon" | "polyline" | "path" => {
                // Seitenverankert direkt im Text: kein Anker im Absatz nötig
                self.frame(c, true);
            }
            "tracked-changes" | "sequence-decls" | "variable-decls" | "user-field-decls" | "dde-connection-decls" | "alphabetical-index-auto-mark-file" | "forms" | "soft-page-break" | "text-input" | "change" | "change-start" | "change-end" | "annotation" | "annotation-end" => {}
            "user-field-decl" => {}
            n if n.ends_with("-source") => {}
            _ => self.blocks(c, out),
        }
    }

    fn set_sec(blocks: &mut [Block], id: u32) {
        for b in blocks {
            match b {
                Block::Para(p) if p.sec == 0 => Arc::make_mut(p).sec = id,
                Block::Table(t) if t.sec == 0 => Arc::make_mut(t).sec = id,
                _ => {}
            }
        }
    }

    fn section(&mut self, n: N<'a>, out: &mut Vec<Block>) {
        let mut s = Section { name: at(n, "name").unwrap_or("").to_string(), hidden: at(n, "display") == Some("none"), protect: at(n, "protected") == Some("true"), ..Default::default() };
        if at(n, "display") == Some("condition") {
            s.cond = cond_in(at(n, "condition").unwrap_or(""));
        }
        s.password = at(n, "protection-key").unwrap_or("").to_string();
        if let Some(src) = child(n, "section-source") {
            s.link = at(src, "href").unwrap_or("").to_string();
        }
        if let Some(sn) = at(n, "style-name") {
            let ch = self.chain("section", sn, "section-properties");
            s.bg = ch.g("background-color").and_then(color).unwrap_or(0);
            s.fill = fill_from(ch.g("ow-fill"));
            s.indent_l = ch.gl("margin-left").unwrap_or(0.0);
            s.indent_r = ch.gl("margin-right").unwrap_or(0.0);
            if let Some(c) = ch.child("columns") {
                s.cols = columns(c);
            }
            if ch.g("editable") == Some("false") && at(n, "protected").is_none() {
                s.protect = true;
            }
            s.dir = match ch.g("writing-mode") {
                Some("rl-tb" | "rl") => TextDir::Rtl,
                Some("lr-tb" | "lr") => TextDir::Ltr,
                Some("tb-rl" | "tb-lr" | "tb") => TextDir::Ttb,
                _ => TextDir::Inherit,
            };
        }
        let id = self.doc.id();
        self.doc.sections.insert(id, s);
        let start = out.len();
        self.blocks(n, out);
        if out.len() == start {
            out.push(Block::para(Para::default()));
        }
        Self::set_sec(&mut out[start..], id);
    }

    fn index(&mut self, n: N<'a>, out: &mut Vec<Block>) {
        let (kind, src_tag) = match ln(n) {
            "table-of-content" => (IndexKind::Toc, "table-of-content-source"),
            "alphabetical-index" => (IndexKind::Alphabetical, "alphabetical-index-source"),
            "illustration-index" => (IndexKind::Figures, "illustration-index-source"),
            "table-index" => (IndexKind::Tables, "table-index-source"),
            "user-index" => (IndexKind::User, "user-index-source"),
            "object-index" => (IndexKind::Objects, "object-index-source"),
            _ => (IndexKind::Bibliography, "bibliography-source"),
        };
        let mut def = IndexDef { kind, ..Default::default() };
        let src = child(n, src_tag);
        if let Some(s) = src {
            if let Some(t) = child(s, "index-title-template") {
                def.title = self.plain(t).trim().to_string();
            }
            if let Some(l) = at_u::<u8>(s, "outline-level") {
                def.levels = l.clamp(1, 10);
            }
            def.from_outline = at(s, "use-outline-level").map(|v| v != "false").unwrap_or(true);
            def.from_marks = at(s, "use-index-marks").map(|v| v != "false").unwrap_or(true);
            def.cat = at(s, "caption-sequence-name").unwrap_or("").to_string();
            def.name = at(s, "index-name").unwrap_or("").to_string();
            for iss in s.children().filter(|c| c.is_element() && ln(*c) == "index-source-styles") {
                let lvl = at_u::<u8>(iss, "outline-level").unwrap_or(1);
                for st in iss.children().filter(|c| c.is_element() && ln(*c) == "index-source-style") {
                    if let Some(sn) = at(st, "style-name") {
                        def.from_styles.push((self.map_style(Fam::Para, "paragraph", sn), lvl));
                    }
                }
            }
            if let Some(tpl) = s.children().find(|c| c.is_element() && ln(*c).ends_with("-entry-template")) {
                def.page_numbers = tpl.children().any(|c| c.is_element() && ln(c) == "index-entry-page-number");
                def.links = tpl.children().any(|c| c.is_element() && ln(c) == "index-entry-link-start");
                if let Some(ts) = tpl.children().find(|c| c.is_element() && ln(*c) == "index-entry-tab-stop") {
                    def.leader = at(ts, "leader-char").and_then(|c| c.chars().next()).unwrap_or(' ');
                }
            }
            // Eintragsaufbau je Ebene; nur übernehmen, wenn er vom Standard abweicht
            for tpl in s.children().filter(|c| c.is_element() && ln(*c).ends_with("-entry-template")) {
                use crate::ownwrite::index::{default_structure, structure_text, Token};
                let lvl = at_u::<usize>(tpl, "outline-level").unwrap_or(1).clamp(1, 10);
                // eigene Absatzvorlage der Ebene (nicht die Standardvorlagen „… Verzeichnis N“)
                if let Some(sn) = at(tpl, "style-name") {
                    let name = self.map_style(Fam::Para, "paragraph", sn);
                    let std = name.rsplit_once(' ').is_some_and(|(a, n)| a.to_lowercase().ends_with("verzeichnis") && n.parse::<u8>().is_ok());
                    if !std && !name.is_empty() {
                        while def.level_styles.len() < lvl {
                            def.level_styles.push(String::new());
                        }
                        def.level_styles[lvl - 1] = name;
                    }
                }
                let toks: Vec<Token> = tpl
                    .children()
                    .filter(|c| c.is_element())
                    .filter_map(|c| match ln(c) {
                        "index-entry-link-start" => Some(Token::LinkStart),
                        "index-entry-link-end" => Some(Token::LinkEnd),
                        "index-entry-chapter" => Some(Token::Chapter),
                        "index-entry-text" => Some(Token::Entry),
                        "index-entry-page-number" => Some(Token::Page),
                        "index-entry-tab-stop" => Some(Token::Tab(at(c, "leader-char").and_then(|x| x.chars().next()).filter(|x| *x != ' '))),
                        "index-entry-span" => Some(Token::Text(c.text().unwrap_or("").to_string())),
                        _ => None,
                    })
                    .collect();
                if !toks.is_empty() && toks != default_structure(&def) {
                    while def.structure.len() < lvl {
                        def.structure.push(String::new());
                    }
                    def.structure[lvl - 1] = structure_text(&toks);
                }
            }
            def.case_sensitive = at(s, "ignore-case") == Some("false");
            if let Some(o) = at(s, "index-opts") {
                let b: Vec<u8> = o.bytes().map(|c| c.wrapping_sub(b'0')).collect();
                if b.len() == 4 {
                    def.no_merge = b[0] == 1;
                    def.pages_ff = b[1] == 1;
                    def.key_case = b[2].min(2);
                    def.keys_as_entries = b[3] == 1;
                }
            }
            if kind == IndexKind::Objects {
                def.objects = [at(s, "use-math-objects") == Some("true"), at(s, "use-chart-objects") == Some("true"), at(s, "use-draw-objects") == Some("true")];
            }
        }
        if def.name.is_empty() {
            def.name = at(n, "index-name").unwrap_or("").to_string();
        }
        def.protect = at(n, "protected") != Some("false");
        let mut sec = Section { name: at(n, "name").unwrap_or("").to_string(), ..Default::default() };
        if let Some(sn) = at(n, "style-name") {
            let ch = self.chain("section", sn, "section-properties");
            sec.bg = ch.g("background-color").and_then(color).unwrap_or(0);
            sec.fill = fill_from(ch.g("ow-fill"));
            if let Some(c) = ch.child("columns") {
                sec.cols = columns(c);
            }
        }
        let body = child(n, "index-body");
        let start = out.len();
        if let Some(b) = body {
            if def.title.is_empty() || def.title == "Inhaltsverzeichnis" {
                if let Some(t) = child(b, "index-title") {
                    let tt = self.plain(t).trim().to_string();
                    if !tt.is_empty() {
                        def.title = tt;
                    }
                }
            }
            self.blocks(b, out);
        }
        if out.len() == start {
            out.push(Block::para(Para::new("Verzeichnis")));
        }
        sec.index = Some(def);
        let id = self.doc.id();
        self.doc.sections.insert(id, sec);
        Self::set_sec(&mut out[start..], id);
    }

    // ------------------------------------------------------------ Listen

    fn list(&mut self, n: N<'a>, depth: usize, inherited: &str, top: bool, out: &mut Vec<Block>) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        let lname = match at(n, "style-name") {
            Some(r) if !r.is_empty() => self.list_name(r),
            _ => inherited.to_string(),
        };
        let cont = at(n, "continue-numbering") == Some("true") || at(n, "continue-list").is_some();
        let mut first_item = true;
        for item in n.children().filter(|c| c.is_element() && matches!(ln(*c), "list-item" | "list-header")) {
            let header = ln(item) == "list-header";
            let start_val = at_u::<u32>(item, "start-value");
            let mut first_para = true;
            for c in item.children().filter(|c| c.is_element()) {
                match ln(c) {
                    "p" | "h" => {
                        let mut p = self.para(c);
                        let eff = if !lname.is_empty() {
                            lname.clone()
                        } else {
                            let r = self.doc.styles.para_fmt(&p).list;
                            if r.is_empty() { LIST_BULLET.to_string() } else { r }
                        };
                        p.p.list = Some(eff.clone());
                        p.level = depth.min(9) as u8;
                        if header || !first_para {
                            p.no_num = true;
                        }
                        if first_para && !header {
                            if let Some(v) = start_val {
                                p.restart = v;
                            } else if top && first_item && !cont && self.list_seen.contains(&eff) {
                                p.restart = self.doc.styles.list_style(&eff).map(|l| l.level(0).start).unwrap_or(1).max(1);
                            }
                        }
                        first_para = false;
                        out.push(Block::para(p));
                    }
                    "list" => self.list(c, depth + 1, &lname, false, out),
                    _ => self.block(c, out),
                }
            }
            first_item = false;
        }
        if top && !lname.is_empty() {
            self.list_seen.insert(lname);
        }
        self.depth -= 1;
    }

    // ------------------------------------------------------------ Absätze

    /// Absatzvorlage und direkte Formatierung (aus automatischen Vorlagen) und Zeichenformat für den ganzen Absatz.
    fn para_ctx(&mut self, name: Option<&str>) -> (String, ParaProps, CharProps) {
        let Some(raw) = name.filter(|s| !s.is_empty()) else { return ("Standard".into(), ParaProps::default(), CharProps::default()) };
        let Some((node, auto)) = self.lookup("paragraph", raw) else { return (self.map_style(Fam::Para, "paragraph", raw), ParaProps::default(), CharProps::default()) };
        if !auto {
            return (self.map_style(Fam::Para, "paragraph", raw), ParaProps::default(), CharProps::default());
        }
        let mut nodes = vec![node];
        let mut named = String::new();
        let mut cur = node;
        for _ in 0..16 {
            match at(cur, "parent-style-name").filter(|p| !p.is_empty()) {
                Some(p) => match self.lookup("paragraph", p) {
                    Some((pn, true)) => {
                        nodes.push(pn);
                        cur = pn;
                    }
                    _ => {
                        named = p.to_string();
                        break;
                    }
                },
                None => break,
            }
        }
        nodes.reverse();
        let mut pp = ParaProps::default();
        let mut cp = CharProps::default();
        for nd in nodes {
            let tn = child(nd, "text-properties");
            if let Some(pn) = child(nd, "paragraph-properties") {
                pp.apply(&para_props(pn, tn));
            } else if let Some(h) = tn.and_then(|t| at_b(t, "hyphenate")) {
                pp.hyphenate = Some(h);
            }
            if let Some(t) = tn {
                cp.apply(&char_props(t, &self.fonts));
            }
            if let Some(m) = at(nd, "master-page-name").filter(|m| !m.is_empty()) {
                pp.page_style = Some(self.map_page(m));
            }
            if let Some(l) = at(nd, "list-style-name") {
                pp.list = Some(if l.is_empty() { String::new() } else { self.list_name(l) });
            }
            if let Some(o) = at_u::<u8>(nd, "default-outline-level") {
                pp.outline_level = Some(o.min(10));
            }
        }
        let style = if named.is_empty() { "Standard".to_string() } else { self.map_style(Fam::Para, "paragraph", &named) };
        (style, pp, cp)
    }

    fn span_attr(&mut self, a: &Attr, name: Option<&str>) -> Attr {
        let mut b = a.clone();
        let Some(raw) = name.filter(|s| !s.is_empty()) else { return b };
        match self.lookup("text", raw) {
            None => b.cs = self.map_style(Fam::Char, "text", raw),
            Some((_, false)) => b.cs = self.map_style(Fam::Char, "text", raw),
            Some((node, true)) => {
                let mut nodes = vec![node];
                let mut cur = node;
                for _ in 0..16 {
                    match at(cur, "parent-style-name").filter(|p| !p.is_empty()) {
                        Some(p) => match self.lookup("text", p) {
                            Some((pn, true)) => {
                                nodes.push(pn);
                                cur = pn;
                            }
                            _ => {
                                b.cs = self.map_style(Fam::Char, "text", p);
                                break;
                            }
                        },
                        None => break,
                    }
                }
                nodes.reverse();
                for nd in nodes {
                    if let Some(t) = child(nd, "text-properties") {
                        b.p.apply(&char_props(t, &self.fonts));
                    }
                }
            }
        }
        b
    }

    /// Attribute mit Kommentar-/Änderungszustand.
    fn mk(&self, a: &Attr) -> Attr {
        let mut b = a.clone();
        if let Some((_, id)) = self.cmt_open.last() {
            b.cmt = *id;
        }
        if self.ins_cur != 0 && b.ins == 0 {
            b.ins = self.ins_cur;
        }
        if self.fmt_cur != 0 && b.fmt == 0 {
            b.fmt = self.fmt_cur;
        }
        b
    }

    pub fn para(&mut self, n: N<'a>) -> Para {
        let heading = ln(n) == "h";
        let (style, mut pp, base) = self.para_ctx(at(n, "style-name"));
        let mut para = Para { style, ..Para::default() };
        if heading {
            if let Some(l) = at_u::<u8>(n, "outline-level").map(|l| l.clamp(1, 10)) {
                para.p.outline_level = None;
                let tmp = Para { style: para.style.clone(), p: pp.clone(), ..Para::default() };
                if self.doc.styles.para_fmt(&tmp).outline_level != l {
                    pp.outline_level = Some(l);
                }
            }
        }
        para.p = pp;
        if at(n, "restart-numbering") == Some("true") {
            para.restart = at_u::<u32>(n, "start-value").unwrap_or(1).max(1);
        }
        let attr = Attr { p: base, ..Default::default() };
        let mut pb = Pb::new();
        self.inline_children(n, &attr, &mut pb);
        if pb.runs.is_empty() {
            pb.runs.push(Run { t: String::new(), a: self.mk(&attr) });
        }
        para.runs = pb.runs;
        for rn in pb.ref_names {
            let id = self.ref_id(&rn);
            para.id = id;
        }
        para.normalize();
        para
    }

    pub fn ref_id(&mut self, name: &str) -> u32 {
        if let Some(i) = self.ref_ids.get(name) {
            return *i;
        }
        let id = self.doc.id();
        self.ref_ids.insert(name.to_string(), id);
        id
    }

    fn note_id(&mut self, name: &str) -> u32 {
        if let Some(i) = self.note_ids.get(name) {
            return *i;
        }
        let id = self.doc.id();
        self.note_ids.insert(name.to_string(), id);
        id
    }

    // ------------------------------------------------------------ Textinhalt

    fn inline_children(&mut self, n: N<'a>, a: &Attr, pb: &mut Pb) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        for c in n.children() {
            if c.is_text() {
                let m = self.mk(a);
                pb.text(c.text().unwrap_or(""), &m);
            } else if c.is_element() {
                self.inline(c, a, pb);
            }
        }
        self.depth -= 1;
    }

    fn inline(&mut self, n: N<'a>, a: &Attr, pb: &mut Pb) {
        let name = ln(n);
        match name {
            "span" => {
                let b = self.span_attr(a, at(n, "style-name"));
                self.inline_children(n, &b, pb);
            }
            "a" => {
                let mut b = a.clone();
                if let Some(h) = at(n, "href") {
                    b.link = h.to_string();
                }
                if let Some(sn) = at(n, "style-name") {
                    let m = self.map_style(Fam::Char, "text", sn);
                    if !m.is_empty() && m != "Internetverknüpfung" && m != "Besuchte Internetverknüpfung" {
                        b.cs = m;
                    }
                }
                let old = std::mem::replace(&mut self.cur_link, b.link.clone());
                self.inline_children(n, &b, pb);
                self.cur_link = old;
            }
            "s" => {
                let c = at_u::<usize>(n, "c").unwrap_or(1).min(2000);
                let m = self.mk(a);
                pb.raw(&" ".repeat(c), &m, false);
            }
            "tab" => {
                let m = self.mk(a);
                pb.raw("\t", &m, true);
            }
            "line-break" => {
                let m = self.mk(a);
                pb.raw(&LINE_BREAK.to_string(), &m, true);
            }
            "soft-page-break" | "annotation-end-dummy" => {}
            "bookmark" | "reference-mark" => {
                if let Some(nm) = at(n, "name") {
                    let m = self.mk(a);
                    pb.inline(Inline::Bookmark(nm.to_string()), &m);
                }
            }
            "bookmark-start" | "reference-mark-start" => {
                if let Some(nm) = at(n, "name") {
                    let m = self.mk(a);
                    pb.inline(Inline::Bookmark(nm.to_string()), &m);
                }
            }
            "bookmark-end" | "reference-mark-end" => {
                if let Some(nm) = at(n, "name") {
                    let m = self.mk(a);
                    pb.inline(Inline::BookmarkEnd(nm.to_string()), &m);
                }
            }
            "note" => self.note(n, a, pb),
            "annotation" => self.annotation(n, a, pb),
            "annotation-end" => {
                if let Some(nm) = at(n, "name") {
                    self.cmt_open.retain(|(x, _)| x != nm);
                }
            }
            "change-start" | "change-end" | "change" => self.change(n, a, pb),
            "frame" | "custom-shape" | "rect" | "ellipse" | "circle" | "line" | "connector" | "polygon" | "polyline" | "path" => {
                if let Some((id, anchor)) = self.frame(n, false) {
                    if anchor != Anchor::Page {
                        let m = self.mk(a);
                        pb.inline(Inline::Frame(id), &m);
                    }
                }
            }
            "alphabetical-index-mark" | "toc-mark" | "user-index-mark" | "alphabetical-index-mark-start" | "toc-mark-start" | "user-index-mark-start" => {
                let range = name.ends_with("-start");
                let entry = if range { self.mark_text(n) } else { at(n, "string-value").unwrap_or("").to_string() };
                let (key, index, level) = match name.trim_end_matches("-start") {
                    "toc-mark" => (String::new(), "toc".to_string(), at_u::<u8>(n, "outline-level").unwrap_or(1)),
                    "user-index-mark" => (String::new(), at(n, "index-name").unwrap_or("").to_string(), at_u::<u8>(n, "outline-level").unwrap_or(1)),
                    _ => (at(n, "key1").unwrap_or("").to_string(), String::new(), 0),
                };
                let key2 = at(n, "key2").unwrap_or("").to_string();
                let main = at(n, "main-entry") == Some("true");
                let m = self.mk(a);
                pb.inline(Inline::IndexMark { entry, key, index, level, key2, main }, &m);
            }
            "alphabetical-index-mark-end" | "toc-mark-end" | "user-index-mark-end" => {}
            "ruby" => {
                if let Some(b) = child(n, "ruby-base") {
                    self.inline_children(b, a, pb);
                }
            }
            _ => {
                if !self.field(n, a, pb) {
                    // Unbekanntes Element: Textinhalt behalten
                    if !matches!(name, "tracked-changes" | "title-dummy") {
                        self.inline_children(n, a, pb);
                    }
                }
            }
        }
    }

    fn mark_text(&self, n: N<'a>) -> String {
        let id = at(n, "id").unwrap_or("");
        let mut s = String::new();
        for sib in n.next_siblings().skip(1) {
            if sib.is_element() && ln(sib).ends_with("-mark-end") && at(sib, "id").unwrap_or("") == id {
                break;
            }
            if sib.is_text() {
                s.push_str(sib.text().unwrap_or(""));
            } else if sib.is_element() {
                s.push_str(&self.plain(sib));
            }
        }
        s.trim().to_string()
    }

    fn note(&mut self, n: N<'a>, a: &Attr, pb: &mut Pb) {
        let end = at(n, "note-class") == Some("endnote");
        let id = match at(n, "id").filter(|i| !i.is_empty()) {
            Some(k) => self.note_id(k),
            None => self.doc.id(),
        };
        let label = child(n, "note-citation").and_then(|c| at(c, "label")).unwrap_or("").to_string();
        let story = match child(n, "note-body") {
            Some(b) => self.story_from(b, if end { "Endnote" } else { "Fußnote" }),
            None => self.doc.new_story(if end { "Endnote" } else { "Fußnote" }),
        };
        self.doc.notes.insert(id, Note { end, story, label });
        let m = self.mk(a);
        pb.inline(Inline::Note(id), &m);
    }

    /// Absatz eines Kommentars als Text mit Marken (`[b]`, `[i]`, `[u]`): Fett, Kursiv und Unterstrichen bleiben erhalten.
    fn markup(&mut self, p: N<'a>) -> String {
        let mut sub = Pb::new();
        self.inline_children(p, &Attr::default(), &mut sub);
        let spans: Vec<crate::ownwrite::richtext::Span> = sub
            .runs
            .iter()
            .filter(|r| r.a.inl.is_none())
            .map(|r| crate::ownwrite::richtext::Span {
                text: r.t.clone(),
                bold: r.a.p.bold == Some(true),
                italic: r.a.p.italic == Some(true),
                underline: r.a.p.underline.is_some_and(|u| u != crate::ownwrite::LineKind::None),
            })
            .collect();
        crate::ownwrite::richtext::join(&spans)
    }

    fn annotation(&mut self, n: N<'a>, a: &Attr, pb: &mut Pb) {
        let name = at(n, "name").unwrap_or("").to_string();
        let txt = |t: &str| child(n, t).map(|x| x.text().unwrap_or("").trim().to_string()).unwrap_or_default();
        let author = txt("creator");
        let time = iso_in(&txt("date"));
        let paras: Vec<N<'a>> = n.children().filter(|c| c.is_element() && matches!(ln(*c), "p" | "h")).collect();
        let text = paras.into_iter().map(|p| self.markup(p)).collect::<Vec<_>>().join("\n");
        if let Some(parent) = at(n, "parent").and_then(|p| self.ann_by_name.get(p)).copied() {
            if let Some(c) = self.doc.comments.get_mut(parent) {
                c.replies.push(Reply { author, time, text });
            }
            return;
        }
        let id = self.doc.id();
        self.doc.comments.push(Comment { id, author, time, text, replies: Vec::new(), done: at(n, "resolved") == Some("true") });
        self.ann_by_name.insert(name.clone(), self.doc.comments.len() - 1);
        if !name.is_empty() && self.ann_ends.contains(&name) {
            self.cmt_open.push((name, id));
        } else {
            let m = self.mk(a);
            pb.inline(Inline::Comment(id), &m);
        }
    }

    fn change(&mut self, n: N<'a>, a: &Attr, pb: &mut Pb) {
        let Some(id) = at(n, "change-id") else { return };
        let Some(r) = self.regions.get(id) else { return };
        let (kind, rev, node) = (r.kind, r.rev, r.node);
        match (ln(n), kind) {
            ("change-start", RegKind::Ins) => self.ins_cur = rev,
            ("change-end", RegKind::Ins) => self.ins_cur = 0,
            ("change-start", RegKind::Fmt) => self.fmt_cur = rev,
            ("change-end", RegKind::Fmt) => self.fmt_cur = 0,
            ("change-start", RegKind::Del) | ("change", RegKind::Del) => {
                let mut first = true;
                for p in node.children().filter(|c| c.is_element() && matches!(ln(*c), "p" | "h")) {
                    if !first {
                        let mut m = self.mk(a);
                        m.del = rev;
                        pb.raw(&LINE_BREAK.to_string(), &m, true);
                    }
                    first = false;
                    let (_, _, base) = self.para_ctx(at(p, "style-name"));
                    let attr = Attr { p: base, ..a.clone() };
                    let mut sub = Pb::new();
                    sub.last_space = pb.last_space;
                    self.inline_children(p, &attr, &mut sub);
                    for mut r in sub.runs {
                        r.a.del = rev;
                        pb.runs.push(r);
                    }
                    pb.last_space = false;
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ Felder

    fn date_fmt(&self, style: Option<&str>, time: bool) -> String {
        let Some(node) = style.and_then(|s| self.data_styles.get(s)).copied() else { return if time { "HH:MM".into() } else { "TT.MM.JJJJ".into() } };
        let mut o = String::new();
        for c in node.children().filter(|c| c.is_element()) {
            let long = at(c, "style") == Some("long");
            match ln(c) {
                "year" => o.push_str(if long { "JJJJ" } else { "JJ" }),
                "month" => o.push_str(match (at(c, "textual") == Some("true"), long) {
                    (true, true) => "MMMM",
                    (true, false) => "MMM",
                    (false, true) => "MM",
                    (false, false) => "M",
                }),
                "day" => o.push_str(if long { "TT" } else { "T" }),
                "day-of-week" => o.push_str(if long { "NNNN" } else { "NNN" }),
                "hours" => o.push_str(if long { "HH" } else { "H" }),
                "minutes" => o.push_str(if long { "MM" } else { "M" }),
                "seconds" => o.push_str(if long { "SS" } else { "S" }),
                "am-pm" => o.push_str("AM/PM"),
                "text" => o.push_str(c.text().unwrap_or("")),
                _ => {}
            }
        }
        if o.is_empty() {
            return if time { "HH:MM".into() } else { "TT.MM.JJJJ".into() };
        }
        o
    }

    fn ref_show(f: Option<&str>) -> RefShow {
        match f {
            Some("page") => RefShow::Page,
            Some("page-style") => RefShow::PageStyle,
            Some("value") | Some("number") | Some("number-no-context") | Some("number-all-superior") | Some("chapter") => RefShow::Number,
            Some("category-and-value") => RefShow::Label,
            Some("caption") => RefShow::Caption,
            Some("direction") => RefShow::AboveBelow,
            _ => RefShow::Text,
        }
    }

    fn source(&mut self, n: N<'a>) -> u32 {
        let key = at(n, "identifier").unwrap_or("").to_string();
        if let Some(s) = self.doc.sources.iter().find(|s| s.key == key && !key.is_empty()) {
            return s.id;
        }
        let g = |k: &str| at(n, k).unwrap_or("").to_string();
        let id = self.doc.id();
        self.doc.sources.push(Source {
            id,
            key,
            kind: g("bibliography-type"),
            author: g("author"),
            title: g("title"),
            year: g("year"),
            publisher: g("publisher"),
            place: g("address"),
            pages: g("pages"),
            url: g("url"),
            editor: g("editor"),
            edition: g("edition"),
            isbn: g("isbn"),
            series: g("series"),
            volume: g("volume"),
            month: g("month"),
            journal: g("journal"),
            institution: g("institution"),
            note: g("note"),
            doi: g("custom1"),
        });
        id
    }

    /// Liest Felder; `false`, wenn `n` kein bekanntes Feld ist.
    fn field(&mut self, n: N<'a>, a: &Attr, pb: &mut Pb) -> bool {
        let name = ln(n);
        let f: Field = match name {
            "page-number" => {
                let adj = at_u::<i32>(n, "page-adjust").unwrap_or(0);
                let sel = match at(n, "select-page") {
                    Some("previous") => -1,
                    Some("next") => 1,
                    _ => 0,
                };
                Field::PageNumber { offset: adj + sel }
            }
            "page-count" => Field::PageCount,
            "date" => {
                let fixed = (at(n, "fixed") == Some("true")).then(|| at(n, "date-value").map(|v| v.chars().take(10).collect::<String>()).unwrap_or_else(|| self.plain(n).trim().to_string()));
                Field::Date { fixed, fmt: self.date_fmt(at(n, "data-style-name"), false) }
            }
            "time" => {
                let fixed = (at(n, "fixed") == Some("true")).then(|| at(n, "time-value").map(|v| v.split_once('T').map(|x| x.1).unwrap_or(v).chars().take(8).collect::<String>()).unwrap_or_else(|| self.plain(n).trim().to_string()));
                Field::Time { fixed, fmt: self.date_fmt(at(n, "data-style-name"), true) }
            }
            "title" => Field::Info(Info::Title),
            "subject" => Field::Info(Info::Subject),
            "keywords" => Field::Info(Info::Keywords),
            "description" => Field::Info(Info::Description),
            "author-name" | "initial-creator" => Field::Info(Info::Author),
            "creation-date" | "creation-time" => Field::Info(Info::Created),
            "modification-date" | "modification-time" => Field::Info(Info::Modified),
            "file-name" => Field::Info(Info::FileName),
            "chapter" => Field::Chapter {
                level: at_u::<u8>(n, "outline-level").unwrap_or(1).clamp(1, 10),
                show: match at(n, "display") {
                    Some("number") => ChapterShow::Number,
                    Some("number-and-name") => ChapterShow::Both,
                    _ => ChapterShow::Name,
                },
            },
            "word-count" => Field::Stat(Stat::Words),
            "paragraph-count" => Field::Stat(Stat::Paras),
            "character-count" => Field::Stat(Stat::Chars),
            "table-count" => Field::Stat(Stat::Tables),
            "image-count" => Field::Stat(Stat::Images),
            "sequence" => {
                if let Some(rn) = at(n, "ref-name") {
                    pb.ref_names.push(rn.to_string());
                }
                Field::Seq { cat: at(n, "name").unwrap_or("Text").to_string() }
            }
            "bookmark-ref" | "reference-ref" => Field::Ref { target: RefTarget::Bookmark(at(n, "ref-name").unwrap_or("").to_string()), show: Self::ref_show(at(n, "reference-format")) },
            "sequence-ref" => {
                let rn = at(n, "ref-name").unwrap_or("").to_string();
                Field::Ref { target: RefTarget::Para(self.ref_id(&rn)), show: Self::ref_show(at(n, "reference-format")) }
            }
            "note-ref" => {
                let rn = at(n, "ref-name").unwrap_or("").to_string();
                Field::Ref { target: RefTarget::Note(self.note_id(&rn)), show: Self::ref_show(at(n, "reference-format")) }
            }
            "variable-set" => {
                let value = at(n, "string-value").or_else(|| at(n, "value")).map(str::to_string).unwrap_or_else(|| self.plain(n));
                Field::SetVar { name: at(n, "name").unwrap_or("").to_string(), value, show: at(n, "display") != Some("none"), fmt: String::new() }
            }
            "variable-get" => Field::GetVar { name: at(n, "name").unwrap_or("").to_string(), fmt: String::new() },
            "user-field-get" => Field::User { name: at(n, "name").unwrap_or("").to_string() },
            "variable-input" => Field::Input { hint: at(n, "description").unwrap_or("").to_string(), text: self.plain(n), var: at(n, "name").unwrap_or("").to_string() },
            "conditional-text" => Field::Cond { cond: cond_in(at(n, "condition").unwrap_or("")), then: at(n, "string-value-if-true").unwrap_or("").to_string(), other: at(n, "string-value-if-false").unwrap_or("").to_string() },
            "hidden-paragraph" => Field::HiddenPara { cond: cond_in(at(n, "condition").unwrap_or("")) },
            "drop-down" => {
                let mut items = Vec::new();
                let mut value = String::new();
                for c in n.children().filter(|c| c.is_element() && ln(*c) == "label") {
                    let v = at(c, "value").unwrap_or("").to_string();
                    if at(c, "current-selected") == Some("true") {
                        value = v.clone();
                    }
                    items.push(v);
                }
                if value.is_empty() {
                    value = self.plain(n);
                }
                Field::DropDown { name: at(n, "name").unwrap_or("").to_string(), items, value }
            }
            "user-defined" => Field::CustomInfo { name: at(n, "name").unwrap_or("").to_string() },
            "editing-duration" => Field::Info(Info::EditTime),
            "print-date" | "print-time" => Field::Info(Info::Printed),
            "editing-cycles" => Field::Info(Info::Revision),
            "template-name" => Field::Info(Info::Template),
            "sender-firstname" => Field::Sender { part: "vorname".into() },
            "sender-lastname" => Field::Sender { part: "nachname".into() },
            "sender-initials" => Field::Sender { part: "kuerzel".into() },
            "sender-company" => Field::Sender { part: "firma".into() },
            "sender-position" => Field::Sender { part: "position".into() },
            "sender-street" => Field::Sender { part: "strasse".into() },
            "sender-postal-code" => Field::Sender { part: "plz".into() },
            "sender-city" => Field::Sender { part: "ort".into() },
            "sender-country" => Field::Sender { part: "land".into() },
            "sender-phone-work" | "sender-phone-private" => Field::Sender { part: "telefon".into() },
            "sender-email" => Field::Sender { part: "email".into() },
            "page-variable-set" => Field::PageVarSet { on: at(n, "active") != Some("false"), offset: at_u::<i32>(n, "page-adjust").unwrap_or(0) },
            "page-variable-get" => Field::PageVarGet,
            "database-row-number" => Field::RecordNumber,
            "database-next" => Field::NextRecord { cond: cond_in(at(n, "condition").unwrap_or("")) },
            "database-row-select" => Field::AnyRecord { cond: cond_in(at(n, "condition").unwrap_or("")), num: at_u::<u32>(n, "row-number").unwrap_or(1) },
            "database-name" => Field::DbName,
            "execute-macro" => {
                let name = at(n, "name").unwrap_or("").to_string();
                let cmds: Vec<String> = at(n, "cmds").and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
                let t = self.plain(n);
                let text = if t.trim() == name.trim() { String::new() } else { t };
                Field::Macro { name, cmds, text }
            }
            "user-field-decl" => {
                if let Some(nm) = at(n, "name") {
                    let v = at(n, "string-value").or_else(|| at(n, "value")).unwrap_or("").to_string();
                    self.user_fields.push((nm.to_string(), v));
                }
                return true;
            }
            "text-input" => {
                if let Some(j) = at(n, "control") {
                    if let Ok(c) = serde_json::from_str::<Control>(j) {
                        let m = self.mk(a);
                        pb.inline(Inline::Control(c), &m);
                        return true;
                    }
                }
                Field::Input { hint: at(n, "description").unwrap_or("").to_string(), text: self.plain(n), var: String::new() }
            }
            "placeholder" => {
                let t = self.plain(n);
                let kind = match at(n, "placeholder-type") {
                    Some("table") => PlaceholderKind::Table,
                    Some("image") => PlaceholderKind::Image,
                    Some("text-box") => PlaceholderKind::Frame,
                    Some("object") => PlaceholderKind::Object,
                    _ => PlaceholderKind::Text,
                };
                Field::Placeholder { hint: at(n, "description").map(str::to_string).unwrap_or_else(|| t.trim().trim_start_matches('<').trim_end_matches('>').to_string()), kind }
            }
            "database-display" => Field::Merge { name: at(n, "column-name").unwrap_or("").to_string() },
            "bibliography-mark" => Field::Cite { source: self.source(n) },
            "hidden-text" => Field::Hidden { text: at(n, "string-value").unwrap_or("").to_string(), hidden: at(n, "is-hidden") == Some("true"), cond: cond_in(at(n, "condition").unwrap_or("")) },
            "expression" => Field::Formula { expr: formula_in(at(n, "formula").unwrap_or("")), fmt: String::new() },
            _ => return false,
        };
        let m = self.mk(a);
        pb.inline(Inline::Field(f), &m);
        true
    }

    // ------------------------------------------------------------ Tabellen

    fn table(&mut self, n: N<'a>, out: &mut Vec<Block>) {
        if self.depth >= MAX_DEPTH {
            return;
        }
        self.depth += 1;
        let mut cols: Vec<(Option<f32>, f32)> = Vec::new();
        let mut rows: Vec<(N<'a>, bool)> = Vec::new();
        self.table_parts(n, false, &mut cols, &mut rows, 0);
        let sname = at(n, "style-name").unwrap_or("").to_string();
        let tp = self.chain("table", &sname, "table-properties");
        let mut t = Table::default();
        t.p.name = at(n, "name").unwrap_or("").to_string();
        // Spaltenbreiten
        let abs_sum: f32 = cols.iter().filter_map(|c| c.0).sum();
        let rel_sum: f32 = cols.iter().filter(|c| c.0.is_none()).map(|c| c.1).sum();
        let mut tw = tp.gl("width");
        if tw.is_none() {
            if let Some(r) = tp.g("rel-width").and_then(pct) {
                tw = Some(r / 100.0 * self.text_w);
            }
        }
        let total = tw.unwrap_or(if rel_sum > 0.0 { self.text_w } else { abs_sum.max(self.text_w) });
        let rest = (total - abs_sum).max(36.0);
        t.cols = cols.iter().map(|(w, r)| w.unwrap_or_else(|| if rel_sum > 0.0 { rest * r / rel_sum } else { rest })).map(|w| w.clamp(2.0, 10000.0)).collect();
        // Tabelleneigenschaften
        let ml = tp.gl("margin-left").unwrap_or(0.0);
        let mr = tp.gl("margin-right").unwrap_or(0.0);
        if let Some(m) = tp.gl("margin") {
            t.p.margin_l = m;
            t.p.margin_r = m;
            t.p.space_before = m;
            t.p.space_after = m;
        }
        t.p.margin_l = if tp.g("margin-left").is_some() { ml } else { t.p.margin_l };
        t.p.margin_r = if tp.g("margin-right").is_some() { mr } else { t.p.margin_r };
        t.p.space_before = tp.gl("margin-top").unwrap_or(t.p.space_before);
        t.p.space_after = tp.gl("margin-bottom").unwrap_or(t.p.space_after);
        t.p.align = match tp.g("align") {
            Some("center") => TableAlign::Center,
            Some("right") => TableAlign::Right,
            Some("left") => {
                if t.p.margin_l > 0.5 {
                    TableAlign::FromLeft
                } else {
                    TableAlign::Left
                }
            }
            Some("margins") | None => {
                if t.p.margin_l > 0.5 || t.p.margin_r > 0.5 {
                    TableAlign::Manual
                } else {
                    TableAlign::Auto
                }
            }
            _ => TableAlign::Auto,
        };
        if !matches!(t.p.align, TableAlign::FromLeft | TableAlign::Manual) {
            t.p.margin_l = 0.0;
            t.p.margin_r = 0.0;
        }
        t.p.bg = tp.g("background-color").and_then(color).unwrap_or(0);
        t.p.keep_next = tp.g("keep-with-next") == Some("always");
        t.p.break_before = match tp.g("break-before") {
            Some("page") => Break::Page,
            Some("column") => Break::Column,
            _ => Break::None,
        };
        t.p.split = tp.g("may-break-between-rows") != Some("false");
        t.p.collapse = tp.g("border-model") != Some("separating");
        if let Some(x) = tp.g("autoformat") {
            t.p.style = x.to_string();
        }
        if let Some((sn, _)) = self.lookup("table", &sname) {
            if let Some(m) = at(sn, "master-page-name").filter(|m| !m.is_empty()) {
                t.p.page_style = self.map_page(m);
                if t.p.break_before == Break::None {
                    t.p.break_before = Break::Page;
                }
            }
        }
        t.p.header_rows = rows.iter().take_while(|r| r.1).count().min(255) as u8;
        // Zeilen
        let ncols0 = t.cols.len();
        for (rn, _) in rows.iter().take(20000) {
            let rrep = at_u::<usize>(*rn, "number-rows-repeated").unwrap_or(1).clamp(1, 1000);
            for _ in 0..rrep.min(if t.rows.len() > 5000 { 1 } else { rrep }) {
                let row = self.table_row(*rn, ncols0);
                t.rows.push(row);
            }
        }
        let ncols = t.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0).max(ncols0);
        if ncols > t.cols.len() {
            let avg = if t.cols.is_empty() { 72.0 } else { t.width() / t.cols.len() as f32 };
            while t.cols.len() < ncols {
                t.cols.push(avg);
            }
        }
        for r in &mut t.rows {
            while r.cells.len() < ncols {
                let s = self.doc.new_story("Tabelleninhalt");
                r.cells.push(Cell { story: s, p: CellProps { l: Border::NONE, r: Border::NONE, t: Border::NONE, b: Border::NONE, pad: [0.0; 4], ..Default::default() }, ..Default::default() });
            }
            r.cells.truncate(ncols);
        }
        if t.rows.is_empty() || t.cols.is_empty() {
            self.depth -= 1;
            return;
        }
        t.p.header_rows = t.p.header_rows.min(t.rows.len() as u8);
        out.push(Block::table(t));
        self.depth -= 1;
    }

    fn table_parts(&self, n: N<'a>, header: bool, cols: &mut Vec<(Option<f32>, f32)>, rows: &mut Vec<(N<'a>, bool)>, d: usize) {
        if d > 8 {
            return;
        }
        for c in n.children().filter(|c| c.is_element()) {
            match ln(c) {
                "table-column" => {
                    let rep = at_u::<usize>(c, "number-columns-repeated").unwrap_or(1).clamp(1, 256);
                    let sn = at(c, "style-name").unwrap_or("");
                    let ch = self.chain("table-column", sn, "table-column-properties");
                    let abs = ch.gl("column-width");
                    let rel = ch.g("rel-column-width").and_then(|v| v.trim().trim_end_matches('*').parse::<f32>().ok()).unwrap_or(1.0);
                    for _ in 0..rep {
                        if cols.len() < 256 {
                            cols.push((abs, rel));
                        }
                    }
                }
                "table-columns" | "table-header-columns" | "table-column-group" => self.table_parts(c, header, cols, rows, d + 1),
                "table-row" => rows.push((c, header)),
                "table-rows" | "table-row-group" => self.table_parts(c, header, cols, rows, d + 1),
                "table-header-rows" => self.table_parts(c, true, cols, rows, d + 1),
                _ => {}
            }
        }
    }

    fn table_row(&mut self, rn: N<'a>, ncols: usize) -> Row {
        let mut row = Row::default();
        let sn = at(rn, "style-name").unwrap_or("");
        let rp = self.chain("table-row", sn, "table-row-properties");
        if let Some(h) = rp.gl("row-height").filter(|h| *h > 0.0) {
            row.h = RowHeight::Fixed(h);
        } else if let Some(h) = rp.gl("min-row-height").filter(|h| *h > 0.0) {
            row.h = RowHeight::AtLeast(h);
        }
        row.no_split = rp.g("keep-together") == Some("always");
        row.bg = rp.g("background-color").and_then(color).unwrap_or(0);
        for c in rn.children().filter(|c| c.is_element() && matches!(ln(*c), "table-cell" | "covered-table-cell")) {
            let covered = ln(c) == "covered-table-cell";
            let rep = at_u::<usize>(c, "number-columns-repeated").unwrap_or(1).clamp(1, 200);
            for _ in 0..rep {
                if row.cells.len() >= 256.max(ncols) {
                    break;
                }
                let cell = self.table_cell(c, covered);
                row.cells.push(cell);
            }
        }
        row
    }

    fn table_cell(&mut self, c: N<'a>, covered: bool) -> Cell {
        let sn = at(c, "style-name").unwrap_or("");
        let cp = self.chain("table-cell", sn, "table-cell-properties");
        let mut p = CellProps::default();
        p.bg = cp.g("background-color").and_then(color).unwrap_or(0);
        p.fill = fill_from(cp.g("ow-fill"));
        let b = borders(&cp).unwrap_or_default();
        p.l = b.l;
        p.r = b.r;
        p.t = b.t;
        p.b = b.b;
        p.pad = b.pad;
        p.valign = match cp.g("vertical-align") {
            Some("middle") => VAlign::Center,
            Some("bottom") => VAlign::Bottom,
            _ => VAlign::Top,
        };
        p.protect = at(c, "protected") == Some("true") || cp.g("cell-protect").is_some_and(|v| v.contains("protected"));
        if let Some(f) = at(c, "formula") {
            p.formula = formula_in(f);
        }
        if let Some(a) = cp.g("rotation-angle").and_then(|v| v.trim().parse::<f32>().ok()) {
            let a = (a.rem_euclid(360.0)).round() as u16;
            if a == 90 || a == 270 {
                p.rot = a;
            }
        }
        p.dir = match cp.g("writing-mode") {
            Some("rl-tb" | "rl") => TextDir::Rtl,
            Some("lr-tb" | "lr") => TextDir::Ltr,
            _ => TextDir::Inherit,
        };
        if let Some(code) = at(c, "numfmt") {
            p.numfmt = crate::ownwrite::numfmt::NumFmt::from_code(code);
        }
        p.val = at(c, "val").and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).or_else(|| odf_value(c, &mut p.numfmt));
        let story = if covered && c.children().all(|x| !x.is_element()) { self.doc.new_story("Tabelleninhalt") } else { self.story_from(c, "Tabelleninhalt") };
        Cell { story, cs: at_u::<u16>(c, "number-columns-spanned").unwrap_or(1).clamp(1, 256), rs: at_u::<u16>(c, "number-rows-spanned").unwrap_or(1).clamp(1, 5000), covered, p }
    }

    // ------------------------------------------------------------ Rahmen

    pub fn graphic_props(&self, g: &dyn Attrs, f: &mut Frame) {
        if let Some(a) = g.g("anchor-type") {
            f.anchor = anchor_of(a);
        }
        match g.g("wrap") {
            Some("none") => f.wrap = Wrap::None,
            Some("left") => f.wrap = Wrap::Before,
            Some("right") => f.wrap = Wrap::After,
            Some("parallel") => f.wrap = Wrap::Parallel,
            Some("dynamic") => f.wrap = Wrap::Optimal,
            Some("run-through") => f.wrap = Wrap::Through,
            _ => {}
        }
        if g.g("wrap-contour") == Some("true") {
            f.contour = true;
            f.contour_outside = g.g("wrap-contour-mode") == Some("outside");
        }
        if matches!(g.g("writing-mode"), Some("tb-rl" | "tb")) {
            f.vertical = true;
        }
        match g.g("run-through") {
            Some("background") => {
                f.behind = true;
                if g.g("wrap").is_none() {
                    f.wrap = Wrap::Through;
                }
            }
            Some("foreground") => {
                f.behind = false;
                if g.g("wrap").is_none() {
                    f.wrap = Wrap::Through;
                }
            }
            _ => {}
        }
        if let Some(h) = g.g("horizontal-pos") {
            f.halign = match h {
                "center" => HAlign::Center,
                "right" | "outside" => HAlign::Right,
                "from-left" | "from-inside" => HAlign::From,
                _ => HAlign::Left,
            };
        }
        if let Some(r) = g.g("horizontal-rel") {
            f.hrel = rel_of(r);
        }
        if let Some(v) = g.g("vertical-pos") {
            f.valign = match v {
                "middle" => VAlignF::Center,
                "bottom" | "below" => VAlignF::Bottom,
                "from-top" | "from-bottom" => VAlignF::From,
                _ => VAlignF::Top,
            };
        }
        if let Some(r) = g.g("vertical-rel") {
            f.vrel = rel_of(r);
        }
        if let Some(m) = g.gl("margin") {
            f.margin = [m; 4];
        }
        for (i, k) in ["margin-left", "margin-right", "margin-top", "margin-bottom"].iter().enumerate() {
            if let Some(m) = g.gl(k) {
                f.margin[i] = m;
            }
        }
        if let Some(b) = borders(g) {
            f.borders = b;
        }
        if let Some(bg) = g.g("background-color").and_then(color) {
            f.bg = bg;
        } else if g.g("fill") == Some("solid") && f.bg == 0 {
            if let Some(c) = g.g("fill-color").and_then(color) {
                f.bg = c;
            }
        }
        if let Some(o) = g.g("opacity").and_then(pct) {
            f.opacity = (o / 100.0 * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        if let Some(p) = g.g("protect") {
            f.protect = [p.contains("content"), p.contains("position"), p.contains("size")];
        }
        if g.g("print-content") == Some("false") {
            f.no_print = true;
        }
        f.content_valign = match g.g("textarea-vertical-align") {
            Some("top") => Some(VAlign::Top),
            Some("middle") => Some(VAlign::Center),
            Some("bottom") => Some(VAlign::Bottom),
            _ => None,
        };
        f.wrap_first = g.g("wrap-first") == Some("true");
        f.style = g.g("frame-style").unwrap_or("").to_string();
        f.group = g.g("group").and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(0);
        f.line = match g.g("line-style") {
            Some("dashed") => StrokeStyle::Dashed,
            Some("dotted") => StrokeStyle::Dotted,
            _ => StrokeStyle::Solid,
        };
        let arrow = |k: &str| g.g(k).and_then(|v| serde_json::from_value::<Arrow>(serde_json::Value::String(v.to_string())).ok()).unwrap_or(Arrow::None);
        f.arrow_start = arrow("arrow-start");
        f.arrow_end = arrow("arrow-end");
    }

    /// Liest einen Rahmen oder eine Form; `direct` = direkt im Text (seitenverankert).
    pub fn frame(&mut self, n: N<'a>, direct: bool) -> Option<(u32, Anchor)> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let r = self.frame_inner(n, direct);
        self.depth -= 1;
        r
    }

    fn frame_inner(&mut self, n: N<'a>, direct: bool) -> Option<(u32, Anchor)> {
        let name = ln(n);
        let sname = at(n, "style-name").unwrap_or("");
        let g = self.chain("graphic", sname, "graphic-properties");
        let mut f = Frame { anchor: if direct { Anchor::Page } else { Anchor::Para }, ..Frame::default() };
        f.opacity = 255;
        self.graphic_props(&g, &mut f);
        if let Some(a) = at(n, "anchor-type") {
            f.anchor = anchor_of(a);
        }
        if direct && f.anchor != Anchor::Page {
            f.anchor = Anchor::Page;
        }
        f.page = at_u::<u32>(n, "anchor-page-number").unwrap_or(if f.anchor == Anchor::Page { 1 } else { 0 });
        f.name = at(n, "name").unwrap_or("").to_string();
        f.z = at_u::<i32>(n, "z-index").unwrap_or(0);
        f.title = child(n, "title").map(|t| t.text().unwrap_or("").to_string()).unwrap_or_default();
        f.alt = child(n, "desc").map(|t| t.text().unwrap_or("").to_string()).unwrap_or_default();
        f.link = self.cur_link.clone();
        f.keep_ratio = at(n, "keep-ratio") == Some("true");
        f.fill = at(n, "frame-fill").and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        f.fw = at(n, "fw").map(crate::ownwrite::model::FwShape::by_id).unwrap_or_default();
        f.chart = at(n, "chart-opts").and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
        f.adj = at(n, "shape-adj").and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite());
        // Größe
        let mut x = at_len(n, "x");
        let mut y = at_len(n, "y");
        let (mut w, mut h) = (at_len(n, "width"), at_len(n, "height"));
        let tb = child(n, "text-box");
        let min_h = at_len(n, "min-height").or_else(|| tb.and_then(|t| at_len(t, "min-height")));
        if w.is_none() {
            w = at_len(n, "min-width").or_else(|| tb.and_then(|t| at_len(t, "min-width")));
        }
        if w.is_none() {
            w = g.g("rel-width").and_then(pct).map(|p| p / 100.0 * self.text_w);
        }
        if h.is_none() {
            if let Some(m) = min_h {
                h = Some(m);
                f.auto_h = true;
            }
        }
        let line = name == "line" || name == "connector";
        if line {
            let (x1, y1, x2, y2) = (at_len(n, "x1").unwrap_or(0.0), at_len(n, "y1").unwrap_or(0.0), at_len(n, "x2").unwrap_or(0.0), at_len(n, "y2").unwrap_or(0.0));
            x = Some(x1.min(x2));
            y = Some(y1.min(y2));
            w = Some((x2 - x1).abs());
            h = Some((y2 - y1).abs());
        }
        f.w = w.unwrap_or(113.4).clamp(if line { 0.0 } else { 1.0 }, 20000.0);
        f.h = h.unwrap_or(56.7).clamp(if line { 0.0 } else { 1.0 }, 20000.0);
        if let Some(t) = at(n, "transform") {
            let (rot, tr) = parse_transform(t);
            f.rot = (-rot.to_degrees()).rem_euclid(360.0);
            if let (Some((tx, ty)), true) = (tr, x.is_none() && y.is_none()) {
                // Mittelpunkt nach Drehung um die obere linke Ecke
                let (cx, cy) = (f.w / 2.0, f.h / 2.0);
                let (s, c) = rot.sin_cos();
                let (rx, ry) = (cx * c + cy * s, -cx * s + cy * c);
                x = Some(tx + rx - cx);
                y = Some(ty + ry - cy);
            }
            if f.rot.abs() < 0.01 || (f.rot - 360.0).abs() < 0.01 {
                f.rot = 0.0;
            }
        }
        if let Some(x) = x {
            if f.halign == HAlign::From || f.anchor == Anchor::Page || line {
                f.x = x;
                f.halign = HAlign::From;
            }
        }
        if let Some(y) = y {
            if f.valign == VAlignF::From || f.anchor == Anchor::Page || line {
                f.y = y;
                f.valign = VAlignF::From;
            }
        }
        if f.anchor == Anchor::Page && f.hrel == RelTo::Para {
            f.hrel = RelTo::Page;
            f.vrel = RelTo::Page;
        }
        // Inhalt
        let kind: FrameKind = match name {
            "frame" => {
                let ext = at(n, "object").and_then(|j| serde_json::from_str::<FrameKind>(j).ok()).filter(|k| !matches!(k, FrameKind::Text { .. } | FrameKind::Shape { .. } | FrameKind::Image(_)));
                if let Some(k) = ext {
                    self.media_fix(k, n)
                } else if let Some(pl) = child(n, "plugin") {
                    self.media_plugin(pl, &f)
                } else if let Some(ff) = child(n, "floating-frame") {
                    let px = |v: Option<&str>| v.and_then(|s| s.trim().trim_end_matches("px").parse::<f32>().ok()).filter(|v| v.is_finite());
                    let tri = |v: Option<&str>| match v {
                        Some("true") => 1,
                        Some("false") => 2,
                        _ => 0,
                    };
                    let space = match (px(g.g("frame-margin-horizontal")), px(g.g("frame-margin-vertical"))) {
                        (None, None) => None,
                        (a, b) => Some([a.unwrap_or(0.0), b.unwrap_or(0.0)]),
                    };
                    FrameKind::Floating { src: at(ff, "href").unwrap_or("").to_string(), name: at(ff, "frame-name").unwrap_or("").to_string(), scroll: tri(g.g("frame-display-scrollbar")), border: tri(g.g("frame-display-border")), space, preview: String::new() }
                } else if let Some(tb) = tb {
                    let story = self.story_from(tb, "Rahmeninhalt");
                    let cols = g.child("columns").map(columns).unwrap_or_default();
                    FrameKind::Text { story, cols }
                } else if let Some(o) = child(n, "object").or_else(|| child(n, "object-ole")) {
                    match self.object_formula(o) {
                        Some(src) => FrameKind::Formula { src },
                        None => {
                            if let Some((k, opts)) = self.object_chart(o) {
                                f.chart = opts;
                                k
                            } else {
                            let img = n.children().find(|c| c.is_element() && ln(*c) == "image")?;
                            self.image_kind(img, &g, &f)?
                            }
                        }
                    }
                } else if let Some(img) = child(n, "image") {
                    self.image_kind(img, &g, &f)?
                } else {
                    return None;
                }
            }
            _ => {
                let shape = match name {
                    "line" | "connector" => ShapeKindName("line").kind(),
                    "ellipse" | "circle" => ShapeKindName("ellipse").kind(),
                    "rect" => {
                        if at_len(n, "corner-radius").is_some_and(|r| r > 0.0) {
                            ShapeKindName("round").kind()
                        } else {
                            ShapeKindName("rect").kind()
                        }
                    }
                    "custom-shape" => child(n, "enhanced-geometry").and_then(|e| at(e, "type")).map(super::rprops::shape_kind_of).unwrap_or_default(),
                    _ => ShapeKindName("rect").kind(),
                };
                let shape = at(n, "shape").and_then(|s| match s.strip_prefix("std:") {
                    Some(id) => crate::ownwrite::shapes::StdShape::by_id(id).map(ShapeKind::Std),
                    None => serde_json::from_value::<ShapeKind>(serde_json::Value::String(s.to_string())).ok(),
                }).unwrap_or(shape);
                let fill = match g.g("fill") {
                    Some("none") => 0,
                    _ => g.g("fill-color").and_then(color).unwrap_or(if g.g("fill").is_none() && shape != ShapeKind::Line { 0xFF729FCF } else { 0 }),
                };
                let (stroke, sw) = match g.g("stroke") {
                    Some("none") => (0, 0.0),
                    _ => (g.g("stroke-color").and_then(color).unwrap_or(0xFF3465A4), g.gl("stroke-width").unwrap_or(0.0)),
                };
                let has_text = n.children().any(|c| c.is_element() && matches!(ln(c), "p" | "h" | "list"));
                let story = if has_text { self.story_from(n, "Rahmeninhalt") } else { 0 };
                f.bg = 0;
                f.borders = Borders::default();
                FrameKind::Shape { shape, fill, stroke, sw, story }
            }
        };
        f.kind = kind;
        if let Some(el) = child(n, "event-listeners") {
            for l in el.children().filter(|c| c.is_element() && ln(*c) == "event-listener") {
                let ev = at(l, "event-name").unwrap_or("");
                let Some(i) = FrameEvents::ALL.iter().position(|(_, o)| *o == ev || o.trim_start_matches("dom:") == ev.rsplit(':').next().unwrap_or(ev)) else { continue };
                let name = at(l, "macro-name").map(str::to_string).unwrap_or_else(|| at(l, "href").unwrap_or("").rsplit(['/', ':', '.']).next().unwrap_or("").to_string());
                let cmds: Vec<String> = at(l, "cmds").and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();
                *f.events.get_mut(i) = MacroRef { name, cmds };
            }
        }
        if !matches!(f.kind, FrameKind::Text { .. }) {
            f.vertical = false;
        }
        // eigene Kontur (Punkte im viewBox → Anteile)
        if let Some(cp) = child(n, "contour-polygon") {
            let vb: Vec<f32> = at(cp, "viewBox").unwrap_or("").split_whitespace().filter_map(|v| v.parse().ok()).collect();
            if vb.len() == 4 && vb[2] > 0.0 && vb[3] > 0.0 {
                let mut pts = Vec::new();
                for pr in at(cp, "points").unwrap_or("").split_whitespace().take(2000) {
                    let mut it = pr.split(',').filter_map(|v| v.trim().parse::<f32>().ok());
                    if let (Some(x), Some(y)) = (it.next(), it.next()) {
                        if x.is_finite() && y.is_finite() {
                            pts.push(((x - vb[0]) / vb[2]).clamp(-1.0, 2.0));
                            pts.push(((y - vb[1]) / vb[3]).clamp(-1.0, 2.0));
                        }
                    }
                }
                if pts.len() >= 6 {
                    f.contour_pts = pts;
                }
            }
        }
        let next = tb.and_then(|t| at(t, "chain-next-name")).filter(|x| !x.is_empty()).map(str::to_string);
        let id = self.doc.id();
        let anchor = f.anchor;
        self.doc.frames.insert(id, f);
        if let Some(nx) = next {
            self.chains.push((id, nx));
        }
        Some((id, anchor))
    }

    /// Medienrahmen aus dem Paket: die Datei unter `plugin/@href` in den Dateispeicher übernehmen.
    fn media_fix(&mut self, mut k: FrameKind, n: N<'a>) -> FrameKind {
        if let FrameKind::Media { file, src, mime, .. } = &mut k {
            if let Some(href) = child(n, "plugin").and_then(|p| at(p, "href")).map(str::to_string) {
                if file.is_empty() && src.is_empty() {
                    *src = href.clone();
                }
                if !href.contains("://") {
                    if let Some(b) = self.entry_bytes(&href) {
                        let ext = crate::ownwrite::media::ext_of_name(&href);
                        let key = format!("img/media{}.{ext}", self.imgs.len() + 1);
                        if mime.is_empty() {
                            *mime = crate::ownwrite::media::mime_of(&href).to_string();
                        }
                        self.imgs.insert(key.clone(), b);
                        *file = key;
                        src.clear();
                    }
                }
            }
        }
        k
    }

    /// Fremdes `draw:plugin` (z. B. aus einem anderen Textprogramm) als Medienrahmen.
    fn media_plugin(&mut self, pl: N<'a>, f: &Frame) -> FrameKind {
        let href = at(pl, "href").unwrap_or("").to_string();
        let mime = at(pl, "mime-type").unwrap_or("").to_string();
        let name = crate::ownwrite::media::base_name(&href);
        let kind = crate::ownwrite::media::kind_of(&href).or_else(|| if mime.starts_with("audio") { Some(crate::ownwrite::media::MediaKind::Audio) } else if mime.starts_with("video") { Some(crate::ownwrite::media::MediaKind::Video) } else { None }).unwrap_or(crate::ownwrite::media::MediaKind::Video);
        let mime = if mime.is_empty() { crate::ownwrite::media::mime_of(&href).to_string() } else { mime };
        let _ = f;
        let k = FrameKind::Media { kind, file: String::new(), src: href, name, mime, dur: 0.0, opts: Default::default() };
        let mut tmp = k;
        if let FrameKind::Media { file, src, dur, .. } = &mut tmp {
            if !src.contains("://") {
                if let Some(b) = self.entry_bytes(src) {
                    *dur = crate::ownwrite::media::duration(&b).unwrap_or(0.0);
                    let key = format!("img/media{}.{}", self.imgs.len() + 1, crate::ownwrite::media::ext_of_name(src));
                    self.imgs.insert(key.clone(), b);
                    *file = key;
                    src.clear();
                }
            }
        }
        tmp
    }

    fn image_kind(&mut self, img: N<'a>, g: &dyn Attrs, f: &Frame) -> Option<FrameKind> {
        let mut bytes: Option<(Vec<u8>, String)> = None;
        let href = at(img, "href").unwrap_or("").to_string();
        if let Some(b) = child(img, "binary-data") {
            bytes = b64_dec(b.text().unwrap_or("")).map(|v| (v, "binary".to_string()));
        }
        let file = if let Some((b, _)) = bytes {
            let key = format!("bin{}", self.imgs.len());
            self.add_image(b, &key)
        } else if !href.is_empty() {
            if let Some(file) = self.img_files.get(&href) {
                Some(file.clone())
            } else {
                let b = self.entry_bytes(&href)?;
                let file = self.add_image(b, &href);
                if let Some(fl) = &file {
                    self.img_files.insert(href.clone(), fl.clone());
                }
                file
            }
        } else {
            None
        }?;
        let (nw, nh) = self.imgs.get(&file).and_then(|b| image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok().and_then(|r| r.into_dimensions().ok())).map(|(w, h)| (w as f32 * 0.75, h as f32 * 0.75)).unwrap_or((f.w, f.h));
        let mut crop = [0.0f32; 4];
        if let Some(c) = g.g("clip") {
            let v: Vec<f32> = c.trim().trim_start_matches("rect(").trim_end_matches(')').split(|ch: char| ch == ',' || ch.is_whitespace()).filter(|x| !x.is_empty()).filter_map(len_pt).collect();
            if v.len() == 4 && nw > 0.0 && nh > 0.0 {
                // ODF: oben, rechts, unten, links
                crop = [(v[3] / nw).clamp(0.0, 0.95), (v[0] / nh).clamp(0.0, 0.95), (v[1] / nw).clamp(0.0, 0.95), (v[2] / nh).clamp(0.0, 0.95)];
            }
        }
        let mirror = g.g("mirror").unwrap_or("");
        let fx = g.g("image-fx").and_then(|j| serde_json::from_str::<ImageFx>(j).ok()).unwrap_or_default();
        Some(FrameKind::Image(Image { file, crop, nat_w: nw, nat_h: nh, flip_h: mirror.contains("horizontal"), flip_v: mirror.contains("vertical"), fx, map: g.g("image-map").and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default(), src: g.g("image-src").unwrap_or("").to_string() }))
    }

    fn add_image(&mut self, b: Vec<u8>, key: &str) -> Option<String> {
        if b.is_empty() {
            return None;
        }
        if let Some((k, _)) = self.imgs.iter().find(|(_, v)| **v == b) {
            return Some(k.clone());
        }
        let ext = sniff_ext(&b, key);
        let file = format!("img/img{}.{ext}", self.imgs.len() + 1);
        self.imgs.insert(file.clone(), b);
        Some(file)
    }

    /// Diagramm eines eingebetteten Objekts (Chart-Unterdokument mit Tabelle) als bearbeitbares Diagramm.
    fn object_chart(&mut self, o: N<'a>) -> Option<(FrameKind, crate::ownwrite::chart::ChartOpts)> {
        if let Some(h) = at(o, "href") {
            let xml = self.entry_text(&format!("{}/content.xml", h.trim_end_matches('/')))?;
            return super::chart::chart_from_content(&xml);
        }
        super::chart::chart_from_node(o)
    }

    /// Formelquelltext eines eingebetteten Objekts (MathML), soweit einfach umwandelbar.
    fn object_formula(&mut self, o: N<'a>) -> Option<String> {
        let mut xml: Option<String> = None;
        if let Some(h) = at(o, "href") {
            xml = self.entry_text(&format!("{}/content.xml", h.trim_end_matches('/')));
        }
        let from = |d: &roxmltree::Document| -> String { mathml_to_src(d.root_element()) };
        let src = if let Some(x) = &xml {
            let d = roxmltree::Document::parse_with_options(x, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).ok()?;
            from(&d)
        } else if let Some(m) = o.descendants().find(|d| d.is_element() && ln(*d) == "math") {
            mathml_to_src(m)
        } else {
            String::new()
        };
        (!src.is_empty()).then_some(src)
    }
}

/// Zahlenwert und Format aus den ODF-Wertattributen einer Zelle (Dateien anderer Programme).
fn odf_value(c: N<'_>, f: &mut crate::ownwrite::numfmt::NumFmt) -> Option<f64> {
    use crate::ownwrite::numfmt::{serial_of, NumCat, NumFmt};
    let num = |n: &str| at(c, n).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
    match at(c, "value-type")? {
        "float" => num("value"),
        "percentage" => {
            if f.is_standard() {
                *f = NumFmt::build(NumCat::Prozent, 2, false, false, "");
            }
            num("value")
        }
        "currency" => {
            if f.is_standard() {
                *f = NumFmt::build(NumCat::Waehrung, 2, true, false, "€");
            }
            num("value")
        }
        "boolean" => {
            if f.is_standard() {
                *f = NumFmt::build(NumCat::Wahrheitswert, 0, false, false, "");
            }
            Some(if at(c, "boolean-value") == Some("true") { 1.0 } else { 0.0 })
        }
        "date" => {
            let t = at(c, "date-value")?;
            let (d, tm) = t.split_once('T').unwrap_or((t, ""));
            let mut it = d.split('-');
            let (y, m, dd): (i64, u32, u32) = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
            let mut v = serial_of(y, m, dd)?;
            if !tm.is_empty() {
                let mut it = tm.split(':');
                let (h, mi, s): (f64, f64, f64) = (it.next()?.parse().ok()?, it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0), it.next().and_then(|x| x.parse().ok()).unwrap_or(0.0));
                v += (h * 3600.0 + mi * 60.0 + s) / 86400.0;
            }
            if f.is_standard() {
                *f = NumFmt::from_code(if tm.is_empty() { "TT.MM.JJJJ" } else { "TT.MM.JJJJ hh:mm" });
            }
            Some(v)
        }
        "time" => {
            let t = at(c, "time-value")?.strip_prefix("PT")?;
            let (mut h, mut m, mut s, mut n) = (0.0f64, 0.0f64, 0.0f64, String::new());
            for ch in t.chars() {
                match ch {
                    'H' => h = n.parse().unwrap_or(0.0),
                    'M' => m = n.parse().unwrap_or(0.0),
                    'S' => s = n.replace(',', ".").parse().unwrap_or(0.0),
                    _ => {
                        n.push(ch);
                        continue;
                    }
                }
                n.clear();
            }
            if f.is_standard() {
                *f = NumFmt::from_code("hh:mm:ss");
            }
            Some((h * 3600.0 + m * 60.0 + s) / 86400.0)
        }
        _ => None,
    }
}
/// Bedingung aus ODF lesen: Namensraum-Vorsatz („ooow:“) entfernen.
fn cond_in(c: &str) -> String {
    let c = c.trim();
    c.strip_prefix("ooow:").or_else(|| c.strip_prefix("ooo:")).unwrap_or(c).to_string()
}
