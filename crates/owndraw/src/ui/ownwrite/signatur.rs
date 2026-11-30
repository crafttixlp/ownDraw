//! Digitale Signaturen (Paket R6): Datei ▸ Digitale Signaturen (Dokument signieren, Signaturen anzeigen, Signatur
//! entfernen, vorhandenes PDF signieren), Zertifikatsablage im Benutzerprofil (Extras ▸ Optionen ▸ Sicherheit ▸
//! Zertifikate, Neues Zertifikat), Prüfen beim Öffnen und das Statusleistenfeld „Signatur“.
//!
//! Die privaten Schlüssel liegen in den Einstellungen (`writer_certs`) nur verschlüsselt (PBKDF2 + AES-256, siehe
//! `ownwrite::sig::keys::seal_key`); das Kennwort wird bei jedem Signieren abgefragt und nicht gespeichert.

use super::files::{self, Pick, TextFmt};
use super::{widgets, Cmd, Dialog, Writer};
use crate::app::{PickPurpose, Req, Shared};
use crate::platform::{FileKind, FileRef};
use crate::style::{c, fs, pal, sp};
use owndraw_core::ownwrite::io::text::{b64_dec, b64_enc};
use owndraw_core::ownwrite::sig::{self, keys, Cert, Kind, PrivKey, SigInfo, Signer, Status};
use owndraw_core::ownwrite::FrameKind;
use serde_json::{json, Value};
use std::sync::Mutex;

/// Schlüssel der Zertifikatsablage in den Einstellungen.
const CERTS: &str = "writer_certs";

/// Wofür die Dateiauswahl dieses Pakets geöffnet wurde.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PickR6 {
    /// Zertifikat/Schlüssel laden (.p12, .pfx, .pem, .crt, .key).
    CertFile,
    /// Signierte Datei speichern (liegt in `SigState::pending`).
    SaveSigned,
    /// Vorhandene PDF-Datei zum Signieren wählen.
    PdfToSign,
    /// Datei prüfen (Signaturen anzeigen).
    CheckFile,
    /// Datei wählen, deren Signaturen entfernt werden sollen.
    StripFile,
    /// Zertifikat Nummer n als PEM speichern.
    ExportCert(usize),
}

/// Sitzungszustand der Signaturen eines Dokuments.
#[derive(Clone, Debug, Default)]
pub struct SigState {
    /// Geprüfte Signaturen (beim Öffnen oder nach dem Signieren).
    pub infos: Vec<SigInfo>,
    /// Datei, zu der die Signaturen gehören.
    pub source: String,
    /// Das Dokument wurde seitdem geändert: die Signatur gilt nicht mehr für den aktuellen Stand.
    pub changed: bool,
    base: Option<[u8; 32]>,
    base_frames: u8,
    last_rev: u64,
    /// Bytes zwischen zwei Dateiauswahlen (signierte Datei, zu signierendes PDF).
    pending: Option<Vec<u8>>,
    pending_name: String,
    /// Gewählte Zertifikatsdatei, wartet auf das Kennwort.
    cert_file: Option<(String, Vec<u8>)>,
}

/// Ein gespeichertes Zertifikat (mit oder ohne privaten Schlüssel).
#[derive(Clone, Debug)]
pub struct Stored {
    pub cert: Cert,
    pub chain: Vec<Cert>,
    /// Verschlüsselter Schlüssel; leer = nur Zertifikat (gilt als vertrauenswürdig).
    pub key: String,
}

/// Beim Öffnen gefundene Signaturen: (Dokumentname, Dateiname, Prüfergebnis); der Writer übernimmt sie im ersten Bild.
static OPENED: Mutex<Option<(String, String, Vec<SigInfo>)>> = Mutex::new(None);

/// Aufruf beim Öffnen einer Datei (vor dem Umwandeln): prüft vorhandene Signaturen.
pub fn note_opened(doc_name: &str, file_name: &str, bytes: &[u8]) {
    let v = sig::verify(bytes);
    let mut g = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    *g = (!v.is_empty()).then(|| (doc_name.to_string(), file_name.to_string(), v));
}

// ---------------------------------------------------------------- Zertifikatsablage

pub fn load_certs(sh: &Shared) -> Vec<Stored> {
    let Some(Value::Array(a)) = sh.settings.extra.get(CERTS) else { return Vec::new() };
    a.iter()
        .filter_map(|v| {
            let cert = Cert::parse(&b64_dec(v["cert"].as_str()?)?).ok()?;
            let chain = v["chain"].as_array().map(|c| c.iter().filter_map(|x| x.as_str().and_then(b64_dec)).filter_map(|b| Cert::parse(&b).ok()).collect()).unwrap_or_default();
            Some(Stored { cert, chain, key: v["key"].as_str().unwrap_or("").to_string() })
        })
        .collect()
}

fn save_certs(sh: &mut Shared, v: &[Stored]) {
    let list: Vec<Value> = v.iter().map(|s| json!({"cert": b64_enc(&s.cert.der), "chain": s.chain.iter().map(|c| b64_enc(&c.der)).collect::<Vec<_>>(), "key": s.key, "name": s.cert.name})).collect();
    sh.settings.extra.insert(CERTS.into(), Value::Array(list));
    let _ = sh.settings.save(&*sh.platform);
}

