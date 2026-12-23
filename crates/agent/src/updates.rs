// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Looking for updates when the console or the app opens, and updating the
//! data and the language packs with one press.
//!
//! - When: the page asks `GET /api/updates`; it says `due` once the last try
//!   is an hour old (ten minutes, after one that did not come through), and the
//!   page then asks `POST /api/updates/check`. No timer, no schedule: with no
//!   console or app open nothing is asked. With `update_check` off (or
//!   `BAGEO_NO_UPDATE_CHECK=1`), or no console password yet, nothing is asked
//!   on opening and no notice is shown, whatever an earlier check kept.
//!   "Check for updates" (`{"manual":true}`) always asks, and its answer alone
//!   carries what it found.
//! - What: three small files and nothing else: where Bageo's latest release
//!   redirects to ([pack_update::latest_bageo]), the signed data index
//!   ([pack_update::latest_data]) and the signed extras index
//!   ([extras::check_index]). Nothing is downloaded or installed here and no
//!   index is kept; what was found goes to [CACHE_FILE] in the data folder
//!   (versions and times only; backups do not take it).
//! - No connection, GitHub's 429 or 403, a time-out, a bad signature: nothing
//!   is shown, one line is logged; only a manual check reports it.
//! - What is offered: a newer Bageo (the release page, how to update Docker
//!   or Linux, or the phone app's own download), newer data, and the extra
//!   languages in use (console, notifications, each SIM's main and second
//!   ones) that are not downloaded yet or have a newer pack. The phone app
//!   on a computer's Bageo gets only a newer phone module and the language
//!   packs. Notices the owner closed stay closed (`POST /api/updates/dismiss`).
//! - `POST /api/updates/apply` installs the data and language packs through
//!   the downloads that already exist ([pack_update::check_now],
//!   [extras::download_now]); a data update needs `backup_ack` until the
//!   owner has once been reminded to back up. On a Windows setup install, a
//!   Mac app or the Linux archive, with a program key
//!   ([crate::update_program::offer]), a newer Bageo is `update` too: it
//!   always needs `backup_ack` and goes last ([crate::update_program]);
//!   anywhere else it stays a link or a how-to. The Linux archive also needs
//!   the release's signed checksum list to name an archive for this computer
//!   (read at each check) and a program folder that can be written; else the
//!   how-to stays, saying why when the folder cannot be written.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::http::{Extensions, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::calls_http::{api_error, token_ok_parts, unauthorized, CallsState};
use crate::extras;
use crate::locale::Ext;
use crate::pack_update::{self, Fail, Source, BAGEO_LATEST_URL, PROGRAM_RELEASES};
use crate::settings_store::RuntimeSettings;
use crate::update_pack::{self, Versions};
use crate::update_program::Offer;

/// What the last check found, in the data folder.
pub(crate) const CACHE_FILE: &str = "update_check.json";
/// Larger than any cache Bageo writes: one that is, is not read.
const CACHE_MAX_BYTES: u64 = 256 * 1024;
/// A check that came through is good for an hour.
const RECHECK_AFTER_SECS: i64 = 60 * 60;
/// One that did not is tried again ten minutes later, on the next opening.
const RETRY_AFTER_SECS: i64 = 10 * 60;
/// The whole of one check.
const CHECK_TIMEOUT: Duration = Duration::from_secs(60);

/// How this Bageo was installed: what a newer version takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallKind {
    /// The Windows setup program, in the user's programs folder.
    WindowsSetup,
    /// `Bageo.app` on a Mac.
    MacosApp,
    /// The Linux archive with `start.sh`.
    Linux,
    /// A container.
    Docker,
    /// Inside the phone app (standalone edition).
    PhoneStandalone,
    /// Anything else (a source build, an unpacked archive).
    Other,
}

impl InstallKind {
    pub(crate) fn code(self) -> &'static str {
        match self {
            InstallKind::WindowsSetup => "windows_setup",
            InstallKind::MacosApp => "macos_app",
            InstallKind::Linux => "linux",
            InstallKind::Docker => "docker",
            InstallKind::PhoneStandalone => "phone_standalone",
            InstallKind::Other => "other",
        }
    }
}

/// What [install_kind] looks at.
struct Install<'a> {
    /// `std::env::consts::OS`.
    os: &'a str,
    /// `/.dockerenv` is there, or `BAGEO_DOCKER=1`.
    docker: bool,
    /// The running program.
    exe: Option<&'a Path>,
    /// Where the Windows setup installs (`%LOCALAPPDATA%\Programs\Bageo`).
    setup_dir: Option<&'a Path>,
    /// An `unins*.exe` next to the program.
    uninstaller: bool,
    /// A `start.sh` next to the program.
    start_sh: bool,
}

fn kind_of(i: &Install) -> InstallKind {
    if i.docker {
        return InstallKind::Docker;
    }
    match i.os {
        "windows" => {
            let exe_dir = i.exe.map(|e| e.to_string_lossy().rsplit_once(['\\', '/']).map(|(d, _)| d.to_string()).unwrap_or_default());
            let in_setup = exe_dir.zip(i.setup_dir).is_some_and(|(d, s)| same_windows_dir(Path::new(&d), s));
            if in_setup && i.uninstaller {
                InstallKind::WindowsSetup
            } else {
                InstallKind::Other
            }
        }
        "macos" if i.exe.is_some_and(|e| e.to_string_lossy().replace('\\', "/").contains("Bageo.app/Contents/")) => InstallKind::MacosApp,
        "linux" if i.start_sh => InstallKind::Linux,
        _ => InstallKind::Other,
    }
}

/// Two Windows folders are the same, whatever the case, slashes or `\\?\`.
fn same_windows_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
        s.strip_prefix(r"\\?\").unwrap_or(&s).trim_end_matches('\\').to_string()
    };
    norm(a) == norm(b)
}

/// How this Bageo was installed ([InstallKind]).
pub(crate) fn install_kind() -> InstallKind {
    if crate::config::is_embedded() {
        return InstallKind::PhoneStandalone;
    }
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    let uninstaller = dir.is_some_and(|d| {
        std::fs::read_dir(d).is_ok_and(|rd| {
            rd.flatten().any(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.starts_with("unins") && n.ends_with(".exe")
            })
        })
    });
    let setup_dir = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Programs").join("Bageo"));
    kind_of(&Install {
        os: std::env::consts::OS,
        docker: Path::new("/.dockerenv").exists() || std::env::var("BAGEO_DOCKER").is_ok_and(|v| v.trim() == "1"),
        exe: exe.as_deref(),
        setup_dir: setup_dir.as_deref(),
        uninstaller,
        start_sh: dir.is_some_and(|d| d.join("start.sh").is_file()),
    })
}

/// The data pack the latest release lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct DataSeen {
    versions: Versions,
    min_bageo: String,
}

/// A language pack the latest extras index lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LangSeen {
    code: String,
    version: u64,
    bytes: u64,
    min_bageo: String,
}

/// What the checks found ([CACHE_FILE]). A part that did not come through
/// keeps what an earlier check found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Cache {
    /// The last try, seconds since 1970 (0: never).
    #[serde(default)]
    tried: i64,
    /// Some part of the last try did not come through.
    #[serde(default)]
    failed: bool,
    /// When a check last came through whole (RFC 3339).
    #[serde(default)]
    checked_at: Option<String>,
    /// The latest Bageo release (x.y.z).
    #[serde(default)]
    bageo: Option<String>,
    #[serde(default)]
    data: Option<DataSeen>,
    #[serde(default)]
    langs: Vec<LangSeen>,
    /// The Linux archive: the version whose signed checksum list names an
    /// archive for this computer's processor (None: none, or not looked at).
    #[serde(default)]
    linux: Option<String>,
}

fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CACHE_FILE)
}

/// The cache, or an empty one when there is none or it does not read.
fn load(path: &Path) -> Cache {
    let Ok(meta) = std::fs::metadata(path) else { return Cache::default() };
    if !meta.is_file() || meta.len() > CACHE_MAX_BYTES {
        return Cache::default();
    }
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Writes the cache whole (a temporary file renamed into place).
fn save(path: &Path, c: &Cache) {
    let tmp = path.with_file_name(format!(".{CACHE_FILE}.{}.tmp", uuid::Uuid::new_v4().simple()));
    let done = serde_json::to_vec(c)
        .map_err(std::io::Error::other)
        .and_then(|b| std::fs::write(&tmp, b))
        .and_then(|_| std::fs::rename(&tmp, path));
    if let Err(e) = done {
        let _ = std::fs::remove_file(&tmp);
        tracing::warn!("update check: the result was not kept ({e})");
    }
}

/// The next opening should check: never tried, an hour after one that came
/// through, ten minutes after one that did not (or the clock went back).
fn due(c: &Cache, now: i64) -> bool {
    if c.tried <= 0 || now < c.tried {
        return true;
    }
    now - c.tried >= if c.failed { RETRY_AFTER_SECS } else { RECHECK_AFTER_SECS }
}

/// Where the checks look: Bageo's own releases and the data's.
struct Sources {
    program: Source,
    data: Source,
    /// The Linux archive: its name for this processor (`x64`, `arm64`), so
    /// the signed checksum list is read too ([crate::update_program::linux_listed]).
    linux: Option<&'static str>,
}

impl Sources {
    fn official() -> Self {
        Sources { program: Source::program(), data: Source::official(), linux: crate::update_program::linux_arch(install_kind()) }
    }
}

/// One check's answers.
struct Found {
    bageo: Result<String, Fail>,
    data: Result<Option<(Versions, String)>, Fail>,
    langs: Result<bageo_packs::extras::ExtrasIndex, Fail>,
    /// The Linux archive only: the version whose signed list names one for
    /// this computer, or why it could not be read.
    linux: Option<Result<Option<String>, String>>,
}

impl Found {
    /// Nothing came through (`linux`: the archive was to be looked at too).
    fn none(f: Fail, linux: bool) -> Self {
        let linux = linux.then(|| Err(f.detail().to_string()));
        Found { bageo: Err(f.clone()), data: Err(f.clone()), langs: Err(f), linux }
    }
}

async fn look(client: &reqwest::Client, src: &Sources, extras_root: &Path) -> Found {
    let linux = async {
        match src.linux {
            Some(arch) => Some(crate::update_program::linux_listed(client, &src.program, arch, now_secs()).await),
            None => None,
        }
    };
    let (bageo, data, langs, linux) = tokio::join!(
        pack_update::latest_bageo(client, &src.program),
        pack_update::latest_data(client, &src.data),
        extras::check_index(client, &src.data, extras_root),
        linux,
    );
    Found { bageo, data, langs, linux }
}

/// The error a manual check reports: `offline` (no connection, an error or
/// a refusal from GitHub, a time-out), `stale` (an expired index),
/// `signature` (an answer refused: its signature, address, size or content),
/// `io` (this computer's disk).
fn fail_code(f: &Fail) -> &'static str {
    match f {
        Fail::Offline(_) => "offline",
        Fail::Stale(_) => "stale",
        Fail::Bad(_) => "signature",
        Fail::Io(_) => "io",
        Fail::UpdateBageo(_) => "update_bageo",
        Fail::UpToDate => "up_to_date",
    }
}

