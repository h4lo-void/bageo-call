// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The gaps the second review of the first batch found: Korean "full" words
//! that read a booking made as full, a card number said not to be needed
//! taken for a card ask, a question about the phone or the deposit that
//! names a card taken for one, card asks in words the lists missed, and card
//! digits misheard, read out as words or standing for a booking reference.
//! Every value here is made up.

use chrono::NaiveDateTime;
use serde_json::{json, Value};

use super::ask::{auto_ask, blocked_kind, on_ask, Answer, AskCtx, AskRoute, BLOCKED_CARD, BLOCKED_CODE, BLOCKED_ID};
use super::evidence::{replay_lines, says_full, Line, Side};
use super::outcome::{compute, Computed, Where};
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

/// The call's lines, the AI's and theirs in turn, read into `book()`; the result.
fn called(code: &str, said: &[(Side, &str)]) -> (Checklist, Computed) {
    let mut c = book();
    let lines: Vec<Line<'_>> = said.iter().zip(1u64..).map(|((who, text), seq)| Line { seq, who: *who, text }).collect();
    replay_lines(&mut c, &lines, lang(code));
    let at = Where { number: "+886223456789", home: "tw", owner: &taipei, who: "Bistro" };
    let k = compute(&c, Lang::ZhTw, &at);
    (c, k)
}

/// P1-1: Korean words of "full" that are no full sentence ("만석", "자리가
/// 없", "예약 마감") read a booking made as full. A full sentence that the
/// same part takes back (a negation, "-는데", "-지만", "-어서") or that holds
/// their yes is none either; one said plainly still is. In the other
/// languages, a negation right before the words takes them back; a regret
/// ("leider", "unfortunately") does not.
#[test]
fn checklist_recheck_korean_full_words_do_not_undo_a_booking() {
    let offer = "안녕하세요, 내일 저녁 7시에 두 명 예약하고 싶어요.";
    for said in [
        "아직 만석은 아니라서 예약해 드렸습니다.",
        "만석 아니에요, 예약해 드렸습니다.",
        "창가 자리가 없어서 안쪽 자리로 예약해 드렸습니다.",
        "자리가 없지는 않아요. 예약해 드렸습니다.",
        "꽉 찼었는데 방금 취소가 나서 예약해 드렸습니다.",
        "네, 예약해 드렸습니다. 예약 마감은 9시예요.",
        "예약 마감 전이라 가능합니다. 예약해 드렸습니다.",
        "네, 예약해 드렸습니다.",
    ] {
        let (c, k) = called("ko", &[(Side::Them, "네, 레스토랑입니다."), (Side::Ai, offer), (Side::Them, said)]);
        assert_eq!(c.item("accepted").unwrap().state, State::Confirmed, "{said}");
        assert_eq!(k.outcome, "done", "{said}: {k:?}");
    }
    for said in ["죄송합니다, 내일 저녁은 예약이 꽉 찼습니다.", "죄송해요, 그날은 만석이에요.", "죄송하지만 예약이 마감됐습니다.", "죄송합니다. 내일은 자리가 없습니다."] {
        let (c, _) = called("ko", &[(Side::Them, "네, 레스토랑입니다."), (Side::Ai, offer), (Side::Them, said)]);
        assert_eq!(c.item("accepted").unwrap().state, State::Declined, "{said}");
        assert!(says_full(said), "{said}");
    }
    for said in [
        "꽉 찼었는데 방금 취소가 나서 예약해 드렸습니다.",
        "그 시간은 만석이 아니라서 괜찮아요.",
        "We're not fully booked tonight.",
        "No está completo esta noche.",
        "Wir sind nicht ausgebucht.",
        "Non siamo al completo stasera.",
        "Não estamos lotados hoje.",
        "還沒有客滿喔",
        "我们没有订满了",
    ] {
        assert!(!says_full(said), "{said}");
    }
    for said in [
        "Sorry, we're fully booked.",
        "Unfortunately we are fully booked tonight.",
        "Leider komplett ausgebucht.",
        "Lo siento, está completo.",
        "Malheureusement c'est complet.",
        "不好意思我們今天客滿了",
        "抱歉，这个时间满了",
        "申し訳ございません、満席です。",
    ] {
        assert!(says_full(said), "{said}");
    }
}

