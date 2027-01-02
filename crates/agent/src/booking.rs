//! Booking rules: which times a caller may be offered. No I/O and no clock —
//! busy times and `now` are passed in, all in the phone's local time. Only "next
//! week" and the like in somebody's words are read from today.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::settings_store::RuntimeSettings;

/// Kept between now and a booking while `appointment_min_notice_minutes` is 0.
pub const DEFAULT_NOTICE_MINUTES: u32 = 30;
/// Holds, upcoming bookings and requests that wait for the owner one caller
/// number may have at a time.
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

    /// `date` is not past the last day that can be booked.
    pub fn reaches(&self, date: NaiveDate, now: NaiveDateTime) -> bool {
        date <= self.last_day(now)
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

/// Whether the rules alone leave any time of `date` (in `period`, when one was
/// named) to be booked, whatever is in the calendar.
pub fn bookable(r: &Rules, date: NaiveDate, period: Option<Period>, closed: &[Span], now: NaiveDateTime) -> bool {
    date <= r.last_day(now) && openings(r, date, &[], &[], closed, now).iter().any(|s| period.is_none_or(|p| p.fits(s.start.hour())))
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

/// When people have the meal that is spoken of, in minutes of the day, the likelier
/// first. None: no meal is.
pub fn mealtimes(text: &str) -> Option<&'static [i64]> {
    const LUNCH: &[&str] = &["午餐", "中餐", "午飯", "ランチ", "昼ご飯", "昼ごはん", "昼食", "점심", "lunch", "almuerzo", "almorzar", "déjeuner", "mittagessen", "almoço", "almoçar", "ăn trưa", "makan siang", "الغداء", "نتغدى", "ข้าวเที่ยง", "อาหารกลางวัน"];
    const DINNER: &[&str] = &["晚餐", "晚飯", "宵夜", "夕飯", "夕食", "晩ご飯", "晩ごはん", "ディナー", "飲みに", "저녁", "dinner", "supper", "cenar", "la cena", "dîner", "abendessen", "jantar", "ăn tối", "makan malam", "العشاء", "نتعشى", "ข้าวเย็น", "อาหารเย็น"];
    const ANY: &[&str] = &["吃飯", "吃個飯", "吃頓飯", "用餐", "聚餐", "便飯", "食飯", "ご飯", "ごはん", "食事", "밥", "식사", "a meal", "eat together", "grab a bite", "something to eat", "comer", "manger", "essen gehen", "đi ăn", "ăn cơm", "makan bareng", "makan bersama", "ناكل", "กินข้าว", "ทานข้าว"];
    // "Comer" is not in "comercial".
    let spaced = crate::urgency::fold_spaced(text);
    let compact = crate::urgency::fold_compact(text);
    let has = |list: &[&str]| {
        list.iter().any(|w| {
            let folded = crate::urgency::fold_spaced(w);
            if folded.is_ascii() { spaced.contains(&format!(" {} ", folded.trim())) } else { compact.contains(&crate::urgency::fold_compact(w)) }
        })
    };
    if has(LUNCH) {
        Some(&[12 * 60])
    } else if has(DINNER) {
        Some(&[18 * 60 + 30])
    } else {
        has(ANY).then_some(&[12 * 60, 18 * 60 + 30][..])
    }
}

/// How far from a mealtime a time may begin.
const MEAL_MINUTES: i64 = 90;

/// For someone who leaves the day open: one time of each of the next days, [`MAX_OPTIONS`]
/// at most, from `first` on and not of today unless there is no other. `meal`: near one
/// of these ([`mealtimes`]).
#[allow(clippy::too_many_arguments)]
pub fn across_days(r: &Rules, first: NaiveDate, read_to: NaiveDateTime, period: Option<Period>, meal: Option<&[i64]>, busy: &[Span], holds: &[Span], closed: &[Span], now: NaiveDateTime) -> Vec<Span> {
    let last = (read_to.date() - Duration::days(1)).min(r.last_day(now));
    let of = |date: NaiveDate| {
        let list: Vec<Span> = openings(r, date, busy, holds, closed, now).into_iter().filter(|s| period.is_none_or(|p| p.fits(s.start.hour()))).collect();
        let Some(meal) = meal else {
            return list.get(list.len() / 2).copied();
        };
        let off = |s: &Span, at: i64| (i64::from(s.start.hour() * 60 + s.start.minute()) - at).abs();
        meal.iter().find_map(|at| list.iter().filter(|s| off(s, *at) <= MEAL_MINUTES).min_by_key(|s| off(s, *at)).copied())
    };
    let from = first.max(now.date() + Duration::days(1));
    let mut out: Vec<Span> = from.iter_days().take_while(|d| *d <= last).filter_map(of).take(MAX_OPTIONS).collect();
    if out.is_empty() && first <= now.date() {
        out.extend(of(now.date()));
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

    /// The holds that have not ended.
    pub fn list(&self, now: NaiveDateTime) -> impl Iterator<Item = &Hold> {
        self.active(now, None)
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

    /// The tags of what `number` has to come: its holds and what is its of
    /// `others`, (tag, number, time) of the bookings and of the requests that
    /// wait for the owner without a hold. None of those in `except`.
    pub fn tags_of(
        &self,
        others: &[(String, Option<String>, Span)],
        number: Option<&str>,
        except: &[String],
        now: NaiveDateTime,
    ) -> BTreeSet<String> {
        let held = self.active(now, None).filter(|h| h.number.as_deref() == number).map(|h| &h.tag);
        let other = others.iter().filter(|(_, n, span)| n.as_deref() == number && span.end > now).map(|(tag, ..)| tag);
        held.chain(other).filter(|tag| !except.contains(tag)).cloned().collect()
    }

    /// Whether `number` already has [`MAX_PER_NUMBER`] of them ([`Self::tags_of`]).
    pub fn at_limit(
        &self,
        others: &[(String, Option<String>, Span)],
        number: Option<&str>,
        except: &[String],
        now: NaiveDateTime,
    ) -> bool {
        self.tags_of(others, number, except, now).len() >= MAX_PER_NUMBER
    }
}

// ---- A caller's own booking, found by what they say of it ----

/// How the name a caller gives fits the one a booking was left under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameFit {
    No,
    /// A part of it: a family name alone, a first name alone.
    Part,
    Full,
}

/// Forms of address that are a word of their own, folded as
/// [`crate::urgency::fold_spaced`] does.
const TITLE_WORDS: &[&str] = &[
    "mr", "mrs", "ms", "miss", "mx", "dr", "sir", "madam", "doctor", "prof", "professor", "sr", "sra", "srta", "senor", "senora", "senorita",
    "don", "dona", "mme", "mlle", "monsieur", "madame", "mademoiselle", "herr", "frau", "senhor", "senhora", "sig", "signor", "signore",
    "signora", "pak", "bu", "bapak", "ibu", "anh", "chi", "ong", "ba", "bay", "bayan", "pan", "pani", "shri", "श्री", "श्रीमती", "जी", "господин",
    "госпожа", "السيد", "السيده", "الاستاذ", "الاستاذه",
];

/// Forms of address written onto the name, simplified and in katakana.
const TITLE_ENDS: &[&str] = &[
    "先生", "小姐", "女士", "太太", "老师", "医生", "医师", "经理", "老板", "同学", "律师", "教授", "主任", "师傅", "阿姨", "叔叔", "大哥", "大姐",
    "サン", "サマ", "様", "样", "氏", "クン", "チャン", "선생님", "고객님", "님", "씨",
];

const TITLE_STARTS: &[&str] = &["คุณ"];

/// Written without spaces between words.
fn is_glued(s: &str) -> bool {
    s.chars().any(|c| c as u32 >= 0x2E80 || matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF))
}

/// The words of a name without forms of address; none when nothing else is left.
fn name_words(name: &str) -> Vec<String> {
    let katakana = |c: char| match c {
        '\u{3041}'..='\u{3096}' => char::from_u32(c as u32 + 0x60).unwrap_or(c),
        _ => c,
    };
    let bare = |word: &str| -> String {
        let mut w: String = word.chars().map(katakana).collect();
        while let Some(rest) = TITLE_ENDS.iter().find_map(|t| w.strip_suffix(t)).or_else(|| TITLE_STARTS.iter().find_map(|t| w.strip_prefix(t))) {
            w = rest.to_string();
        }
        // 小陳, 老王: the family name.
        match w.chars().collect::<Vec<_>>()[..] {
            ['小' | '老' | '阿', family] if is_glued(&family.to_string()) => family.to_string(),
            _ => w,
        }
    };
    let words: Vec<String> = crate::urgency::fold_spaced(name).split_whitespace().map(bare).filter(|w| !w.is_empty()).collect();
    let known: Vec<String> = words.iter().filter(|w| !TITLE_WORDS.contains(&w.as_str())).cloned().collect();
    // A first name can read like a form of address ("Don").
    let known = if known.is_empty() { words } else { known };
    let initial = |w: &String| w.len() == 1;
    if known.iter().all(initial) {
        known
    } else {
        known.into_iter().filter(|w| !initial(w)).collect()
    }
}

/// Upper and lower case, traditional and simplified, accents, spaces and forms
/// of address make no difference.
pub fn name_fit(said: &str, left: &str) -> NameFit {
    let (a, b) = (name_words(said), name_words(left));
    if a.is_empty() || b.is_empty() {
        return NameFit::No;
    }
    let (whole_a, whole_b) = (a.concat(), b.concat());
    let same_words = a.len() == b.len() && a.iter().all(|w| b.contains(w)) && b.iter().all(|w| a.contains(w));
    if whole_a == whole_b || same_words {
        return if whole_a.chars().count() == 1 { NameFit::Part } else { NameFit::Full };
    }
    let (short, long) = if whole_a.chars().count() < whole_b.chars().count() { (&whole_a, &whole_b) } else { (&whole_b, &whole_a) };
    if is_glued(short) && is_glued(long) && (long.starts_with(short.as_str()) || long.ends_with(short.as_str())) {
        return NameFit::Part;
    }
    let (few, many) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    if few.iter().all(|w| many.contains(w)) && few.iter().any(|w| w.chars().count() > 1) {
        NameFit::Part
    } else {
        NameFit::No
    }
}

/// What can tell one of a number's bookings from the others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// Its time, and any other it is known by (a change asked for, the time
    /// before a move).
    pub starts: Vec<NaiveDateTime>,
    /// The name it was left under; may be empty.
    pub name: String,
}

/// What the caller said of theirs. It only tells several apart.
#[derive(Debug, Clone, Copy, Default)]
pub struct Said<'a> {
    pub date: Option<NaiveDate>,
    pub time: Option<NaiveTime>,
    pub name: &'a str,
}

impl Said<'_> {
    pub fn is_empty(&self) -> bool {
        self.date.is_none() && self.time.is_none() && name_words(self.name).is_empty()
    }
}

/// A clock time may be twelve hours off: "ten" for ten at night.
pub fn same_hour(a: NaiveTime, b: NaiveTime) -> bool {
    a.minute() == b.minute() && a.hour() % 12 == b.hour() % 12
}

impl Known {
    /// One of its times is on the day and at the hour said, as far as they were.
    fn is_at(&self, date: Option<NaiveDate>, time: Option<NaiveTime>) -> bool {
        self.starts.iter().any(|s| date.is_none_or(|d| s.date() == d) && time.is_none_or(|t| same_hour(s.time(), t)))
    }

    pub fn is_on(&self, date: NaiveDate) -> bool {
        self.is_at(Some(date), None)
    }
}

/// All that was said is true of `known`. A name written otherwise counts for
/// nothing beside the right day.
pub fn agrees(known: &Known, said: &Said<'_>) -> bool {
    let named = !name_words(said.name).is_empty();
    known.is_at(said.date, said.time) && (!named || said.date.is_some() || name_fit(said.name, &known.name) != NameFit::No)
}

/// A day or an hour was said, and neither is the one of `known`.
pub fn clashes(known: &Known, said: &Said<'_>) -> bool {
    let day = said.date.is_some_and(|d| known.is_on(d));
    let hour = said.time.is_some() && known.is_at(None, said.time);
    (said.date.is_some() || said.time.is_some()) && !day && !hour
}

/// The ones of `known`, all of them the caller's, that they may mean: first by
/// the day, then the hour, then the name. What fits none of those left is
/// misheard and leaves them all; so does a day that none of them is on.
pub fn fitting(known: &[Known], said: &Said<'_>) -> Vec<usize> {
    let mut left: Vec<usize> = (0..known.len()).collect();
    if said.date.is_some_and(|d| !known.iter().any(|k| k.is_on(d))) {
        return left;
    }
    let mut narrow = |fits: &dyn Fn(&Known) -> bool| {
        let some: Vec<usize> = left.iter().copied().filter(|i| fits(&known[*i])).collect();
        if !some.is_empty() {
            left = some;
        }
    };
    narrow(&|k| k.is_at(said.date, None));
    narrow(&|k| k.is_at(said.date, said.time));
    narrow(&|k| name_fit(said.name, &k.name) != NameFit::No);
    narrow(&|k| name_fit(said.name, &k.name) == NameFit::Full);
    left
}

/// Words of a caller who wants something cancelled ([`wishes`]; Arabic by
/// [`arabic_cancel`]). One not on the list only costs a question more.
const CANCEL_WORDS: &[&str] = &[
    "取消", "不去了", "キャンセル", "取り消", "取りやめ", "취소", "cancel", "call off", "calloff", "anul", "annul", "absag", "stornier", "stornéier", "desmarc", "disdi", "отмен", "ยกเลิก",
    "huy lich", "huylich", "huy hen", "huyhen", "batal", "रद्द", "iptal", "odwol",
];

/// German stems that also sit inside a compound ("Terminabsage"), and what may
/// come after them: a "Verleger" is a publisher.
const IN_A_WORD: &[&str] = &["absag", "stornier", "verschieb", "verschob", "verleg", "umbuchen", "andern"];
const GERMAN_ENDS: &[&str] = &["", "e", "en", "t", "st", "et", "est", "te", "ten", "ter", "ene", "enen", "end", "ung", "ungen"];
/// Stems that take a prefix, in Indonesian, and the prefixes.
const PREFIXED: &[&str] = &["batal", "ubah"];
const PREFIXES: &[&str] = &["di", "mem", "pem", "me", "ter", "meng", "mer", "ber", "peng", "per"];
/// "Reporter" is French for "postpone" only where a verb stands or before what is
/// postponed; else it is somebody's job.
const VERB_AFTER: &[&str] = &[
    "de", "d", "pour", "faut", "veux", "veut", "voudrais", "voudrait", "souhaite", "aimerais", "peux", "peut", "pouvez", "pourriez", "pouvons", "dois", "doit", "devons", "vais", "allons", "faire", "vous",
];
const VERB_BEFORE: &[&str] = &["le", "la", "les", "l", "mon", "ma", "mes", "notre", "votre", "au", "aux", "ce", "cet", "cette"];
const NOUN_BEFORE: &[&str] = &["a", "an", "the", "this", "that", "our", "your", "news", "un", "am", "im", "suis", "est", "comme"];
/// Longer words that begin like one of ours and mean something else.
const ANOTHER_WORD: &[&str] = &["movers", "movement", "deplacement", "отменн"];

