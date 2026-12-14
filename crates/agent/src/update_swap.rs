// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Putting a staged Windows update in place, as VS Code does with its Inno
//! setup and `inno_updater`: the setup Bageo starts (`/BAGEOSTAGE=1`,
//! desktop/installer/bageo.iss) writes the new version into the program
//! folder's [STAGE_DIR] while Bageo keeps running, and marks it whole
//! ([STAGED_MARK]) only once every file is there. A setup that is stopped,
//! fails or runs out of disk leaves a stage without the mark, which is never
//! used and goes at the next start ([clear_at_start]).
//!
//! The moment the setup ended with a whole stage, Bageo lists its files and
//! their SHA-256 in the data folder's `updates` ([STAGE_LIST], [list_stage]).
//! Once no call is going on, Bageo starts this program ([APPLY_ARG], a copy
//! of the Bageo that runs, from the data folder's `updates`) and closes
//! itself. It takes only what Bageo started it for ([check_args]: a
//! version `x.y.z` that `pending.json` and the list name, the program folder
//! the list names, its own copy in that `updates`, no link on the way), waits
//! for Bageo and its status app to be gone, checks that the stage holds
//! exactly the listed files, each unchanged, as plain files ([verify_stage];
//! they stay open so that nothing writes to them until they are in place),
//! then moves each into place by renaming: the file there now is renamed
//! into [ASIDE_DIR] first, then the new one into its place ([swap_with]). A
//! rename that fails puts back every file moved so far ([undo]), so the
//! program folder is the old version again. After a swap the uninstaller's
//! log is pointed at the files where they now are, as `inno_updater` does
//! ([repoint_uninstall_logs]). Either way the status app is started again,
//! which starts Bageo (with `--after-update` after a swap, so that it checks
//! the version). The data folder, `.env`, the copy to roll back to and the
//! uninstaller are never part of a stage ([protected]).
//!
//! What the list guards against: a stage changed, or files added to it, by
//! anything after the setup ended (the swap may wait an hour for the calls
//! to end). Not against a program running as the same Windows user: it can
//! write the data folder (the list itself) and the program folder (Bageo
//! itself) as well; the swap never makes that worse, never reaches outside
//! the program folder through a link, and never takes a file it did not
//! check.

use std::collections::BTreeMap;
use std::io::{Read as _, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

/// In the program folder: the new version, written by the setup.
pub(crate) const STAGE_DIR: &str = "_";
/// In the program folder: the files a swap replaced, until it is done.
pub(crate) const ASIDE_DIR: &str = "_old";
/// In the stage: written by the setup last, the version (`x.y.z`) it holds.
pub(crate) const STAGED_MARK: &str = ".bageo-staged";
/// In the program folder while a swap runs; a swap that was itself stopped
/// leaves it, and with it [ASIDE_DIR], for the owner (and the copy in
/// `rollback`, which the status app puts back, removing all three).
pub(crate) const SWAP_NOTE: &str = "_swap.json";
/// In the data folder's `updates`: the stage's files and their SHA-256, as
/// Bageo found them once the setup ended ([StageList]).
pub(crate) const STAGE_LIST: &str = "stage.json";
/// `agent apply-update <program folder> <updates folder> <version>`.
pub(crate) const APPLY_ARG: &str = "apply-update";
/// In the data folder's `updates`: this program's copy and its log.
pub(crate) const HELPER_PREFIX: &str = "apply-";
/// How long Bageo and its status app get to close (as the setup gave them).
const CLOSE_WAIT: Duration = Duration::from_secs(120);
const WAIT_EVERY: Duration = Duration::from_millis(500);
/// A rename refused (a scanner looking at the file, as inno-updater's
/// `util::retry` allows for) is tried this many times in all.
const RENAME_TRIES: u32 = 10;
const RENAME_EVERY: Duration = Duration::from_millis(300);
/// The programs that must be closed before a file is moved.
const PROGRAMS: [&str; 2] = ["agent.exe", "bageo-status.exe"];
const STATUS_APP: &str = "bageo-status.exe";
/// A larger [STAGE_LIST] is not read (Bageo has a few hundred files).
const MAX_LIST_BYTES: u64 = 4 * 1024 * 1024;

#[cfg(windows)]
const FILE_SHARE_READ: u32 = 0x0000_0001;
#[cfg(windows)]
const FILE_SHARE_DELETE: u32 = 0x0000_0004;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

/// Never taken from a stage, whatever it holds: Bageo's data and settings,
/// the copy to roll back to, the uninstaller and the update's own folders.
fn protected(first: &str) -> bool {
    let n = first.to_ascii_lowercase();
    matches!(n.as_str(), "data" | ".env" | "rollback" | "rollback.new" | STAGE_DIR | ASIDE_DIR | SWAP_NOTE) || n.starts_with("unins")
}

/// Neither a link nor (Windows) any other reparse point: a junction, a
/// mount point, a link of any kind leads elsewhere.
fn plain(meta: &std::fs::Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    true
}

/// `p` and every folder above it are no link (those that are there).
pub(crate) fn no_link_on_the_way(p: &Path) -> Result<(), String> {
    for a in p.ancestors().filter(|a| !a.as_os_str().is_empty()) {
        if std::fs::symlink_metadata(a).is_ok_and(|m| !plain(&m)) {
            return Err(format!("{} is a link", a.display()));
        }
    }
    Ok(())
}

/// The folders of `rel` (a relative path) under `root`, as far as they are
/// there, are plain folders: a file moved there stays in `root`.
fn plain_dirs_under(root: &Path, rel: &Path) -> std::io::Result<()> {
    let mut at = root.to_path_buf();
    for c in rel.components() {
        at.push(c);
        match std::fs::symlink_metadata(&at) {
            Ok(m) if !plain(&m) || !m.is_dir() => return Err(std::io::Error::other(format!("{} is a link or not a folder", at.display()))),
            Ok(_) => {}
            Err(_) => return Ok(()),
        }
    }
    Ok(())
}

/// The stage's files, relative to it and sorted; the mark and anything
/// [protected] left out. A link or anything but a plain file or folder in
/// it is an error: links are never followed, nor taken.
fn staged_files(stage: &Path) -> std::io::Result<Vec<PathBuf>> {
    fn walk(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for e in std::fs::read_dir(root.join(rel))? {
            let e = e?;
            let name = e.file_name();
            let r = rel.join(&name);
            if rel.as_os_str().is_empty() {
                let n = name.to_string_lossy();
                if n == STAGED_MARK || protected(&n) {
                    continue;
                }
            }
            let m = std::fs::symlink_metadata(e.path())?;
            if !plain(&m) {
                return Err(std::io::Error::other(format!("{} is a link", r.display())));
            }
            if m.is_dir() {
                walk(root, &r, out)?;
            } else if m.is_file() {
                out.push(r);
            } else {
                return Err(std::io::Error::other(format!("{} is not a file", r.display())));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(stage, Path::new(""), &mut out)?;
    out.sort();
    Ok(out)
}

/// A staged file's name in [STAGE_LIST]: its folders and name joined by `/`.
fn rel_key(rel: &Path) -> Result<String, String> {
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str().ok_or_else(|| format!("{} is not a name Bageo uses", rel.display()))?),
            _ => return Err(format!("{} is not a plain name", rel.display())),
        }
    }
    Ok(parts.join("/"))
}

/// Opens a file for reading so that, until it is closed, nothing else can
/// write to it (Windows; renaming it stays possible): what was checked is
/// what moves. A link itself is opened, never what it points to.
fn open_held(p: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        o.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    o.open(p)
}

/// How many names the file has (a hard link elsewhere is a second one).
#[cfg(windows)]
fn link_count(f: &std::fs::File) -> std::io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Info {
        attributes: u32,
        created: [u32; 2],
        accessed: [u32; 2],
        written: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(file: *mut std::ffi::c_void, info: *mut Info) -> i32;
    }
    let mut info = Info { attributes: 0, created: [0; 2], accessed: [0; 2], written: [0; 2], volume: 0, size_high: 0, size_low: 0, links: 0, index_high: 0, index_low: 0 };
    // SAFETY: the handle is open for as long as `f` lives, and `info` is a
    // BY_HANDLE_FILE_INFORMATION the call fills in.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle().cast(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(info.links)
}

#[cfg(unix)]
fn link_count(f: &std::fs::File) -> std::io::Result<u32> {
    use std::os::unix::fs::MetadataExt;
    Ok(u32::try_from(f.metadata()?.nlink()).unwrap_or(u32::MAX))
}

#[cfg(not(any(windows, unix)))]
fn link_count(_f: &std::fs::File) -> std::io::Result<u32> {
    Ok(1)
}

fn sha256_of(f: &mut std::fs::File) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match f.read(&mut buf)? {
            0 => return Ok(format!("{:x}", hasher.finalize())),
            n => hasher.update(&buf[..n]),
        }
    }
}

