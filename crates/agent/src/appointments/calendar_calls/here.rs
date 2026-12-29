// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The calendar is the computer's own ([`keep_calendar_here`]): shared by every phone, there
//! without any, and no phone's calendar is asked for anything, whatever its app offers.

use super::changes::{manage, shift};
use super::*;

const OTHER: &str = "0912000002";
/// A yes as callers say it.
const YESES: [(&str, &str); 9] = [
    ("zh-TW", "好，可以"),
    ("en", "Yes, please"),
    ("ja", "はい、お願いします"),
    ("ko", "네, 좋아요"),
    ("es", "Sí, perfecto"),
    ("fr", "Oui, d'accord"),
    ("de", "Ja, passt"),
    ("pt", "Sim, pode marcar"),
    ("zh-CN", "好的，没问题"),
];

/// One line of the program says whose calendar it is, and goes by where the program runs.
#[test]
fn whose_calendar_it_is_is_decided_once() {
    let calls = |file: &str| file.matches("keep_calendar_here(").count();
    let lib = include_str!("../../lib.rs");
    assert_eq!(calls(lib), 1);
    assert!(lib.contains("appointments::keep_calendar_here(&task_store, &control, !crate::config::is_embedded());"));
}

/// `phone_can`: what the phone's app says of its calendar; `old`: nothing.
async fn here(phone_can: &str) -> World {
    let w = world(phone_can).await;
    keep_calendar_here(&w.store, &w.reg, true);
    w
}

/// The program is started again: the store reads its files anew.
fn restarted(w: &World) -> (Arc<TaskStore>, ControlRegistry) {
    let (store, reg) = (TaskStore::new(w.root.join("tasks")), ControlRegistry::default());
    keep_calendar_here(&store, &reg, true);
    (store, reg)
}

fn says(s: &ApptSession, text: &str) {
    turn(s);
    let talk = s.book.book().talk;
    s.book.heard(text, &talk);
}

/// The caller asks for `start` and says `yes` to it read back.
async fn agree_in(s: &ApptSession, start: &str, yes: &str) -> Value {
    let first = propose(s, start, json!({})).await;
    assert_eq!(first["ask_first"], true, "{first}");
    says(s, yes);
    propose(s, start, YES()).await
}

/// When times are taken here.
fn taken(store: &TaskStore) -> Vec<String> {
    let mut all: Vec<String> = store.desk().taken(local_now(), &[]).iter().map(|s| stamp(s.start)).collect();
    all.sort();
    all.dedup();
    all
}

fn nothing_asked(w: &World) {
    let seen = &w.cal.lock().unwrap().seen;
    assert!(seen.is_empty(), "a phone was asked about its calendar: {seen:?}");
}

/// No words of a phone's calendar, nor of anything written into one.
fn no_calendar_words(text: &str) {
    let p = texts();
    for no in [&p.ap_not_in_calendar, &p.ap_untold, &p.ap_open_app, &p.ap_change_failed] {
        assert!(!text.contains(no.as_str()), "{text}");
    }
    let has = |template: &str| template.split("{}").filter(|part| part.trim().chars().count() > 6).any(|part| text.contains(part.trim()));
    assert!(!has(&p.ap_void_failed) && !has(&p.ap_voided) && !has(&p.ap_event_edited) && !has(&p.ap_replaced), "{text}");
}

/// `path` cannot be written until it is given back.
struct Blocked(std::path::PathBuf);

impl Blocked {
    fn new(path: std::path::PathBuf) -> Self {
        std::fs::create_dir_all(path.join("in the way")).unwrap();
        Self(path)
    }
}

impl Drop for Blocked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn on_calls_blocked(w: &World) -> Blocked {
    Blocked::new(w.root.join("config").join(".booking_calls.json.tmp"))
}

fn task_blocked(w: &World, id: &str) -> Blocked {
    Blocked::new(w.root.join("tasks").join(format!("{id}.json.tmp")))
}

#[tokio::test]
async fn the_computer_books_whatever_the_phone_says_of_its_calendar() {
    for (i, (lang, yes)) in YESES.into_iter().enumerate() {
        let phone = ["rw", "r", "none", "old", "gone"][i % 5];
        let w = here(phone).await;
        if phone == "gone" {
            w.unplug().await;
        }
        let s = w.call("direct").await;
        assert!(s.looks_at_calendar(), "{lang} {phone}");
        assert_eq!(check(&s, json!({ "start": on(2, 10) })).await["free"], true, "{lang}");
        let v = agree_in(&s, &on(2, 10), yes).await;
        assert_eq!((v["status"].as_str(), v["start"].as_str()), (Some("booked"), Some(on(2, 10).as_str())), "{lang} {phone}: {v}");
        // Sent again, it is the same one.
        assert_eq!(propose(&s, &on(2, 10), YES()).await["status"], "booked", "{lang}");
        let all = s.book.outcomes();
        assert_eq!((all.len(), all[0].event_id.as_str(), all[0].unheard), (1, "", true), "{lang}");
        // Another caller, on another phone or not, gets other times.
        let other = w.call_with(&settings("direct"), OTHER).await;
        let v = check(&other, json!({ "start": on(2, 10) })).await;
        assert_eq!((&v["free"], &v["reason"]), (&json!(false), &json!("not_available")), "{lang}: {v}");
        assert_eq!(starts(&v["alternatives"]), vec![on(2, 9), on(2, 11), on(3, 10)], "{lang}");
        let task = w.tasks_of(&s, CALLER).await.remove(0);
        s.book.close();
        assert_eq!(task.status, TaskStatus::Fulfilled, "{lang}");
        let a = task.appointment.unwrap();
        for text in [summary_line(&a, ""), todo_line(Some(&a), &[]).unwrap()] {
            assert!(text.contains(texts().ap_booked.as_str()), "{lang}: {text}");
            no_calendar_words(&text);
        }
        let told = crate::summary::add_booking_results("", &s.book.results(&[]));
        assert!(!told.contains("行事曆") && !told.contains("in the calendar"), "{lang}: {told}");
        nothing_asked(&w);
    }
}

#[tokio::test]
async fn the_three_ways_to_accept_go_by_the_computer() {
    for (accept, contact, booked) in [("hold", true, false), ("direct", false, true), ("direct_contacts", false, false), ("direct_contacts", true, true)] {
        let w = here("old").await;
        let mut s = w.call(accept).await;
        s.calendar.as_mut().unwrap().is_contact = if contact { |_, _| true } else { |_, _| false };
        let v = agree_in(&s, &on(2, 10), "Sí, perfecto").await;
        let status = if booked { "booked" } else { "pending_owner_confirmation" };
        assert_eq!(v["status"], status, "{accept} {contact}: {v}");
        assert_eq!((v["held"] == true, taken(&w.store)), (!booked, vec![on(2, 10)]), "{accept} {contact}: {v}");
        let a = s.book.outcome().unwrap();
        assert_eq!((a.status.as_str(), a.hold_until.is_empty()), (if booked { BOOKED } else { PENDING }, booked), "{accept}");
        nothing_asked(&w);
    }
}

