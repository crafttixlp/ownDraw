//! Kanonisches XML 1.0 ohne Kommentare (W3C „Canonical XML“, http://www.w3.org/TR/2001/REC-xml-c14n-20010315) für
//! ganze Dokumente und für ein Element samt Inhalt (Teilmenge mit dem Element als Spitze, wie bei Verweisen „#id“ in
//! XML-Signaturen): keine XML-Deklaration und DTD, leere Elemente als Start- und End-Tag, Namensraum-Deklarationen nur wo
//! sie sich ändern (Standard zuerst, dann nach Präfix), Attribute nach Namensraum und Namen sortiert, Werte und Text
//! nach den Regeln der Norm maskiert, Zeilenenden als `#xA`.

use roxmltree::{Document, Node, NodeType};

type Ns = Vec<(String, String)>;

fn esc_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

fn esc_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push_str("&#x9;"),
            '\n' => out.push_str("&#xA;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

/// Qualifizierter Name wie im Quelltext (ab `start`, nach `<`).
fn qname_at(input: &str, start: usize) -> &str {
    let s = input.get(start..).unwrap_or("");
    let end = s.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(s.len());
    &s[..end]
}

/// Namensräume im Gültigkeitsbereich (ohne `xml`): (Präfix, URI), Standard mit leerem Präfix.
fn in_scope(n: Node) -> Ns {
    let mut v: Ns = n.namespaces().filter(|x| x.name() != Some("xml") && !x.uri().is_empty()).map(|x| (x.name().unwrap_or("").to_string(), x.uri().to_string())).collect();
    v.sort();
    v.dedup_by(|a, b| a.0 == b.0);
    v
}

fn write_elem(n: Node, parent: &Ns, input: &str, out: &mut String, depth: usize) {
    if depth > 512 {
        return;
    }
    let qn = qname_at(input, n.range().start + 1);
    out.push('<');
    out.push_str(qn);
    let ns = in_scope(n);
    // Deklarationen, die sich gegenüber der (ausgegebenen) Elternebene ändern
    let parent_default = parent.iter().find(|x| x.0.is_empty()).map(|x| x.1.as_str()).unwrap_or("");
    let own_default = ns.iter().find(|x| x.0.is_empty()).map(|x| x.1.as_str()).unwrap_or("");
    if own_default.is_empty() && !parent_default.is_empty() {
        out.push_str(" xmlns=\"\"");
    }
    for (p, u) in &ns {
        if parent.iter().any(|(pp, uu)| pp == p && uu == u) {
            continue;
        }
        if p.is_empty() {
            out.push_str(" xmlns=\"");
        } else {
            out.push_str(" xmlns:");
            out.push_str(p);
            out.push_str("=\"");
        }
        esc_attr(u, out);
        out.push('"');
    }
    let mut attrs: Vec<(String, String, String, String)> = n
        .attributes()
        .map(|a| {
            let r = a.range_qname();
            let q = input.get(r).unwrap_or(a.name()).to_string();
            (a.namespace().unwrap_or("").to_string(), a.name().to_string(), q, a.value().to_string())
        })
        .collect();
    attrs.sort_by(|a, b| (a.0.as_str(), a.1.as_str()).cmp(&(b.0.as_str(), b.1.as_str())));
    for (_, _, q, v) in &attrs {
        out.push(' ');
        out.push_str(q);
        out.push_str("=\"");
        esc_attr(v, out);
        out.push('"');
    }
    out.push('>');
    for c in n.children() {
        write_node(c, &ns, input, out, depth + 1);
    }
    out.push_str("</");
    out.push_str(qn);
    out.push('>');
}

fn write_pi(n: Node, out: &mut String) {
    if let Some(pi) = n.pi() {
        out.push_str("<?");
        out.push_str(pi.target);
        if let Some(v) = pi.value.filter(|v| !v.is_empty()) {
            out.push(' ');
            out.push_str(v);
        }
        out.push_str("?>");
    }
}

fn write_node(n: Node, parent: &Ns, input: &str, out: &mut String, depth: usize) {
    match n.node_type() {
        NodeType::Element => write_elem(n, parent, input, out, depth),
        NodeType::Text => esc_text(n.text().unwrap_or(""), out),
        NodeType::PI => write_pi(n, out),
        _ => {}
    }
}

fn parse(xml: &str) -> Result<Document<'_>, String> {
    roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).map_err(|e| format!("XML unlesbar: {e}"))
}

