//! Schlüssel und Zertifikate: X.509 lesen und (selbst signiert) erzeugen, private Schlüssel aus PEM (PKCS#8, auch
//! verschlüsselt mit PBES2; PKCS#1; SEC1) und PKCS#12 (.p12/.pfx: PBES2/AES, ältere Verfahren mit Triple-DES und RC2,
//! Prüfsumme mit dem PKCS#12-Schlüsselverfahren), Signieren und Prüfen mit RSA (PKCS#1 v1.5) und ECDSA P-256.
//!
//! RSA und ECDSA rechnen die RustCrypto-Bibliotheken `rsa` und `p256` (MIT OR Apache-2.0), Triple-DES und RC2 die
//! Bibliotheken `des` und `rc2` (MIT OR Apache-2.0); Hashwerte, HMAC, PBKDF2 und AES kommen aus [`crate::ownwrite::crypt`].

use super::der::{self, Tlv};
use crate::ownwrite::crypt::{self, Hash};
use crate::ownwrite::io::text::{b64_dec, b64_enc};
use des::cipher;

pub const OID_RSA: &str = "1.2.840.113549.1.1.1";
pub const OID_EC: &str = "1.2.840.10045.2.1";
pub const OID_P256: &str = "1.2.840.10045.3.1.7";
pub const OID_CN: &str = "2.5.4.3";
pub const OID_EMAIL: &str = "1.2.840.113549.1.9.1";

/// OID eines Hashverfahrens.
pub fn hash_oid(h: Hash) -> &'static str {
    match h {
        Hash::Sha1 => "1.3.14.3.2.26",
        Hash::Sha256 => "2.16.840.1.101.3.4.2.1",
        Hash::Sha384 => "2.16.840.1.101.3.4.2.2",
        Hash::Sha512 => "2.16.840.1.101.3.4.2.3",
        Hash::Md5 => "1.2.840.113549.2.5",
    }
}

/// Hashverfahren zu einer OID (Hash allein oder Signaturverfahren mit Hash).
pub fn hash_of_oid(o: &str) -> Option<Hash> {
    Some(match o {
        "1.3.14.3.2.26" | "1.2.840.113549.1.1.5" | "1.2.840.10045.4.1" => Hash::Sha1,
        "2.16.840.1.101.3.4.2.1" | "1.2.840.113549.1.1.11" | "1.2.840.10045.4.3.2" => Hash::Sha256,
        "2.16.840.1.101.3.4.2.2" | "1.2.840.113549.1.1.12" | "1.2.840.10045.4.3.3" => Hash::Sha384,
        "2.16.840.1.101.3.4.2.3" | "1.2.840.113549.1.1.13" | "1.2.840.10045.4.3.4" => Hash::Sha512,
        _ => return None,
    })
}

/// Zufall aus [`crypt::random_bytes`] für die Kryptobibliotheken (Schlüssel erzeugen, Blinding).
pub struct SysRng;

impl rand_core::TryRng for SysRng {
    type Error = core::convert::Infallible;
    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let b = crypt::random_bytes(4);
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let b = crypt::random_bytes(8);
        let mut a = [0u8; 8];
        a.copy_from_slice(&b);
        Ok(u64::from_le_bytes(a))
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        let b = crypt::random_bytes(dst.len());
        dst.copy_from_slice(&b);
        Ok(())
    }
}

impl rand_core::TryCryptoRng for SysRng {}

// ---------------------------------------------------------------- Schlüssel

/// Öffentlicher Schlüssel.
#[derive(Clone, Debug)]
pub enum PubKey {
    Rsa(rsa::PublicKey),
    Ec(p256::ecdsa::VerifyingKey),
}

/// Privater Schlüssel.
#[derive(Clone)]
pub enum PrivKey {
    Rsa(rsa::PrivateKey),
    Ec(p256::ecdsa::SigningKey),
}

impl std::fmt::Debug for PrivKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PrivKey::Rsa(_) => "PrivKey::Rsa",
            PrivKey::Ec(_) => "PrivKey::Ec",
        })
    }
}

/// DigestInfo für RSA-Signaturen nach PKCS#1 v1.5.
fn digest_info(h: Hash, digest: &[u8]) -> Vec<u8> {
    der::seq(&[der::alg(hash_oid(h), true), der::octets(digest)])
}

impl PubKey {
    /// Aus SubjectPublicKeyInfo (DER).
    pub fn from_spki(spki: &[u8]) -> Result<PubKey, String> {
        let (t, _) = der::parse(spki).ok_or("Öffentlicher Schlüssel unlesbar.")?;
        let alg = t.kid(0).ok_or("Öffentlicher Schlüssel unlesbar.")?;
        let oid = alg.kid(0).and_then(|o| o.oid()).unwrap_or_default();
        let bits = t.kid(1).and_then(|b| b.bits()).ok_or("Öffentlicher Schlüssel unlesbar.")?;
        match oid.as_str() {
            OID_RSA => {
                use rsa::pkcs1::DecodeRsaPublicKey;
                rsa::PublicKey::from_pkcs1_der(bits).map(PubKey::Rsa).map_err(|_| "RSA-Schlüssel unlesbar.".into())
            }
            OID_EC => {
                let curve = alg.kid(1).and_then(|o| o.oid()).unwrap_or_default();
                if curve != OID_P256 {
                    return Err("Nur ECDSA-Schlüssel der Kurve P-256 werden unterstützt.".into());
                }
                p256::ecdsa::VerifyingKey::from_sec1_bytes(bits).map(PubKey::Ec).map_err(|_| "EC-Schlüssel unlesbar.".into())
            }
            o => Err(format!("Unbekanntes Schlüsselverfahren ({o}).")),
        }
    }

    /// SubjectPublicKeyInfo (DER).
    pub fn spki(&self) -> Vec<u8> {
        match self {
            PubKey::Rsa(k) => {
                use rsa::pkcs1::EncodeRsaPublicKey;
                let b = k.to_pkcs1_der().map(|d| d.as_bytes().to_vec()).unwrap_or_default();
                der::seq(&[der::alg(OID_RSA, true), der::bits(&b)])
            }
            PubKey::Ec(k) => der::seq(&[der::seq(&[der::oid(OID_EC), der::oid(OID_P256)]), der::bits(&k.to_sec1_bytes())]),
        }
    }

