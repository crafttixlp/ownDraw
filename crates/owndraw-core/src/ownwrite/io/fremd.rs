//! Fremde und ältere Textformate lesen: WordPerfect (`.wpd`, `.wp`), Microsoft Works (`.wps`) und Apple Pages (`.pages`).
//!
//! * **WordPerfect 5.x/6+**: eigenes Modul [`super::wpd`] – Text, Zeichen- und Absatzformat, Schriftart/-größe,
//!   Tabulatoren, Seitenformat und Ränder, Seitenumbrüche, Tabellen (auch verbundene Zellen), Kopf-/Fußzeilen,
//!   Fuß- und Endnoten.
//! * **Microsoft Works**: eigenes Modul [`super::works`] – Works 4 (`MN0`, auch Write/Word für DOS) mit Zeichen- und
//!   Absatzformat, Tabulatoren, Schriftnamen, Kopf-/Fußzeilen; Works 5–9 (`CONTENTS` mit `CHNKINK`-Verzeichnis) mit
//!   Zeichen- und Absatzformat und Tabellen; sonst nur Text.
//! * **Pages** (`.pages`, ZIP): Pages ’09 liefert `index.xml` (Absätze, Zeilenumbrüche, Tabulatoren), neuere Fassungen
//!   `Index/*.iwa` (Snappy-komprimierte Protobuf-Archive; der Text steckt in den Textspeichern). ’09 liefert auch Tabellen
//!   (`tabular-model`) und Bilder (`data`-Pfade), neuere Fassungen die Bilder aus `Data/`. Ist beides nicht lesbar,
//!   kommt die Vorschau (`preview.pdf` als Text, sonst `preview.jpg` als Bild).
//!
//! Alles ist bestmöglich: Unbekanntes wird übersprungen, kaputte Dateien führen zu Fehlern, nie zu Abstürzen.

use super::encrypt::zip_entries;
use super::text::b64_enc;
use super::Images;
use crate::ownwrite::model::Doc;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// ---------------------------------------------------------------- WordPerfect, Works

/// Beginnt die Datei mit der WordPerfect-Kennung?
pub fn is_wpd(b: &[u8]) -> bool {
    super::wpd::is_wpd(b)
}

/// Liest eine WordPerfect-Datei (`.wpd`, `.wp`), siehe [`super::wpd`].
pub fn import_wpd(b: &[u8]) -> Result<(Doc, Images), String> {
    super::wpd::import(b)
}

/// Liest eine Works-Textdatei (`.wps`), siehe [`super::works`].
pub fn import_works(b: &[u8]) -> Result<(Doc, Images), String> {
    super::works::import(b)
}

// ---------------------------------------------------------------- Pages

/// Ist es ein Pages-Paket (ZIP mit `index.xml` oder `Index/…`)?
pub fn is_pages(b: &[u8]) -> bool {
    if !b.starts_with(b"PK") {
        return false;
    }
    zip_entries(b).is_ok_and(|e| e.iter().any(|(n, _)| n == "index.xml" || n == "index.xml.gz" || n.starts_with("Index/") && (n.ends_with(".iwa") || n.ends_with("Document.iwa"))) && e.iter().all(|(n, _)| n != "word/document.xml" && n != "content.xml"))
}

