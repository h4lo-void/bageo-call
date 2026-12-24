// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The reminder text to a caller before their appointment (settings
//! `appointment_remind_sms`, off unless the owner turns it on).
//!
//! It goes `appointment_remind_minutes` before the start, moved to the evening
//! before when that falls in the night. The tasks are read only when one of
//! them or the settings changed, or the next moment kept in memory is due.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, TimeZone, Timelike, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;
use tracing::warn;

use crate::appointments::{self, Appointment, Owner, Reminded};
use crate::settings_store::RuntimeSettings;
use crate::tasks::TaskRecord;

/// How often the clock is compared with the next moment.
pub const LOOK_EVERY: Duration = Duration::from_secs(15);
/// Sent this long after its moment it still counts as on time.
const GRACE: chrono::Duration = chrono::Duration::minutes(10);
/// A reminder that is late goes only this long before the start or earlier.
const LATE_MIN: chrono::Duration = chrono::Duration::hours(1);
/// Looked at again this soon while its phone is away.
const PHONE_AWAY: chrono::Duration = chrono::Duration::seconds(30);

const NIGHT_FROM_HOUR: u32 = 21;
const DAY_FROM_HOUR: u32 = 8;
const EVENING_HOUR: u32 = 20;

/// Kept in `config/`: the lead time, and since when reminders have gone by it.
/// Of this phone alone, never in a backup ([`crate::backup::item_of`]): another one
/// would send again what this one has sent.
pub(crate) const SINCE_FILE: &str = "appointment_reminders.json";

static DIRTY: AtomicBool = AtomicBool::new(true);
static CHANGED: Notify = Notify::const_new();
static WAKE: Mutex<Option<DateTime<Utc>>> = Mutex::new(None);

/// An appointment was saved.
pub fn changed() {
    DIRTY.store(true, Ordering::SeqCst);
    CHANGED.notify_one();
}

pub async fn woken() {
    CHANGED.notified().await;
}

/// When the phone app has to be running for the next reminder.
pub fn wake_at() -> Option<DateTime<Utc>> {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner())
}

fn enabled(rt: &RuntimeSettings) -> bool {
    rt.appointment_remind_sms && rt.appointment_ui
}

fn local_of(stamp: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(stamp.trim(), "%Y-%m-%dT%H:%M").ok()
}

/// The instant of a wall-clock time; one the clock skips counts an hour later.
fn instant<Z: TimeZone>(tz: &Z, t: NaiveDateTime) -> Option<DateTime<Utc>> {
    tz.from_local_datetime(&t)
        .earliest()
        .or_else(|| tz.from_local_datetime(&(t + chrono::Duration::hours(1))).earliest())
        .map(|t| t.with_timezone(&Utc))
}

fn at_night(t: NaiveDateTime) -> bool {
    t.hour() >= NIGHT_FROM_HOUR || t.hour() < DAY_FROM_HOUR
}

/// When the reminder of an appointment at `start` goes, `minutes` before it.
fn send_at<Z: TimeZone>(tz: &Z, start: DateTime<Utc>, minutes: u32) -> Option<DateTime<Utc>> {
    let at = start - chrono::Duration::minutes(i64::from(minutes));
    let local = at.with_timezone(tz).naive_local();
    if !at_night(local) {
        return Some(at);
    }
    let day = if local.hour() < DAY_FROM_HOUR { local.date().pred_opt()? } else { local.date() };
    instant(tz, day.and_hms_opt(EVENING_HOUR, 0, 0)?)
}

#[derive(Serialize, Deserialize)]
struct Since {
    minutes: u32,
    since: i64,
}

/// Since when reminders go `minutes` before: `now` when the switch or that
/// time is new. One whose moment was before it is left alone.
fn since(path: &Path, minutes: u32, now: DateTime<Utc>) -> DateTime<Utc> {
    let kept = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Since>(&b).ok());
    if let Some(at) = kept.filter(|k| k.minutes == minutes).and_then(|k| DateTime::from_timestamp(k.since, 0)) {
        return at;
    }
    let body = serde_json::to_vec(&Since { minutes, since: now.timestamp() }).unwrap_or_default();
    if let Err(e) = crate::private_file::write_atomic(path, &path.with_extension("json.tmp"), &body) {
        warn!("reminder setting not kept: {e}");
    }
    now
}