/// Legt ein Zertifikat ab; ein vorhandenes mit gleichem Fingerabdruck wird ersetzt (ein Schlüssel bleibt erhalten).
fn add_cert(sh: &mut Shared, s: Stored) {
    let mut v = load_certs(sh);
    let fp = s.cert.fingerprint();
    match v.iter_mut().find(|x| x.cert.fingerprint() == fp) {
        Some(x) => {
            if !s.key.is_empty() {
                x.key = s.key;
            }
            if !s.chain.is_empty() {
                x.chain = s.chain;
            }
        }
        None => v.push(s),
    }
    save_certs(sh, &v);
}

/// Fingerabdrücke der gespeicherten (eigenen bzw. vertrauenswürdigen) Zertifikate.
pub fn trusted(sh: &Shared) -> Vec<String> {
    load_certs(sh).iter().map(|s| s.cert.fingerprint()).collect()
}

/// „30.11.2026, 14:05 UTC“ aus einem ISO-Zeitstempel (anderes bleibt, wie es ist).
pub fn de_date(iso: &str) -> String {
    let d: Vec<&str> = iso.get(..10).map(|x| x.split('-').collect()).unwrap_or_default();
    match (d.as_slice(), iso.get(11..16)) {
        ([y, m, dd], Some(t)) if y.len() == 4 => format!("{dd}.{m}.{y}, {t} UTC"),
        ([y, m, dd], None) if y.len() == 4 => format!("{dd}.{m}.{y}"),
        _ => iso.to_string(),
    }
}

// ---------------------------------------------------------------- Befehle

/// Befehle, die das Dokument nicht ändern.
pub fn passive(c: Cmd) -> bool {
    matches!(c, Cmd::SigShow | Cmd::SigRemove | Cmd::SigSignPdf | Cmd::SigCerts | Cmd::SigNewCert)
}

pub fn enabled(w: &Writer, c: Cmd) -> Option<bool> {
    Some(match c {
        Cmd::SigRemove => !w.zu.sig.infos.is_empty(),
        Cmd::SigSign | Cmd::SigShow | Cmd::SigSignPdf | Cmd::SigCerts | Cmd::SigNewCert => true,
        _ => return None,
    })
}

/// Führt die Befehle des Pakets aus. `true` = erledigt.
pub fn run(w: &mut Writer, c: Cmd, sh: &mut Shared, ctx: &egui::Context) -> bool {
    let _ = ctx;
    match c {
        Cmd::SigSign => w.dlg = Some(Box::new(SignDlg::new(w, sh, false))),
        Cmd::SigShow => w.dlg = Some(Box::new(ShowDlg::default())),
        Cmd::SigRemove => {
            let msg = remove(w, sh);
            sh.toast(&msg);
        }
        Cmd::SigSignPdf => sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::R6(PickR6::PdfToSign)), kinds: vec![FileKind::Pdf] }),
        Cmd::SigCerts => w.dlg = Some(Box::new(CertsDlg)),
        Cmd::SigNewCert => w.dlg = Some(Box::new(NewCertDlg::new(w))),
        _ => return false,
    }
    true
}

/// Datei, in die das Dokument an Ort und Stelle gespeichert wird (ODT/DOCX), mit ihrem Format.
fn in_place(w: &Writer) -> Option<(FileRef, Kind)> {
    let k = match w.zu.sec.save_fmt? {
        TextFmt::Odt => Kind::Odt,
        TextFmt::Docx => Kind::Docx,
        _ => return None,
    };
    w.file().cloned().map(|f| (f, k))
}

/// Signatur entfernen: Zustand löschen und – wenn das Dokument an Ort und Stelle als ODT/DOCX gespeichert wird –
/// die Signatur auch aus der Datei entfernen.
fn remove(w: &mut Writer, sh: &mut Shared) -> String {
    if w.zu.sig.infos.is_empty() {
        return "Das Dokument ist nicht signiert.".into();
    }
    w.zu.sig = SigState::default();
    // Vermerke in Signaturzeilen zurücknehmen
    let lines: Vec<u32> = w.d.frames.iter().filter(|(_, f)| matches!(&f.kind, FrameKind::Signature { signed, .. } if !signed.is_empty())).map(|(id, _)| *id).collect();
    if !lines.is_empty() && !w.read_only() {
        w.apply(sh.now, |d| {
            for id in &lines {
                if let Some(FrameKind::Signature { signed, .. }) = d.frames.get_mut(id).map(|f| &mut f.kind) {
                    signed.clear();
                }
            }
        });
    }
    if let Some((f, _)) = in_place(w) {
        if let Ok(b) = sh.platform.read(&f) {
            if !sig::verify(&b).is_empty() {
                return match sig::strip(&b).and_then(|nb| sh.platform.write_atomic(&f, &nb).map_err(|e| e.to_string())) {
                    Ok(()) => format!("Signatur aus „{}“ entfernt.", f.display_name()),
                    Err(e) => format!("Die Signatur konnte nicht aus der Datei entfernt werden: {e}"),
                };
            }
        }
    }
    "Signatur entfernt – das Dokument wird ohne Signatur gespeichert.".into()
}

