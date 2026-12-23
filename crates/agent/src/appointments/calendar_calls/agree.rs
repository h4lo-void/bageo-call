// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Nothing is agreed to that the caller did not say yes to, whatever the model
//! makes of it: with shop mode on and off, and whichever way times are accepted.

use super::*;
use chrono::Weekday;

const ACCEPTS: [&str; 3] = ["hold", "direct", "direct_contacts"];

/// Ten o'clock on the next Monday that is at least two days off.
fn monday() -> String {
    (2..9).map(|n| on(n, 10)).find(|s| parse_local(s).unwrap().weekday() == Weekday::Mon).unwrap()
}

/// A contact calls and is told that `start` is free.
async fn asked(w: &World, shop: bool, accept: &str, start: &str) -> ApptSession {
    let mut rt = settings(accept);
    rt.shop_mode = shop;
    let mut s = w.call_with(&rt, CALLER).await;
    s.calendar.as_mut().unwrap().is_contact = |_, _| true;
    assert_eq!(check(&s, json!({ "start": start })).await["free"], true);
    s
}

fn says(s: &ApptSession, text: &str) {
    turn(s);
    let talk = s.book.book().talk;
    s.book.heard(text, &talk);
}

#[tokio::test]
async fn what_is_no_yes_settles_nothing_in_either_mode() {
    let at = monday();
    for shop in [false, true] {
        for accept in ACCEPTS {
            for text in [
                "不要", "我叫陳小美", "週一十點我沒空", "週一十點要開會", "我好朋友叫小美", "好久沒去了", "對方叫小美", "對面那一家", "好像是", "週一十點我有事", "週一十點不方便", "週一十點我在忙",
                "月曜の十時は会議です", "월요일 10시는 바빠요", "Monday at ten I'm busy", "El lunes a las diez no puedo", "Lundi à dix heures je travaille", "Am Montag um zehn kann ich nicht", "Segunda às dez não posso",
            ] {
                let name = format!("shop={shop} {accept} {text}");
                let w = world("rw").await;
                let s = asked(&w, shop, accept, &at).await;
                says(&s, text);
                let v = propose(&s, &at, YES()).await;
                assert_ne!(v["status"], "booked", "{name}: {v}");
                assert_eq!(v["ask_first"], true, "{name}: asked once more: {v}");
                assert!(w.events().is_empty() && s.book.outcomes()[0].time_unconfirmed, "{name}");
            }
        }
    }
}

#[tokio::test]
async fn an_everyday_yes_settles_it_at_once_in_either_mode() {
    let at = monday();
    for shop in [false, true] {
        for accept in ACCEPTS {
            for text in ["好", "可以", "沒問題", "麻煩你", "那就這樣", "對，我叫陳小美", "週一十點", "はい、お願いします", "네, 좋아요", "Yes, please", "Sí, perfecto", "Oui, d'accord", "Ja, passt", "Sim, pode marcar"] {
                let name = format!("shop={shop} {accept} {text}");
                let w = world("rw").await;
                let s = asked(&w, shop, accept, &at).await;
                says(&s, text);
                let v = propose(&s, &at, YES()).await;
                let booked = accept != "hold";
                assert_eq!(v["status"], if booked { "booked" } else { "pending_owner_confirmation" }, "{name}: {v}");
                assert!(v.get("ask_first").is_none() && !s.book.outcomes()[0].time_unconfirmed, "{name}: {v}");
                assert_eq!(w.events().len(), usize::from(booked), "{name}");
            }
        }
    }
}

