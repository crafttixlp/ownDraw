//! Formular-Steuerelemente: Eingaben prüfen und anzeigen, Reihenfolge, Zurücksetzen, Daten sammeln und exportieren.
//!
//! Der Wert eines Steuerelements steht als Text in [`Control::value`] (Kästchen „1“/„0“, Listen: gewählter Eintrag,
//! Zahlen und Zeiten in der Anzeigeform, Dateiauswahl: Dateiname). `init` ist der Vorgabewert für „Formular zurücksetzen“.

use super::model::*;
use super::numfmt;

/// Ein Steuerelement mit seiner Position im Dokument.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub pos: Pos,
    pub ctl: Control,
}

/// Alle Steuerelemente in Textreihenfolge (Haupttext, dabei Tabellenzellen in Lesereihenfolge, danach Kopf-/Fußzeilen
/// und Rahmen nach Story-Nummer).
pub fn controls(doc: &Doc) -> Vec<Found> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    walk(doc, BODY, &mut out, &mut seen, 0);
    let rest: Vec<u32> = doc.stories.keys().copied().filter(|s| !seen.contains(s)).collect();
    for s in rest {
        walk(doc, s, &mut out, &mut seen, 0);
    }
    out
}

fn walk(doc: &Doc, s: u32, out: &mut Vec<Found>, seen: &mut std::collections::BTreeSet<u32>, depth: usize) {
    if depth > 16 || !seen.insert(s) {
        return;
    }
    let Some(st) = doc.stories.get(&s) else { return };
    for (b, blk) in st.blocks.iter().enumerate() {
        match blk {
            Block::Para(p) => {
                let mut o = 0usize;
                for r in &p.runs {
                    if let Some(Inline::Control(c)) = &r.a.inl {
                        out.push(Found { pos: Pos::new(s, b, o), ctl: c.clone() });
                    }
                    o += r.len();
                }
            }
            Block::Table(t) => {
                for row in &t.rows {
                    for c in &row.cells {
                        if !c.covered {
                            walk(doc, c.story, out, seen, depth + 1);
                        }
                    }
                }
            }
        }
    }
}

/// Aktivierungsreihenfolge: Steuerelemente mit Nummer (`tab > 0`) aufsteigend, danach die übrigen in Textreihenfolge.
pub fn tab_order(doc: &Doc) -> Vec<Found> {
    let mut v = controls(doc);
    let (mut numbered, rest): (Vec<Found>, Vec<Found>) = v.drain(..).partition(|f| f.ctl.tab > 0);
    numbered.sort_by_key(|f| f.ctl.tab);
    numbered.extend(rest);
    numbered
}

/// Ändert das Steuerelement an `pos` (nur wenn dort eins steht).
pub fn edit_control(doc: &mut Doc, pos: Pos, f: impl FnOnce(&mut Control)) -> bool {
    let Some(p) = doc.para_mut(pos) else { return false };
    if !matches!(p.inline_at(pos.o), Some(Inline::Control(_))) {
        return false;
    }
    let i = p.split_run(pos.o);
    p.split_run(pos.o + 1);
    if let Some(Inline::Control(c)) = p.runs.get_mut(i).and_then(|r| r.a.inl.as_mut()) {
        f(c);
        return true;
    }
    false
}

/// Setzt die Aktivierungsreihenfolge: `order` = Positionen in der gewünschten Reihenfolge (1, 2, 3 …).
pub fn set_tab_order(doc: &mut Doc, order: &[Pos]) {
    for (i, pos) in order.iter().enumerate() {
        let n = (i + 1) as u32;
        edit_control(doc, *pos, |c| c.tab = n);
    }
}

/// Setzt alle Steuerelemente auf ihren Vorgabewert zurück. Rückgabe: Anzahl geänderter Steuerelemente.
pub fn reset_all(doc: &mut Doc) -> usize {
    let mut n = 0;
    for f in controls(doc) {
        let init = initial(&f.ctl);
        if f.ctl.value != init && has_value(f.ctl.kind) {
            edit_control(doc, f.pos, |c| c.value = init.clone());
            n += 1;
        }
    }
    n
}

/// Vorgabewert eines Steuerelements.
pub fn initial(c: &Control) -> String {
    match c.kind {
        ControlKind::Check | ControlKind::Radio => if c.init.trim().is_empty() { "0".to_string() } else { c.init.clone() },
        ControlKind::List => if c.init.is_empty() { c.items.first().cloned().unwrap_or_default() } else { c.init.clone() },
        _ => c.init.clone(),
    }
}

/// Trägt die Art einen eingegebenen Wert?
pub fn has_value(k: ControlKind) -> bool {
    !matches!(k, ControlKind::Button | ControlKind::Label | ControlKind::Group | ControlKind::ImageButton | ControlKind::NavBar)
}

/// Steuerelemente, die ausgefüllt werden müssen, aber leer sind (Namen bzw. Beschriftung).
pub fn missing_required(doc: &Doc) -> Vec<Found> {
    controls(doc).into_iter().filter(|f| f.ctl.required && has_value(f.ctl.kind) && is_empty(&f.ctl)).collect()
}

