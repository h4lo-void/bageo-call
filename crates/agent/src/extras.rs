// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! On-demand extra language packs (`lang-<code>.json.gz`, carrying
//! notification, console and desktop widget text outside the 9 built-in core
//! languages, plus the mascot drawings of the regions whose main language it
//! is) and the region drawings the console shows.
//!
//! Listed in `bageo-extras-index.json` inside the public `bageo-packs`
//! releases on GitHub, downloaded through [crate::pack_update] with the same
//! fixed host allowlist, redirect checks, SHA-256 verification and size caps:
//! - Index: at most [MAX_INDEX_BYTES] (256 KiB), format <= [EXTRAS_FORMAT],
//!   used only with its signature ([crate::pack_update::fetch_index]).
//! - Language pack: at most [MAX_EXTRA_LANG_BYTES] (600 KiB) both compressed
//!   and unpacked ([crate::locales_store::install_extra_lang]); an install or
//!   a deletion publishes the translations with it for the next call, and
//!   the table it replaces is freed once no call holds it.
//! - Region drawings: each at most 64 KiB, 800 SVG nodes, depth 6
//!   ([bageo_packs::extras::check_art]), checked one by one when a pack is
//!   read; a bad one is left out and the language still installs. The
//!   drawings of every region in bageo-packs `art/` are built in
//!   ([bageo_packs::extras::ART_BUNDLE_FILE]; tw is also drawn into the page,
//!   which uses that drawing only while the built-in file has no tw), so
//!   no region needs a pack to show its drawing. A country may have its own
//!   built-in drawing too; the page asks for the country's first and falls
//!   back to its region's. A language pack still
//!   carries its own regions' drawings, for older Bageo versions and for
//!   regions added later that are not built in yet. Deleting a language
//!   takes its pack's drawings with it and leaves the built-in ones. Both are served public at
//!   `/calls/extras/art/` with `X-Content-Type-Options: nosniff`; serving
//!   never triggers a download. Bageo no longer downloads drawings one by one.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bageo_packs::extras::{parse_art_bundle, parse_extras_index, ExtrasIndex, EXTRAS_INDEX_FILE, MAX_INDEX_BYTES};
use bageo_packs::Issue;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::calls_http::{api_error, asset_response, token_ok_parts, unauthorized, CallsState, TokenQuery};
use crate::console_i18n;
use crate::locale::Ext;
use crate::locales_store::{self, LocaleTable};
use crate::pack_update::{self, Fail, Source, Staged};
use crate::settings_store::RuntimeSettings;

pub(crate) const INDEX_NAME: &str = EXTRAS_INDEX_FILE;
const TOTAL_TIMEOUT: Duration = Duration::from_secs(60);
const INCOMING_PREFIX: &str = ".incoming-";
const GONE_PREFIX: &str = ".gone-";
const ART_FILE_PREFIX: &str = "art-";
const ART_FILE_SUFFIX: &str = ".json";
const BAD_REQUEST: &str = "expected {\"lang\": \"<code>\"}";

fn valid_code(s: &str) -> bool {
    !s.is_empty() && s.len() <= 24 && s.split('-').all(|p| p.len() >= 2 && p.bytes().all(|b| b.is_ascii_lowercase()))
}

/// Regions whose mascot art is drawn into `calls.html` itself: the page shows
/// it only when the built-in drawings have none for the region, and a
/// language pack never brings one.
pub(crate) const PAGE_ART_REGIONS: [&str; 1] = ["tw"];

/// The drawings of the regions and of the countries that have one of their
/// own, so no region needs a language pack to show its mascot; built by
/// `packs build-art` from bageo-packs.
const BUILTIN_ART: &[u8] = include_bytes!("../data/packs/bageo-art.json.gz");

type ArtTexts = std::collections::BTreeMap<String, String>;

/// The drawings of a built-in bundle that passed, as JSON text by region or country.
fn art_texts_of(gz: &[u8]) -> ArtTexts {
    match parse_art_bundle(gz) {
        Ok((bundle, issues)) => {
            if let Some(first) = issues.first() {
                tracing::warn!("built-in drawings: {} left out (first: {first})", issues.len());
            }
            bundle.art.into_iter().map(|(key, v)| (key, v.to_string())).collect()
        }
        Err(issues) => {
            tracing::warn!("built-in drawings refused ({})", issues.first().map(|i| i.to_string()).unwrap_or_default());
            ArtTexts::new()
        }
    }
}

/// The built-in drawings that passed; read once.
fn builtin_art() -> &'static ArtTexts {
    static ART: OnceLock<ArtTexts> = OnceLock::new();
    ART.get_or_init(|| art_texts_of(BUILTIN_ART))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Installed,
    Removed,
    UpToDate,
    InUse,
    NotListed,
    Offline,
    BadPack,
    UpdateBageo,
    /// The extras index is past its expiry.
    Stale,
    Io,
    Busy,
}

impl Outcome {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Outcome::Installed => "installed",
            Outcome::Removed => "removed",
            Outcome::UpToDate => "up_to_date",
            Outcome::InUse => "in_use",
            Outcome::NotListed => "not_listed",
            Outcome::Offline => "offline",
            Outcome::BadPack => "bad_pack",
            Outcome::UpdateBageo => "update_bageo",
            Outcome::Stale => "stale",
            Outcome::Io => "io",
            Outcome::Busy => "busy",
        }
    }
}

enum Stop {
    Fail(Fail),
    NotListed,
}

impl From<Fail> for Stop {
    fn from(f: Fail) -> Self {
        Stop::Fail(f)
    }
}

fn outcome_of(r: &Result<u64, Stop>) -> Outcome {
    match r {
        Ok(_) => Outcome::Installed,
        Err(Stop::NotListed) => Outcome::NotListed,
        Err(Stop::Fail(Fail::UpToDate)) => Outcome::UpToDate,
        Err(Stop::Fail(Fail::Offline(_))) => Outcome::Offline,
        Err(Stop::Fail(Fail::UpdateBageo(_))) => Outcome::UpdateBageo,
        Err(Stop::Fail(Fail::Stale(_))) => Outcome::Stale,
        Err(Stop::Fail(Fail::Io(_))) => Outcome::Io,
        Err(Stop::Fail(Fail::Bad(_))) => Outcome::BadPack,
    }
}

fn io_fail(msg: &str, e: std::io::Error) -> Fail {
    Fail::Io(format!("{msg}: {e}"))
}

fn temp_name(prefix: &str, suffix: &str) -> String {
    format!("{prefix}{}-{}{suffix}", std::process::id(), uuid::Uuid::new_v4().simple())
}

/// Where downloaded extra language packs and the index live (`<data>/packs/extras`).
pub(crate) fn extras_root() -> PathBuf {
    locales_store::extras_root()
}

