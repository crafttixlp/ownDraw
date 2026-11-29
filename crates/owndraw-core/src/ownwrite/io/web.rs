//! Weitere Webformate: XHTML, EPUB 3, HTML-Dokument (je Kapitel eine Datei im ZIP) und DocBook-XML.
//!
//! Alles baut auf dem HTML-Export ([`super::html::export`]) auf; für XHTML/EPUB wird dessen Ausgabe zu gültigem XML
//! gemacht (leere Elemente schließen, Attribute ohne Wert, Entitäten als Zahlen).

use super::html;
use super::text::{b64_dec, Ex};
use super::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

const VOID: [&str; 14] = ["br", "hr", "img", "input", "meta", "link", "col", "area", "base", "wbr", "source", "track", "embed", "param"];

fn xml_esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => {}
            c => o.push(c),
        }
    }
    o
}

/// Schreibt HTML als wohlgeformtes XHTML um (siehe Moduldoku). Text und Kommentare bleiben unverändert.
pub fn to_xhtml(h: &str) -> String {
    let b: Vec<char> = h.chars().collect();
    let mut o = String::with_capacity(h.len() + 64);
    let mut i = 0;
    let mut raw_until: Option<&str> = None;
    while i < b.len() {
        if let Some(end) = raw_until {
            // Inhalt von <style>/<script> unverändert bis zum Schluss-Tag
            let rest: String = b[i..].iter().collect();
            match rest.to_ascii_lowercase().find(end) {
                Some(p) => {
                    let n = rest[..p].chars().count();
                    o.extend(&b[i..i + n]);
                    i += n;
                    raw_until = None;
                    continue;
                }
                None => {
                    o.extend(&b[i..]);
                    break;
                }
            }
        }
        let c = b[i];
        if c == '<' && b.get(i + 1) == Some(&'!') {
            // Kommentar oder Doctype bis „>“
            let j = (i..b.len()).find(|&k| b[k] == '>').unwrap_or(b.len() - 1);
            o.extend(&b[i..=j]);
            i = j + 1;
        } else if c == '<' && b.get(i + 1).is_some_and(|x| x.is_ascii_alphabetic() || *x == '/') {
            // Tag mit Anführungszeichen lesen
            let mut j = i + 1;
            let mut q: Option<char> = None;
            while j < b.len() {
                match (q, b[j]) {
                    (Some(qq), ch) if ch == qq => q = None,
                    (None, '"') | (None, '\'') => q = Some(b[j]),
                    (None, '>') => break,
                    _ => {}
                }
                j += 1;
            }
            let tag: String = b[i + 1..j.min(b.len())].iter().collect();
            if let Some(rest) = tag.strip_prefix('/') {
                o.push_str(&format!("</{}>", rest.trim().to_ascii_lowercase()));
            } else {
                let self_close = tag.trim_end().ends_with('/');
                let body = tag.trim_end().trim_end_matches('/');
                let (name, attrs) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
                let name = name.to_ascii_lowercase();
                o.push('<');
                o.push_str(&name);
                // Attribute einzeln, Werte unverändert; fehlende Werte ergänzen
                let a: Vec<char> = attrs.chars().collect();
                let mut k = 0;
                while k < a.len() {
                    if a[k].is_whitespace() {
                        k += 1;
                        continue;
                    }
                    let s = k;
                    while k < a.len() && !a[k].is_whitespace() && a[k] != '=' {
                        k += 1;
                    }
                    let an: String = a[s..k].iter().collect();
                    let mut val: Option<String> = None;
                    if k < a.len() && a[k] == '=' {
                        k += 1;
                        if k < a.len() && (a[k] == '"' || a[k] == '\'') {
                            let qq = a[k];
                            k += 1;
                            let vs = k;
                            while k < a.len() && a[k] != qq {
                                k += 1;
                            }
                            val = Some(a[vs..k].iter().collect());
                            k += 1;
                        } else {
                            let vs = k;
                            while k < a.len() && !a[k].is_whitespace() {
                                k += 1;
                            }
                            val = Some(xml_esc(&a[vs..k].iter().collect::<String>()));
                        }
                    }
                    let an = an.to_ascii_lowercase();
                    o.push_str(&format!(" {an}=\"{}\"", val.unwrap_or_else(|| an.clone()).replace('"', "&quot;")));
                }
                if self_close || VOID.contains(&name.as_str()) {
                    o.push_str("/>");
                } else {
                    o.push('>');
                    if name == "style" || name == "script" {
                        raw_until = Some(if name == "style" { "</style" } else { "</script" });
                    }
                }
            }
            i = j + 1;
        } else if c == '&' {
            // Entität: Zahlen bleiben, XML-Namen bleiben, andere Namen werden Zahlen
            let end = (i + 1..b.len().min(i + 12)).find(|&k| b[k] == ';');
            match end {
                Some(e) => {
                    let n: String = b[i + 1..e].iter().collect();
                    if n.starts_with('#') || matches!(n.as_str(), "amp" | "lt" | "gt" | "quot" | "apos") {
                        o.extend(&b[i..=e]);
                    } else if let Some(ch) = html::entity(&n) {
                        o.push_str(&format!("&#{};", ch as u32));
                    } else {
                        o.push_str("&amp;");
                        o.extend(&b[i + 1..=e]);
                    }
                    i = e + 1;
                }
                None => {
                    o.push_str("&amp;");
                    i += 1;
                }
            }
        } else {
            o.push(c);
            i += 1;
        }
    }
    o.replacen("<html", "<html xmlns=\"http://www.w3.org/1999/xhtml\"", 1)
}

