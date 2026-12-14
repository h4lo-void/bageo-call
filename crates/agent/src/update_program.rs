// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Updating Bageo itself with one press: the Windows setup install and
//! `Bageo.app` on a Mac ([mac]), only when the owner asks
//! (`POST /api/updates/apply`, [crate::updates]). Any other install is
//! [Outcome::Unsupported] and keeps the link to the release.
//!
//! The rules, each with its test below:
//! - Before anything is asked: a Windows setup install, a console password,
//!   no call going on (one Bageo handles, a phone reporting one, a call-back
//!   or errand dialing) and none scheduled within [DIAL_SOON], no other
//!   program update running or just started. Otherwise the answer says why;
//!   nothing is queued or tried again.
//! - Only what Bageo's own key signed: the latest release's
//!   [SUMS_NAME] and its `.sig2` ([bageo_packs::signing::verify_program_file])
//!   with one of [pack_update::PROGRAM_KEYS], less revoked keys. No key in
//!   the program, no signature, a wrong one: [Outcome::Unsigned], the setup
//!   is never asked for. An expired signature: [Outcome::Stale]. A release
//!   number lower than one this Bageo used ([crate::update_trust::PROGRAM]):
//!   refused. The version comes only from the signed list (its one
//!   `bageo-call-<x.y.z>-windows-x64-setup.exe`), must be the release number
//!   the signature carries, and must be newer than this Bageo.
//! - The setup comes from the same release, through the same hosts and
//!   redirects as every download ([pack_update::open]), at most
//!   [MAX_SETUP_BYTES] (and three times its size free on the disk), within
//!   [DOWNLOAD_TIMEOUT], into `{data}/updates/incoming-<ver>.exe.part`,
//!   hashed as it comes in; a wrong size or checksum, a cut connection or a
//!   stop leaves nothing behind. Only a whole, matching file is renamed to
//!   `incoming-<ver>.exe`.
//! - Then the program files next to Bageo are copied to `{app}\rollback\`
//!   (the status app puts them back when the new version does not come up),
//!   `{data}/updates/pending.json` says what is being installed, and the setup
//!   starts on its own ([SETUP_ARGS]). Bageo closes itself, as VS Code does:
//!   [CLOSING_FILE] tells the status app to let it close and to close too,
//!   and a moment later ([CLOSE_AFTER], so the answer reaches the page) a
//!   last look for calls decides: none, and the server stops at once and the
//!   program ends ([closed]); a call that began in that moment keeps Bageo
//!   and the status app running ([close_or_stay]). The
//!   setup closes nothing: it waits for both to be gone (at most two minutes,
//!   else it stops with nothing replaced and the reason in its log,
//!   desktop/installer/bageo.iss), replaces the program files (the data
//!   folder is not part of it) and starts the status app with
//!   `--after-update`, which checks the version. A setup that does not get
//!   to the end (any exit code but 0) starts the status app again too, which
//!   then offers to roll back while `pending.json` is there.
//! - At start-up ([clear_at_start]) unfinished downloads and setups go;
//!   `pending.json` goes once this Bageo is the version it named.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use bageo_packs::signing::{self, SigError, SIG2_SUFFIX};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::calls_http::CallsState;
use crate::pack_update::{self, Fail, Source, BAGEO_LATEST_URL};
use crate::update_trust::{self, PROGRAM};
use crate::updates::InstallKind;

#[path = "update_program_mac.rs"]
mod mac;

/// The checksum list of Bageo's release, signed in `<it>.sig2`.
pub(crate) const SUMS_NAME: &str = "SHA256SUMS.txt";
/// A larger checksum list is refused (a release lists about ten files).
const MAX_SUMS_BYTES: u64 = 8 * 1024;
/// The largest setup taken. An assumption: the 2.6 setup is well under
/// 100 MB; this leaves room and still stops an endless download.
pub(crate) const MAX_SETUP_BYTES: u64 = 300 * 1024 * 1024;
/// The whole setup download. An assumption: 300 MB at about 4 Mbit/s.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// Asking for the checksum list and its signature.
const SUMS_TIMEOUT: Duration = Duration::from_secs(60);
/// A scheduled call this close keeps the update from starting.
pub(crate) const DIAL_SOON: Duration = Duration::from_secs(10 * 60);
/// A `pending.json` this young: a setup may still be running.
const PENDING_FRESH_SECS: i64 = 15 * 60;
/// In the data folder: the download, its log and `pending.json`.
pub(crate) const UPDATES_DIR: &str = "updates";
pub(crate) const PENDING_FILE: &str = "pending.json";
/// In the program folder: the program files as they were before the setup.
pub(crate) const ROLLBACK_DIR: &str = "rollback";
const INCOMING_PREFIX: &str = "incoming-";
/// In the data folder's `updates`, once the setup runs: the status app lets
/// Bageo close and closes too (desktop/src/update.rs); the setup removes it
/// once both are gone.
pub(crate) const CLOSING_FILE: &str = "closing.json";
/// How long Bageo stays after the setup started: the answer reaches the page.
const CLOSE_AFTER: Duration = Duration::from_secs(3);
/// How the setup is started: no window or question, no restart of Windows,
/// nothing closed by the setup (Bageo closes itself and the setup waits for
/// it), the status app started again after (`RelaunchRequested` in
/// desktop/installer/bageo.iss). `/LOG=` follows.
pub(crate) const SETUP_ARGS: [&str; 5] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCLOSEAPPLICATIONS", "/BAGEORELAUNCH=1"];
const BAGEO_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How a press of "update" for Bageo itself ended ([Outcome::code]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The setup runs; Bageo closes and comes back as the new version.
    Started,
    /// A call is going on or one is scheduled soon.
    BusyCall,
    /// Another program update is running or just started.
    Busy,
    /// The console has no password: no program update.
    NoPassword,
    /// Not a Windows setup install: the release page instead.
    Unsupported,
    /// No program key, no signature or one that does not check out.
    Unsigned,
    /// The release's signature has expired.
    Stale,
    /// The signed release is not newer than this Bageo.
    UpToDate,
    /// No connection, a time-out, GitHub did not answer.
    Offline,
    /// Not enough room on the disk.
    NoSpace,
    /// The download or the setup could not be used or started.
    Failed,
    /// A Mac app the system runs from a temporary copy (opened from the
    /// disk image or Downloads): it has to be in Applications first.
    Translocated,
    /// The folder of the Mac app cannot be written: it cannot be replaced.
    NotWritable,
}

impl Outcome {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Outcome::Started => "started",
            Outcome::BusyCall => "busy_call",
            Outcome::Busy => "busy",
            Outcome::NoPassword => "no_password",
            Outcome::Unsupported => "unsupported",
            Outcome::Unsigned => "unsigned",
            Outcome::Stale => "stale",
            Outcome::UpToDate => "up_to_date",
            Outcome::Offline => "offline",
            Outcome::NoSpace => "no_space",
            Outcome::Failed => "failed",
            Outcome::Translocated => "translocated",
            Outcome::NotWritable => "not_writable",
        }
    }
}

/// The result of one press: how it ended and, when found, the version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub(crate) outcome: Outcome,
    pub(crate) version: Option<String>,
}

impl Answer {
    fn of(outcome: Outcome) -> Self {
        Answer { outcome, version: None }
    }

