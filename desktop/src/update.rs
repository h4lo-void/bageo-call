// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! After Bageo updated itself (on Windows the new version staged beside it
//! and renamed into place, see crates/agent/src/update_program.rs and
//! update_swap.rs): while its `pending.json` is in the data folder, this
//! program waits up to [CHECK_FOR] for Bageo to answer as the new version.
//! It does: the note goes. It does not: the owner is asked whether to put
//! the previous version back ([put_back]: the program files kept in the
//! program folder's `rollback` folder; the data folder is not touched). The
//! swap starts this program again (`--after-update` once the new version is
//! in place); the check runs whenever the note is there, so it also runs at
//! the next start after a swap that was stopped. A swap stopped halfway
//! (its `_swap.json` still in the program folder) is asked about at once,
//! whatever Bageo answers, and putting the previous version back also puts
//! back the other files it replaced and clears what it left
//! ([swap_stopped]). `--rollback` puts the previous version back before
//! Bageo starts.
//!
//! Before that, once the new version is staged: Bageo closes itself and
//! writes `closing.json` first ([read_closing]). This program then lets it
//! close without stopping it or starting it again, and closes too
//! ([close_for_update]), so that the swap can replace both; a call that
//! began in that moment keeps Bageo, which then removes its note, and this
//! program stays. Only a note written since this program started counts.
//!
//! On a Mac the previous version is the whole `Bageo.app.old` beside the app
//! ([put_back_app]): the two are swapped by renaming, never copied over, and
//! only when it is Bageo's own ([old_is_ours]). When nothing can be put back
//! the owner is offered Bageo's download page ([offer_download]).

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
/// Written by Bageo once it closes for its update (`CLOSING_FILE` in
/// crates/agent/src/update_program.rs); the swap removes it.
const CLOSING_FILE: &str = "closing.json";
/// A `closing.json` older than this is left over, not heeded.
const CLOSING_FRESH_SECS: i64 = 120;
/// How long Bageo gets to close itself before this program closes anyway
/// (Bageo is then left running and the swap gives up).
const LET_CLOSE_FOR: Duration = Duration::from_secs(60);
const CLOSING_EVERY: Duration = Duration::from_secs(1);
/// How long Bageo takes to decide whether it closes after its note (a call
/// may keep it; `CLOSE_AFTER` in crates/agent/src/update_program.rs, 3 s).
const DECIDE_FOR: Duration = Duration::from_secs(6);
const INCOMING_PREFIX: &str = "incoming-";
const ROLLBACK_DIR: &str = "rollback";
/// In the program folder, as the swap leaves them (crates/agent/src/update_swap.rs):
/// the note of a swap that was stopped halfway, the files it replaced and
/// the staged ones it did not move yet.
const SWAP_NOTE: &str = "_swap.json";
const ASIDE_DIR: &str = "_old";
const STAGE_DIR: &str = "_";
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
    undo_stopped_swap(app, &names)?;
    Ok(names.len())
}

/// The swap that put the new version in place was stopped halfway: its
/// note is still in the program folder.
pub fn swap_stopped(app: &Path) -> bool {
    fs::symlink_metadata(app.join(SWAP_NOTE)).is_ok()
}

