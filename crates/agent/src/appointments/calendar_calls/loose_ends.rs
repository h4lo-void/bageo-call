// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Requests that wait for the owner have a limit and an end, older records and
//! the phone read a time the same way, and a caller who was not told in time is
//! not taken for one who was.

use super::*;
use crate::phone_calendar::EventStatus;

const NOT_KEPT: &str = "沒有保留：這個號碼已經有 3 筆預約";

/// Shop mode off; from nine to three the AI may set a time, others are the owner's.
fn everyday() -> RuntimeSettings {
    let mut rt = settings("hold");
    rt.shop_mode = false;
    rt
}

/// A call that leaves a request for `start`, which is the owner's to decide on.
async fn asks_for(w: &World, caller: &str, start: &str) -> (ApptSession, Vec<TaskRecord>) {
    let s = w.call_with(&everyday(), caller).await;
    check(&s, json!({ "start": start })).await;
    exchange(&s);
    let v = propose(&s, start, json!({ "confirmed_by_caller": true, "moves_earlier": false })).await;
    assert_eq!((v["status"].as_str(), v.get("held")), (Some("pending_owner_confirmation"), None), "{v}");
    assert!(v["tell_caller"].as_str().unwrap().contains("The time and what it is about are written down"), "the AI says it has noted it, limit or not: {v}");
    let made = w.tasks_of(&s, caller).await;
    (s, made)
}

async fn waiting(w: &World) -> Vec<TaskRecord> {
    w.store.list(0).await.into_iter().filter(|t| t.appointment.as_ref().is_some_and(|a| a.status == PENDING)).collect()
}

/// Shop mode off, times out of the hours: each call used to leave one more task
/// and one more notification, without end.
#[tokio::test]
async fn requests_without_a_hold_count_for_the_limit_of_a_number() {
    for callers in [["0912000001", "+886 912 000 001", "0912-000-001", "+886912000001"], ["", "unknown", "-1", ""]] {
        let w = world("rw").await;
        let mut last = None;
        for (i, caller) in callers.into_iter().enumerate() {
            let (s, made) = asks_for(&w, caller, &on(2 + i as i64, 20)).await;
            assert_eq!(made.len(), usize::from(i < 3), "{callers:?} {i}");
            last = Some(s);
        }
        assert_eq!(waiting(&w).await.len(), 3, "{callers:?}");
        // The summary of the fourth has it, and why; it is not there to be answered.
        let a = last.unwrap().book.outcome().unwrap();
        let line = summary_line(&a, "");
        assert!(a.start == on(5, 20) && line.contains(NOT_KEPT) && !line.contains(&*texts().ap_web_console), "{line}");
        assert!(todo_line(Some(&a), &[]).unwrap().contains(NOT_KEPT));
        // Another number has its own; so does this one after a restart.
        assert_eq!(asks_for(&w, "0912000777", &on(2, 21)).await.1.len(), 1);
        let again = TaskStore::new(w.root.join("tasks"));
        let number = booking::number_key(callers[0], Some("tw"));
        assert!(again.desk().is_full(number.as_deref(), &[], local_now()), "{callers:?}");
        // One answered makes room for one more.
        let (rt, calls) = (everyday(), w.calls());
        let id = waiting(&w).await.iter().find(|t| t.caller_id != "0912000777").unwrap().id.clone();
        assert_eq!(w.owner(&rt, &calls).decide(&id, false, Some(Reply::None), None).await.unwrap().2, Decision::Settled);
        assert_eq!(asks_for(&w, callers[0], &on(9, 20)).await.1.len(), 1, "{callers:?}");
    }
}

