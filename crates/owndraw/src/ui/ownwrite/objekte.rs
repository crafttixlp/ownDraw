//! Medien (Audio, Video), eingebettetes Tabellendokument, Literaturaustausch, alte Formularfelder, AutoText-Austausch
//! und verknüpftes Adressbuch: Befehle, Dateiauswahl-Ergebnisse und die zugehörigen Dialoge.

use super::cmd::Cmd;
use super::files::Pick;
use super::widgets::{self, Done};
use super::{Bar, Dialog, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::{FileKind, FileRef};
use owndraw_core::ownwrite::media::{self, MediaKind, MediaOpts};
use owndraw_core::ownwrite::sheet::{self, Sheet};
use owndraw_core::ownwrite::vcard::{self, AddressLink};
use owndraw_core::ownwrite::{autotext, bib, frames, Control, ControlKind, FrameKind, Inline, Source};

/// Wunschbreite eines Dialogs: am Handy ganze Breite.
fn dw(ctx: &egui::Context, w: f32) -> f32 {
    if super::narrow(ctx) {
        4000.0
    } else {
        w
    }
}

/// Größte Mediendatei, die ins Dokument eingebettet wird (darüber wird nur verknüpft).
pub const EMBED_MAX: usize = 30 << 20;

/// Schlüssel der globalen Literaturdatenbank in den Einstellungen.
const GLOBAL_KEY: &str = "writer_global_sources";
/// Schlüssel der eigenen AutoText-Bausteine (siehe Dialog „AutoText“).
const AUTOTEXT_KEY: &str = "writer_autotext";

/// Zwischenstand zwischen Dateidialog und Dialogen.
#[derive(Default)]
pub struct State {
    /// Importierte Quellen, die der offene Dialog „Literaturdatenbank“ übernehmen soll.
    pub src_in: Option<Vec<Source>>,
    /// Der Dialog „Literaturdatenbank“ ist offen (er übernimmt dann Import und liefert Export).
    pub src_dlg: bool,
    /// Quellen, die der nächste Export schreiben soll (sonst die des Dokuments).
    pub src_out: Option<Vec<Source>>,
    /// Dasselbe für die globale Literaturdatenbank.
    pub glob_in: Option<Vec<Source>>,
    pub glob_dlg: bool,
}

// ---------------------------------------------------------------- Befehle

/// Befehle, die das Dokument nicht ändern.
pub fn passive(c: Cmd) -> bool {
    use Cmd::*;
    matches!(c, MediaPlay | MediaPause | MediaStop | BarMedia | SourcesExport | SourcesGlobal | AutoTextExport | AutoTextImport)
}

pub fn checked(w: &Writer, c: Cmd) -> Option<bool> {
    Some(match c {
        Cmd::BarMedia => w.view.bar(Bar::Media),
        Cmd::MediaLoop => media_frame(w).is_some_and(|(_, _, o)| o.repeat),
        _ => return None,
    })
}

pub fn enabled(w: &Writer, c: Cmd) -> Option<bool> {
    use Cmd::*;
    Some(match c {
        MediaPlay | MediaPause | MediaStop => media_frame(w).is_some(),
        MediaLoop | MediaProps => media_frame(w).is_some() && !w.read_only(),
        SheetEdit => sheet_frame(w).is_some(),
        SourcesExport => !w.d.sources.is_empty(),
        AddressRefresh => !w.d.address_links.is_empty(),
        _ => return None,
    })
}

/// Führt einen Befehl dieses Pakets aus; `false`, wenn er nicht hierher gehört.
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, _ctx: &egui::Context) -> bool {
    use Cmd::*;
    match c {
        MediaAudio => pick_media(sh, MediaKind::Audio),
        MediaVideo => pick_media(sh, MediaKind::Video),
        MediaPlay => play(w, sh),
        MediaPause => {
            if let Some((id, ..)) = media_frame(w) {
                if sh.platform.media_inline() {
                    sh.platform.media_pause(&key_of(id));
                } else {
                    sh.toast("Hier läuft das Medium im Programm des Systems – dort lässt es sich anhalten.");
                }
            }
        }
        MediaStop => {
            if let Some((id, ..)) = media_frame(w) {
                if sh.platform.media_inline() {
                    sh.platform.media_stop(&key_of(id));
                } else {
                    sh.toast("Hier läuft das Medium im Programm des Systems – dort lässt es sich beenden.");
                }
            }
        }
        MediaLoop => {
            if let Some((id, _, o)) = media_frame(w) {
                let repeat = !o.repeat;
                set_media_opts(w, sh, id, |o| o.repeat = repeat);
            }
        }
        MediaProps => {
            if let Some(d) = MediaDlg::new(w) {
                w.dlg = Some(Box::new(d));
            }
        }
        BarMedia => w.view.bars[Bar::Media as usize] ^= true,
        InsertSheet => insert_sheet(w, sh),
        SheetEdit => {
            if let Some((id, _)) = sheet_frame(w) {
                w.dlg = Some(Box::new(SheetDlg::new(w, id)));
            }
        }
        SourcesGlobal => w.dlg = Some(Box::new(super::dialogs::insert::GlobalSourcesDlg::new(sh))),
        SourcesImport => sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::SourcesImport), kinds: vec![FileKind::Any] }),
        SourcesExport => sources_export(sh, false, false),
        LegacyText => insert_legacy(w, sh, ControlKind::Text),
        LegacyCheck => insert_legacy(w, sh, ControlKind::Check),
        LegacyDrop => insert_legacy(w, sh, ControlKind::List),
        AutoTextImport => sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::AutoTextImport), kinds: vec![FileKind::Any] }),
        AutoTextExport => {
            if autotext_list(sh).is_empty() {
                sh.toast("Es gibt noch keine eigenen AutoText-Bausteine. Lege sie unter Extras ▸ AutoText an.");
            } else {
                sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::AutoTextExport(false)), name: "AutoText.json".into(), kind: FileKind::Any });
            }
        }
        AddressLink => w.dlg = Some(Box::new(AddressStartDlg)),
        AddressRefresh => {
            let res = refresh_address(w, sh);
            report_refresh(sh, &res);
        }
        _ => return false,
    }
    true
}

