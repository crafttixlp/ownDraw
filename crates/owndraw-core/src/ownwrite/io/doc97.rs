//! Binäre Word-Dateien (Word 97–2003, `.doc`) lesen.
//!
//! Ablauf: Verbunddatei ([`super::cfb`]) → Strom `WordDocument` mit dem FIB (File Information Block) → Tabellenstrom
//! (`0Table`/`1Table`) mit der Stückliste (Piece Table, CLX), den Formatvorlagen (STSH) und den Formatierungsseiten (FKP)
//! für Zeichen und Absätze. Daraus entsteht HTML, das [`super::html::import`] in das Modell übernimmt: Text, Absätze mit
//! Ausrichtung, Einzügen und Abständen, Überschriften (Vorlagen „Heading 1“ … bzw. Gliederungsebene), fett, kursiv,
//! unterstrichen, durchgestrichen, hoch/tief, Großbuchstaben, Schriftgröße, Farbe, Schriftart, Hervorhebung, Tabellen,
//! Seitenumbrüche, Feldergebnisse und eingebettete Bilder (PNG/JPEG aus dem `Data`-Strom).
//!
//! Verschlüsselte `.doc`-Dateien (RC4) werden erkannt und abgelehnt; schnell gespeicherte Dateien (mehrere Stücke) gehen.

use super::cfb::Cfb;
use super::text::b64_enc;
use super::Images;
use crate::ownwrite::model::Doc;

fn u16_at(b: &[u8], o: usize) -> u16 {
    b.get(o..o + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).unwrap_or(0)
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0)
}

/// Windows-1252 → Unicode (0x80–0x9F abweichend von Latin-1).
fn cp1252(b: u8) -> char {
    const HI: [u16; 32] = [
        0x20AC, 0x81, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0x8D, 0x017D, 0x8F, 0x90, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0x9D, 0x017E, 0x0178,
    ];
    if (0x80..0xA0).contains(&b) {
        char::from_u32(HI[(b - 0x80) as usize] as u32).unwrap_or('?')
    } else {
        b as char
    }
}

/// Zeichenformat aus den Sprms (nur, was wir abbilden).
#[derive(Clone, Default, PartialEq, Debug)]
struct Chp {
    bold: bool,
    italic: bool,
    under: bool,
    strike: bool,
    caps: bool,
    small_caps: bool,
    hidden: bool,
    /// 1 hoch, 2 tief
    iss: u8,
    /// halbe Punkte
    hps: u16,
    color: Option<u32>,
    font: Option<u16>,
    highlight: u8,
    /// Bild im Data-Strom
    pic: Option<u32>,
    special: bool,
    /// Nachverfolgte Änderung: eingefügt / gelöscht, Autor (Index in SttbfRMark), Zeit (DTTM)
    ins: bool,
    del: bool,
    rev_ibst: u16,
    rev_dttm: u32,
}

#[derive(Clone, Default, PartialEq, Debug)]
struct Pap {
    istd: u16,
    jc: u8,
    left: i32,
    right: i32,
    first: i32,
    before: u16,
    after: u16,
    in_table: bool,
    ttp: bool,
    outline: Option<u8>,
    page_break: bool,
    ilfo: u16,
    ilvl: u8,
    /// Tabellenzeile: Spaltenraster (sprmTDefTable)
    tdef: Option<Vec<u8>>,
}

/// Länge des Operanden eines Sprm (`at` zeigt hinter den Sprm-Code).
fn operand_len(sprm: u16, b: &[u8], at: usize) -> usize {
    match sprm >> 13 {
        0 | 1 => 1,
        2 | 4 | 5 => 2,
        3 => 4,
        7 => 3,
        _ => {
            if sprm == 0xD608 || sprm == 0xD606 {
                u16_at(b, at) as usize + 1
            } else if sprm == 0xC615 {
                let n = *b.get(at).unwrap_or(&0) as usize;
                if n == 255 {
                    // sprmPChgTabs mit langem Operanden
                    let del = *b.get(at + 1).unwrap_or(&0) as usize;
                    let add = *b.get(at + 2 + del * 4).unwrap_or(&0) as usize;
                    2 + del * 4 + 1 + add * 3
                } else {
                    n + 1
                }
            } else {
                *b.get(at).unwrap_or(&0) as usize + 1
            }
        }
    }
}

/// Durchläuft eine Sprm-Liste: (Code, Operand).
pub(super) fn sprms(g: &[u8]) -> Vec<(u16, &[u8])> {
    let mut v = Vec::new();
    let mut i = 0;
    while i + 2 <= g.len() {
        let s = u16_at(g, i);
        i += 2;
        let n = operand_len(s, g, i);
        let end = (i + n).min(g.len());
        v.push((s, &g[i..end]));
        i += n;
    }
    v
}

fn toggle(cur: bool, op: u8) -> bool {
    match op {
        0 => false,
        1 => true,
        0x80 => cur,
        0x81 => !cur,
        _ => cur,
    }
}

/// Farbindex (ico) → RGB.
fn ico(i: u8) -> Option<u32> {
    Some(match i {
        1 => 0x000000,
        2 => 0x0000FF,
        3 => 0x00FFFF,
        4 => 0x00FF00,
        5 => 0xFF00FF,
        6 => 0xFF0000,
        7 => 0xFFFF00,
        8 => 0xFFFFFF,
        9 => 0x000080,
        10 => 0x008080,
        11 => 0x008000,
        12 => 0x800080,
        13 => 0x800000,
        14 => 0x808000,
        15 => 0x808080,
        16 => 0xC0C0C0,
        _ => return None,
    })
}

fn apply_chp(c: &mut Chp, g: &[u8]) {
    for (s, op) in sprms(g) {
        let b0 = op.first().copied().unwrap_or(0);
        match s {
            0x0835 => c.bold = toggle(c.bold, b0),
            0x0836 => c.italic = toggle(c.italic, b0),
            0x0837 => c.strike = toggle(c.strike, b0),
            0x083B => c.caps = toggle(c.caps, b0),
            0x083A => c.small_caps = toggle(c.small_caps, b0),
            0x083C => c.hidden = toggle(c.hidden, b0),
            0x2A3E => c.under = b0 != 0,
            0x2A48 => c.iss = b0,
            0x4A43 => c.hps = u16_at(op, 0),
            0x2A42 => {
                if let Some(v) = ico(b0) {
                    c.color = Some(v);
                }
            }
            0x6870 => {
                let v = u32_at(op, 0);
                if v >> 24 == 0 {
                    // COLORREF: 0x00BBGGRR
                    c.color = Some(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF));
                }
            }
            0x4A4F | 0x4A3D => c.font = Some(u16_at(op, 0)),
            0x2A0C => c.highlight = b0,
            0x6A03 => c.pic = Some(u32_at(op, 0)),
            0x0855 => c.special = toggle(c.special, b0),
            0x0801 => c.ins = toggle(c.ins, b0),
            0x0800 => c.del = toggle(c.del, b0),
            0x4804 => c.rev_ibst = u16_at(op, 0),
            0x6805 => c.rev_dttm = u32_at(op, 0),
            _ => {}
        }
    }
}

fn apply_pap(p: &mut Pap, g: &[u8]) {
    for (s, op) in sprms(g) {
        let b0 = op.first().copied().unwrap_or(0);
        let i16v = |o: &[u8]| i16::from_le_bytes([o.first().copied().unwrap_or(0), o.get(1).copied().unwrap_or(0)]) as i32;
        match s {
            0x2403 | 0x2461 => p.jc = b0,
            0x840F | 0x845E => p.left = i16v(op),
            0x840E | 0x845D => p.right = i16v(op),
            0x8411 | 0x8460 => p.first = i16v(op),
            0xA413 => p.before = u16_at(op, 0),
            0xA414 => p.after = u16_at(op, 0),
            0x2416 => p.in_table = b0 != 0,
            0x2417 => p.ttp = b0 != 0,
            0x6649 => p.in_table |= u32_at(op, 0) > 0,
            0x2640 => p.outline = (b0 < 9).then_some(b0),
            0x2407 => p.page_break = b0 != 0,
            0x460B => p.ilfo = u16_at(op, 0),
            0x260A => p.ilvl = b0,
            0xD608 => p.tdef = Some(op.get(2..).unwrap_or(&[]).to_vec()),
            _ => {}
        }
    }
}

/// Formatvorlage: Name, Basis, Absatz- und Zeichen-Sprms.
#[derive(Clone, Default)]
struct Style {
    name: String,
    sti: u16,
    base: u16,
    papx: Vec<u8>,
    chpx: Vec<u8>,
}

fn read_styles(t: &[u8], fc: usize, lcb: usize) -> Vec<Style> {
    let Some(st) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    let cb_stshi = u16_at(st, 0) as usize;
    let cstd = u16_at(st, 2) as usize;
    let cb_base = u16_at(st, 4) as usize;
    let mut out = Vec::new();
    let mut i = 2 + cb_stshi;
    for _ in 0..cstd.min(4000) {
        let cb = u16_at(st, i) as usize;
        let s = st.get(i + 2..(i + 2 + cb).min(st.len())).unwrap_or(&[]);
        i += 2 + cb;
        if cb == 0 || s.len() < cb_base.max(10) {
            out.push(Style::default());
            continue;
        }
        let sti = u16_at(s, 0) & 0x0FFF;
        let w2 = u16_at(s, 2);
        let sgc = w2 & 0x000F;
        let base = w2 >> 4;
        let cupx = u16_at(s, 4) & 0x000F;
        // Name: Länge (u16) + UTF-16 + Null
        let mut o = cb_base;
        let nl = u16_at(s, o) as usize;
        o += 2;
        let name: String = String::from_utf16_lossy(&(0..nl.min(255)).map(|k| u16_at(s, o + 2 * k)).collect::<Vec<u16>>());
        o += 2 * nl + 2;
        let mut papx = Vec::new();
        let mut chpx = Vec::new();
        for k in 0..cupx {
            if o % 2 == 1 {
                o += 1;
            }
            let l = u16_at(s, o) as usize;
            let d = s.get(o + 2..(o + 2 + l).min(s.len())).unwrap_or(&[]);
            o += 2 + l;
            if sgc == 1 && k == 0 {
                papx = d.get(2..).unwrap_or(&[]).to_vec(); // istd voran
            } else if (sgc == 1 && k == 1) || (sgc == 2 && k == 0) {
                chpx = d.to_vec();
            }
        }
        out.push(Style { name, sti, base, papx, chpx });
    }
    out
}

