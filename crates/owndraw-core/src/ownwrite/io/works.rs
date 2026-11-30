//! Microsoft-Works-Textdokumente lesen (`.wps`).
//!
//! * **Works 4 und Word-für-Works** (Verbunddatei mit dem Strom `MN0`) sowie Dateien im verwandten Word-für-DOS-/Write-
//!   Aufbau (ohne Verbunddatei, Kennung `31 BE`): Kopf mit Textende (`fcMac`) und Seitennummern der Formatierungsseiten;
//!   Text ab `0x100` (Works) bzw. `0x80`; Formatierungsseiten (FDP) zu 128 Byte mit Startposition, Einträgen
//!   (Ende, Lage der Eigenschaften) und Zählbyte am Seitenende. Zeichenformat: fett, kursiv, Schriftnummer, Größe in halben
//!   Punkten, unterstrichen, durchgestrichen, hoch-/tiefgestellt; Absatzformat: Ausrichtung, Einzüge links/rechts/erste
//!   Zeile, Zeilenabstand, Abstand davor/danach, Tabulatoren (Art und Füllzeichen) und die Kennzeichnung als Kopf- bzw.
//!   Fußzeile; Schriftnamen aus der Schrifttabelle.
//! * **Works 5 bis 9** (Verbunddatei mit dem Strom `CONTENTS`, Kennung `CHNKWKS`): Inhaltsverzeichnis `CHNKINK` mit
//!   benannten Abschnitten (Name, Lage, Länge). `TEXT` enthält den Text (UTF-16), `FDPC`/`FDPP` die Formatierungsseiten
//!   für Zeichen und Absätze (512 Byte wie bei Word 97: Positionen, Verweise, Eigenschaftslisten als Sprms), `FONT` die
//!   Schriftnamen. Übernommen werden fett, kursiv, unterstrichen (auch doppelt), durchgestrichen, Kapitälchen, Großbuchstaben,
//!   verborgen, hoch/tief, Größe, Farbe, Schriftart; Ausrichtung, Einzüge, Abstände, Zeilenabstand, Seitenumbruch davor,
//!   Tabulatoren; Tabellen über Zellenendezeichen (`0x07`) und das Zeilenende-Merkmal der Absätze.
//! * Alles andere (ältere Works-Fassungen, unbekannter Aufbau): Text aus dem Inhaltsstrom bzw. der Datei (8-Bit oder
//!   UTF-16), Absätze nach den Zeilenenden.
//!
//! Nicht übernommen: Bilder und eingebettete Objekte (auch Tabellen, die Works 4 als Objekt ablegt), Kopf-/Fußzeilen und
//! Fußnoten von Works 5–9 (deren Ablage ist nicht beschrieben), Formatvorlagen.

use super::cfb::Cfb;
use super::fremdbau::{Ausr, Bau, Zf};
use super::Images;
use crate::ownwrite::model::Doc;
use crate::ownwrite::TabKind;

fn u16_at(b: &[u8], o: usize) -> u16 {
    b.get(o..o.wrapping_add(2)).filter(|s| s.len() == 2).map(|s| u16::from_le_bytes([s[0], s[1]])).unwrap_or(0)
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o.wrapping_add(4)).filter(|s| s.len() == 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0)
}

fn ausr(jc: u8) -> Ausr {
    match jc {
        1 => Ausr::Mitte,
        2 => Ausr::Rechts,
        3 | 4 | 5 => Ausr::Block,
        _ => Ausr::Links,
    }
}

fn tab_art(j: u8) -> TabKind {
    match j & 7 {
        1 => TabKind::Center,
        2 => TabKind::Right,
        3 => TabKind::Decimal,
        _ => TabKind::Left,
    }
}

fn leader(l: u8) -> Option<char> {
    match l & 7 {
        1 => Some('.'),
        2 => Some('-'),
        3 | 4 => Some('_'),
        _ => None,
    }
}

/// Formatierungsläufe: [von, bis) in Dateipositionen, Eigenschaften (`None` = Vorgabe).
type Laeufe = Vec<(usize, usize, Option<Vec<u8>>)>;

fn lauf_at(l: &Laeufe, fc: usize) -> Option<&[u8]> {
    let k = l.partition_point(|r| r.1 <= fc);
    l.get(k).filter(|r| r.0 <= fc).and_then(|r| r.2.as_deref())
}

// ---------------------------------------------------------------- Works 4 / Word für DOS / Write

/// Formatierungsseite zu 128 Byte: Startposition, Einträge (Ende, Lage der Eigenschaften ab Byte 4), Zählbyte bei 127.
fn fdp128(p: &[u8], out: &mut Laeufe) {
    if p.len() < 128 {
        return;
    }
    let mut from = u32_at(p, 0) as usize;
    let n = (p[127] as usize).min(20);
    for k in 0..n {
        let lim = u32_at(p, 4 + 6 * k) as usize;
        let bf = u16_at(p, 8 + 6 * k) as usize;
        let prop = if bf == 0xFFFF {
            None
        } else {
            let o = 4 + bf;
            let cch = *p.get(o).unwrap_or(&0) as usize;
            p.get(o + 1..(o + 1 + cch).min(127)).map(|s| s.to_vec())
        };
        if lim > from {
            out.push((from, lim, prop));
        }
        from = lim;
    }
}

