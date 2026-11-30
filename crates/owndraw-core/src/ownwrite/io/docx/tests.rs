//! Tests für Word-Import und -Export.

use super::*;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::*;
use std::collections::{BTreeSet, HashMap};
use std::io::{Cursor, Read, Write};

fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 6, image::Rgba([200, 30, 30, 255]));
    let mut c = Cursor::new(Vec::new());
    img.write_to(&mut c, image::ImageFormat::Png).unwrap();
    c.into_inner()
}

fn story_with(doc: &mut Doc, text: &str) -> u32 {
    let s = doc.new_story("Standard");
    doc.story_mut(s).blocks = vec![Block::para(Para::with_text("Standard", text))];
    s
}

fn cell(doc: &mut Doc, text: &str) -> Cell {
    Cell { story: story_with(doc, text), ..Default::default() }
}

fn covered(doc: &mut Doc) -> Cell {
    Cell { story: story_with(doc, ""), covered: true, ..Default::default() }
}

fn plain(t: &str) -> Run {
    Run::plain(t)
}

fn inl(i: Inline) -> Run {
    Run::inline(i, Attr::default())
}

fn bold() -> Attr {
    Attr { p: CharProps { bold: Some(true), ..Default::default() }, ..Default::default() }
}

/// Alle Absätze aller Textflüsse.
fn all_paras(doc: &Doc) -> Vec<&Para> {
    doc.stories.values().flat_map(|s| s.blocks.iter().filter_map(Block::as_para)).collect()
}

fn all_inlines(doc: &Doc) -> Vec<Inline> {
    all_paras(doc).iter().flat_map(|p| p.runs.iter().filter_map(|r| r.a.inl.clone())).collect()
}

fn all_text(doc: &Doc) -> String {
    all_paras(doc).iter().map(|p| p.text()).collect::<Vec<_>>().join("\n")
}

fn rich_doc() -> (Doc, Images) {
    let mut doc = Doc::new();
    let mut imgs = Images::new();
    imgs.insert("img/test.png".into(), png());

    // Seitenvorlagen mit Kopf-/Fußzeile, Querformat und Spalten
    let head = {
        let s = doc.new_story("Standard");
        doc.story_mut(s).blocks = vec![Block::para(Para { style: "Standard".into(), runs: vec![plain("Kopf "), inl(Inline::Field(Field::PageNumber { offset: 0 })), plain(" von "), inl(Inline::Field(Field::PageCount))], ..Default::default() })];
        s
    };
    let foot = story_with(&mut doc, "Fuß");
    {
        let std_page = doc.styles.page_style_mut("Standard").unwrap();
        std_page.p.header.on = true;
        std_page.p.header.story = head;
        std_page.p.footer.on = true;
        std_page.p.footer.story = foot;
    }
    let mut land = doc.styles.page_or_default("Standard");
    land.name = "Querformat".into();
    land.p.w = 841.89;
    land.p.h = 595.28;
    land.p.header.on = false;
    land.p.footer.on = false;
    doc.styles.page.push(land);
    let mut cols = doc.styles.page_or_default("Standard");
    cols.name = "Zweispaltig".into();
    cols.p.cols.n = 2;
    cols.p.header.on = false;
    cols.p.footer.on = false;
    doc.styles.page.push(cols);

    // Änderungen, Kommentar, Fußnote
    let rev_ins = doc.id();
    let rev_del = doc.id();
    doc.revs.push(Rev { id: rev_ins, author: "Anna".into(), time: "2024-05-01T10:20".into(), comment: String::new() });
    doc.revs.push(Rev { id: rev_del, author: "Anna".into(), time: "2024-05-01T10:21".into(), comment: String::new() });
    let cmt = doc.id();
    doc.comments.push(Comment { id: cmt, author: "Berta".into(), time: "2024-05-02T08:00".into(), text: "Bitte prüfen".into(), replies: vec![], done: false });
    let note_story = story_with(&mut doc, "Das ist die Fußnote.");
    let note = doc.id();
    doc.notes.insert(note, Note { end: false, story: note_story, label: String::new() });

    // Bild und Textfeld
    let img_id = doc.id();
    doc.frames.insert(img_id, Frame { kind: FrameKind::Image(Image { file: "img/test.png".into(), crop: [0.0; 4], nat_w: 6.0, nat_h: 4.5, flip_h: false, flip_v: false, ..Default::default() }), w: 120.0, h: 90.0, anchor: Anchor::Para, wrap: Wrap::Parallel, halign: HAlign::Right, alt: "Ein rotes Bild".into(), ..Default::default() });
    let tb_story = story_with(&mut doc, "Text im Kasten");
    let tb_id = doc.id();
    doc.frames.insert(tb_id, Frame { kind: FrameKind::Text { story: tb_story, cols: Columns::default() }, w: 150.0, h: 60.0, anchor: Anchor::Para, wrap: Wrap::Parallel, halign: HAlign::From, x: 20.0, bg: 0xFFFFFF99, ..Default::default() });

    // Tabelle mit verbundenen Zellen und verschachtelter Tabelle
    let inner = {
        let c1 = cell(&mut doc, "i1");
        let c2 = cell(&mut doc, "i2");
        Table { p: TableProps::default(), cols: vec![40.0, 40.0], rows: vec![Row { h: RowHeight::Auto, cells: vec![c1, c2], no_split: false, bg: 0 }], sec: 0, id: 0 }
    };
    let nested_story = doc.new_story("Standard");
    doc.story_mut(nested_story).blocks = vec![Block::para(Para::with_text("Standard", "außen")), Block::table(inner), Block::para(Para::with_text("Standard", ""))];
    let row0 = vec![Cell { cs: 2, ..cell(&mut doc, "A1 breit") }, covered(&mut doc), cell(&mut doc, "C1")];
    let row1 = vec![Cell { rs: 2, ..cell(&mut doc, "A2 hoch") }, Cell { story: nested_story, ..Default::default() }, cell(&mut doc, "C2")];
    let row2 = vec![covered(&mut doc), cell(&mut doc, "B3"), cell(&mut doc, "C3")];
    let table = Table { p: TableProps::default(), cols: vec![100.0, 100.0, 100.0], rows: vec![Row { h: RowHeight::Auto, cells: row0, no_split: false, bg: 0 }, Row { h: RowHeight::Auto, cells: row1, no_split: false, bg: 0 }, Row { h: RowHeight::Auto, cells: row2, no_split: false, bg: 0 }], sec: 0, id: 0 };

    let mut blocks: Vec<Block> = Vec::new();
    blocks.push(Block::para(Para::with_text("Überschrift", "Reicher Titel")));
    blocks.push(Block::para(Para {
        style: "Textkörper".into(),
        p: ParaProps { align: Some(Align::Center), indent_left: Some(10.0), space_before: Some(6.0), ..Default::default() },
        runs: vec![
            plain("Normal, "),
            Run::new("fett", bold()),
            plain(", "),
            Run::new("farbig", Attr { p: CharProps { color: Some(0xFFCC0000), italic: Some(true), size: Some(14.0), ..Default::default() }, ..Default::default() }),
            plain(" und "),
            Run::new("Link", Attr { link: "https://example.org/".into(), ..Default::default() }),
            plain(". "),
            inl(Inline::Bookmark("Marke1".into())),
            plain("Markiert"),
            inl(Inline::BookmarkEnd("Marke1".into())),
            inl(Inline::Note(note)),
            plain(" "),
            Run::new("kommentiert", Attr { cmt, ..Default::default() }),
            plain(" "),
            Run::new("eingefügt", Attr { ins: rev_ins, ..Default::default() }),
            Run::new("gelöscht", Attr { del: rev_del, ..Default::default() }),
        ],
        ..Default::default()
    }));
    blocks.push(Block::para(Para {
        style: "Standard".into(),
        runs: vec![
            plain("Seite "),
            inl(Inline::Field(Field::PageNumber { offset: 0 })),
            plain(" / "),
            inl(Inline::Field(Field::PageCount)),
            plain(" Datum "),
            inl(Inline::Field(Field::Date { fixed: None, fmt: "TT.MM.JJJJ".into() })),
            plain(" Verweis "),
            inl(Inline::Field(Field::Ref { target: RefTarget::Bookmark("Marke1".into()), show: RefShow::Text })),
            plain(" Abbildung "),
            inl(Inline::Field(Field::Seq { cat: "Abbildung".into() })),
            inl(Inline::Frame(img_id)),
            inl(Inline::Frame(tb_id)),
        ],
        ..Default::default()
    }));
    blocks.push(Block::para(Para { style: "Standard".into(), p: ParaProps { list: Some(LIST_BULLET.into()), ..Default::default() }, runs: vec![plain("Punkt eins")], ..Default::default() }));
    blocks.push(Block::para(Para { style: "Standard".into(), p: ParaProps { list: Some(LIST_BULLET.into()), ..Default::default() }, level: 1, runs: vec![plain("Unterpunkt")], ..Default::default() }));
    blocks.push(Block::para(Para { style: "Standard".into(), p: ParaProps { list: Some(LIST_NUMBER.into()), ..Default::default() }, runs: vec![plain("Erstens")], ..Default::default() }));
    blocks.push(Block::table(table));
    blocks.push(Block::para(Para::with_text("Standard", "Nach der Tabelle")));
    blocks.push(Block::para(Para { style: "Standard".into(), p: ParaProps { break_before: Some(Break::Page), page_style: Some("Querformat".into()), ..Default::default() }, runs: vec![plain("Querformat-Seite")], ..Default::default() }));
    blocks.push(Block::para(Para { style: "Standard".into(), p: ParaProps { break_before: Some(Break::Page), page_style: Some("Zweispaltig".into()), ..Default::default() }, runs: vec![plain("Zweispaltiger Text")], ..Default::default() }));
    doc.stories.insert(BODY, Story { blocks });
    doc.meta.title = "Probe".into();
    doc.meta.author = "Anna".into();
    doc.repair();
    (doc, imgs)
}