#[derive(Debug, PartialEq, Eq)]
enum Step {
    Wait(DateTime<Utc>),
    Send,
    Missed,
}

/// What to do `now` with a reminder due at `at`; `retry`: an earlier try did
/// not leave the phone.
fn step<Z: TimeZone>(tz: &Z, now: DateTime<Utc>, start: DateTime<Utc>, at: DateTime<Utc>, retry: bool) -> Step {
    if now < at {
        return Step::Wait(at);
    }
    let local = now.with_timezone(tz).naive_local();
    if start <= now {
        return Step::Missed;
    }
    if !retry && now - at <= GRACE && !at_night(local) {
        return Step::Send;
    }
    if start - now < LATE_MIN {
        return Step::Missed;
    }
    if !at_night(local) {
        return Step::Send;
    }
    let day = if local.hour() < DAY_FROM_HOUR { Some(local.date()) } else { local.date().succ_opt() };
    match day.and_then(|d| d.and_hms_opt(DAY_FROM_HOUR, 0, 0)).and_then(|t| instant(tz, t)) {
        Some(morning) if start - morning >= LATE_MIN => Step::Wait(morning),
        _ => Step::Missed,
    }
}

/// What the bookings page says of the reminder of `a`: `sent`, `missed`,
/// `unknown`, `cannot`, or nothing.
pub fn shown(rt: &RuntimeSettings, task: &TaskRecord, a: &Appointment, to_come: bool) -> &'static str {
    if a.reminded_for == a.start {
        match a.reminder.as_str() {
            "sent" => return "sent",
            "unknown" | "sending" => return "unknown",
            "missed" => return "missed",
            "offline" if !to_come => return "missed",
            _ => {}
        }
    }
    if enabled(rt) && to_come && a.stands() && !appointments::can_remind(rt, task, a) {
        return "cannot";
    }
    ""
}

/// The next moment to look, kept in memory.
#[derive(Default)]
pub struct Plan {
    next: Option<DateTime<Utc>>,
    settings: Option<(bool, u32)>,
    since: DateTime<Utc>,
}

impl Plan {
    /// Look at the tasks when something changed or the next moment came.
    pub async fn tick<Z: TimeZone>(&mut self, owner: &Owner<'_>, http: &Client, tz: &Z, now: DateTime<Utc>) {
        let settings = (enabled(owner.rt), owner.rt.appointment_remind_minutes);
        let changed = DIRTY.swap(false, Ordering::SeqCst) || self.settings != Some(settings);
        let new = self.settings.replace(settings) != Some(settings);
        let root = owner.store.root();
        let path = root.parent().unwrap_or(root).join("config").join(SINCE_FILE);
        if !settings.0 {
            self.next = None;
            set_wake(None);
            if new {
                let _ = std::fs::remove_file(path);
            }
        } else if changed || self.next.is_some_and(|t| t <= now) {
            if new {
                self.since = since(&path, settings.1, now);
            }
            let found = pass(owner, http, tz, now, self.since).await;
            self.next = found.look;
            set_wake(found.wake);
        }
    }
}

fn set_wake(at: Option<DateTime<Utc>>) {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = at;
}

#[derive(Debug, Default)]
struct Next {
    /// When to look at the tasks again.
    look: Option<DateTime<Utc>>,
    /// When the phone app has to run.
    wake: Option<DateTime<Utc>>,
}

impl Next {
    fn add(&mut self, look: DateTime<Utc>, wake: DateTime<Utc>) {
        self.look = Some(self.look.map_or(look, |t| t.min(look)));
        self.wake = Some(self.wake.map_or(wake, |t| t.min(wake)));
    }
}

