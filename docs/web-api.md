# OwnDraw Web: Schnittstelle Web-App ↔ Server (Vertrag)

Gilt für `crates/owndraw-web` (Browser, WebAssembly) und `crates/owndraw-server` (axum + SQLite).
Domain im Betrieb: `https://owndraw.thepepelex.at` (Caddy davor, Auto-HTTPS). Alles läuft unter einer Origin.

## Rollen

| Rolle | Darf |
|---|---|
| Gast (kein Account) | Editor vollständig, Import per Upload, Speichern nur als Download (`.owndraw`, PNG, PDF …) |
| Gast mit Gast-ID | über einen Einladungslink beigetreten: eigene ID `<Name>#XXXX`, arbeitet an den eingeladenen Boards live mit (Rolle des Links); keine eigenen Boards am Server, kein Passwort, keine Lizenz |
| Account ohne Lizenz | wie Gast; kann zu fremden Boards eingeladen werden und dort mitarbeiten |
| Account mit gültiger Lizenz | zusätzlich Boards am Server speichern, Boards teilen, Kollaboration starten |
| Admin | Admin-Panel `/admin`: Nutzer, Lizenzcodes, Mitteilungen, Wartungsmodus, Updates |

Lizenz gültig = eingelöst, nicht widerrufen, `expires_at` leer oder in der Zukunft. Läuft sie ab, bleiben Boards
erhalten, sind aber nur noch lesbar/herunterladbar (kein Speichern, kein Teilen).

## Auslieferung (Pfade)

- `/` → Web-App (statischer Ordner `web/`: `index.html`, `owndraw_web.js`, `owndraw_web_bg.wasm`, Icons)
- `/admin` → Admin-Panel (eigenes kleines HTML/JS, im Server-Binary eingebettet)
- `/api/...` → JSON-API, unten
- `/api/collab/{board_id}` → WebSocket für Live-Zusammenarbeit (siehe „Kollaboration“)

## Allgemein

- JSON (`Content-Type: application/json`), UTF-8. Fehler: HTTP-Status + `{"error":"code","message":"Text auf Deutsch"}`.
  Codes: `unauthorized` (401), `forbidden` (403), `license_required` (403), `not_found` (404), `conflict` (409),
  `invalid` (400), `too_large` (413), `quota` (507), `rate_limited` (429), `maintenance` (503, siehe „Wartungsmodus“),
  `feature_off` (403, vom Admin ausgeschaltet, siehe „Freigaben“).
- Anmeldung per Cookie `owndraw_session` (HttpOnly, Secure, SameSite=Lax, 30 Tage). Schreibende Anfragen
  brauchen zusätzlich Header `X-OwnDraw: 1` (CSRF-Schutz; einfache Formulare können ihn nicht setzen).
- Zeiten: Unix-Sekunden (i64). IDs: UUID-Strings.

## Konto

| Methode | Pfad | Body → Antwort |
|---|---|---|
| POST | `/api/auth/register` | `{email, password, name}` → `Me` (setzt Cookie). Passwort ≥ 8 Zeichen. |
| POST | `/api/auth/login` | `{email, password}` → `Me` (setzt Cookie) |
| POST | `/api/auth/logout` | – → `{}` |
| GET | `/api/me` | → `Me` oder 401. Bei Admins zusätzlich `mfa: {enabled, verified, recovery_left}` |
| POST | `/api/auth/2fa/setup` | Admin (Passwort genügt), 2FA noch nicht aktiv → `{secret, uri, qr_svg}` (neues TOTP-Geheimnis, noch inaktiv) |
| POST | `/api/auth/2fa/enable` | `{code}` → `{recovery_codes:[10]}`; aktiviert 2FA und bestätigt die Sitzung |
| POST | `/api/auth/2fa/verify` | `{code}` (6 Ziffern oder Wiederherstellungscode) → `Me`; bestätigt die Sitzung |
| POST | `/api/me/password` | `{old, new}` → `{}` |
| POST | `/api/license/redeem` | `{code}` → `Me` |

Gäste (siehe „Einladungslinks“) melden sich nicht an: `login` lehnt sie ab, `me/password` und `license/redeem`
antworten 403. `logout` eines Gastes löscht ihn samt Mitgliedschaften. `register`/`login` mit Gast-Cookie
übernehmen dessen Mitgliedschaften ins Konto (bei doppelter gewinnt `edit`) und löschen den Gast.

