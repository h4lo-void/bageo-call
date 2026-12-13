// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Updating `Bageo.app` on a Mac with one press ([super]): the same checks
//! and the same signed list as the Windows setup, then the release's disk
//! image for this Mac (`bageo-call-<x.y.z>-macos-<arm64|x64>.dmg`, picked by
//! `std::env::consts::ARCH`, [dmg_in_sums]).
//!
//! - Not started when the system runs the app from a temporary copy
//!   ([Outcome::Translocated]: opened from the disk image or Downloads, it
//!   has to be moved to Applications first) or when the folder holding the
//!   app cannot be written ([Outcome::NotWritable]).
//! - The image is opened only once its checksum is the signed one
//!   (`hdiutil attach -nobrowse -readonly`, at `{data}/updates/mnt-<ver>`);
//!   its `Bageo.app` is copied with `ditto` beside the app (`.Bageo.app.new`:
//!   the same disk, so the swap is a rename), the image is closed again and
//!   the copy checked with `codesign`.
//! - `pending.json` as on Windows, then [SWAP_SCRIPT] on its own: it stops
//!   Bageo and the status app that started it, renames the app to
//!   `Bageo.app.old` (one kept), the copy to `Bageo.app`, checks it with
//!   `codesign` (else the old one goes back) and opens it again. The status
//!   app checks the version and offers to put `Bageo.app.old` back
//!   (desktop/src/update.rs). The data folder is outside the app.
//! - Every program is started by its full path, its arguments passed as
//!   arguments, never as a line of shell.
//! - At start-up ([clear_at_start]) a copy or an open image an update left
//!   goes, unless that update was started a moment ago.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bageo_packs::signing;

use super::{
    download, fetch_signed_with, parse_sums, pending_fresh, stop, write_pending, Answer, Outcome, Pending, Place, Running, Stop, BAGEO_VERSION, DOWNLOAD_TIMEOUT, MAX_SETUP_BYTES,
    PENDING_FILE, SUMS_TIMEOUT, UPDATES_DIR,
};
use crate::calls_http::CallsState;
use crate::pack_update::{self, Source};

/// The app in the release's disk image.
const APP_NAME: &str = "Bageo.app";
/// The status app inside it, which starts Bageo.
const STATUS_EXE: &str = "bageo-status";
/// A folder of the path the system runs a translocated app from.
const TRANSLOCATION: &str = "AppTranslocation";
/// In `{data}/updates`: where the image is opened, and the swap's script.
const MOUNT_PREFIX: &str = "mnt-";
const SWAP_FILE: &str = "bageo-swap.sh";
const HDIUTIL: &str = "/usr/bin/hdiutil";
const DITTO: &str = "/usr/bin/ditto";
const CODESIGN: &str = "/usr/bin/codesign";
#[cfg(unix)]
const PS: &str = "/bin/ps";
#[cfg(unix)]
const SH: &str = "/bin/sh";

/// Run by [SH] on its own with the arguments of [Swap::args].
pub(super) const SWAP_SCRIPT: &str = r#"#!/bin/sh
# Bageo's update on a Mac (crates/agent/src/update_program_mac.rs): once Bageo
# has ended, puts the new Bageo.app in place of the old one and opens it.
# Arguments: Bageo's process, the status app's (0: none), the app, the new
# copy beside it, where the old one is kept, what to open again (app: the
# app, as the status app started Bageo; bageo: Bageo itself), Bageo inside
# the app, its working folder, the update's pending.json.
set -u
pid=$1 status=$2 app=$3 new=$4 old=$5 how=$6 exe=$7 cwd=$8 pending=$9

say() { echo "$(/bin/date '+%Y-%m-%d %H:%M:%S') $*"; }
gone() { ! /bin/kill -0 "$1" 2>/dev/null; }
wait_gone() {
  n=0
  while ! gone "$1"; do
    [ "$n" -ge "$2" ] && return 1
    /bin/sleep 1
    n=$((n + 1))
  done
  return 0
}
end() {
  [ "$1" -gt 0 ] || return 0
  /bin/kill -TERM "$1" 2>/dev/null
  wait_gone "$1" 30 && return 0
  /bin/kill -KILL "$1" 2>/dev/null
  wait_gone "$1" 10
}
reopen() {
  if [ "$how" = app ]; then
    /usr/bin/open "$app" --args --after-update
  else
    cd "$cwd" && "$app/$exe" </dev/null &
  fi
}
give_up() {
  say "$1; the version from before stays"
  /bin/rm -f "$pending"
  /bin/rm -rf "$new"
  reopen
  exit 1
}

/bin/sleep 3
end "$status" || give_up "the status app did not end"
end "$pid" || give_up "Bageo did not end"
if [ -e "$old" ] || [ -L "$old" ]; then
  /bin/rm -rf "$old" || give_up "cannot remove the app kept from before"
fi
/bin/mv "$app" "$old" || give_up "cannot move the app aside"
if ! /bin/mv "$new" "$app"; then
  /bin/mv "$old" "$app"
  give_up "cannot move the new app in place"
fi
if ! /usr/bin/codesign --verify --deep --strict "$app"; then
  /bin/mv "$app" "$new" && /bin/mv "$old" "$app"
  give_up "the new app's signature does not check out"
fi
say "Bageo.app replaced; the one from before is kept beside it"
reopen
"#;

/// The name a release gives the disk image for this processor
/// (`std::env::consts::ARCH`); None for any other.
fn dmg_arch(arch: &str) -> Option<&'static str> {
    match arch {
        "aarch64" => Some("arm64"),
        "x86_64" => Some("x64"),
        _ => None,
    }
}

/// The disk image's file name in Bageo's release `ver`.
#[cfg(test)]
fn dmg_name(ver: &str, arch: &str) -> String {
    format!("bageo-call-{ver}-macos-{arch}.dmg")
}

