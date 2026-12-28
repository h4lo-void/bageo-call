// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The line drops in the middle and the same caller is back at once: a new session
//! goes on with what the one before had come to.

use super::*;

/// The new session of the call, which counts the talk from nothing again.
struct Back {
    c: Call,
    talk: StdMutex<Talk>,
}

impl Back {
    async fn new(mut c: Call, rt: &RuntimeSettings) -> Self {
        let old = c.s.book.clone();
        let s = c.w.call_with(rt, CALLER).await;
        old.line_dropped();
        assert!(old.goes_on());
        s.book.go_on_from(&old);
        c.text = Arc::default();
        s.book.follow(c.text.clone());
        c.s = s;
        let back = Self { c, talk: StdMutex::new(Talk { lang: Some(Lang::ZhTw), ..Default::default() }) };
        back.ai("喂，你好");
        back
    }

    fn talk(&self) -> Talk {
        *self.talk.lock().unwrap()
    }

    fn ai(&self, line: &str) {
        self.c.put("接聽", line);
        self.talk.lock().unwrap().ai += 1;
        self.c.s.book.note_talk(self.talk());
    }

    fn caller(&self, line: &str) {
        self.c.put("對方", line);
        {
            let mut t = self.talk.lock().unwrap();
            t.ai_at_caller = t.ai;
            t.caller += 1;
        }
        self.c.s.book.note_talk(self.talk());
        self.c.s.book.heard(line, &self.talk());
    }

    async fn run(&self, name: &str, args: Value) -> Value {
        self.c.s.run_tool_unless(&call_of(name, args), &AtomicBool::new(false), &self.talk()).await
    }

    fn standing(&self) -> Vec<String> {
        self.c.left().into_iter().map(|a| a.start).collect()
    }
}

/// Ten o'clock is booked, and the line drops.
async fn booked_and_dropped(at: &str) -> Back {
    let rt = usual("direct");
    let c = Call::new(world("rw").await, &rt, Lang::ZhTw).await;
    c.caller("我想約時間。");
    c.books(at).await;
    Back::new(c, &rt).await
}

#[tokio::test]
async fn what_was_booked_before_can_be_moved_or_taken_off() {
    let (at, to) = (next(Weekday::Tue, 10), next(Weekday::Tue, 13));
    let b = booked_and_dropped(&at).await;
    assert_eq!(b.standing(), vec![at.clone()]);
    b.caller(&format!("剛剛斷線了，我想把{}的改到{}。", say(&at, Lang::ZhTw), say(&to, Lang::ZhTw)));
    b.ai(&format!("請問是要改到{}嗎？", say(&to, Lang::ZhTw)));
    b.caller("對，沒錯。");
    let v = b.run(PROPOSE, json!({ "start": to, "confirmed_by_caller": true, "replaces_previous": true })).await;
    assert_eq!(v["status"], "booked", "{v}");
    b.c.over().await;
    assert_eq!((b.standing(), b.c.w.events()), (vec![to.clone()], vec![to]));

    let b = booked_and_dropped(&at).await;
    b.caller("剛剛約的那個我要取消。");
    b.ai(&format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
    b.caller("對，取消。");
    let v = b.run(PROPOSE, json!({ "start": at, "withdraw": true, "confirmed_by_caller": true })).await;
    assert_eq!(v["status"], "withdrawn", "{v}");
    b.c.over().await;
    assert!(b.standing().is_empty() && b.c.w.events().is_empty());
}

/// Back only to say goodbye, or booked once more: there once.
#[tokio::test]
async fn what_was_booked_before_is_there_once() {
    let at = next(Weekday::Tue, 10);
    for again in [false, true] {
        let b = booked_and_dropped(&at).await;
        if again {
            b.caller("我要約時間。");
            b.ai(&format!("請問是要約{}嗎？", say(&at, Lang::ZhTw)));
            b.caller("對，沒錯。");
            let v = b.run(PROPOSE, json!({ "start": at, "confirmed_by_caller": true, "replaces_previous": false })).await;
            assert_eq!(v["status"], "booked", "{v}");
        }
        b.caller("那就這樣，謝謝，掰掰。");
        b.c.over().await;
        assert_eq!((b.standing(), b.c.w.events(), b.c.w.cal.lock().unwrap().asked("book")), (vec![at.clone()], vec![at.clone()], 1), "{again}");
    }
}

/// They had an appointment from before the call. What they had done with it, or had
/// said yes to and the model did not get to, holds; the text about it goes out once.
#[tokio::test]
async fn a_change_made_or_agreed_to_before_the_drop_holds() {
    let (at, to) = (next(Weekday::Tue, 10), next(Weekday::Wed, 11));
    let question = format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw));
    let new = format!("請問是要改到{}，對嗎？", say(&to, Lang::ZhTw));
    for (case, lines, events) in [
        ("cancel agreed", ["我想取消預約。", &question, "對，取消。"], vec![]),
        ("moved", ["我想改時間。", &new, "對，沒錯。"], vec![to.clone()]),
    ] {
        let c = Call::again(&at, Lang::ZhTw).await;
        let (texting, calls) = (c.w.texting("direct").await, c.w.calls());
        c.goes(&lines);
        if case == "moved" {
            let v = changes::manage(&c.s, "reschedule", json!({ "new_start": to, "confirmed_by_caller": true })).await;
            assert_eq!(v["status"], "moved", "{v}");
        }
        let b = Back::new(c, &usual("direct")).await;
        b.caller("喂？剛剛斷線了，那就這樣，掰掰。");
        b.c.over().await;
        assert_eq!((b.c.w.events(), b.c.w.store.list(0).await.len()), (events, 1), "{case}");
        for _ in 0..2 {
            b.c.w.owner(&texting, &calls).text_changes(&Client::new(), &b.c.s.book).await;
        }
        assert_eq!(b.c.w.texts().len(), 1, "{case}");
    }
}