/// Folded, with single spaces, and Latin words set off from another script.
fn words_of(text: &str) -> String {
    let mut out = String::new();
    let mut last = ' ';
    for c in crate::urgency::fold_spaced(text).chars() {
        if c != ' ' && last != ' ' && c.is_ascii_alphanumeric() != last.is_ascii_alphanumeric() {
            out.push(' ');
        }
        out.push(c);
        last = c;
    }
    out
}

/// Forms of the Arabic "cancel", as a whole word: the article and "tomorrow" or
/// "lunch" begin with the same two letters.
pub fn arabic_cancel(word: &str) -> bool {
    const ENDINGS: &[&str] = &[
        "", "اء", "اءه", "اءها", "اءهم", "اءك", "اؤه", "اؤها", "ائه", "ائها", "ائهم", "ائك", "ي", "يه", "يها", "يهم", "يني", "يت", "يته", "يتها", "يتم", "ينا", "يلي",
        "يلو", "وا", "وه", "و", "ه", "ها", "اه", "اها",
    ];
    let word = word.strip_prefix(['و', 'ف']).unwrap_or(word);
    ["", "بال", "لل", "ال", "ل", "ب", "س"].iter().any(|before| {
        let rest = word.strip_prefix(before).and_then(|w| w.strip_prefix("الغ"));
        // "بالغ" is "adult".
        rest.is_some_and(|rest| ENDINGS.contains(&rest) && !(*before == "ب" && rest.is_empty()))
    })
}

/// The same for something moved.
const CHANGE_WORDS: &[&str] = &[
    "改期", "改时间", "改到", "改约", "改预约", "改一下", "改个时间", "延期", "変更", "ずらし", "변경", "바꾸", "바꿔", "옮기", "미루", "reschedul", "move", "change", "cambiar", "deplac", "decaler",
    "reporter", "reportez", "reportons", "verschieb", "verleg", "remarcar", "mudar", "spostar", "rimandar", "перенес", "เลื่อน", "doi lich", "doilich", "doi gio", "doigio", "ubah", "تاجيل", "تغيير", "बदल", "ertele",
    "przeloz",
];

/// Things people say or book with one of these words in them that are about
/// something else. Cut out first.
const NOT_A_CHANGE: &[&str] = &[
    "oil change", "oil changes", "tire change", "tire changes", "tyre change", "tyre changes", "address change", "exchange", "exchanges", "exchanged", "exchanging", "remove", "removed", "removing", "removal", "オイル交換", "キャンセル待ち", "キャンセルリスト", "取消線", "취소선", "취소표", "cancellation list", "noise canceling", "noise cancelling",
    // Money and the like.
    "tipo de cambio", "tasa de cambio", "casa de cambio", "en cambio", "a cambio", "cambio de moneda", "cambio de divisas", "taxa de câmbio", "taux de change", "bureau de change", "small change", "spare change", "keep the change", "climate change",
    "geld wechseln", "reifen wechseln", "öl wechseln",
    // To another home.
    "moved in", "moving in", "moved out", "moving out", "move out", "moved away", "moving away", "moved here", "me mudar",
    // A suggestion, or what happens else: no refusal.
    "why don't you", "why don't we", "why not", "por qué no", "por que não", "pourquoi ne pas", "warum nicht", "if not", "si no", "wenn nicht", "falls nicht", "se não", "不然",
    "可不可以", "可唔可以", "能不能", "要不要", "是不是", "好不好", "行不行", "會不會", "想不想", "有沒有", "得唔得", "特別", "個別", "分別", "告別", "級別", "性別",
];
/// What "move" and "change" have to do with when it is no time, after
/// [`BEFORE_THINGS`]; in Hindi and Arabic it may stand before them.
const THINGS: &[&str] = &[
    "house", "home", "apartment", "flat", "city", "town", "abroad", "address", "clothes", "shoes", "job", "jobs", "oil", "tire", "tires", "tyre", "tyres", "battery", "diaper", "company", "truck", "van",
    "casa", "piso", "departamento", "apartamento", "ciudad", "dirección", "ropa", "trabajo", "aceite", "llantas", "ruedas", "maison", "appartement", "travail", "adresse", "huile", "pneu", "pneus", "cidade", "endereço", "emprego", "roupa",
    "óleo", "olio", "gomme", "indirizzo", "lavoro", "vestiti", "масло", "квартиру", "زيت", "الزيت", "البيت", "العنوان", "الملابس", "तेल", "टायर", "कपड़े", "घर", "पता", "oli", "rumah", "alamat",
];
const BEFORE_THINGS: &[&str] = &["to", "a", "an", "the", "my", "our", "your", "new", "into", "another", "of", "de", "del", "di", "d", "da", "do", "l", "la", "le", "el", "il", "un", "una", "uma", "une", "mi", "ma", "mon", "o", "para", "nova", "nueva"];
const MAY_BE_THINGS: &[&str] = &["mov", "chang", "cambi", "mud", "troc", "ubah", "تغيير", "बदल", "перенес"];

/// "改到" with a place after it and no time.
const TO_A_PLACE: &[&str] = &["改到", "改在", "換到", "移到", "挪到", "調到"];
const PLACES: &[&str] = &["家", "樓", "門口", "店", "公司", "路", "街", "站", "那邊", "這邊", "地方", "地址", "院", "校", "餐廳", "大廳", "停車"];
const TIMES: &[&str] = &["點", "星期", "禮拜", "週", "號", "月", "天", "日", "上午", "下午", "中午", "早上", "晚", "下次", "時", "之後", "以後", "年"];

/// A no right before the word, and what may stand between: "I'm not calling to
/// cancel", but "I can't come, cancel it". Folded phrases, the longest first.
struct Refusals {
    no: Vec<Vec<String>>,
    between: Vec<Vec<String>>,
    /// Between a no and an infinitive only: "no quiero cancelar", not "no quiero,
    /// cancela" said without a pause.
    between_verb: Vec<Vec<String>>,
    /// The same with "cancelled".
    between_done: Vec<Vec<String>>,
    /// After the word, and what may stand between.
    after: Vec<Vec<String>>,
    after_between: Vec<Vec<String>>,
    /// After it, when that is the end or goes on with [`ONLY`].
    after_end: Vec<Vec<String>>,
}

const NO_WORDS: &[&str] = &[
    "not", "no", "never", "don't", "dont", "won't", "wont", "didn't", "didnt", "doesn't", "doesnt", "can't", "cant", "cannot", "couldn't", "wouldn't", "shouldn't", "haven't", "isn't", "without", "nunca", "sin", "tampoco", "não", "nem", "sem", "num",
    "ne", "n", "pas", "sans", "jamais", "nicht", "nie", "kein", "keine", "keinen", "ohne", "nid", "nöd", "ned", "net", "non", "niet", "geen", "не", "ні", "без", "không", "chưa", "khỏi", "chẳng", "jangan", "tidak", "nggak", "enggak", "gak", "tak", "bukan",
    "belum", "huwag", "wag", "hindi", "huwag i", "huwag mag", "wag i", "hindi i", "لا", "لم", "لن", "مش", "مو", "ما", "ليس", "بدون", "मत", "नहीं", "न",
];
const BETWEEN: &[&str] = &[
    "want to", "wanna", "want you to", "want me to", "need to", "need you to", "have to", "going to", "gonna", "trying to", "calling to", "here to", "planning to", "asking to", "asking you to", "like to", "mean to", "meant to", "wish to", "supposed to", "told you to",
    "saying to", "ever", "really", "actually", "la", "lo", "las", "los", "me", "nos", "le", "les", "se", "te", "l", "voy a", "vamos a", "vaya a", "es para", "es", "era para", "llamo para", "llamaba para", "para", "hace falta", "hay que", "tiene que",
    "tienes que", "quiero que", "é para", "era para", "pra", "é pra", "o", "a", "quero que", "liguei para", "ligando para", "estou", "pour", "de", "d", "besoin", "envie", "venu", "zu", "den termin", "meinen termin", "termin", "mehr", "extra", "gleich", "ganz",
    "te", "willen", "надо", "нужно", "хочу", "буду", "стоит", "собираюсь", "muốn", "cần", "phải", "có", "là", "định", "usah", "perlu", "mau", "ingin", "nak", "untuk", "chcę", "trzeba", "أريد", "أبغى", "أبي", "بدي", "عايز", "أن", "داعي", "رح",
];
const BETWEEN_VERB: &[&str] = &["quiero", "quisiera", "deseo", "necesito", "pienso", "pretendo", "quero", "queria", "preciso", "precisa", "vou", "vai", "vamos", "veux", "voudrais", "souhaite", "vais", "faut", "voglio", "vorrei", "devo"];
const BETWEEN_DONE: &[&str] = &["want it", "want that", "want this", "want them", "want my appointment", "be", "been"];
const NO_AFTER: &[&str] = &[
    "मत", "नहीं", "नही", "न", "etme", "etmeyin", "etmeyiniz", "etmeyelim", "etmem", "etmiyorum", "etmiyoruz", "değil", "yok", "istemiyorum", "etmek istemiyorum", "не надо", "не нужно", "не буду", "не хочу", "не стоит", "не будем", "не треба",
];
const AFTER_BETWEEN: &[&str] = &["le", "la", "les", "lo", "ihn", "surtout", "bitte", "will ich", "möchte ich", "wollte ich", "wollen wir", "muss ich", "करना", "करनी", "कर"];
const NO_AFTER_END: &[&str] = &["pas", "nicht", "nid", "nöd", "ned", "net", "niet", "no", "não", "non", "nein"];
const ONLY: &[&str] = &["nur", "sondern", "mehr", "bitte", "noch", "solo", "so", "sino", "pero", "mas", "seulement", "juste", "mon", "ma", "le", "la", "ce", "alleen", "maar", "solamente", "ma"];
/// What is not to be changed, and when it is: it may stand between the word and a
/// no at the end ("verlegen Sie den Termin am Montag nicht"), in German and Dutch
/// also after the no. Weekdays and numbers go with it.
const ABOUT_IT: &[&str] = &[
    "sie", "ihr", "ihre", "ihren", "ihrem", "dein", "deine", "deinen", "euer", "eure", "euren", "seine", "seinen", "den", "der", "die", "das", "dem", "mein", "meinen", "meine", "unser", "unseren", "unsere", "ihn", "es", "bitte", "am", "um", "im", "vom", "auf", "von", "zum", "fur", "bis", "noch", "doch", "jetzt", "uhr", "morgen", "heute", "termin", "termine", "reservierung", "buchung", "de", "het",
    "mijn", "onze", "afspraak", "van", "op", "alstublieft", "la", "el", "lo", "mi", "cita", "reserva", "del", "a", "las", "le", "mon", "ma", "rendez", "vous", "du", "o", "minha", "meu", "consulta", "do", "da", "as",
];
const ENDS_IN_NO: &[&str] = &["nicht", "nid", "nod", "ned", "kein", "keine", "keinen", "niet", "geen"];

fn about_it(word: &str) -> bool {
    let numbers = [HOURS_ES, HOURS_PT, HOURS_FR, HOURS_DE];
    ABOUT_IT.contains(&word)
        || word.starts_with(|c: char| c.is_ascii_digit())
        || DAYS.iter().flat_map(|names| names.iter()).any(|d| word.starts_with(d.split(' ').next().unwrap_or(d)))
        || word.starts_with("maandag")
        || numbers.iter().any(|list| list[1..].contains(&word))
}

/// "Can't you cancel it?" asks for it.
const CAN: &[&str] = &["can't", "cant", "cannot", "couldn't", "pouvez", "peux", "puede", "puedes", "podría", "können", "könnten", "kann", "pode", "poderia", "можете"];

/// The same in scripts without spaces, and in Korean.
const ZH_NO: &[&str] = &["不", "別", "沒", "勿", "甭", "唔", "唔好", "唔使", "冇", "莫", "毋"];
const ZH_BETWEEN: &[&str] = &[
    "要", "想", "是", "用", "必", "需要", "須", "打算", "有", "說", "話", "會", "能", "可以", "幫我", "給我", "請", "把", "它", "再", "真的", "隨便", "全部", "直接", "你", "您", "你們", "是來", "為了", "叫你", "叫", "讓", "我的", "那個", "那筆", "這筆", "預約", "急著",
    "馬上", "完全",
];
/// What a day and an hour are written with, folded.
const TIME_ZH: &[char] = &[
    '星', '期', '礼', '拜', '周', '一', '二', '三', '四', '五', '六', '七', '八', '九', '十', '日', '天', '两', '号', '月', '点', '半', '钟', '上', '下', '午', '早', '晚', '中', '的', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
];
const JA_NO: &[&str] = &["ない", "ません", "なく", "なかった", "なし", "せず", "さず", "ずに", "不要", "やめ", "だめ", "ダメ"];
/// "Have to" is made of a no as well.
const JA_MUST: &[&str] = &["なければ", "なきゃ", "なくちゃ", "なくては", "ないと", "ねば"];
const JA_BETWEEN: &[&str] = &[
    "は", "を", "も", "が", "の", "に", "し", "す", "さ", "ら", "する", "した", "したい", "したく", "しよう", "じゃ", "では", "で", "とか", "なんて", "つもり", "わけ", "話", "必要", "こと", "あり", "いら", "いり", "という", "って",
];
const KO_NO: &[&str] = &["지마", "지말", "지는마", "지않", "지는않", "지도않", "말고", "말구", "아니", "아닌", "아닙", "없", "싫"];
const KO_BETWEEN: &[&str] = &["는", "은", "를", "을", "도", "가", "이", "하", "한", "할", "하는", "하려는", "하려고", "하고싶", "고싶", "게", "건", "거", "것", "생각", "필요", "계획", "마음", "일", "한다는", "단"];
const TH_NO: &[&str] = &["ไม่", "อย่า", "ห้าม"];
const TH_BETWEEN: &[&str] = &["ต้อง", "จะ", "ได้จะ", "อยาก", "ให้", "ใช่", "ขอ", "ต้องการ", "ควร"];
/// Before a word it is a name: "ชื่อเลื่อน".
const TH_NAMES: &[&str] = &["ชื่อ", "ร้าน", "คุณ", "นาย", "น้อง"];
const TH_THINGS: &[&str] = &["ตำแหน่ง", "ขั้น", "ชั้น", "ยศ", "รถ"];

fn phrases(lists: &[&[&str]]) -> Vec<Vec<String>> {
    let mut v: Vec<Vec<String>> = lists.iter().flat_map(|l| l.iter()).map(|w| crate::urgency::fold_spaced(w).split_whitespace().map(str::to_string).collect()).collect();
    v.sort_by_key(|p| std::cmp::Reverse(p.len()));
    v
}

