//! Export als MediaWiki-Quelltext (für Wikis): Überschriften `== … ==`, fett `'''`, kursiv `''`, unterstrichen, durchgestrichen,
//! hoch/tief, Listen `*`/`#` mit Ebenen, Tabellen `{| class="wikitable"` (mit verbundenen Zellen), Links `[url Text]`,
//! Fußnoten als `<ref>` samt `<references />`, Bilder als `[[Datei:…]]` und Code als `<pre>`.

use super::text::Ex;
use super::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;

/// Wiki-Sonderzeichen am Zeilenanfang und Auszeichnungen unschädlich machen.
fn wesc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '&' => o.push_str("&amp;"),
            '\'' if chars.peek() == Some(&'\'') => o.push_str("&#39;"),
            '[' => o.push_str("&#91;"),
            ']' => o.push_str("&#93;"),
            '{' if chars.peek() == Some(&'{') => o.push_str("&#123;"),
            '|' => o.push_str("&#124;"),
            c => o.push(c),
        }
    }
    o
}

/// Text eines Absatzes mit Auszeichnung; in Überschriften (`heading`) ohne fett/kursiv, das macht das Wiki selbst.
fn inline(ex: &mut Ex, p: &Para, heading: bool) -> String {
    let doc = ex.doc;
    let mut o = String::new();
    for r in &p.runs {
        if r.a.del > 0 {
            continue;
        }
        let mut t = match &r.a.inl {
            None => wesc(&r.t.replace(OBJ, "")).replace(LINE_BREAK, "<br />").replace('\t', " "),
            Some(Inline::Note(id)) => {
                let t = doc.notes.get(id).map(|n| ex.story_line(n.story)).unwrap_or_default();
                format!("<ref>{}</ref>", wesc(&t))
            }
            Some(Inline::Frame(id)) => match doc.frames.get(id).map(|f| (&f.kind, f)) {
                Some((FrameKind::Image(im), f)) => {
                    let alt = if f.alt.is_empty() { String::new() } else { format!("|{}", wesc(&f.alt)) };
                    format!("[[Datei:{}|{}px{alt}]]", im.file, (f.w / 0.75).round() as i64)
                }
                _ => {
                    let mut tmp = Para::default();
                    tmp.runs = vec![r.clone()];
                    wesc(&ex.para_plain(&tmp))
                }
            },
            Some(_) => {
                let mut tmp = Para::default();
                tmp.runs = vec![r.clone()];
                wesc(&ex.para_plain(&tmp))
            }
        };
        if t.is_empty() {
            continue;
        }
        if r.a.inl.is_none() {
            let cp = doc.styles.char_fmt(&p.style, &r.a).to_props();
            // Leerraum außerhalb der Auszeichnung lassen
            let lead: String = t.chars().take_while(|c| *c == ' ').collect();
            let trail: String = t.chars().rev().take_while(|c| *c == ' ').collect();
            let core = t.trim_matches(' ').to_string();
            if !core.is_empty() {
                let mut c = core;
                if cp.pos == Some(VPos::Sup) {
                    c = format!("<sup>{c}</sup>");
                }
                if cp.pos == Some(VPos::Sub) {
                    c = format!("<sub>{c}</sub>");
                }
                if cp.strike.is_some_and(|s| s != Strike::None) {
                    c = format!("<s>{c}</s>");
                }
                if cp.underline.is_some_and(|u| u != LineKind::None) && r.a.link.is_empty() {
                    c = format!("<u>{c}</u>");
                }
                if cp.italic == Some(true) && !heading {
                    c = format!("''{c}''");
                }
                if cp.bold == Some(true) && !heading {
                    c = format!("'''{c}'''");
                }
                if crate::ownwrite::fonts::family_of(&doc.styles.char_fmt(&p.style, &r.a).font) == crate::ownwrite::fonts::Family::Mono {
                    c = format!("<code>{c}</code>");
                }
                if !r.a.link.is_empty() {
                    c = if let Some(a) = r.a.link.strip_prefix('#') { format!("[[#{}|{c}]]", a.trim_start_matches('|')) } else { format!("[{} {c}]", r.a.link.replace(' ', "%20")) };
                }
                t = format!("{lead}{c}{trail}");
            }
        }
        o.push_str(&t);
    }
    o
}