```json
Me = {"id":"…","email":"…" (Gast: ""),"name":"…" (Gast: "Mila#K7Q2"),"admin":false,"guest":false,
      "license":{"active":true,"expires_at":1790000000,"quota_mb":500,"used_mb":12.3} | null}
```

## Boards (nur mit gültiger Lizenz für Anlegen/Speichern; Lesen auch für Eingeladene)

Board-Inhalt = die `.owndraw`-Datei (ZIP, Format wie Desktop/Java 2.x) als Binärdaten.

| Methode | Pfad | |
|---|---|---|
| GET | `/api/boards` | → `[BoardInfo]` (eigene + geteilte) |
| POST | `/api/boards` | Body: rohe `.owndraw`-Bytes (`application/octet-stream`), Header `X-Board-Name` (URL-kodiert) → `BoardInfo` |
| GET | `/api/boards/{id}` | → rohe `.owndraw`-Bytes, Header `X-Board-Version` |
| PUT | `/api/boards/{id}` | rohe Bytes, Header `If-Match: <version>` → `BoardInfo`; 409 bei Versionskonflikt (`{…,"version":n}`), 409 mit `"live":true`, solange eine Live-Sitzung läuft |
| PATCH | `/api/boards/{id}` | `{name}` → `BoardInfo` |
| DELETE | `/api/boards/{id}` | nur Besitzer → `{}` |
| GET | `/api/boards/{id}/members` | → `[{user_id,email,name,role,guest}]` (Gäste mit `email:""`) |
| POST | `/api/boards/{id}/members` | `{email, role:"edit"\|"view"}` → Liste; nur Besitzer mit Lizenz |
| DELETE | `/api/boards/{id}/members/{user_id}` | → Liste |
| PUT | `/api/boards/{id}/images/{sha256}.{ext}` | rohe Bildbytes, nur während einer Live-Sitzung; `owner`/`edit`, Lizenz der Besitzerin/des Besitzers |
| GET | `/api/boards/{id}/images/{sha256}.{ext}` | → Bild (aus der Live-Sitzung oder der gespeicherten Datei), 404 solange noch nicht hochgeladen |

```json
BoardInfo = {"id":"…","name":"…","owner":{"id":"…","name":"…"},"role":"owner"|"edit"|"view",
             "version":7,"size":12345,"modified":1790000000}
```

## Einladungslinks (auch für Gäste ohne Konto)

Link = `https://<host>/#invite=<token>` (Token: 48 Hex-Zeichen, im Fragment, damit er nicht in Server-Logs landet;
in der DB nur sein SHA-256). Verwalten nur Besitzer mit gültiger Lizenz, höchstens 20 Links je Board.

| Methode | Pfad | |
|---|---|---|
| GET | `/api/boards/{id}/invites` | → `[Invite]` (ohne Token) |
| POST | `/api/boards/{id}/invites` | `{role:"edit"\|"view", days}` oder `{role, hours}` → `Invite` mit `token` (nur hier). `days` fehlt → 7, `null` → unbefristet, sonst 1–365; `hours` 1–8760 (hat Vorrang) |
| DELETE | `/api/boards/{id}/invites/{invite_id}` | → `[Invite]` (Link ungültig; schon Beigetretene bleiben Mitglied) |
| GET | `/api/invites/{token}` | ohne Anmeldung → `{board:{id,name}, owner:{name}, role}`; 404 wenn ungültig/abgelaufen |
| POST | `/api/invites/{token}/join` | `{name}` → `{me: Me, board: BoardInfo}`. Angemeldet: wird Mitglied (eine `edit`-Rolle wird nicht herabgestuft). Nicht angemeldet: neuer Gast, `name` 1–24 Zeichen (ohne `#`), ID `<name>#XXXX` (eindeutig), setzt Cookie (30 Tage). 403 `license_required`, wenn die Lizenz der Besitzerin/des Besitzers abgelaufen ist |

```json
Invite = {"id":"…","role":"edit","created":1790000000,"expires_at":1790604800|null,"uses":2}
```

Missbrauchsschutz: neue Gäste zählen auf das Registrierungs-Limit je IP (10 je 10 Minuten),
`GET /api/invites/…` und `join` auf ein fünffaches Limit. Gäste ohne gültige Sitzung werden beim Anlegen neuer
Gäste gelöscht.