/// After the program files came back ([put_back]), what a swap stopped
/// halfway left: every other file it replaced comes back from `_old`
/// (`done`, those already back, are skipped), then `_old`, the staged files
/// it never moved and its note go. A file that cannot come back keeps all
/// three for the next try. Nothing to do when no swap was stopped.
fn undo_stopped_swap(app: &Path, done: &[String]) -> Result<(), String> {
    if !swap_stopped(app) {
        return Ok(());
    }
    let aside = app.join(ASIDE_DIR);
    let mut files = Vec::new();
    if fs::symlink_metadata(&aside).is_ok_and(|m| m.is_dir()) {
        walk_files(&aside, Path::new(""), &mut files)?;
    }
    let mut left = Vec::new();
    for rel in files {
        if rel.parent().is_some_and(|p| p.as_os_str().is_empty()) && done.iter().any(|d| Path::new(d) == rel) {
            continue;
        }
        let dest = app.join(&rel);
        let back = (|| -> std::io::Result<()> {
            if let Some(dir) = dest.parent() {
                fs::create_dir_all(dir)?;
            }
            if fs::symlink_metadata(&dest).is_ok() {
                fs::remove_file(&dest)?;
            }
            fs::rename(aside.join(&rel), &dest)
        })();
        if back.is_err() {
            left.push(rel.display().to_string());
        }
    }
    if !left.is_empty() {
        return Err(format!("not back from {ASIDE_DIR}: {}", left.join(", ")));
    }
    for dir in [ASIDE_DIR, STAGE_DIR] {
        let p = app.join(dir);
        if fs::symlink_metadata(&p).is_ok() {
            fs::remove_dir_all(&p).map_err(|e| format!("{dir}: {e}"))?;
        }
    }
    fs::remove_file(app.join(SWAP_NOTE)).map_err(|e| format!("{SWAP_NOTE}: {e}"))
}

/// The files under `root` (`rel` below it), never through a link.
fn walk_files(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let rd = fs::read_dir(root.join(rel)).map_err(|e| format!("{}: {e}", root.join(rel).display()))?;
    for e in rd.flatten() {
        let r = rel.join(e.file_name());
        let m = fs::symlink_metadata(e.path()).map_err(|err| format!("{}: {err}", r.display()))?;
        if m.file_type().is_symlink() {
            return Err(format!("{} is a link", r.display()));
        }
        if m.is_dir() {
            walk_files(root, &r, out)?;
        } else if m.is_file() {
            out.push(r);
        }
    }
    Ok(())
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

/// The Mac app `dir` (`<…>.app/Contents/MacOS`) belongs to, when the one
/// from before its last update is beside it (`<name>.old`, a folder itself,
/// not a link to one): both.
pub fn app_with_old(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    let contents = dir.parent()?;
    let app = contents.parent()?;
    let is_app = dir.file_name()? == "MacOS" && contents.file_name()? == "Contents" && app.extension().is_some_and(|e| e == "app");
    let old = app.parent()?.join(format!("{}.old", app.file_name()?.to_string_lossy()));
    (is_app && real_folder(&old)).then(|| (app.to_path_buf(), old))
}

fn real_folder(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// The bundle identifier of Bageo's Mac app (desktop/scripts/package-macos.sh).
const BUNDLE_ID: &str = "app.bageo.status";

/// The string an `Info.plist` gives for `key`.
fn plist_string<'a>(plist: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = plist.split_once(&format!("<key>{key}</key>"))?;
    let rest = rest.trim_start().strip_prefix("<string>")?;
    let (value, _) = rest.split_once("</string>")?;
    Some(value.trim())
}

/// The user this program runs as.
#[cfg(unix)]
fn current_uid() -> u32 {
    extern "C" {
        fn getuid() -> u32;
    }
    // SAFETY: getuid takes nothing, cannot fail and only returns a number.
    unsafe { getuid() }
}

/// `old` is Bageo's own app from before the update: a folder itself (not a
/// link), owned by `uid` (this user), Bageo's bundle identifier and, when
/// the update's note says, the version it was updated `from`. Anything else
/// is never put in place of the app, signed or not.
pub fn old_is_ours(old: &Path, from: Option<&str>, #[cfg_attr(not(unix), allow(unused_variables))] uid: u32) -> Result<(), String> {
    let meta = fs::symlink_metadata(old).map_err(|e| format!("{}: {e}", old.display()))?;
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", old.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.uid() != uid {
            return Err(format!("{} belongs to another user", old.display()));
        }
    }
    let plist = fs::read_to_string(old.join("Contents").join("Info.plist")).map_err(|e| format!("{}: no Info.plist ({e})", old.display()))?;
    if plist_string(&plist, "CFBundleIdentifier") != Some(BUNDLE_ID) || plist_string(&plist, "CFBundleName") != Some("Bageo") {
        return Err(format!("{} is not Bageo", old.display()));
    }
    // The whole of Bageo, not the status app alone (same identifier).
    let agent_is_file = fs::symlink_metadata(old.join("Contents").join("MacOS").join("agent")).map(|m| m.is_file()).unwrap_or(false);
    if !agent_is_file {
        return Err(format!("{} has no Bageo inside", old.display()));
    }
    if let Some(from) = from {
        let ver = plist_string(&plist, "CFBundleShortVersionString");
        if ver != Some(from) {
            return Err(format!("{} is version {ver:?}, not {from}", old.display()));
        }
    }
    Ok(())
}

