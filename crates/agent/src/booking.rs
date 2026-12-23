//! Booking rules: which times a caller may be offered. No I/O and no clock —
//! busy times and `now` are passed in, all in the phone's local time.

use std::collections::BTreeSet;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings_store::RuntimeSettings;

/// Kept between now and a booking while `appointment_min_notice_minutes` is 0.
pub const DEFAULT_NOTICE_MINUTES: u32 = 30;
/// Holds and upcoming bookings one caller number may have at a time.
pub const MAX_PER_NUMBER: usize = 3;
/// Times offered at once.
pub const MAX_OPTIONS: usize = 3;
/// Rows of `appointment_hours` kept.
pub const MAX_HOURS_ROWS: usize = 14;
/// Days of the calendar read at a time: every weekday once.
const SEARCH_DAYS: i64 = 7;
/// Spacing of the times offered; a shorter booking uses its own length.
const STEP_MINUTES: u32 = 30;

/// One row of `appointment_hours`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    /// Weekdays, `1` (Monday) to `7` (Sunday).
    pub days: String,
    /// `HH:MM`.
    pub from: String,
    /// `HH:MM`, later than `from`; `00:00` is the end of the day.
    pub to: String,
}

pub fn default_hours() -> Vec<Hours> {
    vec![Hours { days: "12345".into(), from: "09:00".into(), to: "15:00".into() }]
}

/// Minutes of the day of a `HH:MM` text.
fn minute_of_day(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Hours {
    /// Start and end in minutes of the day.
    fn minutes(&self) -> Option<(u32, u32)> {
        let from = minute_of_day(&self.from)?;
        let to = match minute_of_day(&self.to)? {
            0 => 24 * 60,
            m => m,
        };
        (to > from).then_some((from, to))
    }

    fn clean(&self) -> Option<Hours> {
        let days: BTreeSet<char> = self.days.trim().chars().collect();
        if days.is_empty() || !days.iter().all(|d| ('1'..='7').contains(d)) {
            return None;
        }
        self.minutes()?;
        Some(Hours { days: days.into_iter().collect(), from: self.from.clone(), to: self.to.clone() })
    }
}

/// `appointment_hours` as stored: rows that make no sense are dropped, at most
/// [`MAX_HOURS_ROWS`] are kept, and none left means the default. Overlapping
/// rows stay as written; [`windows`] joins them.
pub fn sanitize_hours(rows: &[Hours]) -> Vec<Hours> {
    let out: Vec<Hours> = rows.iter().filter_map(Hours::clean).take(MAX_HOURS_ROWS).collect();
    if out.is_empty() {
        default_hours()
    } else {
        out
    }
}

/// [`sanitize_hours`] of a JSON list; `None` for anything that is not a list.
pub fn hours_from_value(v: &Value) -> Option<Vec<Hours>> {
    let rows: Vec<Hours> = v.as_array()?.iter().filter_map(|r| Hours::deserialize(r).ok()).collect();
    Some(sanitize_hours(&rows))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub hours: Vec<Hours>,
    /// Length of every booking.
    pub minutes: u32,
    /// Kept free before and after other events and holds.
    pub buffer: u32,
    /// 0 = not set ([`DEFAULT_NOTICE_MINUTES`]).
    pub min_notice: u32,
    /// The last day that can be booked, counted from today.
    pub horizon_days: u32,
}

impl Rules {
    pub fn from_settings(rt: &RuntimeSettings) -> Rules {
        Rules {
            hours: rt.appointment_hours.clone(),
            minutes: rt.appointment_minutes,
            buffer: rt.appointment_buffer_minutes,
            min_notice: rt.appointment_min_notice_minutes,
            horizon_days: rt.appointment_horizon_days,
        }
    }

    fn length(&self) -> Duration {
        Duration::minutes(i64::from(self.minutes))
    }

    /// The booking that starts at `start`.
    pub fn slot(&self, start: NaiveDateTime) -> Span {
        Span { start, end: start + self.length() }
    }

    /// `range` and the gap on both sides of it: what has to be read to judge
    /// the times in it.
    pub fn with_gap(&self, range: Span) -> Span {
        let gap = Duration::minutes(i64::from(self.buffer));
        Span { start: range.start - gap, end: range.end + gap }
    }

    fn notice(&self) -> Duration {
        let m = if self.min_notice == 0 { DEFAULT_NOTICE_MINUTES } else { self.min_notice };
        Duration::minutes(i64::from(m))
    }

    fn last_day(&self, now: NaiveDateTime) -> NaiveDate {
        now.date() + Duration::days(i64::from(self.horizon_days))
    }
}

/// From `start` up to, not including, `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
}

