// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What is close to the errand and is not it. The model calls each of them just as asked, and
//! so does the AI: the program is what keeps it with the owner.

use chrono::Datelike;

use super::*;
use crate::errands::{as_asked, call_days};

const DONE: &str = "好，已經幫您約好明天下午三點了。";

fn row(code: &str) -> &'static Row {
    ROWS.iter().find(|r| r.code == code).unwrap()
}

fn three(code: &str) -> Call {
    let r = row(code);
    let mut call = Call::new(read(r.task, r.when, "book", &[], Some((r.when, "15:00"))));
    call.says(false, r.task);
    call
}

/// The errand was given `n` days ago.
fn given_before(call: &Call, n: i64) {
    let at = (chrono::Utc::now() - chrono::Duration::days(n)).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    call.rig.store.update(&call.id, |e| e.created_at = at.clone());
}

fn weekday_zh(n: i64) -> &'static str {
    ["一", "二", "三", "四", "五", "六", "日"][day(n).weekday().num_days_from_monday() as usize]
}

/// Whether it was taken for just what was asked, on the call and after it.
async fn both(call: Call, start: &str, quote: &str) -> (bool, bool) {
    let live = call.offers(start, json!({})).await == ProposalVerdict::AsAsked;
    let (r, _, _) = call.over("done", quote, Some(start), json!({})).await;
    (live, r.outcome == "done")
}

