//! Rahmen: Bilder, Textrahmen, Formen, Diagramme, Formeln einfügen und ändern; Beschriftung, Verankerung, Reihenfolge.

use super::model::*;
use super::notes::{find_inline, inlines_in_order, put_inline};
use super::props::*;
use super::table::para_pos;

/// Freier Name „Bild1“, „Rahmen2“ …
fn auto_name(doc: &Doc, prefix: &str) -> String {
    (1..).map(|i| format!("{prefix}{i}")).find(|n| !doc.frames.values().any(|f| &f.name == n)).unwrap_or_default()
}

fn prefix_of(k: &FrameKind) -> &'static str {
    match k {
        FrameKind::Image(_) => "Bild",
        FrameKind::Text { .. } => "Rahmen",
        FrameKind::Shape { .. } => "Form",
        FrameKind::Drawing { .. } => "Zeichnung",
        FrameKind::Formula { .. } => "Formel",
        FrameKind::Chart { .. } => "Diagramm",
        FrameKind::Fontwork { .. } => "Schriftgrafik",
    }
}

/// Fügt einen Rahmen ein: vergibt die ID, legt bei `FrameKind::Text { story: 0, .. }` eine Story (Vorlage
/// „Rahmeninhalt“) an, setzt das Ankerzeichen bei `pos` und einen freien Namen („Bild1“, „Rahmen1“, „Form1“ …).
/// Bei unbekannter Story: 0 (nichts geschieht).
pub fn insert_frame(doc: &mut Doc, pos: Pos, mut f: Frame) -> u32 {
    if !doc.stories.contains_key(&pos.s) {
        return 0;
    }
    let id = doc.id();
    if let FrameKind::Text { story, .. } = &mut f.kind {
        if *story == 0 {
            *story = doc.new_story("Rahmeninhalt");
        }
    }
    if f.name.is_empty() {
        f.name = auto_name(doc, prefix_of(&f.kind));
    }
    f.z = doc.frames.values().map(|x| x.z).max().map_or(0, |z| z + 1);
    if !f.w.is_finite() || f.w < 6.0 {
        f.w = 6.0;
    }
    if !f.h.is_finite() || f.h < 6.0 {
        f.h = 6.0;
    }
    if put_inline(doc, pos, Inline::Frame(id)).is_none() {
        if let Some(s) = f.story() {
            doc.stories.remove(&s);
        }
        return 0;
    }
    doc.frames.insert(id, f);
    id
}

