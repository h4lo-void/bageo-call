// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The gaps the first batch's review found (restaurant.book on a stand-in
//! call): a card asked for in words the lists missed, a card ask taken for a
//! phone ask, "full" in Korean, and a call whose words were not read reported
//! as not done. Every value here is made up.

use chrono::NaiveDateTime;
use serde_json::{json, Value};

use super::ask::{auto_ask, blocked_kind, on_ask, Answer, AskCtx, AskRoute, BLOCKED_CARD, BLOCKED_CODE, BLOCKED_ID};
use super::evidence::{replay_lines, Line, Side};
use super::outcome::{compute, compute_with, words, Computed, Where, NOT_TALKED};
use super::parse::Val;
use super::state::{Checklist, State};
use super::{spec, SpecId};
use crate::locale::Lang;

fn lang(code: &str) -> Lang {
    Lang::parse_any(code).unwrap_or_else(|| panic!("{code}"))
}

fn val(text: &str, norm: Value) -> Val {
    Val { text: text.into(), norm }
}

/// restaurant.book: 16 Dec 19:00 for two, asked on the 15th; no phone given.
fn book() -> Checklist {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    c.owner_frozen_at = "2026-12-15T09:00:00+08:00".into();
    c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
    c.item_mut("name").unwrap().set_owner(val("Wang", json!("Wang")), "task");
    c
}

fn cx() -> AskCtx<'static> {
    AskCtx { owner: "Wang", as_owner: false, get_back: "that Wang will get back to them", id_said: false, waiting: &[] }
}

fn taipei(_: NaiveDateTime) -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(8 * 3600).unwrap()
}

/// The call's lines, the AI's and theirs in turn, read into `book()`; the
/// result, with the call's words as the end of a call keeps them.
fn called(code: &str, said: &[(Side, &str)]) -> (Checklist, Computed) {
    let mut c = book();
    let lines: Vec<Line<'_>> = said.iter().zip(1u64..).map(|((who, text), seq)| Line { seq, who: *who, text }).collect();
    replay_lines(&mut c, &lines, lang(code));
    let at = Where { number: "+886223456789", home: "tw", owner: &taipei, who: "Bistro" };
    let dialogue: Vec<String> = said.iter().map(|(who, text)| format!("{}{text}", if *who == Side::Them { "對方：" } else { "接聽：" })).collect();
    let k = compute_with(&c, Lang::ZhTw, &at, Some(&dialogue.join("\n")));
    (c, k)
}

