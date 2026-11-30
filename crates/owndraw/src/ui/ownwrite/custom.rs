//! Anpassung der Oberfläche (Extras ▸ Anpassen): Symbolleisten (Knöpfe hinzufügen, umordnen, Trenner, eigene Leisten,
//! Andocken, Sperren), Menüs und Kontextmenüs (ausblenden, umbenennen, eigene Untermenüs), Ereignisse (Befehlsfolge beim
//! Öffnen, Speichern, Drucken) und Makros (aufgezeichnete Befehlsfolgen). Alles liegt in den Optionen
//! ([`super::opts::Opts::custom`]) und gilt für alle Dokumente.
//!
//! Befehle werden über ihren eindeutigen Namen (`Info::name`) gespeichert, nie über die Reihenfolge in `CMDS`.

use super::cmd::{self, Cmd, Icon, CMDS};
use super::{exec, Bar, Writer};
use crate::app::Shared;
use serde::{Deserialize, Serialize};

/// Wo eine Leiste sitzt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dock {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
    /// Frei schwebendes Fenster.
    Float,
}

impl Dock {
    pub const ALL: [(Dock, &'static str); 5] = [(Dock::Top, "Oben"), (Dock::Bottom, "Unten"), (Dock::Left, "Links"), (Dock::Right, "Rechts"), (Dock::Float, "Schwebend")];

    pub fn label(self) -> &'static str {
        Dock::ALL.iter().find(|d| d.0 == self).map_or("", |d| d.1)
    }
}

/// Einstellung einer Leiste (eingebaut oder eigen).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarCfg {
    /// Kennung: „w-bar-std“ usw. bei eingebauten, „own:N“ bei eigenen Leisten.
    pub id: String,
    /// Name (nur eigene Leisten).
    pub name: String,
    /// Eigene Leiste angezeigt (eingebaute: `View::bars`).
    pub on: bool,
    /// Vollständige Reihenfolge der Einträge (Befehlsnamen, Menükennungen, „x:…“ Sonderelemente, „|“ = Trenner).
    /// Leer = Vorgabe der eingebauten Leiste.
    pub items: Vec<String>,
    pub dock: Dock,
    /// Lage der schwebenden Leiste (Bildschirm).
    pub x: f32,
    pub y: f32,
    /// Eigene Symbolbilder: (Schlüssel des Knopfes, Name des Symbols aus [`icon_name`]).
    pub icons: Vec<(String, String)>,
}

impl BarCfg {
    /// Gewähltes Symbolbild eines Knopfes.
    pub fn icon_of(&self, key: &str) -> Option<Icon> {
        self.icons.iter().find(|(k, _)| k == key).and_then(|(_, n)| icon_by_name(n))
    }

    /// Setzt das Symbolbild eines Knopfes (`None` = zurück zum Standardsymbol).
    pub fn set_icon(&mut self, key: &str, icon: Option<Icon>) {
        self.icons.retain(|(k, _)| k != key);
        if let Some(i) = icon {
            self.icons.push((key.to_string(), icon_name(i)));
        }
    }
}

/// Name eines Symbols (zum Speichern in den Einstellungen).
pub fn icon_name(i: Icon) -> String {
    format!("{i:?}")
}

/// Alle Symbole, die Befehle der Textverarbeitung tragen (ohne Duplikate, in Reihenfolge der Befehlsliste).
pub fn all_icons() -> Vec<Icon> {
    let mut v: Vec<Icon> = Vec::new();
    for i in cmd::CMDS {
        if i.icon != Icon::None && !v.contains(&i.icon) {
            v.push(i.icon);
        }
    }
    v
}

/// Symbol zu einem gespeicherten Namen; unbekannte Namen ergeben `None`.
pub fn icon_by_name(n: &str) -> Option<Icon> {
    all_icons().into_iter().find(|i| icon_name(*i) == n)
}

/// Anpassung von Menüs (Menüleiste oder Kontextmenü).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuCfg {
    /// Ausgeblendete Befehle (Befehlsnamen).
    pub hidden: Vec<String>,
    /// Eigene Beschriftungen: (Befehlsname, Text).
    pub names: Vec<(String, String)>,
    /// Eigene Untermenüs.
    pub subs: Vec<SubCfg>,
}

