//! WordPerfect-Dokumente lesen (`.wpd`, `.wp`, `.wp5`, `.wp6`): WordPerfect 5.x (DOS/Windows) und 6 bis X9.
//!
//! Aufbau nach den veröffentlichten Formatbeschreibungen von WordPerfect (Entwicklerunterlagen zu 5.1 und 6.0):
//!
//! * **Kopf** (16 Byte): Kennung `FF 57 50 43`, Zeiger auf den Textbereich, Produkt- und Dateityp, Hauptversion
//!   (0 = 5.x, 2 = 6 und neuer), Unterversion, Verschlüsselungsschlüssel (≠ 0 → verschlüsselt, wird abgelehnt).
//! * **Präfixbereich**: 5.x – verkettete Indexblöcke (`FB FF`, Anzahl, Größe, Zeiger auf den nächsten Block) mit Einträgen
//!   (Typ, Länge, Lage); daraus der Schriftnamen-Vorrat. 6+ – Indexkopf mit der Zahl der Einträge und 14-Byte-Einträge
//!   (Merkmale, Pakettyp, Nutzungszähler, Länge, Lage); Funktionen verweisen über Präfixkennungen (laufende Nummer ab 1)
//!   auf Pakete: Schriftbeschreibungen (Typ `0x55`, Schriftname in WP-Zeichen) und Textpakete (Text von Kopf-/Fußzeilen und
//!   Fuß-/Endnoten als eigenes Teildokument).
//! * **Textbereich**: Zeichen `0x20–0x7E`, Einzelbyte-Funktionen, Funktionen fester Länge (beginnen und enden mit demselben
//!   Code) und Funktionsgruppen variabler Länge mit Untergruppe (5.x: `Code Untergr. Länge … Länge Untergr. Code`;
//!   6+: `Code Untergr. Gesamtgröße Merkmale [Präfixkennungen] Größe-fest … Gesamtgröße Code`).
//!
//! Übernommen werden:
//! * Text, Absätze, weiche/harte Zeilen- und Seitenumbrüche, harte Leerzeichen und Bindestriche, weiche Trennstriche,
//!   Tabulatoren und Einzüge (als Tabulatorzeichen), Sonderzeichen der Zeichensätze 1 (Mehrsprachig) und 4 (Typografie).
//! * Zeichenattribute fett, kursiv, (doppelt) unterstrichen, durchgestrichen, hoch-/tiefgestellt, Kapitälchen,
//!   Größenattribute (fein, klein, groß, sehr groß, extra groß) und Überarbeitung (rot); Schriftart und -größe
//!   (6+: Schriftwechsel mit Schriftbeschreibung, Größenwechsel in 1/3600 Zoll; 5.x: Schriftwechsel mit Nummer aus dem
//!   Schriftnamen-Vorrat und Größe).
//! * Absatzformat: Ausrichtung (links, Blocksatz, zentriert, rechts), Zeilenabstand, Erstzeileneinzug, linker/rechter
//!   Absatzeinzug (6+), Tabulatoren (links, zentriert, rechts, dezimal; Füllzeichen).
//! * Seitenformat: Ränder oben/unten/links/rechts und Papierformat (Länge, Breite, Querformat); die erste Angabe gilt
//!   für das ganze Dokument.
//! * Tabellen: Tabellendefinition (Spaltenbreiten), Zeilen und Zellen aus den Tabellen-Zeilenende-Codes, Tabellenende;
//!   verbundene Zellen aus der Zellspannen-Angabe (Spalten-/Zeilenspanne) der Zellcodes.
//! * Kopf-/Fußzeilen A und B (die erste Kopf- bzw. Fußzeile gilt; gerade/ungerade Seiten werden nicht unterschieden).
//! * Fuß- und Endnoten mit ihrem Text.
//!
//! Nicht übernommen: Grafiken und Textfelder, Formeln, Gliederungsnummern, Formatvorlagen (nur deren Wirkung, soweit sie
//! im Text als Codes steht), Spalten, Seitenzahlen. Die Funktionscodes sind nach der Beschreibung umgesetzt und mit
//! danach gebauten Dateien geprüft; Abweichungen einzelner Programmversionen werden übersprungen, nie mit Absturz.

use super::fremdbau::{Ausr, Bau, Seite, Zf};
use super::Images;
use crate::ownwrite::model::Doc;
use crate::ownwrite::TabKind;

/// WordPerfect-Einheit (1/1200 Zoll) in pt.
const WPU: f32 = 72.0 / 1200.0;

fn u16_at(b: &[u8], o: usize) -> u16 {
    b.get(o..o.wrapping_add(2)).filter(|s| s.len() == 2).map(|s| u16::from_le_bytes([s[0], s[1]])).unwrap_or(0)
}
fn i16_at(b: &[u8], o: usize) -> i16 {
    u16_at(b, o) as i16
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    b.get(o..o.wrapping_add(4)).filter(|s| s.len() == 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0)
}

/// Beginnt die Datei mit der WordPerfect-Kennung?
pub fn is_wpd(b: &[u8]) -> bool {
    b.len() > 16 && b[..4] == [0xFF, b'W', b'P', b'C']
}

/// Zeichensatz 1 (Mehrsprachig) von WordPerfect: häufige Zeichen.
fn wp_multinational(c: u8) -> Option<char> {
    const T: &str = "ÁáÂâÄäÀàÅåÆæÇçÉéÊêËëÈèÍíÎîÏïÌìÑñÓóÔôÖöÒòÚúÛûÜüÙùŸÿÃãÐðÕõÝýÞþ¡¿£¥ß";
    T.chars().nth(c as usize)
}

/// Zeichen aus einem WordPerfect-Zeichensatz.
fn wp_char(set: u8, ch: u8) -> Option<char> {
    match set {
        0 => (0x20..0x7F).contains(&ch).then_some(ch as char),
        1 => wp_multinational(ch),
        4 => match ch {
            0x00 => Some('·'),
            0x01 => Some('•'),
            0x02 => Some('©'),
            0x03 => Some('®'),
            0x04 => Some('§'),
            0x05 => Some('¶'),
            0x17 => Some('\u{2013}'),
            0x18 => Some('\u{2014}'),
            0x19 => Some('\u{2018}'),
            0x1A => Some('\u{2019}'),
            0x1B => Some('\u{201C}'),
            0x1C => Some('\u{201D}'),
            0x1D => Some('\u{2026}'),
            0x1E => Some('\u{2122}'),
            0x1F => Some('€'),
            _ => None,
        },
        8 => {
            // Griechisch: Großbuchstaben gerade, Kleinbuchstaben ungerade (Alpha … Omega)
            const G: &str = "ΑαΒβΓγΔδΕεΖζΗηΘθΙιΚκΛλΜμΝνΞξΟοΠπΡρΣσΤτΥυΦφΧχΨψΩω";
            G.chars().nth(ch as usize)
        }
        _ => None,
    }
}

/// Zeichenattribut (Nummern wie in 5.x und 6+) setzen oder löschen.
fn attr(z: &mut Zf, a: u8, on: bool) {
    let rel = |f: f32| if on { Some(f) } else { None };
    match a {
        0 => z.rel = rel(2.0),
        1 => z.rel = rel(1.5),
        2 => z.rel = rel(1.2),
        3 => z.rel = rel(0.8),
        4 => z.rel = rel(0.6),
        5 => z.sup = on,
        6 => z.sub = on,
        7 => z.outline = on,
        8 => z.italic = on,
        9 => z.shadow = on,
        10 => z.color = if on { Some(0xC00000) } else { None },
        11 => z.dunder = on,
        12 => z.bold = on,
        13 => z.strike = on,
        14 => z.under = on,
        15 => z.small_caps = on,
        _ => {}
    }
}