/// Meldung nach dem Aktualisieren der Adressbücher.
fn report_refresh(sh: &mut Shared, res: &[Result<usize, String>]) {
    if res.is_empty() {
        sh.toast("Es ist kein Adressbuch verknüpft.");
        return;
    }
    let ok: usize = res.iter().filter_map(|r| r.as_ref().ok()).sum();
    match res.iter().find_map(|r| r.as_ref().err()) {
        Some(e) => sh.toast_for(&format!("Adressbuch nicht aktualisiert: {e}"), 5.0),
        None => sh.toast(&format!("Adressbuch aktualisiert: {ok} Datensätze")),
    }
}

// ---------------------------------------------------------------- Dateiauswahl

/// Ergebnis eines Dateidialogs dieses Pakets.
pub fn apply_pick(w: &mut Writer, sh: &mut Shared, p: Pick, f: &FileRef) -> Result<String, String> {
    let now = sh.now;
    match p {
        Pick::MediaInsert(kind) => insert_media(w, sh, kind, f),
        Pick::SourcesImport => {
            let text = read_text(sh, f)?;
            let list = bib::parse_any(&text);
            if list.is_empty() {
                return Err("In der Datei wurden keine Literaturangaben gefunden (BibTeX oder RIS).".into());
            }
            let n = list.len();
            if w.objekt.src_dlg {
                w.objekt.src_in = Some(list);
                return Ok(format!("{n} Quellen gelesen – sie stehen im Dialog zur Übernahme bereit"));
            }
            let (added, replaced) = w.apply(now, |d| {
                let mut list = list;
                for s in list.iter_mut() {
                    s.id = d.id();
                }
                bib::merge(&mut d.sources, list)
            });
            Ok(format!("Literatur importiert: {added} neu, {replaced} ersetzt"))
        }
        Pick::SourcesExport(ris) => {
            let list = w.objekt.src_out.take().unwrap_or_else(|| w.d.sources.clone());
            write_sources(sh, f, &list, ris)
        }
        Pick::GlobalSourcesImport => {
            let list = bib::parse_any(&read_text(sh, f)?);
            if list.is_empty() {
                return Err("In der Datei wurden keine Literaturangaben gefunden (BibTeX oder RIS).".into());
            }
            let n = list.len();
            if w.objekt.glob_dlg {
                w.objekt.glob_in = Some(list);
                return Ok(format!("{n} Quellen gelesen – sie stehen im Dialog zur Übernahme bereit"));
            }
            let mut g = global_sources(sh);
            let (added, replaced) = bib::merge(&mut g, list);
            save_global_sources(sh, &g)?;
            Ok(format!("Globale Literaturdatenbank: {added} neu, {replaced} ersetzt"))
        }
        Pick::GlobalSourcesExport(ris) => {
            let list = global_sources(sh);
            write_sources(sh, f, &list, ris)
        }
        Pick::AutoTextImport => {
            let bytes = sh.platform.read(f).map_err(|e| e.to_string())?;
            let name = f.display_name();
            let list = if name.to_lowercase().ends_with(".docx") || bytes.starts_with(b"PK") { autotext::from_docx(&bytes, &name)? } else { autotext::from_json(&owndraw_core::ownwrite::io::text::decode_text(&bytes))? };
            if list.is_empty() {
                return Err("Die Datei enthält keine Bausteine.".into());
            }
            let mut own = autotext_list(sh);
            let (added, replaced) = autotext::merge(&mut own, list);
            save_autotext(sh, &own)?;
            Ok(format!("AutoText importiert: {added} neu, {replaced} ersetzt"))
        }
        Pick::AutoTextExport(docx) => {
            let own = autotext_list(sh);
            let name = f.display_name().to_lowercase();
            let data = if docx || name.ends_with(".docx") { autotext::to_docx(&own)? } else { autotext::to_json(&own).into_bytes() };
            sh.platform.write_atomic(f, &data).map_err(|e| e.to_string())?;
            Ok(format!("{} Bausteine gespeichert", own.len()))
        }
        Pick::AddressFile | Pick::AddressFolder => {
            let folder = p == Pick::AddressFolder;
            let d = AddressMapDlg::new(w, sh, f, folder)?;
            w.dlg = Some(Box::new(d));
            Ok("Adressbuch gelesen – ordne die Felder zu".into())
        }
        _ => Err("Unbekannte Auswahl".into()),
    }
}

fn read_text(sh: &Shared, f: &FileRef) -> Result<String, String> {
    let b = sh.platform.read(f).map_err(|e| e.to_string())?;
    Ok(owndraw_core::ownwrite::io::text::decode_text(&b))
}

fn write_sources(sh: &Shared, f: &FileRef, list: &[Source], ris: bool) -> Result<String, String> {
    if list.is_empty() {
        return Err("Es gibt keine Quellen zum Exportieren.".into());
    }
    let ris = ris || f.display_name().to_lowercase().ends_with(".ris");
    let text = if ris { bib::to_ris(list) } else { bib::to_bibtex(list) };
    sh.platform.write_atomic(f, text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(format!("{} Quellen gespeichert ({})", list.len(), if ris { "RIS" } else { "BibTeX" }))
}

/// Speichern-Dialog für Literatur (`global`: aus der globalen Datenbank).
pub fn sources_export(sh: &mut Shared, global: bool, ris: bool) {
    let name = if ris { "Literatur.ris" } else { "Literatur.bib" };
    let p = if global { Pick::GlobalSourcesExport(ris) } else { Pick::SourcesExport(ris) };
    sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(p), name: name.into(), kind: FileKind::Any });
}

