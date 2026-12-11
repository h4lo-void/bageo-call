// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The phone's pause after the owner dialed an emergency number.
//!
//! For an hour after an emergency call the phone app places no call for the
//! AI (errands, call-backs), so the emergency services can call back. It says
//! so with `emergency_pause_until` (ms since 1970): on a refused dial
//! (`place_call_failed`, reason `incoming_call`) and on its `status` reports
//! while the pause lasts, also when it starts, is ended early or runs out. A
//! `status` without the field ends it. Waits for a phone are not counted while
//! it was paused ([`paused_ms_between`]) and nothing is dialed on it meanwhile.
//! The phone's built-in Bageo keeps them in [`FILE`] ([`keep_in`]): Android may
//! close the app, and Bageo with it, during a pause.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use tracing::{info, warn};

/// The pauses kept over a restart, in the data folder ([`keep_in`]).
pub const FILE: &str = "emergency_pause.json";

/// A pause never reaches further ahead than this (the phone's is an hour).
const MAX_AHEAD_MS: i64 = 2 * 60 * 60 * 1000;
/// Ended pauses are kept this long (the longest wait they may be taken off).
const KEEP_MS: i64 = 6 * 60 * 60 * 1000;

/// Pauses of one phone: (from, until) in ms since 1970; the last may go on.
type Windows = Vec<(i64, i64)>;

/// A `status` without the field this soon after the pause ran out is its end
/// too: what waited for the phone is dialed at once.
const OVER_NOTICE_MS: i64 = 2 * 60 * 1000;

fn told() -> &'static Mutex<HashMap<String, i64>> {
    static T: std::sync::OnceLock<Mutex<HashMap<String, i64>>> = std::sync::OnceLock::new();
    T.get_or_init(Default::default)
}

fn book() -> &'static Mutex<HashMap<String, Windows>> {
    static B: std::sync::OnceLock<Mutex<HashMap<String, Windows>>> = std::sync::OnceLock::new();
    B.get_or_init(Default::default)
}

fn key(serial: &str) -> String {
    crate::canonical_device_serial(serial).to_ascii_lowercase()
}

/// Where [`keep_in`] keeps the pauses; not set: in memory only.
fn kept_at() -> &'static OnceLock<PathBuf> {
    static F: OnceLock<PathBuf> = OnceLock::new();
    &F
}

/// Keep the pauses in [`FILE`] in `dir` from now on, and take back the ones
/// the last run kept there.
pub fn keep_in(dir: &Path) {
    let path = dir.join(FILE);
    let kept = load(&path, now_ms());
    if !kept.is_empty() {
        info!("emergency pauses kept by the last run: {} phone(s)", kept.len());
    }
    let mut b = book().lock().unwrap_or_else(|e| e.into_inner());
    for (k, w) in kept {
        b.entry(k).or_insert(w);
    }
    let _ = kept_at().set(path);
}

/// The pauses in `path` that still count at `now`; none when it is missing
/// or unreadable.
fn load(path: &Path, now: i64) -> HashMap<String, Windows> {
    let Ok(bytes) = std::fs::read(path) else {
        return HashMap::new();
    };
    let mut kept: HashMap<String, Windows> = serde_json::from_slice(&bytes).unwrap_or_default();
    for w in kept.values_mut() {
        w.retain(|(from, to)| from < to && *to + KEEP_MS > now);
    }
    kept.retain(|_, w| !w.is_empty());
    kept
}

/// Write `b` to `path`.
fn save_to(path: &Path, b: &HashMap<String, Windows>) {
    let tmp = path.with_file_name(format!(".{FILE}.tmp"));
    let bytes = serde_json::to_vec(b).unwrap_or_default();
    if let Err(e) = crate::private_file::write_atomic(path, &tmp, &bytes) {
        warn!("emergency pauses not saved {}: {e}", path.display());
    }
}