fn compacts(list: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = list.iter().map(|w| crate::urgency::fold_compact(w)).collect();
    v.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    v
}

struct Glued {
    zh_no: Vec<String>,
    zh_between: Vec<String>,
    can: Vec<String>,
    ja_no: Vec<String>,
    ja_must: Vec<String>,
    ja_between: Vec<String>,
    places: Vec<String>,
    times: Vec<String>,
    to_a_place: Vec<String>,
}

static REFUSALS: LazyLock<Refusals> = LazyLock::new(|| Refusals {
    no: phrases(&[NO_WORDS]),
    between: phrases(&[BETWEEN]),
    between_verb: phrases(&[BETWEEN_VERB]),
    between_done: phrases(&[BETWEEN_DONE]),
    after: phrases(&[NO_AFTER]),
    after_between: phrases(&[AFTER_BETWEEN]),
    after_end: phrases(&[NO_AFTER_END]),
});
static GLUED: LazyLock<Glued> = LazyLock::new(|| Glued {
    zh_no: compacts(ZH_NO),
    zh_between: compacts(ZH_BETWEEN),
    can: compacts(&["能", "可以"]),
    ja_no: compacts(JA_NO),
    ja_must: compacts(JA_MUST),
    ja_between: compacts(JA_BETWEEN),
    places: compacts(PLACES),
    times: compacts(TIMES),
    to_a_place: compacts(TO_A_PLACE),
});
static SAYINGS: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut v: Vec<String> = NOT_A_CHANGE.iter().map(|w| crate::urgency::fold_spaced(w).trim().to_string()).collect();
    v.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    v
});
static OF_THINGS: LazyLock<(HashSet<String>, HashSet<String>)> = LazyLock::new(|| {
    let set = |list: &[&str]| list.iter().map(|w| crate::urgency::fold_compact(w)).collect();
    (set(THINGS), set(BEFORE_THINGS))
});

fn ends_with(said: &[&str], phrase: &[String]) -> bool {
    said.len() >= phrase.len() && said[said.len() - phrase.len()..].iter().zip(phrase).all(|(a, b)| a == b)
}

fn starts_with(said: &[&str], phrase: &[String]) -> bool {
    said.len() >= phrase.len() && said.iter().zip(phrase).all(|(a, b)| a == b)
}

/// `text` without any number of `list` at its end.
fn cut_end<'a>(mut text: &'a str, list: &[String]) -> &'a str {
    while let Some(rest) = list.iter().find_map(|w| text.strip_suffix(w.as_str())) {
        text = rest;
    }
    text
}

fn cut_start<'a>(mut text: &'a str, list: &[&str]) -> &'a str {
    while let Some(rest) = list.iter().find_map(|w| text.strip_prefix(w)) {
        text = rest;
    }
    text
}

/// What stands between two commas, folded, without [`NOT_A_CHANGE`].
struct Part {
    said: String,
    compact: String,
    asks: bool,
}

fn parts(text: &str) -> Vec<Part> {
    text.split_inclusive([',', '，', '、', '،', '.', '。', '!', '！', '?', '？', '؟', '।', '…', ';', '；', '\n'])
        .filter(|p| p.chars().any(char::is_alphanumeric))
        .map(|p| {
            // "Đừng" (don't) folds to the same as "đúng" (right).
            let said = words_of(&p.to_lowercase().replace("đừng", "không"));
            let said = SAYINGS.iter().fold(said, |said, w| if w.is_ascii() { said.replace(&format!(" {w} "), " | ") } else { said.replace(w.as_str(), " | ") });
            let compact: String = said.chars().filter(|c| !c.is_whitespace()).collect();
            let compact = SAYINGS.iter().filter(|w| !w.is_ascii()).fold(compact, |said, w| said.replace(w.as_str(), "|"));
            let asks = p.trim_end().ends_with(['?', '？', '؟']) || compact.ends_with(['吗', 'か', '까']);
            Part { said, compact, asks }
        })
        .collect()
}

fn is_in(c: char, ranges: &[std::ops::RangeInclusive<u32>]) -> bool {
    ranges.iter().any(|r| r.contains(&(c as u32)))
}

const KANA: &[std::ops::RangeInclusive<u32>] = &[0x3040..=0x30FF];
const HANGUL: &[std::ops::RangeInclusive<u32>] = &[0x1100..=0x11FF, 0xAC00..=0xD7A3];
const THAI: &[std::ops::RangeInclusive<u32>] = &[0x0E00..=0x0E7F];
const HAN: &[std::ops::RangeInclusive<u32>] = &[0x3040..=0x30FF, 0x3400..=0x9FFF, 0xF900..=0xFAFF];

impl Part {
    /// It holds `word`, not after or before a no, and not about something that is
    /// no appointment. A Latin word counts from the start of a word (endings
    /// follow it), never from the middle of one.
    fn wishes(&self, tokens: &[&str], word: &str) -> bool {
        let folded = crate::urgency::fold_spaced(word);
        let word = folded.trim();
        let first = word.chars().next().unwrap_or(' ');
        if is_in(first, HANGUL) {
            return tokens.iter().enumerate().any(|(i, t)| t.find(word).is_some_and(|at| !self.refused_ko(tokens, i, at, word)));
        }
        let glued = |refused: &dyn Fn(&str, &str) -> bool| {
            let word = crate::urgency::fold_compact(word);
            self.compact.match_indices(word.as_str()).any(|(i, _)| !refused(&self.compact[..i], &self.compact[i + word.len()..]))
        };
        if is_in(first, THAI) {
            return glued(&|before, after| {
                let names = TH_NAMES.iter().any(|w| before.ends_with(w));
                let mut before = before;
                while let Some(rest) = TH_BETWEEN.iter().find_map(|w| before.strip_suffix(w)) {
                    before = rest;
                }
                names || TH_THINGS.iter().any(|w| after.starts_with(w)) || TH_NO.iter().any(|w| before.ends_with(w))
            });
        }
        if is_in(first, HAN) {
            let g = &*GLUED;
            let to_place = g.to_a_place.iter().any(|w| w.as_str() == word);
            return glued(&|before, after| {
                let has = |list: &[String]| list.iter().any(|w| after.contains(w.as_str()));
                (to_place && has(&g.places) && !has(&g.times) && !after.chars().any(|c| c.is_ascii_digit())) || self.refused_han(before, after)
            });
        }
        self.hits(tokens, word).into_iter().any(|(from, to)| !self.refused(tokens, from, to) && !about_a_thing(tokens, from, to))
    }

    /// Where `word` is among `tokens`: from, and to before.
    fn hits(&self, tokens: &[&str], word: &str) -> Vec<(usize, usize)> {
        let list: Vec<&str> = word.split_whitespace().collect();
        let (last, head) = list.split_last().unwrap_or((&"", &[]));
        let fits = |t: &str| {
            if ANOTHER_WORD.iter().any(|w| t.starts_with(w)) {
                return false;
            }
            if IN_A_WORD.contains(&word) {
                return t.split_once(word).is_some_and(|(before, end)| GERMAN_ENDS.contains(&end) && !before.ends_with('w'));
            }
            let prefixed = PREFIXED.contains(&word) && PREFIXES.iter().any(|p| t.strip_prefix(p).is_some_and(|rest| rest.starts_with(word)));
            prefixed || if last.is_ascii() { t.starts_with(last) } else { t.contains(last) }
        };
        (0..tokens.len())
            .filter(|i| i + list.len() <= tokens.len() && tokens[*i..].iter().zip(head).all(|(a, b)| a == b) && fits(tokens[i + head.len()]))
            .filter(|i| word != "reporter" || postpones(tokens, *i))
            .map(|i| (i, i + list.len()))
            .collect()
    }

    fn refused(&self, tokens: &[&str], from: usize, to: usize) -> bool {
        let r = &*REFUSALS;
        let hit = tokens[to - 1];
        let verb = ["r", "re", "rla", "rlo", "rlas", "rlos"].iter().any(|end| hit.ends_with(end));
        let done = hit.ends_with("ed");
        let mut before = &tokens[..from];
        loop {
            let more: [&[Vec<String>]; 2] = [if verb { &r.between_verb[..] } else { &[] }, if done { &r.between_done[..] } else { &[] }];
            let Some(phrase) = r.between.iter().chain(more.into_iter().flatten()).find(|p| ends_with(before, p)) else {
                break;
            };
            before = &before[..before.len() - phrase.len()];
        }
        let can = self.asks && CAN.iter().any(|w| crate::urgency::fold_spaced(w).split_whitespace().all(|w| tokens.contains(&w)));
        // "Je viens pas, annulez" said without a pause; and "tak" is a yes in Polish.
        let polish = || ["odwol", "anul", "przeloz"].iter().any(|w| hit.starts_with(w));
        let other_verb = (matches!(before.last(), Some(&"pas" | &"non")) && hit.ends_with("ez")) || (before.last() == Some(&"tak") && polish());
        if !can && !other_verb && r.no.iter().any(|p| ends_with(before, p)) {
            return true;
        }
        let object = before.iter().rev().take_while(|t| about_it(t)).count();
        if !can && object > 0 && before[..before.len() - object].last().is_some_and(|t| ENDS_IN_NO.contains(t)) {
            return true;
        }
        let mut after = &tokens[to..];
        // "Verlegen Sie den Termin nicht (auf Montag)".
        let object = after.iter().take_while(|t| about_it(t)).count();
        if !can && object > 0 && r.after_end.iter().any(|p| starts_with(&after[object..], p)) && after[object + 1..].iter().all(|t| ONLY.contains(t) || about_it(t)) {
            return true;
        }
        loop {
            if r.after.iter().any(|p| starts_with(after, p)) {
                return true;
            }
            if r.after_end.iter().any(|p| starts_with(after, p) && after.get(p.len()).is_none_or(|next| ONLY.contains(next))) {
                return !can;
            }
            let Some(phrase) = r.after_between.iter().find(|p| starts_with(after, p)) else {
                return false;
            };
            after = &after[phrase.len()..];
        }
    }

    fn refused_han(&self, before: &str, after: &str) -> bool {
        let g = &*GLUED;
        let begins = |text: &str, list: &[String]| list.iter().any(|w| text.starts_with(w.as_str()));
        if self.compact.chars().any(|c| is_in(c, KANA)) {
            let between: Vec<&str> = g.ja_between.iter().map(String::as_str).collect();
            let mut rest = after;
            loop {
                if begins(rest, &g.ja_no) {
                    // "Shall we change it?"
                    return !begins(rest, &g.ja_must) && !(self.asks && rest.starts_with("ません"));
                }
                let Some(next) = between.iter().find_map(|w| rest.strip_prefix(w)) else {
                    return false;
                };
                rest = next;
            }
        }
        // "別把禮拜一十點的取消": what is changed, or when it is, stands between.
        let before = ["把", "将"].iter().find_map(|w| before.rfind(w)).map_or(before, |i| &before[..i]);
        let rest = cut_end(before, &g.zh_between);
        let rest = match rest.trim_end_matches(TIME_ZH) {
            earlier if ["星期", "礼拜", "周", "点", "号"].iter().any(|w| rest[earlier.len()..].contains(w)) => cut_end(earlier, &g.zh_between),
            _ => rest,
        };
        let between = &before[rest.len()..];
        let can = self.asks && g.can.iter().any(|w| between.contains(w.as_str()));
        // "That day won't do, I want to cancel" said without a pause.
        let apart = g.can.iter().any(|w| between.contains(&format!("{w}要")));
        !can && !apart && g.zh_no.iter().any(|w| rest.ends_with(w.as_str()))
    }

    /// `word` is in the token `i`, at the byte `at` of it.
    fn refused_ko(&self, tokens: &[&str], i: usize, at: usize, word: &str) -> bool {
        let no = |t: &str| t == "안" || (t == "못" && !self.asks);
        if (at == 0 && i > 0 && no(tokens[i - 1])) || (at > 0 && no(&tokens[i][..at])) {
            return true;
        }
        let rest = format!("{}{}", &tokens[i][at + word.len()..], tokens[i + 1..].concat());
        // "취소 안 할래요"; not "취소 안 돼요?" nor "취소 안내".
        let noun = cut_start(&rest, &["는", "은", "를", "도"]);
        if noun.strip_prefix('안').is_some_and(|r| !["되", "돼", "될", "됩", "내"].iter().any(|w| r.starts_with(w))) || (noun.starts_with('못') && !self.asks) {
            return true;
        }
        let mut rest = rest.as_str();
        loop {
            if KO_NO.iter().any(|w| rest.starts_with(w)) {
                return true;
            }
            let Some(next) = KO_BETWEEN.iter().filter_map(|w| rest.strip_prefix(w)).min_by_key(|r| r.len()) else {
                return false;
            };
            rest = next;
        }
    }
}

/// "Reporter" at `i` is the French verb.
fn postpones(tokens: &[&str], i: usize) -> bool {
    let before = i.checked_sub(1).map(|i| tokens[i]);
    if tokens[i] != "reporter" || before.is_some_and(|w| NOUN_BEFORE.contains(&w)) {
        return false;
    }
    before.is_some_and(|w| VERB_AFTER.contains(&w) || (i > 1 && matches!(w, "le" | "la" | "les"))) || tokens.get(i + 1).is_some_and(|w| VERB_BEFORE.contains(w))
}

/// A house is moved to, oil is changed: no time.
fn about_a_thing(tokens: &[&str], from: usize, to: usize) -> bool {
    let (things, between) = &*OF_THINGS;
    if !MAY_BE_THINGS.iter().any(|w| tokens[to - 1].contains(w)) {
        return false;
    }
    let after = tokens[to..].iter().find(|t| !between.contains(**t));
    let before = from.checked_sub(1).map(|i| tokens[i]).filter(|t| !t.is_ascii());
    after.copied().into_iter().chain(before).any(|t| things.contains(t))
}

/// The caller's words hold one of `words` as something they want.
fn wishes(text: &str, words: &[&str]) -> bool {
    parts(text).iter().any(|p| {
        let tokens: Vec<&str> = p.said.split_whitespace().collect();
        words.iter().any(|w| p.wishes(&tokens, w))
    })
}

pub fn wants_cancel(text: &str) -> bool {
    let arabic = |p: &Part| {
        let tokens: Vec<&str> = p.said.split_whitespace().collect();
        (0..tokens.len()).any(|i| arabic_cancel(tokens[i]) && !p.refused(&tokens, i, i + 1))
    };
    parts(text).iter().any(arabic) || wishes(text, CANCEL_WORDS)
}

pub fn wants_change(text: &str) -> bool {
    wants_cancel(text) || wishes(text, CHANGE_WORDS)
}

