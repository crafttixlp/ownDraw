//! Kennwortschutz von Dateien:
//!
//! * **OpenDocument** (ODF 1.2/1.3): jeder Teil des Pakets (außer `mimetype` und `META-INF/`) wird roh komprimiert
//!   (Deflate), mit AES-256-CBC verschlüsselt und unkomprimiert abgelegt. Der Schlüssel entsteht mit PBKDF2-HMAC-SHA1 aus
//!   SHA-256(Kennwort); `manifest.xml` nennt Salz, Startvektor, Iterationen und die Prüfsumme SHA-256 über die ersten
//!   1024 Byte. Beim Lesen wird auch das ältere Verfahren (Blowfish-CFB, SHA-1) verstanden.
//! * **Office Open XML** (.docx): ECMA-376 „Agile Encryption“ (AES-256-CBC, SHA-512, 100 000 Runden) in einer
//!   Verbunddatei mit `EncryptionInfo`, `EncryptedPackage` und `\u{6}DataSpaces`; gelesen werden auch Dateien mit
//!   „Standard Encryption“ (AES-128-ECB, SHA-1) älterer Word-Fassungen.
//! * **Schreibschutz-Kennwort**: [`modify_hash`]/[`modify_check`] (Word-Verfahren SHA-512 mit Salz und Runden, als Text).

use super::cfb;
use super::text::{b64_dec, b64_enc};
use crate::ownwrite::crypt::{self, Hash};
use std::io::{Cursor, Read, Write};
use zip::write::SimpleFileOptions;

/// Fehlertext, wenn eine Datei ein Kennwort braucht (Aufrufer fragt dann nach).
pub const NEED_PASSWORD: &str = "Diese Datei ist mit einem Kennwort geschützt.";
/// Fehlertext bei falschem Kennwort.
pub const WRONG_PASSWORD: &str = "Das Kennwort ist falsch.";

/// Iterationen beim Schreiben (ODF).
const ODF_ITER: u32 = 100_000;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

// ---------------------------------------------------------------- OpenDocument

/// Teile des Pakets: (Name, Daten, war komprimiert?)
pub(crate) fn zip_entries(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut z = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|_| "Das Paket lässt sich nicht öffnen.".to_string())?;
    if z.len() > 20_000 {
        return Err("Die Datei enthält unplausibel viele Einträge.".into());
    }
    let mut out = Vec::new();
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        if e.is_dir() {
            continue;
        }
        let name = e.name().map(|n| n.to_string()).unwrap_or_default();
        let mut v = Vec::new();
        e.by_ref().take(512 << 20).read_to_end(&mut v).map_err(|e| e.to_string())?;
        out.push((name, v));
    }
    Ok(out)
}

pub(crate) fn zip_write(entries: &[(String, Vec<u8>, bool)]) -> Result<Vec<u8>, String> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (n, d, comp) in entries {
        z.start_file(n.as_str(), if *comp { deflated } else { stored }).map_err(|e| e.to_string())?;
        z.write_all(d).map_err(|e| e.to_string())?;
    }
    Ok(z.finish().map_err(|e| e.to_string())?.into_inner())
}

/// Ist das ODF-Paket verschlüsselt?
pub fn odf_encrypted(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"PK") {
        return false;
    }
    let Ok(mut z) = zip::ZipArchive::new(Cursor::new(bytes)) else { return false };
    let Ok(mut e) = z.by_name("META-INF/manifest.xml") else { return false };
    let mut s = String::new();
    let _ = e.by_ref().take(16 << 20).read_to_string(&mut s);
    s.contains("encryption-data")
}

fn manifest_ns() -> &'static str {
    "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"
}

/// Verschlüsselt ein (unverschlüsseltes) ODF-Paket mit dem Kennwort.
pub fn odf_encrypt(bytes: &[u8], pw: &str) -> Result<Vec<u8>, String> {
    odf_encrypt_iter(bytes, pw, ODF_ITER)
}