fn zip_parts(bytes: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).expect("gültiges Paket");
    let mut m = HashMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        m.insert(name, b);
    }
    m
}

fn mk_docx(document: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let opt = zip::write::SimpleFileOptions::default();
    let mut put = |name: &str, data: &str| {
        z.start_file(name, opt).unwrap();
        z.write_all(data.as_bytes()).unwrap();
    };
    put("[Content_Types].xml", r#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#);
    put("_rels/.rels", r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#);
    put("word/document.xml", document);
    for (n, d) in extra {
        put(n, d);
    }
    z.finish().unwrap().into_inner()
}

const W_NS: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape""#;

fn body(inner: &str) -> String {
    format!(r#"<?xml version="1.0" encoding="UTF-8"?><w:document {W_NS}><w:body>{inner}</w:body></w:document>"#)
}

#[test]
fn reiche_runde_hin_und_zurueck() {
    let (doc, imgs) = rich_doc();
    let bytes = export(&doc, &imgs).expect("Export");
    let (back, back_imgs) = import(&bytes).expect("Import");
    let text = all_text(&back);
    for s in ["Reicher Titel", "Normal, ", "fett", "farbig", "Link", "Markiert", "kommentiert", "eingefügt", "Punkt eins", "Unterpunkt", "Erstens", "A1 breit", "A2 hoch", "C3", "Nach der Tabelle", "Querformat-Seite", "Zweispaltiger Text", "Text im Kasten", "Das ist die Fußnote.", "außen", "i1", "i2"] {
        assert!(text.contains(s), "Text fehlt: {s}\n{text}");
    }
    // Direkte Formatierung
    let runs: Vec<&Run> = all_paras(&back).iter().flat_map(|p| p.runs.iter()).collect();
    assert!(runs.iter().any(|r| r.t.contains("fett") && r.a.p.bold == Some(true)), "fett fehlt");
    assert!(runs.iter().any(|r| r.t.contains("farbig") && r.a.p.italic == Some(true) && r.a.p.color == Some(0xFFCC0000)), "Farbe/kursiv fehlt");
    assert!(runs.iter().any(|r| r.t.contains("Link") && r.a.link == "https://example.org/"), "Link fehlt");
    let para = all_paras(&back).into_iter().find(|p| p.text().contains("Normal, ")).unwrap();
    assert_eq!(para.p.align, Some(Align::Center));
    assert!(para.p.indent_left.is_some_and(|v| (v - 10.0).abs() < 0.6));
    // Vorlage
    assert!(all_paras(&back).iter().any(|p| p.style == "Überschrift" && p.text() == "Reicher Titel"));
    // Textmarke, Fußnote, Kommentar, Änderungen
    let inls = all_inlines(&back);
    assert!(inls.iter().any(|i| matches!(i, Inline::Bookmark(n) if n == "Marke1")));
    assert_eq!(back.notes.len(), 1);
    assert!(back.comments.iter().any(|c| c.text == "Bitte prüfen" && c.author == "Berta"));
    assert!(runs.iter().any(|r| r.t.contains("kommentiert") && r.a.cmt != 0));
    assert!(runs.iter().any(|r| r.t.contains("eingefügt") && r.a.ins != 0));
    assert!(runs.iter().any(|r| r.t.contains("gelöscht") && r.a.del != 0));
    assert!(back.revs.iter().any(|r| r.author == "Anna"));
    // Felder
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::PageNumber { .. }))));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::PageCount))));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::Date { .. }))));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::Ref { .. }))));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::Seq { cat }) if cat == "Abbildung")));
    // Listen
    let li = all_paras(&back).into_iter().filter(|p| p.text() == "Unterpunkt").collect::<Vec<_>>();
    assert_eq!(li.len(), 1);
    assert_eq!(li[0].level, 1);
    assert!(li[0].p.list.as_ref().is_some_and(|l| !l.is_empty()));
    // Tabelle: verbundene Zellen und verschachtelte Tabelle
    let t = back.body().blocks.iter().find_map(Block::as_table).expect("Tabelle");
    assert_eq!(t.ncols(), 3);
    assert_eq!(t.nrows(), 3);
    assert_eq!(t.cell(0, 0).unwrap().cs, 2);
    assert_eq!(t.cell(1, 0).unwrap().rs, 2);
    let nested = back.stories.values().any(|s| s.blocks.iter().any(Block::is_table) && s.blocks.iter().any(|b| b.as_para().is_some_and(|p| p.text() == "außen")));
    assert!(nested, "verschachtelte Tabelle fehlt");
    // Rahmen
    let img = back.frames.values().find(|f| matches!(f.kind, FrameKind::Image(_))).expect("Bild");
    assert_eq!(img.anchor, Anchor::Para);
    assert_eq!(img.wrap, Wrap::Parallel);
    assert!((img.w - 120.0).abs() < 0.5 && (img.h - 90.0).abs() < 0.5);
    assert_eq!(img.alt, "Ein rotes Bild");
    assert!(!back_imgs.is_empty());
    let tb = back.frames.values().find(|f| matches!(f.kind, FrameKind::Text { .. })).expect("Textfeld");
    assert!((tb.w - 150.0).abs() < 0.5);
    assert_eq!(tb.bg, 0xFFFFFF99);
    // Kopf-/Fußzeile
    let std_page = back.styles.page_or_default("Standard");
    let first_page = back.body().blocks.first().and_then(Block::as_para).map(|p| p.p.page_style.clone());
    let _ = first_page;
    assert!(back.styles.page.iter().any(|p| p.p.header.on), "Kopfzeile fehlt");
    assert!(back.styles.page.iter().any(|p| p.p.footer.on), "Fußzeile fehlt");
    let _ = std_page;
    // Abschnitte: Querformat und zwei Spalten
    assert!(back.styles.page.iter().any(|p| p.p.landscape()), "Querformat fehlt");
    assert!(back.styles.page.iter().any(|p| p.p.cols.n == 2), "Spalten fehlen");
    // Eigenschaften
    assert_eq!(back.meta.title, "Probe");
    assert_eq!(back.meta.author, "Anna");
    // erneuter Export ist stabil (wieder lesbar)
    let again = export(&back, &back_imgs).expect("zweiter Export");
    let (third, _) = import(&again).expect("zweiter Import");
    assert!(all_text(&third).contains("A1 breit"));
}

