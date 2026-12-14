// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The phone app's errand test entry: a test on a computer makes, reads and
//! cancels AI errands with `adb shell content call` instead of tapping the
//! screen (`tools/errand_test/`).
//!
//! The app's `ErrandTestProvider` hands each call here with the caller's Linux
//! uid, which Android's binder sets and no app can fake. Only root (0) is taken
//! (`adb shell su -c 'content call …'`, with root granted to the shell on the
//! phone). adb's own shell (2000) is refused like any app: other apps can run as
//! it too (Shizuku, a paired wireless adb). The entry is also off until a test
//! turns it on (`enable`), and only for [`ON_FOR`], counted on clocks that keep
//! going while the phone sleeps ([`Now`]): the switch lives in memory, so
//! restarting the app or the phone turns it off again. Only the errand routes
//! below are reachable, as the app's own console would call them; nothing else
//! of the console is.

use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use axum::http::StatusCode;
use axum::Router;
use serde_json::{json, Value};
use tracing::info;

use super::{dispatch_local, LocalRequest, LocalResponse};

/// The Linux uid of root.
pub const ROOT_UID: i64 = 0;
/// How long the entry stays on after `enable` (each `enable` starts it again).
pub const ON_FOR: Duration = Duration::from_secs(60 * 60);

/// Only root may use the entry.
pub fn caller_allowed(uid: i64) -> bool {
    uid == ROOT_UID
}

/// A moment on two clocks. `boot` keeps counting while the phone sleeps
/// (`CLOCK_BOOTTIME`, as `SystemClock.elapsedRealtime()`), unlike `Instant`
/// on Android; `wall` is the time of day, a second limit for where `boot` is
/// not that clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    pub boot: Duration,
    pub wall: SystemTime,
}

impl Now {
    pub fn read() -> Self {
        Self { boot: boot_clock(), wall: SystemTime::now() }
    }
}

/// Since boot, sleep included. Zero if it cannot be read: [`Switch`] then
/// takes the hour as over, or leaves it to the wall clock when no read worked.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn boot_clock() -> Duration {
    // SAFETY: all zeros is a valid timespec, and the call only fills it in.
    let mut ts: libc::timespec = unsafe { std::mem::zeroed() };
    if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut ts) } != 0 {
        return Duration::ZERO;
    }
    Duration::new(u64::try_from(ts.tv_sec).unwrap_or(0), u32::try_from(ts.tv_nsec).unwrap_or(0))
}

/// Elsewhere (the tests on a computer) a monotonic clock; `wall` still limits it.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn boot_clock() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

/// Time left of the hour that started at `on`: it is over when either clock
/// says an hour passed, or when the boot clock went back (it cannot, unless
/// misread). A wall clock set back counts as no time passed on it.
fn left_of(on: Now, now: Now) -> Duration {
    let Some(boot) = now.boot.checked_sub(on.boot) else {
        return Duration::ZERO;
    };
    let wall = now.wall.duration_since(on.wall).unwrap_or(Duration::ZERO);
    ON_FOR.saturating_sub(boot.max(wall))
}

/// Whether the entry is on, and since when. Off when made: a new agent (the
/// app or the phone restarted) starts with it off.
#[derive(Debug, Default)]
pub struct Switch {
    since: Mutex<Option<Now>>,
}

impl Switch {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Now>> {
        self.since.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn turn_on(&self, now: Now) {
        *self.lock() = Some(now);
    }

    pub fn turn_off(&self) {
        *self.lock() = None;
    }

    /// Time left while on; None when off or run out.
    pub fn left(&self, now: Now) -> Option<Duration> {
        let mut since = self.lock();
        let on = (*since)?;
        let left = left_of(on, now);
        if left.is_zero() {
            *since = None;
            return None;
        }
        Some(left)
    }

