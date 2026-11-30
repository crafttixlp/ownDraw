//! E-Books und DocBook lesen.
//!
//! * **EPUB 2/3**: `META-INF/container.xml` → OPF-Paket → Lesereihenfolge (`spine`). Die XHTML-Kapitel werden zu einer
//!   HTML-Seite zusammengefügt (jedes Kapitel ab einer neuen Seite), Stilvorlagen (CSS) mitgenommen und Bilder als
//!   `data:`-URIs eingebettet; [`super::html::import`] liest das Ergebnis. Titel, Autor, Sprache und Beschreibung kommen aus
//!   den Metadaten.
//! * **DocBook 4/5** (`book`, `article`, `chapter`, `section`, `sect1`…): Abschnitte → Überschriften, `para`, Listen,
//!   Tabellen (`tgroup`, `informaltable`), Hervorhebungen, Code, Zitate, Hinweise, Links, Fußnoten, Bilder (`imagedata`
//!   mit `fileref` – nur, wenn die Bilder mitgegeben werden). Auch hier entsteht zuerst HTML.

use super::text::b64_enc;
use super::Images;
use crate::ownwrite::model::Doc;
use roxmltree::Node;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        _ => "application/octet-stream",
    }
}

/// Löst einen relativen Pfad gegen einen Ordner auf („../“ und „./“).
fn join(dir: &str, rel: &str) -> String {
    let rel = rel.split('#').next().unwrap_or("");
    let rel = percent_decode(rel);
    let mut parts: Vec<&str> = if rel.starts_with('/') { Vec::new() } else { dir.split('/').filter(|p| !p.is_empty()).collect() };
    for p in rel.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Ist das ein EPUB-Paket?
pub fn is_epub(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK") && bytes.windows(20).take(200).any(|w| w == b"application/epub+zip")
}

/// Liest ein EPUB.
pub fn import_epub(bytes: &[u8]) -> Result<(Doc, Images), String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Das ist kein E-Book (EPUB): das Paket lässt sich nicht öffnen.".to_string())?;
    if z.len() > 50_000 {
        return Err("Das E-Book enthält unplausibel viele Dateien.".into());
    }
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for i in 0..z.len() {
        let Ok(mut e) = z.by_index(i) else { continue };
        if e.is_dir() {
            continue;
        }
        let name = e.name().map(|n| n.to_string()).unwrap_or_default();
        let mut v = Vec::new();
        if e.by_ref().take(256 << 20).read_to_end(&mut v).is_ok() {
            files.insert(name, v);
        }
    }
    let text = |k: &str| files.get(k).map(|b| super::text::decode_text(b));
    let container = text("META-INF/container.xml").ok_or("Im E-Book fehlt META-INF/container.xml.")?;
    let cd = roxmltree::Document::parse(&container).map_err(|e| format!("container.xml ist fehlerhaft: {e}"))?;
    let opf_path = cd.descendants().find(|n| n.tag_name().name() == "rootfile").and_then(|n| n.attribute("full-path")).ok_or("Im E-Book fehlt der Verweis auf das Paket (OPF).")?.to_string();
    let opf = text(&opf_path).ok_or("Das OPF-Paket fehlt.")?;
    let od = roxmltree::Document::parse(&opf).map_err(|e| format!("Das OPF-Paket ist fehlerhaft: {e}"))?;
    let dir = opf_path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    let mut manifest: BTreeMap<String, (String, String)> = BTreeMap::new();
    for it in od.descendants().filter(|n| n.tag_name().name() == "item") {
        if let (Some(id), Some(href)) = (it.attribute("id"), it.attribute("href")) {
            manifest.insert(id.to_string(), (join(&dir, href), it.attribute("media-type").unwrap_or("").to_string()));
        }
    }
    let mut order: Vec<String> = od.descendants().filter(|n| n.tag_name().name() == "itemref").filter_map(|n| n.attribute("idref")).filter_map(|id| manifest.get(id).map(|m| m.0.clone())).collect();
    if order.is_empty() {
        order = manifest.values().filter(|m| m.1.contains("html")).map(|m| m.0.clone()).collect();
    }
    let meta = |k: &str| od.descendants().find(|n| n.tag_name().name() == k && n.tag_name().namespace() == Some("http://purl.org/dc/elements/1.1/")).and_then(|n| n.text()).unwrap_or("").trim().to_string();
    let mut css = String::new();
    let mut body = String::new();
    for (ci, path) in order.iter().enumerate() {
        let Some(x) = text(path) else { continue };
        let cdir = path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let Ok(d) = roxmltree::Document::parse_with_options(&x, opt) else {
            // kein wohlgeformtes XML: als HTML-Text übernehmen
            body.push_str(&format!("<div style=\"break-before:page\"></div>{x}"));
            continue;
        };
        for l in d.descendants().filter(|n| n.tag_name().name() == "link" && n.attribute("rel").is_some_and(|r| r.contains("stylesheet"))) {
            if let Some(c) = l.attribute("href").map(|h| join(&cdir, h)).and_then(|p| text(&p)) {
                if !css.contains(&c) {
                    css.push_str(&c);
                    css.push('\n');
                }
            }
        }
        for s in d.descendants().filter(|n| n.tag_name().name() == "style") {
            css.push_str(s.text().unwrap_or(""));
            css.push('\n');
        }
        let Some(b) = d.descendants().find(|n| n.tag_name().name() == "body") else { continue };
        let mut inner = String::new();
        html_of(b, &mut inner, &|src: &str| {
            let p = join(&cdir, src);
            files.get(&p).map(|bytes| format!("data:{};base64,{}", mime_of(&p), b64_enc(bytes)))
        });
        if ci > 0 {
            // jedes Kapitel ab einer neuen Seite: erstes Element bekommt den Umbruch
            body.push_str("<p style=\"break-before:page;margin:0;font-size:1pt\"></p>");
        }
        body.push_str(&inner);
    }
    if body.trim().is_empty() {
        return Err("Das E-Book enthält keine lesbaren Kapitel.".into());
    }
    let html = format!("<html><head><title>{}</title><style>{}</style></head><body>{body}</body></html>", esc(&meta("title")), css.replace("</style", ""));
    let (mut doc, imgs) = super::html::import(&html);
    let m = &mut doc.meta;
    m.title = meta("title");
    m.author = meta("creator");
    m.subject = meta("subject");
    m.description = meta("description");
    let lang = meta("language");
    if !lang.is_empty() {
        doc.set.lang = lang;
    }
    Ok((doc, imgs))
}