/// Removes unfinished downloads or pending deletions in `root` left by an
/// earlier crash, and the `art-<region>.json` files earlier versions
/// downloaded one by one (drawings now come with the language packs).
pub(crate) fn clear_unfinished(root: &Path) {
    locales_store::clear_unfinished_extras(root);
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let s = name.to_string_lossy();
        if s.starts_with(INCOMING_PREFIX) || (s.starts_with(ART_FILE_PREFIX) && s.ends_with(ART_FILE_SUFFIX)) {
            let _ = std::fs::remove_file(e.path());
        } else if s.starts_with(GONE_PREFIX) {
            let p = e.path();
            let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        }
    }
}

pub(crate) fn kept_index(root: &Path) -> bool {
    root.join(INDEX_NAME).is_file()
}

pub(crate) fn restore_builtin_index(root: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(root.join(INDEX_NAME)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

pub(crate) fn known_index(root: &Path) -> Option<ExtrasIndex> {
    let bytes = std::fs::read(root.join(INDEX_NAME)).ok()?;
    if bytes.len() > MAX_INDEX_BYTES {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    parse_extras_index(&text).ok().map(|(ix, _)| ix)
}

fn save_index(root: &Path, text: &str, ix: &ExtrasIndex) {
    if known_index(root).is_some_and(|cur| ix.version < cur.version) {
        return;
    }
    let _ = std::fs::create_dir_all(root);
    let tmp = root.join(temp_name(INCOMING_PREFIX, ".json"));
    let done = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, root.join(INDEX_NAME)));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        tracing::warn!("extras index not kept: {e}");
    }
}

/// Canonical extra languages referenced anywhere in settings (`language`, `notify_language`, `sim_languages`).
pub(crate) fn in_use_langs(rt: &RuntimeSettings) -> BTreeSet<Ext> {
    let mut set = BTreeSet::new();
    for code in std::iter::once(rt.language.as_str())
        .chain(std::iter::once(rt.notify_language.as_str()))
        .chain(rt.sim_languages.values().flat_map(crate::settings_store::SimLang::codes))
    {
        if let Some(ext) = Ext::from_code(&code.trim().to_ascii_lowercase()) {
            set.insert(ext);
        }
    }
    set
}

/// The extra language a request names; None for a core or unknown code.
fn lang_from_req(lang: Option<&str>) -> Result<Option<Ext>, &'static str> {
    match lang.map(str::trim).filter(|s| !s.is_empty()) {
        Some(code) => Ok(Ext::from_code(&code.to_ascii_lowercase())),
        None => Err(BAD_REQUEST),
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

struct Running;

impl Running {
    fn take() -> Option<Self> {
        (!RUNNING.swap(true, Ordering::SeqCst)).then_some(Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.store(false, Ordering::SeqCst);
    }
}

fn parse_index_for_download(text: &str) -> Result<ExtrasIndex, Stop> {
    match parse_extras_index(text) {
        Ok((ix, _)) => Ok(ix),
        Err(issues) => {
            if issues.iter().any(|i| i.field == "format" && i.detail.contains("newer")) {
                let msg = issues.first().map(|i| i.detail.clone()).unwrap_or_else(|| "update Bageo first".into());
                Err(Fail::UpdateBageo(msg).into())
            } else {
                let msg = issues.first().map(|i| i.to_string()).unwrap_or_else(|| "bad extras index".into());
                Err(pack_update::bad(msg).into())
            }
        }
    }
}

fn map_lang_issues(issues: &[Issue]) -> Fail {
    if issues.iter().any(|i| i.field == "format" && i.detail.contains("newer")) {
        return Fail::UpdateBageo(issues.first().map(|i| i.detail.clone()).unwrap_or_default());
    }
    Fail::Bad(issues.first().map(|i| i.to_string()).unwrap_or_else(|| "bad language pack".into()))
}

/// The signed index, refused when it is older than the one kept in root (an
/// old release played back), before any language pack is downloaded.
async fn fetch_index_step(client: &reqwest::Client, src: &Source, root: &Path) -> Result<(String, ExtrasIndex, Vec<url::Url>), Stop> {
    let (text, hops) = pack_update::fetch_index(client, src, INDEX_NAME, MAX_INDEX_BYTES as u64).await?;
    let ix = parse_index_for_download(&text)?;
    if let Some(kept) = known_index(root).filter(|kept| ix.version < kept.version) {
        return Err(pack_update::bad(format!("extras index {} is older than the one kept ({})", ix.version, kept.version)).into());
    }
    Ok((text, ix, hops))
}

/// The latest release's extras index, read only: signed and refused just as
/// for a download ([fetch_index_step]), but neither kept in `root` nor
/// followed by any language pack. Only a download keeps an index.
pub(crate) async fn check_index(client: &reqwest::Client, src: &Source, root: &Path) -> Result<ExtrasIndex, Fail> {
    match fetch_index_step(client, src, root).await {
        Ok((_, ix, _)) => Ok(ix),
        Err(Stop::Fail(f)) => Err(f),
        Err(Stop::NotListed) => Err(Fail::UpToDate),
    }
}

/// Downloads one language pack the index lists into a staged file: (file, version, bytes).
async fn download_entry(
    client: &reqwest::Client,
    src: &Source,
    hops: &[url::Url],
    ix: &ExtrasIndex,
    root: &Path,
    ext: Ext,
) -> Result<(Staged, u64, u64), Stop> {
    let entry = ix.langs.iter().find(|r| r.code == ext.code()).ok_or(Stop::NotListed)?;
    if !pack_update::bageo_at_least(&entry.min_bageo) {
        return Err(Fail::UpdateBageo(format!("needs Bageo {} or newer", entry.min_bageo)).into());
    }
    let cur = locales_store::single_extra_version(root, ext);
    if cur >= entry.version {
        return Err(Fail::UpToDate.into());
    }
    let url = src
        .release_file_url(hops, INDEX_NAME, &entry.file)
        .ok_or_else(|| pack_update::bad("the index names a path, not a file"))?;
    std::fs::create_dir_all(root).map_err(|e| io_fail("cannot make extras folder", e))?;
    let mut staged = Staged::create(locales_store::extra_incoming_path(root))?;
    pack_update::download_checked(client, src, url, entry.bytes, &entry.sha256, &mut staged).await?;
    Ok((staged, entry.version, entry.bytes))
}

async fn download_with<H, F>(
    client: &reqwest::Client,
    src: &Source,
    root: &Path,
    ext: Ext,
    limit: Duration,
    hold: H,
    apply_lang: F,
) -> Outcome
where
    H: Send + 'static,
    F: FnOnce(&Path, Ext, u64) -> Result<(), Vec<Issue>> + Send + 'static,
{
    let res = match tokio::time::timeout(limit, async {
        let (text, ix, hops) = fetch_index_step(client, src, root).await?;
        let (staged, version, bytes) = download_entry(client, src, &hops, &ix, root, ext).await?;
        Ok::<_, Stop>((staged, version, bytes, text, ix))
    })
    .await
    {
        Err(_) => Err(Fail::Offline(format!("no answer within {} ms", limit.as_millis())).into()),
        Ok(Err(stop)) => Err(stop),
        Ok(Ok((staged, version, bytes, text, ix))) => {
            let dir = root.to_path_buf();
            let done = tokio::task::spawn_blocking(move || {
                let _hold = hold;
                let r = apply_lang(staged.path(), ext, version).map(|_| bytes).map_err(|i| map_lang_issues(&i));
                drop(staged);
                if r.is_ok() {
                    save_index(&dir, &text, &ix);
                }
                r
            })
            .await;
            match done {
                Ok(Ok(n)) => Ok(n),
                Ok(Err(f)) => Err(f.into()),
                Err(_) => Err(Fail::Io("the install stopped".into()).into()),
            }
        }
    };
    let out = outcome_of(&res);
    let label = ext.code();
    match res {
        Ok(n) => tracing::info!("extra pack lang:{label} installed ({n} bytes)"),
        Err(Stop::Fail(Fail::UpToDate)) => tracing::info!("extra pack lang:{label}: already up to date"),
        Err(Stop::Fail(f)) => tracing::warn!("extra pack lang:{label}: {} ({})", out.code(), f.detail()),
        Err(Stop::NotListed) => tracing::warn!("extra pack lang:{label}: not listed in extras index"),
    }
    out
}

fn remove_lang_with<F>(remove_fn: F) -> Outcome
where
    F: FnOnce() -> Result<bool, std::io::Error>,
{
    match remove_fn() {
        Ok(true) => Outcome::Removed,
        Ok(false) => Outcome::NotListed,
        Err(e) => {
            tracing::warn!("extra language pack: cannot delete ({e})");
            Outcome::Io
        }
    }
}

pub(crate) fn list_json_with(root: &Path, rt: &RuntimeSettings, out: Option<Outcome>) -> Value {
    let ix = known_index(root);
    let table = locales_store::current();
    let active = in_use_langs(rt);

    let langs: Vec<Value> = table
        .langs()
        .map(|(ext, loc)| {
            let entry = ix.as_ref().and_then(|x| x.langs.iter().find(|r| r.code == ext.code()));
            json!({
                "code": ext.code(),
                "native": loc.names.native,
                "en": loc.names.en,
                "zh": loc.names.zh,
                "dir": if locales_store::writing_rtl(ext.code()) { "rtl" } else { "ltr" },
                "stage": loc.stage.code(),
                "reviewed": loc.reviewed(),
                "downloaded": loc.downloaded,
                "extra_version": loc.extra_version,
                "in_use": active.contains(&ext),
                "bytes": entry.map_or(0, |r| r.bytes),
                "version": entry.map_or(0, |r| r.version),
                "level": entry.map_or_else(|| loc.stage.code().to_string(), |r| r.level.clone()),
                "help": locales_store::help_url(ext.code()),
            })
        })
        .collect();

    let mut body = json!({
        "ok": true,
        "version": ix.as_ref().map_or(0, |x| x.version),
        "running": RUNNING.load(Ordering::SeqCst),
        "langs": langs,
    });
    if let Some(o) = out {
        body["result"] = json!(o.code());
    }
    body
}

fn with_result(state: &CallsState, out: Outcome) -> Response {
    let rt = state.settings_store.snapshot();
    Json(list_json_with(&extras_root(), &rt, Some(out))).into_response()
}

#[derive(Deserialize)]
struct LangRequest {
    #[serde(default)]
    lang: Option<String>,
}

/// `GET /api/extras`: all 63 extra languages and their install status.
async fn list(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    let rt = state.settings_store.snapshot();
    Json(list_json_with(&extras_root(), &rt, None)).into_response()
}

/// `POST /api/extras/download {"lang": "..."}`: the language pack, with the drawings of its regions.
async fn download(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>, body: Bytes) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !pack_update::json_request(&headers) {
        return pack_update::json_required();
    }
    let Ok(req) = serde_json::from_slice::<LangRequest>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", BAD_REQUEST);
    };
    let ext = match lang_from_req(req.lang.as_deref()) {
        Ok(Some(e)) => e,
        Ok(None) => return with_result(&state, Outcome::NotListed),
        Err(msg) => return api_error(StatusCode::BAD_REQUEST, "bad_request", msg),
    };
    let out = download_now(ext).await;
    if out == Outcome::Installed {
        state.settings_store.snapshot().apply_globals();
    }
    with_result(&state, out)
}

