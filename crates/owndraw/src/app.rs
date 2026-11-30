//! Hauptfenster: Bildschirmwechsel (Start, Editor, Einstellungen), Dokumente öffnen/anlegen, Dialog-Ergebnisse,
//! Hinweise (Toast) und das Anwenden der Einstellungen. Alle Plattform-Zugriffe laufen über `Platform`.

use crate::layout::Env;
use crate::autosave::{AutosaveStatus, SaveFormat};
use crate::platform::{FileKind, FileRef, Platform, PlatformEvent, Tag};
use crate::recent::{Recent, RecentEntry};
use crate::session::{self, NewParams};
use crate::settings::{SaveChoice, Settings};
use crate::style::{self, c, Icons};
use crate::ui::dialogs::{self, Dialog, Outcome};
use crate::ui::editor::{drop as drops, Editor};
use crate::ui::settings::SettingsAction;
use crate::ui::start::StartState;
use crate::ui::ownwrite::Writer;
use egui::{Align2, Color32, CornerRadius, Vec2};
use owndraw_core::doc::Document;
use std::collections::HashMap;
use std::path::PathBuf;

/// Wofür ein System-Dialog geöffnet wurde.
#[derive(Clone, Debug, PartialEq)]
pub enum PickPurpose {
    /// Export in ein Format des Kerns (Optionen aus dem Export-Fenster).
    Export(owndraw_core::export::formats::Fmt),
    ExportZip,
    ExportLayer(usize),
    SaveCopy,
    ExportXopp,
    ImportImage,
    /// Textdokument: Datei-Dialoge von OwnWrite (Export, Einfügen, Bilder, Vergleichen …).
    Writer(crate::ui::ownwrite::files::Pick),
    OpenDoc,
    NewDoc,
    /// Standard-Ort der Einstellungen.
    DefaultDir,
    /// Formelsammlung (Index in `formulas::with(|l| l.sets)`) als Datei speichern.
    FormulasExport(usize),
    FormulasImport,
    /// Daten-Export des Kontos (ZIP aus `net::Acct::export`) speichern.
    AccountExport,
}

/// Aufträge der Oberfläche an die Shell (werden am Frameende abgearbeitet).
pub enum Req {
    /// Zurück zum Start (Dokument wird gespeichert).
    Back,
    OpenSettings,
    /// Anleitung & Tipps öffnen (Startseite, Editor-Menü, F1).
    OpenTutorial,
    /// Anleitung & Tipps auf einem Kapitel öffnen (Kennung des Kapitels).
    OpenTutorialChapter(&'static str),
    /// Bearbeiten-Modus der Werkzeugleiste beendet (zurück zu den Einstellungen).
    ToolsEdited,
    NewDialog,
    OpenFile(FileRef),
    RemoveRecent(FileRef),
    PickOpen { purpose: PickPurpose, kinds: Vec<FileKind> },
    PickSave { purpose: PickPurpose, name: String, kind: FileKind },
    /// Ordner wählen (Ergebnis wie bei den Dateidialogen).
    PickFolder { purpose: PickPurpose },
    /// Neues Textdokument mit Inhalt (aus Dokumentvorlage, Umschlag, Etiketten) im Standard-Ort anlegen und öffnen.
    NewText(Box<Document>),
    /// Zu einem anderen offenen Textdokument wechseln (Fenster-Menü, Navigator).
    SwitchDoc(usize),
}

/// Von allen Bildschirmen gemeinsam genutzter Zustand.
pub struct Shared {
    pub platform: Box<dyn Platform>,
    pub settings: Settings,
    pub icons: Icons,
    pub env: Env,
    /// UI-Uhr in Sekunden.
    pub now: f64,
    toast: Option<(String, f64)>,
    pub dialog: Option<Dialog>,
    pub reqs: Vec<Req>,
}

impl Shared {
    pub fn toast(&mut self, s: &str) {
        self.toast_for(s, 2.2);
    }
    pub fn toast_for(&mut self, s: &str, secs: f64) {
        self.toast = Some((s.to_string(), self.now + secs));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    Start,
    Editor,
    /// OwnWrite (Textdokument).
    Writer,
    Settings,
    Tutorial,
}

/// Dateiname ohne verbotene Zeichen.
pub fn safe_file_name(n: &str) -> String {
    let s: String = n.chars().map(|ch| if "\\/:*?\"<>|".contains(ch) { '_' } else { ch }).collect();
    if s.trim().is_empty() {
        "Board".into()
    } else {
        s
    }
}

/// Lädt `settings.json` aus dem Konfigurationsordner (fehlt sie oder ist sie kaputt: Vorgaben).
pub fn load_settings(platform: &dyn Platform) -> Settings {
    Settings::load(platform)
}

pub struct App {
    pub sh: Shared,
    screen: Screen,
    /// Bildschirm vor den Einstellungen.
    back_screen: Screen,
    editor: Option<Editor>,
    writer: Option<Writer>,
    /// Weitere geöffnete Textdokumente; an Stelle `at` steht `None` (das aktive in `writer`).
    others: Vec<Option<Writer>>,
    at: usize,
    start: StartState,
    tutorial: crate::ui::tutorial::TutorialState,
    recent: Recent,
    pending: HashMap<Tag, (PickPurpose, Option<NewParams>)>,
    /// Importiertes Dokument, das auf die Wahl seines Speicherorts wartet (Tag des Speichern-Dialogs).
    pending_docs: HashMap<Tag, Document>,
    /// Geladener Daten-Export des Kontos, wartet auf den Speicherort.
    account_export: Option<Vec<u8>>,
    /// Zeitpunkt des letzten Autosave-Erfolgs, der in „Zuletzt“ eingetragen wurde.
    last_saved: f64,
    /// Zeitpunkt der letzten Prüfung auf fehlende Dateien der Zuletzt-Liste.
    last_missing_check: f64,
    next_tag: Tag,
    applied: Option<Settings>,
    /// Editor wurde nur für den Werkzeug-Bearbeiten-Modus angelegt (leeres Board ohne Datei).
    scratch_editor: bool,
    /// Bearbeiten-Modus wurde aus den Einstellungen gestartet.
    edit_from_settings: bool,
    open_at_start: Option<FileRef>,
    /// Screenshot-Hilfe für die Abnahme (Umgebungsvariablen `OWNDRAW_SCREENSHOT`, `OWNDRAW_DEMO`).
    shot: Option<crate::demo::Shot>,
    demo: Option<String>,
}

impl App {
    pub fn new(platform: Box<dyn Platform>, settings: Settings, open_file: Option<FileRef>) -> App {
        let recent = Recent::load(&platform.config_dir());
        App {
            sh: Shared { platform, settings, icons: Icons::default(), env: Env::new(1000.0, false), now: 0.0, toast: None, dialog: None, reqs: Vec::new() },
            screen: if crate::ui::tutorial::requested_by_url() { Screen::Tutorial } else { Screen::Start },
            back_screen: Screen::Start,
            editor: None,
            writer: None,
            others: Vec::new(),
            at: 0,
            start: StartState::default(),
            tutorial: Default::default(),
            recent,
            pending: HashMap::new(),
            pending_docs: HashMap::new(),
            account_export: None,
            last_saved: -1.0,
            last_missing_check: -100.0,
            next_tag: 1,
            applied: None,
            scratch_editor: false,
            edit_from_settings: false,
            open_at_start: open_file,
            shot: crate::demo::Shot::from_env(),
            demo: std::env::var("OWNDRAW_DEMO").ok().filter(|s| !s.is_empty()),
        }
    }