/// Dokument als XHTML (gültiges XML).
pub fn export_xhtml(doc: &Doc, imgs: &Images, title: &str) -> String {
    to_xhtml(&html::export(doc, imgs, title))
}

// ---------------------------------------------------------------- Kapitel

/// Gliederungsebene eines Blocks (0 = Text).
fn level(doc: &Doc, b: &Block) -> u8 {
    match b {
        Block::Para(p) => doc.styles.para_fmt(p).outline_level.min(10),
        _ => 0,
    }
}

fn heading_text(b: &Block) -> String {
    b.as_para().map(|p| p.text().chars().filter(|c| *c != OBJ).collect::<String>().trim().to_string()).unwrap_or_default()
}

/// Zerlegt den Haupttext in Kapitel: neues Kapitel bei jeder Überschrift der Ebene `level` (oder höher). Text vor der
/// ersten solchen Überschrift bildet ein erstes Kapitel („Anfang“), sofern er nicht leer ist. Jedes Kapitel ist ein
/// eigenes Dokument mit denselben Vorlagen und Noten. Ohne passende Überschrift: ein Kapitel mit allem.
pub fn split_chapters(doc: &Doc, split_level: u8) -> Vec<(String, Doc)> {
    let split_level = split_level.clamp(1, 10);
    let blocks = &doc.body().blocks;
    let mut cuts: Vec<usize> = Vec::new();
    for (i, b) in blocks.iter().enumerate() {
        let l = level(doc, b);
        if l >= 1 && l <= split_level {
            cuts.push(i);
        }
    }
    let mut parts: Vec<(String, usize, usize)> = Vec::new();
    let title = if doc.meta.title.is_empty() { "Anfang".to_string() } else { doc.meta.title.clone() };
    if cuts.first().is_none_or(|c| *c > 0) {
        let end = cuts.first().copied().unwrap_or(blocks.len());
        let empty = blocks[..end].iter().all(|b| matches!(b, Block::Para(p) if p.len() == 0));
        if !empty || cuts.is_empty() {
            parts.push((title, 0, end));
        }
    }
    for (n, &c) in cuts.iter().enumerate() {
        let end = cuts.get(n + 1).copied().unwrap_or(blocks.len());
        let mut t = heading_text(&blocks[c]);
        if t.is_empty() {
            t = format!("Kapitel {}", n + 1);
        }
        parts.push((t, c, end));
    }
    parts
        .into_iter()
        .map(|(t, a, b)| {
            let mut sub = doc.clone();
            sub.versions.clear();
            let st = sub.story_mut(BODY);
            st.blocks = blocks[a..b].to_vec();
            st.fix();
            sub.gc();
            sub.repair();
            (t, sub)
        })
        .collect()
}

