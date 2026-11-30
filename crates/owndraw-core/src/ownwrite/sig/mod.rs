//! Digitale Signaturen für OwnWrite-Dokumente: Signieren und Prüfen von ODT (XML-DSig in
//! `META-INF/documentsignatures.xml`), DOCX (OPC-Signatur in `_xmlsignatures/`) und PDF (CMS, `adbe.pkcs7.detached`),
//! Zertifikate und Schlüssel laden (PKCS#12, PEM) oder ein selbst signiertes Zertifikat erzeugen.
//!
//! * [`der`] ASN.1 lesen/schreiben, [`keys`] Zertifikate, Schlüssel, PKCS#12, geschützte Ablage
//! * [`c14n`] Canonical XML, [`xmldsig`] ODT/DOCX, [`pdf`] PDF und CMS
//!
//! Fremdbibliotheken: `rsa`, `p256`, `des`, `rc2`, `rand_core` (RustCrypto, MIT OR Apache-2.0).

pub mod c14n;
pub mod der;
pub mod keys;
pub mod pdf;
pub mod xmldsig;

pub use keys::{Cert, PrivKey, PubKey};

/// Wer signiert: Schlüssel, Zertifikat und weitere Zertifikate der Kette.
#[derive(Clone, Debug)]
pub struct Signer {
    pub key: PrivKey,
    pub cert: Cert,
    pub chain: Vec<Cert>,
}

/// Ergebnis der Prüfung einer Signatur.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Status {
    /// Signatur und Dokument stimmen.
    #[default]
    Valid,
    /// Signatur gültig, aber nicht alle Teile der Datei sind erfasst.
    Partial,
    /// Das Dokument wurde nach dem Signieren geändert.
    Changed,
    /// Die Signatur selbst ist ungültig (oder unlesbar).
    Invalid,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Status::Valid => "Gültig",
            Status::Partial => "Gültig, aber nicht vollständig",
            Status::Changed => "Dokument geändert",
            Status::Invalid => "Ungültig",
        }
    }
}

/// Eine geprüfte Signatur.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SigInfo {
    /// „ODT“, „DOCX“ oder „PDF“.
    pub format: &'static str,
    pub status: Status,
    /// Name aus dem Zertifikat.
    pub signer: String,
    pub email: String,
    pub issuer: String,
    /// Zeitpunkt der Signatur (wie in der Datei).
    pub date: String,
    pub fingerprint: String,
    /// Zertifikat ist selbst signiert.
    pub self_signed: bool,
    /// Zertifikat war zum Zeitpunkt der Signatur (bzw. jetzt) gültig.
    pub cert_valid: bool,
    pub not_after: String,
    /// Erläuterung bei Abweichungen.
    pub detail: String,
    pub cert: Option<Cert>,
}

impl SigInfo {
    pub(crate) fn set_cert(&mut self, c: &Cert) {
        self.signer = c.name.clone();
        self.email = c.email.clone();
        self.issuer = c.issuer.clone();
        self.fingerprint = c.fingerprint();
        self.self_signed = c.self_signed();
        self.not_after = c.not_after.clone();
        let now = crate::doc::rfc3339(crate::store::now_ms());
        self.cert_valid = c.valid_at(&now);
        self.cert = Some(c.clone());
    }

    /// Einschätzung des Zertifikats: `own` = Fingerabdrücke der eigenen bzw. als vertrauenswürdig gespeicherten
    /// Zertifikate.
    pub fn trust(&self, own: &[String]) -> &'static str {
        if self.cert.is_none() {
            "kein Zertifikat"
        } else if own.iter().any(|f| *f == self.fingerprint) {
            "eigenes bzw. vertrauenswürdiges Zertifikat"
        } else if self.self_signed {
            "selbst signiertes Zertifikat (Herkunft nicht bestätigt)"
        } else {
            "Zertifikat einer unbekannten Zertifizierungsstelle (nicht überprüfbar)"
        }
    }
}

/// Dateiart für Signaturen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Odt,
    Docx,
    Pdf,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Odt => "ODT",
            Kind::Docx => "DOCX",
            Kind::Pdf => "PDF",
        }
    }
}

/// Erkennt ODF-, OOXML- und PDF-Dateien am Inhalt.
pub fn kind_of(b: &[u8]) -> Option<Kind> {
    if b.len() > 5 && b[..b.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return Some(Kind::Pdf);
    }
    if !b.starts_with(b"PK") {
        return None;
    }
    let names = crate::ownwrite::io::encrypt::zip_entries(b).ok()?;
    if names.iter().any(|(n, _)| n == "[Content_Types].xml") {
        return Some(Kind::Docx);
    }
    if names.iter().any(|(n, _)| n == "mimetype" || n == "META-INF/manifest.xml") {
        return Some(Kind::Odt);
    }
    None
}

