//! Word-Felder lesen: `w:fldChar`/`w:instrText`/`w:fldSimple` → [`Field`], Verzeichnisse, Links, Formularfelder.

use super::read::{ch, wa, N, PB, R};
use super::util::*;
use crate::ownwrite::model::*;

/// Art der Behandlung eines Felds nach dem Trennzeichen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Kind {
    /// Ergebnis bleibt als Text stehen.
    #[default]
    Pass,
    /// Ergebnis wird durch ein eigenes Element ersetzt.
    Convert,
}

/// Ein offenes Feld im Lesepuffer.
#[derive(Default)]
pub(super) struct FieldFrame {
    pub instr: String,
    /// Das Ergebnis hat begonnen (nach `separate`).
    pub result: bool,
    /// Ergebnisläufe werden gesammelt statt ausgegeben.
    pub capture: bool,
    pub runs: Vec<Run>,
    pub attr: Attr,
    pub link: Option<String>,
    pub kind: Kind,
    pub settled: bool,
    pub form: Option<Control>,
    /// Verzeichnis: Tiefe des Puffers, erster Block, Definition.
    pub toc: Option<(usize, usize, IndexDef)>,
    pub start: (usize, usize),
}

impl FieldFrame {
    /// Läufe verwerfen: solange der Befehl noch gelesen wird, erscheint nichts im Text.
    pub(super) fn discard(&self) -> bool {
        !self.result
    }

    fn words(&self) -> Vec<String> {
        instr_words(&self.instr)
    }

    fn switch(&self, sw: &str) -> bool {
        self.words().iter().skip(1).any(|w| w.eq_ignore_ascii_case(sw))
    }

    /// Wert hinter einem Schalter (`\@ "TT.MM"`).
    fn switch_arg(&self, sw: &str) -> Option<String> {
        let w = self.words();
        let i = w.iter().position(|x| x.eq_ignore_ascii_case(sw))?;
        w.get(i + 1).cloned()
    }
}

/// Ergebnis der Umsetzung.
enum Out {
    Inline(Inline),
    Text(String),
    Keep,
}

fn first_arg(w: &[String]) -> Option<String> {
    w.iter().skip(1).find(|x| !x.starts_with('\\')).cloned()
}

fn visible(runs: &[Run]) -> String {
    runs.iter().map(|r| r.t.replace(OBJ, "")).collect::<String>().trim().to_string()
}

impl<'a> R<'a> {
    pub(super) fn fld_char(&mut self, pb: &mut PB, node: N, attr: &Attr) {
        match wa(node, "fldCharType") {
            Some("begin") => {
                self.begin_field("", attr, true);
                if let (Some(ff), Some(f)) = (ch(node, "ffData"), self.fields.last_mut()) {
                    f.form = Some(form_of(ff));
                }
            }
            Some("separate") => {
                if let Some(mut f) = self.fields.pop() {
                    if !f.result {
                        self.settle(&mut f);
                        f.result = true;
                    }
                    self.fields.push(f);
                }
            }
            Some("end") => self.end_field(pb),
            _ => {}
        }
    }

    pub(super) fn fld_instr(&mut self, s: &str) {
        if let Some(f) = self.fields.last_mut() {
            if !f.result {
                f.instr.push_str(s);
            }
        }
    }

    /// Feld beginnen. `complex` = Befehl folgt in `instrText`; sonst (`w:fldSimple`) beginnt das Ergebnis sofort.
    pub(super) fn begin_field(&mut self, instr: &str, attr: &Attr, complex: bool) {
        let depth = self.bufs.len();
        let start = (depth, self.bufs.last().map(|b| b.blocks.len()).unwrap_or(0));
        let mut f = FieldFrame { instr: instr.to_string(), attr: attr.clone(), start, ..Default::default() };
        if !complex {
            self.settle(&mut f);
            f.result = true;
        }
        if self.fields.len() < 64 {
            self.fields.push(f);
        } else {
            // zu tief verschachtelt: als einfacher Text behandeln
            f.result = true;
            self.fields.push(f);
        }
    }

    pub(super) fn end_field(&mut self, pb: &mut PB) {
        let Some(mut f) = self.fields.pop() else { return };
        if !f.settled {
            self.settle(&mut f);
        }
        if let Some((d, s, def)) = f.toc.take() {
            self.pending_secs.push((d, s, def));
        }
        // verschachtelt im Befehl eines äußeren Felds: nur eine Marke hinterlassen
        if let Some(p) = self.fields.last_mut() {
            if !p.result {
                let name = f.words().first().map(|w| w.to_ascii_uppercase()).unwrap_or_default();
                p.instr.push_str(&format!(" \u{2}{name}\u{2} "));
                return;
            }
        }
        if f.link.is_some() || f.kind == Kind::Pass {
            for r in std::mem::take(&mut f.runs) {
                self.push_run(pb, r);
            }
            return;
        }
        let text = visible(&f.runs);
        match self.convert(&f, &text) {
            Out::Inline(i) => self.push_inline(pb, i, &f.attr),
            Out::Text(t) => self.push_run(pb, Run::new(&t, f.attr.clone())),
            Out::Keep => {
                for r in std::mem::take(&mut f.runs) {
                    self.push_run(pb, r);
                }
            }
        }
    }