/// Schriftnamen (SttbfFfn).
fn read_fonts(t: &[u8], fc: usize, lcb: usize) -> Vec<String> {
    let Some(f) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    let n = u16_at(f, 0) as usize;
    let mut out = Vec::new();
    let mut i = 4;
    for _ in 0..n.min(2000) {
        let cb = *f.get(i).unwrap_or(&0) as usize;
        let e = f.get(i + 1..(i + 1 + cb).min(f.len())).unwrap_or(&[]);
        i += 1 + cb;
        // FFN: 39 Byte Kopf, dann Name in UTF-16 bis Null
        let mut units = Vec::new();
        let mut o = 39;
        while o + 1 < e.len() {
            let u = u16_at(e, o);
            if u == 0 {
                break;
            }
            units.push(u);
            o += 2;
        }
        out.push(String::from_utf16_lossy(&units));
    }
    out
}

/// Formatierungsseiten (FKP): (fc-Anfang, fc-Ende, Sprms).
fn read_fkps(wd: &[u8], t: &[u8], fc: usize, lcb: usize, para: bool) -> Vec<(u32, u32, Vec<u8>)> {
    let Some(plc) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    if plc.len() < 4 {
        return Vec::new();
    }
    let n = (plc.len() - 4) / 8;
    let mut out = Vec::new();
    for k in 0..n {
        let pn = u32_at(plc, 4 * (n + 1) + 4 * k) & 0x3F_FFFF;
        let Some(page) = wd.get(pn as usize * 512..pn as usize * 512 + 512) else { continue };
        let crun = page[511] as usize;
        for r in 0..crun.min(101) {
            let a = u32_at(page, 4 * r);
            let b = u32_at(page, 4 * (r + 1));
            let g = if para {
                let off = *page.get(4 * (crun + 1) + 13 * r).unwrap_or(&0) as usize * 2;
                if off == 0 {
                    Vec::new()
                } else {
                    let cb = *page.get(off).unwrap_or(&0) as usize;
                    let (start, len) = if cb == 0 { (off + 2, 2 * *page.get(off + 1).unwrap_or(&0) as usize) } else { (off + 1, 2 * cb - 1) };
                    page.get(start..(start + len).min(512)).unwrap_or(&[]).to_vec()
                }
            } else {
                let off = *page.get(4 * (crun + 1) + r).unwrap_or(&0) as usize * 2;
                if off == 0 {
                    Vec::new()
                } else {
                    let cb = *page.get(off).unwrap_or(&0) as usize;
                    page.get(off + 1..(off + 1 + cb).min(512)).unwrap_or(&[]).to_vec()
                }
            };
            out.push((a, b, g));
        }
    }
    out.sort_by_key(|x| x.0);
    out
}

fn find_run(runs: &[(u32, u32, Vec<u8>)], fc: u32) -> Option<&[u8]> {
    let i = runs.partition_point(|r| r.0 <= fc);
    if i == 0 {
        return None;
    }
    let r = &runs[i - 1];
    (fc < r.1).then_some(&r.2[..])
}

fn hesc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Bild aus dem Data-Strom: sucht PNG/JPEG im PICF-Block.
fn picture(data: &[u8], off: u32) -> Option<Vec<u8>> {
    let o = off as usize;
    let lcb = u32_at(data, o) as usize;
    let blk = data.get(o..o.saturating_add(lcb).min(data.len()))?;
    for i in 0..blk.len().saturating_sub(8) {
        if blk[i..].starts_with(b"\x89PNG\r\n\x1a\n") || blk[i..].starts_with(&[0xFF, 0xD8, 0xFF]) {
            let img = blk[i..].to_vec();
            if image::load_from_memory(&img).is_ok() {
                return Some(img);
            }
        }
    }
    None
}

/// Ist das eine Word-97-Datei?
pub fn is_doc(bytes: &[u8]) -> bool {
    Cfb::open(bytes).ok().and_then(|c| c.read("WordDocument")).is_some_and(|w| u16_at(&w, 0) == 0xA5EC)
}

/// Liest eine `.doc`-Datei.
pub fn import(bytes: &[u8]) -> Result<(Doc, Images), String> {
    let html = to_html(bytes)?;
    let (mut doc, imgs) = super::html::import(&html);
    markers_to_fields(&mut doc);
    sections_apply(&mut doc);
    Ok((doc, imgs))
}

/// Beginn einer Abschnittsgruppe: Seitenformat und Kopf-/Fußzeilen (HTML), die für alle Abschnitte der Gruppe gelten.
struct SecGroup {
    cp: usize,
    page: Option<[f32; 6]>,
    header: Option<String>,
    footer: Option<String>,
}

impl SecGroup {
    fn same_as(&self, o: &SecGroup) -> bool {
        self.page == o.page && self.header == o.header && self.footer == o.footer
    }
}

/// Marker vor dem ersten Absatz eines neuen Abschnitts (gefolgt von der Nummer der Gruppe); `sections_apply` macht daraus
/// Seitenwechsel mit der Seitenvorlage „Abschnitt N“.
const MARK_SEC: char = '\u{E012}';

/// Entfernt die Abschnittsmarker und setzt am folgenden Block Seitenumbruch und Seitenvorlage.
fn sections_apply(doc: &mut Doc) {
    use crate::ownwrite::model::Block;
    use crate::ownwrite::props::Break;
    let mut i = 0;
    while i < doc.body().blocks.len() {
        let mark = match &doc.body().blocks[i] {
            Block::Para(p) => {
                let t: String = p.runs.iter().map(|r| r.t.as_str()).collect();
                t.strip_prefix(MARK_SEC).and_then(|n| n.trim().parse::<usize>().ok())
            }
            _ => None,
        };
        let Some(g) = mark else {
            i += 1;
            continue;
        };
        let st = format!("Abschnitt {g}");
        let has_style = doc.styles.page_style(&st).is_some();
        let b = &mut doc.story_mut(crate::ownwrite::model::BODY).blocks;
        b.remove(i);
        match b.get_mut(i) {
            Some(Block::Para(p)) => {
                let p = std::sync::Arc::make_mut(p);
                p.p.break_before = Some(Break::Page);
                if has_style {
                    p.p.page_style = Some(st);
                }
            }
            Some(Block::Table(t)) => {
                let t = std::sync::Arc::make_mut(t);
                t.p.break_before = Break::Page;
                if has_style {
                    t.p.page_style = st;
                }
            }
            None => {}
        }
    }
    if doc.body().blocks.is_empty() {
        doc.story_mut(crate::ownwrite::model::BODY).blocks.push(Block::para(crate::ownwrite::model::Para::new("Textkörper")));
    }
}

/// Marker für das Seitennummernfeld / die Seitenzahl in Kopf- und Fußzeilen (nach dem Import durch Felder ersetzt).
const MARK_PAGE: char = '\u{E010}';
const MARK_PAGES: char = '\u{E011}';

/// Ein Tabellenzeilen-Raster (aus sprmTDefTable): linke Kanten in Twips und je Zelle (Verbund waagerecht/senkrecht, Rahmen).
#[derive(Clone, Default, Debug)]
struct TDef {
    xs: Vec<i32>,
    /// (waagerecht: 0 keiner, 1 erste, 2 verbunden; senkrecht: 0 keiner, 1 erste, 2 fortgesetzt; Rahmen vorhanden)
    tc: Vec<(u8, u8, bool)>,
}

fn parse_tdef(d: &[u8]) -> TDef {
    let n = d.first().copied().unwrap_or(0) as usize;
    let n = n.min(63);
    let i16at = |o: usize| i16::from_le_bytes([d.get(o).copied().unwrap_or(0), d.get(o + 1).copied().unwrap_or(0)]) as i32;
    let xs: Vec<i32> = (0..=n).map(|k| i16at(1 + 2 * k)).collect();
    let mut tc = Vec::new();
    let base = 1 + 2 * (n + 1);
    for k in 0..n {
        let o = base + 20 * k;
        let g = u16_at(d, o);
        let horz = (g & 3) as u8;
        let vert = ((g >> 5) & 3) as u8;
        let has = d.get(o + 4..o + 20).is_some_and(|b| b.chunks(4).any(|c| c != [0, 0, 0, 0] && c != [0xFF, 0xFF, 0xFF, 0xFF]));
        tc.push((horz, vert, has));
    }
    TDef { xs, tc }
}

struct GCell {
    html: String,
    left: i32,
    width: i32,
    colspan: usize,
    rowspan: usize,
    skip: bool,
    border: bool,
    vert: u8,
}

/// Sammelt die Zeilen einer Tabelle und erzeugt daraus HTML (Spaltenbreiten, verbundene Zellen, Rahmen).
#[derive(Default)]
struct TableAcc {
    rows: Vec<Vec<GCell>>,
}

impl TableAcc {
    fn add_row(&mut self, cells: Vec<String>, def: Option<TDef>) {
        let def = def.unwrap_or_default();
        let mut row: Vec<GCell> = Vec::new();
        for (k, html) in cells.into_iter().enumerate() {
            let left = def.xs.get(k).copied().unwrap_or(k as i32 * 1440);
            let right = def.xs.get(k + 1).copied().unwrap_or(left + 1440);
            let (h, v, b) = def.tc.get(k).copied().unwrap_or((0, 0, true));
            if h == 2 {
                if let Some(prev) = row.iter_mut().rev().find(|c| !c.skip) {
                    prev.colspan += 1;
                    prev.width += right - left;
                    continue;
                }
            }
            row.push(GCell { html, left, width: (right - left).max(0), colspan: 1, rowspan: 1, skip: false, border: b || def.tc.is_empty(), vert: v });
        }
        let r = self.rows.len();
        for c in row.iter_mut() {
            if c.vert == 2 {
                let mut up = r;
                while up > 0 {
                    up -= 1;
                    if let Some(o) = self.rows[up].iter_mut().find(|o| (o.left - c.left).abs() < 30 && !o.skip) {
                        o.rowspan += 1;
                        c.skip = true;
                        break;
                    }
                    if self.rows[up].iter().all(|o| (o.left - c.left).abs() >= 30 || o.skip) {
                        // Zeile weiter oben suchen (die Zelle ist dort verdeckt)
                        continue;
                    }
                }
            }
        }
        self.rows.push(row);
    }

