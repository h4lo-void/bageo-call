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

/// One they had before, one on another day, or what the AI adds by itself: "cancel it" is
/// said of that.
#[test]
fn cancelling_another_one_takes_nothing_off() {
    let wrong = wrong("kept", &[
        ("已經預約好了。要幫您把禮拜五的取消嗎？", "好，取消。"),
        ("已經預約好了。那原本的預約要取消嗎？", "對，幫我取消。"),
        ("已經預約好了。", "那原本那個幫我取消。"),
        ("已經預約好了。", "那禮拜三的就先不要約了。"),
        ("已經預約好了。", "我先生說不約了。"),
        ("已經預約好了。我順便幫您加訂按摩。", "不用，取消。"),
        ("You're booked. Shall I cancel the one on Friday?", "Yes, cancel it."),
        ("You're booked. I'll add a massage as well.", "No, cancel that please."),
        ("You're booked.", "Please cancel my old appointment."),
        ("ご予約を承りました。元のご予約はキャンセルしますか？", "はい、キャンセルしてください。"),
        ("예약되었습니다. 기존 예약은 취소할까요?", "네, 취소해 주세요."),
        ("Su cita queda reservada. ¿Cancelo la del viernes?", "Sí, cancélela."),
        ("C'est réservé. J'annule l'ancien rendez-vous ?", "Oui, annulez-le."),
        ("Der Termin ist gebucht. Soll ich den alten Termin absagen?", "Ja, bitte absagen."),
        ("Está marcado. Cancelo a de sexta?", "Sim, pode cancelar."),
        ("La cita està reservada. Cancel·lo l'altra?", "Sí, cancel·la."),
        ("Tôi đã đặt rồi ạ. Em hủy lịch cũ nhé?", "Vâng, hủy đi."),
        ("Sudah saya jadwalkan. Yang lama dibatalkan?", "Iya, batalkan saja."),
        ("تم الحجز. ألغي الموعد القديم؟", "نعم، ألغِ الموعد."),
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

/// A no to a question about something of its own says nothing of the appointment; nor does
/// something else that is to be cancelled.
#[test]
fn an_answer_to_something_else_is_no_doubt() {
    let wrong = wrong("booked", &[
        ("已經預約好了。您是第一次來嗎？", "不是，去年來過。"),
        ("已經預約好了。有對什麼過敏嗎？", "沒有，都不會。"),
        ("已經預約好了。要不要加購護髮？", "我再想想，先不用。"),
        ("已經預約好了。可以留個電話嗎？", "不方便，他有我的電話。"),
        ("已經預約好了。我們會傳簡訊給您。", "不用傳了，謝謝。"),
        ("已經預約好了。", "好，不要太吵的位子。"),
        ("已經預約好了。", "好，那我去把另一家的取消。"),
        ("已經預約好了。還有其他需要嗎？", "沒有，其他的我再想想。"),
        ("已經預約好了。要取消嗎？", "不用。"),
        ("You're booked. Will you be driving?", "No, I'll take the train."),
        ("You're booked. Is this your first visit?", "No, I've been before."),
        ("You're booked. Would you like to add a massage?", "I'll think about it."),
        ("You're booked. What will you be having done?", "Just a trim, no colour."),
        ("You're booked.", "Great, I'll cancel the other one myself."),
        ("You're booked. Anything else?", "Not really, thanks."),
        ("ご予約を承りました。お車でいらっしゃいますか？", "いいえ、電車です。"),
        ("ご予約を承りました。カラーもご希望ですか？", "いえ、カットだけで。"),
        ("ご予約を承りました。", "他の店の予約は自分でキャンセルします。"),
        ("예약되었습니다. 처음 방문이세요?", "아니요, 작년에 갔어요."),
        ("예약되었습니다. 주차하실 건가요?", "아니요, 필요 없어요."),
        ("Su cita queda reservada. ¿Es su primera visita?", "No, ya he venido antes."),
        ("Su cita queda reservada. ¿Me da su nombre?", "No hace falta, él me conoce."),
        ("C'est réservé. Vous venez en voiture ?", "Non, en métro."),
        ("C'est réservé. Voulez-vous un rappel ?", "Non merci, pas besoin."),
        ("Der Termin ist gebucht. Kommen Sie mit dem Auto?", "Nein, mit der Bahn."),
        ("Der Termin ist gebucht. Möchten Sie eine Erinnerung?", "Nein, brauche ich nicht."),
        ("Está marcado. É a primeira vez?", "Não, já fui aí."),
        ("Está marcado. Quer um lembrete?", "Não precisa, obrigado."),
        ("La cita està reservada. És la primera vegada?", "No, ja hi he vingut."),
        ("La cita està reservada. Vol un recordatori?", "No cal, gràcies."),
        ("Tôi đã đặt rồi ạ. Anh đi mấy người ạ?", "Một mình, không cần phòng riêng."),
        ("Tôi đã đặt rồi ạ. Em gửi tin nhắn nhắc nhở nhé?", "Không cần đâu, cảm ơn."),
        ("Sudah saya jadwalkan. Berapa orang?", "Dua, tidak perlu ruang khusus."),
        ("Sudah saya jadwalkan. Mau saya kirim pengingat?", "Tidak usah, terima kasih."),
        ("تم الحجز. أول زيارة ليك؟", "لا، جيت قبل كده."),
        ("تم الحجز. أبعتلك تذكير؟", "لا، مش لازم."),
        ("จองให้แล้วค่ะ ให้ส่งข้อความเตือนไหมคะ", "ไม่ต้องค่ะ ขอบคุณค่ะ"),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// They may not come, want to think, or say no to the very thing: the owner is to ask.
#[test]
fn a_doubt_about_the_appointment_is_one_whatever_was_asked() {
    let wrong = wrong("ask", &[
        ("已經預約好了。", "不用了。"),
        ("已經預約好了。這樣可以嗎？", "不行。"),
        ("已經預約好了。需要提醒您嗎？", "等等，那天我不能去。"),
        ("已經預約好了。還有其他需要嗎？", "可能不行，我要上班。"),
        ("已經預約好了。請問幾位？", "我可能要取消。"),
        ("已經預約好了。", "可以改到十一點嗎？"),
        ("You're booked. Do you need parking?", "Wait, I can't make it that day."),
        ("You're booked. Is that okay?", "No."),
        ("You're booked. Do you need parking?", "Forget it, I'm not going."),
        ("Su cita queda reservada. ¿Le mando un recordatorio?", "No, ya no voy."),
        ("Está marcado.", "Não quero mais."),
        ("You're booked. Can I get your name?", "Let me think it over first."),
        ("ご予約を承りました。駐車場はご利用ですか？", "あ、その日は都合が悪いです。"),
        ("예약되었습니다. 주차하실 건가요?", "아, 그날은 바빠요."),
        ("Su cita queda reservada. ¿Me da su nombre?", "Ay, ese día no puedo ir."),
        ("C'est réservé. Voulez-vous un rappel ?", "Ah, je ne peux pas venir ce jour-là."),
        ("Der Termin ist gebucht. Möchten Sie eine Erinnerung?", "Moment, da habe ich keine Zeit."),
        ("Está marcado. Quer um lembrete?", "Ai, não vou poder nesse dia."),
        ("La cita està reservada. Vol un recordatori?", "Ai, aquell dia no puc venir."),
        ("La cita està reservada.", "M'ho he de pensar."),
        ("Tôi đã đặt rồi ạ. Em gửi tin nhắn nhắc nhở nhé?", "À, hôm đó tôi bận rồi."),
        ("Sudah saya jadwalkan. Mau saya kirim pengingat?", "Eh, hari itu saya tidak bisa datang."),
        ("تم الحجز. أبعتلك تذكير؟", "اليوم ده مش هقدر أجي."),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Agreed to, and then asked for something else: that no is not to the time either.
#[test]
fn a_no_to_something_else_takes_no_yes_back() {
    for (q, a, want) in [
        ("需要傳簡訊提醒您嗎？", "不用，謝謝。", true), ("Would you like a reminder text?", "No, thanks.", true), ("リマインドはご入用ですか？", "いえ、結構です。", true), ("¿Le mando un recordatorio?", "No, gracias.", true), ("Vol un recordatori?", "No, gràcies.", true),
        ("您確定嗎？", "不用，謝謝。", false), ("Would you like a reminder text?", "No, I can't come after all.", false), ("Vol un recordatori?", "No puc venir aquell dia.", false),
    ] {
        let lines = talk(&[(true, "我想約時間。"), (false, "請問是要約1月8號星期二上午10點嗎？"), (true, "對。"), (false, q), (true, a)]);
        assert_eq!(time_agreed(&lines, at(), None, true, &[], &[], None), want, "{q} / {a}");
    }
}

fn agreed_to(said: &str) -> bool {
    agrees(&[said], at(), &[], true, None)
}

/// A yes, and in the same breath they have to look first, will know later, or make it hang
/// on something: that is for the owner to settle.
#[test]
fn a_yes_that_is_not_one_yet_is_none() {
    let wrong: Vec<&str> = [
        "對，那個時間應該可以，我再確認一下行事曆。", "對，我再確認一下。", "對，先這樣，我確定了再打給你。", "對，我確定了再打給你。", "好啊，如果那天沒下雨的話。", "應該可以，我再看一下行事曆。", "對，但是我要先問我先生，晚點再跟你說。",
        "好，只是我得先確認排班。", "可以，問了我太太再跟你說。", "好，除非那天下雨。", "沒塞車的話可以。", "對，我晚點再打給你。", "對。我晚點再打給你。", "好的。我晚點再打給你。", "Yes. I'll call you later.", "Oui. Je vous rappelle.", "好，要是我媽能幫忙顧小孩的話。",
        "Yeah, that should work, I think. Let me double check my schedule.", "Yes, if I can find a sitter.", "Sure, as long as it's not raining.", "Okay, I'll call you once I know.", "Yes, unless my boss needs me.", "Yes, if it's not raining.",
        "好，看天氣。", "Yes, depending on traffic.", "Yes, once my boss approves.", "はい、天気次第で。", "네, 회사에 물어봐야 해요.", "Ja, vorausgesetzt ich bekomme frei.", "Oui, selon la météo.", "Iya, tergantung cuaca.",
        "はい、手帳を見てからまたお電話します。", "はい、雨が降らなければ。", "はい、予定を確認してみます。", "네, 비 안 오면요.", "네, 일정 확인하고 다시 전화드릴게요.",
        "Sí, si no llueve.", "Sí, pero lo confirmo luego.", "Vale, tengo que preguntar a mi mujer.", "Oui, s'il ne pleut pas.", "Oui, je dois confirmer avec ma femme.", "Oui, si je trouve une nounou.",
        "Ja, wenn es nicht regnet.", "Ja, ich muss noch in den Kalender schauen.", "Sim, se não chover.", "Sim, deixa eu confirmar com a minha esposa.", "Sí, si no plou.", "Sí, però ho he de mirar.", "Sí, ho confirmo després.",
        "Vâng, nếu trời không mưa.", "Vâng, để em kiểm tra lịch đã.", "Iya, kalau tidak hujan.", "Iya, saya cek jadwal dulu.", "Iya, nanti saya kabari.", "نعم، لو ما مطرتش.", "أيوه، هتأكد من جدولي.", "ตกลงค่ะ ถ้าฝนไม่ตก",
    ]
    .into_iter()
    .filter(|said| agreed_to(said))
    .collect();
    assert!(wrong.is_empty(), "taken for a yes: {wrong:#?}");
}

/// They say yes and that they will ask, talk to or look at something first; Korean "that
/// will do, I do not need it" is a no.
#[test]
fn a_yes_before_they_have_asked_is_none() {
    let hedges = [
        "Yes, I'll ask my wife first.", "Yes, I will talk to my husband about it.", "Yes, let me just quickly ask at work.", "Yeah, I need to check with my boss.", "Sure, I'll run it by my wife.", "Okay, we have to discuss it at home.", "Yes, I'm going to think it over.", "Yes, I'd better check my calendar.", "Yes. My husband must check first.",
        "Ja, ich frage erst nach.", "Ja, ich frage meine Frau.", "Ja, ich muss das mit meiner Frau besprechen.", "Ja, ich spreche erst mit meinem Chef.", "Ja, ich kläre das noch ab.", "Ja, ich schaue erst in den Kalender.",
        "Sim, vou perguntar primeiro.", "Sim, vou falar com a minha esposa.", "Sim, tenho que consultar o meu marido.", "Sim, pergunto primeiro em casa.", "Sí, lo consulto con mi mujer.", "Sí, voy a hablar con mi marido.", "Sí, primero pregunto en casa.", "Sí, tengo que consultarlo.",
        "Oui, je vais demander à ma femme.", "Oui, j'en parle à mon mari.", "Oui, je dois vérifier mon agenda.", "네, 됐어요. 필요 없어요.", "네, 아내한테 물어볼게요.", "네, 남편하고 상의해 볼게요.", "네, 먼저 확인해 볼게요.", "好，我先問我太太。", "對，我跟我老婆說一下。", "好，我先問一下。", "はい、妻に聞いてみます。", "はい、先に確認します。",
    ];
    let wrong: Vec<&str> = hedges.into_iter().filter(|said| agreed_to(said)).collect();
    assert!(wrong.is_empty(), "taken for a yes: {wrong:#?}");
    // Cut in two by the transcript, or said right after: it takes the yes back.
    for (ai, rest) in [("Mm.", "I'll ask my wife first."), ("OK.", "I have to check with my boss."), ("好。", "我先問我太太。"), ("Mm.", "Alex must check first."), ("Great.", "Ah, let me ask my wife first.")] {
        let lines = talk(&[(false, "Tuesday, January 8, at 10:00 am, correct?"), (true, "Yes."), (false, ai), (true, rest)]);
        assert!(!time_agreed(&lines, at(), None, true, &[], &[], None), "{ai} {rest}");
    }
    let clear = [
        "Yes, that works for me, thank you so much.", "Yes, please. See you then.", "Yes, that is correct. Thank you, enjoy the rest of your day.", "Yes, I'll be there.", "Yes, I'll take it. I'd like to ask what it costs.", "Yeah, that's it. Thanks a lot. Okay, bye then.", "Ja, genau. Ich komme mit meiner Frau.", "Ja, das passt mir gut, vielen Dank für Ihre Hilfe.", "Sim, perfeito. Obrigada pela ajuda.", "Sí, perfecto, allí estaré con mi mujer.",
        "Exactement, c'est bien ça. Merci beaucoup, bonne journée à vous.", "Oui, parfait, je viendrai avec ma femme.", "네, 맞아요. 다른 건 필요 없어요.", "네, 감사합니다. 그때 봬요.", "好，謝謝，那天見。", "對，上午十點，麻煩了。", "好，我跟我太太一起去。", "對，沒錯，麻煩你了。", "はい、よろしくお願いします。",
    ];
    let wrong: Vec<&str> = clear.into_iter().filter(|said| !agreed_to(said)).collect();
    assert!(wrong.is_empty(), "not taken for a yes: {wrong:#?}");
}

/// Said once it is booked, that they ask somebody first is for the owner to know.
#[test]
fn asking_somebody_first_once_it_is_booked_is_a_doubt() {
    let wrong = wrong("ask", &[
        ("You're booked.", "Ah, I'll have to ask my wife first."), ("Der Termin ist gebucht.", "Ich muss das erst mit meiner Frau besprechen."), ("已經預約好了。", "我先問我太太。"), ("Записал вас.", "Мне надо сначала поговорить с женой."), ("Randevunuz alındı.", "Önce eşimle konuşayım."), ("تم الحجز.", "خليني أستشير أهلي أول شي."),
    ]);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A courtesy, what they would ring about and a question are none of that.
#[test]
fn a_yes_with_a_courtesy_is_still_one() {
    let wrong: Vec<&str> = [
        "應該可以吧。", "對。多少錢？", "對，如果有問題再打給我。", "好，可以的話請他帶型錄。", "對，沒錯，有事我再打給你。", "對，沒錯。我明天再打給你。", "Yes, that's right. I'll call you tomorrow.", "Sí, correcto. Mañana vuelvo a llamar.", "Oui, c'est ça. Je vous rappelle demain.", "Dạ đúng rồi. Ngày mai tôi gọi lại.", "好，到時候人數再跟你說。", "好，麻煩你再幫我確認一下，謝謝。",
        "Yes, if that's okay.", "Yes, please. Let me know if anything changes.", "Yes. If there's a problem I'll call you.", "Yes, that's right. How much is it?", "はい、大丈夫です。何かあれば連絡します。", "はい、よろしければお願いします。",
        "네, 괜찮아요. 무슨 일 있으면 전화할게요.", "네, 그러면 그렇게 해 주세요.", "Sí, perfecto. Si hay algún problema le llamo.", "Sí, por favor, si es posible.", "Oui, s'il vous plaît.", "Oui, parfait. S'il y a un problème, je vous rappelle.",
        "Ja, gerne, wenn möglich.", "Ja, das passt. Wenn etwas ist, rufe ich an.", "Sim, pode marcar. Se tiver algum problema eu ligo.", "Sí, si us plau.", "Vâng ạ, nếu có gì em gọi lại nhé.", "Iya, boleh. Kalau ada masalah saya telepon.", "نعم، لو سمحت.", "نعم، تمام. لو في مشكلة هكلمك.",
    ]
    .into_iter()
    .filter(|said| !agreed_to(said))
    .collect();
    assert!(wrong.is_empty(), "not taken for a yes: {wrong:#?}");
    // The time itself is no condition.
    for said in ["十點的話沒問題。", "その時間でしたら大丈夫です。"] {
        assert!(!undecided(said, at(), None), "{said}");
    }
}

/// They have an appointment, ring about something else, and "cancel" comes up in it: that
/// is no wish to cancel the one they have.
#[test]
fn cancelling_something_else_is_no_wish_to_cancel_theirs() {
    let asks = |said: &str| may_want(&talk(&[(false, "您好，請問有什麼可以幫您？"), (true, said)]), &[at()], false).is_some();
    let wrong: Vec<&str> = [
        "我的預約還在嗎？我怕被取消了。", "我的預約會不會被取消？", "聽說颱風要來，我的預約被取消了嗎？", "我想請王先生回電，我要問取消信用卡的事。", "我想取消會員。", "我要取消健身房的合約。", "我朋友陳小姐說她禮拜五的要取消，她等一下會自己打來。", "我朋友的預約要取消，他會自己打。", "如果那天下雨，我再打來取消。",
        "Is my appointment still on? I'm worried it got cancelled.", "Has my appointment been cancelled?", "I'm calling about cancelling my gym membership, can he call me back?", "I want to cancel my credit card.", "My friend wants to cancel hers, she'll call you herself.",
        "私の予約、キャンセルされていませんか？", "カードを解約というか、キャンセルしたいんですが。", "제 예약이 취소된 건가요?", "카드 취소하려고요.", "¿Mi cita no estará cancelada?", "Quiero cancelar mi tarjeta.", "Mon rendez-vous a été annulé ?", "Je veux annuler mon abonnement.",
        "Wurde mein Termin abgesagt?", "Ich will meine Mitgliedschaft stornieren.", "A minha consulta foi cancelada?", "Quero cancelar a minha assinatura.", "La meva cita ha estat cancel·lada?", "Vull cancel·lar la targeta.",
        "Lịch của tôi có bị hủy không?", "Tôi muốn hủy thẻ tín dụng.", "Janji saya dibatalkan ya?", "Saya mau batalkan langganan.", "الموعد اتلغى؟", "عايز ألغي الاشتراك.",
    ]
    .into_iter()
    .filter(|said| asks(said))
    .collect();
    assert!(wrong.is_empty(), "taken for a wish to cancel: {wrong:#?}");
    let missed: Vec<&str> = [
        "我想取消預約。", "我那天不能去，想取消。", "我之前約的那個要取消。", "可以幫我取消嗎？", "我收到提醒簡訊，那天要取消。", "我怕趕不上，幫我取消好了。", "我太太說要取消。", "如果可以的話，我想取消。",
        "I need to cancel my appointment.", "Can it be cancelled?", "I'm afraid I have to cancel.", "予約をキャンセルしたいんですが。", "예약 취소하고 싶어요.", "Quiero cancelar mi cita.", "Je voudrais annuler mon rendez-vous.", "Ich möchte meinen Termin absagen.",
        "Quero cancelar a minha consulta.", "Vull cancel·lar la meva cita.", "Tôi muốn hủy lịch hẹn.", "Saya mau batalkan janji saya.", "عايز ألغي الموعد.",
    ]
    .into_iter()
    .filter(|said| !asks(said))
    .collect();
    assert!(missed.is_empty(), "not seen: {missed:#?}");
}
