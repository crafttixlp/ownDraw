//! Tests für ODT: Rundreise, Standard-Stil, Paketaufbau, Robustheit.

use super::{export, export_flat, export_template, import};
use crate::ownwrite::io::Images;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use crate::ownwrite::style::*;
use std::io::{Cursor, Read, Write};

const NS: &str = "xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\" xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\" xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\"";

fn png() -> Vec<u8> {
    let mut pm = tiny_skia::Pixmap::new(6, 4).unwrap();
    pm.fill(tiny_skia::Color::from_rgba8(200, 30, 30, 255));
    pm.encode_png().unwrap()
}

fn attr(f: impl FnOnce(&mut CharProps)) -> Attr {
    let mut a = Attr::default();
    f(&mut a.p);
    a
}

fn set_text(doc: &mut Doc, story: u32, text: &str) {
    let st = doc.story_mut(story);
    st.blocks = vec![Block::para(Para::with_text("Tabelleninhalt", text))];
}

fn cell(doc: &mut Doc, text: &str) -> Cell {
    let s = doc.new_story("Tabelleninhalt");
    set_text(doc, s, text);
    Cell { story: s, ..Default::default() }
}

fn all_paras(doc: &Doc) -> Vec<&Para> {
    let mut v = Vec::new();
    for st in doc.stories.values() {
        for b in &st.blocks {
            if let Block::Para(p) = b {
                v.push(&**p);
            }
        }
    }
    v
}

fn all_runs(doc: &Doc) -> Vec<&Run> {
    all_paras(doc).into_iter().flat_map(|p| p.runs.iter()).collect()
}

fn inlines(doc: &Doc) -> Vec<&Inline> {
    all_runs(doc).into_iter().filter_map(|r| r.a.inl.as_ref()).collect()
}

fn body_para<'a>(doc: &'a Doc, i: usize) -> &'a Para {
    doc.body().para(i).unwrap_or_else(|| panic!("Absatz {i} fehlt"))
}

/// Ein Dokument mit (fast) allem, was das Modell kann.
fn rich() -> (Doc, Images) {
    let mut d = Doc::new();
    let mut imgs = Images::new();
    imgs.insert("img/rot.png".into(), png());
    d.meta.title = "Probe".into();
    d.meta.author = "Erika".into();
    d.meta.keywords = "a, b".into();
    d.meta.created = "2024-03-01T10:00".into();
    d.set.lang = "de-DE".into();
    d.set.line_numbers = true;
    d.set.line_numbers_every = 5;
    // eigene Vorlage mit Formatierung
    d.styles.para.push(ParaStyle {
        name: "Mein Stil".into(),
        parent: "Textkörper".into(),
        c: CharProps { size: Some(15.0), color: Some(0xFF336699), italic: Some(true), ..Default::default() },
        p: ParaProps { align: Some(Align::Right), indent_left: Some(28.3465), space_before: Some(4.0), ..Default::default() },
        user: true,
        ..Default::default()
    });
    d.styles.chr.push(CharStyle { name: "Betont Rot".into(), c: CharProps { color: Some(0xFFCC0000), bold: Some(true), ..Default::default() }, user: true, ..Default::default() });
    // Kopf-/Fußzeile mit Seitenzahl
    let hs = d.new_story("Kopfzeile");
    d.story_mut(hs).blocks = vec![Block::para({
        let mut p = Para::with_text("Kopfzeile", "Seite ");
        p.insert_inline(6, Inline::Field(Field::PageNumber { offset: 0 }), &Attr::default());
        p
    })];
    let fs = d.new_story("Fußzeile");
    d.story_mut(fs).blocks = vec![Block::para(Para::with_text("Fußzeile", "Fuß"))];
    let std = d.styles.page_style_mut("Standard").unwrap();
    std.p.header.on = true;
    std.p.header.story = hs;
    std.p.footer.on = true;
    std.p.footer.story = fs;

    let mut blocks: Vec<Block> = Vec::new();
    blocks.push(Block::para(Para::with_text("Überschrift 1", "Titel ÄÖÜ & <Test>")));
    // Absatz mit Direktformatierung, Link, Textmarke, Feldern
    let mut p = Para::new("Textkörper");
    p.runs.push(Run::plain("Normal "));
    p.runs.push(Run::new("fett", attr(|c| c.bold = Some(true))));
    p.runs.push(Run::plain(" "));
    p.runs.push(Run::new("kursiv rot", attr(|c| {
        c.italic = Some(true);
        c.color = Some(0xFFFF0000);
        c.size = Some(18.0);
        c.underline = Some(LineKind::Single);
    })));
    p.runs.push(Run::plain(" "));
    p.runs.push(Run::new("Zeichenvorlage", Attr { cs: "Betont Rot".into(), ..Default::default() }));
    p.runs.push(Run::plain(" "));
    p.runs.push(Run::new("Link", Attr { link: "https://example.org/?a=1&b=2".into(), ..Default::default() }));
    p.runs.push(Run::inline(Inline::Bookmark("Marke1".into()), Attr::default()));
    p.runs.push(Run::plain(" x"));
    p.runs.push(Run::inline(Inline::BookmarkEnd("Marke1".into()), Attr::default()));
    p.runs.push(Run::plain(" Datum "));
    p.runs.push(Run::inline(Inline::Field(Field::Date { fixed: Some("2024-05-17".into()), fmt: "TT.MM.JJJJ".into() }), Attr::default()));
    p.runs.push(Run::plain(" Seite "));
    p.runs.push(Run::inline(Inline::Field(Field::PageNumber { offset: 0 }), Attr::default()));
    p.runs.push(Run::plain(&format!(" Zeilen{}umbruch  zwei  Leerzeichen\tTab", LINE_BREAK)));
    blocks.push(Block::para(p));
    // Absatz mit eigener Vorlage und Direktformat
    let mut p = Para::with_text("Mein Stil", "Eigene Vorlage");
    p.p.align = Some(Align::Center);
    blocks.push(Block::para(p));
    // Liste zweistufig
    for (lv, t) in [(0u8, "Eins"), (1, "Eins-A"), (1, "Eins-B"), (0, "Zwei")] {
        let mut p = Para::with_text("Liste", t);
        p.p.list = Some(LIST_BULLET.into());
        p.level = lv;
        blocks.push(Block::para(p));
    }
    for t in ["Erstens", "Zweitens"] {
        let mut p = Para::with_text("Liste", t);
        p.p.list = Some(LIST_NUMBER.into());
        blocks.push(Block::para(p));
    }
    // Tabelle mit verbundener und geschachtelter Zelle
    let mut t = Table { cols: vec![100.0, 120.0, 140.0], ..Default::default() };
    t.p.header_rows = 1;
    let mut r0 = Row::default();
    let mut c = cell(&mut d, "Kopf verbunden");
    c.cs = 2;
    c.p.bg = 0xFFDDDDDD;
    r0.cells.push(c);
    let mut cov = cell(&mut d, "");
    cov.covered = true;
    r0.cells.push(cov);
    r0.cells.push(cell(&mut d, "Kopf 3"));
    let mut r1 = Row::default();
    for x in ["A1", "B1", "C1"] {
        r1.cells.push(cell(&mut d, x));
    }
    let mut r2 = Row::default();
    r2.cells.push(cell(&mut d, "A2"));
    r2.cells.push(cell(&mut d, "B2"));
    // geschachtelt
    let inner_story = d.new_story("Tabelleninhalt");
    let ic1 = cell(&mut d, "in1");
    let ic2 = cell(&mut d, "in2");
    let inner = Table { cols: vec![30.0, 30.0], rows: vec![Row { cells: vec![ic1, ic2], ..Default::default() }], ..Default::default() };
    d.story_mut(inner_story).blocks = vec![Block::table(inner), Block::para(Para::with_text("Tabelleninhalt", "nach innen"))];
    r2.cells.push(Cell { story: inner_story, ..Default::default() });
    t.rows = vec![r0, r1, r2];
    blocks.push(Block::table(t));
    // Bild
    let img = d.id();
    d.frames.insert(img, Frame {
        kind: FrameKind::Image(Image { file: "img/rot.png".into(), nat_w: 6.0, nat_h: 4.0, ..Default::default() }),
        w: 90.0,
        h: 60.0,
        alt: "Rotes Bild".into(),
        anchor: Anchor::AsChar,
        ..Default::default()
    });
    let mut p = Para::with_text("Standard", "Bild: ");
    p.runs.push(Run::inline(Inline::Frame(img), Attr::default()));
    blocks.push(Block::para(p));
    // Textrahmen
    let ts = d.new_story("Rahmeninhalt");
    set_text(&mut d, ts, "Im Rahmen");
    let tf = d.id();
    d.frames.insert(tf, Frame {
        name: "Kasten".into(),
        kind: FrameKind::Text { story: ts, cols: Columns::default() },
        w: 150.0,
        h: 50.0,
        anchor: Anchor::Para,
        wrap: Wrap::Parallel,
        halign: HAlign::Right,
        bg: 0xFFFFFFCC,
        ..Default::default()
    });
    let mut p = Para::with_text("Standard", "Mit Textrahmen");
    p.runs.push(Run::inline(Inline::Frame(tf), Attr::default()));
    blocks.push(Block::para(p));
    // Fußnote + Kommentar
    let ns = d.new_story("Fußnote");
    set_text(&mut d, ns, "Text der Fußnote");
    let nid = d.id();
    d.notes.insert(nid, Note { end: false, story: ns, label: String::new() });
    let cid = d.id();
    d.comments.push(Comment { id: cid, author: "Hans".into(), time: "2024-04-02T09:30".into(), text: "Bitte prüfen".into(), replies: vec![Reply { author: "Erika".into(), time: "2024-04-02T10:00".into(), text: "Erledigt".into() }], done: false });
    let mut p = Para::new("Textkörper");
    p.runs.push(Run::plain("Vor der Note"));
    p.runs.push(Run::inline(Inline::Note(nid), Attr::default()));
    p.runs.push(Run::new(" kommentiert", Attr { cmt: cid, ..Default::default() }));
    p.runs.push(Run::plain(" danach"));
    blocks.push(Block::para(p));
    // Bereich mit zwei Spalten
    let sid = d.id();
    d.sections.insert(sid, Section { name: "Zweispaltig".into(), cols: Columns { n: 2, gap: 20.0, sep: Border::NONE, widths: vec![], ..Default::default() }, ..Default::default() });
    for t in ["Spalte Absatz eins", "Spalte Absatz zwei"] {
        let mut p = Para::with_text("Textkörper", t);
        p.sec = sid;
        blocks.push(Block::para(p));
    }
    // nachverfolgte Änderung
    let rid = d.id();
    d.revs.push(Rev { id: rid, author: "Prüfer".into(), time: "2024-05-01T12:00".into(), comment: String::new() });
    let mut p = Para::new("Textkörper");
    p.runs.push(Run::plain("Alt "));
    p.runs.push(Run::new("eingefügt", Attr { ins: rid, ..Default::default() }));
    p.runs.push(Run::plain(" Ende"));
    blocks.push(Block::para(p));
    // Seitenvorlagenwechsel
    let mut p = Para::with_text("Textkörper", "Querformatseite");
    p.p.break_before = Some(Break::Page);
    p.p.page_style = Some("Querformat".into());
    blocks.push(Block::para(p));
    d.story_mut(BODY).blocks = blocks;
    d.repair();
    (d, imgs)
}

