# OwnWrite – Aufbau der Textverarbeitung

OwnWrite ist die Textverarbeitung von OwnDraw (ab 4.54 neu geschrieben: Menüs, Leisten, Seitenleiste,
Dialoge, Formatvorlagen). Dieses Dokument ist die verbindliche Landkarte für alle, die daran arbeiten.

## Schichten

| Schicht | Ort | Inhalt |
|---|---|---|
| Kern | `crates/owndraw-core/src/ownwrite/` | Modell, Vorlagen, Bearbeiten, Satz, Zeichnen, Dateiformate – ohne Oberfläche |
| Oberfläche | `crates/owndraw/src/ui/ownwrite/` | egui: Menüleiste, Symbolleisten, Lineale, Dokumentansicht, Seitenleiste, Statusleiste, Dialoge |
| Alt | `crates/owndraw-core/src/office/` | Lesemodell des Editors 4.51–4.53. Wird nur noch gebraucht, um alte Dateien zu übernehmen (`ownwrite::io::legacy`) |

## Kern: Module

| Modul | Aufgabe |
|---|---|
| `props.rs` | Eigenschaften: `CharProps`/`CharFmt`, `ParaProps`/`ParaFmt` (Teilmenge mit `Option` / voll aufgelöst), `PageProps`, `TableProps`, `CellProps`, Rahmen-Aufzählungen |
| `style.rs` | `StyleSheet`: Absatz-, Zeichen-, Seiten-, Listen-, Rahmen-, Tabellenvorlagen; Vererbung; mitgelieferte Vorlagen (deutsche Standardnamen) |
| `model.rs` | `Doc`, `Story`, `Block`, `Para`, `Run`, `Attr`, `Inline`, `Field`, `Table`, `Frame`, `Note`, `Section`, `Comment`, `Pos` |
| `fonts.rs` | Fünf eingebettete Schriftfamilien, Laufweiten, Umrisse; `family_of(name)`; Ausweichschriften für Hebräisch und Arabisch (Noto Sans Hebrew/Arabic, OFL, Teilmengen, `ScriptFont`, auch für egui und PDF-Einbettung) |
| `numbering.rs` | Listen-, Kapitel-, Beschriftungs-, Notennummern |
| `fields.rs` | Feldinhalte |
| `layout/` | Satz: `mod.rs` Ausgabetypen, `query.rs` Abfragen (Cursor, Treffer, Auswahl), `engine.rs` Satzmaschine |
| `edit.rs`, `nav.rs`, `lists.rs`, `find.rs`, `track.rs` | Text bearbeiten, bewegen, Listen, Suchen/Ersetzen, Änderungen |
| `table.rs`, `frames.rs`, `notes.rs`, `styleops.rs`, `stats.rs` | Tabellen, Rahmen/Bilder, Noten/Kommentare/Textmarken/Bereiche, Vorlagenverwaltung, Statistik |
| `index.rs`, `merge.rs`, `templates.rs` | Verzeichnisse, Seriendruck, Dokumentvorlagen (auch Brief-Assistent, Visitenkarten) |
| `access.rs`, `redact.rs`, `mailout.rs` | Barrierefreiheitsprüfung, Schwärzen, Serienbrief als E-Mail (.eml, ZIP, mailto) |
| `render.rs`, `objects.rs` | Seiten zeichnen (Vektor, PDF, Raster, Vorschaubild), Formen/Diagramme/Formeln |
| `fill.rs` | `Fill` (einfarbig, Verlauf, Bild, Muster, Schraffur, Transparenz) und Zeichnen als Vektor-Befehle; altes Farbfeld `bg` bleibt, `Fill::eff`/`store` verbinden beide |
| `shapes.rs`, `chart.rs` | Formentabelle (`DEFS`, `StdShape`, Ziehpunkte) und Diagramme mit `ChartOpts` |
| `qr.rs`, `barcode.rs` | QR-Encoder (Version 1–40, Byte-Modus, Reed-Solomon, Masken) und Strichcodes (EAN-13/8, UPC-A, Code 128/39) |
| `gfx.rs`, `clipart.rs` | Pfadknoten (Polygon/Kurve), ImageMap-Bereiche, Bildverknüpfungen; mitgelieferte Vektor-Clipart-Themen |
| `io/` | `legacy.rs` (alte Dokumente), `odt.rs`, `docx.rs`, `html.rs`, `rtf.rs`, `text.rs` |
| `io/` (weitere) | `encrypt.rs` (Kennwortschutz ODF/OOXML, Schreibschutz), `package.rs` (Schriften einbetten, Schreibschutz in ODT/DOCX), `cfb.rs` (Verbunddateien), `doc97.rs` (Word 97–2003), `word2003.rs` (Word-2003-XML), `ebook.rs` (EPUB/DocBook lesen), `pdfin.rs` (PDF-Textebene lesen), `wiki.rs` (MediaWiki), `pptx.rs` (Gliederung an Präsentation) |
| `master.rs`, `xforms.rs` | Globaldokument (Einträge, Teildokumente einfügen/verschieben, Aufteilen nach Überschrift, Zusammenführen) und XML-Formular (XForms-Modell: Instanz als XML-Baum, Bindungen mit Pfad/Typ/Pflicht/Bedingung/Berechnung, Übermittlungen, ODF `xforms:model`) |
| `printers.rs`, `userdict.rs` | Druckerliste (`lpstat`/PowerShell) und `lp`-Argumente (Drucker, Schacht, beidseitig, Farbe); eigene Hunspell-Wörterbücher (`.aff`/`.dic`) und Thesaurus (`.dat`) der Benutzer, in `lang.rs`/`thes.rs` eingehängt; geladene Schriften als Ausweichkette in `fonts.rs` |
| `collab.rs` | Live-Zusammenarbeit: Operationen (`TOp`), Diff zweier Stände, Anwenden, Transformieren (OT), Abgleich `Client` und `Server`; Protokoll in `docs/web-api.md` |
| `sig/` | Digitale Signaturen: `der.rs` (ASN.1), `keys.rs` (X.509, PKCS#12, PEM, RSA/ECDSA, selbst signierte Zertifikate, verschlüsselte Ablage), `c14n.rs` (Canonical XML), `xmldsig.rs` (ODT `META-INF/documentsignatures.xml`, DOCX `_xmlsignatures/`), `pdf.rs` (CMS, `adbe.pkcs7.detached`, inkrementell); Fremdbibliotheken `rsa`, `p256`, `des`, `rc2`, `rand_core` (RustCrypto, MIT OR Apache-2.0) |
| `crypt.rs`, `pdfout.rs` | Eigene Kryptografie (SHA-1/2, MD5, HMAC, PBKDF2, AES, Blowfish, RC4); PDF-Ausgabe mit PDF/A, Tags, eingebetteten Schriften und Kennwort |

## Oberfläche: Module

| Modul | Aufgabe |
|---|---|
| `mod.rs` | Zustand `Writer`, Aufbau des Fensters, Bildschirmfoto-Test `shots` |
| `cmd.rs` | Befehle `Cmd`, Liste `CMDS` (Name, Kürzel, Icon, Admin-Schalter) und Menübaum `MENUS` |
| `exec.rs` | Befehle ausführen, Zustand der Menüpunkte (an/aus, angehakt), Tastenkürzel |
| `ops.rs` | Bearbeiten an der Schreibmarke: Tippen, Auswahl, Rückgängig, AutoKorrektur |
| `files.rs` | Öffnen, Einfügen, Export (`TextFmt`), Drucken |
| `extra.rs`, `opts.rs` | Ansicht-, Hilfe- und Extras-Befehle ohne eigenes Fenster (Falten, Navigation, Wortergänzung …) und die gespeicherten OwnWrite-Optionen |
| `menubar.rs`, `toolbar.rs`, `ruler.rs`, `statusbar.rs` | Menüleiste, Symbolleisten (Standard, Format, Tabelle, Rahmen, Zeichnung, Änderungen, Formular), Lineale, Statusleiste |
| `canvas/` | Blatt zeichnen (`paint.rs`) und Eingabe mit Maus, Touch, Stift, Tastatur (`input.rs`) |
| `sidebar/` | Bereiche Eigenschaften, Seite, Formatvorlagen, Galerie, Navigator, Vorlageninspektor |
| `dialogs/` | Dialoge in Gruppen `format/`, `insert/`, `object/`, `tools/`, `page.rs`, `table.rs` |
| `signatur.rs` | Datei ▸ Digitale Signaturen (Signieren, Anzeigen, Entfernen, vorhandenes PDF), Zertifikatsablage (`writer_certs`, Schlüssel verschlüsselt), Prüfen beim Öffnen, Statusleistenfeld „Signatur“ |
| `globaldok.rs` | Befehle zu Globaldokument und XML-Formular, Übermitteln, Makros an Feldern/Rahmen auslösen, Vorschau schwebender Rahmen (Navigator-Globalansicht: `sidebar/globalnav.rs`, Datennavigator: `sidebar/xforms.rs`) |
| `live.rs` | Live-Zusammenarbeit für Dokumente am Server: Verbindung, eigene Änderungen senden, fremde übernehmen (Schreibmarke und Rückgängig-Stände werden nachgeführt), fremde Schreibmarken, Teilnehmer in der Statusleiste, Datei ▸ Teilen und einladen |
| `widgets.rs`, `icons.rs`, `demo.rs` | Gemeinsame Bedienelemente, gezeichnete Icons, Beispieldokument und Demo-Bausteine |

Bildschirmfotos ohne Fenster:
`WSHOT_DIR=/tmp/bilder WSHOT="haupt=wfull;zeichen=wcmd=Zeichen!dunkel;handy=wfull@400x800" cargo test -p owndraw --lib ui::ownwrite::shots -- --ignored`
(Bausteine: `wfull`, `wsel`, `wtable`, `wframe`, `wfind`, `wmarks`, `wweb`, `wnoside`, `wside=<bereich>`, `wzoom=<n>`,
`wcmd=<Befehlsname>` öffnet den Dialog eines Befehls). Der Test `exec::tests::alle_befehle_laufen` führt jeden Befehl
in vier Lagen aus und prüft, dass das Dokument heil bleibt.

## Modell in Kürze

* Ein Dokument besteht aus **Stories** (`Doc::stories`, Story `0` = Haupttext). Jede Tabellenzelle, Kopf-/Fußzeile,
  Fuß-/Endnote und jeder Textrahmen hat eine eigene Story. Eine Story ist eine Liste von Blöcken: Absatz oder Tabelle.
* `Pos { s, b, o }` = Story, Blockindex, Zeichenabstand. Eine Auswahl liegt immer in **einer** Story; Zellbereiche
  sind eine eigene Auswahlart der Oberfläche.
* Eingebettetes (Feld, Fußnotenzeichen, Rahmenanker, Textmarke, Steuerelement) ist **ein Zeichen** `OBJ` (U+FFFC) in
  einem eigenen `Run` mit `Attr::inl`. Tabulator = `'\t'`, weicher Zeilenumbruch = `LINE_BREAK` (U+2028).
  Seiten-/Spaltenumbruch ist eine Absatzeigenschaft (`ParaProps::break_before`).
* Formatierung dreistufig: Absatzvorlage → Zeichenvorlage (`Attr::cs`) → direkte Formatierung (`Attr::p`, `Para::p`).
  Aufgelöst wird mit `StyleSheet::para_fmt` / `char_fmt`.
* Listen: `ParaProps::list` (Name der Listenvorlage) + `Para::level`. Kapitelnummerierung: `Settings::outline_list`.
* Bereiche: `Para::sec`/`Table::sec` → `Doc::sections`. Verzeichnisse sind Bereiche mit `Section::index`.
* Blöcke liegen in `Arc`; ändern nur über `Story::para_mut`/`table_mut`. Dadurch sind Rückgängig-Stände billig und der
  Satz erkennt unveränderte Absätze.
* Invarianten stehen am Anfang von `model.rs`; `Story::fix`, `Doc::repair`, `Doc::gc` stellen sie her.
* Einheiten: Längen in pt (1 cm = 28,3465 pt), Farben `0xAARRGGBB` (0 = keine/automatisch), Zeit als ISO-Text.

## Regeln für die Arbeit

* Sprache: Kommentare, Bezeichner-Dokumentation und alle Texte der Oberfläche auf **Deutsch**; übliche deutsche
  Office-Begriffe.
* **Kein `cargo fmt`** (das Repo ist bewusst unformatiert, lange Zeilen sind üblich). Keine neuen Abhängigkeiten (Ausnahme: die Signatur-Bibliotheken von `sig/`).
* Kern-Funktionen dürfen bei beliebigen Eingaben **nicht abstürzen** (Positionen begrenzen, keine `unwrap` auf
  Nutzerdaten, keine Endlosschleifen bei kaputten Vorlagenketten).
* Jede Bearbeitungsfunktion hält die Invarianten ein und gibt die neue Cursorposition zurück.
* Tests stehen im selben Modul (`#[cfg(test)] mod tests`), deutsche Testnamen, Aufruf z. B.
  `CARGO_BUILD_JOBS=2 cargo test -p owndraw-core --lib ownwrite::edit`.
* Jedes Modul hat einen Besitzer. Wer in einer fremden Datei (vor allem `model.rs`, `props.rs`, `style.rs`,
  `layout/mod.rs`) etwas braucht, ergänzt es **nur additiv** (neues Feld mit `#[serde(default)]`, neue Funktion) und
  nennt es im Abschlussbericht.
* Jede neue Editor-Funktion braucht einen Eintrag in `crates/owndraw/tutorial.json` (siehe `CONTRIBUTING.md`).
* Live-Zusammenarbeit: Neue Felder in `Doc` müssen in `ownwrite::collab` (`PARTS`) aufgenommen werden, sonst werden sie
  live nicht übertragen (der Test `alle_dokumentteile_werden_abgeglichen` prüft das).
