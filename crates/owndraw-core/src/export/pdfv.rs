//! PDF mit Vektorinhalt (Pfade, Bilder, Transparenz) und PDF/A-2b; wahlweise mit Tags (Strukturbaum, Lesereihenfolge),
//! eingebetteten Schriften (TrueType als CIDFontType2 mit ToUnicode) und Kennwortschutz (AES-128, Standard-Sicherheit R4).

use super::vector::{dim, num, rgb, segs, Seg};
use crate::canvas::VOp;
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use image::ImageEncoder;
use tiny_skia::{Pixmap, Transform};

/// Objekt-Schreiber mit Offset-Tabelle (Index = Objektnummer − 1, 0 = noch nicht geschrieben).
struct W {
    out: Vec<u8>,
    offs: Vec<usize>,
    /// Dateischlüssel bei Verschlüsselung; `skip` = Objekt, das nicht verschlüsselt wird (/Encrypt).
    key: Option<Vec<u8>>,
    skip: usize,
}

impl W {
    fn alloc(&mut self) -> usize {
        self.offs.push(0);
        self.offs.len()
    }
    fn obj(&mut self, id: usize, body: &str) {
        self.offs[id - 1] = self.out.len();
        let body = match self.obj_key(id) {
            Some(k) => enc_strings(body, &k),
            None => body.to_string(),
        };
        self.out.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    /// Schlüssel für ein Objekt (Algorithmus 1 mit AES: MD5(Dateischlüssel, Nummer, Generation, „sAlT“)).
    fn obj_key(&self, id: usize) -> Option<Vec<u8>> {
        let k = self.key.as_ref()?;
        if id == self.skip {
            return None;
        }
        let mut h = super::pdfcrypt::Md5::new();
        h.update(k);
        h.update(&(id as u32).to_le_bytes()[..3]);
        h.update(&[0, 0]);
        h.update(b"sAlT");
        Some(h.finish()[..16.min(k.len() + 5)].to_vec())
    }
    /// Stream-Objekt; `dict` ohne << >> und ohne /Length.
    fn stream(&mut self, id: usize, dict: &str, data: &[u8], deflate: bool) {
        let z;
        let (data, filt) = if deflate {
            z = miniz_oxide::deflate::compress_to_vec_zlib(data, 6);
            (&z[..], " /Filter /FlateDecode")
        } else {
            (data, "")
        };
        let enc;
        let (data, dict) = match self.obj_key(id) {
            Some(k) => {
                enc = aes_enc(&k, data);
                (&enc[..], enc_strings(dict, &k))
            }
            None => (data, dict.to_string()),
        };
        self.offs[id - 1] = self.out.len();
        self.out.extend_from_slice(format!("{id} 0 obj\n<< {dict} /Length {}{filt} >>\nstream\n", data.len()).as_bytes());
        self.out.extend_from_slice(data);
        self.out.extend_from_slice(b"\nendstream\nendobj\n");
    }
}

/// Gemeinsamer Zustand aller Seiten (eine Ressourcen-Tabelle für Seiten und Formulare).
struct Doc {
    w: W,
    res: usize,
    alphas: BTreeSet<u8>,
    xobj: Vec<(String, usize)>,
    images: HashMap<[u8; 32], usize>,
    /// JPEG-Qualität (1–100) für Bilder ohne Transparenz; `None` = verlustfrei.
    jpeg: Option<u8>,
    /// Höchste Auflösung der Bilder in dpi; `None` = unbegrenzt.
    max_dpi: Option<u32>,
    /// Markierte Bereiche der aktuellen Seite: (erster Befehl, Ende, Rolle, MCID).
    marks: Vec<(usize, usize, String, usize)>,
    /// Befehle der aktuellen Seite, die als echter Text geschrieben werden.
    texts: HashMap<usize, PdfText>,
    /// Eingebettete Schriften: Index in `PdfOpts::fonts` → (Objekt, benutzte Glyphen mit Zeichen).
    fonts: Vec<(usize, usize, std::collections::BTreeMap<u16, char>)>,
    font_data: Vec<&'static [u8]>,
}

/// Ziel eines Links im PDF.
#[derive(Clone, Debug, PartialEq)]
pub enum PdfTarget {
    /// Webadresse oder andere URI.
    Uri(String),
    /// Stelle im Dokument: Seite (ab 0) und y (pt von oben).
    Page { page: usize, y: f32 },
}

/// Klickbare Fläche (Seitenkoordinaten in pt, Ursprung oben links).
#[derive(Clone, Debug, PartialEq)]
pub struct PdfLink {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub target: PdfTarget,
}

/// Kommentar als Anmerkung (Sprechblase) im PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfNote {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub author: String,
    pub text: String,
}

/// Eintrag der Lesezeichen-Gliederung; `level` ab 1.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfOutline {
    pub level: u8,
    pub title: String,
    pub page: usize,
    pub y: f32,
}

/// Formularfeld im PDF.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfField {
    pub page: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub name: String,
    pub value: String,
    /// Kontrollkästchen statt Textfeld.
    pub check: bool,
}

/// Ansicht beim Öffnen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PdfZoom {
    #[default]
    Standard,
    /// Ganze Seite.
    FitPage,
    /// Seitenbreite.
    FitWidth,
    /// Fester Maßstab in Prozent.
    Percent(f32),
}

/// Seitenanordnung beim Öffnen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PdfLayout {
    #[default]
    Standard,
    Single,
    Continuous,
    /// Zwei Spalten, erste Seite links.
    TwoLeft,
    /// Zwei Spalten, erste Seite rechts (wie ein Buch).
    TwoRight,
}

/// Zusätze für [`pdf_ex`].
#[derive(Clone, Debug, Default)]
pub struct PdfOpts {
    pub outline: Vec<PdfOutline>,
    pub links: Vec<PdfLink>,
    pub notes: Vec<PdfNote>,
    pub fields: Vec<PdfField>,
    /// Seite (ab 0), die beim Öffnen gezeigt wird.
    pub first_page: usize,
    pub zoom: PdfZoom,
    pub layout: PdfLayout,
    /// Lesezeichen-Leiste beim Öffnen zeigen (nur mit Gliederung).
    pub show_outline: bool,
    /// Fenster an die Seite anpassen, Titel in der Titelleiste.
    pub fit_window: bool,
    /// JPEG-Qualität 1–100 (0 = verlustfrei).
    pub jpeg: u8,
    /// Höchste Bildauflösung in dpi (0 = unbegrenzt).
    pub max_dpi: u32,
    /// Sprache des Dokuments („de-DE“); leer = nicht angegeben.
    pub lang: String,
    /// Tagged PDF: Strukturelemente in Lesereihenfolge und die markierten Befehlsbereiche.
    pub structs: Vec<PdfStruct>,
    pub marks: Vec<PdfMark>,
    /// Text mit eingebetteten Schriften statt Umrissen; `fonts` = TrueType-Daten.
    pub texts: Vec<PdfText>,
    pub fonts: Vec<&'static [u8]>,
    /// Kennwortschutz (nicht zusammen mit PDF/A).
    pub crypt: Option<PdfCrypt>,
}

/// Strukturelement (Tagged PDF): Rolle („P“, „H1“ … „H6“, „Table“, „TR“, „TD“, „TH“, „Figure“, „L“, „LI“ …).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfStruct {
    pub role: String,
    /// Ersatztext (Bilder).
    pub alt: String,
    /// Übergeordnetes Element (Index); `None` = unter dem Dokument.
    pub parent: Option<usize>,
}

/// Markierter Inhalt: die Befehle `start..end` der Seite `page` gehören zum Element `elem`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfMark {
    pub page: usize,
    pub start: usize,
    pub end: usize,
    pub elem: usize,
}