/// Puts the Mac app `old` back as `app`, only when it is Bageo's own from
/// before the update ([old_is_ours]; `from`, the version the update's note
/// says): the app now is renamed aside, `old` renamed into its place and
/// checked with `verify`; anything that fails puts both back as they were.
/// The app set aside is then removed (this program, running from it, keeps
/// running). The data is not in the app.
pub fn put_back_app(app: &Path, old: &Path, from: Option<&str>, verify: impl Fn(&Path) -> bool) -> Result<usize, String> {
    #[cfg(unix)]
    old_is_ours(old, from, current_uid())?;
    #[cfg(not(unix))]
    old_is_ours(old, from, 0)?;
    let name = app.file_name().ok_or("no app")?.to_string_lossy().into_owned();
    let aside = app.with_file_name(format!(".{name}.bad"));
    let _ = fs::remove_dir_all(&aside);
    fs::rename(app, &aside).map_err(|e| format!("{name} cannot be set aside: {e}"))?;
    if let Err(e) = fs::rename(old, app) {
        let _ = fs::rename(&aside, app);
        return Err(format!("{name}.old cannot be put back: {e}"));
    }
    if !verify(app) {
        let _ = fs::rename(app, old);
        let _ = fs::rename(&aside, app);
        return Err(format!("{name}.old does not check out"));
    }
    let _ = fs::remove_dir_all(&aside);
    Ok(1)
}

/// The app's code signature checks out (`codesign`, as the update checks it).
#[cfg(target_os = "macos")]
fn signature_ok(app: &Path) -> bool {
    use std::process::{Command, Stdio};
    Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(not(target_os = "macos"))]
fn signature_ok(_app: &Path) -> bool {
    true
}

/// Puts the previous version back: the whole app on a Mac (the version the
/// update was `from`, when its note says), else the program files kept in
/// `rollback`.
pub fn restore(dir: &Path, from: Option<&str>) -> Result<usize, String> {
    match app_with_old(dir) {
        Some((app, old)) => put_back_app(&app, &old, from, signature_ok),
        None => put_back(dir),
    }
}

/// Where Bageo can be downloaded again when the previous version cannot be put back.
const RELEASES_URL: &str = "https://github.com/h4lo-void/bageo-call/releases/latest";

/// The question when the previous version could not be put back: title, then text.
pub fn failed_texts(lang: &str) -> (&'static str, &'static str) {
    match lang {
        "zh-TW" => ("無法還原", "沒辦法放回更新前的版本，Bageo 維持現狀。按「是」打開 GitHub 上的 Bageo 下載頁，重新安裝。"),
        "zh-CN" => ("无法还原", "没办法放回更新前的版本，Bageo 保持现状。按“是”打开 GitHub 上的 Bageo 下载页，重新安装。"),
        "ja" => ("元に戻せません", "更新前のバージョンに戻せませんでした。Bageo はそのままです。「はい」で GitHub の Bageo ダウンロードページを開き、入れ直してください。"),
        "ko" => ("되돌릴 수 없음", "업데이트 전 버전으로 되돌리지 못했습니다. Bageo는 그대로입니다. '예'를 누르면 GitHub의 Bageo 다운로드 페이지가 열립니다. 다시 설치해 주세요."),
        "es" => ("No se pudo volver atrás", "No se pudo recuperar la versión de antes; Bageo queda como está. Pulse «Sí» para abrir la página de descarga de Bageo en GitHub e instalarlo de nuevo."),
        "fr" => ("Retour impossible", "La version d'avant n'a pas pu être remise ; Bageo reste tel quel. Choisissez « Oui » pour ouvrir la page de téléchargement de Bageo sur GitHub et le réinstaller."),
        "de" => ("Zurück nicht möglich", "Die Version von vorher konnte nicht zurückgeholt werden; Bageo bleibt, wie es ist. Mit „Ja“ öffnet sich die Download-Seite von Bageo auf GitHub zum Neuinstallieren."),
        "pt" => ("Não foi possível voltar", "Não foi possível voltar à versão anterior; o Bageo fica como está. Toque em \"Sim\" para abrir a página de download do Bageo no GitHub e instalá-lo de novo."),
        _ => ("Could not go back", "The version from before could not be put back; Bageo stays as it is. Choose Yes to open Bageo's download page on GitHub and install it again."),
    }
}

