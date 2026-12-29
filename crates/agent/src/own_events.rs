// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner puts into the computer's calendar themselves (the dentist, a trip), kept
//! in `config/booking_own.json`: nobody can book then. Only the times are used. The title is
//! the owner's alone: no prompt, no answer to the AI, no notice and no log line has it.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{Datelike, Days, Duration, Months, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use tracing::warn;
use unicode_segmentation::UnicodeSegmentation;

use crate::booking::Span;

pub const FILE_NAME: &str = "booking_own.json";
pub const MAX_EVENTS: usize = 500;
/// The longest one.
pub const MAX_DAYS: i64 = 31;
/// Letters of a title as they are read.
pub const TITLE_MAX: usize = 80;
/// Listed, and kept, this long after it is over.
const SHOWN_DAYS: i64 = 30;
/// How far ahead one may begin, as for moving a booking.
const MONTHS_AHEAD: u32 = 60;
const STAMP: &str = "%Y-%m-%dT%H:%M";
const TITLE_BYTES: usize = 512;
/// A file of this calendar larger than this does not read.
const MAX_FILE: u64 = 4 << 20;
/// Beside the files of this calendar: something in one of them did not read, and the owner
/// has not changed the calendar since. A name that starts with a dot is never in a backup.
const UNREAD: &str = ".booking_unread";

/// Held over a read and the write that follows it.
static WRITE: Mutex<()> = Mutex::new(());

/// Local time of this computer, `end` not included.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnEvent {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub start: String,
    pub end: String,
    /// Whole days: both ends are midnights.
    #[serde(default)]
    pub all_day: bool,
}

/// Without the title: this may end up in a log.
impl std::fmt::Debug for OwnEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OwnEvent({} {}..{})", self.id, self.start, self.end)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Kept {
    #[serde(default)]
    events: Vec<OwnEvent>,
}

/// Why an event was not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bad {
    Time,
    Long,
    Full,
    NotFound,
}

impl Bad {
    pub fn code(self) -> &'static str {
        match self {
            Self::Time => "bad_time",
            Self::Long => "too_long",
            Self::Full => "too_many",
            Self::NotFound => "not_found",
        }
    }
}

/// The file of the data folder whose `tasks` folder is `tasks_root`.
pub fn path(tasks_root: &Path) -> PathBuf {
    crate::closures::path(tasks_root).with_file_name(FILE_NAME)
}

/// The years a date that is read may be of: sums with it stay far within what can be told.
pub(crate) fn in_years(date: &impl Datelike) -> bool {
    (1900..=9999).contains(&date.year())
}

fn time(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, STAMP).ok().filter(|t| in_years(t) && t.format(STAMP).to_string() == s)
}

/// One line, within [`TITLE_MAX`] letters and [`TITLE_BYTES`], no letter cut in two.
fn title_of(raw: &str) -> String {
    let line: String = raw.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut out = String::new();
    for letter in line.trim().graphemes(true).take(TITLE_MAX) {
        if out.len() + letter.len() > TITLE_BYTES {
            break;
        }
        out.push_str(letter);
    }
    out.trim_end().to_string()
}

impl OwnEvent {
    pub fn span(&self) -> Option<Span> {
        let span = Span { start: time(&self.start)?, end: time(&self.end)? };
        (span.start < span.end).then_some(span)
    }

    /// Whole days from midnight to midnight, times checked and the title cleaned.
    fn tidy(mut self, now: NaiveDateTime) -> Result<Self, Bad> {
        let (Some(mut start), Some(mut end)) = (time(&self.start), time(&self.end)) else {
            return Err(Bad::Time);
        };
        if start >= end || now.checked_add_months(Months::new(MONTHS_AHEAD)).is_none_or(|last| start > last) {
            return Err(Bad::Time);
        }
        if self.all_day {
            start = start.date().and_time(NaiveTime::MIN);
            if end.time() != NaiveTime::MIN {
                end = end.date().checked_add_days(Days::new(1)).ok_or(Bad::Time)?.and_time(NaiveTime::MIN);
            }
        }
        if !in_years(&end) {
            return Err(Bad::Time);
        }
        if end.signed_duration_since(start) > Duration::days(MAX_DAYS) {
            return Err(Bad::Long);
        }
        // It would be gone at once.
        if !shown(end, now) {
            return Err(Bad::Time);
        }
        (self.start, self.end) = (start.format(STAMP).to_string(), end.format(STAMP).to_string());
        self.title = title_of(&self.title);
        Ok(self)
    }
}

