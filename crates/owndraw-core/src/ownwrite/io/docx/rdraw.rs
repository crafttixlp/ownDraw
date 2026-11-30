//! Word lesen: Zeichnungen (`w:drawing`: Bild, Form, Textfeld, Gruppe, Diagramm), VML (`w:pict`), Formeln (OMML).

use super::read::{an, ch, ra, wa, N, PB, R};
use super::util::*;
use crate::ownwrite::fonts::Family;
use crate::ownwrite::model::*;
use crate::ownwrite::props::*;
use std::collections::HashMap;

/// Lage und Größe eines Elements (`a:xfrm`) in EMU.
#[derive(Clone, Copy, Default)]
struct Xf {
    off: (f64, f64),
    ext: (f64, f64),
    choff: (f64, f64),
    chext: (f64, f64),
    rot: f32,
    flip_h: bool,
    flip_v: bool,
}

fn xf_of(n: Option<N>) -> Option<Xf> {
    let x = n.and_then(|n| ch(n, "xfrm"))?;
    let pair = |name: &str, a: &str, b: &str| ch(x, name).map(|e| (an(e, a).unwrap_or(0.0), an(e, b).unwrap_or(0.0))).unwrap_or((0.0, 0.0));
    Some(Xf {
        off: pair("off", "x", "y"),
        ext: pair("ext", "cx", "cy"),
        choff: pair("chOff", "x", "y"),
        chext: pair("chExt", "cx", "cy"),
        rot: (an(x, "rot").unwrap_or(0.0) / 60000.0) as f32,
        flip_h: truthy(wa(x, "flipH")) && wa(x, "flipH").is_some(),
        flip_v: truthy(wa(x, "flipV")) && wa(x, "flipV").is_some(),
    })
}

fn shape_of(prst: &str) -> ShapeKind {
    match prst {
        "roundRect" | "snipRoundRect" => ShapeKind::Round,
        "ellipse" | "oval" => ShapeKind::Ellipse,
        "triangle" => ShapeKind::Triangle,
        "diamond" => ShapeKind::Diamond,
        "rightArrow" => ShapeKind::Arrow,
        "star5" | "star10" => ShapeKind::Star,
        "line" | "straightConnector1" | "bentConnector2" | "bentConnector3" => ShapeKind::Line,
        "wedgeRectCallout" => ShapeKind::Callout,
        "pentagon" => ShapeKind::Pentagon,
        "hexagon" => ShapeKind::Hexagon,
        "heart" => ShapeKind::Heart,
        "cloud" => ShapeKind::Cloud,
        "leftArrow" => ShapeKind::ArrowLeft,
        "upArrow" => ShapeKind::ArrowUp,
        "downArrow" => ShapeKind::ArrowDown,
        "leftRightArrow" => ShapeKind::DoubleArrow,
        "mathPlus" | "plus" | "cross" => ShapeKind::Plus,
        "bracketPair" | "leftBracket" | "rightBracket" => ShapeKind::Bracket,
        "bracePair" | "leftBrace" | "rightBrace" => ShapeKind::Brace,
        _ => crate::ownwrite::shapes::StdShape::by_ooxml(prst).map(ShapeKind::Std).unwrap_or(ShapeKind::Rect),
    }
}

/// CSS-artige Angabe (`style="width:10pt;height:5pt"`) in eine Tabelle.
fn css(s: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for part in s.split(';') {
        if let Some((k, v)) = part.split_once(':') {
            m.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    m
}

/// Länge mit Einheit → pt.
fn css_len(s: &str) -> Option<f32> {
    let s = s.trim();
    let end = s.find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == '+')).unwrap_or(s.len());
    let v: f32 = s[..end].parse().ok()?;
    let k = match s[end..].trim() {
        "in" => 72.0,
        "cm" => 28.3465,
        "mm" => 2.83465,
        "px" => 0.75,
        "pc" => 12.0,
        _ => 1.0,
    };
    Some(v * k).filter(|v| v.is_finite())
}

fn rel_h(s: &str) -> RelTo {
    match s {
        "margin" | "insideMargin" | "outsideMargin" | "leftMargin" | "rightMargin" => RelTo::PageText,
        "page" => RelTo::Page,
        "character" | "char" => RelTo::Char,
        _ => RelTo::Para,
    }
}

fn rel_v(s: &str) -> RelTo {
    match s {
        "margin" | "insideMargin" | "outsideMargin" | "topMargin" | "bottomMargin" => RelTo::PageText,
        "page" => RelTo::Page,
        "line" | "char" | "character" => RelTo::Char,
        _ => RelTo::Para,
    }
}

impl<'a> R<'a> {
    /// Farbe aus `a:solidFill`/`a:schemeClr`/`a:srgbClr` (Kind von `n`); `None` = nicht angegeben.
    fn dml_color(&self, n: N) -> Option<u32> {
        let c = n.children().find(|c| c.is_element() && matches!(c.tag_name().name(), "srgbClr" | "schemeClr" | "sysClr" | "prstClr"))?;
        let base = match c.tag_name().name() {
            "srgbClr" => Some(color_from_hex(wa(c, "val")?)),
            "sysClr" => Some(color_from_hex(wa(c, "lastClr").unwrap_or("000000"))),
            "prstClr" => Some(named_color(wa(c, "val")?)),
            _ => self.theme_color(wa(c, "val")?),
        }?;
        let mut base = if base == 0 { 0xFF000000 } else { base };
        // Aufhellen/Abdunkeln grob nachbilden
        let lum_mod = c.children().find(|x| x.is_element() && x.tag_name().name() == "lumMod").and_then(|x| an(x, "val")).unwrap_or(100000.0) / 100000.0;
        let lum_off = c.children().find(|x| x.is_element() && x.tag_name().name() == "lumOff").and_then(|x| an(x, "val")).unwrap_or(0.0) / 100000.0;
        if (lum_mod - 1.0).abs() > 1e-6 || lum_off.abs() > 1e-6 {
            let f = |v: u32| -> u32 {
                let x = v as f64 / 255.0 * lum_mod + lum_off;
                (x.clamp(0.0, 1.0) * 255.0).round() as u32
            };
            base = 0xFF000000 | (f((base >> 16) & 0xFF) << 16) | (f((base >> 8) & 0xFF) << 8) | f(base & 0xFF);
        }
        Some(base)
    }

    /// Füllung eines `spPr`: `Some(0)` = keine, `Some(farbe)`, `None` = nicht angegeben.
    fn fill_of(&self, sp: Option<N>) -> Option<u32> {
        let sp = sp?;
        if ch(sp, "noFill").is_some() {
            return Some(0);
        }
        if let Some(sf) = ch(sp, "solidFill") {
            return self.dml_color(sf).or(Some(0xFF000000));
        }
        if let Some(g) = ch(sp, "gradFill") {
            return g.descendants().find(|d| d.is_element() && d.tag_name().name() == "gs").and_then(|gs| self.dml_color(gs));
        }
        None
    }