/// Schrifttabelle: Anzahl, dann Einträge (Länge, Familie, Name mit Nullbyte); `FFFF` = weiter auf der nächsten Seite.
fn fonts128(d: &[u8], pn: usize) -> Vec<String> {
    let mut v = Vec::new();
    if pn == 0 {
        return v;
    }
    let mut p = pn.saturating_mul(128) + 2;
    while v.len() < 256 && p + 2 <= d.len() {
        let cb = u16_at(d, p) as usize;
        if cb == 0 {
            break;
        }
        if cb == 0xFFFF {
            p = (p / 128 + 1) * 128;
            continue;
        }
        let name = d.get(p + 3..(p + 2 + cb).min(d.len())).unwrap_or(&[]);
        let name: String = name.iter().take_while(|&&c| c != 0).map(|&c| super::text::cp1252(c)).collect();
        v.push(name.trim().to_string());
        p += 2 + cb;
    }
    v
}

/// Zeichenformat (Write-Aufbau): 1 fett/kursiv/Schrift, 2 Größe (halbe Punkte), 3 unterstrichen/durchgestrichen,
/// 4 Schrift-Zusatzbits, 5 Hoch-/Tiefstellung.
fn chp4(p: Option<&[u8]>, fonts: &[String]) -> Zf {
    let mut a = [0u8, 0, 24, 0, 0, 0];
    for (k, x) in p.unwrap_or(&[]).iter().take(6).enumerate() {
        a[k] = *x;
    }
    let ftc = (a[1] >> 2) as usize | ((a[4] & 7) as usize) << 6;
    Zf {
        bold: a[1] & 1 != 0,
        italic: a[1] & 2 != 0,
        under: a[3] & 1 != 0,
        strike: a[3] & 2 != 0,
        sup: (1..128).contains(&a[5]),
        sub: a[5] >= 128,
        size: (a[2] >= 2).then_some(a[2] as f32 / 2.0),
        font: fonts.get(ftc).filter(|f| !f.is_empty()).cloned(),
        ..Zf::default()
    }
}

/// Absatzformat (Write-Aufbau): 1 Ausrichtung, 4 rechts, 6 links, 8 erste Zeile, 10 Zeilenabstand (240 = einfach),
/// 12 davor, 14 danach (Twips), 16 Kopf-/Fußzeilenkennung, ab 22 vierzehn Tabulatoren (Position, Art/Füllzeichen, frei).
fn pap4(p: Option<&[u8]>) -> (super::fremdbau::Af, u8) {
    let mut a = [0u8; 78];
    a[10] = 240;
    for (k, x) in p.unwrap_or(&[]).iter().take(78).enumerate() {
        a[k] = *x;
    }
    let tw = |o: usize| u16_at(&a, o) as i16 as f32 / 20.0;
    let mut af = super::fremdbau::Af { align: ausr(a[1] & 3), mr: tw(4), ml: tw(6), ti: tw(8), sb: tw(12), sa: tw(14), ..Default::default() };
    let line = u16_at(&a, 10) as i16;
    if line > 0 {
        af.lh = Some(line as f32 / 240.0);
    }
    for t in 0..14 {
        let dxa = u16_at(&a, 22 + 4 * t);
        if dxa == 0 {
            break;
        }
        let k = a[24 + 4 * t];
        af.tabs.push((dxa as f32 / 20.0, tab_art(k), leader(k >> 3)));
    }
    (af, a[16])
}

/// Works 4 (`MN0`, Text ab `0x100`) bzw. Write/Word für DOS (Text ab `0x80`).
fn wps4(d: &[u8], ts: usize) -> Option<Bau> {
    let mut fc_mac = u32_at(d, 0x0E) as usize;
    if !(fc_mac > ts && fc_mac <= d.len()) {
        fc_mac = u32_at(d, 0x26) as usize;
    }
    if !(fc_mac > ts && fc_mac <= d.len()) {
        return None;
    }
    let pages = d.len().div_ceil(128);
    let pn_char = fc_mac.div_ceil(128);
    let pn_para = u16_at(d, 0x12) as usize;
    let nach = |pn: usize| [0x14, 0x16, 0x18, 0x1A, 0x1C].iter().map(|&o| u16_at(d, o) as usize).filter(|&p| p > pn).min().unwrap_or(pages).min(pages);
    let mut chp: Laeufe = Vec::new();
    let mut pap: Laeufe = Vec::new();
    let chp_end = if pn_para > pn_char { pn_para } else { nach(pn_char) };
    for pn in (pn_char..chp_end.min(pages)).take(4096) {
        fdp128(d.get(pn * 128..pn * 128 + 128).unwrap_or(&[]), &mut chp);
    }
    if pn_para >= pn_char {
        for pn in (pn_para..nach(pn_para)).take(4096) {
            fdp128(d.get(pn * 128..pn * 128 + 128).unwrap_or(&[]), &mut pap);
        }
    }
    chp.sort_by_key(|r| r.0);
    pap.sort_by_key(|r| r.0);
    let fonts = fonts128(d, u16_at(d, 0x1C) as usize);
    let text = &d[ts..fc_mac];
    let mut bau = Bau::new();
    let mut kopf = Bau::new();
    let mut fuss = Bau::new();
    let mut start = 0;
    let mut i = 0;
    while i <= text.len() {
        let end_mark = i == text.len() || matches!(text[i], 0x0D | 0x0A | 0x0C);
        if !end_mark {
            i += 1;
            continue;
        }
        let mark = text.get(i).copied();
        let (af, rhc) = pap4(lauf_at(&pap, ts + i.min(text.len().saturating_sub(1))));
        let ziel = if rhc == 0 {
            &mut bau
        } else if rhc & 1 != 0 {
            &mut fuss
        } else {
            &mut kopf
        };
        ziel.af = af;
        for (k, &c) in text[start..i].iter().enumerate() {
            let zf = chp4(lauf_at(&chp, ts + start + k), &fonts);
            ziel.zf = zf;
            match c {
                0x09 => ziel.ch('\t'),
                0x0B => ziel.br(),
                0x1F => ziel.ch('\u{ad}'),
                0x00..=0x1F => {}
                c => ziel.ch(super::text::cp1252(c)),
            }
        }
        match mark {
            Some(0x0C) => ziel.page(),
            Some(_) => ziel.par(),
            None => {}
        }
        // CR LF zählt als ein Absatzende
        if mark == Some(0x0D) && text.get(i + 1) == Some(&0x0A) {
            i += 1;
        }
        i += 1;
        start = i;
    }
    if bau.chars() == 0 {
        return None;
    }
    if kopf.chars() > 0 {
        bau.set_hf(false, kopf);
    }
    if fuss.chars() > 0 {
        bau.set_hf(true, fuss);
    }
    Some(bau)
}

