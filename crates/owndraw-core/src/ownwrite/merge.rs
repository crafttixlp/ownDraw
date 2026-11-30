//! Seriendruck: Datenquelle (CSV), Felder einsetzen, Serienbriefe, Umschläge und Etiketten.

use super::fields::{cond_true, field_to_text, fields_in_order, set_field};
use super::layout::Cx;
use super::numbering::Numbers;
use super::model::*;
use super::props::*;
use super::style::SANS;
use std::collections::BTreeMap;

const CM: f32 = 28.3465;

impl MergeData {
    /// Liest CSV (Trenner `;`, `,` oder Tab – der häufigste in der ersten Zeile; Anführungszeichen erlaubt);
    /// die erste Zeile enthält die Spaltennamen.
    pub fn from_csv(s: &str) -> MergeData {
        let s = s.strip_prefix('\u{FEFF}').unwrap_or(s);
        let first = s.lines().next().unwrap_or("");
        let sep = [';', '\t', ','].into_iter().max_by_key(|c| first.matches(*c).count()).unwrap_or(';');
        let mut rows: Vec<Vec<String>> = Vec::new();
        let (mut row, mut cell, mut q) = (Vec::new(), String::new(), false);
        let mut it = s.chars().peekable();
        while let Some(c) = it.next() {
            match c {
                '"' if q && it.peek() == Some(&'"') => {
                    cell.push('"');
                    it.next();
                }
                '"' => q = !q,
                c if c == sep && !q => row.push(std::mem::take(&mut cell)),
                '\r' if !q => {}
                '\n' if !q => {
                    row.push(std::mem::take(&mut cell));
                    rows.push(std::mem::take(&mut row));
                }
                c => cell.push(c),
            }
        }
        if !cell.is_empty() || !row.is_empty() {
            row.push(cell);
            rows.push(row);
        }
        rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
        if rows.is_empty() {
            return MergeData::default();
        }
        let head = rows.remove(0).into_iter().map(|h| h.trim().to_string()).collect();
        MergeData { head, rows, ..MergeData::default() }
    }
    /// Behält nur die Datensätze im Bereich `range` (1-basiert, einschließlich) und nicht ausgeschlossene; `skip` wird danach
    /// geleert. Ohne Bereich zählen alle.
    pub fn select(&mut self, range: Option<(usize, usize)>) {
        let (a, b) = match range {
            Some((a, b)) => (a.max(1) - 1, b.min(self.rows.len())),
            None => (0, self.rows.len()),
        };
        let skip = std::mem::take(&mut self.skip);
        let rows = std::mem::take(&mut self.rows);
        self.rows = rows.into_iter().enumerate().filter(|(i, _)| *i >= a && *i < b && !skip.contains(i)).map(|(_, r)| r).collect();
    }

    /// Anzahl der Datensätze ohne die ausgeschlossenen.
    pub fn active_count(&self) -> usize {
        (0..self.rows.len()).filter(|i| !self.skip.contains(i)).count()
    }

    /// Wert in Datensatz `row` und Spalte `name` (Groß-/Kleinschreibung egal, Leerraum außen entfernt).
    pub fn value(&self, row: usize, name: &str) -> Option<&str> {
        let c = self.head.iter().position(|h| h.eq_ignore_ascii_case(name.trim()))?;
        self.rows.get(row)?.get(c).map(|s| s.trim())
    }
}

/// Namen der verwendeten Seriendruckfelder (in der Reihenfolge des ersten Auftretens, ohne Doppelte; Groß-/Kleinschreibung egal).
pub fn merge_fields(doc: &Doc) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for (_, f) in fields_in_order(doc) {
        if let Field::Merge { name } = f {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(&name)) {
                v.push(name);
            }
        }
    }
    v
}

/// Dokument für Datensatz `row`: Seriendruckfelder sind durch die Werte ersetzt (fehlende Werte leer).
pub fn merge_row(doc: &Doc, row: usize) -> Doc {
    merge_from(doc, row).0
}

/// Dokument ab Datensatz `row` (Index ab 0) und der erste danach noch nicht verwendete Datensatz.
/// Seriendruck-, Datensatznummer- und Datenbankname-Felder werden zu Text; „Nächster Datensatz“ (mit erfüllter
/// oder leerer Bedingung) schaltet für die folgenden Felder einen Datensatz weiter, „Beliebiger Datensatz“ springt
/// zu seiner Nummer. Bedingungen (bedingter/versteckter Text, versteckter Absatz, Bereiche) werden mit dem jeweils
/// aktuellen Datensatz ausgewertet und festgeschrieben.
pub fn merge_from(doc: &Doc, row: usize) -> (Doc, usize) {
    let mut out = doc.clone();
    let data = doc.merge.clone().unwrap_or_default();
    let nums = Numbers::new(doc);
    let n = data.rows.len();
    let mut cur = row;
    let cx_at = |r: usize| Cx { merge_row: Some(r), ..Cx::default() };
    let mut texts: Vec<(Pos, String)> = Vec::new();
    let mut sets: Vec<(Pos, Field)> = Vec::new();
    for (pos, f) in fields_in_order(doc) {
        match f {
            Field::Merge { name } => texts.push((pos, data.value(cur, &name).unwrap_or("").replace(['\n', '\r'], &LINE_BREAK.to_string()))),
            Field::RecordNumber => texts.push((pos, if cur < n { (cur + 1).to_string() } else { String::new() })),
            Field::DbName => texts.push((pos, if data.name.is_empty() { "Datenquelle".into() } else { data.name.clone() })),
            Field::NextRecord { cond } => {
                if cond.trim().is_empty() || cond_true(doc, &nums, &cx_at(cur), pos, &cond) {
                    cur = cur.saturating_add(1);
                }
                texts.push((pos, String::new()));
            }
            Field::AnyRecord { cond, num } => {
                if num >= 1 && (cond.trim().is_empty() || cond_true(doc, &nums, &cx_at(cur), pos, &cond)) {
                    cur = num as usize - 1;
                }
                texts.push((pos, String::new()));
            }
            Field::Cond { cond, then, other } => texts.push((pos, if cond_true(doc, &nums, &cx_at(cur), pos, &cond) { then } else { other })),
            Field::Hidden { text, hidden, cond } if !cond.trim().is_empty() => {
                let _ = hidden;
                let h = cond_true(doc, &nums, &cx_at(cur), pos, &cond);
                sets.push((pos, Field::Hidden { text, hidden: h, cond: String::new() }));
            }
            Field::HiddenPara { cond } if !cond.trim().is_empty() => {
                let h = cond_true(doc, &nums, &cx_at(cur), pos, &cond);
                sets.push((pos, Field::HiddenPara { cond: if h { "1" } else { "0" }.into() }));
            }
            _ => {}
        }
    }
    for (pos, f) in sets {
        set_field(&mut out, pos, f);
    }
    // von hinten, damit Zeichenabstände im selben Absatz gültig bleiben
    for (pos, v) in texts.into_iter().rev() {
        field_to_text(&mut out, pos, &v);
    }
    // Bereiche mit Bedingung festschreiben
    let first = |sec: u32| doc.body().blocks.iter().position(|b| b.sec() == sec).unwrap_or(0);
    let conds: Vec<(u32, bool)> = doc.sections.iter().filter(|(_, sd)| !sd.cond.trim().is_empty()).map(|(id, sd)| (*id, cond_true(doc, &nums, &cx_at(row), Pos::body(first(*id), 0), &sd.cond))).collect();
    for (id, h) in conds {
        if let Some(sd) = out.sections.get_mut(&id) {
            sd.hidden = sd.hidden || h;
            sd.cond.clear();
        }
    }
    out.merge = None;
    out.versions.clear();
    (out, cur.saturating_add(1))
}

