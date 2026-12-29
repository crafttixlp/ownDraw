//! OwnDraw-Server: JSON-API, Admin-Panel und Auslieferung der Web-App (Vertrag: `docs/web-api.md`).

pub mod account;
pub mod admin;
pub mod auth;
pub mod bugreports;
pub mod boards;
pub mod collab;
pub mod config;
pub mod db;
pub mod downloads;
pub mod error;
pub mod features;
pub mod formulas;
pub mod invites;
pub mod models;
pub mod notices;
pub mod state;
pub mod totp;
pub mod stats;
pub mod update;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::http::HeaderValue;
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use error::ApiError;
use serde_json::json;
use state::AppState;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::compression::CompressionLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::services::ServeDir;

/// Admin-Panel (eingebettet, kein Build-Schritt, keine externen Ressourcen).
const ADMIN_HTML: &str = include_str!("admin.html");

/// Legt Datenordner und Datenbank an und liefert den Zustand.
pub fn open_state(cfg: config::Config) -> Result<AppState, String> {
    std::fs::create_dir_all(cfg.boards_dir()).map_err(|e| format!("Datenordner {}: {e}", cfg.data.display()))?;
    let db = db::Db::open(&cfg.db_path()).map_err(|e| format!("Datenbank: {e}"))?;
    Ok(AppState::new(db, cfg))
}

/// Platzhalter aus `packaging/server/.env.example`; wird als Admin-Passwort abgelehnt.
const EXAMPLE_PASSWORD: &str = "bitte-ein-langes-passwort";

/// Legt beim Start einen Admin an, wenn es noch keinen gibt und `OWNDRAW_ADMIN_EMAIL`/`_PASSWORD` gesetzt sind.
pub async fn ensure_admin_from_env(state: &AppState) -> Result<(), String> {
    let (Ok(email), Ok(pw)) = (std::env::var("OWNDRAW_ADMIN_EMAIL"), std::env::var("OWNDRAW_ADMIN_PASSWORD")) else {
        return Ok(());
    };
    if email.trim().is_empty() || pw.is_empty() {
        return Ok(());
    }
    if pw == EXAMPLE_PASSWORD {
        return Err("OWNDRAW_ADMIN_PASSWORD ist noch das Beispiel aus .env.example. Bitte ein eigenes Passwort setzen.".into());
    }
    let has_admin = state
        .db
        .call(|c| Ok(c.query_row("SELECT COUNT(*) FROM users WHERE admin=1", [], |r| r.get::<_, i64>(0))? > 0))
        .await
        .map_err(|e| e.message)?;
    if has_admin {
        return Ok(());
    }
    auth::create_admin(&state.db, &email, &pw).await.map_err(|e| e.message)?;
    eprintln!("Admin {email} angelegt.");
    Ok(())
}

async fn health(State(state): State<AppState>) -> Json<serde_json::Value> {
    // Version der ausgelieferten Web-App (von build-web.sh in version.txt geschrieben; fehlt bei alten Builds).
    let web = std::fs::read_to_string(state.cfg.web.join("version.txt")).map(|v| v.trim().to_string()).unwrap_or_else(|_| "unbekannt".into());
    let maintenance = notices::current(&state).await.is_ok_and(|m| m.on(db::now()));
    Json(json!({"ok": true, "version": update::CURRENT, "web": web, "maintenance": maintenance}))
}

/// Web-App-Dateien (index.html, .js, .wasm) haben feste Namen: der Browser muss sie bei jedem Laden
/// neu prüfen (ETag/Last-Modified -> 304), sonst bleibt nach einem Update die alte Version im Cache.
async fn static_no_cache(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    r.headers_mut().entry(CACHE_CONTROL).or_insert(HeaderValue::from_static("no-cache"));
    r
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("Diesen Pfad gibt es nicht.")
}

async fn admin_page() -> Response {
    let mut r = Html(ADMIN_HTML).into_response();
    static CSP: std::sync::OnceLock<HeaderValue> = std::sync::OnceLock::new();
    let csp = CSP.get_or_init(|| {
        let p = format!("default-src 'none'; script-src {}; style-src 'unsafe-inline'; connect-src 'self'; img-src data: 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'", script_hashes(ADMIN_HTML));
        HeaderValue::from_str(&p).expect("CSP ist gültig")
    });
    let h = r.headers_mut();
    h.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(CONTENT_SECURITY_POLICY, csp.clone());
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    r
}