/// Eigenes Untermenü: steht am Ende des Menüs `menu` (Menütitel, im Kontextmenü leer).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubCfg {
    pub menu: String,
    pub title: String,
    /// Befehlsnamen; „|“ = Trennlinie.
    pub cmds: Vec<String>,
}

impl MenuCfg {
    pub fn is_hidden(&self, name: &str) -> bool {
        self.hidden.iter().any(|h| h == name)
    }

    pub fn set_hidden(&mut self, name: &str, hide: bool) {
        self.hidden.retain(|h| h != name);
        if hide {
            self.hidden.push(name.to_string());
        }
    }

    /// Eigene Beschriftung eines Befehls.
    pub fn name_of(&self, name: &str) -> Option<&str> {
        self.names.iter().find(|(n, t)| n == name && !t.trim().is_empty()).map(|(_, t)| t.as_str())
    }

    /// Setzt die Beschriftung (leer oder gleich der Vorgabe = zurück zur Vorgabe).
    pub fn set_name(&mut self, name: &str, text: &str) {
        self.names.retain(|(n, _)| n != name);
        let t = text.trim();
        if !t.is_empty() && cmd_by_name(name).map(cmd::label) != Some(t) {
            self.names.push((name.to_string(), t.to_string()));
        }
    }

    #[cfg(test)]
    pub fn is_default(&self) -> bool {
        *self == MenuCfg::default()
    }
}

/// Befehlsfolge, die bei einem Ereignis läuft (Befehlsnamen; „Makro:Name“ ruft ein Makro auf).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Events {
    pub open: Vec<String>,
    pub save: Vec<String>,
    pub print: Vec<String>,
}

/// Ereignis eines Dokuments.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Open,
    Save,
    Print,
}

impl Event {
    pub const ALL: [(Event, &'static str); 3] = [(Event::Open, "Dokument öffnen"), (Event::Save, "Dokument speichern"), (Event::Print, "Dokument drucken")];
}

impl Events {
    pub fn of(&self, e: Event) -> &Vec<String> {
        match e {
            Event::Open => &self.open,
            Event::Save => &self.save,
            Event::Print => &self.print,
        }
    }

    pub fn of_mut(&mut self, e: Event) -> &mut Vec<String> {
        match e {
            Event::Open => &mut self.open,
            Event::Save => &mut self.save,
            Event::Print => &mut self.print,
        }
    }
}

/// Aufgezeichnete Befehlsfolge.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Macro {
    pub name: String,
    pub cmds: Vec<String>,
}

/// Gespeichertes Design (Seitenleiste „Design“): Farbpalette und Schriften.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedDesign {
    pub name: String,
    pub palette: usize,
    pub heading_font: String,
    pub text_font: String,
}

/// Alle Anpassungen (Teil der Optionen).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Custom {
    pub bars: Vec<BarCfg>,
    /// Leisten gesperrt: nicht verschieben, nicht andocken.
    pub locked: bool,
    pub menus: MenuCfg,
    pub ctx: MenuCfg,
    pub events: Events,
    pub macros: Vec<Macro>,
    pub designs: Vec<SavedDesign>,
}

/// Name des Makro-Aufrufs in Ereignislisten.
pub const MACRO_PREFIX: &str = "Makro:";

impl Custom {
    pub fn cfg(&self, id: &str) -> Option<&BarCfg> {
        self.bars.iter().find(|b| b.id == id)
    }

    /// Einstellung der Leiste, bei Bedarf neu angelegt.
    pub fn cfg_mut(&mut self, id: &str) -> &mut BarCfg {
        if let Some(i) = self.bars.iter().position(|b| b.id == id) {
            return &mut self.bars[i];
        }
        self.bars.push(BarCfg { id: id.to_string(), ..Default::default() });
        self.bars.last_mut().expect("eben angelegt")
    }

    pub fn dock_of(&self, id: &str) -> Dock {
        self.cfg(id).map_or(Dock::Top, |b| b.dock)
    }

