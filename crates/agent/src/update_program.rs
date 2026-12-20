// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Updating Bageo itself with one press: the Windows setup install,
//! `Bageo.app` on a Mac ([mac]) and the Linux archive with `start.sh`
//! ([linux]), only when the owner asks (`POST /api/updates/apply`,
//! [crate::updates]). Any other install is [Outcome::Unsupported] and keeps
//! the link to the release.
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
//! - Then the setup starts on its own ([SETUP_ARGS]) and, as VS Code's
//!   background update does, only writes the new version beside the running
//!   one, into the program folder's `_` ([crate::update_swap]); Bageo keeps
//!   running and taking calls meanwhile. A setup that fails, is stopped or
//!   does not end within [Waits::stage_for] changes nothing: its stage goes
//!   and Bageo stays as it is ([finish]).
//! - Once the stage is whole: while a call is going on the swap waits (at
//!   most [Waits::postpone_for], then the update is given up). Then the
//!   program files are copied to `{app}\rollback\` (the status app puts them
//!   back when the new version does not come up), `{data}/updates/pending.json`
//!   says what is being installed, and Bageo closes itself: [CLOSING_FILE]
//!   tells the status app to let it close and to close too, and a moment
//!   later ([CLOSE_AFTER]) a last look for calls decides. A call keeps both
//!   running and the swap waits again. None: Bageo closes ([closed]), every
//!   way in (the console, port 80, the phones' Wi-Fi entry) still
//!   listening, and a phone connection that says a call rings or begins
//!   calls the closing off and the call is taken as always ([call_arrives]).
//!   A moment later the swap program starts, the calls are looked at once
//!   more ([leave]) and, still none, Bageo ends at once: only then do the
//!   ways in stop ([gone]) and the program exits. A call found calls the
//!   update off and Bageo stays. (A phone that already sent its `incoming`
//!   answers the call whatever Bageo says, then needs Bageo for its media
//!   connection: so no call is turned away while Bageo can still stay.)
//! - The swap program ([crate::update_swap::apply]) waits for Bageo and the
//!   status app to be gone, renames the staged files into place (a rename
//!   that fails puts the old ones back) and starts the status app again,
//!   with `--after-update` after a swap, which checks the version.
//! - At start-up ([clear_at_start]) unfinished downloads, stages and setups
//!   go; `pending.json` goes once this Bageo is the version it named and no
//!   swap was stopped halfway.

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

#[path = "update_program_linux.rs"]
mod linux;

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
pub(crate) const INCOMING_PREFIX: &str = "incoming-";
/// In the data folder's `updates`, once Bageo closes for its update: the
/// status app lets Bageo close and closes too (desktop/src/update.rs); the
/// swap (Windows, crate::update_swap) removes it once both are gone.
pub(crate) const CLOSING_FILE: &str = "closing.json";
/// How long Bageo stays after its note to the status app, before the last
/// look for calls (on a Mac: after the swap started, so the answer reaches the page).
const CLOSE_AFTER: Duration = Duration::from_secs(3);
/// How the setup is started: no window or question, no restart of Windows,
/// nothing closed by the setup, the new version written beside the running
/// one (`Staging` in desktop/installer/bageo.iss). `/LOG=` follows.
pub(crate) const SETUP_ARGS: [&str; 5] = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCLOSEAPPLICATIONS", "/BAGEOSTAGE=1"];
/// A Windows update between its start and the swap (or its end): no other
/// one is started.
static STAGING: AtomicBool = AtomicBool::new(false);
/// How long Bageo waits for each step of a Windows update after the setup started.
pub(crate) struct Waits {
    /// For the setup to write the stage.
    pub(crate) stage_for: Duration,
    /// How often the setup is looked at.
    pub(crate) poll: Duration,
    /// While a call is going on: how often to look again.
    pub(crate) postpone_every: Duration,
    /// While calls go on: how long before the update is given up.
    pub(crate) postpone_for: Duration,
    /// After [CLOSING_FILE]: before the last look for calls.
    pub(crate) close_after: Duration,
}

const WAITS: Waits = Waits {
    stage_for: Duration::from_secs(10 * 60),
    poll: Duration::from_secs(1),
    postpone_every: Duration::from_secs(30),
    postpone_for: Duration::from_secs(60 * 60),
    close_after: CLOSE_AFTER,
};
/// Between Bageo closing and the last look for calls: a call that was just
/// starting is counted.
const SETTLE: Duration = Duration::from_secs(1);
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
    released_version(name, "-windows-x64-setup.exe")
}

/// The version of a release file `bageo-call-<x.y.z><tail>`, when it is one
/// (a release number, [signing::program_seq]: no candidate build or beta).
fn released_version<'a>(name: &'a str, tail: &str) -> Option<&'a str> {
    let ver = name.strip_prefix("bageo-call-")?.strip_suffix(tail)?;
    signing::program_seq(ver).map(|_| ver)
}

/// The one file of a kind (`what`) a checksum list names, by `version_of`:
/// (version, file, sha256).
fn file_in_sums(text: &str, what: &str, version_of: impl Fn(&str) -> Option<&str>) -> Result<(String, String, String), String> {
    let lines = parse_sums(text).ok_or("the checksum list does not read")?;
    let mut found = lines.into_iter().filter_map(|(sha, name)| version_of(&name).map(|v| (v.to_string(), name.clone(), sha)));
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err(format!("the checksum list names no {what}")),
        (Some(_), Some(_)) => Err(format!("the checksum list names more than one {what}")),
    }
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
    file_in_sums(text, "Windows setup", setup_version)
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
    let (raw, sig, hops) = fetch_sums(client, src).await?;
    let checked = update_trust::update(&trust, |t| -> Result<(String, String, String), Stop> {
        let found = check_sums(src, t, &raw, &sig, now, &pick)?;
        if pack_update::bageo_at_least(&found.0) {
            return Err(stop(Outcome::UpToDate, format!("Bageo {} is not newer than {BAGEO_VERSION}", found.0)));
        }
        if let Some(seq) = signing::program_seq(&found.0) {
            t.see(PROGRAM, seq);
        }
        Ok(found)
    });
    let (version, file, sha256) = checked.map_err(|e| stop(Outcome::Failed, e.to_string()))??;
    let url = src.release_file_url(&hops, SUMS_NAME, &file).ok_or_else(|| stop(Outcome::Failed, "the setup's name is not a file name"))?;
    Ok(Signed { version, file, sha256, url })
}

/// The latest release's [SUMS_NAME] and its `.sig2`, as they come (nothing
/// checked yet), and the addresses asked on the way.
async fn fetch_sums(client: &reqwest::Client, src: &Source) -> Result<(Vec<u8>, Vec<u8>, Vec<Url>), Stop> {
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
    Ok((raw, sig, hops))
}