/// Ergebnis einer Dateiauswahl dieses Pakets.
pub fn apply_pick(w: &mut Writer, sh: &mut Shared, p: PickR6, f: &FileRef) -> Result<String, String> {
    match p {
        PickR6::CertFile => {
            let b = sh.platform.read(f).map_err(|e| e.to_string())?;
            // ohne Kennwort lesbar (PEM ohne Schlüssel, unverschlüsselter Schlüssel)? Trotzdem nach dem Schutzkennwort fragen.
            w.zu.sig.cert_file = Some((f.display_name(), b));
            w.dlg = Some(Box::new(ImportDlg::default()));
            Ok(String::new())
        }
        PickR6::SaveSigned => {
            let b = w.zu.sig.pending.take().ok_or("Es liegt keine signierte Datei vor.")?;
            sh.platform.write_atomic(f, &b).map_err(|e| e.to_string())?;
            w.zu.sig.source = f.display_name();
            Ok(format!("Signierte Datei „{}“ gespeichert.", f.display_name()))
        }
        PickR6::PdfToSign => {
            let b = sh.platform.read(f).map_err(|e| e.to_string())?;
            if sig::kind_of(&b) != Some(Kind::Pdf) {
                return Err("Das ist keine PDF-Datei.".into());
            }
            let name = f.display_name();
            w.zu.sig.pending_name = name.rsplit_once('.').map(|x| x.0.to_string()).unwrap_or(name);
            w.zu.sig.pending = Some(b);
            w.dlg = Some(Box::new(SignDlg::new(w, sh, true)));
            Ok(String::new())
        }
        PickR6::CheckFile => {
            let b = sh.platform.read(f).map_err(|e| e.to_string())?;
            let v = sig::verify(&b);
            w.dlg = Some(Box::new(ShowDlg { file: Some((f.display_name(), v)), ..Default::default() }));
            Ok(String::new())
        }
        PickR6::StripFile => {
            let b = sh.platform.read(f).map_err(|e| e.to_string())?;
            if sig::verify(&b).is_empty() {
                return Err("Die Datei ist nicht signiert.".into());
            }
            let nb = sig::strip(&b)?;
            sh.platform.write_atomic(f, &nb).map_err(|e| e.to_string())?;
            Ok(format!("Signaturen aus „{}“ entfernt.", f.display_name()))
        }
        PickR6::ExportCert(i) => {
            let v = load_certs(sh);
            let s = v.get(i).ok_or("Das Zertifikat gibt es nicht mehr.")?;
            sh.platform.write_atomic(f, s.cert.to_pem().as_bytes()).map_err(|e| e.to_string())?;
            Ok("Zertifikat gespeichert (PEM).".into())
        }
    }
}

/// Je Bild: beim Öffnen gefundene Signaturen übernehmen und Änderungen am Dokument bemerken.
pub fn tick(w: &mut Writer, sh: &mut Shared) {
    let take = {
        let mut g = OPENED.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            Some((n, _, _)) if n == w.name() => g.take(),
            _ => None,
        }
    };
    if let Some((_, file, infos)) = take {
        let st = sig::overall(&infos).unwrap_or_default();
        let who = infos.first().map(|i| i.signer.clone()).unwrap_or_default();
        sh.toast_for(&format!("„{file}“ ist digital signiert ({who}): {}.", st.label()), 5.0);
        w.zu.sig = SigState { infos, source: file, ..Default::default() };
    }
    let s = &mut w.zu.sig;
    if s.infos.is_empty() || s.changed {
        return;
    }
    let hash = |w: &Writer| owndraw_core::ownwrite::crypt::sha256(&serde_json::to_vec(&w.d.to_json()).unwrap_or_default());
    if s.base.is_none() || s.base_frames < 3 {
        // die ersten Bilder (Reparatur, Neuberechnung) gehören noch zum geöffneten Stand
        let h = hash(w);
        let s = &mut w.zu.sig;
        s.base = Some(h);
        s.base_frames += 1;
        s.last_rev = w.rev;
        return;
    }
    if s.last_rev == w.rev {
        return;
    }
    let h = hash(w);
    let s = &mut w.zu.sig;
    s.last_rev = w.rev;
    if Some(h) != s.base {
        s.changed = true;
        sh.toast_for("Das Dokument wurde nach dem Signieren geändert – die Signatur gilt nicht mehr und wird beim Speichern entfernt.", 5.0);
    }
}

/// Gesamtzustand für die Statusleiste: (Text, Hinweis, Farbe 0 = gültig, 1 = Warnung, 2 = Fehler, 3 = keine).
pub fn status(w: &Writer) -> (String, String, u8) {
    let s = &w.zu.sig;
    let Some(st) = sig::overall(&s.infos) else { return (String::new(), "Nicht signiert – Klick zeigt die digitalen Signaturen".into(), 3) };
    if s.changed {
        return ("Signatur ungültig".into(), "Das Dokument wurde nach dem Signieren geändert; die Signatur gilt nicht mehr.".into(), 2);
    }
    match st {
        Status::Valid => ("Signiert".into(), format!("Gültig signiert von {}", s.infos.iter().map(|i| i.signer.as_str()).collect::<Vec<_>>().join(", ")), 0),
        Status::Partial => ("Teilweise signiert".into(), "Die Signatur ist gültig, erfasst aber nicht die ganze Datei.".into(), 1),
        Status::Changed => ("Signatur ungültig".into(), "Das Dokument wurde nach dem Signieren geändert.".into(), 2),
        Status::Invalid => ("Signatur ungültig".into(), "Die Signatur ist ungültig.".into(), 2),
    }
}