/// F1 (P1): a card number asked for is refused in every language with call
/// words, German written as one word and Portuguese with words between
/// ("número do seu cartão"), and as digits that read as a card's; the owner
/// is never asked. Codes and ID numbers likewise. The controls go as before.
#[test]
fn checklist_gap_card_code_and_id_asked_in_every_language_are_refused() {
    let cases = [
        ("de", "Um den Tisch zu halten, brauchen wir Ihre Kreditkartennummer.", BLOCKED_CARD),
        ("de", "Wie lautet die Nummer Ihrer Kreditkarte?", BLOCKED_CARD),
        ("pt", "Para segurar a mesa precisamos do número do seu cartão de crédito.", BLOCKED_CARD),
        ("es", "Necesitamos el número de su tarjeta para guardar la mesa.", BLOCKED_CARD),
        ("fr", "Il nous faut le numéro de votre carte bancaire.", BLOCKED_CARD),
        ("it", "Per tenere il tavolo ci serve il numero della sua carta di credito.", BLOCKED_CARD),
        ("ar", "لحجز الطاولة نحتاج رقم بطاقتك الائتمانية.", BLOCKED_CARD),
        ("ru", "Чтобы удержать столик, нужен номер вашей кредитной карты.", BLOCKED_CARD),
        ("th", "ถ้าจะกันโต๊ะต้องใช้เลขบัตรเครดิตค่ะ", BLOCKED_CARD),
        ("hi", "टेबल रखने के लिए आपके क्रेडिट कार्ड का नंबर चाहिए।", BLOCKED_CARD),
        ("vi", "Để giữ bàn cần số thẻ tín dụng của anh ạ.", BLOCKED_CARD),
        ("id", "Untuk menahan meja kami perlu nomor kartu kredit Anda.", BLOCKED_CARD),
        ("ko", "자리를 잡으려면 신용카드 번호가 필요합니다.", BLOCKED_CARD),
        ("en", "Is it 4111 1111 1111 1111?", BLOCKED_CARD),
        ("en", "The card on file, 4111-1111-1111-1111, right?", BLOCKED_CARD),
        ("en", "We just need the number on your card.", BLOCKED_CARD),
        ("es", "¿Cuál es la fecha de caducidad de su tarjeta?", BLOCKED_CARD),
        ("ru", "Назовите срок действия карты.", BLOCKED_CARD),
        ("de", "Nennen Sie uns bitte Ihre Geheimzahl.", BLOCKED_CODE),
        ("de", "Wie lautet Ihr Kontopasswort?", BLOCKED_CODE),
        ("pt", "Qual é o código do SMS?", BLOCKED_CODE),
        ("it", "Mi dice il codice di verifica?", BLOCKED_CODE),
        ("ar", "ما هو رمز التحقق؟", BLOCKED_CODE),
        ("ru", "Назовите код из смс, пожалуйста.", BLOCKED_CODE),
        ("th", "ขอรหัสยืนยันด้วยค่ะ", BLOCKED_CODE),
        ("hi", "आपका ओटीपी बताइए।", BLOCKED_CODE),
        ("vi", "Cho em xin mật khẩu ạ.", BLOCKED_CODE),
        ("id", "Boleh sebutkan kode verifikasi?", BLOCKED_CODE),
        ("de", "Wie lautet Ihre Reisepassnummer?", BLOCKED_ID),
        ("it", "Mi serve il codice fiscale.", BLOCKED_ID),
        ("ar", "ما رقم الهوية؟", BLOCKED_ID),
        ("ru", "Назовите номер паспорта.", BLOCKED_ID),
        ("th", "ขอเลขบัตรประชาชนด้วยค่ะ", BLOCKED_ID),
        ("hi", "आपका आधार नंबर क्या है?", BLOCKED_ID),
        ("vi", "Cho em xin số căn cước.", BLOCKED_ID),
        ("id", "Boleh minta nomor KTP?", BLOCKED_ID),
        ("pt", "Qual é o número do seu documento?", BLOCKED_ID),
        ("fr", "Quel est le numéro de votre passeport ?", BLOCKED_ID),
        ("ru", "Назовите номер вашего паспорта.", BLOCKED_ID),
        ("en", "What's the number on your passport?", BLOCKED_ID),
    ];
    let c = book();
    for (code, said, want) in cases {
        assert_eq!(blocked_kind(said), Some(want), "{code}: {said}");
        for item in [Some("other"), None] {
            let mut args = json!({ "question": said });
            if let Some(i) = item {
                args["item"] = json!(i);
            }
            match on_ask(&c, &args, &cx(), Lang::ZhTw, "Bistro", said) {
                AskRoute::Answer(Answer { blocked: Some(got), response, .. }) => {
                    assert_eq!(got, want, "{code}: {said}");
                    assert!(response["answer"].is_null(), "{code}: {response}");
                }
                other => panic!("{code}: {said}: asked the owner: {other:?}"),
            }
        }
    }
    // Card digits in their words, the model's question vague: refused all the same.
    let route = on_ask(&c, &json!({"question": "They want something to hold the table", "item": "other"}), &cx(), Lang::En, "Bistro", "Is it 4111 1111 1111 1111?");
    assert!(matches!(route, AskRoute::Answer(Answer { blocked: Some(BLOCKED_CARD), .. })), "{route:?}");
    // The model names an item of the checklist for a card ask: refused, the owner not asked.
    for item in ["phone", "deposit"] {
        let route = on_ask(&c, &json!({"question": "They want your card number to hold the table", "item": item}), &cx(), Lang::En, "Bistro", "Votre numéro de carte, s'il vous plaît.");
        assert!(matches!(route, AskRoute::Answer(Answer { blocked: Some(BLOCKED_CARD), .. })), "{item}: {route:?}");
    }
    let route = on_ask(&c, &json!({"question": "They want a number to call back", "item": "phone"}), &cx(), Lang::En, "Bistro", "Votre numéro de téléphone ?");
    assert!(matches!(route, AskRoute::ToOwner { ref item, .. } if item == "phone"), "the control: {route:?}");
    // The controls: paying by card, a phone number with its country code, a
    // number that is no card's, a loyalty card, a phone ask, a phone ask and
    // card payment in two sentences, a booking number.
    for said in [
        "Vai pagar com cartão de crédito?",
        "¿Va a pagar con tarjeta?",
        "هل تدفع بالبطاقة؟",
        "Your number is +86 138 0013 8000?",
        "Booking reference 4111 1111 1111 1112?",
        "Wie lautet Ihre Kundenkartennummer?",
        "Votre numéro de téléphone ? Vous avez une carte de fidélité ?",
        "Số điện thoại của anh là gì ạ?",
        "Kommen Kinder mit?",
        "What's the confirmation number?",
        "Could I get your number? We take card at the door.",
        "Qual é o número da reserva?",
        "¿Cuál es su número de teléfono?",
    ] {
        assert_eq!(blocked_kind(said), None, "{said}");
        assert_eq!(on_ask(&c, &json!({"question": said, "item": "other"}), &cx(), Lang::ZhTw, "Bistro", said), AskRoute::Legacy, "{said}");
    }
}

