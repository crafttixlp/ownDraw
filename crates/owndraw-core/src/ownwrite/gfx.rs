//! Freiform-Pfade (Polygon, Kurve), ImageMap-Bereiche und Hilfen für verknüpfte Bilder.

use serde::{Deserialize, Serialize};
use tiny_skia::{Path, PathBuilder};

// ---------------------------------------------------------------- Pfade

/// Ein Knoten eines Pfads. Alle Werte als Anteile der Rahmengröße (Lage 0..1; Griffe als Versatz zum Knoten).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathNode {
    pub x: f32,
    pub y: f32,
    /// Griff zum vorherigen Knoten (Versatz).
    pub ix: f32,
    pub iy: f32,
    /// Griff zum nächsten Knoten (Versatz).
    pub ox: f32,
    pub oy: f32,
}

impl PathNode {
    pub fn corner(x: f32, y: f32) -> PathNode {
        PathNode { x, y, ..PathNode::default() }
    }
    /// Glatter Knoten: Griff `(hx, hy)` nach vorn, gespiegelt nach hinten.
    pub fn smooth(x: f32, y: f32, hx: f32, hy: f32) -> PathNode {
        PathNode { x, y, ix: -hx, iy: -hy, ox: hx, oy: hy }
    }
    pub fn has_handles(&self) -> bool {
        self.ix != 0.0 || self.iy != 0.0 || self.ox != 0.0 || self.oy != 0.0
    }
}

