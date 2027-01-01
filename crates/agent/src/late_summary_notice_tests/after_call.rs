// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The end of a call that agreed to an appointment: the program stopped before
//! it was seen to, and a summary that calls it a sales call only later.

use super::*;
use crate::appointments::calendar_calls::{agree_move, agree_with, on, propose, settings, world, World, PHONE};
use crate::appointments::Reply;
use crate::summary_retry::Redo as _;

mod redial;

const CALLER: &str = "0912000001";
const SAID: &str = "接聽：喂，你好\n對方：我想約時間剪頭髮\n接聽：好，幫您記下了\n對方：謝謝，掰掰\n";
const PITCH: &str = "對方：業務\n事情：推銷電話：客戶管理軟體\nAI 回覆：約了時間\n要處理：不用";

/// The call of `s` ends, and nothing of what comes after that is done yet.
async fn ended(state: &AppState, s: &appointments::ApptSession, events: &[&str], started: Option<&str>) -> CallRecord {
    let mut call = state.calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    call.set_appointments(s.book.clone());
    events.iter().for_each(|e| call.push_event(e));
    if let Some(at) = started {
        call.started_at = at.into();
    }
    live_text::started(PHONE, &Arc::new(std::sync::Mutex::new(SAID.to_string())));
    let mut record = state.calls.finalize(call, "ended").await;
    record.tts_bytes = 1;
    record
}