/// Paket des Präfixbereichs: Typ, Lage, Länge.
#[derive(Clone, Copy, Debug)]
struct Paket {
    typ: u16,
    off: usize,
    len: usize,
}

struct Datei<'a> {
    b: &'a [u8],
    v6: bool,
    pakete: Vec<Paket>,
    /// 5.x: Schriftnamen nach Nummer
    fonts5: Vec<String>,
}

impl<'a> Datei<'a> {
    fn data(&self, p: &Paket) -> &'a [u8] {
        let b: &'a [u8] = self.b;
        b.get(p.off..p.off.saturating_add(p.len).min(b.len())).unwrap_or(&[])
    }

    /// 6+: Paket zur Präfixkennung (laufende Nummer ab 1).
    fn paket(&self, id: u16) -> Option<&'a [u8]> {
        let p = self.pakete.get((id as usize).checked_sub(1)?)?;
        Some(self.data(p))
    }

    /// 6+: Schriftname aus einer Schriftbeschreibung (22 Byte Maße und Merkmale, Namenslänge, Name in WP-Zeichen).
    fn font6(&self, id: u16) -> Option<String> {
        // Kennung zählt ab 1; liegt dort keine Schriftbeschreibung, gilt die benachbarte (Zählung ab 0 bzw. 2)
        let k = (id as usize).checked_sub(1)?;
        let p = [Some(k), k.checked_sub(1), Some(k + 1)].into_iter().flatten().filter_map(|k| self.pakete.get(k)).find(|p| p.typ == WP6_SCHRIFT)?;
        let d = self.data(p);
        let n = u16_at(d, 22) as usize;
        let raw = d.get(24..24usize.saturating_add(n).min(d.len()))?;
        let mut s = String::new();
        for c in raw.chunks_exact(2) {
            if c[0] == 0 && c[1] == 0 {
                break;
            }
            if let Some(ch) = wp_char(c[1], c[0]) {
                s.push(ch);
            }
        }
        let s = s.trim().trim_end_matches(" Regular").trim_end_matches(" Normal").trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    /// 6+: Text eines Textpakets (Zahl der Blöcke, Lage des ersten Blocks, Blockgrößen, dann der Text).
    fn teiltext6(&self, id: u16) -> Option<&'a [u8]> {
        let d = self.paket(id)?;
        let n = (u16_at(d, 0) as usize).min(1024);
        let sum: usize = (0..n).map(|k| u32_at(d, 6 + 4 * k) as usize).fold(0usize, |a, x| a.saturating_add(x));
        let start = 6 + 4 * n;
        let rel = d.get(start..start.saturating_add(sum).min(d.len())).unwrap_or(&[]);
        if !rel.is_empty() {
            return Some(rel);
        }
        // Lage als Dateiposition
        let abs = u32_at(d, 2) as usize;
        self.b.get(abs..abs.saturating_add(sum).min(self.b.len())).filter(|s| !s.is_empty())
    }
}

/// 6+: Indexkopf bei 16 (Merkmale, reserviert, Anzahl, 10 Byte reserviert), danach 14-Byte-Einträge.
fn pakete6(b: &[u8], text: usize) -> Vec<Paket> {
    let n = (u16_at(b, 18) as usize).min(4096);
    let mut v = Vec::new();
    for k in 0..n {
        let o = 30 + 14 * k;
        if o + 14 > text.min(b.len()) {
            break;
        }
        let typ = b[o + 1] as u16;
        let len = u32_at(b, o + 6) as usize;
        let off = u32_at(b, o + 10) as usize;
        v.push(Paket { typ, off, len });
    }
    v
}

/// 5.x: verkettete Indexblöcke ab 16 (`FB FF`, Anzahl, Größe, nächster Block), Einträge zu 10 Byte (Typ, Länge, Lage).
fn pakete5(b: &[u8], text: usize) -> Vec<Paket> {
    let mut v = Vec::new();
    let mut at = 16usize;
    let mut seen = 0;
    while at > 0 && at + 10 <= text.min(b.len()) && seen < 64 {
        seen += 1;
        if u16_at(b, at) != 0xFFFB {
            break;
        }
        let n = (u16_at(b, at + 2) as usize).min(512);
        let next = u32_at(b, at + 6) as usize;
        for k in 0..n {
            let o = at + 10 + 10 * k;
            if o + 10 > b.len() {
                break;
            }
            let typ = u16_at(b, o);
            if typ == 0xFFFB {
                break;
            }
            v.push(Paket { typ, len: u32_at(b, o + 2) as usize, off: u32_at(b, o + 6) as usize });
        }
        if next <= at {
            break;
        }
        at = next;
    }
    v
}

/// Pakettyp des 5.x-Schriftnamen-Vorrats (Namen, mit Nullbyte getrennt, in Nummernreihenfolge).
const WP5_SCHRIFTNAMEN: u16 = 7;
/// Pakettyp der 6+-Schriftbeschreibung.
const WP6_SCHRIFT: u16 = 0x55;

/// Funktionsgruppe variabler Länge.
struct Gruppe<'a> {
    code: u8,
    sub: u8,
    ids: Vec<u16>,
    data: &'a [u8],
    end: usize,
}

/// 6+: `Code Untergr. Gesamtgröße(2) Merkmale(1) [Anzahl(1) Kennungen(2·n)] Größe-fest(2) Daten … Gesamtgröße(2) Code`.
fn gruppe6(s: &[u8], i: usize) -> Option<Gruppe<'_>> {
    let code = *s.get(i)?;
    let sub = *s.get(i + 1)?;
    let size = u16_at(s, i + 2) as usize;
    let end = i.checked_add(size)?;
    if size < 9 || end > s.len() || s[end - 1] != code {
        return None;
    }
    let flags = s[i + 4];
    let mut p = i + 5;
    let mut ids = Vec::new();
    if flags & 0x80 != 0 {
        let n = *s.get(p)? as usize;
        p += 1;
        for k in 0..n {
            ids.push(u16_at(s, p + 2 * k));
        }
        p += 2 * n;
    }
    p += 2;
    let data = if p <= end - 3 { &s[p..end - 3] } else { &[][..] };
    Some(Gruppe { code, sub, ids, data, end })
}

/// 5.x: `Code Untergr. Länge(2) Daten … Länge(2) Untergr. Code`; die Länge zählt alles hinter dem ersten Längenfeld.
fn gruppe5(s: &[u8], i: usize) -> Option<Gruppe<'_>> {
    let code = *s.get(i)?;
    let sub = *s.get(i + 1)?;
    let len = u16_at(s, i + 2) as usize;
    let end = (i + 4).checked_add(len)?;
    if len < 4 || end > s.len() || s[end - 1] != code {
        return None;
    }
    Some(Gruppe { code, sub, ids: Vec::new(), data: &s[i + 4..end - 4], end })
}

/// Länge einer 5.x-Funktion fester Länge (`C0`–`CF`).
fn fest5(c: u8) -> usize {
    match c {
        0xC0 => 4,
        0xC1 => 9,
        0xC2 => 11,
        0xC3 | 0xC4 => 3,
        0xC5 => 5,
        0xC6 => 6,
        0xC7 => 7,
        0xC8 => 4,
        0xC9 => 5,
        0xCA | 0xCB => 6,
        0xCC => 8,
        0xCD | 0xCE => 10,
        _ => 12,
    }
}