/// More ways to ask for another time. Too loose for [`wants_change`]: "make it two
/// instead" is as much said of a time that was just looked up.
const MOVE_WORDS: &[&str] = &[
    "改成", "改早", "改晚", "改為", "改在", "換到", "換成", "換時間", "挪到", "挪成", "移到", "調到", "調整時間", "延後", "延到", "推遲", "変え", "移して", "移したい", "遅らせ", "早めて",
    "振り替え", "바꿀", "옮길", "옮겨", "연기", "당겨", "늦춰", "instead", "push it", "push my", "push back", "push that", "postpone", "switch it", "switch my",
    "another time", "different time", "cambio", "cambia", "aplaz", "pospon", "mover", "muev", "adelantar", "retras", "repouss", "avancer", "autre heure",
    "ändern", "verschob", "wechseln", "umbuchen", "andere zeit", "trocar", "adiar", "alterar", "antecipar", "passar para", "outro horário", "muda o", "muda a", "muda para", "muda pra", "mude o", "mude a", "mude para", "só mude", "só muda",
    "改就好", "cambie", "cámbie", "pindah", "dipindah", "digeser", "geser", "chỉ đổi", "غير الميعاد", "غير الموعد", "انقله",
];

/// The caller's words may be about another time for an appointment they have.
pub fn wants_move(text: &str) -> bool {
    wants_cancel(text) || speaks_of_moving(text)
}

/// [`wants_move`] without the words for cancelling.
pub fn speaks_of_moving(text: &str) -> bool {
    wishes(text, CHANGE_WORDS) || wishes(text, MOVE_WORDS)
}

/// They say that it is not to be at another time: "no, not a change".
pub fn refuses_move(text: &str) -> bool {
    !speaks_of_moving(text) && speaks_with(text, &[CHANGE_WORDS, MOVE_WORDS])
}

/// They say that it is not to be cancelled.
pub fn refuses_cancel(text: &str) -> bool {
    !wants_cancel(text) && (speaks_with(text, &[CANCEL_WORDS]) || crate::urgency::fold_spaced(text).split_whitespace().any(arabic_not_cancelled))
}

/// "Don't cancel it", one word in Egyptian Arabic.
fn arabic_not_cancelled(word: &str) -> bool {
    ["ماتلغ", "متلغ", "تلغيهوش", "تلغيش"].iter().any(|w| word.contains(&crate::urgency::fold_compact(w)))
}

/// One of the words is there, wanted or not.
fn speaks_with(text: &str, words: &[&[&str]]) -> bool {
    let holds = |p: &Part, word: &str| {
        let folded = crate::urgency::fold_spaced(word);
        let latin = !folded.chars().any(|c| is_in(c, HAN) || is_in(c, HANGUL) || is_in(c, THAI));
        if latin { !p.hits(&p.said.split_whitespace().collect::<Vec<_>>(), folded.trim()).is_empty() } else { p.compact.contains(&crate::urgency::fold_compact(word)) }
    };
    parts(text).iter().any(|p| words.iter().flat_map(|w| w.iter()).any(|w| holds(p, w)))
}

/// Said by itself, this can only be about the time of an appointment.
const MOVES_ONE: &[&str] = &["改期", "改時間", "改個時間", "改到", "改約", "改預約", "延期", "reschedul", "change the time", "remarcar"];
/// An appointment they have, or in some languages any.
const THEIRS: &[&str] = &[
    "預約", "予約", "예약", "my appointment", "my booking", "my reservation", "mi cita", "la cita", "mi reserva", "la reserva", "mon rendez-vous", "le rendez-vous",
    "meinen termin", "den termin", "minha consulta", "minha reserva", "meu horário", "meu agendamento",
];

/// The caller asks for another time for an appointment they have, in so many
/// words. "Change" alone may be about anything ([`wants_move`]).
pub fn asks_to_move(text: &str) -> bool {
    wishes(text, MOVES_ONE) || (speaks_of_moving(text) && has_words(text, THEIRS))
}

/// Words of a caller who wants one more appointment beside the ones they have.
const ANOTHER_WORDS: &[&str] = &[
    "再幫我約", "再幫我訂", "再約一", "再訂一", "多約一", "多訂一", "另外約", "另外幫我約", "另外再約", "另外訂", "另外再訂", "另約一", "加約", "另一個預約", "もう一件", "もう1件",
    "もう一つ予約", "もうひとつ予約", "別の予約", "別に予約", "追加で予約", "予約を追加", "예약 하나 더", "하나 더 예약", "하나 더 잡", "추가로 예약", "추가 예약", "따로 예약",
    "another appointment", "another booking", "another one", "one more appointment", "one more booking", "second appointment", "second booking",
    "additional appointment", "additional booking", "extra appointment", "separate appointment", "otra cita", "otra reserva", "una cita más", "cita adicional",
    "segunda cita", "un autre rendez-vous", "encore un rendez-vous", "deuxième rendez-vous", "rendez-vous supplémentaire", "noch einen termin", "weiteren termin",
    "zweiten termin", "zusätzlichen termin", "outra reserva", "outra consulta", "outro agendamento", "mais uma reserva", "mais uma consulta", "mais um agendamento",
    "đặt thêm", "thêm một lịch", "thêm một cuộc hẹn", "janji lagi", "satu janji lagi", "tambah janji", "موعد تاني", "موعد ثاني", "موعد آخر", "ميعاد تاني", "حجز تاني", "อีกนัด", "อีกหนึ่งนัด", "จองอีก", "จองเพิ่ม", "นัดเพิ่ม",
];

pub fn wants_another(text: &str) -> bool {
    // "Can we make it another time" is no second one.
    let said = ["另外約時間", "另外約個時間"].iter().fold(crate::urgency::fold_compact(text), |s, w| s.replace(&crate::urgency::fold_compact(w), ""));
    has_words(&said, ANOTHER_WORDS)
}

fn has_words(text: &str, words: &[&str]) -> bool {
    let said = crate::urgency::fold_compact(text);
    words.iter().any(|w| said.contains(&crate::urgency::fold_compact(w)))
}