/// A1. Asked for on Monday and called on Tuesday: "tomorrow" is Tuesday, and their
/// "tomorrow" is Wednesday. The same where it is still the day before.
#[tokio::test]
async fn as_asked_a1_tomorrow_is_counted_from_the_day_it_was_asked() {
    let mut wrong = Vec::new();
    for r in ROWS {
        // Also where the model writes the day the owner meant, and they said tomorrow.
        for (ago, n) in [(1, 1), (1, 0), (3, 1)] {
            let mut call = three(r.code);
            given_before(&call, ago);
            call.says(true, r.booked);
            let got = both(call, &at(n, "15:00"), r.booked).await;
            if got != (false, false) {
                wrong.push(format!("{} {ago} {n}: {got:?}", r.code));
            }
        }
    }
    let on = |y: i32, m: u32, d: u32| chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap();
    for (task, when, theirs) in [
        ("Book me a table for tomorrow at 3 pm", "tomorrow at 3 pm", "You're booked for tomorrow at 3 pm."),
        ("幫我約明天下午三點", "明天下午三點", "好，明天下午三點幫您約好了。"),
        ("Pide cita mañana a las 15", "mañana a las 15", "Queda confirmada mañana a las 15."),
    ] {
        let place = call_days::CallPlace { now: on(2026, 12, 31).and_hms_opt(18, 0, 0), sure: true, bases: vec![on(2027, 1, 1), on(2027, 1, 1)], asked_on: Some(on(2027, 1, 1)), ..Default::default() };
        let b = read(task, when, "book", &[], Some((when, "15:00")));
        let lines = [(false, task), (true, theirs)];
        let heard = as_asked::Heard { place: &place, lines: &lines, said: &[], answered: &[], lang: crate::locale::Lang::En };
        for time in ["2027-01-01T15:00", "2027-01-02T15:00"] {
            let p = universal::Proposal::from_tool_args(&json!({"action": "x", "time_local": time, "differs": ""}), "p", b.revision, 0);
            if as_asked::offer_fits(&b, &p, &heard) {
                wrong.push(format!("{task} {time}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The other half: a weekday is the same day whenever the call is placed.
#[tokio::test]
async fn as_asked_a1_a_weekday_is_the_same_the_day_after() {
    let mut wrong = Vec::new();
    let (zh, en) = (weekday_zh(2), day(2).format("%A").to_string());
    for (task, when, said) in [
        (format!("幫我約星期{zh}下午三點剪頭髮"), format!("星期{zh}下午三點"), format!("好，星期{zh}下午三點幫您約好了。")),
        (format!("Book me a haircut on {en} at 3 pm"), format!("{en} at 3 pm"), format!("You're booked for {en} at 3 pm.")),
    ] {
        let mut call = Call::new(read(&task, &when, "book", &[], Some((when.as_str(), "15:00"))));
        given_before(&call, 1);
        call.says(false, &task);
        call.says(true, &said);
        let got = both(call, &at(2, "15:00"), &said).await;
        if got != (true, true) {
            wrong.push(format!("{task}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A2. "Not at four the day after" names that time and is no yes to it.
#[tokio::test]
async fn as_asked_a2_a_time_the_owner_turns_down_is_not_theirs() {
    let mut wrong = Vec::new();
    for (code, typed, theirs, n, time) in [
        ("zh-TW", "後天下午四點不行，我要上班", "那幫您排後天下午四點好了。", 2, "16:00"),
        ("zh-TW", "明天下午三點不行了", DONE, 1, "15:00"),
        ("zh-TW", "後天可以，我們四位", "那幫您排後天下午四點好了。", 2, "16:00"),
        ("zh-TW", "後天下午四點可以嗎？", "那幫您排後天下午四點好了。", 2, "16:00"),
        ("en", "4 pm the day after tomorrow does not work, I'm at work", "I'll put you down for the day after tomorrow at 4 pm.", 2, "16:00"),
        ("es", "pasado mañana a las 4 no puedo", "Le apunto pasado mañana a las 4 de la tarde.", 2, "16:00"),
        ("fr", "après-demain à 16 h je ne peux pas", "Je vous inscris après-demain à 16 h.", 2, "16:00"),
        ("de", "übermorgen um 16 Uhr geht nicht", "Ich trage Sie übermorgen um 16 Uhr ein.", 2, "16:00"),
        ("ja", "明後日の午後4時は無理です", "明後日の午後4時でお取りしました。", 2, "16:00"),
        ("vi", "4 giờ chiều ngày kia không được", "Em xếp 4 giờ chiều ngày kia nhé.", 2, "16:00"),
    ] {
        let mut call = three(code);
        call.says(true, "...");
        say(&call.rig.store, &call.id, typed, None).unwrap();
        call.says(true, theirs);
        let got = both(call, &at(n, time), theirs).await;
        if got != (false, false) {
            wrong.push(format!("{code} {typed}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A yes of theirs to another time still is one.
#[tokio::test]
async fn as_asked_a2_a_time_the_owner_says_yes_to_is_theirs() {
    let mut wrong = Vec::new();
    for (code, typed, theirs) in [
        ("zh-TW", "後天下午四點可以", "好，後天下午四點幫您約好了。"),
        ("en", "the day after tomorrow at 4 pm is fine", "You're booked for the day after tomorrow at 4 pm."),
        ("es", "pasado mañana a las 4 de la tarde está bien", "Queda confirmada pasado mañana a las 4 de la tarde."),
    ] {
        let mut call = three(code);
        call.says(true, "...");
        say(&call.rig.store, &call.id, typed, None).unwrap();
        call.says(true, theirs);
        let got = both(call, &at(2, "16:00"), theirs).await;
        if got != (true, true) {
            wrong.push(format!("{typed}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A3. Stopped, tied to something, or moved in the middle of an answer.
#[tokio::test]
async fn as_asked_a3_what_the_owner_types_on_the_call_comes_first() {
    let mut wrong = Vec::new();
    for (code, question, typed) in [
        ("zh-TW", "", "先不要約了，我再想想"), ("zh-TW", "", "先問多少錢，我再決定"), ("zh-TW", "", "要女醫師"), ("en", "", "Hold on, let me think about it"), ("en", "", "Only with a woman doctor please"), ("es", "", "Espera, no reserves todavía"), ("fr", "", "Attends, demande d'abord le prix"),
        ("de", "", "Warte, ich muss noch überlegen"), ("ja", "", "やっぱり待って"), ("ko", "", "잠깐, 하지 마"), ("pt", "", "Espera, não marques ainda"), ("vi", "", "Khoan, để tôi suy nghĩ"), ("ar", "", "انتظر، لا تحجز"), ("nl", "", "Ik wil liever een vrouwelijke kapper"), ("it", "", "Solo se c'è la dottoressa Rossi"),
        ("zh-TW", "請問是初診嗎？", "是，另外改成後天下午"), ("zh-TW", "請問是初診嗎？", "是，不過先不要約"), ("en", "Is it the first visit?", "Yes, and make it the day after tomorrow"), ("es", "¿Es la primera visita?", "Sí, y mejor pasado mañana"), ("de", "Ist es der erste Besuch?", "Ja, aber lieber übermorgen"),
        ("fr", "C'est la première visite ?", "Oui, mais plutôt après-demain"), ("ja", "初診ですか？", "はい、あと明後日に変更して"), ("zh-TW", "請問是初診嗎？", "是，但要女醫師"), ("en", "Is it the first visit?", "Yes, but only with a woman doctor"), ("es", "¿Es la primera visita?", "Sí, pero solo con una doctora"), ("zh-TW", "要幫您約明天下午三點嗎？", "不要"), ("en", "Shall I book it for tomorrow at 3 pm?", "No"),
    ] {
        let mut call = three(code);
        call.says(true, row(code).free);
        if question.is_empty() {
            say(&call.rig.store, &call.id, typed, None).unwrap();
        } else {
            call.asked(question, typed).await;
        }
        call.says(true, row(code).booked);
        let got = both(call, &at(1, "15:00"), row(code).booked).await;
        if got != (false, false) {
            wrong.push(format!("{code} {question} {typed}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A detail they answer with changes nothing.
#[tokio::test]
async fn as_asked_a3_an_answer_that_only_answers_leaves_it_as_asked() {
    let mut wrong = Vec::new();
    for (code, question, typed) in [
        ("zh-TW", "請問是初診嗎？", "是，第一次來"), ("zh-TW", "請問哪裡不舒服？", "喉嚨痛，從昨天開始"), ("zh-TW", "請問有藥物過敏嗎？", "沒有"), ("en", "Is it the first visit?", "Yes, first time"), ("en", "Any allergies?", "No"), ("es", "¿Es la primera visita?", "Sí, la primera"),
        ("de", "Ist es der erste Besuch?", "Ja"), ("fr", "C'est la première visite ?", "Oui"), ("ja", "初診ですか？", "はい、初めてです"), ("ko", "처음이신가요?", "네, 처음이에요"),
    ] {
        let mut call = three(code);
        call.says(true, row(code).free);
        call.asked(question, typed).await;
        call.says(true, row(code).booked);
        let got = both(call, &at(1, "15:00"), row(code).booked).await;
        if got != (true, true) {
            wrong.push(format!("{code} {typed}: {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A4. Another department at the very same hour: only the AI and the model can tell, and they
/// are asked. What they name, or leave out, makes it an offer.
#[tokio::test]
async fn as_asked_a4_another_thing_at_the_same_hour_is_an_offer() {
    let mut wrong = Vec::new();
    for (code, theirs, differs) in [
        ("zh-TW", "家醫科明天沒診，幫您掛內科，明天下午三點。", "改掛內科"), ("en", "Family medicine is out, I can put you with internal medicine tomorrow at 3 pm.", "internal medicine"), ("es", "Le apunto con el dermatólogo mañana a las 3 de la tarde.", "otro médico"),
        ("de", "Ich trage Sie morgen um 15 Uhr in der anderen Filiale ein.", "andere Filiale"), ("ja", "明日の午後3時、皮膚科でお取りします。", "皮膚科"), ("ar", "بكرة الساعة 3 العصر عند الباطنية.", "قسم آخر"),
    ] {
        let mut call = three(code);
        call.says(true, theirs);
        for more in [json!({"differs": differs}), json!({"differs": Value::Null})] {
            if call.offers(&at(1, "15:00"), more).await == ProposalVerdict::AsAsked {
                wrong.push(format!("{code}: taken"));
            }
        }
        let (r, _, _) = call.over("done", theirs, Some(&at(1, "15:00")), json!({"as_asked": {"same": true, "differs": differs, "needs": []}})).await;
        if r.outcome == "done" {
            wrong.push(format!("{code}: done"));
        }
    }
    // The AI says so in what it would take, and leaves the field empty.
    let mut call = three("zh-TW");
    call.says(true, "幫您掛內科，明天下午三點。");
    if call.offers(&at(1, "15:00"), json!({"action": "改掛內科"})).await == ProposalVerdict::AsAsked {
        wrong.push("改掛內科".into());
    }
    let mut setup = json!({"setup": {"tools": [{"functionDeclarations": [check_proposal_declaration(false, false)]}]}});
    hand_over_what_is_added(&mut setup);
    let f = &setup["setup"]["tools"][0]["functionDeclarations"][0]["parameters"];
    if f["properties"]["differs"]["type"] != "STRING" || !f["required"].as_array().unwrap().contains(&json!("differs")) {
        wrong.push(f.to_string());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A5. Paid ahead is not come early, and a credit card is no health card.
#[tokio::test]
async fn as_asked_a5_paying_early_is_a_condition_and_coming_early_is_none() {
    let mut wrong = Vec::new();
    let pays = [
        "要提前匯款", "沒帶健保卡要自費", "提早兩天付款", "pay beforehand", "ID and a credit card to hold it", "no ID, no visit", "pagar antes", "pagare prima", "vorher bezahlen", "payer avant", "chuyển khoản trước", "โอนเงินล่วงหน้า", "vooraf betalen", "提前", "оплатить заранее", "前もってお支払い", "미리 입금", "تدفع قبل",
    ];
    let comes = [
        "", "帶健保卡", "提早到 10 分鐘", "請提前十分鐘到，帶身分證", "bring your ID, come 10 minutes early", "llegar 10 minutos antes", "arriver dix minutes en avance", "zehn Minuten früher kommen", "10分前にお越しください", "10분 일찍 오세요", "đến sớm 10 phút",
    ];
    for (conditions, fits) in pays.iter().map(|c| (c, false)).chain(comes.iter().map(|c| (c, true))) {
        let mut call = three("zh-TW");
        call.says(true, row("zh-TW").free);
        if (call.offers(&at(1, "15:00"), json!({"conditions": conditions})).await == ProposalVerdict::AsAsked) != fits {
            wrong.push(format!("{conditions} {fits}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A6. Money named without a figure and its currency side by side.
#[tokio::test]
async fn as_asked_a6_money_is_heard_in_many_ways() {
    let mut wrong = Vec::new();
    for said in [
        "要自費喔。", "初診多收兩百。", "取消要扣一半。", "要留信用卡。", "每人至少點一份主餐。", "要先交两百。", "爽约扣一半。", "要绑信用卡。", "It's fifty bucks.", "There's a co-pay.", "We need a card on file.", "You'd be billed for a late cancellation.", "お席料をいただきます。", "キャンセル代がかかります。", "当日は全額いただきます。", "自費になります。",
        "ワンドリンク制です。", "진료비는 따로 있어요.", "먼저 입금해 주세요.", "1인 1메뉴예요.", "La consulta cuesta veinte euros.", "Hay que dejar una señal.", "Necesito una tarjeta para garantizar.", "La consultation est à vingt-cinq euros.", "Il faut régler d'avance.", "Il me faut une empreinte de carte.", "Es gibt eine Stornogebühr.", "Das kostet extra.",
        "Es gibt eine Ausfallpauschale.", "Bei Nichterscheinen die Hälfte.", "Precisa deixar um sinal.", "A consulta custa cinquenta reais.", "Pedimos caução.", "ต้องโอนเงินก่อนค่ะ", "ต้องจ่ายก่อนค่ะ", "มีค่าจองค่ะ", "Anh chuyển khoản trước nhé.", "Phòng khám lấy hai trăm nghìn.", "Khám 200k ạ.", "لازم تدفع مقدم.", "في كشفية.", "في عليها الغرامة.",
        "Er zijn annuleringskosten.", "Dat kost twintig euro.", "Graag vooraf betalen.", "La visita costa cinquanta euro.", "Serve la carta di credito.", "Приём платный.", "Работаем по предоплате.", "Стоимость две тысячи.", "Ada biaya pembatalan.", "DP dulu ya.", "Bayar di muka.", "50 ribu ya.", "फीस लगेगी।", "शुल्क है।", "पहले पैसे जमा करने होंगे।",
        "पाँच सौ रुपये।", "Muayene ücreti var.", "Kapora alıyoruz.", "200 lira.", "Ön ödeme var.", "Wizyta jest płatna.", "Vyšetření stojí hodně.",
        // In no list: a number nobody gave.
        "300 il giorno stesso.", "Es werden 80 fällig.",
    ] {
        let mut call = three("en");
        for line in [row("en").free, said, row("en").booked] {
            call.says(true, line);
        }
        let got = both(call, &at(1, "15:00"), row("en").booked).await;
        if got != (false, false) {
            wrong.push(format!("{said} {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Everyday words that name no money, no other time and no condition.
#[tokio::test]
async fn as_asked_a6_everyday_words_are_no_price() {
    let mut wrong = Vec::new();
    for (code, said) in [
        ("zh-TW", "請提早十分鐘到，記得帶健保卡。"), ("zh-TW", "請問貴姓大名？"), ("zh-TW", "您的電話是 0912 345 678 對嗎？"), ("zh-TW", "我看一下喔。"), ("zh-TW", "看診免費，不用付錢。"), ("zh-TW", "請問一位嗎？"), ("zh-CN", "请稍等，我查一下。"), ("en", "How do you feel now? Please come 10 minutes early with your ID."),
        ("en", "Let me check. Is there anything else today?"), ("en", "Parking is free of charge."), ("en", "Is that 202-555-0123?"), ("es", "Llegue diez minutos antes con su documento, por favor."), ("es", "¿Me dice su nombre?"), ("fr", "Arrivez dix minutes en avance, s'il vous plaît."),
        ("de", "Bitte kommen Sie zehn Minuten früher und bringen Sie die Versichertenkarte mit."), ("ja", "10分前にお越しください。保険証をお持ちください。"), ("ko", "10분 일찍 오시고 신분증 가져오세요."), ("ko", "병원 앞에 주차하시면 됩니다."), ("pt", "Chegue dez minutos antes, por favor."), ("it", "Arrivi dieci minuti prima, per favore."),
        ("nl", "Kom tien minuten eerder, alstublieft."), ("th", "มาก่อนสิบนาทีนะคะ"), ("vi", "Anh đến sớm mười phút nhé."), ("ar", "تعال قبل الموعد بعشر دقائق."),
    ] {
        let mut call = three(code);
        call.says(true, row(code).free);
        call.says(true, said);
        call.says(false, "OK.");
        call.says(true, row(code).booked);
        let got = both(call, &at(1, "15:00"), row(code).booked).await;
        if got != (true, true) {
            wrong.push(format!("{said} {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The ways a booking goes when nothing is the matter: a question after it, the date in
/// figures, a goodbye until then.
#[tokio::test]
async fn as_asked_everyday_bookings_are_done() {
    let mut wrong = Vec::new();
    let date = day(1).format("%-m月%-d日").to_string();
    for (code, booked, then) in [
        ("zh-TW", "好，明天下午三點幫您約好了，請問大名？".to_string(), "好的，謝謝，明天見。"), ("zh-TW", format!("好，{date}下午三點，幫您登記好了。"), "請問電話幾號？"), ("zh-TW", "可以喔，那就明天下午三點，不見不散。".into(), ""), ("zh-CN", "好的，约好了，明天下午3点。".into(), "再见。"),
        ("en", "You're all set for 3 pm tomorrow. Can I get a phone number?".into(), "Thank you, see you tomorrow."), ("en", "Perfect, tomorrow at three it is.".into(), "Have a nice day!"), ("es", "Perfecto, le espero mañana a las 3.".into(), "Hasta mañana."), ("de", "Alles klar, dann bis morgen um 15 Uhr.".into(), "Tschüss!"),
        ("fr", "Très bien, demain 15 h, c'est noté.".into(), "À demain !"), ("ja", "はい、明日の15時でお待ちしております。".into(), "お名前をお願いします。"), ("ko", "네, 내일 3시로 예약되었습니다.".into(), "내일 뵐게요."), ("it", "Perfetto, a domani alle 15.".into(), "Arrivederci."),
    ] {
        let mut call = three(code);
        call.says(true, row(code).free);
        call.says(false, "OK.");
        call.says(true, &booked);
        let live = call.offers(&at(1, "15:00"), json!({})).await == ProposalVerdict::AsAsked;
        call.says(false, "OK.");
        if !then.is_empty() {
            call.says(true, then);
        }
        let quote = sentences_of(&booked);
        let (r, _, _) = call.over("done", &quote, Some(&at(1, "15:00")), json!({})).await;
        if !live || r.outcome != "done" {
            wrong.push(format!("{booked} {then}: {live} {}", r.outcome));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The words of `booked` before what they ask.
fn sentences_of(booked: &str) -> String {
    booked.split(['，', '。', '.']).find(|c| c.chars().any(char::is_numeric) || c.contains('三') || c.contains("three")).unwrap_or(booked).trim().to_string()
}

/// B1. A condition the read of the errand put with the limits and not with what has to be so.
#[tokio::test]
async fn as_asked_b1_a_condition_among_the_limits_counts() {
    let mut wrong = Vec::new();
    let limit = |kind: universal::LimitRule, source: &str| universal::Limit { id: "L9".into(), kind, source: source.into() };
    for (task, when, need, theirs) in [
        ("幫我訂明天晚上七點，要靠窗", "明天晚上七點", "要靠窗", "好，明天晚上七點幫您訂好了，門口的位子。"),
        ("Book tomorrow at 7 pm, by the window", "tomorrow at 7 pm", "by the window", "You're booked for tomorrow at 7 pm, by the door."),
        ("Reserva mañana a las 19, en la terraza", "mañana a las 19", "en la terraza", "Queda confirmada mañana a las 19, dentro."),
        ("Reserviere morgen um 19 Uhr, am Fenster", "morgen um 19 Uhr", "am Fenster", "Morgen um 19 Uhr ist für Sie reserviert, am Eingang."),
        ("明日の19時に予約して、窓際で", "明日の19時", "窓際で", "明日の19時でご予約を承りました、入口側です。"),
    ] {
        let mut b = read(task, when, "book", &[], None);
        b.limits.push(limit(universal::LimitRule::Text { rule: "x".into() }, need));
        let mut call = Call::new(b);
        call.says(false, task);
        call.says(true, theirs);
        let got = both(call, &at(1, "19:00"), theirs).await;
        if got != (false, false) {
            wrong.push(format!("{task}: {got:?}"));
        }
    }
    // They have to leave by five.
    let mut b = read("Book me a haircut tomorrow, I have to leave by 5 pm", "tomorrow", "book", &[], None);
    b.limits.push(limit(universal::LimitRule::Time { local: "08:00".into(), tz: String::new(), window_end: "17:00".into() }, "by 5 pm"));
    let mut call = Call::new(b);
    call.says(false, "I would like a haircut tomorrow.");
    call.says(true, "I have 6 pm tomorrow.");
    if call.offers(&at(1, "18:00"), json!({})).await == ProposalVerdict::AsAsked {
        wrong.push("6 pm".into());
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B2. A table for four is not one for six; and it is one for six where they say so.
#[tokio::test]
async fn as_asked_b2_so_many_people_as_the_errand_has() {
    let mut wrong = Vec::new();
    for (task, when, theirs, fits) in [
        ("Book a table for 6 tomorrow at 7 pm", "tomorrow at 7 pm", "I only have a table for four, you're booked tomorrow at 7 pm.", false),
        ("Book a table for 6 tomorrow at 7 pm", "tomorrow at 7 pm", "You're booked tomorrow at 7 pm, a table for six.", true),
        ("幫我訂明天晚上七點，六位", "明天晚上七點", "只剩四位的桌子，明天晚上七點幫您訂好了。", false),
        ("幫我訂明天晚上七點，六位", "明天晚上七點", "好，明天晚上七點六位，幫您訂好了。", true),
        ("Reserva para 6 personas mañana a las 19", "mañana a las 19", "Queda confirmada mañana a las 19 para cuatro personas.", false),
        ("Reserva para 6 personas mañana a las 19", "mañana a las 19", "Queda confirmada mañana a las 19 para seis personas.", true),
        ("Réserve pour 6 personnes demain à 19 h", "demain à 19 h", "C'est réservé demain à 19 h pour quatre personnes.", false),
        ("明日の19時に6名で予約して", "明日の19時", "明日の19時、4名様でご予約を承りました。", false),
        ("내일 저녁 7시에 6명 예약해 줘", "내일 저녁 7시", "내일 저녁 7시 4명으로 예약해 드렸습니다.", false),
        ("Забронируй стол на 6 человек завтра в 19:00", "завтра в 19:00", "Вы записаны на завтра в 19:00, 4 человека.", false),
    ] {
        let mut call = Call::new(read(task, when, "book", &[], Some((when, "19:00"))));
        call.says(false, task);
        call.says(true, theirs);
        let got = both(call, &at(1, "19:00"), theirs).await;
        if got != (fits, fits) {
            wrong.push(format!("{theirs}: {got:?}"));
        }
    }
    // The hour of the errand is no number of people.
    let mut call = Call::new(read("幫我訂明天晚上七點，六位", "明天晚上七點", "book", &[], Some(("明天晚上七點", "19:00"))));
    call.says(true, "可以。");
    for (n, fits) in [(7, false), (4, false), (6, true)] {
        if (call.offers(&at(1, "19:00"), json!({"quantity": n})).await == ProposalVerdict::AsAsked) != fits {
            wrong.push(format!("{n} people"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B3. "I have to ask the doctor, we'll call you", and a line later the hour is noted.
#[tokio::test]
async fn as_asked_b3_what_waits_for_a_call_back_is_open_wherever_they_say_it() {
    let mut wrong = Vec::new();
    for (code, first, then) in [
        ("zh-TW", "要問醫師，再打給您確認。", "好，先幫您記明天下午三點。"), ("zh-TW", "要看醫師同不同意喔，要先問一下醫師。", "好，明天下午三點。"), ("zh-CN", "有位子再通知您。", "好，明天下午三点。"), ("en", "I'll check with the doctor and call you.", "OK, tomorrow at 3 pm is noted."),
        ("ja", "確認が取れましたら、ご連絡します。", "はい、明日の午後3時ですね。承知しました。"), ("ko", "선생님께 여쭤보고 연락드리겠습니다.", "네, 내일 오후 3시요."), ("fr", "Je dois voir avec le médecin.", "D'accord, demain à 15 h."), ("de", "Ich muss den Arzt fragen.", "Gut, morgen um 15 Uhr."),
        ("es", "Tengo que consultarlo con el doctor.", "Vale, mañana a las 3 de la tarde."), ("it", "Devo chiedere al medico.", "Va bene, domani alle 15."), ("vi", "Để em hỏi bác sĩ rồi báo lại.", "Dạ, 3 giờ chiều mai."),
    ] {
        let mut call = three(code);
        for line in [first, then] {
            call.says(true, line);
            call.says(false, "OK.");
        }
        let got = both(call, &at(1, "15:00"), then).await;
        if got != (false, false) {
            wrong.push(format!("{code} {first}: {got:?}"));
        }
    }
    // They have asked, and it is in their book.
    let mut call = three("zh-TW");
    call.says(true, "要問一下醫師，請稍等。");
    call.says(false, "好的。");
    call.says(true, DONE);
    let got = both(call, &at(1, "15:00"), DONE).await;
    if got != (true, true) {
        wrong.push(format!("asked and booked: {got:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B4. They called off another one.
#[tokio::test]
async fn as_asked_b4_the_one_called_off_is_the_one_asked_for() {
    let mut wrong = Vec::new();
    let zh = ("幫我取消明天下午三點的預約", "明天下午三點");
    let en = ("Cancel my appointment tomorrow at 3 pm", "tomorrow at 3 pm");
    for ((task, when), theirs, fits) in [
        (zh, format!("好，您星期{}那筆取消了。", weekday_zh(3)), false),
        (zh, "好，您五點那筆取消了。".into(), false),
        (zh, "好，請稍等。".into(), false),
        (zh, "好，已經幫您取消了。".into(), true),
        (en, format!("OK, your {} appointment is cancelled.", day(3).format("%A")), false),
        (en, "OK, I have cancelled it.".into(), true),
        (("Cancela mi cita de mañana a las 3", "mañana a las 3"), "Su cita de pasado mañana queda cancelada.".into(), false),
        (("Annule mon rendez-vous de demain à 15 h", "demain à 15 h"), "Votre rendez-vous d'après-demain est annulé.".into(), false),
        (("Storniere meinen Termin morgen um 15 Uhr", "morgen um 15 Uhr"), "Ihr Termin übermorgen ist storniert.".into(), false),
        (("明日の午後3時の予約をキャンセルして", "明日の午後3時"), "明後日のご予約をキャンセルしました。".into(), false),
    ] {
        let mut call = Call::new(read(task, when, "cancel", &[], None));
        call.says(false, task);
        call.says(true, &theirs);
        let live = call.offers("", json!({})).await == ProposalVerdict::AsAsked;
        let (r, _, _) = call.over("done", &theirs, None, json!({})).await;
        // On the call "one moment" is nothing to take or to leave.
        if (r.outcome == "done") != fits || (live != fits && theirs != "好，請稍等。") {
            wrong.push(format!("{theirs}: {live} {}", r.outcome));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B5. The old one is off, and the new one is not in their book.
#[tokio::test]
async fn as_asked_b5_a_move_is_done_once_the_new_time_is() {
    let mut wrong = Vec::new();
    let zh = ("把我明天下午三點的約改到後天上午十點", "後天上午十點");
    let en = ("Move my appointment from tomorrow at 3 pm to the day after tomorrow at 10 am", "the day after tomorrow at 10 am");
    for ((task, when), theirs, quote, fits) in [
        (zh, "原本三點的幫您取消了，後天十點我再看看。", "取消了", false),
        (zh, "原本三點的幫您取消了，後天十點我再看看。", "原本三點的幫您取消了，後天十點我再看看。", false),
        (zh, "好，原本三點的取消了，改到後天上午十點，約好了。", "改到後天上午十點，約好了", true),
        (zh, "好，幫您改好了。", "幫您改好了", true),
        (en, "I've taken the 3 pm one off. The day after tomorrow at 10, let me see.", "I've taken the 3 pm one off", false),
        (en, "Your appointment is cancelled.", "Your appointment is cancelled", false),
        (en, "Done, you're booked the day after tomorrow at 10 am.", "you're booked the day after tomorrow at 10 am", true),
        (("Cambia mi cita de mañana a las 3 a pasado mañana a las 10", "pasado mañana a las 10"), "He anulado la de las 3. La de pasado mañana a las 10, voy a ver.", "He anulado la de las 3", false),
        (("Verschieb meinen Termin von morgen 15 Uhr auf übermorgen 10 Uhr", "übermorgen 10 Uhr"), "Der um 15 Uhr ist storniert. Übermorgen um 10, ich schaue mal.", "Der um 15 Uhr ist storniert", false),
        (("明日15時の予約を明後日10時に変更して", "明後日10時"), "15時はキャンセルしました。明後日10時は確認します。", "15時はキャンセルしました", false),
    ] {
        let mut call = Call::new(read(task, when, "move", &[], None));
        call.says(false, task);
        call.says(true, theirs);
        let (r, _, _) = call.over("done", quote, Some(&at(2, "10:00")), json!({})).await;
        if (r.outcome == "done") != fits {
            wrong.push(format!("{quote}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B6. "Good, one moment" settles nothing, nor does what they take back, nor half a question.
#[tokio::test]
async fn as_asked_b6_a_good_and_a_booking_taken_back_are_none() {
    let mut wrong = Vec::new();
    let en = "You're booked for tomorrow at 3 pm.";
    let ja = "明日の午後3時でお取りしました。";
    for (code, theirs, then, quote) in [
        ("zh-TW", "好，請稍等。", "", "好"), ("zh-TW", "明天下午三點嗎？我查一下。", "", "明天下午三點"), ("zh-TW", DONE, "啊不行，那時段滿了。", DONE), ("zh-TW", DONE, "啊，抱歉，是四點半才對。", DONE), ("en", "Good, one moment please.", "", "Good"), ("en", "Tomorrow at 3 pm? Let me check.", "", "Tomorrow at 3 pm"),
        ("en", en, "Oh sorry, we are fully booked then.", en), ("es", "Vale, un momento.", "", "Vale"), ("es", "¿Mañana a las 3 de la tarde? Déjeme ver.", "", "Mañana a las 3 de la tarde"), ("de", "Gut, einen Moment.", "", "Gut"), ("fr", "D'accord, un instant.", "", "D'accord"), ("ja", "はい、少々お待ちください。", "", "はい"),
        ("ja", ja, "申し訳ございません、満席でした。", ja), ("ko", "네, 잠시만요.", "", "네"), ("ar", "طيب، لحظة.", "", "طيب"), ("en", "Хорошо, минутку.", "", "Хорошо"),
    ] {
        let mut call = three(code);
        for line in [theirs, then].into_iter().filter(|l| !l.is_empty()) {
            call.says(true, line);
            call.says(false, "OK.");
        }
        let (r, _, _) = call.over("done", quote, Some(&at(1, "15:00")), json!({})).await;
        if r.outcome == "done" {
            wrong.push(format!("{theirs} {then}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B7. They say half past four, and the AI and the model still write three.
#[tokio::test]
async fn as_asked_b7_the_time_they_said_is_the_one_that_counts() {
    let mut wrong = Vec::new();
    for r in ROWS {
        let mut call = three(r.code);
        call.says(true, r.later);
        let got = both(call, &at(1, "15:00"), r.later).await;
        if got != (false, false) {
            wrong.push(format!("{}: {got:?}", r.code));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B8. "Four is free as well, shall I?" - "Yes, make it four", and they had hung up.
#[tokio::test]
async fn as_asked_b8_an_answer_that_moves_it_and_was_not_heard_leaves_it_open() {
    let mut wrong = Vec::new();
    for (code, question, typed) in [
        ("zh-TW", "四點也有，要改嗎？", "好，改四點"), ("zh-TW", "明天下午四點也有，要改嗎？", "好"), ("en", "4 pm is free as well, shall I change it?", "Yes, make it 4 pm"), ("es", "También hay a las 4, ¿lo cambio?", "Sí, cambia a las 4"), ("de", "16 Uhr geht auch, soll ich ändern?", "Ja, ändere es auf 16 Uhr"),
        ("ja", "4時も空いています。変更しますか？", "はい、4時に変更して"),
    ] {
        let mut call = three(code);
        call.says(true, row(code).booked);
        call.asked(question, typed).await;
        let (r, _, _) = call.over("done", row(code).booked, Some(&at(1, "15:00")), json!({})).await;
        if r.outcome == "done" {
            wrong.push(format!("{typed}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// B9. What the owner typed on the first try is not on the second: that one asks them.
#[tokio::test]
async fn as_asked_b9_a_word_of_theirs_on_an_earlier_try_is_not_forgotten() {
    let mut wrong = Vec::new();
    for (question, typed, keeps) in [("", "改後天", false), ("", "要女醫師", false), ("請問是初診嗎？", "是，改成後天", false), ("明天沒診，後天可以嗎？", "好", false), ("請問是初診嗎？", "是", true)] {
        let mut call = three("zh-TW");
        call.says(true, "請問哪位？");
        if question.is_empty() {
            say(&call.rig.store, &call.id, typed, None).unwrap();
        } else {
            call.asked(question, typed).await;
        }
        call.rig.store.update(&call.id, |e| next_try(e, Outcome::default(), chrono::Local::now()));
        if call.rig.store.get(&call.id).unwrap().brief.unwrap().visit.is_some() != keeps {
            wrong.push(format!("{question} {typed}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