fn shown(end: NaiveDateTime, now: NaiveDateTime) -> bool {
    end.checked_add_signed(Duration::days(SHOWN_DAYS)).is_none_or(|gone| gone > now)
}

/// The bytes of `path`; None: there is no such file. InvalidData: larger than [`MAX_FILE`].
pub(crate) fn bytes(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut out)?;
    if out.len() as u64 > MAX_FILE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Some(out))
}

fn mark(path: &Path) -> PathBuf {
    path.with_file_name(UNREAD)
}

/// Keep `path`, which did not read, under a name of its own, never over an earlier one,
/// and note that the owner is to see to it. `whole`: nothing of it reads, so it is moved;
/// else copied, for what reads to be written anew.
pub(crate) fn set_aside(path: &Path, whole: bool) -> io::Result<()> {
    let mark = mark(path);
    crate::private_file::write_atomic(&mark, &mark.with_extension("tmp"), b"")?;
    let name = format!("{}.unreadable", path.file_name().unwrap_or_default().to_string_lossy());
    let mut to = path.with_file_name(&name);
    let mut n = 0u32;
    while to.try_exists()? {
        n += 1;
        to = path.with_file_name(format!("{name}.{n}"));
    }
    if whole {
        std::fs::rename(path, to)
    } else {
        std::fs::copy(path, to).map(drop)
    }
}

/// The events of the file that read, and whether that is not all of it. None: nothing of
/// it reads. What serde says of a mistake may quote the file, so it is not passed on.
fn parse(text: &[u8]) -> Option<(Vec<OwnEvent>, bool)> {
    let mut all: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(text).ok()?;
    let entries = match all.remove("events") {
        Some(serde_json::Value::Array(entries)) => entries,
        Some(_) => return None,
        None => Vec::new(),
    };
    let had = entries.len();
    let good = |v| serde_json::from_value::<OwnEvent>(v).ok().filter(|e| !e.id.is_empty() && e.span().is_some());
    let events: Vec<OwnEvent> = entries
        .into_iter()
        .filter_map(good)
        .take(MAX_EVENTS)
        .map(|e| OwnEvent { title: title_of(&e.title), ..e })
        .collect();
    let damaged = events.len() < had;
    Some((events, damaged))
}

/// The events that read, with [`WRITE`] held. What does not is set aside first. Err: it
/// could not be, so the file must not be written over.
fn load(path: &Path) -> (Vec<OwnEvent>, io::Result<()>) {
    let text = match bytes(path) {
        Ok(Some(text)) => Some(text),
        Ok(None) => return (Vec::new(), Ok(())),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => None,
        Err(e) => {
            warn!("the owner's own events not read: {e}");
            return (Vec::new(), Err(e));
        }
    };
    let (events, whole) = match text.as_deref().and_then(parse) {
        Some((events, false)) => return (events, Ok(())),
        Some((events, true)) => (events, false),
        None => (Vec::new(), true),
    };
    warn!("{FILE_NAME} does not read, in part or whole: a copy is kept beside it");
    let mut kept = set_aside(path, whole);
    if kept.is_ok() && !whole {
        kept = write(path, &events);
    }
    if let Err(e) = &kept {
        warn!("{FILE_NAME} could not be set aside: {e}");
    }
    (events, kept)
}