/// `prev` with what one check at `now` found; the first part that did not
/// come through, if any. One line goes to the log either way.
fn merge(prev: Cache, found: Found, now: i64) -> (Cache, Option<Fail>) {
    let mut c = prev;
    let mut fails: Vec<(&str, Fail)> = Vec::new();
    match found.bageo {
        Ok(v) => c.bageo = Some(v),
        Err(f) => fails.push(("Bageo's latest release", f)),
    }
    match found.data {
        Ok(d) => c.data = d.map(|(versions, min_bageo)| DataSeen { versions, min_bageo }),
        Err(f) => fails.push(("data index", f)),
    }
    match found.langs {
        Ok(ix) => {
            c.langs = ix.langs.into_iter().map(|l| LangSeen { code: l.code, version: l.version, bytes: l.bytes, min_bageo: l.min_bageo }).collect();
        }
        // An index this Bageo cannot read offers no language.
        Err(Fail::UpdateBageo(_) | Fail::UpToDate) => c.langs.clear(),
        Err(f) => fails.push(("extras index", f)),
    }
    match found.linux {
        Some(Ok(v)) => c.linux = v,
        // Only whether to offer the button: what was found before stays,
        // and the check itself still counts.
        Some(Err(why)) => tracing::warn!("update check: the Linux archive of the latest release was not looked at ({why})"),
        None => c.linux = None,
    }
    c.tried = now;
    c.failed = !fails.is_empty();
    if fails.is_empty() {
        c.checked_at = chrono::DateTime::from_timestamp(now, 0).map(|t| t.to_rfc3339());
        tracing::info!(
            "update check: latest Bageo {}, data {}, {} language packs listed",
            c.bageo.as_deref().unwrap_or("?"),
            c.data.as_ref().map_or(0, |d| top_version(d.versions)),
            c.langs.len()
        );
    } else {
        let what: Vec<String> = fails.iter().map(|(w, f)| format!("{w}: {} ({})", fail_code(f), f.detail())).collect();
        tracing::warn!("update check skipped, tried again later: {}", what.join("; "));
    }
    (c, fails.into_iter().next().map(|(_, f)| f))
}

/// One check now, kept in `path`: in a task of its own, so it is kept even
/// when the page stops waiting; the task holds `one` until it ends.
async fn check_and_keep(src: Sources, path: PathBuf, extras_root: PathBuf, now: i64, one: Held) -> (Cache, Option<Fail>) {
    let task = tokio::spawn(async move {
        let _one = one;
        let linux = src.linux.is_some();
        let found = match pack_update::client_with(CHECK_TIMEOUT) {
            Ok(client) => match tokio::time::timeout(CHECK_TIMEOUT, look(&client, &src, &extras_root)).await {
                Ok(found) => found,
                Err(_) => Found::none(Fail::Offline(format!("no answer within {} s", CHECK_TIMEOUT.as_secs())), linux),
            },
            Err(e) => Found::none(Fail::Offline(format!("no HTTP client ({e})")), linux),
        };
        let (cache, fail) = merge(load(&path), found, now);
        save(&path, &cache);
        (cache, fail)
    });
    task.await.unwrap_or_else(|_| (Cache::default(), Some(Fail::Io("the check stopped".into()))))
}

/// The newest of a data pack's four versions: what its notice is known by.
fn top_version(v: Versions) -> u64 {
    v.named().into_iter().map(|(_, n)| n).max().unwrap_or(0)
}

/// x.y.z, digits only: a version a download address may be made of.
fn plain_version(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// A file of Bageo's release `ver`: `<stem>-<ver>.zip`, made here only.
fn release_zip_url(ver: &str, stem: &str) -> String {
    format!("{PROGRAM_RELEASES}/download/v{ver}/{stem}-{ver}.zip")
}

/// Who asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asker<'a> {
    /// The console (or the standalone phone app, whose Bageo it is).
    Console,
    /// The phone app on a computer's Bageo, with the app's version.
    PhoneApp(Option<&'a str>),
}

/// What decides the notices besides the cache.
struct View<'a> {
    kind: InstallKind,
    /// This Bageo updates itself ([crate::update_program::offer]).
    program: Offer,
    asker: Asker<'a>,
    rt: &'a RuntimeSettings,
    /// The data versions the next call reads.
    in_use: Versions,
    /// The version of an extra language's downloaded pack (0: none).
    installed: &'a dyn Fn(Ext) -> u64,
}

/// A newer Bageo: updated here (`program`: [crate::update_program::offer];
/// the Linux archive also needs the release to have one for this computer,
/// `linux`: the version whose signed list names it), else a link to the
/// release, or how to update (on Linux with why not here, when its folder
/// cannot be written).
fn bageo_item(latest: &str, kind: InstallKind, program: Offer, linux: Option<&str>) -> Option<Value> {
    if !plain_version(latest) || pack_update::bageo_at_least(latest) {
        return None;
    }
    let id = format!("bageo@{latest}");
    let archive = linux == Some(latest);
    Some(match kind {
        InstallKind::WindowsSetup | InstallKind::MacosApp if program == Offer::Yes => json!({ "id": id, "kind": "bageo", "version": latest, "action": "update" }),
        InstallKind::Linux if program == Offer::Yes && archive => json!({ "id": id, "kind": "bageo", "version": latest, "action": "update" }),
        InstallKind::Linux if program == Offer::NotWritable && archive => {
            json!({ "id": id, "kind": "bageo", "version": latest, "action": "howto", "howto": "linux", "reason": "not_writable" })
        }
        InstallKind::Docker | InstallKind::Linux => {
            let howto = if kind == InstallKind::Docker { "docker" } else { "linux" };
            json!({ "id": id, "kind": "bageo", "version": latest, "action": "howto", "howto": howto })
        }
        InstallKind::PhoneStandalone => {
            json!({ "id": id, "kind": "bageo", "version": latest, "action": "link", "url": release_zip_url(latest, "bageo-phone-standalone") })
        }
        InstallKind::WindowsSetup | InstallKind::MacosApp | InstallKind::Other => {
            json!({ "id": id, "kind": "bageo", "version": latest, "action": "link", "url": BAGEO_LATEST_URL })
        }
    })
}

/// Newer data this Bageo takes.
fn data_item(d: &DataSeen, in_use: Versions) -> Option<Value> {
    let newer = update_pack::compare(d.versions, in_use).ok()?;
    if !pack_update::bageo_at_least(&d.min_bageo) {
        return None;
    }
    let v = newer.top(d.versions);
    Some(json!({ "id": format!("data@{v}"), "kind": "data", "version": v, "action": "update" }))
}

/// A phone module newer than the app's (a computer's Bageo, asked by the app).
fn phone_item(latest: Option<&str>, app: Option<&str>) -> Option<Value> {
    let (latest, app) = (latest?, app?.trim());
    if !plain_version(latest) || !plain_version(app) || pack_update::version_at_least(app, latest) {
        return None;
    }
    Some(json!({ "id": format!("phone@{latest}"), "kind": "phone", "version": latest, "action": "link", "url": release_zip_url(latest, "bageo-phone-module") }))
}

/// The extra languages in use that the latest index has for this Bageo: not
/// downloaded yet (`lang-<code>`), or downloaded with a newer pack listed
/// (`lang-<code>@<version>`).
fn lang_items(langs: &[LangSeen], rt: &RuntimeSettings, installed: &dyn Fn(Ext) -> u64) -> Vec<Value> {
    let mut out = Vec::new();
    for ext in extras::in_use_langs(rt) {
        let code = ext.code();
        let Some(l) = langs.iter().find(|l| l.code == code && pack_update::bageo_at_least(&l.min_bageo)) else { continue };
        let have = installed(ext);
        if have == 0 {
            out.push(json!({ "id": format!("lang-{code}"), "kind": "lang", "code": code, "action": "download", "bytes": l.bytes }));
        } else if l.version > have {
            out.push(json!({ "id": format!("lang-{code}@{}", l.version), "kind": "lang", "code": code, "action": "update", "bytes": l.bytes }));
        }
    }
    out
}

/// The owner closed this notice: a downloadable language in the language
/// pack offers it shares with the console, anything else in its own list.
fn closed(id: &str, rt: &RuntimeSettings) -> bool {
    rt.dismissed_updates.iter().any(|d| d == id) || (is_lang_offer(id) && rt.dismissed_pack_prompts.iter().any(|d| d == id))
}

/// `lang-<code>`: an extra language that can be downloaded (no version).
fn is_lang_offer(id: &str) -> bool {
    id.strip_prefix("lang-").is_some_and(|code| !code.contains('@'))
}

/// The notices the cache offers this asker, closed ones included.
fn offered(c: &Cache, v: &View) -> Vec<Value> {
    let mut out = Vec::new();
    match v.asker {
        Asker::Console => {
            out.extend(c.bageo.as_deref().and_then(|ver| bageo_item(ver, v.kind, v.program, c.linux.as_deref())));
            out.extend(c.data.as_ref().and_then(|d| data_item(d, v.in_use)));
        }
        Asker::PhoneApp(app) => out.extend(phone_item(c.bageo.as_deref(), app)),
    }
    out.extend(lang_items(&c.langs, v.rt, v.installed));
    out
}

/// The notices to show, closed ones left out.
fn items(c: &Cache, v: &View) -> Vec<Value> {
    let mut out = offered(c, v);
    out.retain(|it| !it["id"].as_str().is_some_and(|id| closed(id, v.rt)));
    out
}

/// The ids an apply may install: what the cache offers (closed or not), and
/// nothing when nothing is offered (no password). With the check off the cache
/// only holds what the owner asked for by hand, so that can still be installed.
fn appliable(c: &Cache, v: &View, open: bool) -> Vec<String> {
    if !open {
        return Vec::new();
    }
    offered(c, v).iter().filter_map(|it| it["id"].as_str().map(str::to_string)).collect()
}

/// Bageo updates itself with one press here: the cache offers it as
/// `update` (on Linux only once the release has an archive for this computer).
fn updates_itself(c: &Cache, v: &View) -> bool {
    offered(c, v).iter().any(|it| it["kind"] == "bageo" && it["action"] == "update")
}

/// The answer of the routes. `open`: there is a console password, or this is
/// the phone app's own console; else nothing is offered and nothing asked.
fn answer(c: &Cache, v: &View, open: bool, now: i64) -> Value {
    answer_with(c, v, open, now, false)
}

/// [answer], where `manual` is the answer to "Check for updates" pressed by
/// hand. With the check off nothing is offered on its own, so only that one
/// answer carries the notices.
fn answer_with(c: &Cache, v: &View, open: bool, now: i64, manual: bool) -> Value {
    if !open {
        return json!({ "ok": true, "checked_at": null, "due": false, "kind": v.kind.code(), "items": [] });
    }
    json!({
        "ok": true,
        "checked_at": c.checked_at,
        "due": v.rt.update_check_on() && due(c, now),
        "kind": v.kind.code(),
        "items": if v.rt.update_check_on() || manual { items(c, v) } else { Vec::new() },
    })
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// A console password is set.
pub(crate) fn password_set(state: &CallsState) -> bool {
    !crate::settings_store::active_ui_token(&state.settings.calls_ui_token).trim().is_empty()
}

/// Who asks: the phone app on a computer's Bageo says its version (`?app=`);
/// the standalone app is the console of its own Bageo.
fn asker_of<'a>(kind: InstallKind, in_app: bool, app: Option<&'a str>) -> Asker<'a> {
    if kind != InstallKind::PhoneStandalone && (in_app || app.is_some()) {
        Asker::PhoneApp(app)
    } else {
        Asker::Console
    }
}