/// The previous version could not be put back: offers Bageo's download page.
pub async fn offer_download(app: AppHandle) {
    use tauri_plugin_opener::OpenerExt as _;
    let lang = crate::status::resolve_lang(None, &sys_locale::get_locale().unwrap_or_default());
    let (title, text) = failed_texts(&lang);
    if tauri::async_runtime::spawn_blocking(move || ask(title, text)).await.unwrap_or(false) {
        let _ = app.opener().open_url(RELEASES_URL, None::<&str>);
    }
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

/// The two answers of that question: yes, then no.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn answers(lang: &str) -> (&'static str, &'static str) {
    match lang {
        "zh-TW" | "zh-CN" => ("是", "否"),
        "ja" => ("はい", "いいえ"),
        "ko" => ("예", "아니요"),
        "es" => ("Sí", "No"),
        "fr" => ("Oui", "Non"),
        "de" => ("Ja", "Nein"),
        "pt" => ("Sim", "Não"),
        _ => ("Yes", "No"),
    }
}

/// Asks yes or no in a dialog of the Mac's (its words passed as arguments);
/// false when there is none.
#[cfg(target_os = "macos")]
fn ask(title: &str, text: &str) -> bool {
    use std::process::{Command, Stdio};
    let lang = crate::status::resolve_lang(None, &sys_locale::get_locale().unwrap_or_default());
    let (yes, no) = answers(&lang);
    let mut cmd = Command::new("/usr/bin/osascript");
    for line in [
        "on run argv",
        "display dialog (item 2 of argv) with title (item 1 of argv) buttons {item 4 of argv, item 3 of argv} default button 2 with icon caution",
        "return button returned of result",
        "end run",
    ] {
        cmd.arg("-e").arg(line);
    }
    cmd.args([title, text, yes, no]).stdin(Stdio::null()).stderr(Stdio::null());
    cmd.output().is_ok_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).trim() == yes)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn ask(_title: &str, _text: &str) -> bool {
    false
}