/// The version of a disk image's file name for `arch`, when it is one (`x.y.z`).
fn dmg_version<'a>(name: &'a str, arch: &str) -> Option<&'a str> {
    let ver = name.strip_prefix("bageo-call-")?.strip_suffix(&format!("-macos-{arch}.dmg"))?;
    signing::program_seq(ver).map(|_| ver)
}

/// The one disk image for `arch` a checksum list names: (version, file, sha256).
fn dmg_in_sums(text: &str, arch: &str) -> Result<(String, String, String), String> {
    let lines = parse_sums(text).ok_or("the checksum list does not read")?;
    let mut found = lines.into_iter().filter_map(|(sha, name)| dmg_version(&name, arch).map(|v| (v.to_string(), name.clone(), sha)));
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one),
        (None, _) => Err(format!("the checksum list names no disk image for macos-{arch}")),
        (Some(_), Some(_)) => Err(format!("the checksum list names more than one disk image for macos-{arch}")),
    }
}

/// The version an app's `Info.plist` gives (`CFBundleShortVersionString`).
fn bundle_version(plist: &str) -> Option<&str> {
    let (_, rest) = plist.split_once("<key>CFBundleShortVersionString</key>")?;
    let rest = rest.trim_start().strip_prefix("<string>")?;
    let (ver, _) = rest.split_once("</string>")?;
    Some(ver.trim())
}

/// The app a program in `exe_dir` belongs to (`<…>.app/Contents/MacOS`).
fn app_of(exe_dir: &Path) -> Option<PathBuf> {
    let contents = exe_dir.parent()?;
    let app = contents.parent()?;
    let ok = exe_dir.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension().is_some_and(|e| e == "app");
    ok.then(|| app.to_path_buf())
}

/// Beside the app: the new copy (hidden) while it waits to be swapped in.
fn new_copy(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(format!(".{}.new", app.file_name()?.to_string_lossy())))
}

/// Beside the app: the one from before the last update.
fn old_copy(app: &Path) -> Option<PathBuf> {
    Some(app.parent()?.join(format!("{}.old", app.file_name()?.to_string_lossy())))
}

/// The system runs the app from a temporary, read-only copy.
fn translocated(app: &Path) -> bool {
    app.components().any(|c| c.as_os_str() == TRANSLOCATION)
}

/// A file can be made in `dir` (the app can be renamed there).
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".bageo-write-check-{}", std::process::id()));
    let _ = std::fs::remove_file(&probe);
    let ok = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// `comm` of the process that started Bageo is the status app of `app`.
fn is_status_app(comm: &str, app: &Path) -> bool {
    Path::new(comm.trim()) == app.join("Contents").join("MacOS").join(STATUS_EXE)
}

/// The status app of `app` when it started this Bageo: its process.
#[cfg(unix)]
fn parent_status(app: &Path) -> Option<u32> {
    let ppid = std::os::unix::process::parent_id();
    if ppid <= 1 {
        return None;
    }
    let out = Command::new(PS).args(["-o", "comm=", "-p"]).arg(ppid.to_string()).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    is_status_app(&String::from_utf8_lossy(&out.stdout), app).then_some(ppid)
}

#[cfg(not(unix))]
fn parent_status(_app: &Path) -> Option<u32> {
    None
}

/// What the swap is given ([SWAP_SCRIPT]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Swap {
    /// This Bageo's process.
    pub(super) pid: u32,
    /// The status app that started it: stopped too, and the app is opened
    /// again; without one Bageo itself is started again.
    pub(super) status_pid: Option<u32>,
    pub(super) app: PathBuf,
    pub(super) new: PathBuf,
    pub(super) old: PathBuf,
    /// Bageo inside the app (`Contents/MacOS/agent`).
    pub(super) exe: PathBuf,
    /// Bageo's working folder.
    pub(super) cwd: PathBuf,
    pub(super) pending: PathBuf,
    pub(super) script: PathBuf,
    pub(super) log: PathBuf,
}

impl Swap {
    fn args(&self) -> Vec<std::ffi::OsString> {
        let how = if self.status_pid.is_some() { "app" } else { "bageo" };
        vec![
            self.pid.to_string().into(),
            self.status_pid.unwrap_or(0).to_string().into(),
            self.app.clone().into(),
            self.new.clone().into(),
            self.old.clone().into(),
            how.into(),
            self.exe.clone().into(),
            self.cwd.clone().into(),
            self.pending.clone().into(),
        ]
    }
}

/// What the update asks of the Mac ([Mac]; the tests play it).
pub(super) trait System {
    /// Opens the disk image `dmg` read-only at `at`, out of Finder's sight.
    fn attach(&self, dmg: &Path, at: &Path) -> io::Result<()>;
    fn detach(&self, at: &Path) -> io::Result<()>;
    /// Copies the app `from` to `to` (a new path), as a whole.
    fn copy(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// The app's code signature checks out.
    fn verify(&self, app: &Path) -> io::Result<()>;
    /// Starts [SWAP_SCRIPT] on its own.
    fn swap(&self, s: &Swap) -> io::Result<()>;
}

/// The Mac's own tools.
pub(super) struct Mac;

fn run_tool(cmd: &mut Command) -> io::Result<()> {
    let out = cmd.stdin(Stdio::null()).output()?;
    if out.status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{} ({})", out.status, String::from_utf8_lossy(&out.stderr).trim())))
    }
}

impl System for Mac {
    fn attach(&self, dmg: &Path, at: &Path) -> io::Result<()> {
        run_tool(Command::new(HDIUTIL).args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(at).arg(dmg))
    }

    fn detach(&self, at: &Path) -> io::Result<()> {
        run_tool(Command::new(HDIUTIL).arg("detach").arg(at)).or_else(|_| run_tool(Command::new(HDIUTIL).args(["detach", "-force"]).arg(at)))
    }

    fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        run_tool(Command::new(DITTO).arg(from).arg(to))
    }

    fn verify(&self, app: &Path) -> io::Result<()> {
        run_tool(Command::new(CODESIGN).args(["--verify", "--deep", "--strict"]).arg(app))
    }

    fn swap(&self, s: &Swap) -> io::Result<()> {
        start_swap(s)
    }
}

/// Writes [SWAP_SCRIPT] (only its owner may read or run it) and starts it in
/// a process group of its own, so it outlives Bageo; its output goes to the log.
#[cfg(unix)]
fn start_swap(s: &Swap) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    let _ = std::fs::remove_file(&s.script);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o700).open(&s.script)?;
    f.write_all(SWAP_SCRIPT.as_bytes())?;
    f.sync_all()?;
    drop(f);
    let log = std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&s.log)?;
    Command::new(SH)
        .arg(&s.script)
        .args(s.args())
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .current_dir("/")
        .process_group(0)
        .spawn()
        .map(|_| ())
}

#[cfg(not(unix))]
fn start_swap(_s: &Swap) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "only a Mac swaps its app"))
}

/// Who presses, on this Mac.
pub(super) struct Here {
    pub(super) password_set: bool,
    /// `std::env::consts::ARCH`.
    pub(super) arch: &'static str,
    pub(super) pid: u32,
    pub(super) status_pid: Option<u32>,
    /// Bageo inside the app (`Contents/MacOS/agent`).
    pub(super) exe: PathBuf,
    pub(super) cwd: PathBuf,
}

/// Copies the image's app to `to`: a real folder, never a link.
fn copy_app(sys: &impl System, from: &Path, to: &Path) -> io::Result<()> {
    if !std::fs::symlink_metadata(from).is_ok_and(|m| m.is_dir()) {
        return Err(io::Error::other(format!("the disk image has no {APP_NAME}")));
    }
    sys.copy(from, to)
}

/// One press on a Mac, start to end: the checks, the signed list, the disk
/// image, the copy beside the app, `pending.json`, then the swap. `busy` is
/// asked before anything and again once the image is in.
pub(super) async fn run<B: std::future::Future<Output = bool>>(here: &Here, src: &Source, place: &Place, now: i64, busy: impl Fn() -> B, sys: &impl System) -> Answer {
    let Some(app) = app_of(&place.app_dir) else { return Answer::of(Outcome::Unsupported) };
    let Some(arch) = dmg_arch(here.arch) else { return Answer::of(Outcome::Unsupported) };
    let (Some(parent), Some(new), Some(old)) = (app.parent(), new_copy(&app), old_copy(&app)) else { return Answer::of(Outcome::Unsupported) };
    if !here.password_set {
        return Answer::of(Outcome::NoPassword);
    }
    if !src.is_program() {
        return Answer::of(Outcome::Unsigned);
    }
    if translocated(&app) {
        return Answer::of(Outcome::Translocated);
    }
    if !writable(parent) {
        return Answer::of(Outcome::NotWritable);
    }
    if busy().await {
        return Answer::of(Outcome::BusyCall);
    }
    let Some(_one) = Running::take() else { return Answer::of(Outcome::Busy) };
    let updates = place.updates();
    if pending_fresh(&updates, now) {
        return Answer::of(Outcome::Busy);
    }
    let result = async {
        let client = pack_update::client_with(DOWNLOAD_TIMEOUT).map_err(|e| stop(Outcome::Offline, format!("no HTTP client ({e})")))?;
        let signed = match tokio::time::timeout(SUMS_TIMEOUT, fetch_signed_with(&client, src, now, |t| dmg_in_sums(t, arch))).await {
            Ok(r) => r?,
            Err(_) => return Err(stop(Outcome::Offline, format!("no answer within {} s", SUMS_TIMEOUT.as_secs()))),
        };
        let version = signed.version.clone();
        let dmg = match tokio::time::timeout(DOWNLOAD_TIMEOUT, download(&client, src, &signed, place)).await {
            Ok(r) => r?,
            Err(_) => return Err(stop(Outcome::Offline, format!("the disk image did not come within {} s", DOWNLOAD_TIMEOUT.as_secs()))),
        };
        let fail_after = |s: Stop| {
            let _ = std::fs::remove_file(&dmg);
            let _ = std::fs::remove_file(updates.join(PENDING_FILE));
            let _ = std::fs::remove_dir_all(&new);
            s
        };
        if busy().await {
            return Err(fail_after(stop(Outcome::BusyCall, "a call began during the download")));
        }
        let size = std::fs::metadata(&dmg).map(|m| m.len()).unwrap_or(place.max_bytes);
        if crate::backup::free_space(parent).is_some_and(|free| free < size.saturating_mul(3)) {
            return Err(fail_after(stop(Outcome::NoSpace, format!("{} bytes free needed beside the app", size.saturating_mul(3)))));
        }
        let _ = std::fs::remove_dir_all(&new);
        let mount = updates.join(format!("{MOUNT_PREFIX}{version}"));
        std::fs::create_dir_all(&mount).map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot make {}: {e}", mount.display()))))?;
        if let Err(e) = sys.attach(&dmg, &mount) {
            let _ = std::fs::remove_dir(&mount);
            return Err(fail_after(stop(Outcome::Failed, format!("the disk image did not open: {e}"))));
        }
        let copied = copy_app(sys, &mount.join(APP_NAME), &new);
        if let Err(e) = sys.detach(&mount) {
            tracing::warn!("program update: the disk image did not close ({e})");
        }
        let _ = std::fs::remove_dir(&mount);
        let _ = std::fs::remove_file(&dmg);
        copied.map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot copy the new app: {e}"))))?;
        sys.verify(&new).map_err(|e| fail_after(stop(Outcome::Failed, format!("the new app's signature does not check out: {e}"))))?;
        if !new.join(&here.exe).is_file() || !new.join("Contents").join("MacOS").join(STATUS_EXE).is_file() {
            return Err(fail_after(stop(Outcome::Failed, "the new app has no Bageo in it")));
        }
        let plist = std::fs::read_to_string(new.join("Contents").join("Info.plist")).unwrap_or_default();
        if bundle_version(&plist) != Some(version.as_str()) {
            return Err(fail_after(stop(Outcome::Failed, format!("the new app is not Bageo {version} ({:?})", bundle_version(&plist)))));
        }
        let pending = Pending { from: BAGEO_VERSION.into(), to: version.clone(), at: now, sha256: signed.sha256.clone(), file: signed.file.clone() };
        write_pending(&updates, &pending).map_err(|e| fail_after(stop(Outcome::Failed, format!("cannot write {PENDING_FILE}: {e}"))))?;
        let swap = Swap {
            pid: here.pid,
            status_pid: here.status_pid,
            app: app.clone(),
            new: new.clone(),
            old,
            exe: here.exe.clone(),
            cwd: here.cwd.clone(),
            pending: updates.join(PENDING_FILE),
            script: updates.join(SWAP_FILE),
            log: updates.join(format!("swap-{version}.log")),
        };
        sys.swap(&swap).map_err(|e| fail_after(stop(Outcome::Failed, format!("the swap did not start: {e}"))))?;
        Ok::<String, Stop>(version)
    }
    .await;
    match result {
        Ok(version) => {
            tracing::info!("program update: Bageo.app {version} is beside the app; Bageo closes and comes back as {version}");
            Answer { outcome: Outcome::Started, version: Some(version) }
        }
        Err(Stop(outcome, why)) => {
            tracing::warn!("program update: {} ({why})", outcome.code());
            Answer::of(outcome)
        }
    }
}