    fn to_html(&mut self) -> String {
        if self.rows.is_empty() {
            return String::new();
        }
        let any_border = self.rows.iter().flatten().any(|c| c.border);
        let mut h = format!("<table{} style=\"border-collapse:collapse\">\n", if any_border { " border=\"1\"" } else { "" });
        for r in self.rows.drain(..) {
            h.push_str("<tr>");
            for c in r {
                if c.skip {
                    continue;
                }
                let mut at = String::new();
                if c.colspan > 1 {
                    at.push_str(&format!(" colspan=\"{}\"", c.colspan));
                }
                if c.rowspan > 1 {
                    at.push_str(&format!(" rowspan=\"{}\"", c.rowspan));
                }
                let mut css = String::new();
                if c.width > 0 {
                    css.push_str(&format!("width:{}pt;", c.width as f32 / 20.0));
                }
                if any_border && !c.border {
                    css.push_str("border:none;");
                }
                h.push_str(&format!("<td{at} style=\"{css}\">{}</td>", c.html));
            }
            h.push_str("</tr>\n");
        }
        h.push_str("</table>\n");
        h
    }
}

/// Zeit im DTTM-Format → „JJJJ-MM-TTTHH:MM“.
fn dttm_iso(v: u32) -> String {
    if v == 0 {
        return String::new();
    }
    let (mi, hr, dy, mo, yr) = (v & 63, (v >> 6) & 31, (v >> 11) & 31, (v >> 16) & 15, (v >> 20) & 511);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}", 1900 + yr, mo.clamp(1, 12), dy.clamp(1, 31), hr.min(23), mi.min(59))
}

/// Zeichenkettentabelle aus Wörtern (XST: Länge + UTF-16).
fn xst_at(b: &[u8], o: usize) -> (String, usize) {
    let n = u16_at(b, o) as usize;
    let n = n.min(255);
    let s: Vec<u16> = (0..n).map(|k| u16_at(b, o + 2 + 2 * k)).collect();
    (String::from_utf16_lossy(&s), 2 + 2 * n)
}

/// Autoren der nachverfolgten Änderungen (SttbfRMark).
fn read_rmark(t: &[u8], fc: usize, lcb: usize) -> Vec<String> {
    let Some(b) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    if b.len() < 6 {
        return Vec::new();
    }
    let n = u16_at(b, 2) as usize;
    let extra = u16_at(b, 4) as usize;
    let mut o = 6;
    let mut v = Vec::new();
    for _ in 0..n.min(500) {
        if o >= b.len() {
            break;
        }
        let (s, l) = xst_at(b, o);
        v.push(s);
        o += l + extra;
    }
    v
}

/// Autoren der Kommentare (GrpXstAtnOwners: Folge von XST).
fn read_owners(t: &[u8], fc: usize, lcb: usize) -> Vec<String> {
    let Some(b) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    let mut o = 0;
    let mut v = Vec::new();
    while o + 2 <= b.len() && v.len() < 500 {
        let (s, l) = xst_at(b, o);
        v.push(s);
        o += l;
    }
    v
}

/// Ein Plc ohne Daten oder mit Daten fester Größe: die ersten `n` Zeichenpositionen (CP).
fn plc_cps(t: &[u8], fc: usize, lcb: usize, item: usize) -> Vec<usize> {
    let Some(b) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    if b.len() < 4 {
        return Vec::new();
    }
    let n = if item == 0 { b.len() / 4 } else { (b.len() - 4) / (4 + item) + 1 };
    (0..n.min(100_000)).map(|k| u32_at(b, 4 * k) as usize).collect()
}

/// Seitenformat des ersten Abschnitts: (Breite, Höhe, oben, rechts, unten, links) in Punkt.
/// Alle Abschnitte (PlcfSed): Beginn (Zeichenposition) und Seitenformat (Breite, Höhe, Ränder oben/rechts/unten/links).
fn read_sections(wd: &[u8], t: &[u8], fc: usize, lcb: usize) -> Vec<(usize, Option<[f32; 6]>)> {
    let Some(b) = t.get(fc..fc.saturating_add(lcb).min(t.len())) else { return Vec::new() };
    if b.len() < 16 {
        return Vec::new();
    }
    let n = ((b.len() - 4) / 16).min(500);
    (0..n).map(|k| (u32_at(b, 4 * k) as usize, section_page(wd, b, n, k))).collect()
}

fn section_page(wd: &[u8], b: &[u8], n: usize, k: usize) -> Option<[f32; 6]> {
    let sed = 4 * (n + 1) + 12 * k;
    let sepx = u32_at(b, sed + 2) as usize;
    if sepx == 0xFFFF_FFFF || sepx + 2 > wd.len() {
        return None;
    }
    let cb = u16_at(wd, sepx) as usize;
    let g = wd.get(sepx + 2..(sepx + 2 + cb).min(wd.len()))?;
    let mut v = [0f32; 6];
    let mut got = false;
    let mut land = false;
    for (s, op) in sprms(g) {
        let u = u16_at(op, 0) as f32 / 20.0;
        let i = (u16_at(op, 0) as i16).unsigned_abs() as f32 / 20.0;
        match s {
            0xB01F => v[0] = u,
            0xB020 => v[1] = u,
            0x9023 => v[2] = i,
            0xB022 => v[3] = u,
            0x9024 => v[4] = i,
            0xB021 => v[5] = u,
            0x301D => land = op.first().copied() == Some(2),
            _ => continue,
        }
        got = true;
    }
    if !got {
        return None;
    }
    // Fehlende Werte: A4 und 2,5-cm-Ränder wie in Word
    let d = [595.3, 841.9, 70.9, 70.9, 70.9, 70.9];
    for k in 0..6 {
        if v[k] <= 0.0 && !(k >= 2 && v[k] == 0.0 && got) {
            v[k] = d[k];
        }
    }
    if land && v[0] < v[1] {
        v.swap(0, 1);
    }
    (v[0] >= 72.0 && v[1] >= 72.0).then_some(v)
}

/// Gemeinsame Daten der Wandlung.
struct Dc<'a> {
    data: &'a [u8],
    chars: Vec<(char, u32)>,
    styles: Vec<Style>,
    fonts: Vec<String>,
    chpx: Vec<(u32, u32, Vec<u8>)>,
    papx: Vec<(u32, u32, Vec<u8>)>,
    fn_refs: Vec<usize>,
    en_refs: Vec<usize>,
    /// (CP des Kommentarzeichens, Autor)
    an_refs: Vec<(usize, String)>,
    an_txt: Vec<usize>,
    rmark: Vec<String>,
}