/// Without a calendar every appointment waits like that.
#[tokio::test]
async fn the_limit_holds_without_a_calendar_too() {
    let w = world("rw").await;
    let calls = w.calls();
    for i in 0..5 {
        let call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        let record = calls.finalize(call, "ended").await;
        let a = Appointment { start: on(2 + i, 10), end: on(2 + i, 11), status: PENDING.into(), mode: "confirm".into(), sim_country: Some("tw".into()), tag: format!("plain-{i}"), ..Default::default() };
        assert_eq!(create_tasks(&w.store, &record, &a).await.len(), usize::from(i < 3), "{i}");
    }
}

/// Times to choose from are one matter: all of them reach the owner, or none.
#[tokio::test]
async fn a_choice_of_times_is_never_cut_in_two() {
    let w = world("rw").await;
    for i in 0..2 {
        assert_eq!(asks_for(&w, CALLER, &on(2 + i, 20)).await.1.len(), 1);
    }
    for (first, made) in [(10, 3), (14, 0)] {
        let s = w.call_with(&everyday(), CALLER).await;
        let times: Vec<NaiveDateTime> = (0..3).map(|n| parse_local(&on(first + n, 20)).unwrap()).collect();
        s.take_down_choice(&times, None, true, local_now()).await;
        assert_eq!((s.book.outcomes().len(), w.tasks_of(&s, CALLER).await.len()), (3, made));
    }
}

/// The summary came later: one request too many is in the notes only.
#[tokio::test]
async fn a_late_summary_keeps_to_the_limit() {
    let w = world("rw").await;
    for i in 0..3 {
        asks_for(&w, CALLER, &on(2 + i, 20)).await;
    }
    let (rt, calls) = (everyday(), w.calls());
    let call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    let call = calls.finalize(call, "ended").await;
    calls.save_notes(&call.id, &crate::calls::CallNotes::default()).await.unwrap();
    let link = CalendarLink { phone: w.reg.calendar_capability(PHONE).await, port: w.reg.clone(), store: w.store.clone(), calls: w.calls(), http: Client::new() };
    let check = crate::summary::BookingCheck { ended: local_now(), everyday: Some(Default::default()), ..Default::default() };
    let asks = |start: String, times: Vec<String>| crate::summary::BookingWish {
        wants: "yes".into(),
        about: "asks".into(),
        weekday: parse_local(&start).map(|t| t.format("%A").to_string()).unwrap_or_default(),
        start,
        times,
        ..Default::default()
    };
    for wish in [asks(on(8, 20), vec![]), asks(String::new(), vec![on(9, 20), on(10, 20)])] {
        assert!(w.owner(&rt, &calls).settle_wish(&Client::new(), &link, &call, "", &wish, &check).await.is_none(), "{wish:?}");
    }
    assert_eq!(waiting(&w).await.len(), 3);
    let noted = calls.load_notes(&call.id).await.unwrap().appointment.unwrap().each();
    assert!(noted.iter().any(|a| a.start == on(8, 20)) && noted.iter().all(|a| a.auto_error == NUMBER_LIMIT), "{noted:?}");
}

// ---- Time zones

fn ahead_here() -> i32 {
    chrono::Local::now().offset().local_minus_utc()
}

/// A booked appointment as one from before zones were kept: neither the record
/// nor the store knows its zone.
async fn older(w: &World, start: &str) -> String {
    let mut t = w.after("direct", start).await;
    w.store.forget(&t.id).await;
    let a = t.appointment.as_mut().unwrap();
    a.zone.clear();
    a.utc_offset = None;
    let id = t.id.clone();
    assert_eq!(w.store.merge(vec![t]).await.unwrap(), 1);
    assert!(w.appt(&id).await.zone_unknown());
    id
}