/// Snappy-Rohdaten (ohne Rahmen) entpacken.
pub fn snappy_decode(b: &[u8]) -> Result<Vec<u8>, String> {
    let bad = || "Snappy-Daten sind beschädigt.".to_string();
    let mut i = 0;
    let mut len = 0usize;
    let mut shift = 0;
    loop {
        let c = *b.get(i).ok_or_else(bad)?;
        i += 1;
        len |= ((c & 0x7F) as usize) << shift;
        shift += 7;
        if c & 0x80 == 0 {
            break;
        }
        if shift > 35 {
            return Err(bad());
        }
    }
    if len > 256 << 20 {
        return Err(bad());
    }
    let mut out: Vec<u8> = Vec::with_capacity(len);
    while i < b.len() {
        let t = b[i];
        i += 1;
        match t & 3 {
            0 => {
                let mut n = (t >> 2) as usize;
                if n >= 60 {
                    let extra = n - 59;
                    let v = b.get(i..i + extra).ok_or_else(bad)?;
                    n = v.iter().enumerate().fold(0usize, |a, (k, &x)| a | (x as usize) << (8 * k));
                    i += extra;
                }
                n += 1;
                out.extend_from_slice(b.get(i..i + n).ok_or_else(bad)?);
                i += n;
            }
            k => {
                let (n, off) = match k {
                    1 => {
                        let o = (((t >> 5) as usize) << 8) | *b.get(i).ok_or_else(bad)? as usize;
                        i += 1;
                        (((t >> 2) & 7) as usize + 4, o)
                    }
                    2 => {
                        let o = u16::from_le_bytes([*b.get(i).ok_or_else(bad)?, *b.get(i + 1).ok_or_else(bad)?]) as usize;
                        i += 2;
                        ((t >> 2) as usize + 1, o)
                    }
                    _ => {
                        let v = b.get(i..i + 4).ok_or_else(bad)?;
                        i += 4;
                        ((t >> 2) as usize + 1, u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize)
                    }
                };
                if off == 0 || off > out.len() || out.len() + n > len {
                    return Err(bad());
                }
                for _ in 0..n {
                    let c = out[out.len() - off];
                    out.push(c);
                }
            }
        }
        if out.len() > len {
            return Err(bad());
        }
    }
    Ok(out)
}

/// IWA-Datei: Folge von Blöcken `00 <Länge 3 Byte> <Snappy-Daten>`.
fn iwa_unpack(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 4 <= b.len() && b[i] == 0 {
        let n = b[i + 1] as usize | (b[i + 2] as usize) << 8 | (b[i + 3] as usize) << 16;
        i += 4;
        let Some(chunk) = b.get(i..i + n) else { break };
        if let Ok(d) = snappy_decode(chunk) {
            out.extend_from_slice(&d);
        }
        i += n;
    }
    out
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    let mut s = 0;
    loop {
        let c = *b.get(*i)?;
        *i += 1;
        if s < 64 {
            v |= ((c & 0x7F) as u64) << s;
        }
        s += 7;
        if c & 0x80 == 0 {
            return Some(v);
        }
        if s > 70 {
            return None;
        }
    }
}

/// Felder einer Protobuf-Nachricht: (Nummer, Wert) – Zeichenketten/Teilnachrichten als Bytes, Zahlen als 8 Byte LE.
fn pb_fields(b: &[u8]) -> Vec<(u32, Vec<u8>)> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some(key) = varint(b, &mut i) else { break };
        let (num, wt) = ((key >> 3) as u32, key & 7);
        match wt {
            0 => {
                let Some(x) = varint(b, &mut i) else { break };
                v.push((num, x.to_le_bytes().to_vec()));
            }
            1 => {
                let Some(s) = b.get(i..i + 8) else { break };
                v.push((num, s.to_vec()));
                i += 8;
            }
            2 => {
                let Some(n) = varint(b, &mut i) else { break };
                let Some(s) = b.get(i..i.saturating_add(n as usize)) else { break };
                v.push((num, s.to_vec()));
                i += n as usize;
            }
            5 => {
                let Some(s) = b.get(i..i + 4) else { break };
                v.push((num, s.to_vec()));
                i += 4;
            }
            _ => break,
        }
    }
    v
}

fn pb_u64(v: &[u8]) -> u64 {
    let mut a = [0u8; 8];
    for (k, x) in v.iter().take(8).enumerate() {
        a[k] = *x;
    }
    u64::from_le_bytes(a)
}