/// `POST /api/updates/apply` for `bageo@…` on a Mac app.
pub(super) async fn start(state: &CallsState) -> Answer {
    let state = state.clone();
    let task = tokio::spawn(async move {
        let exe = std::env::current_exe().ok();
        let app_dir = exe.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
        let exe_name = exe.as_deref().and_then(Path::file_name).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("agent"));
        let here = Here {
            password_set: crate::updates::password_set(&state),
            arch: std::env::consts::ARCH,
            pid: std::process::id(),
            status_pid: app_of(&app_dir).as_deref().and_then(parent_status),
            exe: Path::new("Contents").join("MacOS").join(exe_name),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
        };
        // The swap runs from `/`: every path it is given is a whole one.
        let data_dir = std::path::absolute(&state.settings.calls_data_dir).unwrap_or_else(|_| PathBuf::from(&state.settings.calls_data_dir));
        let place = Place { data_dir, app_dir, max_bytes: MAX_SETUP_BYTES };
        let busy = || {
            let state = state.clone();
            async move { crate::calls_http::busy_with_calls(&state).await || super::dial_soon(&state) }
        };
        run(&here, &Source::program(), &place, chrono::Utc::now().timestamp(), busy, &Mac).await
    });
    task.await.unwrap_or_else(|_| Answer::of(Outcome::Failed))
}

/// At start-up, unless an update was started a moment ago: the new copy
/// beside the app, the swap's script and an image left open go (an open one
/// is closed first; a folder that is not empty stays).
pub(super) fn clear_at_start(data_dir: &Path, app_dir: &Path, now: i64) {
    let updates = data_dir.join(UPDATES_DIR);
    if pending_fresh(&updates, now) {
        return;
    }
    clear_leftovers(&updates, app_of(app_dir).as_deref(), &|at: &Path| {
        if cfg!(target_os = "macos") && is_mount(at) {
            let _ = Mac.detach(at);
        }
    });
}

/// Something is mounted at `dir` (it is on another disk than its folder).
#[cfg(unix)]
fn is_mount(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let parent = dir.parent().unwrap_or(dir);
    matches!((std::fs::metadata(dir), std::fs::metadata(parent)), (Ok(a), Ok(b)) if a.dev() != b.dev())
}

#[cfg(not(unix))]
fn is_mount(_dir: &Path) -> bool {
    false
}