fn odf_encrypt_iter(bytes: &[u8], pw: &str, iter: u32) -> Result<Vec<u8>, String> {
    let entries = zip_entries(bytes)?;
    let manifest = entries.iter().find(|(n, _)| n == "META-INF/manifest.xml").map(|(_, d)| String::from_utf8_lossy(d).into_owned()).unwrap_or_default();
    let doc = roxmltree::Document::parse(&manifest).ok();
    // Einträge des Manifests: Pfad → (Medientyp, Version)
    let mut listed: Vec<(String, String, String)> = Vec::new();
    if let Some(d) = &doc {
        for n in d.descendants().filter(|n| n.tag_name().name() == "file-entry") {
            let a = |k: &str| n.attribute((manifest_ns(), k)).unwrap_or("").to_string();
            listed.push((a("full-path"), a("media-type"), a("version")));
        }
    }
    let mime = entries.iter().find(|(n, _)| n == "mimetype").map(|(_, d)| String::from_utf8_lossy(d).into_owned()).unwrap_or_else(|| "application/vnd.oasis.opendocument.text".into());
    if !listed.iter().any(|l| l.0 == "/") {
        listed.insert(0, ("/".into(), mime.clone(), "1.3".into()));
    }
    let start = crypt::sha256(pw.as_bytes());
    let mut out: Vec<(String, Vec<u8>, bool)> = vec![("mimetype".into(), mime.as_bytes().to_vec(), false)];
    let mut man = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"{}\" manifest:version=\"1.3\">", manifest_ns());
    if let Some((_, mt, v)) = listed.iter().find(|l| l.0 == "/") {
        let ver = if v.is_empty() { "1.3".to_string() } else { v.clone() };
        man.push_str(&format!("<manifest:file-entry manifest:full-path=\"/\" manifest:version=\"{}\" manifest:media-type=\"{}\"/>", esc(&ver), esc(mt)));
    }
    let mut enc_parts: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, data) in &entries {
        if name == "mimetype" || name.starts_with("META-INF/") || name == "Thumbnails/thumbnail.png" {
            continue;
        }
        let comp = miniz_oxide::deflate::compress_to_vec(data, 6);
        let salt = crypt::random_bytes(16);
        let iv = crypt::random_bytes(16);
        let key = crypt::pbkdf2(Hash::Sha1, &start, &salt, iter, 32);
        let check = crypt::sha256(&comp[..comp.len().min(1024)]);
        let enc = crypt::aes_cbc_encrypt(&key, &iv, &crypt::pad_pkcs7(&comp, 16)).ok_or("Verschlüsselung fehlgeschlagen")?;
        let mt = listed.iter().find(|l| &l.0 == name).map(|l| l.1.clone()).unwrap_or_default();
        man.push_str(&format!(
            "<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\" manifest:size=\"{}\"><manifest:encryption-data manifest:checksum-type=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0#sha256-1k\" manifest:checksum=\"{}\"><manifest:algorithm manifest:algorithm-name=\"http://www.w3.org/2001/04/xmlenc#aes256-cbc\" manifest:initialisation-vector=\"{}\"/><manifest:start-key-generation manifest:start-key-generation-name=\"http://www.w3.org/2000/09/xmldsig#sha256\" manifest:key-size=\"32\"/><manifest:key-derivation manifest:key-derivation-name=\"PBKDF2\" manifest:key-size=\"32\" manifest:iteration-count=\"{iter}\" manifest:salt=\"{}\"/></manifest:encryption-data></manifest:file-entry>",
            esc(name),
            esc(&mt),
            data.len(),
            b64_enc(&check),
            b64_enc(&iv),
            b64_enc(&salt)
        ));
        enc_parts.push((name.clone(), enc));
    }
    // Weitere Dateien aus META-INF (z. B. Signaturen) unverändert übernehmen
    for (name, data) in &entries {
        if name.starts_with("META-INF/") && name != "META-INF/manifest.xml" {
            out.push((name.clone(), data.clone(), true));
            man.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"\"/>", esc(name)));
        }
    }
    man.push_str("</manifest:manifest>");
    out.push(("META-INF/manifest.xml".into(), man.into_bytes(), true));
    for (n, d) in enc_parts {
        out.push((n, d, false));
    }
    zip_write(&out)
}