/// Fügt ein Bild ein (Größe wird auf `max_w` begrenzt, Seitenverhältnis bleibt, Anker als Zeichen).
pub fn insert_image(doc: &mut Doc, pos: Pos, file: &str, nat_w: f32, nat_h: f32, max_w: f32) -> u32 {
    let (mut w, mut h) = (if nat_w > 0.0 { nat_w } else { 100.0 }, if nat_h > 0.0 { nat_h } else { 100.0 });
    if max_w > 0.0 && w > max_w {
        h *= max_w / w;
        w = max_w;
    }
    let img = Image { file: file.into(), nat_w, nat_h, ..Default::default() };
    insert_frame(doc, pos, Frame { kind: FrameKind::Image(img), w, h, keep_ratio: true, anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt einen Textrahmen ein (Vorgaben der Rahmenvorlage „Rahmen“).
pub fn insert_textbox(doc: &mut Doc, pos: Pos, w: f32, h: f32) -> u32 {
    let fs = doc.styles.frame_style("Rahmen").cloned().unwrap_or_default();
    let f = Frame {
        kind: FrameKind::Text { story: 0, cols: Columns::default() },
        w: if w > 0.0 { w } else { 113.4 },
        h: if h > 0.0 { h } else { 56.7 },
        anchor: fs.anchor,
        wrap: fs.wrap,
        halign: fs.halign,
        valign: fs.valign,
        margin: fs.margin,
        borders: fs.borders,
        bg: fs.bg,
        ..Default::default()
    };
    insert_frame(doc, pos, f)
}

/// Fügt eine Form ein (Größe und Farben je Form; Linien und Pfeile ohne Füllung).
pub fn insert_shape(doc: &mut Doc, pos: Pos, kind: ShapeKind) -> u32 {
    let (w, h) = match kind {
        ShapeKind::Line => (150.0, 30.0),
        ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::DoubleArrow => (150.0, 40.0),
        ShapeKind::ArrowUp | ShapeKind::ArrowDown => (40.0, 150.0),
        ShapeKind::Rect | ShapeKind::Round | ShapeKind::Callout => (140.0, 80.0),
        ShapeKind::Ellipse | ShapeKind::Cloud => (130.0, 80.0),
        ShapeKind::Bracket | ShapeKind::Brace => (30.0, 100.0),
        _ => (100.0, 100.0),
    };
    let open = matches!(kind, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::ArrowUp | ShapeKind::ArrowDown | ShapeKind::DoubleArrow | ShapeKind::Bracket | ShapeKind::Brace);
    let fill = if open { 0 } else { 0xFFDBEAFE };
    let sw = if open { 2.0 } else { 1.5 };
    insert_frame(doc, pos, Frame { kind: FrameKind::Shape { shape: kind, fill, stroke: 0xFF1D4ED8, sw, story: 0 }, w, h, anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt ein Diagramm mit Beispieldaten ein (wie im alten Editor).
pub fn insert_chart(doc: &mut Doc, pos: Pos, kind: ChartKind) -> u32 {
    let d = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let data = vec![d(&["", "2025", "2026"]), d(&["Q1", "12", "15"]), d(&["Q2", "18", "21"]), d(&["Q3", "9", "14"]), d(&["Q4", "22", "26"])];
    insert_frame(doc, pos, Frame { kind: FrameKind::Chart { kind, title: "Diagramm".into(), data, legend: true }, w: 320.0, h: 200.0, anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt eine Formel (Quelltext) als Zeichen ein.
pub fn insert_formula(doc: &mut Doc, pos: Pos, src: &str) -> u32 {
    let w = (src.chars().count() as f32 * 8.0).clamp(24.0, 400.0);
    insert_frame(doc, pos, Frame { kind: FrameKind::Formula { src: src.into() }, w, h: 28.0, anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt eine Freihandzeichnung ein.
pub fn insert_drawing(doc: &mut Doc, pos: Pos, strokes: Vec<Stroke>, w: f32, h: f32) -> u32 {
    insert_frame(doc, pos, Frame { kind: FrameKind::Drawing { strokes }, w, h, anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt eine Schriftgrafik (Fontwork) ein.
pub fn insert_fontwork(doc: &mut Doc, pos: Pos, text: &str) -> u32 {
    insert_frame(doc, pos, Frame { kind: FrameKind::Fontwork { text: text.into(), font: "OwnDraw Sans".into(), fill: 0xFF2A6099, stroke: 0, curve: 0.0 }, w: 300.0, h: 80.0, anchor: Anchor::AsChar, ..Default::default() })
}

// ---------------------------------------------------------------- Anker

/// Position des Ankerzeichens eines Rahmens (alle Stories werden durchsucht).
pub fn frame_pos(doc: &Doc, id: u32) -> Option<Pos> {
    find_inline(doc, &|i| matches!(i, Inline::Frame(x) if *x == id)).or_else(|| {
        for (s, st) in &doc.stories {
            for (b, blk) in st.blocks.iter().enumerate() {
                if let Some(p) = blk.as_para() {
                    if let Some((o, _)) = p.inlines().into_iter().find(|(_, i)| matches!(i, Inline::Frame(x) if *x == id)) {
                        return Some(Pos::new(*s, b, o));
                    }
                }
            }
        }
        None
    })
}

/// Entfernt Rahmen samt Ankerzeichen (und Text); Rückgabe: Position des Ankers.
pub fn remove_frame(doc: &mut Doc, id: u32) -> Option<Pos> {
    if !doc.frames.contains_key(&id) {
        return None;
    }
    let pos = frame_pos(doc, id);
    if let Some(p) = pos {
        if let Some(para) = doc.para_mut(p) {
            if para.inline_at(p.o).is_some() {
                para.delete(p.o, p.o + 1);
            }
        }
    }
    doc.frames.remove(&id);
    doc.gc();
    pos
}

/// Liegt die Story `s` (auch über Zellen, Noten und Rahmen) im Text des Rahmens `id`?
fn inside_frame(doc: &Doc, mut s: u32, id: u32) -> bool {
    for _ in 0..64 {
        match doc.owner(s) {
            Owner::Cell { story, .. } => s = story,
            Owner::Frame(f) => {
                if f == id {
                    return true;
                }
                match frame_pos(doc, f) {
                    Some(p) => s = p.s,
                    None => return false,
                }
            }
            Owner::Note(n) => match super::notes::note_anchor(doc, n) {
                Some(p) => s = p.s,
                None => return false,
            },
            _ => return false,
        }
    }
    true
}

/// Verschiebt das Ankerzeichen an eine andere Stelle. `false` bei unbekanntem Rahmen oder wenn das Ziel im Rahmen
/// selbst läge.
pub fn move_anchor(doc: &mut Doc, id: u32, to: Pos) -> bool {
    if !doc.frames.contains_key(&id) || !doc.stories.contains_key(&to.s) {
        return false;
    }
    let Some(from) = frame_pos(doc, id) else { return false };
    let mut to = para_pos(doc, to);
    if inside_frame(doc, to.s, id) {
        return false;
    }
    if let Some(p) = doc.para_mut(from) {
        p.delete(from.o, from.o + 1);
    }
    if to.s == from.s && to.b == from.b && to.o > from.o {
        to.o -= 1;
    }
    put_inline(doc, to, Inline::Frame(id)).is_some()
}

/// Ändert die Verankerung; beim Wechsel von/zu „Als Zeichen“ werden Position und Umlauf sinnvoll zurückgesetzt.
/// Das Ankerzeichen bleibt immer im Text.
pub fn set_anchor(doc: &mut Doc, id: u32, a: Anchor) {
    let Some(f) = doc.frames.get_mut(&id) else { return };
    let old = f.anchor;
    if old == a {
        return;
    }
    f.anchor = a;
    if a == Anchor::AsChar {
        f.wrap = Wrap::None;
        f.behind = false;
        f.halign = HAlign::Left;
        f.valign = VAlignF::Top;
        f.hrel = RelTo::Para;
        f.vrel = RelTo::Para;
        f.x = 0.0;
        f.y = 0.0;
        f.page = 0;
        return;
    }
    if old == Anchor::AsChar {
        f.halign = HAlign::Center;
        f.valign = VAlignF::Top;
        f.x = 0.0;
        f.y = 0.0;
        if matches!(f.kind, FrameKind::Text { .. }) {
            f.wrap = Wrap::Parallel;
        }
    }
    match a {
        Anchor::Page => {
            if f.page == 0 {
                f.page = 1;
            }
            if matches!(f.hrel, RelTo::Para | RelTo::Char) {
                f.hrel = RelTo::PageText;
            }
            if matches!(f.vrel, RelTo::Para | RelTo::Char) {
                f.vrel = RelTo::PageText;
            }
        }
        Anchor::Para => {
            f.page = 0;
            if f.hrel == RelTo::Char {
                f.hrel = RelTo::Para;
            }
            if f.vrel == RelTo::Char {
                f.vrel = RelTo::Para;
            }
        }
        _ => f.page = 0,
    }
    if old == Anchor::Page && matches!(f.hrel, RelTo::Page | RelTo::PageText) && a != Anchor::Page {
        f.hrel = RelTo::Para;
        f.vrel = RelTo::Para;
    }
}

/// Änderung der Stapelreihenfolge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZOp {
    /// Ganz nach vorn.
    Front,
    /// Eine Ebene nach vorn.
    Forward,
    /// Eine Ebene nach hinten.
    Backward,
    /// Ganz nach hinten.
    Back,
}

/// Ändert die Stapelreihenfolge (die `z`-Werte aller Rahmen werden dabei auf 0, 1, 2 … vereinheitlicht).
pub fn z_order(doc: &mut Doc, id: u32, op: ZOp) {
    if !doc.frames.contains_key(&id) {
        return;
    }
    let mut order: Vec<u32> = doc.frames.iter().map(|(k, f)| (f.z, *k)).collect::<std::collections::BTreeSet<_>>().into_iter().map(|(_, k)| k).collect();
    let Some(i) = order.iter().position(|x| *x == id) else { return };
    order.remove(i);
    let n = match op {
        ZOp::Front => order.len(),
        ZOp::Back => 0,
        ZOp::Forward => (i + 1).min(order.len()),
        ZOp::Backward => i.saturating_sub(1),
    };
    order.insert(n, id);
    for (z, k) in order.into_iter().enumerate() {
        if let Some(f) = doc.frames.get_mut(&k) {
            f.z = z as i32;
        }
    }
}

/// Setzt die Größe (mindestens 6 pt). Das Seitenverhältnis beachtet der Aufrufer.
pub fn resize(doc: &mut Doc, id: u32, w: f32, h: f32) {
    if !w.is_finite() || !h.is_finite() {
        return;
    }
    if let Some(f) = doc.frames.get_mut(&id) {
        f.w = w.max(6.0);
        f.h = h.max(6.0);
    }
}

/// IDs aller Rahmen in Lesereihenfolge ihrer Anker (Rahmen ohne Anker am Ende).
pub fn frames_in_order(doc: &Doc) -> Vec<u32> {
    let mut v = Vec::new();
    for (_, i) in inlines_in_order(doc) {
        if let Inline::Frame(id) = i {
            if doc.frames.contains_key(&id) && !v.contains(&id) {
                v.push(id);
            }
        }
    }
    for id in doc.frames.keys() {
        if !v.contains(id) {
            v.push(*id);
        }
    }
    v
}

// ---------------------------------------------------------------- Beschriftung

fn caption_para(doc: &mut Doc, cat: &str, text: &str) -> (Para, usize) {
    let style = if doc.styles.para_style(cat).is_some() { cat } else { "Beschriftung" };
    let mut p = Para { style: style.into(), id: doc.id(), runs: vec![Run::plain(&format!("{cat} ")), Run::inline(Inline::Field(Field::Seq { cat: cat.into() }), Attr::default())], ..Para::default() };
    if !text.is_empty() {
        p.runs.push(Run::plain(&format!(": {text}")));
    }
    p.normalize();
    let o = p.len() - text.chars().count();
    (p, o)
}

/// Beschriftung wie in LibreOffice: ein neuer Textrahmen übernimmt Anker, Umlauf und Ausrichtung des Objekts und
/// enthält das Objekt (als Zeichen) sowie darüber/darunter den Beschriftungsabsatz „{cat} {Nummer}: {text}“
/// (Absatzvorlage `cat`, sonst „Beschriftung“). Rückgabe: Position im Beschriftungstext.
pub fn add_caption(doc: &mut Doc, id: u32, cat: &str, text: &str, above: bool) -> Option<Pos> {
    let at = frame_pos(doc, id)?;
    let f = doc.frames.get(&id)?.clone();
    let (cap, o) = caption_para(doc, cat, text);
    let obj = Para { style: "Rahmeninhalt".into(), runs: vec![Run::inline(Inline::Frame(id), Attr::default())], ..Para::default() };
    let sid = doc.id();
    let (blocks, cap_b) = if above { (vec![Block::para(cap), Block::para(obj)], 0) } else { (vec![Block::para(obj), Block::para(cap)], 1) };
    doc.stories.insert(sid, Story { blocks });
    let nid = doc.id();
    let nf = Frame {
        name: auto_name(doc, "Rahmen"),
        kind: FrameKind::Text { story: sid, cols: Columns::default() },
        w: f.w,
        h: f.h + 24.0,
        auto_h: true,
        anchor: f.anchor,
        page: f.page,
        wrap: f.wrap,
        behind: f.behind,
        halign: f.halign,
        hrel: f.hrel,
        x: f.x,
        valign: f.valign,
        vrel: f.vrel,
        y: f.y,
        margin: f.margin,
        z: f.z,
        ..Frame::default()
    };
    // Ankerzeichen im Text zeigt jetzt auf den neuen Rahmen
    let p = doc.para_mut(at)?;
    let mut off = 0;
    for r in &mut p.runs {
        if off == at.o {
            r.a.inl = Some(Inline::Frame(nid));
            break;
        }
        off += r.len();
    }
    doc.frames.insert(nid, nf);
    if let Some(m) = doc.frames.get_mut(&id) {
        m.anchor = Anchor::AsChar;
        m.wrap = Wrap::None;
        m.behind = false;
        m.halign = HAlign::Left;
        m.valign = VAlignF::Top;
        m.hrel = RelTo::Para;
        m.vrel = RelTo::Para;
        m.x = 0.0;
        m.y = 0.0;
        m.page = 0;
        m.margin = [0.0; 4];
    }
    Some(Pos::new(sid, cap_b, o))
}

/// Beschriftungsabsatz direkt über/unter einer Tabelle. Rückgabe: Position im Beschriftungstext.
pub fn add_table_caption(doc: &mut Doc, story: u32, b: usize, cat: &str, text: &str, above: bool) -> Option<Pos> {
    let sec = doc.table(story, b)?.sec;
    let (mut cap, o) = caption_para(doc, cat, text);
    cap.sec = sec;
    let st = doc.story_mut(story);
    let idx = if above { b } else { b + 1 };
    st.blocks.insert(idx, Block::para(cap));
    st.fix();
    Some(Pos::new(story, idx, o))
}

/// Zahlenwerte eines Diagramms: (Beschriftungen, Reihen (Name, Werte)).
pub fn chart_series(data: &[Vec<String>]) -> (Vec<String>, Vec<(String, Vec<f32>)>) {
    let ncol = data.iter().map(Vec::len).max().unwrap_or(0);
    let labels: Vec<String> = data.iter().skip(1).map(|r| r.first().cloned().unwrap_or_default()).collect();
    let mut series = Vec::new();
    for c in 1..ncol.max(1) {
        let name = data.first().and_then(|r| r.get(c)).cloned().unwrap_or_default();
        let vals = data.iter().skip(1).map(|r| r.get(c).and_then(|x| x.trim().replace(',', ".").parse::<f32>().ok()).filter(|x| x.is_finite()).unwrap_or(0.0)).collect();
        series.push((name, vals));
    }
    (labels, series)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::writer::table::tests::check;
    use std::collections::BTreeSet;

    fn doc_with(text: &str) -> Doc {
        let mut d = Doc::new();
        d.story_mut(BODY).para_mut(0).unwrap().insert(0, text, &Attr::default());
        d
    }

    #[test]
    fn rahmen_einfuegen_namen_und_story() {
        let mut d = doc_with("Hallo Welt");
        let a = insert_image(&mut d, Pos::body(0, 5), "img/a.png", 400.0, 200.0, 200.0);
        let b = insert_image(&mut d, Pos::body(0, 0), "img/b.png", 50.0, 20.0, 200.0);
        let t = insert_textbox(&mut d, Pos::body(0, 1), 100.0, 50.0);
        let s = insert_shape(&mut d, Pos::body(0, 2), ShapeKind::Ellipse);
        check(&d);
        assert_eq!((d.frames[&a].name.as_str(), d.frames[&b].name.as_str(), d.frames[&t].name.as_str(), d.frames[&s].name.as_str()), ("Bild1", "Bild2", "Rahmen1", "Form1"));
        // eingepasst, Seitenverhältnis bleibt
        let f = &d.frames[&a];
        assert_eq!((f.w, f.h, f.keep_ratio, f.anchor), (200.0, 100.0, true, Anchor::AsChar));
        let f = &d.frames[&b];
        assert_eq!((f.w, f.h), (50.0, 20.0));
        // Textrahmen: Story mit Rahmeninhalt, Vorgaben der Rahmenvorlage
        let f = &d.frames[&t];
        let st = f.story().unwrap();
        assert_eq!(d.story(st).para(0).unwrap().style, "Rahmeninhalt");
        assert_eq!((f.anchor, f.wrap), (Anchor::Para, Wrap::Parallel));
        assert!(f.borders.any());
        assert_eq!(d.owner(st), Owner::Frame(t));
        // Ankerzeichen
        assert_eq!(d.body().para(0).unwrap().len(), "Hallo Welt".len() + 4);
        assert_eq!(frame_pos(&d, a).map(|p| p.s), Some(BODY));
        // z steigt
        assert!(d.frames[&b].z > d.frames[&a].z && d.frames[&s].z > d.frames[&t].z);
        // Name bleibt, wenn vorgegeben; freie Nummer wird wiederverwendet
        let n = insert_frame(&mut d, Pos::body(0, 0), Frame { name: "Logo".into(), kind: FrameKind::Formula { src: "x".into() }, ..Default::default() });
        assert_eq!(d.frames[&n].name, "Logo");
        remove_frame(&mut d, a);
        let c = insert_image(&mut d, Pos::body(0, 0), "img/c.png", 10.0, 10.0, 0.0);
        assert_eq!(d.frames[&c].name, "Bild1");
        check(&d);
    }

    #[test]
    fn formen_diagramme_und_andere_rahmen() {
        let mut d = doc_with("x");
        for k in ShapeKind::ALL {
            let id = insert_shape(&mut d, Pos::body(0, 0), k);
            let f = &d.frames[&id];
            match f.kind {
                FrameKind::Shape { shape, fill, stroke, .. } => {
                    assert_eq!(shape, k);
                    assert_ne!(stroke, 0);
                    if matches!(k, ShapeKind::Line | ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::ArrowUp | ShapeKind::ArrowDown | ShapeKind::DoubleArrow) {
                        assert_eq!(fill, 0, "{k:?} ohne Füllung");
                    }
                }
                _ => panic!(),
            }
            assert!(f.w >= 6.0 && f.h >= 6.0);
        }
        let c = insert_chart(&mut d, Pos::body(0, 0), ChartKind::Pie);
        match &d.frames[&c].kind {
            FrameKind::Chart { kind, data, legend, .. } => {
                assert_eq!((*kind, data.len(), data[0].len(), *legend), (ChartKind::Pie, 5, 3, true));
            }
            _ => panic!(),
        }
        let f = insert_formula(&mut d, Pos::body(0, 0), "a^2+b^2=c^2");
        let w = insert_drawing(&mut d, Pos::body(0, 0), vec![Stroke { color: 1, w: 2.0, pts: vec![0.0, 0.0, 1.0, 1.0] }], 100.0, 80.0);
        let t = insert_fontwork(&mut d, Pos::body(0, 0), "Titel");
        assert_eq!(d.frames[&f].name, "Formel1");
        assert_eq!(d.frames[&w].name, "Zeichnung1");
        assert_eq!(d.frames[&t].name, "Schriftgrafik1");
        assert_eq!(d.frames[&c].name, "Diagramm1");
        check(&d);
        // unbekannte Story: nichts passiert
        let n = d.frames.len();
        assert_eq!(insert_shape(&mut d, Pos::new(55, 0, 0), ShapeKind::Rect), 0);
        assert_eq!(insert_textbox(&mut d, Pos::new(55, 0, 0), 1.0, 1.0), 0);
        assert_eq!((d.frames.len(), d.stories.len()), (n, 1));
        // winzige/ungültige Größen
        let id = insert_image(&mut d, Pos::body(0, 0), "x", f32::NAN, -5.0, 100.0);
        assert!(d.frames[&id].w >= 6.0 && d.frames[&id].h >= 6.0);
    }

    #[test]
    fn rahmen_entfernen_verschieben_und_reihenfolge() {
        let mut d = doc_with("abcdef");
        let a = insert_shape(&mut d, Pos::body(0, 1), ShapeKind::Rect);
        let t = insert_textbox(&mut d, Pos::body(0, 5), 80.0, 40.0);
        let tstory = d.frames[&t].story().unwrap();
        d.story_mut(tstory).para_mut(0).unwrap().insert(0, "Inhalt", &Attr::default());
        assert_eq!(frame_pos(&d, a), Some(Pos::body(0, 1)));
        assert_eq!(frame_pos(&d, t), Some(Pos::body(0, 5)));
        assert_eq!(frames_in_order(&d), vec![a, t]);
        // Verschieben im selben Absatz nach hinten (Versatz durch das entfernte Zeichen)
        assert!(move_anchor(&mut d, a, Pos::body(0, 8)));
        check(&d);
        assert_eq!(frames_in_order(&d), vec![t, a]);
        assert_eq!(frame_pos(&d, a), Some(Pos::body(0, 7)));
        // in einen anderen Absatz
        d.story_mut(BODY).blocks.push(Block::para(Para::with_text("Standard", "zweiter")));
        assert!(move_anchor(&mut d, a, Pos::body(1, 3)));
        assert_eq!(frame_pos(&d, a), Some(Pos::body(1, 3)));
        assert_eq!(d.body().para(0).unwrap().len(), 7);
        check(&d);
        // nicht in den eigenen Text, nicht in unbekannte Ziele
        assert!(!move_anchor(&mut d, t, Pos::new(tstory, 0, 2)));
        assert!(!move_anchor(&mut d, 999, Pos::body(0, 0)));
        assert!(!move_anchor(&mut d, a, Pos::new(999, 0, 0)));
        assert_eq!(frame_pos(&d, t), Some(Pos::body(0, 4)));
        // Rahmen im Rahmen: Zyklus verhindern
        let inner = insert_textbox(&mut d, Pos::new(tstory, 0, 0), 20.0, 20.0);
        let istory = d.frames[&inner].story().unwrap();
        assert!(!move_anchor(&mut d, t, Pos::new(istory, 0, 0)));
        check(&d);
        // Entfernen räumt Story und Verschachteltes auf
        let n = d.stories.len();
        assert_eq!(remove_frame(&mut d, t), Some(Pos::body(0, 4)));
        check(&d);
        assert!(!d.frames.contains_key(&t) && !d.frames.contains_key(&inner));
        assert_eq!(d.stories.len(), n - 2);
        assert_eq!(remove_frame(&mut d, t), None);
        assert_eq!(d.body().para(0).unwrap().len(), 6);
        // Position in Tabellenblock wird in den Absatz gelegt
        let mut d = doc_with("x");
        super::super::table::insert_table(&mut d, Pos::body(0, 0), 1, 1, &Default::default());
        let id = insert_shape(&mut d, Pos::body(0, 0), ShapeKind::Rect);
        assert!(d.frames.contains_key(&id));
        assert!(frame_pos(&d, id).is_some_and(|p| d.para(p).is_some()));
        check(&d);
    }

    #[test]
    fn stapelreihenfolge_groesse_verankerung() {
        let mut d = doc_with("x");
        let ids: Vec<u32> = (0..4).map(|_| insert_shape(&mut d, Pos::body(0, 0), ShapeKind::Rect)).collect();
        let order = |d: &Doc| {
            let mut v: Vec<(i32, u32)> = d.frames.iter().map(|(k, f)| (f.z, *k)).collect();
            v.sort();
            v.into_iter().map(|x| x.1).collect::<Vec<_>>()
        };
        assert_eq!(order(&d), ids);
        z_order(&mut d, ids[0], ZOp::Front);
        assert_eq!(order(&d), vec![ids[1], ids[2], ids[3], ids[0]]);
        z_order(&mut d, ids[0], ZOp::Backward);
        assert_eq!(order(&d), vec![ids[1], ids[2], ids[0], ids[3]]);
        z_order(&mut d, ids[3], ZOp::Back);
        assert_eq!(order(&d), vec![ids[3], ids[1], ids[2], ids[0]]);
        z_order(&mut d, ids[3], ZOp::Forward);
        assert_eq!(order(&d), vec![ids[1], ids[3], ids[2], ids[0]]);
        z_order(&mut d, ids[0], ZOp::Forward);
        z_order(&mut d, ids[1], ZOp::Backward);
        assert_eq!(order(&d), vec![ids[1], ids[3], ids[2], ids[0]]);
        z_order(&mut d, 999, ZOp::Front);
        // gleiche z-Werte (importiert) werden vereinheitlicht
        for f in d.frames.values_mut() {
            f.z = 0;
        }
        z_order(&mut d, ids[2], ZOp::Front);
        assert_eq!(*order(&d).last().unwrap(), ids[2]);
        let zs: BTreeSet<i32> = d.frames.values().map(|f| f.z).collect();
        assert_eq!(zs.len(), 4);
        // Größe
        resize(&mut d, ids[0], 1.0, 300.0);
        assert_eq!((d.frames[&ids[0]].w, d.frames[&ids[0]].h), (6.0, 300.0));
        resize(&mut d, ids[0], f32::NAN, 5.0);
        resize(&mut d, 999, 5.0, 5.0);
        assert_eq!(d.frames[&ids[0]].h, 300.0);
        // Verankerung
        set_anchor(&mut d, ids[0], Anchor::Para);
        let f = &d.frames[&ids[0]];
        assert_eq!((f.anchor, f.halign), (Anchor::Para, HAlign::Center));
        set_anchor(&mut d, ids[0], Anchor::Page);
        let f = &d.frames[&ids[0]];
        assert_eq!((f.anchor, f.page), (Anchor::Page, 1));
        assert_eq!(f.hrel, RelTo::PageText);
        assert!(frame_pos(&d, ids[0]).is_some(), "Ankerzeichen bleibt");
        d.frames.get_mut(&ids[0]).unwrap().wrap = Wrap::Parallel;
        set_anchor(&mut d, ids[0], Anchor::AsChar);
        let f = &d.frames[&ids[0]];
        assert_eq!((f.wrap, f.page, f.halign, f.x), (Wrap::None, 0, HAlign::Left, 0.0));
        set_anchor(&mut d, 999, Anchor::Page);
        check(&d);
        // an der Seite verankerte Rahmen überstehen gc
        set_anchor(&mut d, ids[1], Anchor::Page);
        assert!(!d.clone().gc());
    }

    #[test]
    fn beschriftung_wie_libreoffice() {
        let mut d = doc_with("Text");
        let id = insert_image(&mut d, Pos::body(0, 2), "img/a.png", 100.0, 60.0, 500.0);
        set_anchor(&mut d, id, Anchor::Para);
        d.frames.get_mut(&id).unwrap().wrap = Wrap::Parallel;
        d.frames.get_mut(&id).unwrap().margin = [3.0; 4];
        let pos = add_caption(&mut d, id, "Abbildung", "Ein Bild", false).unwrap();
        check(&d);
        // Der Anker im Text zeigt jetzt auf einen neuen Rahmen mit den alten Eigenschaften
        let at = frame_pos(&d, id).unwrap();
        assert_ne!(at.s, BODY, "Objekt liegt jetzt im Beschriftungsrahmen");
        let outer = d.owner(at.s);
        let Owner::Frame(oid) = outer else { panic!("{outer:?}") };
        let of = &d.frames[&oid];
        assert_eq!((of.anchor, of.wrap, of.margin), (Anchor::Para, Wrap::Parallel, [3.0; 4]));
        assert!(matches!(of.kind, FrameKind::Text { .. }));
        assert_eq!(frame_pos(&d, oid), Some(Pos::body(0, 2)));
        // Objekt selbst: als Zeichen
        let f = &d.frames[&id];
        assert_eq!((f.anchor, f.wrap, f.margin), (Anchor::AsChar, Wrap::None, [0.0; 4]));
        // Beschriftung unter dem Objekt
        let st = d.story(of.story().unwrap());
        assert_eq!(st.len(), 2);
        let cap = st.para(1).unwrap();
        assert_eq!(cap.style, "Abbildung");
        assert_ne!(cap.id, 0);
        assert!(matches!(cap.inline_at(10), Some(Inline::Field(Field::Seq { cat })) if cat == "Abbildung"));
        let txt = cap.text().replace(OBJ, "#");
        assert_eq!(txt, "Abbildung #: Ein Bild");
        assert_eq!(pos, Pos::new(of.story().unwrap(), 1, 13));
        assert_eq!(&cap.text().chars().skip(pos.o).collect::<String>(), "Ein Bild");
        // darüber, unbekannte Kategorie → „Beschriftung“, leerer Text
        let id2 = insert_shape(&mut d, Pos::body(0, 0), ShapeKind::Rect);
        let p2 = add_caption(&mut d, id2, "Kuchen", "", true).unwrap();
        check(&d);
        let of2 = match d.owner(frame_pos(&d, id2).unwrap().s) {
            Owner::Frame(x) => x,
            o => panic!("{o:?}"),
        };
        let st2 = d.story(d.frames[&of2].story().unwrap());
        assert_eq!(st2.para(0).unwrap().style, "Beschriftung");
        assert!(st2.para(1).unwrap().inline_at(0).is_some());
        assert_eq!(p2, Pos::new(d.frames[&of2].story().unwrap(), 0, st2.para(0).unwrap().len()));
        assert_eq!(st2.para(0).unwrap().text().replace(OBJ, "#"), "Kuchen #");
        // unbekannter Rahmen
        assert_eq!(add_caption(&mut d, 999, "Abbildung", "x", true), None);
    }

    #[test]
    fn tabellenbeschriftung() {
        let mut d = Doc::new();
        super::super::table::insert_table(&mut d, Pos::body(0, 0), 2, 2, &Default::default());
        let p = add_table_caption(&mut d, BODY, 0, "Tabelle", "Umsatz", true).unwrap();
        check(&d);
        assert!(d.body().para(0).is_some() && d.body().table(1).is_some());
        assert_eq!(d.body().para(0).unwrap().style, "Tabelle");
        assert_ne!(d.body().para(0).unwrap().id, 0);
        assert_eq!(p, Pos::body(0, "Tabelle ".len() + 1 + 2));
        let q = add_table_caption(&mut d, BODY, 1, "Tabelle", "Unten", false).unwrap();
        check(&d);
        assert_eq!(q.b, 2);
        assert_eq!(d.body().para(2).unwrap().text().replace(OBJ, "#"), "Tabelle #: Unten");
        assert!(d.body().para(3).is_some());
        assert_eq!(add_table_caption(&mut d, BODY, 0, "Tabelle", "x", true), None, "Block 0 ist kein Tabellenblock");
        assert_eq!(add_table_caption(&mut d, 99, 0, "Tabelle", "x", true), None);
    }

    #[test]
    fn diagrammdaten() {
        let d = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let data = vec![d(&["", "2025", "2026"]), d(&["Q1", "12", "1,5"]), d(&["Q2", "x"])];
        let (labels, series) = chart_series(&data);
        assert_eq!(labels, ["Q1", "Q2"]);
        assert_eq!(series.len(), 2);
        assert_eq!(series[0], ("2025".to_string(), vec![12.0, 0.0]));
        assert_eq!(series[1], ("2026".to_string(), vec![1.5, 0.0]));
        assert_eq!(chart_series(&[]).1.len(), 0);
    }
}