    /// Migration der alten Ablage (siehe `lib.rs`): übernommene Dateien in die Zuletzt-Liste, Hinweis anzeigen.
    #[cfg_attr(any(target_arch = "wasm32", target_os = "android"), allow(dead_code))]
    pub fn add_migrated(&mut self, files: Vec<PathBuf>) {
        let n = files.len();
        for p in files {
            let f = FileRef::Path(p);
            let (name, pages) = session::read_summary(&*self.sh.platform, &f).unwrap_or_else(|| (f.display_name(), false));
            self.recent.add(RecentEntry { file: f, name, modified_ms: owndraw_core::store::now_ms(), pages, text: false });
        }
        if n > 0 {
            self.sh.toast_for(&format!("{n} Boards aus früheren Versionen übernommen"), 5.0);
        }
    }

    /// Server-Boards (Browser, `srv:<id>`) stehen in der Liste „Am Server“, nicht unter „Zuletzt geöffnet“.
    fn in_recent(f: &FileRef) -> bool {
        !matches!(f, FileRef::Uri(u) if u.starts_with("srv:"))
    }

    fn recent_entry(f: FileRef, e: &Editor) -> RecentEntry {
        RecentEntry { file: f, name: e.name().to_string(), modified_ms: owndraw_core::store::now_ms(), pages: crate::ui::editor::pages::is_pages(&e.board), text: false }
    }

    fn recent_writer(f: FileRef, w: &Writer) -> RecentEntry {
        RecentEntry { file: f, name: w.name().to_string(), modified_ms: owndraw_core::store::now_ms(), pages: true, text: true }
    }

    /// Textdokument öffnen (schließt ein offenes Board/Dokument).
    fn enter_writer(&mut self, ctx: &egui::Context, w: Writer) {
        if self.editor.is_some() {
            self.close_editor(ctx);
        }
        if let Some(f) = w.file().cloned().filter(Self::in_recent) {
            self.recent.add(Self::recent_writer(f, &w));
        }
        // ein schon offenes Textdokument bleibt im Hintergrund erhalten (Fenster-Menü)
        if let Some(mut old) = self.writer.take() {
            old.flush(&mut self.sh);
            if self.others.is_empty() {
                self.others.push(None);
                self.at = 0;
            }
            self.others[self.at] = Some(old);
        }
        self.others.push(None);
        self.at = self.others.len() - 1;
        self.writer = Some(w);
        self.screen = Screen::Writer;
        self.title(ctx);
    }

    /// Textdokument öffnen; gesperrt, wenn der Admin OwnWrite ausgeschaltet hat.
    fn open_writer(&mut self, ctx: &egui::Context, doc: Document, f: Option<FileRef>, save_now: bool) {
        if crate::locks::locked(owndraw_core::features::OFFICE) {
            self.sh.toast_for("OwnWrite wurde vom Administrator ausgeschaltet.", 4.0);
            return;
        }
        let ro = doc.meta.read_only;
        let mut w = Writer::open(doc, f);
        if ro {
            w.autosave.set_read_only(true);
            self.sh.toast_for(session::READ_ONLY_HINT, 7.0);
        }
        // HTML-Dokument: Weblayout; Schreibschutz-Kennwort: nur lesen, bis das Kennwort eingegeben ist
        if w.d.set.web_doc {
            w.view.web = true;
        }
        if !w.d.set.modify_pw.is_empty() {
            w.view.read_only = true;
            self.sh.toast_for("Schreibgeschützt mit Kennwort. Zum Bearbeiten: Datei ▸ Eigenschaften ▸ Sicherheit.", 5.0);
        }
        if save_now {
            w.autosave.mark_changed(self.sh.now);
            w.flush(&mut self.sh);
        }
        self.enter_writer(ctx, w);
    }

    /// Speichert das offene Dokument sofort (Beenden, Pause).
    fn flush_editor(&mut self) {
        if let Some(e) = self.editor.as_mut() {
            e.flush(&mut self.sh);
        }
        if let Some(w) = self.writer.as_mut() {
            w.flush(&mut self.sh);
        }
        for w in self.others.iter_mut().flatten() {
            w.flush(&mut self.sh);
        }
    }

    /// Wechselt zum Textdokument Nummer `n` der Fensterliste.
    fn switch_doc(&mut self, ctx: &egui::Context, n: usize) {
        if n == self.at || n >= self.others.len() || self.writer.is_none() {
            return;
        }
        let Some(next) = self.others[n].take() else { return };
        if let Some(mut cur) = self.writer.take() {
            cur.flush(&mut self.sh);
            self.others[self.at] = Some(cur);
        }
        self.at = n;
        self.writer = Some(next);
        self.screen = Screen::Writer;
        self.title(ctx);
    }

    /// Schließt nur das aktive Textdokument, wenn weitere offen sind; sonst wie `close_editor`.
    fn back(&mut self, ctx: &egui::Context) {
        if self.writer.is_some() && self.others.len() > 1 && self.editor.is_none() {
            if let Some(mut w) = self.writer.take() {
                w.flush(&mut self.sh);
                if let Some(f) = w.file().cloned().filter(Self::in_recent) {
                    self.recent.add(Self::recent_writer(f.clone(), &w));
                    self.start.forget(&f);
                }
            }
            self.others.remove(self.at);
            self.at = self.at.min(self.others.len() - 1);
            self.writer = self.others[self.at].take();
            if self.others.len() == 1 && self.writer.is_some() {
                self.others.clear();
                self.at = 0;
            }
            self.title(ctx);
        } else {
            self.close_editor(ctx);
        }
    }