/// `f` of the view of this request.
fn with_view<R>(state: &CallsState, ext: &Extensions, app: Option<&str>, f: impl FnOnce(&View, bool) -> R) -> R {
    let rt = state.settings_store.snapshot();
    let kind = install_kind();
    let in_app = crate::lan::in_app(ext);
    let root = extras::extras_root();
    let installed = |e: Ext| crate::locales_store::single_extra_version(&root, e);
    let program = crate::update_program::offer(kind);
    let view = View { kind, program, asker: asker_of(kind, in_app, app), rt: &rt, in_use: update_pack::versions_in_use(), installed: &installed };
    f(&view, in_app || password_set(state))
}

/// The routes' answer for this request, from `c`.
fn answer_for(state: &CallsState, ext: &Extensions, app: Option<&str>, c: &Cache, now: i64, manual: bool) -> Value {
    with_view(state, ext, app, |view, open| answer_with(c, view, open, now, manual))
}

#[derive(Deserialize)]
struct UpdatesQuery {
    token: Option<String>,
    /// The phone app's version (`x.y.z`).
    app: Option<String>,
}

/// `GET /api/updates[?app=<phone app version>]`: what the last check found
/// for this asker, closed notices left out; `due` when the page should ask
/// for a check now; `program_ended` (`{to, result}`) when the last update of
/// Bageo itself ended without its version ([with_program_ended]).
async fn status(State(state): State<CallsState>, headers: HeaderMap, ext: Extensions, Query(q): Query<UpdatesQuery>) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    let c = load(&cache_path(Path::new(&state.settings.calls_data_dir)));
    let body = answer_for(&state, &ext, q.app.as_deref(), &c, now_secs(), false);
    Json(with_program_ended(body, Path::new(&state.settings.calls_data_dir))).into_response()
}

/// `body` with `program_ended`: the version the last update of Bageo itself
/// was for and why it ended without it, once nothing is under way
/// ([crate::update_program::program_ended]).
fn with_program_ended(mut body: Value, data_dir: &Path) -> Value {
    if let (Some(o), Some((to, result))) = (body.as_object_mut(), crate::update_program::program_ended(data_dir)) {
        o.insert("program_ended".into(), json!({ "to": to, "result": result }));
    }
    body
}

#[derive(Deserialize, Default)]
struct CheckRequest {
    /// "Check for updates" pressed: always checks, and says what went wrong.
    #[serde(default)]
    manual: bool,
}

/// One check at a time.
static CHECKING: AtomicBool = AtomicBool::new(false);
/// One apply at a time.
static APPLYING: AtomicBool = AtomicBool::new(false);

/// Holds one of those places until dropped.
struct Held(&'static AtomicBool);

impl Held {
    fn take(place: &'static AtomicBool) -> Option<Self> {
        // Built only when the place was free: dropping one frees it.
        (!place.swap(true, Ordering::SeqCst)).then(|| Held(place))
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// `POST /api/updates/check` (`{}` or `{"manual":true}`): check now when it
/// is due (or asked by hand), keep the result, answer as `GET`. Only a manual
/// check answers `{"ok":false,"error":…}` when a part did not come through.
async fn check(State(state): State<CallsState>, headers: HeaderMap, ext: Extensions, Query(q): Query<UpdatesQuery>, body: Bytes) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !pack_update::json_request(&headers) {
        return pack_update::json_required();
    }
    let req = if body.iter().all(u8::is_ascii_whitespace) {
        CheckRequest::default()
    } else {
        match serde_json::from_slice::<CheckRequest>(&body) {
            Ok(r) => r,
            Err(_) => return api_error(StatusCode::BAD_REQUEST, "bad_request", "expected {} or {\"manual\": true}"),
        }
    };
    let now = now_secs();
    let path = cache_path(Path::new(&state.settings.calls_data_dir));
    let cached = load(&path);
    let open = crate::lan::in_app(&ext) || password_set(&state);
    let wanted = req.manual || (state.settings_store.snapshot().update_check_on() && due(&cached, now));
    if !open || !wanted {
        return Json(answer_for(&state, &ext, q.app.as_deref(), &cached, now, false)).into_response();
    }
    let Some(one) = Held::take(&CHECKING) else {
        let mut body = answer_for(&state, &ext, q.app.as_deref(), &cached, now, req.manual);
        if req.manual {
            body["ok"] = json!(false);
            body["error"] = json!("busy");
        }
        return Json(body).into_response();
    };
    let (c, fail) = check_and_keep(Sources::official(), path, extras::extras_root(), now, one).await;
    let mut body = answer_for(&state, &ext, q.app.as_deref(), &c, now, req.manual);
    if let (true, Some(f)) = (req.manual, fail) {
        body["ok"] = json!(false);
        body["error"] = json!(fail_code(&f));
    }
    Json(body).into_response()
}

/// What one item of an apply asks to install.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Job {
    /// The data pack (`data@<version>`).
    Data,
    /// An extra language's pack (`lang-<code>` or `lang-<code>@<version>`).
    Lang(Ext),
    /// Bageo itself (`bageo@<x.y.z>`), where it updates itself.
    Bageo,
}

/// The job of a notice's id; None for anything else (the phone module is
/// never installed here, a core language has no pack).
fn job_of(id: &str) -> Option<Job> {
    let digits = |v: &str| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit());
    if !crate::settings_store::dismissed_update_id_ok(id) {
        return None;
    }
    if let Some(v) = id.strip_prefix("data@") {
        return digits(v).then_some(Job::Data);
    }
    if let Some(v) = id.strip_prefix("bageo@") {
        return plain_version(v).then_some(Job::Bageo);
    }
    let rest = id.strip_prefix("lang-")?;
    let code = match rest.split_once('@') {
        Some((code, v)) if digits(v) => code,
        Some(_) => return None,
        None => rest,
    };
    Ext::from_code(code).map(Job::Lang)
}

/// An apply request taken apart: the data once, each language once, Bageo
/// itself once and last (only where it updates itself, `program`), in that
/// order; everything else, and anything the cache does not offer, is skipped.
struct Plan {
    data: Option<String>,
    langs: Vec<(String, Ext)>,
    bageo: Option<String>,
    skipped: Vec<String>,
}

fn plan_of(ids: &[String], offered: &[String], program: bool) -> Plan {
    let mut p = Plan { data: None, langs: Vec::new(), bageo: None, skipped: Vec::new() };
    for id in ids {
        match job_of(id).filter(|_| offered.contains(id)) {
            Some(Job::Data) if p.data.is_none() => p.data = Some(id.clone()),
            Some(Job::Lang(e)) if !p.langs.iter().any(|(_, x)| *x == e) => p.langs.push((id.clone(), e)),
            Some(Job::Bageo) if program && p.bageo.is_none() => p.bageo = Some(id.clone()),
            _ => p.skipped.push(id.clone()),
        }
    }
    p
}

/// Bageo itself always waits for the backup reminder; a data update until
/// the owner has seen it once; language packs alone never do.
fn needs_backup_ack(p: &Plan, hint_seen: bool) -> bool {
    p.bageo.is_some() || (p.data.is_some() && !hint_seen)
}

fn data_result(o: pack_update::Outcome) -> &'static str {
    match o {
        pack_update::Outcome::Updated(_) => "updated",
        pack_update::Outcome::UpToDate => "skipped",
        pack_update::Outcome::Busy => "busy",
        _ => "failed",
    }
}

fn lang_result(o: extras::Outcome) -> &'static str {
    match o {
        extras::Outcome::Installed => "updated",
        extras::Outcome::UpToDate => "skipped",
        extras::Outcome::Busy => "busy",
        _ => "failed",
    }
}

#[derive(Deserialize)]
struct ApplyRequest {
    #[serde(default)]
    items: Vec<String>,
    #[serde(default)]
    backup_ack: bool,
}

/// The most ids one request may name (apply or dismiss).
const MAX_IDS: usize = 64;
/// The most notices one dismiss closes: the first valid ones.
const DISMISS_MAX: usize = 16;

fn backup_ack_required() -> Response {
    api_error(StatusCode::BAD_REQUEST, "backup_ack_required", "backup_ack_required")
}

/// Installs what `req` names among `offered` with `data`, `lang` and `bageo`
/// (the data first, then each language, Bageo last: it closes Bageo), after
/// the backup reminder when it is needed; the first data update that goes
/// through marks the reminder as seen. `program`: this Bageo updates itself.
async fn apply_with<B: std::future::Future<Output = Value>>(
    store: &crate::settings_store::SettingsStore,
    req: &ApplyRequest,
    offered: &[String],
    program: bool,
    data: impl AsyncFn() -> &'static str,
    lang: impl AsyncFn(Ext) -> &'static str,
    bageo: impl FnOnce(String) -> B,
) -> Result<Vec<Value>, Response> {
    let plan = plan_of(&req.items, offered, program);
    if needs_backup_ack(&plan, store.snapshot().update_backup_hint_seen) && !req.backup_ack {
        return Err(backup_ack_required());
    }
    let mut results = Vec::new();
    if let Some(id) = &plan.data {
        let r = data().await;
        if r == "updated" && !store.snapshot().update_backup_hint_seen {
            if let Err(e) = store.apply_patch(&json!({ "update_backup_hint_seen": true })) {
                tracing::warn!("updates: the backup reminder was not marked as seen ({e:#})");
            }
        }
        results.push(json!({ "id": id, "result": r }));
    }
    for (id, e) in &plan.langs {
        results.push(json!({ "id": id, "result": lang(*e).await }));
    }
    if let Some(id) = &plan.bageo {
        results.push(bageo(id.clone()).await);
    }
    results.extend(plan.skipped.iter().map(|id| json!({ "id": id, "result": "skipped" })));
    Ok(results)
}

/// `POST /api/updates/apply {"items":[…],"backup_ack":true}`: installs the
/// data and the language packs named that the last check offers, through the
/// existing downloads, and last Bageo itself where it updates itself (its
/// result says `started` or why not, with the release page); anything else is
/// `skipped`, all of it with nothing offered (no password). 400
/// `backup_ack_required` when Bageo or a data update needs the backup
/// reminder first; 409 `busy` while another apply runs.
async fn apply(State(state): State<CallsState>, headers: HeaderMap, ext: Extensions, Query(q): Query<UpdatesQuery>, body: Bytes) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !pack_update::json_request(&headers) {
        return pack_update::json_required();
    }
    let req = match serde_json::from_slice::<ApplyRequest>(&body) {
        Ok(r) if r.items.len() <= MAX_IDS => r,
        _ => return api_error(StatusCode::BAD_REQUEST, "bad_request", "expected {\"items\": [\"data@…\", \"lang-…\"], \"backup_ack\": true}"),
    };
    let Some(_one) = Held::take(&APPLYING) else {
        return api_error(StatusCode::CONFLICT, "busy", "busy");
    };
    let cached = load(&cache_path(Path::new(&state.settings.calls_data_dir)));
    let (offered, program) = with_view(&state, &ext, q.app.as_deref(), |view, open| (appliable(&cached, view, open), updates_itself(&cached, view)));
    let results = apply_with(
        &state.settings_store,
        &req,
        &offered,
        program,
        async || data_result(pack_update::check_now().await),
        async |e: Ext| lang_result(extras::download_now(e).await),
        |id: String| {
            let state = state.clone();
            async move { crate::update_program::start(&state).await.result_json(&id) }
        },
    )
    .await;
    match results {
        Ok(results) => {
            if results.iter().any(|r| r["result"] == "updated") {
                state.settings_store.snapshot().apply_globals();
            }
            Json(json!({ "ok": true, "results": results })).into_response()
        }
        Err(refused) => refused,
    }
}