    /// One apply result: `started` with its version, anything else with the
    /// release page to download from.
    pub(crate) fn result_json(&self, id: &str) -> Value {
        let mut v = json!({ "id": id, "result": self.outcome.code() });
        if let Some(ver) = &self.version {
            v["version"] = json!(ver);
        }
        if self.outcome != Outcome::Started {
            v["url"] = json!(BAGEO_LATEST_URL);
        }
        v
    }
}

/// Why a step stopped, with what goes to the log.
struct Stop(Outcome, String);

fn stop(o: Outcome, why: impl Into<String>) -> Stop {
    Stop(o, why.into())
}

fn from_fail(f: Fail) -> Stop {
    let o = match &f {
        Fail::Offline(_) => Outcome::Offline,
        Fail::Stale(_) => Outcome::Stale,
        Fail::UpToDate => Outcome::UpToDate,
        Fail::Bad(_) | Fail::Io(_) | Fail::UpdateBageo(_) => Outcome::Failed,
    };
    Stop(o, f.detail().to_string())
}

/// What decides whether to begin, besides the calls.
pub(crate) struct Gate {
    pub(crate) kind: InstallKind,
    pub(crate) password_set: bool,
}

/// Where the files go.
pub(crate) struct Place {
    /// Bageo's data folder.
    pub(crate) data_dir: PathBuf,
    /// The program folder (`{app}`).
    pub(crate) app_dir: PathBuf,
    /// The largest setup taken.
    pub(crate) max_bytes: u64,
}

impl Place {
    fn updates(&self) -> PathBuf {
        self.data_dir.join(UPDATES_DIR)
    }
}

/// The setup the signed checksum list names.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Signed {
    version: String,
    file: String,
    sha256: String,
    url: Url,
}

/// The setup's file name in Bageo's release `ver`.
fn setup_name(ver: &str) -> String {
    format!("bageo-call-{ver}-windows-x64-setup.exe")
}

/// The version of a setup file name, when it is one (`x.y.z`, [signing::program_seq]).
fn setup_version(name: &str) -> Option<&str> {
    let ver = name.strip_prefix("bageo-call-")?.strip_suffix("-windows-x64-setup.exe")?;
    signing::program_seq(ver).map(|_| ver)
}

/// The lines of a checksum list as `sha256sum` writes them: 64 lowercase hex
/// characters, a space, a space or `*`, a file name. None when one does not read.
fn parse_sums(text: &str) -> Option<Vec<(String, String)>> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (sha, rest) = line.split_at_checked(64)?;
        let name = rest.strip_prefix("  ").or_else(|| rest.strip_prefix(" *"))?;
        if !sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) || name.is_empty() || name.contains(['/', '\\']) {
            return None;
        }
        out.push((sha.to_string(), name.to_string()));
    }
    Some(out)
}

/// The one Windows setup a checksum list names: (version, file, sha256).
fn setup_in_sums(text: &str) -> Result<(String, String, String), String> {
    let lines = parse_sums(text).ok_or("the checksum list does not read")?;
    let mut found = lines.into_iter().filter_map(|(sha, name)| setup_version(&name).map(|v| (v.to_string(), name.clone(), sha)));
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err("the checksum list names no Windows setup".into()),
        (Some(_), Some(_)) => Err("the checksum list names more than one Windows setup".into()),
    }
}

/// The latest release's checksum list and signature, checked; the setup it
/// names. Nothing is asked for without a program key. The data's key list is
/// refreshed first ([pack_update::refresh_key_list]): one that cannot be
/// fetched or checked stops the update before anything of the release is asked.
async fn fetch_signed(client: &reqwest::Client, src: &Source, now: i64) -> Result<Signed, Stop> {
    fetch_signed_with(client, src, now, setup_in_sums).await
}

/// [fetch_signed], the file `pick` finds in the list: (version, file, sha256).
async fn fetch_signed_with(client: &reqwest::Client, src: &Source, now: i64, pick: impl Fn(&str) -> Result<(String, String, String), String>) -> Result<Signed, Stop> {
    let trust = src.trust_file();
    let kept = update_trust::load(&trust).map_err(|e| stop(Outcome::Failed, e.to_string()))?;
    if src.program_keys(kept.statement()).is_empty() {
        return Err(stop(Outcome::Unsigned, "this Bageo has no program key"));
    }
    pack_update::refresh_key_list(client, src).await.map_err(from_fail)?;
    let url = Url::parse(&src.index_url_named(SUMS_NAME)).map_err(|e| stop(Outcome::Failed, e.to_string()))?;
    let (mut resp, hops) = pack_update::open(client, src, url).await.map_err(from_fail)?;
    let mut raw = Vec::new();
    pack_update::read_capped(&mut resp, MAX_SUMS_BYTES, |c| {
        raw.extend_from_slice(c);
        Ok(())
    })
    .await
    .map_err(from_fail)?;
    let sig = pack_update::fetch_release_file(client, src, &hops, SUMS_NAME, &format!("{SUMS_NAME}{SIG2_SUFFIX}"), signing::MAX_SIG2_BYTES)
        .await
        .map_err(from_fail)?
        .ok_or_else(|| stop(Outcome::Unsigned, "the release has no signature for its checksums"))?;
    let checked = update_trust::update(&trust, |t| -> Result<(String, String, String), Stop> {
        let stamp = signing::verify_program_file(SUMS_NAME, &raw, &sig, &src.program_keys(t.statement()))
            .map_err(|e| stop(Outcome::Unsigned, format!("{SUMS_NAME}: {e}")))?;
        signing::check_program_stamp(&stamp, now, t.seen(PROGRAM)).map_err(|e| match e {
            SigError::Expired => stop(Outcome::Stale, format!("{SUMS_NAME}: {e}")),
            e => stop(Outcome::Unsigned, format!("{SUMS_NAME}: {e} (release {}, highest used {})", stamp.seq, t.seen(PROGRAM))),
        })?;
        let text = std::str::from_utf8(&raw).map_err(|_| stop(Outcome::Failed, "the checksum list is not text"))?;
        let found = pick(text).map_err(|e| stop(Outcome::Failed, e))?;
        if signing::program_seq(&found.0) != Some(stamp.seq) {
            return Err(stop(Outcome::Unsigned, format!("the signature is for release {}, the list for Bageo {}", stamp.seq, found.0)));
        }
        if pack_update::bageo_at_least(&found.0) {
            return Err(stop(Outcome::UpToDate, format!("Bageo {} is not newer than {BAGEO_VERSION}", found.0)));
        }
        t.see(PROGRAM, stamp.seq);
        Ok(found)
    });
    let (version, file, sha256) = checked.map_err(|e| stop(Outcome::Failed, e.to_string()))??;
    let url = src.release_file_url(&hops, SUMS_NAME, &file).ok_or_else(|| stop(Outcome::Failed, "the setup's name is not a file name"))?;
    Ok(Signed { version, file, sha256, url })
}