/// The event says which clock an older record is on: the list learns it, and so
/// does a change that comes first.
#[tokio::test]
async fn an_older_record_gets_the_zone_of_its_event() {
    for listed in [true, false] {
        let w = world("rw").await;
        let (rt, calls) = (w.texting("direct").await, w.calls());
        let o = w.owner(&rt, &calls);
        let id = older(&w, &on(2, 10)).await;
        w.cal.lock().unwrap().zone = Some(("Etc/Abroad".into(), ahead_here() + 3600));
        if listed {
            o.bookings().await;
        } else {
            o.cancel(&id, "owner", Some(Reply::None)).await.unwrap().unwrap();
        }
        let a = w.appt(&id).await;
        assert_eq!((a.zone.as_str(), a.utc_offset, a.start.clone(), a.owner_changed), ("Etc/Abroad", Some(ahead_here() + 3600), on(2, 10), false), "{listed}");
        // An hour earlier on the phone's clock, here as there.
        assert_eq!(a.here(parse_local(&a.start).unwrap()), parse_local(&on(2, 9)).unwrap());
        if listed {
            let b = o.booking(&id).await;
            assert_eq!((b["zone"].as_str(), b["utc_offset"].as_i64()), (Some("Etc/Abroad"), Some(i64::from(ahead_here() + 3600))), "for the list to say so");
        }
    }
}

#[test]
fn a_zone_never_loses_its_offset() {
    let span = |h| booking::Span { start: parse_local(&format!("2030-01-08T{h}:00")).unwrap(), end: parse_local(&format!("2030-01-08T{}:00", h + 1)).unwrap() };
    let moved = |zone: &str, offset| EventStatus { tag: "t".into(), event_id: "dev:1".into(), state: EventState::Moved(span(15)), zone: zone.into(), utc_offset: offset };
    let was = Appointment { start: "2030-01-08T10:00".into(), end: "2030-01-08T11:00".into(), zone: "Etc/Abroad".into(), utc_offset: Some(3600), ..Default::default() };
    for (zone, said, want) in [
        ("Etc/Abroad", None, 3600),
        ("Etc/Abroad", Some(7200), 7200),
        // The zone's own where the phone does not say, or says what cannot be.
        ("Asia/Tokyo", None, 9 * 3600),
        ("Asia/Tokyo", Some(-5 * 3600), 9 * 3600),
        ("America/New_York", Some(-4 * 3600), -5 * 3600),
        ("", None, 3600),
    ] {
        let mut a = was.clone();
        follow(&mut a, &moved(zone, said));
        assert_eq!((a.utc_offset, a.start.as_str()), (Some(want), "2030-01-08T15:00"), "{zone} {said:?}");
    }
}

// ---- Time off at night

/// Cancelled at night, and by morning its time has passed: not told, and in
/// sight, until the owner tells the caller after all.
#[tokio::test]
async fn a_caller_who_could_not_be_told_in_time_stays_in_sight() {
    let w = world("rw").await;
    let (rt, calls) = (w.texting("direct").await, w.calls());
    let o = w.owner(&rt, &calls);
    let id = w.after("direct", &on(2, 10)).await.id;
    w.texts();
    w.closed_on(0, 2, vec![id.clone()]);
    let at = |h| chrono::Local::now().date_naive().and_hms_opt(h, 0, 0).unwrap();
    w.unplug().await;
    crate::closures::run_at(&o, &Client::new(), at(23)).await;
    w.reg.register_client(PHONE.to_string(), w.phone.sink.clone()).await;
    w.reg.set_calendar(PHONE, Some(Capability::ReadWrite)).await;
    w.reg.set_supports_sms(PHONE, true).await;
    crate::closures::run_at(&o, &Client::new(), at(23)).await;
    let mut a = w.appt(&id).await;
    assert_eq!((a.status.as_str(), a.cancelled.as_str()), (DECLINED, "owner"));
    // Its time comes and goes before anybody may be told.
    let past = local_now() - Span::hours(1);
    (a.start, a.end) = (stamp(past), stamp(past + Span::minutes(30)));
    w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    crate::closures::run_at(&o, &Client::new(), at(8)).await;
    assert!(w.texts().is_empty());
    let b = o.booking(&id).await;
    assert_eq!((b["state"].as_str(), b["notice"]["kind"].as_str(), b["notice"]["way"].as_str()), (Some("cancelled"), Some("cancelled"), Some("sms")), "{b}");
    assert_eq!((b["notice"]["result"].as_str(), &b["can"]["notify"]), (Some(&*texts().ap_past), &json!(true)), "{b}");
    // Not tried again by itself.
    let events = w.store.get(&id).await.unwrap().events.len();
    for h in [9, 10] {
        crate::closures::run_at(&o, &Client::new(), at(h)).await;
    }
    assert!(w.texts().is_empty() && w.store.get(&id).await.unwrap().events.len() == events);
    // The owner's press: one that fails leaves it there, one that goes through settles it.
    w.fail("sms", "radio_off");
    assert!(o.notify(&id, Reply::Sms).await.unwrap().is_ok());
    assert_eq!(o.booking(&id).await["can"]["notify"], true);
    let mut a = w.appt(&id).await;
    a.resent_at = 0;
    w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    w.fine();
    w.texts();
    assert!(o.notify(&id, Reply::Sms).await.unwrap().is_ok());
    assert_eq!((w.texts().len(), &o.booking(&id).await["can"]["notify"]), (1, &json!(false)));
}

