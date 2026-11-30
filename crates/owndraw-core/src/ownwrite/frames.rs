//! Rahmen: Bilder, Textrahmen, Formen, Diagramme, Formeln einfügen und ändern; Beschriftung, Verankerung, Reihenfolge.

use super::model::*;
use super::notes::{find_inline, inlines_in_order, put_inline};
use super::props::*;
use super::table::para_pos;
use super::style::FrameStyle;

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
        FrameKind::Code { kind, .. } => if kind.is_qr() { "QR-Code" } else { "Strichcode" },
        FrameKind::Signature { .. } => "Signaturzeile",
        FrameKind::Path { .. } => "Pfad",
        FrameKind::Clip { .. } => "Clipart",
        FrameKind::Floating { .. } => "SchwebenderRahmen",
        FrameKind::Media { kind, .. } => kind.label(),
        FrameKind::Sheet { .. } => "Tabellendokument",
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

/// Breite und Höhe des Textbereichs der Standardseite (Bezug für relative Größen der Rahmenvorlagen).
pub fn text_area(doc: &Doc) -> (f32, f32) {
    let p = doc.styles.page_or_default("Standard").p;
    (p.content_w(), (p.h - p.mt - p.mb).max(36.0))
}

/// Fügt einen Textrahmen ein (Vorgaben der Rahmenvorlage „Rahmen“).
pub fn insert_textbox(doc: &mut Doc, pos: Pos, w: f32, h: f32) -> u32 {
    let fs = doc.styles.frame_style_resolved("Rahmen").unwrap_or_default();
    let (tw, th) = text_area(doc);
    let (sw, sh, auto) = fs.size_for(tw, th);
    let f = Frame {
        kind: FrameKind::Text { story: 0, cols: Columns::default() },
        w: if w > 0.0 { w } else { sw.unwrap_or(113.4) },
        h: if h > 0.0 { h } else { sh.unwrap_or(56.7) },
        auto_h: auto,
        fill: fs.fill.clone(),
        opacity: fs.opacity(),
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
    use super::shapes::Cat;
    let (w, h) = match kind {
        ShapeKind::Line => (150.0, 30.0),
        ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::DoubleArrow => (150.0, 40.0),
        ShapeKind::ArrowUp | ShapeKind::ArrowDown => (40.0, 150.0),
        ShapeKind::Rect | ShapeKind::Round | ShapeKind::Callout => (140.0, 80.0),
        ShapeKind::Ellipse | ShapeKind::Cloud => (130.0, 80.0),
        ShapeKind::Bracket | ShapeKind::Brace => (30.0, 100.0),
        ShapeKind::Std(s) => match s.def().cat {
            Cat::Arrow => (130.0, 70.0),
            Cat::Callout => (140.0, 90.0),
            Cat::Flow => (120.0, 70.0),
            _ => (100.0, 100.0),
        },
        _ => (100.0, 100.0),
    };
    let open = kind.is_open() || matches!(kind, ShapeKind::Arrow | ShapeKind::ArrowLeft | ShapeKind::ArrowUp | ShapeKind::ArrowDown | ShapeKind::DoubleArrow);
    let fill = if open { 0 } else { 0xFFDBEAFE };
    let sw = if open { 2.0 } else { 1.5 };
    insert_frame(doc, pos, Frame { kind: FrameKind::Shape { shape: kind, fill, stroke: 0xFF1D4ED8, sw, story: 0 }, w, h, anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt einen QR-Code oder Strichcode ein.
pub fn insert_code(doc: &mut Doc, pos: Pos, kind: super::barcode::CodeKind, content: &str, ecc: super::qr::Ecc) -> u32 {
    let (w, h) = if kind.is_qr() { (100.0, 100.0) } else { (170.0, 70.0) };
    let k = FrameKind::Code { kind, content: content.into(), ecc, quiet: true, fg: 0xFF000000, bg: 0xFFFFFFFF, text: true };
    insert_frame(doc, pos, Frame { kind: k, w, h, keep_ratio: kind.is_qr(), anchor: Anchor::AsChar, alt: format!("{}: {}", kind.label(), content), ..Default::default() })
}

/// Fügt eine Signaturzeile ein.
pub fn insert_signature(doc: &mut Doc, pos: Pos, name: &str, title: &str, email: &str, hint: &str) -> u32 {
    let k = FrameKind::Signature { name: name.into(), title: title.into(), email: email.into(), hint: hint.into(), signed: String::new() };
    insert_frame(doc, pos, Frame { kind: k, w: 220.0, h: 70.0, anchor: Anchor::AsChar, alt: "Signaturzeile".into(), ..Default::default() })
}

/// Fügt einen Pfad (Polygon/Kurve) ein. `abs` sind Knoten in beliebigen Einheiten (Griffe als Versatz); der Rahmen
/// wird auf die Ausdehnung zugeschnitten.
pub fn insert_path(doc: &mut Doc, pos: Pos, abs: &[super::gfx::PathNode], closed: bool) -> u32 {
    if abs.len() < 2 {
        return 0;
    }
    let (nodes, [_, _, w, h]) = super::gfx::normalize(abs);
    let open = !closed;
    let k = FrameKind::Path { nodes, closed, fill: if open { 0 } else { 0xFFDBEAFE }, stroke: 0xFF1D4ED8, sw: if open { 2.0 } else { 1.5 } };
    insert_frame(doc, pos, Frame { kind: k, w: w.max(4.0), h: h.max(4.0), anchor: Anchor::AsChar, ..Default::default() })
}

/// Fügt eine mitgelieferte Clipart (`Thema/Name`) ein.
pub fn insert_clip(doc: &mut Doc, pos: Pos, id: &str) -> u32 {
    if super::clipart::find(id).is_none() {
        return 0;
    }
    insert_frame(doc, pos, Frame { kind: FrameKind::Clip { id: id.into() }, w: 80.0, h: 80.0, keep_ratio: true, anchor: Anchor::AsChar, alt: id.rsplit('/').next().unwrap_or(id).into(), ..Default::default() })
}

/// Fügt einen schwebenden Rahmen (iframe) ein, der `src` zeigt (Adresse oder Datei). Rückgabe: Rahmennummer.
pub fn insert_floating(doc: &mut Doc, pos: Pos, src: &str, name: &str, w: f32, h: f32) -> u32 {
    let kind = FrameKind::Floating { src: src.trim().to_string(), name: name.trim().to_string(), scroll: 0, border: 0, space: None, preview: String::new() };
    let w = if w.is_finite() { w.clamp(20.0, 2000.0) } else { 340.0 };
    let h = if h.is_finite() { h.clamp(20.0, 2000.0) } else { 200.0 };
    insert_frame(doc, pos, Frame { kind, w, h, anchor: Anchor::Para, wrap: Wrap::None, alt: name.trim().to_string(), ..Default::default() })
}

/// Fügt ein Diagramm mit Beispieldaten ein (wie im alten Editor).
pub fn insert_chart(doc: &mut Doc, pos: Pos, kind: ChartKind) -> u32 {
    let d = |r: &[&str]| r.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let data = match kind {
        ChartKind::Bubble => vec![d(&["", "Y1", "Größe1"]), d(&["1", "12", "5"]), d(&["2", "18", "12"]), d(&["3", "9", "8"]), d(&["4", "22", "20"])],
        ChartKind::Stock => vec![d(&["", "Eröffnung", "Hoch", "Tief", "Schluss"]), d(&["Mo", "10", "14", "9", "13"]), d(&["Di", "13", "16", "12", "12"]), d(&["Mi", "12", "15", "11", "14"]), d(&["Do", "14", "18", "13", "17"])],
        _ => vec![d(&["", "2025", "2026"]), d(&["Q1", "12", "15"]), d(&["Q2", "18", "21"]), d(&["Q3", "9", "14"]), d(&["Q4", "22", "26"])],
    };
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
    let next = doc.frames.remove(&id).map(|f| f.next).unwrap_or(0);
    chain_repair(doc, id, next);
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
        Anchor::Frame => {
            // Bezug ist der umgebende Rahmen (dessen Inhaltsfläche)
            f.page = 0;
            if matches!(f.hrel, RelTo::Para | RelTo::Char) {
                f.hrel = RelTo::PageText;
            }
            if matches!(f.vrel, RelTo::Para | RelTo::Char) {
                f.vrel = RelTo::PageText;
            }
        }
        _ => f.page = 0,
    }
    if matches!(old, Anchor::Page | Anchor::Frame) && matches!(f.hrel, RelTo::Page | RelTo::PageText) && !matches!(a, Anchor::Page | Anchor::Frame) {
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

// ---------------------------------------------------------------- Gruppen

/// Alle Rahmen der Gruppe von `id` (einschließlich `id`); ohne Gruppe nur `id` selbst. Leer, wenn es `id` nicht gibt.
pub fn group_members(doc: &Doc, id: u32) -> Vec<u32> {
    let Some(f) = doc.frames.get(&id) else { return Vec::new() };
    if f.group == 0 {
        return vec![id];
    }
    let g = f.group;
    let v: Vec<u32> = doc.frames.iter().filter(|(_, f)| f.group == g).map(|(k, _)| *k).collect();
    if v.len() < 2 {
        vec![id]
    } else {
        v
    }
}

/// Fasst Rahmen zu einer Gruppe zusammen (sie werden danach gemeinsam verschoben und in der Größe geändert).
/// Rahmen, die schon in einer Gruppe sind, wechseln in die neue. Liefert die Gruppennummer; `None` bei weniger als
/// zwei vorhandenen Rahmen.
pub fn group(doc: &mut Doc, ids: &[u32]) -> Option<u32> {
    let mut v: Vec<u32> = ids.iter().copied().filter(|i| doc.frames.contains_key(i)).collect();
    v.sort_unstable();
    v.dedup();
    if v.len() < 2 {
        return None;
    }
    let g = doc.id();
    for i in v {
        if let Some(f) = doc.frames.get_mut(&i) {
            f.group = g;
        }
    }
    Some(g)
}

/// Löst die Gruppe von `id` auf. Liefert die Zahl der Rahmen, die aus der Gruppe gelöst wurden.
pub fn ungroup(doc: &mut Doc, id: u32) -> usize {
    let Some(g) = doc.frames.get(&id).map(|f| f.group).filter(|g| *g != 0) else { return 0 };
    let mut n = 0;
    for f in doc.frames.values_mut().filter(|f| f.group == g) {
        f.group = 0;
        n += 1;
    }
    n
}

/// Die übrigen Rahmen der Gruppe von `id` folgen einer Änderung von Lage und Größe des Rahmens `id`
/// (`alt`/`neu` = x, y, Breite, Höhe): Abstände und Größen werden im selben Verhältnis geändert. Nur Rahmen mit
/// freier Lage (Abstand von links/oben) werden verschoben; die Größe ändert sich bei allen.
pub fn group_follow(doc: &mut Doc, id: u32, alt: [f32; 4], neu: [f32; 4]) {
    if alt.iter().chain(neu.iter()).any(|v| !v.is_finite()) {
        return;
    }
    let sx = if alt[2] > 0.5 { (neu[2] / alt[2]).clamp(0.01, 100.0) } else { 1.0 };
    let sy = if alt[3] > 0.5 { (neu[3] / alt[3]).clamp(0.01, 100.0) } else { 1.0 };
    for m in group_members(doc, id) {
        if m == id {
            continue;
        }
        let Some(f) = doc.frames.get_mut(&m) else { continue };
        if f.halign == HAlign::From {
            f.x = neu[0] + (f.x - alt[0]) * sx;
        }
        if f.valign == VAlignF::From {
            f.y = neu[1] + (f.y - alt[1]) * sy;
        }
        if (sx - 1.0).abs() > 1e-4 || (sy - 1.0).abs() > 1e-4 {
            f.w = (f.w * sx).max(6.0);
            f.h = (f.h * sy).max(6.0);
        }
    }
}

/// Verschiebungen (dx, dy) für „Objekte ausrichten“ bezogen auf den gemeinsamen Umriss der Rechtecke
/// (x, y, Breite, Höhe). `modus`: 0 links, 1 waagerecht mittig, 2 rechts, 3 oben, 4 senkrecht mittig, 5 unten.
pub fn align_deltas(rects: &[[f32; 4]], modus: i32) -> Vec<[f32; 2]> {
    if rects.is_empty() || rects.iter().flatten().any(|v| !v.is_finite()) {
        return vec![[0.0; 2]; rects.len()];
    }
    let l = rects.iter().map(|r| r[0]).fold(f32::MAX, f32::min);
    let t = rects.iter().map(|r| r[1]).fold(f32::MAX, f32::min);
    let r = rects.iter().map(|r| r[0] + r[2]).fold(f32::MIN, f32::max);
    let b = rects.iter().map(|r| r[1] + r[3]).fold(f32::MIN, f32::max);
    rects
        .iter()
        .map(|q| match modus {
            0 => [l - q[0], 0.0],
            1 => [(l + r) / 2.0 - (q[0] + q[2] / 2.0), 0.0],
            2 => [r - (q[0] + q[2]), 0.0],
            3 => [0.0, t - q[1]],
            4 => [0.0, (t + b) / 2.0 - (q[1] + q[3] / 2.0)],
            5 => [0.0, b - (q[1] + q[3])],
            _ => [0.0; 2],
        })
        .collect()
}

/// Verschiebungen für „Objekte verteilen“: Das erste und das letzte Objekt (nach Lage) bleiben stehen, die
/// Abstände dazwischen werden gleich groß. Erst ab drei Rechtecken sinnvoll, sonst `None`.
pub fn distribute_deltas(rects: &[[f32; 4]], senkrecht: bool) -> Option<Vec<f32>> {
    if rects.len() < 3 || rects.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let (p, s) = if senkrecht { (1, 3) } else { (0, 2) };
    let mut idx: Vec<usize> = (0..rects.len()).collect();
    idx.sort_by(|a, b| rects[*a][p].total_cmp(&rects[*b][p]));
    let first = rects[idx[0]];
    let end = rects.iter().map(|r| r[p] + r[s]).fold(f32::MIN, f32::max);
    let total: f32 = idx.iter().map(|i| rects[*i][s]).sum();
    let gap = (end - first[p] - total) / (rects.len() - 1) as f32;
    let mut out = vec![0.0; rects.len()];
    let mut pos = first[p] + first[s] + gap;
    for &i in &idx[1..] {
        out[i] = pos - rects[i][p];
        pos += rects[i][s] + gap;
    }
    Some(out)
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

/// Beschriftung: ein neuer Textrahmen übernimmt Anker, Umlauf und Ausrichtung des Objekts und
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

// ------------------------------------------------------------------------------------------------ Verkettung

/// Vorgänger eines Textrahmens in einer Kette (der Rahmen, dessen `next` auf `id` zeigt).
pub fn chain_prev(doc: &Doc, id: u32) -> Option<u32> {
    if id == 0 {
        return None;
    }
    doc.frames.iter().find(|(k, f)| **k != id && f.next == id).map(|(k, _)| *k)
}

/// Erster Rahmen der Kette, in der `id` steht (ohne Kette: `id`). Kreise werden abgebrochen.
pub fn chain_head(doc: &Doc, id: u32) -> u32 {
    let mut cur = id;
    for _ in 0..1000 {
        match chain_prev(doc, cur) {
            Some(p) if p != id => cur = p,
            _ => break,
        }
    }
    cur
}

/// Alle Rahmen einer Kette in Reihenfolge, ab dem ersten (ohne Kette: nur `id`).
pub fn chain_of(doc: &Doc, id: u32) -> Vec<u32> {
    let head = chain_head(doc, id);
    let mut v = vec![head];
    let mut cur = head;
    while let Some(n) = doc.frames.get(&cur).map(|f| f.next).filter(|n| *n != 0 && doc.frames.contains_key(n)) {
        if v.contains(&n) || v.len() > 1000 {
            break;
        }
        v.push(n);
        cur = n;
    }
    v
}

/// Story mit dem Text einer Kette (die des ersten Rahmens).
pub fn chain_story(doc: &Doc, id: u32) -> Option<u32> {
    doc.frames.get(&chain_head(doc, id)).and_then(|f| match &f.kind {
        FrameKind::Text { story, .. } => Some(*story),
        _ => None,
    })
}

/// Kann `a` mit `b` verkettet werden? `Err` mit Begründung für die Oberfläche.
pub fn can_chain(doc: &Doc, a: u32, b: u32) -> Result<(), &'static str> {
    let (Some(fa), Some(fb)) = (doc.frames.get(&a), doc.frames.get(&b)) else { return Err("Rahmen nicht gefunden.") };
    if a == b {
        return Err("Ein Rahmen kann nicht mit sich selbst verkettet werden.");
    }
    if !matches!(fa.kind, FrameKind::Text { .. }) || !matches!(fb.kind, FrameKind::Text { .. }) {
        return Err("Nur Textrahmen lassen sich verketten.");
    }
    if fa.next != 0 {
        return Err("Der Rahmen hat schon einen Nachfolger.");
    }
    if chain_prev(doc, b).is_some() {
        return Err("Der Zielrahmen hat schon einen Vorgänger.");
    }
    if chain_of(doc, b).contains(&a) {
        return Err("Die Verkettung ergäbe einen Kreis.");
    }
    if let Some(bs) = fb.story() {
        if chain_story(doc, a) == Some(bs) {
            return Err("Die Rahmen teilen sich schon den Text.");
        }
    }
    Ok(())
}

/// Verkettet Textrahmen `a` mit `b`: der Text läuft von `a` in `b` weiter. Text, der schon in `b` (und dessen
/// Folgerahmen) steht, wird an den Text der Kette angehängt. Liefert `false`, wenn es nicht geht.
pub fn chain(doc: &mut Doc, a: u32, b: u32) -> bool {
    if can_chain(doc, a, b).is_err() {
        return false;
    }
    let (Some(head_s), Some(bs)) = (chain_story(doc, a), doc.frames.get(&b).and_then(|f| f.story())) else { return false };
    let moved = doc.story(bs).blocks.clone();
    let has_text = moved.iter().any(|blk| blk.as_para().is_none_or(|p| !p.is_empty()));
    if has_text && head_s != bs {
        let style = moved.first().and_then(|blk| blk.as_para()).map(|p| p.style.clone()).unwrap_or_else(|| "Rahmeninhalt".into());
        doc.story_mut(head_s).blocks.extend(moved);
        doc.story_mut(head_s).fix();
        *doc.story_mut(bs) = Story::with_style(&style);
    }
    if let Some(f) = doc.frames.get_mut(&a) {
        f.next = b;
    }
    true
}

/// Löst die Verkettung hinter `a` (der Text bleibt im ersten Rahmen der Kette). `false`, wenn `a` keinen
/// Nachfolger hatte.
pub fn unchain(doc: &mut Doc, a: u32) -> bool {
    match doc.frames.get_mut(&a) {
        Some(f) if f.next != 0 => {
            f.next = 0;
            true
        }
        _ => false,
    }
}

/// Nach dem Entfernen eines Rahmens: die Kette schließt sich wieder (Vorgänger zeigt auf den Nachfolger).
fn chain_repair(doc: &mut Doc, id: u32, next: u32) {
    let next = if doc.frames.contains_key(&next) { next } else { 0 };
    for f in doc.frames.values_mut() {
        if f.next == id {
            f.next = next;
        }
    }
}

// ------------------------------------------------------------------------------------------------ Kontur

/// Anzahl der Zeilenstreifen einer Kontur.
pub const CONTOUR_ROWS: usize = 48;

/// Kontur eines Rahmens als Zeilenstreifen: je Streifen (gleich hoch, von oben) die belegten x-Bereiche, alles
/// relativ zur Rahmengröße (0..1). Quelle: eigenes Polygon, sonst Formumriss, sonst das ganze Rechteck.
pub type ContourRows = Vec<Vec<(f32, f32)>>;

/// Polygonzüge der Kontur (relativ 0..1): eigenes Polygon oder Umriss der Form; `None` = Rechteck.
pub fn contour_polys(f: &Frame) -> Option<Vec<Vec<(f32, f32)>>> {
    if f.contour_pts.len() >= 6 {
        let v: Vec<(f32, f32)> = f.contour_pts.chunks_exact(2).filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| (p[0].clamp(-1.0, 2.0), p[1].clamp(-1.0, 2.0))).collect();
        if v.len() >= 3 {
            return Some(vec![v]);
        }
    }
    if let FrameKind::Shape { shape, .. } = &f.kind {
        let path = super::objects::shape_path(*shape, 100.0, 100.0)?;
        let mut polys: Vec<Vec<(f32, f32)>> = Vec::new();
        let mut cur: Vec<(f32, f32)> = Vec::new();
        let mut last = (0.0f32, 0.0f32);
        let mut start = (0.0f32, 0.0f32);
        use tiny_skia::PathSegment as PS;
        for seg in path.segments() {
            match seg {
                PS::MoveTo(p) => {
                    if cur.len() >= 2 {
                        polys.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                    last = (p.x, p.y);
                    start = last;
                    cur.push(last);
                }
                PS::LineTo(p) => {
                    last = (p.x, p.y);
                    cur.push(last);
                }
                PS::QuadTo(c, p) => {
                    for k in 1..=8 {
                        let t = k as f32 / 8.0;
                        let u = 1.0 - t;
                        cur.push((u * u * last.0 + 2.0 * u * t * c.x + t * t * p.x, u * u * last.1 + 2.0 * u * t * c.y + t * t * p.y));
                    }
                    last = (p.x, p.y);
                }
                PS::CubicTo(c1, c2, p) => {
                    for k in 1..=10 {
                        let t = k as f32 / 10.0;
                        let u = 1.0 - t;
                        let x = u * u * u * last.0 + 3.0 * u * u * t * c1.x + 3.0 * u * t * t * c2.x + t * t * t * p.x;
                        let y = u * u * u * last.1 + 3.0 * u * u * t * c1.y + 3.0 * u * t * t * c2.y + t * t * t * p.y;
                        cur.push((x, y));
                    }
                    last = (p.x, p.y);
                }
                PS::Close => {
                    cur.push(start);
                    last = start;
                }
            }
        }
        if cur.len() >= 2 {
            polys.push(cur);
        }
        let polys: Vec<Vec<(f32, f32)>> = polys.into_iter().map(|p| p.into_iter().map(|(x, y)| (x / 100.0, y / 100.0)).collect()).collect();
        // offene Linien (Linie, Pfeil): keine Fläche → Rechteck
        if polys.iter().all(|p| p.len() < 3) {
            return None;
        }
        return Some(polys);
    }
    None
}

/// Belegte x-Bereiche eines Polygonzugs auf Höhe `y` (gerade-ungerade-Regel), sortiert.
fn scan(polys: &[Vec<(f32, f32)>], y: f32) -> Vec<(f32, f32)> {
    let mut xs: Vec<f32> = Vec::new();
    for p in polys {
        let n = p.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let (a, b) = (p[i], p[(i + 1) % n]);
            if (a.1 <= y && b.1 > y) || (b.1 <= y && a.1 > y) {
                let t = (y - a.1) / (b.1 - a.1);
                xs.push(a.0 + t * (b.0 - a.0));
            }
        }
    }
    xs.retain(|v| v.is_finite());
    xs.sort_by(|a, b| a.total_cmp(b));
    xs.chunks_exact(2).map(|c| (c[0], c[1])).collect()
}

/// Bereiche vereinigen (sortiert, überlappende zusammengefasst).
pub fn merge_spans(mut v: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    v.retain(|s| s.0.is_finite() && s.1.is_finite() && s.1 >= s.0);
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(v.len());
    for s in v {
        match out.last_mut() {
            Some(l) if s.0 <= l.1 + 1e-4 => l.1 = l.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

thread_local! {
    static CONTOURS: std::cell::RefCell<std::collections::HashMap<u64, std::sync::Arc<ContourRows>>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Zeilenstreifen der Kontur eines Rahmens (zwischengespeichert); `None` = Rechteck.
pub fn contour_rows(f: &Frame) -> Option<std::sync::Arc<ContourRows>> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for v in &f.contour_pts {
        v.to_bits().hash(&mut h);
    }
    if let FrameKind::Shape { shape, .. } = &f.kind {
        format!("{shape:?}").hash(&mut h);
    }
    let key = h.finish();
    if let Some(r) = CONTOURS.with(|m| m.borrow().get(&key).cloned()) {
        return Some(r);
    }
    let polys = contour_polys(f)?;
    let mut rows = Vec::with_capacity(CONTOUR_ROWS);
    for j in 0..CONTOUR_ROWS {
        let (y0, y1) = (j as f32 / CONTOUR_ROWS as f32, (j + 1) as f32 / CONTOUR_ROWS as f32);
        let mut v = Vec::new();
        for k in 0..=4 {
            v.extend(scan(&polys, y0 + (y1 - y0) * k as f32 / 4.0 + if k == 4 { -1e-4 } else { 0.0 }));
        }
        rows.push(merge_spans(v.into_iter().map(|(a, b)| (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0))).filter(|s| s.1 > s.0).collect()));
    }
    let rows = std::sync::Arc::new(rows);
    CONTOURS.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() > 256 {
            m.clear();
        }
        m.insert(key, rows.clone());
    });
    Some(rows)
}

/// Polygon (relativ 0..1, x/y abwechselnd) aus den deckenden Pixeln eines Bilds (Alpha > 32): linke Kanten von oben
/// nach unten, rechte von unten nach oben – die äußere Hülle in Zeilenstreifen. Zuschnitt (`crop` links, oben, rechts,
/// unten als Anteile) und Spiegeln werden berücksichtigt. Leer, wenn das Bild ganz durchsichtig ist.
pub fn contour_from_alpha(pm: &tiny_skia::Pixmap, crop: [f32; 4], flip_h: bool, flip_v: bool) -> Vec<f32> {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    if w == 0 || h == 0 {
        return Vec::new();
    }
    let c = crop.map(|v| if v.is_finite() { v.clamp(0.0, 0.95) } else { 0.0 });
    let (x0, x1) = ((c[0] * w as f32) as usize, ((1.0 - c[2]) * w as f32).ceil().max(c[0] * w as f32 + 1.0) as usize);
    let (y0, y1) = ((c[1] * h as f32) as usize, ((1.0 - c[3]) * h as f32).ceil().max(c[1] * h as f32 + 1.0) as usize);
    let (x1, y1) = (x1.min(w), y1.min(h));
    let (cw, ch) = ((x1 - x0).max(1) as f32, (y1 - y0).max(1) as f32);
    let data = pm.data();
    let n = 32usize;
    let mut left: Vec<(f32, f32)> = Vec::new();
    let mut right: Vec<(f32, f32)> = Vec::new();
    for j in 0..n {
        let ya = y0 + (j * (y1 - y0)) / n;
        let yb = (y0 + ((j + 1) * (y1 - y0)) / n).max(ya + 1).min(y1);
        let (mut lo, mut hi) = (usize::MAX, 0usize);
        for y in ya..yb {
            for x in x0..x1 {
                if data[(y * w + x) * 4 + 3] > 32 {
                    lo = lo.min(x);
                    hi = hi.max(x + 1);
                }
            }
        }
        if lo == usize::MAX {
            continue;
        }
        let (ry0, ry1) = ((ya - y0) as f32 / ch, (yb - y0) as f32 / ch);
        let (rx0, rx1) = ((lo - x0) as f32 / cw, (hi - x0) as f32 / cw);
        left.push((rx0, ry0));
        left.push((rx0, ry1));
        right.push((rx1, ry0));
        right.push((rx1, ry1));
    }
    if left.is_empty() {
        return Vec::new();
    }
    let mut pts: Vec<(f32, f32)> = left;
    pts.extend(right.into_iter().rev());
    // gleiche Punkte hintereinander zusammenfassen
    pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4);
    let mut out = Vec::with_capacity(pts.len() * 2);
    for (x, y) in pts {
        let x = if flip_h { 1.0 - x } else { x };
        let y = if flip_v { 1.0 - y } else { y };
        out.push(x);
        out.push(y);
    }
    out
}

/// Verknüpft den Rahmen mit der Rahmenvorlage `name` (leer = Verknüpfung lösen) und übernimmt deren Werte
/// (einschließlich der geerbten). Rückgabe: ob sich etwas geändert hat; unbekannte Vorlagen werden abgelehnt.
pub fn link_style(doc: &mut Doc, id: u32, name: &str) -> bool {
    if !doc.frames.contains_key(&id) {
        return false;
    }
    if name.is_empty() {
        let f = doc.frames.get_mut(&id).unwrap();
        let had = !f.style.is_empty();
        f.style.clear();
        return had;
    }
    let Some(st) = doc.styles.frame_style_resolved(name) else { return false };
    let (tw, th) = text_area(doc);
    let sz = st.size_for(tw, th);
    let Some(f) = doc.frames.get(&id) else { return false };
    if f.style == name && f.anchor == st.anchor && f.wrap == st.wrap && f.halign == st.halign && f.valign == st.valign && f.margin == st.margin && f.borders == st.borders && f.bg == st.bg && f.x == st.x && f.y == st.y && f.fill == st.fill && f.opacity == st.opacity() && sz.0.is_none_or(|w| f.w == w) && sz.1.is_none_or(|h| f.h == h) && (!sz.2 || f.auto_h) {
        return false;
    }
    let f = doc.frames.get_mut(&id).unwrap();
    f.style = name.to_string();
    f.anchor = st.anchor;
    f.wrap = st.wrap;
    f.halign = st.halign;
    f.valign = st.valign;
    f.margin = st.margin;
    f.borders = st.borders;
    f.bg = st.bg;
    f.x = st.x;
    f.y = st.y;
    f.fill = st.fill.clone();
    f.opacity = st.opacity();
    apply_style_size(f, sz);
    true
}

/// Größe aus der Vorlage übernehmen (Bilder behalten bei fester Breite das Seitenverhältnis).
fn apply_style_size(f: &mut Frame, sz: (Option<f32>, Option<f32>, bool)) {
    let (w0, h0) = (f.w, f.h);
    if let Some(w) = sz.0 {
        f.w = w;
        if sz.1.is_none() && f.keep_ratio && w0 > 0.0 {
            f.h = (h0 * w / w0).clamp(1.0, 5000.0);
        }
    }
    if let Some(h) = sz.1 {
        f.h = h;
        if sz.0.is_none() && f.keep_ratio && h0 > 0.0 {
            f.w = (w0 * h / h0).clamp(1.0, 5000.0);
        }
    }
    if sz.2 {
        f.auto_h = true;
    }
}

/// Die aufgelösten Rahmenvorlagen (mit geerbten Werten), um nach einer Änderung [`propagate_styles`] zu füttern.
pub fn style_snapshot(doc: &Doc) -> Vec<FrameStyle> {
    doc.styles.frame.iter().filter_map(|s| doc.styles.frame_style_resolved(&s.name)).collect()
}

/// Nach einer Änderung von Rahmenvorlagen: Rahmen mit verknüpfter Vorlage übernehmen die neuen Werte, soweit sie noch
/// den bisherigen Wert (`before`) haben; bewusst abweichende Werte bleiben. Rückgabe: Anzahl geänderter Rahmen.
pub fn propagate_styles(doc: &mut Doc, before: &[FrameStyle]) -> usize {
    let mut n = 0;
    let (tw, th) = text_area(doc);
    let ids: Vec<u32> = doc.frames.iter().filter(|(_, f)| !f.style.is_empty()).map(|(i, _)| *i).collect();
    for id in ids {
        let Some(name) = doc.frames.get(&id).map(|f| f.style.clone()) else { continue };
        let (Some(old), Some(new)) = (before.iter().find(|s| s.name == name), doc.styles.frame_style_resolved(&name)) else { continue };
        let f = doc.frames.get_mut(&id).unwrap();
        let mut ch = false;
        if f.anchor == old.anchor && old.anchor != new.anchor {
            f.anchor = new.anchor;
            ch = true;
        }
        if f.wrap == old.wrap && old.wrap != new.wrap {
            f.wrap = new.wrap;
            ch = true;
        }
        if f.halign == old.halign && old.halign != new.halign {
            f.halign = new.halign;
            ch = true;
        }
        if f.valign == old.valign && old.valign != new.valign {
            f.valign = new.valign;
            ch = true;
        }
        if f.margin == old.margin && old.margin != new.margin {
            f.margin = new.margin;
            ch = true;
        }
        if f.borders == old.borders && old.borders != new.borders {
            f.borders = new.borders;
            ch = true;
        }
        if f.bg == old.bg && old.bg != new.bg {
            f.bg = new.bg;
            ch = true;
        }
        if f.fill == old.fill && old.fill != new.fill {
            f.fill = new.fill.clone();
            ch = true;
        }
        if f.opacity == old.opacity() && old.opacity() != new.opacity() {
            f.opacity = new.opacity();
            ch = true;
        }
        let (so, sn) = (old.size_for(tw, th), new.size_for(tw, th));
        if so != sn {
            let mut sz = sn;
            // nur Werte übernehmen, die der Rahmen noch von der alten Vorlage hat
            if so.0.is_some_and(|w| f.w != w) {
                sz.0 = None;
            }
            if so.1.is_some_and(|h| f.h != h) {
                sz.1 = None;
            }
            let before = (f.w, f.h, f.auto_h);
            apply_style_size(f, sz);
            ch |= before != (f.w, f.h, f.auto_h);
        }
        if f.x == old.x && old.x != new.x {
            f.x = new.x;
            ch = true;
        }
        if f.y == old.y && old.y != new.y {
            f.y = new.y;
            ch = true;
        }
        n += ch as usize;
    }
    n
}

#[cfg(test)]
mod tests {
    #[test]
    fn ausrichten_und_verteilen() {
        let r = [[10.0, 0.0, 20.0, 10.0], [50.0, 30.0, 10.0, 10.0], [100.0, 5.0, 30.0, 20.0]];
        let d = align_deltas(&r, 0);
        assert_eq!(d.iter().map(|v| v[0]).collect::<Vec<_>>(), vec![0.0, -40.0, -90.0]);
        let d = align_deltas(&r, 2);
        assert_eq!(d[2][0], 0.0);
        assert_eq!(d[0][0], 100.0);
        let d = align_deltas(&r, 5);
        assert_eq!(d[1][1], 0.0);
        assert_eq!(d[0][1], 30.0);
        let d = align_deltas(&r, 4);
        assert_eq!(d[1][1], -15.0);
        assert!(align_deltas(&[], 0).is_empty());
        assert_eq!(align_deltas(&[[f32::NAN; 4]], 1), vec![[0.0; 2]]);
        // verteilen: Breiten 20/10/30, Gesamtbreite 10..130 -> Lücke (120-60)/2 = 30
        let v = distribute_deltas(&r, false).unwrap();
        assert_eq!(v[0], 0.0);
        assert_eq!(v[1], 10.0 + 20.0 + 30.0 - 50.0);
        assert_eq!(v[2], 0.0);
        assert!(distribute_deltas(&r[..2], false).is_none());
        assert!(distribute_deltas(&r, true).is_some());
    }

    use super::*;
    use crate::ownwrite::style::FS_BG;
    use crate::ownwrite::table::tests::check;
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
    fn gruppen_bilden_verschieben_loesen() {
        let mut d = doc_with("x");
        let ids: Vec<u32> = (0..3).map(|_| insert_shape(&mut d, Pos::body(0, 0), ShapeKind::Rect)).collect();
        assert_eq!(group(&mut d, &ids[..1]), None, "eine allein ist keine Gruppe");
        assert_eq!(group(&mut d, &[ids[0], 999]), None);
        for (i, id) in ids.iter().enumerate() {
            let f = d.frames.get_mut(id).unwrap();
            f.halign = HAlign::From;
            f.valign = VAlignF::From;
            f.x = 10.0 * (i + 1) as f32;
            f.y = 20.0;
            f.w = 40.0;
            f.h = 20.0;
        }
        let g = group(&mut d, &[ids[0], ids[1]]).unwrap();
        assert_eq!(group_members(&d, ids[1]).len(), 2);
        assert_eq!(group_members(&d, ids[2]), vec![ids[2]]);
        assert_eq!(d.frames[&ids[0]].group, g);
        // verschieben: ids[0] um 5 nach rechts, 7 nach unten
        group_follow(&mut d, ids[0], [10.0, 20.0, 40.0, 20.0], [15.0, 27.0, 40.0, 20.0]);
        assert_eq!((d.frames[&ids[1]].x, d.frames[&ids[1]].y), (25.0, 27.0));
        assert_eq!(d.frames[&ids[2]].x, 30.0, "nicht in der Gruppe");
        // Größe doppelt: Abstand und Größe der Nachbarn wachsen mit
        group_follow(&mut d, ids[0], [15.0, 27.0, 40.0, 20.0], [15.0, 27.0, 80.0, 40.0]);
        let f = &d.frames[&ids[1]];
        assert_eq!((f.x, f.w, f.h), (35.0, 80.0, 40.0));
        group_follow(&mut d, ids[0], [f32::NAN, 0.0, 1.0, 1.0], [0.0; 4]);
        assert_eq!(ungroup(&mut d, ids[0]), 2);
        assert_eq!(ungroup(&mut d, ids[0]), 0);
        assert_eq!(group_members(&d, ids[1]), vec![ids[1]]);
        assert!(group_members(&d, 999).is_empty());
        check(&d);
    }

    #[test]
    fn verankerung_am_rahmen() {
        let mut d = doc_with("x");
        let id = insert_shape(&mut d, Pos::body(0, 0), ShapeKind::Rect);
        set_anchor(&mut d, id, Anchor::Frame);
        let f = &d.frames[&id];
        assert_eq!((f.anchor, f.hrel, f.vrel), (Anchor::Frame, RelTo::PageText, RelTo::PageText));
        set_anchor(&mut d, id, Anchor::Para);
        let f = &d.frames[&id];
        assert_eq!((f.hrel, f.vrel), (RelTo::Para, RelTo::Para));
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
    fn beschriftung_als_rahmen() {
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

    #[test]
    fn rahmen_verketten_und_loesen() {
        let mut d = doc_with("Hallo");
        let a = insert_textbox(&mut d, Pos::body(0, 0), 100.0, 30.0);
        let b = insert_textbox(&mut d, Pos::body(0, 1), 100.0, 30.0);
        let c = insert_textbox(&mut d, Pos::body(0, 2), 100.0, 30.0);
        let img = insert_image(&mut d, Pos::body(0, 3), "x.png", 10.0, 10.0, 100.0);
        let sb = d.frames[&b].story().unwrap();
        d.story_mut(sb).para_mut(0).unwrap().insert(0, "Text in B", &Attr::default());
        assert!(can_chain(&d, a, a).is_err());
        assert!(can_chain(&d, a, img).is_err());
        assert!(chain(&mut d, a, b));
        // Text aus B steht jetzt im Text der Kette
        let sa = d.frames[&a].story().unwrap();
        assert!(d.story(sa).blocks.iter().any(|blk| blk.as_para().is_some_and(|p| p.text() == "Text in B")));
        assert!(d.story(sb).blocks.iter().all(|blk| blk.as_para().is_none_or(|p| p.is_empty())));
        assert!(chain(&mut d, b, c));
        assert_eq!(chain_of(&d, c), vec![a, b, c]);
        assert_eq!(chain_head(&d, c), a);
        assert_eq!(chain_story(&d, c), Some(sa));
        assert_eq!(chain_prev(&d, b), Some(a));
        // Kreis verboten
        assert!(!chain(&mut d, c, a));
        // Mittleren Rahmen löschen: Kette schließt sich
        remove_frame(&mut d, b);
        assert_eq!(d.frames[&a].next, c);
        assert!(unchain(&mut d, a));
        assert!(!unchain(&mut d, a));
        assert_eq!(chain_of(&d, a), vec![a]);
        check(&d);
        // kaputte Verweise: kein Absturz, keine Endlosschleife
        d.frames.get_mut(&a).unwrap().next = c;
        d.frames.get_mut(&c).unwrap().next = a;
        assert!(chain_of(&d, a).len() <= 2);
        let _ = chain_head(&d, c);
    }

    #[test]
    fn kontur_aus_polygon_form_und_bild() {
        let mut f = Frame { contour_pts: vec![0.5, 0.0, 1.0, 1.0, 0.0, 1.0], ..Default::default() };
        let rows = contour_rows(&f).unwrap();
        assert_eq!(rows.len(), CONTOUR_ROWS);
        // Dreieck: oben schmal, unten breit
        let w = |r: &Vec<(f32, f32)>| r.iter().map(|s| s.1 - s.0).sum::<f32>();
        assert!(w(&rows[2]) < 0.2 && w(&rows[CONTOUR_ROWS - 2]) > 0.8);
        // Ellipse als Form
        f.contour_pts.clear();
        f.kind = FrameKind::Shape { shape: ShapeKind::Ellipse, fill: 0, stroke: 0, sw: 1.0, story: 0 };
        let rows = contour_rows(&f).unwrap();
        assert!(w(&rows[0]) < w(&rows[CONTOUR_ROWS / 2]));
        // Textrahmen ohne Polygon: Rechteck
        assert!(contour_rows(&Frame::default()).is_none());
        // Unsinnige Punkte
        let g = Frame { contour_pts: vec![f32::NAN, 1.0, f32::INFINITY], ..Default::default() };
        assert!(contour_rows(&g).is_none());
        // Bild mit durchsichtigem Rand: deckend nur in der Mitte
        let mut pm = tiny_skia::Pixmap::new(20, 20).unwrap();
        pm.fill_rect(tiny_skia::Rect::from_xywh(5.0, 5.0, 10.0, 10.0).unwrap(), &tiny_skia::Paint::default(), tiny_skia::Transform::identity(), None);
        let pts = contour_from_alpha(&pm, [0.0; 4], false, false);
        assert!(pts.len() >= 6);
        let xs: Vec<f32> = pts.iter().step_by(2).copied().collect();
        assert!(xs.iter().all(|x| *x >= 0.24 && *x <= 0.76), "{xs:?}");
        assert!(contour_from_alpha(&tiny_skia::Pixmap::new(4, 4).unwrap(), [0.0; 4], true, true).is_empty());
        assert_eq!(merge_spans(vec![(0.0, 1.0), (0.5, 2.0), (3.0, 4.0)]), vec![(0.0, 2.0), (3.0, 4.0)]);
    }

    #[test]
    fn rahmenvorlage_mit_flaeche_transparenz_und_groesse() {
        use crate::ownwrite::fill::{Fill, FillKind};
        use crate::ownwrite::style::{SizeMode, FS_FILL, FS_SIZE, FS_TRANS};
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Text")]));
        let id = insert_textbox(&mut d, Pos::body(0, 0), 100.0, 50.0);
        let (tw, th) = text_area(&d);
        // Vorlage: Verlauf, 40 % Transparenz, Breite 50 % des Textbereichs, Höhe automatisch
        let fill = Fill { kind: FillKind::Gradient, color: 0xFF112233, color2: 0xFF445566, ..Default::default() };
        {
            let st = d.styles.frame.iter_mut().find(|s| s.name == "Rahmen").unwrap();
            st.fill = fill.clone();
            st.transparency = 40;
            st.w_mode = SizeMode::Rel;
            st.w = 50.0;
            st.h_mode = SizeMode::Auto;
        }
        assert!(link_style(&mut d, id, "Rahmen"));
        let f = &d.frames[&id];
        assert_eq!(f.fill, fill);
        assert_eq!(f.opacity, 153);
        assert!((f.w - tw * 0.5).abs() < 0.01 && f.auto_h, "{} {}", f.w, tw);
        assert_eq!(f.h, 50.0, "Höhe bleibt, nur automatisch");
        // neuer Textrahmen übernimmt die Vorgaben
        let n = insert_textbox(&mut d, Pos::body(0, 0), 0.0, 0.0);
        let g = &d.frames[&n];
        assert_eq!((g.fill.clone(), g.opacity, g.auto_h), (fill.clone(), 153, true));
        assert!((g.w - tw * 0.5).abs() < 0.01);
        // absolute Höhe; Änderung der Vorlage folgt dem verknüpften Rahmen
        let snap = style_snapshot(&d);
        {
            let st = d.styles.frame.iter_mut().find(|s| s.name == "Rahmen").unwrap();
            st.h_mode = SizeMode::Abs;
            st.h = 80.0;
            st.transparency = 0;
        }
        assert!(propagate_styles(&mut d, &snap) >= 1);
        let f = &d.frames[&id];
        assert_eq!((f.h, f.opacity), (80.0, 255));
        assert!(th > 36.0 - 1.0);
        // Kindvorlage erbt, solange sie die Werte nicht selbst setzt
        crate::ownwrite::styleops::new_style(&mut d, crate::ownwrite::styleops::StyleKind::Frame, "Kind", "Rahmen").unwrap();
        {
            let k = d.styles.frame.iter_mut().find(|s| s.name == "Kind").unwrap();
            k.own = FS_FILL;
            k.fill = Fill::default();
        }
        let r = d.styles.frame_style_resolved("Kind").unwrap();
        assert!(r.fill.is_none() && r.h == 80.0 && r.transparency == 0);
        d.styles.frame.iter_mut().find(|s| s.name == "Kind").unwrap().own = FS_TRANS | FS_SIZE;
        assert_eq!(d.styles.frame_style_resolved("Kind").unwrap().fill, fill);
    }

    #[test]
    fn verknuepfte_rahmenvorlagen_erben_und_folgen() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Text")]));
        let id = insert_textbox(&mut d, Pos::body(0, 0), 100.0, 50.0);
        // Kindvorlage auf Basis von „Rahmen“: erbt alles
        crate::ownwrite::styleops::new_style(&mut d, crate::ownwrite::styleops::StyleKind::Frame, "Kind", "Rahmen").unwrap();
        let eltern = d.styles.frame_style_resolved("Rahmen").unwrap();
        let kind = d.styles.frame_style_resolved("Kind").unwrap();
        assert_eq!((kind.bg, kind.wrap, kind.parent.as_str()), (eltern.bg, eltern.wrap, "Rahmen"));
        assert!(link_style(&mut d, id, "Kind"));
        assert_eq!(d.frames[&id].style, "Kind");
        // Elternvorlage ändern: Rahmen folgt über die Kette
        let snap = style_snapshot(&d);
        d.styles.frame.iter_mut().find(|s| s.name == "Rahmen").unwrap().bg = 0xFFFFEEAA;
        assert_eq!(propagate_styles(&mut d, &snap), 1);
        assert_eq!(d.frames[&id].bg, 0xFFFFEEAA);
        // Kindvorlage setzt die Füllung selbst: Elternänderung wirkt nicht mehr durch
        let snap = style_snapshot(&d);
        {
            let k = d.styles.frame.iter_mut().find(|s| s.name == "Kind").unwrap();
            k.own = FS_BG;
            k.bg = 0xFF112233;
        }
        propagate_styles(&mut d, &snap);
        assert_eq!(d.frames[&id].bg, 0xFF112233);
        // bewusst abweichender Wert bleibt
        d.frames.get_mut(&id).unwrap().bg = 0xFF000001;
        let snap = style_snapshot(&d);
        d.styles.frame.iter_mut().find(|s| s.name == "Kind").unwrap().bg = 0xFF445566;
        propagate_styles(&mut d, &snap);
        assert_eq!(d.frames[&id].bg, 0xFF000001);
        // Verknüpfung lösen / unbekannte Vorlage
        assert!(!link_style(&mut d, id, "Gibt es nicht"));
        assert!(link_style(&mut d, id, ""));
        assert!(d.frames[&id].style.is_empty());
    }
}