fn slug(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        let c = match c {
            'ä' | 'Ä' => "ae".to_string(),
            'ö' | 'Ö' => "oe".to_string(),
            'ü' | 'Ü' => "ue".to_string(),
            'ß' => "ss".to_string(),
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase().to_string(),
            _ => "-".to_string(),
        };
        if c == "-" && (o.ends_with('-') || o.is_empty()) {
            continue;
        }
        o.push_str(&c);
    }
    let o = o.trim_end_matches('-').to_string();
    o.chars().take(40).collect()
}

fn zip_files(files: &[(String, Vec<u8>, bool)]) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data, stored) in files {
        let m = if *stored { zip::CompressionMethod::Stored } else { zip::CompressionMethod::Deflated };
        z.start_file(name, SimpleFileOptions::default().compression_method(m)).map_err(|e| e.to_string())?;
        z.write_all(data).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

// ---------------------------------------------------------------- HTML-Dokument (ZIP)

/// HTML-Dokument: je Kapitel der Ebene `split_level` eine HTML-Datei, dazu `index.html` mit dem Inhaltsverzeichnis; alles
/// als ZIP. Jede Seite ist eigenständig (Bilder eingebettet) und verweist auf Inhalt, vorheriges und nächstes Kapitel.
pub fn export_html_chapters(doc: &Doc, imgs: &Images, split_level: u8) -> Result<Vec<u8>, String> {
    let chapters = split_chapters(doc, split_level);
    let names: Vec<String> = chapters.iter().enumerate().map(|(i, (t, _))| format!("kapitel-{:02}-{}.html", i + 1, slug(t))).collect();
    let mut files: Vec<(String, Vec<u8>, bool)> = Vec::new();
    for (i, (t, sub)) in chapters.iter().enumerate() {
        let mut h = html::export(sub, imgs, t);
        let mut nav = String::from("<nav class=\"owndraw-nav\" style=\"margin-top:24pt;border-top:0.5pt solid #808080;padding-top:6pt\">");
        if i > 0 {
            nav.push_str(&format!("<a href=\"{}\">Zurück</a> | ", names[i - 1]));
        }
        nav.push_str("<a href=\"index.html\">Inhalt</a>");
        if i + 1 < names.len() {
            nav.push_str(&format!(" | <a href=\"{}\">Weiter</a>", names[i + 1]));
        }
        nav.push_str("</nav>\n");
        match h.rfind("</body>") {
            Some(p) => h.insert_str(p, &nav),
            None => h.push_str(&nav),
        }
        files.push((names[i].clone(), h.into_bytes(), false));
    }
    let title = if doc.meta.title.is_empty() { "Inhalt".to_string() } else { doc.meta.title.clone() };
    let mut idx = format!("<!DOCTYPE html>\n<html lang=\"de\">\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n</head>\n<body>\n<h1>{}</h1>\n<ol>\n", xml_esc(&title), xml_esc(&title));
    for (i, (t, _)) in chapters.iter().enumerate() {
        idx.push_str(&format!("<li><a href=\"{}\">{}</a></li>\n", names[i], xml_esc(t)));
    }
    idx.push_str("</ol>\n</body>\n</html>\n");
    files.insert(0, ("index.html".into(), idx.into_bytes(), false));
    zip_files(&files)
}

// ---------------------------------------------------------------- EPUB 3

fn ext_of_mime(m: &str) -> &'static str {
    match m {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        _ => "png",
    }
}