    /// Befehl ist vollständig: Art bestimmen (Link, Verzeichnis, umsetzbar oder Text behalten).
    fn settle(&mut self, f: &mut FieldFrame) {
        f.settled = true;
        let w = f.words();
        let cmd = w.first().map(|c| c.to_ascii_uppercase()).unwrap_or_default();
        let in_toc = self.fields.iter().any(|x| x.toc.is_some());
        match cmd.as_str() {
            "HYPERLINK" => {
                let mut url = first_arg(&w).unwrap_or_default();
                if let Some(a) = f.switch_arg("\\l") {
                    url = if url.is_empty() { format!("#{a}") } else { format!("{url}#{a}") };
                }
                if !url.is_empty() {
                    f.link = Some(url);
                }
                return;
            }
            "TOC" | "INDEX" | "BIBLIOGRAPHY" if !in_toc => {
                f.toc = Some((f.start.0, f.start.1, index_def(f, &cmd)));
                return;
            }
            _ => {}
        }
        if in_toc {
            return;
        }
        if !matches!(self.convert(f, ""), Out::Keep) {
            f.kind = Kind::Convert;
            f.capture = true;
        }
    }

    fn convert(&mut self, f: &FieldFrame, text: &str) -> Out {
        let w = f.words();
        let raw = f.instr.trim();
        if let Some(rest) = raw.strip_prefix('=') {
            return self.formula(rest);
        }
        let Some(cmd) = w.first().map(|c| c.to_ascii_uppercase()) else {
            return match &f.form {
                Some(c) => Out::Inline(Inline::Control(c.clone())),
                None => Out::Keep,
            };
        };
        let date_fmt = |f: &FieldFrame, def: &str| -> String {
            match f.switch_arg("\\@") {
                Some(s) if !s.is_empty() => fmt_from_word(&s),
                _ => def.to_string(),
            }
        };
        let fld = |x: Field| Out::Inline(Inline::Field(x));
        match cmd.as_str() {
            "PAGE" => fld(Field::PageNumber { offset: 0 }),
            "NUMPAGES" | "SECTIONPAGES" => fld(Field::PageCount),
            "DATE" => fld(Field::Date { fixed: None, fmt: date_fmt(f, "TT.MM.JJJJ") }),
            "TIME" => fld(Field::Time { fixed: None, fmt: date_fmt(f, "HH:MM") }),
            "SAVEDATE" => fld(Field::Info(Info::Modified)),
            "CREATEDATE" | "PRINTDATE" => fld(Field::Info(Info::Created)),
            "TITLE" => fld(Field::Info(Info::Title)),
            "SUBJECT" => fld(Field::Info(Info::Subject)),
            "KEYWORDS" => fld(Field::Info(Info::Keywords)),
            "COMMENTS" => fld(Field::Info(Info::Description)),
            "AUTHOR" | "LASTSAVEDBY" => fld(Field::Info(Info::Author)),
            "FILENAME" => fld(Field::Info(Info::FileName)),
            "NUMWORDS" => fld(Field::Stat(Stat::Words)),
            "NUMCHARS" => fld(Field::Stat(Stat::Chars)),
            "DOCPROPERTY" => match first_arg(&w).unwrap_or_default().to_ascii_lowercase().as_str() {
                "title" => fld(Field::Info(Info::Title)),
                "subject" => fld(Field::Info(Info::Subject)),
                "author" => fld(Field::Info(Info::Author)),
                "keywords" => fld(Field::Info(Info::Keywords)),
                "comments" => fld(Field::Info(Info::Description)),
                "paragraphs" => fld(Field::Stat(Stat::Paras)),
                "words" => fld(Field::Stat(Stat::Words)),
                "characters" | "charactersWithSpaces" => fld(Field::Stat(Stat::Chars)),
                "pages" => fld(Field::Stat(Stat::Pages)),
                _ => Out::Keep,
            },
            "REF" | "PAGEREF" | "NOTEREF" => {
                let Some(bm) = first_arg(&w) else { return Out::Keep };
                if cmd == "REF" && self.vars.contains(&bm) {
                    return fld(Field::GetVar { name: bm, fmt: String::new() });
                }
                let show = if cmd == "PAGEREF" {
                    if f.switch("\\#") { RefShow::Page } else { RefShow::PageStyle }
                } else if cmd == "NOTEREF" || f.switch("\\r") {
                    RefShow::Number
                } else if f.switch("\\n") {
                    RefShow::NumberNoContext
                } else if f.switch("\\w") {
                    RefShow::NumberFull
                } else if f.switch("\\p") {
                    RefShow::AboveBelow
                } else {
                    RefShow::Text
                };
                fld(Field::Ref { target: RefTarget::Bookmark(bm), show })
            }
            "SEQ" => match first_arg(&w) {
                Some(cat) => fld(Field::Seq { cat }),
                None => Out::Keep,
            },
            "MERGEFIELD" => match first_arg(&w) {
                Some(name) => fld(Field::Merge { name }),
                None => Out::Keep,
            },
            "STYLEREF" => {
                let name = first_arg(&w).unwrap_or_default();
                let digits: String = name.chars().filter(|c| c.is_ascii_digit()).collect();
                let level = digits.parse::<u8>().unwrap_or(1).clamp(1, 9);
                let show = if f.switch("\\n") || f.switch("\\r") || f.switch("\\w") { ChapterShow::Number } else { ChapterShow::Name };
                fld(Field::Chapter { level, show })
            }
            "XE" => {
                let t = first_arg(&w).unwrap_or_default();
                let parts: Vec<String> = t.split(':').map(|x| x.trim().to_string()).collect();
                let (key, key2, entry) = match parts.as_slice() {
                    [k, k2, e, ..] => (k.clone(), k2.clone(), e.clone()),
                    [k, e] => (k.clone(), String::new(), e.clone()),
                    _ => (String::new(), String::new(), t.clone()),
                };
                Out::Inline(Inline::IndexMark { entry, key, index: String::new(), level: 0, key2, main: f.switch("\\b") })
            }
            "TC" => {
                let level = f.switch_arg("\\l").and_then(|l| l.parse::<u8>().ok()).unwrap_or(1).clamp(1, 9) - 1;
                Out::Inline(Inline::IndexMark { entry: first_arg(&w).unwrap_or_default(), key: String::new(), index: "toc".into(), level, key2: String::new(), main: false })
            }
            "CITATION" => {
                let key = first_arg(&w).unwrap_or_default();
                match self.doc.sources.iter().find(|s| s.key == key) {
                    Some(s) => fld(Field::Cite { source: s.id }),
                    None => Out::Keep,
                }
            }
            "SET" => {
                let name = first_arg(&w).unwrap_or_default();
                let value = w.iter().skip(2).find(|x| !x.starts_with('\\')).cloned().unwrap_or_default();
                if name.is_empty() {
                    return Out::Keep;
                }
                self.vars.insert(name.clone());
                fld(Field::SetVar { name, value, show: false, fmt: String::new() })
            }
            "FILLIN" | "ASK" => {
                let args: Vec<&String> = w.iter().skip(1).filter(|x| !x.starts_with('\\')).collect();
                let hint = if cmd == "ASK" { args.get(1) } else { args.first() }.map(|s| s.to_string()).unwrap_or_default();
                let default = f.switch_arg("\\d").unwrap_or_else(|| text.to_string());
                fld(Field::Input { hint, text: default, var: String::new() })
            }
            "MACROBUTTON" => {
                if w.get(1).is_some_and(|m| m.eq_ignore_ascii_case("NoMacro")) {
                    let hint = if text.is_empty() { w.iter().skip(2).cloned().collect::<Vec<_>>().join(" ") } else { text.to_string() };
                    fld(Field::Placeholder { hint, kind: PlaceholderKind::Text })
                } else {
                    Out::Keep
                }
            }
            "SYMBOL" => {
                let n = first_arg(&w).unwrap_or_default();
                let code = n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")).map(|h| u32::from_str_radix(h, 16).ok()).unwrap_or_else(|| n.parse::<u32>().ok());
                match code.and_then(char::from_u32) {
                    Some(c) => Out::Text(sym_text(f.switch_arg("\\f").unwrap_or_default().as_str(), c)),
                    None => Out::Keep,
                }
            }
            "FORMTEXT" | "FORMCHECKBOX" | "FORMDROPDOWN" => match &f.form {
                Some(c) => {
                    let mut c = c.clone();
                    if c.kind == ControlKind::Text && !text.is_empty() && !text.chars().all(|x| x == '_' || x == '\u{2002}' || x.is_whitespace()) {
                        c.value = text.to_string();
                    }
                    Out::Inline(Inline::Control(c))
                }
                None => Out::Keep,
            },
            _ => Out::Keep,
        }
    }