/// Downloads the setup into `{data}/updates/incoming-<ver>.exe` (a Mac's
/// disk image: `.dmg`): counted,
/// hashed and checked as it comes in, at most `place.max_bytes`, with three
/// times its size free on the disk. Nothing stays behind when it fails.
async fn download(client: &reqwest::Client, src: &Source, s: &Signed, place: &Place) -> Result<PathBuf, Stop> {
    let dir = place.updates();
    std::fs::create_dir_all(&dir).map_err(|e| stop(Outcome::Failed, format!("cannot make {UPDATES_DIR}: {e}")))?;
    let ext = if s.file.ends_with(".dmg") { "dmg" } else { "exe" };
    let done = dir.join(format!("{INCOMING_PREFIX}{}.{ext}", s.version));
    let part = dir.join(format!("{INCOMING_PREFIX}{}.{ext}.part", s.version));
    let _ = std::fs::remove_file(&part);
    let mut staged = pack_update::Staged::create(part).map_err(from_fail)?;
    let (mut resp, _) = pack_update::open(client, src, s.url.clone()).await.map_err(from_fail)?;
    if resp.content_length().is_some_and(|n| n > place.max_bytes) {
        return Err(stop(Outcome::Failed, format!("the setup is larger than {} bytes", place.max_bytes)));
    }
    let need = resp.content_length().unwrap_or(place.max_bytes).saturating_mul(3);
    if crate::backup::free_space(&dir).is_some_and(|free| free < need) {
        return Err(stop(Outcome::NoSpace, format!("{need} bytes free needed")));
    }
    let mut hasher = Sha256::new();
    pack_update::read_capped(&mut resp, place.max_bytes, |c| {
        hasher.update(c);
        staged.write(c)
    })
    .await
    .map_err(from_fail)?;
    if format!("{:x}", hasher.finalize()) != s.sha256 {
        return Err(stop(Outcome::Failed, format!("{}: the checksum is not the signed one", s.file)));
    }
    staged.finish().map_err(from_fail)?;
    let _ = std::fs::remove_file(&done);
    std::fs::rename(staged.path(), &done).map_err(|e| stop(Outcome::Failed, format!("cannot keep the setup: {e}")))?;
    Ok(done)
}

/// What `pending.json` holds while a setup runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Pending {
    pub(crate) from: String,
    pub(crate) to: String,
    /// When the setup was started, seconds since 1970.
    pub(crate) at: i64,
    pub(crate) sha256: String,
    pub(crate) file: String,
}

fn read_pending(dir: &Path) -> Option<Pending> {
    let bytes = std::fs::read(dir.join(PENDING_FILE)).ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// A setup was started a moment ago and this Bageo is not its version yet.
fn pending_fresh(dir: &Path, now: i64) -> bool {
    read_pending(dir).is_some_and(|p| p.to != BAGEO_VERSION && (0..PENDING_FRESH_SECS).contains(&(now - p.at)))
}

fn write_pending(dir: &Path, p: &Pending) -> std::io::Result<()> {
    let tmp = dir.join(format!(".{PENDING_FILE}.tmp"));
    let text = serde_json::to_vec_pretty(p).map_err(std::io::Error::other)?;
    let done = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, dir.join(PENDING_FILE)));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// What [CLOSING_FILE] holds: the version coming and when (seconds since
/// 1970); the status app heeds only a fresh one.
fn write_closing(dir: &Path, to: &str, now: i64) -> std::io::Result<()> {
    let tmp = dir.join(format!(".{CLOSING_FILE}.tmp"));
    let done = std::fs::write(&tmp, json!({ "to": to, "at": now }).to_string()).and_then(|_| std::fs::rename(&tmp, dir.join(CLOSING_FILE)));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// Whether Bageo closes for its update, and a wake-up for the server the
/// moment it does.
struct Closing {
    on: AtomicBool,
    wake: tokio::sync::Notify,
}

impl Closing {
    const fn new() -> Self {
        Closing { on: AtomicBool::new(false), wake: tokio::sync::Notify::const_new() }
    }

    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    fn close(&self) {
        self.on.store(true, Ordering::SeqCst);
        self.wake.notify_waiters();
    }

    async fn closed(&self) {
        let woken = self.wake.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        if self.is_on() {
            return;
        }
        woken.await;
    }
}

static CLOSING: Closing = Closing::new();

/// Bageo is closing for its update.
pub(crate) fn closing() -> bool {
    CLOSING.is_on()
}

/// Ends the moment Bageo is to close for its update (no polling, so no call
/// can begin between the decision and the server stopping): the server
/// stops with it (`cli_main`), then the program ends.
pub(crate) async fn closed() {
    CLOSING.closed().await
}

/// Right before the program ends for its update, once the server stopped:
/// whether a call is going on all the same (it began between the last check
/// and the server stopping). The program ends anyway, its server being gone;
/// the log says so.
pub(crate) async fn call_at_exit(state: &CallsState) -> bool {
    let busy = crate::calls_http::busy_with_calls(state).await;
    if busy {
        tracing::warn!("program update: a call is going on as Bageo closes for its update; it ends with Bageo");
    }
    busy
}

/// A program file of the folder: a program or a library, never the
/// uninstaller (the setup keeps its own).
fn program_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    (n.ends_with(".exe") || n.ends_with(".dll")) && !n.starts_with("unins")
}

/// Copies the program files of `app` into `app/rollback` (a new copy made
/// beside it, then put in place of the old one); how many.
fn make_rollback(app: &Path) -> std::io::Result<usize> {
    let fresh = app.join(format!("{ROLLBACK_DIR}.new"));
    let _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh)?;
    let copied = (|| {
        let mut n = 0;
        for e in std::fs::read_dir(app)?.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type()?.is_file() && program_file(&name) {
                std::fs::copy(e.path(), fresh.join(&name))?;
                n += 1;
            }
        }
        if n == 0 {
            return Err(std::io::Error::other("no program file to keep"));
        }
        let old = app.join(ROLLBACK_DIR);
        if old.exists() {
            std::fs::remove_dir_all(&old)?;
        }
        std::fs::rename(&fresh, &old)?;
        Ok(n)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_dir_all(&fresh);
    }
    copied
}

#[cfg(not(test))]
static RUNNING: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
thread_local! {
    static RUNNING: AtomicBool = const { AtomicBool::new(false) };
}

fn running<R>(f: impl FnOnce(&AtomicBool) -> R) -> R {
    #[cfg(test)]
    {
        RUNNING.with(f)
    }
    #[cfg(not(test))]
    {
        f(&RUNNING)
    }
}

/// Holds the one place for a program update.
struct Running;

impl Running {
    fn take() -> Option<Self> {
        (!running(|r| r.swap(true, Ordering::SeqCst))).then_some(Running)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        running(|r| r.store(false, Ordering::SeqCst));
    }
}