impl Span {
    /// Touching spans do not overlap.
    pub fn overlaps(&self, other: &Span) -> bool {
        self.start < other.end && other.start < self.end
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Free(Span),
    OutsideHours,
    /// Taken, held, time off or past the last day; which one is not told apart.
    NotAvailable,
    TooSoon,
    /// The calendar could not be read; for the reader of it, [`judge`] never
    /// says so.
    Unavailable,
}

/// A part of the day the caller named ("tonight", 早上, 午後…), sent as
/// `period` so a time on the wrong side of the clock is caught: "eight
/// tonight" sent as 08:00, "three this afternoon" as 03:00.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Morning,
    Afternoon,
    Evening,
    Night,
}

impl Period {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "morning" => Some(Self::Morning),
            "afternoon" | "noon" => Some(Self::Afternoon),
            "evening" | "tonight" => Some(Self::Evening),
            "night" => Some(Self::Night),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Morning => "morning",
            Self::Afternoon => "afternoon",
            Self::Evening => "evening",
            Self::Night => "night",
        }
    }

    /// The start hours that fit. Generous and overlapping: languages and people
    /// draw the lines differently, and only a twelve-hour slip is to be caught.
    pub fn hours(self) -> (u32, u32) {
        match self {
            Self::Morning => (4, 12),
            Self::Afternoon => (11, 18),
            Self::Evening => (16, 23),
            Self::Night => (18, 4),
        }
    }

    pub fn fits(self, hour: u32) -> bool {
        let (from, to) = self.hours();
        if from <= to {
            (from..=to).contains(&hour)
        } else {
            hour >= from || hour <= to
        }
    }
}