const NUMBERS_ZH: [&str; 13] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九", "十", "十一", "十二"];
const HOURS_KO: [&str; 13] = ["", "한", "두", "세", "네", "다섯", "여섯", "일곱", "여덟", "아홉", "열", "열한", "열두"];
const HOURS_EN: [&str; 13] = ["", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
/// Spanish, Portuguese, French, German; folded.
const HOURS_ES: [&str; 13] = ["", "una", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez", "once", "doce"];
const HOURS_PT: [&str; 13] = ["", "uma", "duas", "tres", "quatro", "cinco", "seis", "sete", "oito", "nove", "dez", "onze", "doze"];
const HOURS_FR: [&str; 13] = ["", "une", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze"];
const HOURS_DE: [&str; 13] = ["", "ein", "zwei", "drei", "vier", "funf", "sechs", "sieben", "acht", "neun", "zehn", "elf", "zwolf"];

/// Monday first: the ends of 星期… and 요일, then words of their own.
const DAYS_ZH: &str = "一二三四五六日";
const DAYS_JA: &str = "月火水木金土日";
const DAYS_KO: &str = "월화수목금토일";
const DAYS: [&[&str]; 7] = [
    &["monday", "lunes", "lundi", "montag", "segunda feira"],
    &["tuesday", "martes", "mardi", "dienstag", "terca"],
    &["wednesday", "miercoles", "mercredi", "mittwoch", "quarta"],
    &["thursday", "jueves", "jeudi", "donnerstag", "quinta"],
    &["friday", "viernes", "vendredi", "freitag", "sexta"],
    &["saturday", "sabado", "samedi", "samstag"],
    &["sunday", "domingo", "dimanche", "sonntag"],
];

/// Where `word` is in `text` and no part of a longer number.
fn numbers<'a>(text: &'a str, word: &'a str) -> impl Iterator<Item = usize> + 'a {
    text.match_indices(word).map(|(at, _)| at).filter(move |at| {
        let before = text[..*at].chars().next_back();
        !before.is_some_and(|c| {
            (c.is_ascii_digit() && word.starts_with(|w: char| w.is_ascii_digit()))
                || (matches!(c, '十' | '열') && !word.starts_with(['星', '礼', '周', '点']))
                || (word.starts_with('十') && matches!(c, '二' | '三'))
                || (word == "一点" && matches!(c, '早' | '晚' | '快' | '慢' | '多' | '少' | '有'))
        })
    })
}

/// `word` is in `text` and no part of a longer number.
fn has_number(text: &str, word: &str) -> bool {
    numbers(text, word).next().is_some()
}

/// The hour of `at` is in the words, said as a time of day.
fn names_hour(text: &str, spaced: &str, compact: &str, at: NaiveDateTime) -> bool {
    let h = at.hour() as usize;
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    if [h, h12].iter().any(|h| has_number(text, &format!("{h}:{:02}", at.minute()))) {
        return true;
    }
    let in_words = found(spaced, &IN_WORDS.hours);
    if [h, h12].iter().any(|h| in_words.contains(h)) {
        return true;
    }
    let mut glued = vec![format!("{}点", NUMBERS_ZH[h12]), format!("{}时", NUMBERS_ZH[h12]), format!("{}시", HOURS_KO[h12])];
    if h12 == 2 {
        glued.push("两点".into());
    }
    glued.extend([h, h12].iter().flat_map(|h| ["点", "时", "시", "uhr", "heures", "oclock", "am", "pm"].map(|end| format!("{h}{end}"))));
    if glued.iter().any(|w| has_number(compact, w)) {
        return true;
    }
    let has = |words: String| spaced.contains(&format!(" {words} "));
    let framed = [
        format!("at {h12}"),
        format!("las {h12}"),
        format!("das {h12}"),
        format!("um {h}"),
        format!("{h} h"),
        format!("{h}h"),
        format!("las {}", HOURS_ES[h12]),
        format!("as {}", HOURS_PT[h12]),
        format!("das {}", HOURS_PT[h12]),
        format!("{} uhr", HOURS_DE[h12]),
        format!("um {}", HOURS_DE[h12]),
    ];
    if framed.into_iter().any(has) || (h12 == 1 && ["la una", "la 1", "a uma", "a 1 da", "une heure"].iter().any(|w| has(w.to_string()))) {
        return true;
    }
    // "Ten doesn't work", but not "for ten people" or "all three". One and two are too common.
    let word = HOURS_EN[h12];
    // Written like that: "tên", a name in Vietnamese, is "ten" once it is folded.
    if !text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == word) {
        return false;
    }
    let words: Vec<&str> = spaced.split_whitespace().collect();
    words.iter().enumerate().filter(|(_, w)| **w == word).any(|(i, _)| {
        let (before, after) = (i.checked_sub(1).map_or("", |i| words[i]), words.get(i + 1).copied().unwrap_or_default());
        let clock = matches!(before, "at" | "my") || matches!(after, "o" | "oclock" | "am" | "pm" | "thirty" | "fifteen");
        clock || (h12 > 2 && !matches!(before, "for" | "all") && !matches!(after, "people" | "persons" | "of" | "minutes" | "days" | "weeks" | "months" | "years" | "more"))
    })
}

/// The weekday or the day of the month of `at` is in the words: which of the two.
fn names_day(spaced: &str, compact: &str, at: NaiveDateTime) -> (bool, bool) {
    let d = at.weekday().num_days_from_monday() as usize;
    let nth = |s: &str| s.chars().nth(d).unwrap_or_default();
    let zh = nth(DAYS_ZH);
    let mut glued = vec![format!("星期{zh}"), format!("礼拜{zh}"), format!("周{zh}"), format!("{}曜", nth(DAYS_JA)), format!("{}요일", nth(DAYS_KO))];
    if d == 6 {
        glued.extend(["星期天".into(), "礼拜天".into()]);
    }
    let weekday = glued.iter().any(|w| compact.contains(w)) || DAYS[d].iter().any(|w| spaced.contains(&format!(" {w}")));
    (weekday, names_date(spaced, compact, at.day() as usize))
}

fn date_zh(n: usize) -> String {
    let tens = ["", "十", "二十", "三十"][n / 10];
    if n <= 10 { NUMBERS_ZH[n].to_string() } else { format!("{tens}{}", NUMBERS_ZH[n % 10]) }
}

/// The day `n` of a month is in the words.
fn names_date(spaced: &str, compact: &str, n: usize) -> bool {
    let zh = date_zh(n);
    let glued = ["号", "日", "일", "th", "st", "nd", "rd"].map(|end| format!("{n}{end}"));
    glued.iter().chain(&[format!("{zh}号"), format!("{zh}日")]).any(|w| has_number(compact, w))
        || ["el", "le", "dia"].iter().any(|w| spaced.contains(&format!(" {w} {n} ")))
        || found(spaced, &IN_WORDS.days).contains(&n)
}

const DAYS_FR: [&str; 31] = [
    "", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze", "douze", "treize", "quatorze", "quinze", "seize", "dix sept", "dix huit", "dix neuf", "vingt", "vingt et un", "vingt deux", "vingt trois", "vingt quatre", "vingt cinq", "vingt six",
    "vingt sept", "vingt huit", "vingt neuf", "trente", "trente et un",
];
const DAYS_ES: [&str; 31] = [
    "", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez", "once", "doce", "trece", "catorce", "quince", "dieciseis", "diecisiete", "dieciocho", "diecinueve", "veinte", "veintiuno", "veintidos", "veintitres", "veinticuatro", "veinticinco",
    "veintiseis", "veintisiete", "veintiocho", "veintinueve", "treinta", "treinta y uno",
];
const DAYS_PT: [&str; 31] = [
    "primeiro", "dois", "tres", "quatro", "cinco", "seis", "sete", "oito", "nove", "dez", "onze", "doze", "treze", "catorze", "quinze", "dezesseis", "dezessete", "dezoito", "dezenove", "vinte", "vinte e um", "vinte e dois", "vinte e tres", "vinte e quatro",
    "vinte e cinco", "vinte e seis", "vinte e sete", "vinte e oito", "vinte e nove", "trinta", "trinta e um",
];
const DAYS_DE: [&str; 31] = [
    "erste", "zweite", "dritte", "vierte", "funfte", "sechste", "siebte", "achte", "neunte", "zehnte", "elfte", "zwolfte", "dreizehnte", "vierzehnte", "funfzehnte", "sechzehnte", "siebzehnte", "achtzehnte", "neunzehnte", "zwanzigste", "einundzwanzigste",
    "zweiundzwanzigste", "dreiundzwanzigste", "vierundzwanzigste", "funfundzwanzigste", "sechsundzwanzigste", "siebenundzwanzigste", "achtundzwanzigste", "neunundzwanzigste", "dreissigste", "einunddreissigste",
];
const DAYS_EN: [&str; 31] = [
    "", "", "", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh", "twelfth", "thirteenth", "fourteenth", "fifteenth", "sixteenth", "seventeenth", "eighteenth", "nineteenth", "twentieth", "twenty first", "twenty second", "twenty third",
    "twenty fourth", "twenty fifth", "twenty sixth", "twenty seventh", "twenty eighth", "twenty ninth", "thirtieth", "thirty first",
];
/// From one in the afternoon on, as a clock of 24 hours has them.
const LATE_FR: [&str; 11] = ["treize", "quatorze", "quinze", "seize", "dix sept", "dix huit", "dix neuf", "vingt", "vingt et une", "vingt deux", "vingt trois"];
const LATE_ES: [&str; 11] = ["trece", "catorce", "quince", "dieciseis", "diecisiete", "dieciocho", "diecinueve", "veinte", "veintiuna", "veintidos", "veintitres"];
const LATE_PT: [&str; 11] = ["treze", "catorze", "quinze", "dezesseis", "dezessete", "dezoito", "dezenove", "vinte", "vinte e uma", "vinte e duas", "vinte e tres"];
const LATE_DE: [&str; 11] = ["dreizehn", "vierzehn", "funfzehn", "sechzehn", "siebzehn", "achtzehn", "neunzehn", "zwanzig", "einundzwanzig", "zweiundzwanzig", "dreiundzwanzig"];

/// Days of the month and hours said in words, as folded phrases. No day or hour
/// has the number 99: "um zwanzig nach" is minutes.
struct InWords {
    days: HashMap<String, usize>,
    hours: HashMap<String, usize>,
    /// The words of a day alone, for [`is_time_word`].
    of_day: Vec<HashSet<String>>,
}

static IN_WORDS: LazyLock<InWords> = LazyLock::new(|| {
    let (mut days, mut hours, mut of_day) = (HashMap::new(), HashMap::new(), vec![HashSet::new(); 32]);
    for n in 1..=31 {
        let i = n - 1;
        let mut add = |before: &[&str], word: &str| {
            if word.is_empty() {
                return;
            }
            days.extend(before.iter().map(|b| (format!("{b} {word}"), n)));
            of_day[n].extend(word.split(' ').map(str::to_string));
        };
        add(&["le"], DAYS_FR[i]);
        add(&["el"], DAYS_ES[i]);
        add(&["dia"], DAYS_PT[i]);
        add(&["the"], DAYS_EN[i]);
        // "Der erste" may be the first one of anything.
        add(if n > 3 { &["der", "am", "den", "dem", "zum", "vom"] } else { &["am"] }, DAYS_DE[i]);
        add(if n > 3 { &["der", "am", "den", "dem", "zum", "vom"] } else { &["am"] }, &format!("{}n", DAYS_DE[i]));
    }
    for (h, word) in HOURS_FR.iter().enumerate().skip(1) {
        hours.insert(format!("{word} heures"), h);
    }
    for i in 0..11 {
        let h = i + 13;
        hours.extend([format!("{} heures", LATE_FR[i]), format!("las {}", LATE_ES[i]), format!("as {}", LATE_PT[i]), format!("{} uhr", LATE_DE[i]), format!("um {}", LATE_DE[i]), format!("um {} uhr", LATE_DE[i])].map(|w| (w, h)));
        hours.extend(["nach", "vor", "minuten"].map(|w| (format!("um {} {w}", LATE_DE[i]), 99)));
    }
    InWords { days, hours, of_day }
});

/// The numbers of the phrases of `map` in the words; of two that begin at the same
/// word the longer one ("le dix sept"). "The fifth floor" is no day.
fn found(spaced: &str, map: &HashMap<String, usize>) -> Vec<usize> {
    const NO_DAY: &[&str] = &["floor", "stock", "etage", "piso", "andar", "person", "street", "avenue"];
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < list.len() {
        let hit = (2..=5).rev().filter(|n| i + n <= list.len()).find_map(|n| map.get(&list[i..i + n].join(" ")).map(|v| (n, *v)));
        match hit {
            Some((n, v)) => {
                if !list.get(i + n).is_some_and(|w| NO_DAY.contains(w)) {
                    out.push(v);
                }
                i += n;
            }
            None => i += 1,
        }
    }
    out
}

/// Parts of the day in the core languages, folded: the ones written onto the
/// time, and words of their own.
const PARTS_GLUED: &[(Period, &[&str])] = &[
    (Period::Morning, &["早上", "上午", "清晨", "一早", "午前", "朝早", "朝", "오전", "아침"]),
    (Period::Afternoon, &["下午", "中午", "午后", "昼", "正午", "오후", "점심", "낮"]),
    (Period::Evening, &["晚上", "傍晚", "夜", "夕方", "晩", "晚", "저녁", "밤", "오후"]),
];
const PARTS: &[(Period, &[&str])] = &[
    (Period::Morning, &["morning", "am", "a", "m", "manana", "matin", "matinee", "vormittag", "vormittags", "morgens", "fruh", "manha"]),
    (Period::Afternoon, &["afternoon", "pm", "p", "m", "tarde", "midi", "apres", "nachmittag", "nachmittags", "mittag", "mittags", "noon", "mediodia"]),
    (Period::Evening, &["evening", "night", "tonight", "pm", "p", "m", "tarde", "noche", "soir", "soiree", "abend", "abends", "noite"]),
];
const CLOCK_WORDS: &[&str] = &["o", "clock", "oclock", "uhr", "h", "hrs", "heure", "heures", "hora", "horas", "sharp", "punto", "punkt", "pile", "ponto"];

/// Hours and minutes written as digits ("10:30").
fn clock_times(text: &str) -> Vec<(u32, u32)> {
    let number = |s: &str| s.parse::<u32>().ok();
    text.match_indices([':', '：'])
        .filter_map(|(i, colon)| {
            let before: String = text[..i].chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
            let after: String = text[i + colon.len()..].chars().take_while(char::is_ascii_digit).collect();
            Some((number(&before)?, number(&after)?)).filter(|(h, m)| *h < 24 && *m < 60)
        })
        .collect()
}

/// The words name both the day and the hour of `at`: each of them may be that
/// of another time told, the two together are not.
pub fn names_day_and_hour(text: &str, at: NaiveDateTime) -> bool {
    let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    let (weekday, of_month) = names_day(&spaced, &compact, at);
    (weekday || of_month) && names_hour(text, &spaced, &compact, at)
}

/// The words name the day of `at`, and [no hour](may_name_an_hour).
pub fn names_day_alone(text: &str, at: NaiveDateTime) -> bool {
    let (weekday, of_month) = names_day(&crate::urgency::fold_spaced(text), &crate::urgency::fold_compact(text), at);
    (weekday || of_month) && !may_name_an_hour(text, at)
}

/// An hour, a part of the day or a meal is in the words, or a number that is not of the
/// date of `at`.
pub fn may_name_an_hour(text: &str, at: NaiveDateTime) -> bool {
    let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    let hour = !clock_times(text).is_empty() || !found(&spaced, &IN_WORDS.hours).is_empty() || (0..12).any(|h| names_hour(text, &spaced, &compact, at.date().and_time(NaiveTime::MIN) + Duration::hours(h)));
    // "Half two", "gegen drei": a number that is no hour to [`names_hour`] may be one to them.
    let number = spaced.split_whitespace().any(|w| w == "midday" || w == "midnight" || [HOURS_EN, HOURS_ES, HOURS_PT, HOURS_FR, HOURS_DE].iter().any(|list| list[2..].contains(&w)));
    let part = PARTS_GLUED.iter().flat_map(|(_, list)| list.iter()).any(|w| compact.contains(w)) || PARTS.iter().flat_map(|(_, list)| list.iter()).any(|w| w.len() > 2 && spaced.contains(&format!(" {w} ")));
    let mut numbers: Vec<u32> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    numbers.retain(|n| ![at.day(), at.month(), at.year() as u32].contains(n));
    hour || number || part || !numbers.is_empty() || mealtimes(text).is_some()
}

/// The hour as it is said before 點, 時 and 시, folded.
fn hours_glued(at: NaiveDateTime) -> Vec<(String, &'static [&'static str])> {
    let h = at.hour() as usize;
    let h12 = if h % 12 == 0 { 12 } else { h % 12 };
    let mut out: Vec<(String, &[&str])> = vec![(h.to_string(), &["点", "时", "시", " 시"]), (NUMBERS_ZH[h12].into(), &["点", "时"]), (HOURS_KO[h12].into(), &["시", " 시"])];
    if h12 != h {
        out.push((h12.to_string(), &["点", "时", "시", " 시"]));
    }
    if h12 == 2 {
        out.push(("两".into(), &["点"]));
    }
    out
}

const HALF_GLUED: &[&str] = &["半", " 반", "반", "30分", "三十分", " 30분", "30분", "30", "三十"];

/// The hour of `at`, which is a full one, is said with a half after it.
fn says_half_past(spaced: &str, compact: &str, at: NaiveDateTime) -> bool {
    let (h, h12) = (at.hour() as usize, if at.hour() % 12 == 0 { 12 } else { at.hour() as usize % 12 });
    let next = HOURS_DE[h12 % 12 + 1];
    let glued = hours_glued(at).into_iter().flat_map(|(n, ends)| ends.iter().flat_map(move |e| HALF_GLUED.iter().map({
        let n = n.clone();
        move |half| format!("{n}{e}{half}")
    })));
    let words = [
        format!("{} thirty", HOURS_EN[h12]), format!("half past {}", HOURS_EN[h12]), format!("half {}", HOURS_EN[h12]), format!("{} y media", HOURS_ES[h12]),
        format!("{} e meia", HOURS_PT[h12]), format!("{} heures et demie", HOURS_FR[h12]), format!("{} uhr dreissig", HOURS_DE[h12]), format!("halb {next}"),
    ];
    let digits = [h, h12].into_iter().flat_map(|h| [format!("{h}h30"), format!("{h} h 30"), format!("{h} heures 30"), format!("{h} uhr 30"), format!("{h} y media"), format!("{h} e meia")]);
    glued.into_iter().any(|w| has_number(compact, &w)) || words.into_iter().chain(digits).any(|w| spaced.contains(&format!(" {w} ")))
}

/// The hour of `at` is said with a part of the day it is not in ("ten at night").
fn says_other_part(spaced: &str, compact: &str, at: NaiveDateTime) -> bool {
    let h12 = if at.hour() % 12 == 0 { 12 } else { at.hour() as usize % 12 };
    // 「午後7時」 is seven in the evening: all of the day from noon on, as 오후 is above.
    let from_noon = |word: &str| crate::errands::simple::on() && word == "午后" && at.hour() >= 12;
    let fits = |parts: &[(Period, &[&str])], word: &str| from_noon(word) || parts.iter().any(|(p, list)| list.contains(&word) && p.fits(at.hour()));
    let glued = PARTS_GLUED.iter().flat_map(|(_, list)| list.iter()).filter(|w| w.chars().count() > 1 && !fits(PARTS_GLUED, **w));
    let hours: Vec<String> = hours_glued(at).into_iter().flat_map(|(n, ends)| ends.iter().map(move |e| format!("{n}{e}"))).collect();
    if glued.into_iter().any(|part| hours.iter().any(|h| compact.contains(&format!("{part}{h}")))) {
        return true;
    }
    let late = ["pm", "p m", "at night", "in the evening", "de la noche", "du soir", "abends", "da noite"];
    let other: &[&str] = if at.hour() < 12 { &late } else { &["am", "a m", "in the morning", "du matin", "morgens"] };
    let said = [at.hour().to_string(), h12.to_string(), HOURS_EN[h12].into(), HOURS_ES[h12].into(), HOURS_PT[h12].into(), format!("{} heures", HOURS_FR[h12]), format!("{h12} heures"), format!("{h12} uhr")];
    other.iter().any(|part| said.iter().any(|h| spaced.contains(&format!(" {h} {part} "))) || has_number(compact, &format!("{h12}{part}")))
}

/// The words name a weekday, a day of the month or an hour, and it is not that
/// of `at`: whatever else they say, they are not (only) about `at`.
pub fn speaks_of_another(text: &str, at: NaiveDateTime) -> bool {
    // Not "I'm busy this week, cancel it".
    if other_date(text, &[at], None) {
        return true;
    }
    let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    let (weekday, of_month) = names_day(&spaced, &compact, at);
    if !weekday && (1..7).any(|d| names_day(&spaced, &compact, at + Duration::days(d)).0) {
        return true;
    }
    if !of_month && (1..=31).any(|n| n != at.day() as usize && names_date(&spaced, &compact, n)) {
        return true;
    }
    let clock = clock_times(text);
    if !clock.is_empty() {
        return !clock.iter().any(|(h, m)| h % 12 == at.hour() % 12 && *m == at.minute());
    }
    // "Um zwanzig Uhr" is no ten o'clock in the morning.
    let late: Vec<usize> = found(&spaced, &IN_WORDS.hours).into_iter().filter(|h| (13..24).contains(h)).collect();
    if !late.is_empty() && !late.contains(&(at.hour() as usize)) {
        return true;
    }
    if names_hour(text, &spaced, &compact, at) {
        return (at.minute() == 0 && says_half_past(&spaced, &compact, at)) || says_other_part(&spaced, &compact, at);
    }
    (1..12).any(|h| names_hour(text, &spaced, &compact, at + Duration::hours(h)))
}

/// The minutes said with the hour of `at`; None: the hour alone, the full one.
fn minutes_said(text: &str, spaced: &str, compact: &str, at: NaiveDateTime) -> Option<u32> {
    let clock: Vec<u32> = clock_times(text).into_iter().filter(|(h, _)| h % 12 == at.hour() % 12).map(|(_, m)| m).collect();
    if let Some(m) = clock.iter().find(|m| **m == at.minute()).or(clock.first()) {
        return Some(*m);
    }
    if says_half_past(spaced, compact, at) {
        return Some(30);
    }
    for (n, ends) in hours_glued(at) {
        for word in ends.iter().map(|e| format!("{n}{}", e.trim())) {
            for i in numbers(compact, &word) {
                let rest = &compact[i + word.len()..];
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                let after = rest[digits.len()..].starts_with(['分', '분']);
                if let Some(m) = digits.parse().ok().filter(|m: &u32| *m < 60 && (after || (digits.len() == 2 && *m % 5 == 0))) {
                    return Some(m);
                }
                if let Some(m) = (1..60).rev().find(|m| rest.starts_with(&format!("{}分", minutes_zh(*m)))) {
                    return Some(m as u32);
                }
                if let Some((_, m)) = [("一刻", 15), ("三刻", 45)].iter().find(|(w, _)| rest.starts_with(w)) {
                    return Some(*m);
                }
            }
        }
    }
    let (h, h12) = (at.hour() as usize, if at.hour() % 12 == 0 { 12 } else { at.hour() as usize % 12 });
    let quarters = [
        (15, format!("quarter past {}", HOURS_EN[h12])), (15, format!("{} fifteen", HOURS_EN[h12])), (45, format!("{} forty five", HOURS_EN[h12])), (15, format!("{} y cuarto", HOURS_ES[h12])),
        (15, format!("{} e quinze", HOURS_PT[h12])), (15, format!("{} heures et quart", HOURS_FR[h12])), (15, format!("viertel nach {}", HOURS_DE[h12])),
    ];
    if let Some((m, _)) = quarters.iter().find(|(_, w)| spaced.contains(&format!(" {w} "))) {
        return Some(*m);
    }
    // "10 15 a.m.", "11 h 30": minutes come in fives, the day after an hour does not follow it like that.
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let of_hour = |w: &str| w == h.to_string() || w == h12.to_string() || w == format!("{h}h");
    list.iter().enumerate().filter(|(_, w)| of_hour(w)).find_map(|(i, _)| {
        let next = list.get(i + 1).filter(|w| !matches!(**w, "h" | "heures" | "uhr")).or(list.get(i + 2))?;
        next.parse().ok().filter(|m| next.len() == 2 && *m < 60 && *m % 5 == 0)
    })
}

/// The words have the time of day of `at` in them, to the minute.
pub fn names_time(text: &str, at: NaiveDateTime) -> bool {
    let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    names_hour(text, &spaced, &compact, at) && minutes_said(text, &spaced, &compact, at).unwrap_or(0) == at.minute()
}

fn minutes_zh(m: usize) -> String {
    let tens = ["", "十", "二十", "三十", "四十", "五十"][m / 10];
    format!("{tens}{}", NUMBERS_ZH[m % 10])
}

/// January first; Vietnamese has a list of its own ([`MONTHS_VI`]).
const MONTHS: [&[&str]; 12] = [
    &["january", "enero", "janvier", "januar", "jänner", "janeiro", "januari", "มกราคม", "يناير"],
    &["february", "febrero", "février", "februar", "fevereiro", "februari", "กุมภาพันธ์", "فبراير"],
    &["march", "marzo", "mars", "märz", "março", "maret", "มีนาคม", "مارس"],
    &["april", "abril", "avril", "เมษายน", "أبريل"],
    &["may", "mayo", "mai", "maio", "mei", "พฤษภาคม", "مايو"],
    &["june", "junio", "juin", "juni", "junho", "มิถุนายน", "يونيو"],
    &["july", "julio", "juillet", "juli", "julho", "กรกฎาคม", "يوليو"],
    &["august", "agosto", "août", "agustus", "สิงหาคม", "أغسطس"],
    &["september", "septiembre", "setiembre", "septembre", "setembro", "กันยายน", "سبتمبر"],
    &["october", "octubre", "octobre", "oktober", "outubro", "ตุลาคม", "أكتوبر"],
    &["november", "noviembre", "novembre", "novembro", "พฤศจิกายน", "نوفمبر"],
    &["december", "diciembre", "décembre", "dezember", "dezembro", "desember", "ธันวาคม", "ديسمبر"],
];
/// After "tháng": "sáu" (six) is "sau" (next) without its accent.
const MONTHS_VI: [&str; 12] = ["một", "hai", "ba", "tư", "năm", "sáu", "bảy", "tám", "chín", "mười", "mười một", "mười hai"];
/// A month is one beside a day or after one of these: April and Marco call too.
const BEFORE_MONTHS: &[&str] = &["in", "en", "em", "im", "bulan", "شهر"];
/// "Monday at 10, may I…".
const AFTER_MAY: &[&str] = &["i", "we", "you", "he", "she", "they"];
/// Vietnamese, folded: with one of these "mai" is tomorrow, and no May.
const BEFORE_MAI: &[&str] = &["ngay", "sang", "trua", "chieu", "toi", "dem"];

/// Weeks, months, years and days said from today, and how many on. The longer ones
/// first: what is found is cut out.
const FROM_TODAY: &[(Step, i64, &[&str])] = &[
    (Step::Week, 2, &["下下週", "下下個禮拜", "下下禮拜", "下下星期", "下下個星期", "再来週", "다다음 주", "week after next", "übernächste woche", "übernächster woche"]),
    (Step::Week, 1, &["下週", "下禮拜", "下個禮拜", "下星期", "下個星期", "来週", "다음 주", "สัปดาห์หน้า", "อาทิตย์หน้า", "next week", "próxima semana", "semana que viene", "semana que vem", "semaine prochaine", "nächste woche", "nächster woche", "tuần sau", "tuần tới", "minggu depan", "الأسبوع القادم", "الأسبوع الجاي", "الأسبوع المقبل"]),
    (Step::Week, 0, &["這週", "本週", "這禮拜", "這個禮拜", "這星期", "這個星期", "今週", "이번 주", "สัปดาห์นี้", "อาทิตย์นี้", "this week", "esta semana", "cette semaine", "diese woche", "dieser woche", "tuần này", "minggu ini", "هذا الأسبوع", "الأسبوع ده"]),
    (Step::Month, 1, &["下個月", "来月", "다음 달", "เดือนหน้า", "next month", "próximo mes", "mes que viene", "mois prochain", "nächsten monat", "mês que vem", "tháng tới", "bulan depan", "الشهر القادم", "الشهر الجاي"]),
    (Step::Month, 0, &["這個月", "本月", "今月", "이번 달", "เดือนนี้", "this month", "este mes", "ce mois", "diesen monat", "tháng này", "bulan ini", "هذا الشهر", "الشهر ده"]),
    (Step::Year, 1, &["明年", "来年", "내년", "ปีหน้า", "next year", "año que viene", "próximo año", "année prochaine", "nächstes jahr", "nächsten jahres", "ano que vem", "năm sau", "sang năm", "tahun depan", "السنة القادمة", "السنة الجاية"]),
    (Step::Year, 0, &["今年", "올해", "ปีนี้", "this year", "este año", "cette année", "dieses jahr", "dieses jahres", "năm nay", "tahun ini", "هذه السنة", "السنة دي"]),
    (Step::Day, 2, &["後天", "明後日", "あさって", "모레", "มะรืน", "day after tomorrow", "pasado mañana", "après-demain", "übermorgen", "depois de amanhã", "ngày kia", "lusa", "بعد بكرة", "بعد غد"]),
    (Step::Day, 1, &["明天", "明日", "あした", "내일", "พรุ่งนี้", "tomorrow", "demain", "amanhã", "ngày mai", "besok", "بكرة", "غدا"]),
];
/// Beside a weekday: the one to come, or the one after it.
const NEXT_ONE: &[&str] = &["next", "this", "proximo", "este", "prochain", "ce", "nachsten", "nachster", "kommenden", "diesen", "proxima", "esta"];

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Day,
    Week,
    Month,
    Year,
}