fn zip_entries(bytes: &[u8]) -> Vec<(String, zip::CompressionMethod, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut v = Vec::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut b = Vec::new();
        f.read_to_end(&mut b).unwrap();
        v.push((f.name_raw().iter().map(|&c| c as char).collect::<String>(), f.compression(), b));
    }
    v
}

fn make_zip(files: &[(&str, &str)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (n, c) in files {
        w.start_file(*n, o).unwrap();
        w.write_all(c.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn find_para<'a>(doc: &'a Doc, text: &str) -> &'a Para {
    all_paras(doc).into_iter().find(|p| p.text().contains(text)).unwrap_or_else(|| panic!("Absatz mit „{text}“ fehlt"))
}

#[test]
fn paketaufbau_und_xml() {
    let (d, imgs) = rich();
    let bytes = export(&d, &imgs).unwrap();
    let e = zip_entries(&bytes);
    assert_eq!(e[0].0, "mimetype");
    assert_eq!(e[0].1, zip::CompressionMethod::Stored);
    assert_eq!(String::from_utf8_lossy(&e[0].2), "application/vnd.oasis.opendocument.text");
    let names: Vec<&str> = e.iter().map(|x| x.0.as_str()).collect();
    for n in ["META-INF/manifest.xml", "content.xml", "styles.xml", "meta.xml", "settings.xml"] {
        assert!(names.contains(&n), "{n} fehlt: {names:?}");
    }
    assert!(names.iter().any(|n| n.starts_with("Pictures/")), "kein Bild im Paket");
    for (n, _, b) in &e {
        if n.ends_with(".xml") {
            let s = String::from_utf8(b.clone()).unwrap();
            roxmltree::Document::parse(&s).unwrap_or_else(|er| panic!("{n} nicht parsebar: {er}"));
        }
    }
    let man = String::from_utf8_lossy(&e.iter().find(|x| x.0 == "META-INF/manifest.xml").unwrap().2).to_string();
    assert!(man.contains("content.xml") && man.contains("Pictures/"));
}

#[test]
fn rundreise_reiches_dokument() {
    let (d, imgs) = rich();
    let bytes = export(&d, &imgs).unwrap();
    let (r, rimgs) = import(&bytes).unwrap();

    // Metadaten, Einstellungen
    assert_eq!(r.meta.title, "Probe");
    assert_eq!(r.meta.author, "Erika");
    assert_eq!(r.meta.keywords, "a, b");
    assert_eq!(r.meta.created, "2024-03-01T10:00");
    assert!(r.set.line_numbers);
    assert_eq!(r.set.line_numbers_every, 5);

    // Überschrift und Sonderzeichen
    let h = body_para(&r, 0);
    assert_eq!(h.style, "Überschrift 1");
    assert_eq!(h.text(), "Titel ÄÖÜ & <Test>");

    // Direktformatierung, Zeichenvorlage, Link
    let rs = all_runs(&r);
    assert!(rs.iter().any(|x| x.t == "fett" && x.a.p.bold == Some(true)), "fett fehlt");
    let k = rs.iter().find(|x| x.t.contains("kursiv rot")).expect("kursiv rot");
    assert_eq!(k.a.p.italic, Some(true));
    assert_eq!(k.a.p.color, Some(0xFFFF0000));
    assert_eq!(k.a.p.size, Some(18.0));
    assert_eq!(k.a.p.underline, Some(LineKind::Single));
    assert!(rs.iter().any(|x| x.t.contains("Zeichenvorlage") && x.a.cs == "Betont Rot"));
    assert!(rs.iter().any(|x| x.t == "Link" && x.a.link == "https://example.org/?a=1&b=2"));
    let cs = r.styles.chr.iter().find(|c| c.name == "Betont Rot").expect("Zeichenvorlage erhalten");
    assert_eq!(cs.c.color, Some(0xFFCC0000));
    assert_eq!(cs.c.bold, Some(true));

    // Textmarken, Felder, Umbruch/Leerzeichen/Tab
    let ils = inlines(&r);
    assert!(ils.iter().any(|i| matches!(i, Inline::Bookmark(n) if n == "Marke1")));
    assert!(ils.iter().any(|i| matches!(i, Inline::BookmarkEnd(n) if n == "Marke1")));
    assert!(ils.iter().any(|i| matches!(i, Inline::Field(Field::Date { fixed: Some(f), .. }) if f == "2024-05-17")));
    assert!(ils.iter().any(|i| matches!(i, Inline::Field(Field::PageNumber { .. }))));
    let p = find_para(&r, "Zeilen");
    assert!(p.text().contains(&format!("Zeilen{}umbruch  zwei  Leerzeichen\tTab", LINE_BREAK)), "{:?}", p.text());

    // eigene Vorlage
    let ms = r.styles.para_style("Mein Stil").expect("Mein Stil");
    assert_eq!(ms.parent, "Textkörper");
    assert_eq!(ms.c.size, Some(15.0));
    assert_eq!(ms.c.color, Some(0xFF336699));
    assert_eq!(ms.p.align, Some(Align::Right));
    let ep = find_para(&r, "Eigene Vorlage");
    assert_eq!(ep.style, "Mein Stil");
    assert_eq!(ep.p.align, Some(Align::Center));

    // Listen
    let l0 = find_para(&r, "Eins");
    let l1 = find_para(&r, "Eins-A");
    assert_eq!((l0.level, l1.level), (0, 1));
    assert!(!l0.p.list.clone().unwrap_or_default().is_empty());
    assert_eq!(l0.p.list, l1.p.list);
    let n1 = find_para(&r, "Erstens");
    assert_ne!(n1.p.list, l0.p.list);
    let ls = r.styles.list_style(&n1.p.list.clone().unwrap()).expect("Nummerierungsvorlage");
    assert_eq!(ls.level(0).kind, NumKind::Arabic);

    // Tabelle
    let t = r.body().blocks.iter().find_map(|b| b.as_table()).expect("Tabelle");
    assert_eq!((t.nrows(), t.ncols()), (3, 3));
    assert_eq!(t.p.header_rows, 1);
    assert_eq!(t.rows[0].cells[0].cs, 2);
    assert!(t.rows[0].cells[1].covered);
    assert_eq!(t.rows[0].cells[0].p.bg, 0xFFDDDDDD);
    assert_eq!(r.story(t.rows[0].cells[0].story).plain(), "Kopf verbunden");
    assert_eq!(r.story(t.rows[1].cells[2].story).plain(), "C1");
    let ci = &r.story(t.rows[2].cells[2].story);
    let nested = ci.blocks.iter().find_map(|b| b.as_table()).expect("geschachtelte Tabelle");
    assert_eq!(nested.ncols(), 2);
    assert_eq!(r.story(nested.rows[0].cells[1].story).plain(), "in2");
    assert!((t.cols[0] - 100.0).abs() < 0.5 && (t.cols[2] - 140.0).abs() < 0.5, "{:?}", t.cols);

    // Bild
    let img = r.frames.values().find(|f| matches!(f.kind, FrameKind::Image(_))).expect("Bild");
    assert!((img.w - 90.0).abs() < 0.2 && (img.h - 60.0).abs() < 0.2);
    assert_eq!(img.alt, "Rotes Bild");
    if let FrameKind::Image(i) = &img.kind {
        assert_eq!(rimgs.get(&i.file), Some(&png()));
    }

    // Textrahmen
    let tf = r.frames.values().find(|f| f.name == "Kasten").expect("Textrahmen");
    assert!(matches!(tf.kind, FrameKind::Text { .. }));
    assert_eq!(tf.anchor, Anchor::Para);
    assert_eq!(tf.halign, HAlign::Right);
    assert_eq!(tf.bg, 0xFFFFFFCC);
    assert_eq!(r.story(tf.story().unwrap()).plain(), "Im Rahmen");

    // Fußnote
    assert_eq!(r.notes.len(), 1);
    let note = r.notes.values().next().unwrap();
    assert!(!note.end);
    assert_eq!(r.story(note.story).plain(), "Text der Fußnote");

    // Kommentar
    assert_eq!(r.comments.len(), 1);
    let c = &r.comments[0];
    assert_eq!((c.author.as_str(), c.text.as_str()), ("Hans", "Bitte prüfen"));
    assert_eq!(c.time, "2024-04-02T09:30");
    assert_eq!(c.replies.len(), 1);
    assert_eq!(c.replies[0].text, "Erledigt");
    assert!(rs.iter().any(|x| x.t.contains("kommentiert") && x.a.cmt == c.id));

    // Bereich
    let sp = find_para(&r, "Spalte Absatz eins");
    assert_ne!(sp.sec, 0);
    let sec = &r.sections[&sp.sec];
    assert_eq!(sec.name, "Zweispaltig");
    assert_eq!(sec.cols.n, 2);
    assert_eq!(find_para(&r, "Spalte Absatz zwei").sec, sp.sec);

    // nachverfolgte Änderung
    assert_eq!(r.revs.len(), 1);
    assert_eq!(r.revs[0].author, "Prüfer");
    assert_eq!(r.revs[0].time, "2024-05-01T12:00");
    let rv = rs.iter().find(|x| x.t.contains("eingefügt")).unwrap();
    assert_eq!(rv.a.ins, r.revs[0].id);

    // Seitenvorlagen, Kopf-/Fußzeile
    let std = r.styles.page_style("Standard").expect("Standard");
    assert!(std.p.header.on && std.p.footer.on);
    assert!((std.p.w - 595.28).abs() < 0.5);
    let hs = r.story(std.p.header.story);
    assert!(hs.plain().starts_with("Seite "), "{:?}", hs.plain());
    assert!(hs.blocks.iter().filter_map(|b| b.as_para()).any(|p| p.runs.iter().any(|x| matches!(x.a.inl, Some(Inline::Field(Field::PageNumber { .. }))))));
    assert_eq!(r.story(std.p.footer.story).plain(), "Fuß");
    let q = r.styles.page_style("Querformat").expect("Querformat");
    assert!(q.p.w > q.p.h);
    let sw = find_para(&r, "Querformatseite");
    assert_eq!(sw.p.page_style.as_deref(), Some("Querformat"));
}

#[test]
fn rundreise_zweimal_stabil() {
    let (d, imgs) = rich();
    let b1 = export(&d, &imgs).unwrap();
    let (r1, i1) = import(&b1).unwrap();
    let b2 = export(&r1, &i1).unwrap();
    let (r2, _) = import(&b2).unwrap();
    assert_eq!(r1.body().plain(), r2.body().plain());
    assert_eq!(r1.styles.para.len(), r2.styles.para.len());
    assert_eq!(r1.styles.page.len(), r2.styles.page.len());
    assert_eq!(r1.frames.len(), r2.frames.len());
    assert_eq!(r1.notes.len(), r2.notes.len());
    assert_eq!(r1.comments, r2.comments);
    let strip = |d: &Doc| all_paras(d).iter().map(|p| (p.style.clone(), p.level, p.text())).collect::<Vec<_>>();
    assert_eq!(strip(&r1), strip(&r2));
}

const LO_STYLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-styles NS><office:styles>\
<style:default-style style:family=\"paragraph\"><style:paragraph-properties fo:orphans=\"2\" fo:widows=\"2\"/><style:text-properties style:font-name=\"Liberation Serif\" fo:font-size=\"12pt\" fo:language=\"de\" fo:country=\"DE\"/></style:default-style>\
<style:style style:name=\"Standard\" style:family=\"paragraph\" style:class=\"text\"/>\
<style:style style:name=\"Heading\" style:family=\"paragraph\" style:parent-style-name=\"Standard\" style:next-style-name=\"Text_20_body\" style:class=\"text\"><style:text-properties style:font-name=\"Liberation Sans\" fo:font-size=\"14pt\"/></style:style>\
<style:style style:name=\"Heading_20_1\" style:display-name=\"Heading 1\" style:family=\"paragraph\" style:parent-style-name=\"Heading\" style:next-style-name=\"Text_20_body\" style:default-outline-level=\"1\"><style:text-properties fo:font-size=\"130%\" fo:font-weight=\"bold\"/></style:style>\
<style:style style:name=\"Text_20_body\" style:display-name=\"Text body\" style:family=\"paragraph\" style:parent-style-name=\"Standard\"><style:paragraph-properties fo:margin-top=\"0cm\" fo:margin-bottom=\"0.247cm\"/></style:style>\
<style:style style:name=\"Strong_20_Emphasis\" style:display-name=\"Strong Emphasis\" style:family=\"text\"><style:text-properties fo:font-weight=\"bold\"/></style:style>\
</office:styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"Mpm1\"/></office:master-styles>\
<office:automatic-styles><style:page-layout style:name=\"Mpm1\"><style:page-layout-properties fo:page-width=\"21cm\" fo:page-height=\"29.7cm\" fo:margin-top=\"2cm\" fo:margin-bottom=\"2cm\" fo:margin-left=\"3cm\" fo:margin-right=\"3cm\"/></style:page-layout></office:automatic-styles>\
</office:document-styles>";

fn lo_content() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content {NS} office:version=\"1.3\">\
<office:automatic-styles>\
<style:style style:name=\"P1\" style:family=\"paragraph\" style:parent-style-name=\"Text_20_body\"><style:paragraph-properties fo:text-align=\"center\"/></style:style>\
<style:style style:name=\"T1\" style:family=\"text\"><style:text-properties fo:font-weight=\"bold\" fo:font-style=\"italic\"/></style:style>\
<style:style style:name=\"T2\" style:family=\"text\" style:parent-style-name=\"Strong_20_Emphasis\"/>\
<text:list-style style:name=\"L1\"><text:list-level-style-bullet text:level=\"1\" text:bullet-char=\"•\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"1.27cm\" fo:text-indent=\"-0.635cm\" fo:margin-left=\"1.27cm\"/></style:list-level-properties></text:list-level-style-bullet>\
<text:list-level-style-bullet text:level=\"2\" text:bullet-char=\"◦\"><style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" text:list-tab-stop-position=\"1.9cm\" fo:text-indent=\"-0.635cm\" fo:margin-left=\"1.9cm\"/></style:list-level-properties></text:list-level-style-bullet></text:list-style>\
</office:automatic-styles>\
<office:body><office:text>\
<text:h text:style-name=\"Heading_20_1\" text:outline-level=\"1\">Überschrift</text:h>\
<text:p text:style-name=\"P1\">Hallo<text:s text:c=\"3\"/>Welt <text:span text:style-name=\"T1\">fett</text:span> <text:span text:style-name=\"T2\">stark</text:span><text:tab/>Ende<text:line-break/>Neu &amp; &lt;gut&gt;</text:p>\
<text:p text:style-name=\"Text_20_body\">  führende   Leerzeichen  </text:p>\
<text:list text:style-name=\"L1\"><text:list-item><text:p text:style-name=\"Text_20_body\">Eins</text:p><text:list><text:list-item><text:p text:style-name=\"Text_20_body\">Unter</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p text:style-name=\"Text_20_body\">Zwei</text:p></text:list-item></text:list>\
<text:p text:style-name=\"Text_20_body\">Mit <text:a xlink:href=\"http://example.org/\" xlink:type=\"simple\">Link</text:a> und <text:unknown-thing>unbekannt<text:span>verschachtelt</text:span></text:unknown-thing>.</text:p>\
<table:table table:name=\"Table1\"><table:table-column table:number-columns-repeated=\"2\"/><table:table-row><table:table-cell office:value-type=\"string\"><text:p>L1</text:p></table:table-cell><table:table-cell office:value-type=\"string\"><text:p>R1</text:p></table:table-cell></table:table-row></table:table>\
</office:text></office:body></office:document-content>"
    )
    .replace(" NS>", &format!(" {NS}>"))
}