fn blocks(ex: &mut Ex, st: &Story, o: &mut String, depth: usize) {
    let doc = ex.doc;
    for blk in &st.blocks {
        match blk {
            Block::Para(p) => {
                let f = doc.styles.para_fmt(p);
                let lv = f.outline_level.min(10) as usize;
                let text = inline(ex, p, lv > 0);
                if lv > 0 {
                    let eq = "=".repeat((lv + 1).min(6));
                    o.push_str(&format!("\n{eq} {} {eq}\n", text.trim()));
                    continue;
                }
                if !f.list.is_empty() {
                    let bullet = doc.styles.list_style(&f.list).and_then(|l| l.levels.first()).is_some_and(|l| matches!(l.kind, NumKind::Bullet(_)));
                    let mark = if bullet { "*" } else { "#" };
                    o.push_str(&format!("{} {}\n", mark.repeat(p.level as usize + 1), text.trim()));
                    continue;
                }
                if text.trim().is_empty() {
                    o.push('\n');
                    continue;
                }
                let mono = crate::ownwrite::fonts::family_of(&doc.styles.para_style_char(&p.style).font) == crate::ownwrite::fonts::Family::Mono;
                if mono {
                    o.push_str(&format!("<pre>{}</pre>\n", ex.para_plain(p).replace('<', "&lt;")));
                    continue;
                }
                let mut line = text;
                match f.align {
                    Align::Center => line = format!("<div style=\"text-align:center\">{line}</div>"),
                    Align::Right => line = format!("<div style=\"text-align:right\">{line}</div>"),
                    _ => {
                        if line.starts_with([' ', '*', '#', ':', ';', '=', '-']) {
                            line = format!("<nowiki/>{line}");
                        }
                    }
                }
                o.push_str(&line);
                o.push_str("\n\n");
            }
            Block::Table(t) => {
                o.push_str("{| class=\"wikitable\"\n");
                for (ri, row) in t.rows.iter().enumerate() {
                    if ri > 0 {
                        o.push_str("|-\n");
                    }
                    let head = ri < t.p.header_rows as usize;
                    for c in row.cells.iter().filter(|c| !c.covered) {
                        let mut at = String::new();
                        if c.cs > 1 {
                            at.push_str(&format!("colspan=\"{}\" ", c.cs));
                        }
                        if c.rs > 1 {
                            at.push_str(&format!("rowspan=\"{}\" ", c.rs));
                        }
                        let mut inner = String::new();
                        if depth < 3 {
                            blocks(ex, doc.story(c.story), &mut inner, depth + 1);
                        }
                        let inner = inner.trim().replace("\n\n", "<br />");
                        let lead = if head { "!" } else { "|" };
                        if at.is_empty() {
                            o.push_str(&format!("{lead} {inner}\n"));
                        } else {
                            o.push_str(&format!("{lead} {}| {inner}\n", at));
                        }
                    }
                }
                o.push_str("|}\n\n");
            }
        }
    }
}

/// Schreibt das Dokument als MediaWiki-Quelltext.
pub fn export(doc: &Doc, imgs: &Images) -> String {
    let mut ex = Ex::new(doc, imgs);
    let mut o = String::new();
    blocks(&mut ex, doc.body(), &mut o, 0);
    let mut out = o.trim().to_string();
    // überzählige Leerzeilen zusammenfassen
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    if out.contains("<ref>") {
        out.push_str("\n\n== Einzelnachweise ==\n<references />");
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::rich_doc;

    #[test]
    fn wiki_quelltext() {
        let (d, imgs) = rich_doc();
        let w = export(&d, &imgs);
        assert!(w.contains("== Hauptüberschrift =="), "{w}");
        assert!(w.contains("'''fett'''") && w.contains("''kursiv''"), "{w}");
        assert!(w.contains("[https://example.org/x?a=1&b=2 Link]"), "{w}");
        assert!(w.contains("<ref>Text der Fußnote</ref>") && w.contains("<references />"), "{w}");
        assert!(w.contains("# Erster Punkt") && w.contains("## Unterpunkt"), "{w}");
        assert!(w.contains("{| class=\"wikitable\"") && w.contains("! Kopf A") && w.contains("colspan=\"2\""), "{w}");
        assert!(w.contains("[[Datei:"), "{w}");
        assert!(w.contains("&lt;&amp;&gt;"), "{w}");
        assert_eq!(export(&Doc::default(), &Images::new()).trim(), "");
    }
}