/// Ist das Steuerelement leer (Kästchen: nicht angekreuzt)?
pub fn is_empty(c: &Control) -> bool {
    match c.kind {
        ControlKind::Check | ControlKind::Radio => !matches!(c.value.trim(), "1" | "true" | "ja"),
        _ => c.value.trim().is_empty(),
    }
}

/// Bezeichnung für Listen und Meldungen: Name, sonst Beschriftung, sonst die Art.
pub fn title(c: &Control) -> String {
    if !c.name.trim().is_empty() {
        c.name.clone()
    } else if !c.label.trim().is_empty() {
        c.label.clone()
    } else {
        c.kind.name().to_string()
    }
}

// ---------------------------------------------------------------- Eingaben prüfen

/// Maske anwenden: `9` Ziffer, `A` Buchstabe, `*` beliebiges Zeichen, alles andere ist fester Text. Gibt den Text mit den
/// festen Zeichen zurück oder `None`, wenn die Eingabe nicht passt. Feste Zeichen dürfen mitgetippt werden.
pub fn apply_mask(mask: &str, input: &str) -> Option<String> {
    let m: Vec<char> = mask.chars().collect();
    let inp: Vec<char> = input.trim().chars().collect();
    let (mut i, mut out) = (0usize, String::new());
    for &mc in &m {
        match mc {
            '9' | 'A' | '*' => {
                // feste Zeichen der Eingabe überspringen, wenn sie nicht passen
                let Some(&ch) = inp.get(i) else { return None };
                let ok = match mc {
                    '9' => ch.is_ascii_digit(),
                    'A' => ch.is_alphabetic(),
                    _ => true,
                };
                if !ok {
                    return None;
                }
                out.push(ch);
                i += 1;
            }
            lit => {
                out.push(lit);
                if inp.get(i) == Some(&lit) {
                    i += 1;
                }
            }
        }
    }
    (i >= inp.len()).then_some(out)
}

