//! On a computer that phones are linked to, the calendar callers book in is Bageo's own:
//! the bookings and holds of [`Desk`], shared by all phones, with no event and no phone
//! behind them. What a call sets is on disk before its caller hears of it and stays there
//! until it has its task, so a stop in the middle of a call loses nothing.

use std::io;
use std::path::PathBuf;

use super::*;

/// Beside the settings. Not in a backup: a name that starts with a dot never is.
const FILE_NAME: &str = ".booking_calls.json";

/// A time a call has set and that has no task yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct OnCall {
    /// The call's record; empty: not known.
    #[serde(default)]
    call_id: String,
    serial: String,
    caller_id: String,
    appointment: Appointment,
}

/// What is in [`FILE_NAME`].
#[derive(Debug, Default)]
pub(super) struct OnCalls {
    file: Option<PathBuf>,
    list: Vec<OnCall>,
    /// The file has what did not read and could not be set aside: not to be written over.
    stuck: bool,
}

/// An entry that says whose time it is and when.
fn usable(e: &OnCall) -> bool {
    let a = &e.appointment;
    !a.tag.trim().is_empty() && span_of(a).is_some() && (a.hold_until.is_empty() || parse_local(&a.hold_until).is_some())
}

/// The entries of `file` that read. What does not is set aside first. Err: it could not
/// be, so the file must not be written over.
fn load_on_calls(file: &std::path::Path) -> (Vec<OnCall>, io::Result<()>) {
    let text = match crate::own_events::bytes(file) {
        Ok(Some(text)) => Some(text),
        Ok(None) => return (Vec::new(), Ok(())),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => None,
        Err(e) => {
            warn!("the times set on calls not read: {e}");
            return (Vec::new(), Err(e));
        }
    };
    let entries = text.and_then(|t| serde_json::from_slice::<Vec<Value>>(&t).ok());
    let whole = entries.is_none();
    let entries = entries.unwrap_or_default();
    let had = entries.len();
    let mut list: Vec<OnCall> = entries.into_iter().filter_map(|v| serde_json::from_value(v).ok()).filter(usable).collect();
    let damaged = whole || list.len() < had;
    // Nobody has said yes to it: the owner's to decide, not a booking.
    for a in list.iter_mut().map(|e| &mut e.appointment).filter(|a| a.status == BOOKED && a.time_unconfirmed) {
        a.status = PENDING.to_string();
        a.hold_until.clear();
    }
    if !damaged {
        return (list, Ok(()));
    }
    warn!("{FILE_NAME} does not read, in part or whole: a copy is kept beside it");
    let kept = crate::own_events::set_aside(file, whole).and_then(|()| if whole { Ok(()) } else { write_on_calls(file, &list) });
    if let Err(e) = &kept {
        warn!("{FILE_NAME} could not be set aside: {e}");
    }
    (list, kept)
}

fn write_on_calls(file: &std::path::Path, list: &[OnCall]) -> io::Result<()> {
    if list.is_empty() {
        std::fs::remove_file(file).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
    } else {
        crate::private_file::write_atomic(file, &file.with_extension("json.tmp"), &serde_json::to_vec(list)?)
    }
}

/// Whose calendar callers book in: Bageo's own (`here`: a computer that phones are linked
/// to), or that of the phone which takes the call (Bageo on the phone itself). It is decided
/// by this alone. With its own, no phone's calendar is ever asked, whatever its app offers.
pub fn keep_calendar_here(store: &TaskStore, control: &ControlRegistry, here: bool) {
    control.leave_calendars(here);
    let desk = store.desk();
    desk.here.store(here, Ordering::SeqCst);
    if here {
        let _ = desk.own.set(crate::own_events::path(store.root()));
        desk.read_on_calls(crate::closures::path(store.root()).with_file_name(FILE_NAME));
    }
}