/// XML-Knoten (XHTML) als HTML-Text; Bildquellen werden über `img` aufgelöst.
fn html_of(n: Node, o: &mut String, img: &dyn Fn(&str) -> Option<String>) {
    for c in n.children() {
        if c.is_text() {
            o.push_str(&esc(c.text().unwrap_or("")));
            continue;
        }
        if !c.is_element() {
            continue;
        }
        let name = c.tag_name().name();
        if matches!(name, "script" | "style" | "head") {
            continue;
        }
        let mut a = String::new();
        for at in c.attributes() {
            let mut v = at.value().to_string();
            if (name == "img" && at.name() == "src") || (name == "image" && at.name() == "href") {
                if let Some(u) = img(&v) {
                    v = u;
                }
            }
            a.push_str(&format!(" {}=\"{}\"", if name == "image" && at.name() == "href" { "src" } else { at.name() }, esc(&v)));
        }
        let tag = if name == "image" { "img" } else { name };
        o.push_str(&format!("<{tag}{a}>"));
        html_of(c, o, img);
        if !matches!(tag, "img" | "br" | "hr") {
            o.push_str(&format!("</{tag}>"));
        }
    }
}

// ---------------------------------------------------------------- DocBook

/// Ist der Text DocBook?
pub fn is_docbook(text: &str) -> bool {
    let head: String = text.chars().take(3000).collect();
    head.contains("docbook.org") || head.contains("DocBook") || ["<book", "<article", "<chapter"].iter().any(|t| head.contains(t)) && !head.contains("<html")
}

struct Db<'a> {
    notes: Vec<String>,
    imgs: &'a Images,
}