/// Zieht `data:`-Bilder aus dem XHTML in eigene Dateien (`images/…`); gleiche Bilder nur einmal.
fn extract_images(x: &str, pool: &mut BTreeMap<String, (String, Vec<u8>, String)>) -> String {
    let mut out = String::with_capacity(x.len() / 2);
    let mut rest = x;
    while let Some(p) = rest.find("src=\"data:") {
        out.push_str(&rest[..p]);
        let tail = &rest[p + 5..];
        let Some(end) = tail.find('"') else { break };
        let uri = &tail[..end];
        let repl = uri.strip_prefix("data:").and_then(|u| u.split_once(";base64,")).and_then(|(mime, b)| {
            let bytes = b64_dec(b)?;
            let key = format!("{:x}", Sha256::digest(&bytes));
            let n = pool.len() + 1;
            let e = pool.entry(key).or_insert_with(|| (format!("images/bild{n}.{}", ext_of_mime(mime)), bytes, mime.to_string()));
            Some(e.0.clone())
        });
        match repl {
            Some(f) => out.push_str(&format!("src=\"{f}\"")),
            None => out.push_str("src=\"\""),
        }
        rest = &tail[end + 1..];
    }
    out.push_str(rest);
    out
}

/// EPUB 3: Kapitel nach Überschrift 1, Inhaltsverzeichnis (`nav.xhtml`), Bilder als Dateien, Metadaten aus den
/// Dokumenteigenschaften.
pub fn export_epub(doc: &Doc, imgs: &Images, title: &str) -> Result<Vec<u8>, String> {
    let chapters = split_chapters(doc, 1);
    let book_title = if !title.is_empty() { title.to_string() } else if !doc.meta.title.is_empty() { doc.meta.title.clone() } else { "Dokument".to_string() };
    let lang = if doc.set.lang.is_empty() { "de".to_string() } else { doc.set.lang.clone() };
    let mut pool: BTreeMap<String, (String, Vec<u8>, String)> = BTreeMap::new();
    let mut files: Vec<(String, Vec<u8>, bool)> = Vec::new();
    let mut manifest = String::new();
    let mut spine = String::new();
    let mut navl = String::new();
    for (i, (t, sub)) in chapters.iter().enumerate() {
        let x = export_xhtml(sub, imgs, t);
        let x = extract_images(&x, &mut pool);
        let name = format!("kapitel{}.xhtml", i + 1);
        manifest.push_str(&format!("<item id=\"k{}\" href=\"{name}\" media-type=\"application/xhtml+xml\"/>\n", i + 1));
        spine.push_str(&format!("<itemref idref=\"k{}\"/>\n", i + 1));
        navl.push_str(&format!("<li><a href=\"{name}\">{}</a></li>\n", xml_esc(t)));
        files.push((format!("OEBPS/{name}"), x.into_bytes(), false));
    }
    for (n, (_, (f, bytes, mime))) in pool.iter().enumerate() {
        manifest.push_str(&format!("<item id=\"b{}\" href=\"{f}\" media-type=\"{mime}\"/>\n", n + 1));
        files.push((format!("OEBPS/{f}"), bytes.clone(), true));
    }
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\" lang=\"{lang}\">\n<head><meta charset=\"utf-8\"/><title>{t}</title></head>\n<body>\n<nav epub:type=\"toc\" id=\"toc\"><h1>Inhalt</h1>\n<ol>\n{navl}</ol>\n</nav>\n</body>\n</html>\n",
        t = xml_esc(&book_title)
    );
    files.push(("OEBPS/nav.xhtml".into(), nav.into_bytes(), false));
    let mut h = Sha256::new();
    h.update(book_title.as_bytes());
    h.update(doc.body().blocks.len().to_le_bytes());
    for (t, _) in &chapters {
        h.update(t.as_bytes());
    }
    let id: String = h.finalize()[..16].iter().map(|b| format!("{b:02x}")).collect();
    let modified = {
        let m = if doc.meta.modified.len() >= 16 { doc.meta.modified.as_str() } else { "2000-01-01T00:00" };
        format!("{}:00Z", &m[..16])
    };
    let creator = if doc.meta.author.is_empty() { String::new() } else { format!("<dc:creator>{}</dc:creator>\n", xml_esc(&doc.meta.author)) };
    let descr = if doc.meta.description.is_empty() { String::new() } else { format!("<dc:description>{}</dc:description>\n", xml_esc(&doc.meta.description)) };
    let subj = if doc.meta.subject.is_empty() { String::new() } else { format!("<dc:subject>{}</dc:subject>\n", xml_esc(&doc.meta.subject)) };
    let opf = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\" xml:lang=\"{lang}\">\n<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n<dc:identifier id=\"uid\">urn:owndraw:{id}</dc:identifier>\n<dc:title>{t}</dc:title>\n<dc:language>{lang}</dc:language>\n{creator}{descr}{subj}<meta property=\"dcterms:modified\">{modified}</meta>\n</metadata>\n<manifest>\n<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n{manifest}</manifest>\n<spine>\n{spine}</spine>\n</package>\n",
        t = xml_esc(&book_title)
    );
    files.insert(0, ("OEBPS/content.opf".into(), opf.into_bytes(), false));
    files.insert(0, ("META-INF/container.xml".into(), b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles><rootfile full-path=\"OEBPS/content.opf\" media-type=\"application/oebps-package+xml\"/></rootfiles></container>\n".to_vec(), false));
    files.insert(0, ("mimetype".into(), b"application/epub+zip".to_vec(), true));
    zip_files(&files)
}