/// Kopiert die Blöcke des Haupttexts von `copy` samt Zellen, Rahmen, Noten und Bereichen mit neuen Kennungen an das Ende von `base`.
fn append_copy(base: &mut Doc, copy: &Doc, first_style: &str) {
    let mut blocks = copy_body(base, copy);
    // Seitenumbruch mit Neubeginn der Seitennummer vor die Kopie
    match blocks.first_mut() {
        Some(Block::Para(p)) => {
            let p = std::sync::Arc::make_mut(p);
            p.p.break_before = Some(Break::Page);
            p.p.page_number = Some(1);
            if !first_style.is_empty() {
                p.p.page_style = Some(first_style.to_string());
            }
        }
        _ => {
            let mut p = Para::default();
            p.p.break_before = Some(Break::Page);
            p.p.page_number = Some(1);
            if !first_style.is_empty() {
                p.p.page_style = Some(first_style.to_string());
            }
            blocks.insert(0, Block::para(p));
        }
    }
    let body = base.story_mut(BODY);
    body.blocks.extend(blocks);
    body.fix();
}

/// Übernimmt Zellen, Rahmen, Noten und Bereiche des Haupttexts von `copy` mit neuen Kennungen nach `base` und liefert
/// die (umgeschriebenen) Blöcke des Haupttexts, ohne sie einzufügen.
pub fn copy_body(base: &mut Doc, copy: &Doc) -> Vec<Block> {
    let mut body_blocks = Vec::new();
    // erreichbare Stories, Rahmen und Noten der Kopie
    let (mut stories, mut frames, mut notes) = (Vec::<u32>::new(), Vec::<u32>::new(), Vec::<u32>::new());
    let mut todo = vec![BODY];
    while let Some(s) = todo.pop() {
        if stories.contains(&s) {
            continue;
        }
        stories.push(s);
        for blk in &copy.story(s).blocks {
            match blk {
                Block::Para(p) => {
                    for (_, i) in p.inlines() {
                        match i {
                            Inline::Frame(id) if !frames.contains(id) => {
                                frames.push(*id);
                                todo.extend(copy.frames.get(id).and_then(Frame::story));
                            }
                            Inline::Note(id) if !notes.contains(id) => {
                                notes.push(*id);
                                todo.extend(copy.notes.get(id).map(|n| n.story));
                            }
                            _ => {}
                        }
                    }
                }
                Block::Table(t) => todo.extend(t.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.story))),
            }
        }
    }
    let mut smap: BTreeMap<u32, u32> = BTreeMap::new();
    for s in &stories {
        smap.insert(*s, if *s == BODY { BODY } else { base.id() });
    }
    let fmap: BTreeMap<u32, u32> = frames.iter().map(|f| (*f, base.id())).collect();
    let nmap: BTreeMap<u32, u32> = notes.iter().map(|n| (*n, base.id())).collect();
    let mut secmap: BTreeMap<u32, u32> = BTreeMap::new();
    let story_of = |s: u32| smap.get(&s).copied().unwrap_or(s);
    // Rahmen und Noten
    for (old, new) in &fmap {
        if let Some(f) = copy.frames.get(old) {
            let mut f = f.clone();
            match &mut f.kind {
                FrameKind::Text { story, .. } => *story = story_of(*story),
                FrameKind::Shape { story, .. } if *story != 0 => *story = story_of(*story),
                _ => {}
            }
            base.frames.insert(*new, f);
        }
    }
    for (old, new) in &nmap {
        if let Some(n) = copy.notes.get(old) {
            base.notes.insert(*new, Note { story: story_of(n.story), ..n.clone() });
        }
    }
    // Stories mit umgeschriebenen Verweisen
    for s in &stories {
        let mut blocks = copy.story(*s).blocks.clone();
        for blk in &mut blocks {
            match blk {
                Block::Para(p) => {
                    let p = std::sync::Arc::make_mut(p);
                    if p.sec != 0 {
                        let sec = *secmap.entry(p.sec).or_insert_with(|| base.id());
                        if let Some(def) = copy.sections.get(&p.sec) {
                            base.sections.entry(sec).or_insert_with(|| def.clone());
                        }
                        p.sec = sec;
                    }
                    for r in &mut p.runs {
                        match &mut r.a.inl {
                            Some(Inline::Frame(id)) => {
                                let v = fmap.get(&*id).copied().unwrap_or(*id);
                                *id = v;
                            }
                            Some(Inline::Note(id)) => {
                                let v = nmap.get(&*id).copied().unwrap_or(*id);
                                *id = v;
                            }
                            _ => {}
                        }
                    }
                }
                Block::Table(t) => {
                    let t = std::sync::Arc::make_mut(t);
                    if t.sec != 0 {
                        t.sec = *secmap.entry(t.sec).or_insert_with(|| base.id());
                    }
                    for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                        c.story = story_of(c.story);
                    }
                }
            }
        }
        let target = story_of(*s);
        if *s == BODY {
            body_blocks = blocks;
        } else {
            base.stories.insert(target, Story { blocks });
        }
    }
    body_blocks
}

/// Alle Datensätze hintereinander, je mit Seitenumbruch und neu beginnender Seitennummer (Kennungen von Stories,
/// Rahmen und Noten je Kopie neu vergeben). Ohne Datensätze: ein Dokument mit leeren Feldern.
pub fn merge_all(doc: &Doc) -> Doc {
    // ausgeschlossene Empfänger fallen weg
    if doc.merge.as_ref().is_some_and(|m| !m.skip.is_empty()) {
        let mut d = doc.clone();
        if let Some(m) = d.merge.as_mut() {
            m.select(None);
        }
        return merge_all(&d);
    }
    let n = doc.merge.as_ref().map(|m| m.rows.len()).unwrap_or(0);
    if n == 0 {
        return merge_row(doc, usize::MAX);
    }
    let (mut out, mut i) = merge_from(doc, 0);
    let first = if doc.set.first_page_style.is_empty() { "Standard".to_string() } else { doc.set.first_page_style.clone() };
    let mut guard = 0;
    while i < n && guard < 100_000 {
        guard += 1;
        let (copy, next) = merge_from(doc, i);
        append_copy(&mut out, &copy, &first);
        i = next.max(i + 1);
    }
    out
}

// ---------------------------------------------------------------- Layout: Adressblock und Anrede im Brief

/// Absatzvorlage der Zeilen des Adressblocks.
pub const ADDR_STYLE: &str = "Empfänger";
/// Name des Seriendruckfelds der Briefanrede (siehe `mailout::add_salutation`).
pub const GREETING_FIELD: &str = "Briefanrede";

/// Block im Brief, den der Serienbrief-Assistent im Schritt „Layout“ verschiebt und ausrichtet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// Anschrift: aufeinanderfolgende Absätze der Vorlage „Empfänger“ mit Seriendruckfeldern.
    Address,
    /// Briefanrede: Absatz mit dem Feld „Briefanrede“.
    Greeting,
}