/// Malt das Siegel der Statusleiste in `r` (Kreis mit Haken, Ausrufezeichen oder Kreuz).
pub fn paint_seal(p: &egui::Painter, r: egui::Rect, kind: u8) {
    let col = match kind {
        0 => egui::Color32::from_rgb(0x16, 0xA3, 0x4A),
        1 => egui::Color32::from_rgb(0xD9, 0x77, 0x06),
        2 => egui::Color32::from_rgb(0xDC, 0x26, 0x26),
        _ => c(pal().dim),
    };
    let m = r.center();
    let rad = r.width().min(r.height()) * 0.42;
    let st = egui::Stroke::new(1.5, col);
    p.circle_stroke(m, rad, st);
    let pt = |x: f32, y: f32| egui::pos2(m.x + x * rad, m.y + y * rad);
    match kind {
        0 => {
            p.add(egui::Shape::line(vec![pt(-0.45, 0.0), pt(-0.1, 0.35), pt(0.5, -0.35)], st));
        }
        1 => {
            p.line_segment([pt(0.0, -0.5), pt(0.0, 0.15)], st);
            p.circle_filled(pt(0.0, 0.45), 1.2, col);
        }
        2 => {
            p.line_segment([pt(-0.4, -0.4), pt(0.4, 0.4)], st);
            p.line_segment([pt(0.4, -0.4), pt(-0.4, 0.4)], st);
        }
        _ => {
            // Federstrich
            p.line_segment([pt(-0.45, 0.35), pt(0.4, -0.4)], st);
        }
    }
}

// ---------------------------------------------------------------- Dialoge

fn dw(ctx: &egui::Context, w: f32) -> f32 {
    w.min(ctx.content_rect().width() - 24.0)
}

fn pw_field(ui: &mut egui::Ui, v: &mut String, hint: &str) -> egui::Response {
    ui.add(egui::TextEdit::singleline(v).password(true).hint_text(hint).desired_width(f32::INFINITY))
}

fn err_line(ui: &mut egui::Ui, e: &str) {
    if !e.is_empty() {
        ui.label(egui::RichText::new(e).color(c(pal().danger_text)).size(fs::SMALL));
    }
}

/// Datei ▸ Digitale Signaturen ▸ Dokument signieren (bzw. vorhandenes PDF signieren).
pub struct SignDlg {
    /// Vorhandenes PDF aus `SigState::pending` signieren statt des Dokuments.
    external: bool,
    cert: usize,
    pw: String,
    kind: Kind,
    reason: String,
    /// Signaturzeile verknüpfen (Rahmen-ID, 0 = keine).
    line: u32,
    err: String,
}

impl SignDlg {
    pub fn new(w: &Writer, sh: &Shared, external: bool) -> SignDlg {
        let kind = if external {
            Kind::Pdf
        } else {
            match w.zu.sec.save_fmt {
                Some(TextFmt::Docx) => Kind::Docx,
                _ => Kind::Odt,
            }
        };
        let certs = load_certs(sh);
        let cert = certs.iter().position(|s| !s.key.is_empty()).unwrap_or(0);
        let line = if external { 0 } else { w.sel_frame().filter(|id| matches!(w.d.frames.get(id).map(|f| &f.kind), Some(FrameKind::Signature { .. }))).unwrap_or(0) };
        SignDlg { external, cert, pw: String::new(), kind, reason: String::new(), line, err: String::new() }
    }