/// Sieht die Datei wie Write/Word für DOS aus (Kennung, plausibles Textende)?
fn is_write(b: &[u8]) -> bool {
    matches!(u16_at(b, 0), 0xBE31 | 0xBE32) && b.len() > 0x80 && (0x80..=b.len()).contains(&(u32_at(b, 0x0E) as usize))
}

// ---------------------------------------------------------------- Works 5–9

/// Inhaltsverzeichnis `CHNKINK `: Anzahl(2), frei(2), dann Einträge zu 24 Byte
/// (Merkmale 2, Name 4, Nummer 2, frei 4, Lage 4, Länge 4, frei 4).
fn chnk_index(c: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    let head = &c[..c.len().min(0x1000)];
    let Some(pos) = head.windows(8).position(|w| w == b"CHNKINK ") else { return Vec::new() };
    let n = (u16_at(c, pos + 8) as usize).min(1024);
    let mut v = Vec::new();
    for k in 0..n {
        let o = pos + 12 + 24 * k;
        let Some(e) = c.get(o..o + 24) else { break };
        let name = [e[2], e[3], e[4], e[5]];
        v.push((name, u32_at(e, 12) as usize, u32_at(e, 16) as usize));
    }
    v
}

/// Formatierungsseite zu 512 Byte (Word-97-Aufbau): Positionen, dann je Lauf ein Verweis (Zeichen: 1 Byte, Absatz:
/// 13 Byte, erstes Byte), Eigenschaften an doppelter Verweisstelle; Zählbyte bei 511.
fn fdp512(p: &[u8], para: bool, out: &mut Laeufe) {
    if p.len() < 512 {
        return;
    }
    let n = (p[511] as usize).min(if para { 29 } else { 101 });
    for k in 0..n {
        let (from, to) = (u32_at(p, 4 * k) as usize, u32_at(p, 4 * k + 4) as usize);
        let at = 4 * (n + 1) + if para { 13 * k } else { k };
        let b = *p.get(at).unwrap_or(&0) as usize;
        let prop = if b == 0 {
            None
        } else if para {
            let o = 2 * b;
            let cw = *p.get(o).unwrap_or(&0) as usize;
            let (s, len) = if cw == 0 { (o + 2, 2 * *p.get(o + 1).unwrap_or(&0) as usize) } else { (o + 1, (2 * cw).saturating_sub(1)) };
            // Vorlagennummer (2 Byte) überspringen
            p.get(s + 2..(s + len).min(511)).map(|x| x.to_vec())
        } else {
            let o = 2 * b;
            let cb = *p.get(o).unwrap_or(&0) as usize;
            p.get(o + 1..(o + 1 + cb).min(511)).map(|x| x.to_vec())
        };
        if to > from {
            out.push((from, to, prop));
        }
    }
}