// ---------------------------------------------------------------- Globale Literaturdatenbank, AutoText

/// Globale Literaturdatenbank aus den Einstellungen.
pub fn global_sources(sh: &Shared) -> Vec<Source> {
    sh.settings.extra.get(GLOBAL_KEY).and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default()
}

/// Speichert die globale Literaturdatenbank dauerhaft.
pub fn save_global_sources(sh: &mut Shared, list: &[Source]) -> Result<(), String> {
    sh.settings.extra.insert(GLOBAL_KEY.into(), serde_json::to_value(list).unwrap_or_default());
    sh.settings.save(&*sh.platform).map_err(|e| e.to_string())
}

/// Eigene AutoText-Bausteine aus den Einstellungen.
pub fn autotext_list(sh: &Shared) -> Vec<autotext::AtEntry> {
    let Some(a) = sh.settings.extra.get(AUTOTEXT_KEY).and_then(|v| v.as_array()) else { return Vec::new() };
    a.iter().filter_map(|e| serde_json::from_value::<autotext::AtEntry>(e.clone()).ok()).collect()
}

fn save_autotext(sh: &mut Shared, list: &[autotext::AtEntry]) -> Result<(), String> {
    sh.settings.extra.insert(AUTOTEXT_KEY.into(), serde_json::to_value(list).unwrap_or_default());
    sh.settings.save(&*sh.platform).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- Medien

fn key_of(id: u32) -> String {
    format!("m{id}")
}

/// Das ausgewählte Medium: (Nummer, Art, Eigenschaften).
fn media_frame(w: &Writer) -> Option<(u32, MediaKind, MediaOpts)> {
    let id = w.sel_frame()?;
    match &w.d.frames.get(&id)?.kind {
        FrameKind::Media { kind, opts, .. } => Some((id, *kind, opts.clone())),
        _ => None,
    }
}

fn sheet_frame(w: &Writer) -> Option<(u32, Sheet)> {
    let id = w.sel_frame()?;
    match &w.d.frames.get(&id)?.kind {
        FrameKind::Sheet { sheet } => Some((id, sheet.clone())),
        _ => None,
    }
}

fn pick_media(sh: &mut Shared, kind: MediaKind) {
    sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::MediaInsert(kind)), kinds: vec![FileKind::Any] });
}

/// Fügt die Mediendatei ein: bis [`EMBED_MAX`] eingebettet, größere nur verknüpft.
pub fn insert_media(w: &mut Writer, sh: &mut Shared, kind: MediaKind, f: &FileRef) -> Result<String, String> {
    if w.read_only() {
        return Err("Das Dokument ist schreibgeschützt".into());
    }
    let bytes = sh.platform.read(f).map_err(|e| e.to_string())?;
    if bytes.is_empty() {
        return Err("Die Datei ist leer.".into());
    }
    let name = f.display_name();
    let kind = media::kind_of(&name).or_else(|| media::sniff_kind(&bytes)).unwrap_or(kind);
    let embed = bytes.len() <= EMBED_MAX;
    let ext = media::ext_of_name(&name);
    let (file, src) = if embed { (w.doc.images.add(bytes.clone(), &ext), String::new()) } else { (String::new(), f.to_key()) };
    let fr = media::frame(kind, &file, &src, &name, Some(&bytes));
    let at = w.sel().1;
    let id = w.apply(sh.now, |d| frames::insert_frame(d, at, fr));
    if id == 0 {
        return Err("Hier lässt sich kein Medium einfügen.".into());
    }
    w.select_frame(id);
    w.view.bars[Bar::Media as usize] = true;
    Ok(format!("{} eingefügt{}", kind.label(), if embed { "" } else { " (verknüpft, die Datei ist größer als 30 MB)" }))
}

/// Inhalt und Angaben des Mediums `id` für die Wiedergabe.
fn media_data(w: &Writer, sh: &Shared, id: u32) -> Result<(Vec<u8>, String, String, bool, MediaOpts), String> {
    let Some(FrameKind::Media { kind, file, src, name, mime, opts, .. }) = w.d.frames.get(&id).map(|f| &f.kind) else { return Err("Kein Medium ausgewählt".into()) };
    let bytes = if !file.is_empty() {
        w.doc.images.files.get(file).cloned().ok_or_else(|| "Die Mediendatei fehlt im Dokument.".to_string())?
    } else {
        let r = FileRef::from_key(src).or_else(|| if src.is_empty() { None } else { Some(FileRef::Path(src.into())) }).ok_or_else(|| "Die Verknüpfung ist ungültig.".to_string())?;
        sh.platform.read(&r).map_err(|e| format!("Die verknüpfte Datei ist nicht erreichbar: {e}"))?
    };
    Ok((bytes, name.clone(), mime.clone(), *kind == MediaKind::Video, opts.clone()))
}

/// Spielt das ausgewählte Medium ab (oder setzt es nach „Pause“ fort).
pub fn play(w: &mut Writer, sh: &mut Shared) {
    let Some((id, ..)) = media_frame(w) else {
        sh.toast("Wähle zuerst ein Audio oder Video aus.");
        return;
    };
    let key = key_of(id);
    if sh.platform.media_inline() && sh.platform.media_status(&key).is_some_and(|s| !s.playing && s.pos > 0.0) {
        let o = media_frame(w).map(|m| m.2).unwrap_or_default();
        sh.platform.media_config(&key, o.volume, o.repeat);
    }
    match media_data(w, sh, id) {
        Ok((bytes, name, mime, video, o)) => match sh.platform.media_play(&key, &name, &mime, &bytes, video, o.volume, o.repeat) {
            Ok(()) => {
                if !sh.platform.media_inline() {
                    sh.toast("Das Medium wird im Programm des Systems geöffnet.");
                }
            }
            Err(e) => sh.toast_for(&e, 4.0),
        },
        Err(e) => sh.toast_for(&e, 4.0),
    }
}

