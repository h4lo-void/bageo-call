// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! They said yes, it is set, moved or cancelled, and then they say that they only listened
//! or have not decided: it is not, at once, and a clear yes after that does it as before.

use super::*;

/// (language, what they say once it is set)
const NOT_DECIDED: &[(&str, &str)] = &[
    ("zh-TW", "等一下，我還沒決定耶。"),
    ("zh-TW", "啊，我只是在聽而已，先不要定下來。我還不確定。"),
    ("zh-TW", "我再想想。"),
    ("zh-TW", "我睇下嗰陣再覆實你確實嘅時間啦。"),
    ("en", "Oh, hang on, I was just listening. I haven't decided yet."),
    ("en", "No, don't cancel it. I'd just rather leave it open for now."),
    ("ja", "あ、まだ決めてないんです。"),
    ("ja", "いや、まだちょっと時間とか予定についてはっきり決めてなくてですね。"),
    ("ko", "아, 그 시간은 제가 아직 확실하게 결정을 못 해서요. 일단 좀 더 생각해 보고 다시 연락드릴게요."),
    ("en", "Hold on, I never agreed to that. I was just enquiring."),
    ("en", "Hmm, nothing's decided yet on my side."),
    ("zh-TW", "欸我還沒說好喔，我只是先問問看。"),
    ("es", "Espere, todavía no lo he decidido."),
    ("es", "Perdone, yo no he acordado nada, solo estaba preguntando."),
    ("fr", "Attendez, je n'ai pas encore décidé."),
    ("de", "Moment, ich habe mich noch nicht entschieden."),
    ("pt", "Espera, ainda não decidi."),
    ("el", "Μισό λεπτό, απλώς άκουγα. Δεν έχω αποφασίσει ακόμα οριστικά για τη στιγμή."),
    ("bn", "আমি এখনো ঠিক করিনি। পরে কনফার্ম করব।"),
    ("ru", "Подождите, я ещё не решила."),
    ("th", "เดี๋ยวก่อนค่ะ ยังไม่ได้ตัดสินใจเลยค่ะ"),
    ("tr", "Bir dakika, henüz karar vermedim."),
];

async fn booked(at: &str, code: &str) -> Call {
    let c = Call::new(world("rw").await, &usual("direct"), Lang::parse_any(code).unwrap()).await;
    c.caller("...");
    c.books(at).await;
    c.ai(&format!("已經幫您預約好了，{}。還有其他需要嗎？", say(at, Lang::ZhTw)));
    c
}

async fn taken_back(c: &Call) -> Option<LateAnswer> {
    let talk = c.s.book.book().talk;
    c.s.take_back_undecided(&talk).await
}

