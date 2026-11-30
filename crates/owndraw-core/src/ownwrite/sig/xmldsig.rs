//! XML-Signaturen (XML-DSig) in Paketen:
//!
//! * **ODT** (OpenDocument 1.2, Teil 3, Kapitel 5): `META-INF/documentsignatures.xml` mit je einem `Signature`-Element;
//!   jeder Teil des Pakets (außer `mimetype` und den Signaturdateien) ist ein `Reference`, XML-Teile nach Canonical XML,
//!   andere Teile als Bytes; Datum in einer `SignatureProperty` (`dc:date`).
//! * **DOCX** (OPC, ECMA-376 Teil 2, Kapitel 13): `_xmlsignatures/sig1.xml` mit Verweis auf ein `Object` mit `Manifest`;
//!   Beziehungsteile (`.rels`) über die Beziehungs-Transformation, dazu `origin.sigs`, die Beziehungen dorthin und die
//!   Inhaltstypen.
//!
//! Verfahren: SHA-256 (Prüfen auch SHA-1/384/512), RSA (PKCS#1 v1.5) oder ECDSA P-256.

use super::c14n;
use super::keys::{ecdsa_raw, Cert, PrivKey};
use super::{SigInfo, Signer, Status};
use crate::ownwrite::crypt::Hash;
use crate::ownwrite::io::encrypt::{zip_entries, zip_write};
use crate::ownwrite::io::text::{b64_dec, b64_enc};
use roxmltree::{Document, Node};

pub const DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
pub const ODF_SIG_FILE: &str = "META-INF/documentsignatures.xml";
const C14N: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315";
const REL_TRANSFORM: &str = "http://schemas.openxmlformats.org/package/2006/RelationshipTransform";
const MDSSI: &str = "http://schemas.openxmlformats.org/package/2006/digital-signature";
const REL_ORIGIN: &str = "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/origin";
const REL_SIG: &str = "http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/signature";
const PKG_RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn digest_uri(h: Hash) -> &'static str {
    match h {
        Hash::Sha1 => "http://www.w3.org/2000/09/xmldsig#sha1",
        Hash::Sha384 => "http://www.w3.org/2001/04/xmldsig-more#sha384",
        Hash::Sha512 => "http://www.w3.org/2001/04/xmlenc#sha512",
        _ => "http://www.w3.org/2001/04/xmlenc#sha256",
    }
}

fn hash_of_uri(u: &str) -> Option<Hash> {
    let l = u.to_ascii_lowercase();
    Some(if l.ends_with("sha1") {
        Hash::Sha1
    } else if l.ends_with("sha256") {
        Hash::Sha256
    } else if l.ends_with("sha384") {
        Hash::Sha384
    } else if l.ends_with("sha512") {
        Hash::Sha512
    } else {
        return None;
    })
}

fn sig_uri(k: &PrivKey) -> &'static str {
    match k {
        PrivKey::Rsa(_) => "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256",
        PrivKey::Ec(_) => "http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256",
    }
}

/// Teilnamen für URIs: unreservierte Zeichen und `/` bleiben, alles andere als %XX.
fn uri_enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn uri_dec(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && i + 2 <= b.len() - 1 {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                o.push(v);
                i += 3;
                continue;
            }
        }
        o.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&o).into_owned()
}

fn reference(uri: &str, typ: &str, transforms: &str, h: Hash, digest: &[u8]) -> String {
    let t = if typ.is_empty() { String::new() } else { format!(" Type=\"{typ}\"") };
    let tr = if transforms.is_empty() { String::new() } else { format!("<Transforms>{transforms}</Transforms>") };
    format!("<Reference{t} URI=\"{}\">{tr}<DigestMethod Algorithm=\"{}\"/><DigestValue>{}</DigestValue></Reference>", esc(uri), digest_uri(h), b64_enc(digest))
}

fn key_info(c: &Cert) -> String {
    format!(
        "<KeyInfo><X509Data><X509IssuerSerial><X509IssuerName>{}</X509IssuerName><X509SerialNumber>{}</X509SerialNumber></X509IssuerSerial><X509Certificate>{}</X509Certificate></X509Data></KeyInfo>",
        esc(&c.issuer),
        c.serial_dec(),
        b64_enc(&c.der)
    )
}

