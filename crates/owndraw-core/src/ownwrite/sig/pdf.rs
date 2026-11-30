//! PDF-Signaturen: Signaturfeld mit `/Sig`-Wörterbuch (`/Filter /Adobe.PPKLite`, `/SubFilter /adbe.pkcs7.detached`),
//! `/ByteRange` über die ganze Datei ohne den Platz für `/Contents`, darin eine CMS-Signatur (RFC 5652, SignedData ohne
//! eingebetteten Inhalt, signierte Attribute contentType, signingTime, messageDigest). Signiert wird als inkrementelle
//! Aktualisierung hinter der vorhandenen Datei – so lassen sich auch fertige PDF-Exporte (und schon signierte Dateien)
//! signieren.

use super::der::{self, Tlv};
use super::keys::{hash_of_oid, hash_oid, Cert, PrivKey};
use super::{SigInfo, Signer, Status};
use crate::ownwrite::crypt::{self, Hash};
use crate::ownwrite::io::pdfin::{Obj, Pdf};
use std::collections::BTreeMap;
use std::fmt::Write as _;

const OID_DATA: &str = "1.2.840.113549.1.7.1";
const OID_SIGNED: &str = "1.2.840.113549.1.7.2";
const OID_CTYPE: &str = "1.2.840.113549.1.9.3";
const OID_DIGEST: &str = "1.2.840.113549.1.9.4";
const OID_TIME: &str = "1.2.840.113549.1.9.5";

/// Platz für die CMS-Signatur in Byte (als Hex doppelt so viel).
const SIG_SPACE: usize = 12_000;

// ---------------------------------------------------------------- CMS

/// CMS SignedData (detached) über `data`.
pub fn cms_sign(data: &[u8], s: &Signer, now_ms: i64) -> Result<Vec<u8>, String> {
    let h = Hash::Sha256;
    let digest = h.digest(data);
    let attr = |oid: &str, v: Vec<u8>| der::seq(&[der::oid(oid), der::set(&[v])]);
    let mut attrs = vec![attr(OID_CTYPE, der::oid(OID_DATA)), attr(OID_TIME, der::time(now_ms.div_euclid(1000))), attr(OID_DIGEST, der::octets(&digest))];
    attrs.sort();
    let set = der::tlv(der::SET, &attrs.concat());
    let sig = s.key.sign(h, &h.digest(&set))?;
    let sig_alg = match s.key {
        PrivKey::Rsa(_) => der::alg(super::keys::OID_RSA, true),
        PrivKey::Ec(_) => s.key.sig_alg(h),
    };
    let signer_info = der::seq(&[
        der::uint(1),
        der::seq(&[s.cert.issuer_der.clone(), der::tlv(der::INT, &s.cert.serial)]),
        der::alg(hash_oid(h), true),
        der::ctx(0, &attrs.concat()),
        sig_alg,
        der::octets(&sig),
    ]);
    let mut certs = s.cert.der.clone();
    for c in &s.chain {
        if c.der != s.cert.der {
            certs.extend_from_slice(&c.der);
        }
    }
    let sd = der::seq(&[der::uint(1), der::set(&[der::alg(hash_oid(h), true)]), der::seq(&[der::oid(OID_DATA)]), der::ctx(0, &certs), der::set(&[signer_info])]);
    Ok(der::seq(&[der::oid(OID_SIGNED), der::ctx(0, &sd)]))
}

/// Ergebnis der CMS-Prüfung.
pub struct CmsCheck {
    pub cert: Option<Cert>,
    /// Signaturwert passt zum Zertifikat.
    pub sig_ok: bool,
    /// Hashwert der Daten stimmt.
    pub digest_ok: bool,
    pub time: String,
}

