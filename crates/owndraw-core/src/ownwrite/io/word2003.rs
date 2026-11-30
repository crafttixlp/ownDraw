//! Word-2003-XML (WordprocessingML 2003, eine XML-Datei mit `<w:wordDocument>`) lesen und schreiben.
//!
//! Das Format ist ein Vorläufer von `.docx`: dieselben Elemente (`w:p`, `w:r`, `w:tbl` …) in einem anderen Namensraum,
//! aber alles in einer Datei – Bilder als Base64 (`w:binData`), Fußnoten direkt im Text (`w:footnote`), Kopf-/Fußzeilen
//! im Abschnitt (`w:hdr`/`w:ftr`), Listen in `w:lists`, Hyperlinks als `w:hlink`, Textmarken als `aml:annotation`.
//!
//! Lesen: die Datei wird in ein `.docx`-Paket umgebaut und von [`super::docx::import`] gelesen. Schreiben: das
//! `.docx`-Paket von [`super::docx::export`] wird in die eine Datei zurückverwandelt. So gelten alle Formatierungen beider
//! Richtungen gleichermaßen.

use super::text::{b64_dec, b64_enc};
use super::Images;
use crate::ownwrite::model::Doc;
use roxmltree::Node;
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

const W03: &str = "http://schemas.microsoft.com/office/word/2003/wordml";
const W06: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const WX: &str = "http://schemas.microsoft.com/office/word/2003/auxHint";
const AML: &str = "http://schemas.microsoft.com/aml/2001/core";
const VML: &str = "urn:schemas-microsoft-com:vml";
const O: &str = "urn:schemas-microsoft-com:office:office";
const W10: &str = "urn:schemas-microsoft-com:office:word";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XMLNS: &str = "http://www.w3.org/XML/1998/namespace";
const WP: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => o.push(c),
        }
    }
    o
}

/// Ist der Text eine Word-2003-XML-Datei?
pub fn is_word2003(text: &str) -> bool {
    let head: String = text.chars().take(4000).collect();
    head.contains("<w:wordDocument") || head.contains(W03) && head.contains("wordDocument")
}

fn prefix(uri: &str, out03: bool) -> Option<&'static str> {
    Some(match uri {
        W03 | W06 => "w",
        VML => "v",
        O => "o",
        W10 => "w10",
        R if !out03 => "r",
        AML if out03 => "aml",
        "" => "",
        _ => return None,
    })
}

fn kebab_to_camel(s: &str) -> String {
    match s {
        "fareast" => return "eastAsia".into(),
        "first-line" => return "firstLine".into(),
        _ => {}
    }
    let mut o = String::new();
    let mut up = false;
    for c in s.chars() {
        if c == '-' {
            up = true;
        } else if up {
            o.extend(c.to_uppercase());
            up = false;
        } else {
            o.push(c);
        }
    }
    o
}

fn camel_to_03(s: &str) -> String {
    match s {
        "firstLine" => "first-line".into(),
        "hAnsi" => "h-ansi".into(),
        "eastAsia" => "fareast".into(),
        _ => s.into(),
    }
}

/// Attribute als Text (ohne Namensraumdeklarationen).
fn attrs(n: Node, out03: bool, rename: &dyn Fn(&str) -> String) -> String {
    let mut s = String::new();
    for a in n.attributes() {
        let ns = a.namespace().unwrap_or("");
        let p = if ns == XMLNS { Some("xml") } else { prefix(ns, out03) };
        let Some(p) = p else { continue };
        let name = if ns == W03 || ns == W06 { rename(a.name()) } else { a.name().to_string() };
        if p.is_empty() {
            s.push_str(&format!(" {}=\"{}\"", name, esc(a.value())));
        } else {
            s.push_str(&format!(" {p}:{}=\"{}\"", name, esc(a.value())));
        }
    }
    s
}

fn wattr<'a>(n: Node<'a, 'a>, k: &str) -> Option<&'a str> {
    n.attribute((W03, k)).or_else(|| n.attribute((W06, k))).or_else(|| n.attribute(k))
}