/// The checksum list `raw` checked with its signature `sig` against the
/// program keys `t` leaves (not expired, not a release lower than one used),
/// and the file `pick` finds in it, of the release the signature carries.
/// Nothing is remembered here.
fn check_sums(src: &Source, t: &update_trust::Trust, raw: &[u8], sig: &[u8], now: i64, pick: &impl Fn(&str) -> Result<(String, String, String), String>) -> Result<(String, String, String), Stop> {
    let stamp = signing::verify_program_file(SUMS_NAME, raw, sig, &src.program_keys(t.statement())).map_err(|e| stop(Outcome::Unsigned, format!("{SUMS_NAME}: {e}")))?;
    signing::check_program_stamp(&stamp, now, t.seen(PROGRAM)).map_err(|e| match e {
        SigError::Expired => stop(Outcome::Stale, format!("{SUMS_NAME}: {e}")),
        e => stop(Outcome::Unsigned, format!("{SUMS_NAME}: {e} (release {}, highest used {})", stamp.seq, t.seen(PROGRAM))),
    })?;
    let text = std::str::from_utf8(raw).map_err(|_| stop(Outcome::Failed, "the checksum list is not text"))?;
    let found = pick(text).map_err(|e| stop(Outcome::Failed, e))?;
    if signing::program_seq(&found.0) != Some(stamp.seq) {
        return Err(stop(Outcome::Unsigned, format!("the signature is for release {}, the list for Bageo {}", stamp.seq, found.0)));
    }
    Ok(found)
}