/// Prüft eine CMS-Signatur (detached) über `data`.
pub fn cms_verify(data: &[u8], cms: &[u8]) -> Result<CmsCheck, String> {
    let bad = || "Die Signatur (CMS) ist unlesbar.".to_string();
    let (ci, _) = der::parse(cms).ok_or_else(bad)?;
    if ci.kid(0).and_then(|o| o.oid()).as_deref() != Some(OID_SIGNED) {
        return Err(bad());
    }
    let sd = ci.kid(1).and_then(|c| c.kid(0)).ok_or_else(bad)?;
    let kids = sd.kids();
    let certs: Vec<Cert> = kids.iter().find(|k| k.tag == 0xA0).map(|c| c.kids().iter().filter_map(|x| Cert::parse(x.raw).ok()).collect()).unwrap_or_default();
    let infos = kids.iter().rev().find(|k| k.tag == der::SET).ok_or_else(bad)?;
    let si = infos.kid(0).ok_or_else(bad)?;
    let f = si.kids();
    if f.len() < 5 {
        return Err(bad());
    }
    let sid = f[1];
    let cert = certs
        .iter()
        .find(|c| {
            if sid.tag == der::SEQ {
                sid.kid(1).is_some_and(|s| s.body == &c.serial[..]) && sid.kid(0).is_some_and(|i| i.raw == &c.issuer_der[..])
            } else {
                false
            }
        })
        .or(certs.first())
        .cloned();
    let h = f[2].kid(0).and_then(|o| o.oid()).and_then(|o| hash_of_oid(&o)).ok_or("Unbekanntes Hashverfahren in der Signatur.")?;
    let digest = h.digest(data);
    let (attrs, rest): (Option<Tlv>, &[Tlv]) = if f[3].tag == 0xA0 { (Some(f[3]), &f[4..]) } else { (None, &f[3..]) };
    let sig = rest.get(1).map(|o| o.body.to_vec()).ok_or_else(bad)?;
    let mut time = String::new();
    let (signed, digest_ok) = match attrs {
        Some(a) => {
            let mut md = None;
            for at in a.kids() {
                let oid = at.kid(0).and_then(|o| o.oid()).unwrap_or_default();
                let v = at.kid(1).and_then(|s| s.kid(0));
                if oid == OID_DIGEST {
                    md = v.map(|v| v.body.to_vec());
                } else if oid == OID_TIME {
                    time = v.map(|v| der::time_text(&v)).unwrap_or_default();
                }
            }
            let mut set = a.raw.to_vec();
            set[0] = der::SET;
            (h.digest(&set), md.is_some_and(|m| crypt::ct_eq(&m, &digest)))
        }
        None => (digest.clone(), true),
    };
    let sig_ok = cert.as_ref().and_then(|c| c.public_key().ok()).is_some_and(|k| k.verify(h, &signed, &sig));
    Ok(CmsCheck { cert, sig_ok, digest_ok, time })
}

// ---------------------------------------------------------------- PDF schreiben

fn name_out(n: &str, o: &mut String) {
    o.push('/');
    for b in n.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.+*".contains(&b) {
            o.push(b as char);
        } else {
            let _ = write!(o, "#{b:02X}");
        }
    }
}

/// Objekt in PDF-Schreibweise (Zeichenketten als Hex).
fn obj_out(v: &Obj, o: &mut String, depth: usize) {
    if depth > 64 {
        o.push_str("null");
        return;
    }
    match v {
        Obj::Null | Obj::Op(_) | Obj::Stream(..) => o.push_str("null"),
        Obj::Bool(b) => o.push_str(if *b { "true" } else { "false" }),
        Obj::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 1e15 {
                let _ = write!(o, "{}", *n as i64);
            } else {
                let _ = write!(o, "{n}");
            }
        }
        Obj::Str(s) => {
            o.push('<');
            o.push_str(&crypt::hex(s));
            o.push('>');
        }
        Obj::Name(n) => name_out(n, o),
        Obj::Arr(a) => {
            o.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    o.push(' ');
                }
                obj_out(x, o, depth + 1);
            }
            o.push(']');
        }
        Obj::Dict(d) => dict_out(d, o, depth),
        Obj::Ref(n, g) => {
            let _ = write!(o, "{n} {g} R");
        }
    }
}

fn dict_out(d: &BTreeMap<String, Obj>, o: &mut String, depth: usize) {
    o.push_str("<<");
    for (k, v) in d {
        name_out(k, o);
        o.push(' ');
        obj_out(v, o, depth + 1);
        o.push(' ');
    }
    o.push_str(">>");
}