/// Wiedergabeleiste im Dokument: erscheint, solange ein Audio oder Video ausgewählt ist und die Plattform die
/// Wiedergabe selbst steuert (Browser, Desktop mit mpv/ffplay, Android). Abspielen/Pause, Stopp, Position (mit
/// Springen), Lautstärke und Wiederholen. Zeigt die Plattform bei Videos kein Bild (Android: nur Ton), gibt es
/// zusätzlich „Vollbild“ im Wiedergabeprogramm des Systems.
pub fn media_panel(w: &mut Writer, ctx: &egui::Context, sh: &mut Shared, avail: egui::Rect) {
    let Some((id, kind, opts)) = media_frame(w) else { return };
    if !sh.platform.media_inline() {
        return;
    }
    let key = key_of(id);
    let st = sh.platform.media_status(&key);
    let playing = st.is_some_and(|s| s.playing);
    let (mut pos, dur) = st.map(|s| (s.pos, s.dur)).unwrap_or((0.0, 0.0));
    let dur = if dur > 0.0 { dur } else { w.d.frames.get(&id).and_then(|f| if let FrameKind::Media { dur, .. } = &f.kind { Some(*dur) } else { None }).unwrap_or(0.0) };
    let (mut act_play, mut act_pause, mut act_stop, mut seek, mut vol_live, mut vol_done, mut rep) = (false, false, false, None, None, None, None);
    let sound_only = kind == MediaKind::Video && !sh.platform.media_video_inline();
    let mut act_full = false;
    let ro = w.read_only();
    egui::Area::new(egui::Id::new("w-media-panel")).order(egui::Order::Foreground).fixed_pos(egui::pos2(avail.center().x - 260.0, avail.max.y - 64.0)).constrain(true).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(kind.label()).strong());
                if sound_only {
                    ui.label(egui::RichText::new("(nur Ton)").weak()).on_hover_text("Hier läuft nur der Ton des Videos. Das Bild zeigt „Vollbild“ im Wiedergabeprogramm des Systems.");
                    if ui.button("Vollbild").on_hover_text("Video mit Bild im Wiedergabeprogramm des Systems öffnen").clicked() {
                        act_full = true;
                    }
                }
                if playing {
                    if ui.button("Pause").on_hover_text("Wiedergabe anhalten").clicked() {
                        act_pause = true;
                    }
                } else if ui.button("Abspielen").on_hover_text("Abspielen bzw. fortsetzen").clicked() {
                    act_play = true;
                }
                if ui.add_enabled(st.is_some(), egui::Button::new("Stopp")).on_hover_text("Wiedergabe beenden").clicked() {
                    act_stop = true;
                }
                ui.label(format!("{} / {}", media::time_text(pos), if dur > 0.0 { media::time_text(dur) } else { "–".into() }));
                if dur > 0.0 {
                    let r = ui.add_enabled(st.is_some(), egui::Slider::new(&mut pos, 0.0..=dur).show_value(false).clamping(egui::SliderClamping::Never)).on_hover_text("Position – ziehen oder klicken zum Springen");
                    if r.drag_stopped() || (r.changed() && !r.dragged()) {
                        seek = Some(pos.clamp(0.0, dur));
                    }
                }
                ui.label("Lautstärke");
                let mut v = opts.volume;
                let r = ui.add_enabled(!ro, egui::Slider::new(&mut v, 0.0..=1.0).show_value(false).clamping(egui::SliderClamping::Never));
                if r.changed() {
                    vol_live = Some(v.clamp(0.0, 1.0));
                }
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    vol_done = Some(v.clamp(0.0, 1.0));
                }
                let mut l = opts.repeat;
                if ui.add_enabled(!ro, egui::Checkbox::new(&mut l, "Wiederholen")).changed() {
                    rep = Some(l);
                }
            });
        });
    });
    if act_play {
        play(w, sh);
    }
    if act_pause {
        sh.platform.media_pause(&key);
    }
    if act_full {
        sh.platform.media_pause(&key);
        match media_data(w, sh, id).and_then(|(bytes, name, ..)| sh.platform.media_open_system(&name, &bytes)) {
            Ok(()) => sh.toast("Das Video wird im Programm des Systems geöffnet."),
            Err(e) => sh.toast_for(&e, 4.0),
        }
    }
    if act_stop {
        sh.platform.media_stop(&key);
    }
    if let Some(p) = seek {
        sh.platform.media_seek(&key, p);
    }
    if let Some(v) = vol_live {
        sh.platform.media_config(&key, v, opts.repeat);
    }
    if let Some(v) = vol_done {
        set_media_opts(w, sh, id, |o| o.volume = v);
    }
    if let Some(l) = rep {
        set_media_opts(w, sh, id, |o| o.repeat = l);
    }
    if st.is_some() {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// Doppelklick auf ein Medium: abspielen.
pub fn open_media(w: &mut Writer, sh: &mut Shared) {
    play(w, sh);
}

fn set_media_opts(w: &mut Writer, sh: &mut Shared, id: u32, f: impl FnOnce(&mut MediaOpts)) {
    let mut now_opts = None;
    w.apply(sh.now, |d| {
        if let Some(FrameKind::Media { opts, .. }) = d.frames.get_mut(&id).map(|fr| &mut fr.kind) {
            f(opts);
            now_opts = Some(opts.clone());
        }
    });
    if let Some(o) = now_opts {
        sh.platform.media_config(&key_of(id), o.volume, o.repeat);
    }
}

/// Dialog „Medieneigenschaften“.
pub struct MediaDlg {
    id: u32,
    name: String,
    opts: MediaOpts,
    kind: MediaKind,
    info: String,
}

impl MediaDlg {
    pub fn new(w: &Writer) -> Option<MediaDlg> {
        let (id, kind, opts) = media_frame(w)?;
        let fr = w.d.frames.get(&id)?;
        let FrameKind::Media { file, src, name, mime, dur, .. } = &fr.kind else { return None };
        let size = w.doc.images.files.get(file).map(|b| b.len()).unwrap_or(0);
        let place = if file.is_empty() { format!("verknüpft mit {src}") } else { format!("eingebettet ({:.1} MB)", size as f64 / 1_048_576.0) };
        let dur = if *dur > 0.0 { format!(", Dauer {}", media::time_text(*dur)) } else { String::new() };
        Some(MediaDlg { id, name: name.clone(), opts, kind, info: format!("{}, {mime}, {place}{dur}", kind.label()) })
    }
}

impl Dialog for MediaDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-media-props", "Medieneigenschaften").width(dw(ctx, 520.0)).show(ctx, |ui| {
            widgets::group(ui, "Medium", |ui| {
                widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.name, "Name des Mediums"));
                widgets::hint(ui, &self.info);
            });
            widgets::group(ui, "Wiedergabe", |ui| {
                widgets::check(ui, &mut self.opts.repeat, "Wiederholen");
                widgets::check(ui, &mut self.opts.autoplay, "Beim Öffnen der Webseite automatisch abspielen");
                widgets::check(ui, &mut self.opts.controls, "Bedienleiste in der Webseite zeigen");
                widgets::row(ui, "Lautstärke", |ui| {
                    ui.add(egui::Slider::new(&mut self.opts.volume, 0.0..=1.0).clamping(egui::SliderClamping::Never).custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                });
                let hint = if self.kind == MediaKind::Video { "Das Video läuft im Browser, am Desktop in mpv oder ffplay (falls installiert), jeweils gesteuert über die Wiedergabeleiste im Dokument, sonst im Wiedergabeprogramm des Systems. Unter Android spielt die Leiste nur den Ton; „Vollbild“ zeigt das Bild im Wiedergabeprogramm des Systems. In HTML-, ODT- und Word-Dateien bleibt es als Medium erhalten." } else { "Das Audio läuft im Browser und unter Android direkt in OwnWrite, am Desktop in mpv oder ffplay (falls installiert), jeweils gesteuert über die Wiedergabeleiste im Dokument, sonst im Wiedergabeprogramm des Systems. In HTML-, ODT- und Word-Dateien bleibt es als Medium erhalten." };
                widgets::hint(ui, hint);
            });
        });
        match r {
            Done::Ok => {
                let (id, name, mut o) = (self.id, self.name.trim().to_string(), self.opts.clone());
                o.volume = o.volume.clamp(0.0, 1.0);
                w.apply(sh.now, |d| {
                    if let Some(fr) = d.frames.get_mut(&id) {
                        if let FrameKind::Media { name: n, opts, .. } = &mut fr.kind {
                            if !name.is_empty() {
                                *n = name.clone();
                                fr.alt = name;
                            }
                            *opts = o.clone();
                        }
                    }
                });
                sh.platform.media_config(&key_of(id), o.volume, o.repeat);
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Tabellendokument

fn insert_sheet(w: &mut Writer, sh: &mut Shared) {
    let s = Sheet::sample();
    let (fw, fh) = s.natural_size();
    let fr = owndraw_core::ownwrite::Frame { kind: FrameKind::Sheet { sheet: s }, w: fw, h: fh, anchor: owndraw_core::ownwrite::Anchor::AsChar, alt: "Tabellendokument".into(), ..Default::default() };
    let at = w.sel().1;
    let id = w.apply(sh.now, |d| frames::insert_frame(d, at, fr));
    if id != 0 {
        w.select_frame(id);
        sh.toast("Tabellendokument eingefügt – Doppelklick bearbeitet die Zellen.");
    }
}

/// Dialog „Tabellendokument bearbeiten“: Raster mit Formelzeile, Zeilen/Spalten, Zahlenformat.
pub struct SheetDlg {
    id: u32,
    sheet: Sheet,
    sel: (usize, usize),
    tab: usize,
    text: String,
    focus: bool,
}

impl SheetDlg {
    pub fn new(w: &Writer, id: u32) -> SheetDlg {
        let sheet = match w.d.frames.get(&id).map(|f| &f.kind) {
            Some(FrameKind::Sheet { sheet }) => sheet.clone(),
            _ => Sheet::default(),
        };
        SheetDlg { id, text: sheet.to_tsv(), sheet, sel: (0, 0), tab: 0, focus: true }
    }

    fn clamp_sel(&mut self) {
        self.sel.0 = self.sel.0.min(self.sheet.nrows().saturating_sub(1));
        self.sel.1 = self.sel.1.min(self.sheet.ncols().saturating_sub(1));
    }

    fn grid(&mut self, ui: &mut egui::Ui) {
        use crate::style::{c, pal};
        self.clamp_sel();
        let shown = self.sheet.shown();
        let (nr, nc) = (self.sheet.nrows(), self.sheet.ncols());
        let mut pick = None;
        let (mut enter, mut tab) = (false, false);
        egui::ScrollArea::both().id_salt("w-sheet-grid").max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            egui::Grid::new("w-sheet-cells").spacing(egui::vec2(1.0, 1.0)).min_col_width(24.0).show(ui, |ui| {
                ui.label("");
                for col in 0..nc {
                    ui.vertical_centered(|ui| ui.label(egui::RichText::new(sheet::col_name(col)).small().color(c(pal().dim))));
                }
                ui.end_row();
                for r in 0..nr {
                    ui.label(egui::RichText::new((r + 1).to_string()).small().color(c(pal().dim)));
                    for col in 0..nc {
                        let w = self.sheet.col_width(col).clamp(40.0, 220.0);
                        if (r, col) == self.sel {
                            let cell = &mut self.sheet.cells[r][col];
                            let te = egui::TextEdit::singleline(&mut cell.v).desired_width(w).id(egui::Id::new("w-sheet-edit"));
                            let resp = ui.add(te);
                            if self.focus {
                                resp.request_focus();
                                self.focus = false;
                            }
                            if resp.has_focus() {
                                ui.input_mut(|i| {
                                    enter = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                                    tab = i.consume_key(egui::Modifiers::NONE, egui::Key::Tab);
                                });
                            }
                        } else {
                            let t = shown.text.get(r).and_then(|x| x.get(col)).cloned().unwrap_or_default();
                            let err = shown.err.get(r).and_then(|x| x.get(col)).copied().unwrap_or(false);
                            let red = shown.red.get(r).and_then(|x| x.get(col)).copied().unwrap_or(false);
                            let right = shown.right.get(r).and_then(|x| x.get(col)).copied().unwrap_or(false);
                            let bold = self.sheet.cells[r][col].bold;
                            let mut rt = egui::RichText::new(if t.is_empty() { " ".to_string() } else { t });
                            if bold {
                                rt = rt.strong();
                            }
                            if err || red {
                                rt = rt.color(egui::Color32::from_rgb(200, 30, 30));
                            }
                            let lay = if right { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
                            let resp = ui.allocate_ui_with_layout(egui::vec2(w, 22.0), lay, |ui| ui.label(rt)).response;
                            if ui.interact(resp.rect, egui::Id::new(("w-sheet-cell", r, col)), egui::Sense::click()).clicked() {
                                pick = Some((r, col));
                            }
                        }
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(p) = pick {
            self.sel = p;
            self.focus = true;
        }
        if enter {
            self.sel.0 = (self.sel.0 + 1).min(nr - 1);
            self.focus = true;
        }
        if tab {
            if self.sel.1 + 1 < nc {
                self.sel.1 += 1;
            } else if self.sel.0 + 1 < nr {
                self.sel = (self.sel.0 + 1, 0);
            }
            self.focus = true;
        }
    }
}

impl Dialog for SheetDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        self.clamp_sel();
        let r = widgets::Dlg::new("w-sheet", "Tabellendokument").width(dw(ctx, 760.0)).enter_ok(false).show(ctx, |ui| {
            widgets::tabs(ui, &mut self.tab, &["Tabelle", "Als Text"]);
            if self.tab == 1 {
                widgets::group(ui, "Inhalt als Text (Zellen durch Tabulator getrennt)", |ui| {
                    widgets::text_multi(ui, &mut self.text, "Zeilen mit Zellen durch Tabulator oder Semikolon", 10);
                    ui.horizontal(|ui| {
                        if crate::style::outline_btn(ui, "Übernehmen", 30.0).clicked() {
                            let keep = (self.sheet.headers, self.sheet.grid, self.sheet.head_row);
                            self.sheet = Sheet::from_tsv(&self.text);
                            (self.sheet.headers, self.sheet.grid, self.sheet.head_row) = keep;
                            self.sel = (0, 0);
                        }
                        if crate::style::outline_btn(ui, "Angezeigte Werte kopieren", 30.0).clicked() {
                            ui.ctx().copy_text(self.sheet.to_tsv());
                        }
                    });
                    widgets::hint(ui, "Der Text enthält die eingegebenen Werte und Formeln; „Angezeigte Werte kopieren“ liefert die berechneten Werte für andere Programme.");
                });
                return;
            }
            let (row, col) = self.sel;
            widgets::group(ui, "Zelle", |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(format!("{}{}", sheet::col_name(col), row + 1)).strong());
                    if let Some(cell) = self.sheet.cells.get_mut(row).and_then(|r| r.get_mut(col)) {
                        let cur = cell.fmt.clone();
                        let mut cat = cur.cat;
                        let items: Vec<(owndraw_core::ownwrite::numfmt::NumCat, &str)> = owndraw_core::ownwrite::numfmt::NumCat::ALLE.iter().map(|c| (*c, c.name())).collect();
                        if widgets::combo(ui, "w-sheet-fmt", &mut cat, &items) && cat != cur.cat {
                            cell.fmt = owndraw_core::ownwrite::numfmt::NumFmt::build(cat, if cat == owndraw_core::ownwrite::numfmt::NumCat::Zahl || cat == owndraw_core::ownwrite::numfmt::NumCat::Waehrung { 2 } else { cur.dec }, cur.thousands, cur.neg_red, &cur.currency);
                        }
                        widgets::check(ui, &mut cell.bold, "Fett");
                    }
                });
                widgets::hint(ui, "Eingabe direkt in der Zelle. Formeln beginnen mit „=“, zum Beispiel =SUMME(D2:D4) oder =B2*C2. Enter geht eine Zeile weiter, Tab eine Zelle nach rechts.");
            });
            self.grid(ui);
            let mut ch = false;
            widgets::group(ui, "Zeilen und Spalten", |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (nr, nc) = (self.sheet.nrows(), self.sheet.ncols());
                    if crate::style::outline_btn(ui, "Zeile oberhalb", 28.0).clicked() && nr < sheet::MAX_ROWS {
                        self.sheet.insert_row(row, false);
                        ch = true;
                    }
                    if crate::style::outline_btn(ui, "Zeile unterhalb", 28.0).clicked() && nr < sheet::MAX_ROWS {
                        self.sheet.insert_row(row, true);
                        self.sel.0 += 1;
                        ch = true;
                    }
                    if crate::style::outline_btn(ui, "Zeile löschen", 28.0).clicked() && nr > 1 {
                        self.sheet.delete_row(row);
                        ch = true;
                    }
                    if crate::style::outline_btn(ui, "Spalte links", 28.0).clicked() && nc < sheet::MAX_COLS {
                        self.sheet.insert_col(col, false);
                        ch = true;
                    }
                    if crate::style::outline_btn(ui, "Spalte rechts", 28.0).clicked() && nc < sheet::MAX_COLS {
                        self.sheet.insert_col(col, true);
                        self.sel.1 += 1;
                        ch = true;
                    }
                    if crate::style::outline_btn(ui, "Spalte löschen", 28.0).clicked() && nc > 1 {
                        self.sheet.delete_col(col);
                        ch = true;
                    }
                });
                widgets::row(ui, "Spaltenbreite", |ui| {
                    let mut wd = self.sheet.col_width(col);
                    if widgets::num(ui, &mut wd, 8.0..=800.0, 4.0, 0, " pt").changed() {
                        self.sheet.set_col_width(col, wd);
                    }
                });
                widgets::row(ui, "Zeilenhöhe", |ui| {
                    widgets::num(ui, &mut self.sheet.row_h, 6.0..=400.0, 1.0, 0, " pt");
                });
                ui.horizontal_wrapped(|ui| {
                    widgets::check(ui, &mut self.sheet.headers, "Spalten- und Zeilenköpfe");
                    widgets::check(ui, &mut self.sheet.grid, "Gitternetz");
                    widgets::check(ui, &mut self.sheet.head_row, "Erste Zeile als Überschrift");
                });
            });
            if ch {
                self.clamp_sel();
                self.focus = true;
            }
        });
        match r {
            Done::Ok => {
                let (id, mut s) = (self.id, self.sheet.clone());
                s.normalize();
                let (nw, nh) = s.natural_size();
                w.apply(sh.now, |d| {
                    if let Some(fr) = d.frames.get_mut(&id) {
                        let cols_changed = match &fr.kind {
                            FrameKind::Sheet { sheet } => sheet.ncols() != s.ncols() || sheet.headers != s.headers,
                            _ => false,
                        };
                        fr.kind = FrameKind::Sheet { sheet: s };
                        if cols_changed {
                            fr.w = nw;
                        }
                        fr.h = nh;
                    }
                });
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

// ---------------------------------------------------------------- Alte Formularfelder

/// Fügt ein altes Word-Formularfeld ein (FORMTEXT, FORMCHECKBOX, FORMDROPDOWN); es bleibt auch im Word-Format ein
/// solches Feld.
fn insert_legacy(w: &mut Writer, sh: &mut Shared, kind: ControlKind) {
    let n = w.d.reading_order().len();
    let mut ctl = Control { kind, name: format!("Feld{}", n + 1), legacy: true, ..Control::default() };
    match kind {
        ControlKind::Check => {
            ctl.label = "Kontrollkästchen".into();
            ctl.value = "0".into();
            ctl.init = "0".into();
        }
        ControlKind::List => {
            ctl.items = vec!["Eintrag 1".to_string(), "Eintrag 2".into(), "Eintrag 3".into()];
            ctl.value = "Eintrag 1".into();
            ctl.init = ctl.value.clone();
            ctl.w = 110.0;
        }
        _ => ctl.w = 120.0,
    }
    w.insert_inline(Inline::Control(ctl), sh.now);
}

// ---------------------------------------------------------------- Adressbuch

/// Neue Datenquellen-Zuordnung aus den gelesenen Karten.
fn cards_of(sh: &Shared, key: &str, folder: bool) -> Result<Vec<vcard::Card>, String> {
    let f = FileRef::from_key(key).ok_or_else(|| "Die Verknüpfung ist ungültig.".to_string())?;
    let mut files: Vec<(String, String)> = Vec::new();
    if folder {
        let list = sh.platform.list_dir(&f).map_err(|e| e.to_string())?;
        for x in list.into_iter().filter(|x| x.display_name().to_lowercase().ends_with(".vcf")) {
            if let Ok(b) = sh.platform.read(&x) {
                files.push((x.display_name(), owndraw_core::ownwrite::io::text::decode_text(&b)));
            }
        }
        if files.is_empty() {
            return Err("Im Ordner liegen keine .vcf-Dateien.".into());
        }
    } else {
        let b = sh.platform.read(&f).map_err(|e| format!("{}: {e}", f.display_name()))?;
        files.push((f.display_name(), owndraw_core::ownwrite::io::text::decode_text(&b)));
    }
    let cards = vcard::parse_all(&files);
    if cards.is_empty() {
        return Err("Es wurden keine Adressen gefunden.".into());
    }
    Ok(cards)
}

/// Liest alle verknüpften Adressbücher neu ein; je Verknüpfung: Anzahl der Datensätze oder Fehler.
pub fn refresh_address(w: &mut Writer, sh: &mut Shared) -> Vec<Result<usize, String>> {
    let links = w.d.address_links.clone();
    let mut out = Vec::new();
    let mut changes: Vec<(AddressLink, owndraw_core::ownwrite::MergeData)> = Vec::new();
    for l in links {
        match cards_of(sh, &l.key, l.folder) {
            Ok(cards) => {
                let data = vcard::build(&cards, &l.map);
                out.push(Ok(data.rows.len()));
                changes.push((l, data));
            }
            Err(e) => out.push(Err(format!("{}: {e}", l.name))),
        }
    }
    if !changes.is_empty() {
        w.apply(sh.now, |d| {
            for (l, data) in changes {
                vcard::apply_link(d, &l, data);
            }
            owndraw_core::ownwrite::forms::sync_bound(d);
        });
    }
    out
}

/// Erster Schritt: Datei oder Ordner wählen.
pub struct AddressStartDlg;

impl Dialog for AddressStartDlg {
    fn show(&mut self, ctx: &egui::Context, _w: &mut Writer, sh: &mut Shared) -> bool {
        let mut next = None;
        let r = widgets::Dlg::new("w-addr-start", "Adressbuch verknüpfen").width(dw(ctx, 500.0)).ok("").cancel("Abbrechen").show(ctx, |ui| {
            widgets::hint(ui, "Das Dokument merkt sich den Ort des Adressbuchs. Mit „Adressbuch aktualisieren“ (oder „Verknüpfungen aktualisieren“) werden die Adressen jederzeit neu eingelesen.");
            ui.horizontal_wrapped(|ui| {
                if crate::style::primary_btn(ui, "vCard-Datei wählen …", 34.0).clicked() {
                    next = Some(false);
                }
                if crate::style::outline_btn(ui, "Ordner mit vCard-Dateien wählen …", 34.0).clicked() {
                    next = Some(true);
                }
            });
            widgets::hint(ui, "Ordner lassen sich nur auslesen, wenn das Gerät es erlaubt (Computer ja, Handy und Browser nur einzelne Dateien).");
        });
        match next {
            Some(false) => {
                sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::AddressFile), kinds: vec![FileKind::Any] });
                false
            }
            Some(true) => {
                sh.reqs.push(Req::PickFolder { purpose: PickPurpose::Writer(Pick::AddressFolder) });
                false
            }
            None => r == Done::Open,
        }
    }
}