/// A time that was only kept stays kept while the two sessions change over, and nobody
/// else gets it.
#[tokio::test]
async fn a_time_kept_before_the_drop_is_nobody_elses() {
    let at = next(Weekday::Tue, 10);
    let rt = usual("hold");
    let c = Call::new(world("rw").await, &rt, Lang::ZhTw).await;
    c.caller("我想約時間。");
    c.ai(&format!("請問是要約{}嗎？", say(&at, Lang::ZhTw)));
    c.caller("對，沒錯。");
    let v = propose(&c.s, &at, json!({ "confirmed_by_caller": true })).await;
    assert_eq!(v["held"], true, "{v}");
    let b = Back::new(c, &rt).await;
    assert_eq!(b.c.w.held(), vec![at.clone()]);
    let other = b.c.w.call_with(&settings("hold"), "0912000002").await;
    assert_eq!(check(&other, json!({ "start": at })).await["free"], false);
    b.c.over().await;
    assert_eq!(brief(&b.c.left()).len(), 1);
}

/// The calendar answers a write only after the line has dropped: it is not lost.
#[tokio::test]
async fn a_write_under_way_when_the_line_drops_is_waited_for() {
    let at = next(Weekday::Tue, 10);
    let rt = usual("direct");
    let c = Call::new(world("rw").await, &rt, Lang::ZhTw).await;
    let old = c.s.book.clone();
    let running = old.start_proposal();
    let b = Back::new(c, &rt).await;
    assert!(b.standing().is_empty());
    let appt = Appointment { start: at.clone(), end: at.clone(), status: PENDING.into(), ..Default::default() };
    assert!(old.record(appt));
    drop(running);
    b.c.s.book.settled(TOOL_WAIT).await;
    assert_eq!(b.standing(), vec![at]);
}