Max. Größe pro Board 50 MB (einstellbar). Der Speicherplatz der Lizenz (`quota_mb`) zählt nur eigene Boards.

## Kollaboration (WebSocket `GET /api/collab/{board_id}`)

Voraussetzungen: angemeldet (Cookie), Board sichtbar (sonst 404), `Origin` gleich `Host` (sonst 403). Mitlesen darf
jede Rolle; schreiben dürfen `owner`/`edit`, und nur solange die **Besitzerin/der Besitzer** eine gültige Lizenz hat
(geprüft beim Verbinden und alle 30 s). Alle Nachrichten sind JSON-Textframes mit Feld `t`.

**Objekt-IDs**: jedes Objekt hat in der `.owndraw`-Datei ein Feld `"uid"` (16 Hex-Zeichen, zufällig). Ältere
Dateien ohne `uid` (oder mit doppelten) bekommen beim Laden neue. Andere Programme ignorieren das Feld.

Client → Server:

| `t` | Felder | |
|---|---|---|
| `ops` | `cid` (beliebig, vom Client), `ops: [Op]` | Änderungen; Antwort an alle (auch Absender) als `ops`, bei Fehler `nack` nur an den Absender |
| `cursor` | `x`, `y` (Board-Koordinaten, `null` = ausblenden) | wird an die anderen weitergereicht |
| `laser` | `c` (Farbe ARGB als Zahl), `p: [x0,y0,x1,y1,…]` (Board-Koordinaten, höchstens 256 Punkte, eine zusammenhängende Spur) | Laserpointer, wird an die anderen weitergereicht (nie gespeichert, kein Undo, auch mit Leserecht erlaubt) |
| `ping` | – | → `pong` |

Server → Client:

| `t` | Felder |
|---|---|
| `hello` | `proto:1`, `you:{peer,user_id,name,color,role}`, `can_write`, `seq`, `version`, `peers:[Peer]`, `board:{items,layers,bg,dark,…}` (wie `board.json`), `mode` (Seitenmodus wie im Manifest) |
| `ops` | `seq` (fortlaufend), `peer`, `cid`, `ops` – in der Reihenfolge, in der der Server sie angewendet hat |
| `nack` | `cid`, `code` (`forbidden`, `license_required`, `invalid`), `message` |
| `join` / `leave` | `peer` (Objekt bzw. Nummer) |
| `cursor` | `peer`, `x`, `y` |
| `laser` | `peer`, `c`, `p` (wie oben); Spur verblasst beim Empfänger nach 1,5 s |
| `access` | `can_write` (z. B. Lizenz abgelaufen oder wieder gültig) |
| `saved` | `version` (Board wurde gespeichert) |
| `error` | `code`, `message`; danach ggf. Schließen mit Code `4000`, Grund `not_found` (Board gelöscht), `role_changed`, `removed` |
| `pong` | – |

```json
Peer = {"peer":3,"user_id":"…","name":"Ben","color":"#3e63dd","role":"edit"}
Op   = {"o":"up","item":{… Objekt-JSON mit "uid" …},"after":"<uid>"|null}   // einfügen/ersetzen, über "after" (null = ganz unten)
     | {"o":"mv","uid":"…","after":"<uid>"|null}                            // Reihenfolge ändern
     | {"o":"del","uid":"…"}
     | {"o":"board","layers":[…],"mode":{…},"bg":"…","dark":false}         // Ebenen, Seiten, Hintergrund
```

Regeln: Der Server ist die Reihenfolge-Instanz; gleiches Objekt gleichzeitig bearbeitet → letzter gewinnt. Fehlt der
Vorgänger von `after`, bleibt ein vorhandenes Objekt an seinem Platz bzw. kommt ein neues nach oben. Bilder
(`image`-Objekte, Name `<sha256>.<ext>`) lädt der Client vor der Operation per `PUT …/images/…` hoch. Der Server
speichert geänderte Räume höchstens alle 5 s, wenn der letzte Teilnehmer geht und beim Beenden/Update (neue
`version`, Vorschaubild). Während eine Sitzung läuft, antwortet `PUT /api/boards/{id}` mit 409 `live:true`.

## Kollaboration im Textdokument (gleicher WebSocket, Dokumente mit `kind: "text"`)