    /// Eigene Leisten.
    pub fn own(&self) -> impl Iterator<Item = &BarCfg> {
        self.bars.iter().filter(|b| b.id.starts_with("own:"))
    }

    /// Legt eine eigene Leiste an und liefert ihre Kennung.
    pub fn new_bar(&mut self, name: &str) -> String {
        let n = self.own().filter_map(|b| b.id[4..].parse::<u32>().ok()).max().unwrap_or(0) + 1;
        let id = format!("own:{n}");
        let name = if name.trim().is_empty() { format!("Eigene Leiste {n}") } else { name.trim().to_string() };
        self.bars.push(BarCfg { id: id.clone(), name, on: true, ..Default::default() });
        id
    }

    pub fn delete_bar(&mut self, id: &str) {
        if id.starts_with("own:") {
            self.bars.retain(|b| b.id != id);
        }
    }

    /// Makro anlegen oder ersetzen; leere Folge oder Name werden abgelehnt.
    pub fn save_macro(&mut self, name: &str, cmds: Vec<String>) -> bool {
        let name = name.trim();
        if name.is_empty() || cmds.is_empty() || name.contains(['|', ':']) {
            return false;
        }
        match self.macros.iter_mut().find(|m| m.name == name) {
            Some(m) => m.cmds = cmds,
            None => self.macros.push(Macro { name: name.to_string(), cmds }),
        }
        true
    }

    /// Design speichern (gleicher Name ersetzt); leerer Name wird abgelehnt.
    pub fn save_design(&mut self, d: SavedDesign) -> bool {
        let name = d.name.trim().to_string();
        if name.is_empty() {
            return false;
        }
        let d = SavedDesign { name, ..d };
        match self.designs.iter_mut().find(|x| x.name == d.name) {
            Some(x) => *x = d,
            None => self.designs.push(d),
        }
        true
    }

    pub fn delete_design(&mut self, name: &str) {
        self.designs.retain(|d| d.name != name);
    }

    pub fn macro_by(&self, name: &str) -> Option<&Macro> {
        self.macros.iter().find(|m| m.name == name)
    }

    /// Befehlsfolge eines Ereignisses (Makros aufgelöst; Aufrufe von Makros in Makros nur eine Ebene tief).
    pub fn event_cmds(&self, e: Event) -> Vec<Cmd> {
        let mut out = Vec::new();
        for n in self.events.of(e) {
            if let Some(m) = n.strip_prefix(MACRO_PREFIX).and_then(|m| self.macro_by(m)) {
                out.extend(m.cmds.iter().filter_map(|c| cmd_by_name(c)).filter(|c| recordable(*c)));
            } else if let Some(c) = cmd_by_name(n).filter(|c| recordable(*c)) {
                out.push(c);
            }
        }
        out
    }
}

/// Befehl zu einem Namen (`Info::name`).
pub fn cmd_by_name(name: &str) -> Option<Cmd> {
    CMDS.iter().find(|i| i.name == name).map(|i| i.cmd)
}

/// Name eines Befehls.
pub fn name_of(c: Cmd) -> Option<&'static str> {
    cmd::info(c).map(|i| i.name)
}

/// Darf der Befehl in Makros und Ereignissen vorkommen? Nicht: Befehle, die das Fenster oder das Dokument wechseln,
/// und die Makrobefehle selbst.
pub fn recordable(c: Cmd) -> bool {
    use Cmd::*;
    !matches!(c, MacroRecord | MacroPlay | MacroManage | NewDoc | NewFromTemplate | Open | Close | Back | OpenRecent(_) | NewWindow | CloseWindow | WindowDoc(_) | Repeat | Palette | Print | Share | LetterWizard | NewFax | NewAgenda | BusinessCards | Reload)
}

// ---------------------------------------------------------------- Gebietsschema

static LOCALE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Setzt das Gebietsschema der Anzeige (0 Deutschland, 1 Schweiz, 2 Österreich, 3 USA).
pub fn set_locale(n: u8) {
    LOCALE.store(n.min(3), std::sync::atomic::Ordering::Relaxed);
}

