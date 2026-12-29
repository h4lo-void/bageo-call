// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! It is booked, the AI goes on to ask something, and the caller's answer has a "no" or a
//! "cancel" in it: what becomes of the booking, and what the owner reads.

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