/// Text, der statt des Umrisses (`VOp::Fill` mit Index `op` auf Seite `page`) mit eingebetteter Schrift erscheint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfText {
    pub page: usize,
    pub op: usize,
    /// Index in [`PdfOpts::fonts`].
    pub font: usize,
    pub size: f32,
    /// Horizontale Skalierung (1 = normal).
    pub sx: f32,
    pub color: u32,
    /// Grundlinie (pt von oben).
    pub base: f32,
    /// Zeichen mit x-Position.
    pub chars: Vec<(char, f32)>,
}

/// Kennwortschutz: Öffnen-Kennwort (leer = jeder darf öffnen), Rechte-Kennwort und erlaubte Aktionen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PdfCrypt {
    pub user: String,
    pub owner: String,
    pub print: bool,
    pub copy: bool,
    pub modify: bool,
    pub annotate: bool,
}

impl PdfCrypt {
    /// /P-Wert (PDF 1.7, Tabelle 22): Bits 3 Drucken, 4 Ändern, 5 Kopieren, 6 Anmerkungen, 9–12 wie gewährt.
    pub fn perms(&self) -> i32 {
        let mut p: u32 = 0xFFFF_F0C0;
        if self.print {
            p |= 1 << 2 | 1 << 11;
        }
        if self.modify {
            p |= 1 << 3 | 1 << 10;
        }
        if self.copy {
            p |= 1 << 4 | 1 << 9;
        }
        if self.annotate {
            p |= 1 << 5 | 1 << 8;
        }
        p as i32
    }
}

/// AES-128-CBC mit zufälligem Startvektor vor den Daten (PKCS#7).
fn aes_enc(key: &[u8], data: &[u8]) -> Vec<u8> {
    use super::pdfcrypt as crypt;
    let iv = crypt::random_bytes(16);
    let mut out = iv.clone();
    out.extend(crypt::aes_cbc_encrypt(key, &iv, &crypt::pad_pkcs7(data, 16)).unwrap_or_default());
    out
}

/// Verschlüsselt alle Zeichenketten (`(…)` und `<…>`) eines Objekttexts; sie werden als Hex geschrieben.
fn enc_strings(body: &str, key: &[u8]) -> String {
    let b = body.as_bytes();
    let mut o = String::with_capacity(body.len() + 32);
    let mut i = 0;
    let hexs = |v: &[u8]| -> String { v.iter().map(|x| format!("{x:02X}")).collect() };
    while i < b.len() {
        match b[i] {
            b'(' => {
                let mut depth = 1;
                let mut raw = Vec::new();
                i += 1;
                while i < b.len() && depth > 0 {
                    let c = b[i];
                    match c {
                        b'\\' if i + 1 < b.len() => {
                            i += 1;
                            match b[i] {
                                b'n' => raw.push(b'\n'),
                                b'r' => raw.push(b'\r'),
                                b't' => raw.push(b'\t'),
                                b'b' => raw.push(8),
                                b'f' => raw.push(12),
                                b'\r' | b'\n' => {}
                                d @ b'0'..=b'7' => {
                                    let mut v = (d - b'0') as u32;
                                    for _ in 0..2 {
                                        if i + 1 < b.len() && (b'0'..=b'7').contains(&b[i + 1]) {
                                            i += 1;
                                            v = v * 8 + (b[i] - b'0') as u32;
                                        }
                                    }
                                    raw.push(v as u8);
                                }
                                x => raw.push(x),
                            }
                        }
                        b'(' => {
                            depth += 1;
                            raw.push(c);
                        }
                        b')' => {
                            depth -= 1;
                            if depth > 0 {
                                raw.push(c);
                            }
                        }
                        _ => raw.push(c),
                    }
                    i += 1;
                }
                o.push('<');
                o.push_str(&hexs(&aes_enc(key, &raw)));
                o.push('>');
            }
            b'<' if b.get(i + 1) == Some(&b'<') => {
                o.push_str("<<");
                i += 2;
            }
            b'<' => {
                let end = body[i + 1..].find('>').map(|e| i + 1 + e).unwrap_or(b.len());
                let hx: Vec<u8> = body[i + 1..end].bytes().filter(u8::is_ascii_hexdigit).collect();
                let mut raw = Vec::with_capacity(hx.len() / 2 + 1);
                for ch in hx.chunks(2) {
                    let hi = (ch[0] as char).to_digit(16).unwrap_or(0) as u8;
                    let lo = ch.get(1).and_then(|c| (*c as char).to_digit(16)).unwrap_or(0) as u8;
                    raw.push(hi * 16 + lo);
                }
                o.push('<');
                o.push_str(&hexs(&aes_enc(key, &raw)));
                o.push('>');
                i = end + 1;
            }
            _ => {
                // Mehrbyte-UTF-8 unverändert übernehmen
                let ch = body[i..].chars().next().unwrap_or(' ');
                o.push(ch);
                i += ch.len_utf8().max(1);
            }
        }
    }
    o
}

/// /O-Wert (Algorithmus 3, R 3/4) für Eigentümer- und Benutzerkennwort.
fn owner_value(owner: &[u8], user: &[u8]) -> Vec<u8> {
    use super::pdfcrypt as crypt;
    use super::pdfcrypt::pad_pw;
    let own = if owner.is_empty() { user } else { owner };
    let mut k = crypt::md5(&pad_pw(own)).to_vec();
    for _ in 0..50 {
        k = crypt::md5(&k).to_vec();
    }
    let mut x = crypt::rc4(&k, &pad_pw(user));
    for i in 1..=19u8 {
        let kk: Vec<u8> = k.iter().map(|b| b ^ i).collect();
        x = crypt::rc4(&kk, &x);
    }
    x
}

/// Liest eine TrueType-Schrift für die Einbettung: (Einheiten je Geviert, Box, Oberlänge, Unterlänge, Versalhöhe, kursiv?).
fn face_info(data: &[u8]) -> Option<(f32, [i16; 4], i16, i16, i16, f32)> {
    let f = ttf_parser::Face::parse(data, 0).ok()?;
    let b = f.global_bounding_box();
    Some((f.units_per_em() as f32, [b.x_min, b.y_min, b.x_max, b.y_max], f.ascender(), f.descender(), f.capital_height().unwrap_or(f.ascender()), f.italic_angle()))
}

fn glyph_of(data: &[u8], ch: char) -> Option<(u16, u16)> {
    let f = ttf_parser::Face::parse(data, 0).ok()?;
    let g = f.glyph_index(ch)?;
    Some((g.0, f.glyph_hor_advance(g).unwrap_or(0)))
}

fn n3(v: f32) -> String {
    num(v, 3)
}

fn path_ops(o: &mut String, s: &[Seg]) {
    for g in s {
        let _ = match *g {
            Seg::M(x, y) => writeln!(o, "{} {} m", n3(x), n3(y)),
            Seg::L(x, y) => writeln!(o, "{} {} l", n3(x), n3(y)),
            Seg::C(c) => writeln!(o, "{} {} {} {} {} {} c", n3(c[0]), n3(c[1]), n3(c[2]), n3(c[3]), n3(c[4]), n3(c[5])),
            Seg::Z => writeln!(o, "h"),
        };
    }
}

fn color(c: u32) -> String {
    let (r, g, b) = rgb(c);
    let f = |v: u8| num(v as f32 / 255.0, 3);
    format!("{} {} {}", f(r), f(g), f(b))
}

impl Doc {
    /// ExtGState-Name für Deckkraft a (setzt /ca und /CA).
    fn gs(&mut self, a: u8) -> String {
        self.alphas.insert(a);
        format!("/GA{a} gs")
    }