#[test]
fn liest_standard_stil() {
    let z = make_zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &lo_content()),
        ("styles.xml", &LO_STYLES.replace(" NS>", &format!(" {NS}>"))),
    ]);
    let (d, _) = import(&z).unwrap();
    let h = body_para(&d, 0);
    assert_eq!(h.style, "Überschrift 1", "englischer Name wird deutsch");
    assert_eq!(h.text(), "Überschrift");
    let p = body_para(&d, 1);
    assert_eq!(p.style, "Textkörper");
    assert_eq!(p.p.align, Some(Align::Center));
    assert_eq!(p.text(), format!("Hallo   Welt fett stark\tEnde{}Neu & <gut>", LINE_BREAK));
    assert!(p.runs.iter().any(|r| r.t == "fett" && r.a.p.bold == Some(true) && r.a.p.italic == Some(true)));
    assert!(p.runs.iter().any(|r| r.t == "stark" && !r.a.cs.is_empty()), "Zeichenvorlage über automatische Vorlage");
    // Leerzeichen: führende bleiben nicht erhalten (ODF kollabiert), Inneres wird einfach
    assert_eq!(body_para(&d, 2).text(), "führende Leerzeichen ");
    // verschachtelte Liste
    let eins = find_para(&d, "Eins");
    let unter = find_para(&d, "Unter");
    let zwei = find_para(&d, "Zwei");
    assert_eq!((eins.level, unter.level, zwei.level), (0, 1, 0));
    assert!(eins.p.list.is_some() && eins.p.list == unter.p.list);
    // unbekanntes Element: Text bleibt
    let lp = find_para(&d, "Mit ");
    assert_eq!(lp.text(), "Mit Link und unbekanntverschachtelt.");
    assert!(lp.runs.iter().any(|r| r.t == "Link" && r.a.link == "http://example.org/"));
    // Tabelle mit wiederholten Spalten
    let t = d.body().blocks.iter().find_map(|b| b.as_table()).expect("Tabelle");
    assert_eq!((t.nrows(), t.ncols()), (1, 2));
    assert_eq!(d.story(t.rows[0].cells[1].story).plain(), "R1");
    // Seite
    let pg = d.styles.page_style("Standard").unwrap();
    assert!((pg.p.ml - 3.0 * 28.3465).abs() < 0.5);
    assert!((pg.p.h - 29.7 * 28.3465).abs() < 0.5);
}