/// Zweiter Schritt: Felder den Spalten der Datenquelle zuordnen.
pub struct AddressMapDlg {
    key: String,
    folder: bool,
    name: String,
    cards: Vec<vcard::Card>,
    /// Je Eigenschaft: (verwenden, Spaltenname).
    rows: Vec<(bool, String)>,
}

impl AddressMapDlg {
    pub fn new(w: &Writer, sh: &Shared, f: &FileRef, folder: bool) -> Result<AddressMapDlg, String> {
        let key = f.to_key();
        let cards = cards_of(sh, &key, folder)?;
        let old = w.d.address_links.iter().find(|l| l.key == key);
        let def = vcard::default_map();
        let rows = vcard::PROPS
            .iter()
            .map(|(id, _, col)| match old.and_then(|l| l.map.iter().find(|(_, p)| p == id)).or_else(|| if old.is_some() { None } else { def.iter().find(|(_, p)| p == id) }) {
                Some((c, _)) => (true, c.clone()),
                None => (false, (*col).to_string()),
            })
            .collect();
        let name = old.map(|l| l.name.clone()).unwrap_or_else(|| {
            let n = f.display_name();
            match n.rsplit_once('.') {
                Some((a, _)) if !a.is_empty() && !folder => a.to_string(),
                _ => n,
            }
        });
        Ok(AddressMapDlg { key, folder, name, cards, rows })
    }

