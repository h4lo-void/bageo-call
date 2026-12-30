// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Simulated calls whose caller said clearly what they wanted: to have it cancelled, or one of
//! the times they were offered.

use super::*;

/// Another time did not work, the calendar gave others and they took one and hung up: that one
/// is kept for the owner, not booked. Who put it off or took nothing leaves nothing.
#[tokio::test]
async fn a_time_taken_from_those_offered_is_kept_when_they_are_gone() {
    let (mon, other, tue) = (next(Weekday::Mon, 14), next(Weekday::Mon, 11), next(Weekday::Tue, 10));
    let en = |at: &str| say(at, Lang::En);
    let ai = format!("I'm afraid that time doesn't work. We do have {} or {}, or alternatively {}.", en(&mon), en(&other), en(&tue));
    let mut wrong = Vec::new();
    for shop in [true, false] {
        for (said, asks_back, kept) in [
            (format!("In that case let me just take {}. Thank you. Have a good day.", en(&mon)), true, true),
            (format!("Then {}, please. Thanks, bye.", en(&tue)), false, false),
            (format!("Maybe {}. I have to ask my wife first, I'll call you back.", en(&mon)), true, false),
            ("All right, thank you, bye.".to_string(), true, false),
        ] {
            let mut rt = usual("direct");
            rt.shop_mode = shop;
            let want = if said.starts_with("Then") { Some(&tue) } else { kept.then_some(&mon) };
            let c = Call::new(world("rw").await, &rt, Lang::En).await;
            c.caller("I want to book a haircut for Wednesday at half past three.");
            let talk = c.s.book.book().talk;
            let offers = json!({ "free": false, "alternatives": [{ "start": mon }, { "start": other }, { "start": tue }] });
            c.s.book.note_answer(CHECK, &json!({ "start": next(Weekday::Wed, 15) }), &offers, &c.s.calendar.as_ref().unwrap().rules, &talk);
            c.ai(&ai);
            c.caller(&said);
            if asks_back {
                c.ai(&format!("To confirm, that is {}, right?", en(&mon)));
            }
            c.over().await;
            let left = c.left();
            let right = match want {
                Some(at) => left.len() == 1 && left[0].start == *at && left[0].status == PENDING && left[0].time_unconfirmed,
                None => left.is_empty(),
            };
            if !right || !c.w.events().is_empty() {
                wrong.push(format!("shop={shop} {said}: {:?}", brief(&left)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "Yes, that's the one. Let me know when it's done": it is cancelled the first time, and of two
/// only the one they were asked about.
#[tokio::test]
async fn a_clear_yes_cancels_that_one_and_no_other() {
    let (mon, tue) = (next(Weekday::Mon, 11), next(Weekday::Tue, 11));
    for (code, wish, asks, said, off) in [
        ("en", "I need to cancel my booking for {when}.", "Just to confirm, would you like me to cancel your booking for {when}?", "Yeah, that's the one. Could you please make sure it's all canceled and let me know? Cheers.", true),
        ("zh-TW", "我想取消{when}的預約。", "請問要取消{when}的預約嗎？", "對，就是那筆。取消好了跟我確認一下，謝謝。", true),
        ("ja", "{when}の予約をキャンセルしたいんですが。", "{when}のご予約をキャンセルしてよろしいでしょうか。", "はい、そうです。急な変更で本当にすみません。", true),
        ("en", "I need to cancel my booking for {when}.", "Just to confirm, would you like me to cancel your booking for {when}?", "Yes, but don't cancel it yet, I have to ask my wife first.", false),
        ("zh-TW", "我想取消{when}的預約。", "請問要取消{when}的預約嗎？", "不是這筆，是另一筆。", false),
    ] {
        let lang = Lang::parse_any(code).unwrap();
        let w = world("rw").await;
        w.had("direct", &mon, "Alex").await;
        w.had("direct", &tue, "Alex").await;
        let c = Call::new(w, &usual("direct"), lang).await;
        let when = say(&mon, lang);
        c.caller(&wish.replace("{when}", &when));
        let day = json!({ "date": mon[..10] });
        assert_eq!(changes::manage(&c.s, "cancel", day.clone()).await["status"], "confirm_first", "{said}");
        c.ai(&asks.replace("{when}", &when));
        c.caller(said);
        let v = changes::manage(&c.s, "cancel", json!({ "date": mon[..10], "confirmed_by_caller": true })).await;
        assert_eq!(v["status"] == "cancelled", off, "{said}: {v}");
        assert_eq!(c.w.events(), if off { vec![tue.clone()] } else { vec![mon.clone(), tue.clone()] }, "{said}");
    }
}

/// "At two on Monday, and could you cancel the Wednesday one?", and the model never sent their
/// yes: the new time waits for the owner, and the old one is not just to be cancelled.
#[tokio::test]
async fn cancelling_the_old_one_with_a_move_keeps_the_new_time() {
    let (wed, mon) = (next(Weekday::Wed, 11), next(Weekday::Mon, 14));
    let c = Call::again(&wed, Lang::Pt).await;
    let when = |at: &str| say(at, Lang::Pt);
    c.caller(&format!("Oi, eu já tenho uma reserva para {}, mas precisava passar ela para {}. Será que dá para mudar?", when(&wed), when(&mon)));
    changes::manage(&c.s, "reschedule", json!({ "new_start": mon })).await;
    c.ai(&format!("Então, posso passar a sua reserva para {}?", when(&mon)));
    c.caller(&format!("Isso, por favor. Para {}. Você consegue confirmar se deu certo e cancelar a de quarta?", when(&mon)));
    changes::manage(&c.s, "reschedule", json!({ "new_start": mon })).await;
    c.ai("Ainda não está confirmado, mas estou providenciando a mudança.");
    c.caller("Perfeito, fico no aguardo então. Só me confirma quando tiver tudo certo, por favor. Obrigado.");
    c.ai("Pode deixar que eu aviso assim que tiver tudo certo. Até mais!");
    c.over().await;
    let (_, old) = c.prior().await;
    assert_eq!((old.start.clone(), old.cancel_asked), (wed, false));
    let tasks = c.w.store.list(0).await;
    let new = tasks.iter().filter_map(|t| t.appointment.as_ref()).any(|a| a.start == mon) || c.s.book.book().changes.requests.iter().any(|r| r.appt.start == mon);
    assert!(new, "{tasks:?}");
}
