// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! After Bageo updated itself (the Windows setup it started, see
//! crates/agent/src/update_program.rs): while its `pending.json` is in the
//! data folder, this program waits up to [CHECK_FOR] for Bageo to answer as
//! the new version. It does: the note goes. It does not: the owner is asked
//! whether to put the previous version back ([put_back]: the program files
//! kept in the program folder's `rollback` folder; the data folder is not
//! touched). The setup starts this program again with `--after-update`; the
//! check runs whenever the note is there, so it also runs at the next start
//! after a setup that failed (that one starts nothing). `--rollback` puts the
//! previous version back before Bageo starts.
//!
//! Before that, while the setup waits: Bageo closes itself and writes
//! `closing.json` first ([read_closing]). This program then lets it close
//! without stopping it or starting it again, and closes too ([close_for_update]),
//! so that the setup can replace both; a call that began in that moment
//! keeps Bageo, which then removes its note, and this program stays. Only a
//! note written since this program started counts: the one the setup started
//! it after is older.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::local;
use crate::state::Shared;

/// Puts the previous version back, then starts as usual.
pub const ROLLBACK_ARG: &str = "--rollback";
const UPDATES_DIR: &str = "updates";
const PENDING_FILE: &str = "pending.json";
/// Written by Bageo once the setup of its update runs (`CLOSING_FILE` in
/// crates/agent/src/update_program.rs); the setup removes it.
const CLOSING_FILE: &str = "closing.json";
/// A `closing.json` older than this is left over, not heeded.
const CLOSING_FRESH_SECS: i64 = 120;
/// How long Bageo gets to close itself before this program closes anyway
/// (Bageo is then left running and the setup gives up).
const LET_CLOSE_FOR: Duration = Duration::from_secs(60);
const CLOSING_EVERY: Duration = Duration::from_secs(1);
/// How long Bageo takes to decide whether it closes after its note (a call
/// may keep it; `CLOSE_AFTER` in crates/agent/src/update_program.rs, 3 s).
const DECIDE_FOR: Duration = Duration::from_secs(6);
const INCOMING_PREFIX: &str = "incoming-";
const ROLLBACK_DIR: &str = "rollback";
/// A program file set aside while the previous one is put back (one still
/// running cannot be deleted, only renamed); removed at the next start.
const OLD_SUFFIX: &str = ".bageo-old";
/// How long Bageo has to answer as the new version.
const CHECK_FOR: Duration = Duration::from_secs(90);
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// What Bageo wrote before it started the setup.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Pending {
    pub from: String,
    pub to: String,
}