/// PDF-Zeichenkette (Text) als UTF-16BE mit Byte-Reihenfolge-Zeichen in Hex.
fn text_str(s: &str) -> String {
    let mut b = vec![0xFE, 0xFF];
    for u in s.encode_utf16() {
        b.extend_from_slice(&u.to_be_bytes());
    }
    format!("<{}>", crypt::hex(&b))
}

fn pdf_date(ms: i64) -> String {
    let (y, m, d, h, mi, s) = der::civil(ms.div_euclid(1000));
    format!("D:{y:04}{m:02}{d:02}{h:02}{mi:02}{s:02}Z")
}

/// Letzte `startxref`-Angabe der Datei.
fn last_startxref(b: &[u8]) -> Option<usize> {
    let p = b.windows(9).rposition(|w| w == b"startxref")?;
    let t = String::from_utf8_lossy(&b[p + 9..(p + 40).min(b.len())]).into_owned();
    t.split_whitespace().next()?.parse().ok()
}

/// Signiert eine PDF-Datei (inkrementelle Aktualisierung). `reason`: Grund, `place`: Ort (beide dürfen leer sein).
pub fn sign_pdf(b: &[u8], s: &Signer, now_ms: i64, reason: &str, place: &str) -> Result<Vec<u8>, String> {
    let pdf = Pdf::parse(b, "")?;
    if pdf.trailer.contains_key("Encrypt") {
        return Err("Verschlüsselte PDF-Dateien lassen sich nicht signieren. Bitte ohne Kennwort exportieren.".into());
    }
    let Some(Obj::Ref(root_id, root_g)) = pdf.trailer.get("Root").cloned() else { return Err("Die PDF-Datei hat keinen Katalog.".into()) };
    let mut cat = pdf.resolve(&Obj::Ref(root_id, root_g)).dict().cloned().ok_or("Die PDF-Datei hat keinen Katalog.")?;
    // erste Seite suchen
    let mut node = cat.get("Pages").cloned().ok_or("Die PDF-Datei hat keine Seiten.")?;
    let mut page: Option<(u32, u16)> = None;
    for _ in 0..64 {
        let Obj::Ref(n, g) = node else { break };
        let Some(d) = pdf.objs.get(&n).and_then(|o| o.dict()) else { break };
        match d.get("Kids").map(|k| pdf.resolve(k)).and_then(|k| k.arr()).and_then(|a| a.first()) {
            Some(k) => node = k.clone(),
            None => {
                page = Some((n, g));
                break;
            }
        }
    }
    let (page_id, page_g) = page.ok_or("Die erste Seite wurde nicht gefunden.")?;
    let mut page_d = pdf.resolve(&Obj::Ref(page_id, page_g)).dict().cloned().unwrap_or_default();
    let size = pdf.trailer.get("Size").and_then(|v| v.num()).map(|v| v as u32).unwrap_or(0).max(pdf.objs.keys().max().map_or(1, |m| m + 1));
    let (sig_id, field_id, form_id) = (size, size + 1, size + 2);
    // Feldname eindeutig
    let mut existing: Vec<Obj> = Vec::new();
    let mut form = BTreeMap::new();
    if let Some(af) = cat.get("AcroForm") {
        if let Some(d) = pdf.resolve(af).dict() {
            form = d.clone();
            if let Some(a) = d.get("Fields").map(|f| pdf.resolve(f)).and_then(|f| f.arr()) {
                existing = a.to_vec();
            }
        }
    }
    let n_sig = existing.iter().filter(|f| pdf.resolve(f).dict().and_then(|d| d.get("FT")).and_then(|t| t.name()) == Some("Sig")).count() + 1;
    existing.push(Obj::Ref(field_id, 0));
    form.insert("Fields".into(), Obj::Arr(existing));
    form.insert("SigFlags".into(), Obj::Num(3.0));
    cat.insert("AcroForm".into(), Obj::Ref(form_id, 0));
    let mut annots: Vec<Obj> = page_d.get("Annots").map(|a| pdf.resolve(a)).and_then(|a| a.arr()).map(|a| a.to_vec()).unwrap_or_default();
    annots.push(Obj::Ref(field_id, 0));
    page_d.insert("Annots".into(), Obj::Arr(annots));

    let mut out = b.to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let mut offs: Vec<(u32, u16, usize)> = Vec::new();
    // Signaturwörterbuch mit Platzhaltern fester Breite
    offs.push((sig_id, 0, out.len()));
    let mut sd = format!("{sig_id} 0 obj\n<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 ########## ########## ##########] /Contents <");
    let hex_start = out.len() + sd.len() - 1;
    sd.push_str(&"0".repeat(SIG_SPACE * 2));
    sd.push('>');
    let hex_end = out.len() + sd.len();
    let _ = write!(sd, " /M ({}) /Name {}", pdf_date(now_ms), text_str(&s.cert.name));
    if !reason.trim().is_empty() {
        let _ = write!(sd, " /Reason {}", text_str(reason.trim()));
    }
    if !place.trim().is_empty() {
        let _ = write!(sd, " /Location {}", text_str(place.trim()));
    }
    sd.push_str(" >>\nendobj\n");
    out.extend_from_slice(sd.as_bytes());
    let mut put = |out: &mut Vec<u8>, id: u32, g: u16, body: String| {
        offs.push((id, g, out.len()));
        out.extend_from_slice(format!("{id} {g} obj\n{body}\nendobj\n").as_bytes());
    };
    put(&mut out, field_id, 0, format!("<< /Type /Annot /Subtype /Widget /FT /Sig /F 132 /Rect [0 0 0 0] /T {} /V {sig_id} 0 R /P {page_id} {page_g} R >>", text_str(&format!("Signatur{n_sig}"))));
    let mut t = String::new();
    dict_out(&form, &mut t, 0);
    put(&mut out, form_id, 0, t);
    let mut t = String::new();
    dict_out(&page_d, &mut t, 0);
    put(&mut out, page_id, page_g, t);
    let mut t = String::new();
    dict_out(&cat, &mut t, 0);
    put(&mut out, root_id, root_g, t);
    // Querverweise
    let xref = out.len();
    offs.sort();
    let mut x = String::from("xref\n");
    for (id, g, off) in &offs {
        let _ = write!(x, "{id} 1\n{off:010} {g:05} n \n");
    }
    let mut tr = BTreeMap::new();
    tr.insert("Size".to_string(), Obj::Num((size + 3) as f64));
    tr.insert("Root".to_string(), Obj::Ref(root_id, root_g));
    for k in ["Info", "ID"] {
        if let Some(v) = pdf.trailer.get(k) {
            tr.insert(k.to_string(), v.clone());
        }
    }
    if let Some(p) = last_startxref(b) {
        tr.insert("Prev".to_string(), Obj::Num(p as f64));
    }
    let mut t = String::new();
    dict_out(&tr, &mut t, 0);
    let _ = write!(x, "trailer\n{t}\nstartxref\n{xref}\n%%EOF\n");
    out.extend_from_slice(x.as_bytes());
    // Bytebereich eintragen
    let total = out.len();
    let br = [hex_start, hex_end, total - hex_end];
    let ph = b"########## ########## ##########";
    let p = out.windows(ph.len()).rposition(|w| w == ph).ok_or("Platzhalter fehlt.")?;
    let txt = format!("{:<10} {:<10} {:<10}", br[0], br[1], br[2]);
    out[p..p + ph.len()].copy_from_slice(txt.as_bytes());
    let data = [&out[..hex_start], &out[hex_end..]].concat();
    let cms = cms_sign(&data, s, now_ms)?;
    if cms.len() > SIG_SPACE {
        return Err("Die Signatur ist zu groß (Zertifikatskette zu lang).".into());
    }
    let hx = crypt::hex(&cms).into_bytes();
    out[hex_start + 1..hex_start + 1 + hx.len()].copy_from_slice(&hx);
    Ok(out)
}