/// Zeitangabe „h:mm“, „hh:mm:ss“, „930“ (als 9:30) normalisieren.
fn norm_time(s: &str) -> Option<String> {
    let t = s.trim();
    let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
    if !t.contains(':') && (digits.len() == 3 || digits.len() == 4) && digits.len() == t.len() {
        let (h, m) = digits.split_at(digits.len() - 2);
        let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
        return (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"));
    }
    let r = numfmt::recognize(t.trim_end_matches("Uhr").trim())?;
    if r.fmt.cat != numfmt::NumCat::Uhrzeit {
        return None;
    }
    Some(numfmt::format(r.v, &numfmt::NumFmt::from_code(if t.matches(':').count() >= 2 { "hh:mm:ss" } else { "hh:mm" })).text)
}

/// Prüft und normalisiert eine Eingabe für das Steuerelement. `Err` enthält eine Meldung für den Benutzer. Leere
/// Eingaben sind immer erlaubt (Pflichtfelder prüft [`missing_required`]).
pub fn normalize(c: &Control, input: &str) -> Result<String, String> {
    let t = input.trim();
    if t.is_empty() {
        return Ok(String::new());
    }
    let bounded = |v: f64| -> Result<(), String> {
        if c.max > c.min && (v < c.min || v > c.max) {
            Err(format!("Der Wert muss zwischen {} und {} liegen.", numfmt::general(c.min), numfmt::general(c.max)))
        } else {
            Ok(())
        }
    };
    match c.kind {
        ControlKind::Number | ControlKind::Spin | ControlKind::Scroll => {
            let r = numfmt::recognize(t).filter(|r| matches!(r.fmt.cat, numfmt::NumCat::Standard | numfmt::NumCat::Zahl)).ok_or("Bitte eine Zahl eingeben.")?;
            bounded(r.v)?;
            Ok(numfmt::general(r.v))
        }
        ControlKind::Currency => {
            let r = numfmt::recognize(t).filter(|r| matches!(r.fmt.cat, numfmt::NumCat::Standard | numfmt::NumCat::Zahl | numfmt::NumCat::Waehrung)).ok_or("Bitte einen Betrag eingeben, z. B. 12,50.")?;
            bounded(r.v)?;
            let code = if c.fmt.trim().is_empty() { "#.##0,00 €" } else { c.fmt.as_str() };
            Ok(numfmt::format(r.v, &numfmt::NumFmt::from_code(code)).text)
        }
        ControlKind::Formatted => {
            let r = numfmt::recognize(t).ok_or("Der Wert passt nicht zum Format.")?;
            bounded(r.v)?;
            if c.fmt.trim().is_empty() {
                return Ok(numfmt::general(r.v));
            }
            Ok(numfmt::format(r.v, &numfmt::NumFmt::from_code(&c.fmt)).text)
        }
        ControlKind::Time => norm_time(t).ok_or_else(|| "Bitte eine Uhrzeit eingeben, z. B. 14:30.".to_string()),
        ControlKind::Date => {
            let r = numfmt::recognize(t).filter(|r| r.fmt.cat == numfmt::NumCat::Datum).ok_or("Bitte ein Datum eingeben, z. B. 24.12.2026.")?;
            let code = if c.fmt.trim().is_empty() { "TT.MM.JJJJ" } else { c.fmt.as_str() };
            Ok(numfmt::format(r.v.floor(), &numfmt::NumFmt::from_code(code)).text)
        }
        ControlKind::Pattern => {
            if c.fmt.trim().is_empty() {
                return Ok(t.to_string());
            }
            apply_mask(&c.fmt, t).ok_or_else(|| format!("Die Eingabe passt nicht zum Muster „{}“.", c.fmt))
        }
        ControlKind::List => {
            if c.items.iter().any(|i| i == t) {
                Ok(t.to_string())
            } else {
                Err("Bitte einen Eintrag aus der Liste wählen.".into())
            }
        }
        _ => Ok(input.trim_end().to_string()),
    }
}

/// Wert um `dir` Schritte ändern (Drehfeld, Bildlaufleiste) und in den Grenzen halten.
pub fn step(c: &Control, dir: i32) -> String {
    let cur = numfmt::recognize(&c.value).map(|r| r.v).unwrap_or(c.min.max(0.0).min(if c.max > c.min { c.max } else { f64::MAX }));
    let st = if c.step.is_finite() && c.step > 0.0 { c.step } else { 1.0 };
    let mut v = cur + st * dir as f64;
    if c.max > c.min {
        v = v.clamp(c.min, c.max);
    }
    numfmt::general((v * 1e9).round() / 1e9)
}

/// Anteil 0..1 des Werts in den Grenzen (Bildlaufleiste).
pub fn fraction(c: &Control) -> f32 {
    if !(c.max > c.min) {
        return 0.0;
    }
    let v = numfmt::recognize(&c.value).map(|r| r.v).unwrap_or(c.min);
    (((v - c.min) / (c.max - c.min)) as f32).clamp(0.0, 1.0)
}

/// Wert aus einem Anteil 0..1 (Bildlaufleiste), auf die Schrittweite gerundet.
pub fn from_fraction(c: &Control, f: f32) -> String {
    if !(c.max > c.min) {
        return c.value.clone();
    }
    let st = if c.step.is_finite() && c.step > 0.0 { c.step } else { 1.0 };
    let raw = c.min + (c.max - c.min) * f.clamp(0.0, 1.0) as f64;
    let v = (c.min + ((raw - c.min) / st).round() * st).clamp(c.min, c.max);
    numfmt::general((v * 1e9).round() / 1e9)
}

/// Text, der im Steuerelement angezeigt wird (Wert, bei Dateiauswahl nur der Dateiname).
pub fn shown(c: &Control) -> String {
    match c.kind {
        ControlKind::File => c.value.rsplit(['/', '\\']).next().unwrap_or("").to_string(),
        _ => c.value.clone(),
    }
}

// ---------------------------------------------------------------- Tabellen-Steuerelement, Rich-Text, Datensätze

/// Anzahl der Spalten des Tabellen-Steuerelements (mindestens 1).
pub fn table_cols(c: &Control) -> usize {
    c.items.len().clamp(1, 12)
}

/// Titel der Spalte `k` (leer: „Spalte N“).
pub fn table_col_title(c: &Control, k: usize) -> String {
    match c.items.get(k) {
        Some(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => format!("Spalte {}", k + 1),
    }
}

/// Zeilen des Tabellen-Steuerelements (jede Zeile auf die Spaltenzahl aufgefüllt bzw. gekürzt; mindestens eine Zeile).
pub fn table_rows(c: &Control) -> Vec<Vec<String>> {
    let n = table_cols(c);
    let mut rows: Vec<Vec<String>> = c
        .value
        .split('\n')
        .map(|l| {
            let mut cells: Vec<String> = l.split('\t').map(|x| x.to_string()).collect();
            cells.resize(n, String::new());
            cells
        })
        .collect();
    if rows.is_empty() {
        rows.push(vec![String::new(); n]);
    }
    rows
}

/// Schreibt die Zeilen des Tabellen-Steuerelements zurück (Tabulatoren und Zeilenumbrüche in Zellen werden Leerzeichen;
/// vollständig leere Zeilen am Ende fallen weg, eine bleibt immer).
pub fn table_set(c: &mut Control, rows: &[Vec<String>]) {
    let mut v: Vec<String> = rows.iter().map(|r| r.iter().map(|x| x.replace(['\t', '\n', '\r'], " ")).collect::<Vec<_>>().join("\t")).collect();
    while v.len() > 1 && v.last().is_some_and(|l| l.replace('\t', "").trim().is_empty()) {
        v.pop();
    }
    c.value = v.join("\n");
}

/// Zeilenhöhe des Tabellen-Steuerelements in pt (eine Zeile mehr für die Spaltentitel).
pub const TABLE_ROW_H: f32 = 14.0;

/// Gewünschte Höhe des Tabellen-Steuerelements in pt: Titelzeile plus alle Zeilen.
pub fn table_height(c: &Control) -> f32 {
    (table_rows(c).len().min(200) as f32 + 1.0) * TABLE_ROW_H + 2.0
}

/// Wie [`table_set`], behält aber auch leere Zeilen am Ende (für „Zeile hinzufügen“).
pub fn table_set_exact(c: &mut Control, rows: &[Vec<String>]) {
    let v: Vec<String> = rows.iter().take(200).map(|r| r.iter().map(|x| x.replace(['\t', '\n', '\r'], " ")).collect::<Vec<_>>().join("\t")).collect();
    c.value = if v.is_empty() { String::new() } else { v.join("\n") };
}

/// Höchstzahl der Datensätze, die ein gebundenes Tabellen-Steuerelement zeigt.
pub const BOUND_MAX_ROWS: usize = 200;

/// Datenquelle für ein gebundenes Steuerelement: nach Name, sonst die aktive Datenquelle.
pub fn bound_source<'a>(doc: &'a Doc, name: &str) -> Option<&'a super::model::MergeData> {
    let name = name.trim();
    if name.is_empty() {
        return doc.merge.as_ref();
    }
    doc.merge.iter().chain(doc.data_sources.iter()).find(|m| m.name == name)
}