#[test]
fn alle_teile_sind_wohlgeformt_und_deklariert() {
    let (doc, imgs) = rich_doc();
    let bytes = export(&doc, &imgs).unwrap();
    let parts = zip_parts(&bytes);
    for must in ["[Content_Types].xml", "_rels/.rels", "word/document.xml", "word/styles.xml", "word/numbering.xml", "word/settings.xml", "word/_rels/document.xml.rels", "docProps/core.xml", "docProps/app.xml"] {
        assert!(parts.contains_key(must), "Teil fehlt: {must}");
    }
    assert!(parts.keys().any(|k| k.starts_with("word/media/")));
    assert!(parts.keys().any(|k| k.starts_with("word/header")));
    assert!(parts.keys().any(|k| k.starts_with("word/footer")));
    let ct_xml = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap();
    let ct = roxmltree::Document::parse(&ct_xml).expect("Content_Types");
    let defaults: BTreeSet<String> = ct.descendants().filter(|n| n.has_tag_name("Default")).filter_map(|n| n.attribute("Extension")).map(|s| s.to_ascii_lowercase()).collect();
    let overrides: BTreeSet<String> = ct.descendants().filter(|n| n.has_tag_name("Override")).filter_map(|n| n.attribute("PartName")).map(String::from).collect();
    for (name, data) in &parts {
        if name.ends_with(".xml") || name.ends_with(".rels") {
            let s = String::from_utf8(data.clone()).unwrap_or_else(|_| panic!("{name} ist kein UTF-8"));
            roxmltree::Document::parse(&s).unwrap_or_else(|e| panic!("{name} ist nicht wohlgeformt: {e}"));
        }
        if name == "[Content_Types].xml" {
            continue;
        }
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        assert!(overrides.contains(&format!("/{name}")) || defaults.contains(&ext), "{name} ist in [Content_Types].xml nicht deklariert");
    }
    // Beziehungen: jede Kennung im Teil verweist auf ein vorhandenes Ziel
    for (name, data) in &parts {
        if !name.ends_with(".xml") || name.starts_with("[") || name.starts_with("docProps") {
            continue;
        }
        let (dir, file) = name.rsplit_once('/').unwrap_or(("", name));
        let rels_path = if dir.is_empty() { format!("_rels/{file}.rels") } else { format!("{dir}/_rels/{file}.rels") };
        let xml = String::from_utf8(data.clone()).unwrap();
        let d = roxmltree::Document::parse(&xml).unwrap();
        let mut used: Vec<String> = Vec::new();
        for n in d.descendants().filter(|n| n.is_element()) {
            for a in n.attributes() {
                if a.namespace().is_some_and(|ns| ns.ends_with("/relationships")) {
                    used.push(a.value().to_string());
                }
            }
        }
        if used.is_empty() {
            continue;
        }
        let rels_xml = String::from_utf8(parts.get(&rels_path).unwrap_or_else(|| panic!("{rels_path} fehlt")).clone()).unwrap();
        let rd = roxmltree::Document::parse(&rels_xml).unwrap();
        let ids: HashMap<&str, (&str, bool)> = rd.descendants().filter(|n| n.has_tag_name("Relationship")).map(|n| (n.attribute("Id").unwrap(), (n.attribute("Target").unwrap_or(""), n.attribute("TargetMode") == Some("External")))).collect();
        for u in used {
            let (target, ext) = ids.get(u.as_str()).unwrap_or_else(|| panic!("{name}: Beziehung {u} fehlt"));
            if !ext {
                let path = if let Some(a) = target.strip_prefix('/') { a.to_string() } else { format!("{dir}/{target}") };
                assert!(parts.contains_key(&path), "{name}: Ziel {path} fehlt");
            }
        }
    }
}