pub fn locale() -> u8 {
    LOCALE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Tausender- und Dezimaltrenner des Gebietsschemas.
pub fn separators(loc: u8) -> (&'static str, char) {
    match loc {
        1 => ("’", '.'),
        3 => (",", '.'),
        _ => (".", ','),
    }
}

/// Ganze Zahl mit Tausendertrenner des Gebietsschemas.
pub fn group_digits(n: usize, loc: u8) -> String {
    let (sep, _) = separators(loc);
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push_str(sep);
        }
        out.push(ch);
    }
    out
}

/// Datum „JJJJ-MM-TT“ im Gebietsschema („TT.MM.JJJJ“, USA „MM/TT/JJJJ“).
pub fn fmt_date(y: &str, m: &str, d: &str, loc: u8) -> String {
    if loc == 3 {
        format!("{m}/{d}/{y}")
    } else {
        format!("{d}.{m}.{y}")
    }
}

// ---------------------------------------------------------------- Leisten: Listenbearbeitung

/// Verschiebt den Eintrag `from` an die Stelle `to` (Index vor dem Entfernen); ungültige Indizes ändern nichts.
pub fn move_item(v: &mut Vec<String>, from: usize, to: usize) {
    if from >= v.len() || to >= v.len() || from == to {
        return;
    }
    let it = v.remove(from);
    v.insert(to, it);
}

/// Fügt hinter `after` (None = am Ende) einen Eintrag ein.
pub fn insert_item(v: &mut Vec<String>, after: Option<usize>, it: &str) {
    let at = after.map_or(v.len(), |a| (a + 1).min(v.len()));
    v.insert(at, it.to_string());
}

/// Entfernt doppelte Trenner und Trenner am Rand.
pub fn tidy_seps(v: &mut Vec<String>) {
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    for it in v.drain(..) {
        if it == "|" && out.last().is_none_or(|l| l == "|") {
            continue;
        }
        out.push(it);
    }
    while out.last().is_some_and(|l| l == "|") {
        out.pop();
    }
    *v = out;
}

/// Sortiert `base` (Schlüssel der Vorgabe) nach der Reihenfolge `order`; Schlüssel, die `order` nicht kennt, kommen am
/// Ende in Vorgabereihenfolge, Schlüssel in `order`, die `extra` liefern kann, werden angefügt. Liefert für jeden
/// Eintrag des Ergebnisses den Schlüssel.
pub fn arrange(base: &[String], order: &[String], known: impl Fn(&str) -> bool) -> Vec<String> {
    if order.is_empty() {
        return base.to_vec();
    }
    let mut used = vec![false; base.len()];
    let mut out = Vec::with_capacity(order.len());
    for k in order {
        if let Some(i) = base.iter().enumerate().position(|(i, b)| !used[i] && b == k) {
            used[i] = true;
            out.push(k.clone());
        } else if known(k) && k != "|" {
            out.push(k.clone());
        }
    }
    out
}

// ---------------------------------------------------------------- Laufzeit

/// Laufender Zustand der Anpassung (nicht gespeichert).
#[derive(Default)]
pub struct State {
    /// Aufzeichnung läuft: bisherige Befehle.
    pub rec: Option<Vec<String>>,
    /// Tiefe laufender Makros/Ereignisse (Schutz vor Endlosschleifen).
    pub depth: u8,
    /// Das Kontextmenü wird gerade gebaut (Menüfilter nimmt `Custom::ctx`).
    pub in_ctx: bool,
    /// Aufklappliste der Absatzvorlagen beim nächsten Bild öffnen.
    pub focus_style: bool,
    /// Ereignis „Öffnen“ ist gelaufen.
    pub opened: bool,
    /// Leiste, die gerade am Griff gezogen wird.
    pub dragging: Option<String>,
    /// Aufzeichnung ist beendet und wartet auf einen Namen.
    pub rec_done: Option<Vec<String>>,
    /// Eingabe im Seitenfeld der Druckvorschau.
    pub page_text: String,
    /// Namen aller geöffneten Textdokumente (die App hält sie aktuell) und Nummer des aktiven.
    pub docs: Vec<String>,
    pub doc_at: usize,
    /// Die Sicherheitsabfrage vor dem Speichern wurde bestätigt: nächster Speicherbefehl ohne Prüfung.
    pub save_ok: bool,
    /// Laufendes Ziehen aus einer Seitenleiste.
    pub drag: Option<super::ziehen::DragJob>,
}