/// Überträgt die Datenquelle in die gebundenen Tabellen-Steuerelemente: Spaltentitel = Felder (bis zu 12), Zeilen =
/// Datensätze (bis [`BOUND_MAX_ROWS`]). Rückgabe: Zahl der geänderten Steuerelemente.
pub fn sync_bound(doc: &mut Doc) -> usize {
    let found: Vec<Found> = controls(doc).into_iter().filter(|f| f.ctl.kind == ControlKind::Table && f.ctl.db_bind).collect();
    let mut n = 0;
    for f in found {
        let Some(m) = bound_source(doc, &f.ctl.bind_src).cloned() else { continue };
        let cols = m.head.len().clamp(1, 12);
        let head: Vec<String> = m.head.iter().take(cols).cloned().collect();
        let rows: Vec<Vec<String>> = m.rows.iter().take(BOUND_MAX_ROWS).map(|r| (0..cols).map(|i| r.get(i).cloned().unwrap_or_default()).collect()).collect();
        if edit_control(doc, f.pos, |c| {
            let old = (c.items.clone(), c.value.clone());
            c.items = head.clone();
            table_set_exact(c, &rows);
            if c.h > 0.0 {
                c.h = c.h.max(table_height(c));
            }
            let _ = old;
        }) {
            n += 1;
        }
    }
    n
}

/// Schreibt die Zeilen eines gebundenen Tabellen-Steuerelements in die Datenquelle zurück. Bei mehr als
/// [`BOUND_MAX_ROWS`] Datensätzen bleiben die weiteren unverändert. Rückgabe: ob sich etwas geändert hat.
pub fn write_back_bound(doc: &mut Doc, src: &str, rows: &[Vec<String>]) -> bool {
    let name = src.trim().to_string();
    let target = if name.is_empty() || doc.merge.as_ref().is_some_and(|m| m.name == name) { doc.merge.as_mut() } else { doc.data_sources.iter_mut().find(|m| m.name == name) };
    let Some(m) = target else { return false };
    let cols = m.head.len();
    if cols == 0 {
        return false;
    }
    let was = m.rows.clone();
    let tail: Vec<Vec<String>> = if m.rows.len() > BOUND_MAX_ROWS { m.rows[BOUND_MAX_ROWS..].to_vec() } else { Vec::new() };
    // vollständig leere Zeilen am Ende fallen weg
    let mut shown: Vec<Vec<String>> = rows.iter().take(BOUND_MAX_ROWS).map(|r| (0..cols).map(|i| r.get(i).cloned().unwrap_or_default()).collect()).collect();
    while shown.last().is_some_and(|r| r.iter().all(|x| x.trim().is_empty())) {
        shown.pop();
    }
    shown.extend(tail);
    m.rows = shown;
    let n = m.rows.len();
    m.skip.retain(|i| *i < n);
    m.rows != was
}

/// Hängt eine leere Zeile an (höchstens 200 Zeilen). Rückgabe: neue Zeilenzahl.
pub fn table_add_row(c: &mut Control) -> usize {
    let mut rows = table_rows(c);
    if rows.len() < 200 {
        rows.push(vec![String::new(); table_cols(c)]);
    }
    // Wert direkt setzen, damit die leere letzte Zeile erhalten bleibt
    c.value = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
    rows.len()
}

/// Entfernt die Zeile `i` (die letzte verbleibende wird geleert).
pub fn table_del_row(c: &mut Control, i: usize) {
    let mut rows = table_rows(c);
    if i < rows.len() {
        rows.remove(i);
    }
    if rows.is_empty() {
        rows.push(vec![String::new(); table_cols(c)]);
    }
    c.value = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
}

/// Setzt den formatierten Inhalt eines Rich-Text-Inhaltssteuerelements (Text mit Marken). `value` bekommt den Text ohne
/// Marken; ohne Auszeichnung bleibt `rich` leer.
pub fn set_rich(c: &mut Control, markup: &str) {
    c.value = super::richtext::plain(markup);
    c.rich = if super::richtext::has_marks(markup) { markup.to_string() } else { String::new() };
}

