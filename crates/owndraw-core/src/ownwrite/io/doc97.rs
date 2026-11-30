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
fn sprms(g: &[u8]) -> Vec<(u16, &[u8])> {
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
    Ok(super::html::import(&html))
}

/// Wandelt eine `.doc`-Datei in HTML.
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
    let ccp_text = u32_at(&wd, rglw + 3 * 4) as usize;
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
                if chars.len() >= ccp_text {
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
    chars.truncate(ccp_text.max(0));
    // Absätze bilden
    let style_chp = |istd: u16| -> Chp {
        let mut chain = Vec::new();
        let mut s = istd as usize;
        for _ in 0..12 {
            let Some(st) = styles.get(s) else { break };
            chain.push(s);
            if st.base == 0x0FFF || st.base as usize == s {
                break;
            }
            s = st.base as usize;
        }
        let mut c = Chp::default();
        for &k in chain.iter().rev() {
            apply_chp(&mut c, &styles[k].chpx);
        }
        c
    };
    let mut html = String::from("<html><body>\n");
    let mut para: Vec<(char, u32)> = Vec::new();
    let mut table_rows: Vec<Vec<String>> = Vec::new();
    let mut row_cells: Vec<String> = Vec::new();
    let mut cell_html = String::new();
    let mut in_field: Vec<u8> = Vec::new(); // 0 = Befehl, 1 = Ergebnis
    let flush_table = |html: &mut String, rows: &mut Vec<Vec<String>>| {
        if rows.is_empty() {
            return;
        }
        html.push_str("<table border=\"1\" style=\"border-collapse:collapse\">\n");
        for r in rows.drain(..) {
            html.push_str("<tr>");
            for c in r {
                html.push_str(&format!("<td>{c}</td>"));
            }
            html.push_str("</tr>\n");
        }
        html.push_str("</table>\n");
    };
    let mut k = 0;
    while k < chars.len() {
        let (ch, fc) = chars[k];
        para.push((ch, fc));
        k += 1;
        if !matches!(ch, '\r' | '\u{7}') && k < chars.len() {
            continue;
        }
        // Absatzformat am Absatzende
        let mut pap = Pap::default();
        if let Some(g) = find_run(&papx, fc) {
            pap.istd = u16_at(g, 0);
            if let Some(st) = styles.get(pap.istd as usize) {
                apply_pap(&mut pap, &st.papx);
            }
            apply_pap(&mut pap, g.get(2..).unwrap_or(&[]));
        }
        let base_chp = style_chp(pap.istd);
        // Inhalt als HTML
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
        };
        for &(c, cfc) in &para {
            let mut chp = base_chp.clone();
            if let Some(g) = find_run(&chpx, cfc) {
                apply_chp(&mut chp, g);
            }
            match c {
                '\u{13}' => {
                    in_field.push(0);
                    continue;
                }
                '\u{14}' => {
                    if let Some(l) = in_field.last_mut() {
                        *l = 1;
                    }
                    continue;
                }
                '\u{15}' => {
                    in_field.pop();
                    continue;
                }
                _ => {}
            }
            if in_field.last() == Some(&0) {
                continue;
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
                '\u{1}' if chp.special => match chp.pic.and_then(|o| picture(&data, o)) {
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
                if let Some(f) = chp.font.and_then(|f| fonts.get(f as usize)).filter(|f| !f.is_empty()) {
                    css.push_str(&format!("font-family:'{}';", hesc(f)));
                }
                if let Some(h) = ico(chp.highlight).filter(|_| chp.highlight > 1) {
                    css.push_str(&format!("background:#{h:06x};"));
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
                // Zeilenende
                if !cell_html.is_empty() {
                    row_cells.push(std::mem::take(&mut cell_html));
                }
                table_rows.push(std::mem::take(&mut row_cells));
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
            table_rows.push(std::mem::take(&mut row_cells));
        }
        flush_table(&mut html, &mut table_rows);
        // Absatz
        let st = styles.get(pap.istd as usize);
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
        table_rows.push(row_cells);
    }
    flush_table(&mut html, &mut table_rows);
    html.push_str("</body></html>");
    Ok(html)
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