/// Anzahl aufgezeichneter Änderungen und Kommentare im Dokument.
pub fn review_counts(d: &owndraw_core::ownwrite::Doc) -> (usize, usize) {
    (d.revs.len(), d.comments.len())
}

/// Entfernt persönliche Daten: Autor des Dokuments, Autornamen von Kommentaren, Antworten und Änderungen.
/// Liefert, ob etwas geändert wurde.
pub fn strip_personal(d: &mut owndraw_core::ownwrite::Doc) -> bool {
    let mut any = false;
    let mut clear = |s: &mut String| {
        if !s.is_empty() && s != "Autor" {
            *s = "Autor".to_string();
            any = true;
        }
    };
    clear(&mut d.meta.author);
    for c in &mut d.comments {
        clear(&mut c.author);
        for r in &mut c.replies {
            clear(&mut r.author);
        }
    }
    for r in &mut d.revs {
        clear(&mut r.author);
    }
    any
}

/// Prüfungen vor dem Speichern und Exportieren (Optionen ▸ Sicherheit, Barrierefreiheit) und das Ereignis „Speichern“.
/// `true` = der Befehl wartet auf eine Bestätigung.
fn before_save(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    fire(w, Event::Save, sh, ctx);
    let (revs, cms) = review_counts(&w.d);
    if w.opts.warn_save && (revs > 0 || cms > 0) {
        w.dlg = Some(Box::new(super::dialogs::tools::customize::SaveWarnDlg { cmd: c, revs, cms }));
        return true;
    }
    after_check(w, sh);
    false
}

/// Persönliche Daten entfernen und Barrierefreiheit prüfen, soweit eingeschaltet.
pub fn after_check(w: &mut Writer, sh: &mut Shared) {
    if w.opts.strip_personal && !w.read_only() {
        let now = sh.now;
        if w.apply(now, |d| strip_personal(d)) {
            sh.toast("Persönliche Daten wurden entfernt.");
        }
    }
    if w.opts.a11y_check {
        let n = owndraw_core::ownwrite::access::check(&w.d).len();
        if n > 0 && w.opts.a11y_hints {
            sh.toast_for(&format!("Barrierefreiheit: {n} Hinweise. Extras ▸ Barrierefreiheit prüfen zeigt sie."), 5.0);
        }
    }
}

/// Merkt einen ausgeführten Befehl für die Aufzeichnung.
pub fn note(w: &mut Writer, c: Cmd) {
    if w.cu.depth > 0 || !recordable(c) {
        return;
    }
    if let (Some(rec), Some(n)) = (w.cu.rec.as_mut(), name_of(c)) {
        if rec.len() < 500 {
            rec.push(n.to_string());
        }
    }
}

/// Führt Befehle nacheinander aus. Liefert die Zahl der ausgeführten.
pub fn play(w: &mut Writer, cmds: &[Cmd], sh: &mut Shared, ctx: &egui::Context) -> usize {
    if w.cu.depth >= 2 {
        return 0;
    }
    w.cu.depth += 1;
    let mut n = 0;
    for c in cmds {
        if !recordable(*c) || exec::locked(*c) {
            continue;
        }
        // Folge bricht ab, sobald ein Fenster aufgeht: es braucht Eingaben
        if w.dlg.is_some() {
            break;
        }
        w.run(*c, sh, ctx);
        n += 1;
        if w.cu.save_ok {
            w.cu.save_ok = false;
        }
    }
    w.cu.depth -= 1;
    n
}

/// Führt die Befehlsfolge eines Ereignisses aus.
pub fn fire(w: &mut Writer, e: Event, sh: &mut Shared, ctx: &egui::Context) {
    let cmds = w.opts.custom.event_cmds(e);
    if !cmds.is_empty() {
        play(w, &cmds, sh, ctx);
    }
}