/// Both were told that it is free and both say yes, at the same moment.
#[tokio::test]
async fn two_phones_never_get_the_same_time() {
    // The other time begins within the minutes kept free after the first.
    for (buffer, second) in [(0, on(2, 10)), (30, on(2, 11)), (30, on(2, 10).replace("T10:00", "T10:30"))] {
        let w = here("rw").await;
        let mut rt = settings("direct");
        rt.appointment_buffer_minutes = buffer;
        let a = w.call_with(&rt, CALLER).await;
        let mut b = ApptSession::for_call(&rt, OTHER).unwrap();
        b.set_line(Some("jp".into()), Some(2));
        let link = CalendarLink { phone: calendar_of(&w.store, &w.reg, "another-phone").await, port: w.reg.clone(), store: w.store.clone(), calls: w.calls(), http: Client::new() };
        b.use_calendar(&rt, "another-phone", &link);
        assert_eq!(check(&a, json!({ "start": on(2, 10) })).await["free"], true);
        assert_eq!(check(&b, json!({ "start": second })).await["free"], true);
        says(&a, "Ja, passt");
        says(&b, "はい、お願いします");
        let first = on(2, 10);
        let (one, two) = tokio::join!(propose(&a, &first, YES()), propose(&b, &second, YES()));
        let booked = [&one, &two].iter().filter(|v| v["status"] == "booked").count();
        let lost = if one["status"] == "booked" { &two } else { &one };
        assert_eq!((booked, lost["error"].as_str()), (1, Some("not_available")), "{buffer}: {one} {two}");
        assert!(!starts(&lost["alternatives"]).is_empty(), "other times at once: {lost}");
        assert_eq!(taken(&w.store).len(), 1);
        nothing_asked(&w);
    }
}

#[tokio::test]
async fn what_is_not_saved_is_never_said_to_be_booked() {
    let w = here("rw").await;
    let s = w.call("direct").await;
    {
        let _no = on_calls_blocked(&w);
        let v = agree_in(&s, &on(2, 10), "Oui, d'accord").await;
        assert_eq!((v["status"].as_str(), &v["held"]), (Some("pending_owner_confirmation"), &json!(true)), "{v}");
        assert!(v["tell_caller"].as_str().unwrap().contains("never say it is booked"), "{v}");
    }
    let a = s.book.outcome().unwrap();
    assert_eq!((a.status.as_str(), a.time_unconfirmed), (PENDING, false), "it is the owner's to accept");
    // Booked, and the new time is not saved: it stays at the old one.
    let s = w.call_with(&settings("direct"), OTHER).await;
    assert_eq!(agree_in(&s, &on(3, 10), "Yes, please").await["status"], "booked");
    {
        let _no = on_calls_blocked(&w);
        let v = agree_in(&s, &on(3, 13), "Yes, please").await;
        assert_eq!((v["status"].as_str(), v["unchanged"].as_str()), (Some("pending_owner_confirmation"), Some(on(3, 10).as_str())), "{v}");
    }
    assert_eq!(s.book.outcomes()[0].start, on(3, 10));
    // It works again: moved, and the old time is free.
    assert_eq!(agree_in(&s, &on(3, 14), "Yes, please").await["status"], "booked");
    assert_eq!(taken(&w.store), vec![on(2, 10), on(3, 14)]);
}

#[tokio::test]
async fn a_change_that_is_not_saved_did_not_happen() {
    let w = here("rw").await;
    let (rt, calls) = (settings("direct"), w.calls());
    let o = w.owner(&rt, &calls);
    let id = w.had("direct", &on(2, 10), "Alex").await.id;
    let s = w.call_again("direct").await;
    let was = w.store.get(&id).await.unwrap();
    {
        let _no = task_blocked(&w, &id);
        assert!(o.move_to(&id, &on(2, 12), Some(Reply::None), false).await.is_err());
        assert!(o.cancel(&id, "owner", Some(Reply::None)).await.is_err());
        assert_eq!((w.store.get(&id).await.unwrap(), taken(&w.store)), (was.clone(), vec![on(2, 10)]));
        let v = shift(&s, &on(2, 10), &on(2, 13)).await;
        assert!(v["status"] != "moved" && v["unchanged"] == json!(on(2, 10)), "{v}");
        let v = manage(&s, "cancel", json!({ "date": on(2, 10)[..10] })).await;
        exchange(&s);
        let v = if v["status"] == "confirm_first" { manage(&s, "cancel", json!({ "date": on(2, 10)[..10], "confirmed_by_caller": true })).await } else { v };
        assert_ne!(v["status"], "cancelled", "{v}");
        assert_eq!(w.appt(&id).await.start, on(2, 10));
    }
    // The time they wanted instead waits for the owner: not here any more.
    s.book.discard();
    // The end of a call cannot be written: its time stays taken, and it gets its task once
    // that works again.
    let blocked = Blocked::new(w.root.join("tasks").join("index.json.tmp"));
    let other = w.call_with(&settings("direct"), OTHER).await;
    assert_eq!(agree_in(&other, &on(4, 10), "네, 좋아요").await["status"], "booked");
    assert!(w.tasks_of(&other, OTHER).await.is_empty());
    other.book.close();
    drop(other);
    assert!(tasks_left_by_calls(&w.store, &calls).await.is_empty());
    assert_eq!((w.store.list(0).await.len(), taken(&w.store)), (1, vec![on(2, 10), on(4, 10)]));
    drop(blocked);
    assert_eq!(tasks_left_by_calls(&w.store, &calls).await.len(), 1);
    assert_eq!((w.store.list(0).await.len(), taken(&w.store)), (2, vec![on(2, 10), on(4, 10)]));
}