    /// Verlauf oder Muster eines `spPr` als Fläche (einfarbige Füllungen bleiben beim Farbfeld).
    fn fill_ext(&self, sp: Option<N>) -> Option<crate::ownwrite::fill::Fill> {
        use crate::ownwrite::fill::{Fill, FillKind, GradKind, HatchKind};
        let sp = sp?;
        if let Some(g) = ch(sp, "gradFill") {
            let stops: Vec<u32> = g.descendants().filter(|d| d.is_element() && d.tag_name().name() == "gs").filter_map(|gs| self.dml_color(gs)).collect();
            let (c0, c1) = (*stops.first()?, *stops.last()?);
            let mut f = Fill { kind: FillKind::Gradient, color: c0, color2: c1, ..Fill::default() };
            if let Some(p) = ch(g, "path") {
                f.grad = if wa(p, "path") == Some("rect") { GradKind::Square } else { GradKind::Radial };
                // DrawingML läuft von der Mitte nach außen
                std::mem::swap(&mut f.color, &mut f.color2);
                if let Some(r) = ch(p, "fillToRect") {
                    f.cx = (an(r, "l").unwrap_or(50000.0) / 1000.0) as f32;
                    f.cy = (an(r, "t").unwrap_or(50000.0) / 1000.0) as f32;
                }
            } else {
                if let Some(l) = ch(g, "lin") {
                    f.angle = ((an(l, "ang").unwrap_or(5400000.0) / 60000.0) as f32 - 90.0).rem_euclid(360.0);
                }
                if stops.len() == 3 && stops[0] == stops[2] && stops[0] != stops[1] {
                    f.grad = GradKind::Axial;
                    f.color = stops[0];
                    f.color2 = stops[1];
                }
            }
            return Some(f);
        }
        if let Some(p) = ch(sp, "pattFill") {
            let fg = ch(p, "fgClr").and_then(|c| self.dml_color(c)).unwrap_or(0xFF000000);
            let bg = ch(p, "bgClr").and_then(|c| self.dml_color(c)).unwrap_or(0xFFFFFFFF);
            let prst = wa(p, "prst").unwrap_or("pct50");
            let hatch = |kind: HatchKind, angle: f32| Fill { kind: FillKind::Hatch, color: fg, color2: bg, hatch: kind, angle, hatch_gap: 3.0, ..Fill::default() };
            return Some(match prst {
                "horz" | "ltHorz" | "dkHorz" | "narHorz" | "dashHorz" => hatch(HatchKind::Single, 0.0),
                "vert" | "ltVert" | "dkVert" | "narVert" | "dashVert" => hatch(HatchKind::Single, 90.0),
                "upDiag" | "ltUpDiag" | "dkUpDiag" | "wdUpDiag" | "dashUpDiag" => hatch(HatchKind::Single, 45.0),
                "dnDiag" | "ltDnDiag" | "dkDnDiag" | "wdDnDiag" | "dashDnDiag" => hatch(HatchKind::Single, 135.0),
                "cross" | "smGrid" | "lgGrid" | "dotGrid" => hatch(HatchKind::Double, 0.0),
                "diagCross" | "smCheck" | "lgCheck" | "openDmnd" | "solidDmnd" => hatch(HatchKind::Double, 45.0),
                other => {
                    let n: u32 = other.strip_prefix("pct").and_then(|n| n.parse().ok()).unwrap_or(50);
                    let idx = if n <= 7 { 0 } else if n <= 15 { 1 } else if n <= 37 { 2 } else { 3 };
                    Fill { kind: FillKind::Pattern, color: fg, color2: bg, pattern: crate::ownwrite::fill::PATTERNS[idx].1, ..Fill::default() }
                }
            });
        }
        None
    }

    /// Linie eines `spPr`: `Some((Breite pt, Farbe))`, Breite 0 = keine; `None` = nicht angegeben.
    fn ln_of(&self, sp: Option<N>) -> Option<(f32, u32)> {
        let ln = ch(sp?, "ln")?;
        if ch(ln, "noFill").is_some() {
            return Some((0.0, 0));
        }
        let w = pt_of_emu(an(ln, "w").unwrap_or(9525.0)).clamp(0.25, 36.0);
        let color = ch(ln, "solidFill").and_then(|s| self.dml_color(s)).unwrap_or(0xFF000000);
        Some((w, color))
    }

    fn text_story(&mut self, content: N, depth: usize) -> u32 {
        let blocks = self.blocks(content, depth + 1);
        let mut st = Story { blocks };
        if st.blocks.is_empty() {
            st = Story::with_style("Standard");
        }
        st.fix();
        let id = self.doc.id();
        self.doc.stories.insert(id, st);
        id
    }