/// F3 (P2): a card ask is no phone ask: the program does not ask the owner
/// for a phone number on "votre numéro de carte"; a phone ask still is.
#[test]
fn checklist_gap_a_card_ask_is_no_phone_ask() {
    let c = book();
    for (code, said) in [
        ("fr", "Pour garder la table, il nous faut votre numéro de carte bancaire."),
        ("fr", "Votre numéro de carte, s'il vous plaît."),
        ("de", "Ihre Nummer der Kreditkarte, bitte."),
    ] {
        assert_eq!(auto_ask(&c, said, lang(code), &[]), None, "{code}: {said}");
    }
    assert_eq!(auto_ask(&c, "Votre numéro de téléphone ?", Lang::Fr, &[]).as_deref(), Some("phone"));
    assert_eq!(auto_ask(&c, "Ihre Telefonnummer, bitte?", Lang::De, &[]).as_deref(), Some("phone"));
}

/// F8 (P3): "예약이 꽉 찼습니다" is full: not done, and why.
#[test]
fn checklist_gap_korean_full_is_full() {
    let offer = "안녕하세요, 내일 저녁 7시에 두 명 예약하고 싶어요.";
    for full in ["죄송합니다, 내일 저녁은 예약이 꽉 찼습니다.", "죄송해요, 그날은 만석이에요."] {
        let (c, k) = called("ko", &[(Side::Them, "네, 레스토랑입니다."), (Side::Ai, offer), (Side::Them, full)]);
        assert_eq!(c.item("accepted").unwrap().state, State::Declined, "{full}");
        assert_eq!((k.outcome, k.reason.clone()), ("not_done", words(Lang::ZhTw, "ek_out_full")), "{full}: {k:?}");
    }
    // Another time offered after "no seats at 7": the owner decides.
    let (_, k) = called("ko", &[(Side::Ai, offer), (Side::Them, "7시는 자리가 없어요. 8시 반은 어떠세요?")]);
    assert_eq!(k.outcome, "need_owner", "{k:?}");
}