fn chp8(g: Option<&[u8]>, fonts: &[String]) -> Zf {
    let mut z = Zf::default();
    let on = |b: u8| b != 0;
    for (s, op) in super::doc97::sprms(g.unwrap_or(&[])) {
        let b0 = op.first().copied().unwrap_or(0);
        match s {
            0x0835 => z.bold = on(b0),
            0x0836 => z.italic = on(b0),
            0x0837 => z.strike = on(b0),
            0x083A => z.small_caps = on(b0),
            0x083B => z.caps = on(b0),
            0x083C => z.hidden = on(b0),
            0x2A3E => {
                z.under = b0 != 0;
                z.dunder = b0 == 3;
            }
            0x2A48 => {
                z.sup = b0 == 1;
                z.sub = b0 == 2;
            }
            0x4A43 => {
                let h = u16_at(op, 0);
                if (2..=3276).contains(&h) {
                    z.size = Some(h as f32 / 2.0);
                }
            }
            0x2A42 => {
                const ICO: [u32; 17] = [0, 0x000000, 0x0000FF, 0x00FFFF, 0x00FF00, 0xFF00FF, 0xFF0000, 0xFFFF00, 0xFFFFFF, 0x000080, 0x008080, 0x008000, 0x800080, 0x800000, 0x808000, 0x808080, 0xC0C0C0];
                z.color = (1..17).contains(&b0).then(|| ICO[b0 as usize]);
            }
            0x6870 => {
                let v = u32_at(op, 0);
                if v >> 24 == 0 {
                    z.color = Some(((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF));
                }
            }
            0x4A4F | 0x4A3D => z.font = fonts.get(u16_at(op, 0) as usize).filter(|f| !f.is_empty()).cloned(),
            _ => {}
        }
    }
    z
}

/// Absatzformat aus Sprms; dazu Tabellenmerkmale (in Tabelle, Zeilenende) und Seitenumbruch davor.
fn pap8(g: Option<&[u8]>) -> (super::fremdbau::Af, bool, bool, bool) {
    let mut af = super::fremdbau::Af::default();
    let (mut in_t, mut ttp, mut brk) = (false, false, false);
    let i16v = |o: &[u8], k: usize| u16_at(o, k) as i16 as f32 / 20.0;
    for (s, op) in super::doc97::sprms(g.unwrap_or(&[])) {
        let b0 = op.first().copied().unwrap_or(0);
        match s {
            0x2403 | 0x2461 => af.align = ausr(b0),
            0x840F | 0x845E => af.ml = i16v(op, 0),
            0x840E | 0x845D => af.mr = i16v(op, 0),
            0x8411 | 0x8460 => af.ti = i16v(op, 0),
            0xA413 => af.sb = u16_at(op, 0) as f32 / 20.0,
            0xA414 => af.sa = u16_at(op, 0) as f32 / 20.0,
            0x6412 => {
                // Zeilenabstand: Wert, Faktor-Merkmal (1 = Vielfaches von 240)
                let dya = u16_at(op, 0) as i16;
                if u16_at(op, 2) == 1 && dya > 0 {
                    af.lh = Some(dya as f32 / 240.0);
                }
            }
            0x2407 => brk = b0 != 0,
            0x2416 => in_t = b0 != 0,
            0x2417 => ttp = b0 != 0,
            0xC60D => {
                // Tabulatoren: Länge, Zahl gelöschter + Positionen, Zahl neuer + Positionen + Arten
                let del = *op.get(1).unwrap_or(&0) as usize;
                let at = 2 + 2 * del;
                let add = *op.get(at).unwrap_or(&0) as usize;
                for k in 0..add.min(64) {
                    let pos = u16_at(op, at + 1 + 2 * k) as i16 as f32 / 20.0;
                    let kind = *op.get(at + 1 + 2 * add + k).unwrap_or(&0);
                    if pos > 0.0 {
                        af.tabs.push((pos, tab_art(kind), leader(kind >> 3)));
                    }
                }
                af.tabs.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
            _ => {}
        }
    }
    (af, in_t, ttp, brk)
}

/// Works 5–9: Inhaltsstrom mit `CHNKINK`-Verzeichnis.
fn wps8(c: &[u8]) -> Option<Bau> {
    let idx = chnk_index(c);
    let part = |off: usize, len: usize| c.get(off..off.saturating_add(len).min(c.len())).unwrap_or(&[]);
    let &(_, toff, tlen) = idx.iter().find(|e| &e.0 == b"TEXT")?;
    let text: Vec<u16> = part(toff, tlen).chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect();
    if text.is_empty() {
        return None;
    }
    let mut chp: Laeufe = Vec::new();
    let mut pap: Laeufe = Vec::new();
    for (name, off, len) in &idx {
        let (para, ok) = match name {
            b"FDPC" => (false, true),
            b"FDPP" => (true, true),
            _ => (false, false),
        };
        if ok {
            for p in part(*off, *len).chunks_exact(512).take(4096) {
                fdp512(p, para, if para { &mut pap } else { &mut chp });
            }
        }
    }
    // Positionen: Dateiposition im Strom (wie Word 97) oder relativ zum Textanfang
    let rel = chp.iter().chain(pap.iter()).any(|r| r.0 < toff);
    let base = if rel { 0 } else { toff };
    let fix = |l: &mut Laeufe| {
        for r in l.iter_mut() {
            r.0 = r.0.saturating_sub(base) / 2;
            r.1 = r.1.saturating_sub(base) / 2;
        }
        l.sort_by_key(|r| r.0);
    };
    fix(&mut chp);
    fix(&mut pap);
    let have_pap = !pap.is_empty();
    let mut fonts = Vec::new();
    if let Some(&(_, off, len)) = idx.iter().find(|e| &e.0 == b"FONT") {
        let f = part(off, len);
        let n = (u16_at(f, 0) as usize).min(512);
        let mut p = 2;
        for _ in 0..n {
            let k = u16_at(f, p) as usize;
            let name: Vec<u16> = f.get(p + 2..(p + 2 + 2 * k).min(f.len())).unwrap_or(&[]).chunks_exact(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect();
            fonts.push(String::from_utf16_lossy(&name).trim_end_matches('\0').trim().to_string());
            p += 2 + 2 * k;
        }
    }
    let mut bau = Bau::new();
    let (mut need_row, mut need_cell) = (false, false);
    let mut prev_cell_end = false;
    let mut start = 0;
    for i in 0..=text.len() {
        let mark = text.get(i).copied();
        if !matches!(mark, None | Some(0x0D) | Some(0x07) | Some(0x0C)) {
            continue;
        }
        let (af, in_t, ttp, brk) = pap8(lauf_at(&pap, i.min(text.len() - 1)));
        let seg = &text[start..i];
        start = i + 1;
        let cell_end = mark == Some(0x07);
        // Zeilenende: Merkmal am Absatz, ohne Absatzformate ein leerer Abschnitt direkt nach einem Zellenende
        let row_end = cell_end && (ttp || (!have_pap && prev_cell_end && seg.is_empty()));
        let tabelle = cell_end || in_t;
        if bau.in_table() && !tabelle {
            bau.table_end();
            need_row = false;
            need_cell = false;
        }
        if row_end {
            need_row = true;
            need_cell = false;
            prev_cell_end = false;
            continue;
        }
        if tabelle {
            if !bau.in_table() || need_row {
                bau.row(1, 1);
            } else if need_cell {
                bau.cell(1, 1);
            }
            need_row = false;
            need_cell = false;
        }
        bau.af = af;
        if brk && !bau.in_table() {
            bau.break_before();
        }
        for (k, &u) in seg.iter().enumerate() {
            bau.zf = chp8(lauf_at(&chp, start - 1 - seg.len() + k), &fonts);
            match u {
                0x09 => bau.ch('\t'),
                0x0B => bau.br(),
                0x1E => bau.ch('\u{2011}'),
                0x1F => bau.ch('\u{ad}'),
                0x00..=0x1F => {}
                u => bau.ch(char::from_u32(u as u32).unwrap_or('\u{fffd}')),
            }
        }
        bau.zf = Zf::default();
        match mark {
            Some(0x07) => need_cell = true,
            Some(0x0C) => bau.page(),
            Some(_) => bau.par(),
            None => {}
        }
        prev_cell_end = cell_end;
    }
    (bau.chars() > 0).then_some(bau)
}

// ---------------------------------------------------------------- Rückfall: nur Text

/// Text-Läufe aus Bytes: 8-Bit (Windows-1252) oder UTF-16 (kleine Endung); Läufe unter `min` Zeichen fallen weg.
fn text_runs(b: &[u8], min: usize) -> Vec<String> {
    // UTF-16 oder 8-Bit? Viele Nullbytes an ungeraden Stellen sprechen für UTF-16.
    let sample = &b[..b.len().min(65536)];
    let zeros = sample.iter().skip(1).step_by(2).filter(|&&x| x == 0).count();
    let utf16 = sample.len() > 16 && zeros * 3 > sample.len() / 2;
    let chars: Vec<char> = if utf16 {
        b.chunks_exact(2).map(|c| char::from_u32(u16::from_le_bytes([c[0], c[1]]) as u32).unwrap_or('\u{FFFD}')).collect()
    } else {
        b.iter().map(|&x| super::text::cp1252(x)).collect()
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if cur.chars().filter(|c| !c.is_whitespace()).count() >= min {
            out.push(std::mem::take(cur));
        } else {
            cur.clear();
        }
    };
    for c in chars {
        match c {
            '\r' | '\n' | '\u{c}' => {
                if !cur.is_empty() {
                    cur.push('\n');
                }
            }
            '\t' => cur.push('\t'),
            c if (c as u32) >= 0x20 && c != '\u{FFFD}' && !(0x7F..0xA0).contains(&(c as u32)) && !('\u{E000}'..='\u{F8FF}').contains(&c) => cur.push(c),
            _ => flush(&mut cur, &mut out),
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn nur_text(data: &[u8]) -> Result<(Doc, Images), String> {
    let runs = text_runs(data, 4);
    if runs.is_empty() {
        return Err("In der Works-Datei wurde kein lesbarer Text gefunden.".into());
    }
    let mut text = String::new();
    for r in runs {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(r.trim_end_matches('\n'));
    }
    Ok((super::text::import_text(&text), Images::new()))
}

/// Liest eine Works-Textdatei (`.wps`).
pub fn import(b: &[u8]) -> Result<(Doc, Images), String> {
    let fertig = |bau: Bau| Ok(super::html::import(&bau.html()));
    match Cfb::open(b) {
        Ok(c) => {
            let contents = c.read("CONTENTS").or_else(|| c.read("Contents"));
            if let Some(bau) = contents.as_deref().and_then(wps8) {
                return fertig(bau);
            }
            if let Some(bau) = c.read("MN0").and_then(|m| wps4(&m, 0x100)) {
                return fertig(bau);
            }
            let names = c.paths();
            let pick = contents.or_else(|| ["MN0", "WksDoc", "WksSSWorkBook"].iter().find_map(|n| c.read(n))).or_else(|| names.iter().filter_map(|n| c.read(n)).max_by_key(|d| d.len()));
            nur_text(&pick.ok_or("Die Works-Datei enthält keinen Text.")?)
        }
        Err(_) => {
            if is_write(b) {
                if let Some(bau) = wps4(b, 0x80) {
                    return fertig(bau);
                }
            }
            nur_text(b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, check, para_with, run_with};
    use crate::ownwrite::model::Block;
    use crate::ownwrite::{Align, Break, Caps, LineKind, LineSpacing, VPos};

    // ------------------------------------------------ Works 4

    /// FDP-Seite zu 128 Byte aus Läufen (Ende, Eigenschaften).
    fn fdp(first: u32, laeufe: &[(u32, &[u8])]) -> Vec<u8> {
        let mut p = vec![0u8; 128];
        p[..4].copy_from_slice(&first.to_le_bytes());
        // Eigenschaften von hinten nach vorn vor das Zählbyte
        let mut top = 127usize;
        for (k, (lim, prop)) in laeufe.iter().enumerate() {
            p[4 + 6 * k..8 + 6 * k].copy_from_slice(&lim.to_le_bytes());
            let bf = if prop.is_empty() {
                0xFFFF
            } else {
                top -= prop.len() + 1;
                p[top] = prop.len() as u8;
                p[top + 1..top + 1 + prop.len()].copy_from_slice(prop);
                (top - 4) as u16
            };
            p[8 + 6 * k..10 + 6 * k].copy_from_slice(&bf.to_le_bytes());
        }
        p[127] = laeufe.len() as u8;
        p
    }

    /// Works-4-Strom bzw. Write-Datei: Kopf, Text, Zeichen-FDPs, Absatz-FDPs, Schrifttabelle.
    fn wps4_datei(ts: usize, text: &[u8], chp: &[(u32, &[u8])], pap: &[(u32, &[u8])], fonts: &[&str]) -> Vec<u8> {
        let mut d = vec![0u8; ts];
        if ts == 0x80 {
            d[..2].copy_from_slice(&0xBE31u16.to_le_bytes());
        }
        d.extend_from_slice(text);
        let fc_mac = d.len();
        d.resize(fc_mac.div_ceil(128) * 128, 0);
        d.extend(fdp(ts as u32, chp));
        let pn_para = d.len() / 128;
        d.extend(fdp(ts as u32, pap));
        let pn_ffntb = d.len() / 128;
        let mut f = vec![0u8; 2];
        f[..2].copy_from_slice(&(fonts.len() as u16).to_le_bytes());
        for n in fonts {
            f.extend_from_slice(&(n.len() as u16 + 2).to_le_bytes());
            f.push(0);
            f.extend_from_slice(n.as_bytes());
            f.push(0);
        }
        f.extend_from_slice(&[0, 0]);
        f.resize(128, 0);
        d.extend(f);
        d[0x0E..0x12].copy_from_slice(&(fc_mac as u32).to_le_bytes());
        d[0x12..0x14].copy_from_slice(&(pn_para as u16).to_le_bytes());
        for o in [0x14, 0x16, 0x18, 0x1A] {
            d[o..o + 2].copy_from_slice(&(pn_ffntb as u16).to_le_bytes());
        }
        d[0x1C..0x1E].copy_from_slice(&(pn_ffntb as u16).to_le_bytes());
        d
    }

    fn twips(v: i16) -> [u8; 2] {
        v.to_le_bytes()
    }

    #[test]
    fn works4_zeichen_absatz_kopf_fusszeile() {
        let ts = 0x100u32;
        let text = b"Kopf der Seite\r\nFett und gross\tTab\r\nZentriert\x0cNeue Seite\r\nSeite \x01 Fuss\r\n";
        let kopf_end = ts + 16;
        let fett_end = ts + 16 + 4;
        let chp_fett: &[u8] = &[0, 0x01 | (1 << 2), 28];
        let chp_unter: &[u8] = &[0, 0, 24, 0x01];
        let chp_hoch: &[u8] = &[0, 0, 24, 0, 0, 6];
        let mut pap_kopf = vec![0u8; 17];
        pap_kopf[10..12].copy_from_slice(&240u16.to_le_bytes());
        pap_kopf[16] = 0x10;
        let mut pap_fuss = pap_kopf.clone();
        pap_fuss[16] = 0x11;
        let mut pap_tab = vec![0u8; 30];
        pap_tab[6..8].copy_from_slice(&twips(720));
        pap_tab[8..10].copy_from_slice(&twips(-360));
        pap_tab[10..12].copy_from_slice(&360u16.to_le_bytes());
        pap_tab[22..24].copy_from_slice(&twips(2880));
        pap_tab[24] = 2 | (1 << 3);
        let pap_mitte: &[u8] = &[0, 1];
        let n = text.len() as u32;
        let tz = text.windows(9).position(|w| w == b"Zentriert").unwrap() as u32;
        let ns = text.windows(10).position(|w| w == b"Neue Seite").unwrap() as u32;
        let fu = text.windows(5).position(|w| w == b"Seite").map(|_| text.len() - 14).unwrap() as u32;
        let d = wps4_datei(
            ts as usize,
            text,
            &[(kopf_end, &[]), (fett_end, chp_fett), (fett_end + 4, chp_unter), (fett_end + 9, &[]), (ts + tz, &[]), (ts + tz + 9, chp_hoch), (ts + n, &[])],
            &[(kopf_end, &pap_kopf), (ts + tz, &pap_tab), (ts + ns, pap_mitte), (ts + fu, &[]), (ts + n, &pap_fuss)],
            &["Courier", "Arial"],
        );
        let cf = crate::ownwrite::io::cfb::write(&[("MN0", &d)]);
        let (doc, _) = import(&cf).unwrap();
        check(&doc);
        let t = all_text(&doc);
        assert!(t.contains("Fett und gross\tTab") && t.contains("Zentriert") && t.contains("Neue Seite"), "{t}");
        let r = run_with(&doc, "Fett").unwrap();
        assert_eq!(r.a.p.bold, Some(true));
        assert_eq!(r.a.p.size, Some(14.0));
        assert!(r.a.p.font.as_deref().is_some_and(|f| f.contains("Arial")), "{:?}", r.a.p.font);
        assert_eq!(run_with(&doc, "und").unwrap().a.p.underline, Some(LineKind::Single));
        assert_eq!(run_with(&doc, "Zentriert").unwrap().a.p.pos, Some(VPos::Sup));
        let p = para_with(&doc, "Fett").unwrap();
        assert!((p.p.indent_left.unwrap() - 36.0).abs() < 0.1 && (p.p.indent_first.unwrap() + 18.0).abs() < 0.1);
        assert!(matches!(p.p.line_spacing, Some(LineSpacing::Prop(x)) if (x - 1.5).abs() < 0.01));
        let tabs = p.p.tabs.clone().unwrap();
        assert_eq!((tabs[0].kind, tabs[0].fill), (TabKind::Right, Some('.')));
        assert!((tabs[0].pos - 108.0).abs() < 0.5, "{}", tabs[0].pos);
        assert_eq!(para_with(&doc, "Zentriert").unwrap().p.align, Some(Align::Center));
        assert_eq!(para_with(&doc, "Neue Seite").unwrap().p.break_before, Some(Break::Page));
        let ps = &doc.styles.page_or_default("Standard").p;
        assert!(ps.header.on && doc.story(ps.header.story).plain().contains("Kopf der Seite"));
        assert!(ps.footer.on && doc.story(ps.footer.story).plain().contains("Fuss"));
        assert!(!doc.body().plain().contains("Kopf der Seite"), "Kopfzeile nicht im Haupttext");
    }

    #[test]
    fn write_datei_ohne_verbund() {
        let d = wps4_datei(0x80, b"Alter Text aus Write\r\n", &[(0x80 + 5, &[0, 2, 24])], &[], &[]);
        let (doc, _) = import(&d).unwrap();
        assert!(all_text(&doc).contains("Alter Text aus Write"));
        assert_eq!(run_with(&doc, "Alter").unwrap().a.p.italic, Some(true));
    }

    // ------------------------------------------------ Works 5–9

    fn sprm(code: u16, op: &[u8]) -> Vec<u8> {
        let mut v = code.to_le_bytes().to_vec();
        v.extend_from_slice(op);
        v
    }

    /// FDP-Seite zu 512 Byte (Word-97-Aufbau).
    fn fdp512_seite(para: bool, fcs: &[u32], props: &[Vec<u8>]) -> Vec<u8> {
        let mut p = vec![0u8; 512];
        let n = props.len();
        for (k, fc) in fcs.iter().enumerate() {
            p[4 * k..4 * k + 4].copy_from_slice(&fc.to_le_bytes());
        }
        let mut top = 510usize;
        for (k, g) in props.iter().enumerate() {
            let at = 4 * (n + 1) + if para { 13 * k } else { k };
            if g.is_empty() {
                continue;
            }
            let body: Vec<u8> = if para {
                // cw = 0, cw2, Vorlage (2), Sprms; auf gerade Länge auffüllen
                let mut b = vec![0u8, 0, 0, 0];
                b.extend_from_slice(g);
                if b.len() % 2 == 1 {
                    b.push(0);
                }
                b[1] = ((b.len() - 2) / 2) as u8;
                b
            } else {
                let mut b = vec![g.len() as u8];
                b.extend_from_slice(g);
                b
            };
            top -= body.len();
            top &= !1;
            p[top..top + body.len()].copy_from_slice(&body);
            p[at] = (top / 2) as u8;
        }
        p[511] = n as u8;
        p
    }

    /// CONTENTS-Strom mit CHNKWKS-Kopf, CHNKINK-Verzeichnis und Abschnitten.
    fn contents(teile: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
        let mut c = b"CHNKWKS ".to_vec();
        c.resize(0x18, 0);
        c.extend_from_slice(b"CHNKINK ");
        c.extend_from_slice(&(teile.len() as u16).to_le_bytes());
        c.extend_from_slice(&[0, 0]);
        let idx = c.len();
        c.resize(idx + 24 * teile.len(), 0);
        c.resize(c.len().div_ceil(512) * 512, 0);
        for (k, (name, data)) in teile.iter().enumerate() {
            let off = c.len();
            let e = idx + 24 * k;
            c[e + 2..e + 6].copy_from_slice(&name[..]);
            c[e + 12..e + 16].copy_from_slice(&(off as u32).to_le_bytes());
            c[e + 16..e + 20].copy_from_slice(&(data.len() as u32).to_le_bytes());
            c.extend_from_slice(data);
            c.resize(c.len().div_ceil(512) * 512, 0);
        }
        c
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|c| c.to_le_bytes()).collect()
    }

    #[test]
    fn works8_formate_und_tabelle() {
        let text = "Überschrift fett\rKursiv rot\rA1\u{7}B1\u{7}\u{7}A2\u{7}B2\u{7}\u{7}Danach\u{c}Seite zwei\r";
        let units: Vec<u16> = text.encode_utf16().collect();
        let pos = |s: &str| text.encode_utf16().collect::<Vec<_>>().windows(s.encode_utf16().count()).position(|w| w == s.encode_utf16().collect::<Vec<_>>().as_slice()).unwrap() as u32;
        // Textabschnitt liegt als dritter Abschnitt; seine Lage kennen wir erst nach dem Bau: Positionen relativ
        let n = units.len() as u32;
        let fc = |c: u32| 2 * c;
        let mut chp_fett = sprm(0x0835, &[1]);
        chp_fett.extend(sprm(0x4A43, &[28, 0]));
        chp_fett.extend(sprm(0x4A4F, &[1, 0]));
        let mut chp_rot = sprm(0x0836, &[1]);
        chp_rot.extend(sprm(0x6870, &[0xFF, 0, 0, 0]));
        chp_rot.extend(sprm(0x2A3E, &[3]));
        let chp_kap = sprm(0x083A, &[1]);
        let chp = fdp512_seite(false, &[0, fc(12), fc(16), fc(pos("Kursiv")), fc(pos("Kursiv") + 6), fc(pos("A1")), fc(pos("Danach")), fc(pos("Danach") + 6), fc(n)], &[vec![], chp_fett, vec![], chp_rot.clone(), chp_rot, vec![], chp_kap, vec![]]);
        let mut pap_mitte = sprm(0x2403, &[1]);
        pap_mitte.extend(sprm(0x840F, &twips(720)));
        pap_mitte.extend(sprm(0x6412, &[0xE0, 0x01, 1, 0]));
        let mut tabs = vec![5u8, 0, 1];
        tabs.extend_from_slice(&twips(1440));
        tabs.push(3);
        pap_mitte.extend(sprm(0xC60D, &tabs));
        let pap_zelle = sprm(0x2416, &[1]);
        let mut pap_zeile = sprm(0x2416, &[1]);
        pap_zeile.extend(sprm(0x2417, &[1]));
        let row1 = pos("A2") - 1;
        let row2 = pos("Danach") - 1;
        let pap = fdp512_seite(
            true,
            &[0, pos("Kursiv"), pos("A1"), row1, row1 + 1, row2, row2 + 1, pos("Seite zwei"), n].map(fc),
            &[pap_mitte, vec![], pap_zelle.clone(), pap_zeile.clone(), pap_zelle, pap_zeile, sprm(0x2403, &[2]), sprm(0x2407, &[1])],
        );
        let mut font = 2u16.to_le_bytes().to_vec();
        for f in ["Times New Roman", "Verdana"] {
            font.extend_from_slice(&(f.len() as u16).to_le_bytes());
            font.extend(utf16(f));
        }
        let c = contents(&[(b"FDPC", chp), (b"FDPP", pap), (b"FONT", font), (b"TEXT", utf16(text))]);
        let cf = crate::ownwrite::io::cfb::write(&[("CONTENTS", &c)]);
        let (d, _) = import(&cf).unwrap();
        check(&d);
        let t = all_text(&d);
        assert!(t.contains("Überschrift fett") && t.contains("Kursiv rot") && t.contains("Seite zwei"), "{t}");
        let r = run_with(&d, "fett").unwrap();
        assert_eq!(r.a.p.bold, Some(true));
        assert_eq!(r.a.p.size, Some(14.0));
        assert!(r.a.p.font.as_deref().is_some_and(|f| f.contains("Verdana")), "{:?}", r.a.p.font);
        let r = run_with(&d, "Kursiv").unwrap();
        assert_eq!(r.a.p.italic, Some(true));
        assert_eq!(r.a.p.underline, Some(LineKind::Double));
        assert_eq!(r.a.p.color.map(|c| c & 0xFF_FFFF), Some(0xFF0000));
        assert_eq!(run_with(&d, "Danach").unwrap().a.p.caps, Some(Caps::Small));
        let p = para_with(&d, "Überschrift").unwrap();
        assert_eq!(p.p.align, Some(Align::Center));
        assert!((p.p.indent_left.unwrap() - 36.0).abs() < 0.1);
        assert!(matches!(p.p.line_spacing, Some(LineSpacing::Prop(x)) if (x - 2.0).abs() < 0.01));
        let tabs = p.p.tabs.clone().unwrap();
        assert_eq!(tabs[0].kind, TabKind::Decimal);
        assert!((tabs[0].pos - 36.0).abs() < 0.5, "{}", tabs[0].pos);
        let tb = d.body().blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("Tabelle");
        assert_eq!(tb.rows.len(), 2);
        assert_eq!(tb.rows[0].cells.len(), 2);
        assert!(d.story(tb.rows[1].cells[1].story).plain().contains("B2"));
        assert_eq!(para_with(&d, "Danach").unwrap().p.align, Some(Align::Right));
        assert_eq!(para_with(&d, "Seite zwei").unwrap().p.break_before, Some(Break::Page));
    }

    #[test]
    fn works8_tabelle_ohne_absatzformate() {
        let text = "Vor\rX\u{7}Y\u{7}\u{7}Nach\r";
        let c = contents(&[(b"TEXT", utf16(text))]);
        let cf = crate::ownwrite::io::cfb::write(&[("CONTENTS", &c)]);
        let (d, _) = import(&cf).unwrap();
        check(&d);
        let tb = d.body().blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("Tabelle");
        assert_eq!((tb.rows.len(), tb.rows[0].cells.len()), (1, 2));
        assert!(all_text(&d).contains("Nach"));
    }

    #[test]
    fn works_text_aus_verbunddatei_und_roh() {
        let text = "Erster Absatz aus Works.\r\nZweiter Absatz.\r\n";
        let cf = crate::ownwrite::io::cfb::write(&[("CONTENTS", &[&[0xFF, 0x00, 0x02, 0x00, 0x01][..], text.as_bytes(), &[0, 1, 2][..]].concat())]);
        let (d, _) = import(&cf).unwrap();
        let t = all_text(&d);
        assert!(t.contains("Erster Absatz aus Works.") && t.contains("Zweiter Absatz."), "{t}");
        let (d, _) = import(text.as_bytes()).unwrap();
        assert!(all_text(&d).contains("Zweiter Absatz."));
        let u: Vec<u8> = text.encode_utf16().flat_map(|c| c.to_le_bytes()).collect();
        let (d, _) = import(&u).unwrap();
        assert!(all_text(&d).contains("Erster Absatz aus Works."));
        assert!(import(&[1, 2, 3]).is_err());
    }

    #[test]
    fn works_zufallsbytes_ohne_absturz() {
        let w4 = wps4_datei(0x100, b"Text eins\r\nZwei\r\n", &[(0x104, &[0, 3, 30, 1, 7, 200])], &[(0x10B, &[0, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x11])], &["A"]);
        let c8 = contents(&[(b"TEXT", utf16("Ab\u{7}c\u{7}\u{7}d\r")), (b"FDPC", fdp512_seite(false, &[0, 4, 10], &[sprm(0x0835, &[1]), sprm(0xC60D, &[9, 9, 9])])), (b"FONT", vec![9, 0, 200, 0])]);
        let mut seed = 99u64;
        for base in [&w4, &c8] {
            for n in 0..300 {
                let mut g = base.clone();
                for _ in 0..(1 + n % 7) {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let i = (seed >> 33) as usize % g.len();
                    g[i] = (seed >> 13) as u8;
                }
                let _ = wps4(&g, 0x100);
                let _ = wps8(&g);
                let _ = import(&g);
                let _ = import(&crate::ownwrite::io::cfb::write(&[("MN0", &g)]));
            }
        }
        for k in 0..200u64 {
            let g = crate::ownwrite::io::text::fixtures::noise(k, 700);
            let _ = wps4(&g, 0x100);
            let _ = wps8(&g);
            let _ = import(&g);
        }
    }
}