fn is_w(n: Node, name: &str) -> bool {
    n.is_element() && n.tag_name().name() == name && matches!(n.tag_name().namespace(), Some(W03) | Some(W06))
}

// ---------------------------------------------------------------- Lesen (2003 → docx)

struct ToDocx {
    rels: Vec<(String, String, String, bool)>,
    media: BTreeMap<String, Vec<u8>>,
    bin: BTreeMap<String, Vec<u8>>,
    footnotes: Vec<String>,
    endnotes: Vec<String>,
    headers: Vec<(String, String, bool)>,
}

impl ToDocx {
    fn rel(&mut self, ty: &str, target: &str, ext: bool) -> String {
        let id = format!("rId{}", self.rels.len() + 100);
        self.rels.push((id.clone(), ty.into(), target.into(), ext));
        id
    }

    fn children(&mut self, n: Node, o: &mut String) {
        for c in n.children() {
            self.node(c, o);
        }
    }

    fn node(&mut self, n: Node, o: &mut String) {
        if n.is_text() {
            o.push_str(&esc(n.text().unwrap_or("")));
            return;
        }
        if !n.is_element() {
            return;
        }
        let ns = n.tag_name().namespace().unwrap_or("");
        let name = n.tag_name().name();
        if ns == WX {
            // Hilfselemente (Abschnitte, Unterabschnitte): nur der Inhalt zählt
            if !matches!(name, "font" | "sym" | "pBdrGroup" | "borders") || name == "pBdrGroup" {
                self.children(n, o);
            }
            return;
        }
        if ns == AML {
            if name == "annotation" {
                let ty = wattr(n, "type").unwrap_or("");
                let id = n.attribute((AML, "id")).unwrap_or("0");
                if ty == "Word.Bookmark.Start" {
                    o.push_str(&format!("<w:bookmarkStart w:id=\"{}\" w:name=\"{}\"/>", esc(id), esc(wattr(n, "name").unwrap_or(""))));
                } else if ty == "Word.Bookmark.End" {
                    o.push_str(&format!("<w:bookmarkEnd w:id=\"{}\"/>", esc(id)));
                } else if ty == "Word.Insertion" {
                    // Änderung angenommen: Inhalt übernehmen
                    if let Some(c) = n.children().find(|c| c.is_element() && c.tag_name().name() == "content") {
                        self.children(c, o);
                    }
                }
            }
            return;
        }
        if ns == W03 {
            match name {
                "binData" => return,
                "hlink" => {
                    let open = if let Some(d) = wattr(n, "dest") {
                        let id = self.rel("hyperlink", d, true);
                        format!("<w:hyperlink r:id=\"{id}\">")
                    } else {
                        format!("<w:hyperlink w:anchor=\"{}\">", esc(wattr(n, "bookmark").unwrap_or("")))
                    };
                    o.push_str(&open);
                    self.children(n, o);
                    o.push_str("</w:hyperlink>");
                    return;
                }
                "listPr" => {
                    o.push_str("<w:numPr>");
                    for c in n.children().filter(|c| c.is_element()) {
                        match c.tag_name().name() {
                            "ilvl" => o.push_str(&format!("<w:ilvl w:val=\"{}\"/>", esc(wattr(c, "val").unwrap_or("0")))),
                            "ilfo" => o.push_str(&format!("<w:numId w:val=\"{}\"/>", esc(wattr(c, "val").unwrap_or("0")))),
                            _ => {}
                        }
                    }
                    o.push_str("</w:numPr>");
                    return;
                }
                "footnote" | "endnote" => {
                    let mut inner = String::new();
                    self.children(n, &mut inner);
                    let end = name == "endnote";
                    let list = if end { &mut self.endnotes } else { &mut self.footnotes };
                    list.push(inner);
                    let id = list.len();
                    o.push_str(&format!("<w:{}Reference w:id=\"{id}\"/>", if end { "endnote" } else { "footnote" }));
                    return;
                }
                "hdr" | "ftr" => {
                    let mut inner = String::new();
                    self.children(n, &mut inner);
                    let ty = match wattr(n, "type").unwrap_or("odd") {
                        "even" => "even",
                        "first" => "first",
                        _ => "default",
                    };
                    let f = name == "ftr";
                    let file = format!("{}{}.xml", if f { "footer" } else { "header" }, self.headers.len() + 1);
                    self.headers.push((file.clone(), inner, f));
                    let id = self.rel(if f { "footer" } else { "header" }, &file, false);
                    o.push_str(&format!("<w:{}Reference w:type=\"{ty}\" r:id=\"{id}\"/>", if f { "footer" } else { "header" }));
                    return;
                }
                "vmerge" | "hmerge" => {
                    o.push_str(&format!("<w:{}Merge{}/>", &name[..1], wattr(n, "val").map(|v| format!(" w:val=\"{}\"", esc(v))).unwrap_or_default()));
                    return;
                }
                "nfc" => {
                    let f = match wattr(n, "val").unwrap_or("0") {
                        "1" => "upperRoman",
                        "2" => "lowerRoman",
                        "3" => "upperLetter",
                        "4" => "lowerLetter",
                        "23" => "bullet",
                        "255" => "none",
                        _ => "decimal",
                    };
                    o.push_str(&format!("<w:numFmt w:val=\"{f}\"/>"));
                    return;
                }
                _ => {}
            }
        }
        if ns == VML && name == "imagedata" {
            let src = n.attribute("src").unwrap_or("");
            let mut a = attrs(n, false, &|s| s.to_string());
            if let Some(b) = self.bin.get(src).cloned() {
                let file = format!("media/{}", src.rsplit('/').next().unwrap_or("bild.png").replace(':', "_"));
                self.media.insert(file.clone(), b);
                let id = self.rel("image", &file, false);
                a = a.replace(&format!(" src=\"{}\"", esc(src)), "");
                a.push_str(&format!(" r:id=\"{id}\""));
            }
            o.push_str(&format!("<v:imagedata{a}/>"));
            return;
        }
        let Some(p) = prefix(ns, false) else { return };
        let tag = if p.is_empty() { name.to_string() } else { format!("{p}:{name}") };
        o.push_str(&format!("<{tag}{}", attrs(n, false, &kebab_to_camel)));
        if n.children().next().is_none() {
            o.push_str("/>");
            return;
        }
        o.push('>');
        self.children(n, o);
        o.push_str(&format!("</{tag}>"));
    }
}