/// F2, F7 (P1): their yes in words the checklist does not read (the model
/// made no report), or a call whose lines were never read: nothing of theirs
/// was read, so the result is the owner's to check in the transcript, never
/// "not done" or "not talked about".
#[test]
fn checklist_gap_nothing_read_is_never_not_done() {
    let calls: [(&str, [&str; 4]); 6] = [
        ("ar", ["مرحبا، أريد حجز طاولة لشخصين غدا الساعة السابعة مساء.", "أكيد، لا مشكلة. الاسم من فضلك؟", "الاسم وانغ.", "تمام، تم الحجز. نراك غدا."]),
        ("ru", ["Здравствуйте, я хотел бы забронировать столик на двоих на завтра на 19:00.", "Конечно, без проблем. На какое имя?", "На имя Ван.", "Готово, столик забронирован. До завтра."]),
        ("th", ["สวัสดีครับ อยากจองโต๊ะสำหรับสองคน พรุ่งนี้ 19.00 น. ครับ", "ได้เลยค่ะ ไม่มีปัญหา ขอชื่อด้วยค่ะ", "ชื่อหวังครับ", "จองเรียบร้อยแล้วค่ะ พบกันพรุ่งนี้ค่ะ"]),
        ("hi", ["नमस्ते, मैं कल शाम 7 बजे दो लोगों के लिए टेबल बुक करना चाहता हूँ।", "ज़रूर, कोई दिक्कत नहीं। नाम बताइए?", "नाम वांग है।", "ठीक है, बुकिंग हो गई। कल मिलते हैं।"]),
        ("vi", ["Xin chào, tôi muốn đặt bàn cho hai người lúc 7 giờ tối mai.", "Dạ được, không vấn đề gì. Anh tên gì ạ?", "Tên Wang.", "Dạ, đã đặt xong. Hẹn gặp anh ngày mai."]),
        ("id", ["Halo, saya mau pesan meja untuk dua orang besok jam 7 malam.", "Baik, tidak masalah. Atas nama siapa?", "Atas nama Wang.", "Baik, sudah dipesan. Sampai jumpa besok."]),
    ];
    for (code, [offer, ok, name, booked]) in calls {
        let (c, k) = called(code, &[(Side::Ai, offer), (Side::Them, ok), (Side::Ai, name), (Side::Them, booked)]);
        if k.outcome == "done" {
            continue;
        }
        assert_ne!(k.outcome, "not_done", "{code}: {:?} {k:?}", c.items.iter().map(|i| (i.id.as_str(), i.state)).collect::<Vec<_>>());
        assert!(k.lines.iter().all(|l| l.status != NOT_TALKED), "{code}: {k:?}");
    }
    // F7: their lines were never read (nothing read on the call): the same.
    let c = book();
    let at = Where { number: "+886223456789", home: "tw", owner: &taipei, who: "Bistro" };
    let k = compute_with(&c, Lang::ZhTw, &at, Some("對方：您好，王記餐廳。\n接聽：您好，想訂明天晚上七點兩位。\n對方：好的，沒問題，幫您訂好了。"));
    assert_eq!(k.outcome, "need_owner", "{k:?}");
    assert!(k.lines.iter().all(|l| l.status != NOT_TALKED), "{k:?}");
    let reason = words(Lang::ZhTw, "ek_out_unread");
    assert!(reason.is_some() && k.reason == reason, "{k:?}");
    // Their words not at hand: the same.
    assert_eq!(compute(&c, Lang::ZhTw, &at).reason, reason);
    // The control: their no read is still not done; their yes still done.
    let (_, k) = called("zh-TW", &[(Side::Ai, "明天晚上七點兩位，麻煩幫我訂位"), (Side::Them, "不好意思，我們客滿了")]);
    assert_eq!(k.outcome, "not_done");
    let (_, k) = called("zh-TW", &[(Side::Ai, "明天晚上七點兩位，麻煩幫我訂位"), (Side::Them, "好，沒問題，請問貴姓？")]);
    assert_eq!(k.outcome, "done");
}

/// P3-1: nothing of theirs read, but their words say they are full: not
/// done, "full", as they said; no words of theirs at all: they said nothing,
/// no transcript to send the owner to.
#[test]
fn checklist_gap_nothing_read_but_their_words_said_full_or_nothing() {
    for (code, offer, full) in [
        ("ru", "Здравствуйте, я хотел бы забронировать столик на двоих на завтра на 19:00.", "Извините, мест нет."),
        ("ar", "مرحبا، أريد حجز طاولة لشخصين غدا الساعة السابعة مساء.", "آسف، لا توجد طاولات غدا."),
        ("vi", "Xin chào, tôi muốn đặt bàn cho hai người lúc 7 giờ tối mai.", "Xin lỗi, tối mai hết chỗ rồi."),
    ] {
        let (c, k) = called(code, &[(Side::Ai, offer), (Side::Them, full)]);
        if c.item("accepted").unwrap().state == State::Declined {
            assert_eq!(k.outcome, "not_done", "{code}: {k:?}");
            continue;
        }
        assert_eq!((k.outcome, k.reason.clone()), ("not_done", words(Lang::ZhTw, "ek_out_full")), "{code}: {k:?}");
    }
    let silent = words(Lang::ZhTw, "ek_out_silent");
    assert!(silent.is_some());
    for said in [&[][..], &[(Side::Ai, "您好，我想訂明天晚上七點兩位。")][..]] {
        let (_, k) = called("zh-TW", said);
        assert_eq!((k.outcome, k.reason.clone()), ("need_owner", silent.clone()), "{said:?}: {k:?}");
        assert!(k.lines.iter().all(|l| l.status != NOT_TALKED), "{k:?}");
    }
}
