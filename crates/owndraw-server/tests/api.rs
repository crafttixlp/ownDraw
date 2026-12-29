//! Integrationstests: der axum-Router läuft im Speicher (`tower::ServiceExt::oneshot`), die DB ist `:memory:`.

use axum::body::{to_bytes, Body};
use axum::http::{header, Method, Request, StatusCode};
use axum::Router;
use owndraw_server::config::Config;
use owndraw_server::db::{now, Db};
use owndraw_server::state::AppState;
use owndraw_server::{auth, build_app, totp};
use serde_json::{json, Value};
use tower::ServiceExt;

struct App {
    router: Router,
    state: AppState,
    _dir: tempfile::TempDir,
}

struct Resp {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or_else(|_| panic!("kein JSON: {}", String::from_utf8_lossy(&self.bytes)))
    }
    fn code(&self) -> String {
        self.json()["error"].as_str().unwrap_or("").to_string()
    }
}

fn zip_bytes(extra: usize) -> Vec<u8> {
    let mut v = b"PK\x03\x04".to_vec();
    v.extend(std::iter::repeat_n(7u8, 100 + extra));
    v
}

impl App {
    fn new() -> Self {
        Self::with(|_| {})
    }

    fn with(tweak: impl FnOnce(&mut Config)) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path().join("web");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(web.join("index.html"), "<html>OwnDraw Web</html>").unwrap();
        let mut cfg = Config {
            data: dir.path().join("data"),
            web,
            bind: "127.0.0.1:0".into(),
            max_board_bytes: 1024 * 1024,
            rate_limit: 1000,
            rate_window_secs: 600,
            release_url: "http://127.0.0.1:1/none".into(),
            fetch_private: true,
        };
        tweak(&mut cfg);
        std::fs::create_dir_all(cfg.boards_dir()).unwrap();
        let state = AppState::new(Db::memory().unwrap(), cfg);
        App { router: build_app(state.clone()), state, _dir: dir }
    }

    async fn send(&self, method: Method, path: &str, cookie: Option<&str>, headers: &[(&str, &str)], body: Body, csrf: bool) -> Resp {
        let mut b = Request::builder().method(method).uri(path);
        if csrf {
            b = b.header("x-owndraw", "1");
        }
        if let Some(c) = cookie {
            b = b.header(header::COOKIE, c);
        }
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        let resp = self.router.clone().oneshot(b.body(body).unwrap()).await.unwrap();
        let (parts, body) = resp.into_parts();
        let bytes = to_bytes(body, 64 * 1024 * 1024).await.unwrap().to_vec();
        Resp { status: parts.status, headers: parts.headers, bytes }
    }

    async fn api(&self, method: Method, path: &str, cookie: Option<&str>, body: Option<Value>) -> Resp {
        let (hdrs, b): (Vec<(&str, &str)>, Body) = match body {
            Some(v) => (vec![("content-type", "application/json")], Body::from(v.to_string())),
            None => (vec![], Body::empty()),
        };
        self.send(method, path, cookie, &hdrs, b, true).await
    }

    async fn get(&self, path: &str, cookie: Option<&str>) -> Resp {
        self.api(Method::GET, path, cookie, None).await
    }
    async fn post(&self, path: &str, cookie: Option<&str>, body: Value) -> Resp {
        self.api(Method::POST, path, cookie, Some(body)).await
    }
    async fn patch(&self, path: &str, cookie: Option<&str>, body: Value) -> Resp {
        self.api(Method::PATCH, path, cookie, Some(body)).await
    }

    /// Registriert ein Konto und liefert das Sitzungs-Cookie.
    async fn register(&self, email: &str) -> String {
        let r = self.post("/api/auth/register", None, json!({"email": email, "password": "geheim1234", "name": "Test"})).await;
        assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
        cookie_of(&r)
    }

    async fn login(&self, email: &str, pw: &str) -> Resp {
        self.post("/api/auth/login", None, json!({"email": email, "password": pw})).await
    }

    /// Admin mit eingerichteter Zwei-Faktor-Anmeldung; liefert das bestätigte Sitzungs-Cookie.
    async fn admin(&self) -> String {
        self.admin_full().await.0
    }

    /// Wie [`App::admin`], liefert zusätzlich Geheimnis (Base32) und Wiederherstellungscodes.
    async fn admin_full(&self) -> (String, String, Vec<String>) {
        auth::create_admin(&self.state.db, "admin@example.org", "adminpasswort").await.unwrap();
        let r = self.login("admin@example.org", "adminpasswort").await;
        assert_eq!(r.status, StatusCode::OK);
        let c = cookie_of(&r);
        let r = self.post("/api/auth/2fa/setup", Some(&c), json!({})).await;
        assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
        let secret = r.json()["secret"].as_str().unwrap().to_string();
        let r = self.post("/api/auth/2fa/enable", Some(&c), json!({"code": totp::code_now(&secret)})).await;
        assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
        let codes = r.json()["recovery_codes"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        (c, secret, codes)
    }

    /// Erzeugt eine Lizenz (als Admin) und löst sie für das Konto ein.
    async fn give_license(&self, admin: &str, user: &str, days: Value, quota_mb: i64) -> String {
        let r =
            self.post("/api/admin/licenses", Some(admin), json!({"count": 1, "days": days, "quota_mb": quota_mb, "note": "Test"})).await;
        assert_eq!(r.status, StatusCode::OK);
        let code = r.json()[0]["code"].as_str().unwrap().to_string();
        let r = self.post("/api/license/redeem", Some(user), json!({"code": code})).await;
        assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
        code
    }

    async fn upload(&self, cookie: &str, name: &str, bytes: Vec<u8>) -> Resp {
        self.send(
            Method::POST,
            "/api/boards",
            Some(cookie),
            &[("content-type", "application/octet-stream"), ("x-board-name", name)],
            Body::from(bytes),
            true,
        )
        .await
    }

    async fn put_board(&self, cookie: &str, id: &str, version: &str, bytes: Vec<u8>) -> Resp {
        self.send(
            Method::PUT,
            &format!("/api/boards/{id}"),
            Some(cookie),
            &[("if-match", version), ("content-type", "application/octet-stream")],
            Body::from(bytes),
            true,
        )
        .await
    }
}

fn cookie_of(r: &Resp) -> String {
    let sc = r.headers.get(header::SET_COOKIE).expect("Set-Cookie fehlt").to_str().unwrap();
    sc.split(';').next().unwrap().to_string()
}

#[tokio::test]
async fn registrieren_anmelden_me() {
    let app = App::new();
    let r = app.post("/api/auth/register", None, json!({"email": "Anna@Example.org", "password": "geheim1234", "name": "Anna"})).await;
    assert_eq!(r.status, StatusCode::OK);
    let sc = r.headers.get(header::SET_COOKIE).unwrap().to_str().unwrap().to_string();
    for part in ["owndraw_session=", "HttpOnly", "Secure", "SameSite=Lax", "Max-Age=2592000"] {
        assert!(sc.contains(part), "Cookie ohne {part}: {sc}");
    }
    let me = r.json();
    assert_eq!(me["email"], "anna@example.org");
    assert_eq!(me["name"], "Anna");
    assert_eq!(me["admin"], false);
    assert!(me["license"].is_null());
    let cookie = cookie_of(&r);

    // /api/me mit und ohne Cookie
    let r = app.get("/api/me", Some(&cookie)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["email"], "anna@example.org");
    let r = app.get("/api/me", None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.code(), "unauthorized");

    // Doppelt, zu kurzes Passwort, ungültige E-Mail
    let r = app.post("/api/auth/register", None, json!({"email": "anna@example.org", "password": "geheim1234", "name": "x"})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::CONFLICT, "conflict"));
    let r = app.post("/api/auth/register", None, json!({"email": "b@example.org", "password": "kurz", "name": "x"})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::BAD_REQUEST, "invalid"));
    let r = app.post("/api/auth/register", None, json!({"email": "keine-mail", "password": "geheim1234", "name": "x"})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    // Anmelden: richtig und falsch
    let r = app.login("anna@example.org", "falsch12345").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::UNAUTHORIZED, "unauthorized"));
    let r = app.login("niemand@example.org", "geheim1234").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = app.login("ANNA@example.org", "geheim1234").await;
    assert_eq!(r.status, StatusCode::OK);
    let c2 = cookie_of(&r);

    // Passwort ändern
    let r = app.post("/api/me/password", Some(&c2), json!({"old": "falsch", "new": "neuespasswort"})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = app.post("/api/me/password", Some(&c2), json!({"old": "geheim1234", "new": "neuespasswort"})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(app.login("anna@example.org", "geheim1234").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.login("anna@example.org", "neuespasswort").await.status, StatusCode::OK);
    // andere Sitzungen sind beendet, die aktuelle bleibt
    assert_eq!(app.get("/api/me", Some(&cookie)).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.get("/api/me", Some(&c2)).await.status, StatusCode::OK);

    // Abmelden
    let r = app.post("/api/auth/logout", Some(&c2), json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.headers.get(header::SET_COOKIE).unwrap().to_str().unwrap().contains("Max-Age=0"));
    assert_eq!(app.get("/api/me", Some(&c2)).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn csrf_header_ist_pflicht() {
    let app = App::new();
    let body = json!({"email": "a@example.org", "password": "geheim1234", "name": "A"}).to_string();
    let r =
        app.send(Method::POST, "/api/auth/register", None, &[("content-type", "application/json")], Body::from(body.clone()), false).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "forbidden"));
    // falscher Wert zählt nicht
    let r = app.send(Method::POST, "/api/auth/register", None, &[("x-owndraw", "0")], Body::from(body.clone()), false).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // mit Header klappt es; lesende Anfragen brauchen ihn nicht
    let r = app.send(Method::POST, "/api/auth/register", None, &[("content-type", "application/json")], Body::from(body), true).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.send(Method::GET, "/api/health", None, &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["ok"], true);
    assert!(r.json()["version"].is_string());
    // auch Board-Upload ohne Header wird abgelehnt
    let c = cookie_of(&app.login("a@example.org", "geheim1234").await);
    let r = app.send(Method::POST, "/api/boards", Some(&c), &[], Body::from(zip_bytes(0)), false).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn lizenz_einloesen_und_ablauf() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;

    let r = app.post("/api/admin/licenses", Some(&admin), json!({"count": 2, "days": 30, "quota_mb": 5, "note": "Test"})).await;
    assert_eq!(r.status, StatusCode::OK);
    let list = r.json();
    assert_eq!(list.as_array().unwrap().len(), 2);
    let code = list[0]["code"].as_str().unwrap().to_string();
    assert!(code.starts_with("OWND-") && code.len() == 19, "{code}");
    assert!(list[0]["redeemed_by"].is_null() && list[0]["expires_at"].is_null());
    assert_eq!(list[0]["days"], 30);

    // unbekannter Code
    let r = app.post("/api/license/redeem", Some(&user), json!({"code": "OWND-AAAA-AAAA-AAAA"})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::NOT_FOUND, "not_found"));

    // einlösen (Kleinschreibung und Leerzeichen sind egal): Laufzeit beginnt jetzt
    let t0 = now();
    let r = app.post("/api/license/redeem", Some(&user), json!({"code": format!(" {} ", code.to_lowercase())})).await;
    assert_eq!(r.status, StatusCode::OK);
    let lic = &r.json()["license"];
    assert_eq!(lic["active"], true);
    assert_eq!(lic["quota_mb"], 5);
    let exp = lic["expires_at"].as_i64().unwrap();
    assert!((t0 + 30 * 86400..=now() + 30 * 86400).contains(&exp), "expires_at {exp}");

    // zweites Konto kann denselben Code nicht einlösen
    let other = app.register("o@example.org").await;
    let r = app.post("/api/license/redeem", Some(&other), json!({"code": code})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::CONFLICT, "conflict"));

    // Lizenz abgelaufen (Admin setzt Ablauf in die Vergangenheit) → inaktiv, Upload verweigert
    let r = app.patch(&format!("/api/admin/licenses/{code}"), Some(&admin), json!({"expires_at": now() - 10})).await;
    assert_eq!(r.status, StatusCode::OK);
    let me = app.get("/api/me", Some(&user)).await.json();
    assert_eq!(me["license"]["active"], false);
    let r = app.upload(&user, "Test", zip_bytes(0)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "license_required"));

    // Ablauf entfernen (null = unbegrenzt) → wieder aktiv; Widerruf → inaktiv
    let r = app.patch(&format!("/api/admin/licenses/{code}"), Some(&admin), json!({"expires_at": null})).await;
    assert!(r.json()["expires_at"].is_null());
    assert_eq!(app.get("/api/me", Some(&user)).await.json()["license"]["active"], true);
    let r = app.patch(&format!("/api/admin/licenses/{code}"), Some(&admin), json!({"revoked": true, "note": "weg"})).await;
    assert_eq!((r.json()["revoked"].clone(), r.json()["note"].clone()), (json!(true), json!("weg")));
    assert_eq!(app.get("/api/me", Some(&user)).await.json()["license"]["active"], false);

    // Liste zeigt Einlöser; unbegrenzte Lizenz (days = null)
    let all = app.get("/api/admin/licenses", Some(&admin)).await.json();
    let mine = all.as_array().unwrap().iter().find(|l| l["code"] == code.as_str()).unwrap();
    assert_eq!(mine["redeemed_by"]["email"], "u@example.org");
    let r = app.post("/api/admin/licenses", Some(&admin), json!({"count": 1, "days": null, "quota_mb": 10, "note": ""})).await;
    assert!(r.json()[0]["days"].is_null());
    // ungültige Anzahl
    let r = app.post("/api/admin/licenses", Some(&admin), json!({"count": 0, "days": null, "quota_mb": 10, "note": ""})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn board_upload_nur_mit_lizenz() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;

    let r = app.upload(&user, "Mein%20Board%20%C3%A4", zip_bytes(0)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "license_required"));
    let r = app.upload("owndraw_session=ungueltig", "x", zip_bytes(0)).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    app.give_license(&admin, &user, json!(null), 10).await;
    let content = zip_bytes(500);
    let r = app.upload(&user, "Mein%20Board%20%C3%A4", content.clone()).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let info = r.json();
    assert_eq!(info["name"], "Mein Board ä");
    assert_eq!(info["role"], "owner");
    assert_eq!(info["version"], 1);
    assert_eq!(info["size"], content.len());
    assert_eq!(info["owner"]["name"], "Test");
    let id = info["id"].as_str().unwrap().to_string();

    // Lesen: Bytes + Version
    let r = app.get(&format!("/api/boards/{id}"), Some(&user)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.bytes, content);
    assert_eq!(r.headers.get("x-board-version").unwrap(), "1");
    assert!(app.state.cfg.boards_dir().join(format!("{id}.owndraw")).is_file());

    // Liste, Verbrauch in Me, Umbenennen
    let list = app.get("/api/boards", Some(&user)).await.json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert!(app.get("/api/me", Some(&user)).await.json()["license"]["used_mb"].as_f64().is_some());
    let r = app.patch(&format!("/api/boards/{id}"), Some(&user), json!({"name": "Neu"})).await;
    assert_eq!(r.json()["name"], "Neu");

    // keine ZIP-Datei, zu groß (Limit im Test 1 MB), Quote
    let r = app.upload(&user, "x", b"kein zip".to_vec()).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::BAD_REQUEST, "invalid"));
    let r = app.upload(&user, "x", zip_bytes(1024 * 1024 + 10)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::PAYLOAD_TOO_LARGE, "too_large"));

    // Löschen entfernt Datei und Eintrag
    let r = app.api(Method::DELETE, &format!("/api/boards/{id}"), Some(&user), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!app.state.cfg.boards_dir().join(format!("{id}.owndraw")).exists());
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&user)).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn speicherquote() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    app.give_license(&admin, &user, json!(null), 1).await; // 1 MB
    let r = app.upload(&user, "a", zip_bytes(700 * 1024)).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.upload(&user, "b", zip_bytes(700 * 1024)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::INSUFFICIENT_STORAGE, "quota"));
}