    fn title(&self, ctx: &egui::Context) {
        let t = match (&self.editor, self.screen) {
            (Some(e), Screen::Editor) => format!("OwnDraw · {}", e.name()),
            (_, Screen::Writer) if self.writer.is_some() => format!("OwnDraw · {}", self.writer.as_ref().map(|w| w.name()).unwrap_or("")),
            _ => "OwnDraw".to_string(),
        };
        // Browser: Seitentitel (das Web-Backend kennt ViewportCommand::Title nicht)
        #[cfg(target_arch = "wasm32")]
        if let Some(d) = web_sys::window().and_then(|w| w.document()) {
            d.set_title(&t);
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(t));
    }

    fn tag(&mut self, purpose: PickPurpose, params: Option<NewParams>) -> Tag {
        let t = self.next_tag;
        self.next_tag += 1;
        self.pending.insert(t, (purpose, params));
        t
    }

    // ---------------------------------------------------------------- Dokumente

    fn default_dir(&self) -> FileRef {
        self.sh.settings.default_dir.as_deref().and_then(FileRef::from_key).unwrap_or_else(|| self.sh.platform.default_dir())
    }

    /// Schließt das offene Dokument (speichert zuerst) und merkt es in „Zuletzt“.
    fn close_editor(&mut self, ctx: &egui::Context) {
        if let Some(mut e) = self.editor.take() {
            e.flush(&mut self.sh);
            // Browser: zwischengespeicherte Bytes eines Server-Boards freigeben (beim Öffnen neu geladen)
            if let Some(FileRef::Uri(u)) = e.file().filter(|f| crate::net::srv_id(f).is_some()) {
                crate::net::with(|n| n.files.remove(u));
            }
            if let Some(f) = e.file().cloned().filter(Self::in_recent) {
                self.recent.add(Self::recent_entry(f.clone(), &e));
                self.start.forget(&f);
            }
        }
        if let Some(mut w) = self.writer.take() {
            w.flush(&mut self.sh);
            if let Some(FileRef::Uri(u)) = w.file().filter(|f| crate::net::srv_id(f).is_some()) {
                crate::net::with(|n| n.files.remove(u));
            }
            if let Some(f) = w.file().cloned().filter(Self::in_recent) {
                self.recent.add(Self::recent_writer(f.clone(), &w));
                self.start.forget(&f);
            }
        }
        for mut w in std::mem::take(&mut self.others).into_iter().flatten() {
            w.flush(&mut self.sh);
            if let Some(f) = w.file().cloned().filter(Self::in_recent) {
                self.recent.add(Self::recent_writer(f.clone(), &w));
                self.start.forget(&f);
            }
        }
        self.at = 0;
        // Liste der Server-Boards und Speicherplatz auffrischen
        {
            crate::net::refresh_boards();
            crate::net::refresh_me();
        }
        self.screen = Screen::Start;
        self.title(ctx);
    }

    fn enter_editor(&mut self, ctx: &egui::Context, ed: Editor) {
        if self.editor.is_some() || self.writer.is_some() {
            self.close_editor(ctx);
        }
        if let Some(f) = ed.file().cloned().filter(Self::in_recent) {
            self.recent.add(Self::recent_entry(f, &ed));
        }
        self.editor = Some(ed);
        self.screen = Screen::Editor;
        self.title(ctx);
    }

    /// Öffnet `.owndraw` oder importiert `.xopp`.
    pub fn open_ref(&mut self, ctx: &egui::Context, f: FileRef) {
        self.open_ref_pw(ctx, f, String::new());
    }

    /// Wie [`Self::open_ref`], mit Kennwort für verschlüsselte Textdokumente (leer = keins).
    fn open_ref_pw(&mut self, ctx: &egui::Context, f: FileRef, pw: String) {
        self.open_ref_with(ctx, f, pw, None, None);
    }