/// `'sha256-…'` je Inline-Skript einer Seite (für `script-src` ohne `'unsafe-inline'`).
fn script_hashes(html: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(i) = rest.find("<script") {
        rest = &rest[i..];
        let Some(open) = rest.find('>') else { break };
        let tag = &rest[..open];
        rest = &rest[open + 1..];
        let Some(end) = rest.find("</script>") else { break };
        if !tag.contains(" src=") {
            // Browser vereinheitlichen Zeilenenden, bevor sie den Hash bilden.
            let body = rest[..end].replace("\r\n", "\n");
            out.push(format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(Sha256::digest(body.as_bytes()))));
        }
        rest = &rest[end..];
    }
    out.join(" ")
}

/// CSP für die HTML-Seiten der Web-App (und die Wartungsseite). Die Hashes stammen aus der ausgelieferten Seite,
/// passen also auch nach einem Update des Web-Ordners. `blob:`/`wasm-unsafe-eval` braucht die Handschrift-Erkennung.
async fn app_csp(req: Request, next: Next) -> Response {
    let head = req.method() == axum::http::Method::HEAD;
    let r = next.run(req).await;
    let html = r.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("text/html"));
    let status = r.status();
    if head || !html || r.headers().contains_key(CONTENT_SECURITY_POLICY) || status == axum::http::StatusCode::PARTIAL_CONTENT || status.is_redirection() {
        return r;
    }
    let (mut parts, body) = r.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, 4 * 1024 * 1024).await else {
        return ApiError::internal("Seite nicht lesbar").into_response();
    };
    let csp = format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' blob: {}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; connect-src 'self' data: blob:; worker-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'self'",
        script_hashes(&String::from_utf8_lossy(&bytes))
    );
    if let Ok(v) = HeaderValue::from_str(&csp) {
        parts.headers.insert(CONTENT_SECURITY_POLICY, v);
    }
    Response::from_parts(parts, bytes.into())
}

async fn security_headers(req: Request, next: Next) -> Response {
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    h.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    h.insert("referrer-policy", HeaderValue::from_static("same-origin"));
    // Kein Einbetten fremder Seiten (Clickjacking, z. B. auf /admin).
    if !h.contains_key("x-frame-options") {
        h.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
    }
    r
}

/// Übergroße Anfragen (von der Body-Begrenzung) im JSON-Fehlerformat beantworten.
async fn json_413(res: Response) -> Response {
    let is_json = res.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|v| v.starts_with("application/json"));
    if res.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE && !is_json {
        return ApiError::too_large("Die Anfrage ist zu groß.").into_response();
    }
    res
}