/// A file can be made in `dir` (what is in it can be renamed there).
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".bageo-write-check-{}", std::process::id()));
    let _ = std::fs::remove_file(&probe);
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Downloads the setup into `{data}/updates/incoming-<ver>.exe` (a Mac's
/// disk image: `.dmg`, the Linux archive: `.tar.gz`): counted,
/// hashed and checked as it comes in, at most `place.max_bytes`, with three
/// times its size free on the disk. Nothing stays behind when it fails.
async fn download(client: &reqwest::Client, src: &Source, s: &Signed, place: &Place) -> Result<PathBuf, Stop> {
    let dir = place.updates();
    std::fs::create_dir_all(&dir).map_err(|e| stop(Outcome::Failed, format!("cannot make {UPDATES_DIR}: {e}")))?;
    let ext = ["dmg", "tar.gz"].into_iter().find(|x| s.file.ends_with(&format!(".{x}"))).unwrap_or("exe");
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

pub(crate) fn read_pending(dir: &Path) -> Option<Pending> {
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

/// Whether Bageo closes for its update, a wake-up for the last look the
/// moment it does, and whether it ends.
struct Closing {
    on: AtomicBool,
    wake: tokio::sync::Notify,
    /// While closing: a call came (true, false), or Bageo already ends (_, true).
    call_or_gone: std::sync::Mutex<(bool, bool)>,
    called: tokio::sync::Notify,
    ends: tokio::sync::Notify,
}

impl Closing {
    const fn new() -> Self {
        Closing {
            on: AtomicBool::new(false),
            wake: tokio::sync::Notify::const_new(),
            call_or_gone: std::sync::Mutex::new((false, false)),
            called: tokio::sync::Notify::const_new(),
            ends: tokio::sync::Notify::const_new(),
        }
    }

    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    fn marks(&self) -> std::sync::MutexGuard<'_, (bool, bool)> {
        self.call_or_gone.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn close(&self) {
        {
            let mut m = self.marks();
            *m = (false, false);
            self.on.store(true, Ordering::SeqCst);
        }
        self.wake.notify_waiters();
    }

    /// Bageo stays after all.
    fn reopen(&self) {
        let mut m = self.marks();
        *m = (false, false);
        self.on.store(false, Ordering::SeqCst);
    }

    /// A phone says a call rings or begins (its `incoming`, a media hello).
    /// While Bageo closes this calls the closing off ([leave] finds it) and
    /// the call is taken as always: true. False only once Bageo ends
    /// ([Closing::commit]), when nothing can take the call any more.
    fn call_arrives(&self) -> bool {
        let mut m = self.marks();
        if !self.is_on() {
            return true;
        }
        if m.1 {
            return false;
        }
        m.0 = true;
        self.called.notify_waiters();
        true
    }

    /// The last step before Bageo ends: true unless a call came while it
    /// closed. From then on [Closing::call_arrives] refuses every call and
    /// the ways in stop ([Closing::gone]).
    fn commit(&self) -> bool {
        {
            let mut m = self.marks();
            if m.0 {
                return false;
            }
            m.1 = true;
        }
        self.ends.notify_waiters();
        true
    }

    /// Ends once a call came while closing (or at once when one already did).
    async fn call_came(&self) {
        let woken = self.called.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        if self.marks().0 {
            return;
        }
        woken.await;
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

    /// Ends once Bageo ends for its update ([Closing::commit]); never while
    /// it only closes.
    async fn gone(&self) {
        let woken = self.ends.notified();
        tokio::pin!(woken);
        woken.as_mut().enable();
        if self.marks().1 {
            return;
        }
        woken.await;
    }
}

static CLOSING: Closing = Closing::new();

/// A phone's call rings or begins (its `incoming`, its media hello). While
/// Bageo closes for its update the closing is called off and the call is
/// taken as always (true); false only in the moment Bageo ends, when no
/// call can be taken.
pub(crate) fn call_arrives() -> bool {
    CLOSING.call_arrives()
}

/// Ends the moment Bageo is to close for its update (no polling): the last
/// look for calls begins ([leave], `cli_main`).
pub(crate) async fn closed() {
    CLOSING.closed().await
}

/// Ends only once Bageo ends for its update, right before the program
/// exits: until then every way in (the console, port 80, the phones' Wi-Fi
/// entry) keeps listening, also while Bageo closes, so that a call that
/// begins meanwhile reaches Bageo and calls the update off.
pub(crate) async fn gone() {
    CLOSING.gone().await
}

/// What ends Bageo for its update: the swap program to start (Windows), the
/// swap that waits for Bageo (Mac), or the swap Bageo makes itself before it
/// starts again (Linux).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Leave {
    Windows { app: PathBuf, updates: PathBuf, version: String },
    Mac { updates: PathBuf, copy: Option<PathBuf> },
    Linux(linux::Plan),
}

static LEAVE: std::sync::Mutex<Option<Leave>> = std::sync::Mutex::new(None);

/// Once Bageo closes for its update, every way in still open: the calls are
/// looked at once more. True when Bageo ends now (the swap program started);
/// false when it stays, the update called off. On Linux, Bageo then puts the
/// new version in place and starts it in this process ([linux::swap_and_restart]):
/// this returns only when that cannot be done.
pub(crate) async fn leave(state: &CallsState) -> bool {
    let plan = LEAVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let linux = match &plan {
        Some(Leave::Linux(p)) => Some(p.clone()),
        _ => None,
    };
    let spawn = |app: PathBuf, updates: PathBuf, version: String| async move {
        let started = tokio::task::spawn_blocking(move || crate::update_swap::spawn_apply(&app, &updates, &version)).await.unwrap_or_else(|e| Err(std::io::Error::other(e)));
        started.map(|mut child| {
            Box::new(move || {
                let _ = child.kill();
                let _ = child.wait();
            }) as CallOff
        })
    };
    let busy = || async { crate::calls_http::busy_with_calls(state).await || dial_soon(state) };
    let ends = leave_in(&CLOSING, SETTLE, plan, spawn, busy).await;
    if let (true, Some(p)) = (ends, linux) {
        // A few renames, then this process becomes the new Bageo: nothing
        // else is left to run on this runtime.
        linux::swap_and_restart(&p);
    }
    ends
}

/// Stops the swap program [leave] started, before it moved anything.
type CallOff<'a> = Box<dyn FnOnce() + Send + 'a>;

/// [leave], step by step: a moment for a call that was just beginning
/// (`settle`, cut short by a call), then the swap program starts (`spawn`,
/// Windows: copying and checking Bageo takes a moment, and a call that
/// begins meanwhile still counts), then the calls are looked at (`busy`)
/// and Bageo ends at once ([leave_with]).
async fn leave_in<'a, F, B>(closing: &Closing, settle: Duration, plan: Option<Leave>, spawn: impl FnOnce(PathBuf, PathBuf, String) -> F, busy: impl FnOnce() -> B) -> bool
where
    F: std::future::Future<Output = std::io::Result<CallOff<'a>>>,
    B: std::future::Future<Output = bool>,
{
    tokio::select! {
        _ = tokio::time::sleep(settle) => {}
        _ = closing.call_came() => {}
    }
    let started = match &plan {
        Some(Leave::Windows { app, updates, version }) => Some(spawn(app.clone(), updates.clone(), version.clone()).await),
        _ => None,
    };
    let busy = busy().await;
    leave_with(closing, plan, started, busy)
}

/// The last step of [leave]: with no call going on (`busy`) and the swap
/// program started (Windows, `started`), Bageo ends ([Closing::commit])
/// unless a call came meanwhile. Otherwise the swap program is stopped, the
/// update called off and Bageo stays.
fn leave_with(closing: &Closing, plan: Option<Leave>, started: Option<std::io::Result<CallOff<'_>>>, busy: bool) -> bool {
    let mut call_off = None;
    let why = match started {
        Some(Err(e)) => format!("the swap program did not start ({e})"),
        started => {
            call_off = started.and_then(Result::ok);
            if busy {
                "a call is going on".to_string()
            } else if closing.commit() {
                return true;
            } else {
                "a call came".to_string()
            }
        }
    };
    if let Some(stop) = call_off {
        stop();
    }
    match plan {
        Some(Leave::Windows { app, updates, .. }) => crate::update_swap::give_up(&app, &updates),
        Some(Leave::Mac { updates, copy }) => {
            close_or_stay(true, false, &updates, copy.as_deref());
        }
        Some(Leave::Linux(p)) => {
            close_or_stay(true, false, &p.updates, Some(&p.stage));
            linux::note_ended(&p.updates, &p.version, Outcome::BusyCall);
        }
        None => {}
    }
    tracing::warn!("program update: {why} as Bageo was to close; the update is called off and Bageo stays");
    closing.reopen();
    false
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
    if STAGING.load(Ordering::SeqCst) || pending_fresh(&place.updates(), now) {
        return Answer::of(Outcome::Busy);
    }
    // A swap that was stopped halfway: the status app offers the version
    // from before; no new setup writes over what it left.
    if place.app_dir.join(crate::update_swap::SWAP_NOTE).exists() {
        tracing::warn!("program update: a swap was stopped before it ended; put the version from before back first");
        return Answer::of(Outcome::Failed);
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
            s
        };
        if busy().await {
            return Err(fail_after(stop(Outcome::BusyCall, "a call began during the download")));
        }
        // A stage left by a setup that was stopped is never used ([finish]).
        let _ = std::fs::remove_dir_all(place.app_dir.join(crate::update_swap::STAGE_DIR));
        let log = place.updates().join(format!("setup-{version}.log"));
        // The setup only writes the stage; Bageo keeps running ([finish]).
        launch(&setup, &log).map_err(|e| fail_after(stop(Outcome::Failed, format!("the setup did not start: {e}"))))?;
        Ok::<String, Stop>(version)
    }
    .await;
    match result {
        Ok(version) => {
            tracing::info!("program update: the setup of Bageo {version} writes it beside this one; Bageo runs on until it is ready");
            Answer { outcome: Outcome::Started, version: Some(version) }
        }
        Err(Stop(outcome, why)) => {
            tracing::warn!("program update: {} ({why})", outcome.code());
            Answer::of(outcome)
        }
    }
}

/// How the wait for a Windows update after its setup started ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finish {
    /// The stage is whole and no call is going on: Bageo closes for the swap.
    Close,
    /// The setup failed, was stopped or did not end in time.
    SetupFailed,
    /// The setup ended without a whole stage of this version.
    NotStaged,
    /// Calls went on for [Waits::postpone_for].
    GaveUp,
    /// The copy to roll back to or a note could not be written.
    Failed,
}

/// The SHA-256 of a file, read in pieces; empty when it cannot be read.
fn file_sha256(path: &Path) -> String {
    use std::io::Read as _;
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return format!("{:x}", hasher.finalize()),
            Ok(n) => hasher.update(&buf[..n]),
            Err(_) => return String::new(),
        }
    }
}

