//! Textverarbeitung „OwnDraw Writer“: Oberfläche nach dem Vorbild von LibreOffice Writer.
//! Modell, Satz, Bearbeiten und Dateiformate liegen im Kern (`owndraw_core::writer`, siehe `docs/writer.md`);
//! hier sind Zustand, Befehle, Menüleiste, Symbolleisten, Lineale, Dokumentansicht, Seitenleiste, Statusleiste
//! und Dialoge.

pub mod cmd;
pub mod icons;
pub mod widgets;

use crate::app::{PickPurpose, Shared};
use crate::autosave::Autosave;
use crate::platform::{FileKind, FileRef};
use crate::session;
use owndraw_core::doc::Document;
use owndraw_core::export::formats::Fmt;
use owndraw_core::writer::{self as wr, Cx, Doc, Engine, Layout};

pub use cmd::Cmd;

pub struct Writer {
    /// Datei-Hülle (Name, Bilder, Vorschaubild); der Text liegt in `d`.
    pub doc: Document,
    /// Das Textdokument.
    pub d: Doc,
    engine: Engine,
    lay: Layout,
    /// Änderungszähler (Satz neu berechnen, wenn `lay_rev != rev`).
    rev: u64,
    lay_rev: u64,
    pub autosave: Autosave,
}

impl Writer {
    /// Öffnet ein Textdokument; `file` = Ziel für Autosave.
    pub fn open(doc: Document, file: Option<FileRef>) -> Writer {
        let mut doc = doc;
        let d = doc.text.take().map(|v| Doc::from_json(&v)).unwrap_or_default();
        Writer { doc, d, engine: Engine::new(), lay: Layout::default(), rev: 1, lay_rev: 0, autosave: Autosave::new(file) }
    }

    pub fn name(&self) -> &str {
        &self.doc.meta.name
    }

    pub fn file(&self) -> Option<&FileRef> {
        self.autosave.target()
    }

    /// Dokument mit aktuellem Text (Speichern, Kopie).
    pub fn snapshot_doc(&self) -> Document {
        let mut d = self.doc.clone();
        d.text = Some(self.d.to_json());
        d
    }

    fn cx(&self) -> Cx {
        let now = session::rfc3339_now();
        Cx { today: now.get(0..10).unwrap_or("2026-01-01").to_string(), now: now.get(11..19).unwrap_or("12:00:00").to_string(), file_name: self.doc.meta.name.clone(), ..Cx::default() }
    }

    fn job(&mut self) -> crate::autosave::Job {
        self.doc.meta.modified = session::rfc3339_now();
        let mut d = self.doc.clone();
        let td = self.d.clone();
        crate::autosave::Job(Box::new(move || {
            d.text = Some(td.to_json());
            session::serialize(&d).unwrap_or_default()
        }))
    }

    pub fn flush(&mut self, sh: &mut Shared) {
        if self.autosave.is_dirty() {
            let job = self.job();
            self.autosave.flush(sh.now, || job, &*sh.platform);
        }
        if let Some(e) = self.autosave.error() {
            sh.toast_for(e, 4.0);
        }
    }

    fn tick(&mut self, sh: &mut Shared) {
        if self.autosave.next_due(sh.now).is_some_and(|t| t <= sh.now) {
            let job = self.job();
            self.autosave.tick(sh.now, || job, &*sh.platform);
        }
    }

    pub fn rename_to(&mut self, name: String, now: f64) {
        if !name.trim().is_empty() && name != self.doc.meta.name {
            self.doc.meta.name = name.trim().to_string();
            self.changed(now);
        }
    }

    /// Aktueller Satz (wird bei Bedarf neu berechnet).
    pub fn layout(&mut self) -> &Layout {
        if self.lay_rev != self.rev {
            let cx = self.cx();
            self.lay = self.engine.layout(&self.d, &cx);
            self.lay_rev = self.rev;
        }
        &self.lay
    }

    fn changed(&mut self, now: f64) {
        self.rev += 1;
        self.autosave.mark_changed(now);
        if !matches!(self.file(), Some(FileRef::Uri(u)) if u.starts_with("srv:")) {
            crate::platform::note_unsaved(true);
        }
    }

    /// Bild (PNG, JPEG …) an der Einfügestelle einfügen.
    pub fn insert_image_bytes(&mut self, bytes: &[u8], now: f64) -> Result<(), String> {
        let _ = (bytes, now);
        Err("Bilder einfügen ist noch in Arbeit".into())
    }

    /// Führt einen Befehl aus.
    pub fn run(&mut self, c: Cmd, sh: &mut Shared, ctx: &egui::Context) {
        let _ = (c, sh, ctx);
    }

    /// Ergebnis eines System-Dialogs.
    pub fn apply_pick(&mut self, sh: &mut Shared, purpose: PickPurpose, f: FileRef) {
        let _ = (sh, purpose, f);
    }

    /// Demo-Zustände für Bildschirmfotos (`OWNDRAW_DEMO`).
    pub fn demo(&mut self, tokens: &[&str]) {
        let _ = tokens;
    }

    /// Ein Bild des Textdokuments.
    pub fn ui(&mut self, ui: &mut egui::Ui, sh: &mut Shared) {
        self.tick(sh);
        let pages = self.layout().pages.len();
        ui.label(format!("{} – {pages} Seite(n)", self.name()));
        if let Some(t) = self.autosave.next_due(sh.now) {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((t - sh.now).clamp(0.05, 5.0)));
        }
    }
}

/// Dateiarten für „Öffnen“ auf der Startseite (Word-Dateien nur, wenn nicht gesperrt).
pub fn open_kinds() -> Vec<FileKind> {
    let mut v = vec![FileKind::Owndraw, FileKind::Xopp];
    if !crate::locks::locked(owndraw_core::features::OFFICE) && !crate::locks::locked(owndraw_core::features::OFFICE_WORD) {
        v.push(FileKind::Export(Fmt::Docx));
    }
    v
}

/// Textdokument aus einer Word-Datei (Öffnen von .docx).
pub fn doc_from_docx(bytes: &[u8], name: &str) -> Result<Document, String> {
    let _ = (bytes, wr::BODY);
    let _ = name;
    Err("Word-Dateien öffnen ist noch in Arbeit".into())
}