#[tokio::test]
async fn a_stop_in_the_middle_of_a_call_loses_nothing() {
    for (accept, status) in [("direct", BOOKED), ("hold", PENDING)] {
        let w = here("rw").await;
        let calls = w.calls();
        let call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        let s = w.call(accept).await;
        s.book.on_record(&call.id);
        agree_in(&s, &on(2, 10), "Sim, pode marcar").await;
        // Only kept until they say yes: nobody was promised that one.
        propose(&s, &on(3, 10), json!({ "replaces_previous": false, "title": "Lunch" })).await;
        // The computer goes down: no end of the call, nothing let go.
        let (store, reg) = restarted(&w);
        assert_eq!(taken(&store), vec![on(2, 10)], "{accept}: nobody else's from the start");
        let calls_now = w.calls();
        assert!(tasks_left_by_calls(&store, &calls_now).await.is_empty(), "told of with the call that was cut off");
        let tasks = store.list(0).await;
        let a = tasks[0].appointment.clone().unwrap();
        assert_eq!((tasks.len(), a.status.as_str(), a.start.clone(), tasks[0].call_id.as_str()), (1, status, on(2, 10), call.id.as_str()), "{accept}");
        assert_eq!((tasks[0].caller_id.as_str(), a.sim_country.as_deref()), (CALLER, Some("tw")));
        let record = calls_now.get(&call.id).await.unwrap();
        assert!(record.appointment.as_ref().is_some_and(|r| r.same_as(&a)), "its end is seen to with it");
        assert_eq!(tasks_at_end(&store, &record, &record.appointment.clone().unwrap()).await.len(), 1, "and gives it no second task");
        assert_eq!(store.list(0).await.len(), 1);
        // Once more: nothing is made twice, and nothing is left to be made.
        let (again, _) = restarted(&w);
        assert!(tasks_left_by_calls(&again, &calls_now).await.is_empty() && again.list(0).await.len() == 1);
        assert!(!w.root.join("config").join(".booking_calls.json").exists());
        // The caller rings back: they are known, and the time is theirs.
        let mut back = here("old").await;
        (back.store, back.reg) = (store, reg);
        let s = back.call_again("direct").await;
        assert!(s.changes_bookings(), "{accept}");
        let v = manage(&s, "find", json!({})).await;
        assert_eq!((&v["match"], v["start"].as_str()), (&json!(true), Some(on(2, 10).as_str())), "{v}");
    }
}

/// The session is gone and nobody saw to the end of its call.
#[tokio::test]
async fn a_booking_outlives_a_call_without_an_end() {
    let w = here("rw").await;
    let s = w.call("direct").await;
    agree_in(&s, &on(2, 10), "Yes, please").await;
    assert!(tasks_left_by_calls(&w.store, &w.calls()).await.is_empty(), "the call goes on");
    drop(s);
    assert_eq!(taken(&w.store), vec![on(2, 10)]);
    let left = tasks_left_by_calls(&w.store, &w.calls()).await;
    assert_eq!((left.len(), left[0].appointment.as_ref().unwrap().status.as_str()), (1, BOOKED));
    // One that was taken off, or set by a scam call, leaves nothing.
    let s = w.call_with(&settings("direct"), OTHER).await;
    agree_in(&s, &on(3, 10), "Yes, please").await;
    exchange(&s);
    assert_eq!(propose(&s, &on(3, 10), json!({ "withdraw": true })).await["status"], "withdrawn");
    agree_in(&s, &on(3, 12), "Yes, please").await;
    s.book.discard();
    let voided = s.book.close().1;
    let gone = deleted_with_call(voided, &[], true);
    assert_eq!(gone.len(), 1);
    let line = sales_void_line(&gone[0]);
    no_calendar_words(&line);
    assert!(line.contains(&gone[0].when(locale::notify_lang())), "{line}");
    assert!(void_events(&w.reg, PHONE, &gone).await.is_empty(), "there is nothing for the owner to delete");
    drop(s);
    assert!(tasks_left_by_calls(&w.store, &w.calls()).await.is_empty());
    assert_eq!(taken(&w.store), vec![on(2, 10)]);
    nothing_asked(&w);
}