/// After the setup of `version` started ([run]): Bageo keeps running while
/// it writes the stage. `setup` says whether it ended and with what exit
/// code; one that fails, or does not end within [Waits::stage_for]
/// (`stop_setup` then stops it), gives the update up with nothing replaced.
/// A whole stage waits for the calls (`busy`) to end, at most
/// [Waits::postpone_for]; then the copy to roll back to, `pending.json` and
/// [CLOSING_FILE] are written and, after [Waits::close_after], the calls are
/// looked at once more: one going on removes the note (the status app keeps
/// Bageo) and the wait starts again. [Finish::Close]: Bageo closes now.
pub(crate) async fn finish<B: std::future::Future<Output = bool>>(
    place: &Place,
    version: &str,
    waits: &Waits,
    setup: impl Fn() -> Option<Option<i32>>,
    stop_setup: impl FnOnce(),
    busy: impl Fn() -> B,
) -> Finish {
    let updates = place.updates();
    let give_up = |why: &str, f: Finish| {
        tracing::warn!("program update: {why}; nothing was replaced, Bageo stays as it is");
        crate::update_swap::give_up(&place.app_dir, &updates);
        f
    };
    let began = tokio::time::Instant::now();
    let code = loop {
        if let Some(code) = setup() {
            break code;
        }
        if began.elapsed() >= waits.stage_for {
            stop_setup();
            return give_up(&format!("the setup did not end within {} s", waits.stage_for.as_secs()), Finish::SetupFailed);
        }
        tokio::time::sleep(waits.poll).await;
    };
    if code != Some(0) {
        return give_up(&format!("the setup ended with {code:?}"), Finish::SetupFailed);
    }
    if let Err(e) = crate::update_swap::stage_ready(&place.app_dir, version) {
        return give_up(&format!("the setup left no whole stage ({e})"), Finish::NotStaged);
    }
    // What the setup wrote, the moment it ended: the swap takes these files
    // and nothing else, each as it is now.
    if let Err(e) = crate::update_swap::list_stage(&place.app_dir, version).and_then(|l| crate::update_swap::write_stage_list(&updates, &l)) {
        return give_up(&format!("the stage cannot be listed ({e})"), Finish::NotStaged);
    }
    tracing::info!("program update: Bageo {version} is ready beside this one");
    let sha256 = file_sha256(&updates.join(format!("{INCOMING_PREFIX}{version}.exe")));
    let waiting = tokio::time::Instant::now();
    let mut said = false;
    loop {
        if busy().await {
            if waiting.elapsed() >= waits.postpone_for {
                return give_up(&format!("calls went on for {} s", waits.postpone_for.as_secs()), Finish::GaveUp);
            }
            if !said {
                tracing::info!("program update: a call is going on; Bageo {version} goes in once the line is free");
                said = true;
            }
            tokio::time::sleep(waits.postpone_every).await;
            continue;
        }
        if let Err(e) = make_rollback(&place.app_dir) {
            return give_up(&format!("cannot copy the program files to {ROLLBACK_DIR} ({e})"), Finish::Failed);
        }
        let now = chrono::Utc::now().timestamp();
        let pending = Pending { from: BAGEO_VERSION.into(), to: version.into(), at: now, sha256: sha256.clone(), file: setup_name(version) };
        if let Err(e) = write_pending(&updates, &pending) {
            return give_up(&format!("cannot write {PENDING_FILE} ({e})"), Finish::Failed);
        }
        // Its time is now: the status app heeds only a fresh note.
        if let Err(e) = write_closing(&updates, version, now) {
            return give_up(&format!("cannot write {CLOSING_FILE} ({e})"), Finish::Failed);
        }
        tokio::time::sleep(waits.close_after).await;
        if busy().await {
            // The status app sees the note go and keeps Bageo.
            let _ = std::fs::remove_file(updates.join(CLOSING_FILE));
            let _ = std::fs::remove_file(updates.join(PENDING_FILE));
            tracing::info!("program update: a call began as Bageo was to close; it stays and the swap waits");
            continue;
        }
        return Finish::Close;
    }
}

/// Where a Windows update of the Bageo that runs puts its files.
fn windows_place(state: &CallsState) -> Place {
    let app_dir = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
    Place { data_dir: whole_path(Path::new(&state.settings.calls_data_dir)), app_dir: whole_path(&app_dir), max_bytes: MAX_SETUP_BYTES }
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

/// Whether this Bageo updates itself ([offer]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offer {
    /// It does, with one press.
    Yes,
    /// The Linux archive's folder cannot be written: how to update by hand,
    /// and why.
    NotWritable,
    /// Not here: the release page or how to update.
    No,
}

/// Whether this Bageo offers to update itself: a Windows setup install, a
/// Mac app or the Linux archive on a processor a release is built for (and
/// its folder can be written), with a program key that is not revoked.
pub(crate) fn offer(kind: InstallKind) -> Offer {
    if !matches!(kind, InstallKind::WindowsSetup | InstallKind::MacosApp | InstallKind::Linux) {
        return Offer::No;
    }
    let src = Source::program();
    if !update_trust::load(&src.trust_file()).is_ok_and(|t| !src.program_keys(t.statement()).is_empty()) {
        return Offer::No;
    }
    if kind == InstallKind::Linux {
        return linux::offer_here();
    }
    Offer::Yes
}

/// The Linux archive: the name its release files give this processor
/// (`x64`, `arm64`); None for any other install or processor.
pub(crate) fn linux_arch(kind: InstallKind) -> Option<&'static str> {
    (kind == InstallKind::Linux).then(|| linux::tar_arch(std::env::consts::ARCH)).flatten()
}

/// The version whose signed checksum list (the latest release's) names a
/// Linux archive for `arch` ([linux::listed]); None when it names none.
pub(crate) async fn linux_listed(client: &reqwest::Client, src: &Source, arch: &str, now: i64) -> Result<Option<String>, String> {
    linux::listed(client, src, arch, now).await
}

/// How the last update of the Linux archive ended when the new version did
/// not take this one's place: that version and why ([Outcome::code]). The
/// page waiting for the new Bageo says so at once. None while an update is
/// under way (`pending.json`).
pub(crate) fn program_ended(data_dir: &Path) -> Option<(String, String)> {
    let updates = data_dir.join(UPDATES_DIR);
    if updates.join(PENDING_FILE).exists() {
        return None;
    }
    linux::ended(&updates)
}

/// A call-back or errand is due within [DIAL_SOON] (or overdue).
fn dial_soon(state: &CallsState) -> bool {
    let soon = chrono::Utc::now() + chrono::Duration::seconds(i64::try_from(DIAL_SOON.as_secs()).unwrap_or(600));
    state.errands.next_due().is_some_and(|at| at <= soon)
}