    fn sign(&mut self, w: &mut Writer, sh: &mut Shared) -> Result<String, String> {
        let certs = load_certs(sh);
        let st = certs.get(self.cert).filter(|s| !s.key.is_empty()).ok_or("Bitte ein Zertifikat mit privatem Schlüssel wählen.")?;
        let key = keys::open_key(&st.key, &self.pw)?;
        let signer = Signer { key, cert: st.cert.clone(), chain: st.chain.clone() };
        let now = owndraw_core::store::now_ms();
        if self.external {
            let b = w.zu.sig.pending.take().ok_or("Keine PDF-Datei gewählt.")?;
            let out = sig::sign(&b, &signer, now, &self.reason);
            let out = match out {
                Ok(o) => o,
                Err(e) => {
                    w.zu.sig.pending = Some(b);
                    return Err(e);
                }
            };
            w.zu.sig.pending = Some(out);
            let name = format!("{}-signiert.pdf", crate::app::safe_file_name(&w.zu.sig.pending_name));
            sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R6(PickR6::SaveSigned)), name, kind: FileKind::Pdf });
            return Ok("PDF signiert – bitte den Speicherort wählen.".into());
        }
        if !w.zu.sec.open_pw.is_empty() && self.kind != Kind::Pdf {
            return Err("Ein Dokument mit Kennwortschutz lässt sich nicht signieren. Bitte den Kennwortschutz erst entfernen.".into());
        }
        // Signaturzeile mit der Signatur verknüpfen (vor dem Signieren, damit der Vermerk mitsigniert ist)
        if self.line != 0 && !w.read_only() {
            let txt = format!("Digital signiert von {}\n{}", signer.cert.name, de_date(&owndraw_core::doc::rfc3339(now)));
            let id = self.line;
            w.apply(sh.now, |d| {
                if let Some(FrameKind::Signature { signed, .. }) = d.frames.get_mut(&id).map(|f| &mut f.kind) {
                    *signed = txt;
                }
            });
        }
        let fmt = match self.kind {
            Kind::Odt => TextFmt::Odt,
            Kind::Docx => TextFmt::Docx,
            Kind::Pdf => TextFmt::Pdf,
        };
        let bytes = if fmt == TextFmt::Pdf { files::export_bytes(w, fmt)? } else { files::encode_doc(&w.d, &w.doc.images.files, fmt, w.name(), &w.zu.xo, "")? };
        let signed = sig::sign(&bytes, &signer, now, &self.reason)?;
        let infos = sig::verify(&signed);
        let target = in_place(w).filter(|(_, k)| *k == self.kind);
        let msg = match target {
            Some((f, _)) if !crate::platform::WEB => {
                w.flush(sh);
                sh.platform.write_atomic(&f, &signed).map_err(|e| e.to_string())?;
                w.zu.sig = SigState { infos, source: f.display_name(), ..Default::default() };
                format!("„{}“ signiert.", f.display_name())
            }
            _ => {
                let name = format!("{}.{}", crate::app::safe_file_name(w.name()), fmt.ext());
                w.zu.sig = SigState { infos, source: name.clone(), pending: Some(signed), ..Default::default() };
                sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R6(PickR6::SaveSigned)), name, kind: FileKind::Any });
                "Dokument signiert – bitte den Speicherort wählen.".into()
            }
        };
        Ok(msg)
    }
}

impl Dialog for SignDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let certs = load_certs(sh);
        let own: Vec<(usize, String)> = certs.iter().enumerate().filter(|(_, s)| !s.key.is_empty()).map(|(i, s)| (i, format!("{} (gültig bis {})", s.cert.name, de_date(&s.cert.not_after)))).collect();
        let lines: Vec<(u32, String)> = w.d.frames.iter().filter_map(|(id, f)| match &f.kind {
            FrameKind::Signature { name, .. } => Some((*id, format!("Signaturzeile: {}", if name.is_empty() { "ohne Namen" } else { name }))),
            _ => None,
        }).collect();
        let title = if self.external { "Vorhandenes PDF signieren" } else { "Dokument signieren" };
        let r = widgets::Dlg::new("w-sig-sign", title).width(dw(ctx, 520.0)).ok("Signieren").ok_enabled(!own.is_empty()).extra(&["Zertifikate…"]).show(ctx, |ui| {
            if own.is_empty() {
                widgets::hint(ui, "Es ist noch kein Zertifikat mit privatem Schlüssel gespeichert. Unter „Zertifikate…“ lädst du eines (PKCS#12 oder PEM) oder erzeugst ein selbst signiertes.");
                return;
            }
            widgets::group(ui, "Zertifikat", |ui| {
                let items: Vec<(usize, &str)> = own.iter().map(|(i, s)| (*i, s.as_str())).collect();
                if !own.iter().any(|(i, _)| *i == self.cert) {
                    self.cert = own[0].0;
                }
                widgets::row(ui, "Signieren als", |ui| widgets::combo(ui, "w-sig-cert", &mut self.cert, &items));
                widgets::row(ui, "Kennwort des Schlüssels", |ui| pw_field(ui, &mut self.pw, "Kennwort"));
            });
            if !self.external {
                widgets::group(ui, "Datei", |ui| {
                    widgets::radio(ui, &mut self.kind, Kind::Odt, "ODT (OpenDocument, XML-Signatur)");
                    widgets::radio(ui, &mut self.kind, Kind::Docx, "Word (.docx, OPC-Signatur)");
                    widgets::radio(ui, &mut self.kind, Kind::Pdf, "PDF (Signaturfeld, PKCS#7)");
                    widgets::hint(ui, "Signiert wird der aktuelle Stand. Wird das Dokument danach geändert, gilt die Signatur nicht mehr; beim Speichern wird sie entfernt.");
                });
                if !lines.is_empty() {
                    widgets::group(ui, "Signaturzeile", |ui| {
                        let mut items: Vec<(u32, &str)> = vec![(0, "Keine verknüpfen")];
                        items.extend(lines.iter().map(|(i, s)| (*i, s.as_str())));
                        widgets::row(ui, "Verknüpfen mit", |ui| widgets::combo(ui, "w-sig-line", &mut self.line, &items));
                        widgets::hint(ui, "Die Signaturzeile zeigt dann „Digital signiert von …“ mit Datum.");
                    });
                }
            }
            if self.external || self.kind == Kind::Pdf {
                widgets::group(ui, "PDF", |ui| {
                    widgets::row(ui, "Grund (freiwillig)", |ui| widgets::text(ui, &mut self.reason, "z. B. Freigabe"));
                });
            }
            err_line(ui, &self.err);
        });
        match r {
            widgets::Done::Ok => match self.sign(w, sh) {
                Ok(m) => {
                    sh.toast(&m);
                    false
                }
                Err(e) => {
                    self.err = e;
                    true
                }
            },
            widgets::Done::Extra(_) => {
                w.dlg = Some(Box::new(CertsDlg));
                true
            }
            widgets::Done::Cancel => {
                if self.external {
                    w.zu.sig.pending = None;
                }
                false
            }
            _ => true,
        }
    }
}

