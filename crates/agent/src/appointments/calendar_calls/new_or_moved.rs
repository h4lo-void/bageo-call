// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A caller who has an appointment names a time: it is a new time of that one or
//! one more, in whatever language they say so, and never one more by default.

use super::*;

struct Again {
    w: World,
    s: ApptSession,
    text: Arc<StdMutex<String>>,
}

impl Again {
    /// Someone who has an appointment at `old` rings. `may`: callers may change theirs.
    async fn rings(old: &str, accept: &str, may: bool) -> Self {
        let w = world("rw").await;
        w.had("direct", old, "Alex").await;
        Self::with(w, accept, may).await
    }

    async fn with(w: World, accept: &str, may: bool) -> Self {
        let mut rt = settings(accept);
        rt.shop_mode = false;
        rt.appointment_caller_changes = may;
        rt.appointment_cancel_notice_minutes = 120;
        let s = w.call_with(&rt, CALLER).await;
        let text: Arc<StdMutex<String>> = Arc::default();
        s.book.follow(text.clone());
        let call = Self { w, s, text };
        call.ai("Hello?");
        call
    }

    /// The call is on the day and at the hour of `at`.
    fn on_the_clock(&self, at: &str) {
        let local = parse_local(at).unwrap().and_local_timezone(chrono::Local).unwrap();
        *self.s.clock.lock().unwrap() = Some(local.to_utc());
        self.s.book.book().began = parse_local(at);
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

    /// The AI asks `at` back in full, and they say yes.
    fn agrees_to(&self, at: &str) {
        self.ai(&format!("請問是要約{}嗎？", say_stamp(at, Lang::ZhTw)));
        self.caller("對，沒錯。");
    }

    /// Times set or noted on the call that are no new time of the one they have.
    fn one_more(&self) -> Vec<String> {
        self.s.book.outcomes().into_iter().filter(|a| a.change_from.is_empty()).map(|a| a.start).collect()
    }

    /// (new time, the one it is a new time of)
    fn moves(&self) -> Vec<(String, String)> {
        self.s.book.outcomes().into_iter().filter(|a| !a.change_from.is_empty()).map(|a| (a.start, a.change_from)).collect()
    }
}

fn tell(v: &Value) -> String {
    ["tell_caller", "hint"].iter().filter_map(|k| v[*k].as_str()).collect::<Vec<_>>().join(" ")
}

/// A simulated Japanese call, function by function: the appointment is in half an
/// hour, they want it two hours later, and the model only looked times up and set
/// one. It was told a free time, took that for theirs and made a second one.
#[tokio::test]
async fn asked_two_hours_later_it_is_moved_and_not_made_twice() {
    let (old, wrong, new) = (on(3, 10), on(3, 11), on(3, 12));
    let c = Again::rings(&old, "hold", true).await;
    c.on_the_clock(&old.replace("T10:00", "T09:30"));
    c.caller("もしもし。田中です。今日のこれからの予約なんですけど。2時間後ろにずらすことってできますか?");
    let v = check(&c.s, json!({ "start": wrong })).await;
    assert!(tell(&v).contains(MANAGE) && tell(&v).contains("never take it for the time of that one"), "{v}");
    c.ai(&format!("お待たせいたしました。{}ということでよろしいでしょうか。", say_stamp(&wrong, Lang::Ja)));
    c.caller("そうです、それです。それを2時間後ろにずらして。12時からお願いできませんでしょうか。");
    check(&c.s, json!({ "start": new })).await;
    c.ai(&format!("それでは、{}に変更ということでよろしいでしょうか?", say_stamp(&new, Lang::Ja)));
    c.caller("はい、それでお願いします。");
    let v = propose(&c.s, &new, YES()).await;
    assert_eq!((v["status"].as_str(), &v["moved"], v["unchanged"].as_str()), (Some("pending_owner_confirmation"), &json!(false), Some(old.as_str())), "{v}");
    assert!(tell(&v).contains("past the deadline") && tell(&v).contains("2 hours"), "{v}");
    assert_eq!((c.one_more(), c.moves()), (vec![], vec![(new, old.clone())]));
    assert_eq!(c.w.events(), vec![old], "the one they have stands");
}

/// Ways to ask for another time that no list of words has, in several languages.
const UNLISTED: [&str; 8] = [
    "Posso posticipare l'appuntamento di due ore?",
    "ขอขยับนัดไปอีกสองชั่วโมงได้ไหมครับ",
    "Można tę wizytę zrobić dwie godziny później?",
    "Kan ik twee uur later komen dan we hadden gezegd?",
    "क्या मैं दो घंटे बाद आ सकता हूँ?",
    "我那個可以往後挪兩個鐘頭嗎",
    "Could I come two hours later than we said?",
    "Naweza kuja saa mbili baadaye?",
];

/// The words alone say nothing here, so the model, which understands them, has to
/// say what the time is for before anything is set.
#[tokio::test]
async fn in_any_language_the_model_says_which_before_anything_is_set() {
    let (old, new) = (on(3, 10), on(3, 12));
    for accept in ["hold", "direct"] {
        for said in UNLISTED {
            let name = format!("{accept} {said}");
            let c = Again::rings(&old, accept, true).await;
            c.caller(said);
            assert!(tell(&check(&c.s, json!({ "start": new })).await).contains(MANAGE), "{name}");
            c.ai("...");
            c.caller("OK");
            let v = propose(&c.s, &new, YES()).await;
            assert_eq!(v["error"], "new_or_moved", "{name}: {v}");
            assert!(tell(&v).contains(MANAGE) && tell(&v).contains("moves_earlier = false") && !tell(&v).contains('{'), "{name}: {v}");
            assert!(!v.to_string().contains(&old) && !v.to_string().contains("Alex"), "{name}: nothing of theirs is told: {v}");
            assert!(c.s.book.outcomes().is_empty() && c.w.events() == vec![old.clone()], "{name}");

            // It goes on either way, and there is one appointment.
            let v = if accept == "hold" {
                propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": true })).await
            } else {
                changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await
            };
            assert_eq!(v["unchanged"].as_str(), Some(old.as_str()), "{name}: {v}");
            assert_eq!((c.one_more(), c.moves()), (vec![], vec![(new.clone(), old.clone())]), "{name}");
        }
    }
}

/// A model that never says it: the caller is asked once, and nothing is booked.
#[tokio::test]
async fn left_unsaid_the_caller_is_asked() {
    let (old, new) = (on(3, 10), on(3, 12));
    let c = Again::rings(&old, "direct", true).await;
    c.caller("Kan ik twee uur later komen dan we hadden gezegd?");
    check(&c.s, json!({ "start": new })).await;
    c.ai("...");
    c.caller("OK");
    assert_eq!(propose(&c.s, &new, YES()).await["error"], "new_or_moved");
    let v = propose(&c.s, &new, YES()).await;
    assert!(v["ask_first"] == true && tell(&v).contains("whether this is a new time for that or one more"), "{v}");
    assert_eq!(c.w.events(), vec![old]);
}

/// Gone before it was settled: the owner reads that they have one already.
#[tokio::test]
async fn gone_before_it_is_said_the_owner_is_told_of_both() {
    let (old, new) = (on(3, 10), on(3, 12));
    let c = Again::rings(&old, "hold", true).await;
    c.caller("Posso posticipare l'appuntamento di due ore?");
    check(&c.s, json!({ "start": new })).await;
    c.ai(&format!("{}?", say_stamp(&new, Lang::En)));
    c.caller(&format!("OK, {}", say_stamp(&new, Lang::En)));
    assert_eq!(propose(&c.s, &new, YES()).await["error"], "new_or_moved");
    c.s.book.keep_left_open("").await;
    let left = c.s.book.outcomes();
    assert!(left.iter().all(|a| a.beside == vec![old.clone()] || a.change_from == old), "{left:?}");
}

/// One more is one more: said by the caller in so many words, or by the model.
#[tokio::test]
async fn one_more_beside_theirs_is_still_booked() {
    let (old, new) = (on(3, 10), on(4, 13));
    for (said, told) in [
        ("再幫我約一個，下午一點", None),
        ("I'd like another appointment, one more for my wife", None),
        ("もう一件予約したいのですが", None),
        ("Vorrei prenotare anche per mia moglie", Some(false)),
        ("อยากจองให้ภรรยาด้วยครับ", Some(false)),
        ("想約下午一點", Some(false)),
    ] {
        for may in [true, false] {
            let name = format!("may={may} {said}");
            let c = Again::rings(&old, "direct", may).await;
            c.caller(said);
            let v = check(&c.s, json!({ "start": new, "moves_earlier": told })).await;
            assert_eq!((&v["free"], tell(&v).contains("looked up as a new time only")), (&json!(true), false), "{name}: {v}");
            c.agrees_to(&new);
            let v = propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": told })).await;
            assert_eq!(v["status"], "booked", "{name}: {v}");
            let mut there = c.w.events();
            there.sort();
            assert_eq!(there, vec![old.clone(), new.clone()], "{name}");
        }
    }
}

/// A caller who has none hears nothing of all this, and one just set on the call is
/// changed as before.
#[tokio::test]
async fn without_one_from_before_a_time_is_set_and_changed_as_ever() {
    let (first, then) = (on(3, 10), on(3, 12));
    for may in [true, false] {
        let c = Again::with(world("rw").await, "direct", may).await;
        c.caller("Posso venire?");
        assert!(!tell(&check(&c.s, json!({ "start": first })).await).contains("before this call"));
        c.agrees_to(&first);
        assert_eq!(propose(&c.s, &first, YES()).await["status"], "booked");
    }
    // The same with one from before: this call's own is the one that moves.
    let c = Again::rings(&on(5, 10), "direct", true).await;
    c.caller("I'd like another appointment");
    check(&c.s, json!({ "start": first })).await;
    c.agrees_to(&first);
    assert_eq!(propose(&c.s, &first, json!({ "confirmed_by_caller": true, "moves_earlier": false })).await["status"], "booked");
    c.ai("Booked.");
    c.caller("Sorry, I meant twelve instead");
    check(&c.s, json!({ "start": then })).await;
    c.agrees_to(&then);
    let v = propose(&c.s, &then, YES()).await;
    assert_eq!(v["status"], "booked", "{v}");
    let mut there = c.w.events();
    there.sort();
    assert_eq!(there, vec![then, on(5, 10)]);
}

/// Where callers may not change theirs, the new time is no second appointment
/// either: they hear that this call cannot do it, and the owner what they want.
#[tokio::test]
async fn where_theirs_may_not_be_changed_no_second_one_is_made() {
    let (old, new) = (on(3, 10), on(3, 12));
    for (said, told, sent_back) in [
        ("我的預約想改時間", None, false),
        ("予約を2時間後ろにずらすことってできますか", None, false),
        ("Posso posticipare l'appuntamento di due ore?", Some(true), false),
        ("ขอขยับนัดไปอีกสองชั่วโมงได้ไหมครับ", None, true),
        // The words say one thing and the model another.
        ("I want to reschedule my appointment", Some(false), true),
    ] {
        let c = Again::rings(&old, "direct", false).await;
        assert!(!c.s.declarations(true, true).to_string().contains(MANAGE));
        c.caller(said);
        check(&c.s, json!({ "start": new })).await;
        c.ai("...");
        c.caller("OK");
        let mut v = propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": told })).await;
        if sent_back {
            assert_eq!(v["error"], "new_or_moved", "{said}: {v}");
            assert!(!tell(&v).contains(MANAGE) && !tell(&v).contains('{'), "{said}: {v}");
            v = propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": true })).await;
        }
        assert_eq!(v["error"], "not_on_this_call", "{said}: {v}");
        assert!(tell(&v).contains("neither changed nor cancelled on this call") && !v.to_string().contains(&old) && !tell(&v).contains('{'), "{said}: {v}");
        assert_eq!((c.w.events(), c.s.book.outcomes().len()), (vec![old.clone()], 0), "{said}");
        c.s.book.keep_left_open("").await;
        assert_eq!(c.one_more(), Vec::<String>::new(), "{said}: nor after the call");
    }
}

/// They only asked for a time, and the model says that it is a new time of the one they
/// have, with either function. Neither of the two ever spoke of that: the one they have
/// stays, and they are asked which it is.
#[tokio::test]
async fn a_move_only_the_model_speaks_of_is_asked_about() {
    let (old, new) = (on(3, 10), on(5, 11));
    for (wish, lang) in [("你好，我想約{when}。", Lang::ZhTw), ("你好，我想預約{when}，兩個人。", Lang::ZhTw), ("Hi, I'd like to book {when}.", Lang::En), ("{when}に予約したいのですが。", Lang::Ja), ("{when}에 예약하고 싶어요.", Lang::Ko)] {
        for accept in ["direct", "hold"] {
            for (answer, told) in [("改原本那一個。", true), ("再約一個。", false)] {
                let name = format!("{accept} {wish} {answer}");
                let c = Again::rings(&old, accept, true).await;
                c.caller(&wish.replace("{when}", &say_stamp(&new, lang)));
                check(&c.s, json!({ "start": new })).await;
                c.agrees_to(&new);
                let v = propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": true })).await;
                assert!(v["ask_first"] == true && tell(&v).contains("whether this is a new time for that or one more"), "{name}: {v}");
                assert_eq!((c.w.events(), c.moves()), (vec![old.clone()], vec![]), "{name}");

                c.ai(&format!("請問是要把{}的預約改到{}，還是再約一個？", say_stamp(&old, Lang::ZhTw), say_stamp(&new, Lang::ZhTw)));
                c.caller(answer);
                let v = propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": told })).await;
                assert_ne!(v["ask_first"], true, "{name}: asked once: {v}");
                let mut there = c.w.events();
                there.sort();
                let want = match (accept, told) {
                    ("direct", true) => vec![new.clone()],
                    ("direct", false) => vec![old.clone(), new.clone()],
                    _ => vec![old.clone()],
                };
                assert_eq!(there, want, "{name}: {v}");
                if accept == "hold" {
                    let (more, moved) = (c.one_more(), c.moves());
                    assert_eq!((more.is_empty(), moved.is_empty()), (told, !told), "{name}: {more:?} {moved:?}");
                }
            }
        }
        // The function that changes what they have.
        let c = Again::rings(&old, "direct", true).await;
        c.caller(&wish.replace("{when}", &say_stamp(&new, lang)));
        check(&c.s, json!({ "start": new })).await;
        c.agrees_to(&new);
        let sent = json!({ "new_start": new, "confirmed_by_caller": true });
        let v = changes::manage(&c.s, "reschedule", sent.clone()).await;
        assert_eq!((&v["moved"], &v["ask_first"], c.w.events()), (&json!(false), &json!(true), vec![old.clone()]), "{wish}: {v}");
        c.ai(&format!("請問是要把{}的預約改到{}嗎？", say_stamp(&old, Lang::ZhTw), say_stamp(&new, Lang::ZhTw)));
        c.caller("對，沒錯。");
        assert_eq!(changes::manage(&c.s, "reschedule", sent).await["status"], "moved", "{wish}");
        assert_eq!(c.w.events(), vec![new.clone()], "{wish}");
    }
}

/// Said by the caller, or in the question they said yes to: moved without another one.
#[tokio::test]
async fn a_move_one_of_them_spoke_of_is_made_at_once() {
    let (old, new) = (on(3, 10), on(5, 11));
    let to = |text: &str, lang| text.replace("{old}", &say_stamp(&old, lang)).replace("{when}", &say_stamp(&new, lang));
    for (wish, question) in [
        (to("我的預約想改到{when}。", Lang::ZhTw), to("請問是要約{when}嗎？", Lang::ZhTw)),
        (to("我原本約{old}，想改到{when}。", Lang::ZhTw), to("請問是要改到{when}嗎？", Lang::ZhTw)),
        (to("I need to reschedule my appointment to {when}.", Lang::En), to("So that's {when}, correct?", Lang::En)),
        (to("予約の時間を{when}に変更したいのですが。", Lang::Ja), to("{when}でよろしいでしょうか。", Lang::Ja)),
        // No word of it in what they said, but it was asked about as that.
        (to("我想{when}過去。", Lang::ZhTw), to("請問是要把預約改到{when}嗎？", Lang::ZhTw)),
    ] {
        for manage in [false, true] {
            let c = Again::rings(&old, "direct", true).await;
            c.caller(&wish);
            check(&c.s, json!({ "start": new })).await;
            c.ai(&question);
            c.caller("對，沒錯。");
            let v = if manage {
                changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await
            } else {
                propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": true })).await
            };
            assert_eq!((v["status"].as_str(), c.w.events()), (Some("moved"), vec![new.clone()]), "{wish} manage={manage}: {v}");
        }
    }
}

/// What the owner reads of the one time the call left, on the page and in the to-do.
fn owner_reads(c: &Again) -> String {
    let left = c.s.book.outcomes();
    assert_eq!(left.len(), 1, "{left:?}");
    let todo = super::super::todo_line(Some(&left[0]), &[]).unwrap_or_default();
    for line in super::super::doubt_lines(&left[0]) {
        assert!(todo.contains(&line), "{todo}");
    }
    todo
}

/// They ask to move one that was made from another number, or in person. The new time is
/// not booked as one more, which they would take for the change: it is left to the owner,
/// who reads what they said.
#[tokio::test]
async fn a_move_of_one_that_is_not_known_is_left_to_the_owner() {
    let (old, new) = (on(3, 10), on(5, 11));
    for (wish, question, yes, lang) in [
        ("你好，我原本約{old}，想改到{new}。", "請問是要改到{new}嗎？", "對，沒錯。", Lang::ZhTw),
        ("Hi, I need to reschedule my appointment from {old} to {new}.", "So you'd like to move it to {new}, correct?", "Yes, that's right.", Lang::En),
        ("予約の時間を{new}に変更したいのですが。", "{new}に変更ということでよろしいでしょうか。", "はい、そうです。お願いします。", Lang::Ja),
        ("예약 시간을 {new}로 변경하고 싶어요.", "{new}로 변경하는 거 맞으실까요?", "네, 맞아요.", Lang::Ko),
        ("Quiero cambiar mi cita al {new}.", "¿Entonces la cambio al {new}, correcto?", "Sí, correcto.", Lang::Es),
    ] {
        let to = |text: &str| text.replace("{old}", &say_stamp(&old, lang)).replace("{new}", &say_stamp(&new, lang));
        for (accept, may, elsewhere, told) in [("direct", true, false, Some(true)), ("direct", true, true, Some(true)), ("direct", false, false, None), ("hold", true, true, None)] {
            let name = format!("{accept} may={may} elsewhere={elsewhere} {told:?} {wish}");
            let w = world("rw").await;
            if elsewhere {
                let s = w.call_with(&settings("direct"), "0912000002").await;
                agree(&s, &old).await;
                w.tasks_of(&s, "0912000002").await;
                s.book.close();
            }
            let there = w.events();
            let c = Again::with(w, accept, may).await;
            c.s.book.book().talk.lang = Some(lang);
            c.caller(&to(wish));
            check(&c.s, json!({ "start": new })).await;
            c.ai(&to(question));
            c.caller(yes);
            let v = propose(&c.s, &new, json!({ "confirmed_by_caller": true, "moves_earlier": told })).await;
            assert_eq!((v["status"].as_str(), &v["moved"]), (Some("pending_owner_confirmation"), &json!(false)), "{name}: {v}");
            assert!(tell(&v).contains("neither changed nor cancelled on this call") && tell(&v).contains("not that none is found") && !tell(&v).contains('{'), "{name}: {v}");
            assert!(!v.to_string().contains(&old), "{name}: {v}");
            assert_eq!(c.w.events(), there, "{name}");
            let todo = owner_reads(&c);
            assert!(todo.contains("對方想改到") && todo.contains("沒有改成") && todo.contains(&to(wish).split_whitespace().take(3).collect::<Vec<_>>().join(" ")), "{name}: {todo}");
        }
    }
}

/// Gone before anything was set: the owner reads it all the same.
#[tokio::test]
async fn so_it_is_when_they_hang_up_before() {
    let (old, new) = (on(3, 10), on(5, 11));
    let c = Again::with(world("rw").await, "direct", true).await;
    c.caller(&format!("我原本約{}，想改到{}。", say_stamp(&old, Lang::ZhTw), say_stamp(&new, Lang::ZhTw)));
    check(&c.s, json!({ "start": new })).await;
    c.ai(&format!("請問是要改到{}嗎？", say_stamp(&new, Lang::ZhTw)));
    c.caller("對，沒錯。");
    c.s.book.finish_agreed().await;
    c.s.book.keep_left_open("").await;
    assert_eq!(c.w.events(), Vec::<String>::new());
    assert!(owner_reads(&c).contains("我原本約"), "{}", owner_reads(&c));
}

/// In words no list has the model is asked once what the time is for, and then believed.
#[tokio::test]
async fn in_other_words_the_model_says_so_twice() {
    let new = on(5, 11);
    for said in UNLISTED {
        let c = Again::with(world("rw").await, "direct", true).await;
        c.caller(said);
        check(&c.s, json!({ "start": new })).await;
        c.agrees_to(&new);
        let sent = json!({ "confirmed_by_caller": true, "moves_earlier": true });
        let v = propose(&c.s, &new, sent.clone()).await;
        assert!(v["error"] == "new_or_moved" && !tell(&v).contains(MANAGE), "{said}: {v}");
        let v = propose(&c.s, &new, sent).await;
        assert_eq!((v["status"].as_str(), c.w.events()), (Some("pending_owner_confirmation"), vec![]), "{said}: {v}");
        assert!(owner_reads(&c).contains("沒有改成"), "{said}");
    }
}

/// The words speak of a move and the model says twice that it is none: it is set, and the
/// owner still reads what was said.
#[tokio::test]
async fn set_all_the_same_the_owner_reads_what_they_said() {
    let new = on(5, 11);
    let c = Again::with(world("rw").await, "direct", true).await;
    c.caller("我的預約想改時間");
    check(&c.s, json!({ "start": new })).await;
    c.agrees_to(&new);
    let sent = json!({ "confirmed_by_caller": true, "moves_earlier": false });
    assert_eq!(propose(&c.s, &new, sent.clone()).await["error"], "new_or_moved");
    assert_eq!(propose(&c.s, &new, sent).await["status"], "booked");
    assert!(owner_reads(&c).contains("我的預約想改時間"), "{}", owner_reads(&c));
}

/// Nobody asked to move anything: it is booked, and the owner reads nothing of a move.
#[tokio::test]
async fn a_plain_new_time_is_no_move_of_one_that_is_not_known() {
    let (first, new) = (on(5, 11), on(5, 12));
    for (then, told) in [(None, Some(false)), (None, None), (Some("改到十二點好了"), Some(false)), (Some("改到十二點好了"), None), (Some("Could we make it twelve instead?"), Some(false)), (None, Some(true))] {
        let name = format!("{then:?} {told:?}");
        let c = Again::with(world("rw").await, "direct", true).await;
        c.caller(&format!("我想約{}。", say_stamp(&first, Lang::ZhTw)));
        check(&c.s, json!({ "start": first })).await;
        let at = if then.is_some() { &new } else { &first };
        if let Some(then) = then {
            c.ai("那個時間可以。");
            c.caller(then);
            check(&c.s, json!({ "start": at })).await;
        }
        c.agrees_to(at);
        let mut v = propose(&c.s, at, json!({ "confirmed_by_caller": true, "moves_earlier": told })).await;
        if told == Some(true) {
            // It is asked what it means, and takes it back.
            assert_eq!(v["error"], "new_or_moved", "{name}: {v}");
            v = propose(&c.s, at, json!({ "confirmed_by_caller": true, "moves_earlier": false })).await;
        }
        assert_eq!((v["status"].as_str(), c.w.events()), (Some("booked"), vec![at.clone()]), "{name}: {v}");
        assert!(!owner_reads(&c).contains("沒有改成"), "{name}: {}", owner_reads(&c));
    }
}