    /// Prüft eine Signatur über einen Hashwert. ECDSA-Signaturen dürfen als DER oder als r‖s (XML-DSig) vorliegen.
    pub fn verify(&self, h: Hash, digest: &[u8], sig: &[u8]) -> bool {
        match self {
            PubKey::Rsa(k) => k.verify(rsa::Pkcs1v15Sign::new_unprefixed(), &digest_info(h, digest), sig).is_ok(),
            PubKey::Ec(k) => {
                use p256::ecdsa::signature::hazmat::PrehashVerifier;
                let s = if sig.len() == 64 { p256::ecdsa::Signature::from_slice(sig).ok() } else { p256::ecdsa::Signature::from_der(sig).ok() };
                s.is_some_and(|s| k.verify_prehash(digest, &s).is_ok())
            }
        }
    }

    /// Kurzname des Verfahrens.
    pub fn kind(&self) -> &'static str {
        match self {
            PubKey::Rsa(_) => "RSA",
            PubKey::Ec(_) => "ECDSA P-256",
        }
    }
}

impl PrivKey {
    /// Neuer RSA-Schlüssel (`bits` z. B. 2048).
    pub fn new_rsa(bits: usize) -> Result<PrivKey, String> {
        rsa::PrivateKey::new(&mut SysRng, bits).map(PrivKey::Rsa).map_err(|e| format!("Schlüssel konnte nicht erzeugt werden: {e}"))
    }

    /// Neuer ECDSA-Schlüssel (P-256).
    pub fn new_ec() -> PrivKey {
        loop {
            if let Ok(k) = p256::ecdsa::SigningKey::from_slice(&crypt::random_bytes(32)) {
                return PrivKey::Ec(k);
            }
        }
    }

    pub fn public(&self) -> PubKey {
        match self {
            PrivKey::Rsa(k) => PubKey::Rsa(k.to_public_key()),
            PrivKey::Ec(k) => PubKey::Ec(*k.verifying_key()),
        }
    }

    /// Signiert einen Hashwert. ECDSA liefert DER (für CMS); [`ecdsa_raw`] wandelt in r‖s.
    pub fn sign(&self, h: Hash, digest: &[u8]) -> Result<Vec<u8>, String> {
        match self {
            PrivKey::Rsa(k) => k.sign_with_rng(&mut SysRng, rsa::Pkcs1v15Sign::new_unprefixed(), &digest_info(h, digest)).map_err(|e| format!("Signieren fehlgeschlagen: {e}")),
            PrivKey::Ec(k) => {
                use p256::ecdsa::signature::hazmat::PrehashSigner;
                let s: p256::ecdsa::Signature = k.sign_prehash(digest).map_err(|e| format!("Signieren fehlgeschlagen: {e}"))?;
                Ok(s.to_der().as_bytes().to_vec())
            }
        }
    }

    /// OID des Signaturverfahrens mit Hash `h` (für X.509 und CMS).
    pub fn sig_oid(&self, h: Hash) -> &'static str {
        match (self, h) {
            (PrivKey::Rsa(_), Hash::Sha1) => "1.2.840.113549.1.1.5",
            (PrivKey::Rsa(_), Hash::Sha384) => "1.2.840.113549.1.1.12",
            (PrivKey::Rsa(_), Hash::Sha512) => "1.2.840.113549.1.1.13",
            (PrivKey::Rsa(_), _) => "1.2.840.113549.1.1.11",
            (PrivKey::Ec(_), Hash::Sha1) => "1.2.840.10045.4.1",
            (PrivKey::Ec(_), Hash::Sha384) => "1.2.840.10045.4.3.3",
            (PrivKey::Ec(_), Hash::Sha512) => "1.2.840.10045.4.3.4",
            (PrivKey::Ec(_), _) => "1.2.840.10045.4.3.2",
        }
    }

    /// AlgorithmIdentifier des Signaturverfahrens (RSA mit NULL-Parameter, ECDSA ohne).
    pub fn sig_alg(&self, h: Hash) -> Vec<u8> {
        der::alg(self.sig_oid(h), matches!(self, PrivKey::Rsa(_)))
    }

    /// Als PKCS#8 PrivateKeyInfo (DER).
    pub fn to_pkcs8(&self) -> Vec<u8> {
        match self {
            PrivKey::Rsa(k) => {
                use rsa::pkcs8::EncodePrivateKey;
                k.to_pkcs8_der().map(|d| d.as_bytes().to_vec()).unwrap_or_default()
            }
            PrivKey::Ec(k) => {
                let sec1 = der::seq(&[der::uint(1), der::octets(&k.to_bytes()), der::ctx(1, &der::bits(&k.verifying_key().to_sec1_bytes()))]);
                der::seq(&[der::uint(0), der::seq(&[der::oid(OID_EC), der::oid(OID_P256)]), der::octets(&sec1)])
            }
        }
    }

    /// Aus PKCS#8 PrivateKeyInfo (DER).
    pub fn from_pkcs8(b: &[u8]) -> Result<PrivKey, String> {
        let (t, _) = der::parse(b).ok_or("Privater Schlüssel unlesbar.")?;
        let alg = t.kid(1).ok_or("Privater Schlüssel unlesbar.")?;
        let oid = alg.kid(0).and_then(|o| o.oid()).unwrap_or_default();
        let key = t.kid(2).filter(|k| k.tag == der::OCTETS).ok_or("Privater Schlüssel unlesbar.")?.octets();
        match oid.as_str() {
            OID_RSA => PrivKey::from_pkcs1(&key),
            OID_EC => {
                let curve = alg.kid(1).and_then(|o| o.oid()).unwrap_or_else(|| OID_P256.into());
                if curve != OID_P256 {
                    return Err("Nur ECDSA-Schlüssel der Kurve P-256 werden unterstützt.".into());
                }
                PrivKey::from_sec1(&key)
            }
            o => Err(format!("Unbekanntes Schlüsselverfahren ({o}).")),
        }
    }

    /// Aus PKCS#1 RSAPrivateKey (DER).
    pub fn from_pkcs1(b: &[u8]) -> Result<PrivKey, String> {
        use rsa::pkcs1::DecodeRsaPrivateKey;
        rsa::PrivateKey::from_pkcs1_der(b).map(PrivKey::Rsa).map_err(|_| "RSA-Schlüssel unlesbar.".into())
    }

    /// Aus SEC1 ECPrivateKey (DER).
    pub fn from_sec1(b: &[u8]) -> Result<PrivKey, String> {
        let (t, _) = der::parse(b).ok_or("EC-Schlüssel unlesbar.")?;
        let d = t.kid(1).filter(|k| k.tag == der::OCTETS).ok_or("EC-Schlüssel unlesbar.")?.body;
        p256::ecdsa::SigningKey::from_slice(d).map(PrivKey::Ec).map_err(|_| "EC-Schlüssel unlesbar.".into())
    }
}