fn para_has_merge(p: &Para, name: Option<&str>) -> bool {
    p.runs.iter().any(|r| match &r.a.inl {
        Some(Inline::Field(Field::Merge { name: n })) => name.is_none_or(|w| n.eq_ignore_ascii_case(w)),
        _ => false,
    })
}

fn in_block(b: &Block, kind: BlockKind) -> bool {
    match (b.as_para(), kind) {
        (Some(p), BlockKind::Address) => p.style == ADDR_STYLE && para_has_merge(p, None),
        (Some(p), BlockKind::Greeting) => para_has_merge(p, Some(GREETING_FIELD)),
        _ => false,
    }
}

/// Lage des Blocks im Haupttext: (erster Blockindex, Anzahl Absätze).
pub fn find_block(doc: &Doc, kind: BlockKind) -> Option<(usize, usize)> {
    let blocks = &doc.stories.get(&BODY)?.blocks;
    let first = blocks.iter().position(|b| in_block(b, kind))?;
    let n = blocks[first..].iter().take_while(|b| in_block(b, kind)).count();
    Some((first, n))
}

fn block_paras(lines: &[Vec<String>], kind: BlockKind) -> Vec<Para> {
    match kind {
        BlockKind::Address => lines
            .iter()
            .filter(|l| !l.is_empty())
            .map(|l| {
                let mut p = Para::with_text(ADDR_STYLE, "");
                for (i, f) in l.iter().enumerate() {
                    if i > 0 {
                        let o = p.len();
                        p.insert(o, " ", &Attr::default());
                    }
                    let o = p.len();
                    p.insert_inline(o, Inline::Field(Field::Merge { name: f.clone() }), &Attr::default());
                }
                p
            })
            .collect(),
        BlockKind::Greeting => {
            let mut p = Para::with_text("Standard", "");
            p.p.space_after = Some(12.0);
            p.insert_inline(0, Inline::Field(Field::Merge { name: GREETING_FIELD.into() }), &Attr::default());
            vec![p]
        }
    }
}

/// Setzt den Block neu ein (ein vorhandener fällt weg) vor Block `at` des Haupttexts (Zählung vor dem Entfernen,
/// darüber hinaus = am Ende). `lines` sind die Feldnamen je Zeile (Adressblock) und werden bei der Anrede nicht gebraucht.
/// Liefert den Index des ersten eingefügten Absatzes.
pub fn insert_block(doc: &mut Doc, kind: BlockKind, lines: &[Vec<String>], at: usize) -> usize {
    let at = remove_block(doc, kind, at);
    let paras = block_paras(lines, kind);
    let Some(st) = doc.stories.get_mut(&BODY) else { return 0 };
    let at = at.min(st.blocks.len());
    for (i, p) in paras.into_iter().enumerate() {
        st.blocks.insert(at + i, Block::para(p));
    }
    st.fix();
    at
}

/// Entfernt den Block (falls vorhanden) und liefert `at` für den kleineren Haupttext.
fn remove_block(doc: &mut Doc, kind: BlockKind, at: usize) -> usize {
    let Some((first, n)) = find_block(doc, kind) else { return at };
    let Some(st) = doc.stories.get_mut(&BODY) else { return at };
    st.blocks.drain(first..(first + n).min(st.blocks.len()));
    if st.blocks.is_empty() {
        st.blocks.push(Block::para(Para::default()));
    }
    if at > first { at.saturating_sub(n) } else { at }
}

/// Verschiebt den vorhandenen Block vor Block `at` (Zählung vor dem Verschieben). Rückgabe: neuer erster Blockindex.
pub fn move_block(doc: &mut Doc, kind: BlockKind, at: usize) -> Option<usize> {
    let (first, n) = find_block(doc, kind)?;
    let st = doc.stories.get_mut(&BODY)?;
    let moved: Vec<Block> = st.blocks.drain(first..(first + n).min(st.blocks.len())).collect();
    let at = if at > first { at.saturating_sub(n) } else { at }.min(st.blocks.len());
    for (i, b) in moved.into_iter().enumerate() {
        st.blocks.insert(at + i, b);
    }
    st.fix();
    Some(at)
}

/// Richtet den Block aus (Anrede/Adresse links, mittig, rechts). Rückgabe: Anzahl geänderter Absätze.
pub fn align_block(doc: &mut Doc, kind: BlockKind, align: Align) -> usize {
    let Some((first, n)) = find_block(doc, kind) else { return 0 };
    let Some(st) = doc.stories.get_mut(&BODY) else { return 0 };
    let mut k = 0;
    for b in first..first + n {
        if let Some(p) = st.para_mut(b) {
            p.p.align = Some(align);
            k += 1;
        }
    }
    k
}

// ---------------------------------------------------------------- Umschlag und Etiketten

fn set_para_style(d: &mut Doc, name: &str, f: &dyn Fn(&mut super::style::ParaStyle)) {
    if let Some(s) = d.styles.para.iter_mut().find(|s| s.name == name) {
        f(s);
    }
}

/// Briefumschlag DIN lang (Seitenvorlage „Umschlag“): Absender klein oben links, Empfänger mittig rechts
/// (Absatzvorlagen „Absender“ und „Empfänger“).
pub fn envelope(sender: &str, recipient: &str) -> Doc {
    let mut d = Doc::new();
    d.set.first_page_style = "Umschlag".into();
    if let Some(ps) = d.styles.page_style_mut("Umschlag") {
        ps.p.ml = 1.0 * CM;
        ps.p.mr = 1.0 * CM;
        ps.p.mt = 1.0 * CM;
        ps.p.mb = 1.0 * CM;
    }
    set_para_style(&mut d, "Absender", &|s| {
        s.c.font = Some(SANS.into());
        s.c.size = Some(9.0);
        s.p.space_after = Some(0.0);
    });
    set_para_style(&mut d, "Empfänger", &|s| {
        s.c.font = Some(SANS.into());
        s.c.size = Some(13.0);
        s.p.indent_left = Some(10.5 * CM);
        s.p.space_after = Some(0.0);
    });
    let mut paras: Vec<Para> = Vec::new();
    for l in sender.lines().filter(|l| !l.trim().is_empty()) {
        paras.push(Para::with_text("Absender", l));
    }
    for (i, l) in recipient.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let mut p = Para::with_text("Empfänger", l);
        if i == 0 {
            p.p.space_before = Some(if paras.is_empty() { 3.0 * CM } else { 2.2 * CM });
        }
        paras.push(p);
    }
    if paras.is_empty() {
        paras.push(Para::new("Absender"));
    }
    d.stories.insert(BODY, Story::from_paras(paras));
    d
}

/// Angaben für einen Briefumschlag (Format, Lage der Anschriften, Einzug in den Drucker).
#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopeSpec {
    pub sender: String,
    pub recipient: String,
    /// Größe des Umschlags (Breite, Höhe) in pt.
    pub size: (f32, f32),
    /// Lage der Anschriften vom linken und oberen Rand (pt).
    pub snd_pos: (f32, f32),
    pub rec_pos: (f32, f32),
    /// Reiter „Drucker“: Drehung beim Einzug (0, 90, 180, 270), Versatz nach rechts/unten (pt) und Papierschacht.
    pub feed_rot: u16,
    pub feed_dx: f32,
    pub feed_dy: f32,
    pub tray: String,
}