Ist das Board ein Textdokument (OwnWrite, `text.json` im Archiv), legt der Server einen **Text-Raum** an: Stand als
OwnWrite-Modell, die zuletzt angewendeten Operationsgruppen (höchstens 2000) und je Teilnehmer ein eigener
Kennungsblock. Anmeldung, Rollen, Lizenzprüfung, Einladungslinks, Gäste, Speichern (alle 5 s, beim Verlassen; mit
Vorschaubild der ersten Seite) und `409 live:true` für PUT gelten wie bei Boards. Der Admin kann die Funktion
`office_live` sperren (Nicht-Admins bekommen dann `error` `feature_off` und Close 4000).

Unterschiede zum Board-Protokoll:

| Richtung | `t` | Felder |
|---|---|---|
| S → C | `hello` | zusätzlich `kind:"text"`, `text` (ganzes Dokument wie `text.json`), `seq`, `cids` (Schlüssel der letzten 64 Gruppen), `id_base` (erste Kennung des eigenen Blocks von 16384 für Stories, Rahmen, Noten …); kein `board`/`mode` |
| C → S | `tops` | `cid` (Zahl), `base` (zuletzt gesehene `seq`), `key` (beliebiger Schlüssel, z. B. `<sitzung>-<cid>`), `ops: [TOp]` |
| S → C | `tops` | `seq`, `peer`, `cid`, `ops` – so, wie der Server sie (transformiert) angewendet hat; an alle, auch an den Absender als Bestätigung |
| S → C | `nack` | zusätzlich Code `resync`: `base` zu alt oder unbekannt → neu verbinden |
| C ↔ S | `tcursor` | `cur`, `anchor` als `{s,b,o}` (Story, Block, Zeichen) bzw. `null`; wird an die anderen mit `peer` weitergereicht |

```json
TOp = {"o":"text","s":0,"b":3,"t":[{"R":5},{"D":2},{"I":[Run…]}]}  // Absatztext: behalten/löschen/einfügen (Zeichen)
    | {"o":"head","s":0,"b":3,"p":{Absatz ohne runs}}               // Absatzeigenschaften (zuletzt gewinnt)
    | {"o":"blocks","s":0,"t":[{"R":2},{"I":[Block…]}]}             // Blöcke einfügen/löschen
    | {"o":"block","s":0,"b":4,"v":{"table":{…}}}                   // Block ersetzen (Tabelle, Rückfall)
    | {"o":"story","s":17,"v":{Story}|null}                         // Story anlegen/ersetzen/entfernen
    | {"o":"part","k":"styles"|"set"|"frame:12"|"note:5"|"next_id"|…,"v":…}  // übrige Teile (zuletzt gewinnt; next_id: Maximum)
```

Regeln (einfaches OT): Ein Client hat höchstens eine Gruppe unterwegs. Der Server transformiert eine Gruppe gegen alle
nach `base` angewendeten und vergibt die nächste `seq`; der Client transformiert fremde Gruppen gegen seine
unbestätigten. Einfügungen an gleicher Stelle: die früher eingeordnete steht links. Änderungen in einem gelöschten
Absatz bzw. einer ersetzten Story entfallen. Nach einer Trennung gleicht der Client über das Hello ab (Drei-Wege:
letzter bestätigter Stand, eigener Stand, Serverstand; `cids` zeigt, ob die letzte Gruppe angekommen ist). Bilder lädt
der Client wie bei Boards vor der Gruppe hoch (`PUT …/images/…`) und holt fremde nach. Umsetzung:
`owndraw_core::ownwrite::collab`.

## Admin (`admin:true`)

Alle `/api/admin/*`-Routen brauchen eine mit Passwort **und** 2FA-Code bestätigte Sitzung, sonst 403
`mfa_required` (ab 4.16.0). Falsche Codes: 401; nach 5 Fehlversuchen je Konto 15 min 429 `rate_limited`.
Ein TOTP-Code gilt nur einmal (Fenster ±1 Schritt à 30 s). Notfall-Reset: `owndraw-server admin reset-2fa <email>`.