    /// Wie [`Self::open_ref_pw`]; `text_enc` = gewählte Kodierung/Zeilenende einer Textdatei,
    /// `pdf_text` = Entscheidung „PDF als Text“ (None = nach Einstellung).
    fn open_ref_with(&mut self, ctx: &egui::Context, f: FileRef, pw: String, text_enc: Option<(owndraw_core::ownwrite::io::textenc::ReadEnc, owndraw_core::ownwrite::io::textenc::ReadEol)>, pdf_text: Option<bool>) {
        if self.editor.as_ref().and_then(|e| e.file()) == Some(&f) {
            self.screen = Screen::Editor;
            return;
        }
        if self.writer.as_ref().and_then(|w| w.file()) == Some(&f) {
            self.screen = Screen::Writer;
            return;
        }
        if let Some(n) = self.others.iter().position(|o| o.as_ref().and_then(|w| w.file()) == Some(&f)) {
            self.switch_doc(ctx, n);
            return;
        }
        // Fremde Textformate (Word, ODT, RTF, HTML, Markdown, Text) werden zu einem Textdokument
        let ext = crate::ui::ownwrite::files::ext_of(&f.display_name());
        let docx = crate::ui::ownwrite::files::TextFmt::from_ext(&ext).filter(|t| crate::ui::ownwrite::files::TextFmt::IMPORT.contains(t));
        if docx.is_some_and(|t| t.locked() || crate::locks::locked(owndraw_core::features::OFFICE)) {
            self.sh.toast_for(crate::locks::HINT, 4.0);
            return;
        }
        // Textdatei: Kodierung abfragen (nur mit Einstellung, nie von selbst)
        if matches!(ext.as_str(), "txt" | "text" | "log") && text_enc.is_none() && pw.is_empty() && self.sh.settings.txt_ask_enc && !docx.is_some_and(|t| t.locked()) {
            self.sh.dialog = Some(crate::ui::dialogs::Dialog::TextOpen { file: f, enc: Default::default(), eol: Default::default() });
            return;
        }
        // PDF: als Zeichnung (Standard) oder als Text
        let mut pdf_as_text = false;
        if ext == "pdf" {
            pdf_as_text = match (pdf_text, self.sh.settings.pdf_open) {
                (Some(t), _) => t,
                (None, _) if !pw.is_empty() => true,
                (None, 1) => true,
                (None, 2) => {
                    self.sh.dialog = Some(crate::ui::dialogs::Dialog::PdfOpen { file: f, text: false });
                    return;
                }
                _ => false,
            };
        }
        let docx = docx.is_some() || pdf_as_text;
        // Verschlüsselte Datei: wird an Ort und Stelle (wieder verschlüsselt) weitergespeichert, keine Klartext-Kopie
        let mut in_place: Option<crate::ui::ownwrite::files::TextFmt> = None;
        let opened = if docx {
            let name = f.display_name();
            let name = name[..name.len() - ext.len() - 1].to_string();
            self.sh.platform.read(&f).map_err(|e| format!("Datei konnte nicht gelesen werden: {e}")).and_then(|b| {
                if let Some((enc, eol)) = text_enc {
                    return Ok(crate::ui::ownwrite::files::doc_from_text_enc(&b, &name, enc, eol));
                }
                let r = crate::ui::ownwrite::files::doc_from_bytes_pw(&b, &name, &ext, &pw).map_err(|e| format!("Die Datei konnte nicht geöffnet werden: {e}"));
                if r.is_ok() {
                    in_place = crate::ui::ownwrite::files::native_fmt(&b, &ext);
                    // Digitale Signaturen prüfen (der Writer übernimmt das Ergebnis im ersten Bild)
                    crate::ui::ownwrite::signatur::note_opened(&name, &f.display_name(), &b);
                }
                r
            })
        } else {
            session::open_document(&*self.sh.platform, &f)
        };
        let doc = match opened {
            Ok(d) => d,
            Err(e) if docx && (e.contains(owndraw_core::ownwrite::io::encrypt::NEED_PASSWORD) || e.contains(owndraw_core::ownwrite::io::encrypt::WRONG_PASSWORD)) && !e.contains("nicht öffnen") => {
                let error = if pw.is_empty() { String::new() } else { owndraw_core::ownwrite::io::encrypt::WRONG_PASSWORD.to_string() };
                self.sh.dialog = Some(crate::ui::dialogs::Dialog::Password { file: f, text: String::new(), error, focus: true });
                return;
            }
            Err(e) => {
                self.sh.toast_for(&e, 4.0);
                if !self.sh.platform.exists(&f) {
                    self.recent.remove(&f);
                }
                return;
            }
        };
        let mut doc = doc;
        if let Some(fmt) = in_place {
            self.open_writer(ctx, doc, Some(f), false);
            if let Some(w) = self.writer.as_mut() {
                w.zu.sec.save_fmt = Some(fmt);
                w.zu.sec.open_pw = pw;
                self.sh.toast_for("Verschlüsselte Datei geöffnet. Änderungen werden wieder verschlüsselt in derselben Datei gespeichert.", 5.0);
            }
            return;
        }
        if docx || FileKind::of_name(&f.display_name()) == FileKind::Xopp {
            // Xournal++-Import: Original bleibt unverändert; Autosave schreibt `<name>.owndraw` daneben
            // (oder direkt ins .xopp, wenn eingestellt).
            if doc.meta.name.is_empty() {
                doc.meta.name = f.display_name().trim_end_matches(".xopp").trim_end_matches(".XOPP").to_string();
            }
            if self.sh.settings.xopp_autosave_direct && !docx {
                let mut ed = Editor::open(&mut self.sh, doc, Some(f));
                ed.autosave.set_format(SaveFormat::Xopp);
                self.sh.toast("Xournal++-Datei geöffnet. Änderungen werden direkt in der .xopp-Datei gespeichert.");
                self.enter_editor(ctx, ed);
                return;
            }
            let name = format!("{}.owndraw", safe_file_name(&doc.meta.name));
            match &f {
                FileRef::Path(p) => {
                    let beside = p.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| FileRef::Path(d.to_path_buf()));
                    let target = beside
                        .and_then(|d| self.sh.platform.create_in(&d, &name, FileKind::Owndraw).ok().filter(writable_dir))
                        .or_else(|| self.sh.platform.create_in(&self.default_dir(), &name, FileKind::Owndraw).ok());
                    match target {
                        Some(t) => self.finish_import(ctx, doc, t),
                        None => self.sh.toast_for("Kein Speicherort für den Import verfügbar", 4.0),
                    }
                }
                // Browser: das Board landet neben den anderen im Browser-Speicher.
                FileRef::Uri(u) if crate::platform::WEB && u.starts_with("mem:") => match self.sh.platform.create_in(&self.default_dir(), &name, FileKind::Owndraw) {
                    Ok(t) => self.finish_import(ctx, doc, t),
                    Err(e) => self.sh.toast_for(&format!("Kein Speicherort für den Import verfügbar: {e}"), 4.0),
                },
                FileRef::Uri(_) => {
                    // Ohne Ordnerzugriff: Speicherort erfragen.
                    let tag = self.tag(PickPurpose::NewDoc, None);
                    self.pending_docs.insert(tag, doc);
                    self.sh.platform.pick_save(&name, FileKind::Owndraw, tag);
                }
            }
            return;
        }
        if doc.is_text() {
            self.open_writer(ctx, doc, Some(f), false);
            return;
        }
        let read_only = doc.meta.read_only;
        let mut ed = Editor::open(&mut self.sh, doc, Some(f));
        if read_only {
            ed.autosave.set_read_only(true);
            self.sh.toast_for(session::READ_ONLY_HINT, 7.0);
        }
        self.enter_editor(ctx, ed);
    }

    /// Importiertes Dokument unter `target` (.owndraw) weiterführen und sofort einmal speichern.
    fn finish_import(&mut self, ctx: &egui::Context, doc: Document, target: FileRef) {
        if doc.is_text() {
            self.open_writer(ctx, doc, Some(target), true);
            if self.writer.is_some() {
                self.sh.toast("Als Textdokument geöffnet. Das Original bleibt unverändert.");
            }
            return;
        }
        let mut ed = Editor::open(&mut self.sh, doc, Some(target));
        ed.autosave.mark_changed(self.sh.now);
        ed.flush(&mut self.sh);
        self.sh.toast("Xournal++-Datei importiert");
        self.enter_editor(ctx, ed);
    }

    /// Legt ein neues Board an; `server` = im Browser mit Lizenz am Server statt im Browser-Speicher.
    fn create(&mut self, ctx: &egui::Context, params: NewParams, custom: bool, server: bool) {
        let _ = server; // nur im Browser genutzt
        // Browser mit gültiger Lizenz und Speicherort Server: am Server anlegen (öffnet sich, sobald der Server antwortet)
        if server && crate::net::licensed() {
            let doc = session::new_document(&params);
            match session::serialize(&doc) {
                Ok(b) => crate::net::create_board(&params.name, b),
                Err(e) => self.sh.toast_for(&e, 4.0),
            }
            let _ = (ctx, custom);
            return;
        }
        let fname = format!("{}.owndraw", safe_file_name(&params.name));
        // Im Browser gibt es keinen Speicherort zum Wählen (Speichern unter = Download).
        if custom && !crate::platform::WEB {
            let tag = self.tag(PickPurpose::NewDoc, Some(params));
            self.sh.platform.pick_save(&fname, FileKind::Owndraw, tag);
            return;
        }
        match self.sh.platform.create_in(&self.default_dir(), &fname, FileKind::Owndraw) {
            Ok(f) => self.finish_create(ctx, params, f),
            Err(e) => self.sh.toast_for(&format!("Speicherort nicht verfügbar: {e}"), 4.0),
        }
    }

