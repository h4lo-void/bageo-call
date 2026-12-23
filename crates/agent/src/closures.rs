// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Time off: days callers cannot book, set on the bookings page and kept in
//! `config/booking_closures.json`. The appointments to cancel for one are kept
//! with it until each is done, so a restart goes on where it stopped.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::appointments::{Owner, Reply, DECLINED};
use crate::booking::Span;
use crate::tasks::TaskRecord;

pub const FILE_NAME: &str = "booking_closures.json";
/// Periods kept at a time.
pub const MAX_PERIODS: usize = 20;
/// How far ahead a period may end.
pub const MAX_DAYS_AHEAD: i64 = 400;

/// Held over a read and the write that follows it.
static WRITE: Mutex<()> = Mutex::new(());
/// One cancelling at a time, so nothing is cancelled or told twice.
static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The days `from` to `to`, both included, as `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closure {
    pub id: String,
    pub from: String,
    pub to: String,
    /// Tasks whose appointment is still to be cancelled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancel: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    closures: Vec<Closure>,
}

/// Why a period was not added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bad {
    Date,
    Full,
}

impl Bad {
    pub fn code(self) -> &'static str {
        match self {
            Self::Date => "bad_date",
            Self::Full => "too_many",
        }
    }
}

/// The file of the data folder whose `tasks` folder is `tasks_root`.
pub fn path(tasks_root: &Path) -> PathBuf {
    tasks_root.parent().unwrap_or(tasks_root).join("config").join(FILE_NAME)
}

fn day(s: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").ok().filter(|d| d.format("%Y-%m-%d").to_string() == s)
}

/// The periods not over by `today`. No file, or one that does not read: none.
pub fn list(path: &Path, today: NaiveDate) -> Vec<Closure> {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                warn!("time off not read: {e}");
            }
            return Vec::new();
        }
    };
    let kept: Kept = match serde_json::from_slice(&text) {
        Ok(kept) => kept,
        Err(e) => {
            warn!("time off file does not read, no time off is kept: {e}");
            return Vec::new();
        }
    };
    let good = |c: &Closure| day(&c.from).zip(day(&c.to)).is_some_and(|(from, to)| from <= to && to >= today);
    kept.closures.into_iter().filter(good).collect()
}

/// What callers cannot book.
pub fn spans(path: &Path, today: NaiveDate) -> Vec<Span> {
    list(path, today)
        .iter()
        .filter_map(|c| {
            let (from, to) = (day(&c.from)?, day(&c.to)?);
            Some(Span { start: from.and_time(NaiveTime::MIN), end: to.succ_opt()?.and_time(NaiveTime::MIN) })
        })
        .collect()
}

fn change<T>(path: &Path, today: NaiveDate, f: impl FnOnce(&mut Vec<Closure>) -> T) -> io::Result<T> {
    let _write = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut closures = list(path, today);
    let out = f(&mut closures);
    let body = serde_json::to_vec_pretty(&Kept { closures })?;
    crate::private_file::write_atomic(path, &path.with_extension("json.tmp"), &body)?;
    Ok(out)
}

pub fn add(path: &Path, from: &str, to: &str, cancel: Vec<String>, today: NaiveDate) -> io::Result<Result<Closure, Bad>> {
    let good = day(from)
        .zip(day(to))
        .is_some_and(|(a, b)| today <= a && a <= b && b <= today + Duration::days(MAX_DAYS_AHEAD));
    if !good {
        return Ok(Err(Bad::Date));
    }
    let closure = Closure { id: uuid::Uuid::new_v4().to_string(), from: from.into(), to: to.into(), cancel };
    if list(path, today).len() >= MAX_PERIODS {
        return Ok(Err(Bad::Full));
    }
    change(path, today, |all| {
        all.push(closure.clone());
        all.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    })?;
    Ok(Ok(closure))
}

/// End a period; what was still to be cancelled for it stays booked.
pub fn remove(path: &Path, id: &str, today: NaiveDate) -> io::Result<()> {
    change(path, today, |all| all.retain(|c| c.id != id))
}

fn done(path: &Path, id: &str, task: &str, today: NaiveDate) -> io::Result<()> {
    change(path, today, |all| {
        if let Some(c) = all.iter_mut().find(|c| c.id == id) {
            c.cancel.retain(|t| t != task);
        }
    })
}

fn start_of(start: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(start, "%Y-%m-%dT%H:%M").ok()
}

fn within(start: NaiveDateTime, from: &str, to: &str) -> bool {
    day(from).zip(day(to)).is_some_and(|(from, to)| (from..=to).contains(&start.date()))
}

/// The tasks whose appointment is still to come on those days. Ones that stand
/// come first: a change of one that is cancelled then no longer says the
/// earlier time stands.
pub fn affected(tasks: &[TaskRecord], from: &str, to: &str, now: NaiveDateTime) -> Vec<String> {
    let mut found: Vec<(bool, String)> = tasks
        .iter()
        .filter_map(|t| {
            let a = t.appointment.as_ref().filter(|a| a.moved_to.is_empty() && a.status != DECLINED)?;
            let start = start_of(&a.start).filter(|s| *s > now && within(*s, from, to))?;
            Some(((!a.stands(), start), t.id.clone()))
        })
        .map(|((waits, _), id)| (waits, id))
        .collect();
    found.sort_by_key(|(waits, _)| *waits);
    found.into_iter().map(|(_, id)| id).collect()
}

/// Cancel one appointment of a period and tell its caller. False: it could not
/// be done now and is tried again.
async fn settle(owner: &Owner<'_>, http: &Client, task_id: &str, from: &str, to: &str) -> bool {
    let task = owner.store.get(task_id).await;
    let Some(appt) = task.and_then(|t| t.appointment).filter(|a| a.moved_to.is_empty()) else {
        return true;
    };
    if appt.status != DECLINED {
        if !start_of(&appt.start).is_some_and(|s| s > chrono::Local::now().naive_local() && within(s, from, to)) {
            return true;
        }
        return match owner.cancel(task_id, "owner", None).await {
            Ok(Ok(change)) => {
                crate::appointments::follow_change(http, owner.rt, &change);
                true
            }
            Ok(Err(why)) => {
                warn!("time off: appointment not cancelled yet task_id={task_id}: {}", why.code());
                false
            }
            Err(e) => {
                warn!("time off: appointment not cancelled yet task_id={task_id}: {e:#}");
                false
            }
        };
    }
    // Cancelled, but the program stopped before the caller was told. A try
    // that was made is never made again on its own.
    if !appt.cancelled.is_empty() {
        let booking = owner.booking(task_id).await;
        if !matches!(booking["notice"]["kind"].as_str(), Some("cancelled" | "kept")) {
            if let Some(way) = booking["reply_default"].as_str().and_then(Reply::parse).filter(|w| *w != Reply::None) {
                if let Err(e) = owner.notify(task_id, way).await {
                    warn!("time off: caller not told task_id={task_id}: {e:#}");
                }
            }
        }
    }
    true
}

/// Go on cancelling what the periods still list. Without a phone connected
/// nothing could be cancelled or told, so it waits.
pub async fn run(owner: &Owner<'_>, http: &Client) {
    let _one = RUNNING.lock().await;
    let path = path(owner.store.root());
    let today = chrono::Local::now().date_naive();
    let closures = list(&path, today);
    let Some(control) = owner.control else {
        return;
    };
    if closures.iter().all(|c| c.cancel.is_empty()) || control.connected_serials().await.is_empty() {
        return;
    }
    for c in closures {
        for task_id in &c.cancel {
            // The owner may have ended the time off meanwhile.
            if !list(&path, today).iter().any(|now| now.id == c.id) {
                break;
            }
            if settle(owner, http, task_id, &c.from, &c.to).await {
                if let Err(e) = done(&path, &c.id, task_id, today) {
                    warn!("time off not saved: {e}");
                    return;
                }
                info!("time off: appointment dealt with task_id={task_id}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("closures-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("tasks")).unwrap();
        dir
    }

    fn date(s: &str) -> NaiveDate {
        day(s).unwrap()
    }

    #[test]
    fn closures_take_only_dates_that_make_sense() {
        let dir = folder();
        let file = path(&dir.join("tasks"));
        assert_eq!(file, dir.join("config").join(FILE_NAME));
        let today = date("2030-01-07");
        let add = |from: &str, to: &str| add(&file, from, to, Vec::new(), today).unwrap().map(|c| c.from);
        for (from, to) in [("2030-01-06", "2030-01-08"), ("2030-01-09", "2030-01-08"), ("2030-1-8", "2030-01-08"), ("2030-01-08", ""), ("2030-01-08", "2031-02-12")] {
            assert_eq!(add(from, to), Err(Bad::Date), "{from} {to}");
        }
        assert!(add("2030-01-07", "2031-02-11").is_ok(), "400 days ahead");
        for _ in 1..MAX_PERIODS {
            assert!(add("2030-01-08", "2030-01-08").is_ok());
        }
        assert_eq!(add("2030-01-08", "2030-01-08"), Err(Bad::Full));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closures_end_and_past_ones_are_cleared() {
        let dir = folder();
        let file = path(&dir.join("tasks"));
        let today = date("2030-01-07");
        let first = add(&file, "2030-01-08", "2030-01-09", vec!["a".into()], today).unwrap().unwrap();
        let second = add(&file, "2030-01-20", "2030-01-20", Vec::new(), today).unwrap().unwrap();
        assert_eq!(spans(&file, today)[0].start, date("2030-01-08").and_time(NaiveTime::MIN));
        assert_eq!(spans(&file, today)[0].end, date("2030-01-10").and_time(NaiveTime::MIN));
        done(&file, &first.id, "a", today).unwrap();
        assert!(list(&file, today)[0].cancel.is_empty());
        assert_eq!(list(&file, date("2030-01-10")), vec![second.clone()], "over");
        remove(&file, &second.id, date("2030-01-10")).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("2030"), "the past one went with the write");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn closures_of_a_broken_file_are_none_and_it_can_be_written_again() {
        let dir = folder();
        let file = path(&dir.join("tasks"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let today = date("2030-01-07");
        for broken in ["", "{", "[1]", r#"{"closures":[{"id":"x","from":"nope","to":"2030-01-09"}]}"#] {
            std::fs::write(&file, broken).unwrap();
            assert!(list(&file, today).is_empty(), "{broken}");
        }
        assert!(add(&file, "2030-01-08", "2030-01-08", Vec::new(), today).unwrap().is_ok());
        assert_eq!(list(&file, today).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
