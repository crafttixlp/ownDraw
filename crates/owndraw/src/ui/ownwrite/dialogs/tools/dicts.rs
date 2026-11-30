//! Extras ▸ Sprache ▸ Wörterbücher verwalten: eigene Hunspell-Wörterbücher (`.aff`/`.dic`) und Thesaurus-Dateien (`.dat`)
//! je Sprache importieren, und geladene Schriften (Extras ▸ Optionen ▸ Schriftarten). OwnWrite bettet keine fremden
//! Daten ein; alles stammt aus Dateien der Benutzer und liegt in den Einstellungen (`writer_userdicts`,
//! `writer_userthes`, `writer_userfonts`).

use super::*;
use crate::platform::{FileKind, FileRef};
use crate::app::{PickPurpose, Req};
use crate::ui::ownwrite::files::Pick;
use owndraw_core::ownwrite::lang::{self, Lang};
use owndraw_core::ownwrite::{fonts, thes, userdict};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

const DICTS: &str = "writer_userdicts";
const THES: &str = "writer_userthes";
const FONTS: &str = "writer_userfonts";
/// Gesamtgröße der gespeicherten Wörterbuchdaten (gepackt, Base64) je Sprache.
const MAX_STORED: usize = 6 << 20;

/// Sprache (Index in `Lang::ALL`), für die die nächste gewählte Datei gilt.
static TARGET: AtomicUsize = AtomicUsize::new(0);
/// Schon gewählte `.aff`-Datei (Sprache, Text), wartet auf die `.dic`-Datei.
static PENDING_AFF: Mutex<Option<(usize, String)>> = Mutex::new(None);

fn lang_at(i: usize) -> Lang {
    Lang::ALL[i.min(Lang::ALL.len() - 1)]
}

/// Lädt gespeicherte Wörterbücher, Thesauri und Schriften (einmal je Programmlauf, beim Laden der Einstellungen).
pub fn load_all(sh: &Shared) {
    if let Some(m) = sh.settings.extra.get(DICTS).and_then(|v| v.as_object()) {
        for (code, v) in m {
            let (Some(l), Some(aff), Some(dic)) = (Lang::from_tag(code), v.get("aff").and_then(|x| x.as_str()), v.get("dic").and_then(|x| x.as_str())) else { continue };
            if let (Some(aff), Some(dic)) = (userdict::unpack(aff), userdict::unpack(dic)) {
                if let Ok(e) = userdict::parse_hunspell(&aff, &dic) {
                    lang::set_imported(l, Some(&e.words));
                }
            }
        }
    }
    if let Some(m) = sh.settings.extra.get(THES).and_then(|v| v.as_object()) {
        for (code, v) in m {
            let (Some(l), Some(dat)) = (Lang::from_tag(code), v.get("dat").and_then(|x| x.as_str())) else { continue };
            if let Some(g) = userdict::unpack(dat).and_then(|t| userdict::parse_thesaurus(&t).ok()) {
                thes::set_imported(l, Some(g));
            }
        }
    }
    if let Some(a) = sh.settings.extra.get(FONTS).and_then(|v| v.as_array()) {
        for f in a {
            let (Some(name), Some(data)) = (f.get("name").and_then(|x| x.as_str()), f.get("data").and_then(|x| x.as_str())) else { continue };
            if let Some(b) = owndraw_core::ownwrite::io::text::b64_dec(data) {
                let _ = fonts::add_user_font(name, b);
            }
        }
    }
}

fn store(sh: &mut Shared, key: &str, code: &str, v: Option<Value>) {
    let m = sh.settings.extra.entry(key.to_string()).or_insert_with(|| Value::Object(Default::default()));
    if let Some(o) = m.as_object_mut() {
        match v {
            Some(v) => {
                o.insert(code.to_string(), v);
            }
            None => {
                o.remove(code);
            }
        }
    }
    let _ = sh.settings.save(&*sh.platform);
}

/// Fragt nach einer Wörterbuchdatei für die Sprache `i` (Index in `Lang::ALL`).
fn pick_dict(sh: &mut Shared, i: usize) {
    TARGET.store(i, Ordering::Relaxed);
    sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::DictFile), kinds: vec![FileKind::Any] });
}