/// One press, start to end: the checks, the signed list, the download, the
/// copy to roll back to, `pending.json`, then `launch(setup, log)`. `busy`
/// is asked before anything and again right before the setup starts.
pub(crate) async fn run<B: std::future::Future<Output = bool>>(
    gate: &Gate,
    src: &Source,
    place: &Place,
    now: i64,
    busy: impl Fn() -> B,
    launch: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> Answer {
    // The platform's own way to install; only the Windows setup has one yet.
    match gate.kind {
        InstallKind::WindowsSetup => {}
        _ => return Answer::of(Outcome::Unsupported),
    }
    if !gate.password_set {
        return Answer::of(Outcome::NoPassword);
    }
    if !src.is_program() {
        return Answer::of(Outcome::Unsigned);
    }
    if busy().await {
        return Answer::of(Outcome::BusyCall);
    }
    let Some(_one) = Running::take() else { return Answer::of(Outcome::Busy) };
    if pending_fresh(&place.updates(), now) {
        return Answer::of(Outcome::Busy);
    }
    let result = async {
        let client = pack_update::client_with(DOWNLOAD_TIMEOUT).map_err(|e| stop(Outcome::Offline, format!("no HTTP client ({e})")))?;
        let signed = match tokio::time::timeout(SUMS_TIMEOUT, fetch_signed(&client, src, now)).await {
            Ok(r) => r?,
            Err(_) => return Err(stop(Outcome::Offline, format!("no answer within {} s", SUMS_TIMEOUT.as_secs()))),
        };
        let version = signed.version.clone();
        let setup = match tokio::time::timeout(DOWNLOAD_TIMEOUT, download(&client, src, &signed, place)).await {
            Ok(r) => r?,
            Err(_) => return Err(stop(Outcome::Offline, format!("the setup did not come within {} s", DOWNLOAD_TIMEOUT.as_secs()))),
        };
        let fail_after = |s: Stop| {
            let _ = std::fs::remove_file(&setup);
            let _ = std::fs::remove_file(place.updates().join(PENDING_FILE));
            s
        };
        if busy().await {
            return Err(fail_after(stop(Outcome::BusyCall, "a call began during the download")));
        }
        make_rollback(&place.app_dir).map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot copy the program files to {ROLLBACK_DIR}: {e}"))))?;
        let pending = Pending { from: BAGEO_VERSION.into(), to: version.clone(), at: now, sha256: signed.sha256.clone(), file: signed.file.clone() };
        write_pending(&place.updates(), &pending).map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot write {PENDING_FILE}: {e}"))))?;
        let log = place.updates().join(format!("setup-{version}.log"));
        launch(&setup, &log).map_err(|e| fail_after(stop(Outcome::Failed, format!("the setup did not start: {e}"))))?;
        // The setup runs and waits for Bageo: from here Bageo closes, even
        // when the status app cannot be told (it then starts Bageo again, the
        // setup gives up and nothing is replaced).
        // Its time is now, not when the press began: the status app heeds
        // only a fresh note, and the download may have taken minutes.
        if let Err(e) = write_closing(&place.updates(), &version, chrono::Utc::now().timestamp()) {
            tracing::warn!("program update: cannot write {CLOSING_FILE}: {e}");
        }
        Ok::<String, Stop>(version)
    }
    .await;
    match result {
        Ok(version) => {
            tracing::info!("program update: the setup of Bageo {version} runs; Bageo closes and comes back as {version}");
            Answer { outcome: Outcome::Started, version: Some(version) }
        }
        Err(Stop(outcome, why)) => {
            tracing::warn!("program update: {} ({why})", outcome.code());
            Answer::of(outcome)
        }
    }
}

/// What the setup is started with: [SETUP_ARGS], then `/LOG=<log>`.
#[cfg_attr(not(windows), allow(dead_code))]
fn setup_args(log: &Path) -> Vec<std::ffi::OsString> {
    let mut log_arg = std::ffi::OsString::from("/LOG=");
    log_arg.push(whole_path(log));
    SETUP_ARGS.iter().map(std::ffi::OsString::from).chain([log_arg]).collect()
}

/// `p` from the root: the data folder is often given relative to Bageo's
/// folder (`data/calls`), and the setup runs in a folder of its own, where a
/// relative `/LOG=` names a folder that is not there (the setup then fails
/// at once with exit code 1).
fn whole_path(p: &Path) -> PathBuf {
    std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Starts the setup on its own: it outlives Bageo and waits for it to close.
#[cfg(windows)]
pub(crate) fn launch_setup(exe: &Path, log: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let exe = whole_path(exe);
    let mut cmd = std::process::Command::new(&exe);
    cmd.args(setup_args(log))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    let child = cmd.spawn()?;
    *SETUP.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(child);
    Ok(())
}

/// The setup this Bageo started ([launch_setup]), or on a Mac its swap.
static SETUP: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// How the setup this Bageo started ended, when it already has: it waits for
/// Bageo, so ending before Bageo closed means it failed with nothing replaced.
fn setup_ended() -> Option<std::process::ExitStatus> {
    SETUP.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut().and_then(|c| c.try_wait().ok().flatten())
}

/// Only the Windows setup updates itself so far.
#[cfg(not(windows))]
pub(crate) fn launch_setup(_exe: &Path, _log: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "only the Windows setup updates itself"))
}

/// Whether this Bageo offers to update itself: a Windows setup install or a
/// Mac app, with a program key that is not revoked.
pub(crate) fn offered(kind: InstallKind) -> bool {
    if !matches!(kind, InstallKind::WindowsSetup | InstallKind::MacosApp) {
        return false;
    }
    let src = Source::program();
    update_trust::load(&src.trust_file()).is_ok_and(|t| !src.program_keys(t.statement()).is_empty())
}

/// A call-back or errand is due within [DIAL_SOON] (or overdue).
fn dial_soon(state: &CallsState) -> bool {
    let soon = chrono::Utc::now() + chrono::Duration::seconds(i64::try_from(DIAL_SOON.as_secs()).unwrap_or(600));
    state.errands.next_due().is_some_and(|at| at <= soon)
}

/// `POST /api/updates/apply` for `bageo@…`: one program update, in a task of
/// its own so it finishes even when the page stops waiting.
pub(crate) async fn start(state: &CallsState) -> Answer {
    let on_mac = crate::updates::install_kind() == InstallKind::MacosApp;
    let answer = if on_mac {
        mac::start(state).await
    } else {
        let state = state.clone();
        let task = tokio::spawn(async move {
            let gate = Gate { kind: crate::updates::install_kind(), password_set: crate::updates::password_set(&state) };
            let app_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
            let place = Place { data_dir: whole_path(Path::new(&state.settings.calls_data_dir)), app_dir, max_bytes: MAX_SETUP_BYTES };
            let busy = || {
                let state = state.clone();
                async move { crate::calls_http::busy_with_calls(&state).await || dial_soon(&state) }
            };
            run(&gate, &Source::program(), &place, chrono::Utc::now().timestamp(), busy, launch_setup).await
        });
        task.await.unwrap_or_else(|_| Answer::of(Outcome::Failed))
    };
    if answer.outcome == Outcome::Started {
        let after = state.clone();
        let updates = whole_path(Path::new(&after.settings.calls_data_dir)).join(UPDATES_DIR);
        let mac_copy = if on_mac { mac::copy_of_this_app() } else { None };
        tokio::spawn(async move {
            tokio::time::sleep(CLOSE_AFTER).await;
            let ended = setup_ended();
            let busy = crate::calls_http::busy_with_calls(&after).await || dial_soon(&after);
            if close_or_stay(busy, ended.is_some(), &updates, mac_copy.as_deref()) {
                tracing::info!("program update: Bageo closes for its update");
                CLOSING.close();
            } else if let Some(code) = ended {
                tracing::warn!("program update: the update ended before Bageo closed ({code}); nothing was replaced, Bageo stays");
            } else {
                tracing::warn!("program update: a call began before Bageo closed; Bageo stays and nothing is replaced");
            }
        });
    }
    answer
}