/// The bookable stretches of `date`: overlapping and touching rows joined.
pub fn windows(hours: &[Hours], date: NaiveDate) -> Vec<Span> {
    let day = char::from_digit(date.weekday().number_from_monday(), 10);
    let mut rows: Vec<(u32, u32)> = hours
        .iter()
        .filter(|h| day.is_some_and(|d| h.days.contains(d)))
        .filter_map(Hours::minutes)
        .collect();
    rows.sort_unstable();
    let mut joined: Vec<(u32, u32)> = Vec::new();
    for (from, to) in rows {
        match joined.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    let at = |m: u32| date.and_time(NaiveTime::MIN) + Duration::minutes(i64::from(m));
    joined.into_iter().map(|(from, to)| Span { start: at(from), end: at(to) }).collect()
}

/// Whether `want.start` can be booked. The length is always `r.minutes`;
/// `want.end` is not used. The whole booking must lie inside one stretch of
/// [`windows`]; the buffer applies to `busy` and `holds`, not to `closed`. Too
/// soon comes before taken: the answer for a time that near must not tell
/// whether the owner has something on.
pub fn judge(r: &Rules, want: Span, busy: &[Span], holds: &[Span], closed: &[Span], now: NaiveDateTime) -> Verdict {
    let slot = Span { start: want.start, end: want.start + r.length() };
    // Time off answers the same for any time of it, the near ones too.
    if closed.iter().any(|c| slot.overlaps(c)) {
        return Verdict::NotAvailable;
    }
    if !windows(&r.hours, slot.start.date())
        .iter()
        .any(|w| w.start <= slot.start && slot.end <= w.end)
    {
        return Verdict::OutsideHours;
    }
    if slot.start < now + r.notice() {
        return Verdict::TooSoon;
    }
    let buffer = Duration::minutes(i64::from(r.buffer));
    let padded = Span { start: slot.start - buffer, end: slot.end + buffer };
    if slot.start.date() > r.last_day(now) || busy.iter().chain(holds).any(|b| padded.overlaps(b)) {
        return Verdict::NotAvailable;
    }
    Verdict::Free(slot)
}

/// Every time of `date` that could be offered, in order.
fn openings(r: &Rules, date: NaiveDate, busy: &[Span], holds: &[Span], closed: &[Span], now: NaiveDateTime) -> Vec<Span> {
    let step = Duration::minutes(i64::from(r.minutes.clamp(1, STEP_MINUTES)));
    let mut out = Vec::new();
    for w in windows(&r.hours, date) {
        let mut start = w.start;
        while start + r.length() <= w.end {
            let want = Span { start, end: start + r.length() };
            if let Verdict::Free(slot) = judge(r, want, busy, holds, closed, now) {
                out.push(slot);
            }
            start += step;
        }
    }
    out
}

/// Up to [`MAX_OPTIONS`] of `list`, far apart: the first, the middle, the last.
fn spread(list: &[Span]) -> Vec<Span> {
    if list.len() <= MAX_OPTIONS {
        return list.to_vec();
    }
    vec![list[0], list[list.len() / 2], list[list.len() - 1]]
}

/// The day a search starts on: the one asked for, never before today.
fn target_day(want: Option<NaiveDateTime>, day: Option<NaiveDate>, now: NaiveDateTime) -> NaiveDate {
    want.map(|w| w.date()).or(day).unwrap_or(now.date()).max(now.date())
}

/// [`alternatives`], looking no further than `last`.
#[allow(clippy::too_many_arguments)]
fn options(
    r: &Rules,
    want: Option<NaiveDateTime>,
    day: Option<NaiveDate>,
    period: Option<Period>,
    busy: &[Span],
    holds: &[Span],
    closed: &[Span],
    now: NaiveDateTime,
    last: NaiveDate,
) -> Vec<Span> {
    let first = target_day(want, day, now);
    let on = |date: NaiveDate| openings(r, date, busy, holds, closed, now);
    let preferred = |list: Vec<Span>| {
        let fit: Vec<Span> = list
            .iter()
            .copied()
            .filter(|s| period.is_some_and(|p| p.fits(s.start.hour())))
            .collect();
        if fit.is_empty() {
            list
        } else {
            fit
        }
    };
    let mut out: Vec<Span> = Vec::new();
    let mut date = first;
    if first <= last {
        match want {
            Some(w) => {
                let list = on(first);
                out.extend(list.iter().rev().find(|s| s.start < w).copied());
                out.extend(list.iter().find(|s| s.start > w).copied());
                date += Duration::days(1);
            }
            None if day.is_some() => {
                let list = preferred(on(first));
                if !list.is_empty() {
                    return spread(&list);
                }
                date += Duration::days(1);
            }
            None => {}
        }
    }
    while out.len() < MAX_OPTIONS && date <= last {
        let pick = match want {
            Some(w) => on(date)
                .into_iter()
                .min_by_key(|s| (s.start.time() - w.time()).num_seconds().abs()),
            None => preferred(on(date)).into_iter().next(),
        };
        out.extend(pick);
        date += Duration::days(1);
    }
    out
}

/// Other times to offer, at most [`MAX_OPTIONS`].
///
/// With `want`: the nearest before and after it that day, then from each
/// following day the one closest to the same time of day. With only `day`:
/// times of that day (in `period` when it has any), else one from each
/// following day.
#[allow(clippy::too_many_arguments)]
pub fn alternatives(
    r: &Rules,
    want: Option<NaiveDateTime>,
    day: Option<NaiveDate>,
    period: Option<Period>,
    busy: &[Span],
    holds: &[Span],
    closed: &[Span],
    now: NaiveDateTime,
) -> Vec<Span> {
    options(r, want, day, period, busy, holds, closed, now, r.last_day(now))
}

/// [`alternatives`] from the days the calendar was read for: `busy` covers up
/// to `read_to` ([`next_search`]). A day not read never counts as open.
#[allow(clippy::too_many_arguments)]
pub fn alternatives_read(
    r: &Rules,
    want: Option<NaiveDateTime>,
    day: Option<NaiveDate>,
    period: Option<Period>,
    read_to: NaiveDateTime,
    busy: &[Span],
    holds: &[Span],
    closed: &[Span],
    now: NaiveDateTime,
) -> Vec<Span> {
    let last = (read_to.date() - Duration::days(1)).min(r.last_day(now));
    options(r, want, day, period, busy, holds, closed, now, last)
}

/// The first [`MAX_OPTIONS`] times that can be booked and do not overlap each
/// other, from the days `busy` covers (up to `read_to`).
pub fn next_openings(r: &Rules, read_to: NaiveDateTime, busy: &[Span], holds: &[Span], closed: &[Span], now: NaiveDateTime) -> Vec<Span> {
    let last = (read_to.date() - Duration::days(1)).min(r.last_day(now));
    let mut out: Vec<Span> = Vec::new();
    let mut date = now.date();
    while out.len() < MAX_OPTIONS && date <= last {
        for s in openings(r, date, busy, holds, closed, now) {
            if out.len() < MAX_OPTIONS && out.last().is_none_or(|l| l.end <= s.start) {
                out.push(s);
            }
        }
        date += Duration::days(1);
    }
    out
}

/// What to read from the calendar next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Search {
    /// Enough was read, or nothing is left to read.
    Enough,
    Read(Span),
}

/// The calendar is read [`SEARCH_DAYS`] days at a time from the day asked for,
/// until there are [`MAX_OPTIONS`] times to offer (with only a day: any on that
/// day) or the last day is reached. `read_to`: the end of what `busy` covers,
/// `None` before the first read.
#[allow(clippy::too_many_arguments)]
pub fn next_search(
    r: &Rules,
    want: Option<NaiveDateTime>,
    day: Option<NaiveDate>,
    period: Option<Period>,
    read_to: Option<NaiveDateTime>,
    busy: &[Span],
    holds: &[Span],
    closed: &[Span],
    now: NaiveDateTime,
) -> Search {
    let first = target_day(want, day, now);
    let end = (r.last_day(now) + Duration::days(1)).and_time(NaiveTime::MIN);
    let from = read_to.unwrap_or_else(|| first.and_time(NaiveTime::MIN));
    if from >= end {
        return Search::Enough;
    }
    if read_to.is_some() {
        let found = options(r, want, day, period, busy, holds, closed, now, from.date() - Duration::days(1));
        let asked_day_has_some = want.is_none() && day.is_some() && found.first().is_some_and(|s| s.start.date() == first);
        if found.len() >= MAX_OPTIONS || asked_day_has_some {
            return Search::Enough;
        }
    }
    Search::Read(Span { start: from, end: end.min(from + Duration::days(SEARCH_DAYS)) })
}