/// Prüft alle Signaturen einer PDF-Datei.
pub fn verify_pdf(b: &[u8]) -> Vec<SigInfo> {
    let Ok(pdf) = Pdf::parse(b, "") else { return Vec::new() };
    let mut out = Vec::new();
    let mut sigs: Vec<(u32, &BTreeMap<String, Obj>)> = pdf.objs.iter().filter_map(|(id, o)| o.dict().filter(|d| d.contains_key("ByteRange") && d.contains_key("Contents")).map(|d| (*id, d))).collect();
    sigs.sort_by_key(|s| s.0);
    for (_, d) in sigs {
        let mut info = SigInfo { format: "PDF", ..Default::default() };
        let br: Vec<usize> = d.get("ByteRange").and_then(|a| a.arr()).map(|a| a.iter().filter_map(|x| x.num()).map(|v| v.max(0.0) as usize).collect()).unwrap_or_default();
        let contents = d.get("Contents").and_then(|c| match c {
            Obj::Str(s) => Some(s.clone()),
            _ => None,
        });
        let ok_range = br.len() == 4 && br[0].checked_add(br[1]).is_some_and(|e| e <= b.len()) && br[2].checked_add(br[3]).is_some_and(|e| e <= b.len()) && br[0] + br[1] <= br[2];
        let (Some(cms), true) = (contents, ok_range) else {
            info.status = Status::Invalid;
            info.detail = "Bytebereich oder Signaturinhalt fehlt.".into();
            out.push(info);
            continue;
        };
        let data = [&b[br[0]..br[0] + br[1]], &b[br[2]..br[2] + br[3]]].concat();
        match cms_verify(&data, &cms) {
            Ok(c) => {
                if let Some(cert) = &c.cert {
                    info.set_cert(cert);
                }
                info.date = if c.time.is_empty() { d.get("M").and_then(|m| match m {
                    Obj::Str(s) => Some(String::from_utf8_lossy(s).into_owned()),
                    _ => None,
                }).unwrap_or_default() } else { c.time };
                if !c.sig_ok {
                    info.status = Status::Invalid;
                    info.detail = "Der Signaturwert passt nicht zum Zertifikat (Signatur ungültig).".into();
                } else if !c.digest_ok {
                    info.status = Status::Changed;
                    info.detail = "Das Dokument wurde nach dem Signieren geändert.".into();
                } else if br[2] + br[3] != b.len() || br[0] != 0 {
                    info.status = Status::Partial;
                    info.detail = "Die Signatur ist gültig, nach dem Signieren wurde die Datei aber ergänzt (weitere Fassung angehängt).".into();
                } else {
                    info.status = Status::Valid;
                }
            }
            Err(e) => {
                info.status = Status::Invalid;
                info.detail = e;
            }
        }
        out.push(info);
    }
    out
}