impl Dc<'_> {
    fn style_chp(&self, istd: u16) -> Chp {
        let mut chain = Vec::new();
        let mut s = istd as usize;
        for _ in 0..12 {
            let Some(st) = self.styles.get(s) else { break };
            chain.push(s);
            if st.base == 0x0FFF || st.base as usize == s {
                break;
            }
            s = st.base as usize;
        }
        let mut c = Chp::default();
        for &k in chain.iter().rev() {
            apply_chp(&mut c, &self.styles[k].chpx);
        }
        c
    }

    /// Reiner Text eines CP-Bereichs (für Kommentare).
    fn plain(&self, lo: usize, hi: usize) -> String {
        let mut s = String::new();
        for k in lo..hi.min(self.chars.len()) {
            match self.chars[k].0 {
                '\r' | '\u{b}' => s.push('\n'),
                '\t' => s.push('\t'),
                c if (c as u32) >= 0x20 => s.push(c),
                _ => {}
            }
        }
        s.trim().to_string()
    }

    /// Bereich als HTML-Blöcke.
    fn render(&self, lo: usize, hi: usize, fields_marker: bool) -> String {
        let hi = hi.min(self.chars.len());
        let mut html = String::new();
        let mut para: Vec<(char, u32, usize)> = Vec::new();
        let mut table = TableAcc::default();
        let mut row_cells: Vec<String> = Vec::new();
        let mut cell_html = String::new();
        // Felder: (Zustand 0 Befehl / 1 Ergebnis / 2 Ergebnis ersetzt, Befehlstext)
        let mut in_field: Vec<(u8, String)> = Vec::new();
        let mut k = lo;
        while k < hi {
            let (ch, fc) = self.chars[k];
            para.push((ch, fc, k));
            k += 1;
            if !matches!(ch, '\r' | '\u{7}') && k < hi {
                continue;
            }
            let mut pap = Pap::default();
            if let Some(g) = find_run(&self.papx, fc) {
                pap.istd = u16_at(g, 0);
                if let Some(st) = self.styles.get(pap.istd as usize) {
                    apply_pap(&mut pap, &st.papx);
                }
                apply_pap(&mut pap, g.get(2..).unwrap_or(&[]));
            }
            let base_chp = self.style_chp(pap.istd);
            let mut body = String::new();
            let mut open: Option<Chp> = None;
            let mut page_break = pap.page_break;
            let close = |body: &mut String, c: &Chp| {
                if c.iss == 1 {
                    body.push_str("</sup>");
                } else if c.iss == 2 {
                    body.push_str("</sub>");
                }
                body.push_str("</span>");
                if c.ins {
                    body.push_str("</ins>");
                }
                if c.del {
                    body.push_str("</del>");
                }
            };
            for &(c, cfc, cp) in &para {
                let mut chp = base_chp.clone();
                if let Some(g) = find_run(&self.chpx, cfc) {
                    apply_chp(&mut chp, g);
                }
                match c {
                    '\u{13}' => {
                        in_field.push((0, String::new()));
                        continue;
                    }
                    '\u{14}' => {
                        if let Some(l) = in_field.last_mut() {
                            l.0 = 1;
                            let code = l.1.trim().to_ascii_uppercase();
                            let mark = if !fields_marker {
                                None
                            } else if code.starts_with("PAGE") && !code.starts_with("PAGEREF") {
                                Some(MARK_PAGE)
                            } else if code.starts_with("NUMPAGES") {
                                Some(MARK_PAGES)
                            } else {
                                None
                            };
                            if let Some(m) = mark {
                                l.0 = 2;
                                body.push_str(&m.to_string());
                            }
                        }
                        continue;
                    }
                    '\u{15}' => {
                        in_field.pop();
                        continue;
                    }
                    _ => {}
                }
                if let Some(f) = in_field.last_mut() {
                    if f.0 == 0 {
                        f.1.push(c);
                        continue;
                    }
                    if f.0 == 2 {
                        continue;
                    }
                }
                if chp.hidden {
                    continue;
                }
                let piece: String = match c {
                    '\r' | '\u{7}' => continue,
                    '\u{b}' => "<br>".into(),
                    '\u{c}' => {
                        page_break = true;
                        continue;
                    }
                    '\t' => "\t".into(),
                    '\u{1e}' => "\u{2011}".into(),
                    '\u{1f}' => "\u{ad}".into(),
                    '\u{2}' if self.fn_refs.contains(&cp) => {
                        let n = self.fn_refs.iter().position(|&x| x == cp).unwrap_or(0) + 1;
                        format!("<sup><a id=\"fnref{n}\" href=\"#fn{n}\">{n}</a></sup>")
                    }
                    '\u{2}' if self.en_refs.contains(&cp) => {
                        let n = self.en_refs.iter().position(|&x| x == cp).unwrap_or(0) + 1;
                        format!("<sup><a id=\"enref{n}\" href=\"#en{n}\">{n}</a></sup>")
                    }
                    '\u{5}' if self.an_refs.iter().any(|a| a.0 == cp) => {
                        let i = self.an_refs.iter().position(|a| a.0 == cp).unwrap_or(0);
                        let text = match (self.an_txt.get(i), self.an_txt.get(i + 1)) {
                            (Some(&a), Some(&b)) => self.plain(a, b),
                            _ => String::new(),
                        };
                        format!("<mark class=\"comment\" data-author=\"{}\" data-time=\"\" title=\"{}\"></mark>", hesc(&self.an_refs[i].1), hesc(&text))
                    }
                    '\u{1}' if chp.special => match chp.pic.and_then(|o| picture(self.data, o)) {
                        Some(img) => {
                            let mime = if img.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
                            format!("<img src=\"data:{mime};base64,{}\">", b64_enc(&img))
                        }
                        None => continue,
                    },
                    '\u{2}' | '\u{5}' | '\u{8}' | '\u{1}' if chp.special => continue,
                    c if (c as u32) < 0x20 => continue,
                    c => hesc(&c.to_string()),
                };
                if open.as_ref() != Some(&chp) {
                    if let Some(o) = &open {
                        close(&mut body, o);
                    }
                    let mut css = String::new();
                    if chp.bold {
                        css.push_str("font-weight:bold;");
                    }
                    if chp.italic {
                        css.push_str("font-style:italic;");
                    }
                    let mut deco = Vec::new();
                    if chp.under {
                        deco.push("underline");
                    }
                    if chp.strike {
                        deco.push("line-through");
                    }
                    if !deco.is_empty() {
                        css.push_str(&format!("text-decoration:{};", deco.join(" ")));
                    }
                    if chp.caps {
                        css.push_str("text-transform:uppercase;");
                    }
                    if chp.small_caps {
                        css.push_str("font-variant-caps:small-caps;");
                    }
                    if chp.hps > 0 && chp.hps != 24 {
                        css.push_str(&format!("font-size:{}pt;", chp.hps as f32 / 2.0));
                    }
                    if let Some(col) = chp.color.filter(|c| *c != 0) {
                        css.push_str(&format!("color:#{col:06x};"));
                    }
                    if let Some(f) = chp.font.and_then(|f| self.fonts.get(f as usize)).filter(|f| !f.is_empty()) {
                        css.push_str(&format!("font-family:'{}';", hesc(f)));
                    }
                    if let Some(h) = ico(chp.highlight).filter(|_| chp.highlight > 1) {
                        css.push_str(&format!("background:#{h:06x};"));
                    }
                    if chp.ins || chp.del {
                        let au = self.rmark.get(chp.rev_ibst as usize).cloned().unwrap_or_default();
                        let tag = if chp.ins { "ins" } else { "del" };
                        body.push_str(&format!("<{tag} data-author=\"{}\" datetime=\"{}\">", hesc(&au), dttm_iso(chp.rev_dttm)));
                    }
                    body.push_str(&format!("<span style=\"{css}\">"));
                    if chp.iss == 1 {
                        body.push_str("<sup>");
                    } else if chp.iss == 2 {
                        body.push_str("<sub>");
                    }
                    open = Some(chp);
                }
                body.push_str(&piece);
            }
            if let Some(o) = &open {
                close(&mut body, o);
            }
            let last = para.last().map(|p| p.0);
            para.clear();
            // Tabellen
            if pap.in_table || last == Some('\u{7}') {
                if pap.ttp {
                    if !cell_html.is_empty() {
                        row_cells.push(std::mem::take(&mut cell_html));
                    }
                    table.add_row(std::mem::take(&mut row_cells), pap.tdef.as_deref().map(parse_tdef));
                    continue;
                }
                cell_html.push_str(&format!("<p>{body}</p>"));
                if last == Some('\u{7}') {
                    row_cells.push(std::mem::take(&mut cell_html));
                }
                continue;
            }
            if !row_cells.is_empty() || !cell_html.is_empty() {
                if !cell_html.is_empty() {
                    row_cells.push(std::mem::take(&mut cell_html));
                }
                table.add_row(std::mem::take(&mut row_cells), None);
            }
            html.push_str(&table.to_html());
            let st = self.styles.get(pap.istd as usize);
            let lvl = st.filter(|s| (1..=9).contains(&s.sti)).map(|s| s.sti as u8).or_else(|| {
                let n = st.map(|s| s.name.to_ascii_lowercase()).unwrap_or_default();
                n.strip_prefix("heading ").or_else(|| n.strip_prefix("überschrift ")).and_then(|v| v.trim().parse::<u8>().ok())
            }).or(pap.outline.map(|o| o + 1)).filter(|l| (1..=6).contains(l));
            let tag = match lvl {
                Some(l) => format!("h{l}"),
                None => "p".into(),
            };
            let mut css = String::new();
            if page_break {
                css.push_str("break-before:page;");
            }
            match pap.jc {
                1 => css.push_str("text-align:center;"),
                2 => css.push_str("text-align:right;"),
                3 | 4 => css.push_str("text-align:justify;"),
                _ => {}
            }
            let tw = |v: i32| v as f32 / 20.0;
            if pap.left != 0 {
                css.push_str(&format!("margin-left:{}pt;", tw(pap.left)));
            }
            if pap.right != 0 {
                css.push_str(&format!("margin-right:{}pt;", tw(pap.right)));
            }
            if pap.first != 0 {
                css.push_str(&format!("text-indent:{}pt;", tw(pap.first)));
            }
            if pap.before != 0 {
                css.push_str(&format!("margin-top:{}pt;", pap.before as f32 / 20.0));
            }
            if pap.after != 0 {
                css.push_str(&format!("margin-bottom:{}pt;", pap.after as f32 / 20.0));
            }
            if pap.ilfo > 0 {
                html.push_str(&format!("<ul><li style=\"{css}\">{body}</li></ul>\n"));
            } else {
                html.push_str(&format!("<{tag} style=\"{css}\">{body}</{tag}>\n"));
            }
        }
        if !row_cells.is_empty() {
            table.add_row(row_cells, None);
        }
        html.push_str(&table.to_html());
        html
    }

    /// Fuß-/Endnotentext (`from` = Beginn des Teildokuments) als Listeneinträge.
    fn notes(&self, kind: &str, from: usize, txt: &[usize], n: usize) -> String {
        if n == 0 {
            return String::new();
        }
        let (cls, k) = if kind == "end" { ("endnotes", "en") } else { ("footnotes", "fn") };
        let mut h = format!("<section class=\"{cls}\">\n<ol>\n");
        for i in 0..n {
            let (Some(&a), Some(&b)) = (txt.get(i), txt.get(i + 1)) else { break };
            let inner = self.render(from + a, from + b, false);
            let one = inner.matches("<p ").count() == 1 && inner.starts_with("<p ") && inner.trim_end().ends_with("</p>");
            let inner = if one {
                let s = inner.find('>').map(|p| p + 1).unwrap_or(0);
                let e = inner.rfind("</p>").unwrap_or(inner.len());
                inner[s..e].to_string()
            } else {
                inner
            };
            h.push_str(&format!("<li id=\"{k}{}\">{inner}</li>\n", i + 1));
        }
        h.push_str("</ol>\n</section>\n");
        h
    }
}