/// Datei ▸ Digitale Signaturen ▸ Signaturen anzeigen.
#[derive(Default)]
pub struct ShowDlg {
    /// Statt des Dokuments eine geprüfte Datei zeigen.
    file: Option<(String, Vec<SigInfo>)>,
}

fn info_ui(ui: &mut egui::Ui, i: &SigInfo, own: &[String], trust: &mut Option<Cert>) {
    let p = pal();
    let col = match i.status {
        Status::Valid => egui::Color32::from_rgb(0x16, 0xA3, 0x4A),
        Status::Partial => egui::Color32::from_rgb(0xD9, 0x77, 0x06),
        _ => c(p.danger_text),
    };
    widgets::group(ui, &format!("{} – {}", if i.signer.is_empty() { "Unbekannt" } else { &i.signer }, i.format), |ui| {
        widgets::row(ui, "Zustand", |ui| ui.label(egui::RichText::new(i.status.label()).color(col).strong()));
        if !i.detail.is_empty() {
            widgets::hint(ui, &i.detail);
        }
        if !i.date.is_empty() {
            widgets::row(ui, "Signiert am", |ui| ui.label(de_date(&i.date)));
        }
        if !i.email.is_empty() {
            widgets::row(ui, "E-Mail", |ui| ui.label(&i.email));
        }
        widgets::row(ui, "Zertifikat", |ui| ui.label(i.trust(own)));
        if !i.issuer.is_empty() {
            widgets::row(ui, "Ausgestellt von", |ui| ui.label(&i.issuer));
        }
        if !i.not_after.is_empty() {
            widgets::row(ui, "Gültig bis", |ui| ui.label(format!("{}{}", de_date(&i.not_after), if i.cert_valid { "" } else { " (abgelaufen oder noch nicht gültig)" })));
        }
        if !i.fingerprint.is_empty() {
            widgets::row(ui, "Fingerabdruck (SHA-256)", |ui| ui.label(egui::RichText::new(&i.fingerprint).size(fs::SMALL).monospace()));
        }
        if let Some(cert) = &i.cert {
            if !own.contains(&i.fingerprint) && ui.button("Zertifikat als vertrauenswürdig speichern").clicked() {
                *trust = Some(cert.clone());
            }
        }
    });
}

impl Dialog for ShowDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let own = trusted(sh);
        let mut trust: Option<Cert> = None;
        let extras: &[&str] = if self.file.is_some() { &["Andere Datei prüfen…"] } else { &["Dokument signieren…", "Datei prüfen…", "Signatur aus Datei entfernen…"] };
        let r = widgets::Dlg::new("w-sig-show", "Digitale Signaturen").width(dw(ctx, 600.0)).ok("").extra(extras).show(ctx, |ui| {
            let (src, infos, changed) = match &self.file {
                Some((n, v)) => (n.clone(), v.clone(), false),
                None => (w.zu.sig.source.clone(), w.zu.sig.infos.clone(), w.zu.sig.changed),
            };
            if infos.is_empty() {
                widgets::hint(ui, if self.file.is_some() { "Die Datei enthält keine digitale Signatur (oder das Format wird nicht unterstützt: ODT, DOCX, PDF)." } else { "Das Dokument ist nicht digital signiert. Mit „Dokument signieren…“ signierst du es als ODT, DOCX oder PDF." });
                return;
            }
            ui.label(format!("Datei: {src}"));
            if changed {
                ui.label(egui::RichText::new("Das Dokument wurde nach dem Signieren geändert. Die Signaturen gelten nur für die gespeicherte Datei und werden beim nächsten Speichern entfernt.").color(c(pal().danger_text)));
            }
            ui.add_space(sp::XS);
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for i in &infos {
                    info_ui(ui, i, &own, &mut trust);
                }
            });
        });
        if let Some(cert) = trust {
            add_cert(sh, Stored { cert, chain: Vec::new(), key: String::new() });
            sh.toast("Zertifikat als vertrauenswürdig gespeichert.");
        }
        match r {
            widgets::Done::Extra(0) if self.file.is_some() => {
                sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::R6(PickR6::CheckFile)), kinds: vec![FileKind::Any] });
                false
            }
            widgets::Done::Extra(0) => {
                w.dlg = Some(Box::new(SignDlg::new(w, sh, false)));
                true
            }
            widgets::Done::Extra(1) => {
                sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::R6(PickR6::CheckFile)), kinds: vec![FileKind::Any] });
                false
            }
            widgets::Done::Extra(_) => {
                sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::R6(PickR6::StripFile)), kinds: vec![FileKind::Any] });
                false
            }
            widgets::Done::Ok | widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