pub fn build_app(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health))
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/2fa/setup", post(totp::setup))
        .route("/auth/2fa/enable", post(totp::enable))
        .route("/auth/2fa/verify", post(totp::verify))
        .route("/admin/2fa/recovery-codes", post(totp::regenerate))
        .route("/me", get(auth::me).patch(account::set_name))
        .route("/me/password", post(auth::change_password))
        .route("/me/email", post(account::set_email))
        .route("/me/sessions", get(account::sessions))
        .route("/me/sessions/logout-others", post(account::logout_others))
        .route("/me/export", get(account::export))
        .route("/me/delete", post(account::delete))
        .route("/license/redeem", post(auth::redeem))
        .route("/boards", get(boards::list).post(boards::create))
        .route("/boards/{id}", get(boards::get).put(boards::put).patch(boards::rename).delete(boards::delete))
        .route("/boards/{id}/members", get(boards::members).post(boards::add_member))
        .route("/boards/{id}/members/{user_id}", axum::routing::delete(boards::remove_member))
        .route("/boards/{id}/invites", get(invites::list).post(invites::create))
        .route("/boards/{id}/invites/{invite_id}", axum::routing::delete(invites::delete))
        .route("/invites/{token}", get(invites::show))
        .route("/invites/{token}/join", post(invites::join))
        .route("/formulas", get(formulas::list).post(formulas::create))
        .route("/formulas/{id}", axum::routing::put(formulas::update).delete(formulas::delete))
        .route("/formulas/{id}/share", post(formulas::share).delete(formulas::unshare))
        .route("/formulas/{id}/global", post(formulas::set_global))
        .route("/formulas/code/{code}", get(formulas::preview).post(formulas::subscribe))
        .route("/admin/users", get(admin::users))
        .route("/admin/users/{id}", patch(admin::patch_user).delete(admin::delete_user))
        .route("/admin/users/{id}/license", post(admin::user_license))
        .route("/admin/licenses", get(admin::licenses).post(admin::create_licenses))
        .route("/admin/licenses/{code}", patch(admin::patch_license).delete(admin::delete_license))
        .route("/admin/stats", get(stats::get))
        .route("/features", get(features::public))
        .route("/admin/features", get(features::admin_get).put(features::admin_put))
        .route("/notices", get(notices::public_list))
        .route("/notices/{id}/board.png", get(notices::public_board))
        .route("/maintenance", get(notices::public_state))
        .route("/admin/boards", get(notices::admin_boards))
        .route("/admin/boards/{id}/preview.png", get(notices::admin_board_preview))
        .route("/admin/notices", get(notices::admin_list).post(notices::create))
        .route("/admin/notices/order", axum::routing::put(notices::reorder))
        .route("/admin/notices/{id}", patch(notices::patch).delete(notices::delete))
        .route("/admin/maintenance", get(notices::admin_state).put(notices::put_state))
        .route("/admin/update", get(update::get_state).patch(update::patch_state))
        .route("/admin/update/check", post(update::post_check))
        .route("/admin/update/install", post(update::post_install))
        .route("/bugreports", post(bugreports::create).layer(DefaultBodyLimit::max(bugreports::MAX_REQUEST_BYTES)))
        .route("/admin/bugreports", get(bugreports::admin_list))
        .route("/admin/bugreports/{id}", patch(bugreports::patch).delete(bugreports::delete))
        .route("/admin/bugreports/{id}/images/{n}", get(bugreports::image))
        .route("/boards/{id}/images/{name}", get(collab::get_image).put(collab::put_image))
        .route("/collab/{board_id}", get(collab::ws))
        .route("/models", get(models::list))
        .route("/models/{id}/{name}", get(models::file))
        .route("/admin/models", get(models::admin_list))
        .route("/admin/models/fetch", post(models::fetch))
        .route("/admin/models/catalog/{id}", post(models::from_catalog))
        .route("/admin/models/{id}", axum::routing::delete(models::delete))
        .fallback(api_not_found)
        .layer(middleware::from_fn_with_state(state.clone(), notices::api_guard))
        .layer(middleware::from_fn(auth::csrf))
        .with_state(state.clone());

    let body_limit = (state.cfg.max_board_bytes as usize + 1024 * 1024).max(bugreports::MAX_REQUEST_BYTES);
    Router::new()
        .nest("/api", api)
        .route("/admin", get(admin_page))
        .route("/admin/", get(admin_page))
        .route("/robots.txt", get(|| async { "User-agent: *\nDisallow: /\n" }))
        // Anleitung der Web-App (öffnet die App direkt auf der Seite „Anleitung & Tipps“)
        .route("/tutorial", get(|| async { axum::response::Redirect::to("/#tutorial") }))
        .route("/anleitung", get(|| async { axum::response::Redirect::to("/#tutorial") }))
        .merge(
            Router::new()
                .route("/download", get(downloads::page))
                .route("/download/", get(downloads::page))
                .route("/download/{name}", get(downloads::file))
                .with_state(state.clone()),
        )
        .fallback_service(
            Router::new()
                .fallback_service(ServeDir::new(&state.cfg.web).append_index_html_on_directories(true))
                .layer(middleware::from_fn(static_no_cache))
                .layer(middleware::from_fn_with_state(state.clone(), notices::static_guard)),
        )
        .layer(RequestBodyLimitLayer::new(body_limit))
        // Modell-Pakete (Handschrift-Erkennung) sind größer als die allgemeine Grenze
        .merge(models::upload_router(state.clone()))
        .layer(middleware::map_response(json_413))
        .layer(middleware::from_fn(app_csp))
        .layer(CompressionLayer::new().compress_when(DefaultPredicate::new().and(NotForContentType::new("application/octet-stream")).and(NotForContentType::new("application/vnd.android.package-archive"))))
        .layer(middleware::from_fn(security_headers))
}