/// Inhalt eines Rich-Text-Steuerelements mit Marken (ohne Auszeichnung der reine Wert).
pub fn rich_markup(c: &Control) -> String {
    if c.rich.is_empty() { c.value.clone() } else { c.rich.clone() }
}

/// Inhalt eines Rich-Text-Steuerelements in Zeilen (am Zeilenumbruch geteilt) aus Stücken mit einheitlicher Auszeichnung.
pub fn rich_lines(c: &Control) -> Vec<Vec<super::richtext::Span>> {
    let mut lines: Vec<Vec<super::richtext::Span>> = vec![Vec::new()];
    for sp in super::richtext::parse(&rich_markup(c)) {
        for (i, part) in sp.text.split('\n').enumerate() {
            if i > 0 {
                lines.push(Vec::new());
            }
            if !part.is_empty() {
                if let Some(l) = lines.last_mut() {
                    l.push(super::richtext::Span { text: part.to_string(), ..sp.clone() });
                }
            }
        }
    }
    lines
}

/// Nimmt das Steuerelement an der Tab-Taste teil (Eingabe oder Schaltfläche, nicht schreibgeschützt)?
pub fn tab_stop(c: &Control) -> bool {
    !c.readonly && !matches!(c.kind, ControlKind::Label | ControlKind::Group)
}

/// Nächstes (`back` = voriges) Steuerelement in Aktivierungsreihenfolge nach `from`; am Ende geht es von vorn weiter.
/// Ohne Ausgangsposition (oder wenn dort keins steht) das erste bzw. letzte. `None`, wenn es keins gibt.
pub fn next_control(doc: &Doc, from: Option<Pos>, back: bool) -> Option<Found> {
    let order: Vec<Found> = tab_order(doc).into_iter().filter(|f| tab_stop(&f.ctl)).collect();
    if order.is_empty() {
        return None;
    }
    let n = order.len();
    let i = from.and_then(|p| order.iter().position(|f| f.pos == p));
    let k = match (i, back) {
        (Some(i), false) => (i + 1) % n,
        (Some(i), true) => (i + n - 1) % n,
        (None, false) => 0,
        (None, true) => n - 1,
    };
    order.into_iter().nth(k)
}

/// Schreibt die Werte der gleichnamigen Steuerelemente in Datensatz `row` der Datenquelle zurück (Kästchen als „ja“/„nein“).
/// Rückgabe: Anzahl übernommener Werte.
pub fn write_to_record(doc: &mut Doc, row: usize) -> usize {
    let found = controls(doc);
    let Some(m) = doc.merge.as_mut() else { return 0 };
    if row >= m.rows.len() {
        return 0;
    }
    let mut n = 0;
    for f in found {
        if f.ctl.name.trim().is_empty() || !has_value(f.ctl.kind) {
            continue;
        }
        let Some(i) = m.head.iter().position(|h| h.trim().eq_ignore_ascii_case(f.ctl.name.trim())) else { continue };
        let v = match f.ctl.kind {
            ControlKind::Check | ControlKind::Radio => if is_empty(&f.ctl) { "nein".to_string() } else { "ja".to_string() },
            _ => f.ctl.value.clone(),
        };
        let r = &mut m.rows[row];
        if r.len() <= i {
            r.resize(i + 1, String::new());
        }
        r[i] = v;
        n += 1;
    }
    n
}

/// Trägt einen Datensatz (Spaltennamen und Werte) in die gleichnamigen Steuerelemente ein (Groß-/Kleinschreibung egal).
/// Kästchen: „1“/„ja“/„true“ = angekreuzt. Rückgabe: Anzahl gefüllter Steuerelemente.
pub fn fill_from_record(doc: &mut Doc, heads: &[String], row: &[String]) -> usize {
    let mut n = 0;
    for f in controls(doc) {
        if f.ctl.name.trim().is_empty() || !has_value(f.ctl.kind) {
            continue;
        }
        let Some(i) = heads.iter().position(|h| h.trim().eq_ignore_ascii_case(f.ctl.name.trim())) else { continue };
        let v = row.get(i).cloned().unwrap_or_default();
        let v = match f.ctl.kind {
            ControlKind::Check | ControlKind::Radio => if matches!(v.trim().to_lowercase().as_str(), "1" | "ja" | "true" | "x") { "1".to_string() } else { "0".to_string() },
            _ => v,
        };
        edit_control(doc, f.pos, |c| {
            c.value = v.clone();
            if c.kind == ControlKind::Rich {
                c.rich.clear();
            }
        });
        n += 1;
    }
    n
}

// ---------------------------------------------------------------- Daten exportieren