/// The program stopped between the cancelling and the telling, and is back once
/// the time has passed.
#[tokio::test]
async fn a_stop_before_the_caller_was_told_is_no_telling_either() {
    let w = world("rw").await;
    let (rt, calls) = (w.texting("direct").await, w.calls());
    let o = w.owner(&rt, &calls);
    let id = w.after("direct", &on(2, 10)).await.id;
    o.text_booked(&Client::new(), &id).await;
    assert_eq!(w.texts().len(), 1, "told that it is booked");
    w.closed_on(0, 2, vec![id.clone()]);
    let mut a = w.appt(&id).await;
    let past = local_now() - Span::hours(1);
    (a.start, a.end) = (stamp(past), stamp(past + Span::minutes(30)));
    (a.status, a.cancelled) = (DECLINED.into(), "owner".into());
    w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    let at = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    crate::closures::run_at(&o, &Client::new(), at).await;
    let b = o.booking(&id).await;
    assert!(w.texts().is_empty() && b["notice"]["kind"] == "cancelled" && b["can"]["notify"] == true, "{b}");
}

// ---- "It was only word of something fixed"

/// The summary takes it for mere word: nothing new is made of the call, and what
/// the AI took down for the owner on it stays, whenever the summary comes.
#[tokio::test]
async fn what_the_ai_took_down_outlives_a_summary_that_calls_it_word() {
    let at = on(2, 20);
    let tells = crate::summary::BookingWish { wants: "yes".into(), about: "tells".into(), start: at.clone(), weekday: weekday_of(&at).into(), ..Default::default() };
    for (took_down, late) in [(true, false), (true, true), (false, false), (false, true)] {
        let w = world("rw").await;
        let s = w.call_with(&everyday(), CALLER).await;
        check(&s, json!({ "start": at })).await;
        exchange(&s);
        if took_down {
            propose(&s, &at, YES()).await;
        }
        s.book.keep_left_open("").await;
        let check = s.book.check_wish("").await.unwrap();
        if late {
            w.tasks_of(&s, CALLER).await;
            let (rt, calls) = (everyday(), w.calls());
            let id = waiting(&w).await[0].call_id.clone();
            let call = calls.get(&id).await.unwrap();
            let link = CalendarLink { phone: w.reg.calendar_capability(PHONE).await, port: w.reg.clone(), store: w.store.clone(), calls: w.calls(), http: Client::new() };
            assert!(w.owner(&rt, &calls).settle_wish(&Client::new(), &link, &call, "", &tells, &check).await.is_none());
        } else {
            assert_eq!(s.book.settle_wish(&tells, &check).await, !took_down);
            w.tasks_of(&s, CALLER).await;
        }
        assert_eq!(waiting(&w).await.len(), usize::from(took_down), "took_down={took_down} late={late}");
    }
}
