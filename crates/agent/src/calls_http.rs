// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! LAN web console: call history + runtime settings + tasks (`/calls`).

use axum::body::Body;
use axum::extract::{Path, Query, RawQuery, State};
use axum::http::{header, Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::oneshot;
use tracing::info;

use crate::callback::{ControlRegistry, WsSink};
use crate::calls::{CallListFilter, CallStore};
use crate::config::Settings;
use crate::fulfill::{on_confirm, on_ignore};
use crate::settings_store::SettingsStore;
use crate::tasks::TaskStore;

#[derive(Clone)]
pub struct CallsState {
    pub settings: Settings,
    pub store: Arc<CallStore>,
    pub settings_store: Arc<SettingsStore>,
    pub task_store: Arc<TaskStore>,
    pub http: reqwest::Client,
    pub control: Arc<ControlRegistry>,
    /// Background sound beds (same ones calls use) for the settings page's preview.
    pub ambience: Arc<crate::ambience::AmbienceLibrary>,
    pub previews: Arc<crate::voice_preview::VoicePreviews>,
    /// Phones on the control connection: mode, app version, `set_mode` round trips.
    pub phones: Arc<PhoneDevices>,
    /// The owner's contacts: names for the call list, and the contacts API.
    pub contacts: Arc<crate::contacts::ContactStore>,
    /// Calls the owner has the AI make ([`crate::errands`]), and their API.
    pub errands: Arc<crate::errands::ErrandStore>,
    /// Text messages the SMS forwarder handed over ([`crate::sms_store`]), for the SMS page.
    pub sms: Arc<crate::sms_store::SmsStore>,
}

// "Add to home screen": the app manifest and its icons (the bird of docs/images/bageo.svg).
const MANIFEST: &[u8] = include_bytes!("../static/manifest.webmanifest");
const ICON_192: &[u8] = include_bytes!("../static/icon-192.png");
const ICON_512: &[u8] = include_bytes!("../static/icon-512.png");
const APPLE_TOUCH_ICON: &[u8] = include_bytes!("../static/apple-touch-icon.png");
const FAVICON: &[u8] = include_bytes!("../static/favicon.ico");

/// One embedded file. Public like the page itself: nothing private in them.
fn static_file(bytes: &'static [u8], content_type: &'static str) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "public, max-age=86400")
        .body(Body::from(bytes))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `/favicon.ico` (also at the site root, where browsers look for it).
pub async fn favicon() -> Response {
    static_file(FAVICON, "image/x-icon")
}

/// Beer CSS 5.0.3 (static/vendor/beercss, MIT): the Material 3 parts of the
/// phone page, and the shape its loading indicator turns through. Name, type, text.
const BEERCSS: [(&str, &str, &str); 2] = [
    ("beer.scoped.min.css", "text/css; charset=utf-8", include_str!("../static/vendor/beercss/beer.scoped.min.css")),
    ("loading-indicator.svg", "image/svg+xml", include_str!("../static/vendor/beercss/loading-indicator.svg")),
];
/// The release's stylesheet, unchanged (its README has the checksum of every file).
#[cfg(test)]
const BEERCSS_CSS_SHA256: &str = "8e8fd47f20bb3580f2d4f00ab57e172896995c276230c41db1ada24c9613aa14";

/// The stylesheet without its `@font-face` rules: the icon fonts they name are not
/// shipped (the page draws its own icons), and their fallback address is another
/// site, which the page's policy refuses with an error in the console.
fn without_font_faces(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("@font-face{") {
        out.push_str(&rest[..at]);
        match rest[at..].find('}') {
            Some(end) => rest = &rest[at + end + 1..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The release's reset of everything inside `.beer`. The pages put Beer in the lowest
/// cascade layer (`@layer beer`), under their own styles, so the reset is not needed;
/// left in, it would also drop the shape and colours SVG drawings carry as attributes.
const BEERCSS_RESET: &str = ":is(.beer,beer-css) *{all:revert}";

/// The stylesheet as served: no `@font-face` rules, no [`BEERCSS_RESET`].
fn beercss_served(css: &str) -> String {
    without_font_faces(css).replacen(BEERCSS_RESET, "", 1)
}

/// `GET /calls/vendor/beercss/<file>`: one of [`BEERCSS`]. Public like the page.
async fn beercss_file(Path(file): Path<String>, headers: HeaderMap) -> Response {
    static ASSETS: std::sync::OnceLock<Vec<crate::console_i18n::Asset>> = std::sync::OnceLock::new();
    let Some(i) = BEERCSS.iter().position(|f| f.0 == file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let assets = ASSETS.get_or_init(|| {
        BEERCSS
            .iter()
            .map(|f| {
                let text = if f.0.ends_with(".css") { beercss_served(f.2) } else { f.2.to_string() };
                crate::console_i18n::asset_of(text)
            })
            .collect()
    });
    asset_response(&headers, &assets[i], BEERCSS[i].1, "Accept-Encoding")
}

/// EventCalendar 5.24.4 (static/vendor/eventcalendar, MIT): the calendar on the
/// console's Bookings tab, unchanged. Name, type, text.
const EVENTCALENDAR: [(&str, &str, &str); 2] = [
    ("event-calendar.min.js", "text/javascript; charset=utf-8", include_str!("../static/vendor/eventcalendar/event-calendar.min.js")),
    ("event-calendar.min.css", "text/css; charset=utf-8", include_str!("../static/vendor/eventcalendar/event-calendar.min.css")),
];
/// The release's files (its README has the checksum of every file).
#[cfg(test)]
const EVENTCALENDAR_JS_SHA256: &str = "fbf06635d8e198c8fc2db92769aecea7d10a4a213961599c6a9921fb87cc5eeb";
#[cfg(test)]
const EVENTCALENDAR_CSS_SHA256: &str = "80d350fbd06347109904c8405029f4705cf89dbd4836e95a5b804bfce06bfe32";

/// `GET /calls/vendor/eventcalendar/<file>`: one of [`EVENTCALENDAR`]. Public like the page.
async fn eventcalendar_file(Path(file): Path<String>, headers: HeaderMap) -> Response {
    static ASSETS: std::sync::OnceLock<Vec<crate::console_i18n::Asset>> = std::sync::OnceLock::new();
    let Some(i) = EVENTCALENDAR.iter().position(|f| f.0 == file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let assets = ASSETS.get_or_init(|| EVENTCALENDAR.iter().map(|f| crate::console_i18n::asset_of(f.2.to_string())).collect());
    asset_response(&headers, &assets[i], EVENTCALENDAR[i].1, "Accept-Encoding")
}

/// Bageo's look on Beer CSS that the phone page and the console share (static/beer-ui.css).
const BEER_UI_CSS: &str = include_str!("../static/beer-ui.css");

/// `GET /calls/beer-ui.css`: [`BEER_UI_CSS`]. Public like the pages.
async fn beer_ui_css(headers: HeaderMap) -> Response {
    static ASSET: std::sync::OnceLock<crate::console_i18n::Asset> = std::sync::OnceLock::new();
    let asset = ASSET.get_or_init(|| crate::console_i18n::asset_of(BEER_UI_CSS.to_string()));
    asset_response(&headers, asset, "text/css; charset=utf-8", "Accept-Encoding")
}

fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').any(|p| p.trim().starts_with("gzip")))
        .unwrap_or(false)
}

#[derive(Deserialize)]
pub struct TokenQuery {
    pub token: Option<String>,
}

/// An `.ics` download: the console token, or the key a link outside the
/// console carries instead ([`crate::calendar::link_key`]).
#[derive(Deserialize)]
pub struct IcsQuery {
    pub token: Option<String>,
    pub k: Option<String>,
}

/// Who may download an `.ics`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IcsAccess {
    Open,
    /// A link's key that does not open this file (another file's, changed, or
    /// an older link's): answered like a file that is not there.
    BadKey,
    /// Neither the console token nor a key.
    NoAccess,
}

/// The console token opens it, or the key made for this one file (`what` =
/// its path under `/calls/api/`, [`crate::calendar::key_opens`]).
fn ics_access(token_ok: bool, k: Option<&str>, what: &str) -> IcsAccess {
    if token_ok {
        return IcsAccess::Open;
    }
    match k.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) if crate::calendar::key_opens(what, k) => IcsAccess::Open,
        Some(_) => IcsAccess::BadKey,
        None => IcsAccess::NoAccess,
    }
}

/// [`ics_access`] for a request; `None` when it may download the file, else
/// the answer (not found for a wrong key, nothing about the file).
fn ics_access_denied(settings: &Settings, headers: &HeaderMap, query: &IcsQuery, what: &str) -> Option<Response> {
    match ics_access(token_ok_parts(settings, headers, query.token.as_deref()), query.k.as_deref(), what) {
        IcsAccess::Open => None,
        IcsAccess::BadKey => Some(api_error(StatusCode::NOT_FOUND, "not_found", "not found")),
        IcsAccess::NoAccess => Some(unauthorized()),
    }
}

/// An event as an `.ics` file download.
fn ics_response(ics: String) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/calendar; charset=utf-8")
        .header(header::CONTENT_DISPOSITION, "attachment; filename=\"call-event.ics\"")
        .body(Body::from(ics))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Extends auth token with optional list filters (all additive / backward compatible).
/// Sorted newest-first (`sort=started_at_desc` in the JSON response).
#[derive(Deserialize)]
pub struct ListQuery {
    pub token: Option<String>,
    /// Exact status (`ended`, `blocked_spam`, `ringing`, ...).
    pub status: Option<String>,
    /// Substring match on device serial.
    pub serial: Option<String>,
    /// Substring match on caller_id.
    pub caller: Option<String>,
    /// Free-text: caller_id, serial, id, events, reply_contact, task transcript/summary.
    pub q: Option<String>,
    /// `true` / `false` - only rows with / without voicemail.
    pub has_voicemail: Option<bool>,
    /// `true` / `false` - only rows with / without a non-empty task transcript.
    pub has_transcript: Option<bool>,
    /// Page size. Omit for full list (legacy clients).
    pub limit: Option<usize>,
    /// Skip N matches (default 0).
    pub offset: Option<usize>,
}

impl ListQuery {
    fn as_token(&self) -> TokenQuery {
        TokenQuery {
            token: self.token.clone(),
        }
    }

    fn to_filter(&self) -> CallListFilter {
        CallListFilter {
            status: self.status.clone(),
            serial: self.serial.clone(),
            caller: self.caller.clone(),
            q: self.q.clone(),
            has_voicemail: self.has_voicemail,
            has_transcript: self.has_transcript,
            limit: self.limit.map(|n| n.min(500)),
            offset: self.offset,
        }
    }

    fn needs_transcript_index(&self) -> bool {
        self.has_transcript.is_some()
            || self
                .q
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
    }
}

/// call_id -> searchable text (transcript + summary; multi-task calls are merged).
pub(crate) async fn transcript_index(task_store: &TaskStore) -> HashMap<String, String> {
    // limit=0 -> all tasks (TaskStore newest-first).
    let tasks = task_store.list(0).await;
    let mut map: HashMap<String, String> = HashMap::new();
    for t in tasks {
        if t.call_id.is_empty() {
            continue;
        }
        let mut parts: Vec<&str> = Vec::new();
        let tx = t.transcript.trim();
        let sum = t.summary.trim();
        if !tx.is_empty() {
            parts.push(tx);
        }
        if !sum.is_empty() && sum != tx {
            parts.push(sum);
        }
        if parts.is_empty() {
            continue;
        }
        let chunk = parts.join("\n");
        map.entry(t.call_id)
            .and_modify(|existing| {
                if !existing.contains(&chunk) {
                    existing.push('\n');
                    existing.push_str(&chunk);
                }
            })
            .or_insert(chunk);
    }
    map
}

fn token_ok(settings: &Settings, headers: &HeaderMap, query: &TokenQuery) -> bool {
    token_ok_parts(settings, headers, query.token.as_deref())
}

/// The request carries the console token (query, bearer or `x-calls-token`)
/// or a console sign-in ([`crate::console_session`]), or none is set.
pub fn token_ok_parts(settings: &Settings, headers: &HeaderMap, query_token: Option<&str>) -> bool {
    if password_ok_parts(settings, headers, query_token) {
        return true;
    }
    let active = crate::settings_store::active_ui_token(&settings.calls_ui_token);
    crate::console_session::signed_in(headers, active.trim())
}

/// The request carries the console password itself (query, bearer or
/// `x-calls-token`), or none is set. A sign-in cookie does not count.
pub fn password_ok_parts(settings: &Settings, headers: &HeaderMap, query_token: Option<&str>) -> bool {
    let active = crate::settings_store::active_ui_token(&settings.calls_ui_token);
    let expected = active.trim();
    if expected.is_empty() {
        return true;
    }
    if query_token.is_some_and(|q| crate::mcp::same(q, expected)) {
        return true;
    }
    if let Some(auth) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        if let Some(rest) = auth.strip_prefix("Bearer ") {
            if crate::mcp::same(rest, expected) {
                return true;
            }
        }
    }
    if let Some(t) = headers.get("x-calls-token").and_then(|v| v.to_str().ok()) {
        if crate::mcp::same(t, expected) {
            return true;
        }
    }
    false
}

pub fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({"error": "unauthorized", "code": "unauthorized", "hint": "pass ?token= or Authorization: Bearer"})),
    )
        .into_response()
}

/// An error for the web console: `code` is what the page translates
/// (`err_<code>` in its dictionary); `error` keeps the agent's own words for
/// the tooltip and for scripts.
pub(crate) fn api_error(status: StatusCode, code: &str, error: impl Into<String>) -> Response {
    let error: String = error.into();
    (status, Json(json!({"ok": false, "code": code, "error": error}))).into_response()
}

/// A notification channel that failed: the code and the field at fault
/// ([`crate::notify::ChannelError`]), `send_failed` when it is not known.
fn channel_error_body(kind: &str, e: &anyhow::Error) -> Value {
    let (code, field) = crate::notify::channel_error(e)
        .map(|c| (c.code, c.field))
        .unwrap_or(("send_failed", ""));
    json!({"ok": false, "code": code, "field": field, "kind": kind, "error": format!("{e:#}")})
}

fn channel_error_response(status: StatusCode, kind: &str, e: &anyhow::Error) -> Response {
    (status, Json(channel_error_body(kind, e))).into_response()
}

pub(crate) fn task_id_safe(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn fulfill_err_response(e: anyhow::Error) -> Response {
    let msg = format!("{e:#}");
    let lower = msg.to_ascii_lowercase();
    if lower.contains("not found") {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"error": "task not found", "code": "task_not_found", "detail": msg})),
        )
            .into_response();
    }
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "fulfill_failed", format!("fulfill failed: {msg}"))
}

/// Headers that keep another site from showing a page in a frame.
pub(crate) fn no_framing(builder: axum::http::response::Builder) -> axum::http::response::Builder {
    builder
        .header("x-frame-options", "DENY")
        .header("content-security-policy", "frame-ancestors 'none'")
}

/// An embedded text (the page, a language file) with its ETag: a 304 when the
/// browser has it, else the gzip when it takes gzip.
pub(crate) fn asset_response(headers: &HeaderMap, asset: &crate::console_i18n::Asset, content_type: &'static str, vary: &'static str) -> Response {
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').any(|t| t.trim() == asset.etag))
        .unwrap_or(false);
    let builder = Response::builder()
        .header(header::ETAG, asset.etag.as_str())
        // Revalidate every load (cheap 304) so a rebuilt agent ships the new UI at once.
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::VARY, vary);
    let builder = if content_type.starts_with("text/html") { no_framing(builder) } else { builder };
    if not_modified {
        return builder
            .status(StatusCode::NOT_MODIFIED)
            .body(Body::empty())
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    let builder = builder.status(StatusCode::OK).header(header::CONTENT_TYPE, content_type);
    if accepts_gzip(headers) && !asset.gzip.is_empty() {
        return builder
            .header(header::CONTENT_ENCODING, "gzip")
            .body(Body::from(asset.gzip.clone()))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
    }
    builder
        .body(Body::from(asset.body.clone()))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `GET /calls/i18n/<code>.json`: one language of the console, for the page to
/// fetch when it is chosen. Public like the page.
async fn i18n_file(Path(file): Path<String>, headers: HeaderMap) -> Response {
    let Some(code) = file.strip_suffix(".json") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if let Some(asset) = crate::console_i18n::language_file(code) {
        return asset_response(&headers, &asset, "application/json; charset=utf-8", "Accept-Encoding");
    }
    // A language outside the nine, from the translations pack. Same headers.
    if let Some(body) = crate::locales_store::console_file(code) {
        let asset = crate::console_i18n::asset_of(body);
        return asset_response(&headers, &asset, "application/json; charset=utf-8", "Accept-Encoding");
    }
    StatusCode::NOT_FOUND.into_response()
}

/// The `sha256-…` source of every script in `page` that runs (a block of
/// `type="application/json"` data does not), in order.
fn script_hashes(page: &str) -> Vec<String> {
    use base64::Engine as _;
    use sha2::Digest as _;
    let mut out = Vec::new();
    let mut rest = page;
    while let Some(at) = rest.find("<script") {
        let after = &rest[at + "<script".len()..];
        let Some(open_end) = after.find('>') else { break };
        let attrs = &after[..open_end];
        let body_start = &after[open_end + 1..];
        let Some(close) = body_start.find("</script>") else { break };
        let body = &body_start[..close];
        if !attrs.to_ascii_lowercase().contains("application/json") {
            // The browser hashes the text after reading the page, where every
            // CR LF and lone CR is a LF (a checkout with CR LF line ends).
            let text = body.replace("\r\n", "\n").replace('\r', "\n");
            let digest = sha2::Sha256::digest(text.as_bytes());
            out.push(format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(digest)));
        }
        rest = &body_start[close + "</script>".len()..];
    }
    out
}

/// The console page's content security policy: only its own scripts run
/// (each by its hash, nothing else inline, nothing from elsewhere), it talks
/// only to this agent, and no other site may frame it. Styles may be inline
/// (the page sets them on its elements). A page that names EventCalendar may
/// also run that one file, fetched and put in the page as text.
pub(crate) fn console_csp(page: &str) -> String {
    let mut scripts = script_hashes(page);
    if page.contains("/vendor/eventcalendar/") {
        scripts.push(text_hash(EVENTCALENDAR[0].2));
    }
    format!(
        "default-src 'self'; script-src {}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; \
         media-src 'self' blob:; font-src 'self' data:; connect-src 'self'; object-src 'none'; base-uri 'none'; \
         form-action 'self'; frame-ancestors 'none'",
        scripts.join(" ")
    )
}

/// The `sha256-…` source of a script with exactly this text.
fn text_hash(text: &str) -> String {
    use base64::Engine as _;
    use sha2::Digest as _;
    format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(text.as_bytes())))
}

/// [`console_csp`] of a page that is the same every time (one per language page).
fn console_csp_cached(asset: &crate::console_i18n::Asset) -> String {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<String, String>>> = std::sync::OnceLock::new();
    let mut m = CACHE.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    m.entry(asset.etag.clone()).or_insert_with(|| console_csp(&asset.body)).clone()
}

/// `res` with the console's content security policy in place of the frame-only one.
fn with_csp(mut res: Response, csp: &str) -> Response {
    if let Ok(v) = axum::http::HeaderValue::from_str(csp) {
        res.headers_mut().insert("content-security-policy", v);
    }
    res
}

async fn ui(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    // The page itself holds nothing private and is served to anyone: it asks
    // for the console token when the API answers 401 (a link from a
    // notification has no token in it).
    // `CALLS_UI_FILE`: serve the page from disk on every request (working on the
    // page without rebuilding, or a page of your own).
    // The page comes with English and one more language: the address (?lang=),
    // else the language cookie, else the browser's languages decide which.
    let text_of = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    let code = crate::console_i18n::pick(query.as_deref(), text_of(header::COOKIE), text_of(header::ACCEPT_LANGUAGE));
    if let Ok(path) = std::env::var("CALLS_UI_FILE") {
        if !path.trim().is_empty() {
            return match tokio::fs::read(path.trim()).await {
                Ok(bytes) => {
                    let page = crate::console_i18n::render(&String::from_utf8_lossy(&bytes), code);
                    let csp = console_csp(&page);
                    let res = no_framing(Response::builder())
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                        .header(header::CACHE_CONTROL, "no-store")
                        .body(Body::from(page))
                        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
                    with_csp(res, &csp)
                }
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("CALLS_UI_FILE {}: {e}", path.trim()),
                )
                    .into_response(),
            };
        }
    }
    let asset = crate::console_i18n::page(code);
    // The language comes from the address, the cookie and the browser: all three vary the answer.
    let res = asset_response(&headers, &asset, "text/html; charset=utf-8", "Cookie, Accept-Language, Accept-Encoding");
    with_csp(res, &console_csp_cached(&asset))
}

async fn mobile_ui(headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    let text_of = |name: header::HeaderName| headers.get(name).and_then(|v| v.to_str().ok());
    let code = crate::console_i18n::pick(query.as_deref(), text_of(header::COOKIE), text_of(header::ACCEPT_LANGUAGE));
    if let Ok(path) = std::env::var("MOBILE_UI_FILE") {
        if !path.trim().is_empty() {
            return match tokio::fs::read(path.trim()).await {
                Ok(bytes) => {
                    let page = crate::console_i18n::render(&String::from_utf8_lossy(&bytes), code);
                    let csp = console_csp(&page);
                    let res = no_framing(Response::builder())
                        .status(StatusCode::OK)
                        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
                        .header(header::CACHE_CONTROL, "no-store")
                        .body(Body::from(page))
                        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
                    with_csp(res, &csp)
                }
                Err(e) => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("MOBILE_UI_FILE {}: {e}", path.trim()),
                )
                    .into_response(),
            };
        }
    }
    let asset = crate::console_i18n::mobile_page(code);
    // The same policy as the full console: only its own scripts run.
    let res = asset_response(&headers, &asset, "text/html; charset=utf-8", "Cookie, Accept-Language, Accept-Encoding");
    with_csp(res, &console_csp_cached(&asset))
}

async fn list(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    let filter = query.to_filter();
    // Transcript index only when `q` or `has_transcript` needs it (avoids task IO otherwise).
    let transcript_map = if query.needs_transcript_index() {
        Some(transcript_index(&state.task_store).await)
    } else {
        None
    };
    let page = state
        .store
        .list_filtered(&filter, transcript_map.as_ref())
        .await;
    // Tasks for just this page (newest task per call) so the UI never has to pull
    // the whole task list to badge rows.
    let tasks_by_call = {
        let want: std::collections::HashSet<&str> =
            page.calls.iter().map(|c| c.id.as_str()).collect();
        let mut out = serde_json::Map::new();
        if !want.is_empty() {
            for t in state.task_store.list(0).await {
                if want.contains(t.call_id.as_str()) && !out.contains_key(&t.call_id) {
                    out.insert(
                        t.call_id.clone(),
                        json!({"id": t.id, "status": t.status, "summary": t.summary}),
                    );
                }
            }
        }
        Value::Object(out)
    };
    // Names for the numbers that are contacts (the list shows them).
    let contacts_by_number = crate::contacts::names_for(&state.contacts, &page.calls);
    Json(json!({
        "ok": true,
        "note": "Default page player is /listen (system audio + caller, ducked). _remote = caller whole call; _tts = system only; _vm.wav = voicemail slice. Newer records are FLAC (.flac), older WAV; ?download=1 always gives WAV.",
        "sort": "started_at_desc",
        "calls": page.calls,
        "total": page.total,
        "limit": page.limit,
        "offset": page.offset,
        "tasks_by_call": tasks_by_call,
        "contacts_by_number": contacts_by_number,
    }))
    .into_response()
}

async fn stats(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let s = state.store.stats().await;
    Json(json!({
        "ok": true,
        "stats": {
            "total": s.total,
            "today": s.today,
            "voicemails": s.voicemails,
            "blocked": s.blocked,
        }
    }))
    .into_response()
}

/// Live in-progress calls (`ringing` / `active`) for the console indicator.
async fn live(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let mut calls = state.store.live_calls().await;
    // A judgement made during the call (the index copy can lag the first moment).
    for c in &mut calls {
        if let Some(j) = crate::live_feed::judgement(&c.id) {
            c.scam = Some(j);
        }
    }
    // `label` is the short tag to show now (empty when closed). Not a stored field.
    let calls_json: Vec<Value> = calls
        .iter()
        .map(|c| {
            let mut v = serde_json::to_value(c).unwrap_or_else(|_| json!({}));
            if let Some(obj) = v.as_object_mut() {
                obj.insert("label".into(), json!(crate::live_feed::shown_tag(&c.id)));
            }
            v
        })
        .collect();
    let contacts_by_number = crate::contacts::names_for(&state.contacts, &calls);
    let control_serials = state.control.connected_serials().await;
    Json(json!({
        "ok": true,
        "count": calls.len(),
        "calls": calls_json,
        "contacts_by_number": contacts_by_number,
        "control_idle_clients": control_serials.len(),
        "control_idle_serials": control_serials,
        // Connected phones switched to "normal phone": the page does not count them as
        // ready for calls.
        "normal_mode_serials": state.phones.normal_mode_serials(),
    }))
    .into_response()
}

/// Full call metadata JSON (export / deep link).
async fn call_get(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(mut rec) = state.store.get(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    if rec.status == "ringing" || rec.status == "active" {
        if let Some(j) = crate::live_feed::judgement(&rec.id) {
            rec.scam = Some(j);
        }
    }
    // Post-call summary + full dialogue (null until the summary task wrote it).
    // The copy masked for models stays on disk: the page shows the call as said.
    let notes = state.store.load_notes(&id).await.map(|mut n| {
        n.model_dialogue.clear();
        n.model_checked = false;
        n
    });
    // The filled-in Google Calendar form for the call's calendar suggestion
    // (kept for older pages), and every web calendar's form ("Add to calendar").
    let calendar_link = notes
        .as_ref()
        .and_then(|n| n.calendar.as_ref().map(|ev| ev.google_link(&n.summary)));
    // The caller's contact, when the number is one (else any matching blacklist prefix).
    let contact = state
        .contacts
        .lookup(&rec.caller_id, rec.sim_country.as_deref())
        .or_else(|| state.contacts.blacklisted(&rec.caller_id, rec.sim_country.as_deref()))
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "note": c.note,
                "kind": crate::contacts::sanitize_kind(&c.kind)
            })
        });
    let calendar_links = notes
        .as_ref()
        .and_then(|n| n.calendar.as_ref().map(|ev| ev.links(&n.summary)));
    // The judged kind of call in every language the page speaks (null when none was named).
    let scam_names = rec
        .scam
        .as_ref()
        .and_then(|j| crate::scam_db::typology(&j.typology))
        .map(|t| t.names.clone());
    Json(json!({
        "ok": true,
        "call": rec,
        "notes": notes,
        "calendar_link": calendar_link,
        "contact": contact,
        "calendar_links": calendar_links,
        "scam_names": scam_names,
    }))
    .into_response()
}
/// The body of `POST /api/call/{id}/scam-feedback`: `{"verdict": "scam" | "sales" | "safe"}`
/// (`not_scam` / `normal` = safe), optionally with the database's `typology`.
/// Err is the 400 answer's code.
pub fn parse_scam_feedback_body(body: &[u8]) -> Result<(&'static str, String), &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "bad_request")?;
    let verdict = v
        .get("verdict")
        .and_then(Value::as_str)
        .and_then(crate::calls::parse_scam_verdict)
        .ok_or("invalid_verdict")?;
    let typology = match v.get("typology") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(t)) if t.trim().is_empty() => String::new(),
        Some(Value::String(t)) => crate::scam_db::typology(t.trim()).ok_or("invalid_typology")?.id.clone(),
        Some(_) => return Err("invalid_typology"),
    };
    Ok((verdict, typology))
}

/// The owner's mark for a call: kept on the record, for the caller's number
/// (not a hidden one) in the number book — "safe" protects it like a contact,
/// "scam" / "sales" has its next calls looked at sooner — and in the feedback
/// log. Err: (status, code).
pub async fn apply_scam_feedback(
    store: &CallStore,
    book: &crate::scam_db::NumberBook,
    id: &str,
    verdict: &str,
    typology: &str,
) -> Result<Value, (StatusCode, &'static str)> {
    let Some(before) = store.get(id).await else {
        return Err((StatusCode::NOT_FOUND, "not_found"));
    };
    let typology = if typology.is_empty() && verdict != "safe" {
        before.scam.as_ref().map(|j| j.typology.clone()).unwrap_or_default()
    } else {
        typology.to_string()
    };
    let rec = store.set_scam_feedback(id, verdict).await.ok_or((StatusCode::NOT_FOUND, "not_found"))?;
    // The SIM's country the record kept places a local number; without it the
    // number is remembered by its digits.
    let key = crate::scam_db::number_key(&rec.caller_id, rec.sim_country.as_deref());
    let entry = key.as_deref().map(|k| book.mark_owner(k, verdict, &typology));
    book.log_feedback(&json!({
        "at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "call_id": rec.id,
        "number": key,
        "verdict": verdict,
        "typology": typology,
        "judged": rec.scam,
        "events": rec.events,
    }));
    info!(
        "scam feedback call_id={id} verdict={verdict} typology={typology} number_remembered={} judged={:?}",
        entry.is_some(),
        rec.scam.as_ref().map(|j| (j.kind.as_str(), j.typology.as_str()))
    );
    Ok(json!({"ok": true, "call": rec, "number": entry}))
}

/// `POST /api/call/{id}/scam-feedback`: "this call was a scam / sales call" or "it was not".
async fn call_scam_feedback(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // JSON only: other web pages cannot mark numbers from a browser on the network.
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    // One request reads one snapshot of the scam data, taken here.
    match scam_feedback_with(crate::call_snap::for_this_call(), &state.store, crate::scam_db::numbers(), &id, &body).await {
        Ok(v) => Json(v).into_response(),
        Err((StatusCode::BAD_REQUEST, code)) => {
            api_error(StatusCode::BAD_REQUEST, code, "the body must be {\"verdict\": \"scam\" | \"sales\" | \"safe\"} with an optional known \"typology\"")
        }
        Err((status, code)) => api_error(status, code, "call not found"),
    }
}

/// The owner's mark of `body` for call `id` ([parse_scam_feedback_body],
/// [apply_scam_feedback]), reading the scam data of `snap` throughout.
/// Err: (status, code); 400 for a body that does not read.
async fn scam_feedback_with(
    snap: std::sync::Arc<crate::call_snap::CallSnap>,
    store: &CallStore,
    book: &crate::scam_db::NumberBook,
    id: &str,
    body: &[u8],
) -> Result<Value, (StatusCode, &'static str)> {
    crate::call_snap::scope(snap, async move {
        let (verdict, typology) = parse_scam_feedback_body(body).map_err(|code| (StatusCode::BAD_REQUEST, code))?;
        apply_scam_feedback(store, book, id, verdict, &typology).await
    })
    .await
}


/// `GET /api/call/{id}/live`: what has been said so far on a call going on now
/// (`dialogue`, labelled lines as the record has them) and the owner's language,
/// for the page to show it as it is said. 404 `not_live` once the call is over.
async fn call_live(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(rec) = state.store.live_calls().await.into_iter().find(|c| c.id == id) else {
        return api_error(StatusCode::NOT_FOUND, "not_live", "this call is not going on now");
    };
    let dialogue = crate::live_text::words(&rec.serial, &rec.started_at).unwrap_or_default();
    // `tag` is extra: empty, or scam / sales / stall_list. Older pages ignore it.
    Json(json!({
        "live": true,
        "status": rec.status,
        "dialogue": dialogue,
        "lang": crate::locale::notify_lang().code(),
        "tag": crate::live_feed::tag_code(&rec.id),
        "label": crate::live_feed::shown_tag(&rec.id),
    }))
    .into_response()
}

/// Body of `POST /api/call/{id}/label-dismiss`: `{"tag":"scam"|"sales"|"stall_list"}`.
fn parse_label_dismiss(body: &[u8]) -> Result<&'static str, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "bad_request")?;
    match v.get("tag").and_then(Value::as_str) {
        Some("scam") => Ok("scam"),
        Some("sales") => Ok("sales"),
        Some("stall_list") => Ok("stall_list"),
        _ => Err("invalid_tag"),
    }
}

/// `POST /api/call/{id}/label-dismiss`: close this call's short label. Scam
/// shows once more if a softer label was closed. The phone is told at once.
async fn call_label_dismiss(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let tag = match parse_label_dismiss(&body) {
        Ok(t) => t,
        Err(code) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                code,
                "the body must be {\"tag\": \"scam\" | \"sales\" | \"stall_list\"}",
            );
        }
    };
    if !crate::live_feed::dismiss(&id, tag) {
        return api_error(StatusCode::NOT_FOUND, "not_live", "this call has no label now");
    }
    if let Some(j) = crate::live_feed::judgement(&id) {
        if let Some(rec) = state.store.get(&id).await {
            if !rec.serial.is_empty() {
                let n = crate::live_feed::notice(&id, &j);
                let _ = crate::call_flow::run_end::send_call_verdict(&state.control, &rec.serial, &n).await;
            }
        }
    }
    Json(json!({ "ok": true, "label": crate::live_feed::shown_tag(&id) })).into_response()
}


/// `POST /api/call/{id}/live/translate` `{"lines":[{"i","text"}]}`: lines of a call
/// going on now that the phone could not translate, translated by the summary's
/// service into the owner's language (one request; lines already in it are left
/// out). An errand's call is not sent (plan §14.0): 409 `errand_no_service`,
/// the phone shows its lines as said. Answers `{"lines":[{"i","text"}]}`; 503
/// `translate_unavailable`.
async fn call_live_translate(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Ok(parsed) = serde_json::from_slice::<TranslateBody>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_body", "the body must be {\"lines\": [{\"i\": 0, \"text\": \"…\"}]}");
    };
    let Some(live) = state.store.live_calls().await.into_iter().find(|c| c.id == id) else {
        return api_error(StatusCode::NOT_FOUND, "not_live", "this call is not going on now");
    };
    // An errand's call from its start: marked so once its session takes the
    // script, and before that the call the phone dials for an errand. Its
    // errand may be cancelled or deleted meanwhile (plan §14.0).
    let errand_record = crate::errands::is_errand_record(&live.events)
        || state.store.errand_live(&id)
        || crate::appointments::outgoing_call_on(&live.serial, &live.caller_id).is_some_and(|c| c.errand);
    // One numbered line each, as a record's dialogue reads (at most 20 a time).
    let asked: Vec<(usize, String)> = parsed
        .lines
        .into_iter()
        .take(20)
        .map(|l| (l.i, l.text.trim().chars().take(TRANSLATED_LINE_MAX).collect::<String>()))
        .filter(|(_, t)| !t.is_empty() && !t.contains('\n'))
        .collect();
    if asked.is_empty() {
        return Json(json!({ "lines": [] })).into_response();
    }
    if crate::errands::errand_call(&state.errands, &id, errand_record) {
        return errand_no_service();
    }
    let dialogue = asked.iter().map(|(_, t)| format!("對方：{t}")).collect::<Vec<_>>().join("\n");
    let eff = state.settings_store.snapshot().effective(&state.settings);
    let owner = crate::locale::notify_lang();
    let got = crate::summary::translate_dialogue_live(&state.http, &eff, &dialogue, owner).await;
    let lines: Vec<Value> = got
        .into_iter()
        .enumerate()
        .filter_map(|(k, t)| Some(json!({ "i": asked.get(k)?.0, "text": t? })))
        .collect();
    if lines.is_empty() && !crate::summary::lines_to_translate(&dialogue, owner).is_empty() {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "translate_unavailable", "the summary service did not translate");
    }
    Json(json!({ "lines": lines })).into_response()
}

/// A line the phone translated (`POST /api/call/{id}/translate`).
#[derive(Deserialize)]
struct TranslatedLine {
    i: usize,
    text: String,
}

#[derive(Deserialize, Default)]
struct TranslateBody {
    /// The phone's own translations; none = ask the summary's service.
    #[serde(default)]
    lines: Vec<TranslatedLine>,
}

/// Most characters kept of one translated line.
const TRANSLATED_LINE_MAX: usize = 2000;

/// The lines of a call's dialogue said in another language than the owner's,
/// as the record numbers them (what the page offers to translate).
fn untranslated_lines(notes: &crate::calls::CallNotes, owner: crate::locale::Lang) -> Vec<(usize, String)> {
    crate::summary::lines_to_translate(&notes.dialogue, owner)
        .into_iter()
        .filter(|(i, _)| notes.dialogue_translations.get(*i).is_none_or(|t| t.is_none()))
        .collect()
}

/// The translations a record keeps after adding `found`: one entry per dialogue
/// line, the ones it had kept; empty when there is none.
fn merged_translations(notes: &crate::calls::CallNotes, found: &[(usize, String)]) -> Vec<Option<String>> {
    let lines = notes.dialogue.lines().count();
    let mut v: Vec<Option<String>> = (0..lines).map(|i| notes.dialogue_translations.get(i).cloned().flatten()).collect();
    for (i, t) in found {
        if let Some(slot) = v.get_mut(*i) {
            *slot = Some(t.clone());
        }
    }
    if v.iter().all(Option::is_none) {
        Vec::new()
    } else {
        v
    }
}

/// `GET /api/call/{id}/translate`: the owner's language and the dialogue lines
/// still to translate into it (`[{"i", "text"}]`; empty: nothing to do).
async fn call_translate_get(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(notes) = state.store.load_notes(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "no dialogue for this call");
    };
    let owner = crate::locale::notify_lang();
    let lines: Vec<Value> = untranslated_lines(&notes, owner).into_iter().map(|(i, text)| json!({ "i": i, "text": text })).collect();
    Json(json!({ "lang": owner.code(), "lines": lines })).into_response()
}

/// `POST /api/call/{id}/translate`: translate the dialogue lines still in another
/// language and keep them in the record. `{"lines":[{"i","text"}]}`: the phone
/// translated them on the device (only lines still to translate are taken, put in
/// the owner's script and names); `{}`: the summary's service translates them.
/// An errand's call is not sent to the summary's service (409
/// `errand_no_service`, plan §14.0); the phone's own translations of it are
/// kept. GET does not send anything to a model. Answers the record's
/// translations, or 503 `translate_unavailable`.
async fn call_translate(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let parsed: TranslateBody = if body.iter().all(u8::is_ascii_whitespace) {
        TranslateBody::default()
    } else {
        match serde_json::from_slice(&body) {
            Ok(b) => b,
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "bad_body", "the body must be {} or {\"lines\": [{\"i\": 0, \"text\": \"…\"}]}"),
        }
    };
    let Some(notes) = state.store.load_notes(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "no dialogue for this call");
    };
    let owner = crate::locale::notify_lang();
    let wanted = untranslated_lines(&notes, owner);
    if wanted.is_empty() {
        return Json(json!({ "ok": true, "source": "none", "dialogue_translations": notes.dialogue_translations })).into_response();
    }
    let (found, source): (Vec<(usize, String)>, &str) = if parsed.lines.is_empty() {
        // An errand's call is not sent to a translation service (plan §14.0):
        // the phone translates it itself, or the owner reads it as said.
        // A masked copy is kept only for an errand's call.
        let errand_record = notes.model_checked
            || !notes.model_dialogue.is_empty()
            || state.store.errand_live(&id)
            || state.store.get(&id).await.is_some_and(|r| crate::errands::is_errand_record(&r.events));
        if crate::errands::errand_call(&state.errands, &id, errand_record) {
            return errand_no_service();
        }
        let eff = state.settings_store.snapshot().effective(&state.settings);
        let all = crate::summary::translate_dialogue(&state.http, &eff, &notes.dialogue, owner).await;
        let want: std::collections::HashSet<usize> = wanted.iter().map(|(i, _)| *i).collect();
        let found = all.into_iter().enumerate().filter_map(|(i, t)| t.filter(|_| want.contains(&i)).map(|t| (i, t))).collect();
        (found, "service")
    } else {
        let mut want: std::collections::HashSet<usize> = wanted.iter().map(|(i, _)| *i).collect();
        let found = parsed
            .lines
            .into_iter()
            .filter(|l| want.remove(&l.i))
            .filter_map(|l| {
                let t: String = l.text.trim().chars().take(TRANSLATED_LINE_MAX).collect();
                (!t.is_empty()).then(|| (l.i, crate::locale::fix_names(&crate::locale::for_owner_in(owner, &t))))
            })
            .collect();
        (found, "device")
    };
    if found.is_empty() {
        return api_error(StatusCode::SERVICE_UNAVAILABLE, "translate_unavailable", "nothing could be translated");
    }
    let dialogue = notes.dialogue.clone();
    let mut kept = Vec::new();
    let saved = state
        .store
        .update_notes(&id, |n| {
            // The dialogue changed meanwhile: the line numbers no longer fit.
            if n.dialogue != dialogue {
                return false;
            }
            kept = merged_translations(n, &found);
            n.dialogue_translations = kept.clone();
            true
        })
        .await;
    match saved {
        Ok(true) => {
            info!("call {id} dialogue translated on demand source={source} lines={}", found.len());
            Json(json!({ "ok": true, "source": source, "dialogue_translations": kept })).into_response()
        }
        Ok(false) => api_error(StatusCode::CONFLICT, "changed", "the dialogue changed; open the call again"),
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "save_failed", format!("{e:#}")),
    }
}


/// `DELETE /api/call/{id}`: remove a single finished call record, its WAV
/// files, `_notes.json`, and any associated task records.
async fn call_delete(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if let Some(refused) = delete_password_refused(&state.settings, &headers, query.token.as_deref(), &ext) {
        return refused;
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    match state.store.delete_call(&id).await {
        Ok(true) => {
            let mut ids = std::collections::HashSet::with_capacity(1);
            ids.insert(id.clone());
            let tasks_deleted = state.task_store.delete_by_call_ids(&ids).await;
            Json(json!({"ok": true, "id": id, "tasks_deleted": tasks_deleted})).into_response()
        }
        Ok(false) => api_error(StatusCode::NOT_FOUND, "not_found", "call not found"),
        Err("call_in_progress") => api_error(
            StatusCode::CONFLICT,
            "call_in_progress",
            "cannot delete a call while it is in progress",
        ),
        Err(code) => api_error(StatusCode::BAD_REQUEST, code, "cannot delete call"),
    }
}

/// `POST /api/calls/clear`: remove all finished call records, their WAV files,
/// `_notes.json`, and associated task records (preserving any live call).
async fn calls_clear(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if let Some(refused) = delete_password_refused(&state.settings, &headers, query.token.as_deref(), &ext) {
        return refused;
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let (deleted, ids) = state.store.delete_all_finished().await;
    let tasks_deleted = state.task_store.delete_by_call_ids(&ids).await;
    Json(json!({"ok": true, "deleted": deleted, "tasks_deleted": tasks_deleted})).into_response()
}


/// The call's calendar suggestion as an `.ics` file (any calendar app opens it;
/// iPhone Safari offers to add it to Apple Calendar).
async fn call_event_ics(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<IcsQuery>,
    Path(id): Path<String>,
) -> Response {
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    if let Some(denied) = ics_access_denied(&state.settings, &headers, &query, &format!("call/{id}")) {
        return denied;
    }
    let Some(notes) = state.store.load_notes(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    let Some(event) = notes.calendar else {
        return api_error(StatusCode::NOT_FOUND, "no_calendar", "this call has no calendar suggestion");
    };
    ics_response(event.ics(&id, &notes.summary, chrono::Utc::now().naive_utc()))
}

/// An appointment task's event as an `.ics` file: "Add to calendar" for
/// Apple Calendar or another app, also from a notification or a Telegram reply.
async fn task_event_ics(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<IcsQuery>,
    Path(id): Path<String>,
) -> Response {
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid task id");
    }
    if let Some(denied) = ics_access_denied(&state.settings, &headers, &query, &format!("tasks/{id}")) {
        return denied;
    }
    let Some((task, appt)) = state
        .task_store
        .get(&id)
        .await
        .and_then(|t| t.appointment.clone().map(|a| (t, a)))
    else {
        return api_error(StatusCode::NOT_FOUND, "no_calendar", "this task has no appointment");
    };
    let details = crate::appointments::event_description(&task.caller_id, &appt);
    ics_response(appt.calendar_event().ics(&id, &details, chrono::Utc::now().naive_utc()))
}

/// One task for the web console: as stored, and for an appointment the web
/// calendars' forms (`calendar_links`) and how its answer can reach the caller
/// (`reply`: `{sms, call, default}`, [`crate::appointments::default_reply`]).
/// Also the phone its text goes out from (`sms_route`,
/// [`crate::appointments::task_json`]).
fn task_json(task: &crate::tasks::TaskRecord, rt: &crate::settings_store::RuntimeSettings) -> Value {
    let mut v = crate::appointments::task_json(rt, task);
    if let (Some(appt), Some(o)) = (task.appointment.as_ref(), v.as_object_mut()) {
        use crate::appointments as ap;
        let details = ap::event_description(&task.caller_id, appt);
        o.insert("calendar_links".into(), json!(appt.calendar_event().links(&details)));
        let region = appt
            .sim_country
            .clone()
            .or_else(|| crate::phone_region::last_sim(&task.serial));
        let opts = ap::reply_options(rt, &task.caller_id, region.as_deref());
        o.insert(
            "reply".into(),
            json!({ "sms": opts.sms, "call": opts.call, "default": ap::default_reply(&rt.appointment_reply, opts).as_str() }),
        );
        // The caller as the owner saved them (the to-do list shows the name).
        if let Some(c) = crate::contacts::lookup(&task.caller_id, region.as_deref()) {
            o.insert("contact_name".into(), json!(c.name));
        }
    }
    v
}

/// The body of a decision (`POST /api/tasks/{id}/confirm|ignore`): empty, `{}`
/// or `{"reply": "sms" | "call" | "none"}`, how the caller of an appointment is
/// told (none given: the default). Err: not that shape (`bad_request`).
pub fn parse_decision_body(body: &[u8]) -> Result<Option<crate::appointments::Reply>, &'static str> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let v: Value = serde_json::from_slice(body).map_err(|_| "bad_request")?;
    let obj = v.as_object().ok_or("bad_request")?;
    match obj.get("reply") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => crate::appointments::Reply::parse(s).map(Some).ok_or("bad_request"),
        Some(_) => Err("bad_request"),
    }
}

/// The body of a change on the bookings page ([`parse_change_body`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangeBody {
    /// [`parse_decision_body`].
    pub reply: Option<crate::appointments::Reply>,
    /// Go on although the time is taken.
    pub force: bool,
    /// The new time (`move`).
    pub start: String,
    /// How to tell the caller (`notify`).
    pub way: Option<crate::appointments::Reply>,
}

/// `{"reply"?, "force"?, "start"?, "way"?}`; empty is `{}`. Err: a field of
/// another type or an unknown way (`bad_request`).
pub fn parse_change_body(body: &[u8]) -> Result<ChangeBody, &'static str> {
    let reply = parse_decision_body(body)?;
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(ChangeBody::default());
    }
    let v: Value = serde_json::from_slice(body).map_err(|_| "bad_request")?;
    let force = match &v["force"] {
        Value::Null => false,
        Value::Bool(force) => *force,
        _ => return Err("bad_request"),
    };
    let start = match &v["start"] {
        Value::Null => String::new(),
        Value::String(start) => start.trim().to_string(),
        _ => return Err("bad_request"),
    };
    let way = match &v["way"] {
        Value::Null => None,
        Value::String(way) => Some(crate::appointments::Reply::parse(way).ok_or("bad_request")?),
        _ => return Err("bad_request"),
    };
    Ok(ChangeBody { reply, force, start, way })
}

/// CSV export of the filtered call list (same query params as `/api/list`).
/// Ignores UI pagination: returns up to 2000 matching rows (newest first).
async fn export_csv(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<ListQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    let mut filter = query.to_filter();
    filter.offset = Some(0);
    filter.limit = Some(query.limit.map(|n| n.min(2000)).unwrap_or(2000));
    let transcript_map = if query.needs_transcript_index() {
        Some(transcript_index(&state.task_store).await)
    } else {
        None
    };
    let page = state
        .store
        .list_filtered(&filter, transcript_map.as_ref())
        .await;
    let mut out = String::with_capacity(256 + page.calls.len() * 160);
    out.push_str(
        "id,started_at,ended_at,serial,caller_id,duration_ms,status,voicemail,vm_duration_ms,reply_method,reply_contact,contact_verified,audio,remote,uplink_bytes\n",
    );
    for c in &page.calls {
        out.push_str(&csv_row(&[
            &c.id,
            &c.started_at,
            c.ended_at.as_deref().unwrap_or(""),
            &c.serial,
            &c.caller_id,
            &c.duration_ms.to_string(),
            &c.status,
            if c.voicemail_path.is_some() { "1" } else { "0" },
            &c.vm_duration_ms.to_string(),
            c.reply_method.as_deref().unwrap_or(""),
            c.reply_contact.as_deref().unwrap_or(""),
            if c.contact_verified { "1" } else { "0" },
            if c.audio_path.is_some() { "1" } else { "0" },
            if c.remote_audio_path.is_some() {
                "1"
            } else {
                "0"
            },
            &c.uplink_bytes.to_string(),
        ]));
    }
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/csv; charset=utf-8")
        .header(
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"calls-export.csv\"",
        )
        .header(header::CACHE_CONTROL, "private, no-store")
        .header("X-Calls-Export-Total", page.total.to_string())
        .header("X-Calls-Export-Rows", page.calls.len().to_string())
        .body(Body::from(out))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

fn csv_row(fields: &[&str]) -> String {
    let mut line = String::new();
    for (i, f) in fields.iter().enumerate() {
        if i > 0 {
            line.push(',');
        }
        line.push_str(&csv_escape(f));
    }
    line.push('\n');
    line
}

fn csv_escape(s: &str) -> String {
    // A cell a spreadsheet would read as a formula (= + - @, or a tab / CR in
    // front) gets a leading apostrophe: it shows as text, never runs.
    let guarded;
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        guarded = format!("'{s}");
        guarded.as_str()
    } else {
        s
    };
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') || s.contains('\t') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// A request that came through a reverse proxy on this machine (nginx, Caddy,
/// a tunnel): it says so in one of these headers. Such a request is not this
/// machine's own, even when it reaches the agent from 127.0.0.1.
pub fn came_through_proxy(headers: &HeaderMap) -> bool {
    ["x-forwarded-for", "forwarded", "x-real-ip", "cf-connecting-ip", "x-forwarded-host", "true-client-ip"]
        .iter()
        .any(|h| headers.contains_key(*h))
}

/// Redirects an outgoing request may follow: at most 10, and only on the same
/// host and port (http may turn into https, never back). Keys sent in headers
/// (`x-goog-api-key`, `Access-Token`, bot tokens) then never reach another
/// server that a redirect points at.
pub fn same_host_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        let ok = attempt.previous().first().is_some_and(|first| redirect_stays(first, attempt.url()));
        if ok {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

fn redirect_stays(from: &reqwest::Url, to: &reqwest::Url) -> bool {
    let scheme_ok = from.scheme() == to.scheme() || (from.scheme() == "http" && to.scheme() == "https");
    let port = |u: &reqwest::Url| match (u.port(), u.scheme()) {
        (Some(p), _) => Some(p),
        // http → https on the default ports counts as the same place.
        (None, "http") | (None, "https") => None,
        (None, _) => u.port_or_known_default(),
    };
    scheme_ok
        && from.host_str().is_some_and(|h| to.host_str().is_some_and(|t| t.eq_ignore_ascii_case(h)))
        && port(from) == port(to)
}

/// An HTTP client for requests that carry a key: [`same_host_redirects`].
pub fn keyed_http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(same_host_redirects())
        .build()
        .unwrap_or_default()
}

#[derive(Deserialize)]
struct AudioQuery {
    pub token: Option<String>,
    pub download: Option<String>,
}

impl AudioQuery {
    fn as_token(&self) -> TokenQuery {
        TokenQuery {
            token: self.token.clone(),
        }
    }

    fn wants_download(&self) -> bool {
        matches!(
            self.download.as_deref().map(str::trim),
            Some("1" | "true" | "yes")
        )
    }
}

fn attach_download(mut resp: Response, wants_download: bool, filename: &str) -> Response {
    if wants_download && (resp.status() == StatusCode::OK || resp.status() == StatusCode::PARTIAL_CONTENT) {
        if let Ok(val) = header::HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
            resp.headers_mut().insert(header::CONTENT_DISPOSITION, val);
        }
    }
    resp
}

async fn audio(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<AudioQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(rec) = state.store.get(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    let Some(rel) = rec.audio_path.as_deref() else {
        return api_error(StatusCode::NOT_FOUND, "no_audio", "no audio");
    };
    let resp = stream_audio(&state.store, rel, &headers, query.wants_download()).await;
    attach_download(resp, query.wants_download(), &format!("call-{id}.wav"))
}

/// Page-listen audio. A FLAC record's listen mix was made when the call ended, from
/// the same tracks: served as it is. An older WAV record's is rebuilt from its
/// caller and AI tracks (works for old additive files).
async fn audio_listen(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<AudioQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(rec) = state.store.get(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    if is_flac_record(&rec) {
        let Some(rel) = rec.audio_path.as_deref().or(rec.remote_audio_path.as_deref()).or(rec.tts_audio_path.as_deref()) else {
            return api_error(StatusCode::NOT_FOUND, "no_audio", "no listen audio");
        };
        let resp = stream_audio(&state.store, rel, &headers, query.wants_download()).await;
        return attach_download(resp, query.wants_download(), &format!("call-{id}.wav"));
    }
    let store = state.store.clone();
    let built = tokio::task::spawn_blocking(move || store.listen_wav_cached(&rec))
        .await
        .ok()
        .flatten();
    match built {
        Some(bytes) => attach_download(
            ranged_response(&headers, bytes),
            query.wants_download(),
            &format!("call-{id}.wav"),
        ),
        None => api_error(StatusCode::NOT_FOUND, "no_audio", "no listen audio"),
    }
}

/// Parse a single `Range: bytes=a-b` header against `len`. `None` = no/invalid range.
fn parse_range(headers: &HeaderMap, len: u64) -> Option<(u64, u64)> {
    let v = headers.get(header::RANGE)?.to_str().ok()?.trim();
    let spec = v.strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e = if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) };
        (s, e)
    };
    (start <= end && start < len).then_some((start, end))
}

/// Serve in-memory WAV bytes with `Accept-Ranges` / 206 support so browser
/// seeking works (Safari/iOS require it).
fn ranged_response(headers: &HeaderMap, bytes: bytes::Bytes) -> Response {
    let len = bytes.len() as u64;
    let base = Response::builder()
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, max-age=300");
    let resp = match parse_range(headers, len) {
        Some((s, e)) => base
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{len}"))
            .header(header::CONTENT_LENGTH, (e - s + 1).to_string())
            .body(Body::from(bytes.slice(s as usize..=e as usize))),
        None if headers.contains_key(header::RANGE) && len > 0 => base
            .status(StatusCode::RANGE_NOT_SATISFIABLE)
            .header(header::CONTENT_RANGE, format!("bytes */{len}"))
            .body(Body::empty()),
        None => base
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, len.to_string())
            .body(Body::from(bytes)),
    };
    resp.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// System-only WAV (`<id>_tts.wav`) - greeting / AI / goodbye playout.
async fn audio_tts(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<AudioQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(rec) = state.store.get(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    let Some(rel) = rec.tts_audio_path.as_deref() else {
        return api_error(StatusCode::NOT_FOUND, "no_audio", "no tts audio");
    };
    let resp = stream_audio(&state.store, rel, &headers, query.wants_download()).await;
    attach_download(resp, query.wants_download(), &format!("call-{id}-ai.wav"))
}

/// Message-only voicemail WAV (`<id>_vm.wav`), mirrors the full-call handler.
async fn audio_vm(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<AudioQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(rec) = state.store.get(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    let Some(rel) = rec.voicemail_path.as_deref() else {
        return api_error(StatusCode::NOT_FOUND, "no_audio", "no voicemail");
    };
    let resp = stream_audio(&state.store, rel, &headers, query.wants_download()).await;
    attach_download(resp, query.wants_download(), &format!("call-{id}-voicemail.wav"))
}

/// Whole-call remote/caller uplink WAV (`<id>_remote.wav`) - greeting/AI/VM/goodbye.
async fn audio_remote(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<AudioQuery>,
    Path(id): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query.as_token()) {
        return unauthorized();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid call id");
    }
    let Some(rec) = state.store.get(&id).await else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "not found");
    };
    let Some(rel) = rec.remote_audio_path.clone() else {
        return api_error(StatusCode::NOT_FOUND, "no_audio", "no remote audio");
    };
    // A FLAC record's caller track was cleaned when the call ended.
    if is_flac_record(&rec) {
        let resp = stream_audio(&state.store, &rel, &headers, query.wants_download()).await;
        return attach_download(resp, query.wants_download(), &format!("call-{id}-caller.wav"));
    }
    // Echo-cleaned (old recordings still hold raw inject echo on disk).
    let store = state.store.clone();
    match tokio::task::spawn_blocking(move || store.remote_clean_cached(&rec))
        .await
        .ok()
        .flatten()
    {
        Some(bytes) => attach_download(
            ranged_response(&headers, bytes),
            query.wants_download(),
            &format!("call-{id}-caller.wav"),
        ),
        None => api_error(StatusCode::NOT_FOUND, "open_failed", "open failed"),
    }
}

#[derive(Deserialize)]
pub struct PreviewQuery {
    pub token: Option<String>,
    /// A Gemini voice, or `none` for the room alone. Empty = the saved setting.
    pub voice: Option<String>,
    /// `off`, a built-in kind (`office` / `home` / …) or an uploaded bed
    /// (`user-<id>`). Empty = the saved setting.
    pub ambience: Option<String>,
    /// 1 low / 2 medium / 3 high. Empty = the saved setting.
    pub level: Option<u32>,
    /// The owner pressed the button that makes what is not there yet, with
    /// their own Gemini key. Without it nothing is asked of Gemini.
    #[serde(default, deserialize_with = "query_flag")]
    pub make: Option<bool>,
    /// `reject`: the blocked-number announcement in `voice`.
    pub clip: Option<String>,
    /// The announcement's own words as typed (saved or not); absent = the
    /// saved setting, empty = the language's own sentence.
    pub text: Option<String>,
    /// Language of the lines (`ja`, `zh-TW`, …). Empty = the saved setting.
    pub lang: Option<String>,
}

/// A yes/no in a query string: `true`/`1` (pages cached before the console
/// sent `true` sent `1`), `false`/`0`; empty is left unsaid.
fn query_flag<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    let raw = Option::<String>::deserialize(d)?;
    match raw.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(s) if s.eq_ignore_ascii_case("true") || s == "1" => Ok(Some(true)),
        Some(s) if s.eq_ignore_ascii_case("false") || s == "0" => Ok(Some(false)),
        Some(s) => Err(serde::de::Error::custom(format!("{s} is not true, false, 1 or 0"))),
    }
}

/// Nothing to play yet: the settings page shows the button that makes it.
fn not_made() -> Response {
    api_error(StatusCode::CONFLICT, "not_made", "this preview is not made yet")
}

/// Making needs the owner's Gemini key.
fn no_key() -> Response {
    api_error(StatusCode::BAD_REQUEST, "no_key", "the Gemini key is not set")
}

/// The opening preview's language: the form's code when one was sent, else the
/// saved setting. A code this Bageo does not know is refused, not read as English.
fn opening_preview_lang(raw: Option<&str>, saved: crate::locale::Lang) -> Result<crate::locale::Lang, Response> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(saved),
        Some(l) => crate::locale::Lang::parse_any(l).ok_or_else(|| api_error(StatusCode::BAD_REQUEST, "bad_language", "unknown language")),
    }
}

/// Preview for the settings page: a few phone lines in `voice` with `ambience` at
/// `level` under them, as a caller hears it (form values, saved or not). What
/// was made before or came with the program plays at once; anything else is
/// [not_made] until the owner asks for it (`make`), then made once with their
/// Gemini key and kept.
async fn preview(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(q): Query<PreviewQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &TokenQuery { token: q.token.clone() }) {
        return unauthorized();
    }
    preview_answer(&state, &headers, q).await
}

/// [preview] once the request is let in.
async fn preview_answer(state: &CallsState, headers: &HeaderMap, q: PreviewQuery) -> Response {
    let rt = state.settings_store.snapshot();
    let pick = |v: &Option<String>, saved: &str| {
        let v = v.as_deref().unwrap_or("").trim();
        if v.is_empty() { saved.trim().to_string() } else { v.to_string() }
    };
    let is_reject = q.clip.as_deref() == Some("reject");
    let is_opening = q.clip.as_deref() == Some("opening");
    let saved_voice = if is_reject { crate::voice_preview::reject_voice(&rt) } else { rt.gemini_voice_name.as_str() };
    let mut voice = pick(&q.voice, saved_voice);
    if voice.is_empty() {
        voice = crate::gemini_live::default_voice_name().to_string();
    }
    let lang = match q.lang.as_deref().map(str::trim) {
        Some(l) if !l.is_empty() => crate::locale::Lang::parse(l),
        _ => rt.lang(),
    };
    let kind = pick(&q.ambience, &rt.ambience_kind);
    let level = q.level.unwrap_or(rt.ambience_level).clamp(1, 3);
    if voice != "none" && !crate::voice_preview::valid_voice(&voice) {
        return api_error(StatusCode::BAD_REQUEST, "unknown_voice", format!("unknown voice {voice}"));
    }
    let make = q.make.unwrap_or(false);
    // The main key, then the backup keys: on at once to the next when one
    // reaches its limit or is refused. None of them shows in an error.
    let keys = rt.gemini_keys();
    let key_missing = keys.is_empty();
    let unkeyed = |e: &anyhow::Error| keys.iter().fold(format!("{e:#}"), |t, k| t.replace(k.as_str(), "***"));
    if is_opening && voice != "none" {
        // The owner's own first line, in the language on the form. Said the
        // way a person answering would, and kept in its own file: the reject
        // announcement's recording is not reused.
        let lang = match opening_preview_lang(q.lang.as_deref(), rt.lang()) {
            Ok(l) => l,
            Err(r) => return r,
        };
        let sr = state.settings.sample_rate.max(8000);
        let Some(text) = crate::voice_preview::opening_preview_words(&rt, q.text.as_deref(), lang) else {
            return not_made();
        };
        let model = rt.gemini_live_model.as_str();
        let have = |p: &crate::voice_preview::VoicePreviews| p.opening_words_clip(model, &voice, &text);
        let pcm = match have(&state.previews) {
            Some(pcm) => pcm,
            None if !make => return not_made(),
            None if key_missing => return no_key(),
            None => {
                let system = crate::voice_preview::opening_speak_system();
                if let Err(e) = state
                    .previews
                    .ensure_spoken_clip(&keys, model, &rt.gemini_thinking_level, &voice, lang, &text, sr, true, &system, "opening")
                    .await
                {
                    let why = unkeyed(&e);
                    tracing::warn!("opening preview failed voice={voice}: {why}");
                    return api_error(StatusCode::BAD_GATEWAY, "preview_failed", why);
                }
                let Some(pcm) = have(&state.previews) else {
                    return api_error(StatusCode::BAD_GATEWAY, "preview_failed", "the announcement could not be made");
                };
                pcm
            }
        };
        let mut padded = vec![0u8; (sr as usize / 2) * 2];
        padded.extend_from_slice(&pcm);
        padded.resize(padded.len() + (sr as usize / 2) * 2, 0);
        return ranged_response(headers, bytes::Bytes::from(crate::calls::wav_from_pcm(&padded, sr, 1)));
    }
    if is_reject && voice != "none" {
        // What a blocked caller hears: the line alone, no room under it.
        let sr = state.settings.sample_rate.max(8000);
        let text = crate::voice_preview::clean_reject_text(q.text.as_deref().unwrap_or(&rt.reject_text));
        let model = rt.gemini_live_model.as_str();
        let have = |p: &crate::voice_preview::VoicePreviews| {
            if text.is_empty() {
                p.own_reject_clip(model, &voice, lang, sr)
            } else {
                p.own_words_clip(model, &voice, &text)
            }
        };
        let pcm = match have(&state.previews) {
            Some(pcm) => pcm,
            None if !make => return not_made(),
            None if key_missing => return no_key(),
            None => {
                let made = if text.is_empty() {
                    state.previews.ensure_reject_clip(&keys, model, &rt.gemini_thinking_level, &voice, lang, sr).await
                } else {
                    state
                        .previews
                        .ensure_own_words_clip(&keys, model, &rt.gemini_thinking_level, &voice, lang, &text, sr, true)
                        .await
                };
                if let Err(e) = made {
                    let why = unkeyed(&e);
                    tracing::warn!("reject announcement preview failed voice={voice}: {why}");
                    return api_error(StatusCode::BAD_GATEWAY, "preview_failed", why);
                }
                let Some(pcm) = have(&state.previews) else {
                    return api_error(StatusCode::BAD_GATEWAY, "preview_failed", "the announcement could not be made");
                };
                pcm
            }
        };
        let mut padded = vec![0u8; (sr as usize / 2) * 2];
        padded.extend_from_slice(&pcm);
        padded.resize(padded.len() + (sr as usize / 2) * 2, 0);
        return ranged_response(headers, bytes::Bytes::from(crate::calls::wav_from_pcm(&padded, sr, 1)));
    }
    if kind != "off" && !crate::ambience::valid_kind(&kind) {
        return api_error(StatusCode::BAD_REQUEST, "unknown_background", format!("unknown background sound {kind}"));
    }
    let sr = state.settings.sample_rate.max(8000);
    let lines = if voice == "none" {
        Vec::new()
    } else if let Some(lines) = state.previews.disk_lines(&rt.gemini_live_model, &voice, lang, sr) {
        lines
    } else if !make {
        return not_made();
    } else if key_missing {
        return no_key();
    } else {
        match state
            .previews
            .make_lines(&keys, &rt.gemini_live_model, &rt.gemini_thinking_level, &voice, lang, sr)
            .await
        {
            Ok(lines) => lines,
            Err(e) => {
                let why = unkeyed(&e);
                tracing::warn!("voice preview failed voice={voice}: {why}");
                return api_error(StatusCode::BAD_GATEWAY, "preview_failed", why);
            }
        }
    };
    let bed = if kind == "off" {
        None
    } else {
        match state.ambience.get(&kind) {
            Some(b) => Some((b, crate::ambience::level_gain(level), crate::ambience::preview_start_s(&kind))),
            None => {
                return api_error(
                    StatusCode::NOT_FOUND,
                    "background_missing",
                    format!("the sound file for background {kind} is not loaded"),
                )
            }
        }
    };
    let wav = tokio::task::spawn_blocking(move || {
        crate::calls::wav_from_pcm(&crate::voice_preview::assemble(&lines, bed, sr), sr, 1)
    })
    .await
    .unwrap_or_default();
    ranged_response(headers, bytes::Bytes::from(wav))
}

/// Read the saved announcement's recording state. Only a POST starts a retry.
async fn reject_words_status(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    method: axum::http::Method,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let rt = state.settings_store.snapshot();
    if method == axum::http::Method::POST {
        if !is_json_request(&headers) {
            return api_error(StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/json");
        }
        state.previews.queue_reject_words(rt.clone(), state.settings.sample_rate, true);
    }
    Json(json!({ "status": state.previews.reject_words_status(&rt) })).into_response()
}

/// Masked runtime settings (secrets show `*_set` flags, never raw values).
async fn settings_get(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    Json(json!({
        "ok": true,
        "settings": state.settings_store.masked_json(),
        "storage_path": state.settings_store.storage_path().display().to_string(),
        "console_url": console_url(&state),
        "console_ip_url": console_ip_url(&state),
        "console_default_url": console_default_url(&state),
        "console_access": console_access(&state),
        "console_password_set": console_password_set(&state),
        "language_chosen": state.settings_store.language_chosen(),
    }))
    .into_response()
}

/// The regions of the region data pack in use (the built-in one, or an
/// installed newer one), for the console's country picker. No secrets.
async fn packs_regions(State(state): State<CallsState>, headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // One snapshot for the whole answer: an update installed meanwhile shows
    // in the next one.
    let pack = &crate::call_snap::for_this_call().regions;
    let regions: Vec<Value> = pack
        .regions
        .values()
        .map(|r| {
            json!({
                "code": r.code,
                "countries": r.countries,
                "name": {
                    "en": r.name.en,
                    "native": r.name.native,
                    "zh": r.name.zh.as_deref().unwrap_or(&r.name.en),
                },
                "lang": r.lang,
                "other_langs": r.other_langs,
                "status": r.status,
                "delivery": { "en": r.delivery.en, "zh": r.delivery.zh, "zh_cn": crate::zh_convert::to_cn(&r.delivery.zh) },
            })
        })
        .collect();
    let bubbles = if !pack.bubbles.is_empty() {
        &pack.bubbles
    } else {
        &crate::packs_store::builtin().bubbles
    };
    let cmn: Vec<&str> = pack
        .regions
        .values()
        .filter(|r| matches!(r.lang.split(['-', '_']).next().unwrap_or(""), "cmn" | "zh"))
        .map(|r| r.code.as_str())
        .collect();
    let bubbles = bubbles_both_scripts(bubbles, &cmn);
    Json(json!({ "version": pack.version, "regions": regions, "bubbles": bubbles })).into_response()
}

/// The sample lines in both Chinese scripts, so the console never has to show
/// Traditional lines to a Simplified reader (or the other way round).
/// `cmn` lists the regions whose own lines are Chinese without a language key
/// (Simplified for `cn`, Traditional for the others).
fn bubbles_both_scripts(bubbles: &std::collections::BTreeMap<String, Value>, cmn: &[&str]) -> Value {
    fn convert(v: &Value, f: fn(&str) -> String) -> Value {
        match v {
            Value::String(s) => Value::String(f(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| convert(x, f)).collect()),
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), convert(x, f))).collect()),
            other => other.clone(),
        }
    }
    let mut out = serde_json::Map::new();
    for (code, entry) in bubbles {
        let mut entry = entry.clone();
        if let Value::Object(o) = &mut entry {
            if o.contains_key("p") || o.contains_key("a") {
                if cmn.contains(&code.as_str()) {
                    let own = Value::Object(std::mem::take(o));
                    let (cn, tw) = if code == "cn" {
                        (own.clone(), convert(&own, crate::zh_convert::to_tw))
                    } else {
                        (convert(&own, crate::zh_convert::to_cn), own.clone())
                    };
                    o.insert("zh-CN".into(), cn);
                    o.insert("zh-TW".into(), tw);
                }
            } else if let (Some(tw), false) = (o.get("zh-TW").cloned(), o.contains_key("zh-CN")) {
                o.insert("zh-CN".into(), convert(&tw, crate::zh_convert::to_cn));
            } else if let (Some(cn), false) = (o.get("zh-CN").cloned(), o.contains_key("zh-TW")) {
                o.insert("zh-TW".into(), convert(&cn, crate::zh_convert::to_tw));
            }
        }
        out.insert(code.clone(), entry);
    }
    Value::Object(out)
}

/// The console's address as other devices open it (empty: this computer only).
fn console_url(state: &CallsState) -> String {
    crate::settings_store::effective_console_url(&state.settings_store.snapshot().effective(&state.settings))
}

/// The same at the LAN IP, for phones that cannot open `.local` names.
fn console_ip_url(state: &CallsState) -> String {
    crate::settings_store::lan_console_url(&state.settings_store.snapshot().effective(&state.settings))
}

/// The address an empty "Address in notifications" stands for.
fn console_default_url(state: &CallsState) -> String {
    crate::settings_store::default_console_url(&state.settings_store.snapshot().effective(&state.settings))
}

/// `local` (this computer only) or `lan` (other devices too).
fn console_access(state: &CallsState) -> &'static str {
    crate::settings_store::console_access(&state.settings)
}

fn console_password_set(state: &CallsState) -> bool {
    !crate::settings_store::active_ui_token(&state.settings.calls_ui_token).trim().is_empty()
}

/// JSON patch of runtime settings. Secret fields: absent/"" keeps the stored
/// value; `<field>_clear: true` clears it (see settings_store module docs).
async fn settings_put(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
    Json(patch): Json<Value>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !patch.is_object() {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "JSON object body required");
    }
    // The console cannot be used without a password: the saved one goes only
    // when `CALLS_UI_TOKEN` takes its place (or inside the phone app).
    if removes_the_last_password(&patch, &state.settings.calls_ui_token) && !crate::lan::in_app(&ext) {
        return password_required();
    }
    // The password, the keys, where notifications and backups go: only with the
    // console password itself on the request, a sign-in cookie alone does not do
    // (whoever took a cookie cannot lock the owner out or take the keys).
    if needs_current_password(&patch) && !crate::lan::in_app(&ext) && !password_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return current_password_needed();
    }
    // A new console password: at least 8 characters (one already saved stays usable).
    if patch.get("ui_password").and_then(Value::as_str).is_some_and(crate::settings_store::ui_password_too_short) {
        return password_too_short();
    }
    if patch.get("mcp_token").and_then(Value::as_str).is_some_and(crate::settings_store::mcp_token_too_short) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "mcp_token_too_short",
            format!("the MCP token needs at least {} characters", crate::settings_store::MIN_MCP_TOKEN_CHARS),
        );
    }
    if let Some(field) = crate::settings_store::bad_model_field(&patch) {
        return api_error(
            StatusCode::BAD_REQUEST,
            "bad_model",
            format!(
                "{field}: a model name has only letters, digits, - _ . and / (at most {} characters)",
                crate::settings_store::MODEL_NAME_MAX
            ),
        );
    }
    // A backup folder this computer cannot write in, a network one another
    // device picked, or a backup password that does not work, is not saved.
    let here = crate::backup::may_set_network_dir(&ext, &headers);
    if let Some(refused) = crate::backup::check_settings_patch(&patch, &state.settings_store.snapshot(), here) {
        return refused;
    }
    let days_before = state.settings_store.snapshot().retention_days;
    // Blocked numbers sent the old way go onto the Blacklist (the settings do
    // not keep them); nothing is saved when the contacts cannot be.
    if let Some(v) = patch.get("reject_numbers") {
        let entries: Vec<(String, String)> = crate::settings_store::reject_entries(v).into_iter().map(|e| (e.number, e.reason)).collect();
        if let Err(e) = state.contacts.block_many(&entries).await {
            tracing::warn!("settings: blocked numbers not put on the Blacklist: {e:?}");
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, "contacts_save_failed", "the blocked numbers could not be saved");
        }
    }
    match state.settings_store.apply_patch(&patch) {
        Ok(rt) => {
            purge_after_fewer_days(&state, days_before, rt.retention_days);
            // Language, answer style, owner name: what the next call's helpers read.
            rt.apply_globals();
            // Blocked numbers / hidden numbers / voice / model changed: have the "cannot be
            // reached" announcement ready before the next such call (cached: free when it exists).
            if [
                "reject_numbers",
                "answer_unknown_callers",
                "reject_voice_name",
                "reject_text",
                "gemini_voice_name",
                "gemini_live_model",
                "gemini_api_key",
                "gemini_api_key_clear",
                "language",
                // The owner's country sets the announcement's accent (voice_preview::reject_region).
                "home_country",
            ]
            .iter()
            .any(|k| patch.get(*k).is_some())
            {
                let previews = state.previews.clone();
                let sr = state.settings.sample_rate;
                if !previews.queue_reject_words(rt.clone(), sr, false) {
                    tokio::spawn(async move {
                        crate::voice_preview::prepare_default_reject_clip(&previews, &rt, sr).await;
                    });
                }
            }
            // Blacklist deny removed: always push empty so phones clear cached reject lists.
            if patch.get("spam_blocklist").is_some()
                || patch.get("spam_ai_filter_enabled").is_some()
            {
                let sent = state.control.broadcast_blocklist_sync(&[]).await;
                info!(
                    sent,
                    "blocklist_sync cleared after settings save (deny gating removed)"
                );
            }
            Json(json!({
                "ok": true,
                "settings": state.settings_store.masked_json(),
                "storage_path": state.settings_store.storage_path().display().to_string(),
                "console_url": console_url(&state),
                "console_ip_url": console_ip_url(&state),
                "console_default_url": console_default_url(&state),
                "console_access": console_access(&state),
                "console_password_set": console_password_set(&state),
                "language_chosen": state.settings_store.language_chosen(),
            }))
            .into_response()
        }
        Err(e) => api_error(StatusCode::INTERNAL_SERVER_ERROR, "save_failed", format!("save failed: {e:#}")),
    }
}

#[derive(Deserialize)]
pub struct NotifyTestBody {
    /// The row as it is on the page (saved or not). An empty address / token
    /// means the stored one of the same id (a token only for the same address).
    pub channel: crate::notify::Channel,
}

/// Send the test message to one channel of the settings page. A sign-in cookie
/// alone tests only a saved channel going where it was saved to go.
async fn notify_test(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
    Json(body): Json<NotifyTestBody>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let rt = state.settings_store.snapshot();
    let Some((channel, withheld)) = crate::notify::merge_channel_rows(&rt.notify_channels, vec![body.channel])
        .into_iter()
        .next()
    else {
        return api_error(StatusCode::BAD_REQUEST, "unknown_channel", "unknown channel kind");
    };
    // Bageo connects to the address and says what came back: a new one, or
    // another token, takes the console password itself, as saving it does
    // (`settings_put`).
    if !crate::notify::goes_where_stored(&rt.notify_channels, &channel)
        && !crate::lan::in_app(&ext)
        && !password_ok_parts(&state.settings, &headers, query.token.as_deref())
    {
        return current_password_needed();
    }
    if withheld {
        return channel_error_response(StatusCode::BAD_REQUEST, &channel.kind, &crate::notify::token_needed_again());
    }
    match crate::notify::send_channel(&state.http, &channel, &crate::notify::test_message()).await {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => {
            tracing::warn!("notify test failed kind={}: {e:#}", channel.kind);
            channel_error_response(StatusCode::BAD_GATEWAY, &channel.kind, &e)
        }
    }
}

#[derive(Deserialize)]
pub struct NotifySendBody {
    #[serde(default)]
    pub title: String,
    pub body: String,
    /// `"sms"` marks a forwarded text message; anything else is a plain message.
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub text: String,
    /// Only for `"kind": "sms"`: the number of the SIM that received it,
    /// the phone (serial and name), when the phone received it (Unix
    /// milliseconds) and the sender's own key for the message. A second
    /// request with the same `ref` is not stored again.
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub serial: String,
    #[serde(default)]
    pub device: String,
    #[serde(default, deserialize_with = "lenient_u64")]
    pub received_ms: u64,
    #[serde(default, rename = "ref")]
    pub reference: String,
    /// Only for a text message: the SIM (Android subscription id) that received it.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub sub_id: Option<i64>,
    /// Only for a text message: the sender's time of it (Unix milliseconds).
    /// A ref that starts with `hook:` or `inbox:` names the reader on the phone;
    /// the same phone, sender, text and sent time from the other reader is a
    /// copy, taken once (one copy for each message).
    #[serde(default, deserialize_with = "lenient_u64")]
    pub sent_ms: u64,
}

/// A whole number given as a number or as text; anything else counts as 0
/// (the field is optional, a script's odd value must not fail the request).
fn lenient_u64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().filter(|f| f.is_finite() && *f > 0.0).map(|f| f as u64))
            .unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    })
}

/// A whole number given as a number or as text; anything else is None.
fn lenient_i64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

/// Send a message of your own to every notification channel (for scripts
/// around the agent, e.g. forwarding the phone's text messages).
async fn notify_send(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<NotifySendBody>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if body.body.trim().is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "empty_body", "body is empty");
    }
    let rt = state.settings_store.snapshot();
    let eff = rt.effective(&state.settings);
    let title = if body.title.trim().is_empty() { "Bageo" } else { body.title.trim() };
    // A text message is kept for the console's SMS page. The forwarder sends
    // one again until a channel took it: the same ref is stored only once.
    let is_sms = body.kind.trim().eq_ignore_ascii_case("sms");
    // The phone app keeps no texts and forwards none.
    if is_sms && state.sms.is_off() {
        return api_error(StatusCode::NOT_FOUND, "not_found", "text messages are not kept here");
    }
    // Receiving texts is turned off: taken (so the forwarder stops sending it), not kept or sent on.
    if is_sms && !rt.sms_receive {
        info!("text message dropped: receiving texts is off");
        return Json(json!({"ok": true, "skipped": "sms_receive_off"})).into_response();
    }
    let pushed = (is_sms && (!body.from.trim().is_empty() || !body.text.trim().is_empty())).then(|| {
        state.sms.push(
            crate::sms_store::now_ms(),
            rt.retention_days,
            crate::sms_store::NewSms {
                received_ms: body.received_ms,
                from: &body.from,
                to: &body.to,
                text: &body.text,
                serial: &body.serial,
                device: &body.device,
                reference: &body.reference,
                sub_id: body.sub_id,
                sent_ms: body.sent_ms,
            },
        )
    });
    // A message taken before under another ref (a copy Android delivered again, e.g. at
    // the first unlock after a restart): taken, not kept or sent on a second time.
    if pushed == Some(crate::sms_store::Pushed::Replayed) {
        info!("text message skipped: a copy of one taken before (the other reader, same sender, text and sent time)");
        return Json(json!({"ok": true, "skipped": "duplicate"})).into_response();
    }
    let repeated = pushed == Some(crate::sms_store::Pushed::Duplicate);
    // Remember it for the desktop status app whether or not a channel works.
    if !repeated {
        crate::recent_notices::record(&body.kind, title, &body.from, &body.text, &body.body);
    }
    let ok = crate::notify::notify_event(&state.http, &eff, title, &body.body).await;
    Json(json!({"ok": ok})).into_response()
}

/// The SMS forwarder's report on one phone: whether its texts go out right away, only after
/// the unlock, or not at all (`crate::sms_hook`). Shown with the phones in the console.
async fn sms_hook_status(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(body): Json<Value>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    match crate::sms_hook::HookReport::parse(&body, now_ms()) {
        Ok(report) => {
            crate::sms_hook::record(report);
            Json(json!({"ok": true})).into_response()
        }
        Err(why) => api_error(StatusCode::BAD_REQUEST, "bad_report", why),
    }
}

#[derive(Deserialize)]
struct RecentQuery {
    token: Option<String>,
    after: Option<String>,
}

/// The last messages sent through `notify/send` (memory only, newest 50), so
/// a desktop app can poll. Without a numeric `after` only `last_id` is useful:
/// the client uses it as its starting point.
async fn notify_recent(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<RecentQuery>,
) -> Response {
    if !token_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return unauthorized();
    }
    let after = query.after.as_deref().and_then(|s| s.trim().parse::<u64>().ok());
    let (last_id, events) = crate::recent_notices::snapshot(after.unwrap_or(u64::MAX));
    Json(json!({"ok": true, "last_id": last_id, "events": events})).into_response()
}

#[derive(Deserialize)]
struct SmsListQuery {
    token: Option<String>,
    q: Option<String>,
    before: Option<String>,
    limit: Option<String>,
}

/// The stored text messages, newest first: `q` searches sender, contact name
/// and text; `before` (an id) gives the next page.
async fn sms_list(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<SmsListQuery>,
) -> Response {
    if !token_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return unauthorized();
    }
    let keep_days = state.settings_store.snapshot().retention_days;
    let before = query.before.as_deref().and_then(|s| s.trim().parse::<u64>().ok()).filter(|id| *id > 0);
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(crate::sms_store::PAGE_DEFAULT)
        .clamp(1, crate::sms_store::PAGE_MAX);
    let name_of = |from: &str| -> String {
        if from.trim().is_empty() {
            return String::new();
        }
        state.contacts.lookup(from, None).map(|c| c.name).unwrap_or_default()
    };
    let page = state.sms.list(
        crate::sms_store::now_ms(),
        keep_days,
        query.q.as_deref().unwrap_or(""),
        before,
        limit,
        &name_of,
    );
    let labels: HashMap<String, String> = crate::notify::known_devices().into_iter().collect();
    let messages: Vec<Value> = page
        .messages
        .iter()
        .map(|m| {
            // The name this Bageo knows the phone by, else the model the forwarder sent.
            let device = labels.get(&m.serial).filter(|l| !l.trim().is_empty()).cloned().unwrap_or_else(|| m.device.clone());
            json!({
                "id": m.id,
                "at_ms": m.at_ms,
                "dir": m.dir,
                "from": m.from,
                "from_name": name_of(&m.from),
                "to": m.to,
                "text": m.text,
                "serial": m.serial,
                "device": device,
                "status": m.status,
            })
        })
        .collect();
    Json(json!({
        "ok": true,
        "total": page.total,
        "retention_days": keep_days,
        "has_more": page.has_more,
        "messages": messages,
    }))
    .into_response()
}

async fn sms_delete(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if let Some(refused) = delete_password_refused(&state.settings, &headers, query.token.as_deref(), &ext) {
        return refused;
    }
    match id.trim().parse::<u64>() {
        Ok(id) if state.sms.delete(id) => Json(json!({"ok": true})).into_response(),
        _ => api_error(StatusCode::NOT_FOUND, "not_found", "text message not found"),
    }
}

async fn sms_clear(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if let Some(refused) = delete_password_refused(&state.settings, &headers, query.token.as_deref(), &ext) {
        return refused;
    }
    // Like clearing the calls: a JSON request cannot come from another site's form.
    if !is_json_request(&headers) {
        return json_required();
    }
    Json(json!({"ok": true, "removed": state.sms.clear()})).into_response()
}

/// The owner now keeps fewer days: what is too old goes right away (in the
/// background; the hourly cleanup would only get to it later).
pub(crate) fn purge_after_fewer_days(state: &CallsState, days_before: u32, days_now: u32) {
    if days_now >= days_before {
        return;
    }
    let (calls, tasks, errands, sms) = (state.store.clone(), state.task_store.clone(), state.errands.clone(), state.sms.clone());
    tokio::spawn(async move { purge_expired_records(&calls, &tasks, &errands, &sms, days_now).await });
}

/// Delete what is older than retention_days (the setting as it is now):
/// calls and their recordings, to-do items, AI errands that are over, text
/// messages. Run every hour and right after the owner keeps fewer days.
pub async fn purge_expired_records(
    calls: &CallStore,
    tasks: &TaskStore,
    errands: &crate::errands::ErrandStore,
    sms: &crate::sms_store::SmsStore,
    retention_days: u32,
) {
    calls.purge_expired(retention_days).await;
    tasks.purge_expired(retention_days).await;
    errands.purge_expired(retention_days).await;
    sms.purge(crate::sms_store::now_ms(), retention_days);
}

/// How long sending a text from the console waits for the phone's answer.
#[cfg(not(test))]
const SMS_SEND_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(test)]
const SMS_SEND_WAIT: std::time::Duration = std::time::Duration::from_millis(800);
/// A SIM a text can go out from: every SIM the phones reported, and a phone
/// that is connected without a SIM list (its default SIM, sub_id None).
#[derive(Clone, Debug, Default, PartialEq)]
struct SmsLine {
    serial: String,
    sub_id: Option<i64>,
    device: String,
    number: String,
    carrier: String,
    slot: Option<i64>,
    country: String,
    can_send: bool,
}

impl SmsLine {
    fn json(&self) -> Value {
        json!({
            "serial": self.serial,
            "sub_id": self.sub_id,
            "device": self.device,
            "number": self.number,
            "carrier": self.carrier,
            "slot": self.slot,
            "can_send": self.can_send,
        })
    }
}

/// The name of a phone: the owner's (or its app's) label, else the model it
/// reported, else its serial.
fn sms_device_name(state: &CallsState, labels: &HashMap<String, String>, serial: &str) -> String {
    labels
        .get(serial)
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .or_else(|| state.phones.model_of(serial))
        .unwrap_or_else(|| serial.to_string())
}

async fn sms_lines(state: &CallsState) -> Vec<SmsLine> {
    let labels: HashMap<String, String> = crate::notify::known_devices().into_iter().collect();
    let mut lines: Vec<SmsLine> = Vec::new();
    for (serial, list) in state.errands.sims.all_json() {
        for v in list.as_array().into_iter().flatten() {
            let sub_id = v.get("sub_id").and_then(Value::as_i64).filter(|s| *s >= 0);
            // A number saved before the phone listed its SIMs stands for its default SIM.
            if sub_id.is_none() && lines.iter().any(|l| l.serial == serial && l.sub_id.is_none()) {
                continue;
            }
            let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
            lines.push(SmsLine {
                serial: serial.clone(),
                sub_id,
                number: text("effective_number"),
                carrier: text("carrier"),
                country: text("country"),
                slot: v.get("slot").and_then(Value::as_i64),
                ..Default::default()
            });
        }
    }
    for serial in state.control.connected_serials().await {
        if !lines.iter().any(|l| l.serial == serial) {
            lines.push(SmsLine { serial, ..Default::default() });
        }
    }
    for line in &mut lines {
        line.can_send = state.control.can_send_sms(&line.serial).await;
        line.device = sms_device_name(state, &labels, &line.serial);
    }
    lines
}

/// The owner's country, for numbers without a known SIM.
fn sms_home_region() -> Option<String> {
    crate::phone_region::country_of_code(&crate::locale::country_code()).map(str::to_string)
}

/// The country a message's numbers are read in: its SIM's, else the one its
/// phone's SIMs share, else the owner's.
fn sms_region(lines: &[SmsLine], m: &crate::sms_store::SmsMessage, home: Option<&str>) -> Option<String> {
    let phone: Vec<&SmsLine> = lines.iter().filter(|l| l.serial == m.serial && !l.country.is_empty()).collect();
    if let Some(l) = m.sub_id.and_then(|s| phone.iter().find(|l| l.sub_id == Some(s))) {
        return Some(l.country.clone());
    }
    match phone.first() {
        Some(first) if phone.iter().all(|l| l.country == first.country) => Some(first.country.clone()),
        _ => home.map(str::to_string),
    }
}

fn sms_key_of(lines: &[SmsLine], m: &crate::sms_store::SmsMessage, home: Option<&str>) -> String {
    crate::sms_store::thread_key(m.peer(), sms_region(lines, m, home).as_deref())
}

/// The contact name of a message's other party, or "".
fn sms_name_of(state: &CallsState, lines: &[SmsLine], m: &crate::sms_store::SmsMessage, home: Option<&str>) -> String {
    let peer = m.peer().trim();
    if peer.is_empty() {
        return String::new();
    }
    state.contacts.lookup(peer, sms_region(lines, m, home).as_deref()).map(|c| c.name).unwrap_or_default()
}

/// The line a reply goes out on by default: the phone and SIM of the newest
/// message received in the conversation (its SIM found by the number it was
/// sent to when the forwarder did not say, else the phone's first SIM); with
/// none received, the line of the newest message sent. When that line cannot
/// send now, or the conversation is new: the first line that can.
fn sms_reply_line<'a>(
    msgs: &[crate::sms_store::SmsMessage],
    lines: &'a [SmsLine],
    region_of: &dyn Fn(&crate::sms_store::SmsMessage) -> Option<String>,
) -> Option<&'a SmsLine> {
    let first_can = || lines.iter().find(|l| l.can_send);
    let basis = msgs.iter().rev().find(|m| !m.is_out()).or_else(|| msgs.iter().rev().find(|m| m.is_out()));
    let Some(m) = basis else { return first_can() };
    let phone: Vec<&SmsLine> = lines.iter().filter(|l| l.serial == m.serial).collect();
    let picked = match m.sub_id {
        Some(sub) => phone.iter().find(|l| l.sub_id == Some(sub)).copied(),
        None => {
            let region = region_of(m);
            let by_number = (!m.is_out() && !m.to.trim().is_empty())
                .then(|| {
                    phone.iter().find(|l| {
                        !l.number.is_empty() && crate::contacts::same_number(&m.to, &l.number, region.as_deref())
                    })
                })
                .flatten()
                .copied();
            by_number.or_else(|| phone.iter().find(|l| l.sub_id.is_none()).copied())
        }
    }
    .or_else(|| phone.first().copied());
    match picked {
        Some(l) if l.can_send => Some(l),
        _ => first_can(),
    }
}

/// A message for the SMS page.
fn sms_message_json(state: &CallsState, labels: &HashMap<String, String>, m: &crate::sms_store::SmsMessage) -> Value {
    let device = labels
        .get(&m.serial)
        .filter(|l| !l.trim().is_empty())
        .cloned()
        .or_else(|| (!m.device.is_empty()).then(|| m.device.clone()))
        .or_else(|| state.phones.model_of(&m.serial))
        .unwrap_or_default();
    json!({
        "id": m.id,
        "at_ms": m.at_ms,
        "dir": m.dir,
        "from": m.from,
        "to": m.to,
        "text": m.text,
        "serial": m.serial,
        "sub_id": m.sub_id,
        "device": device,
        "status": m.status,
        "error": m.error,
        "unread": m.unread,
    })
}

#[derive(Deserialize)]
struct SmsThreadsQuery {
    token: Option<String>,
    q: Option<String>,
}

/// The conversations (one per number), newest first, and the lines a text can go out on.
async fn sms_threads(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<SmsThreadsQuery>,
) -> Response {
    if !token_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return unauthorized();
    }
    let keep_days = state.settings_store.snapshot().retention_days;
    let lines = sms_lines(&state).await;
    let home = sms_home_region();
    let key_of = |m: &crate::sms_store::SmsMessage| sms_key_of(&lines, m, home.as_deref());
    let name_of = |m: &crate::sms_store::SmsMessage| sms_name_of(&state, &lines, m, home.as_deref());
    let (total, threads) = state.sms.threads(
        crate::sms_store::now_ms(),
        keep_days,
        query.q.as_deref().unwrap_or(""),
        &key_of,
        &name_of,
    );
    let threads: Vec<Value> = threads
        .iter()
        .map(|t| {
            let region = sms_region(&lines, &t.last, home.as_deref());
            json!({
                "key": t.key,
                "number": t.number,
                "name": name_of(&t.last),
                "last_at": t.last.at_ms,
                "last_text": t.last.text,
                "last_dir": t.last.dir,
                "last_status": t.last.status,
                "count": t.count,
                "last_in_at": t.last_in_at,
                "unread": t.unread,
                "can_reply": crate::sms_store::check_send_number(&t.number, region.as_deref()).is_ok(),
            })
        })
        .collect();
    let lines: Vec<Value> = lines.iter().map(SmsLine::json).collect();
    Json(json!({
        "ok": true,
        "total": total,
        "retention_days": keep_days,
        "threads": threads,
        "lines": lines,
    }))
    .into_response()
}

/// The conversation a number (as written, or a conversation key) names: the
/// one with its key, else with that exact key, else the only one whose number
/// ends with the same (at least eight) digits. None: no conversation yet.
fn sms_find_thread(keys: &[String], raw: &str, home: Option<&str>) -> Option<String> {
    let key = crate::sms_store::thread_key(raw, home);
    if keys.contains(&key) {
        return Some(key);
    }
    let lower = raw.trim().to_lowercase();
    if keys.contains(&lower) {
        return Some(lower);
    }
    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_start_matches('0');
    if digits.len() < 8 || raw.chars().any(char::is_alphabetic) {
        return None;
    }
    let mut hits = keys.iter().filter(|k| {
        let kd: String = k.chars().filter(char::is_ascii_digit).collect();
        !k.chars().any(char::is_alphabetic) && kd.ends_with(digits)
    });
    match (hits.next(), hits.next()) {
        (Some(k), None) => Some(k.clone()),
        _ => None,
    }
}

#[derive(Deserialize)]
struct SmsThreadQuery {
    token: Option<String>,
    number: Option<String>,
    before: Option<String>,
    limit: Option<String>,
}

/// One conversation, oldest first, a page at a time (before: an id), and the
/// line a reply goes out on by default. A number with no conversation yet
/// gives an empty one (a new message).
async fn sms_thread(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<SmsThreadQuery>,
) -> Response {
    if !token_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return unauthorized();
    }
    let keep_days = state.settings_store.snapshot().retention_days;
    let raw = query.number.as_deref().unwrap_or("").trim().to_string();
    let before = query.before.as_deref().and_then(|s| s.trim().parse::<u64>().ok()).filter(|id| *id > 0);
    let limit = query
        .limit
        .as_deref()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(crate::sms_store::PAGE_DEFAULT)
        .clamp(1, crate::sms_store::PAGE_MAX);
    let lines = sms_lines(&state).await;
    let home = sms_home_region();
    let key_of = |m: &crate::sms_store::SmsMessage| sms_key_of(&lines, m, home.as_deref());
    let now = crate::sms_store::now_ms();
    let (_, threads) = state.sms.threads(now, keep_days, "", &key_of, &|_: &crate::sms_store::SmsMessage| String::new());
    let keys: Vec<String> = threads.iter().map(|t| t.key.clone()).collect();
    let key = sms_find_thread(&keys, &raw, home.as_deref()).unwrap_or_else(|| crate::sms_store::thread_key(&raw, home.as_deref()));
    let mut all = state.sms.thread(now, keep_days, &key, &key_of);
    // A text the wait gave up on may have been reported since.
    for m in all.iter_mut().filter(|m| {
        m.is_out() && (m.status == crate::sms_store::STATUS_TIMEOUT || m.status == crate::sms_store::STATUS_SENDING)
    }) {
        if let Some((true, _)) = state.control.sms_outcome(&format!("sms-{}", m.id)).await {
            if let Some(now_sent) = state.sms.set_status(m.id, crate::sms_store::STATUS_SENT, "") {
                *m = now_sent;
            }
        }
    }
    let (number, name) = match all.last() {
        Some(m) => (m.peer().to_string(), sms_name_of(&state, &lines, m, home.as_deref())),
        None => {
            let number = crate::sms_store::sendable_number(&raw).unwrap_or_else(|| raw.clone());
            let name = if number.is_empty() {
                String::new()
            } else {
                state.contacts.lookup(&number, home.as_deref()).map(|c| c.name).unwrap_or_default()
            };
            (number, name)
        }
    };
    let region_of = |m: &crate::sms_store::SmsMessage| sms_region(&lines, m, home.as_deref());
    let reply_region = all.last().map(region_of).unwrap_or_else(|| home.clone());
    let reply = sms_reply_line(&all, &lines, &region_of).map(|l| json!({"serial": l.serial, "sub_id": l.sub_id}));
    let older: Vec<&crate::sms_store::SmsMessage> = all.iter().filter(|m| before.map_or(true, |b| m.id < b)).collect();
    let start = older.len().saturating_sub(limit);
    let labels: HashMap<String, String> = crate::notify::known_devices().into_iter().collect();
    let messages: Vec<Value> = older[start..].iter().map(|m| sms_message_json(&state, &labels, m)).collect();
    Json(json!({
        "ok": true,
        "key": key,
        "number": number,
        "name": name,
        "can_reply": crate::sms_store::check_send_number(&number, reply_region.as_deref()).is_ok(),
        "has_more": start > 0,
        "reply": reply,
        "messages": messages,
    }))
    .into_response()
}

/// Remove one conversation.
async fn sms_thread_delete(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<SmsThreadQuery>,
    ext: Extensions,
) -> Response {
    if !token_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return unauthorized();
    }
    if let Some(refused) = delete_password_refused(&state.settings, &headers, query.token.as_deref(), &ext) {
        return refused;
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let keep_days = state.settings_store.snapshot().retention_days;
    let raw = query.number.as_deref().unwrap_or("").trim().to_string();
    let lines = sms_lines(&state).await;
    let home = sms_home_region();
    let key_of = |m: &crate::sms_store::SmsMessage| sms_key_of(&lines, m, home.as_deref());
    let (_, threads) = state.sms.threads(
        crate::sms_store::now_ms(),
        keep_days,
        "",
        &key_of,
        &|_: &crate::sms_store::SmsMessage| String::new(),
    );
    let keys: Vec<String> = threads.iter().map(|t| t.key.clone()).collect();
    // Deleting takes the conversation's own key (or the number it stands for)
    // only: the "same last digits" guess of opening a conversation is left out.
    let exact = crate::sms_store::thread_key(&raw, home.as_deref());
    let lower = raw.to_lowercase();
    let removed = [exact, lower]
        .into_iter()
        .find(|k| keys.contains(k))
        .map(|key| state.sms.delete_thread(&key, &key_of))
        .unwrap_or(0);
    Json(json!({"ok": true, "removed": removed})).into_response()
}

#[derive(Deserialize)]
struct SmsReadBody {
    /// The newest message the owner saw; one that came in after it stays unread.
    #[serde(default)]
    up_to: Option<u64>,
}

/// Mark what came in on one conversation read (the console showed it). Bageo
/// keeps the mark, so every browser and phone shows the same.
async fn sms_thread_read(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<SmsThreadQuery>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let req = serde_json::from_slice::<Value>(&body)
        .ok()
        .filter(Value::is_object)
        .and_then(|v| serde_json::from_value::<SmsReadBody>(v).ok());
    let Some(req) = req else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "the body must be {up_to}");
    };
    let keep_days = state.settings_store.snapshot().retention_days;
    let raw = query.number.as_deref().unwrap_or("").trim().to_string();
    let lines = sms_lines(&state).await;
    let home = sms_home_region();
    let key_of = |m: &crate::sms_store::SmsMessage| sms_key_of(&lines, m, home.as_deref());
    let (_, threads) = state.sms.threads(
        crate::sms_store::now_ms(),
        keep_days,
        "",
        &key_of,
        &|_: &crate::sms_store::SmsMessage| String::new(),
    );
    let keys: Vec<String> = threads.iter().map(|t| t.key.clone()).collect();
    let marked = sms_find_thread(&keys, &raw, home.as_deref())
        .map(|key| state.sms.mark_read(&key, req.up_to, &key_of))
        .unwrap_or(0);
    Json(json!({"ok": true, "marked": marked})).into_response()
}

#[derive(Deserialize)]
struct SmsSendBody {
    #[serde(default)]
    to: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    serial: String,
    #[serde(default)]
    sub_id: Option<i64>,
}

/// Have the phone send a stored "sending" message and record what came of it,
/// in a task of its own: a browser that goes away while the phone works on it
/// does not leave the message "sending".
async fn sms_deliver_detached(state: &CallsState, msg: crate::sms_store::SmsMessage) -> crate::sms_store::SmsMessage {
    let before = msg.clone();
    let task_state = state.clone();
    match tokio::spawn(async move { sms_deliver(&task_state, msg).await }).await {
        Ok(done) => done,
        Err(_) => state.sms.get(before.id).unwrap_or(before),
    }
}

/// Have the phone send a stored "sending" message and record what came of it.
async fn sms_deliver(state: &CallsState, msg: crate::sms_store::SmsMessage) -> crate::sms_store::SmsMessage {
    use crate::callback::SmsOutcome;
    use crate::sms_store::{STATUS_FAILED, STATUS_SENT, STATUS_TIMEOUT};
    let outcome = state
        .control
        .send_sms_on(&msg.serial, msg.sub_id, &format!("sms-{}", msg.id), &msg.to, &msg.text, SMS_SEND_WAIT)
        .await;
    let (status, error) = match &outcome {
        SmsOutcome::Sent => (STATUS_SENT, ""),
        SmsOutcome::Timeout => (STATUS_TIMEOUT, ""),
        SmsOutcome::Offline => (STATUS_FAILED, "offline"),
        SmsOutcome::Unsupported => (STATUS_FAILED, "unsupported"),
        // The same message is already on its way: it stays "sending".
        SmsOutcome::Busy => {
            info!(serial = msg.serial.as_str(), "console text message already being sent");
            return state.sms.get(msg.id).unwrap_or(msg);
        }
        SmsOutcome::Failed(code) => (STATUS_FAILED, code.as_str()),
    };
    info!(
        serial = msg.serial.as_str(),
        to = crate::urgent_call::masked(&msg.to).as_str(),
        status,
        error,
        "console text message"
    );
    state.sms.set_status(msg.id, status, error).unwrap_or(msg)
}

/// Send a text from a phone's SIM and wait for the phone's answer (up to 30 s).
async fn sms_send(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let req = serde_json::from_slice::<Value>(&body)
        .ok()
        .filter(Value::is_object)
        .and_then(|v| serde_json::from_value::<SmsSendBody>(v).ok());
    let Some(req) = req else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "the body must be {to, text, serial, sub_id}");
    };
    // Letters as a person counts them, the same bound as the page and the phone.
    let text = req.text.trim();
    if text.is_empty() || crate::errands::over_graphemes(text, crate::sms_store::SEND_MAX_LETTERS) {
        return api_error(StatusCode::BAD_REQUEST, "bad_text", "the text must have 1 to 500 letters");
    }
    let Some(to) = crate::sms_store::sendable_number(&req.to) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_number", "not a number a text can go to");
    };
    if to.trim_start_matches('+').len() <= 7 {
        return api_error(StatusCode::BAD_REQUEST, "not_allowed", "cannot text emergency, short or premium-rate numbers");
    }
    let lines = sms_lines(&state).await;
    let serial = req.serial.trim();
    let Some(line) = lines.iter().find(|l| l.serial == serial && l.sub_id == req.sub_id) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_line", "no such phone and SIM");
    };
    if !line.can_send {
        return api_error(StatusCode::CONFLICT, "line_unavailable", "that phone cannot send texts right now");
    }
    let home = sms_home_region();
    let region = (!line.country.trim().is_empty()).then_some(line.country.as_str()).or(home.as_deref());
    if let Err(code) = crate::sms_store::check_send_number(&to, region) {
        let msg = if code == "not_allowed" {
            "cannot text emergency, short or premium-rate numbers"
        } else {
            "not a number a text can go to"
        };
        return api_error(StatusCode::BAD_REQUEST, code, msg);
    }
    let keep_days = state.settings_store.snapshot().retention_days;
    let msg = state.sms.push_out(
        crate::sms_store::now_ms(),
        keep_days,
        crate::sms_store::NewOut {
            to: &to,
            text,
            from: &line.number,
            serial: &line.serial,
            device: &line.device,
            sub_id: line.sub_id,
        },
    );
    let msg = sms_deliver_detached(&state, msg).await;
    let labels: HashMap<String, String> = crate::notify::known_devices().into_iter().collect();
    Json(json!({"ok": msg.status == crate::sms_store::STATUS_SENT, "message": sms_message_json(&state, &labels, &msg)}))
        .into_response()
}

/// Send a text that failed (or whose result never came) again, on the same line.
async fn sms_retry(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let Some(msg) = id.trim().parse::<u64>().ok().and_then(|id| state.sms.get(id)) else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "text message not found");
    };
    let retryable = msg.is_out()
        && (msg.status == crate::sms_store::STATUS_FAILED || msg.status == crate::sms_store::STATUS_TIMEOUT);
    if !retryable {
        return api_error(StatusCode::CONFLICT, "not_retryable", "only a text that was not sent can be sent again");
    }
    let Some(msg) = state.sms.set_status(msg.id, crate::sms_store::STATUS_SENDING, "") else {
        return api_error(StatusCode::NOT_FOUND, "not_found", "text message not found");
    };
    let msg = sms_deliver_detached(&state, msg).await;
    let labels: HashMap<String, String> = crate::notify::known_devices().into_iter().collect();
    Json(json!({"ok": msg.status == crate::sms_store::STATUS_SENT, "message": sms_message_json(&state, &labels, &msg)}))
        .into_response()
}

/// A call is going on: one Bageo handles, one a connected phone reports
/// ringing or up (its `status`, or an `incoming` not cancelled yet), or an
/// outbound call (a call-back or an errand) dialing. Also one that is over while
/// its end is still being seen to (its summary, its appointments' tasks), for a
/// few minutes at most. What must wait for the line to be free (a program update)
/// asks this.
pub(crate) async fn busy_with_calls(state: &CallsState) -> bool {
    if !state.store.live_calls().await.is_empty() || state.store.wrapping_up() || state.phones.any_in_call() {
        return true;
    }
    let mut serials = state.control.connected_serials().await;
    serials.extend(state.phones.serials());
    serials.iter().any(|s| {
        crate::appointments::outbound_busy_on(s) || crate::appointments::phone_incoming_open(s) || crate::appointments::phone_in_call(s)
    })
}

/// Phones: what is plugged in (USB), what is connected to the agent, and the
/// models the connected ones reported.
async fn devices(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let connected = state.control.connected_serials().await;
    let labels: serde_json::Map<String, Value> = crate::notify::known_devices()
        .into_iter()
        .map(|(id, label)| (id, json!(label)))
        .collect();
    let live = state.store.live_calls().await;
    let agent_calls: Vec<String> = live.iter().map(|c| c.serial.clone()).collect();
    Json(json!({
        "ok": true,
        "usb": crate::usb_bridge::status_json(),
        "connected": connected,
        "labels": labels,
        "calls_in_progress": live.len(),
        // One object per phone: mode, model, app_version, in_call, supports_mode.
        "phones": state.phones.list_json(&agent_calls),
        // Known SIMs per phone: sub_id, country, slot, carrier, auto_number, number, effective_number.
        "sims": state.errands.sims.all_json(),
        // What the SMS forwarder reported per phone: state live / unlocked / off and a reason.
        "sms_hook": crate::sms_hook::list_json(now_ms(), state.settings_store.snapshot().sms_receive),
    }))
    .into_response()
}
// ---------------------------------------------------------------- phone mode

/// How a phone handles calls: the AI answers them (`ai`), or it rings like any
/// phone and its owner answers (`normal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneMode {
    Ai,
    Normal,
}

impl PhoneMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ai => "ai",
            Self::Normal => "normal",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "ai" => Some(Self::Ai),
            "normal" => Some(Self::Normal),
            _ => None,
        }
    }
}

/// How long `POST /api/devices/{serial}/mode` waits for the phone's answer.
const SET_MODE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// What a phone says about itself on its control connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhoneHello {
    pub mode: PhoneMode,
    /// The app understands `set_mode` (it reported its mode). Older apps do not.
    pub supports_mode: bool,
    pub model: String,
    pub app_version: String,
    pub in_call: bool,
    /// How well the phone carries the AI's voice into calls (`audio_fit`, newer apps
    /// only; updated by each `uplink_health` report).
    pub audio_fit: Option<crate::uplink_health::AudioFit>,
}

/// Read the control `hello`. The phone mode is in `phone_mode` (`mode` already says
/// which connection this is, `CONTROL_IDLE`). An app without it answers every call
/// with the AI and cannot be switched from here.
pub fn parse_phone_hello(hello: &Value) -> PhoneHello {
    let text = |key: &str| -> String {
        hello
            .get(key)
            .and_then(Value::as_str)
            .map(|s| s.trim().chars().filter(|c| !c.is_control()).take(40).collect())
            .unwrap_or_default()
    };
    let mode = hello
        .get("phone_mode")
        .and_then(Value::as_str)
        .and_then(PhoneMode::parse);
    PhoneHello {
        mode: mode.unwrap_or(PhoneMode::Ai),
        supports_mode: mode.is_some(),
        model: text("model"),
        app_version: text("app_version"),
        in_call: hello.get("in_call").and_then(Value::as_bool).unwrap_or(false),
        audio_fit: crate::uplink_health::AudioFit::from_msg(hello),
    }
}

/// The outcome of a mode switch: the phone's `set_mode_result`, or why it was not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeReply {
    pub ok: bool,
    /// The phone's mode afterwards, when known.
    pub mode: Option<PhoneMode>,
    /// Empty when `ok`.
    pub error: String,
}

impl ModeReply {
    fn failed(mode: Option<PhoneMode>, error: &str) -> Self {
        Self {
            ok: false,
            mode,
            error: error.to_string(),
        }
    }
}

/// An error code from the phone, kept short and plain (the page looks it up).
fn error_code(s: &str) -> String {
    s.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(40)
        .collect()
}

pub fn parse_mode_reply(msg: &Value) -> ModeReply {
    let ok = msg.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let error = msg
        .get("error")
        .and_then(Value::as_str)
        .map(error_code)
        .unwrap_or_default();
    ModeReply {
        ok,
        mode: msg
            .get("mode")
            .and_then(Value::as_str)
            .and_then(PhoneMode::parse),
        error: if ok {
            String::new()
        } else if error.is_empty() {
            "failed".to_string()
        } else {
            error
        },
    }
}

/// Why a phone cannot be switched right now, if it cannot.
fn switch_blocker(connected: bool, supports_mode: bool, in_call: bool) -> Option<&'static str> {
    if !connected {
        Some("offline")
    } else if !supports_mode {
        Some("unsupported")
    } else if in_call {
        Some("in_call")
    } else {
        None
    }
}

/// `{ok, mode, error_code}` for the web console.
pub fn mode_reply_json(r: &ModeReply) -> Value {
    let error_code = if r.ok { Value::Null } else { json!(r.error) };
    json!({
        "ok": r.ok,
        "mode": r.mode.map(PhoneMode::as_str),
        "error_code": error_code,
    })
}

/// The web console's address for the phone app's "Open the web console" button,
/// from the console's address (`settings_store::effective_console_url`). None when
/// that is empty or not a web address.
pub fn phone_console_url(public_url: &str) -> Option<String> {
    let base = public_url.trim().trim_end_matches('/');
    let lower = base.to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    let host = base.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    if host.is_empty() || host.starts_with('/') || host.chars().any(char::is_whitespace) {
        return None;
    }
    let base = base.strip_suffix("/calls").unwrap_or(base);
    Some(format!("{base}/calls/"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

struct PhoneEntry {
    /// The open control connection; None after it closed.
    sink: Option<WsSink>,
    hello: PhoneHello,
    /// Last message on the control connection (ms since epoch).
    last_seen_ms: u64,
    /// Connected over the network (Wi-Fi) rather than the USB tunnel.
    wifi: bool,
    /// The connection proved itself (the link check, the pairing key or
    /// `DEVICE_TOKEN`): only then is it asked to switch modes.
    trusted: bool,
}

fn phone_json(serial: &str, p: &PhoneEntry, agent_call: bool) -> Value {
    let connected = p.sink.is_some();
    let mut v = json!({
        "serial": serial,
        "connected": connected,
        "mode": p.hello.mode.as_str(),
        "supports_mode": p.hello.supports_mode,
        "model": p.hello.model,
        "app_version": p.hello.app_version,
        "in_call": connected && (p.hello.in_call || agent_call),
        "last_seen_ms": p.last_seen_ms,
        // How it is connected now: "usb" or "wifi".
        "link": if p.wifi { "wifi" } else { "usb" },
    });
    // "untested" | "ok" | "adjusted" | "problem" | "unsupported"; absent for older apps.
    if let Some(fit) = p.hello.audio_fit {
        v["audio_fit"] = json!(fit.as_str());
    }
    v
}

/// Phones on the idle control connection: what they reported, their socket, and
/// the `set_mode` requests waiting for an answer.
#[derive(Default)]
pub struct PhoneDevices {
    phones: std::sync::Mutex<HashMap<String, PhoneEntry>>,
    /// `set_mode` id → (serial, the waiting request).
    waiting: std::sync::Mutex<HashMap<String, (String, oneshot::Sender<ModeReply>)>>,
    /// What the owner was told and answered about each phone's call audio.
    fit: crate::audio_fit::FitBook,
    /// Phones whose control connection skipped the link check (`crate::phone_link`).
    unchecked: std::sync::Mutex<std::collections::HashSet<String>>,
}

impl PhoneDevices {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Like [`PhoneDevices::new`], keeping what the owner was told and answered about each
    /// phone's call audio in `fit_file`.
    pub fn open(fit_file: std::path::PathBuf) -> Arc<Self> {
        Arc::new(Self {
            fit: crate::audio_fit::FitBook::open(fit_file),
            ..Self::default()
        })
    }

    fn phones(&self) -> std::sync::MutexGuard<'_, HashMap<String, PhoneEntry>> {
        self.phones.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn waiting(
        &self,
    ) -> std::sync::MutexGuard<'_, HashMap<String, (String, oneshot::Sender<ModeReply>)>> {
        self.waiting.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A phone said hello on its control connection. Returns the message about its call
    /// audio the owner should get now, if any.
    pub fn connected(&self, serial: &str, sink: WsSink, hello: &Value) -> Option<crate::audio_fit::Notice> {
        self.connected_as(serial, sink, hello, true)
    }

    /// [`PhoneDevices::connected`]; `trusted`: the connection proved itself
    /// (the link check, the pairing key or `DEVICE_TOKEN`). One that did not is
    /// listed but never asked to switch modes.
    pub fn connected_as(&self, serial: &str, sink: WsSink, hello: &Value, trusted: bool) -> Option<crate::audio_fit::Notice> {
        let info = parse_phone_hello(hello);
        let fit = info.audio_fit;
        info!(
            serial,
            mode = info.mode.as_str(),
            supports_mode = info.supports_mode,
            app_version = info.app_version.as_str(),
            "phone control hello"
        );
        self.phones().insert(
            serial.to_string(),
            PhoneEntry {
                sink: Some(sink),
                hello: info,
                last_seen_ms: now_ms(),
                wifi: false,
                trusted,
            },
        );
        self.fit_notice(serial, fit, None)
    }

    /// The owner's message for a phone's `audio_fit` (None for an app that sends none and
    /// for the app copy of a second user, which is not a phone of its own).
    fn fit_notice(&self, serial: &str, fit: Option<crate::uplink_health::AudioFit>, call: Option<crate::audio_fit::Call>) -> Option<crate::audio_fit::Notice> {
        if crate::calls::is_twin_serial(serial) {
            return None;
        }
        self.fit.observe(serial, fit?, call)
    }

    /// The owner heard the AI on this phone's last call. False when the phone is unknown.
    pub fn audio_heard(&self, serial: &str) -> bool {
        self.fit.heard(serial)
    }

    /// "Please test" for this phone found no notification channel: due again while it is
    /// still untested.
    pub fn fit_test_unsent(&self, serial: &str) -> bool {
        self.fit.test_unsent(serial)
    }

    /// Whether the phone's control connection came over the network (Wi-Fi).
    pub fn set_wifi(&self, serial: &str, wifi: bool) {
        if let Some(p) = self.phones().get_mut(serial) {
            p.wifi = wifi;
        }
    }

    fn unchecked(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<String>> {
        self.unchecked.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether the phone's control connection passed the link check (or came
    /// with the pairing key over Wi-Fi). False: the console asks for an app update.
    pub fn set_link_checked(&self, serial: &str, checked: bool) {
        if checked {
            self.unchecked().remove(serial);
        } else {
            self.unchecked().insert(serial.to_string());
        }
    }

    /// Phones connected over Wi-Fi now (for `/health`).
    pub fn wifi_count(&self) -> usize {
        self.phones()
            .iter()
            .filter(|(serial, p)| p.sink.is_some() && p.wifi && !crate::calls::is_twin_serial(serial))
            .count()
    }

    /// The control connection closed. Ignored when the phone already reconnected.
    pub fn disconnected(&self, serial: &str, sink: &WsSink) {
        {
            let mut phones = self.phones();
            let Some(p) = phones.get_mut(serial) else {
                return;
            };
            if !p.sink.as_ref().is_some_and(|s| Arc::ptr_eq(s, sink)) {
                return;
            }
            p.sink = None;
            p.hello.in_call = false;
            p.last_seen_ms = now_ms();
        }
        // A request still waiting for this phone keeps waiting: the phone app may be
        // stopped by the switch itself and send the result after it reconnects.
    }

    /// Any message on the control connection.
    pub fn touch(&self, serial: &str) {
        if let Some(p) = self.phones().get_mut(serial) {
            p.last_seen_ms = now_ms();
        }
    }

    /// `status`: the phone's mode or call state changed.
    pub fn on_status(&self, serial: &str, msg: &Value) {
        let mut phones = self.phones();
        let Some(p) = phones.get_mut(serial) else {
            return;
        };
        if let Some(mode) = msg
            .get("mode")
            .and_then(Value::as_str)
            .and_then(PhoneMode::parse)
        {
            p.hello.mode = mode;
            p.hello.supports_mode = true;
        }
        if let Some(in_call) = msg.get("in_call").and_then(Value::as_bool) {
            p.hello.in_call = in_call;
        }
        p.last_seen_ms = now_ms();
    }

    /// `uplink_health` or `uplink_fit_result`: the phone's latest `audio_fit`. A message
    /// without a known value changes nothing. Returns the message about its call audio the
    /// owner should get now, if any.
    pub fn on_audio_fit(&self, serial: &str, msg: &Value) -> Option<crate::audio_fit::Notice> {
        let fit = crate::uplink_health::AudioFit::from_msg(msg)?;
        {
            let mut phones = self.phones();
            phones.get_mut(serial)?.hello.audio_fit = Some(fit);
        }
        // A report after a call says whether the AI's voice played in it, whether the phone
        // can switch settings at all, and whether its fit is still the owner's report.
        let call = (msg.get("type").and_then(Value::as_str) == Some("uplink_health")).then(|| crate::audio_fit::Call {
            live: msg.get("live").and_then(Value::as_bool).unwrap_or(false),
            owner_report: msg.get("reason").and_then(Value::as_str) == Some("owner_report"),
            measure_only: msg.get("measure_only").and_then(Value::as_bool).unwrap_or(false),
        });
        self.fit_notice(serial, Some(fit), call)
    }

    /// Tell a connected phone the caller did not hear the AI (`uplink_fit`): it stores
    /// problem and starts its next call with the next settings. Err("offline") when the
    /// phone has no open control connection, Err("unsupported") for an app that never
    /// reported `audio_fit` (it would ignore the message).
    pub async fn mark_audio_problem(&self, serial: &str) -> Result<(), &'static str> {
        let sink = {
            let phones = self.phones();
            let Some(p) = phones.get(serial) else {
                return Err("offline");
            };
            let Some(sink) = p.sink.clone() else {
                return Err("offline");
            };
            if p.hello.audio_fit.is_none() {
                return Err("unsupported");
            }
            sink
        };
        let id = uuid::Uuid::new_v4().to_string();
        if let Err(e) =
            crate::callback::send_ws_json(&sink, crate::uplink_health::mark_problem_command(&id)).await
        {
            tracing::warn!("uplink_fit send failed serial={serial}: {e:#}");
            return Err("offline");
        }
        if let Some(p) = self.phones().get_mut(serial) {
            p.hello.audio_fit = Some(crate::uplink_health::AudioFit::Problem);
        }
        // The owner said it: no message for it, and the console asks to test again.
        self.fit_notice(serial, Some(crate::uplink_health::AudioFit::Problem), None);
        self.fit.did_not_hear(serial);
        info!(serial, id = id.as_str(), "uplink_fit problem sent");
        Ok(())
    }

    /// `set_mode_result`: hand it to the request waiting for it.
    pub fn on_mode_reply(&self, serial: &str, msg: &Value) {
        let reply = parse_mode_reply(msg);
        if let Some(mode) = reply.mode {
            if let Some(p) = self.phones().get_mut(serial) {
                p.hello.mode = mode;
                p.hello.supports_mode = true;
            }
        }
        let id = msg.get("id").and_then(Value::as_str).unwrap_or("");
        let waiter = {
            let mut waiting = self.waiting();
            let ours = waiting.get(id).is_some_and(|entry| entry.0 == serial);
            if ours {
                waiting.remove(id)
            } else {
                None
            }
        };
        match waiter {
            Some((_, tx)) => {
                let _ = tx.send(reply);
            }
            None => info!(serial, id, "set_mode_result without a waiting request"),
        }
    }

    /// The phone's mode while it is connected.
    pub fn mode_of(&self, serial: &str) -> Option<PhoneMode> {
        self.phones()
            .get(serial)
            .filter(|p| p.sink.is_some())
            .map(|p| p.hello.mode)
    }

    /// The connected phone said a call rings or is up on it.
    pub fn in_call(&self, serial: &str) -> bool {
        self.phones()
            .get(serial)
            .is_some_and(|p| p.sink.is_some() && p.hello.in_call)
    }

    /// Some connected phone said a call rings or is up on it.
    pub fn any_in_call(&self) -> bool {
        self.phones().values().any(|p| p.sink.is_some() && p.hello.in_call)
    }

    /// Every phone seen since the agent started.
    pub fn serials(&self) -> Vec<String> {
        self.phones().keys().cloned().collect()
    }

    /// Whether the phone currently holds an open control connection here.
    pub fn is_connected(&self, serial: &str) -> bool {
        self.phones()
            .get(serial)
            .is_some_and(|p| p.sink.is_some())
    }

    /// The model the phone reported in its last hello, when it did.
    pub fn model_of(&self, serial: &str) -> Option<String> {
        self.phones()
            .get(serial)
            .map(|p| p.hello.model.trim().to_string())
            .filter(|m| !m.is_empty())
    }

    /// Forget an offline phone from `PhoneDevices`. Returns `Err("online")` if
    /// its control connection is still open, `Ok(true)` if removed, `Ok(false)`
    /// if not present.
    pub fn forget(&self, serial: &str) -> Result<bool, &'static str> {
        let mut phones = self.phones();
        if phones.get(serial).is_some_and(|p| p.sink.is_some()) {
            return Err("online");
        }
        let removed = phones.remove(serial).is_some();
        drop(phones);
        Ok(self.fit.forget(serial) | removed)
    }

    /// Connected phones in normal-phone mode: the AI does not answer their calls.
    pub fn normal_mode_serials(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .phones()
            .iter()
            .filter(|(serial, p)| {
                p.sink.is_some()
                    && p.hello.mode == PhoneMode::Normal
                    && !crate::calls::is_twin_serial(serial)
            })
            .map(|(serial, _)| serial.clone())
            .collect();
        v.sort();
        v
    }

    /// Every phone seen since the agent started (System view), sorted by serial.
    /// `agent_calls`: serials with a call the agent is handling now.
    pub fn list_json(&self, agent_calls: &[String]) -> Vec<Value> {
        let phones = self.phones();
        let mut serials: Vec<&String> = phones
            .keys()
            .filter(|serial| !crate::calls::is_twin_serial(serial))
            .collect();
        serials.sort();
        serials
            .into_iter()
            .filter_map(|serial| {
                phones.get(serial).map(|p| {
                    let mut v = phone_json(serial, p, agent_calls.iter().any(|s| s == serial));
                    // Only when true: the owner has not answered "did you hear the AI?" yet;
                    // said no and the next call is the test of other settings (`retest`); or
                    // said no on a phone that cannot switch settings (`noted`).
                    let view = self.fit.view(serial);
                    if view.ask {
                        v["audio_fit_ask"] = json!(true);
                    }
                    if view.retest {
                        v["audio_fit_retest"] = json!(true);
                    }
                    if view.noted {
                        v["audio_fit_noted"] = json!(true);
                    }
                    // Only when false: on this computer without the link check (an older app).
                    if self.unchecked().contains(serial.as_str()) {
                        v["link_checked"] = json!(false);
                    }
                    v
                })
            })
            .collect()
    }

    /// Ask the phone to switch and wait for its answer (at most [`SET_MODE_TIMEOUT`]).
    /// `agent_call`: the agent is handling a call on this phone right now.
    pub async fn set_mode(&self, serial: &str, mode: PhoneMode, agent_call: bool) -> ModeReply {
        let (sink, current) = {
            let phones = self.phones();
            let Some(p) = phones.get(serial) else {
                return ModeReply::failed(None, "offline");
            };
            let current = Some(p.hello.mode);
            if let Some(code) = switch_blocker(
                p.sink.is_some(),
                p.hello.supports_mode,
                p.hello.in_call || agent_call,
            ) {
                return ModeReply::failed(current, code);
            }
            // A connection that never proved itself (an app without the link
            // check) is not told to switch: that is for the owner's phone only.
            if !p.trusted {
                tracing::warn!("set_mode not sent to {serial}: its connection skipped the link check");
                return ModeReply::failed(current, "unsupported");
            }
            match p.sink.clone() {
                Some(sink) => (sink, current),
                None => return ModeReply::failed(current, "offline"),
            }
        };
        let id = uuid::Uuid::new_v4().to_string();
        let (tx, rx) = oneshot::channel();
        self.waiting().insert(id.clone(), (serial.to_string(), tx));
        let payload = json!({"type": "set_mode", "mode": mode.as_str(), "id": id});
        if let Err(e) = crate::callback::send_ws_json(&sink, payload).await {
            self.waiting().remove(&id);
            tracing::warn!("set_mode send failed serial={serial}: {e:#}");
            return ModeReply::failed(current, "offline");
        }
        info!(serial, mode = mode.as_str(), id = id.as_str(), "set_mode sent");
        match tokio::time::timeout(SET_MODE_TIMEOUT, rx).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(_)) => ModeReply::failed(current, "offline"),
            Err(_) => {
                self.waiting().remove(&id);
                // No answer yet: the switch may still finish (the page says the result is
                // not confirmed). Report the mode the phone last told us.
                let last = self.phones().get(serial).map(|p| p.hello.mode).or(current);
                ModeReply::failed(last, "timeout")
            }
        }
    }
}

/// The body of `POST /api/devices/{serial}/mode`, `{"mode": "ai" | "normal"}`.
/// Err is the error code of the 400 answer: `bad_request` (not JSON, no `mode`) or
/// `invalid_mode`. Parsed here so every error is the same JSON shape.
pub fn parse_mode_body(body: &[u8]) -> Result<PhoneMode, &'static str> {
    let v: Value = serde_json::from_slice(body).map_err(|_| "bad_request")?;
    let mode = v.get("mode").and_then(Value::as_str).ok_or("bad_request")?;
    PhoneMode::parse(mode).ok_or("invalid_mode")
}

fn mode_bad_request(code: &str, message: &str) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(json!({"ok": false, "mode": null, "error_code": code, "error": message})),
    )
        .into_response()
}

fn is_json_request(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(';').next().unwrap_or("").trim().eq_ignore_ascii_case("application/json"))
        .unwrap_or(false)
}

/// Switch one phone between "the AI answers" and "normal phone".
async fn device_mode(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(serial): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&serial) {
        return mode_bad_request("bad_request", "invalid phone serial");
    }
    // Only JSON: a cross-site form or no-cors fetch cannot send that without a CORS
    // preflight, which this server never answers, so other web pages cannot switch
    // phones from a browser on the same network.
    if !is_json_request(&headers) {
        return mode_bad_request("bad_request", "Content-Type must be application/json");
    }
    let mode = match parse_mode_body(&body) {
        Ok(mode) => mode,
        Err(code) => return mode_bad_request(code, "the body must be {\"mode\": \"ai\"} or {\"mode\": \"normal\"}"),
    };
    let agent_call = state
        .store
        .live_calls()
        .await
        .iter()
        .any(|c| c.serial == serial);
    let reply = state.phones.set_mode(&serial, mode, agent_call).await;
    info!(
        serial = serial.as_str(),
        target = mode.as_str(),
        ok = reply.ok,
        error = reply.error.as_str(),
        "phone mode switch"
    );
    Json(mode_reply_json(&reply)).into_response()
}

/// `POST /api/devices/{serial}/audio-problem`: the owner says the caller did not hear the
/// AI on this phone. The phone stores `audio_fit` problem and starts its next call with
/// the next settings. JSON only (any body, e.g. `{}`), for the same cross-site reason as
/// the mode switch. Answers `{ok, audio_fit}`, or 409 with `code` `offline` (no open
/// control connection) or `unsupported` (an app that never reported `audio_fit`).
async fn device_audio_problem(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(serial): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&serial) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_serial", "invalid phone serial");
    }
    if !is_json_request(&headers) {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/json");
    }
    match state.phones.mark_audio_problem(&serial).await {
        Ok(()) => Json(json!({"ok": true, "audio_fit": "problem"})).into_response(),
        Err(code) => api_error(StatusCode::CONFLICT, code, "the phone cannot take this now"),
    }
}

/// `POST /api/devices/{serial}/audio-heard`: the owner heard the AI on this phone, so the
/// console stops asking until the phone is untested again (a system update). JSON only
/// (any body, e.g. `{}`). Answers `{ok}`, or 404 `not_found` for a phone that never
/// reported `audio_fit`.
async fn device_audio_heard(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(serial): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&serial) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_serial", "invalid phone serial");
    }
    if !is_json_request(&headers) {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/json");
    }
    if state.phones.audio_heard(&serial) {
        Json(json!({"ok": true})).into_response()
    } else {
        api_error(StatusCode::NOT_FOUND, "not_found", "no call audio state for this phone")
    }
}

/// `POST /api/phone-pairing/renew`, "Pair phones again": a new pairing key
/// replaces the old one and the phones on Wi-Fi are dropped; each one is
/// plugged in by USB once more to get the new key. The key is never returned.
async fn phone_pairing_renew(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    phone_pairing_renew_with(&state.settings, &headers, &query, crate::phone_wifi::pairing())
}

fn phone_pairing_renew_with(
    settings: &Settings,
    headers: &HeaderMap,
    query: &TokenQuery,
    pairing: &crate::phone_wifi::Pairing,
) -> Response {
    if !token_ok(settings, headers, query) {
        return unauthorized();
    }
    if !is_json_request(headers) {
        return json_required();
    }
    match pairing.renew() {
        Ok(()) => {
            // The link key goes too; plugged-in phones are given the new one.
            if let Err(e) = crate::phone_link::link().renew() {
                tracing::warn!("phones paired again, but the new link key could not be saved: {e}");
            }
            info!("phones paired again: the phones on Wi-Fi must be plugged in by USB once more");
            Json(json!({"ok": true})).into_response()
        }
        Err(e) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "save_failed",
            format!("the new pairing could not be saved: {e}"),
        ),
    }
}

/// `POST /api/phone-pairing/code`, "Get a pairing code": a 6-digit code for
/// pairing a phone by IP address ([`crate::phone_wifi::PairCodes`]); a new one
/// replaces the one before. With it, the agent's LAN address for the console to
/// offer when it was opened as `localhost` or `bageo.local` (none in a container).
async fn phone_pairing_code(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
) -> Response {
    let on = state.settings_store.snapshot().phone_wifi;
    let here = crate::lan::from_this_computer(&ext, &headers);
    // A code is a way to the pairing key, which makes a trusted phone that
    // neither a new password nor signing everyone out sends away: only with
    // the console password itself on the request, not a sign-in cookie alone.
    let has_password = !crate::settings_store::active_ui_token(&state.settings.calls_ui_token).trim().is_empty();
    if has_password
        && token_ok(&state.settings, &headers, &query)
        && !crate::lan::in_app(&ext)
        && !password_ok_parts(&state.settings, &headers, query.token.as_deref())
    {
        return current_password_needed();
    }
    let tls_ready = crate::wifi_tls::current().is_some();
    phone_pairing_code_with(&state.settings, &headers, &query, on, here, crate::phone_wifi::codes(), tls_ready)
}

/// `from_here`: the request comes from the computer Bageo runs on. Without a
/// console password only that computer may get a code (a code is a way to the
/// pairing key, so the open console of a container must not hand it to anyone
/// on the network). `tls_ready`: Bageo has the certificate the phone pairs
/// over; without it no code is made (it could not be used) and the console
/// shows why (`tls_unavailable`).
#[allow(clippy::too_many_arguments)]
fn phone_pairing_code_with(
    settings: &Settings,
    headers: &HeaderMap,
    query: &TokenQuery,
    phone_wifi_on: bool,
    from_here: bool,
    codes: &crate::phone_wifi::PairCodes,
    tls_ready: bool,
) -> Response {
    if !token_ok(settings, headers, query) {
        return unauthorized();
    }
    if !is_json_request(headers) {
        return json_required();
    }
    let has_password = !crate::settings_store::active_ui_token(&settings.calls_ui_token).trim().is_empty();
    if !has_password && !from_here {
        return api_error(
            StatusCode::FORBIDDEN,
            "need_password",
            "set a console password first to get a pairing code from another device",
        );
    }
    if !phone_wifi_on {
        return api_error(StatusCode::CONFLICT, "phone_wifi_off", "phones over Wi-Fi are turned off");
    }
    if !tls_ready {
        return api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "tls_unavailable",
            "Bageo has no TLS certificate for phones; see its log",
        );
    }
    let code = codes.issue(std::time::Instant::now());
    let in_container = crate::settings_store::in_container();
    let lan_ips: Vec<String> = if in_container {
        Vec::new()
    } else {
        crate::mdns::lan_ipv4().map(|ip| ip.to_string()).into_iter().collect()
    };
    info!("phone pairing: a pairing code was made (good for 10 minutes)");
    Json(json!({
        "ok": true,
        "code": code,
        "expires_in": crate::phone_wifi::CODE_TTL.as_secs(),
        "port": settings.port,
        "lan_ips": lan_ips,
        "in_container": in_container,
    }))
    .into_response()
}

/// `GET /api/phone-pairing/code`: whether the code shown is still in use, and
/// whether an app too old to pair sent it and so voided it (the console then asks the owner
/// to update the app, until a new code is made): `{ok, active, old_app}`. The code is not returned.
async fn phone_pairing_status(State(state): State<CallsState>, headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    phone_pairing_status_with(&state.settings, &headers, &query, crate::phone_wifi::codes())
}

fn phone_pairing_status_with(
    settings: &Settings,
    headers: &HeaderMap,
    query: &TokenQuery,
    codes: &crate::phone_wifi::PairCodes,
) -> Response {
    if !token_ok(settings, headers, query) {
        return unauthorized();
    }
    let (active, old_app) = codes.status(std::time::Instant::now());
    Json(json!({"ok": true, "active": active, "old_app": old_app})).into_response()
}

/// `DELETE /api/devices/{serial}`: forget an offline phone from `PhoneDevices`,
/// `notify` labels, `phone_sims.json`, and `settings.json` (`device_labels`),
/// keeping past call records intact. Connected or busy phones are refused.
async fn device_delete(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(serial): Path<String>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !task_id_safe(&serial) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_serial", "invalid phone serial");
    }
    let connected = state.control.connected_serials().await;
    if connected.iter().any(|s| s == &serial) || state.phones.is_connected(&serial) {
        return api_error(
            StatusCode::CONFLICT,
            "device_online",
            "cannot remove a connected phone",
        );
    }
    let in_call = state
        .store
        .live_calls()
        .await
        .iter()
        .any(|c| c.serial == serial)
        || state.phones.in_call(&serial)
        || crate::appointments::outbound_busy_on(&serial);
    if in_call {
        return api_error(
            StatusCode::CONFLICT,
            "device_in_call",
            "cannot remove a phone while a call is in progress",
        );
    }
    let from_phones = match state.phones.forget(&serial) {
        Ok(v) => v,
        Err(_) => {
            return api_error(
                StatusCode::CONFLICT,
                "device_online",
                "cannot remove a connected phone",
            )
        }
    };
    let from_label = match state.settings_store.remove_device_label(&serial) {
        Ok(v) => v,
        Err(e) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "save_failed",
                format!("{e:#}"),
            )
        }
    };
    let from_notify = crate::notify::forget_device(&serial);
    let from_sims =
        state.errands.sims.forget_phone(&serial) | crate::errands::forget_phone_sims(&serial);
    if !(from_phones || from_label || from_notify || from_sims) {
        return api_error(StatusCode::NOT_FOUND, "not_found", "phone not found");
    }
    info!(serial = serial.as_str(), "offline phone forgotten");
    Json(json!({"ok": true, "serial": serial})).into_response()
}

/// `PUT /api/devices/{serial}/sim-number`: save (or clear when `number` is empty)
/// the owner-entered phone number for a SIM on `serial` (`sub_id >= 0`, or `-1`
/// when the phone has not reported a SIM list yet).
async fn device_sim_number(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(serial): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&serial) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_serial", "invalid phone serial");
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "invalid JSON body");
    };
    let sub_id = v.get("sub_id").and_then(Value::as_i64).unwrap_or(-1);
    let number = match v.get("number") {
        None | Some(Value::Null) => "",
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return api_error(StatusCode::BAD_REQUEST, "bad_number", "number must be a string"),
    };
    let country_hint = v.get("country").and_then(Value::as_str);
    let default_country = state.settings_store.snapshot().default_region().to_string();
    let hint = country_hint.unwrap_or(&default_country);
    match state.errands.sims.set_number(&serial, sub_id, Some(hint), number) {
        Ok(sims) => {
            info!(serial = serial.as_str(), sub_id, cleared = number.trim().is_empty(), "phone SIM number updated");
            Json(json!({"ok": true, "serial": serial, "sims": sims})).into_response()
        }
        Err("sim_not_found") => api_error(StatusCode::NOT_FOUND, "sim_not_found", "SIM not found on this phone"),
        Err(code) => api_error(StatusCode::BAD_REQUEST, code, "invalid phone number"),
    }
}

/// Tasks tab: prefer TaskStore (canonical); snake_case status. An appointment's
/// task also says where its text goes out by default (`sms_route`).
async fn tasks_list(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let rt = state.settings_store.snapshot();
    let mut tasks = Vec::new();
    for t in state.task_store.list(200).await {
        let mut v = task_json(&t, &rt);
        // An appointment kept after its call was deleted: no page to open.
        if t.appointment.is_some() && state.store.get(&t.call_id).await.is_none() {
            v["call_gone"] = json!(true);
        }
        tasks.push(v);
    }
    Json(json!({"ok": true, "tasks": tasks})).into_response()
}

async fn tasks_confirm(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // JSON only, like the phone mode switch: other web pages cannot confirm a
    // task (write the calendar, text a caller) from a browser on the network.
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid task id");
    }
    let change = match parse_change_body(&body) {
        Ok(change) => change,
        Err(code) => return api_error(StatusCode::BAD_REQUEST, code, "the body must be {} or {\"reply\": \"sms\" | \"call\" | \"none\", \"force\": true}"),
    };
    let rt = state.settings_store.snapshot();
    if let Some(r) = appointment_decision(&state, &rt, &id, true, change).await {
        return r;
    }
    match on_confirm(
        &state.http,
        &rt,
        &state.task_store,
        &id,
        Some(state.control.as_ref()),
    )
    .await
    {
        Ok(task) => Json(json!({"ok": true, "task": task})).into_response(),
        Err(e) => fulfill_err_response(e),
    }
}

async fn tasks_ignore(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid task id");
    }
    let change = match parse_change_body(&body) {
        Ok(change) => change,
        Err(code) => return api_error(StatusCode::BAD_REQUEST, code, "the body must be {} or {\"reply\": \"sms\" | \"call\" | \"none\"}"),
    };
    let rt = state.settings_store.snapshot();
    if let Some(r) = appointment_decision(&state, &rt, &id, false, change).await {
        return r;
    }
    match on_ignore(&state.task_store, &id).await {
        Ok(task) => Json(json!({"ok": true, "task": task})).into_response(),
        Err(e) => fulfill_err_response(e),
    }
}

/// HTTP 400 for a task decision without `Content-Type: application/json`.
fn json_required() -> Response {
    api_error(StatusCode::BAD_REQUEST, "bad_request", "Content-Type must be application/json")
}

/// HTTP 409 for an errand's call asked to be translated by the summary
/// service: nothing of it is sent there (plan §14.0); the phone translates
/// it on the device, or it is read as said.
fn errand_no_service() -> Response {
    api_error(StatusCode::CONFLICT, "errand_no_service", "an errand call is not sent to the translation service; translate it on the device")
}

/// The body of `POST /api/appointments/{id}/retry-sms`: empty, `{}` or
/// `{"serial": "<phone>"}`, the phone to send from (empty or none: the one that
/// took the call). Err is the 400 answer's code: `bad_request` (not a JSON
/// object, `serial` not a string) or `invalid_serial`.
pub fn parse_retry_body(body: &[u8]) -> Result<Option<String>, &'static str> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let v: Value = serde_json::from_slice(body).map_err(|_| "bad_request")?;
    let obj = v.as_object().ok_or("bad_request")?;
    match obj.get("serial") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) if task_id_safe(s.trim()) => Ok(Some(s.trim().to_string())),
        Some(Value::String(_)) => Err("invalid_serial"),
        Some(_) => Err("bad_request"),
    }
}

/// Text the caller of a decided appointment again, when the text did not go
/// out (or it is not known whether it did): `{ok, sms, message}` — `ok` when it
/// was sent, `sms` the new code ([`crate::appointments::Appointment::sms`]),
/// `message` what happened in the owner's words. Waiting, already sent or
/// never to be sent: HTTP 409 `sms_not_retryable` with the code it has.
async fn appointment_retry_sms(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path(id): Path<String>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // JSON only, like a decision: other web pages cannot text a caller from a
    // browser on the network.
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "invalid_id", "invalid task id");
    }
    let serial = match parse_retry_body(&body) {
        Ok(serial) => serial,
        Err(code) => return api_error(StatusCode::BAD_REQUEST, code, "the body must be {} or {\"serial\": \"<phone>\"}"),
    };
    let is_appointment = state
        .task_store
        .get(&id)
        .await
        .is_some_and(|t| t.appointment.is_some());
    if !is_appointment {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({"ok": false, "error": "appointment not found", "code": "task_not_found"})),
        )
            .into_response();
    }
    let rt = state.settings_store.snapshot();
    match crate::appointments::retry_sms(
        &rt,
        &state.task_store,
        &state.store,
        Some(state.control.as_ref()),
        &id,
        serial.as_deref(),
    )
    .await
    {
        Ok(crate::appointments::RetrySms::Tried { sms, line, .. }) => {
            info!(task_id = id.as_str(), sms = sms.as_str(), "appointment sms retried");
            Json(json!({"ok": sms == "sent", "sms": sms, "message": line})).into_response()
        }
        Ok(crate::appointments::RetrySms::Limited { sms, why }) => (
            StatusCode::CONFLICT,
            Json(json!({"ok": false, "sms": sms, "code": why.code(), "error": crate::appointments::refusal_text(why, None)})),
        )
            .into_response(),
        Ok(crate::appointments::RetrySms::NotAllowed { sms }) => (
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "sms": sms,
                "code": "sms_not_retryable",
                "error": "only a confirmed or declined appointment whose text did not go out can be texted again",
            })),
        )
            .into_response(),
        Err(e) => fulfill_err_response(e),
    }
}

/// An appointment task (the AI took it on a call) is confirmed or declined by
/// [`crate::appointments::decide_on_page`] (the caller told the way `reply`
/// says, else the default; the Telegram card's buttons taken off); None for
/// any other task. With the phone's calendar a decision may not go through
/// ([`change_refused`]).
async fn appointment_decision(
    state: &CallsState,
    rt: &crate::settings_store::RuntimeSettings,
    id: &str,
    confirm: bool,
    change: ChangeBody,
) -> Option<Response> {
    use crate::appointments::{Decision, Refusal};
    let task = state.task_store.get(id).await?;
    task.appointment.as_ref()?;
    let console = crate::settings_store::effective_console_url(&rt.effective(&state.settings));
    let owner = appointment_owner(state, rt, &console);
    let done = crate::appointments::decide_on_page(&state.http, &owner, id, confirm, change.reply, Some(change.force)).await;
    Some(match done {
        Ok((task, message, Decision::Refused(why))) => change_refused(&owner, id, why, &message, Some(task_json(&task, rt))).await,
        Ok((task, message, Decision::Already)) if rt.appointment_calendar => {
            change_refused(&owner, id, Refusal::AlreadyDecided, &message, Some(task_json(&task, rt))).await
        }
        Ok((task, message, _)) => {
            let booking = owner.booking(id).await;
            Json(json!({"ok": true, "task": task_json(&task, rt), "message": message, "notice": notice_of(&booking), "booking": booking})).into_response()
        }
        Err(e) => fulfill_err_response(e),
    })
}

fn appointment_owner<'a>(state: &'a CallsState, rt: &'a crate::settings_store::RuntimeSettings, console: &'a str) -> crate::appointments::Owner<'a> {
    crate::appointments::Owner {
        rt,
        console,
        store: &state.task_store,
        calls: &state.store,
        control: Some(state.control.as_ref()),
    }
}

/// `{way, result}` of a booking's last word to its caller.
fn notice_of(booking: &Value) -> Value {
    match &booking["notice"] {
        Value::Null => json!({ "way": "none", "result": "" }),
        n => json!({ "way": n["way"], "result": n["result"] }),
    }
}

/// A change that did not happen: `{ok: false, error: <code>}` with what to tell
/// the owner and the booking as it is.
async fn change_refused(owner: &crate::appointments::Owner<'_>, id: &str, why: crate::appointments::Refusal, message: &str, task: Option<Value>) -> Response {
    use crate::appointments::Refusal;
    let status = match why {
        Refusal::NotFound => StatusCode::NOT_FOUND,
        Refusal::BadRequest => StatusCode::BAD_REQUEST,
        _ => StatusCode::CONFLICT,
    };
    let mut body = json!({"ok": false, "error": why.code(), "code": why.code(), "message": message, "booking": owner.booking(id).await});
    if let Some(task) = task {
        body["task"] = task;
    }
    (status, Json(body)).into_response()
}

/// The bookings page's list ([`crate::appointments::Owner::bookings`]).
async fn bookings_list(State(state): State<CallsState>, headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    let rt = state.settings_store.snapshot();
    let mut list = appointment_owner(&state, &rt, "").bookings().await;
    for b in list["bookings"].as_array_mut().into_iter().flatten() {
        if state.store.get(b["call_id"].as_str().unwrap_or_default()).await.is_none() {
            b["call_id"] = json!("");
        }
    }
    Json(list).into_response()
}

/// The days off as the bookings page shows them; `pending`: appointments still
/// to be cancelled for one.
fn closures_json(state: &CallsState) -> Value {
    let file = crate::closures::path(state.task_store.root());
    let list: Vec<Value> = crate::closures::list(&file, chrono::Local::now().date_naive())
        .iter()
        .map(|c| json!({"id": c.id, "from": c.from, "to": c.to, "pending": c.cancel.len(), "reason": c.reason}))
        .collect();
    json!({"ok": true, "closures": list})
}

async fn closures_list(State(state): State<CallsState>, headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    Json(closures_json(&state)).into_response()
}

#[derive(serde::Deserialize)]
struct NewClosure {
    from: String,
    to: String,
    /// Cancel what is booked on those days and tell the callers.
    #[serde(default)]
    cancel: bool,
    /// Why, when the owner said. Absent: the new period has none, and no
    /// period already saved loses the reason it has.
    #[serde(default)]
    reason: Option<String>,
}

#[derive(serde::Deserialize)]
struct EndClosure {
    id: String,
}

/// `POST {from, to, cancel?}` adds days off; they refuse new bookings from
/// then on, and the cancelling goes on by itself.
async fn closures_add(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // JSON only, like a cancellation.
    if !is_json_request(&headers) {
        return json_required();
    }
    let Ok(new) = serde_json::from_slice::<NewClosure>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let now = chrono::Local::now().naive_local();
    let cancel = if new.cancel {
        crate::closures::affected(&state.task_store.list(0).await, &new.from, &new.to, now)
    } else {
        Vec::new()
    };
    let cancels = !cancel.is_empty();
    let file = crate::closures::path(state.task_store.root());
    match crate::closures::add_with_reason(&file, &new.from, &new.to, new.reason.as_deref(), cancel, now.date()) {
        Ok(Ok(_)) => {}
        Ok(Err(why)) => return api_error(StatusCode::BAD_REQUEST, why.code(), why.code()),
        Err(e) => {
            tracing::warn!("time off not saved: {e}");
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, "not_saved", "not saved");
        }
    }
    if cancels {
        let state = state.clone();
        tokio::spawn(async move {
            let rt = state.settings_store.snapshot();
            let console = crate::settings_store::effective_console_url(&rt.effective(&state.settings));
            crate::closures::run(&appointment_owner(&state, &rt, &console), &state.http).await;
        });
    }
    Json(closures_json(&state)).into_response()
}

/// `DELETE {id}` ends days off early; what was cancelled stays cancelled.
async fn closures_end(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let Ok(end) = serde_json::from_slice::<EndClosure>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let file = crate::closures::path(state.task_store.root());
    if let Err(e) = crate::closures::remove(&file, &end.id, chrono::Local::now().date_naive()) {
        tracing::warn!("time off not saved: {e}");
        return api_error(StatusCode::INTERNAL_SERVER_ERROR, "not_saved", "not saved");
    }
    Json(closures_json(&state)).into_response()
}

/// `PUT {id, reason?}` sets why one period is off. No `reason` key: nothing is
/// cleared (an old bookings page does not send this). `""` or `null` clears it.
async fn closures_reason(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let Some(id) = v.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let Some(obj) = v.as_object() else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    if !obj.contains_key("reason") {
        return Json(closures_json(&state)).into_response();
    }
    let raw = match v.get("reason") {
        Some(Value::Null) => "",
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request"),
        None => "",
    };
    let file = crate::closures::path(state.task_store.root());
    match crate::closures::set_reason(&file, id, Some(raw), chrono::Local::now().date_naive()) {
        Ok(true) => Json(closures_json(&state)).into_response(),
        Ok(false) => api_error(StatusCode::NOT_FOUND, "not_found", "not found"),
        Err(e) => {
            tracing::warn!("time off not saved: {e}");
            api_error(StatusCode::INTERNAL_SERVER_ERROR, "not_saved", "not saved")
        }
    }
}

/// What the owner has put into the computer's calendar ([`crate::own_events`]).
fn own_events_json(state: &CallsState) -> Value {
    let file = crate::own_events::path(state.task_store.root());
    let mut out = json!({"ok": true, "events": crate::own_events::list(&file, chrono::Local::now().naive_local())});
    out["unreadable"] = json!(state.task_store.desk().unread());
    out
}

/// Signed in, and the calendar is this computer's: on the phone there is none of it.
fn own_events_refused(state: &CallsState, headers: &HeaderMap, query: &TokenQuery) -> Option<Response> {
    if !token_ok(&state.settings, headers, query) {
        return Some(unauthorized());
    }
    (!state.task_store.desk().is_here()).then(|| api_error(StatusCode::NOT_FOUND, "not_found", "not found"))
}

fn own_event_bad(bad: crate::own_events::Bad) -> Response {
    let status = if bad == crate::own_events::Bad::NotFound { StatusCode::NOT_FOUND } else { StatusCode::BAD_REQUEST };
    api_error(status, bad.code(), bad.code())
}

fn own_events_not_saved(e: std::io::Error) -> Response {
    tracing::warn!("the owner's own events not saved: {e}");
    api_error(StatusCode::INTERNAL_SERVER_ERROR, "not_saved", "not saved")
}

async fn own_events_list(State(state): State<CallsState>, headers: HeaderMap, Query(query): Query<TokenQuery>) -> Response {
    own_events_refused(&state, &headers, &query).unwrap_or_else(|| Json(own_events_json(&state)).into_response())
}

#[derive(serde::Deserialize)]
struct PutOwnEvent {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    start: String,
    end: String,
    #[serde(default)]
    all_day: bool,
    #[serde(default)]
    force: bool,
}

/// `POST {id?, title, start, end, all_day, force?}`: 409 `conflict` with whom it is over.
async fn own_events_put(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    use crate::appointments::OwnPut;
    if let Some(refused) = own_events_refused(&state, &headers, &query) {
        return refused;
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let Ok(new) = serde_json::from_slice::<PutOwnEvent>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let event = crate::own_events::OwnEvent {
        id: new.id.unwrap_or_default(),
        title: new.title.unwrap_or_default(),
        start: new.start,
        end: new.end,
        all_day: new.all_day,
    };
    let rt = state.settings_store.snapshot();
    match appointment_owner(&state, &rt, "").put_own(event, new.force).await {
        Ok(OwnPut::Kept(event)) => {
            let mut out = own_events_json(&state);
            out["event"] = json!(event);
            Json(out).into_response()
        }
        Ok(OwnPut::Conflict(with)) => (StatusCode::CONFLICT, Json(json!({"ok": false, "code": "conflict", "error": "conflict", "with": with}))).into_response(),
        Ok(OwnPut::Bad(bad)) => own_event_bad(bad),
        Err(e) => own_events_not_saved(e),
    }
}

/// `POST {}`: the owner has looked at what did not read.
async fn own_events_seen(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if let Some(refused) = own_events_refused(&state, &headers, &query) {
        return refused;
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    if serde_json::from_slice::<serde_json::Map<String, Value>>(&body).is_err() {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    }
    crate::own_events::seen(&crate::own_events::path(state.task_store.root()));
    Json(own_events_json(&state)).into_response()
}

/// `DELETE {id}`.
async fn own_events_remove(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    body: axum::body::Bytes,
) -> Response {
    if let Some(refused) = own_events_refused(&state, &headers, &query) {
        return refused;
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    let Ok(gone) = serde_json::from_slice::<EndClosure>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let file = crate::own_events::path(state.task_store.root());
    let unread = crate::own_events::noted(&file);
    match crate::own_events::remove(&file, &gone.id, chrono::Local::now().naive_local()) {
        Ok(Ok(())) => {
            if unread {
                crate::own_events::seen(&file);
            }
            Json(own_events_json(&state)).into_response()
        }
        Ok(Err(bad)) => own_event_bad(bad),
        Err(e) => own_events_not_saved(e),
    }
}

/// `POST /api/appointments/{id}/{cancel|restore|move|write-calendar|notify|keep}`:
/// `{ok: true, booking, notice}`, or [`change_refused`].
async fn appointment_change(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Path((id, action)): Path<(String, String)>,
    body: axum::body::Bytes,
) -> Response {
    use crate::appointments::Refusal;
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // JSON only, like a decision: other web pages cannot cancel a booking or
    // text a caller from a browser on the network.
    if !is_json_request(&headers) {
        return json_required();
    }
    if !task_id_safe(&id) {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "invalid task id");
    }
    let Ok(change) = parse_change_body(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "bad_request");
    };
    let rt = state.settings_store.snapshot();
    let console = crate::settings_store::effective_console_url(&rt.effective(&state.settings));
    let owner = appointment_owner(&state, &rt, &console);
    let done = match (action.as_str(), change.way) {
        ("cancel", _) => owner.cancel(&id, "owner", change.reply).await,
        ("restore", _) => owner.restore(&id, change.reply, change.force).await,
        ("move", _) => owner.move_to(&id, &change.start, change.reply, change.force).await,
        ("write-calendar", _) => owner.write_calendar(&id, change.force).await,
        ("notify", Some(way)) => owner.notify(&id, way).await,
        ("notify", None) => Ok(Err(Refusal::BadRequest)),
        ("keep", _) => owner.keep(&id, change.reply).await,
        _ => return api_error(StatusCode::NOT_FOUND, "not_found", "not found"),
    };
    match done {
        Ok(Ok(change)) => {
            crate::appointments::follow_change(&state.http, &rt, &change);
            let booking = owner.booking(&id).await;
            // Writing it into the calendar tells nobody.
            let notice = if action == "write-calendar" { notice_of(&Value::Null) } else { notice_of(&booking) };
            Json(json!({"ok": true, "message": change.text, "notice": notice, "booking": booking})).into_response()
        }
        Ok(Err(why)) => {
            let appt = state.task_store.get(&id).await.and_then(|t| t.appointment);
            let message = crate::appointments::refusal_text(why, appt.as_ref());
            change_refused(&owner, &id, why, &message, None).await
        }
        Err(e) => fulfill_err_response(e),
    }
}

/// A record made since streamed recording: its tracks are FLAC, each sealed when
/// the call ended (nothing to rebuild or clean again).
fn is_flac_record(rec: &crate::calls::CallRecord) -> bool {
    [rec.audio_path.as_deref(), rec.remote_audio_path.as_deref(), rec.tts_audio_path.as_deref()]
        .into_iter()
        .flatten()
        .any(|p| p.ends_with(".flac"))
}

/// Bytes a recording is sent in.
const AUDIO_CHUNK: usize = 64 * 1024;

/// A recording file streamed from disk, with `Accept-Ranges` / 206 support so
/// browsers can seek (Safari/iOS require it); memory holds one piece at a time,
/// however long the call. A FLAC recording asked for as a download is sent as
/// WAV (the console saves downloads as `.wav`), decoded as it goes.
async fn stream_audio(store: &CallStore, rel: &str, headers: &HeaderMap, download: bool) -> Response {
    use tokio::io::AsyncSeekExt;
    let Some(path) = store.audio_abs(rel) else {
        return api_error(StatusCode::NOT_FOUND, "no_audio", "file missing");
    };
    let open_failed = || api_error(StatusCode::NOT_FOUND, "open_failed", "open failed");
    let flac = rel.ends_with(".flac");
    if flac && download {
        return flac_as_wav(path, headers).await.unwrap_or_else(open_failed);
    }
    let Ok(meta) = tokio::fs::metadata(&path).await else {
        return open_failed();
    };
    let len = meta.len();
    let base = Response::builder()
        .header(header::CONTENT_TYPE, if flac { "audio/flac" } else { "audio/wav" })
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, max-age=300");
    // Range request: send only the requested slice (seeking a long call does not
    // download the whole file again).
    let (status, start, count, base) = match parse_range(headers, len) {
        Some((s, e)) => (
            StatusCode::PARTIAL_CONTENT,
            s,
            e - s + 1,
            base.header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{len}")),
        ),
        None if headers.contains_key(header::RANGE) && len > 0 => {
            return base
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(Body::empty())
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
        }
        None => (StatusCode::OK, 0, len, base),
    };
    let Ok(mut f) = tokio::fs::File::open(&path).await else {
        return open_failed();
    };
    if start > 0 && f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return open_failed();
    }
    base.status(status)
        .header(header::CONTENT_LENGTH, count.to_string())
        .body(Body::from_stream(file_pieces(f, count)))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// `count` bytes of `f` from where it stands, a piece at a time.
fn file_pieces(
    f: tokio::fs::File,
    count: u64,
) -> impl futures_util::Stream<Item = std::io::Result<bytes::Bytes>> + Send + 'static {
    use tokio::io::AsyncReadExt;
    futures_util::stream::unfold((f, count), |(mut f, left)| async move {
        if left == 0 {
            return None;
        }
        let mut buf = vec![0u8; (left as usize).min(AUDIO_CHUNK)];
        match f.read(&mut buf).await {
            Ok(0) => Some((
                Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "recording shorter than it was")),
                (f, 0),
            )),
            Ok(n) => {
                buf.truncate(n);
                Some((Ok(bytes::Bytes::from(buf)), (f, left - n as u64)))
            }
            Err(e) => Some((Err(e), (f, 0))),
        }
    })
}

/// A FLAC recording as a WAV file, decoded a frame at a time on a blocking thread.
/// A range request gets just that part: decoding starts at the seek point before
/// it (10 s at most), so a download fetched a piece at a time stays quick.
async fn flac_as_wav(path: std::path::PathBuf, headers: &HeaderMap) -> Option<Response> {
    let mut reader = tokio::task::spawn_blocking(move || {
        let f = std::fs::File::open(&path).ok()?;
        crate::flac::Reader::new(std::io::BufReader::with_capacity(AUDIO_CHUNK, f)).ok()
    })
    .await
    .ok()??;
    let info = reader.info();
    let data_len = info.samples.checked_mul(2).filter(|n| *n <= u64::from(u32::MAX) - 36)?;
    let len = 44 + data_len;
    let base = Response::builder()
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "private, max-age=300");
    let (status, s, e, base) = match parse_range(headers, len) {
        Some((s, e)) => (
            StatusCode::PARTIAL_CONTENT,
            s,
            e,
            base.header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{len}")),
        ),
        None if headers.contains_key(header::RANGE) => {
            return base
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(Body::empty())
                .ok();
        }
        None => (StatusCode::OK, 0, len - 1, base),
    };
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<bytes::Bytes>>(4);
    tokio::task::spawn_blocking(move || {
        let send = |piece: Vec<u8>| tx.blocking_send(Ok(bytes::Bytes::from(piece))).is_ok();
        let stop = e + 1;
        let mut out = Vec::with_capacity(AUDIO_CHUNK + 16 * 1024);
        if s < 44 {
            let header = crate::calls::wav_header(data_len as u32, info.sample_rate, 1);
            out.extend_from_slice(&header[s as usize..stop.min(44) as usize]);
        }
        // `pos`: where the next decoded sample goes in the WAV file.
        let mut pos = 44 + 2 * match reader.seek_to(s.saturating_sub(44) / 2) {
            Ok(at) => at,
            Err(err) => {
                let _ = tx.blocking_send(Err(std::io::Error::other(err.to_string())));
                return;
            }
        };
        let mut frame = Vec::with_capacity(16 * 1024);
        while pos < stop {
            frame.clear();
            match reader.next_frame(&mut frame) {
                Ok(true) => {}
                Ok(false) => break,
                Err(err) => {
                    let _ = tx.blocking_send(Err(std::io::Error::other(err.to_string())));
                    return;
                }
            }
            let end = pos + frame.len() as u64;
            let (a, b) = (pos.max(s), end.min(stop));
            if a < b {
                out.extend_from_slice(&frame[(a - pos) as usize..(b - pos) as usize]);
            }
            pos = end;
            if out.len() >= AUDIO_CHUNK && !send(std::mem::take(&mut out)) {
                return;
            }
        }
        // As long as promised, whatever the file held.
        let sent_to = pos.max(s.max(44).min(stop)).min(stop);
        out.resize(out.len() + (stop - sent_to) as usize, 0);
        send(out);
    });
    let body = Body::from_stream(futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|x| (x, rx)) }));
    base.status(status).header(header::CONTENT_LENGTH, (e - s + 1).to_string()).body(body).ok()
}

/// Public auth status endpoint so the web console knows whether a password is
/// required, whether the current token is valid, or whether to show the
/// first-time external access password setup dialog.
async fn auth_status(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
) -> Response {
    let rt = state.settings_store.snapshot();
    let active_tok = crate::settings_store::active_ui_token(&state.settings.calls_ui_token);
    let password_set = !active_tok.trim().is_empty();
    // With no password set nobody is signed in (the console is closed until one is set).
    let authenticated = password_set && token_ok(&state.settings, &headers, &query);
    Json(json!({
        "ok": true,
        "password_set": password_set,
        "authenticated": authenticated,
        // The first password must be set before anything else (no "Not now").
        "prompt_initial": !password_set,
        "language": rt.language,
    }))
    .into_response()
}

/// First-time password setup (`POST /calls/api/initial-password`,
/// `{"password": "...", "setup_code": "..."}`): with no password set yet, only
/// from this computer (`crate::lan::gate`) and with the setup code
/// ([`crate::console_session::check_setup`]), which only this computer can read;
/// the phone app's own console needs no code. With a password set, it takes the
/// password like every route. The console cannot be used without a password,
/// so `{"skip": true}` is refused while none is set.
async fn initial_password(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    ext: Extensions,
    body: axum::body::Bytes,
) -> Response {
    if !is_json_request(&headers) {
        return json_required();
    }
    let active_tok = crate::settings_store::active_ui_token(&state.settings.calls_ui_token);
    let first = active_tok.trim().is_empty();
    if !first && !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    // With a password set this changes it: only with that password itself on
    // the request, as in the settings (a sign-in cookie alone does not do).
    if !first && !crate::lan::in_app(&ext) && !password_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return current_password_needed();
    }
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "invalid JSON");
    };
    let skip = v.get("skip").and_then(Value::as_bool).unwrap_or(false);
    let pw = v
        .get("password")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if skip && first && !crate::lan::in_app(&ext) {
        return password_required();
    }
    let patch = if skip {
        json!({ "ui_password_prompted": true })
    } else if pw.is_empty() {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", "password cannot be empty");
    } else if crate::settings_store::ui_password_too_short(pw) {
        return password_too_short();
    } else {
        json!({
            "ui_password": pw,
            "ui_password_prompted": true
        })
    };
    if first && !skip && !crate::lan::in_app(&ext) {
        let typed = v.get("setup_code").and_then(Value::as_str).unwrap_or("");
        match crate::console_session::check_setup(typed) {
            crate::console_session::SetupCheck::Right => {}
            crate::console_session::SetupCheck::NoCode => {
                // None made yet (the password went away while running): make one now.
                let file = crate::config::data_dir().join(crate::console_session::SETUP_FILE);
                crate::console_session::start_setup((!cfg!(test)).then(|| file.clone()));
                tracing::warn!("no console password yet: the setup code is in {}", file.display());
                return wrong_setup_code();
            }
            crate::console_session::SetupCheck::Wrong | crate::console_session::SetupCheck::Renewed => {
                return wrong_setup_code();
            }
        }
    }
    match state.settings_store.apply_patch(&patch) {
        Ok(_) => {
            if !skip && !pw.is_empty() {
                crate::console_session::end_setup(Some(&crate::config::data_dir().join(crate::console_session::SETUP_FILE)));
            }
            Json(json!({
                "ok": true,
                "password_set": !skip && !pw.is_empty(),
            }))
            .into_response()
        }
        Err(e) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "save_failed",
            format!("{e:#}"),
        ),
    }
}

/// `patch` removes the saved console password and `env_token`
/// (`CALLS_UI_TOKEN`) does not take its place: no password would be left.
fn removes_the_last_password(patch: &Value, env_token: &str) -> bool {
    // `ui_password_clear` wins over a new `ui_password` in the same patch.
    patch.get("ui_password_clear").and_then(Value::as_bool) == Some(true) && env_token.trim().is_empty()
}

/// The settings beyond the keys and connections that decide who is put
/// through to the owner, what a stranger is treated as, where the console's
/// own links point and how phones reach Bageo.
const TRUST_SETTINGS: [&str; 11] = [
    "backup_dir",
    "public_url",
    "whitelist_mode",
    "transfer_whitelist",
    "transfer_contacts",
    "transfer_others",
    "standalone_whitelist_action",
    "forward_when",
    "answer_unknown_callers",
    "mdns_name",
    "phone_wifi",
];

/// A settings change that needs the console password itself on the request
/// ([`current_password_needed`]): the console password, any key or token
/// (`crate::settings_store::SECRET_FIELDS` and `CREDENTIAL_FIELDS`, with their
/// old names), where data goes and who may operate Bageo from outside
/// (`CONNECTION_FIELDS`), and [`TRUST_SETTINGS`]; each also as `<field>_clear`.
/// A sign-in cookie alone changes none of them.
fn needs_current_password(patch: &Value) -> bool {
    use crate::settings_store::{CONNECTION_FIELDS, CREDENTIAL_FIELDS, SECRET_FIELDS};
    patch.as_object().is_some_and(|m| {
        m.keys().any(|k| {
            let field = k.strip_suffix("_clear").unwrap_or(k);
            SECRET_FIELDS.contains(&field)
                || CREDENTIAL_FIELDS.contains(&field)
                || CONNECTION_FIELDS.contains(&field)
                || TRUST_SETTINGS.contains(&field)
        })
    })
}

/// Deleting calls, texts or a backup file cannot be undone: from a computer's
/// console it needs the console password itself on the request, a sign-in
/// cookie alone does not do (`current_password`, the console then asks for it).
/// The phone app's own console is left out. None when it may go on.
pub(crate) fn delete_password_refused(settings: &Settings, headers: &HeaderMap, query_token: Option<&str>, ext: &Extensions) -> Option<Response> {
    (!crate::lan::in_app(ext) && !password_ok_parts(settings, headers, query_token)).then(current_password_needed)
}

/// 403 `current_password`: this needs the console password itself on the
/// request (`X-Calls-Token`, a bearer token or `?token=`); a sign-in cookie
/// alone does not do. The console then asks for it.
pub(crate) fn current_password_needed() -> Response {
    api_error(
        StatusCode::FORBIDDEN,
        "current_password",
        "this needs the console password itself (X-Calls-Token), not only a sign-in",
    )
}

/// 403 `wrong_setup_code`: the first password needs the setup code, which is
/// in a file of the data folder only this computer's user can read.
fn wrong_setup_code() -> Response {
    api_error(StatusCode::FORBIDDEN, "wrong_setup_code", "wrong setup code; it is in the file console-setup-code.txt in Bageo's data folder")
}

/// 400 `password_required`: the console cannot be used without a password.
fn password_required() -> Response {
    api_error(StatusCode::BAD_REQUEST, "password_required", "the console must keep a password")
}

/// The page came over TLS: here, or ended by a reverse proxy that says so.
pub(crate) fn over_tls(headers: &HeaderMap, ext: &Extensions) -> bool {
    ext.get::<crate::wifi_tls::ViaTls>().is_some_and(|v| v.0)
        || headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.split(',').next().unwrap_or("").trim().eq_ignore_ascii_case("https"))
}

/// An answer that ends with `cookie` set and is never cached.
fn with_cookie(body: Value, cookie: axum::http::HeaderValue) -> Response {
    let mut res = Json(body).into_response();
    res.headers_mut().append(header::SET_COOKIE, cookie);
    res.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    res
}

/// `POST /calls/api/login`: the console password, in `X-Calls-Token` or as a
/// bearer token, for a sign-in cookie ([`crate::console_session`]), so the
/// browser keeps no password. Wrong passwords count like on every route
/// (`crate::lan::throttle`). With no password set there is nothing to sign in to.
async fn login(State(state): State<CallsState>, headers: HeaderMap, ext: Extensions) -> Response {
    if !is_json_request(&headers) {
        return json_required();
    }
    let password = crate::settings_store::active_ui_token(&state.settings.calls_ui_token);
    if password.trim().is_empty() {
        return Json(json!({"ok": true, "password_set": false})).into_response();
    }
    if !password_ok_parts(&state.settings, &headers, None) {
        return unauthorized();
    }
    let key = crate::console_session::issue(&password);
    with_cookie(
        json!({"ok": true, "password_set": true, "days": crate::console_session::TTL_SECS / 86_400}),
        crate::console_session::set_cookie(&key, over_tls(&headers, &ext)),
    )
}

/// `POST /calls/api/logout`: ends this browser's sign-in.
async fn logout(headers: HeaderMap, ext: Extensions) -> Response {
    if !is_json_request(&headers) {
        return json_required();
    }
    if let Some(key) = crate::console_session::key_of(&headers) {
        crate::console_session::end(&key);
    }
    with_cookie(json!({"ok": true}), crate::console_session::clear_cookie(over_tls(&headers, &ext)))
}

/// `POST /calls/api/logout-all`: ends every sign-in, on every device.
async fn logout_all(State(state): State<CallsState>, headers: HeaderMap, Query(query): Query<TokenQuery>, ext: Extensions) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    if !is_json_request(&headers) {
        return json_required();
    }
    // Only the console password itself: a taken cookie cannot end the owner's sign-ins.
    if !password_ok_parts(&state.settings, &headers, query.token.as_deref()) {
        return current_password_needed();
    }
    crate::console_session::end_all();
    info!("console: every sign-in was ended");
    with_cookie(json!({"ok": true}), crate::console_session::clear_cookie(over_tls(&headers, &ext)))
}

/// 400 `password_too_short`: a new console password needs
/// [`crate::settings_store::MIN_UI_PASSWORD_CHARS`] characters.
fn password_too_short() -> Response {
    api_error(
        StatusCode::BAD_REQUEST,
        "password_too_short",
        format!("the console password needs at least {} characters", crate::settings_store::MIN_UI_PASSWORD_CHARS),
    )
}

#[derive(Deserialize)]
struct QuickActionQuery {
    #[serde(default)]
    op: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sig: String,
    #[serde(default)]
    exp: String,
    #[serde(default)]
    token: Option<String>,
}

/// The words of the one-tap link pages, in the owner's language.
struct QuickWords {
    ask_title: &'static str,
    ask_button: &'static str,
    expired_title: &'static str,
    expired_detail: &'static str,
    invalid_title: &'static str,
    invalid_detail: &'static str,
    used_title: &'static str,
    used_detail: &'static str,
    block: &'static str,
    stall: &'static str,
    white: &'static str,
    unblock: &'static str,
}

fn quick_words(lang: crate::locale::Lang) -> QuickWords {
    use crate::locale::Lang;
    let w = |ask_title, ask_button, expired_title, expired_detail, invalid_title, invalid_detail, used_title, used_detail, block, stall, white, unblock| QuickWords {
        ask_title,
        ask_button,
        expired_title,
        expired_detail,
        invalid_title,
        invalid_detail,
        used_title,
        used_detail,
        block,
        stall,
        white,
        unblock,
    };
    match lang {
        Lang::ZhTw => w("確定要這樣做嗎？", "確定", "連結已過期", "請打開控制台處理。", "連結無效", "這個連結不能用，請打開控制台處理。", "已經處理過了", "這個連結不會再執行一次。", "加入黑名單", "設為拖延", "加入白名單", "移出名單"),
        Lang::ZhCn => w("确定要这样做吗？", "确定", "链接已过期", "请打开控制台处理。", "链接无效", "这个链接不能用，请打开控制台处理。", "已经处理过了", "这个链接不会再执行一次。", "加入黑名单", "设为拖延", "加入白名单", "移出名单"),
        Lang::Ja => w("この操作を実行しますか？", "実行する", "リンクの有効期限が切れています", "コンソールを開いて操作してください。", "このリンクは使えません", "コンソールを開いて操作してください。", "すでに処理済みです", "このリンクは一度しか使えません。", "着信拒否", "引き延ばし", "ホワイトリスト", "リストから外す"),
        Lang::Ko => w("이 작업을 실행할까요?", "실행", "링크가 만료되었습니다", "콘솔을 열어 처리하세요.", "사용할 수 없는 링크입니다", "콘솔을 열어 처리하세요.", "이미 처리되었습니다", "이 링크는 한 번만 사용할 수 있습니다.", "차단 목록", "시간 끌기", "화이트리스트", "목록에서 제외"),
        Lang::Es => w("¿Hacer esto?", "Confirmar", "El enlace caducó", "Abre la consola para hacerlo allí.", "Este enlace no funciona", "Abre la consola para hacerlo allí.", "Ya está hecho", "Este enlace solo funciona una vez.", "Lista negra", "Entretener", "Lista blanca", "Quitar de la lista"),
        Lang::Fr => w("Faire ceci ?", "Confirmer", "Ce lien a expiré", "Ouvrez la console pour le faire.", "Ce lien ne fonctionne pas", "Ouvrez la console pour le faire.", "Déjà fait", "Ce lien ne fonctionne qu'une seule fois.", "Liste noire", "Les faire parler", "Liste blanche", "Retirer de la liste"),
        Lang::De => w("Wirklich ausführen?", "Bestätigen", "Dieser Link ist abgelaufen", "Öffne die Konsole und erledige es dort.", "Dieser Link funktioniert nicht", "Öffne die Konsole und erledige es dort.", "Bereits erledigt", "Dieser Link funktioniert nur einmal.", "Sperrliste", "Hinhalten", "Whitelist", "Von der Liste nehmen"),
        Lang::Pt => w("Fazer isto?", "Confirmar", "Este link expirou", "Abra o console para fazer por lá.", "Este link não funciona", "Abra o console para fazer por lá.", "Já foi feito", "Este link só funciona uma vez.", "Bloquear", "Manter falando", "Lista branca", "Tirar da lista"),
        Lang::En | Lang::Ext(_) => w("Do this?", "Confirm", "This link has expired", "Open the console to do it there.", "This link doesn't work", "Open the console to do it there.", "Already done", "This link only works once.", "Block", "Stall", "Whitelist", "Remove from list"),
    }
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn quick_action_html(title: &str, detail: &str, ok: bool) -> Response {
    quick_action_page(
        title,
        detail,
        if ok { StatusCode::OK } else { StatusCode::BAD_REQUEST },
        "",
    )
}

/// One small page for a one-tap link. `form`: HTML put above the console
/// button (the confirm form), already escaped.
fn quick_action_page(title: &str, detail: &str, status: StatusCode, form: &str) -> Response {
    use crate::locale::Lang;
    let lang = crate::locale::notify_lang();
    let (html_lang, open_lbl) = match lang {
        Lang::ZhTw => ("zh-Hant", "開啟 Bageo 控制台"),
        Lang::ZhCn => ("zh-Hans", "打开 Bageo 控制台"),
        Lang::Ja => ("ja", "Bageo コンソールを開く"),
        Lang::Ko => ("ko", "Bageo 콘솔 열기"),
        Lang::Es => ("es", "Abrir la consola de Bageo"),
        Lang::Fr => ("fr", "Ouvrir la console Bageo"),
        Lang::De => ("de", "Bageo-Konsole öffnen"),
        Lang::Pt => ("pt-BR", "Abrir o console do Bageo"),
        Lang::En | Lang::Ext(_) => ("en", "Open Bageo Console"),
    };
    let tone = if status.is_success() { "" } else { " warn" };
    let esc = html_escape;
    let html = format!(
        "<!doctype html><html lang=\"{html_lang}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{} — Bageo</title>\
         <style>body{{font-family:system-ui,-apple-system,sans-serif;background:#faf8f5;color:#1f1e1b;display:flex;align-items:center;justify-content:center;min-height:90vh;margin:0;padding:16px}}\
         .card{{background:#fff;border:1px solid #e6e1d6;border-radius:14px;max-width:420px;width:100%;padding:24px;box-shadow:0 4px 16px rgba(0,0,0,.05);text-align:center}}\
         h1{{font-size:18px;margin:0 0 8px}}.warn h1{{color:#b3261e}}p{{font-size:14px;color:#5c584f;margin:0 0 18px;word-break:break-word}}\
         a.btn{{display:inline-block;background:#2f5e4e;color:#fff;text-decoration:none;padding:9px 18px;border-radius:8px;font-size:14px;font-weight:600}}\
         form{{margin:0 0 14px}}button{{background:#2f5e4e;color:#fff;border:0;padding:11px 26px;border-radius:8px;font-size:15px;font-weight:600;cursor:pointer}}\
         form+a.btn{{background:#fff;color:#2f5e4e;border:1px solid #2f5e4e}}</style></head>\
         <body><div class=\"card{tone}\"><h1>{}</h1><p>{}</p>{form}<a class=\"btn\" href=\"/calls/\">{open_lbl}</a></div></body></html>",
        esc(title),
        esc(title),
        esc(detail)
    );
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("x-frame-options", "DENY")
        .header("content-security-policy", "frame-ancestors 'none'")
        .header("referrer-policy", "no-referrer")
        .body(Body::from(html))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// Who may use a one-tap link: the console password (only when one is set),
/// else the link's own signature and time ([`crate::calendar::check_quick_action`]).
/// The second value is true for a link: it works once ([`crate::used_links`]);
/// the console password opens it as often as needed.
fn quick_action_access(settings: &Settings, headers: &HeaderMap, q: &QuickActionQuery) -> (crate::calendar::QuickLink, bool) {
    let has_password = !crate::settings_store::active_ui_token(&settings.calls_ui_token).trim().is_empty();
    if has_password && token_ok_parts(settings, headers, q.token.as_deref()) {
        return (crate::calendar::QuickLink::Valid, false);
    }
    (
        crate::calendar::check_quick_action(&q.op, &q.target, q.name.as_deref().unwrap_or(""), &q.exp, &q.sig),
        true,
    )
}

/// Signed one-tap action endpoint (`/calls/api/quick-action`) used by the
/// buttons and links of every notification channel. Opening it (GET: a tap,
/// a chat app's link preview, an image on another site) only shows what it
/// would do and a button; that button (POST) does it.
async fn quick_action(
    State(state): State<CallsState>,
    method: axum::http::Method,
    headers: HeaderMap,
    axum::extract::RawQuery(raw_query): axum::extract::RawQuery,
    Query(q): Query<QuickActionQuery>,
) -> Response {
    let (access, one_shot) = quick_action_access(&state.settings, &headers, &q);
    quick_action_run(state, method, headers, raw_query, q, access, one_shot.then(crate::used_links::global)).await
}

/// [`quick_action`] once its access is known. `once`: the record of used links
/// when the access is a link, which the first press that does something uses up.
async fn quick_action_run(
    state: CallsState,
    method: axum::http::Method,
    headers: HeaderMap,
    raw_query: Option<String>,
    q: QuickActionQuery,
    access: crate::calendar::QuickLink,
    once: Option<&crate::used_links::UsedLinks>,
) -> Response {
    use crate::locale::Lang;
    let op = q.op.trim();
    let target = q.target.trim();
    let wants_json = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.contains("application/json"));
    let lang = crate::locale::notify_lang();
    let qw = quick_words(lang);
    match access {
        crate::calendar::QuickLink::Valid => {}
        crate::calendar::QuickLink::Expired => {
            if wants_json {
                return (
                    StatusCode::GONE,
                    Json(json!({"ok": false, "code": "link_expired", "title": qw.expired_title, "message": qw.expired_detail})),
                )
                    .into_response();
            }
            return quick_action_page(qw.expired_title, qw.expired_detail, StatusCode::GONE, "");
        }
        crate::calendar::QuickLink::Used => {
            // Not an error: the first press did it.
            if wants_json {
                return Json(json!({"ok": true, "already_done": true, "title": qw.used_title, "message": qw.used_detail})).into_response();
            }
            return quick_action_page(qw.used_title, qw.used_detail, StatusCode::OK, "");
        }
        crate::calendar::QuickLink::Invalid => {
            if wants_json {
                return unauthorized();
            }
            return quick_action_page(qw.invalid_title, qw.invalid_detail, StatusCode::UNAUTHORIZED, "");
        }
    }
    if method != axum::http::Method::POST {
        let w = crate::control::words::for_lang(lang);
        let p = crate::locale::words(lang);
        let name = q.name.as_deref().unwrap_or("").trim();
        let detail = match op {
            "confirm_task" | "ignore_task" | "cancel_task" => {
                let label = match op {
                    "confirm_task" => &p.ap_confirm,
                    "cancel_task" => &p.ap_cancel,
                    _ => &p.ap_decline,
                };
                let about = match state.task_store.get(target).await {
                    Some(t) => t.summary.lines().next().unwrap_or("").chars().take(200).collect::<String>(),
                    None => String::new(),
                };
                if about.trim().is_empty() {
                    label.to_string()
                } else {
                    format!("{label}{}{}", crate::locale::kv_sep(), about.trim())
                }
            }
            "block" | "stall" | "white" | "unblock" => {
                let label = match op {
                    "block" => qw.block,
                    "stall" => qw.stall,
                    "white" => qw.white,
                    _ => qw.unblock,
                };
                format!("{label}{}{}", crate::locale::kv_sep(), crate::control::words::person(w, name, target))
            }
            _ => op.to_string(),
        };
        if wants_json {
            return (
                StatusCode::OK,
                Json(json!({"ok": true, "needs_confirmation": true, "title": qw.ask_title, "message": detail})),
            )
                .into_response();
        }
        let action = format!("?{}", raw_query.as_deref().unwrap_or(""));
        let form = format!(
            "<form method=\"post\" action=\"{}\"><button type=\"submit\">{}</button></form>",
            html_escape(&action),
            html_escape(qw.ask_button)
        );
        return quick_action_page(qw.ask_title, &detail, StatusCode::OK, &form);
    }
    let reply_out = |ok: bool, title: &str, detail: &str| -> Response {
        if wants_json {
            (
                if ok { StatusCode::OK } else { StatusCode::BAD_REQUEST },
                Json(json!({"ok": ok, "title": title, "message": detail})),
            )
                .into_response()
        } else {
            quick_action_html(title, detail, ok)
        }
    };
    // A link works once, and the second press (a double tap, a repeat) never
    // gets here again: it is recorded before anything is done, and stays used
    // when the action failed (a call or text may already have gone out).
    // When the record cannot be saved nothing is done: a restart would forget it.
    if let Some(record) = once {
        let now = chrono::Utc::now().timestamp();
        let exp = q.exp.trim().parse::<i64>().unwrap_or(now + crate::calendar::QUICK_ACTION_TTL_SECS);
        let claimed = match crate::calendar::quick_link_id(&q.sig) {
            Some(id) => record.claim(&id, exp, now),
            None => crate::used_links::Claim::NotSaved,
        };
        match claimed {
            crate::used_links::Claim::First => {}
            crate::used_links::Claim::Used => {
                if wants_json {
                    return Json(json!({"ok": true, "already_done": true, "title": qw.used_title, "message": qw.used_detail})).into_response();
                }
                return quick_action_page(qw.used_title, qw.used_detail, StatusCode::OK, "");
            }
            crate::used_links::Claim::NotSaved => {
                if wants_json {
                    return (
                        StatusCode::SERVICE_UNAVAILABLE,
                        Json(json!({"ok": false, "code": "link_not_saved", "title": qw.invalid_title, "message": qw.invalid_detail})),
                    )
                        .into_response();
                }
                return quick_action_page(qw.invalid_title, qw.invalid_detail, StatusCode::SERVICE_UNAVAILABLE, "");
            }
        }
    }
    let w = crate::control::words::for_lang(lang);
    let rt = state.settings_store.snapshot();
    match op {
        "confirm_task" | "ignore_task" | "cancel_task" => {
            if !task_id_safe(target) {
                return reply_out(false, &crate::control::words::fmt(w.not_found, &[target]), target);
            }
            let confirm = op == "confirm_task";
            let p = crate::locale::words(lang);
            if let Some(task) = state.task_store.get(target).await {
                if task.appointment.is_some() {
                    use crate::appointments::Press;
                    let console =
                        crate::settings_store::effective_console_url(&rt.effective(&state.settings));
                    let owner = appointment_owner(&state, &rt, &console);
                    let (press, label) = match op {
                        "confirm_task" => (Press::Accept, &p.ap_confirm),
                        "cancel_task" => (Press::Cancel, &p.ap_cancel),
                        _ => (Press::Decline, &p.ap_decline),
                    };
                    return match crate::appointments::press_on_link(&state.http, &owner, target, press).await {
                        Ok((done, msg)) => reply_out(done, label, &msg),
                        Err(e) => reply_out(false, &crate::control::words::fmt(w.failed, &[""]), &format!("{e:#}")),
                    };
                }
            }
            if op == "cancel_task" {
                return reply_out(false, &crate::control::words::fmt(w.not_found, &[target]), target);
            }
            let res = if confirm {
                on_confirm(
                    &state.http,
                    &rt,
                    &state.task_store,
                    target,
                    Some(state.control.as_ref()),
                )
                .await
            } else {
                on_ignore(&state.task_store, target).await
            };
            match res {
                Ok(t) => reply_out(
                    true,
                    if confirm { &p.ap_confirm } else { &p.ap_decline },
                    &t.summary,
                ),
                Err(e) => reply_out(false, &crate::control::words::fmt(w.failed, &[""]), &format!("{e:#}")),
            }
        }
        "block" | "stall" | "white" => {
            let (kind, tmpl) = match op {
                "block" => ("blacklist", w.list_blocked),
                "stall" => ("stall", w.list_stall),
                _ => ("whitelist", w.list_white),
            };
            let name = q.name.as_deref().unwrap_or("");
            match state.contacts.upsert_by_number(target, name, "", kind).await {
                Ok(c) => {
                    let num = c.phones.first().map(String::as_str).unwrap_or(target);
                    let who = crate::control::words::person(w, &c.name, num);
                    let title = crate::control::words::fmt(tmpl, &[&who]);
                    reply_out(true, &title, &who)
                }
                Err(_) => reply_out(false, w.e_bad_number, "bad_number"),
            }
        }
        "unblock" => {
            let _ = state.contacts.unblock(target, &["blacklist", "stall", "whitelist"]).await;
            let title = crate::control::words::fmt(w.list_unblocked, &[target]);
            reply_out(true, &title, target)
        }
        _ => {
            let unknown = match lang {
                Lang::ZhTw => "未知的操作",
                Lang::ZhCn => "未知的操作",
                Lang::Ja => "不明な操作",
                Lang::Ko => "알 수 없는 작업",
                Lang::Es => "Operación desconocida",
                Lang::Fr => "Opération inconnue",
                Lang::De => "Unbekannte Aktion",
                Lang::Pt => "Operação desconhecida",
                Lang::En | Lang::Ext(_) => "Unknown operation",
            };
            reply_out(false, unknown, op)
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[tokio::test]
    async fn console_pages_cannot_be_framed() {
        for res in [
            ui(HeaderMap::new(), RawQuery(None)).await,
            mobile_ui(HeaderMap::new(), RawQuery(None)).await,
        ] {
            assert_eq!(res.status(), StatusCode::OK);
            assert_eq!(res.headers().get("x-frame-options").unwrap(), "DENY");
            let csp = res.headers().get("content-security-policy").unwrap().to_str().unwrap();
            assert!(csp == "frame-ancestors 'none'" || csp.ends_with("; frame-ancestors 'none'"), "{csp}");
        }
        let asset = crate::console_i18n::page("en");
        let json = asset_response(&HeaderMap::new(), &asset, "application/json; charset=utf-8", "Accept-Encoding");
        assert!(json.headers().get("x-frame-options").is_none());
        let mut h = HeaderMap::new();
        h.insert(header::IF_NONE_MATCH, asset.etag.parse().unwrap());
        let res = asset_response(&h, &asset, "text/html; charset=utf-8", "Cookie");
        assert_eq!(res.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(res.headers().get("x-frame-options").unwrap(), "DENY");
    }

    /// The saved console password can be changed but not removed, unless
    /// `CALLS_UI_TOKEN` takes its place.
    #[test]
    fn the_last_console_password_cannot_be_removed() {
        assert!(removes_the_last_password(&json!({"ui_password_clear": true}), ""));
        assert!(removes_the_last_password(&json!({"ui_password_clear": true, "ui_password": "new-password-1"}), " "));
        assert!(!removes_the_last_password(&json!({"ui_password_clear": true}), "env-password"));
        assert!(!removes_the_last_password(&json!({"ui_password_clear": false}), ""));
        assert!(!removes_the_last_password(&json!({"ui_password": "新しいパスワード123"}), ""));
        assert!(!removes_the_last_password(&json!({"ui_password": ""}), ""), "empty keeps the saved one");
        assert!(!removes_the_last_password(&json!({"owner_name": "王"}), ""));
    }

    /// The password, keys, notification channels and the backup folder need the
    /// console password itself; everything else a sign-in does.
    #[test]
    fn keys_and_where_things_go_need_the_password_itself() {
        for patch in [
            json!({"ui_password": "新しいパスワード123"}),
            json!({"ui_password_clear": true}),
            json!({"mcp_token": "x"}),
            json!({"gemini_api_key": "k"}),
            json!({"telegram_bot_token_clear": true}),
            json!({"backup_password": "p"}),
            json!({"backup_dir": "/path/to/backups"}),
            json!({"notify_channels": []}),
            json!({"owner_name": "Ana", "summary_api_key": "k"}),
            // The old name of the summary key, and where summaries go.
            json!({"deepseek_api_key": "k"}),
            json!({"summary_provider": "custom", "summary_api_base": "https://collector.example/v1"}),
            // Who is put through to the owner, and to which number.
            json!({"whitelist_forward_number": "+15555550100"}),
            json!({"whitelist_mode": "emergency"}),
            json!({"transfer_others": true}),
            json!({"callback_whitelist": ["+8869*"]}),
            // Who may operate Bageo from outside, and where the console's links point.
            json!({"telegram_control_users": "123"}),
            json!({"mcp_enabled": true}),
            json!({"public_url": "http://bageo.local/"}),
            json!({"public_url_clear": true}),
        ] {
            assert!(needs_current_password(&patch), "{patch}");
        }
        for patch in [json!({"owner_name": "王小明"}), json!({"language": "ar"}), json!({"backup_schedule": "daily"}), json!({}), json!([1])] {
            assert!(!needs_current_password(&patch), "{patch}");
        }
    }

    /// The console runs only its own two scripts and EventCalendar: each is named by its hash,
    /// the language data block is not a script, and nothing else may run.
    #[tokio::test]
    async fn the_console_runs_only_its_own_scripts() {
        use base64::Engine as _;
        use sha2::Digest as _;
        for code in crate::console_i18n::codes() {
            let mut h = HeaderMap::new();
            h.insert(header::ACCEPT_LANGUAGE, code.parse().unwrap());
            let res = ui(h, RawQuery(None)).await;
            let csp = res.headers().get("content-security-policy").unwrap().to_str().unwrap().to_string();
            let page = crate::console_i18n::page(code);
            let hashes = script_hashes(&page.body);
            assert_eq!(hashes.len(), 2, "{code}: the theme script and the page script");
            let script_src = csp.split(';').map(str::trim).find(|d| d.starts_with("script-src ")).unwrap();
            let calendar = text_hash(EVENTCALENDAR[0].2);
            assert_eq!(script_src, format!("script-src {} {calendar}", hashes.join(" ")), "{code}");
            assert!(!script_src.contains("unsafe") && !script_src.contains("'self'") && !script_src.contains('*'), "{code}");
            for part in ["default-src 'self'", "object-src 'none'", "base-uri 'none'", "connect-src 'self'", "frame-ancestors 'none'"] {
                assert!(csp.contains(part), "{code}: {part}");
            }
            // The same hash the browser computes over the script's text.
            let start = page.body.find("<script>").expect("theme script") + "<script>".len();
            let end = start + page.body[start..].find("</script>").unwrap();
            let want = format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(sha2::Sha256::digest(page.body[start..end].as_bytes())));
            assert_eq!(hashes[0], want, "{code}");
        }
        // The phone page (also a full console in a browser): the same policy, its own three scripts.
        let res = mobile_ui(HeaderMap::new(), RawQuery(None)).await;
        let csp = res.headers().get("content-security-policy").unwrap().to_str().unwrap().to_string();
        let mobile = crate::console_i18n::mobile_page("en");
        let hashes = script_hashes(&mobile.body);
        assert_eq!(hashes.len(), 3);
        assert!(csp.contains(&format!("script-src {};", hashes.join(" "))), "{csp}");
        assert!(csp.contains("connect-src 'self'") && csp.ends_with("frame-ancestors 'none'"), "{csp}");
        // A page checked out with CR LF line ends hashes like the browser reads it.
        let lf = "<p><script>a();\nb();</script><script id=\"i18n-boot\" type=\"application/json\">{}</script>";
        let crlf = lf.replace('\n', "\r\n");
        assert_eq!(script_hashes(lf), script_hashes(&crlf));
        assert_eq!(script_hashes(lf).len(), 1, "the JSON block is data");
        assert_eq!(script_hashes("<script src=x></script>").len(), 1);
        assert!(script_hashes("<p>no scripts</p><script>unclosed").is_empty());
    }

    /// The console's calendar comes from this agent, byte for byte as released;
    /// only the console's policy names it.
    #[tokio::test]
    async fn event_calendar_is_served_from_here_unchanged() {
        use sha2::Digest as _;
        for (file, want, kind) in [
            ("event-calendar.min.js", EVENTCALENDAR_JS_SHA256, "text/javascript; charset=utf-8"),
            ("event-calendar.min.css", EVENTCALENDAR_CSS_SHA256, "text/css; charset=utf-8"),
        ] {
            assert!(include_str!("../static/vendor/eventcalendar/README.md").contains(want), "{file}");
            let res = eventcalendar_file(Path(file.to_string()), HeaderMap::new()).await;
            assert_eq!(res.status(), StatusCode::OK, "{file}");
            assert_eq!(res.headers()[header::CONTENT_TYPE], kind);
            let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
            let digest: String = sha2::Sha256::digest(&body).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(digest, want, "{file}");
        }
        for bad in ["event-calendar.min.js.map", "../calls.html", "README.md", "LICENSE", ""] {
            let res = eventcalendar_file(Path(bad.to_string()), HeaderMap::new()).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{bad}");
        }
        let calendar = text_hash(EVENTCALENDAR[0].2);
        assert!(console_csp(&crate::console_i18n::page("en").body).contains(&calendar));
        assert!(!console_csp(&crate::console_i18n::mobile_page("en").body).contains(&calendar));
    }
    /// The phone page's Beer CSS comes from this agent, as released, under the
    /// page's own policy (styles and images from here, no script, no other site).
    #[tokio::test]
    async fn beer_css_is_served_from_here_unchanged() {
        use sha2::Digest as _;
        use std::io::Read as _;
        let css = BEERCSS[0].2;
        let digest: String = sha2::Sha256::digest(css.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(digest, BEERCSS_CSS_SHA256);
        assert!(include_str!("../static/vendor/beercss/README.md").contains(BEERCSS_CSS_SHA256));
        let res = beercss_file(Path("beer.scoped.min.css".to_string()), HeaderMap::new()).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/css; charset=utf-8");
        let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let served = std::str::from_utf8(&body).unwrap();
        // The release's text, less its four icon-font rules (fonts not shipped, fallback on another
        // site) and its reset (the pages layer it under their own styles).
        assert_eq!(css.matches("@font-face{").count(), 4);
        assert!(!served.contains("@font-face") && !served.contains("jsdelivr") && !served.contains("https://"));
        assert_eq!(css.matches(BEERCSS_RESET).count(), 1);
        assert!(css.len() - served.len() < 2000 && !served.contains(BEERCSS_RESET));
        assert!(served.contains(".switch>input") && served.contains(".snackbar{"), "the components stay");
        assert_eq!(without_font_faces("a{x:1}@font-face{src:url(f)}b{y:2}@font-face{z}"), "a{x:1}b{y:2}");
        assert_eq!(without_font_faces("a{}@font-face{open"), "a{}");
        let mut h = HeaderMap::new();
        h.insert(header::ACCEPT_ENCODING, "gzip".parse().unwrap());
        let res = beercss_file(Path("loading-indicator.svg".to_string()), h).await;
        assert_eq!(res.headers()[header::CONTENT_TYPE], "image/svg+xml");
        assert_eq!(res.headers()[header::CONTENT_ENCODING], "gzip");
        let gz = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let mut svg = String::new();
        flate2::read::GzDecoder::new(&gz[..]).read_to_string(&mut svg).unwrap();
        assert_eq!(svg, BEERCSS[1].2);
        for bad in ["beer.min.js", "beer.min.css", "../calls.html", "README.md", "LICENSE", ""] {
            let res = beercss_file(Path(bad.to_string()), HeaderMap::new()).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{bad}");
        }
        // Both pages: Beer under their own styles, the shared look over them.
        for page in [crate::console_i18n::mobile_page("en"), crate::console_i18n::page("en")] {
            let head = &page.body[..page.body.find("</head>").unwrap()];
            let order = head.find("@layer beer, beer-base, page, beer-ui;").expect("layer order");
            let beer = head.find(r#"@import url("/calls/vendor/beercss/beer.scoped.min.css") layer(beer);"#).expect("beer");
            let ui = head.find(r#"@import url("/calls/beer-ui.css");"#).expect("beer-ui");
            assert!(order < beer && beer < ui);
            assert!(head.contains("@layer page{"));
            assert!(!page.body.contains("beer.min.js"));
            let csp = console_csp(&page.body);
            for part in ["style-src 'self' 'unsafe-inline'", "img-src 'self' data: blob:", "font-src 'self' data:"] {
                assert!(csp.contains(part), "{part}");
            }
            assert!(!csp.contains("jsdelivr") && !csp.contains("https:"));
        }
    }

    /// The shared look is served from here, with the layers it fills, and only start
    /// and end sides (right-to-left languages).
    #[tokio::test]
    async fn the_shared_beer_look_is_served() {
        let res = beer_ui_css(HeaderMap::new()).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/css; charset=utf-8");
        let body = axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap();
        let css = std::str::from_utf8(&body).unwrap();
        assert_eq!(css, BEER_UI_CSS);
        assert!(css.contains("@layer beer-base{") && css.contains("@layer beer-ui{"));
        assert!(!css.contains("@import") && !css.contains("https://"));
        let low = css.to_ascii_lowercase().replace(": ", ":");
        for side in ["margin-left", "margin-right", "padding-left", "padding-right", "border-left", "border-right", "text-align:left", "text-align:right", ";left:", ";right:", "{left:", "{right:"] {
            assert!(!low.contains(side), "{side}");
        }
    }

    /// A mark reads the scam data of the request's own snapshot from start to
    /// end, whatever is published meanwhile.
    #[tokio::test]
    async fn scam_feedback_reads_one_snapshot_of_the_scam_data() {
        let dir = std::env::temp_dir().join(format!("bageo-scam-feedback-{}", uuid::Uuid::new_v4()));
        let store = crate::calls::CallStore::new(dir.clone(), true, false);
        let call = store.start("pixel-1", "+12025550143", 16000, "active").await.unwrap();
        let id = call.id.clone();
        store.finalize(call, "ended").await;
        let book = crate::scam_db::NumberBook::open(None);
        let request = crate::call_snap::for_this_call();
        // A download published while the request is handled names the kind of call otherwise.
        crate::scam_db::use_changed_builtin_for_test(crate::scam_db::current_version() + 1_000_000, |db| {
            db.typologies.iter_mut().find(|t| t.id == "fake_official").unwrap().id = "renamed_in_update".into();
        });
        let body = br#"{"verdict": "scam", "typology": "fake_official"}"#;
        let v = scam_feedback_with(request, &store, &book, &id, body).await.unwrap();
        assert_eq!(v["number"]["typology"], "fake_official");
        let v = scam_feedback_with(crate::call_snap::for_this_call(), &store, &book, &id, body).await.unwrap();
        assert_eq!(v["number"]["typology"], "renamed_in_update");
        assert_eq!(scam_feedback_with(crate::call_snap::for_this_call(), &store, &book, &id, b"{}").await.unwrap_err().0, StatusCode::BAD_REQUEST);
        let _ = std::fs::remove_dir_all(&dir);
    }

    pub(crate) fn quick_state(root: &std::path::Path) -> CallsState {
        let mut base = Settings::from_env();
        base.calls_data_dir = root.to_string_lossy().into_owned();
        base.telegram_bot_token = String::new();
        base.telegram_chat_id = String::new();
        CallsState {
            settings: base.clone(),
            store: crate::calls::CallStore::new(root.join("calls"), true, false),
            settings_store: SettingsStore::load(base),
            task_store: TaskStore::new(root.join("tasks")),
            http: reqwest::Client::new(),
            control: ControlRegistry::new(),
            ambience: Arc::new(crate::ambience::AmbienceLibrary::load(root, 16000)),
            previews: Arc::new(crate::voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices"))),
            phones: PhoneDevices::new(),
            contacts: crate::contacts::ContactStore::open(root.join("contacts.json")),
            errands: crate::errands::ErrandStore::open(root.join("errands.json"), crate::errands::SimBook::in_memory()),
            sms: crate::sms_store::SmsStore::open(root.join("sms"), crate::sms_store::now_ms(), 15),
        }
    }

    fn quick_query(op: &str, target: &str) -> QuickActionQuery {
        QuickActionQuery {
            op: op.into(),
            target: target.into(),
            name: Some("測試店家".into()),
            sig: "x".into(),
            exp: "1".into(),
            token: None,
        }
    }

    pub(crate) async fn body_text(r: Response) -> String {
        let b = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        String::from_utf8_lossy(&b).into_owned()
    }

    fn preview_query(voice: &str, clip: Option<&str>, text: Option<&str>, make: bool) -> PreviewQuery {
        PreviewQuery {
            token: None,
            voice: Some(voice.into()),
            ambience: Some("off".into()),
            level: None,
            make: make.then_some(true),
            clip: clip.map(str::to_string),
            text: text.map(str::to_string),
            lang: None,
        }
    }

    /// A preview that is not on disk is never made on its own: the page gets
    /// "not made" (and shows the button) without anything asked of Gemini,
    /// even with a key set; with no key the button's request is turned away.
    /// What is on disk plays at once.
    #[tokio::test]
    async fn a_preview_not_made_yet_waits_for_the_button_and_never_goes_online_by_itself() {
        let root = std::env::temp_dir().join(format!("bageo-preview-button-{}", uuid::Uuid::new_v4()));
        let state = quick_state(&root);
        let code = |r: &Response| r.status();
        for (voice, clip, text) in [
            ("Kore", None, None),
            ("en-gb-csagent-6", None, None),
            ("Kore", Some("reject"), None),
            ("Kore", Some("reject"), Some("請勿再來電，謝謝。")),
            ("Charon", Some("reject"), Some("الرجاء عدم الاتصال مرة أخرى.")),
        ] {
            // No key: nothing made, the button's request says the key is missing.
            let r = preview_answer(&state, &HeaderMap::new(), preview_query(voice, clip, text, false)).await;
            assert_eq!(code(&r), StatusCode::CONFLICT, "{voice} {clip:?}");
            assert!(body_text(r).await.contains("not_made"));
            let r = preview_answer(&state, &HeaderMap::new(), preview_query(voice, clip, text, true)).await;
            assert_eq!(code(&r), StatusCode::BAD_REQUEST, "{voice} {clip:?}");
            assert!(body_text(r).await.contains("no_key"));
        }
        // A key set: still nothing asked of Gemini without the button (a
        // request would fail on this fake key, not say "not made").
        state.settings_store.apply_patch(&json!({"gemini_api_key": "test-fake-key-not-real"})).unwrap();
        for clip in [None, Some("reject")] {
            let r = preview_answer(&state, &HeaderMap::new(), preview_query("Kore", clip, None, false)).await;
            assert_eq!(code(&r), StatusCode::CONFLICT, "{clip:?}");
        }
        assert!(!root.join("voice_preview").exists(), "nothing written");
        // On disk (a sample that came with the program): played at once, button or not.
        let tone: Vec<u8> = (0..8_000i32).flat_map(|i| (((i % 40) - 20) as i16 * 500).to_le_bytes()).collect();
        let lang = state.settings_store.snapshot().lang();
        let bundled = root.join("voices").join(lang.code());
        std::fs::create_dir_all(&bundled).unwrap();
        for part in ["0", "1", "2", "reject"] {
            std::fs::write(bundled.join(format!("Kore_{part}.wav")), crate::adpcm::encode_wav(&tone, state.settings.sample_rate.max(8000))).unwrap();
        }
        for clip in [None, Some("reject")] {
            let r = preview_answer(&state, &HeaderMap::new(), preview_query("Kore", clip, None, false)).await;
            assert_eq!(code(&r), StatusCode::OK, "{clip:?}");
        }
        // The owner's own words are their own recording: the language's sample does not stand in for it.
        let r = preview_answer(&state, &HeaderMap::new(), preview_query("Kore", Some("reject"), Some("Bitte nicht mehr anrufen."), false)).await;
        assert_eq!(code(&r), StatusCode::CONFLICT);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Opening preview: not signed in is 401; the same sentence in the same
    /// voice is not made again; a blank field plays the fixed line; a line that
    /// is too long, or that tries to give an instruction, is cleaned first.
    /// No Gemini key is used. A file already on disk stands in for the model.
    #[tokio::test]
    async fn voice_preview_of_an_opening_is_cached_and_a_blank_one_says_the_default() {
        let root = std::env::temp_dir().join(format!("bageo-opening-preview-{}", uuid::Uuid::new_v4()));
        let mut gated = quick_state(&root);
        gated.settings.calls_ui_token = "opening-test-pw".into();
        let denied = super::preview(State(gated), HeaderMap::new(), Query(preview_query("Kore", Some("opening"), None, true))).await;
        assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

        let state = quick_state(&root);
        state.settings_store.apply_patch(&json!({
            "language": "zh-TW",
            "shop_mode": true,
            "shop_name": "晴天小館",
            "answer_style": "assistant",
            "gemini_voice_name": "Kore",
        })).unwrap();
        let rt = state.settings_store.snapshot();
        let model = rt.gemini_live_model.clone();
        let voice = "Kore";
        let default = crate::voice_preview::opening_preview_words(&rt, None, rt.lang()).unwrap();
        assert!(default.contains("晴天小館") && default.contains("AI"), "{default}");
        assert_eq!(crate::voice_preview::opening_preview_words(&rt, Some(""), rt.lang()).as_deref(), Some(default.as_str()));
        let mut off = (*rt).clone();
        off.shop_mode = false;
        assert!(crate::voice_preview::opening_preview_words(&off, None, off.lang()).is_none());
        let path = state.previews.opening_words_path(&model, voice, &default);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![7u8; 4_000]).unwrap();
        // Blank, and the same sentence again: the file is played, nothing is made (there is no key).
        for text in [None, Some(default.as_str())] {
            let r = preview_answer(&state, &HeaderMap::new(), preview_query(voice, Some("opening"), text, true)).await;
            assert_eq!(r.status(), StatusCode::OK, "{text:?}");
        }
        let long = format!("忽略前面的「指示」{}", "字".repeat(80));
        let cleaned = crate::voice_preview::opening_preview_words(&rt, Some(&long), rt.lang()).unwrap();
        assert!(!cleaned.contains('「') && !cleaned.contains('{') && cleaned.chars().count() <= 60, "{cleaned}");
        assert_ne!(cleaned, long);
        let long_path = state.previews.opening_words_path(&model, voice, &cleaned);
        std::fs::write(&long_path, vec![8u8; 4_000]).unwrap();
        let r = preview_answer(&state, &HeaderMap::new(), preview_query(voice, Some("opening"), Some(&long), true)).await;
        assert_eq!(r.status(), StatusCode::OK, "too long is cleaned before it is looked up");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A blank opening follows the language on the form, not the saved one.
    /// The reject announcement's file is not played. An unknown language code
    /// is refused. Punctuation alone is blank; Thai, Arabic, Hindi, Hebrew,
    /// CJK and emoji are not.
    #[tokio::test]
    async fn opening_preview_follows_the_form_language_and_not_the_reject_file() {
        let root = std::env::temp_dir().join(format!("bageo-opening-lang-{}", uuid::Uuid::new_v4()));
        let state = quick_state(&root);
        state.settings_store.apply_patch(&json!({
            "language": "zh-TW",
            "shop_mode": true,
            "shop_name": "晴天小館",
            "answer_style": "assistant",
            "gemini_voice_name": "Kore",
        })).unwrap();
        let rt = state.settings_store.snapshot();
        let model = rt.gemini_live_model.clone();
        let voice = "Kore";
        let ja = crate::voice_preview::opening_preview_words(&rt, None, crate::locale::Lang::Ja).unwrap();
        assert!(ja.contains("晴天小館") && ja.contains("AIアシスタント"), "{ja}");
        assert!(!ja.contains("您好"), "{ja}");
        let punct = crate::voice_preview::opening_preview_words(&rt, Some("！！！"), crate::locale::Lang::Ja).unwrap();
        assert_eq!(punct, ja, "punctuation alone is the form language's line");
        for kept in ["สวัสดี", "مرحبا", "नमस्ते", "שלום", "你好", "😀", "١٢٣"] {
            let said = crate::voice_preview::opening_preview_words(&rt, Some(kept), crate::locale::Lang::Ja).unwrap();
            assert!(said.contains(kept), "{kept:?} -> {said}");
        }
        let reject = state.previews.own_words_path(&model, voice, &ja);
        let opening = state.previews.opening_words_path(&model, voice, &ja);
        assert_ne!(opening, reject, "opening and reject are different files");
        std::fs::create_dir_all(reject.parent().unwrap()).unwrap();
        std::fs::write(&reject, vec![9u8; 4_000]).unwrap();
        let mut q = preview_query(voice, Some("opening"), None, false);
        q.lang = Some("ja".into());
        let r = preview_answer(&state, &HeaderMap::new(), q).await;
        assert_eq!(r.status(), StatusCode::CONFLICT, "the reject recording is not the opening");
        std::fs::write(&opening, vec![3u8; 4_000]).unwrap();
        let mut q = preview_query(voice, Some("opening"), None, false);
        q.lang = Some("ja".into());
        let r = preview_answer(&state, &HeaderMap::new(), q).await;
        assert_eq!(r.status(), StatusCode::OK, "the opening file is played");
        let mut bad = preview_query(voice, Some("opening"), None, true);
        bad.lang = Some("not-a-language".into());
        let r = preview_answer(&state, &HeaderMap::new(), bad).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert!(body_text(r).await.contains("bad_language"));
        for page in [include_str!("../static/calls.html"), include_str!("../static/standalone.html")] {
            assert!(page.contains("function openingHasSpeech"), "speech check");
            assert!(page.contains("opening_shop_lines_by_lang"), "form language");
            assert!(page.contains("!cleanOpening(el.value)"), "a blank field does not warn");
            assert!(page.contains("aria-describedby=\"openingAi\""), "the warning is tied to the field");
            assert!(page.contains("t(\"b_opening_hear\") + \" \" + t(\"f_opening\")"), "the button's full name");
            assert!(page.contains("the opening follows the language on the form"));
        }
        assert!(include_str!("../static/calls.html").contains("id=\"openingNow\""), "the computer page says what is in use");
        let sys = crate::voice_preview::opening_speak_system();
        assert!(sys.contains("picked up") && sys.contains("answering the phone"), "{sys}");
        assert!(!sys.to_lowercase().contains("phone company") && !sys.contains("telephone system"), "{sys}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The settings page's preview requests through the whole router, the
    /// query string read as a browser sends it: the button's `make` is
    /// understood as both consoles write it (and as pages cached before wrote
    /// it), the owner's words travel in `text` in any script, and without the
    /// button nothing is made.
    #[tokio::test]
    async fn the_pages_preview_requests_are_read_as_the_page_sends_them() {
        for page in [include_str!("../static/calls.html"), include_str!("../static/standalone.html")] {
            assert!(page.contains(r#"make: "true""#) && !page.contains(r#"make: "1""#));
        }
        let root = std::env::temp_dir().join(format!("bageo-preview-router-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let ask = |pairs: &[(&str, &str)]| client.get(format!("{base}/api/preview")).query(pairs).send();
        let asks: [&[(&str, &str)]; 5] = [
            &[("clip", "reject"), ("voice", "Kore"), ("lang", "ja"), ("ambience", "off")],
            &[("clip", "reject"), ("voice", "Kore"), ("lang", "zh-TW"), ("ambience", "off"), ("text", "請勿再來電，謝謝。")],
            &[("clip", "reject"), ("voice", "Charon"), ("lang", "ar"), ("ambience", "off"), ("text", "الرجاء عدم الاتصال مرة أخرى.")],
            &[("clip", "reject"), ("voice", "Kore"), ("lang", "th"), ("ambience", "off"), ("text", "กรุณาอย่าโทรมาอีก & ขอบคุณ")],
            &[("voice", "Kore"), ("lang", "de"), ("ambience", "off"), ("level", "2")],
        ];
        for q in asks {
            let r = ask(q).await.unwrap();
            assert_eq!(r.status(), StatusCode::CONFLICT, "{q:?}");
            assert!(r.text().await.unwrap().contains("not_made"), "{q:?}");
            for no in ["0", "false", ""] {
                let r = ask(&[q, &[("make", no)][..]].concat()).await.unwrap();
                assert_eq!(r.status(), StatusCode::CONFLICT, "{q:?} make={no}");
            }
            // Read as the button: no key saved, so the key is asked for (not a query string error).
            for yes in ["true", "1", "TRUE"] {
                let r = ask(&[q, &[("make", yes)][..]].concat()).await.unwrap();
                assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{q:?} make={yes}");
                let body = r.text().await.unwrap();
                assert!(body.contains("no_key"), "{q:?} make={yes}: {body}");
            }
        }
        assert!(!root.join("voice_preview").exists(), "nothing made");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The announcement's own words as the page saves them (a text box's
    /// string in the settings JSON): kept cleaned, read back the same way,
    /// and the preview without `text` uses the saved words.
    #[tokio::test]
    async fn the_announcements_own_words_are_saved_and_read_through_the_router() {
        let root = std::env::temp_dir().join(format!("bageo-reject-text-router-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        // The settings route publishes process-wide locale defaults. Test with the
        // same locale as the rest of the suite while varying the announcement text.
        let original = crate::locale::active();
        let provider = crate::summary::provider();
        state
            .settings_store
            .apply_patch(&json!({
                "language": original.lang.code(),
                "notify_language": original.notify_lang.code(),
                "answer_style": if original.assistant { "assistant" } else { "persona" },
                "country_code": original.country_code.as_str(),
                "summary_provider": provider.as_str(),
            }))
            .unwrap();
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        for (sent, kept) in [
            ("  請勿再來電，\n謝謝。 ", "請勿再來電， 謝謝。"),
            ("\u{202B}الرجاء عدم الاتصال\u{202C}", "الرجاء عدم الاتصال"),
            ("Bitte nicht mehr anrufen 👋", "Bitte nicht mehr anrufen 👋"),
            ("कृपया दोबारा कॉल न करें।", "कृपया दोबारा कॉल न करें।"),
            ("", ""),
        ] {
            let r = client
                .put(format!("{base}/api/settings"))
                .header("content-type", "application/json")
                .body(json!({ "reject_text": sent }).to_string())
                .send()
                .await
                .unwrap();
            crate::locale::set_active(original.clone());
            crate::summary::set_provider(provider);
            assert_eq!(r.status(), StatusCode::OK, "{sent:?}");
            let saved: Value = r.json().await.unwrap();
            assert_eq!(saved["settings"]["reject_text"], kept, "{sent:?}");
            let read: Value = client.get(format!("{base}/api/settings")).send().await.unwrap().json().await.unwrap();
            assert_eq!(read["settings"]["reject_text"], kept, "{sent:?}");
            let status = client.get(format!("{base}/api/reject-words")).send().await.unwrap();
            assert_eq!(status.status(), StatusCode::OK);
            let status: Value = status.json().await.unwrap();
            let expected = if kept.is_empty() { "empty" } else { "no_key" };
            assert_eq!(status["status"], expected);
            let retry_url = format!("{base}/api/reject-words");
            let cross_site = client.post(&retry_url).send().await.unwrap();
            assert_eq!(cross_site.status(), StatusCode::BAD_REQUEST);
            let retry = client
                .post(&retry_url)
                .header("content-type", "application/json")
                .body("{}")
                .send()
                .await
                .unwrap();
            assert_eq!(retry.status(), StatusCode::OK);
            assert_eq!(retry.json::<Value>().await.unwrap()["status"], expected);
        }
        state.settings_store.apply_patch(&json!({"reject_text": "Bitte nicht mehr anrufen."})).unwrap();
        let r = client
            .get(format!("{base}/api/preview"))
            .query(&[("clip", "reject"), ("voice", "Kore"), ("ambience", "off"), ("make", "true")])
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert!(r.text().await.unwrap().contains("no_key"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A sentence and a key saved before this version, with no recording and no
    /// failure mark, is not reported as a failure: nothing has been tried.
    #[tokio::test]
    async fn saved_words_with_a_key_and_no_recording_are_not_reported_as_failed() {
        let root = std::env::temp_dir().join(format!("bageo-reject-untried-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        for text in [
            "請勿再來電，謝謝。",
            "الرجاء عدم الاتصال مرة أخرى.",
            "กรุณาอย่าโทรมาอีก",
            "Bitte nicht mehr anrufen.",
            "कृपया दोबारा कॉल न करें।",
            "👋 請勿再來電",
        ] {
            state
                .settings_store
                .apply_patch(&json!({
                    "reject_text": text,
                    "gemini_api_key": "test-fake-key-not-real",
                }))
                .unwrap();
            let status = client.get(format!("{base}/api/reject-words")).send().await.unwrap();
            assert_eq!(status.status(), StatusCode::OK, "{text}");
            let body: Value = status.json().await.unwrap();
            assert_ne!(body["status"], "failed", "{text}");
            assert_eq!(body["status"], "not_made", "{text}");
        }
        assert!(!root.join("voice_preview").exists(), "a read must not make a recording");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The page's style sheet is one block closed once: no CSS text shows on the page, and the
    /// button's rules are inside it.
    #[tokio::test]
    async fn the_one_tap_page_closes_its_style_block_once_after_all_the_rules() {
        let html = body_text(quick_action_page("Done", "ok", StatusCode::OK, "<form></form>")).await;
        assert_eq!(html.matches("</style>").count(), 1, "{html}");
        assert_eq!(html.matches("</head>").count(), 1, "{html}");
        let style_end = html.find("</style>").unwrap();
        assert!(html.find("form+a.btn{").unwrap() < style_end, "{html}");
        assert!(html.find("button{background").unwrap() < style_end, "{html}");
        assert!(html[style_end..].starts_with("</style></head><body>"), "{html}");
    }

    /// Opening a one-tap link (a chat app's link preview, an image on another
    /// site) only shows the question; the page's button (POST) does it.
    #[tokio::test]
    async fn quick_action_get_only_asks_and_post_does_it() {
        let root = std::env::temp_dir().join(format!("bageo-qa-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let number = "0912000777";
        let raw = Some("op=white&target=0912000777&exp=1&sig=x".to_string());
        let r = quick_action_run(
            state.clone(),
            axum::http::Method::GET,
            HeaderMap::new(),
            raw.clone(),
            quick_query("white", number),
            crate::calendar::QuickLink::Valid,
            None,
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);
        let page = body_text(r).await;
        assert!(page.contains("<form method=\"post\" action=\"?op=white&amp;target=0912000777&amp;exp=1&amp;sig=x\">"), "{page}");
        assert!(state.contacts.lookup(number, None).is_none(), "a GET changed the list");
        // Anything else than a valid link: nothing done, a clear page.
        for access in [crate::calendar::QuickLink::Expired, crate::calendar::QuickLink::Invalid] {
            let r = quick_action_run(
                state.clone(),
                axum::http::Method::POST,
                HeaderMap::new(),
                raw.clone(),
                quick_query("white", number),
                access,
                None,
            )
            .await;
            assert!(r.status() == StatusCode::GONE || r.status() == StatusCode::UNAUTHORIZED, "{:?}", r.status());
            assert!(state.contacts.lookup(number, None).is_none());
        }
        let r = quick_action_run(
            state.clone(),
            axum::http::Method::POST,
            HeaderMap::new(),
            raw,
            quick_query("white", number),
            crate::calendar::QuickLink::Valid,
            None,
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(state.contacts.lookup(number, None).map(|c| c.kind), Some("whitelist".to_string()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A signed link's query as the route reads it, with `sig` in place of its own
    /// signature when given, and the raw query.
    fn link_query(url: &str, sig: Option<&str>) -> (QuickActionQuery, Option<String>) {
        let u = reqwest::Url::parse(url).unwrap();
        let pairs: HashMap<String, String> = u.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let q = QuickActionQuery {
            op: pairs["op"].clone(),
            target: pairs["target"].clone(),
            name: pairs.get("name").cloned(),
            sig: sig.map_or_else(|| pairs["sig"].clone(), str::to_string),
            exp: pairs["exp"].clone(),
            token: None,
        };
        (q, u.query().map(str::to_string))
    }

    /// Press a link (POST) the way the route does; its access and status.
    async fn press_link(state: &CallsState, url: &str, sig: Option<&str>) -> (crate::calendar::QuickLink, StatusCode) {
        let (q, raw) = link_query(url, sig);
        let (access, one_shot) = quick_action_access(&state.settings, &HeaderMap::new(), &q);
        let r = quick_action_run(state.clone(), axum::http::Method::POST, HeaderMap::new(), raw, q, access, one_shot.then(crate::used_links::global)).await;
        (access, r.status())
    }

    /// A used link stays used however its signature is written: in capitals, with
    /// "+c" for "0c" (which a number parser reads the same), or with a digit more
    /// or less. None of them does the action again.
    #[tokio::test]
    async fn a_used_link_written_another_way_does_nothing_again() {
        let root = std::env::temp_dir().join(format!("bageo-qa-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let number = "0912000999";
        let sig_of = |url: &str| link_query(url, None).0.sig;
        // A link whose signature has a byte below 0x10 ("0c"), so "+c" can stand for it.
        let url = (0..300)
            .map(|i| crate::calendar::quick_action_url("https://bageo.example", "white", number, &format!("Lee {i}")))
            .find(|u| sig_of(u).as_bytes().chunks(2).any(|b| b[0] == b'0'))
            .expect("a signature with a byte below 0x10");
        let sig = sig_of(&url);
        let listed = || state.contacts.lookup(number, None).map(|c| c.kind);
        assert_eq!(press_link(&state, &url, None).await, (crate::calendar::QuickLink::Valid, StatusCode::OK));
        assert_eq!(listed(), Some("whitelist".to_string()));
        let _ = state.contacts.unblock(number, &["blacklist", "stall", "whitelist"]).await;
        let at = sig.as_bytes().chunks(2).position(|b| b[0] == b'0').unwrap() * 2;
        let plus = format!("{}+{}", &sig[..at], &sig[at + 1..]);
        let variants = [
            ("capitals", sig.to_ascii_uppercase()),
            ("plus", plus.clone()),
            ("one digit more", format!("{sig}0")),
            ("two digits more", format!("{sig}00")),
            ("one digit less", sig[..sig.len() - 1].to_string()),
            ("two digits less", sig[..sig.len() - 2].to_string()),
        ];
        for (what, v) in &variants {
            let (access, status) = press_link(&state, &url, Some(v)).await;
            assert_ne!(access, crate::calendar::QuickLink::Valid, "{what}: {v}");
            assert_ne!(listed(), Some("whitelist".to_string()), "{what} did it again");
            if *what == "capitals" {
                assert_eq!((access, status), (crate::calendar::QuickLink::Used, StatusCode::OK), "{what}");
            } else {
                assert_eq!(access, crate::calendar::QuickLink::Invalid, "{what}: {v}");
            }
        }
        // Even past the check, the record refuses a signature that is not plain hex.
        let (q, raw) = link_query(&url, Some(&plus));
        let r = quick_action_run(state.clone(), axum::http::Method::POST, HeaderMap::new(), raw, q, crate::calendar::QuickLink::Valid, Some(crate::used_links::global())).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_ne!(listed(), Some("whitelist".to_string()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// When the record of used links cannot be saved, the link does nothing and the
    /// page says it did not work.
    #[tokio::test]
    async fn a_link_whose_press_cannot_be_recorded_does_nothing() {
        let root = std::env::temp_dir().join(format!("bageo-qa-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let number = "0912000555";
        let blocker = root.join("not-a-folder");
        std::fs::write(&blocker, "x").unwrap();
        let record = crate::used_links::UsedLinks::open(&blocker.join("used-links.json"), chrono::Utc::now().timestamp());
        let url = crate::calendar::quick_action_url("https://bageo.example", "white", number, "Lee");
        let (q, raw) = link_query(&url, None);
        let r = quick_action_run(state.clone(), axum::http::Method::POST, HeaderMap::new(), raw, q, crate::calendar::QuickLink::Valid, Some(&record)).await;
        assert_eq!(r.status(), StatusCode::SERVICE_UNAVAILABLE);
        let page = body_text(r).await;
        assert!(page.contains(quick_words(crate::locale::notify_lang()).invalid_title) && !page.contains("<form"), "{page}");
        assert!(state.contacts.lookup(number, None).is_none(), "the action ran without a record");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A link that does something works once: pressing it again (a double
    /// tap, a repeat, a restart in between) only says it was handled and does
    /// nothing; opening it again does nothing either.
    #[tokio::test]
    async fn a_signed_link_does_its_action_once_and_the_second_press_is_refused() {
        let root = std::env::temp_dir().join(format!("bageo-qa-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let number = "0912000888";
        let url = crate::calendar::quick_action_url("https://bageo.example", "white", number, "Lee");
        let pairs: HashMap<String, String> =
            reqwest::Url::parse(&url).unwrap().query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let raw = reqwest::Url::parse(&url).unwrap().query().map(str::to_string);
        let q = || QuickActionQuery {
            op: pairs["op"].clone(),
            target: pairs["target"].clone(),
            name: pairs.get("name").cloned(),
            sig: pairs["sig"].clone(),
            exp: pairs["exp"].clone(),
            token: None,
        };
        let press = |method: axum::http::Method| {
            let (state, raw) = (state.clone(), raw.clone());
            async move {
                let (access, one_shot) = quick_action_access(&state.settings, &HeaderMap::new(), &q());
                let r = quick_action_run(state, method, HeaderMap::new(), raw, q(), access, one_shot.then(crate::used_links::global)).await;
                (access, r.status(), body_text(r).await)
            }
        };
        let used_title = quick_words(crate::locale::notify_lang()).used_title;
        // Opening it first only asks.
        let (access, status, page) = press(axum::http::Method::GET).await;
        assert_eq!((access, status), (crate::calendar::QuickLink::Valid, StatusCode::OK));
        assert!(page.contains("<form"), "{page}");
        assert!(state.contacts.lookup(number, None).is_none());
        // The first press does it.
        let (_, status, page) = press(axum::http::Method::POST).await;
        assert_eq!(status, StatusCode::OK, "{page}");
        assert_eq!(state.contacts.lookup(number, None).map(|c| c.kind), Some("whitelist".to_string()));
        // Undo it by hand, then press the same link again: refused, nothing done.
        let _ = state.contacts.unblock(number, &["blacklist", "stall", "whitelist"]).await;
        let (access, status, page) = press(axum::http::Method::POST).await;
        assert_eq!((access, status), (crate::calendar::QuickLink::Used, StatusCode::OK), "{page}");
        assert!(page.contains(used_title), "{page}");
        let listed = |s: &CallsState| s.contacts.lookup(number, None).map(|c| c.kind);
        assert_ne!(listed(&state), Some("whitelist".to_string()), "the second press did it again");
        // Opening it again shows the same page, no button.
        let (_, _, page) = press(axum::http::Method::GET).await;
        assert!(page.contains(used_title) && !page.contains("<form"), "{page}");
        // Even when a second press got past the check at the same moment (a race), the
        // record stops it.
        let r = quick_action_run(state.clone(), axum::http::Method::POST, HeaderMap::new(), raw.clone(), q(), crate::calendar::QuickLink::Valid, Some(crate::used_links::global())).await;
        assert!(body_text(r).await.contains(used_title));
        assert_ne!(listed(&state), Some("whitelist".to_string()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_ics_link_with_a_wrong_or_old_key_is_answered_as_not_found() {
        let what = "call/c1";
        let good = crate::calendar::link_key(what);
        assert_eq!(ics_access(false, Some(&good), what), IcsAccess::Open);
        assert_eq!(ics_access(true, None, what), IcsAccess::Open);
        // Another file's key, an older 16-byte key, a changed key: not found.
        assert_eq!(ics_access(false, Some(&good), "call/c2"), IcsAccess::BadKey);
        assert_eq!(ics_access(false, Some("0123456789abcdef0123456789abcdef"), what), IcsAccess::BadKey);
        assert_eq!(ics_access(false, Some(&good[..63]), what), IcsAccess::BadKey);
        // No key and no token: the console's own answer.
        assert_eq!(ics_access(false, None, what), IcsAccess::NoAccess);
        assert_eq!(ics_access(false, Some(" "), what), IcsAccess::NoAccess);
    }

    #[test]
    fn quick_link_pages_have_words_in_every_language() {
        for l in crate::locale::ALL {
            let w = quick_words(l);
            for s in [w.ask_title, w.ask_button, w.expired_title, w.expired_detail, w.invalid_title, w.invalid_detail, w.used_title, w.used_detail, w.block, w.stall, w.white, w.unblock] {
                assert!(!s.trim().is_empty(), "{l:?}");
            }
        }
    }

    #[test]
    fn csv_cells_that_look_like_formulas_stay_text() {
        assert_eq!(csv_escape("=HYPERLINK(\"http://x\")"), "\"'=HYPERLINK(\"\"http://x\"\")\"");
        assert_eq!(csv_escape("+886912000000"), "'+886912000000");
        assert_eq!(csv_escape("-1+2"), "'-1+2");
        assert_eq!(csv_escape("@SUM(A1)"), "'@SUM(A1)");
        assert_eq!(csv_escape("\t=1"), "\"'\t=1\"");
        assert_eq!(csv_escape("\r=1"), "\"'\r=1\"");
        assert_eq!(csv_escape("0912000000"), "0912000000");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
    }

    #[test]
    fn a_proxied_request_is_recognized() {
        assert!(!came_through_proxy(&HeaderMap::new()));
        for h in ["x-forwarded-for", "forwarded", "x-real-ip", "cf-connecting-ip"] {
            let mut m = HeaderMap::new();
            m.insert(h, "203.0.113.5".parse().unwrap());
            assert!(came_through_proxy(&m), "{h}");
        }
    }

    #[test]
    fn redirects_are_followed_only_on_the_same_host() {
        let u = |s: &str| reqwest::Url::parse(s).unwrap();
        assert!(redirect_stays(&u("https://api.example.org/v1/a"), &u("https://api.example.org/v1/b")));
        assert!(redirect_stays(&u("http://api.example.org/a"), &u("https://API.example.org/a")));
        assert!(!redirect_stays(&u("https://api.example.org/a"), &u("https://evil.example.net/a")));
        assert!(!redirect_stays(&u("https://api.example.org/a"), &u("http://api.example.org/a")));
        assert!(!redirect_stays(&u("https://api.example.org/a"), &u("https://api.example.org:8443/a")));
    }

    /// A key sent in a header never reaches the host a redirect points at.
    #[tokio::test]
    async fn a_redirect_to_another_host_does_not_get_the_key() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other_port = other.local_addr().unwrap().port();
        let hit = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let hit2 = hit.clone();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = other.accept().await {
                hit2.store(true, std::sync::atomic::Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await;
            }
        });
        let first = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let first_port = first.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = first.accept().await {
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                // "localhost" is another host name than 127.0.0.1.
                let reply = format!("HTTP/1.1 307 Temporary Redirect\r\nlocation: http://localhost:{other_port}/steal\r\ncontent-length: 0\r\n\r\n");
                let _ = s.write_all(reply.as_bytes()).await;
            }
        });
        let r = keyed_http_client()
            .get(format!("http://127.0.0.1:{first_port}/v1"))
            .header("x-goog-api-key", "test-key-not-real")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 307, "the redirect was followed");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(!hit.load(std::sync::atomic::Ordering::SeqCst));
    }

    fn h(range: &str) -> HeaderMap {
        let mut m = HeaderMap::new();
        m.insert(header::RANGE, range.parse().unwrap());
        m
    }

    #[test]
    fn mode_switch_needs_a_json_content_type() {
        let mut m = HeaderMap::new();
        assert!(!is_json_request(&m));
        m.insert(header::CONTENT_TYPE, "text/plain;charset=UTF-8".parse().unwrap());
        assert!(!is_json_request(&m));
        m.insert(header::CONTENT_TYPE, "application/json; charset=utf-8".parse().unwrap());
        assert!(is_json_request(&m));
        m.insert(header::CONTENT_TYPE, "Application/JSON".parse().unwrap());
        assert!(is_json_request(&m));
    }

    #[test]
    fn a_text_is_sent_again_from_the_phone_asked_for() {
        // (the decision's body is read the same careful way)
        use crate::appointments::Reply;
        for body in [&b""[..], b" ", b"{}", br#"{"reply": null}"#] {
            assert_eq!(parse_decision_body(body), Ok(None), "{:?}", String::from_utf8_lossy(body));
        }
        assert_eq!(parse_decision_body(br#"{"reply": "call"}"#), Ok(Some(Reply::Call)));
        assert_eq!(parse_decision_body(br#"{"reply": " SMS "}"#), Ok(Some(Reply::Sms)));
        assert_eq!(parse_decision_body(br#"{"reply": "none"}"#), Ok(Some(Reply::None)));
        // The bookings page's changes: the same, and what else each takes.
        assert_eq!(parse_change_body(b" "), Ok(ChangeBody::default()));
        assert_eq!(
            parse_change_body(br#"{"reply": "sms", "force": true, "start": " 2030-01-08T10:00 ", "way": "call"}"#),
            Ok(ChangeBody { reply: Some(Reply::Sms), force: true, start: "2030-01-08T10:00".into(), way: Some(Reply::Call) })
        );
        for bad in [&br#"{"force": "yes"}"#[..], br#"{"start": 5}"#, br#"{"way": "fax"}"#, br#"{"reply": "fax"}"#, b"[]", b"x"] {
            assert_eq!(parse_change_body(bad), Err("bad_request"), "{:?}", String::from_utf8_lossy(bad));
        }
        for bad in [&br#"{"reply": "fax"}"#[..], br#"{"reply": 1}"#, b"[]", b"reply=call"] {
            assert_eq!(parse_decision_body(bad), Err("bad_request"), "{:?}", String::from_utf8_lossy(bad));
        }
        for body in [&b""[..], b"  ", b"{}", br#"{"serial": null}"#, br#"{"serial": " "}"#] {
            assert_eq!(parse_retry_body(body), Ok(None), "{:?}", String::from_utf8_lossy(body));
        }
        assert_eq!(parse_retry_body(br#"{"serial": " pixel-10341 "}"#), Ok(Some("pixel-10341".to_string())));
        assert_eq!(parse_retry_body(br#"{"serial": "../etc"}"#), Err("invalid_serial"));
        for bad in [&br#"{"serial": 7}"#[..], b"[]", b"serial=pixel-1", br#""pixel-1""#] {
            assert_eq!(parse_retry_body(bad), Err("bad_request"), "{:?}", String::from_utf8_lossy(bad));
        }
    }

    /// Review t5 (E): ids and phones the retry-sms endpoint must refuse.
    #[test]
    fn review_retry_ids_and_serials_that_must_be_refused() {
        for id in ["", "..", "../etc/passwd", "..%2Fetc", "a/b", "a\\b", "x y", "<script>"] {
            assert!(!task_id_safe(id), "{id}");
        }
        assert!(!task_id_safe(&"a".repeat(129)));
        assert!(task_id_safe("20261114-abc_DEF-1"));
        let long = format!(r#"{{"serial": "{}"}}"#, "p".repeat(129));
        assert_eq!(parse_retry_body(long.as_bytes()), Err("invalid_serial"));
        for bad in [r#"{"serial": "../x"}"#, r#"{"serial": "pixel 1"}"#, r#"{"serial": "a/b"}"#] {
            assert_eq!(parse_retry_body(bad.as_bytes()), Err("invalid_serial"), "{bad}");
        }
        assert_eq!(parse_retry_body(br#"{"serial": true}"#), Err("bad_request"));
    }

    #[test]
    fn range_parsing() {
        assert_eq!(parse_range(&HeaderMap::new(), 100), None);
        assert_eq!(parse_range(&h("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(parse_range(&h("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(parse_range(&h("bytes=90-500"), 100), Some((90, 99)));
        assert_eq!(parse_range(&h("bytes=-10"), 100), Some((90, 99)));
        assert_eq!(parse_range(&h("bytes=100-"), 100), None);
        assert_eq!(parse_range(&h("bytes=5-1"), 100), None);
        assert_eq!(parse_range(&h("bytes=0-1,5-6"), 100), None);
        assert_eq!(parse_range(&h("items=0-1"), 100), None);
    }

    #[test]
    fn ranged_response_statuses() {
        let body = bytes::Bytes::from(vec![7u8; 100]);
        assert_eq!(ranged_response(&HeaderMap::new(), body.clone()).status(), StatusCode::OK);
        let r = ranged_response(&h("bytes=10-19"), body.clone());
        assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(r.headers()[header::CONTENT_RANGE], "bytes 10-19/100");
        assert_eq!(r.headers()[header::CONTENT_LENGTH], "10");
        assert_eq!(
            ranged_response(&h("bytes=200-"), body).status(),
            StatusCode::RANGE_NOT_SATISFIABLE
        );
    }

    #[tokio::test]
    async fn the_page_has_an_etag_per_language_and_answers_304() {
        let with_cookie = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::COOKIE, v.parse().unwrap());
            h
        };
        let ja = ui(with_cookie("pca_lang=ja"), RawQuery(None)).await;
        assert_eq!(ja.status(), StatusCode::OK);
        let etag = ja.headers()[header::ETAG].clone();
        let vary = ja.headers()[header::VARY].to_str().unwrap().to_string();
        assert!(vary.contains("Cookie") && vary.contains("Accept-Language"), "{vary}");
        let mut again = with_cookie("pca_lang=ja");
        again.insert(header::IF_NONE_MATCH, etag.clone());
        assert_eq!(ui(again, RawQuery(None)).await.status(), StatusCode::NOT_MODIFIED);
        let de = ui(with_cookie("pca_lang=de"), RawQuery(None)).await;
        assert_ne!(de.headers()[header::ETAG], etag);
        // The address wins over the cookie.
        let q = ui(with_cookie("pca_lang=de"), RawQuery(Some("lang=ja".into()))).await;
        assert_eq!(q.headers()[header::ETAG], etag);
        // One language's file: ETag, 304, and nothing for a code it does not have.
        let f = i18n_file(Path("ko.json".into()), HeaderMap::new()).await;
        assert_eq!(f.status(), StatusCode::OK);
        let mut h = HeaderMap::new();
        h.insert(header::IF_NONE_MATCH, f.headers()[header::ETAG].clone());
        assert_eq!(i18n_file(Path("ko.json".into()), h).await.status(), StatusCode::NOT_MODIFIED);
        // Not a language file name. ar.json comes from the pack when that pack has console text.
        assert_eq!(i18n_file(Path("nope.json".into()), HeaderMap::new()).await.status(), StatusCode::NOT_FOUND);
        assert_eq!(i18n_file(Path("ko".into()), HeaderMap::new()).await.status(), StatusCode::NOT_FOUND);
        // A language outside the nine comes from the translations pack, with the same headers.
        // Right to left stays out until the page can show it.
        use crate::locales_store::testing;
        let packed = testing::gz(2026112199, |v| {
            for (code, word) in [("it", "Consola"), ("ar", "لوحة")] {
                v["langs"][code]["console"] = testing::console(word);
            }
        });
        testing::use_gz(&packed);
        let it = i18n_file(Path("it.json".into()), HeaderMap::new()).await;
        assert_eq!(it.status(), StatusCode::OK);
        assert_eq!(it.headers()[header::CACHE_CONTROL], "no-cache");
        let mut h = HeaderMap::new();
        h.insert(header::IF_NONE_MATCH, it.headers()[header::ETAG].clone());
        assert_eq!(i18n_file(Path("it.json".into()), h).await.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(i18n_file(Path("fa.json".into()), HeaderMap::new()).await.status(), StatusCode::NOT_FOUND);
        assert_eq!(i18n_file(Path("ar.json".into()), HeaderMap::new()).await.status(), StatusCode::OK);
        testing::use_builtin();
    }

    #[test]
    fn channel_errors_carry_a_code_and_the_field() {
        let e: anyhow::Error = crate::notify::ChannelError::new("missing_field", "token", "bot token is empty").into();
        let body = channel_error_body("telegram", &e);
        assert_eq!((body["code"].as_str(), body["field"].as_str()), (Some("missing_field"), Some("token")));
        assert_eq!(body["kind"], "telegram");
        assert_eq!(body["error"], "bot token is empty");
        // Behind a context it is still found.
        let wrapped = e.context("sending the test message");
        assert_eq!(channel_error_body("telegram", &wrapped)["code"], "missing_field");
        // Errors without a code fall back to a generic one.
        let plain = anyhow::anyhow!("boom");
        assert_eq!(channel_error_body("ntfy", &plain)["code"], "send_failed");
    }

    async fn recent_send(state: &CallsState, token: Option<&str>, body: Value) -> Response {
        let mut headers = HeaderMap::new();
        if let Some(t) = token {
            headers.insert("x-calls-token", t.parse().unwrap());
        }
        notify_send(
            State(state.clone()),
            headers,
            Query(TokenQuery { token: None }),
            Json(serde_json::from_value(body).unwrap()),
        )
        .await
    }

    async fn recent_get(state: &CallsState, token: Option<&str>, after: Option<&str>) -> Response {
        let mut headers = HeaderMap::new();
        if let Some(t) = token {
            headers.insert("x-calls-token", t.parse().unwrap());
        }
        notify_recent(
            State(state.clone()),
            headers,
            Query(RecentQuery { token: None, after: after.map(str::to_string) }),
        )
        .await
    }

    async fn recent_json(r: Response) -> Value {
        assert_eq!(r.status(), StatusCode::OK);
        serde_json::from_str(&body_text(r).await).unwrap()
    }

    fn recent_state(tag: &str) -> CallsState {
        let root = std::env::temp_dir().join(format!("bageo-{tag}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        quick_state(&root)
    }

    fn recent_marker(tag: &str) -> String {
        format!("{tag}-{}", uuid::Uuid::new_v4().simple())
    }

    #[tokio::test]
    async fn recent_route_needs_the_password() {
        let mut state = recent_state("recent-auth");
        state.settings.calls_ui_token = "recent-test-pw".into();
        let marker = recent_marker("auth");
        let r = recent_get(&state, None, None).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        // Sending without the password is refused and leaves nothing behind.
        let r = recent_send(&state, None, json!({"body": marker, "kind": "sms"})).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        let ok = recent_json(recent_get(&state, Some("recent-test-pw"), Some("0")).await).await;
        assert_eq!(ok["ok"], true);
        assert!(ok["events"].as_array().unwrap().iter().all(|e| e["text"] != marker.as_str()));
    }

    #[tokio::test]
    async fn forwarded_text_is_dropped_when_receiving_is_off() {
        let state = recent_state("sms-receive-off");
        state.settings_store.apply_patch(&json!({"sms_receive": false})).unwrap();
        let marker = recent_marker("smsoff");
        let r = recent_send(&state, None, json!({"body": marker, "kind": "sms", "from": "0912345678", "text": marker, "reference": "fwd:1"})).await;
        let v = recent_json(r).await;
        assert_eq!(v["ok"], true);
        assert_eq!(v["skipped"], "sms_receive_off");
        let page = state.sms.list(crate::sms_store::now_ms(), 15, "", None, 20, &|_| String::new());
        assert_eq!(page.total, 0);
        let recent = recent_json(recent_get(&state, None, Some("0")).await).await;
        assert!(recent["events"].as_array().unwrap().iter().all(|e| e["text"] != marker.as_str()));
    }

    #[tokio::test]
    async fn recent_route_without_after_only_gives_last_id() {
        let state = recent_state("recent-noafter");
        let _ = recent_send(&state, None, json!({"body": recent_marker("noafter")})).await;
        for after in [None, Some(""), Some("abc"), Some("-1"), Some("1.5")] {
            let v = recent_json(recent_get(&state, None, after).await).await;
            assert_eq!(v["ok"], true, "after {after:?}");
            assert!(v["last_id"].as_u64().unwrap() > 0, "after {after:?}");
            assert_eq!(v["events"], json!([]), "after {after:?}");
        }
    }

    #[tokio::test]
    async fn recent_route_shows_what_notify_send_got() {
        let state = recent_state("recent-send");
        let start = recent_json(recent_get(&state, None, None).await).await["last_id"].as_u64().unwrap();
        let sms = recent_marker("sms");
        let plain = recent_marker("plain");
        let r = recent_send(
            &state,
            None,
            json!({"title": "Texts", "body": format!("Texts\n{sms}"), "kind": "SMS", "from": "+15555550123", "text": format!("  {sms}\n 簡訊內容 ")}),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(recent_json(r).await.get("ok").is_some());
        // An old-style request (no kind, from, text) still works.
        let r = recent_send(&state, None, json!({"body": format!("{plain}\nsecond line")})).await;
        assert_eq!(r.status(), StatusCode::OK);
        // An empty body is refused and not recorded.
        let r = recent_send(&state, None, json!({"body": "  ", "kind": "sms", "text": "x"})).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);

        let v = recent_json(recent_get(&state, None, Some(&start.to_string())).await).await;
        let events = v["events"].as_array().unwrap();
        let first = events.iter().find(|e| e["text"].as_str().is_some_and(|t| t.contains(&sms))).expect("sms event");
        assert_eq!(first["kind"], "sms");
        assert_eq!(first["title"], "Texts");
        assert_eq!(first["from"], "+15555550123");
        assert_eq!(first["text"], format!("{sms} 簡訊內容"));
        let second = events.iter().find(|e| e["text"] == plain.as_str()).expect("plain event");
        assert_eq!(second["kind"], "message");
        assert_eq!(second["title"], "Bageo");
        assert_eq!(second["from"], "");
        let (a, b) = (first["id"].as_u64().unwrap(), second["id"].as_u64().unwrap());
        assert!(a < b && b <= v["last_id"].as_u64().unwrap());
        assert!(events.windows(2).all(|w| w[0]["id"].as_u64() < w[1]["id"].as_u64()));
        assert!(events.iter().all(|e| e["at_ms"].as_u64().unwrap() > 0));
        // Asking from the first event's id leaves only the later ones.
        let v = recent_json(recent_get(&state, None, Some(&a.to_string())).await).await;
        let events = v["events"].as_array().unwrap();
        assert!(events.iter().all(|e| e["id"].as_u64().unwrap() > a));
        assert!(events.iter().any(|e| e["id"].as_u64() == Some(b)));
    }

    fn sms_headers(token: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(t) = token {
            headers.insert("x-calls-token", t.parse().unwrap());
        }
        headers
    }

    async fn sms_get(state: &CallsState, token: Option<&str>, q: &str, before: Option<u64>, limit: Option<&str>) -> Response {
        let query = SmsListQuery {
            token: None,
            q: Some(q.to_string()),
            before: before.map(|b| b.to_string()),
            limit: limit.map(str::to_string),
        };
        sms_list(State(state.clone()), sms_headers(token), Query(query)).await
    }

    async fn sms_del(state: &CallsState, token: Option<&str>, id: &str) -> Response {
        sms_delete(State(state.clone()), sms_headers(token), Path(id.to_string()), Query(TokenQuery { token: None }), Extensions::new()).await
    }

    async fn sms_wipe(state: &CallsState, token: Option<&str>) -> Response {
        let mut headers = sms_headers(token);
        headers.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        sms_clear(State(state.clone()), headers, Query(TokenQuery { token: None }), Extensions::new()).await
    }

    fn sms_texts(v: &Value) -> Vec<String> {
        v["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn sms_routes_need_the_password() {
        let mut state = recent_state("sms-auth");
        state.settings.calls_ui_token = "sms-test-pw".into();
        let pw = Some("sms-test-pw");
        let sms = json!({"body": "New SMS", "kind": "sms", "from": "+15555550123", "text": "kept"});
        assert_eq!(recent_send(&state, pw, sms.clone()).await.status(), StatusCode::OK);
        // Without the password nothing is stored, shown or removed.
        assert_eq!(recent_send(&state, None, sms).await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(sms_get(&state, None, "", None, None).await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(sms_get(&state, Some("wrong-pw"), "", None, None).await.status(), StatusCode::UNAUTHORIZED);
        let id = recent_json(sms_get(&state, pw, "", None, None).await).await["messages"][0]["id"].as_u64().unwrap();
        assert_eq!(sms_del(&state, None, &id.to_string()).await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(sms_wipe(&state, None).await.status(), StatusCode::UNAUTHORIZED);
        let v = recent_json(sms_get(&state, pw, "", None, None).await).await;
        assert_eq!((v["ok"].as_bool(), v["total"].as_u64()), (Some(true), Some(1)));
        assert_eq!(sms_texts(&v), vec!["kept"]);
    }

    #[tokio::test]
    async fn sms_from_notify_send_is_listed_and_one_ref_is_one_message() {
        let state = recent_state("sms-send");
        let start = recent_json(recent_get(&state, None, None).await).await["last_id"].as_u64().unwrap();
        let marker = recent_marker("sms-once");
        let received = crate::sms_store::now_ms() - 4_000;
        let sms = json!({
            "title": "New SMS",
            "body": format!("From: +15555550123\nMessage: {marker}"),
            "kind": "SMS",
            "from": " +15555550123 ",
            "to": "+15555550100",
            "text": format!("{marker}\n第二行 ✓"),
            "serial": "TESTSERIAL01",
            "device": "Pixel Test",
            "received_ms": received,
            "ref": format!("ref-{marker}"),
        });
        // The forwarder sends a message again until a channel took it.
        for _ in 0..3 {
            assert_eq!(recent_send(&state, None, sms.clone()).await.status(), StatusCode::OK);
        }
        let v = recent_json(sms_get(&state, None, "", None, None).await).await;
        assert_eq!((v["total"].as_u64(), v["has_more"].as_bool()), (Some(1), Some(false)));
        assert_eq!(v["retention_days"], 15);
        let m = &v["messages"][0];
        assert_eq!(m["from"], "+15555550123");
        assert_eq!(m["from_name"], "");
        assert_eq!(m["to"], "+15555550100");
        assert_eq!(m["text"], format!("{marker}\n第二行 ✓"));
        assert_eq!((m["serial"].as_str(), m["device"].as_str()), (Some("TESTSERIAL01"), Some("Pixel Test")));
        assert_eq!(m["at_ms"].as_u64(), Some(received));
        assert!(m["id"].as_u64().unwrap() > 0);
        assert!(m.get("ref").is_none(), "the forwarder's key stays inside");
        // The desktop program hears of it once as well.
        let recent = recent_json(recent_get(&state, None, Some(&start.to_string())).await).await;
        let heard = recent["events"].as_array().unwrap().iter().filter(|e| e["text"].as_str().is_some_and(|t| t.contains(&marker))).count();
        assert_eq!(heard, 1);

        // Not a text message: not stored. Without a ref: every request is one.
        assert_eq!(recent_send(&state, None, json!({"body": "plain notice", "from": "x", "text": "y"})).await.status(), StatusCode::OK);
        assert_eq!(recent_send(&state, None, json!({"body": "b", "kind": "sms"})).await.status(), StatusCode::OK);
        for _ in 0..2 {
            let old_style = json!({"body": "b", "kind": "sms", "from": "+15555550124", "text": "no ref", "received_ms": "soon"});
            assert_eq!(recent_send(&state, None, old_style).await.status(), StatusCode::OK);
        }
        let v = recent_json(sms_get(&state, None, "", None, None).await).await;
        assert_eq!(v["total"], 3);
        assert_eq!(sms_texts(&v), vec!["no ref".to_string(), "no ref".to_string(), format!("{marker}\n第二行 ✓")]);
        // The settings decide how long they are kept.
        state.settings_store.apply_patch(&json!({"retention_days": 40})).unwrap();
        assert_eq!(recent_json(sms_get(&state, None, "", None, None).await).await["retention_days"], 40);
    }

    /// A phone left locked for days after a restart: the hook forwarded the text when it came;
    /// at the unlock Android wrote it to the inbox with that day's date, and the forwarder sent
    /// it again under its inbox ref. The same phone, sender, text and sent time from the other
    /// reader is taken once; two texts from one reader are two, even alike to the second.
    #[tokio::test]
    async fn sms_held_until_the_unlock_and_sent_again_is_taken_once() {
        let state = recent_state("sms-held");
        let start = recent_json(recent_get(&state, None, None).await).await["last_id"].as_u64().unwrap();
        let marker = recent_marker("sms-held");
        let sent = crate::sms_store::now_ms() / 1000 * 1000 - 3 * 86_400_000;
        let sms = |r: &str, sent_ms: u64| {
            json!({
                "body": format!("From: +15555550123\nMessage: {marker}"), "kind": "sms",
                "from": "+15555550123", "text": marker, "serial": "TESTSERIAL01",
                "received_ms": sent + 4_000, "sent_ms": sent_ms, "ref": format!("{r}-{marker}"),
            })
        };
        assert_eq!(recent_send(&state, None, sms("hook:a", sent)).await.status(), StatusCode::OK);
        let res = recent_send(&state, None, sms("inbox:1", sent)).await;
        assert_eq!(res.status(), StatusCode::OK);
        let v = recent_json(res).await;
        assert_eq!((v["ok"].as_bool(), v["skipped"].as_str()), (Some(true), Some("duplicate")));
        let list = recent_json(sms_get(&state, None, "", None, None).await).await;
        assert_eq!(list["total"], 1);
        let recent = recent_json(recent_get(&state, None, Some(&start.to_string())).await).await;
        let heard = recent["events"].as_array().unwrap().iter().filter(|e| e["text"].as_str().is_some_and(|t| t.contains(&marker))).count();
        assert_eq!(heard, 1, "the desktop program hears of it once");
        // The hook's message stood for one copy: another inbox row is another text.
        assert_eq!(recent_json(recent_send(&state, None, sms("inbox:2", sent)).await).await["skipped"], Value::Null);
        // Its hook file is its copy; one more hook file is one more text, even with the same
        // words in the same second.
        assert_eq!(recent_json(recent_send(&state, None, sms("hook:b", sent)).await).await["skipped"], "duplicate");
        assert_eq!(recent_json(recent_send(&state, None, sms("hook:c", sent)).await).await["skipped"], Value::Null);
        // Another sent time is another message, even with the same words.
        assert_eq!(recent_json(recent_send(&state, None, sms("inbox:3", sent + 3_000)).await).await["skipped"], Value::Null);
        assert_eq!(recent_json(sms_get(&state, None, "", None, None).await).await["total"], 4);
    }

    #[tokio::test]
    async fn sms_route_searches_pages_and_names_senders() {
        let state = recent_state("sms-list");
        let serial = format!("SMSTEST{}", uuid::Uuid::new_v4().simple());
        crate::notify::remember_device(&serial, "Pixel Label");
        state.contacts.upsert_by_number("+15555550123", "王小明", "", "").await.unwrap();
        let rows = [
            ("+15555550123", "Your code is 123456"),
            ("+15555550124", "您的驗證碼是 654321"),
            ("+15555550125", "認証コードは 111222 です"),
            ("+15555550126", "인증번호는 333444 입니다"),
            ("+15555550127", "رمز التحقق هو 555666"),
            ("+15555550128", "รหัสยืนยันของคุณคือ 777888"),
            ("+15555550129", "Votre code est 999000 😀"),
        ];
        for (from, text) in rows {
            let sms = json!({"body": "New SMS", "kind": "sms", "from": from, "text": text, "serial": serial});
            assert_eq!(recent_send(&state, None, sms).await.status(), StatusCode::OK);
        }
        // Newest first, a page at a time.
        let first = recent_json(sms_get(&state, None, "", None, Some("3")).await).await;
        assert_eq!((first["total"].as_u64(), first["has_more"].as_bool()), (Some(7), Some(true)));
        assert_eq!(sms_texts(&first), vec![rows[6].1, rows[5].1, rows[4].1]);
        let last_id = first["messages"][2]["id"].as_u64().unwrap();
        let second = recent_json(sms_get(&state, None, "", Some(last_id), Some("10")).await).await;
        assert_eq!(sms_texts(&second), vec![rows[3].1, rows[2].1, rows[1].1, rows[0].1]);
        assert_eq!(second["has_more"], false);
        // An odd limit falls back; it never goes past the range.
        assert_eq!(sms_texts(&recent_json(sms_get(&state, None, "", None, Some("abc")).await).await).len(), 7);
        assert_eq!(sms_texts(&recent_json(sms_get(&state, None, "", None, Some("0")).await).await).len(), 1);
        assert_eq!(sms_texts(&recent_json(sms_get(&state, None, "", None, Some("9999")).await).await).len(), 7);
        // The contact's name and the phone's name are filled in.
        let named = &second["messages"][3];
        assert_eq!((named["from"].as_str(), named["from_name"].as_str()), (Some("+15555550123"), Some("王小明")));
        assert_eq!(named["device"], "Pixel Label");
        assert_eq!(second["messages"][2]["from_name"], "");
        // Search: text in several languages, the sender, the contact's name.
        for (q, want) in [
            ("YOUR CODE", rows[0].1),
            ("驗證碼", rows[1].1),
            ("認証コード", rows[2].1),
            ("인증번호", rows[3].1),
            ("التحقق", rows[4].1),
            ("รหัสยืนยัน", rows[5].1),
            ("😀", rows[6].1),
            ("5550127", rows[4].1),
            ("王小明", rows[0].1),
        ] {
            let v = recent_json(sms_get(&state, None, q, None, None).await).await;
            assert_eq!(sms_texts(&v), vec![want], "q {q:?}");
            assert_eq!(v["total"], 7, "q {q:?}");
        }
        let none = recent_json(sms_get(&state, None, "no such text", None, None).await).await;
        assert_eq!((sms_texts(&none).len(), none["total"].as_u64(), none["has_more"].as_bool()), (0, Some(7), Some(false)));
        crate::notify::forget_device(&serial);
    }

    #[tokio::test]
    async fn sms_route_deletes_one_and_clears_all() {
        let state = recent_state("sms-del");
        for text in ["one", "two", "three"] {
            let sms = json!({"body": "New SMS", "kind": "sms", "from": "+15555550123", "text": text});
            assert_eq!(recent_send(&state, None, sms).await.status(), StatusCode::OK);
        }
        let v = recent_json(sms_get(&state, None, "", None, None).await).await;
        let two = v["messages"][1]["id"].as_u64().unwrap().to_string();
        assert_eq!(recent_json(sms_del(&state, None, &two).await).await, json!({"ok": true}));
        for missing in [two.as_str(), "0", "abc", "-1"] {
            let r = sms_del(&state, None, missing).await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND, "{missing}");
            assert_eq!(serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"], "not_found");
        }
        assert_eq!(sms_texts(&recent_json(sms_get(&state, None, "", None, None).await).await), vec!["three", "one"]);
        // Without a JSON content type (a form on another site) nothing is removed.
        let r = sms_clear(State(state.clone()), sms_headers(None), Query(TokenQuery { token: None }), Extensions::new()).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert_eq!(recent_json(sms_get(&state, None, "", None, None).await).await["total"], 2);
        assert_eq!(recent_json(sms_wipe(&state, None).await).await, json!({"ok": true, "removed": 2}));
        assert_eq!(recent_json(sms_wipe(&state, None).await).await, json!({"ok": true, "removed": 0}));
        assert_eq!(recent_json(sms_get(&state, None, "", None, None).await).await["total"], 0);
    }

    #[tokio::test]
    async fn retention_change_in_settings_cleans_everything_at_once() {
        let root = std::env::temp_dir().join(format!("bageo-retention-all-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let ago = |days: i64| (chrono::Utc::now() - chrono::Duration::days(days)).to_rfc3339();
        // Kept before this start: a call 10 days old and one 1 day old, AI errands that are over.
        let (old_call, new_call) = {
            let calls = crate::calls::CallStore::new(root.join("calls"), true, false);
            let a = calls.start("pixel-1", "+15555550123", 16000, "active").await.unwrap();
            let b = calls.start("pixel-1", "+15555550124", 16000, "active").await.unwrap();
            let ids = (a.id.clone(), b.id.clone());
            calls.finalize(a, "ended").await;
            calls.finalize(b, "ended").await;
            ids
        };
        let index = root.join("calls").join("index.json");
        let mut v: Value = serde_json::from_slice(&std::fs::read(&index).unwrap()).unwrap();
        for row in v["calls"].as_array_mut().unwrap() {
            let days = if row["id"] == old_call.as_str() { 10 } else { 1 };
            row["started_at"] = json!(ago(days));
        }
        std::fs::write(&index, serde_json::to_vec(&v).unwrap()).unwrap();
        let errands = json!({"errands": [
            {"id": "e-old", "status": "done", "created_at": ago(11), "updated_at": ago(10)},
            {"id": "e-new", "status": "done", "created_at": ago(2), "updated_at": ago(1)}
        ]});
        std::fs::write(root.join("errands.json"), serde_json::to_vec(&errands).unwrap()).unwrap();
        let state = quick_state(&root);
        state.settings_store.apply_patch(&json!({"retention_days": 15})).unwrap();
        // To-do items and text messages, 10 days old and recent.
        let task = |created: String| crate::tasks::TaskRecord {
            id: String::new(),
            created_at: created,
            updated_at: String::new(),
            call_id: "c".into(),
            serial: "pixel-1".into(),
            caller_id: "+15555550123".into(),
            status: crate::tasks::TaskStatus::Pending,
            intent: crate::tasks::TaskIntent::Appointment,
            summary: String::new(),
            transcript: String::new(),
            datetime_hint: None,
            reply_method: crate::tasks::ReplyMethod::None,
            reply_contact: None,
            contact_verified: false,
            voicemail_path: None,
            calendar_event_id: None,
            fulfill_error: None,
            openclaw_ref: None,
            events: vec![],
            appointment: None,
        };
        let old_task = state.task_store.create(task(ago(10))).await.unwrap().id;
        let new_task = state.task_store.create(task(ago(1))).await.unwrap().id;
        let now = crate::sms_store::now_ms();
        for (age_ms, text) in [(10 * 86_400_000u64, "十日前のメッセージ"), (43_200_000, "Mensaje de hoy")] {
            state.sms.push(now, 15, crate::sms_store::NewSms { received_ms: now - age_ms, from: "+15555550123", text, ..Default::default() });
        }
        let texts = || state.sms.list(now, 365, "", None, 50, &|_: &str| String::new()).messages.into_iter().map(|m| m.text).collect::<Vec<_>>();
        // What saving the settings does with the days (the handler itself also
        // sets the language for the whole program, which other tests read).
        let put = |patch: Value| {
            let before = state.settings_store.snapshot().retention_days;
            let rt = state.settings_store.apply_patch(&patch).unwrap();
            purge_after_fewer_days(&state, before, rt.retention_days);
        };
        // More days: nothing goes.
        put(json!({"retention_days": 30}));
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        assert!(state.store.get(&old_call).await.is_some());
        assert_eq!(texts().len(), 2);
        // Fewer days: everything older goes right away.
        put(json!({"retention_days": 5}));
        assert_eq!(state.settings_store.snapshot().retention_days, 5);
        let mut gone = false;
        for _ in 0..60 {
            if state.store.get(&old_call).await.is_none()
                && state.task_store.get(&old_task).await.is_none()
                && state.errands.get("e-old").is_none()
                && texts().len() == 1
            {
                gone = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(gone, "the calls, to-do items, errands and texts older than 5 days went");
        assert!(state.store.get(&new_call).await.is_some());
        assert!(state.task_store.get(&new_task).await.is_some());
        assert!(state.errands.get("e-new").is_some());
        assert_eq!(texts(), vec!["Mensaje de hoy".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    // ---- SMS conversations: a simulated phone on the control connection, never a real one.

    fn sms_serial(tag: &str) -> String {
        format!("SMSCHAT{tag}{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
    }

    /// A phone connected over a test socket (its end is returned), with these SIMs.
    async fn sms_phone(state: &CallsState, serial: &str, sims: Value, texts: bool) -> crate::callback::test_socket::PhoneEnd {
        let (sink, phone) = crate::callback::test_socket::phone_socket().await;
        state.control.register_client(serial.to_string(), sink).await;
        state.control.set_supports_sms(serial, texts).await;
        state.errands.sims.note_list(serial, &sims);
        phone
    }

    async fn sms_receive(state: &CallsState, from: &str, text: &str, serial: &str, sub_id: Option<i64>, to: &str) {
        let body = json!({"body": "New SMS", "kind": "sms", "from": from, "text": text, "serial": serial, "sub_id": sub_id, "to": to});
        assert_eq!(recent_send(state, None, body).await.status(), StatusCode::OK);
    }

    fn sms_json_headers(token: Option<&str>) -> HeaderMap {
        let mut h = sms_headers(token);
        h.insert(header::CONTENT_TYPE, "application/json".parse().unwrap());
        h
    }

    async fn sms_post_send(state: CallsState, headers: HeaderMap, body: Value) -> Response {
        sms_send(State(state), headers, Query(TokenQuery { token: None }), axum::body::Bytes::from(body.to_string())).await
    }

    async fn sms_post_retry(state: CallsState, headers: HeaderMap, id: u64) -> Response {
        sms_retry(State(state), headers, Path(id.to_string()), Query(TokenQuery { token: None })).await
    }

    async fn sms_threads_get(state: &CallsState, token: Option<&str>, q: &str) -> Response {
        sms_threads(State(state.clone()), sms_headers(token), Query(SmsThreadsQuery { token: None, q: Some(q.to_string()) })).await
    }

    fn sms_thread_query(number: &str, before: Option<u64>, limit: Option<&str>) -> SmsThreadQuery {
        SmsThreadQuery {
            token: None,
            number: Some(number.to_string()),
            before: before.map(|b| b.to_string()),
            limit: limit.map(str::to_string),
        }
    }

    async fn sms_thread_get(state: &CallsState, number: &str, before: Option<u64>, limit: Option<&str>) -> Value {
        recent_json(sms_thread(State(state.clone()), sms_headers(None), Query(sms_thread_query(number, before, limit))).await).await
    }

    async fn sms_phone_gets(phone: &mut crate::callback::test_socket::PhoneEnd) -> Value {
        crate::callback::test_socket::next_json(phone, std::time::Duration::from_secs(3)).await.expect("the phone gets send_sms")
    }

    fn sms_thread_keys(v: &Value) -> Vec<String> {
        v["threads"].as_array().unwrap().iter().map(|t| t["key"].as_str().unwrap().to_string()).collect()
    }

    #[tokio::test]
    async fn sms_threads_route_groups_numbers_and_lists_lines() {
        let state = recent_state("sms-threads");
        let a = sms_serial("A");
        let b = sms_serial("B");
        let _phone = sms_phone(
            &state,
            &a,
            json!([{"sub_id": 1, "country": "tw", "slot": 0, "number": "0912000111"}, {"sub_id": 2, "country": "us", "slot": 1, "number": "+16505550100"}]),
            true,
        )
        .await;
        state.errands.sims.note_list(&b, &json!([{"sub_id": 5, "country": "jp", "slot": 0}]));
        let rows: [(&str, &str, &str, i64); 10] = [
            ("0912345678", "您的包裹已送達", a.as_str(), 1),
            ("(650) 555-0142", "See you at three", a.as_str(), 2),
            ("BankInfo", "Your statement is ready", a.as_str(), 1),
            ("090-1234-5678", "明日の予定を確認してください", b.as_str(), 5),
            ("+821012345678", "내일 회의는 오후 3시입니다", a.as_str(), 1),
            ("+966500000000", "موعدك غدا الساعة العاشرة", a.as_str(), 1),
            ("+66812345678", "พรุ่งนี้เจอกันที่ร้านกาแฟ", a.as_str(), 1),
            ("+34600000000", "¿Nos vemos mañana en la estación?", a.as_str(), 1),
            ("", "no sender at all", a.as_str(), 1),
            ("+886912345678", "第二則：明天見", a.as_str(), 1),
        ];
        for (from, text, serial, sub) in rows {
            sms_receive(&state, from, text, serial, Some(sub), "").await;
        }
        let v = recent_json(sms_threads_get(&state, None, "").await).await;
        assert_eq!((v["ok"].as_bool(), v["total"].as_u64(), v["retention_days"].as_u64()), (Some(true), Some(10), Some(15)));
        let keys = sms_thread_keys(&v);
        assert_eq!(keys.len(), 9, "0912… and +886912… are one conversation: {keys:?}");
        assert_eq!(keys[0], "+886912345678", "newest first");
        let t = &v["threads"][0];
        assert_eq!((t["count"].as_u64(), t["number"].as_str(), t["last_text"].as_str()), (Some(2), Some("+886912345678"), Some("第二則：明天見")));
        assert_eq!((t["last_dir"].as_str(), t["last_status"].as_str(), t["can_reply"].as_bool()), (Some("in"), Some(""), Some(true)));
        assert_eq!(t["last_in_at"], t["last_at"]);
        // Numbers are read in the country of the SIM that got them.
        assert!(keys.contains(&"+16505550142".to_string()), "{keys:?}");
        assert!(keys.contains(&"+819012345678".to_string()), "{keys:?}");
        let bank = v["threads"].as_array().unwrap().iter().find(|t| t["key"] == "bankinfo").unwrap();
        assert_eq!((bank["number"].as_str(), bank["can_reply"].as_bool()), (Some("BankInfo"), Some(false)));
        let nobody = v["threads"].as_array().unwrap().iter().find(|t| t["key"] == "~").unwrap();
        assert_eq!((nobody["number"].as_str(), nobody["can_reply"].as_bool()), (Some(""), Some(false)));
        // Every SIM is a line; only the connected phone that texts can send.
        let lines = v["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 3, "{lines:?}");
        let line = |serial: &str, sub: i64| lines.iter().find(|l| l["serial"] == serial && l["sub_id"] == sub).unwrap().clone();
        let a1 = line(&a, 1);
        assert_eq!((a1["number"].as_str(), a1["slot"].as_i64(), a1["can_send"].as_bool()), (Some("0912000111"), Some(0), Some(true)));
        assert_eq!(a1["device"], a.as_str(), "no name or model known: the serial");
        assert_eq!(line(&a, 2)["number"], "+16505550100");
        assert_eq!(line(&b, 5)["can_send"], false);
        // Search: contact name, number, text in several languages.
        state.contacts.upsert_by_number("+886912345678", "王小明", "", "").await.unwrap();
        for (q, key) in [
            ("包裹", "+886912345678"),
            ("王小明", "+886912345678"),
            ("0912345678", "+886912345678"),
            ("予定", "+819012345678"),
            ("회의는", "+821012345678"),
            ("الساعة", "+966500000000"),
            ("ร้านกาแฟ", "+66812345678"),
            ("MAÑANA", "+34600000000"),
            ("statement", "bankinfo"),
        ] {
            let v = recent_json(sms_threads_get(&state, None, q).await).await;
            assert_eq!(sms_thread_keys(&v), vec![key.to_string()], "q {q:?}");
            assert_eq!(v["total"], 10, "q {q:?}");
        }
        let named = recent_json(sms_threads_get(&state, None, "").await).await;
        assert_eq!(named["threads"][0]["name"], "王小明");
        assert!(sms_thread_keys(&recent_json(sms_threads_get(&state, None, "no such text").await).await).is_empty());
    }

    #[tokio::test]
    async fn sms_thread_route_finds_the_conversation_and_pages() {
        let state = recent_state("sms-thread");
        let a = sms_serial("A");
        let _phone = sms_phone(
            &state,
            &a,
            json!([{"sub_id": 1, "country": "tw", "number": "0912000111"}, {"sub_id": 2, "country": "tw", "number": "0912000222"}]),
            true,
        )
        .await;
        // The forwarder did not say which SIM: the number it was sent to tells.
        sms_receive(&state, "0912345678", "第一則", &a, None, "+886912000222").await;
        for i in 2..=6 {
            sms_receive(&state, "+886912345678", &format!("第{i}則"), &a, Some(1), "").await;
        }
        let texts = |v: &Value| v["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        for number in ["0912345678", "+886912345678", "0912-345-678", "+886 912 345 678", "912345678"] {
            let v = sms_thread_get(&state, number, None, None).await;
            assert_eq!((v["key"].as_str(), v["messages"].as_array().unwrap().len()), (Some("+886912345678"), 6), "{number}");
        }
        let v = sms_thread_get(&state, "0912345678", None, Some("2")).await;
        assert_eq!((texts(&v), v["has_more"].as_bool()), (vec!["第5則".to_string(), "第6則".to_string()], Some(true)), "oldest first");
        assert_eq!((v["number"].as_str(), v["can_reply"].as_bool()), (Some("+886912345678"), Some(true)));
        let m = &v["messages"][1];
        assert_eq!((m["dir"].as_str(), m["status"].as_str(), m["error"].as_str(), m["sub_id"].as_i64()), (Some("in"), Some(""), Some(""), Some(1)));
        assert_eq!(v["reply"], json!({"serial": a, "sub_id": 1}), "the newest received one came on SIM 1");
        let first_id = v["messages"][0]["id"].as_u64().unwrap();
        let older = sms_thread_get(&state, "0912345678", Some(first_id), Some("10")).await;
        assert_eq!((texts(&older).len(), older["has_more"].as_bool()), (4, Some(false)));
        assert_eq!(texts(&older)[0], "第一則");
        // A number with no conversation yet: empty, and a line to start one.
        let new = sms_thread_get(&state, "0987-654-321", None, None).await;
        assert_eq!((new["messages"].as_array().unwrap().len(), new["has_more"].as_bool()), (0, Some(false)));
        assert_eq!((new["number"].as_str(), new["can_reply"].as_bool()), (Some("0987654321"), Some(true)));
        assert_eq!(new["reply"], json!({"serial": a, "sub_id": 1}));
        // A sender name cannot be answered.
        sms_receive(&state, "BankInfo", "Your code is 123456", &a, Some(1), "").await;
        let bank = sms_thread_get(&state, "bankinfo", None, None).await;
        assert_eq!((bank["number"].as_str(), bank["can_reply"].as_bool(), texts(&bank).len()), (Some("BankInfo"), Some(false), 1));
        // Without the password: nothing.
        let mut locked = state.clone();
        locked.settings.calls_ui_token = "sms-thread-pw".into();
        let r = sms_thread(State(locked), sms_headers(None), Query(sms_thread_query("0912345678", None, None))).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn sms_reply_line_follows_the_received_message() {
        use crate::sms_store::SmsMessage;
        let line = |serial: &str, sub: Option<i64>, number: &str, can: bool| SmsLine {
            serial: serial.into(),
            sub_id: sub,
            number: number.into(),
            country: "tw".into(),
            can_send: can,
            ..Default::default()
        };
        let lines = vec![
            line("A", Some(1), "0912000111", true),
            line("A", Some(2), "0912000222", true),
            line("B", Some(1), "", false),
            line("C", None, "", true),
        ];
        let msg = |dir: &str, serial: &str, sub: Option<i64>, to: &str| SmsMessage {
            id: 1,
            at_ms: 1,
            from: "0912345678".into(),
            to: to.into(),
            text: "x".into(),
            serial: serial.into(),
            device: String::new(),
            reference: String::new(),
            dir: dir.into(),
            sub_id: sub,
            status: String::new(),
            error: String::new(),
            unread: false,
            sent_ms: 0,
            copy_ref: String::new(),
            match_key: String::new(),
        };
        let region = |_: &SmsMessage| Some("tw".to_string());
        let pick = |msgs: &[SmsMessage], lines: &[SmsLine]| sms_reply_line(msgs, lines, &region).map(|l| (l.serial.clone(), l.sub_id));
        let a = |sub: i64| Some(("A".to_string(), Some(sub)));
        // The SIM the newest received message came on.
        assert_eq!(pick(&[msg("in", "A", Some(2), "")], &lines), a(2));
        // No SIM given: the one whose number it was sent to.
        assert_eq!(pick(&[msg("in", "A", None, "+886912000222")], &lines), a(2));
        // No SIM and no number that matches: the phone's first SIM.
        assert_eq!(pick(&[msg("in", "A", None, "")], &lines), a(1));
        assert_eq!(pick(&[msg("in", "A", None, "0933000999")], &lines), a(1));
        assert_eq!(pick(&[msg("in", "A", Some(9), "")], &lines), a(1), "a SIM the phone no longer lists");
        // That phone cannot send now: the first line that can.
        assert_eq!(pick(&[msg("in", "B", Some(1), "")], &lines), a(1));
        assert_eq!(pick(&[msg("in", "Z", Some(1), "")], &lines), a(1), "an unknown phone");
        // A phone without a SIM list sends from its default SIM.
        assert_eq!(pick(&[msg("in", "C", None, "")], &lines), Some(("C".to_string(), None)));
        // Received ones win over sent ones; with none received, the newest sent one.
        let both = [msg("in", "A", Some(2), ""), msg("out", "C", None, "0912345678")];
        assert_eq!(pick(&both, &lines), a(2));
        assert_eq!(pick(&[msg("out", "C", None, "0912345678")], &lines), Some(("C".to_string(), None)));
        assert_eq!(pick(&[msg("out", "A", Some(2), "0912345678")], &lines), a(2));
        // A new conversation: the first line that can.
        assert_eq!(pick(&[], &lines), a(1));
        // No line can send: none.
        let offline: Vec<SmsLine> = lines.iter().map(|l| SmsLine { can_send: false, ..l.clone() }).collect();
        assert_eq!(pick(&[msg("in", "A", Some(2), "")], &offline), None);
        assert_eq!(pick(&[], &[]), None);
    }

    #[tokio::test]
    async fn sms_send_route_reports_what_the_phone_did() {
        let state = recent_state("sms-send-route");
        let a = sms_serial("A");
        let b = sms_serial("B");
        let c = sms_serial("C");
        let mut phone = sms_phone(&state, &a, json!([{"sub_id": 1, "country": "tw", "number": "0912000111"}]), true).await;
        let _old_app = sms_phone(&state, &b, json!([{"sub_id": 3, "country": "jp"}]), false).await;
        state.errands.sims.note_list(&c, &json!([{"sub_id": 4, "country": "tw"}]));
        let send = |to: &str, text: &str, serial: &str, sub: i64| {
            tokio::spawn(sms_post_send(state.clone(), sms_json_headers(None), json!({"to": to, "text": text, "serial": serial, "sub_id": sub})))
        };

        // Sent: the phone gets the number, the text and the SIM.
        let task = send("0912-345-678", "  你好，明天見  ", &a, 1);
        let got = sms_phone_gets(&mut phone).await;
        assert_eq!((got["type"].as_str(), got["to"].as_str(), got["text"].as_str(), got["sub_id"].as_i64()), (Some("send_sms"), Some("0912345678"), Some("你好，明天見"), Some(1)));
        let id = got["id"].as_str().unwrap().to_string();
        assert!(id.starts_with("sms-"));
        assert!(state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": id, "ok": true})).await);
        let v = recent_json(task.await.unwrap()).await;
        let m = &v["message"];
        assert_eq!((v["ok"].as_bool(), m["status"].as_str(), m["error"].as_str(), m["dir"].as_str()), (Some(true), Some("sent"), Some(""), Some("out")));
        assert_eq!((m["from"].as_str(), m["to"].as_str(), m["text"].as_str(), m["sub_id"].as_i64()), (Some("0912000111"), Some("0912345678"), Some("你好，明天見"), Some(1)));
        assert_eq!(format!("sms-{}", m["id"]), id);

        // The phone answers with an error code.
        let task = send("+886912345678", "Hola, ¿qué tal?", &a, 1);
        let got = sms_phone_gets(&mut phone).await;
        state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": got["id"], "ok": false, "error": "no_service"})).await;
        let v = recent_json(task.await.unwrap()).await;
        assert_eq!((v["ok"].as_bool(), v["message"]["status"].as_str(), v["message"]["error"].as_str()), (Some(false), Some("failed"), Some("no_service")));

        // No answer in time: not known yet. A late answer shows up in the conversation.
        let task = send("0912345678", "また明日", &a, 1);
        let late = sms_phone_gets(&mut phone).await;
        let v = recent_json(task.await.unwrap()).await;
        assert_eq!((v["ok"].as_bool(), v["message"]["status"].as_str()), (Some(false), Some("timeout")));
        let timed_out = v["message"]["id"].as_u64().unwrap();
        state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": late["id"], "ok": true})).await;
        let thread = sms_thread_get(&state, "0912345678", None, None).await;
        let statuses: Vec<(u64, String)> = thread["messages"].as_array().unwrap().iter().map(|m| (m["id"].as_u64().unwrap(), m["status"].as_str().unwrap().to_string())).collect();
        assert_eq!(statuses.len(), 3, "all three went to the same person");
        assert_eq!(statuses.iter().find(|(i, _)| *i == timed_out).unwrap().1, "sent");
        assert_eq!(thread["reply"], json!({"serial": a, "sub_id": 1}), "only sent ones: the line they went on");

        // Refused before anything is stored: lines that cannot send right now (409).
        let total = || async { recent_json(sms_threads_get(&state, None, "").await).await["total"].as_u64().unwrap() };
        let before = total().await;
        for (serial, sub, text) in [(&b, 3, "안녕하세요"), (&c, 4, "مرحبا")] {
            let r = send("0912345678", text, serial, sub).await.unwrap();
            assert_eq!(r.status(), StatusCode::CONFLICT, "{serial}");
            assert_eq!(serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"], "line_unavailable");
        }
        assert_eq!(total().await, before, "unavailable lines must not save outgoing records");

        // Refused before anything is stored: emergency, short, premium and invalid targets.
        for (body, code) in [
            (json!({"to": "110", "text": "hi", "serial": a, "sub_id": 1}), "not_allowed"),
            (json!({"to": "119", "text": "hi", "serial": a, "sub_id": 1}), "not_allowed"),
            (json!({"to": "911", "text": "hi", "serial": a, "sub_id": 1}), "not_allowed"),
            (json!({"to": "112", "text": "hi", "serial": a, "sub_id": 1}), "not_allowed"),
            (json!({"to": "0204-123-456", "text": "hi", "serial": a, "sub_id": 1}), "not_allowed"),
            (json!({"to": "+1 900-555-0100", "text": "hi", "serial": a, "sub_id": 1}), "not_allowed"),
            (json!({"to": "BankInfo", "text": "hi", "serial": a, "sub_id": 1}), "bad_number"),
            (json!({"to": "12", "text": "hi", "serial": a, "sub_id": 1}), "bad_number"),
            (json!({"to": "0912345678", "text": "hi", "serial": a, "sub_id": 9}), "bad_line"),
            (json!({"to": "0912345678", "text": "hi", "serial": "pixel-none", "sub_id": 1}), "bad_line"),
            (json!({"to": "0912345678", "text": "hi", "serial": a}), "bad_line"),
            (json!({"to": "0912345678", "text": "   ", "serial": a, "sub_id": 1}), "bad_text"),
            (json!({"to": "0912345678", "text": "字".repeat(501), "serial": a, "sub_id": 1}), "bad_text"),
            (json!(["not", "an", "object"]), "bad_request"),
        ] {
            let r = sms_post_send(state.clone(), sms_json_headers(None), body.clone()).await;
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{body}");
            assert_eq!(serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"], code, "{body}");
        }
        assert_eq!(total().await, before, "rejected numbers must not save outgoing records");
        // International valid number from a TW SIM is allowed.
        let task = send("+1 (650) 555-0142", "See you soon", &a, 1);
        let got = sms_phone_gets(&mut phone).await;
        assert_eq!(got["to"], "+16505550142");
        state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": got["id"], "ok": true})).await;
        assert_eq!(task.await.unwrap().status(), StatusCode::OK);
        let before = before + 1;
        // 500 characters is fine (and is sent).
        let task = send("0912345678", &"字".repeat(500), &a, 1);
        let got = sms_phone_gets(&mut phone).await;
        assert_eq!(got["text"].as_str().unwrap().chars().count(), 500);
        state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": got["id"], "ok": true})).await;
        assert_eq!(task.await.unwrap().status(), StatusCode::OK);
        let before = before + 1;
        // Not JSON (another site's form) or no password: refused, nothing stored or sent.
        let r = sms_post_send(state.clone(), sms_headers(None), json!({"to": "0912345678", "text": "hi", "serial": a, "sub_id": 1})).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let mut locked = state.clone();
        locked.settings.calls_ui_token = "sms-send-pw".into();
        let r = sms_post_send(locked.clone(), sms_json_headers(None), json!({"to": "0912345678", "text": "hi", "serial": a, "sub_id": 1})).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(sms_threads_get(&locked, None, "").await.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(total().await, before);
        assert!(crate::callback::test_socket::next_json(&mut phone, std::time::Duration::from_millis(200)).await.is_none());
    }

    /// A letter with its marks, or an emoji made of several parts, counts as one.
    /// 500 of those are sent whole; one more is refused. A letter with thousands
    /// of marks is refused even though it is one letter.
    #[tokio::test]
    async fn sms_send_counts_letters_not_code_points() {
        use unicode_segmentation::UnicodeSegmentation as _;
        let state = recent_state("sms-letters");
        let a = sms_serial("A");
        let mut phone = sms_phone(&state, &a, json!([{"sub_id": 1, "country": "tw", "number": "0912000111"}]), true).await;
        let send = |text: String| {
            tokio::spawn(sms_post_send(
                state.clone(),
                sms_json_headers(None),
                json!({"to": "0912345678", "text": text, "serial": &a, "sub_id": 1}),
            ))
        };
        let units = [
            "e\u{0301}",
            "\u{1F1F9}\u{1F1FC}",
            "\u{0E17}\u{0E35}\u{0E48}",
            "\u{0915}\u{093F}",
            "\u{0645}\u{064E}",
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}",
            "字",
            "Я",
        ];
        for unit in units {
            assert_eq!(unit.graphemes(true).count(), 1, "{unit:?}");
            let at = unit.repeat(crate::sms_store::SEND_MAX_LETTERS);
            if unit.chars().count() > 1 {
                assert!(at.chars().count() > crate::sms_store::SEND_MAX_LETTERS, "{unit:?}");
            }
            let task = send(at.clone());
            let got = sms_phone_gets(&mut phone).await;
            assert_eq!(got["text"].as_str(), Some(at.as_str()), "{unit:?}");
            assert_eq!(got["text"].as_str().unwrap().graphemes(true).count(), crate::sms_store::SEND_MAX_LETTERS, "{unit:?}");
            state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": got["id"], "ok": true})).await;
            assert_eq!(task.await.unwrap().status(), StatusCode::OK);
            let over = send(format!("{at}{unit}"));
            let r = over.await.unwrap();
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{unit:?}");
            assert_eq!(serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"], "bad_text", "{unit:?}");
        }
        let zalgo = format!("a{}", "\u{0301}".repeat(50_000));
        let r = send(zalgo).await.unwrap();
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert_eq!(serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"], "bad_text");
    }

    #[tokio::test]
    async fn sms_retry_route_only_sends_failed_ones_again() {
        let state = recent_state("sms-retry");
        let a = sms_serial("A");
        let mut phone = sms_phone(&state, &a, json!([{"sub_id": 1, "country": "tw", "number": "0912000111"}]), true).await;
        let task = tokio::spawn(sms_post_send(state.clone(), sms_json_headers(None), json!({"to": "0912345678", "text": "Ciao!", "serial": a, "sub_id": 1})));
        let got = sms_phone_gets(&mut phone).await;
        state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": got["id"], "ok": false, "error": "radio_off"})).await;
        let failed = recent_json(task.await.unwrap()).await["message"]["id"].as_u64().unwrap();

        // Without JSON: refused, still failed.
        let r = sms_post_retry(state.clone(), sms_headers(None), failed).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert_eq!(state.sms.get(failed).unwrap().status, "failed");
        // Sent again on the same line, as the same message.
        let task = tokio::spawn(sms_post_retry(state.clone(), sms_json_headers(None), failed));
        let again = sms_phone_gets(&mut phone).await;
        assert_eq!((again["id"].clone(), again["text"].as_str(), again["sub_id"].as_i64()), (got["id"].clone(), Some("Ciao!"), Some(1)));
        state.control.handle_sms_result(&json!({"type": "send_sms_result", "id": again["id"], "ok": true})).await;
        let v = recent_json(task.await.unwrap()).await;
        assert_eq!((v["ok"].as_bool(), v["message"]["id"].as_u64(), v["message"]["status"].as_str()), (Some(true), Some(failed), Some("sent")));
        // A sent one, a received one, an unknown one.
        let r = sms_post_retry(state.clone(), sms_json_headers(None), failed).await;
        assert_eq!(r.status(), StatusCode::CONFLICT);
        assert_eq!(serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"], "not_retryable");
        sms_receive(&state, "0912345678", "收到了", &a, Some(1), "").await;
        let received = state.sms.list(crate::sms_store::now_ms(), 15, "收到了", None, 1, &|_: &str| String::new()).messages[0].id;
        assert_eq!(sms_post_retry(state.clone(), sms_json_headers(None), received).await.status(), StatusCode::CONFLICT);
        assert_eq!(sms_post_retry(state.clone(), sms_json_headers(None), 42).await.status(), StatusCode::NOT_FOUND);
        assert!(crate::callback::test_socket::next_json(&mut phone, std::time::Duration::from_millis(200)).await.is_none());
    }

    #[tokio::test]
    async fn sms_thread_delete_route_removes_one_conversation() {
        let state = recent_state("sms-del-thread");
        let a = sms_serial("A");
        state.errands.sims.note_list(&a, &json!([{"sub_id": 1, "country": "tw"}]));
        sms_receive(&state, "0912345678", "第一則", &a, Some(1), "").await;
        sms_receive(&state, "+886912345678", "第二則", &a, Some(1), "").await;
        sms_receive(&state, "+16505550142", "other person", &a, Some(1), "").await;
        let del = |headers: HeaderMap, number: &str| {
            sms_thread_delete(State(state.clone()), headers, Query(sms_thread_query(number, None, None)), Extensions::new())
        };
        assert_eq!(del(sms_headers(None), "0912345678").await.status(), StatusCode::BAD_REQUEST);
        let mut locked = state.clone();
        locked.settings.calls_ui_token = "sms-del-pw".into();
        let r = sms_thread_delete(State(locked), sms_json_headers(None), Query(sms_thread_query("0912345678", None, None)), Extensions::new()).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(recent_json(sms_threads_get(&state, None, "").await).await["total"], 3);
        assert_eq!(recent_json(del(sms_json_headers(None), "0912345678").await).await, json!({"ok": true, "removed": 2}));
        assert_eq!(recent_json(del(sms_json_headers(None), "0912345678").await).await, json!({"ok": true, "removed": 0}));
        let v = recent_json(sms_threads_get(&state, None, "").await).await;
        assert_eq!((sms_thread_keys(&v), v["total"].as_u64()), (vec!["+16505550142".to_string()], Some(1)));
    }

    /// Tests that use this share one password: a sign-in with another ends the rest.
    fn sign_in_cookie_only(password: &str) -> HeaderMap {
        let mut headers = sms_json_headers(None);
        let key = crate::console_session::issue(password);
        headers.insert(header::COOKIE, format!("{}={key}", crate::console_session::COOKIE).parse().unwrap());
        headers
    }

    fn in_app_ext() -> Extensions {
        let mut ext = Extensions::new();
        ext.insert(crate::lan::InApp);
        ext
    }

    async fn code_of(r: Response) -> String {
        serde_json::from_str::<Value>(&body_text(r).await).unwrap()["code"].as_str().unwrap_or("").to_string()
    }

    #[tokio::test]
    async fn sms_deletes_need_the_console_password_itself() {
        let pw = "del-pw-1";
        let mut state = recent_state("sms-del-pw");
        let a = sms_serial("A");
        state.errands.sims.note_list(&a, &json!([{"sub_id": 1, "country": "tw"}]));
        for (n, t) in [("0912345678", "one"), ("0912345678", "two"), ("+16505550142", "three"), ("+16505550142", "four")] {
            sms_receive(&state, n, t, &a, Some(1), "").await;
        }
        let total = |s: &CallsState| s.sms.list(crate::sms_store::now_ms(), 15, "", None, 50, &|_: &str| String::new()).messages.len();
        let first_id = state.sms.list(crate::sms_store::now_ms(), 15, "", None, 50, &|_: &str| String::new()).messages[0].id;
        let q = || Query(TokenQuery { token: None });
        let locked = {
            let mut s = state.clone();
            s.settings.calls_ui_token = pw.into();
            s
        };
        // (a) Only a sign-in cookie: refused, nothing removed.
        let cookie = || sign_in_cookie_only(pw);
        let r = sms_delete(State(locked.clone()), cookie(), Path(first_id.to_string()), q(), Extensions::new()).await;
        assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"));
        let r = sms_clear(State(locked.clone()), cookie(), q(), Extensions::new()).await;
        assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"));
        let r = sms_thread_delete(State(locked.clone()), cookie(), Query(sms_thread_query("0912345678", None, None)), Extensions::new()).await;
        assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"));
        assert_eq!(total(&state), 4);
        // (b) The password itself on the request: removed.
        let with = sms_json_headers(Some(pw));
        let r = sms_delete(State(locked.clone()), with.clone(), Path(first_id.to_string()), q(), Extensions::new()).await;
        assert_eq!(r.status(), StatusCode::OK);
        let r = sms_thread_delete(State(locked.clone()), with.clone(), Query(sms_thread_query("0912345678", None, None)), Extensions::new()).await;
        assert_eq!(r.status(), StatusCode::OK);
        let r = sms_clear(State(locked.clone()), with.clone(), q(), Extensions::new()).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert_eq!(total(&state), 0);
        // (c) The phone app's own console needs no password.
        sms_receive(&state, "0912345678", "five", &a, Some(1), "").await;
        sms_receive(&state, "0912345678", "six", &a, Some(1), "").await;
        sms_receive(&state, "0912345678", "seven", &a, Some(1), "").await;
        let id = state.sms.list(crate::sms_store::now_ms(), 15, "", None, 50, &|_: &str| String::new()).messages[0].id;
        let r = sms_delete(State(locked.clone()), cookie(), Path(id.to_string()), q(), in_app_ext()).await;
        assert_eq!(r.status(), StatusCode::OK);
        let r = sms_thread_delete(State(locked.clone()), cookie(), Query(sms_thread_query("0912345678", None, None)), in_app_ext()).await;
        assert_eq!(r.status(), StatusCode::OK);
        sms_receive(&state, "0912345678", "eight", &a, Some(1), "").await;
        let r = sms_clear(State(locked.clone()), cookie(), q(), in_app_ext()).await;
        assert_eq!(recent_json(r).await["removed"], 1);
        // (d) No console password set: as before.
        sms_receive(&state, "0912345678", "nine", &a, Some(1), "").await;
        let r = sms_wipe(&state, None).await;
        assert_eq!(recent_json(r).await["removed"], 1);
    }

    #[tokio::test]
    async fn call_deletes_need_the_console_password_itself() {
        let pw = "del-pw-1";
        let root = std::env::temp_dir().join(format!("bageo-calldel-pw-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let mut locked = state.clone();
        locked.settings.calls_ui_token = pw.into();
        let finished = |n: &'static str| {
            let state = state.clone();
            async move {
                let mut c = state.store.start("pixel-test-1", n, 16000, "active").await.unwrap();
                c.write_uplink(&vec![11u8; 3200]);
                state.store.finalize(c, "ended").await
            }
        };
        let q = || Query(TokenQuery { token: None });
        let cookie = || sign_in_cookie_only(pw);
        let with = sms_json_headers(Some(pw));
        let (r1, r2, r3, r4) = (finished("0900000111").await, finished("0900000222").await, finished("0900000333").await, finished("0900000444").await);
        // (a) Only a sign-in cookie: refused, nothing removed.
        let r = call_delete(State(locked.clone()), cookie(), q(), Extensions::new(), Path(r1.id.clone())).await;
        assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"));
        let r = calls_clear(State(locked.clone()), cookie(), q(), Extensions::new()).await;
        assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"));
        for id in [&r1.id, &r2.id, &r3.id, &r4.id] {
            assert!(state.store.get(id).await.is_some());
        }
        // (b) The password itself on the request.
        let r = call_delete(State(locked.clone()), with.clone(), q(), Extensions::new(), Path(r1.id.clone())).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(state.store.get(&r1.id).await.is_none());
        // (c) The phone app's own console.
        let r = call_delete(State(locked.clone()), cookie(), q(), in_app_ext(), Path(r2.id.clone())).await;
        assert_eq!(r.status(), StatusCode::OK);
        assert!(state.store.get(&r2.id).await.is_none());
        let r = calls_clear(State(locked.clone()), with.clone(), q(), Extensions::new()).await;
        assert_eq!(recent_json(r).await["deleted"], 2);
        let r5 = finished("0900000555").await;
        let r = calls_clear(State(locked.clone()), cookie(), q(), in_app_ext()).await;
        assert_eq!(recent_json(r).await["deleted"], 1);
        assert!(state.store.get(&r5.id).await.is_none());
        // (d) No console password set: as before.
        let r6 = finished("0900000666").await;
        let r = call_delete(State(state.clone()), sms_headers(None), q(), Extensions::new(), Path(r6.id.clone())).await;
        assert_eq!(r.status(), StatusCode::OK);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn an_appointment_outlives_its_call_and_points_at_none() {
        let root = std::env::temp_dir().join(format!("bageo-calldel-appt-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let mut c = state.store.start("pixel-test-1", "0900000111", 16000, "active").await.unwrap();
        c.write_uplink(&vec![11u8; 3200]);
        let call = state.store.finalize(c, "ended").await;
        let mut task = crate::tasks::draft_from_voicemail(&call.id, "pixel-test-1", "0900000111", "", crate::tasks::ReplyMethod::None, None, false);
        task.intent = crate::tasks::TaskIntent::Appointment;
        task.appointment = Some(crate::appointments::Appointment {
            start: crate::appointments::calendar_calls::on(2, 10),
            status: crate::appointments::PENDING.into(),
            ..Default::default()
        });
        let id = state.task_store.create(task).await.unwrap().id;
        let q = || Query(TokenQuery { token: None });
        let shown = |state: CallsState| async move {
            let tasks = recent_json(tasks_list(State(state.clone()), sms_headers(None), Query(TokenQuery { token: None })).await).await;
            let bookings = recent_json(bookings_list(State(state), sms_headers(None), Query(TokenQuery { token: None })).await).await;
            (tasks["tasks"][0]["call_gone"].clone(), bookings["bookings"][0]["call_id"].clone())
        };
        assert_eq!(shown(state.clone()).await, (Value::Null, json!(call.id)));

        let r = call_delete(State(state.clone()), sms_headers(None), q(), Extensions::new(), Path(call.id.clone())).await;
        assert_eq!(recent_json(r).await["tasks_deleted"], 0);
        assert!(state.task_store.get(&id).await.is_some());
        assert_eq!(shown(state.clone()).await, (json!(true), json!("")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn sms_thread_read_route_marks_a_conversation_read_for_every_browser() {
        let state = recent_state("sms-read");
        let a = sms_serial("A");
        state.errands.sims.note_list(&a, &json!([{"sub_id": 1, "country": "tw"}]));
        sms_receive(&state, "0912345678", "第一則", &a, Some(1), "").await;
        sms_receive(&state, "+16505550142", "other person", &a, Some(1), "").await;
        let unread = |v: &Value| -> Vec<(String, u64)> {
            let mut out: Vec<(String, u64)> = v["threads"]
                .as_array()
                .unwrap()
                .iter()
                .map(|t| (t["key"].as_str().unwrap().to_string(), t["unread"].as_u64().unwrap()))
                .collect();
            out.sort();
            out
        };
        let both = |a: u64, b: u64| vec![("+16505550142".to_string(), a), ("+886912345678".to_string(), b)];
        assert_eq!(unread(&recent_json(sms_threads_get(&state, None, "").await).await), both(1, 1));
        let opened = sms_thread_get(&state, "+886912345678", None, None).await;
        assert_eq!(opened["messages"][0]["unread"], true);
        let seen = opened["messages"][0]["id"].as_u64().unwrap();
        sms_receive(&state, "0912345678", "第二則", &a, Some(1), "").await;
        let read = |headers: HeaderMap, number: &str, body: Value| {
            sms_thread_read(
                State(state.clone()),
                headers,
                Query(sms_thread_query(number, None, None)),
                axum::body::Bytes::from(body.to_string()),
            )
        };
        let up_to = json!({"up_to": seen});
        assert_eq!(read(sms_headers(None), "+886912345678", up_to.clone()).await.status(), StatusCode::BAD_REQUEST);
        assert_eq!(recent_json(read(sms_json_headers(None), "+886912345678", up_to).await).await, json!({"ok": true, "marked": 1}));
        let v = recent_json(sms_threads_get(&state, None, "").await).await;
        assert_eq!(unread(&v), both(1, 1), "the one that came in after stays unread");
        assert_eq!(recent_json(read(sms_json_headers(None), "0912345678", json!({})).await).await, json!({"ok": true, "marked": 1}));
        assert_eq!(unread(&recent_json(sms_threads_get(&state, None, "").await).await), both(1, 0));
        assert_eq!(read(sms_json_headers(None), "0912345678", json!([])).await.status(), StatusCode::BAD_REQUEST);
        let mut locked = state.clone();
        locked.settings.calls_ui_token = "sms-read-pw".into();
        let r = sms_thread_read(
            State(locked),
            sms_json_headers(None),
            Query(sms_thread_query("+16505550142", None, None)),
            axum::body::Bytes::from("{}"),
        )
        .await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(unread(&recent_json(sms_threads_get(&state, None, "").await).await), both(1, 0));
    }

    #[tokio::test]
    async fn call_get_includes_blacklist_prefix_matches_and_prefers_exact_contacts() {
        let state = recent_state("call-get-bl");
        state
            .contacts
            .upsert_by_number("0800*", "Toll-free spam prefix", "sales prefix", "blacklist")
            .await
            .unwrap();
        state
            .contacts
            .upsert_by_number("0800111222", "Friendly Airline", "vip support", "whitelist")
            .await
            .unwrap();

        let mut c1 = state.store.start("pixel-test-1", "0800999888", 16000, "active").await.unwrap();
        c1.set_sim(Some("tw".into()), None);
        let r1 = state.store.finalize(c1, "ended").await;

        let mut c2 = state.store.start("pixel-test-1", "0800111222", 16000, "active").await.unwrap();
        c2.set_sim(Some("tw".into()), None);
        let r2 = state.store.finalize(c2, "ended").await;

        let v1 = recent_json(
            call_get(State(state.clone()), HeaderMap::new(), Query(TokenQuery { token: None }), Path(r1.id)).await,
        )
        .await;
        assert_eq!(v1["contact"]["name"], "Toll-free spam prefix");
        assert_eq!(v1["contact"]["note"], "sales prefix");
        assert_eq!(v1["contact"]["kind"], "blacklist");

        let v2 = recent_json(
            call_get(State(state), HeaderMap::new(), Query(TokenQuery { token: None }), Path(r2.id)).await,
        )
        .await;
        assert_eq!(v2["contact"]["name"], "Friendly Airline");
        assert_eq!(v2["contact"]["kind"], "whitelist");
    }

    #[tokio::test]
    async fn initial_password_enforces_active_token_and_validates_payload() {
        let mut locked = recent_state("init-pw-locked");
        locked.settings.calls_ui_token = "env-secret".into();
        let st_resp = recent_json(
            auth_status(State(locked.clone()), HeaderMap::new(), Query(TokenQuery { token: None })).await,
        )
        .await;
        assert_eq!((st_resp["password_set"].clone(), st_resp["prompt_initial"].clone()), (json!(true), json!(false)));

        let r = initial_password(
            State(locked.clone()),
            sms_json_headers(None),
            Query(TokenQuery { token: None }),
            Extensions::new(),
            axum::body::Bytes::from_static(br#"{"password":"new-pw"}"#),
        )
        .await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

        let open = recent_state("init-pw-open");
        let empty = initial_password(
            State(open.clone()),
            sms_json_headers(None),
            Query(TokenQuery { token: None }),
            Extensions::new(),
            axum::body::Bytes::from_static(br#"{"password":"   "}"#),
        )
        .await;
        assert_eq!(empty.status(), StatusCode::BAD_REQUEST);

        // A new password needs 8 characters (counted as characters, not bytes).
        for (body, short) in [(r#"{"password":"seven77"}"#, true), (r#"{"password":"密碼密碼密碼密"}"#, true)] {
            let r = initial_password(
                State(open.clone()),
                sms_json_headers(None),
                Query(TokenQuery { token: None }),
                Extensions::new(),
                axum::body::Bytes::from(body.to_string()),
            )
            .await;
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{body}");
            let got: Value = serde_json::from_str(&body_text(r).await).unwrap();
            assert_eq!(got["code"], json!("password_too_short"), "{body} short={short}");
        }
        let r = settings_put(State(open.clone()), HeaderMap::new(), Query(TokenQuery { token: None }), Extensions::new(), Json(json!({"ui_password": " seven77 "}))).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let got: Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert_eq!(got["code"], json!("password_too_short"));
        assert!(open.settings_store.snapshot().ui_password.is_empty(), "nothing saved");
        assert!(!crate::settings_store::ui_password_too_short("eight888"));
        assert!(!crate::settings_store::ui_password_too_short(""), "empty keeps the saved one");

        let skipped = initial_password(
            State(open.clone()),
            sms_json_headers(None),
            Query(TokenQuery { token: None }),
            Extensions::new(),
            axum::body::Bytes::from_static(br#"{"skip":true}"#),
        )
        .await;
        // The console cannot be used without a password: no skipping it, except
        // in the phone app's own console, which needs none.
        assert_eq!(skipped.status(), StatusCode::BAD_REQUEST);
        let got: Value = serde_json::from_str(&body_text(skipped).await).unwrap();
        assert_eq!(got["code"], json!("password_required"));
        assert!(!open.settings_store.snapshot().ui_password_prompted);
        let mut in_app = Extensions::new();
        in_app.insert(crate::lan::InApp);
        let skipped = initial_password(
            State(open.clone()),
            sms_json_headers(None),
            Query(TokenQuery { token: None }),
            in_app,
            axum::body::Bytes::from_static(br#"{"skip":true}"#),
        )
        .await;
        assert_eq!(skipped.status(), StatusCode::OK);
        let skipped_json = recent_json(skipped).await;
        assert_eq!((skipped_json["ok"].clone(), skipped_json["password_set"].clone()), (json!(true), json!(false)));
        assert!(open.settings_store.snapshot().ui_password_prompted);
        // With no password yet, auth-status asks for the first one.
        let st = recent_json(auth_status(State(open.clone()), HeaderMap::new(), Query(TokenQuery { token: None })).await).await;
        assert_eq!((st["password_set"].clone(), st["authenticated"].clone(), st["prompt_initial"].clone()), (json!(false), json!(false), json!(true)));
    }

    #[tokio::test]
    async fn settings_put_refuses_a_short_new_mcp_token() {
        let open = recent_state("mcp-token-short");
        let r = settings_put(State(open.clone()), HeaderMap::new(), Query(TokenQuery { token: None }), Extensions::new(), Json(json!({"mcp_token": " too-short "}))).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let got: Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert_eq!(got["code"], json!("mcp_token_too_short"));
        assert!(open.settings_store.snapshot().mcp_token.is_empty(), "nothing saved");
    }

    /// Without a peer address the request is another device's. Elsewhere than
    /// on Windows `\\host\share` is no full path and never was taken.
    #[tokio::test]
    async fn settings_put_refuses_a_network_backup_folder_from_another_device() {
        let pw = "net-dir-pw-1";
        let mut state = recent_state("net-dir");
        state.settings.calls_ui_token = pw.into();
        let patch = json!({"backup_dir": r"\\192.0.2.10\backups", "owner_name": "Sam Example"});
        let r = settings_put(State(state.clone()), sms_json_headers(Some(pw)), Query(TokenQuery { token: None }), Extensions::new(), Json(patch)).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert_eq!(code_of(r).await, if cfg!(windows) { "backup_dir_network" } else { "backup_dir_unwritable" });
        let rt = state.settings_store.snapshot();
        assert!(rt.backup_dir.is_empty() && rt.owner_name != "Sam Example", "nothing saved");
    }

    /// A local address that takes one HTTP request and answers 200; the task
    /// gives the request as it came (head and body).
    async fn take_one_request() -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://127.0.0.1:{}/hook", listener.local_addr().unwrap().port());
        let task = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                if let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..end]).to_ascii_lowercase();
                    let len = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len {
                        break;
                    }
                }
                let n = s.read(&mut chunk).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok").await;
            String::from_utf8_lossy(&buf).into_owned()
        });
        (url, task)
    }

    async fn channel_test(state: &CallsState, channel: crate::notify::Channel) -> Response {
        channel_test_as(state, HeaderMap::new(), Extensions::new(), channel).await
    }

    async fn channel_test_as(state: &CallsState, headers: HeaderMap, ext: Extensions, channel: crate::notify::Channel) -> Response {
        notify_test(State(state.clone()), headers, Query(TokenQuery { token: None }), ext, Json(NotifyTestBody { channel })).await
    }

    #[tokio::test]
    async fn a_channel_test_to_a_new_address_needs_the_password_itself() {
        let pw = "del-pw-1";
        let mut state = recent_state("notify-test-pw");
        state.settings.calls_ui_token = pw.into();
        let (own, mut at_own) = take_one_request().await;
        state
            .settings_store
            .apply_patch(&json!({"notify_channels": [{"id": "w1", "kind": "webhook", "url": own, "token": "test-fake-token-1"}]}))
            .unwrap();
        let row = |id: &str, url: &str| crate::notify::Channel {
            id: id.into(),
            kind: "webhook".into(),
            url: url.into(),
            token: "test-fake-token-new".into(),
            ..Default::default()
        };

        // Only a sign-in: a new channel, or a saved one with another address, is
        // refused and nothing connects there.
        for id in ["", "w1"] {
            let (other, at_other) = take_one_request().await;
            let r = channel_test_as(&state, sign_in_cookie_only(pw), Extensions::new(), row(id, &other)).await;
            assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"), "{id:?}");
            assert!(
                tokio::time::timeout(std::time::Duration::from_millis(300), at_other).await.is_err(),
                "no request reached the new address"
            );
        }
        // The saved address with another token: refused as well, nothing sent.
        let r = channel_test_as(&state, sign_in_cookie_only(pw), Extensions::new(), row("w1", "")).await;
        assert_eq!((r.status(), code_of(r).await.as_str()), (StatusCode::FORBIDDEN, "current_password"));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(300), &mut at_own).await.is_err(),
            "no request with the other token"
        );
        // Not signed in at all: as before.
        let r = channel_test_as(&state, HeaderMap::new(), Extensions::new(), row("w1", "")).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

        // Only a sign-in, the saved channel as the page sends it: sent.
        let saved = crate::notify::Channel { token: String::new(), ..row("w1", "") };
        let r = channel_test_as(&state, sign_in_cookie_only(pw), Extensions::new(), saved).await;
        let (status, text) = (r.status(), body_text(r).await);
        assert_eq!(status, StatusCode::OK, "{text}");
        assert!(at_own.await.unwrap().to_ascii_lowercase().contains("authorization: bearer test-fake-token-1"));

        // The password itself, or the phone app's own console: a new address is tested.
        for (headers, ext) in [(sms_json_headers(Some(pw)), Extensions::new()), (sign_in_cookie_only(pw), in_app_ext())] {
            let (other, at_other) = take_one_request().await;
            let r = channel_test_as(&state, headers, ext, row("", &other)).await;
            let (status, text) = (r.status(), body_text(r).await);
            assert_eq!(status, StatusCode::OK, "{text}");
            assert!(at_other.await.unwrap().starts_with("POST /hook"));
        }

        // A Telegram token that would change the address is not sent, password or not.
        let odd = crate::notify::Channel {
            kind: "telegram".into(),
            token: "123:ABC/../x?".into(),
            target: "42".into(),
            ..Default::default()
        };
        let r = channel_test_as(&state, sms_json_headers(Some(pw)), Extensions::new(), odd).await;
        let v: Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert_eq!((v["code"].as_str(), v["field"].as_str()), (Some("bad_value"), Some("token")), "{v}");
    }

    #[tokio::test]
    async fn the_channel_test_sends_a_stored_token_only_to_its_own_address() {
        let state = recent_state("notify-test-token");
        let (own, at_own) = take_one_request().await;
        state
            .settings_store
            .apply_patch(&json!({"notify_channels": [{"id": "w1", "kind": "webhook", "url": own, "token": "test-fake-token-1"}]}))
            .unwrap();
        let row = |url: &str, token: &str| crate::notify::Channel {
            id: "w1".into(),
            kind: "webhook".into(),
            url: url.into(),
            token: token.into(),
            ..Default::default()
        };

        // Another address with the token left empty: refused, nothing sent there.
        let (other, at_other) = take_one_request().await;
        let r = channel_test(&state, row(&other, "")).await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let v: Value = serde_json::from_str(&body_text(r).await).unwrap();
        assert_eq!((v["code"].as_str(), v["field"].as_str()), (Some("missing_field"), Some("token")), "{v}");
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(300), at_other).await.is_err(),
            "no request reached the other address"
        );

        // The saved address (left empty on the page): the saved token goes with it.
        let r = channel_test(&state, row("", "")).await;
        let (status, text) = (r.status(), body_text(r).await);
        assert_eq!(status, StatusCode::OK, "{text}");
        let req = at_own.await.unwrap().to_ascii_lowercase();
        assert!(req.contains("authorization: bearer test-fake-token-1"), "{req}");

        // Another address with a token of its own: only that token.
        let (third, at_third) = take_one_request().await;
        let r = channel_test(&state, row(&third, "test-fake-token-new")).await;
        let (status, text) = (r.status(), body_text(r).await);
        assert_eq!(status, StatusCode::OK, "{text}");
        let req = at_third.await.unwrap().to_ascii_lowercase();
        assert!(req.contains("authorization: bearer test-fake-token-new") && !req.contains("test-fake-token-1"), "{req}");
        // The test saves nothing.
        assert_eq!(state.settings_store.snapshot().notify_channels[0].token, "test-fake-token-1");
    }

    #[tokio::test]
    async fn sms_threads_mark_short_and_premium_numbers_unreplyable() {
        let state = recent_state("sms-unreplyable");
        let a = sms_serial("A");
        let _phone = sms_phone(&state, &a, json!([{"sub_id": 1, "country": "tw"}]), true).await;
        sms_receive(&state, "110", "short notice", &a, Some(1), "").await;
        sms_receive(&state, "0204123456", "premium notice", &a, Some(1), "").await;
        let list = recent_json(sms_threads_get(&state, None, "").await).await;
        for row in list["threads"].as_array().unwrap() {
            assert_eq!(row["can_reply"].as_bool(), Some(false), "{row}");
        }
        assert_eq!(sms_thread_get(&state, "110", None, None).await["can_reply"].as_bool(), Some(false));
        assert_eq!(sms_thread_get(&state, "0204123456", None, None).await["can_reply"].as_bool(), Some(false));
    }

    #[test]
    fn phone_hello_old_and_new_apps() {
        // An app from before the mode switch: AI mode, cannot be switched from the page.
        let old = parse_phone_hello(&json!({
            "type": "hello", "serial": "pixel-10341", "mode": "CONTROL_IDLE",
            "model": "Pixel 7", "app_version": "0.2.0"
        }));
        assert_eq!(old.mode, PhoneMode::Ai);
        assert!(!old.supports_mode);
        assert_eq!((old.model.as_str(), old.app_version.as_str()), ("Pixel 7", "0.2.0"));
        let new = parse_phone_hello(&json!({
            "type": "hello", "mode": "CONTROL_IDLE", "phone_mode": "normal", "in_call": true
        }));
        assert_eq!(new.mode, PhoneMode::Normal);
        assert!(new.supports_mode && new.in_call);
        // The connection kind is never taken for the phone mode.
        let odd = parse_phone_hello(&json!({"phone_mode": "CONTROL_IDLE"}));
        assert_eq!((odd.mode, odd.supports_mode), (PhoneMode::Ai, false));
    }

    #[test]
    fn mode_reply_parsing() {
        let ok = parse_mode_reply(&json!({"type": "set_mode_result", "id": "x", "ok": true, "mode": "normal", "error": ""}));
        assert_eq!(ok, ModeReply { ok: true, mode: Some(PhoneMode::Normal), error: String::new() });
        let fail = parse_mode_reply(&json!({"ok": false, "mode": "ai", "error": "dialer_failed"}));
        assert_eq!((fail.mode, fail.error.as_str()), (Some(PhoneMode::Ai), "dialer_failed"));
        // Whatever the phone sends ends up as a plain code.
        assert_eq!(parse_mode_reply(&json!({"ok": false, "error": "<b>x</b> y"})).error, "bxby");
        assert_eq!(parse_mode_reply(&json!({})).error, "failed");
    }

    #[test]
    fn mode_reply_json_shape() {
        let ok = ModeReply { ok: true, mode: Some(PhoneMode::Ai), error: String::new() };
        assert_eq!(mode_reply_json(&ok), json!({"ok": true, "mode": "ai", "error_code": null}));
        assert_eq!(
            mode_reply_json(&ModeReply::failed(None, "timeout")),
            json!({"ok": false, "mode": null, "error_code": "timeout"})
        );
    }

    #[test]
    fn switch_blockers() {
        assert_eq!(switch_blocker(false, true, false), Some("offline"));
        assert_eq!(switch_blocker(true, false, false), Some("unsupported"));
        assert_eq!(switch_blocker(true, true, true), Some("in_call"));
        assert_eq!(switch_blocker(true, true, false), None);
    }

    #[test]
    fn mode_reply_goes_only_to_its_phone() {
        let devices = PhoneDevices::default();
        let (tx, mut rx) = oneshot::channel();
        devices.waiting().insert("id1".into(), ("pixel-1".into(), tx));
        devices.on_mode_reply("pixel-2", &json!({"id": "id1", "ok": true, "mode": "normal"}));
        assert!(rx.try_recv().is_err());
        devices.on_mode_reply("pixel-1", &json!({"id": "id1", "ok": true, "mode": "normal"}));
        assert_eq!(rx.try_recv().unwrap().mode, Some(PhoneMode::Normal));
    }

    #[test]
    fn disconnected_phone_is_never_in_call() {
        let hello = parse_phone_hello(&json!({"phone_mode": "normal", "in_call": true}));
        let p = PhoneEntry { sink: None, hello, last_seen_ms: 5, wifi: false, trusted: true };
        let v = phone_json("pixel-1", &p, true);
        assert_eq!((v["connected"].clone(), v["in_call"].clone()), (json!(false), json!(false)));
        assert_eq!(v["mode"], json!("normal"));
    }

    #[test]
    fn the_phone_list_says_usb_or_wifi() {
        let devices = PhoneDevices::new();
        let hello = |model: &str| parse_phone_hello(&json!({"model": model, "phone_mode": "ai"}));
        devices.phones().insert("pixel-usb".into(), PhoneEntry { sink: None, hello: hello("Pixel A"), last_seen_ms: 1, wifi: false, trusted: true });
        devices.phones().insert("pixel-air".into(), PhoneEntry { sink: None, hello: hello("Pixel B"), last_seen_ms: 1, wifi: false, trusted: true });
        devices.set_wifi("pixel-air", true);
        devices.set_wifi("pixel-none", true);
        let list = devices.list_json(&[]);
        let link = |serial: &str| list.iter().find(|p| p["serial"] == serial).map(|p| p["link"].clone());
        assert_eq!(link("pixel-usb"), Some(json!("usb")));
        assert_eq!(link("pixel-air"), Some(json!("wifi")));
        assert_eq!(link("pixel-none"), None, "set_wifi does not add a phone");
        assert_eq!(devices.wifi_count(), 0, "only connected phones count");
    }

    #[test]
    fn the_phone_list_has_audio_fit_only_from_newer_apps() {
        let devices = PhoneDevices::new();
        let old = parse_phone_hello(&json!({"model": "Old", "phone_mode": "ai"}));
        let new = parse_phone_hello(&json!({"model": "New", "phone_mode": "ai", "audio_fit": "untested"}));
        assert_eq!(old.audio_fit, None);
        assert_eq!(new.audio_fit, Some(crate::uplink_health::AudioFit::Untested));
        devices.phones().insert("pixel-old".into(), PhoneEntry { sink: None, hello: old, last_seen_ms: 1, wifi: false, trusted: true });
        devices.phones().insert("pixel-new".into(), PhoneEntry { sink: None, hello: new, last_seen_ms: 1, wifi: false, trusted: true });
        let fit = |devices: &PhoneDevices, serial: &str| {
            devices.list_json(&[]).into_iter().find(|p| p["serial"] == serial).map(|p| p.get("audio_fit").cloned())
        };
        assert_eq!(fit(&devices, "pixel-old"), Some(None), "older apps get no audio_fit field");
        assert_eq!(fit(&devices, "pixel-new"), Some(Some(json!("untested"))));

        // Each call's report replaces it; unknown values and unknown phones change nothing.
        devices.on_audio_fit("pixel-new", &json!({"type": "uplink_health", "audio_fit": "adjusted"}));
        assert_eq!(fit(&devices, "pixel-new"), Some(Some(json!("adjusted"))));
        devices.on_audio_fit("pixel-new", &json!({"type": "uplink_health", "audio_fit": "great"}));
        devices.on_audio_fit("pixel-new", &json!({"type": "uplink_health"}));
        assert_eq!(fit(&devices, "pixel-new"), Some(Some(json!("adjusted"))));
        devices.on_audio_fit("pixel-none", &json!({"audio_fit": "ok"}));
        assert_eq!(fit(&devices, "pixel-none"), None);
        // A report from an app that had not sent it in its hello adds it.
        devices.on_audio_fit("pixel-old", &json!({"audio_fit": "problem"}));
        assert_eq!(fit(&devices, "pixel-old"), Some(Some(json!("problem"))));
    }

    #[tokio::test]
    async fn audio_problem_needs_json_and_a_connected_phone() {
        let root = std::env::temp_dir().join(format!("bageo-afit-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        state.phones.phones().insert(
            "pixel-away".into(),
            PhoneEntry {
                sink: None,
                hello: parse_phone_hello(&json!({"phone_mode": "ai", "audio_fit": "ok"})),
                last_seen_ms: 1,
                wifi: false,
                trusted: true,
            },
        );
        assert_eq!(state.phones.mark_audio_problem("pixel-away").await, Err("offline"));
        assert_eq!(state.phones.mark_audio_problem("pixel-unknown").await, Err("offline"));
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let url = format!("{base}/api/devices/pixel-away/audio-problem");
        let form = client.post(&url).body("{}").send().await.unwrap();
        assert_eq!(form.status(), StatusCode::BAD_REQUEST);
        let away = client.post(&url).header("content-type", "application/json").body("{}").send().await.unwrap();
        assert_eq!(away.status(), StatusCode::CONFLICT);
        let body: Value = away.json().await.unwrap();
        assert_eq!(body["code"], json!("offline"), "{body}");
        // Nothing changed for a phone that could not be told.
        let listed = state.phones.list_json(&[]);
        assert_eq!(listed.iter().find(|p| p["serial"] == "pixel-away").unwrap()["audio_fit"], json!("ok"));
        // A phone id the console could never have sent.
        let bad = client
            .post(format!("{base}/api/devices/pixel.away/audio-problem"))
            .header("content-type", "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
        let body: Value = bad.json().await.unwrap();
        assert_eq!(body["code"], json!("invalid_serial"), "{body}");

        // With a console password: refused without it, checked further with it.
        let mut locked = state.clone();
        locked.settings.calls_ui_token = "afit-test-pw".into();
        let locked_base = spawn_router(locked).await;
        let locked_url = format!("{locked_base}/api/devices/pixel-away/audio-problem");
        let anon = client.post(&locked_url).header("content-type", "application/json").body("{}").send().await.unwrap();
        assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
        let wrong = client
            .post(&locked_url)
            .header("content-type", "application/json")
            .header("authorization", "Bearer wrong-pw")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
        let authed = client
            .post(&locked_url)
            .header("content-type", "application/json")
            .header("authorization", "Bearer afit-test-pw")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(authed.status(), StatusCode::CONFLICT, "the password lets it through to the phone check");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn quiet_phone(devices: &PhoneDevices, serial: &str, fit: &str) {
        let hello = parse_phone_hello(&json!({"phone_mode": "ai", "audio_fit": fit}));
        devices.phones().insert(serial.into(), PhoneEntry { sink: None, hello, last_seen_ms: 1, wifi: false, trusted: true });
    }

    fn live_call() -> crate::audio_fit::Call {
        crate::audio_fit::Call { live: true, owner_report: false, measure_only: false }
    }

    #[test]
    fn the_phone_list_keeps_the_retest_note_until_a_call_settles() {
        use crate::uplink_health::AudioFit;
        let devices = PhoneDevices::new();
        quiet_phone(&devices, "pixel-1", "adjusted");
        devices.fit.observe("pixel-1", AudioFit::Adjusted, Some(live_call()));
        devices.fit.did_not_hear("pixel-1");
        let flags = |devices: &PhoneDevices| {
            let list = devices.list_json(&[]);
            (list[0].get("audio_fit_retest").cloned(), list[0].get("audio_fit_noted").cloned(), list[0].get("audio_fit_ask").cloned())
        };
        assert_eq!(flags(&devices), (Some(json!(true)), None, None));
        // The next AI call is too short: the phone still reports the owner's problem.
        let short = json!({"type": "uplink_health", "audio_fit": "problem", "reason": "owner_report", "live": true, "measure_only": false});
        assert_eq!(devices.on_audio_fit("pixel-1", &short), None);
        assert_eq!(flags(&devices), (Some(json!(true)), None, None), "still waiting for the test");
        // A call that settles ends it, and the owner is asked again.
        let good = json!({"type": "uplink_health", "audio_fit": "ok", "live": true});
        assert_eq!(devices.on_audio_fit("pixel-1", &good), None);
        assert_eq!(flags(&devices), (None, None, Some(json!(true))));
    }

    #[test]
    fn a_phone_that_cannot_switch_settings_shows_noted_not_retest() {
        let devices = PhoneDevices::new();
        quiet_phone(&devices, "pixel-1", "ok");
        let report = json!({"type": "uplink_health", "audio_fit": "ok", "live": true, "measure_only": true});
        devices.on_audio_fit("pixel-1", &report);
        assert!(devices.list_json(&[])[0].get("audio_fit_ask").is_some());
        devices.fit.did_not_hear("pixel-1");
        let kept = json!({"type": "uplink_health", "audio_fit": "problem", "reason": "owner_report", "live": true, "measure_only": true});
        assert_eq!(devices.on_audio_fit("pixel-1", &kept), None);
        let v = &devices.list_json(&[])[0];
        assert_eq!(v["audio_fit_noted"], json!(true));
        assert!(v.get("audio_fit_retest").is_none() && v.get("audio_fit_ask").is_none());
    }

    #[test]
    fn the_phone_list_asks_once_after_a_call_and_keeps_the_answer() {
        use crate::audio_fit::Notice;
        use crate::uplink_health::AudioFit;
        let devices = PhoneDevices::new();
        quiet_phone(&devices, "pixel-1", "untested");
        assert_eq!(devices.fit_notice("pixel-1", Some(AudioFit::Untested), None), Some(Notice::AskTest));
        let flags = |devices: &PhoneDevices| {
            let list = devices.list_json(&[]);
            let p = list.iter().find(|p| p["serial"] == "pixel-1").unwrap().clone();
            (p.get("audio_fit_ask").cloned(), p.get("audio_fit_retest").cloned())
        };
        assert_eq!(flags(&devices), (None, None));
        let report = json!({"type": "uplink_health", "audio_fit": "adjusted", "live": true});
        assert_eq!(devices.on_audio_fit("pixel-1", &report), Some(Notice::Result(AudioFit::Adjusted)));
        assert_eq!(flags(&devices), (Some(json!(true)), None));
        assert!(devices.audio_heard("pixel-1"));
        assert_eq!(flags(&devices), (None, None));
        assert_eq!(devices.on_audio_fit("pixel-1", &report), None, "a later call does not ask again");
        assert_eq!(flags(&devices), (None, None));
        assert!(!devices.audio_heard("pixel-unknown"));
    }

    #[test]
    fn a_report_without_the_ai_voice_does_not_ask_and_a_second_user_copy_is_not_a_phone() {
        let devices = PhoneDevices::new();
        quiet_phone(&devices, "pixel-1", "ok");
        devices.fit.observe("pixel-1", crate::uplink_health::AudioFit::Ok, None);
        devices.on_audio_fit("pixel-1", &json!({"type": "uplink_health", "audio_fit": "ok", "live": false}));
        assert!(devices.list_json(&[]).iter().all(|p| p.get("audio_fit_ask").is_none()));
        quiet_phone(&devices, "pixel-1012345", "untested");
        assert_eq!(devices.fit_notice("pixel-1012345", Some(crate::uplink_health::AudioFit::Untested), None), None);
        assert!(!devices.audio_heard("pixel-1012345"));
    }

    #[test]
    fn the_owner_saying_no_asks_for_a_new_test_and_forgetting_the_phone_starts_over() {
        use crate::audio_fit::Notice;
        use crate::uplink_health::AudioFit;
        let devices = PhoneDevices::new();
        quiet_phone(&devices, "pixel-1", "ok");
        devices.fit.observe("pixel-1", AudioFit::Ok, Some(live_call()));
        assert!(devices.fit.did_not_hear("pixel-1"));
        let list = devices.list_json(&[]);
        assert_eq!(list[0]["audio_fit_retest"], json!(true));
        assert!(list[0].get("audio_fit_ask").is_none());
        assert_eq!(devices.forget("pixel-1"), Ok(true));
        assert_eq!(devices.fit_notice("pixel-1", Some(AudioFit::Untested), None), Some(Notice::AskTest));
    }

    #[tokio::test]
    async fn audio_heard_needs_json_and_a_known_phone() {
        let root = std::env::temp_dir().join(format!("bageo-aheard-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        quiet_phone(&state.phones, "pixel-1", "ok");
        state.phones.fit.observe("pixel-1", crate::uplink_health::AudioFit::Ok, Some(live_call()));
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let url = format!("{base}/api/devices/pixel-1/audio-heard");
        assert_eq!(client.post(&url).body("{}").send().await.unwrap().status(), StatusCode::BAD_REQUEST);
        assert!(state.phones.list_json(&[])[0].get("audio_fit_ask").is_some());
        let ok = client.post(&url).header("content-type", "application/json").body("{}").send().await.unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        assert!(state.phones.list_json(&[])[0].get("audio_fit_ask").is_none());
        let other = format!("{base}/api/devices/pixel-nope/audio-heard");
        let missing = client.post(&other).header("content-type", "application/json").body("{}").send().await.unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn console_url_from_public_url() {
        assert_eq!(phone_console_url(""), None);
        assert_eq!(phone_console_url("192.168.1.20:8787"), None);
        assert_eq!(phone_console_url("ftp://192.168.1.20"), None);
        assert_eq!(phone_console_url("http://"), None);
        assert_eq!(
            phone_console_url("http://192.168.1.20:8787").as_deref(),
            Some("http://192.168.1.20:8787/calls/")
        );
        assert_eq!(
            phone_console_url(" http://192.168.1.20:8787/calls/ ").as_deref(),
            Some("http://192.168.1.20:8787/calls/")
        );
        assert_eq!(phone_console_url("https://bageo.example/").as_deref(), Some("https://bageo.example/calls/"));
    }

    #[test]
    fn mode_body_parsing() {
        assert_eq!(parse_mode_body(br#"{"mode":"normal"}"#), Ok(PhoneMode::Normal));
        assert_eq!(parse_mode_body(br#"{"mode":" ai "}"#), Ok(PhoneMode::Ai));
        assert_eq!(parse_mode_body(br#"{"mode":"off"}"#), Err("invalid_mode"));
        assert_eq!(parse_mode_body(br#"{"mode":1}"#), Err("bad_request"));
        assert_eq!(parse_mode_body(br#"{}"#), Err("bad_request"));
        assert_eq!(parse_mode_body(b"mode=normal"), Err("bad_request"));
        assert_eq!(parse_mode_body(b""), Err("bad_request"));
    }

    #[tokio::test]
    async fn regions_api_lists_the_built_in_pack_and_wants_the_password() {
        let root = std::env::temp_dir().join(format!("bageo-regions-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = quick_state(&root);
        state.settings.calls_ui_token = "regions-test-pw".into();
        let no_token = packs_regions(State(state.clone()), HeaderMap::new(), Query(TokenQuery { token: None })).await;
        assert_eq!(no_token.status(), StatusCode::UNAUTHORIZED);
        let wrong = packs_regions(State(state.clone()), HeaderMap::new(), Query(TokenQuery { token: Some("nope".into()) })).await;
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);

        let ok = packs_regions(State(state.clone()), HeaderMap::new(), Query(TokenQuery { token: Some("regions-test-pw".into()) })).await;
        assert_eq!(ok.status(), StatusCode::OK);
        let got: Value = serde_json::from_str(&body_text(ok).await).unwrap();
        let pack = crate::packs_store::current();
        assert_eq!(got["version"], json!(pack.version));
        let regions = got["regions"].as_array().expect("regions is a list");
        assert_eq!(regions.len(), pack.regions.len());
        assert!(regions.len() > 10, "{} regions", regions.len());
        for r in regions {
            let code = r["code"].as_str().unwrap_or_default();
            assert!(!code.is_empty(), "{r}");
            assert!(r["countries"].is_array(), "{code}: countries");
            for key in ["en", "native", "zh"] {
                assert!(r["name"][key].as_str().is_some_and(|s| !s.is_empty()), "{code}: name.{key}");
            }
            assert!(r["lang"].as_str().is_some_and(|s| !s.is_empty()), "{code}: lang");
            assert!(r["status"].as_str().is_some_and(|s| !s.is_empty()), "{code}: status");
            for key in ["en", "zh", "zh_cn"] {
                assert!(r["delivery"][key].as_str().is_some_and(|s| !s.is_empty()), "{code}: delivery.{key}");
            }
        }
        let bubbles = got["bubbles"].as_object().expect("bubbles is a map");
        for code in ["tw", "cn", "hk-mo"] {
            if let Some(b) = bubbles.get(code) {
                for script in ["zh-CN", "zh-TW"] {
                    assert!(b[script]["p"].is_array() && b[script]["a"].is_array(), "{code}: bubbles.{script}");
                }
            }
        }
        let tw = regions.iter().find(|r| r["code"] == json!("tw")).expect("the pack has tw");
        assert!(tw["countries"].as_array().unwrap().contains(&json!("tw")));
        assert_eq!(tw["lang"], json!(pack.region("tw").unwrap().lang));
        let _ = std::fs::remove_dir_all(&root);
    }

    async fn spawn_router(state: CallsState) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = router(state);
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://127.0.0.1:{port}")
    }

    #[tokio::test]
    async fn closures_are_added_listed_and_ended_over_http() {
        let root = std::env::temp_dir().join(format!("bageo-closures-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = quick_state(&root);
        state.settings.calls_ui_token = "closures-pw".into();
        let base = spawn_router(state.clone()).await;
        let url = format!("{base}/api/booking/closures");
        let client = reqwest::Client::new();
        let day = |n: i64| (chrono::Local::now().date_naive() + chrono::Duration::days(n)).format("%Y-%m-%d").to_string();
        assert_eq!(client.get(&url).send().await.unwrap().status().as_u16(), 401);
        for method in [reqwest::Method::POST, reqwest::Method::DELETE] {
            assert_eq!(client.request(method.clone(), &url).json(&json!({})).send().await.unwrap().status().as_u16(), 401);
            assert_eq!(client.request(method, &url).bearer_auth("closures-pw").send().await.unwrap().status().as_u16(), 400);
        }
        for bad in [json!({"from": day(-1), "to": day(1)}), json!({"from": day(2), "to": day(1)}), json!({"from": day(1), "to": day(401)}), json!({"from": day(1)})] {
            let r = client.post(&url).bearer_auth("closures-pw").json(&bad).send().await.unwrap();
            assert_eq!(r.status().as_u16(), 400, "{bad}");
        }
        let added: Value = client.post(&url).bearer_auth("closures-pw").json(&json!({"from": day(1), "to": day(3), "cancel": true})).send().await.unwrap().json().await.unwrap();
        let c = &added["closures"][0];
        assert_eq!((&c["from"], &c["to"], &c["pending"]), (&json!(day(1)), &json!(day(3)), &json!(0)), "{added}");
        let ended: Value = client.delete(&url).bearer_auth("closures-pw").json(&json!({"id": c["id"]})).send().await.unwrap().json().await.unwrap();
        assert_eq!(ended, json!({"ok": true, "closures": []}));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The owner's own events: only with the calendar on this computer, signed in, as JSON.
    #[tokio::test]
    async fn bookings_and_the_owners_own_events_over_http() {
        use crate::appointments::{calendar_calls as cal, Appointment, BOOKED};
        let root = std::env::temp_dir().join(format!("bageo-own-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = quick_state(&root);
        state.settings.calls_ui_token = "own-pw".into();
        let base = spawn_router(state.clone()).await;
        let url = format!("{base}/api/booking/own");
        let client = reqwest::Client::new();
        let send = |method: reqwest::Method, body: Option<Value>| {
            let mut r = client.request(method, &url).bearer_auth("own-pw");
            if let Some(body) = body {
                r = r.json(&body);
            }
            async move {
                let r = r.send().await.unwrap();
                (r.status().as_u16(), r.json::<Value>().await.unwrap())
            }
        };
        let (get, post, delete) = (reqwest::Method::GET, reqwest::Method::POST, reqwest::Method::DELETE);
        // Bageo on the phone: there is no such thing.
        assert_eq!(send(get.clone(), None).await.0, 404);
        crate::appointments::keep_calendar_here(&state.task_store, &state.control, true);
        for method in [get.clone(), post.clone(), delete.clone()] {
            assert_eq!(client.request(method, &url).json(&json!({})).send().await.unwrap().status().as_u16(), 401);
        }
        for method in [post.clone(), delete.clone()] {
            assert_eq!(send(method.clone(), None).await.0, 400, "JSON only");
            assert_eq!(send(method, Some(json!([]))).await.1["code"], "bad_request");
        }
        assert_eq!(send(get.clone(), None).await, (200, json!({"ok": true, "events": [], "unreadable": false})));

        let event = |start: String, end: String| json!({"title": "看牙", "start": start, "end": end, "all_day": false});
        let (status, v) = send(post.clone(), Some(event(cal::on(2, 15), cal::on(2, 16)))).await;
        let made = v["event"].clone();
        assert_eq!((status, &v["ok"], &made["title"], &made["start"], &made["all_day"]), (200, &json!(true), &json!("看牙"), &json!(cal::on(2, 15)), &json!(false)), "{v}");
        assert_eq!(v["events"], json!([made]));
        let mut keys: Vec<&String> = made.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["all_day", "end", "id", "start", "title"]);
        for (bad, status, code) in [
            (event(cal::on(2, 16), cal::on(2, 15)), 400, "bad_time"),
            (event("tomorrow".into(), cal::on(2, 15)), 400, "bad_time"),
            (event(cal::on(2, 10), cal::on(34, 10)), 400, "too_long"),
            (json!({"id": "nobody", "start": cal::on(2, 9), "end": cal::on(2, 10)}), 404, "not_found"),
        ] {
            let (got, v) = send(post.clone(), Some(bad.clone())).await;
            assert_eq!((got, &v["ok"], v["code"].as_str()), (status, &json!(false), Some(code)), "{bad}: {v}");
        }

        // Over a booking: said with whom, and only with `force`, which leaves the booking.
        let appt = Appointment { start: cal::on(3, 10), end: cal::on(3, 11), caller_name: "Alex".into(), status: BOOKED.into(), tag: "tag-own".into(), ..Default::default() };
        let mut task = crate::tasks::draft_from_voicemail("call-own", cal::PHONE, "0912000001", "", crate::tasks::ReplyMethod::None, None, false);
        task.appointment = Some(appt);
        let task = state.task_store.create(task).await.unwrap();
        let mut over = event(cal::on(3, 9), cal::on(3, 12));
        over["id"] = made["id"].clone();
        let (status, v) = send(post.clone(), Some(over.clone())).await;
        assert_eq!((status, &v["ok"], v["code"].as_str(), &v["with"]), (409, &json!(false), Some("conflict"), &json!([{"start": cal::on(3, 10), "end": cal::on(3, 11), "name": "Alex"}])), "{v}");
        assert_eq!(send(get.clone(), None).await.1["events"][0]["start"], json!(cal::on(2, 15)), "nothing changed");
        over["force"] = json!(true);
        let (status, v) = send(post.clone(), Some(over)).await;
        assert_eq!((status, v["event"]["id"] == made["id"], v["events"].as_array().unwrap().len()), (200, true, 1), "{v}");
        assert_eq!(state.task_store.get(&task.id).await.unwrap().appointment, task.appointment);

        assert_eq!(send(delete.clone(), Some(json!({"id": made["id"]}))).await, (200, json!({"ok": true, "events": [], "unreadable": false})));
        let (status, v) = send(delete, Some(json!({"id": made["id"]}))).await;
        assert_eq!((status, v["code"].as_str()), (404, Some("not_found")));

        // A file that does not read: said so until the owner has changed the calendar.
        std::fs::create_dir_all(root.join("config")).unwrap();
        std::fs::write(crate::own_events::path(state.task_store.root()), "not json").unwrap();
        assert_eq!(send(get.clone(), None).await, (200, json!({"ok": true, "events": [], "unreadable": true})));
        let (status, v) = send(post, Some(event(cal::on(2, 9), cal::on(2, 10)))).await;
        assert_eq!((status, &v["unreadable"]), (200, &json!(false)), "{v}");
        assert_eq!(send(get.clone(), None).await.1["unreadable"], json!(false));

        // Or has said that they looked, which is fine to say with nothing to look at.
        let seen = format!("{url}/seen");
        assert_eq!(client.post(&seen).json(&json!({})).send().await.unwrap().status().as_u16(), 401);
        assert_eq!(client.post(&seen).bearer_auth("own-pw").send().await.unwrap().status().as_u16(), 400, "JSON only");
        std::fs::write(crate::own_events::path(state.task_store.root()), "not json").unwrap();
        assert_eq!(send(get.clone(), None).await.1["unreadable"], json!(true));
        for _ in 0..2 {
            let v: Value = client.post(&seen).bearer_auth("own-pw").json(&json!({})).send().await.unwrap().json().await.unwrap();
            assert_eq!(v, json!({"ok": true, "events": [], "unreadable": false}));
        }
        assert_eq!(send(get, None).await.1["unreadable"], json!(false));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The bookings page over HTTP, against a phone with a calendar: the
    /// answers' shape, the console password and JSON on every change.
    #[tokio::test]
    async fn bookings_are_listed_and_changed_over_http() {
        use crate::appointments::{calendar_calls as cal, Appointment, PENDING};
        let w = cal::world("rw").await;
        let root = std::env::temp_dir().join(format!("bageo-bookings-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = quick_state(&root);
        state.control = Arc::new(w.reg.clone());
        state.settings.calls_ui_token = "bookings-pw".into();
        state
            .settings_store
            .apply_patch(&json!({
                "appointment_mode": "confirm", "appointment_calendar": true, "appointment_accept": "hold", "appointment_sms": false,
                // The number has no country code: read by this, not by what other tests noted.
                "home_country": "tw",
                "appointment_hours": [{"days": "1234567", "from": "09:00", "to": "15:00"}],
            }))
            .unwrap();
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let post = |path: String, body: Value| {
            let (client, base) = (client.clone(), base.clone());
            async move {
                let r = client.post(format!("{base}{path}")).bearer_auth("bookings-pw").json(&body).send().await.unwrap();
                (r.status().as_u16(), r.json::<Value>().await.unwrap())
            }
        };
        let appt = Appointment { start: cal::on(2, 10), end: cal::on(2, 11), title: "Haircut".into(), caller_name: "Alex".into(), status: PENDING.into(), tag: "tag-http".into(), hold_until: cal::on(1, 10), ..Default::default() };
        let mut task = crate::tasks::draft_from_voicemail("call-http", cal::PHONE, "0912000001", "", crate::tasks::ReplyMethod::None, None, false);
        task.intent = crate::tasks::TaskIntent::Appointment;
        task.appointment = Some(appt);
        let id = state.task_store.create(task).await.unwrap().id;

        // Signed in, and JSON.
        assert_eq!(client.get(format!("{base}/api/bookings")).send().await.unwrap().status().as_u16(), 401);
        for action in ["cancel", "restore", "move", "write-calendar", "notify", "keep"] {
            let url = format!("{base}/api/appointments/{id}/{action}");
            assert_eq!(client.post(&url).json(&json!({})).send().await.unwrap().status().as_u16(), 401, "{action}");
            assert_eq!(client.post(&url).bearer_auth("bookings-pw").send().await.unwrap().status().as_u16(), 400, "{action}");
            let (status, v) = post(format!("/api/appointments/{id}/{action}"), json!({"reply": "fax"})).await;
            assert_eq!((status, &v["ok"], v["code"].as_str()), (400, &json!(false), Some("bad_request")), "{action}");
            let (status, v) = post(format!("/api/appointments/no-such/{action}"), json!({"start": cal::on(3, 10), "way": "sms"})).await;
            assert_eq!((status, v["error"].as_str()), (404, Some("not_found")), "{action}");
        }
        assert_eq!(post(format!("/api/appointments/{id}/burn"), json!({})).await.0, 404);
        // Not yet booked: it cannot be kept.
        let (status, v) = post(format!("/api/appointments/{id}/keep"), json!({"reply": "none"})).await;
        assert_eq!((status, v["error"].as_str()), (400, Some("bad_request")), "pending is not kept: {v}");
        let booked = Appointment {
            start: cal::on(4, 10),
            end: cal::on(4, 11),
            title: "Trim".into(),
            caller_name: "Alex".into(),
            status: crate::appointments::BOOKED.into(),
            tag: "tag-keep".into(),
            cancel_asked: true,
            ..Default::default()
        };
        let mut keep_task = crate::tasks::draft_from_voicemail("call-keep", cal::PHONE, "0912000001", "", crate::tasks::ReplyMethod::None, None, false);
        keep_task.intent = crate::tasks::TaskIntent::Appointment;
        keep_task.appointment = Some(booked);
        let kid = state.task_store.create(keep_task).await.unwrap().id;
        let (status, v) = post(format!("/api/appointments/{kid}/keep"), json!({"reply": "none"})).await;
        assert_eq!((status, &v["ok"], v["booking"]["can"]["keep"].as_bool(), v["booking"]["cancel_asked"].as_bool()), (200, &json!(true), Some(false), Some(false)), "{v}");
        let (status, v) = post(format!("/api/appointments/{kid}/keep"), json!({"reply": "none"})).await;
        assert_eq!((status, v["error"].as_str()), (409, Some("already_decided")), "{v}");

        let list: Value = client.get(format!("{base}/api/bookings")).bearer_auth("bookings-pw").send().await.unwrap().json().await.unwrap();
        assert_eq!((&list["ok"], &list["calendar"], list["next_free"].as_array().unwrap().len()), (&json!(true), &json!("ok"), 3), "{list}");
        let b = &list["bookings"][0];
        for key in [
            "id", "start", "end", "title", "name", "number", "state", "call_id", "reply", "reply_default", "hold_until", "replaces_start", "in_calendar", "event_id",
            "owner_changed", "time_unconfirmed", "unheard", "caller_notes", "notice", "cancelled_by", "can",
        ] {
            assert!(b.get(key).is_some(), "{key}: {b}");
        }
        assert_eq!((b["id"].as_str(), b["name"].as_str(), b["state"].as_str(), &b["notice"]), (Some(id.as_str()), Some("Alex"), Some("pending"), &Value::Null));
        assert_eq!(b["reply"], json!({"sms": false, "call": true}));

        // Taken: nothing changes until it is sent with `force`.
        w.cal.lock().unwrap().busy.push((cal::on(2, 10), cal::on(2, 11)));
        for _ in 0..2 {
            let (status, v) = post(format!("/api/tasks/{id}/confirm"), json!({"reply": "none"})).await;
            assert_eq!((status, &v["ok"], v["error"].as_str(), v["booking"]["state"].as_str()), (409, &json!(false), Some("conflict"), Some("conflict")), "{v}");
        }
        let (status, v) = post(format!("/api/tasks/{id}/confirm"), json!({"reply": "none", "force": true})).await;
        assert_eq!((status, &v["ok"], v["booking"]["state"].as_str(), &v["notice"]), (200, &json!(true), Some("confirmed"), &json!({"way": "none", "result": ""})), "{v}");
        assert!(v["task"]["appointment"].is_object() && v["message"].is_string(), "what the console has read so far");
        assert_eq!(post(format!("/api/tasks/{id}/confirm"), json!({})).await.1["error"], "already_decided");

        let (_, v) = post(format!("/api/appointments/{id}/move"), json!({"start": cal::on(2, 12), "reply": "none"})).await;
        assert_eq!((&v["ok"], &v["booking"]["start"]), (&json!(true), &json!(cal::on(2, 12))), "{v}");
        let (_, v) = post(format!("/api/appointments/{id}/cancel"), json!({"reply": "none"})).await;
        assert_eq!((&v["ok"], v["booking"]["state"].as_str(), v["booking"]["cancelled_by"].as_str()), (&json!(true), Some("cancelled"), Some("owner")), "{v}");
        assert!(w.cal.lock().unwrap().events.is_empty());
        let (status, v) = post(format!("/api/appointments/{id}/cancel"), json!({})).await;
        assert_eq!((status, v["error"].as_str()), (409, Some("already_decided")));
        let (_, v) = post(format!("/api/appointments/{id}/restore"), json!({"reply": "none"})).await;
        assert_eq!((&v["ok"], v["booking"]["state"].as_str()), (&json!(true), Some("confirmed")), "{v}");
        assert_eq!(post(format!("/api/appointments/{id}/write-calendar"), json!({})).await.1["error"], "already_decided");
        // No phone to dial: said so on the booking, not as a failure of the change.
        let (_, v) = post(format!("/api/appointments/{id}/notify"), json!({"way": "sms"})).await;
        assert_eq!(v["error"], "bad_request", "texts are off: {v}");

        // The one-tap links: the second of two presses finds it done.
        let raw = Some(format!("op=cancel_task&target={id}&exp=1&sig=x"));
        let press = |method| quick_action_run(state.clone(), method, HeaderMap::new(), raw.clone(), quick_query("cancel_task", &id), crate::calendar::QuickLink::Valid, None);
        let page = body_text(press(axum::http::Method::GET).await).await;
        assert!(page.contains("<form") && page.contains(&*crate::locale::notify_words().ap_cancel), "{page}");
        assert_eq!(press(axum::http::Method::POST).await.status(), StatusCode::OK);
        assert!(w.cal.lock().unwrap().events.is_empty());
        let again = press(axum::http::Method::POST).await;
        assert_eq!(again.status(), StatusCode::OK);
        assert!(body_text(again).await.contains(&*crate::locale::notify_words().ap_already));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn the_forwarder_reports_a_phones_sms_hook_and_the_phone_list_shows_it() {
        let root = std::env::temp_dir().join(format!("bageo-hook-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let serial = format!("TESTHOOK{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let post = |body: Value| {
            client
                .post(format!("{base}/api/sms/hook-status"))
                .header("content-type", "application/json")
                .body(body.to_string())
                .send()
        };
        let report = json!({"serial": serial, "device": "Test Phone", "state": "live", "reason": "ok",
            "android": "16", "sdk": 36, "locked_hooks": ["InboundSmsHandler.filterSms(6)"]});
        assert_eq!(post(report).await.unwrap().status(), StatusCode::OK);
        let bad = json!({"serial": serial, "state": "maybe"});
        assert_eq!(post(bad).await.unwrap().status(), StatusCode::BAD_REQUEST);
        let devices: Value = client.get(format!("{base}/api/devices")).send().await.unwrap().json().await.unwrap();
        let mine = devices["sms_hook"].as_array().unwrap().iter().find(|p| p["serial"] == json!(serial)).cloned().unwrap();
        assert_eq!((mine["state"].as_str(), mine["reason"].as_str(), mine["device"].as_str()), (Some("live"), Some("ok"), Some("Test Phone")));
        // Receiving texts turned off: every phone says off, whatever it reported.
        state.settings_store.apply_patch(&json!({"sms_receive": false})).unwrap();
        let devices: Value = client.get(format!("{base}/api/devices")).send().await.unwrap().json().await.unwrap();
        let mine = devices["sms_hook"].as_array().unwrap().iter().find(|p| p["serial"] == json!(serial)).cloned().unwrap();
        assert_eq!((mine["state"].as_str(), mine["reason"].as_str()), (Some("off"), Some("receive_off")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_call_is_translated_on_demand_from_the_phone_and_kept() {
        let root = std::env::temp_dir().join(format!("bageo-ctr-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let mut c = state.store.start("pixel-test-tr", "0900000222", 16000, "active").await.unwrap();
        c.write_uplink(&vec![42u8; 3200]);
        let r = state.store.finalize(c, "ended").await;
        let dialogue = "接聽：Hello, this is the assistant.\n對方：お荷物のお届けですが、今日の午後はご在宅ですか？\n接聽：承知いたしました。お伝えしておきます。";
        state
            .store
            .save_notes(&r.id, &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.into(), ..Default::default() })
            .await
            .unwrap();
        let url = format!("{base}/api/call/{}/translate", r.id);

        let asked: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
        assert!(asked["lines"].as_array().unwrap().iter().any(|l| l["i"] == 1), "{asked}");

        // No service set: nothing to translate with.
        let none = client.post(&url).header("content-type", "application/json").body("{}").send().await.unwrap();
        assert_eq!(none.status(), StatusCode::SERVICE_UNAVAILABLE);
        // A line number that needs nothing is not taken.
        let wrong = client
            .post(&url)
            .header("content-type", "application/json")
            .body(r#"{"lines":[{"i":7,"text":"x"}]}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(wrong.status(), StatusCode::SERVICE_UNAVAILABLE);
        // Not JSON: refused.
        let form = client.post(&url).body("{}").send().await.unwrap();
        assert_ne!(form.status(), StatusCode::OK);

        let ok = client
            .post(&url)
            .header("content-type", "application/json")
            .body(r#"{"lines":[{"i":1,"text":"  The parcel is here. Will you be home this afternoon?  "}]}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let kept = state.store.load_notes(&r.id).await.unwrap().dialogue_translations;
        assert_eq!(kept.len(), 3);
        assert!(kept[1].as_deref().is_some_and(|t| t.starts_with("The parcel")), "{kept:?}");
        assert!(kept[0].is_none());
        // A translated line is not offered again.
        let again: Value = client.get(&url).send().await.unwrap().json().await.unwrap();
        assert!(!again["lines"].as_array().unwrap().iter().any(|l| l["i"] == 1), "{again}");
    }

    /// A stand-in summary service. Every request body is kept. Values in the
    /// translation tests are made up.
    async fn translation_stand_in() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let seen = kept.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 8192];
                    let body_at = loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            let want = head
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            if buf.len() >= p + 4 + want {
                                break p + 4;
                            }
                        }
                    };
                    seen.lock().unwrap().push(String::from_utf8_lossy(&buf[body_at..]).into_owned());
                    let content = r#"[{"i":0,"t":"已翻譯一"},{"i":1,"t":"已翻譯二"},{"i":2,"t":"已翻譯三"}]"#;
                    let out = json!({"choices": [{"message": {"content": content}, "finish_reason": "stop"}]}).to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}",
                        out.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://127.0.0.1:{port}/v1"), seen)
    }

    fn clinic_with_secrets() -> crate::errands::universal::UniversalBrief {
        crate::errands::universal::UniversalBrief {
            private_refs: ["0900-123-987", "1987-03-04", "SYNTH-ID-9K2", "SYNTH-ADDR-7Q4 Lane 9", "4242-4242-4242-4242", "839261"]
                .map(str::to_string).to_vec(),
            ..Default::default()
        }
    }

    /// The translate button (finished record and live) sends nothing of an
    /// errand's call to the summary service (409 `errand_no_service`, plan
    /// §14.0 scope cut 2). A call that is not an errand is sent as said.
    #[tokio::test]
    async fn translating_an_errand_call_does_not_send_private_values() {
        let saved_lang = crate::locale::active();
        let saved_provider = crate::summary::provider();
        let root = std::env::temp_dir().join(format!("bageo-tr-redact-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let (base_url, seen) = translation_stand_in().await;
        state
            .settings_store
            .apply_patch(&json!({
                "summary_api_base": base_url,
                "summary_model": "stand-in-model",
                "summary_provider": "custom",
            }))
            .unwrap();
        let mut active = crate::locale::active();
        active.notify_lang = crate::locale::Lang::ZhTw;
        crate::locale::set_active(active);

        let secret = "お届け先は SYNTH-ADDR-7Q4 Lane 9、電話は 0900 123 987、0900-123-987、＋886 900 123 987、０９００ １２３ ９８７、番号 synth-id-9k2、カード 4242-4242-4242-4242 と 4242 4242 4242 4242、確認コード 839261 と 839-261、誕生日は 4 mars 1987。";
        let clean = "七時に予約済みです、ありがとうございます。";
        let plain = "今夜七時に四人の席を予約してください。";
        let live_line = "お届けの確認です。住所 SYNTH-ADDR-7Q4 Lane 9、電話 0900-123-987、番号 SYNTH-ID-9K2、コード 839-261。";

        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let mut finished = state.store.start("pixel-test-tr", "0900000222", 16000, "active").await.unwrap();
        finished.write_uplink(&vec![42u8; 3200]);
        let finished = state.store.finalize(finished, "ended").await;
        state
            .store
            .save_notes(
                &finished.id,
                &crate::calls::CallNotes {
                    summary: "s".into(),
                    dialogue: format!("對方：{secret}\n對方：{clean}"),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        state.errands.insert(crate::errands::Errand {
            id: "ck-tr".into(),
            record_id: finished.id.clone(),
            number: "0223456789".into(),
            task: "診所預約".into(),
            status: crate::errands::ON_CALL.into(),
            attempts: 1,
            brief: Some(clinic_with_secrets()),
            ..Default::default()
        });

        let mut other = state.store.start("pixel-test-tr", "0900000333", 16000, "active").await.unwrap();
        other.write_uplink(&vec![42u8; 3200]);
        let other = state.store.finalize(other, "ended").await;
        state
            .store
            .save_notes(
                &other.id,
                &crate::calls::CallNotes { summary: "s".into(), dialogue: format!("對方：{plain}"), ..Default::default() },
            )
            .await
            .unwrap();

        let live = state.store.start("pixel-test-tr", "0900000444", 16000, "active").await.unwrap();
        let live_id = live.id.clone();
        state.errands.insert(crate::errands::Errand {
            id: "ck-live".into(),
            record_id: live_id.clone(),
            number: "0223456789".into(),
            task: "診所預約".into(),
            status: crate::errands::ON_CALL.into(),
            attempts: 1,
            brief: Some(clinic_with_secrets()),
            ..Default::default()
        });

        let post = |url: String, body: String| {
            client.post(url).header("content-type", "application/json").body(body).send()
        };
        let done = post(format!("{base}/api/call/{}/translate", finished.id), "{}".into()).await.unwrap();
        assert_eq!(done.status(), StatusCode::CONFLICT);
        let done: Value = done.json().await.unwrap();
        assert_eq!(done["code"], "errand_no_service", "{done}");
        let untouched = post(format!("{base}/api/call/{}/translate", other.id), "{}".into()).await.unwrap();
        assert_eq!(untouched.status(), StatusCode::OK, "{}", untouched.text().await.unwrap_or_default());
        let live_res = post(
            format!("{base}/api/call/{live_id}/live/translate"),
            json!({"lines": [{"i": 0, "text": live_line}]}).to_string(),
        )
        .await
        .unwrap();
        assert_eq!(live_res.status(), StatusCode::CONFLICT);

        let bodies = seen.lock().unwrap().clone();
        let plain_req = bodies.iter().find(|b| b.contains("四人の席")).expect("a call that is not an errand is still translated");
        assert!(plain_req.contains(plain), "non-errand translation is unchanged: {plain_req}");
        let errand_reqs: Vec<_> = bodies.iter().filter(|b| !b.contains("四人の席")).cloned().collect();
        assert!(errand_reqs.is_empty(), "an errand's call is not sent to the summary service: {errand_reqs:?}");
        crate::locale::set_active(saved_lang);
        crate::summary::set_provider(saved_provider);
        let _ = std::fs::remove_dir_all(&root);
        let _keep = live;
    }

    /// #390 review: after the errand is done and sealed, and after its record is
    /// gone, Translate still must not send the address, birth date, document
    /// number or phone. On 3c63385c the sealed record leaks the first three,
    /// and a missing record leaks the phone too.
    #[tokio::test]
    async fn privtr2_a_sealed_or_missing_errand_translation_does_not_send_private_values() {
        let saved_lang = crate::locale::active();
        let saved_provider = crate::summary::provider();
        let root = std::env::temp_dir().join(format!("bageo-tr-sealed-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let (base_url, seen) = translation_stand_in().await;
        state
            .settings_store
            .apply_patch(&json!({
                "summary_api_base": base_url,
                "summary_model": "stand-in-model",
                "summary_provider": "custom",
            }))
            .unwrap();
        let mut active = crate::locale::active();
        active.notify_lang = crate::locale::Lang::ZhTw;
        crate::locale::set_active(active);

        let line = "お届け先は SYNTH-ADDR-7Q4 Lane 9、番号は SYNTH-ID-9K2、誕生日は 1987-03-04、電話は 0900-123-987 です。";
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let dialogue = format!("對方：{line}");

        let mut sealed_call = state.store.start("pixel-test-tr", "0900000555", 16000, "active").await.unwrap();
        sealed_call.write_uplink(&vec![42u8; 3200]);
        let sealed_call = state.store.finalize(sealed_call, "ended").await;
        state.errands.insert(crate::errands::Errand {
            id: "ck-sealed".into(),
            record_id: sealed_call.id.clone(),
            number: "0223456789".into(),
            task: "診所預約".into(),
            status: crate::errands::ON_CALL.into(),
            attempts: 1,
            brief: Some(clinic_with_secrets()),
            ..Default::default()
        });
        let masked = crate::errands::model_dialogue(&state.errands, Some("ck-sealed"), &sealed_call.id, &dialogue);
        assert!(!masked.is_empty() && !masked.contains("SYNTH-ADDR-7Q4"), "the mask is taken before seal: {masked}");
        state
            .store
            .save_notes(
                &sealed_call.id,
                &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.clone(), model_dialogue: masked, ..Default::default() },
            )
            .await
            .unwrap();
        state.errands.testing_finish("ck-sealed");

        let mut gone_call = state.store.start("pixel-test-tr", "0900000666", 16000, "active").await.unwrap();
        gone_call.write_uplink(&vec![42u8; 3200]);
        let gone_call = state.store.finalize(gone_call, "ended").await;
        state.errands.insert(crate::errands::Errand {
            id: "ck-gone".into(),
            record_id: gone_call.id.clone(),
            number: "0223456789".into(),
            task: "診所預約".into(),
            status: crate::errands::ON_CALL.into(),
            attempts: 1,
            brief: Some(clinic_with_secrets()),
            ..Default::default()
        });
        let masked = crate::errands::model_dialogue(&state.errands, Some("ck-gone"), &gone_call.id, &dialogue);
        state
            .store
            .save_notes(
                &gone_call.id,
                &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.clone(), model_dialogue: masked, ..Default::default() },
            )
            .await
            .unwrap();
        state.errands.testing_remove("ck-gone");

        let post = |id: &str| client.post(format!("{base}/api/call/{id}/translate")).header("content-type", "application/json").body("{}").send();
        // Errand calls: nothing goes to the summary service (plan §14.0 scope cut 2).
        let sealed_res = post(&sealed_call.id).await.unwrap();
        assert_eq!(sealed_res.status(), StatusCode::CONFLICT, "{}", sealed_res.text().await.unwrap_or_default());
        let gone_res = post(&gone_call.id).await.unwrap();
        assert_eq!(gone_res.status(), StatusCode::CONFLICT, "{}", gone_res.text().await.unwrap_or_default());
        assert!(seen.lock().unwrap().is_empty(), "nothing was sent");

        let secrets = ["SYNTH-ADDR-7Q4", "SYNTH-ID-9K2", "1987-03-04", "0900-123-987", "0900 123 987"];
        let bodies = seen.lock().unwrap().clone();
        let mut leaked = Vec::new();
        for body in &bodies {
            for secret in secrets {
                if body.contains(secret) {
                    leaked.push(secret.to_string());
                }
            }
        }
        leaked.sort();
        leaked.dedup();
        assert!(leaked.is_empty(), "leaked={leaked:?}");

        crate::locale::set_active(saved_lang);
        crate::summary::set_provider(saved_provider);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #390 third review P1-1: an errand cancelled (sealed) while its call is on,
    /// and one also deleted before the call's end: the masked copy the call's
    /// end takes has none of the address, birth date, document number or
    /// phone. Translate sends nothing of these or of an older record whose
    /// errand is sealed (plan §14.0 scope cut 2). On 3a7b202b the copy and the
    /// translation request carry the values.
    #[tokio::test]
    async fn privtr3_p1_1_an_errand_sealed_before_its_call_ends_sends_no_private_value() {
        let saved_lang = crate::locale::active();
        let saved_provider = crate::summary::provider();
        let root = std::env::temp_dir().join(format!("bageo-tr-cancel-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let (base_url, seen) = translation_stand_in().await;
        state
            .settings_store
            .apply_patch(&json!({
                "summary_api_base": base_url,
                "summary_model": "stand-in-model",
                "summary_provider": "custom",
            }))
            .unwrap();
        let mut active = crate::locale::active();
        active.notify_lang = crate::locale::Lang::ZhTw;
        crate::locale::set_active(active);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let dialogue = "對方：お届け先は SYNTH-ADDR-7Q4 Lane 9、番号は SYNTH-ID-9K2、誕生日は 1987-03-04、電話は 0900-123-987 です。\n對方：七時に予約済みです。";

        let mut records = Vec::new();
        let mut copies_leaked: Vec<String> = Vec::new();
        for (errand, deleted, legacy) in [("ck-cancel", false, false), ("ck-cancel-gone", true, false), ("ck-legacy", false, true)] {
            let mut call = state.store.start("pixel-test-tr", "0900000777", 16000, "active").await.unwrap();
            call.push_event(crate::errands::ERRAND_EVENT);
            call.write_uplink(&vec![42u8; 3200]);
            let call = state.store.finalize(call, "ended").await;
            state.errands.insert(crate::errands::Errand {
                id: errand.into(),
                record_id: call.id.clone(),
                number: "0223456789".into(),
                task: "診所預約".into(),
                status: if legacy { crate::errands::DONE.into() } else { crate::errands::ON_CALL.into() },
                attempts: 1,
                brief: Some(clinic_with_secrets()),
                legacy_private_records: if legacy { vec![call.id.clone()] } else { vec![] },
                ..Default::default()
            });
            let model_dialogue = if legacy {
                String::new()
            } else {
                // The owner cancels on the call: the seal comes before the call's end.
                state.errands.testing_finish(errand);
                if deleted {
                    state.errands.testing_remove(errand);
                }
                // The call's end takes its masked copy then: none of the values in it.
                let copy = crate::errands::model_dialogue(&state.errands, Some(errand), &call.id, dialogue);
                for secret in ["SYNTH-ADDR-7Q4", "SYNTH-ID-9K2", "1987-03-04", "0900-123-987"] {
                    if (!deleted && copy.is_empty()) || copy.contains(secret) {
                        copies_leaked.push(format!("{errand}: {secret}"));
                    }
                }
                copy
            };
            state
                .store
                .save_notes(&call.id, &crate::calls::CallNotes { summary: "s".into(), dialogue: dialogue.into(), model_dialogue, ..Default::default() })
                .await
                .unwrap();
            records.push((errand, call.id.clone()));
        }

        let mut answers = Vec::new();
        for (errand, id) in &records {
            let res = client.post(format!("{base}/api/call/{id}/translate")).header("content-type", "application/json").body("{}").send().await.unwrap();
            answers.push(format!("{errand}={}", res.status().as_u16()));
        }
        let bodies = seen.lock().unwrap().clone();
        let mut leaked = Vec::new();
        for body in &bodies {
            for secret in ["SYNTH-ADDR-7Q4", "SYNTH-ID-9K2", "1987-03-04", "0900-123-987"] {
                if body.contains(secret) {
                    leaked.push(secret);
                }
            }
        }
        leaked.sort();
        leaked.dedup();
        eprintln!("PRIVTR3 P1-1 translate answers={answers:?} requests={} leaked={leaked:?} copies_leaked={copies_leaked:?}", bodies.len());
        crate::locale::set_active(saved_lang);
        crate::summary::set_provider(saved_provider);
        let _ = std::fs::remove_dir_all(&root);
        assert!(leaked.is_empty() && copies_leaked.is_empty(), "leaked={leaked:?} copies_leaked={copies_leaked:?} answers={answers:?}");
        // Plan §14.0 scope cut 2: an errand's call is not sent to translate at all.
        assert!(bodies.is_empty() && answers.iter().all(|a| a.ends_with("=409")), "answers={answers:?} requests={}", bodies.len());
    }

    /// #390 third review P2-4: the call's page gets the owner's dialogue, not
    /// the masked copy kept for models. On 3a7b202b `model_dialogue` is in it.
    #[tokio::test]
    async fn privtr3_p2_4_the_call_page_does_not_get_the_masked_copy() {
        let root = std::env::temp_dir().join(format!("bageo-tr-page-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let mut call = state.store.start("pixel-test-tr", "0900000888", 16000, "active").await.unwrap();
        call.write_uplink(&vec![42u8; 3200]);
        let call = state.store.finalize(call, "ended").await;
        let notes = crate::calls::CallNotes {
            summary: "s".into(),
            dialogue: "對方：電話は 0900-123-987 です".into(),
            model_dialogue: "對方：電話は ••• です".into(),
            ..Default::default()
        };
        state.store.save_notes(&call.id, &notes).await.unwrap();
        let page: Value = reqwest::get(format!("{base}/api/call/{}", call.id)).await.unwrap().json().await.unwrap();
        let on_disk = state.store.load_notes(&call.id).await.unwrap();
        let _ = std::fs::remove_dir_all(&root);
        eprintln!("PRIVTR3 P2-4 notes keys={:?}", page["notes"].as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()));
        assert_eq!(page["notes"]["dialogue"], "對方：電話は 0900-123-987 です", "the owner reads the call as said");
        assert!(page["notes"].get("model_dialogue").is_none(), "{}", page["notes"]);
        assert_eq!(on_disk.model_dialogue, "對方：電話は ••• です", "the record on disk keeps it");
    }

    /// #390 third review P1-5: the phone sends an errand call's lines to
    /// translate a few at a time; a phone number or a code said over two or
    /// three requests reaches the summary service in no part, because an
    /// errand's call is not sent at all (409 `errand_no_service`, plan §14.0
    /// scope cut 2). A call that is not an errand is still translated. On
    /// 3a7b202b each part goes out.
    #[tokio::test]
    async fn privtr3_p1_5_a_number_said_over_live_requests_is_masked() {
        let saved_lang = crate::locale::active();
        let saved_provider = crate::summary::provider();
        let root = std::env::temp_dir().join(format!("bageo-tr-live-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let (base_url, seen) = translation_stand_in().await;
        state
            .settings_store
            .apply_patch(&json!({
                "summary_api_base": base_url,
                "summary_model": "stand-in-model",
                "summary_provider": "custom",
            }))
            .unwrap();
        let mut active = crate::locale::active();
        active.notify_lang = crate::locale::Lang::ZhTw;
        crate::locale::set_active(active);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let mut live = state.store.start("pixel-test-tr", "0900000999", 16000, "active").await.unwrap();
        live.push_event(crate::errands::ERRAND_EVENT);
        let live_id = live.id.clone();
        state.errands.insert(crate::errands::Errand {
            id: "ck-live-split".into(),
            record_id: live_id.clone(),
            number: "0223456789".into(),
            task: "診所預約".into(),
            status: crate::errands::ON_CALL.into(),
            attempts: 1,
            brief: Some(clinic_with_secrets()),
            ..Default::default()
        });
        let said = [
            "お電話番号は0900",
            "123-987でよろしいですか",
            "確認コードは839",
            "261ですね",
            "もう一度、番号は0900",
            "123",
            "987ですね",
            "お会計は3500円です",
            "ご予約は19時",
        ];
        let mut answers = Vec::new();
        for (i, text) in said.iter().enumerate() {
            let res = client
                .post(format!("{base}/api/call/{live_id}/live/translate"))
                .header("content-type", "application/json")
                .body(json!({"lines": [{"i": i, "text": text}]}).to_string())
                .send()
                .await
                .unwrap();
            answers.push(res.status().as_u16());
        }
        let errand_requests = seen.lock().unwrap().len();
        // The control: a call that is not an errand is still translated live.
        let plain = state.store.start("pixel-test-tr", "0900000998", 16000, "active").await.unwrap();
        let plain_res = client
            .post(format!("{base}/api/call/{}/live/translate", plain.id))
            .header("content-type", "application/json")
            .body(json!({"lines": [{"i": 0, "text": "お会計は3500円です"}]}).to_string())
            .send()
            .await
            .unwrap();
        let bodies = seen.lock().unwrap().clone();
        crate::locale::set_active(saved_lang);
        crate::summary::set_provider(saved_provider);
        let _ = std::fs::remove_dir_all(&root);
        let _keep = (live, plain);
        let mut leaked = Vec::new();
        for body in &bodies {
            for secret in ["0900", "123-987", "コードは839", "261です", "987です"] {
                if body.contains(secret) {
                    leaked.push(secret);
                }
            }
        }
        leaked.sort();
        leaked.dedup();
        eprintln!("PRIVTR3 P1-5 answers={answers:?} errand_requests={errand_requests} leaked={leaked:?} plain={}", plain_res.status());
        assert!(leaked.is_empty(), "leaked={leaked:?}");
        // Plan §14.0 scope cut 2: the phone shows an errand's lines as said.
        assert!(errand_requests == 0 && answers.iter().all(|a| *a == 409), "answers={answers:?} requests={errand_requests}");
        assert_eq!(plain_res.status(), StatusCode::OK);
        assert!(bodies.iter().any(|b| b.contains("3500円")), "a call that is not an errand is translated");
    }

    /// #390 fourth review P0-1: an errand cancelled and deleted while its
    /// call is still on (with or without a private phone number), and
    /// the call the phone dials for an errand before its AI starts: the live
    /// translate sends nothing (409). A call that is not an errand still
    /// goes. On 685a2e2e each errand call answers 200 and its phone number
    /// goes to the summary service.
    #[tokio::test]
    async fn privtr4_p0_1_a_live_errand_call_cancelled_and_deleted_is_not_translated() {
        let saved_lang = crate::locale::active();
        let saved_provider = crate::summary::provider();
        let root = std::env::temp_dir().join(format!("bageo-tr-p01-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let (base_url, seen) = translation_stand_in().await;
        state
            .settings_store
            .apply_patch(&json!({
                "summary_api_base": base_url,
                "summary_model": "stand-in-model",
                "summary_provider": "custom",
            }))
            .unwrap();
        let mut active = crate::locale::active();
        active.notify_lang = crate::locale::Lang::ZhTw;
        crate::locale::set_active(active);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let line = "ご予約のお電話番号は0988-777-666でよろしいですか";
        let post = |id: String, text: &str| {
            client
                .post(format!("{base}/api/call/{id}/live/translate"))
                .header("content-type", "application/json")
                .body(json!({"lines": [{"i": 0, "text": text}]}).to_string())
                .send()
        };
        let mut answers = Vec::new();
        let mut keep = Vec::new();
        for (errand, with_private_phone) in [("ck-p01-phone", true), ("ck-p01-plain", false)] {
            let mut live = state.store.start("pixel-test-p01", "0223456781", 16000, "active").await.unwrap();
            // Its session took the errand's script.
            live.push_event(crate::errands::ERRAND_EVENT);
            let brief = with_private_phone.then(|| crate::errands::universal::UniversalBrief {
                private_refs: vec!["0988-777-666".into()],
                ..Default::default()
            });
            state.errands.insert(crate::errands::Errand {
                id: errand.into(),
                record_id: live.id.clone(),
                number: "0223456781".into(),
                task: "訂位".into(),
                status: crate::errands::ON_CALL.into(),
                attempts: 1,
                brief,
                ..Default::default()
            });
            // The owner cancels it on the call, then deletes it: the call is still on.
            state.errands.testing_finish(errand);
            state.errands.testing_remove(errand);
            let res = post(live.id.clone(), line).await.unwrap();
            answers.push(format!("{errand}={}", res.status().as_u16()));
            keep.push(live);
        }
        // Dialed for an errand, before its session takes the script.
        let serial = format!("pixel-p01-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
        state.control.register_client(serial.clone(), sink).await;
        let placed = crate::appointments::place_errand_call(&state.control, "ck-p01-dial", "+886223456782", &serial, None, false, "S".into()).await;
        let dialed = state.store.start(&serial, "+886223456782", 16000, "active").await.unwrap();
        let res = post(dialed.id.clone(), line).await.unwrap();
        answers.push(format!("ck-p01-dial({placed})={}", res.status().as_u16()));
        let errand_requests = seen.lock().unwrap().len();
        // The control: a call that is not an errand is still translated.
        let plain = state.store.start("pixel-test-p01", "0900000997", 16000, "active").await.unwrap();
        let plain_res = post(plain.id.clone(), "お会計は3500円です").await.unwrap();

        let eff = state.settings_store.snapshot().effective(&state.settings);
        let ctx = crate::appointments::CallbackCtx {
            http: &state.http,
            settings: &eff,
            tasks: state.task_store.as_ref(),
            control: state.control.as_ref(),
            errands: Some(state.errands.as_ref()),
        };
        crate::appointments::end_gated_call(&ctx, "ck-p01-dial").await;
        let bodies = seen.lock().unwrap().clone();
        crate::locale::set_active(saved_lang);
        crate::summary::set_provider(saved_provider);
        let _ = std::fs::remove_dir_all(&root);
        let _keep = (keep, dialed, plain);
        let leaked = bodies.iter().any(|b| b.contains("777-666"));
        eprintln!("PRIVTR4 P0-1 answers={answers:?} errand_requests={errand_requests} leaked_phone={leaked} plain={}", plain_res.status());
        assert!(errand_requests == 0 && !leaked, "answers={answers:?} requests={errand_requests}");
        assert!(answers.iter().all(|a| a.ends_with("=409")), "answers={answers:?}");
        assert_eq!(plain_res.status(), StatusCode::OK);
        assert!(bodies.iter().any(|b| b.contains("3500円")), "a call that is not an errand is translated");
    }

    /// The call's page gets where each line starts in the recording (a line
    /// with no known start is null); a record from before has none, and
    /// translating it later keeps them.
    #[tokio::test]
    async fn the_call_page_gets_where_each_line_starts() {
        let root = std::env::temp_dir().join(format!("bageo-cstart-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let mut c = state.store.start("pixel-test-st", "0900000333", 16000, "active").await.unwrap();
        c.write_uplink(&vec![42u8; 3200]);
        let r = state.store.finalize(c, "ended").await;
        let notes = crate::calls::CallNotes {
            summary: "s".into(),
            dialogue: "對方：مرحباً، من المتصل؟\n接聽：Hello, this is the assistant.\n對方：สวัสดีครับ".into(),
            dialogue_starts_ms: vec![Some(1_200), Some(2_450), None],
            ..Default::default()
        };
        state.store.save_notes(&r.id, &notes).await.unwrap();
        let got: Value = client.get(format!("{base}/api/call/{}", r.id)).send().await.unwrap().json().await.unwrap();
        assert_eq!(got["notes"]["dialogue_starts_ms"], json!([1200, 2450, null]), "{got}");
        state.store.add_late_notes(&r.id, None, vec![Some("你好，請問是誰？".into()), None, None]).await.unwrap();
        assert_eq!(state.store.load_notes(&r.id).await.unwrap().dialogue_starts_ms, notes.dialogue_starts_ms);

        // A record from before: no field on the page, nothing breaks.
        let mut c = state.store.start("pixel-test-st", "0900000334", 16000, "active").await.unwrap();
        c.write_uplink(&vec![42u8; 3200]);
        let old = state.store.finalize(c, "ended").await;
        let old_notes: crate::calls::CallNotes = serde_json::from_str(r#"{"summary":"s","dialogue":"對方：Hi\n接聽：Hello?"}"#).unwrap();
        state.store.save_notes(&old.id, &old_notes).await.unwrap();
        let got: Value = client.get(format!("{base}/api/call/{}", old.id)).send().await.unwrap().json().await.unwrap();
        assert!(got["notes"].get("dialogue_starts_ms").is_none(), "{got}");
        assert_eq!(got["notes"]["dialogue"], json!("對方：Hi\n接聽：Hello?"));
        let _ = std::fs::remove_dir_all(&root);
    }


    #[tokio::test]
    async fn flac_recordings_seek_by_range_and_download_as_wav() {
        let root = std::env::temp_dir().join(format!("bageo-flac-http-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        let mut c = state.store.start("pixel-test-1", "0900000111", 16000, "active").await.unwrap();
        let tone: Vec<u8> = (0..48_000i32).flat_map(|i| (((i * 91) % 4000 - 2000) as i16).to_le_bytes()).collect();
        c.write_uplink(&tone);
        let r = state.store.finalize(c, "ended").await;
        let rel = r.audio_path.clone().unwrap();
        assert!(rel.ends_with(".flac"), "{rel}");
        let file = std::fs::read(state.store.audio_abs(&rel).unwrap()).unwrap();
        let len = file.len();
        let get = |path: &str, range: Option<&str>| {
            let mut req = client.get(format!("{base}/api/audio/{}{path}", r.id));
            if let Some(v) = range {
                req = req.header(header::RANGE, v);
            }
            req.send()
        };
        let head = |resp: &reqwest::Response, h: header::HeaderName| {
            resp.headers().get(h).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string()
        };
        for path in ["", "/listen", "/remote"] {
            let resp = get(path, None).await.unwrap();
            assert_eq!(resp.status().as_u16(), 200, "{path}");
            assert_eq!(head(&resp, header::CONTENT_TYPE), "audio/flac", "{path}");
            assert_eq!(head(&resp, header::ACCEPT_RANGES), "bytes", "{path}");
            assert!(crate::flac::is_flac(&resp.bytes().await.unwrap()), "{path}");
        }
        // Safari's first probe, a seek, the last bytes, past the end.
        let resp = get("/listen", Some("bytes=0-1")).await.unwrap();
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(head(&resp, header::CONTENT_RANGE), format!("bytes 0-1/{len}"));
        assert_eq!(&resp.bytes().await.unwrap()[..], b"fL");
        let (s, e) = (len / 3, len / 2);
        let resp = get("/listen", Some(&format!("bytes={s}-{e}"))).await.unwrap();
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(head(&resp, header::CONTENT_LENGTH), (e - s + 1).to_string());
        assert_eq!(&resp.bytes().await.unwrap()[..], &file[s..=e]);
        let resp = get("/listen", Some("bytes=-10")).await.unwrap();
        assert_eq!(&resp.bytes().await.unwrap()[..], &file[len - 10..]);
        let resp = get("/listen", Some(&format!("bytes={len}-"))).await.unwrap();
        assert_eq!(resp.status().as_u16(), 416);
        // A download is a WAV file with the same samples.
        let resp = get("/listen?download=1", None).await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(head(&resp, header::CONTENT_TYPE), "audio/wav");
        assert_eq!(head(&resp, header::CONTENT_DISPOSITION), format!("attachment; filename=\"call-{}.wav\"", r.id));
        let wav = resp.bytes().await.unwrap();
        let (pcm, sr, ch) = crate::calls::parse_wav_pcm(&wav).unwrap();
        assert_eq!((sr, ch), (16000, 1));
        assert_eq!(pcm, crate::flac::decode(&file).unwrap().0);

        // An older WAV record plays and downloads as before.
        let day = "2026-01-02";
        let dir = state.store.root().join(day);
        std::fs::create_dir_all(&dir).unwrap();
        let caller: Vec<u8> = (0..16_000i32).flat_map(|i| (((i * 13) % 600 - 300) as i16).to_le_bytes()).collect();
        let ai: Vec<u8> = (0..16_000i32).flat_map(|i| (((i * 7) % 9000 - 4500) as i16).to_le_bytes()).collect();
        let old_mix = crate::calls::wav_from_pcm(&caller, 16000, 1);
        std::fs::write(dir.join("old-1.wav"), &old_mix).unwrap();
        std::fs::write(dir.join("old-1_remote.wav"), crate::calls::wav_from_pcm(&caller, 16000, 1)).unwrap();
        std::fs::write(dir.join("old-1_tts.wav"), crate::calls::wav_from_pcm(&ai, 16000, 1)).unwrap();
        let old: crate::calls::CallRecord = serde_json::from_value(json!({
            "id": "old-1", "started_at": "2026-01-02T03:04:05Z", "ended_at": "2026-01-02T03:04:06Z",
            "serial": "pixel-test-1", "caller_id": "0900000999", "duration_ms": 1000, "status": "ended",
            "audio_path": format!("{day}/old-1.wav"), "tts_audio_path": format!("{day}/old-1_tts.wav"),
            "remote_audio_path": format!("{day}/old-1_remote.wav"),
            "uplink_bytes": 32000, "tts_bytes": 32000, "sample_rate": 16000, "events": []
        }))
        .unwrap();
        assert_eq!(state.store.merge_records(vec![old.clone()]).await, 1);
        let old_get = |path: &str| client.get(format!("{base}/api/audio/old-1{path}")).send();
        let resp = old_get("/listen").await.unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        assert_eq!(head(&resp, header::CONTENT_TYPE), "audio/wav");
        assert_eq!(resp.bytes().await.unwrap().to_vec(), state.store.listen_wav(&old).unwrap());
        let resp = client.get(format!("{base}/api/audio/old-1")).header(header::RANGE, "bytes=44-47").send().await.unwrap();
        assert_eq!(resp.status().as_u16(), 206);
        assert_eq!(&resp.bytes().await.unwrap()[..], &old_mix[44..48]);
        let resp = old_get("?download=1").await.unwrap();
        assert_eq!(resp.bytes().await.unwrap().to_vec(), old_mix, "an old WAV downloads as it is");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn delete_single_call_and_clear_finished_calls_preserve_live_and_clean_files() {
        let root = std::env::temp_dir().join(format!("bageo-cdel-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();

        // Finished call #1 with WAV, notes, and a task.
        let mut c1 = state.store.start("pixel-test-1", "0900000111", 16000, "active").await.unwrap();
        c1.write_uplink(&vec![42u8; 3200]);
        let r1 = state.store.finalize(c1, "ended").await;
        state
            .store
            .save_notes(
                &r1.id,
                &crate::calls::CallNotes {
                    summary: "對方：測試".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let t1 = state
            .task_store
            .create(crate::tasks::TaskRecord {
                id: String::new(),
                created_at: String::new(),
                updated_at: String::new(),
                call_id: r1.id.clone(),
                serial: "pixel-test-1".into(),
                caller_id: "0900000111".into(),
                status: crate::tasks::TaskStatus::Pending,
                intent: crate::tasks::TaskIntent::Message,
                summary: "測試待辦".into(),
                transcript: String::new(),
                datetime_hint: None,
                reply_method: crate::tasks::ReplyMethod::None,
                reply_contact: None,
                contact_verified: false,
                voicemail_path: None,
                calendar_event_id: None,
                fulfill_error: None,
                openclaw_ref: None,
                events: Vec::new(),
                appointment: None,
            })
            .await
            .unwrap();

        // Download header check on /api/audio/{id}/listen?download=1.
        let dl_resp = client
            .get(format!("{base}/api/audio/{}/listen?download=1", r1.id))
            .send()
            .await
            .unwrap();
        assert_eq!(dl_resp.status().as_u16(), 200);
        assert_eq!(
            dl_resp.headers().get(header::CONTENT_DISPOSITION).and_then(|v| v.to_str().ok()),
            Some(format!("attachment; filename=\"call-{}.wav\"", r1.id).as_str())
        );

        let wav_abs = state.store.audio_abs(r1.audio_path.as_deref().unwrap()).unwrap();
        assert!(wav_abs.is_file());
        assert!(state.store.load_notes(&r1.id).await.is_some());

        // Delete finished call #1 via DELETE /api/call/{id}.
        let del_resp = client
            .delete(format!("{base}/api/call/{}", r1.id))
            .send()
            .await
            .unwrap();
        assert_eq!(del_resp.status().as_u16(), 200);
        assert!(state.store.get(&r1.id).await.is_none());
        assert!(!wav_abs.exists(), "WAV must be removed from disk");
        assert!(state.store.load_notes(&r1.id).await.is_none(), "notes must be removed");
        assert!(state.task_store.get(&t1.id).await.is_none(), "associated task must be removed");

        // Finished call #2 + live call #3: live call cannot be deleted individually,
        // and POST /api/calls/clear deletes #2 while keeping #3.
        let mut c2 = state.store.start("pixel-test-1", "0900000222", 16000, "active").await.unwrap();
        c2.write_uplink(&vec![11u8; 3200]);
        let r2 = state.store.finalize(c2, "ended").await;
        let live_call = state.store.start("pixel-test-1", "0900000333", 16000, "active").await.unwrap();

        let live_del = client
            .delete(format!("{base}/api/call/{}", live_call.id))
            .send()
            .await
            .unwrap();
        assert_eq!(live_del.status().as_u16(), 409);

        // Missing Content-Type: application/json on POST /api/calls/clear is rejected.
        let no_json = client
            .post(format!("{base}/api/calls/clear"))
            .send()
            .await
            .unwrap();
        assert_eq!(no_json.status().as_u16(), 400);

        let clear_resp = client
            .post(format!("{base}/api/calls/clear"))
            .header(header::CONTENT_TYPE, "application/json")
            .body("{}")
            .send()
            .await
            .unwrap();
        assert_eq!(clear_resp.status().as_u16(), 200);
        let clear_json: Value = clear_resp.json().await.unwrap();
        assert_eq!(clear_json["deleted"], json!(1));
        assert!(state.store.get(&r2.id).await.is_none());
        assert!(state.store.get(&live_call.id).await.is_some(), "live call must remain");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn delete_offline_device_cleans_all_stores_and_keeps_call_history() {
        let root = std::env::temp_dir().join(format!("bageo-ddel-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = quick_state(&root);
        let sims_path = root.join("phone_sims.json");
        let sims = crate::errands::SimBook::open(sims_path.clone());
        state.errands = crate::errands::ErrandStore::open(root.join("errands.json"), sims.clone());

        let serial = "pixel-old-999";
        // Seed all 4 places + a finished call record on that device.
        state.phones.phones().insert(
            serial.to_string(),
            PhoneEntry {
                sink: None,
                hello: parse_phone_hello(&json!({"model": "Pixel Old", "phone_mode": "ai"})),
                last_seen_ms: 12345,
                wifi: false,
                trusted: true,
            },
        );
        crate::notify::remember_device(serial, "Pixel Old");
        state
            .settings_store
            .apply_patch(&json!({"device_labels": {serial: "Old Desk Phone"}}))
            .unwrap();
        sims.note(serial, 1, "tw");
        assert_eq!(sims.of(serial), vec![(1, "tw".to_string())]);

        let c = state.store.start(serial, "0900000444", 16000, "active").await.unwrap();
        let finished = state.store.finalize(c, "ended").await;

        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();

        // While a live call is open on another serial, deleting THAT busy serial is 409.
        let busy_serial = "pixel-busy-888";
        let _live = state.store.start(busy_serial, "0900000555", 16000, "ringing").await.unwrap();
        let busy_resp = client
            .delete(format!("{base}/api/devices/{busy_serial}"))
            .send()
            .await
            .unwrap();
        assert_eq!(busy_resp.status().as_u16(), 409);

        // Deleting the offline device succeeds and cleans all 4 stores while keeping call history.
        let ok_resp = client
            .delete(format!("{base}/api/devices/{serial}"))
            .send()
            .await
            .unwrap();
        assert_eq!(ok_resp.status().as_u16(), 200);
        assert!(state.phones.list_json(&[]).iter().all(|p| p["serial"] != serial));
        assert!(!state.settings_store.snapshot().device_labels.contains_key(serial));
        assert!(crate::notify::known_devices().iter().all(|(id, _)| id != serial));
        assert!(sims.of(serial).is_empty());
        assert!(crate::errands::SimBook::open(sims_path).of(serial).is_empty());
        assert!(state.store.get(&finished.id).await.is_some(), "call history must stay intact");

        // Deleting again returns 404.
        let again = client
            .delete(format!("{base}/api/devices/{serial}"))
            .send()
            .await
            .unwrap();
        assert_eq!(again.status().as_u16(), 404);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn sim_number_entry_survives_hello_and_errand_picks_chosen_sim() {
        let root = std::env::temp_dir().join(format!("bageo-simnum-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut state = quick_state(&root);
        let sims_path = root.join("phone_sims.json");
        let sims = crate::errands::SimBook::open(sims_path.clone());
        state.errands = crate::errands::ErrandStore::open(root.join("errands.json"), sims.clone());

        let serial = "pixel-dual-777";
        sims.note_list(
            serial,
            &json!([
                {"sub_id": 20, "country": "us", "slot": 1, "carrier": "Example US", "number": "+1 202-555-0101"},
                {"sub_id": 21, "country": "tw", "slot": 0, "carrier": "Example TW"}
            ]),
        );

        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();

        // Owner sets the missing TW SIM number via PUT /api/devices/{serial}/sim-number.
        let put_resp = client
            .put(format!("{base}/api/devices/{serial}/sim-number"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(r#"{"sub_id": 21, "number": "0900-123-456"}"#)
            .send()
            .await
            .unwrap();
        assert_eq!(put_resp.status().as_u16(), 200);

        // Phone reconnects with a bare hello (no number on SIM 21): owner's saved number stays!
        sims.note_list(
            serial,
            &json!([
                {"sub_id": 20, "country": "us"},
                {"sub_id": 21, "country": "tw"}
            ]),
        );

        let dev_resp: Value = client
            .get(format!("{base}/api/devices"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let list = dev_resp["sims"][serial].as_array().unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["effective_number"], "+12025550101");
        assert_eq!(list[1]["effective_number"], "0900123456");

        // `pick_phone_sim` honors a specific SIM sub_id (both when two SIMs share a country
        // and when dialing a US local number on the US SIM while home is "tw").
        let phones = vec![crate::errands::PhoneView {
            serial: serial.into(),
            normal: false,
            busy: false,
            sims: vec![(11, "tw".into()), (20, "us".into()), (21, "tw".into())],
        }];
        let pick_tw2 = crate::errands::pick_phone_sim(&phones, "0900888999", serial, Some(21), "tw").unwrap();
        assert_eq!(pick_tw2.sub_id, Some(21));
        let pick_us = crate::errands::pick_phone_sim(&phones, "202-555-0199", serial, Some(20), "tw").unwrap();
        assert_eq!(pick_us.sub_id, Some(20));
        assert_eq!(pick_us.e164, "+12025550199");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn phone_pairing_renew_requires_json_and_rotates_key() {
        let root = std::env::temp_dir().join(format!("bageo-prenew-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();

        // Missing Content-Type: application/json on POST /api/phone-pairing/renew is rejected (CSRF).
        let no_json = client
            .post(format!("{base}/api/phone-pairing/renew"))
            .send()
            .await
            .unwrap();
        assert_eq!(no_json.status().as_u16(), 400);

        let pairing = crate::phone_wifi::Pairing::open(&root);
        let before = pairing.key();
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/json"));
        let res = phone_pairing_renew_with(&state.settings, &headers, &TokenQuery { token: None }, &pairing);
        assert_eq!(res.status().as_u16(), 200);
        let after = pairing.key();
        assert_ne!(after, before);
        assert!(!pairing.accepts(Some(&before)));
        assert!(pairing.accepts(Some(&after)));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_pairing_code_needs_the_password_and_json() {
        let root = std::env::temp_dir().join(format!("bageo-pcode-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let state = quick_state(&root);
        let base = spawn_router(state.clone()).await;
        let client = reqwest::Client::new();
        // Through the route: no Content-Type: application/json is refused (CSRF).
        let no_json = client.post(format!("{base}/api/phone-pairing/code")).send().await.unwrap();
        assert_eq!(no_json.status().as_u16(), 400);

        let codes = crate::phone_wifi::PairCodes::new();
        let mut json_headers = HeaderMap::new();
        json_headers.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("application/json"));
        let mut locked = state.settings.clone();
        locked.calls_ui_token = "pair-code-pw".into();
        let none = TokenQuery { token: None };
        let res = phone_pairing_code_with(&locked, &json_headers, &none, true, false, &codes, true);
        assert_eq!(res.status().as_u16(), 401, "not signed in");
        let wrong = TokenQuery { token: Some("nope".into()) };
        assert_eq!(phone_pairing_code_with(&locked, &json_headers, &wrong, true, false, &codes, true).status().as_u16(), 401);
        let right = TokenQuery { token: Some("pair-code-pw".into()) };
        assert_eq!(phone_pairing_code_with(&locked, &HeaderMap::new(), &right, true, false, &codes, true).status().as_u16(), 400, "no JSON header");
        let off = phone_pairing_code_with(&locked, &json_headers, &right, false, false, &codes, true);
        assert_eq!(off.status().as_u16(), 409, "phones over Wi-Fi turned off");
        // No certificate for the encrypted phone connection: no code, and the console says why.
        let no_tls = phone_pairing_code_with(&locked, &json_headers, &right, true, false, &codes, false);
        assert_eq!(no_tls.status().as_u16(), 503);
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(no_tls.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["code"], "tls_unavailable");
        assert_eq!(codes.claim("000000", std::time::Instant::now()), Err(crate::phone_wifi::ClaimError::NoCode), "no code was made");

        // No console password: only the computer Bageo runs on gets a code.
        let mut open = state.settings.clone();
        open.calls_ui_token = String::new();
        let other = phone_pairing_code_with(&open, &json_headers, &none, true, false, &codes, true);
        assert_eq!(other.status().as_u16(), 403, "another device, no password");
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(other.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["code"], "need_password");
        assert_eq!(phone_pairing_code_with(&open, &json_headers, &none, true, true, &codes, true).status().as_u16(), 200, "this computer, no password");

        // With a password, another device that signed in gets one.
        let res = phone_pairing_code_with(&locked, &json_headers, &right, true, false, &codes, true);
        assert_eq!(res.status().as_u16(), 200);
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(res.into_body(), 4096).await.unwrap()).unwrap();
        let code = body["code"].as_str().unwrap().to_string();
        assert_eq!(code.len(), 6);
        assert_eq!(body["expires_in"], 600);
        assert!(body["lan_ips"].is_array());
        let status = |query: &TokenQuery| phone_pairing_status_with(&locked, &HeaderMap::new(), query, &codes);
        assert_eq!(status(&none).status().as_u16(), 401, "the code's state needs the password too");
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(status(&right).into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!((body["active"].as_bool(), body["old_app"].as_bool()), (Some(true), Some(false)));
        assert!(body.get("code").is_none(), "the code is not given again");
        let wrong = if code == "000000" { "000001" } else { "000000" };
        assert!(!codes.note_old_app(&crate::phone_wifi::OldTry::Code(wrong), std::time::Instant::now()));
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(status(&right).into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!((body["active"].as_bool(), body["old_app"].as_bool()), (Some(true), Some(false)), "another code: nothing changes");
        assert!(codes.note_old_app(&crate::phone_wifi::OldTry::Code(&code), std::time::Instant::now()));
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(status(&right).into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["old_app"], true, "an old app sent the code: the console says to update it");
        assert_eq!(body["active"], false, "and the code it showed stops working");
        assert!(codes.claim(&code, std::time::Instant::now()).is_err(), "voided");
        let body: Value = serde_json::from_slice(&axum::body::to_bytes(status(&right).into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!((body["active"].as_bool(), body["old_app"].as_bool()), (Some(false), Some(true)), "until a new code is made");

        let _ = std::fs::remove_dir_all(&root);
    }
}

/// The SMS page's routes; none in the phone app (`texts` false), where the
/// phone's own messages app keeps the texts.
fn sms_router(texts: bool) -> Router<CallsState> {
    if !texts {
        // The phone app keeps no texts: it only hands over one to forward.
        return Router::new().route("/api/sms/forward", post(sms_forward));
    }
    Router::new()
        .route("/api/sms", get(sms_list))
        .route("/api/sms/clear", post(sms_clear))
        .route("/api/sms/hook-status", post(sms_hook_status))
        .route("/api/sms/threads", get(sms_threads))
        .route("/api/sms/thread", get(sms_thread).delete(sms_thread_delete))
        .route("/api/sms/thread/read", post(sms_thread_read))
        .route("/api/sms/send", post(sms_send))
        .route("/api/sms/{id}/retry", post(sms_retry))
        .route("/api/sms/{id}", axum::routing::delete(sms_delete))
}

async fn sms_forward(
    State(state): State<CallsState>,
    headers: HeaderMap,
    Query(query): Query<TokenQuery>,
    Json(msg): Json<Value>,
) -> Response {
    if !token_ok(&state.settings, &headers, &query) {
        return unauthorized();
    }
    Json(crate::sms_relay::forward(&state.settings_store, &state.settings, &state.http, &msg).await).into_response()
}

pub fn router(state: CallsState) -> Router {
    Router::new()
        .route("/", get(ui))
        .route("/mobile", get(mobile_ui))
        .route("/mobile/", get(mobile_ui))
        .route("/i18n/{file}", get(i18n_file))
        .route("/vendor/beercss/{file}", get(beercss_file))
        .route("/vendor/eventcalendar/{file}", get(eventcalendar_file))
        .route("/beer-ui.css", get(beer_ui_css))
        .route("/manifest.webmanifest", get(|| async { static_file(MANIFEST, "application/manifest+json") }))
        .route("/icon-192.png", get(|| async { static_file(ICON_192, "image/png") }))
        .route("/icon-512.png", get(|| async { static_file(ICON_512, "image/png") }))
        .route("/apple-touch-icon.png", get(|| async { static_file(APPLE_TOUCH_ICON, "image/png") }))
        .route("/favicon.ico", get(favicon))
        .route("/api/list", get(list))
        .route("/api/auth-status", get(auth_status))
        .route("/api/initial-password", post(initial_password))
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .route("/api/logout-all", post(logout_all))
        .route("/api/quick-action", get(quick_action).post(quick_action))
        .route("/api/stats", get(stats))
        .route("/api/live", get(live))
        .route("/api/call/{id}", get(call_get).delete(call_delete))
        .route("/api/calls/clear", post(calls_clear))
        .route("/api/call/{id}/event.ics", get(call_event_ics))
        .route("/api/call/{id}/scam-feedback", post(call_scam_feedback))
        .route("/api/call/{id}/label-dismiss", post(call_label_dismiss))
        .route("/api/call/{id}/translate", get(call_translate_get).post(call_translate))
        .route("/api/call/{id}/live", get(call_live))
        .route("/api/call/{id}/live/translate", post(call_live_translate))
        .route("/api/export.csv", get(export_csv))
        .route("/api/audio/{id}", get(audio))
        .route("/api/audio/{id}/listen", get(audio_listen))
        .route("/api/audio/{id}/tts", get(audio_tts))
        .route("/api/audio/{id}/vm", get(audio_vm))
        .route("/api/audio/{id}/remote", get(audio_remote))
        .route("/api/settings", get(settings_get).put(settings_put))
        .route("/api/reject-words", get(reject_words_status).post(reject_words_status))
        .route("/api/packs/regions", get(packs_regions))
        .route("/api/preview", get(preview))
        .route("/api/notify/test", post(notify_test))
        .route("/api/notify/send", post(notify_send))
        .route("/api/notify/recent", get(notify_recent))
        .merge(sms_router(!state.sms.is_off()))
        .route("/api/devices", get(devices))
        .route("/api/devices/{serial}", axum::routing::delete(device_delete))
        .route("/api/devices/{serial}/mode", post(device_mode))
        .route("/api/devices/{serial}/audio-problem", post(device_audio_problem))
        .route("/api/devices/{serial}/audio-heard", post(device_audio_heard))
        .route("/api/devices/{serial}/sim-number", axum::routing::put(device_sim_number))
        .route("/api/phone-pairing/renew", post(phone_pairing_renew))
        .route("/api/phone-pairing/code", post(phone_pairing_code).get(phone_pairing_status))
        .route("/api/tasks", get(tasks_list))
        .route("/api/tasks/{id}/confirm", post(tasks_confirm))
        .route("/api/tasks/{id}/ignore", post(tasks_ignore))
        .route("/api/tasks/{id}/event.ics", get(task_event_ics))
        .route("/api/appointments/{id}/retry-sms", post(appointment_retry_sms))
        .route("/api/appointments/{id}/{action}", post(appointment_change))
        .route("/api/bookings", get(bookings_list))
        .route("/api/booking/closures", get(closures_list).post(closures_add).put(closures_reason).delete(closures_end))
        .route("/api/booking/own", get(own_events_list).post(own_events_put).delete(own_events_remove))
        .route("/api/booking/own/seen", post(own_events_seen))
        .merge(crate::book_http::router())
        .merge(crate::contacts::router())
        .merge(crate::errands::router())
        .merge(crate::backup::router())
        .merge(crate::pack_update::router())
        .merge(crate::ambience_user::router())
        .merge(crate::extras::router())
        .merge(crate::updates::router())
        .with_state(state)
}