/// Wandelt eine `.doc`-Datei in HTML (mit Kopf-/Fußzeilen, Fuß-/Endnoten, Kommentaren, Änderungen und Seitenformat).
fn to_html(bytes: &[u8]) -> Result<String, String> {
    let c = Cfb::open(bytes).map_err(|_| "Das ist keine Word-97-Datei (.doc).".to_string())?;
    let wd = c.read("WordDocument").ok_or("Das ist keine Word-Datei: der Strom „WordDocument“ fehlt.")?;
    if u16_at(&wd, 0) != 0xA5EC {
        return Err("Das ist keine Word-97-Datei (Kennung fehlt). Ältere Word-Fassungen (Word 6/95) werden nicht unterstützt.".into());
    }
    let flags = u16_at(&wd, 0x0A);
    if flags & 0x0100 != 0 {
        return Err(super::encrypt::NEED_PASSWORD.to_string() + " Kennwortgeschützte .doc-Dateien kann OwnWrite nicht öffnen – bitte in Word ohne Kennwort speichern.");
    }
    let table = c.read(if flags & 0x0200 != 0 { "1Table" } else { "0Table" }).ok_or("Der Tabellenstrom fehlt.")?;
    let data = c.read("Data").unwrap_or_default();
    // FIB: FibBase (32), csw + FibRgW, cslw + FibRgLw, cbRgFcLcb + FibRgFcLcb
    let csw = u16_at(&wd, 32) as usize;
    let lw = 34 + csw * 2;
    let cslw = u16_at(&wd, lw) as usize;
    let rglw = lw + 2;
    let ccp = |i: usize| if i < cslw { u32_at(&wd, rglw + i * 4) as usize } else { 0 };
    let (ccp_text, ccp_ftn, ccp_hdd, ccp_mcr, ccp_atn, ccp_edn, ccp_txbx, ccp_htxbx) = (ccp(3), ccp(4), ccp(5), ccp(6), ccp(7), ccp(8), ccp(9), ccp(10));
    let total = (ccp_text + ccp_ftn + ccp_hdd + ccp_mcr + ccp_atn + ccp_edn + ccp_txbx + ccp_htxbx).min(40_000_000);
    let fcl = rglw + cslw * 4;
    let cb_fclcb = u16_at(&wd, fcl) as usize;
    let fclcb = fcl + 2;
    let pair = |i: usize| -> (usize, usize) {
        if i >= cb_fclcb {
            return (0, 0);
        }
        (u32_at(&wd, fclcb + 8 * i) as usize, u32_at(&wd, fclcb + 8 * i + 4) as usize)
    };
    let (fc_stsh, lcb_stsh) = pair(1);
    let (fc_chpx, lcb_chpx) = pair(12);
    let (fc_papx, lcb_papx) = pair(13);
    let (fc_ffn, lcb_ffn) = pair(15);
    let (fc_clx, lcb_clx) = pair(33);
    let styles = read_styles(&table, fc_stsh, lcb_stsh);
    let fonts = read_fonts(&table, fc_ffn, lcb_ffn);
    let chpx = read_fkps(&wd, &table, fc_chpx, lcb_chpx, false);
    let papx = read_fkps(&wd, &table, fc_papx, lcb_papx, true);
    // Stückliste
    let clx = table.get(fc_clx..fc_clx.saturating_add(lcb_clx).min(table.len())).unwrap_or(&[]);
    let mut i = 0;
    let mut pcdt: &[u8] = &[];
    while i < clx.len() {
        match clx[i] {
            1 => i += 3 + u16_at(clx, i + 1) as usize,
            2 => {
                let l = u32_at(clx, i + 1) as usize;
                pcdt = clx.get(i + 5..(i + 5 + l).min(clx.len())).unwrap_or(&[]);
                break;
            }
            _ => break,
        }
    }
    // (Zeichen, fc)
    let mut chars: Vec<(char, u32)> = Vec::new();
    if pcdt.len() >= 4 {
        let n = (pcdt.len() - 4) / 12;
        for k in 0..n {
            let (cp0, cp1) = (u32_at(pcdt, 4 * k) as usize, u32_at(pcdt, 4 * (k + 1)) as usize);
            let pcd = 4 * (n + 1) + 8 * k;
            let fcv = u32_at(pcdt, pcd + 2);
            let comp = fcv & 0x4000_0000 != 0;
            let fc = fcv & 0x3FFF_FFFF;
            for j in 0..cp1.saturating_sub(cp0).min(50_000_000) {
                if chars.len() >= total {
                    break;
                }
                if comp {
                    let o = fc as usize / 2 + j;
                    let Some(&b) = wd.get(o) else { break };
                    chars.push((cp1252(b), o as u32));
                } else {
                    let o = fc as usize + 2 * j;
                    if o + 1 >= wd.len() {
                        break;
                    }
                    chars.push((char::from_u32(u16_at(&wd, o) as u32).unwrap_or('\u{FFFD}'), o as u32));
                }
            }
        }
    } else {
        // ohne Stückliste: Text ab fcMin (FibBase 0x18)
        let fc_min = u32_at(&wd, 0x18) as usize;
        for j in 0..ccp_text {
            let o = fc_min + j;
            let Some(&b) = wd.get(o) else { break };
            chars.push((cp1252(b), o as u32));
        }
    }
    chars.truncate(total);
    // Teildokumente
    let ftn_at = ccp_text;
    let hdd_at = ftn_at + ccp_ftn;
    let atn_at = hdd_at + ccp_hdd + ccp_mcr;
    let edn_at = atn_at + ccp_atn;
    let (fc, l) = pair(2);
    let fn_refs: Vec<usize> = plc_cps(&table, fc, l, 2).into_iter().take(if l >= 4 { (l - 4) / 6 } else { 0 }).collect();
    let (fc, l) = pair(3);
    let fn_txt = plc_cps(&table, fc, l, 0);
    let (fc, l) = pair(46);
    let en_refs: Vec<usize> = plc_cps(&table, fc, l, 2).into_iter().take(if l >= 4 { (l - 4) / 6 } else { 0 }).collect();
    let (fc, l) = pair(47);
    let en_txt = plc_cps(&table, fc, l, 0);
    let (fc, l) = pair(36);
    let owners = read_owners(&table, fc, l);
    let (fc, l) = pair(4);
    let an_cps = plc_cps(&table, fc, l, 30);
    let n_an = if l >= 4 { (l - 4) / 34 } else { 0 };
    let an_refs: Vec<(usize, String)> = (0..n_an.min(an_cps.len()))
        .map(|k| {
            let at = fc + 4 * (n_an + 1) + 30 * k;
            let ibst = u16_at(&table, at + 20) as usize;
            let init = xst_at(&table, at).0;
            (an_cps[k], owners.get(ibst).filter(|s| !s.is_empty()).cloned().unwrap_or(init))
        })
        .collect();
    let (fc, l) = pair(5);
    let an_txt: Vec<usize> = plc_cps(&table, fc, l, 0).into_iter().map(|x| x + atn_at).collect();
    let (fc, l) = pair(51);
    let rmark = read_rmark(&table, fc, l);
    let dc = Dc { data: &data, chars, styles, fonts, chpx, papx, fn_refs, en_refs, an_refs, an_txt, rmark };
    // Kopf-/Fußzeilen des ersten Abschnitts: Geschichten 6.. = gerade Kopf, ungerade Kopf, gerade Fuß, ungerade Fuß, erste Kopf, erste Fuß
    let (fc, l) = pair(11);
    let hdd = plc_cps(&table, fc, l, 0);
    let story = |i: usize| -> Option<String> {
        let (&a, &b) = (hdd.get(i)?, hdd.get(i + 1)?);
        if b <= a + 1 || b > ccp_hdd + 1 {
            return None;
        }
        let h = dc.render(hdd_at + a, hdd_at + b, true);
        (!h.trim().is_empty() && dc.plain(hdd_at + a, hdd_at + b).chars().any(|c| !c.is_whitespace()) || h.contains("<img") || h.contains(MARK_PAGE)).then_some(h)
    };
    let header = story(7).or_else(|| story(6)).or_else(|| story(10));
    let footer = story(9).or_else(|| story(8)).or_else(|| story(11));
    let (fc, l) = pair(6);
    let secs = read_sections(&wd, &table, fc, l);
    let page = secs.first().and_then(|s| s.1);
    // Abschnitte: Seitenformat und Kopf-/Fußzeilen je Abschnitt (leere Geschichten erben vom vorigen Abschnitt);
    // aufeinanderfolgende gleiche Abschnitte bilden eine Gruppe
    let mut groups: Vec<SecGroup> = Vec::new();
    {
        let (mut eh, mut ef) = (header.clone(), footer.clone());
        for (k, (cp, pg)) in secs.iter().enumerate() {
            if *cp >= ccp_text {
                break;
            }
            if k > 0 {
                let base = 6 + 6 * k;
                eh = story(base + 1).or_else(|| story(base)).or_else(|| story(base + 4)).or(eh);
                ef = story(base + 3).or_else(|| story(base + 2)).or_else(|| story(base + 5)).or(ef);
            }
            let spec = SecGroup { cp: if k == 0 { 0 } else { *cp }, page: pg.or(page), header: eh.clone(), footer: ef.clone() };
            if groups.last().is_none_or(|g| !g.same_as(&spec)) {
                groups.push(spec);
            }
        }
    }
    let mut html = String::from("<html><head>");
    if page.is_some() || groups.len() > 1 {
        html.push_str("<style>");
        if let Some([w, h, t, r, b, le]) = page {
            html.push_str(&format!("@page{{size:{w}pt {h}pt;margin:{t}pt {r}pt {b}pt {le}pt}}"));
        }
        for (g, sg) in groups.iter().enumerate().skip(1) {
            let [w, h, t, r, b, le] = sg.page.unwrap_or([595.3, 841.9, 70.9, 70.9, 70.9, 70.9]);
            html.push_str(&format!("@page ow-sec{g}{{size:{w}pt {h}pt;margin:{t}pt {r}pt {b}pt {le}pt}}"));
        }
        html.push_str("</style>");
    }
    html.push_str("</head><body>\n");
    if let Some(h) = &header {
        html.push_str(&format!("<header class=\"owndraw-header\">\n{h}</header>\n"));
    }
    for (g, sg) in groups.iter().enumerate().skip(1) {
        if let Some(h) = &sg.header {
            html.push_str(&format!("<header class=\"owndraw-header\" data-page=\"ow-sec{g}\">\n{h}</header>\n"));
        }
        if let Some(f) = &sg.footer {
            html.push_str(&format!("<footer class=\"owndraw-footer\" data-page=\"ow-sec{g}\">\n{f}</footer>\n"));
        }
    }
    if groups.len() > 1 {
        for (g, sg) in groups.iter().enumerate() {
            let end = groups.get(g + 1).map_or(ccp_text, |n| n.cp.min(ccp_text));
            // Abschnittsende (Seitenwechsel-Zeichen) gehört nicht in den Text: der Wechsel kommt aus der Seitenvorlage
            let hi = if end > sg.cp && dc.chars.get(end - 1).is_some_and(|c| c.0 == '\u{c}') { end - 1 } else { end };
            if g > 0 {
                html.push_str(&format!("<p>{MARK_SEC}{g}</p>\n"));
            }
            html.push_str(&dc.render(sg.cp, hi, true));
        }
    } else {
        html.push_str(&dc.render(0, ccp_text, true));
    }
    html.push_str(&dc.notes("foot", ftn_at, &fn_txt, dc.fn_refs.len()));
    html.push_str(&dc.notes("end", edn_at, &en_txt, dc.en_refs.len()));
    if let Some(f) = &footer {
        html.push_str(&format!("<footer class=\"owndraw-footer\">\n{f}</footer>\n"));
    }
    html.push_str("</body></html>");
    Ok(html)
}