    /// Browser: Ergebnisse von „Auf den Server verschieben“ / „In diesem Browser speichern“ übernehmen.
    /// Ein Board wird erst an der alten Stelle entfernt, wenn es an der neuen sicher liegt.
    fn web_moves(&mut self) {
        use crate::net as api;
        let (moved, to_local) = api::with(|n| (std::mem::take(&mut n.moved), std::mem::take(&mut n.to_local)));
        for f in moved {
            self.recent.remove(&f);
            self.start.forget(&f);
        }
        for t in to_local {
            let fname = format!("{}.owndraw", safe_file_name(&t.name));
            let stored = self.sh.platform.create_in(&self.default_dir(), &fname, FileKind::Owndraw).and_then(|f| self.sh.platform.write_atomic(&f, &t.bytes).map(|_| f));
            match stored {
                Ok(f) => {
                    let pages = session::read_summary(&*self.sh.platform, &f).map(|s| s.1).unwrap_or(false);
                    self.recent.add(RecentEntry { file: f, name: t.name.clone(), modified_ms: owndraw_core::store::now_ms(), pages, text: false });
                    match t.delete_id {
                        Some(id) => api::delete_moved(&id, &t.name),
                        None => self.sh.toast_for(&format!("Kopie von „{}“ {} gespeichert", t.name, crate::ui::local_in()), 4.0),
                    }
                }
                Err(e) => self.sh.toast_for(&format!("„{}“ konnte nicht {} gespeichert werden und bleibt auf dem Server: {e}", t.name, crate::ui::local_in()), 6.0),
            }
        }
    }

    /// Startbildschirm: Bild abgelegt → neues unendliches Board mit dem Bild.
    fn new_with_image(&mut self, ctx: &egui::Context, bytes: &[u8]) {
        let params = NewParams { name: "Bild".into(), pages: false, ..NewParams::default() };
        let before = self.editor.as_ref().map(|e| e.doc.meta.id.clone());
        let server = crate::ui::server_store_available() && self.sh.settings.new_on_server;
        self.create(ctx, params, false, server);
        if let Some(e) = self.editor.as_mut().filter(|e| Some(&e.doc.meta.id) != before.as_ref()) {
            if let Err(m) = e.import_image_bytes(bytes) {
                self.sh.toast(&m);
            }
        }
    }

    fn finish_create(&mut self, ctx: &egui::Context, params: NewParams, f: FileRef) {
        let doc = session::new_document(&params);
        if let Err(e) = session::write_document(&*self.sh.platform, &f, &doc) {
            self.sh.toast_for(&e, 4.0);
        }
        if doc.is_text() {
            self.open_writer(ctx, doc, Some(f), false);
            return;
        }
        // Datei ist angelegt und einmal geschrieben; der Autosave übernimmt ab der ersten Änderung.
        let ed = Editor::open(&mut self.sh, doc, Some(f));
        self.enter_editor(ctx, ed);
    }

    // ---------------------------------------------------------------- Ereignisse

    fn handle_pick(&mut self, ctx: &egui::Context, tag: Tag, file: Option<FileRef>) {
        let Some((purpose, params)) = self.pending.remove(&tag) else { return };
        let Some(f) = file else {
            self.pending_docs.remove(&tag);
            return;
        };
        if let Some(doc) = self.pending_docs.remove(&tag) {
            let f = match f {
                FileRef::Path(p) if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("owndraw")) => FileRef::Path(PathBuf::from(format!("{}.owndraw", p.display()))),
                other => other,
            };
            self.finish_import(ctx, doc, f);
            return;
        }
        match purpose {
            PickPurpose::OpenDoc => self.open_ref(ctx, f),
            PickPurpose::DefaultDir => self.sh.settings.default_dir = Some(f.to_key()),
            PickPurpose::AccountExport => {
                if let Some(b) = self.account_export.take() {
                    match self.sh.platform.write_atomic(&f, &b) {
                        Ok(()) => self.sh.toast("Daten gespeichert"),
                        Err(e) => self.sh.toast_for(&format!("Speichern fehlgeschlagen: {e}"), 4.0),
                    }
                }
            }
            PickPurpose::NewDoc => {
                if let Some(p) = params {
                    self.finish_create(ctx, p, f);
                }
            }
            other if self.screen == Screen::Writer && self.writer.is_some() => {
                if let Some(w) = self.writer.as_mut() {
                    w.apply_pick(&mut self.sh, other, f);
                }
            }
            other => {
                if let Some(e) = self.editor.as_mut() {
                    e.apply_pick(&mut self.sh, other, f);
                }
            }
        }
    }

    fn handle_reqs(&mut self, ctx: &egui::Context) {
        for r in std::mem::take(&mut self.sh.reqs) {
            match r {
                Req::Back => self.back(ctx),
                Req::SwitchDoc(n) => self.switch_doc(ctx, n),
                Req::OpenSettings => {
                    if self.screen != Screen::Settings {
                        self.back_screen = self.screen;
                        self.screen = Screen::Settings;
                    }
                }
                Req::OpenTutorial => {
                    if self.screen != Screen::Tutorial {
                        self.back_screen = self.screen;
                        self.screen = Screen::Tutorial;
                    }
                }
                Req::OpenTutorialChapter(id) => {
                    self.tutorial.cat = crate::ui::tutorial::data().categories.iter().position(|c| c.id == id);
                    self.tutorial.query.clear();
                    if self.screen != Screen::Tutorial {
                        self.back_screen = self.screen;
                        self.screen = Screen::Tutorial;
                    }
                }
                Req::ToolsEdited => {
                    if let Some(e) = self.editor.as_mut() {
                        e.st.edit_tools = None;
                    }
                    if self.edit_from_settings {
                        self.edit_from_settings = false;
                        if self.scratch_editor {
                            self.editor = None;
                        }
                        self.scratch_editor = false;
                        self.screen = Screen::Settings;
                        self.title(ctx);
                    }
                }
                Req::NewDialog => {
                    let server = crate::ui::server_store_available().then_some(self.sh.settings.new_on_server);
                    self.sh.dialog = Some(Dialog::new_doc(self.sh.settings.save_choice == SaveChoice::Ask && !crate::platform::WEB, server));
                }
                Req::OpenFile(f) => self.open_ref(ctx, f),
                Req::RemoveRecent(f) => {
                    self.recent.remove(&f);
                    self.start.forget(&f);
                }
                Req::PickOpen { purpose, kinds } => {
                    let tag = self.tag(purpose, None);
                    self.sh.platform.pick_open(&kinds, tag);
                }
                Req::PickSave { purpose, name, kind } => {
                    let tag = self.tag(purpose, None);
                    self.sh.platform.pick_save(&name, kind, tag);
                }
                Req::PickFolder { purpose } => {
                    let tag = self.tag(purpose, None);
                    self.sh.platform.pick_folder(tag);
                }
                Req::NewText(doc) => {
                    let fname = format!("{}.owndraw", safe_file_name(&doc.meta.name));
                    match self.sh.platform.create_in(&self.default_dir(), &fname, FileKind::Owndraw) {
                        Ok(f) => self.open_writer(ctx, *doc, Some(f), true),
                        Err(e) => self.sh.toast_for(&format!("Speicherort nicht verfügbar: {e}"), 4.0),
                    }
                }
            }
        }
    }