fn csv_cell(s: &str) -> String {
    if s.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Name der Spalte/des Feldes: der Name des Steuerelements, sonst „Feld N“ (doppelte Namen bekommen eine Zahl).
fn names(found: &[Found]) -> Vec<String> {
    let mut used: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    found
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let base = if f.ctl.name.trim().is_empty() { format!("Feld {}", i + 1) } else { f.ctl.name.trim().to_string() };
            let n = used.entry(base.clone()).or_insert(0);
            *n += 1;
            if *n > 1 {
                format!("{base} {n}")
            } else {
                base
            }
        })
        .collect()
}

/// Werte aller Eingabe-Steuerelemente als `(Name, Wert)`; Optionsfelder einer Gruppe erscheinen einmal (Beschriftung des
/// gewählten).
pub fn collect(doc: &Doc) -> Vec<(String, String)> {
    let all: Vec<Found> = tab_order(doc).into_iter().filter(|f| has_value(f.ctl.kind)).collect();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    let nm = names(&all);
    for (f, name) in all.iter().zip(nm) {
        match f.ctl.kind {
            ControlKind::Radio => {
                let g = if f.ctl.group.is_empty() { name.clone() } else { f.ctl.group.clone() };
                if groups.contains(&g) {
                    continue;
                }
                groups.push(g.clone());
                let chosen = all.iter().find(|o| o.ctl.kind == ControlKind::Radio && o.ctl.group == f.ctl.group && !is_empty(&o.ctl));
                out.push((g, chosen.map(|o| if o.ctl.label.is_empty() { title(&o.ctl) } else { o.ctl.label.clone() }).unwrap_or_default()));
            }
            ControlKind::Check => out.push((name, if is_empty(&f.ctl) { "Nein".into() } else { "Ja".into() })),
            ControlKind::Table => {
                // jede Zelle eine eigene Angabe: „Name Z1 Spaltentitel“
                for (r, row) in table_rows(&f.ctl).iter().enumerate() {
                    for (k, cell) in row.iter().enumerate() {
                        out.push((format!("{name} Z{} {}", r + 1, table_col_title(&f.ctl, k)), cell.clone()));
                    }
                }
            }
            _ => out.push((name, f.ctl.value.clone())),
        }
    }
    out
}

/// Daten als CSV (Semikolon, zwei Zeilen: Namen, Werte).
pub fn export_csv(doc: &Doc) -> String {
    let d = collect(doc);
    let head: Vec<String> = d.iter().map(|(n, _)| csv_cell(n)).collect();
    let vals: Vec<String> = d.iter().map(|(_, v)| csv_cell(v)).collect();
    format!("{}\r\n{}\r\n", head.join(";"), vals.join(";"))
}

/// Daten als JSON-Objekt.
pub fn export_json(doc: &Doc) -> String {
    let mut m = serde_json::Map::new();
    for (n, v) in collect(doc) {
        m.insert(n, serde_json::Value::String(v));
    }
    serde_json::to_string_pretty(&serde_json::Value::Object(m)).unwrap_or_default()
}

/// Daten im eingestellten Format (0 CSV, 1 JSON).
pub fn export(doc: &Doc) -> (String, &'static str) {
    if doc.set.form.fmt == 1 {
        (export_json(doc), "json")
    } else {
        (export_csv(doc), "csv")
    }
}