/// Element mit Attribut `Id` = `id` (beliebiger Namensraum des Attributs).
fn by_id<'a, 'i>(d: &'a Document<'i>, id: &str) -> Option<Node<'a, 'i>> {
    d.descendants().find(|n| n.is_element() && n.attributes().any(|a| a.name() == "Id" && a.value() == id))
}

/// Setzt in `xml` den Hashwert der Referenz `uri` (Platzhalter `@@uri@@`) bzw. den Signaturwert ein.
fn fill(xml: &str, key: &str, val: &str) -> String {
    xml.replacen(&format!("@@{key}@@"), val, 1)
}

/// Signiert den SignedInfo-Teil des Signaturdokuments `xml` (mit Platzhalter `@@sig@@`).
fn sign_info(xml: &str, s: &Signer) -> Result<String, String> {
    let d = Document::parse(xml).map_err(|e| format!("Signatur unlesbar: {e}"))?;
    // die neue Signatur steht immer am Ende
    let si = d.descendants().filter(|n| n.has_tag_name((DSIG, "SignedInfo"))).last().ok_or("SignedInfo fehlt.")?;
    let c = c14n::canon_elem(si);
    let h = Hash::Sha256;
    let mut sig = s.key.sign(h, &h.digest(c.as_bytes()))?;
    if matches!(s.key, PrivKey::Ec(_)) {
        sig = ecdsa_raw(&sig);
    }
    Ok(fill(xml, "sig", &b64_enc(&sig)))
}

/// Setzt den Hashwert eines inneren Verweises (`#id`) ein.
fn fill_inner(xml: &str, id: &str) -> Result<String, String> {
    let d = Document::parse(xml).map_err(|e| format!("Signatur unlesbar: {e}"))?;
    let n = by_id(&d, id).ok_or("Signatur-Eigenschaft fehlt.")?;
    let dg = Hash::Sha256.digest(c14n::canon_elem(n).as_bytes());
    Ok(fill(xml, id, &b64_enc(&dg)))
}

fn now_iso(ms: i64) -> String {
    crate::doc::rfc3339(ms)
}

// ---------------------------------------------------------------- ODT

/// Hashwert eines Pakettteils für einen ODF-Verweis: XML-Teile kanonisch, andere als Bytes.
fn odf_part_digest(name: &str, data: &[u8], h: Hash, canon: bool) -> Result<Vec<u8>, String> {
    if canon {
        Ok(h.digest(&c14n::canon_bytes(data).map_err(|e| format!("{name}: {e}"))?))
    } else {
        Ok(h.digest(data))
    }
}

fn odf_signed_part(name: &str) -> bool {
    name != "mimetype" && !name.ends_with('/') && name != ODF_SIG_FILE && name != "META-INF/macrosignatures.xml"
}