/// Entschlüsselt ein ODF-Paket; liefert ein gewöhnliches Paket. Falsches Kennwort: [`WRONG_PASSWORD`].
pub fn odf_decrypt(bytes: &[u8], pw: &str) -> Result<Vec<u8>, String> {
    let entries = zip_entries(bytes)?;
    let manifest = entries.iter().find(|(n, _)| n == "META-INF/manifest.xml").map(|(_, d)| String::from_utf8_lossy(d).into_owned()).ok_or("Im Paket fehlt META-INF/manifest.xml.")?;
    let doc = roxmltree::Document::parse(&manifest).map_err(|e| format!("manifest.xml ist fehlerhaft: {e}"))?;
    let ns = manifest_ns();
    let mut out: Vec<(String, Vec<u8>, bool)> = Vec::new();
    let mut man = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?><manifest:manifest xmlns:manifest=\"{ns}\" manifest:version=\"1.3\">");
    let mut any = false;
    if let Some((_, m)) = entries.iter().find(|(n, _)| n == "mimetype") {
        out.push(("mimetype".into(), m.clone(), false));
    }
    let mut done: Vec<String> = Vec::new();
    for fe in doc.descendants().filter(|n| n.tag_name().name() == "file-entry") {
        let path = fe.attribute((ns, "full-path")).unwrap_or("").to_string();
        let mt = fe.attribute((ns, "media-type")).unwrap_or("");
        let ver = fe.attribute((ns, "version"));
        man.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{}\"{}/>", esc(&path), esc(mt), ver.map(|v| format!(" manifest:version=\"{}\"", esc(v))).unwrap_or_default()));
        let Some(ed) = fe.children().find(|n| n.tag_name().name() == "encryption-data") else { continue };
        let Some((_, data)) = entries.iter().find(|(n, _)| *n == path) else { continue };
        any = true;
        let ch = |tag: &str| ed.children().find(|n| n.tag_name().name() == tag);
        let alg = ch("algorithm").and_then(|n| n.attribute((ns, "algorithm-name"))).unwrap_or("Blowfish CFB");
        let iv = ch("algorithm").and_then(|n| n.attribute((ns, "initialisation-vector"))).and_then(b64_dec).unwrap_or_default();
        let kd = ch("key-derivation");
        let salt = kd.and_then(|n| n.attribute((ns, "salt"))).and_then(b64_dec).unwrap_or_default();
        let iter: u32 = kd.and_then(|n| n.attribute((ns, "iteration-count"))).and_then(|v| v.parse().ok()).unwrap_or(1024).min(10_000_000);
        let aes = alg.contains("aes");
        let ksize: usize = kd.and_then(|n| n.attribute((ns, "key-size"))).and_then(|v| v.parse().ok()).unwrap_or(if aes { 32 } else { 16 }).clamp(1, 64);
        let skg = ch("start-key-generation").and_then(|n| n.attribute((ns, "start-key-generation-name"))).unwrap_or("SHA1");
        let start = if skg.to_ascii_lowercase().contains("sha256") { crypt::sha256(pw.as_bytes()).to_vec() } else { crypt::sha1(pw.as_bytes()).to_vec() };
        let key = crypt::pbkdf2(Hash::Sha1, &start, &salt, iter, ksize);
        let plain_c = if aes {
            let k = if [16, 24, 32].contains(&key.len()) { key.clone() } else { return Err("Unbekannte Schlüssellänge".into()) };
            let raw = crypt::aes_cbc_decrypt(&k, &iv, data).ok_or("Entschlüsselung fehlgeschlagen")?;
            raw
        } else {
            crypt::blowfish_cfb(&key, &iv, data, false)
        };
        // Prüfsumme über die ersten 1024 Byte des komprimierten Klartexts
        let ctype = ed.attribute((ns, "checksum-type")).unwrap_or("").to_ascii_lowercase();
        let want = ed.attribute((ns, "checksum")).and_then(b64_dec);
        let unpadded = if aes { crypt::unpad_pkcs7(&plain_c, 16) } else { Some(plain_c.clone()) };
        if let Some(want) = want {
            let h = |d: &[u8]| -> Vec<u8> {
                let d = &d[..d.len().min(1024)];
                if ctype.contains("sha256") { crypt::sha256(d).to_vec() } else { crypt::sha1(d).to_vec() }
            };
            let ok = unpadded.as_deref().is_some_and(|u| crypt::ct_eq(&h(u), &want)) || crypt::ct_eq(&h(&plain_c), &want);
            if !ok {
                return Err(WRONG_PASSWORD.into());
            }
        } else if aes && unpadded.is_none() {
            return Err(WRONG_PASSWORD.into());
        }
        let comp = unpadded.unwrap_or(plain_c);
        let plain = miniz_oxide::inflate::decompress_to_vec_with_limit(&comp, 512 << 20).unwrap_or(comp);
        out.push((path.clone(), plain, true));
        done.push(path);
    }
    if !any {
        return Ok(bytes.to_vec());
    }
    man.push_str("</manifest:manifest>");
    out.push(("META-INF/manifest.xml".into(), man.into_bytes(), true));
    for (n, d) in &entries {
        if n != "mimetype" && n != "META-INF/manifest.xml" && !done.contains(n) {
            out.push((n.clone(), d.clone(), true));
        }
    }
    zip_write(&out)
}

// ---------------------------------------------------------------- Office Open XML (Agile)

const BK_VERIFIER_INPUT: [u8; 8] = [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79];
const BK_VERIFIER_VALUE: [u8; 8] = [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e];
const BK_KEY_VALUE: [u8; 8] = [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6];
const BK_HMAC_KEY: [u8; 8] = [0x5f, 0xb2, 0xad, 0x01, 0x0c, 0xb9, 0xe1, 0xf6];
const BK_HMAC_VALUE: [u8; 8] = [0xa0, 0x67, 0x7f, 0x02, 0xb2, 0x2c, 0x84, 0x33];
const SEGMENT: usize = 4096;

fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
}

/// H_n aus Salz und Kennwort mit `spin` Runden (Iterator vor dem Hash).
fn agile_hash(h: Hash, salt: &[u8], pw: &str, spin: u32) -> Vec<u8> {
    let mut x = h.digest_parts(&[salt, &utf16le(pw)]);
    for i in 0..spin {
        x = h.digest_parts(&[&i.to_le_bytes(), &x]);
    }
    x
}

/// Schlüssel für einen Blockschlüssel: H(H_n + block), auf `bytes` gekürzt bzw. mit 0x36 aufgefüllt.
fn agile_key(h: Hash, hn: &[u8], block: &[u8], bytes: usize) -> Vec<u8> {
    let mut k = h.digest_parts(&[hn, block]);
    k.resize(bytes, 0x36);
    k
}

fn fit(mut v: Vec<u8>, n: usize, fill: u8) -> Vec<u8> {
    v.resize(n, fill);
    v
}

/// Ist das eine kennwortgeschützte Office-Datei (Verbunddatei mit `EncryptionInfo`)?
pub fn ooxml_encrypted(bytes: &[u8]) -> bool {
    cfb::is_cfb(bytes) && cfb::Cfb::open(bytes).ok().is_some_and(|c| c.read("EncryptionInfo").is_some() && c.read("EncryptedPackage").is_some())
}