/// Texte aller Textspeicher (`TSWP.StorageArchive`, Typ 2001/2005 …) einer entpackten IWA-Datei.
fn iwa_texts(d: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < d.len() {
        let Some(n) = varint(d, &mut i) else { break };
        let Some(info) = d.get(i..i.saturating_add(n as usize)) else { break };
        i += n as usize;
        let mut payload_total = 0usize;
        let mut types: Vec<(u64, usize)> = Vec::new();
        for (num, v) in pb_fields(info) {
            if num == 2 {
                let mi = pb_fields(&v);
                let ty = mi.iter().find(|f| f.0 == 1).map(|f| pb_u64(&f.1)).unwrap_or(0);
                let len = mi.iter().find(|f| f.0 == 3).map(|f| pb_u64(&f.1)).unwrap_or(0) as usize;
                payload_total += len;
                types.push((ty, len));
            }
        }
        let mut at = i;
        for (ty, len) in types {
            let Some(p) = d.get(at..at.saturating_add(len)) else { break };
            at += len;
            if ty == 2001 || ty == 2005 {
                for (num, v) in pb_fields(p) {
                    if num == 3 {
                        if let Ok(s) = String::from_utf8(v) {
                            if !s.trim().is_empty() {
                                out.push(s);
                            }
                        }
                    }
                }
            }
        }
        i = i.saturating_add(payload_total).min(d.len());
    }
    out
}

/// Attribut einer Pages-Angabe unabhängig vom Namensraum (`sf:path`, `sfa:s` …).
fn pg_attr<'a>(n: roxmltree::Node<'a, '_>, name: &str) -> Option<&'a str> {
    n.attributes().find(|a| a.name() == name).map(|a| a.value())
}