    fn map(&self) -> Vec<(String, String)> {
        self.rows.iter().zip(vcard::PROPS.iter()).filter(|((on, c), _)| *on && !c.trim().is_empty()).map(|((_, c), p)| (c.trim().to_string(), p.0.to_string())).collect()
    }
}

impl Dialog for AddressMapDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let map = self.map();
        let ok = !map.is_empty() && !self.name.trim().is_empty();
        let r = widgets::Dlg::new("w-addr-map", "Adressbuch verknüpfen: Felder zuordnen").width(dw(ctx, 620.0)).ok("Verknüpfen").ok_enabled(ok).enter_ok(false).show(ctx, |ui| {
            widgets::hint(ui, &format!("{} Adressen gefunden. Wähle, welche Angaben als Felder der Datenquelle (Spalten) verfügbar sein sollen und wie die Spalten heißen.", self.cards.len()));
            widgets::group(ui, "Datenquelle", |ui| {
                widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.name, "Name der Datenquelle"));
            });
            widgets::group(ui, "Felder", |ui| {
                for ((on, col), (id, label, _)) in self.rows.iter_mut().zip(vcard::PROPS.iter()) {
                    let sample = self.cards.iter().map(|c| c.get(id)).find(|v| !v.is_empty()).unwrap_or("");
                    ui.horizontal(|ui| {
                        widgets::check(ui, on, label);
                        ui.add_enabled_ui(*on, |ui| {
                            widgets::text(ui, col, "Spaltenname");
                        });
                        if !sample.is_empty() {
                            ui.label(egui::RichText::new(sample.chars().take(28).collect::<String>()).small().color(crate::style::c(crate::style::pal().dim)));
                        }
                    });
                }
            });
        });
        match r {
            Done::Ok => {
                let link = AddressLink { name: self.name.trim().to_string(), key: self.key.clone(), folder: self.folder, map };
                let data = vcard::build(&self.cards, &link.map);
                if data.head.is_empty() {
                    sh.toast("Keine Spalten gewählt.");
                    return true;
                }
                let n = w.apply(sh.now, |d| vcard::apply_link(d, &link, data));
                sh.toast(&format!("Adressbuch verknüpft: {n} Datensätze"));
                false
            }
            Done::Cancel => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writer() -> Writer {
        Writer::open(super::super::demo::sample(true), None)
    }

    #[test]
    fn schluessel_der_wiedergabe_ist_eindeutig() {
        assert_ne!(key_of(1), key_of(2));
        assert_eq!(key_of(7), "m7");
    }

    #[test]
    fn befehle_ohne_auswahl_sind_gesperrt() {
        let w = writer();
        for c in [Cmd::MediaPlay, Cmd::MediaPause, Cmd::MediaStop, Cmd::MediaLoop, Cmd::MediaProps, Cmd::SheetEdit] {
            assert_eq!(enabled(&w, c), Some(false), "{c:?}");
        }
        assert_eq!(enabled(&w, Cmd::AddressRefresh), Some(false));
        assert!(media_frame(&w).is_none() && sheet_frame(&w).is_none());
    }

    #[test]
    fn alte_formularfelder_werden_eingefuegt() {
        let mut w = writer();
        let mut sh_app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(tempfile::tempdir().unwrap().keep())), crate::settings::Settings::default(), None);
        for k in [ControlKind::Text, ControlKind::Check, ControlKind::List] {
            insert_legacy(&mut w, &mut sh_app.sh, k);
        }
        let n = owndraw_core::ownwrite::forms::controls(&w.d).iter().filter(|f| f.ctl.legacy).count();
        assert_eq!(n, 3);
    }
}