const NSDECL: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:w10=\"urn:schemas-microsoft-com:office:word\"";

/// Baut aus Word-2003-XML ein `.docx`-Paket.
fn to_docx(text: &str) -> Result<Vec<u8>, String> {
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let d = roxmltree::Document::parse_with_options(text, opt).map_err(|e| format!("Die Word-2003-XML-Datei ist fehlerhaft: {e}"))?;
    let root = d.root_element();
    if root.tag_name().name() != "wordDocument" {
        return Err("Das ist keine Word-2003-XML-Datei.".into());
    }
    let mut t = ToDocx { rels: Vec::new(), media: BTreeMap::new(), bin: BTreeMap::new(), footnotes: Vec::new(), endnotes: Vec::new(), headers: Vec::new() };
    for b in d.descendants().filter(|n| is_w(*n, "binData")) {
        if let (Some(name), Some(data)) = (wattr(b, "name"), b.text().and_then(b64_dec)) {
            t.bin.insert(name.to_string(), data);
        }
    }
    let mut body = String::new();
    if let Some(b) = root.children().find(|n| is_w(*n, "body")) {
        t.node(b, &mut body);
    }
    let mut styles = String::new();
    if let Some(s) = root.children().find(|n| is_w(*n, "styles")) {
        t.node(s, &mut styles);
    }
    // Listen
    let mut numbering = String::new();
    if let Some(l) = root.children().find(|n| is_w(*n, "lists")) {
        numbering.push_str(&format!("<w:numbering {NSDECL}>"));
        for c in l.children().filter(|c| c.is_element()) {
            if is_w(c, "listDef") {
                numbering.push_str(&format!("<w:abstractNum w:abstractNumId=\"{}\">", esc(wattr(c, "listDefId").unwrap_or("0"))));
                for lv in c.children().filter(|x| is_w(*x, "lvl")) {
                    t.node(lv, &mut numbering);
                }
                numbering.push_str("</w:abstractNum>");
            }
        }
        for c in l.children().filter(|c| is_w(*c, "list")) {
            let ilst = c.children().find(|x| is_w(*x, "ilst")).and_then(|x| wattr(x, "val")).unwrap_or("0");
            numbering.push_str(&format!("<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{}\"/></w:num>", esc(wattr(c, "ilfo").unwrap_or("0")), esc(ilst)));
        }
        numbering.push_str("</w:numbering>");
    }
    // Eigenschaften
    let prop = |k: &str| d.descendants().find(|n| n.tag_name().namespace() == Some(O) && n.tag_name().name() == k).and_then(|n| n.text()).unwrap_or("").to_string();
    let core = format!(
        "<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title><dc:subject>{}</dc:subject><dc:creator>{}</dc:creator><cp:keywords>{}</cp:keywords><dc:description>{}</dc:description></cp:coreProperties>",
        esc(&prop("Title")),
        esc(&prop("Subject")),
        esc(&prop("Author")),
        esc(&prop("Keywords")),
        esc(&prop("Description"))
    );
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |n: &str, b: &[u8]| -> Result<(), String> {
        z.start_file(n, opt).map_err(|e| e.to_string())?;
        z.write_all(b).map_err(|e| e.to_string())
    };
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    put("[Content_Types].xml", format!("{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/></Types>").as_bytes())?;
    put("_rels/.rels", format!("{xml}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>").as_bytes())?;
    put("docProps/core.xml", format!("{xml}{core}").as_bytes())?;
    // Der Körper ist als <w:body …> serialisiert; Namensräume an die Wurzel
    put("word/document.xml", format!("{xml}<w:document {NSDECL}>{body}</w:document>").as_bytes())?;
    let mut rels = String::from("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    if !styles.is_empty() {
        put("word/styles.xml", format!("{xml}{}", styles.replacen("<w:styles", &format!("<w:styles {NSDECL}"), 1)).as_bytes())?;
        rels.push_str("<Relationship Id=\"rIdS\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>");
    }
    if !numbering.is_empty() {
        put("word/numbering.xml", format!("{xml}{numbering}").as_bytes())?;
        rels.push_str("<Relationship Id=\"rIdN\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>");
    }
    for (kind, list) in [("footnote", &t.footnotes), ("endnote", &t.endnotes)] {
        if list.is_empty() {
            continue;
        }
        let mut s = format!("{xml}<w:{kind}s {NSDECL}><w:{kind} w:type=\"separator\" w:id=\"-1\"><w:p/></w:{kind}><w:{kind} w:type=\"continuationSeparator\" w:id=\"0\"><w:p/></w:{kind}>");
        for (i, f) in list.iter().enumerate() {
            s.push_str(&format!("<w:{kind} w:id=\"{}\">{f}</w:{kind}>", i + 1));
        }
        s.push_str(&format!("</w:{kind}s>"));
        put(&format!("word/{kind}s.xml"), s.as_bytes())?;
        rels.push_str(&format!("<Relationship Id=\"rId{kind}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}s\" Target=\"{kind}s.xml\"/>"));
    }
    for (file, inner, f) in &t.headers {
        let tag = if *f { "ftr" } else { "hdr" };
        put(&format!("word/{file}"), format!("{xml}<w:{tag} {NSDECL}>{inner}</w:{tag}>").as_bytes())?;
    }
    for (n, b) in &t.media {
        put(&format!("word/{n}"), b)?;
    }
    for (id, ty, target, ext) in &t.rels {
        rels.push_str(&format!("<Relationship Id=\"{id}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{ty}\" Target=\"{}\"{}/>", esc(target), if *ext { " TargetMode=\"External\"" } else { "" }));
    }
    rels.push_str("</Relationships>");
    put("word/_rels/document.xml.rels", format!("{xml}{rels}").as_bytes())?;
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Liest eine Word-2003-XML-Datei.
pub fn import(text: &str) -> Result<(Doc, Images), String> {
    let pkg = to_docx(text)?;
    super::docx::import(&pkg)
}

// ---------------------------------------------------------------- Schreiben (docx → 2003)

struct To03<'a> {
    files: &'a BTreeMap<String, Vec<u8>>,
    rels: BTreeMap<String, (String, String)>,
    foot: BTreeMap<String, String>,
    end: BTreeMap<String, String>,
    n_img: usize,
}