/// A caller number as holds are counted by: the same number however it is
/// written. `None` for a hidden one and for anything that is no whole number
/// (too short, all zeros, `-1`…), which a caller could vary at will; all of
/// those count together.
pub fn number_key(caller_id: &str, region: Option<&str>) -> Option<String> {
    use crate::phone_region::{calling_code, canonical_e164, normalize};
    let id = caller_id.trim();
    if id.starts_with('-') || crate::is_unknown_or_hidden_caller(id) {
        return None;
    }
    // Read once more without its trunk zeros: too little may be left.
    let n = normalize(&canonical_e164(id, region)?, None)?;
    let national = n.e164.strip_prefix('+')?.strip_prefix(calling_code(n.country)?)?;
    national.bytes().any(|b| b != b'0').then(|| n.e164.clone())
}

/// A time kept for a caller until the owner answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hold {
    pub tag: String,
    /// [`number_key`].
    pub number: Option<String>,
    pub span: Span,
    pub until: NaiveDateTime,
}

/// When a hold made `now` for `start` ends: after `hold_minutes`, or at
/// `start` when that comes first.
pub fn hold_until(now: NaiveDateTime, hold_minutes: u32, start: NaiveDateTime) -> NaiveDateTime {
    start.min(now + Duration::minutes(i64::from(hold_minutes)))
}

/// How long before a hold ends the owner is reminded of it; half its time when
/// it lasts less than twice that.
const REMIND_BEFORE_MINUTES: i64 = 120;
/// No reminder from this hour on, up to [`DAY_FROM_HOUR`].
const NIGHT_FROM_HOUR: u32 = 21;
const DAY_FROM_HOUR: u32 = 8;
/// One that would fall in the night goes out at this hour before it, or at
/// [`DAY_FROM_HOUR`] after it.
const EVENING_HOUR: u32 = 20;

pub fn at_night(t: NaiveDateTime) -> bool {
    t.hour() >= NIGHT_FROM_HOUR || t.hour() < DAY_FROM_HOUR
}

/// When to remind the owner of a hold made `now` that ends at `until`. None: no
/// time by day is left before it ends.
pub fn remind_at(now: NaiveDateTime, until: NaiveDateTime) -> Option<NaiveDateTime> {
    let before = Duration::minutes(REMIND_BEFORE_MINUTES);
    let length = until - now;
    let at = if length < before * 2 { now + length / 2 } else { until - before };
    let at = at.with_second(0)?;
    if !at_night(at) {
        return (at > now && at < until).then_some(at);
    }
    let evening = if at.hour() >= NIGHT_FROM_HOUR { at.date() } else { at.date() - Duration::days(1) };
    let mut near = [evening.and_hms_opt(EVENING_HOUR, 0, 0)?, (evening + Duration::days(1)).and_hms_opt(DAY_FROM_HOUR, 0, 0)?];
    near.sort_by_key(|t| (*t - at).num_seconds().abs());
    near.into_iter().find(|t| *t > now && *t < until)
}

#[derive(Debug, Clone, Default)]
pub struct Holds(Vec<Hold>);

impl Holds {
    /// Takes the place of a hold with the same tag.
    pub fn put(&mut self, hold: Hold) {
        self.release(&hold.tag);
        self.0.push(hold);
    }

    pub fn release(&mut self, tag: &str) {
        self.0.retain(|h| h.tag != tag);
    }

    pub fn expire(&mut self, now: NaiveDateTime) {
        self.0.retain(|h| h.until > now);
    }

    fn active<'a>(&'a self, now: NaiveDateTime, except: Option<&'a str>) -> impl Iterator<Item = &'a Hold> {
        self.0.iter().filter(move |h| h.until > now && Some(h.tag.as_str()) != except)
    }

    /// Held times, without the one tagged `except` (the booking being changed).
    pub fn spans(&self, now: NaiveDateTime, except: Option<&str>) -> Vec<Span> {
        self.active(now, except).map(|h| h.span).collect()
    }

    /// [`Self::spans`] without any of the ones tagged `except`.
    pub fn spans_without(&self, now: NaiveDateTime, except: &[String]) -> Vec<Span> {
        self.active(now, None).filter(|h| !except.contains(&h.tag)).map(|h| h.span).collect()
    }