impl Default for EnvelopeSpec {
    fn default() -> Self {
        let mm = 72.0 / 25.4;
        let size = (220.0 * mm, 110.0 * mm);
        EnvelopeSpec { sender: String::new(), recipient: String::new(), size, snd_pos: (CM, CM), rec_pos: (size.0 * 0.48, size.1 * 0.5), feed_rot: 0, feed_dx: 0.0, feed_dy: 0.0, tray: String::new() }
    }
}

/// Das Umschlag-Dokument (eine Seite mit Seitenvorlage „Umschlag“) nach den Angaben.
pub fn envelope_doc(s: &EnvelopeSpec) -> Doc {
    let mut d = envelope(&s.sender, &s.recipient);
    if let Some(ps) = d.styles.page_style_mut("Umschlag") {
        ps.p.w = s.size.0.clamp(72.0, 5000.0);
        ps.p.h = s.size.1.clamp(72.0, 5000.0);
        ps.p.ml = s.snd_pos.0;
        ps.p.mt = s.snd_pos.1;
        ps.p.mr = CM;
        ps.p.mb = CM;
        ps.p.feed_rot = match s.feed_rot % 360 {
            90 => 90,
            180 => 180,
            270 => 270,
            _ => 0,
        };
        ps.p.feed_dx = if s.feed_dx.is_finite() { s.feed_dx } else { 0.0 };
        ps.p.feed_dy = if s.feed_dy.is_finite() { s.feed_dy } else { 0.0 };
        ps.p.tray = s.tray.clone();
    }
    set_para_style(&mut d, "Empfänger", &|st| st.p.indent_left = Some((s.rec_pos.0 - s.snd_pos.0).max(0.0)));
    let n_snd = s.sender.lines().filter(|l| !l.trim().is_empty()).count();
    let sb = (s.rec_pos.1 - s.snd_pos.1 - n_snd as f32 * 11.0).max(0.0);
    for b in &mut d.story_mut(BODY).blocks {
        if let Block::Para(p) = b {
            if p.style == "Empfänger" {
                std::sync::Arc::make_mut(p).p.space_before = Some(sb);
                break;
            }
        }
    }
    d
}

/// Vorlagen der eingefügten Umschlagseite (eigene Namen, damit „Empfänger“ des Briefs unberührt bleibt).
const ENV_SND: &str = "Umschlag Absender";
const ENV_REC: &str = "Umschlag Empfänger";

/// Setzt den Briefumschlag als erste Seite in das Dokument, mit eigener Seitenvorlage „Umschlag“ (Größe, Ränder, Einzug in
/// den Drucker). Der bisherige Anfang beginnt danach auf einer neuen Seite mit der bisherigen ersten Seitenvorlage. Ein schon
/// eingefügter Umschlag wird ersetzt. Rückgabe: Anzahl der Umschlagabsätze.
pub fn insert_envelope(doc: &mut Doc, s: &EnvelopeSpec) -> usize {
    let env = envelope_doc(s);
    // Seitenvorlage
    if let Some(ps) = env.styles.page_style("Umschlag").cloned() {
        let ps = crate::ownwrite::style::PageStyle { next: "Standard".into(), ..ps };
        match doc.styles.page_style_mut("Umschlag") {
            Some(x) => *x = ps,
            None => doc.styles.page.push(ps),
        }
    }
    // Absatzvorlagen unter eigenen Namen
    for (from, to) in [("Absender", ENV_SND), ("Empfänger", ENV_REC)] {
        if let Some(src) = env.styles.para_style(from).cloned() {
            let ns = super::style::ParaStyle { name: to.into(), parent: "Standard".into(), user: true, ..src };
            match doc.styles.para.iter_mut().find(|x| x.name == to) {
                Some(x) => *x = ns,
                None => doc.styles.para.push(ns),
            }
        }
    }
    let first_before = doc.set.first_page_style.clone();
    let body = doc.story_mut(BODY);
    // vorhandenen Umschlag entfernen
    let old: usize = body.blocks.iter().take_while(|b| b.as_para().is_some_and(|p| p.style == ENV_SND || p.style == ENV_REC)).count();
    let replaced = old > 0 || first_before == "Umschlag";
    body.blocks.drain(0..old);
    if body.blocks.is_empty() {
        body.blocks.push(Block::para(Para::default()));
    }
    let restore = if first_before.is_empty() || first_before == "Umschlag" { "Standard".to_string() } else { first_before };
    if !replaced || old == 0 {
        // bisheriger Anfang: neue Seite mit der bisherigen ersten Seitenvorlage
        match body.blocks.first_mut() {
            Some(Block::Para(p)) => {
                let p = std::sync::Arc::make_mut(p);
                p.p.break_before = Some(Break::Page);
                if p.p.page_style.as_deref().is_none_or(str::is_empty) {
                    p.p.page_style = Some(restore.clone());
                }
            }
            Some(Block::Table(t)) => {
                let t = std::sync::Arc::make_mut(t);
                t.p.break_before = Break::Page;
                if t.p.page_style.is_empty() {
                    t.p.page_style = restore.clone();
                }
            }
            None => {}
        }
    }
    // Umschlagabsätze
    let mut paras: Vec<Para> = env
        .story(BODY)
        .blocks
        .iter()
        .filter_map(Block::as_para)
        .cloned()
        .map(|mut p| {
            p.style = if p.style == "Empfänger" { ENV_REC.into() } else { ENV_SND.into() };
            p
        })
        .collect();
    if paras.is_empty() {
        paras.push(Para::new(ENV_SND));
    }
    let n = paras.len();
    doc.set.first_page_style = "Umschlag".into();
    let body = doc.story_mut(BODY);
    body.blocks.splice(0..0, paras.into_iter().map(Block::para));
    body.fix();
    n
}