| Methode | Pfad | |
|---|---|---|
| GET | `/api/admin/users` | → `[{id,email,name,admin,disabled,created,license,used_mb,boards}]` |
| PATCH | `/api/admin/users/{id}` | `{disabled?, admin?}`; `disabled:true` meldet ab und löscht sofort alle eigenen Boards (Dateien, Mitglieder, Einladungen, Live-Räume) |
| POST | `/api/admin/users/{id}/license` | `{active:false}` deaktiviert die Lizenz (`revoked`); `{active:true, code?}` weist einen freien Code zu, sonst wird die deaktivierte Lizenz wieder aktiv bzw. (keine/abgelaufen) ein neuer Code mit `{days:null\|n, quota_mb}` erzeugt → Nutzer-Objekt |
| DELETE | `/api/admin/users/{id}` | löscht Nutzer + eigene Boards |
| POST | `/api/admin/2fa/recovery-codes` | `{code}` (aktueller App-Code) → `{recovery_codes:[10]}`; alte werden ungültig |
| GET | `/api/admin/licenses` | → `[License]` |
| POST | `/api/admin/licenses` | `{count, days:null\|n, quota_mb, note}` → `[License]` (neu erzeugte Codes) |
| PATCH | `/api/admin/licenses/{code}` | `{revoked?, expires_at?, quota_mb?, note?}` |
| DELETE | `/api/admin/licenses/{code}` | löscht die Lizenz endgültig; eine zugewiesene wird vorher deaktiviert (Nutzer verliert Lizenzrechte, Boards bleiben) |
| GET | `/api/admin/stats` | → `{time, online_minutes, online:{account,guest}, users:{account,guest}, boards_created:{account,guest,total_ever}, boards_active:{account,guest,list:[{id,name,owner,accounts,guests}]}, stored:{boards,bytes}}` (Definitionen: `server.md` → Übersicht) |
| GET | `/api/admin/update` | → `{current, latest, available, auto:false, auto_hour:3, last_check, log:[…]}` |
| POST | `/api/admin/update/check` | sucht neue Version |
| POST | `/api/admin/update/install` | installiert neueste Version (Backup, Austausch, Neustart) |
| PATCH | `/api/admin/update` | `{auto, auto_hour}` |
| GET | `/api/models` | öffentlich: installierte Erkennungsmodelle → `{pakete:[Manifest + groesse]}` (Manifest ohne Quell-URLs der Dateien) |
| GET | `/api/models/{id}/{datei}` | Modelldatei; Range, ETag/Last-Modified, `Cache-Control: public, max-age=3600` |
| GET | `/api/admin/models` | → `{pakete:[…], katalog:[…], auftraege:[{id,quelle,status:"laeuft"\|"fertig"\|"fehler",text,geladen,gesamt}]}` |
| POST | `/api/admin/models/upload` | Rohdaten eines Archivs (tar, tar.gz, zip, bis 4 GiB) mit `manifest.json`; prüft Größe und sha256 jeder Datei und die Lizenz (MIT, Apache-2.0, AFL-3.0) |
| POST | `/api/admin/models/fetch` | `{url, sha256?, minisig_url?, pubkey?}`: `…/manifest.json` (Dateien daneben bzw. mit eigener `url`) oder ein Archiv → `{auftrag}` |
| POST | `/api/admin/models/catalog/{id}` | Eintrag des eingebauten Katalogs laden → `{auftrag}` |
| DELETE | `/api/admin/models/{id}` | Paket löschen |
| GET | `/api/admin/notices` | → `[Notice]` (alle, in Anzeige-Reihenfolge; neue kommen ans Ende) |
| POST | `/api/admin/notices` | `{title, body, kind:"info"\|"warning", active:true, starts_at?:…\|null, ends_at?:…\|null}` → `Notice` |
| PUT | `/api/admin/notices/order` | `{ids:[…]}` alle IDs in neuer Reihenfolge (erste wird zuerst gezeigt) → `[Notice]`; 409, wenn die Liste nicht mehr passt |
| PATCH | `/api/admin/notices/{id}` | Felder wie POST, alle optional (`null` bei `starts_at`/`ends_at` = ohne Grenze) |
| DELETE | `/api/admin/notices/{id}` | löscht die Mitteilung |
| GET | `/api/admin/maintenance` | → `{active, enabled, message, until, since, default_message}` |
| PUT | `/api/admin/maintenance` | `{active, message?, until?:…\|null}` (Ein-/Ausschalten; `until` = endet automatisch) |
| GET | `/api/admin/features` | → `{off:[id], catalog:[{id, name, kind:"tool"\|"feature", desc}]}` |
| PUT | `/api/admin/features` | `{off:[id]}` → wie GET; unbekannte Kennungen fallen weg, 400 wenn kein Werkzeug frei bliebe |

