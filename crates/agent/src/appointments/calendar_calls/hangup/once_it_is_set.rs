// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! It is booked, the AI goes on to ask something, and the caller's answer has a "no" or a
//! "cancel" in it: what becomes of the booking, and what the owner reads. The same words
//! before it is booked, and about one from before the call.

use super::*;

fn lang(code: &str) -> Lang {
    Lang::parse_any(code).unwrap()
}

/// Booked at `at`; `done` is what the AI says next, `said` the caller's last words.
async fn told_then(at: &str, code: &str, done: &str, said: &str) -> Call {
    let c = Call::new(world("rw").await, &usual("direct"), lang(code)).await;
    c.caller("...");
    c.books(at).await;
    c.ai(&done.replace("{when}", &say(at, lang(code))));
    c.caller(said);
    c.over().await;
    c
}

/// (language, the AI's words, the caller's): what took a booking off that they wanted.
const OF_SOMETHING_ELSE: &[(&str, &str, &str)] = &[
    ("zh-TW", "好的，已經幫您預約好了，{when}。請問還需要預約其他時間嗎？", "不用預約了，謝謝。"),
    ("zh-TW", "好的，已經幫您預約{when}。還有其他需要幫忙的嗎？", "不用約了，就這樣，謝謝。"),
    ("zh-TW", "已經幫您訂好{when}了。需要順便幫您訂下一次的時間嗎？", "下一次先不訂，到時候再說，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。需要順便預約染髮嗎？", "染髮先不約，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。還有其他需要嗎？", "沒有了，我先生說他不約了，就我一個人。"),
    ("zh-TW", "已經幫您預約好了，{when}。請問還有其他需要幫忙的嗎？", "不用了，其他的先不約，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。要不要順便幫您約下個月的回診？", "下個月的先不要約，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}，到時候見。", "好，那我朋友我再問他，他上次說不約了。"),
    ("en", "You're all set for {when}. Would you like to book anything else?", "No, don't book anything else, that's all. Thanks."),
    ("en", "You're booked for {when}. Would you like me to book the follow-up as well?", "No, don't book the follow-up yet, thanks."),
    ("ja", "{when}でご予約を承りました。リマインドのメッセージはお送りしますか？", "いえ、なしでお願いします。ありがとうございます。"),
    ("ja", "{when}でご予約を承りました。折り返しのお電話は必要ですか？", "折り返しはなしでお願いします。"),
    ("id", "Baik, janji temu Anda sudah dijadwalkan pada {when}. Ada lagi yang bisa dibantu?", "Tidak, yang satunya nggak jadi. Terima kasih."),
];

#[tokio::test]
async fn m277_h_a_no_to_something_else_takes_no_booking_off() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, done, said) in OF_SOMETHING_ELSE {
        let c = told_then(&at, code, done, said).await;
        if c.w.events() != vec![at.clone()] || c.left().len() != 1 {
            wrong.push(format!("{done} / {said}"));
        }
    }
    assert!(wrong.is_empty(), "taken off: {wrong:#?}");
}

/// The same words of the booking itself still take it off.
#[tokio::test]
async fn m277_h_one_they_want_no_more_is_off() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, done, said) in [
        ("zh-TW", "已經幫您預約好了，{when}。", "啊不好意思，還是幫我取消好了。"),
        ("zh-TW", "已經幫您預約好了，{when}。還有其他需要嗎？", "等等，先不要約好了，我再打來。"),
        ("en", "You're booked for {when}. Would you like a reminder text?", "Actually, please cancel the appointment."),
        ("ja", "{when}でご予約を承りました。", "すみません、やっぱりキャンセルでお願いします。"),
    ] {
        let c = told_then(&at, code, done, said).await;
        if !c.w.events().is_empty() || !c.left().is_empty() {
            wrong.push(format!("{done} / {said}: {}", todo_of(&c)));
        }
    }
    assert!(wrong.is_empty(), "not taken off: {wrong:#?}");
}