/// Fügt einem ODT-Paket eine Signatur hinzu (vorhandene Signaturen bleiben erhalten).
pub fn sign_odt(pkg: &[u8], s: &Signer, now_ms: i64) -> Result<Vec<u8>, String> {
    let mut entries = zip_entries(pkg)?;
    if entries.iter().any(|(n, d)| n == "META-INF/manifest.xml" && String::from_utf8_lossy(d).contains("encryption-data")) {
        return Err("Verschlüsselte Dokumente lassen sich nicht signieren. Bitte erst ohne Kennwort speichern.".into());
    }
    // Manifest: Signaturdatei eintragen (wie andere Programme)
    if let Some(m) = entries.iter_mut().find(|(n, _)| n == "META-INF/manifest.xml") {
        let t = String::from_utf8_lossy(&m.1).into_owned();
        if !t.contains("documentsignatures.xml") {
            if let Some(p) = t.rfind("</manifest:manifest>") {
                m.1 = format!("{}<manifest:file-entry manifest:full-path=\"META-INF/documentsignatures.xml\" manifest:media-type=\"\"/>{}", &t[..p], &t[p..]).into_bytes();
            }
        }
    }
    let h = Hash::Sha256;
    let id = format!("ID_{}", crate::ownwrite::crypt::hex(&crate::ownwrite::crypt::random_bytes(8)));
    let mut refs = String::new();
    for (n, d) in &entries {
        if !odf_signed_part(n) {
            continue;
        }
        let canon = n.ends_with(".xml") || n.ends_with(".rdf");
        let tr = if canon { format!("<Transform Algorithm=\"{C14N}\"/>") } else { String::new() };
        refs.push_str(&reference(&uri_enc(n), "", &tr, h, &odf_part_digest(n, d, h, canon)?));
    }
    let prop = format!("{id}_date");
    refs.push_str(&format!("<Reference URI=\"#{prop}\"><DigestMethod Algorithm=\"{}\"/><DigestValue>@@{prop}@@</DigestValue></Reference>", digest_uri(h)));
    let sig = format!(
        "<Signature xmlns=\"{DSIG}\" Id=\"{id}\"><SignedInfo><CanonicalizationMethod Algorithm=\"{C14N}\"/><SignatureMethod Algorithm=\"{}\"/>{refs}</SignedInfo><SignatureValue>@@sig@@</SignatureValue>{}<Object><SignatureProperties><SignatureProperty Id=\"{prop}\" Target=\"#{id}\"><dc:date xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{}</dc:date></SignatureProperty></SignatureProperties></Object></Signature>",
        sig_uri(&s.key),
        key_info(&s.cert),
        now_iso(now_ms)
    );
    let ns = "urn:oasis:names:tc:opendocument:xmlns:digitalsignature:1.0";
    let old = entries.iter().find(|(n, _)| n == ODF_SIG_FILE).map(|(_, d)| String::from_utf8_lossy(d).into_owned());
    let body = match old.as_deref().and_then(|o| o.rfind("</").map(|p| (o, p))) {
        Some((o, p)) if o.contains("document-signatures") => format!("{}{sig}{}", &o[..p], &o[p..]),
        _ => format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<document-signatures xmlns=\"{ns}\" version=\"1.2\">{sig}</document-signatures>"),
    };
    let body = fill_inner(&body, &prop)?;
    let body = sign_info(&body, s)?;
    entries.retain(|(n, _)| n != ODF_SIG_FILE);
    entries.push((ODF_SIG_FILE.to_string(), body.into_bytes()));
    pack(entries)
}

/// mimetype zuerst und unkomprimiert, alles andere komprimiert.
fn pack(entries: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let mut v: Vec<(String, Vec<u8>, bool)> = Vec::new();
    if let Some(m) = entries.iter().find(|(n, _)| n == "mimetype") {
        v.push((m.0.clone(), m.1.clone(), false));
    }
    for (n, d) in entries.into_iter().filter(|(n, _)| n != "mimetype") {
        v.push((n, d, true));
    }
    zip_write(&v)
}

/// Prüft die Signaturen eines ODT-Pakets.
pub fn verify_odt(pkg: &[u8]) -> Vec<SigInfo> {
    let Ok(entries) = zip_entries(pkg) else { return Vec::new() };
    let Some((_, xml)) = entries.iter().find(|(n, _)| n == ODF_SIG_FILE) else { return Vec::new() };
    let xml = String::from_utf8_lossy(xml).into_owned();
    let Ok(d) = Document::parse(xml.trim_start_matches('\u{feff}')) else {
        return vec![SigInfo { format: "ODT", status: Status::Invalid, detail: "Die Signaturdatei ist unlesbar.".into(), ..Default::default() }];
    };
    let mut out = Vec::new();
    for sig in d.descendants().filter(|n| n.has_tag_name((DSIG, "Signature"))) {
        let mut info = check_signature(&d, sig, "ODT", &|uri| entries.iter().find(|(n, _)| *n == uri).map(|(_, b)| b.clone()));
        if info.status == Status::Valid {
            // nicht erfasste Teile
            let refs: Vec<String> = sig.descendants().filter(|n| n.has_tag_name((DSIG, "Reference"))).filter_map(|r| r.attribute("URI")).map(uri_dec).collect();
            let extra: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).filter(|n| odf_signed_part(n) && !refs.iter().any(|r| r == n)).collect();
            if !extra.is_empty() {
                info.status = Status::Changed;
                info.detail = format!("Nach dem Signieren wurden Teile hinzugefügt: {}", extra.join(", "));
            }
        }
        if info.date.is_empty() {
            info.date = sig.descendants().find(|n| n.tag_name().name() == "date" || n.tag_name().name() == "SigningTime").and_then(|n| n.text()).unwrap_or("").trim().to_string();
        }
        out.push(info);
    }
    out
}