    /// The number the hold tagged `tag` counts for (None: no such hold).
    pub fn number_of(&self, tag: &str) -> Option<Option<String>> {
        self.0.iter().find(|h| h.tag == tag).map(|h| h.number.clone())
    }

    /// Whether `number` already has [`MAX_PER_NUMBER`] holds and upcoming
    /// bookings; `booked`: (tag, number, time) of the bookings. A tag counts
    /// once, the ones in `except` not at all.
    pub fn at_limit(
        &self,
        booked: &[(String, Option<String>, Span)],
        number: Option<&str>,
        except: &[String],
        now: NaiveDateTime,
    ) -> bool {
        let mut tags: BTreeSet<&str> = self
            .active(now, None)
            .filter(|h| h.number.as_deref() == number && !except.contains(&h.tag))
            .map(|h| h.tag.as_str())
            .collect();
        tags.extend(
            booked
                .iter()
                .filter(|(tag, n, span)| n.as_deref() == number && span.end > now && !except.contains(tag))
                .map(|(tag, _, _)| tag.as_str()),
        );
        tags.len() >= MAX_PER_NUMBER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// January 2030; the 7th is a Monday.
    fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
        date(day).and_hms_opt(h, m, 0).unwrap()
    }

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2030, 1, day).unwrap()
    }

    fn span(day: u32, from: (u32, u32), to: (u32, u32)) -> Span {
        Span { start: at(day, from.0, from.1), end: at(day, to.0, to.1) }
    }

    fn hour(day: u32, h: u32, m: u32) -> Span {
        Span { start: at(day, h, m), end: at(day, h, m) + Duration::hours(1) }
    }

    fn row(days: &str, from: &str, to: &str) -> Hours {
        Hours { days: days.into(), from: from.into(), to: to.into() }
    }

    fn rules() -> Rules {
        Rules { hours: default_hours(), minutes: 60, buffer: 0, min_notice: 0, horizon_days: 30 }
    }

    /// Friday before the week the tests book in.
    fn now() -> NaiveDateTime {
        at(4, 8, 0)
    }

    fn check(r: &Rules, want: NaiveDateTime, busy: &[Span], now: NaiveDateTime) -> Verdict {
        judge(r, Span { start: want, end: want }, busy, &[], &[], now)
    }

    fn starts(list: &[Span]) -> Vec<NaiveDateTime> {
        list.iter().map(|s| s.start).collect()
    }

    #[test]
    fn a_booking_must_end_inside_the_hours() {
        let r = rules();
        assert_eq!(check(&r, at(7, 14, 0), &[], now()), Verdict::Free(hour(7, 14, 0)));
        assert_eq!(check(&r, at(7, 14, 1), &[], now()), Verdict::OutsideHours);
        assert_eq!(check(&r, at(7, 9, 0), &[], now()), Verdict::Free(hour(7, 9, 0)));
        assert_eq!(check(&r, at(7, 8, 59), &[], now()), Verdict::OutsideHours);
        // The length is the rules', whatever end was asked for.
        let want = span(7, (10, 0), (14, 0));
        assert_eq!(judge(&r, want, &[], &[], &[], now()), Verdict::Free(hour(7, 10, 0)));
    }

    #[test]
    fn overlapping_and_touching_rows_are_one_stretch() {
        for rows in [
            vec![row("1", "09:00", "12:00"), row("1", "12:00", "15:00")],
            vec![row("1", "11:00", "15:00"), row("1", "09:00", "12:30")],
        ] {
            assert_eq!(windows(&rows, date(7)), vec![span(7, (9, 0), (15, 0))]);
            let r = Rules { hours: rows, ..rules() };
            assert_eq!(check(&r, at(7, 11, 30), &[], now()), Verdict::Free(hour(7, 11, 30)));
        }
        let split = vec![row("1", "09:00", "12:00"), row("1", "13:00", "15:00")];
        assert_eq!(windows(&split, date(7)).len(), 2);
        let r = Rules { hours: split, ..rules() };
        assert_eq!(check(&r, at(7, 11, 30), &[], now()), Verdict::OutsideHours);
        let late = vec![row("1", "22:00", "00:00")];
        assert_eq!(windows(&late, date(7))[0].end, at(8, 0, 0));
    }

    #[test]
    fn only_the_listed_weekdays_are_bookable() {
        let r = rules();
        assert_eq!(check(&r, at(12, 10, 0), &[], now()), Verdict::OutsideHours); // Saturday
        assert_eq!(check(&r, at(13, 10, 0), &[], now()), Verdict::OutsideHours); // Sunday
        let weekend = Rules { hours: vec![row("67", "09:00", "15:00")], ..rules() };
        assert_eq!(check(&weekend, at(13, 10, 0), &[], now()), Verdict::Free(hour(13, 10, 0)));
        assert_eq!(check(&weekend, at(7, 10, 0), &[], now()), Verdict::OutsideHours);
    }

    #[test]
    fn buffer_keeps_a_gap_and_touching_is_not_overlapping() {
        let busy = [span(7, (11, 0), (12, 0))];
        let r = rules();
        assert_eq!(check(&r, at(7, 10, 0), &busy, now()), Verdict::Free(hour(7, 10, 0)));
        assert_eq!(check(&r, at(7, 12, 0), &busy, now()), Verdict::Free(hour(7, 12, 0)));
        assert_eq!(check(&r, at(7, 10, 1), &busy, now()), Verdict::NotAvailable);
        let r = Rules { buffer: 15, ..rules() };
        assert_eq!(check(&r, at(7, 10, 0), &busy, now()), Verdict::NotAvailable);
        assert_eq!(check(&r, at(7, 12, 0), &busy, now()), Verdict::NotAvailable);
        assert_eq!(check(&r, at(7, 9, 45), &busy, now()), Verdict::Free(hour(7, 9, 45)));
        assert_eq!(check(&r, at(7, 12, 15), &busy, now()), Verdict::Free(hour(7, 12, 15)));
        // No buffer at the edges of the hours.
        assert_eq!(check(&r, at(7, 14, 0), &busy, now()), Verdict::Free(hour(7, 14, 0)));
    }

    #[test]
    fn notice_is_half_an_hour_until_one_is_set() {
        let now = at(7, 9, 0);
        let unset = rules();
        assert_eq!(check(&unset, at(7, 9, 29), &[], now), Verdict::TooSoon);
        assert_eq!(check(&unset, at(7, 9, 30), &[], now), Verdict::Free(hour(7, 9, 30)));
        let ten = Rules { min_notice: 10, ..rules() };
        assert_eq!(check(&ten, at(7, 9, 9), &[], now), Verdict::TooSoon);
        assert_eq!(check(&ten, at(7, 9, 10), &[], now), Verdict::Free(hour(7, 9, 10)));
        let two_hours = Rules { min_notice: 120, ..rules() };
        assert_eq!(check(&two_hours, at(7, 10, 59), &[], now), Verdict::TooSoon);
        assert_eq!(check(&two_hours, at(7, 11, 0), &[], now), Verdict::Free(hour(7, 11, 0)));
        // Free or taken, a time that near gets the same answer.
        assert_eq!(check(&two_hours, at(7, 10, 0), &[span(7, (10, 0), (11, 0))], now), Verdict::TooSoon);
        assert_eq!(check(&two_hours, at(7, 11, 0), &[span(7, (11, 0), (12, 0))], now), Verdict::NotAvailable);
    }

    #[test]
    fn the_last_bookable_day() {
        let r = Rules { horizon_days: 3, ..rules() };
        assert_eq!(check(&r, at(7, 10, 0), &[], now()), Verdict::Free(hour(7, 10, 0)));
        assert_eq!(check(&r, at(8, 10, 0), &[], now()), Verdict::NotAvailable);
        assert!(alternatives(&r, Some(at(8, 10, 0)), None, None, &[], &[], &[], now()).is_empty());
    }

    #[test]
    fn time_off_and_holds_are_not_available() {
        let r = rules();
        let off = [Span { start: at(7, 0, 0), end: at(8, 0, 0) }];
        let want = hour(7, 10, 0);
        assert_eq!(judge(&r, want, &[], &[], &off, now()), Verdict::NotAvailable);
        assert_eq!(judge(&r, hour(8, 9, 0), &[], &[], &off, now()), Verdict::Free(hour(8, 9, 0)));
        assert_eq!(judge(&r, want, &[], &[want], &[], now()), Verdict::NotAvailable);
        // A time too near or outside the hours of a day off answers like the rest of it.
        for near in [hour(7, 9, 0), hour(7, 20, 0)] {
            assert_eq!(judge(&r, near, &[], &[], &off, at(7, 8, 50)), Verdict::NotAvailable);
        }
        // The times offered instead are not of a day off.
        let got = alternatives(&r, Some(at(7, 10, 0)), None, None, &[], &[], &off, now());
        assert_eq!(starts(&got), vec![at(8, 10, 0), at(9, 10, 0), at(10, 10, 0)]);
        let got = next_openings(&r, at(14, 0, 0), &[], &[], &off, now());
        assert!(!got.is_empty() && got.iter().all(|s| !s.overlaps(&off[0])), "{got:?}");
    }

    #[test]
    fn a_taken_time_gets_three_others() {
        let r = rules();
        let busy = [span(7, (11, 0), (12, 0))];
        let got = alternatives(&r, Some(at(7, 11, 0)), None, None, &busy, &[], &[], now());
        assert_eq!(starts(&got), vec![at(7, 10, 0), at(7, 12, 0), at(8, 11, 0)]);
        // The whole day taken: the same time of day on the following days.
        let full = [span(7, (9, 0), (15, 0))];
        let got = alternatives(&r, Some(at(7, 11, 0)), None, None, &full, &[], &[], now());
        assert_eq!(starts(&got), vec![at(8, 11, 0), at(9, 11, 0), at(10, 11, 0)]);
    }

    #[test]
    fn a_day_alone_gets_times_far_apart() {
        let r = rules();
        let got = alternatives(&r, None, Some(date(7)), None, &[], &[], &[], now());
        assert_eq!(starts(&got), vec![at(7, 9, 0), at(7, 11, 30), at(7, 14, 0)]);
        // A full day: one from each following day.
        let full = [span(7, (9, 0), (15, 0))];
        let got = alternatives(&r, None, Some(date(7)), None, &full, &[], &[], now());
        assert_eq!(starts(&got), vec![at(8, 9, 0), at(9, 9, 0), at(10, 9, 0)]);
    }

    #[test]
    fn a_part_of_the_day_is_offered_first() {
        let r = rules();
        let day = Some(date(7));
        let got = alternatives(&r, None, day, Some(Period::Afternoon), &[], &[], &[], now());
        assert_eq!(starts(&got), vec![at(7, 11, 0), at(7, 12, 30), at(7, 14, 0)]);
        let got = alternatives(&r, None, day, Some(Period::Morning), &[], &[], &[], now());
        assert!(got.iter().all(|s| s.start.hour() <= 12), "{got:?}");
        // Nothing in the part asked for: the rest of that day.
        let got = alternatives(&r, None, day, Some(Period::Night), &[], &[], &[], now());
        assert_eq!(starts(&got), vec![at(7, 9, 0), at(7, 11, 30), at(7, 14, 0)]);
    }

    #[test]
    fn the_calendar_is_read_a_week_at_a_time() {
        let r = rules();
        let want = Some(at(7, 11, 0));
        let midnight = |d| at(d, 0, 0);
        let next = |read_to, busy: &[Span]| next_search(&r, want, None, None, read_to, busy, &[], &[], now());
        assert_eq!(next(None, &[]), Search::Read(Span { start: midnight(7), end: midnight(14) }));
        assert_eq!(next(Some(midnight(14)), &[]), Search::Enough);
        let week = [Span { start: midnight(7), end: midnight(14) }];
        assert_eq!(next(Some(midnight(14)), &week), Search::Read(Span { start: midnight(14), end: midnight(21) }));
        // Up to the last day and no further.
        let r = Rules { horizon_days: 12, ..rules() };
        let read = |read_to| next_search(&r, want, None, None, read_to, &week, &[], &[], now());
        assert_eq!(read(Some(midnight(14))), Search::Read(Span { start: midnight(14), end: midnight(17) }));
        assert_eq!(read(Some(midnight(17))), Search::Enough);
        // A day alone: any time on it will do.
        let r = Rules { hours: vec![row("1", "09:00", "10:00")], ..rules() };
        let got = next_search(&r, None, Some(date(7)), None, Some(midnight(14)), &[], &[], &[], now());
        assert_eq!(got, Search::Enough);
    }

    fn hold(tag: &str, number: Option<&str>, day: u32) -> Hold {
        Hold { tag: tag.into(), number: number.map(Into::into), span: hour(day, 10, 0), until: at(5, 8, 0) }
    }

    #[test]
    fn holds_end_after_their_time_or_at_the_booking() {
        assert_eq!(hold_until(now(), 60, at(7, 10, 0)), at(4, 9, 0));
        assert_eq!(hold_until(now(), 10080, at(7, 10, 0)), at(7, 10, 0));
        let mut holds = Holds::default();
        holds.put(hold("a", None, 7));
        holds.put(hold("a", None, 8));
        assert_eq!(holds.spans(now(), None), vec![hour(8, 10, 0)]);
        assert!(holds.spans(now(), Some("a")).is_empty());
        assert!(holds.spans(at(5, 8, 0), None).is_empty());
        holds.expire(at(5, 8, 0));
        assert!(holds.spans(now(), None).is_empty());
        holds.put(hold("b", None, 7));
        holds.release("b");
        assert!(holds.spans(now(), None).is_empty());
    }

    #[test]
    fn a_reminder_goes_out_once_by_day_before_the_hold_ends() {
        // Two hours before the end; half the time of a short hold.
        assert_eq!(remind_at(at(4, 12, 0), at(6, 12, 0)), Some(at(6, 10, 0)));
        assert_eq!(remind_at(at(4, 12, 0), at(4, 15, 0)), Some(at(4, 13, 30)));
        assert_eq!(remind_at(at(4, 12, 0), at(4, 16, 0)), Some(at(4, 14, 0)));
        // At night: the evening before or the morning after, whichever is nearer.
        assert_eq!(remind_at(at(4, 12, 0), at(5, 23, 30)), Some(at(5, 20, 0)));
        assert_eq!(remind_at(at(4, 12, 0), at(6, 9, 0)), Some(at(6, 8, 0)));
        // The nearer one is after the end, or before the hold was made.
        assert_eq!(remind_at(at(4, 12, 0), at(6, 7, 30)), Some(at(5, 20, 0)));
        assert_eq!(remind_at(at(4, 21, 30), at(5, 9, 0)), Some(at(5, 8, 0)));
        // Neither fits.
        assert_eq!(remind_at(at(4, 21, 30), at(5, 7, 0)), None);
        assert!(at_night(at(4, 21, 0)) && at_night(at(4, 7, 59)) && !at_night(at(4, 8, 0)) && !at_night(at(4, 20, 59)));
    }

    #[test]
    fn the_next_openings_are_the_first_free_times_one_after_the_other() {
        let r = rules();
        let busy = [span(7, (10, 0), (14, 0))];
        let got = next_openings(&r, at(14, 0, 0), &busy, &[], &[], now());
        assert_eq!(starts(&got), vec![at(4, 9, 0), at(4, 10, 0), at(4, 11, 0)]);
        assert!(got.iter().all(|s| matches!(check(&r, s.start, &busy, now()), Verdict::Free(_))));
        // Over the weekend, around what is taken or held, no further than was read.
        let late = at(4, 14, 0);
        assert_eq!(starts(&next_openings(&r, at(14, 0, 0), &busy, &[], &[], late)), vec![at(7, 9, 0), at(7, 14, 0), at(8, 9, 0)]);
        assert_eq!(starts(&next_openings(&r, at(8, 0, 0), &busy, &[hour(7, 9, 0)], &[], late)), vec![at(7, 14, 0)]);
    }

    #[test]
    fn the_same_number_written_differently_counts_together() {
        let key = number_key("0912-000-000", Some("tw"));
        assert!(key.is_some());
        for other in ["0912000000", "+886 912 000 000", "+886 0912 000 000", "00886912000000"] {
            assert_eq!(number_key(other, Some("tw")), key, "{other}");
        }
        assert_eq!(number_key("", Some("tw")), None);
        assert_eq!(number_key("unknown", Some("tw")), None);
        // No whole number: hidden, however it is varied.
        for none in ["-1", "-2", "-0912000000", "0", "0000000000", "+886", "+8860000000", "+886 0 912", "912", "0912", "+000000", "+39 0000000000"] {
            for region in [Some("tw"), Some("it"), None] {
                assert_eq!(number_key(none, region), None, "{none} {region:?}");
            }
        }
        assert_eq!(number_key("+39 06 1234 5678", None).as_deref(), Some("+390612345678"));

        let mut holds = Holds::default();
        holds.put(hold("a", key.as_deref(), 7));
        holds.put(hold("b", key.as_deref(), 8));
        let booked = vec![
            ("b".to_string(), key.clone(), hour(8, 10, 0)),
            ("past".to_string(), key.clone(), hour(3, 10, 0)),
        ];
        assert!(!holds.at_limit(&booked, key.as_deref(), &[], now()));
        let mut booked = booked;
        booked.push(("c".to_string(), key.clone(), hour(9, 10, 0)));
        assert!(holds.at_limit(&booked, key.as_deref(), &[], now()));
        assert!(!holds.at_limit(&booked, key.as_deref(), &["c".to_string()], now()));
        assert!(!holds.at_limit(&booked, None, &[], now()));
        for tag in ["h1", "h2", "h3"] {
            holds.put(hold(tag, None, 10));
        }
        assert!(holds.at_limit(&[], None, &[], now()));
    }

    #[test]
    fn rows_that_make_no_sense_are_dropped() {
        let got = hours_from_value(&serde_json::json!([
            { "days": "3112", "from": "09:00", "to": "12:00" },
            { "days": "8", "from": "09:00", "to": "12:00" },
            { "days": "", "from": "09:00", "to": "12:00" },
            { "days": "1", "from": "12:00", "to": "12:00" },
            { "days": "1", "from": "15:00", "to": "09:00" },
            { "days": "1", "from": "9:00", "to": "12:00" },
            { "days": "1", "from": "09:00", "to": "24:00" },
            { "days": 1, "from": "09:00", "to": "12:00" },
            "monday",
            { "days": "6", "from": "18:00", "to": "00:00" },
        ]));
        assert_eq!(got, Some(vec![row("123", "09:00", "12:00"), row("6", "18:00", "00:00")]));
        assert_eq!(hours_from_value(&serde_json::json!([])), Some(default_hours()));
        assert_eq!(hours_from_value(&serde_json::json!("09:00")), None);
        assert_eq!(sanitize_hours(&vec![row("1", "09:00", "10:00"); 20]).len(), MAX_HOURS_ROWS);
    }
}