    /// `w:drawing` → ein oder mehrere Rahmen im Text.
    pub(super) fn drawing(&mut self, pb: &mut PB, node: N, attr: &Attr, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        let Some(host) = node.children().find(|c| c.is_element() && matches!(c.tag_name().name(), "inline" | "anchor")) else { return };
        let inline = host.tag_name().name() == "inline";
        let mut base = Frame::default();
        if let Some(e) = ch(host, "extent") {
            base.w = pt_of_emu(an(e, "cx").unwrap_or(0.0)).max(1.0);
            base.h = pt_of_emu(an(e, "cy").unwrap_or(0.0)).max(1.0);
        }
        if let Some(d) = ch(host, "docPr") {
            base.name = wa(d, "name").unwrap_or("").to_string();
            base.alt = wa(d, "descr").unwrap_or("").to_string();
            base.title = wa(d, "title").unwrap_or("").to_string();
            if truthy(wa(d, "hidden")) && wa(d, "hidden").is_some() {
                return;
            }
        }
        if inline {
            base.anchor = Anchor::AsChar;
        } else {
            base.anchor = Anchor::Para;
            base.margin = [pt_of_emu(an(host, "distL").unwrap_or(0.0)), pt_of_emu(an(host, "distR").unwrap_or(0.0)), pt_of_emu(an(host, "distT").unwrap_or(0.0)), pt_of_emu(an(host, "distB").unwrap_or(0.0))];
            if let Some(h) = ch(host, "positionH") {
                base.hrel = rel_h(wa(h, "relativeFrom").unwrap_or("column"));
                if let Some(a) = ch(h, "align") {
                    base.halign = match a.text().unwrap_or("").trim() {
                        "center" => HAlign::Center,
                        "right" | "outside" => HAlign::Right,
                        _ => HAlign::Left,
                    };
                } else if let Some(o) = ch(h, "posOffset") {
                    base.halign = HAlign::From;
                    base.x = pt_of_emu(o.text().unwrap_or("0").trim().parse::<f64>().unwrap_or(0.0));
                }
            }
            if let Some(v) = ch(host, "positionV") {
                base.vrel = rel_v(wa(v, "relativeFrom").unwrap_or("paragraph"));
                if let Some(a) = ch(v, "align") {
                    base.valign = match a.text().unwrap_or("").trim() {
                        "center" => VAlignF::Center,
                        "bottom" | "outside" => VAlignF::Bottom,
                        _ => VAlignF::Top,
                    };
                } else if let Some(o) = ch(v, "posOffset") {
                    base.valign = VAlignF::From;
                    base.y = pt_of_emu(o.text().unwrap_or("0").trim().parse::<f64>().unwrap_or(0.0));
                }
            }
            for c in host.children().filter(|c| c.is_element()) {
                match c.tag_name().name() {
                    "wrapSquare" | "wrapTight" | "wrapThrough" => {
                        base.wrap = match wa(c, "wrapText") {
                            Some("left") => Wrap::Before,
                            Some("right") => Wrap::After,
                            Some("largest") => Wrap::Optimal,
                            _ => Wrap::Parallel,
                        };
                    }
                    "wrapTopAndBottom" => base.wrap = Wrap::None,
                    "wrapNone" => base.wrap = Wrap::Through,
                    _ => {}
                }
            }
            base.behind = base.wrap == Wrap::Through && wa(host, "behindDoc").is_some_and(|v| truthy(Some(v)) && v != "0");
            if let Some(rh) = an(host, "relativeHeight") {
                base.z = (rh - 251_658_240.0).clamp(-1_000_000.0, 1_000_000.0) as i32;
            }
        }
        let Some(gd) = ch(host, "graphic").and_then(|g| ch(g, "graphicData")) else { return };
        let mut frames: Vec<Frame> = Vec::new();
        for c in gd.children().filter(|c| c.is_element()) {
            match c.tag_name().name() {
                "pic" => frames.extend(self.pic_frame(c, &base)),
                "wsp" => frames.push(self.wsp_frame(c, &base, depth)),
                "wgp" => {
                    let origin = (if base.halign == HAlign::From { base.x } else { 0.0 }, if base.valign == VAlignF::From { base.y } else { 0.0 });
                    let chext = xf_of(ch(c, "grpSpPr")).map(|x| x.chext).unwrap_or((0.0, 0.0));
                    let scale = (if chext.0 > 0.0 { base.w as f64 / chext.0 } else { 0.0 }, if chext.1 > 0.0 { base.h as f64 / chext.1 } else { 0.0 });
                    self.group_frames(c, &base, depth, origin, scale, &mut frames, 0);
                }
                "chart" => frames.extend(self.chart_frame(c, &base)),
                _ => {}
            }
        }
        for mut fr in frames {
            self.restore_own(&mut fr);
            let id = self.doc.id();
            self.doc.frames.insert(id, fr);
            self.push_inline(pb, Inline::Frame(id), attr);
        }
    }

    /// Eigene Objekte (Medien, Tabellendokumente) aus der Begleitdatei wiederherstellen (Bildname `OWOBJ…`).
    fn restore_own(&mut self, fr: &mut Frame) {
        if !fr.name.starts_with("OWOBJ") {
            return;
        }
        if self.ow_objs.is_none() {
            let mut m = HashMap::new();
            if let Some(t) = self.read_xml("customXml/ownwrite-objekte.json") {
                if let Ok(serde_json::Value::Array(a)) = serde_json::from_str::<serde_json::Value>(&t) {
                    for e in a.into_iter().take(10_000) {
                        let id = e.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let name = e.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        if let Some(k) = e.get("kind").and_then(|k| serde_json::from_value::<FrameKind>(k.clone()).ok()) {
                            m.insert(id, (name, k));
                        }
                    }
                }
            }
            self.ow_objs = Some(m);
        }
        let Some((name, mut kind)) = self.ow_objs.as_ref().and_then(|m| m.get(&fr.name).cloned()) else { return };
        if let FrameKind::Media { file, .. } = &mut kind {
            if file.starts_with("customXml/") {
                let path = file.clone();
                match self.read_bytes(&path) {
                    Some(b) => {
                        let key = format!("img/media{}.{}", self.imgs.len() + 1, crate::ownwrite::media::ext_of_name(&path));
                        self.imgs.insert(key.clone(), b);
                        *file = key;
                    }
                    None => file.clear(),
                }
            }
        }
        fr.kind = kind;
        fr.name = name;
    }

    #[allow(clippy::too_many_arguments)]
    fn group_frames(&mut self, g: N, base: &Frame, depth: usize, origin: (f32, f32), scale: (f64, f64), out: &mut Vec<Frame>, level: usize) {
        if level > 8 {
            return;
        }
        let gx = xf_of(ch(g, "grpSpPr")).unwrap_or_default();
        for c in g.children().filter(|c| c.is_element()) {
            let name = c.tag_name().name();
            let xf = match name {
                "wsp" | "pic" => xf_of(ch(c, "spPr")),
                "wgp" => xf_of(ch(c, "grpSpPr")),
                _ => continue,
            };
            let xf = xf.unwrap_or_default();
            let px = origin.0 + ((xf.off.0 - gx.choff.0) * scale.0) as f32;
            let py = origin.1 + ((xf.off.1 - gx.choff.1) * scale.1) as f32;
            let w = ((xf.ext.0 * scale.0) as f32).max(1.0);
            let h = ((xf.ext.1 * scale.1) as f32).max(1.0);
            let mut b = base.clone();
            b.w = w;
            b.h = h;
            b.anchor = Anchor::Para;
            b.halign = HAlign::From;
            b.valign = VAlignF::From;
            b.x = px;
            b.y = py;
            if base.wrap == Wrap::None && base.anchor == Anchor::AsChar {
                b.wrap = Wrap::Through;
            }
            match name {
                "wsp" => out.push(self.wsp_frame(c, &b, depth)),
                "pic" => out.extend(self.pic_frame(c, &b)),
                _ => {
                    let cx = xf_of(ch(c, "grpSpPr")).unwrap_or_default();
                    let sc = (if cx.chext.0 > 0.0 { w as f64 / cx.chext.0 } else { 0.0 }, if cx.chext.1 > 0.0 { h as f64 / cx.chext.1 } else { 0.0 });
                    self.group_frames(c, &b, depth, (px, py), sc, out, level + 1);
                }
            }
        }
    }

    fn apply_xf(fr: &mut Frame, xf: Option<Xf>) {
        if let Some(x) = xf {
            fr.rot = ((x.rot % 360.0) + 360.0) % 360.0;
            if let FrameKind::Image(im) = &mut fr.kind {
                im.flip_h = x.flip_h;
                im.flip_v = x.flip_v;
            }
        }
    }

    fn set_borders(fr: &mut Frame, ln: Option<(f32, u32)>) {
        if let Some((w, c)) = ln {
            if w > 0.0 && (c >> 24) != 0 {
                let b = Border::solid(w, c);
                fr.borders.l = b;
                fr.borders.r = b;
                fr.borders.t = b;
                fr.borders.b = b;
            }
        }
    }