/// With no phone connected at all, but for what goes out through one.
#[tokio::test]
async fn the_owner_changes_everything_without_a_phone() {
    let w = here("old").await;
    let (rt, calls) = (settings("hold"), w.calls());
    let o = w.owner(&rt, &calls);
    let quiet = || Some(Reply::None);
    let waits = w.after("hold", &on(2, 10)).await.id;
    let second = w.after("hold", &on(2, 13)).await.id;
    w.unplug().await;
    let of = |b: &Value| (b["state"].as_str().unwrap_or_default().to_string(), b["can"].clone());
    let (state, can) = of(&o.booking(&waits).await);
    assert_eq!((state.as_str(), &can["accept"], &can["decline"], &can["write_calendar"], &can["open_calendar"]), ("pending", &json!(true), &json!(true), &json!(false), &json!(false)));
    let change = o.decide(&waits, true, quiet(), None).await.unwrap();
    assert_eq!(change.2, Decision::Settled, "{}", change.1);
    no_calendar_words(&change.1);
    let b = o.booking(&waits).await;
    assert_eq!((of(&b).0.as_str(), b["write_error"].as_str(), b["event_id"].as_str(), b["hold_until"].as_str()), ("confirmed", Some(""), Some(""), Some("")), "{b}");
    assert_eq!((&b["can"]["cancel"], &b["can"]["move"], &b["can"]["write_calendar"]), (&json!(true), &json!(true), &json!(false)));
    assert_eq!(o.write_calendar(&waits, false).await.unwrap().unwrap_err(), Refusal::AlreadyDecided);
    // Onto another's time: only when the owner means it.
    assert_eq!(o.move_to(&waits, &on(2, 13), quiet(), false).await.unwrap().unwrap_err(), Refusal::Conflict);
    assert!(o.move_to(&waits, &on(2, 13), quiet(), true).await.unwrap().is_ok());
    assert_eq!(o.decide(&second, true, quiet(), Some(false)).await.unwrap().2, Decision::Refused(Refusal::Conflict));
    let moved = o.move_to(&waits, &on(2, 9), quiet(), false).await.unwrap().unwrap();
    no_calendar_words(&moved.text);
    assert_eq!(taken(&w.store), vec![on(2, 9), on(2, 13)]);
    let off = o.cancel(&waits, "owner", quiet()).await.unwrap().unwrap();
    no_calendar_words(&off.text);
    assert_eq!((taken(&w.store), of(&o.booking(&waits).await).0.as_str()), (vec![on(2, 13)], "cancelled"));
    let back = o.restore(&waits, quiet(), false).await.unwrap().unwrap();
    no_calendar_words(&back.text);
    assert_eq!((taken(&w.store), of(&o.booking(&waits).await).0.as_str()), (vec![on(2, 9), on(2, 13)], "confirmed"));
    assert_eq!(o.decide(&second, false, quiet(), None).await.unwrap().2, Decision::Settled);
    // One that was booked on the call is that again.
    let booked = w.after("direct", &on(3, 10)).await.id;
    assert!(o.cancel(&booked, "owner", quiet()).await.unwrap().is_ok() && o.restore(&booked, quiet(), false).await.unwrap().is_ok());
    assert_eq!(of(&o.booking(&booked).await).0, "booked");
    // The list: this calendar is always there, and what is free leaves the bookings out.
    let list = o.bookings().await;
    assert_eq!((list["calendar"].as_str(), list["bookings"].as_array().unwrap().len()), (Some("ok"), 3), "{list}");
    let free: Vec<&str> = list["next_free"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert!(free.len() == 3 && !free.contains(&on(2, 9).as_str()), "{list}");
    // Nor without any registry of phones.
    assert_eq!(Owner { control: None, ..o }.bookings().await["calendar"], "ok");
    let mut off = rt.clone();
    off.appointment_calendar = false;
    assert_eq!(w.owner(&off, &calls).bookings().await["calendar"], "off");
    // A text is what needs a phone.
    let rt = w.texting("hold").await;
    let done = w.owner(&rt, &calls).cancel(&booked, "owner", Some(Reply::Sms)).await.unwrap().unwrap();
    assert_eq!(done.task.appointment.unwrap().sms, "offline", "{}", done.text);
    nothing_asked(&w);
}

#[tokio::test]
async fn a_free_time_is_the_next_one_that_no_booking_takes() {
    let w = here("old").await;
    let (rt, calls) = (settings("direct"), w.calls());
    let first = w.owner(&rt, &calls).bookings().await["next_free"][0].as_str().unwrap().to_string();
    w.after("direct", &first).await;
    let then = w.owner(&rt, &calls).bookings().await["next_free"][0].as_str().unwrap().to_string();
    assert!(parse_local(&then).unwrap() >= parse_local(&first).unwrap() + Span::hours(1), "{first} {then}");
}

/// A caller rings again, perhaps on another phone, and changes what they have.
#[tokio::test]
async fn callers_change_and_cancel_what_they_have() {
    for shop in [true, false] {
        let w = here("old").await;
        let id = w.had("direct", &on(2, 10), "Alex").await.id;
        let mut rt = settings("direct");
        (rt.appointment_caller_changes, rt.shop_mode) = (true, shop);
        let mut s = ApptSession::for_call(&rt, CALLER).unwrap();
        s.set_line(Some("tw".into()), Some(1));
        let link = CalendarLink { phone: calendar_of(&w.store, &w.reg, "second-phone").await, port: w.reg.clone(), store: w.store.clone(), calls: w.calls(), http: Client::new() };
        s.use_calendar(&rt, "second-phone", &link);
        assert!(s.changes_bookings());
        // Another's time is no more theirs than a stranger's.
        w.after("direct", &on(2, 12)).await;
        let v = manage(&s, "reschedule", json!({ "date": on(2, 10)[..10], "new_start": on(2, 12) })).await;
        assert_eq!((v["error"].as_str(), v["unchanged"].as_str()), (Some("not_available"), Some(on(2, 10).as_str())), "{v}");
        let v = shift(&s, &on(2, 10), &on(2, 13)).await;
        assert_eq!((v["status"].as_str(), v["start"].as_str()), (Some("moved"), Some(on(2, 13).as_str())), "shop={shop}: {v}");
        assert_eq!(taken(&w.store), vec![on(2, 12), on(2, 13)]);
        let a = w.appt(&id).await;
        assert_eq!((a.status.as_str(), a.hold_until.as_str(), a.write_error.as_str(), a.event_id.as_str()), (BOOKED, "", "", ""));
        exchange(&s);
        let day = json!({ "date": on(2, 13)[..10], "time": "13:00" });
        assert_eq!(manage(&s, "cancel", day.clone()).await["status"], "confirm_first");
        exchange(&s);
        let mut yes = day.clone();
        yes["confirmed_by_caller"] = json!(true);
        let v = manage(&s, "cancel", yes).await;
        assert_eq!(v["status"], "cancelled", "shop={shop}: {v}");
        assert_eq!((w.appt(&id).await.cancelled.as_str(), taken(&w.store)), ("caller", vec![on(2, 12)]));
        for (_, _, body) in CHANGE_NOTICES.lock().unwrap().iter().filter(|(tag, ..)| *tag == s.tag) {
            no_calendar_words(body);
        }
        nothing_asked(&w);
    }
}

/// The minutes kept free count for a caller's change too.
#[tokio::test]
async fn a_move_keeps_its_distance() {
    let w = here("old").await;
    let mut rt = settings("direct");
    (rt.appointment_buffer_minutes, rt.appointment_caller_changes) = (30, true);
    w.had("direct", &on(2, 10), "Alex").await;
    w.after("direct", &on(2, 13)).await;
    let s = w.call_with(&rt, CALLER).await;
    let v = manage(&s, "reschedule", json!({ "date": on(2, 10)[..10], "new_start": on(2, 12) })).await;
    assert_eq!(v["error"], "not_available", "{v}");
    // The owner may, without pressing twice: that is only the callers' rule.
    let calls = w.calls();
    let id = w.store.list(0).await.iter().find(|t| t.caller_id == CALLER).unwrap().id.clone();
    assert!(w.owner(&rt, &calls).move_to(&id, &on(2, 12), Some(Reply::None), false).await.unwrap().is_ok());
}

/// Asked after the deadline it is the owner's to decide, and nothing changes by itself.
#[tokio::test]
async fn the_deadline_holds_here_too() {
    let w = here("old").await;
    let id = w.had("direct", &on(2, 10), "Alex").await.id;
    w.store.made_ago(&id, 60).await;
    let mut rt = settings("direct");
    (rt.appointment_caller_changes, rt.appointment_cancel_notice_minutes) = (true, 4 * 24 * 60);
    let s = w.call_with(&rt, CALLER).await;
    let v = manage(&s, "cancel", json!({ "date": on(2, 10)[..10] })).await;
    assert_eq!((v["status"].as_str(), &v["cancelled"]), (Some("owner_decides"), &json!(false)), "{v}");
    let a = w.appt(&id).await;
    assert_eq!((a.status.as_str(), a.cancel_why.as_str()), (BOOKED, "late"));
    let v = shift(&s, &on(2, 10), &on(2, 13)).await;
    assert_ne!(v["status"], "moved", "{v}");
    assert_eq!(w.appt(&id).await.start, on(2, 10));
}

/// "Yes, bye", and the line is dead before the AI could set it.
#[tokio::test]
async fn a_yes_said_while_hanging_up_is_booked() {
    let w = here("gone").await;
    w.unplug().await;
    let s = w.call("direct").await;
    let transcript = Arc::new(StdMutex::new(String::new()));
    s.book.follow(transcript.clone());
    assert_eq!(check(&s, json!({ "start": on(2, 10) })).await["free"], true);
    transcript.lock().unwrap().push_str(&format!("接聽：{} is free. Shall I book it?\n對方：Yes, please. Bye!\n", say_stamp(&on(2, 10), Lang::En)));
    says(&s, "Yes, please. Bye!");
    s.book.finish_agreed().await;
    let a = s.book.outcome().unwrap();
    assert_eq!((a.status.as_str(), a.left_to_do.is_empty()), (BOOKED, true), "{a:?}");
}

#[tokio::test]
async fn time_off_takes_bookings_off_without_a_phone() {
    let w = here("old").await;
    let (rt, calls) = (w.texting("direct").await, w.calls());
    let o = w.owner(&rt, &calls);
    let id = w.after("direct", &on(2, 10)).await.id;
    let kept = w.after("direct", &on(5, 10)).await.id;
    w.unplug().await;
    w.closed_on(2, 3, vec![id.clone()]);
    let noon = chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap();
    crate::closures::run_at(&o, &Client::new(), noon).await;
    let a = w.appt(&id).await;
    assert_eq!((a.status.as_str(), a.cancelled.as_str(), taken(&w.store)), (DECLINED, "owner", vec![on(5, 10)]));
    assert!(w.texts().is_empty());
    // The phone is back: the caller hears of it, once.
    w.reg.register_client(PHONE.to_string(), w.phone.sink.clone()).await;
    w.reg.set_supports_sms(PHONE, true).await;
    for _ in 0..2 {
        crate::closures::run_at(&o, &Client::new(), noon).await;
    }
    assert_eq!(w.texts().len(), 1);
    assert_eq!(w.appt(&kept).await.status, BOOKED);
    // The day off refuses callers, and is still off after a restart.
    let v = check(&w.call("direct").await, json!({ "start": on(2, 10) })).await;
    assert_eq!(v["free"], false, "{v}");
    nothing_asked(&w);
}

/// Turned on after "ask me first", or with records of an older version: what was accepted
/// keeps its time, what nobody has decided does not.
#[tokio::test]
async fn what_was_accepted_before_keeps_its_time() {
    let w = world("old").await;
    let mut ask = settings("hold");
    ask.appointment_calendar = false;
    let calls = w.calls();
    for (i, (hour, decide)) in [(9, Some(true)), (11, Some(false)), (13, None)].into_iter().enumerate() {
        let caller = format!("09340000{i:02}");
        let s = w.call_with(&ask, &caller).await;
        assert!(!s.looks_at_calendar());
        agree(&s, &on(2, hour)).await;
        let id = w.tasks_of(&s, &caller).await.remove(0).id;
        if let Some(yes) = decide {
            assert_eq!(w.owner(&ask, &calls).decide(&id, yes, Some(Reply::None), None).await.unwrap().2, Decision::Settled);
        }
    }
    // An older version's: no mark, no zone.
    let id = w.store.list(0).await.iter().find(|t| t.appointment.as_ref().unwrap().status == CONFIRMED).unwrap().id.clone();
    let mut a = w.appt(&id).await;
    (a.tag, a.zone, a.utc_offset) = (String::new(), String::new(), None);
    w.store.patch(&id, TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
    let (store, reg) = restarted(&w);
    assert_eq!(taken(&store), vec![on(2, 9)]);
    let mut w = here("old").await;
    (w.store, w.reg) = (store, reg);
    let s = w.call("direct").await;
    for (hour, free) in [(9, false), (11, true), (13, true)] {
        assert_eq!(check(&s, json!({ "start": on(2, hour) })).await["free"], free, "{hour}");
    }
    let b = w.owner(&settings("direct"), &calls).booking(&id).await;
    assert_eq!((b["state"].as_str(), &b["can"]["write_calendar"], &b["can"]["move"]), (Some("confirmed"), &json!(false), &json!(true)), "{b}");
}

/// A backup of Bageo on a phone: its events stay in that phone, and nobody asks for them.
#[tokio::test]
async fn bookings_from_a_phone_go_on_here() {
    let phone = world("rw").await;
    let task = phone.after("direct", &on(2, 10)).await;
    assert_eq!(task.appointment.as_ref().unwrap().event_id, "dev:1");
    let w = here("rw").await;
    w.store.merge(vec![task.clone()]).await.unwrap();
    let (rt, calls) = (settings("direct"), w.calls());
    let o = w.owner(&rt, &calls);
    let b = o.booking(&task.id).await;
    assert_eq!((b["state"].as_str(), &b["in_calendar"], b["event_id"].as_str()), (Some("booked"), &json!(false), Some("")), "{b}");
    assert_eq!((&b["can"]["open_calendar"], &b["can"]["write_calendar"]), (&json!(false), &json!(false)));
    assert_eq!(check(&w.call("direct").await, json!({ "start": on(2, 10) })).await["free"], false);
    let list = o.bookings().await;
    assert_eq!((list["calendar"].as_str(), list["bookings"][0]["state"].as_str()), (Some("ok"), Some("booked")), "{list}");
    assert!(o.move_to(&task.id, &on(2, 12), Some(Reply::None), false).await.unwrap().is_ok());
    let off = o.cancel(&task.id, "owner", Some(Reply::None)).await.unwrap().unwrap();
    no_calendar_words(&off.text);
    assert!(taken(&w.store).is_empty());
    nothing_asked(&w);
}

/// On the phone itself nothing of this holds.
#[tokio::test]
async fn on_the_phone_its_own_calendar_is_asked_as_ever() {
    let w = world("rw").await;
    keep_calendar_here(&w.store, &w.reg, false);
    let s = w.call("direct").await;
    assert_eq!(agree_in(&s, &on(2, 10), "はい、お願いします").await["status"], "booked");
    assert_eq!((w.events(), s.book.outcomes()[0].event_id.as_str()), (vec![on(2, 10)], "dev:1"));
    assert!(!w.root.join("config").join(".booking_calls.json").exists());
    w.unplug().await;
    assert!(!w.call("direct").await.looks_at_calendar());
    let (rt, calls) = (settings("direct"), w.calls());
    assert_eq!(w.owner(&rt, &calls).bookings().await["calendar"], "offline");
}

// ---- What the owner puts in themselves ([`crate::own_events`])

/// The owner's own event over these times.
async fn own(w: &World, title: &str, start: &str, end: &str, all_day: bool) -> crate::own_events::OwnEvent {
    let (rt, calls) = (settings("direct"), w.calls());
    let event = crate::own_events::OwnEvent { id: String::new(), title: title.into(), start: start.into(), end: end.into(), all_day };
    match w.owner(&rt, &calls).put_own(event, false).await.unwrap() {
        OwnPut::Kept(event) => event,
        OwnPut::Conflict(with) => panic!("{with:?}"),
        OwnPut::Bad(bad) => panic!("{bad:?}"),
    }
}

/// Nobody books over them, to the minute, with the minutes kept free around a booking.
#[tokio::test]
async fn own_events_are_not_booked_over() {
    let half = |t: String| t.replace(":00", ":30");
    for (name, start, end, all_day, buffer, free, not) in [
        ("an hour", on(2, 11), on(2, 12), false, 0, vec![on(2, 10), on(2, 12)], vec![half(on(2, 10)), on(2, 11), half(on(2, 11))]),
        ("with minutes around", on(2, 11), on(2, 12), false, 30, vec![half(on(2, 9)), half(on(2, 12))], vec![on(2, 10), on(2, 11), on(2, 12)]),
        ("over a night", on(2, 14), on(3, 10), false, 0, vec![on(2, 13), on(3, 10)], vec![on(2, 14), on(3, 9)]),
        ("over a night, minutes around", on(2, 14), on(3, 10), false, 15, vec![on(3, 11)], vec![on(2, 13), on(2, 14), on(3, 9), on(3, 10)]),
        ("a day", on(2, 0), on(3, 0), true, 0, vec![on(3, 9), on(1, 14)], vec![on(2, 9), on(2, 12), on(2, 14)]),
        ("days", on(2, 0), on(5, 0), true, 0, vec![on(5, 9)], vec![on(2, 9), on(3, 12), on(4, 14)]),
    ] {
        let w = here("rw").await;
        own(&w, "Zahnarzt", &start, &end, all_day).await;
        let mut rt = settings("direct");
        (rt.appointment_buffer_minutes, rt.appointment_min_notice_minutes) = (buffer, 30);
        for (at, is_free) in free.iter().map(|t| (t, true)).chain(not.iter().map(|t| (t, false))) {
            let s = w.call_with(&rt, CALLER).await;
            let v = check(&s, json!({ "start": at })).await;
            assert_eq!((v["free"] == true, v["reason"] == "not_available"), (is_free, !is_free), "{name} {at}: {v}");
            let v = propose(&s, at, json!({})).await;
            assert_eq!((v["held"] == true, v["error"] == "not_available"), (is_free, !is_free), "{name} {at}: {v}");
        }
        nothing_asked(&w);
    }
}

/// The title is nobody's but the owner's. In a process of its own: other tests at the same
/// time would switch lines of the log off.
#[tokio::test]
async fn own_events_never_give_their_title_away() {
    use std::io::Write;
    const CHILD: &str = "BAGEO_OWN_EVENTS_LOG_TEST";
    if std::env::var(CHILD).is_err() {
        let test = format!("{}::own_events_never_give_their_title_away", module_path!().split_once("::").unwrap().1);
        let child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", &test, "--nocapture"]).env(CHILD, "1").output().unwrap();
        let out = String::from_utf8_lossy(&child.stdout);
        assert!(child.status.success() && out.contains("1 passed"), "{out}\n{}", String::from_utf8_lossy(&child.stderr));
        return;
    }
    #[derive(Clone, Default)]
    struct Log(Arc<StdMutex<Vec<u8>>>);
    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    const TITLES: [&str; 4] = ["看牙醫XQ", "歯医者さんXQ", "Entrevista secretaXQ", "Scheidungsanwalt XQ"];
    let log = Log::default();
    let writer = log.clone();
    let _logged = tracing::subscriber::set_default(tracing_subscriber::fmt().with_max_level(tracing::Level::TRACE).with_ansi(false).with_writer(move || writer.clone()).finish());
    let mut out = String::new();
    for (i, title) in TITLES.into_iter().enumerate() {
        let w = here("rw").await;
        own(&w, title, &on(2, 10), &on(2, 12), false).await;
        let mut rt = settings(["direct", "hold"][i % 2]);
        (rt.appointment_caller_changes, rt.shop_mode) = (true, i < 2);
        w.had("direct", &on(3, 10), "Alex").await;
        let s = w.call_with(&rt, CALLER).await;
        let mut said = vec![s.opening(s.now()), s.declarations(true, true).to_string(), rt.gemini_system_prompt_for_call_with(None, true)];
        for args in [json!({ "start": on(2, 10) }), json!({ "date": on(2, 10)[..10] }), json!({ "start": on(2, 13) })] {
            said.push(check(&s, args).await.to_string());
        }
        said.push(propose(&s, &on(2, 11), json!({ "moves_earlier": false })).await.to_string());
        said.push(manage(&s, "reschedule", json!({ "date": on(3, 10)[..10], "new_start": on(2, 11) })).await.to_string());
        // What the owner reads of a booking put on it, and what goes to the summary.
        let id = w.store.list(0).await[0].id.clone();
        let calls = w.calls();
        let o = w.owner(&rt, &calls);
        assert_eq!(o.move_to(&id, &on(2, 11), Some(Reply::None), false).await.unwrap().unwrap_err(), Refusal::Conflict);
        said.push(refusal_text(Refusal::Conflict, None));
        said.push(o.move_to(&id, &on(2, 11), Some(Reply::None), true).await.unwrap().unwrap().text);
        said.push(o.bookings().await.to_string());
        said.push(crate::summary::add_booking_results("", &s.book.results(&[])));
        said.extend(CHANGE_NOTICES.lock().unwrap().iter().filter(|(tag, ..)| *tag == s.tag).map(|(_, t, b)| format!("{t} {b}")));
        out.push_str(&said.join("\n"));
    }
    out.push_str(&NOTICED.lock().unwrap().join("\n"));
    out.push_str(&BOOKED_NOTICES.lock().unwrap().iter().map(|(_, b)| b.clone()).collect::<String>());
    assert!(!out.contains("XQ"), "{}", out.lines().find(|l| l.contains("XQ")).unwrap());
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("appointment moved"), "the log was read: {}", log.len());
    assert!(!log.contains("XQ"));
}

/// Put in between "it is free" and the caller's yes: not booked, and other times at once.
#[tokio::test]
async fn own_events_put_in_at_the_last_moment_still_count() {
    for (lang, yes) in [("ja", "はい、お願いします"), ("es", "Sí, perfecto"), ("en", "Yes, please"), ("zh-TW", "好，可以")] {
        let w = here("rw").await;
        let s = w.call("direct").await;
        // Told free only; the hold of a proposal would be a conflict for the owner.
        assert_eq!(check(&s, json!({ "start": on(2, 10) })).await["free"], true);
        says(&s, yes);
        own(&w, "", &on(2, 10), &on(2, 11), false).await;
        let v = propose(&s, &on(2, 10), YES()).await;
        assert_eq!((v["error"].as_str(), starts(&v["alternatives"]).contains(&on(2, 10))), (Some("not_available"), false), "{lang}: {v}");
        assert!(s.book.outcomes().is_empty());
        // The same for a move of what they have.
        w.had("direct", &on(3, 10), "Alex").await;
        let s = w.call_again("direct").await;
        let to = |yes: bool| json!({ "date": on(3, 10)[..10], "new_start": on(3, 13), "confirmed_by_caller": yes });
        assert_eq!(manage(&s, "reschedule", to(false)).await["ask_first"], true);
        says(&s, yes);
        let (rt, calls) = (settings("direct"), w.calls());
        let event = crate::own_events::OwnEvent { id: String::new(), title: String::new(), start: on(3, 13), end: on(3, 14), all_day: false };
        // Kept for them by then: only when the owner means it.
        assert!(matches!(w.owner(&rt, &calls).put_own(event.clone(), false).await.unwrap(), OwnPut::Conflict(with) if with.len() == 1));
        assert!(matches!(w.owner(&rt, &calls).put_own(event, true).await.unwrap(), OwnPut::Kept(_)));
        let v = manage(&s, "reschedule", to(true)).await;
        assert_eq!((v["error"].as_str(), v["unchanged"].as_str()), (Some("not_available"), Some(on(3, 10).as_str())), "{lang}: {v}");
    }
}

/// The owner is asked before their own event goes over a booking, and before a booking goes
/// over one; meant so, both stay.
#[tokio::test]
async fn own_events_and_bookings_ask_before_they_overlap() {
    let w = here("old").await;
    let (rt, calls) = (settings("hold"), w.calls());
    let o = w.owner(&rt, &calls);
    let id = w.had("direct", &on(2, 10), "Alex").await.id;
    let waits = w.after("hold", &on(2, 13)).await.id;
    // Set on a call that goes on, in the caller's own words so far.
    let s = w.call_with(&settings("direct"), OTHER).await;
    agree_in(&s, &on(3, 10), "Ja, passt").await;
    let event = |start: String, end: String| crate::own_events::OwnEvent { id: String::new(), title: "Trip".into(), start, end, all_day: false };
    let OwnPut::Conflict(with) = o.put_own(event(on(2, 10), on(4, 0)), false).await.unwrap() else { panic!("a conflict") };
    let who: Vec<(&str, &str)> = with.iter().map(|v| (v["start"].as_str().unwrap(), v["name"].as_str().unwrap())).collect();
    let (ten, one, next) = (on(2, 10), on(2, 13), on(3, 10));
    assert_eq!((who[0], who[1].0, who[2]), ((ten.as_str(), "Alex"), one.as_str(), (next.as_str(), OTHER)), "{with:?}");
    assert!(o.bookings().await["bookings"].as_array().unwrap().len() == 2 && crate::own_events::list(&crate::own_events::path(w.store.root()), local_now()).is_empty());
    // Touching is no overlap.
    let beside = match o.put_own(event(on(2, 11), on(2, 13)), false).await.unwrap() {
        OwnPut::Kept(event) => event,
        _ => panic!("nothing is there"),
    };
    // A booking onto it: the way of any other time that is taken.
    let quiet = || Some(Reply::None);
    assert_eq!(o.move_to(&id, &on(2, 11), quiet(), false).await.unwrap().unwrap_err(), Refusal::Conflict);
    assert!(o.move_to(&id, &on(2, 11), quiet(), true).await.unwrap().is_ok());
    assert!(o.move_to(&id, &on(2, 10), quiet(), false).await.unwrap().is_ok());
    // Accepting and restoring over one as well.
    let OwnPut::Kept(over) = o.put_own(event(on(2, 13), on(2, 14)), true).await.unwrap() else { panic!("it was meant") };
    assert_eq!(w.appt(&waits).await.status, PENDING, "the booking is left as it is");
    assert_eq!(o.decide(&waits, true, quiet(), Some(false)).await.unwrap().2, Decision::Refused(Refusal::Conflict));
    assert_eq!(o.decide(&waits, true, quiet(), Some(true)).await.unwrap().2, Decision::Settled);
    assert!(o.cancel(&waits, "owner", quiet()).await.unwrap().is_ok());
    assert_eq!(o.restore(&waits, quiet(), false).await.unwrap().unwrap_err(), Refusal::Conflict);
    crate::own_events::remove(&crate::own_events::path(w.store.root()), &over.id, local_now()).unwrap().unwrap();
    assert!(o.restore(&waits, quiet(), false).await.unwrap().is_ok());
    // Still there after a restart, and the calendar offers nothing on it.
    let (store, _) = restarted(&w);
    assert!(taken(&store).contains(&beside.start));
    let next = o.bookings().await["next_free"].to_string();
    assert!(!next.contains(&on(2, 11)) && !next.contains(&on(2, 12)), "{next}");
}

/// On the phone the file is not looked at, even when one came along with a backup.
#[tokio::test]
async fn own_events_are_the_computers_alone() {
    let w = world("rw").await;
    own(&w, "Trip", &on(2, 10), &on(2, 11), false).await;
    assert_eq!(check(&w.call("direct").await, json!({ "start": on(2, 10) })).await["free"], true);
}

/// Days and hours are the computer's, whatever country the call comes from; a booking
/// stays at its hour over a change of the clocks, and is where its moment is when the
/// computer is taken to another zone.
#[cfg(not(windows))]
#[tokio::test]
async fn hours_are_the_computers_own() {
    const CHILD_ZONE: &str = "BAGEO_DESK_TEST_ZONE";
    let Ok(zone) = std::env::var(CHILD_ZONE) else {
        let test = format!("{}::hours_are_the_computers_own", module_path!().split_once("::").unwrap().1);
        for zone in ["America/New_York", "Asia/Taipei"] {
            let child = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", &test, "--nocapture"]).env(CHILD_ZONE, zone).env("TZ", zone).output().unwrap();
            let out = String::from_utf8_lossy(&child.stdout);
            assert!(child.status.success() && out.contains("1 passed"), "{zone}\n{out}\n{}", String::from_utf8_lossy(&child.stderr));
        }
        return;
    };
    // The evening of the day before the clocks go back in New York, already the next day in Taipei.
    let (at, tomorrow) = if zone == "Asia/Taipei" { ("2030-11-03T01:30:00Z", "2030-11-04T10:00") } else { ("2030-11-03T01:30:00Z", "2030-11-03T10:00") };
    let w = here("old").await;
    let mut s = ApptSession::for_call(&settings("direct"), "+81312345678").unwrap();
    s.set_line(Some("jp".into()), None);
    let link = CalendarLink { phone: calendar_of(&w.store, &w.reg, PHONE).await, port: w.reg.clone(), store: w.store.clone(), calls: w.calls(), http: Client::new() };
    s.use_calendar(&settings("direct"), PHONE, &link);
    *s.clock.lock().unwrap() = Some(chrono::DateTime::parse_from_rfc3339(at).unwrap().to_utc());
    let v = check(&s, json!({ "date": tomorrow[..10] })).await;
    assert!(starts(&v["openings"]).iter().all(|t| t.starts_with(&tomorrow[..10])), "{zone}: {v}");
    let v = agree_in(&s, tomorrow, "はい、お願いします").await;
    assert_eq!((v["status"].as_str(), v["start"].as_str()), (Some("booked"), Some(tomorrow)), "{zone}: {v}");
    let task = w.tasks_of(&s, "+81312345678").await.remove(0);
    let a = task.appointment.clone().unwrap();
    assert_eq!((a.start.as_str(), a.utc_offset), (tomorrow, Some(if zone == "Asia/Taipei" { 8 * 3600 } else { -5 * 3600 })), "{zone}");
    let (store, _) = restarted(&w);
    assert_eq!(taken(&store), vec![tomorrow.to_string()], "{zone}");
    // Agreed while the computer was in Tokyo.
    let mut abroad = task.clone();
    abroad.id = "abroad".into();
    abroad.appointment = Some(Appointment { start: "2030-12-02T10:00".into(), end: "2030-12-02T11:00".into(), zone: "Asia/Tokyo".into(), utc_offset: Some(9 * 3600), tag: "abroad".into(), ..a });
    store.merge(vec![abroad]).await.unwrap();
    let there = if zone == "Asia/Taipei" { "2030-12-02T09:00" } else { "2030-12-01T20:00" };
    assert!(taken(&store).contains(&there.to_string()), "{zone}: {:?}", taken(&store));
}

// ---- Files that do not read, whole or in part

fn config(w: &World, name: &str) -> std::path::PathBuf {
    let dir = w.root.join("config");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

/// What is in the copies kept beside `name`.
fn copies(w: &World, name: &str) -> Vec<String> {
    let prefix = format!("{name}.unreadable");
    let mut all: Vec<String> = std::fs::read_dir(w.root.join("config"))
        .unwrap()
        .filter_map(|e| {
            let e = e.unwrap();
            e.file_name().to_string_lossy().starts_with(&prefix).then(|| std::fs::read_to_string(e.path()).unwrap())
        })
        .collect();
    all.sort();
    all
}

/// What a caller who says yes to `start` is told, with `appointment_accept` at once.
async fn outcome_of_yes(w: &World, start: &str, number: &str) -> String {
    let s = w.call_with(&settings("direct"), number).await;
    agree_in(&s, start, "Ja, passt").await["status"].as_str().unwrap_or_default().to_string()
}

fn set_on_call(tag: &str, start: &str, status: &str) -> Value {
    let appointment = Appointment { tag: tag.into(), start: start.into(), status: status.into(), ..Default::default() };
    json!({ "call_id": "", "serial": PHONE, "caller_id": CALLER, "appointment": appointment })
}

#[tokio::test]
async fn files_that_do_not_read_hold_bookings_until_the_owner_has_looked() {
    for (name, bad) in [
        ("booking_own.json", "not json".to_string()),
        ("booking_own.json", json!({ "events": [{ "id": "a", "start": "soon", "end": "later" }] }).to_string()),
        (".booking_calls.json", "not json".to_string()),
        (".booking_calls.json", json!([7]).to_string()),
    ] {
        let w = here("old").await;
        std::fs::write(config(&w, name), &bad).unwrap();
        keep_calendar_here(&w.store, &w.reg, true);
        assert_eq!(outcome_of_yes(&w, &on(2, 10), CALLER).await, "pending_owner_confirmation", "{name} {bad}");
        assert_eq!(copies(&w, name), vec![bad.clone()], "{name}");
        // Started again, it is still to be seen to.
        keep_calendar_here(&w.store, &w.reg, true);
        assert_eq!(outcome_of_yes(&w, &on(2, 11), OTHER).await, "pending_owner_confirmation", "{name} {bad}");
        own(&w, "Trip", &on(4, 10), &on(4, 11), false).await;
        keep_calendar_here(&w.store, &w.reg, true);
        assert_eq!(outcome_of_yes(&w, &on(3, 10), "0912000003").await, "booked", "{name} {bad}");
        assert_eq!(copies(&w, name), vec![bad], "{name}");
    }
}

#[tokio::test]
async fn one_time_that_does_not_read_leaves_the_others_taken() {
    let w = here("old").await;
    let good = set_on_call("one", &on(2, 10), BOOKED);
    let far = set_on_call("two", "+262143-12-31T23:30", BOOKED);
    let old = set_on_call("three", "1899-12-31T23:30", BOOKED);
    let first = json!([good, far, old, set_on_call("", &on(2, 13), BOOKED), set_on_call("four", "", BOOKED), 7]).to_string();
    std::fs::write(config(&w, ".booking_calls.json"), &first).unwrap();
    keep_calendar_here(&w.store, &w.reg, true);
    assert_eq!(taken(&w.store), vec![on(2, 10)]);
    assert_eq!(copies(&w, ".booking_calls.json"), vec![first.clone()]);
    // A second one never goes over the first.
    std::fs::write(config(&w, ".booking_calls.json"), "[").unwrap();
    keep_calendar_here(&w.store, &w.reg, true);
    assert_eq!(copies(&w, ".booking_calls.json"), vec!["[".to_string(), first]);
}

/// Not booked, whatever the file says of it: the owner gets it once, however often the
/// program starts.
#[tokio::test]
async fn a_time_nobody_said_yes_to_is_the_owners_to_decide() {
    let w = here("old").await;
    let mut entry = set_on_call("unsure", &on(2, 10), BOOKED);
    entry["appointment"]["time_unconfirmed"] = json!(true);
    std::fs::write(config(&w, ".booking_calls.json"), json!([entry]).to_string()).unwrap();
    for _ in 0..3 {
        let (store, _) = restarted(&w);
        tasks_left_by_calls(&store, &w.calls()).await;
        let tasks = store.list(0).await;
        assert_eq!(tasks.len(), 1);
        assert_eq!((tasks[0].status, tasks[0].appointment.as_ref().unwrap().status.as_str()), (TaskStatus::Pending, PENDING));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_cannot_be_set_aside_is_not_written_over() {
    use std::os::unix::fs::PermissionsExt;
    let w = here("old").await;
    let file = config(&w, ".booking_calls.json");
    std::fs::write(&file, "not json").unwrap();
    let dir = file.parent().unwrap();
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    keep_calendar_here(&w.store, &w.reg, true);
    let status = outcome_of_yes(&w, &on(2, 10), CALLER).await;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(status, "pending_owner_confirmation");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "not json");
    // Writable again: the next write keeps it first.
    assert_eq!(outcome_of_yes(&w, &on(3, 10), OTHER).await, "pending_owner_confirmation");
    assert_eq!(copies(&w, ".booking_calls.json"), vec!["not json".to_string()]);
}