/// What the owner reads of it: booked, to be asked about, or nothing any more.
fn reads(c: &Call) -> &'static str {
    let todo = todo_of(c);
    match c.w.events().len() {
        0 => "off",
        _ if todo.contains("已排入預約") && !todo.contains("請確認") && c.left().iter().all(|a| a.taken_back.is_empty()) => "booked",
        _ if todo.contains("對方後來說先不要，請確認。") => "ask",
        _ => "?",
    }
}

/// A no to a question about something of its own, and something else to be cancelled.
const ANSWERS: &[(&str, &str, &str)] = &[
    ("zh-TW", "已經幫您預約好了，{when}。還有其他需要嗎？", "沒有了，其他的到時候再說，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。還有其他需要嗎？", "沒事了，剩下的以後再說吧。"),
    ("zh-TW", "已經幫您預約好了，{when}。請問怎麼稱呼您？", "不用了，他知道我是誰。"),
    ("zh-TW", "已經幫您預約好了，{when}。需要傳簡訊提醒您嗎？", "不用，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。", "好，我想想還有什麼事，沒有了，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。需要請他回電給您嗎？", "不用，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。方便留一下您的大名嗎？", "不用了。"),
    ("zh-TW", "已經幫您預約好了，{when}，到時候見。", "好。那如果臨時不約了要怎麼取消？"),
    ("zh-TW", "已經幫您預約好了，{when}，到時候見。", "好，如果臨時有事我再打來取消。"),
    ("zh-TW", "已經幫您預約好了，{when}。請問要做什麼項目？", "剪頭髮就好，不要染。"),
    ("zh-TW", "已經幫您預約好了，{when}。請問幾位？", "兩位，不用包廂。"),
    ("en", "You're booked for {when}. Would you like a reminder text?", "No, never mind the reminder. Thanks, bye."),
    ("en", "You're booked for {when}. Can I get your name?", "No need, he knows me. Bye."),
    ("en", "You're booked for {when}. Anything else?", "No worries, that's it. I'll think about the other thing later."),
    ("en", "You're booked for {when}. Would you like him to call you back?", "No, that's fine. Thanks."),
    ("ja", "{when}でご予約を承りました。他のご予約もなさいますか？", "いえ、結構です。失礼します。"),
    ("ko", "{when} 예약되었습니다. 알림 문자를 보내 드릴까요?", "아니요, 됐어요. 감사합니다."),
    // Something else is cancelled.
    ("zh-TW", "已經幫您預約好了，{when}。", "好，那我原本在別家約的就可以取消了，謝謝。"),
    ("zh-TW", "已經幫您預約好了，{when}。", "對了，提醒簡訊幫我取消，我會記得。"),
    ("zh-TW", "已經幫您預約好了，{when}。", "好。另外麻煩跟王先生說，禮拜五的飯局取消。"),
    ("zh-TW", "已經幫您預約好了，{when}。", "謝謝。我之前網路上訂的那個我自己會去取消。"),
    ("zh-TW", "已經幫您預約好了，{when}。", "好，那染髮幫我取消，剪頭髮就好。"),
    ("en", "You're booked for {when}.", "Perfect, then I can cancel my other appointment at the clinic. Thanks."),
    ("en", "You're booked for {when}.", "Great. Please also tell him the Friday dinner is cancelled."),
    ("en", "You're booked for {when}.", "Thanks. And cancel the reminder text, I'll remember."),
    ("ja", "{when}でご予約を承りました。", "ありがとうございます。あと、金曜日の会食はキャンセルでお願いしますとお伝えください。"),
];

