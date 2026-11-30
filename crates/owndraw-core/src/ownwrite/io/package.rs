//! Nacharbeiten an ODT- und DOCX-Paketen:
//!
//! * **Schriften einbetten** (Eigenschaften ▸ Schrift): ODF über `svg:font-face-src`/`svg:font-face-uri` mit den Dateien
//!   unter `Fonts/`, Word über `word/fontTable.xml` mit `w:embedRegular` … und verschleierten `.odttf`-Dateien
//!   (ECMA-376 Teil 1, 17.8.1: die ersten 32 Byte mit dem Schlüssel aus `w:fontKey` per XOR verknüpft).
//!   Eingebettet werden die mitgelieferten OwnDraw-Schriften (SIL Open Font License, Einbetten erlaubt).
//! * **Schreibschutz-Kennwort**: ODF in `settings.xml` (`LoadReadonly` und der Hash), Word als `w:writeProtection`.
//! * Beim Lesen: eingebettete Schriften und Schreibschutz erkennen ([`read_extras`]), damit sie nicht verloren gehen.

use super::encrypt::{modify_parts, zip_entries, zip_write};
use super::text::{b64_dec, b64_enc};
use crate::ownwrite::fonts::{Family, FontKey};
use crate::ownwrite::model::Doc;

/// Schnitte: (fett, kursiv, Dateizusatz, Word-Element).
const FACES: [(bool, bool, &str, &str); 4] = [(false, false, "Regular", "embedRegular"), (true, false, "Bold", "embedBold"), (false, true, "Italic", "embedItalic"), (true, true, "BoldItalic", "embedBoldItalic")];

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Dateiname einer Schrift ohne Endung („OwnDrawSerif-Bold“).
fn file_stem(f: Family, face: &str) -> String {
    format!("{}-{face}", f.name().replace(' ', ""))
}

/// Muss das Paket nachbearbeitet werden?
fn needed(doc: &Doc) -> bool {
    doc.set.embed_fonts || !doc.set.modify_pw.is_empty()
}

/// Familien, deren Name (OwnDraw- oder Austauschname) in den Texten vorkommt.
fn used_families(texts: &[&str]) -> Vec<Family> {
    Family::ALL.into_iter().filter(|f| texts.iter().any(|t| t.contains(&format!("\"{}\"", f.export_name())) || t.contains(&format!("'{}'", f.export_name())) || t.contains(f.name()))).collect()
}

fn text_of<'a>(entries: &'a [(String, Vec<u8>)], name: &str) -> Option<String> {
    entries.iter().find(|(n, _)| n == name).map(|(_, d)| String::from_utf8_lossy(d).into_owned())
}

fn set_text(entries: &mut Vec<(String, Vec<u8>)>, name: &str, text: String) {
    match entries.iter_mut().find(|(n, _)| n == name) {
        Some(e) => e.1 = text.into_bytes(),
        None => entries.push((name.to_string(), text.into_bytes())),
    }
}

fn pack(entries: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let mut v: Vec<(String, Vec<u8>, bool)> = Vec::with_capacity(entries.len());
    if let Some(m) = entries.iter().find(|(n, _)| n == "mimetype") {
        v.push((m.0.clone(), m.1.clone(), false));
    }
    for (n, d) in entries.into_iter().filter(|(n, _)| n != "mimetype") {
        v.push((n, d, true));
    }
    zip_write(&v)
}

// ---------------------------------------------------------------- OpenDocument