/// Entfernt alle Dokumentsignaturen aus einem ODT-Paket.
pub fn strip_odt(pkg: &[u8]) -> Result<Vec<u8>, String> {
    let mut entries = zip_entries(pkg)?;
    entries.retain(|(n, _)| n != ODF_SIG_FILE);
    if let Some(m) = entries.iter_mut().find(|(n, _)| n == "META-INF/manifest.xml") {
        let t = String::from_utf8_lossy(&m.1).into_owned();
        let t = t.replace("<manifest:file-entry manifest:full-path=\"META-INF/documentsignatures.xml\" manifest:media-type=\"\"/>", "");
        m.1 = t.into_bytes();
    }
    pack(entries)
}

/// Gemeinsame Prüfung einer XML-Signatur: Verweise, SignedInfo, Zertifikat. `part` liefert Paketteile nach Namen
/// (ohne führenden Schrägstrich).
fn check_signature(d: &Document, sig: Node, format: &'static str, part: &dyn Fn(&str) -> Option<Vec<u8>>) -> SigInfo {
    let mut info = SigInfo { format, ..Default::default() };
    let cert = sig
        .descendants()
        .find(|n| n.has_tag_name((DSIG, "X509Certificate")))
        .and_then(|n| n.text())
        .and_then(b64_dec)
        .and_then(|b| Cert::parse(&b).ok());
    let Some(si) = sig.children().find(|n| n.has_tag_name((DSIG, "SignedInfo"))) else {
        info.status = Status::Invalid;
        info.detail = "SignedInfo fehlt.".into();
        return info;
    };
    if let Some(c) = &cert {
        info.set_cert(c);
    }
    // Verweise prüfen
    let mut bad: Vec<String> = Vec::new();
    for r in si.children().filter(|n| n.has_tag_name((DSIG, "Reference"))) {
        if let Err(e) = check_reference(d, r, part) {
            bad.push(e);
        }
    }
    // Manifest-Verweise (OPC)
    for m in sig.descendants().filter(|n| n.has_tag_name((DSIG, "Manifest"))) {
        for r in m.children().filter(|n| n.has_tag_name((DSIG, "Reference"))) {
            if let Err(e) = check_reference(d, r, part) {
                bad.push(e);
            }
        }
    }
    let alg = si.children().find(|n| n.has_tag_name((DSIG, "SignatureMethod"))).and_then(|n| n.attribute("Algorithm")).unwrap_or("");
    let h = hash_of_uri(alg).unwrap_or(Hash::Sha256);
    let sv = sig.children().find(|n| n.has_tag_name((DSIG, "SignatureValue"))).and_then(|n| n.text()).and_then(b64_dec).unwrap_or_default();
    let canon = c14n::canon_elem(si);
    let sig_ok = cert.as_ref().and_then(|c| c.public_key().ok()).is_some_and(|k| k.verify(h, &h.digest(canon.as_bytes()), &sv));
    if cert.is_none() {
        info.status = Status::Invalid;
        info.detail = "Die Signatur enthält kein Zertifikat.".into();
    } else if !sig_ok {
        info.status = Status::Invalid;
        info.detail = "Der Signaturwert passt nicht zum Zertifikat (Signatur ungültig).".into();
    } else if !bad.is_empty() {
        info.status = Status::Changed;
        info.detail = format!("Das Dokument wurde nach dem Signieren geändert: {}", bad.join(", "));
    } else {
        info.status = Status::Valid;
    }
    info
}