impl Db<'_> {
    fn inline(&mut self, n: Node, o: &mut String) {
        for c in n.children() {
            if c.is_text() {
                o.push_str(&esc(c.text().unwrap_or("")));
            } else if c.is_element() {
                self.inline_el(c, o);
            }
        }
    }

    fn inline_el(&mut self, c: Node, o: &mut String) {
        let wrap = |s: &mut Self, tag: &str, o: &mut String| {
            o.push_str(&format!("<{tag}>"));
            s.inline(c, o);
            o.push_str(&format!("</{tag}>"));
        };
        match c.tag_name().name() {
            "emphasis" => {
                let role = c.attribute("role").unwrap_or("");
                if matches!(role, "bold" | "strong") {
                    wrap(self, "b", o)
                } else if role == "underline" {
                    wrap(self, "u", o)
                } else if matches!(role, "strikethrough" | "strike") {
                    wrap(self, "s", o)
                } else {
                    wrap(self, "i", o)
                }
            }
            "literal" | "code" | "command" | "filename" | "computeroutput" | "userinput" | "option" | "varname" | "function" | "classname" => wrap(self, "code", o),
            "superscript" => wrap(self, "sup", o),
            "subscript" => wrap(self, "sub", o),
            "quote" => {
                o.push('„');
                self.inline(c, o);
                o.push('“');
            }
            "ulink" | "link" => {
                let href = c.attribute("url").or_else(|| c.attribute(("http://www.w3.org/1999/xlink", "href"))).map(|s| s.to_string()).or_else(|| c.attribute("linkend").map(|l| format!("#{l}"))).unwrap_or_default();
                o.push_str(&format!("<a href=\"{}\">", esc(&href)));
                if c.children().next().is_none() {
                    o.push_str(&esc(&href));
                }
                self.inline(c, o);
                o.push_str("</a>");
            }
            "xref" => o.push_str(&esc(c.attribute("linkend").unwrap_or(""))),
            "footnote" => {
                let mut t = String::new();
                for p in c.children().filter(|x| x.is_element()) {
                    self.inline(p, &mut t);
                    t.push(' ');
                }
                self.notes.push(t.trim().to_string());
                let n = self.notes.len();
                o.push_str(&format!("<a href=\"#fn{n}\" id=\"fnref{n}\"><sup>{n}</sup></a>"));
            }
            "inlinemediaobject" => self.media(c, o),
            "anchor" => {
                if let Some(id) = c.attribute(("http://www.w3.org/XML/1998/namespace", "id")).or_else(|| c.attribute("id")) {
                    o.push_str(&format!("<a id=\"{}\"></a>", esc(id)));
                }
            }
            "remark" | "indexterm" => {}
            _ => self.inline(c, o),
        }
    }

    fn media(&mut self, c: Node, o: &mut String) {
        for im in c.descendants().filter(|n| n.tag_name().name() == "imagedata") {
            let f = im.attribute("fileref").unwrap_or("");
            let name = f.rsplit('/').next().unwrap_or(f);
            if let Some(b) = self.imgs.get(f).or_else(|| self.imgs.get(name)) {
                let w = im.attribute("width").or_else(|| im.attribute("contentwidth")).map(|w| format!(" style=\"width:{}\"", esc(w))).unwrap_or_default();
                o.push_str(&format!("<img src=\"data:{};base64,{}\"{w}>", mime_of(name), b64_enc(b)));
                return;
            }
        }
        if let Some(t) = c.descendants().find(|n| n.tag_name().name() == "phrase").and_then(|n| n.text()) {
            o.push_str(&format!("[{}]", esc(t)));
        }
    }

    fn title_of<'a>(n: Node<'a, 'a>) -> Option<Node<'a, 'a>> {
        n.children().find(|c| c.tag_name().name() == "title").or_else(|| n.children().find(|c| c.tag_name().name() == "info").and_then(|i| i.children().find(|c| c.tag_name().name() == "title")))
    }

    fn blocks(&mut self, n: Node, o: &mut String, level: usize) {
        for c in n.children().filter(|c| c.is_element()) {
            self.block(c, o, level);
        }
    }

    fn block(&mut self, c: Node, o: &mut String, level: usize) {
        let name = c.tag_name().name();
        match name {
            "title" | "info" | "titleabbrev" | "subtitle" | "bookinfo" | "articleinfo" | "chapterinfo" => {}
            "chapter" | "section" | "sect1" | "sect2" | "sect3" | "sect4" | "sect5" | "appendix" | "preface" | "part" | "simplesect" | "refsect1" | "colophon" | "dedication" => {
                let lv = (level + 1).min(6);
                if let Some(t) = Self::title_of(c) {
                    let id = c.attribute(("http://www.w3.org/XML/1998/namespace", "id")).or_else(|| c.attribute("id")).map(|i| format!(" id=\"{}\"", esc(i))).unwrap_or_default();
                    o.push_str(&format!("<h{lv}{id}>"));
                    self.inline(t, o);
                    o.push_str(&format!("</h{lv}>\n"));
                }
                self.blocks(c, o, lv);
            }
            "para" | "simpara" | "formalpara" => {
                if name == "formalpara" {
                    if let Some(t) = Self::title_of(c) {
                        o.push_str("<p><b>");
                        self.inline(t, o);
                        o.push_str("</b></p>\n");
                    }
                    if let Some(p) = c.children().find(|x| x.tag_name().name() == "para") {
                        return self.block(p, o, level);
                    }
                }
                // Blöcke in Absätzen (Listen, Tabellen) herauslösen
                let mut cur = String::new();
                for x in c.children() {
                    if x.is_element() && matches!(x.tag_name().name(), "itemizedlist" | "orderedlist" | "variablelist" | "table" | "informaltable" | "programlisting" | "screen" | "mediaobject" | "figure" | "blockquote" | "note" | "warning" | "tip") {
                        if !cur.trim().is_empty() {
                            o.push_str(&format!("<p>{cur}</p>\n"));
                        }
                        cur.clear();
                        self.block(x, o, level);
                    } else if x.is_text() {
                        cur.push_str(&esc(x.text().unwrap_or("")));
                    } else if x.is_element() {
                        self.inline_el(x, &mut cur);
                    }
                }
                if !cur.trim().is_empty() {
                    o.push_str(&format!("<p>{cur}</p>\n"));
                }
            }
            "itemizedlist" | "orderedlist" => {
                let tag = if name == "orderedlist" { "ol" } else { "ul" };
                o.push_str(&format!("<{tag}>"));
                for li in c.children().filter(|x| x.tag_name().name() == "listitem") {
                    o.push_str("<li>");
                    let mut inner = String::new();
                    self.blocks(li, &mut inner, level);
                    // einfacher Punkt: den Absatz auspacken
                    let t = inner.trim();
                    if t.starts_with("<p>") && t.ends_with("</p>") && t.matches("<p>").count() == 1 {
                        o.push_str(&t[3..t.len() - 4]);
                    } else {
                        o.push_str(&inner);
                    }
                    o.push_str("</li>");
                }
                o.push_str(&format!("</{tag}>\n"));
            }
            "variablelist" => {
                o.push_str("<dl>");
                for e in c.children().filter(|x| x.tag_name().name() == "varlistentry") {
                    for t in e.children().filter(|x| x.tag_name().name() == "term") {
                        o.push_str("<dt>");
                        self.inline(t, o);
                        o.push_str("</dt>");
                    }
                    if let Some(li) = e.children().find(|x| x.tag_name().name() == "listitem") {
                        o.push_str("<dd>");
                        self.blocks(li, o, level);
                        o.push_str("</dd>");
                    }
                }
                o.push_str("</dl>\n");
            }
            "programlisting" | "screen" | "literallayout" | "synopsis" => {
                o.push_str("<pre>");
                self.inline(c, o);
                o.push_str("</pre>\n");
            }
            "blockquote" | "epigraph" => {
                o.push_str("<blockquote>");
                self.blocks(c, o, level);
                o.push_str("</blockquote>\n");
            }
            "note" | "warning" | "tip" | "important" | "caution" => {
                let label = match name {
                    "warning" => "Warnung",
                    "tip" => "Tipp",
                    "important" => "Wichtig",
                    "caution" => "Vorsicht",
                    _ => "Hinweis",
                };
                o.push_str(&format!("<p><b>{label}:</b></p>"));
                self.blocks(c, o, level);
            }
            "table" | "informaltable" => {
                if let Some(t) = Self::title_of(c) {
                    o.push_str("<p><i>");
                    self.inline(t, o);
                    o.push_str("</i></p>");
                }
                o.push_str("<table border=\"1\">");
                for row in c.descendants().filter(|x| matches!(x.tag_name().name(), "row" | "tr")) {
                    let head = row.ancestors().any(|a| a.tag_name().name() == "thead");
                    o.push_str("<tr>");
                    for e in row.children().filter(|x| matches!(x.tag_name().name(), "entry" | "td" | "th")) {
                        let tag = if head || e.tag_name().name() == "th" { "th" } else { "td" };
                        let span = match (e.attribute("namest"), e.attribute("nameend")) {
                            (Some(a), Some(b)) => {
                                let num = |s: &str| s.trim_start_matches(|ch: char| !ch.is_ascii_digit()).parse::<i32>().unwrap_or(0);
                                let n = (num(b) - num(a) + 1).max(1);
                                if n > 1 { format!(" colspan=\"{n}\"") } else { String::new() }
                            }
                            _ => e.attribute("colspan").map(|v| format!(" colspan=\"{}\"", esc(v))).unwrap_or_default(),
                        };
                        let rs = e.attribute("morerows").and_then(|v| v.parse::<u32>().ok()).map(|n| format!(" rowspan=\"{}\"", n + 1)).unwrap_or_default();
                        o.push_str(&format!("<{tag}{span}{rs}>"));
                        if e.children().any(|x| x.is_element() && matches!(x.tag_name().name(), "para" | "simpara" | "itemizedlist")) {
                            self.blocks(e, o, level);
                        } else {
                            self.inline(e, o);
                        }
                        o.push_str(&format!("</{tag}>"));
                    }
                    o.push_str("</tr>");
                }
                o.push_str("</table>\n");
            }
            "mediaobject" | "figure" | "informalfigure" => {
                o.push_str("<p>");
                self.media(c, o);
                o.push_str("</p>");
                if let Some(t) = Self::title_of(c).or_else(|| c.descendants().find(|x| x.tag_name().name() == "caption")) {
                    o.push_str("<p><i>");
                    self.inline(t, o);
                    o.push_str("</i></p>\n");
                }
            }
            "abstract" | "partintro" | "sidebar" | "example" | "informalexample" | "procedure" | "glossary" | "bibliography" | "legalnotice" => {
                if let Some(t) = Self::title_of(c) {
                    o.push_str("<p><b>");
                    self.inline(t, o);
                    o.push_str("</b></p>");
                }
                self.blocks(c, o, level);
            }
            "step" => {
                o.push_str("<ol><li>");
                self.blocks(c, o, level);
                o.push_str("</li></ol>");
            }
            _ => {
                // Unbekanntes: Text als Absatz, sofern vorhanden
                let mut t = String::new();
                self.inline(c, &mut t);
                if !t.trim().is_empty() {
                    o.push_str(&format!("<p>{t}</p>\n"));
                }
            }
        }
    }
}

