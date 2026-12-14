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
//! Once the stage is whole and no call is going on, Bageo starts this
//! program ([APPLY_ARG], a copy of the Bageo that runs, from the data
//! folder's `updates`) and closes itself. It waits for Bageo and its status
//! app to be gone, then moves each staged file into place by renaming:
//! the file there now is renamed into [ASIDE_DIR] first, then the new one
//! into its place ([swap_with]). A rename that fails puts back every file
//! moved so far ([undo]), so the program folder is the old version again.
//! Either way the status app is started again, which starts Bageo (with
//! `--after-update` after a swap, so that it checks the version). The data
//! folder, `.env`, the copy to roll back to and the uninstaller are never
//! part of a stage ([protected]).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::json;

/// In the program folder: the new version, written by the setup.
pub(crate) const STAGE_DIR: &str = "_";
/// In the program folder: the files a swap replaced, until it is done.
pub(crate) const ASIDE_DIR: &str = "_old";
/// In the stage: written by the setup last, the version (`x.y.z`) it holds.
pub(crate) const STAGED_MARK: &str = ".bageo-staged";
/// In the program folder while a swap runs; a swap that was itself stopped
/// leaves it, and with it [ASIDE_DIR], for the owner (and the copy in
/// `rollback`, which the status app can put back).
pub(crate) const SWAP_NOTE: &str = "_swap.json";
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

/// Never taken from a stage, whatever it holds: Bageo's data and settings,
/// the copy to roll back to, the uninstaller and the update's own folders.
fn protected(first: &str) -> bool {
    let n = first.to_ascii_lowercase();
    matches!(n.as_str(), "data" | ".env" | "rollback" | "rollback.new" | STAGE_DIR | ASIDE_DIR | SWAP_NOTE) || n.starts_with("unins")
}

/// The stage's files, relative to it and sorted; the mark and anything
/// [protected] left out, links never followed.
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
            let t = e.file_type()?;
            if t.is_dir() {
                walk(root, &r, out)?;
            } else if t.is_file() {
                out.push(r);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(stage, Path::new(""), &mut out)?;
    out.sort();
    Ok(out)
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
/// rename that fails puts everything moved so far back ([undo]). The number
/// of files moved.
pub(crate) fn swap_with(app: &Path, rename: &mut dyn FnMut(&Path, &Path) -> std::io::Result<()>) -> Result<usize, String> {
    let stage = app.join(STAGE_DIR);
    let aside = app.join(ASIDE_DIR);
    let files = staged_files(&stage).map_err(|e| format!("{STAGE_DIR}: {e}"))?;
    if files.is_empty() {
        return Err(format!("{STAGE_DIR} holds no file"));
    }
    if aside.exists() {
        std::fs::remove_dir_all(&aside).map_err(|e| format!("{ASIDE_DIR} from before cannot be removed: {e}"))?;
    }
    let mut done: Vec<Moved> = Vec::new();
    for rel in &files {
        let dest = app.join(rel);
        let step = (|| -> std::io::Result<()> {
            if let Some(dir) = dest.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let had_old = std::fs::symlink_metadata(&dest).is_ok();
            if had_old {
                let a = aside.join(rel);
                if let Some(dir) = a.parent() {
                    std::fs::create_dir_all(dir)?;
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
/// the stage goes, and so do `pending.json` (nothing was replaced, there is
/// nothing to check or put back), `closing.json` and the downloaded setup.
pub(crate) fn give_up(app: &Path, updates: &Path) {
    let _ = std::fs::remove_dir_all(app.join(STAGE_DIR));
    clear_setup_temp(app);
    for f in [crate::update_program::PENDING_FILE, crate::update_program::CLOSING_FILE] {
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
    /// A rename failed and every file is back as it was.
    PutBack,
    /// A rename failed and some files could not be put back.
    Broken,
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
        let note = app.join(SWAP_NOTE);
        let _ = std::fs::write(&note, json!({ "to": version }).to_string());
        match swap_with(app, &mut |a, b| rename_patiently(a, b, RENAME_TRIES, RENAME_EVERY, &mut |x, y| std::fs::rename(x, y))) {
            Ok(n) => {
                log(&format!("Bageo {version} is in place ({n} files)"));
                let _ = std::fs::remove_dir_all(app.join(ASIDE_DIR));
                let _ = std::fs::remove_dir_all(app.join(STAGE_DIR));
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
                // pending.json stays: the status app checks the version and
                // offers the copy in `rollback`.
                log(&format!("the swap failed and not every file is back: {e}"));
                Applied::Broken
            }
        }
    };
    let status = app.join(STATUS_APP);
    if status.exists() && !in_use(&status) {
        log("starting Bageo Status");
        launch(&status, matches!(outcome, Applied::Swapped | Applied::Broken));
    }
    outcome
}

/// `agent apply-update <program folder> <updates folder> <version>`: the
/// exit code is 0 only when the new version is in place.
pub(crate) fn apply_main(args: &[String]) -> i32 {
    let [app, updates, version] = args else {
        eprintln!("usage: agent {APPLY_ARG} <program folder> <updates folder> <version>");
        return 2;
    };
    let (app, updates) = (PathBuf::from(app), PathBuf::from(updates));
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

/// Starts this program for `version` from a copy of the Bageo that runs
/// (put into `updates`): it outlives Bageo, which closes next.
#[cfg(windows)]
pub(crate) fn spawn_apply(app: &Path, updates: &Path, version: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    let copy = updates.join(format!("{HELPER_PREFIX}{version}.exe"));
    std::fs::copy(std::env::current_exe()?, &copy)?;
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
        .spawn()?;
    Ok(())
}

/// Only the Windows setup install swaps this way.
#[cfg(not(windows))]
pub(crate) fn spawn_apply(_app: &Path, _updates: &Path, _version: &str) -> std::io::Result<()> {
    Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "only the Windows setup install swaps a stage"))
}

/// At start-up: a stage that was never used (a setup stopped or failed, an
/// update given up) and what a finished swap left go, and so do this
/// program's copies and logs but the latest log. A swap that was itself
/// stopped ([SWAP_NOTE]) is left as it is, with what it set aside.
pub(crate) fn clear_at_start(app: &Path, updates: &Path) {
    if app.join(SWAP_NOTE).exists() {
        tracing::warn!("program update: a swap was stopped before it ended; {ASIDE_DIR} keeps the files it replaced");
    } else {
        let _ = std::fs::remove_dir_all(app.join(STAGE_DIR));
        let _ = std::fs::remove_dir_all(app.join(ASIDE_DIR));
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
        std::fs::write(app.join("is-AB12CD34EF.tmp"), "uninstaller being written").unwrap();
        clear_at_start(&app, &updates);
        assert!(!app.join(STAGE_DIR).exists() && !app.join("is-AB12CD34EF.tmp").exists());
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
        let mut launched = Vec::new();
        let done = apply(&app, &updates, "99.1.0", |_| true, &mut |_| {}, |exe, after| launched.push((exe.to_path_buf(), after)));
        assert_eq!(done, Applied::Swapped);
        assert_eq!(read(&app.join("agent.exe")), "new agent");
        assert!(!app.join(STAGE_DIR).exists() && !app.join(ASIDE_DIR).exists() && !app.join(SWAP_NOTE).exists());
        assert!(updates.join(crate::update_program::PENDING_FILE).exists(), "the status app checks the version");
        assert!(!updates.join(crate::update_program::CLOSING_FILE).exists());
        assert_eq!(launched, [(app.join(STATUS_APP), true)]);
        assert_eq!(apply_main(&["one".into()]), 2);
    }
}
