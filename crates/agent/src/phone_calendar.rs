//! The phone's own calendar over its control connection: `calendar_request`
//! out, `calendar_result` back. This is the protocol (types, requests, reply
//! parsing) and [`CalendarPort`]; [`crate::callback::ControlRegistry`] carries
//! it, only to phones whose hello or status says `calendar`.
//!
//! Times are local, `YYYY-MM-DDTHH:MM`, of the zone a request names for them,
//! else the phone's; event ids `dev:<number>`.
//! A reply that does not read as its op's answer is refused whole: a calendar
//! that could not be read must never look like a free one.

use std::future::Future;
use std::time::Duration;

use chrono::NaiveDateTime;
use serde_json::{json, Value};

/// How long `busy` and `status` wait for the phone.
pub const QUERY_WAIT: Duration = Duration::from_secs(3);
/// How long `book`, `move`, `cancel` and `describe` wait for the phone.
pub const WRITE_WAIT: Duration = Duration::from_secs(5);
/// A `busy` answer from a phone whose clock is further off than this is not used.
const CLOCK_SKEW_MAX_MINUTES: i64 = 10;
/// Merged busy spans one answer may hold.
const BUSY_MAX: usize = 2000;
/// Events one `status` request may ask about.
pub const STATUS_MAX: usize = 100;
const STAMP: &str = "%Y-%m-%dT%H:%M";

/// What the phone's app may do with its calendar (`calendar` in hello and status).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    ReadWrite,
    ReadOnly,
    /// The app knows the requests but has no permission.
    NoAccess,
}