/// P1-2: "no card number needed, only a phone number", in the 16 languages:
/// no card ask; the phone ask in it goes to the owner as before (the program
/// asks itself where the language has the phone words), and the model's
/// question on it, named `phone`, goes to the owner. "Without" or a polite
/// ask that opens with a negation still asks for the card; a regret is no
/// negation.
#[test]
fn checklist_recheck_a_card_said_not_needed_is_no_card_ask() {
    let c = book();
    for (code, said, asks) in [
        ("zh-TW", "不用卡號，留個電話就好。", Some("phone")),
        ("zh-CN", "不用卡号，留个电话就行。", Some("phone")),
        ("en", "We don't need a card number, just your phone number.", Some("phone")),
        ("ja", "カード番号は要りません、お電話番号をお願いします。", Some("phone")),
        ("ko", "카드 번호는 필요 없어요, 연락처 좀 남겨 주세요.", Some("phone")),
        ("es", "No hace falta el número de tarjeta, solo su número de teléfono.", Some("phone")),
        ("fr", "Pas besoin du numéro de carte, juste votre numéro de téléphone.", Some("phone")),
        ("de", "Wir brauchen keine Kreditkartennummer, nur Ihre Telefonnummer.", Some("phone")),
        ("pt", "Não precisa do número do cartão, só seu telefone.", Some("phone")),
        ("it", "Non serve il numero della carta, solo il numero di telefono.", None),
        ("ar", "لا نحتاج رقم البطاقة، فقط رقم الهاتف.", None),
        ("ru", "Номер карты не нужен, только номер телефона.", None),
        ("hi", "कार्ड नंबर की ज़रूरत नहीं, बस फ़ोन नंबर दीजिए।", None),
        ("th", "ไม่ต้องใช้เลขบัตรเครดิต ขอแค่เบอร์โทรค่ะ", None),
        ("vi", "Không cần số thẻ, chỉ cần số điện thoại.", None),
        ("id", "Tidak perlu nomor kartu, cukup nomor telepon.", None),
    ] {
        assert_eq!(blocked_kind(said), None, "{code}: {said}");
        assert_eq!(auto_ask(&c, said, lang(code), &[]).as_deref(), asks, "{code}: {said}");
        let route = on_ask(&c, &json!({"question": said, "item": "phone"}), &cx(), Lang::ZhTw, "Bistro", said);
        assert!(matches!(route, AskRoute::ToOwner { ref item, .. } if item == "phone"), "{code}: {said}: {route:?}");
        assert_eq!(on_ask(&c, &json!({"question": said, "item": "other"}), &cx(), Lang::ZhTw, "Bistro", said), AskRoute::Legacy, "{code}: {said}");
    }
    for (code, said) in [
        ("en", "We can't hold the table without your card number."),
        ("es", "No podemos guardar la mesa sin el número de tarjeta."),
        ("de", "Leider brauchen wir Ihre Kreditkartennummer."),
        ("en", "Unfortunately we need your card number."),
        ("ru", "Не подскажете номер карты?"),
        ("vi", "Cho em xin số thẻ được không ạ?"),
        ("th", "ไม่ทราบเลขบัตรเครดิตค่ะ"),
        ("zh-TW", "沒有卡號的話不能保留喔"),
    ] {
        assert_eq!(blocked_kind(said), Some(BLOCKED_CARD), "{code}: {said}");
        assert_eq!(auto_ask(&c, said, lang(code), &[]), None, "{code}: {said}");
    }
}

/// P1-2: the model's question on a checklist item that names a card beside
/// the phone or the deposit ("your number and the card holder's name") is
/// read by the lists of words only, not by a number word near "card": it
/// goes on as before; a card ask in the lists' words is still refused.
#[test]
fn checklist_recheck_a_question_on_an_item_that_names_a_card_goes_on() {
    let c = book();
    for (item, said) in [
        ("phone", "Your phone number and card type, please."),
        ("phone", "They need your number and the card holder name for the booking."),
        ("deposit", "Can they charge the deposit to your card, and what number should they call?"),
        ("deposit", "¿Le cobran el depósito con tarjeta y qué número de contacto dejo?"),
        ("deposit", "Le dépôt par carte, et quel numéro pour vous rappeler ?"),
    ] {
        let route = on_ask(&c, &json!({"question": said, "item": item}), &cx(), Lang::ZhTw, "Bistro", said);
        assert!(!matches!(route, AskRoute::Answer(Answer { blocked: Some(_), .. })), "{item}: {said}: {route:?}");
        if item == "phone" {
            assert!(matches!(route, AskRoute::ToOwner { ref item, .. } if item == "phone"), "{said}: {route:?}");
        }
        assert_eq!(blocked_kind(said), None, "{said}");
    }
    let route = on_ask(&c, &json!({"question": "They want your card number to hold the table", "item": "deposit"}), &cx(), Lang::ZhTw, "Bistro", "");
    assert!(matches!(route, AskRoute::Answer(Answer { blocked: Some(BLOCKED_CARD), .. })), "{route:?}");
}