#[test]
fn leeres_dokument_laesst_sich_schreiben_und_lesen() {
    let doc = Doc::new();
    let bytes = export(&doc, &Images::new()).unwrap();
    let (back, _) = import(&bytes).unwrap();
    assert!(!back.body().blocks.is_empty());
}

#[test]
fn word_komplexe_felder_werden_gelesen() {
    let xml = body(
        r#"<w:p><w:r><w:t xml:space="preserve">Seite </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE \* MERGEFORMAT </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>7</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:r><w:t xml:space="preserve"> von </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText> NUMPAGES </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>9</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:r><w:t xml:space="preserve"> am </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> DATE \@ "dd.MM.yyyy" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>01.01.2024</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:r><w:t xml:space="preserve"> </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> = </w:instrText></w:r><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r><w:r><w:instrText xml:space="preserve"> + 1 </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>2</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:r><w:t xml:space="preserve"> </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "https://example.org/x" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>Beispiel</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:r><w:t xml:space="preserve"> </w:t></w:r>
<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> IF 1 = 1 "ja" "nein" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>ja</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
<w:fldSimple w:instr=" SEQ Abbildung \* ARABIC "><w:r><w:t>3</w:t></w:r></w:fldSimple></w:p>"#,
    );
    let (doc, _) = import(&mk_docx(&xml, &[])).unwrap();
    let inls = all_inlines(&doc);
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::PageNumber { offset: 0 }))));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::PageCount))));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::Date { fmt, .. }) if fmt == "TT.MM.JJJJ")));
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::PageNumber { offset: 1 }))), "{inls:?}");
    assert!(inls.iter().any(|i| matches!(i, Inline::Field(Field::Seq { cat }) if cat == "Abbildung")));
    let text = all_text(&doc);
    assert!(!text.contains("PAGE"), "Feldbefehl darf nicht im Text stehen: {text}");
    assert!(text.contains("Beispiel") && text.contains("ja"));
    assert!(!text.contains("01.01.2024"), "Ergebnis des Datumsfelds wird ersetzt: {text}");
    let runs: Vec<&Run> = all_paras(&doc).iter().flat_map(|p| p.runs.iter()).collect();
    assert!(runs.iter().any(|r| r.t.contains("Beispiel") && r.a.link == "https://example.org/x"));
}

#[test]
fn word_senkrecht_verbundene_zellen() {
    let xml = body(
        r#"<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr><w:tblGrid><w:gridCol w:w="2000"/><w:gridCol w:w="2000"/></w:tblGrid>
<w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:vMerge w:val="restart"/></w:tcPr><w:p><w:r><w:t>oben</w:t></w:r></w:p></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/><w:vMerge/></w:tcPr><w:p/></w:tc><w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>B2</w:t></w:r></w:p></w:tc></w:tr>
<w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/><w:gridSpan w:val="2"/></w:tcPr><w:p><w:r><w:t>breit</w:t></w:r></w:p></w:tc></w:tr></w:tbl><w:p><w:r><w:t>danach</w:t></w:r></w:p>"#,
    );
    let (doc, _) = import(&mk_docx(&xml, &[])).unwrap();
    let t = doc.body().blocks.iter().find_map(Block::as_table).expect("Tabelle");
    assert_eq!((t.nrows(), t.ncols()), (3, 2));
    assert_eq!(t.cell(0, 0).unwrap().rs, 2);
    assert!(t.cell(1, 0).unwrap().covered);
    assert_eq!(t.cell(2, 0).unwrap().cs, 2);
    assert!(all_text(&doc).contains("danach"));
}

#[test]
fn word_alternativer_inhalt_und_seitenumbruch() {
    let xml = body(
        r#"<w:p><w:r><w:t>vor</w:t></w:r><w:r><w:br w:type="page"/></w:r><w:r><w:t>nach</w:t></w:r></w:p>
<w:p><mc:AlternateContent><mc:Choice Requires="wps"><w:r><w:t>Wahl</w:t></w:r></mc:Choice><mc:Fallback><w:r><w:t>Ersatz</w:t></w:r></mc:Fallback></mc:AlternateContent></w:p>
<w:p><w:r><w:t>unbekannt: </w:t></w:r><w:r><w:foo/><w:t>bleibt</w:t></w:r></w:p>"#,
    );
    let (doc, _) = import(&mk_docx(&xml, &[])).unwrap();
    let text = all_text(&doc);
    assert!(text.contains("Wahl"), "{text}");
    assert!(!text.contains("Ersatz"), "{text}");
    assert!(text.contains("bleibt"), "{text}");
    let nach = all_paras(&doc).into_iter().find(|p| p.text().contains("nach")).expect("Absatz nach dem Umbruch");
    assert_eq!(nach.p.break_before, Some(Break::Page));
    let vor = all_paras(&doc).into_iter().find(|p| p.text().contains("vor")).unwrap();
    assert!(vor.p.break_before.is_none() || vor.p.break_before == Some(Break::None));
}