/// Verschlüsselt ein Office-Paket (ZIP) mit Agile Encryption.
pub fn ooxml_encrypt(pkg: &[u8], pw: &str) -> Vec<u8> {
    ooxml_encrypt_spin(pkg, pw, 100_000)
}

fn ooxml_encrypt_spin(pkg: &[u8], pw: &str, spin: u32) -> Vec<u8> {
    let h = Hash::Sha512;
    let key_salt = crypt::random_bytes(16);
    let pw_salt = crypt::random_bytes(16);
    let secret = crypt::random_bytes(32);
    // Paket in Abschnitten zu 4096 Byte
    let mut ep = (pkg.len() as u64).to_le_bytes().to_vec();
    for (i, seg) in pkg.chunks(SEGMENT).enumerate() {
        let iv = fit(h.digest_parts(&[&key_salt, &(i as u32).to_le_bytes()]), 16, 0x36);
        let mut s = seg.to_vec();
        s.resize(s.len().div_ceil(16) * 16, 0);
        ep.extend_from_slice(&crypt::aes_cbc_encrypt(&secret, &iv, &s).unwrap_or_default());
    }
    // Datenintegrität
    let hmac_key = crypt::random_bytes(64);
    let iv1 = fit(h.digest_parts(&[&key_salt, &BK_HMAC_KEY]), 16, 0x36);
    let enc_hmac_key = crypt::aes_cbc_encrypt(&secret, &iv1, &hmac_key).unwrap_or_default();
    let hv = crypt::hmac(h, &hmac_key, &ep);
    let iv2 = fit(h.digest_parts(&[&key_salt, &BK_HMAC_VALUE]), 16, 0x36);
    let enc_hmac_val = crypt::aes_cbc_encrypt(&secret, &iv2, &hv).unwrap_or_default();
    // Kennwort-Schlüssel
    let hn = agile_hash(h, &pw_salt, pw, spin);
    let verifier = crypt::random_bytes(16);
    let e_vin = crypt::aes_cbc_encrypt(&agile_key(h, &hn, &BK_VERIFIER_INPUT, 32), &pw_salt, &verifier).unwrap_or_default();
    let e_vval = crypt::aes_cbc_encrypt(&agile_key(h, &hn, &BK_VERIFIER_VALUE, 32), &pw_salt, &h.digest(&verifier)).unwrap_or_default();
    let e_key = crypt::aes_cbc_encrypt(&agile_key(h, &hn, &BK_KEY_VALUE, 32), &pw_salt, &secret).unwrap_or_default();
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<encryption xmlns=\"http://schemas.microsoft.com/office/2006/encryption\" xmlns:p=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\" xmlns:c=\"http://schemas.microsoft.com/office/2006/keyEncryptor/certificate\"><keyData saltSize=\"16\" blockSize=\"16\" keyBits=\"256\" hashSize=\"64\" cipherAlgorithm=\"AES\" cipherChaining=\"ChainingModeCBC\" hashAlgorithm=\"SHA512\" saltValue=\"{}\"/><dataIntegrity encryptedHmacKey=\"{}\" encryptedHmacValue=\"{}\"/><keyEncryptors><keyEncryptor uri=\"http://schemas.microsoft.com/office/2006/keyEncryptor/password\"><p:encryptedKey spinCount=\"{spin}\" saltSize=\"16\" blockSize=\"16\" keyBits=\"256\" hashSize=\"64\" cipherAlgorithm=\"AES\" cipherChaining=\"ChainingModeCBC\" hashAlgorithm=\"SHA512\" saltValue=\"{}\" encryptedVerifierHashInput=\"{}\" encryptedVerifierHashValue=\"{}\" encryptedKeyValue=\"{}\"/></keyEncryptor></keyEncryptors></encryption>",
        b64_enc(&key_salt),
        b64_enc(&enc_hmac_key),
        b64_enc(&enc_hmac_val),
        b64_enc(&pw_salt),
        b64_enc(&e_vin),
        b64_enc(&e_vval),
        b64_enc(&e_key)
    );
    let mut info = vec![4, 0, 4, 0, 0x40, 0, 0, 0];
    info.extend_from_slice(xml.as_bytes());
    let ds = dataspaces();
    let mut streams: Vec<(&str, &[u8])> = vec![("EncryptionInfo", &info), ("EncryptedPackage", &ep)];
    for (n, d) in &ds {
        streams.push((n.as_str(), d));
    }
    cfb::write(&streams)
}

fn lp4(s: &str) -> Vec<u8> {
    let u = utf16le(s);
    let mut v = (u.len() as u32).to_le_bytes().to_vec();
    v.extend_from_slice(&u);
    while v.len() % 4 != 0 {
        v.push(0);
    }
    v
}