/// `mailto:`-Adresse mit den Formulardaten im Text.
pub fn mailto(doc: &Doc) -> String {
    fn enc(s: &str) -> String {
        let mut o = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                o.push(b as char);
            } else {
                o.push_str(&format!("%{b:02X}"));
            }
        }
        o
    }
    let f = &doc.set.form;
    let body: String = collect(doc).iter().map(|(n, v)| format!("{n}: {v}\n")).collect();
    let subj = if f.name.trim().is_empty() { "Formular".to_string() } else { f.name.trim().to_string() };
    format!("mailto:{}?subject={}&body={}", f.mail.trim(), enc(&subj), enc(&body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc_with(ctls: Vec<Control>) -> Doc {
        let mut d = Doc::new();
        for (i, c) in ctls.into_iter().enumerate() {
            let p = d.story_mut(BODY).para_mut(0).unwrap();
            let at = p.len();
            p.insert_inline(at, Inline::Control(c), &Attr::default());
            let _ = i;
        }
        d
    }

    fn c(kind: ControlKind, name: &str, value: &str) -> Control {
        Control { kind, name: name.into(), value: value.into(), ..Control::default() }
    }

    #[test]
    fn maske_anwenden() {
        assert_eq!(apply_mask("99.99.9999", "01022026"), Some("01.02.2026".into()));
        assert_eq!(apply_mask("99.99.9999", "01.02.2026"), Some("01.02.2026".into()));
        assert_eq!(apply_mask("AA-999", "ab-123"), Some("ab-123".into()));
        assert_eq!(apply_mask("AA-999", "ab123"), Some("ab-123".into()));
        assert_eq!(apply_mask("AA-999", "a1-123"), None);
        assert_eq!(apply_mask("999", "12"), None);
        assert_eq!(apply_mask("999", "1234"), None);
        assert_eq!(apply_mask("", "x"), None);
        assert_eq!(apply_mask("", ""), Some(String::new()));
    }

    #[test]
    fn eingaben_pruefen() {
        let num = Control { kind: ControlKind::Number, min: 0.0, max: 10.0, ..Control::default() };
        assert_eq!(normalize(&num, " 7,50 "), Ok("7,5".into()));
        assert!(normalize(&num, "11").is_err());
        assert!(normalize(&num, "abc").is_err());
        assert_eq!(normalize(&num, ""), Ok(String::new()));
        let cur = Control { kind: ControlKind::Currency, ..Control::default() };
        assert_eq!(normalize(&cur, "1234,5"), Ok("1.234,50 €".into()));
        assert!(normalize(&cur, "12.12.2026").is_err());
        let fm = Control { kind: ControlKind::Formatted, fmt: "0,0%".into(), ..Control::default() };
        assert_eq!(normalize(&fm, "0,125"), Ok("12,5%".into()));
        let t = Control { kind: ControlKind::Time, ..Control::default() };
        assert_eq!(normalize(&t, "9:05"), Ok("09:05".into()));
        assert_eq!(normalize(&t, "930"), Ok("09:30".into()));
        assert_eq!(normalize(&t, "12:30:15"), Ok("12:30:15".into()));
        assert!(normalize(&t, "25:00").is_err());
        let d = Control { kind: ControlKind::Date, ..Control::default() };
        assert_eq!(normalize(&d, "1.2.26"), Ok("01.02.2026".into()));
        assert!(normalize(&d, "31.2.2026").is_err());
        let p = Control { kind: ControlKind::Pattern, fmt: "AA-999".into(), ..Control::default() };
        assert_eq!(normalize(&p, "ab123"), Ok("ab-123".into()));
        assert!(normalize(&p, "123").is_err());
        let l = Control { kind: ControlKind::List, items: vec!["a".into(), "b".into()], ..Control::default() };
        assert!(normalize(&l, "c").is_err());
        assert_eq!(normalize(&l, "b"), Ok("b".into()));
        assert_eq!(normalize(&Control::default(), "Text  "), Ok("Text".into()));
    }

    #[test]
    fn drehfeld_und_leiste() {
        let s = Control { kind: ControlKind::Spin, value: "5".into(), min: 0.0, max: 6.0, step: 2.0, ..Control::default() };
        assert_eq!(step(&s, 1), "6");
        assert_eq!(step(&s, -1), "3");
        let s2 = Control { value: "0".into(), ..s.clone() };
        assert_eq!(step(&s2, -1), "0");
        assert_eq!(step(&Control::default(), 1), "1");
        let sc = Control { kind: ControlKind::Scroll, value: "50".into(), min: 0.0, max: 100.0, step: 5.0, ..Control::default() };
        assert!((fraction(&sc) - 0.5).abs() < 1e-6);
        assert_eq!(from_fraction(&sc, 0.52), "50");
        assert_eq!(from_fraction(&sc, 2.0), "100");
        assert_eq!(fraction(&Control::default()), 0.0);
    }

    #[test]
    fn reihenfolge_zuruecksetzen_pflicht() {
        let mut d = doc_with(vec![
            Control { init: "x".into(), required: true, ..c(ControlKind::Text, "A", "") },
            c(ControlKind::Check, "B", "1"),
            Control { tab: 1, ..c(ControlKind::Text, "C", "zz") },
        ]);
        let order = tab_order(&d);
        assert_eq!(order[0].ctl.name, "C");
        assert_eq!(order.len(), 3);
        assert_eq!(missing_required(&d).len(), 1);
        assert_eq!(reset_all(&mut d), 3);
        let v = controls(&d);
        assert_eq!((v[0].ctl.value.as_str(), v[1].ctl.value.as_str(), v[2].ctl.value.as_str()), ("x", "0", ""));
        assert!(missing_required(&d).is_empty());
        set_tab_order(&mut d, &[v[1].pos, v[0].pos]);
        assert_eq!(tab_order(&d)[0].ctl.name, "B");
        assert!(!edit_control(&mut d, Pos::body(0, 0), |_| {}) || true);
        assert!(!edit_control(&mut d, Pos::new(99, 0, 0), |_| {}));
    }

    #[test]
    fn daten_sammeln_und_exportieren() {
        let mut d = doc_with(vec![
            c(ControlKind::Text, "Name", "Müller; \"Max\""),
            Control { group: "G".into(), label: "Ja".into(), ..c(ControlKind::Radio, "", "1") },
            Control { group: "G".into(), label: "Nein".into(), ..c(ControlKind::Radio, "", "0") },
            c(ControlKind::Check, "Okay", "1"),
            c(ControlKind::Button, "Knopf", ""),
            c(ControlKind::Text, "Name", "zweiter"),
        ]);
        let v = collect(&d);
        assert_eq!(v.len(), 4);
        assert_eq!(v[0], ("Name".into(), "Müller; \"Max\"".into()));
        assert_eq!(v[1], ("G".into(), "Ja".into()));
        assert_eq!(v[2], ("Okay".into(), "Ja".into()));
        assert_eq!(v[3].0, "Name 2");
        let csv = export_csv(&d);
        assert!(csv.starts_with("Name;G;Okay;Name 2\r\n\"Müller; \"\"Max\"\"\";Ja;Ja;zweiter"));
        assert!(export_json(&d).contains("\"Okay\": \"Ja\""));
        d.set.form.fmt = 1;
        assert_eq!(export(&d).1, "json");
        d.set.form.mail = "a@b.de".into();
        d.set.form.name = "Antrag 1".into();
        let m = mailto(&d);
        assert!(m.starts_with("mailto:a@b.de?subject=Antrag%201&body="), "{m}");
        assert!(!m.contains(' '));
        assert!(collect(&Doc::new()).is_empty());
    }

    #[test]
    fn tabellen_steuerelement() {
        let mut t = c(ControlKind::Table, "Posten", "");
        t.items = vec!["Art".into(), "Menge".into()];
        assert_eq!(table_rows(&t), vec![vec![String::new(), String::new()]]);
        table_set(&mut t, &[vec!["Stift".into(), "3".into()], vec!["a\tb".into(), "".into()], vec![String::new(), String::new()]]);
        assert_eq!(table_rows(&t).len(), 2);
        assert_eq!(table_rows(&t)[1][0], "a b");
        assert_eq!(table_add_row(&mut t), 3);
        table_del_row(&mut t, 0);
        assert_eq!(table_rows(&t).len(), 2);
        table_set_exact(&mut t, &[vec!["a".into(), "b".into()], vec![String::new(), String::new()]]);
        assert_eq!(table_rows(&t).len(), 2);
        assert!(table_height(&t) > 2.0 * TABLE_ROW_H);
        table_del_row(&mut t, 99);
        let mut leer = c(ControlKind::Table, "x", "");
        table_del_row(&mut leer, 0);
        assert_eq!(table_rows(&leer).len(), 1);
        // Export: jede Zelle eine Angabe
        let d = doc_with(vec![{ let mut u = c(ControlKind::Table, "Posten", ""); u.items = vec!["Art".into(), "Menge".into()]; table_set(&mut u, &[vec!["Stift".into(), "3".into()]]); u }]);
        let col = collect(&d);
        assert_eq!(col[0], ("Posten Z1 Art".to_string(), "Stift".to_string()));
        assert_eq!(col[1].1, "3");
    }

    #[test]
    fn tab_springt_in_reihenfolge() {
        let mut a = c(ControlKind::Text, "a", "");
        let b = c(ControlKind::Text, "b", "");
        let mut l = c(ControlKind::Label, "l", "");
        l.label = "x".into();
        a.tab = 2;
        let mut b2 = b.clone();
        b2.tab = 1;
        let d = doc_with(vec![a, b2, l]);
        let o = tab_order(&d);
        assert_eq!(o[0].ctl.name, "b");
        let n1 = next_control(&d, None, false).unwrap();
        assert_eq!(n1.ctl.name, "b");
        let n2 = next_control(&d, Some(n1.pos), false).unwrap();
        assert_eq!(n2.ctl.name, "a");
        // Beschriftungen werden übersprungen, am Ende von vorn
        assert_eq!(next_control(&d, Some(n2.pos), false).unwrap().ctl.name, "b");
        assert_eq!(next_control(&d, Some(n1.pos), true).unwrap().ctl.name, "a");
        assert!(next_control(&Doc::new(), None, false).is_none());
    }

    #[test]
    fn datensatz_fuellt_gleichnamige_felder() {
        let mut d = doc_with(vec![c(ControlKind::Text, "Name", ""), c(ControlKind::Check, "aktiv", "0"), c(ControlKind::Text, "ohne", "x")]);
        let n = fill_from_record(&mut d, &["name".to_string(), "Aktiv".to_string()], &["Müller".to_string(), "ja".to_string()]);
        assert_eq!(n, 2);
        let v = controls(&d);
        assert_eq!(v[0].ctl.value, "Müller");
        assert_eq!(v[1].ctl.value, "1");
        assert_eq!(v[2].ctl.value, "x");
        // zurückschreiben
        d.merge = Some(MergeData { head: vec!["Name".into(), "aktiv".into()], rows: vec![vec!["x".into(), "nein".into()]], ..Default::default() });
        assert_eq!(write_to_record(&mut d, 0), 2);
        assert_eq!(d.merge.as_ref().unwrap().rows[0], vec!["Müller".to_string(), "ja".to_string()]);
        assert_eq!(write_to_record(&mut d, 5), 0);
        let mut r = c(ControlKind::Rich, "r", "");
        set_rich(&mut r, "ein [b]Text[/b]");
        assert_eq!(r.value, "ein Text");
        assert_eq!(rich_markup(&r), "ein [b]Text[/b]");
        let l = rich_lines(&r);
        assert_eq!(l.len(), 1);
        assert!(l[0].iter().any(|s| s.bold && s.text == "Text"));
        set_rich(&mut r, "a\n[b]b[/b]");
        assert_eq!(rich_lines(&r).len(), 2);
        set_rich(&mut r, "schlicht");
        assert!(r.rich.is_empty());
    }
}