```json
License = {"code":"OWND-XXXX-XXXX-XXXX","created":…,"days":365|null,"expires_at":…|null,"quota_mb":500,
           "note":"…","revoked":false,"redeemed_by":{"id","email"}|null,"redeemed_at":…|null}
```

```json
Notice = {"id":"…","title":"…","body":"…","kind":"info"|"warning","active":true,"starts_at":…|null,
          "ends_at":…|null,"created":…,"updated":…,"visible":true}
```

Laufzeit `days` beginnt beim Einlösen. Erster Admin: Umgebungsvariablen `OWNDRAW_ADMIN_EMAIL` +
`OWNDRAW_ADMIN_PASSWORD` beim ersten Start (oder `owndraw-server admin create`).

## Mitteilungen (ab 4.8.0)

`GET /api/notices` (ohne Anmeldung, auch im Wartungsmodus) → `[{id,title,body,kind,updated}]`: alle aktiven
Mitteilungen im Zeitraum `starts_at ≤ jetzt < ends_at`, in der vom Admin festgelegten Reihenfolge. Die Web-App (`index.html`) zeigt sie beim Start
nacheinander als Dialog, noch bevor der Editor bereit ist. Es wird nichts gemerkt: bei jedem Laden
der Seite erscheinen alle aktiven Mitteilungen erneut, Wegklicken gilt nur bis zum nächsten Neuladen. Ohne Server (statische Web-App) schlägt der Abruf fehl und es erscheint nichts. Text ist reiner Text
(Zeilenumbrüche bleiben), kein HTML.

## Fehlerberichte (ab 4.10.0)

`POST /api/bugreports` (ohne Anmeldung möglich, `X-OwnDraw: 1`, `multipart/form-data`): Felder `text` (Pflicht,
höchstens 5000 Zeichen), optional `version`, `user_agent`, `page`, `screen` und bis zu 5 Dateien `image` (je höchstens
5 MB; nur PNG, JPEG, WebP, erkannt am Inhalt). → `{id}`. Fehler: `invalid` (leerer Text, falscher Bildtyp, zu viele
Bilder), `too_large`, `rate_limited` (5 Meldungen je Adresse und 10 Minuten), `quota` (insgesamt mehr als 1000 Meldungen
oder 1 GB Screenshots), im Wartungsmodus `maintenance`. Absender: angemeldetes Konto („Name <E-Mail>“), Gast per
Einladungslink (Gast-ID) oder „Ohne Konto“. Die IP-Adresse wird nicht gespeichert.

| Methode | Pfad | |
|---|---|---|
| GET | `/api/admin/bugreports` | → `[BugReport]` (neueste zuerst) |
| PATCH | `/api/admin/bugreports/{id}` | `{status:"open"\|"done"}` → `BugReport` |
| DELETE | `/api/admin/bugreports/{id}` | löscht Meldung und Screenshots |
| GET | `/api/admin/bugreports/{id}/images/{n}` | Screenshot (`Content-Type` aus der Inhaltsprüfung, `nosniff`, CSP `sandbox`) |

```json
BugReport = {"id":"…","created":…,"user_id":"…"|null,"sender":"…","guest":true,"text":"…","version":"4.10.0",
             "user_agent":"…","page":"/","screen":"1280×800 @2","images":[{"n":0,"mime":"image/png","size":12345}],
             "status":"open"|"done"}
```

Ablage: Tabelle `bug_reports`, Bilder unter `data/bugreports/<id>/<n>.<png|jpg|webp>`. Text ist reiner Text; das
Admin-Panel setzt ihn nur per `textContent` ein.

## Wartungsmodus (ab 4.8.0)

`GET /api/maintenance` (ohne Anmeldung) → `{active, message, until, since}`. Solange er aktiv ist (eingeschaltet und
`until` nicht erreicht):

- `/`, `/index.html` liefern Nicht-Admins eine Wartungsseite (503, `Retry-After`), die sich alle 30 s prüft und neu lädt.
  Andere Dateien (`.js`, `.wasm`, Icons) bleiben erreichbar.