/// Nothing of it is put to the owner as a doubt, and the caller gets their text.
#[tokio::test]
async fn m277_i_an_answer_to_something_else_is_no_doubt() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, done, said) in OF_SOMETHING_ELSE.iter().chain(ANSWERS) {
        let c = told_then(&at, code, done, said).await;
        let tasks = c.w.tasks_of(&c.s, CALLER).await;
        let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
        for t in &tasks {
            c.w.owner(&rt, &calls).text_booked(&Client::new(), &t.id).await;
        }
        let texts = c.w.texts().len();
        if reads(&c) != "booked" || texts != 1 {
            wrong.push(format!("{}, {texts} texts: {done} / {said}", reads(&c)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// They may not come after all: the owner asks, and no text says that it is booked. What they
/// have not decided on is in [`super::not_decided`].
#[tokio::test]
async fn m277_i_a_doubt_about_the_booking_is_still_one() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, done, said) in [
        ("zh-TW", "已經幫您預約好了，{when}。還有其他需要嗎？", "嗯，那天可能不行。"),
        ("zh-TW", "已經幫您預約好了，{when}。請問怎麼稱呼您？", "等一下，那天可能不行。"),
        ("zh-TW", "已經幫您預約好了，{when}。需要傳簡訊提醒您嗎？", "啊，那天我沒空。"),
        ("zh-TW", "已經幫您預約好了，{when}。您確定嗎？", "不用了。"),
        ("en", "You're booked for {when}. Can I get your name?", "Hmm, I may have to cancel that day."),
        ("ja", "{when}でご予約を承りました。お名前をいただけますか？", "すみません、その日は行けないかもしれません。"),
    ] {
        let c = told_then(&at, code, done, said).await;
        let tasks = c.w.tasks_of(&c.s, CALLER).await;
        let (rt, calls) = (c.w.texting("direct").await, c.w.calls());
        for t in &tasks {
            c.w.owner(&rt, &calls).text_booked(&Client::new(), &t.id).await;
        }
        if reads(&c) != "ask" || !c.w.texts().is_empty() {
            wrong.push(format!("{}: {done} / {said}", reads(&c)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Asked back in full, they say yes and are gone before it is booked. What is no yes yet
/// waits for the owner; a yes with something else beside it is booked.
#[tokio::test]
async fn m277_l_a_yes_that_is_not_one_yet_books_nothing() {
    let at = next(Weekday::Tue, 10);
    let mut wrong = Vec::new();
    for (code, said, booked) in [
        ("zh-TW", "對，那個時間應該可以，我再確認一下行事曆。", false),
        ("zh-TW", "對，先這樣，我確定了再打給你。", false),
        ("zh-TW", "好啊，如果那天沒下雨的話。", false),
        ("zh-TW", "對，但是我要先問我先生，晚點再跟你說。", false),
        ("en", "Yeah, that should work, I think. Let me double check my schedule.", false),
        ("ja", "はい、でも一度確認してからまたお電話します。", false),
        ("fr", "D'accord, je réfléchis.", false),
        ("fr", "D'accord, merci.", true),
        ("zh-TW", "對，沒錯。", true),
        ("zh-TW", "對。多少錢？", true),
        ("zh-TW", "應該可以吧。", false),
        ("zh-TW", "對，如果有問題再打給我，謝謝。", true),
        ("en", "Yes, please. If anything comes up I'll call you.", true),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang(code)).await;
        c.caller(&format!("我想約{}。", say(&at, Lang::ZhTw)));
        propose(&c.s, &at, json!({ "confirmed_by_caller": false, "replaces_previous": false, "moves_earlier": false })).await;
        c.ai(&match code {
            "en" => format!("Just to confirm, you would like {}, correct?", say(&at, Lang::En)),
            "ja" => format!("{}のご予約でよろしいでしょうか。", say(&at, Lang::Ja)),
            "fr" => format!("Vous souhaitez donc {}, c'est bien ça ?", say(&at, Lang::Fr)),
            _ => format!("請問是要約{}嗎？", say(&at, Lang::ZhTw)),
        });
        c.caller(said);
        c.over().await;
        let left = c.left();
        let ok = left.len() == 1 && left[0].start == at && if booked { c.w.events() == vec![at.clone()] && left[0].status == BOOKED } else { c.w.events().is_empty() && left[0].status == PENDING };
        if !ok {
            wrong.push(format!("booked, {}: {said} {:?}", !booked, brief(&left)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// It takes the model's word too: only it hears whom a yes was said to. Left out once, it
/// is told to send it, and what they agreed to is booked when they hang up all the same;
/// not when it goes on without, nor when they only showed that they listen. What nobody
/// listed does not stand against that word, what is known to be a doubt does.
#[tokio::test]
async fn a_yes_takes_the_word_of_the_model_as_well() {
    let at = next(Weekday::Tue, 10);
    for (said, sent, booked) in [
        ("Yes, thank you.", vec![], true), ("Yes, thank you.", vec![false], true), ("Yes, thank you.", vec![false, false], false), ("Yes, thank you.", vec![false, true], true), ("Uh-huh.", vec![], false), ("Yeah, the roster is still at the shop.", vec![true], true), ("Yeah, I still have to look at the roster.", vec![true], false),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::En).await;
        c.caller("I'd like to come in.");
        propose(&c.s, &at, json!({ "confirmed_by_caller": false })).await;
        c.ai(&format!("Just to confirm, you would like {}, correct?", say(&at, Lang::En)));
        c.caller(said);
        for yes in &sent {
            let v = propose(&c.s, &at, json!({ "confirmed_by_caller": yes })).await;
            assert_eq!(v["status"] == "booked", *yes && booked, "{said} {sent:?}: {v}");
            assert!(*yes || v["tell_caller"].as_str().unwrap().contains("confirmed_by_caller = true"), "{v}");
        }
        c.over().await;
        assert_eq!(c.w.events() == vec![at.clone()], booked, "{said} {sent:?}: {:?}", brief(&c.left()));
    }
}
/// They have one from before the call, and speak of cancelling: the owner is told that
/// they want that only when they may mean theirs.
#[tokio::test]
async fn m277_k_only_a_wish_to_cancel_theirs_is_put_to_the_owner() {
    let at = next(Weekday::Tue, 10);
    let still = format!("您的預約是{}，還在。", say(&at, Lang::ZhTw));
    let mut wrong = Vec::new();
    for (code, lines, asked) in [
        ("zh-TW", vec!["我想請王先生回電，我要問取消信用卡的事。", "好的，我會轉達。", "好，謝謝。"], false),
        ("zh-TW", vec!["我朋友陳小姐說她禮拜五的要取消，她等一下會自己打來。", "好的。", "謝謝。"], false),
        ("en", vec!["Hi, I'm calling about cancelling my gym membership, can he call me back?", "Sure, I'll pass that on.", "Thanks, bye."], false),
        ("zh-TW", vec!["我的預約還在嗎？我怕被取消了。", &still, "好，謝謝。"], false),
        ("zh-TW", vec!["我怕你們把我的預約取消了，還在嗎？", &still, "好，謝謝。"], false),
        ("ko", vec!["제 예약 아직 있나요? 취소될까 봐서요.", "네, 그대로 있습니다.", "네, 감사합니다."], false),
        ("zh-TW", vec!["我怕來不及，幫我把預約取消了吧。", "請問您貴姓？", "我姓陳。"], true),
        ("zh-TW", vec!["我想取消預約。", "請問您貴姓？", "我姓陳。"], true),
        ("zh-TW", vec!["我的預約會被取消嗎？", &still, "那幫我取消好了，我那天沒空。"], true),
        ("en", vec!["I'd like to cancel my appointment.", "May I have your name?", "Alex. Bye."], true),
    ] {
        let c = Call::again(&at, lang(code)).await;
        c.goes(&lines);
        let todo = c.over().await.todo.unwrap_or_default();
        let a = c.prior().await.1;
        if c.w.events() != vec![at.clone()] || (a.cancel_asked, todo.contains("對方要求取消，但沒有執行")) != (asked, asked) {
            wrong.push(format!("asked={}: {} {todo}", a.cancel_asked, lines.join(" / ")));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