/// Liste der gespeicherten Zertifikate mit Laden, Erzeugen, Exportieren, Entfernen (Dialog „Zertifikate“ und Karte
/// Sicherheit der Optionen). Gibt einen Dialog zurück, der als Nächstes geöffnet werden soll.
pub fn certs_ui(ui: &mut egui::Ui, w: &Writer, sh: &mut Shared) -> Option<Box<dyn Dialog>> {
    let mut v = load_certs(sh);
    let mut next: Option<Box<dyn Dialog>> = None;
    let mut remove: Option<usize> = None;
    widgets::group(ui, "Zertifikate", |ui| {
        if v.is_empty() {
            widgets::hint(ui, "Noch keine Zertifikate gespeichert.");
        }
        for (i, s) in v.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&s.cert.name).strong());
                ui.label(egui::RichText::new(format!("{} · gültig bis {}{}", if s.key.is_empty() { "vertrauenswürdig (ohne Schlüssel)" } else { "mit privatem Schlüssel" }, de_date(&s.cert.not_after), if s.cert.self_signed() { " · selbst signiert" } else { "" })).size(fs::SMALL).color(c(pal().dim)));
                if ui.small_button("Exportieren…").clicked() {
                    let name = format!("{}.crt", crate::app::safe_file_name(&s.cert.name));
                    sh.reqs.push(Req::PickSave { purpose: PickPurpose::Writer(Pick::R6(PickR6::ExportCert(i))), name, kind: FileKind::Any });
                }
                if ui.small_button("Entfernen").clicked() {
                    remove = Some(i);
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button("Zertifikat laden…").clicked() {
                sh.reqs.push(Req::PickOpen { purpose: PickPurpose::Writer(Pick::R6(PickR6::CertFile)), kinds: vec![FileKind::Any] });
            }
            if ui.button("Neues Zertifikat…").clicked() {
                next = Some(Box::new(NewCertDlg::new(w)));
            }
        });
        widgets::hint(ui, "Laden: PKCS#12 (.p12, .pfx) mit Kennwort oder PEM (.pem, .crt, .key). Ein Zertifikat ohne Schlüssel gilt beim Prüfen als vertrauenswürdig. Private Schlüssel werden nur verschlüsselt im Benutzerprofil gespeichert.");
    });
    if let Some(i) = remove {
        v.remove(i);
        save_certs(sh, &v);
    }
    next
}

/// Extras ▸ Optionen ▸ Sicherheit ▸ Zertifikate.
pub struct CertsDlg;

impl Dialog for CertsDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let mut next = None;
        let r = widgets::Dlg::new("w-sig-certs", "Zertifikate").width(dw(ctx, 560.0)).ok("").show(ctx, |ui| {
            next = certs_ui(ui, w, sh);
        });
        if let Some(n) = next {
            w.dlg = Some(n);
            return true;
        }
        !matches!(r, widgets::Done::Ok | widgets::Done::Cancel)
    }
}

/// Kennwort zu einer gewählten Zertifikatsdatei.
#[derive(Default)]
pub struct ImportDlg {
    pw: String,
    store_pw: String,
    err: String,
}

impl Dialog for ImportDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let Some((name, bytes)) = w.zu.sig.cert_file.clone() else { return false };
        let r = widgets::Dlg::new("w-sig-import", "Zertifikat laden").width(dw(ctx, 480.0)).ok("Laden").show(ctx, |ui| {
            ui.label(format!("Datei: {name}"));
            widgets::row(ui, "Kennwort der Datei", |ui| pw_field(ui, &mut self.pw, "leer, wenn ohne Kennwort"));
            widgets::row(ui, "Kennwort für den Schlüssel in OwnWrite", |ui| pw_field(ui, &mut self.store_pw, "leer = wie das Kennwort der Datei"));
            widgets::hint(ui, "Mit diesem Kennwort wird der private Schlüssel verschlüsselt gespeichert; OwnWrite fragt beim Signieren danach.");
            err_line(ui, &self.err);
        });
        match r {
            widgets::Done::Ok => match keys::load_any(&bytes, &self.pw) {
                Ok((mut certs, key)) if !certs.is_empty() => {
                    let cert = certs.remove(0);
                    if let Some(k) = &key {
                        if k.public().spki() != cert.spki {
                            self.err = "Der Schlüssel passt nicht zum Zertifikat.".into();
                            return true;
                        }
                    }
                    let spw = if self.store_pw.is_empty() { self.pw.clone() } else { self.store_pw.clone() };
                    let has_key = key.is_some();
                    let sealed = key.map(|k| keys::seal_key(&k, &spw)).unwrap_or_default();
                    let n = cert.name.clone();
                    add_cert(sh, Stored { cert, chain: certs, key: sealed });
                    w.zu.sig.cert_file = None;
                    sh.toast(&if has_key { format!("Zertifikat „{n}“ mit Schlüssel gespeichert.") } else { format!("Zertifikat „{n}“ als vertrauenswürdig gespeichert (ohne Schlüssel).") });
                    w.dlg = Some(Box::new(CertsDlg));
                    true
                }
                Ok(_) => {
                    self.err = "Die Datei enthält kein Zertifikat.".into();
                    true
                }
                Err(e) => {
                    self.err = e;
                    true
                }
            },
            widgets::Done::Cancel => {
                w.zu.sig.cert_file = None;
                false
            }
            _ => true,
        }
    }
}

/// Neues, selbst signiertes Zertifikat.
pub struct NewCertDlg {
    name: String,
    email: String,
    org: String,
    years: i32,
    ec: bool,
    pw: String,
    pw2: String,
    err: String,
}