fn fin(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn seg(pb: &mut PathBuilder, a: &PathNode, b: &PathNode, w: f32, h: f32) {
    if a.ox == 0.0 && a.oy == 0.0 && b.ix == 0.0 && b.iy == 0.0 {
        pb.line_to(fin(b.x) * w, fin(b.y) * h);
    } else {
        pb.cubic_to(fin(a.x + a.ox) * w, fin(a.y + a.oy) * h, fin(b.x + b.ix) * w, fin(b.y + b.iy) * h, fin(b.x) * w, fin(b.y) * h);
    }
}

/// Pfad aus Knoten im Raum (0,0)–(w,h). `None` bei weniger als einem Knoten.
pub fn path_of(nodes: &[PathNode], closed: bool, w: f32, h: f32) -> Option<Path> {
    let first = nodes.first()?;
    let mut pb = PathBuilder::new();
    pb.move_to(fin(first.x) * w, fin(first.y) * h);
    if nodes.len() == 1 {
        pb.line_to(fin(first.x) * w + 0.01, fin(first.y) * h);
    }
    for p in nodes.windows(2) {
        seg(&mut pb, &p[0], &p[1], w, h);
    }
    if closed && nodes.len() > 2 {
        seg(&mut pb, &nodes[nodes.len() - 1], first, w, h);
        pb.close();
    }
    pb.finish()
}

/// Knoten aus absoluten Punkten (x, y, Griff vor/zurück als Versatz in pt) → normierte Knoten und Umrandung
/// `(x, y, w, h)` in denselben Einheiten. Die Umrandung schließt die Griffe ein, mindestens 1 × 1.
pub fn normalize(abs: &[PathNode]) -> (Vec<PathNode>, [f32; 4]) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for n in abs {
        for (x, y) in [(n.x, n.y), (n.x + n.ix, n.y + n.iy), (n.x + n.ox, n.y + n.oy)] {
            if x.is_finite() && y.is_finite() {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 {
        return (Vec::new(), [0.0, 0.0, 1.0, 1.0]);
    }
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let n = abs.iter().map(|n| PathNode { x: (fin(n.x) - x0) / w, y: (fin(n.y) - y0) / h, ix: fin(n.ix) / w, iy: fin(n.iy) / h, ox: fin(n.ox) / w, oy: fin(n.oy) / h }).collect();
    (n, [x0, y0, w, h])
}

/// Fügt in der Strecke `seg` (von Knoten `seg` zum nächsten) in der Mitte einen Knoten ein; die Form bleibt gleich.
pub fn insert_node(nodes: &mut Vec<PathNode>, seg: usize, closed: bool) -> bool {
    let n = nodes.len();
    if n < 2 || seg >= n || (seg == n - 1 && !closed) {
        return false;
    }
    let j = (seg + 1) % n;
    let (a, b) = (nodes[seg], nodes[j]);
    let curved = a.ox != 0.0 || a.oy != 0.0 || b.ix != 0.0 || b.iy != 0.0;
    let new = if !curved {
        PathNode::corner((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
    } else {
        let p0 = (a.x, a.y);
        let c1 = (a.x + a.ox, a.y + a.oy);
        let c2 = (b.x + b.ix, b.y + b.iy);
        let p3 = (b.x, b.y);
        let mid = |p: (f32, f32), q: (f32, f32)| ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (q0, q1, q2) = (mid(p0, c1), mid(c1, c2), mid(c2, p3));
        let (r0, r1) = (mid(q0, q1), mid(q1, q2));
        let s = mid(r0, r1);
        nodes[seg].ox = q0.0 - p0.0;
        nodes[seg].oy = q0.1 - p0.1;
        nodes[j].ix = q2.0 - p3.0;
        nodes[j].iy = q2.1 - p3.1;
        PathNode { x: s.0, y: s.1, ix: r0.0 - s.0, iy: r0.1 - s.1, ox: r1.0 - s.0, oy: r1.1 - s.1 }
    };
    nodes.insert(seg + 1, new);
    true
}

/// Löscht einen Knoten (es bleiben mindestens zwei).
pub fn delete_node(nodes: &mut Vec<PathNode>, idx: usize) -> bool {
    if nodes.len() <= 2 || idx >= nodes.len() {
        return false;
    }
    nodes.remove(idx);
    true
}

/// Abstand des Punkts (px, py) zum Pfad (Näherung durch Abtasten), in denselben Einheiten wie die Eingabe.
pub fn dist_to_path(nodes: &[PathNode], closed: bool, w: f32, h: f32, px: f32, py: f32) -> f32 {
    let n = nodes.len();
    let mut best = f32::MAX;
    let segs = if closed && n > 2 { n } else { n.saturating_sub(1) };
    for i in 0..segs {
        let (a, b) = (nodes[i], nodes[(i + 1) % n]);
        let pts: [(f32, f32); 4] = [(a.x * w, a.y * h), ((a.x + a.ox) * w, (a.y + a.oy) * h), ((b.x + b.ix) * w, (b.y + b.iy) * h), (b.x * w, b.y * h)];
        let mut prev = pts[0];
        for k in 1..=16 {
            let t = k as f32 / 16.0;
            let u = 1.0 - t;
            let q = (
                u * u * u * pts[0].0 + 3.0 * u * u * t * pts[1].0 + 3.0 * u * t * t * pts[2].0 + t * t * t * pts[3].0,
                u * u * u * pts[0].1 + 3.0 * u * u * t * pts[1].1 + 3.0 * u * t * t * pts[2].1 + t * t * t * pts[3].1,
            );
            let (dx, dy) = (q.0 - prev.0, q.1 - prev.1);
            let l2 = dx * dx + dy * dy;
            let t0 = if l2 > 0.0 { (((px - prev.0) * dx + (py - prev.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let (cx, cy) = (prev.0 + dx * t0, prev.1 + dy * t0);
            best = best.min((px - cx).hypot(py - cy));
            prev = q;
        }
    }
    best
}

// ---------------------------------------------------------------- ImageMap

/// Form eines ImageMap-Bereichs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MapShape {
    #[default]
    Rect,
    Circle,
    Poly,
}

impl MapShape {
    pub const ALL: [MapShape; 3] = [MapShape::Rect, MapShape::Circle, MapShape::Poly];
    pub fn label(self) -> &'static str {
        match self {
            MapShape::Rect => "Rechteck",
            MapShape::Circle => "Kreis",
            MapShape::Poly => "Polygon",
        }
    }
}

/// Anklickbarer Bereich eines Bilds. Koordinaten als Anteile der Bildbreite/-höhe:
/// Rechteck `[x0, y0, x1, y1]`, Kreis `[mx, my, r]` (r als Anteil der Breite), Polygon `[x0, y0, x1, y1, …]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapArea {
    pub shape: MapShape,
    pub pts: Vec<f32>,
    pub href: String,
    pub text: String,
}

impl MapArea {
    /// Liegt der Punkt (fx, fy) (Anteile) im Bereich? `w`, `h` = Bildgröße (für Kreise).
    pub fn hit(&self, fx: f32, fy: f32, w: f32, h: f32) -> bool {
        let p = &self.pts;
        match self.shape {
            MapShape::Rect => p.len() >= 4 && fx >= p[0].min(p[2]) && fx <= p[0].max(p[2]) && fy >= p[1].min(p[3]) && fy <= p[1].max(p[3]),
            MapShape::Circle => p.len() >= 3 && ((fx - p[0]) * w).hypot((fy - p[1]) * h) <= p[2].abs() * w,
            MapShape::Poly => {
                let n = p.len() / 2;
                if n < 3 {
                    return false;
                }
                let mut inside = false;
                let mut j = n - 1;
                for i in 0..n {
                    let (xi, yi, xj, yj) = (p[2 * i], p[2 * i + 1], p[2 * j], p[2 * j + 1]);
                    if (yi > fy) != (yj > fy) && fx < (xj - xi) * (fy - yi) / (yj - yi) + xi {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
        }
    }
    /// Gültige Form (genug Werte, endlich)?
    pub fn is_valid(&self) -> bool {
        let need = match self.shape {
            MapShape::Rect => self.pts.len() == 4,
            MapShape::Circle => self.pts.len() == 3,
            MapShape::Poly => self.pts.len() >= 6 && self.pts.len() % 2 == 0,
        };
        need && self.pts.iter().all(|v| v.is_finite())
    }
}

/// Erster Bereich (von oben nach unten), der den Punkt enthält.
pub fn map_hit<'a>(areas: &'a [MapArea], fx: f32, fy: f32, w: f32, h: f32) -> Option<&'a MapArea> {
    areas.iter().rev().find(|a| a.is_valid() && a.hit(fx, fy, w, h))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// HTML `<map>` für die Bereiche; `w`, `h` = Anzeigegröße des Bilds in Bildpunkten.
pub fn html_map(areas: &[MapArea], name: &str, w: f32, h: f32) -> String {
    let mut s = format!("<map name=\"{}\">", esc(name));
    for a in areas.iter().filter(|a| a.is_valid()) {
        let r = |v: f32, k: f32| (v * k).round() as i64;
        let (shape, coords) = match a.shape {
            MapShape::Rect => ("rect", format!("{},{},{},{}", r(a.pts[0].min(a.pts[2]), w), r(a.pts[1].min(a.pts[3]), h), r(a.pts[0].max(a.pts[2]), w), r(a.pts[1].max(a.pts[3]), h))),
            MapShape::Circle => ("circle", format!("{},{},{}", r(a.pts[0], w), r(a.pts[1], h), r(a.pts[2].abs(), w))),
            MapShape::Poly => ("poly", a.pts.chunks(2).map(|c| format!("{},{}", r(c[0], w), r(c[1], h))).collect::<Vec<_>>().join(",")),
        };
        s.push_str(&format!("<area shape=\"{shape}\" coords=\"{coords}\" href=\"{}\" alt=\"{}\" title=\"{}\">", esc(&a.href), esc(&a.text), esc(&a.text)));
    }
    s.push_str("</map>");
    s
}

// ---------------------------------------------------------------- verknüpfte Bilder

/// Ist die Verknüpfung ein Netzwerkverweis oder ein Gerätepfad (`content://`)?
pub fn link_is_uri(src: &str) -> bool {
    src.starts_with("content://") || src.starts_with("http://") || src.starts_with("https://")
}

/// Kurzname einer Verknüpfung (Dateiname).
pub fn link_name(src: &str) -> String {
    src.rsplit(['/', '\\']).next().unwrap_or(src).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tri() -> Vec<PathNode> {
        vec![PathNode::corner(0.0, 0.0), PathNode::corner(1.0, 0.0), PathNode::corner(0.5, 1.0)]
    }

    #[test]
    fn pfad_aus_knoten() {
        let p = path_of(&tri(), true, 100.0, 50.0).unwrap();
        let b = p.bounds();
        assert!((b.width() - 100.0).abs() < 0.01 && (b.height() - 50.0).abs() < 0.01);
        assert!(path_of(&[], false, 10.0, 10.0).is_none());
        assert!(path_of(&[PathNode::corner(0.2, 0.2)], false, 10.0, 10.0).is_some());
        // Kurve: Griffe verändern den Pfad
        let mut n = tri();
        n[1] = PathNode::smooth(1.0, 0.0, 0.0, 0.5);
        let q = path_of(&n, false, 100.0, 50.0).unwrap();
        assert_ne!(q.points().len(), path_of(&tri(), false, 100.0, 50.0).unwrap().points().len());
        // kaputte Werte
        let k = [PathNode::corner(f32::NAN, f32::INFINITY), PathNode::corner(1.0, 1.0)];
        let _ = path_of(&k, true, 10.0, 10.0);
    }

    #[test]
    fn normalisieren_einfuegen_loeschen() {
        let abs = [PathNode::corner(100.0, 200.0), PathNode::corner(150.0, 200.0), PathNode::corner(150.0, 260.0)];
        let (n, bb) = normalize(&abs);
        assert_eq!(bb, [100.0, 200.0, 50.0, 60.0]);
        assert_eq!((n[2].x, n[2].y), (1.0, 1.0));
        assert!(normalize(&[]).0.is_empty());
        let (n1, bb1) = normalize(&[PathNode::corner(5.0, 5.0)]);
        assert_eq!(bb1[2..], [1.0, 1.0]);
        assert_eq!(n1.len(), 1);
        let mut nodes = tri();
        assert!(insert_node(&mut nodes, 0, false));
        assert_eq!(nodes.len(), 4);
        assert_eq!((nodes[1].x, nodes[1].y), (0.5, 0.0));
        assert!(!insert_node(&mut nodes, 3, false), "offen: keine Schlussstrecke");
        assert!(insert_node(&mut nodes, 3, true));
        assert!(delete_node(&mut nodes, 1));
        assert!(delete_node(&mut nodes, 0));
        assert!(delete_node(&mut nodes, 0));
        assert_eq!(nodes.len(), 2);
        assert!(!delete_node(&mut nodes, 0), "mindestens zwei Knoten");
    }

    #[test]
    fn einfuegen_in_kurve_behaelt_die_form() {
        let mut nodes = vec![PathNode { x: 0.0, y: 0.0, ox: 0.0, oy: 0.5, ..Default::default() }, PathNode { x: 1.0, y: 0.0, ix: 0.0, iy: 0.5, ..Default::default() }];
        let before = dist_to_path(&nodes, false, 100.0, 100.0, 50.0, 37.5);
        assert!(before < 1.0, "Kurve läuft durch (50, 37,5): {before}");
        assert!(insert_node(&mut nodes, 0, false));
        let after = dist_to_path(&nodes, false, 100.0, 100.0, 50.0, 37.5);
        assert!(after < 1.0, "{after}");
        assert!((nodes[1].x - 0.5).abs() < 1e-4 && (nodes[1].y - 0.375).abs() < 1e-4);
    }

    #[test]
    fn abstand_zum_pfad() {
        let t = tri();
        assert!(dist_to_path(&t, true, 100.0, 100.0, 50.0, 0.0) < 0.5);
        assert!(dist_to_path(&t, true, 100.0, 100.0, 50.0, 20.0) > 15.0);
        assert!(dist_to_path(&[], true, 10.0, 10.0, 0.0, 0.0) > 1e6);
    }

    #[test]
    fn imagemap_treffer_und_html() {
        let r = MapArea { shape: MapShape::Rect, pts: vec![0.1, 0.1, 0.5, 0.5], href: "https://a.de/?x=1&y=2".into(), text: "Eins".into() };
        let c = MapArea { shape: MapShape::Circle, pts: vec![0.8, 0.5, 0.1], href: "b".into(), text: "Zwei \"Kreis\"".into() };
        let p = MapArea { shape: MapShape::Poly, pts: vec![0.0, 0.8, 0.4, 0.8, 0.2, 1.0], href: "c".into(), text: String::new() };
        assert!(r.hit(0.3, 0.3, 200.0, 100.0) && !r.hit(0.6, 0.3, 200.0, 100.0));
        assert!(c.hit(0.8, 0.5, 200.0, 100.0) && c.hit(0.89, 0.5, 200.0, 100.0) && !c.hit(0.8, 0.8, 200.0, 100.0));
        assert!(p.hit(0.2, 0.9, 200.0, 100.0) && !p.hit(0.9, 0.9, 200.0, 100.0));
        let all = vec![r.clone(), c.clone(), p.clone()];
        assert_eq!(map_hit(&all, 0.3, 0.3, 200.0, 100.0).unwrap().text, "Eins");
        assert!(map_hit(&all, 0.95, 0.05, 200.0, 100.0).is_none());
        let h = html_map(&all, "karte1", 200.0, 100.0);
        assert!(h.starts_with("<map name=\"karte1\">") && h.ends_with("</map>"));
        assert!(h.contains("shape=\"rect\" coords=\"20,10,100,50\""));
        assert!(h.contains("shape=\"circle\" coords=\"160,50,20\""));
        assert!(h.contains("shape=\"poly\" coords=\"0,80,80,80,40,100\""));
        assert!(h.contains("x=1&amp;y=2") && h.contains("&quot;Kreis&quot;"));
        // ungültige Bereiche werden ausgelassen
        let bad = MapArea { shape: MapShape::Poly, pts: vec![0.0, 0.0], ..Default::default() };
        assert!(!bad.is_valid() && !bad.hit(0.0, 0.0, 1.0, 1.0));
        assert!(!html_map(&[bad], "x", 10.0, 10.0).contains("<area"));
    }

    #[test]
    fn verknuepfungen() {
        assert!(link_is_uri("content://x/y") && !link_is_uri("/home/a.png"));
        assert_eq!(link_name("/home/u/bild.png"), "bild.png");
        assert_eq!(link_name("C:\\a\\b.jpg"), "b.jpg");
    }
}