/// Entfernt die zuletzt angehängte Signatur (die Datei wird auf die Fassung davor gekürzt).
pub fn strip_pdf(b: &[u8]) -> Result<Vec<u8>, String> {
    let pdf = Pdf::parse(b, "")?;
    let start = pdf
        .objs
        .values()
        .filter_map(|o| o.dict())
        .filter(|d| d.contains_key("ByteRange") && d.contains_key("Contents"))
        .filter_map(|d| d.get("ByteRange").and_then(|a| a.arr()).and_then(|a| a.get(1)).and_then(|x| x.num()))
        .map(|v| v as usize)
        .max()
        .ok_or("Die PDF-Datei ist nicht signiert.")?;
    // Ende der vorigen Fassung: letztes „%%EOF“ vor dem Signaturwörterbuch
    let head = &b[..start.min(b.len())];
    let p = head.windows(5).rposition(|w| w == b"%%EOF").ok_or("Die unsignierte Fassung wurde nicht gefunden.")?;
    let mut end = p + 5;
    while end < b.len() && matches!(b[end], b'\r' | b'\n') {
        end += 1;
    }
    Ok(b[..end].to_vec())
}

#[cfg(test)]
mod tests {
    use super::super::keys::tests::rsa_pair;
    use super::*;

    #[test]
    fn cms_rundreise() {
        let (k, c) = rsa_pair();
        let s = Signer { key: k, cert: c.clone(), chain: vec![] };
        let cms = cms_sign(b"Inhalt", &s, 1_796_000_000_000).unwrap();
        let r = cms_verify(b"Inhalt", &cms).unwrap();
        assert!(r.sig_ok && r.digest_ok);
        assert_eq!(r.cert.unwrap(), c);
        assert_eq!(r.time, crate::doc::rfc3339(1_796_000_000_000));
        let r = cms_verify(b"Inhalt!", &cms).unwrap();
        assert!(r.sig_ok && !r.digest_ok);
        assert!(cms_verify(b"x", b"\x30\x03\x02\x01\x01").is_err());
    }
}