/// Die Ströme `\u{6}DataSpaces/…` (MS-OFFCRYPTO 2.1), die Word bei verschlüsselten Paketen erwartet.
fn dataspaces() -> Vec<(String, Vec<u8>)> {
    let ver = |v: &mut Vec<u8>| {
        for _ in 0..3 {
            v.extend_from_slice(&1u16.to_le_bytes());
            v.extend_from_slice(&0u16.to_le_bytes());
        }
    };
    let mut version = lp4("Microsoft.Container.DataSpaces");
    ver(&mut version);
    let mut entry = 1u32.to_le_bytes().to_vec();
    entry.extend_from_slice(&0u32.to_le_bytes());
    entry.extend_from_slice(&lp4("EncryptedPackage"));
    entry.extend_from_slice(&lp4("StrongEncryptionDataSpace"));
    let mut map = 8u32.to_le_bytes().to_vec();
    map.extend_from_slice(&1u32.to_le_bytes());
    map.extend_from_slice(&((entry.len() + 4) as u32).to_le_bytes());
    map.extend_from_slice(&entry);
    let mut def = 8u32.to_le_bytes().to_vec();
    def.extend_from_slice(&1u32.to_le_bytes());
    def.extend_from_slice(&lp4("StrongEncryptionTransform"));
    let id = lp4("{FF9A3F03-56EF-4613-BDD5-5A41C1D07246}");
    let mut prim = ((8 + id.len()) as u32).to_le_bytes().to_vec();
    prim.extend_from_slice(&1u32.to_le_bytes());
    prim.extend_from_slice(&id);
    prim.extend_from_slice(&lp4("Microsoft.Container.EncryptionTransform"));
    ver(&mut prim);
    prim.extend_from_slice(&0u32.to_le_bytes());
    prim.extend_from_slice(&0u32.to_le_bytes());
    prim.extend_from_slice(&0u32.to_le_bytes());
    prim.extend_from_slice(&4u32.to_le_bytes());
    vec![
        ("\u{6}DataSpaces/Version".into(), version),
        ("\u{6}DataSpaces/DataSpaceMap".into(), map),
        ("\u{6}DataSpaces/DataSpaceInfo/StrongEncryptionDataSpace".into(), def),
        ("\u{6}DataSpaces/TransformInfo/StrongEncryptionTransform/\u{6}Primary".into(), prim),
    ]
}

/// Entschlüsselt eine kennwortgeschützte Office-Datei; liefert das ZIP-Paket.
pub fn ooxml_decrypt(bytes: &[u8], pw: &str) -> Result<Vec<u8>, String> {
    let c = cfb::Cfb::open(bytes)?;
    let info = c.read("EncryptionInfo").ok_or("EncryptionInfo fehlt")?;
    let ep = c.read("EncryptedPackage").ok_or("EncryptedPackage fehlt")?;
    if info.len() < 8 || ep.len() < 8 {
        return Err("Verschlüsselungsangaben sind unvollständig.".into());
    }
    let (major, minor) = (u16::from_le_bytes([info[0], info[1]]), u16::from_le_bytes([info[2], info[3]]));
    let size = u64::from_le_bytes(ep[..8].try_into().unwrap_or([0; 8])) as usize;
    if major == 4 && minor == 4 {
        agile_decrypt(&info[8..], &ep, size, pw)
    } else if (2..=4).contains(&major) && minor == 2 {
        standard_decrypt(&info[8..], &ep[8..], size, pw)
    } else {
        Err(format!("Unbekanntes Verschlüsselungsverfahren (Version {major}.{minor})."))
    }
}