impl Step {
    /// `at` is `n` of these on from `today`. A week may begin on a Sunday.
    fn fits(self, n: i64, at: NaiveDate, today: NaiveDate) -> bool {
        let week = |shift: i64| {
            let monday = |d: NaiveDate| d - Duration::days((i64::from(d.weekday().num_days_from_monday()) + shift) % 7);
            (monday(at) - monday(today)).num_days() == 7 * n
        };
        let months = |d: NaiveDate| i64::from(d.year()) * 12 + i64::from(d.month());
        match self {
            Step::Day => (at - today).num_days() == n,
            Step::Week => week(0) || week(1),
            Step::Month => months(at) - months(today) == n,
            Step::Year => i64::from(at.year() - today.year()) == n,
        }
    }
}

/// The months the words name, "March 7th", 三月七號.
fn months_said(text: &str, spaced: &str, compact: &str) -> Vec<u32> {
    static NAMES: LazyLock<Vec<(String, String, u32)>> = LazyLock::new(|| {
        let all = MONTHS.iter().zip(1..).flat_map(|(names, m)| names.iter().map(move |w| (*w, m)));
        all.map(|(w, m)| (crate::urgency::fold_spaced(w).trim().to_string(), crate::urgency::fold_compact(w), m)).collect()
    });
    let mut out = Vec::new();
    for n in 1..=12usize {
        let said = |word: String, but: &str| numbers(compact, &word).any(|i| !compact[i + word.len()..].starts_with(but));
        if said(format!("{n}月"), "曜") || said(format!("{}月", date_zh(n)), "曜") || said(format!("{n}월"), "요일") {
            out.push(n as u32);
        }
    }
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let of_day = |w: &str| w.starts_with(|c: char| c.is_ascii_digit()) || IN_WORDS.of_day.iter().any(|d| d.contains(w));
    let is_month = |i: usize| {
        let link = |w: &str| matches!(w, "de" | "of" | "the");
        let before = list[..i].iter().rev().copied().find(|w| !link(w)).unwrap_or_default();
        let after = list[i + 1..].iter().copied().find(|w| !link(w)).unwrap_or_default();
        // "Ngày mai 10 giờ" and "7:00 tối mai" are tomorrow.
        let tomorrow = list[i] == "mai" && (list.contains(&"gio") || i.checked_sub(1).is_some_and(|b| BEFORE_MAI.contains(&list[b])));
        let other = (list[i] == "may" && AFTER_MAY.contains(&after)) || tomorrow;
        !other && (of_day(before) || of_day(after) || BEFORE_MONTHS.contains(&before))
    };
    for (word, glued, m) in NAMES.iter() {
        let thai = word.chars().next().is_some_and(|c| is_in(c, THAI));
        let said = if thai { compact.contains(glued.as_str()) } else { list.iter().enumerate().any(|(i, w)| w == word && is_month(i)) };
        if said {
            out.push(*m);
        }
    }
    let mut lower = text.to_lowercase();
    if lower.contains("tháng ") {
        for (i, w) in MONTHS_VI.iter().enumerate().rev() {
            let word = format!("tháng {w}");
            if lower.contains(&word) {
                out.push(i as u32 + 1);
                lower = lower.replace(&word, " ");
            }
        }
        out.extend((1..=12).filter(|n| spaced.contains(&format!(" thang {n} "))));
    }
    out
}

/// The words say a year, a month, a week or a day from today that is that of none of
/// `known`: "March 7th" is not February 7th, though both are a Monday. `today` None: what
/// is said from today does not count.
pub(crate) fn other_date(text: &str, known: &[NaiveDateTime], today: Option<NaiveDate>) -> bool {
    let (mut spaced, mut compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    if months_said(text, &spaced, &compact).iter().any(|m| !known.iter().any(|k| k.month() == *m)) {
        return true;
    }
    let years = text.split(|c: char| !c.is_ascii_digit()).filter(|n| n.len() == 4).filter_map(|n| n.parse::<i32>().ok()).filter(|y| (2000..2100).contains(y));
    if years.into_iter().any(|y| !known.iter().any(|k| k.year() == y)) {
        return true;
    }
    // "3/7": the month first or the day.
    let slashed = text.match_indices('/').filter_map(|(i, _)| {
        let before: String = text[..i].chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
        let after: String = text[i + 1..].chars().take_while(char::is_ascii_digit).collect();
        Some((before.parse::<u32>().ok()?, after.parse::<u32>().ok()?)).filter(|d| (1..=31).contains(&d.0) && (1..=31).contains(&d.1) && *d != (24, 7))
    });
    if slashed.into_iter().any(|(a, b)| !known.iter().any(|k| (a, b) == (k.month(), k.day()) || (b, a) == (k.month(), k.day()))) {
        return true;
    }
    let Some(today) = today else {
        return false;
    };
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let weekday = |w: Option<&&str>| w.is_some_and(|w| DAYS.iter().flat_map(|d| d.iter()).any(|d| d.split(' ').next() == Some(*w)));
    let next = |i: usize| weekday(list.get(i + 1)) || (list[i].starts_with("prochain") && i > 0 && weekday(list.get(i - 1)));
    if (0..list.len()).any(|i| NEXT_ONE.contains(&list[i]) && next(i)) && !known.iter().any(|k| (0..=14).contains(&(k.date() - today).num_days())) {
        return true;
    }
    for (step, n, words) in FROM_TODAY {
        for w in *words {
            // "Tháng sau", next month, is "tháng sáu", June, once it is folded: not among them.
            let (folded, glued) = (crate::urgency::fold_spaced(w), crate::urgency::fold_compact(w));
            let latin = !w.chars().any(|c| is_in(c, HAN) || is_in(c, HANGUL) || is_in(c, THAI));
            let said = if latin { spaced.contains(&folded) } else { compact.contains(&glued) };
            if !said {
                continue;
            }
            if !known.iter().any(|k| step.fits(*n, k.date(), today)) {
                return true;
            }
            (spaced, compact) = (spaced.replace(&folded, " | "), compact.replace(&glued, "|"));
        }
    }
    false
}

/// The words name a date, a weekday or a time of day that is of none of `known`; with
/// none known, any weekday, day of the month or time.
pub fn names_beyond(text: &str, known: &[NaiveDateTime]) -> bool {
    names_beyond_on(text, known, chrono::Local::now().date_naive())
}

/// [names_beyond] where it is `today`: "tomorrow" is counted from the day of the place that
/// was called, which may not be the day here.
pub fn names_beyond_on(text: &str, known: &[NaiveDateTime], today: chrono::NaiveDate) -> bool {
    if !known.is_empty() && other_date(text, known, Some(today)) {
        return true;
    }
    let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    let base = known.first().copied().unwrap_or_default();
    if (0..7).map(|d| base + Duration::days(d)).any(|t| names_day(&spaced, &compact, t).0 && !known.iter().any(|k| k.weekday() == t.weekday())) {
        return true;
    }
    if (1..=31).any(|n| names_date(&spaced, &compact, n) && !known.iter().any(|k| k.day() as usize == n)) {
        return true;
    }
    let clock = clock_times(text);
    if clock.iter().any(|(h, m)| !known.iter().any(|k| k.minute() == *m && (k.hour() == *h || (*h <= 12 && k.hour() % 12 == h % 12)))) {
        return true;
    }
    let late = found(&spaced, &IN_WORDS.hours).into_iter().filter(|h| (13..24).contains(h));
    if late.into_iter().any(|h| !known.iter().any(|k| k.hour() as usize == h)) {
        return true;
    }
    let midnight = base.date().and_time(chrono::NaiveTime::MIN);
    (0..12).any(|h| {
        let same: Vec<&NaiveDateTime> = known.iter().filter(|k| k.hour() % 12 == h).collect();
        let mut at = same.first().map_or(midnight + Duration::hours(i64::from(h)), |k| **k);
        // "21 Uhr", "21時": by the clock of 24 hours.
        if same.is_empty() && !names_hour(text, &spaced, &compact, at) {
            at += Duration::hours(12);
        }
        if !names_hour(text, &spaced, &compact, at) {
            return false;
        }
        let minutes = minutes_said(text, &spaced, &compact, at).unwrap_or(0);
        !same.iter().any(|k| k.minute() == minutes && !says_other_part(&spaced, &compact, **k))
    })
}

/// The words name `at` in full, to the minute, and no time but that and `beside`.
/// "Ten" is not half past ten. In a language whose days and hours are not known the
/// numbers do, when there are no others.
pub fn names_exactly(text: &str, at: NaiveDateTime, beside: &[NaiveDateTime]) -> bool {
    let known: Vec<NaiveDateTime> = std::iter::once(at).chain(beside.iter().copied()).collect();
    if names_beyond(text, &known) {
        return false;
    }
    if names_day_and_hour(text, at) {
        let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
        return minutes_said(text, &spaced, &compact, at).unwrap_or(0) == at.minute();
    }
    let mut numbers: Vec<u32> = text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).collect();
    let mut take = |any: &[u32]| numbers.iter().position(|n| any.contains(n)).map(|i| numbers.remove(i)).is_some();
    let of = |t: &NaiveDateTime| (t.day(), [t.hour(), if t.hour() % 12 == 0 { 12 } else { t.hour() % 12 }]);
    let (day, hours) = of(&at);
    if !(take(&[day]) && take(&hours)) || (at.minute() != 0 && !take(&[at.minute()])) {
        return false;
    }
    let rest: Vec<u32> = known.iter().flat_map(|k| [k.day(), k.month(), of(k).1[0], of(k).1[1], k.minute(), k.year() as u32]).chain([0]).collect();
    numbers.iter().all(|n| rest.contains(n))
}