    fn handle_dialog(&mut self, ctx: &egui::Context) {
        let Some(out) = dialogs::show(ctx, &mut self.sh) else { return };
        match out {
            Outcome::Create(p, custom, server) => self.create(ctx, p, custom, server),
            Outcome::Rename(what, text) => {
                let now = self.sh.now;
                if let Some(e) = self.editor.as_mut() {
                    // Browser: Server-Board auch in der Liste umbenennen (nur Besitzer)
                    if let (crate::ui::dialogs::RenameWhat::Doc, Some(id)) = (&what, e.file().and_then(crate::net::srv_id)) {
                        if crate::net::board(id).is_some_and(|b| b.role == "owner") {
                            crate::net::rename_board(id, &text);
                        }
                    }
                    e.apply_rename(what, text, now);
                    self.title(ctx);
                }
            }
            Outcome::Confirm(a) => {
                if let Some(e) = self.editor.as_mut() {
                    e.apply_confirm(a, &mut self.sh);
                }
            }
            Outcome::Anim(a) => {
                if let Some(e) = self.editor.as_mut() {
                    e.apply_anim(a);
                }
            }
            Outcome::Password(f, pw) => self.open_ref_pw(ctx, f, pw),
            Outcome::PdfOpen(f, text) => self.open_ref_with(ctx, f, String::new(), None, Some(text)),
            Outcome::TextOpen(f, enc, eol) => self.open_ref_with(ctx, f, String::new(), Some((enc, eol)), None),
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((msg, until)) = self.sh.toast.clone() else { return };
        if self.sh.now >= until {
            self.sh.toast = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((until - self.sh.now).max(0.01)));
        let (anchor, off) = if matches!(self.screen, Screen::Editor | Screen::Writer) { (Align2::CENTER_TOP, Vec2::new(0.0, 76.0)) } else { (Align2::CENTER_BOTTOM, Vec2::new(0.0, -40.0)) };
        let maxw = (ctx.content_rect().width() - 32.0).max(120.0);
        egui::Area::new(egui::Id::unique("toast")).order(egui::Order::Tooltip).anchor(anchor, off).interactable(false).show(ctx, |ui| {
            egui::Frame::new()
                .fill(c(0xF2303138))
                .corner_radius(CornerRadius::same(20))
                .inner_margin(egui::Margin::symmetric(20, 10))
                .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(80) })
                .show(ui, |ui| {
                    ui.set_max_width(maxw - 40.0);
                    ui.label(egui::RichText::new(msg).size(14.0).color(c(0xFFE9EAEE)));
                });
        });
    }
}

impl eframe::App for App {
    /// Beim Beenden der App noch einmal synchron speichern.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.flush_editor();
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame_ui(ui);
    }
}

impl App {
    /// Ein Frame der App (ohne eframe-`Frame`, das die App nicht braucht): von `eframe::App::ui` und vom
    /// Software-Runner im Browser (`platform/web/soft`, ohne WebGL) aufgerufen.
    pub(crate) fn frame_ui(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        self.sh.now = ctx.input(|i| i.time);
        // Einstellungen anwenden (Theme, UI-Größe, Akzent) und bei Änderung speichern
        if self.applied.as_ref() != Some(&self.sh.settings) {
            style::apply(&ctx, &self.sh.settings);
            if self.applied.is_some() {
                let _ = self.sh.settings.save(&*self.sh.platform);
            }
            self.applied = Some(self.sh.settings.clone());
        }
        self.sh.env = Env::new(ctx.content_rect().width(), self.sh.platform.is_touch());
        // Update-Dienst: Start-Check und Dialog „Update verfügbar“ (fragt, installiert nie von selbst; im Browser aus)
        #[cfg(not(target_arch = "wasm32"))]
        {
            crate::update::frame_hook(&self.sh.settings, &*self.sh.platform, &ctx);
            crate::ui::update::start_prompt(&ctx, &mut self.sh.settings, &*self.sh.platform);
        }

        if let Some(f) = self.open_at_start.take() {
            self.open_ref(&ctx, f);
        }
        if let Some(d) = self.demo.take() {
            crate::demo::setup(self, &ctx, &d);
        }
        crate::formulas::tick(&self.sh.platform.config_dir());
        {
            crate::net::pump();
            let (open, notes) = crate::net::with(|n| (std::mem::take(&mut n.open), std::mem::take(&mut n.notices)));
            for m in notes {
                self.sh.toast_for(&m, 4.0);
            }
            for f in open {
                self.open_ref(&ctx, f);
            }
            self.web_moves();
            if let Some(b) = crate::net::with(|n| n.acct.export.take()) {
                self.account_export = Some(b);
                let tag = self.tag(PickPurpose::AccountExport, None);
                self.sh.platform.pick_save("OwnDraw-Konto.zip", FileKind::Zip, tag);
            }
        }
        for ev in self.sh.platform.poll() {
            match ev {
                PlatformEvent::Picked { tag, file } => self.handle_pick(&ctx, tag, file),
                PlatformEvent::OpenFile(f) => self.open_ref(&ctx, f),
                PlatformEvent::Pause => self.flush_editor(),
            }
        }
        let outcomes = if let (Screen::Writer, Some(w)) = (self.screen, self.writer.as_mut()) {
            let (imgs, out) = drops::handle_drops_writer(&ctx, &*self.sh.platform);
            for b in imgs {
                if let Err(e) = w.insert_image_bytes(&b, self.sh.now) {
                    self.sh.toast(&e);
                }
            }
            out
        } else {
            drops::handle_drops(&ctx, &*self.sh.platform, self.editor.as_mut())
        };
        for o in outcomes {
            match o {
                drops::DropOutcome::Open(f) => self.open_ref(&ctx, f),
                drops::DropOutcome::NewWithImage(b) => self.new_with_image(&ctx, &b),
                drops::DropOutcome::Toast(m) => self.sh.toast(&m),
            }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.flush_editor();
        }
        self.recent_housekeeping();

        let bg = c(style::pal().bg);
        let mut edit_tools = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(bg)).show(ui, |ui| match (self.screen, self.editor.as_mut()) {
            (Screen::Editor, Some(e)) => e.ui(ui, &mut self.sh),
            (Screen::Writer, _) if self.writer.is_some() => {
                if let Some(w) = self.writer.as_mut() {
                    w.ui(ui, &mut self.sh);
                }
            }
            (Screen::Settings, _) => {
                let sh = &mut self.sh;
                match crate::ui::settings::show(ui, &mut sh.settings, &*sh.platform, &mut sh.icons) {
                    SettingsAction::Back => {
                        self.screen = if (self.back_screen == Screen::Editor && self.editor.is_none()) || (self.back_screen == Screen::Writer && self.writer.is_none()) { Screen::Start } else { self.back_screen };
                    }
                    SettingsAction::PickFolder => {
                        let tag = self.tag(PickPurpose::DefaultDir, None);
                        self.sh.platform.pick_folder(tag);
                    }
                    SettingsAction::EditTools => edit_tools = true,
                    SettingsAction::AccountDialog(which) => {
                        self.screen = Screen::Start;
                        crate::ui::account::demo_dialog(&mut self.start.account, which);
                    }
                    SettingsAction::Changed | SettingsAction::None => {}
                }
            }
            (Screen::Tutorial, _) => {
                if crate::ui::tutorial::show(ui, &self.sh.env, &mut self.tutorial, &self.sh.settings) {
                    self.screen = if (self.back_screen == Screen::Editor && self.editor.is_none()) || (self.back_screen == Screen::Writer && self.writer.is_none()) { Screen::Start } else { self.back_screen };
                }
            }
            _ => {
                self.screen = Screen::Start;
                crate::ui::start::show(ui, &mut self.sh, &mut self.start, &self.recent);
            }
        });
        if edit_tools {
            self.start_edit_tools(&ctx);
        }
        self.handle_reqs(&ctx);
        self.handle_dialog(&ctx);
        crate::ui::account::blocked_dialog(&ctx, &self.sh);
        self.toast_ui(&ctx);
        if let Some(s) = self.shot.as_mut() {
            s.frame(&ctx);
            if s.frames() == 10 && std::env::var("OWNDRAW_DEMO").is_ok_and(|d| d.split(',').any(|t| t.trim() == "docklate")) {
                crate::demo::apply_dock(&mut self.sh.settings);
            }
        }
    }
}