fn agile_decrypt(xml: &[u8], ep: &[u8], size: usize, pw: &str) -> Result<Vec<u8>, String> {
    let s = String::from_utf8_lossy(xml);
    let s = s.trim_start_matches('\u{feff}');
    let d = roxmltree::Document::parse(s).map_err(|e| format!("EncryptionInfo: {e}"))?;
    let kd = d.descendants().find(|n| n.tag_name().name() == "keyData").ok_or("keyData fehlt")?;
    let ek = d.descendants().find(|n| n.tag_name().name() == "encryptedKey").ok_or("Kein Kennwort-Schlüssel in der Datei (Zertifikatsschutz wird nicht unterstützt).")?;
    let b64 = |n: roxmltree::Node, k: &str| n.attribute(k).and_then(b64_dec).unwrap_or_default();
    let num = |n: roxmltree::Node, k: &str, def: u32| n.attribute(k).and_then(|v| v.parse().ok()).unwrap_or(def);
    let hk = Hash::from_name(kd.attribute("hashAlgorithm").unwrap_or("SHA1")).ok_or("Unbekanntes Hashverfahren")?;
    let hp = Hash::from_name(ek.attribute("hashAlgorithm").unwrap_or("SHA1")).ok_or("Unbekanntes Hashverfahren")?;
    if !ek.attribute("cipherAlgorithm").unwrap_or("AES").eq_ignore_ascii_case("AES") || !kd.attribute("cipherAlgorithm").unwrap_or("AES").eq_ignore_ascii_case("AES") {
        return Err("Nur AES-Verschlüsselung wird unterstützt.".into());
    }
    let kbits = (num(ek, "keyBits", 256) / 8) as usize;
    let kd_bits = (num(kd, "keyBits", 256) / 8) as usize;
    let bs = num(kd, "blockSize", 16) as usize;
    let spin = num(ek, "spinCount", 100000).min(10_000_000);
    let pw_salt = b64(ek, "saltValue");
    let hn = agile_hash(hp, &pw_salt, pw, spin);
    let dec = |key: &[u8], data: &[u8]| crypt::aes_cbc_decrypt(key, &fit(pw_salt.clone(), 16, 0), data).ok_or_else(|| "Unbekannte Schlüssellänge".to_string());
    let vin = dec(&agile_key(hp, &hn, &BK_VERIFIER_INPUT, kbits), &b64(ek, "encryptedVerifierHashInput"))?;
    let vval = dec(&agile_key(hp, &hn, &BK_VERIFIER_VALUE, kbits), &b64(ek, "encryptedVerifierHashValue"))?;
    let salt_size = num(ek, "saltSize", 16) as usize;
    let want = hp.digest(&vin[..vin.len().min(salt_size)]);
    if vval.len() < want.len() || !crypt::ct_eq(&vval[..want.len()], &want) {
        return Err(WRONG_PASSWORD.into());
    }
    let mut secret = dec(&agile_key(hp, &hn, &BK_KEY_VALUE, kbits), &b64(ek, "encryptedKeyValue"))?;
    secret.truncate(kd_bits);
    let key_salt = b64(kd, "saltValue");
    let mut out = Vec::with_capacity(size.min(ep.len()));
    for (i, seg) in ep[8..].chunks(SEGMENT).enumerate() {
        let iv = fit(hk.digest_parts(&[&key_salt, &(i as u32).to_le_bytes()]), bs.max(16), 0x36);
        out.extend_from_slice(&crypt::aes_cbc_decrypt(&secret, &iv[..16], seg).ok_or("Unbekannte Schlüssellänge")?);
    }
    if size <= out.len() {
        out.truncate(size);
    }
    // Datenintegrität prüfen, wenn vorhanden
    if let Some(di) = d.descendants().find(|n| n.tag_name().name() == "dataIntegrity") {
        let iv1 = fit(hk.digest_parts(&[&key_salt, &BK_HMAC_KEY]), 16, 0x36);
        let iv2 = fit(hk.digest_parts(&[&key_salt, &BK_HMAC_VALUE]), 16, 0x36);
        if let (Some(k), Some(v)) = (crypt::aes_cbc_decrypt(&secret, &iv1, &b64(di, "encryptedHmacKey")), crypt::aes_cbc_decrypt(&secret, &iv2, &b64(di, "encryptedHmacValue"))) {
            let hl = hk.len();
            if k.len() >= hl && v.len() >= hl {
                let calc = crypt::hmac(hk, &k[..hl], ep);
                if !crypt::ct_eq(&calc, &v[..hl]) {
                    return Err("Die Datei wurde nach dem Verschlüsseln verändert (Prüfsumme stimmt nicht).".into());
                }
            }
        }
    }
    Ok(out)
}

fn standard_decrypt(info: &[u8], data: &[u8], size: usize, pw: &str) -> Result<Vec<u8>, String> {
    // EncryptionHeader: Flags, Größe, dann Header (AlgID, AlgIDHash, KeySize …), danach Verifier
    let u32_at = |o: usize| info.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]])).unwrap_or(0);
    // `info` beginnt bei EncryptionHeaderSize (Version und Flags hat der Aufrufer übersprungen)
    let hsize = (u32_at(0) as usize).min(info.len());
    let key_bits = u32_at(4 + 16) as usize;
    let vo = 4 + hsize;
    let salt_size = u32_at(vo) as usize;
    let salt = info.get(vo + 4..vo + 4 + salt_size.min(16)).ok_or("Verifier fehlt")?.to_vec();
    let ev = info.get(vo + 20..vo + 36).ok_or("Verifier fehlt")?;
    let evh = info.get(vo + 40..(vo + 72).min(info.len())).ok_or("Verifier fehlt")?;
    let kbytes = if key_bits == 0 { 16 } else { (key_bits / 8).clamp(16, 32) };
    // Schlüssel nach MS-OFFCRYPTO 2.3.4.7 (SHA-1, 50 000 Runden, Block 0)
    let hn = agile_hash(Hash::Sha1, &salt, pw, 50_000);
    let hf = Hash::Sha1.digest_parts(&[&hn, &0u32.to_le_bytes()]);
    let mut x1 = [0x36u8; 64];
    let mut x2 = [0x5cu8; 64];
    for i in 0..20 {
        x1[i] ^= hf[i];
        x2[i] ^= hf[i];
    }
    let mut dk = crypt::sha1(&x1).to_vec();
    dk.extend_from_slice(&crypt::sha1(&x2));
    dk.truncate(kbytes);
    let v = crypt::aes_ecb_decrypt(&dk, ev).ok_or("Unbekannte Schlüssellänge")?;
    let vh = crypt::aes_ecb_decrypt(&dk, &evh[..evh.len() / 16 * 16]).ok_or("Unbekannte Schlüssellänge")?;
    if vh.len() < 20 || !crypt::ct_eq(&crypt::sha1(&v), &vh[..20]) {
        return Err(WRONG_PASSWORD.into());
    }
    let mut out = crypt::aes_ecb_decrypt(&dk, &data[..data.len() / 16 * 16]).ok_or("Unbekannte Schlüssellänge")?;
    if size <= out.len() {
        out.truncate(size);
    }
    Ok(out)
}

// ---------------------------------------------------------------- Schreibschutz-Kennwort

