// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! When the phone app must be running for Bageo to keep a time.
//!
//! The phone's built-in Bageo runs inside the phone app, and Android may close
//! that app. The app sets an alarm that starts it again before the next thing
//! that is due ([`FILE`] in the data folder, read by the app's `WakeAlarm`): a
//! scheduled errand's first dial or next try, or a call-back still waiting to
//! be dialed (due now), or a reminder text to a caller. The file holds that one
//! time, and the reminder's time when there is one (in normal phone mode the
//! app starts its service for a reminder only).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde_json::json;
use tracing::warn;

/// The file the phone app reads (`{"at_ms": <ms since 1970> | null}`, with
/// `"remind_ms"` while a reminder text is to go).
pub const FILE: &str = "wake_at.json";

/// When the app should be running next: the errand timer's next moment
/// (`errand_due`), or now while a call-back waits to be dialed.
pub fn next_wake(errand_due: Option<DateTime<Utc>>, callback_waiting: bool, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let soon = callback_waiting.then_some(now);
    match (errand_due, soon) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The file's content for `at` and the reminder's time `remind`.
pub fn body(at: Option<DateTime<Utc>>, remind: Option<DateTime<Utc>>) -> String {
    let mut v = json!({ "at_ms": at.map(|t| t.timestamp_millis()) });
    if let Some(r) = remind {
        v["remind_ms"] = json!(r.timestamp_millis());
    }
    v.to_string()
}

/// The phone's built-in Bageo only (`embedded`): [`write`] the next wake time
/// ([`next_wake`], or `remind` when that is sooner). The computer's Bageo has
/// no phone app to wake and writes nothing. True when the file was written.
pub fn update(embedded: bool, dir: &Path, errand_due: Option<DateTime<Utc>>, callback_waiting: bool, remind: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    let at = next_wake(errand_due, callback_waiting, now);
    embedded && write(dir, at.into_iter().chain(remind).min(), remind)
}

/// Write `at` to [`FILE`] in `dir` when it is not what was written last there.
/// True when the file was written.
pub fn write(dir: &Path, at: Option<DateTime<Utc>>, remind: Option<DateTime<Utc>>) -> bool {
    static LAST: Mutex<Option<HashMap<PathBuf, (Option<i64>, Option<i64>)>>> = Mutex::new(None);
    let ms = (at.map(|t| t.timestamp_millis()), remind.map(|t| t.timestamp_millis()));
    let path = dir.join(FILE);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let last = last.get_or_insert_with(HashMap::new);
    if last.get(&path) == Some(&ms) {
        return false;
    }
    let tmp = dir.join(format!(".{FILE}.tmp"));
    match crate::private_file::write_atomic(&path, &tmp, body(at, remind).as_bytes()) {
        Ok(()) => {
            last.insert(path, ms);
            true
        }
        Err(e) => {
            warn!("wake time not saved {}: {e}", path.display());
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_soonest_due_moment_wakes_the_app() {
        let now = Utc::now();
        let later = now + chrono::Duration::minutes(30);
        assert_eq!(next_wake(None, false, now), None);
        assert_eq!(next_wake(Some(later), false, now), Some(later));
        assert_eq!(next_wake(None, true, now), Some(now));
        assert_eq!(next_wake(Some(later), true, now), Some(now));
        let past = now - chrono::Duration::minutes(1);
        assert_eq!(next_wake(Some(past), true, now), Some(past));
    }

    #[test]
    fn the_file_holds_the_time_only_and_is_written_on_a_change() {
        let at = DateTime::parse_from_rfc3339("2026-12-11T08:30:00Z").unwrap().with_timezone(&Utc);
        assert_eq!(body(Some(at), None), r#"{"at_ms":1796977800000}"#);
        assert_eq!(body(None, None), r#"{"at_ms":null}"#);
        assert_eq!(body(Some(at), Some(at)), r#"{"at_ms":1796977800000,"remind_ms":1796977800000}"#);
        let dir = std::env::temp_dir().join(format!("bageo-wake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(write(&dir, Some(at), None));
        assert!(!write(&dir, Some(at), None), "unchanged: not written again");
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(Some(at), None));
        assert!(write(&dir, Some(at), Some(at)), "a reminder at the same time is a change");
        assert!(write(&dir, None, None));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Only the phone's built-in Bageo writes the wake time; the computer's
    /// writes nothing, and the sooner time is the one written.
    #[test]
    fn only_the_phones_bageo_writes_the_wake_time() {
        let now = Utc::now();
        let later = now + chrono::Duration::hours(2);
        let dir = std::env::temp_dir().join(format!("bageo-wake-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!update(false, &dir, Some(later), true, None, now));
        assert!(!dir.join(FILE).exists(), "the computer's Bageo writes no wake time");
        assert!(update(true, &dir, Some(later), false, None, now));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(Some(later), None));
        // A call-back waits now: the sooner time takes the file's place.
        assert!(update(true, &dir, Some(later), true, None, now));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(Some(now), None));
        // A reminder sooner than the rest.
        let soon = now - chrono::Duration::minutes(1);
        assert!(update(true, &dir, Some(later), false, Some(soon), now));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(Some(soon), Some(soon)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
