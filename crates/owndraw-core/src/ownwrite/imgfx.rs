//! Bildbearbeitung für Bilder im Text: Farbkorrektur, Bildmodus und Filter auf den eingebetteten Bilddaten.
//!
//! Die Einstellungen stehen nicht zerstörend in [`ImageFx`] am Bild; beim Zeichnen und Exportieren wird das Bild
//! mit [`decode_fx`] entschlüsselt und bearbeitet (die Oberfläche legt das Ergebnis in einen Zwischenspeicher).
//! [`compress`] verkleinert dagegen die Bilddatei selbst (Auflösung und Qualität).

use super::model::{ImageFilter, ImageFx, ImageMode};
use image::RgbaImage;
use tiny_skia::Pixmap;

/// Bild entschlüsseln und die Einstellungen anwenden → vormultipliziertes Pixmap.
pub fn decode_fx(bytes: &[u8], fx: &ImageFx) -> Option<Pixmap> {
    let mut im = image::load_from_memory(bytes).ok()?.into_rgba8();
    if !fx.is_plain() {
        apply(&mut im, fx);
    }
    to_pixmap(&im)
}

fn to_pixmap(im: &RgbaImage) -> Option<Pixmap> {
    let (w, h) = im.dimensions();
    let mut pm = Pixmap::new(w, h)?;
    for (dst, px) in pm.pixels_mut().iter_mut().zip(im.pixels()) {
        let [r, g, b, a] = px.0;
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Some(pm)
}

fn fin(v: f32, d: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        d
    }
}