/// A staged file, held open ([open_held]): a plain file with one name, and
/// its SHA-256.
fn checked_file(p: &Path) -> Result<(std::fs::File, String), String> {
    let mut f = open_held(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let m = f.metadata().map_err(|e| format!("{}: {e}", p.display()))?;
    if !plain(&m) || !m.is_file() {
        return Err(format!("{} is a link or not a file", p.display()));
    }
    if link_count(&f).map_err(|e| format!("{}: {e}", p.display()))? != 1 {
        return Err(format!("{} has another name elsewhere (a hard link)", p.display()));
    }
    let sum = sha256_of(&mut f).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok((f, sum))
}

/// What Bageo found in a whole stage: the version, the program folder and
/// each file (named as [rel_key] names it) with its SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct StageList {
    pub(crate) to: String,
    pub(crate) app: PathBuf,
    pub(crate) files: BTreeMap<String, String>,
}

/// Lists the stage of `app`, which holds `version`.
pub(crate) fn list_stage(app: &Path, version: &str) -> Result<StageList, String> {
    let stage = app.join(STAGE_DIR);
    let files = staged_files(&stage).map_err(|e| format!("{STAGE_DIR}: {e}"))?;
    if files.is_empty() {
        return Err(format!("{STAGE_DIR} holds no file"));
    }
    let mut out = BTreeMap::new();
    for rel in &files {
        let (_, sum) = checked_file(&stage.join(rel))?;
        out.insert(rel_key(rel)?, sum);
    }
    Ok(StageList { to: version.to_string(), app: app.to_path_buf(), files: out })
}

pub(crate) fn write_stage_list(updates: &Path, list: &StageList) -> Result<(), String> {
    let tmp = updates.join(format!(".{STAGE_LIST}.tmp"));
    let text = serde_json::to_vec_pretty(list).map_err(|e| e.to_string())?;
    let done = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, updates.join(STAGE_LIST)));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done.map_err(|e| format!("{STAGE_LIST}: {e}"))
}

pub(crate) fn read_stage_list(updates: &Path) -> Option<StageList> {
    let p = updates.join(STAGE_LIST);
    let m = std::fs::symlink_metadata(&p).ok()?;
    if !plain(&m) || !m.is_file() || m.len() > MAX_LIST_BYTES {
        return None;
    }
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// The stage of `app` holds exactly the files `list` names, each as it was
/// then, as plain files. They are returned held open ([open_held]): keep
/// them until they are in place.
pub(crate) fn verify_stage(app: &Path, list: &StageList) -> Result<Vec<std::fs::File>, String> {
    let stage = app.join(STAGE_DIR);
    let files = staged_files(&stage).map_err(|e| format!("{STAGE_DIR}: {e}"))?;
    let keys = files.iter().map(|r| rel_key(r)).collect::<Result<Vec<_>, _>>()?;
    let extra: Vec<&str> = keys.iter().filter(|k| !list.files.contains_key(*k)).map(String::as_str).collect();
    if !extra.is_empty() {
        return Err(format!("{STAGE_DIR} holds files Bageo did not check: {}", extra.join(", ")));
    }
    let missing: Vec<&str> = list.files.keys().filter(|k| !keys.contains(k)).map(String::as_str).collect();
    if !missing.is_empty() {
        return Err(format!("{STAGE_DIR} lacks {}", missing.join(", ")));
    }
    let mut held = Vec::with_capacity(files.len());
    for (rel, key) in files.iter().zip(&keys) {
        let (f, sum) = checked_file(&stage.join(rel))?;
        if list.files.get(key) != Some(&sum) {
            return Err(format!("{key} changed since Bageo checked it"));
        }
        held.push(f);
    }
    Ok(held)
}

/// The stage in `app` is whole and holds `version`: the setup's mark says
/// so and Bageo and its status app are there.
pub(crate) fn stage_ready(app: &Path, version: &str) -> Result<(), String> {
    let stage = app.join(STAGE_DIR);
    let mark = std::fs::read_to_string(stage.join(STAGED_MARK)).map_err(|e| format!("{STAGED_MARK}: {e}"))?;
    if mark.trim() != version {
        return Err(format!("the stage holds {:?}, not {version}", mark.trim()));
    }
    for p in PROGRAMS {
        if !std::fs::metadata(stage.join(p)).is_ok_and(|m| m.is_file() && m.len() > 0) {
            return Err(format!("the stage has no {p}"));
        }
    }
    Ok(())
}

/// One staged file on its way: its old one set aside or not, the new one in
/// place or not.
#[derive(Debug)]
struct Moved {
    rel: PathBuf,
    had_old: bool,
    placed: bool,
}

/// Moves the stage of `app` into place with `rename`, one file at a time:
/// the file there now into [ASIDE_DIR], then the new one into its place. A
/// rename that fails, or a link where a file or folder goes, puts everything
/// moved so far back ([undo]). The number of files moved.
pub(crate) fn swap_with(app: &Path, rename: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>) -> Result<usize, String> {
    let stage = app.join(STAGE_DIR);
    let aside = app.join(ASIDE_DIR);
    let files = staged_files(&stage).map_err(|e| format!("{STAGE_DIR}: {e}"))?;
    if files.is_empty() {
        return Err(format!("{STAGE_DIR} holds no file"));
    }
    if std::fs::symlink_metadata(&aside).is_ok() {
        std::fs::remove_dir_all(&aside).map_err(|e| format!("{ASIDE_DIR} from before cannot be removed: {e}"))?;
    }
    let mut done: Vec<Moved> = Vec::new();
    for rel in &files {
        let dest = app.join(rel);
        let step = (|| -> std::io::Result<()> {
            if let Some(dir) = rel.parent() {
                plain_dirs_under(app, dir)?;
                std::fs::create_dir_all(app.join(dir))?;
                plain_dirs_under(app, dir)?;
            }
            let had_old = match std::fs::symlink_metadata(&dest) {
                Ok(m) if !plain(&m) || !m.is_file() => return Err(std::io::Error::other(format!("{} is a link or not a file", rel.display()))),
                Ok(_) => true,
                Err(_) => false,
            };
            if had_old {
                let a = aside.join(rel);
                if let Some(dir) = rel.parent() {
                    plain_dirs_under(app, Path::new(ASIDE_DIR))?;
                    std::fs::create_dir_all(aside.join(dir))?;
                    plain_dirs_under(&aside, dir)?;
                }
                rename(&dest, &a)?;
            }
            done.push(Moved { rel: rel.clone(), had_old, placed: false });
            rename(&stage.join(rel), &dest)?;
            if let Some(m) = done.last_mut() {
                m.placed = true;
            }
            Ok(())
        })();
        if let Err(e) = step {
            let failed = format!("{}: {e}", rel.display());
            return Err(match undo(app, &done, rename) {
                Ok(()) => format!("{failed}; every file was put back"),
                Err(left) => format!("{failed}; not put back: {}", left.join(", ")),
            });
        }
    }
    Ok(done.len())
}

/// Puts back what [swap_with] moved, last first: the new file back into the
/// stage, the old one out of [ASIDE_DIR]. The files that could not be put back.
fn undo(app: &Path, done: &[Moved], rename: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>) -> Result<(), Vec<String>> {
    let stage = app.join(STAGE_DIR);
    let aside = app.join(ASIDE_DIR);
    let mut left = Vec::new();
    for m in done.iter().rev() {
        let dest = app.join(&m.rel);
        if m.placed && rename(&dest, &stage.join(&m.rel)).is_err() && std::fs::remove_file(&dest).is_err() {
            left.push(m.rel.display().to_string());
            continue;
        }
        if m.had_old && rename(&aside.join(&m.rel), &dest).is_err() {
            left.push(m.rel.display().to_string());
        }
    }
    if left.is_empty() {
        Ok(())
    } else {
        Err(left)
    }
}

/// Renames `from` to `to` with `rename`, trying again a moment later while
/// it is refused, at most `tries` times in all.
fn rename_patiently(from: &Path, to: &Path, tries: u32, every: Duration, rename: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut left = tries.max(1);
    loop {
        match rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if left <= 1 || !from.exists() => return Err(e),
            Err(_) => {
                left -= 1;
                std::thread::sleep(every);
            }
        }
    }
}

/// `path` is a program that runs: Windows does not let a running program's
/// file be opened for writing (nothing is written here).
fn in_use(path: &Path) -> bool {
    path.exists() && std::fs::OpenOptions::new().write(true).open(path).is_err()
}

/// Waits until none of [PROGRAMS] in `app` runs, at most `limit`.
fn wait_closed(app: &Path, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        if !PROGRAMS.iter().any(|p| in_use(&app.join(p))) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(WAIT_EVERY);
    }
}