/// Downloads and installs the language pack of `ext` from the latest release
/// now, in a task of its own (it finishes when the console stops waiting);
/// [Outcome::Busy] while another download or a deletion runs. The caller
/// hands the settings to the call helpers again when it is installed.
pub(crate) async fn download_now(ext: Ext) -> Outcome {
    let Some(running) = Running::take() else {
        return Outcome::Busy;
    };
    let root = extras_root();
    let task = tokio::spawn(async move {
        let client = match pack_update::client_with(TOTAL_TIMEOUT) {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!("extra pack download: no HTTP client ({e})");
                return Outcome::Offline;
            }
        };
        download_with(&client, &Source::official(), &root, ext, TOTAL_TIMEOUT, running, |staged, ext, ver| {
            locales_store::install_extra_lang(staged, ext, Some(ver)).map(|_| ())
        })
        .await
    });
    task.await.unwrap_or(Outcome::Offline)
}

/// `POST /api/extras/delete {"lang": "..."}`: the language pack and the drawings it brought.
async fn delete(State(state): State<CallsState>, headers: HeaderMap, Query(q): Query<TokenQuery>, body: Bytes) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !pack_update::json_request(&headers) {
        return pack_update::json_required();
    }
    let Ok(req) = serde_json::from_slice::<LangRequest>(&body) else {
        return api_error(StatusCode::BAD_REQUEST, "bad_request", BAD_REQUEST);
    };
    let ext = match lang_from_req(req.lang.as_deref()) {
        Ok(Some(e)) => e,
        Ok(None) => return with_result(&state, Outcome::NotListed),
        Err(msg) => return api_error(StatusCode::BAD_REQUEST, "bad_request", msg),
    };
    let rt = state.settings_store.snapshot();
    if in_use_langs(&rt).contains(&ext) {
        return with_result(&state, Outcome::InUse);
    }
    let Some(_running) = Running::take() else {
        return with_result(&state, Outcome::Busy);
    };
    let out = remove_lang_with(|| locales_store::remove_extra_lang(ext));
    if out == Outcome::Removed {
        state.settings_store.snapshot().apply_globals();
    }
    with_result(&state, out)
}

// ---- public read-only static endpoints --------------------------------------------------------