/// Wendet Farbkorrektur, Modus und Filter an (gerade Alpha, 8 Bit je Kanal).
pub fn apply(im: &mut RgbaImage, fx: &ImageFx) {
    let (w, h) = im.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    let br = fin(fx.brightness, 0.0).clamp(-100.0, 100.0) / 100.0;
    let ct = fin(fx.contrast, 0.0).clamp(-100.0, 100.0) / 100.0;
    let gm = fin(fx.gamma, 1.0).clamp(0.1, 5.0);
    let shift = [fin(fx.red, 0.0).clamp(-100.0, 100.0) / 100.0, fin(fx.green, 0.0).clamp(-100.0, 100.0) / 100.0, fin(fx.blue, 0.0).clamp(-100.0, 100.0) / 100.0];
    let factor = if ct >= 0.0 { 1.0 / (1.0 - ct * 0.99) } else { 1.0 + ct };
    let tone = br != 0.0 || ct != 0.0 || gm != 1.0 || shift != [0.0; 3] || fx.mode != ImageMode::Standard;
    if tone {
        // Kennlinie je Kanal vorberechnen
        let lut: Vec<[u8; 3]> = (0..256)
            .map(|i| {
                let v0 = i as f32 / 255.0;
                let mut out = [0u8; 3];
                for (c, o) in out.iter_mut().enumerate() {
                    let mut v = v0 + shift[c] + br;
                    v = (v.clamp(0.0, 1.0) - 0.5) * factor + 0.5;
                    v = v.clamp(0.0, 1.0).powf(1.0 / gm);
                    *o = (v * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                out
            })
            .collect();
        for px in im.pixels_mut() {
            let [r, g, b, a] = px.0;
            let mut c = [lut[r as usize][0], lut[g as usize][1], lut[b as usize][2]];
            match fx.mode {
                ImageMode::Standard => {}
                ImageMode::Gray => {
                    let l = lum(c);
                    c = [l; 3];
                }
                ImageMode::BlackWhite => {
                    let l = if lum(c) >= 128 { 255 } else { 0 };
                    c = [l; 3];
                }
                ImageMode::Watermark => {
                    for v in c.iter_mut() {
                        let x = (*v as f32 / 255.0 - 0.5) * 0.3 + 0.5 + 0.7;
                        *v = (x.clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                }
            }
            px.0 = [c[0], c[1], c[2], a];
        }
    }
    for f in fx.filters.iter().take(16) {
        filter(im, *f);
    }
}

fn lum(c: [u8; 3]) -> u8 {
    (0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32).round().clamp(0.0, 255.0) as u8
}

/// Radius für Weichzeichnen/Schärfen: wächst mit der Bildgröße.
fn radius(w: u32, h: u32) -> u32 {
    (w.max(h) / 256).clamp(1, 6)
}

/// Weichzeichner (Rechteckfilter, getrennt in x und y), Kanten werden gespiegelt begrenzt.
fn box_blur(im: &RgbaImage, r: u32) -> RgbaImage {
    let (w, h) = im.dimensions();
    let (wi, hi, r) = (w as i64, h as i64, r as i64);
    let n = (2 * r + 1) as f32;
    let mut tmp = vec![[0f32; 4]; (w * h) as usize];
    for y in 0..hi {
        for x in 0..wi {
            let mut s = [0f32; 4];
            for k in -r..=r {
                let xx = (x + k).clamp(0, wi - 1);
                let p = im.get_pixel(xx as u32, y as u32).0;
                // alpha-gewichtet, damit transparente Ränder nicht dunkeln
                let a = p[3] as f32;
                s[0] += p[0] as f32 * a;
                s[1] += p[1] as f32 * a;
                s[2] += p[2] as f32 * a;
                s[3] += a;
            }
            tmp[(y * wi + x) as usize] = s;
        }
    }
    let mut out = RgbaImage::new(w, h);
    for y in 0..hi {
        for x in 0..wi {
            let mut s = [0f32; 4];
            for k in -r..=r {
                let yy = (y + k).clamp(0, hi - 1);
                let p = tmp[(yy * wi + x) as usize];
                for c in 0..4 {
                    s[c] += p[c];
                }
            }
            let a = s[3];
            let px = if a > 0.0 { [(s[0] / a).round() as u8, (s[1] / a).round() as u8, (s[2] / a).round() as u8, (a / (n * n)).round().clamp(0.0, 255.0) as u8] } else { [0, 0, 0, 0] };
            out.put_pixel(x as u32, y as u32, image::Rgba(px));
        }
    }
    out
}

fn filter(im: &mut RgbaImage, f: ImageFilter) {
    let (w, h) = im.dimensions();
    match f {
        ImageFilter::Invert => {
            for p in im.pixels_mut() {
                p.0 = [255 - p.0[0], 255 - p.0[1], 255 - p.0[2], p.0[3]];
            }
        }
        ImageFilter::Blur => *im = box_blur(im, radius(w, h)),
        ImageFilter::Sharpen => {
            let b = box_blur(im, radius(w, h));
            for (p, q) in im.pixels_mut().zip(b.pixels()) {
                for c in 0..3 {
                    let v = p.0[c] as f32 + 1.2 * (p.0[c] as f32 - q.0[c] as f32);
                    p.0[c] = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        ImageFilter::Denoise => {
            let src = im.clone();
            for y in 0..h {
                for x in 0..w {
                    let mut win = [[0u8; 9]; 3];
                    let mut n = 0;
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let xx = (x as i64 + dx).clamp(0, w as i64 - 1) as u32;
                            let yy = (y as i64 + dy).clamp(0, h as i64 - 1) as u32;
                            let p = src.get_pixel(xx, yy).0;
                            for c in 0..3 {
                                win[c][n] = p[c];
                            }
                            n += 1;
                        }
                    }
                    let a = src.get_pixel(x, y).0[3];
                    let mut o = [0u8; 4];
                    for c in 0..3 {
                        win[c].sort_unstable();
                        o[c] = win[c][4];
                    }
                    o[3] = a;
                    im.put_pixel(x, y, image::Rgba(o));
                }
            }
        }
        ImageFilter::Mosaic => {
            let bs = (w.max(h) / 48).max(2);
            let mut y = 0;
            while y < h {
                let mut x = 0;
                while x < w {
                    let (x1, y1) = ((x + bs).min(w), (y + bs).min(h));
                    let mut s = [0u64; 4];
                    let mut n = 0u64;
                    for yy in y..y1 {
                        for xx in x..x1 {
                            let p = im.get_pixel(xx, yy).0;
                            for c in 0..4 {
                                s[c] += p[c] as u64;
                            }
                            n += 1;
                        }
                    }
                    let avg = [(s[0] / n.max(1)) as u8, (s[1] / n.max(1)) as u8, (s[2] / n.max(1)) as u8, (s[3] / n.max(1)) as u8];
                    for yy in y..y1 {
                        for xx in x..x1 {
                            im.put_pixel(xx, yy, image::Rgba(avg));
                        }
                    }
                    x += bs;
                }
                y += bs;
            }
        }
        ImageFilter::Relief => {
            let src = im.clone();
            for y in 0..h {
                for x in 0..w {
                    let a = src.get_pixel(x.saturating_sub(1), y.saturating_sub(1)).0;
                    let b = src.get_pixel((x + 1).min(w - 1), (y + 1).min(h - 1)).0;
                    let mid = src.get_pixel(x, y).0;
                    let d = lum([a[0], a[1], a[2]]) as f32 - lum([b[0], b[1], b[2]]) as f32;
                    let v = (128.0 + d * 1.5).round().clamp(0.0, 255.0) as u8;
                    im.put_pixel(x, y, image::Rgba([v, v, v, mid[3]]));
                }
            }
        }
        ImageFilter::PopArt => {
            for p in im.pixels_mut() {
                let l = lum([p.0[0], p.0[1], p.0[2]]) as f32;
                let mut o = [0u8; 3];
                for c in 0..3 {
                    // Sättigung erhöhen, dann auf drei Stufen
                    let v = (l + (p.0[c] as f32 - l) * 1.8).clamp(0.0, 255.0);
                    o[c] = if v < 85.0 { 20 } else if v < 170.0 { 140 } else { 250 };
                }
                p.0 = [o[0], o[1], o[2], p.0[3]];
            }
        }
        ImageFilter::Aging => {
            for (i, p) in im.pixels_mut().enumerate() {
                let [r, g, b, a] = p.0;
                let (r, g, b) = (r as f32, g as f32, b as f32);
                let tr = 0.393 * r + 0.769 * g + 0.189 * b;
                let tg = 0.349 * r + 0.686 * g + 0.168 * b;
                let tb = 0.272 * r + 0.534 * g + 0.131 * b;
                // Körnung: einfache Streuwerte aus der Pixelnummer
                let hsh = (i as u32).wrapping_mul(2654435761).rotate_left(13) >> 24;
                let grain = (hsh as f32 - 128.0) * 0.12;
                p.0 = [(tr * 0.92 + grain).clamp(0.0, 255.0) as u8, (tg * 0.92 + grain).clamp(0.0, 255.0) as u8, (tb * 0.9 + grain).clamp(0.0, 255.0) as u8, a];
            }
        }
        ImageFilter::Woodcut => {
            let b = box_blur(im, 1);
            for (p, q) in im.pixels_mut().zip(b.pixels()) {
                let l = lum([q.0[0], q.0[1], q.0[2]]);
                let dark = l < 120;
                p.0 = if dark { [0x2B, 0x1B, 0x0E, p.0[3]] } else { [0xEA, 0xDB, 0xB8, p.0[3]] };
            }
        }
        ImageFilter::Poster => {
            for p in im.pixels_mut() {
                for c in 0..3 {
                    let lvl = (p.0[c] as f32 / 255.0 * 3.0).round();
                    p.0[c] = (lvl / 3.0 * 255.0).round() as u8;
                }
            }
        }
    }
}

/// Ergebnis von [`compress`].
pub struct Compressed {
    pub bytes: Vec<u8>,
    /// Dateiendung der neuen Daten („jpg“ oder „png“).
    pub ext: &'static str,
    pub w: u32,
    pub h: u32,
}

/// Verkleinert ein Bild: längste Seite höchstens `max_px` (0 = Auflösung belassen), JPEG mit `quality` (1..=100);
/// Bilder mit Transparenz bleiben PNG (nur die Auflösung wird verkleinert). `None`, wenn das Bild unlesbar ist.
pub fn compress(bytes: &[u8], max_px: u32, quality: u8) -> Option<Compressed> {
    let im = image::load_from_memory(bytes).ok()?;
    let (w0, h0) = (im.width(), im.height());
    let im = if max_px >= 16 && w0.max(h0) > max_px {
        let k = max_px as f32 / w0.max(h0) as f32;
        im.resize(((w0 as f32 * k).round() as u32).max(1), ((h0 as f32 * k).round() as u32).max(1), image::imageops::FilterType::Triangle)
    } else {
        im
    };
    let (w, h) = (im.width(), im.height());
    let rgba = im.to_rgba8();
    let alpha = rgba.pixels().any(|p| p.0[3] < 255);
    use image::ImageEncoder;
    let mut out = Vec::new();
    if alpha {
        image::codecs::png::PngEncoder::new(&mut out).write_image(rgba.as_raw(), w, h, image::ExtendedColorType::Rgba8).ok()?;
        Some(Compressed { bytes: out, ext: "png", w, h })
    } else {
        let rgb = image::DynamicImage::ImageRgba8(rgba).to_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality.clamp(1, 100)).write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8).ok()?;
        Some(Compressed { bytes: out, ext: "jpg", w, h })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn probe() -> RgbaImage {
        let mut im = RgbaImage::new(8, 6);
        for (i, p) in im.pixels_mut().enumerate() {
            *p = Rgba([(i * 5) as u8, (255 - i * 4) as u8, 100, 255]);
        }
        im
    }

    fn png(im: &RgbaImage) -> Vec<u8> {
        use image::ImageEncoder;
        let mut v = Vec::new();
        image::codecs::png::PngEncoder::new(&mut v).write_image(im.as_raw(), im.width(), im.height(), image::ExtendedColorType::Rgba8).unwrap();
        v
    }

    #[test]
    fn unveraendert_bleibt_gleich() {
        let im = probe();
        let mut b = im.clone();
        apply(&mut b, &ImageFx::default());
        assert_eq!(im, b);
    }

    #[test]
    fn helligkeit_kontrast_gamma_und_modi() {
        let mut a = probe();
        apply(&mut a, &ImageFx { brightness: 50.0, ..Default::default() });
        assert!(a.get_pixel(0, 0).0[0] > 100, "heller");
        let mut g = probe();
        apply(&mut g, &ImageFx { mode: ImageMode::Gray, ..Default::default() });
        assert!(g.pixels().all(|p| p.0[0] == p.0[1] && p.0[1] == p.0[2]));
        let mut bw = probe();
        apply(&mut bw, &ImageFx { mode: ImageMode::BlackWhite, ..Default::default() });
        assert!(bw.pixels().all(|p| p.0[0] == 0 || p.0[0] == 255));
        let mut wm = probe();
        apply(&mut wm, &ImageFx { mode: ImageMode::Watermark, ..Default::default() });
        assert!(wm.pixels().all(|p| p.0[0] >= 160));
        let mut r = probe();
        apply(&mut r, &ImageFx { red: 100.0, blue: -100.0, ..Default::default() });
        assert!(r.pixels().all(|p| p.0[0] == 255 && p.0[2] == 0));
        let mut e = probe();
        apply(&mut e, &ImageFx { gamma: 0.0, contrast: f32::NAN, brightness: f32::INFINITY, ..Default::default() });
        assert_eq!(e.dimensions(), (8, 6), "ungültige Werte stürzen nicht ab");
    }

    #[test]
    fn alle_filter_laufen_auch_bei_winzigen_bildern() {
        for (w, h) in [(1, 1), (2, 1), (1, 7), (8, 6), (300, 3)] {
            for f in ImageFilter::ALL {
                let mut im = RgbaImage::from_pixel(w, h, Rgba([200, 100, 50, 255]));
                apply(&mut im, &ImageFx { filters: vec![f], ..Default::default() });
                assert_eq!(im.dimensions(), (w, h), "{f:?}");
            }
        }
        let mut inv = probe();
        apply(&mut inv, &ImageFx { filters: vec![ImageFilter::Invert, ImageFilter::Invert], ..Default::default() });
        assert_eq!(inv, probe(), "zweimal invertieren");
        let mut m = RgbaImage::from_pixel(4, 4, Rgba([10, 20, 30, 255]));
        apply(&mut m, &ImageFx { filters: vec![ImageFilter::Blur], ..Default::default() });
        assert_eq!(m.get_pixel(2, 2).0, [10, 20, 30, 255], "einfarbig bleibt beim Weichzeichnen");
    }

    #[test]
    fn dekodieren_mit_einstellungen_und_komprimieren() {
        let data = png(&probe());
        let pm = decode_fx(&data, &ImageFx { filters: vec![ImageFilter::Invert], ..Default::default() }).unwrap();
        assert_eq!((pm.width(), pm.height()), (8, 6));
        assert!(decode_fx(b"kein Bild", &ImageFx::default()).is_none());
        let c = compress(&data, 4, 60).unwrap();
        assert_eq!((c.ext, c.w, c.h), ("jpg", 8, 6), "unter 16 Pixel wird nicht verkleinert");
        let gross = RgbaImage::from_pixel(40, 30, Rgba([200, 100, 50, 255]));
        let c = compress(&png(&gross), 20, 60).unwrap();
        assert_eq!((c.ext, c.w, c.h), ("jpg", 20, 15));
        assert!(image::load_from_memory(&c.bytes).is_ok());
        let mut t = probe();
        t.put_pixel(0, 0, Rgba([1, 2, 3, 10]));
        let c = compress(&png(&t), 0, 60).unwrap();
        assert_eq!((c.ext, c.w), ("png", 8), "Transparenz bleibt PNG");
        assert!(compress(b"x", 10, 50).is_none());
    }
}