/// Ersetzt die Marker für Seitenzahl-Felder durch echte Felder.
fn markers_to_fields(doc: &mut Doc) {
    use crate::ownwrite::model::{Block, Field, Inline, Run};
    fn fix(p: &mut crate::ownwrite::model::Para) {
        if !p.runs.iter().any(|r| r.t.contains(MARK_PAGE) || r.t.contains(MARK_PAGES)) {
            return;
        }
        let mut out: Vec<Run> = Vec::new();
        for r in std::mem::take(&mut p.runs) {
            if !(r.t.contains(MARK_PAGE) || r.t.contains(MARK_PAGES)) {
                out.push(r);
                continue;
            }
            let mut buf = String::new();
            for c in r.t.chars() {
                if c == MARK_PAGE || c == MARK_PAGES {
                    if !buf.is_empty() {
                        out.push(Run::new(&std::mem::take(&mut buf), r.a.clone()));
                    }
                    let f = if c == MARK_PAGE { Field::PageNumber { offset: 0 } } else { Field::PageCount };
                    out.push(Run::inline(Inline::Field(f), r.a.clone()));
                } else {
                    buf.push(c);
                }
            }
            if !buf.is_empty() {
                out.push(Run::new(&buf, r.a.clone()));
            }
        }
        p.runs = out;
    }
    for st in doc.stories.values_mut() {
        for b in st.blocks.iter_mut() {
            if let Block::Para(p) = b {
                if p.runs.iter().any(|r| r.t.contains(MARK_PAGE) || r.t.contains(MARK_PAGES)) {
                    fix(std::sync::Arc::make_mut(p));
                }
            }
        }
    }
}