/// The new session has not heard the part before: it is told what came of it, that nobody
/// said this to it, and nothing of anybody else's.
#[tokio::test]
async fn the_ai_is_told_what_the_part_before_came_to() {
    let (at, theirs) = (next(Weekday::Tue, 10), next(Weekday::Wed, 11));
    for (mode, stands) in [("direct", "booked"), ("hold", "still to be accepted")] {
        let (w, rt) = (world("rw").await, usual(mode));
        let other = w.call_with(&settings("direct"), "0912000002").await;
        agree(&other, &theirs).await;
        let c = Call::new(w, &rt, Lang::ZhTw).await;
        assert_eq!(c.s.line_back_note(), None, "{mode}: nothing dropped");
        c.caller("我想約時間。");
        c.ai(&format!("請問是要約{}嗎？", say(&at, Lang::ZhTw)));
        c.caller("對，沒錯。");
        propose(&c.s, &at, json!({ "confirmed_by_caller": true, "replaces_previous": false })).await;
        let b = Back::new(c, &rt).await;
        let note = b.c.s.line_back_note().unwrap();
        let line = note.lines().find(|l| l.contains(&at)).unwrap_or_else(|| panic!("{mode}: {note}"));
        assert!(line.contains(stands) && line.contains(&say(&at, Lang::ZhTw)), "{mode}: {line}");
        assert!(note.starts_with("[System note, not said by the caller]") && note.contains("never read it out"), "{note}");
        assert!(!note.contains(&theirs) && !note.contains("0912"), "{mode}: {note}");
        // Taken off since, it says that.
        b.caller("剛剛約的那個我要取消。");
        b.ai(&format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
        b.caller("對，取消。");
        let v = b.run(PROPOSE, json!({ "start": at, "withdraw": true, "confirmed_by_caller": true })).await;
        assert_eq!(v["status"], "withdrawn", "{v}");
        let note = b.c.s.line_back_note().unwrap();
        assert!(note.lines().any(|l| l.contains(&at) && l.contains("cancelled")) && !note.contains(stands), "{mode}: {note}");
        b.c.s.book.discard();
        assert_eq!(b.c.s.line_back_note(), None, "{mode}: a sales / scam call");
    }
}

/// What was done with an appointment from before the call is told too.
#[tokio::test]
async fn the_ai_is_told_of_changes_made_before_the_drop() {
    let (at, to) = (next(Weekday::Tue, 10), next(Weekday::Wed, 11));
    let c = Call::again(&at, Lang::ZhTw).await;
    c.goes(&["我想改時間。", &format!("請問是要改到{}，對嗎？", say(&to, Lang::ZhTw)), "對，沒錯。"]);
    let v = changes::manage(&c.s, "reschedule", json!({ "new_start": to, "confirmed_by_caller": true })).await;
    assert_eq!(v["status"], "moved", "{v}");
    let b = Back::new(c, &usual("direct")).await;
    let note = b.c.s.line_back_note().unwrap();
    assert!(note.lines().any(|l| l.contains(&to) && l.contains(&say(&at, Lang::ZhTw)) && l.contains("moved")), "{note}");
}

/// No calendar, or no number: there is no note.
#[tokio::test]
async fn without_a_calendar_or_a_number_the_ai_is_told_nothing() {
    let at = next(Weekday::Tue, 10);
    let w = world("rw").await;
    for (caller, calendar) in [(CALLER, true), (CALLER, false), ("", true)] {
        let session = async || if calendar { w.call_with(&settings("hold"), caller).await } else { ApptSession::for_call(&settings("hold"), caller).unwrap() };
        let old = session().await;
        agree(&old, &at).await;
        old.book.line_dropped();
        let new = session().await;
        new.book.go_on_from(&old.book);
        assert_eq!(new.line_back_note().is_some(), calendar && !caller.is_empty(), "{caller} {calendar}");
        new.book.discard();
    }
}
/// They rang in time, and the line dropped until just past the deadline: it is the first
/// part of the call that counts, whether or not that had come to anything.
#[tokio::test]
async fn deadline_counts_from_before_the_line_dropped() {
    let at = next(Weekday::Mon, 10);
    let minutes = deadline(&at, true) + 1;
    let earlier = || Some(chrono::Local::now().naive_local() - chrono::Duration::minutes(5));
    for dropped in [true, false] {
        let c = rings(&at, "direct", minutes).await;
        let b = if dropped {
            c.s.book.book().began = earlier();
            c.caller("我想取消預約。");
            Back::new(c, &with_deadline("direct", minutes)).await
        } else {
            Back { c, talk: StdMutex::default() }
        };
        b.caller("我要取消預約。");
        b.ai(&format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
        b.caller("對，取消。");
        let v = b.run(MANAGE, json!({ "action": "cancel", "confirmed_by_caller": true })).await;
        assert_eq!(v["status"], if dropped { "cancelled" } else { "owner_decides" }, "{v}");
        b.c.over().await;
        assert_eq!(b.c.w.events().is_empty(), dropped);
    }
    // Nothing had been said yet: the sessions share only the call.
    let w = world("rw").await;
    let calls = w.calls();
    let (old, new) = (w.call("direct").await, w.call("direct").await);
    old.book.book().began = earlier();
    let mut call = calls.start(PHONE, CALLER, 16_000, "active").await.unwrap();
    call.set_appointments(old.book.clone());
    call.line_back();
    call.set_appointments(new.book.clone());
    assert!(!new.book.goes_on());
    assert_eq!(new.began(), old.began());
}

/// Told that they want it off after the deadline, the owner reads nothing of it any more
/// once the caller, back after the drop, leaves it as it was: said to the model or only said.
#[tokio::test]
async fn deadline_wish_is_taken_back_after_the_line_dropped() {
    let at = next(Weekday::Mon, 10);
    for tool in [true, false] {
        let minutes = deadline(&at, true);
        let c = rings(&at, "direct", minutes).await;
        c.caller("我想取消預約。");
        assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "owner_decides");
        assert_eq!(marked(&c.prior().await.1), (true, "late"));
        let b = Back::new(c, &with_deadline("direct", minutes)).await;
        b.ai("您的預約要取消嗎？");
        b.caller("那算了，不要取消。");
        if tool {
            b.run(MANAGE, json!({ "action": "keep" })).await;
            assert_eq!(marked(&b.c.prior().await.1), (false, ""), "at once");
        }
        b.c.over().await;
        assert_eq!((marked(&b.c.prior().await.1), b.c.w.events()), ((false, ""), vec![at.clone()]), "tool={tool}");
    }
}

/// The call goes on, is another one, or is back after its line dropped.
enum Line {
    On(Call),
    Back(Back),
}

impl Line {
    fn call(&self) -> &Call {
        match self {
            Line::On(c) => c,
            Line::Back(b) => &b.c,
        }
    }

    fn ai(&self, line: &str) {
        match self {
            Line::On(c) => c.ai(line),
            Line::Back(b) => b.ai(line),
        }
    }

    fn caller(&self, line: &str) {
        match self {
            Line::On(c) => c.caller(line),
            Line::Back(b) => b.caller(line),
        }
    }

    async fn manage(&self, action: &str, mut args: Value) -> Value {
        match self {
            Line::On(c) => changes::manage(&c.s, action, args).await,
            Line::Back(b) => {
                args["action"] = json!(action);
                b.run(MANAGE, args).await
            }
        }
    }

    /// The AI asks whether to move it to `to`; `yes`: they say so.
    async fn asks_about(&self, to: &str, yes: bool) -> Value {
        self.caller("那我想改時間。");
        self.ai(&format!("要改到{}嗎？", say(to, Lang::ZhTw)));
        if yes {
            self.caller("好，沒問題。");
            return self.manage("reschedule", json!({ "new_start": to, "confirmed_by_caller": true })).await;
        }
        self.manage("reschedule", json!({ "new_start": to })).await
    }
}

/// They want it off after the deadline, and go on in every way there is, on that call, on
/// another one or back after the drop: what the owner's page shows of it, the new time that
/// waits, and what the owner was told, by title. Only one who leaves it as it is, or says
/// yes to a new time, does not want it off any more.
#[tokio::test]
async fn deadline_wish_whatever_comes_after_it() {
    let (at, to) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    const OFF: &str = "對方想取消";
    const STAYS: &str = "已保留預約";
    // (what they do after it, what the page shows, the new time that waits, the notices)
    let rows: [(&str, &str, &str, &[&str]); 10] = [
        ("nothing", OFF, "", &[OFF]),
        ("keep", "", "", &[OFF, STAYS]),
        ("keep, only said", "", "", &[OFF, STAYS]),
        ("another time", OFF, "not confirmed", &[OFF]),
        ("a taken time", OFF, "", &[OFF]),
        ("a new time", "", "confirmed", &[OFF]),
        ("another time, then off", OFF, "", &[OFF]),
        ("a new time, then off", OFF, "", &[OFF, OFF]),
        ("a new time, then only said off", OFF, "", &[OFF, OFF]),
        ("keep, then off", OFF, "", &[OFF, STAYS, OFF]),
    ];
    let mut wrong = Vec::new();
    for how in ["same call", "redial", "line back"] {
        for (what, page, new, told) in rows {
            let rt = with_deadline("direct", deadline(&at, true));
            let c = rings(&at, "direct", deadline(&at, true)).await;
            c.caller("我想取消預約。");
            assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "owner_decides");
            c.ai("這要由主人決定，我會轉達。");
            let mut tags = vec![c.s.tag.clone()];
            let l = match how {
                "same call" => Line::On(c),
                "redial" => {
                    c.over().await;
                    Line::On(Call::new(c.w, &rt, Lang::ZhTw).await)
                }
                _ => Line::Back(Back::new(c, &rt).await),
            };
            tags.push(l.call().s.tag.clone());
            tags.dedup();
            match what {
                "keep" | "keep, then off" => {
                    l.caller("那算了，不要取消。");
                    l.manage("keep", json!({})).await;
                }
                "keep, only said" => l.caller("那算了，不要取消。"),
                "another time" | "another time, then off" => drop(l.asks_about(&to, false).await),
                "a taken time" => {
                    let end = to.replace("T11", "T12");
                    l.call().w.cal.lock().unwrap().events.push(("somebody".into(), 77, to.clone(), end));
                    let v = l.asks_about(&to, false).await;
                    assert_eq!(v["error"], "not_available", "{how} {what}: {v}");
                }
                "a new time" | "a new time, then off" | "a new time, then only said off" => drop(l.asks_about(&to, true).await),
                _ => {}
            }
            if what.ends_with("off") {
                l.ai("好的。");
                l.caller("還是幫我取消預約好了。");
                if !what.contains("only said") {
                    l.manage("cancel", json!({})).await;
                }
            }
            let c = l.call();
            c.over().await;
            c.w.tasks_of(&c.s, CALLER).await;
            let (rt, calls) = (later_rt(c, 0).await, c.w.calls());
            let list = c.w.owner(&rt, &calls).bookings().await;
            let b = row(&list, &c.prior().await.0).clone();
            let shown = match (b["cancel_asked"].as_bool(), b["cancel_why"].as_str(), b["can"]["keep"].as_bool()) {
                (Some(true), Some("late"), Some(true)) => OFF,
                (Some(false), Some(""), Some(false)) => "",
                _ => "neither",
            };
            let waits: Vec<&str> = list["bookings"].as_array().unwrap().iter().filter(|b| b["state"] == "change").map(|b| if b["time_unconfirmed"] == true { "not confirmed" } else { "confirmed" }).collect();
            let got: Vec<String> = CHANGE_NOTICES.lock().unwrap().iter().filter(|(tag, ..)| tags.contains(tag)).map(|(_, title, _)| title.clone()).collect();
            // On another call nothing is known of what they do not say to the AI's function.
            let (page, told) = if (how, what) == ("redial", "keep, only said") { (OFF, &[OFF][..]) } else { (page, told) };
            println!("{how} | {what} | page: {shown:?} | new time: {waits:?} | notices: {got:?}");
            if (shown, waits.join("+").as_str()) != (page, new) || got != told || b["state"] != "booked" {
                wrong.push(format!("{how} | {what}: page {shown:?}, new time {waits:?}, notices {got:?}, state {}", b["state"]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same with no deadline, where the owner decides on each: the new time they went on to
/// ask for is not lost to what they said first.
#[tokio::test]
async fn a_new_time_after_a_wish_to_cancel_waits_for_the_owner() {
    let (at, to) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for off_again in [false, true] {
        let c = rings(&at, "hold", 0).await;
        c.caller("我想取消預約。");
        assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "confirm_first");
        c.ai(&format!("要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
        let l = Line::On(c);
        l.asks_about(&to, true).await;
        if off_again {
            l.ai("好的。");
            l.caller("還是幫我取消預約好了。");
        }
        let c = l.call();
        c.over().await;
        c.w.tasks_of(&c.s, CALLER).await;
        let a = c.prior().await.1;
        assert_eq!((new_times(c).await.len(), a.cancel_asked), (usize::from(!off_again), off_again), "{a:?}");
    }
}

/// One set in the part before the drop is taken off however close it is.
#[tokio::test]
async fn deadline_not_for_one_set_before_the_line_dropped() {
    let at = next(Weekday::Tue, 10);
    let rt = with_deadline("direct", 43_200);
    let c = Call::new(world("rw").await, &rt, Lang::ZhTw).await;
    c.caller("我想約時間。");
    c.books(&at).await;
    let b = Back::new(c, &rt).await;
    b.caller("剛剛約的那個我要取消。");
    b.ai(&format!("請問是要取消{}的預約嗎？", say(&at, Lang::ZhTw)));
    b.caller("對，取消。");
    b.c.over().await;
    assert!(b.c.w.events().is_empty() && b.standing().is_empty());
}