/// Kanonische Form eines ganzen XML-Dokuments.
pub fn canon_doc(xml: &str) -> Result<Vec<u8>, String> {
    let d = parse(xml)?;
    Ok(canon_document(&d).into_bytes())
}

/// Kanonische Form eines geparsten Dokuments.
pub fn canon_document(d: &Document) -> String {
    let input = d.input_text();
    let mut out = String::new();
    let mut seen_root = false;
    for c in d.root().children() {
        match c.node_type() {
            NodeType::Element => {
                write_elem(c, &Vec::new(), input, &mut out, 0);
                seen_root = true;
            }
            NodeType::PI => {
                if seen_root {
                    out.push('\n');
                }
                write_pi(c, &mut out);
                if !seen_root {
                    out.push('\n');
                }
            }
            _ => {}
        }
    }
    out
}

/// Kanonische Form eines Elements samt Inhalt als Spitze einer Teilmenge (alle gültigen Namensräume am Element).
pub fn canon_elem(n: Node) -> String {
    let mut out = String::new();
    write_elem(n, &Vec::new(), n.document().input_text(), &mut out, 0);
    out
}

/// Kanonische Form eines Teildokuments: XML-Bytes (UTF-8, auch mit BOM).
pub fn canon_bytes(b: &[u8]) -> Result<Vec<u8>, String> {
    let s = std::str::from_utf8(b).map_err(|_| "XML ist kein UTF-8.".to_string())?;
    canon_doc(s.trim_start_matches('\u{feff}'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beispiele_der_norm() {
        // nach Abschnitt 3.1–3.4 der Norm (gekürzt)
        let x = "<?xml version=\"1.0\"?>\n<?xml-stylesheet href=\"doc.xsl\"\n   type=\"text/xsl\"   ?>\n<doc>Hello, world!<!-- Comment 1 --></doc>\n<?pi-without-data     ?>\n<!-- Comment 2 -->";
        assert_eq!(String::from_utf8(canon_doc(x).unwrap()).unwrap(), "<?xml-stylesheet href=\"doc.xsl\"\n   type=\"text/xsl\"   ?>\n<doc>Hello, world!</doc>\n<?pi-without-data?>");
        let x = r#"<doc><e1   /><e2   ></e2><e3   name = "elem3"   id="elem3"   /><e5 a:attr="out" b:attr="sorted" attr2="all" attr="I'm" xmlns:b="http://www.ietf.org" xmlns:a="http://www.w3.org" xmlns="http://example.org"/></doc>"#;
        assert_eq!(
            String::from_utf8(canon_doc(x).unwrap()).unwrap(),
            r#"<doc><e1></e1><e2></e2><e3 id="elem3" name="elem3"></e3><e5 xmlns="http://example.org" xmlns:a="http://www.w3.org" xmlns:b="http://www.ietf.org" attr="I'm" attr2="all" b:attr="sorted" a:attr="out"></e5></doc>"#
        );
        let x = "<doc>\r\n<text>First line&#x0d;&#10;Second line</text><value>&#x32;</value><compute><![CDATA[value>\"0\" && value<\"10\" ?\"valid\":\"error\"]]></compute><norm attrib=' &apos;   &#x20;&#13;&#xa;&#9;   &apos; '/></doc>";
        assert_eq!(
            String::from_utf8(canon_doc(x).unwrap()).unwrap(),
            "<doc>\n<text>First line&#xD;\nSecond line</text><value>2</value><compute>value&gt;\"0\" &amp;&amp; value&lt;\"10\" ?\"valid\":\"error\"</compute><norm attrib=\" '    &#xD;&#xA;&#x9;   ' \"></norm></doc>"
        );
    }

    #[test]
    fn element_als_spitze_mit_namensraeumen() {
        let x = r#"<a xmlns="urn:x" xmlns:p="urn:p"><b p:z="1"><p:c xmlns:p="urn:p">t</p:c><d xmlns="">u</d></b></a>"#;
        let d = roxmltree::Document::parse(x).unwrap();
        let b = d.descendants().find(|n| n.has_tag_name("b")).unwrap();
        assert_eq!(canon_elem(b), r#"<b xmlns="urn:x" xmlns:p="urn:p" p:z="1"><p:c>t</p:c><d xmlns="">u</d></b>"#);
        assert!(canon_doc("<kaputt").is_err());
        assert!(canon_bytes(&[0xFF, 0xFE]).is_err());
    }
}
