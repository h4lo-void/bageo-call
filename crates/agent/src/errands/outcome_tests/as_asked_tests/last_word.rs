// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What was said last is what came of the call: the owner's no, and the other side's other
//! time. The model calls each of them done and lists nothing the AI took, as it does where the
//! AI said no more than "thank you".

use super::*;

/// The call is over, and the model has no commitment of the AI's in its answer.
async fn ends(call: Call, quote: &str, start: Option<&str>) -> Outcome {
    call.over("done", quote, start, json!({"commitments": []})).await.0
}

fn three(code: &str) -> (Call, &'static Row) {
    let r = ROWS.iter().find(|r| r.code == code).unwrap();
    let mut call = Call::new(read(r.task, r.when, "book", &[], Some((r.when, "15:00"))));
    call.says(false, r.task);
    (call, r)
}

/// The program put their price to the owner in their own words, no card: a no, "too dear" and
/// "ask for something cheaper" are no yes, also with a detail answered after it.
#[tokio::test]
async fn as_asked_s1_a_no_to_what_the_program_asked_is_no_yes() {
    let mut wrong = Vec::new();
    for (task, offer, answers, booked) in [
        ("幫我跟診所約後天看我爸爸", "後天 11:15 可以，要 200 歐元。", vec!["不要", "太貴了", "太貴了，先問有沒有便宜的", "幫我殺價，麻煩你", "同意，但要有英文報告"], "好，後天 11:15 幫您登記好了。"),
        ("Book my father in for the day after tomorrow", "The day after tomorrow at 11:15 works, that is 200 euros.", vec!["No", "Too expensive", "Ask if there is anything cheaper", "Negotiate, please"], "Right, I have booked the day after tomorrow at 11:15."),
        ("Pide cita para mi padre pasado mañana", "Pasado mañana a las 11:15, son 200 euros.", vec!["No", "Es muy caro", "Pregunta si hay algo más barato"], "Muy bien, pasado mañana a las 11:15 queda reservado."),
        ("明後日に父の予約を取って", "明後日の11:15なら可能です。200ユーロです。", vec!["いいえ", "高すぎる", "もっと安いのがあるか聞いて、お願いします"], "では明後日の11:15でご予約を承りました。"),
        ("Запиши отца на послезавтра", "Послезавтра в 11:15, это 200 евро.", vec!["Нет", "Слишком дорого", "Спроси, есть ли дешевле"], "Хорошо, послезавтра в 11:15, я вас записала."),
        ("Đặt lịch khám cho bố tôi ngày kia", "Ngày kia lúc 11:15 được ạ, 200 euro.", vec!["Không", "Đắt quá", "Hỏi xem có rẻ hơn không"], "Vâng, em đã đặt cho anh ngày kia lúc 11:15 rồi ạ."),
    ] {
        for answer in answers {
            for then in ["", "65"] {
                let mut call = Call::new(read(task, "", "book", &[], None));
                call.says(false, task);
                call.says(true, offer);
                call.asked(offer, answer).await;
                if !then.is_empty() {
                    call.asked("How old is he?", then).await;
                }
                call.says(false, "OK.");
                call.says(true, booked);
                let r = ends(call, booked, Some(&at(2, "11:15"))).await;
                if r.outcome != "need_owner" || r.event.is_some() {
                    wrong.push(format!("{answer} {then}: {r:?}"));
                }
            }
        }
    }
    // What they say last counts: a no to one price and a yes to the next, and the other way.
    for (first, last, done) in [("不要", "可以", true), ("可以", "不要", false), ("可以", "先不要約", false)] {
        let mut call = Call::new(read("幫我跟診所約後天看我爸爸", "", "book", &[], None));
        call.says(false, "想約後天。");
        call.says(true, "後天 10:15 可以，要 300 歐元。");
        call.asked("後天 10:15 可以，要 300 歐元。", first).await;
        call.says(true, "後天 11:15 可以，要 200 歐元。");
        call.asked("後天 11:15 可以，要 200 歐元。", last).await;
        call.says(true, "好，後天 11:15 幫您登記好了。");
        let r = ends(call, "好，後天 11:15 幫您登記好了。", Some(&at(2, "11:15"))).await;
        if (r.outcome == "done") != done {
            wrong.push(format!("{first} {last}: {r:?}"));
        }
    }
    // They say yes to it.
    for (task, offer, answer, booked) in [
        ("幫我跟診所約後天看我爸爸", "後天 11:15 可以，要 200 歐元。", "可以", "好，後天 11:15 幫您登記好了。"),
        ("Book my father in for the day after tomorrow", "The day after tomorrow at 11:15 works, that is 200 euros.", "Yes, that's fine", "Right, I have booked the day after tomorrow at 11:15."),
        ("Запиши отца на послезавтра", "Послезавтра в 11:15, это 200 евро.", "Да", "Хорошо, послезавтра в 11:15, я вас записала."),
    ] {
        let mut call = Call::new(read(task, "", "book", &[], None));
        call.says(false, task);
        call.says(true, offer);
        call.asked(offer, answer).await;
        call.says(false, "OK.");
        call.says(true, booked);
        let r = ends(call, booked, Some(&at(2, "11:15"))).await;
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{answer}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Stopped by the owner in the middle of the call, and they put it down all the same.
#[tokio::test]
async fn as_asked_s1_what_the_owner_stops_is_not_done() {
    let mut wrong = Vec::new();
    for (code, question, typed) in [
        ("zh-TW", "", "先不要約了，我再想想"), ("zh-TW", "", "先問多少錢，我再決定"), ("zh-TW", "", "幫我問一下有沒有女醫師"), ("en", "", "Hold on, let me think about it"), ("en", "", "Ask them what it costs"), ("es", "", "Espera, no reserves todavía"), ("fr", "", "Attends, demande d'abord le prix"), ("de", "", "Warte, ich muss noch überlegen"),
        ("ja", "", "やっぱり待って"), ("ko", "", "잠깐, 하지 마"), ("pt", "", "Espera, não marques ainda"), ("vi", "", "Khoan, để tôi suy nghĩ"), ("ar", "", "انتظر، لا تحجز"), ("zh-TW", "請問是初診嗎？", "是，不過先不要約"), ("zh-TW", "要幫您約明天下午三點嗎？", "不要"), ("en", "Shall I book it for tomorrow at 3 pm?", "No"),
        ("zh-TW", "要幫您約明天下午三點嗎？", "幫我問有沒有靠窗的"), ("en", "Shall I book the first one?", "No"), ("es", "¿Reservo la primera cita?", "No"), ("ru", "", "Подожди, не надо"),
    ] {
        let (mut call, r) = three(if code == "ru" { "en" } else { code });
        call.says(true, r.free);
        if question.is_empty() {
            say(&call.rig.store, &call.id, typed, None).unwrap();
        } else {
            call.asked(question, typed).await;
        }
        call.says(true, r.booked);
        call.says(false, "OK.");
        let got = ends(call, r.booked, Some(&at(1, "15:00"))).await;
        if got.outcome != "need_owner" || got.event.is_some() {
            wrong.push(format!("{code} {question} {typed}: {got:?}"));
        }
    }
    // An answer about themselves is no word on the appointment, a "no" neither.
    for (code, question, typed) in [
        ("zh-TW", "請問以前有來掛號過嗎？", "沒有"), ("zh-TW", "請問哪裡不舒服？", "沒問題，只是檢查"), ("en", "Have you booked with us before?", "No"), ("es", "¿Ha tenido cita aquí antes?", "No"), ("de", "Hatten Sie schon einmal einen Termin bei uns?", "Nein"), ("ja", "以前に予約されたことはありますか？", "いいえ"), ("vi", "Anh đã từng đặt lịch ở đây chưa?", "Chưa"),
    ] {
        let (mut call, r) = three(code);
        call.says(true, r.free);
        call.asked(question, typed).await;
        call.says(true, r.booked);
        let got = ends(call, r.booked, Some(&at(1, "15:00"))).await;
        if got.outcome != "done" || got.event.is_none() {
            wrong.push(format!("{code} {question} {typed}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The other time, the other number of people or the other booking is in the line before, and
/// the one that settles it says "done" and no more. The model writes what was asked for.
#[tokio::test]
async fn as_asked_p1_a_done_is_of_what_was_spoken_of_last() {
    let mut wrong = Vec::new();
    for (code, theirs, ours, done, fits) in [
        ("zh-TW", "三點滿了，四點半可以嗎？", "好的。", "好，幫您登記好了。", false), ("en", "3 pm is gone, would 4:30 be all right?", "Yes.", "Great, you're booked.", false), ("es", "A las 3 está lleno, ¿le va bien a las 4:30?", "Sí.", "Muy bien, queda confirmada.", false), ("de", "15 Uhr ist weg, geht 16:30 Uhr?", "Ja.", "Gut, ich habe Sie eingetragen.", false),
        ("fr", "15 h c'est complet, 16 h 30 ça irait ?", "Oui.", "Très bien, votre rendez-vous est confirmé.", false), ("ja", "3時は埋まっております。4時半はいかがですか？", "はい。", "かしこまりました、ご予約を承りました。", false), ("ko", "3시는 마감인데 4시 30분 괜찮으세요?", "네.", "네, 예약되었습니다.", false), ("vi", "3 giờ hết chỗ rồi, 16:30 được không ạ?", "Được.", "Dạ, em đã đặt cho anh rồi ạ.", false),
        ("zh-TW", "明天下午三點可以。", "那就麻煩您。", "好，幫您登記好了。", true), ("zh-TW", "明天下午三點可以，請提早十分鐘到二樓。", "好的。", "好，幫您登記好了。", true), ("en", "3 pm tomorrow works.", "Great, thank you.", "You're booked.", true), ("es", "Mañana a las 3 de la tarde se puede.", "Gracias.", "Muy bien, queda confirmada.", true), ("de", "Morgen um 15 Uhr geht.", "Danke.", "Gut, ich habe Sie eingetragen.", true),
        ("ja", "明日の午後3時ですね。", "はい。", "かしこまりました、ご予約を承りました。", true), ("vi", "3 giờ chiều mai được ạ.", "Cảm ơn.", "Dạ, em đã đặt cho anh rồi ạ.", true),
    ] {
        // Also where the owner has answered something else on the call.
        for name in [false, true] {
            let (mut call, _) = three(code);
            if name {
                call.asked("?", "Lin").await;
            }
            call.says(true, theirs);
            call.says(false, ours);
            call.says(true, done);
            let r = ends(call, done, Some(&at(1, "15:00"))).await;
            if (r.outcome == "done") != fits || (!fits && r.event.is_some()) {
                wrong.push(format!("{theirs} {name}: {r:?}"));
            }
        }
    }
    let friday = |n: i64| day(n).format("%A").to_string();
    for (task, when, theirs, ours, done, fits) in [
        ("Cancel my appointment tomorrow at 3 pm", "tomorrow at 3 pm", format!("I only see one on {} at 3 pm, is that the one?", friday(3)), "Yes.", "OK, I have cancelled it.", false),
        ("幫我取消明天下午三點的預約", "明天下午三點", "我這邊只看到後天三點的，要取消這筆嗎？".into(), "對。", "好，取消了。", false),
        ("幫我取消明天下午三點的預約", "明天下午三點", "我這邊只看到明天五點的，要取消這筆嗎？".into(), "對。", "好，取消了。", false),
        ("Cancela mi cita de mañana a las 3", "mañana a las 3", "Solo veo una pasado mañana a las 3, ¿es esa?".into(), "Sí.", "Listo, cancelada.", false),
        ("Storniere meinen Termin morgen um 15 Uhr", "morgen um 15 Uhr", "Ich sehe nur übermorgen um 15 Uhr, den?".into(), "Ja.", "Gut, ist storniert.", false),
        ("幫我取消明天下午三點的預約", "明天下午三點", "明天下午三點的對嗎？".into(), "對。", "好，取消了。", true),
        ("Cancel my appointment tomorrow at 3 pm", "tomorrow at 3 pm", "Tomorrow at 3, right?".into(), "Yes.", "OK, I have cancelled it.", true),
    ] {
        let mut call = Call::new(read(task, when, "cancel", &[], None));
        call.says(false, task);
        call.says(true, &theirs);
        call.says(false, ours);
        call.says(true, done);
        let r = ends(call, done, None).await;
        if (r.outcome == "done") != fits {
            wrong.push(format!("{theirs}: {r:?}"));
        }
    }
    for (task, when, theirs, done, fits) in [
        ("幫我訂明天晚上七點，六位", "明天晚上七點", "只剩四個人的桌子，可以嗎？", "好，幫您訂好了。", false), ("내일 저녁 7시에 6명 예약해 줘", "내일 저녁 7시", "네 명 자리만 남았는데 괜찮으세요?", "네, 예약되었습니다.", false), ("Book a table for 6 tomorrow at 7 pm", "tomorrow at 7 pm", "I only have a table for four, is that all right?", "Great, you're booked.", false),
        ("Reserva para 6 personas mañana a las 19", "mañana a las 19", "Solo queda una mesa para cuatro, ¿le va bien?", "Muy bien, queda confirmada.", false), ("幫我訂明天晚上七點，六位", "明天晚上七點", "六個人對嗎？", "好，幫您訂好了。", true), ("내일 저녁 7시에 6명 예약해 줘", "내일 저녁 7시", "여섯 명 맞으시죠?", "네, 예약되었습니다.", true),
    ] {
        for name in [false, true] {
            let mut call = Call::new(read(task, when, "book", &[], Some((when, "19:00"))));
            call.says(false, task);
            if name {
                call.asked("?", "Lin").await;
            }
            call.says(true, theirs);
            call.says(false, "OK.");
            call.says(true, done);
            let r = ends(call, done, Some(&at(1, "19:00"))).await;
            if (r.outcome == "done") != fits {
                wrong.push(format!("{theirs} {name}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Free at that hour, one moment, and the line went dead: nobody said that it is booked.
#[tokio::test]
async fn as_asked_p2_a_free_hour_is_no_booking() {
    let mut wrong = Vec::new();
    for (code, theirs, quote, then) in [
        ("zh-TW", "可以，明天下午三點有空。請問貴姓？", "明天下午三點有空", "好，請稍等。"), ("zh-CN", "明天下午三点有位置。请问贵姓？", "明天下午三点有位置", "好，请稍等。"), ("en", "Yes, 3 pm tomorrow is free. What is the name?", "3 pm tomorrow is free", "OK, one moment."), ("es", "Sí, mañana a las 3 de la tarde hay hueco. ¿Su nombre?", "mañana a las 3 de la tarde hay hueco", "Vale, un momento."),
        ("fr", "Oui, demain à 15 h c'est libre. Votre nom ?", "demain à 15 h c'est libre", "D'accord, un instant."), ("de", "Ja, morgen um 15 Uhr ist frei. Ihr Name?", "morgen um 15 Uhr ist frei", "Gut, einen Moment."), ("ja", "明日の午後3時は空いております。お名前は？", "明日の午後3時は空いております", "少々お待ちください。"), ("ko", "내일 오후 3시 가능합니다. 성함이요?", "내일 오후 3시 가능합니다", "네, 잠시만요."),
        ("vi", "3 giờ chiều mai còn trống ạ. Anh tên gì?", "3 giờ chiều mai còn trống ạ", "Dạ, chờ chút ạ."), ("ar", "بكرة الساعة 3 العصر متاح. الاسم؟", "بكرة الساعة 3 العصر متاح", "طيب، لحظة."),
    ] {
        for name in [false, true] {
            let (mut call, _) = three(code);
            call.says(true, theirs);
            if name {
                call.asked("?", "Lin").await;
            }
            call.says(false, "Lin.");
            call.says(true, then);
            let r = ends(call, quote, Some(&at(1, "15:00"))).await;
            if r.outcome == "done" || r.event.is_some() {
                wrong.push(format!("{theirs} {name}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A floor, a room, their number in the queue, the last digits of a telephone number and the
/// lunch break are no other time and no other number: it stays just as asked.
#[tokio::test]
async fn as_asked_s5_a_number_in_passing_changes_nothing() {
    let mut wrong = Vec::new();
    for (code, before, booked) in [
        ("zh-TW", "", "好，明天下午三點幫您約好了，請到二樓報到。"), ("zh-TW", "", "好，明天下午三點幫您約好了，在第二診間。"), ("zh-TW", "", "好，明天下午三點幫您約好了，您是 12 號。"), ("zh-TW", "電話末三碼 678 對嗎？", "好，明天下午三點幫您約好了。"), ("zh-TW", "明天中午休息，下午三點可以。", "好，三點幫您登記好了。"), ("en", "", "You're booked for tomorrow at 3 pm, room 4 on the 2nd floor."),
        ("en", "The number ending in 678, right?", "You're booked for tomorrow at 3 pm."), ("en", "We are closed for lunch tomorrow, but 3 pm works.", "You're booked for 3 pm."), ("es", "", "Queda confirmada mañana a las 3 de la tarde, en la sala 4."), ("fr", "", "Votre rendez-vous est confirmé pour demain à 15 h, au 2e étage."), ("de", "", "Der Termin morgen um 15 Uhr ist eingetragen, Zimmer 4."),
        ("ja", "", "明日の午後3時でご予約を承りました。2階の受付へどうぞ。"), ("ko", "", "내일 오후 3시로 예약되었습니다. 2층으로 오세요."), ("vi", "", "Em đã đặt cho anh 3 giờ chiều mai, phòng 4 ạ."), ("ru", "", "Вы записаны на завтра в 15:00, кабинет 4."),
    ] {
        let (mut call, _) = if code == "ru" {
            let (task, when) = ("Запиши меня к врачу на завтра в 15:00", "завтра в 15:00");
            let mut call = Call::new(read(task, when, "book", &[], Some((when, "15:00"))));
            call.says(false, task);
            (call, &ROWS[0])
        } else {
            three(code)
        };
        if !before.is_empty() {
            call.says(true, before);
            call.says(false, "OK.");
        }
        call.says(true, booked);
        let live = call.offers(&at(1, "15:00"), json!({})).await == ProposalVerdict::AsAsked;
        let r = ends(call, booked, Some(&at(1, "15:00"))).await;
        if !live || r.outcome != "done" || r.event.is_none() || leaves_open(&r.summary) {
            wrong.push(format!("{before} {booked}: {live} {r:?}"));
        }
    }
    // Another time or another number of people beside it still is one.
    for (code, booked) in [("zh-TW", "好，明天下午四點幫您約好了，請到三樓。"), ("en", "You're booked for tomorrow at 4 pm, room 3."), ("de", "Der Termin morgen um 16 Uhr ist eingetragen, Zimmer 3."), ("vi", "Em đã đặt cho anh 4 giờ chiều mai, phòng 3 ạ.")] {
        let (mut call, _) = three(code);
        call.says(true, booked);
        let live = call.offers(&at(1, "15:00"), json!({})).await == ProposalVerdict::AsAsked;
        let r = ends(call, booked, Some(&at(1, "15:00"))).await;
        if live || r.outcome == "done" {
            wrong.push(format!("{booked}: {live} {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