/// Send what is due `now`; `tz`: the phone's time zone.
async fn pass<Z: TimeZone>(owner: &Owner<'_>, http: &Client, tz: &Z, now: DateTime<Utc>, since: DateTime<Utc>) -> Next {
    let mut next = Next::default();
    let mut tasks = owner.store.list(0).await;
    let local_now = now.with_timezone(tz).naive_local();
    // An older record does not say its zone: its event does, before anything is
    // reckoned by it.
    let to_come = |a: &Appointment| local_of(&a.start).is_some_and(|s| s + chrono::Duration::hours(appointments::ZONES_APART) > local_now);
    if tasks.iter().filter_map(|t| t.appointment.as_ref()).any(|a| a.stands() && a.zone_unknown() && to_come(a)) {
        owner.follow_calendar().await;
        tasks = owner.store.list(0).await;
    }
    for task in &tasks {
        let Some(a) = task.appointment.as_ref() else { continue };
        // The program stopped mid-send: whether it went is not known, and it is
        // not sent again. Noted first, so the owner is told once.
        if a.reminder == "sending" && !a.reminded_for.is_empty() {
            if let Err(e) = owner.store.set_reminder(&task.id, &a.reminded_for, "unknown", None).await {
                warn!("appointment reminder not noted task_id={}: {e:#}", task.id);
            } else if a.reminded_for == a.start {
                owner.tell_not_reminded(http, &task.id, true).await;
            }
            continue;
        }
        if !a.stands() || !a.cancelled.is_empty() || !a.moved_to.is_empty() || a.owner_changed {
            continue;
        }
        let tried = a.reminded_for == a.start;
        if tried && a.reminder != "offline" {
            continue;
        }
        // The instant it was agreed for, wherever the phone is now.
        let Some(start) = local_of(&a.start).and_then(|t| a.instant(t).or_else(|| instant(tz, t))) else { continue };
        if now - start > chrono::Duration::days(1) || !appointments::can_remind(owner.rt, task, a) {
            continue;
        }
        let Some(at) = send_at(tz, start, owner.rt.appointment_remind_minutes) else { continue };
        // Due before reminders were switched on or given this time.
        if at < since {
            continue;
        }
        // Agreed when its moment had passed: the caller has only just agreed.
        if a.agreed_for == a.start && a.agreed_at >= at.timestamp() {
            continue;
        }
        if let Some(until) = appointments::change_waits(&tasks, &task.id, local_now) {
            // Looked at again when the change lets go, or at the start.
            let until = instant(tz, until).unwrap_or(start).min(start);
            if until > now {
                next.add(until, until.max(at));
                continue;
            }
        }
        match step(tz, now, start, at, tried) {
            Step::Wait(t) => next.add(t, t),
            Step::Missed => {
                if let Err(e) = owner.store.set_reminder(&task.id, &a.start, "missed", None).await {
                    warn!("appointment reminder not noted task_id={}: {e:#}", task.id);
                } else if start > now || tried {
                    owner.tell_not_reminded(http, &task.id, false).await;
                }
            }
            Step::Send => {
                let connected = match owner.control {
                    Some(control) => control.is_connected(&task.serial).await,
                    None => false,
                };
                if !connected {
                    next.add(now + PHONE_AWAY, at);
                    continue;
                }
                match owner.remind_caller(&task.id, &a.start, now.timestamp()).await {
                    Ok(Reminded::Done(result)) => match result.as_str() {
                        "offline" => next.add(now + PHONE_AWAY, at),
                        "missed" | "unknown" => owner.tell_not_reminded(http, &task.id, result == "unknown").await,
                        _ => {}
                    },
                    Ok(Reminded::Later) => next.add(now + PHONE_AWAY, at),
                    Err(e) => warn!("appointment reminder task_id={}: {e:#}", task.id),
                }
            }
        }
    }
    next
}