/// Hash für ein Schreibschutz-Kennwort im Word-Verfahren (SHA-512, 100 000 Runden), gespeichert als
/// `sha512$Runden$Salz$Hash` (Base64) – so lässt er sich unverändert als `w:writeProtection` schreiben.
/// Leeres Kennwort = leerer Text.
pub fn modify_hash(pw: &str) -> String {
    if pw.is_empty() {
        return String::new();
    }
    let salt = crypt::random_bytes(16);
    let spin = 100_000;
    format!("sha512${spin}${}${}", b64_enc(&salt), b64_enc(&word_protect_hash(pw, &salt, spin)))
}

/// Teile eines gespeicherten Schreibschutz-Hashs: (Verfahren, Runden, Salz, Hash).
pub fn modify_parts(stored: &str) -> Option<(String, u32, Vec<u8>, Vec<u8>)> {
    let p: Vec<&str> = stored.split('$').collect();
    if p.len() != 4 {
        return None;
    }
    Some((p[0].to_string(), p[1].parse().ok()?, b64_dec(p[2])?, b64_dec(p[3])?))
}

/// Passt `pw` zum gespeicherten Schreibschutz-Hash?
pub fn modify_check(stored: &str, pw: &str) -> bool {
    let Some((alg, iter, salt, h)) = modify_parts(stored) else { return false };
    let iter = iter.min(10_000_000);
    match alg.as_str() {
        "sha512" => crypt::ct_eq(&word_protect_hash(pw, &salt, iter), &h),
        "pbkdf2-sha256" => crypt::ct_eq(&crypt::pbkdf2(Hash::Sha256, pw.as_bytes(), &salt, iter, h.len()), &h),
        _ => false,
    }
}