/// Puts the previous version back before Bageo starts (`--rollback`).
pub fn rollback_now(app: &AppHandle) -> Result<usize, String> {
    let dir = program_dir().ok_or("no program folder")?;
    let from = app.state::<Shared>().local.as_ref().and_then(|l| read_pending(l.data_dir())).map(|p| p.from);
    let n = restore(&dir, from.as_deref())?;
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
    // A swap stopped halfway: part of the program folder is the new
    // version, part the old one, whatever Bageo answers. Asked at once.
    let halfway = program_dir().is_some_and(|d| swap_stopped(&d));
    while !halfway {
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
    let from = pending.from.clone();
    let done = tauri::async_runtime::spawn_blocking(move || local::restart_with(&handle, || restore(&dir, Some(&from)))).await;
    if matches!(done, Ok(Ok(_))) {
        clear_pending(&data_dir);
    } else {
        offer_download(app).await;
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

    /// A swap stopped halfway (its note there): putting the previous
    /// version back also brings back the other files it replaced from
    /// `_old`, and `_old`, the staged files it never moved and the note go.
    /// Without a note `_` and `_old` are left alone.
    #[test]
    fn a_swap_stopped_halfway_is_undone_with_the_previous_version() {
        let d = tmp("halfway");
        let app = &d.0;
        for (rel, body) in [
            ("rollback/agent.exe", "old agent"),
            ("rollback/bageo-status.exe", "old status"),
            ("agent.exe", "new agent"),
            ("bageo-status.exe", "new status"),
            ("docs/a.md", "new a"),
            ("_old/agent.exe", "old agent"),
            ("_old/docs/a.md", "old a"),
            ("_old/README.md", "old readme"),
            ("README.md", "new readme"),
            ("_/docs/b.md", "new b"),
            ("data/calls/settings.json", "{}"),
            ("_swap.json", r#"{"to":"2.7.0"}"#),
        ] {
            let p = app.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        }
        assert!(swap_stopped(app));
        assert_eq!(put_back(app), Ok(2));
        for (rel, body) in [("agent.exe", "old agent"), ("bageo-status.exe", "old status"), ("docs/a.md", "old a"), ("README.md", "old readme"), ("data/calls/settings.json", "{}")] {
            assert_eq!(fs::read_to_string(app.join(rel)).unwrap(), body, "{rel}");
        }
        for gone in [ASIDE_DIR, STAGE_DIR, SWAP_NOTE] {
            assert!(!app.join(gone).exists(), "{gone}");
        }
        assert!(!swap_stopped(app));
        // No swap stopped: a stage there (an update under way) stays.
        fs::create_dir_all(app.join(STAGE_DIR)).unwrap();
        assert_eq!(put_back(app), Ok(2));
        assert!(app.join(STAGE_DIR).exists());
    }

    /// A Mac app with `Bageo.app.old` beside it, Bageo's data elsewhere.
    fn mac_apps(d: &Dir) -> (PathBuf, PathBuf, PathBuf) {
        let apps = d.0.join("Applications");
        let app = apps.join("Bageo.app");
        let old = apps.join("Bageo.app.old");
        for (dir, what, ver) in [(&app, "new agent", "2.7.0"), (&old, "old agent", "2.6.2")] {
            fs::create_dir_all(dir.join("Contents").join("MacOS")).unwrap();
            fs::write(dir.join("Contents").join("MacOS").join("agent"), what).unwrap();
            fs::write(dir.join("Contents").join("Info.plist"), plist(BUNDLE_ID, ver)).unwrap();
        }
        let data = d.0.join("Library").join("Bageo").join("data").join("calls");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("settings.json"), "{}").unwrap();
        (app, old, data)
    }

    /// An `Info.plist` as desktop/scripts/package-macos.sh writes it.
    fn plist(id: &str, ver: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleName</key><string>Bageo</string>\n  <key>CFBundleIdentifier</key><string>{id}</string>\n  <key>CFBundleShortVersionString</key><string>{ver}</string>\n</dict>\n</plist>\n"
        )
    }

    fn agent_of(app: &Path) -> String {
        fs::read_to_string(app.join("Contents").join("MacOS").join("agent")).unwrap()
    }

    /// Only Bageo's own app from before is put back, whatever its signature
    /// says (`verify` here passes anything): not a link to an app elsewhere,
    /// not another app, not another version than the update came from, not
    /// one of another user, not one with no `Info.plist`. Nothing changes then.
    #[cfg(unix)]
    #[test]
    fn only_bageos_own_app_from_before_is_put_back() {
        let d = tmp("mac-own");
        let (app, old, _) = mac_apps(&d);
        let macos = app.join("Contents").join("MacOS");
        let any = |_: &Path| true;
        let unchanged = |what: &str| {
            assert_eq!(agent_of(&app), "new agent", "{what}");
            assert!(fs::symlink_metadata(app.with_file_name(".Bageo.app.bad")).is_err(), "{what}");
        };
        // Another app, then another version.
        fs::write(old.join("Contents").join("Info.plist"), plist("com.example.other", "2.6.2")).unwrap();
        assert!(put_back_app(&app, &old, Some("2.6.2"), any).unwrap_err().contains("is not Bageo"));
        unchanged("another app");
        fs::write(old.join("Contents").join("Info.plist"), plist(BUNDLE_ID, "2.6.2")).unwrap();
        assert!(put_back_app(&app, &old, Some("2.6.1"), any).unwrap_err().contains("not 2.6.1"));
        unchanged("another version");
        assert_eq!(old_is_ours(&old, Some("2.6.2"), current_uid()), Ok(()));
        assert_eq!(old_is_ours(&old, None, current_uid()), Ok(()));
        // Another user's.
        assert!(old_is_ours(&old, None, current_uid().wrapping_add(1)).unwrap_err().contains("another user"));
        // Bageo Status.app alone: same identifier, but its own name and no Bageo inside.
        fs::write(old.join("Contents").join("Info.plist"), plist(BUNDLE_ID, "2.6.2").replace("<string>Bageo</string>", "<string>Bageo Status</string>")).unwrap();
        assert!(old_is_ours(&old, None, current_uid()).unwrap_err().contains("is not Bageo"));
        fs::write(old.join("Contents").join("Info.plist"), plist(BUNDLE_ID, "2.6.2")).unwrap();
        let agent = old.join("Contents").join("MacOS").join("agent");
        let kept = fs::read(&agent).unwrap();
        fs::remove_file(&agent).unwrap();
        assert!(put_back_app(&app, &old, None, any).unwrap_err().contains("no Bageo inside"));
        unchanged("no Bageo inside");
        fs::write(&agent, kept).unwrap();
        // No Info.plist.
        fs::remove_file(old.join("Contents").join("Info.plist")).unwrap();
        assert!(put_back_app(&app, &old, None, any).is_err());
        unchanged("no Info.plist");
        fs::write(old.join("Contents").join("Info.plist"), plist(BUNDLE_ID, "2.6.2")).unwrap();
        // A link to Bageo's app elsewhere: not one from before here.
        let elsewhere = d.0.join("elsewhere").join("Bageo.app");
        fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
        fs::rename(&old, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &old).unwrap();
        assert_eq!(app_with_old(&macos), None);
        assert!(restore(&macos, Some("2.6.2")).is_err());
        assert!(put_back_app(&app, &old, Some("2.6.2"), any).unwrap_err().contains("not a folder"));
        unchanged("a link");
        assert_eq!(agent_of(&elsewhere), "old agent", "the app the link points to stays");
        assert!(fs::symlink_metadata(&old).unwrap().file_type().is_symlink());
        // Bageo's own, as a folder: it comes back.
        fs::remove_file(&old).unwrap();
        fs::rename(&elsewhere, &old).unwrap();
        assert_eq!(app_with_old(&macos), Some((app.clone(), old.clone())));
        assert_eq!(put_back_app(&app, &old, Some("2.6.2"), any), Ok(1));
        assert_eq!(agent_of(&app), "old agent");
    }

    /// On a Mac the whole app from before comes back by renaming: the newer
    /// one goes, the data stays. One that does not check out changes nothing.
    #[test]
    fn the_mac_app_from_before_is_put_back_whole() {
        let d = tmp("mac-app");
        let (app, old, data) = mac_apps(&d);
        let macos = app.join("Contents").join("MacOS");
        assert_eq!(app_with_old(&macos), Some((app.clone(), old.clone())));
        assert_eq!(put_back_app(&app, &old, Some("2.6.2"), |_| false), Err("Bageo.app.old does not check out".into()));
        assert_eq!((agent_of(&app), agent_of(&old)), ("new agent".into(), "old agent".into()), "nothing changed");
        let checked = std::cell::RefCell::new(Vec::new());
        assert_eq!(
            put_back_app(&app, &old, Some("2.6.2"), |a| {
                checked.borrow_mut().push(a.to_path_buf());
                true
            }),
            Ok(1)
        );
        assert_eq!(checked.borrow().as_slice(), std::slice::from_ref(&app));
        assert_eq!(agent_of(&app), "old agent");
        assert!(!old.exists());
        let left: Vec<String> = fs::read_dir(app.parent().unwrap()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, ["Bageo.app"], "the newer app is gone");
        assert_eq!(fs::read_to_string(data.join("settings.json")).unwrap(), "{}");
        // Nothing from before: no Mac app to put back, and restore changes nothing.
        assert_eq!(app_with_old(&macos), None);
        assert!(restore(&macos, None).is_err());
        assert_eq!(agent_of(&app), "old agent");
        assert_eq!(app_with_old(&d.0), None);
        assert_eq!(app_with_old(&d.0.join("Applications").join("Bageo").join("Contents").join("MacOS")), None);
    }

    #[test]
    fn the_answers_are_in_each_language() {
        for lang in ["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt"] {
            let (yes, no) = answers(lang);
            assert!(!yes.is_empty() && !no.is_empty() && yes != no, "{lang}");
        }
        assert_eq!(answers("th"), answers("en"));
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

    /// Bageo's own update (/BAGEOSTAGE=1): the setup has no AppMutex, closes
    /// nothing (Bageo passes /NOCLOSEAPPLICATIONS) and writes every file
    /// into `{app}\_` instead of over the running Bageo, marking the stage
    /// whole last; one that does not get to the end removes what it wrote,
    /// and nothing starts the status app (Bageo never stopped). Run by hand
    /// it installs into the program folder and still closes a running Bageo.
    #[test]
    fn the_update_setup_writes_beside_the_running_bageo() {
        let iss = include_str!("../installer/bageo.iss");
        let code: Vec<&str> = iss.lines().map(str::trim).filter(|l| !l.starts_with(';')).collect();
        assert!(!code.iter().any(|l| l.starts_with("AppMutex")));
        assert!(code.contains(&"CloseApplications=force"), "run by hand");
        let files: Vec<&&str> = code.iter().filter(|l| l.starts_with("Source:")).collect();
        assert!(!files.is_empty() && files.iter().all(|l| l.contains("DestDir: \"{code:GetDestDir}\"")), "{files:?}");
        for part in [
            "{param:BAGEOSTAGE|0}",
            "function GetDestDir(",
            "ExpandConstant('{app}\\_')",
            "function PrepareToInstall(",
            "DelTree(StageDir, True, True, True)",
            "ssPostInstall",
            "'\\.bageo-staged', '{#NumVersion}'",
            "procedure DeinitializeSetup()",
            "Name: \"{app}\\_\"",
            "Name: \"{app}\\_old\"",
            "Name: \"{app}\\_swap.json\"",
            "Name: \"{app}\\rollback\"",
            "Name: \"{app}\\rollback.new\"",
        ] {
            assert!(iss.contains(part), "{part}");
        }
        // Nothing of the update closes, waits for or starts Bageo.
        for gone in ["BAGEORELAUNCH", "--after-update", "ExecAsOriginalUser", "closing.json"] {
            assert!(!code.iter().any(|l| l.contains(gone)), "{gone}");
        }
        let prepare = iss.split("function PrepareToInstall(").nth(1).unwrap();
        assert!(prepare.find("if not Staging() then").unwrap() < prepare.find("DelTree(").unwrap(), "a manual setup removes nothing");
        let dest = iss.split("function GetDestDir(").nth(1).unwrap().split("end;").next().unwrap();
        assert!(dest.contains("if Staging() then") && dest.contains("ExpandConstant('{app}')"), "{dest}");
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
        let failed: Vec<(&str, &str)> = langs.iter().map(|l| failed_texts(l)).collect();
        for (i, (title, text)) in failed.iter().enumerate() {
            assert!(!title.is_empty() && text.contains("Bageo") && text.contains("GitHub"), "{}", langs[i]);
            assert!(failed.iter().filter(|o| o.0 == *title).count() == 1 && !all.iter().any(|o| o.0 == *title), "{}: its own title", langs[i]);
        }
        assert_eq!(failed_texts("th"), failed_texts("en"));
        assert!(RELEASES_URL.starts_with("https://github.com/h4lo-void/bageo-call/releases/"));
    }
}