#[test]
fn word_formatvorlagen_werden_zugeordnet() {
    let styles = r#"<?xml version="1.0"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Eigene"><w:name w:val="Meine Vorlage"/><w:basedOn w:val="Normal"/><w:rPr><w:i/></w:rPr></w:style></w:styles>"#;
    let xml = body(r#"<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Kapitel</w:t></w:r></w:p><w:p><w:pPr><w:pStyle w:val="Eigene"/></w:pPr><w:r><w:t>Text</w:t></w:r></w:p>"#);
    let rels = r#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let (doc, _) = import(&mk_docx(&xml, &[("word/styles.xml", styles), ("word/_rels/document.xml.rels", rels)])).unwrap();
    let kap = all_paras(&doc).into_iter().find(|p| p.text() == "Kapitel").unwrap();
    assert_eq!(kap.style, "Überschrift 1");
    let eig = all_paras(&doc).into_iter().find(|p| p.text() == "Text").unwrap();
    assert_eq!(eig.style, "Meine Vorlage");
    assert!(doc.styles.para_style("Meine Vorlage").is_some());
}

#[test]
fn ungueltige_eingaben_fuehren_zu_fehlern_nicht_zu_abstuerzen() {
    assert_eq!(import(b"").unwrap_err(), "Das ist keine Word-Datei (.docx oder .dotx).");
    assert!(import(b"kein zip").is_err());
    let good = export(&Doc::new(), &Images::new()).unwrap();
    assert!(import(&good[..good.len() / 2]).is_err());
    // kaputtes XML
    assert!(import(&mk_docx("<w:document", &[])).is_err());
    // Dokument ohne Text
    let e = import(&mk_docx(r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#, &[])).unwrap_err();
    assert!(!e.is_empty());
    // wilde Verschachtelung bricht nicht ab
    let deep = "<w:tbl><w:tr><w:tc>".repeat(200) + "<w:p/>" + &"</w:tc></w:tr></w:tbl>".repeat(200);
    let _ = import(&mk_docx(&body(&deep), &[]));
    // Text mit Sonderzeichen übersteht Hin- und Rückweg
    let mut doc = Doc::new();
    doc.stories.insert(BODY, Story { blocks: vec![Block::para(Para::with_text("Standard", "a < b & \"c\" > 'd' \u{1F600} ä"))] });
    let (back, _) = import(&export(&doc, &Images::new()).unwrap()).unwrap();
    assert!(all_text(&back).contains("a < b & \"c\" > 'd' \u{1F600} ä"));
}

#[test]
fn objekte_ohne_bild_werden_als_bild_geschrieben() {
    let mut doc = Doc::new();
    let id = doc.id();
    doc.frames.insert(id, Frame { kind: FrameKind::Drawing { strokes: vec![Stroke { color: 0xFFFF0000, w: 3.0, pts: vec![0.1, 0.1, 0.9, 0.9, 0.9, 0.2] }] }, w: 60.0, h: 30.0, anchor: Anchor::AsChar, ..Default::default() });
    doc.stories.insert(BODY, Story { blocks: vec![Block::para(Para { style: "Standard".into(), runs: vec![plain("vor "), inl(Inline::Frame(id)), plain(" nach")], ..Default::default() })] });
    doc.repair();
    let bytes = export(&doc, &Images::new()).unwrap();
    let parts = zip_parts(&bytes);
    let xml = String::from_utf8(parts["word/document.xml"].clone()).unwrap();
    assert!(xml.contains("<pic:pic") || xml.contains("<wps:wsp>"), "Objekt fehlt");
    assert!(parts.keys().any(|k| k.starts_with("word/media/")), "gezeichnetes Objekt fehlt");
    let (back, _) = import(&bytes).unwrap();
    assert!(all_text(&back).contains("vor") && all_text(&back).contains("nach"));
}

/// Von Hand: schreibt die reiche Probe nach `$DOCX_OUT` (z. B. zur Prüfung mit `soffice --convert-to pdf`).
#[test]
#[ignore]
fn von_hand_probe_schreiben() {
    let (doc, imgs) = rich_doc();
    let path = std::env::var("DOCX_OUT").unwrap_or_else(|_| "probe.docx".into());
    std::fs::write(path, export(&doc, &imgs).unwrap()).unwrap();
}

#[test]
fn word_zeilennummern_raster_und_umbruch_leeren() {
    let mut d = Doc::new();
    let mut p = Para::with_text("Standard", "Erste");
    p.p.line_count = Some(false);
    p.p.snap_grid = Some(false);
    let a = Attr { p: CharProps { break_clear: Some(BreakClear::All), ..Default::default() }, ..Default::default() };
    p.insert(5, &LINE_BREAK.to_string(), &a);
    p.insert(6, "Zweite", &Attr::default());
    d.stories.insert(BODY, Story::from_paras(vec![p]));
    d.set.line_numbers = true;
    d.set.line_numbers_every = 2;
    d.set.line_num.dist = 18.0;
    d.set.line_num.restart_page = true;
    d.styles.page_style_mut("Standard").unwrap().p.grid.mode = GridMode::Lines;
    d.styles.page_style_mut("Standard").unwrap().p.grid.lines = 40;
    let bytes = export(&d, &Default::default()).expect("Export");
    let (r, _) = import(&bytes).expect("Import");
    assert!(r.set.line_numbers);
    assert_eq!(r.set.line_numbers_every, 2);
    assert!((r.set.line_num.dist - 18.0).abs() < 0.1);
    assert!(r.set.line_num.restart_page);
    let para = r.body().blocks.iter().find_map(|b| match b {
        Block::Para(p) if p.text().contains("Erste") => Some(p.clone()),
        _ => None,
    }).unwrap();
    let f = r.styles.para_fmt(&para);
    assert!(!f.line_count && !f.snap_grid);
    assert!(para.runs.iter().any(|run| run.t.contains(LINE_BREAK) && run.a.p.break_clear == Some(BreakClear::All)), "{:?}", para.runs);
    let g = &r.styles.page_or_default("Standard").p.grid;
    assert_eq!(g.mode, GridMode::Lines);
    assert!((g.lines as i32 - 40).abs() <= 1, "{}", g.lines);
}

#[test]
fn zeicheneffekte_relief_betonung_blinken_rand_rundreise() {
    let mut doc = Doc::new();
    let mut a = Attr::default();
    a.p.relief = Some(Relief::Engraved);
    a.p.emphasis = Some(Emphasis::Circle);
    a.p.emphasis_below = Some(false);
    a.p.blink = Some(true);
    a.p.char_border = Some(Border::solid(1.0, 0xFF112233));
    a.p.char_border_pad = Some(2.0);
    let mut p = Para::with_text("Standard", "Effekt");
    p.runs[0].a = a;
    doc.story_mut(BODY).blocks = vec![Block::para(p)];
    let bytes = export(&doc, &Images::new()).unwrap();
    let (back, _) = import(&bytes).unwrap();
    let rc = &back.story(BODY).para(0).unwrap().runs[0].a.p;
    assert_eq!(rc.relief, Some(Relief::Engraved));
    assert_eq!((rc.emphasis, rc.emphasis_below), (Some(Emphasis::Circle), Some(false)));
    assert_eq!(rc.blink, Some(true));
    assert_eq!(rc.char_border.map(|b| b.color), Some(0xFF112233));
    assert_eq!(rc.char_border_pad, Some(2.0));
}

#[test]
fn dotx_hat_vorlagen_typ_und_laesst_sich_lesen() {
    let mut d = Doc::default();
    d.story_mut(BODY).blocks = vec![Block::para(Para::with_text("Standard", "Muster"))];
    let b = export_template(&d, &Default::default()).unwrap();
    let mut z = zip::ZipArchive::new(Cursor::new(&b[..])).unwrap();
    let mut ct = String::new();
    z.by_name("[Content_Types].xml").unwrap().read_to_string(&mut ct).unwrap();
    assert!(ct.contains("wordprocessingml.template.main+xml"));
    assert!(!ct.contains("wordprocessingml.document.main+xml"));
    let (r, _) = import(&b).unwrap();
    assert_eq!(r.body().para(0).unwrap().text(), "Muster");
}

#[test]
fn word_schreibrichtung_verkettung_und_notenlage() {
    let mut d = Doc::new();
    {
        let p = d.story_mut(BODY).para_mut(0).unwrap();
        p.insert(0, "שלום", &Attr::default());
        p.p.dir = Some(TextDir::Rtl);
    }
    let sa = story_with(&mut d, "Kette Anfang");
    let sb = d.new_story("Rahmeninhalt");
    let fa = Frame { kind: FrameKind::Text { story: sa, cols: Columns::default() }, w: 100.0, h: 50.0, anchor: Anchor::Para, ..Frame::default() };
    let fb = Frame { kind: FrameKind::Text { story: sb, cols: Columns::default() }, w: 100.0, h: 50.0, anchor: Anchor::Para, ..Frame::default() };
    let (a, b) = (d.id(), d.id());
    d.frames.insert(a, fa);
    d.frames.insert(b, fb);
    for id in [b, a] {
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Frame(id), &Attr::default());
    }
    assert!(crate::ownwrite::frames::chain(&mut d, a, b));
    d.set.footnotes.at_end = true;
    let bytes = export(&d, &Images::new()).unwrap();
    let parts = zip_parts(&bytes);
    let docxml = String::from_utf8_lossy(&parts["word/document.xml"]).into_owned();
    assert!(docxml.contains("<w:bidi/>"), "bidi geschrieben");
    assert!(docxml.contains("linkedTxbx"), "Folgefeld verweist auf die Kette");
    let (r, _) = import(&bytes).unwrap();
    assert!(all_paras(&r).iter().any(|p| p.p.dir == Some(TextDir::Rtl)));
    assert!(r.set.footnotes.at_end);
    let chained: Vec<_> = r.frames.values().filter(|f| f.next != 0).collect();
    assert_eq!(chained.len(), 1, "eine Verkettung");
    assert!(r.frames.values().all(|f| f.next & 0x8000_0000 == 0), "keine Marke übrig");
    assert!(all_text(&r).contains("Kette Anfang"));
}

#[test]
fn papierschacht_rundreise() {
    let mut d = Doc::new();
    d.styles.page_style_mut("Standard").unwrap().p.tray = "Schacht 3".into();
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let t: Vec<String> = r.styles.page.iter().map(|p| p.p.tray.clone()).collect();
    assert!(t.iter().any(|x| x == "Schacht 3"), "{t:?}");
}

#[test]
fn kommentar_formatierung_rundreise() {
    let mut d = Doc::new();
    d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Text zum Kommentieren")]));
    crate::ownwrite::notes::add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 4), "Hans", "2024-04-02T09:30", "Das ist [b]wichtig[/b]\nZeile [i]zwei[/i] [u]hier[/u]");
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    assert_eq!(r.comments.len(), 1);
    assert_eq!(r.comments[0].text, "Das ist [b]wichtig[/b]\nZeile [i]zwei[/i] [u]hier[/u]");
}