fn check_reference(d: &Document, r: Node, part: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<(), String> {
    let uri = r.attribute("URI").unwrap_or("");
    let h = r.children().find(|n| n.has_tag_name((DSIG, "DigestMethod"))).and_then(|n| n.attribute("Algorithm")).and_then(hash_of_uri).unwrap_or(Hash::Sha256);
    let want = r.children().find(|n| n.has_tag_name((DSIG, "DigestValue"))).and_then(|n| n.text()).and_then(b64_dec).unwrap_or_default();
    let transforms: Vec<Node> = r.children().find(|n| n.has_tag_name((DSIG, "Transforms"))).map(|t| t.children().filter(|n| n.is_element()).collect()).unwrap_or_default();
    let name_shown = uri_dec(uri.split('?').next().unwrap_or(uri)).trim_start_matches('/').to_string();
    let got = if let Some(id) = uri.strip_prefix('#') {
        let n = by_id(d, id).ok_or_else(|| format!("{uri} fehlt"))?;
        h.digest(c14n::canon_elem(n).as_bytes())
    } else {
        let data = part(&name_shown).ok_or_else(|| format!("{name_shown} fehlt"))?;
        if let Some(rt) = transforms.iter().find(|t| t.attribute("Algorithm") == Some(REL_TRANSFORM)) {
            let ids: Vec<String> = rt.children().filter(|n| n.tag_name().name() == "RelationshipReference").filter_map(|n| n.attribute("SourceId")).map(str::to_string).collect();
            let types: Vec<String> = rt.children().filter(|n| n.tag_name().name() == "RelationshipsGroupReference").filter_map(|n| n.attribute("SourceType")).map(str::to_string).collect();
            h.digest(rel_transform(&data, &ids, &types).as_bytes())
        } else if transforms.iter().any(|t| t.attribute("Algorithm").is_some_and(|a| a.contains("c14n"))) {
            h.digest(&c14n::canon_bytes(&data).map_err(|_| format!("{name_shown} unlesbar"))?)
        } else {
            h.digest(&data)
        }
    };
    if crate::ownwrite::crypt::ct_eq(&got, &want) { Ok(()) } else { Err(name_shown) }
}

// ---------------------------------------------------------------- DOCX (OPC)

/// Beziehungs-Transformation (OPC Teil 2, 13.2.4.24) samt anschließendem Canonical XML: nur die Beziehungen mit den
/// genannten Kennungen bzw. Typen, nach Kennung sortiert, `TargetMode` ergänzt.
fn rel_transform(data: &[u8], ids: &[String], types: &[String]) -> String {
    let s = String::from_utf8_lossy(data);
    let mut rels: Vec<(String, String, String, String)> = Vec::new();
    if let Ok(d) = Document::parse(s.trim_start_matches('\u{feff}')) {
        for r in d.descendants().filter(|n| n.tag_name().name() == "Relationship") {
            let id = r.attribute("Id").unwrap_or("").to_string();
            let ty = r.attribute("Type").unwrap_or("").to_string();
            if ids.contains(&id) || types.contains(&ty) {
                rels.push((id, r.attribute("Target").unwrap_or("").to_string(), r.attribute("TargetMode").unwrap_or("Internal").to_string(), ty));
            }
        }
    }
    rels.sort();
    let ea = |v: &str| {
        let mut o = String::new();
        for c in v.chars() {
            match c {
                '&' => o.push_str("&amp;"),
                '<' => o.push_str("&lt;"),
                '"' => o.push_str("&quot;"),
                '\t' => o.push_str("&#x9;"),
                '\n' => o.push_str("&#xA;"),
                '\r' => o.push_str("&#xD;"),
                c => o.push(c),
            }
        }
        o
    };
    let mut out = format!("<Relationships xmlns=\"{PKG_RELS}\">");
    for (id, t, m, ty) in rels {
        out.push_str(&format!("<Relationship Id=\"{}\" Target=\"{}\" TargetMode=\"{}\" Type=\"{}\"></Relationship>", ea(&id), ea(&t), ea(&m), ea(&ty)));
    }
    out.push_str("</Relationships>");
    out
}

/// Inhaltstyp eines Teils nach `[Content_Types].xml`.
fn content_type(ct: &str, part: &str) -> String {
    let Ok(d) = Document::parse(ct.trim_start_matches('\u{feff}')) else { return String::new() };
    let pn = format!("/{part}");
    if let Some(o) = d.descendants().find(|n| n.tag_name().name() == "Override" && n.attribute("PartName").is_some_and(|p| p.eq_ignore_ascii_case(&pn))) {
        return o.attribute("ContentType").unwrap_or("").to_string();
    }
    let ext = part.rsplit_once('.').map(|x| x.1).unwrap_or("");
    d.descendants().find(|n| n.tag_name().name() == "Default" && n.attribute("Extension").is_some_and(|e| e.eq_ignore_ascii_case(ext))).and_then(|n| n.attribute("ContentType")).unwrap_or("").to_string()
}

fn opc_signed_part(n: &str) -> bool {
    n != "[Content_Types].xml" && !n.starts_with("_xmlsignatures/") && !n.ends_with('/')
}

/// Fügt einem DOCX-Paket eine OPC-Signatur hinzu (`_xmlsignatures/sigN.xml`).
pub fn sign_docx(pkg: &[u8], s: &Signer, now_ms: i64) -> Result<Vec<u8>, String> {
    let mut entries = zip_entries(pkg)?;
    if !entries.iter().any(|(n, _)| n == "[Content_Types].xml") {
        return Err("Das ist kein Word-Dokument (Inhaltstypen fehlen).".into());
    }
    let h = Hash::Sha256;
    // Ursprung der Signaturen und Beziehungen
    let get = |e: &Vec<(String, Vec<u8>)>, n: &str| e.iter().find(|(x, _)| x == n).map(|(_, d)| String::from_utf8_lossy(d).into_owned());
    let mut root_rels = get(&entries, "_rels/.rels").unwrap_or_else(|| format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{PKG_RELS}\"></Relationships>"));
    if !root_rels.contains(REL_ORIGIN) {
        if let Some(p) = root_rels.rfind("</Relationships>") {
            root_rels = format!("{}<Relationship Id=\"rIdOwnSig\" Type=\"{REL_ORIGIN}\" Target=\"_xmlsignatures/origin.sigs\"/>{}", &root_rels[..p], &root_rels[p..]);
        }
    }
    set(&mut entries, "_rels/.rels", root_rels.into_bytes());
    if get(&entries, "_xmlsignatures/origin.sigs").is_none() {
        set(&mut entries, "_xmlsignatures/origin.sigs", Vec::new());
    }
    let mut n = 1;
    while entries.iter().any(|(x, _)| *x == format!("_xmlsignatures/sig{n}.xml")) {
        n += 1;
    }
    let sig_name = format!("_xmlsignatures/sig{n}.xml");
    let mut origin_rels = get(&entries, "_xmlsignatures/_rels/origin.sigs.rels").unwrap_or_else(|| format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{PKG_RELS}\"></Relationships>"));
    if let Some(p) = origin_rels.rfind("</Relationships>") {
        origin_rels = format!("{}<Relationship Id=\"rIdSig{n}\" Type=\"{REL_SIG}\" Target=\"sig{n}.xml\"/>{}", &origin_rels[..p], &origin_rels[p..]);
    }
    set(&mut entries, "_xmlsignatures/_rels/origin.sigs.rels", origin_rels.into_bytes());
    // Inhaltstypen
    let mut ct = get(&entries, "[Content_Types].xml").unwrap_or_default();
    if !ct.contains("Extension=\"sigs\"") {
        if let Some(p) = ct.find("<Default ").or_else(|| ct.rfind("</Types>")) {
            ct = format!("{}<Default Extension=\"sigs\" ContentType=\"application/vnd.openxmlformats-package.digital-signature-origin\"/>{}", &ct[..p], &ct[p..]);
        }
    }
    if let Some(p) = ct.rfind("</Types>") {
        ct = format!("{}<Override PartName=\"/{sig_name}\" ContentType=\"application/vnd.openxmlformats-package.digital-signature-xmlsignature+xml\"/>{}", &ct[..p], &ct[p..]);
    }
    set(&mut entries, "[Content_Types].xml", ct.clone().into_bytes());
    // Verweise auf die Teile
    let mut refs = String::new();
    for (name, data) in &entries {
        if !opc_signed_part(name) {
            continue;
        }
        let typ = content_type(&ct, name);
        let uri = format!("/{}?ContentType={typ}", uri_enc(name));
        if name.ends_with(".rels") {
            let d = String::from_utf8_lossy(data);
            let mut ids = Vec::new();
            if let Ok(doc) = Document::parse(d.trim_start_matches('\u{feff}')) {
                for r in doc.descendants().filter(|n| n.tag_name().name() == "Relationship") {
                    if r.attribute("Type") != Some(REL_ORIGIN) {
                        ids.push(r.attribute("Id").unwrap_or("").to_string());
                    }
                }
            }
            let tr = format!(
                "<Transform Algorithm=\"{REL_TRANSFORM}\">{}</Transform><Transform Algorithm=\"{C14N}\"/>",
                ids.iter().map(|i| format!("<mdssi:RelationshipReference xmlns:mdssi=\"{MDSSI}\" SourceId=\"{}\"/>", esc(i))).collect::<String>()
            );
            refs.push_str(&reference(&uri, "", &tr, h, &h.digest(rel_transform(data, &ids, &[]).as_bytes())));
        } else {
            refs.push_str(&reference(&uri, "", "", h, &h.digest(data)));
        }
    }
    let when = now_iso(now_ms);
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Signature xmlns=\"{DSIG}\" Id=\"idPackageSignature\"><SignedInfo><CanonicalizationMethod Algorithm=\"{C14N}\"/><SignatureMethod Algorithm=\"{}\"/><Reference Type=\"http://www.w3.org/2000/09/xmldsig#Object\" URI=\"#idPackageObject\"><DigestMethod Algorithm=\"{}\"/><DigestValue>@@idPackageObject@@</DigestValue></Reference></SignedInfo><SignatureValue>@@sig@@</SignatureValue>{}<Object Id=\"idPackageObject\"><Manifest>{refs}</Manifest><SignatureProperties><SignatureProperty Id=\"idSignatureTime\" Target=\"#idPackageSignature\"><mdssi:SignatureTime xmlns:mdssi=\"{MDSSI}\"><mdssi:Format>YYYY-MM-DDThh:mm:ssTZD</mdssi:Format><mdssi:Value>{when}</mdssi:Value></mdssi:SignatureTime></SignatureProperty></SignatureProperties></Object></Signature>",
        sig_uri(&s.key),
        digest_uri(h),
        key_info(&s.cert)
    );
    let xml = fill_inner(&xml, "idPackageObject")?;
    let xml = sign_info(&xml, s)?;
    set(&mut entries, &sig_name, xml.into_bytes());
    let v: Vec<(String, Vec<u8>, bool)> = entries.into_iter().map(|(n, d)| (n, d, true)).collect();
    zip_write(&v)
}