// ---------------------------------------------------------------- DocBook

fn inline_docbook(ex: &mut Ex, p: &Para, o: &mut String) {
    let doc = ex.doc;
    for r in &p.runs {
        if r.a.del > 0 {
            continue;
        }
        let text = match &r.a.inl {
            None => xml_esc(&r.t.replace(OBJ, "").replace(LINE_BREAK, "\n")),
            Some(Inline::Note(id)) => {
                let t = doc.notes.get(id).map(|n| ex.story_line(n.story)).unwrap_or_default();
                format!("<footnote><para>{}</para></footnote>", xml_esc(&t))
            }
            Some(i) => {
                let mut tmp = Para::default();
                tmp.runs = vec![Run { t: OBJ.to_string(), a: Attr { inl: Some(i.clone()), ..Attr::default() } }];
                xml_esc(&ex.para_plain(&tmp))
            }
        };
        if text.is_empty() {
            continue;
        }
        let cp = doc.styles.char_fmt(&p.style, &r.a).to_props();
        let mut t = text;
        if r.a.inl.is_none() {
            if cp.italic == Some(true) {
                t = format!("<emphasis>{t}</emphasis>");
            }
            if cp.bold == Some(true) {
                t = format!("<emphasis role=\"bold\">{t}</emphasis>");
            }
            if cp.underline.is_some_and(|u| u != LineKind::None) {
                t = format!("<emphasis role=\"underline\">{t}</emphasis>");
            }
            if cp.pos == Some(VPos::Sup) {
                t = format!("<superscript>{t}</superscript>");
            }
            if cp.pos == Some(VPos::Sub) {
                t = format!("<subscript>{t}</subscript>");
            }
            if !r.a.link.is_empty() && !r.a.link.starts_with('#') {
                t = format!("<link xlink:href=\"{}\">{t}</link>", xml_esc(&r.a.link));
            }
        }
        o.push_str(&t);
    }
}