/// Right before Bageo closes for its update; nothing has stopped Bageo
/// before this, and nothing does after: the setup (Windows) or the swap
/// (Mac) only waits for it to end. A call that began since the update
/// started keeps Bageo running: its [CLOSING_FILE] goes, so the status app
/// keeps Bageo too, and the setup, which waits for Bageo, gives up with
/// nothing replaced. On a Mac (`mac_copy`, the new app beside the app)
/// `pending.json` goes too, which calls the swap off, and so does the new
/// copy. A setup or swap that already ended (whatever its exit code: it ends
/// early only when it fails) keeps Bageo too, and its download and
/// `pending.json` go. True when Bageo is to close.
fn close_or_stay(busy: bool, setup_ended: bool, updates: &Path, mac_copy: Option<&Path>) -> bool {
    if !busy && !setup_ended {
        return true;
    }
    let _ = std::fs::remove_file(updates.join(CLOSING_FILE));
    if let Some(copy) = mac_copy {
        let _ = std::fs::remove_file(updates.join(PENDING_FILE));
        if let Err(e) = mac::clear_path(copy) {
            tracing::warn!("program update: cannot remove {} ({e})", copy.display());
        }
    }
    if setup_ended {
        let _ = std::fs::remove_file(updates.join(PENDING_FILE));
        if let Ok(rd) = std::fs::read_dir(updates) {
            for e in rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(INCOMING_PREFIX)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    false
}

/// At start-up: unfinished downloads and setups go, and so do a copy to
/// roll back to that was never finished and a [CLOSING_FILE] left over (a
/// status app started later must not close); `pending.json` goes once this
/// Bageo is the version it named (else the status app offers to roll back).
pub(crate) fn clear_at_start(data_dir: &Path, app_dir: &Path) {
    let dir = data_dir.join(UPDATES_DIR);
    let _ = std::fs::remove_dir_all(app_dir.join(format!("{ROLLBACK_DIR}.new")));
    if let Some(p) = read_pending(&dir) {
        if p.to == BAGEO_VERSION {
            let _ = std::fs::remove_file(dir.join(PENDING_FILE));
            tracing::info!("program update: Bageo {} is now {}", p.from, p.to);
        } else {
            tracing::warn!("program update: the setup of Bageo {} did not finish; this is {BAGEO_VERSION}", p.to);
        }
    }
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with(INCOMING_PREFIX) || [format!(".{PENDING_FILE}.tmp"), CLOSING_FILE.to_string(), format!(".{CLOSING_FILE}.tmp")].contains(&name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    mac::clear_at_start(data_dir, app_dir, chrono::Utc::now().timestamp());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_update::tests::{sign_keys_by, tmp, Dir, Reply, Server, TestKey};
    use bageo_packs::signing::{new_seed, public_key_of, Seed, Stamp};
    use std::sync::{Arc, Mutex};

    const LATEST_SUMS: &str = "/h4lo-void/bageo-call/releases/latest/download/SHA256SUMS.txt";
    const TAG: &str = "/h4lo-void/bageo-call/releases/download/v99.1.0/";
    const NEW: &str = "99.1.0";
    const SETUP: &[u8] = b"MZ this plays the setup of Bageo 99.1.0";

    struct Key {
        seed: Seed,
        public: signing::PublicKey,
    }

    fn key() -> Key {
        let seed = new_seed().unwrap();
        Key { seed, public: public_key_of(&seed).unwrap() }
    }

    fn now() -> i64 {
        bageo_packs::util::now_secs()
    }

    fn sha(b: &[u8]) -> String {
        format!("{:x}", Sha256::digest(b))
    }

    /// A checksum list as the release workflow writes it.
    fn sums_for(ver: &str, setup: &[u8]) -> Vec<u8> {
        format!(
            "{}  bageo-call-{ver}-linux-x64.tar.gz\n{}  {}\n{}  bageo-phone-module-{ver}.zip\n",
            sha(b"tar"),
            sha(setup),
            setup_name(ver),
            sha(b"zip")
        )
        .into_bytes()
    }

    fn stamp_for(ver: &str, issued: i64, days: u32) -> Stamp {
        signing::program_stamp(ver, issued, days).unwrap()
    }

    fn sign(k: &Key, body: &[u8], st: &Stamp) -> Vec<u8> {
        signing::sign_program_file(&k.seed, SUMS_NAME, body, st).unwrap().into_bytes()
    }

    /// Bageo's latest release: the list (redirected to its tag), its
    /// signature and the setup, each as given.
    fn release(sums: Vec<u8>, sig: Option<Vec<u8>>, setup: Reply) -> Server {
        let setup = Mutex::new(Some(setup));
        Server::start_raw(move |path| {
            if path == LATEST_SUMS {
                Reply::Redirect(format!("{TAG}{SUMS_NAME}"))
            } else if path == format!("{TAG}{SUMS_NAME}") {
                Reply::Body(sums.clone())
            } else if path == format!("{TAG}{SUMS_NAME}{SIG2_SUFFIX}") {
                sig.clone().map_or(Reply::NotFound, Reply::Body)
            } else if path == format!("{TAG}{}", setup_name(NEW)) {
                setup.lock().unwrap().take().unwrap_or(Reply::NotFound)
            } else {
                Reply::NotFound
            }
        })
    }

    /// A good release of 99.1.0 signed with `k`.
    fn good(k: &Key) -> Server {
        let sums = sums_for(NEW, SETUP);
        let sig = sign(k, &sums, &stamp_for(NEW, now() - 60, 366));
        release(sums, Some(sig), Reply::Body(SETUP.to_vec()))
    }

    /// The data and program folders of one test, the program folder holding
    /// Bageo, its status app, a library, the uninstaller and other files.
    struct Setup {
        _d: Dir,
        place: Place,
        trust: PathBuf,
    }

    fn setup() -> Setup {
        let d = tmp();
        let app = d.0.join("app");
        std::fs::create_dir_all(app.join("data").join("calls")).unwrap();
        for (name, body) in [("agent.exe", "old agent"), ("bageo-status.exe", "old status"), ("WebView2Loader.dll", "dll"), ("unins000.exe", "uninstaller"), (".env", "KEY=1"), ("README.md", "readme")] {
            std::fs::write(app.join(name), body).unwrap();
        }
        let place = Place { data_dir: app.join("data").join("calls"), app_dir: app, max_bytes: 1024 * 1024 };
        let trust = d.0.join(update_trust::FILE);
        Setup { _d: d, place, trust }
    }

    fn src(s: &Server, k: &[&Key], trust: &Path) -> Source {
        Source::local_program(s.port).with_program_keys(k.iter().map(|k| k.public).collect()).with_trust(trust.to_path_buf())
    }

    fn windows() -> Gate {
        Gate { kind: InstallKind::WindowsSetup, password_set: true }
    }

    type Launched = Arc<Mutex<Vec<(PathBuf, PathBuf)>>>;

    async fn press(gate: &Gate, src: &Source, place: &Place, busy: bool) -> (Answer, Launched) {
        let launched: Launched = Arc::default();
        let l = launched.clone();
        let a = run(gate, src, place, now(), || std::future::ready(busy), move |exe: &Path, log: &Path| {
            l.lock().unwrap().push((exe.to_path_buf(), log.to_path_buf()));
            Ok(())
        })
        .await;
        (a, launched)
    }

    /// What a refused update must leave: no setup, no download, no
    /// `pending.json`, no copy to roll back to, nothing started.
    fn nothing_left(place: &Place, launched: &Launched, what: &str) {
        let updates = place.updates();
        let left: Vec<String> = std::fs::read_dir(&updates).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{what}: {left:?}");
        assert!(!place.app_dir.join(ROLLBACK_DIR).exists(), "{what}");
        assert!(launched.lock().unwrap().is_empty(), "{what}: nothing started");
    }

    /// The signed list leads to the setup: downloaded whole and checked, the
    /// program files copied to roll back to (not the data, .env or the
    /// uninstaller), `pending.json` written, the setup started with its log;
    /// the release number is remembered.
    #[tokio::test]
    async fn a_signed_newer_release_is_downloaded_kept_and_started() {
        let k = key();
        let s = good(&k);
        let t = setup();
        let (a, launched) = press(&windows(), &src(&s, &[&k], &t.trust), &t.place, false).await;
        assert_eq!(a, Answer { outcome: Outcome::Started, version: Some(NEW.into()) });
        let exe = t.place.updates().join(format!("incoming-{NEW}.exe"));
        assert_eq!(std::fs::read(&exe).unwrap(), SETUP);
        assert!(!t.place.updates().join(format!("incoming-{NEW}.exe.part")).exists());
        assert_eq!(*launched.lock().unwrap(), vec![(exe, t.place.updates().join(format!("setup-{NEW}.log")))]);
        let p = read_pending(&t.place.updates()).unwrap();
        assert_eq!((p.from.as_str(), p.to.as_str(), p.sha256.as_str(), p.file.as_str()), (BAGEO_VERSION, NEW, sha(SETUP).as_str(), setup_name(NEW).as_str()));
        let mut kept: Vec<String> = std::fs::read_dir(t.place.app_dir.join(ROLLBACK_DIR)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        kept.sort();
        assert_eq!(kept, ["WebView2Loader.dll", "agent.exe", "bageo-status.exe"]);
        assert_eq!(std::fs::read_to_string(t.place.app_dir.join(ROLLBACK_DIR).join("agent.exe")).unwrap(), "old agent");
        assert_eq!(update_trust::load(&t.trust).unwrap().seen(PROGRAM), signing::program_seq(NEW).unwrap());
        assert_eq!(s.asked(".exe"), 1);
        assert_eq!(a.result_json("bageo@99.1.0"), json!({ "id": "bageo@99.1.0", "result": "started", "version": NEW }));
        // The status app is told to let Bageo close: the setup closes nothing.
        let note: Value = serde_json::from_slice(&std::fs::read(t.place.updates().join(CLOSING_FILE)).unwrap()).unwrap();
        assert_eq!(note["to"], NEW);
        assert!((now() - note["at"].as_i64().unwrap()).abs() < 60);
        let log = t.place.updates().join(format!("setup-{NEW}.log"));
        let mut want_log = std::ffi::OsString::from("/LOG=");
        want_log.push(&log);
        assert_eq!(
            setup_args(&log),
            ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCLOSEAPPLICATIONS", "/BAGEORELAUNCH=1"].map(std::ffi::OsString::from).into_iter().chain([want_log]).collect::<Vec<_>>()
        );
        // A data folder given relative to Bageo's folder: the setup, which
        // runs in a folder of its own, still gets its log's whole path.
        let relative = Path::new("data").join("calls").join(UPDATES_DIR).join("setup-x.log");
        let mut whole = std::ffi::OsString::from("/LOG=");
        whole.push(std::env::current_dir().unwrap().join(&relative));
        assert_eq!(setup_args(&relative).last(), Some(&whole));
        assert!(!closing(), "only start() closes Bageo, after the answer");
        // Pressed again right away: the setup may still be running.
        let (again, launched) = press(&windows(), &src(&good(&k), &[&k], &t.trust), &t.place, false).await;
        assert_eq!(again.outcome, Outcome::Busy);
        assert!(launched.lock().unwrap().is_empty());
        // Right before Bageo closes, nothing new: it closes, the note stays.
        let updates = t.place.updates();
        assert!(close_or_stay(false, false, &updates, None));
        assert!(updates.join(CLOSING_FILE).exists() && updates.join(PENDING_FILE).exists());
        // A call that began since: Bageo stays and so does the status app
        // (the note goes); the setup, still waiting, gives up on its own.
        assert!(!close_or_stay(true, false, &updates, None));
        assert!(!updates.join(CLOSING_FILE).exists());
        assert!(updates.join(PENDING_FILE).exists() && updates.join(format!("incoming-{NEW}.exe")).exists());
        // The setup already ended (it failed): Bageo stays, nothing of the update is left.
        std::fs::write(updates.join(CLOSING_FILE), "{}").unwrap();
        assert!(!close_or_stay(false, true, &updates, None));
        for f in [CLOSING_FILE.to_string(), PENDING_FILE.to_string(), format!("incoming-{NEW}.exe")] {
            assert!(!updates.join(&f).exists(), "{f}");
        }
        assert!(setup_ended().is_none(), "no setup started in a test");
    }

    /// The server stops the moment Bageo decides to close, not at the next
    /// tick of a timer (a call could begin in between); one that waits after
    /// the decision ends at once too.
    #[tokio::test(start_paused = true)]
    async fn the_server_stops_the_moment_bageo_decides_to_close() {
        static ONE: Closing = Closing::new();
        let waiting = tokio::spawn(ONE.closed());
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        assert!(!waiting.is_finished() && !ONE.is_on());
        ONE.close();
        // On the paused clock any timer the wait used would fire after this one.
        assert!(tokio::time::timeout(Duration::from_millis(1), waiting).await.is_ok(), "stopped without waiting for a timer");
        assert!(tokio::time::timeout(Duration::from_millis(1), ONE.closed()).await.is_ok(), "already closing");
    }

    /// Right before the program ends for its update, a call going on is
    /// looked for once more (none here).
    #[tokio::test]
    async fn the_last_look_before_closing_finds_no_call() {
        let t = setup();
        let state = crate::calls_http::tests::quick_state(&t.place.data_dir);
        assert!(!call_at_exit(&state).await);
    }

    /// No program key in this Bageo: nothing is asked, the release page stays.
    #[tokio::test]
    async fn without_a_program_key_only_the_link_is_given() {
        let k = key();
        let s = good(&k);
        let t = setup();
        let (a, launched) = press(&windows(), &src(&s, &[], &t.trust), &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Unsigned);
        assert_eq!(a.result_json("bageo@99.1.0")["url"], BAGEO_LATEST_URL);
        assert!(s.hits.lock().unwrap().is_empty(), "nothing asked");
        nothing_left(&t.place, &launched, "no key");
        assert!(!offered(InstallKind::Other) && !offered(InstallKind::Linux) && !offered(InstallKind::Docker));
        assert_eq!(offered(InstallKind::WindowsSetup), !pack_update::PROGRAM_KEYS.is_empty());
        assert_eq!(offered(InstallKind::MacosApp), !pack_update::PROGRAM_KEYS.is_empty());
    }

    /// A signature by another key, the data's index signature, a broken or
    /// missing signature file, an expired one, one older than a release
    /// already used, one for another version: the setup is never asked for.
    #[tokio::test]
    async fn a_bad_expired_or_older_signature_downloads_nothing() {
        let (k, other) = (key(), key());
        let sums = sums_for(NEW, SETUP);
        let good_stamp = stamp_for(NEW, now() - 60, 366);
        let index_sig = crate::pack_update::tests::test_key().sign(SUMS_NAME, &sums);
        let expired = Stamp { seq: good_stamp.seq, issued: now() - 400 * 86_400, expires: now() - 35 * 86_400 };
        let other_version = stamp_for("99.2.0", now() - 60, 366);
        for (what, sig, seen, want) in [
            ("another key", Some(sign(&other, &sums, &good_stamp)), 0, Outcome::Unsigned),
            ("the data's index key", Some(index_sig), 0, Outcome::Unsigned),
            ("not a signature", Some(b"{\"seq\":1}".to_vec()), 0, Outcome::Unsigned),
            ("no signature", None, 0, Outcome::Unsigned),
            ("expired", Some(sign(&k, &sums, &expired)), 0, Outcome::Stale),
            ("older than one used", Some(sign(&k, &sums, &good_stamp)), signing::program_seq("99.1.1").unwrap(), Outcome::Unsigned),
            ("signed for another version", Some(sign(&k, &sums, &other_version)), 0, Outcome::Unsigned),
        ] {
            let s = release(sums.clone(), sig, Reply::Body(SETUP.to_vec()));
            let t = setup();
            if seen > 0 {
                update_trust::update(&t.trust, |tr| tr.see(PROGRAM, seen)).unwrap();
            }
            let (a, launched) = press(&windows(), &src(&s, &[&k], &t.trust), &t.place, false).await;
            assert_eq!(a.outcome, want, "{what}");
            assert_eq!(s.asked(".exe"), 0, "{what}");
            nothing_left(&t.place, &launched, what);
            assert_eq!(update_trust::load(&t.trust).unwrap().seen(PROGRAM), seen, "{what}: nothing remembered");
        }
    }

    const PACKS_KEYS: &str = "/h4lo-void/bageo-packs/releases/latest/download/bageo-keys.json";

    /// A good release of 99.1.0 signed with `k`, and the data's latest key
    /// list (`list` answers for its body and its `.sig`).
    fn good_with_list(k: &Key, list: impl Fn(&str) -> Reply + Send + 'static) -> Server {
        let sums = sums_for(NEW, SETUP);
        let sig = sign(k, &sums, &stamp_for(NEW, now() - 60, 366));
        Server::start_raw(move |path| {
            if path == PACKS_KEYS || path == format!("{PACKS_KEYS}.sig") {
                list(path)
            } else if path == LATEST_SUMS {
                Reply::Redirect(format!("{TAG}{SUMS_NAME}"))
            } else if path == format!("{TAG}{SUMS_NAME}") {
                Reply::Body(sums.clone())
            } else if path == format!("{TAG}{SUMS_NAME}{SIG2_SUFFIX}") {
                Reply::Body(sig.clone())
            } else if path == format!("{TAG}{}", setup_name(NEW)) {
                Reply::Body(SETUP.to_vec())
            } else {
                Reply::NotFound
            }
        })
    }

    /// The data's key list is read before the program's list: one that
    /// revokes the program key refuses the update, one that cannot be
    /// fetched or checked stops it before the release is asked; no list, or
    /// one that revokes nothing, changes nothing.
    #[tokio::test]
    async fn the_key_list_is_refreshed_before_a_program_update() {
        let (k, b1, b2) = (key(), TestKey::fresh(), TestKey::fresh());
        let backed = |s: &Server, t: &Setup| src(s, &[&k], &t.trust).with_backup(vec![b1.public, b2.public], Vec::new());
        let seq = bageo_packs::util::today_version();
        let revoke = signing::KeyStatement { seq, keys: Vec::new(), revoked: vec![k.public] };
        let other = signing::KeyStatement { seq, keys: Vec::new(), revoked: vec![key().public] };
        let (rb, rs) = sign_keys_by(&[&b1, &b2], &revoke);
        let (ob, os) = sign_keys_by(&[&b1, &b2], &other);
        let (_, one) = sign_keys_by(&[&b1], &revoke);
        let by_list = |body: Vec<u8>, sig: Option<Vec<u8>>| move |path: &str| if path == PACKS_KEYS { Reply::Body(body.clone()) } else { sig.clone().map_or(Reply::NotFound, Reply::Body) };

        // Revoked by the list: refused, the list kept, nothing of the release asked.
        let s = good_with_list(&k, by_list(rb.clone(), Some(rs.clone())));
        let t = setup();
        let (a, launched) = press(&windows(), &backed(&s, &t), &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Unsigned);
        assert_eq!(s.asked(".exe"), 0);
        nothing_left(&t.place, &launched, "revoked program key");
        assert_eq!(update_trust::load(&t.trust).unwrap().statement(), Some(&revoke));

        // A list that cannot be fetched or does not check: no update, no setup.
        let cut_body = rb.clone();
        let cases: Vec<(&str, Server)> = vec![
            ("one backup key", good_with_list(&k, by_list(rb.clone(), Some(one)))),
            ("no signature", good_with_list(&k, by_list(rb.clone(), None))),
            ("not a list", good_with_list(&k, by_list(b"{}".to_vec(), Some(rs.clone())))),
            ("redirected away", good_with_list(&k, |_| Reply::Redirect("https://example.invalid/bageo-keys.json".into()))),
            ("cut off", good_with_list(&k, move |_| Reply::Cut(cut_body.len() + 100, cut_body.clone()))),
            ("endless", good_with_list(&k, |_| Reply::Endless)),
        ];
        for (what, s) in cases {
            let t = setup();
            let (a, launched) = press(&windows(), &backed(&s, &t), &t.place, false).await;
            assert!(matches!(a.outcome, Outcome::Failed | Outcome::Offline), "{what}: {a:?}");
            assert_eq!(s.asked(".exe") + s.asked(SUMS_NAME), 0, "{what}");
            nothing_left(&t.place, &launched, what);
            assert!(update_trust::load(&t.trust).unwrap().statement().is_none(), "{what}: nothing kept");
        }

        // No list in the data's release, or one that revokes another key: as before.
        for (what, s) in [("no list", good_with_list(&k, |_| Reply::NotFound)), ("another key's list", good_with_list(&k, by_list(ob.clone(), Some(os.clone()))))] {
            let t = setup();
            let (a, _) = press(&windows(), &backed(&s, &t), &t.place, false).await;
            assert_eq!(a, Answer { outcome: Outcome::Started, version: Some(NEW.into()) }, "{what}");
            assert_eq!(s.asked(".exe"), 1, "{what}");
            assert_eq!(s.asked("bageo-keys.json"), 1, "{what}: the list is asked for first");
        }
    }

    /// The same version as this one, or an older one, signed and all: up to date.
    #[tokio::test]
    async fn the_same_or_an_older_version_is_up_to_date() {
        let k = key();
        for ver in [BAGEO_VERSION, "0.0.1"] {
            let sums = sums_for(ver, SETUP);
            let sig = sign(&k, &sums, &stamp_for(ver, now() - 60, 366));
            let s = release(sums, Some(sig), Reply::Body(SETUP.to_vec()));
            let t = setup();
            let (a, launched) = press(&windows(), &src(&s, &[&k], &t.trust), &t.place, false).await;
            assert_eq!(a.outcome, Outcome::UpToDate, "{ver}");
            assert_eq!(s.asked(".exe"), 0, "{ver}");
            nothing_left(&t.place, &launched, ver);
        }
    }

    /// A setup that is not the signed one (swapped), cut off, larger than
    /// allowed (said so or not): nothing stays, nothing starts.
    #[tokio::test]
    async fn a_swapped_cut_or_oversized_setup_leaves_nothing() {
        let k = key();
        let sums = sums_for(NEW, SETUP);
        let sig = sign(&k, &sums, &stamp_for(NEW, now() - 60, 366));
        let mut swapped = SETUP.to_vec();
        swapped[0] ^= 1;
        let big = vec![b'x'; 2 * 1024 * 1024];
        for (what, reply, want) in [
            ("swapped", Reply::Body(swapped), &[Outcome::Failed][..]),
            ("cut off", Reply::Cut(SETUP.len() + 100, SETUP.to_vec()), &[Outcome::Offline, Outcome::Failed][..]),
            ("larger than allowed", Reply::Body(big), &[Outcome::Failed][..]),
            ("no length, endless", Reply::Endless, &[Outcome::Failed][..]),
            ("not there", Reply::NotFound, &[Outcome::Offline][..]),
        ] {
            let s = release(sums.clone(), Some(sig.clone()), reply);
            let t = setup();
            let (a, launched) = press(&windows(), &src(&s, &[&k], &t.trust), &t.place, false).await;
            assert!(want.contains(&a.outcome), "{what}: {a:?}");
            nothing_left(&t.place, &launched, what);
        }
    }

    /// Not a Windows setup install, no console password, a call going on (or
    /// one beginning during the download): nothing is asked or kept.
    #[tokio::test]
    async fn no_password_a_call_or_another_install_kind_is_refused() {
        let k = key();
        for (what, gate, busy, want) in [
            ("mac app", Gate { kind: InstallKind::MacosApp, password_set: true }, false, Outcome::Unsupported),
            ("docker", Gate { kind: InstallKind::Docker, password_set: true }, false, Outcome::Unsupported),
            ("other", Gate { kind: InstallKind::Other, password_set: true }, false, Outcome::Unsupported),
            ("no password", Gate { kind: InstallKind::WindowsSetup, password_set: false }, false, Outcome::NoPassword),
            ("a call", windows(), true, Outcome::BusyCall),
        ] {
            let s = good(&k);
            let t = setup();
            let (a, launched) = press(&gate, &src(&s, &[&k], &t.trust), &t.place, busy).await;
            assert_eq!(a.outcome, want, "{what}");
            assert!(s.hits.lock().unwrap().is_empty(), "{what}: nothing asked");
            nothing_left(&t.place, &launched, what);
        }
        // A call that begins while the setup downloads: it is not started.
        let s = good(&k);
        let t = setup();
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let launched: Launched = Arc::default();
        let l = launched.clone();
        let busy = || std::future::ready(asked.fetch_add(1, Ordering::SeqCst) > 0);
        let a = run(&windows(), &src(&s, &[&k], &t.trust), &t.place, now(), busy, move |e: &Path, g: &Path| {
            l.lock().unwrap().push((e.to_path_buf(), g.to_path_buf()));
            Ok(())
        })
        .await;
        assert_eq!(a.outcome, Outcome::BusyCall);
        nothing_left(&t.place, &launched, "a call during the download");
        // A setup that does not start: Bageo is not told to close, the
        // download and pending.json go.
        let s = good(&k);
        let t = setup();
        let a = run(&windows(), &src(&s, &[&k], &t.trust), &t.place, now(), || std::future::ready(false), |_: &Path, _: &Path| Err(std::io::Error::other("blocked"))).await;
        assert_eq!(a.outcome, Outcome::Failed);
        let left: Vec<String> = std::fs::read_dir(t.place.updates()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert!(left.is_empty(), "{left:?}");
        // The real check, on a Bageo with no call: not busy.
        let state = crate::calls_http::tests::quick_state(&t.place.data_dir);
        assert!(!crate::calls_http::busy_with_calls(&state).await && !dial_soon(&state));
    }

    /// The two repositories stay apart: the data's source has no program
    /// key, and a program list that redirects into the data's releases is refused.
    #[tokio::test]
    async fn the_data_and_the_program_releases_do_not_mix() {
        let k = key();
        let s = good(&k);
        let t = setup();
        let data_src = s.source().with_trust(t.trust.clone());
        assert!(data_src.program_keys(None).is_empty());
        let (a, launched) = press(&windows(), &data_src, &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Unsigned);
        assert!(s.hits.lock().unwrap().is_empty());
        nothing_left(&t.place, &launched, "the data's source");
        let sums = sums_for(NEW, SETUP);
        let sig = sign(&k, &sums, &stamp_for(NEW, now() - 60, 366));
        let into_packs = Server::start_raw(move |path| match path {
            LATEST_SUMS => Reply::Redirect("https://github.com/h4lo-void/bageo-packs/releases/download/v1/SHA256SUMS.txt".into()),
            p if p.ends_with(SIG2_SUFFIX) => Reply::Body(sig.clone()),
            _ => Reply::Body(sums.clone()),
        });
        let (a, launched) = press(&windows(), &src(&into_packs, &[&k], &t.trust), &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Failed);
        nothing_left(&t.place, &launched, "redirected into the data's releases");
    }

    #[test]
    fn the_checksum_list_names_one_windows_setup() {
        let ok = String::from_utf8(sums_for("2.7.0", SETUP)).unwrap();
        assert_eq!(setup_in_sums(&ok), Ok(("2.7.0".into(), setup_name("2.7.0"), sha(SETUP))));
        let binary = ok.replace(&format!("  {}", setup_name("2.7.0")), &format!(" *{}", setup_name("2.7.0")));
        assert!(setup_in_sums(&binary).is_ok());
        let two = format!("{ok}{}  {}\n", sha(b"x"), setup_name("2.7.1"));
        for (what, text) in [
            ("none", format!("{}  bageo-call-2.7.0-linux-x64.tar.gz\n", sha(b"x"))),
            ("two", two),
            ("a candidate build", format!("{}  bageo-call-2.7.0-1a2b3c4-windows-x64-setup.exe\n", sha(b"x"))),
            ("a path", format!("{}  ../{}\n", sha(b"x"), setup_name("2.7.0"))),
            ("not hex", format!("{}  {}\n", "Z".repeat(64), setup_name("2.7.0"))),
            ("one space", format!("{} {}\n", sha(b"x"), setup_name("2.7.0"))),
        ] {
            assert!(setup_in_sums(&text).is_err(), "{what}");
        }
        assert_eq!(setup_version("bageo-call-10.0.1-windows-x64-setup.exe"), Some("10.0.1"));
        assert_eq!(setup_version("bageo-call-2.7.0-beta-windows-x64-setup.exe"), None);
    }

    /// Start-up clears what an unfinished update left; `pending.json` goes
    /// once this is the version it named, else it stays for the status app.
    #[test]
    fn start_up_clears_unfinished_downloads() {
        let t = setup();
        let dir = t.place.updates();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(t.place.app_dir.join("rollback.new")).unwrap();
        for f in ["incoming-99.1.0.exe.part", "incoming-99.1.0.exe", "setup-99.1.0.log", CLOSING_FILE, ".closing.json.tmp"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let p = Pending { from: "2.6.2".into(), to: "99.1.0".into(), at: 1, sha256: sha(SETUP), file: setup_name("99.1.0") };
        write_pending(&dir, &p).unwrap();
        clear_at_start(&t.place.data_dir, &t.place.app_dir);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, [PENDING_FILE, "setup-99.1.0.log"], "the setup did not finish: pending.json stays");
        assert!(!t.place.app_dir.join("rollback.new").exists());
        assert!(pending_fresh(&dir, 1 + 60) && !pending_fresh(&dir, 1 + PENDING_FRESH_SECS));
        write_pending(&dir, &Pending { to: BAGEO_VERSION.into(), ..p }).unwrap();
        clear_at_start(&t.place.data_dir, &t.place.app_dir);
        assert!(!dir.join(PENDING_FILE).exists(), "this is the version: done");
    }
}
