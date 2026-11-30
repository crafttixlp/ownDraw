//! „Gliederung an Präsentation“: Überschriften der Ebene 1 werden zu Folientiteln, tiefere Überschriften zu
//! eingerückten Aufzählungspunkten; hat eine Folie keine Unterüberschriften, kommen die ersten Absätze darunter als
//! Punkte. Ergebnis ist eine PowerPoint-Datei (.pptx, 16:9) mit echtem, bearbeitbarem Text.

use crate::ownwrite::model::*;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

/// Eine Folie: Titel und Punkte (Ebene ab 0, Text).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    pub title: String,
    pub points: Vec<(u8, String)>,
}

/// Folien aus der Gliederung des Haupttexts.
pub fn slides(doc: &Doc) -> Vec<Slide> {
    let mut out: Vec<Slide> = Vec::new();
    let mut plain: Vec<String> = Vec::new();
    let flush = |out: &mut Vec<Slide>, plain: &mut Vec<String>| {
        if let Some(s) = out.last_mut() {
            if s.points.is_empty() {
                s.points = plain.iter().take(8).map(|t| (0, t.clone())).collect();
            }
        }
        plain.clear();
    };
    for b in &doc.body().blocks {
        let Block::Para(p) = b else { continue };
        let text = p.text().replace(['\u{FFFC}', '\t'], " ").trim().to_string();
        if text.is_empty() {
            continue;
        }
        let lv = doc.styles.para_fmt(p).outline_level;
        match lv {
            1 => {
                flush(&mut out, &mut plain);
                out.push(Slide { title: text, points: Vec::new() });
            }
            0 => {
                if !out.is_empty() {
                    let t: String = text.chars().take(200).collect();
                    plain.push(t);
                }
            }
            l => {
                if out.is_empty() {
                    out.push(Slide::default());
                }
                if let Some(s) = out.last_mut() {
                    s.points.push(((l - 2).min(4), text));
                }
            }
        }
    }
    flush(&mut out, &mut plain);
    out
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c if (c as u32) < 0x20 => o.push(' '),
            c => o.push(c),
        }
    }
    o
}

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const GRP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;
const THEME: &str = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="OwnWrite"><a:themeElements><a:clrScheme name="OwnWrite"><a:dk1><a:srgbClr val="000000"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1F3864"/></a:dk2><a:lt2><a:srgbClr val="E7E6E6"/></a:lt2><a:accent1><a:srgbClr val="4472C4"/></a:accent1><a:accent2><a:srgbClr val="ED7D31"/></a:accent2><a:accent3><a:srgbClr val="A5A5A5"/></a:accent3><a:accent4><a:srgbClr val="FFC000"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="OwnWrite"><a:majorFont><a:latin typeface="Carlito"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Carlito"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="OwnWrite"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#;