fn blocks_docbook(ex: &mut Ex, st: &Story, o: &mut String, sections: bool, depth: usize) {
    let doc = ex.doc;
    let mut open: Vec<u8> = Vec::new();
    let mut list: Option<(String, bool)> = None;
    let close_list = |o: &mut String, list: &mut Option<(String, bool)>| {
        if let Some((_, bullet)) = list.take() {
            o.push_str(if bullet { "</itemizedlist>\n" } else { "</orderedlist>\n" });
        }
    };
    for blk in &st.blocks {
        match blk {
            Block::Para(p) => {
                let f = doc.styles.para_fmt(p);
                let lv = f.outline_level.min(10);
                if sections && lv > 0 {
                    close_list(o, &mut list);
                    while open.last().is_some_and(|l| *l >= lv) {
                        open.pop();
                        o.push_str("</section>\n");
                    }
                    open.push(lv);
                    o.push_str("<section>\n<title>");
                    inline_docbook(ex, p, o);
                    o.push_str("</title>\n");
                    continue;
                }
                match (!f.list.is_empty()).then_some(&f.list) {
                    Some(name) => {
                        let bullet = doc.styles.list_style(name).and_then(|l| l.levels.first()).is_some_and(|l| matches!(l.kind, NumKind::Bullet(_)));
                        if list.as_ref().is_none_or(|(n, _)| n != name) {
                            close_list(o, &mut list);
                            o.push_str(if bullet { "<itemizedlist>\n" } else { "<orderedlist>\n" });
                            list = Some((name.clone(), bullet));
                        }
                        o.push_str("<listitem><para>");
                        inline_docbook(ex, p, o);
                        o.push_str("</para></listitem>\n");
                    }
                    _ => {
                        close_list(o, &mut list);
                        if p.len() == 0 {
                            continue;
                        }
                        o.push_str("<para>");
                        inline_docbook(ex, p, o);
                        o.push_str("</para>\n");
                    }
                }
            }
            Block::Table(t) => {
                close_list(o, &mut list);
                let n = t.cols.len().max(1);
                o.push_str(&format!("<informaltable frame=\"all\"><tgroup cols=\"{n}\">\n"));
                let (head, body): (Vec<_>, Vec<_>) = t.rows.iter().enumerate().partition(|(i, _)| *i < t.p.header_rows as usize);
                for (tag, rows) in [("thead", head), ("tbody", body)] {
                    if rows.is_empty() {
                        continue;
                    }
                    o.push_str(&format!("<{tag}>\n"));
                    for (_, row) in rows {
                        o.push_str("<row>");
                        for c in row.cells.iter().filter(|c| !c.covered) {
                            o.push_str("<entry>");
                            if depth < 4 {
                                let mut inner = String::new();
                                blocks_docbook(ex, doc.story(c.story), &mut inner, false, depth + 1);
                                if inner.trim().is_empty() {
                                    inner.push_str("<para/>");
                                }
                                o.push_str(&inner);
                            }
                            o.push_str("</entry>");
                        }
                        o.push_str("</row>\n");
                    }
                    o.push_str(&format!("</{tag}>\n"));
                }
                o.push_str("</tgroup></informaltable>\n");
            }
        }
    }
    close_list(o, &mut list);
    while open.pop().is_some() {
        o.push_str("</section>\n");
    }
}

