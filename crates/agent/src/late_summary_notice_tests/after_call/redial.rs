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
    assert_eq!(standing(&w).await, vec![(on(2, 10), "pending".to_string())]);
    assert_eq!((w.cal.lock().unwrap().texts.len(), told(&w).await, w.cal.lock().unwrap().events.len()), (0, vec![0], 0));
    go.add_permits(1);
    until("the notes", async || state.calls.load_notes(&record.id).await.is_some()).await;
    until("all is seen to", async || !state.calls.wrapping_up()).await;
    assert_eq!((standing(&w).await, told(&w).await, w.cal.lock().unwrap().events.len()), (vec![(on(2, 10), "pending".to_string())], vec![1], 0));
    assert!(state.calls.load_notes(&record.id).await.unwrap().appointment.is_some());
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