/// Folded text in a script without spaces, or Korean, with a space where it
/// names the weekday, the date, the hour or the part of the day of `at`.
pub fn cut_time(folded: &str, at: NaiveDateTime) -> String {
    let d = at.weekday().num_days_from_monday() as usize;
    let nth = |s: &str| s.chars().nth(d).unwrap_or_default();
    let mut words: Vec<String> = vec![
        format!("星期{}", nth(DAYS_ZH)), format!("礼拜{}", nth(DAYS_ZH)), format!("周{}", nth(DAYS_ZH)), format!("{}曜日", nth(DAYS_JA)), format!("{}曜", nth(DAYS_JA)),
        format!("{}요일", nth(DAYS_KO)),
    ];
    if d == 6 {
        words.extend(["星期天".into(), "礼拜天".into()]);
    }
    for n in [at.day().to_string(), date_zh(at.day() as usize)] {
        for month in [String::new(), format!("{}月", at.month()), format!("{}月", NUMBERS_ZH[at.month() as usize]), format!("{}월 ", at.month()), format!("{}월", at.month())] {
            words.extend(["号", "日", "일"].map(|end| format!("{month}{n}{end}")));
        }
    }
    let after: &[&str] = match at.minute() {
        0 => &["", "整", "钟", " 정각"],
        30 => HALF_GLUED,
        _ => &[],
    };
    for (n, ends) in hours_glued(at) {
        words.extend(ends.iter().flat_map(|e| after.iter().map(move |a| (e, a))).map(|(e, a)| format!("{n}{e}{a}")));
        words.push(format!("{n}:{:02}", at.minute()));
        words.push(format!("{n} {:02}", at.minute()));
    }
    words.extend(PARTS_GLUED.iter().filter(|(p, _)| p.fits(at.hour())).flat_map(|(_, list)| list.iter().map(|w| w.to_string())));
    words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
    words.iter().fold(folded.to_string(), |mut text, word| {
        loop {
            let found = numbers(&text, word).next();
            let Some(i) = found else {
                return text;
            };
            text.replace_range(i..i + word.len(), " ");
        }
    })
}

/// The hour of `at` in English, on a clock of twelve.
pub fn hour_word(at: NaiveDateTime) -> &'static str {
    HOURS_EN[if at.hour() % 12 == 0 { 12 } else { at.hour() as usize % 12 }]
}

/// A word of a folded text in a script with spaces that says when `at` is: its
/// weekday, its hour, its date, its part of the day.
pub fn is_time_word(word: &str, at: NaiveDateTime) -> bool {
    let (h, h12) = (at.hour(), if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 });
    let n = h12 as usize;
    let digits = word.trim_end_matches(|c: char| !c.is_ascii_digit());
    let end = &word[digits.len()..];
    let hour = |s: &str| s == h.to_string() || s == h12.to_string();
    let half = at.minute() == 30;
    let weekday = DAYS[at.weekday().num_days_from_monday() as usize].iter().flat_map(|d| d.split(' ')).any(|d| word.strip_prefix(d).is_some_and(|rest| matches!(rest, "" | "s")));
    let part = |w: &str| PARTS.iter().any(|(p, list)| list.contains(&w) && p.fits(at.hour()));
    weekday
        || (hour(digits) && (matches!(end, "" | "h" | "uhr") || part(end)))
        || (digits == at.day().to_string() && matches!(end, "" | "th" | "st" | "nd" | "rd" | "er" | "o"))
        || (end.is_empty() && !digits.is_empty() && digits == format!("{:02}", at.minute()))
        || [HOURS_EN, HOURS_ES, HOURS_PT, HOURS_FR, HOURS_DE].iter().any(|list| list[n] == word)
        || (h > 12 && [LATE_FR, LATE_ES, LATE_PT, LATE_DE].iter().any(|list| list[h as usize - 13].split(' ').any(|w| w == word)))
        || IN_WORDS.of_day[at.day() as usize].contains(word)
        || (half && matches!(word, "half" | "past" | "thirty" | "media" | "demie" | "meia" | "et" | "e" | "y" | "halb"))
        || (half && word == HOURS_DE[n % 12 + 1])
        || CLOCK_WORDS.contains(&word)
        || part(word)
}

