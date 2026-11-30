//! Plattform-Schicht (WP0: Vertrag; WP4: Desktop, WP5: Android).
//!
//! Abweichung vom Konzept (Abschnitt 5): statt Rückruf-Closures liefern Dialoge ihr Ergebnis als
//! [`PlatformEvent::Picked`] über [`Platform::poll`] (pro Frame aufrufen). So braucht die egui-App keine
//! geteilten mutablen Zustände in Closures; auf Android kommen Activity-Ergebnisse genauso an.

#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_arch = "wasm32")]
pub mod web;

/// Läuft im Browser (Gastmodus: kein Dateisystem, keine Updates, Speichern = Download).
pub const WEB: bool = cfg!(target_arch = "wasm32");

/// Merkt, ob es Änderungen gibt, die noch nicht heruntergeladen wurden (Browser: Warnung beim Verlassen der
/// Seite). Außerhalb des Browsers ohne Wirkung.
pub fn note_unsaved(_unsaved: bool) {
    #[cfg(target_arch = "wasm32")]
    web::set_unsaved(_unsaved);
}

/// Kommt die laufende Zeigereingabe im Browser von Finger oder Stift (dann zählt nur das Touch-Ereignis, nicht der
/// vorab gemeldete Maus-Klick)? Außerhalb des Browsers immer false (dort kommen beide im selben Bild).
pub fn touch_pointer() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web::touch_pointer();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// Stammt die Touch-Berührung `id` (egui `TouchId`) von einem Stift? (Stift-Modus)
///
/// Browser: Zeigerart. Android: Berührung von einem reinen Stift-Gerät (siehe [`note_touch`]). Desktop (X11/Wayland)
/// meldet einen Grafiktablett- oder Touchscreen-Stift als Maus, das gilt dort ohnehin als Stift.
pub fn pen_touch(_id: u64) -> bool {
    #[cfg(target_arch = "wasm32")]
    return web::pen_touch(_id);
    #[cfg(target_os = "android")]
    return pen::PEN_TOUCHES.with(|t| t.borrow().contains(&_id));
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    false
}

/// Jede Touch-Berührung vor der Auswertung melden (egui `TouchDeviceId`, `TouchId`, Beginn?). Android merkt sich
/// Berührungen von Stift-Geräten; winit kennt dort keine Zeigerart, aber das Gerät.
pub fn note_touch(_device: u64, _id: u64, _start: bool) {
    #[cfg(target_os = "android")]
    if _start {
        let is_pen = pen::is_pen_device(_device);
        pen::PEN_TOUCHES.with(|t| {
            let mut t = t.borrow_mut();
            t.retain(|x| *x != _id);
            if is_pen {
                t.push(_id);
            }
        });
    }
}

#[cfg(target_os = "android")]
mod pen {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    thread_local! {
        pub static PEN_TOUCHES: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
        /// egui-Gerätekennungen der Stift-Geräte samt Zeitpunkt der Abfrage.
        static DEVICES: RefCell<Option<(Instant, Vec<u64>)>> = const { RefCell::new(None) };
    }

    /// egui bildet `TouchDeviceId` als Hash der winit-Geräte-ID (unter Android ein `i32`).
    fn devices() -> Vec<u64> {
        DEVICES.with(|d| {
            let mut d = d.borrow_mut();
            if d.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(3)) {
                let ids = super::android::stylus_devices().into_iter().map(egui::epaint::util::hash).collect();
                *d = Some((Instant::now(), ids));
            }
            d.as_ref().map(|(_, v)| v.clone()).unwrap_or_default()
        })
    }

    pub fn is_pen_device(dev: u64) -> bool {
        devices().contains(&dev)
    }

    pub fn available() -> bool {
        !devices().is_empty()
    }
}