#[derive(Deserialize)]
struct DismissRequest {
    #[serde(default)]
    ids: Vec<String>,
}

/// The settings patch that closes `ids`: a downloadable language
/// (`lang-<code>`) goes with the console's language pack offers, anything
/// else to the closed update notices; ids no notice has (not among `offered`,
/// the notices the cache offers now) are left out, and past [DISMISS_MAX]
/// valid ones the rest. Each list keeps at most
/// [crate::settings_store::DISMISSED_UPDATES_MAX] ids, the oldest dropped
/// first. None when nothing changes.
fn dismiss_patch(rt: &RuntimeSettings, ids: &[String], offered: &[String]) -> Option<Value> {
    let (mut packs, mut updates) = (rt.dismissed_pack_prompts.clone(), rt.dismissed_updates.clone());
    for id in ids.iter().filter(|id| crate::settings_store::dismissed_update_id_ok(id) && offered.contains(id)).take(DISMISS_MAX) {
        let list = if is_lang_offer(id) && matches!(job_of(id), Some(Job::Lang(_))) { &mut packs } else { &mut updates };
        if !list.contains(id) {
            list.push(id.clone());
        }
    }
    for list in [&mut packs, &mut updates] {
        let extra = list.len().saturating_sub(crate::settings_store::DISMISSED_UPDATES_MAX);
        list.drain(..extra);
    }
    let mut patch = serde_json::Map::new();
    if packs != rt.dismissed_pack_prompts {
        patch.insert("dismissed_pack_prompts".into(), json!(packs));
    }
    if updates != rt.dismissed_updates {
        patch.insert("dismissed_updates".into(), json!(updates));
    }
    (!patch.is_empty()).then_some(Value::Object(patch))
}

/// `POST /api/updates/dismiss {"ids":[…]}`: these notices stay closed.
async fn dismiss(State(state): State<CallsState>, headers: HeaderMap, ext: Extensions, Query(q): Query<UpdatesQuery>, body: Bytes) -> Response {
    if !token_ok_parts(&state.settings, &headers, q.token.as_deref()) {
        return unauthorized();
    }
    if !pack_update::json_request(&headers) {
        return pack_update::json_required();
    }
    let req = match serde_json::from_slice::<DismissRequest>(&body) {
        Ok(r) if r.ids.len() <= MAX_IDS => r,
        _ => return api_error(StatusCode::BAD_REQUEST, "bad_request", "expected {\"ids\": [\"…\"]}"),
    };
    let cached = load(&cache_path(Path::new(&state.settings.calls_data_dir)));
    let offered = with_view(&state, &ext, q.app.as_deref(), |view, open| appliable(&cached, view, open));
    if let Some(patch) = dismiss_patch(&state.settings_store.snapshot(), &req.ids, &offered) {
        if let Err(e) = state.settings_store.apply_patch(&patch) {
            return api_error(StatusCode::INTERNAL_SERVER_ERROR, "save_failed", format!("{e:#}"));
        }
    }
    Json(json!({ "ok": true })).into_response()
}