/// `POST /api/updates/apply` for `bageo@…`: one program update, in a task of
/// its own so it finishes even when the page stops waiting.
pub(crate) async fn start(state: &CallsState) -> Answer {
    let kind = crate::updates::install_kind();
    let on_mac = kind == InstallKind::MacosApp;
    let mut linux_plan = None;
    let answer = if on_mac {
        mac::start(state).await
    } else if kind == InstallKind::Linux {
        let (answer, plan) = linux::start(state).await;
        linux_plan = plan;
        answer
    } else {
        let state = state.clone();
        let state = state.clone();
        let task = tokio::spawn(async move {
            let gate = Gate { kind: crate::updates::install_kind(), password_set: crate::updates::password_set(&state) };
            let place = windows_place(&state);
            let busy = || {
                let state = state.clone();
                async move { crate::calls_http::busy_with_calls(&state).await || dial_soon(&state) }
            };
            run(&gate, &Source::program(), &place, chrono::Utc::now().timestamp(), busy, launch_setup).await
        });
        task.await.unwrap_or_else(|_| Answer::of(Outcome::Failed))
    };
    if answer.outcome == Outcome::Started && !on_mac && linux_plan.is_none() {
        // The setup writes the stage; Bageo runs on until the swap.
        STAGING.store(true, Ordering::SeqCst);
        let after = state.clone();
        let version = answer.version.clone().unwrap_or_default();
        tokio::spawn(async move {
            let place = windows_place(&after);
            let busy = || {
                let state = after.clone();
                async move { crate::calls_http::busy_with_calls(&state).await || dial_soon(&state) }
            };
            let stop_setup = || {
                if let Some(c) = SETUP.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_mut() {
                    let _ = c.kill();
                }
            };
            let done = finish(&place, &version, &WAITS, || setup_ended().map(|s| s.code()), stop_setup, busy).await;
            if done == Finish::Close {
                *LEAVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Leave::Windows { app: place.app_dir.clone(), updates: place.updates(), version: version.clone() });
                tracing::info!("program update: Bageo closes for the swap to {version}");
                CLOSING.close();
            }
            STAGING.store(false, Ordering::SeqCst);
        });
    } else if answer.outcome == Outcome::Started {
        let after = state.clone();
        let updates = whole_path(Path::new(&after.settings.calls_data_dir)).join(UPDATES_DIR);
        // The new app beside the app (Mac), or the new version unpacked in
        // the program folder (Linux): it goes when Bageo stays.
        let new_copy = match &linux_plan {
            Some(p) => Some(p.stage.clone()),
            None if on_mac => mac::copy_of_this_app(),
            None => None,
        };
        tokio::spawn(async move {
            tokio::time::sleep(CLOSE_AFTER).await;
            let ended = if linux_plan.is_some() { None } else { setup_ended() };
            let busy = crate::calls_http::busy_with_calls(&after).await || dial_soon(&after);
            if let (true, Some(p)) = (busy, &linux_plan) {
                linux::note_ended(&p.updates, &p.version, Outcome::BusyCall);
            }
            if close_or_stay(busy, ended.is_some(), &updates, new_copy.as_deref()) {
                tracing::info!("program update: Bageo closes for its update");
                let plan = match linux_plan {
                    Some(p) => Leave::Linux(p),
                    None => Leave::Mac { updates: updates.clone(), copy: new_copy.clone() },
                };
                *LEAVE.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(plan);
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

/// Right before a Mac's or a Linux Bageo closes for its update (and in
/// [leave] when a call keeps it); nothing has stopped Bageo before this, and
/// nothing does after: the swap only waits for it to end (Linux: Bageo swaps
/// once it ends, [linux::swap_and_restart]). A call that began since the
/// update started keeps Bageo running: its [CLOSING_FILE] goes, so the
/// status app keeps Bageo too. With a new copy (`new_copy`: the new app
/// beside the app, or the Linux version unpacked in the program folder)
/// `pending.json` goes too, which calls the swap off, and so does the new
/// copy. A setup or swap that already ended (whatever its exit code: it ends
/// early only when it fails) keeps Bageo too, and its download and
/// `pending.json` go. True when Bageo is to close.
fn close_or_stay(busy: bool, setup_ended: bool, updates: &Path, new_copy: Option<&Path>) -> bool {
    if !busy && !setup_ended {
        return true;
    }
    let _ = std::fs::remove_file(updates.join(CLOSING_FILE));
    if let Some(copy) = new_copy {
        let _ = std::fs::remove_file(updates.join(PENDING_FILE));
        // The Linux version unpacked goes only from Bageo's own folder.
        let in_work_dir = copy.parent().and_then(Path::file_name) == Some(std::ffi::OsStr::new(linux::WORK_DIR));
        let cleared = if in_work_dir { linux::clear_stage(copy) } else { mac::clear_path(copy) };
        if let Err(e) = cleared {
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
/// Bageo is the version it named and no swap was stopped halfway (else the
/// status app offers to roll back).
pub(crate) fn clear_at_start(data_dir: &Path, app_dir: &Path) {
    let dir = data_dir.join(UPDATES_DIR);
    let _ = std::fs::remove_dir_all(app_dir.join(format!("{ROLLBACK_DIR}.new")));
    if let Some(p) = read_pending(&dir) {
        if app_dir.join(crate::update_swap::SWAP_NOTE).exists() {
            tracing::warn!("program update: the swap to Bageo {} was stopped halfway; Bageo Status offers the version from before", p.to);
        } else if p.to == BAGEO_VERSION {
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
    crate::update_swap::clear_at_start(app_dir, &dir);
    mac::clear_at_start(data_dir, app_dir, chrono::Utc::now().timestamp());
    linux::clear_at_start(data_dir, app_dir, chrono::Utc::now().timestamp());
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

    /// The signed list leads to the setup: downloaded whole and checked and
    /// started with its log to write the new version beside this one; the
    /// release number is remembered. Nothing tells Bageo to close yet, and
    /// nothing is copied or noted before the stage is whole ([finish]).
    #[tokio::test]
    async fn a_signed_newer_release_is_downloaded_kept_and_started() {
        let k = key();
        let s = good(&k);
        let t = setup();
        std::fs::create_dir_all(t.place.app_dir.join("_").join("docs")).unwrap();
        let (a, launched) = press(&windows(), &src(&s, &[&k], &t.trust), &t.place, false).await;
        assert_eq!(a, Answer { outcome: Outcome::Started, version: Some(NEW.into()) });
        let exe = t.place.updates().join(format!("incoming-{NEW}.exe"));
        assert_eq!(std::fs::read(&exe).unwrap(), SETUP);
        assert!(!t.place.updates().join(format!("incoming-{NEW}.exe.part")).exists());
        assert_eq!(*launched.lock().unwrap(), vec![(exe, t.place.updates().join(format!("setup-{NEW}.log")))]);
        assert!(!t.place.app_dir.join("_").exists(), "a stage left from before is not used");
        for f in [PENDING_FILE, CLOSING_FILE] {
            assert!(!t.place.updates().join(f).exists(), "{f}");
        }
        assert!(!t.place.app_dir.join(ROLLBACK_DIR).exists());
        assert_eq!(update_trust::load(&t.trust).unwrap().seen(PROGRAM), signing::program_seq(NEW).unwrap());
        assert_eq!(s.asked(".exe"), 1);
        assert_eq!(a.result_json("bageo@99.1.0"), json!({ "id": "bageo@99.1.0", "result": "started", "version": NEW }));
        let log = t.place.updates().join(format!("setup-{NEW}.log"));
        let mut want_log = std::ffi::OsString::from("/LOG=");
        want_log.push(&log);
        assert_eq!(
            setup_args(&log),
            ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOCLOSEAPPLICATIONS", "/BAGEOSTAGE=1"].map(std::ffi::OsString::from).into_iter().chain([want_log]).collect::<Vec<_>>()
        );
        // A data folder given relative to Bageo's folder: the setup, which
        // runs in a folder of its own, still gets its log's whole path.
        let relative = Path::new("data").join("calls").join(UPDATES_DIR).join("setup-x.log");
        let mut whole = std::ffi::OsString::from("/LOG=");
        whole.push(std::env::current_dir().unwrap().join(&relative));
        assert_eq!(setup_args(&relative).last(), Some(&whole));
        assert!(!CLOSING.is_on(), "only start() closes Bageo, once the stage is whole");
        assert!(setup_ended().is_none(), "no setup started in a test");
    }

    /// The program folder of [setup] with a whole stage of 99.1.0, as the
    /// setup leaves it, and its download.
    fn staged(t: &Setup) {
        let stage = t.place.app_dir.join("_");
        std::fs::create_dir_all(&stage).unwrap();
        for (name, body) in [("agent.exe", "new agent"), ("bageo-status.exe", "new status"), (".bageo-staged", NEW)] {
            std::fs::write(stage.join(name), body).unwrap();
        }
        std::fs::create_dir_all(t.place.updates()).unwrap();
        std::fs::write(t.place.updates().join(format!("incoming-{NEW}.exe")), SETUP).unwrap();
    }

    /// Calls answered one after another (the last one repeats), and how many were asked.
    fn calls(seq: &[bool]) -> (impl Fn() -> std::future::Ready<bool> + '_, Arc<std::sync::atomic::AtomicUsize>) {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let a = asked.clone();
        (
            move || {
                let i = a.fetch_add(1, Ordering::SeqCst);
                std::future::ready(seq[i.min(seq.len() - 1)])
            },
            asked,
        )
    }

    const TEST_WAITS: Waits = Waits {
        stage_for: Duration::from_secs(600),
        poll: Duration::from_secs(1),
        postpone_every: Duration::from_secs(30),
        postpone_for: Duration::from_secs(3600),
        close_after: Duration::from_secs(3),
    };

    /// While the setup writes the stage Bageo runs on; a whole stage waits
    /// for the calls to end (a call that begins in the last moment puts the
    /// close off again), then the copy to roll back to, `pending.json` and
    /// the note to the status app are written and Bageo closes.
    #[tokio::test(start_paused = true)]
    async fn a_whole_stage_waits_for_the_calls_then_bageo_closes() {
        let t = setup();
        staged(&t);
        let looks = std::sync::atomic::AtomicUsize::new(0);
        let setup_state = || (looks.fetch_add(1, Ordering::SeqCst) >= 5).then_some(Some(0));
        // Busy twice, free, then busy again at the last look, then free.
        let (busy, asked) = calls(&[true, true, false, true, false, false]);
        let began = tokio::time::Instant::now();
        let done = finish(&t.place, NEW, &TEST_WAITS, setup_state, || panic!("not stopped"), busy).await;
        assert_eq!(done, Finish::Close);
        assert_eq!(asked.load(Ordering::SeqCst), 6);
        assert!(began.elapsed() >= Duration::from_secs(5 + 2 * 30 + 2 * 3), "{:?}", began.elapsed());
        let updates = t.place.updates();
        let p = read_pending(&updates).unwrap();
        assert_eq!((p.from.as_str(), p.to.as_str(), p.sha256.as_str(), p.file.as_str()), (BAGEO_VERSION, NEW, sha(SETUP).as_str(), setup_name(NEW).as_str()));
        let note: Value = serde_json::from_slice(&std::fs::read(updates.join(CLOSING_FILE)).unwrap()).unwrap();
        assert_eq!(note["to"], NEW);
        let mut kept: Vec<String> = std::fs::read_dir(t.place.app_dir.join(ROLLBACK_DIR)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        kept.sort();
        assert_eq!(kept, ["WebView2Loader.dll", "agent.exe", "bageo-status.exe"]);
        assert_eq!(std::fs::read_to_string(t.place.app_dir.join("agent.exe")).unwrap(), "old agent", "the swap program swaps, not Bageo");
        assert!(t.place.app_dir.join("_").join("agent.exe").exists());
        // The stage as the setup left it, listed for the swap program.
        let list = crate::update_swap::read_stage_list(&updates).unwrap();
        assert_eq!((list.to.as_str(), list.app.as_path()), (NEW, t.place.app_dir.as_path()));
        assert_eq!(list.files.get("agent.exe"), Some(&sha(b"new agent")));
        assert_eq!(list.files.keys().collect::<Vec<_>>(), ["agent.exe", "bageo-status.exe"]);
    }

    /// Calls that go on past [Waits::postpone_for]: the update is given up,
    /// its stage and download go and Bageo was never told to close.
    #[tokio::test(start_paused = true)]
    async fn calls_that_go_on_give_the_update_up() {
        let t = setup();
        staged(&t);
        let (busy, _) = calls(&[true]);
        let done = finish(&t.place, NEW, &TEST_WAITS, || Some(Some(0)), || {}, busy).await;
        assert_eq!(done, Finish::GaveUp);
        let updates = t.place.updates();
        assert!(!t.place.app_dir.join("_").exists());
        for f in [PENDING_FILE.to_string(), CLOSING_FILE.to_string(), format!("incoming-{NEW}.exe"), crate::update_swap::STAGE_LIST.to_string()] {
            assert!(!updates.join(&f).exists(), "{f}");
        }
        assert_eq!(std::fs::read_to_string(t.place.app_dir.join("agent.exe")).unwrap(), "old agent");
    }

    /// A setup stopped, failing or hanging while it writes the stage, or one
    /// that ends without a whole stage: Bageo was never told to close, the
    /// old version runs on and the stage goes.
    #[tokio::test(start_paused = true)]
    async fn a_setup_that_fails_or_hangs_leaves_bageo_as_it_is() {
        for (what, code, mark, want) in [
            ("killed", None, true, Finish::SetupFailed),
            ("failed", Some(5), true, Finish::SetupFailed),
            ("no mark", Some(0), false, Finish::NotStaged),
        ] {
            let t = setup();
            staged(&t);
            if !mark {
                std::fs::remove_file(t.place.app_dir.join("_").join(".bageo-staged")).unwrap();
            }
            let (busy, asked) = calls(&[false]);
            let done = finish(&t.place, NEW, &TEST_WAITS, || Some(code), || panic!("{what}: not stopped"), busy).await;
            assert_eq!(done, want, "{what}");
            assert_eq!(asked.load(Ordering::SeqCst), 0, "{what}");
            assert!(!t.place.app_dir.join("_").exists(), "{what}");
            assert!(!t.place.updates().join(CLOSING_FILE).exists() && !t.place.updates().join(PENDING_FILE).exists(), "{what}");
            assert_eq!(std::fs::read_to_string(t.place.app_dir.join("agent.exe")).unwrap(), "old agent", "{what}");
        }
        let t = setup();
        staged(&t);
        let stopped = std::sync::atomic::AtomicBool::new(false);
        let (busy, _) = calls(&[false]);
        let began = tokio::time::Instant::now();
        let done = finish(&t.place, NEW, &TEST_WAITS, || None, || stopped.store(true, Ordering::SeqCst), busy).await;
        assert_eq!(done, Finish::SetupFailed);
        assert!(stopped.load(Ordering::SeqCst) && began.elapsed() >= TEST_WAITS.stage_for);
        assert!(!t.place.app_dir.join("_").exists());
    }

    /// A swap program that only records it was stopped.
    fn stoppable(stopped: &AtomicBool) -> std::io::Result<CallOff<'_>> {
        Ok(Box::new(move || stopped.store(true, Ordering::SeqCst)))
    }

    fn never_stopped() -> std::io::Result<CallOff<'static>> {
        Ok(Box::new(|| -> () { panic!("not stopped") }))
    }

    /// A call found at the last look calls the update off: the swap program
    /// that started is stopped, the stage and the notes go and Bageo stays.
    /// No call: Bageo ends; a swap program that does not start keeps Bageo too.
    #[tokio::test]
    async fn a_call_found_as_bageo_closes_keeps_it_running() {
        let t = setup();
        let plan = || Leave::Windows { app: t.place.app_dir.clone(), updates: t.place.updates(), version: NEW.into() };
        let one = Closing::new();
        let notes = |t: &Setup| {
            staged(t);
            for f in [PENDING_FILE, CLOSING_FILE] {
                std::fs::write(t.place.updates().join(f), "{}").unwrap();
            }
        };
        notes(&t);
        one.close();
        let stopped = AtomicBool::new(false);
        assert!(!leave_with(&one, Some(plan()), Some(stoppable(&stopped)), true));
        assert!(stopped.load(Ordering::SeqCst), "no swap with a call going on");
        assert!(!one.is_on(), "Bageo stays");
        assert!(!t.place.app_dir.join("_").exists());
        for f in [PENDING_FILE, CLOSING_FILE] {
            assert!(!t.place.updates().join(f).exists(), "{f}");
        }
        // The swap program does not start: Bageo stays the same way.
        notes(&t);
        one.close();
        assert!(!leave_with(&one, Some(plan()), Some(Err(std::io::Error::other("blocked"))), false));
        assert!(!one.is_on() && !t.place.app_dir.join("_").exists());
        // No call: the swap program started and Bageo ends.
        notes(&t);
        one.close();
        assert!(leave_with(&one, Some(plan()), Some(never_stopped()), false));
        assert!(one.is_on() && t.place.app_dir.join("_").exists());
        // A Mac's swap waits for Bageo by itself; a call there removes its notes.
        one.close();
        assert!(leave_with(&one, Some(Leave::Mac { updates: t.place.updates(), copy: None }), None, false));
        one.close();
        assert!(!leave_with(&one, Some(Leave::Mac { updates: t.place.updates(), copy: None }), None, true));
        assert!(!t.place.updates().join(CLOSING_FILE).exists());
    }

    /// A phone's call that rings (or whose media hello comes) while Bageo
    /// closes is taken as always: the phone answers a call it reported
    /// whatever Bageo says, and then needs Bageo. So the closing is called
    /// off: the swap program that already started is stopped, the stage
    /// and notes go. Only once Bageo ends is a call left to the phone.
    #[tokio::test]
    async fn a_call_that_rings_while_bageo_closes_calls_the_closing_off() {
        let t = setup();
        let plan = || Leave::Windows { app: t.place.app_dir.clone(), updates: t.place.updates(), version: NEW.into() };
        let notes = |t: &Setup| {
            staged(t);
            for f in [PENDING_FILE, CLOSING_FILE] {
                std::fs::write(t.place.updates().join(f), "{}").unwrap();
            }
        };
        let one = Closing::new();
        assert!(one.call_arrives(), "not closing: every call as always");
        assert!(one.commit(), "a call before the closing does not count");
        notes(&t);
        one.close();
        assert!(one.call_arrives(), "closing: the call is taken");
        assert!(tokio::time::timeout(Duration::from_millis(50), one.call_came()).await.is_ok(), "the wait for the last look ends at once");
        let stopped = AtomicBool::new(false);
        assert!(!leave_with(&one, Some(plan()), Some(stoppable(&stopped)), false));
        assert!(stopped.load(Ordering::SeqCst), "the swap program that started is stopped");
        assert!(!one.is_on(), "Bageo stays");
        assert!(!t.place.app_dir.join("_").exists());
        for f in [PENDING_FILE, CLOSING_FILE] {
            assert!(!t.place.updates().join(f).exists(), "{f}");
        }
        // Bageo ends: a call after that is left to the phone; Bageo staying
        // after all takes every call again.
        notes(&t);
        one.close();
        assert!(leave_with(&one, Some(plan()), Some(never_stopped()), false));
        assert!(!one.call_arrives());
        one.reopen();
        assert!(one.call_arrives());
        // A Mac's close is called off the same way.
        one.close();
        assert!(one.call_arrives());
        assert!(!leave_with(&one, Some(Leave::Mac { updates: t.place.updates(), copy: None }), None, false));
        assert!(!one.is_on());
    }

    /// Every way in keeps listening while Bageo closes for its update, also
    /// while the swap program is copied and checked (a call that begins then
    /// reaches Bageo and calls the closing off), and stops only the moment
    /// Bageo ends ([gone]); the swap program starts before the last look.
    /// A call that comes before the last look cuts its wait short.
    #[tokio::test(start_paused = true)]
    async fn the_ways_in_stay_open_until_bageo_ends() {
        static ONE: Closing = Closing::new();
        let t = setup();
        let plan = || Some(Leave::Windows { app: t.place.app_dir.clone(), updates: t.place.updates(), version: NEW.into() });
        let ways_in = tokio::spawn(ONE.gone());
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        ONE.close();
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        assert!(!ways_in.is_finished(), "closing: still listening");
        assert!(tokio::time::timeout(Duration::from_millis(1), ONE.gone()).await.is_err(), "closing: still listening");
        // A call rings while the swap program is copied: Bageo stays.
        staged(&t);
        let steps = Mutex::new(Vec::new());
        let stopped = AtomicBool::new(false);
        let began = tokio::time::Instant::now();
        let ends = leave_in(
            &ONE,
            SETTLE,
            plan(),
            |app, updates, version| {
                steps.lock().unwrap().push(format!("swap program {version}"));
                assert_eq!((app, updates), (t.place.app_dir.clone(), t.place.updates()));
                assert!(ONE.call_arrives(), "a call while it is copied is taken");
                std::future::ready(stoppable(&stopped))
            },
            || {
                steps.lock().unwrap().push("last look".to_string());
                std::future::ready(false)
            },
        )
        .await;
        assert!(!ends && stopped.load(Ordering::SeqCst) && !ONE.is_on());
        assert!(began.elapsed() >= SETTLE, "{:?}", began.elapsed());
        assert_eq!(*steps.lock().unwrap(), [format!("swap program {NEW}"), "last look".to_string()]);
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        assert!(!ways_in.is_finished(), "called off: still listening");
        // A call before the last look: the wait ends at once.
        staged(&t);
        ONE.close();
        assert!(ONE.call_arrives());
        let began = tokio::time::Instant::now();
        assert!(!leave_in(&ONE, SETTLE, plan(), |_, _, _| std::future::ready(stoppable(&stopped)), || std::future::ready(false)).await);
        assert!(began.elapsed() < SETTLE);
        // No call: Bageo ends, and only now the ways in stop.
        staged(&t);
        ONE.close();
        assert!(!ways_in.is_finished());
        assert!(leave_in(&ONE, SETTLE, plan(), |_, _, _| std::future::ready(never_stopped()), || std::future::ready(false)).await);
        assert!(tokio::time::timeout(Duration::from_millis(1), ways_in).await.is_ok(), "the ways in stop as Bageo ends");
        assert!(tokio::time::timeout(Duration::from_millis(1), ONE.gone()).await.is_ok());
    }

    /// The last look begins the moment Bageo decides to close, not at the
    /// next tick of a timer (a call could begin in between); one that waits
    /// after the decision begins at once too.
    #[tokio::test(start_paused = true)]
    async fn the_last_look_begins_the_moment_bageo_decides_to_close() {
        static ONE: Closing = Closing::new();
        let waiting = tokio::spawn(ONE.closed());
        for _ in 0..3 {
            tokio::task::yield_now().await;
        }
        assert!(!waiting.is_finished() && !ONE.is_on());
        ONE.close();
        // On the paused clock any timer the wait used would fire after this one.
        assert!(tokio::time::timeout(Duration::from_millis(1), waiting).await.is_ok(), "begun without waiting for a timer");
        assert!(tokio::time::timeout(Duration::from_millis(1), ONE.closed()).await.is_ok(), "already closing");
    }

    /// Right before the program ends for its update, a call going on is
    /// looked for once more on the real state (none here: it ends).
    #[tokio::test]
    async fn the_last_look_before_closing_finds_no_call() {
        let t = setup();
        let state = crate::calls_http::tests::quick_state(&t.place.data_dir);
        assert!(!crate::calls_http::busy_with_calls(&state).await && !dial_soon(&state));
        assert!(leave_with(&Closing::new(), None, None, false));
    }

    /// A phone that reported a ringing call (`incoming`, not cancelled) or
    /// says it is on a call keeps Bageo from closing for its update.
    #[tokio::test]
    async fn a_phone_ringing_or_on_a_call_is_busy() {
        let t = setup();
        let state = crate::calls_http::tests::quick_state(&t.place.data_dir);
        let serial = "phone-update-busy-check";
        let (sink, _phone) = crate::callback::test_socket::phone_socket().await;
        state.phones.connected(serial, sink, &json!({ "type": "hello", "mode": "CONTROL_IDLE" }));
        crate::appointments::clear_phone_incoming(serial);
        crate::appointments::note_phone_in_call(serial, false);
        assert!(!crate::calls_http::busy_with_calls(&state).await);
        crate::appointments::note_phone_incoming(serial);
        assert!(crate::calls_http::busy_with_calls(&state).await, "a ringing call reported by the phone");
        crate::appointments::clear_phone_incoming(serial);
        assert!(!crate::calls_http::busy_with_calls(&state).await);
        crate::appointments::note_phone_in_call(serial, true);
        assert!(crate::calls_http::busy_with_calls(&state).await, "the phone says it is on a call");
        crate::appointments::note_phone_in_call(serial, false);
        assert!(!crate::calls_http::busy_with_calls(&state).await);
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
        assert_eq!((offer(InstallKind::Other), offer(InstallKind::Docker), offer(InstallKind::PhoneStandalone)), (Offer::No, Offer::No, Offer::No));
        let with_key = if pack_update::PROGRAM_KEYS.is_empty() { Offer::No } else { Offer::Yes };
        assert_eq!(offer(InstallKind::WindowsSetup), with_key);
        assert_eq!(offer(InstallKind::MacosApp), with_key);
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
        // This version, but the swap was stopped halfway (its note is there):
        // pending.json stays, so that the status app offers the version from before.
        write_pending(&dir, &Pending { to: BAGEO_VERSION.into(), ..p }).unwrap();
        std::fs::write(t.place.app_dir.join(crate::update_swap::SWAP_NOTE), "{}").unwrap();
        clear_at_start(&t.place.data_dir, &t.place.app_dir);
        assert!(dir.join(PENDING_FILE).exists(), "a swap stopped halfway is not done");
        std::fs::remove_file(t.place.app_dir.join(crate::update_swap::SWAP_NOTE)).unwrap();
        clear_at_start(&t.place.data_dir, &t.place.app_dir);
        assert!(!dir.join(PENDING_FILE).exists(), "this is the version: done");
    }

    /// A swap stopped halfway (its note in the program folder): no new
    /// update starts over what it left until the version from before is back.
    #[tokio::test]
    async fn no_update_starts_over_a_swap_stopped_halfway() {
        let k = key();
        let s = good(&k);
        let t = setup();
        std::fs::write(t.place.app_dir.join(crate::update_swap::SWAP_NOTE), "{}").unwrap();
        let (a, launched) = press(&windows(), &src(&s, &[&k], &t.trust), &t.place, false).await;
        assert_eq!(a.outcome, Outcome::Failed);
        assert_eq!(s.asked(".exe"), 0);
        nothing_left(&t.place, &launched, "a swap stopped halfway");
    }
}