    /// Bild-XObject (RGB + SMask bei Transparenz), gleiche Bilder nur einmal.
    fn image(&mut self, pm: &Pixmap) -> usize {
        let key: [u8; 32] = {
            let mut h = Sha256::new();
            h.update(pm.width().to_le_bytes());
            h.update(pm.height().to_le_bytes());
            h.update(pm.data());
            h.finalize().into()
        };
        if let Some(&id) = self.images.get(&key) {
            return id;
        }
        let (iw, ih) = (pm.width(), pm.height());
        let mut rgbv = Vec::with_capacity(iw as usize * ih as usize * 3);
        let mut av = Vec::with_capacity(iw as usize * ih as usize);
        for p in pm.data().chunks_exact(4) {
            let a = p[3];
            for &c in &p[..3] {
                // demultiplizieren
                rgbv.push(if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 });
            }
            av.push(a);
        }
        let smask = if av.iter().any(|&a| a != 255) {
            let id = self.w.alloc();
            self.w.stream(id, &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceGray /BitsPerComponent 8"), &av, true);
            format!(" /SMask {id} 0 R")
        } else {
            String::new()
        };
        let id = self.w.alloc();
        let jpg = match self.jpeg {
            Some(q) if smask.is_empty() => jpeg_bytes(&rgbv, iw, ih, q),
            _ => None,
        };
        match jpg {
            Some(j) => self.w.stream(id, &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode"), &j, false),
            None => self.w.stream(id, &format!("/Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask}"), &rgbv, true),
        }
        self.xobj.push((format!("Im{id}"), id));
        self.images.insert(key, id);
        id
    }

    /// Inhaltsstrom einer Seite (ohne y-Umkehr); Gruppen werden zu Form-XObjects.
    fn content(&mut self, ops: &[VOp], w: f32, h: f32) -> String {
        // Puffer-Stapel: neuer Puffer je Gruppe; Rahmen: None = Save, Some(a) = Gruppe
        let mut bufs: Vec<String> = vec![String::new()];
        let mut frames: Vec<Option<u8>> = Vec::new();
        let close = |d: &mut Doc, bufs: &mut Vec<String>, f: Option<u8>| match f {
            None => bufs.last_mut().unwrap().push_str("Q\n"),
            Some(a) => {
                let body = bufs.pop().unwrap_or_default();
                let id = d.w.alloc();
                d.w.stream(
                    id,
                    &format!("/Type /XObject /Subtype /Form /BBox [0 0 {} {}] /Group << /S /Transparency /CS /DeviceRGB >> /Resources {} 0 R", n3(w), n3(h), d.res),
                    body.as_bytes(),
                    true,
                );
                d.xobj.push((format!("Fm{id}"), id));
                let gs = d.gs(a);
                let _ = writeln!(bufs.last_mut().unwrap(), "q {gs} /Fm{id} Do Q");
            }
        };
        let marks = std::mem::take(&mut self.marks);
        let mut mi = 0usize;
        let mut open_end: Option<usize> = None;
        for (oi, op) in ops.iter().enumerate() {
            if open_end.is_none() && frames.is_empty() {
                while mi < marks.len() && marks[mi].0 < oi {
                    mi += 1;
                }
                if let Some((_, e, role, mcid)) = marks.get(mi).filter(|m| m.0 == oi) {
                    let _ = writeln!(bufs.last_mut().unwrap(), "/{role} <</MCID {mcid}>> BDC");
                    open_end = Some(*e);
                    mi += 1;
                }
            }
            self.op(op, oi, &mut bufs, &mut frames, &close, w, h);
            if open_end == Some(oi + 1) && frames.is_empty() {
                bufs.last_mut().unwrap().push_str("EMC\n");
                open_end = None;
            }
        }
        if open_end.is_some() {
            while let Some(f) = frames.pop() {
                close(self, &mut bufs, f);
            }
            bufs.last_mut().unwrap().push_str("EMC\n");
        }
        while let Some(f) = frames.pop() {
            close(self, &mut bufs, f);
        }
        bufs.pop().unwrap_or_default()
    }

    /// Schreibt eingebetteten Text statt eines Umrisses; `false` = geht nicht (dann bleibt der Umriss).
    fn text_op(&mut self, o: &mut String, t: &PdfText) -> bool {
        let Some(data) = self.font_data.get(t.font).copied() else { return false };
        let mut glyphs = Vec::with_capacity(t.chars.len());
        for &(ch, x) in &t.chars {
            if ch.is_whitespace() || ch.is_control() {
                continue;
            }
            match glyph_of(data, ch) {
                Some((g, _)) if g != 0 => glyphs.push((g, ch, x)),
                _ => return false,
            }
        }
        if !t.size.is_finite() || t.size <= 0.0 || !t.base.is_finite() {
            return false;
        }
        let slot = match self.fonts.iter().position(|f| f.0 == t.font) {
            Some(i) => i,
            None => {
                let id = self.w.alloc();
                self.fonts.push((t.font, id, Default::default()));
                self.fonts.len() - 1
            }
        };
        for &(g, ch, _) in &glyphs {
            self.fonts[slot].2.entry(g).or_insert(ch);
        }
        let a = (t.color >> 24) as u8;
        let gs = if a != 255 { format!(" {}", self.gs(a)) } else { String::new() };
        let sx = if t.sx.is_finite() && t.sx > 0.0 { t.sx } else { 1.0 };
        let _ = writeln!(o, "q{gs} {} rg BT /EF{} {} Tf", color(t.color), t.font, n3(t.size));
        for (g, _, x) in glyphs {
            if x.is_finite() {
                let _ = writeln!(o, "{} 0 0 -1 {} {} Tm <{g:04X}> Tj", num(sx, 4), n3(x), n3(t.base));
            }
        }
        o.push_str("ET Q\n");
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn op(&mut self, op: &VOp, oi: usize, bufs: &mut Vec<String>, frames: &mut Vec<Option<u8>>, close: &dyn Fn(&mut Doc, &mut Vec<String>, Option<u8>), w: f32, h: f32) {
        let _ = (w, h);
        {
            match op {
                VOp::Fill(p, c) => {
                    if let Some(t) = self.texts.remove(&oi) {
                        let mut s = String::new();
                        if self.text_op(&mut s, &t) {
                            bufs.last_mut().unwrap().push_str(&s);
                            return;
                        }
                    }
                    let s = segs(p);
                    if s.is_empty() || c >> 24 == 0 {
                        return;
                    }
                    let a = (c >> 24) as u8;
                    let gs = if a != 255 { format!(" {}", self.gs(a)) } else { String::new() };
                    let o = bufs.last_mut().unwrap();
                    let _ = writeln!(o, "q{gs} {} rg", color(*c));
                    path_ops(o, &s);
                    o.push_str("f Q\n");
                }
                VOp::Stroke { path, color: c, width, round_cap, dash } => {
                    let s = segs(path);
                    if s.is_empty() || c >> 24 == 0 {
                        return;
                    }
                    let a = (c >> 24) as u8;
                    let gs = if a != 255 { format!(" {}", self.gs(a)) } else { String::new() };
                    let o = bufs.last_mut().unwrap();
                    let d = match dash {
                        Some((x, y)) if *x > 0.0 || *y > 0.0 => format!("[{} {}] 0 d", n3(x.max(0.0)), n3(y.max(0.0))),
                        _ => "[] 0 d".into(),
                    };
                    let _ = writeln!(o, "q{gs} {} RG {} w {} J 1 j {d}", color(*c), n3(width.max(0.0)), if *round_cap { 1 } else { 0 });
                    path_ops(o, &s);
                    o.push_str("S Q\n");
                }
                VOp::Image(pm, m) => {
                    if ![m.sx, m.kx, m.ky, m.sy, m.tx, m.ty].iter().all(|v| v.is_finite()) {
                        return;
                    }
                    let (iw, ih) = (pm.width() as f32, pm.height() as f32);
                    let small;
                    let pm = match self.max_dpi.and_then(|d| reduce(pm, m, d)) {
                        Some(p) => {
                            small = p;
                            &small
                        }
                        None => pm,
                    };
                    let id = self.image(pm);
                    // Einheitsquadrat (y nach oben) → Bildpixel → Ausgaberaum (Maße des Originals; verkleinerte Bilder füllen dasselbe Quadrat)
                    let mm = Transform::from_row(m.sx * iw, m.ky * iw, -m.kx * ih, -m.sy * ih, m.kx * ih + m.tx, m.sy * ih + m.ty);
                    let n = |v: f32| num(v, 5);
                    let _ = writeln!(bufs.last_mut().unwrap(), "q {} {} {} {} {} {} cm /Im{id} Do Q", n(mm.sx), n(mm.ky), n(mm.kx), n(mm.sy), n(mm.tx), n(mm.ty));
                }
                VOp::Save => {
                    bufs.last_mut().unwrap().push_str("q\n");
                    frames.push(None);
                }
                VOp::Group(a) => {
                    frames.push(Some(*a));
                    bufs.push(String::new());
                }
                VOp::Restore => {
                    if let Some(f) = frames.pop() {
                        close(self, bufs, f);
                    }
                }
                VOp::Clip(p) => {
                    let s = segs(p);
                    let o = bufs.last_mut().unwrap();
                    if s.is_empty() {
                        o.push_str("0 0 0 0 re\n");
                    } else {
                        path_ops(o, &s);
                    }
                    o.push_str("W n\n");
                }
            }
        }
    }
}


/// JPEG aus RGB-Bytes (Qualität 1–100); `None` bei Fehlern.
fn jpeg_bytes(rgb: &[u8], w: u32, h: u32, q: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, q.clamp(1, 100));
    enc.write_image(rgb, w, h, image::ExtendedColorType::Rgb8).ok()?;
    Some(out)
}

/// Verkleinert ein Bild, wenn es bei der gezeigten Größe mehr als `max_dpi` hätte.
fn reduce(pm: &Pixmap, m: &Transform, max_dpi: u32) -> Option<Pixmap> {
    if max_dpi == 0 {
        return None;
    }
    let (iw, ih) = (pm.width() as f32, pm.height() as f32);
    let wpt = (m.sx * iw).hypot(m.ky * iw);
    let hpt = (m.kx * ih).hypot(m.sy * ih);
    if !(wpt.is_finite() && hpt.is_finite()) || wpt < 0.5 || hpt < 0.5 {
        return None;
    }
    let dpi = (iw / wpt * 72.0).max(ih / hpt * 72.0);
    if dpi <= max_dpi as f32 * 1.05 {
        return None;
    }
    let k = max_dpi as f32 / dpi;
    let (nw, nh) = (((iw * k).round() as u32).max(1), ((ih * k).round() as u32).max(1));
    let src = image::RgbaImage::from_raw(pm.width(), pm.height(), pm.data().to_vec())?;
    let r = image::imageops::resize(&src, nw, nh, image::imageops::FilterType::Triangle);
    Pixmap::from_vec(r.into_raw(), tiny_skia::IntSize::from_wh(nw, nh)?)
}

/// PDF-Textstring: ASCII als Literal, sonst UTF-16BE mit BOM.
fn pdf_text(s: &str) -> String {
    if s.chars().all(|c| (' '..='~').contains(&c)) {
        let mut o = String::from("(");
        for c in s.chars() {
            if matches!(c, '(' | ')' | '\\') {
                o.push('\\');
            }
            o.push(c);
        }
        o.push(')');
        o
    } else {
        let mut o = String::from("<FEFF");
        for u in s.encode_utf16() {
            let _ = write!(o, "{u:04X}");
        }
        o.push('>');
        o
    }
}

fn xml_esc(s: &str) -> String {
    s.chars()
        .filter(|&c| c == '\t' || c == '\n' || c >= ' ')
        .map(|c| match c {
            '&' => "&amp;".into(),
            '<' => "&lt;".into(),
            '>' => "&gt;".into(),
            '"' => "&quot;".into(),
            c => c.to_string(),
        })
        .collect()
}

/// Minimales sRGB-ICC-Profil (v2, mntr, RGB → XYZ, Gamma 2,2).
pub(crate) fn srgb_icc() -> Vec<u8> {
    let s15 = |v: f64| ((v * 65536.0).round() as i32).to_be_bytes();
    let xyz = |x: f64, y: f64, z: f64| {
        let mut d = b"XYZ \0\0\0\0".to_vec();
        for v in [x, y, z] {
            d.extend_from_slice(&s15(v));
        }
        d
    };
    let mut desc = b"desc\0\0\0\0".to_vec();
    let name = b"sRGB (OwnDraw)\0";
    desc.extend_from_slice(&(name.len() as u32).to_be_bytes());
    desc.extend_from_slice(name);
    desc.extend_from_slice(&[0; 4 + 4 + 2 + 1 + 67]); // Unicode- und ScriptCode-Teil leer
    let mut cprt = b"text\0\0\0\0".to_vec();
    cprt.extend_from_slice(b"No copyright, use freely\0");
    let mut trc = b"curv\0\0\0\0".to_vec();
    trc.extend_from_slice(&1u32.to_be_bytes());
    trc.extend_from_slice(&0x0233u16.to_be_bytes()); // u8Fixed8: 2,2
    let tags: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"desc", desc),
        (b"cprt", cprt),
        (b"wtpt", xyz(0.9642, 1.0, 0.8249)),
        (b"rXYZ", xyz(0.4361, 0.2225, 0.0139)),
        (b"gXYZ", xyz(0.3851, 0.7169, 0.0971)),
        (b"bXYZ", xyz(0.1431, 0.0606, 0.7141)),
        (b"rTRC", trc),
    ];
    // gTRC/bTRC teilen sich die Daten von rTRC
    let ntag = tags.len() + 2;
    let mut data: Vec<u8> = Vec::new();
    let mut table: Vec<u8> = (ntag as u32).to_be_bytes().to_vec();
    let base = 128 + 4 + 12 * ntag;
    let mut trc_at = (0, 0);
    for (sig, d) in &tags {
        let off = base + data.len();
        table.extend_from_slice(*sig);
        table.extend_from_slice(&(off as u32).to_be_bytes());
        table.extend_from_slice(&(d.len() as u32).to_be_bytes());
        if *sig == b"rTRC" {
            trc_at = (off, d.len());
        }
        data.extend_from_slice(d);
        while !data.len().is_multiple_of(4) {
            data.push(0);
        }
    }
    for sig in [b"gTRC", b"bTRC"] {
        table.extend_from_slice(sig);
        table.extend_from_slice(&(trc_at.0 as u32).to_be_bytes());
        table.extend_from_slice(&(trc_at.1 as u32).to_be_bytes());
    }
    let size = base + data.len();
    let mut p: Vec<u8> = Vec::with_capacity(size);
    p.extend_from_slice(&(size as u32).to_be_bytes());
    p.extend_from_slice(&[0; 4]); // CMM
    p.extend_from_slice(&0x0210_0000u32.to_be_bytes());
    p.extend_from_slice(b"mntrRGB XYZ ");
    for v in [2024u16, 1, 1, 0, 0, 0] {
        p.extend_from_slice(&v.to_be_bytes());
    }
    p.extend_from_slice(b"acsp");
    p.extend_from_slice(&[0; 4 + 4 + 4 + 4 + 8 + 4]); // Plattform, Flags, Hersteller, Modell, Attribute, Intent
    for v in [0.9642, 1.0, 0.8249] {
        p.extend_from_slice(&s15(v));
    }
    p.extend_from_slice(&[0; 4 + 16 + 28]); // Ersteller, ID, reserviert
    debug_assert_eq!(p.len(), 128);
    p.extend_from_slice(&table);
    p.extend_from_slice(&data);
    p
}

