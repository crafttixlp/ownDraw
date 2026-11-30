//! AutoText-Bausteine als Datei: eigenes JSON-Format (verlustfrei) und .docx-Bausteine (Word-Bausteinkatalog
//! `word/glossary/document.xml`, Text mit Fett/Kursiv/Unterstrichen).

use super::edit::Fragment;
use super::model::{Attr, Block, Inline, Para, Run, LINE_BREAK, OBJ};
use super::props::LineKind;
use serde::{Deserialize, Serialize};
use std::io::{Cursor, Read, Write};
use std::sync::Arc;

/// Ein Baustein.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AtEntry {
    pub name: String,
    pub short: String,
    pub cat: String,
    pub frag: Fragment,
}

const MAX_ENTRIES: usize = 5000;
const MAX_XML: u64 = 32 << 20;

/// Eigenes Dateiformat.
pub fn to_json(list: &[AtEntry]) -> String {
    serde_json::to_string_pretty(&serde_json::json!({ "owndraw": "autotext", "version": 1, "entries": list })).unwrap_or_default()
}

/// Liest das eigene Format (auch ein bloßes Feld `[...]` von Einträgen).
pub fn from_json(text: &str) -> Result<Vec<AtEntry>, String> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{FEFF}')).map_err(|_| "Das ist keine AutoText-Datei.".to_string())?;
    let arr = match &v {
        serde_json::Value::Array(a) => a.clone(),
        serde_json::Value::Object(o) if o.get("owndraw").and_then(|x| x.as_str()) == Some("autotext") => o.get("entries").and_then(|e| e.as_array()).cloned().unwrap_or_default(),
        _ => return Err("Das ist keine AutoText-Datei.".into()),
    };
    let mut out = Vec::new();
    for e in arr.into_iter().take(MAX_ENTRIES) {
        if let Ok(en) = serde_json::from_value::<AtEntry>(e) {
            if !en.name.trim().is_empty() || !en.short.trim().is_empty() {
                out.push(en);
            }
        }
    }
    Ok(out)
}

fn esc(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            _ => c.to_string(),
        })
        .collect()
}