/// Etikettenbogen A4: Tabelle ohne Linien mit `cols` × `rows` Zellen, in jeder derselbe Text; feste Zeilenhöhe.
pub fn labels(text: &str, cols: usize, rows: usize) -> Doc {
    let (cols, rows) = (cols.clamp(1, 10), rows.clamp(1, 30));
    let mut d = Doc::new();
    let (ml, mr, mt, mb) = (14.2, 14.2, 28.3, 28.3);
    if let Some(ps) = d.styles.page_style_mut("Standard") {
        ps.p.ml = ml;
        ps.p.mr = mr;
        ps.p.mt = mt;
        ps.p.mb = mb;
    }
    let page = d.styles.page_or_default("Standard").p;
    let w = page.content_w() / cols as f32;
    // eine Zeile Reserve für den Absatz hinter der Tabelle
    let h = ((page.h - mt - mb - 20.0) / rows as f32).floor();
    let none = Border::NONE;
    let lines: Vec<&str> = if text.trim().is_empty() { vec![""] } else { text.lines().collect() };
    let mut trows = Vec::new();
    for _ in 0..rows {
        let mut cells = Vec::new();
        for _ in 0..cols {
            let paras: Vec<Para> = lines
                .iter()
                .map(|l| {
                    let mut p = Para::with_text("Tabelleninhalt", l);
                    p.p.align = Some(Align::Center);
                    p
                })
                .collect();
            let story = d.id();
            d.stories.insert(story, Story::from_paras(paras));
            cells.push(Cell { story, p: CellProps { l: none, r: none, t: none, b: none, valign: VAlign::Center, ..CellProps::default() }, ..Cell::default() });
        }
        trows.push(Row { h: RowHeight::Fixed(h), cells, no_split: true, bg: 0 });
    }
    let table = Table { p: TableProps { name: "Etiketten".into(), row_split: false, ..TableProps::default() }, cols: vec![w; cols], rows: trows, ..Table::default() };
    let mut body = Story { blocks: vec![Block::table(table)] };
    body.fix();
    d.stories.insert(BODY, body);
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_field(style: &str, before: &str, name: &str, after: &str) -> Para {
        let mut p = Para::with_text(style, before);
        let o = p.len();
        p.insert_inline(o, Inline::Field(Field::Merge { name: name.into() }), &Attr::default());
        let o = p.len();
        p.insert(o, after, &Attr::default());
        p
    }

    #[test]
    fn ausgeschlossene_empfaenger_und_bereich() {
        let mut m = MergeData::from_csv("Name\nA\nB\nC\nD\n");
        m.skip = vec![1];
        assert_eq!(m.active_count(), 3);
        let mut a = m.clone();
        a.select(None);
        assert_eq!(a.rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["A", "C", "D"]);
        assert!(a.skip.is_empty());
        let mut b = m.clone();
        b.select(Some((2, 3)));
        assert_eq!(b.rows.iter().map(|r| r[0].as_str()).collect::<Vec<_>>(), ["C"]);
        // außerhalb und alles ausgeschlossen: kein Absturz
        let mut c = m.clone();
        c.select(Some((9, 20)));
        assert!(c.rows.is_empty());
        let mut d = Doc::new();
        let mut p = Para::with_text("Standard", "");
        let o = p.len();
        p.insert_inline(o, Inline::Field(Field::Merge { name: "Name".into() }), &Attr::default());
        d.stories.insert(BODY, Story::from_paras(vec![p]));
        let mut all = m.clone();
        all.skip = vec![0, 1, 2, 3];
        d.merge = Some(m);
        let text = |d: &Doc| crate::ownwrite::edit::text_of(d, Pos::new(BODY, 0, 0), d.end(BODY));
        let t = text(&merge_all(&d));
        assert!(!t.contains('B') && t.contains('A') && t.contains('C') && t.contains('D'));
        d.merge = Some(all);
        let _ = merge_all(&d);
    }

    #[test]
    fn adressblock_und_anrede_einsetzen_verschieben_ausrichten() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Kopf"), Para::with_text("Standard", "Text eins"), Para::with_text("Standard", "Text zwei")]));
        assert!(find_block(&d, BlockKind::Address).is_none());
        let lines = vec![vec!["Vorname".to_string(), "Nachname".to_string()], vec!["Straße".to_string()], vec![], vec!["PLZ".to_string(), "Ort".to_string()]];
        assert_eq!(insert_block(&mut d, BlockKind::Address, &lines, 1), 1);
        assert_eq!(find_block(&d, BlockKind::Address), Some((1, 3)));
        assert_eq!(insert_block(&mut d, BlockKind::Greeting, &[], 4), 4);
        assert_eq!(find_block(&d, BlockKind::Greeting), Some((4, 1)));
        // Adressblock ans Ende verschieben: Anrede rückt nach vorn
        assert_eq!(move_block(&mut d, BlockKind::Address, 99), Some(4));
        assert_eq!(find_block(&d, BlockKind::Greeting), Some((1, 1)));
        assert_eq!(align_block(&mut d, BlockKind::Address, Align::Right), 3);
        let p = d.stories[&BODY].para(4).unwrap();
        assert_eq!(p.p.align, Some(Align::Right));
        // Neu einsetzen ersetzt den alten Block
        insert_block(&mut d, BlockKind::Address, &lines, 0);
        assert_eq!(find_block(&d, BlockKind::Address), Some((0, 3)));
        // Ohne Block: nichts passiert, kein Absturz
        assert!(move_block(&mut Doc::new(), BlockKind::Greeting, 3).is_none());
        assert_eq!(align_block(&mut Doc::new(), BlockKind::Greeting, Align::Left), 0);
    }

    #[test]
    fn umschlag_als_erste_seite_einfuegen() {
        let mut d = Doc::new();
        d.stories.insert(BODY, Story::from_paras(vec![Para::with_text("Standard", "Brief"), Para::with_text("Standard", "Zweiter Absatz")]));
        let spec = EnvelopeSpec { sender: "Ich\nHier".into(), recipient: "Du\nDort 1\n12345 Ort".into(), feed_rot: 90, feed_dx: 5.0, tray: "Umschlagzufuhr".into(), ..EnvelopeSpec::default() };
        let n = insert_envelope(&mut d, &spec);
        assert_eq!(n, 5);
        assert_eq!(d.set.first_page_style, "Umschlag");
        let st = d.styles.page_style("Umschlag").unwrap();
        assert_eq!((st.p.feed_rot, st.p.feed_dx, st.p.tray.as_str()), (90, 5.0, "Umschlagzufuhr"));
        let b = &d.stories[&BODY].blocks;
        assert_eq!(b[0].as_para().unwrap().style, "Umschlag Absender");
        assert_eq!(b[2].as_para().unwrap().style, "Umschlag Empfänger");
        let brief = b[5].as_para().unwrap();
        assert_eq!(brief.text(), "Brief");
        assert_eq!(brief.p.break_before, Some(Break::Page));
        assert_eq!(brief.p.page_style.as_deref(), Some("Standard"));
        // Brief-Vorlage „Empfänger“ bleibt unberührt
        assert_ne!(d.styles.para_style("Empfänger").unwrap().p.indent_left, d.styles.para_style("Umschlag Empfänger").unwrap().p.indent_left);
        // nochmals einfügen ersetzt statt zu verdoppeln
        let spec2 = EnvelopeSpec { sender: String::new(), recipient: "Neu".into(), ..spec };
        assert_eq!(insert_envelope(&mut d, &spec2), 1);
        let b = &d.stories[&BODY].blocks;
        assert_eq!(b[0].as_para().unwrap().style, "Umschlag Empfänger");
        assert_eq!(b[1].as_para().unwrap().text(), "Brief");
        assert_eq!(b.len(), 3);
    }

    #[test]
    fn datenbankfelder_naechster_und_beliebiger_datensatz() {
        let mut d = Doc::new();
        let mut p = Para::with_text("Standard", "");
        let put = |p: &mut Para, f: Field| {
            let o = p.len();
            p.insert_inline(o, Inline::Field(f), &Attr::default());
        };
        put(&mut p, Field::RecordNumber);
        p.insert(p.len(), ":", &Attr::default());
        put(&mut p, Field::Merge { name: "Name".into() });
        put(&mut p, Field::NextRecord { cond: String::new() });
        p.insert(p.len(), "|", &Attr::default());
        put(&mut p, Field::Merge { name: "Name".into() });
        put(&mut p, Field::Cond { cond: "Ort == \"Kiel\"".into(), then: " (Norden)".into(), other: String::new() });
        p.insert(p.len(), " ", &Attr::default());
        put(&mut p, Field::DbName);
        d.stories.insert(BODY, Story::from_paras(vec![p]));
        let mut m = MergeData::from_csv("Name;Ort\nAnna;Köln\nBob;Bonn\nCleo;Kiel\nDora;Kiel\n");
        m.name = "Adressen".into();
        d.merge = Some(m);
        let (one, next) = merge_from(&d, 0);
        assert_eq!(one.body().plain(), "1:Anna|Bob Adressen");
        assert_eq!(next, 2);
        let all = merge_all(&d);
        let txt = all.body().plain();
        assert!(txt.contains("1:Anna|Bob") && txt.contains("3:Cleo|Dora (Norden)"), "{txt}");
        assert_eq!(txt.matches('|').count(), 2);
        // Beliebiger Datensatz mit Bedingung
        let mut d2 = d.clone();
        let p = d2.para_mut(Pos::body(0, 0)).unwrap();
        p.insert_inline(0, Inline::Field(Field::AnyRecord { cond: "1 == 1".into(), num: 4 }), &Attr::default());
        let (o, _) = merge_from(&d2, 0);
        assert!(o.body().plain().starts_with("4:Dora"), "{}", o.body().plain());
        // Nächster Datensatz mit nicht erfüllter Bedingung bleibt
        let mut d3 = d.clone();
        for (pos, f) in fields_in_order(&d) {
            if matches!(f, Field::NextRecord { .. }) {
                set_field(&mut d3, pos, Field::NextRecord { cond: "Name == \"Niemand\"".into() });
            }
        }
        let (o, next) = merge_from(&d3, 0);
        assert_eq!(o.body().plain(), "1:Anna|Anna Adressen");
        assert_eq!(next, 1);
        // über das Ende hinaus: leer, kein Absturz
        let (o, _) = merge_from(&d, 99);
        assert_eq!(o.body().plain(), ":| Adressen");
    }

    #[test]
    fn seriendruck_bedingte_felder_und_bereiche() {
        let mut d = Doc::new();
        let mut p = Para::with_text("Standard", "x");
        p.insert_inline(1, Inline::Field(Field::Hidden { text: "Kunde".into(), hidden: false, cond: "Ort == \"Bonn\"".into() }), &Attr::default());
        let mut q = Para::with_text("Standard", "weg");
        q.insert_inline(0, Inline::Field(Field::HiddenPara { cond: "Name == \"Anna\"".into() }), &Attr::default());
        d.stories.insert(BODY, Story::from_paras(vec![p, q]));
        d.merge = Some(MergeData::from_csv("Name;Ort\nAnna;Köln\nBob;Bonn\n"));
        let sid = notes_insert_sec(&mut d);
        let a = merge_row(&d, 0);
        assert!(matches!(a.para(Pos::body(0, 1)).and_then(|p| p.inline_at(1)), Some(Inline::Field(Field::Hidden { hidden: false, .. }))));
        assert!(matches!(a.para(Pos::body(1, 0)).and_then(|p| p.inline_at(0)), Some(Inline::Field(Field::HiddenPara { cond })) if cond == "1"));
        assert!(!a.sections[&sid].hidden);
        let b = merge_row(&d, 1);
        assert!(matches!(b.para(Pos::body(0, 1)).and_then(|p| p.inline_at(1)), Some(Inline::Field(Field::Hidden { hidden: true, .. }))));
        assert!(b.sections[&sid].hidden && b.sections[&sid].cond.is_empty());
    }

    fn notes_insert_sec(d: &mut Doc) -> u32 {
        let id = d.id();
        d.sections.insert(id, Section { name: "B".into(), cond: "Ort == \"Bonn\"".into(), ..Default::default() });
        d.story_mut(BODY).para_mut(1).unwrap().sec = id;
        id
    }

    fn letter() -> Doc {
        let mut d = Doc::new();
        let cell = d.new_story("Tabelleninhalt");
        d.story_mut(cell).para_mut(0).unwrap().insert_inline(0, Inline::Field(Field::Merge { name: "Ort".into() }), &Attr::default());
        let t = Table { cols: vec![100.0], rows: vec![Row { cells: vec![Cell { story: cell, ..Default::default() }], ..Default::default() }], ..Default::default() };
        let note_story = d.new_story("Fußnote");
        d.story_mut(note_story).para_mut(0).unwrap().insert(0, "Fuß", &Attr::default());
        let nid = d.id();
        d.notes.insert(nid, Note { story: note_story, ..Default::default() });
        let mut p0 = with_field("Standard", "Liebe ", "Name", "!");
        p0.insert_inline(0, Inline::Note(nid), &Attr::default());
        d.stories.insert(BODY, Story::from_paras(vec![p0, with_field("Standard", "Wohnort ", "ort", " und ").clone(), Para::with_text("Standard", "Ende")]));
        d.story_mut(BODY).blocks.insert(2, Block::table(t));
        d.story_mut(BODY).fix();
        d.merge = Some(MergeData::from_csv("Name;Ort\nAnna;Köln\nBob;Bonn\nCleo;Kiel\n"));
        d
    }

    /// Alle Stories und Verweise sind in sich stimmig.
    fn check(d: &Doc) {
        for (id, st) in &d.stories {
            assert!(!st.blocks.is_empty() && st.blocks.last().unwrap().as_para().is_some(), "Story {id}");
            for blk in &st.blocks {
                match blk {
                    Block::Para(p) => {
                        for r in &p.runs {
                            match &r.a.inl {
                                Some(Inline::Note(n)) => assert!(d.notes.contains_key(n)),
                                Some(Inline::Frame(f)) => assert!(d.frames.contains_key(f)),
                                _ => {}
                            }
                        }
                    }
                    Block::Table(t) => {
                        for c in t.rows.iter().flat_map(|r| &r.cells) {
                            assert!(d.stories.contains_key(&c.story));
                        }
                    }
                }
            }
        }
        for n in d.notes.values() {
            assert!(d.stories.contains_key(&n.story));
        }
    }

    #[test]
    fn csv_einlesen() {
        let m = MergeData::from_csv("Name;Ort\n\"Müller; Anna\";Berlin\nBob;Köln\n");
        assert_eq!(m.head, ["Name", "Ort"]);
        assert_eq!(m.rows.len(), 2);
        assert_eq!(m.value(0, "name"), Some("Müller; Anna"));
        assert_eq!(m.value(1, " ORT "), Some("Köln"));
        assert_eq!(m.value(2, "Ort"), None);
        assert_eq!(m.value(0, "x"), None);
        let m = MergeData::from_csv("a,b,c\r\n1,\"zwei \"\"x\"\"\",3\r\n\r\n4,5,6");
        assert_eq!(m.head, ["a", "b", "c"]);
        assert_eq!(m.rows, vec![vec!["1", "zwei \"x\"", "3"], vec!["4", "5", "6"]]);
        let m = MergeData::from_csv("Vorname\tNachname\nAnna\tKern\n");
        assert_eq!(m.value(0, "Nachname"), Some("Kern"));
        let m = MergeData::from_csv("\u{FEFF}Name;Ort\nA;B");
        assert_eq!(m.head[0], "Name");
        let m = MergeData::from_csv("K\n\"zwei\nZeilen\"\n");
        assert_eq!(m.rows[0][0], "zwei\nZeilen");
        assert_eq!(MergeData::from_csv(""), MergeData::default());
        assert_eq!(MergeData::from_csv("\n\n").rows.len(), 0);
    }

    #[test]
    fn feldnamen_und_serienbrief() {
        let d = letter();
        assert_eq!(merge_fields(&d), ["Name", "ort"]);
        let r = merge_row(&d, 1);
        assert_eq!(r.body().blocks[0].as_para().unwrap().text().replace(OBJ, ""), "Liebe Bob!");
        assert_eq!(r.body().blocks[1].as_para().unwrap().text(), "Wohnort Bonn und ");
        let cell = r.body().table(2).unwrap().rows[0].cells[0].story;
        assert_eq!(r.story(cell).plain(), "Bonn");
        assert!(r.merge.is_none() && merge_fields(&r).is_empty());
        // unbekannte Datensätze: leere Felder
        let r = merge_row(&d, 99);
        assert_eq!(r.body().blocks[1].as_para().unwrap().text(), "Wohnort  und ");
        // Original unverändert
        assert_eq!(merge_fields(&d).len(), 2);
        check(&r);
    }

    #[test]
    fn serienbrief_alle_datensaetze() {
        let d = letter();
        let all = merge_all(&d);
        check(&all);
        // drei Briefe: je Absatz, Absatz, Tabelle, Absatz → 3 × 4 Blöcke
        assert_eq!(all.body().len(), 12);
        let paras: Vec<&Para> = all.body().blocks.iter().filter_map(|b| b.as_para()).collect();
        assert!(paras[0].text().replace(OBJ, "").starts_with("Liebe Anna"));
        assert!(paras[3].text().replace(OBJ, "").starts_with("Liebe Bob"));
        assert!(paras[6].text().replace(OBJ, "").starts_with("Liebe Cleo"));
        // Seitenumbruch und Neubeginn ab dem zweiten Brief
        assert_eq!(paras[0].p.break_before, None);
        assert_eq!((paras[3].p.break_before, paras[3].p.page_number), (Some(Break::Page), Some(1)));
        assert_eq!(paras[6].p.page_number, Some(1));
        // jede Kopie hat eigene Zellen- und Notenstories
        let tables: Vec<&Table> = all.body().blocks.iter().filter_map(|b| b.as_table()).collect();
        assert_eq!(tables.len(), 3);
        let cells: Vec<u32> = tables.iter().map(|t| t.rows[0].cells[0].story).collect();
        assert!(cells[0] != cells[1] && cells[1] != cells[2] && cells[0] != cells[2]);
        assert_eq!(all.story(cells[2]).plain(), "Kiel");
        let mut note_ids: Vec<u32> = Vec::new();
        for p in &paras {
            for (_, i) in p.inlines() {
                if let Inline::Note(id) = i {
                    note_ids.push(*id);
                }
            }
        }
        note_ids.sort();
        note_ids.dedup();
        assert_eq!(note_ids.len(), 3);
        assert_eq!(all.notes.len(), 3);
        // Dokument ohne Datensätze
        let mut e = letter();
        e.merge = None;
        let all = merge_all(&e);
        assert_eq!(all.body().len(), 4);
        check(&all);
    }

    #[test]
    fn serienbrief_mit_tabelle_am_anfang_und_erster_seitenvorlage() {
        let mut d = letter();
        d.set.first_page_style = "Erste Seite".into();
        d.story_mut(BODY).blocks.remove(0);
        d.story_mut(BODY).blocks.remove(0);
        let all = merge_all(&d);
        check(&all);
        let first_paras: Vec<&Para> = all.body().blocks.iter().filter_map(|b| b.as_para()).filter(|p| p.p.break_before.is_some()).collect();
        assert_eq!(first_paras.len(), 2);
        assert_eq!(first_paras[0].p.page_style.as_deref(), Some("Erste Seite"));
    }

    #[test]
    fn umschlag() {
        let d = envelope("Eva Kern\nWeg 1\n12345 Ort", "Herrn\nMax Muster\nStraße 5\n54321 Stadt");
        assert_eq!(d.set.first_page_style, "Umschlag");
        let st = d.body();
        let styles: Vec<&str> = st.blocks.iter().filter_map(|b| b.as_para()).map(|p| p.style.as_str()).collect();
        assert_eq!(styles, ["Absender", "Absender", "Absender", "Empfänger", "Empfänger", "Empfänger", "Empfänger"]);
        let ps = d.styles.page_style("Umschlag").unwrap();
        assert!(ps.p.w > ps.p.h && ps.p.mt > 0.0);
        let pf = d.styles.para_style_fmt("Empfänger");
        assert!(pf.indent_left > 200.0);
        assert!(st.blocks[3].as_para().unwrap().p.space_before.unwrap() > 30.0);
        let e = envelope("", "");
        assert_eq!(e.body().len(), 1);
        let e = envelope("", "Nur Empfänger");
        assert_eq!(e.body().len(), 1);
    }

    #[test]
    fn etiketten() {
        let d = labels("Eva Kern\nWeg 1", 3, 8);
        let t = d.body().table(0).unwrap();
        assert_eq!((t.ncols(), t.nrows()), (3, 8));
        assert!(d.body().blocks.last().unwrap().as_para().is_some());
        let total: f32 = t.rows.iter().map(|r| match r.h { RowHeight::Fixed(h) => h, _ => 0.0 }).sum();
        let page = d.styles.page_or_default("Standard").p;
        assert!(total > 0.0 && total < page.h - page.mt - page.mb);
        assert!((t.width() - page.content_w()).abs() < 0.5);
        for c in t.rows.iter().flat_map(|r| &r.cells) {
            assert_eq!(d.story(c.story).plain(), "Eva Kern\nWeg 1");
            assert!(!c.p.l.visible() && !c.p.t.visible());
        }
        // Zellen haben verschiedene Stories
        let mut ids: Vec<u32> = t.rows.iter().flat_map(|r| r.cells.iter().map(|c| c.story)).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 24);
        // Grenzen
        let d = labels("", 0, 0);
        assert_eq!(d.body().table(0).unwrap().nrows(), 1);
        let d = labels("x", 99, 99);
        assert_eq!((d.body().table(0).unwrap().ncols(), d.body().table(0).unwrap().nrows()), (10, 30));
        assert_eq!(Doc::from_json(&d.to_json()).body().len(), 2);
    }
}

