// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A yes is heard, the time is set, and then they say that they only listened, that it is
//! not decided or that it is to stay open. What this call did last is taken back at once: a
//! time set on it is one that waits for their yes again, and an appointment from before it
//! is as it was. The AI is told so and says it. A clear yes after that sets it as before.

use super::*;

/// What this call did last ([`CallAppointments::last_undecided`]).
enum Last {
    Set(Appointment),
    Change(Changed),
}

impl CallAppointments {
    /// They have said, since the last thing this call set or changed, that they have not
    /// decided on it: that thing, and their words.
    fn last_undecided(&self) -> Option<(Last, String)> {
        if !self.is_written_down() || self.is_discarded() {
            return None;
        }
        let text = self.text();
        let b = self.book();
        let set = b.slots.iter().filter(|s| s.appt.status == BOOKED).map(|s| (s.written, Last::Set(s.appt.clone())));
        let changed = b.changes.done.iter().filter(|d| !d.after).map(|d| (d.at, Last::Change(d.clone())));
        let (from, last) = set.chain(changed).max_by_key(|(at, _)| *at)?;
        let start = match &last {
            Last::Set(a) => &a.start,
            Last::Change(d) => d.to.as_ref().map_or(&d.start, |(to, _)| to),
        };
        let words = crate::agreed::undecided_since(&text, &lines_of_call(text.get(from..)?), parse_local(start)?, b.talk.lang)?;
        Some((last, words))
    }

    pub fn is_undecided(&self) -> bool {
        self.last_undecided().is_some()
    }

    /// The one at `start` was taken back for that, and they said no yes to it since: the end
    /// of the call does not set it again for the yes before.
    pub(super) fn is_still_undecided(&self, start: &str) -> bool {
        let text = self.text();
        let b = self.book();
        b.slots.iter().any(|s| s.appt.start == start && !s.taken_back.is_empty()) && parse_local(start).is_some_and(|at| crate::agreed::undecided_since(&text, &lines_of_call(&text), at, b.talk.lang).is_some())
    }
}

impl ApptSession {
    /// What this call did last is not done any more when its caller has said since that they
    /// have not decided. What to tell the AI; None: it all stands.
    pub async fn take_back_undecided(&self, talk: &Talk) -> Option<LateAnswer> {
        let cal = self.calendar.as_ref()?;
        if !self.book.is_undecided() {
            return None;
        }
        let _running = self.book.start_proposal();
        let _turn = self.book.turns.lock().await;
        let (last, words) = self.book.last_undecided()?;
        let say = |start: &str| say_stamp(start, self.say_lang(talk));
        let text = match last {
            Last::Set(a) => {
                self.unset(cal, &a, words, talk).await;
                EN_APPOINTMENTS_CAL_UNDECIDED_NOTE.fill(&[("when", &say(&a.start)), ("start", &a.start)])
            }
            Last::Change(d) => {
                self.change_back(cal, &d, &words, talk).await?;
                EN_APPOINTMENTS_CAL_CHANGE_UNDECIDED_NOTE.fill(&[("when", &say(&d.start))])
            }
        };
        Some(LateAnswer { text, booked: None })
    }

    /// `a`, set on this call, is kept and waits for their yes, as before they gave it.
    async fn unset(&self, cal: &CallCalendar, a: &Appointment, words: String, talk: &Talk) {
        self.delete_event(cal, a).await;
        let now = local_now();
        let kept = {
            let mut b = self.book.book();
            let tag = b.fresh_tag(&self.tag);
            for s in b.slots.iter_mut().filter(|s| s.appt.replaces == a.tag) {
                s.appt.replaces = tag.clone();
            }
            b.agreed = None;
            b.claimed.remove(&a.start);
            b.unclaimed.remove(&(a.start.clone(), false));
            let Some(s) = b.slots.iter_mut().find(|s| s.appt.tag == a.tag) else { return };
            s.appt.forget_event();
            (s.appt.tag, s.appt.status) = (tag, PENDING.to_string());
            (s.appt.time_unconfirmed, s.appt.auto_error) = (true, "not_confirmed".to_string());
            if let Some(span) = span_of(&s.appt) {
                keep_until(&mut s.appt, booking::hold_until(now, cal.hold_minutes, span.start), now);
            }
            // The AI hears of it now; nothing is to remind it of a yes they did not mean.
            (s.waits_yes, s.reminded, s.told, s.uncertain) = (true, [true; 2], false, false);
            (s.cancel_asked, s.taken_back) = (false, words);
            s.appt.clone()
        };
        cal.desk.void(&a.tag);
        if let (Some(until), Some(span)) = (parse_local(&kept.hold_until), kept.here_span()) {
            cal.desk.hold(Hold { tag: kept.tag.clone(), number: self.number(cal), span, until }, now);
        }
        self.book.asked(&a.start, talk);
        info!("appointment start={} is not set any more: its caller has not decided", a.start);
    }

    /// The appointment from before the call is as it was before the change `d`. None: it could
    /// not be put back, and the owner gets their words.
    async fn change_back(&self, cal: &CallCalendar, d: &Changed, words: &str, talk: &Talk) -> Option<()> {
        let id = d.task.as_str();
        let find = || async { cal.store.get(id).await.and_then(|t| t.appointment.clone().map(|a| Prior { task: t, appt: a, changes: Vec::new(), before: None })) };
        let now_at = find().await?;
        let done = match &d.to {
            Some((to, _)) if now_at.appt.start != *to => return None,
            Some(_) => {
                let (tags, stood) = ([desk_tag(&now_at.task, &now_at.appt)], stands_as(&now_at.appt, None));
                Box::pin(cal.owner().shift(id, &d.start, Some((&tags, &stood)), Some(Reply::None), false)).await
            }
            None => Box::pin(cal.owner().restore(id, Some(Reply::None), false)).await,
        };
        let why = match done {
            Ok(Ok(_)) => "",
            Ok(Err(why)) => why.code(),
            Err(e) => {
                warn!("appointment not put back task_id={id}: {e:#}");
                Refusal::CalendarError.code()
            }
        };
        let prior = find().await?;
        if !why.is_empty() {
            info!("appointment not put back for its caller task_id={id}: {why}");
            self.pass_word(cal, words, Some(&prior), &[]).await;
            // Tried once: it stays, and the owner knows.
            self.book.book().changes.done.iter_mut().filter(|c| c.task == d.task).for_each(|c| c.after = true);
            return None;
        }
        info!("appointment put back: its caller has not decided task_id={id}");
        {
            let mut b = self.book.book();
            b.changes.done.retain(|c| c.task != d.task);
            b.changes.stood.remove(id);
            if let Some((to, _)) = &d.to {
                b.claimed.remove(to);
                b.unclaimed.remove(&(to.clone(), false));
            } else {
                b.claimed_off.remove(&d.start);
                b.unclaimed.remove(&(d.start.clone(), true));
                b.off_at.pop();
            }
        }
        let to = d.to.as_ref().map(|(to, _)| to.as_str());
        self.book.ask_change(&prior, to, Some(talk.ai), false);
        if let Some(a) = self.book.book().changes.ask_of(id, to) {
            a.reminded = [true; 2];
        }
        self.tell_owner_kept(cal, &prior);
        Some(())
    }
}