/// The note in `data_dir`, when an update was started.
pub fn read_pending(data_dir: &Path) -> Option<Pending> {
    let bytes = fs::read(data_dir.join(UPDATES_DIR).join(PENDING_FILE)).ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// The note and the setup it was for go.
pub fn clear_pending(data_dir: &Path) {
    let dir = data_dir.join(UPDATES_DIR);
    let _ = fs::remove_file(dir.join(PENDING_FILE));
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with(INCOMING_PREFIX) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
}

/// Bageo's `/health` says it is version `to`.
pub fn is_version(health: &Value, to: &str) -> bool {
    health.get("version").and_then(Value::as_str) == Some(to)
}

/// The version Bageo is closing for, when `data_dir` holds a `closing.json`
/// written since `since` and within [CLOSING_FRESH_SECS] of `now` (seconds
/// since 1970).
pub fn read_closing(data_dir: &Path, since: i64, now: i64) -> Option<String> {
    let bytes = fs::read(data_dir.join(UPDATES_DIR).join(CLOSING_FILE)).ok()?;
    if bytes.len() > 4096 {
        return None;
    }
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    let at = v.get("at").and_then(Value::as_i64)?;
    let to = v.get("to").and_then(Value::as_str)?;
    (at >= since && (0..=CLOSING_FRESH_SECS).contains(&(now - at))).then(|| to.to_string())
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// Waits for Bageo to say it closes for its update; then lets it close (it
/// is neither stopped nor started again), gives it [LET_CLOSE_FOR] and
/// closes this program, so that the setup can replace both. When the note
/// goes while Bageo still runs (a call began, Bageo stays), Bageo is watched
/// again and this program stays.
pub async fn close_for_update(app: AppHandle) {
    let Some(data_dir) = app.state::<Shared>().local.as_ref().map(|l| l.data_dir().to_path_buf()) else { return };
    let since = now_secs();
    loop {
        while read_closing(&data_dir, since, now_secs()).is_none() {
            tokio::time::sleep(CLOSING_EVERY).await;
        }
        let Some(mut child) = local::let_go(&app) else {
            // Not started here: Bageo decides within a few seconds whether it stays.
            tokio::time::sleep(DECIDE_FOR).await;
            if read_closing(&data_dir, since, now_secs()).is_none() {
                local::take_back(&app, None);
                continue;
            }
            app.exit(0);
            return;
        };
        let deadline = Instant::now() + LET_CLOSE_FOR;
        loop {
            if !matches!(child.try_wait(), Ok(None)) || Instant::now() >= deadline {
                app.exit(0);
                return;
            }
            if read_closing(&data_dir, since, now_secs()).is_none() {
                local::take_back(&app, Some(child));
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

/// Puts the program files kept in `app/rollback` back into `app`: each one
/// there now is renamed aside first (a running one can be renamed, not
/// replaced), then the kept one is copied in. A copy that fails puts that
/// file back as it was and stops. The number of files put back.
pub fn put_back(app: &Path) -> Result<usize, String> {
    let kept = app.join(ROLLBACK_DIR);
    let mut names: Vec<String> = fs::read_dir(&kept)
        .map_err(|e| format!("{ROLLBACK_DIR}: {e}"))?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    if names.is_empty() {
        return Err(format!("{ROLLBACK_DIR} holds no program file"));
    }
    for name in &names {
        let dest = app.join(name);
        let aside = app.join(format!("{name}{OLD_SUFFIX}"));
        let _ = fs::remove_file(&aside);
        let moved = dest.exists() && fs::rename(&dest, &aside).is_ok();
        if dest.exists() && !moved {
            return Err(format!("{name} cannot be set aside"));
        }
        if let Err(e) = fs::copy(kept.join(name), &dest) {
            if moved {
                let _ = fs::remove_file(&dest);
                let _ = fs::rename(&aside, &dest);
            }
            return Err(format!("{name}: {e}"));
        }
    }
    clear_old(app);
    Ok(names.len())
}

/// Removes the files a put-back set aside (those still running stay until
/// the next start).
pub fn clear_old(app: &Path) {
    let Ok(rd) = fs::read_dir(app) else { return };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().ends_with(OLD_SUFFIX) {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// The folder this program runs from (Bageo's program folder).
pub fn program_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(Path::to_path_buf)
}

/// The question after an update that did not come up: title, then text.
pub fn texts(lang: &str) -> (&'static str, &'static str) {
    match lang {
        "zh-TW" => ("還原上一版？", "Bageo 沒有更新成功。按「是」放回更新前的版本，資料不會變。"),
        "zh-CN" => ("还原上一版？", "Bageo 没有更新成功。按“是”放回更新前的版本，数据不会变。"),
        "ja" => ("前のバージョンに戻しますか？", "Bageo を更新できませんでした。「はい」で更新前のバージョンに戻します。データはそのままです。"),
        "ko" => ("이전 버전으로 되돌릴까요?", "Bageo를 업데이트하지 못했습니다. '예'를 누르면 업데이트 전 버전으로 되돌립니다. 데이터는 그대로입니다."),
        "es" => ("¿Volver a la versión anterior?", "Bageo no se actualizó. Pulse «Sí» para volver a la versión de antes; los datos no cambian."),
        "fr" => ("Revenir à la version précédente ?", "Bageo n'a pas été mis à jour. Choisissez « Oui » pour revenir à la version d'avant ; les données ne changent pas."),
        "de" => ("Vorherige Version wiederherstellen?", "Bageo wurde nicht aktualisiert. Mit „Ja“ kommt die Version von vorher zurück; die Daten bleiben gleich."),
        "pt" => ("Voltar à versão anterior?", "O Bageo não foi atualizado. Toque em \"Sim\" para voltar à versão anterior; os dados não mudam."),
        _ => ("Go back to the previous version?", "Bageo did not update. Choose Yes to put back the version from before; your data stays the same."),
    }
}

/// Asks yes or no in a system dialog; false when there is none.
#[cfg(windows)]
fn ask(title: &str, text: &str) -> bool {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    const MB_YESNO: u32 = 0x0000_0004;
    const MB_ICONWARNING: u32 = 0x0000_0030;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;
    const MB_TOPMOST: u32 = 0x0004_0000;
    const IDYES: i32 = 6;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (t, c) = (wide(text), wide(title));
    // SAFETY: both are NUL-terminated UTF-16 strings that outlive the call; no owner window.
    unsafe { MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST) == IDYES }
}

#[cfg(not(windows))]
fn ask(_title: &str, _text: &str) -> bool {
    false
}

/// Puts the previous version back before Bageo starts (`--rollback`).
pub fn rollback_now(app: &AppHandle) -> Result<usize, String> {
    let dir = program_dir().ok_or("no program folder")?;
    let n = put_back(&dir)?;
    if let Some(local) = app.state::<Shared>().local.as_ref() {
        clear_pending(local.data_dir());
    }
    Ok(n)
}

/// While an update's note is there: waits for Bageo to answer as the new
/// version; when it does not, offers to put the previous one back.
pub async fn watch(app: AppHandle) {
    let shared = app.state::<Shared>();
    let Some(local) = shared.local.as_ref() else { return };
    let data_dir = local.data_dir().to_path_buf();
    let Some(pending) = read_pending(&data_dir) else { return };
    let Ok(client) = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build() else { return };
    let deadline = Instant::now() + CHECK_FOR;
    loop {
        if let Ok(resp) = client.get(format!("{}health", local.base)).send().await {
            if resp.json::<Value>().await.is_ok_and(|h| is_version(&h, &pending.to)) {
                clear_pending(&data_dir);
                return;
            }
        }
        if Instant::now() >= deadline {
            break;
        }
        tokio::time::sleep(CHECK_EVERY).await;
    }
    let lang = crate::status::resolve_lang(None, &sys_locale::get_locale().unwrap_or_default());
    let (title, text) = texts(&lang);
    let yes = tauri::async_runtime::spawn_blocking(move || ask(title, text)).await.unwrap_or(false);
    // No: the note stays, and the question comes again at the next start.
    if !yes {
        return;
    }
    let Some(dir) = program_dir() else { return };
    let handle = app.clone();
    let done = tauri::async_runtime::spawn_blocking(move || local::restart_with(&handle, || put_back(&dir))).await;
    if matches!(done, Ok(Ok(_))) {
        clear_pending(&data_dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tmp(name: &str) -> Dir {
        let d = std::env::temp_dir().join(format!("bageo-status-update-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    /// The kept program files come back; the data folder, .env and other
    /// files stay as they are; nothing set aside is left.
    #[test]
    fn the_previous_program_files_are_put_back_and_the_data_stays() {
        let d = tmp("put-back");
        let app = &d.0;
        fs::create_dir_all(app.join(ROLLBACK_DIR)).unwrap();
        fs::create_dir_all(app.join("data").join("calls")).unwrap();
        for (name, now, before) in [("agent.exe", "new agent", "old agent"), ("bageo-status.exe", "new status", "old status")] {
            fs::write(app.join(name), now).unwrap();
            fs::write(app.join(ROLLBACK_DIR).join(name), before).unwrap();
        }
        fs::write(app.join(ROLLBACK_DIR).join("gone.dll"), "old dll").unwrap();
        fs::write(app.join("data").join("calls").join("settings.json"), "{}").unwrap();
        fs::write(app.join(".env"), "KEY=1").unwrap();
        assert_eq!(put_back(app), Ok(3));
        assert_eq!(fs::read_to_string(app.join("agent.exe")).unwrap(), "old agent");
        assert_eq!(fs::read_to_string(app.join("bageo-status.exe")).unwrap(), "old status");
        assert_eq!(fs::read_to_string(app.join("gone.dll")).unwrap(), "old dll");
        assert_eq!(fs::read_to_string(app.join("data").join("calls").join("settings.json")).unwrap(), "{}");
        assert_eq!(fs::read_to_string(app.join(".env")).unwrap(), "KEY=1");
        assert!(fs::read_dir(app).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(OLD_SUFFIX)));
        // Nothing kept: nothing changes.
        fs::remove_dir_all(app.join(ROLLBACK_DIR)).unwrap();
        assert!(put_back(app).is_err());
        fs::create_dir_all(app.join(ROLLBACK_DIR)).unwrap();
        assert!(put_back(app).is_err());
        assert_eq!(fs::read_to_string(app.join("agent.exe")).unwrap(), "old agent");
    }

    #[test]
    fn the_note_is_read_and_cleared_with_the_setup() {
        let d = tmp("pending");
        let dir = d.0.join(UPDATES_DIR);
        assert_eq!(read_pending(&d.0), None);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PENDING_FILE), r#"{"from":"2.6.2","to":"2.7.0","at":1,"sha256":"ab","file":"x.exe"}"#).unwrap();
        fs::write(dir.join("incoming-2.7.0.exe"), "setup").unwrap();
        fs::write(dir.join("setup-2.7.0.log"), "log").unwrap();
        assert_eq!(read_pending(&d.0), Some(Pending { from: "2.6.2".into(), to: "2.7.0".into() }));
        clear_pending(&d.0);
        assert_eq!(read_pending(&d.0), None);
        let left: Vec<String> = fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["setup-2.7.0.log"], "the setup's log stays for a look");
        fs::write(dir.join(PENDING_FILE), "{not json").unwrap();
        assert_eq!(read_pending(&d.0), None);
    }

    /// Bageo's note that it closes for its update counts only when written
    /// since this program started and not long ago, and when it reads.
    #[test]
    fn only_a_fresh_closing_note_closes_this_program() {
        let d = tmp("closing");
        let dir = d.0.join(UPDATES_DIR);
        let (start, now) = (1_000_000, 1_000_050);
        assert_eq!(read_closing(&d.0, start, now), None);
        fs::create_dir_all(&dir).unwrap();
        let write = |at: i64| fs::write(dir.join(CLOSING_FILE), format!(r#"{{"to":"2.7.0","at":{at}}}"#)).unwrap();
        write(now - 2);
        assert_eq!(read_closing(&d.0, start, now), Some("2.7.0".into()));
        for (what, at) in [("before this program started", start - 1), ("too old", now - CLOSING_FRESH_SECS - 1), ("from the future", now + 5)] {
            write(at);
            assert_eq!(read_closing(&d.0, start - 10 * CLOSING_FRESH_SECS, now).is_some(), what == "before this program started", "{what}");
            assert_eq!(read_closing(&d.0, start, now), None, "{what}");
        }
        fs::write(dir.join(CLOSING_FILE), r#"{"to":"2.7.0"}"#).unwrap();
        assert_eq!(read_closing(&d.0, start, now), None, "no time");
        fs::write(dir.join(CLOSING_FILE), "{not json").unwrap();
        assert_eq!(read_closing(&d.0, start, now), None, "not json");
    }

    /// Bageo's own update: the setup has no AppMutex, closes nothing (Bageo
    /// passes /NOCLOSEAPPLICATIONS, which turns off CloseApplications), waits
    /// for Bageo with a limit before it replaces a file and, when it does not
    /// get to the end, starts the status app again. Run by hand it still
    /// closes a running Bageo.
    #[test]
    fn the_setup_waits_for_bageo_instead_of_closing_it() {
        let iss = include_str!("../installer/bageo.iss");
        let code: Vec<&str> = iss.lines().map(str::trim).filter(|l| !l.starts_with(';')).collect();
        assert!(!code.iter().any(|l| l.starts_with("AppMutex")));
        assert!(code.contains(&"CloseApplications=force"), "run by hand");
        for part in [
            "function PrepareToInstall(",
            "CloseWaitSeconds",
            "\\agent.exe",
            "\\bageo-status.exe",
            "fmOpenReadWrite or fmShareDenyNone",
            "closing.json",
            "pending.json",
            "procedure DeinitializeSetup()",
            "ssPostInstall",
        ] {
            assert!(iss.contains(part), "{part}");
        }
        let prepare = iss.split("function PrepareToInstall(").nth(1).unwrap();
        assert!(prepare.find("if not RelaunchRequested() then").unwrap() < prepare.find("while BageoRunning(").unwrap(), "only the update waits");
    }

    #[test]
    fn the_version_is_read_from_health() {
        assert!(is_version(&serde_json::json!({"ok": true, "version": "2.7.0", "build": "x"}), "2.7.0"));
        for h in [serde_json::json!({"ok": true, "version": "2.6.2"}), serde_json::json!({"ok": true}), serde_json::json!({"version": 270})] {
            assert!(!is_version(&h, "2.7.0"), "{h}");
        }
    }

    /// The question is there in each of the nine languages, and English for any other.
    #[test]
    fn the_question_is_in_each_language() {
        let langs = ["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt"];
        let all: Vec<(&str, &str)> = langs.iter().map(|l| texts(l)).collect();
        for (i, (title, text)) in all.iter().enumerate() {
            assert!(!title.is_empty() && !text.is_empty(), "{}", langs[i]);
            assert!(text.contains("Bageo"), "{}", langs[i]);
            assert!(all.iter().filter(|o| o.0 == *title).count() == 1, "{}: its own title", langs[i]);
        }
        assert_eq!(texts("th"), texts("en"));
    }
}