/// Prüft alle Signaturen einer Datei (leer = nicht signiert oder kein unterstütztes Format).
pub fn verify(b: &[u8]) -> Vec<SigInfo> {
    match kind_of(b) {
        Some(Kind::Odt) => xmldsig::verify_odt(b),
        Some(Kind::Docx) => xmldsig::verify_docx(b),
        Some(Kind::Pdf) => pdf::verify_pdf(b),
        None => Vec::new(),
    }
}

/// Signiert eine Datei (ODT, DOCX oder PDF).
pub fn sign(b: &[u8], s: &Signer, now_ms: i64, reason: &str) -> Result<Vec<u8>, String> {
    match kind_of(b) {
        Some(Kind::Odt) => xmldsig::sign_odt(b, s, now_ms),
        Some(Kind::Docx) => xmldsig::sign_docx(b, s, now_ms),
        Some(Kind::Pdf) => pdf::sign_pdf(b, s, now_ms, reason, ""),
        None => Err("Signieren geht nur für ODT-, DOCX- und PDF-Dateien.".into()),
    }
}

/// Entfernt die Signaturen (PDF: die zuletzt angehängte).
pub fn strip(b: &[u8]) -> Result<Vec<u8>, String> {
    match kind_of(b) {
        Some(Kind::Odt) => xmldsig::strip_odt(b),
        Some(Kind::Docx) => xmldsig::strip_docx(b),
        Some(Kind::Pdf) => pdf::strip_pdf(b),
        None => Err("Unbekanntes Dateiformat.".into()),
    }
}

/// Gesamtzustand mehrerer Signaturen (der schlechteste zählt); `None` = keine Signatur.
pub fn overall(v: &[SigInfo]) -> Option<Status> {
    v.iter().map(|s| s.status).max_by_key(|s| *s as u8)
}

#[cfg(test)]
mod tests {
    use super::keys::tests::{ec_pair, rsa_pair};
    use super::*;
    use crate::ownwrite::io::encrypt::{zip_entries, zip_write};

    fn signer_rsa() -> Signer {
        let (key, cert) = rsa_pair();
        Signer { key, cert, chain: vec![] }
    }

    fn signer_ec() -> Signer {
        let (key, cert) = ec_pair();
        Signer { key, cert, chain: vec![] }
    }

    fn sample_doc() -> crate::ownwrite::Doc {
        let mut d = crate::ownwrite::io::text::import_text("Vertrag\nDieser Text wird signiert. Äöü ß €\nשלום");
        d.repair();
        d
    }

    fn odt_bytes() -> Vec<u8> {
        crate::ownwrite::io::odt::export(&sample_doc(), &Default::default()).unwrap()
    }

    fn docx_bytes() -> Vec<u8> {
        crate::ownwrite::io::docx::export(&sample_doc(), &Default::default()).unwrap()
    }

    /// Ersetzt in einem Paketteil einen Text.
    fn tamper(pkg: &[u8], part: &str, from: &str, to: &str) -> Vec<u8> {
        let e = zip_entries(pkg).unwrap();
        let v: Vec<(String, Vec<u8>, bool)> = e.into_iter().map(|(n, d)| {
            let d = if n == part { String::from_utf8_lossy(&d).replacen(from, to, 1).into_bytes() } else { d };
            (n.clone(), d, n != "mimetype")
        }).collect();
        zip_write(&v).unwrap()
    }

