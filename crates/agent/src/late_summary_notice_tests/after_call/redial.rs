// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The same caller rings again at once: while the summary of the call before is
//! still written, or right after its line dropped.

use super::*;
use crate::appointments::calendar_calls::{agree, exchange, propose};
use crate::summary_retry::Redo as _;
use tokio::sync::Semaphore;

/// A summary service that answers each request once it is let: with the next of
/// `answers` (None: its daily quota is used up), the last one again after that.
async fn held_service(answers: Vec<Option<&'static str>>) -> (String, Arc<std::sync::Mutex<usize>>, Arc<Semaphore>) {
    let (asked, go): (Arc<std::sync::Mutex<usize>>, _) = (Arc::default(), Arc::new(Semaphore::new(0)));
    let (seen, gate) = (asked.clone(), go.clone());
    let app = axum::Router::new().fallback(move || {
        let no = {
            let mut n = seen.lock().unwrap();
            *n += 1;
            *n - 1
        };
        let (gate, answer) = (gate.clone(), answers[no.min(answers.len() - 1)]);
        async move {
            gate.acquire().await.unwrap().forget();
            match answer {
                Some(text) => (axum::http::StatusCode::OK, axum::Json(json!({"choices": [{"message": {"content": text}}]}))),
                None => (
                    axum::http::StatusCode::TOO_MANY_REQUESTS,
                    axum::Json(json!({"error": {"code": 429, "details": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}})),
                ),
            }
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    (url, asked, go)
}

async fn until(what: &str, mut is: impl AsyncFnMut() -> bool) {
    for _ in 0..200 {
        if is().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("not in time: {what}");
}

struct Redial {
    w: World,
    state: AppState,
    root: std::path::PathBuf,
    asked: Arc<std::sync::Mutex<usize>>,
    go: Arc<Semaphore>,
    /// The record of the first call.
    first: CallRecord,
}

impl Redial {
    /// A call that agreed on ten o'clock is over, and its summary is being written.
    async fn new(mode: &str, answers: Vec<Option<&'static str>>) -> Self {
        let w = world("rw").await;
        let (url, asked, go) = held_service(answers).await;
        let (state, root) = state_with(&w, &url);
        w.reg.set_supports_sms(PHONE, true).await;
        state.settings_store.apply_patch(&json!({ "appointment_sms": true, "appointment_accept": mode })).unwrap();
        let s = w.call(mode).await;
        agreed(&s, 1).await;
        let first = ended(&state, &s, &[], None).await;
        ai_talk_tg_summary_now(&state, &first, Arc::new(std::sync::Mutex::new(SAID.to_string())), Some(s.book.clone()), call_snap::for_this_call());
        let me = Self { w, state, root, asked, go, first };
        until("the summary is asked for", async || *me.asked.lock().unwrap() == 1).await;
        me
    }

    /// The first call is read to its end.
    async fn read(&self) {
        self.go.add_permits(1);
        until("the notes", async || self.state.calls.load_notes(&self.first.id).await.is_some()).await;
        until("all is seen to", async || !self.state.calls.wrapping_up()).await;
    }

    /// The call of `s` is over and read to its end.
    async fn over(&self, s: &appointments::ApptSession) {
        let record = ended(&self.state, s, &[], None).await;
        let others = usize::from(self.state.calls.wrapping_up());
        let asked = *self.asked.lock().unwrap();
        ai_talk_tg_summary_now(&self.state, &record, Arc::new(std::sync::Mutex::new(SAID.to_string())), Some(s.book.clone()), call_snap::for_this_call());
        until("the second summary is asked for", async || *self.asked.lock().unwrap() > asked).await;
        assert_eq!(others, 0, "the first call is read by then");
        self.go.add_permits(1);
        until("all is seen to", async || !self.state.calls.wrapping_up()).await;
    }

    fn events(&self) -> Vec<String> {
        self.w.cal.lock().unwrap().events.iter().map(|e| e.2.clone()).collect()
    }

    fn texts(&self) -> usize {
        self.w.cal.lock().unwrap().texts.len()
    }

    /// How often the owner was notified of each of the tasks.
    async fn told(&self) -> usize {
        told(&self.w).await.iter().sum()
    }

    async fn owner_does(&self, what: &str) {
        let rt = self.state.settings_store.snapshot();
        let owner = appointments::Owner { rt: &rt, console: "", store: &self.w.store, calls: &self.state.calls, control: Some(&self.w.reg) };
        let id = self.w.store.list(0).await.remove(0).id;
        match what {
            "accept" => drop(owner.decide(&id, true, None, None).await.unwrap()),
            "decline" => drop(owner.decide(&id, false, None, None).await.unwrap()),
            "cancel" => assert!(owner.cancel(&id, "owner", None).await.unwrap().is_ok()),
            _ => unreachable!("{what}"),
        }
    }
}

impl Drop for Redial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

async fn manage(s: &appointments::ApptSession, args: Value) -> Value {
    s.run_tool(&appointments::ToolCall { name: appointments::MANAGE.into(), args, ..Default::default() }).await
}

/// Propose `start` again. If it is already standing, that is the answer; otherwise
/// the caller says yes to the question.
async fn again_if_asked(s: &appointments::ApptSession, start: &str, more: Value) {
    let first = propose(s, start, more.clone()).await;
    if first["ask_first"] == true || first["error"] == "confirm_first" {
        exchange(s);
        let mut more = more;
        more["confirmed_by_caller"] = json!(true);
        let _ = propose(s, start, more).await;
    }
}

/// Asked for with the function, asked back, yes.
async fn change(s: &appointments::ApptSession, action: &str, to: Option<&str>) -> Value {
    let mut args = json!({ "action": action, "confirmed_by_caller": false });
    if let Some(to) = to {
        args["new_start"] = json!(to);
    }
    manage(s, args.clone()).await;
    exchange(s);
    args["confirmed_by_caller"] = json!(true);
    manage(s, args).await
}

/// They ring again before the summary is there: it is the one just agreed on that
/// is moved or cancelled, and one more is one more.
#[tokio::test]
async fn ringing_again_before_the_summary_finds_what_was_just_agreed() {
    for mode in ["hold", "direct"] {
        for what in ["move", "cancel", "another"] {
            let name = format!("{mode} {what}");
            let r = Redial::new(mode, vec![Some(WRITTEN)]).await;
            assert_eq!((standing(&r.w).await.len(), r.texts(), r.told().await), (1, 0, 0), "{name}: there, and nobody is told yet");
            let s = r.w.call_again(mode).await;
            let v = match what {
                "move" => change(&s, "reschedule", Some(&on(2, 13))).await,
                "cancel" => change(&s, "cancel", None).await,
                _ => agree(&s, &on(3, 11)).await,
            };
            r.read().await;
            r.over(&s).await;
            let starts: Vec<String> = standing(&r.w).await.into_iter().map(|(start, _)| start).collect();
            // (what stands, what the calendar has, texts to the caller)
            let (stands, events, texts) = match (mode, what) {
                ("direct", "move") => (vec![on(2, 13)], vec![on(2, 13)], 1),
                ("direct", "cancel") => (vec![], vec![], 1),
                ("direct", _) => (vec![on(2, 10), on(3, 11)], vec![on(2, 10), on(3, 11)], 2),
                // The new time waits beside the one it is a change of until the owner accepts it.
                (_, "move") => (vec![on(2, 10), on(2, 13)], vec![], 0),
                (_, "cancel") => (vec![], vec![], 1),
                _ => (vec![on(2, 10), on(3, 11)], vec![], 0),
            };
            assert_eq!((starts, r.events(), r.texts()), (stands.clone(), events, texts), "{name}: {v}");
            assert_eq!(r.told().await, stands.len(), "{name}: each is told of once");
            if (mode, what) == ("hold", "move") {
                let all: Vec<_> = r.w.store.list(0).await.into_iter().filter_map(|t| t.appointment).collect();
                assert_eq!(all.iter().filter(|a| a.replaces.is_empty()).count(), 1, "{name}: one appointment and its change");
            }
            let notes = r.state.calls.load_notes(&r.first.id).await.unwrap();
            let on_notes = notes.appointment.unwrap();
            assert_eq!(on_notes.status == "declined", what == "cancel", "{name}: the first call says how it stands");
        }
    }
}

/// The owner answers before the summary is there: that is how it stays, the caller
/// is told once, and the owner is not asked again.
#[tokio::test]
async fn an_answer_before_the_summary_stands() {
    for (mode, what, status, events, texts) in [("hold", "accept", "confirmed", 1, 1), ("hold", "decline", "declined", 0, 1), ("direct", "cancel", "declined", 0, 1)] {
        for summary in [WRITTEN, PITCH] {
            let name = format!("{mode} {what} {}", summary == PITCH);
            let r = Redial::new(mode, vec![Some(summary)]).await;
            r.owner_does(what).await;
            assert_eq!(r.texts(), texts, "{name}");
            r.read().await;
            let all: Vec<_> = r.w.store.list(0).await.into_iter().filter_map(|t| t.appointment).collect();
            assert_eq!(all.iter().map(|a| a.status.as_str()).collect::<Vec<_>>(), vec![status], "{name}");
            assert_eq!((r.events().len(), r.texts(), r.told().await), (events, texts, 0), "{name}");
            let notes = r.state.calls.load_notes(&r.first.id).await.unwrap();
            if summary == WRITTEN {
                assert_eq!(notes.appointment.unwrap().status, status, "{name}");
                assert!(!notes.summary.contains("預約待你確認"), "{name}: {}", notes.summary);
            }
        }
    }
}

/// It was a sales call after all: nothing of it is left and nobody hears of it. What
/// another call or the owner has changed by then is not taken off.
#[tokio::test]
async fn a_sales_call_loses_the_early_task_unless_somebody_changed_it() {
    for mode in ["hold", "direct"] {
        let r = Redial::new(mode, vec![Some(PITCH)]).await;
        r.read().await;
        assert!(r.w.store.list(0).await.is_empty() && r.w.kept().is_empty(), "{mode}");
        assert_eq!((r.events().len(), r.texts(), r.told().await), (0, 0, 0), "{mode}");
    }
    let r = Redial::new("direct", vec![Some(PITCH), Some(WRITTEN)]).await;
    let s = r.w.call_again("direct").await;
    assert_eq!(change(&s, "reschedule", Some(&on(2, 13))).await["status"], "moved");
    r.read().await;
    r.over(&s).await;
    assert_eq!((standing(&r.w).await, r.events()), (vec![(on(2, 13), "booked".to_string())], vec![on(2, 13)]));
}

/// The quota is out and the summary comes the next day: the early task is the one
/// everything goes by, moved meanwhile or not.
#[tokio::test]
async fn a_summary_the_next_day_goes_by_the_same_task() {
    for (moved, late) in [(false, WRITTEN), (true, WRITTEN), (false, PITCH), (true, PITCH)] {
        let name = format!("moved={moved} sales={}", late == PITCH);
        let r = Redial::new("direct", vec![None, Some(WRITTEN)]).await;
        let s = r.w.call_again("direct").await;
        if moved {
            assert_eq!(change(&s, "reschedule", Some(&on(2, 13))).await["status"], "moved", "{name}");
        }
        r.read().await;
        if moved {
            r.over(&s).await;
        }
        let at = if moved { on(2, 13) } else { on(2, 10) };
        let (texts, told) = (r.texts(), r.told().await);
        assert_eq!((standing(&r.w).await, r.events(), texts, told), (vec![(at.clone(), "booked".into())], vec![at.clone()], 1, 1), "{name}");
        // Told by then, it stays; that is asked of the tasks in `a_late_sales_summary_takes_the_booking_off`.
        let notes = r.state.calls.load_notes(&r.first.id).await.unwrap();
        let p = summary_retry::Pending {
            call_id: r.first.id.clone(), caller: CALLER.into(), serial: PHONE.into(), input: SAID.into(), trusted: false,
            stand_in: notes.summary, notify: true, callback: false, scam: false, sim_country: Some("tw".into()),
            call_at: chrono::Utc::now(), due: chrono::Utc::now(), tries: 0, daily_until: None,
        };
        SummaryRedo { state: r.state.clone() }.finish(&p, late).await;
        assert_eq!((standing(&r.w).await, r.events(), r.texts(), r.told().await), (vec![(at.clone(), "booked".into())], vec![at], texts, told), "{name}: later");
    }
}

/// The program is started anew before the summary is there, with the appointment as
/// it was or moved by the call after: there once, at its time, told of once.
#[tokio::test]
async fn a_start_in_between_neither_loses_nor_doubles_it() {
    for mode in ["hold", "direct"] {
        for moved in [false, true] {
            if moved && mode == "hold" {
                continue;
            }
            let name = format!("{mode} moved={moved}");
            let mut w = world("rw").await;
            let (silent, asked) = silent_service().await;
            let (url, _) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
            let (mut state, root) = state_with(&w, &silent);
            let s = w.call(mode).await;
            agreed(&s, 1).await;
            let record = ended(&state, &s, &[], None).await;
            let run = being_read(&state, &s, &record, &asked).await;
            if moved {
                let again = w.call_again(mode).await;
                assert_eq!(change(&again, "reschedule", Some(&on(2, 13))).await["status"], "moved", "{name}");
            }
            run.shutdown_background();
            drop(s);
            anew(&mut state, &mut w, &url);
            assert!(noted(&state, &record.id).await.is_some(), "{name}");
            let at = if moved { on(2, 13) } else { on(2, 10) };
            let status = if mode == "hold" { "pending" } else { "booked" };
            assert_eq!((standing(&w).await, told(&w).await), (vec![(at.clone(), status.to_string())], vec![1]), "{name}");
            let there: Vec<String> = w.cal.lock().unwrap().events.iter().map(|e| e.2.clone()).collect();
            assert_eq!(there, if mode == "hold" { vec![] } else { vec![at] }, "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// The call is deleted while its summary is written: its words are not written back,
/// and the appointment is there once.
#[tokio::test]
async fn a_call_deleted_before_the_summary_keeps_its_one_appointment() {
    for mode in ["hold", "direct"] {
        let r = Redial::new(mode, vec![Some(WRITTEN)]).await;
        assert_eq!(r.state.calls.delete_call(&r.first.id).await, Ok(true));
        r.w.store.delete_by_call_ids(&std::collections::HashSet::from([r.first.id.clone()])).await;
        r.go.add_permits(1);
        until("all is seen to", async || !r.state.calls.wrapping_up()).await;
        let tasks = r.w.store.list(0).await;
        assert_eq!((tasks.len(), tasks[0].summary.as_str(), left_on_disk(&r.state)), (1, "", 0), "{mode}");
        assert_eq!((r.events().len(), r.texts()), if mode == "hold" { (0, 0) } else { (1, 1) }, "{mode}");
        assert!(r.state.calls.load_notes(&r.first.id).await.is_none(), "{mode}");
    }
}

/// A call that agreed to nothing writes nothing but its notes.
#[tokio::test]
async fn a_call_without_an_appointment_makes_no_task_and_leaves_nothing_behind() {
    let w = world("rw").await;
    let (silent, asked) = silent_service().await;
    let (state, root) = state_with(&w, &silent);
    let s = w.call("hold").await;
    let record = ended(&state, &s, &[], None).await;
    let run = being_read(&state, &s, &record, &asked).await;
    assert_eq!((w.store.list(0).await.len(), left_on_disk(&state)), (0, 0));
    run.shutdown_background();
    let _ = std::fs::remove_dir_all(root);
}

/// The line drops and the same caller is back within seconds, on the same record:
/// what was agreed on before is there, once, whatever comes of the rest of the call.
#[tokio::test]
async fn a_line_that_dropped_keeps_what_was_agreed_before() {
    const BEFORE: &str = "接聽：喂，你好\n對方：我想約時間剪頭髮\n接聽：好，幫您記下了\n對方：謝謝，另外\n";
    const AFTER: &str = "接聽：喂，你好\n對方：剛剛斷線了，就這樣，掰掰\n";
    for mode in ["notes", "hold", "direct"] {
        for rest in ["nothing", "same", "another", "new time", "no answer", "AI fails"] {
            let name = format!("{mode} {rest}");
            let w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
            let (state, root) = state_with(&w, &url);
            state.settings_store.apply_patch(&json!({ "appointment_calendar": mode != "notes" })).unwrap();
            let session = async || {
                if mode == "notes" {
                    let mut off = settings("hold");
                    off.appointment_calendar = false;
                    appointments::ApptSession::for_call(&off, CALLER).unwrap()
                } else {
                    w.call(mode).await
                }
            };
            let slot: ActiveCallSlot = Default::default();
            assert_eq!(ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await, EnsureCall::Started);
            let s = session().await;
            slot.lock().await.as_mut().unwrap().set_appointments(s.book.clone());
            agree(&s, &on(2, 10)).await;
            let before = Arc::new(std::sync::Mutex::new(BEFORE.to_string()));
            s.book.follow(before.clone());
            drop(s);

            let call = slot.lock().await.take().unwrap();
            state.call_reattach.park(PHONE, CALLER, call).await;
            let slot: ActiveCallSlot = Default::default();
            assert_eq!(ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await, EnsureCall::Reattached);
            let now = Arc::new(std::sync::Mutex::new(String::new()));
            if rest != "no answer" {
                let s = session().await;
                slot.lock().await.as_mut().unwrap().set_appointments(s.book.clone());
                match rest {
                    // Already agreed before the drop: saying it again is not a first ask.
                    "same" => again_if_asked(&s, &on(2, 10), json!({ "replaces_previous": false })).await,
                    "another" => drop(agree_with(&s, &on(3, 11), json!({ "title": "Color", "replaces_previous": false })).await),
                    "new time" => drop(agree_with(&s, &on(2, 13), json!({ "replaces_previous": true })).await),
                    _ => {}
                }
                now.lock().unwrap().push_str(AFTER);
            }
            let mut call = slot.lock().await.take().unwrap();
            if rest == "AI fails" {
                call.push_event("persona_ai_fail_hangup");
            }
            let book = call.appointment_book();
            let mut record = state.calls.finalize(call, "ended").await;
            record.tts_bytes = 1;
            ai_talk_tg_summary_now(&state, &record, now, book, call_snap::for_this_call());
            until("the notes", async || state.calls.load_notes(&record.id).await.is_some()).await;
            until("all is seen to", async || !state.calls.wrapping_up()).await;

            let starts = match rest {
                "another" => vec![on(2, 10), on(3, 11)],
                "new time" => vec![on(2, 13)],
                _ => vec![on(2, 10)],
            };
            let status = if mode == "direct" { "booked" } else { "pending" };
            let want: Vec<_> = starts.iter().map(|s| (s.clone(), status.to_string())).collect();
            assert_eq!(standing(&w).await, want, "{name}");
            assert_eq!(told(&w).await, vec![1; want.len()], "{name}: told of once");
            let there: Vec<String> = w.cal.lock().unwrap().events.iter().map(|e| e.2.clone()).collect();
            assert_eq!(there, if mode == "direct" { starts } else { vec![] }, "{name}");
            let sent = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
            assert!(sent.contains("我想約時間剪頭髮") && (rest == "no answer" || sent.contains("剛剛斷線了")), "{name}: {sent}");
            let notes = state.calls.load_notes(&record.id).await.unwrap();
            assert!(notes.dialogue.contains("我想約時間剪頭髮"), "{name}: {}", notes.dialogue);
            assert_eq!(notes.appointment.unwrap().each().len(), want.len(), "{name}");
            assert!(state.calls.after_calls().await.is_empty(), "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// Notes mode does not look at the calendar. The task is still there before the
/// summary, nobody is told yet, and the summary does not make a second one.
#[tokio::test]
async fn a_notes_call_has_its_one_task_before_the_summary() {
    let w = world("rw").await;
    let (url, asked, go) = held_service(vec![Some(WRITTEN)]).await;
    let (state, root) = state_with(&w, &url);
    state.settings_store.apply_patch(&json!({ "appointment_sms": true, "appointment_calendar": false, "appointment_accept": "hold" })).unwrap();
    let mut off = settings("hold");
    off.appointment_calendar = false;
    let s = appointments::ApptSession::for_call(&off, CALLER).unwrap();
    agree(&s, &on(2, 10)).await;
    let record = ended(&state, &s, &[], None).await;
    ai_talk_tg_summary_now(&state, &record, Arc::new(std::sync::Mutex::new(SAID.to_string())), Some(s.book.clone()), call_snap::for_this_call());
    until("the summary is asked for", async || *asked.lock().unwrap() == 1).await;
    // One lock at a time: a guard lives to the end of its statement.
    let counts = || {
        let cal = w.cal.lock().unwrap();
        (cal.texts.len(), cal.events.len())
    };
    let want = vec![(on(2, 10), "pending".to_string())];
    assert_eq!((standing(&w).await, told(&w).await), (want.clone(), vec![0]));
    assert_eq!(counts(), (0, 0));
    go.add_permits(1);
    until("the notes", async || state.calls.load_notes(&record.id).await.is_some()).await;
    until("all is seen to", async || !state.calls.wrapping_up()).await;
    assert_eq!((standing(&w).await, told(&w).await), (want, vec![1]));
    assert_eq!(counts(), (0, 0));
    assert!(state.calls.load_notes(&record.id).await.unwrap().appointment.is_some());
    let _ = std::fs::remove_dir_all(root);
}

/// The AI's own call, a call-back or an errand, that agreed to a time makes no task before
/// it is read. Stopped by then, the start finds the time all the same, and tells of it.
#[tokio::test]
async fn a_time_agreed_on_a_call_of_the_ais_own_outlives_a_stop() {
    let mut wrong = Vec::new();
    for (mode, status) in [("hold", "pending"), ("direct", "booked")] {
        for events_of_call in [&["ai_callback"][..], &["ai_callback", "ai_errand"]] {
            let name = format!("{mode} {events_of_call:?}");
            let mut w = world("rw").await;
            let (silent, asked) = silent_service().await;
            let (url, _) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
            let (mut state, root) = state_with(&w, &silent);
            let s = w.call(mode).await;
            agreed(&s, 1).await;
            let record = ended(&state, &s, events_of_call, None).await;
            if events_of_call.contains(&errands::ERRAND_EVENT) {
                // Without its errand the words of one go to no model.
                state.errands.insert(errands::Errand { id: "errand".into(), number: CALLER.into(), record_id: record.id.clone(), ..Default::default() });
            }
            being_read(&state, &s, &record, &asked).await.shutdown_background();
            drop(s);
            assert!(w.store.list(0).await.is_empty(), "{name}: none before it is read");
            anew(&mut state, &mut w, &url);
            assert!(noted(&state, &record.id).await.is_some(), "{name}: no notes after the start");
            let now = (standing(&w).await, told(&w).await, events(&w));
            if now != (vec![(on(2, 10), status.to_string())], vec![1], usize::from(mode == "direct")) {
                wrong.push(format!("{name}: (tasks, told, events) {now:?}"));
            }
            let _ = std::fs::remove_dir_all(root);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The line of `slot`'s call drops, and `caller` is back on the same record at once.
async fn back_at_once(state: &AppState, slot: ActiveCallSlot, caller: &str) -> ActiveCallSlot {
    let call = slot.lock().await.take().unwrap();
    state.call_reattach.park(PHONE, caller, call).await;
    let slot: ActiveCallSlot = Default::default();
    assert_eq!(ensure_active_call(state, &slot, PHONE, caller, 16_000, "active").await, EnsureCall::Reattached);
    slot
}

/// `s` is the session of `slot`'s call from now on.
async fn answers(slot: &ActiveCallSlot, s: &appointments::ApptSession) {
    slot.lock().await.as_mut().unwrap().set_appointments(s.book.clone());
}

/// Agreed on before the drop, the AI failed after it, and the program is started anew
/// before the end is read, the call deleted by then or not: it stands, and the owner
/// is told of it once.
#[tokio::test]
async fn what_was_agreed_before_the_drop_outlives_a_failed_ai_and_a_start() {
    for mode in ["hold", "direct"] {
        for how in ["start", "stop", "deleted"] {
            let name = format!("{mode} {how}");
            let mut w = world("rw").await;
            let (url, _) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
            let (mut state, root) = state_with(&w, &url);
            let slot: ActiveCallSlot = Default::default();
            assert_eq!(ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await, EnsureCall::Started);
            let s = w.call(mode).await;
            answers(&slot, &s).await;
            agree(&s, &on(2, 10)).await;
            s.book.follow(Arc::new(std::sync::Mutex::new(SAID.to_string())));
            let slot = back_at_once(&state, slot, CALLER).await;
            let again = w.call(mode).await;
            answers(&slot, &again).await;
            live_text::started(PHONE, &Arc::new(std::sync::Mutex::new("對方：喂？\n".to_string())));
            let mut call = slot.lock().await.take().unwrap();
            call.push_event("persona_ai_fail_hangup");
            let record = state.calls.finalize(call, "ended").await;
            drop((s, again));
            let status = if mode == "hold" { "pending" } else { "booked" };
            let want = vec![(on(2, 10), status.to_string())];
            if how == "stop" {
                keep_calls_for_restart(&state).await;
                assert_eq!(standing(&w).await, want, "{name}: before the end");
            }
            if how == "deleted" {
                w.reg.unregister_client_sink(PHONE, &w.phone.sink).await;
                w.reg.set_calendar(PHONE, None).await;
                anew(&mut state, &mut w, &url);
                tokio::time::sleep(Duration::from_millis(500)).await;
                assert_eq!(state.calls.delete_call(&record.id).await, Ok(true), "{name}");
                w.store.delete_by_call_ids(&std::collections::HashSet::from([record.id.clone()])).await;
                w.reg.register_client(PHONE.to_string(), w.phone.sink.clone()).await;
                w.reg.set_calendar(PHONE, Some(crate::phone_calendar::Capability::ReadWrite)).await;
                tokio::time::sleep(Duration::from_millis(1500)).await;
            } else {
                anew(&mut state, &mut w, &url);
                let notes = noted(&state, &record.id).await.unwrap_or_else(|| panic!("{name}: no notes after the start"));
                assert!(!notes.summary.contains("自動取消預約"), "{name}: {}", notes.summary);
            }
            assert_eq!((standing(&w).await, told(&w).await), (want, vec![1]), "{name}");
            assert_eq!(events(&w), usize::from(mode == "direct"), "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// A new time for an appointment from before the call, agreed on before the drop: the AI
/// failing after it does not make that a wish that was not done.
#[tokio::test]
async fn a_new_time_agreed_on_before_the_drop_stands_when_the_ai_fails() {
    let w = world("rw").await;
    let had = w.had("direct", &on(4, 10), "Alex").await;
    let (url, _) = summary_service(vec![Some(WRITTEN.to_string())]).await;
    let (state, root) = state_with(&w, &url);
    let slot: ActiveCallSlot = Default::default();
    ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await;
    let s = w.call_again("hold").await;
    answers(&slot, &s).await;
    agree_move(&s, &on(4, 10), &on(5, 11)).await;
    let slot = back_at_once(&state, slot, CALLER).await;
    let again = w.call_again("hold").await;
    answers(&slot, &again).await;
    let mut call = slot.lock().await.take().unwrap();
    call.push_event("persona_ai_fail_hangup");
    let mut record = state.calls.finalize(call, "ended").await;
    record.tts_bytes = 1;
    let now = Arc::new(std::sync::Mutex::new("對方：喂？\n".to_string()));
    ai_talk_tg_summary_now(&state, &record, now, Some(again.book.clone()), call_snap::for_this_call());
    until("the notes", async || state.calls.load_notes(&record.id).await.is_some()).await;
    until("all is seen to", async || !state.calls.wrapping_up()).await;
    assert_eq!(standing(&w).await, vec![(on(4, 10), "booked".to_string()), (on(5, 11), "pending".to_string())]);
    let a = w.store.get(&had.id).await.unwrap().appointment.unwrap();
    assert!(a.caller_notes.is_empty(), "{:?}", a.caller_notes);
    let _ = std::fs::remove_dir_all(root);
}

/// Whoever rings without a number may be anybody: the call before ends by itself, with its
/// own words, summary, recording and appointment, whether its connection is known to be
/// gone by then or not, and the one after has nothing of it.
#[tokio::test]
async fn two_hidden_callers_in_a_row_are_two_calls() {
    let said = ["接聽：喂，你好\n對方：我想約時間剪頭髮\n接聽：好，幫您記下了\n", "接聽：喂，你好\n對方：我想約時間染頭髮\n接聽：好，幫您記下了\n"];
    let words = ["剪頭髮", "染頭髮"];
    for dropped in [true, false] {
        for mode in ["notes", "hold"] {
            let name = format!("dropped={dropped} {mode}");
            let w = world("rw").await;
            let (url, asked) = summary_service(vec![Some(WRITTEN.to_string()); 2]).await;
            let (state, root) = state_with(&w, &url);
            state.settings_store.apply_patch(&json!({ "appointment_calendar": mode != "notes" })).unwrap();
            let mut rt = settings("hold");
            rt.appointment_calendar = mode != "notes";
            let starts = [on(2, 10), on(3, 11)];
            let mut slots: Vec<ActiveCallSlot> = Vec::new();
            let mut ids: Vec<String> = Vec::new();
            for n in 0..2 {
                let slot: ActiveCallSlot = Default::default();
                assert_eq!(ensure_active_call(&state, &slot, PHONE, "", 16_000, "active").await, EnsureCall::Started, "{name}");
                let s = if mode == "notes" { appointments::ApptSession::for_call(&rt, "").unwrap() } else { w.call_with(&rt, "").await };
                let text = Arc::new(std::sync::Mutex::new(said[n].to_string()));
                live_text::started(PHONE, &text);
                {
                    let mut call = slot.lock().await;
                    let call = call.as_mut().unwrap();
                    call.set_ai_segment_active(true);
                    call.said_into(text.clone());
                    s.book.spoken_into(text.clone());
                    call.set_appointments(s.book.clone());
                    call.write_tts(&[1; 64_000]);
                    ids.push(call.id.clone());
                }
                agree(&s, &starts[n]).await;
                assert_eq!((s.book.goes_on(), s.book.outcomes().len()), (false, 1), "{name}");
                if n == 0 && dropped {
                    let mut call = slot.lock().await.take().unwrap();
                    call.left(text, true);
                    state.call_reattach.park(PHONE, "", call).await;
                }
                slots.push(slot);
            }
            assert_ne!(ids[0], ids[1], "{name}");
            // The first is read while the second goes on.
            until("the first is read", async || state.calls.load_notes(&ids[0]).await.is_some() && !state.calls.wrapping_up()).await;
            assert!(slots[0].lock().await.is_none() && slots[1].lock().await.is_some(), "{name}");
            assert_eq!(standing(&w).await, vec![(starts[0].clone(), "pending".to_string())], "{name}");
            assert_eq!(state.calls.get(&ids[1]).await.unwrap().ended_at, None, "{name}: the second goes on");
            let call = slots[1].lock().await.take().unwrap();
            state.call_reattach.forget(PHONE, "", &call.id).await;
            let (book, text) = (call.appointment_book(), Arc::new(std::sync::Mutex::new(said[1].to_string())));
            let record = state.calls.finalize(call, "ended").await;
            ai_talk_tg_summary_now(&state, &record, text, book, call_snap::for_this_call());
            until("the second is read", async || state.calls.load_notes(&ids[1]).await.is_some() && !state.calls.wrapping_up()).await;
            let mut audio = Vec::new();
            for n in 0..2 {
                let notes = state.calls.load_notes(&ids[n]).await.unwrap();
                let sent = asked.lock().unwrap()[n]["messages"][1]["content"].as_str().unwrap().to_string();
                for text in [&notes.dialogue, &sent] {
                    assert!(text.contains(words[n]) && !text.contains(words[1 - n]), "{name} {n}: {text}");
                }
                assert_eq!(notes.appointment.unwrap().each().iter().map(|a| a.start.clone()).collect::<Vec<_>>(), vec![starts[n].clone()], "{name} {n}");
                let record = state.calls.get(&ids[n]).await.unwrap();
                assert!(record.ended_at.is_some() && !record.went_on, "{name} {n}");
                audio.push(record.audio_path.unwrap());
            }
            assert_ne!(audio[0], audio[1], "{name}: a recording each");
            assert_eq!((standing(&w).await.len(), told(&w).await), (2, vec![1, 1]), "{name}");
            assert!(state.calls.after_calls().await.is_empty() && left_on_disk(&state) == 0, "{name}");
            let _ = std::fs::remove_dir_all(root);
        }
    }
}

/// The line drops and the caller rings again within seconds, first without a number: a
/// record of its own by the time that comes. The call before is over then, with its own
/// words, summary and appointment, whether its connection is known to be gone or not, and
/// the one going on is still found under the number.
#[tokio::test]
async fn a_number_that_comes_late_ends_the_call_before() {
    for gone in [true, false] {
        let w = world("rw").await;
        let (url, _) = summary_service(vec![Some(WRITTEN.to_string())]).await;
        let (state, root) = state_with(&w, &url);
        let first: ActiveCallSlot = Default::default();
        ensure_active_call(&state, &first, PHONE, CALLER, 16_000, "active").await;
        let s = w.call("hold").await;
        let text = Arc::new(std::sync::Mutex::new(SAID.to_string()));
        live_text::started(PHONE, &text);
        let before = {
            let mut slot = first.lock().await;
            let call = slot.as_mut().unwrap();
            call.set_ai_segment_active(true);
            call.said_into(text.clone());
            s.book.spoken_into(text.clone());
            call.set_appointments(s.book.clone());
            call.write_tts(&[1; 64_000]);
            call.id.clone()
        };
        agree(&s, &on(2, 10)).await;
        drop(s);
        if gone {
            let mut call = first.lock().await.take().unwrap();
            call.left(text, true);
            state.call_reattach.park(PHONE, CALLER, call).await;
        }

        let slot: ActiveCallSlot = Default::default();
        assert_eq!(ensure_active_call(&state, &slot, PHONE, "", 16_000, "ringing").await, EnsureCall::Started, "gone={gone}");
        let now = slot.lock().await.as_ref().unwrap().id.clone();
        for _ in 0..2 {
            assert_eq!(ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await, EnsureCall::Existing, "gone={gone}");
        }
        until("the call before is read", async || state.calls.load_notes(&before).await.is_some() && !state.calls.wrapping_up()).await;
        assert!(first.lock().await.is_none(), "gone={gone}");
        assert_eq!(standing(&w).await, vec![(on(2, 10), "pending".to_string())], "gone={gone}");
        let ended = async |id: &str| state.calls.get(id).await.unwrap().ended_at.is_some();
        assert_eq!((ended(&before).await, ended(&now).await), (true, false), "gone={gone}");
        assert!(state.call_reattach.take_parked_by_id(&before).await.is_none(), "gone={gone}: not once more");
        assert_eq!(state.call_reattach.steal(PHONE, CALLER).await.map(|c| c.id.clone()), Some(now), "gone={gone}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Without a number the record still goes on where it is the same call: one that only rang
/// so far, or one the AI placed itself. One with a number does as before.
#[tokio::test]
async fn a_hidden_number_goes_on_with_a_call_that_is_the_same_one() {
    for (caller, status, event, same) in [
        ("", "ringing", None, true),
        ("", "active", Some("ai_callback"), true),
        ("", "active", Some("ai_errand"), true),
        (CALLER, "active", None, true),
        ("", "active", None, false),
    ] {
        let w = world("rw").await;
        let (state, root) = state_with(&w, "");
        let slot: ActiveCallSlot = Default::default();
        assert_eq!(ensure_active_call(&state, &slot, PHONE, caller, 16_000, status).await, EnsureCall::Started);
        let mut call = slot.lock().await.take().unwrap();
        event.iter().for_each(|e| call.push_event(e));
        let id = call.id.clone();
        state.call_reattach.park(PHONE, caller, call).await;
        let slot: ActiveCallSlot = Default::default();
        let ensured = ensure_active_call(&state, &slot, PHONE, caller, 16_000, "active").await;
        let name = format!("{caller:?} {status} {event:?}");
        assert_eq!(ensured, if same { EnsureCall::Reattached } else { EnsureCall::Started }, "{name}");
        assert_eq!(slot.lock().await.as_ref().unwrap().id == id, same, "{name}");
        until("the ends are seen to", async || !state.calls.wrapping_up()).await;
        assert_eq!(state.calls.get(&id).await.unwrap().ended_at.is_none(), same, "{name}");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Lost a second time before the AI answered again, a call ends with the talk it had.
#[tokio::test]
async fn a_connection_lost_again_before_the_ai_answered_keeps_the_talk() {
    let w = world("rw").await;
    let (state, root) = state_with(&w, "");
    let mut call = state.calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    let texts: [Arc<std::sync::Mutex<String>>; 3] = Default::default();
    for (n, in_talk, given) in [(0, true, 0), (1, false, 0), (2, true, 2)] {
        call.said_into(texts[n].clone());
        call.left(texts[n].clone(), in_talk);
        let (words, talked) = call.at_end();
        assert!(Arc::ptr_eq(&words, &texts[given]) && talked, "{n}");
    }
    let _ = std::fs::remove_dir_all(root);
}

/// The line drops twice within the wait for the first drop, so the end may come with the
/// words of any of the parts: they read in the order they were said, each once.
#[tokio::test]
async fn the_words_of_a_call_that_dropped_twice_stay_in_order() {
    let parts = [
        ("我想約時間剪頭髮", "接聽：喂，你好\n對方：我想約時間剪頭髮\n接聽：好，幫您記下了\n"),
        ("我還想問停車", "接聽：喂？\n對方：剛剛斷線了，我還想問停車\n接聽：門口可以停\n"),
        ("又斷了", "接聽：喂？\n對方：又斷了，先這樣，掰掰\n"),
    ];
    // (sessions that answered, the part whose words the end comes with)
    for (sessions, given) in [(2, 0), (2, 1), (2, 2), (3, 0), (3, 1), (3, 2)] {
        let name = format!("sessions={sessions} given={given}");
        let w = world("rw").await;
        let (url, asked) = summary_service(vec![Some(WRITTEN.to_string())]).await;
        let (state, root) = state_with(&w, &url);
        let texts = parts.map(|(_, said)| Arc::new(std::sync::Mutex::new(said.to_string())));
        let mut slot: ActiveCallSlot = Default::default();
        ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await;
        for (n, text) in texts.iter().enumerate() {
            if n > 0 {
                slot = back_at_once(&state, slot, CALLER).await;
            }
            if n < sessions {
                let s = w.call("hold").await;
                s.book.spoken_into(text.clone());
                answers(&slot, &s).await;
                if n == 0 {
                    agree(&s, &on(2, 10)).await;
                }
            }
        }
        let call = slot.lock().await.take().unwrap();
        let book = call.appointment_book();
        let mut record = state.calls.finalize(call, "ended").await;
        record.tts_bytes = 1;
        ai_talk_tg_summary_now(&state, &record, texts[given].clone(), book, call_snap::for_this_call());
        until("the notes", async || state.calls.load_notes(&record.id).await.is_some()).await;
        until("all is seen to", async || !state.calls.wrapping_up()).await;
        let sent = asked.lock().unwrap()[0]["messages"][1]["content"].as_str().unwrap().to_string();
        let dialogue = state.calls.load_notes(&record.id).await.unwrap().dialogue;
        let spoken = &parts[..sessions.max(given + 1)];
        for text in [&sent, &dialogue] {
            let at: Vec<_> = spoken.iter().map(|(words, _)| text.find(words)).collect();
            assert!(at.iter().all(Option::is_some) && at.is_sorted(), "{name}: {at:?} {text}");
            assert!(spoken.iter().all(|(words, _)| dialogue.matches(words).count() == 1), "{name}: {dialogue}");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A time changed since its task was made is one that has no task yet.
#[tokio::test]
async fn a_task_of_another_time_does_not_count_for_what_was_agreed() {
    let w = world("rw").await;
    let (state, root) = state_with(&w, "");
    let s = w.call("hold").await;
    agreed(&s, 1).await;
    let record = ended(&state, &s, &[], None).await;
    let agreed = record.appointment.clone().unwrap();
    state.calls.after_call_tasks(&record.id, vec!["task".into()]).await;
    for (start, has) in [(agreed.start.clone(), true), (on(2, 13), false)] {
        let now = appointments::Appointment { start: start.clone(), ..agreed.clone() };
        state.calls.keep_after_call(&record.id, Some(now), SAID.into()).await;
        assert_eq!(state.calls.after_calls().await[0].1.tasks.is_some(), has, "{start}");
    }
    let _ = std::fs::remove_dir_all(root);
}

/// A line that dropped before anything was agreed on: as before, each part by itself.
#[tokio::test]
async fn a_line_that_dropped_with_nothing_agreed_starts_over() {
    let w = world("rw").await;
    let (url, _) = summary_service(vec![Some(WRITTEN.to_string())]).await;
    let (state, root) = state_with(&w, &url);
    let slot: ActiveCallSlot = Default::default();
    ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await;
    let s = w.call("hold").await;
    s.book.follow(Arc::new(std::sync::Mutex::new("對方：喂？".to_string())));
    slot.lock().await.as_mut().unwrap().set_appointments(s.book.clone());
    let call = slot.lock().await.take().unwrap();
    state.call_reattach.park(PHONE, CALLER, call).await;
    let slot: ActiveCallSlot = Default::default();
    assert_eq!(ensure_active_call(&state, &slot, PHONE, CALLER, 16_000, "active").await, EnsureCall::Reattached);
    let again = w.call("hold").await;
    slot.lock().await.as_mut().unwrap().set_appointments(again.book.clone());
    let call = slot.lock().await.take().unwrap();
    let record = state.calls.finalize(call, "ended").await;
    assert!(record.appointment.is_none() && left_on_disk(&state) == 0);
    assert!(w.store.list(0).await.is_empty());
    let _ = std::fs::remove_dir_all(root);
}