/// Länge einer 6+-Funktion fester Länge (`F0`–`FF`).
fn fest6(c: u8) -> usize {
    match c {
        0xF0 => 4,
        0xF1 => 5,
        0xF2 | 0xF3 => 3,
        _ => 0,
    }
}

struct Leser<'a, 'd> {
    d: &'d Datei<'a>,
    bau: Bau,
    tiefe: u8,
    /// Tabellendefinition gesehen, Spalten folgen
    tab_def: bool,
}

impl<'a, 'd> Leser<'a, 'd> {
    fn new(d: &'d Datei<'a>, tiefe: u8) -> Self {
        Leser { d, bau: Bau::new(), tiefe, tab_def: false }
    }

    fn lauf(&mut self, s: &[u8]) {
        if self.d.v6 {
            self.lauf6(s)
        } else {
            self.lauf5(s)
        }
    }

    /// Teildokument (Kopf-/Fußzeile, Note) lesen.
    fn teil(&self, s: &[u8]) -> Option<Bau> {
        if self.tiefe >= 3 {
            return None;
        }
        let mut l = Leser::new(self.d, self.tiefe + 1);
        l.bau.zf.font = self.bau.zf.font.clone();
        l.bau.zf.size = self.bau.zf.size;
        l.lauf(s);
        Some(l.bau)
    }

    fn ascii(&mut self, s: &[u8], i: &mut usize) {
        let st = *i;
        while *i < s.len() && (0x20..0x7F).contains(&s[*i]) {
            *i += 1;
        }
        self.bau.text(&String::from_utf8_lossy(&s[st..*i]));
    }

    fn rand_l(&self) -> f32 {
        self.bau.seite.ml.unwrap_or(72.0)
    }

    // ------------------------------------------------------------ 6+

    fn lauf6(&mut self, s: &[u8]) {
        let mut i = 0;
        while i < s.len() {
            let c = s[i];
            match c {
                0x20..=0x7E => self.ascii(s, &mut i),
                0x80..=0xCF => {
                    match c {
                        0x80 | 0xCF => self.bau.ch(' '),
                        0x81 => self.bau.ch('\u{a0}'),
                        0x82 | 0x83 => self.bau.ch('\u{ad}'),
                        0x84 => self.bau.ch('\u{2011}'),
                        0x87 | 0xCC => self.bau.par(),
                        0xC7 => self.bau.page(),
                        _ => {}
                    }
                    i += 1;
                }
                0xD0..=0xEF => match gruppe6(s, i) {
                    Some(g) => {
                        i = g.end;
                        self.gruppe6(&g);
                    }
                    None => i += 1,
                },
                0xF0..=0xFF => {
                    let n = fest6(c);
                    if n > 0 && i + n <= s.len() && s[i + n - 1] == c {
                        match c {
                            0xF0 => {
                                if let Some(ch) = wp_char(s[i + 2], s[i + 1]) {
                                    self.bau.ch(ch);
                                }
                            }
                            0xF2 | 0xF3 => attr(&mut self.bau.zf, s[i + 1], c == 0xF2),
                            _ => {}
                        }
                        i += n;
                    } else {
                        // unbekannte feste Länge: bis zum schließenden Code (höchstens 32 Byte)
                        i = (i + 1..(i + 32).min(s.len())).find(|&k| s[k] == c).map_or(i + 1, |k| k + 1);
                    }
                }
                _ => i += 1,
            }
        }
    }

    /// 6+: Zellspanne aus den eingebetteten Unterfunktionen eines Zellcodes (`84`: Spalten-, Zeilenspanne).
    fn spanne6(d: &[u8]) -> (u16, u16) {
        let mut k = 0;
        while k + 3 <= d.len() {
            let id = d[k];
            if id < 0x80 {
                break;
            }
            let n = u16_at(d, k + 1) as usize;
            if n < 3 {
                break;
            }
            if id == 0x84 {
                let p = d.get(k + 3..(k + n).min(d.len())).unwrap_or(&[]);
                return ((*p.first().unwrap_or(&1) & 0x7F).max(1) as u16, (*p.get(1).unwrap_or(&1) & 0x7F).max(1) as u16);
            }
            k += n;
        }
        (1, 1)
    }

    fn gruppe6(&mut self, g: &Gruppe) {
        let d = g.data;
        let wpu = |o: usize| u16_at(d, o) as f32 * WPU;
        match g.code {
            // Zeilenende-Gruppe
            0xD0 => match g.sub {
                0x00..=0x03 => self.bau.ch(' '),
                0x04..=0x08 | 0x14..=0x16 => self.bau.par(),
                0x09 | 0x17 => self.bau.page(),
                0x0A => {
                    let (cs, rs) = Self::spanne6(d);
                    self.bau.cell(cs, rs);
                }
                0x0B..=0x10 => {
                    let (cs, rs) = Self::spanne6(d);
                    self.bau.row(cs, rs);
                }
                0x11..=0x13 => {
                    self.bau.table_end();
                    self.tab_def = false;
                }
                _ => {}
            },
            // Seitengruppe: Ränder oben/unten, Papierformat
            0xD1 => match g.sub {
                0x00 => Seite::set(&mut self.bau.seite.mt, wpu(0), 0.0, 1000.0),
                0x01 => Seite::set(&mut self.bau.seite.mb, wpu(0), 0.0, 1000.0),
                0x11 => self.form(wpu(0), wpu(2), d.get(5).copied().unwrap_or(0) == 1),
                _ => {}
            },
            // Spaltengruppe: Ränder links/rechts
            0xD2 => match g.sub {
                0x00 => Seite::set(&mut self.bau.seite.ml, wpu(0), 0.0, 1000.0),
                0x01 => Seite::set(&mut self.bau.seite.mr, wpu(0), 0.0, 1000.0),
                _ => {}
            },
            // Absatzgruppe
            0xD3 => match g.sub {
                0x02 => {
                    // Zeilenabstand: Nachkommaanteil (1/65536), ganzzahliger Anteil
                    let f = u16_at(d, 2) as f32 + u16_at(d, 0) as f32 / 65536.0;
                    if (0.5..=10.0).contains(&f) {
                        self.bau.af.lh = Some(f);
                    }
                }
                0x04 => self.tabs6(d),
                0x05 => self.bau.af.align = ausr(d.first().copied().unwrap_or(0)),
                0x0B => self.bau.af.ti = (i16_at(d, 0) as f32 * WPU).clamp(-1000.0, 1000.0),
                0x0C => {
                    self.bau.af.ml = (i16_at(d, 0) as f32 * WPU).clamp(-1000.0, 1000.0);
                    self.bau.af.mr = (i16_at(d, 2) as f32 * WPU).clamp(-1000.0, 1000.0);
                }
                _ => {}
            },
            // Zeichengruppe: Tabellendefinition, Schriftart, Schriftgröße
            0xD4 => match g.sub {
                0x0B => {
                    self.tab_def = true;
                    self.bau.next_widths.clear();
                }
                0x0D => {
                    if self.tab_def && self.bau.next_widths.len() < 64 {
                        self.bau.next_widths.push((u16_at(d, 1) as f32 * WPU).clamp(1.0, 2000.0));
                    }
                }
                0x1A => {
                    if let Some(f) = g.ids.first().and_then(|&id| self.d.font6(id)) {
                        self.bau.zf.font = Some(f);
                    }
                }
                0x1B => {
                    let s = u16_at(d, 0) as f32 / 50.0;
                    if (1.0..=1000.0).contains(&s) {
                        self.bau.zf.size = Some(s);
                    }
                }
                _ => {}
            },
            // Kopf-/Fußzeilen A, B
            0xD6 if g.sub <= 3 => {
                if let Some(t) = g.ids.first().and_then(|&id| self.d.teiltext6(id)) {
                    if let Some(sub) = self.teil(t) {
                        self.bau.set_hf(g.sub >= 2, sub);
                    }
                }
            }
            // Fuß-/Endnote
            0xD7 if g.sub <= 1 => {
                let sub = g.ids.first().and_then(|&id| self.d.teiltext6(id)).and_then(|t| self.teil(t)).unwrap_or_default();
                self.bau.note(g.sub == 1, sub);
            }
            // Tabulatorgruppe (Tabulator, Einzug, rechtsbündig …)
            0xE0 => self.bau.ch('\t'),
            _ => {}
        }
    }