fn rels(items: &[(&str, &str, String)]) -> String {
    let mut s = String::from(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
    for (id, ty, t) in items {
        s.push_str(&format!(r#"<Relationship Id="{id}" Type="{REL}/{ty}" Target="{t}"/>"#));
    }
    s.push_str("</Relationships>");
    s
}

fn slide_xml(s: &Slide) -> String {
    let mut body = String::new();
    for (lv, t) in &s.points {
        let size = 2800u32.saturating_sub(*lv as u32 * 300).max(1600);
        body.push_str(&format!(
            r#"<a:p><a:pPr lvl="{lv}" marL="{}" indent="-342900"><a:buFont typeface="Arial"/><a:buChar char="&#8226;"/></a:pPr><a:r><a:rPr lang="de-DE" sz="{size}"/><a:t>{}</a:t></a:r></a:p>"#,
            342900 + *lv as u32 * 457200,
            esc(t)
        ));
    }
    if body.is_empty() {
        body.push_str(r#"<a:p><a:endParaRPr lang="de-DE"/></a:p>"#);
    }
    format!(
        "{HEAD}<p:sld {NS}><p:cSld><p:spTree>{GRP}\
<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Titel\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"609600\" y=\"365125\"/><a:ext cx=\"10972800\" cy=\"1325563\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr anchor=\"b\"><a:normAutofit/></a:bodyPr><a:lstStyle/><a:p><a:r><a:rPr lang=\"de-DE\" sz=\"4000\" b=\"1\"><a:solidFill><a:schemeClr val=\"tx2\"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p></p:txBody></p:sp>\
<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Inhalt\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"609600\" y=\"1825625\"/><a:ext cx=\"10972800\" cy=\"4351338\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
<p:txBody><a:bodyPr><a:normAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>\
</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        esc(&s.title)
    )
}

/// Schreibt die Folien der Gliederung als `.pptx`. Fehler, wenn das Dokument keine Überschriften hat.
pub fn export(doc: &Doc) -> Result<Vec<u8>, String> {
    let sl = slides(doc);
    if sl.is_empty() {
        return Err("Das Dokument hat keine Überschriften – Überschrift 1 wird zum Folientitel.".into());
    }
    let n = sl.len();
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut put = |name: &str, body: String| -> Result<(), String> {
        z.start_file(name, opt).map_err(|e| e.to_string())?;
        z.write_all(body.as_bytes()).map_err(|e| e.to_string())
    };
    let mut ct = String::from(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/><Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/><Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/><Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/><Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#,
    );
    for i in 1..=n {
        ct.push_str(&format!(r#"<Override PartName="/ppt/slides/slide{i}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#));
    }
    ct.push_str("</Types>");
    put("[Content_Types].xml", format!("{HEAD}{ct}"))?;
    put(
        "_rels/.rels",
        format!(
            "{HEAD}{}",
            rels(&[("rId1", "officeDocument", "ppt/presentation.xml".into())]).replace("</Relationships>", r#"<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#)
        ),
    )?;
    let title = if doc.meta.title.is_empty() { sl[0].title.clone() } else { doc.meta.title.clone() };
    put(
        "docProps/core.xml",
        format!(
            r#"{HEAD}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title><dc:creator>{}</dc:creator></cp:coreProperties>"#,
            esc(&title),
            esc(&doc.meta.author)
        ),
    )?;
    let mut ids = String::new();
    let mut pr: Vec<(String, &str, String)> = vec![("rId1".into(), "slideMaster", "slideMasters/slideMaster1.xml".into())];
    for i in 1..=n {
        ids.push_str(&format!(r#"<p:sldId id="{}" r:id="rId{}"/>"#, 255 + i, i + 1));
        pr.push((format!("rId{}", i + 1), "slide", format!("slides/slide{i}.xml")));
    }
    pr.push((format!("rId{}", n + 2), "theme", "theme/theme1.xml".into()));
    put("ppt/presentation.xml", format!(r#"{HEAD}<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#))?;
    let prr: Vec<(&str, &str, String)> = pr.iter().map(|(a, b, c)| (a.as_str(), *b, c.clone())).collect();
    put("ppt/_rels/presentation.xml.rels", format!("{HEAD}{}", rels(&prr)))?;
    put(
        "ppt/slideMasters/slideMaster1.xml",
        format!(
            r#"{HEAD}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>{GRP}</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#
        ),
    )?;
    put("ppt/slideMasters/_rels/slideMaster1.xml.rels", format!("{HEAD}{}", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml".into()), ("rId2", "theme", "../theme/theme1.xml".into())])))?;
    put("ppt/slideLayouts/slideLayout1.xml", format!(r#"{HEAD}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="Leer"><p:spTree>{GRP}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#))?;
    put("ppt/slideLayouts/_rels/slideLayout1.xml.rels", format!("{HEAD}{}", rels(&[("rId1", "slideMaster", "../slideMasters/slideMaster1.xml".into())])))?;
    put("ppt/theme/theme1.xml", format!("{HEAD}{THEME}"))?;
    for (i, s) in sl.iter().enumerate() {
        put(&format!("ppt/slides/slide{}.xml", i + 1), slide_xml(s))?;
        put(&format!("ppt/slides/_rels/slide{}.xml.rels", i + 1), format!("{HEAD}{}", rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml".into())])))?;
    }
    drop(put);
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::html;
    use std::io::Read;

    #[test]
    fn gliederung_zu_folien() {
        let (d, _) = html::import("<h1>Einleitung</h1><p>Erster Satz.</p><p>Zweiter Satz.</p><h1>Plan</h1><h2>Ziel &amp; Weg</h2><h3>Schritt</h3><p>Text</p>");
        let s = slides(&d);
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(s[0].title, "Einleitung");
        assert_eq!(s[0].points, vec![(0, "Erster Satz.".to_string()), (0, "Zweiter Satz.".to_string())]);
        assert_eq!(s[1].points, vec![(0, "Ziel & Weg".to_string()), (1, "Schritt".to_string())]);
        let b = export(&d).unwrap();
        let mut z = zip::ZipArchive::new(Cursor::new(b)).unwrap();
        let mut x = String::new();
        z.by_name("ppt/slides/slide2.xml").unwrap().read_to_string(&mut x).unwrap();
        roxmltree::Document::parse(&x).unwrap();
        assert!(x.contains("Ziel &amp; Weg") && x.contains("lvl=\"1\""));
        assert!(z.by_name("ppt/slides/slide3.xml").is_err());
        let mut p = String::new();
        z.by_name("ppt/presentation.xml").unwrap().read_to_string(&mut p).unwrap();
        roxmltree::Document::parse(&p).unwrap();
    }

    #[test]
    fn ohne_ueberschriften() {
        assert!(export(&Doc::default()).is_err());
        let (d, _) = html::import("<p>nur Text</p>");
        assert!(slides(&d).is_empty());
    }
}