/// Eine gewählte Datei verarbeiten (`Pick::DictFile`): `.aff` merken, `.dic` zusammen mit der `.aff` importieren, `.dat`
/// als Thesaurus. Liefert die Meldung.
pub fn import_file(sh: &mut Shared, f: &FileRef) -> Result<String, String> {
    let bytes = sh.platform.read(f).map_err(|e| e.to_string())?;
    let name = f.display_name();
    let ext = name.rsplit_once('.').map_or(String::new(), |x| x.1.to_lowercase());
    let i = TARGET.load(Ordering::Relaxed);
    let l = lang_at(i);
    let text = owndraw_core::ownwrite::io::text::decode_text(&bytes);
    match ext.as_str() {
        "aff" => {
            *PENDING_AFF.lock().unwrap_or_else(|e| e.into_inner()) = Some((i, text));
            Ok("Affixdatei gemerkt – wähle jetzt die .dic-Datei desselben Wörterbuchs.".into())
        }
        "dic" | "txt" | "" => {
            let aff = match PENDING_AFF.lock().unwrap_or_else(|e| e.into_inner()).take() {
                Some((pi, a)) if pi == i => a,
                _ => String::new(),
            };
            let e = userdict::parse_hunspell(&aff, &text)?;
            let (pa, pd) = (userdict::pack(&aff), userdict::pack(&text));
            if pa.len() + pd.len() > MAX_STORED {
                return Err("Das Wörterbuch ist zu groß zum Speichern.".into());
            }
            lang::set_imported(l, Some(&e.words));
            store(sh, DICTS, l.code(), Some(json!({"name": name, "aff": pa, "dic": pd})));
            Ok(format!("Wörterbuch für {} geladen: {} Wortformen{}", l.name(), e.words.len(), if e.truncated { " (gekürzt)" } else { "" }))
        }
        "dat" => {
            let g = userdict::parse_thesaurus(&text)?;
            let packed = userdict::pack(&text);
            if packed.len() > MAX_STORED {
                return Err("Der Thesaurus ist zu groß zum Speichern.".into());
            }
            let n = g.len();
            thes::set_imported(l, Some(g));
            store(sh, THES, l.code(), Some(json!({"name": name, "dat": packed})));
            Ok(format!("Thesaurus für {} geladen: {n} Bedeutungsgruppen", l.name()))
        }
        "idx" => Err("Wähle die .dat-Datei des Thesaurus; die .idx-Datei wird nicht benötigt.".into()),
        _ => Err("Unbekanntes Dateiformat: erwartet werden .aff/.dic (Hunspell) oder .dat (Thesaurus).".into()),
    }
}

/// Eine gewählte Schriftdatei laden (`Pick::UserFont`) und merken.
pub fn import_font(sh: &mut Shared, f: &FileRef) -> Result<String, String> {
    let bytes = sh.platform.read(f).map_err(|e| e.to_string())?;
    let name = fonts::add_user_font(&f.display_name(), bytes)?;
    if let Err(e) = save_fonts(sh) {
        fonts::remove_user_font(&name);
        return Err(e);
    }
    Ok(format!("Schrift „{name}“ geladen – sie ergänzt Zeichen, die die Dokumentschrift nicht hat."))
}

/// Schriften in die Einstellungen schreiben (Base64); abgelehnt, wenn sie zusammen zu groß sind.
fn save_fonts(sh: &mut Shared) -> Result<(), String> {
    let list: Vec<Value> = fonts::user_fonts().into_iter().map(|(n, d)| json!({"name": n, "data": owndraw_core::ownwrite::io::text::b64_enc(d)})).collect();
    let size: usize = list.iter().map(|v| v["data"].as_str().map_or(0, str::len)).sum();
    if size > MAX_STORED {
        return Err("Die geladenen Schriften sind zusammen zu groß zum Speichern.".into());
    }
    sh.settings.extra.insert(FONTS.into(), Value::Array(list));
    let _ = sh.settings.save(&*sh.platform);
    Ok(())
}