    fn pic_frame(&mut self, p: N, base: &Frame) -> Option<Frame> {
        let blip = p.descendants().find(|d| d.is_element() && d.tag_name().name() == "blip")?;
        let rid = ra(blip, "embed").or_else(|| ra(blip, "link"))?;
        let (file, nw, nh) = self.image_of(rid)?;
        let mut crop = [0.0f32; 4];
        if let Some(s) = p.descendants().find(|d| d.is_element() && d.tag_name().name() == "srcRect") {
            for (i, k) in ["l", "t", "r", "b"].iter().enumerate() {
                crop[i] = (an(s, k).unwrap_or(0.0) / 100000.0).clamp(0.0, 0.95) as f32;
            }
            if crop[0] + crop[2] > 0.98 {
                crop[0] = 0.0;
                crop[2] = 0.0;
            }
            if crop[1] + crop[3] > 0.98 {
                crop[1] = 0.0;
                crop[3] = 0.0;
            }
        }
        let mut fr = base.clone();
        fr.kind = FrameKind::Image(Image { file, crop, nat_w: nw, nat_h: nh, flip_h: false, flip_v: false, ..Default::default() });
        let sp = ch(p, "spPr");
        Self::apply_xf(&mut fr, xf_of(sp));
        Self::set_borders(&mut fr, self.ln_of(sp));
        if let Some(d) = p.descendants().find(|d| d.is_element() && d.tag_name().name() == "cNvPr") {
            if fr.alt.is_empty() {
                fr.alt = wa(d, "descr").unwrap_or("").to_string();
            }
        }
        Some(fr)
    }

    /// Löst die vorläufigen Marken verketteter Textfelder (`LINK_MARK` in `Frame::next`) zu echten Verkettungen auf.
    pub(super) fn resolve_linked_txbx(&mut self) {
        let mut groups: std::collections::BTreeMap<u32, Vec<(u32, u32)>> = std::collections::BTreeMap::new();
        for (id, f) in self.doc.frames.iter_mut() {
            if f.next & LINK_MARK != 0 {
                let v = f.next & !LINK_MARK;
                groups.entry(v >> 8).or_default().push((v & 0xFF, *id));
                f.next = 0;
            }
        }
        for (_, mut v) in groups {
            v.sort();
            for w in v.windows(2) {
                if crate::ownwrite::frames::can_chain(&self.doc, w[0].1, w[1].1).is_ok() {
                    if let Some(f) = self.doc.frames.get_mut(&w[0].1) {
                        f.next = w[1].1;
                    }
                }
            }
        }
    }

    /// WordArt: Textfeld mit Textverformung → Schriftgrafik.
    fn fontwork_frame(&mut self, t: N, base: &Frame, sp: Option<N>, curve: f32) -> Option<Frame> {
        let lines: Vec<String> = t.descendants().filter(|p| p.is_element() && p.tag_name().name() == "p").map(|p| p.descendants().filter(|x| x.is_element() && x.tag_name().name() == "t").filter_map(|x| x.text()).collect::<String>()).collect();
        let text = lines.join("\n").trim_matches('\n').to_string();
        if text.trim().is_empty() {
            return None;
        }
        let font_raw = t.descendants().find(|x| x.is_element() && x.tag_name().name() == "rFonts").and_then(|f| wa(f, "ascii")).unwrap_or("").to_string();
        let font = match Family::ALL.iter().find(|f| f.export_name().eq_ignore_ascii_case(font_raw.trim())) {
            Some(f) => f.name().to_string(),
            None if font_raw.trim().is_empty() => "OwnDraw Sans".to_string(),
            None => font_raw.trim().to_string(),
        };
        let clr = |tag: &str| -> u32 { t.descendants().find(|x| x.is_element() && x.tag_name().name() == tag).and_then(|n| n.descendants().find(|y| y.is_element() && y.tag_name().name() == "srgbClr")).and_then(|y| wa(y, "val")).map(color_from_hex).unwrap_or(0) };
        let mut fill = clr("textFill");
        if fill == 0 {
            fill = t.descendants().find(|x| x.is_element() && x.tag_name().name() == "color").and_then(|c| wa(c, "val")).filter(|v| *v != "auto").map(color_from_hex).unwrap_or(0);
        }
        let stroke = clr("textOutline");
        let mut fr = base.clone();
        Self::apply_xf(&mut fr, xf_of(sp));
        fr.kind = FrameKind::Fontwork { text, font, fill, stroke, curve };
        Some(fr)
    }

    fn wsp_frame(&mut self, c: N, base: &Frame, depth: usize) -> Frame {
        let sp = ch(c, "spPr");
        if let Some(wp) = ch(c, "bodyPr").and_then(|b| ch(b, "prstTxWarp")) {
            let adj = wp.descendants().find(|g| g.is_element() && g.tag_name().name() == "gd" && wa(*g, "name") == Some("adj")).and_then(|g| wa(g, "fmla")).and_then(|f| f.trim().strip_prefix("val")).and_then(|v| v.trim().parse::<f64>().ok());
            if let (Some(curve), Some(t)) = (super::wnative::curve_of(wa(wp, "prst").unwrap_or(""), adj), ch(c, "txbx").and_then(|t| ch(t, "txbxContent"))) {
                if let Some(fr) = self.fontwork_frame(t, base, sp, curve) {
                    return fr;
                }
            }
        }
        let prst = sp.and_then(|s| ch(s, "prstGeom")).and_then(|g| wa(g, "prst")).unwrap_or("rect");
        let shape = shape_of(prst);
        let txbox = ch(c, "cNvSpPr").is_some_and(|n| wa(n, "txBox").is_some_and(|v| truthy(Some(v)) && v != "0"));
        let story = match ch(c, "txbx").and_then(|t| ch(t, "txbxContent")) {
            Some(t) => self.text_story(t, depth),
            None => 0,
        };
        // verkettete Textfelder: Kopf `wps:txbx id`, Folgefelder `wps:linkedTxbx id seq` (vorläufige Marke in `next`)
        let link = match (ch(c, "txbx"), ch(c, "linkedTxbx")) {
            (Some(t), _) => an(t, "id").map(|i| (i, 0.0)),
            (None, Some(l)) => an(l, "id").map(|i| (i, an(l, "seq").unwrap_or(1.0))),
            _ => None,
        };
        let linked = ch(c, "linkedTxbx").is_some();
        let mut fill = self.fill_of(sp);
        let mut ln = self.ln_of(sp);
        if let Some(st) = ch(c, "style") {
            if fill.is_none() {
                fill = ch(st, "fillRef").filter(|f| an(*f, "idx").unwrap_or(0.0) > 0.0).map(|f| self.dml_color(f).unwrap_or(0xFF4472C4));
            }
            if ln.is_none() {
                ln = ch(st, "lnRef").filter(|f| an(*f, "idx").unwrap_or(0.0) > 0.0).map(|f| (1.0, self.dml_color(f).unwrap_or(0xFF2F528F)));
            }
        }
        let mut fr = base.clone();
        Self::apply_xf(&mut fr, xf_of(sp));
        let mut cols = Columns::default();
        if let Some(b) = ch(c, "bodyPr") {
            let ins = |k: &str, d: f32| an(b, k).map(|v| pt_of_emu(v)).unwrap_or(d);
            fr.borders.pad = [ins("lIns", 7.2), ins("rIns", 7.2), ins("tIns", 3.6), ins("bIns", 3.6)];
            if let Some(n) = an(b, "numCol") {
                cols.n = (n as u8).clamp(1, 8);
                if let Some(g) = an(b, "spcCol") {
                    cols.gap = pt_of_emu(g);
                }
            }
            fr.auto_h = ch(b, "spAutoFit").is_some();
        }
        let fill_c = fill.unwrap_or(0);
        if let Some(fx) = self.fill_ext(sp) {
            fr.fill = fx;
        }
        let (sw, stroke) = ln.unwrap_or((0.0, 0));
        if txbox || linked || (shape == ShapeKind::Rect && story != 0 && ch(c, "style").is_none()) {
            let story = if story == 0 && !linked { self.text_story(c, depth) } else if story == 0 { self.doc.new_story("Rahmeninhalt") } else { story };
            if let Some((i, q)) = link.filter(|(i, q)| *i >= 0.0 && *i < 8_000_000.0 && *q >= 0.0 && *q < 255.0) {
                fr.next = LINK_MARK | ((i as u32) << 8) | q as u32;
            }
            fr.kind = FrameKind::Text { story, cols };
            fr.bg = fill_c;
            Self::set_borders(&mut fr, ln);
        } else {
            fr.kind = FrameKind::Shape { shape, fill: fill_c, stroke, sw: if (stroke >> 24) == 0 { 0.0 } else { sw }, story };
        }
        fr
    }