    /// `= …`: Tabellenformel oder `{ = {PAGE} + n }`.
    fn formula(&mut self, rest: &str) -> Out {
        let mut e = rest.trim();
        for sw in [" \\#", " \\*", " \\@"] {
            if let Some(i) = e.find(sw) {
                e = e[..i].trim();
            }
        }
        if let Some(r) = e.strip_prefix("\u{2}PAGE\u{2}") {
            let r = r.trim();
            let (sign, num) = match r.chars().next() {
                Some('+') => (1, &r[1..]),
                Some('-') => (-1, &r[1..]),
                _ => (0, ""),
            };
            if let Ok(n) = num.trim().parse::<i32>() {
                return Out::Inline(Inline::Field(Field::PageNumber { offset: sign * n }));
            }
            if r.is_empty() {
                return Out::Inline(Inline::Field(Field::PageNumber { offset: 0 }));
            }
        }
        if e.is_empty() || e.contains('\u{2}') {
            return Out::Keep;
        }
        Out::Inline(Inline::Field(Field::Formula { expr: formula_from_word(e), fmt: String::new() }))
    }
}

fn sym_text(font: &str, c: char) -> String {
    let _ = font;
    let c = if (0xF000..=0xF0FF).contains(&(c as u32)) { '•' } else { c };
    c.to_string()
}

