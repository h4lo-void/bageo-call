// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tomorrow at ten", and the model sends the date of today: seen on simulated calls
//! early in the morning, when the UTC day is still the one before. Nothing is looked
//! up or set for a date the caller did not name.

use super::*;

struct Call {
    w: World,
    s: ApptSession,
    text: Arc<StdMutex<String>>,
}

impl Call {
    /// A call at `now` (local time).
    async fn at(now: &str) -> Self {
        Self::to(world("rw").await, now, "direct").await
    }

    async fn to(w: World, now: &str, accept: &str) -> Self {
        let mut rt = settings(accept);
        rt.shop_mode = false;
        rt.appointment_caller_changes = true;
        let s = w.call_with(&rt, CALLER).await;
        let text: Arc<StdMutex<String>> = Arc::default();
        s.book.follow(text.clone());
        let c = Self { w, s, text };
        c.it_is(now);
        c.s.book.book().began = parse_local(now);
        c.ai("Hello?");
        c
    }

    fn it_is(&self, now: &str) {
        let local = parse_local(now).unwrap().and_local_timezone(chrono::Local).unwrap();
        *self.s.clock.lock().unwrap() = Some(local.to_utc());
    }

    fn ai(&self, line: &str) {
        self.text.lock().unwrap().push_str(&format!("\n接聽：{line}"));
        self.s.book.book().talk.ai += 1;
    }

    fn caller(&self, line: &str) {
        self.text.lock().unwrap().push_str(&format!("\n對方：{line}"));
        let talk = {
            let mut b = self.s.book.book();
            b.talk.ai_at_caller = b.talk.ai;
            b.talk.caller += 1;
            b.talk
        };
        self.s.book.heard(line, &talk);
    }

    async fn runs(&self, name: &str, args: Value) -> Value {
        let talk = self.s.book.book().talk;
        self.s.run_tool_unless(&call_of(name, args), &AtomicBool::new(false), &talk).await
    }

    async fn checks(&self, start: &str) -> Value {
        self.runs(CHECK, json!({ "start": start })).await
    }

    async fn sets(&self, start: &str) -> Value {
        self.runs(PROPOSE, json!({ "start": start, "title": "Table", "confirmed_by_caller": true, "moves_earlier": false })).await
    }

    fn nothing_set(&self) -> bool {
        self.w.events().is_empty() && self.s.book.outcomes().is_empty()
    }
}

fn is_sent_back(v: &Value, right: &str) -> bool {
    v["error"] == "day_mismatch" && v["right_date"] == right && v["hint"].as_str().is_some_and(|h| h.contains(right) && !h.contains('{')) && v.get("say").is_none()
}

/// A Tuesday, at seven in the morning.
const NOW: &str = "2030-12-24T07:03";

/// The Spanish and the German call, and the same in other languages.
const TOMORROW: [&str; 10] = [
    "Entiendo, no se preocupe. Oiga, ¿podríamos reservar mesa para mañana a las 10? Muchas gracias por todo. Hasta luego.",
    "Alles klar. Dann hätte ich noch eine Bitte. Könnten Sie einen Tisch für morgen um 10 Uhr vormerken? Vielen Dank und auf Wiederhören.",
    "Puis-je réserver une table pour demain à 10 heures ?",
    "Posso reservar uma mesa para amanhã às 10?",
    "明天早上十點可以訂位嗎",
    "明天上午十点可以订位吗",
    "明日の10時に予約できますか",
    "내일 10시에 예약할 수 있을까요",
    "Could I book a table for tomorrow at ten?",
    "Можно забронировать столик на завтра на десять?",
];

#[tokio::test]
async fn tomorrow_is_never_looked_up_or_set_as_today() {
    for said in TOMORROW {
        let c = Call::at(NOW).await;
        c.caller(said);
        // Whatever it says of the day itself.
        for told in [None, Some("other"), Some("tomorrow"), Some("today")] {
            let v = c.runs(CHECK, json!({ "start": "2030-12-24T10:00", "weekday": "Tuesday", "day_said": told })).await;
            assert!(is_sent_back(&v, "2030-12-25"), "{said} {told:?}: {v}");
        }
        assert!(is_sent_back(&c.runs(CHECK, json!({ "date": "2030-12-24" })).await, "2030-12-25"), "{said}: the day alone");
        // It read the wrong date out all the same, and they said yes to that.
        c.ai(&format!("{}?", say_stamp("2030-12-24T10:00", Lang::En)));
        c.caller("Genau, perfekt. Yes, please.");
        let v = c.sets("2030-12-24T10:00").await;
        assert!(is_sent_back(&v, "2030-12-25") && c.nothing_set(), "{said}: {v}");

        let v = c.checks("2030-12-25T10:00").await;
        assert_eq!((&v["free"], v["day"].as_str(), v["weekday"].as_str()), (&json!(true), Some("tomorrow"), Some("Wednesday")), "{said}: {v}");
        c.ai(&format!("請問是要約{}嗎？", say_stamp("2030-12-25T10:00", Lang::ZhTw)));
        c.caller("對，沒錯。");
        assert_eq!(c.sets("2030-12-25T10:00").await["status"], "booked", "{said}");
        assert_eq!(c.w.events(), vec!["2030-12-25T10:00"], "{said}");
    }
}