/// DocBook 5 (XML): Überschriften werden verschachtelte Abschnitte, dazu Absätze, Listen, Tabellen, Hervorhebungen,
/// Links und Fußnoten. Bilder sind nicht enthalten (eine einzelne XML-Datei kann sie nicht mitführen).
pub fn export_docbook(doc: &Doc, imgs: &Images) -> String {
    let mut ex = Ex::new(doc, imgs);
    let mut body = String::new();
    blocks_docbook(&mut ex, doc.body(), &mut body, true, 0);
    let title = if doc.meta.title.is_empty() { "Dokument".to_string() } else { doc.meta.title.clone() };
    let mut info = format!("<title>{}</title>\n", xml_esc(&title));
    if !doc.meta.author.is_empty() {
        info.push_str(&format!("<author><personname>{}</personname></author>\n", xml_esc(&doc.meta.author)));
    }
    if !doc.meta.subject.is_empty() {
        info.push_str(&format!("<subtitle>{}</subtitle>\n", xml_esc(&doc.meta.subject)));
    }
    if !doc.meta.description.is_empty() {
        info.push_str(&format!("<abstract><para>{}</para></abstract>\n", xml_esc(&doc.meta.description)));
    }
    let lang = if doc.set.lang.is_empty() { "de" } else { &doc.set.lang };
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<article xmlns=\"http://docbook.org/ns/docbook\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" version=\"5.0\" xml:lang=\"{}\">\n<info>\n{info}</info>\n{body}</article>\n", xml_esc(lang))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::edit;
    use std::io::Read;

    fn demo() -> Doc {
        let mut d = crate::ownwrite::io::text::import_text("Vorwort\nKapitel Eins\nText & <eins>\nKapitel Zwei\nText zwei\nUnterkapitel\nmehr");
        edit::set_para_style(&mut d, Pos::body(1, 0), Pos::body(1, 0), "Überschrift 1");
        edit::set_para_style(&mut d, Pos::body(3, 0), Pos::body(3, 0), "Überschrift 1");
        edit::set_para_style(&mut d, Pos::body(5, 0), Pos::body(5, 0), "Überschrift 2");
        edit::set_char(&mut d, Pos::body(0, 0), Pos::body(0, 3), &CharProps { bold: Some(true), ..Default::default() });
        edit::set_link(&mut d, Pos::body(4, 0), Pos::body(4, 4), "https://example.org/?a=1&b=2");
        d.meta.title = "Mein Buch".into();
        d.meta.author = "Anna Autor".into();
        d
    }

    fn xml_ok(s: &str) {
        let opt = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: 1_000_000 };
        roxmltree::Document::parse_with_options(s, opt).unwrap_or_else(|e| panic!("kein gültiges XML: {e}\n{}", &s[..s.len().min(600)]));
    }

    fn entries(b: &[u8]) -> Vec<String> {
        let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
        (0..z.len()).map(|i| z.by_index(i).unwrap().name().map(|n| n.to_string()).unwrap_or_default()).collect()
    }

    fn read(b: &[u8], name: &str) -> String {
        let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
        let mut s = String::new();
        z.by_name(name).unwrap().read_to_string(&mut s).unwrap();
        s
    }

    #[test]
    fn xhtml_ist_xml() {
        let d = demo();
        let x = export_xhtml(&d, &Images::new(), "Titel");
        xml_ok(&x);
        assert!(x.contains("xmlns=\"http://www.w3.org/1999/xhtml\""));
        assert!(x.contains("&lt;eins&gt;"));
        // Umwandlung einzelner Fälle
        assert_eq!(to_xhtml("<p>a<br>b<img src=x alt=\"y\"></p>"), "<p>a<br/>b<img src=\"x\" alt=\"y\"/></p>");
        assert!(to_xhtml("<input disabled checked>").contains("disabled=\"disabled\" checked=\"checked\"/>"));
        assert_eq!(to_xhtml("a&nbsp;b &foo; & c"), "a&#160;b &amp;foo; &amp; c");
        // kaputtes HTML stürzt nicht ab
        for s in ["<", "<p", "<p a=\"", "&", "&#", "<!--", "<style>p{", "", "<<>>", "<a href='x>"] {
            let _ = to_xhtml(s);
        }
    }

    #[test]
    fn kapitel_zerlegen() {
        let d = demo();
        let c = split_chapters(&d, 1);
        let t: Vec<&str> = c.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(t, vec!["Mein Buch", "Kapitel Eins", "Kapitel Zwei"]);
        assert_eq!(c[2].1.body().blocks.len(), 4);
        let c2 = split_chapters(&d, 2);
        assert_eq!(c2.len(), 4);
        // ohne Überschriften: ein Kapitel
        let e = crate::ownwrite::io::text::import_text("nur Text");
        assert_eq!(split_chapters(&e, 1).len(), 1);
        assert_eq!(split_chapters(&Doc::default(), 1).len(), 1);
    }

    #[test]
    fn epub_aufbau() {
        let d = demo();
        let b = export_epub(&d, &Images::new(), "").unwrap();
        let names = entries(&b);
        assert_eq!(names[0], "mimetype");
        assert_eq!(read(&b, "mimetype"), "application/epub+zip");
        for n in ["META-INF/container.xml", "OEBPS/content.opf", "OEBPS/nav.xhtml", "OEBPS/kapitel1.xhtml", "OEBPS/kapitel3.xhtml"] {
            assert!(names.iter().any(|x| x == n), "{n} fehlt: {names:?}");
        }
        let opf = read(&b, "OEBPS/content.opf");
        xml_ok(&opf);
        assert!(opf.contains("<dc:title>Mein Buch</dc:title>") && opf.contains("<dc:creator>Anna Autor</dc:creator>"));
        assert!(opf.contains("properties=\"nav\"") && opf.contains("dcterms:modified"));
        xml_ok(&read(&b, "OEBPS/nav.xhtml"));
        for i in 1..=3 {
            xml_ok(&read(&b, &format!("OEBPS/kapitel{i}.xhtml")));
        }
        assert!(read(&b, "OEBPS/nav.xhtml").contains("Kapitel Zwei"));
    }

    #[test]
    fn epub_bilder_als_dateien() {
        let (d, imgs) = crate::ownwrite::io::text::fixtures::rich_doc();
        let b = export_epub(&d, &imgs, "Bilder").unwrap();
        let names = entries(&b);
        let n_img = names.iter().filter(|n| n.starts_with("OEBPS/images/")).count();
        let all: String = names.iter().filter(|n| n.ends_with(".xhtml")).map(|n| read(&b, n)).collect();
        assert!(!all.contains("data:image"), "keine eingebetteten Bilder");
        assert_eq!(all.matches("src=\"images/").count() > 0, n_img > 0);
    }

    #[test]
    fn html_kapitel_zip() {
        let d = demo();
        let b = export_html_chapters(&d, &Images::new(), 1).unwrap();
        let names = entries(&b);
        assert_eq!(names[0], "index.html");
        assert_eq!(names.len(), 4);
        assert!(names[2].starts_with("kapitel-02-kapitel-eins"));
        let idx = read(&b, "index.html");
        assert!(idx.contains(&names[3]));
        let k = read(&b, &names[2]);
        assert!(k.contains("Zurück") && k.contains("Weiter") && k.contains("index.html"));
    }

    #[test]
    fn docbook_ist_xml_mit_abschnitten() {
        let d = demo();
        let x = export_docbook(&d, &Images::new());
        xml_ok(&x);
        assert!(x.contains("<section>\n<title><emphasis role=\"bold\">Kapitel Eins</emphasis></title>"), "{x}");
        assert!(x.contains("<emphasis role=\"bold\">Vor</emphasis>"));
        assert!(x.contains("xlink:href=\"https://example.org/?a=1&amp;b=2\""));
        assert!(x.contains("<title>Mein Buch</title>") && x.contains("<personname>Anna Autor</personname>"));
        // Unterkapitel steckt im zweiten Kapitel
        let p2 = x.find("Kapitel Zwei").unwrap();
        let pu = x.find("Unterkapitel").unwrap();
        assert!(pu > p2 && x[p2..pu].matches("</section>").count() == 0);
        xml_ok(&export_docbook(&Doc::default(), &Images::new()));
        let (rd, ri) = crate::ownwrite::io::text::fixtures::rich_doc();
        xml_ok(&export_docbook(&rd, &ri));
    }
}