/// ECDSA-Signatur DER -> r‖s (je 32 Byte); andere Längen bleiben unverändert.
pub fn ecdsa_raw(sig: &[u8]) -> Vec<u8> {
    p256::ecdsa::Signature::from_der(sig).map(|s| s.to_bytes().to_vec()).unwrap_or_else(|_| sig.to_vec())
}

// ---------------------------------------------------------------- Zertifikate

/// Ein gelesenes X.509-Zertifikat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cert {
    pub der: Vec<u8>,
    pub tbs: Vec<u8>,
    /// Seriennummer (Big-Endian, wie kodiert).
    pub serial: Vec<u8>,
    pub issuer_der: Vec<u8>,
    pub subject_der: Vec<u8>,
    /// Aussteller und Inhaber als Text („CN=…, O=…“).
    pub issuer: String,
    pub subject: String,
    /// Allgemeiner Name (CN) des Inhabers, sonst der ganze Inhaber.
    pub name: String,
    pub email: String,
    /// Gültig von / bis (ISO, UTC).
    pub not_before: String,
    pub not_after: String,
    pub spki: Vec<u8>,
    pub sig_oid: String,
    pub sig: Vec<u8>,
}

/// Name (RDNSequence) als Text und daraus CN und E-Mail.
fn name_text(t: &Tlv) -> (String, String, String) {
    let mut parts = Vec::new();
    let (mut cn, mut mail) = (String::new(), String::new());
    for rdn in t.kids() {
        for atv in rdn.kids() {
            let oid = atv.kid(0).and_then(|o| o.oid()).unwrap_or_default();
            let v = atv.kid(1).map(|v| v.text()).unwrap_or_default();
            let k = match oid.as_str() {
                OID_CN => {
                    cn = v.clone();
                    "CN"
                }
                "2.5.4.10" => "O",
                "2.5.4.11" => "OU",
                "2.5.4.6" => "C",
                "2.5.4.7" => "L",
                "2.5.4.8" => "ST",
                "2.5.4.5" => "SERIALNUMBER",
                OID_EMAIL => {
                    mail = v.clone();
                    "E"
                }
                _ => "",
            };
            if k.is_empty() {
                parts.push(format!("{oid}={v}"));
            } else {
                parts.push(format!("{k}={v}"));
            }
        }
    }
    (parts.join(", "), cn, mail)
}