/// In the evening of a place behind UTC it is a day too many.
#[tokio::test]
async fn nor_as_the_day_after_it() {
    for said in TOMORROW {
        let c = Call::at("2030-12-24T20:30").await;
        c.caller(said);
        assert!(is_sent_back(&c.checks("2030-12-26T10:00").await, "2030-12-25"), "{said}");
        assert!(c.checks("2030-12-25T10:00").await["free"] == true, "{said}");
    }
}

/// Words no list has: the model says how they named the day, and the program counts.
#[tokio::test]
async fn in_a_language_with_no_list_the_model_names_the_day_and_the_program_counts() {
    let c = Call::at(NOW).await;
    c.caller("Naweza kuweka meza kesho saa nne?");
    for (told, sent, right) in [("tomorrow", "2030-12-24T10:00", "2030-12-25"), ("day_after_tomorrow", "2030-12-25T10:00", "2030-12-26"), ("today", "2030-12-25T10:00", "2030-12-24")] {
        for name in [CHECK, PROPOSE] {
            let v = c.runs(name, json!({ "start": sent, "title": "Table", "confirmed_by_caller": false, "moves_earlier": false, "day_said": told })).await;
            assert!(is_sent_back(&v, right), "{name} {told}: {v}");
        }
    }
    assert!(c.nothing_set());
    assert_eq!(c.runs(CHECK, json!({ "start": "2030-12-25T10:00", "day_said": "tomorrow" })).await["free"], true);
    // The same on a call that does not look at the calendar.
    let mut rt = settings("hold");
    rt.appointment_calendar = false;
    let s = ApptSession::for_call(&rt, CALLER).unwrap();
    for name in [CHECK, PROPOSE] {
        let args = |start: &str| json!({ "start": start, "title": "Table", "confirmed_by_caller": false, "day_said": "tomorrow" });
        assert_eq!(s.run_tool(&call_of(name, args(&on(2, 10)))).await["error"], "day_mismatch", "{name}");
        assert_ne!(s.run_tool(&call_of(name, args(&on(1, 10)))).await["error"], "day_mismatch", "{name}");
    }
    for decl in [s.declarations(true, true), c.s.declarations(true, true)] {
        for f in decl[0]["functionDeclarations"].as_array().unwrap() {
            assert_eq!(f["parameters"]["properties"]["day_said"]["enum"], json!(["today", "tomorrow", "day_after_tomorrow", "other"]), "{f}");
        }
    }
}

/// The last day of a month and of a year, and the weekday that goes with it.
#[tokio::test]
async fn tomorrow_on_the_last_day_of_a_month_and_of_a_year() {
    for (now, right, weekday) in [("2030-12-31T07:00", "2031-01-01", "Wednesday"), ("2030-04-30T07:00", "2030-05-01", "Wednesday"), ("2031-02-28T07:00", "2031-03-01", "Saturday"), ("2032-02-28T07:00", "2032-02-29", "Sunday")] {
        for said in ["¿Mañana a las 10?", "Morgen um 10 Uhr?", "明天十點可以嗎"] {
            let c = Call::at(now).await;
            c.caller(said);
            assert!(is_sent_back(&c.checks(&format!("{}T10:00", &now[..10])).await, right), "{now} {said}");
            let v = c.checks(&format!("{right}T10:00")).await;
            assert_eq!((&v["free"], v["weekday"].as_str(), v["day"].as_str()), (&json!(true), Some(weekday), Some("tomorrow")), "{now} {said}: {v}");
        }
    }
}