    #[test]
    fn odt_signieren_pruefen_manipulation() {
        for s in [signer_rsa(), signer_ec()] {
            let odt = odt_bytes();
            assert!(verify(&odt).is_empty(), "unsigniert");
            let signed = sign(&odt, &s, 1_796_000_000_000, "").unwrap();
            let v = verify(&signed);
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].status, Status::Valid, "{}", v[0].detail);
            assert_eq!(v[0].signer, s.cert.name);
            assert!(v[0].self_signed);
            assert!(v[0].date.starts_with("2026-"));
            // das Dokument lässt sich weiter öffnen
            assert!(crate::ownwrite::io::odt::import(&signed).is_ok());
            // Text geändert -> erkannt
            let bad = tamper(&signed, "content.xml", "signiert", "gefälscht");
            assert_eq!(verify(&bad)[0].status, Status::Changed);
            // Signaturwert geändert -> ungültig
            let bad = tamper(&signed, xmldsig::ODF_SIG_FILE, "<SignatureValue>", "<SignatureValue>AAAA");
            assert_eq!(verify(&bad)[0].status, Status::Invalid);
            // zweite Signatur dazu
            let twice = sign(&signed, &s, 1_796_000_100_000, "").unwrap();
            let v = verify(&twice);
            assert_eq!(v.len(), 2);
            assert!(v.iter().all(|x| x.status == Status::Valid), "{:?}", v.iter().map(|x| (x.status, x.detail.clone())).collect::<Vec<_>>());
            // entfernen
            let plain = strip(&twice).unwrap();
            assert!(verify(&plain).is_empty());
        }
    }

    #[test]
    fn docx_signieren_pruefen_manipulation() {
        for s in [signer_rsa(), signer_ec()] {
            let docx = docx_bytes();
            let signed = sign(&docx, &s, 1_796_000_000_000, "").unwrap();
            let v = verify(&signed);
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].status, Status::Valid, "{}", v[0].detail);
            assert_eq!(v[0].format, "DOCX");
            assert!(crate::ownwrite::io::docx::import(&signed).is_ok());
            let bad = tamper(&signed, "word/document.xml", "signiert", "gefälscht");
            assert_eq!(verify(&bad)[0].status, Status::Changed);
            let bad = tamper(&signed, "_xmlsignatures/sig1.xml", "<mdssi:Value>2", "<mdssi:Value>1");
            assert_eq!(verify(&bad)[0].status, Status::Changed, "Zeitangabe ist mitsigniert");
            let plain = strip(&signed).unwrap();
            assert!(verify(&plain).is_empty());
            assert!(!String::from_utf8_lossy(&zip_entries(&plain).unwrap().iter().find(|e| e.0 == "_rels/.rels").unwrap().1).contains("digital-signature"));
        }
    }

    #[test]
    fn pdf_signieren_pruefen_manipulation() {
        let d = sample_doc();
        let lay = crate::ownwrite::layout::layout(&d, &crate::ownwrite::layout::Cx::default());
        let pdf = crate::ownwrite::pdfout::render_pdf(&d, &lay, "Vertrag", &Default::default(), &Default::default(), None, Default::default());
        for s in [signer_rsa(), signer_ec()] {
            let signed = sign(&pdf, &s, 1_796_000_000_000, "Freigabe").unwrap();
            let v = verify(&signed);
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].status, Status::Valid, "{}", v[0].detail);
            assert_eq!(v[0].signer, s.cert.name);
            // die PDF-Datei bleibt lesbar
            assert!(crate::ownwrite::io::pdfin::Pdf::parse(&signed, "").is_ok());
            // ein Byte im signierten Bereich ändern
            let mut bad = signed.clone();
            let p = bad.windows(7).position(|w| w == b"/Title ").unwrap_or(20);
            bad[p + 8] ^= 1;
            assert_eq!(verify(&bad)[0].status, Status::Changed);
            // etwas anhängen
            let mut more = signed.clone();
            more.extend_from_slice(b"\n% Nachtrag\n");
            assert_eq!(verify(&more)[0].status, Status::Partial);
            // zweimal signieren: beide gültig, die erste als „ergänzt“
            let twice = sign(&signed, &s, 1_796_000_100_000, "").unwrap();
            let v = verify(&twice);
            assert_eq!(v.len(), 2);
            assert_eq!(overall(&v), Some(Status::Partial));
            assert!(v.iter().any(|x| x.status == Status::Valid));
            assert_eq!(strip(&twice).unwrap(), signed);
            assert_eq!(strip(&signed).unwrap(), pdf);
        }
        assert!(verify(&pdf).is_empty());
        assert!(sign(b"kein Dokument", &signer_ec(), 0, "").is_err());
    }

    #[test]
    fn unsinn_stuerzt_nicht_ab() {
        for b in [&b""[..], b"PK\x03\x04", b"%PDF-1.4\n/ByteRange [0 1 2 3] /Contents <00>", b"%PDF-1.7\n1 0 obj << /ByteRange [0 999999 5 5] /Contents <3003020101> >> endobj"] {
            let _ = verify(b);
            let _ = strip(b);
            let _ = sign(b, &signer_ec(), 0, "");
        }
        assert_eq!(overall(&[]), None);
    }
}