/// What the calendar a call of `serial` goes by lets it do.
pub async fn calendar_of(store: &TaskStore, control: &ControlRegistry, serial: &str) -> Option<Capability> {
    if store.desk().is_here() {
        Some(Capability::ReadWrite)
    } else {
        control.calendar_capability(serial).await
    }
}

impl Desk {
    /// This is the calendar itself ([`keep_calendar_here`]).
    pub fn is_here(&self) -> bool {
        self.here.load(Ordering::SeqCst)
    }

    /// Everything that keeps a time from being booked but the days off: what is kept and
    /// booked for callers, and what the owner has put in themselves ([`crate::own_events`]),
    /// as it is at this moment.
    pub(super) fn taken(&self, now: NaiveDateTime, except: &[String]) -> Vec<booking::Span> {
        let mut out = self.own.get().map_or_else(Vec::new, |file| crate::own_events::spans(file, now));
        let k = self.kept();
        out.extend(k.holds.spans_without(now, except));
        out.extend(k.booked.iter().filter(|(tag, ..)| !except.contains(tag)).map(|(.., span)| *span));
        out
    }

    /// What is kept or booked for callers in `span`, by tag.
    fn of_callers_in(&self, span: booking::Span, now: NaiveDateTime) -> Vec<(String, booking::Span)> {
        let k = self.kept();
        let booked = k.booked.iter().map(|(tag, _, at)| (tag.clone(), *at));
        let mut out: Vec<(String, booking::Span)> = k.holds.list(now).map(|h| (h.tag.clone(), h.span)).chain(booked).filter(|(_, at)| at.overlaps(&span)).collect();
        out.sort_by(|(a, at), (b, to)| (at.start, at.end, a).cmp(&(to.start, to.end, b)));
        out.dedup();
        out
    }

    fn on_calls(&self) -> std::sync::MutexGuard<'_, OnCalls> {
        self.on_calls.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The times calls had set when the program stopped are nobody else's from the start.
    fn read_on_calls(&self, file: PathBuf) {
        let (list, kept) = load_on_calls(&file);
        list.iter().for_each(|e| self.keep_on_call(e));
        *self.on_calls() = OnCalls { file: Some(file), list, stuck: kept.is_err() };
        // Both files are looked at from the start.
        self.unread();
    }

    /// Something of this calendar did not read and the owner has not seen to it: nobody is
    /// booked at once, their time is kept for the owner's yes.
    pub fn unread(&self) -> bool {
        self.is_here() && self.own.get().is_some_and(|file| crate::own_events::unread(file) || self.on_calls().stuck)
    }
    /// The time of `e` is taken, unless its task says so already.
    fn keep_on_call(&self, e: &OnCall) {
        let a = &e.appointment;
        let had = self.kept().tasks.contains(&a.tag);
        let Some(span) = a.here_span().filter(|_| !had) else { return };
        let region = a.sim_country.clone().or_else(|| crate::phone_region::last_sim(&e.serial)).or_else(|| self.home());
        let number = booking::number_key(&e.caller_id, region.as_deref());
        if a.status == BOOKED {
            self.booked(&a.tag, number, span);
        } else if let Some(until) = parse_local(&a.hold_until) {
            self.hold(Hold { tag: a.tag.clone(), number, span, until }, local_now());
        }
    }

    /// `task` could not be written: what its call had set stands as before.
    pub fn has_no_task(&self, task: &TaskRecord) {
        self.forget(task);
        let tag = task.appointment.as_ref().map(|a| a.tag.as_str()).unwrap_or_default();
        let left = self.on_calls().list.iter().find(|e| e.appointment.tag == tag).cloned();
        if let Some(e) = left {
            self.keep_on_call(&e);
        }
    }