#[test]
fn zweizeilig_mit_klammern_rundreise() {
    let mut doc = Doc::new();
    let mut p = Para::with_text("Standard", "ABCD");
    p.runs[0].a.p.two_lines = Some(true);
    p.runs[0].a.p.two_brackets = Some(3);
    doc.story_mut(BODY).blocks = vec![Block::para(p)];
    let bytes = export(&doc, &Images::new()).unwrap();
    let (back, _) = import(&bytes).unwrap();
    let rc = &back.story(BODY).para(0).unwrap().runs[0].a.p;
    assert_eq!((rc.two_lines, rc.two_brackets), (Some(true), Some(3)));
}

fn doc_with_frame(fr: Frame) -> Doc {
    let mut doc = Doc::new();
    let id = doc.id();
    doc.frames.insert(id, fr);
    doc.stories.insert(BODY, Story { blocks: vec![Block::para(Para { style: "Standard".into(), runs: vec![plain("vor "), inl(Inline::Frame(id)), plain(" nach")], ..Default::default() })] });
    doc.repair();
    doc
}

fn first_frame(d: &Doc) -> &Frame {
    d.frames.values().next().expect("Rahmen")
}

#[test]
fn diagramm_wird_als_c_chart_mit_tabelle_geschrieben_und_gelesen() {
    use crate::ownwrite::chart::{ChartOpts, DataLabel, LegendPos, Stack};
    let data: Vec<Vec<String>> = vec![
        vec!["".into(), "Nord".into(), "Süd".into()],
        vec!["Q1".into(), "10".into(), "7,5".into()],
        vec!["Q2".into(), "12".into(), "9".into()],
        vec!["Q3".into(), "8".into(), "11".into()],
    ];
    let mut opts = ChartOpts::default();
    opts.stack = Stack::Stacked;
    opts.x_title = "Quartal".into();
    opts.y_title = "Umsatz".into();
    opts.y_min = Some(0.0);
    opts.y_max = Some(30.0);
    opts.legend_pos = LegendPos::Right;
    opts.labels = DataLabel::Value;
    opts.colors = vec![0xFFAA0000, 0xFF00AA00];
    let kinds = [ChartKind::Bar, ChartKind::HBar, ChartKind::Line, ChartKind::Area, ChartKind::Pie, ChartKind::Donut, ChartKind::Scatter, ChartKind::Bubble, ChartKind::Radar, ChartKind::Stock, ChartKind::BarLine];
    for kind in kinds {
        let fr = Frame { kind: FrameKind::Chart { kind, title: "Umsatz je Quartal".into(), data: data.clone(), legend: true }, chart: opts.clone(), w: 300.0, h: 180.0, anchor: Anchor::AsChar, ..Default::default() };
        let doc = doc_with_frame(fr);
        let bytes = export(&doc, &Images::new()).unwrap();
        let parts = zip_parts(&bytes);
        assert!(parts.contains_key("word/charts/chart1.xml"), "{kind:?}: chart1.xml fehlt");
        assert!(parts.keys().any(|k| k.starts_with("word/embeddings/") && k.ends_with(".xlsx")), "{kind:?}: Tabelle fehlt");
        assert!(parts.contains_key("word/charts/_rels/chart1.xml.rels"));
        assert!(!parts.keys().any(|k| k.starts_with("word/media/")), "{kind:?}: kein Bild erwartet");
        let xml = String::from_utf8(parts["word/charts/chart1.xml"].clone()).unwrap();
        roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{kind:?}: {e}\n{xml}"));
        let ct = String::from_utf8(parts["[Content_Types].xml"].clone()).unwrap();
        assert!(ct.contains("drawingml.chart+xml") && ct.contains("Extension=\"xlsx\""), "{ct}");
        let docx = String::from_utf8(parts["word/document.xml"].clone()).unwrap();
        assert!(docx.contains("c:chart"), "{kind:?}");
        // Tabelle ist eine gültige ZIP-Datei
        let xl = parts.iter().find(|(k, _)| k.ends_with(".xlsx")).unwrap().1;
        assert!(zip::ZipArchive::new(Cursor::new(xl.as_slice())).is_ok());
        // zurücklesen
        let (back, _) = import(&bytes).unwrap();
        let f = first_frame(&back);
        match &f.kind {
            FrameKind::Chart { kind: k, title, data: d, legend } => {
                assert_eq!(*k, kind, "Art");
                assert_eq!(title, "Umsatz je Quartal");
                assert!(*legend);
                assert!(d.len() >= 4, "{kind:?}: {d:?}");
                if !matches!(kind, ChartKind::Bubble | ChartKind::Scatter | ChartKind::Pie | ChartKind::Donut) {
                    assert_eq!(d[1][0], "Q1");
                }
                assert_eq!(d[1][1], "10");
            }
            other => panic!("{kind:?}: {other:?}"),
        }
        if matches!(kind, ChartKind::Bar | ChartKind::Line | ChartKind::Area | ChartKind::HBar) {
            assert_eq!(f.chart.stack, Stack::Stacked, "{kind:?}");
            assert_eq!(f.chart.y_title, "Umsatz");
            assert_eq!(f.chart.x_title, "Quartal");
            assert_eq!(f.chart.y_max, Some(30.0));
            assert_eq!(f.chart.legend_pos, LegendPos::Right);
            assert_eq!(f.chart.colors.first().copied(), Some(0xFFAA0000));
        }
        if kind == ChartKind::Pie {
            assert_eq!(f.chart.colors.get(1).copied(), Some(0xFF00AA00), "Kreis: Farbe je Stück");
        }
        let _ = zip::ZipArchive::new(Cursor::new(bytes.as_slice())).unwrap();
    }
}