/// Legacy-Formularfeld aus `w:ffData`.
fn form_of(ff: N) -> Control {
    let mut c = Control { name: ch(ff, "name").and_then(|n| wa(n, "val")).unwrap_or("").to_string(), legacy: true, ..Default::default() };
    if let Some(cb) = ch(ff, "checkBox") {
        c.kind = ControlKind::Check;
        let on = ch(cb, "checked").map(|x| wa(x, "val").map(|v| truthy(Some(v))).unwrap_or(true)).or_else(|| ch(cb, "default").map(|x| wa(x, "val").map(|v| truthy(Some(v))).unwrap_or(true))).unwrap_or(false);
        c.value = if on { "1".into() } else { "0".into() };
    } else if let Some(dd) = ch(ff, "ddList") {
        c.kind = ControlKind::List;
        c.items = dd.children().filter(|x| x.is_element() && x.tag_name().name() == "listEntry").filter_map(|x| wa(x, "val")).map(String::from).collect();
        let sel = ch(dd, "result").and_then(|x| wa(x, "val")).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        c.value = c.items.get(sel).cloned().unwrap_or_default();
    } else if let Some(t) = ch(ff, "textInput") {
        c.kind = ControlKind::Text;
        c.value = ch(t, "default").and_then(|x| wa(x, "val")).unwrap_or("").to_string();
    }
    c
}

/// Verzeichnisdefinition aus `TOC`/`INDEX`/`BIBLIOGRAPHY` samt Schaltern.
fn index_def(f: &FieldFrame, cmd: &str) -> IndexDef {
    let mut d = IndexDef::default();
    match cmd {
        "INDEX" => {
            d.kind = IndexKind::Alphabetical;
            d.title = "Stichwortverzeichnis".into();
            d.from_outline = false;
            d.from_marks = true;
        }
        "BIBLIOGRAPHY" => {
            d.kind = IndexKind::Bibliography;
            d.title = "Literaturverzeichnis".into();
            d.from_outline = false;
            d.from_marks = false;
        }
        _ => {
            if let Some(cat) = f.switch_arg("\\c") {
                let low = cat.to_lowercase();
                d.kind = if low.contains("tabelle") || low.contains("table") { IndexKind::Tables } else { IndexKind::Figures };
                d.title = if d.kind == IndexKind::Tables { "Tabellenverzeichnis".into() } else { "Abbildungsverzeichnis".into() };
                d.cat = cat;
                d.from_outline = false;
                d.from_marks = false;
            }
        }
    }
    if cmd == "TOC" && d.kind == IndexKind::Toc {
        if let Some(o) = f.switch_arg("\\o") {
            d.levels = o.split(['-', ',', ';']).filter_map(|x| x.trim().parse::<u8>().ok()).max().unwrap_or(9).clamp(1, 10);
            d.from_outline = true;
        } else if f.switch("\\u") {
            d.from_outline = true;
        } else {
            d.from_outline = false;
        }
        d.from_marks = f.switch("\\f");
        if let Some(t) = f.switch_arg("\\t") {
            let parts: Vec<&str> = t.split([',', ';']).collect();
            for pair in parts.chunks(2) {
                if let [name, lvl] = pair {
                    if let Ok(l) = lvl.trim().parse::<u8>() {
                        d.from_styles.push((name.trim().to_string(), l));
                    }
                }
            }
        }
        if !d.from_outline && !d.from_marks && d.from_styles.is_empty() {
            d.from_outline = true;
        }
    }
    d.page_numbers = !f.switch("\\n");
    d.links = f.switch("\\h");
    d
}