#[test]
fn liest_flaches_fodt() {
    let b64 = {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let data = png();
        let mut s = String::new();
        for ch in data.chunks(3) {
            let n = (ch[0] as u32) << 16 | (*ch.get(1).unwrap_or(&0) as u32) << 8 | *ch.get(2).unwrap_or(&0) as u32;
            s.push(T[(n >> 18) as usize & 63] as char);
            s.push(T[(n >> 12) as usize & 63] as char);
            s.push(if ch.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
            s.push(if ch.len() > 2 { T[n as usize & 63] as char } else { '=' });
        }
        s
    };
    let x = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document {NS} office:mimetype=\"application/vnd.oasis.opendocument.text\" office:version=\"1.3\">\
<office:meta><dc:title>Flach</dc:title><meta:initial-creator>Ich</meta:initial-creator></office:meta>\
<office:body><office:text><text:p>Vor dem Bild <draw:frame draw:name=\"B1\" text:anchor-type=\"as-char\" svg:width=\"3cm\" svg:height=\"2cm\"><draw:image><office:binary-data>{b64}</office:binary-data></draw:image></draw:frame></text:p></office:text></office:body></office:document>"
    );
    let (d, imgs) = import(x.as_bytes()).unwrap();
    assert_eq!(d.meta.title, "Flach");
    assert_eq!(imgs.len(), 1);
    let f = d.frames.values().next().expect("Bild");
    assert!((f.w - 3.0 * 28.3465).abs() < 0.5 && (f.h - 2.0 * 28.3465).abs() < 0.5);
    match &f.kind {
        FrameKind::Image(i) => assert_eq!(imgs.get(&i.file), Some(&png())),
        k => panic!("kein Bild: {k:?}"),
    }
}