/// What a stage and the update's notes leave behind once it is given up:
/// the stage and its list go, and so do `pending.json` (nothing was
/// replaced, there is nothing to check or put back), `closing.json` and the
/// downloaded setup.
pub(crate) fn give_up(app: &Path, updates: &Path) {
    let _ = std::fs::remove_dir_all(app.join(STAGE_DIR));
    clear_setup_temp(app);
    for f in [crate::update_program::PENDING_FILE, crate::update_program::CLOSING_FILE, STAGE_LIST] {
        let _ = std::fs::remove_file(updates.join(f));
    }
    if let Ok(rd) = std::fs::read_dir(updates) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(crate::update_program::INCOMING_PREFIX) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

/// A setup stopped while it runs leaves the uninstaller it was writing in
/// the program folder under a temporary name (`is-<letters>.tmp`); it goes.
fn clear_setup_temp(app: &Path) {
    let Ok(rd) = std::fs::read_dir(app) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        if n.starts_with("is-") && n.ends_with(".tmp") && e.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// How one run of this program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Applied {
    /// The new version is in place.
    Swapped,
    /// Bageo did not close in time: nothing was moved.
    StillRunning,
    /// The stage is not whole: nothing was moved.
    NotStaged,
    /// The stage is not what Bageo checked, or a link is on the way, or a
    /// swap that was stopped before is still there: nothing was moved.
    Refused,
    /// A rename failed and every file is back as it was.
    PutBack,
    /// A rename failed and some files could not be put back.
    Broken,
}

/// `a` and `b` are the same folder.
fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// Before anything moves: the list Bageo wrote is for this version and
/// program folder, no link is where the swap reads or writes, and the stage
/// is what the list says (held open, [verify_stage]).
fn prepare(app: &Path, updates: &Path, version: &str) -> Result<Vec<std::fs::File>, String> {
    let list = read_stage_list(updates).ok_or_else(|| format!("no {STAGE_LIST}"))?;
    if list.to != version || !same_dir(&list.app, app) {
        return Err(format!("{STAGE_LIST} is for {} in {}", list.to, list.app.display()));
    }
    for p in [app.to_path_buf(), app.join(STAGE_DIR), app.join(ASIDE_DIR)] {
        if std::fs::symlink_metadata(&p).is_ok_and(|m| !plain(&m) || !m.is_dir()) {
            return Err(format!("{} is a link or not a folder", p.display()));
        }
    }
    verify_stage(app, &list)
}

/// The swap, start to end, `launch(status app, after_update)` last: waits
/// for Bageo to close (`wait`), checks the stage, swaps. Whatever happens,
/// the status app is started again unless it already runs.
pub(crate) fn apply(app: &Path, updates: &Path, version: &str, wait: impl FnOnce(&Path) -> bool, log: &mut dyn FnMut(&str), launch: impl FnOnce(&Path, bool)) -> Applied {
    let _ = std::fs::remove_file(updates.join(crate::update_program::CLOSING_FILE));
    let outcome = if !wait(app) {
        log("Bageo did not close in time; nothing was replaced");
        give_up(app, updates);
        Applied::StillRunning
    } else if let Err(e) = stage_ready(app, version) {
        log(&format!("the stage cannot be used ({e}); nothing was replaced"));
        give_up(app, updates);
        Applied::NotStaged
    } else {
        match prepare(app, updates, version) {
            Err(e) => {
                log(&format!("the stage is refused ({e}); nothing was replaced"));
                give_up(app, updates);
                Applied::Refused
            }
            Ok(held) => swap_checked(app, updates, version, held, log),
        }
    };
    let status = app.join(STATUS_APP);
    if status.exists() && !in_use(&status) {
        log("starting Bageo Status");
        launch(&status, matches!(outcome, Applied::Swapped | Applied::Broken));
    }
    outcome
}

/// [apply] once the stage checked out (`held`, its files kept open until
/// they are in place).
fn swap_checked(app: &Path, updates: &Path, version: &str, held: Vec<std::fs::File>, log: &mut dyn FnMut(&str)) -> Applied {
    let note = app.join(SWAP_NOTE);
    // A note there already is a swap that was stopped: left for the owner.
    let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&note).and_then(|mut f| f.write_all(json!({ "to": version }).to_string().as_bytes()));
    if let Err(e) = written {
        log(&format!("{SWAP_NOTE} cannot be written ({e}); a swap that was stopped before is left as it is; nothing was replaced"));
        return Applied::Refused;
    }
    let swapped = swap_with(app, &mut |a, b| rename_patiently(a, b, RENAME_TRIES, RENAME_EVERY, &mut |x, y| std::fs::rename(x, y)));
    drop(held);
    match swapped {
        Ok(n) => {
            log(&format!("Bageo {version} is in place ({n} files)"));
            repoint_uninstall_logs(app, log);
            let _ = std::fs::remove_dir_all(app.join(ASIDE_DIR));
            let _ = std::fs::remove_dir_all(app.join(STAGE_DIR));
            let _ = std::fs::remove_file(updates.join(STAGE_LIST));
            let _ = std::fs::remove_file(&note);
            Applied::Swapped
        }
        Err(e) if e.ends_with("every file was put back") => {
            log(&format!("the swap failed and the version from before is back: {e}"));
            let _ = std::fs::remove_dir_all(app.join(ASIDE_DIR));
            let _ = std::fs::remove_file(&note);
            give_up(app, updates);
            Applied::PutBack
        }
        Err(e) => {
            // pending.json and the note stay: the status app offers the
            // copy in `rollback` and clears what the swap left.
            log(&format!("the swap failed and not every file is back: {e}"));
            Applied::Broken
        }
    }
}

/// `x.y.z`, each a number.
fn is_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| (1..=6).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

/// What this program takes before it does anything: `version` is `x.y.z`,
/// both folders are whole paths with no link on the way, `exe` (this
/// program) is the copy Bageo made for this version in `updates`, `app`
/// holds Bageo, and `updates` holds the `pending.json` and the
/// [STAGE_LIST] Bageo wrote for this version and this `app`.
pub(crate) fn check_args(app: &Path, updates: &Path, version: &str, exe: &Path) -> Result<(), String> {
    if !is_version(version) {
        return Err(format!("{version:?} is not a version"));
    }
    if !app.is_absolute() || !updates.is_absolute() {
        return Err("the folders must be whole paths".into());
    }
    no_link_on_the_way(app)?;
    no_link_on_the_way(updates)?;
    let own = format!("{HELPER_PREFIX}{version}.exe");
    if !exe.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&own)) || !exe.parent().is_some_and(|d| same_dir(d, updates)) {
        return Err(format!("this program is not {own} in {}", updates.display()));
    }
    for p in PROGRAMS {
        if !std::fs::symlink_metadata(app.join(p)).is_ok_and(|m| plain(&m) && m.is_file()) {
            return Err(format!("{} holds no {p}", app.display()));
        }
    }
    if !crate::update_program::read_pending(updates).is_some_and(|p| p.to == version) {
        return Err(format!("no {} for {version}", crate::update_program::PENDING_FILE));
    }
    match read_stage_list(updates) {
        Some(l) if l.to == version && same_dir(&l.app, app) => Ok(()),
        _ => Err(format!("no {STAGE_LIST} for {version} in {}", app.display())),
    }
}

/// `agent apply-update <program folder> <updates folder> <version>`: the
/// exit code is 0 only when the new version is in place, 2 when it was
/// called with anything Bageo did not start it for.
pub(crate) fn apply_main(args: &[String]) -> i32 {
    let [app, updates, version] = args else {
        eprintln!("usage: agent {APPLY_ARG} <program folder> <updates folder> <version>");
        return 2;
    };
    let (app, updates) = (PathBuf::from(app), PathBuf::from(updates));
    let exe = std::env::current_exe().unwrap_or_default();
    if let Err(e) = check_args(&app, &updates, version, &exe) {
        eprintln!("agent {APPLY_ARG}: {e}; nothing was done");
        return 2;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(updates.join(format!("{HELPER_PREFIX}{version}.log"))).ok();
    let mut log = |line: &str| {
        if let Some(f) = file.as_mut() {
            let _ = writeln!(f, "{} {line}", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ"));
        }
    };
    log(&format!("swap to Bageo {version}: waiting for Bageo to close"));
    let done = apply(&app, &updates, version, |a| wait_closed(a, CLOSE_WAIT), &mut log, launch_status);
    i32::from(done != Applied::Swapped)
}

/// Starts the status app on its own (it starts Bageo).
fn launch_status(exe: &Path, after_update: bool) {
    let mut cmd = std::process::Command::new(exe);
    if after_update {
        cmd.arg("--after-update");
    }
    if let Some(dir) = exe.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    let _ = cmd.spawn();
}

/// How often, and how far apart, the swap program's start is tried while
/// Windows refuses it for a moment.
const START_TRIES: u32 = 5;
const START_EVERY: Duration = Duration::from_millis(100);

/// Starts the swap program with `start` while `held` (its copy, held open
/// so that nothing replaces it) stays held. Windows refusing for a moment
/// (a sharing violation: a scanner opening the new file) is tried again a
/// moment later, `held` still held, at most `tries` times in all; then it
/// fails and the update is called off. It never starts without `held`,
/// which is let go only once it has started or failed.
#[cfg_attr(not(windows), allow(dead_code))]
fn start_held<H, T>(held: H, tries: u32, every: Duration, mut start: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    const SHARING_VIOLATION: i32 = 32;
    let mut left = tries.max(1);
    let done = loop {
        match start() {
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) && left > 1 => {
                left -= 1;
                std::thread::sleep(every);
            }
            done => break done,
        }
    };
    drop(held);
    done
}

/// Starts this program for `version` from a copy of the Bageo that runs
/// (put into `updates`): it outlives Bageo, which closes next. The copy is
/// written anew, then held open with only reading shared and checked
/// against the running Bageo (a plain file with one name, the same bytes)
/// until it has started ([start_held]), so that nothing can put another
/// program in its place in between.
#[cfg(windows)]
pub(crate) fn spawn_apply(app: &Path, updates: &Path, version: &str) -> std::io::Result<std::process::Child> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    no_link_on_the_way(updates).map_err(std::io::Error::other)?;
    let me = std::env::current_exe()?;
    let copy = updates.join(format!("{HELPER_PREFIX}{version}.exe"));
    let _ = std::fs::remove_file(&copy);
    {
        let mut from = std::fs::File::open(&me)?;
        let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(&copy)?;
        std::io::copy(&mut from, &mut to)?;
        to.sync_all()?;
    }
    let mut held = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&copy)?;
    let meta = held.metadata()?;
    if !plain(&meta) || !meta.is_file() || link_count(&held)? != 1 || sha256_of(&mut held)? != sha256_of(&mut std::fs::File::open(&me)?)? {
        drop(held);
        let _ = std::fs::remove_file(&copy);
        return Err(std::io::Error::other("the copy of Bageo is not the one written"));
    }
    let start = || {
        std::process::Command::new(&copy)
            .arg(APPLY_ARG)
            .arg(app)
            .arg(updates)
            .arg(version)
            .current_dir(updates)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
            .spawn()
    };
    let started = start_held(held, START_TRIES, START_EVERY, start);
    if started.is_err() {
        let _ = std::fs::remove_file(&copy);
    }
    started
}