/// A region's or a country's drawing (key): from builtin, else a region's
/// from a downloaded language pack of table (packs carry no country
/// drawings). `default` has none here, and a region drawn into the page has
/// only a built-in one (the page uses its own when this says not found). A
/// country without a drawing of its own has none either: the page then asks
/// for its region's.
fn art_text_from(builtin: &ArtTexts, table: &LocaleTable, key: &str) -> Option<String> {
    if !valid_code(key) || key == "default" {
        return None;
    }
    builtin.get(key).cloned().or_else(|| if PAGE_ART_REGIONS.contains(&key) { None } else { locales_store::region_art_in(table, key) })
}

fn art_text_in(table: &LocaleTable, key: &str) -> Option<String> {
    art_text_from(builtin_art(), table, key)
}

fn serve_art_from(builtin: &ArtTexts, table: &LocaleTable, file: &str, headers: &HeaderMap) -> Response {
    let Some(key) = file.strip_prefix(ART_FILE_PREFIX).and_then(|s| s.strip_suffix(ART_FILE_SUFFIX)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(text) = art_text_from(builtin, table, key) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let asset = console_i18n::asset_of(text);
    asset_response(headers, &asset, "application/json; charset=utf-8", "Accept-Encoding")
}

fn serve_art_in(table: &LocaleTable, file: &str, headers: &HeaderMap) -> Response {
    serve_art_from(builtin_art(), table, file, headers)
}

/// `GET /calls/extras/art/<art-<region or country>.json>`: a built-in
/// drawing or one a downloaded language pack brought (public like
/// `/calls/i18n/`, never triggers a download).
async fn serve_art(UrlPath(file): UrlPath<String>, headers: HeaderMap) -> Response {
    serve_art_in(&locales_store::current(), &file, &headers)
}

/// `GET /calls/i18n/desktop/<code>.json`: one extra language's desktop strings
/// (from its installed `lang-<code>.json.gz`), falling back per key to English.
async fn i18n_desktop_file(UrlPath(file): UrlPath<String>, headers: HeaderMap) -> Response {
    let Some(code) = file.strip_suffix(".json") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(body) = locales_store::desktop_file(code) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let asset = console_i18n::asset_of(body);
    asset_response(&headers, &asset, "application/json; charset=utf-8", "Accept-Encoding")
}

pub fn router() -> Router<CallsState> {
    Router::new()
        .route("/api/extras", get(list))
        .route("/api/extras/download", post(download))
        .route("/api/extras/delete", post(delete))
        .route("/extras/art/{file}", get(serve_art))
        .route("/i18n/desktop/{file}", get(i18n_desktop_file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bageo_packs::extras::{check_art, lang_file_name, BUILTIN_ART_REGIONS};
    use crate::pack_update::tests::{test_key, tmp, Reply, Server, TestKey};
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use sha2::{Digest, Sha256};
    use std::io::Write as _;
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Arc, Mutex};

    const LATEST: &str = "/h4lo-void/bageo-packs/releases/latest/download/bageo-extras-index.json";
    const TAGGED: &str = "/h4lo-void/bageo-packs/releases/download/v9/";

    /// Every drawing in bageo-packs `art/` (commit 099c4a7); `tw` has none, the page draws it.
    const BAGEO_PACKS_ART_REGIONS: [&str; 90] = [
        "af", "al-xk", "am", "ao-mz-gw-cv-st", "ar-uy", "at", "au-nz", "aw-cw-bq", "az", "bd", "be", "bg", "bn", "br", "bt", "by", "ca",
        "cd-cg-cm-ga-cf-td-bi", "ch", "cn", "cz", "de", "dk", "ee", "eg", "es", "fi", "fr", "gb-ie", "ge", "gq", "gr-cy", "gulf", "hk-mo",
        "hr", "hu", "id", "il", "in", "ir", "is", "it", "jp", "ke-tz-et-mg-ht", "kh", "kr", "la", "latam", "levant", "lk", "lt", "lu", "lv",
        "maghreb", "mk", "mm", "mn", "mt", "mu-sc-km", "mv", "mx", "my", "ng-gh-sl-lr-gm", "nl", "no", "np", "pg-fj-sb-vu", "ph", "pk",
        "pl", "pt", "ro-md", "rs", "ru", "se", "sg", "si", "sk", "sn-ci-bf-ml-ne-tg-bj-gn", "so-er-dj", "th", "tl", "tr", "ua", "us",
        "uz-tj-tm", "vn", "ws-to-ki-fm-mh-pw-nr-tv", "za", "zm-zw-mw",
    ];

    fn sha256(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn gz(val: &Value) -> Vec<u8> {
        let mut enc = GzEncoder::new(Vec::new(), Compression::best());
        enc.write_all(&serde_json::to_vec(val).unwrap()).unwrap();
        enc.finish().unwrap()
    }

    fn sample_lang(code: &str, version: u64, with_console: bool, with_desktop: bool) -> Value {
        let info = Ext::from_code(code).unwrap();
        let (native, en_name, zh_name, sample) = match code {
            "th" => ("ไทย", "Thai", "泰文", "ข้อความ"),
            "it" => ("Italiano", "Italian", "義大利文", "Prova"),
            _ => ("Tiếng Việt", "Vietnamese", "越南文", "Thử nghiệm"),
        };
        let mut root = json!({
            "format": 1,
            "code": code,
            "version": version,
            "built_at": "2026-11-21T08:00:00Z",
            "source_commit": "abc123",
            "names": {
                "code": code,
                "official": info.official(),
                "native": native,
                "en": en_name,
                "zh": zh_name,
            },
            "status": if with_console { "local_reviewed" } else { "ai_checked" },
            "notify": crate::locales_store::testing::notify(sample, &[]),
        });
        if with_console {
            root["console"] = crate::locales_store::testing::console(sample);
        }
        if with_desktop {
            let en: Value = serde_json::from_str(include_str!("../../../desktop/ui/i18n.json")).unwrap();
            let mut strings = serde_json::Map::new();
            for (k, v) in en["en"].as_object().unwrap() {
                strings.insert(k.clone(), json!(format!("{sample} {}", v.as_str().unwrap())));
            }
            root["desktop"] = json!({ "strings": strings });
        }
        root
    }

    fn sample_lang_gz(code: &str, version: u64, with_console: bool, with_desktop: bool) -> Vec<u8> {
        gz(&sample_lang(code, version, with_console, with_desktop))
    }

    fn sample_art(region: &str, version: u64) -> Value {
        json!({
            "format": 1,
            "region": region,
            "version": version,
            "look": {
                "bow": false,
                "print": "lotus",
                "pal": {
                    "o1": "#2a5d4a", "o1d": "#1f4738", "o2": "#d4af37",
                    "o3": "#e8c456", "o3l": "#f5d97e", "o4": "#c43e3e",
                    "o5": "#f0ece1", "o5l": "#fffdf7", "tie": "#a32929"
                },
                "scenes": [["day", ["hat"]]]
            },
            "draw": {
                "print": [["circle", { "cx": "50", "cy": "50", "r": "10", "fill": "#ffffff" }]],
                "item": [["rect", { "x": "10", "y": "10", "width": "12", "height": "8", "fill": "var(--bts-o2)" }]],
                "props": {
                    "hat": [["path", { "d": "M 10 20 L 30 20 L 20 8 Z", "fill": "#d4af37" }]]
                },
                "acc": [{ "l": [1, 2], "nodes": [["path", { "d": "M 0 0 L 5 5", "stroke": "#2a5d4a" }]] }]
            }
        })
    }

    fn index_for(version: u64, langs: &[(&str, u64, &[u8], &str)]) -> String {
        let lang_entries: Vec<Value> = langs
            .iter()
            .map(|(code, ver, bytes, level)| {
                json!({
                    "code": code,
                    "file": lang_file_name(code),
                    "bytes": bytes.len(),
                    "sha256": sha256(bytes),
                    "version": ver,
                    "min_bageo": "1.0.0",
                    "status": "ai_checked",
                    "level": level,
                })
            })
            .collect();
        json!({
            "format": bageo_packs::extras::EXTRAS_FORMAT,
            "version": version,
            "langs": lang_entries,
            "art": [],
        })
        .to_string()
    }

    fn release(index: String, files: Vec<(String, Vec<u8>)>) -> Server {
        Server::start(move |path| {
            if path == LATEST {
                Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"))
            } else if path == format!("{TAGGED}{INDEX_NAME}") {
                Reply::Body(index.clone().into_bytes())
            } else if let Some((_, b)) = files.iter().find(|(f, _)| path == format!("{TAGGED}{f}")) {
                Reply::Body(b.clone())
            } else {
                Reply::NotFound
            }
        })
    }

    type Slot = Arc<Mutex<Option<Arc<LocaleTable>>>>;

    /// Downloads and installs one language the way the route does, keeping the table it built.
    async fn get_lang(srv: &Server, packs_dir: &Path, _count: &Arc<AtomicUsize>, code: &str) -> (Outcome, Option<Arc<LocaleTable>>) {
        let root = locales_store::extras_dir(packs_dir);
        let slot: Slot = Arc::new(Mutex::new(None));
        let (pd, s) = (packs_dir.to_path_buf(), slot.clone());
        let client = pack_update::client_with(TOTAL_TIMEOUT).unwrap();
        let out = download_with(&client, &srv.source(), &root, Ext::from_code(code).unwrap(), TOTAL_TIMEOUT, (), move |staged, ext, ver| {
            let t = locales_store::install_extra_lang_in(&pd, staged, ext, Some(ver), None)?;
            *s.lock().unwrap() = Some(t);
            Ok(())
        })
        .await;
        let t = slot.lock().unwrap().clone();
        (out, t)
    }

    #[tokio::test]
    async fn a_language_brings_its_drawings_and_takes_them_when_deleted() {
        let d = tmp();
        let count = Arc::new(AtomicUsize::new(0));
        let packs_dir = d.0.join("packs");
        let root = locales_store::extras_dir(&packs_dir);
        let mut bad = sample_art("mm", 2026112101);
        bad["draw"]["print"] = json!([["script", {}]]);
        let mut th = sample_lang("th", 2026112101, true, true);
        th["art"] = json!({ "th": sample_art("th", 2026112101), "la": sample_art("la", 2026112101), "mm": bad });
        let th_gz = gz(&th);
        let srv = release(index_for(2026112101, &[("th", 2026112101, &th_gz, "console")]), vec![(lang_file_name("th"), th_gz.clone())]);

        let (out, table) = get_lang(&srv, &packs_dir, &count, "th").await;
        assert_eq!(out, Outcome::Installed);
        let table = table.unwrap();
        let thai = Ext::from_code("th").unwrap();
        assert_eq!(table.stage(thai), locales_store::Stage::Console, "the language installs even with a broken drawing");
        assert_eq!(locales_store::single_extra_version(&root, thai), 2026112101);
        assert!(kept_index(&root));

        // Its drawings are served; the broken one was left out alone.
        let resp = serve_art_in(&table, "art-th.json", &HeaderMap::new());
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
        assert_eq!(resp.headers()[axum::http::header::CACHE_CONTROL], "no-cache");
        let etag = resp.headers()[axum::http::header::ETAG].clone();
        let mut inm = HeaderMap::new();
        inm.insert(axum::http::header::IF_NONE_MATCH, etag);
        assert_eq!(serve_art_in(&table, "art-th.json", &inm).status(), StatusCode::NOT_MODIFIED);
        assert_eq!(serve_art_in(&table, "art-la.json", &HeaderMap::new()).status(), StatusCode::OK);
        assert!(locales_store::region_art_in(&table, "mm").is_none());
        let body: Value = serde_json::from_str(&art_text_in(&table, "la").unwrap()).unwrap();
        assert_eq!(body["region"], "la");
        // default and odd names are never served here.
        for file in ["art-default.json", "art-TH.json", "th.json", "art-../x.json"] {
            assert_eq!(serve_art_in(&table, file, &HeaderMap::new()).status(), StatusCode::NOT_FOUND, "{file}");
        }

        // Same version again -> UpToDate.
        let (out2, _) = get_lang(&srv, &packs_dir, &count, "th").await;
        assert_eq!(out2, Outcome::UpToDate);

        // Restore clears the kept index.
        restore_builtin_index(&root).unwrap();
        assert!(!kept_index(&root));

        // Deleting the language deletes its drawings; the built-in ones stay.
        let (after, removed) = locales_store::remove_extra_lang_in(&packs_dir, thai, None).unwrap();
        assert!(removed);
        assert!(locales_store::region_art_in(&after, "th").is_none());
        assert!(locales_store::region_art_in(&after, "la").is_none());
        assert_eq!(serve_art_in(&after, "art-th.json", &HeaderMap::new()).status(), StatusCode::OK);
        assert_eq!(serve_art_in(&after, "art-mx.json", &HeaderMap::new()).status(), StatusCode::OK);
        assert!(!root.join(lang_file_name("th")).exists());
    }

    #[tokio::test]
    async fn a_pack_without_drawings_still_installs() {
        let d = tmp();
        let count = Arc::new(AtomicUsize::new(0));
        let packs_dir = d.0.join("packs");
        let th_gz = sample_lang_gz("th", 2026112101, true, true);
        assert!(sample_lang("th", 2026112101, true, true).get("art").is_none());
        let srv = release(index_for(2026112101, &[("th", 2026112101, &th_gz, "console")]), vec![(lang_file_name("th"), th_gz)]);
        let (out, table) = get_lang(&srv, &packs_dir, &count, "th").await;
        assert_eq!(out, Outcome::Installed);
        let table = table.unwrap();
        assert_eq!(table.stage(Ext::from_code("th").unwrap()), locales_store::Stage::Console);
        assert!(locales_store::region_art_in(&table, "th").is_none());
    }

    #[test]
    fn builtin_drawings_cover_every_region_bageo_packs_draws() {
        let mut want: Vec<&str> = BAGEO_PACKS_ART_REGIONS.iter().filter(|r| !PAGE_ART_REGIONS.contains(r)).copied().collect();
        want.sort();
        assert_eq!(want.len(), BAGEO_PACKS_ART_REGIONS.len());
        // A country with a drawing of its own comes on top of the regions'.
        let countries = &crate::packs_store::builtin().countries;
        let (have, own): (Vec<&str>, Vec<&str>) = builtin_art().keys().map(String::as_str).partition(|k| want.contains(k));
        assert_eq!(have, want);
        for key in own.into_iter().filter(|k| !PAGE_ART_REGIONS.contains(k)) {
            assert!(countries.contains_key(key), "{key}: neither a region nor a country a region lists");
        }
        let table = locales_store::builtin();
        for region in want {
            let resp = serve_art_in(&table, &format!("art-{region}.json"), &HeaderMap::new());
            assert_eq!(resp.status(), StatusCode::OK, "{region}");
            let text = art_text_in(&table, region).unwrap();
            let v: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(v["region"], region);
            assert!(check_art(&format!("art-{region}.json"), text.as_bytes(), region).is_empty(), "{region}");
        }
        // A region the page draws is served only if the built-in file has one; else the page uses its own.
        for region in PAGE_ART_REGIONS {
            let resp = serve_art_in(&table, &format!("art-{region}.json"), &HeaderMap::new());
            match builtin_art().get(region) {
                Some(text) => {
                    assert_eq!(resp.status(), StatusCode::OK, "{region}");
                    assert!(check_art(&format!("art-{region}.json"), text.as_bytes(), region).is_empty(), "{region}");
                }
                None => assert_eq!(resp.status(), StatusCode::NOT_FOUND, "{region}"),
            }
        }
        // A region of an extra language needs no language pack either.
        assert!(art_text_in(&table, "pl").is_some());
        assert!(BUILTIN_ART_REGIONS.iter().filter(|r| !PAGE_ART_REGIONS.contains(r)).all(|r| builtin_art().contains_key(*r)));
    }

    /// A built-in bundle holding the given drawings (region or country -> art).
    fn bundle_gz(art: Value) -> Vec<u8> {
        gz(&json!({ "format": 1, "version": 2026121101u64, "built_at": "2026-12-11T00:00:00Z", "source_commit": "abc123", "art": art }))
    }

    #[test]
    fn a_country_drawing_is_served_and_a_country_without_one_has_none() {
        let table = locales_store::builtin();
        let builtin = art_texts_of(&bundle_gz(json!({ "latam": sample_art("latam", 2026121101), "pe": sample_art("pe", 2026121101) })));
        assert_eq!(builtin.keys().collect::<Vec<_>>(), ["latam", "pe"]);
        // The country's own drawing.
        let resp = serve_art_from(&builtin, &table, "art-pe.json", &HeaderMap::new());
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
        let body: Value = serde_json::from_str(&art_text_from(&builtin, &table, "pe").unwrap()).unwrap();
        assert_eq!(body["region"], "pe");
        // A country of the same region without one: not found, so the page asks for the region's.
        assert_eq!(serve_art_from(&builtin, &table, "art-cl.json", &HeaderMap::new()).status(), StatusCode::NOT_FOUND);
        assert_eq!(serve_art_from(&builtin, &table, "art-latam.json", &HeaderMap::new()).status(), StatusCode::OK);
        // A bundle from before country drawings: the region's is still there, the country has none.
        let old = art_texts_of(&bundle_gz(json!({ "latam": sample_art("latam", 2026112101) })));
        assert_eq!(serve_art_from(&old, &table, "art-pe.json", &HeaderMap::new()).status(), StatusCode::NOT_FOUND);
        assert_eq!(serve_art_from(&old, &table, "art-latam.json", &HeaderMap::new()).status(), StatusCode::OK);
        // A country drawing that names another key is left out alone.
        let mut wrong = sample_art("pe", 2026121101);
        wrong["region"] = json!("cl");
        let mixed = art_texts_of(&bundle_gz(json!({ "latam": sample_art("latam", 2026121101), "pe": wrong })));
        assert_eq!(mixed.keys().collect::<Vec<_>>(), ["latam"]);
    }

    #[test]
    fn the_page_drawn_region_is_served_only_from_the_built_in_drawings() {
        assert!(PAGE_ART_REGIONS.contains(&"tw"));
        let table = locales_store::builtin();
        let with = art_texts_of(&bundle_gz(json!({ "tw": sample_art("tw", 2026121101), "jp": sample_art("jp", 2026121101) })));
        let resp = serve_art_from(&with, &table, "art-tw.json", &HeaderMap::new());
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()["x-content-type-options"], "nosniff");
        let body: Value = serde_json::from_str(&art_text_from(&with, &table, "tw").unwrap()).unwrap();
        assert_eq!(body["region"], "tw");
        // A bundle without tw: not found, so the page uses the drawing it carries.
        let without = art_texts_of(&bundle_gz(json!({ "jp": sample_art("jp", 2026121101) })));
        assert_eq!(serve_art_from(&without, &table, "art-tw.json", &HeaderMap::new()).status(), StatusCode::NOT_FOUND);
        assert_eq!(serve_art_from(&without, &table, "art-jp.json", &HeaderMap::new()).status(), StatusCode::OK);
    }

    #[test]
    fn no_region_is_named_after_a_country_of_another_region() {
        // The page asks for art-<country>.json before art-<region>.json: a region code that
        // were another region's country would show that region's drawing for the wrong country.
        let pack = crate::packs_store::builtin();
        for code in pack.regions.keys() {
            if let Some(owner) = pack.countries.get(code) {
                assert_eq!(owner, code, "region {code} is also a country of region {owner}");
            }
        }
    }

    #[test]
    fn start_up_clears_drawings_downloaded_one_by_one() {
        let d = tmp();
        let root = d.0.join("extras");
        std::fs::create_dir_all(&root).unwrap();
        for name in ["art-vn.json", ".incoming-art-1-x.json", ".incoming-extra-lang-1-x.json.gz", "lang-th.json.gz", INDEX_NAME] {
            std::fs::write(root.join(name), b"x").unwrap();
        }
        clear_unfinished(&root);
        let mut left: Vec<String> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [INDEX_NAME, "lang-th.json.gz"]);
    }

    #[tokio::test]
    async fn security_checks_refuse_tampered_oversized_and_bad_format_extras() {
        let d = tmp();
        let packs_dir = d.0.join("packs");
        let root = locales_store::extras_dir(&packs_dir);
        let count = Arc::new(AtomicUsize::new(0));
        let th_gz = sample_lang_gz("th", 2026112101, false, false);

        // SHA mismatch -> BadPack, nothing left behind.
        let mut tampered = th_gz.clone();
        tampered[10] ^= 0x55;
        let srv = release(index_for(2026112101, &[("th", 2026112101, &th_gz, "notify")]), vec![(lang_file_name("th"), tampered)]);
        let (out, _) = get_lang(&srv, &packs_dir, &count, "th").await;
        assert_eq!(out, Outcome::BadPack);
        assert!(!kept_index(&root), "index must not be saved when install fails");
        assert_eq!(locales_store::single_extra_version(&root, Ext::from_code("th").unwrap()), 0);

        // Format newer -> UpdateBageo.
        let newer_ix = json!({ "format": 99, "version": 2026112101u64, "langs": [], "art": [] }).to_string();
        let srv2 = release(newer_ix, Vec::new());
        let (out2, _) = get_lang(&srv2, &packs_dir, &count, "th").await;
        assert_eq!(out2, Outcome::UpdateBageo);

        // Uncompressed > 600 KiB zip bomb -> BadPack.
        let big_str = "ก".repeat(650_000);
        let bomb_gz = gz(&json!({
            "format": 1,
            "code": "th",
            "version": 2026112102u64,
            "built_at": "2026-11-21T08:00:00Z",
            "source_commit": "abc",
            "names": { "native": "ไทย", "en": "Thai", "zh": "泰文" },
            "status": "ai_checked",
            "notify": { "strings": { "n_test_title": big_str }, "lists": {}, "formats": {} },
        }));
        let srv3 = release(index_for(2026112102, &[("th", 2026112102, &bomb_gz, "notify")]), vec![(lang_file_name("th"), bomb_gz)]);
        let (out3, _) = get_lang(&srv3, &packs_dir, &count, "th").await;
        assert_eq!(out3, Outcome::BadPack);

        // Redirect to an unapproved host -> BadPack.
        let evil_ix = index_for(2026112101, &[("th", 2026112101, &th_gz, "notify")]);
        let srv5 = Server::start(move |path| {
            if path == LATEST {
                Reply::Body(evil_ix.clone().into_bytes())
            } else if path.ends_with(&lang_file_name("th")) {
                Reply::Redirect("https://evil.example.com/lang-th.json.gz".into())
            } else {
                Reply::NotFound
            }
        });
        let (out5, _) = get_lang(&srv5, &packs_dir, &count, "th").await;
        assert_eq!(out5, Outcome::BadPack);
    }

    #[tokio::test]
    async fn an_extras_index_without_its_own_good_signature_is_refused() {
        let th_gz = sample_lang_gz("th", 2026112101, true, true);
        let index = index_for(2026112101, &[("th", 2026112101, &th_gz, "console")]).into_bytes();
        let sig_path = format!("{TAGGED}{INDEX_NAME}.sig2");
        let cases: [(&str, Option<Vec<u8>>); 5] = [
            ("no signature", None),
            ("too large", Some(vec![b'0'; 4096])),
            ("another key", Some(TestKey::fresh().sign(INDEX_NAME, &index))),
            ("the voice index's", Some(test_key().sign(crate::pack_update::tests::OLD_VOICE_INDEX, &index))),
            ("one byte changed", Some(test_key().sign(INDEX_NAME, &index[..index.len() - 1]))),
        ];
        for (what, sig) in cases {
            let d = tmp();
            let packs_dir = d.0.join("packs");
            let root = locales_store::extras_dir(&packs_dir);
            let count = Arc::new(AtomicUsize::new(0));
            let (ix, gz, sp) = (index.clone(), th_gz.clone(), sig_path.clone());
            let srv = Server::start_raw(move |path| {
                if path == LATEST {
                    Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"))
                } else if path == format!("{TAGGED}{INDEX_NAME}") {
                    Reply::Body(ix.clone())
                } else if path == sp {
                    sig.clone().map_or(Reply::NotFound, Reply::Body)
                } else if path == format!("{TAGGED}{}", lang_file_name("th")) {
                    Reply::Body(gz.clone())
                } else {
                    Reply::NotFound
                }
            });
            let (out, table) = get_lang(&srv, &packs_dir, &count, "th").await;
            assert_eq!(out, Outcome::BadPack, "{what}");
            assert!(table.is_none(), "{what}");
            assert_eq!(srv.asked(&lang_file_name("th")), 0, "{what}: the pack was never asked");
            assert!(!kept_index(&root), "{what}");
            assert_eq!(locales_store::single_extra_version(&root, Ext::from_code("th").unwrap()), 0, "{what}");
            assert!(std::fs::read_dir(&root).map(|d| d.count() == 0).unwrap_or(true), "{what}: nothing left behind");
        }
        // Signed right but expired: stale, nothing downloaded.
        let d = tmp();
        let now = bageo_packs::util::now_secs();
        let expired = bageo_packs::signing::Stamp { seq: bageo_packs::util::today_version(), issued: now - 91 * 86_400, expires: now - 86_400 };
        let sig = test_key().sign_stamped(INDEX_NAME, &index, &expired);
        let (ix, gz, sp) = (index.clone(), th_gz.clone(), sig_path.clone());
        let srv = Server::start_raw(move |path| {
            if path == LATEST {
                Reply::Redirect(format!("{TAGGED}{INDEX_NAME}"))
            } else if path == format!("{TAGGED}{INDEX_NAME}") {
                Reply::Body(ix.clone())
            } else if path == sp {
                Reply::Body(sig.clone())
            } else if path == format!("{TAGGED}{}", lang_file_name("th")) {
                Reply::Body(gz.clone())
            } else {
                Reply::NotFound
            }
        });
        let (out, table) = get_lang(&srv, &d.0.join("packs"), &Arc::new(AtomicUsize::new(0)), "th").await;
        assert_eq!((out, out.code()), (Outcome::Stale, "stale"));
        assert!(table.is_none());
        assert_eq!(srv.asked(&lang_file_name("th")), 0);
        // Signed right, the same release installs.
        let d = tmp();
        let srv = release(String::from_utf8(index).unwrap(), vec![(lang_file_name("th"), th_gz)]);
        let (out, _) = get_lang(&srv, &d.0.join("packs"), &Arc::new(AtomicUsize::new(0)), "th").await;
        assert_eq!(out, Outcome::Installed);
        assert_eq!(srv.asked(&sig_path), 1);
    }

    /// Looking for updates reads the signed index and keeps nothing: no index
    /// file, no language pack asked for. One older than the kept index is
    /// refused as for a download.
    #[tokio::test]
    async fn checking_the_index_keeps_nothing() {
        let d = tmp();
        let root = locales_store::extras_dir(&d.0.join("packs"));
        let trust = d.0.join(crate::update_trust::FILE);
        let th = sample_lang_gz("th", 2026112102, true, true);
        let langs: [(&str, u64, &[u8], &str); 3] = [("th", 2026112102, &th, "console"), ("ar", 2026112102, b"ar", "notify"), ("hi", 2026112101, b"hi", "notify")];
        let srv = release(index_for(2026112102, &langs), vec![(lang_file_name("th"), th.clone())]);
        let client = pack_update::client_with(TOTAL_TIMEOUT).unwrap();
        let ix = check_index(&client, &srv.source().with_trust(trust.clone()), &root).await.unwrap();
        assert_eq!(ix.langs.iter().map(|l| (l.code.as_str(), l.version)).collect::<Vec<_>>(), [("th", 2026112102), ("ar", 2026112102), ("hi", 2026112101)]);
        assert_eq!(srv.asked(&lang_file_name("th")), 0);
        assert!(!kept_index(&root));
        assert!(std::fs::read_dir(&root).map(|d| d.count() == 0).unwrap_or(true), "nothing written");
        // A newer index kept by a download: this one is refused.
        let newer = index_for(2026112103, &langs);
        save_index(&root, &newer, &parse_extras_index(&newer).unwrap().0);
        assert!(matches!(check_index(&client, &srv.source().with_trust(trust), &root).await, Err(Fail::Bad(_))));
        assert_eq!(known_index(&root).map(|ix| ix.version), Some(2026112103));
    }

    #[tokio::test]
    async fn an_older_signed_extras_index_played_back_is_refused_even_for_a_new_language() {
        let d = tmp();
        let packs_dir = d.0.join("packs");
        let root = locales_store::extras_dir(&packs_dir);
        let count = Arc::new(AtomicUsize::new(0));
        let (th_gz, it_gz) = (sample_lang_gz("th", 2026112102, true, true), sample_lang_gz("it", 2026112102, true, true));
        let newer = index_for(2026112102, &[("th", 2026112102, &th_gz, "console"), ("it", 2026112102, &it_gz, "console")]);
        let srv = release(newer, vec![(lang_file_name("th"), th_gz), (lang_file_name("it"), it_gz.clone())]);
        assert_eq!(get_lang(&srv, &packs_dir, &count, "th").await.0, Outcome::Installed);
        assert_eq!(known_index(&root).map(|ix| ix.version), Some(2026112102));
        // An older release, signed right, for a language not installed yet.
        let old_it = sample_lang_gz("it", 2026112101, true, true);
        let old = release(index_for(2026112101, &[("it", 2026112101, &old_it, "console")]), vec![(lang_file_name("it"), old_it)]);
        let (out, table) = get_lang(&old, &packs_dir, &count, "it").await;
        assert_eq!(out, Outcome::BadPack);
        assert!(table.is_none());
        assert_eq!(old.asked(&lang_file_name("it")), 0, "no language pack is asked");
        assert_eq!(locales_store::single_extra_version(&root, Ext::from_code("it").unwrap()), 0);
        assert_eq!(locales_store::single_extra_version(&root, Ext::from_code("th").unwrap()), 2026112102, "the installed one stays");
        assert_eq!(known_index(&root).map(|ix| ix.version), Some(2026112102), "the newer index is kept");
        // The same version as the kept index: the new language installs.
        assert_eq!(get_lang(&srv, &packs_dir, &count, "it").await.0, Outcome::Installed);
    }

    #[test]
    fn stage_progresses_from_call_to_console_on_extra_install_and_back_on_remove() {
        let d = tmp();
        let packs = d.0.join("packs");
        let th = Ext::from_code("th").unwrap();
        assert_eq!(locales_store::builtin().stage(th), locales_store::Stage::Call);

        let staged = packs.join(".tmp-th.json.gz");
        std::fs::create_dir_all(&packs).unwrap();
        std::fs::write(&staged, sample_lang_gz("th", 2026112101, true, true)).unwrap();
        let tbl = locales_store::install_extra_lang_in(&packs, &staged, th, Some(2026112101), None).unwrap();
        assert_eq!(tbl.stage(th), locales_store::Stage::Console);
        assert!(tbl.get(th).unwrap().downloaded);

        let (tbl2, removed) = locales_store::remove_extra_lang_in(&packs, th, None).unwrap();
        assert!(removed);
        assert_eq!(tbl2.stage(th), locales_store::Stage::Call);
    }

    #[tokio::test]
    async fn routes_require_auth_json_and_refuse_deleting_active_language() {
        let d = tmp();
        let mut state = crate::calls_http::tests::quick_state(&d.0);
        state.settings.calls_ui_token = "extras-secret".into();
        let _ = state.settings_store.apply_patch(&json!({ "language": "th" })).unwrap();

        // 401 without token.
        let r = list(State(state.clone()), HeaderMap::new(), Query(TokenQuery { token: None })).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

        // 400 without application/json Content-Type.
        let r = delete(
            State(state.clone()),
            HeaderMap::new(),
            Query(TokenQuery { token: Some("extras-secret".into()) }),
            Bytes::from_static(br#"{"lang":"th"}"#),
        )
        .await;
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);

        // Deleting an active language is refused with result: "in_use".
        let mut h = HeaderMap::new();
        h.insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        let r = delete(
            State(state.clone()),
            h.clone(),
            Query(TokenQuery { token: Some("extras-secret".into()) }),
            Bytes::from_static(br#"{"lang":"th"}"#),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);
        let body: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r).await).unwrap();
        assert_eq!(body["result"], "in_use");
        assert!(body.get("art").is_none());

        // Core language or bad code returns not_listed.
        let r2 = download(
            State(state.clone()),
            h.clone(),
            Query(TokenQuery { token: Some("extras-secret".into()) }),
            Bytes::from_static(br#"{"lang":"en"}"#),
        )
        .await;
        assert_eq!(r2.status(), StatusCode::OK);
        let body2: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r2).await).unwrap();
        assert_eq!(body2["result"], "not_listed");

        // Drawings are no longer downloaded or deleted one by one.
        for route in ["download", "delete"] {
            let body = Bytes::from_static(br#"{"art":"vn"}"#);
            let q = Query(TokenQuery { token: Some("extras-secret".into()) });
            let r = if route == "download" { download(State(state.clone()), h.clone(), q, body).await } else { delete(State(state.clone()), h.clone(), q, body).await };
            assert_eq!(r.status(), StatusCode::BAD_REQUEST, "{route}");
        }
    }

    /// Language packs have no cap per run any more: one that does not read
    /// is a bad pack, never "restart Bageo".
    #[test]
    fn a_language_pack_that_does_not_read_is_a_bad_pack() {
        let res = locales_store::install_extra_lang_in(Path::new("/nonexistent"), Path::new("/nonexistent"), Ext::from_code("th").unwrap(), Some(1), None);
        let Err(issues) = res else { panic!("expected an error") };
        assert_eq!(map_lang_issues(&issues).outcome_for_test(), Outcome::BadPack);
    }

    impl Fail {
        fn outcome_for_test(&self) -> Outcome {
            match self {
                Fail::UpdateBageo(_) => Outcome::UpdateBageo,
                Fail::Stale(_) => Outcome::Stale,
                Fail::UpToDate => Outcome::UpToDate,
                Fail::Offline(_) => Outcome::Offline,
                Fail::Io(_) => Outcome::Io,
                Fail::Bad(_) => Outcome::BadPack,
            }
        }
    }
}