// ---------------------------------------------------------------- Datenquellen verwalten (Seitenleiste, „Datenbank austauschen“)

/// Ordnet die Seriendruckfelder des Dokuments einer neuen Datenquelle zu: `map` = (altes Feld, neues Feld).
/// Felder ohne Eintrag bleiben unverändert. Liefert die Zahl der umbenannten Felder.
pub fn remap_fields(doc: &mut Doc, map: &[(String, String)]) -> usize {
    let mut n = 0;
    for (pos, f) in fields_in_order(doc) {
        if let Field::Merge { name } = &f {
            if let Some((_, new)) = map.iter().find(|(o, _)| o.eq_ignore_ascii_case(name)) {
                if !new.is_empty() && new != name && set_field(doc, pos, Field::Merge { name: new.clone() }) {
                    n += 1;
                }
            }
        }
    }
    n
}

/// Felder des Dokuments, die in der Datenquelle keine Spalte haben.
pub fn unmatched_fields(doc: &Doc, data: &MergeData) -> Vec<String> {
    merge_fields(doc).into_iter().filter(|f| !data.head.iter().any(|h| h.eq_ignore_ascii_case(f.trim()))).collect()
}

/// Spalte der Datenquelle, die zum Feldnamen am besten passt (gleicher Name, sonst Namensteil), sonst leer.
pub fn guess_column(head: &[String], field: &str) -> String {
    let f = field.trim().to_lowercase();
    if let Some(h) = head.iter().find(|h| h.trim().to_lowercase() == f) {
        return h.clone();
    }
    if f.is_empty() {
        return String::new();
    }
    head.iter().find(|h| {
        let h = h.trim().to_lowercase();
        !h.is_empty() && (h.contains(&f) || f.contains(&h))
    }).cloned().unwrap_or_default()
}