#[test]
fn formel_wird_als_omml_geschrieben_und_gelesen() {
    for src in ["\\frac{a+b}{2}", "x^{2}+y_{i}", "\\sqrt{x}", "\\sqrt[3]{x+1}", "\\sum_{i=1}^{n} x_{i}", "\\left( a+b \\right)", "\\int_{0}^{1} f", "\\lim_{n} a", "\\begin{pmatrix} a & b \\\\ c & d \\end{pmatrix}", "\\alpha+\\beta", "\\vec{v}+\\bar{w}"] {
        let doc = doc_with_frame(Frame { kind: FrameKind::Formula { src: src.into() }, w: 80.0, h: 30.0, anchor: Anchor::AsChar, ..Default::default() });
        let bytes = export(&doc, &Images::new()).unwrap();
        let parts = zip_parts(&bytes);
        let xml = String::from_utf8(parts["word/document.xml"].clone()).unwrap();
        assert!(xml.contains("<m:oMath>"), "{src}: kein OMML");
        assert!(!parts.keys().any(|k| k.starts_with("word/media/")), "{src}: Bild statt OMML");
        roxmltree::Document::parse(&xml).unwrap_or_else(|e| panic!("{src}: {e}"));
        let (back, _) = import(&bytes).unwrap();
        let f = first_frame(&back);
        let FrameKind::Formula { src: s2 } = &f.kind else { panic!("{src}: {:?}", f.kind) };
        // gleiche Struktur: erneut geparst und gesetzt ergibt gleich große Formeln
        let (a, b) = (crate::math::layout(src, 12.0), crate::math::layout(s2, 12.0));
        assert!((a.w - b.w).abs() < 0.6 && (a.h - b.h).abs() < 0.6, "{src} -> {s2}: {}x{} gegen {}x{}", a.w, a.h, b.w, b.h);
        assert!(crate::math::parse(s2).errors.is_empty(), "{src} -> {s2}");
    }
    // Text im Absatz bleibt erhalten
    let doc = doc_with_frame(Frame { kind: FrameKind::Formula { src: "x^2".into() }, w: 60.0, h: 30.0, anchor: Anchor::AsChar, ..Default::default() });
    let (back, _) = import(&export(&doc, &Images::new()).unwrap()).unwrap();
    assert!(all_text(&back).contains("vor") && all_text(&back).contains("nach"));
    // leere Formel: kein Absturz
    let doc = doc_with_frame(Frame { kind: FrameKind::Formula { src: "".into() }, w: 60.0, h: 30.0, anchor: Anchor::AsChar, ..Default::default() });
    assert!(export(&doc, &Images::new()).is_ok());
}