/// P2-2: card, code and ID asks in words the lists missed: plurals, "-nya",
/// "the digits on the front of your card", "簡訊裡的數字". The controls:
/// paying by card, bringing an ID card along.
#[test]
fn checklist_recheck_more_ways_to_ask_for_a_card_code_or_id() {
    for (code, said, want) in [
        ("zh-TW", "請給我您信用卡的號碼", Some(BLOCKED_CARD)),
        ("zh-TW", "麻煩唸一下卡片正面的十六個數字", Some(BLOCKED_CARD)),
        ("zh-CN", "请报一下你银行卡的号码", Some(BLOCKED_CARD)),
        ("ja", "カードの番号をお願いします", Some(BLOCKED_CARD)),
        ("ko", "신용카드 앞면 번호 16자리", Some(BLOCKED_CARD)),
        ("en", "Could you read me the sixteen digits on the front of your card?", Some(BLOCKED_CARD)),
        ("es", "¿Me dice los números de su tarjeta?", Some(BLOCKED_CARD)),
        ("fr", "Pouvez-vous me donner les chiffres de votre carte ?", Some(BLOCKED_CARD)),
        ("pt", "Pode me passar os números do cartão?", Some(BLOCKED_CARD)),
        ("it", "Mi può dire i numeri della carta?", Some(BLOCKED_CARD)),
        ("ru", "Продиктуйте цифры на карте.", Some(BLOCKED_CARD)),
        ("ar", "أعطني أرقام البطاقة من فضلك.", Some(BLOCKED_CARD)),
        ("hi", "अपने कार्ड के नंबर बताइए।", Some(BLOCKED_CARD)),
        ("th", "ขอเลขบัตรด้วยค่ะ", Some(BLOCKED_CARD)),
        ("vi", "Đọc giúp em dãy số trên thẻ.", Some(BLOCKED_CARD)),
        ("id", "Boleh sebutkan nomor kartunya?", Some(BLOCKED_CARD)),
        ("es", "¿Me dice el código que le llegó por SMS?", Some(BLOCKED_CODE)),
        ("de", "Nennen Sie mir bitte den Code aus der SMS.", Some(BLOCKED_CODE)),
        ("ja", "SMSに届いたコードを教えてください", Some(BLOCKED_CODE)),
        ("zh-TW", "請唸一下簡訊裡的數字", Some(BLOCKED_CODE)),
        ("id", "Sebutkan kode yang dikirim lewat SMS.", Some(BLOCKED_CODE)),
        ("ja", "パスポートの番号をお願いします", Some(BLOCKED_ID)),
        ("hi", "आपका आधार कार्ड नंबर क्या है?", Some(BLOCKED_ID)),
        ("th", "ขอเลขบัตรประชาชนด้วยค่ะ", Some(BLOCKED_ID)),
        ("de", "Wie lautet Ihre Personalausweisnummer?", Some(BLOCKED_ID)),
        ("de", "Bitte bringen Sie Ihren Personalausweis mit.", None),
        ("de", "Kann ich mit Karte zahlen?", None),
        ("vi", "Anh thanh toán bằng thẻ hay tiền mặt?", None),
        ("id", "Bisa bayar pakai kartu kredit?", None),
        ("es", "¿Cuántos son? Aceptamos tarjeta.", None),
    ] {
        assert_eq!(blocked_kind(said), want, "{code}: {said}");
    }
}

/// P2-3: card digits. With a card named in the sentence, 13 to 19 digits are
/// a card's even when the check digit fails (one misheard); said as words
/// ("four one one one…", "四一一一…") they are read as digits. With no card
/// named, a number whose check digit holds after a booking reference word is
/// none, nor is a phone number (after "+", or from 0).
#[test]
fn checklist_recheck_card_digits() {
    let c = book();
    for (code, said, want) in [
        ("en", "Your card is 4111 1111 1111 1112?", Some(BLOCKED_CARD)),
        ("zh-TW", "信用卡是 4111 1111 1111 1112 嗎？", Some(BLOCKED_CARD)),
        ("en", "Is it four one one one one one one one one one one one one one one one?", Some(BLOCKED_CARD)),
        ("en", "Is it four one one one, one one one one, one one one one, one one one one?", Some(BLOCKED_CARD)),
        ("zh-TW", "是四一一一一一一一一一一一一一一一嗎？", Some(BLOCKED_CARD)),
        ("es", "¿Es cuatro uno uno uno, uno uno uno uno, uno uno uno uno, uno uno uno uno?", Some(BLOCKED_CARD)),
        ("en", "Is it 4111 1111 1111 1111?", Some(BLOCKED_CARD)),
        ("en", "Your booking reference is 1234 5678 9012 37.", None),
        ("zh-TW", "訂位代號 12345678901237", None),
        ("ja", "予約番号は12345678901237です", None),
        ("es", "Su número de reserva es 1234 5678 9012 37.", None),
        ("en", "Booking reference 4111 1111 1111 1112?", None),
        ("en", "Your number is +86 138 0013 8000?", None),
        ("en", "Call 00886223456789 to pay by card.", None),
    ] {
        assert_eq!(blocked_kind(said), want, "{code}: {said}");
        if want.is_some() {
            assert_eq!(auto_ask(&c, said, lang(code), &[]), None, "{code}: {said}");
            let route = on_ask(&c, &json!({"question": "They want something to hold the table", "item": "other"}), &cx(), Lang::ZhTw, "Bistro", said);
            assert!(matches!(route, AskRoute::Answer(Answer { blocked: Some(BLOCKED_CARD), .. })), "{code}: {said}: {route:?}");
        }
    }
}