/// Asked again twice, and still no clear yes: left to the owner, and the model is
/// not reminded of it either. A plain yes after that still counts.
#[tokio::test]
async fn a_shop_does_not_ask_for_ever_either() {
    let at = monday();
    let w = world("rw").await;
    let s = asked(&w, true, "direct", &at).await;
    for again in [true, true, false] {
        says(&s, "我叫陳小美");
        let v = propose(&s, &at, YES()).await;
        assert_eq!((v["ask_first"] == true, v["status"].as_str()), (again, Some("pending_owner_confirmation")), "{v}");
    }
    says(&s, "嗯");
    let talk = s.book.book().talk;
    s.book.note_talk(talk);
    assert_eq!(s.book.open_matter(Reminder::Pause), None);
    assert!(w.events().is_empty() && s.book.outcomes()[0].time_unconfirmed);
    says(&s, "好");
    assert_eq!(propose(&s, &at, YES()).await["status"], "booked");
}

/// The new time of an appointment they have goes by the same rule.
#[tokio::test]
async fn a_move_takes_a_yes_too_and_is_not_asked_for_ever() {
    let (old, new) = (monday(), monday().replace("T10", "T13"));
    let w = world("rw").await;
    w.had("direct", &old, "Alex").await;
    let mut rt = settings("direct");
    rt.appointment_caller_changes = true;
    let s = w.call_with(&rt, CALLER).await;
    let to = |yes: bool| json!({ "action": "reschedule", "date": old[..10], "name": "Alex", "new_start": new, "confirmed_by_caller": yes });
    says(&s, "我想改預約的時間");
    assert_eq!(s.run_tool(&call_of(MANAGE, to(false))).await["ask_first"], true);
    for again in [true, true, false] {
        says(&s, "我叫陳小美");
        let v = s.run_tool(&call_of(MANAGE, to(true))).await;
        assert_eq!((v["ask_first"] == true, w.events()), (again, vec![old.clone()]), "{v}");
    }
    says(&s, "好，麻煩你");
    assert_eq!(s.run_tool(&call_of(MANAGE, to(true))).await["status"], "moved");
    assert_eq!(w.events(), vec![new]);
}

/// Someone who has an appointment on `at` calls again.
async fn calls_again(w: &World, shop: bool, accept: &str, at: &str) -> ApptSession {
    w.had("direct", at, "Alex").await;
    let mut rt = settings(accept);
    rt.appointment_caller_changes = true;
    rt.shop_mode = shop;
    w.call_with(&rt, CALLER).await
}

async fn cancels(s: &ApptSession, yes: bool) -> Value {
    s.run_tool(&call_of(MANAGE, json!({ "action": "cancel", "confirmed_by_caller": yes }))).await
}

/// Asked whether to cancel the one they have, they said something else.
#[tokio::test]
async fn what_is_no_yes_cancels_nothing_in_either_mode() {
    let at = monday();
    let mut wrong = Vec::new();
    for shop in [false, true] {
        for (accept, text) in [
            ("direct", "我叫陳小美"), ("direct", "等一下"), ("direct", "不是那一筆"), ("hold", "嗯"), ("direct", "不要取消"), ("direct", "好，不要取消"), ("direct", "對，先不用取消"), ("hold", "好，留著吧"), ("direct", "取消要錢嗎？"),
            ("direct", "My name is Alex Lee"), ("direct", "Hold on"), ("direct", "Not that one"), ("direct", "Don't cancel it"), ("hold", "Yes, please don't cancel"), ("direct", "Okay, keep it"),
            ("direct", "田中です"), ("direct", "ちょっと待ってください"), ("direct", "キャンセルしないでください"), ("direct", "はい、キャンセルしないで"),
            ("direct", "김민수입니다"), ("direct", "잠깐만요"), ("direct", "취소하지 마세요"), ("direct", "네, 취소하지 말아 주세요"),
            ("direct", "Soy Juan Pérez"), ("direct", "Un momento"), ("direct", "No la cancele"), ("direct", "Sí, pero no cancele nada"),
            ("direct", "C'est Claire Martin"), ("direct", "Attendez"), ("direct", "N'annulez pas"), ("direct", "Oui, ne l'annulez pas"),
            ("direct", "Hier ist Max Mustermann"), ("direct", "Moment bitte"), ("direct", "Nicht absagen"), ("direct", "Ja, aber bitte nicht absagen"),
            ("direct", "Aqui é a Ana Souza"), ("direct", "Espere um momento"), ("direct", "Não cancele"), ("direct", "Sim, mas não cancele"),
            ("direct", "Em là Huy"), ("direct", "Đừng hủy"), ("direct", "لا تلغي الموعد"), ("direct", "Не отменяйте"),
        ] {
            let w = world("rw").await;
            let s = calls_again(&w, shop, accept, &at).await;
            assert_eq!(cancels(&s, false).await["status"], "confirm_first");
            says(&s, text);
            let v = cancels(&s, true).await;
            if v["status"] != "confirm_first" || w.events() != vec![at.clone()] {
                wrong.push(format!("shop={shop} {accept} {text}: {}", v["status"]));
            }
        }
    }
    assert!(wrong.is_empty(), "not asked once more: {wrong:#?}");
}