/// Said before midnight and worked out after it: the day it was when they said it counts.
#[tokio::test(start_paused = true)]
async fn said_before_midnight_it_is_counted_from_then() {
    let c = Call::at("2030-12-31T23:58").await;
    c.caller("Tomorrow at ten, please");
    tokio::time::advance(Duration::from_secs(300)).await;
    c.it_is("2031-01-01T00:03");
    let v = c.runs(CHECK, json!({ "start": "2031-01-02T10:00", "day_said": "tomorrow" })).await;
    assert!(is_sent_back(&v, "2031-01-01"), "{v}");
    let v = c.runs(CHECK, json!({ "start": "2031-01-01T10:00", "day_said": "tomorrow" })).await;
    assert_ne!(v["error"], "day_mismatch", "{v}");
    // Said after it, it is the next one.
    c.ai("Hello?");
    c.caller("I mean tomorrow at eleven");
    assert!(is_sent_back(&c.checks("2031-01-01T11:00").await, "2031-01-02"));
}

/// A date or a weekday they name themselves goes as it did, today's too.
#[tokio::test]
async fn a_day_they_name_themselves_is_taken_as_it_is() {
    for (said, start) in [
        ("el 24 a las 10", "2030-12-24T10:00"), ("Dienstag, den 24. Dezember um 10 Uhr", "2030-12-24T10:00"), ("禮拜二早上十點", "2030-12-24T10:00"), ("Friday at ten", "2030-12-27T10:00"), ("27日の10時", "2030-12-27T10:00"),
        ("next Friday at ten", "2030-12-27T10:00"), ("a las diez de la mañana", "2030-12-24T10:00"), ("Guten Morgen, haben Sie um zehn etwas frei?", "2030-12-24T10:00"), ("hoy a las 10", "2030-12-24T10:00"),
        // Tomorrow it is not to be.
        ("明天不行，十點有空嗎", "2030-12-26T10:00"), ("Tomorrow doesn't work for me", "2030-12-26T10:00"), ("明日はちょっと無理です", "2030-12-26T10:00"),
    ] {
        let c = Call::at(NOW).await;
        c.caller(said);
        assert_eq!(c.checks(start).await["free"], true, "{said}");
    }
}

/// They asked for tomorrow and went over to another day.
#[tokio::test]
async fn a_day_the_two_of_them_went_over_to_is_no_mistake() {
    // One the calendar offered.
    let c = Call::at(NOW).await;
    c.w.taken("2030-12-25T00:00", "2030-12-26T00:00");
    c.caller("¿Mañana a las 10?");
    let v = c.checks("2030-12-25T10:00").await;
    assert_eq!(v["free"], false, "{v}");
    let other = starts(&v["alternatives"]).into_iter().find(|s| !s.starts_with("2030-12-25")).unwrap();
    c.ai("Mañana no puede ser.");
    c.caller("Vale, el otro");
    assert_ne!(c.checks(&other).await["error"], "day_mismatch");

    // Today, by its word.
    let c = Call::at(NOW).await;
    c.caller("Morgen um 10 Uhr?");
    c.ai("Morgen geht es leider nicht. Ginge es heute um 14 Uhr?");
    c.caller("Ja, das passt.");
    assert_eq!(c.checks("2030-12-24T14:00").await["free"], true);

    // Another day the AI came up with: asked for once, in full.
    let c = Call::at(NOW).await;
    c.caller("Tomorrow at ten?");
    c.ai("How about Friday at ten?");
    c.caller("Sure");
    assert!(is_sent_back(&c.checks("2030-12-27T10:00").await, "2030-12-25"));
    assert!(is_sent_back(&c.checks("2030-12-27T10:00").await, "2030-12-25"), "not by asking twice");
    c.ai(&format!("{}?", say_stamp("2030-12-27T10:00", Lang::En)));
    c.caller("Yes");
    assert_eq!(c.checks("2030-12-27T10:00").await["free"], true);
}

/// "My appointment tomorrow": the day of the one they have says nothing of the new one.
#[tokio::test]
async fn the_day_of_the_one_they_have_is_not_the_new_one() {
    let w = world("rw").await;
    w.had("direct", &on(4, 10), "Alex").await;
    let c = Call::to(w, &on(3, 7), "direct").await;
    c.caller("I'd like to reschedule my appointment tomorrow");
    c.ai("To when?");
    c.caller("Two days later, at one");
    let v = c.runs(MANAGE, json!({ "action": "reschedule", "new_start": on(6, 13), "day_said": "other", "confirmed_by_caller": false })).await;
    assert_eq!((v["error"].as_str(), v["start"].as_str()), (None, Some(on(6, 13).as_str())), "{v}");
    let v = c.runs(MANAGE, json!({ "action": "reschedule", "new_start": on(6, 13), "day_said": "day_after_tomorrow", "confirmed_by_caller": false })).await;
    assert_eq!(v["error"], "day_mismatch", "{v}");
}