/// Macht aus einer Befehlsnamen-Liste Befehle (unbekannte fallen weg).
pub fn resolve(names: &[String]) -> Vec<Cmd> {
    names.iter().filter_map(|n| cmd_by_name(n)).collect()
}

// ---------------------------------------------------------------- Befehle

/// Befehle, die das Dokument nicht ändern.
pub fn passive(c: Cmd) -> bool {
    use Cmd::*;
    matches!(c, BarFind | BarFontwork | BarFormDesign | BarRedact | MacroRecord | MacroPlay | MacroManage | NewWindow | CloseWindow | WindowDoc(_) | GotoNavigator | FocusStyle | FirstPage | LastPage | ResetOptions | DeckData | DataSwap | AddressImport | SafeMode | UserManual)
}

pub fn checked(w: &Writer, c: Cmd) -> Option<bool> {
    use Cmd::*;
    Some(match c {
        BarFind => w.find.open,
        BarFontwork => w.view.bar(Bar::Fontwork),
        BarFormDesign => w.view.bar(Bar::FormDesign),
        BarRedact => w.view.bar(Bar::Redact),
        MacroRecord => w.cu.rec.is_some(),
        SafeMode => w.opts.safe.is_some(),
        WindowDoc(n) => n.max(0) as usize == w.cu.doc_at,
        DeckData => w.view.sidebar && w.view.deck == super::Deck::Data,
        _ => return None,
    })
}

pub fn enabled(w: &Writer, c: Cmd) -> Option<bool> {
    use Cmd::*;
    Some(match c {
        WindowDoc(n) => (n.max(0) as usize) < w.cu.docs.len(),
        CloseWindow => w.pane.is_some(),
        MacroPlay => !w.opts.custom.macros.is_empty(),
        CommentEdit => w.cur_comment().is_some(),
        DataSwap => true,
        _ => return None,
    })
}