#[test]
fn fremdes_diagramm_und_formel_aus_draw_object() {
    let chart_xml = r##"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:chart="urn:oasis:names:tc:opendocument:xmlns:chart:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0">
<office:automatic-styles>
 <style:style style:name="ch1" style:family="chart"><style:chart-properties chart:stacked="true"/></style:style>
 <style:style style:name="ch2" style:family="chart"><style:chart-properties chart:minimum="0" chart:maximum="50" chart:interval-major="10"/></style:style>
 <style:style style:name="ch3" style:family="chart"><style:graphic-properties draw:fill-color="#ff0000"/><style:chart-properties chart:data-label-number="value"/></style:style>
 <style:style style:name="ch4" style:family="chart"><style:graphic-properties draw:fill-color="#00ff00"/></style:style>
</office:automatic-styles>
<office:body><office:chart><chart:chart chart:class="chart:bar">
 <chart:title><text:p>Umsatz</text:p></chart:title>
 <chart:legend chart:legend-position="top"/>
 <chart:plot-area chart:style-name="ch1">
  <chart:axis chart:dimension="x" chart:name="primary-x"><chart:title><text:p>Quartal</text:p></chart:title></chart:axis>
  <chart:axis chart:dimension="y" chart:name="primary-y" chart:style-name="ch2"><chart:title><text:p>Euro</text:p></chart:title><chart:grid chart:class="major"/></chart:axis>
  <chart:series chart:values-cell-range-address="local-table.$B$2:.$B$4" chart:label-cell-address="local-table.$B$1" chart:style-name="ch3"/>
  <chart:series chart:values-cell-range-address="local-table.$C$2:.$C$4" chart:label-cell-address="local-table.$C$1" chart:style-name="ch4"/>
 </chart:plot-area></chart:chart>
 <table:table table:name="local-table">
  <table:table-header-rows><table:table-row><table:table-cell><text:p/></table:table-cell><table:table-cell office:value-type="string"><text:p>Nord</text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>Süd</text:p></table:table-cell></table:table-row></table:table-header-rows>
  <table:table-rows>
   <table:table-row><table:table-cell office:value-type="string"><text:p>Q1</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="10"><text:p>10</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="7.5"><text:p>7,5</text:p></table:table-cell></table:table-row>
   <table:table-row><table:table-cell office:value-type="string"><text:p>Q2</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="12"><text:p>12</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="9"><text:p>9</text:p></table:table-cell></table:table-row>
   <table:table-row><table:table-cell office:value-type="string"><text:p>Q3</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="8"><text:p>8</text:p></table:table-cell><table:table-cell office:value-type="float" office:value="11"><text:p>11</text:p></table:table-cell></table:table-row>
  </table:table-rows></table:table>
</office:chart></office:body></office:document-content>"##;
    let math = "<?xml version=\"1.0\"?><math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mfrac><mi>a</mi><mn>2</mn></mfrac></math>";
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content {NS} office:version=\"1.3\"><office:body><office:text>\
<text:p>Diagramm: <draw:frame draw:name=\"D1\" text:anchor-type=\"as-char\" svg:width=\"8cm\" svg:height=\"5cm\"><draw:object xlink:href=\"./Object 1\" xlink:type=\"simple\"/><draw:image xlink:href=\"ObjectReplacements/Object 1\"/></draw:frame></text:p>\
<text:p>Formel: <draw:frame draw:name=\"F1\" text:anchor-type=\"as-char\" svg:width=\"2cm\" svg:height=\"1cm\"><draw:object xlink:href=\"./Object 2\" xlink:type=\"simple\"/></draw:frame></text:p>\
</office:text></office:body></office:document-content>"
    );
    let z = make_zip(&[
        ("mimetype", "application/vnd.oasis.opendocument.text"),
        ("content.xml", &content),
        ("Object 1/content.xml", chart_xml),
        ("Object 2/content.xml", math),
    ]);
    let (d, _) = import(&z).unwrap();
    let frames: Vec<&Frame> = d.frames.values().collect();
    assert_eq!(frames.len(), 2, "{frames:?}");
    let c = frames.iter().find(|f| matches!(f.kind, FrameKind::Chart { .. })).expect("Diagramm statt Vorschaubild");
    match &c.kind {
        FrameKind::Chart { kind, title, data, .. } => {
            assert_eq!(*kind, ChartKind::Bar);
            assert_eq!(title, "Umsatz");
            assert_eq!(data[1][0], "Q1");
        }
        _ => unreachable!(),
    }
    assert_eq!(c.chart.stack, crate::ownwrite::chart::Stack::Stacked);
    let f = frames.iter().find(|f| matches!(f.kind, FrameKind::Formula { .. })).expect("Formel");
    assert!(matches!(&f.kind, FrameKind::Formula { src } if src == "\\frac{a}{2}"), "{:?}", f.kind);
}

#[test]
fn robust_gegen_muell() {
    assert!(import(b"").is_err());
    assert!(import(b"PK\x03\x04kaputt").is_err());
    assert!(import(b"Hallo Welt").is_err());
    assert!(import(b"<not-closed").is_err() || import(b"<not-closed").is_ok());
    let z = make_zip(&[("mimetype", "application/zip"), ("content.xml", "<a/>")]);
    assert!(import(&z).unwrap_err().contains("OpenDocument"));
    let z = make_zip(&[("mimetype", "application/vnd.oasis.opendocument.text")]);
    assert!(import(&z).is_err());
    // leeres, aber gültiges Dokument
    let z = make_zip(&[("content.xml", &format!("<office:document-content {NS}><office:body><office:text/></office:body></office:document-content>"))]);
    let (d, _) = import(&z).unwrap();
    assert!(d.body().blocks.len() >= 1);
    // unsinnige Zahlen und Verweise
    let x = format!("<office:document-content {NS}><office:body><office:text><text:p text:style-name=\"gibtsnicht\">a<text:s text:c=\"99999999999\"/>b<text:note/><draw:frame svg:width=\"abc\"><draw:image xlink:href=\"../../etc/passwd\"/></draw:frame></text:p><table:table><table:table-row><table:table-cell table:number-columns-spanned=\"-5\" table:number-rows-spanned=\"70000\"><text:p>x</text:p></table:table-cell></table:table-row></table:table></office:text></office:body></office:document-content>");
    let z = make_zip(&[("content.xml", &x)]);
    let (d, imgs) = import(&z).unwrap();
    assert!(imgs.is_empty());
    assert!(d.body().plain().contains('a'));
    // abgeschnittene Pakete: nie Panik
    let (doc, im) = rich();
    let ok = export(&doc, &im).unwrap();
    for n in [10, 100, 1000, ok.len() / 2, ok.len() - 5] {
        let _ = import(&ok[..n]);
    }
}

#[test]
fn leerer_und_sonderzeichen_export() {
    let mut d = Doc::new();
    d.meta.title = "A & B <c> \"d\"".into();
    d.story_mut(BODY).blocks = vec![Block::para(Para::with_text("Standard", "x < y && z > \"q\" 'r' \u{1} ende")), Block::para(Para::new("Standard"))];
    let b = export(&d, &Images::new()).unwrap();
    for (n, _, c) in zip_entries(&b) {
        if n.ends_with(".xml") {
            roxmltree::Document::parse(std::str::from_utf8(&c).unwrap()).unwrap_or_else(|e| panic!("{n}: {e}"));
        }
    }
    let (r, _) = import(&b).unwrap();
    assert_eq!(r.meta.title, "A & B <c> \"d\"");
    assert!(r.body().plain().starts_with("x < y && z > \"q\" 'r'"));
}

#[test]
fn stilnamen_mit_sonderzeichen() {
    let mut d = Doc::new();
    d.styles.para.push(ParaStyle { name: "Mein Stil/Ä 1".into(), parent: "Standard".into(), c: CharProps { bold: Some(true), ..Default::default() }, user: true, ..Default::default() });
    d.story_mut(BODY).blocks = vec![Block::para(Para::with_text("Mein Stil/Ä 1", "abc"))];
    let b = export(&d, &Images::new()).unwrap();
    let (r, _) = import(&b).unwrap();
    assert_eq!(body_para(&r, 0).style, "Mein Stil/Ä 1");
    assert_eq!(r.styles.para_style("Mein Stil/Ä 1").unwrap().c.bold, Some(true));
}