    /// Diagramm aus dem zwischengespeicherten Zahlenbestand von `c:chart`.
    fn chart_frame(&mut self, c: N, base: &Frame) -> Option<Frame> {
        let rid = ra(c, "id")?;
        let path = self.resolve(&self.rels.get(rid)?.target.clone());
        let bytes = self.read_bytes(&path)?;
        let xml = String::from_utf8_lossy(&bytes).into_owned();
        let d = roxmltree::Document::parse_with_options(&xml, roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: 2_000_000 }).ok()?;
        let plot = d.descendants().find(|n| n.is_element() && n.tag_name().name() == "plotArea")?;
        let kind_node = plot.children().find(|n| n.is_element() && n.tag_name().name().ends_with("Chart"))?;
        let kind = match kind_node.tag_name().name() {
            "barChart" | "bar3DChart" => {
                if ch(kind_node, "barDir").and_then(|b| wa(b, "val")) == Some("bar") {
                    ChartKind::HBar
                } else {
                    ChartKind::Bar
                }
            }
            "lineChart" | "line3DChart" => ChartKind::Line,
            "stockChart" => ChartKind::Stock,
            "areaChart" | "area3DChart" => ChartKind::Area,
            "pieChart" | "pie3DChart" | "ofPieChart" => ChartKind::Pie,
            "doughnutChart" => ChartKind::Donut,
            "radarChart" => ChartKind::Radar,
            "scatterChart" => ChartKind::Scatter,
            "bubbleChart" => ChartKind::Bubble,
            _ => ChartKind::Bar,
        };
        // Säulen mit Linie (Kombidiagramm)
        let line_node = plot.children().find(|n| n.is_element() && n.tag_name().name() == "lineChart").filter(|_| kind == ChartKind::Bar);
        let kind = if line_node.is_some() { ChartKind::BarLine } else { kind };
        let ser_nodes: Vec<N> = std::iter::once(kind_node).chain(line_node).flat_map(|k| k.children().filter(|n| n.is_element() && n.tag_name().name() == "ser").collect::<Vec<_>>()).collect();
        let vals = |n: N| -> Vec<String> { n.descendants().filter(|x| x.is_element() && x.tag_name().name() == "pt").map(|pt| ch(pt, "v").and_then(|v| v.text()).unwrap_or("").to_string()).collect() };
        let mut names: Vec<String> = Vec::new();
        let mut cats: Vec<String> = Vec::new();
        let mut cols: Vec<Vec<String>> = Vec::new();
        for ser in ser_nodes.iter().copied() {
            names.push(ch(ser, "tx").map(|t| vals(t).into_iter().next().unwrap_or_default()).unwrap_or_default());
            if cats.is_empty() {
                if let Some(cn) = ch(ser, "cat").or_else(|| ch(ser, "xVal")) {
                    cats = vals(cn);
                }
            }
            cols.push(ch(ser, "val").or_else(|| ch(ser, "yVal")).map(vals).unwrap_or_default());
            // Blasen: Größe als zusätzliche Spalte
            if kind == ChartKind::Bubble {
                names.push(String::new());
                cols.push(ch(ser, "bubbleSize").map(vals).unwrap_or_default());
            }
        }
        if cols.is_empty() {
            return None;
        }
        let n = cols.iter().map(Vec::len).max().unwrap_or(0).max(cats.len());
        let mut data = vec![std::iter::once(String::new()).chain(names).collect::<Vec<_>>()];
        for i in 0..n.min(500) {
            let mut row = vec![cats.get(i).cloned().unwrap_or_else(|| (i + 1).to_string())];
            for c in &cols {
                row.push(c.get(i).cloned().unwrap_or_default());
            }
            data.push(row);
        }
        let title = d.descendants().find(|n| n.is_element() && n.tag_name().name() == "title").map(|t| t.descendants().filter(|x| x.is_element() && x.tag_name().name() == "t").filter_map(|x| x.text()).collect::<String>()).unwrap_or_default();
        let legend = d.descendants().any(|n| n.is_element() && n.tag_name().name() == "legend");
        let mut fr = base.clone();
        fr.kind = FrameKind::Chart { kind, title, data, legend };
        // Optionen: Stapelung, Achsentitel, Gitternetz, Legendenlage, Skalierung, Reihenfarben
        let opts = &mut fr.chart;
        opts.stack = match ch(kind_node, "grouping").and_then(|g| wa(g, "val")) {
            Some("stacked") => crate::ownwrite::Stack::Stacked,
            Some("percentStacked") => crate::ownwrite::Stack::Percent,
            _ => crate::ownwrite::Stack::None,
        };
        let axis_title = |axis: &str| -> String { plot.children().filter(|n| n.is_element() && n.tag_name().name() == axis).find_map(|a| ch(a, "title")).map(|t| t.descendants().filter(|x| x.is_element() && x.tag_name().name() == "t").filter_map(|x| x.text()).collect::<String>()).unwrap_or_default() };
        opts.x_title = axis_title("catAx");
        opts.y_title = axis_title("valAx");
        if opts.x_title.is_empty() && opts.y_title.is_empty() && kind == ChartKind::Scatter {
            let mut vals = plot.children().filter(|n| n.is_element() && n.tag_name().name() == "valAx");
            opts.x_title = vals.next().and_then(|a| ch(a, "title")).map(|t| t.descendants().filter(|x| x.is_element() && x.tag_name().name() == "t").filter_map(|x| x.text()).collect()).unwrap_or_default();
            opts.y_title = vals.next().and_then(|a| ch(a, "title")).map(|t| t.descendants().filter(|x| x.is_element() && x.tag_name().name() == "t").filter_map(|x| x.text()).collect()).unwrap_or_default();
        }
        if let Some(va) = plot.children().find(|n| n.is_element() && n.tag_name().name() == "valAx") {
            if let Some(sc) = ch(va, "scaling") {
                opts.y_log = ch(sc, "logBase").is_some();
                opts.y_min = ch(sc, "min").and_then(|m| wa(m, "val")).and_then(|v| v.parse().ok());
                opts.y_max = ch(sc, "max").and_then(|m| wa(m, "val")).and_then(|v| v.parse().ok());
            }
            opts.y_step = ch(va, "majorUnit").and_then(|m| wa(m, "val")).and_then(|v| v.parse().ok());
            opts.grid_major = ch(va, "majorGridlines").is_some();
            opts.grid_minor = ch(va, "minorGridlines").is_some();
        }
        if let Some(lp) = d.descendants().find(|n| n.is_element() && n.tag_name().name() == "legendPos").and_then(|n| wa(n, "val")) {
            opts.legend_pos = match lp {
                "t" => crate::ownwrite::LegendPos::Top,
                "l" => crate::ownwrite::LegendPos::Left,
                "r" | "tr" => crate::ownwrite::LegendPos::Right,
                _ => crate::ownwrite::LegendPos::Bottom,
            };
        }
        if let Some(dl) = d.descendants().find(|n| n.is_element() && n.tag_name().name() == "dLbls") {
            let on = |k: &str| ch(dl, k).and_then(|n| wa(n, "val")).is_some_and(|v| v == "1" || v == "true");
            opts.labels = if on("showPercent") {
                crate::ownwrite::DataLabel::Percent
            } else if on("showVal") {
                crate::ownwrite::DataLabel::Value
            } else if on("showCatName") {
                crate::ownwrite::DataLabel::Category
            } else {
                crate::ownwrite::DataLabel::Auto
            };
        }
        if matches!(kind, ChartKind::Pie | ChartKind::Donut) {
            if let Some(ser) = kind_node.children().find(|n| n.is_element() && n.tag_name().name() == "ser") {
                for dpt in ser.children().filter(|n| n.is_element() && n.tag_name().name() == "dPt") {
                    let idx = ch(dpt, "idx").and_then(|i| wa(i, "val")).and_then(|v| v.parse::<usize>().ok()).filter(|i| *i < 500);
                    let col = ch(dpt, "spPr").and_then(|sp| ch(sp, "solidFill")).and_then(|sf| self.dml_color(sf));
                    if let (Some(i), Some(c)) = (idx, col) {
                        opts.colors.resize(opts.colors.len().max(i + 1), 0);
                        opts.colors[i] = c;
                    }
                }
            }
        }
        for (i, ser) in ser_nodes.iter().copied().enumerate().filter(|_| !matches!(kind, ChartKind::Pie | ChartKind::Donut)) {
            let sp = ch(ser, "spPr");
            let fill = sp.and_then(|sp| ch(sp, "solidFill")).or_else(|| sp.and_then(|sp| ch(sp, "ln")).and_then(|l| ch(l, "solidFill")));
            if let Some(c) = fill.and_then(|sf| self.dml_color(sf)) {
                opts.colors.resize(opts.colors.len().max(i + 1), 0);
                opts.colors[i] = c;
            }
        }
        Some(fr)
    }

    // ------------------------------------------------------------ VML

    /// `w:pict`/`w:object`: VML-Formen (Bild, Text, Wasserzeichen).
    pub(super) fn pict(&mut self, pb: &mut PB, node: N, attr: &Attr, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        for c in node.children().filter(|c| c.is_element()) {
            if matches!(c.tag_name().name(), "shape" | "rect" | "roundrect" | "oval" | "line" | "group" | "image") {
                self.vml_shape(pb, c, attr, depth, 0);
            } else if c.tag_name().name() == "drawing" {
                self.drawing(pb, c, attr, depth + 1);
            }
        }
    }

    fn vml_shape(&mut self, pb: &mut PB, s: N, attr: &Attr, depth: usize, level: usize) {
        if level > 8 {
            return;
        }
        let name = s.tag_name().name();
        if name == "group" {
            for c in s.children().filter(|c| c.is_element() && matches!(c.tag_name().name(), "shape" | "rect" | "roundrect" | "oval" | "line" | "group" | "image")) {
                self.vml_shape(pb, c, attr, depth, level + 1);
            }
            return;
        }
        let st = css(wa(s, "style").unwrap_or(""));
        let id = wa(s, "id").unwrap_or("");
        if let Some(tp) = ch(s, "textpath") {
            let text = wa(tp, "string").unwrap_or("").to_string();
            let tpst = css(wa(tp, "style").unwrap_or(""));
            let font_raw = tpst.get("font-family").map(|f| f.trim_matches(['"', '\'', '&']).to_string()).unwrap_or_default();
            let font = match Family::ALL.iter().find(|f| f.export_name().eq_ignore_ascii_case(font_raw.trim())) {
                Some(f) => f.name().to_string(),
                None if font_raw.trim().is_empty() => "OwnDraw Sans".to_string(),
                None => font_raw.trim().to_string(),
            };
            let color = wa(s, "fillcolor").map(|c| named_color(c.split_whitespace().next().unwrap_or(""))).filter(|c| *c != 0).unwrap_or(0xFFC0C0C0);
            if id.contains("WaterMark") || id.contains("Watermark") {
                if self.wm.is_none() && !text.is_empty() {
                    let rot = st.get("rotation").and_then(|r| r.parse::<f32>().ok()).unwrap_or(315.0);
                    let angle = ((360.0 - rot) % 360.0 + 360.0) % 360.0;
                    let op = ch(s, "fill").and_then(|f| wa(f, "opacity")).map(|o| if let Some(x) = o.strip_suffix('f') { x.parse::<f32>().unwrap_or(32768.0) / 65536.0 } else { o.parse::<f32>().unwrap_or(0.5) }).unwrap_or(0.5);
                    self.wm = Some(Watermark { text, font, angle, transparency: ((1.0 - op.clamp(0.0, 1.0)) * 100.0).round() as u8, color });
                }
                return;
            }
            let mut fr = self.vml_base(&st, 200.0, 60.0);
            fr.kind = FrameKind::Fontwork { text, font, fill: color, stroke: 0, curve: 0.0 };
            self.vml_push(pb, fr, attr);
            return;
        }
        let mut fr = self.vml_base(&st, 100.0, 50.0);
        if name == "line" {
            let pt = |k: &str| -> Option<(f32, f32)> {
                let v = wa(s, k)?;
                let (a, b) = v.split_once(',')?;
                Some((css_len(a)?, css_len(b)?))
            };
            if let (Some(a), Some(b)) = (pt("from"), pt("to")) {
                fr.w = (b.0 - a.0).abs().max(1.0);
                fr.h = (b.1 - a.1).abs().max(1.0);
            }
        }
        let stroked = wa(s, "stroked").map(|v| !matches!(v, "f" | "false" | "0")).unwrap_or(name != "image");
        let stroke_c = wa(s, "strokecolor").map(|c| named_color(c.split_whitespace().next().unwrap_or(""))).filter(|c| *c != 0).unwrap_or(0xFF000000);
        let sw = wa(s, "strokeweight").and_then(css_len).unwrap_or(0.75);
        if let Some(im) = ch(s, "imagedata") {
            if let Some((file, nw, nh)) = ra(im, "id").or_else(|| ra(im, "href")).and_then(|r| self.image_of(r)) {
                let mut crop = [0.0f32; 4];
                for (i, k) in ["cropleft", "croptop", "cropright", "cropbottom"].iter().enumerate() {
                    crop[i] = wa(im, k).map(|v| if let Some(x) = v.strip_suffix('f') { x.parse::<f32>().unwrap_or(0.0) / 65536.0 } else { v.parse::<f32>().unwrap_or(0.0) }).unwrap_or(0.0).clamp(0.0, 0.95);
                }
                fr.kind = FrameKind::Image(Image { file, crop, nat_w: nw, nat_h: nh, flip_h: st.get("flip").is_some_and(|f| f.contains('x')), flip_v: st.get("flip").is_some_and(|f| f.contains('y')), ..Default::default() });
                if fr.alt.is_empty() {
                    fr.alt = wa(s, "alt").unwrap_or("").to_string();
                }
                self.vml_push(pb, fr, attr);
            }
            return;
        }
        let fill = if wa(s, "filled").is_some_and(|v| matches!(v, "f" | "false" | "0")) { 0 } else { wa(s, "fillcolor").map(|c| named_color(c.split_whitespace().next().unwrap_or(""))).filter(|c| *c != 0).unwrap_or(if name == "shape" { 0 } else { 0xFFFFFFFF }) };
        let story = ch(s, "textbox").and_then(|t| ch(t, "txbxContent")).map(|t| self.text_story(t, depth));
        let shape = match name {
            "roundrect" => ShapeKind::Round,
            "oval" => ShapeKind::Ellipse,
            "line" => ShapeKind::Line,
            _ => ShapeKind::Rect,
        };
        if let Some(story) = story.filter(|_| name != "line") {
            fr.kind = FrameKind::Text { story, cols: Columns::default() };
            fr.bg = fill;
            if stroked {
                Self::set_borders(&mut fr, Some((sw, stroke_c)));
            }
            fr.borders.pad = [7.2, 7.2, 3.6, 3.6];
        } else {
            fr.kind = FrameKind::Shape { shape, fill, stroke: if stroked { stroke_c } else { 0 }, sw: if stroked { sw } else { 0.0 }, story: 0 };
        }
        self.vml_push(pb, fr, attr);
    }

    fn vml_push(&mut self, pb: &mut PB, fr: Frame, attr: &Attr) {
        let id = self.doc.id();
        self.doc.frames.insert(id, fr);
        self.push_inline(pb, Inline::Frame(id), attr);
    }

    /// Größe, Lage und Umlauf einer VML-Form aus ihrem `style`.
    fn vml_base(&mut self, st: &HashMap<String, String>, dw: f32, dh: f32) -> Frame {
        let mut fr = Frame { w: st.get("width").and_then(|v| css_len(v)).unwrap_or(dw).max(1.0), h: st.get("height").and_then(|v| css_len(v)).unwrap_or(dh).max(1.0), ..Frame::default() };
        let rot = st.get("rotation").and_then(|r| r.trim_end_matches(['f']).parse::<f32>().ok()).unwrap_or(0.0);
        fr.rot = ((rot % 360.0) + 360.0) % 360.0;
        if st.get("position").map(String::as_str) == Some("absolute") {
            fr.anchor = Anchor::Para;
            fr.wrap = Wrap::Through;
            let hrel = st.get("mso-position-horizontal-relative").map(String::as_str).unwrap_or("text");
            fr.hrel = match hrel {
                "margin" => RelTo::PageText,
                "page" => RelTo::Page,
                "char" => RelTo::Char,
                _ => RelTo::Para,
            };
            let vrel = st.get("mso-position-vertical-relative").map(String::as_str).unwrap_or("text");
            fr.vrel = match vrel {
                "margin" => RelTo::PageText,
                "page" => RelTo::Page,
                "line" => RelTo::Char,
                _ => RelTo::Para,
            };
            match st.get("mso-position-horizontal").map(String::as_str) {
                Some("center") => fr.halign = HAlign::Center,
                Some("right") | Some("outside") => fr.halign = HAlign::Right,
                Some("left") | Some("inside") => fr.halign = HAlign::Left,
                _ => {
                    fr.halign = HAlign::From;
                    fr.x = st.get("margin-left").or_else(|| st.get("left")).and_then(|v| css_len(v)).unwrap_or(0.0);
                }
            }
            match st.get("mso-position-vertical").map(String::as_str) {
                Some("center") => fr.valign = VAlignF::Center,
                Some("bottom") | Some("outside") => fr.valign = VAlignF::Bottom,
                Some("top") | Some("inside") => fr.valign = VAlignF::Top,
                _ => {
                    fr.valign = VAlignF::From;
                    fr.y = st.get("margin-top").or_else(|| st.get("top")).and_then(|v| css_len(v)).unwrap_or(0.0);
                }
            }
            if let Some(z) = st.get("z-index").and_then(|z| z.parse::<i64>().ok()) {
                fr.behind = z < 0;
                fr.z = (z.clamp(-1_000_000, 1_000_000)) as i32;
            }
        }
        fr
    }

    // ------------------------------------------------------------ Formeln

    /// `m:oMath`/`m:oMathPara` → Formel-Rahmen im Text.
    pub(super) fn math(&mut self, pb: &mut PB, node: N) {
        let maths: Vec<N> = if node.tag_name().name() == "oMathPara" { node.children().filter(|c| c.is_element() && c.tag_name().name() == "oMath").collect() } else { vec![node] };
        for m in maths {
            let mut src = String::new();
            omml(m, &mut src, 0);
            let src = src.trim().to_string();
            if src.is_empty() {
                continue;
            }
            let f = crate::math::layout(&src, 12.0);
            let mut fr = Frame::default();
            fr.w = (f.w + 2.0).clamp(4.0, 2000.0);
            fr.h = (f.h + 2.0).clamp(4.0, 2000.0);
            fr.anchor = Anchor::AsChar;
            fr.kind = FrameKind::Formula { src };
            self.vml_push(pb, fr, &Attr::default());
        }
    }
}