fn write(path: &Path, events: &[OwnEvent]) -> io::Result<()> {
    let body = serde_json::to_vec_pretty(&Kept { events: events.to_vec() })?;
    crate::private_file::write_atomic(path, &path.with_extension("json.tmp"), &body)
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Something of this calendar did not read and the owner has not [`seen`] to it.
pub fn unread(path: &Path) -> bool {
    let _write = lock();
    load(path).1.is_err() || mark(path).exists()
}

/// Whether that was noted already: what an owner who changes the calendar now has seen.
pub fn noted(path: &Path) -> bool {
    mark(path).exists()
}

/// The owner has changed the calendar.
pub fn seen(path: &Path) {
    let _write = lock();
    if let Err(e) = std::fs::remove_file(mark(path)) {
        if e.kind() != io::ErrorKind::NotFound {
            warn!("the note of an unread calendar file stays: {e}");
        }
    }
}
/// The ones not over for longer than [`SHOWN_DAYS`], by time.
pub fn list(path: &Path, now: NaiveDateTime) -> Vec<OwnEvent> {
    let events = {
        let _write = lock();
        load(path).0
    };
    sorted(events, now)
}

fn sorted(mut events: Vec<OwnEvent>, now: NaiveDateTime) -> Vec<OwnEvent> {
    events.retain(|e| e.span().is_some_and(|s| shown(s.end, now)));
    events.sort_by(|a, b| (&a.start, &a.end, &a.id).cmp(&(&b.start, &b.end, &b.id)));
    events
}

/// When nobody can book for them.
pub fn spans(path: &Path, now: NaiveDateTime) -> Vec<Span> {
    list(path, now).iter().filter_map(OwnEvent::span).filter(|s| s.end > now).collect()
}

fn change<T>(path: &Path, now: NaiveDateTime, f: impl FnOnce(&mut Vec<OwnEvent>) -> Result<T, Bad>) -> io::Result<Result<T, Bad>> {
    let _write = lock();
    let (events, kept) = load(path);
    kept?;
    let mut events = sorted(events, now);
    let out = match f(&mut events) {
        Ok(out) => out,
        Err(bad) => return Ok(Err(bad)),
    };
    write(path, &sorted(events, now))?;
    Ok(Ok(out))
}

/// Check `event` as it would be kept.
pub fn check(event: OwnEvent, now: NaiveDateTime) -> Result<OwnEvent, Bad> {
    event.tidy(now)
}

/// Keep `event`, checked before: a new one without an id, else in the place of the one that
/// has it.
pub fn put(path: &Path, mut event: OwnEvent, now: NaiveDateTime) -> io::Result<Result<OwnEvent, Bad>> {
    change(path, now, |events| {
        if event.id.is_empty() {
            if events.len() >= MAX_EVENTS {
                return Err(Bad::Full);
            }
            event.id = uuid::Uuid::new_v4().to_string();
            events.push(event.clone());
        } else {
            *events.iter_mut().find(|e| e.id == event.id).ok_or(Bad::NotFound)? = event.clone();
        }
        Ok(event)
    })
}

pub fn remove(path: &Path, id: &str, now: NaiveDateTime) -> io::Result<Result<(), Bad>> {
    change(path, now, |events| {
        let at = events.iter().position(|e| e.id == id).ok_or(Bad::NotFound)?;
        events.remove(at);
        Ok(())
    })
}

/// The events of a backup (`text`: its file) that are not here come in; the ones that are
/// here stay as they are.
pub fn merge(path: &Path, text: &[u8], now: NaiveDateTime) -> io::Result<()> {
    let (events, _) = parse(text).ok_or(io::ErrorKind::InvalidData)?;
    let new: Vec<OwnEvent> = events.into_iter().filter_map(|e| e.tidy(now).ok()).collect();
    if new.is_empty() {
        return Ok(());
    }
    let done = change(path, now, |events| {
        for e in new {
            if events.len() < MAX_EVENTS && !events.iter().any(|had| had.id == e.id) {
                events.push(e);
            }
        }
        Ok(())
    })?;
    debug_assert!(done.is_ok());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        time(s).unwrap()
    }

    fn event(title: &str, start: &str, end: &str, all_day: bool) -> OwnEvent {
        OwnEvent { id: String::new(), title: title.into(), start: start.into(), end: end.into(), all_day }
    }

    fn file() -> PathBuf {
        path(&std::env::temp_dir().join(format!("own-events-{}", uuid::Uuid::new_v4())).join("tasks"))
    }

    fn gone(file: &Path) {
        let _ = std::fs::remove_dir_all(file.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn own_events_take_only_times_that_make_sense() {
        let now = t("2030-01-07T12:00");
        for (start, end, all_day, want) in [
            ("2030-01-08T15:00", "2030-01-08T16:00", false, Ok(("2030-01-08T15:00", "2030-01-08T16:00"))),
            // Over midnight, and the longest there is.
            ("2030-01-08T22:00", "2030-01-10T02:00", false, Ok(("2030-01-08T22:00", "2030-01-10T02:00"))),
            ("2030-01-08T10:00", "2030-02-08T10:00", false, Ok(("2030-01-08T10:00", "2030-02-08T10:00"))),
            ("2030-01-08T10:00", "2030-02-08T10:01", false, Err(Bad::Long)),
            // Whole days, however the hours were sent.
            ("2030-01-08T00:00", "2030-01-09T00:00", true, Ok(("2030-01-08T00:00", "2030-01-09T00:00"))),
            ("2030-01-08T09:00", "2030-01-08T10:00", true, Ok(("2030-01-08T00:00", "2030-01-09T00:00"))),
            ("2030-01-08T00:00", "2030-02-08T00:00", true, Ok(("2030-01-08T00:00", "2030-02-08T00:00"))),
            ("2030-01-08T00:00", "2030-02-09T00:00", true, Err(Bad::Long)),
            // Earlier this month is history that may be put down; long ago is a mistake.
            ("2030-01-01T10:00", "2030-01-01T11:00", false, Ok(("2030-01-01T10:00", "2030-01-01T11:00"))),
            ("2029-11-01T10:00", "2029-11-01T11:00", false, Err(Bad::Time)),
            ("2036-01-08T10:00", "2036-01-08T11:00", false, Err(Bad::Time)),
            ("2030-01-08T16:00", "2030-01-08T16:00", false, Err(Bad::Time)),
            ("2030-01-08T16:00", "2030-01-08T15:00", false, Err(Bad::Time)),
            ("2030-01-08 15:00", "2030-01-08T16:00", false, Err(Bad::Time)),
            ("2030-1-8T15:00", "2030-01-08T16:00", false, Err(Bad::Time)),
            ("", "", true, Err(Bad::Time)),
            ("2030-02-30T10:00", "2030-03-01T10:00", false, Err(Bad::Time)),
        ] {
            let got = check(event("", start, end, all_day), now);
            assert_eq!(got.as_ref().map(|e| (e.start.as_str(), e.end.as_str())).map_err(|b| *b), want, "{start} {end} {all_day}");
        }
    }

    #[test]
    fn own_events_keep_a_title_of_eighty_letters_on_one_line() {
        let now = t("2030-01-07T12:00");
        let title = |raw: &str| check(event(raw, "2030-01-08T15:00", "2030-01-08T16:00", false), now).unwrap().title;
        assert_eq!(title("  看牙\n醫生\t"), "看牙 醫生");
        assert_eq!(title(""), "");
        for letter in ["牙", "é", "👩‍👩‍👧", "ก็"] {
            let long = title(&letter.repeat(TITLE_MAX + 5));
            assert_eq!(long, letter.repeat(TITLE_MAX.min(TITLE_BYTES / letter.len())), "{letter}");
        }
    }

    #[test]
    fn own_events_are_added_changed_and_taken_out() {
        let (file, now) = (file(), t("2030-01-07T12:00"));
        assert!(list(&file, now).is_empty() && spans(&file, now).is_empty());
        let later = put(&file, event("Dentist", "2030-01-09T15:00", "2030-01-09T16:00", false), now).unwrap().unwrap();
        let first = put(&file, event("", "2030-01-08T09:00", "2030-01-08T10:00", false), now).unwrap().unwrap();
        assert_eq!(list(&file, now), vec![first.clone(), later.clone()]);
        let moved = OwnEvent { start: "2030-01-07T15:00".into(), end: "2030-01-07T16:00".into(), ..later.clone() };
        assert_eq!(put(&file, moved.clone(), now).unwrap(), Ok(moved.clone()));
        assert_eq!(list(&file, now), vec![moved.clone(), first.clone()]);
        assert_eq!(put(&file, OwnEvent { id: "nobody".into(), ..moved.clone() }, now).unwrap(), Err(Bad::NotFound));
        // Over: it takes no time, is listed for a month, and then goes with the next write.
        let after = t("2030-01-07T16:00");
        assert_eq!((spans(&file, after).len(), list(&file, after).len()), (1, 2));
        assert_eq!(list(&file, t("2030-02-06T16:00")), vec![first.clone()]);
        remove(&file, &first.id, t("2030-02-06T16:00")).unwrap().unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("Dentist"));
        assert_eq!(remove(&file, &first.id, now).unwrap(), Err(Bad::NotFound));
        gone(&file);
    }

    #[test]
    fn own_events_have_a_limit_and_one_there_can_still_change() {
        let (file, now) = (file(), t("2030-01-07T12:00"));
        let one = OwnEvent { id: "0".into(), ..event("", "2030-01-08T09:00", "2030-01-08T10:00", false) };
        let all = Kept { events: (0..MAX_EVENTS).map(|n| OwnEvent { id: n.to_string(), ..one.clone() }).collect() };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, serde_json::to_vec(&all).unwrap()).unwrap();
        assert_eq!(put(&file, OwnEvent { id: String::new(), ..one.clone() }, now).unwrap(), Err(Bad::Full));
        assert!(put(&file, one, now).unwrap().is_ok());
        gone(&file);
    }

    #[test]
    fn own_events_of_a_broken_file_are_set_aside_and_never_quoted() {
        assert!(parse(br#"{"events": "Secret clinic"}"#).is_none());
        let (file, now) = (file(), t("2030-01-07T12:00"));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, r#"{"events": "Secret clinic"}"#).unwrap();
        assert!(list(&file, now).is_empty());
        let kept = put(&file, event("Secret clinic", "2030-01-08T09:00", "2030-01-08T10:00", false), now).unwrap().unwrap();
        assert!(!format!("{kept:?}").contains("Secret"));
        assert_eq!(list(&file, now).len(), 1);
        assert!(std::fs::read_to_string(file.with_extension("json.unreadable")).unwrap().contains("Secret"));
        gone(&file);
    }

    fn copies(file: &Path) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.file_name().to_string_lossy().contains(".unreadable"))
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .collect();
        all.sort();
        all
    }

    fn entry(id: &str, start: &str, end: &str) -> serde_json::Value {
        serde_json::json!({ "id": id, "title": "Secret", "start": start, "end": end })
    }

    fn written(file: &Path, events: &[serde_json::Value]) -> String {
        let body = serde_json::json!({ "events": events }).to_string();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, &body).unwrap();
        body
    }

    #[test]
    fn own_events_that_do_not_read_are_left_out_one_by_one() {
        let (file, now) = (file(), t("2030-01-07T12:00"));
        let bad = [
            entry("good", "2030-01-08T09:00", "2030-01-08T10:00"),
            entry("", "2030-01-08T11:00", "2030-01-08T12:00"),
            entry("text", "soon", "later"),
            entry("far", "2030-01-08T11:00", "+262143-12-31T23:59"),
            entry("old", "1899-01-08T11:00", "2030-01-08T12:00"),
            serde_json::json!(7),
        ];
        let first = written(&file, &bad);
        let ids = |file: &Path| list(file, now).into_iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(ids(&file), ["good"]);
        assert_eq!(ids(&file), ["good"]);
        assert_eq!(copies(&file), vec![first.clone()]);
        let second = written(&file, &bad[..2]);
        assert_eq!(ids(&file), ["good"]);
        let mut both = vec![first, second];
        both.sort();
        assert_eq!(copies(&file), both);
        gone(&file);
    }

    #[test]
    fn own_events_read_no_more_than_the_limits() {
        let now = t("2030-01-07T12:00");
        let many: Vec<_> = (0..MAX_EVENTS + 1).map(|n| entry(&n.to_string(), "2030-01-08T09:00", "2030-01-08T10:00")).collect();
        let many_file = file();
        let body = written(&many_file, &many);
        assert_eq!(list(&many_file, now).len(), MAX_EVENTS);
        assert_eq!(copies(&many_file), vec![body]);
        gone(&many_file);
        let big = file();
        let mut one = entry("big", "2030-01-08T09:00", "2030-01-08T10:00");
        one["title"] = "x".repeat(5 << 20).into();
        let body = written(&big, &[one]);
        assert!(list(&big, now).is_empty());
        assert_eq!(copies(&big), vec![body]);
        gone(&big);
    }

    #[test]
    fn own_events_keep_titles_within_bytes_and_whole_letters() {
        let now = t("2030-01-07T12:00");
        // Chinese, Japanese, Korean, Thai, Arabic, combining marks, joined emoji.
        for letter in ["\u{9f98}", "\u{3042}", "\u{d55c}", "\u{e01}\u{e49}", "\u{628}\u{64e}\u{651}", "e\u{301}\u{302}\u{303}\u{304}\u{305}", "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}\u{200d}\u{1f466}"] {
            let want = letter.repeat(TITLE_MAX.min(TITLE_BYTES / letter.len()));
            let raw = letter.repeat(TITLE_MAX + 5);
            assert_eq!(check(event(&raw, "2030-01-08T15:00", "2030-01-08T16:00", false), now).unwrap().title, want, "{letter}");
            let kept = file();
            let mut one = entry("a", "2030-01-08T09:00", "2030-01-08T10:00");
            one["title"] = raw.into();
            written(&kept, &[one]);
            assert_eq!(list(&kept, now)[0].title, want, "{letter}");
            gone(&kept);
        }
    }

    #[test]
    fn own_events_of_a_backup_come_in_but_for_the_ones_that_do_not_read() {
        let (file, now) = (file(), t("2030-01-07T12:00"));
        let text = serde_json::json!({ "events": [
            entry("good", "2030-01-08T09:00", "2030-01-08T10:00"),
            entry("far", "2030-01-08T11:00", "+262143-12-31T23:59"),
            { "id": 5 },
        ] });
        merge(&file, text.to_string().as_bytes(), now).unwrap();
        assert_eq!(list(&file, now).into_iter().map(|e| e.id).collect::<Vec<_>>(), ["good"]);
        gone(&file);
    }
}