impl Cert {
    /// Liest ein Zertifikat (DER).
    pub fn parse(b: &[u8]) -> Result<Cert, String> {
        let bad = || "Das Zertifikat ist unlesbar.".to_string();
        let (t, _) = der::parse(b).ok_or_else(bad)?;
        let k = t.kids();
        let (tbs, sa, sv) = match k.as_slice() {
            [a, b, c, ..] => (*a, *b, *c),
            _ => return Err(bad()),
        };
        let mut f = tbs.kids();
        if f.first().is_some_and(|x| x.tag == 0xA0) {
            f.remove(0);
        }
        if f.len() < 6 {
            return Err(bad());
        }
        let serial = f[0].body.to_vec();
        let (issuer, _, _) = name_text(&f[2]);
        let (subject, cn, mail) = name_text(&f[4]);
        let val = f[3].kids();
        let mut email = mail;
        // E-Mail auch aus subjectAltName (rfc822Name)
        if email.is_empty() {
            if let Some(ext) = f.iter().find(|x| x.tag == 0xA3) {
                for e in ext.kid(0).map(|s| s.kids()).unwrap_or_default() {
                    if e.kid(0).and_then(|o| o.oid()).as_deref() == Some("2.5.29.17") {
                        if let Some(v) = e.kids().last() {
                            let inner = v.octets();
                            if let Some((names, _)) = der::parse(&inner) {
                                if let Some(m) = names.kids().into_iter().find(|n| n.tag == 0x81) {
                                    email = String::from_utf8_lossy(m.body).into_owned();
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(Cert {
            der: t.raw.to_vec(),
            tbs: tbs.raw.to_vec(),
            serial,
            issuer_der: f[2].raw.to_vec(),
            subject_der: f[4].raw.to_vec(),
            name: if cn.is_empty() { subject.clone() } else { cn },
            issuer,
            subject,
            email,
            not_before: val.first().map(der::time_text).unwrap_or_default(),
            not_after: val.get(1).map(der::time_text).unwrap_or_default(),
            spki: f[5].raw.to_vec(),
            sig_oid: sa.kid(0).and_then(|o| o.oid()).unwrap_or_default(),
            sig: sv.bits().unwrap_or_default().to_vec(),
        })
    }

    pub fn public_key(&self) -> Result<PubKey, String> {
        PubKey::from_spki(&self.spki)
    }

    /// Ist das Zertifikat mit einem Schlüssel signiert?
    pub fn signed_by(&self, k: &PubKey) -> bool {
        let Some(h) = hash_of_oid(&self.sig_oid) else { return false };
        k.verify(h, &h.digest(&self.tbs), &self.sig)
    }

    /// Selbst signiert (Aussteller = Inhaber und mit dem eigenen Schlüssel signiert)?
    pub fn self_signed(&self) -> bool {
        self.issuer_der == self.subject_der && self.public_key().is_ok_and(|k| self.signed_by(&k))
    }

    /// SHA-256-Fingerabdruck als „AB:CD:…“.
    pub fn fingerprint(&self) -> String {
        crypt::sha256(&self.der).iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(":")
    }

    /// Seriennummer als Dezimalzahl (für XML-DSig); sehr lange Nummern als Hex.
    pub fn serial_dec(&self) -> String {
        let s: &[u8] = &self.serial;
        let s = &s[s.iter().position(|&b| b != 0).unwrap_or(s.len())..];
        let mut digits: Vec<u8> = vec![0];
        for &b in s {
            let mut carry = b as u32;
            for d in digits.iter_mut() {
                let v = *d as u32 * 256 + carry;
                *d = (v % 10) as u8;
                carry = v / 10;
            }
            while carry > 0 {
                digits.push((carry % 10) as u8);
                carry /= 10;
            }
        }
        digits.iter().rev().map(|d| (b'0' + d) as char).collect()
    }

    /// Ist das Zertifikat zum Zeitpunkt `iso` (ISO-Text) gültig?
    pub fn valid_at(&self, iso: &str) -> bool {
        (self.not_before.is_empty() || self.not_before.as_str() <= iso) && (self.not_after.is_empty() || iso <= self.not_after.as_str())
    }

    pub fn to_pem(&self) -> String {
        pem("CERTIFICATE", &self.der)
    }
}

/// Erzeugt ein selbst signiertes Zertifikat (SHA-256) für `name` (und E-Mail, Organisation), gültig `years` Jahre.
pub fn self_signed(key: &PrivKey, name: &str, email: &str, org: &str, years: u32) -> Result<Cert, String> {
    let atv = |oid: &str, v: Vec<u8>| der::tlv(der::SET, &der::seq(&[der::oid(oid), v]));
    let mut rdns = Vec::new();
    if !org.trim().is_empty() {
        rdns.push(atv("2.5.4.10", der::utf8(org.trim())));
    }
    rdns.push(atv(OID_CN, der::utf8(if name.trim().is_empty() { "OwnWrite" } else { name.trim() })));
    if !email.trim().is_empty() && email.is_ascii() {
        rdns.push(atv(OID_EMAIL, der::tlv(der::IA5, email.trim().as_bytes())));
    }
    let dn = der::tlv(der::SEQ, &rdns.concat());
    let now = crate::store::now_ms() / 1000;
    let mut serial = crypt::random_bytes(16);
    serial[0] &= 0x7F;
    serial[0] |= 0x01;
    let pubk = key.public().spki();
    let ski = crypt::sha1(&pubk);
    let ext = |oid: &str, crit: bool, v: Vec<u8>| if crit { der::seq(&[der::oid(oid), der::boolean(true), der::octets(&v)]) } else { der::seq(&[der::oid(oid), der::octets(&v)]) };
    let exts = der::ctx(
        3,
        &der::seq(&[
            ext("2.5.29.19", true, der::seq(&[])),
            // digitalSignature + nonRepudiation
            ext("2.5.29.15", true, der::tlv(der::BITS, &[6, 0xC0])),
            ext("2.5.29.14", false, der::octets(&ski)),
            // erweiterte Schlüsselverwendung: E-Mail-Schutz, Dokumentsignatur
            ext("2.5.29.37", false, der::seq(&[der::oid("1.3.6.1.5.5.7.3.4"), der::oid("1.3.6.1.4.1.311.10.3.12")])),
        ]),
    );
    let tbs = der::seq(&[
        der::ctx(0, &der::uint(2)),
        der::uint_bytes(&serial),
        key.sig_alg(Hash::Sha256),
        dn.clone(),
        der::seq(&[der::time(now - 60), der::time(now + years.clamp(1, 50) as i64 * 365 * 86400)]),
        dn,
        pubk,
        exts,
    ]);
    let sig = key.sign(Hash::Sha256, &crypt::sha256(&tbs))?;
    let c = der::seq(&[tbs, key.sig_alg(Hash::Sha256), der::bits(&sig)]);
    Cert::parse(&c)
}

// ---------------------------------------------------------------- PEM

pub fn pem(label: &str, der: &[u8]) -> String {
    let b = b64_enc(der);
    let mut s = format!("-----BEGIN {label}-----\n");
    for c in b.as_bytes().chunks(64) {
        s.push_str(&String::from_utf8_lossy(c));
        s.push('\n');
    }
    s.push_str(&format!("-----END {label}-----\n"));
    s
}

/// Alle PEM-Blöcke eines Textes: (Bezeichnung, Inhalt).
pub fn pem_blocks(text: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find("-----BEGIN ") {
        let after = &rest[a + 11..];
        let Some(e) = after.find("-----") else { break };
        let label = after[..e].trim().to_string();
        let body = &after[e + 5..];
        let end_tag = format!("-----END {label}-----");
        let Some(z) = body.find(&end_tag) else { break };
        // Kopfzeilen (Proc-Type …) überspringen
        let b64: String = body[..z].lines().filter(|l| !l.contains(':')).collect::<Vec<_>>().join("");
        if let Some(d) = b64_dec(&b64) {
            out.push((label, d));
        }
        rest = &body[z + end_tag.len()..];
    }
    out
}

// ---------------------------------------------------------------- Verschlüsselte Schlüssel, PKCS#12

/// Kennwort als BMPString mit Endnull (PKCS#12).
fn bmp_pw(pw: &str) -> Vec<u8> {
    let mut v: Vec<u8> = pw.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
    v.extend_from_slice(&[0, 0]);
    v
}

/// Schlüsselverfahren von PKCS#12 (RFC 7292, Anhang B.2). `id`: 1 = Schlüssel, 2 = IV, 3 = Prüfsumme.
pub fn p12_kdf(h: Hash, pw: &[u8], salt: &[u8], id: u8, iter: u32, n: usize) -> Vec<u8> {
    let (u, v) = (h.len(), h.block());
    let fill = |s: &[u8]| -> Vec<u8> {
        if s.is_empty() {
            return Vec::new();
        }
        let l = v * s.len().div_ceil(v);
        (0..l).map(|i| s[i % s.len()]).collect()
    };
    let d = vec![id; v];
    let mut i = [fill(salt), fill(pw)].concat();
    let mut out = Vec::with_capacity(n + u);
    let iter = iter.clamp(1, 10_000_000);
    while out.len() < n {
        let mut a = h.digest_parts(&[&d, &i]);
        for _ in 1..iter {
            a = h.digest(&a);
        }
        out.extend_from_slice(&a);
        if out.len() >= n {
            break;
        }
        let b: Vec<u8> = (0..v).map(|k| a[k % u]).collect();
        for blk in i.chunks_mut(v) {
            let mut carry = 1u16;
            for k in (0..blk.len()).rev() {
                let s = blk[k] as u16 + b[k] as u16 + carry;
                blk[k] = s as u8;
                carry = s >> 8;
            }
        }
    }
    out.truncate(n);
    out
}

fn cbc_decrypt<C: cipher::BlockCipherDecrypt>(c: &C, iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.is_empty() || data.len() % 8 != 0 || iv.len() != 8 {
        return None;
    }
    let mut prev = iv.to_vec();
    let mut out = Vec::with_capacity(data.len());
    for chunk in data.chunks_exact(8) {
        let mut b = cipher::Block::<C>::try_from(chunk).ok()?;
        c.decrypt_block(&mut b);
        for (x, p) in b.iter_mut().zip(&prev) {
            *x ^= p;
        }
        out.extend_from_slice(&b);
        prev = chunk.to_vec();
    }
    crypt::unpad_pkcs7(&out, 8)
}

/// Entschlüsselt verschlüsselte Inhalte (PBES2 mit PBKDF2/AES oder 3DES, PKCS#12-PBE mit 3DES oder RC2).
/// `alg` = AlgorithmIdentifier. `None` = falsches Kennwort oder unbekanntes Verfahren.
fn pbe_decrypt(alg: &Tlv, pw: &str, data: &[u8]) -> Result<Vec<u8>, String> {
    let oid = alg.kid(0).and_then(|o| o.oid()).unwrap_or_default();
    let wrong = || "Das Kennwort ist falsch oder die Datei ist beschädigt.".to_string();
    match oid.as_str() {
        // PBES2
        "1.2.840.113549.1.5.13" => {
            let p = alg.kid(1).ok_or_else(wrong)?;
            let kdf = p.kid(0).ok_or_else(wrong)?;
            let enc = p.kid(1).ok_or_else(wrong)?;
            if kdf.kid(0).and_then(|o| o.oid()).as_deref() != Some("1.2.840.113549.1.5.12") {
                return Err("Unbekanntes Schlüsselverfahren im verschlüsselten Schlüssel.".into());
            }
            let kp = kdf.kid(1).ok_or_else(wrong)?.kids();
            let salt = kp.first().map(|s| s.body.to_vec()).unwrap_or_default();
            let iter = kp.get(1).and_then(|i| i.uint()).unwrap_or(1) as u32;
            let mut key_len = None;
            let mut prf = Hash::Sha1;
            for x in kp.iter().skip(2) {
                if x.tag == der::INT {
                    key_len = x.uint().map(|v| v as usize);
                } else if x.tag == der::SEQ {
                    prf = match x.kid(0).and_then(|o| o.oid()).as_deref() {
                        Some("1.2.840.113549.2.9") => Hash::Sha256,
                        Some("1.2.840.113549.2.10") => Hash::Sha384,
                        Some("1.2.840.113549.2.11") => Hash::Sha512,
                        _ => Hash::Sha1,
                    };
                }
            }
            let eo = enc.kid(0).and_then(|o| o.oid()).unwrap_or_default();
            let iv = enc.kid(1).map(|i| i.body.to_vec()).unwrap_or_default();
            let iter = iter.clamp(1, 10_000_000);
            match eo.as_str() {
                "2.16.840.1.101.3.4.1.2" | "2.16.840.1.101.3.4.1.22" | "2.16.840.1.101.3.4.1.42" => {
                    let kl = key_len.unwrap_or(match eo.as_str() {
                        "2.16.840.1.101.3.4.1.2" => 16,
                        "2.16.840.1.101.3.4.1.22" => 24,
                        _ => 32,
                    });
                    let key = crypt::pbkdf2(prf, pw.as_bytes(), &salt, iter, kl);
                    let out = crypt::aes_cbc_decrypt(&key, &iv, data).ok_or_else(wrong)?;
                    crypt::unpad_pkcs7(&out, 16).ok_or_else(wrong)
                }
                "1.2.840.113549.3.7" => {
                    let key = crypt::pbkdf2(prf, pw.as_bytes(), &salt, iter, 24);
                    let c = <des::TdesEde3 as cipher::KeyInit>::new_from_slice(&key).map_err(|_| wrong())?;
                    cbc_decrypt(&c, &iv, data).ok_or_else(wrong)
                }
                o => Err(format!("Unbekanntes Verschlüsselungsverfahren ({o}).")),
            }
        }
        // PKCS#12-PBE mit SHA-1
        "1.2.840.113549.1.12.1.3" | "1.2.840.113549.1.12.1.4" | "1.2.840.113549.1.12.1.5" | "1.2.840.113549.1.12.1.6" => {
            let p = alg.kid(1).ok_or_else(wrong)?;
            let salt = p.kid(0).map(|s| s.body.to_vec()).unwrap_or_default();
            let iter = p.kid(1).and_then(|i| i.uint()).unwrap_or(1) as u32;
            let pwb = bmp_pw(pw);
            let try_pw = |pwb: &[u8]| -> Option<Vec<u8>> {
                match oid.as_str() {
                    "1.2.840.113549.1.12.1.3" | "1.2.840.113549.1.12.1.4" => {
                        let mut key = p12_kdf(Hash::Sha1, pwb, &salt, 1, iter, 24);
                        if oid.ends_with(".4") {
                            let k1: Vec<u8> = key[..8].to_vec();
                            key[16..24].copy_from_slice(&k1);
                        }
                        let iv = p12_kdf(Hash::Sha1, pwb, &salt, 2, iter, 8);
                        let c = <des::TdesEde3 as cipher::KeyInit>::new_from_slice(&key).ok()?;
                        cbc_decrypt(&c, &iv, data)
                    }
                    _ => {
                        let kl = if oid.ends_with(".5") { 16 } else { 5 };
                        let key = p12_kdf(Hash::Sha1, pwb, &salt, 1, iter, kl);
                        let iv = p12_kdf(Hash::Sha1, pwb, &salt, 2, iter, 8);
                        let c = rc2::Rc2::new_with_eff_key_len(&key, kl * 8);
                        cbc_decrypt(&c, &iv, data)
                    }
                }
            };
            try_pw(&pwb).or_else(|| if pw.is_empty() { try_pw(&[]) } else { None }).ok_or_else(wrong)
        }
        o => Err(format!("Unbekanntes Verschlüsselungsverfahren ({o}).")),
    }
}

/// EncryptedPrivateKeyInfo (DER) entschlüsseln -> PKCS#8 PrivateKeyInfo.
pub fn decrypt_pkcs8(b: &[u8], pw: &str) -> Result<Vec<u8>, String> {
    let (t, _) = der::parse(b).ok_or("Verschlüsselter Schlüssel unlesbar.")?;
    let alg = t.kid(0).ok_or("Verschlüsselter Schlüssel unlesbar.")?;
    let data = t.kid(1).ok_or("Verschlüsselter Schlüssel unlesbar.")?.octets();
    pbe_decrypt(&alg, pw, &data)
}

/// Inhalt einer ContentInfo vom Typ data (OCTET STRING in `[0]`).
fn content_data(ci: &Tlv) -> Option<Vec<u8>> {
    ci.kid(1).and_then(|c| c.kid(0)).map(|o| o.octets())
}

/// Liest eine PKCS#12-Datei: alle Zertifikate und der (erste) private Schlüssel.
pub fn parse_p12(b: &[u8], pw: &str) -> Result<(Vec<Cert>, Option<PrivKey>), String> {
    let bad = || "Die Datei ist keine lesbare PKCS#12-Datei (.p12/.pfx).".to_string();
    let (pfx, _) = der::parse(b).ok_or_else(bad)?;
    let auth = pfx.kid(1).ok_or_else(bad)?;
    if auth.kid(0).and_then(|o| o.oid()).as_deref() != Some("1.2.840.113549.1.7.1") {
        return Err("PKCS#12-Dateien mit Schlüsselschutz durch Zertifikat werden nicht unterstützt.".into());
    }
    let content = content_data(&auth).ok_or_else(bad)?;
    // Prüfsumme (zeigt ein falsches Kennwort zuverlässig an)
    if let Some(mac) = pfx.kid(2) {
        let di = mac.kid(0).ok_or_else(bad)?;
        let h = di.kid(0).and_then(|a| a.kid(0)).and_then(|o| o.oid()).and_then(|o| hash_of_oid(&o)).unwrap_or(Hash::Sha1);
        let want = di.kid(1).map(|d| d.body.to_vec()).unwrap_or_default();
        let salt = mac.kid(1).map(|s| s.body.to_vec()).unwrap_or_default();
        let iter = mac.kid(2).and_then(|i| i.uint()).unwrap_or(1) as u32;
        let ok = |pwb: &[u8]| {
            let key = p12_kdf(h, pwb, &salt, 3, iter, h.len());
            crypt::ct_eq(&crypt::hmac(h, &key, &content), &want)
        };
        if !ok(&bmp_pw(pw)) && !(pw.is_empty() && ok(&[])) {
            return Err("Das Kennwort ist falsch.".into());
        }
    }
    let (safe, _) = der::parse(&content).ok_or_else(bad)?;
    let mut certs = Vec::new();
    let mut key: Option<PrivKey> = None;
    let mut key_id: Option<Vec<u8>> = None;
    let mut cert_ids: Vec<Option<Vec<u8>>> = Vec::new();
    for ci in safe.kids() {
        let typ = ci.kid(0).and_then(|o| o.oid()).unwrap_or_default();
        let bags = match typ.as_str() {
            "1.2.840.113549.1.7.1" => content_data(&ci).ok_or_else(bad)?,
            "1.2.840.113549.1.7.6" => {
                let ed = ci.kid(1).and_then(|c| c.kid(0)).ok_or_else(bad)?;
                let eci = ed.kid(1).ok_or_else(bad)?;
                let alg = eci.kid(1).ok_or_else(bad)?;
                let data = eci.kid(2).ok_or_else(bad)?.octets();
                pbe_decrypt(&alg, pw, &data)?
            }
            _ => continue,
        };
        let Some((list, _)) = der::parse(&bags) else { continue };
        for bag in list.kids() {
            let bt = bag.kid(0).and_then(|o| o.oid()).unwrap_or_default();
            let Some(val) = bag.kid(1).and_then(|v| v.kid(0)) else { continue };
            let local_id = bag.kid(2).and_then(|attrs| {
                attrs.kids().into_iter().find(|a| a.kid(0).and_then(|o| o.oid()).as_deref() == Some("1.2.840.113549.1.9.21")).and_then(|a| a.kid(1)).and_then(|s| s.kid(0)).map(|o| o.body.to_vec())
            });
            match bt.as_str() {
                "1.2.840.113549.1.12.10.1.1" if key.is_none() => {
                    key = Some(PrivKey::from_pkcs8(val.raw)?);
                    key_id = local_id;
                }
                "1.2.840.113549.1.12.10.1.2" if key.is_none() => {
                    let p8 = decrypt_pkcs8(val.raw, pw)?;
                    key = Some(PrivKey::from_pkcs8(&p8)?);
                    key_id = local_id;
                }
                "1.2.840.113549.1.12.10.1.3" => {
                    if val.kid(0).and_then(|o| o.oid()).as_deref() == Some("1.2.840.113549.1.9.22.1") {
                        if let Some(c) = val.kid(1).and_then(|x| x.kid(0)) {
                            if let Ok(c) = Cert::parse(&c.octets()) {
                                certs.push(c);
                                cert_ids.push(local_id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    // Zertifikat zum Schlüssel nach vorn (gleiche localKeyId oder gleicher öffentlicher Schlüssel)
    if let Some(k) = &key {
        let spki = k.public().spki();
        let pos = cert_ids.iter().position(|id| id.is_some() && *id == key_id).or_else(|| certs.iter().position(|c| c.spki == spki));
        if let Some(p) = pos {
            let c = certs.remove(p);
            certs.insert(0, c);
        }
    }
    Ok((certs, key))
}

/// Liest Zertifikat und privaten Schlüssel aus einer Datei: PKCS#12 (binär) oder PEM (Zertifikat und Schlüssel im
/// selben Text oder nur eines davon). `pw` = Kennwort der Datei bzw. des verschlüsselten Schlüssels.
pub fn load_any(b: &[u8], pw: &str) -> Result<(Vec<Cert>, Option<PrivKey>), String> {
    let text = std::str::from_utf8(b).ok().filter(|t| t.contains("-----BEGIN "));
    let Some(text) = text else {
        if b.first() == Some(&0x30) {
            // einzelnes Zertifikat (DER) oder PKCS#12
            if let Ok(c) = Cert::parse(b) {
                if parse_p12(b, pw).is_err() {
                    return Ok((vec![c], None));
                }
            }
            return parse_p12(b, pw);
        }
        return Err("Unbekanntes Dateiformat: erwartet wird eine PKCS#12-Datei (.p12/.pfx) oder PEM (.pem/.crt/.key).".into());
    };
    let mut certs = Vec::new();
    let mut key = None;
    for (label, d) in pem_blocks(text) {
        match label.as_str() {
            "CERTIFICATE" => certs.push(Cert::parse(&d)?),
            "PRIVATE KEY" if key.is_none() => key = Some(PrivKey::from_pkcs8(&d)?),
            "RSA PRIVATE KEY" if key.is_none() => {
                if text.contains("Proc-Type: 4,ENCRYPTED") {
                    return Err("Alte verschlüsselte PEM-Schlüssel werden nicht unterstützt; bitte als PKCS#8 oder PKCS#12 speichern.".into());
                }
                key = Some(PrivKey::from_pkcs1(&d)?)
            }
            "EC PRIVATE KEY" if key.is_none() => key = Some(PrivKey::from_sec1(&d)?),
            "ENCRYPTED PRIVATE KEY" if key.is_none() => key = Some(PrivKey::from_pkcs8(&decrypt_pkcs8(&d, pw)?)?),
            _ => {}
        }
    }
    if certs.is_empty() && key.is_none() {
        return Err("Die Datei enthält weder ein Zertifikat noch einen Schlüssel.".into());
    }
    if let Some(k) = &key {
        let spki = k.public().spki();
        if let Some(p) = certs.iter().position(|c| c.spki == spki) {
            let c = certs.remove(p);
            certs.insert(0, c);
        }
    }
    Ok((certs, key))
}

// ---------------------------------------------------------------- Geschützte Ablage im Benutzerprofil

/// Verschlüsselt einen privaten Schlüssel für die Ablage: PBKDF2-SHA256 -> AES-256-CBC, dazu HMAC-SHA256 über den
/// Geheimtext (erkennt ein falsches Kennwort). Ergebnis: Base64 von Salz ‖ IV ‖ HMAC ‖ Geheimtext.
pub fn seal_key(k: &PrivKey, pw: &str) -> String {
    let salt = crypt::random_bytes(16);
    let iv = crypt::random_bytes(16);
    let km = crypt::pbkdf2(Hash::Sha256, pw.as_bytes(), &salt, SEAL_ITER, 64);
    let ct = crypt::aes_cbc_encrypt(&km[..32], &iv, &crypt::pad_pkcs7(&k.to_pkcs8(), 16)).unwrap_or_default();
    let mac = crypt::hmac(Hash::Sha256, &km[32..], &[&iv[..], &ct[..]].concat());
    b64_enc(&[salt, iv, mac, ct].concat())
}

const SEAL_ITER: u32 = 20_000;

/// Gegenstück zu [`seal_key`].
pub fn open_key(sealed: &str, pw: &str) -> Result<PrivKey, String> {
    let b = b64_dec(sealed).ok_or("Der gespeicherte Schlüssel ist beschädigt.")?;
    if b.len() < 16 + 16 + 32 + 16 {
        return Err("Der gespeicherte Schlüssel ist beschädigt.".into());
    }
    let (salt, rest) = b.split_at(16);
    let (iv, rest) = rest.split_at(16);
    let (mac, ct) = rest.split_at(32);
    let km = crypt::pbkdf2(Hash::Sha256, pw.as_bytes(), salt, SEAL_ITER, 64);
    if !crypt::ct_eq(&crypt::hmac(Hash::Sha256, &km[32..], &[iv, ct].concat()), mac) {
        return Err("Das Kennwort des Schlüssels ist falsch.".into());
    }
    let p = crypt::aes_cbc_decrypt(&km[..32], iv, ct).and_then(|p| crypt::unpad_pkcs7(&p, 16)).ok_or("Der gespeicherte Schlüssel ist beschädigt.")?;
    PrivKey::from_pkcs8(&p)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::OnceLock;

    /// Testschlüssel (RSA 2048, einmal je Testlauf erzeugt) samt selbst signiertem Zertifikat.
    pub fn rsa_pair() -> (PrivKey, Cert) {
        static P: OnceLock<(PrivKey, Cert)> = OnceLock::new();
        P.get_or_init(|| {
            let k = PrivKey::new_rsa(2048).unwrap();
            let c = self_signed(&k, "Erika Mustermann", "erika@example.org", "Beispiel GmbH", 2).unwrap();
            (k, c)
        })
        .clone()
    }

    pub fn ec_pair() -> (PrivKey, Cert) {
        let k = PrivKey::new_ec();
        let c = self_signed(&k, "Max Muster", "", "", 1).unwrap();
        (k, c)
    }

    #[test]
    fn selbst_signiertes_zertifikat_rsa_und_ec() {
        for (k, c) in [rsa_pair(), ec_pair()] {
            assert!(c.self_signed(), "{}", c.subject);
            assert!(c.valid_at(&crate::doc::rfc3339(crate::store::now_ms())));
            assert!(!c.valid_at("2001-01-01T00:00:00Z"));
            assert_eq!(c.public_key().unwrap().spki(), k.public().spki());
            assert_eq!(c.fingerprint().len(), 32 * 3 - 1);
            assert!(!c.serial_dec().is_empty() && c.serial_dec().chars().all(|d| d.is_ascii_digit()));
            let d = crypt::sha256(b"Hallo");
            let s = k.sign(Hash::Sha256, &d).unwrap();
            assert!(k.public().verify(Hash::Sha256, &d, &s));
            assert!(!k.public().verify(Hash::Sha256, &crypt::sha256(b"Hallo!"), &s));
            // PKCS#8 hin und zurück
            let k2 = PrivKey::from_pkcs8(&k.to_pkcs8()).unwrap();
            assert_eq!(k2.public().spki(), k.public().spki());
            // PEM
            let (cs, kk) = load_any(format!("{}{}", c.to_pem(), pem("PRIVATE KEY", &k.to_pkcs8())).as_bytes(), "").unwrap();
            assert_eq!(cs[0], c);
            assert!(kk.is_some());
        }
        let (_, c) = rsa_pair();
        assert_eq!(c.name, "Erika Mustermann");
        assert_eq!(c.email, "erika@example.org");
        assert!(c.subject.contains("O=Beispiel GmbH"));
    }

    #[test]
    fn schluessel_verschluesselt_ablegen() {
        let (k, _) = ec_pair();
        let s = seal_key(&k, "geheim");
        assert_eq!(open_key(&s, "geheim").unwrap().public().spki(), k.public().spki());
        assert!(open_key(&s, "falsch").is_err());
        assert!(open_key("kaputt", "geheim").is_err());
        assert!(open_key("", "").is_err());
    }

    /// Baut eine PKCS#12-Datei wie OpenSSL 3 (PBES2/AES-256 für Schlüssel und Zertifikat, Prüfsumme SHA-256).
    pub fn make_p12(k: &PrivKey, c: &Cert, pw: &str) -> Vec<u8> {
        let pbes2 = |data: &[u8]| -> (Vec<u8>, Vec<u8>) {
            let salt = crypt::random_bytes(8);
            let iv = crypt::random_bytes(16);
            let key = crypt::pbkdf2(Hash::Sha256, pw.as_bytes(), &salt, 2048, 32);
            let ct = crypt::aes_cbc_encrypt(&key, &iv, &crypt::pad_pkcs7(data, 16)).unwrap();
            let alg = der::seq(&[
                der::oid("1.2.840.113549.1.5.13"),
                der::seq(&[
                    der::seq(&[der::oid("1.2.840.113549.1.5.12"), der::seq(&[der::octets(&salt), der::uint(2048), der::alg("1.2.840.113549.2.9", true)])]),
                    der::seq(&[der::oid("2.16.840.1.101.3.4.1.42"), der::octets(&iv)]),
                ]),
            ]);
            (alg, ct)
        };
        let lid = der::seq(&[der::oid("1.2.840.113549.1.9.21"), der::set(&[der::octets(b"\x01")])]);
        let (ka, kc) = pbes2(&k.to_pkcs8());
        let keybag = der::seq(&[der::oid("1.2.840.113549.1.12.10.1.2"), der::ctx(0, &der::seq(&[ka, der::octets(&kc)])), der::set(&[lid.clone()])]);
        let certbag = der::seq(&[der::oid("1.2.840.113549.1.12.10.1.3"), der::ctx(0, &der::seq(&[der::oid("1.2.840.113549.1.9.22.1"), der::ctx(0, &der::octets(&c.der))])), der::set(&[lid])]);
        let (ca, cc) = pbes2(&der::seq(&[certbag]));
        let enc_ci = der::seq(&[der::oid("1.2.840.113549.1.7.6"), der::ctx(0, &der::seq(&[der::uint(0), der::seq(&[der::oid("1.2.840.113549.1.7.1"), ca, der::ctx_prim(0, &cc)])]))]);
        let data_ci = der::seq(&[der::oid("1.2.840.113549.1.7.1"), der::ctx(0, &der::octets(&der::seq(&[keybag])))]);
        let auth = der::seq(&[enc_ci, data_ci]);
        let salt = crypt::random_bytes(8);
        let mk = p12_kdf(Hash::Sha256, &bmp_pw(pw), &salt, 3, 2048, 32);
        let mac = crypt::hmac(Hash::Sha256, &mk, &auth);
        der::seq(&[
            der::uint(3),
            der::seq(&[der::oid("1.2.840.113549.1.7.1"), der::ctx(0, &der::octets(&auth))]),
            der::seq(&[der::seq(&[der::alg("2.16.840.1.101.3.4.2.1", true), der::octets(&mac)]), der::octets(&salt), der::uint(2048)]),
        ])
    }

    #[test]
    fn pkcs12_lesen_und_falsches_kennwort() {
        let (k, c) = rsa_pair();
        let p12 = make_p12(&k, &c, "test123");
        let (certs, key) = parse_p12(&p12, "test123").unwrap();
        assert_eq!(certs[0], c);
        assert_eq!(key.unwrap().public().spki(), k.public().spki());
        assert!(parse_p12(&p12, "nein").unwrap_err().contains("Kennwort"));
        let (certs, _) = load_any(&p12, "test123").unwrap();
        assert_eq!(certs.len(), 1);
        // verschlüsselter PKCS#8-Schlüssel als PEM
        assert!(load_any(b"Unsinn", "").is_err());
        for n in [0usize, 1, 10, 100, p12.len() / 2] {
            let _ = parse_p12(&p12[..n.min(p12.len())], "test123");
        }
    }

    #[test]
    fn pkcs12_schluesselverfahren_testvektor() {
        // RFC 7292 / bekannte Werte (OpenSSL): Kennwort „smeg“, Salz 0A58CF64530D823F, ID 1, 1 Runde, 24 Byte
        let k = p12_kdf(Hash::Sha1, &bmp_pw("smeg"), &crypt::unhex("0A58CF64530D823F"), 1, 1, 24);
        assert_eq!(crypt::hex(&k), "8aaae6297b6cb04642ab5b077851284eb7128f1a2a7fbca3");
    }

    #[test]
    fn triple_des_cbc_mit_pkcs12_pbe() {
        // selbst verschlüsseln (Gegenrichtung mit der Bibliothek) und über pbe_decrypt lesen
        use cipher::BlockCipherEncrypt;
        let pw = "abc";
        let salt = b"saltsalt";
        let key = p12_kdf(Hash::Sha1, &bmp_pw(pw), salt, 1, 100, 24);
        let iv = p12_kdf(Hash::Sha1, &bmp_pw(pw), salt, 2, 100, 8);
        let c = <des::TdesEde3 as cipher::KeyInit>::new_from_slice(&key).unwrap();
        let plain = crypt::pad_pkcs7(b"OwnWrite signiert Dokumente", 8);
        let mut prev = iv.clone();
        let mut ct = Vec::new();
        for ch in plain.chunks(8) {
            let x: Vec<u8> = ch.iter().zip(&prev).map(|(a, b)| a ^ b).collect();
            let mut b = cipher::Block::<des::TdesEde3>::try_from(&x[..]).unwrap();
            c.encrypt_block(&mut b);
            ct.extend_from_slice(&b);
            prev = b.to_vec();
        }
        let alg = der::seq(&[der::oid("1.2.840.113549.1.12.1.3"), der::seq(&[der::octets(salt), der::uint(100)])]);
        let (a, _) = der::parse(&alg).unwrap();
        assert_eq!(pbe_decrypt(&a, pw, &ct).unwrap(), b"OwnWrite signiert Dokumente");
        assert!(pbe_decrypt(&a, "xyz", &ct).is_err());
    }
}