#[tokio::test]
async fn a_clear_yes_cancels_at_once_in_either_mode() {
    let at = monday();
    let mut wrong = Vec::new();
    for shop in [false, true] {
        for (accept, text) in [
            ("direct", "對，取消"), ("hold", "好"), ("direct", "取消"), ("direct", "不好意思，幫我取消"), ("direct", "Yes, cancel it"), ("hold", "Cancel, please"), ("direct", "はい、キャンセルでお願いします"), ("direct", "キャンセルしてください"),
            ("direct", "네, 취소해 주세요"), ("direct", "취소할게요"), ("direct", "Sí, cancélela"), ("direct", "Cancele la cita, por favor"), ("direct", "Oui, annulez"), ("direct", "Annulez-le, s'il vous plaît"),
            ("direct", "Ja, bitte absagen"), ("direct", "Bitte stornieren"), ("direct", "Sim, pode cancelar"), ("direct", "Cancela, por favor"), ("direct", "Vâng, hủy đi ạ"), ("direct", "نعم، ألغِ الموعد"), ("direct", "Да, отмените"),
        ] {
            let w = world("rw").await;
            let s = calls_again(&w, shop, accept, &at).await;
            assert_eq!(cancels(&s, false).await["status"], "confirm_first");
            says(&s, text);
            let v = cancels(&s, true).await;
            if v["status"] != "cancelled" || !w.events().is_empty() {
                wrong.push(format!("shop={shop} {accept} {text}: {}", v["status"]));
            }
        }
    }
    assert!(wrong.is_empty(), "not cancelled: {wrong:#?}");
}

/// The AI asked by itself: a name is no yes to that either.
#[tokio::test]
async fn a_question_of_the_ais_own_takes_a_yes_too() {
    let at = monday();
    for (text, off) in [("我叫陳小美", false), ("好，取消", true)] {
        let w = world("rw").await;
        let s = calls_again(&w, false, "direct", &at).await;
        says(&s, "我要取消預約");
        says(&s, text);
        let v = cancels(&s, true).await;
        assert_eq!((v["status"].as_str(), w.events().is_empty()), (Some(if off { "cancelled" } else { "confirm_first" }), off), "{text}: {v}");
    }
}

/// Asked again twice and still no clear yes: it stands and is the owner's to
/// clear up, also when the summary takes it for a wish to cancel. A plain yes
/// after that still counts.
#[tokio::test]
async fn a_cancel_is_not_asked_about_for_ever() {
    let at = monday();
    for later in [false, true] {
        let w = world("rw").await;
        let s = calls_again(&w, true, "direct", &at).await;
        assert_eq!(cancels(&s, false).await["status"], "confirm_first");
        for status in ["confirm_first", "confirm_first", "not_done"] {
            says(&s, "我叫陳小美");
            // Sent twice for one answer: that is no second one.
            for _ in 0..2 {
                let v = cancels(&s, true).await;
                assert_eq!((v["status"].as_str(), w.events()), (Some(status), vec![at.clone()]), "{v}");
            }
        }
        says(&s, "嗯");
        let talk = s.book.book().talk;
        s.book.note_talk(talk);
        assert_eq!(s.book.open_matter(Reminder::Pause), None);
        if later {
            says(&s, "好，取消");
            assert_eq!(cancels(&s, true).await["status"], "cancelled");
            continue;
        }
        assert!(s.book.check_wish("").await.unwrap().cancel.is_empty(), "nothing the summary could settle");
        assert!(w.prior_outcome(&s.book).await.todo.unwrap().contains("對方要求取消，但沒有執行"));
        assert_eq!(w.events(), vec![at.clone()]);
    }
}