/// Macht `idx` aus `data_sources` zur aktiven Datenquelle; die bisherige aktive wandert in die Liste.
/// Liefert, ob gewechselt wurde.
pub fn activate_source(doc: &mut Doc, idx: usize) -> bool {
    if idx >= doc.data_sources.len() {
        return false;
    }
    let new = doc.data_sources.remove(idx);
    if let Some(old) = doc.merge.replace(new) {
        if !old.head.is_empty() {
            doc.data_sources.insert(idx.min(doc.data_sources.len()), old);
        }
    }
    true
}

/// Datenquelle aus einer vCard-Datei (.vcf): eine Zeile je Kontakt mit Name, Vorname, Nachname, Firma, Straße, PLZ, Ort,
/// Land, Telefon, E-Mail. Mehrere Karten hintereinander sind erlaubt; Zeilenfortsetzungen werden gelesen.
pub fn from_vcard(s: &str) -> MergeData {
    let head: Vec<String> = ["Name", "Vorname", "Nachname", "Firma", "Straße", "PLZ", "Ort", "Land", "Telefon", "E-Mail"].iter().map(|s| s.to_string()).collect();
    // Zeilenfortsetzungen (Zeile beginnt mit Leerzeichen oder Tab) zusammenfügen
    let mut lines: Vec<String> = Vec::new();
    for l in s.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if (l.starts_with(' ') || l.starts_with('\t')) && !lines.is_empty() {
            if let Some(last) = lines.last_mut() {
                last.push_str(&l[1..]);
            }
        } else {
            lines.push(l.to_string());
        }
    }
    let unesc = |v: &str| v.replace("\\n", " ").replace("\\N", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\").trim().to_string();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut cur: Option<Vec<String>> = None;
    for l in lines {
        let up = l.to_uppercase();
        if up.starts_with("BEGIN:VCARD") {
            cur = Some(vec![String::new(); head.len()]);
            continue;
        }
        if up.starts_with("END:VCARD") {
            if let Some(mut r) = cur.take() {
                if r[0].is_empty() {
                    r[0] = [r[1].as_str(), r[2].as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(" ");
                }
                if r.iter().any(|x| !x.is_empty()) {
                    rows.push(r);
                }
            }
            continue;
        }
        let Some(r) = cur.as_mut() else { continue };
        let Some((key, val)) = l.split_once(':') else { continue };
        let key_main = key.split(';').next().unwrap_or("").to_uppercase();
        let key_main = key_main.rsplit('.').next().unwrap_or("").to_string();
        let set = |r: &mut Vec<String>, i: usize, v: String| {
            if r[i].is_empty() {
                r[i] = v;
            }
        };
        match key_main.as_str() {
            "FN" => set(r, 0, unesc(val)),
            "N" => {
                let p: Vec<&str> = val.split(';').collect();
                set(r, 2, unesc(p.first().copied().unwrap_or("")));
                set(r, 1, unesc(p.get(1).copied().unwrap_or("")));
            }
            "ORG" => set(r, 3, unesc(val.split(';').next().unwrap_or(""))),
            "ADR" => {
                let p: Vec<&str> = val.split(';').collect();
                set(r, 4, unesc(p.get(2).copied().unwrap_or("")));
                set(r, 6, unesc(p.get(3).copied().unwrap_or("")));
                set(r, 5, unesc(p.get(5).copied().unwrap_or("")));
                set(r, 7, unesc(p.get(6).copied().unwrap_or("")));
            }
            "TEL" => set(r, 8, unesc(val)),
            "EMAIL" => set(r, 9, unesc(val)),
            _ => {}
        }
    }
    if rows.is_empty() {
        return MergeData::default();
    }
    MergeData { name: String::new(), head, rows, skip: Vec::new() }
}

#[cfg(test)]
mod q5_tests {
    use super::*;

    fn doc_with(fields: &[&str]) -> Doc {
        let mut d = Doc::new();
        for f in fields {
            let p = Pos::body(0, d.body().para(0).map_or(0, |p| p.len()));
            super::super::edit::insert_inline(&mut d, p, Inline::Field(Field::Merge { name: f.to_string() }), &Attr::default());
        }
        d
    }

    #[test]
    fn felder_neu_zuordnen() {
        let mut d = doc_with(&["Vorname", "Nachname", "Ort"]);
        let data = MergeData { head: vec!["Name".into(), "Nachname".into(), "Stadt".into()], rows: vec![], name: String::new(), skip: Vec::new() };
        assert_eq!(unmatched_fields(&d, &data), vec!["Vorname".to_string(), "Ort".to_string()]);
        let n = remap_fields(&mut d, &[("vorname".into(), "Name".into()), ("Ort".into(), "Stadt".into()), ("Nachname".into(), "".into())]);
        assert_eq!(n, 2);
        assert!(unmatched_fields(&d, &data).is_empty());
        // ohne Zuordnung ändert sich nichts
        assert_eq!(remap_fields(&mut d, &[]), 0);
    }

    #[test]
    fn spalte_raten() {
        let head: Vec<String> = vec!["Vorname".into(), "Nachname".into(), "E-Mail-Adresse".into()];
        assert_eq!(guess_column(&head, "nachname"), "Nachname");
        assert_eq!(guess_column(&head, "E-Mail"), "E-Mail-Adresse");
        assert_eq!(guess_column(&head, "Telefon"), "");
        assert_eq!(guess_column(&head, ""), "");
    }

    #[test]
    fn datenquelle_wechseln() {
        let mut d = Doc::new();
        let a = MergeData { name: "A".into(), head: vec!["x".into()], rows: vec![], skip: Vec::new() };
        let b = MergeData { name: "B".into(), head: vec!["y".into()], rows: vec![], skip: Vec::new() };
        d.merge = Some(a);
        d.data_sources = vec![b];
        assert!(!activate_source(&mut d, 5));
        assert!(activate_source(&mut d, 0));
        assert_eq!(d.merge.as_ref().unwrap().name, "B");
        assert_eq!(d.data_sources[0].name, "A");
    }

    #[test]
    fn vcard_lesen() {
        let v = "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Erika Muster\r\nN:Muster;Erika;;;\r\nORG:Firma\\, GmbH;Abt\r\nADR;TYPE=home:;;Hauptstr. 1;Berlin;;10115;Deutschland\r\nTEL;TYPE=cell:+49 30 1234\r\nitem1.EMAIL;TYPE=INTERNET:erika@example.org\r\nEND:VCARD\r\nBEGIN:VCARD\r\nN:Beispiel;Max\r\nEND:VCARD\r\nBEGIN:VCARD\r\nEND:VCARD\r\n";
        let m = from_vcard(v);
        assert_eq!(m.rows.len(), 2);
        assert_eq!(m.head.len(), 10);
        assert_eq!(m.rows[0], vec!["Erika Muster", "Erika", "Muster", "Firma, GmbH", "Hauptstr. 1", "10115", "Berlin", "Deutschland", "+49 30 1234", "erika@example.org"]);
        assert_eq!(m.rows[1][0], "Max Beispiel");
        assert!(from_vcard("kein vcard").head.is_empty());
        assert!(from_vcard("").rows.is_empty());
    }
}
