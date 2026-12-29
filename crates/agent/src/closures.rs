// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Time off: days callers cannot book, set on the bookings page and kept in
//! `config/booking_closures.json`. The appointments to cancel for one are kept
//! with it until each is done, so a restart goes on where it stopped. What runs
//! later than the owner's press tells no caller at night.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tracing::{info, warn};

use crate::appointments::{Owner, Reply, DECLINED, PENDING};
use crate::booking::{at_night, Span};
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
/// Periods just added with appointments to cancel: the run that takes one is
/// the owner's press itself. Not kept over a restart.
static FRESH: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The days `from` to `to`, both included, as `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closure {
    pub id: String,
    pub from: String,
    pub to: String,
    /// Why, when the owner said; callers who ask may be told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Tasks whose appointment is still to be cancelled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cancel: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    closures: Vec<Closure>,
    /// Tasks cancelled at night, their callers still to be told. Kept apart from
    /// the periods: ending one leaves what was cancelled to be told.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tell: Vec<String>,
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

fn read(path: &Path) -> Kept {
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) => {
            if e.kind() != io::ErrorKind::NotFound {
                warn!("time off not read: {e}");
            }
            return Kept::default();
        }
    };
    serde_json::from_slice(&text).unwrap_or_else(|e| {
        warn!("time off file does not read, no time off is kept: {e}");
        Kept::default()
    })
}

/// The periods not over by `today`. No file, or one that does not read: none.
pub fn list(path: &Path, today: NaiveDate) -> Vec<Closure> {
    let good = |c: &Closure| day(&c.from).zip(day(&c.to)).is_some_and(|(from, to)| from <= to && to >= today);
    read(path).closures.into_iter().filter(good).collect()
}

/// `raw` as a reason is kept: cleaned the way the opening line is
/// ([crate::prompts::clean_opening]), at most [crate::faq::REASON_MAX]
/// characters. None when nothing is left.
pub fn clean_reason(raw: &str) -> Option<String> {
    let cut = crate::faq::take_visible(&crate::prompts::clean_opening(raw), crate::faq::REASON_MAX);
    Some(cut.trim().to_string()).filter(|r| !r.is_empty())
}

/// The periods as a call reads them, the ones over left to the reader.
pub(crate) fn notes(path: &Path) -> Vec<crate::faq::ClosureNote> {
    list(path, NaiveDate::MIN)
        .iter()
        .filter_map(|c| {
            Some(crate::faq::ClosureNote { from: day(&c.from)?, to: day(&c.to)?, reason: c.reason.as_deref().and_then(clean_reason) })
        })
        .collect()
}

/// A period in the file, over or not, says why.
pub(crate) fn has_reason(path: &Path) -> bool {
    read(path).closures.iter().any(|c| c.reason.as_deref().is_some_and(|r| !r.trim().is_empty()))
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

fn change<T>(path: &Path, today: NaiveDate, f: impl FnOnce(&mut Kept) -> T) -> io::Result<T> {
    let _write = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let mut kept = Kept { closures: list(path, today), tell: read(path).tell };
    let out = f(&mut kept);
    let body = serde_json::to_vec_pretty(&kept)?;
    crate::private_file::write_atomic(path, &path.with_extension("json.tmp"), &body)?;
    drop(_write);
    if let Some(root) = path.parent().and_then(Path::parent) {
        crate::call_snap::faq_changed(root);
    }
    Ok(out)
}

pub fn add(path: &Path, from: &str, to: &str, cancel: Vec<String>, today: NaiveDate) -> io::Result<Result<Closure, Bad>> {
    add_with_reason(path, from, to, None, cancel, today)
}

/// [add], with why ([clean_reason]).
pub fn add_with_reason(path: &Path, from: &str, to: &str, reason: Option<&str>, cancel: Vec<String>, today: NaiveDate) -> io::Result<Result<Closure, Bad>> {
    let good = day(from)
        .zip(day(to))
        .is_some_and(|(a, b)| today <= a && a <= b && b <= today + Duration::days(MAX_DAYS_AHEAD));
    if !good {
        return Ok(Err(Bad::Date));
    }
    let reason = reason.and_then(clean_reason);
    let closure = Closure { id: uuid::Uuid::new_v4().to_string(), from: from.into(), to: to.into(), reason, cancel };
    if list(path, today).len() >= MAX_PERIODS {
        return Ok(Err(Bad::Full));
    }
    change(path, today, |kept| {
        kept.closures.push(closure.clone());
        kept.closures.sort_by(|a, b| (&a.from, &a.to).cmp(&(&b.from, &b.to)));
    })?;
    if !closure.cancel.is_empty() {
        FRESH.lock().unwrap_or_else(|e| e.into_inner()).push(closure.id.clone());
    }
    Ok(Ok(closure))
}

/// End a period; what was still to be cancelled for it stays booked.
pub fn remove(path: &Path, id: &str, today: NaiveDate) -> io::Result<()> {
    change(path, today, |kept| kept.closures.retain(|c| c.id != id))
}

/// Set why `id` is off. `reason` is cleaned ([clean_reason]); nothing left clears it.
/// False: no such period. Other periods are left as they are.
pub fn set_reason(path: &Path, id: &str, reason: Option<&str>, today: NaiveDate) -> io::Result<bool> {
    let reason = reason.and_then(clean_reason);
    let mut found = false;
    change(path, today, |kept| {
        if let Some(c) = kept.closures.iter_mut().find(|c| c.id == id) {
            c.reason = reason.clone();
            found = true;
        }
    })?;
    Ok(found)
}

fn done(path: &Path, id: &str, task: &str, today: NaiveDate) -> io::Result<()> {
    change(path, today, |kept| {
        if let Some(c) = kept.closures.iter_mut().find(|c| c.id == id) {
            c.cancel.retain(|t| t != task);
        }
    })
}

/// Note, or forget, that the caller of `task` is still to be told.
fn to_tell(path: &Path, task: &str, waits: bool, today: NaiveDate) -> io::Result<()> {
    change(path, today, |kept| {
        kept.tell.retain(|t| t != task);
        if waits {
            kept.tell.push(task.to_string());
        }
    })
}

fn start_of(start: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(start, "%Y-%m-%dT%H:%M").ok()
}

fn within(start: NaiveDateTime, from: &str, to: &str) -> bool {
    day(from).zip(day(to)).is_some_and(|(from, to)| (from..=to).contains(&start.date()))
}

/// The tasks whose appointment is still to come on those days. Settled ones
/// come before those that wait: a change of one that is cancelled then no
/// longer says the earlier time stands.
pub fn affected(tasks: &[TaskRecord], from: &str, to: &str, now: NaiveDateTime) -> Vec<String> {
    let mut found: Vec<(bool, NaiveDateTime, &str)> = tasks
        .iter()
        .filter_map(|t| {
            let a = t.appointment.as_ref().filter(|a| a.moved_to.is_empty() && a.status != DECLINED)?;
            let start = start_of(&a.start).map(|s| a.here(s)).filter(|s| *s > now && within(*s, from, to))?;
            Some((a.status == PENDING, start, t.id.as_str()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(.., id)| id.to_string()).collect()
}

/// Cancel one appointment of a period and tell its caller, `quiet`: not now but
/// by day. False: it could not be done now and is tried again.
async fn settle(owner: &Owner<'_>, http: &Client, path: &Path, task_id: &str, from: &str, to: &str, quiet: bool) -> bool {
    let today = chrono::Local::now().date_naive();
    let task = owner.store.get(task_id).await;
    let Some(appt) = task.and_then(|t| t.appointment).filter(|a| a.moved_to.is_empty()) else {
        return true;
    };
    if appt.status != DECLINED {
        if !start_of(&appt.start).map(|s| appt.here(s)).is_some_and(|s| s > chrono::Local::now().naive_local() && within(s, from, to)) {
            return true;
        }
        // Noted before the cancelling, so a stop between the two loses nothing.
        if quiet {
            if let Err(e) = to_tell(path, task_id, true, today) {
                warn!("time off not saved: {e}");
                return false;
            }
        }
        let cancelled = match quiet {
            true => owner.cancel_untold(task_id).await,
            false => owner.cancel_unasked(task_id).await,
        };
        if quiet && !matches!(cancelled, Ok(Ok(_))) {
            if let Err(e) = to_tell(path, task_id, false, today) {
                warn!("time off not saved: {e}");
            }
        }
        return match cancelled {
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
            if quiet {
                return false;
            }
            if let Some(way) = booking["reply_default"].as_str().and_then(Reply::parse).filter(|w| *w != Reply::None) {
                // Its time is over by now: noted as not told, for the owner to see.
                let past = start_of(&appt.start).map(|s| appt.here(s)).is_none_or(|s| s <= chrono::Local::now().naive_local());
                let told = if past { owner.tell_cancelled(task_id).await.map(|_| ()) } else { owner.notify_unasked(task_id, way).await.map(|_| ()) };
                if let Err(e) = told {
                    warn!("time off: caller not told task_id={task_id}: {e:#}");
                }
            }
        }
    }
    true
}

/// The phone that took the call of `task_id` is connected.
async fn reachable(owner: &Owner<'_>, control: &crate::callback::ControlRegistry, task_id: &str) -> bool {
    match owner.store.get(task_id).await {
        Some(task) => control.is_connected(&task.serial).await,
        None => false,
    }
}

/// Go on cancelling what the periods still list. Without a phone connected
/// nothing could be cancelled in its calendar or told, so it waits.
pub async fn run(owner: &Owner<'_>, http: &Client) {
    run_at(owner, http, chrono::Local::now().naive_local()).await;
}

/// [`run`] with the time of day it is.
pub(crate) async fn run_at(owner: &Owner<'_>, http: &Client, now: NaiveDateTime) {
    let _one = RUNNING.lock().await;
    let path = path(owner.store.root());
    let today = chrono::Local::now().date_naive();
    let closures = list(&path, today);
    let pressed: Vec<String> = {
        let mut fresh = FRESH.lock().unwrap_or_else(|e| e.into_inner());
        let ours = |id: &String| closures.iter().any(|c| c.id == *id);
        let taken = fresh.iter().filter(|id| ours(id)).cloned().collect();
        fresh.retain(|id| !ours(id));
        taken
    };
    let Some(control) = owner.control else {
        return;
    };
    let untold = read(&path).tell;
    // With the calendar here a booking is taken off without a phone, and its caller told
    // once theirs is back.
    let here = owner.store.desk().is_here();
    if (closures.iter().all(|c| c.cancel.is_empty()) && untold.is_empty()) || (!here && control.connected_serials().await.is_empty()) {
        return;
    }
    let night = at_night(now);
    for c in &closures {
        for task_id in &c.cancel {
            // The owner may have ended the time off meanwhile.
            if !list(&path, today).iter().any(|now| now.id == c.id) {
                break;
            }
            let gone = here && !reachable(owner, control, task_id).await;
            if settle(owner, http, &path, task_id, &c.from, &c.to, gone || (night && !pressed.contains(&c.id))).await {
                if let Err(e) = done(&path, &c.id, task_id, today) {
                    warn!("time off not saved: {e}");
                    return;
                }
                info!("time off: appointment dealt with task_id={task_id}");
            }
        }
    }
    if night {
        return;
    }
    let cancelling: Vec<String> = list(&path, today).into_iter().flat_map(|c| c.cancel).collect();
    for task_id in read(&path).tell {
        if cancelling.contains(&task_id) {
            continue;
        }
        if let Some(task) = owner.store.get(&task_id).await {
            if !control.is_connected(&task.serial).await {
                continue;
            }
        }
        match owner.tell_cancelled(&task_id).await {
            Ok(Ok(())) => {
                if let Err(e) = to_tell(&path, &task_id, false, today) {
                    warn!("time off not saved: {e}");
                    return;
                }
            }
            Ok(Err(why)) => warn!("time off: caller not told yet task_id={task_id}: {}", why.code()),
            Err(e) => warn!("time off: caller not told yet task_id={task_id}: {e:#}"),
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

    #[test]
    fn a_later_add_without_a_reason_keeps_the_one_already_written() {
        let dir = folder();
        let file = path(&dir.join("tasks"));
        let today = date("2030-01-07");
        let first = add_with_reason(&file, "2030-01-08", "2030-01-09", Some("holiday"), Vec::new(), today).unwrap().unwrap();
        assert_eq!(first.reason.as_deref(), Some("holiday"));
        let second = add(&file, "2030-01-20", "2030-01-20", Vec::new(), today).unwrap().unwrap();
        assert!(second.reason.is_none(), "an add that says nothing does not invent a reason");
        let again = list(&file, today);
        assert_eq!(again.iter().find(|c| c.id == first.id).unwrap().reason.as_deref(), Some("holiday"));
        let long = "字".repeat(50);
        assert!(set_reason(&file, &first.id, Some(&long), today).unwrap());
        let kept = list(&file, today).into_iter().find(|c| c.id == first.id).unwrap();
        assert_eq!(crate::faq::grapheme_len(kept.reason.as_deref().unwrap_or("")), crate::faq::REASON_MAX);
        assert!(!set_reason(&file, "no-such", Some("x"), today).unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