/// Word-Hash für `w:writeProtection` (SHA-512, Salz + Kennwort UTF-16, dann `spin` Runden H(vorher + Zähler)).
pub fn word_protect_hash(pw: &str, salt: &[u8], spin: u32) -> Vec<u8> {
    let h = Hash::Sha512;
    let mut x = h.digest_parts(&[salt, &utf16le(pw)]);
    for i in 0..spin {
        x = h.digest_parts(&[&x, &i.to_le_bytes()]);
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::{docx, odt, text};

    fn sample() -> (crate::ownwrite::Doc, super::super::Images) {
        text::fixtures::rich_doc()
    }

    #[test]
    fn odt_mit_kennwort_rundreise() {
        let (d, imgs) = sample();
        let plain = odt::export(&d, &imgs).unwrap();
        let enc = odf_encrypt_iter(&plain, "Geheim ä", 1000).unwrap();
        assert!(odf_encrypted(&enc));
        assert!(!odf_encrypted(&plain));
        assert!(odt::import(&enc).is_err(), "ohne Kennwort nicht lesbar");
        assert_eq!(odf_decrypt(&enc, "falsch").unwrap_err(), WRONG_PASSWORD);
        let back = odf_decrypt(&enc, "Geheim ä").unwrap();
        let (d2, imgs2) = odt::import(&back).unwrap();
        assert_eq!(text::fixtures::all_text(&d2), text::fixtures::all_text(&odt::import(&plain).unwrap().0));
        assert_eq!(imgs2.len(), odt::import(&plain).unwrap().1.len());
        // mimetype bleibt erster, unverschlüsselter Eintrag
        let mut z = zip::ZipArchive::new(Cursor::new(&enc[..])).unwrap();
        assert_eq!(z.by_index(0).unwrap().name().unwrap(), "mimetype");
        // Manifest nennt die Verfahren
        let mut m = String::new();
        z.by_name("META-INF/manifest.xml").unwrap().read_to_string(&mut m).unwrap();
        assert!(m.contains("aes256-cbc") && m.contains("PBKDF2") && m.contains("sha256-1k"));
    }

    #[test]
    fn odt_blowfish_lesen() {
        // Ein Teil nach dem älteren Verfahren (Blowfish-CFB, SHA-1) von Hand verschlüsselt
        let content = b"<?xml version=\"1.0\"?><office:document-content xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"><office:body><office:text><text:p>Altes Verfahren</text:p></office:text></office:body></office:document-content>";
        let comp = miniz_oxide::deflate::compress_to_vec(content, 6);
        let (salt, iv) = (vec![3u8; 16], vec![9u8; 8]);
        let key = crypt::pbkdf2(Hash::Sha1, &crypt::sha1(b"pw"), &salt, 1024, 16);
        let enc = crypt::blowfish_cfb(&key, &iv, &comp, true);
        let man = format!("<?xml version=\"1.0\"?><manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\"><manifest:file-entry manifest:full-path=\"/\" manifest:media-type=\"application/vnd.oasis.opendocument.text\"/><manifest:file-entry manifest:full-path=\"content.xml\" manifest:media-type=\"text/xml\" manifest:size=\"{}\"><manifest:encryption-data manifest:checksum-type=\"SHA1/1K\" manifest:checksum=\"{}\"><manifest:algorithm manifest:algorithm-name=\"Blowfish CFB\" manifest:initialisation-vector=\"{}\"/><manifest:key-derivation manifest:key-derivation-name=\"PBKDF2\" manifest:iteration-count=\"1024\" manifest:salt=\"{}\"/></manifest:encryption-data></manifest:file-entry></manifest:manifest>", content.len(), b64_enc(&crypt::sha1(&comp)), b64_enc(&iv), b64_enc(&salt));
        let z = zip_write(&[("mimetype".into(), b"application/vnd.oasis.opendocument.text".to_vec(), false), ("META-INF/manifest.xml".into(), man.into_bytes(), true), ("content.xml".into(), enc, false)]).unwrap();
        assert!(odf_encrypted(&z));
        assert_eq!(odf_decrypt(&z, "nein").unwrap_err(), WRONG_PASSWORD);
        let (d, _) = odt::import(&odf_decrypt(&z, "pw").unwrap()).unwrap();
        assert!(text::fixtures::all_text(&d).contains("Altes Verfahren"));
    }

    #[test]
    fn docx_mit_kennwort_rundreise() {
        let (d, imgs) = sample();
        let plain = docx::export(&d, &imgs).unwrap();
        let enc = ooxml_encrypt_spin(&plain, "Passwort", 1000);
        assert!(ooxml_encrypted(&enc));
        assert!(!ooxml_encrypted(&plain));
        assert_eq!(ooxml_decrypt(&enc, "x").unwrap_err(), WRONG_PASSWORD);
        let back = ooxml_decrypt(&enc, "Passwort").unwrap();
        assert_eq!(back, plain);
        let c = cfb::Cfb::open(&enc).unwrap();
        assert!(c.read("\u{6}DataSpaces/DataSpaceMap").is_some());
        // verändertes Paket fällt auf
        let mut bad = enc.clone();
        let c = cfb::Cfb::open(&enc).unwrap();
        let ep = c.read("EncryptedPackage").unwrap();
        let pos = bad.windows(32).position(|w| w == &ep[100..132]).unwrap();
        bad[pos] ^= 1;
        assert!(ooxml_decrypt(&bad, "Passwort").is_err());
    }

    #[test]
    fn standard_verschluesselung_lesen() {
        // Datei nach „Standard Encryption“ selbst bauen (AES-128-ECB, SHA-1, 50 000 Runden)
        let pkg = b"PK-Inhalt der Datei, laenger als ein Block.".to_vec();
        let salt = [7u8; 16];
        let hn = agile_hash(Hash::Sha1, &salt, "abc", 50_000);
        let hf = Hash::Sha1.digest_parts(&[&hn, &0u32.to_le_bytes()]);
        let mut x1 = [0x36u8; 64];
        for i in 0..20 {
            x1[i] ^= hf[i];
        }
        let key = crypt::sha1(&x1)[..16].to_vec();
        let verifier = [5u8; 16];
        let mut vh = crypt::sha1(&verifier).to_vec();
        vh.resize(32, 0);
        let mut info = vec![3, 0, 2, 0, 0x24, 0, 0, 0];
        let header_len = 32u32;
        info.extend_from_slice(&header_len.to_le_bytes());
        let mut hdr = vec![0u8; 32];
        hdr[8..12].copy_from_slice(&0x660Eu32.to_le_bytes());
        hdr[16..20].copy_from_slice(&128u32.to_le_bytes());
        info.extend_from_slice(&hdr);
        info.extend_from_slice(&16u32.to_le_bytes());
        info.extend_from_slice(&salt);
        info.extend_from_slice(&crypt::aes_ecb_encrypt(&key, &verifier).unwrap());
        info.extend_from_slice(&20u32.to_le_bytes());
        info.extend_from_slice(&crypt::aes_ecb_encrypt(&key, &vh).unwrap());
        let mut ep = (pkg.len() as u64).to_le_bytes().to_vec();
        ep.extend_from_slice(&crypt::aes_ecb_encrypt(&key, &pkg).unwrap());
        let f = cfb::write(&[("EncryptionInfo", &info), ("EncryptedPackage", &ep)]);
        assert_eq!(ooxml_decrypt(&f, "abc").unwrap(), pkg);
        assert_eq!(ooxml_decrypt(&f, "abd").unwrap_err(), WRONG_PASSWORD);
    }

    #[test]
    fn schreibschutz_kennwort() {
        let h = modify_hash("lesen");
        assert!(modify_check(&h, "lesen"));
        assert!(!modify_check(&h, "Lesen"));
        assert!(!modify_check("unsinn", "lesen"));
        assert!(modify_hash("").is_empty());
        assert_eq!(word_protect_hash("a", b"s", 3).len(), 64);
    }

    #[test]
    fn kaputte_verschluesselte_dateien_ohne_absturz() {
        let _ = odf_decrypt(b"PKkaputt", "x");
        let _ = ooxml_decrypt(b"kein cfb", "x");
        let (d, imgs) = sample();
        let enc = odf_encrypt_iter(&odt::export(&d, &imgs).unwrap(), "x", 10).unwrap();
        let mut seed = 5u64;
        for _ in 0..30 {
            let mut g = enc.clone();
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let i = (seed >> 33) as usize % g.len();
            g[i] ^= 0x55;
            let _ = odf_decrypt(&g, "x");
        }
        let enc = ooxml_encrypt_spin(b"abc", "x", 10);
        for i in (0..enc.len()).step_by(97) {
            let mut g = enc.clone();
            g[i] ^= 0xAA;
            let _ = ooxml_decrypt(&g, "x");
        }
    }
}