fn set(entries: &mut Vec<(String, Vec<u8>)>, name: &str, data: Vec<u8>) {
    match entries.iter_mut().find(|(n, _)| n == name) {
        Some(e) => e.1 = data,
        None => entries.push((name.to_string(), data)),
    }
}

/// Prüft die OPC-Signaturen eines DOCX-Pakets.
pub fn verify_docx(pkg: &[u8]) -> Vec<SigInfo> {
    let Ok(entries) = zip_entries(pkg) else { return Vec::new() };
    let mut out = Vec::new();
    for (name, data) in entries.iter().filter(|(n, _)| n.starts_with("_xmlsignatures/") && n.ends_with(".xml")) {
        let s = String::from_utf8_lossy(data).into_owned();
        let Ok(d) = Document::parse(s.trim_start_matches('\u{feff}')) else {
            out.push(SigInfo { format: "DOCX", status: Status::Invalid, detail: format!("{name} ist unlesbar."), ..Default::default() });
            continue;
        };
        let root = d.root_element();
        if !root.has_tag_name((DSIG, "Signature")) {
            continue;
        }
        let mut info = check_signature(&d, root, "DOCX", &|p| entries.iter().find(|(n, _)| n.eq_ignore_ascii_case(p)).map(|(_, b)| b.clone()));
        info.date = root.descendants().find(|n| n.tag_name().name() == "Value" && n.tag_name().namespace() == Some(MDSSI)).and_then(|n| n.text()).unwrap_or("").trim().to_string();
        if info.status == Status::Valid {
            let refs: Vec<String> = root.descendants().filter(|n| n.has_tag_name((DSIG, "Reference"))).filter_map(|r| r.attribute("URI")).map(|u| uri_dec(u.split('?').next().unwrap_or(u)).trim_start_matches('/').to_ascii_lowercase()).collect();
            let extra: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).filter(|n| opc_signed_part(n) && !refs.contains(&n.to_ascii_lowercase())).collect();
            if !extra.is_empty() {
                info.status = Status::Partial;
                info.detail = format!("Nicht von der Signatur erfasst: {}", extra.join(", "));
            }
        }
        out.push(info);
    }
    out
}