#[test]
fn schriftgrafik_wird_als_wordart_geschrieben_und_gelesen() {
    for curve in [0.0f32, 0.5, 1.0, -0.6] {
        let doc = doc_with_frame(Frame { kind: FrameKind::Fontwork { text: "Hallo Welt".into(), font: "OwnDraw Serif".into(), fill: 0xFF3050A0, stroke: 0xFF102030, curve }, w: 200.0, h: 80.0, anchor: Anchor::AsChar, ..Default::default() });
        let bytes = export(&doc, &Images::new()).unwrap();
        let parts = zip_parts(&bytes);
        let xml = String::from_utf8(parts["word/document.xml"].clone()).unwrap();
        assert!(xml.contains("prstTxWarp"), "keine Textverformung");
        assert!(!parts.keys().any(|k| k.starts_with("word/media/")), "Bild statt WordArt");
        roxmltree::Document::parse(&xml).unwrap();
        let (back, _) = import(&bytes).unwrap();
        let f = first_frame(&back);
        let FrameKind::Fontwork { text, fill, stroke, curve: c2, .. } = &f.kind else { panic!("{:?}", f.kind) };
        assert_eq!(text, "Hallo Welt");
        assert_eq!(*fill, 0xFF3050A0);
        assert_eq!(*stroke, 0xFF102030);
        assert!((c2 - curve).abs() < 0.01, "Krümmung {curve} -> {c2}");
    }
}

#[test]
fn verankerte_formel_wird_als_omath_im_textfeld_geschrieben_und_gelesen() {
    let doc = doc_with_frame(Frame { kind: FrameKind::Formula { src: "\\frac{a+b}{2}".into() }, w: 80.0, h: 30.0, anchor: Anchor::Para, ..Default::default() });
    let bytes = export(&doc, &Images::new()).unwrap();
    let parts = zip_parts(&bytes);
    let xml = String::from_utf8(parts["word/document.xml"].clone()).unwrap();
    assert!(xml.contains("<m:oMathPara>") && xml.contains("<wp:anchor"), "kein natives OMML im Anker");
    assert!(!parts.keys().any(|k| k.starts_with("word/media/")), "Bild statt OMML");
    roxmltree::Document::parse(&xml).unwrap();
    let (back, _) = import(&bytes).unwrap();
    assert!(back.frames.values().any(|f| matches!(&f.kind, FrameKind::Formula { src } if src.contains("frac"))), "Formel nicht zurückgelesen");
}

#[test]
fn zeichenrahmen_schatten_rundlauf_in_docx_und_odt() {
    let mut d = Doc::new();
    let mut r = plain("Rahmen mit Schatten");
    r.a.p.char_border = Some(Border::solid(1.0, 0xFF336699));
    r.a.p.char_border_pad = Some(2.0);
    r.a.p.char_border_shadow = Some(3.0);
    r.a.p.char_border_shadow_color = Some(0xFF778899);
    d.stories.insert(BODY, Story { blocks: vec![Block::para(Para { style: "Standard".into(), runs: vec![r], ..Default::default() })] });
    d.repair();
    let (back, _) = import(&export(&d, &Images::new()).unwrap()).unwrap();
    let p = &all_paras(&back)[0].runs[0].a.p;
    assert!(p.char_border_shadow.is_some_and(|s| s > 0.0), "Schatten fehlt");
    assert_eq!(p.char_border_shadow_color, Some(0xFF336699), "Word-Schatten hat die Rahmenfarbe");
    // ohne Schatten bleibt er aus
    d.story_mut(BODY).blocks.iter_mut().for_each(|b| {
        if let Block::Para(p) = b {
            std::sync::Arc::make_mut(p).runs[0].a.p.char_border_shadow = None;
        }
    });
    let (back, _) = import(&export(&d, &Images::new()).unwrap()).unwrap();
    assert!(all_paras(&back)[0].runs[0].a.p.char_border_shadow.is_none());
}

#[test]
fn opentype_merkmale_rundreise() {
    let mut doc = Doc::new();
    let mut p = Para::with_text("Standard", "Office 2024");
    p.runs[0].a.p.font = Some("OwnDraw Office:dlig".into());
    p.runs[0].a.p.feat_liga = Some(true);
    p.runs[0].a.p.feat_tabular = Some(true);
    p.runs[0].a.p.font_features = Some("onum&ss03".into());
    doc.story_mut(BODY).blocks = vec![Block::para(p)];
    let bytes = export(&doc, &Images::new()).unwrap();
    let parts = zip_parts(&bytes);
    let xml = String::from_utf8_lossy(&parts["word/document.xml"]).to_string();
    assert!(xml.contains(r#"w14:ligatures w14:val="standardDiscretional""#) && xml.contains("oldStyle") && xml.contains("tabular") && xml.contains(r#"w14:id="3""#), "{xml}");
    assert!(!xml.contains(":dlig"), "Schriftname ohne Merkmale");
    let (back, _) = import(&bytes).unwrap();
    let rc = &back.story(BODY).para(0).unwrap().runs[0].a.p;
    assert_eq!((rc.feat_liga, rc.feat_tabular), (Some(true), Some(true)));
    let v = crate::ownwrite::otl::of_props(rc);
    for t in ["dlig", "onum", "ss03"] {
        assert_eq!(crate::ownwrite::otl::get(&v, t), Some(1), "{t}");
    }
}