/// Bildtyp einer Pages-Datei aus dem Namen (`None` für Nichtbilder und Vorschaubilder).
fn pages_image_mime(path: &str) -> Option<&'static str> {
    let l = path.to_ascii_lowercase();
    if l.contains("thumb") || l.contains("-small") || l.contains("preview") {
        return None;
    }
    match l.rsplit('.').next()? {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

/// `<img>` für eine Bilddatei des Pakets (`None`, wenn sie fehlt oder kein Bild ist).
fn pages_img(path: &str, file: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<String> {
    let mime = pages_image_mime(path)?;
    let d = file(path)?;
    (!d.is_empty()).then(|| format!("<p><img src=\"data:{mime};base64,{}\"></p>\n", b64_enc(&d)))
}

/// Tabelle aus einem `tabular-model` (Pages ’09): Zellen aus dem Datenspeicher, zeilenweise nach der Spaltenzahl des Rasters.
fn pages_table(m: roxmltree::Node) -> Option<String> {
    let cols = m.descendants().filter(|n| n.is_element() && n.tag_name().name() == "grid").find_map(|g| pg_attr(g, "numcols")?.trim().parse::<usize>().ok())?;
    if cols == 0 || cols > 64 {
        return None;
    }
    let ds = m.descendants().find(|n| n.is_element() && n.tag_name().name() == "datasource")?;
    let mut cells: Vec<String> = Vec::new();
    for c in ds.children().filter(|c| c.is_element()).take(100_000) {
        let t = match c.tag_name().name() {
            "t" => c.descendants().find(|d| d.is_element() && d.tag_name().name() == "ct").and_then(|d| pg_attr(d, "s")).map(str::to_string).or_else(|| c.text().map(str::to_string)).unwrap_or_default(),
            "n" | "d" | "b" | "f" => pg_attr(c, "s").or_else(|| pg_attr(c, "v")).unwrap_or("").to_string(),
            _ => String::new(),
        };
        cells.push(t);
    }
    if cells.is_empty() {
        return None;
    }
    let mut h = String::from("<table border=\"1\">\n");
    for row in cells.chunks(cols) {
        h.push_str("<tr>");
        for k in 0..cols {
            h.push_str(&format!("<td>{}</td>", esc(row.get(k).map(String::as_str).unwrap_or(""))));
        }
        h.push_str("</tr>\n");
    }
    h.push_str("</table>\n");
    Some(h)
}

fn pages_index_xml(xml: &str, file: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<String, String> {
    let x = roxmltree::Document::parse(xml).map_err(|_| "Die Pages-Datei (index.xml) ist beschädigt.".to_string())?;
    let mut html = String::from("<html><body>\n");
    let mut n = 0;
    let mut used: Vec<String> = Vec::new();
    for p in x.descendants().filter(|n| n.is_element() && matches!(n.tag_name().name(), "p" | "tabular-model" | "data")) {
        if p.ancestors().skip(1).any(|a| a.is_element() && a.tag_name().name() == "tabular-model") {
            continue;
        }
        match p.tag_name().name() {
            "tabular-model" => {
                if let Some(t) = pages_table(p) {
                    n += 1;
                    html.push_str(&t);
                }
                continue;
            }
            "data" => {
                // eingebettetes Bild: Pfad im Paket (jede Datei nur einmal)
                if let Some(path) = pg_attr(p, "path").filter(|q| !used.iter().any(|u| u == q)) {
                    if let Some(i) = pages_img(path, file) {
                        used.push(path.to_string());
                        n += 1;
                        html.push_str(&i);
                    }
                }
                continue;
            }
            _ => {}
        }
        let mut s = String::new();
        for c in p.descendants().filter(|c| c.is_element() || c.is_text()) {
            if c.is_text() {
                if c.parent().is_some_and(|q| q.is_element() && matches!(q.tag_name().name(), "span" | "p" | "link" | "ghost-text" | "text-storage")) {
                    s.push_str(&esc(c.text().unwrap_or("")));
                }
            } else {
                match c.tag_name().name() {
                    "br" | "lnbr" => s.push_str("<br>"),
                    "tab" => s.push('\t'),
                    _ => {}
                }
            }
        }
        // Stellvertreter-Zeichen
        let s = s.replace('\u{fffc}', "");
        if s.trim().is_empty() && n == 0 {
            continue;
        }
        n += 1;
        html.push_str(&format!("<p>{s}</p>\n"));
    }
    if n == 0 {
        return Err("In der Pages-Datei wurde kein Text gefunden.".into());
    }
    html.push_str("</body></html>");
    Ok(html)
}

/// Liest eine Pages-Datei: Text soweit lesbar, sonst die Vorschau.
pub fn import_pages(b: &[u8]) -> Result<(Doc, Images), String> {
    let e = zip_entries(b).map_err(|_| "Das ist keine gültige Pages-Datei.".to_string())?;
    let find = |n: &str| e.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)).map(|(_, d)| d.clone());
    // Pages ’09: index.xml (auch gepackt)
    let xml = find("index.xml").or_else(|| {
        find("index.xml.gz").and_then(|g| {
            use std::io::Read;
            let mut s = Vec::new();
            flate2::read::GzDecoder::new(&g[..]).read_to_end(&mut s).ok().map(|_| s)
        })
    });
    if let Some(x) = xml {
        if let Ok(h) = pages_index_xml(&String::from_utf8_lossy(&x), &find) {
            return Ok(super::html::import(&h));
        }
    }
    // neuere Fassungen: IWA
    let mut texts = Vec::new();
    let mut names: Vec<&String> = e.iter().map(|(n, _)| n).filter(|n| n.starts_with("Index/") && n.ends_with(".iwa")).collect();
    names.sort();
    // Document.iwa zuerst
    names.sort_by_key(|n| !n.ends_with("Document.iwa"));
    for n in names {
        if let Some(d) = find(n) {
            texts.extend(iwa_texts(&iwa_unpack(&d)));
        }
    }
    if !texts.is_empty() {
        let mut h = String::from("<html><body>\n");
        for t in texts {
            for l in t.replace('\u{fffc}', "").replace('\u{2028}', "\n").split(['\n', '\r', '\u{2029}']) {
                h.push_str(&format!("<p>{}</p>\n", esc(l)));
            }
        }
        // Bilder aus dem Ordner „Data“ (Vorschaubilder ausgenommen), in Dateinamenreihenfolge am Ende
        let mut imgs: Vec<&String> = e.iter().map(|(n, _)| n).filter(|n| n.starts_with("Data/") && pages_image_mime(n).is_some()).collect();
        imgs.sort();
        for n in imgs.into_iter().take(200) {
            if let Some(i) = pages_img(n, &find) {
                h.push_str(&i);
            }
        }
        h.push_str("</body></html>");
        return Ok(super::html::import(&h));
    }
    // Vorschau
    for n in ["QuickLook/Preview.pdf", "preview.pdf"] {
        if let Some(p) = find(n) {
            if let Ok(r) = super::pdfin::import(&p, "") {
                return Ok(r);
            }
        }
    }
    for n in ["QuickLook/Preview.jpg", "preview.jpg", "QuickLook/Thumbnail.jpg", "thumbnail.jpg", "QuickLook/Preview.png", "preview.png"] {
        if let Some(p) = find(n) {
            let mime = if n.ends_with("png") { "image/png" } else { "image/jpeg" };
            let h = format!("<html><body><p>Der Text dieser Pages-Datei ließ sich nicht lesen. Hier ist die Vorschau.</p><p><img src=\"data:{mime};base64,{}\"></p></body></html>", b64_enc(&p));
            return Ok(super::html::import(&h));
        }
    }
    Err("In der Pages-Datei wurde weder Text noch eine Vorschau gefunden.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ownwrite::io::text::fixtures::{all_text, check};

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let v: Vec<(String, Vec<u8>, bool)> = files.iter().map(|(n, d)| (n.to_string(), d.to_vec(), true)).collect();
        crate::ownwrite::io::encrypt::zip_write(&v).unwrap()
    }

    #[test]
    fn pages_09_index_xml() {
        let xml = r#"<?xml version="1.0"?><sl:document xmlns:sl="http://developer.apple.com/namespaces/sl" xmlns:sf="http://developer.apple.com/namespaces/sf"><sf:text-storage><sf:text-body><sf:p sf:style="x"><sf:span sf:style="y">Titel der Seite</sf:span></sf:p><sf:p><sf:span>Zeile<sf:br/>zwei und<sf:tab/>Tab</sf:span></sf:p></sf:text-body></sf:text-storage></sl:document>"#;
        let z = zip_of(&[("index.xml", xml.as_bytes()), ("QuickLook/Thumbnail.jpg", &[1, 2, 3])]);
        assert!(is_pages(&z));
        let (d, _) = import_pages(&z).unwrap();
        check(&d);
        let t = all_text(&d);
        assert!(t.contains("Titel der Seite") && t.contains("Zeile") && t.contains("zwei und"), "{t}");
    }

    #[test]
    fn pages_09_tabelle_und_bild() {
        let xml = r#"<?xml version="1.0"?><sl:document xmlns:sl="http://developer.apple.com/namespaces/sl" xmlns:sf="http://developer.apple.com/namespaces/sf" xmlns:sfa="http://developer.apple.com/namespaces/sfa"><sf:text-storage><sf:text-body><sf:p>Vor der Tabelle</sf:p><sf:tabular-model><sf:grid sf:numcols="2" sf:numrows="2"><sf:datasource><sf:t><sf:ct sfa:s="A1"/></sf:t><sf:t><sf:ct sfa:s="B1"/></sf:t><sf:t><sf:ct sfa:s="A2"/></sf:t><sf:n sfa:v="42"/></sf:datasource></sf:grid></sf:tabular-model><sf:image-media><sf:data sf:path="Data/bild.png"/><sf:data sf:path="Data/bild-small.png"/></sf:image-media><sf:p>Nach dem Bild</sf:p></sf:text-body></sf:text-storage></sl:document>"#;
        let png = crate::ownwrite::io::text::fixtures::png(4, 3);
        let z = zip_of(&[("index.xml", xml.as_bytes()), ("Data/bild.png", &png[..]), ("Data/bild-small.png", &png[..])]);
        let (d, imgs) = import_pages(&z).unwrap();
        check(&d);
        let t = all_text(&d);
        assert!(t.contains("Vor der Tabelle") && t.contains("A1") && t.contains("B1") && t.contains("A2") && t.contains("42") && t.contains("Nach dem Bild"), "{t}");
        assert!(d.body().blocks.iter().any(|b| matches!(b, crate::ownwrite::model::Block::Table(t) if t.rows.len() == 2)), "keine Tabelle mit zwei Zeilen");
        assert_eq!(d.frames.len(), 1, "genau ein Bild (Vorschaubild ausgenommen)");
        assert_eq!(imgs.len(), 1);
    }

    #[test]
    fn pages_iwa_bilder_aus_dem_datenordner() {
        // Text wie im IWA-Test, dazu zwei Bilder und ein Vorschaubild im Ordner „Data“
        let text = "Text im Archiv";
        let mut payload = vec![(3 << 3) | 2, text.len() as u8];
        payload.extend_from_slice(text.as_bytes());
        let mi = [1 << 3, 0xD1, 0x0F, 3 << 3, payload.len() as u8];
        let mut info = vec![1 << 3, 7, (2 << 3) | 2, mi.len() as u8];
        info.extend_from_slice(&mi);
        let mut raw = vec![info.len() as u8];
        raw.extend_from_slice(&info);
        raw.extend_from_slice(&payload);
        let mut sn = vec![raw.len() as u8, (60 << 2) as u8, (raw.len() - 1) as u8];
        sn.extend_from_slice(&raw);
        let mut iwa = vec![0, sn.len() as u8, 0, 0];
        iwa.extend_from_slice(&sn);
        let jpg = crate::ownwrite::io::text::fixtures::png(5, 5);
        let z = zip_of(&[("Index/Document.iwa", &iwa), ("Data/a-1.png", &jpg[..]), ("Data/b-2.png", &crate::ownwrite::io::text::fixtures::png(6, 6)[..]), ("Data/a-1-small-3.png", &jpg[..])]);
        let (d, imgs) = import_pages(&z).unwrap();
        assert!(all_text(&d).contains("Text im Archiv"));
        assert_eq!(d.frames.len(), 2);
        assert_eq!(imgs.len(), 2);
    }

    fn pb_varint(mut v: u64, o: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                o.push(b);
                break;
            }
            o.push(b | 0x80);
        }
    }

    #[test]
    fn pages_iwa_mit_snappy_und_protobuf() {
        // StorageArchive: Feld 3 = Text
        let text = "Absatz aus dem Textspeicher\nund noch einer";
        let mut payload = vec![(3 << 3) | 2];
        pb_varint(text.len() as u64, &mut payload);
        payload.extend_from_slice(text.as_bytes());
        // ArchiveInfo: Feld 1 = Kennung, Feld 2 = MessageInfo { 1 = Typ 2001, 3 = Länge }
        let mut mi = vec![1 << 3];
        pb_varint(2001, &mut mi);
        mi.push(3 << 3);
        pb_varint(payload.len() as u64, &mut mi);
        let mut info = vec![1 << 3, 7, (2 << 3) | 2];
        pb_varint(mi.len() as u64, &mut info);
        info.extend_from_slice(&mi);
        let mut raw = Vec::new();
        pb_varint(info.len() as u64, &mut raw);
        raw.extend_from_slice(&info);
        raw.extend_from_slice(&payload);
        // Snappy: nur Literal
        let mut sn = Vec::new();
        pb_varint(raw.len() as u64, &mut sn);
        sn.push(((60 << 2) | 0) as u8);
        sn.push((raw.len() - 1) as u8);
        sn.extend_from_slice(&raw);
        let mut iwa = vec![0, sn.len() as u8, (sn.len() >> 8) as u8, (sn.len() >> 16) as u8];
        iwa.extend_from_slice(&sn);
        let z = zip_of(&[("Index/Document.iwa", &iwa), ("Metadata/Properties.plist", b"x")]);
        assert!(is_pages(&z));
        let (d, _) = import_pages(&z).unwrap();
        let t = all_text(&d);
        assert!(t.contains("Absatz aus dem Textspeicher") && t.contains("und noch einer"), "{t}");
        // Snappy mit Rückverweis: "abcabcabc"
        let sn2 = [9u8, (2 << 2) | 0, b'a', b'b', b'c', (5 << 2) | 2, 3, 0];
        assert_eq!(snappy_decode(&sn2).unwrap(), b"abcabcabc");
        assert!(snappy_decode(&[5, 0xFF]).is_err());
    }

    #[test]
    fn pages_nur_vorschau_und_kaputt() {
        let z = zip_of(&[("Index/Document.iwa", &[1, 2]), ("QuickLook/Preview.jpg", &[0xFF, 0xD8, 0xFF, 0xE0])]);
        assert!(import_pages(&z).is_ok());
        assert!(import_pages(b"PK nicht").is_err());
        let z = zip_of(&[("index.xml", b"<kaputt")]);
        assert!(import_pages(&z).is_err());
    }
}