#[test]
fn schrift_und_lange_dokumente() {
    let mut d = Doc::new();
    let mut ps = Vec::new();
    for i in 0..3000 {
        let mut p = Para::with_text("Textkörper", &format!("Absatz {i}"));
        if i % 7 == 0 {
            p.runs.push(Run::new(" fett", attr(|c| c.bold = Some(true))));
        }
        ps.push(Block::para(p));
    }
    d.story_mut(BODY).blocks = ps;
    let b = export(&d, &Images::new()).unwrap();
    let (r, _) = import(&b).unwrap();
    assert_eq!(r.body().blocks.len(), 3000);
    assert_eq!(body_para(&r, 2999).text(), "Absatz 2999");
}

/// Handprobe: `ODT_OUT=/pfad/probe.odt cargo test … schreibt_probe -- --ignored`, dann mit `soffice --convert-to pdf` prüfen.
#[test]
#[ignore]
fn schreibt_probe() {
    if let Ok(p) = std::env::var("ODT_OUT") {
        let (d, imgs) = rich();
        std::fs::write(p, export(&d, &imgs).unwrap()).unwrap();
    }
}

#[test]
fn rundreise_satzoptionen() {
    let mut d = Doc::new();
    let mut p = Para::with_text("Standard", "Blocksatz mit gestrecktem Wort");
    p.p = ParaProps { align: Some(Align::Justify), align_last: Some(Align::Center), justify_single: Some(true), indent_auto: Some(true), register: Some(true), snap_grid: Some(false), line_count: Some(false), line_restart: Some(7), hyphenate: Some(true), hyph_max: Some(2), hyph_zone: Some(14.0), ..Default::default() };
    d.stories.insert(BODY, Story::from_paras(vec![p, Para::with_text("Standard", "zwei")]));
    if let Some(ps) = d.styles.para.iter_mut().find(|s| s.name == "Textkörper") {
        ps.p.hyphenate = Some(true);
        ps.p.hyph_end = Some(3);
        ps.p.hyph_start = Some(4);
        ps.p.hyph_min_word = Some(7);
        ps.p.hyph_no_caps = Some(true);
    }
    {
        let pg = d.styles.page_style_mut("Standard").unwrap();
        pg.p.register = true;
        pg.p.register_style = "Textkörper".into();
        pg.p.grid = TextGrid { mode: GridMode::Chars, lines: 30, chars: 25, show: false, print: true, color: 0xFF336699 };
    }
    d.set.line_numbers = true;
    d.set.line_numbers_every = 3;
    d.set.line_num = LineNumOpts { pos: LineNumPos::Outer, dist: 20.0, num: NumKind::RomanUpper, char_style: "Zeilennummerierung".into(), sep: "·".into(), sep_every: 2, count_empty: false, count_frames: true, restart_page: true };
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let f = r.styles.para_fmt(body_para(&r, 0));
    assert_eq!((f.align, f.align_last, f.justify_single, f.indent_auto, f.register, f.snap_grid), (Align::Justify, Align::Center, true, true, true, false));
    assert_eq!((f.line_count, f.line_restart, f.hyph_max), (false, 7, 2));
    assert!((f.hyph_zone - 14.0).abs() < 0.1);
    let t = r.styles.para_style_fmt("Textkörper");
    assert_eq!((t.hyph_end, t.hyph_start, t.hyph_min_word, t.hyph_no_caps), (3, 4, 7, true));
    let pg = &r.styles.page_or_default("Standard").p;
    assert!(pg.register);
    assert_eq!(pg.register_style, "Textkörper");
    assert_eq!((pg.grid.mode, pg.grid.lines, pg.grid.chars, pg.grid.show, pg.grid.print, pg.grid.color), (GridMode::Chars, 30, 25, false, true, 0xFF336699));
    let o = &r.set.line_num;
    assert_eq!((r.set.line_numbers, r.set.line_numbers_every), (true, 3));
    assert_eq!((o.pos, o.num.clone(), o.sep.as_str(), o.sep_every, o.count_empty, o.count_frames, o.restart_page), (LineNumPos::Outer, NumKind::RomanUpper, "·", 2, false, true, true));
    assert!((o.dist - 20.0).abs() < 0.1);
    assert_eq!(o.char_style, "Zeilennummerierung");
}

#[test]
fn rundreise_zeicheneffekte_absatzextras_und_objekte() {
    let mut d = Doc::new();
    let mut c = CharProps::default();
    c.relief = Some(Relief::Engraved);
    c.emphasis = Some(Emphasis::Circle);
    c.emphasis_below = Some(true);
    c.blink = Some(true);
    c.rotate = Some(90);
    c.rotate_fit = Some(true);
    c.char_border = Some(Border::solid(1.0, 0xFF112233));
    c.char_border_pad = Some(2.0);
    c.char_border_shadow = Some(3.0);
    c.char_border_shadow_color = Some(0xFF334455);
    c.strike_color = Some(0xFFAA0000);
    c.overline_color = Some(0xFF00AA00);
    c.overline = Some(LineKind::Single);
    c.transparency = Some(40.0);
    let mut p = Para::with_text("Textkörper", "Effekt");
    p.runs[0].a.p = c;
    p.p.tabs = Some(vec![Tab { pos: 100.0, kind: TabKind::Decimal, fill: Some('*'), dec: Some(',') }]);
    p.p.border_merge = Some(false);
    d.story_mut(BODY).blocks = vec![Block::para(p)];
    crate::ownwrite::frames::insert_frame(
        &mut d,
        Pos::body(0, 3),
        Frame {
            anchor: Anchor::Para,
            kind: FrameKind::Shape { shape: ShapeKind::Line, fill: 0, stroke: 0xFF000000, sw: 1.0, story: 0 },
            no_print: true,
            wrap_first: true,
            group: 7,
            line: StrokeStyle::Dashed,
            arrow_end: Arrow::Circle,
            content_valign: Some(VAlign::Bottom),
            ..Default::default()
        },
    );
    let imgs = Images::new();
    let bytes = export(&d, &imgs).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let rc = &body_para(&r, 0).runs[0].a.p;
    assert_eq!(rc.relief, Some(Relief::Engraved));
    assert_eq!(rc.emphasis, Some(Emphasis::Circle));
    assert_eq!(rc.emphasis_below, Some(true));
    assert_eq!(rc.blink, Some(true));
    assert_eq!(rc.rotate, Some(90));
    assert_eq!(rc.rotate_fit, Some(true));
    assert_eq!(rc.char_border.map(|b| b.color), Some(0xFF112233));
    assert_eq!(rc.char_border_shadow, Some(3.0));
    assert_eq!(rc.char_border_shadow_color, Some(0xFF334455));
    assert_eq!(rc.strike_color, Some(0xFFAA0000));
    assert_eq!(rc.overline_color, Some(0xFF00AA00));
    assert_eq!(rc.transparency, Some(40.0));
    let pp = &body_para(&r, 0).p;
    assert_eq!(pp.border_merge, Some(false));
    let t = &pp.tabs.as_ref().unwrap()[0];
    assert_eq!((t.fill, t.dec), (Some('*'), Some(',')));
    let f = r.frames.values().next().expect("Form fehlt");
    assert!(f.no_print && f.wrap_first);
    assert_eq!((f.line, f.arrow_end, f.content_valign), (StrokeStyle::Dashed, Arrow::Circle, Some(VAlign::Bottom)));
    assert_ne!(f.group, 0);
}

fn lesen_text(d: &Doc) -> Vec<String> {
    d.body().blocks.iter().filter_map(|b| b.as_para().map(|p| p.text())).collect()
}