/// Kann der Stift-Modus Stift und Finger hier unterscheiden? Android: nur mit eigenem Stift-Gerät (S Pen o. Ä.).
pub fn pen_mode_available() -> bool {
    #[cfg(target_os = "android")]
    return pen::available();
    #[cfg(not(target_os = "android"))]
    true
}

/// Gibt es hier einen Vollbild-Knopf? Nur im Browser mit Fullscreen-API (z. B. Chrome/Firefox auf Android, nicht
/// Safari auf dem iPhone) und nicht, wenn die App schon als Web-App im Vollbild läuft (Manifest `display: fullscreen`).
pub fn fullscreen_available() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web::fullscreen_available();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// Ist die Seite gerade im Vollbild (Fullscreen-API)?
pub fn is_fullscreen() -> bool {
    #[cfg(target_arch = "wasm32")]
    return web::is_fullscreen();
    #[cfg(not(target_arch = "wasm32"))]
    false
}

/// Vollbild ein- oder ausschalten (Browser). Muss kurz nach einer Nutzereingabe laufen (Tippen/Klick).
pub fn toggle_fullscreen() {
    #[cfg(target_arch = "wasm32")]
    web::toggle_fullscreen();
}


use std::io;
use std::path::PathBuf;

pub mod stub;

/// Verweis auf eine Datei: Pfad (Desktop) oder SAF-URI (Android, `content://…`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FileRef {
    Path(PathBuf),
    Uri(String),
}

impl FileRef {
    /// Anzeigename (Dateiname ohne Ordner).
    pub fn display_name(&self) -> String {
        match self {
            FileRef::Path(p) => p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            FileRef::Uri(u) => {
                let d = percent_decode(u);
                d.rsplit(['/', ':']).next().unwrap_or(&d).to_string()
            }
        }
    }
    /// Serialisierte Form für Einstellungen/Zuletzt-Liste ("path:" bzw. "uri:" + Wert).
    pub fn to_key(&self) -> String {
        match self {
            FileRef::Path(p) => format!("path:{}", p.display()),
            FileRef::Uri(u) => format!("uri:{u}"),
        }
    }
    pub fn from_key(s: &str) -> Option<FileRef> {
        if let Some(p) = s.strip_prefix("path:") {
            Some(FileRef::Path(PathBuf::from(p)))
        } else {
            s.strip_prefix("uri:").map(|u| FileRef::Uri(u.to_string()))
        }
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Dateiarten für Dialog-Filter und Drop-Router.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Owndraw,
    Xopp,
    Image,
    Png,
    Pdf,
    /// Website-Export (ZIP).
    Zip,
    /// Ein Export-Format des Kerns (Export-Fenster).
    Export(owndraw_core::export::formats::Fmt),
    /// Textdokumente fremder Programme (ODT, Word, RTF, HTML, Markdown, reiner Text) – nur zum Öffnen.
    TextDoc,
    Any,
}

/// Endungen eines Export-Formats als statische Liste.
fn fmt_exts(f: owndraw_core::export::formats::Fmt) -> &'static [&'static str] {
    match f.ext() {
        "png" => &["png"],
        "jpg" => &["jpg", "jpeg"],
        "webp" => &["webp"],
        "avif" => &["avif"],
        "tiff" => &["tiff", "tif"],
        "bmp" => &["bmp"],
        "svg" => &["svg"],
        "pdf" => &["pdf"],
        "eps" => &["eps"],
        "emf" => &["emf"],
        "pptx" => &["pptx"],
        "docx" => &["docx"],
        "excalidraw" => &["excalidraw"],
        "drawio" => &["drawio"],
        "ora" => &["ora"],
        "psd" => &["psd"],
        "inkml" => &["inkml"],
        "json" => &["json"],
        "html" => &["html"],
        "gif" => &["gif"],
        _ => &[],
    }
}