/// Liest DocBook-XML; `imgs` sind mitgegebene Bilddateien (Name → Bytes), z. B. aus einem ZIP daneben.
pub fn import_docbook(text: &str, imgs: &Images) -> Result<(Doc, Images), String> {
    let opt = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let d = roxmltree::Document::parse_with_options(text, opt).map_err(|e| format!("Die DocBook-Datei ist fehlerhaft: {e}"))?;
    let root = d.root_element();
    let mut db = Db { notes: Vec::new(), imgs };
    let mut body = String::new();
    let rn = root.tag_name().name();
    let title = Db::title_of(root).map(|t| t.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>()).unwrap_or_default();
    if !title.trim().is_empty() {
        body.push_str(&format!("<h1>{}</h1>\n", esc(title.trim())));
    }
    let base = if title.trim().is_empty() { 0 } else { 1 };
    if matches!(rn, "chapter" | "section" | "sect1") {
        db.blocks(root, &mut body, base);
    } else {
        db.blocks(root, &mut body, base);
    }
    if !db.notes.is_empty() {
        body.push_str("<section class=\"footnotes\"><ol>");
        for (i, n) in db.notes.iter().enumerate() {
            body.push_str(&format!("<li id=\"fn{}\">{n}</li>", i + 1));
        }
        body.push_str("</ol></section>");
    }
    let (mut doc, out) = super::html::import(&format!("<html><body>{body}</body></html>"));
    let find = |k: &str| d.descendants().find(|n| n.tag_name().name() == k).map(|n| n.descendants().filter(|x| x.is_text()).filter_map(|x| x.text()).collect::<String>().trim().to_string()).unwrap_or_default();
    doc.meta.title = title.trim().to_string();
    let author = find("personname");
    doc.meta.author = if author.is_empty() { [find("firstname"), find("surname")].join(" ").trim().to_string() } else { author };
    if let Some(l) = root.attribute(("http://www.w3.org/XML/1998/namespace", "lang")).or_else(|| root.attribute("lang")) {
        doc.set.lang = l.to_string();
    }
    Ok((doc, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, para_with, rich_doc};
    use crate::ownwrite::io::web;

    #[test]
    fn epub_rundreise() {
        let (d, imgs) = rich_doc();
        let e = web::export_epub(&d, &imgs, "Buch").unwrap();
        assert!(is_epub(&e));
        let (d2, imgs2) = import_epub(&e).unwrap();
        let t = all_text(&d2);
        for w in ["Hauptüberschrift", "fett", "Erster Punkt", "verbunden", "Schluss"] {
            assert!(t.contains(w), "{w} fehlt: {t}");
        }
        assert_eq!(para_with(&d2, "Hauptüberschrift").unwrap().style, "Überschrift 1");
        assert!(!imgs2.is_empty(), "Bild kommt mit");
    }

    #[test]
    fn docbook_rundreise_und_von_hand() {
        let (d, imgs) = rich_doc();
        let x = web::export_docbook(&d, &imgs);
        assert!(is_docbook(&x));
        let (d2, _) = import_docbook(&x, &Images::new()).unwrap();
        let t = all_text(&d2);
        for w in ["Hauptüberschrift", "kursiv", "Unterpunkt", "Kopf A", "Text der Fußnote"] {
            assert!(t.contains(w), "{w} fehlt: {t}");
        }
        let x = r#"<?xml version="1.0"?><book xmlns="http://docbook.org/ns/docbook" xmlns:xlink="http://www.w3.org/1999/xlink"><info><title>Handbuch</title><author><personname>Eva Muster</personname></author></info>
<chapter><title>Anfang</title><para>Ein <emphasis role="bold">wichtiger</emphasis> Satz mit <link xlink:href="https://example.org">Link</link><footnote><para>Anmerkung</para></footnote>.</para>
<section><title>Teil</title><itemizedlist><listitem><para>eins</para></listitem><listitem><para>zwei</para></listitem></itemizedlist>
<programlisting>let x = 1;</programlisting><informaltable><tgroup cols="2"><tbody><row><entry>a</entry><entry>b</entry></row></tbody></tgroup></informaltable>
<mediaobject><imageobject><imagedata fileref="bilder/bild.png"/></imageobject></mediaobject></section></chapter></book>"#;
        let mut im = Images::new();
        im.insert("bild.png".into(), crate::ownwrite::io::text::fixtures::png(4, 4));
        let (d, out) = import_docbook(x, &im).unwrap();
        assert_eq!(d.meta.title, "Handbuch");
        assert_eq!(d.meta.author, "Eva Muster");
        assert_eq!(para_with(&d, "Anfang").unwrap().style, "Überschrift 2");
        assert_eq!(para_with(&d, "Teil").unwrap().style, "Überschrift 3");
        assert!(para_with(&d, "wichtiger").unwrap().runs.iter().any(|r| r.a.p.bold == Some(true) || r.a.link.contains("example")));
        assert_eq!(d.notes.len(), 1);
        assert_eq!(out.len(), 1);
        let t = all_text(&d);
        assert!(t.contains("eins") && t.contains("let x = 1;") && t.contains("Anmerkung"));
    }

    #[test]
    fn kaputte_ebooks() {
        assert!(import_epub(b"PKnix").is_err());
        assert!(import_docbook("<book><chapter>", &Images::new()).is_err());
        assert!(import_docbook("<article/>", &Images::new()).is_ok());
        assert_eq!(join("OEBPS/text", "../img/a%20b.png"), "OEBPS/img/a b.png");
        assert_eq!(join("", "x.html#teil"), "x.html");
    }
}