/// Führt einen Befehl dieses Pakets aus; liefert `true`, wenn er damit erledigt ist. Ereignisse (Speichern, Drucken)
/// laufen vor dem eigentlichen Befehl, der danach wie gewohnt weitergeht (`false`).
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    use Cmd::*;
    match c {
        Save | SaveAs | SaveCopy | Export | ExportPdf | ExportDocx | ExportOdt if w.cu.depth == 0 && !std::mem::take(&mut w.cu.save_ok) => before_save(w, c, sh, ctx),
        Print if w.cu.depth == 0 => {
            fire(w, Event::Print, sh, ctx);
            false
        }
        BarFind => {
            w.find.open = !w.find.open;
            w.find.focus = w.find.open;
            true
        }
        BarFontwork => {
            w.view.bars[Bar::Fontwork as usize] ^= true;
            true
        }
        BarFormDesign => {
            w.view.bars[Bar::FormDesign as usize] ^= true;
            true
        }
        BarRedact => {
            w.view.bars[Bar::Redact as usize] ^= true;
            true
        }
        MacroRecord => {
            match w.cu.rec.take() {
                Some(v) if !v.is_empty() => w.cu.rec_done = Some(v),
                Some(_) => sh.toast("Aufzeichnung beendet: es wurde nichts aufgezeichnet."),
                None => {
                    w.cu.rec = Some(Vec::new());
                    sh.toast("Aufzeichnung läuft. Führe Befehle aus und wähle danach noch einmal „Befehle aufzeichnen“.");
                }
            }
            if let Some(v) = w.cu.rec_done.take() {
                w.dlg = Some(Box::new(super::dialogs::tools::customize::MacroSaveDlg::new(v)));
            }
            true
        }
        MacroPlay => {
            w.dlg = Some(Box::new(super::dialogs::tools::customize::MacroPlayDlg::default()));
            true
        }
        MacroManage => {
            w.dlg = Some(Box::new(super::dialogs::tools::customize::CustomizeDlg::default().at(super::dialogs::tools::customize::PAGE_MACROS)));
            true
        }
        NewWindow => {
            super::fenster::open_pane(w);
            true
        }
        CloseWindow => {
            super::fenster::close_pane(w);
            true
        }
        WindowDoc(n) => {
            sh.reqs.push(crate::app::Req::SwitchDoc(n.max(0) as usize));
            true
        }
        GotoNavigator => {
            w.view.sidebar = true;
            w.view.deck = super::Deck::Navigator;
            w.side.navigator.focus_page = true;
            true
        }
        FocusStyle => {
            w.cu.focus_style = true;
            true
        }
        FirstPage => {
            w.goto_page = Some(0);
            true
        }
        LastPage => {
            let n = w.lay().pages.len();
            w.goto_page = Some(n.saturating_sub(1));
            true
        }
        SafeMode => {
            w.dlg = Some(Box::new(super::dialogs::tools::options::SafeModeDlg));
            true
        }
        UserManual => {
            sh.reqs.push(crate::app::Req::OpenTutorialChapter("textdokument"));
            true
        }
        ResetOptions => {
            w.dlg = Some(Box::new(super::dialogs::tools::options::ResetOptionsDlg));
            true
        }
        DeckData => {
            w.toggle_deck(super::Deck::Data);
            true
        }
        DataSwap => {
            w.dlg = Some(Box::new(super::dialogs::tools::dataswap::DataSwapDlg::new(w)));
            true
        }
        AddressImport => {
            super::files::pick_data_source(sh, true);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn symbolbild_je_knopf_speichern_und_lesen() {
        let mut b = BarCfg::default();
        assert_eq!(b.icon_of("Speichern"), None);
        let i = all_icons()[3];
        b.set_icon("Speichern", Some(i));
        assert_eq!(b.icon_of("Speichern"), Some(i));
        b.set_icon("Speichern", None);
        assert!(b.icons.is_empty());
        assert_eq!(icon_by_name("gibtsnicht"), None);
        assert!(all_icons().len() > 50);
    }

    #[test]
    fn eintraege_verschieben_und_einfuegen() {
        let mut l = v(&["a", "b", "c", "d"]);
        move_item(&mut l, 0, 2);
        assert_eq!(l, v(&["b", "c", "a", "d"]));
        move_item(&mut l, 3, 0);
        assert_eq!(l, v(&["d", "b", "c", "a"]));
        // ungültig ändert nichts
        move_item(&mut l, 9, 0);
        move_item(&mut l, 0, 9);
        assert_eq!(l, v(&["d", "b", "c", "a"]));
        insert_item(&mut l, Some(1), "x");
        insert_item(&mut l, None, "y");
        insert_item(&mut l, Some(99), "z");
        assert_eq!(l, v(&["d", "b", "x", "c", "a", "y", "z"]));
    }

    #[test]
    fn trenner_aufraeumen() {
        let mut l = v(&["|", "a", "|", "|", "b", "|"]);
        tidy_seps(&mut l);
        assert_eq!(l, v(&["a", "|", "b"]));
        let mut e: Vec<String> = Vec::new();
        tidy_seps(&mut e);
        assert!(e.is_empty());
    }

    #[test]
    fn reihenfolge_mit_vorgabe_und_zusaetzen() {
        let base = v(&["a", "|", "b", "c"]);
        // leer = Vorgabe
        assert_eq!(arrange(&base, &[], |_| false), base);
        // umgeordnet, einer entfällt (b), ein fremder bekannter kommt dazu, unbekannte fallen weg
        let order = v(&["c", "|", "a", "neu", "ghost"]);
        let r = arrange(&base, &order, |k| k == "neu");
        assert_eq!(r, v(&["c", "|", "a", "neu"]));
    }

    #[test]
    fn leisten_anlegen_und_loeschen() {
        let mut c = Custom::default();
        let a = c.new_bar("");
        let b = c.new_bar("Meine");
        assert_eq!((a.as_str(), b.as_str()), ("own:1", "own:2"));
        assert_eq!(c.cfg(&a).unwrap().name, "Eigene Leiste 1");
        c.delete_bar(&a);
        assert!(c.cfg(&a).is_none());
        // nächste Nummer wird nicht neu vergeben, solange eine höhere existiert
        assert_eq!(c.new_bar("x"), "own:3");
        // eingebaute Leisten lassen sich nicht löschen
        c.cfg_mut("w-bar-std").dock = Dock::Left;
        c.delete_bar("w-bar-std");
        assert_eq!(c.dock_of("w-bar-std"), Dock::Left);
        assert_eq!(c.dock_of("unbekannt"), Dock::Top);
    }

    #[test]
    fn menues_ausblenden_und_umbenennen() {
        let mut m = MenuCfg::default();
        m.set_hidden("Speichern", true);
        m.set_hidden("Speichern", true);
        assert_eq!(m.hidden.len(), 1);
        assert!(m.is_hidden("Speichern"));
        m.set_hidden("Speichern", false);
        assert!(m.is_default());
        m.set_name("Speichern", "Sichern");
        assert_eq!(m.name_of("Speichern"), Some("Sichern"));
        // Vorgabetext oder leer entfernt die Umbenennung
        m.set_name("Speichern", "Speichern");
        assert_eq!(m.name_of("Speichern"), None);
        m.set_name("Speichern", "Sichern");
        m.set_name("Speichern", "  ");
        assert!(m.is_default());
    }

    #[test]
    fn makros_und_ereignisse() {
        let mut c = Custom::default();
        assert!(!c.save_macro("", v(&["Fett"])));
        assert!(!c.save_macro("a|b", v(&["Fett"])));
        assert!(!c.save_macro("leer", vec![]));
        assert!(c.save_macro("Fett machen", v(&["Fett", "Kursiv", "Gibt es nicht", "Makro aufzeichnen"])));
        assert!(c.save_macro("Fett machen", v(&["Fett"])));
        assert_eq!(c.macros.len(), 1);
        c.events.open = v(&["Makro:Fett machen", "Fett", "Neues Textdokument", "Unbekannt"]);
        // Makro aufgelöst, Dokument-wechselnde und unbekannte Befehle fallen weg
        let cm = c.event_cmds(Event::Open);
        assert_eq!(cm, vec![Cmd::Bold, Cmd::Bold]);
        assert!(c.event_cmds(Event::Print).is_empty());
        let j = serde_json::to_string(&c).unwrap();
        assert_eq!(serde_json::from_str::<Custom>(&j).unwrap(), c);
        // leere und fremde Felder
        let d: Custom = serde_json::from_str("{\"locked\":true,\"x\":1}").unwrap();
        assert!(d.locked && d.bars.is_empty());
    }

    #[test]
    fn zahlen_und_datum_je_gebietsschema() {
        assert_eq!(group_digits(1234567, 0), "1.234.567");
        assert_eq!(group_digits(1234567, 1), "1’234’567");
        assert_eq!(group_digits(1234567, 3), "1,234,567");
        assert_eq!(group_digits(12, 3), "12");
        assert_eq!(fmt_date("2026", "12", "31", 0), "31.12.2026");
        assert_eq!(fmt_date("2026", "12", "31", 3), "12/31/2026");
        assert_eq!(separators(9).1, ',');
    }

    #[test]
    fn befehle_ueber_namen() {
        for i in CMDS {
            assert_eq!(cmd_by_name(i.name), Some(i.cmd));
        }
        assert_eq!(cmd_by_name("Gibt es nicht"), None);
        assert!(!recordable(Cmd::MacroRecord) && !recordable(Cmd::Close) && recordable(Cmd::Bold));
    }

    #[test]
    fn designs_speichern_ersetzen_loeschen() {
        let mut c = Custom::default();
        assert!(!c.save_design(SavedDesign::default()));
        assert!(c.save_design(SavedDesign { name: " Blau ".into(), palette: 1, ..Default::default() }));
        assert!(c.save_design(SavedDesign { name: "Blau".into(), palette: 2, ..Default::default() }));
        assert_eq!(c.designs.len(), 1);
        assert_eq!(c.designs[0].palette, 2);
        c.delete_design("Blau");
        c.delete_design("gibt es nicht");
        assert!(c.designs.is_empty());
    }
}