/// Mehrseitiges PDF; jede Seite (ops, w, h) mit Größe w × h Punkt. `pdfa` = PDF/A-2b (XMP, sRGB-OutputIntent).
pub fn pdf(pages: &[(Vec<VOp>, f32, f32)], pdfa: bool, title: &str) -> Vec<u8> {
    pdf_ex(pages, pdfa, title, &PdfOpts::default())
}

/// Linke Maske für einen Kreis der Gliederung: Baum aus den flachen Einträgen (Ebene → Eltern).
fn outline_tree(items: &[PdfOutline]) -> (Vec<Option<usize>>, Vec<Vec<usize>>, Vec<usize>) {
    let mut parent = vec![None; items.len()];
    let mut kids: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    let mut top = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        while stack.last().is_some_and(|&j| items[j].level >= it.level) {
            stack.pop();
        }
        match stack.last() {
            Some(&p) => {
                parent[i] = Some(p);
                kids[p].push(i);
            }
            None => top.push(i),
        }
        stack.push(i);
    }
    (parent, kids, top)
}

/// Wie [`pdf`], aber mit Lesezeichen, Links, Anmerkungen, Formularfeldern, Öffnen-Einstellungen und Bildoptionen.
pub fn pdf_ex(pages: &[(Vec<VOp>, f32, f32)], pdfa: bool, title: &str, opts: &PdfOpts) -> Vec<u8> {
    let mut w = W { out: Vec::new(), offs: Vec::new(), key: None, skip: 0 };
    w.out.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
    let (cat, tree, res) = (w.alloc(), w.alloc(), w.alloc());
    // Verschlüsselung (nicht mit PDF/A): Datei-ID vorab, Schlüssel nach Algorithmus 2
    let crypt = opts.crypt.as_ref().filter(|_| !pdfa);
    let mut enc_dict: Option<(usize, String)> = None;
    let mut file_id: Option<String> = None;
    if let Some(c) = crypt {
        use super::pdfcrypt::{file_key, u_value};
        let id0 = super::pdfcrypt::random_bytes(16);
        let o = owner_value(c.owner.as_bytes(), c.user.as_bytes());
        let p = c.perms();
        let key = file_key(c.user.as_bytes(), &o, p, &id0, 4, 16, true);
        let u = u_value(&key, &id0, 4);
        let hx = |v: &[u8]| -> String { v.iter().map(|b| format!("{b:02X}")).collect() };
        let eid = w.alloc();
        w.skip = eid;
        enc_dict = Some((
            eid,
            format!("<< /Filter /Standard /V 4 /R 4 /Length 128 /CF << /StdCF << /AuthEvent /DocOpen /CFM /AESV2 /Length 16 >> >> /StmF /StdCF /StrF /StdCF /O <{}> /U <{}> /P {p} /EncryptMetadata true >>", hx(&o), hx(&u)),
        ));
        file_id = Some(hx(&id0));
        w.key = Some(key);
    }
    let jpeg = (opts.jpeg > 0).then_some(opts.jpeg.min(100));
    let max_dpi = (opts.max_dpi > 0).then_some(opts.max_dpi);
    let mut d = Doc { w, res, alphas: BTreeSet::new(), xobj: Vec::new(), images: HashMap::new(), jpeg, max_dpi, marks: Vec::new(), texts: HashMap::new(), fonts: Vec::new(), font_data: opts.fonts.clone() };
    // Tagged PDF: gültige Markierungen je Seite (nicht überlappend, nicht quer zu q/Q oder Gruppen)
    let tagged = !opts.structs.is_empty();
    let mut page_marks: Vec<Vec<(usize, usize, usize)>> = vec![Vec::new(); pages.len().max(1)];
    for m in opts.marks.iter().filter(|m| m.elem < opts.structs.len() && m.start < m.end) {
        if let Some(v) = page_marks.get_mut(m.page) {
            v.push((m.start, m.end, m.elem));
        }
    }
    for (pi, v) in page_marks.iter_mut().enumerate() {
        v.sort();
        let ops: &[VOp] = pages.get(pi).map(|p| &p.0[..]).unwrap_or(&[]);
        // Schachtelungstiefe vor jedem Befehl
        let mut depth = Vec::with_capacity(ops.len() + 1);
        let mut dd = 0i32;
        for op in ops {
            depth.push(dd);
            match op {
                VOp::Save | VOp::Group(_) => dd += 1,
                VOp::Restore => dd = (dd - 1).max(0),
                _ => {}
            }
        }
        depth.push(dd);
        let mut last_end = 0;
        v.retain(|&(a, b, _)| {
            let ok = a >= last_end && b <= ops.len() && depth[a] == 0 && depth[b] == 0 && depth[a..b].iter().all(|&x| x >= 0);
            if ok {
                last_end = b;
            }
            ok
        });
    }
    // MCID je Seite → Element
    let mut mcids: Vec<Vec<usize>> = vec![Vec::new(); page_marks.len()];
    let leer: [(Vec<VOp>, f32, f32); 1] = [(Vec::new(), 595.0, 842.0)];
    let pages = if pages.is_empty() { &leer[..] } else { pages };
    // Seitenobjekte vorab, damit Links und Gliederung auf spätere Seiten zeigen können
    let pids: Vec<usize> = pages.iter().map(|_| d.w.alloc()).collect();
    let sizes: Vec<(f32, f32)> = pages.iter().map(|(_, pw, ph)| (dim(*pw), dim(*ph))).collect();
    let mut helv = 0usize;
    let mut field_ids: Vec<usize> = Vec::new();
    let mut kids = Vec::new();
    for (pi, (ops, _, _)) in pages.iter().enumerate() {
        let (pw, ph) = sizes[pi];
        if tagged {
            d.marks = page_marks.get(pi).map(|v| v.iter().enumerate().map(|(n, &(a, b, e))| (a, b, opts.structs[e].role.clone(), n)).collect()).unwrap_or_default();
            if let Some(m) = mcids.get_mut(pi) {
                *m = page_marks[pi].iter().map(|x| x.2).collect();
            }
        }
        d.texts = opts.texts.iter().filter(|t| t.page == pi).map(|t| (t.op, t.clone())).collect();
        let body = d.content(ops, pw, ph);
        let c = format!("1 0 0 -1 0 {} cm\n{body}", n3(ph));
        let cid = d.w.alloc();
        d.w.stream(cid, "", c.as_bytes(), true);
        let pid = pids[pi];
        let mut annots: Vec<String> = Vec::new();
        let rect = |x: f32, y: f32, rw: f32, rh: f32| format!("[{} {} {} {}]", n3(x), n3(ph - y - rh), n3(x + rw), n3(ph - y));
        for l in opts.links.iter().filter(|l| l.page == pi) {
            let dest = match &l.target {
                PdfTarget::Uri(u) => format!("/A << /S /URI /URI {} >>", pdf_text_ascii(u)),
                PdfTarget::Page { page, y } => match pids.get(*page) {
                    Some(t) => {
                        let ty = sizes.get(*page).map(|s| s.1).unwrap_or(842.0);
                        format!("/Dest [{t} 0 R /XYZ 0 {} null]", n3((ty - y).clamp(0.0, ty)))
                    }
                    None => continue,
                },
            };
            let id = d.w.alloc();
            d.w.obj(id, &format!("<< /Type /Annot /Subtype /Link /Rect {} /Border [0 0 0] {dest} >>", rect(l.x, l.y, l.w.max(0.5), l.h.max(0.5))));
            annots.push(format!("{id} 0 R"));
        }
        for n in opts.notes.iter().filter(|n| n.page == pi) {
            let id = d.w.alloc();
            d.w.obj(id, &format!("<< /Type /Annot /Subtype /Text /Rect {} /Contents {} /T {} /Name /Comment /F 28 /C [1 0.85 0.2] >>", rect(n.x, n.y, 16.0, 16.0), pdf_text(&n.text), pdf_text(&n.author)));
            annots.push(format!("{id} 0 R"));
        }
        for f in opts.fields.iter().filter(|f| f.page == pi) {
            if helv == 0 {
                helv = d.w.alloc();
                d.w.obj(helv, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
            }
            let id = d.w.alloc();
            let r = rect(f.x, f.y, f.w.max(4.0), f.h.max(4.0));
            if f.check {
                let on = if f.value == "1" { "/Yes" } else { "/Off" };
                d.w.obj(id, &format!("<< /Type /Annot /Subtype /Widget /FT /Btn /T {} /Rect {r} /F 4 /V {on} /AS {on} /MK << /CA (4) >> /DA (/Helv 0 Tf 0 g) /BS << /W 1 /S /S >> >>", pdf_text(&f.name)));
            } else {
                d.w.obj(id, &format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T {} /Rect {r} /F 4 /V {} /DA (/Helv 10 Tf 0 g) /BS << /W 1 /S /S >> >>", pdf_text(&f.name), pdf_text(&f.value)));
            }
            annots.push(format!("{id} 0 R"));
            field_ids.push(id);
        }
        let an = if annots.is_empty() { String::new() } else { format!(" /Annots [{}]", annots.join(" ")) };
        d.w.obj(
            pid,
            &format!(
                "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 {} {}] /Resources {res} 0 R /Contents {cid} 0 R /Group << /S /Transparency /CS /DeviceRGB >>{an}{} >>",
                n3(pw),
                n3(ph),
                if tagged { format!(" /StructParents {pi} /Tabs /S") } else { String::new() }
            ),
        );
        kids.push(format!("{pid} 0 R"));
    }
    // Ressourcen
    let mut r = String::from("<< /ProcSet [/PDF /ImageC /ImageB]");
    if !d.alphas.is_empty() {
        r.push_str(" /ExtGState <<");
        for a in &d.alphas {
            let v = num(*a as f32 / 255.0, 4);
            let _ = write!(r, " /GA{a} << /Type /ExtGState /ca {v} /CA {v} >>");
        }
        r.push_str(" >>");
    }
    // Eingebettete Schriften
    let fonts = std::mem::take(&mut d.fonts);
    if !fonts.is_empty() {
        r.push_str(" /Font <<");
        for (fi, id, glyphs) in &fonts {
            let _ = write!(r, " /EF{fi} {id} 0 R");
            let data = d.font_data[*fi];
            let Some((upem, bb, asc, desc, cap, ital)) = face_info(data) else { continue };
            let k = 1000.0 / upem.max(1.0);
            let sc = |v: i16| format!("{}", (v as f32 * k).round() as i32);
            let name = format!("OwnDrawFont{fi}");
            let (cid, fd, ff, tu) = (d.w.alloc(), d.w.alloc(), d.w.alloc(), d.w.alloc());
            d.w.stream(ff, &format!("/Length1 {}", data.len()), data, true);
            let flags = 32 | if ital.abs() > 0.1 { 64 } else { 0 };
            d.w.obj(
                fd,
                &format!(
                    "<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {} /StemV 80 /FontFile2 {ff} 0 R >>",
                    sc(bb[0]),
                    sc(bb[1]),
                    sc(bb[2]),
                    sc(bb[3]),
                    num(ital, 2),
                    sc(asc),
                    sc(desc),
                    sc(cap)
                ),
            );
            let mut wa = String::new();
            for (&g, &ch) in glyphs {
                let adv = glyph_of(data, ch).map(|x| x.1).unwrap_or(0);
                let _ = write!(wa, " {g} [{}]", (adv as f32 * k).round() as i32);
            }
            d.w.obj(cid, &format!("<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {fd} 0 R /DW 0 /W [{wa} ] /CIDToGIDMap /Identity >>"));
            let mut cm = String::from("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n");
            let all: Vec<(&u16, &char)> = glyphs.iter().collect();
            for chunk in all.chunks(100) {
                let _ = writeln!(cm, "{} beginbfchar", chunk.len());
                for (g, ch) in chunk {
                    let u: String = ch.encode_utf16(&mut [0u16; 2]).iter().map(|x| format!("{x:04X}")).collect();
                    let _ = writeln!(cm, "<{:04X}> <{u}>", g);
                }
                cm.push_str("endbfchar\n");
            }
            cm.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
            d.w.stream(tu, "", cm.as_bytes(), true);
            d.w.obj(*id, &format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{cid} 0 R] /ToUnicode {tu} 0 R >>"));
        }
        r.push_str(" >>");
    }
    if !d.xobj.is_empty() {
        r.push_str(" /XObject <<");
        for (n, id) in &d.xobj {
            let _ = write!(r, " /{n} {id} 0 R");
        }
        r.push_str(" >>");
    }
    r.push_str(" >>");
    let mut w = d.w;
    w.obj(res, &r);
    w.obj(tree, &format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()));
    let info = w.alloc();
    let mut inf = String::from("<< /Producer (OwnDraw)");
    if !title.is_empty() {
        let _ = write!(inf, " /Title {}", pdf_text(title));
    }
    inf.push_str(" >>");
    w.obj(info, &inf);
    let mut extra = String::new();
    if pdfa {
        let icc = w.alloc();
        w.stream(icc, "/N 3", &srgb_icc(), true);
        let meta = w.alloc();
        let xmp = format!(
            "<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n\
<rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n\
<rdf:Description rdf:about=\"\" xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\">\n\
<pdfaid:part>2</pdfaid:part>\n<pdfaid:conformance>B</pdfaid:conformance>\n\
<pdf:Producer>OwnDraw</pdf:Producer>\n{}\
</rdf:Description>\n</rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>",
            if title.is_empty() { String::new() } else { format!("<dc:title><rdf:Alt><rdf:li xml:lang=\"x-default\">{}</rdf:li></rdf:Alt></dc:title>\n", xml_esc(title)) }
        );
        w.stream(meta, "/Type /Metadata /Subtype /XML", xmp.as_bytes(), false);
        let _ = write!(
            extra,
            " /Metadata {meta} 0 R /OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (sRGB) /Info (sRGB IEC61966-2.1) /DestOutputProfile {icc} 0 R >>]"
        );
    }
    // Lesezeichen
    let valid: Vec<PdfOutline> = opts.outline.iter().filter(|o| o.page < pids.len()).cloned().collect();
    if !valid.is_empty() {
        let (parent, children, top) = outline_tree(&valid);
        let root = w.alloc();
        let ids: Vec<usize> = valid.iter().map(|_| w.alloc()).collect();
        // Anzahl sichtbarer Nachfahren (alles offen)
        fn count(i: usize, kids: &[Vec<usize>]) -> usize {
            kids[i].iter().map(|&k| 1 + count(k, kids)).sum()
        }
        let link = |list: &[usize], pos: usize| -> (String, String) {
            let prev = if pos > 0 { format!(" /Prev {} 0 R", ids[list[pos - 1]]) } else { String::new() };
            let next = if pos + 1 < list.len() { format!(" /Next {} 0 R", ids[list[pos + 1]]) } else { String::new() };
            (prev, next)
        };
        let mut siblings_of: Vec<(usize, Vec<usize>)> = Vec::new();
        for i in 0..valid.len() {
            siblings_of.push((i, match parent[i] {
                Some(p) => children[p].clone(),
                None => top.clone(),
            }));
        }
        for (i, sib) in &siblings_of {
            let it = &valid[*i];
            let pos = sib.iter().position(|x| x == i).unwrap_or(0);
            let (prev, next) = link(sib, pos);
            let par = parent[*i].map(|p| ids[p]).unwrap_or(root);
            let ph = sizes[it.page].1;
            let ch = if children[*i].is_empty() {
                String::new()
            } else {
                format!(" /First {} 0 R /Last {} 0 R /Count {}", ids[children[*i][0]], ids[*children[*i].last().unwrap_or(&0)], count(*i, &children))
            };
            w.obj(ids[*i], &format!("<< /Title {} /Parent {par} 0 R{prev}{next}{ch} /Dest [{} 0 R /XYZ 0 {} null] >>", pdf_text(&it.title), pids[it.page], n3((ph - it.y).clamp(0.0, ph))));
        }
        let total: usize = top.iter().map(|&t| 1 + count(t, &children)).sum();
        w.obj(root, &format!("<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {total} >>", ids[top[0]], ids[*top.last().unwrap_or(&0)]));
        let _ = write!(extra, " /Outlines {root} 0 R");
        if opts.show_outline {
            extra.push_str(" /PageMode /UseOutlines");
        }
    }
    // Öffnen-Einstellungen
    let fp = opts.first_page.min(pids.len() - 1);
    let zoom = match opts.zoom {
        PdfZoom::Standard => None,
        PdfZoom::FitPage => Some("/Fit".to_string()),
        PdfZoom::FitWidth => Some("/FitH null".to_string()),
        PdfZoom::Percent(p) => Some(format!("/XYZ null null {}", num((p / 100.0).clamp(0.05, 16.0), 3))),
    };
    if zoom.is_some() || fp > 0 {
        let _ = write!(extra, " /OpenAction [{} 0 R {}]", pids[fp], zoom.unwrap_or_else(|| "/XYZ null null 0".into()));
    }
    match opts.layout {
        PdfLayout::Standard => {}
        PdfLayout::Single => extra.push_str(" /PageLayout /SinglePage"),
        PdfLayout::Continuous => extra.push_str(" /PageLayout /OneColumn"),
        PdfLayout::TwoLeft => extra.push_str(" /PageLayout /TwoColumnLeft"),
        PdfLayout::TwoRight => extra.push_str(" /PageLayout /TwoColumnRight"),
    }
    if opts.fit_window || !title.is_empty() {
        let _ = write!(extra, " /ViewerPreferences << /DisplayDocTitle {}{} >>", !title.is_empty(), if opts.fit_window { " /FitWindow true" } else { "" });
    }
    if !opts.lang.is_empty() {
        let _ = write!(extra, " /Lang {}", pdf_text_ascii(&opts.lang));
    }
    if !field_ids.is_empty() {
        let list: Vec<String> = field_ids.iter().map(|i| format!("{i} 0 R")).collect();
        let _ = write!(extra, " /AcroForm << /Fields [{}] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv {helv} 0 R >> >> /NeedAppearances true >>", list.join(" "));
    }
    // Strukturbaum
    if tagged {
        let root = w.alloc();
        let docel = w.alloc();
        let ids: Vec<usize> = opts.structs.iter().map(|_| w.alloc()).collect();
        let mut kids: Vec<Vec<String>> = vec![Vec::new(); ids.len()];
        let mut top: Vec<String> = Vec::new();
        // Inhalte (MCR) und Kinder in Lesereihenfolge
        for (pi, v) in mcids.iter().enumerate() {
            for (n, &e) in v.iter().enumerate() {
                kids[e].push(format!("<< /Type /MCR /Pg {} 0 R /MCID {n} >>", pids[pi]));
            }
        }
        let mut order: Vec<(usize, Option<usize>)> = opts.structs.iter().enumerate().map(|(i, s)| (i, s.parent.filter(|p| *p < ids.len() && *p != i))).collect();
        order.sort_by_key(|x| x.0);
        for (i, p) in &order {
            match p {
                Some(p) => {
                    let k = format!("{} 0 R", ids[*i]);
                    kids[*p].push(k);
                }
                None => top.push(format!("{} 0 R", ids[*i])),
            }
        }
        for (i, s) in opts.structs.iter().enumerate() {
            let par = s.parent.filter(|p| *p < ids.len() && *p != i).map(|p| ids[p]).unwrap_or(docel);
            let alt = if s.alt.is_empty() { String::new() } else { format!(" /Alt {}", pdf_text(&s.alt)) };
            let role = if s.role.chars().all(|c| c.is_ascii_alphanumeric()) && !s.role.is_empty() { s.role.as_str() } else { "Span" };
            w.obj(ids[i], &format!("<< /Type /StructElem /S /{role} /P {par} 0 R /K [{}]{alt} >>", kids[i].join(" ")));
        }
        w.obj(docel, &format!("<< /Type /StructElem /S /Document /P {root} 0 R /K [{}] >>", top.join(" ")));
        let mut nums = String::new();
        for (pi, v) in mcids.iter().enumerate().take(pids.len()) {
            let refs: Vec<String> = v.iter().map(|&e| format!("{} 0 R", ids[e])).collect();
            let _ = write!(nums, " {pi} [{}]", refs.join(" "));
        }
        w.obj(root, &format!("<< /Type /StructTreeRoot /K [{docel} 0 R] /ParentTree << /Nums [{nums} ] >> /ParentTreeNextKey {} >>", pids.len()));
        let _ = write!(extra, " /MarkInfo << /Marked true >> /StructTreeRoot {root} 0 R");
    }
    w.obj(cat, &format!("<< /Type /Catalog /Pages {tree} 0 R{extra} >>"));
    let mut enc_ref = String::new();
    if let Some((eid, body)) = enc_dict {
        w.obj(eid, &body);
        enc_ref = format!(" /Encrypt {eid} 0 R");
    }
    // Datei-ID aus dem Inhalt (bei Verschlüsselung vorab gewählt)
    let id: String = file_id.unwrap_or_else(|| Sha256::digest(&w.out)[..16].iter().map(|b| format!("{b:02X}")).collect());
    let xref = w.out.len();
    let mut x = format!("xref\n0 {}\n0000000000 65535 f \n", w.offs.len() + 1);
    for o in &w.offs {
        let _ = writeln!(x, "{o:010} 00000 n ");
    }
    let _ = write!(x, "trailer\n<< /Size {} /Root {cat} 0 R /Info {info} 0 R{enc_ref} /ID [<{id}> <{id}>] >>\nstartxref\n{xref}\n%%EOF\n", w.offs.len() + 1);
    w.out.extend_from_slice(x.as_bytes());
    w.out
}

/// Nur ASCII als Literal (für URIs und Sprachkennungen); Sonstiges wird zu `?`.
fn pdf_text_ascii(s: &str) -> String {
    let mut o = String::from("(");
    for c in s.chars() {
        let c = if (' '..='~').contains(&c) { c } else { '?' };
        if matches!(c, '(' | ')' | '\\') {
            o.push('\\');
        }
        o.push(c);
    }
    o.push(')');
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::vector::tests::sample_ops;
    use tiny_skia::{PathBuilder, Rect};

    fn check_xref(b: &[u8]) -> usize {
        // Byte-Positionen: nur den ASCII-Schluss als Text lesen
        let pos = b.windows(10).rposition(|w| w == b"startxref\n").unwrap();
        let tail = std::str::from_utf8(&b[pos + 10..]).unwrap();
        let sx: usize = tail.lines().next().unwrap().parse().unwrap();
        let s = std::str::from_utf8(&b[sx..]).unwrap();
        assert!(s.starts_with("xref\n"));
        let mut lines = s.lines().skip(1);
        let n: usize = lines.next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        lines.next();
        for i in 1..n {
            let off: usize = lines.next().unwrap()[..10].parse().unwrap();
            assert!(b[off..].starts_with(format!("{i} 0 obj").as_bytes()), "Objekt {i} nicht bei {off}");
        }
        n
    }

    #[test]
    fn pdf_struktur() {
        let ops = sample_ops();
        let b = pdf(&[(ops.clone(), 100.0, 80.0), (ops, 50.0, 50.0)], false, "Test (1)");
        assert!(b.starts_with(b"%PDF-1.7\n%"));
        check_xref(&b);
        let s = String::from_utf8_lossy(&b);
        assert_eq!(s.matches("/Type /Page /Parent").count(), 2);
        assert!(s.contains("/Count 2"));
        assert!(s.contains("/Title (Test \\(1\\))"));
        assert!(s.contains("/SMask"));
        assert!(s.contains("/Subtype /Form"));
        assert!(s.contains("/GA128 << /Type /ExtGState /ca 0.502"));
        // gleiches Bild nur einmal
        assert_eq!(s.matches("/ColorSpace /DeviceRGB").count(), 1);
        assert!(s.ends_with("%%EOF\n"));
        assert!(!s.contains("/OutputIntents"));
        // leer
        let e = pdf(&[], false, "");
        check_xref(&e);
        assert!(String::from_utf8_lossy(&e).contains("/Count 1"));
    }

    #[test]
    fn pdf_inhalt() {
        let mut d = Doc { w: W { out: Vec::new(), offs: vec![0], key: None, skip: 0 }, res: 1, alphas: BTreeSet::new(), xobj: Vec::new(), images: HashMap::new(), jpeg: None, max_dpi: None, marks: Vec::new(), texts: HashMap::new(), fonts: Vec::new(), font_data: Vec::new() };
        let c = d.content(&sample_ops(), 100.0, 80.0);
        assert!(c.contains("5 5 m\n25.5 5 l"));
        assert!(!c.contains("W n"), "Clip liegt im Form-XObject der Gruppe");
        let r = PathBuilder::from_rect(Rect::from_xywh(1.0, 2.0, 3.0, 4.0).unwrap());
        let c2 = d.content(&[VOp::Clip(r.clone()), VOp::Fill(r, 0xFF000000)], 10.0, 10.0);
        assert!(c2.starts_with("1 2 m\n4 2 l\n4 6 l\n1 6 l\nh\nW n\nq 0 0 0 rg"));
        assert!(c.contains("[4 2] 0 d"));
        assert!(c.contains("1 J 1 j"));
        // Bild 3×2 mit scale 10 an (50,50): Einheitsquadrat → 30 × −20, Ursprung unten links (50,70)
        assert!(c.contains("q 30 0 0 -20 50 70 cm /Im"));
        assert_eq!(c.matches("q").count(), c.matches("Q").count());
    }

    #[test]
    fn pdfa() {
        let b = pdf(&[(sample_ops(), 100.0, 80.0)], true, "Ärger & Co");
        check_xref(&b);
        let s = String::from_utf8_lossy(&b);
        assert!(s.contains("/OutputIntents"));
        assert!(s.contains("/S /GTS_PDFA1"));
        assert!(s.contains("<pdfaid:part>2</pdfaid:part>"));
        assert!(s.contains("Ärger &amp; Co"));
        assert!(s.contains("/ID [<"));
        let icc = srgb_icc();
        assert_eq!(u32::from_be_bytes(icc[0..4].try_into().unwrap()) as usize, icc.len());
        assert_eq!(&icc[36..40], b"acsp");
        assert_eq!(icc.len() % 4, 0);
    }

    fn text_page() -> (Vec<VOp>, PdfText) {
        let r = PathBuilder::from_rect(Rect::from_xywh(10.0, 10.0, 30.0, 10.0).unwrap());
        let ops = vec![VOp::Fill(r.clone(), 0xFFFFFFFF), VOp::Fill(r, 0xFF000000)];
        let mut chars = Vec::new();
        let mut x = 20.0;
        let face = ttf_parser::Face::parse(epaint_default_fonts::UBUNTU_LIGHT, 0).unwrap();
        for ch in "Hallo Welt".chars() {
            chars.push((ch, x));
            let adv = face.glyph_index(ch).and_then(|g| face.glyph_hor_advance(g)).unwrap_or(500) as f32;
            x += adv / face.units_per_em() as f32 * 12.0;
        }
        (ops, PdfText { page: 0, op: 1, font: 0, size: 12.0, sx: 1.0, color: 0xFF000000, base: 40.0, chars })
    }

    #[test]
    fn pdf_mit_kennwort_aes() {
        let (ops, _) = text_page();
        let opts = PdfOpts { crypt: Some(PdfCrypt { user: "auf".into(), owner: "chef".into(), print: true, ..Default::default() }), ..Default::default() };
        let b = pdf_ex(&[(ops, 100.0, 80.0)], false, "Geheimer Titel", &opts);
        check_xref(&b);
        let s = String::from_utf8_lossy(&b);
        assert!(s.contains("/Filter /Standard /V 4 /R 4") && s.contains("/CFM /AESV2") && s.contains("/Encrypt "));
        assert!(!s.contains("Geheimer Titel"), "Titel ist verschlüsselt");
        // /U-Wert nachrechnen: Benutzer- und Eigentümerkennwort öffnen, falsches nicht
        let hexval = |key: &str| -> Vec<u8> {
            let i = s.find(key).unwrap() + key.len();
            let j = s[i..].find('>').unwrap();
            { let h = &s[i..i + j]; (0..h.len() / 2).map(|k| u8::from_str_radix(&h[2 * k..2 * k + 2], 16).unwrap()).collect() }
        };
        let (o, u, id0) = (hexval("/O <"), hexval("/U <"), hexval("/ID [<"));
        let pv: i32 = s[s.find("/P ").unwrap() + 3..].split_whitespace().next().unwrap().parse().unwrap();
        let check = |pw: &str| {
            let key = crate::export::pdfcrypt::file_key(pw.as_bytes(), &o, pv, &id0, 4, 16, true);
            crate::export::pdfcrypt::u_value(&key, &id0, 4)[..16] == u[..16]
        };
        assert!(check("auf"));
        assert!(!check("nein"));
        assert!(!check(""));
        let p = PdfCrypt { print: true, ..Default::default() }.perms();
        assert!(p & 4 != 0 && p & 16 == 0);
        // PDF/A und Kennwort schließen sich aus
        let a = String::from_utf8_lossy(&pdf_ex(&[(Vec::new(), 10.0, 10.0)], true, "", &opts)).into_owned();
        assert!(!a.contains("/Encrypt"));
    }

    #[test]
    fn zeichenketten_verschluesseln() {
        let k = [7u8; 16];
        let e = enc_strings("<< /T (a\\(b\\)) /U <FEFF0041> /N /Name >>", &k);
        assert!(e.starts_with("<< /T <") && e.contains("/N /Name >>"), "{e}");
        assert!(!e.contains("(a"));
        assert_eq!(enc_strings("<< /A 1 >>", &k), "<< /A 1 >>");
    }

    #[test]
    fn pdf_tags_und_schriften() {
        let (ops, t) = text_page();
        let font = epaint_default_fonts::UBUNTU_LIGHT;
        let opts = PdfOpts {
            structs: vec![PdfStruct { role: "H1".into(), ..Default::default() }, PdfStruct { role: "Figure".into(), alt: "Bild".into(), parent: None }],
            marks: vec![PdfMark { page: 0, start: 1, end: 2, elem: 0 }, PdfMark { page: 0, start: 0, end: 1, elem: 1 }, PdfMark { page: 5, start: 0, end: 1, elem: 1 }],
            texts: vec![t],
            fonts: vec![font],
            ..Default::default()
        };
        let b = pdf_ex(&[(ops, 100.0, 80.0)], true, "T", &opts);
        check_xref(&b);
        let s = String::from_utf8_lossy(&b);
        assert!(s.contains("/StructTreeRoot") && s.contains("/MarkInfo << /Marked true >>"));
        assert!(s.contains("/S /H1") && s.contains("/S /Figure") && s.contains("/Alt (Bild)"));
        assert!(s.contains("/StructParents 0"));
        assert!(s.contains("/CIDFontType2") && s.contains("/FontFile2") && s.contains("/ToUnicode"));
    }
}