/// "Don't cancel it, just move it": it is moved, and a cancellation the model asks
/// for all the same is not made.
#[tokio::test]
async fn not_to_be_cancelled_but_moved_is_moved() {
    let (old, new) = (monday(), monday().replace("T10", "T13"));
    for text in ["不取消，只是要把時間改到下午一點", "dont cancel, just move it to one", "キャンセルはしないで、時間だけ変えて", "취소하지 말고 시간만 바꿔 주세요"] {
        let w = world("rw").await;
        let s = calls_again(&w, false, "direct", &old).await;
        says(&s, text);
        assert!(s.book.book().changes.raised.is_none(), "{text}: no wish to cancel");
        says(&s, "好");
        assert_eq!((cancels(&s, true).await["status"].as_str(), w.events()), (Some("confirm_first"), vec![old.clone()]), "{text}");
        let to = |yes: bool| json!({ "action": "reschedule", "new_start": new, "confirmed_by_caller": yes });
        assert_eq!(s.run_tool(&call_of(MANAGE, to(false))).await["ask_first"], true, "{text}");
        says(&s, "好");
        assert_eq!((s.run_tool(&call_of(MANAGE, to(true))).await["status"].as_str(), w.events()), (Some("moved"), vec![new.clone()]), "{text}");
    }
}

/// The question about a new time names each date once at most: the new one in
/// full, the one they have only when it has not come up.
#[tokio::test]
async fn a_move_is_asked_about_in_one_short_question() {
    let (old, new) = (monday(), monday().replace("T10", "T13"));
    for accept in ["direct", "hold"] {
        let w = world("rw").await;
        let s = calls_again(&w, false, accept, &old).await;
        let to = |yes: bool| json!({ "action": "reschedule", "new_start": new, "confirmed_by_caller": yes });
        let v = s.run_tool(&call_of(MANAGE, to(false))).await;
        let tell = v["tell_caller"].as_str().unwrap();
        let times = |start: &str| tell.matches(&say_stamp(start, Lang::ZhTw)).count();
        assert_eq!((&v["ask_first"], times(&new)), (&json!(true), 1), "{accept}: the new time in full: {tell}");
        assert!(tell.contains("only if it has not come up") && tell.contains("in full, once") && !tell.contains("Say both"), "{accept}: {tell}");
        says(&s, "好");
        let v = s.run_tool(&call_of(MANAGE, to(true))).await;
        let tell = v["tell_caller"].as_str().unwrap();
        assert_eq!(v["status"], if accept == "direct" { "moved" } else { "pending_owner_confirmation" });
        assert!(tell.contains("without the dates") && v.get("ask_first").is_none(), "{accept}: they have just agreed to it: {tell}");
    }
}

/// Of several times told, the one they name is taken, without a word for yes; a
/// bare yes is about none of them.
#[tokio::test]
async fn of_several_times_the_one_named_is_taken_in_either_mode() {
    for shop in [false, true] {
        let (a, b) = (monday(), monday().replace("T10", "T13"));
        for (text, settled) in [("下午一點", true), ("一點好了", true), ("好", false), ("下午一點我要開會", false)] {
            let w = world("rw").await;
            let s = asked(&w, shop, "direct", &a).await;
            assert_eq!(check(&s, json!({ "start": b, "replaces_previous": false })).await["free"], true);
            says(&s, text);
            let v = propose(&s, &b, YES()).await;
            assert_eq!(v["status"] == "booked", settled, "shop={shop} {text}: {v}");
        }
    }
}