/// Ersetzt in `xml` die `style:font-face`-Einträge der eigenen Familien durch solche mit eingebetteten Dateien.
fn odf_font_faces(xml: &str, used: &mut Vec<Family>) -> String {
    let mut o = String::with_capacity(xml.len() + 512);
    let mut rest = xml;
    while let Some(i) = rest.find("<style:font-face ") {
        o.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(end) = tail.find('>') else {
            o.push_str(tail);
            return o;
        };
        let tag = &tail[..=end];
        rest = &tail[end + 1..];
        if !tag.ends_with("/>") {
            o.push_str(tag);
            continue;
        }
        let name = tag.split("style:name=\"").nth(1).and_then(|s| s.split('"').next()).unwrap_or("");
        let fam = Family::ALL.into_iter().find(|f| name.eq_ignore_ascii_case(f.export_name()) || name.eq_ignore_ascii_case(f.name()));
        let Some(fam) = fam else {
            o.push_str(tag);
            continue;
        };
        if !used.contains(&fam) {
            used.push(fam);
        }
        let mut open = tag[..tag.len() - 2].trim_end().to_string();
        if let Some(a) = open.find("svg:font-family=\"") {
            let b = open[a + 17..].find('"').map(|x| a + 17 + x + 1).unwrap_or(open.len());
            open.replace_range(a..b, &format!("svg:font-family=\"'{}'\"", fam.name()));
        } else {
            open.push_str(&format!(" svg:font-family=\"'{}'\"", fam.name()));
        }
        o.push_str(&open);
        o.push_str("><svg:font-face-src>");
        for (_, _, face, _) in FACES {
            o.push_str(&format!("<svg:font-face-uri xlink:href=\"Fonts/{}.ttf\" xlink:type=\"simple\"><svg:font-face-format svg:string=\"truetype\"/></svg:font-face-uri>", file_stem(fam, face)));
        }
        o.push_str("</svg:font-face-src></style:font-face>");
    }
    o.push_str(rest);
    o
}

/// Bettet Schriften ein und setzt den Schreibschutz in einem fertigen ODT-Paket (nur wenn eingestellt).
pub fn odt_finish(pkg: Vec<u8>, doc: &Doc) -> Result<Vec<u8>, String> {
    if !needed(doc) {
        return Ok(pkg);
    }
    let mut e = zip_entries(&pkg)?;
    if doc.set.embed_fonts {
        let mut used = Vec::new();
        for part in ["content.xml", "styles.xml"] {
            if let Some(t) = text_of(&e, part) {
                let t = odf_font_faces(&t, &mut used);
                set_text(&mut e, part, t);
            }
        }
        let mut man = text_of(&e, "META-INF/manifest.xml").unwrap_or_default();
        let mut add = String::new();
        for f in &used {
            for (b, i, face, _) in FACES {
                let path = format!("Fonts/{}.ttf", file_stem(*f, face));
                add.push_str(&format!("<manifest:file-entry manifest:full-path=\"{path}\" manifest:media-type=\"application/x-font-ttf\"/>"));
                e.push((path, FontKey { fam: *f, bold: b, italic: i }.data().to_vec()));
            }
        }
        if let Some(p) = man.rfind("</manifest:manifest>") {
            man.insert_str(p, &add);
        }
        set_text(&mut e, "META-INF/manifest.xml", man);
    }
    if !doc.set.modify_pw.is_empty() {
        if let Some(mut s) = text_of(&e, "settings.xml") {
            let items = format!(
                "<config:config-item config:name=\"LoadReadonly\" config:type=\"boolean\">true</config:config-item><config:config-item config:name=\"OwnDrawModifyPassword\" config:type=\"string\">{}</config:config-item>",
                esc(&doc.set.modify_pw)
            );
            if let Some(p) = s.find("</config:config-item-set>") {
                s.insert_str(p, &items);
                set_text(&mut e, "settings.xml", s);
            }
        }
    }
    pack(e)
}

// ---------------------------------------------------------------- Word

/// Schlüssel aus einem `w:fontKey` („{…}“): die 16 Byte der GUID in umgekehrter Reihenfolge.
fn font_key(guid: &str) -> Option<[u8; 16]> {
    let hex: Vec<u8> = guid.bytes().filter(u8::is_ascii_hexdigit).collect();
    if hex.len() != 32 {
        return None;
    }
    let v = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    let mut k = [0u8; 16];
    for i in 0..16 {
        k[15 - i] = v(hex[2 * i]) * 16 + v(hex[2 * i + 1]);
    }
    Some(k)
}

/// Verschleiert bzw. entschleiert eine Word-Schriftdatei (die Verknüpfung ist umkehrbar).
pub fn obfuscate(data: &[u8], guid: &str) -> Vec<u8> {
    let mut d = data.to_vec();
    if let Some(k) = font_key(guid) {
        for i in 0..32.min(d.len()) {
            d[i] ^= k[i % 16];
        }
    }
    d
}