    /// Nothing changes unless it is on disk.
    fn change_on_calls(&self, change: impl FnOnce(&mut Vec<OnCall>)) -> io::Result<()> {
        let mut all = self.on_calls();
        let mut list = all.list.clone();
        change(&mut list);
        if list == all.list {
            return Ok(());
        }
        let file = all.file.clone().ok_or(io::ErrorKind::NotFound)?;
        if all.stuck {
            load_on_calls(&file).1?;
            all.stuck = false;
        }
        write_on_calls(&file, &list)?;
        all.list = list;
        Ok(())
    }

    fn write_down(&self, entry: OnCall) -> io::Result<()> {
        self.change_on_calls(|list| {
            list.retain(|e| e.appointment.tag != entry.appointment.tag);
            list.push(entry);
        })
    }

    /// `tag` is no longer only a call's: it has its task, or stands for nothing.
    pub(super) fn strike(&self, tag: &str) {
        if self.is_written_down(tag) {
            if let Err(e) = self.change_on_calls(|list| list.retain(|e| e.appointment.tag != tag)) {
                warn!("a time set on a call is still noted as one: {e}");
            }
        }
    }

    pub(super) fn is_written_down(&self, tag: &str) -> bool {
        self.on_calls().list.iter().any(|e| e.appointment.tag == tag)
    }

    /// `task` is on disk.
    pub fn has_task(&self, task: &TaskRecord) {
        if let Some(a) = task.appointment.as_ref().filter(|a| !a.tag.is_empty()) {
            self.strike(&a.tag);
        }
    }

    /// The call that set `a` is gone, and nobody has seen to that time: it stays as it is,
    /// and gets its task ([`tasks_left_by_calls`]).
    pub(super) fn outlives_call(&self, a: &Appointment, seen_to: bool) -> bool {
        self.is_here() && (a.status == BOOKED || !seen_to) && self.is_written_down(&a.tag)
    }
}

impl ApptSession {
    /// Keep `appt` on disk before its caller is told that it is set. Err: it is not, so it
    /// does not count as set.
    pub(super) fn write_down(&self, cal: &CallCalendar, appt: &Appointment) -> std::result::Result<(), CalendarError> {
        let entry = {
            let b = self.book.book();
            let appointment = Appointment { sim_country: b.sim_country.clone(), sim_sub_id: b.sim_sub_id, ..appt.clone() };
            OnCall { call_id: b.record_id.clone(), serial: cal.serial.clone(), caller_id: self.caller_id.clone(), appointment }
        };
        cal.desk.write_down(entry).map_err(|e| {
            warn!("appointment not saved: {e}");
            CalendarError::ProviderError
        })
    }

    /// The same for a time that is only kept, once its caller has said yes to it.
    pub(super) fn write_down_hold(&self, cal: &CallCalendar, appt: &Appointment) {
        if cal.desk.is_here() && !appt.time_unconfirmed && !appt.hold_until.is_empty() {
            // It is kept all the same while the program runs.
            let _ = self.write_down(cal, appt);
        }
    }

    /// What the caller has told since of the times written down goes with them.
    pub(super) fn write_down_news(&self, cal: &CallCalendar) {
        let written: Vec<Appointment> = cal.desk.on_calls().list.iter().map(|e| e.appointment.clone()).collect();
        let said = |a: &Appointment| (a.title.clone(), a.caller_name.clone(), a.details.clone());
        let news: Vec<Appointment> = {
            let b = self.book.book();
            let old = |a: &Appointment| written.iter().find(|w| w.tag == a.tag).is_some_and(|w| said(w) != said(a));
            b.slots.iter().map(|s| &s.appt).filter(|a| old(a)).cloned().collect()
        };
        for a in &news {
            let _ = self.write_down(cal, a);
        }
    }
}

/// What came of [`Owner::put_own`].
pub enum OwnPut {
    Kept(crate::own_events::OwnEvent),
    /// These are booked or kept for callers then: `{start, end, name}`.
    Conflict(Vec<Value>),
    Bad(crate::own_events::Bad),
}