/// Ordner der Datei beschreibbar? (Rechte-Probe für den Xournal++-Import daneben; nur Pfade.)
fn writable_dir(f: &FileRef) -> bool {
    match f {
        FileRef::Path(p) => p.parent().and_then(|d| std::fs::metadata(d).ok()).is_some_and(|m| !m.permissions().readonly()),
        FileRef::Uri(_) => true,
    }
}

impl App {
    /// Zuletzt-Liste pflegen: Eintrag nach jedem erfolgreichen Autosave aktualisieren, fehlende Dateien erkennen.
    fn recent_housekeeping(&mut self) {
        if let Some(e) = &self.editor {
            if let (AutosaveStatus::Saved(t), Some(f)) = (e.autosave.status(), e.file().filter(|f| Self::in_recent(f))) {
                if *t != self.last_saved {
                    self.last_saved = *t;
                    self.recent.add(Self::recent_entry(f.clone(), e));
                }
            }
        }
        if let Some(w) = self.writer.as_mut() {
            // Liste „Zuletzt benutzte Dokumente“ im Datei-Menü (ohne das gerade offene)
            let cur = w.file().cloned();
            let list: Vec<(String, FileRef)> = self.recent.list().iter().filter(|e| Some(&e.file) != cur.as_ref()).take(6).map(|e| (e.name.clone(), e.file.clone())).collect();
            if w.recent_docs != list {
                w.recent_docs = list;
            }
            let names: Vec<String> = if self.others.len() > 1 {
                self.others.iter().enumerate().map(|(i, o)| if i == self.at { w.name().to_string() } else { o.as_ref().map(|x| x.name().to_string()).unwrap_or_default() }).collect()
            } else {
                vec![w.name().to_string()]
            };
            if w.cu.docs != names {
                w.cu.docs = names;
            }
            w.cu.doc_at = if self.others.len() > 1 { self.at } else { 0 };
        }
        if let Some(w) = &self.writer {
            if let (AutosaveStatus::Saved(t), Some(f)) = (w.autosave.status(), w.file().filter(|f| Self::in_recent(f))) {
                if *t != self.last_saved {
                    self.last_saved = *t;
                    self.recent.add(Self::recent_writer(f.clone(), w));
                }
            }
        }
        if self.screen == Screen::Start && self.sh.now - self.last_missing_check >= 3.0 {
            self.last_missing_check = self.sh.now;
            let pf = &*self.sh.platform;
            self.recent.check_missing(|f| pf.exists(f));
        }
    }

    /// Öffnet den Editor im Bearbeiten-Modus der Werkzeugleiste (ohne offenes Board: leeres Board ohne Datei).
    fn start_edit_tools(&mut self, ctx: &egui::Context) {
        self.edit_from_settings = true;
        if self.editor.is_none() {
            let mut doc = session::new_document(&NewParams::default());
            doc.meta.name = "Werkzeuge anpassen".into();
            let ed = Editor::open(&mut self.sh, doc, None);
            self.editor = Some(ed);
            self.scratch_editor = true;
        }
        if let Some(e) = self.editor.as_mut() {
            e.begin_edit_tools(&self.sh);
        }
        self.screen = Screen::Editor;
        self.title(ctx);
    }

    /// Für Demo/Tests: Zugriff auf Teile des Zustands.
    pub fn parts(&mut self) -> (&mut Shared, &mut StartState, &mut Recent) {
        (&mut self.sh, &mut self.start, &mut self.recent)
    }

    pub fn set_screen(&mut self, s: Screen) {
        self.screen = s;
    }

    /// Demo: Textdokument ohne Datei öffnen (`find` = Suchleiste offen).
    pub fn open_writer_demo(&mut self, ctx: &egui::Context, doc: Document, find: bool) {
        self.open_writer(ctx, doc, None, false);
        let demo = std::env::var("OWNDRAW_DEMO").unwrap_or_default();
        let mut tokens: Vec<&str> = demo.split(',').map(str::trim).collect();
        if find {
            tokens.push("wfind");
        }
        if let Some(w) = self.writer.as_mut() {
            w.demo(&tokens);
        }
    }