/// Write `b` where [`keep_in`] said, if it did.
fn save(b: &HashMap<String, Windows>) {
    if let Some(path) = kept_at().get() {
        save_to(path, b);
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// The pause end a phone's message carries, if any.
pub fn until_in(msg: &Value) -> Option<i64> {
    msg.get("emergency_pause_until").and_then(Value::as_i64).filter(|t| *t > 0)
}

/// What a phone's report did to its pause.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    None,
    /// It began, or now ends at another time.
    Paused,
    /// It ended before its time (a `status` without the field).
    Resumed,
}

/// The phone `serial` is paused until `until` (as of `now`).
pub fn pause_at(serial: &str, until: i64, now: i64) -> Change {
    let until = until.min(now + MAX_AHEAD_MS);
    if until <= now {
        return Change::None;
    }
    let mut b = book().lock().unwrap_or_else(|e| e.into_inner());
    let w = b.entry(key(serial)).or_default();
    w.retain(|(_, to)| *to + KEEP_MS > now);
    match w.last_mut() {
        Some(last) if last.1 > now => {
            if last.1 == until {
                return Change::None;
            }
            last.1 = until;
        }
        _ => w.push((now, until)),
    }
    save(&b);
    info!("emergency pause serial={serial} until_in_s={}", (until - now) / 1000);
    Change::Paused
}

/// The phone `serial` says it is not paused (as of `now`): a pause still on
/// ends now. `Resumed` once per pause: ended early, or the first report
/// within [`OVER_NOTICE_MS`] after it ran out.
pub fn resume_at(serial: &str, now: i64) -> Change {
    let k = key(serial);
    let mut b = book().lock().unwrap_or_else(|e| e.into_inner());
    let Some(last) = b.get_mut(&k).and_then(|w| w.last_mut()) else {
        return Change::None;
    };
    let mut t = told().lock().unwrap_or_else(|e| e.into_inner());
    let from = last.0;
    if t.get(&k) == Some(&from) {
        return Change::None;
    }
    if last.1 > now {
        last.1 = now;
        save(&b);
        info!("emergency pause over early serial={serial}");
    } else if last.1 + OVER_NOTICE_MS < now {
        return Change::None;
    } else {
        info!("emergency pause over serial={serial}");
    }
    t.insert(k, from);
    Change::Resumed
}

/// A `status` report from `serial`: paused while it carries the field, not
/// paused once it does not.
pub fn note_status(serial: &str, msg: &Value) -> Change {
    match until_in(msg) {
        Some(until) => pause_at(serial, until, now_ms()),
        None => resume_at(serial, now_ms()),
    }
}

/// A refused dial from `serial`: paused when it says so. True when it did.
pub fn note_refusal(serial: &str, msg: &Value) -> bool {
    match until_in(msg) {
        Some(until) => {
            pause_at(serial, until, now_ms());
            true
        }
        None => false,
    }
}

/// When the pause of `serial` ends, while it is on at `now`.
pub fn paused_until_at(serial: &str, now: i64) -> Option<i64> {
    let b = book().lock().unwrap_or_else(|e| e.into_inner());
    b.get(&key(serial)).and_then(|w| w.last()).map(|(_, to)| *to).filter(|to| *to > now)
}

/// `serial` is paused now: nothing is dialed on it.
pub fn paused(serial: &str) -> bool {
    !serial.trim().is_empty() && paused_until_at(serial, now_ms()).is_some()
}

/// How much of `from`..`to` (ms since 1970) `serial` was paused: a wait for
/// it does not count that time.
pub fn paused_ms_between(serial: &str, from: i64, to: i64) -> i64 {
    if serial.trim().is_empty() || to <= from {
        return 0;
    }
    let b = book().lock().unwrap_or_else(|e| e.into_inner());
    b.get(&key(serial))
        .map(|w| w.iter().map(|(a, z)| ((*z).min(to) - (*a).max(from)).max(0)).sum())
        .unwrap_or(0)
}

/// A wait of `waited` that began at `since_ms` for phone `serial`, without
/// the time that phone was paused (as of now).
pub fn waited_without_pause(serial: &str, since_ms: i64, waited: std::time::Duration) -> std::time::Duration {
    let off = paused_ms_between(serial, since_ms, now_ms()).max(0) as u64;
    waited.saturating_sub(std::time::Duration::from_millis(off))
}

/// Forget `serial`'s pauses (tests).
#[cfg(test)]
pub fn clear(serial: &str) {
    book().lock().unwrap_or_else(|e| e.into_inner()).remove(&key(serial));
    told().lock().unwrap_or_else(|e| e.into_inner()).remove(&key(serial));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MIN: i64 = 60_000;

    #[test]
    fn a_pause_is_kept_ended_early_and_taken_off_waits() {
        let s = "pause-unit-a";
        clear(s);
        let t0 = 1_800_000_000_000;
        assert_eq!(pause_at(s, t0 + 60 * MIN, t0), Change::Paused);
        assert_eq!(pause_at(s, t0 + 60 * MIN, t0 + MIN), Change::None, "the same pause again");
        assert_eq!(paused_until_at(s, t0 + 30 * MIN), Some(t0 + 60 * MIN));
        assert_eq!(paused_until_at(s, t0 + 61 * MIN), None, "over at its time");
        // Waits do not count the paused time.
        assert_eq!(paused_ms_between(s, t0 - 5 * MIN, t0 + 65 * MIN), 60 * MIN);
        assert_eq!(paused_ms_between(s, t0 + 50 * MIN, t0 + 70 * MIN), 10 * MIN);
        assert_eq!(paused_ms_between(s, t0 + 70 * MIN, t0 + 80 * MIN), 0);
        // Ended early: from then on it is not paused, and only what passed counts.
        assert_eq!(resume_at(s, t0 + 20 * MIN), Change::Resumed);
        assert_eq!(paused_until_at(s, t0 + 21 * MIN), None);
        assert_eq!(paused_ms_between(s, t0, t0 + 60 * MIN), 20 * MIN);
        assert_eq!(resume_at(s, t0 + 22 * MIN), Change::None, "already over");
        // A pause never reaches further than two hours ahead; one in the past is none.
        assert_eq!(pause_at(s, t0 + 1000 * MIN, t0 + 30 * MIN), Change::Paused);
        assert_eq!(paused_until_at(s, t0 + 31 * MIN), Some(t0 + 150 * MIN));
        clear(s);
        assert_eq!(pause_at(s, t0 - MIN, t0), Change::None);
        assert_eq!(paused_ms_between("", t0, t0 + MIN), 0);
        clear(s);
    }

    #[test]
    fn the_phones_reports_start_and_end_it() {
        let s = "pause-unit-b";
        clear(s);
        let until = now_ms() + 60 * MIN;
        assert!(note_refusal(s, &json!({"type": "place_call_failed", "reason": "incoming_call", "emergency_pause_until": until})));
        assert!(paused(s));
        assert!(!note_refusal(s, &json!({"type": "place_call_failed", "reason": "incoming_call"})), "a ringing call is no pause");
        assert_eq!(note_status(s, &json!({"type": "status", "in_call": false, "emergency_pause_until": until})), Change::None);
        assert_eq!(note_status(s, &json!({"type": "status", "in_call": false})), Change::Resumed);
        assert!(!paused(s));
        assert!(!paused(""));
        assert_eq!(note_status(s, &json!({"type": "status", "in_call": false})), Change::None, "told once");
        // Ran out: the phone's next report says so once.
        clear(s);
        let t0 = now_ms();
        pause_at(s, t0 - 1_000 + 60 * MIN, t0 - 60 * MIN);
        assert_eq!(resume_at(s, t0 - 1_000 + 60 * MIN + 30_000), Change::Resumed);
        clear(s);
        pause_at(s, t0 + 60 * MIN, t0);
        assert_eq!(resume_at(s, t0 + 60 * MIN + 10 * MIN), Change::None, "long over: nothing to tell");
        clear(s);
    }

    /// The app closed during a pause: the next run reads the pauses back
    /// (those still counted), so a wait across them still leaves them out.
    #[test]
    fn pauses_are_read_back_after_a_restart() {
        let dir = std::env::temp_dir().join(format!("bageo-pause-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let t0 = 1_800_000_000_000;
        let mut b: HashMap<String, Windows> = HashMap::new();
        b.insert("pixel-keep".into(), vec![(t0 - 9 * 60 * MIN, t0 - 8 * 60 * MIN), (t0, t0 + 60 * MIN)]);
        b.insert("pixel-old".into(), vec![(t0 - 9 * 60 * MIN, t0 - 8 * 60 * MIN)]);
        save_to(&path, &b);
        let back = load(&path, t0 + 30 * MIN);
        assert_eq!(back.get("pixel-keep"), Some(&vec![(t0, t0 + 60 * MIN)]), "the ones older than the longest wait are dropped");
        assert!(!back.contains_key("pixel-old"));
        // Missing or unreadable: none.
        assert!(load(&dir.join("missing.json"), t0).is_empty());
        std::fs::write(&path, b"not json").unwrap();
        assert!(load(&path, t0).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