impl Capability {
    /// None = the message does not say (or says something unknown): not supported.
    pub fn from_msg(msg: &Value) -> Option<Self> {
        match msg.get("calendar")?.as_str()? {
            "rw" => Some(Self::ReadWrite),
            "r" => Some(Self::ReadOnly),
            "none" => Some(Self::NoAccess),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalendarError {
    NoPermission,
    ReadOnly,
    NoCalendar,
    Locked,
    ProviderError,
    Taken,
    Gone,
    Changed,
    BadTime,
    /// Written, but what was read back is not what was asked for; the number of
    /// the event when the phone says it (it may still be in the calendar).
    Unverified(Option<u64>),
    BadRequest,
    /// No control connection from that phone (or it dropped before answering).
    Offline,
    /// The app did not say `calendar`, or its connection skipped the link check.
    Unsupported,
    /// No answer in time; a write may still happen ([`LateWrite`]).
    Timeout,
}

impl CalendarError {
    /// A phone's `error` code; one not known reads as `provider_error`.
    /// `event`: the event it names.
    fn from_phone(code: &str, event: Option<u64>) -> Self {
        match code {
            "no_permission" => Self::NoPermission,
            "read_only" => Self::ReadOnly,
            "no_calendar" => Self::NoCalendar,
            "locked" => Self::Locked,
            "taken" => Self::Taken,
            "gone" => Self::Gone,
            "changed" => Self::Changed,
            "bad_time" => Self::BadTime,
            "unverified" => Self::Unverified(event),
            "bad_request" => Self::BadRequest,
            _ => Self::ProviderError,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::NoPermission => "no_permission",
            Self::ReadOnly => "read_only",
            Self::NoCalendar => "no_calendar",
            Self::Locked => "locked",
            Self::ProviderError => "provider_error",
            Self::Taken => "taken",
            Self::Gone => "gone",
            Self::Changed => "changed",
            Self::BadTime => "bad_time",
            Self::Unverified(_) => "unverified",
            Self::BadRequest => "bad_request",
            Self::Offline => "offline",
            Self::Unsupported => "unsupported",
            Self::Timeout => "timeout",
        }
    }

    /// The id of the event an `unverified` write left behind, if known.
    pub fn left_event(self) -> Option<String> {
        match self {
            Self::Unverified(event) => event.map(|n| format!("dev:{n}")),
            _ => None,
        }
    }
}

pub use crate::booking::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Busy {
    pub busy: Vec<Span>,
    pub now: NaiveDateTime,
    pub zone: String,
}

/// A `book` or `move` the phone wrote and read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub event_id: String,
    pub now: NaiveDateTime,
    pub zone: String,
    /// The offset from UTC, seconds, at the start in the zone it was written in.
    pub utc_offset: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookRequest {
    pub tag: String,
    pub span: Span,
    /// Minutes kept free before and after.
    pub buffer: u32,
    pub force: bool,
    pub title: String,
    pub description: String,
    /// The phone reminds its owner this long before; 0: no reminder.
    pub reminder_minutes: u32,
    /// The zone `span` is in; empty: the phone's.
    pub zone: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveRequest {
    pub tag: String,
    pub event_id: String,
    pub old: Span,
    pub new: Span,
    pub buffer: u32,
    pub force: bool,
    /// The zones `old` and `new` are in; empty: the event's own, and `zone`.
    pub zone: String,
    pub new_zone: String,
}

/// One event of ours, as we last wrote it: what `cancel` removes, `status` asks
/// about and `describe` gives another description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRef {
    pub tag: String,
    pub event_id: String,
    pub span: Span,
    /// The zone `span` is in; empty: the event's own, which `status` tells.
    pub zone: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventState {
    Same,
    /// Now at this time.
    Moved(Span),
    Deleted,
    /// Unreadable or not marked as ours: never to be taken as deleted.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventStatus {
    pub tag: String,
    pub event_id: String,
    pub state: EventState,
    /// Of one that is there: the zone its times are read in and the offset from
    /// UTC at its start (empty, None: the phone does not say).
    pub zone: String,
    pub utc_offset: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Busy,
    Book,
    Move,
    Cancel,
    /// Another description for an event of ours; nothing else of it changes.
    /// Apps from before it answer `bad_request`.
    Describe,
    Status,
}

impl Op {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Book => "book",
            Self::Move => "move",
            Self::Cancel => "cancel",
            Self::Describe => "describe",
            Self::Status => "status",
        }
    }

    pub fn wait(self) -> Duration {
        match self {
            Self::Busy | Self::Status => QUERY_WAIT,
            Self::Book | Self::Move | Self::Cancel | Self::Describe => WRITE_WAIT,
        }
    }
}

/// A `book`, `move` or `cancel` answer nobody was waiting for any more (after
/// the wait ended or the connection dropped): see
/// [`crate::callback::ControlRegistry::next_late_calendar_write`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LateWrite {
    pub serial: String,
    pub op: Op,
    pub tag: String,
    /// The event written (`book`, `move`) or named in the request.
    pub event_id: Option<String>,
    /// The time the request was for.
    pub span: Span,
    pub result: Result<(), CalendarError>,
}

pub trait CalendarPort {
    fn busy(
        &self,
        serial: &str,
        range: Span,
        exclude: Option<&str>,
    ) -> impl Future<Output = Result<Busy, CalendarError>> + Send;
    fn book(&self, serial: &str, req: &BookRequest) -> impl Future<Output = Result<Written, CalendarError>> + Send;
    fn move_event(&self, serial: &str, req: &MoveRequest) -> impl Future<Output = Result<Written, CalendarError>> + Send;
    fn cancel(&self, serial: &str, event: &EventRef) -> impl Future<Output = Result<(), CalendarError>> + Send;
    fn describe(&self, serial: &str, event: &EventRef, description: &str) -> impl Future<Output = Result<(), CalendarError>> + Send;
    /// One answer for each of `events`, in their order.
    fn status(
        &self,
        serial: &str,
        events: &[EventRef],
    ) -> impl Future<Output = Result<Vec<EventStatus>, CalendarError>> + Send;
}

fn stamp(t: NaiveDateTime) -> String {
    t.format(STAMP).to_string()
}

fn event_id_ok(id: &str) -> bool {
    id.strip_prefix("dev:")
        .is_some_and(|n| (1..=19).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
}

fn span_ok(s: Span) -> bool {
    s.end > s.start
}

fn named(body: &mut Value, key: &str, zone: &str) {
    if !zone.is_empty() {
        body[key] = json!(zone);
    }
}

/// One no clock on earth has is as good as none.
fn utc_offset(msg: &Value) -> Option<i32> {
    msg.get("utc_offset")?.as_i64().filter(|s| (-12 * 3600..=14 * 3600).contains(s)).map(|s| s as i32)
}

/// The offsets from UTC, in seconds, a clock of `zone` that reads `at` may have:
/// two where it is being changed. Empty: the zone is not known here.
pub fn offsets_of(zone: &str, at: NaiveDateTime) -> Vec<i32> {
    use chrono::{LocalResult, TimeZone};
    // These changed their clocks in 2026; a phone with older zone data has the earlier ones.
    const LATELY: [&str; 3] = ["America/Vancouver", "America/Edmonton", "America/Winnipeg"];
    if let Some(offset) = fixed_offset(zone) {
        return vec![offset];
    }
    if iana_time_zone::get_timezone().is_ok_and(|here| here == zone) {
        let of = |t: NaiveDateTime| match chrono::Local.offset_from_local_datetime(&t) {
            LocalResult::Single(o) => vec![o.local_minus_utc()],
            LocalResult::Ambiguous(a, b) => vec![a.local_minus_utc(), b.local_minus_utc()],
            LocalResult::None => Vec::new(),
        };
        let list = of(at);
        // A time the clock jumps over.
        return if list.is_empty() { of(at + chrono::Duration::hours(1)) } else { list };
    }
    let rule = crate::tz_rules::rule_by_zone(zone).filter(|_| !LATELY.contains(&zone));
    rule.and_then(|r| rule_offsets(r.rule, at)).unwrap_or_default()
}

/// The offset of a zone that is named by it ("UTC", "GMT+08:00", "Etc/GMT-8").
fn fixed_offset(zone: &str) -> Option<i32> {
    let name = zone.strip_prefix("Etc/").unwrap_or(zone);
    if matches!(name, "UTC" | "GMT" | "UCT" | "UT" | "Z" | "Zulu" | "Universal" | "Greenwich" | "GMT0") {
        return Some(0);
    }
    let number = ["UTC", "GMT", "UT", ""].iter().find_map(|p| name.strip_prefix(p).filter(|n| n.starts_with(['+', '-'])))?;
    let east = clock_offset(number)?;
    // "Etc/GMT-8" is eight hours ahead.
    Some(if zone.starts_with("Etc/") { -east } else { east })
}

/// "8", "-3:30", "+08:00" in seconds.
fn clock_offset(s: &str) -> Option<i32> {
    let (minus, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let mut seconds = 0;
    for (part, unit) in s.split(':').zip([3600, 60, 1]) {
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        seconds += part.parse::<i32>().ok()? * unit;
    }
    Some(if minus { -seconds } else { seconds })
}

/// [`offsets_of`] by a POSIX rule ("EST5EDT,M3.2.0,M11.1.0").
fn rule_offsets(rule: &str, at: NaiveDateTime) -> Option<Vec<i32>> {
    use chrono::Datelike;
    // A name, then the offset west of UTC, and what is left.
    fn clock(s: &str) -> Option<(&str, &str)> {
        let name = match s.strip_prefix('<') {
            Some(rest) => rest.find('>')? + 2,
            None => s.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(s.len()),
        };
        let end = s[name..].find(|c: char| c.is_ascii_alphabetic() || c == '<').map_or(s.len(), |i| name + i);
        Some((&s[name..end], &s[end..]))
    }
    // "M3.2.0/2": the second Sunday of March at two.
    let change = |s: &str| -> Option<NaiveDateTime> {
        let (day, time) = s.split_once('/').unwrap_or((s, "2"));
        let mut n = day.strip_prefix('M')?.split('.').map(|n| n.parse::<u8>().ok());
        let (month, week, weekday) = (n.next()??, n.next()??, n.next()??);
        let weekday = chrono::Weekday::try_from((weekday + 6) % 7).ok()?;
        let nth = |week| chrono::NaiveDate::from_weekday_of_month_opt(at.year(), month.into(), weekday, week);
        // The fifth is the last, if there is no fifth.
        let date = nth(week).or_else(|| nth(4).filter(|_| week == 5))?;
        Some(date.and_time(chrono::NaiveTime::MIN) + chrono::Duration::seconds(clock_offset(time)?.into()))
    };
    let mut parts = rule.split(',');
    let (west, rest) = clock(parts.next()?)?;
    let standard = -clock_offset(west)?;
    if rest.is_empty() {
        return Some(vec![standard]);
    }
    let (west, _) = clock(rest)?;
    let summer = if west.is_empty() { standard + 3600 } else { -clock_offset(west)? };
    let (from, to) = (change(parts.next()?)?, change(parts.next()?)?);
    let near = |t: NaiveDateTime| (at - t).num_minutes().abs() <= 120;
    let in_summer = if from < to { from <= at && at < to } else { from <= at || at < to };
    Some(match (near(from) || near(to), in_summer) {
        (true, true) => vec![summer, standard],
        (true, false) => vec![standard, summer],
        (false, true) => vec![summer],
        (false, false) => vec![standard],
    })
}

fn event_ok(e: &EventRef) -> bool {
    !e.tag.is_empty() && event_id_ok(&e.event_id) && span_ok(e.span)
}

fn request(op: Op, mut body: Value) -> Value {
    body["type"] = json!("calendar_request");
    body["op"] = json!(op.as_str());
    body
}

/// The requests, without their `id`; `bad_request` for one that must not be sent.
pub fn busy_request(range: Span, exclude: Option<&str>) -> Result<Value, CalendarError> {
    if !span_ok(range) || exclude.is_some_and(|id| !event_id_ok(id)) {
        return Err(CalendarError::BadRequest);
    }
    let mut body = json!({ "from": stamp(range.start), "to": stamp(range.end) });
    if let Some(id) = exclude {
        body["exclude"] = json!(id);
    }
    Ok(request(Op::Busy, body))
}

pub fn book_request(r: &BookRequest) -> Result<Value, CalendarError> {
    if r.tag.is_empty() || !span_ok(r.span) {
        return Err(CalendarError::BadRequest);
    }
    let mut body = json!({
        "tag": r.tag, "start": stamp(r.span.start), "end": stamp(r.span.end),
        "buffer": r.buffer, "force": r.force, "title": r.title, "description": r.description,
    });
    if r.reminder_minutes > 0 {
        body["reminder_minutes"] = json!(r.reminder_minutes);
    }
    named(&mut body, "zone", &r.zone);
    Ok(request(Op::Book, body))
}

pub fn move_request(r: &MoveRequest) -> Result<Value, CalendarError> {
    if r.tag.is_empty() || !event_id_ok(&r.event_id) || !span_ok(r.old) || !span_ok(r.new) {
        return Err(CalendarError::BadRequest);
    }
    let mut body = json!({
        "tag": r.tag, "event_id": r.event_id,
        "old_start": stamp(r.old.start), "old_end": stamp(r.old.end),
        "start": stamp(r.new.start), "end": stamp(r.new.end),
        "buffer": r.buffer, "force": r.force,
    });
    named(&mut body, "zone", &r.zone);
    named(&mut body, "new_zone", &r.new_zone);
    Ok(request(Op::Move, body))
}

fn event_body(e: &EventRef) -> Value {
    let mut body = json!({ "tag": e.tag, "event_id": e.event_id, "start": stamp(e.span.start), "end": stamp(e.span.end) });
    named(&mut body, "zone", &e.zone);
    body
}

pub fn cancel_request(e: &EventRef) -> Result<Value, CalendarError> {
    if !event_ok(e) {
        return Err(CalendarError::BadRequest);
    }
    Ok(request(Op::Cancel, event_body(e)))
}

pub fn describe_request(e: &EventRef, description: &str) -> Result<Value, CalendarError> {
    if !event_ok(e) {
        return Err(CalendarError::BadRequest);
    }
    Ok(request(Op::Describe, json!({ "tag": e.tag, "event_id": e.event_id, "description": description })))
}

pub fn status_request(events: &[EventRef]) -> Result<Value, CalendarError> {
    if events.is_empty() || events.len() > STATUS_MAX || !events.iter().all(event_ok) {
        return Err(CalendarError::BadRequest);
    }
    let items: Vec<Value> = events.iter().map(event_body).collect();
    Ok(request(Op::Status, json!({ "items": items })))
}

/// What an `ok` answer carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Busy(Busy),
    Written(Written),
    Cancelled,
    Described,
    Status(Vec<EventStatus>),
}

/// The answer lacks a field, has a bad time or holds too much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Malformed;

fn time(v: Option<&Value>) -> Option<NaiveDateTime> {
    let s = v?.as_str()?;
    let t = NaiveDateTime::parse_from_str(s, STAMP).ok()?;
    (stamp(t) == s).then_some(t)
}

fn span(start: Option<&Value>, end: Option<&Value>) -> Option<Span> {
    let s = Span { start: time(start)?, end: time(end)? };
    span_ok(s).then_some(s)
}

fn now_and_zone(msg: &Value) -> Option<(NaiveDateTime, String)> {
    let zone = msg.get("zone")?.as_str()?;
    if zone.is_empty() || zone.len() > 64 {
        return None;
    }
    Some((time(msg.get("now"))?, zone.to_string()))
}

fn ok_reply(op: Op, msg: &Value) -> Option<Reply> {
    Some(match op {
        Op::Busy => {
            let list = msg.get("busy")?.as_array()?;
            if list.len() > BUSY_MAX {
                return None;
            }
            let busy = list
                .iter()
                .map(|pair| match pair.as_array()?.as_slice() {
                    [start, end] => span(Some(start), Some(end)),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?;
            let (now, zone) = now_and_zone(msg)?;
            Reply::Busy(Busy { busy, now, zone })
        }
        Op::Book | Op::Move => {
            let event_id = msg.get("event_id")?.as_str().filter(|id| event_id_ok(id))?.to_string();
            let (now, zone) = now_and_zone(msg)?;
            Reply::Written(Written { event_id, now, zone, utc_offset: utc_offset(msg) })
        }
        Op::Cancel => Reply::Cancelled,
        Op::Describe => Reply::Described,
        Op::Status => {
            let list = msg.get("items")?.as_array()?;
            if list.len() > STATUS_MAX {
                return None;
            }
            let items = list
                .iter()
                .map(|item| {
                    let state = match item.get("state")?.as_str()? {
                        "same" => {
                            span(item.get("start"), item.get("end"))?;
                            EventState::Same
                        }
                        "moved" => EventState::Moved(span(item.get("start"), item.get("end"))?),
                        "deleted" => EventState::Deleted,
                        "unknown" => EventState::Unknown,
                        _ => return None,
                    };
                    let zone = item.get("zone").and_then(Value::as_str).filter(|z| z.len() <= 64).unwrap_or_default();
                    // The offset has to be one of that zone's.
                    let fits = |o: &i32| {
                        let known = time(item.get("start")).map(|t| offsets_of(zone, t)).unwrap_or_default();
                        known.is_empty() || known.contains(o)
                    };
                    Some(EventStatus {
                        tag: item.get("tag")?.as_str()?.to_string(),
                        event_id: item.get("event_id")?.as_str()?.to_string(),
                        state,
                        zone: zone.to_string(),
                        utc_offset: utc_offset(item).filter(fits),
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            Reply::Status(items)
        }
    })
}

/// A `calendar_result` to a request of `op`.
pub fn parse_reply(op: Op, msg: &Value) -> Result<Result<Reply, CalendarError>, Malformed> {
    match msg.get("ok").and_then(Value::as_bool) {
        Some(true) => ok_reply(op, msg).map(Ok).ok_or(Malformed),
        Some(false) => {
            let code = msg.get("error").and_then(Value::as_str).ok_or(Malformed)?;
            let event = msg.get("event_id").and_then(Value::as_str).filter(|id| event_id_ok(id));
            Ok(Err(CalendarError::from_phone(code, event.and_then(|id| id[4..].parse().ok()))))
        }
        None => Err(Malformed),
    }
}

/// `busy` as long as the phone's clock agrees with ours (`local_now`): a
/// phone set to another time zone would read as free at the wrong hours.
pub fn check_clock(busy: Busy, local_now: NaiveDateTime) -> Result<Busy, CalendarError> {
    let off = busy.now.signed_duration_since(local_now).abs();
    if off > chrono::Duration::minutes(CLOCK_SKEW_MAX_MINUTES) {
        return Err(CalendarError::ProviderError);
    }
    Ok(busy)
}

/// The answers for `events`, in their order; refused unless each has exactly one.
pub fn match_status(events: &[EventRef], answers: Vec<EventStatus>) -> Result<Vec<EventStatus>, CalendarError> {
    if answers.len() != events.len() {
        return Err(CalendarError::ProviderError);
    }
    events
        .iter()
        .map(|e| {
            answers
                .iter()
                .find(|a| a.tag == e.tag && a.event_id == e.event_id)
                .cloned()
                .ok_or(CalendarError::ProviderError)
        })
        .collect()
}

/// A phone with a calendar for tests: registered in a [`crate::callback::ControlRegistry`]
/// over a real control connection.
#[cfg(test)]
pub(crate) mod fake_phone {
    use chrono::NaiveDateTime;
    use serde_json::{json, Value};
    use std::time::Duration;
    use tokio::sync::mpsc;

    use super::{stamp, BookRequest, EventRef, Span, STAMP};

    use crate::callback::test_socket::{next_json, phone_socket};
    use crate::callback::{ControlRegistry, WsSink};

    pub(crate) fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, STAMP).unwrap()
    }

    pub(crate) fn sp(a: &str, b: &str) -> Span {
        Span { start: t(a), end: t(b) }
    }

    pub(crate) fn day() -> Span {
        sp("2030-01-08T00:00", "2030-01-09T00:00")
    }

    pub(crate) fn event() -> EventRef {
        EventRef { tag: "tag-1".into(), event_id: "dev:41".into(), span: sp("2030-01-08T10:00", "2030-01-08T11:00"), zone: String::new() }
    }

    pub(crate) fn book() -> BookRequest {
        BookRequest {
            tag: "tag-1".into(),
            span: sp("2030-01-08T10:00", "2030-01-08T11:00"),
            buffer: 15,
            force: false,
            title: "Test".into(),
            description: "Example".into(),
            reminder_minutes: 0,
            zone: String::new(),
        }
    }

    pub(crate) fn now_stamp() -> String {
        stamp(chrono::Local::now().naive_local())
    }

    pub(crate) fn written() -> Value {
        json!({ "ok": true, "event_id": "dev:41", "now": now_stamp(), "zone": "Etc/UTC" })
    }

    pub(crate) fn busy_reply() -> Value {
        json!({ "ok": true, "busy": [["2030-01-08T13:00", "2030-01-08T14:00"]], "now": now_stamp(), "zone": "Etc/UTC" })
    }

    pub(crate) struct FakePhone {
        pub(crate) serial: String,
        pub(crate) sink: WsSink,
        reg: ControlRegistry,
        requests: mpsc::UnboundedReceiver<Value>,
        reader: tokio::task::JoinHandle<()>,
    }

    impl Drop for FakePhone {
        fn drop(&mut self) {
            self.reader.abort();
        }
    }

    impl FakePhone {
        /// `calendar`: the hello's value (`rw`, `r`, `none`), None for an older app.
        /// `answer` sees each request; what it returns goes back under the
        /// request's `id`. None leaves it to the test ([`Self::reply`]). A
        /// `send_sms` is one too, answered with a `send_sms_result`.
        pub(crate) async fn connect(
            reg: &ControlRegistry,
            serial: &str,
            calendar: Option<&str>,
            mut answer: impl FnMut(&Value) -> Option<Value> + Send + 'static,
        ) -> Self {
            let (sink, mut end) = phone_socket().await;
            reg.register_client(serial.to_string(), sink.clone()).await;
            let hello = json!({ "calendar": calendar });
            reg.set_calendar(serial, super::Capability::from_msg(&hello)).await;
            let (tx, requests) = mpsc::unbounded_channel();
            let (reg_in, from) = (reg.clone(), serial.to_string());
            let reader = tokio::spawn(async move {
                // As the app's `SmsSender`: an id of at most 64 characters, and
                // one already sent (the newest 20 are kept) is not sent again.
                let mut sent: Vec<Value> = Vec::new();
                while let Some(req) = next_json(&mut end, Duration::from_secs(120)).await {
                    let id = req["id"].clone();
                    let sms = req["type"] == "send_sms";
                    let reply = if sms && id.as_str().is_none_or(|i| i.is_empty() || i.len() > 64) {
                        Some(json!({ "ok": false, "error": "bad_request" }))
                    } else if sms && sent.contains(&id) {
                        Some(json!({ "ok": true }))
                    } else {
                        answer(&req)
                    };
                    let _ = tx.send(req);
                    if let (true, Some(reply)) = (sms, &reply) {
                        if reply["ok"] == true && !sent.contains(&id) {
                            sent.push(id.clone());
                            if sent.len() > 20 {
                                sent.remove(0);
                            }
                        }
                        let mut reply = reply.clone();
                        reply["type"] = json!("send_sms_result");
                        reply["id"] = id;
                        reg_in.handle_sms_result(&reply).await;
                    } else if let Some(mut reply) = reply {
                        reply["type"] = json!("calendar_result");
                        reply["id"] = id;
                        reg_in.handle_calendar_result(&from, &reply).await;
                    }
                }
            });
            Self { serial: serial.to_string(), sink, reg: reg.clone(), requests, reader }
        }

        /// The next request the phone got, or None when none comes within `wait`.
        pub(crate) async fn next_request(&mut self, wait: Duration) -> Option<Value> {
            tokio::time::timeout(wait, self.requests.recv()).await.ok().flatten()
        }

        /// Answer `request` with `body`, as from this phone.
        pub(crate) async fn reply(&self, request: &Value, mut body: Value) -> bool {
            body["type"] = json!("calendar_result");
            body["id"] = request["id"].clone();
            self.reg.handle_calendar_result(&self.serial, &body).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake_phone::*;
    use super::*;

    #[test]
    fn requests_follow_the_protocol() {
        let v = busy_request(day(), Some("dev:41")).unwrap();
        assert_eq!(
            v,
            json!({"type": "calendar_request", "op": "busy", "from": "2030-01-08T00:00", "to": "2030-01-09T00:00", "exclude": "dev:41"})
        );
        assert!(busy_request(day(), None).unwrap().get("exclude").is_none());
        let v = move_request(&MoveRequest {
            tag: "tag-1".into(),
            event_id: "dev:41".into(),
            old: event().span,
            new: sp("2030-01-08T12:00", "2030-01-08T13:00"),
            buffer: 0,
            force: true,
            zone: String::new(),
            new_zone: String::new(),
        })
        .unwrap();
        assert_eq!((v["old_start"].as_str(), v["start"].as_str()), (Some("2030-01-08T10:00"), Some("2030-01-08T12:00")));
        assert_eq!(status_request(&[event()]).unwrap()["items"][0]["end"], "2030-01-08T11:00");
        assert_eq!(status_request(&[]), Err(CalendarError::BadRequest));
        let old = EventRef { event_id: "google-id".into(), ..event() };
        assert_eq!(cancel_request(&old), Err(CalendarError::BadRequest));
        assert_eq!(describe_request(&old, "Test"), Err(CalendarError::BadRequest));
        assert_eq!(
            describe_request(&event(), "Test").unwrap(),
            json!({"type": "calendar_request", "op": "describe", "tag": "tag-1", "event_id": "dev:41", "description": "Test"}),
            "no time goes along: none can change"
        );
        assert_eq!(parse_reply(Op::Describe, &json!({"ok": true, "event_id": "dev:41"})), Ok(Ok(Reply::Described)));
        assert!(book_request(&book()).unwrap().get("reminder_minutes").is_none(), "none asked, nothing sent");
        assert_eq!(book_request(&BookRequest { reminder_minutes: 30, ..book() }).unwrap()["reminder_minutes"], 30);
        let back = BookRequest { span: sp("2030-01-08T11:00", "2030-01-08T11:00"), ..book() };
        assert_eq!(book_request(&back), Err(CalendarError::BadRequest));
    }

    #[test]
    fn bad_replies_are_refused_never_read_as_free() {
        let base = busy_reply();
        assert!(parse_reply(Op::Busy, &base).is_ok());
        for bad in [
            json!(null),
            json!([["2030-01-08T13:00"]]),
            json!([["2030-01-08T13:00", "2030-01-08T13:00"]]),
            json!([["2030-01-08T14:00", "2030-01-08T13:00"]]),
            json!([["2030-01-08 13:00", "2030-01-08T14:00"]]),
            json!([["2030-1-8T13:00", "2030-01-08T14:00"]]),
            Value::Array(vec![json!(["2030-01-08T13:00", "2030-01-08T14:00"]); BUSY_MAX + 1]),
        ] {
            let mut msg = base.clone();
            msg["busy"] = bad;
            assert_eq!(parse_reply(Op::Busy, &msg), Err(Malformed));
        }
        for field in ["ok", "busy", "now", "zone"] {
            let mut msg = base.clone();
            msg.as_object_mut().unwrap().remove(field);
            assert_eq!(parse_reply(Op::Busy, &msg), Err(Malformed), "{field}");
        }
        let mut msg = written();
        msg["event_id"] = json!("41");
        assert_eq!(parse_reply(Op::Book, &msg), Err(Malformed));
        let item = json!({"ok": true, "items": [{"tag": "tag-1", "event_id": "dev:41", "state": "moved"}]});
        assert_eq!(parse_reply(Op::Status, &item), Err(Malformed));
        assert_eq!(
            parse_reply(Op::Book, &json!({"ok": false, "error": "taken"})),
            Ok(Err(CalendarError::Taken))
        );
        // An event it could not check: named by newer apps, never by its name alone.
        for (event, left) in [(json!("dev:41"), Some("dev:41")), (json!("41"), None), (json!(null), None)] {
            let e = parse_reply(Op::Book, &json!({"ok": false, "error": "unverified", "event_id": event})).unwrap().unwrap_err();
            assert_eq!((e.code(), e.left_event().as_deref()), ("unverified", left));
        }
        assert_eq!(
            parse_reply(Op::Book, &json!({"ok": false, "error": "timeout"})),
            Ok(Err(CalendarError::ProviderError))
        );
    }

    #[test]
    fn an_offset_no_clock_of_that_zone_has_is_none() {
        let hours = |zone: &str, at: &str| offsets_of(zone, t(at)).into_iter().map(|s| f64::from(s) / 3600.0).collect::<Vec<_>>();
        for (zone, at, want) in [
            ("UTC", "2030-01-08T10:00", vec![0.0]),
            ("Etc/GMT-8", "2030-01-08T10:00", vec![8.0]),
            ("GMT+08:00", "2030-01-08T10:00", vec![8.0]),
            ("-03:30", "2030-01-08T10:00", vec![-3.5]),
            ("Asia/Taipei", "2030-07-08T10:00", vec![8.0]),
            ("Asia/Kolkata", "2030-07-08T10:00", vec![5.5]),
            ("Europe/Berlin", "2030-01-08T10:00", vec![1.0]),
            ("Europe/Berlin", "2030-07-08T10:00", vec![2.0]),
            ("America/New_York", "2030-03-09T10:00", vec![-5.0]),
            ("America/New_York", "2030-03-11T10:00", vec![-4.0]),
            // The hour the clock is put back is there twice.
            ("America/New_York", "2030-11-03T01:30", vec![-4.0, -5.0]),
            // Summer in the south goes over the new year.
            ("Australia/Sydney", "2030-01-08T10:00", vec![11.0]),
            ("Australia/Sydney", "2030-07-08T10:00", vec![10.0]),
            ("Etc/Abroad", "2030-01-08T10:00", vec![]),
            ("", "2030-01-08T10:00", vec![]),
        ] {
            assert_eq!(hours(zone, at), want, "{zone} {at}");
        }
        let state = |zone: &str, offset: Value| {
            let item = json!({ "tag": "t", "event_id": "dev:1", "state": "same", "start": "2030-01-08T10:00", "end": "2030-01-08T11:00", "zone": zone, "utc_offset": offset });
            match parse_reply(Op::Status, &json!({ "ok": true, "items": [item] })).unwrap().unwrap() {
                Reply::Status(items) => items[0].utc_offset,
                other => panic!("{other:?}"),
            }
        };
        for (zone, offset, want) in [
            ("Asia/Taipei", json!(28_800), Some(28_800)),
            ("Asia/Taipei", json!(-18_000), None),
            ("Asia/Taipei", json!(32_400), None),
            ("America/New_York", json!(-14_400), None),
            // Of a zone not known here only what no clock has is refused.
            ("Etc/Abroad", json!(50_400), Some(50_400)),
            ("Etc/Abroad", json!(-43_200), Some(-43_200)),
            ("Etc/Abroad", json!(50_401), None),
            ("Etc/Abroad", json!(-46_800), None),
            ("Etc/Abroad", json!(82_800), None),
            ("Etc/Abroad", json!("8"), None),
        ] {
            assert_eq!(state(zone, offset.clone()), want, "{zone} {offset}");
        }
        let written = json!({ "ok": true, "event_id": "dev:1", "now": "2030-01-08T10:00", "zone": "Asia/Taipei", "utc_offset": 80_000 });
        let Reply::Written(w) = parse_reply(Op::Book, &written).unwrap().unwrap() else { panic!() };
        assert_eq!(w.utc_offset, None);
    }

    #[test]
    fn a_clock_too_far_off_reads_as_unreadable() {
        let busy = Busy { busy: vec![], now: t("2030-01-07T09:10"), zone: "Etc/UTC".into() };
        assert!(check_clock(busy.clone(), t("2030-01-07T09:00")).is_ok());
        assert!(check_clock(busy.clone(), t("2030-01-07T09:20")).is_ok());
        assert_eq!(check_clock(busy.clone(), t("2030-01-07T08:59")), Err(CalendarError::ProviderError));
        assert_eq!(check_clock(busy, t("2030-01-07T09:21")), Err(CalendarError::ProviderError));
    }
}