    pub fn is_on(&self, now: Now) -> bool {
        self.left(now).is_some()
    }
}

fn answer(status: StatusCode, body: Value) -> LocalResponse {
    LocalResponse {
        status: status.as_u16(),
        headers: vec![("content-type".into(), "application/json".into())],
        body: body.to_string().into_bytes(),
    }
}

fn refused(status: StatusCode, code: &str) -> LocalResponse {
    answer(status, json!({"ok": false, "code": code, "error": code}))
}

fn switch_state(switch: &Switch, now: Now) -> LocalResponse {
    let left = switch.left(now).map(|d| d.as_secs()).unwrap_or(0);
    answer(StatusCode::OK, json!({"ok": true, "on": left > 0, "left_s": left}))
}

/// What is answered before the agent's routes are needed: a caller that is not
/// root, the switch's own actions, and anything while it is off. None: the
/// action goes on to [`through_routes`].
pub fn before_routes(switch: &Switch, uid: i64, action: &str, now: Now) -> Option<LocalResponse> {
    if !caller_allowed(uid) {
        info!("errand test entry refused a caller (uid {uid})");
        return Some(refused(StatusCode::FORBIDDEN, "caller_not_allowed"));
    }
    match action {
        "enable" => {
            switch.turn_on(now);
            info!("errand test entry turned on by uid {uid} for {} min", ON_FOR.as_secs() / 60);
            Some(switch_state(switch, now))
        }
        "disable" => {
            switch.turn_off();
            info!("errand test entry turned off by uid {uid}");
            Some(switch_state(switch, now))
        }
        "status" => Some(switch_state(switch, now)),
        _ if !switch.is_on(now) => Some(refused(StatusCode::FORBIDDEN, "test_entry_off")),
        _ => None,
    }
}

/// One action through the agent's routes (`app`), as the app's console sends
/// it with `ui_token`.
pub async fn through_routes(app: Router, ui_token: &str, uid: i64, action: &str, arg: &str) -> LocalResponse {
    let req = match request_for(action, arg) {
        Ok(r) => r,
        Err(code) => return refused(StatusCode::BAD_REQUEST, code),
    };
    let res = dispatch_local(app, ui_token, req).await;
    info!("errand test entry: {action} from uid {uid} answered {}", res.status);
    res
}

/// The longest argument taken (a task is at most 1,000 characters).
const ARG_MAX_BYTES: usize = 64 * 1024;

/// The argument as a JSON object: as written, or base64 after `b64:` (what the
/// test script sends, so no shell quoting can change it).
fn object_arg(arg: &str) -> Result<serde_json::Map<String, Value>, &'static str> {
    use base64::Engine as _;
    let arg = arg.trim();
    if arg.len() > ARG_MAX_BYTES {
        return Err("bad_request");
    }
    let text = match arg.strip_prefix("b64:") {
        Some(b) => {
            let raw = base64::engine::general_purpose::STANDARD.decode(b.trim()).map_err(|_| "bad_request")?;
            String::from_utf8(raw).map_err(|_| "bad_request")?
        }
        None => arg.to_string(),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err("bad_request"),
    }
}

/// An errand id as the agent makes them: letters, digits, `-` and `_`.
fn id_ok(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The errand an action is about, and the rest of its argument: a bare id, or
/// a JSON object with `id`.
fn id_arg(arg: &str) -> Result<(String, serde_json::Map<String, Value>), &'static str> {
    let trimmed = arg.trim();
    let mut rest = if trimmed.starts_with('{') || trimmed.starts_with("b64:") {
        object_arg(trimmed)?
    } else {
        let mut m = serde_json::Map::new();
        m.insert("id".into(), Value::String(trimmed.to_string()));
        m
    };
    let id = rest.remove("id").and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    if !id_ok(&id) {
        return Err("bad_id");
    }
    Ok((id, rest))
}

/// The console request of one action. Only these are reachable.
fn request_for(action: &str, arg: &str) -> Result<LocalRequest, &'static str> {
    let json_type = vec![("content-type".to_string(), "application/json".to_string())];
    let get = |target: String| LocalRequest { method: "GET".into(), target, headers: Vec::new(), body: Vec::new() };
    let post = |target: String, body: Value| LocalRequest {
        method: "POST".into(),
        target,
        headers: json_type.clone(),
        body: body.to_string().into_bytes(),
    };
    match action {
        "list" => Ok(get("/calls/api/errands".into())),
        "create" => Ok(post("/calls/api/errands".into(), Value::Object(object_arg(arg)?))),
        "live" => {
            let (id, rest) = id_arg(arg)?;
            let after = rest.get("after").and_then(Value::as_u64).unwrap_or(0);
            Ok(get(format!("/calls/api/errands/{id}/live?after={after}")))
        }
        "cancel" => {
            let (id, _) = id_arg(arg)?;
            Ok(post(format!("/calls/api/errands/{id}/cancel"), json!({})))
        }
        "say" => {
            let (id, rest) = id_arg(arg)?;
            Ok(post(format!("/calls/api/errands/{id}/say"), Value::Object(rest)))
        }
        _ => Err("unknown_action"),
    }
}

