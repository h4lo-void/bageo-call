// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

/// January 2030; the 8th is a Tuesday.
fn at() -> NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2030, 1, 8).unwrap().and_hms_opt(10, 0, 0).unwrap()
}

fn talk(lines: &[(bool, &str)]) -> Vec<Line> {
    lines.iter().map(|(caller, text)| Line { caller: *caller, text: text.to_string() }).collect()
}

/// What becomes of an appointment when the caller says `said` to `ai`, once it is set.
fn becomes(ai: &str, said: &str) -> &'static str {
    let lines = talk(&[(false, ai), (true, said)]);
    if calls_off(&lines, at(), true, 1, None) {
        return "off";
    }
    match after_set(&lines, at(), None) {
        AfterSet::Off => "off",
        AfterSet::Doubt(_) => "ask",
        AfterSet::Stands => "booked",
    }
}

fn wrong(want: &str, rows: &[(&str, &str)]) -> Vec<String> {
    rows.iter().filter(|(ai, said)| if want == "kept" { becomes(ai, said) == "off" } else { becomes(ai, said) != want }).map(|(ai, said)| format!("{}, not {want}: {ai} / {said}", becomes(ai, said))).collect()
}

/// Said of another time, another service, somebody else, a reminder or what the AI asked:
/// the one that is set is not taken off.
#[test]
fn no_to_something_else_takes_nothing_off() {
    let wrong = wrong("kept", &[
        ("已經預約好了。還要不要約下禮拜的？", "下禮拜先不約。"),
        ("已經預約好了。要一起訂按摩嗎？", "按摩先不訂了，謝謝。"),
        ("已經預約好了。", "我同事他說不訂了，就我自己去。"),
        ("已經預約好了。要幫您取消提醒簡訊嗎？", "好，取消。"),
        ("已經預約好了。", "提醒簡訊的話，幫我取消。"),
        ("已經預約好了。需要停車位嗎？", "不用訂了，我搭車。"),
        ("已經預約好了，到時候見。", "如果那天突然有事，我會打電話來取消。"),
        ("You're booked. Shall I put your daughter down as well?", "No, don't book her yet."),
        ("You're booked. Do you need a parking space?", "Scrap that, I'll take the bus."),
        ("You're booked.", "Great. My colleague changed her mind, she said don't book hers."),
        ("You're booked.", "The reminder, please cancel that."),
        ("ご予約を承りました。駐車場はご利用ですか？", "いえ、なしで大丈夫です。"),
        ("ご予約を承りました。次回のご予約もお取りしますか？", "次回はなしにしてください。"),
        ("ご予約を承りました。", "友達の分はなしでお願いします。"),
        ("예약되었습니다. 다음 예약도 잡아 드릴까요?", "아니요, 다음 건 예약하지 마세요."),
        ("예약되었습니다. 문자로 알려 드릴까요?", "그건 없던 걸로 해 주세요."),
        ("Su cita queda reservada. ¿Quiere reservar otra para su hijo?", "No, no la reserve, gracias."),
        ("Su cita queda reservada. ¿Le mando un recordatorio?", "No, cancele el recordatorio."),
        ("C'est réservé. Voulez-vous réserver aussi pour votre fils ?", "Non, ne réservez pas pour lui."),
        ("C'est réservé. Je vous envoie un rappel par SMS ?", "Non, annulez le rappel."),
        ("Der Termin ist gebucht. Soll ich den nächsten auch buchen?", "Nein, bitte nicht buchen."),
        ("Der Termin ist gebucht. Brauchen Sie einen Parkplatz?", "Nein, den Parkplatz bitte stornieren."),
        ("Está marcado. Quer marcar também para o seu filho?", "Não, não marca para ele."),
        ("Está marcado. Mando um lembrete?", "Não, cancela o lembrete."),
        ("La cita està reservada. Vol reservar una altra per al seu fill?", "No, no la reservi."),
        ("La cita està reservada. Li envio un recordatori?", "No, cancel·la el recordatori."),
        ("Tôi đã đặt rồi ạ. Anh có muốn đặt thêm cho con không ạ?", "Không, đừng đặt thêm."),
        ("Tôi đã đặt rồi ạ. Em gửi tin nhắn nhắc nhở nhé?", "Hủy tin nhắn đi."),
        ("Sudah saya jadwalkan. Mau sekalian dijadwalkan yang berikutnya?", "Nggak jadi yang itu."),
        ("Sudah saya jadwalkan. Mau saya kirim pengingat?", "Nggak jadi, terima kasih."),
        ("تم الحجز. تحب أحجز موعد تاني كمان؟", "لا، ما تحجزش."),
        ("تم الحجز. أبعتلك تذكير؟", "لا، الغي التذكير."),
        ("จองให้แล้วค่ะ จองครั้งหน้าด้วยเลยไหมคะ", "ครั้งหน้าไม่ต้องจองค่ะ"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "Right, book it" is no "don't" without its accents.
#[test]
fn a_yes_that_folds_like_a_no_takes_nothing_off() {
    assert_eq!(becomes("Tôi đã đặt rồi ạ.", "Đúng đặt lịch đó ạ."), "booked");
}

/// They want this very one no more: off, as before.
#[test]
fn one_taken_back_in_so_many_words_is_off() {
    let wrong = wrong("off", &[
        ("已經預約好了。", "等一下，先不要約好了。"),
        ("已經預約好了。請問怎麼稱呼您？", "啊，不好意思，剛剛的預約幫我取消。"),
        ("已經預約好了。那還要約嗎？", "不約了。"),
        ("已經預約好了。", "不好意思，幫我取消，下次再約。"),
        ("You're booked.", "Oh sorry, please cancel it."),
        ("You're booked.", "Hold on, don't book it."),
        ("You're booked. Can I get your name?", "Sorry, cancel the appointment please."),
        ("ご予約を承りました。", "すみません、やっぱりキャンセルしてください。"),
        ("예약되었습니다.", "죄송해요, 취소해 주세요."),
        ("Su cita queda reservada.", "Espere, mejor no la reserve."),
        ("C'est réservé.", "Pardon, annulez-le, s'il vous plaît."),
        ("Der Termin ist gebucht.", "Moment, bitte doch nicht buchen."),
        ("Está marcado.", "Espera, não marca."),
        ("La cita està reservada.", "Esperi, no la reservi."),
        ("Tôi đã đặt rồi ạ.", "Khoan, đừng đặt nữa."),
        ("Sudah saya jadwalkan.", "Tunggu, jangan dibooking."),
        ("تم الحجز.", "استنى، ما تحجزش."),
        ("จองให้แล้วค่ะ", "เดี๋ยวก่อนค่ะ ไม่จองแล้วค่ะ"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