    /// 6+: Tabulatoren – Bezug (0 = absolut, 1 = vom linken Rand), Verschiebung, Anzahl, dann je Art(1) Position(2);
    /// eine Art mit gesetztem Bit 7 ist ein Wiederholungszähler ohne Position.
    fn tabs6(&mut self, d: &[u8]) {
        let abs = d.first().copied().unwrap_or(0) == 0;
        let n = d.get(3).copied().unwrap_or(0) as usize;
        let mut k = 4;
        let mut tabs = Vec::new();
        for _ in 0..n {
            let Some(&t) = d.get(k) else { break };
            if t & 0x80 != 0 {
                k += 1;
                continue;
            }
            if k + 3 > d.len() {
                break;
            }
            let pos = u16_at(d, k + 1) as f32 * WPU - if abs { self.rand_l() } else { 0.0 };
            k += 3;
            tabs.push((pos, tab_art(t & 0x0F), leader((t >> 4) & 7)));
        }
        tabs.retain(|t| t.0 > 0.0 && t.0 < 2000.0);
        self.bau.af.tabs = tabs;
    }

    /// Papierformat (pt) übernehmen; Querformat dreht.
    fn form(&mut self, len: f32, w: f32, quer: bool) {
        if !(72.0..=5000.0).contains(&len) || !(72.0..=5000.0).contains(&w) {
            return;
        }
        let (mut w, mut h) = (w, len);
        if quer && w < h {
            std::mem::swap(&mut w, &mut h);
        }
        Seite::set(&mut self.bau.seite.w, w, 72.0, 5000.0);
        Seite::set(&mut self.bau.seite.h, h, 72.0, 5000.0);
    }

    // ------------------------------------------------------------ 5.x

    fn lauf5(&mut self, s: &[u8]) {
        let mut i = 0;
        while i < s.len() {
            let c = s[i];
            match c {
                0x20..=0x7E => self.ascii(s, &mut i),
                0x00..=0x1F | 0x7F => {
                    match c {
                        0x0A => self.bau.par(),
                        0x0C => self.bau.page(),
                        0x0B | 0x0D => self.bau.ch(' '),
                        0x09 => self.bau.ch('\t'),
                        _ => {}
                    }
                    i += 1;
                }
                0x80..=0xBF => {
                    match c {
                        0x81 => self.bau.af.align = Ausr::Block,
                        0x82 => self.bau.af.align = Ausr::Links,
                        0x8C => self.bau.par(),
                        0xA0 => self.bau.ch('\u{a0}'),
                        0xA9..=0xAB => self.bau.ch('-'),
                        0xAC..=0xAE => self.bau.ch('\u{ad}'),
                        _ => {}
                    }
                    i += 1;
                }
                0xC0..=0xCF => {
                    let n = fest5(c);
                    let ok = i + n <= s.len() && s[i + n - 1] == c;
                    let e = if ok { i + n } else { (i + 1..(i + 24).min(s.len())).find(|&k| s[k] == c).map_or(i + 1, |k| k + 1) };
                    if e > i + 1 {
                        match c {
                            0xC0 if e == i + 4 => {
                                if let Some(ch) = wp_char(s[i + 2], s[i + 1]) {
                                    self.bau.ch(ch);
                                }
                            }
                            0xC1 | 0xC2 => self.bau.ch('\t'),
                            0xC3 | 0xC4 if e == i + 3 => attr(&mut self.bau.zf, s[i + 1], c == 0xC3),
                            _ => {}
                        }
                    }
                    i = e;
                }
                0xD0..=0xFF => match gruppe5(s, i) {
                    Some(g) => {
                        i = g.end;
                        self.gruppe5(&g);
                    }
                    None => i += 1,
                },
            }
        }
    }

    fn gruppe5(&mut self, g: &Gruppe) {
        let d = g.data;
        let wpu = |o: usize| u16_at(d, o) as f32 * WPU;
        match (g.code, g.sub) {
            // Seitenformat: Ränder links/rechts (alt, alt, neu, neu)
            (0xD0, 0x01) => {
                Seite::set(&mut self.bau.seite.ml, wpu(4), 0.0, 1000.0);
                Seite::set(&mut self.bau.seite.mr, wpu(6), 0.0, 1000.0);
            }
            // Zeilenabstand (alt, neu; 8.8 Festkomma)
            (0xD0, 0x02) => {
                let f = u16_at(d, 2) as f32 / 256.0;
                if (0.5..=10.0).contains(&f) {
                    self.bau.af.lh = Some(f);
                }
            }
            (0xD0, 0x04) => self.tabs5(d),
            // Ränder oben/unten (alt, alt, neu, neu)
            (0xD0, 0x05) => {
                Seite::set(&mut self.bau.seite.mt, wpu(4), 0.0, 1000.0);
                Seite::set(&mut self.bau.seite.mb, wpu(6), 0.0, 1000.0);
            }
            // Ausrichtung (alt, neu)
            (0xD0, 0x06) => self.bau.af.align = ausr(d.get(1).copied().unwrap_or(0)),
            // Papierformat: neue Angaben ab 99 (Länge, Breite, Art, Ausrichtung)
            (0xD0, 0x0B) => self.form(wpu(99), wpu(101), d.get(104).copied().unwrap_or(0) == 1),
            // Schriftwechsel: Schriftnummer bei 25, Größe (1/3600 Zoll) bei 27
            (0xD1, 0x01) => {
                if let Some(f) = d.get(25).and_then(|&n| self.d.fonts5.get(n as usize)) {
                    self.bau.zf.font = Some(f.clone());
                }
                let s = u16_at(d, 27) as f32 / 50.0;
                if (1.0..=1000.0).contains(&s) {
                    self.bau.zf.size = Some(s);
                }
            }
            // Tabellendefinition: Merkmale, Schattierung, Spaltenzahl(2), dann ab 16 die Spaltenbreiten
            (0xD2, 0x0B) => {
                let n = (u16_at(d, 2) as usize).min(64);
                self.bau.next_widths = (0..n).map(|k| u16_at(d, 16 + 2 * k) as f32 * WPU).filter(|w| *w >= 1.0).collect();
                if self.bau.next_widths.len() != n {
                    self.bau.next_widths.clear();
                }
                self.tab_def = true;
            }
            // Kopf-/Fußzeilen A, B: Text ab 18
            (0xD5, 0..=3) => {
                if let Some(sub) = d.get(18..).and_then(|t| self.teil(t)) {
                    self.bau.set_hf(g.sub >= 2, sub);
                }
            }
            // Fuß-/Endnote: Merkmale(1), Nummer(2), Zeilenzahl n(1), n Werte(2), dann Text
            (0xD6, 0..=1) => {
                let n = d.get(3).copied().unwrap_or(0) as usize;
                let sub = d.get(4 + 2 * n..).and_then(|t| self.teil(t)).unwrap_or_default();
                self.bau.note(g.sub == 1, sub);
            }
            // Tabelle am Zeilenende: Zelle (Merkmale, Spalten-, Zeilenspanne), Zeile, Tabellenende
            (0xDC, 0x00) => self.bau.cell(spanne5(d).0, spanne5(d).1),
            (0xDC, 0x01) | (0xDD, 0x00..=0x01) => self.bau.row(spanne5(d).0, spanne5(d).1),
            (0xDC, 0x02) | (0xDD, 0x02) => {
                self.bau.table_end();
                self.tab_def = false;
            }
            _ => {}
        }
    }