impl Owner<'_> {
    /// The owner puts `event` into this calendar, a new one or in the place of the one with
    /// its id. Over what callers have only with `force`, and those stay as they are. No call
    /// books in between.
    pub async fn put_own(&self, event: crate::own_events::OwnEvent, force: bool) -> io::Result<OwnPut> {
        use crate::own_events as own;
        let (desk, file) = (self.store.desk(), own::path(self.store.root()));
        let _turn = desk.turn.lock().await;
        let now = local_now();
        let unread = own::noted(&file);
        let event = match own::check(event, now) {
            Ok(event) => event,
            Err(bad) => return Ok(OwnPut::Bad(bad)),
        };
        if !event.id.is_empty() && !own::list(&file, now).iter().any(|e| e.id == event.id) {
            return Ok(OwnPut::Bad(own::Bad::NotFound));
        }
        let with = match event.span() {
            Some(span) if !force => self.callers_in(span, now).await,
            _ => Vec::new(),
        };
        if !with.is_empty() {
            return Ok(OwnPut::Conflict(with));
        }
        let kept = own::put(&file, event, now)?;
        if kept.is_ok() && unread {
            own::seen(&file);
        }
        Ok(kept.map_or_else(OwnPut::Bad, OwnPut::Kept))
    }

    /// Each with the name it is under, else its number.
    async fn callers_in(&self, span: booking::Span, now: NaiveDateTime) -> Vec<Value> {
        let desk = self.store.desk();
        let found = desk.of_callers_in(span, now);
        if found.is_empty() {
            return Vec::new();
        }
        let tasks = self.store.list(0).await;
        let on_calls = desk.on_calls().list.clone();
        let who = |a: &Appointment, serial: &str, caller_id: &str| {
            let region = caller_region(self.rt, a, serial);
            let contact = crate::contacts::lookup(caller_id, region.as_deref()).map(|c| c.name).filter(|n| !n.trim().is_empty());
            contact.unwrap_or_else(|| if a.caller_name.trim().is_empty() { caller_id.trim().to_string() } else { a.caller_name.clone() })
        };
        let name = |tag: &str| {
            let task = tasks.iter().find_map(|t| t.appointment.as_ref().filter(|a| desk_tag(t, a) == tag).map(|a| who(a, &t.serial, &t.caller_id)));
            task.or_else(|| on_calls.iter().find(|e| e.appointment.tag == tag).map(|e| who(&e.appointment, &e.serial, &e.caller_id))).unwrap_or_default()
        };
        found.iter().map(|(tag, at)| json!({ "start": stamp(at.start), "end": stamp(at.end), "name": name(tag) })).collect()
    }
}

/// The times set on calls that are over without anybody having seen to them get their
/// tasks: the program was stopped in the middle, or the task could not be written then.
/// Returned are the ones the owner is still to be told of; what an interrupted call left
/// is told with that call.
pub async fn tasks_left_by_calls(store: &TaskStore, calls: &CallStore) -> Vec<TaskRecord> {
    let desk = store.desk();
    if !desk.is_here() || desk.on_calls().list.is_empty() {
        return Vec::new();
    }
    let _turn = desk.turn.lock().await;
    let all = desk.on_calls().list.clone();
    let mut out = Vec::new();
    for e in all {
        let a = &e.appointment;
        if desk.call_of(&a.tag).is_some() {
            continue;
        }
        let has_task = store.list(0).await.iter().any(|t| t.appointment.as_ref().is_some_and(|b| b.tag == a.tag));
        if has_task || desk.is_void(&a.tag) {
            desk.strike(&a.tag);
            continue;
        }
        let Some(task) = create_for(store, &e.call_id, &e.serial, &e.caller_id, a).await else {
            continue;
        };
        info!("appointment of a call nobody saw to the end of kept task_id={} status={}", task.id, a.status);
        if !calls.agreed_before_stop(&e.call_id, a).await {
            out.push(task);
        }
    }
    out
}