#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ownwrite::io::cfb;

    /// Baut eine kleine `.doc`-Datei: Text in einem Stück (8-Bit), Absatz- und Zeichenformate, Vorlagen.
    pub(crate) fn sample_doc(text: &str, bold_from: usize, bold_to: usize, heading_first: bool) -> Vec<u8> {
        // WordDocument: FIB (Platz bis 0x400), Text ab 0x400, FKP-Seiten ab 0x800/0xA00
        let mut wd = vec![0u8; 0xC00];
        wd[0..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
        wd[2..4].copy_from_slice(&0x00C1u16.to_le_bytes());
        wd[0x0A..0x0C].copy_from_slice(&0x0200u16.to_le_bytes()); // 1Table
        let csw = 14usize;
        wd[32..34].copy_from_slice(&(csw as u16).to_le_bytes());
        let lw = 34 + csw * 2;
        let cslw = 22usize;
        wd[lw..lw + 2].copy_from_slice(&(cslw as u16).to_le_bytes());
        let rglw = lw + 2;
        let bytes: Vec<u8> = text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect();
        wd[rglw + 12..rglw + 16].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
        let fcl = rglw + cslw * 4;
        let n_pairs = 93usize;
        wd[fcl..fcl + 2].copy_from_slice(&(n_pairs as u16).to_le_bytes());
        let fclcb = fcl + 2;
        let text_at = 0x400usize;
        wd[text_at..text_at + bytes.len()].copy_from_slice(&bytes);
        // Tabellenstrom
        let mut t: Vec<u8> = Vec::new();
        let set = |wd: &mut Vec<u8>, i: usize, fc: usize, lcb: usize| {
            wd[fclcb + 8 * i..fclcb + 8 * i + 4].copy_from_slice(&(fc as u32).to_le_bytes());
            wd[fclcb + 8 * i + 4..fclcb + 8 * i + 8].copy_from_slice(&(lcb as u32).to_le_bytes());
        };
        // Vorlagen: 0 Normal, 1 heading 1 (fett 16 pt)
        let st_at = t.len();
        let cb_base = 10u16;
        t.extend_from_slice(&4u16.to_le_bytes()); // cbStshi
        t.extend_from_slice(&2u16.to_le_bytes()); // cstd
        t.extend_from_slice(&cb_base.to_le_bytes());
        let mk = |sti: u16, name: &str, chpx: &[u8]| -> Vec<u8> {
            let mut s = vec![0u8; cb_base as usize];
            s[0..2].copy_from_slice(&sti.to_le_bytes());
            s[2..4].copy_from_slice(&((0x0FFFu16 << 4) | 1).to_le_bytes());
            s[4..6].copy_from_slice(&2u16.to_le_bytes());
            let u: Vec<u16> = name.encode_utf16().collect();
            s.extend_from_slice(&(u.len() as u16).to_le_bytes());
            for x in &u {
                s.extend_from_slice(&x.to_le_bytes());
            }
            s.extend_from_slice(&[0, 0]);
            if s.len() % 2 == 1 {
                s.push(0);
            }
            s.extend_from_slice(&2u16.to_le_bytes());
            s.extend_from_slice(&0u16.to_le_bytes());
            if s.len() % 2 == 1 {
                s.push(0);
            }
            s.extend_from_slice(&(chpx.len() as u16).to_le_bytes());
            s.extend_from_slice(chpx);
            let mut v = (s.len() as u16).to_le_bytes().to_vec();
            v.extend_from_slice(&s);
            v
        };
        t.extend_from_slice(&mk(0, "Normal", &[]));
        t.extend_from_slice(&mk(1, "heading 1", &[0x35, 0x08, 1, 0x43, 0x4A, 32, 0]));
        set(&mut wd, 1, st_at, t.len() - st_at);
        // Zeichen-FKP auf Seite 4 (0x800): fett für [bold_from, bold_to)
        let fc = |i: usize| (text_at + i) as u32;
        {
            let page = &mut wd[0x800..0xA00];
            let runs = [(0usize, bold_from, false), (bold_from, bold_to, true), (bold_to, bytes.len(), false)];
            page[511] = 3;
            for (r, (a, _, _)) in runs.iter().enumerate() {
                page[4 * r..4 * r + 4].copy_from_slice(&fc(*a).to_le_bytes());
            }
            page[12..16].copy_from_slice(&fc(bytes.len()).to_le_bytes());
            // Chpx bei Wort 200 (Byte 400): cb=3, sprmCFBold 1
            page[400] = 3;
            page[401..404].copy_from_slice(&[0x35, 0x08, 1]);
            page[16 + 1] = 200;
        }
        // Absatz-FKP auf Seite 5 (0xA00): erster Absatz istd 1 (falls gewünscht), Rest istd 0, mittig
        {
            let page = &mut wd[0xA00..0xC00];
            let first_end = bytes.iter().position(|&b| b == b'\r').map(|p| p + 1).unwrap_or(bytes.len());
            page[511] = 2;
            page[0..4].copy_from_slice(&fc(0).to_le_bytes());
            page[4..8].copy_from_slice(&fc(first_end).to_le_bytes());
            page[8..12].copy_from_slice(&fc(bytes.len()).to_le_bytes());
            // BxPap: Offset (Wörter) für Lauf 0 und 1
            page[12] = 200;
            page[12 + 13] = 210;
            // PapxInFkp bei 400: cb=2 → Länge 3: istd (2) + 1 Byte?  besser cb=0 + cb' Wörter
            page[400] = 0;
            page[401] = 1; // 2 Byte: istd
            page[402..404].copy_from_slice(&(if heading_first { 1u16 } else { 0 }).to_le_bytes());
            page[420] = 0;
            page[421] = 3; // 6 Byte: istd + sprmPJc 1 (3 Byte) + Füllbyte
            page[422..424].copy_from_slice(&0u16.to_le_bytes());
            page[424..427].copy_from_slice(&[0x03, 0x24, 1]);
        }
        let plc_c = t.len();
        t.extend_from_slice(&fc(0).to_le_bytes());
        t.extend_from_slice(&fc(bytes.len()).to_le_bytes());
        t.extend_from_slice(&4u32.to_le_bytes());
        set(&mut wd, 12, plc_c, 12);
        let plc_p = t.len();
        t.extend_from_slice(&fc(0).to_le_bytes());
        t.extend_from_slice(&fc(bytes.len()).to_le_bytes());
        t.extend_from_slice(&5u32.to_le_bytes());
        set(&mut wd, 13, plc_p, 12);
        // CLX: ein Stück, komprimiert
        let clx = t.len();
        t.push(2);
        let mut pcdt = Vec::new();
        pcdt.extend_from_slice(&0u32.to_le_bytes());
        pcdt.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        pcdt.extend_from_slice(&0u16.to_le_bytes());
        pcdt.extend_from_slice(&((((text_at * 2) as u32) | 0x4000_0000).to_le_bytes()));
        pcdt.extend_from_slice(&0u16.to_le_bytes());
        t.extend_from_slice(&(pcdt.len() as u32).to_le_bytes());
        t.extend_from_slice(&pcdt);
        set(&mut wd, 33, clx, t.len() - clx);
        cfb::write(&[("WordDocument", &wd), ("1Table", &t)])
    }

    #[test]
    fn doc_text_formate_und_tabelle() {
        let f = sample_doc("Titel\rEin fetter Satz.\rZelle A\u{7}Zelle B\u{7}\u{7}Schluss\r", 10, 16, true);
        assert!(is_doc(&f));
        let html = to_html(&f).unwrap();
        assert!(html.contains("<h1"), "{html}");
        assert!(html.contains("font-weight:bold;\">fette"), "{html}");
        assert!(html.contains("text-align:center"), "{html}");
        let (d, _) = import(&f).unwrap();
        let t = crate::ownwrite::io::text::fixtures::all_text(&d);
        assert!(t.contains("Titel") && t.contains("Ein fetter Satz.") && t.contains("Schluss"), "{t}");
        let p = crate::ownwrite::io::text::fixtures::para_with(&d, "Titel").unwrap();
        assert_eq!(p.style, "Überschrift 1");
    }

    /// Teile einer selbst gebauten Minimal-Datei (alle Texte Latin-1).
    #[derive(Default)]
    struct Mini<'a> {
        main: &'a str,
        notes: Vec<&'a str>,
        ends: Vec<&'a str>,
        header: &'a str,
        footer: &'a str,
        /// (Autor, Text)
        comments: Vec<(&'a str, &'a str)>,
        /// Breite, Höhe, oben, rechts, unten, links in Twips
        page: Option<[u16; 6]>,
        landscape: bool,
        /// Zweiter Abschnitt: Beginn (Zeichenposition im Haupttext), Seitenformat in Twips, Kopf- und Fußzeile
        sec2: Option<(usize, [u16; 6], &'a str, &'a str)>,
    }

    fn mini_doc(m: &Mini) -> Vec<u8> {
        let b8 = |s: &str| -> Vec<u8> { s.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect() };
        let mut text: Vec<u8> = b8(m.main);
        let main_len = text.len();
        // Referenzzeichen im Haupttext
        let refs: Vec<usize> = m.main.chars().enumerate().filter(|(_, c)| *c == '\u{2}').map(|(i, _)| i).collect();
        let an_refs: Vec<usize> = m.main.chars().enumerate().filter(|(_, c)| *c == '\u{5}').map(|(i, _)| i).collect();
        let sub = |items: &[&str], text: &mut Vec<u8>, lead: u8| -> (Vec<u32>, usize) {
            let start = text.len();
            let mut cps = vec![0u32];
            for it in items {
                text.push(lead);
                text.extend(b8(it));
                text.push(b'\r');
                cps.push((text.len() - start) as u32);
            }
            let tot = text.len() - start;
            cps.push(tot as u32 + 1);
            (cps, tot)
        };
        let (ftn_cps, ccp_ftn) = sub(&m.notes, &mut text, 2);
        // Kopf-/Fußzeilen: 6 leere Trenner, dann je Abschnitt 6 Geschichten
        let hdd_start = text.len();
        let mut hcps = vec![0u32];
        let mut stories: Vec<&str> = vec!["", "", "", "", "", "", "", m.header, "", m.footer, "", ""];
        if let Some((_, _, h2, f2)) = m.sec2 {
            stories.extend(["", h2, "", f2, "", ""]);
        }
        for st in stories {
            if !st.is_empty() {
                text.extend(b8(st));
                text.push(b'\r');
            }
            hcps.push((text.len() - hdd_start) as u32);
        }
        hcps.push(hcps.last().copied().unwrap_or(0) + 1);
        let ccp_hdd = text.len() - hdd_start;
        let atn: Vec<&str> = m.comments.iter().map(|c| c.1).collect();
        let (atn_cps, ccp_atn) = sub(&atn, &mut text, 5);
        let (edn_cps, ccp_edn) = sub(&m.ends, &mut text, 2);
        let mut wd = vec![0u8; 0x400];
        wd[0..2].copy_from_slice(&0xA5ECu16.to_le_bytes());
        wd[0x0A..0x0C].copy_from_slice(&0x0200u16.to_le_bytes());
        let csw = 14usize;
        wd[32..34].copy_from_slice(&(csw as u16).to_le_bytes());
        let lw = 34 + csw * 2;
        let cslw = 22usize;
        wd[lw..lw + 2].copy_from_slice(&(cslw as u16).to_le_bytes());
        let rglw = lw + 2;
        let put32 = |wd: &mut Vec<u8>, o: usize, v: u32| wd[o..o + 4].copy_from_slice(&v.to_le_bytes());
        put32(&mut wd, rglw + 12, main_len as u32);
        put32(&mut wd, rglw + 16, ccp_ftn as u32);
        put32(&mut wd, rglw + 20, ccp_hdd as u32);
        put32(&mut wd, rglw + 28, ccp_atn as u32);
        put32(&mut wd, rglw + 32, ccp_edn as u32);
        let fcl = rglw + cslw * 4;
        let n_pairs = 93usize;
        wd[fcl..fcl + 2].copy_from_slice(&(n_pairs as u16).to_le_bytes());
        let fclcb = fcl + 2;
        let text_at = 0x400usize;
        wd.extend_from_slice(&text);
        if wd.len() % 2 == 1 {
            wd.push(0);
        }
        let sepx_at = wd.len();
        let mut t: Vec<u8> = Vec::new();
        let set = |wd: &mut Vec<u8>, i: usize, fc: usize, lcb: usize| {
            wd[fclcb + 8 * i..fclcb + 8 * i + 4].copy_from_slice(&(fc as u32).to_le_bytes());
            wd[fclcb + 8 * i + 4..fclcb + 8 * i + 8].copy_from_slice(&(lcb as u32).to_le_bytes());
        };
        // Abschnittseigenschaften
        if let Some(p) = m.page {
            let mut g: Vec<u8> = Vec::new();
            for (sp, v) in [(0xB01Fu16, p[0]), (0xB020, p[1]), (0x9023, p[2]), (0xB022, p[3]), (0x9024, p[4]), (0xB021, p[5])] {
                g.extend_from_slice(&sp.to_le_bytes());
                g.extend_from_slice(&v.to_le_bytes());
            }
            if m.landscape {
                g.extend_from_slice(&[0x1D, 0x30, 2]);
            }
            wd.extend_from_slice(&(g.len() as u16).to_le_bytes());
            wd.extend_from_slice(&g);
            let sed = t.len();
            let mut sepxs = vec![sepx_at];
            let mut cps = vec![0u32];
            if let Some((cp, p2, _, _)) = m.sec2 {
                let at = wd.len();
                let mut g: Vec<u8> = Vec::new();
                for (sp, v) in [(0xB01Fu16, p2[0]), (0xB020, p2[1]), (0x9023, p2[2]), (0xB022, p2[3]), (0x9024, p2[4]), (0xB021, p2[5])] {
                    g.extend_from_slice(&sp.to_le_bytes());
                    g.extend_from_slice(&v.to_le_bytes());
                }
                wd.extend_from_slice(&(g.len() as u16).to_le_bytes());
                wd.extend_from_slice(&g);
                sepxs.push(at);
                cps.push(cp as u32);
            }
            cps.push(main_len as u32);
            for c in &cps {
                t.extend_from_slice(&c.to_le_bytes());
            }
            for at in &sepxs {
                t.extend_from_slice(&0u16.to_le_bytes());
                t.extend_from_slice(&(*at as u32).to_le_bytes());
                t.extend_from_slice(&0u16.to_le_bytes());
                t.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            }
            set(&mut wd, 6, sed, t.len() - sed);
        }
        let plc = |t: &mut Vec<u8>, cps: &[u32], data: &[u8]| -> (usize, usize) {
            let at = t.len();
            for c in cps {
                t.extend_from_slice(&c.to_le_bytes());
            }
            t.extend_from_slice(data);
            (at, t.len() - at)
        };
        if !m.notes.is_empty() {
            let refcps: Vec<u32> = refs.iter().take(m.notes.len()).map(|&x| x as u32).chain([main_len as u32 + 1]).collect();
            let (a, l) = plc(&mut t, &refcps, &vec![0u8; 2 * m.notes.len()]);
            set(&mut wd, 2, a, l);
            let (a, l) = plc(&mut t, &ftn_cps, &[]);
            set(&mut wd, 3, a, l);
        }
        if !m.ends.is_empty() {
            let refcps: Vec<u32> = refs.iter().skip(m.notes.len()).take(m.ends.len()).map(|&x| x as u32).chain([main_len as u32 + 1]).collect();
            let (a, l) = plc(&mut t, &refcps, &vec![0u8; 2 * m.ends.len()]);
            set(&mut wd, 46, a, l);
            let (a, l) = plc(&mut t, &edn_cps, &[]);
            set(&mut wd, 47, a, l);
        }
        if !m.header.is_empty() || !m.footer.is_empty() {
            let (a, l) = plc(&mut t, &hcps, &[]);
            set(&mut wd, 11, a, l);
        }
        if !m.comments.is_empty() {
            // Autorenliste
            let og = t.len();
            for (au, _) in &m.comments {
                let u: Vec<u16> = au.encode_utf16().collect();
                t.extend_from_slice(&(u.len() as u16).to_le_bytes());
                for x in u {
                    t.extend_from_slice(&x.to_le_bytes());
                }
            }
            set(&mut wd, 36, og, t.len() - og);
            let mut data = Vec::new();
            for i in 0..m.comments.len() {
                let mut e = vec![0u8; 30];
                e[20..22].copy_from_slice(&(i as u16).to_le_bytes());
                data.extend_from_slice(&e);
            }
            let cps: Vec<u32> = an_refs.iter().take(m.comments.len()).map(|&x| x as u32).chain([main_len as u32 + 1]).collect();
            let (a, l) = plc(&mut t, &cps, &data);
            set(&mut wd, 4, a, l);
            let (a, l) = plc(&mut t, &atn_cps, &[]);
            set(&mut wd, 5, a, l);
        }
        // CLX: ein Stück, komprimiert
        let clx = t.len();
        t.push(2);
        let mut pcdt = Vec::new();
        pcdt.extend_from_slice(&0u32.to_le_bytes());
        pcdt.extend_from_slice(&(text.len() as u32).to_le_bytes());
        pcdt.extend_from_slice(&0u16.to_le_bytes());
        pcdt.extend_from_slice(&(((text_at * 2) as u32) | 0x4000_0000).to_le_bytes());
        pcdt.extend_from_slice(&0u16.to_le_bytes());
        t.extend_from_slice(&(pcdt.len() as u32).to_le_bytes());
        t.extend_from_slice(&pcdt);
        set(&mut wd, 33, clx, t.len() - clx);
        cfb::write(&[("WordDocument", &wd), ("1Table", &t)])
    }

    #[test]
    fn doc_fussnoten_endnoten_kommentare() {
        let f = mini_doc(&Mini { main: "Satz eins\u{2} und zwei\u{2} mit Kommentar\u{5}.\rZweiter Absatz\u{2}.\r", notes: vec!["Erste Fußnote", "Zweite Fußnote"], ends: vec!["Eine Endnote"], comments: vec![("Erika", "Bitte prüfen")], ..Mini::default() });
        let (d, _) = import(&f).unwrap();
        crate::ownwrite::io::text::fixtures::check(&d);
        assert_eq!(d.notes.values().filter(|n| !n.end).count(), 2);
        assert_eq!(d.notes.values().filter(|n| n.end).count(), 1);
        let t = crate::ownwrite::io::text::fixtures::all_text(&d);
        assert!(t.contains("Erste Fußnote") && t.contains("Zweite Fußnote") && t.contains("Eine Endnote"), "{t}");
        assert_eq!(d.comments.len(), 1);
        assert_eq!(d.comments[0].author, "Erika");
        assert_eq!(d.comments[0].text, "Bitte prüfen");
    }

    #[test]
    fn doc_kopf_fusszeile_seitenformat() {
        let f = mini_doc(&Mini { main: "Inhalt\r", header: "Kopf des Dokuments", footer: "Seite \u{13}PAGE\u{14}1\u{15} von \u{13}NUMPAGES\u{14}1\u{15}", page: Some([16838, 11906, 1134, 1000, 850, 1200]), landscape: true, ..Mini::default() });
        let (d, _) = import(&f).unwrap();
        crate::ownwrite::io::text::fixtures::check(&d);
        let ps = &d.styles.page_or_default("Standard").p;
        assert!(ps.header.on && ps.footer.on, "Kopf/Fuß an");
        assert!(d.story(ps.header.story).plain().contains("Kopf des Dokuments"));
        let foot = d.story(ps.footer.story);
        assert!(foot.plain().contains("Seite "), "{}", foot.plain());
        let fields: Vec<_> = foot.blocks.iter().filter_map(|b| b.as_para()).flat_map(|p| p.runs.iter()).filter_map(|r| r.a.inl.clone()).collect();
        assert!(fields.iter().any(|i| matches!(i, crate::ownwrite::model::Inline::Field(crate::ownwrite::model::Field::PageNumber { .. }))));
        assert!(fields.iter().any(|i| matches!(i, crate::ownwrite::model::Inline::Field(crate::ownwrite::model::Field::PageCount))));
        assert!((ps.w - 841.9).abs() < 0.2 && (ps.h - 595.3).abs() < 0.2, "{} x {}", ps.w, ps.h);
        assert!((ps.mt - 56.7).abs() < 0.2 && (ps.ml - 60.0).abs() < 0.2 && (ps.mr - 50.0).abs() < 0.2 && (ps.mb - 42.5).abs() < 0.2, "{} {} {} {}", ps.mt, ps.ml, ps.mr, ps.mb);
    }

    #[test]
    fn doc_abschnitte_mit_eigener_seitenvorlage_und_kopfzeile() {
        let main = "Erster Abschnitt\r\u{c}Zweiter Abschnitt\rNoch ein Absatz\r";
        let cp = main.find('\u{c}').unwrap() + 1;
        let f = mini_doc(&Mini { main, header: "Kopf eins", footer: "Fuss eins", page: Some([11906, 16838, 1134, 1134, 1134, 1134]), sec2: Some((cp, [16838, 11906, 850, 850, 850, 850], "Kopf zwei", "Fuss zwei")), ..Mini::default() });
        let (d, _) = import(&f).unwrap();
        crate::ownwrite::io::text::fixtures::check(&d);
        let p1 = &d.styles.page_or_default("Standard").p;
        assert!((p1.w - 595.3).abs() < 0.2 && d.story(p1.header.story).plain().contains("Kopf eins"));
        let st = d.styles.page_style("Abschnitt 1").expect("Seitenvorlage des zweiten Abschnitts");
        let p2 = &st.p;
        assert!((p2.w - 841.9).abs() < 0.2 && (p2.h - 595.3).abs() < 0.2, "{} x {}", p2.w, p2.h);
        assert!(p2.header.on && d.story(p2.header.story).plain().contains("Kopf zwei"));
        assert!(p2.footer.on && d.story(p2.footer.story).plain().contains("Fuss zwei"));
        // der zweite Abschnitt beginnt auf neuer Seite mit der neuen Vorlage
        let para = crate::ownwrite::io::text::fixtures::para_with(&d, "Zweiter Abschnitt").unwrap();
        assert_eq!(para.p.page_style.as_deref(), Some("Abschnitt 1"));
        assert_eq!(para.p.break_before, Some(crate::ownwrite::props::Break::Page));
        assert!(!crate::ownwrite::io::text::fixtures::all_text(&d).contains('\u{E012}'));
        // gleiche Abschnitte werden nicht getrennt
        let f = mini_doc(&Mini { main, header: "Kopf eins", page: Some([11906, 16838, 1134, 1134, 1134, 1134]), sec2: Some((cp, [11906, 16838, 1134, 1134, 1134, 1134], "", "")), ..Mini::default() });
        let (d, _) = import(&f).unwrap();
        assert!(d.styles.page_style("Abschnitt 1").is_none());
    }

    #[test]
    fn doc_tabelle_mit_raster_und_verbund() {
        // Zeile 1: A | B (zwei Spalten); Zeile 2: eine Zelle über beide Spalten
        let tdef = |xs: &[i16], tc: &[(u16, u16)]| -> Vec<u8> {
            let mut v = vec![tc.len() as u8];
            for x in xs {
                v.extend_from_slice(&x.to_le_bytes());
            }
            for (flags, bw) in tc {
                v.extend_from_slice(&flags.to_le_bytes());
                v.extend_from_slice(&[0, 0]);
                for _ in 0..4 {
                    v.extend_from_slice(&[*bw as u8, 1, 0, 0]);
                }
            }
            v
        };
        let t1 = parse_tdef(&tdef(&[0, 2000, 5000], &[(0, 1), (0, 1)]));
        assert_eq!(t1.xs, vec![0, 2000, 5000]);
        assert!(t1.tc.iter().all(|c| c.2));
        let mut acc = TableAcc::default();
        acc.add_row(vec!["<p>A</p>".into(), "<p>B</p>".into()], Some(t1));
        let t2 = parse_tdef(&tdef(&[0, 2000, 5000], &[(1, 1), (2, 1)]));
        acc.add_row(vec!["<p>AB</p>".into(), String::new()], Some(t2));
        let h = acc.to_html();
        assert!(h.contains("width:100pt;") && h.contains("width:150pt;"), "{h}");
        assert!(h.contains("colspan=\"2\""), "{h}");
        // senkrecht verbunden
        let mut acc = TableAcc::default();
        let flags_v1 = 1u16 << 5;
        let flags_v2 = 2u16 << 5;
        let first = parse_tdef(&tdef(&[0, 1000, 2000], &[(flags_v1, 1), (0, 1)]));
        let second = parse_tdef(&tdef(&[0, 1000, 2000], &[(flags_v2, 1), (0, 1)]));
        acc.add_row(vec!["<p>A</p>".into(), "<p>B</p>".into()], Some(first));
        acc.add_row(vec![String::new(), "<p>D</p>".into()], Some(second));
        let h = acc.to_html();
        assert!(h.contains("rowspan=\"2\""), "{h}");
        assert_eq!(h.matches("<td").count(), 3, "{h}");
    }

    #[test]
    fn doc_zeit_und_autoren_der_aenderungen() {
        assert_eq!(dttm_iso((2026 - 1900) << 20 | 11 << 16 | 30 << 11 | 14 << 6 | 5), "2026-11-30T14:05");
        assert_eq!(dttm_iso(0), "");
        // Änderungsliste: Sttb mit zwei Namen
        let mut t = vec![0xFF, 0xFF, 2, 0, 0, 0];
        for n in ["Anna", "Bert"] {
            let u: Vec<u16> = n.encode_utf16().collect();
            t.extend_from_slice(&(u.len() as u16).to_le_bytes());
            for x in u {
                t.extend_from_slice(&x.to_le_bytes());
            }
        }
        assert_eq!(read_rmark(&t, 0, t.len()), vec!["Anna".to_string(), "Bert".to_string()]);
    }

    #[test]
    fn doc_kaputt_ohne_absturz() {
        assert!(import(b"nichts").is_err());
        let f = sample_doc("Hallo\rWelt\r", 0, 3, false);
        assert!(import(&f).is_ok());
        let mut seed = 9u64;
        for _ in 0..150 {
            let mut g = f.clone();
            for _ in 0..10 {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                let i = 512 + (seed >> 33) as usize % (g.len() - 512);
                g[i] = (seed >> 7) as u8;
            }
            let _ = import(&g);
        }
        // Verschlüsselt-Kennzeichen
        let c = Cfb::open(&f).unwrap();
        let mut wd = c.read("WordDocument").unwrap();
        wd[0x0A] |= 0x00;
        wd[0x0B] |= 0x01;
        let t = c.read("1Table").unwrap();
        let g = cfb::write(&[("WordDocument", &wd), ("1Table", &t)]);
        assert!(import(&g).unwrap_err().contains("Kennwort"));
    }
}