fn kids(n: N, out: &mut String, depth: usize) {
    for c in n.children().filter(|c| c.is_element()) {
        omml(c, out, depth + 1);
    }
}

fn sub(n: N, name: &str, depth: usize) -> String {
    let mut s = String::new();
    if let Some(c) = ch(n, name) {
        kids(c, &mut s, depth);
    }
    s
}

fn tex_char(c: char, out: &mut String) {
    match c {
        '{' | '}' | '#' | '$' | '%' | '&' | '_' => {
            out.push('\\');
            out.push(c);
        }
        '\\' => out.push_str("\\backslash "),
        c => out.push(c),
    }
}

fn delim(c: &str, left: bool) -> String {
    match c {
        "" => ".".into(),
        "{" => "\\{".into(),
        "}" => "\\}".into(),
        "⟨" | "〈" => "\\langle".into(),
        "⟩" | "〉" => "\\rangle".into(),
        "‖" => "\\|".into(),
        c => {
            let _ = left;
            c.into()
        }
    }
}

/// OMML → LaTeX-artiger Quelltext des Formel-Editors.
fn omml(n: N, out: &mut String, depth: usize) {
    if depth > 40 {
        return;
    }
    match n.tag_name().name() {
        "r" => {
            for t in n.children().filter(|c| c.is_element() && c.tag_name().name() == "t") {
                for ch in t.text().unwrap_or("").chars() {
                    tex_char(ch, out);
                }
            }
        }
        "f" => out.push_str(&format!("\\frac{{{}}}{{{}}}", sub(n, "num", depth), sub(n, "den", depth))),
        "sSup" => out.push_str(&format!("{{{}}}^{{{}}}", sub(n, "e", depth), sub(n, "sup", depth))),
        "sSub" => out.push_str(&format!("{{{}}}_{{{}}}", sub(n, "e", depth), sub(n, "sub", depth))),
        "sSubSup" => out.push_str(&format!("{{{}}}_{{{}}}^{{{}}}", sub(n, "e", depth), sub(n, "sub", depth), sub(n, "sup", depth))),
        "sPre" => out.push_str(&format!("{{}}_{{{}}}^{{{}}}{{{}}}", sub(n, "sub", depth), sub(n, "sup", depth), sub(n, "e", depth))),
        "rad" => {
            let deg = sub(n, "deg", depth);
            let hide = ch(n, "radPr").and_then(|p| ch(p, "degHide")).is_some_and(|h| wa(h, "val").map(|v| truthy(Some(v))).unwrap_or(true));
            if deg.trim().is_empty() || hide {
                out.push_str(&format!("\\sqrt{{{}}}", sub(n, "e", depth)));
            } else {
                out.push_str(&format!("\\sqrt[{}]{{{}}}", deg, sub(n, "e", depth)));
            }
        }
        "nary" => {
            let chr = ch(n, "naryPr").and_then(|p| ch(p, "chr")).and_then(|c| wa(c, "val")).unwrap_or("∫");
            let op = match chr {
                "∑" => "\\sum",
                "∏" => "\\prod",
                "∐" => "\\coprod",
                "∬" => "\\iint",
                "∭" => "\\iiint",
                "∮" => "\\oint",
                "⋃" => "\\bigcup",
                "⋂" => "\\bigcap",
                _ => "\\int",
            };
            out.push_str(op);
            let (lo, hi) = (sub(n, "sub", depth), sub(n, "sup", depth));
            if !lo.trim().is_empty() {
                out.push_str(&format!("_{{{lo}}}"));
            }
            if !hi.trim().is_empty() {
                out.push_str(&format!("^{{{hi}}}"));
            }
            out.push_str(&format!(" {{{}}}", sub(n, "e", depth)));
        }
        "d" => {
            let pr = ch(n, "dPr");
            let get = |k: &str, d: &str| -> String { pr.and_then(|p| ch(p, k)).map(|c| wa(c, "val").unwrap_or("").to_string()).unwrap_or_else(|| d.to_string()) };
            let (b, e, sep) = (get("begChr", "("), get("endChr", ")"), get("sepChr", "|"));
            out.push_str(&format!("\\left{} ", delim(&b, true)));
            let parts: Vec<String> = n
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "e")
                .map(|c| {
                    let mut s = String::new();
                    kids(c, &mut s, depth);
                    s
                })
                .collect();
            out.push_str(&parts.join(&format!(" {} ", if sep.is_empty() { " ".to_string() } else { sep })));
            out.push_str(&format!(" \\right{}", delim(&e, false)));
        }
        "func" => {
            let name = sub(n, "fName", depth);
            let name = name.trim();
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphabetic()) {
                out.push('\\');
            }
            out.push_str(name);
            out.push_str(&format!(" {{{}}}", sub(n, "e", depth)));
        }
        "acc" => {
            let chr = ch(n, "accPr").and_then(|p| ch(p, "chr")).and_then(|c| wa(c, "val")).unwrap_or("\u{302}");
            let cmd = match chr {
                "\u{303}" | "~" => "tilde",
                "\u{307}" => "dot",
                "\u{308}" => "ddot",
                "\u{304}" | "\u{305}" | "¯" => "bar",
                "\u{20D7}" | "→" => "vec",
                _ => "hat",
            };
            out.push_str(&format!("\\{cmd}{{{}}}", sub(n, "e", depth)));
        }
        "bar" => out.push_str(&format!("\\overline{{{}}}", sub(n, "e", depth))),
        "limLow" => {
            let e = sub(n, "e", depth);
            let lim = sub(n, "lim", depth);
            if e.trim() == "lim" {
                out.push_str(&format!("\\lim_{{{lim}}}"));
            } else {
                out.push_str(&format!("{{{e}}}_{{{lim}}}"));
            }
        }
        "limUpp" => out.push_str(&format!("{{{}}}^{{{}}}", sub(n, "e", depth), sub(n, "lim", depth))),
        "m" => {
            let rows: Vec<String> = n
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "mr")
                .map(|r| {
                    r.children()
                        .filter(|c| c.is_element() && c.tag_name().name() == "e")
                        .map(|c| {
                            let mut s = String::new();
                            kids(c, &mut s, depth);
                            s
                        })
                        .collect::<Vec<_>>()
                        .join(" & ")
                })
                .collect();
            out.push_str(&format!("\\begin{{matrix}} {} \\end{{matrix}}", rows.join(" \\\\ ")));
        }
        "eqArr" => {
            let rows: Vec<String> = n
                .children()
                .filter(|c| c.is_element() && c.tag_name().name() == "e")
                .map(|c| {
                    let mut s = String::new();
                    kids(c, &mut s, depth);
                    s
                })
                .collect();
            out.push_str(&format!("\\begin{{aligned}} {} \\end{{aligned}}", rows.join(" \\\\ ")));
        }
        "rPr" | "ctrlPr" | "fPr" | "dPr" | "naryPr" | "radPr" | "accPr" | "funcPr" | "limLowPr" | "limUppPr" | "mPr" | "sSupPr" | "sSubPr" | "sSubSupPr" | "sPrePr" | "eqArrPr" | "barPr" | "boxPr" | "groupChrPr" | "phantPr" | "borderBoxPr" | "oMathParaPr" => {}
        _ => kids(n, out, depth),
    }
}

/// Vorläufige Marke für verkettete Textfelder beim Lesen (oberstes Bit von `Frame::next`).
const LINK_MARK: u32 = 0x8000_0000;
