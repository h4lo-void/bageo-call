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

/// What the caller said of theirs.
#[derive(Debug, Clone, Copy, Default)]
pub struct Said<'a> {
    pub date: Option<NaiveDate>,
    /// Too easy to guess: only tells apart what the day or the name fits.
    pub time: Option<NaiveTime>,
    pub name: &'a str,
}

impl Said<'_> {
    /// A day or a name was said.
    pub fn tells(&self) -> bool {
        self.date.is_some() || self.named()
    }

    fn named(&self) -> bool {
        !name_words(self.name).is_empty()
    }

    /// What is still to be said before anything is compared: the day, and with
    /// it the hour or the name. It goes by what was said alone.
    pub fn missing(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.date.is_none() {
            out.push("date");
        }
        if self.time.is_none() && !self.named() {
            out.push("time or name");
        }
        out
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
}

/// `said` may be of `known`, which the caller has shown to be theirs already. A
/// name written otherwise counts for nothing beside the right day.
pub fn agrees(known: &Known, said: &Said<'_>) -> bool {
    known.is_at(said.date, said.time) && (!said.named() || said.date.is_some() || name_fit(said.name, &known.name) != NameFit::No)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Found {
    One(usize),
    /// Too little was said to look ([`Said::missing`]).
    NeedMore,
    /// None fits, or more than one does: which of the two is not told.
    Nothing,
}

/// The booking of `known` the caller means. Whoever has the number may be
/// anybody (a phone lent, a line shared, a caller ID made up), so they have to
/// say its day and with it its hour or the name it was left under, and exactly
/// one has to fit. The day has to be right, and one of the other two: a name is
/// misheard or written in other letters ("Sato" for 佐藤), an hour mixed up. A
/// family name is a name. One that both fit stands before one that only one of
/// them does.
pub fn find(known: &[Known], said: &Said<'_>) -> Found {
    if !said.missing().is_empty() {
        return Found::NeedMore;
    }
    let fits = known.iter().enumerate().filter(|(_, k)| k.is_at(said.date, None)).map(|(i, k)| {
        let hour = said.time.is_some() && k.is_at(said.date, said.time);
        (i, hour, name_fit(said.name, &k.name))
    });
    let mut fits: Vec<(usize, bool, NameFit)> = fits.filter(|(_, hour, name)| *hour || *name != NameFit::No).collect();
    if fits.iter().any(|(_, hour, name)| *hour && *name != NameFit::No) {
        fits.retain(|(_, hour, name)| *hour && *name != NameFit::No);
    }
    if fits.iter().all(|(.., name)| *name != NameFit::No) && fits.iter().any(|(.., name)| *name == NameFit::Full) {
        fits.retain(|(.., name)| *name == NameFit::Full);
    }
    match fits[..] {
        [(i, ..)] => Found::One(i),
        _ => Found::Nothing,
    }
}

/// Words of a caller who wants something cancelled or moved, folded and without
/// spaces. One not on the list only costs a question more.
const CHANGE_WORDS: &[&str] = &[
    "取消", "改期", "改时间", "改到", "改约", "延期", "不去了", "キャンセル", "取り消", "取りやめ", "変更", "ずらし", "취소", "변경", "바꾸", "바꿔", "옮기", "미루",
    "cancel", "reschedul", "calloff", "move", "change", "anular", "cambiar", "annul", "deplac", "decaler", "reporter", "absag", "stornier",
    "verschieb", "verleg", "desmarc", "remarcar", "mudar", "disdi", "spostar", "rimandar", "отмен", "перенес", "ยกเลิก", "เลื่อน", "huylich",
    "huyhen", "doilich", "doigio", "batal", "ubah", "الغ", "تاجيل", "تغيير", "रद्द", "बदल", "iptal", "ertele", "odwol", "przeloz",
];

pub fn wants_change(text: &str) -> bool {
    let said = crate::urgency::fold_compact(text);
    CHANGE_WORDS.iter().any(|w| said.contains(w))
}

/// More ways to ask for another time. Too loose for [`wants_change`], which a yes
/// to cancelling may count from: these only help tell, once the call is over,
/// whether a time asked for is a new time of an appointment.
const MOVE_WORDS: &[&str] = &[
    "改成", "改為", "改在", "換到", "換成", "換時間", "挪到", "挪成", "移到", "調到", "調整時間", "延後", "延到", "推遲", "変え", "移して", "移したい", "遅らせ", "早めて",
    "振り替え", "바꿀", "옮길", "옮겨", "연기", "당겨", "늦춰", "instead", "push it", "push my", "push back", "push that", "postpone", "switch it", "switch my",
    "another time", "different time", "cambio", "cambia", "aplaz", "pospon", "mover", "muev", "adelantar", "retras", "repouss", "avancer", "autre heure",
    "ändern", "verschob", "wechseln", "umbuchen", "andere zeit", "trocar", "adiar", "alterar", "antecipar", "passar para", "outro horário",
];

/// The caller's words may be about another time for an appointment they have.
pub fn wants_move(text: &str) -> bool {
    wants_change(text) || has_words(text, MOVE_WORDS)
}

/// Words of a caller who wants one more appointment beside the ones they have.
const ANOTHER_WORDS: &[&str] = &[
    "再幫我約", "再幫我訂", "再約一", "再訂一", "多約一", "多訂一", "另外約", "另外幫我約", "另外再約", "另外訂", "另外再訂", "另約一", "加約", "另一個預約", "もう一件", "もう1件",
    "もう一つ予約", "もうひとつ予約", "別の予約", "別に予約", "追加で予約", "予約を追加", "예약 하나 더", "하나 더 예약", "하나 더 잡", "추가로 예약", "추가 예약", "따로 예약",
    "another appointment", "another booking", "another one", "one more appointment", "one more booking", "second appointment", "second booking",
    "additional appointment", "additional booking", "extra appointment", "separate appointment", "otra cita", "otra reserva", "una cita más", "cita adicional",
    "segunda cita", "un autre rendez-vous", "encore un rendez-vous", "deuxième rendez-vous", "rendez-vous supplémentaire", "noch einen termin", "weiteren termin",
    "zweiten termin", "zusätzlichen termin", "outra reserva", "outra consulta", "outro agendamento", "mais uma reserva", "mais uma consulta", "mais um agendamento",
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
    fn a_booking_is_found_by_its_day_with_the_hour_or_the_name() {
        let known = |start: NaiveDateTime, name: &str| Known { starts: vec![start], name: name.into() };
        let hour = |h| NaiveTime::from_hms_opt(h, 0, 0);
        let said = |d: Option<u32>, time, name| Said { date: d.map(date), time, name };
        let one = [known(at(7, 10, 0), "陳大文")];
        // Too little, whatever there is: only what was said decides.
        for all in [&one[..], &[]] {
            for little in [said(None, None, ""), said(Some(7), None, ""), said(Some(7), None, "先生"), said(None, hour(10), "陳大文"), said(None, None, "陳大文"), said(None, hour(10), "")] {
                assert_eq!(find(all, &little), Found::NeedMore, "{little:?}");
            }
        }
        for right in [said(Some(7), hour(10), ""), said(Some(7), None, "陳先生"), said(Some(7), hour(10), "林大文"), said(Some(7), hour(3), "陳大文"), said(Some(7), hour(22), "")] {
            assert_eq!(find(&one, &right), Found::One(0), "{right:?}");
        }
        for wrong in [said(Some(8), hour(10), "陳大文"), said(Some(7), hour(11), ""), said(Some(7), None, "林大文"), said(Some(7), hour(11), "林大文")] {
            assert_eq!(find(&one, &wrong), Found::Nothing, "{wrong:?}");
            assert_eq!(find(&[], &wrong), Found::Nothing);
        }
        // Left without a name: only the hour finds it.
        let nameless = [known(at(7, 10, 0), "")];
        assert_eq!(find(&nameless, &said(Some(7), hour(10), "Alex")), Found::One(0));
        assert_eq!(find(&nameless, &said(Some(7), None, "Alex")), Found::Nothing);
        // The day and the hour have to be of the same one of its times.
        let moved = [Known { starts: vec![at(7, 10, 0), at(8, 14, 0)], name: String::new() }];
        assert_eq!(find(&moved, &said(Some(7), hour(2), "")), Found::Nothing);
        assert_eq!(find(&moved, &said(Some(8), hour(2), "")), Found::One(0));

        let many = [known(at(7, 10, 0), "陳大文"), known(at(7, 14, 0), "陳小美"), known(at(9, 10, 0), "陳大文")];
        assert_eq!(find(&many, &said(Some(7), None, "陳先生")), Found::Nothing, "a family name two of the day have");
        assert_eq!(find(&many, &said(Some(7), hour(2), "陳")), Found::One(1), "and the hour tells them apart");
        assert_eq!(find(&many, &said(Some(7), None, "陳小美")), Found::One(1));
        assert_eq!(find(&many, &said(Some(7), hour(2), "")), Found::One(1), "two o'clock for 14:00");
        assert_eq!(find(&many, &said(Some(9), None, "陳")), Found::One(2));
        assert_eq!(find(&many, &said(Some(7), hour(10), "陳小美")), Found::Nothing, "the hour of one and the name of the other");
    }

    #[test]
    fn a_name_misheard_or_in_other_letters_does_not_hide_the_time() {
        let known = |day, h, name: &str| Known { starts: vec![at(day, h, 0)], name: name.into() };
        let said = |day: u32, h: Option<u32>, name| Said { date: Some(date(day)), time: h.and_then(|h| NaiveTime::from_hms_opt(h, 0, 0)), name };
        for (left, heard) in [("佐藤健", "Sato"), ("佐藤健", "Sato Takeru"), ("陳怡君", "陳奕君"), ("김민수", "Kim Minsu"), ("Müller", "Miller"), ("Иванов", "Ivanov")] {
            let two = [known(7, 10, left), known(7, 14, "Alex")];
            for all in [&two[..1], &two[..]] {
                assert_eq!(find(all, &said(7, Some(10), heard)), Found::One(0), "{heard}");
                // Without the right hour that name is a wrong one, and a wrong day is wrong.
                assert_eq!(find(all, &said(7, Some(11), heard)), Found::Nothing, "{heard}");
                assert_eq!(find(all, &said(8, Some(10), left)), Found::Nothing, "{heard}");
            }
            // Shown to be theirs before, the day is enough to speak of it.
            assert!(agrees(&two[0], &said(7, None, heard)) && !agrees(&two[0], &said(8, None, left)) && !agrees(&two[0], &said(7, Some(11), left)));
        }
    }

    #[test]
    fn words_of_a_change_are_heard_in_many_languages() {
        for text in [
            "我要取消禮拜一十點的", "想改時間", "予約をキャンセルしたいのですが", "예약 취소하려고요", "I'd like to cancel Monday's", "can we reschedule",
            "Quiero anular la cita", "je voudrais annuler", "Ich möchte absagen", "quero desmarcar", "vorrei disdire", "хочу отменить запись", "ขอยกเลิกนัด",
            "tôi muốn hủy lịch", "mau batalkan janji", "أريد إلغاء الموعد", "अपॉइंटमेंट रद्द करना है", "randevumu iptal", "chcę odwołać wizytę",
        ] {
            assert!(wants_change(text), "{text}");
        }
        assert!(!wants_change("請問王先生在嗎") && !wants_change("Hello, is this the office?"));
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