fn guid() -> String {
    let r = crate::ownwrite::crypt::random_bytes(16);
    let h = crate::ownwrite::crypt::hex(&r).to_uppercase();
    format!("{{{}-{}-{}-{}-{}}}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Bettet Schriften ein und setzt den Schreibschutz in einem fertigen DOCX-Paket (nur wenn eingestellt).
pub fn docx_finish(pkg: Vec<u8>, doc: &Doc) -> Result<Vec<u8>, String> {
    if !needed(doc) {
        return Ok(pkg);
    }
    let mut e = zip_entries(&pkg)?;
    let mut settings_add_front = String::new();
    let mut settings_add_embed = String::new();
    if doc.set.embed_fonts {
        let xmls: Vec<String> = e.iter().filter(|(n, _)| n.starts_with("word/") && n.ends_with(".xml")).map(|(_, d)| String::from_utf8_lossy(d).into_owned()).collect();
        let refs: Vec<&str> = xmls.iter().map(String::as_str).collect();
        let used = used_families(&refs);
        if !used.is_empty() {
            // Die Läufe auf die eingebetteten Namen umstellen
            for (n, d) in e.iter_mut().filter(|(n, _)| n.starts_with("word/") && n.ends_with(".xml")) {
                let _ = n;
                let mut t = String::from_utf8_lossy(d).into_owned();
                for f in &used {
                    t = t.replace(&format!("\"{}\"", f.export_name()), &format!("\"{}\"", f.name()));
                }
                *d = t.into_bytes();
            }
            let mut table = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:fonts xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">"#);
            let mut rels = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#);
            let mut n = 0;
            for f in &used {
                let fam = match f.generic() {
                    "monospace" => "modern",
                    "serif" => "roman",
                    _ => "swiss",
                };
                let pitch = if *f == Family::Mono { "fixed" } else { "variable" };
                table.push_str(&format!(r#"<w:font w:name="{}"><w:family w:val="{fam}"/><w:pitch w:val="{pitch}"/>"#, f.name()));
                for (b, i, _, tag) in FACES {
                    n += 1;
                    let g = guid();
                    let file = format!("fonts/font{n}.odttf");
                    e.push((format!("word/{file}"), obfuscate(FontKey { fam: *f, bold: b, italic: i }.data(), &g)));
                    table.push_str(&format!(r#"<w:{tag} r:id="rIdFont{n}" w:fontKey="{g}"/>"#));
                    rels.push_str(&format!(r#"<Relationship Id="rIdFont{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/font" Target="{file}"/>"#));
                }
                table.push_str("</w:font>");
            }
            table.push_str("</w:fonts>");
            rels.push_str("</Relationships>");
            let had_table = e.iter().any(|(n, _)| n == "word/fontTable.xml");
            set_text(&mut e, "word/fontTable.xml", table);
            set_text(&mut e, "word/_rels/fontTable.xml.rels", rels);
            if !had_table {
                if let Some(mut r) = text_of(&e, "word/_rels/document.xml.rels") {
                    if let Some(p) = r.rfind("</Relationships>") {
                        r.insert_str(p, r#"<Relationship Id="rIdFontTable" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/fontTable" Target="fontTable.xml"/>"#);
                    }
                    set_text(&mut e, "word/_rels/document.xml.rels", r);
                }
            }
            if let Some(mut ct) = text_of(&e, "[Content_Types].xml") {
                let mut add = String::new();
                if !ct.contains("Extension=\"odttf\"") {
                    add.push_str(r#"<Default Extension="odttf" ContentType="application/vnd.openxmlformats-officedocument.obfuscatedFont"/>"#);
                }
                if !ct.contains("/word/fontTable.xml") {
                    add.push_str(r#"<Override PartName="/word/fontTable.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"/>"#);
                }
                if let Some(p) = ct.rfind("</Types>") {
                    ct.insert_str(p, &add);
                }
                set_text(&mut e, "[Content_Types].xml", ct);
            }
            settings_add_embed.push_str("<w:embedTrueTypeFonts/>");
        }
    }
    if let Some((alg, spin, salt, hash)) = modify_parts(&doc.set.modify_pw).filter(|p| p.0 == "sha512") {
        let _ = alg;
        settings_add_front.push_str(&format!(r#"<w:writeProtection w:algorithmName="SHA-512" w:hashValue="{}" w:saltValue="{}" w:spinCount="{spin}"/>"#, b64_enc(&hash), b64_enc(&salt)));
    }
    if let Some(mut s) = text_of(&e, "word/settings.xml") {
        // Reihenfolge des Schemas: writeProtection vor zoom, embedTrueTypeFonts nach zoom/displayBackgroundShape
        if !settings_add_front.is_empty() {
            if let Some(p) = s.find("<w:settings").and_then(|a| s[a..].find('>').map(|b| a + b + 1)) {
                s.insert_str(p, &settings_add_front);
            }
        }
        if !settings_add_embed.is_empty() {
            let after = ["<w:displayBackgroundShape/>", "<w:zoom w:percent=\"100\"/>"].iter().find_map(|t| s.find(t).map(|p| p + t.len()));
            let p = after.or_else(|| s.find("<w:settings").and_then(|a| s[a..].find('>').map(|b| a + b + 1)));
            if let Some(p) = p {
                s.insert_str(p, &settings_add_embed);
            }
        }
        set_text(&mut e, "word/settings.xml", s);
    }
    pack(e)
}

// ---------------------------------------------------------------- Lesen

/// Übernimmt eingebettete Schriften und den Schreibschutz aus einem ODT- oder DOCX-Paket ins Modell.
pub fn read_extras(pkg: &[u8], doc: &mut Doc) {
    let Ok(e) = zip_entries(pkg) else { return };
    let mut fonts: Vec<String> = Vec::new();
    let mut add = |n: &str| {
        let n = n.trim().trim_matches(|c| c == '\'' || c == '"').to_string();
        if !n.is_empty() && !fonts.contains(&n) {
            fonts.push(n);
        }
    };
    for part in ["content.xml", "styles.xml"] {
        let Some(t) = text_of(&e, part) else { continue };
        let Ok(x) = roxmltree::Document::parse(&t) else { continue };
        for f in x.descendants().filter(|n| n.is_element() && n.tag_name().name() == "font-face") {
            if f.descendants().any(|c| c.is_element() && c.tag_name().name() == "font-face-uri") {
                let fam = f.attributes().find(|a| a.name() == "font-family").map(|a| a.value()).or_else(|| f.attributes().find(|a| a.name() == "name").map(|a| a.value())).unwrap_or("");
                add(fam);
            }
        }
    }
    if let Some(t) = text_of(&e, "settings.xml") {
        if let Ok(x) = roxmltree::Document::parse(&t) {
            for c in x.descendants().filter(|n| n.is_element() && n.tag_name().name() == "config-item") {
                if c.attributes().any(|a| a.name() == "name" && a.value() == "OwnDrawModifyPassword") {
                    let v = c.text().unwrap_or("").trim();
                    if modify_parts(v).is_some() {
                        doc.set.modify_pw = v.to_string();
                    }
                }
            }
        }
    }
    if let Some(t) = text_of(&e, "word/fontTable.xml") {
        if let Ok(x) = roxmltree::Document::parse(&t) {
            for f in x.descendants().filter(|n| n.is_element() && n.tag_name().name() == "font") {
                if f.children().any(|c| c.is_element() && c.tag_name().name().starts_with("embed")) {
                    add(f.attributes().find(|a| a.name() == "name").map(|a| a.value()).unwrap_or(""));
                }
            }
        }
    }
    if let Some(t) = text_of(&e, "word/settings.xml") {
        if let Ok(x) = roxmltree::Document::parse(&t) {
            if let Some(w) = x.descendants().find(|n| n.is_element() && n.tag_name().name() == "writeProtection") {
                let get = |k: &str| w.attributes().find(|a| a.name() == k).map(|a| a.value().to_string());
                let hash = get("hashValue").or_else(|| get("hash"));
                let salt = get("saltValue").or_else(|| get("salt"));
                let spin = get("spinCount").or_else(|| get("cryptSpinCount")).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                let alg = get("algorithmName").unwrap_or_else(|| if get("cryptAlgorithmSid").as_deref() == Some("14") { "SHA-512".into() } else { String::new() });
                if let (Some(h), Some(s)) = (hash, salt) {
                    if alg.eq_ignore_ascii_case("SHA-512") && b64_dec(&h).is_some() && b64_dec(&s).is_some() {
                        doc.set.modify_pw = format!("sha512${spin}${s}${h}");
                    }
                }
            }
        }
    }
    if !fonts.is_empty() {
        doc.set.embed_fonts = true;
        doc.set.embedded_fonts = fonts;
    }
    // Makros einer .docm/.dotm: unverändert merken
    if let Some((_, d)) = e.iter().find(|(n, _)| n == "word/vbaProject.bin") {
        if !d.is_empty() && d.len() < 32 << 20 {
            doc.meta.vba = b64_enc(d);
        }
    }
}

/// Macht aus einem fertigen DOCX/DOTX-Paket eine `.docm`/`.dotm`: Inhaltstyp des Hauptteils, Makroteil (falls das
/// Dokument aus einer Datei mit Makros stammt) samt Beziehung und Typangabe.
pub fn macro_finish(pkg: Vec<u8>, doc: &Doc, template: bool) -> Result<Vec<u8>, String> {
    let mut e = zip_entries(&pkg)?;
    let (from, to) = if template {
        ("application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml", "application/vnd.ms-word.template.macroEnabledTemplate.main+xml")
    } else {
        ("application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml", "application/vnd.ms-word.document.macroEnabled.main+xml")
    };
    let vba = if doc.meta.vba.is_empty() { None } else { b64_dec(&doc.meta.vba) };
    if let Some(mut ct) = text_of(&e, "[Content_Types].xml") {
        ct = ct.replace(from, to);
        if vba.is_some() && !ct.contains("Extension=\"bin\"") {
            if let Some(p) = ct.rfind("</Types>") {
                ct.insert_str(p, r#"<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/>"#);
            }
        }
        set_text(&mut e, "[Content_Types].xml", ct);
    }
    if let Some(v) = vba {
        e.retain(|(n, _)| n != "word/vbaProject.bin");
        e.push(("word/vbaProject.bin".to_string(), v));
        if let Some(mut r) = text_of(&e, "word/_rels/document.xml.rels") {
            if !r.contains("vbaProject") {
                if let Some(p) = r.rfind("</Relationships>") {
                    r.insert_str(p, r#"<Relationship Id="rIdVba" Type="http://schemas.microsoft.com/office/2006/relationships/vbaProject" Target="vbaProject.bin"/>"#);
                }
            }
            set_text(&mut e, "word/_rels/document.xml.rels", r);
        }
    }
    pack(e)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::encrypt::{modify_check, modify_hash};
    use crate::ownwrite::io::text::fixtures::rich_doc;
    use crate::ownwrite::io::{docx, odt};

    fn names(pkg: &[u8]) -> Vec<String> {
        zip_entries(pkg).unwrap().into_iter().map(|(n, _)| n).collect()
    }

    #[test]
    fn odt_schriften_einbetten_und_erkennen() {
        let (mut d, imgs) = rich_doc();
        d.set.embed_fonts = true;
        let b = odt::export(&d, &imgs).unwrap();
        let n = names(&b);
        assert_eq!(n[0], "mimetype");
        assert!(n.iter().any(|x| x.starts_with("Fonts/") && x.ends_with(".ttf")), "{n:?}");
        let e = zip_entries(&b).unwrap();
        let man = text_of(&e, "META-INF/manifest.xml").unwrap();
        assert!(man.contains("application/x-font-ttf"));
        let c = text_of(&e, "styles.xml").unwrap() + &text_of(&e, "content.xml").unwrap();
        assert!(c.contains("svg:font-face-uri") && c.contains("OwnDraw"), "{c}");
        roxmltree::Document::parse(&text_of(&e, "content.xml").unwrap()).unwrap();
        let (back, _) = odt::import(&b).unwrap();
        assert!(back.set.embed_fonts && !back.set.embedded_fonts.is_empty(), "{:?}", back.set.embedded_fonts);
        assert!(back.set.embedded_fonts.iter().any(|f| f.starts_with("OwnDraw")));
    }

    #[test]
    fn docx_schriften_verschleiert() {
        let (mut d, imgs) = rich_doc();
        d.set.embed_fonts = true;
        let b = docx::export(&d, &imgs).unwrap();
        let e = zip_entries(&b).unwrap();
        let table = text_of(&e, "word/fontTable.xml").unwrap();
        assert!(table.contains("w:embedRegular") && table.contains("w:fontKey"), "{table}");
        let x = roxmltree::Document::parse(&table).unwrap();
        let em = x.descendants().find(|n| n.tag_name().name() == "embedRegular").unwrap();
        let key = em.attributes().find(|a| a.name() == "fontKey").unwrap().value().to_string();
        let rid = em.attributes().find(|a| a.name() == "id").unwrap().value().to_string();
        let rels = text_of(&e, "word/_rels/fontTable.xml.rels").unwrap();
        let target = rels.split(&format!("Id=\"{rid}\"")).nth(1).unwrap().split("Target=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
        let data = &e.iter().find(|(n, _)| *n == format!("word/{target}")).unwrap().1;
        let plain = obfuscate(data, &key);
        assert!(ttf_parser::Face::parse(&plain, 0).is_ok(), "entschleierte Schrift ist lesbar");
        assert!(ttf_parser::Face::parse(data, 0).is_err() || data[..32] != plain[..32]);
        assert!(text_of(&e, "[Content_Types].xml").unwrap().contains("odttf"));
        assert!(text_of(&e, "word/settings.xml").unwrap().contains("<w:embedTrueTypeFonts/>"));
        let (back, _) = docx::import(&b).unwrap();
        assert!(back.set.embed_fonts, "eingebettete Schriften erkannt");
    }

    #[test]
    fn schluessel_umgekehrt() {
        let k = font_key("{00112233-4455-6677-8899-AABBCCDDEEFF}").unwrap();
        assert_eq!(k[0], 0xFF);
        assert_eq!(k[15], 0x00);
        assert!(font_key("kaputt").is_none());
        assert_eq!(obfuscate(&[1, 2, 3], "kaputt"), vec![1, 2, 3]);
    }

    #[test]
    fn schreibschutz_rundreise() {
        let (mut d, imgs) = rich_doc();
        d.set.modify_pw = modify_hash("geheim");
        let b = odt::export(&d, &imgs).unwrap();
        let (back, _) = odt::import(&b).unwrap();
        assert!(modify_check(&back.set.modify_pw, "geheim"));
        let b = docx::export(&d, &imgs).unwrap();
        let s = text_of(&zip_entries(&b).unwrap(), "word/settings.xml").unwrap();
        assert!(s.contains("w:writeProtection"), "{s}");
        roxmltree::Document::parse(&s).unwrap();
        let (back, _) = docx::import(&b).unwrap();
        assert!(modify_check(&back.set.modify_pw, "geheim"));
        assert!(!modify_check(&back.set.modify_pw, "falsch"));
    }

    #[test]
    fn kaputte_pakete() {
        let mut d = Doc::default();
        read_extras(b"kein zip", &mut d);
        assert!(!d.set.embed_fonts);
        d.set.embed_fonts = true;
        assert!(odt_finish(b"kein zip".to_vec(), &d).is_err());
        assert!(docx_finish(b"kein zip".to_vec(), &d).is_err());
    }

    #[test]
    fn docm_reicht_den_makroteil_unveraendert_durch() {
        let (mut d, imgs) = rich_doc();
        d.meta.vba = b64_enc(b"VBA-BINAER\x00\x01");
        let b = crate::ownwrite::io::docx::export_macro(&d, &imgs, false).unwrap();
        let e = zip_entries(&b).unwrap();
        assert!(e.iter().any(|(n, x)| n == "word/vbaProject.bin" && x == b"VBA-BINAER\x00\x01"));
        let ct = text_of(&e, "[Content_Types].xml").unwrap();
        assert!(ct.contains("macroEnabled.main+xml") && ct.contains("vbaProject"), "{ct}");
        assert!(text_of(&e, "word/_rels/document.xml.rels").unwrap().contains("vbaProject.bin"));
        let (d2, _) = crate::ownwrite::io::docx::import(&b).unwrap();
        assert_eq!(b64_dec(&d2.meta.vba).unwrap(), b"VBA-BINAER\x00\x01");
        // Vorlage ohne Makroteil
        d.meta.vba.clear();
        let t = crate::ownwrite::io::docx::export_macro(&d, &imgs, true).unwrap();
        let e = zip_entries(&t).unwrap();
        assert!(!e.iter().any(|(n, _)| n == "word/vbaProject.bin"));
        assert!(text_of(&e, "[Content_Types].xml").unwrap().contains("macroEnabledTemplate.main+xml"));
        assert!(crate::ownwrite::io::docx::import(&t).is_ok());
    }
}