pub fn router() -> Router<CallsState> {
    Router::new()
        .route("/api/updates", get(status))
        .route("/api/updates/check", post(check))
        .route("/api/updates/apply", post(apply))
        .route("/api/updates/dismiss", post(dismiss))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_update::tests::{test_key, tmp, Reply, Server};
    use crate::settings_store::{SimLang, SimLangMore};
    use bageo_packs::extras::lang_file_name;
    use sha2::{Digest, Sha256};

    const PROGRAM_LATEST: &str = "/h4lo-void/bageo-call/releases/latest";
    const DATA_INDEX: &str = "/h4lo-void/bageo-packs/releases/latest/download/bageo-pack-index.json";
    const EXTRAS_INDEX: &str = "/h4lo-void/bageo-packs/releases/latest/download/bageo-extras-index.json";
    const DAY: i64 = 24 * 60 * 60;
    const NOW: i64 = 1_797_000_000;

    fn v0() -> Versions {
        update_pack::builtin_versions()
    }

    fn nv() -> Versions {
        update_pack::testing::next_versions()
    }

    fn sha(b: &[u8]) -> String {
        format!("{:x}", Sha256::digest(b))
    }

    /// A data index as a release has it, listing a data pack of `versions`.
    fn data_index(versions: Versions, min_bageo: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "format": bageo_packs::FORMAT, "version": v0().packs, "file": "bageo-pack.json", "bytes": 10,
            "sha256": sha(b"2.4"), "min_bageo": "1.0.0",
            "core_vpk": { "file": "bageo-update.vpk", "bytes": 1000, "sha256": sha(b"vpk"), "versions": versions, "min_bageo": min_bageo },
        }))
        .unwrap()
    }

    /// An extras index listing these languages (code, version).
    fn extras_index(version: u64, langs: &[(&str, u64)]) -> Vec<u8> {
        let langs: Vec<Value> = langs
            .iter()
            .map(|(code, v)| {
                json!({ "code": code, "file": lang_file_name(code), "bytes": 38000, "sha256": sha(code.as_bytes()), "version": v,
                        "min_bageo": "1.0.0", "status": "ai_checked", "level": "console" })
            })
            .collect();
        serde_json::to_vec(&json!({ "format": bageo_packs::extras::EXTRAS_FORMAT, "version": version, "langs": langs, "art": [] })).unwrap()
    }

    /// GitHub with Bageo `latest` as the latest release, the data index and
    /// the extras index (each signed by [Server::start]).
    fn github(latest: &'static str, data: Vec<u8>, langs: Vec<u8>) -> Server {
        Server::start(move |path| match path {
            PROGRAM_LATEST => Reply::Redirect(format!("/h4lo-void/bageo-call/releases/tag/v{latest}")),
            DATA_INDEX => Reply::Body(data.clone()),
            EXTRAS_INDEX => Reply::Body(langs.clone()),
            _ => Reply::NotFound,
        })
    }

    fn sources(s: &Server, trust: &Path) -> Sources {
        Sources { program: Source::local_program(s.port), data: s.source().with_trust(trust.to_path_buf()), linux: None }
    }

    /// One check of `s` into `dir`'s cache at `now`.
    async fn run(s: &Server, dir: &Path, now: i64) -> (Cache, Option<Fail>) {
        let trust = dir.join(crate::update_trust::FILE);
        check_and_keep(sources(s, &trust), cache_path(dir), dir.join("extras"), now, own_place()).await
    }

    /// A place of its own, so tests side by side do not take each other's.
    fn own_place() -> Held {
        Held::take(Box::leak(Box::new(AtomicBool::new(false)))).unwrap()
    }

    /// Settings using Thai for the console, Arabic for notifications, and a
    /// SIM in Japanese (a core language) with Hindi as its second language.
    fn rt_in_use() -> RuntimeSettings {
        let mut rt = RuntimeSettings::from_base(&crate::config::Settings::from_env());
        rt.language = "th".into();
        rt.notify_language = "ar".into();
        rt.sim_languages.insert("1".into(), SimLang { lang: "ja".into(), more: vec![SimLangMore { lang: "hi".into(), region: "in".into() }], ..Default::default() });
        rt
    }

    fn view<'a>(kind: InstallKind, asker: Asker<'a>, rt: &'a RuntimeSettings, installed: &'a dyn Fn(Ext) -> u64) -> View<'a> {
        View { kind, program: Offer::No, asker, rt, in_use: v0(), installed }
    }

    /// The ids, sorted (the languages come in the official list's order).
    fn ids(items: &[Value]) -> Vec<String> {
        let mut v: Vec<String> = items.iter().filter_map(|i| i["id"].as_str().map(str::to_string)).collect();
        v.sort();
        v
    }

    fn by_id<'a>(items: &'a [Value], id: &str) -> &'a Value {
        items.iter().find(|i| i["id"] == id).unwrap_or_else(|| panic!("{id}"))
    }

    fn ext(code: &str) -> Ext {
        Ext::from_code(code).unwrap()
    }

    #[test]
    fn the_kind_of_install_is_told_by_where_bageo_runs() {
        let setup = Path::new(r"C:\Users\A\AppData\Local\Programs\Bageo");
        let base = Install { os: "windows", docker: false, exe: None, setup_dir: Some(setup), uninstaller: true, start_sh: false };
        let win = Path::new(r"c:\users\a\appdata\local\programs\bageo\agent.exe");
        let elsewhere = Path::new(r"D:\bageo\agent.exe");
        let mac = Path::new("/Applications/Bageo.app/Contents/MacOS/agent");
        let linux = Path::new("/opt/bageo-call-2.7.0-linux-x64/agent");
        for (what, i, want) in [
            ("setup", Install { exe: Some(win), ..base }, InstallKind::WindowsSetup),
            ("no uninstaller", Install { exe: Some(win), uninstaller: false, ..base }, InstallKind::Other),
            ("another folder", Install { exe: Some(elsewhere), ..base }, InstallKind::Other),
            ("mac app", Install { os: "macos", exe: Some(mac), ..base }, InstallKind::MacosApp),
            ("mac zip", Install { os: "macos", exe: Some(Path::new("/Users/a/bageo/agent")), ..base }, InstallKind::Other),
            ("linux", Install { os: "linux", exe: Some(linux), start_sh: true, ..base }, InstallKind::Linux),
            ("linux source build", Install { os: "linux", exe: Some(linux), start_sh: false, ..base }, InstallKind::Other),
            ("docker", Install { os: "linux", docker: true, exe: Some(linux), start_sh: true, ..base }, InstallKind::Docker),
            ("no program path", Install { exe: None, ..base }, InstallKind::Other),
        ] {
            assert_eq!(kind_of(&i), want, "{what}");
        }
        assert!(same_windows_dir(Path::new(r"\\?\C:\Users\A\AppData\Local\Programs\Bageo\"), setup));
        assert_eq!(install_kind().code(), install_kind().code());
    }

    /// An hour after a check that came through, ten minutes after one that
    /// did not; a clock gone back checks again.
    #[test]
    fn a_check_is_due_an_hour_later_and_ten_minutes_after_a_failure() {
        let mut c = Cache::default();
        assert!(due(&c, NOW), "never checked");
        c.tried = NOW;
        assert_eq!((RECHECK_AFTER_SECS, RETRY_AFTER_SECS), (60 * 60, 10 * 60));
        for (after, want) in [(0, false), (RETRY_AFTER_SECS, false), (RECHECK_AFTER_SECS - 1, false), (RECHECK_AFTER_SECS, true), (3 * DAY, true), (-1, true)] {
            assert_eq!(due(&c, NOW + after), want, "ok, {after} s later");
        }
        c.failed = true;
        for (after, want) in [(0, false), (RETRY_AFTER_SECS - 1, false), (RETRY_AFTER_SECS, true)] {
            assert_eq!(due(&c, NOW + after), want, "failed, {after} s later");
        }
    }

    /// A check finds a newer Bageo, newer data and the language packs, keeps
    /// them (not the indexes, not any pack), and says when the next is due.
    #[tokio::test]
    async fn a_check_finds_bageo_data_and_the_languages_in_use() {
        let d = tmp();
        let s = github("99.1.0", data_index(nv(), "1.0.0"), extras_index(2026121301, &[("th", 2026121301), ("ar", 2026121302), ("hi", 2026121301), ("it", 2026121301)]));
        let (c, fail) = run(&s, &d.0, NOW).await;
        assert!(fail.is_none(), "{fail:?}");
        assert_eq!((c.tried, c.failed, c.bageo.as_deref()), (NOW, false, Some("99.1.0")));
        assert!(c.checked_at.as_deref().is_some_and(|t| t.starts_with("2026-12-")), "{:?}", c.checked_at);
        assert_eq!(load(&cache_path(&d.0)), c, "kept");
        assert_eq!(s.hits.lock().unwrap().len(), 5, "the redirect, two indexes and their signatures: {:?}", s.hits.lock().unwrap());
        assert!(!d.0.join("extras").exists() && !d.0.join("packs").exists(), "no index or pack written");
        let rt = rt_in_use();
        // Thai downloaded at an older version, Arabic and Hindi not at all; Japanese is built in.
        let installed = |e: Ext| if e == ext("th") { 2026112101 } else { 0 };
        let got = items(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &installed));
        let top = top_version(nv());
        let data_id = format!("data@{top}");
        assert_eq!(ids(&got), ["bageo@99.1.0", data_id.as_str(), "lang-ar", "lang-hi", "lang-th@2026121301"]);
        assert_eq!(got[0], json!({ "id": "bageo@99.1.0", "kind": "bageo", "version": "99.1.0", "action": "link", "url": BAGEO_LATEST_URL }));
        assert_eq!(got[1], json!({ "id": data_id, "kind": "data", "version": top, "action": "update" }));
        assert_eq!(*by_id(&got, "lang-ar"), json!({ "id": "lang-ar", "kind": "lang", "code": "ar", "action": "download", "bytes": 38000 }));
        assert_eq!(*by_id(&got, "lang-th@2026121301"), json!({ "id": "lang-th@2026121301", "kind": "lang", "code": "th", "action": "update", "bytes": 38000 }));
        // The same Thai version: nothing for Thai.
        let same = |e: Ext| if e == ext("th") { 2026121301 } else { 0 };
        assert_eq!(ids(&items_of(&c, &rt, &same)), [data_id.as_str(), "lang-ar", "lang-hi"]);
        // Not due again for an hour.
        let a = answer(&c, &view(InstallKind::Other, Asker::Console, &rt, &installed), true, NOW + RECHECK_AFTER_SECS - 1);
        assert_eq!((a["ok"].as_bool(), a["due"].as_bool(), a["kind"].as_str()), (Some(true), Some(false), Some("other")));
        assert_eq!(answer(&c, &view(InstallKind::Other, Asker::Console, &rt, &installed), true, NOW + RECHECK_AFTER_SECS)["due"], true);
    }

    fn items_of(c: &Cache, rt: &RuntimeSettings, installed: &dyn Fn(Ext) -> u64) -> Vec<Value> {
        items(c, &View { kind: InstallKind::Docker, program: Offer::No, asker: Asker::Console, rt, in_use: v0(), installed })
            .into_iter()
            .filter(|i| i["kind"] != "bageo")
            .collect()
    }

    /// Offline, an error from GitHub (429, 403), a bad or expired signature:
    /// the check is quiet (what was found before stays, nothing is offered
    /// anew), tried again an hour later; a manual check says what it was.
    #[tokio::test]
    async fn a_failed_check_is_quiet_and_tried_again_in_an_hour() {
        let d = tmp();
        let good = github("99.1.0", data_index(nv(), "1.0.0"), extras_index(2026121301, &[("ar", 2026121301)]));
        let (kept, _) = run(&good, &d.0, NOW).await;
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let offline = Server { port, hits: Default::default() };
        let busy = Server::start(|_| Reply::Body(Vec::new()));
        let data = data_index(nv(), "1.0.0");
        let bad_sig = {
            let data = data.clone();
            Server::start_raw(move |path| match path {
                PROGRAM_LATEST => Reply::Redirect("/h4lo-void/bageo-call/releases/tag/v99.1.0".into()),
                DATA_INDEX => Reply::Body(data.clone()),
                p if p.ends_with(".sig2") => Reply::Body(b"not a signature".to_vec()),
                _ => Reply::NotFound,
            })
        };
        let expired = {
            let now = bageo_packs::util::now_secs();
            let stamp = bageo_packs::signing::Stamp { seq: bageo_packs::util::today_version(), issued: now - 91 * 86_400, expires: now - 86_400 };
            let sig = test_key().sign_stamped("bageo-pack-index.json", &data, &stamp);
            let data = data.clone();
            Server::start_raw(move |path| match path {
                PROGRAM_LATEST => Reply::Redirect("/h4lo-void/bageo-call/releases/tag/v99.1.0".into()),
                DATA_INDEX => Reply::Body(data.clone()),
                p if p == format!("{DATA_INDEX}.sig2") => Reply::Body(sig.clone()),
                _ => Reply::NotFound,
            })
        };
        for (what, s, code) in [("offline", &offline, "offline"), ("not a redirect (429/403)", &busy, "offline"), ("bad signature", &bad_sig, "signature"), ("expired", &expired, "stale")] {
            std::fs::write(cache_path(&d.0), serde_json::to_vec(&kept).unwrap()).unwrap();
            let (c, fail) = run(s, &d.0, NOW + DAY).await;
            let fail = fail.unwrap_or_else(|| panic!("{what}"));
            assert_eq!(fail_code(&fail), code, "{what}: {fail:?}");
            assert!(c.failed && c.tried == NOW + DAY, "{what}");
            assert_eq!(c.checked_at, kept.checked_at, "{what}: the last good check stays");
            assert_eq!(c.data, kept.data, "{what}: what was found before stays");
            assert!(!due(&c, NOW + DAY + RETRY_AFTER_SECS - 1) && due(&c, NOW + DAY + RETRY_AFTER_SECS), "{what}");
            let rt = rt_in_use();
            let none = |_: Ext| 0;
            let a = answer(&c, &view(InstallKind::Other, Asker::Console, &rt, &none), true, NOW + DAY);
            assert_eq!(a["ok"], true, "{what}: quiet");
            assert!(a.get("error").is_none(), "{what}");
        }
        // The pieces of a bad signature's check that came through are kept.
        std::fs::write(cache_path(&d.0), b"{not json").unwrap();
        let (c, _) = run(&bad_sig, &d.0, NOW).await;
        assert_eq!((c.bageo.as_deref(), c.data.as_ref()), (Some("99.1.0"), None));
    }

    /// A data pack with no part newer than the one in use (the same, or all
    /// going back), or one needing a newer Bageo, is not offered; Bageo no
    /// newer than this one neither.
    #[test]
    fn nothing_newer_is_offered_as_nothing() {
        let back = Versions { packs: v0().packs - 1, locales: v0().locales - 1, scams: v0().scams - 1, prompts: v0().prompts - 1 };
        let mixed = Versions { packs: v0().packs - 1, locales: v0().locales, scams: v0().scams - 1, prompts: v0().prompts };
        for (what, offered, min) in [("the same", v0(), "1.0.0"), ("older", back, "1.0.0"), ("older or the same", mixed, "1.0.0"), ("needs a newer Bageo", nv(), "99.0.0")] {
            assert!(data_item(&DataSeen { versions: offered, min_bageo: min.into() }, v0()).is_none(), "{what}");
        }
        assert!(data_item(&DataSeen { versions: nv(), min_bageo: "1.0.0".into() }, v0()).is_some());
    }

    /// Any one newer part is offered, even when the others are older; the
    /// notice is known by the newest of the newer parts only.
    #[test]
    fn one_newer_part_is_offered_by_its_own_version() {
        let in_use = Versions { packs: 2026120101, locales: 2026120101, scams: 2026121001, prompts: 2026120101 };
        let offered = Versions { packs: 2026120101, locales: 2026120301, scams: 2026120801, prompts: 2026113001 };
        let item = data_item(&DataSeen { versions: offered, min_bageo: "1.0.0".into() }, in_use).expect("locales are newer");
        assert_eq!(item["version"], 2026120301u64, "not scams 2026120801: that one is older than in use");
        assert_eq!(item["id"], "data@2026120301");
        assert_eq!(top_version(offered), 2026120801);
        for part in 0..4 {
            let mut v = in_use;
            match part {
                0 => v.packs += 1,
                1 => v.locales += 1,
                2 => v.scams += 1,
                _ => v.prompts += 1,
            }
            assert!(data_item(&DataSeen { versions: v, min_bageo: "1.0.0".into() }, in_use).is_some(), "part {part}");
        }
    }

    #[test]
    fn bageo_alone_is_not_offered_when_not_newer() {
        let this = env!("CARGO_PKG_VERSION");
        for latest in [this, "0.1.0", "99.0.0-beta", "99.0", "v99.0.0", "99.0.0/x", ""] {
            assert!(bageo_item(latest, InstallKind::WindowsSetup, Offer::Yes, None).is_none(), "{latest}");
            assert!(bageo_item(latest, InstallKind::Linux, Offer::Yes, Some(latest)).is_none(), "{latest}");
        }
    }

    /// What a newer Bageo takes on each kind of install; the address is made
    /// here from the version alone.
    #[test]
    fn a_newer_bageo_links_to_its_release_or_says_how() {
        let ver = "99.2.3";
        for (kind, action, extra) in [
            (InstallKind::WindowsSetup, "link", json!(BAGEO_LATEST_URL)),
            (InstallKind::MacosApp, "link", json!(BAGEO_LATEST_URL)),
            (InstallKind::Other, "link", json!(BAGEO_LATEST_URL)),
            (InstallKind::Docker, "howto", json!("docker")),
            (InstallKind::Linux, "howto", json!("linux")),
            (
                InstallKind::PhoneStandalone,
                "link",
                json!("https://github.com/h4lo-void/bageo-call/releases/download/v99.2.3/bageo-phone-standalone-99.2.3.zip"),
            ),
        ] {
            let it = bageo_item(ver, kind, Offer::No, Some(ver)).unwrap();
            assert_eq!((it["id"].as_str(), it["action"].as_str()), (Some("bageo@99.2.3"), Some(action)), "{kind:?}");
            let key = if action == "howto" { "howto" } else { "url" };
            assert_eq!(it[key], extra, "{kind:?}");
            assert!(it.get(if action == "howto" { "url" } else { "howto" }).is_none(), "{kind:?}");
            assert!(it.get("reason").is_none(), "{kind:?}");
            // With a program key the Windows setup, the Mac app and the Linux
            // archive (with an archive for this computer) update themselves.
            if !matches!(kind, InstallKind::WindowsSetup | InstallKind::MacosApp | InstallKind::Linux) {
                assert_eq!(bageo_item(ver, kind, Offer::Yes, Some(ver)), Some(it), "{kind:?}");
            }
        }
        let update = Some(json!({ "id": "bageo@99.2.3", "kind": "bageo", "version": "99.2.3", "action": "update" }));
        for kind in [InstallKind::WindowsSetup, InstallKind::MacosApp] {
            assert_eq!(bageo_item(ver, kind, Offer::Yes, None), update, "{kind:?}");
        }
        assert_eq!(bageo_item(ver, InstallKind::Linux, Offer::Yes, Some(ver)), update, "the release has this computer's archive");
    }

    /// The Linux archive: the button only once the release's signed list
    /// names an archive for this computer (its version: the one offered) and
    /// the program folder can be written; else the how-to, saying why when
    /// the folder cannot be written. Kept with the check, and read back.
    #[test]
    fn the_linux_archive_updates_itself_only_with_its_archive_and_a_folder_it_can_write() {
        let ver = "99.2.3";
        let howto = json!({ "id": "bageo@99.2.3", "kind": "bageo", "version": "99.2.3", "action": "howto", "howto": "linux" });
        for (what, program, linux) in [
            ("no archive for this computer", Offer::Yes, None),
            ("the archive of an older release", Offer::Yes, Some("99.2.2")),
            ("no program key", Offer::No, Some(ver)),
            ("no archive, read-only folder", Offer::NotWritable, None),
        ] {
            assert_eq!(bageo_item(ver, InstallKind::Linux, program, linux), Some(howto.clone()), "{what}");
        }
        let mut why = howto.clone();
        why["reason"] = json!("not_writable");
        assert_eq!(bageo_item(ver, InstallKind::Linux, Offer::NotWritable, Some(ver)), Some(why), "no button, and why");
        // From the cache: only the `update` notice makes an apply update Bageo.
        let rt = RuntimeSettings::from_base(&crate::config::Settings::from_env());
        let none = |_: Ext| 0;
        let mut c = Cache { bageo: Some(ver.into()), ..Cache::default() };
        let linux = |program| View { kind: InstallKind::Linux, program, asker: Asker::Console, rt: &rt, in_use: v0(), installed: &none };
        assert!(!updates_itself(&c, &linux(Offer::Yes)), "no archive known");
        c.linux = Some(ver.into());
        assert!(updates_itself(&c, &linux(Offer::Yes)));
        assert!(!updates_itself(&c, &linux(Offer::NotWritable)));
        let p = plan_of(&["bageo@99.2.3".to_string()], &appliable(&c, &linux(Offer::NotWritable), true), updates_itself(&c, &linux(Offer::NotWritable)));
        assert_eq!((p.bageo, p.skipped), (None, vec!["bageo@99.2.3".to_string()]), "a how-to is never installed");
        let d = tmp();
        save(&cache_path(&d.0), &c);
        assert_eq!(load(&cache_path(&d.0)).linux.as_deref(), Some(ver));
        assert_eq!(serde_json::from_str::<Cache>(r#"{"tried":1,"bageo":"99.2.3"}"#).unwrap().linux, None, "a cache from before reads");
    }

    /// The answer says how the last update of Bageo itself ended without its
    /// version, once nothing is under way; the page waiting for it says so.
    #[test]
    fn the_answer_says_why_the_last_update_of_bageo_ended() {
        let d = tmp();
        let updates = d.0.join(crate::update_program::UPDATES_DIR);
        std::fs::create_dir_all(&updates).unwrap();
        let body = || with_program_ended(json!({ "items": [] }), &d.0);
        assert_eq!(body(), json!({ "items": [] }), "nothing ended");
        std::fs::write(updates.join("ended.json"), r#"{"to":"99.2.3","result":"busy_call"}"#).unwrap();
        assert_eq!(body()["program_ended"], json!({ "to": "99.2.3", "result": "busy_call" }));
        std::fs::write(updates.join(crate::update_program::PENDING_FILE), "{}").unwrap();
        assert_eq!(body().get("program_ended"), None, "an update under way");
    }

    /// A check on the Linux archive keeps whether the release names one for
    /// this computer; one that cannot be read keeps what was found before.
    #[test]
    fn a_check_keeps_the_linux_archive_it_found() {
        let found = |linux| Found { bageo: Ok("99.2.3".into()), data: Ok(None), langs: Err(Fail::UpToDate), linux };
        let (c, fail) = merge(Cache::default(), found(Some(Ok(Some("99.2.3".into())))), NOW);
        assert!(fail.is_none());
        assert_eq!(c.linux.as_deref(), Some("99.2.3"));
        let (c, fail) = merge(c, found(Some(Err("offline".into()))), NOW);
        assert!(fail.is_none(), "only the button depends on it");
        assert_eq!(c.linux.as_deref(), Some("99.2.3"), "kept");
        let (c, _) = merge(c, found(Some(Ok(None))), NOW);
        assert_eq!(c.linux, None);
        let (c, _) = merge(Cache { linux: Some("1.0.0".into()), ..c }, found(None), NOW);
        assert_eq!(c.linux, None, "not the Linux archive");
    }

    /// The phone app on a computer's Bageo gets the phone module (when its
    /// own version is older and reads as x.y.z) and the language packs, never
    /// Bageo or the data; the standalone app is its own Bageo's console.
    #[test]
    fn the_phone_app_on_a_computer_gets_only_the_phone_module_and_languages() {
        let c = Cache {
            bageo: Some("99.1.0".into()),
            data: Some(DataSeen { versions: nv(), min_bageo: "1.0.0".into() }),
            langs: vec![LangSeen { code: "th".into(), version: 2026121301, bytes: 38000, min_bageo: "1.0.0".into() }],
            ..Default::default()
        };
        let rt = rt_in_use();
        let none = |_: Ext| 0;
        for (app, want) in [
            (Some("2.6.2"), vec!["lang-th", "phone@99.1.0"]),
            (Some(" 2.6.2 "), vec!["lang-th", "phone@99.1.0"]),
            (Some("99.1.0"), vec!["lang-th"]),
            (Some("100.0.0"), vec!["lang-th"]),
            (Some("2.6"), vec!["lang-th"]),
            (Some("2.6.2-beta"), vec!["lang-th"]),
            (Some("x"), vec!["lang-th"]),
            (None, vec!["lang-th"]),
        ] {
            let got = items(&c, &view(InstallKind::Linux, Asker::PhoneApp(app), &rt, &none));
            assert_eq!(ids(&got), want, "{app:?}");
            if let Some(p) = got.iter().find(|i| i["kind"] == "phone") {
                assert_eq!(p["url"], "https://github.com/h4lo-void/bageo-call/releases/download/v99.1.0/bageo-phone-module-99.1.0.zip");
            }
        }
        assert_eq!(asker_of(InstallKind::WindowsSetup, true, None), Asker::PhoneApp(None));
        assert_eq!(asker_of(InstallKind::WindowsSetup, false, Some("2.6.2")), Asker::PhoneApp(Some("2.6.2")));
        assert_eq!(asker_of(InstallKind::WindowsSetup, false, None), Asker::Console);
        assert_eq!(asker_of(InstallKind::PhoneStandalone, true, Some("2.6.2")), Asker::Console);
        let own = items(&c, &view(InstallKind::PhoneStandalone, asker_of(InstallKind::PhoneStandalone, true, Some("2.6.2")), &rt, &none));
        let data_id = format!("data@{}", top_version(nv()));
        assert_eq!(ids(&own), ["bageo@99.1.0", data_id.as_str(), "lang-th"]);
        assert_eq!(own[0]["url"], "https://github.com/h4lo-void/bageo-call/releases/download/v99.1.0/bageo-phone-standalone-99.1.0.zip");
    }

    /// No console password yet (outside the phone app): nothing offered and
    /// nothing due; with the check turned off nothing is due either.
    #[test]
    fn no_password_or_the_check_off_asks_nothing() {
        let c = Cache { bageo: Some("99.1.0".into()), ..Default::default() };
        let mut rt = rt_in_use();
        let none = |_: Ext| 0;
        let a = answer(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), false, NOW);
        assert_eq!(a, json!({ "ok": true, "checked_at": null, "due": false, "kind": "windows_setup", "items": [] }));
        assert_eq!(answer(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), true, NOW)["due"], true);
        rt.update_check = false;
        let a = answer(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), true, NOW);
        assert_eq!((a["due"].as_bool(), a["items"].as_array().map(Vec::len)), (Some(false), Some(0)), "what an earlier check found stays hidden");
        let by_hand = answer_with(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), true, NOW, true);
        assert_eq!((by_hand["due"].as_bool(), by_hand["items"].as_array().map(Vec::len)), (Some(false), Some(1)), "a check by hand shows what it found");
    }

    /// With the check off, opening the console (`GET`) and the automatic
    /// `check` show no notice at all, even when an earlier check kept some.
    #[tokio::test]
    async fn the_check_off_shows_no_notice_on_its_own() {
        let d = tmp();
        let mut state = crate::calls_http::tests::quick_state(&d.0);
        state.settings.calls_ui_token = "updates-secret".into();
        state.settings_store.apply_patch(&json!({ "update_check": false })).unwrap();
        let cached = Cache {
            bageo: Some("99.1.0".into()),
            data: Some(DataSeen { versions: nv(), min_bageo: "1.0.0".into() }),
            langs: vec![LangSeen { code: "th".into(), version: 2026121301, bytes: 1, min_bageo: "1.0.0".into() }],
            ..Default::default()
        };
        save(&cache_path(Path::new(&state.settings.calls_data_dir)), &cached);
        let q = || Query(UpdatesQuery { token: Some("updates-secret".into()), app: None });
        let r = status(State(state.clone()), HeaderMap::new(), Extensions::new(), q()).await;
        let got: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r).await).unwrap();
        assert_eq!((got["due"].as_bool(), got["items"].as_array().map(Vec::len)), (Some(false), Some(0)), "{got}");
        let mut headers = HeaderMap::new();
        headers.insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        for body in [Bytes::new(), Bytes::from_static(b"{}"), Bytes::from_static(br#"{"manual":false}"#)] {
            let r = check(State(state.clone()), headers.clone(), Extensions::new(), q(), body).await;
            let got: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r).await).unwrap();
            assert_eq!((got["due"].as_bool(), got["items"].as_array().map(Vec::len)), (Some(false), Some(0)), "{got}");
        }
    }

    /// Only the extra languages in use are offered, each by the pack the
    /// index lists for this Bageo: core languages (Japanese) need none.
    #[test]
    fn only_extra_languages_in_use_are_offered() {
        let seen = |code: &str, min: &str| LangSeen { code: code.into(), version: 2026121301, bytes: 30000, min_bageo: min.into() };
        let langs = [seen("th", "1.0.0"), seen("ar", "99.0.0"), seen("hi", "1.0.0"), seen("vi", "1.0.0"), seen("ja", "1.0.0")];
        let none = |_: Ext| 0;
        let rt = rt_in_use();
        assert_eq!(ids(&lang_items(&langs, &rt, &none)), ["lang-hi", "lang-th"], "Arabic needs a newer Bageo, Vietnamese is not in use");
        let mut fresh = RuntimeSettings::from_base(&crate::config::Settings::from_env());
        fresh.language = "ja".into();
        fresh.notify_language = "en".into();
        assert!(lang_items(&langs, &fresh, &none).is_empty());
    }

    /// Closed notices stay closed: `lang-<code>` with the console's language
    /// pack offers, the rest in their own list; a newer version shows again.
    #[test]
    fn closed_notices_stay_closed_until_a_newer_one() {
        let c = Cache {
            bageo: Some("99.1.0".into()),
            data: Some(DataSeen { versions: nv(), min_bageo: "1.0.0".into() }),
            langs: vec![
                LangSeen { code: "th".into(), version: 2026121301, bytes: 1, min_bageo: "1.0.0".into() },
                LangSeen { code: "ar".into(), version: 2026121301, bytes: 1, min_bageo: "1.0.0".into() },
            ],
            ..Default::default()
        };
        let mut rt = rt_in_use();
        let installed = |e: Ext| if e == ext("th") { 2026112101 } else { 0 };
        let top = top_version(nv());
        let shown = |rt: &RuntimeSettings, c: &Cache| ids(&items(c, &view(InstallKind::WindowsSetup, Asker::Console, rt, &installed)));
        assert_eq!(shown(&rt, &c), ["bageo@99.1.0", format!("data@{top}").as_str(), "lang-ar", "lang-th@2026121301"]);
        rt.dismissed_updates = vec!["bageo@99.1.0".into(), format!("data@{top}"), "lang-th@2026121301".into()];
        assert_eq!(shown(&rt, &c), ["lang-ar"]);
        // A language pack offer is closed with the console's own offers; a newer pack is not.
        rt.dismissed_updates.pop();
        rt.dismissed_pack_prompts = vec!["lang-ar".into(), "lang-th@2026121301".into()];
        assert_eq!(shown(&rt, &c), ["lang-th@2026121301"]);
        rt.dismissed_updates.push("lang-th@2026121301".into());
        assert!(shown(&rt, &c).is_empty());
        let newer = Cache { bageo: Some("99.1.1".into()), ..c.clone() };
        assert_eq!(shown(&rt, &newer), ["bageo@99.1.1"]);
        assert!(is_lang_offer("lang-ar") && !is_lang_offer("lang-ar@2026121301") && !is_lang_offer("data@1"));
    }

    #[test]
    fn only_data_and_extra_language_packs_are_applied() {
        for (id, want) in [
            ("data@2026121301", Some(Job::Data)),
            ("lang-it@2026121301", Some(Job::Lang(ext("it")))),
            ("lang-ar", Some(Job::Lang(ext("ar")))),
            ("lang-th@2026121302", Some(Job::Lang(ext("th")))),
            ("lang-hi", Some(Job::Lang(ext("hi")))),
            ("lang-ja", None),
            ("lang-en@2026121301", None),
            ("bageo@2.7.0", Some(Job::Bageo)),
            ("bageo@2.7", None),
            ("bageo@2.7.0-beta", None),
            ("phone@2.7.0", None),
            ("lang-th@x", None),
            ("lang-th@", None),
            ("data@", None),
            ("DATA@2026121301", None),
            ("lang-हि", None),
            ("lang-ar@٢٠٢٦١٢١٣٠١", None),
            ("", None),
        ] {
            assert!(job_of(id) == want, "{id}");
        }
        let asked = ["bageo@2.7.0", "lang-th@2026121302", "data@2026121301", "lang-ar", "data@2026121302", "lang-th", "bageo@2.7.1", "x"].map(String::from);
        let p = plan_of(&asked, &asked, false);
        assert_eq!(p.data.as_deref(), Some("data@2026121301"));
        assert_eq!(p.langs.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), ["lang-th@2026121302", "lang-ar"]);
        assert_eq!(p.bageo, None, "Bageo does not update itself here");
        assert_eq!(p.skipped, ["bageo@2.7.0", "data@2026121302", "lang-th", "bageo@2.7.1", "x"]);
        assert!(needs_backup_ack(&p, false) && !needs_backup_ack(&p, true));
        let langs = ["lang-ar".to_string(), "lang-th@2026121302".to_string()];
        assert!(!needs_backup_ack(&plan_of(&langs, &langs, true), false), "language packs alone never");
        // Where it updates itself: Bageo once, and always after the backup reminder.
        let p = plan_of(&asked, &asked, true);
        assert_eq!(p.bageo.as_deref(), Some("bageo@2.7.0"));
        assert_eq!(p.skipped, ["data@2026121302", "lang-th", "bageo@2.7.1", "x"]);
        let one = ["bageo@2.7.0".to_string()];
        assert!(needs_backup_ack(&plan_of(&one, &one, true), true), "every time");
        // A Bageo the check does not offer is skipped, even where it updates itself.
        let p = plan_of(&one, &["bageo@2.6.9".to_string()], true);
        assert_eq!((p.bageo, p.skipped), (None, one.to_vec()));
        assert_eq!(data_result(pack_update::Outcome::Updated(1)), "updated");
        assert_eq!((data_result(pack_update::Outcome::UpToDate), data_result(pack_update::Outcome::Offline)), ("skipped", "failed"));
        assert_eq!(data_result(pack_update::Outcome::Busy), "busy");
        assert_eq!(lang_result(extras::Outcome::Installed), "updated");
        assert_eq!((lang_result(extras::Outcome::UpToDate), lang_result(extras::Outcome::Offline)), ("skipped", "failed"));
        assert_eq!(lang_result(extras::Outcome::Busy), "busy");
    }

    /// Only what the last check offers is applied: an id it does not offer
    /// (another version, a language not in use, a core language) is skipped.
    #[test]
    fn only_what_the_check_offers_is_applied() {
        let offered = ["data@2026121301", "lang-ar", "lang-th@2026121302"].map(String::from);
        let asked = ["data@2026121399", "lang-ar", "lang-th@2026121309", "lang-th@2026121302", "lang-it", "lang-en", "lang-ja"].map(String::from);
        let p = plan_of(&asked, &offered, true);
        assert_eq!(p.data, None);
        assert_eq!(p.langs, [("lang-ar".to_string(), ext("ar")), ("lang-th@2026121302".to_string(), ext("th"))]);
        assert_eq!(p.skipped, ["data@2026121399", "lang-th@2026121309", "lang-it", "lang-en", "lang-ja"]);
        // A core language never reads as a job, offered or not.
        let core = ["lang-en".to_string()];
        assert!(plan_of(&core, &core, true).langs.is_empty());
        assert!(plan_of(&asked, &[], true).langs.is_empty() && plan_of(&asked, &[], true).skipped.len() == asked.len());
    }

    /// With nothing offered (no password) an apply has nothing to install;
    /// otherwise every offer counts, closed ones too, also with the check off
    /// (what a check by hand found).
    #[test]
    fn an_apply_follows_the_check() {
        let c = Cache {
            bageo: Some("99.1.0".into()),
            data: Some(DataSeen { versions: nv(), min_bageo: "1.0.0".into() }),
            langs: vec![
                LangSeen { code: "th".into(), version: 2026121301, bytes: 1, min_bageo: "1.0.0".into() },
                LangSeen { code: "ar".into(), version: 2026121301, bytes: 1, min_bageo: "1.0.0".into() },
            ],
            ..Default::default()
        };
        let mut rt = rt_in_use();
        rt.dismissed_pack_prompts = vec!["lang-ar".into()];
        let none = |_: Ext| 0;
        let data_id = format!("data@{}", top_version(nv()));
        let mut got = appliable(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), true);
        got.sort();
        assert_eq!(got, ["bageo@99.1.0", data_id.as_str(), "lang-ar", "lang-th"]);
        assert!(appliable(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), false).is_empty(), "no password");
        let phone = appliable(&c, &view(InstallKind::Linux, Asker::PhoneApp(Some("99.1.0")), &rt, &none), true);
        assert!(!phone.contains(&data_id), "the phone app is not offered the data");
        rt.update_check = false;
        let mut by_hand = appliable(&c, &view(InstallKind::WindowsSetup, Asker::Console, &rt, &none), true);
        by_hand.sort();
        assert_eq!(by_hand, got, "check off: what a check by hand found can still be installed");
    }

    /// While an apply runs another one is told `busy` (409); with nothing
    /// offered every item is skipped and nothing is downloaded.
    #[tokio::test]
    async fn one_apply_at_a_time_and_none_while_the_check_is_off() {
        let d = tmp();
        let mut state = crate::calls_http::tests::quick_state(&d.0);
        state.settings.calls_ui_token = "updates-secret".into();
        let q = || Query(UpdatesQuery { token: Some("updates-secret".into()), app: None });
        let mut headers = HeaderMap::new();
        headers.insert(axum::http::header::CONTENT_TYPE, "application/json".parse().unwrap());
        let body = || Bytes::from_static(br#"{"items":["lang-ar","lang-th@2026121301","data@2026121301","lang-en"],"backup_ack":true}"#);
        let held = Held::take(&APPLYING).expect("free");
        let r = apply(State(state.clone()), headers.clone(), Extensions::new(), q(), body()).await;
        assert_eq!(r.status(), StatusCode::CONFLICT);
        let got: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r).await).unwrap();
        assert_eq!((got["ok"].as_bool(), got["error"].as_str()), (Some(false), Some("busy")));
        assert!(Held::take(&APPLYING).is_none() && APPLYING.load(Ordering::SeqCst), "a refused apply leaves the place held");
        drop(held);
        state.settings_store.apply_patch(&json!({ "update_check": false })).unwrap();
        let r = apply(State(state.clone()), headers, Extensions::new(), q(), body()).await;
        assert_eq!(r.status(), StatusCode::OK);
        let got: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r).await).unwrap();
        let results = got["results"].as_array().unwrap();
        assert_eq!(results.len(), 4);
        assert!(results.iter().all(|r| r["result"] == "skipped"), "{got}");
        assert!(Held::take(&APPLYING).is_some(), "the place is free again");
        assert!(!d.0.join("packs").exists() && !d.0.join("extras").exists(), "nothing downloaded");
    }

    /// A check the page stops waiting for still holds its place until it
    /// ends: no second check runs beside it.
    #[tokio::test]
    async fn a_check_holds_its_place_after_the_page_stops_waiting() {
        static PLACE: AtomicBool = AtomicBool::new(false);
        let d = tmp();
        let (data, langs) = (data_index(nv(), "1.0.0"), extras_index(2026121301, &[("ar", 2026121301)]));
        let s = Server::start(move |path| match path {
            PROGRAM_LATEST => {
                std::thread::sleep(Duration::from_millis(300));
                Reply::Redirect("/h4lo-void/bageo-call/releases/tag/v99.1.0".into())
            }
            DATA_INDEX => Reply::Body(data.clone()),
            EXTRAS_INDEX => Reply::Body(langs.clone()),
            _ => Reply::NotFound,
        });
        let trust = d.0.join(crate::update_trust::FILE);
        let one = Held::take(&PLACE).expect("free");
        let page = check_and_keep(sources(&s, &trust), cache_path(&d.0), d.0.join("extras"), NOW, one);
        assert!(tokio::time::timeout(Duration::from_millis(50), page).await.is_err(), "the page stopped waiting");
        assert!(Held::take(&PLACE).is_none(), "the check still holds its place");
        assert!(PLACE.load(Ordering::SeqCst), "and asking for it did not free it");
        for _ in 0..200 {
            if !PLACE.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(Held::take(&PLACE).is_some(), "free once the check ended");
        assert_eq!(load(&cache_path(&d.0)).bageo.as_deref(), Some("99.1.0"), "and it was kept");
    }

    /// The first data update needs `backup_ack`; refused, nothing runs. With
    /// it, the data goes first, then each language, Bageo is skipped, and the
    /// reminder counts as seen once the data went through. Language packs
    /// alone need no `backup_ack`.
    #[tokio::test]
    async fn a_data_update_needs_the_backup_reminder_once() {
        let d = tmp();
        let state = crate::calls_http::tests::quick_state(&d.0);
        let store = &state.settings_store;
        let ran = std::sync::Mutex::new(Vec::<String>::new());
        let data = async || {
            ran.lock().unwrap().push("data".into());
            "updated"
        };
        let lang = async |e: Ext| {
            ran.lock().unwrap().push(e.code().into());
            if e == ext("ar") { "failed" } else { "updated" }
        };
        let bageo = |id: String| {
            ran.lock().unwrap().push("bageo".into());
            std::future::ready(json!({ "id": id, "result": "started" }))
        };
        let req = |items: &[&str], backup_ack: bool| ApplyRequest { items: items.iter().map(|s| s.to_string()).collect(), backup_ack };
        let offered = ["bageo@99.1.0", "data@2026121301", "data@2026121302", "lang-ar", "lang-hi", "lang-th@2026121302"].map(String::from);
        assert!(!store.snapshot().update_backup_hint_seen);
        // Without backup_ack: 400 backup_ack_required, nothing ran.
        let Err(r) = apply_with(store, &req(&["lang-th@2026121302", "data@2026121301"], false), &offered, false, &data, &lang, &bageo).await else { panic!("refused") };
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        let body: Value = serde_json::from_str(&crate::calls_http::tests::body_text(r).await).unwrap();
        assert_eq!((body["ok"].as_bool(), body["error"].as_str()), (Some(false), Some("backup_ack_required")));
        assert!(ran.lock().unwrap().is_empty());
        // Language packs alone: no backup_ack needed.
        let got = apply_with(store, &req(&["lang-ar", "lang-th@2026121302"], false), &offered, true, &data, &lang, &bageo).await.ok().unwrap();
        assert_eq!(got, vec![json!({ "id": "lang-ar", "result": "failed" }), json!({ "id": "lang-th@2026121302", "result": "updated" })]);
        assert!(!store.snapshot().update_backup_hint_seen, "no data went through");
        // With backup_ack: data first, then the language, Bageo skipped where it does not update itself.
        ran.lock().unwrap().clear();
        let got = apply_with(store, &req(&["bageo@99.1.0", "lang-hi", "data@2026121301"], true), &offered, false, &data, &lang, &bageo).await.ok().unwrap();
        assert_eq!(*ran.lock().unwrap(), ["data", "hi"]);
        assert_eq!(
            got,
            vec![json!({ "id": "data@2026121301", "result": "updated" }), json!({ "id": "lang-hi", "result": "updated" }), json!({ "id": "bageo@99.1.0", "result": "skipped" })]
        );
        assert!(store.snapshot().update_backup_hint_seen);
        // From then on a data update needs no backup_ack.
        assert!(apply_with(store, &req(&["data@2026121302"], false), &offered, false, &data, &lang, &bageo).await.is_ok());
        // Where Bageo updates itself it needs backup_ack every time, and goes last.
        ran.lock().unwrap().clear();
        let Err(r) = apply_with(store, &req(&["bageo@99.1.0"], false), &offered, true, &data, &lang, &bageo).await else { panic!("refused") };
        assert_eq!(r.status(), StatusCode::BAD_REQUEST);
        assert!(ran.lock().unwrap().is_empty());
        let got = apply_with(store, &req(&["bageo@99.1.0", "lang-hi", "data@2026121301"], true), &offered, true, &data, &lang, &bageo).await.ok().unwrap();
        assert_eq!(*ran.lock().unwrap(), ["data", "hi", "bageo"]);
        assert_eq!(got[2], json!({ "id": "bageo@99.1.0", "result": "started" }));
        // One the check does not offer is skipped and nothing starts.
        ran.lock().unwrap().clear();
        let got = apply_with(store, &req(&["bageo@99.2.0"], true), &offered, true, &data, &lang, &bageo).await.ok().unwrap();
        assert_eq!(got, vec![json!({ "id": "bageo@99.2.0", "result": "skipped" })]);
        assert!(ran.lock().unwrap().is_empty());
    }

    /// Closing: `lang-<code>` joins the console's language pack offers,
    /// everything else the closed update notices; ids that do not read are
    /// left out, and the notices stay away from then on.
    #[test]
    fn dismissing_splits_the_ids_and_keeps_them() {
        let d = tmp();
        let state = crate::calls_http::tests::quick_state(&d.0);
        let store = &state.settings_store;
        store.apply_patch(&json!({ "dismissed_pack_prompts": ["lang-it"] })).unwrap();
        let ids = ["lang-ar", "lang-th@2026121301", "bageo@99.1.0", "data@2026121301", "phone@99.1.0", "lang-ar", "Lang-ar", "lang-ar@٢٠٢٦", "x y"].map(String::from);
        let patch = dismiss_patch(&store.snapshot(), &ids, &ids).unwrap();
        let rt = store.apply_patch(&patch).unwrap();
        assert_eq!(rt.dismissed_pack_prompts, ["lang-it", "lang-ar"]);
        assert_eq!(rt.dismissed_updates, ["lang-th@2026121301", "bageo@99.1.0", "data@2026121301", "phone@99.1.0"]);
        assert!(dismiss_patch(&rt, &ids, &ids).is_none(), "nothing new");
        let c = Cache {
            bageo: Some("99.1.0".into()),
            data: Some(DataSeen { versions: nv(), min_bageo: "1.0.0".into() }),
            langs: vec![LangSeen { code: "ar".into(), version: 2026121301, bytes: 1, min_bageo: "1.0.0".into() }],
            ..Default::default()
        };
        let none = |_: Ext| 0;
        let mut rt = (*rt).clone();
        rt.notify_language = "ar".into();
        let top = format!("data@{}", top_version(nv()));
        assert_eq!(ids_shown(&c, &rt, &none), [top.as_str()], "the data's own id was not closed");
        rt.dismissed_updates.push(top);
        assert!(ids_shown(&c, &rt, &none).is_empty());
    }

    /// Only ids a notice has are closed (an extra language such as Arabic or
    /// Thai, not a core one such as English), at most 16 in one request: the
    /// notices closed before stay.
    #[test]
    fn dismissing_takes_only_notice_ids_and_a_few_at_a_time() {
        let mut rt = rt_in_use();
        rt.dismissed_updates = vec!["bageo@99.0.0".into(), "data@2026120101".into()];
        let ids = ["lang-ar", "lang-th@2026121301", "lang-en", "lang-en@2026121301", "lang-ja", "anything", "bageo@99.1", "data@x", "phone@2.7.0"].map(String::from);
        let patch = dismiss_patch(&rt, &ids, &ids).unwrap();
        assert_eq!(patch["dismissed_pack_prompts"], json!(["lang-ar"]));
        assert_eq!(patch["dismissed_updates"], json!(["bageo@99.0.0", "data@2026120101", "lang-th@2026121301", "phone@2.7.0"]));
        let bad: Vec<String> = ["lang-en", "x", "lang-th@"].map(String::from).to_vec();
        assert!(dismiss_patch(&rt, &bad, &bad).is_none(), "nothing valid, nothing changes");
        let many: Vec<String> = (0..64).map(|i| format!("data@20261213{i:02}")).collect();
        let patch = dismiss_patch(&rt, &many, &many).unwrap();
        let kept = patch["dismissed_updates"].as_array().unwrap();
        assert_eq!(kept.len(), 2 + DISMISS_MAX);
        assert_eq!((kept[0].as_str(), kept[1].as_str()), (Some("bageo@99.0.0"), Some("data@2026120101")), "the ones closed before stay");
        assert_eq!(kept[2 + DISMISS_MAX - 1], "data@2026121315");
    }

    /// An id no notice has now is not kept, however well formed; the lists
    /// stay within the limit, the oldest ids dropped first.
    #[test]
    fn dismissing_ignores_ids_that_are_not_offered_and_caps_the_lists() {
        let max = crate::settings_store::DISMISSED_UPDATES_MAX;
        let mut rt = rt_in_use();
        rt.dismissed_updates = vec!["bageo@99.0.0".into()];
        let asked = ["data@2026121301", "bageo@99.1.0", "lang-ar", "lang-th@2026121301"].map(String::from);
        let offered = ["bageo@99.1.0".to_string()];
        let patch = dismiss_patch(&rt, &asked, &offered).unwrap();
        assert_eq!(patch["dismissed_updates"], json!(["bageo@99.0.0", "bageo@99.1.0"]));
        assert!(patch.get("dismissed_pack_prompts").is_none());
        assert!(dismiss_patch(&rt, &asked, &[]).is_none(), "nothing is offered: nothing is kept");

        let old = |i: usize| format!("data@20260101{i:02}");
        rt.dismissed_updates = (0..max).map(old).collect();
        let new = ["bageo@99.1.0".to_string()];
        let patch = dismiss_patch(&rt, &new, &new).unwrap();
        let kept = patch["dismissed_updates"].as_array().unwrap();
        assert_eq!(kept.len(), max);
        assert_eq!((kept[0].as_str(), kept[max - 1].as_str()), (Some(old(1).as_str()), Some("bageo@99.1.0")), "the oldest is dropped");

        rt.dismissed_updates = Vec::new();
        rt.dismissed_pack_prompts = (0..max + 5).map(|i| format!("lang-{i}")).collect();
        let more = ["lang-ar".to_string()];
        let patch = dismiss_patch(&rt, &more, &more).unwrap();
        let packs = patch["dismissed_pack_prompts"].as_array().unwrap();
        assert_eq!((packs.len(), packs[max - 1].as_str()), (max, Some("lang-ar")));
    }

    fn ids_shown(c: &Cache, rt: &RuntimeSettings, installed: &dyn Fn(Ext) -> u64) -> Vec<String> {
        ids(&items(c, &View { kind: InstallKind::WindowsSetup, program: Offer::No, asker: Asker::Console, rt, in_use: v0(), installed }))
    }

    #[tokio::test]
    async fn the_routes_need_the_password_and_json() {
        let d = tmp();
        let mut state = crate::calls_http::tests::quick_state(&d.0);
        state.settings.calls_ui_token = "updates-secret".into();
        let q = || Query(UpdatesQuery { token: None, app: None });
        let r = status(State(state.clone()), HeaderMap::new(), Extensions::new(), q()).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        let r = check(State(state.clone()), HeaderMap::new(), Extensions::new(), q(), Bytes::from_static(b"{}")).await;
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        assert!(!cache_path(&d.0).exists(), "nothing was checked");
    }
}