fn rels_of(files: &BTreeMap<String, Vec<u8>>, part: &str) -> BTreeMap<String, (String, String)> {
    let (dir, file) = part.rsplit_once('/').unwrap_or(("", part));
    let path = format!("{dir}/_rels/{file}.rels");
    let mut m = BTreeMap::new();
    if let Some(b) = files.get(&path) {
        let s = String::from_utf8_lossy(b);
        if let Ok(d) = roxmltree::Document::parse(&s) {
            for r in d.descendants().filter(|n| n.tag_name().name() == "Relationship") {
                let target = r.attribute("Target").unwrap_or("");
                let full = if r.attribute("TargetMode") == Some("External") || target.starts_with('/') { target.trim_start_matches('/').to_string() } else { format!("{dir}/{target}") };
                m.insert(r.attribute("Id").unwrap_or("").to_string(), (r.attribute("Type").unwrap_or("").rsplit('/').next().unwrap_or("").to_string(), if r.attribute("TargetMode") == Some("External") { target.to_string() } else { full }));
            }
        }
    }
    m
}

impl To03<'_> {
    fn children(&mut self, n: Node, o: &mut String) {
        for c in n.children() {
            self.node(c, o);
        }
    }

    fn part_body(&mut self, part: &str, root_name: &str) -> String {
        let Some(b) = self.files.get(part) else { return String::new() };
        let s = String::from_utf8_lossy(b).into_owned();
        let Ok(d) = roxmltree::Document::parse(&s) else { return String::new() };
        let saved = std::mem::replace(&mut self.rels, rels_of(self.files, part));
        let mut o = String::new();
        let r = d.root_element();
        if r.tag_name().name() == root_name {
            self.children(r, &mut o);
        }
        self.rels = saved;
        o
    }

    fn drawing(&mut self, n: Node, o: &mut String) {
        let ext = n.descendants().find(|x| x.tag_name().namespace() == Some(WP) && x.tag_name().name() == "extent");
        let (w, h) = ext.map(|e| (e.attribute("cx").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 12700.0, e.attribute("cy").and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 12700.0)).unwrap_or((100.0, 100.0));
        let alt = n.descendants().find(|x| x.tag_name().name() == "docPr").and_then(|x| x.attribute("descr")).unwrap_or("");
        let Some(rid) = n.descendants().find(|x| x.tag_name().namespace() == Some(A) && x.tag_name().name() == "blip").and_then(|b| b.attribute((R, "embed"))) else { return };
        let Some((_, target)) = self.rels.get(rid) else { return };
        let Some(bytes) = self.files.get(target) else { return };
        self.n_img += 1;
        let ext = target.rsplit('.').next().unwrap_or("png");
        let name = format!("wordml://{:08}.{ext}", self.n_img);
        o.push_str(&format!(
            "<w:pict><w:binData w:name=\"{name}\">{}</w:binData><v:shape id=\"_x0000_i{}\" type=\"#_x0000_t75\" style=\"width:{:.2}pt;height:{:.2}pt\" alt=\"{}\"><v:imagedata src=\"{name}\" o:title=\"\"/></v:shape></w:pict>",
            b64_enc(bytes),
            1024 + self.n_img,
            w,
            h,
            esc(alt)
        ));
    }

    fn node(&mut self, n: Node, o: &mut String) {
        if n.is_text() {
            o.push_str(&esc(n.text().unwrap_or("")));
            return;
        }
        if !n.is_element() {
            return;
        }
        let ns = n.tag_name().namespace().unwrap_or("");
        let name = n.tag_name().name();
        if ns == MC && name == "AlternateContent" {
            if let Some(f) = n.children().find(|c| c.tag_name().name() == "Fallback") {
                self.children(f, o);
            }
            return;
        }
        if ns == W06 {
            match name {
                "drawing" => return self.drawing(n, o),
                "hyperlink" => {
                    let a = if let Some(rid) = n.attribute((R, "id")) {
                        format!(" w:dest=\"{}\"", esc(&self.rels.get(rid).map(|r| r.1.clone()).unwrap_or_default()))
                    } else {
                        format!(" w:bookmark=\"{}\"", esc(wattr(n, "anchor").unwrap_or("")))
                    };
                    o.push_str(&format!("<w:hlink{a}>"));
                    self.children(n, o);
                    o.push_str("</w:hlink>");
                    return;
                }
                "numPr" => {
                    o.push_str("<w:listPr>");
                    for c in n.children().filter(|c| c.is_element()) {
                        match c.tag_name().name() {
                            "ilvl" => o.push_str(&format!("<w:ilvl w:val=\"{}\"/>", esc(wattr(c, "val").unwrap_or("0")))),
                            "numId" => o.push_str(&format!("<w:ilfo w:val=\"{}\"/>", esc(wattr(c, "val").unwrap_or("0")))),
                            _ => {}
                        }
                    }
                    o.push_str("</w:listPr>");
                    return;
                }
                "footnoteReference" | "endnoteReference" => {
                    let id = wattr(n, "id").unwrap_or("");
                    let (tag, map) = if name.starts_with("foot") { ("footnote", &self.foot) } else { ("endnote", &self.end) };
                    let inner = map.get(id).cloned().unwrap_or_default();
                    o.push_str(&format!("<w:{tag}>{inner}</w:{tag}>"));
                    return;
                }
                "headerReference" | "footerReference" => {
                    let f = name.starts_with("footer");
                    let ty = match wattr(n, "type").unwrap_or("default") {
                        "even" => "even",
                        "first" => "first",
                        _ => "odd",
                    };
                    let target = n.attribute((R, "id")).and_then(|r| self.rels.get(r)).map(|r| r.1.clone()).unwrap_or_default();
                    let inner = self.part_body(&target, if f { "ftr" } else { "hdr" });
                    let tag = if f { "ftr" } else { "hdr" };
                    o.push_str(&format!("<w:{tag} w:type=\"{ty}\">{inner}</w:{tag}>"));
                    return;
                }
                "bookmarkStart" => {
                    o.push_str(&format!("<aml:annotation aml:id=\"{}\" w:type=\"Word.Bookmark.Start\" w:name=\"{}\"/>", esc(wattr(n, "id").unwrap_or("0")), esc(wattr(n, "name").unwrap_or(""))));
                    return;
                }
                "bookmarkEnd" => {
                    o.push_str(&format!("<aml:annotation aml:id=\"{}\" w:type=\"Word.Bookmark.End\"/>", esc(wattr(n, "id").unwrap_or("0"))));
                    return;
                }
                "vMerge" | "hMerge" => {
                    o.push_str(&format!("<w:{}merge{}/>", &name[..1], wattr(n, "val").map(|v| format!(" w:val=\"{}\"", esc(v))).unwrap_or_default()));
                    return;
                }
                "numFmt" => {
                    let v = match wattr(n, "val").unwrap_or("decimal") {
                        "upperRoman" => "1",
                        "lowerRoman" => "2",
                        "upperLetter" => "3",
                        "lowerLetter" => "4",
                        "bullet" => "23",
                        "none" => "255",
                        _ => "0",
                    };
                    o.push_str(&format!("<w:nfc w:val=\"{v}\"/>"));
                    return;
                }
                // Änderungen als angenommen, Kommentare und Inhaltssteuerelemente ohne Hülle
                "del" | "commentRangeStart" | "commentRangeEnd" | "commentReference" | "proofErr" | "lastRenderedPageBreak" | "sdtPr" | "sdtEndPr" | "moveFrom" => return,
                "ins" | "sdt" | "sdtContent" | "smartTag" | "customXml" | "moveTo" => return self.children(n, o),
                _ => {}
            }
        }
        let Some(p) = prefix(ns, true) else { return };
        if ns == R {
            return;
        }
        let tag = if p.is_empty() { name.to_string() } else { format!("{p}:{name}") };
        o.push_str(&format!("<{tag}{}", attrs(n, true, &camel_to_03)));
        if n.children().next().is_none() {
            o.push_str("/>");
            return;
        }
        o.push('>');
        self.children(n, o);
        o.push_str(&format!("</{tag}>"));
    }
}