    pub fn open_editor(&mut self, ctx: &egui::Context, ed: Editor) {
        self.enter_editor(ctx, ed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(t: f64, events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0))),
            time: Some(t),
            focused: true,
            events,
            ..Default::default()
        }
    }

    /// Text-Werkzeug: auf leeres Blatt tippen, dann pro Zeichen die Ereignisse aus `chars` schicken.
    fn tippe(chars: impl Fn(&str) -> Vec<Vec<egui::Event>>) -> Option<String> {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), Settings::default(), None);
        app.demo = Some("editor".into());
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut App, ev: Vec<egui::Event>| {
            t += 0.05;
            let mut out = ctx.run_ui(input(t, ev), |ui| app.frame_ui(ui));
            out.textures_delta.clear();
        };
        for _ in 0..5 {
            frame(&mut app, vec![]);
        }
        let ed = app.editor.as_mut().expect("Editor offen");
        ed.board.items.clear();
        ed.board.set_tool(owndraw_core::board::TEXT);
        let p = egui::pos2(640.0, 420.0);
        frame(&mut app, vec![egui::Event::PointerMoved(p)]);
        for pressed in [true, false] {
            frame(&mut app, vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        frame(&mut app, vec![]);
        for ch in ["L", "o", "l", "a"] {
            for ev in chars(ch) {
                frame(&mut app, ev);
            }
        }
        app.editor.as_ref().and_then(|e| e.text_input())
    }

    /// Regression: Getipptes im Text-Werkzeug erscheint vorwärts („Lola“, nicht „aloL“), mit Tastatur und mit IME.
    #[test]
    fn text_werkzeug_tippt_vorwaerts() {
        let tasten = tippe(|ch| {
            let key = egui::Key::from_name(&ch.to_uppercase()).unwrap();
            let k = |pressed| egui::Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: Default::default() };
            vec![vec![k(true), egui::Event::Text(ch.into())], vec![k(false)]]
        });
        assert_eq!(tasten.as_deref(), Some("Lola"));
        let ime = tippe(|ch| {
            use egui::{Event::Ime, ImeEvent::*};
            vec![vec![Ime(Enabled), Ime(Preedit { text: ch.into(), active_range_chars: None })], vec![Ime(Commit(ch.into()))], vec![]]
        });
        assert_eq!(ime.as_deref(), Some("Lola"));
    }

    /// Textdokument: Klick auf die Seite, tippen, Enter, Strg+B – landet im Dokument.
    #[test]
    fn textdokument_tippen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), Settings::default(), None);
        let ctx = egui::Context::default();
        app.open_writer_demo(&ctx, Document::new_text("T"), false);
        let mut t = 0.0;
        let mut frame = |app: &mut App, ev: Vec<egui::Event>| {
            t += 0.05;
            let mut out = ctx.run_ui(input(t, ev), |ui| app.frame_ui(ui));
            out.textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut app, vec![]);
        }
        let p = egui::pos2(640.0, 300.0);
        frame(&mut app, vec![egui::Event::PointerMoved(p)]);
        for pressed in [true, false] {
            frame(&mut app, vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() }]);
        }
        let key = |key, modifiers| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers };
        frame(&mut app, vec![egui::Event::Text("Hallo".into())]);
        frame(&mut app, vec![key(egui::Key::Enter, Default::default())]);
        frame(&mut app, vec![key(egui::Key::B, egui::Modifiers::COMMAND)]);
        frame(&mut app, vec![egui::Event::Text("Welt".into())]);
        frame(&mut app, vec![]);
        let w = app.writer.as_ref().expect("Textdokument offen");
        // der Tipp des Tages steht als Karte daneben und blockiert das Schreiben nicht
        assert!(w.tip.is_some() && w.dlg.is_none());
        assert_eq!(w.d.plain_text().trim(), "Hallo\nWelt");
        let p = w.d.body().para(1).expect("zweiter Absatz");
        assert_eq!(w.d.styles.char_fmt(&p.style, &p.attr_at(2)).bold, true);
    }

    /// Regression: Bild per Strg+V (im Browser als Drop) im Textdokument landet im Dokument, nicht in einem neuen Board.
    #[test]
    fn textdokument_bild_einfuegen() {
        let dir = tempfile::tempdir().unwrap();
        let pf = crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf());
        let mut pm = owndraw_core::tiny_skia::Pixmap::new(40, 20).unwrap();
        pm.fill(owndraw_core::tiny_skia::Color::from_rgba8(10, 200, 10, 255));
        pf.push_drop(crate::platform::Drop { file: None, bytes: Some(pm.encode_png().unwrap()), name: "image.png".into(), pos: None });
        let mut app = App::new(Box::new(pf), Settings::default(), None);
        let ctx = egui::Context::default();
        app.open_writer_demo(&ctx, Document::new_text("T"), false);
        for i in 0..4 {
            let mut out = ctx.run_ui(input(0.05 * i as f64, vec![]), |ui| app.frame_ui(ui));
            out.textures_delta.clear();
        }
        assert!(app.editor.is_none(), "kein neues Board");
        assert_eq!(app.screen, Screen::Writer);
        let w = app.writer.as_ref().unwrap();
        let (id, fr) = w.d.frames.iter().next().expect("Bild im Dokument");
        let owndraw_core::ownwrite::FrameKind::Image(im) = &fr.kind else { panic!("kein Bild") };
        assert!(w.doc.images.files.contains_key(&im.file));
        assert!((fr.w - 30.0).abs() < 0.01 && (fr.h - 15.0).abs() < 0.01, "96 dpi → pt");
        assert_eq!(w.sel_frame(), Some(*id));
    }

    /// Regression (Browser): Das versteckte Eingabefeld für Bildschirmtastatur/IME darf nicht 1px breit sein,
    /// sonst bleibt in Chrome der Cursor vorne stehen und Text erscheint rückwärts. Gilt für beide Darstellungswege
    /// (eframe/WebGL über das CSS in index.html, Software-Runner über `soft/text_agent.rs`).
    #[test]
    fn web_text_agent_nicht_1px_breit() {
        let html = include_str!("../../owndraw-web/index.html");
        assert!(html.contains("#owndraw-canvas + input { width: 1em !important; padding: 0 !important; }"));
        let agent = include_str!("platform/web/soft/text_agent.rs");
        assert!(!agent.contains(r#"set_property("width", "1px")"#));
        assert!(agent.contains(r#"set_property("width", "1em")"#));
    }
}