impl NewCertDlg {
    pub fn new(w: &Writer) -> NewCertDlg {
        let u = &w.opts.user;
        NewCertDlg { name: u.full_name(), email: u.email.clone(), org: u.company.clone(), years: 3, ec: false, pw: String::new(), pw2: String::new(), err: String::new() }
    }
}

impl Dialog for NewCertDlg {
    fn show(&mut self, ctx: &egui::Context, w: &mut Writer, sh: &mut Shared) -> bool {
        let r = widgets::Dlg::new("w-sig-new", "Neues Zertifikat").width(dw(ctx, 500.0)).ok("Erzeugen").show(ctx, |ui| {
            widgets::group(ui, "Inhaber", |ui| {
                widgets::row(ui, "Name", |ui| widgets::text(ui, &mut self.name, "Vorname Nachname"));
                widgets::row(ui, "E-Mail-Adresse", |ui| widgets::text(ui, &mut self.email, "name@example.org"));
                widgets::row(ui, "Organisation", |ui| widgets::text(ui, &mut self.org, "freiwillig"));
            });
            widgets::group(ui, "Schlüssel", |ui| {
                widgets::row(ui, "Gültig (Jahre)", |ui| widgets::int(ui, &mut self.years, 1..=30));
                widgets::radio(ui, &mut self.ec, false, "RSA 2048 Bit (überall lesbar)");
                widgets::radio(ui, &mut self.ec, true, "ECDSA P-256 (kürzer, schneller)");
                widgets::row(ui, "Kennwort", |ui| pw_field(ui, &mut self.pw, "schützt den privaten Schlüssel"));
                widgets::row(ui, "Kennwort wiederholen", |ui| pw_field(ui, &mut self.pw2, ""));
            });
            widgets::hint(ui, "Ein selbst signiertes Zertifikat bestätigt keine Identität: Empfänger sehen „selbst signiert“, bis sie dein Zertifikat (Exportieren…) als vertrauenswürdig speichern.");
            err_line(ui, &self.err);
        });
        match r {
            widgets::Done::Ok => {
                if self.name.trim().is_empty() {
                    self.err = "Bitte einen Namen angeben.".into();
                    return true;
                }
                if self.pw != self.pw2 {
                    self.err = "Die Kennwörter stimmen nicht überein.".into();
                    return true;
                }
                let key = if self.ec { Ok(PrivKey::new_ec()) } else { PrivKey::new_rsa(2048) };
                match key.and_then(|k| keys::self_signed(&k, &self.name, &self.email, &self.org, self.years.clamp(1, 30) as u32).map(|c| (k, c))) {
                    Ok((k, cert)) => {
                        let n = cert.name.clone();
                        add_cert(sh, Stored { cert, chain: Vec::new(), key: keys::seal_key(&k, &self.pw) });
                        sh.toast(&format!("Selbst signiertes Zertifikat für „{n}“ erzeugt."));
                        w.dlg = Some(Box::new(CertsDlg));
                        true
                    }
                    Err(e) => {
                        self.err = e;
                        true
                    }
                }
            }
            widgets::Done::Cancel => false,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datum_deutsch() {
        assert_eq!(de_date("2026-11-30T14:05:00Z"), "30.11.2026, 14:05 UTC");
        assert_eq!(de_date("2026-11-30"), "30.11.2026");
        assert_eq!(de_date("D:2026"), "D:2026");
        assert_eq!(de_date(""), "");
    }

    #[test]
    fn signatur_beim_oeffnen_und_aendern_erkennen() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = crate::app::App::new(Box::new(crate::platform::stub::StubPlatform::with_base(dir.path().to_path_buf())), crate::settings::Settings::default(), None);
        let sh = &mut app.sh;
        // Zertifikat erzeugen, ablegen, wieder öffnen
        let k = PrivKey::new_ec();
        let cert = keys::self_signed(&k, "Test", "", "", 1).unwrap();
        add_cert(sh, Stored { cert: cert.clone(), chain: vec![], key: keys::seal_key(&k, "pw") });
        let v = load_certs(sh);
        assert_eq!(v.len(), 1);
        let key = keys::open_key(&v[0].key, "pw").unwrap();
        // signierte ODT-Datei „öffnen“
        let mut w = Writer::open(super::super::demo::sample(true), None);
        let odt = owndraw_core::ownwrite::io::odt::export(&w.d, &Default::default()).unwrap();
        let signed = sig::sign(&odt, &Signer { key, cert, chain: vec![] }, 0, "").unwrap();
        note_opened(&w.name().to_string(), "vertrag.odt", &signed);
        for _ in 0..5 {
            tick(&mut w, sh);
        }
        assert_eq!(w.zu.sig.infos.len(), 1);
        assert_eq!(status(&w).2, 0, "gültig");
        assert!(!w.zu.sig.changed);
        assert!(enabled(&w, Cmd::SigRemove) == Some(true));
        // ändern -> ungültig
        let now = sh.now;
        w.apply(now, |d| d.meta.title = "Geändert".into());
        tick(&mut w, sh);
        assert!(w.zu.sig.changed);
        assert_eq!(status(&w).2, 2);
        // entfernen
        let _ = remove(&mut w, sh);
        assert!(w.zu.sig.infos.is_empty());
        assert_eq!(status(&w).2, 3);
    }
}