    /// 5.x: Tabulatoren – alte Tabelle (40 Positionen, 20 Byte Arten), dann die neue: Positionen ab 100 (`FFFF` = Ende),
    /// Arten ab 180, je Byte zwei (hohes Halbbyte zuerst; Bits 0–1 Art, Bit 2 Punkte als Füllzeichen).
    fn tabs5(&mut self, d: &[u8]) {
        let mut tabs = Vec::new();
        for k in 0..40 {
            let p = u16_at(d, 100 + 2 * k);
            if p == 0xFFFF || 100 + 2 * k + 2 > d.len() {
                break;
            }
            let t = d.get(180 + k / 2).copied().unwrap_or(0);
            let t = if k % 2 == 0 { t >> 4 } else { t & 0x0F };
            let pos = p as f32 * WPU - self.rand_l();
            if pos > 0.0 && pos < 2000.0 {
                tabs.push((pos, tab_art(t & 3), (t & 4 != 0).then_some('.')));
            }
        }
        self.bau.af.tabs = tabs;
    }
}

fn spanne5(d: &[u8]) -> (u16, u16) {
    ((*d.get(1).unwrap_or(&1)).max(1) as u16, (*d.get(2).unwrap_or(&1) & 0x7F).max(1) as u16)
}

fn ausr(v: u8) -> Ausr {
    match v {
        1 | 4 => Ausr::Block,
        2 => Ausr::Mitte,
        3 => Ausr::Rechts,
        _ => Ausr::Links,
    }
}

fn tab_art(t: u8) -> TabKind {
    match t {
        1 => TabKind::Center,
        2 => TabKind::Right,
        3 => TabKind::Decimal,
        _ => TabKind::Left,
    }
}

fn leader(l: u8) -> Option<char> {
    match l {
        1 => Some('.'),
        2 => Some('-'),
        3 => Some('_'),
        _ => None,
    }
}

/// Liest eine WordPerfect-Datei als HTML.
fn wpd_html(b: &[u8]) -> Result<String, String> {
    if !is_wpd(b) {
        return Err("Das ist keine WordPerfect-Datei.".into());
    }
    if u16_at(b, 12) != 0 {
        return Err("Die WordPerfect-Datei ist verschlüsselt und kann nicht geöffnet werden.".into());
    }
    let start = u32_at(b, 4) as usize;
    if start < 16 || start >= b.len() {
        return Err("Die WordPerfect-Datei ist beschädigt (Textbereich fehlt).".into());
    }
    let v6 = b[10] >= 2;
    let pakete = if v6 { pakete6(b, start) } else { pakete5(b, start) };
    let mut d = Datei { b, v6, pakete, fonts5: Vec::new() };
    if !v6 {
        if let Some(p) = d.pakete.iter().find(|p| p.typ == WP5_SCHRIFTNAMEN).copied() {
            d.fonts5 = d.data(&p).split(|&c| c == 0).take(1024).map(|s| String::from_utf8_lossy(s).trim().to_string()).collect();
        }
    }
    let mut l = Leser::new(&d, 0);
    l.lauf(&b[start..]);
    if l.bau.chars() == 0 {
        return Err("In der WordPerfect-Datei wurde kein Text gefunden.".into());
    }
    Ok(l.bau.html())
}