/// The caller's words name the day or the hour of `at`, the appointment they
/// have. What `others`, the times this call is about, share with it does not
/// count. It knows the languages Bageo itself is in; in another one it hears less.
pub fn speaks_of(text: &str, at: NaiveDateTime, others: &[NaiveDateTime]) -> bool {
    let (spaced, compact) = (crate::urgency::fold_spaced(text), crate::urgency::fold_compact(text));
    let (weekday, of_month) = names_day(&spaced, &compact, at);
    (names_hour(text, &spaced, &compact, at) && !others.iter().any(|o| same_hour(o.time(), at.time())))
        || (weekday && !others.iter().any(|o| o.weekday() == at.weekday()))
        || (of_month && !others.iter().any(|o| o.day() == at.day()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyday_words_are_no_wish_to_cancel_or_change() {
        for said in ["يوم الغد", "بعد الغداء", "الغرفة", "I'm over at my mother's on Friday", "I am a reporter", "a news reporter calling"] {
            assert!(!wants_cancel(said) && !wants_change(said) && !wants_move(said), "{said}");
        }
        for said in [
            "我要取消", "我想cancel", "キャンセルしたい", "예약 취소할게요", "Please cancel it", "I cancelled", "call off the visit", "Quiero cancelarlo", "Je dois annuler",
            "Ich muss die Terminabsage machen", "Quero desmarcar", "Saya mau membatalkan", "Tôi muốn hủy lịch", "iptal etmek istiyorum", "отменить запись",
            "أريد إلغاء الموعد", "ألغي الحجز من فضلك", "ألغيه", "وإلغاء الحجز", "للإلغاء", "سألغي الموعد", "الغوا الحجز",
        ] {
            assert!(wants_cancel(said), "{said}");
        }
        for said in [
            "想改期", "時間を変更したい", "시간 바꿀게요", "Can we reschedule?", "Could you move it?", "I moved", "changing is fine, change it", "Quiero cambiar la hora",
            "Je voudrais reporter mon rendez-vous", "Pouvez-vous le reporter", "Je veux changer", "Können wir das ändern", "Wir müssen umbuchen", "Die Terminverschiebung",
            "Preciso remarcar", "Bisa diubah?", "Tôi muốn đổi lịch", "перенести запись", "تغيير الموعد",
        ] {
            assert!(wants_move(said), "{said}");
        }
    }

    /// January 2030; the 7th is a Monday.
    fn at(day: u32, h: u32, m: u32) -> NaiveDateTime {
        date(day).and_hms_opt(h, m, 0).unwrap()
    }

    fn date(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2030, 1, day).unwrap()
    }

    /// To the minute, and no other time beside it unless that is known.
    #[test]
    fn a_time_named_exactly_is_that_one_and_no_other() {
        let (ten, half) = (at(7, 10, 0), at(7, 10, 30));
        for said in ["週一十點", "1月7號星期一上午10:00", "Monday at ten", "January 7th at 10 00 a.m.", "月曜日の午前10時", "월요일 오전 10시", "el lunes 7 a las 10", "lundi à 10 h", "Montag um 10 Uhr", "segunda-feira às 10h", "ngày 7 lúc 10 giờ", "tanggal 7 jam 10"] {
            assert!(names_exactly(said, ten, &[]) && !names_exactly(said, half, &[]), "{said}");
        }
        for said in ["週一十點半", "星期一上午10:30", "Monday at 10:30", "Monday at ten thirty", "月曜日の午前10時30分", "월요일 오전 10시 30분", "Montag um 10 Uhr 30", "lundi à 10 h 30"] {
            assert!(names_exactly(said, half, &[]) && !names_exactly(said, ten, &[]), "{said}");
        }
        for said in ["週一十點十五分", "週一十點一刻", "Monday at 10:15", "Monday at ten fifteen", "月曜10時15分", "週一十點或十一點", "週一還是週二十點", "Monday at ten or Tuesday at ten", "週一晚上十點", "Monday at 10 p.m.", "十點", "週一", "ngày 7 lúc 10 giờ 15"] {
            assert!(!names_exactly(said, ten, &[]), "{said}");
        }
        // The one it is a new time of may be named with it.
        let said = "把週二十一點的改到週一十點";
        assert!(!names_exactly(said, ten, &[]) && names_exactly(said, ten, &[at(8, 11, 0)]));
    }

    /// "Tên", a name, is the English ten without its accent, and "tối mai" has the word of
    /// May: a Vietnamese shop that read the booking back had named another hour.
    #[test]
    fn vietnamese_words_are_no_english_hour_and_no_may() {
        let at = |d: u32, h: u32| chrono::NaiveDate::from_ymd_opt(2027, 1, d).unwrap().and_hms_opt(h, 0, 0).unwrap();
        let today = at(2, 0).date();
        for said in ["bàn cho 5 người vào 7:00 tối mai dưới tên Nguyễn Văn An", "Đặt tối mai 5 người lúc 7:00, tên An", "7 giờ tối mai, tên An", "TÊN AN, 7:00 TỐI MAI"] {
            assert!(!names_beyond_on(said, &[at(3, 19)], today), "{said}");
        }
        for said in ["8:00 tối mai, tên An", "7:00 ngày 5 tháng 5, tên An", "le 5 mai à 19 heures", "am 5. Mai um 19 Uhr", "ten tomorrow", "Ten, please", "at ten"] {
            assert!(names_beyond_on(said, &[at(3, 19)], today), "{said}");
        }
    }
    /// The month, the year and "next week" have to fit as well: in 2027 February 7th and
    /// March 7th are both a Sunday.
    #[test]
    fn a_time_named_exactly_is_in_the_month_that_was_said() {
        let of = |y: i32, m: u32, d: u32| NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(10, 0, 0).unwrap();
        let (feb, march) = (of(2027, 2, 7), of(2027, 3, 7));
        let wrong: Vec<&str> = [
            "三月7號星期日上午十點", "3月7號星期日上午十點", "3月7日日曜日の午前10時", "3월 7일 일요일 오전 10시", "Sunday, March 7th at 10 am", "the 7th of March, Sunday at ten", "el domingo 7 de marzo a las 10", "dimanche 7 mars à 10 h", "Sonntag, den 7. März um 10 Uhr",
            "domingo, 7 de março às 10h", "ngày 7 tháng 3 lúc 10 giờ", "ngày 7 tháng ba lúc 10 giờ", "tanggal 7 Maret jam 10", "วันที่ 7 มีนาคม เวลา 10 โมง", "يوم 7 مارس الساعة 10", "3/7 星期日 10:00", "2027年3月7號星期日上午十點",
        ]
        .into_iter()
        .filter(|said| !names_exactly(said, march, &[]) || names_exactly(said, feb, &[]))
        .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        for said in ["Sunday the 7th at 10, may I cancel it?", "April, Sunday the 7th at ten, right?", "Marco, domingo 7 a las 10, ¿verdad?", "ngày mai 10 giờ", "二月七號星期日上午十點", "2/7 星期日 10:00"] {
            assert!(!other_date(said, &[feb], Some(feb.date() - Duration::days(1))), "{said}");
        }
        // A Thursday; the Monday after it, and the one after that.
        let (today, monday, later) = (NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(), of(2026, 12, 28), of(2027, 1, 4));
        for (said, fits, not) in [
            ("下週一上午十點", monday, later), ("下禮拜一上午十點", monday, later), ("下下週一上午十點", later, monday), ("来週の月曜10時", monday, later), ("다음 주 월요일 10시", monday, later), ("Monday next week at ten", monday, later), ("el lunes de la próxima semana", monday, later),
            ("lundi, la semaine prochaine", monday, later), ("Montag nächste Woche", monday, later), ("segunda da semana que vem", monday, later), ("thứ hai tuần sau", monday, later), ("Senin minggu depan", monday, later), ("الاثنين الأسبوع القادم", monday, later), ("วันจันทร์สัปดาห์หน้า", monday, later),
            ("明年一月四號", later, monday), ("下個月四號", later, monday), ("next month on the 4th", later, monday), ("今年", monday, later), ("next Monday at ten", later, of(2027, 2, 1)), ("明天上午十點", of(2026, 12, 25), monday), ("tomorrow at ten", of(2026, 12, 25), monday), ("the day after tomorrow", of(2026, 12, 26), monday),
        ] {
            assert!(!other_date(said, &[fits], Some(today)) && other_date(said, &[not], Some(today)), "{said}");
        }
        for said in ["I'll wait till then", "三個月", "那個禮拜一", "這次的星期一十點", "24/7", "月曜の十時"] {
            assert!(!other_date(said, &[monday], Some(today)), "{said}");
        }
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
    fn a_name_fits_however_it_is_said_but_not_loosely() {
        use NameFit::{Full, No, Part};
        for (said, left, fit) in [
            ("陳大文", "陈大文", Full),
            ("陳大文先生", "陳 大文", Full),
            ("Mr. ALEX Chen", "alex chen", Full),
            ("Chen, Alex", "Alex Chen", Full),
            ("José García", "jose garcia", Full),
            ("たなか様", "タナカさん", Full),
            ("김민수 씨", "김민수", Full),
            ("คุณสมชาย", "สมชาย", Full),
            ("Señora López", "Lopez", Full),
            ("Nguyễn Văn An", "nguyen van an", Full),
            ("господин Иванов", "Иванов", Full),
            ("Don", "don", Full),
            // Only a part of it.
            ("陳先生", "陳大文", Part),
            ("陳小姐", "陳先生", Part),
            ("小陳", "陳大文", Part),
            ("大文", "陳大文", Part),
            ("민수", "김민수", Part),
            ("Alex", "Alex Chen", Part),
            ("Mr Chen", "Alex Chen", Part),
            // Another one, or none at all.
            ("林大文", "陳大文", No),
            ("陳大明", "陳大文", No),
            ("Al", "Alex", No),
            ("Alexander", "Alex", No),
            ("A", "Alex A", No),
            ("先生", "陳大文", No),
            ("", "", No),
            ("Alex", "", No),
        ] {
            assert_eq!(name_fit(said, left), fit, "{said} / {left}");
            assert_eq!(name_fit(left, said), fit, "{left} / {said}");
        }
    }

    #[test]
    fn the_day_the_hour_and_the_name_only_tell_bookings_apart() {
        let known = |start: NaiveDateTime, name: &str| Known { starts: vec![start], name: name.into() };
        let hour = |h| NaiveTime::from_hms_opt(h, 0, 0);
        let said = |d: Option<u32>, time, name| Said { date: d.map(date), time, name };
        // One is the one, whatever is said of it.
        let one = [known(at(7, 10, 0), "佐藤健")];
        for any in [said(None, None, ""), said(Some(8), hour(11), "Bob"), said(Some(7), hour(10), "Sato")] {
            assert_eq!(fitting(&one, &any), vec![0], "{any:?}");
        }
        assert!(clashes(&one[0], &said(Some(8), hour(11), "")) && clashes(&one[0], &said(Some(8), None, "佐藤健")));
        for right in [said(None, None, ""), said(Some(7), hour(11), ""), said(Some(8), hour(22), ""), said(None, None, "Bob")] {
            assert!(!clashes(&one[0], &right), "{right:?}");
        }
        let many = [known(at(7, 10, 0), "陳大文"), known(at(7, 14, 0), "陳小美"), known(at(9, 10, 0), "陳大文")];
        for (what, fits) in [
            (said(None, None, ""), vec![0, 1, 2]),
            (said(Some(7), None, ""), vec![0, 1]),
            (said(Some(7), None, "陳先生"), vec![0, 1]),
            (said(Some(7), hour(2), "陳"), vec![1]),
            (said(Some(7), hour(2), "Bob"), vec![1]),
            (said(Some(7), None, "陳小美"), vec![1]),
            (said(Some(9), None, ""), vec![2]),
            (said(Some(9), hour(3), "Bob"), vec![2]),
            (said(None, hour(14), ""), vec![1]),
            (said(None, None, "陳小美"), vec![1]),
            // A day none of them is on settles nothing.
            (said(Some(8), hour(14), "陳小美"), vec![0, 1, 2]),
        ] {
            assert_eq!(fitting(&many, &what), fits, "{what:?}");
        }
        // Known by the time it is to move to as well.
        let moved = [Known { starts: vec![at(7, 10, 0), at(8, 14, 0)], name: String::new() }, known(at(8, 11, 0), "")];
        assert_eq!(fitting(&moved, &said(Some(8), hour(2), "")), vec![0]);
    }

    /// The day or the hour of the one they have, in the languages Bageo is in.
    /// What is as much the new time's tells nothing.
    #[test]
    fn a_caller_is_heard_to_speak_of_the_time_they_have() {
        // Monday the 7th at ten; the new time is Thursday the 10th at one.
        let (old, new) = (at(7, 10, 0), at(10, 13, 0));
        for text in [
            "我十點的那個", "10點的沒辦法", "那個十點半的，不是，十點的", "禮拜一的那個", "星期一沒空了", "7號那天", "七號不行", "十時の予約なんですが", "月曜日のなんですが",
            "원래 열 시인데", "월요일 예약이요", "ten doesn't work for me after all", "I'm down for 10:00", "the one at 10 am", "Monday's not good", "the 7th is no good",
            "la de las diez", "la del lunes", "celui de dix heures", "lundi je ne peux pas", "um zehn Uhr geht nicht", "am Montag kann ich nicht", "a das dez não dá",
        ] {
            assert!(speaks_of(text, old, &[new]), "{text}");
        }
        for text in [
            "一點好，掰", "下午一點有空嗎", "禮拜四下午一點", "十一點", "二十七號", "我們有十個人", "早一點", "often", "for ten people", "one o'clock Thursday", "el jueves a la una",
            "Donnerstag um eins", "목요일 한 시", "木曜日の一時",
        ] {
            assert!(!speaks_of(text, old, &[new]), "{text}");
        }
        // Ten again, another day; Monday again, another hour.
        assert!(!speaks_of("禮拜四十點可以嗎", old, &[at(10, 10, 0)]) && speaks_of("禮拜一改禮拜四，十點", old, &[at(10, 10, 0)]));
        assert!(!speaks_of("Monday at one", old, &[at(7, 13, 0)]));
    }

    #[test]
    fn words_of_a_change_are_heard_in_many_languages() {
        for text in [
            "我要取消禮拜一十點的", "想改時間", "我想改預約時間", "可以改一下時間嗎", "予約をキャンセルしたいのですが", "예약 취소하려고요", "I'd like to cancel Monday's", "can we reschedule",
            "Quiero anular la cita", "je voudrais annuler", "Ich möchte absagen", "quero desmarcar", "vorrei disdire", "хочу отменить запись", "ขอยกเลิกนัด",
            "tôi muốn hủy lịch", "mau batalkan janji", "أريد إلغاء الموعد", "अपॉइंटमेंट रद्द करना है", "randevumu iptal", "chcę odwołać wizytę",
        ] {
            assert!(wants_change(text), "{text}");
        }
        assert!(!wants_change("請問王先生在嗎") && !wants_change("Hello, is this the office?"));
    }

    #[test]
    fn only_plain_words_ask_to_move_an_appointment() {
        for text in [
            "我想改時間", "我想改預約的時間", "我的預約想改晚一點", "可以改到三點嗎", "予約を三時に変更したいのですが", "예약을 세 시로 옮기고 싶어요", "I'd like to move my appointment to three",
            "can we reschedule", "Quiero cambiar mi cita a las tres", "je voudrais déplacer mon rendez-vous", "Ich möchte den Termin verschieben", "quero remarcar",
        ] {
            assert!(asks_to_move(text) && wants_move(text), "{text}");
        }
        // It may be: not enough to touch what they have.
        for text in ["Can I change it to one?", "三時に変更で", "可以換到一點嗎", "I want to cancel my appointment", "我要取消預約"] {
            assert!(!asks_to_move(text) && wants_move(text), "{text}");
        }
        for text in ["I'd like to book my appointment for an oil change", "Quiero una cita para un cambio de aceite", "We want to move house next month", "可以約一點嗎", "予約したいのですが"] {
            assert!(!asks_to_move(text) && !wants_move(text), "{text}");
        }
    }

    #[test]
    fn a_new_time_and_one_more_appointment_are_told_apart() {
        for text in [
            "我原本十點的想改成下午一點，好，掰", "可以換到一點嗎", "幫我挪到下午", "可以換成三點嗎", "一時に変えたいのですが", "한 시로 옮겨 주세요", "Could you make it one instead?",
            "Can we push my ten o'clock back", "¿La cambiamos a la una?", "On peut repousser à treize heures ?", "Können wir den Termin ändern?", "Dá para trocar para as treze?",
        ] {
            assert!(wants_move(text) && !wants_another(text), "{text}");
        }
        for text in [
            "再幫我約一個", "我想另外約禮拜五", "もう一件お願いします", "別の予約もお願いします", "예약 하나 더 할게요", "I'd like another appointment", "quiero otra cita", "encore un rendez-vous",
            "Ich brauche noch einen Termin", "quero mais uma consulta",
        ] {
            assert!(wants_another(text) && !wants_change(text), "{text}");
        }
        for text in ["可以另外約時間嗎", "請問一點有空嗎", "Is one o'clock free?"] {
            assert!(!wants_another(text) && !wants_change(text), "{text}");
        }
        // Too loose to count a yes to cancelling from.
        assert!(!wants_change("我想改成一點") && !wants_change("make it one instead"));
    }

    /// The caller wants it cancelled, wants another time, in each of `rows`.
    fn wants(rows: &[(&str, bool, bool)]) {
        let wrong: Vec<String> = rows
            .iter()
            .filter(|(text, off, moved)| wants_cancel(text) != *off || (wants_move(text) && !wants_cancel(text)) != *moved)
            .map(|(text, ..)| format!("{text}: cancel={} move={}", wants_cancel(text), wants_move(text)))
            .collect();
        assert!(wrong.is_empty(), "{} of {}: {wrong:#?}", wrong.len(), rows.len());
    }

    /// A no before or after the word takes it back, in every language; what else
    /// is said in the sentence still counts.
    #[test]
    fn a_no_to_cancelling_or_moving_is_no_wish_for_it() {
        wants(&[
            ("不取消，只是要把時間改到星期二", false, true), ("好好先生打電話來，不是要取消", false, false), ("不取消，只是要把时间改到周二", false, true), ("郝先生打电话来，不是要取消", false, false),
            ("dont cancel, just move it to tuesday", false, true), ("no canceles, solo cambiala al martes", false, true), ("ne l'annulez pas, reportez-le seulement", false, true), ("nicht absagen, nur verschieben", false, true),
            ("キャンセルはしないで、時間だけ変えて", false, true), ("キャンセル待ちです、取り消さないで", false, false), ("취소하지 말고 시간만 바꿔 주세요", false, true), ("영화 보러 가요, 약속은 안 바꿔요", false, false),
            ("취소선 그어요, 예약은 그대로", false, false), ("nao cancela, so muda o horario", false, true), ("nao e para cancelar, e so um oi", false, false),
            // yue, th, id, ms, fil, ru, tr, it, nl, hi, pl, ar
            ("先唔好取消，我再確認", false, false), ("อย่ายกเลิก ฉันยังไป", false, false), ("jangan dibatalkan, saya tetap datang", false, false), ("jangan batal, saya tetap datang", false, false),
            ("huwag i-cancel, pupunta pa rin ako", false, false), ("не отменяйте, я приду", false, false), ("iptal etme, geleceğim", false, false), ("non annullare, vengo lo stesso", false, false),
            ("niet annuleren, ik kom toch", false, false), ("रद्द मत करना, मैं आऊँगा", false, false), ("nie odwołuj, i tak przyjdę", false, false), ("لا تغيير، نفس الوقت", false, false),
            ("मत बदलना, वही समय ठीक है", false, false), ("non cambiare, va bene così", false, false),
        ]);
    }

    /// What is not to be changed, or when it is, may stand between the no and the
    /// word, and in German and Dutch the no comes last.
    #[test]
    fn a_no_counts_across_what_it_is_about() {
        wants(&[
            ("別把禮拜一十點的取消", false, false), ("不要禮拜一的取消", false, false), ("别把时间改到星期二", false, false), ("Bitte verlegen Sie den Termin nicht", false, false), ("Bitte verschieben Sie den Termin am Montag um zehn Uhr nicht", false, false),
            ("Bitte nicht den Termin am Montag absagen", false, false), ("Bitte verschieben Sie Ihren Termin nicht", false, false), ("Bitte stornieren Sie Ihre Buchung nicht", false, false), ("Verschieb deinen Termin bitte nicht", false, false),
            ("Annuleer de afspraak van maandag alstublieft niet", false, false), ("取り消さずにお願いします", false, false), ("時間は変えずにお願いします", false, false),
            // The no is to something else.
            ("我那天不行把禮拜一十點的取消", true, false), ("把別的取消", true, false), ("Bitte absagen ich komme nicht", true, false), ("cancela la cita no puedo ir", true, false), ("absagen nicht verschieben", true, false), ("キャンセルのはずです", true, false),
        ]);
    }

    /// A house, a job, money or oil is no appointment, nor is a word that only
    /// begins like one of these.
    #[test]
    fn what_moves_or_changes_has_to_be_the_appointment() {
        wants(&[
            ("我改到你家樓下等，不是改時間", false, false), ("我改到你家楼下等，不是改时间", false, false), ("I moved house, monday at ten still stands", false, false), ("Reporter Lin calling about the monday slot", false, false),
            ("el tipo de cambio esta mal, no es la cita", false, false), ("mon deplacement est lundi, ce n'est pas un report", false, false), ("je suis reporter, j'appelle pour lundi", false, false), ("der verleger ruft am montag an", false, false),
            ("เลื่อนตำแหน่งที่ทำงาน ไม่เกี่ยวกับนัด", false, false), ("ชื่อเลื่อน ไม่ใช่ขอเลื่อนนัด", false, false), ("суп отменный, это не отмена записи", false, false), ("بعد الغداء مو إلغاء", false, false),
            ("तेल बदलना है गाड़ी का, अपॉइंटमेंट नहीं", false, false), ("cambio olio, non dell'appuntamento", false, false),
        ]);
    }

    /// The same rules on sentences nobody wrote them for.
    #[test]
    fn a_no_is_heard_only_where_it_belongs() {
        wants(&[
            ("我沒有說要取消，我是問能不能帶朋友", false, false), ("I'm not calling to cancel, can we push it back an hour", false, true), ("Ich möchte den Termin gar nicht stornieren", false, false), ("On ne change rien, gardez l'heure", false, false),
            ("vou mudar de emprego, a consulta fica igual", false, false),
            // The no is to something else.
            ("내일 못 가서 예약 취소하려고요", true, false), ("明日行けないのでキャンセルしたいです", true, false),
        ]);
        wants(&[
            ("Stornieren Sie die Buchung für Mittwoch bitte noch nicht", false, false), ("予約は変更せずにそのままで", false, false), ("拜託別把我們下週三晚上的位子取消", false, false),
            ("Non posso venire lunedì, annulli l'appuntamento", true, false), ("把禮拜三下午的那個取消，我不去了", true, false), ("Я не смогу в понедельник, отмените запись", true, false),
        ]);
        // Said without a pause, a suggestion, "have to".
        wants(&[
            ("我不能去了要取消", true, false), ("不好意思我要取消", true, false), ("那天不可以要取消", true, false), ("能不能幫我取消", true, false), ("I can't come please cancel it", true, false), ("no please cancel it", true, false),
            ("why don't you cancel it", true, false), ("Can't you cancel it?", true, false), ("no puedo ir cancela la cita", true, false), ("não vou cancela por favor", true, false), ("je viens pas annulez", true, false),
            ("キャンセルしなければなりません", true, false), ("취소 안 돼요?", true, false), ("tak, odwołać wizytę", true, false), ("Je voudrais reporter mon rendez-vous", false, true), ("改到我家樓下禮拜三", false, true),
        ]);
    }

    /// Spelled in one with its pronoun; a day and an hour past noon in words.
    #[test]
    fn a_cancellation_and_another_time_are_heard_in_words() {
        wants(&[("anulala por favor", true, false)]);
        let wrong: Vec<&str> = ["der achte um zwanzig", "le huit a vingt heures"].into_iter().filter(|text| !speaks_of_another(text, at(7, 10, 0))).collect();
        assert!(wrong.is_empty(), "{wrong:?}");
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