/// Entfernt alle OPC-Signaturen aus einem DOCX-Paket.
pub fn strip_docx(pkg: &[u8]) -> Result<Vec<u8>, String> {
    let mut entries = zip_entries(pkg)?;
    entries.retain(|(n, _)| !n.starts_with("_xmlsignatures/"));
    for (n, d) in entries.iter_mut() {
        if n == "_rels/.rels" {
            let t = String::from_utf8_lossy(d).into_owned();
            if let Ok(doc) = Document::parse(t.trim_start_matches('\u{feff}')) {
                let mut t2 = t.clone();
                for r in doc.descendants().filter(|x| x.tag_name().name() == "Relationship" && x.attribute("Type") == Some(REL_ORIGIN)) {
                    if let Some(s) = t.get(r.range()) {
                        t2 = t2.replace(s, "");
                    }
                }
                *d = t2.into_bytes();
            }
        } else if n == "[Content_Types].xml" {
            let t = String::from_utf8_lossy(d).into_owned();
            if let Ok(doc) = Document::parse(t.trim_start_matches('\u{feff}')) {
                let mut t2 = t.clone();
                for r in doc.descendants().filter(|x| x.attribute("ContentType").is_some_and(|c| c.contains("digital-signature"))) {
                    if let Some(s) = t.get(r.range()) {
                        t2 = t2.replace(s, "");
                    }
                }
                *d = t2.into_bytes();
            }
        }
    }
    let v: Vec<(String, Vec<u8>, bool)> = entries.into_iter().map(|(n, d)| (n, d, true)).collect();
    zip_write(&v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_kodierung_und_beziehungstransformation() {
        assert_eq!(uri_enc("Pictures/a b.png"), "Pictures/a%20b.png");
        assert_eq!(uri_dec("Pictures/a%20b.png"), "Pictures/a b.png");
        assert_eq!(uri_dec("%"), "%");
        let rels = br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Type="t2" Target="b.xml" Id="rId2"/><Relationship Id="rId1" Type="t1" Target="a.xml" TargetMode="External"/></Relationships>"#;
        let t = rel_transform(rels, &["rId1".into(), "rId2".into()], &[]);
        assert_eq!(t, format!("<Relationships xmlns=\"{PKG_RELS}\"><Relationship Id=\"rId1\" Target=\"a.xml\" TargetMode=\"External\" Type=\"t1\"></Relationship><Relationship Id=\"rId2\" Target=\"b.xml\" TargetMode=\"Internal\" Type=\"t2\"></Relationship></Relationships>"));
        assert_eq!(rel_transform(rels, &["rId2".into()], &[]).matches("<Relationship ").count(), 1);
        assert!(rel_transform(b"kaputt", &[], &[]).starts_with("<Relationships"));
    }
}