/// The end of the call is seen to on a runtime of its own, up to where the
/// summary is asked for (`url` never answers).
async fn being_read(state: &AppState, s: &appointments::ApptSession, record: &CallRecord, asked: &Arc<std::sync::Mutex<usize>>) -> tokio::runtime::Runtime {
    let before = *asked.lock().unwrap();
    let run = tokio::runtime::Runtime::new().unwrap();
    let (state, record, book) = (state.clone(), record.clone(), s.book.clone());
    run.spawn(async move {
        let said = Arc::new(std::sync::Mutex::new(SAID.to_string()));
        ai_talk_tg_summary_now(&state, &record, said, Some(book), call_snap::for_this_call());
    });
    for _ in 0..200 {
        if *asked.lock().unwrap() > before {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the summary is not asked for");
}

/// A summary service that never answers, and how often it was asked.
async fn silent_service() -> (String, Arc<std::sync::Mutex<usize>>) {
    let asked: Arc<std::sync::Mutex<usize>> = Arc::default();
    let seen = asked.clone();
    let app = axum::Router::new().fallback(move || {
        *seen.lock().unwrap() += 1;
        std::future::pending::<()>()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, asked)
}

/// The program is started anew on the same files.
fn anew(state: &mut AppState, w: &mut World, url: &str) {
    state.settings_store.apply_patch(&json!({ "summary_api_base": url })).unwrap();
    state.http = reqwest::Client::new();
    state.calls = CallStore::new(state.calls.root().to_path_buf(), true, false);
    w.store = TaskStore::new(w.store.root().to_path_buf());
    state.task_store = w.store.clone();
    recover_interrupted_calls(state);
}

/// Until the notes of the call are written, and a moment for what comes after them.
async fn noted(state: &AppState, id: &str) -> Option<calls::CallNotes> {
    for _ in 0..200 {
        if state.calls.load_notes(id).await.is_some() {
            tokio::time::sleep(Duration::from_millis(400)).await;
            return state.calls.load_notes(id).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

/// (start, status) of the appointments that wait or stand.
async fn standing(w: &World) -> Vec<(String, String)> {
    let mut all: Vec<_> = w.store.list(0).await.into_iter().filter_map(|t| t.appointment).filter(|a| a.status != "declined").map(|a| (a.start, a.status)).collect();
    all.sort();
    all
}

fn events(w: &World) -> usize {
    w.cal.lock().unwrap().events.len()
}

async fn told(w: &World) -> Vec<usize> {
    let ids: Vec<String> = w.store.list(0).await.into_iter().map(|t| t.id).collect();
    let noticed = appointments::NOTICED.lock().unwrap();
    ids.iter().map(|id| noticed.iter().filter(|n| *n == id).count()).collect()
}

/// `n` appointments are agreed on, two and three days from now.
async fn agreed(s: &appointments::ApptSession, n: usize) -> Vec<String> {
    let all = [(on(2, 10), "Haircut"), (on(3, 11), "Color")];
    for (start, title) in &all[..n] {
        agree_with(s, start, json!({ "title": title, "replaces_previous": false })).await;
    }
    assert_eq!(s.book.outcomes().len(), n);
    all[..n].iter().map(|(start, _)| start.clone()).collect()
}

/// Stopped right after the hang-up, or while the summary is written: what the
/// caller agreed to is there after the start, the owner is told, and it is the
/// one in the calendar. Started twice more, nothing is added.
#[tokio::test]
async fn a_booking_outlives_a_stop_after_the_hang_up() {
    for (mode, status) in [("hold", "pending"), ("direct", "booked")] {
        for n in [1, 2] {
            for reading in [false, true] {
                let name = format!("{mode} {n} reading={reading}");
                let mut w = world("rw").await;
                let (silent, asked) = silent_service().await;
                let (url, _) = summary_service(vec![Some(WRITTEN.to_string()); 4]).await;
                let (mut state, root) = state_with(&w, &silent);
                let s = w.call(mode).await;
                let starts = agreed(&s, n).await;
                // One they never said yes to is not brought back.
                propose(&s, &on(4, 12), json!({ "title": "Massage", "replaces_previous": false })).await;
                let record = ended(&state, &s, &[], None).await;
                if reading {
                    being_read(&state, &s, &record, &asked).await.shutdown_background();
                }
                drop(s);
                let want: Vec<_> = starts.iter().map(|s| (s.clone(), status.to_string())).collect();
                // Once its end is seen to it has its tasks, before the summary is there.
                assert_eq!(standing(&w).await, if reading { want.clone() } else { vec![] }, "{name}");
                anew(&mut state, &mut w, &url);
                let notes = noted(&state, &record.id).await.unwrap_or_else(|| panic!("{name}: no notes after the start"));
                assert_eq!(standing(&w).await, want, "{name}");
                assert!(notes.summary.contains("對方：Alex"), "{name}: the summary is written after all: {}", notes.summary);
                // The notices go out one after the other, and a slow machine is not done yet.
                for _ in 0..100 {
                    if told(&w).await.iter().filter(|n| **n > 0).count() >= n {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                assert_eq!(told(&w).await, vec![1; n], "{name}");
                let on_phone = if mode == "direct" { n } else { 0 };
                assert_eq!((events(&w), w.cal.lock().unwrap().asked("book")), (on_phone, on_phone), "{name}");
                if mode == "hold" {
                    assert_eq!(w.kept(), starts, "{name}: the times are still kept");
                }
                for _ in 0..2 {
                    anew(&mut state, &mut w, &url);
                    tokio::time::sleep(Duration::from_millis(400)).await;
                    assert_eq!((standing(&w).await, told(&w).await), (want.clone(), vec![1; n]), "{name}: started again");
                }
                // It can be moved and cancelled like any other.
                if mode == "direct" {
                    let rt = state.settings_store.snapshot();
                    let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
                    let id = w.store.list(0).await.into_iter().find(|t| t.appointment.as_ref().is_some_and(|a| a.start == starts[0])).unwrap().id;
                    assert!(owner.move_to(&id, &on(2, 13), Some(Reply::None), false).await.unwrap().is_ok(), "{name}");
                    assert!(w.cal.lock().unwrap().events.iter().any(|e| e.2 == on(2, 13)), "{name}");
                    assert!(owner.cancel(&id, "owner", Some(Reply::None)).await.unwrap().is_ok(), "{name}");
                    assert_eq!(events(&w), n - 1, "{name}");
                }
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }
}

/// Its words are lost, or there is no summary service any more: the booking is
/// there all the same. The time is nobody else's while the summary is written.
#[tokio::test]
async fn without_words_or_a_summary_the_booking_is_kept() {
    for words in [true, false] {
        let mut w = world("rw").await;
        let (silent, _) = silent_service().await;
        let (mut state, root) = state_with(&w, &silent);
        let s = w.call("hold").await;
        let starts = agreed(&s, 1).await;
        let record = ended(&state, &s, &[], None).await;
        drop(s);
        if !words {
            for dir in std::fs::read_dir(state.calls.root().join(".recording")).into_iter().flatten().flatten() {
                let _ = std::fs::remove_file(dir.path().join("transcript.txt"));
            }
        } else {
            anew(&mut state, &mut w, &silent);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert_eq!(w.kept(), starts, "kept before it has a task");
        }
        anew(&mut state, &mut w, "");
        assert!(noted(&state, &record.id).await.is_some(), "words={words}: no notes after the start");
        assert_eq!(standing(&w).await, vec![(starts[0].clone(), "pending".to_string())], "words={words}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Killed while the recording was still being sealed: the record says it was cut
/// off, and what was agreed to is there after the start.
#[tokio::test]
async fn killed_before_the_record_was_closed_the_booking_is_kept() {
    let mut w = world("rw").await;
    let (url, _) = summary_service(vec![Some(WRITTEN.to_string())]).await;
    let (mut state, root) = state_with(&w, &url);
    let s = w.call("direct").await;
    let starts = agreed(&s, 1).await;
    let record = ended(&state, &s, &[], None).await;
    drop(s);
    let path = state.calls.root().join("index.json");
    let mut index: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    index["calls"][0]["status"] = json!("active");
    index["calls"][0].as_object_mut().unwrap().remove("appointment");
    std::fs::write(&path, serde_json::to_vec(&index).unwrap()).unwrap();
    anew(&mut state, &mut w, &url);
    assert!(noted(&state, &record.id).await.is_some(), "no notes after the start");
    assert_eq!((standing(&w).await, events(&w), told(&w).await), (vec![(starts[0].clone(), "booked".to_string())], 1, vec![1]));
    let _ = std::fs::remove_dir_all(root);
}

/// Stopped between the two tasks of a call, or once both were there and the owner
/// had been told of one: neither is made twice, and both are told of.
#[tokio::test]
async fn stopped_among_the_tasks_each_is_there_once() {
    for told_of_one in [false, true] {
        let mut w = world("rw").await;
        let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
        let (mut state, root) = state_with(&w, &url);
        let s = w.call("hold").await;
        let starts = agreed(&s, 2).await;
        let record = ended(&state, &s, &[], None).await;
        drop(s);
        let all = record.appointment.clone().unwrap();
        if told_of_one {
            let made = appointments::tasks_at_end(&w.store, &record, &all).await;
            state.calls.after_call_read(&record.id, &all, vec![made[1].id.clone()]).await;
        } else {
            appointments::tasks_at_end(&w.store, &record, &all.each()[0]).await;
        }
        anew(&mut state, &mut w, &url);
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let want: Vec<_> = starts.iter().map(|s| (s.clone(), "pending".to_string())).collect();
        assert_eq!(standing(&w).await, want, "{told_of_one}");
        assert_eq!(told(&w).await.iter().sum::<usize>(), if told_of_one { 1 } else { 2 }, "{told_of_one}");
        assert_eq!(asked.lock().unwrap().len(), usize::from(!told_of_one), "read once");
        assert!(state.calls.after_calls().await.is_empty(), "{told_of_one}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// It turns out to be a sales or scam call, by its summary or already on the
/// call: nothing is brought back, and what was in the calendar goes.
#[tokio::test]
async fn a_sales_call_is_not_brought_back() {
    for mode in ["hold", "direct"] {
        for events_of_call in [&[][..], &["persona_stall_spam"]] {
            let name = format!("{mode} {events_of_call:?}");
            let mut w = world("rw").await;
            let (url, _) = summary_service(vec![Some(PITCH.to_string()); 2]).await;
            let (mut state, root) = state_with(&w, &url);
            let s = w.call(mode).await;
            agreed(&s, 2).await;
            let record = ended(&state, &s, events_of_call, None).await;
            drop(s);
            anew(&mut state, &mut w, &url);
            assert!(noted(&state, &record.id).await.is_some(), "{name}: no notes after the start");
            assert_eq!((standing(&w).await, w.kept(), events(&w)), (vec![], vec![], 0), "{name}");
            anew(&mut state, &mut w, &url);
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert!(standing(&w).await.is_empty(), "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// What must not come back: one the owner declined or whose task is gone, with a
/// summary, without a summary service and with one that failed; a call an older
/// Bageo left; records of a backup; a call over a day old.
#[tokio::test]
async fn nothing_is_brought_back_twice_or_from_elsewhere() {
    for mode in ["hold", "direct"] {
        for service in ["fine", "none", "failing"] {
            let name = format!("{mode} {service}");
            let mut w = world("rw").await;
            let (url, _) = summary_service(if service == "fine" { vec![Some(WRITTEN.to_string())] } else { vec![] }).await;
            let url = if service == "none" { String::new() } else { url };
            let (mut state, root) = state_with(&w, &url);
            let s = w.call(mode).await;
            agreed(&s, 1).await;
            let record = ended(&state, &s, &[], None).await;
            ai_talk_tg_summary_now(&state, &record, Arc::new(std::sync::Mutex::new(SAID.to_string())), Some(s.book.clone()), call_snap::for_this_call());
            noted(&state, &record.id).await.unwrap();
            for _ in 0..100 {
                if !w.store.list(0).await.is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(s);
            let id = w.store.list(0).await.remove(0).id;
            {
                let rt = state.settings_store.snapshot();
                let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
                assert!(owner.cancel(&id, "owner", Some(Reply::None)).await.unwrap().is_ok(), "{name}");
            }
            anew(&mut state, &mut w, &url);
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert_eq!((standing(&w).await.len(), w.store.list(0).await.len()), (0, 1), "{name}: declined");
            std::fs::remove_dir_all(w.store.root()).unwrap();
            anew(&mut state, &mut w, &url);
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert!(w.store.list(0).await.is_empty(), "{name}: deleted");
            let _ = std::fs::remove_dir_all(root);
        }
        // (an older Bageo, a backup, over a day old)
        for from in ["2.7.6", "backup", "old"] {
            let name = format!("{mode} {from}");
            let mut w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
            let (mut state, root) = state_with(&w, &url);
            let s = w.call(mode).await;
            agreed(&s, 1).await;
            let long_ago = (chrono::Utc::now() - chrono::Duration::days(2)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let record = ended(&state, &s, &[], (from == "old").then_some(long_ago.as_str())).await;
            assert!(record.appointment.is_some(), "{name}");
            drop(s);
            match from {
                "2.7.6" => drop(std::fs::remove_dir_all(state.calls.root().join(".recording"))),
                "backup" => {
                    let records = state.calls.list().await;
                    let other = CallStore::new(root.join("other"), true, false);
                    assert_eq!(other.merge_records(records).await, 1);
                    state.calls = other;
                }
                _ => {}
            }
            for _ in 0..2 {
                anew(&mut state, &mut w, &url);
                tokio::time::sleep(Duration::from_millis(400)).await;
                assert!(w.store.list(0).await.is_empty() && asked.lock().unwrap().is_empty(), "{name}");
            }
            assert_eq!(std::fs::read_dir(state.calls.root().join(".recording")).into_iter().flatten().count(), 0, "{name}: nothing is left behind");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// An update of Bageo itself waits for the end of a call to be seen to.
#[tokio::test]
async fn the_end_of_a_call_still_counts_as_a_call() {
    let w = world("rw").await;
    let (silent, asked) = silent_service().await;
    let (state, root) = state_with(&w, &silent);
    let mut page = crate::calls_http::tests::quick_state(&root.join("page"));
    page.store = state.calls.clone();
    assert!(!calls_http::busy_with_calls(&page).await);
    let s = w.call("hold").await;
    agreed(&s, 1).await;
    let record = ended(&state, &s, &[], None).await;
    let run = being_read(&state, &s, &record, &asked).await;
    assert!(calls_http::busy_with_calls(&page).await, "the summary is still written");
    run.shutdown_background();
    for _ in 0..100 {
        if !calls_http::busy_with_calls(&page).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!calls_http::busy_with_calls(&page).await, "over");
    let _ = std::fs::remove_dir_all(root);
}

/// The program is asked to stop while the summary is written: the booking has its
/// task before it ends. After the start the call is read all the same, and a
/// sales call loses it again.
#[tokio::test]
async fn a_stop_leaves_the_booking_as_a_task() {
    for (mode, status) in [("hold", "pending"), ("direct", "booked")] {
        for (summary, stays) in [(WRITTEN, true), (PITCH, false)] {
            let name = format!("{mode} stays={stays}");
            let mut w = world("rw").await;
            let (silent, asked) = silent_service().await;
            let (url, _) = summary_service(vec![Some(summary.to_string()); 3]).await;
            let (mut state, root) = state_with(&w, &silent);
            let s = w.call(mode).await;
            let starts = agreed(&s, 2).await;
            let record = ended(&state, &s, &[], None).await;
            let run = being_read(&state, &s, &record, &asked).await;
            tokio::time::timeout(STOP_WAIT, keep_calls_for_restart(&state)).await.expect("in time");
            run.shutdown_background();
            drop(s);
            let want: Vec<_> = starts.iter().map(|s| (s.clone(), status.to_string())).collect();
            assert_eq!(standing(&w).await, want, "{name}: before the end");
            anew(&mut state, &mut w, &url);
            assert!(noted(&state, &record.id).await.is_some(), "{name}: no notes after the start");
            if stays {
                assert_eq!((standing(&w).await, told(&w).await), (want, vec![1, 1]), "{name}");
            } else {
                assert_eq!((standing(&w).await, w.kept(), events(&w)), (vec![], vec![], 0), "{name}");
            }
            let left = w.store.list(0).await.len();
            anew(&mut state, &mut w, &url);
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert_eq!(w.store.list(0).await.len(), left, "{name}: started again");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// The quota is out when a call that agreed to a time ends, and the summary written
/// later calls it a sales call: the booking goes as it would have at once, its
/// caller hears nothing and the owner reads why. Not one the owner has seen to,
/// one its caller was texted about, or one of a caller who is trusted or rang
/// about the owner's own matter.
#[tokio::test]
async fn a_late_sales_summary_takes_the_booking_off() {
    const OWN_MATTER: &str = "接聽：喂？\n對方：您反映的信用卡額度調整好了，分期的部分也可以跟您說明\n";
    let cases = ["plain", "accepted", "declined", "moved", "texted", "trusted", "own matter"];
    let mut wrong = Vec::new();
    for shop in [true, false] {
        for mode in ["hold", "direct"] {
            for case in cases {
                // Accepting and declining are for one that waits, moving and the text for one that is booked.
                if (matches!(case, "accepted" | "declined") && mode == "direct") || (matches!(case, "moved" | "texted") && mode == "hold") {
                    continue;
                }
                let name = format!("shop={shop} {mode} {case}");
                let w = world("rw").await;
                let (url, asked) = summary_service(vec![None, Some(PITCH.to_string())]).await;
                let (state, root) = state_with(&w, &url);
                if case == "texted" {
                    w.reg.set_supports_sms(PHONE, true).await;
                    state.settings_store.apply_patch(&json!({ "appointment_sms": true })).unwrap();
                }
                let mut rt = settings(mode);
                rt.shop_mode = shop;
                let s = w.call_with(&rt, CALLER).await;
                let start = agreed(&s, 1).await.remove(0);
                let said = if case == "own matter" { OWN_MATTER } else { SAID };
                let (call_id, notes) = summed_up(&state, &s, said, &[]).await;
                drop(s);
                assert_eq!(standing(&w).await.len(), 1, "{name}: there at first");
                let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
                assert_eq!(summary::booking_check(&input).is_some(), !shop && mode == "hold", "{name}: both ways past the wish are covered");
                let rt = state.settings_store.snapshot();
                let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
                let id = w.store.list(0).await.remove(0).id;
                match case {
                    "accepted" => drop(owner.decide(&id, true, Some(Reply::None), None).await.unwrap()),
                    "declined" => drop(owner.decide(&id, false, Some(Reply::None), None).await.unwrap()),
                    "moved" => assert!(owner.move_to(&id, &on(2, 13), Some(Reply::None), false).await.unwrap().is_ok(), "{name}"),
                    "texted" => assert_eq!(w.cal.lock().unwrap().texts.len(), 1, "{name}"),
                    _ => {}
                }
                let before = (standing(&w).await, events(&w), w.cal.lock().unwrap().texts.len());
                let p = summary_retry::Pending {
                    call_id: call_id.clone(), caller: CALLER.into(), serial: PHONE.into(), input, trusted: case == "trusted",
                    stand_in: notes.summary.clone(), notify: true, callback: false, scam: false, sim_country: Some("tw".into()),
                    call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
                };
                let redo = SummaryRedo { state: state.clone() };
                let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
                for _ in 0..2 {
                    redo.finish(&p, &text).await;
                    let now = (standing(&w).await, events(&w), w.cal.lock().unwrap().texts.len());
                    let summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                    let why = summary.contains("推銷來電，已自動取消預約：");
                    if case == "plain" {
                        if now != (vec![], 0, before.2) || !w.kept().is_empty() || !why || summary.contains("已排入預約") || summary.contains("預約待你確認") {
                            wrong.push(format!("{name}: {start} still there: {now:?} {summary}"));
                        }
                    } else if now != before || why {
                        wrong.push(format!("{name}: touched: {before:?} -> {now:?} {summary}"));
                    }
                }
                let _ = std::fs::remove_dir_all(root);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The owner changed the event in the phone's calendar, and nobody here has seen
/// it yet when the late summary calls it a sales call: that makes the booking
/// theirs, before the look or right after it. Where the calendar cannot be read
/// or does not answer the deletion, the event stays and the owner is told.
#[tokio::test]
async fn what_the_owner_did_in_the_calendar_stands() {
    // (what happens, fault of the calendar: op and error)
    let cases = [
        ("nothing", None),
        ("moved", None),
        ("deleted", None),
        ("moved meanwhile", None),
        ("deleted meanwhile", None),
        ("moved, seen, nobody told", None),
        ("cannot place it", Some(("status", "unknown"))),
        ("no answer", Some(("status", "silent"))),
        ("an error", Some(("status", "provider_error"))),
        ("no permission", Some(("status", "no_permission"))),
        ("moved, an error", Some(("status", "provider_error"))),
        ("not deleted", Some(("cancel", "provider_error"))),
    ];
    let mut wrong = Vec::new();
    for shop in [true, false] {
        for (case, fault) in cases {
            let name = format!("shop={shop} {case}");
            let w = world("rw").await;
            let (url, asked) = summary_service(vec![None, Some(PITCH.to_string())]).await;
            let (state, root) = state_with(&w, &url);
            let mut rt = settings("direct");
            rt.shop_mode = shop;
            let s = w.call_with(&rt, CALLER).await;
            let start = agreed(&s, 1).await.remove(0);
            let (call_id, notes) = summed_up(&state, &s, SAID, &[]).await;
            drop(s);
            let id = w.store.list(0).await.remove(0).id;
            let rt = state.settings_store.snapshot();
            let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
            let (to, end) = (on(2, 13), on(2, 14));
            {
                let mut cal = w.cal.lock().unwrap();
                match case {
                    "moved" | "moved, an error" | "moved, seen, nobody told" => cal.owner_moves(&to, &end),
                    "deleted" => cal.owner_moves("", ""),
                    "moved meanwhile" => cal.meanwhile = Some((to.clone(), end.clone())),
                    "deleted meanwhile" => cal.meanwhile = Some(Default::default()),
                    _ => {}
                }
            }
            if case == "moved, seen, nobody told" {
                owner.follow_calendar().await;
                assert!(owner.notify(&id, Reply::None).await.unwrap().is_ok(), "{name}");
            }
            if let Some((op, error)) = fault {
                w.cal.lock().unwrap().fail.insert(op, error);
            }
            let input = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            let p = summary_retry::Pending {
                call_id: call_id.clone(), caller: CALLER.into(), serial: PHONE.into(), input, trusted: false,
                stand_in: notes.summary.clone(), notify: true, callback: false, scam: false, sim_country: Some("tw".into()),
                call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
            };
            let redo = SummaryRedo { state: state.clone() };
            let summary_retry::Attempt::Done(text) = redo.summarize(&p).await else { panic!("no summary") };
            // (task, event, called off, the owner is to delete the event)
            let (task, event, off, by_hand) = match case {
                "nothing" => (None, None, true, false),
                "moved" | "moved meanwhile" => (Some(&start), Some(&to), false, false),
                "deleted" | "deleted meanwhile" => (Some(&start), None, false, false),
                "moved, seen, nobody told" => (Some(&to), Some(&to), false, false),
                "cannot place it" => (Some(&start), Some(&start), false, false),
                "moved, an error" => (None, Some(&to), true, true),
                _ => (None, Some(&start), true, true),
            };
            for _ in 0..2 {
                redo.finish(&p, &text).await;
                let now = (standing(&w).await.into_iter().map(|(start, _)| start).next(), w.cal.lock().unwrap().events.first().map(|e| e.2.clone()));
                let summary = state.calls.load_notes(&call_id).await.unwrap().summary;
                let said = (summary.contains("推銷來電，已自動取消預約："), summary.contains("請手動從行事曆刪除"));
                if now != (task.cloned(), event.cloned()) || said != (off, by_hand) {
                    wrong.push(format!("{name}: task and event {now:?}, said {said:?}"));
                }
            }
            // What they did is taken over as always.
            if matches!(case, "moved" | "moved meanwhile" | "deleted" | "deleted meanwhile") {
                owner.follow_calendar().await;
                let want: Vec<String> = event.cloned().into_iter().collect();
                let now: Vec<String> = standing(&w).await.into_iter().map(|(start, _)| start).collect();
                if now != want {
                    wrong.push(format!("{name}: not followed: {now:?}"));
                }
            }
            assert!(w.cal.lock().unwrap().texts.is_empty(), "{name}: the caller hears nothing");
            let _ = std::fs::remove_dir_all(root);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same at the end of a call: an event the owner has moved by then is not
/// followed to its new time.
#[tokio::test]
async fn an_event_moved_before_the_call_is_read_is_not_deleted() {
    let w = world("rw").await;
    let (url, _) = summary_service(vec![Some(PITCH.to_string())]).await;
    let (state, root) = state_with(&w, &url);
    let s = w.call("direct").await;
    agreed(&s, 1).await;
    w.cal.lock().unwrap().owner_moves(&on(2, 13), &on(2, 14));
    summed_up(&state, &s, SAID, &[]).await;
    let cal = w.cal.lock().unwrap();
    assert_eq!((cal.asked("cancel"), cal.events.iter().map(|e| e.2.clone()).collect::<Vec<_>>()), (1, vec![on(2, 13)]));
    let _ = std::fs::remove_dir_all(root);
}

/// Stopped right after the hang-up, and started without the phone there yet: the owner
/// deletes the call while that is waited for, and the program is stopped once more. What
/// was agreed to is there all the same, also after any number of starts.
#[tokio::test]
async fn a_booking_outlives_its_call_deleted_between_two_stops() {
    for mode in ["hold", "direct"] {
        for reading in [false, true] {
            let name = format!("{mode} reading={reading}");
            let mut w = world("rw").await;
            let (silent, asked) = silent_service().await;
            let (mut state, root) = state_with(&w, &silent);
            let s = w.call(mode).await;
            let starts = agreed(&s, 2).await;
            let record = ended(&state, &s, &[], None).await;
            let run = if reading {
                being_read(&state, &s, &record, &asked).await
            } else {
                w.reg.unregister_client_sink(PHONE, &w.phone.sink).await;
                w.reg.set_calendar(PHONE, None).await;
                let run = tokio::runtime::Runtime::new().unwrap();
                state.calls = CallStore::new(state.calls.root().to_path_buf(), true, false);
                let again = state.clone();
                run.spawn(async move { recover_interrupted_calls(&again) });
                tokio::time::sleep(Duration::from_millis(500)).await;
                run
            };
            drop(s);
            assert_eq!(state.calls.delete_call(&record.id).await, Ok(true), "{name}");
            w.store.delete_by_call_ids(&std::collections::HashSet::from([record.id.clone()])).await;
            run.shutdown_background();
            w.reg.register_client(PHONE.to_string(), w.phone.sink.clone()).await;
            w.reg.set_calendar(PHONE, Some(crate::phone_calendar::Capability::ReadWrite)).await;
            let status = if mode == "hold" { "pending" } else { "booked" };
            let want: Vec<_> = starts.iter().map(|s| (s.clone(), status.to_string())).collect();
            for _ in 0..2 {
                anew(&mut state, &mut w, &silent);
                tokio::time::sleep(Duration::from_millis(400)).await;
                assert_eq!((standing(&w).await, events(&w)), (want.clone(), if mode == "direct" { 2 } else { 0 }), "{name}");
            }
            assert_eq!(left_on_disk(&state), 0, "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// A channel that keeps what it gets; until it is let, it answers nothing.
async fn channel(answers: bool) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let got: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let kept = got.clone();
    let app = axum::Router::new().fallback(move |body: String| {
        kept.lock().unwrap().push(body);
        async move {
            if !answers {
                std::future::pending::<()>().await;
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, got)
}

/// The notes are written and the program is stopped before the notice of the summary is
/// out: the next start sends it, once, before the cards of what was agreed to, and the
/// call is not read again. One that went out is not sent again. A call that is deleted
/// by then is told of no more.
#[tokio::test]
async fn a_stop_before_the_summary_is_told_of_neither_loses_nor_doubles_it() {
    for booked in [true, false] {
        for how in ["not out", "out", "deleted"] {
            let name = format!("booked={booked} {how}");
            let mut w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
            let (mut state, root) = state_with(&w, &url);
            let (stuck, tried) = channel(how == "out").await;
            state.settings.notify_webhook_url = stuck;
            let s = w.call("hold").await;
            if booked {
                agreed(&s, 1).await;
            }
            let record = ended(&state, &s, &[], None).await;
            let run = tokio::runtime::Runtime::new().unwrap();
            {
                let (state, record, book) = (state.clone(), record.clone(), s.book.clone());
                run.spawn(async move {
                    let said = Arc::new(std::sync::Mutex::new(SAID.to_string()));
                    ai_talk_tg_summary_now(&state, &record, said, Some(book), call_snap::for_this_call());
                });
            }
            drop(s);
            let summaries = |got: &Arc<std::sync::Mutex<Vec<String>>>| got.lock().unwrap().iter().filter(|m| m.contains("後天早上十點想開會")).count();
            for _ in 0..200 {
                if summaries(&tried) > 0 && (how != "out" || !state.calls.wrapping_up()) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert_eq!(summaries(&tried), 1, "{name}: it is being sent");
            run.shutdown_background();
            if how == "deleted" {
                assert_eq!(state.calls.delete_call(&record.id).await, Ok(true), "{name}");
            }
            let read = asked.lock().unwrap().len();
            let (works, got) = channel(true).await;
            state.settings.notify_webhook_url = works;
            for _ in 0..2 {
                anew(&mut state, &mut w, &url);
                tokio::time::sleep(Duration::from_millis(600)).await;
                assert_eq!(summaries(&got), usize::from(how == "not out"), "{name}: {:?}", got.lock().unwrap());
            }
            assert_eq!(asked.lock().unwrap().len(), read, "{name}: not read again");
            if booked && how != "deleted" {
                assert_eq!(told(&w).await, vec![1], "{name}: the booking is told of once");
            }
            if how == "not out" {
                assert!(got.lock().unwrap()[0].contains("後天早上十點想開會"), "{name}: first");
            }
            assert_eq!(left_on_disk(&state), 0, "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// Stalled and let go again, the call was cleared: like any other it has its tasks when
/// the program stops before it is read. Not where the caller was let go uncleared.
#[tokio::test]
async fn a_cleared_call_has_its_tasks_before_a_stop() {
    let let_go = |not_cleared: bool| calls::ScamJudgement { kind: "scam".into(), source: "hard_words".into(), released: true, not_cleared, ..Default::default() };
    let released = &["persona_stall_spam", "persona_stall_released"][..];
    for (events, scam, stands) in [(released, None, true), (released, Some(let_go(false)), true), (released, Some(let_go(true)), false), (&released[..1], None, false)] {
        let name = format!("{events:?} {scam:?}");
        let w = world("rw").await;
        let (silent, _) = silent_service().await;
        let (state, root) = state_with(&w, &silent);
        let s = w.call("hold").await;
        let starts = agreed(&s, 1).await;
        let mut call = state.calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        call.set_appointments(s.book.clone());
        events.iter().for_each(|e| call.push_event(e));
        if let Some(scam) = scam {
            call.set_scam(scam);
        }
        live_text::started(PHONE, &Arc::new(std::sync::Mutex::new(SAID.to_string())));
        state.calls.finalize(call, "ended").await;
        keep_calls_for_restart(&state).await;
        let want = if stands { vec![(starts[0].clone(), "pending".to_string())] } else { vec![] };
        assert_eq!(standing(&w).await, want, "{name}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The number has room for one more, and two were asked for when the program stopped: the
/// one that got no task is still in the notes, as without the stop.
#[tokio::test]
async fn a_start_does_not_drop_what_got_no_task() {
    let asks = |days: i64| appointments::Appointment {
        start: on(days, 10), end: on(days, 11), status: appointments::PENDING.into(), mode: "confirm".into(),
        sim_country: Some("tw".into()), tag: format!("plain-{days}"), ..Default::default()
    };
    let mut w = world("rw").await;
    let (url, _) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
    let (mut state, root) = state_with(&w, &url);
    for days in [2, 3] {
        let call = state.calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
        let earlier = state.calls.finalize(call, "ended").await;
        assert_eq!(appointments::create_tasks(&w.store, &earlier, &asks(days)).await.len(), 1);
    }
    let call = state.calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    let record = state.calls.finalize(call, "ended").await;
    let both = appointments::Appointment { more: vec![asks(5)], ..asks(4) };
    state.calls.keep_after_call(&record.id, Some(both), SAID.into()).await;
    keep_calls_for_restart(&state).await;
    anew(&mut state, &mut w, &url);
    let notes = noted(&state, &record.id).await.expect("read after the start");
    assert_eq!(standing(&w).await.iter().map(|(start, _)| start.clone()).collect::<Vec<_>>(), vec![on(2, 10), on(3, 10), on(4, 10)]);
    let starts: Vec<String> = notes.appointment.iter().flat_map(|a| a.each()).map(|a| a.start).collect();
    assert_eq!(starts, vec![on(4, 10), on(5, 10)], "{}", notes.summary);
    let _ = std::fs::remove_dir_all(root);
}

/// A call that is read, with the notice of its summary still to be told.
async fn read_and_untold(state: &AppState, notice: Value) -> CallRecord {
    let call = state.calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    let record = state.calls.finalize(call, "ended").await;
    let notice: calls::SummaryNotice = serde_json::from_value(notice).unwrap();
    state.calls.after_call_to_tell(&record.id, &appointments::Appointment::default(), vec![], notice).await;
    record
}

/// Right after a start the network is not up yet: the notice of a summary stays on disk
/// until a channel took it, is tried again as that of an interrupted call is, and is left
/// to the next start. Never without an end.
#[tokio::test]
async fn a_summary_no_channel_took_is_tried_again_and_not_for_ever() {
    // (how often it fails, how often it is tried by the first start and the two after)
    for (fails, tried) in [(1, [2, 2, 2]), (4, [4, 5, 5]), (usize::MAX, [4, 8, 8])] {
        let mut w = world("rw").await;
        let (mut state, root) = state_with(&w, "");
        let got: Arc<std::sync::Mutex<usize>> = Arc::default();
        let seen = got.clone();
        let app = axum::Router::new().fallback(move || {
            let mut n = seen.lock().unwrap();
            *n += 1;
            let code = if *n <= fails { axum::http::StatusCode::BAD_GATEWAY } else { axum::http::StatusCode::OK };
            async move { code }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        state.settings.notify_webhook_url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        read_and_untold(&state, json!({ "body": "後天早上十點想開會" })).await;
        for (start, want) in tried.into_iter().enumerate() {
            anew(&mut state, &mut w, "");
            tokio::time::sleep(Duration::from_millis(300)).await;
            for _ in 0..100 {
                if !state.calls.wrapping_up() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let left = usize::from(want < 8 && want <= fails);
            assert_eq!((*got.lock().unwrap(), left_on_disk(&state)), (want, left), "fails={fails} start {start}");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The appointment of the call does not wait for a summary no channel takes: its card goes
/// out after the first try, once.
#[tokio::test]
async fn a_card_does_not_wait_for_a_summary_no_channel_takes() {
    let mut w = world("rw").await;
    let (mut state, root) = state_with(&w, "");
    let ask = appointments::Appointment {
        start: on(2, 10), end: on(2, 11), status: appointments::PENDING.into(), mode: "confirm".into(),
        sim_country: Some("tw".into()), tag: "plain-2".into(), ..Default::default()
    };
    let record = read_and_untold(&state, json!({})).await;
    let made: Vec<String> = appointments::create_tasks(&w.store, &record, &ask).await.into_iter().map(|t| t.id).collect();
    assert_eq!(made.len(), 1);
    // How often the card was out at each try of the summary.
    let got: Arc<std::sync::Mutex<Vec<usize>>> = Arc::default();
    let (seen, id) = (got.clone(), made[0].clone());
    let app = axum::Router::new().fallback(move || {
        let cards = appointments::NOTICED.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|n| **n == id).count();
        seen.lock().unwrap().push(cards);
        async { axum::http::StatusCode::BAD_GATEWAY }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.settings.notify_webhook_url = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    let notice: calls::SummaryNotice = serde_json::from_value(json!({ "body": "Meeting on Friday" })).unwrap();
    state.calls.after_call_to_tell(&record.id, &ask, made, notice).await;
    anew(&mut state, &mut w, "");
    for _ in 0..200 {
        if got.lock().unwrap().len() >= INTERRUPT_NOTICE_TRIES.len() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(*got.lock().unwrap(), vec![0, 1, 1, 1]);
    let _ = std::fs::remove_dir_all(root);
}

/// The phone's own app comes back only after the wait for it: it is shown the summary then,
/// once, or after the next start if it does not come at all.
#[tokio::test]
async fn a_phone_that_is_back_late_is_shown_the_summary() {
    use crate::callback::test_socket::{next_json, phone_socket};
    for comes in [true, false] {
        let mut w = world("rw").await;
        let (mut state, root) = state_with(&w, "");
        state.control = Arc::new(callback::ControlRegistry::default());
        let record = read_and_untold(&state, json!({ "local": { "type": "local_notice", "body": "後天早上十點想開會" } })).await;
        anew(&mut state, &mut w, "");
        tokio::time::sleep(INTERRUPT_PHONE_WAIT + Duration::from_millis(700)).await;
        assert_eq!(left_on_disk(&state), 1, "comes={comes}: still to be shown");
        if !comes {
            for _ in 0..300 {
                if !state.calls.wrapping_up() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert_eq!(left_on_disk(&state), 1, "left to the next start");
        }
        let (sink, mut phone) = phone_socket().await;
        state.control.register_client(PHONE.into(), sink).await;
        if !comes {
            anew(&mut state, &mut w, "");
        }
        let notice = next_json(&mut phone, Duration::from_secs(5)).await.expect("shown");
        assert_eq!(notice["body"], "後天早上十點想開會", "comes={comes}");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(state.calls.after_calls().await.iter().all(|(c, ..)| c.id != record.id), "comes={comes}: once");
        assert_eq!(left_on_disk(&state), 0, "comes={comes}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// What is kept of the ends of calls, by folder.
fn left_on_disk(state: &AppState) -> usize {
    std::fs::read_dir(state.calls.root().join(".recording")).into_iter().flatten().count()
}

/// The call is deleted, cleared away with all or too old while its summary is
/// written: its words go at once and are not written back, and the appointment
/// still gets its task.
#[tokio::test]
async fn a_deleted_call_leaves_no_words_behind() {
    for how in ["delete", "clear", "purge"] {
        let w = world("rw").await;
        let (silent, asked) = silent_service().await;
        let (state, root) = state_with(&w, &silent);
        let s = w.call("hold").await;
        let starts = agreed(&s, 1).await;
        let long_ago = (chrono::Utc::now() - chrono::Duration::days(3)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let record = ended(&state, &s, &[], (how == "purge").then_some(long_ago.as_str())).await;
        let run = being_read(&state, &s, &record, &asked).await;
        assert_eq!(left_on_disk(&state), 1, "{how}: kept while it is read");
        match how {
            "delete" => assert_eq!(state.calls.delete_call(&record.id).await, Ok(true)),
            "clear" => assert_eq!(state.calls.delete_all_finished().await.0, 1),
            _ => state.calls.purge_expired(1).await,
        }
        assert!(state.calls.get(&record.id).await.is_none(), "{how}");
        assert_eq!(left_on_disk(&state), 0, "{how}: gone with the call");
        // What the end of the call goes on to write.
        state.calls.keep_after_call(&record.id, record.appointment.clone(), SAID.into()).await;
        assert_eq!(left_on_disk(&state), 0, "{how}: written back");
        state.calls.after_call_read(&record.id, record.appointment.as_ref().unwrap(), vec!["task".into()]).await;
        assert_eq!(left_on_disk(&state), 0, "{how}: written back with its tasks");
        run.shutdown_background();
        // The end of one deleted before it is read.
        state.settings_store.apply_patch(&json!({ "summary_api_base": "" })).unwrap();
        ai_talk_tg_summary_now(&state, &record, Arc::new(std::sync::Mutex::new(SAID.to_string())), Some(s.book.clone()), call_snap::for_this_call());
        for _ in 0..100 {
            if !standing(&w).await.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(standing(&w).await, vec![(starts[0].clone(), "pending".to_string())], "{how}: the appointment stays");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!((left_on_disk(&state), state.calls.load_notes(&record.id).await.is_none()), (0, true), "{how}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// After a start the phone is waited for, and the owner deletes the call
/// meanwhile: what was agreed to is there and told of, the call is not read any
/// more and nothing of it is kept. A sales call leaves nothing at all.
#[tokio::test]
async fn a_call_deleted_before_the_phone_is_back_is_not_read() {
    const SOLD: &str = "接聽：Hello?\n對方：Hi, this is Mia from Brightdesk, our platform is CRM software.\n接聽：Oh?\n對方：Could I book a quick 15-minute demo on Thursday? It's free.";
    for mode in ["hold", "direct"] {
        for case in ["plain", "tasks made", "told of none", "judged", "sales words", "over"] {
            let name = format!("{mode} {case}");
            let mut w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
            let (mut state, root) = state_with(&w, &url);
            let s = w.call(mode).await;
            let starts = agreed(&s, 2).await;
            let judged: &[&str] = if case == "judged" { &["persona_stall_spam"] } else { &[] };
            let record = ended(&state, &s, judged, None).await;
            drop(s);
            let mut all = record.appointment.clone().unwrap();
            match case {
                "tasks made" => keep_calls_for_restart(&state).await,
                "told of none" => {
                    let made = appointments::tasks_at_end(&w.store, &record, &all).await;
                    state.calls.after_call_read(&record.id, &all, made.into_iter().map(|t| t.id).collect()).await;
                }
                "sales words" => {
                    assert!(gemini_live::dialogue_is_sales_for(SOLD, false));
                    state.calls.keep_after_call(&record.id, Some(all), SOLD.into()).await;
                }
                "over" => {
                    // Both are over by now.
                    for a in std::iter::once(&mut all.start).chain(all.more.iter_mut().map(|a| &mut a.start)) {
                        *a = on(-1, 10);
                    }
                    (all.end, all.more[0].end) = (on(-1, 11), on(-1, 11));
                    state.calls.keep_after_call(&record.id, Some(all), SAID.into()).await;
                }
                _ => {}
            }
            w.reg.unregister_client_sink(PHONE, &w.phone.sink).await;
            w.reg.set_calendar(PHONE, None).await;
            anew(&mut state, &mut w, &url);
            tokio::time::sleep(Duration::from_millis(500)).await;
            assert_eq!(state.calls.delete_call(&record.id).await, Ok(true), "{name}");
            w.store.delete_by_call_ids(&std::collections::HashSet::from([record.id.clone()])).await;
            w.reg.register_client(PHONE.to_string(), w.phone.sink.clone()).await;
            w.reg.set_calendar(PHONE, Some(crate::phone_calendar::Capability::ReadWrite)).await;
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let status = if mode == "hold" { "pending" } else { "booked" };
            let there: Vec<_> = starts.iter().map(|s| (s.clone(), status.to_string())).collect();
            let direct = usize::from(mode == "direct") * 2;
            match case {
                "judged" | "sales words" => assert_eq!((standing(&w).await, events(&w)), (vec![], 0), "{name}"),
                // One that waits for the owner stays, like any whose call is deleted.
                "over" => assert_eq!(standing(&w).await.len(), if mode == "hold" { 2 } else { 0 }, "{name}"),
                _ => assert_eq!((standing(&w).await, told(&w).await, events(&w)), (there, vec![1, 1], direct), "{name}"),
            }
            assert!(asked.lock().unwrap().is_empty(), "{name}: the call is not read");
            assert_eq!(left_on_disk(&state), 0, "{name}");
            assert!(w.store.list(0).await.iter().all(|t| t.transcript.is_empty()), "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// Stopped before the call was read, and after the start it turns out to be a sales or
/// scam call or one the AI failed on: the new time agreed on it for an earlier
/// appointment is not put to the owner to accept, who reads that it was asked for. What
/// another call left on an appointment is still there.
#[tokio::test]
async fn a_change_left_by_a_call_that_is_let_go_goes_with_it() {
    for (events_of_call, summary) in [(&[][..], PITCH), (&["persona_stall_spam"], PITCH), (&["persona_ai_fail_hangup"], WRITTEN)] {
        let name = format!("{events_of_call:?}");
        let mut w = world("rw").await;
        let (mine, others) = (w.had("direct", &on(4, 10), "Alex").await, w.had("direct", &on(6, 10), "Alex").await);
        let (url, _) = summary_service(vec![Some(summary.to_string()); 2]).await;
        let (mut state, root) = state_with(&w, &url);
        let s = w.call("hold").await;
        agreed(&s, 1).await;
        let record = ended(&state, &s, events_of_call, None).await;
        drop(s);
        for (task, day, call_id) in [(&mine, 5, record.id.as_str()), (&others, 7, "another-call")] {
            let mut a = task.appointment.clone().unwrap();
            a.left_to_do = serde_json::from_value(json!({
                "what": "move", "stood": "", "judged_by": "the run before", "call_id": call_id, "to_start": on(day, 11), "to_end": on(day, 12)
            }))
            .unwrap();
            w.store.patch(&task.id, tasks::TaskPatch { appointment: Some(a), ..Default::default() }).await.unwrap();
        }
        anew(&mut state, &mut w, &url);
        let notes = noted(&state, &record.id).await.unwrap_or_else(|| panic!("{name}: no notes after the start"));
        let a = w.store.get(&mine.id).await.unwrap().appointment.unwrap();
        assert!(a.left_to_do.is_empty() && a.status == "booked" && a.start == on(4, 10), "{name}: {a:?}");
        assert!(a.caller_notes.len() == 1 && notes.summary.contains(&a.caller_notes[0]), "{name}: {:?} {}", a.caller_notes, notes.summary);
        assert!(!w.store.get(&others.id).await.unwrap().appointment.unwrap().left_to_do.is_empty(), "{name}: another call's");
        let rt = state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
        owner.finish_left(&state.http, chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap()).await;
        let waiting: Vec<String> = standing(&w).await.into_iter().filter(|(_, status)| status == "pending").map(|(start, _)| start).collect();
        assert_eq!(waiting, vec![on(7, 11)], "{name}: only the other call's new time");
        assert_eq!(appointments::NOTICED.lock().unwrap().iter().filter(|id| **id == mine.id).count(), 0, "{name}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The caller had said yes to a new time for an earlier appointment, and then the AI
/// failed: that time is not kept, and the owner reads what they wanted, on the call and
/// with the appointment. Started anew, nothing is added.
#[tokio::test]
async fn a_new_time_agreed_on_before_the_ai_failed_is_not_lost() {
    let mut w = world("rw").await;
    let had = w.had("direct", &on(4, 10), "Alex").await;
    let (url, _) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
    let (mut state, root) = state_with(&w, &url);
    let s = w.call_again("hold").await;
    agree_move(&s, &on(4, 10), &on(5, 11)).await;
    assert!(s.book.outcomes().iter().any(|a| a.start == on(5, 11) && !a.time_unconfirmed), "they had said yes");
    let (_, notes) = summed_up(&state, &s, SAID, &["persona_ai_fail_hangup"]).await;
    drop(s);
    for _ in 0..2 {
        let a = w.store.get(&had.id).await.unwrap().appointment.unwrap();
        assert!(a.caller_notes.len() == 1 && a.caller_notes[0].contains("沒有") && notes.summary.contains(&a.caller_notes[0]), "{:?} {}", a.caller_notes, notes.summary);
        assert_eq!((standing(&w).await, w.kept()), (vec![(on(4, 10), "booked".to_string())], vec![]));
        anew(&mut state, &mut w, &url);
        tokio::time::sleep(Duration::from_millis(400)).await;
        let rt = state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &w.store, calls: &state.calls, control: Some(&w.reg) };
        owner.finish_left(&state.http, chrono::Local::now().date_naive().and_hms_opt(12, 0, 0).unwrap()).await;
    }
    let _ = std::fs::remove_dir_all(root);
}