#[test]
fn vorlage_ott_hat_eigenen_typ_und_laesst_sich_lesen() {
    let (d, imgs) = rich();
    let b = export_template(&d, &imgs).unwrap();
    let mut z = zip::ZipArchive::new(Cursor::new(&b[..])).unwrap();
    let mut mt = String::new();
    z.by_name("mimetype").unwrap().read_to_string(&mut mt).unwrap();
    assert_eq!(mt, "application/vnd.oasis.opendocument.text-template");
    let mut man = String::new();
    z.by_name("META-INF/manifest.xml").unwrap().read_to_string(&mut man).unwrap();
    assert!(man.contains("text-template"));
    let (r, _) = import(&b).unwrap();
    assert_eq!(lesen_text(&r), lesen_text(&import(&export(&d, &imgs).unwrap()).unwrap().0));
}

#[test]
fn flaches_odt_rundreise_mit_bild() {
    let (d, imgs) = rich();
    let b = export_flat(&d, &imgs).unwrap();
    assert!(b.starts_with(b"<?xml"));
    assert!(std::str::from_utf8(&b).unwrap().contains("office:mimetype=\"application/vnd.oasis.opendocument.text\""));
    let opt = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 8_000_000 };
    roxmltree::Document::parse_with_options(std::str::from_utf8(&b).unwrap(), opt).expect("gültiges XML");
    let (r, ri) = import(&b).unwrap();
    let (r2, _) = import(&export(&d, &imgs).unwrap()).unwrap();
    assert_eq!(lesen_text(&r), lesen_text(&r2));
    assert_eq!(r.frames.len(), r2.frames.len());
    assert_eq!(ri.len(), import(&export(&d, &imgs).unwrap()).unwrap().1.len(), "Bilder bleiben erhalten");
    assert_eq!(r.styles.para.len(), r2.styles.para.len(), "Vorlagen bleiben erhalten");
}

#[test]
fn flaches_odt_leeres_dokument() {
    let b = export_flat(&Doc::default(), &Images::new()).unwrap();
    assert!(import(&b).is_ok());
}