#[tokio::test]
async fn one_they_have_not_decided_on_is_not_booked() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, said) in NOT_DECIDED {
        for on_the_call in [true, false] {
            let c = booked(&at, code).await;
            c.caller(said);
            if on_the_call {
                let note = taken_back(&c).await;
                if !note.is_some_and(|n| n.text.contains("is not booked any more")) || !c.w.events().is_empty() {
                    wrong.push(format!("still booked on the call: {said}"));
                    continue;
                }
                assert!(taken_back(&c).await.is_none(), "once: {said}");
                c.ai("好的，那目前先不算訂好。");
                c.caller("好，謝謝，再見。");
            }
            c.over().await;
            let left = c.left();
            if !c.w.events().is_empty() || left.len() != 1 || left[0].status != PENDING || !left[0].time_unconfirmed || left[0].taken_back.is_empty() || left[0].thinks_booked {
                wrong.push(format!("on the call {on_the_call}: {said} {:?}", brief(&left)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Asked again, a clear yes books it.
#[tokio::test]
async fn a_yes_after_that_books_it() {
    let at = next(Weekday::Tue, 10);
    let c = booked(&at, "zh-TW").await;
    c.caller("等一下，我還沒決定耶。");
    assert!(taken_back(&c).await.is_some());
    assert_eq!(propose(&c.s, &at, YES()).await["ask_first"], true, "nobody has said yes since");
    c.books(&at).await;
    assert_eq!(c.w.events(), vec![at.clone()]);
    c.ai("已經幫您預約好了。");
    c.caller("好，謝謝。");
    c.over().await;
    let left = c.left();
    assert!(left.len() == 1 && left[0].status == BOOKED && left[0].taken_back.is_empty() && c.w.events() == vec![at], "{:?}", brief(&left));
}

/// Of something else, or only hoped: it stands.
#[tokio::test]
async fn what_is_not_about_the_booking_leaves_it() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, done, said) in [
        ("zh-TW", "已經幫您預約好了，{when}。還有其他需要嗎？", "沒有了，其他的到時候再說，謝謝。"),
        ("zh-TW", "已經幫您預約好了，{when}。需要順便幫您訂下一次的時間嗎？", "下一次我還沒決定，謝謝。"),
        ("zh-TW", "已經幫您預約好了，{when}。需要傳簡訊提醒您嗎？", "這個我再想想。"),
        ("zh-TW", "已經幫您預約好了，{when}。", "好，我會準時到，謝謝。"),
        ("zh-TW", "已經幫您預約好了，{when}。", "我還沒決定要剪多短，到時候再跟設計師討論。"),
        ("en", "You're booked for {when}.", "Great. I haven't decided what colour I want yet, but we can talk about that then."),
        ("en", "You're booked for {when}.", "Perfect. I'm just looking for the address, is it on your website?"),
        ("en", "You're booked for {when}.", "Great, hopefully it won't rain. Bye."),
        ("en", "You're booked for {when}. Anything else?", "I'm not sure where it is, can you text me the address?"),
        ("es", "Queda reservado para el {when}.", "No estoy seguro de la dirección, ¿me la manda?"),
        ("ru", "Записал вас на {when}.", "Спасибо, я не уверена, где это находится, пришлёте адрес?"),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::parse_any(code).unwrap()).await;
        c.caller("...");
        c.books(&at).await;
        c.ai(&done.replace("{when}", &say(&at, Lang::parse_any(code).unwrap())));
        c.caller(said);
        if taken_back(&c).await.is_some() || c.w.events() != vec![at.clone()] {
            wrong.push(said);
        }
    }
    assert!(wrong.is_empty(), "taken back: {wrong:#?}");
}

/// An appointment from before the call is where it was; one this call did not touch stays.
#[tokio::test]
async fn a_change_they_have_not_decided_on_is_undone() {
    let (old, new) = (next(Weekday::Mon, 10), next(Weekday::Tue, 11));
    for on_the_call in [true, false] {
        for moves in [true, false] {
            let c = Call::again(&old, Lang::ZhTw).await;
            let (wish, asks) = if moves { ("我想改時間。", format!("請問是要改到{}嗎？", say(&new, Lang::ZhTw))) } else { ("我想取消預約。", format!("請問是要取消{}的預約嗎？", say(&old, Lang::ZhTw))) };
            let does = || async {
                if moves { changes::manage(&c.s, "reschedule", json!({ "new_start": new, "confirmed_by_caller": true })).await } else { changes::manage(&c.s, "cancel", YES()).await }
            };
            c.goes(&[wish]);
            if moves {
                assert_eq!(changes::manage(&c.s, "reschedule", json!({ "new_start": new })).await["ask_first"], true);
            }
            c.ai(&asks);
            c.caller("對，沒錯。");
            assert_eq!(does().await["status"], if moves { "moved" } else { "cancelled" });
            assert_eq!(c.w.events(), if moves { vec![new.clone()] } else { vec![] });
            c.ai("好的，已經處理好了。");
            c.caller("等一下，我還沒決定，先不要動。");
            if on_the_call {
                assert!(taken_back(&c).await.is_some_and(|n| n.text.contains("stands as it was")), "moves={moves}");
                assert_eq!(c.w.events(), vec![old.clone()], "moves={moves}");
                // A clear yes after that does it.
                c.ai(&asks);
                c.caller("對，沒錯。");
                assert_eq!(does().await["status"], if moves { "moved" } else { "cancelled" });
                c.over().await;
                assert_eq!(c.w.events(), if moves { vec![new.clone()] } else { vec![] });
            } else {
                c.over().await;
                assert_eq!(c.w.events(), vec![old.clone()], "moves={moves}: gone right after that");
                assert!(c.prior().await.1.stands());
            }
        }
    }
    let c = Call::again(&old, Lang::ZhTw).await;
    c.goes(&["我的預約還在嗎？", &format!("在，{}。", say(&old, Lang::ZhTw)), "我還沒決定要不要改。"]);
    assert!(taken_back(&c).await.is_none());
    c.over().await;
    assert_eq!(c.w.events(), vec![old]);
}

/// The AI says that it has let it go, and it is still booked.
#[tokio::test]
async fn one_said_to_be_off_and_booked_is_put_right() {
    let at = next(Weekday::Tue, 10);
    for (code, said, wrong) in [("zh-TW", "好的，已經幫您取消了。", true), ("en", "Alright, your appointment has been cancelled.", true), ("el", "Όπως και να έχει, απελευθέρωσα τη θέση ώστε να μην έχετε καμία δέσμευση.", true), ("zh-TW", "好的，到時候見。", false)] {
        let c = booked(&at, code).await;
        c.caller("...");
        c.ai(said);
        let matter = c.s.book.said_done();
        assert_eq!(matter.is_some(), wrong, "{said}");
        if let Some(matter) = matter {
            assert_eq!(matter, OpenMatter::Set(at.clone()));
            let talk = c.s.book.book().talk;
            assert!(c.s.said_done_note(&matter, &talk).contains("still booked"));
            c.s.book.put_right(&matter);
            assert_eq!(c.s.book.said_done(), None, "once");
        }
    }
}