/// Only the Windows setup install swaps this way.
#[cfg(not(windows))]
pub(crate) fn spawn_apply(_app: &Path, _updates: &Path, _version: &str) -> std::io::Result<std::process::Child> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "only the Windows setup install swaps a stage"))
}

/// At start-up: a stage that was never used (a setup stopped or failed, an
/// update given up), its list and what a finished swap left go, and so do
/// this program's copies and logs but the latest log. A swap that was itself
/// stopped ([SWAP_NOTE]) is left as it is, with what it set aside, for the
/// status app to put the version from before back.
pub(crate) fn clear_at_start(app: &Path, updates: &Path) {
    if app.join(SWAP_NOTE).exists() {
        tracing::warn!("program update: a swap was stopped before it ended; {ASIDE_DIR} keeps the files it replaced");
    } else {
        let _ = std::fs::remove_dir_all(app.join(STAGE_DIR));
        let _ = std::fs::remove_dir_all(app.join(ASIDE_DIR));
        let _ = std::fs::remove_file(updates.join(STAGE_LIST));
        clear_setup_temp(app);
    }
    let Ok(rd) = std::fs::read_dir(updates) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        if n.starts_with(HELPER_PREFIX) && n.ends_with(".exe") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// The uninstaller's log (`unins000.dat`). The setup that wrote the stage
// logged its files under `{app}\_`; after the swap they are in `{app}`, and
// an uninstaller reading the old names would leave them behind. As VS Code's
// `inno_updater` did while it staged into `{app}\_` (`patch_uninstdat`, up to
// v0.11), the names of the files and folders to delete are pointed at
// `{app}`; anything else in the log stays byte for byte. The format is Inno
// Setup's: a 448-byte header (its CRC-32 last), then the records in blocks
// of at most 4096 bytes, each with its size, the size inverted and its
// CRC-32 before it.

const LOG_HEADER: usize = 448;
const LOG_BLOCK: usize = 4096;
const LOG_IDS: [&[u8]; 2] = [b"Inno Setup Uninstall Log (b)", b"Inno Setup Uninstall Log (b) 64-bit"];
/// The newest log version this reads: Inno Setup's own
/// `HighestSupportedHeaderVersion` (Setup.UninstallLog.pas) when this was
/// written. Up to it the header, the blocks and the records keep one layout
/// (versions differ in their flags, which are left as they are); Bageo's
/// setup writes 1054, `inno_updater` read up to 1048.
const LOG_HIGHEST_VERSION: i32 = 1055;
const LOG_DELETE_DIR_OR_FILES: u16 = 0x81;
const LOG_DELETE_FILE: u16 = 0x82;
/// A larger log is left alone.
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    b.get(at..at + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// One record of the log: its type, its extra number and its data.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LogRec {
    typ: u16,
    extra: u32,
    data: Vec<u8>,
}

/// A log read: its header as it was and its records.
#[derive(Debug, Clone, PartialEq, Eq)]
struct UninstallLog {
    header: Vec<u8>,
    recs: Vec<LogRec>,
}

/// Room for the records a header counts: a record takes at least 10 bytes
/// of `body`, so a count the log cannot hold (a damaged or forged header)
/// reserves no more than the body could hold.
fn records_room(count: usize, body: usize) -> usize {
    count.min(body / 10)
}

fn read_uninstall_log(bytes: &[u8]) -> Result<UninstallLog, String> {
    let header = bytes.get(..LOG_HEADER).ok_or("shorter than its header")?;
    if le32(header, LOG_HEADER - 4) != Some(crc32(&header[..LOG_HEADER - 4])) {
        return Err("its header does not check out".into());
    }
    let id_end = header[..64].iter().position(|&b| b == 0).unwrap_or(64);
    if !LOG_IDS.iter().any(|id| *id == &header[..id_end]) {
        return Err("not an Inno Setup uninstall log".into());
    }
    let version = le32(header, 320).map(|v| v as i32).ok_or("no version")?;
    if version > LOG_HIGHEST_VERSION {
        return Err(format!("log version {version} is newer than this reads"));
    }
    let count = le32(header, 324).ok_or("no count")? as usize;
    let end = le32(header, 328).ok_or("no end")? as usize;
    if end > bytes.len() || end < LOG_HEADER {
        return Err("its end is outside the file".into());
    }
    let mut body = Vec::new();
    let mut at = LOG_HEADER;
    while at < end {
        let size = le32(bytes, at).ok_or("a block is cut")?;
        let not_size = le32(bytes, at + 4).ok_or("a block is cut")?;
        let crc = le32(bytes, at + 8).ok_or("a block is cut")?;
        if size != !not_size || size as usize > LOG_BLOCK {
            return Err("a block's size does not check out".into());
        }
        let data = bytes.get(at + 12..at + 12 + size as usize).ok_or("a block is cut")?;
        if crc32(data) != crc {
            return Err("a block does not check out".into());
        }
        body.extend_from_slice(data);
        at += 12 + size as usize;
    }
    let mut recs = Vec::with_capacity(records_room(count, body.len()));
    let mut p = 0;
    for _ in 0..count {
        let typ = body.get(p..p + 2).map(|s| u16::from_le_bytes([s[0], s[1]])).ok_or("a record is cut")?;
        let extra = le32(&body, p + 2).ok_or("a record is cut")?;
        let size = le32(&body, p + 6).ok_or("a record is cut")? as usize;
        let data = body.get(p + 10..p + 10 + size).ok_or("a record is cut")?.to_vec();
        recs.push(LogRec { typ, extra, data });
        p += 10 + size;
    }
    if p != body.len() {
        return Err("more than its records".into());
    }
    Ok(UninstallLog { header: header.to_vec(), recs })
}

fn write_uninstall_log(log: &UninstallLog) -> Vec<u8> {
    let mut body = Vec::new();
    for r in &log.recs {
        body.extend_from_slice(&r.typ.to_le_bytes());
        body.extend_from_slice(&r.extra.to_le_bytes());
        body.extend_from_slice(&(r.data.len() as u32).to_le_bytes());
        body.extend_from_slice(&r.data);
    }
    let mut out = log.header.clone();
    for block in body.chunks(LOG_BLOCK) {
        let size = block.len() as u32;
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(!size).to_le_bytes());
        out.extend_from_slice(&crc32(block).to_le_bytes());
        out.extend_from_slice(block);
    }
    let end = out.len() as u32;
    out[328..332].copy_from_slice(&end.to_le_bytes());
    let crc = crc32(&out[..LOG_HEADER - 4]);
    out[LOG_HEADER - 4..LOG_HEADER].copy_from_slice(&crc.to_le_bytes());
    out
}

/// The names in a record of files or folders to delete (Unicode strings,
/// each `0xFE`, its size in bytes negated, UTF-16; `0xFF` ends them).
fn log_strings(data: &[u8]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut p = 0;
    loop {
        match data.get(p).copied() {
            Some(0xFF) if p + 1 == data.len() => return Ok(out),
            Some(0xFE) => {
                let n = le32(data, p + 1).ok_or("a name is cut")? as i32;
                if n > 0 {
                    return Err("a name that is not Unicode".into());
                }
                let size = n.unsigned_abs() as usize;
                let raw = data.get(p + 5..p + 5 + size).filter(|r| r.len() % 2 == 0).ok_or("a name is cut")?;
                let units: Vec<u16> = raw.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                out.push(String::from_utf16(&units).map_err(|_| "a name is not UTF-16")?);
                p += 5 + size;
            }
            _ => return Err("not a list of names".into()),
        }
    }
}