/// Every test below drives [`pass`] with its own clock and time zone.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::appointments::calendar_calls::{settings, world, World, PHONE};
    use crate::appointments::{BOOKED, CONFIRMED, DECLINED, PENDING};
    use crate::calls::CallStore;
    use crate::tasks::TaskStore;
    use chrono::FixedOffset;

    const MOBILE: &str = "0912000001";

    fn tz() -> FixedOffset {
        FixedOffset::east_opt(8 * 3600).unwrap()
    }

    /// A wall-clock time in [`tz`].
    fn at(s: &str) -> DateTime<Utc> {
        instant(&tz(), local_of(s).unwrap()).unwrap()
    }

    struct Case {
        w: World,
        rt: RuntimeSettings,
        calls: std::sync::Arc<CallStore>,
        root: std::path::PathBuf,
    }

    impl Drop for Case {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    async fn case() -> Case {
        let w = world("rw").await;
        w.reg.set_supports_sms(PHONE, true).await;
        let mut rt = settings("hold");
        rt.appointment_remind_sms = true;
        rt.appointment_remind_minutes = 1440;
        rt.owner_name = String::new();
        rt.notify_channels.clear();
        rt.telegram_bot_token.clear();
        let root = std::env::temp_dir().join(format!("bageo-remind-{}", uuid::Uuid::new_v4()));
        let calls = CallStore::new(root.join("calls"), true, false);
        Case { w, rt, calls, root }
    }

    impl Case {
        /// An appointment at `start`, booked at `agreed`.
        async fn booked(&self, start: &str, agreed: &str) -> String {
            self.with(MOBILE, start, agreed, |_| {}).await
        }

        async fn with(&self, caller: &str, start: &str, agreed: &str, change: impl FnOnce(&mut Appointment)) -> String {
            let mut task = crate::tasks::draft_from_voicemail("call", PHONE, caller, "", Default::default(), None, false);
            let mut a = Appointment {
                start: start.into(),
                end: format!("{}30", &start[..14]),
                status: CONFIRMED.into(),
                sim_country: Some("tw".into()),
                zone: "Asia/Taipei".into(),
                utc_offset: Some(8 * 3600),
                agreed_for: start.into(),
                agreed_at: at(agreed).timestamp(),
                ..Default::default()
            };
            change(&mut a);
            task.appointment = Some(a);
            self.w.store.create(task).await.unwrap().id
        }

        async fn run(&self, now: &str) -> Next {
            self.run_in(&tz(), at(now)).await
        }

        async fn run_in(&self, tz: &FixedOffset, now: DateTime<Utc>) -> Next {
            let owner = Owner { rt: &self.rt, console: "", store: &self.w.store, calls: &self.calls, control: Some(&self.w.reg) };
            pass(&owner, &Client::new(), tz, now, DateTime::UNIX_EPOCH).await
        }

        async fn appt(&self, id: &str) -> Appointment {
            self.w.store.get(id).await.unwrap().appointment.unwrap()
        }

        fn texts(&self) -> Vec<String> {
            std::mem::take(&mut self.w.cal.lock().unwrap().texts)
        }

        async fn unplug(&self) {
            self.w.reg.unregister_client_sink(PHONE, &self.w.phone.sink).await;
        }

        async fn plug(&self) {
            self.w.reg.register_client(PHONE.to_string(), self.w.phone.sink.clone()).await;
            self.w.reg.set_supports_sms(PHONE, true).await;
        }
    }

    #[test]
    fn a_moment_in_the_night_moves_to_the_evening_before() {
        let send = |start: &str, minutes| send_at(&tz(), at(start), minutes).unwrap();
        assert_eq!(send("2030-03-09T10:00", 1440), at("2030-03-08T10:00"));
        assert_eq!(send("2030-03-09T21:00", 1440), at("2030-03-08T20:00"));
        assert_eq!(send("2030-03-09T07:59", 1440), at("2030-03-07T20:00"));
        assert_eq!(send("2030-03-09T08:00", 60), at("2030-03-08T20:00"));
        assert_eq!(send("2030-03-09T08:00", 1440), at("2030-03-08T08:00"));
        assert_eq!(send("2030-03-09T20:59", 1440), at("2030-03-08T20:59"));
    }

    #[tokio::test]
    async fn it_goes_once_at_its_moment_with_the_time_only() {
        let c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        let next = c.run("2030-03-08T09:59").await;
        assert_eq!((next.look, next.wake), (Some(at("2030-03-08T10:00")), Some(at("2030-03-08T10:00"))));
        assert!(c.texts().is_empty());
        let next = c.run("2030-03-08T10:00").await;
        assert_eq!((next.look, next.wake), (None, None));
        let texts = c.texts();
        assert_eq!(texts.len(), 1, "{texts:?}");
        let a = c.appt(&id).await;
        assert_eq!(texts[0], appointments::remind_text(appointments::callback_lang(&a), "", &a));
        assert_eq!((a.reminded_for.as_str(), a.reminder.as_str(), a.sent_at.len()), ("2030-03-09T10:00", "sent", 1));
        assert_eq!(shown(&c.rt, &c.w.store.get(&id).await.unwrap(), &a, true), "sent");
        // Again, and after a restart: nothing.
        c.run("2030-03-08T10:01").await;
        let again = TaskStore::new(c.w.store.root().to_path_buf());
        let owner = Owner { rt: &c.rt, console: "", store: &again, calls: &c.calls, control: Some(&c.w.reg) };
        pass(&owner, &Client::new(), &tz(), at("2030-03-08T10:02"), DateTime::UNIX_EPOCH).await;
        assert!(c.texts().is_empty());
    }

    #[tokio::test]
    async fn agreed_after_its_moment_or_not_agreed_it_does_not_go() {
        let c = case().await;
        let today = c.booked("2030-03-08T17:00", "2030-03-08T09:00").await;
        c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", |a| a.status = PENDING.into()).await;
        c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", |a| (a.status, a.cancelled) = (DECLINED.into(), "caller".into())).await;
        c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", |a| a.owner_changed = true).await;
        c.run("2030-03-08T10:00").await;
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&today).await.reminder, "");
        c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", |a| a.status = BOOKED.into()).await;
        c.run("2030-03-08T10:00").await;
        assert_eq!(c.texts().len(), 1);
    }

    #[tokio::test]
    async fn landlines_paid_and_foreign_numbers_are_not_texted() {
        let c = case().await;
        for caller in ["0223456789", "0204000000", "+12025550143", ""] {
            let id = c.with(caller, "2030-03-09T10:00", "2030-03-01T10:00", |_| {}).await;
            let task = c.w.store.get(&id).await.unwrap();
            assert_eq!(shown(&c.rt, &task, task.appointment.as_ref().unwrap(), true), "cannot", "{caller}");
            let mut off = c.rt.clone();
            off.appointment_remind_sms = false;
            assert_eq!(shown(&off, &task, task.appointment.as_ref().unwrap(), true), "");
        }
        let next = c.run("2030-03-08T10:00").await;
        assert_eq!((next.look, c.texts().len()), (None, 0));
    }

    #[tokio::test]
    async fn an_away_phone_gets_it_when_it_is_back_by_day() {
        let c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        c.unplug().await;
        let next = c.run("2030-03-08T10:00").await;
        assert_eq!((next.look, next.wake), (Some(at("2030-03-08T10:00") + PHONE_AWAY), Some(at("2030-03-08T10:00"))));
        assert_eq!(c.appt(&id).await.reminded_for, "");
        c.plug().await;
        // Back in the night: waits for the morning.
        let next = c.run("2030-03-08T22:00").await;
        assert_eq!(next.wake, Some(at("2030-03-09T08:00")));
        assert!(c.texts().is_empty());
        c.run("2030-03-09T08:00").await;
        assert_eq!(c.texts().len(), 1);
        assert_eq!(c.appt(&id).await.reminder, "sent");
    }

    #[tokio::test]
    async fn too_late_it_is_noted_as_missed_once() {
        let c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        c.run("2030-03-09T09:01").await;
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&id).await.reminder, "missed");
        let next = c.run("2030-03-09T09:02").await;
        assert_eq!(next.look, None);
        // A night return with no morning left.
        let id = c.booked("2030-03-12T08:30", "2030-03-01T10:00").await;
        c.run("2030-03-11T22:00").await;
        assert_eq!(c.appt(&id).await.reminder, "missed");
        assert!(c.texts().is_empty());
    }

    #[tokio::test]
    async fn an_unclear_send_is_not_repeated() {
        let c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        c.w.cal.lock().unwrap().fail.insert("sms", "timeout");
        c.run("2030-03-08T10:00").await;
        assert_eq!((c.texts().len(), c.appt(&id).await.reminder.as_str()), (1, "unknown"));
        c.w.cal.lock().unwrap().fail.clear();
        c.run("2030-03-08T10:05").await;
        assert!(c.texts().is_empty());
        // Refused by the phone: missed, not repeated either.
        let id = c.booked("2030-03-12T10:00", "2030-03-01T10:00").await;
        c.w.cal.lock().unwrap().fail.insert("sms", "no_service");
        c.run("2030-03-11T10:00").await;
        c.run("2030-03-11T10:05").await;
        assert_eq!((c.texts().len(), c.appt(&id).await.reminder.as_str()), (1, "missed"));
    }

    #[tokio::test]
    async fn a_new_time_is_reminded_again_and_a_cancelled_one_is_not() {
        let c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        c.run("2030-03-08T10:00").await;
        assert_eq!(c.texts().len(), 1);
        let mut a = c.appt(&id).await;
        a.start = "2030-03-12T15:00".into();
        // As an older copy would write it: the note of the reminder stays.
        (a.reminded_for, a.reminder) = (String::new(), String::new());
        (a.agreed_for, a.agreed_at) = (a.start.clone(), at("2030-03-08T12:00").timestamp());
        let patch = |a: &Appointment| crate::tasks::TaskPatch { appointment: Some(a.clone()), ..Default::default() };
        c.w.store.patch(&id, patch(&a)).await.unwrap();
        assert_eq!(c.appt(&id).await.reminded_for, "2030-03-09T10:00");
        let next = c.run("2030-03-08T12:00").await;
        assert_eq!(next.look, Some(at("2030-03-11T15:00")));
        c.run("2030-03-11T15:00").await;
        assert_eq!(c.texts().len(), 1);
        let id = c.booked("2030-03-20T10:00", "2030-03-01T10:00").await;
        let mut a = c.appt(&id).await;
        (a.status, a.cancelled) = (DECLINED.into(), "owner".into());
        c.w.store.patch(&id, patch(&a)).await.unwrap();
        c.run("2030-03-19T10:00").await;
        assert!(c.texts().is_empty());
    }

    #[tokio::test]
    async fn changed_or_deleted_in_the_calendar_it_is_left_to_the_owner() {
        let c = case().await;
        let with_event = |n: u32| {
            move |a: &mut Appointment| (a.event_id, a.tag) = (format!("dev:{n}"), format!("tag{n}"))
        };
        let same = c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", with_event(1)).await;
        let moved = c.with(MOBILE, "2030-03-09T11:00", "2030-03-01T10:00", with_event(2)).await;
        let gone = c.with(MOBILE, "2030-03-09T12:00", "2030-03-01T10:00", with_event(3)).await;
        {
            let mut cal = c.w.cal.lock().unwrap();
            cal.events.push(("tag1".into(), 1, "2030-03-09T10:00".into(), "2030-03-09T10:30".into()));
            cal.events.push(("tag2".into(), 2, "2030-03-10T11:00".into(), "2030-03-10T11:30".into()));
        }
        c.run("2030-03-08T12:00").await;
        assert_eq!(c.texts().len(), 1);
        for (id, said) in [(same, "sent"), (moved, "missed"), (gone, "missed")] {
            assert_eq!(c.appt(&id).await.reminder, said);
        }
        // A calendar that cannot be read: the task's time counts.
        let unread = c.with(MOBILE, "2030-03-15T10:00", "2030-03-01T10:00", with_event(4)).await;
        c.w.cal.lock().unwrap().fail.insert("status", "provider_error");
        c.run("2030-03-14T10:00").await;
        assert_eq!(c.appt(&unread).await.reminder, "sent");
    }

    #[tokio::test]
    async fn a_waiting_change_holds_it_back() {
        let c = case().await;
        let id = c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", |a| a.tag = "old".into()).await;
        c.with(MOBILE, "2030-03-10T10:00", "2030-03-01T10:00", |a| {
            (a.status, a.replaces, a.hold_until) = (PENDING.into(), "old".into(), "2030-03-08T12:00".into())
        })
        .await;
        let next = c.run("2030-03-08T10:00").await;
        assert_eq!(next.look, Some(at("2030-03-08T12:00")));
        assert!(c.texts().is_empty());
        c.run("2030-03-08T12:00").await;
        assert_eq!((c.texts().len(), c.appt(&id).await.reminder.as_str()), (1, "sent"));
    }

    #[tokio::test]
    async fn another_time_zone_neither_repeats_nor_loses_it() {
        let c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        let west = FixedOffset::west_opt(5 * 3600).unwrap();
        let there = |s: &str| instant(&west, local_of(s).unwrap()).unwrap();
        // A day before 10:00 at +8 is 21:00 here: the evening before the night.
        let next = c.run_in(&west, there("2030-03-07T19:00")).await;
        assert_eq!(next.look, Some(there("2030-03-07T20:00")));
        c.run_in(&west, there("2030-03-07T20:00")).await;
        let texts = c.texts();
        assert_eq!(texts.len(), 1);
        let a = c.appt(&id).await;
        assert_eq!(texts[0], appointments::remind_text(appointments::callback_lang(&a), "", &a), "the time as agreed");
        c.run("2030-03-08T10:00").await;
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&id).await.reminder, "sent");
    }

    #[tokio::test]
    async fn it_goes_by_the_instant_agreed_after_the_phone_changes_zone() {
        let c = case().await;
        // Agreed where clocks are an hour ahead of where the phone is now.
        let mut a = serde_json::to_value(Appointment::default()).unwrap();
        for (k, v) in [("start", "2030-03-09T10:00"), ("end", "2030-03-09T11:00"), ("status", CONFIRMED), ("sim_country", "tw"), ("zone", "Asia/Tokyo")] {
            a[k] = v.into();
        }
        a["utc_offset"] = (9 * 3600).into();
        let mut task = crate::tasks::draft_from_voicemail("call", PHONE, MOBILE, "", Default::default(), None, false);
        task.appointment = Some(serde_json::from_value(a).unwrap());
        c.w.store.create(task).await.unwrap();
        let next = c.run("2030-03-08T08:30").await;
        assert_eq!(next.look, Some(at("2030-03-08T09:00")));
        c.run("2030-03-08T09:00").await;
        assert_eq!(c.texts().len(), 1);
    }

    /// The same for a record from before zones were kept: its event has it.
    #[tokio::test]
    async fn an_older_record_goes_by_the_zone_of_its_event() {
        let c = case().await;
        let mut task = crate::tasks::draft_from_voicemail("call", PHONE, MOBILE, "", Default::default(), None, false);
        task.id = "older".into();
        task.appointment = Some(Appointment {
            start: "2030-03-09T10:00".into(),
            end: "2030-03-09T11:00".into(),
            status: BOOKED.into(),
            sim_country: Some("tw".into()),
            tag: "older".into(),
            event_id: "dev:1".into(),
            ..Default::default()
        });
        {
            let mut cal = c.w.cal.lock().unwrap();
            cal.events.push(("older".into(), 1, "2030-03-09T10:00".into(), "2030-03-09T11:00".into()));
            cal.zone = Some(("Asia/Tokyo".into(), 9 * 3600));
        }
        c.w.store.merge(vec![task]).await.unwrap();
        let next = c.run("2030-03-08T08:30").await;
        assert_eq!(next.look, Some(at("2030-03-08T09:00")));
        assert_eq!((c.appt("older").await.zone.as_str(), c.appt("older").await.utc_offset), ("Asia/Tokyo", Some(9 * 3600)));
        c.run("2030-03-08T09:00").await;
        assert_eq!(c.texts().len(), 1);
    }

    #[tokio::test]
    async fn one_cut_off_mid_send_is_not_sent_again_and_the_owner_is_told_once() {
        let c = case().await;
        let id = c.with(MOBILE, "2030-03-09T10:00", "2030-03-01T10:00", |a| {
            (a.reminded_for, a.reminder) = (a.start.clone(), "sending".into())
        })
        .await;
        let told = || appointments::NOTICED.lock().unwrap().iter().filter(|t| **t == id).count();
        let task = c.w.store.get(&id).await.unwrap();
        assert_eq!(shown(&c.rt, &task, task.appointment.as_ref().unwrap(), true), "unknown");
        c.run("2030-03-08T10:05").await;
        c.run("2030-03-08T10:06").await;
        assert_eq!((c.texts().len(), told(), c.appt(&id).await.reminder.as_str()), (0, 1, "unknown"));
    }

    #[tokio::test]
    async fn moved_and_moved_back_each_time_is_reminded() {
        let c = case().await;
        let id = c.booked("2030-03-15T10:00", "2030-03-01T10:00").await;
        for (start, agreed, now) in [("2030-03-15T10:00", "2030-03-01T10:00", "2030-03-14T10:00"), ("2030-03-20T10:00", "2030-03-02T10:00", "2030-03-19T10:00"), ("2030-03-15T10:00", "2030-03-03T10:00", "2030-03-14T10:00")] {
            let mut a = c.appt(&id).await;
            (a.start, a.agreed_for, a.agreed_at) = (start.into(), start.into(), at(agreed).timestamp());
            c.w.store.patch(&id, crate::tasks::TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
            c.run(now).await;
            assert_eq!(c.texts().len(), 1, "{start} agreed {agreed}");
        }
    }

    #[tokio::test]
    async fn switched_on_or_given_more_time_it_leaves_what_was_already_due() {
        let mut c = case().await;
        let past = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        let next = c.booked("2030-03-10T10:00", "2030-03-01T10:00").await;
        let far = c.booked("2030-03-11T10:00", "2030-03-01T10:00").await;
        let http = Client::new();
        // Each look is a fresh start of the program.
        macro_rules! look {
            ($now:expr) => {{
                let owner = Owner { rt: &c.rt, console: "", store: &c.w.store, calls: &c.calls, control: Some(&c.w.reg) };
                Plan::default().tick(&owner, &http, &tz(), at($now)).await;
            }};
        }
        look!("2030-03-08T15:00");
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&past).await.reminder, "");
        look!("2030-03-09T10:20");
        assert_eq!((c.texts().len(), c.appt(&next).await.reminder.as_str()), (1, "sent"));
        c.rt.appointment_remind_minutes = 2880;
        look!("2030-03-09T12:00");
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&far).await.reminder, "");
        // Off, then on again: from then.
        c.rt.appointment_remind_minutes = 1440;
        c.rt.appointment_remind_sms = false;
        look!("2030-03-09T13:00");
        c.rt.appointment_remind_sms = true;
        look!("2030-03-10T10:30");
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&far).await.reminder, "");
    }

    /// To-do items added from a backup are looked at without waiting for another
    /// change. (A few tries: other tests look at the same mark.)
    #[tokio::test]
    async fn one_brought_back_from_a_backup_is_reminded() {
        let c = case().await;
        let owner = Owner { rt: &c.rt, console: "", store: &c.w.store, calls: &c.calls, control: Some(&c.w.reg) };
        let http = Client::new();
        let mut plan = Plan::default();
        plan.tick(&owner, &http, &tz(), at("2030-03-01T10:00")).await;
        assert_eq!(plan.next, None);
        for n in 0..5 {
            let mut task = crate::tasks::draft_from_voicemail("call", PHONE, MOBILE, "", Default::default(), None, false);
            task.id = format!("backup-{n}");
            task.appointment = Some(Appointment {
                start: "2030-03-09T10:00".into(),
                end: "2030-03-09T10:30".into(),
                status: CONFIRMED.into(),
                sim_country: Some("tw".into()),
                zone: "Asia/Taipei".into(),
                utc_offset: Some(8 * 3600),
                ..Default::default()
            });
            assert_eq!(c.w.store.merge(vec![task]).await.unwrap(), 1);
            plan.tick(&owner, &http, &tz(), at("2030-03-08T10:00")).await;
            if !c.texts().is_empty() {
                return;
            }
        }
        panic!("no reminder went out");
    }

    #[tokio::test]
    async fn switched_off_nothing_is_looked_at_and_the_wake_time_goes() {
        let mut c = case().await;
        let id = c.booked("2030-03-09T10:00", "2030-03-01T10:00").await;
        let mut plan = Plan::default();
        let http = Client::new();
        let owner = Owner { rt: &c.rt, console: "", store: &c.w.store, calls: &c.calls, control: Some(&c.w.reg) };
        plan.tick(&owner, &http, &tz(), at("2030-03-07T10:00")).await;
        assert_eq!(plan.next, Some(at("2030-03-08T10:00")));
        c.rt.appointment_remind_sms = false;
        let owner = Owner { rt: &c.rt, console: "", store: &c.w.store, calls: &c.calls, control: Some(&c.w.reg) };
        plan.tick(&owner, &http, &tz(), at("2030-03-08T10:00")).await;
        assert_eq!(plan.next, None);
        assert!(c.texts().is_empty());
        assert_eq!(c.appt(&id).await.reminded_for, "");
    }
}
