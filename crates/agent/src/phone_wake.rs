// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! When the phone app must be running for Bageo to keep a time.
//!
//! The phone's built-in Bageo runs inside the phone app, and Android may close
//! that app. The app sets an alarm that starts it again before the next thing
//! that is due ([`FILE`] in the data folder, read by the app's `WakeAlarm`): a
//! scheduled errand's first dial or next try, or a call-back still waiting to
//! be dialed (due now). The file holds that one time only.

use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use serde_json::json;
use tracing::warn;

/// The file the phone app reads (`{"at_ms": <ms since 1970> | null}`).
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

/// The file's content for `at`.
pub fn body(at: Option<DateTime<Utc>>) -> String {
    json!({ "at_ms": at.map(|t| t.timestamp_millis()) }).to_string()
}

/// Write `at` to [`FILE`] in `dir` when it is not what was written last.
/// True when the file was written.
pub fn write(dir: &Path, at: Option<DateTime<Utc>>) -> bool {
    static LAST: Mutex<Option<Option<i64>>> = Mutex::new(None);
    let ms = at.map(|t| t.timestamp_millis());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == Some(ms) {
        return false;
    }
    let path = dir.join(FILE);
    let tmp = dir.join(format!(".{FILE}.tmp"));
    match crate::private_file::write_atomic(&path, &tmp, body(at).as_bytes()) {
        Ok(()) => {
            *last = Some(ms);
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
        assert_eq!(body(Some(at)), r#"{"at_ms":1796977800000}"#);
        assert_eq!(body(None), r#"{"at_ms":null}"#);
        let dir = std::env::temp_dir().join(format!("bageo-wake-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(write(&dir, Some(at)));
        assert!(!write(&dir, Some(at)), "unchanged: not written again");
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(Some(at)));
        assert!(write(&dir, None));
        assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), body(None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