- Alle anderen API-Anfragen von Nicht-Admins (auch Gäste, Lesen, Speichern, Hochladen, Registrieren, Einladungen,
  `/api/collab`) → `503 {"error":"maintenance","message":"…","until":…|null}`.
- Immer erreichbar: `/api/health` (zusätzlich `"maintenance":bool`), `/api/notices`, `/api/maintenance`,
  `/api/auth/login`, `/api/auth/logout`, `GET /api/me`, `/api/admin/*` (nur Admins, wie immer).
- Beim Einschalten werden offene Live-Verbindungen von Nicht-Admins mit `{"t":"error","code":"maintenance",…}` und
  Close-Code 4503 getrennt; Admins bleiben verbunden.
- Admins nutzen Web-App und API normal; die Web-App zeigt ihnen oben den Hinweis „Wartungsmodus aktiv“.
- Gespeichert in `settings` (Schlüssel `maintenance`) und damit auch nach einem Neustart aktiv.

## Freigaben: Werkzeuge und Funktionen ausschalten (ab 4.36.0)

Der Admin schaltet im Admin-Panel (Tab „Funktionen“) Werkzeuge und Funktionen für alle Nutzer und Gäste aus, z. B.
solche, die noch nicht richtig funktionieren. Katalog: `owndraw_core::features::ALL` (Werkzeuge mit den Kennungen der
Werkzeug-Registry, dazu `share`, `export`, `formulas`, `layers`, `bugreport`).

- `GET /api/features` (ohne Anmeldung) → `{off:[id]}`; für angemeldete Admins immer `[]`. Die App lädt die Liste beim
  Start und nach An-/Abmelden und blendet Gesperrtes aus (Leiste, „Weitere Werkzeuge“, Menü, Einstellungen, Tastenkürzel).
- Serverseitig geprüft (Nicht-Admins → `403 feature_off`): `share` bei `POST /api/boards/{id}/members`,
  `POST /api/boards/{id}/invites`, `POST /api/invites/{token}/join`; `formulas` bei `POST /api/formulas` und
  `POST /api/formulas/code/{code}`; `bugreport` bei `POST /api/bugreports`.
- Gespeichert in `settings` (Schlüssel `features_off`, JSON-Liste).

## Server-Update

Releases auf GitHub `crafttixlp/ownDraw`, Asset `owndraw-server-<v>-x86_64-linux.tar.gz` (+ `.minisig`, gleicher
minisign-Schlüssel wie die Desktop-App, `crates/owndraw/src/update/minisign.pub`). Inhalt: Binary `owndraw-server` +
Ordner `web/`. Ablauf: herunterladen → Signatur prüfen → DB-Backup → nach `data/versions/<v>/` entpacken →
`data/current` umstellen → Prozess beendet sich, Docker (`restart: unless-stopped`) startet neu. Ein kleiner
Start-Wrapper nimmt `data/current`; startet die neue Version nicht (Health-Check fehlschlägt), zurück auf die alte.
Auto-Update standardmäßig **aus**.

## Formelsammlungen (ab 4.33.0)

Daten = JSON einer Sammlung im Dateiformat `owndraw-formeln` (`owndraw_core::calc::library::Collection`), vom Server
nicht ausgewertet (≤ 1 MiB). Login nötig; Gäste dürfen nur lesen und abonnieren. Max. 50 eigene Sammlungen.

| Methode | Pfad | Antwort |
|---|---|---|
| GET | `/api/formulas` | `{"sets":[{id,name,owner_name,mine,global,share_code,updated,data}]}`: eigene, abonnierte, für alle bereitgestellte |
| POST | `/api/formulas` `{name,data}` | `{id,updated}` (Gast 403, ab 51 Sammlungen 400 `too_many`) |
| PUT | `/api/formulas/{id}` `{name,data}` | `{updated}` (nur Besitzer) |
| DELETE | `/api/formulas/{id}` | 204: Besitzer löscht, sonst Abo beenden |
| POST/DELETE | `/api/formulas/{id}/share` | `{code}` (8 Zeichen, bleibt gleich) bzw. Teilen beenden |
| GET | `/api/formulas/code/{code}` | Vorschau `{id,name,owner_name,data}` |
| POST | `/api/formulas/code/{code}` | abonnieren → `{id}` |
| POST | `/api/formulas/{id}/global` `{on}` | nur Admin (2FA): für alle Nutzer bereitstellen |