/// Karte „Schriftarten“ der Optionen: geladene Schriften, Laden und Entfernen, Hinweis auf fehlende Glyphen.
pub fn fonts_page(ui: &mut egui::Ui, w: &mut Writer, sh: &mut Shared) {
    widgets::group(ui, "Geladene Schriften", |ui| {
        let list = fonts::user_fonts();
        if list.is_empty() {
            widgets::hint(ui, "Es sind keine zusätzlichen Schriften geladen.");
        }
        let mut remove: Option<String> = None;
        for (name, data) in &list {
            ui.horizontal(|ui| {
                ui.label(format!("{name}  ({} KB)", data.len() / 1024));
                if ui.button("Entfernen").clicked() {
                    remove = Some(name.clone());
                }
            });
        }
        if let Some(n) = remove {
            fonts::remove_user_font(&n);
            let _ = save_fonts(sh);
            w.relayout();
        }
        if ui.button("Schrift laden…").clicked() {
            sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::UserFont), kinds: vec![FileKind::Any] });
        }
        widgets::hint(ui, "Lade hier eine Schriftdatei (TrueType oder OpenType), z. B. mit hebräischen oder arabischen Buchstaben. Sie wird für Zeichen benutzt, die die Dokumentschrift nicht enthält – am Bildschirm, im Druck und im PDF.");
    });
    widgets::group(ui, "Fehlende Zeichen im Dokument", |ui| {
        let miss = missing_glyphs(w);
        if miss.is_empty() {
            widgets::hint(ui, "Für alle Zeichen des Dokuments gibt es Glyphen.");
        } else {
            let shown: Vec<String> = miss.iter().take(16).map(|c| format!("{c} (U+{:04X})", *c as u32)).collect();
            ui.label(RichText::new(format!("Für {} Zeichen gibt es keine Glyphe und es erscheint ein Platzhalter: {}{}", miss.len(), shown.join(", "), if miss.len() > 16 { " …" } else { "" })).color(c(pal().danger_text)));
            widgets::hint(ui, "Lade eine Schrift, die diese Zeichen enthält, mit „Schrift laden…“.");
        }
    });
}

/// Zeichen des Dokuments, für die weder eine eingebaute noch eine geladene Schrift noch die Ausweichschrift eine Glyphe hat.
pub fn missing_glyphs(w: &Writer) -> Vec<char> {
    let k = fonts::FontKey::default();
    let mut out: Vec<char> = Vec::new();
    for s in w.d.stories.keys() {
        for blk in &w.d.story(*s).blocks {
            let owndraw_core::ownwrite::Block::Para(p) = blk else { continue };
            for ch in p.text().chars() {
                let format_char = matches!(ch as u32, 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0xFEFF | 0xAD | 0xFFFC);
                if !ch.is_whitespace() && !ch.is_control() && !format_char && !fonts::has_glyph(k, ch) && !out.contains(&ch) {
                    out.push(ch);
                    if out.len() >= 200 {
                        return out;
                    }
                }
            }
        }
    }
    out
}

/// Dialog „Wörterbücher verwalten“.
#[derive(Default)]
pub struct DictsDlg {
    lang: usize,
}

impl Dialog for DictsDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let done = widgets::Dlg::new("w-dicts", "Wörterbücher verwalten").width(520.0).show(ctx, |ui| {
            let items: Vec<(usize, &str)> = Lang::ALL.iter().enumerate().map(|(i, l)| (i, l.name())).collect();
            widgets::row(ui, "Sprache", |ui| widgets::combo(ui, "w-dicts-lang", &mut self.lang, &items));
            let l = lang_at(self.lang);
            widgets::group(ui, "Rechtschreibung (Hunspell)", |ui| {
                let n = lang::imported_count(l);
                if matches!(l, Lang::De | Lang::En) {
                    widgets::hint(ui, "Eingebaut: vollständiges Wörterbuch. Ein importiertes Wörterbuch ergänzt es.");
                } else {
                    widgets::hint(ui, "Eingebaut: nur eine Grundwortliste mit Plausibilitätsprüfung. Mit einem importierten Wörterbuch wird streng geprüft und es gibt Vorschläge.");
                }
                if n == 0 {
                    ui.label("Kein Wörterbuch importiert.");
                } else {
                    ui.label(format!("Importiert: {n} Wortformen."));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Wörterbuch importieren…").clicked() {
                        pick_dict(sh, self.lang);
                    }
                    if ui.add_enabled(n > 0, egui::Button::new("Entfernen")).clicked() {
                        lang::set_imported(l, None);
                        store(sh, DICTS, l.code(), None);
                    }
                });
                widgets::hint(ui, "Wähle erst die .aff-Datei (Regeln), dann die .dic-Datei (Wörter). Eine .dic-Datei allein geht auch. Die Dateien gehören dir; OwnWrite liefert keine fremden Wörterbücher mit.");
            });
            widgets::group(ui, "Thesaurus", |ui| {
                let n = thes::imported_count(l);
                if n == 0 {
                    ui.label("Kein Thesaurus importiert.");
                } else {
                    ui.label(format!("Importiert: {n} Bedeutungsgruppen."));
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Thesaurus importieren…").clicked() {
                        pick_dict(sh, self.lang);
                    }
                    if ui.add_enabled(n > 0, egui::Button::new("Entfernen")).clicked() {
                        thes::set_imported(l, None);
                        store(sh, THES, l.code(), None);
                    }
                });
                widgets::hint(ui, "Wähle die .dat-Datei des Thesaurus (Textformat, erste Zeile Zeichensatz).");
            });
        });
        !matches!(done, widgets::Done::Cancel | widgets::Done::Ok)
    }
}