#[test]
fn rundreise_schreibrichtung_verkettung_kontur_noten() {
    let mut d = Doc::new();
    {
        let p = d.story_mut(BODY).para_mut(0).unwrap();
        p.insert(0, "שלום", &Attr::default());
        p.p.dir = Some(TextDir::Rtl);
    }
    if let Some(ps) = d.styles.page_style_mut("Standard") {
        ps.p.dir = TextDir::Rtl;
    }
    let sa = d.new_story("Rahmeninhalt");
    set_text(&mut d, sa, "Text im ersten Rahmen");
    let sb = d.new_story("Rahmeninhalt");
    let fa = Frame { kind: FrameKind::Text { story: sa, cols: Columns::default() }, name: "Erster".into(), w: 100.0, h: 50.0, anchor: Anchor::Para, vertical: true, ..Frame::default() };
    let fb = Frame { kind: FrameKind::Text { story: sb, cols: Columns::default() }, name: "Zweiter".into(), w: 100.0, h: 50.0, anchor: Anchor::Para, ..Frame::default() };
    let fc = Frame { kind: FrameKind::Shape { shape: ShapeKind::Ellipse, fill: 0xFF000000, stroke: 0, sw: 0.0, story: 0 }, name: "Form".into(), w: 80.0, h: 80.0, anchor: Anchor::Para, wrap: Wrap::Parallel, contour: true, contour_outside: true, contour_pts: vec![0.5, 0.0, 1.0, 1.0, 0.0, 1.0], ..Frame::default() };
    let (a, b, c) = (d.id(), d.id(), d.id());
    d.frames.insert(a, fa);
    d.frames.insert(b, fb);
    d.frames.insert(c, fc);
    for id in [a, b, c] {
        d.story_mut(BODY).para_mut(0).unwrap().insert_inline(0, Inline::Frame(id), &Attr::default());
    }
    assert!(crate::ownwrite::frames::chain(&mut d, a, b));
    d.set.footnotes.per_chapter = true;
    d.set.footnotes.cont_on = true;
    d.set.footnotes.cont_end = "weiter".into();
    d.set.footnotes.cont_start = "Fortsetzung".into();
    d.set.endnotes.page_style = "Standard".into();
    let bytes = export(&d, &Images::new()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let p = all_paras(&r).into_iter().find(|p| p.text().contains("שלום")).unwrap();
    assert_eq!(p.p.dir, Some(TextDir::Rtl));
    assert_eq!(r.styles.page_or_default("Standard").p.dir, TextDir::Rtl);
    let by = |n: &str| r.frames.iter().find(|(_, f)| f.name == n).map(|(k, f)| (*k, f.clone())).unwrap();
    let (ra, fa) = by("Erster");
    let (rb, _) = by("Zweiter");
    assert_eq!(fa.next, rb, "Verkettung");
    assert!(fa.vertical);
    assert!(crate::ownwrite::frames::chain_prev(&r, rb) == Some(ra));
    let (_, fc) = by("Form");
    assert!(fc.contour && fc.contour_outside);
    assert_eq!(fc.contour_pts.len(), 6);
    assert!((fc.contour_pts[0] - 0.5).abs() < 0.01);
    let n = &r.set.footnotes;
    assert!(n.per_chapter && n.cont_on && !n.at_end);
    assert_eq!((n.cont_end.as_str(), n.cont_start.as_str()), ("weiter", "Fortsetzung"));
    assert_eq!(r.set.endnotes.page_style, "Standard");
    // Fußnoten am Dokumentende
    let mut d = Doc::new();
    d.set.footnotes.at_end = true;
    let (r, _) = import(&export(&d, &Images::new()).unwrap()).unwrap();
    assert!(r.set.footnotes.at_end);
}

#[test]
fn rundreise_papierschacht() {
    let mut d = Doc::new();
    d.styles.page_style_mut("Standard").unwrap().p.tray = "Schacht 2".into();
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    assert_eq!(r.styles.page_or_default("Standard").p.tray, "Schacht 2");
}

#[test]
fn rundreise_verzeichnis_ebenenvorlagen_und_stichwortoptionen() {
    use crate::ownwrite::index::insert_index;
    use crate::ownwrite::layout::Layout;
    let mut d = Doc::new();
    d.styles.para.push(crate::ownwrite::style::ParaStyle { name: "Mein Eintrag".into(), parent: "Standard".into(), ..Default::default() });
    d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Text")]));
    let toc = IndexDef { levels: 2, level_styles: vec!["Mein Eintrag".into()], ..IndexDef::default() };
    let a = insert_index(&mut d, Pos::body(0, 0), toc, &Layout::default());
    let alpha = IndexDef { kind: IndexKind::Alphabetical, no_merge: true, pages_ff: true, key_case: 1, keys_as_entries: true, ..IndexDef::default() };
    let endpos = d.end(BODY);
    let b = insert_index(&mut d, endpos, alpha, &Layout::default());
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let defs: Vec<&IndexDef> = r.sections.values().filter_map(|s| s.index.as_ref()).collect();
    let _ = (a, b);
    let t = defs.iter().find(|x| x.kind == IndexKind::Toc).unwrap();
    assert_eq!(t.level_styles.first().map(String::as_str), Some("Mein Eintrag"));
    let s = defs.iter().find(|x| x.kind == IndexKind::Alphabetical).unwrap();
    assert_eq!((s.no_merge, s.pages_ff, s.key_case, s.keys_as_entries), (true, true, 1, true));
}

#[test]
fn rundreise_kommentar_mit_formatierung_und_vorlage() {
    let mut d = Doc::new();
    d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Text zum Kommentieren")]));
    let id = crate::ownwrite::notes::add_comment(&mut d, Pos::body(0, 0), Pos::body(0, 4), "Hans", "2024-04-02T09:30", "Das ist [b]wichtig[/b] und [i]kursiv[/i]\nZweite Zeile [u]unterstrichen[/u]");
    assert!(id > 0);
    assert!(d.styles.para_style("Kommentar").is_some(), "Absatzvorlage Kommentar fehlt");
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    assert_eq!(r.comments.len(), 1);
    assert_eq!(r.comments[0].text, "Das ist [b]wichtig[/b] und [i]kursiv[/i]\nZweite Zeile [u]unterstrichen[/u]");
}

#[test]
fn rundreise_zweizeilig_mit_klammern() {
    let mut d = Doc::new();
    let mut p = Para::with_text("Textkörper", "ABCD");
    p.runs[0].a.p.two_lines = Some(true);
    p.runs[0].a.p.two_brackets = Some(2);
    d.story_mut(BODY).blocks = vec![Block::para(p)];
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let c = &r.story(BODY).para(0).unwrap().runs[0].a.p;
    assert_eq!((c.two_lines, c.two_brackets), (Some(true), Some(2)));
}

#[test]
fn rundreise_merkmale() {
    let mut d = Doc::new();
    let mut p = Para::with_text("Textkörper", "fi 1/2 111");
    p.runs[0].a.p.feat_liga = Some(true);
    p.runs[0].a.p.feat_frac = Some(true);
    p.runs[0].a.p.feat_tabular = Some(true);
    d.story_mut(BODY).blocks = vec![Block::para(p)];
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let c = &r.story(BODY).para(0).unwrap().runs[0].a.p;
    assert_eq!((c.feat_liga, c.feat_frac, c.feat_tabular), (Some(true), Some(true), Some(true)));
}

#[test]
fn globaldokument_xforms_makro_und_schwebender_rahmen_rundreise() {
    use crate::ownwrite::{frames, master, xforms};
    let mut d = master::new_document();
    let mut sub = Doc::new();
    sub.story_mut(BODY).blocks = vec![Block::para(Para::with_text("Standard", "Kapitel"))];
    let n = d.body().blocks.len();
    master::insert_sub(&mut d, n, "teil1.odt", &sub);
    let mut m = xforms::XModel::new(1);
    m.add_field("name");
    m.set("name", "Anna");
    d.xforms.push(m);
    let p = Pos::new(BODY, 0, 0);
    if let Some(q) = d.para_mut(p) {
        q.runs = vec![Run::inline(Inline::Field(Field::Macro { name: "Fett".into(), cmds: vec!["Fett".into()], text: "Los".into() }), Attr::default())];
    }
    let id = frames::insert_floating(&mut d, Pos::new(BODY, 0, 1), "https://example.org/", "Rahmen1", 200.0, 100.0);
    if let Some(f) = d.frames.get_mut(&id) {
        f.events.click = MacroRef { name: "Fett".into(), cmds: vec!["Fett".into()] };
        if let FrameKind::Floating { scroll, border, space, .. } = &mut f.kind {
            *scroll = 2;
            *border = 1;
            *space = Some([4.0, 6.0]);
        }
    }
    d.repair();
    let b = super::export_master(&d, &Images::new()).unwrap();
    assert!(super::is_master(&b));
    let (r, _) = import(&b).unwrap();
    assert!(r.set.master);
    assert_eq!(master::sub_count(&r), 1);
    assert_eq!(r.xforms.len(), 1);
    assert_eq!(r.xforms[0].get("name").as_deref(), Some("Anna"));
    assert!(r.xforms[0].bind("name").is_some());
    let has_macro = all_paras(&r).iter().any(|p| p.inlines().iter().any(|(_, i)| matches!(i, Inline::Field(Field::Macro { name, text, .. }) if name == "Fett" && text == "Los")));
    assert!(has_macro);
    let f = r.frames.values().find(|f| matches!(f.kind, FrameKind::Floating { .. })).expect("schwebender Rahmen");
    assert_eq!(f.events.click.cmds, vec!["Fett".to_string()]);
    assert!(matches!(&f.kind, FrameKind::Floating { src, scroll: 2, border: 1, space: Some(_), .. } if src == "https://example.org/"));
    // Normales ODT ist kein Globaldokument
    let b2 = export(&master::merge(&r), &Images::new()).unwrap();
    assert!(!super::is_master(&b2));
    // Inhalt: floating-frame und event-listeners stehen im XML
    let mut z = zip::ZipArchive::new(Cursor::new(&b)).unwrap();
    let mut c = String::new();
    z.by_name("content.xml").unwrap().read_to_string(&mut c).unwrap();
    assert!(c.contains("<draw:floating-frame") && c.contains("script:event-name=\"dom:click\"") && c.contains("<xforms:model") && c.contains("text:section-source"));
}

#[test]
fn rahmenvorlage_flaeche_transparenz_groesse_rundlauf() {
    use crate::ownwrite::fill::{Fill, FillKind};
    let mut d = Doc::new();
    d.story_mut(BODY).blocks = vec![Block::para(Para::with_text("Textkörper", "Text"))];
    d.styles.frame.push(FrameStyle {
        name: "Meine Vorlage".into(),
        user: true,
        fill: Fill { kind: FillKind::Gradient, color: 0xFF102030, color2: 0xFF405060, angle: 45.0, ..Default::default() },
        transparency: 25,
        w_mode: SizeMode::Rel,
        w: 60.0,
        h_mode: SizeMode::Auto,
        ..Default::default()
    });
    d.styles.frame.push(FrameStyle { name: "Absolut".into(), user: true, parent: "Meine Vorlage".into(), own: FS_SIZE, w_mode: SizeMode::Abs, w: 200.0, h_mode: SizeMode::Abs, h: 90.0, ..Default::default() });
    let bytes = export(&d, &Images::new()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let s = r.styles.frame_style("Meine Vorlage").expect("Rahmenvorlage");
    assert_eq!(s.fill.kind, FillKind::Gradient);
    assert_eq!(s.fill.color2, 0xFF405060);
    assert_eq!(s.transparency, 25);
    assert_eq!((s.w_mode, s.w, s.h_mode), (SizeMode::Rel, 60.0, SizeMode::Auto));
    let a = r.styles.frame_style("Absolut").expect("Rahmenvorlage");
    assert_eq!((a.w_mode, a.w, a.h_mode, a.h, a.own), (SizeMode::Abs, 200.0, SizeMode::Abs, 90.0, FS_SIZE));
}

#[test]
fn rundreise_opentype_merkmale_und_schriftname_mit_merkmalen() {
    let mut d = Doc::new();
    let mut p = Para::with_text("Textkörper", "Ziffern 2024");
    p.runs[0].a.p.font = Some("OwnDraw Office".into());
    p.runs[0].a.p.font_features = Some("smcp&onum&ss02&salt=2".into());
    p.runs[0].a.p.feat_liga = Some(false);
    d.story_mut(BODY).blocks = vec![Block::para(p)];
    let bytes = export(&d, &Images::default()).unwrap();
    let (r, _) = import(&bytes).unwrap();
    let c = &r.story(BODY).para(0).unwrap().runs[0].a.p;
    assert_eq!(c.font.as_deref(), Some("OwnDraw Office"));
    assert_eq!(c.feat_liga, Some(false));
    let v = crate::ownwrite::otl::parse(c.font_features.as_deref().unwrap_or(""));
    for (t, x) in [("smcp", 1), ("onum", 1), ("ss02", 1), ("salt", 2)] {
        assert_eq!(crate::ownwrite::otl::get(&v, t), Some(x), "{t}");
    }
    // Merkmale am Schriftnamen aus anderen Programmen
    let x = roxmltree::Document::parse(r#"<t xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" style:font-name="Carlito:smcp&amp;onum&amp;liga=0"/>"#).unwrap();
    let c = super::rprops::char_props(x.root_element(), &std::collections::HashMap::new());
    assert_eq!(c.font.as_deref(), Some("OwnDraw Office"));
    assert_eq!(c.feat_liga, Some(false));
    assert_eq!(c.font_features.as_deref(), Some("smcp&onum"));
}