#[tokio::test]
async fn versionskonflikt_409() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    app.give_license(&admin, &user, json!(null), 10).await;
    let id = app.upload(&user, "b", zip_bytes(10)).await.json()["id"].as_str().unwrap().to_string();

    let r = app.put_board(&user, &id, "1", zip_bytes(20)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["version"], 2);
    assert_eq!(r.json()["size"], 124);

    // veraltete Version
    let r = app.put_board(&user, &id, "1", zip_bytes(30)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::CONFLICT, "conflict"));
    assert_eq!(r.json()["version"], 2);
    // Inhalt blieb unverändert
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&user)).await.bytes.len(), 124);
    // If-Match in Anführungszeichen ist erlaubt, fehlender Header nicht
    assert_eq!(app.put_board(&user, &id, "\"2\"", zip_bytes(5)).await.json()["version"], 3);
    let r = app.send(Method::PUT, &format!("/api/boards/{id}"), Some(&user), &[], Body::from(zip_bytes(1)), true).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn mitglieder_und_rollen() {
    let app = App::new();
    let admin = app.admin().await;
    let owner = app.register("owner@example.org").await;
    let editor = app.register("edit@example.org").await;
    let viewer = app.register("view@example.org").await;
    let stranger = app.register("fremd@example.org").await;
    let code = app.give_license(&admin, &owner, json!(null), 10).await;
    let id = app.upload(&owner, "geteilt", zip_bytes(10)).await.json()["id"].as_str().unwrap().to_string();
    let members = format!("/api/boards/{id}/members");

    // Teilen: nur Besitzer; Fremde sehen das Board nicht
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&stranger)).await.status, StatusCode::NOT_FOUND);
    let r = app.post(&members, Some(&editor), json!({"email": "view@example.org", "role": "view"})).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = app.post(&members, Some(&owner), json!({"email": "gibtsnicht@example.org", "role": "edit"})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::NOT_FOUND, "not_found"));
    let r = app.post(&members, Some(&owner), json!({"email": "edit@example.org", "role": "admin"})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = app.post(&members, Some(&owner), json!({"email": "edit@example.org", "role": "edit"})).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.post(&members, Some(&owner), json!({"email": "view@example.org", "role": "view"})).await;
    let list = r.json();
    assert_eq!(list.as_array().unwrap().len(), 3);
    assert_eq!(list[0]["role"], "owner");
    assert!(list.as_array().unwrap().iter().any(|m| m["email"] == "edit@example.org" && m["role"] == "edit"));

    // Eingeladene sehen das Board (auch ohne eigene Lizenz) mit ihrer Rolle
    let l = app.get("/api/boards", Some(&editor)).await.json();
    assert_eq!(l[0]["role"], "edit");
    assert_eq!(l[0]["owner"]["name"], "Test");
    assert_eq!(app.get("/api/boards", Some(&viewer)).await.json()[0]["role"], "view");
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&viewer)).await.status, StatusCode::OK);
    assert_eq!(app.get(&members, Some(&viewer)).await.status, StatusCode::OK);

    // Bearbeiter darf speichern, Betrachter nicht; Löschen/Teilen/Umbenennen nur Besitzer
    let r = app.put_board(&editor, &id, "1", zip_bytes(40)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["role"], "edit");
    let r = app.put_board(&viewer, &id, "2", zip_bytes(40)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "forbidden"));
    assert_eq!(app.api(Method::DELETE, &format!("/api/boards/{id}"), Some(&editor), None).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.patch(&format!("/api/boards/{id}"), Some(&editor), json!({"name": "x"})).await.status, StatusCode::FORBIDDEN);
    let r = app.post(&members, Some(&editor), json!({"email": "fremd@example.org", "role": "view"})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // Eingeladene ohne Lizenz dürfen selbst keine Boards anlegen
    let r = app.upload(&editor, "x", zip_bytes(1)).await;
    assert_eq!(r.code(), "license_required");

    // Läuft die Lizenz des Besitzers ab, ist das Board für alle nur noch lesbar
    let r = app.patch(&format!("/api/admin/licenses/{code}"), Some(&admin), json!({"expires_at": now() - 1})).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.put_board(&editor, &id, "2", zip_bytes(40)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "license_required"));
    let r = app.post(&members, Some(&owner), json!({"email": "fremd@example.org", "role": "view"})).await;
    assert_eq!(r.code(), "license_required");
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&owner)).await.status, StatusCode::OK);

    // Mitglied entfernen (Besitzer) bzw. selbst gehen
    let uid_view = app.get("/api/me", Some(&viewer)).await.json()["id"].as_str().unwrap().to_string();
    let uid_edit = app.get("/api/me", Some(&editor)).await.json()["id"].as_str().unwrap().to_string();
    let r = app.api(Method::DELETE, &format!("{members}/{uid_view}"), Some(&editor), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = app.api(Method::DELETE, &format!("{members}/{uid_view}"), Some(&owner), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json().as_array().unwrap().len(), 2);
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&viewer)).await.status, StatusCode::NOT_FOUND);
    let r = app.api(Method::DELETE, &format!("{members}/{uid_edit}"), Some(&editor), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(app.get(&format!("/api/boards/{id}"), Some(&editor)).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn admin_rechte() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;

    for (m, p) in [
        (Method::GET, "/api/admin/users"),
        (Method::GET, "/api/admin/licenses"),
        (Method::GET, "/api/admin/update"),
        (Method::POST, "/api/admin/update/check"),
        (Method::POST, "/api/admin/update/install"),
    ] {
        let r = app.api(m.clone(), p, Some(&user), None).await;
        assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "forbidden"), "{m} {p}");
        let r = app.api(m.clone(), p, None, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{m} {p}");
    }
    let r = app.post("/api/admin/licenses", Some(&user), json!({"count": 1, "days": null, "quota_mb": 1, "note": ""})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = app.patch("/api/admin/update", Some(&user), json!({"auto": true})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Admin sieht Nutzer mit Lizenz und Verbrauch
    app.give_license(&admin, &user, json!(7), 3).await;
    let users = app.get("/api/admin/users", Some(&admin)).await.json();
    let u = users.as_array().unwrap().iter().find(|u| u["email"] == "u@example.org").unwrap().clone();
    assert_eq!(u["license"]["quota_mb"], 3);
    assert_eq!(u["boards"], 0);
    assert_eq!(u["disabled"], false);
    let uid = u["id"].as_str().unwrap().to_string();

    // Admin-Recht vergeben und entziehen
    let r = app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"admin": true})).await;
    assert_eq!(r.json()["admin"], true);
    // Neuer Admin: ohne eingerichtete 2FA keine Admin-Routen
    assert_eq!(app.get("/api/admin/users", Some(&user)).await.code(), "mfa_required");
    app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"admin": false})).await;
    assert_eq!(app.get("/api/admin/users", Some(&user)).await.status, StatusCode::FORBIDDEN);

    // Sperren: beim nächsten Aufruf Meldung, danach abgemeldet; Anmeldung gesperrt
    let r = app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"disabled": true})).await;
    assert_eq!(r.json()["disabled"], true);
    assert_eq!(app.get("/api/me", Some(&user)).await.code(), "account_disabled");
    assert_eq!(app.get("/api/me", Some(&user)).await.status, StatusCode::UNAUTHORIZED);
    let r = app.login("u@example.org", "geheim1234").await;
    assert_eq!((r.status, r.code()), (StatusCode::FORBIDDEN, "account_disabled".to_string()));
    app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"disabled": false})).await;
    assert_eq!(app.login("u@example.org", "geheim1234").await.status, StatusCode::OK);

    // Sich selbst sperren/löschen geht nicht
    let me = app.get("/api/me", Some(&admin)).await.json()["id"].as_str().unwrap().to_string();
    assert_eq!(app.patch(&format!("/api/admin/users/{me}"), Some(&admin), json!({"disabled": true})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.api(Method::DELETE, &format!("/api/admin/users/{me}"), Some(&admin), None).await.status, StatusCode::BAD_REQUEST);

    // Löschen entfernt Nutzer samt Boards; Lizenz wird widerrufen
    let c = cookie_of(&app.login("u@example.org", "geheim1234").await);
    let bid = app.upload(&c, "b", zip_bytes(5)).await.json()["id"].as_str().unwrap().to_string();
    let file = app.state.cfg.boards_dir().join(format!("{bid}.owndraw"));
    assert!(file.is_file());
    let r = app.api(Method::DELETE, &format!("/api/admin/users/{uid}"), Some(&admin), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(!file.exists());
    assert_eq!(app.get("/api/me", Some(&c)).await.status, StatusCode::UNAUTHORIZED);
    let lic = app.get("/api/admin/licenses", Some(&admin)).await.json();
    assert_eq!(lic[0]["revoked"], true);
    assert!(lic[0]["redeemed_by"].is_null());

    // Update-Einstellungen: Auto-Update standardmäßig aus
    let st = app.get("/api/admin/update", Some(&admin)).await.json();
    assert_eq!((st["auto"].clone(), st["auto_hour"].clone(), st["available"].clone()), (json!(false), json!(3), json!(false)));
    assert!(st["current"].is_string());
    let st = app.patch("/api/admin/update", Some(&admin), json!({"auto": true, "auto_hour": 5})).await.json();
    assert_eq!((st["auto"].clone(), st["auto_hour"].clone()), (json!(true), json!(5)));
    assert_eq!(app.patch("/api/admin/update", Some(&admin), json!({"auto_hour": 24})).await.status, StatusCode::BAD_REQUEST);
    // Prüfen ohne Netz: Fehler, kein Absturz
    let r = app.post("/api/admin/update/check", Some(&admin), json!({})).await;
    assert_eq!(r.status, StatusCode::BAD_GATEWAY);
    let st = app.get("/api/admin/update", Some(&admin)).await.json();
    assert!(!st["log"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn rate_limit_fuer_login() {
    let app = App::with(|c| c.rate_limit = 3);
    for _ in 0..3 {
        let r = app.login("x@example.org", "irgendwas1").await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    let r = app.login("x@example.org", "irgendwas1").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    // andere Client-Adresse (X-Forwarded-For) ist nicht betroffen
    let r = app
        .send(
            Method::POST,
            "/api/auth/login",
            None,
            &[("x-forwarded-for", "203.0.113.9"), ("content-type", "application/json")],
            Body::from(json!({"email": "x@example.org", "password": "irgendwas1"}).to_string()),
            true,
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_sperre_je_konto_ueber_adressen_hinweg() {
    let app = App::with(|c| c.rate_limit = 1000);
    let try_from = |ip: String, pw: &'static str| {
        let app = &app;
        async move {
            app.send(
                Method::POST,
                "/api/auth/login",
                None,
                &[("x-forwarded-for", ip.as_str()), ("content-type", "application/json")],
                Body::from(json!({"email": "opfer@example.org", "password": pw}).to_string()),
                true,
            )
            .await
        }
    };
    // 50 Fehlversuche von verschiedenen Adressen (Konto gibt es nicht: gleiches Verhalten, keine Enumeration)
    for i in 0..50 {
        assert_eq!(try_from(format!("203.0.113.{i}"), "falsch123").await.status, StatusCode::UNAUTHORIZED);
    }
    let r = try_from("198.51.100.1".into(), "falsch123").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::TOO_MANY_REQUESTS, "rate_limited"));
    // anderes Konto ist nicht betroffen
    let r = app.login("anders@example.org", "irgendwas1").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn csp_und_robots() {
    let app = App::new();
    std::fs::write(app.state.cfg.web.join("index.html"), "<!doctype html><script>let a=1;</script>").unwrap();
    let r = app.get("/", None).await;
    let csp = r.headers["content-security-policy"].to_str().unwrap().to_string();
    assert!(csp.contains("'sha256-") && !csp.contains("script-src 'unsafe-inline'"), "{csp}");
    let r = app.get("/admin", None).await;
    let csp = r.headers["content-security-policy"].to_str().unwrap().to_string();
    assert!(csp.contains("script-src 'sha256-"), "{csp}");
    assert_eq!(r.headers["x-frame-options"], "DENY");
    assert_eq!(app.get("/robots.txt", None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn sicherheits_header() {
    let app = App::new();
    let r = app.send(Method::GET, "/admin", None, &[], Body::empty(), false).await;
    assert_eq!(r.headers.get("x-frame-options").unwrap(), "DENY");
    assert_eq!(r.headers.get("x-content-type-options").unwrap(), "nosniff");
}

#[tokio::test]
async fn statisches_admin_und_platzhalter() {
    let app = App::new();
    let r = app.send(Method::GET, "/", None, &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(String::from_utf8_lossy(&r.bytes).contains("OwnDraw Web"));
    let r = app.send(Method::GET, "/admin", None, &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.headers.get(header::CONTENT_TYPE).unwrap().to_str().unwrap().starts_with("text/html"));
    assert!(String::from_utf8_lossy(&r.bytes).contains("OwnDraw"));
    // unbekannter API-Pfad: JSON-404; Kollaboration ohne Anmeldung: 401
    let r = app.get("/api/gibtsnicht", None).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::NOT_FOUND, "not_found"));
    let r = app.get("/api/collab/abc", None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // ungültiges JSON
    let r = app.send(Method::POST, "/api/auth/login", None, &[], Body::from("{kaputt"), true).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::BAD_REQUEST, "invalid"));
}

/// Kleiner GitHub-Ersatz: `/repos/o/r` gibt es, `/repos/o/r/releases/latest` je nach `release`.
async fn fake_github(release: Option<Value>) -> String {
    use axum::routing::get;
    let rel = release.clone();
    let r = Router::new().route("/repos/o/r", get(|| async { axum::Json(json!({"full_name": "o/r"})) })).route(
        "/repos/o/r/releases/latest",
        get(move || {
            let rel = rel.clone();
            async move {
                match rel {
                    Some(v) => (StatusCode::OK, axum::Json(v)),
                    None => (StatusCode::NOT_FOUND, axum::Json(json!({"message": "Not Found"}))),
                }
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test]
async fn update_pruefung_ohne_release_und_ohne_repo() {
    // Repository vorhanden, aber noch kein Release: kein Fehler, verständlicher Zustand
    let base = fake_github(None).await;
    let url = format!("{base}/repos/o/r/releases/latest");
    let app = App::with(|c| c.release_url = url);
    let admin = app.admin().await;
    let r = app.post("/api/admin/update/check", Some(&admin), json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
    let st = r.json();
    assert_eq!((st["no_release"].clone(), st["available"].clone(), st["latest"].clone()), (json!(true), json!(false), Value::Null));
    assert!(st["log"].to_string().contains("noch kein Release"));
    assert_eq!(app.post("/api/admin/update/install", Some(&admin), json!({})).await.status, StatusCode::CONFLICT);

    // Repository falsch: klare Fehlermeldung
    let url = format!("{base}/repos/o/falsch/releases/latest");
    let app = App::with(|c| c.release_url = url);
    let admin = app.admin().await;
    let r = app.post("/api/admin/update/check", Some(&admin), json!({})).await;
    assert_eq!(r.status, StatusCode::BAD_GATEWAY);
    assert!(r.json()["message"].to_string().contains("nicht gefunden"), "{}", r.json());

    // Release mit Server-Paket: verfügbar, Hinweis verschwindet
    let rel = json!({"tag_name": "v99.0.0", "draft": false, "prerelease": false, "assets": [
        {"name": "owndraw-server-99.0.0-x86_64-linux.tar.gz", "browser_download_url": "http://x/t"},
        {"name": "owndraw-server-99.0.0-x86_64-linux.tar.gz.minisig", "browser_download_url": "http://x/s"}]});
    let base = fake_github(Some(rel)).await;
    let url = format!("{base}/repos/o/r/releases/latest");
    let app = App::with(|c| c.release_url = url);
    let admin = app.admin().await;
    let st = app.post("/api/admin/update/check", Some(&admin), json!({})).await.json();
    assert_eq!((st["no_release"].clone(), st["available"].clone(), st["latest"].clone()), (json!(false), json!(true), json!("99.0.0")));
}

#[tokio::test]
async fn einladungslink_gast_mit_eigener_id() {
    let app = App::new();
    let admin = app.admin().await;
    let owner = app.register("owner@example.org").await;
    let other = app.register("andere@example.org").await;
    let code = app.give_license(&admin, &owner, json!(null), 10).await;
    let id = app.upload(&owner, "Gemeinsam", zip_bytes(10)).await.json()["id"].as_str().unwrap().to_string();
    let invites = format!("/api/boards/{id}/invites");

    // Links verwalten nur Besitzer; Rolle/Laufzeit werden geprüft
    assert_eq!(app.post(&invites, Some(&other), json!({"role": "edit"})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.post(&invites, Some(&owner), json!({"role": "owner"})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.post(&invites, Some(&owner), json!({"role": "edit", "days": 0})).await.status, StatusCode::BAD_REQUEST);
    let r = app.post(&invites, Some(&owner), json!({"role": "edit"})).await;
    assert_eq!(r.status, StatusCode::OK);
    let edit = r.json();
    let token = edit["token"].as_str().unwrap().to_string();
    assert_eq!(token.len(), 48);
    assert!(edit["expires_at"].as_i64().unwrap() > now() + 6 * 86400);
    // Laufzeit frei: Stunden oder Tage, Maximum 365 Tage
    assert_eq!(app.post(&invites, Some(&owner), json!({"role": "view", "hours": 0})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.post(&invites, Some(&owner), json!({"role": "view", "hours": 365 * 24 + 1})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.post(&invites, Some(&owner), json!({"role": "view", "days": 366})).await.status, StatusCode::BAD_REQUEST);
    let h3 = app.post(&invites, Some(&owner), json!({"role": "view", "hours": 3})).await.json();
    let left = h3["expires_at"].as_i64().unwrap() - h3["created"].as_i64().unwrap();
    assert_eq!(left, 3 * 3600);
    let d30 = app.post(&invites, Some(&owner), json!({"role": "view", "days": 30})).await.json();
    assert_eq!(d30["expires_at"].as_i64().unwrap() - d30["created"].as_i64().unwrap(), 30 * 86400);
    for x in [&h3, &d30] {
        app.api(Method::DELETE, &format!("{invites}/{}", x["id"].as_str().unwrap()), Some(&owner), None).await;
    }
    let view = app.post(&invites, Some(&owner), json!({"role": "view", "days": null})).await.json();
    assert!(view["expires_at"].is_null());
    let list = app.get(&invites, Some(&owner)).await.json();
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert!(list[0].get("token").is_none(), "Token nur beim Anlegen");

    // Linkinfo ohne Anmeldung; falsche Tokens → 404
    let r = app.get(&format!("/api/invites/{token}"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["board"]["name"], "Gemeinsam");
    assert_eq!(r.json()["role"], "edit");
    assert_eq!(app.get(&format!("/api/invites/{}", "0".repeat(48)), None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/api/invites/kurz", None).await.status, StatusCode::NOT_FOUND);

    // Gast tritt bei: Name nötig, bekommt eigene ID + Cookie
    let join = format!("/api/invites/{token}/join");
    assert_eq!(app.post(&join, None, json!({"name": "  "})).await.status, StatusCode::BAD_REQUEST);
    let r = app.post(&join, None, json!({"name": "Mila"})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let guest = cookie_of(&r);
    let me = r.json()["me"].clone();
    let gid = me["name"].as_str().unwrap().to_string();
    assert!(gid.starts_with("Mila#") && gid.len() == 9, "{gid}");
    assert_eq!((me["guest"].as_bool(), me["email"].as_str()), (Some(true), Some("")));
    assert_eq!(r.json()["board"]["role"], "edit");
    let me2 = app.get("/api/me", Some(&guest)).await.json();
    assert_eq!(me2["name"], gid.as_str());

    // Zweiter Gast mit gleichem Namen bekommt eine andere ID; per Ansehen-Link nur view
    let r = app.post(&format!("/api/invites/{}/join", view["token"].as_str().unwrap()), None, json!({"name": "Mila"})).await;
    let guest2 = cookie_of(&r);
    assert_ne!(r.json()["me"]["name"], gid.as_str());
    assert_eq!(r.json()["board"]["role"], "view");

    // Gast sieht/bearbeitet das Board, darf aber nichts Eigenes
    let l = app.get("/api/boards", Some(&guest)).await.json();
    assert_eq!((l[0]["id"].as_str(), l[0]["role"].as_str()), (Some(id.as_str()), Some("edit")));
    assert_eq!(app.put_board(&guest, &id, "1", zip_bytes(20)).await.status, StatusCode::OK);
    assert_eq!(app.put_board(&guest2, &id, "2", zip_bytes(20)).await.code(), "forbidden");
    assert_eq!(app.upload(&guest, "eigenes", zip_bytes(1)).await.code(), "license_required");
    assert_eq!(app.post("/api/license/redeem", Some(&guest), json!({"code": code})).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.post(&invites, Some(&guest), json!({"role": "edit"})).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.post("/api/me/password", Some(&guest), json!({"old": "", "new": "geheim12345"})).await.status, StatusCode::FORBIDDEN);
    // per E-Mail sind Gäste nicht einladbar, in der Mitgliederliste ohne Adresse
    let members = app.get(&format!("/api/boards/{id}/members"), Some(&owner)).await.json();
    let g = members.as_array().unwrap().iter().find(|m| m["name"] == gid.as_str()).unwrap();
    assert_eq!((g["guest"].as_bool(), g["email"].as_str()), (Some(true), Some("")));
    let gmail = app.state.db.call(|c| Ok(c.query_row("SELECT email FROM users WHERE guest=1 LIMIT 1", [], |r| r.get::<_, String>(0))?)).await.unwrap();
    assert_eq!(app.post(&format!("/api/boards/{id}/members"), Some(&owner), json!({"email": gmail, "role": "edit"})).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.login(&gmail, "!").await.status, StatusCode::UNAUTHORIZED);

    // Konto per Link: wird Mitglied; edit bleibt bei späterem view-Link
    let r = app.post(&join, Some(&other), json!({})).await;
    assert_eq!(r.json()["board"]["role"], "edit");
    let r = app.post(&format!("/api/invites/{}/join", view["token"].as_str().unwrap()), Some(&other), json!({})).await;
    assert_eq!(r.json()["board"]["role"], "edit");
    assert!(r.headers.get(header::SET_COOKIE).is_none());
    assert_eq!(app.get(&invites, Some(&owner)).await.json().as_array().unwrap().iter().map(|i| i["uses"].as_i64().unwrap()).sum::<i64>(), 4);

    // Gast legt ein Konto an: Mitgliedschaft wandert mit, Gast ist weg
    let r = app.api(Method::POST, "/api/auth/register", Some(&guest2), Some(json!({"email": "mila@example.org", "password": "geheim1234", "name": "Mila"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    let mila = cookie_of(&r);
    assert_eq!(app.get("/api/boards", Some(&mila)).await.json()[0]["role"], "view");
    assert_eq!(app.get("/api/me", Some(&guest2)).await.status, StatusCode::UNAUTHORIZED);

    // Abmelden löscht den Gast samt Zugriff
    assert_eq!(app.post("/api/auth/logout", Some(&guest), json!({})).await.status, StatusCode::OK);
    let n: i64 = app.state.db.call(|c| Ok(c.query_row("SELECT COUNT(*) FROM users WHERE guest=1", [], |r| r.get(0))?)).await.unwrap();
    assert_eq!(n, 0);

    // Link löschen → ungültig; abgelaufene Lizenz → kein Beitritt
    let r = app.api(Method::DELETE, &format!("{invites}/{}", edit["id"].as_str().unwrap()), Some(&owner), None).await;
    assert_eq!(r.json().as_array().unwrap().len(), 1);
    assert_eq!(app.post(&join, None, json!({"name": "Ben"})).await.status, StatusCode::NOT_FOUND);
    app.patch(&format!("/api/admin/licenses/{code}"), Some(&admin), json!({"expires_at": now() - 1})).await;
    let r = app.post(&format!("/api/invites/{}/join", view["token"].as_str().unwrap()), None, json!({"name": "Ben"})).await;
    assert_eq!(r.code(), "license_required");
}

#[tokio::test]
async fn gast_beitritt_hat_rate_limit() {
    let app = App::with(|c| c.rate_limit = 3);
    let admin = app.admin().await;
    let owner = app.register("owner@example.org").await;
    app.give_license(&admin, &owner, json!(null), 10).await;
    let id = app.upload(&owner, "x", zip_bytes(1)).await.json()["id"].as_str().unwrap().to_string();
    let token = app.post(&format!("/api/boards/{id}/invites"), Some(&owner), json!({"role": "view"})).await.json()["token"].as_str().unwrap().to_string();
    let join = format!("/api/invites/{token}/join");
    // Registrierungen (owner oben) und neue Gäste teilen sich das Limit je IP
    assert_eq!(app.post(&join, None, json!({"name": "A"})).await.status, StatusCode::OK);
    assert_eq!(app.post(&join, None, json!({"name": "B"})).await.status, StatusCode::OK);
    assert_eq!(app.post(&join, None, json!({"name": "C"})).await.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn mitteilungen_anlegen_zeitraum_und_rechte() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;

    // Ohne Mitteilungen: leere Liste, auch ohne Anmeldung
    let r = app.get("/api/notices", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json(), json!([]));

    // Nur Admins dürfen anlegen
    let r = app.post("/api/admin/notices", Some(&user), json!({"title": "x"})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = app.post("/api/admin/notices", Some(&admin), json!({"title": " ", "body": ""})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::BAD_REQUEST, "invalid"));
    let r = app.post("/api/admin/notices", Some(&admin), json!({"title": "x", "kind": "bunt"})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = app.post("/api/admin/notices", Some(&admin), json!({"title": "x", "starts_at": 200, "ends_at": 100})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let t = now();
    let r = app.post("/api/admin/notices", Some(&admin), json!({"title": "Neu in 4.8", "body": "Mitteilungen\n<b>und</b> Wartung", "kind": "info"})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let n = r.json();
    let id = n["id"].as_str().unwrap().to_string();
    assert_eq!((n["active"].clone(), n["visible"].clone()), (json!(true), json!(true)));
    // Geplant (Zukunft), abgelaufen und inaktiv: nicht öffentlich
    app.post("/api/admin/notices", Some(&admin), json!({"title": "Später", "starts_at": t + 3600})).await;
    app.post("/api/admin/notices", Some(&admin), json!({"title": "Vorbei", "ends_at": t - 10})).await;
    app.post("/api/admin/notices", Some(&admin), json!({"title": "Aus", "active": false, "kind": "warning"})).await;

    let r = app.get("/api/notices", None).await;
    let list = r.json();
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["title"], "Neu in 4.8");
    assert_eq!(list[0]["body"], "Mitteilungen\n<b>und</b> Wartung");
    assert!(list[0].get("active").is_none(), "öffentlich nur das Nötige");
    assert_eq!(app.get("/api/admin/notices", Some(&admin)).await.json().as_array().unwrap().len(), 4);
    assert_eq!(app.get("/api/admin/notices", Some(&user)).await.status, StatusCode::FORBIDDEN);

    // Bearbeiten: Zeitraum entfernen, Typ ändern; deaktivieren blendet aus
    let r = app.patch(&format!("/api/admin/notices/{id}"), Some(&admin), json!({"kind": "warning", "ends_at": null, "title": "Geändert"})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["kind"], "warning");
    assert_eq!(app.get("/api/notices", None).await.json()[0]["title"], "Geändert");
    app.patch(&format!("/api/admin/notices/{id}"), Some(&admin), json!({"active": false})).await;
    assert_eq!(app.get("/api/notices", None).await.json(), json!([]));

    // Löschen
    let r = app.api(Method::DELETE, &format!("/api/admin/notices/{id}"), Some(&admin), None).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.api(Method::DELETE, &format!("/api/admin/notices/{id}"), Some(&admin), None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/api/admin/notices", Some(&admin)).await.json().as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn wartungsmodus_sperrt_nutzer_aber_nicht_admins() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    app.give_license(&admin, &user, json!(null), 100).await;
    let r = app.upload(&user, "Vorher", zip_bytes(0)).await;
    assert_eq!(r.status, StatusCode::OK);
    let id = r.json()["id"].as_str().unwrap().to_string();

    assert_eq!(app.get("/api/maintenance", None).await.json()["active"], false);
    // Nur Admins schalten
    let r = app.api(Method::PUT, "/api/admin/maintenance", Some(&user), Some(json!({"active": true}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true, "until": now() - 5}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "Endzeit in der Vergangenheit");
    let r = app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true, "message": "Umzug auf neuen Server"}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["active"], true);

    // Öffentlicher Zustand, Health und Mitteilungen bleiben erreichbar
    let m = app.get("/api/maintenance", None).await.json();
    assert_eq!((m["active"].clone(), m["message"].clone()), (json!(true), json!("Umzug auf neuen Server")));
    let h = app.get("/api/health", None).await;
    assert_eq!((h.status, h.json()["maintenance"].clone()), (StatusCode::OK, json!(true)));
    assert_eq!(app.get("/api/notices", None).await.status, StatusCode::OK);

    // Nutzer: Lesen, Speichern, Hochladen, Registrieren -> 503 maintenance mit Nachricht
    let r = app.get("/api/boards", Some(&user)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::SERVICE_UNAVAILABLE, "maintenance"));
    assert_eq!(r.json()["message"], "Umzug auf neuen Server");
    assert!(r.headers.get(header::RETRY_AFTER).is_some());
    assert_eq!(app.put_board(&user, &id, "1", zip_bytes(1)).await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(app.upload(&user, "Neu", zip_bytes(0)).await.status, StatusCode::SERVICE_UNAVAILABLE);
    let r = app.post("/api/auth/register", None, json!({"email": "n@example.org", "password": "geheim1234", "name": "N"})).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(app.get(&format!("/api/collab/{id}"), Some(&user)).await.status, StatusCode::SERVICE_UNAVAILABLE);
    // Anmelden und /api/me bleiben möglich (Admins müssen sich anmelden können)
    assert_eq!(app.get("/api/me", Some(&user)).await.status, StatusCode::OK);

    // Admins arbeiten weiter
    assert_eq!(app.get("/api/boards", Some(&admin)).await.status, StatusCode::OK);
    assert_eq!(app.get("/api/admin/users", Some(&admin)).await.status, StatusCode::OK);
    // Nicht-Admin auf Admin-Routen weiterhin 403 (nicht 503)
    assert_eq!(app.get("/api/admin/users", Some(&user)).await.status, StatusCode::FORBIDDEN);

    // Web-App: Nutzer und Gäste bekommen die Wartungsseite, Admins die App; andere Dateien bleiben
    let r = app.send(Method::GET, "/", None, &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    let html = String::from_utf8_lossy(&r.bytes).to_string();
    assert!(html.contains("Wartungsarbeiten") && html.contains("Umzug auf neuen Server"), "{html}");
    let r = app.send(Method::GET, "/index.html", Some(&user), &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    let r = app.send(Method::GET, "/", Some(&admin), &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(String::from_utf8_lossy(&r.bytes).contains("OwnDraw Web"));
    let r = app.send(Method::GET, "/admin", None, &[], Body::empty(), false).await;
    assert_eq!(r.status, StatusCode::OK);

    // HTML in der Nachricht wird maskiert
    app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true, "message": "<script>x</script>"}))).await;
    let r = app.send(Method::GET, "/", None, &[], Body::empty(), false).await;
    let html = String::from_utf8_lossy(&r.bytes).to_string();
    assert!(html.contains("&lt;script&gt;x&lt;/script&gt;") && !html.contains("<script>x"));

    // Ausschalten: alles wieder normal; Zustand überlebt einen Neustart (DB)
    let r = app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": false}))).await;
    assert_eq!(r.json()["active"], false);
    assert_eq!(app.get("/api/boards", Some(&user)).await.status, StatusCode::OK);
    assert_eq!(app.send(Method::GET, "/", None, &[], Body::empty(), false).await.status, StatusCode::OK);

    app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true}))).await;
    *app.state.maintenance.write().unwrap() = None; // Zwischenspeicher verwerfen wie nach Neustart
    let r = app.get("/api/boards", Some(&user)).await;
    assert_eq!(r.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(r.json()["message"].as_str().unwrap().contains("gewartet"), "Standardtext ohne eigene Nachricht");
}

#[tokio::test]
async fn wartungsmodus_endet_automatisch() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    let r = app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true, "until": now() + 2}))).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(app.get("/api/boards", Some(&user)).await.status, StatusCode::SERVICE_UNAVAILABLE);
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    assert_eq!(app.get("/api/boards", Some(&user)).await.status, StatusCode::OK);
    assert_eq!(app.get("/api/maintenance", None).await.json()["active"], false);
}

async fn last_step(app: &App) -> i64 {
    app.state.db.call(|c| Ok(c.query_row("SELECT totp_last_step FROM users WHERE email='admin@example.org'", [], |r| r.get::<_, i64>(0))?)).await.unwrap()
}

#[tokio::test]
async fn admin_nur_mit_zwei_faktor() {
    let app = App::new();
    auth::create_admin(&app.state.db, "admin@example.org", "adminpasswort").await.unwrap();
    let pw_only = cookie_of(&app.login("admin@example.org", "adminpasswort").await);
    // Passwort allein: keine Admin-Routen
    let r = app.get("/api/admin/users", Some(&pw_only)).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "mfa_required"));
    let me = app.get("/api/me", Some(&pw_only)).await.json();
    assert_eq!((me["mfa"]["enabled"].clone(), me["mfa"]["verified"].clone()), (json!(false), json!(false)));

    // Normale Nutzer können 2FA nicht einrichten und haben kein mfa-Feld
    let user = app.register("u@example.org").await;
    assert_eq!(app.post("/api/auth/2fa/setup", Some(&user), json!({})).await.status, StatusCode::FORBIDDEN);
    assert!(app.get("/api/me", Some(&user)).await.json().get("mfa").is_none());

    // Einrichten: falscher Code abgelehnt, richtiger aktiviert und liefert 10 Wiederherstellungscodes
    let r = app.post("/api/auth/2fa/setup", Some(&pw_only), json!({})).await.json();
    let secret = r["secret"].as_str().unwrap().to_string();
    assert!(r["uri"].as_str().unwrap().starts_with("otpauth://totp/OwnDraw%3Aadmin%40example%2Eorg?secret="));
    assert!(r["qr_svg"].as_str().unwrap().contains("<svg"));
    assert_eq!(app.post("/api/auth/2fa/enable", Some(&pw_only), json!({"code": "000000x"})).await.status, StatusCode::UNAUTHORIZED);
    let r = app.post("/api/auth/2fa/enable", Some(&pw_only), json!({"code": totp::code_now(&secret)})).await;
    assert_eq!(r.status, StatusCode::OK);
    let codes: Vec<String> = r.json()["recovery_codes"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(codes.len(), 10);
    assert_eq!(app.get("/api/admin/users", Some(&pw_only)).await.status, StatusCode::OK);
    // Zweites Einrichten geht nicht
    assert_eq!(app.post("/api/auth/2fa/setup", Some(&pw_only), json!({})).await.status, StatusCode::CONFLICT);

    // Geheimnis liegt verschlüsselt in der DB, Codes nur gehasht
    let (stored, hashes) = app
        .state
        .db
        .call(|c| {
            let s: String = c.query_row("SELECT totp_secret FROM users WHERE email='admin@example.org'", [], |r| r.get(0))?;
            let h: Vec<String> = c.prepare("SELECT code_hash FROM recovery_codes")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok((s, h))
        })
        .await
        .unwrap();
    assert!(stored.starts_with("v1:") && !stored.contains(&secret));
    assert!(codes.iter().all(|c| !hashes.iter().any(|h| h.contains(&c.replace('-', "")))));

    // Neue Anmeldung: erst nach dem Code Admin-Rechte
    let c = cookie_of(&app.login("admin@example.org", "adminpasswort").await);
    let me = app.get("/api/me", Some(&c)).await.json();
    assert_eq!((me["mfa"]["enabled"].clone(), me["mfa"]["verified"].clone()), (json!(true), json!(false)));
    assert_eq!(app.get("/api/admin/licenses", Some(&c)).await.code(), "mfa_required");
    let key = totp::decode_b32(&secret).unwrap();
    // Wiederverwendung des Codes aus der Einrichtung: abgelehnt
    let used = format!("{:06}", totp::code_at_step(&key, last_step(&app).await));
    assert_eq!(app.post("/api/auth/2fa/verify", Some(&c), json!({"code": used})).await.status, StatusCode::UNAUTHORIZED);
    // Nächster Schritt (liegt im ±1-Fenster): gültig, aber nur einmal
    let next = format!("{:06}", totp::code_at_step(&key, last_step(&app).await + 1));
    let r = app.post("/api/auth/2fa/verify", Some(&c), json!({"code": next})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    assert_eq!(r.json()["mfa"]["verified"], true);
    assert_eq!(app.get("/api/admin/licenses", Some(&c)).await.status, StatusCode::OK);
    let c2 = cookie_of(&app.login("admin@example.org", "adminpasswort").await);
    assert_eq!(app.post("/api/auth/2fa/verify", Some(&c2), json!({"code": next})).await.status, StatusCode::UNAUTHORIZED);

    // Wiederherstellungscode: Schreibweise egal, nur einmal gültig
    let rc = codes[0].to_lowercase().replace('-', " ");
    let r = app.post("/api/auth/2fa/verify", Some(&c2), json!({"code": rc})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.json()["mfa"]["recovery_left"], 9);
    let c3 = cookie_of(&app.login("admin@example.org", "adminpasswort").await);
    assert_eq!(app.post("/api/auth/2fa/verify", Some(&c3), json!({"code": codes[0]})).await.status, StatusCode::UNAUTHORIZED);

    // Neue Wiederherstellungscodes ersetzen die alten (Zeitablauf simuliert: letzter Schritt liegt zurück)
    app.state.db.call(|c| Ok(c.execute("UPDATE users SET totp_last_step=?1 WHERE admin=1", [now() / totp::STEP - 1])?)).await.unwrap();
    let r = app.post("/api/admin/2fa/recovery-codes", Some(&c), json!({"code": totp::code_now(&secret)})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let fresh = r.json()["recovery_codes"].as_array().unwrap()[0].as_str().unwrap().to_string();
    assert_eq!(app.post("/api/auth/2fa/verify", Some(&c3), json!({"code": codes[1]})).await.status, StatusCode::UNAUTHORIZED);

    // Sperre: nach 5 falschen Codes auch der richtige abgelehnt (429)
    // (seit dem letzten Erfolg 2 Fehlversuche: verbrauchter und ersetzter Wiederherstellungscode, + diese 3 = 5)
    for _ in 0..3 {
        assert_eq!(app.post("/api/auth/2fa/verify", Some(&c3), json!({"code": "123456"})).await.status, StatusCode::UNAUTHORIZED);
    }
    let r = app.post("/api/auth/2fa/verify", Some(&c3), json!({"code": fresh})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::TOO_MANY_REQUESTS, "rate_limited"));

    // Notfall-Reset: Sitzungen weg, 2FA muss neu eingerichtet werden
    assert!(totp::reset(&app.state.db, "Admin@Example.org").await.unwrap());
    assert!(!totp::reset(&app.state.db, "u@example.org").await.unwrap(), "nur Admins");
    assert_eq!(app.get("/api/me", Some(&c)).await.status, StatusCode::UNAUTHORIZED);
    let c4 = cookie_of(&app.login("admin@example.org", "adminpasswort").await);
    assert_eq!(app.get("/api/me", Some(&c4)).await.json()["mfa"]["enabled"], false);
    assert_eq!(app.get("/api/admin/users", Some(&c4)).await.code(), "mfa_required");
    assert_eq!(app.post("/api/auth/2fa/setup", Some(&c4), json!({})).await.status, StatusCode::OK);
}

#[tokio::test]
async fn admin_schaltet_lizenz_fuer_nutzer() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    let uid = app.get("/api/me", Some(&user)).await.json()["id"].as_str().unwrap().to_string();
    let path = format!("/api/admin/users/{uid}/license");

    // nur für Admins; Deaktivieren ohne Lizenz geht nicht
    assert_eq!(app.post(&path, Some(&user), json!({"active": true})).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.post(&path, Some(&admin), json!({"active": false})).await.status, StatusCode::BAD_REQUEST);

    // Aktivieren ohne Code erzeugt eine neue Lizenz und weist sie zu
    let r = app.post(&path, Some(&admin), json!({"active": true, "days": 30, "quota_mb": 5})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let u = r.json();
    assert_eq!((u["license"]["active"].clone(), u["license"]["quota_mb"].clone()), (json!(true), json!(5)));
    let code = u["license"]["code"].as_str().unwrap().to_string();
    let bid = app.upload(&user, "b", zip_bytes(1)).await.json()["id"].as_str().unwrap().to_string();

    // Deaktivieren: Rechte weg, Board bleibt
    let u = app.post(&path, Some(&admin), json!({"active": false})).await.json();
    assert_eq!((u["license"]["active"].clone(), u["license"]["revoked"].clone()), (json!(false), json!(true)));
    let r = app.upload(&user, "c", zip_bytes(1)).await;
    assert_eq!(r.code(), "license_required");
    assert_eq!(app.get(&format!("/api/boards/{bid}"), Some(&user)).await.status, StatusCode::OK);

    // Aktivieren stellt dieselbe Lizenz wieder her
    let u = app.post(&path, Some(&admin), json!({"active": true})).await.json();
    assert_eq!((u["license"]["active"].clone(), u["license"]["code"].clone()), (json!(true), json!(code)));
    assert_eq!(app.upload(&user, "c", zip_bytes(1)).await.status, StatusCode::OK);

    // Freien Code zuweisen ersetzt die alte Lizenz; fremde Codes und Gäste gehen nicht
    let free = app.post("/api/admin/licenses", Some(&admin), json!({"count": 1, "days": null, "quota_mb": 9})).await.json()[0]["code"]
        .as_str()
        .unwrap()
        .to_string();
    let u = app.post(&path, Some(&admin), json!({"active": true, "code": free.to_lowercase()})).await.json();
    assert_eq!((u["license"]["code"].clone(), u["license"]["quota_mb"].clone()), (json!(free), json!(9)));
    let other = app.register("o@example.org").await;
    let oid = app.get("/api/me", Some(&other)).await.json()["id"].as_str().unwrap().to_string();
    let r = app.post(&format!("/api/admin/users/{oid}/license"), Some(&admin), json!({"active": true, "code": free})).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let lic = app.get("/api/admin/licenses", Some(&admin)).await.json();
    let old = lic.as_array().unwrap().iter().find(|l| l["code"] == code.as_str()).unwrap();
    assert_eq!(old["revoked"], true);
}

#[tokio::test]
async fn sperren_behaelt_boards_und_zeigt_nachricht() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    let other = app.register("o@example.org").await;
    app.give_license(&admin, &user, json!(null), 10).await;
    let uid = app.get("/api/me", Some(&user)).await.json()["id"].as_str().unwrap().to_string();
    let bid = app.upload(&user, "b", zip_bytes(3)).await.json()["id"].as_str().unwrap().to_string();
    let r = app.post(&format!("/api/boards/{bid}/members"), Some(&user), json!({"email": "o@example.org", "role": "edit"})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let file = app.state.cfg.boards_dir().join(format!("{bid}.owndraw"));

    let r = app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"disabled": true, "disabled_msg": "  Bitte melde dich bei mir.  "})).await;
    assert_eq!(r.status, StatusCode::OK);
    let j = r.json();
    assert_eq!((j["disabled"].clone(), j["boards"].clone(), j["disabled_msg"].clone()), (json!(true), json!(1), json!("Bitte melde dich bei mir.")));
    assert!(file.is_file());
    assert_eq!(app.get(&format!("/api/boards/{bid}"), Some(&other)).await.status, StatusCode::OK);

    // Erster Aufruf: Meldung mit Nachricht, Sitzung danach beendet
    let r = app.get("/api/boards", Some(&user)).await;
    assert_eq!((r.status, r.code()), (StatusCode::FORBIDDEN, "account_disabled".to_string()));
    assert_eq!(r.json()["admin_message"], "Bitte melde dich bei mir.");
    assert_eq!(app.get("/api/me", Some(&user)).await.code(), "unauthorized");
    // Anmelden zeigt die Meldung ebenfalls
    let r = app.login("u@example.org", "geheim1234").await;
    assert_eq!((r.code(), r.json()["admin_message"].clone()), ("account_disabled".to_string(), json!("Bitte melde dich bei mir.")));
    // Falsches Passwort verrät die Sperre nicht
    assert_eq!(app.login("u@example.org", "falsch12345").await.code(), "unauthorized");

    // Entsperren: Boards und Lizenz sind noch da, Nachricht weg
    let r = app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"disabled": false})).await;
    let j = r.json();
    assert_eq!((j["boards"].clone(), j["license"]["active"].clone(), j["disabled_msg"].clone()), (json!(1), json!(true), json!("")));
    let c = cookie_of(&app.login("u@example.org", "geheim1234").await);
    assert_eq!(app.get(&format!("/api/boards/{bid}"), Some(&c)).await.status, StatusCode::OK);

    // Ohne Nachricht: leeres Feld
    app.patch(&format!("/api/admin/users/{uid}"), Some(&admin), json!({"disabled": true})).await;
    let r = app.get("/api/me", Some(&c)).await;
    assert_eq!((r.code(), r.json()["admin_message"].clone()), ("account_disabled".to_string(), json!("")));
}

// ---------- Fehlerberichte ----------

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-test-png";
const WEBP: &[u8] = b"RIFF\x10\0\0\0WEBPVP8 test";

/// Multipart-Body: Textfelder + Dateien `image`.
fn multipart(fields: &[(&str, &str)], images: &[&[u8]]) -> (String, Vec<u8>) {
    let bd = "----owndrawtest";
    let mut b = Vec::new();
    for (k, v) in fields {
        b.extend(format!("--{bd}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n").as_bytes());
    }
    for (i, img) in images.iter().enumerate() {
        b.extend(format!("--{bd}\r\nContent-Disposition: form-data; name=\"image\"; filename=\"s{i}.png\"\r\nContent-Type: image/png\r\n\r\n").as_bytes());
        b.extend(*img);
        b.extend(b"\r\n");
    }
    b.extend(format!("--{bd}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={bd}"), b)
}

impl App {
    async fn bug(&self, cookie: Option<&str>, fields: &[(&str, &str)], images: &[&[u8]], ip: &str) -> Resp {
        let (ct, body) = multipart(fields, images);
        self.send(Method::POST, "/api/bugreports", cookie, &[("content-type", &ct), ("x-forwarded-for", ip)], Body::from(body), true).await
    }
}

#[tokio::test]
async fn fehlerbericht_gast_bilder_und_admin() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;

    // Gast ohne Konto mit zwei Bildern und technischen Angaben
    let r = app.bug(None, &[("text", "Stift malt nicht <script>"), ("version", "4.10.0"), ("user_agent", "Testbrowser"), ("screen", "800×600 @1"), ("page", "/")], &[PNG, WEBP], "1.1.1.1").await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let id = r.json()["id"].as_str().unwrap().to_string();
    assert!(app.state.cfg.data.join("bugreports").join(&id).join("0.png").exists());
    assert!(app.state.cfg.data.join("bugreports").join(&id).join("1.webp").exists());
    // Angemeldet, ohne Bild
    assert_eq!(app.bug(Some(&user), &[("text", "Nur Text")], &[], "1.1.1.2").await.status, StatusCode::OK);

    // Ungültig: leerer Text, falscher Bildtyp (am Inhalt erkannt), zu viele Bilder, ohne CSRF-Header
    assert_eq!(app.bug(None, &[("text", "  ")], &[], "1.1.1.3").await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.bug(None, &[("text", "x")], &[b"<svg onload=alert(1)>"], "1.1.1.3").await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.bug(None, &[("text", "x")], &[PNG; 6], "1.1.1.3").await.status, StatusCode::BAD_REQUEST);
    let (ct, body) = multipart(&[("text", "x")], &[]);
    assert_eq!(app.send(Method::POST, "/api/bugreports", None, &[("content-type", &ct)], Body::from(body), false).await.status, StatusCode::FORBIDDEN);

    // Nur Admins sehen die Liste
    assert_eq!(app.get("/api/admin/bugreports", Some(&user)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.get("/api/admin/bugreports", None).await.status, StatusCode::UNAUTHORIZED);
    let list = app.get("/api/admin/bugreports", Some(&admin)).await.json();
    assert_eq!(list.as_array().unwrap().len(), 2);
    let g = list.as_array().unwrap().iter().find(|b| b["id"] == id.as_str()).unwrap();
    assert_eq!((g["sender"].as_str(), g["guest"].clone(), g["status"].as_str()), (Some("Ohne Konto"), json!(true), Some("open")));
    assert_eq!(g["text"], "Stift malt nicht <script>");
    assert_eq!(g["version"], "4.10.0");
    assert_eq!(g["images"].as_array().unwrap().len(), 2);
    let u = list.as_array().unwrap().iter().find(|b| b["id"] != id.as_str()).unwrap();
    assert!(u["sender"].as_str().unwrap().contains("u@example.org"));
    assert_eq!(u["guest"], false);

    // Screenshot: richtiger Typ, nosniff, sandbox; nur für Admins
    let img = app.get(&format!("/api/admin/bugreports/{id}/images/1"), Some(&admin)).await;
    assert_eq!(img.status, StatusCode::OK);
    assert_eq!(img.bytes, WEBP);
    assert_eq!(img.headers[header::CONTENT_TYPE], "image/webp");
    assert_eq!(img.headers["x-content-type-options"], "nosniff");
    assert!(img.headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("sandbox"));
    assert_eq!(app.get(&format!("/api/admin/bugreports/{id}/images/1"), Some(&user)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.get(&format!("/api/admin/bugreports/{id}/images/7"), Some(&admin)).await.status, StatusCode::NOT_FOUND);

    // Status ändern, löschen (samt Ordner)
    let r = app.patch(&format!("/api/admin/bugreports/{id}"), Some(&admin), json!({"status": "done"})).await;
    assert_eq!(r.json()["status"], "done");
    assert_eq!(app.patch(&format!("/api/admin/bugreports/{id}"), Some(&admin), json!({"status": "weg"})).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.api(Method::DELETE, &format!("/api/admin/bugreports/{id}"), Some(&admin), None).await.status, StatusCode::OK);
    assert!(!app.state.cfg.data.join("bugreports").join(&id).exists());
    assert_eq!(app.get("/api/admin/bugreports", Some(&admin)).await.json().as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn fehlerbericht_limits_und_wartung() {
    let app = App::new();
    let admin = app.admin().await;
    // Bild über 5 MB
    let big = [PNG, &vec![0u8; 5 * 1024 * 1024]].concat();
    let r = app.bug(None, &[("text", "groß")], &[&big], "2.2.2.1").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::PAYLOAD_TOO_LARGE, "too_large"));
    // Rate-Limit je Adresse
    for _ in 0..4 {
        assert_eq!(app.bug(None, &[("text", "x")], &[], "2.2.2.2").await.status, StatusCode::OK);
    }
    assert_eq!(app.bug(None, &[("text", "x")], &[], "2.2.2.2").await.status, StatusCode::OK);
    assert_eq!(app.bug(None, &[("text", "x")], &[], "2.2.2.2").await.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(app.bug(None, &[("text", "x")], &[], "2.2.2.3").await.status, StatusCode::OK);
    // Wartungsmodus: Nicht-Admins 503, Admins dürfen
    app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true}))).await;
    let r = app.bug(None, &[("text", "x")], &[], "2.2.2.4").await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::SERVICE_UNAVAILABLE, "maintenance"));
    assert_eq!(app.bug(Some(&admin), &[("text", "x")], &[], "2.2.2.4").await.status, StatusCode::OK);
}

#[tokio::test]
async fn admin_statistik_konten_gaeste_boards() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    assert_eq!(app.get("/api/admin/stats", Some(&user)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.get("/api/admin/stats", None).await.status, StatusCode::UNAUTHORIZED);
    app.give_license(&admin, &user, json!(null), 10).await;
    let id = app.upload(&user, "Eins", zip_bytes(10)).await.json()["id"].as_str().unwrap().to_string();
    let id2 = app.upload(&user, "Zwei", zip_bytes(0)).await.json()["id"].as_str().unwrap().to_string();
    let tok = app.post(&format!("/api/boards/{id}/invites"), Some(&user), json!({"role": "edit"})).await.json()["token"].as_str().unwrap().to_string();
    let r = app.post(&format!("/api/invites/{tok}/join"), None, json!({"name": "Mila"})).await;
    let guest = cookie_of(&r);
    app.get("/api/me", Some(&guest)).await;
    app.api(Method::DELETE, &format!("/api/boards/{id2}"), Some(&user), None).await;

    let r = app.get("/api/admin/stats", Some(&admin)).await;
    assert_eq!(r.status, StatusCode::OK);
    let s = r.json();
    assert_eq!(s["users"], json!({"account": 2, "guest": 1}));
    assert_eq!(s["online"], json!({"account": 2, "guest": 1}));
    assert_eq!(s["boards_created"]["account"], 1);
    assert_eq!(s["boards_created"]["guest"], 1);
    assert_eq!(s["boards_created"]["total_ever"], 2, "gelöschte Boards zählen mit");
    assert_eq!(s["boards_active"]["list"], json!([]));
    assert_eq!(s["stored"]["boards"], 1);
    assert!(s["stored"]["bytes"].as_i64().unwrap() > 0);
}

/// Unechter GitHub-Server mit Release-JSON (Asset-URLs zeigen auf ihn selbst) und Dateien unter `/f/<name>`.
async fn fake_release(tag: &str, files: Vec<(&'static str, Vec<u8>)>) -> String {
    use axum::extract::Path;
    use axum::routing::get;
    use std::collections::HashMap;
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let assets: Vec<Value> = files.iter().map(|(n, _)| json!({"name": n, "browser_download_url": format!("{base}/f/{n}")})).collect();
    let rel = json!({"tag_name": tag, "draft": false, "prerelease": false, "assets": assets});
    let map: std::sync::Arc<HashMap<String, Vec<u8>>> = std::sync::Arc::new(files.into_iter().map(|(n, b)| (n.to_string(), b)).collect());
    let r = Router::new().route("/latest", get(move || async move { axum::Json(rel) })).route(
        "/f/{name}",
        get(move |Path(n): Path<String>| async move { map.get(&n).cloned().map(|b| (StatusCode::OK, b)).unwrap_or((StatusCode::NOT_FOUND, vec![])) }),
    );
    tokio::spawn(async move { axum::serve(l, r).await.unwrap() });
    format!("{base}/latest")
}

/// Test-Signaturprüfung: gültig ist nur die Signatur „gut“.
fn fake_verify(_: &[u8], sig: &str) -> Result<(), String> {
    if sig == "gut" { Ok(()) } else { Err("Signatur ungültig".into()) }
}

#[tokio::test]
async fn download_seite() {
    use owndraw_server::downloads;
    // Ohne Release: beide Apps „noch nicht verfügbar“
    let app = App::new();
    let r = app.get("/download", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(String::from_utf8_lossy(&r.bytes).matches("Noch nicht verfügbar.").count(), 2);

    // Release mit AppImage (gültig) und APK (falsche Signatur)
    let image = b"\x7fELF AppImage".repeat(1000);
    let url = fake_release(
        "v9.1.0",
        vec![
            ("OwnDraw-9.1.0-x86_64.AppImage", image.clone()),
            ("OwnDraw-9.1.0-x86_64.AppImage.minisig", b"gut".to_vec()),
            ("OwnDraw-9.1.0.apk", b"PK apk".to_vec()),
            ("OwnDraw-9.1.0.apk.minisig", b"falsch".to_vec()),
        ],
    )
    .await;
    let app = App::with(|c| c.release_url = url);
    let err = downloads::refresh_with(&app.state, fake_verify).await.unwrap_err();
    assert!(err.contains("OwnDraw-9.1.0.apk"), "{err}");
    let m = downloads::manifest(&app.state);
    assert_eq!(m.files.len(), 1);
    let sha = m.files[0].sha256.clone();
    assert_eq!(sha.len(), 64);
    let html = String::from_utf8_lossy(&app.get("/download", None).await.bytes).to_string();
    assert!(html.contains("href=\"/download/OwnDraw-9.1.0-x86_64.AppImage\""));
    assert!(html.contains(&sha) && html.contains("Version 9.1.0"));
    assert_eq!(html.matches("Noch nicht verfügbar.").count(), 1);
    assert!(!app.state.cfg.data.join("downloads/OwnDraw-9.1.0.apk").exists());

    // Datei ausliefern, als Anhang
    let r = app.get("/download/OwnDraw-9.1.0-x86_64.AppImage", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.bytes, image);
    assert!(r.headers["content-disposition"].to_str().unwrap().contains("attachment"));
    // Unbekannte Namen und Pfade werden nicht ausgeliefert
    for p in ["/download/manifest.json", "/download/..%2Fowndraw.db", "/download/OwnDraw-9.1.0.apk", "/download/.x"] {
        assert_eq!(app.get(p, None).await.status, StatusCode::NOT_FOUND, "{p}");
    }

    // Erneute Prüfung lädt nichts doppelt; Manifest übersteht einen Neustart
    let _ = downloads::refresh_with(&app.state, fake_verify).await;
    let fresh = AppState::new(Db::memory().unwrap(), (*app.state.cfg).clone());
    assert_eq!(downloads::manifest(&fresh).files, downloads::manifest(&app.state).files);

    // Download-Limit je Adresse
    let ip = [("x-forwarded-for", "203.0.113.9")];
    let mut last = StatusCode::OK;
    for _ in 0..=downloads::RATE_LIMIT {
        last = app.send(Method::GET, "/download/OwnDraw-9.1.0-x86_64.AppImage", None, &ip, Body::empty(), false).await.status;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);

    // Wartungsmodus: Seite und Dateien für Nicht-Admins gesperrt, Admins kommen durch
    let admin = app.admin().await;
    assert_eq!(app.api(Method::PUT, "/api/admin/maintenance", Some(&admin), Some(json!({"active": true}))).await.status, StatusCode::OK);
    assert_eq!(app.get("/download", None).await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(app.get("/download/OwnDraw-9.1.0-x86_64.AppImage", None).await.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(app.get("/download", Some(&admin)).await.status, StatusCode::OK);
}

#[tokio::test]
async fn lizenz_loeschen() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    let code = app.give_license(&admin, &user, json!(null), 10).await;
    let bid = app.upload(&user, "b", zip_bytes(1)).await.json()["id"].as_str().unwrap().to_string();
    let free = app.post("/api/admin/licenses", Some(&admin), json!({"count": 1, "days": 7, "quota_mb": 5})).await.json()[0]["code"]
        .as_str()
        .unwrap()
        .to_string();

    // nur für Admins
    let r = app.api(Method::DELETE, &format!("/api/admin/licenses/{free}"), Some(&user), None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // freie Lizenz direkt weg, danach nicht mehr einlösbar
    let r = app.api(Method::DELETE, &format!("/api/admin/licenses/{}", free.to_lowercase()), Some(&admin), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(app.post("/api/license/redeem", Some(&user), json!({"code": free})).await.status, StatusCode::NOT_FOUND);
    // zugewiesene: Rechte weg, Board bleibt
    assert_eq!(app.api(Method::DELETE, &format!("/api/admin/licenses/{code}"), Some(&admin), None).await.status, StatusCode::OK);
    assert!(app.get("/api/me", Some(&user)).await.json()["license"].is_null());
    assert_eq!(app.upload(&user, "c", zip_bytes(1)).await.code(), "license_required");
    assert_eq!(app.get(&format!("/api/boards/{bid}"), Some(&user)).await.status, StatusCode::OK);
    assert!(app.get("/api/admin/licenses", Some(&admin)).await.json().as_array().unwrap().is_empty());
    assert_eq!(app.api(Method::DELETE, &format!("/api/admin/licenses/{code}"), Some(&admin), None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn mitteilungen_reihenfolge() {
    let app = App::new();
    let admin = app.admin().await;
    let user = app.register("u@example.org").await;
    let mut ids = Vec::new();
    for t in ["A", "B", "C"] {
        ids.push(app.post("/api/admin/notices", Some(&admin), json!({"title": t})).await.json()["id"].as_str().unwrap().to_string());
    }
    let titles = |v: Value| v.as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // neue landen am Ende
    assert_eq!(titles(app.get("/api/notices", None).await.json()), ["A", "B", "C"]);

    let order = json!({"ids": [ids[2], ids[0], ids[1]]});
    assert_eq!(app.api(Method::PUT, "/api/admin/notices/order", Some(&user), Some(order.clone())).await.status, StatusCode::FORBIDDEN);
    let r = app.api(Method::PUT, "/api/admin/notices/order", Some(&admin), Some(order)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    assert_eq!(titles(r.json()), ["C", "A", "B"]);
    assert_eq!(titles(app.get("/api/notices", None).await.json()), ["C", "A", "B"]);
    app.post("/api/admin/notices", Some(&admin), json!({"title": "D"})).await;
    assert_eq!(titles(app.get("/api/admin/notices", Some(&admin)).await.json()), ["C", "A", "B", "D"]);

    // unvollständige oder fremde IDs: Konflikt, nichts geändert
    let r = app.api(Method::PUT, "/api/admin/notices/order", Some(&admin), Some(json!({"ids": [ids[0], ids[1]]}))).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    assert_eq!(titles(app.get("/api/notices", None).await.json()), ["C", "A", "B", "D"]);
}

/// Echtes `.owndraw` mit einem Strich (für das gerenderte Board-Bild).
fn real_board() -> Vec<u8> {
    use owndraw_core::doc::{write_owndraw, Document};
    let mut d = Document::new("News", Default::default());
    d.board["items"] = json!([{"t": "s", "c": -16777216, "w": 4, "p": [0, 0, 1, 200, 100, 1, 400, 0, 1], "ly": 1}]);
    write_owndraw(&d).unwrap()
}

#[tokio::test]
async fn mitteilung_mit_board_fuer_gaeste_sichtbar() {
    let app = App::new();
    let admin = app.admin().await;
    let owner = app.register("o@example.org").await;
    app.give_license(&admin, &owner, json!(null), 10).await;
    let bid = app.upload(&owner, "News", real_board()).await.json()["id"].as_str().unwrap().to_string();

    // Admin sieht alle Boards zur Auswahl und eine Vorschau; Nutzer nicht
    let list = app.get("/api/admin/boards", Some(&admin)).await.json();
    assert_eq!(list[0]["id"], bid.as_str());
    assert_eq!(app.get("/api/admin/boards", Some(&owner)).await.status, StatusCode::FORBIDDEN);
    let r = app.get(&format!("/api/admin/boards/{bid}/preview.png"), Some(&admin)).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.bytes.starts_with(b"\x89PNG"));

    // Unbekanntes Board wird abgelehnt
    let r = app.post("/api/admin/notices", Some(&admin), json!({"title": "x", "board_id": "gibtsnicht"})).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);

    let r = app.post("/api/admin/notices", Some(&admin), json!({"title": "Update", "board_id": bid})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    assert_eq!(r.json()["board_name"], "News");
    let nid = r.json()["id"].as_str().unwrap().to_string();

    // Gast (ohne Anmeldung, ohne Zugriff aufs Board) bekommt das Bild über die Mitteilung, nicht das Board selbst
    let pub_list = app.get("/api/notices", None).await.json();
    let url = pub_list[0]["board"]["url"].as_str().unwrap().to_string();
    assert!(url.starts_with(&format!("api/notices/{nid}/board.png")));
    let r = app.get(&format!("/{url}"), None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(app.get(&format!("/api/boards/{bid}"), None).await.status, StatusCode::UNAUTHORIZED);

    // Inaktiv: kein Bild mehr
    app.patch(&format!("/api/admin/notices/{nid}"), Some(&admin), json!({"active": false})).await;
    assert_eq!(app.get(&format!("/api/notices/{nid}/board.png"), None).await.status, StatusCode::NOT_FOUND);

    // Board entfernen: Mitteilung ohne Board
    let r = app.patch(&format!("/api/admin/notices/{nid}"), Some(&admin), json!({"active": true, "board_id": null})).await;
    assert_eq!(r.json()["board_id"], Value::Null);
    assert_eq!(app.get("/api/notices", None).await.json()[0]["board"], Value::Null);

    // Board gelöscht: Mitteilung bleibt, ohne Board
    app.patch(&format!("/api/admin/notices/{nid}"), Some(&admin), json!({"board_id": bid})).await;
    app.api(Method::DELETE, &format!("/api/boards/{bid}"), Some(&owner), None).await;
    assert_eq!(app.get("/api/notices", None).await.json()[0]["board"], Value::Null);
    assert_eq!(app.get("/api/admin/notices", Some(&admin)).await.json()[0]["board_missing"], true);
}

#[tokio::test]
async fn formelsammlungen() {
    let app = App::new();
    let a = app.register("fa@example.org").await;
    let b = app.register("fb@example.org").await;
    assert_eq!(app.get("/api/formulas", None).await.status, StatusCode::UNAUTHORIZED);

    // anlegen + listen
    let r = app.post("/api/formulas", Some(&a), json!({"name": "Mathe", "data": {"formulas": [1, 2]}})).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let id = r.json()["id"].as_str().unwrap().to_string();
    assert!(r.json()["updated"].is_i64());
    let l = app.get("/api/formulas", Some(&a)).await.json();
    let s = &l["sets"][0];
    assert_eq!((s["name"].as_str(), s["mine"].as_bool(), s["global"].as_bool()), (Some("Mathe"), Some(true), Some(false)));
    assert_eq!(s["data"], json!({"formulas": [1, 2]}));
    assert!(s["share_code"].is_null());
    assert_eq!(app.get("/api/formulas", Some(&b)).await.json()["sets"], json!([]));
    assert_eq!(app.post("/api/formulas", Some(&a), json!({"name": "", "data": 1})).await.code(), "invalid");

    // Fremder darf nicht ändern; Besitzer schon; 404
    let path = format!("/api/formulas/{id}");
    let body = |n: &str| Some(json!({"name": n, "data": []}));
    assert_eq!(app.api(Method::PUT, &path, Some(&b), body("X")).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.api(Method::PUT, &path, Some(&a), body("Physik")).await.status, StatusCode::OK);
    assert_eq!(app.api(Method::PUT, "/api/formulas/nix", Some(&a), body("X")).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.post(&format!("{path}/share"), Some(&b), json!({})).await.status, StatusCode::FORBIDDEN);

    // teilen (stabiler Code) + per Code abonnieren
    let code = app.post(&format!("{path}/share"), Some(&a), json!({})).await.json()["code"].as_str().unwrap().to_string();
    assert_eq!(code.len(), 12);
    assert!(code.chars().all(|c| "ABCDEFGHJKLMNPQRSTUVWXYZ23456789".contains(c)));
    assert_eq!(app.post(&format!("{path}/share"), Some(&a), json!({})).await.json()["code"], code.as_str());
    assert_eq!(app.get(&format!("/api/formulas/code/{}", code.to_lowercase()), Some(&b)).await.json()["name"], "Physik");
    assert_eq!(app.get("/api/formulas/code/ZZZZZZZZ", Some(&b)).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.post(&format!("/api/formulas/code/{}", code.to_lowercase()), Some(&b), json!({})).await.json()["id"], id.as_str());
    assert_eq!(app.post(&format!("/api/formulas/code/{code}"), Some(&a), json!({})).await.json()["id"], id.as_str());
    let lb = app.get("/api/formulas", Some(&b)).await.json();
    assert_eq!((lb["sets"][0]["mine"].as_bool(), lb["sets"][0]["owner_name"].as_str()), (Some(false), Some("Test")));
    assert!(lb["sets"][0]["share_code"].is_null());
    assert_eq!(app.get("/api/formulas", Some(&a)).await.json()["sets"][0]["share_code"], code.as_str());

    // Abo entfernen: Set bleibt beim Besitzer
    assert_eq!(app.api(Method::DELETE, &path, Some(&b), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/formulas", Some(&b)).await.json()["sets"], json!([]));
    assert_eq!(app.get("/api/formulas", Some(&a)).await.json()["sets"].as_array().unwrap().len(), 1);

    // Gast: lesen/abonnieren ja, anlegen nein
    app.state
        .db
        .call(|c| {
            c.execute("INSERT INTO users(id,email,name,pw_hash,created,guest) VALUES('g1','g1','Gast','',0,1)", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let gc = app.state.db.call(|c| {
        c.execute("INSERT INTO sessions(token_hash,user_id,created,expires) VALUES(?1,'g1',0,9999999999)", [owndraw_server::auth::hash_token("gasttoken")])?;
        Ok(())
    }).await;
    gc.unwrap();
    let g = "owndraw_session=gasttoken";
    assert_eq!(app.post("/api/formulas", Some(g), json!({"name": "x", "data": 1})).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.post(&format!("/api/formulas/code/{code}"), Some(g), json!({})).await.status, StatusCode::OK);
    assert_eq!(app.get("/api/formulas", Some(g)).await.json()["sets"].as_array().unwrap().len(), 1);

    // global: nur Admin; Reihenfolge eigene, abonnierte, globale
    assert_eq!(app.post(&format!("{path}/global"), Some(&a), json!({"on": true})).await.status, StatusCode::FORBIDDEN);
    let admin = app.admin().await;
    assert_eq!(app.post(&format!("{path}/global"), Some(&admin), json!({"on": true})).await.status, StatusCode::OK);
    let lb = app.get("/api/formulas", Some(&b)).await.json();
    assert_eq!((lb["sets"].as_array().unwrap().len(), lb["sets"][0]["global"].as_bool()), (1, Some(true)));
    let bid = app.post("/api/formulas", Some(&b), json!({"name": "Zzz", "data": 1})).await.json()["id"].as_str().unwrap().to_string();
    let lb = app.get("/api/formulas", Some(&b)).await.json();
    assert_eq!((lb["sets"][0]["id"].as_str(), lb["sets"][1]["id"].as_str()), (Some(bid.as_str()), Some(id.as_str())));
    assert_eq!(app.post("/api/formulas/nix/global", Some(&admin), json!({"on": true})).await.status, StatusCode::NOT_FOUND);

    // Besitzer löscht: Abos weg
    assert_eq!(app.api(Method::DELETE, &path, Some(&a), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/formulas", Some(g)).await.json()["sets"], json!([]));
    let n = app.state.db.call(|c| Ok(c.query_row("SELECT COUNT(*) FROM formula_subs", [], |r| r.get::<_, i64>(0))?)).await.unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn formelsammlungen_limits() {
    let app = App::new();
    let a = app.register("fl@example.org").await;
    // Größenlimit 1 MiB
    let big = "x".repeat(1024 * 1024);
    let r = app.post("/api/formulas", Some(&a), json!({"name": "gross", "data": big})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::PAYLOAD_TOO_LARGE, "too_large"));
    let ok = "x".repeat(1024 * 1024 - 2);
    assert_eq!(app.post("/api/formulas", Some(&a), json!({"name": "knapp", "data": ok})).await.status, StatusCode::OK);
    // Ungültiges JSON
    let r = app.send(Method::POST, "/api/formulas", Some(&a), &[("content-type", "application/json")], Body::from("{\"name\":\"a\",\"data\":"), true).await;
    assert_eq!(r.code(), "invalid");
    // max. 50 Sets
    for i in 1..50 {
        assert_eq!(app.post("/api/formulas", Some(&a), json!({"name": format!("s{i}"), "data": []})).await.status, StatusCode::OK);
    }
    let r = app.post("/api/formulas", Some(&a), json!({"name": "zu viel", "data": []})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::BAD_REQUEST, "too_many"));
}

#[tokio::test]
async fn admin_sperrt_werkzeuge_und_funktionen() {
    let app = App::new();
    let admin = app.admin().await;
    let owner = app.register("owner@example.org").await;
    app.register("edit@example.org").await;
    app.give_license(&admin, &owner, json!(null), 10).await;
    let id = app.upload(&owner, "geteilt", zip_bytes(10)).await.json()["id"].as_str().unwrap().to_string();

    // Anfangs nichts gesperrt; Katalog enthält Werkzeuge und Funktionen
    assert_eq!(app.get("/api/features", None).await.json()["off"], json!([]));
    let a = app.get("/api/admin/features", Some(&admin)).await.json();
    let cat = a["catalog"].as_array().unwrap();
    assert!(cat.iter().any(|c| c["id"] == "laser" && c["kind"] == "tool"));
    assert!(cat.iter().any(|c| c["id"] == "share" && c["kind"] == "feature"));

    // Nur Admins schalten; unbekannte Kennungen fallen weg; nicht alle Werkzeuge
    let r = app.api(Method::PUT, "/api/admin/features", Some(&owner), Some(json!({"off": ["laser"]}))).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let all: Vec<Value> = cat.iter().filter(|c| c["kind"] == "tool").map(|c| c["id"].clone()).collect();
    let r = app.api(Method::PUT, "/api/admin/features", Some(&admin), Some(json!({"off": all}))).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = app.api(Method::PUT, "/api/admin/features", Some(&admin), Some(json!({"off": ["share", "laser", "gibtsnicht", "laser"]}))).await;
    assert_eq!((r.status, r.json()["off"].clone()), (StatusCode::OK, json!(["laser", "share"])));

    // Nutzer und Gäste sehen die Sperre, Admins nicht
    assert_eq!(app.get("/api/features", None).await.json()["off"], json!(["laser", "share"]));
    assert_eq!(app.get("/api/features", Some(&owner)).await.json()["off"], json!(["laser", "share"]));
    assert_eq!(app.get("/api/features", Some(&admin)).await.json()["off"], json!([]));

    // Teilen gesperrt: Mitglied hinzufügen und Einladungslink -> 403 feature_off
    let r = app.post(&format!("/api/boards/{id}/members"), Some(&owner), json!({"email": "edit@example.org", "role": "edit"})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "feature_off"));
    let r = app.post(&format!("/api/boards/{id}/invites"), Some(&owner), json!({"role": "edit"})).await;
    assert_eq!((r.status, r.code().as_str()), (StatusCode::FORBIDDEN, "feature_off"));

    // wieder frei
    let r = app.api(Method::PUT, "/api/admin/features", Some(&admin), Some(json!({"off": []}))).await;
    assert_eq!(r.status, StatusCode::OK);
    let r = app.post(&format!("/api/boards/{id}/members"), Some(&owner), json!({"email": "edit@example.org", "role": "edit"})).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn eigenes_konto_verwalten() {
    let app = App::new();
    let admin = app.admin().await;
    let c1 = app.register("berta@example.org").await;
    app.give_license(&admin, &c1, Value::Null, 50).await;
    let r = app.upload(&c1, "Mein/Board", zip_bytes(10)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", String::from_utf8_lossy(&r.bytes));
    let c2 = cookie_of(&app.login("berta@example.org", "geheim1234").await);

    // Name
    let r = app.patch("/api/me", Some(&c1), json!({"name": "  Berta B.  "})).await;
    assert_eq!((r.status, r.json()["name"].as_str().unwrap()), (StatusCode::OK, "Berta B."));
    assert_eq!(app.patch("/api/me", Some(&c1), json!({"name": " "})).await.status, StatusCode::BAD_REQUEST);

    // Sitzungen
    assert_eq!(app.get("/api/me/sessions", Some(&c1)).await.json()["count"], 2);

    // E-Mail: falsches Passwort, vergeben, richtig (andere Sitzungen enden)
    let r = app.post("/api/me/email", Some(&c1), json!({"email": "neu@example.org", "password": "falsch123"})).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = app.post("/api/me/email", Some(&c1), json!({"email": "admin@example.org", "password": "geheim1234"})).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let r = app.post("/api/me/email", Some(&c1), json!({"email": "Neu@Example.org", "password": "geheim1234"})).await;
    assert_eq!((r.status, r.json()["email"].as_str().unwrap()), (StatusCode::OK, "neu@example.org"));
    assert_eq!(app.get("/api/me", Some(&c2)).await.status, StatusCode::UNAUTHORIZED);
    let c3 = cookie_of(&app.login("neu@example.org", "geheim1234").await);
    let r = app.post("/api/me/sessions/logout-others", Some(&c1), json!({})).await;
    assert_eq!(r.json()["ended"], 1);
    assert_eq!(app.get("/api/me", Some(&c3)).await.status, StatusCode::UNAUTHORIZED);

    // Export: ZIP mit konto.json und dem Board
    let r = app.get("/api/me/export", Some(&c1)).await;
    assert_eq!(r.status, StatusCode::OK);
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(r.bytes)).unwrap();
    assert!(z.by_name("boards/Mein_Board.owndraw").is_ok());
    let mut s = String::new();
    std::io::Read::read_to_string(&mut z.by_name("konto.json").unwrap(), &mut s).unwrap();
    let info: Value = serde_json::from_str(&s).unwrap();
    assert_eq!(info["email"], "neu@example.org");
    assert_eq!(info["boards"].as_array().unwrap().len(), 1);

    // Löschen: falsches Passwort, dann richtig
    assert_eq!(app.post("/api/me/delete", Some(&c1), json!({"password": "falsch123"})).await.status, StatusCode::FORBIDDEN);
    let r = app.post("/api/me/delete", Some(&c1), json!({"password": "geheim1234"})).await;
    assert_eq!(r.status, StatusCode::OK);
    assert!(r.headers.get(header::SET_COOKIE).unwrap().to_str().unwrap().contains("Max-Age=0"));
    assert_eq!(app.get("/api/me", Some(&c1)).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(app.login("neu@example.org", "geheim1234").await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(std::fs::read_dir(app.state.cfg.boards_dir()).unwrap().count(), 0);

    // Einziger Admin kann sich nicht löschen
    let r = app.post("/api/me/delete", Some(&admin), json!({"password": "adminpasswort"})).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn konto_passwort_fehlversuche_begrenzt() {
    let app = App::new();
    let c = app.register("carl@example.org").await;
    for _ in 0..10 {
        assert_eq!(app.post("/api/me/delete", Some(&c), json!({"password": "falsch123"})).await.status, StatusCode::FORBIDDEN);
    }
    // auch mit richtigem Passwort gesperrt
    assert_eq!(app.post("/api/me/delete", Some(&c), json!({"password": "geheim1234"})).await.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(app.get("/api/me", Some(&c)).await.status, StatusCode::OK);
}