/// Schreibt das Dokument als Word-2003-XML.
pub fn export(doc: &Doc, imgs: &Images) -> Result<String, String> {
    let pkg = super::docx::export(doc, imgs)?;
    let mut z = zip::ZipArchive::new(Cursor::new(&pkg[..])).map_err(|e| e.to_string())?;
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        let mut v = Vec::new();
        e.read_to_end(&mut v).map_err(|e| e.to_string())?;
        files.insert(e.name().map(|n| n.to_string()).unwrap_or_default(), v);
    }
    let mut t = To03 { files: &files, rels: rels_of(&files, "word/document.xml"), foot: BTreeMap::new(), end: BTreeMap::new(), n_img: 0 };
    // Noten vorab
    for (part, root, is_foot) in [("word/footnotes.xml", "footnotes", true), ("word/endnotes.xml", "endnotes", false)] {
        let Some(b) = files.get(part) else { continue };
        let s = String::from_utf8_lossy(b).into_owned();
        let Ok(d) = roxmltree::Document::parse(&s) else { continue };
        let saved = std::mem::replace(&mut t.rels, rels_of(&files, part));
        if d.root_element().tag_name().name() == root {
            for f in d.root_element().children().filter(|c| c.is_element()) {
                if wattr(f, "type").is_some_and(|v| v != "normal") {
                    continue;
                }
                let mut inner = String::new();
                t.children(f, &mut inner);
                let id = wattr(f, "id").unwrap_or("").to_string();
                if is_foot {
                    t.foot.insert(id, inner);
                } else {
                    t.end.insert(id, inner);
                }
            }
        }
        t.rels = saved;
    }
    let body = t.part_body("word/document.xml", "document");
    let styles = files.get("word/styles.xml").map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default();
    let mut st = String::new();
    if let Ok(d) = roxmltree::Document::parse(&styles) {
        t.node(d.root_element(), &mut st);
    }
    // Listen
    let mut lists = String::new();
    if let Some(b) = files.get("word/numbering.xml") {
        let s = String::from_utf8_lossy(b).into_owned();
        if let Ok(d) = roxmltree::Document::parse(&s) {
            lists.push_str("<w:lists>");
            for a in d.root_element().children().filter(|c| is_w(*c, "abstractNum")) {
                lists.push_str(&format!("<w:listDef w:listDefId=\"{}\">", esc(wattr(a, "abstractNumId").unwrap_or("0"))));
                for lv in a.children().filter(|c| is_w(*c, "lvl")) {
                    t.node(lv, &mut lists);
                }
                lists.push_str("</w:listDef>");
            }
            for nn in d.root_element().children().filter(|c| is_w(*c, "num")) {
                let abs = nn.children().find(|c| is_w(*c, "abstractNumId")).and_then(|c| wattr(c, "val")).unwrap_or("0");
                lists.push_str(&format!("<w:list w:ilfo=\"{}\"><w:ilst w:val=\"{}\"/></w:list>", esc(wattr(nn, "numId").unwrap_or("0")), esc(abs)));
            }
            lists.push_str("</w:lists>");
        }
    }
    let m = &doc.meta;
    let props = format!(
        "<o:DocumentProperties><o:Title>{}</o:Title><o:Subject>{}</o:Subject><o:Author>{}</o:Author><o:Keywords>{}</o:Keywords><o:Description>{}</o:Description></o:DocumentProperties>",
        esc(&m.title),
        esc(&m.subject),
        esc(&m.author),
        esc(&m.keywords),
        esc(&m.description)
    );
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<?mso-application progid=\"Word.Document\"?>\n<w:wordDocument xmlns:w=\"{W03}\" xmlns:v=\"{VML}\" xmlns:o=\"{O}\" xmlns:w10=\"{W10}\" xmlns:wx=\"{WX}\" xmlns:aml=\"{AML}\" xml:space=\"preserve\">{props}{lists}{st}{body}</w:wordDocument>\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, para_with, rich_doc};

    #[test]
    fn word2003_rundreise() {
        let (d, imgs) = rich_doc();
        let x = export(&d, &imgs).unwrap();
        assert!(is_word2003(&x));
        assert!(x.contains("<w:body>") && x.contains("w:wordDocument"));
        assert!(roxmltree::Document::parse(&x).is_ok(), "gültiges XML");
        let (d2, imgs2) = import(&x).unwrap();
        let (a, b) = (all_text(&d), all_text(&d2));
        for w in a.split_whitespace().filter(|w| w.len() > 3).take(30) {
            assert!(b.contains(w), "„{w}“ fehlt nach der Rundreise:\n{b}");
        }
        assert_eq!(imgs2.len(), imgs.len(), "Bilder bleiben erhalten");
    }

    #[test]
    fn word2003_von_hand() {
        let x = r#"<?xml version="1.0" encoding="UTF-8"?><?mso-application progid="Word.Document"?>
<w:wordDocument xmlns:w="http://schemas.microsoft.com/office/word/2003/wordml" xmlns:wx="http://schemas.microsoft.com/office/word/2003/auxHint" xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:v="urn:schemas-microsoft-com:vml">
<o:DocumentProperties><o:Title>Alt</o:Title></o:DocumentProperties>
<w:styles><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/></w:rPr></w:style></w:styles>
<w:body><wx:sect><w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Kapitel</w:t></w:r></w:p>
<w:p><w:pPr><w:ind w:left="720" w:first-line="360"/><w:jc w:val="center"/></w:pPr><w:r><w:rPr><w:b/><w:rFonts w:ascii="Arial" w:h-ansi="Arial"/></w:rPr><w:t>Fett</w:t></w:r><w:hlink w:dest="https://example.org/"><w:r><w:t>Link</w:t></w:r></w:hlink><w:r><w:footnote><w:p><w:r><w:t>Fußnotentext</w:t></w:r></w:p></w:footnote></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:sectPr><w:hdr w:type="odd"><w:p><w:r><w:t>Kopf</w:t></w:r></w:p></w:hdr></w:sectPr></wx:sect></w:body></w:wordDocument>"#;
        assert!(is_word2003(x));
        let (d, _) = import(x).unwrap();
        let t = all_text(&d);
        for w in ["Kapitel", "Fett", "Link", "Fußnotentext", "A1", "B1", "Kopf"] {
            assert!(t.contains(w), "{w} fehlt: {t}");
        }
        assert_eq!(d.meta.title, "Alt");
        assert!(d.notes.len() == 1);
        assert!(para_with(&d, "Fett").unwrap().runs.iter().any(|r| r.a.link.contains("example.org")));
    }

    #[test]
    fn word2003_kaputt() {
        assert!(import("kein xml").is_err());
        assert!(import("<a/>").is_err());
        let _ = import("<w:wordDocument xmlns:w=\"http://schemas.microsoft.com/office/word/2003/wordml\"><w:body><w:p><w:r><w:footnote/><w:hdr/></w:r></w:p></w:body></w:wordDocument>");
    }
}