fn log_strings_data(names: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for s in names {
        let units: Vec<u16> = s.encode_utf16().collect();
        out.push(0xFE);
        out.extend_from_slice(&(-((units.len() * 2) as i32)).to_le_bytes());
        for u in units {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    out.push(0xFF);
    out
}

/// A name below `from` (letters in any case), as below `to`. Never `from`
/// itself: the uninstaller's "delete {app}\_ with all in it" must not
/// become "delete {app} with all in it", which would take the data too.
fn rebased(path: &str, from: &str, to: &str) -> Option<String> {
    let head = path.get(..from.len())?;
    let rest = &path[from.len()..];
    (head.eq_ignore_ascii_case(from) && rest.starts_with('\\') && rest.len() > 1).then(|| format!("{to}{rest}"))
}

/// The log `bytes` with every file or folder to delete under `from` named
/// under `to`; `None` when none is.
fn patch_uninstall_log(bytes: &[u8], from: &str, to: &str) -> Result<Option<Vec<u8>>, String> {
    let mut log = read_uninstall_log(bytes)?;
    let mut changed = false;
    for r in &mut log.recs {
        if r.typ != LOG_DELETE_DIR_OR_FILES && r.typ != LOG_DELETE_FILE {
            continue;
        }
        let names = log_strings(&r.data)?;
        let moved: Vec<String> = names.iter().map(|n| rebased(n, from, to).unwrap_or_else(|| n.clone())).collect();
        if moved != names {
            r.data = log_strings_data(&moved);
            changed = true;
        }
    }
    Ok(changed.then(|| write_uninstall_log(&log)))
}

/// After a swap: each uninstaller log of `app` (`unins*.dat`) names the
/// files that came from [STAGE_DIR] where they are now. A log that cannot be
/// read stays as it is (as `inno_updater` lets it); only the log says so.
fn repoint_uninstall_logs(app: &Path, log: &mut dyn FnMut(&str)) {
    let Ok(rd) = std::fs::read_dir(app) else { return };
    let to = app.to_string_lossy().trim_end_matches('\\').to_string();
    let from = format!("{to}\\{STAGE_DIR}");
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_ascii_lowercase();
        if !(n.starts_with("unins") && n.ends_with(".dat")) {
            continue;
        }
        let path = e.path();
        if !std::fs::symlink_metadata(&path).is_ok_and(|m| plain(&m) && m.is_file() && m.len() <= MAX_LOG_BYTES) {
            continue;
        }
        let patched = std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| patch_uninstall_log(&b, &from, &to));
        match patched {
            Ok(None) => {}
            Ok(Some(bytes)) => {
                let tmp = app.join(format!("{n}.bageo-new"));
                let done = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, &path));
                if let Err(err) = done {
                    let _ = std::fs::remove_file(&tmp);
                    log(&format!("{n} could not be updated ({err}); uninstalling may leave files of this version"));
                } else {
                    log(&format!("{n} names the files where they are now"));
                }
            }
            Err(err) => log(&format!("{n} was left as it is ({err}); uninstalling may leave files of this version")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_update::tests::tmp;

    fn read(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap()
    }

    /// A program folder with the old version, its data and settings, and a
    /// whole stage of the new one (a file only the new version has, one in
    /// a folder, and a data folder and `.env` that must not be taken).
    fn installed(d: &Path) -> PathBuf {
        let app = d.join("Bageo");
        let stage = app.join(STAGE_DIR);
        for (rel, body) in [("agent.exe", "old agent"), ("bageo-status.exe", "old status"), ("docs/a.md", "old a"), ("unins000.exe", "uninstaller"), (".env", "KEY=1"), ("data/calls/settings.json", "{}"), ("voice.wav", "made here")] {
            let p = app.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        for (rel, body) in [("agent.exe", "new agent"), ("bageo-status.exe", "new status"), ("docs/a.md", "new a"), ("docs/new.md", "only new"), ("data/calls/settings.json", "stage data"), (".env", "STAGE=1"), ("unins000.exe", "stage uninstaller")] {
            let p = stage.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        std::fs::write(stage.join(STAGED_MARK), "99.1.0\r\n").unwrap();
        app
    }

    /// The program folder of [installed] in a folder of its own, its
    /// `updates` with the notes Bageo writes before it starts the swap
    /// (`pending.json`, the stage's list) and the swap program's copy. The
    /// folders are whole paths with no link above them.
    fn ready(d: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::fs::canonicalize(d).unwrap();
        let app = installed(&root);
        let updates = root.join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        let p = crate::update_program::Pending { from: "2.6.2".into(), to: "99.1.0".into(), at: 1, sha256: String::new(), file: "x.exe".into() };
        std::fs::write(updates.join(crate::update_program::PENDING_FILE), serde_json::to_vec(&p).unwrap()).unwrap();
        write_stage_list(&updates, &list_stage(&app, "99.1.0").unwrap()).unwrap();
        let exe = updates.join("apply-99.1.0.exe");
        std::fs::write(&exe, "copy of Bageo").unwrap();
        (app, updates, exe)
    }

    fn unchanged(app: &Path, what: &str) {
        for (rel, body) in [("agent.exe", "old agent"), ("bageo-status.exe", "old status"), ("docs/a.md", "old a"), ("unins000.exe", "uninstaller"), (".env", "KEY=1"), ("data/calls/settings.json", "{}"), ("voice.wav", "made here")] {
            assert_eq!(read(&app.join(rel)), body, "{what}: {rel}");
        }
    }

    /// A whole stage goes into place by renaming; files of the folder that
    /// are not in the stage (made here) stay, and the data, `.env` and the
    /// uninstaller are never taken from a stage.
    #[test]
    fn a_whole_stage_is_put_in_place_and_the_data_stays() {
        let d = tmp();
        let app = installed(&d.0);
        assert_eq!(stage_ready(&app, "99.1.0"), Ok(()));
        let mut renames = 0;
        let n = swap_with(&app, &mut |a, b| {
            renames += 1;
            std::fs::rename(a, b)
        })
        .unwrap();
        assert_eq!(n, 4);
        assert_eq!(renames, 7, "three files set aside, four put in place");
        for (rel, body) in [("agent.exe", "new agent"), ("bageo-status.exe", "new status"), ("docs/a.md", "new a"), ("docs/new.md", "only new"), ("voice.wav", "made here"), (".env", "KEY=1"), ("data/calls/settings.json", "{}"), ("unins000.exe", "uninstaller")] {
            assert_eq!(read(&app.join(rel)), body, "{rel}");
        }
        assert_eq!(read(&app.join(ASIDE_DIR).join("agent.exe")), "old agent");
    }

    /// A rename that fails halfway (a file Windows keeps locked) puts every
    /// file back: the program folder is the old version again, the stage
    /// whole as it was.
    #[test]
    fn a_swap_that_fails_halfway_puts_the_old_version_back() {
        let d = tmp();
        let app = installed(&d.0);
        // The sixth rename: the new docs/a.md into place, after agent.exe and
        // bageo-status.exe were swapped and the old docs/a.md set aside.
        let mut calls = 0;
        let err = swap_with(&app, &mut |a, b| {
            calls += 1;
            if calls == 6 {
                return Err(std::io::Error::other("locked"));
            }
            std::fs::rename(a, b)
        })
        .unwrap_err();
        assert!(err.contains("locked") && err.ends_with("every file was put back"), "{err}");
        unchanged(&app, "after a failed swap");
        assert!(!app.join("docs").join("new.md").exists());
        assert_eq!(stage_ready(&app, "99.1.0"), Ok(()), "the stage is whole again");
        assert_eq!(read(&app.join(STAGE_DIR).join("agent.exe")), "new agent");
        // The first rename fails: nothing moved, nothing to put back.
        let err = swap_with(&app, &mut |_, _| Err(std::io::Error::other("denied"))).unwrap_err();
        assert!(err.ends_with("every file was put back"), "{err}");
        unchanged(&app, "first rename refused");
        // Putting back fails too: the answer names what is not back.
        let mut calls = 0;
        let err = swap_with(&app, &mut |a, b| {
            calls += 1;
            if calls >= 3 {
                return Err(std::io::Error::other("locked"));
            }
            std::fs::rename(a, b)
        })
        .unwrap_err();
        assert!(err.contains("not put back: agent.exe"), "{err}");
    }

    /// A rename refused for a moment (a scanner holding the file) goes
    /// through on a later try; one refused every time fails after the last.
    #[test]
    fn a_rename_refused_for_a_moment_is_tried_again() {
        let d = tmp();
        let (a, b) = (d.0.join("a"), d.0.join("b"));
        std::fs::write(&a, "x").unwrap();
        let mut n = 0;
        let mut flaky = |x: &Path, y: &Path| {
            n += 1;
            if n < 3 {
                return Err(std::io::Error::other("busy"));
            }
            std::fs::rename(x, y)
        };
        assert!(rename_patiently(&a, &b, 10, Duration::ZERO, &mut flaky).is_ok());
        assert_eq!(n, 3);
        assert_eq!(read(&b), "x");
        let mut m = 0;
        let mut never = |_: &Path, _: &Path| {
            m += 1;
            Err(std::io::Error::other("locked"))
        };
        assert!(rename_patiently(&b, &a, 4, Duration::ZERO, &mut never).is_err());
        assert_eq!(m, 4);
    }

    /// A setup stopped while it wrote the stage leaves one without its mark
    /// (or with another version's): it is never used, the old version stays,
    /// and the next start clears it.
    #[test]
    fn an_unfinished_stage_is_never_used_and_goes_at_the_next_start() {
        let d = tmp();
        let app = installed(&d.0);
        let updates = d.0.join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        std::fs::remove_file(app.join(STAGE_DIR).join(STAGED_MARK)).unwrap();
        assert!(stage_ready(&app, "99.1.0").is_err());
        std::fs::write(app.join(STAGE_DIR).join(STAGED_MARK), "99.0.9").unwrap();
        assert!(stage_ready(&app, "99.1.0").unwrap_err().contains("99.0.9"));
        std::fs::write(app.join(STAGE_DIR).join(STAGED_MARK), "99.1.0").unwrap();
        std::fs::remove_file(app.join(STAGE_DIR).join("bageo-status.exe")).unwrap();
        assert!(stage_ready(&app, "99.1.0").unwrap_err().contains("bageo-status.exe"));
        let mut lines = Vec::new();
        let mut launched = Vec::new();
        let done = apply(&app, &updates, "99.1.0", |_| true, &mut |l| lines.push(l.to_string()), |exe, after| launched.push((exe.to_path_buf(), after)));
        assert_eq!(done, Applied::NotStaged);
        unchanged(&app, "an unfinished stage");
        assert!(!app.join(STAGE_DIR).exists(), "given up");
        assert_eq!(launched, [(app.join(STATUS_APP), false)], "the status app comes back, Bageo with it");
        // Left by a setup that was stopped: the next start clears it.
        std::fs::create_dir_all(app.join(STAGE_DIR).join("docs")).unwrap();
        std::fs::write(app.join(STAGE_DIR).join("docs").join("half.md"), "half").unwrap();
        std::fs::write(updates.join("apply-99.1.0.exe"), "copy").unwrap();
        std::fs::write(updates.join("apply-99.1.0.log"), "log").unwrap();
        std::fs::write(updates.join(STAGE_LIST), "{}").unwrap();
        std::fs::write(app.join("is-AB12CD34EF.tmp"), "uninstaller being written").unwrap();
        clear_at_start(&app, &updates);
        assert!(!app.join(STAGE_DIR).exists() && !app.join("is-AB12CD34EF.tmp").exists() && !updates.join(STAGE_LIST).exists());
        assert!(!updates.join("apply-99.1.0.exe").exists() && updates.join("apply-99.1.0.log").exists());
        unchanged(&app, "after the start");
        // A swap that was itself stopped: left for the owner.
        std::fs::create_dir_all(app.join(ASIDE_DIR)).unwrap();
        std::fs::write(app.join(SWAP_NOTE), "{}").unwrap();
        clear_at_start(&app, &updates);
        assert!(app.join(ASIDE_DIR).exists());
    }

    /// The whole run: Bageo closed, the stage goes in, the status app is
    /// started to check the version; `pending.json` stays for that check.
    /// Bageo that does not close: nothing moves, the update is given up and
    /// the status app comes back (Bageo still runs, or starts with it).
    #[test]
    fn the_helper_swaps_once_bageo_closed_and_starts_it_again() {
        let d = tmp();
        let app = installed(&d.0);
        let updates = d.0.join("updates");
        std::fs::create_dir_all(&updates).unwrap();
        for f in [crate::update_program::PENDING_FILE, crate::update_program::CLOSING_FILE, "incoming-99.1.0.exe"] {
            std::fs::write(updates.join(f), "x").unwrap();
        }
        let mut launched = Vec::new();
        let done = apply(&app, &updates, "99.1.0", |_| false, &mut |_| {}, |exe, after| launched.push((exe.to_path_buf(), after)));
        assert_eq!(done, Applied::StillRunning);
        unchanged(&app, "Bageo did not close");
        assert!(!app.join(STAGE_DIR).exists() && !updates.join(crate::update_program::PENDING_FILE).exists());
        assert_eq!(launched, [(app.join(STATUS_APP), false)]);

        let app = installed(&d.0.join("again"));
        std::fs::write(updates.join(crate::update_program::PENDING_FILE), "x").unwrap();
        write_stage_list(&updates, &list_stage(&app, "99.1.0").unwrap()).unwrap();
        let mut launched = Vec::new();
        let done = apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |exe, after| launched.push((exe.to_path_buf(), after)));
        assert_eq!(done, Applied::Swapped);
        assert_eq!(read(&app.join("agent.exe")), "new agent");
        assert!(!app.join(STAGE_DIR).exists() && !app.join(ASIDE_DIR).exists() && !app.join(SWAP_NOTE).exists());
        assert!(!updates.join(STAGE_LIST).exists());
        assert!(updates.join(crate::update_program::PENDING_FILE).exists(), "the status app checks the version");
        assert!(!updates.join(crate::update_program::CLOSING_FILE).exists());
        assert_eq!(launched, [(app.join(STATUS_APP), true)]);
        assert_eq!(apply_main(&["one".into()]), 2);
    }

    /// The swap takes exactly the files Bageo listed when the setup ended,
    /// each unchanged: a file changed, added or taken away since (the swap
    /// may wait an hour for the calls) refuses the whole stage and nothing
    /// moves. The list must be for this version and this program folder.
    #[test]
    fn only_the_stage_bageo_checked_is_put_in_place() {
        let tampered: [(&str, fn(&Path)); 5] = [
            ("a file changed", |s| std::fs::write(s.join("agent.exe"), "other agent").unwrap()),
            ("a file added", |s| std::fs::write(s.join("evil.dll"), "x").unwrap()),
            ("a file in a folder added", |s| std::fs::write(s.join("docs").join("evil.md"), "x").unwrap()),
            ("a file taken away", |s| std::fs::remove_file(s.join("docs").join("new.md")).unwrap()),
            ("a file of the same size changed", |s| std::fs::write(s.join("docs").join("a.md"), "new b").unwrap()),
        ];
        for (what, change) in tampered {
            let d = tmp();
            let (app, updates, _) = ready(&d.0);
            change(&app.join(STAGE_DIR));
            let mut lines = Vec::new();
            let done = apply(&app, &updates, "99.1.0", |_| true, &mut |l| lines.push(l.to_string()), |_, _| {});
            assert_eq!(done, Applied::Refused, "{what}: {lines:?}");
            unchanged(&app, what);
            assert!(!app.join(STAGE_DIR).exists() && !app.join(SWAP_NOTE).exists(), "{what}: given up");
            assert!(!updates.join(crate::update_program::PENDING_FILE).exists(), "{what}");
        }
        // A list for another version or another program folder, or none.
        for what in ["another version", "another folder", "no list"] {
            let d = tmp();
            let (app, updates, _) = ready(&d.0);
            let mut list = read_stage_list(&updates).unwrap();
            match what {
                "another version" => list.to = "99.0.9".into(),
                "another folder" => list.app = d.0.join("elsewhere"),
                _ => {}
            }
            write_stage_list(&updates, &list).unwrap();
            if what == "no list" {
                std::fs::remove_file(updates.join(STAGE_LIST)).unwrap();
            }
            assert_eq!(apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |_, _| {}), Applied::Refused, "{what}");
            unchanged(&app, what);
        }
        // Unchanged: it goes in.
        let d = tmp();
        let (app, updates, _) = ready(&d.0);
        assert_eq!(verify_stage(&app, &read_stage_list(&updates).unwrap()).map(|h| h.len()), Ok(4));
        assert_eq!(apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |_, _| {}), Applied::Swapped);
        assert_eq!(read(&app.join("docs").join("new.md")), "only new");
    }

    /// A link anywhere the swap reads or writes is refused before anything
    /// moves: in the stage (to a file or a folder elsewhere), a file with a
    /// second name elsewhere, a folder of the program folder that leads
    /// elsewhere, `_old` or `_` as a link. Nothing outside is touched.
    #[cfg(unix)]
    #[test]
    fn a_link_on_the_way_is_never_followed() {
        use std::os::unix::fs::symlink;
        let outside = |d: &Path| {
            let o = d.join("outside");
            std::fs::create_dir_all(&o).unwrap();
            std::fs::write(o.join("a.md"), "outside a").unwrap();
            std::fs::write(o.join("new.md"), "outside new").unwrap();
            o
        };
        let cases: [(&str, fn(&Path, &Path)); 4] = [
            ("a file in the stage links elsewhere", |app, o| symlink(o.join("a.md"), app.join(STAGE_DIR).join("linked.md")).unwrap()),
            ("a folder in the stage links elsewhere", |app, o| symlink(o, app.join(STAGE_DIR).join("more")).unwrap()),
            ("a staged file has a second name elsewhere", |app, o| std::fs::hard_link(app.join(STAGE_DIR).join("docs").join("new.md"), o.join("second")).unwrap()),
            ("the stage is a link", |app, o| {
                let real = o.join("stage");
                std::fs::rename(app.join(STAGE_DIR), &real).unwrap();
                symlink(&real, app.join(STAGE_DIR)).unwrap();
            }),
        ];
        for (what, plant) in cases {
            let d = tmp();
            let (app, updates, _) = ready(&d.0);
            let o = outside(&d.0);
            plant(&app, &o);
            let done = apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |_, _| {});
            assert_eq!(done, Applied::Refused, "{what}");
            unchanged(&app, what);
            assert_eq!((read(&o.join("a.md")), read(&o.join("new.md"))), ("outside a".into(), "outside new".into()), "{what}");
        }
        // The program folder's docs folder leads elsewhere: the new files
        // would land there and the files there would be set aside.
        let d = tmp();
        let (app, updates, _) = ready(&d.0);
        let o = outside(&d.0);
        std::fs::remove_dir_all(app.join("docs")).unwrap();
        symlink(&o, app.join("docs")).unwrap();
        let done = apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |_, _| {});
        assert_eq!(done, Applied::PutBack);
        assert_eq!((read(&o.join("a.md")), read(&o.join("new.md"))), ("outside a".into(), "outside new".into()));
        assert_eq!(read(&app.join("agent.exe")), "old agent", "every file back");
        // `_old` planted as a link: removed as a link, never emptied through it.
        let d = tmp();
        let (app, updates, _) = ready(&d.0);
        let o = outside(&d.0);
        symlink(&o, app.join(ASIDE_DIR)).unwrap();
        assert_eq!(apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |_, _| {}), Applied::Refused);
        assert_eq!(read(&o.join("a.md")), "outside a");
        unchanged(&app, "_old a link");
    }

    /// A swap that was stopped before (its note still there) is left as it
    /// is for the status app: no second swap writes over it.
    #[test]
    fn a_swap_note_there_already_stops_a_second_swap() {
        let d = tmp();
        let (app, updates, _) = ready(&d.0);
        std::fs::write(app.join(SWAP_NOTE), r#"{"to":"99.0.9"}"#).unwrap();
        let mut launched = Vec::new();
        let done = apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |exe, after| launched.push((exe.to_path_buf(), after)));
        assert_eq!(done, Applied::Refused);
        unchanged(&app, "a note there");
        assert_eq!(read(&app.join(SWAP_NOTE)), r#"{"to":"99.0.9"}"#);
        assert!(updates.join(crate::update_program::PENDING_FILE).exists(), "the status app offers the version from before");
        assert_eq!(launched, [(app.join(STATUS_APP), false)]);
    }

    /// The swap program takes nothing but what Bageo started it for: a
    /// version `x.y.z` named by `pending.json` and the stage's list, the
    /// program folder the list names (one that holds Bageo), its own copy in
    /// the `updates` folder, whole paths with no link on the way. Anything
    /// else ends it at once with code 2 and nothing touched.
    #[test]
    fn the_swap_program_takes_only_what_bageo_started_it_for() {
        let d = tmp();
        let (app, updates, exe) = ready(&d.0);
        assert_eq!(check_args(&app, &updates, "99.1.0", &exe), Ok(()));
        let other = std::fs::canonicalize(&d.0).unwrap().join("Other");
        std::fs::create_dir_all(other.join(STAGE_DIR)).unwrap();
        for p in PROGRAMS {
            std::fs::write(other.join(p), "another program").unwrap();
        }
        std::fs::write(other.join(STAGE_DIR).join("keep"), "keep").unwrap();
        let wrong: Vec<(&str, PathBuf, PathBuf, &str, PathBuf)> = vec![
            ("a version with a path", app.clone(), updates.clone(), "..\\..\\x", exe.clone()),
            ("not x.y.z", app.clone(), updates.clone(), "99.1", exe.clone()),
            ("another program folder", other.clone(), updates.clone(), "99.1.0", exe.clone()),
            ("a relative folder", PathBuf::from("Bageo"), updates.clone(), "99.1.0", exe.clone()),
            ("a folder without Bageo", updates.clone(), updates.clone(), "99.1.0", exe.clone()),
            ("not its own copy", app.clone(), updates.clone(), "99.1.0", app.join("agent.exe")),
            ("another version's copy", app.clone(), updates.clone(), "99.2.0", updates.join("apply-99.2.0.exe")),
        ];
        for (what, a, u, v, e) in &wrong {
            assert!(check_args(a, u, v, e).is_err(), "{what}");
        }
        // No pending.json for it, or one for another version.
        std::fs::write(updates.join(crate::update_program::PENDING_FILE), r#"{"from":"2.6.2","to":"99.0.9","at":1,"sha256":"","file":"x"}"#).unwrap();
        assert!(check_args(&app, &updates, "99.1.0", &exe).unwrap_err().contains("pending.json"));
        std::fs::remove_file(updates.join(crate::update_program::PENDING_FILE)).unwrap();
        assert!(check_args(&app, &updates, "99.1.0", &exe).is_err());
        // Called by anything with made-up folders: nothing is touched (the
        // old program gave such a stage up, removing it, and started the
        // status app it found there).
        let args = [other.to_string_lossy().into_owned(), updates.to_string_lossy().into_owned(), "99.1.0".to_string()];
        assert_eq!(apply_main(&args), 2);
        assert_eq!(read(&other.join(STAGE_DIR).join("keep")), "keep");
        unchanged(&app, "called with made-up folders");
    }

    #[cfg(unix)]
    #[test]
    fn a_program_folder_reached_through_a_link_is_refused() {
        let d = tmp();
        let (app, updates, exe) = ready(&d.0);
        let link = std::fs::canonicalize(&d.0).unwrap().join("BageoLink");
        std::os::unix::fs::symlink(&app, &link).unwrap();
        assert!(check_args(&link, &updates, "99.1.0", &exe).unwrap_err().contains("is a link"));
        assert!(no_link_on_the_way(&link.join("x")).is_err());
        assert!(no_link_on_the_way(&app.join("x")).is_ok());
    }

    /// An uninstall log as Inno Setup writes it: `recs` after a header of
    /// the 64-bit id.
    fn uninstall_log(recs: Vec<LogRec>) -> Vec<u8> {
        let mut header = vec![0u8; LOG_HEADER];
        header[..LOG_IDS[1].len()].copy_from_slice(LOG_IDS[1]);
        header[64..64 + 4].copy_from_slice(b"Bage");
        header[320..324].copy_from_slice(&1054i32.to_le_bytes());
        header[324..328].copy_from_slice(&(recs.len() as u32).to_le_bytes());
        write_uninstall_log(&UninstallLog { header, recs })
    }

    fn names_in(bytes: &[u8]) -> Vec<Vec<String>> {
        read_uninstall_log(bytes).unwrap().recs.iter().filter(|r| r.typ == LOG_DELETE_FILE || r.typ == LOG_DELETE_DIR_OR_FILES).map(|r| log_strings(&r.data).unwrap()).collect()
    }

    /// After a swap the uninstaller's log names the files that came from
    /// the stage where they are now (as `inno_updater` did): `{app}\_\x` is
    /// `{app}\x`, `{app}\_` is `{app}`; `{app}\_old` and everything else
    /// stay as they were, other records byte for byte, the blocks and
    /// checksums right across a block boundary.
    #[test]
    fn the_uninstall_log_names_the_files_where_they_are_after_the_swap() {
        let s = |v: &[&str]| log_strings_data(&v.iter().map(|x| x.to_string()).collect::<Vec<_>>());
        let app = "C:\\Users\\someone\\AppData\\Local\\Programs\\Bageo";
        let long: Vec<String> = (0..300).map(|i| format!("{app}\\_\\docs\\page-{i:03}.md")).collect();
        let recs = vec![
            LogRec { typ: 0x10, extra: 0, data: vec![1, 2, 3] },
            LogRec { typ: LOG_DELETE_FILE, extra: 0, data: s(&[&format!("{app}\\agent.exe")]) },
            LogRec { typ: LOG_DELETE_FILE, extra: 0, data: s(&[&format!("{app}\\_\\agent.exe")]) },
            LogRec { typ: LOG_DELETE_FILE, extra: 5, data: log_strings_data(&long) },
            LogRec { typ: LOG_DELETE_DIR_OR_FILES, extra: 9, data: s(&[&format!("{app}\\_"), &format!("{app}\\_old\\x"), &format!("{}\\_\\Y", app.to_uppercase())]) },
            LogRec { typ: 0x86, extra: 0, data: s(&[&format!("{app}\\_\\not a file record")]) },
        ];
        let before = uninstall_log(recs);
        assert!(before.len() > LOG_HEADER + 2 * LOG_BLOCK, "a record across blocks");
        assert_eq!(write_uninstall_log(&read_uninstall_log(&before).unwrap()), before, "read and written back: the same bytes");
        let after = patch_uninstall_log(&before, &format!("{app}\\_"), app).unwrap().expect("changed");
        let names = names_in(&after);
        assert_eq!(names[0], [format!("{app}\\agent.exe")]);
        assert_eq!(names[1], [format!("{app}\\agent.exe")]);
        assert_eq!(names[2], (0..300).map(|i| format!("{app}\\docs\\page-{i:03}.md")).collect::<Vec<_>>());
        // "Delete {app}\_ with all in it" stays so: never "{app}", which would take the data.
        assert_eq!(names[3], [format!("{app}\\_"), format!("{app}\\_old\\x"), format!("{app}\\Y")]);
        assert_eq!(rebased(&format!("{app}\\_"), &format!("{app}\\_"), app), None);
        assert_eq!(rebased(&format!("{app}\\_\\"), &format!("{app}\\_"), app), None);
        assert_eq!(rebased(&format!("{app}\\_x"), &format!("{app}\\_"), app), None);
        let (b, a) = (read_uninstall_log(&before).unwrap(), read_uninstall_log(&after).unwrap());
        assert_eq!((a.recs[0].clone(), a.recs[5].clone()), (b.recs[0].clone(), b.recs[5].clone()), "other records stay");
        assert_eq!(a.recs.iter().map(|r| (r.typ, r.extra)).collect::<Vec<_>>(), b.recs.iter().map(|r| (r.typ, r.extra)).collect::<Vec<_>>());
        assert_eq!(&after[..320], &before[..320], "the header's names stay");
        assert_eq!(patch_uninstall_log(&after, &format!("{app}\\_"), app), Ok(None), "nothing left to change");
        // Damaged or not a log: an error, never a guess.
        let mut bad = before.clone();
        bad[LOG_HEADER + 20] ^= 1;
        assert!(patch_uninstall_log(&bad, &format!("{app}\\_"), app).is_err());
        let mut bad = before.clone();
        bad[10] ^= 1;
        assert!(patch_uninstall_log(&bad, &format!("{app}\\_"), app).is_err());
        assert!(patch_uninstall_log(b"not a log", "x", "y").is_err());
        // A log newer than this knows is left alone.
        let mut newer = read_uninstall_log(&before).unwrap();
        newer.header[320..324].copy_from_slice(&(LOG_HIGHEST_VERSION + 1).to_le_bytes());
        assert!(patch_uninstall_log(&write_uninstall_log(&newer), &format!("{app}\\_"), app).unwrap_err().contains("newer"));
    }

    /// A header that counts far more records than the log holds (damaged or
    /// forged) reserves no more room than the log could hold, and is refused.
    #[test]
    fn a_forged_record_count_reserves_no_more_than_the_log_holds() {
        assert_eq!(records_room(3, 1000), 3);
        assert_eq!(records_room(u32::MAX as usize, 1000), 100);
        assert_eq!(records_room(usize::MAX, 0), 0);
        let mut log = read_uninstall_log(&uninstall_log(vec![LogRec { typ: LOG_DELETE_FILE, extra: 0, data: log_strings_data(&["C:\\x".to_string()]) }])).unwrap();
        log.header[324..328].copy_from_slice(&u32::MAX.to_le_bytes());
        let forged = write_uninstall_log(&log);
        assert!(read_uninstall_log(&forged).unwrap_err().contains("cut"));
    }

    /// The swap program starts only while its copy is held: a start Windows
    /// refuses for a moment is tried again, the copy still held, and one
    /// refused every time fails (the update is called off) instead of
    /// starting without it. Other errors are not tried again.
    #[test]
    fn the_swap_program_never_starts_without_its_copy_held() {
        struct Held<'a>(&'a std::cell::Cell<bool>);
        impl Drop for Held<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let busy = || std::io::Error::from_raw_os_error(32);
        let let_go = std::cell::Cell::new(false);
        let mut tries = 0;
        let started = start_held(Held(&let_go), 5, Duration::ZERO, || {
            assert!(!let_go.get(), "started without the copy held");
            tries += 1;
            if tries < 3 {
                Err(busy())
            } else {
                Ok(tries)
            }
        });
        assert_eq!(started.unwrap(), 3);
        assert!(let_go.get(), "let go once started");
        let let_go = std::cell::Cell::new(false);
        let mut tries = 0;
        let refused = start_held(Held(&let_go), 4, Duration::ZERO, || -> std::io::Result<()> {
            assert!(!let_go.get(), "started without the copy held");
            tries += 1;
            Err(busy())
        });
        assert_eq!((refused.unwrap_err().raw_os_error(), tries), (Some(32), 4));
        assert!(let_go.get());
        let mut tries = 0;
        let other = start_held((), 4, Duration::ZERO, || -> std::io::Result<()> {
            tries += 1;
            Err(std::io::Error::other("not there"))
        });
        assert!(other.is_err() && tries == 1);
    }

    /// The whole swap, with the uninstaller's log the staging setup left:
    /// once the files are in place it names them there. A log that cannot be
    /// read stays as it is and the swap still counts.
    #[test]
    fn the_swap_points_the_uninstall_log_at_the_program_folder() {
        let d = tmp();
        let (app, updates, _) = ready(&d.0);
        let to = app.to_string_lossy().into_owned();
        let staged = |rel: &str| log_strings_data(&[format!("{to}\\_\\{rel}")]);
        let recs = vec![LogRec { typ: LOG_DELETE_FILE, extra: 0, data: staged("agent.exe") }, LogRec { typ: LOG_DELETE_FILE, extra: 0, data: staged("docs\\new.md") }];
        std::fs::write(app.join("unins000.dat"), uninstall_log(recs)).unwrap();
        std::fs::write(app.join("unins001.dat"), "not a log").unwrap();
        let mut lines = Vec::new();
        assert_eq!(apply(&app, &updates, "99.1.0", |_| true, &mut |l| lines.push(l.to_string()), |_, _| {}), Applied::Swapped);
        assert_eq!(names_in(&std::fs::read(app.join("unins000.dat")).unwrap()), [[format!("{to}\\agent.exe")], [format!("{to}\\docs\\new.md")]]);
        assert_eq!(read(&app.join("unins001.dat")), "not a log");
        assert!(lines.iter().any(|l| l.starts_with("unins001.dat was left as it is")), "{lines:?}");
        assert!(!app.join("unins000.dat.bageo-new").exists());
    }

    /// A real log written by Inno Setup (`BAGEO_UNINSTALL_LOG=<unins000.dat>`,
    /// e.g. inno-updater's `src/fixtures/unins000.dat`): every record reads,
    /// written back it reads as the same records and header (its blocks may
    /// be cut differently: a log added to by several setups ends each with a
    /// short block), and a folder it names is pointed elsewhere.
    #[test]
    #[ignore = "needs a real unins000.dat"]
    fn a_real_uninstall_log_reads_and_writes_back_the_same() {
        let path = std::env::var("BAGEO_UNINSTALL_LOG").expect("BAGEO_UNINSTALL_LOG");
        let bytes = std::fs::read(path).unwrap();
        let log = read_uninstall_log(&bytes).unwrap();
        let again = read_uninstall_log(&write_uninstall_log(&log)).unwrap();
        assert!(again.recs == log.recs, "the records come back the same");
        assert!(again.header[..328] == log.header[..328] && again.header[332..444] == log.header[332..444], "the header stays");
        let file_recs: Vec<&LogRec> = log.recs.iter().filter(|r| r.typ == LOG_DELETE_FILE || r.typ == LOG_DELETE_DIR_OR_FILES).collect();
        assert!(!file_recs.is_empty() && file_recs.iter().all(|r| log_strings(&r.data).is_ok()), "{} records of files", file_recs.len());
        assert_eq!(patch_uninstall_log(&bytes, "Z:\\nothing-here\\_", "Z:\\nothing-here"), Ok(None));
        let first = file_recs.iter().flat_map(|r| log_strings(&r.data).unwrap()).find(|n| n.matches('\\').count() >= 2).unwrap();
        let from = first[..first.rfind('\\').unwrap()].to_string();
        let to = format!("{from}-moved");
        let patched = patch_uninstall_log(&bytes, &from, &to).unwrap().expect("changed");
        let names: Vec<String> = read_uninstall_log(&patched).unwrap().recs.iter().filter(|r| r.typ == LOG_DELETE_FILE || r.typ == LOG_DELETE_DIR_OR_FILES).flat_map(|r| log_strings(&r.data).unwrap()).collect();
        let old: Vec<String> = file_recs.iter().flat_map(|r| log_strings(&r.data).unwrap()).collect();
        assert_eq!(names.len(), old.len());
        for (n, o) in names.iter().zip(&old) {
            assert!(*n == rebased(o, &from, &to).unwrap_or_else(|| o.clone()), "a name pointed wrongly");
        }
        println!("{} records, {} of files, {} names under the folder", log.recs.len(), file_recs.len(), old.iter().filter(|o| rebased(o, &from, &to).is_some()).count());
    }
}