impl LocalResponse {
    /// For the test caller: `{"status": <HTTP>, "body": <the JSON answer, or its text>}`.
    pub fn for_test_caller(&self) -> String {
        let body = serde_json::from_slice::<Value>(&self.body)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&self.body).into_owned()));
        json!({"status": self.status, "body": body}).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::full_app;
    use super::super::EmbeddedControl;
    use super::*;
    use crate::callback::test_socket::{next_json, phone_socket};
    use std::path::PathBuf;

    /// The uid of `adb shell`, and of what runs as it (Shizuku, a paired wireless adb).
    const ADB_SHELL_UID: i64 = 2000;

    /// One call to the entry as the app's provider makes it.
    async fn call(switch: &Switch, app: &Router, uid: i64, action: &str, arg: &str) -> (u16, Value) {
        let res = match before_routes(switch, uid, action, Now::read()) {
            Some(r) => r,
            None => through_routes(app.clone(), "", uid, action, arg).await,
        };
        let v: Value = serde_json::from_str(&res.for_test_caller()).unwrap();
        (res.status, v["body"].clone())
    }

    fn task_arg(task: &str, number: &str) -> String {
        use base64::Engine as _;
        let body = json!({"number": number, "task": task});
        format!("b64:{}", base64::engine::general_purpose::STANDARD.encode(body.to_string()))
    }

    #[tokio::test]
    async fn other_apps_are_refused_whether_the_entry_is_on_or_off() {
        let (app, state, root) = full_app("errand-test-uid", "");
        let switch = Switch::default();
        let arg = task_arg("Reservar una mesa para 4 a las 19:00", "+886 2 2345 6701");
        let actions = ["enable", "disable", "status", "create", "list", "live", "say", "cancel"];
        // adb's shell, an ordinary app (10000 and up), the system (1000), another user's shell.
        for uid in [ADB_SHELL_UID, 10_123, 1000, 1_002_000, -1] {
            for action in actions {
                let (status, body) = call(&switch, &app, uid, action, &arg).await;
                assert_eq!((status, body["code"].as_str()), (403, Some("caller_not_allowed")), "{uid} {action}");
            }
        }
        assert!(!switch.is_on(Now::read()), "neither adb's shell nor another app can turn it on");
        // On for root, still refused for adb's shell and for an app, and they cannot turn it off.
        assert_eq!(call(&switch, &app, ROOT_UID, "enable", "").await.0, 200);
        for uid in [ADB_SHELL_UID, 10_123] {
            for action in actions {
                let (status, body) = call(&switch, &app, uid, action, &arg).await;
                assert_eq!((status, body["code"].as_str()), (403, Some("caller_not_allowed")), "{uid} {action}");
            }
        }
        assert!(switch.is_on(Now::read()));
        assert!(state.errands.list().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn nothing_goes_through_while_the_entry_is_off() {
        let (app, state, root) = full_app("errand-test-off", "");
        let switch = Switch::default();
        for (action, arg) in [
            ("create", task_arg("予約の確認をお願いします", "+886 2 2345 6702")),
            ("list", String::new()),
            ("live", "e0123456789abcdef".into()),
            ("cancel", "e0123456789abcdef".into()),
            ("say", r#"{"id":"e0123456789abcdef","text":"oui"}"#.into()),
        ] {
            let (status, body) = call(&switch, &app, ROOT_UID, action, &arg).await;
            assert_eq!((status, body["code"].as_str()), (403, Some("test_entry_off")), "{action}");
        }
        let (status, body) = call(&switch, &app, ROOT_UID, "status", "").await;
        assert_eq!((status, body["on"].as_bool()), (200, Some(false)));
        // Turned off again: refused again.
        call(&switch, &app, ROOT_UID, "enable", "").await;
        call(&switch, &app, ROOT_UID, "disable", "").await;
        let (status, body) = call(&switch, &app, ROOT_UID, "list", "").await;
        assert_eq!((status, body["code"].as_str()), (403, Some("test_entry_off")));
        assert!(state.errands.list().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn turned_on_a_test_makes_reads_and_cancels_an_errand() {
        let (app, state, root) = full_app("errand-test-on", "");
        // A simulated phone with a Taiwan SIM; AI answering on with a test key (nothing goes out with it).
        let serial = format!("pixel-errand-test-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let (sink, mut phone) = phone_socket().await;
        state.control.register_client(serial.clone(), sink).await;
        state.errands.sims.note_list(&serial, &json!([{"sub_id": 1, "country": "tw"}]));
        state
            .settings_store
            .apply_patch(&json!({"gemini_live_enabled": true, "gemini_api_key": "test-key"}))
            .unwrap();
        let switch = Switch::default();
        let (status, body) = call(&switch, &app, ROOT_UID, "enable", "").await;
        assert_eq!((status, body["on"].as_bool()), (200, Some(true)));
        assert!(body["left_s"].as_u64().unwrap() > 3500);

        // A task in Spanish, sent as the script sends it (base64): the phone is asked to dial.
        let (status, body) = call(&switch, &app, ROOT_UID, "create", &task_arg("Reservar una mesa para 4 a las 19:00, a nombre de Alex", "+886 2 2345 6703")).await;
        assert_eq!(status, 200, "{body}");
        let id = body["errand"]["id"].as_str().expect("errand id").to_string();
        assert_eq!(body["errand"]["task"], "Reservar una mesa para 4 a las 19:00, a nombre de Alex");
        let dial = next_json(&mut phone, Duration::from_secs(3)).await.expect("the phone is asked to dial");
        assert_eq!(dial["type"], "place_call", "{dial}");

        // The same check the console makes: a bad number is refused with its code, nothing dialed.
        let (status, body) = call(&switch, &app, ROOT_UID, "create", r#"{"number":"110","task":"Bitte bestätigen"}"#).await;
        assert_eq!((status, body["code"].as_str()), (400, Some("not_allowed")));

        let (status, body) = call(&switch, &app, ROOT_UID, "list", "").await;
        assert_eq!(status, 200);
        assert!(body["errands"].as_array().unwrap().iter().any(|e| e["id"] == id.as_str()));
        let (status, body) = call(&switch, &app, ROOT_UID, "live", &format!(r#"{{"id":"{id}","after":0}}"#)).await;
        assert_eq!(status, 200, "{body}");
        assert!(body["status"].is_string());

        let (status, body) = call(&switch, &app, ROOT_UID, "cancel", &id).await;
        assert_eq!((status, body["errand"]["status"].as_str()), (200, Some(crate::errands::CANCELLED)), "{body}");
        assert_eq!(state.errands.get(&id).map(|e| e.status), Some(crate::errands::CANCELLED.to_string()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn only_the_errand_actions_are_reachable() {
        let (app, _state, root) = full_app("errand-test-routes", "");
        let switch = Switch::default();
        switch.turn_on(Now::read());
        for action in ["settings", "delete", "retry", "schedule", "preflight", "../settings", "", "LIST"] {
            let (status, body) = call(&switch, &app, ROOT_UID, action, "e0123456789abcdef").await;
            assert_eq!((status, body["code"].as_str()), (400, Some("unknown_action")), "{action:?}");
        }
        for id in ["", "../settings", "e1/cancel", "e1?x=1", "ｅ１", &"a".repeat(65)] {
            let (status, body) = call(&switch, &app, ROOT_UID, "cancel", id).await;
            assert_eq!((status, body["code"].as_str()), (400, Some("bad_id")), "{id:?}");
        }
        for arg in ["", "[]", "not json", "b64:!!!", "b64:WzFd"] {
            let (status, body) = call(&switch, &app, ROOT_UID, "create", arg).await;
            assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")), "{arg:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_restart_or_the_time_running_out_turns_the_entry_off() {
        let ctrl = EmbeddedControl::new(PathBuf::from("/path/to/data"), PathBuf::from("/path/to/assets"));
        let t0 = Now::read();
        assert!(!ctrl.errand_test.is_on(t0), "off when the agent starts");
        assert!(before_routes(&ctrl.errand_test, ROOT_UID, "enable", t0).is_some());
        assert!(ctrl.errand_test.is_on(t0));
        // The app or the phone restarted: a new agent, off again.
        let again = EmbeddedControl::new(PathBuf::from("/path/to/data"), PathBuf::from("/path/to/assets"));
        assert!(!again.errand_test.is_on(t0));
        let res = before_routes(&again.errand_test, ROOT_UID, "list", t0).expect("refused");
        assert_eq!(res.status, 403);
        // On only for its hour.
        assert!(ctrl.errand_test.is_on(later(t0, ON_FOR - Duration::from_secs(1), ON_FOR - Duration::from_secs(1))));
        assert!(!ctrl.errand_test.is_on(later(t0, ON_FOR, ON_FOR)));
        assert!(!ctrl.errand_test.is_on(t0), "once run out it stays off");
    }

    /// `t` with `boot` more on the boot clock and `wall` more on the wall clock.
    fn later(t: Now, boot: Duration, wall: Duration) -> Now {
        Now { boot: t.boot + boot, wall: t.wall + wall }
    }

    fn turned_on_at(t: Now) -> Switch {
        let switch = Switch::default();
        assert!(before_routes(&switch, ROOT_UID, "enable", t).is_some());
        switch
    }

    #[test]
    fn the_hour_counts_the_time_the_phone_slept() {
        let t0 = Now::read();
        // Asleep for two hours: the boot clock and the wall clock both moved on.
        let switch = turned_on_at(t0);
        let woke = later(t0, Duration::from_secs(2 * 3600), Duration::from_secs(2 * 3600));
        let res = before_routes(&switch, ROOT_UID, "create", woke).expect("refused");
        assert_eq!(res.status, 403);
        assert!(String::from_utf8_lossy(&res.body).contains("test_entry_off"));
        assert!(!switch.is_on(woke));
        // A clock that stood still while asleep (as Instant does on Android) is not enough:
        // the wall clock says the hour is over.
        let switch = turned_on_at(t0);
        assert!(!switch.is_on(later(t0, Duration::from_secs(10 * 60), ON_FOR)));
        // Either clock at 59 minutes: still on, with the minute left.
        let switch = turned_on_at(t0);
        let at = later(t0, Duration::from_secs(59 * 60), Duration::from_secs(30 * 60));
        assert_eq!(switch.left(at), Some(Duration::from_secs(60)));
    }

    #[test]
    fn a_clock_going_back_does_not_keep_the_entry_on() {
        let t0 = Now { boot: Duration::from_secs(5000), wall: std::time::UNIX_EPOCH + Duration::from_secs(1_800_000_000) };
        // The wall clock set back an hour: the boot clock still ends the hour on time.
        let switch = turned_on_at(t0);
        let back = Now { boot: t0.boot + Duration::from_secs(10 * 60), wall: t0.wall - Duration::from_secs(3600) };
        assert_eq!(switch.left(back), Some(Duration::from_secs(50 * 60)));
        let back = Now { boot: t0.boot + ON_FOR, wall: t0.wall - Duration::from_secs(3600) };
        assert!(!switch.is_on(back));
        // The boot clock read lower than when turned on (it cannot go back): off.
        let switch = turned_on_at(t0);
        assert!(!switch.is_on(Now { boot: t0.boot - Duration::from_secs(1), wall: t0.wall }));
    }

    #[test]
    fn the_boot_clock_moves_forward() {
        let a = Now::read();
        std::thread::sleep(Duration::from_millis(20));
        let b = Now::read();
        assert!(b.boot >= a.boot + Duration::from_millis(10), "{a:?} {b:?}");
    }

    #[test]
    fn the_answer_keeps_any_language_byte_for_byte() {
        let text = "Müller よろしく 😀 مرحبا Привет ทดสอบ";
        let res = answer(StatusCode::OK, json!({"ok": true, "summary": text}));
        let v: Value = serde_json::from_str(&res.for_test_caller()).unwrap();
        assert_eq!((v["status"].as_u64(), v["body"]["summary"].as_str()), (Some(200), Some(text)));
        let plain = LocalResponse { status: 503, headers: Vec::new(), body: b"not json".to_vec() };
        assert_eq!(serde_json::from_str::<Value>(&plain.for_test_caller()).unwrap()["body"], "not json");
    }
}