impl FileKind {
    /// Dateiendungen (klein, ohne Punkt).
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            FileKind::Owndraw => &["owndraw"],
            FileKind::Xopp => &["xopp"],
            FileKind::Image => &["png", "jpg", "jpeg", "webp", "gif", "bmp"],
            FileKind::Png => &["png"],
            FileKind::Pdf => &["pdf"],
            FileKind::Zip => &["zip"],
            FileKind::Export(f) => fmt_exts(f),
            FileKind::TextDoc => &["odt", "ott", "fodt", "odm", "docx", "dotx", "docm", "dotm", "doc", "dot", "rtf", "html", "htm", "xhtml", "md", "markdown", "txt", "epub", "xml", "wpd", "wp", "wps", "pages"],
            FileKind::Any => &[],
        }
    }
    pub fn mime(self) -> &'static str {
        match self {
            FileKind::Owndraw => "application/vnd.owndraw+zip",
            FileKind::Xopp => "application/x-xopp",
            FileKind::Image => "image/*",
            FileKind::Png => "image/png",
            FileKind::Pdf => "application/pdf",
            FileKind::Zip => "application/zip",
            FileKind::Export(f) => f.mime(),
            FileKind::TextDoc => "application/vnd.oasis.opendocument.text",
            FileKind::Any => "*/*",
        }
    }
    /// Art anhand des Dateinamens.
    pub fn of_name(name: &str) -> FileKind {
        let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        for k in [FileKind::Owndraw, FileKind::Xopp, FileKind::Image, FileKind::Pdf, FileKind::Zip] {
            if k.extensions().contains(&ext.as_str()) {
                return k;
            }
        }
        FileKind::Any
    }
}

/// Inhalt der Zwischenablage.
#[derive(Clone, Debug)]
pub enum ClipData {
    /// Bild als RGBA8 (nicht vormultipliziert).
    Image { w: u32, h: u32, rgba: Vec<u8> },
    /// Interne OwnDraw-Items (JSON-Text, Format von board.rs) plus gerenderte Vorschau als Bild.
    Items { json: String, image: Option<(u32, u32, Vec<u8>)> },
    Text(String),
}

/// Fallen gelassene Datei oder Daten.
#[derive(Clone, Debug)]
pub struct Drop {
    pub file: Option<FileRef>,
    /// Inhalt, falls ohne Datei geliefert (z. B. Bild aus Browser).
    pub bytes: Option<Vec<u8>>,
    pub name: String,
    /// Position in logischen Bildschirmpunkten, falls bekannt.
    pub pos: Option<(f32, f32)>,
}

/// Wofür ein Dialog geöffnet wurde (vom Aufrufer frei vergeben, kommt in `Picked` zurück).
pub type Tag = u32;

/// Ereignisse der Plattform an die App.
#[derive(Clone, Debug)]
pub enum PlatformEvent {
    /// Ergebnis eines Datei-/Ordnerdialogs (None = abgebrochen).
    Picked { tag: Tag, file: Option<FileRef> },
    /// Datei soll geöffnet werden (Kommandozeile, „Öffnen mit“, Teilen-Intent).
    OpenFile(FileRef),
    /// App geht in den Hintergrund (Android onPause) → sofort speichern.
    Pause,
}

/// Zustand der Medienwiedergabe (nur wo die Plattform sie selbst steuert, siehe [`Platform::media_inline`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MediaStatus {
    pub playing: bool,
    /// Position und Dauer in Sekunden (Dauer 0 = unbekannt).
    pub pos: f32,
    pub dur: f32,
}

pub trait Platform {
    /// Öffnen-Dialog des Systems. Ergebnis als `Picked { tag }`.
    fn pick_open(&self, kinds: &[FileKind], tag: Tag);
    /// Speichern-Dialog des Systems mit vorgeschlagenem Namen (inkl. Endung).
    fn pick_save(&self, name: &str, kind: FileKind, tag: Tag);
    /// Ordner wählen (Android: ACTION_OPEN_DOCUMENT_TREE mit dauerhaften Rechten).
    fn pick_folder(&self, tag: Tag);
    /// Liefert angefallene Ereignisse (pro Frame aufrufen).
    fn poll(&self) -> Vec<PlatformEvent>;