fn clear_leftovers(updates: &Path, app: Option<&Path>, detach: &dyn Fn(&Path)) {
    if let Some(new) = app.and_then(new_copy) {
        let _ = std::fs::remove_dir_all(new);
    }
    let _ = std::fs::remove_file(updates.join(SWAP_FILE));
    let Ok(rd) = std::fs::read_dir(updates) else { return };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with(MOUNT_PREFIX) && e.file_type().is_ok_and(|t| t.is_dir()) {
            detach(&e.path());
            let _ = std::fs::remove_dir(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_update::tests::{tmp, Dir, Reply, Server};
    use crate::update_trust::{self, PROGRAM};
    use bageo_packs::signing::{new_seed, public_key_of, Seed, SIG2_SUFFIX};
    use sha2::{Digest, Sha256};
    use std::sync::Mutex;

    const LATEST_SUMS: &str = "/h4lo-void/bageo-call/releases/latest/download/SHA256SUMS.txt";
    const TAG: &str = "/h4lo-void/bageo-call/releases/download/v99.1.0/";
    const NEW: &str = "99.1.0";
    const ARM: &[u8] = b"this plays the arm64 disk image of Bageo 99.1.0";
    const INTEL: &[u8] = b"this plays the x64 disk image of Bageo 99.1.0";
    const SUMS_NAME: &str = super::super::SUMS_NAME;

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

    /// A checksum list as the release workflow writes it: both disk images,
    /// the Windows setup and the Linux archive.
    fn sums() -> Vec<u8> {
        format!(
            "{}  bageo-call-{NEW}-linux-x64.tar.gz\n{}  {}\n{}  {}\n{}  bageo-call-{NEW}-windows-x64-setup.exe\n",
            sha(b"tar"),
            sha(ARM),
            dmg_name(NEW, "arm64"),
            sha(INTEL),
            dmg_name(NEW, "x64"),
            sha(b"exe")
        )
        .into_bytes()
    }

    fn sign(k: &Key, body: &[u8], ver: &str) -> Vec<u8> {
        let st = signing::program_stamp(ver, now() - 60, 366).unwrap();
        signing::sign_program_file(&k.seed, SUMS_NAME, body, &st).unwrap().into_bytes()
    }

    /// Bageo's latest release, its list signed with `sig`; each image once.
    fn release(sig: Option<Vec<u8>>, arm: Vec<u8>) -> Server {
        let sums = sums();
        let images = Mutex::new(vec![(dmg_name(NEW, "arm64"), arm), (dmg_name(NEW, "x64"), INTEL.to_vec())]);
        Server::start_raw(move |path| {
            if path == LATEST_SUMS {
                Reply::Redirect(format!("{TAG}{SUMS_NAME}"))
            } else if path == format!("{TAG}{SUMS_NAME}") {
                Reply::Body(sums.clone())
            } else if path == format!("{TAG}{SUMS_NAME}{SIG2_SUFFIX}") {
                sig.clone().map_or(Reply::NotFound, Reply::Body)
            } else if let Some(name) = path.strip_prefix(TAG) {
                let mut images = images.lock().unwrap();
                match images.iter().position(|(n, _)| n == name) {
                    Some(i) => Reply::Body(images.remove(i).1),
                    None => Reply::NotFound,
                }
            } else {
                Reply::NotFound
            }
        })
    }

    fn good(k: &Key) -> Server {
        release(Some(sign(k, &sums(), NEW)), ARM.to_vec())
    }

    /// A Mac's folders: `Applications/Bageo.app` (Bageo and its status app
    /// inside), the data folder elsewhere.
    struct Setup {
        d: Dir,
        place: Place,
        app: PathBuf,
        trust: PathBuf,
    }

    fn setup_in(parts: &[&str]) -> Setup {
        let d = tmp();
        let mut apps = d.0.clone();
        for p in parts {
            apps = apps.join(p);
        }
        let app = apps.join(APP_NAME);
        let macos = app.join("Contents").join("MacOS");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::write(macos.join("agent"), "old agent").unwrap();
        std::fs::write(macos.join(STATUS_EXE), "old status").unwrap();
        let data_dir = d.0.join("Library").join("Bageo").join("data").join("calls");
        std::fs::create_dir_all(&data_dir).unwrap();
        let place = Place { data_dir, app_dir: macos, max_bytes: 1024 * 1024 };
        let trust = d.0.join(update_trust::FILE);
        Setup { d, place, app, trust }
    }

    fn setup() -> Setup {
        setup_in(&["Applications"])
    }

    fn src(s: &Server, k: &Key, trust: &Path) -> Source {
        Source::local_program(s.port).with_program_keys(vec![k.public]).with_trust(trust.to_path_buf())
    }

    fn here(arch: &'static str) -> Here {
        Here { password_set: true, arch, pid: 4242, status_pid: Some(4241), exe: Path::new("Contents").join("MacOS").join("agent"), cwd: PathBuf::from("/tmp") }
    }

    /// Plays the Mac: an image holds a `Bageo.app` with the new programs.
    #[derive(Default)]
    struct Fake {
        calls: Mutex<Vec<String>>,
        swaps: Mutex<Vec<Swap>>,
        empty_image: bool,
        bad_signature: bool,
        /// The version the image's app says, else [NEW].
        app_version: Option<&'static str>,
        opened: Mutex<Vec<Vec<u8>>>,
    }

    fn plist(ver: &str) -> String {
        format!("<?xml version=\"1.0\"?>\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleName</key><string>Bageo</string>\n  <key>CFBundleShortVersionString</key><string>{ver}</string>\n</dict>\n</plist>\n")
    }

    fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
        std::fs::create_dir_all(to)?;
        for e in std::fs::read_dir(from)?.flatten() {
            if e.file_type()?.is_dir() {
                copy_dir(&e.path(), &to.join(e.file_name()))?;
            } else {
                std::fs::copy(e.path(), to.join(e.file_name()))?;
            }
        }
        Ok(())
    }

    impl System for Fake {
        fn attach(&self, dmg: &Path, at: &Path) -> io::Result<()> {
            self.calls.lock().unwrap().push("attach".into());
            self.opened.lock().unwrap().push(std::fs::read(dmg)?);
            if !self.empty_image {
                let macos = at.join(APP_NAME).join("Contents").join("MacOS");
                std::fs::create_dir_all(&macos)?;
                std::fs::write(macos.join("agent"), "new agent")?;
                std::fs::write(macos.join(STATUS_EXE), "new status")?;
                std::fs::write(at.join(APP_NAME).join("Contents").join("Info.plist"), plist(self.app_version.unwrap_or(NEW)))?;
            }
            Ok(())
        }

        fn detach(&self, at: &Path) -> io::Result<()> {
            self.calls.lock().unwrap().push("detach".into());
            let _ = std::fs::remove_dir_all(at.join(APP_NAME));
            Ok(())
        }

        fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
            self.calls.lock().unwrap().push("copy".into());
            copy_dir(from, to)
        }

        fn verify(&self, _app: &Path) -> io::Result<()> {
            self.calls.lock().unwrap().push("verify".into());
            if self.bad_signature {
                return Err(io::Error::other("invalid signature"));
            }
            Ok(())
        }

        fn swap(&self, s: &Swap) -> io::Result<()> {
            self.calls.lock().unwrap().push("swap".into());
            self.swaps.lock().unwrap().push(s.clone());
            Ok(())
        }
    }

    async fn press(here: &Here, src: &Source, place: &Place, busy: bool, sys: &Fake) -> Answer {
        run(here, src, place, now(), || std::future::ready(busy), sys).await
    }

    /// What a refused update must leave: nothing downloaded or opened, no
    /// copy, no `pending.json`, no swap; the app as it was.
    fn nothing_left(t: &Setup, sys: &Fake, what: &str) {
        let left: Vec<String> = std::fs::read_dir(t.place.updates()).map(|rd| rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "{what}: {left:?}");
        assert!(!new_copy(&t.app).unwrap().exists(), "{what}");
        assert!(sys.swaps.lock().unwrap().is_empty(), "{what}: nothing swapped");
        assert_eq!(std::fs::read_to_string(t.app.join("Contents/MacOS/agent")).unwrap(), "old agent", "{what}");
    }

    /// The signed list leads to this Mac's image (arm64 or x64, never the
    /// other): checked, opened, its app copied beside the app, the image
    /// closed and gone, the copy's signature checked, `pending.json` written
    /// and the swap started with the app's paths and Bageo's processes.
    #[tokio::test]
    async fn this_macs_signed_image_is_copied_beside_the_app_and_swapped() {
        for (arch, name, body) in [("aarch64", "arm64", ARM), ("x86_64", "x64", INTEL)] {
            let k = key();
            let s = good(&k);
            let t = setup();
            let sys = Fake::default();
            let a = press(&here(arch), &src(&s, &k, &t.trust), &t.place, false, &sys).await;
            assert_eq!(a, Answer { outcome: Outcome::Started, version: Some(NEW.into()) }, "{arch}");
            assert_eq!(s.asked(&dmg_name(NEW, name)), 1, "{arch}");
            assert_eq!(s.asked(".dmg"), 1, "{arch}: only this Mac's image");
            assert_eq!(*sys.opened.lock().unwrap(), vec![body.to_vec()], "{arch}");
            assert_eq!(*sys.calls.lock().unwrap(), ["attach", "copy", "detach", "verify", "swap"], "{arch}");
            let new = new_copy(&t.app).unwrap();
            assert_eq!(new, t.app.parent().unwrap().join(".Bageo.app.new"));
            assert_eq!(std::fs::read_to_string(new.join("Contents/MacOS/agent")).unwrap(), "new agent");
            assert_eq!(std::fs::read_to_string(t.app.join("Contents/MacOS/agent")).unwrap(), "old agent", "the app itself waits for the swap");
            let mut left: Vec<String> = std::fs::read_dir(t.place.updates()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            left.sort();
            assert_eq!(left, [PENDING_FILE], "{arch}: the image and where it was opened are gone");
            let p = super::super::read_pending(&t.place.updates()).unwrap();
            assert_eq!((p.from.as_str(), p.to.as_str(), p.sha256.as_str(), p.file.as_str()), (BAGEO_VERSION, NEW, sha(body).as_str(), dmg_name(NEW, name).as_str()));
            let swap = sys.swaps.lock().unwrap()[0].clone();
            assert_eq!(
                swap,
                Swap {
                    pid: 4242,
                    status_pid: Some(4241),
                    app: t.app.clone(),
                    new,
                    old: t.app.parent().unwrap().join("Bageo.app.old"),
                    exe: Path::new("Contents").join("MacOS").join("agent"),
                    cwd: PathBuf::from("/tmp"),
                    pending: t.place.updates().join(PENDING_FILE),
                    script: t.place.updates().join(SWAP_FILE),
                    log: t.place.updates().join(format!("swap-{NEW}.log")),
                }
            );
            let args = swap.args();
            assert!(args[0] == "4242" && args[1] == "4241" && args[2] == t.app.as_os_str() && args[8] == t.place.updates().join(PENDING_FILE).as_os_str());
            assert!(args[5] == "app", "the status app started Bageo: the app is opened again");
            let alone = Swap { status_pid: None, ..swap }.args();
            assert!(alone[1] == "0" && alone[5] == "bageo", "Bageo alone: it is started again");
            assert_eq!(update_trust::load(&t.trust).unwrap().seen(PROGRAM), signing::program_seq(NEW).unwrap());
        }
    }

    /// Opened from the image or Downloads (translocated), a folder that cannot
    /// be written, no password, a call, a processor with no image, a program
    /// outside an app: nothing is asked, opened or kept.
    #[tokio::test]
    async fn a_translocated_or_read_only_app_no_password_or_a_call_is_refused() {
        let k = key();
        let cases: Vec<(&str, Setup, Here, bool, Outcome)> = vec![
            ("translocated", setup_in(&["private", "var", "folders", "xy", "T", TRANSLOCATION, "5A1B", "d"]), here("aarch64"), false, Outcome::Translocated),
            ("no password", setup(), Here { password_set: false, ..here("aarch64") }, false, Outcome::NoPassword),
            ("a call", setup(), here("aarch64"), true, Outcome::BusyCall),
            ("another processor", setup(), here("powerpc"), false, Outcome::Unsupported),
        ];
        for (what, t, h, busy, want) in cases {
            let s = good(&k);
            let sys = Fake::default();
            let a = press(&h, &src(&s, &k, &t.trust), &t.place, busy, &sys).await;
            assert_eq!(a.outcome, want, "{what}");
            assert!(s.hits.lock().unwrap().is_empty(), "{what}: nothing asked");
            assert!(sys.calls.lock().unwrap().is_empty(), "{what}");
            nothing_left(&t, &sys, what);
        }
        // A program that is not inside an app.
        let s = good(&k);
        let t = setup();
        let sys = Fake::default();
        let outside = Place { data_dir: t.place.data_dir.clone(), app_dir: t.d.0.clone(), max_bytes: 1024 };
        assert_eq!(press(&here("aarch64"), &src(&s, &k, &t.trust), &outside, false, &sys).await.outcome, Outcome::Unsupported);
        assert!(s.hits.lock().unwrap().is_empty());
        // The folder holding the app cannot be written.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let t = setup();
            let apps = t.app.parent().unwrap().to_path_buf();
            std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o555)).unwrap();
            let s = good(&k);
            let sys = Fake::default();
            let a = press(&here("aarch64"), &src(&s, &k, &t.trust), &t.place, false, &sys).await;
            std::fs::set_permissions(&apps, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(a.outcome, Outcome::NotWritable);
            assert!(s.hits.lock().unwrap().is_empty(), "nothing asked");
            nothing_left(&t, &sys, "read-only folder");
        }
    }

    /// No signature, another key's, an image that is not the signed one, an
    /// image with no app in it, a copy whose code signature does not check
    /// out: nothing is swapped and nothing stays (the image closed again).
    #[tokio::test]
    async fn a_bad_signature_or_image_swaps_nothing() {
        let (k, other) = (key(), key());
        let mut swapped = ARM.to_vec();
        swapped[0] ^= 1;
        for (what, sig, arm, want) in [
            ("no signature", None, ARM.to_vec(), Outcome::Unsigned),
            ("another key", Some(sign(&other, &sums(), NEW)), ARM.to_vec(), Outcome::Unsigned),
            ("signed for another version", Some(sign(&k, &sums(), "99.2.0")), ARM.to_vec(), Outcome::Unsigned),
            ("not the signed image", Some(sign(&k, &sums(), NEW)), swapped, Outcome::Failed),
        ] {
            let s = release(sig, arm);
            let t = setup();
            let sys = Fake::default();
            let a = press(&here("aarch64"), &src(&s, &k, &t.trust), &t.place, false, &sys).await;
            assert_eq!(a.outcome, want, "{what}");
            assert!(sys.calls.lock().unwrap().is_empty(), "{what}: never opened");
            nothing_left(&t, &sys, what);
        }
        for (what, sys, calls) in [
            ("no app in the image", Fake { empty_image: true, ..Fake::default() }, &["attach", "detach"][..]),
            ("a bad code signature", Fake { bad_signature: true, ..Fake::default() }, &["attach", "copy", "detach", "verify"][..]),
            ("an app of another version", Fake { app_version: Some("99.0.0"), ..Fake::default() }, &["attach", "copy", "detach", "verify"][..]),
        ] {
            let s = good(&k);
            let t = setup();
            let a = press(&here("aarch64"), &src(&s, &k, &t.trust), &t.place, false, &sys).await;
            assert_eq!(a.outcome, Outcome::Failed, "{what}");
            assert_eq!(*sys.calls.lock().unwrap(), calls, "{what}");
            nothing_left(&t, &sys, what);
        }
    }

    #[test]
    fn the_checksum_list_names_one_image_for_this_processor() {
        let text = String::from_utf8(sums()).unwrap();
        assert_eq!(dmg_in_sums(&text, "arm64"), Ok((NEW.into(), dmg_name(NEW, "arm64"), sha(ARM))));
        assert_eq!(dmg_in_sums(&text, "x64"), Ok((NEW.into(), dmg_name(NEW, "x64"), sha(INTEL))));
        for (what, text) in [
            ("none", format!("{}  bageo-call-2.7.0-windows-x64-setup.exe\n", sha(b"x"))),
            ("two", format!("{text}{}  {}\n", sha(b"x"), dmg_name("99.1.1", "arm64"))),
            ("a candidate build", format!("{}  bageo-call-2.7.0-1a2b3c4-macos-arm64.dmg\n", sha(b"x"))),
            ("a beta", format!("{}  bageo-call-2.7.0-beta-macos-arm64.dmg\n", sha(b"x"))),
            ("a path", format!("{}  ../{}\n", sha(b"x"), dmg_name("2.7.0", "arm64"))),
        ] {
            assert!(dmg_in_sums(&text, "arm64").is_err(), "{what}");
        }
        assert_eq!((dmg_arch("aarch64"), dmg_arch("x86_64"), dmg_arch("arm")), (Some("arm64"), Some("x64"), None));
        assert_eq!(dmg_version("bageo-call-10.0.1-macos-x64.dmg", "x64"), Some("10.0.1"));
        assert_eq!(dmg_version("bageo-call-10.0.1-macos-x64.dmg", "arm64"), None);
        assert_eq!(bundle_version(&plist("2.7.0")), Some("2.7.0"));
        assert_eq!(bundle_version("<key>CFBundleShortVersionString</key>\n  <string> 2.7.1 </string>"), Some("2.7.1"));
        assert_eq!(bundle_version("<key>CFBundleVersion</key><string>2.7.0</string>"), None);
    }

    #[test]
    fn the_app_and_who_started_bageo_are_told_apart() {
        let app = Path::new("/Applications/Bageo.app");
        assert_eq!(app_of(&app.join("Contents").join("MacOS")).as_deref(), Some(app));
        for dir in ["/usr/local/bin", "/Applications/Bageo.app/Contents", "/Applications/Bageo/Contents/MacOS"] {
            assert_eq!(app_of(Path::new(dir)), None, "{dir}");
        }
        assert!(translocated(Path::new("/private/var/folders/ab/T/AppTranslocation/1234-AB/d/Bageo.app")));
        assert!(!translocated(Path::new("/Applications/Bageo.app")) && !translocated(Path::new("/Users/someone/AppTranslocationX/Bageo.app")));
        assert!(is_status_app("/Applications/Bageo.app/Contents/MacOS/bageo-status\n", app));
        for comm in ["", "-zsh", "/Applications/Bageo Status.app/Contents/MacOS/bageo-status", "/Applications/Other.app/Contents/MacOS/bageo-status", "/sbin/launchd"] {
            assert!(!is_status_app(comm, app), "{comm}");
        }
        assert_eq!(old_copy(app).unwrap(), Path::new("/Applications/Bageo.app.old"));
        assert_eq!(new_copy(app).unwrap(), Path::new("/Applications/.Bageo.app.new"));
    }

    /// At start-up: the copy beside the app, the script and an image folder
    /// (closed first) go; a folder still holding files stays; nothing goes
    /// while an update started a moment ago.
    #[test]
    fn start_up_clears_what_a_mac_update_left() {
        let t = setup();
        let updates = t.place.updates();
        let new = new_copy(&t.app).unwrap();
        let fill = || {
            std::fs::create_dir_all(new.join("Contents")).unwrap();
            std::fs::create_dir_all(updates.join("mnt-99.1.0")).unwrap();
            std::fs::create_dir_all(updates.join("mnt-99.0.9").join("Bageo.app")).unwrap();
            std::fs::write(updates.join(SWAP_FILE), "script").unwrap();
            std::fs::write(updates.join("swap-99.1.0.log"), "log").unwrap();
        };
        fill();
        let p = Pending { from: "2.6.2".into(), to: NEW.into(), at: 1_000, sha256: sha(ARM), file: dmg_name(NEW, "arm64") };
        write_pending(&updates, &p).unwrap();
        clear_at_start(&t.place.data_dir, &t.place.app_dir, 1_000 + 60);
        assert!(new.exists() && updates.join(SWAP_FILE).exists(), "an update started a moment ago");
        let detached = Mutex::new(Vec::new());
        clear_leftovers(&updates, Some(&t.app), &|at: &Path| detached.lock().unwrap().push(at.file_name().unwrap().to_string_lossy().into_owned()));
        let mut d = detached.into_inner().unwrap();
        d.sort();
        assert_eq!(d, ["mnt-99.0.9", "mnt-99.1.0"]);
        assert!(!new.exists());
        let mut left: Vec<String> = std::fs::read_dir(&updates).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["mnt-99.0.9", PENDING_FILE, "swap-99.1.0.log"], "a folder with files in it stays; the log stays for a look");
        fill();
        clear_at_start(&t.place.data_dir, &t.place.app_dir, 1_000 + super::super::PENDING_FRESH_SECS);
        assert!(!new.exists() && !updates.join(SWAP_FILE).exists() && !updates.join("mnt-99.1.0").exists());
        assert!(std::fs::read_to_string(t.app.join("Contents/MacOS/agent")).is_ok(), "the app itself stays");
    }

    /// Each program the script starts is named by its full path; nothing is
    /// run from a string.
    #[test]
    fn the_swap_script_names_its_programs_by_their_full_path() {
        for tool in ["/usr/bin/codesign", "/usr/bin/open", "/bin/mv", "/bin/rm", "/bin/kill", "/bin/sleep", "/bin/date"] {
            assert!(SWAP_SCRIPT.contains(tool), "{tool}");
        }
        let bare = ["eval", "exec", "codesign", "open", "mv", "rm", "kill", "pkill", "sleep", "date", "hdiutil", "ditto", "sh", "bash"];
        for line in SWAP_SCRIPT.lines().filter(|l| !l.trim_start().starts_with('#')) {
            for word in line.split(|c: char| c.is_whitespace() || matches!(c, ';' | '(' | ')' | '|' | '&' | '`' | '"' | '{' | '}')) {
                assert!(!bare.contains(&word), "{word:?} in {line:?}");
            }
        }
    }

    /// The script itself, on a fake app it cannot check the signature of: it
    /// waits for Bageo to end, swaps, finds the signature bad, puts the old
    /// app back, removes the copy and `pending.json`, starts the old Bageo.
    #[cfg(unix)]
    #[test]
    fn the_swap_script_puts_the_old_app_back_when_the_new_one_does_not_check_out() {
        use std::os::unix::fs::PermissionsExt;
        let t = setup();
        let updates = t.place.updates();
        std::fs::create_dir_all(&updates).unwrap();
        let marker = t.d.0.join("started");
        let exe = t.app.join("Contents").join("MacOS").join("agent");
        std::fs::write(&exe, format!("#!/bin/sh\necho old > '{}'\n", marker.display())).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let new = new_copy(&t.app).unwrap();
        std::fs::create_dir_all(new.join("Contents").join("MacOS")).unwrap();
        std::fs::write(new.join("Contents").join("MacOS").join("agent"), "new agent").unwrap();
        let old = old_copy(&t.app).unwrap();
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(updates.join(PENDING_FILE), "{}").unwrap();
        let mut bageo = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let pid = bageo.id();
        let reaper = std::thread::spawn(move || bageo.wait());
        let s = Swap {
            pid,
            status_pid: None,
            app: t.app.clone(),
            new: new.clone(),
            old: old.clone(),
            exe: Path::new("Contents").join("MacOS").join("agent"),
            cwd: t.d.0.clone(),
            pending: updates.join(PENDING_FILE),
            script: updates.join(SWAP_FILE),
            log: updates.join("swap.log"),
        };
        std::fs::write(&s.script, SWAP_SCRIPT).unwrap();
        let out = Command::new(SH).arg(&s.script).args(s.args()).output().unwrap();
        assert!(!out.status.success());
        reaper.join().unwrap().unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(log.contains("the new app's signature does not check out; the version from before stays"), "{log}");
        assert!(std::fs::read_to_string(&exe).unwrap().contains("echo old"), "the old app is back");
        assert!(!new.exists() && !old.exists() && !s.pending.exists());
        for _ in 0..50 {
            if marker.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(std::fs::read_to_string(&marker).unwrap().trim(), "old", "the old Bageo was started again");
    }
}