fn run_xml(r: &Run) -> String {
    let t: String = r.t.chars().filter(|c| *c != OBJ).collect();
    if t.is_empty() {
        return String::new();
    }
    let mut pr = String::new();
    if r.a.p.bold == Some(true) {
        pr.push_str("<w:b/>");
    }
    if r.a.p.italic == Some(true) {
        pr.push_str("<w:i/>");
    }
    if matches!(r.a.p.underline, Some(u) if u != LineKind::None) {
        pr.push_str(r#"<w:u w:val="single"/>"#);
    }
    let pr = if pr.is_empty() { String::new() } else { format!("<w:rPr>{pr}</w:rPr>") };
    let mut out = String::new();
    for (i, part) in t.split(LINE_BREAK).enumerate() {
        if i > 0 {
            out.push_str(&format!("<w:r>{pr}<w:br/></w:r>"));
        }
        if !part.is_empty() {
            out.push_str(&format!(r#"<w:r>{pr}<w:t xml:space="preserve">{}</w:t></w:r>"#, esc(part)));
        }
    }
    out
}

/// Schreibt die Bausteine als .docx (leeres Hauptdokument, Bausteine im Katalog).
pub fn to_docx(list: &[AtEntry]) -> Result<Vec<u8>, String> {
    const NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
    let head = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
    let mut parts = String::new();
    for (i, e) in list.iter().enumerate().take(MAX_ENTRIES) {
        let name = if e.short.trim().is_empty() { e.name.trim() } else { e.short.trim() };
        let desc = if e.short.trim().is_empty() { String::new() } else { format!(r#"<w:description w:val="{}"/>"#, esc(e.name.trim())) };
        let cat = if e.cat.trim().is_empty() { "Allgemein" } else { e.cat.trim() };
        let mut body = String::new();
        for b in &e.frag.blocks {
            if let Block::Para(p) = b {
                let runs: String = p.runs.iter().map(run_xml).collect();
                body.push_str(&format!("<w:p>{runs}</w:p>"));
            }
        }
        if body.is_empty() {
            body.push_str("<w:p/>");
        }
        parts.push_str(&format!(
            r#"<w:docPart><w:docPartPr><w:name w:val="{}"/><w:category><w:name w:val="{}"/><w:gallery w:val="autoTxt"/></w:category><w:types><w:type w:val="autoTxt"/></w:types><w:behaviors><w:behavior w:val="content"/></w:behaviors><w:guid w:val="{{00000000-0000-4000-8000-{:012x}}}"/>{desc}</w:docPartPr><w:docPartBody>{body}</w:docPartBody></w:docPart>"#,
            esc(name),
            esc(cat),
            i + 1
        ));
    }
    let glossary = format!(r#"{head}<w:glossaryDocument {NS}><w:docParts>{parts}</w:docParts></w:glossaryDocument>"#);
    let document = format!(r#"{head}<w:document {NS}><w:body><w:p/><w:sectPr/></w:body></w:document>"#);
    let ct = format!(
        r#"{head}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/glossary/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.glossary+xml"/></Types>"#
    );
    let root = format!(r#"{head}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#);
    let docrels = format!(r#"{head}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/glossaryDocument" Target="glossary/document.xml"/></Relationships>"#);
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (n, d) in [("[Content_Types].xml", &ct), ("_rels/.rels", &root), ("word/document.xml", &document), ("word/_rels/document.xml.rels", &docrels), ("word/glossary/document.xml", &glossary)] {
        z.start_file(n, opt).map_err(|e| e.to_string())?;
        z.write_all(d.as_bytes()).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

fn read_part(z: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut f = z.by_name(name).ok()?;
    let mut s = Vec::new();
    f.by_ref().take(MAX_XML).read_to_end(&mut s).ok()?;
    Some(String::from_utf8_lossy(&s).into_owned())
}

fn para_of(p: roxmltree::Node) -> Para {
    let mut para = Para::new("Textkörper");
    para.runs.clear();
    for r in p.descendants().filter(|n| n.is_element() && n.tag_name().name() == "r") {
        let mut a = Attr::default();
        if let Some(pr) = r.children().find(|n| n.is_element() && n.tag_name().name() == "rPr") {
            let on = |tag: &str| pr.children().find(|n| n.is_element() && n.tag_name().name() == tag).is_some_and(|n| !matches!(n.attribute(("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "val")), Some("0" | "false" | "none")));
            if on("b") {
                a.p.bold = Some(true);
            }
            if on("i") {
                a.p.italic = Some(true);
            }
            if on("u") {
                a.p.underline = Some(LineKind::Single);
            }
        }
        let mut t = String::new();
        for c in r.children().filter(|n| n.is_element()) {
            match c.tag_name().name() {
                "t" => t.push_str(c.text().unwrap_or("")),
                "br" => t.push(LINE_BREAK),
                "tab" => t.push('\t'),
                _ => {}
            }
        }
        if !t.is_empty() {
            para.runs.push(Run { t, a });
        }
    }
    para.normalize();
    para
}

/// Liest .docx-Bausteine. Hat die Datei keinen Bausteinkatalog, wird der Text des Dokuments als ein Baustein
/// übernommen (Name = Dateiname ohne Endung, falls angegeben).
pub fn from_docx(bytes: &[u8], file_name: &str) -> Result<Vec<AtEntry>, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Das ist keine Word-Datei (.docx).".to_string())?;
    if z.len() > 5000 {
        return Err("Die Datei ist zu groß.".into());
    }
    let mut out = Vec::new();
    if let Some(x) = read_part(&mut z, "word/glossary/document.xml") {
        let doc = roxmltree::Document::parse(&x).map_err(|_| "Der Bausteinkatalog ist beschädigt.".to_string())?;
        for dp in doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "docPart").take(MAX_ENTRIES) {
            let find = |parent: roxmltree::Node, tag: &str| parent.descendants().find(|n| n.is_element() && n.tag_name().name() == tag).and_then(|n| n.attribute(("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "val"))).map(String::from);
            let Some(pr) = dp.children().find(|n| n.is_element() && n.tag_name().name() == "docPartPr") else { continue };
            let nm = pr.children().find(|n| n.is_element() && n.tag_name().name() == "name").and_then(|n| n.attribute(("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "val"))).unwrap_or("").to_string();
            let desc = pr.children().find(|n| n.is_element() && n.tag_name().name() == "description").and_then(|n| n.attribute(("http://schemas.openxmlformats.org/wordprocessingml/2006/main", "val"))).map(String::from);
            let cat = pr.children().find(|n| n.is_element() && n.tag_name().name() == "category").and_then(|c| find(c, "name")).unwrap_or_default();
            let Some(body) = dp.children().find(|n| n.is_element() && n.tag_name().name() == "docPartBody") else { continue };
            let blocks: Vec<Block> = body.children().filter(|n| n.is_element() && n.tag_name().name() == "p").map(|p| Block::Para(Arc::new(para_of(p)))).collect();
            if blocks.is_empty() || nm.is_empty() {
                continue;
            }
            let (name, short) = match desc.filter(|d| !d.trim().is_empty()) {
                Some(d) => (d, nm),
                None => (nm, String::new()),
            };
            out.push(AtEntry { name, short, cat: if cat.is_empty() || cat == "Allgemein" { "Eigene".into() } else { cat }, frag: Fragment { blocks, ..Default::default() } });
        }
        return Ok(out);
    }
    let x = read_part(&mut z, "word/document.xml").ok_or("Das ist keine Word-Datei (.docx).".to_string())?;
    let doc = roxmltree::Document::parse(&x).map_err(|_| "Das Dokument ist beschädigt.".to_string())?;
    let blocks: Vec<Block> = doc.descendants().filter(|n| n.is_element() && n.tag_name().name() == "p").take(500).map(|p| Block::Para(Arc::new(para_of(p)))).collect();
    if blocks.iter().all(|b| b.as_para().is_none_or(|p| p.is_empty())) {
        return Ok(out);
    }
    let name = file_name.rsplit_once('.').map(|(a, _)| a).unwrap_or(file_name).trim();
    out.push(AtEntry { name: if name.is_empty() { "Baustein".into() } else { name.into() }, short: String::new(), cat: "Eigene".into(), frag: Fragment { blocks, ..Default::default() } });
    Ok(out)
}

/// Ob Bausteine mit gleichem Namen/Kürzel schon in `list` stehen, ersetzt sie; sonst werden sie angehängt.
/// Rückgabe: (neu, ersetzt).
pub fn merge(list: &mut Vec<AtEntry>, new: Vec<AtEntry>) -> (usize, usize) {
    let (mut a, mut r) = (0, 0);
    for e in new {
        let same = |x: &AtEntry| (!e.short.is_empty() && x.short == e.short) || (e.short.is_empty() && x.short.is_empty() && x.name == e.name);
        match list.iter().position(same) {
            Some(p) => {
                list[p] = e;
                r += 1;
            }
            None => {
                list.push(e);
                a += 1;
            }
        }
    }
    (a, r)
}

/// Text eines Bausteins (zum Prüfen/Anzeigen).
pub fn plain(e: &AtEntry) -> String {
    e.frag.blocks.iter().filter_map(Block::as_para).map(|p| p.text().replace(OBJ, "")).collect::<Vec<_>>().join("\n")
}

/// Ob ein Inline-Feld im Baustein steckt (wird im .docx als Text ohne Feld geschrieben).
pub fn has_fields(e: &AtEntry) -> bool {
    e.frag.blocks.iter().filter_map(Block::as_para).any(|p| p.runs.iter().any(|r| matches!(r.a.inl, Some(Inline::Field(_)))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, short: &str, text: &str, bold: bool) -> AtEntry {
        let mut p = Para::new("Textkörper");
        p.runs.clear();
        let mut a = Attr::default();
        if bold {
            a.p.bold = Some(true);
        }
        p.runs.push(Run { t: text.into(), a });
        p.normalize();
        AtEntry { name: name.into(), short: short.into(), cat: "Briefe".into(), frag: Fragment { blocks: vec![Block::Para(Arc::new(p))], ..Default::default() } }
    }

    #[test]
    fn json_rundlauf() {
        let l = vec![entry("Gruß", "mfg", "Mit freundlichen Grüßen", true), entry("Ort", "", "Berlin & Co <1>", false)];
        let t = to_json(&l);
        let w = from_json(&t).unwrap();
        assert_eq!(w, l);
        assert!(from_json("{\"a\":1}").is_err());
        assert!(from_json("kaputt").is_err());
        assert_eq!(from_json("[]").unwrap().len(), 0);
    }

    #[test]
    fn docx_rundlauf() {
        let l = vec![entry("Gruß", "mfg", "Mit freundlichen Grüßen", true), entry("Ort", "", "Berlin & Co <1>", false)];
        let b = to_docx(&l).unwrap();
        let w = from_docx(&b, "x.docx").unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!((w[0].name.as_str(), w[0].short.as_str(), w[0].cat.as_str()), ("Gruß", "mfg", "Briefe"));
        assert_eq!(plain(&w[0]), "Mit freundlichen Grüßen");
        assert_eq!(w[0].frag.blocks[0].as_para().unwrap().runs[0].a.p.bold, Some(true));
        assert_eq!((w[1].name.as_str(), w[1].short.as_str()), ("Ort", ""));
        assert_eq!(plain(&w[1]), "Berlin & Co <1>");
    }

    #[test]
    fn docx_ohne_katalog_wird_ein_baustein() {
        // Ein Dokument ohne Katalog (hier: unser Katalog-Hauptdokument mit Text)
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let opt = zip::write::SimpleFileOptions::default();
        z.start_file("word/document.xml", opt).unwrap();
        z.write_all(br#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hallo</w:t></w:r></w:p></w:body></w:document>"#).unwrap();
        let b = z.finish().unwrap().into_inner();
        let w = from_docx(&b, "Brief.docx").unwrap();
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].name, "Brief");
        assert!(from_docx(b"kein zip", "x").is_err());
    }

    #[test]
    fn zusammenfuehren() {
        let mut l = vec![entry("Gruß", "mfg", "alt", false)];
        let (a, r) = merge(&mut l, vec![entry("Gruß2", "mfg", "neu", false), entry("Neu", "n", "x", false)]);
        assert_eq!((a, r), (1, 1));
        assert_eq!(plain(&l[0]), "neu");
    }
}