    fn read(&self, f: &FileRef) -> io::Result<Vec<u8>>;
    /// Schreibt atomar (temporäre Datei → umbenennen bzw. Cache-Kopie → ContentResolver "wt").
    fn write_atomic(&self, f: &FileRef, data: &[u8]) -> io::Result<()>;
    /// Legt in Ordner `dir` eine neue Datei `name` an (Standard-Ort, Android: SAF-Baum) und liefert ihren Verweis.
    fn create_in(&self, dir: &FileRef, name: &str, kind: FileKind) -> io::Result<FileRef>;
    /// Dateien eines Ordners (nicht rekursiv, nach Namen sortiert). Nicht überall möglich (Android-Ordner per SAF,
    /// Browser): dann ein Fehler mit Erklärung.
    fn list_dir(&self, _dir: &FileRef) -> io::Result<Vec<FileRef>> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "Ordner lassen sich auf diesem Gerät nicht auslesen – verknüpfe stattdessen einzelne Dateien."))
    }
    /// Ob die Datei (noch) existiert/erreichbar ist.
    fn exists(&self, f: &FileRef) -> bool;
    /// Standard-Ablageort (Desktop `~/Dokumente/OwnDraw`, Android gewählter SAF-Ordner oder App-Speicher).
    fn default_dir(&self) -> FileRef;
    /// Ordner für Konfiguration (`settings.json`, Zuletzt-Liste).
    fn config_dir(&self) -> PathBuf;
    /// Ordner für Caches (Bilder geöffneter Boards, Update-Downloads).
    fn cache_dir(&self) -> PathBuf;

    fn clipboard_get(&self) -> Option<ClipData>;
    fn clipboard_set(&self, d: ClipData);
    /// HTML aus der System-Zwischenablage (falls die Plattform es liefert).
    fn clipboard_html(&self) -> Option<String> {
        None
    }
    /// HTML samt Text als Ersatz in die Zwischenablage; `false` = geht hier nicht (dann nur Text).
    fn clipboard_set_html(&self, _html: &str, _text: &str) -> bool {
        false
    }
    /// Dateien/Daten, die seit dem letzten Aufruf fallen gelassen wurden.
    fn take_drops(&self, ctx: &egui::Context) -> Vec<Drop>;
    /// Dateien werden gerade über das Fenster gezogen (für Ablage-Hinweis).
    fn drag_hover(&self, ctx: &egui::Context) -> bool;
    /// URL/Datei im System öffnen (Browser, Website-Vorschau).
    fn open_url(&self, url: &str);
    /// Touch-Gerät ohne Maus (Android/Tablet)?
    fn is_touch(&self) -> bool;

    /// Kann Dateien an andere Apps teilen (Android: Teilen-Menü, Browser: Web Share)?
    fn can_share(&self) -> bool {
        false
    }
    /// Teilt eine Datei (Name mit Endung, MIME-Typ, Inhalt).
    fn share_file(&self, _name: &str, _mime: &str, _data: &[u8]) -> Result<(), String> {
        Err("Teilen ist hier nicht verfügbar".into())
    }
    /// Steuert die Plattform die Wiedergabe selbst (Browser, Android, Desktop mit mpv/ffplay)? Dann gehen Pause, Stopp,
    /// Lautstärke, Springen und Wiederholen;
    /// sonst öffnet [`Platform::media_play`] die Datei im Programm des Systems.
    fn media_inline(&self) -> bool {
        false
    }
    /// Spielt Audio oder Video ab. `key` kennzeichnet die Wiedergabe (z. B. Rahmen-Nummer). Vorgabe: Datei im Cache
    /// ablegen und mit dem Systemprogramm öffnen (Desktop, Android: Intent über [`Platform::open_url`]).
    #[allow(clippy::too_many_arguments)]
    fn media_play(&self, _key: &str, name: &str, _mime: &str, data: &[u8], _video: bool, _volume: f32, _repeat: bool) -> Result<(), String> {
        self.media_open_system(name, data)
    }
    /// Legt die Mediendatei im Cache ab und öffnet sie im Wiedergabeprogramm des Systems (auch Rückfall, wenn die
    /// eigene Wiedergabe scheitert, und „Vollbild“ für Videos, deren Bild die Plattform nicht selbst zeigt).
    fn media_open_system(&self, name: &str, data: &[u8]) -> Result<(), String> {
        let dir = self.cache_dir().join("medien");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Abspielen fehlgeschlagen: {e}"))?;
        let clean: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
        let p = dir.join(if clean.trim().is_empty() { "medium".to_string() } else { clean });
        std::fs::write(&p, data).map_err(|e| format!("Abspielen fehlgeschlagen: {e}"))?;
        self.open_url(&p.display().to_string());
        Ok(())
    }
    /// Zeigt die eigene Wiedergabe bei Videos auch das Bild (Browser, mpv/ffplay)? Sonst (Android) läuft nur der Ton,
    /// und die Wiedergabeleiste bietet „Vollbild“ im Programm des Systems an.
    fn media_video_inline(&self) -> bool {
        true
    }
    /// Pausiert die Wiedergabe `key` (nur mit [`Platform::media_inline`]).
    fn media_pause(&self, _key: &str) {}
    /// Beendet die Wiedergabe `key` (nur mit [`Platform::media_inline`]).
    fn media_stop(&self, _key: &str) {}
    /// Stellt Lautstärke (0..1) und Wiederholen der laufenden Wiedergabe ein.
    fn media_config(&self, _key: &str, _volume: f32, _repeat: bool) {}
    /// Zustand der Wiedergabe `key`.
    fn media_status(&self, _key: &str) -> Option<MediaStatus> {
        None
    }
    /// Springt in der Wiedergabe `key` an Stelle `pos` (Sekunden; nur mit [`Platform::media_inline`]).
    fn media_seek(&self, _key: &str, _pos: f32) {}
    /// Druckt ein PDF. Vorgabe: im PDF-Betrachter des Systems öffnen (dort drucken). Ok = Hinweis für die Anzeige.
    fn print_pdf(&self, name: &str, data: &[u8]) -> Result<String, String> {
        let dir = self.cache_dir().join("drucken");
        std::fs::create_dir_all(&dir).map_err(|e| format!("Drucken fehlgeschlagen: {e}"))?;
        let p = dir.join(name.replace(['/', '\\'], "_"));
        std::fs::write(&p, data).map_err(|e| format!("Drucken fehlgeschlagen: {e}"))?;
        self.open_url(&p.display().to_string());
        Ok("PDF geöffnet – dort drucken".into())
    }
    /// Namen der installierten Drucker (leer, wenn das System keine Druckerliste hergibt: Web, Android).
    fn printers(&self) -> Vec<String> {
        Vec::new()
    }
    /// Standarddrucker des Systems, falls bekannt.
    fn default_printer(&self) -> Option<String> {
        None
    }
    /// Druckt ein PDF auf einem gewählten Drucker mit Druckereigenschaften. Vorgabe (Web, Android): wie [`Platform::print_pdf`].
    fn print_pdf_with(&self, name: &str, data: &[u8], _props: &owndraw_core::ownwrite::printers::PrintProps) -> Result<String, String> {
        self.print_pdf(name, data)
    }
    /// Kann dieses System Drucker einzeln ansprechen (Druckerliste, Eigenschaften)?
    fn can_pick_printer(&self) -> bool {
        false
    }
}

#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub mod desktop;
#[cfg(not(any(target_os = "android", target_arch = "wasm32")))]
pub mod player;