/// Liest eine WordPerfect-Datei (`.wpd`, `.wp`).
pub fn import(b: &[u8]) -> Result<(Doc, Images), String> {
    Ok(super::html::import(&wpd_html(b)?))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, check, para_with, run_with};
    use crate::ownwrite::model::Block;
    use crate::ownwrite::{Align, Break, Caps, LineKind, LineSpacing, VPos};

    /// WPU aus pt.
    fn w(pt: f32) -> u16 {
        (pt / WPU).round() as u16
    }

    /// 6+-Datei: Kopf, Indexkopf mit Paketen, Textbereich.
    pub fn wp6(pakete: &[(u8, Vec<u8>)], body: &[u8]) -> Vec<u8> {
        let idx_end = 30 + 14 * pakete.len();
        let mut data = Vec::new();
        let mut entries = Vec::new();
        for (t, d) in pakete {
            let off = idx_end + data.len();
            let mut e = vec![0x08, *t, 1, 0, 0, 0];
            e.extend_from_slice(&(d.len() as u32).to_le_bytes());
            e.extend_from_slice(&(off as u32).to_le_bytes());
            entries.extend_from_slice(&e);
            data.extend_from_slice(d);
        }
        let start = idx_end + data.len();
        let mut v = vec![0u8; 16];
        v[..4].copy_from_slice(&[0xFF, b'W', b'P', b'C']);
        v[4..8].copy_from_slice(&(start as u32).to_le_bytes());
        v[8] = 1;
        v[9] = 10;
        v[10] = 2;
        v.extend_from_slice(&[2, 0]);
        v.extend_from_slice(&(pakete.len() as u16).to_le_bytes());
        v.extend_from_slice(&[0; 10]);
        v.extend_from_slice(&entries);
        v.extend_from_slice(&data);
        v.extend_from_slice(body);
        v
    }

    /// 6+-Funktionsgruppe nach der Beschreibung bauen.
    pub fn g6(code: u8, sub: u8, ids: &[u16], data: &[u8]) -> Vec<u8> {
        let mut inner = Vec::new();
        if ids.is_empty() {
            inner.push(0);
        } else {
            inner.push(0x80);
            inner.push(ids.len() as u8);
            for id in ids {
                inner.extend_from_slice(&id.to_le_bytes());
            }
        }
        inner.extend_from_slice(&(data.len() as u16).to_le_bytes());
        inner.extend_from_slice(data);
        let size = 4 + inner.len() + 3;
        let mut v = vec![code, sub];
        v.extend_from_slice(&(size as u16).to_le_bytes());
        v.extend_from_slice(&inner);
        v.extend_from_slice(&(size as u16).to_le_bytes());
        v.push(code);
        v
    }

    fn schrift6(name: &str) -> Vec<u8> {
        let mut d = vec![0u8; 22];
        let n: Vec<u8> = name.bytes().flat_map(|c| [c, 0]).collect();
        d.extend_from_slice(&(n.len() as u16).to_le_bytes());
        d.extend_from_slice(&n);
        d
    }

    fn textpaket(t: &[u8]) -> Vec<u8> {
        let mut d = 1u16.to_le_bytes().to_vec();
        d.extend_from_slice(&0u32.to_le_bytes());
        d.extend_from_slice(&(t.len() as u32).to_le_bytes());
        d.extend_from_slice(t);
        d
    }

    const HRT: u8 = 0xCC;

    #[test]
    fn wp6_text_attribute_und_sonderzeichen() {
        let mut b = Vec::new();
        b.extend_from_slice(b"Hallo ");
        b.extend_from_slice(&[0xF2, 12, 0xF2]);
        b.extend_from_slice(b"fette");
        b.extend_from_slice(&[0xF3, 12, 0xF3]);
        b.extend_from_slice(b" Welt");
        b.push(HRT);
        b.extend_from_slice(&[0xF2, 8, 0xF2]);
        b.extend_from_slice(b"Kursiv");
        b.extend_from_slice(&[0xF3, 8, 0xF3, 0xF0, 37, 1, 0xF0, 0x81]);
        b.extend_from_slice(&[0xF2, 15, 0xF2]);
        b.extend_from_slice(b"Kapitaelchen");
        b.extend_from_slice(&[0xF3, 15, 0xF3]);
        b.extend_from_slice(&g6(0xD0, 0x04, &[], &[]));
        b.extend_from_slice(&[0xF2, 5, 0xF2]);
        b.extend_from_slice(b"hoch");
        b.extend_from_slice(&[0xF3, 5, 0xF3, 0xF2, 1, 0xF2]);
        b.extend_from_slice(b"riesig");
        b.extend_from_slice(&[0xF3, 1, 0xF3]);
        let (d, _) = import(&wp6(&[], &b)).unwrap();
        check(&d);
        let t = all_text(&d);
        assert!(t.contains("Hallo fette Welt") && t.contains("Kursivö\u{a0}Kapitaelchen"), "{t}");
        assert_eq!(run_with(&d, "fette").unwrap().a.p.bold, Some(true));
        assert_eq!(run_with(&d, "Kursiv").unwrap().a.p.italic, Some(true));
        assert_eq!(run_with(&d, "Kapitaelchen").unwrap().a.p.caps, Some(Caps::Small));
        assert_eq!(run_with(&d, "hoch").unwrap().a.p.pos, Some(VPos::Sup));
        assert_eq!(run_with(&d, "riesig").unwrap().a.p.size, Some(18.0));
        assert!(para_with(&d, "hoch").is_some());
    }

    #[test]
    fn wp6_absatzformat_tabulatoren_seitenformat() {
        let mut b = Vec::new();
        // Seitenränder: oben 1 Zoll, unten 0,5 Zoll, links 1,5 Zoll, rechts 1 Zoll; Papier Letter
        b.extend_from_slice(&g6(0xD1, 0x00, &[], &w(72.0).to_le_bytes()));
        b.extend_from_slice(&g6(0xD1, 0x01, &[], &w(36.0).to_le_bytes()));
        b.extend_from_slice(&g6(0xD2, 0x00, &[], &w(108.0).to_le_bytes()));
        b.extend_from_slice(&g6(0xD2, 0x01, &[], &w(72.0).to_le_bytes()));
        let mut form = w(792.0).to_le_bytes().to_vec();
        form.extend_from_slice(&w(612.0).to_le_bytes());
        form.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&g6(0xD1, 0x11, &[], &form));
        // zentriert, Zeilenabstand 1,5, Erstzeileneinzug 0,5 Zoll
        b.extend_from_slice(&g6(0xD3, 0x05, &[], &[2]));
        b.extend_from_slice(&g6(0xD3, 0x02, &[], &[0, 0x80, 1, 0]));
        b.extend_from_slice(&g6(0xD3, 0x0B, &[], &w(36.0).to_le_bytes()));
        b.extend_from_slice(b"Mittig");
        b.push(HRT);
        // Blocksatz, Absatzränder, Tabulatoren (absolut): rechts mit Punkten bei 4 Zoll, dezimal bei 5 Zoll
        b.extend_from_slice(&g6(0xD3, 0x05, &[], &[1]));
        b.extend_from_slice(&g6(0xD3, 0x0B, &[], &0u16.to_le_bytes()));
        let mut lr = w(18.0).to_le_bytes().to_vec();
        lr.extend_from_slice(&w(9.0).to_le_bytes());
        b.extend_from_slice(&g6(0xD3, 0x0C, &[], &lr));
        let mut tabs = vec![0, 0, 0, 2, 0x12];
        tabs.extend_from_slice(&w(288.0).to_le_bytes());
        tabs.push(3);
        tabs.extend_from_slice(&w(360.0).to_le_bytes());
        b.extend_from_slice(&g6(0xD3, 0x04, &[], &tabs));
        b.extend_from_slice(b"Block");
        b.extend_from_slice(&g6(0xE0, 0x00, &[], &[]));
        b.extend_from_slice(b"12,50");
        b.extend_from_slice(&g6(0xD0, 0x09, &[], &[]));
        b.extend_from_slice(b"Neue Seite");
        let (d, _) = import(&wp6(&[], &b)).unwrap();
        check(&d);
        let p = para_with(&d, "Mittig").unwrap();
        assert_eq!(p.p.align, Some(Align::Center));
        assert!(matches!(p.p.line_spacing, Some(LineSpacing::Prop(x)) if (x - 1.5).abs() < 0.01), "{:?}", p.p.line_spacing);
        assert!((p.p.indent_first.unwrap() - 36.0).abs() < 0.1);
        let q = para_with(&d, "Block").unwrap();
        assert_eq!(q.p.align, Some(Align::Justify));
        assert!((q.p.indent_left.unwrap() - 18.0).abs() < 0.1 && (q.p.indent_right.unwrap() - 9.0).abs() < 0.1);
        let tabs = q.p.tabs.clone().unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!((tabs[0].kind, tabs[0].fill), (TabKind::Right, Some('.')));
        // 4 Zoll ab Blattrand − 1,5 Zoll Rand − 18 pt Einzug
        assert!((tabs[0].pos - (288.0 - 108.0 - 18.0)).abs() < 0.5, "{}", tabs[0].pos);
        assert_eq!(tabs[1].kind, TabKind::Decimal);
        assert!(q.text().contains("Block\t12,50"));
        assert_eq!(para_with(&d, "Neue Seite").unwrap().p.break_before, Some(Break::Page));
        let ps = &d.styles.page_or_default("Standard").p;
        assert!((ps.w - 612.0).abs() < 0.5 && (ps.h - 792.0).abs() < 0.5, "{} {}", ps.w, ps.h);
        assert!((ps.mt - 72.0).abs() < 0.5 && (ps.mb - 36.0).abs() < 0.5 && (ps.ml - 108.0).abs() < 0.5 && (ps.mr - 72.0).abs() < 0.5);
    }

    #[test]
    fn wp6_schrift_aus_schriftbeschreibung() {
        let mut b = Vec::new();
        b.extend_from_slice(&g6(0xD4, 0x1A, &[1], &[0; 8]));
        b.extend_from_slice(&g6(0xD4, 0x1B, &[], &(14u16 * 50).to_le_bytes()));
        b.extend_from_slice(b"Grosse Schrift");
        let (d, _) = import(&wp6(&[(0x55, schrift6("Courier New Regular"))], &b)).unwrap();
        let r = run_with(&d, "Grosse").unwrap();
        assert_eq!(r.a.p.size, Some(14.0));
        assert!(r.a.p.font.as_deref().is_some_and(|f| f.contains("Courier")), "{:?}", r.a.p.font);
    }

    fn zelle(cs: u8, rs: u8) -> Vec<u8> {
        vec![0x84, 5, 0, cs, rs]
    }

    #[test]
    fn wp6_tabelle_mit_verbundenen_zellen() {
        let mut b = Vec::new();
        b.extend_from_slice(b"Davor");
        b.push(HRT);
        b.extend_from_slice(&g6(0xD4, 0x0B, &[], &[0, 0, 0, 0]));
        for wd in [144.0, 72.0, 72.0] {
            let mut c = vec![0];
            c.extend_from_slice(&w(wd).to_le_bytes());
            b.extend_from_slice(&g6(0xD4, 0x0D, &[], &c));
        }
        b.extend_from_slice(&g6(0xD0, 0x0B, &[], &zelle(1, 1)));
        b.extend_from_slice(b"A1");
        b.extend_from_slice(&g6(0xD0, 0x0A, &[], &zelle(2, 1)));
        b.extend_from_slice(b"B1 breit");
        b.extend_from_slice(&g6(0xD0, 0x0B, &[], &zelle(1, 1)));
        b.extend_from_slice(b"A2");
        b.push(HRT);
        b.extend_from_slice(b"A2 zweiter Absatz");
        b.extend_from_slice(&g6(0xD0, 0x0A, &[], &[]));
        b.extend_from_slice(b"B2");
        b.extend_from_slice(&g6(0xD0, 0x0A, &[], &[]));
        b.extend_from_slice(b"C2");
        b.extend_from_slice(&g6(0xD0, 0x11, &[], &[]));
        b.extend_from_slice(b"Danach");
        let (d, _) = import(&wp6(&[], &b)).unwrap();
        check(&d);
        let t = d.body().blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("Tabelle");
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0].cells[1].cs, 2);
        assert_eq!(t.rows[1].cells.len(), 3);
        assert_eq!(d.story(t.rows[1].cells[0].story).blocks.len(), 2);
        assert!(d.story(t.rows[1].cells[2].story).plain().contains("C2"));
        assert_eq!(t.cols.len(), 3);
        assert!(t.cols[0] > t.cols[1] * 1.5, "{:?}", t.cols);
        let all = all_text(&d);
        assert!(all.contains("Davor") && all.contains("Danach"));
    }

    #[test]
    fn wp6_kopf_fusszeile_und_noten() {
        let mut b = Vec::new();
        b.extend_from_slice(&g6(0xD6, 0x00, &[1], &[0]));
        b.extend_from_slice(&g6(0xD6, 0x02, &[2], &[0]));
        b.extend_from_slice(b"Text mit Fussnote");
        b.extend_from_slice(&g6(0xD7, 0x00, &[3], &[]));
        b.extend_from_slice(b" und Endnote");
        b.extend_from_slice(&g6(0xD7, 0x01, &[4], &[]));
        b.push(HRT);
        let mut fett = vec![0xF2, 12, 0xF2];
        fett.extend_from_slice(b"Kopfzeile A");
        let p = [(0x10, textpaket(&fett)), (0x10, textpaket(b"Fusszeile A")), (0x10, textpaket(b"Inhalt der Fussnote")), (0x10, textpaket(b"Inhalt der Endnote"))];
        let (d, _) = import(&wp6(&p, &b)).unwrap();
        check(&d);
        let ps = &d.styles.page_or_default("Standard").p;
        assert!(ps.header.on && d.story(ps.header.story).plain().contains("Kopfzeile A"));
        assert!(ps.footer.on && d.story(ps.footer.story).plain().contains("Fusszeile A"));
        assert_eq!(d.notes.len(), 2);
        let mut texts: Vec<(bool, String)> = d.notes.values().map(|n| (n.end, d.story(n.story).plain())).collect();
        texts.sort();
        assert!(!texts[0].0 && texts[0].1.contains("Inhalt der Fussnote"), "{texts:?}");
        assert!(texts[1].0 && texts[1].1.contains("Inhalt der Endnote"), "{texts:?}");
    }

    // ------------------------------------------------------------ 5.x

    /// 5.x-Datei: Kopf, ein Indexblock mit Paketen, Textbereich.
    pub fn wp5(pakete: &[(u16, Vec<u8>)], body: &[u8]) -> Vec<u8> {
        let idx = 16 + 10 + 10 * pakete.len();
        let mut data = Vec::new();
        let mut ent = Vec::new();
        for (t, d) in pakete {
            ent.extend_from_slice(&t.to_le_bytes());
            ent.extend_from_slice(&(d.len() as u32).to_le_bytes());
            ent.extend_from_slice(&((idx + data.len()) as u32).to_le_bytes());
            data.extend_from_slice(d);
        }
        let start = idx + data.len();
        let mut v = vec![0u8; 16];
        v[..4].copy_from_slice(&[0xFF, b'W', b'P', b'C']);
        v[4..8].copy_from_slice(&(start as u32).to_le_bytes());
        v[8] = 1;
        v[9] = 10;
        v[10] = 0;
        v[11] = 1;
        v.extend_from_slice(&0xFFFBu16.to_le_bytes());
        v.extend_from_slice(&(pakete.len() as u16).to_le_bytes());
        v.extend_from_slice(&(10 * pakete.len() as u16 + 10).to_le_bytes());
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(&ent);
        v.extend_from_slice(&data);
        v.extend_from_slice(body);
        v
    }

    /// 5.x-Funktionsgruppe nach der Beschreibung bauen.
    pub fn g5(code: u8, sub: u8, data: &[u8]) -> Vec<u8> {
        let len = (data.len() + 4) as u16;
        let mut v = vec![code, sub];
        v.extend_from_slice(&len.to_le_bytes());
        v.extend_from_slice(data);
        v.extend_from_slice(&len.to_le_bytes());
        v.extend_from_slice(&[sub, code]);
        v
    }

    fn alt_neu(a: f32, b: f32) -> Vec<u8> {
        let mut v = vec![0u8; 4];
        v.extend_from_slice(&w(a).to_le_bytes());
        v.extend_from_slice(&w(b).to_le_bytes());
        v
    }

    #[test]
    fn wp5_text_attribute_absatz_und_seite() {
        let mut b = Vec::new();
        b.extend_from_slice(&g5(0xD0, 0x01, &alt_neu(90.0, 54.0)));
        b.extend_from_slice(&g5(0xD0, 0x05, &alt_neu(36.0, 72.0)));
        let mut form = vec![0u8; 99];
        form.extend_from_slice(&w(842.0).to_le_bytes());
        form.extend_from_slice(&w(595.0).to_le_bytes());
        form.extend_from_slice(&[0, 1]);
        b.extend_from_slice(&g5(0xD0, 0x0B, &form));
        b.extend_from_slice(&g5(0xD0, 0x06, &[0, 3]));
        b.extend_from_slice(&g5(0xD0, 0x02, &[0, 1, 0, 2]));
        let mut f = vec![0u8; 25];
        f.push(1);
        f.push(0);
        f.extend_from_slice(&(10u16 * 50).to_le_bytes());
        b.extend_from_slice(&g5(0xD1, 0x01, &f));
        b.extend_from_slice(b"Rechts ");
        b.extend_from_slice(&[0xC3, 14, 0xC3]);
        b.extend_from_slice(b"unterstrichen");
        b.extend_from_slice(&[0xC4, 14, 0xC4, 0xC0, 64, 1, 0xC0]);
        b.push(0x0A);
        b.extend_from_slice(&g5(0xD0, 0x06, &[3, 0]));
        let mut tabs = vec![0u8; 100];
        let mut pos = Vec::new();
        for p in [90.0 + 72.0, 90.0 + 144.0] {
            pos.extend_from_slice(&w(p).to_le_bytes());
        }
        pos.extend_from_slice(&0xFFFFu16.to_le_bytes());
        pos.resize(80, 0xFF);
        tabs.extend_from_slice(&pos);
        let mut arten = vec![0x26u8];
        arten.resize(20, 0);
        tabs.extend_from_slice(&arten);
        tabs.extend_from_slice(&[0, 0]);
        b.extend_from_slice(&g5(0xD0, 0x04, &tabs));
        b.extend_from_slice(b"Links");
        b.extend_from_slice(&[0xC1, 0, 0, 0, 0, 0, 0, 0, 0xC1]);
        b.extend_from_slice(b"Tab");
        b.push(0x0C);
        b.extend_from_slice(b"Seite zwei");
        let (d, _) = import(&wp5(&[(7, b"Times\0Arial\0".to_vec())], &b)).unwrap();
        check(&d);
        let t = all_text(&d);
        assert!(t.contains("Rechts unterstrichenß") && t.contains("Links\tTab"), "{t}");
        let r = run_with(&d, "unterstrichen").unwrap();
        assert_eq!(r.a.p.underline, Some(LineKind::Single));
        assert_eq!(r.a.p.size, Some(10.0));
        assert!(r.a.p.font.as_deref().is_some_and(|f| f.contains("Arial")), "{:?}", r.a.p.font);
        let p = para_with(&d, "Rechts").unwrap();
        assert_eq!(p.p.align, Some(Align::Right));
        assert!(matches!(p.p.line_spacing, Some(LineSpacing::Prop(x)) if (x - 2.0).abs() < 0.01));
        let q = para_with(&d, "Links").unwrap();
        assert!(q.p.align.is_none() || q.p.align == Some(Align::Left));
        let tabs = q.p.tabs.clone().unwrap();
        assert_eq!(tabs.len(), 2);
        assert_eq!((tabs[0].kind, tabs[0].fill), (TabKind::Right, None));
        assert_eq!((tabs[1].kind, tabs[1].fill), (TabKind::Right, Some('.')));
        assert!((tabs[0].pos - 72.0).abs() < 0.5);
        assert_eq!(para_with(&d, "Seite zwei").unwrap().p.break_before, Some(Break::Page));
        let ps = &d.styles.page_or_default("Standard").p;
        assert!((ps.ml - 90.0).abs() < 0.5 && (ps.mr - 54.0).abs() < 0.5 && (ps.mt - 36.0).abs() < 0.5 && (ps.mb - 72.0).abs() < 0.5);
        assert!((ps.w - 842.0).abs() < 0.5 && (ps.h - 595.0).abs() < 0.5, "Querformat {} {}", ps.w, ps.h);
    }

    #[test]
    fn wp5_tabelle_kopfzeile_fussnote() {
        let mut b = Vec::new();
        let mut kopf = vec![0u8; 18];
        kopf.extend_from_slice(b"Kopf ");
        kopf.extend_from_slice(&[0xC3, 12, 0xC3]);
        kopf.extend_from_slice(b"fett");
        kopf.extend_from_slice(&[0xC4, 12, 0xC4]);
        b.extend_from_slice(&g5(0xD5, 0x00, &kopf));
        let mut fuss = vec![0u8; 18];
        fuss.extend_from_slice(b"Fuss");
        b.extend_from_slice(&g5(0xD5, 0x03, &fuss));
        b.extend_from_slice(b"Satz");
        let mut note = vec![0, 1, 0, 1, 0, 0];
        note.extend_from_slice(b"Notentext");
        b.extend_from_slice(&g5(0xD6, 0x00, &note));
        b.push(0x0A);
        let mut def = vec![0, 0, 2, 0];
        def.resize(16, 0);
        def.extend_from_slice(&w(200.0).to_le_bytes());
        def.extend_from_slice(&w(100.0).to_le_bytes());
        b.extend_from_slice(&g5(0xD2, 0x0B, &def));
        b.extend_from_slice(&g5(0xDC, 0x01, &[0, 1, 1]));
        b.extend_from_slice(b"Z1S1");
        b.extend_from_slice(&g5(0xDC, 0x00, &[0, 1, 2]));
        b.extend_from_slice(b"Z1S2 hoch");
        b.extend_from_slice(&g5(0xDD, 0x00, &[0, 1, 1]));
        b.extend_from_slice(b"Z2S1");
        b.extend_from_slice(&g5(0xDC, 0x02, &[]));
        b.extend_from_slice(b"Ende");
        let (d, _) = import(&wp5(&[], &b)).unwrap();
        check(&d);
        let ps = &d.styles.page_or_default("Standard").p;
        assert!(ps.header.on && d.story(ps.header.story).plain().contains("Kopf fett"));
        assert!(ps.footer.on && d.story(ps.footer.story).plain().contains("Fuss"));
        assert_eq!(d.notes.len(), 1);
        let n = d.notes.values().next().unwrap();
        assert!(!n.end && d.story(n.story).plain().contains("Notentext"));
        let t = d.body().blocks.iter().find_map(|b| if let Block::Table(t) = b { Some(t) } else { None }).expect("Tabelle");
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0].cells[1].rs, 2);
        assert!(t.cols[0] > t.cols[1] * 1.5, "{:?}", t.cols);
        assert!(all_text(&d).contains("Ende"));
    }

    #[test]
    fn wpd_fehler_ohne_absturz() {
        assert!(import(b"nichts").is_err());
        let f = wp6(&[], b"Abc");
        let mut g = f.clone();
        g[4..8].copy_from_slice(&9999u32.to_le_bytes());
        assert!(import(&g).is_err());
        let mut g = f.clone();
        g[12] = 1;
        assert!(import(&g).unwrap_err().contains("verschlüsselt"));
        assert!(import(&wp6(&[], &[0xCC, 0xF2, 1, 0xF2])).is_err());
    }

    #[test]
    fn wpd_zufallsbytes_ohne_absturz() {
        let mut body6 = b"Text ".to_vec();
        body6.extend_from_slice(&g6(0xD4, 0x1A, &[1], &[0; 8]));
        body6.extend_from_slice(&g6(0xD6, 0x00, &[2], &[0]));
        body6.extend_from_slice(&g6(0xD0, 0x0B, &[], &zelle(3, 2)));
        body6.extend_from_slice(b"Zelle");
        body6.extend_from_slice(&g6(0xD3, 0x04, &[], &[0, 0, 0, 9, 0x81, 2, 0, 0]));
        body6.extend_from_slice(&g6(0xD7, 0x00, &[9], &[]));
        let base6 = wp6(&[(0x55, schrift6("Arial")), (0x10, textpaket(b"K\xCC\xF2\x0C"))], &body6);
        let mut body5 = b"Text ".to_vec();
        body5.extend_from_slice(&g5(0xD5, 0x00, &[0; 20]));
        body5.extend_from_slice(&g5(0xDC, 0x00, &[0, 200, 200]));
        body5.extend_from_slice(&g5(0xD0, 0x04, &[0xFF; 30]));
        let base5 = wp5(&[(7, b"A\0B".to_vec())], &body5);
        let mut seed = 77u64;
        for base in [&base6, &base5] {
            for n in 0..400 {
                let mut g = base.clone();
                for _ in 0..(1 + n % 9) {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let i = 4 + (seed >> 33) as usize % (g.len() - 4);
                    g[i] = (seed >> 13) as u8;
                }
                let _ = import(&g);
                g.truncate(16 + (seed as usize >> 7) % (g.len() - 16));
                let _ = import(&g);
            }
        }
        // reine Zufallsdaten hinter dem Kopf
        for k in 0..200u64 {
            let mut g = wp6(&[], b"");
            g.extend(crate::ownwrite::io::text::fixtures::noise(k, 300));
            let _ = import(&g);
            g[10] = 0;
            let _ = import(&g);
        }
    }
}
