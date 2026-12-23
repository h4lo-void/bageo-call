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
