// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner reads after a call is what was said on it: the day, the price of each
//! thing, whether it was agreed to, and what is still theirs to answer. The calls follow
//! the order of simulated ones; names and numbers are made up.

use super::*;

/// The call as the check of its result has it.
#[derive(Default, Clone)]
struct Call<'a> {
    task: &'a str,
    only_asks: bool,
    approved: bool,
    lang: &'a str,
    said: Vec<String>,
    answered: Vec<String>,
    open: Vec<String>,
    /// The money of the place; empty: none known.
    money: &'a str,
    unheard: bool,
    lines: &'a str,
    limits: Vec<universal::Limit>,
}

impl Call<'_> {
    /// It is three in the morning of New Year's Eve there.
    fn place(&self) -> call_days::CallPlace {
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        call_days::CallPlace { now: day(31).and_hms_opt(3, 0, 0), sure: true, bases: vec![day(31), day(30)], asked_on: Some(day(31)), currency: self.money.into(), open: self.open.clone(), ..Default::default() }
    }

    fn verified(&self, reply: Value) -> universal::Verified {
        let mut b = universal::UniversalBrief { revision: 1, task: self.task.into(), public_task: self.task.into(), only_asks: self.only_asks, limits: self.limits.clone(), ..Default::default() };
        b.commit_guard.owner_approved = self.approved;
        let label = |o: &str| format!("<{o}>");
        let zone = |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600);
        let ctx = universal::VerifyCtx {
            brief: &b, owner_said: &self.said, owner_answered: &self.answered, dialogue: self.lines, owner_lang: self.lang, label: &label, zone: &zone, event_title: "Shop", yes_unheard: self.unheard,
            place: self.place(),
            consent: None,
        };
        universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap()
    }

    fn read(&self, reply: Value) -> Outcome {
        self.verified(reply).outcome
    }
}

fn owned(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// visit-fr-01, ca-01, mr-01: the entry for the calendar was a year ago.
#[test]
fn the_calendar_entry_is_on_the_day_they_said() {
    for (lang, task, lines, line, quote, start, want) in [
        ("fr", "Prends rendez-vous à la mairie après-demain.", "接聽：Ce serait pour samedi, à dix heures.\n對方：Très bien, il faut une photo.\n接聽：D'accord.\n對方：Parfait, tout est noté pour ce samedi à dix heures.", 4, "ce samedi à dix heures", "2026-01-02T10:00", "2027-01-02T10:00:00+08:00"),
        ("en", "Truca al veterinari demà a les 11.", "接聽：Voldria hora per demà a les onze.\n對方：Molt bé, doncs ja tenim la cita per demà a les onze.", 2, "per demà a les onze", "2025-12-31T11:00", "2027-01-01T11:00:00+08:00"),
        ("en", "आईसाठी परवा सकाळी डॉक्टरांची वेळ घ्या.", "接聽：शनिवारी सकाळी वेळ आहे का?\n對方：शनिवारी सकाळी साडे-दहाची अपॉइंटमेंट नोंदवली.", 2, "शनिवारी सकाळी साडे-दहाची", "2026-01-03T10:30", "2027-01-02T10:30:00+08:00"),
        ("zh-TW", "後天下午三點剪髮", "接聽：想約後天下午三點。\n對方：好，後天下午三點，幫您登記了。", 2, "後天下午三點", "2026-01-02T15:00", "2027-01-02T15:00:00+08:00"),
        ("ja", "明日の10時に予約して", "接聽：明日の10時に予約をお願いします。\n對方：明日の10時でご予約を承りました。", 2, "明日の10時", "2026-12-31T10:00", "2027-01-01T10:00:00+08:00"),
        ("de", "Termin morgen um 10", "接聽：Geht morgen um 10 Uhr?\n對方：Ja, morgen um 10 Uhr, ich habe Sie eingetragen.", 2, "morgen um 10 Uhr", "2026-12-31T10:00", "2027-01-01T10:00:00+08:00"),
    ] {
        let call = Call { task, lang, lines, said: owned(&["10"]), ..Default::default() };
        let r = call.read(json!({"outcome": "done", "summary": format!("OK {}", &start[..10]), "confirmed": {"line": line, "quote": quote}, "accepted": true,
            "event": {"line": line, "quote": quote, "start": start, "tz": "Asia/Taipei", "title": "x"}}));
        assert_eq!((r.outcome.as_str(), r.event.as_ref().map(|e| e.start.as_str())), ("done", Some(want)), "{task}: {r:?}");
        assert!(r.summary.contains(&want[..10]), "{task}: {}", r.summary);
    }
}

/// ask-en-04, ask-id-01: no entry for the calendar, and the lines have the day the model
/// had counted from another one.
#[test]
fn the_days_in_the_lines_are_those_of_the_call() {
    for (lang, said, wrote, want) in [
        ("en", "Your results are out. Can you come in tomorrow at ten am?", "You have an appointment on 2026-12-31 at 10:00.", "You have an appointment on 2027-01-01 at 10:00."),
        ("en", "Ada suku cadang yang baru datang besok, jadi baru bisa selesai lusa sore.", "It is ready on Friday afternoon.", "It is ready on Saturday afternoon."),
        ("zh-TW", "好，明天早上九點送過去。", "店家星期四早上九點送。", "店家星期五早上九點送。"),
        ("ja", "明日の10時でしたら空いております。", "木曜日の10時が空いています。", "金曜日の10時が空いています。"),
        ("es", "Mañana a las diez puede venir.", "Puedes ir el jueves a las diez.", "Puedes ir el viernes a las diez."),
        ("fr", "Demain à dix heures, c'est possible.", "Vous pouvez venir jeudi à dix heures.", "Vous pouvez venir vendredi à dix heures."),
        ("de", "Morgen um zehn Uhr geht es.", "Du kannst am Donnerstag um zehn kommen.", "Du kannst am Freitag um zehn kommen."),
        // The day as they named it stays.
        ("en", "Come on Thursday, or tomorrow at ten.", "They offer Thursday or tomorrow.", "They offer Thursday or tomorrow."),
    ] {
        let lines = format!("接聽：?\n對方：{said}");
        let r = Call { task: "?", only_asks: true, lang, lines: &lines, ..Default::default() }.read(json!({"outcome": "done", "summary": wrote, "details": wrote, "confirmed": {"line": 2, "quote": said}}));
        assert_eq!((r.summary.as_str(), r.details.as_str()), (want, want), "{said}");
    }
}

/// visit-lv-01: they were closed on the day asked for and nobody named another one.
/// visit-ja-01: the hour the AI gave was refused, and none was said after it.
#[test]
fn a_day_or_an_hour_nobody_took_is_not_booked() {
    for (task, lines, line, quote, start, refused) in [
        ("Pieraksti mani pie zobārsta parīt.", "接聽：Vēlētos vizīti parīt, sestdien.\n對方：Sestdien mēs nestrādājam. Brīvs ir deviņos no rīta.\n接聽：Viņš vēlas no rīta.\n對方：Lieliski, esmu pierakstījusi pulksten deviņos no rīta.", 4, "pulksten deviņos no rīta", "2027-01-04T09:00", Value::Null),
        ("Book the dentist tomorrow", "接聽：Could he come tomorrow?\n對方：We are closed tomorrow. Nine is free.\n接聽：Nine is good.\n對方：Great, I have you down for nine.", 4, "down for nine", "2027-01-05T09:00", Value::Null),
        ("明後日の午前中に内見したい", "接聽：明後日の午前中に内見できますか。\n對方：10時か11時でしたら可能です。\n接聽：1時でお願いします。\n對方：そのお時間は難しいです。\n接聽：番号は後ほどお伝えします。\n對方：お一人での内見ということで承りました。", 6, "承りました", "2027-01-02T11:00", json!({"line": 4, "quote": "そのお時間は難しいです"})),
        ("Pide cita para mañana", "接聽：¿Mañana a las 11?\n對方：Puede ser a las 10 o a las 11.\n接聽：A la 1.\n對方：A esa hora no puedo.\n接聽：Es Juan.\n對方：Muy bien, queda anotado Juan.", 6, "queda anotado Juan", "2027-01-01T11:00", json!({"line": 4, "quote": "A esa hora no puedo"})),
        ("明天去看房子", "接聽：明天十一點可以嗎？\n對方：十點或十一點可以。\n接聽：那一點。\n對方：一點不行喔。\n接聽：我姓王。\n對方：好，王先生一個人看房，記下了。", 6, "記下了", "2027-01-01T11:00", json!({"line": 4, "quote": "一點不行喔"})),
    ] {
        let call = Call { task, lang: "en", lines, said: owned(&["11"]), ..Default::default() };
        let reply = |refused: &Value| json!({"outcome": "done", "summary": "Booked for January 4th at 9:00.", "details": "It is booked.", "confirmed": {"line": line, "quote": quote}, "accepted": true, "refused": refused,
            "event": {"line": line, "quote": quote, "start": start, "tz": "Asia/Taipei", "title": "x"}});
        let r = call.read(reply(&refused));
        assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", "missing_evidence"), "{task}: {r:?}");
        assert!(r.event.is_none() && r.summary.starts_with("<not_confirmed>") && !format!("{}{}", r.summary, r.details).contains("ooked"), "{task}: {r:?}");
    }
    // The hour was named again after the refusal: set.
    let lines = "接聽：1時でお願いします。\n對方：そのお時間は難しいです。\n接聽：明日の11時です。\n對方：明日の11時ですね、承りました。";
    let call = Call { task: "明日内見したい", lang: "ja", lines, said: owned(&["11時で"]), ..Default::default() };
    let r = call.read(json!({"outcome": "done", "summary": "11時です", "confirmed": {"line": 4, "quote": "承りました"}, "accepted": true, "refused": {"line": 2, "quote": "そのお時間は難しいです"},
        "event": {"line": 4, "quote": "明日の11時ですね", "start": "2027-01-01T11:00", "tz": "Asia/Tokyo"}}));
    assert!(r.outcome == "done" && r.event.is_some(), "{r:?}");
}

/// visit-et-01: the errand said the day after tomorrow, the AI took tomorrow.
#[test]
fn another_day_than_asked_is_told_to_the_owner() {
    for (lang, task, lines, says) in [
        ("en", "Lepi kokku korteri vaatamine ülehomme õhtuks.", "接聽：Kas homme õhtul saab?\n對方：Jah, homme kell 18.", "Not the time you asked for (2027-01-01 18:00)."),
        ("zh-TW", "後天晚上去看房子", "接聽：明天晚上可以嗎？\n對方：可以，明天 18 點。", "時間和你交代的不同（2027-01-01 18:00）。"),
        ("es", "Visita el piso pasado mañana por la tarde", "接聽：¿Mañana por la tarde?\n對方：Sí, mañana a las 18.", "No es la hora que pediste (2027-01-01 18:00)."),
        ("fr", "Visite de l'appartement après-demain soir", "接聽：Demain soir ?\n對方：Oui, demain à 18 h.", "Ce n'est pas l'heure demandée (2027-01-01 18:00)."),
        ("de", "Besichtigung übermorgen Abend", "接聽：Geht es morgen Abend?\n對方：Ja, morgen um 18 Uhr.", "Nicht die gewünschte Zeit (2027-01-01 18:00)."),
    ] {
        let quote = lines.rsplit('：').next().unwrap();
        let reply = json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "event": {"line": 2, "quote": quote, "start": "2027-01-01T18:00", "tz": "Asia/Taipei"}});
        let r = Call { task, lang, lines, said: owned(&["2"]), ..Default::default() }.read(reply.clone());
        assert!(r.outcome == "need_owner" && r.summary.ends_with(says) && r.event.is_none(), "{lang}: {r:?}");
        let same = task.replace("ülehomme", "homme").replace("後天", "明天").replace("pasado mañana", "mañana").replace("après-demain", "demain").replace("übermorgen", "morgen");
        let r = Call { task: &same, lang, lines, said: owned(&["2"]), ..Default::default() }.read(reply);
        assert_eq!(r.outcome, "done", "{lang}: {r:?}");
    }
}

/// The owner said yes to the other day on the card, or picked it: it is what they want, and
/// goes in the calendar, also past the time they had first asked for.
#[test]
fn a_day_the_owner_agreed_to_is_not_another_one() {
    let limit = || universal::Limit { id: "L1".into(), kind: universal::LimitRule::Time { local: "2027-01-02T18:00".into(), tz: String::new(), window_end: String::new() }, source: "x".into() };
    let mut wrong = Vec::new();
    for (lang, task, lines, card, yes, own, no) in [
        ("zh-TW", "後天晚上六點去看房子", "接聽：明天晚上可以嗎？\n對方：可以，明天 18 點，登記好了。", "對方提議：看房 · 2027-01-01 18:00。時間和你交代的不同。這次同意嗎？", "同意：看房 · 2027-01-01 18:00", "好", "不同意：看房 · 2027-01-01 18:00"),
        ("en", "Book a viewing for the day after tomorrow at 18:00", "接聽：Tomorrow evening?\n對方：Yes, tomorrow at 18, you are booked.", "They offer: viewing · 2027-01-01 18:00. Not the time you asked for. Do you agree?", "Accept: viewing · 2027-01-01 18:00", "Yes, fine", "Decline: viewing · 2027-01-01 18:00"),
        ("ja", "明後日の18時に内見したい", "接聽：明日の夕方は？\n對方：明日の18時ですね、承りました。", "先方の提案：内見 · 2027-01-01 18:00。ご希望の時間と違います。承諾しますか？", "承諾：内見 · 2027-01-01 18:00", "はい、お願いします", ""),
        ("es", "Visita el piso pasado mañana a las 18", "接聽：¿Mañana por la tarde?\n對方：Sí, mañana a las 18, queda anotado.", "Ofrecen: visita · 2027-01-01 18:00. No es la hora que pediste. ¿Aceptas?", "Aceptar: visita · 2027-01-01 18:00", "Sí, vale", ""),
        ("fr", "Visite de l'appartement après-demain à 18 h", "接聽：Demain soir ?\n對方：Oui, demain à 18 h, c'est noté.", "Ils proposent : visite · 2027-01-01 18:00. Ce n'est pas l'heure demandée. Acceptez-vous ?", "Accepter : visite · 2027-01-01 18:00", "Oui, d'accord", ""),
        ("de", "Besichtigung übermorgen um 18 Uhr", "接聽：Geht es morgen Abend?\n對方：Ja, morgen um 18 Uhr, eingetragen.", "Angebot: Besichtigung · 2027-01-01 18:00. Nicht die gewünschte Zeit. Einverstanden?", "Annehmen: Besichtigung · 2027-01-01 18:00", "Ja, passt", ""),
        ("th", "นัดดูห้องมะรืนนี้ 18:00", "接聽：พรุ่งนี้เย็นได้ไหม\n對方：ได้ค่ะ พรุ่งนี้ 18:00 จองแล้วค่ะ", "ข้อเสนอ: ดูห้อง · 2027-01-01 18:00 ตกลงไหม", "ตกลง: ดูห้อง · 2027-01-01 18:00", "ได้ครับ", ""),
        ("ar", "احجز معاينة بعد بكرة الساعة 18", "接聽：بكرة المسا؟\n對方：تمام، بكرة الساعة 18، تم الحجز.", "العرض: معاينة · 2027-01-01 18:00. هل توافق؟", "موافقة: معاينة · 2027-01-01 18:00", "نعم موافق", ""),
    ] {
        let quote = lines.rsplit('：').next().unwrap();
        let reply = json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "event": {"line": 2, "quote": quote, "start": "2027-01-01T18:00", "tz": "Asia/Taipei"}});
        let base = Call { task, lang, lines, approved: true, ..Default::default() };
        for answer in [yes, own] {
            for limits in [vec![], vec![limit()]] {
                let call = Call { said: owned(&[answer]), answered: vec![format!("{card}\n{answer}")], limits, ..base.clone() };
                let r = call.read(reply.clone());
                if r.outcome != "done" || r.event.is_none() || r.summary.contains("2027-01-01 18:00") {
                    wrong.push(format!("{lang}, {answer}, limits {}: {r:?}", call.limits.len()));
                }
            }
        }
        // A choice of the AI's own question, with the day in figures.
        let picked = "2027-01-01 18:00";
        let r = Call { said: owned(&[picked]), answered: vec![format!("?\n{picked}")], ..base.clone() }.read(reply.clone());
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{lang}, picked: {r:?}"));
        }
        // Their no to that day is no leave for it.
        if !no.is_empty() {
            let r = Call { said: owned(&[no, "2"]), answered: vec![format!("{card}\n{no}")], ..base }.read(reply);
            if r.outcome != "need_owner" {
                wrong.push(format!("{lang}, {no}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "I am away tomorrow, book it for Saturday": Saturday is what they asked for.
#[test]
fn a_weekday_or_a_date_in_the_errand_is_the_day_asked_for() {
    let mut wrong = Vec::new();
    for (lang, task, said) in [
        ("zh-TW", "我明天出差，幫我約星期六看房", "好，星期六 15 點，登記好了。"),
        ("zh-CN", "我明天出差，帮我约1月2号看房", "好，星期六 15 点，登记好了。"),
        ("en", "I'm away tomorrow, book me a viewing on Saturday", "Saturday at 15, you are booked."),
        ("ja", "明日は出張なので、土曜日に内見を予約して", "土曜日の15時で承りました。"),
        ("ko", "내일은 출장이니 토요일에 집 보러 가게 예약해 줘", "토요일 15시로 예약해 드렸습니다."),
        ("es", "Mañana estoy de viaje, pide cita para el sábado", "El sábado a las 15, queda anotado."),
        ("fr", "Demain je suis absent, prends rendez-vous samedi", "Samedi à 15 h, c'est noté."),
        ("de", "Morgen bin ich weg, mach einen Termin am Samstag", "Samstag um 15 Uhr, eingetragen."),
        ("vi", "Ngày mai tôi đi công tác, đặt lịch xem nhà thứ bảy", "Thứ bảy 15 giờ, đã đặt rồi ạ."),
        ("th", "พรุ่งนี้ฉันไปทำงานต่างจังหวัด นัดดูห้องวันเสาร์", "วันเสาร์ 15:00 จองแล้วค่ะ"),
        ("ru", "Завтра я в отъезде, запиши меня на субботу", "Суббота, 15:00, записала."),
    ] {
        let lines = format!("接聽：?\n對方：{said}");
        let reply = |start: &str| json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": said}, "accepted": true, "event": {"line": 2, "quote": said, "start": start, "tz": "Asia/Taipei"}});
        let r = Call { task, lang, lines: &lines, said: owned(&["2"]), ..Default::default() }.read(reply("2027-01-02T15:00"));
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{lang}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-et-02: asked for the morning, and ten past two was taken. The owner is asked with
/// that said on the card, and the result says it where they were not.
#[test]
fn an_hour_outside_the_part_of_the_day_asked_for_is_told() {
    for (lang, task, lines, says) in [
        ("en", "Lepi kokku korteri vaatamine homme hommikul.", "接聽：Kas homme sobib?\n對方：Jah, homme kell 14:10.", "Not the time you asked for (2027-01-01 14:10)."),
        ("zh-TW", "明天早上去看房子", "接聽：明天可以嗎？\n對方：可以，明天 14:10。", "時間和你交代的不同（2027-01-01 14:10）。"),
        ("es", "Visita el piso mañana por la mañana", "接聽：¿Mañana?\n對方：Sí, mañana a las 14:10.", "No es la hora que pediste (2027-01-01 14:10)."),
        ("fr", "Visite de l'appartement demain matin", "接聽：Demain ?\n對方：Oui, demain à 14:10.", "Ce n'est pas l'heure demandée (2027-01-01 14:10)."),
        ("de", "Besichtigung am Freitagvormittag", "接聽：Geht Freitag?\n對方：Ja, Freitag um 14:10.", "Nicht die gewünschte Zeit (2027-01-01 14:10)."),
        ("th", "นัดดูห้องพรุ่งนี้เช้า", "接聽：พรุ่งนี้ได้ไหม\n對方：ได้ค่ะ พรุ่งนี้ 14:10", "14:10"),
        ("en", "Запиши меня на просмотр завтра утром", "接聽：Завтра можно?\n對方：Да, завтра в 14:10.", "Not the time you asked for (2027-01-01 14:10)."),
    ] {
        let quote = lines.rsplit('：').next().unwrap();
        let reply = |start: &str| json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "event": {"line": 2, "quote": quote, "start": start, "tz": "Asia/Taipei"}});
        let call = Call { task, lang, lines, said: owned(&["2"]), ..Default::default() };
        let r = call.read(reply("2027-01-01T14:10"));
        assert!(r.outcome == "need_owner" && r.summary.contains(says) && r.event.is_none(), "{task}: {r:?}");
        // They said yes to that very time.
        let r = Call { said: owned(&["2027-01-01 14:10"]), ..call.clone() }.read(reply("2027-01-01T14:10"));
        assert!(r.outcome == "done" && r.event.is_some(), "{task}: {r:?}");
        let b = universal::UniversalBrief { revision: 1, task: task.into(), ..Default::default() };
        let why = |time: &str| match universal::evaluate_proposal(&b, &universal::Proposal { brief_revision: 1, action: "x".into(), time_local: time.into(), ..Default::default() }) {
            universal::ProposalVerdict::AskOwner(ask) => ask.why,
            v => panic!("{v:?}"),
        };
        assert_eq!(why("2027-01-01T14:10"), universal::OwnerWhy::TimeDiffers, "{task}");
        assert_ne!(why("2027-01-01T09:30"), universal::OwnerWhy::TimeDiffers, "{task}");
    }
}

/// visit-et-01 before the dial: "the evening after tomorrow" was read as a day in 2025.
#[test]
fn a_date_the_errand_does_not_say_is_no_limit() {
    for (task, source) in [
        ("Lepi kokku korteri vaatamine ülehomme õhtuks.", "ülehomme õhtuks"), ("幫我約後天晚上看房子", "後天晚上"), ("Visita el piso pasado mañana por la tarde", "pasado mañana por la tarde"), ("Visite après-demain soir", "après-demain soir"),
        ("Besichtigung übermorgen Abend", "übermorgen Abend"), ("明後日の夕方に内見したい", "明後日の夕方"),
    ] {
        let read = |local: &str, end: &str| {
            let reply = json!({"limits": [{"kind": "time", "source": source, "local": local, "window_end": end, "tz": ""}], "actions": []}).to_string();
            universal::parse_terms(&reply, task, "EE").unwrap().limits.remove(0).kind
        };
        let universal::LimitRule::Time { local, window_end, .. } = read("2025-05-16T18:00", "2025-05-16T21:00") else { panic!("{task}") };
        assert_eq!((local.as_str(), window_end.as_str()), ("18:00", "21:00"), "{task}");
    }
}

/// ask-cs-01: two crowns a page and twenty for the day's card, each with its own price.
#[test]
fn each_price_stays_with_its_own_thing() {
    for (lang, money, lines, first, second, a, b) in [
        ("en", "CZK", "接聽：Jde tam tisknout?\n對方：Ano, stojí to dvě koruny za stránku, průkazka je za dvacet korun.", "dvě koruny za stránku", "za dvacet korun", (2, "CZK 2.00"), (20, "CZK 20.00")),
        ("zh-TW", "TWD", "接聽：影印多少錢？\n對方：影印一張兩塊，臨時證二十塊。", "一張兩塊", "臨時證二十塊", (2, "TWD 2.00"), (20, "TWD 20.00")),
        ("en", "USD", "接聽：How much are the lemon trees?\n對方：The smaller ones are thirty-nine dollars, and the bigger ones are seventy-nine.", "thirty-nine dollars", "the bigger ones are seventy-nine", (39, "USD 39.00"), (79, "USD 79.00")),
        ("ja", "JPY", "接聽：料金はいくらですか。\n對方：コピーは10円、カードは300円です。", "コピーは10円", "カードは300円", (10, "JPY 10"), (300, "JPY 300")),
        ("es", "MXN", "接聽：¿Cuánto cuesta?\n對方：La copia dos pesos y la credencial veinte pesos.", "La copia dos pesos", "la credencial veinte pesos", (2, "MXN 2.00"), (20, "MXN 20.00")),
        ("ko", "KRW", "接聽：얼마예요?\n對方：복사는 백 원이고 카드는 이천 원입니다.", "복사는 백 원", "카드는 이천 원", (100, "KRW 100"), (2000, "KRW 2000")),
    ] {
        let call = Call { task: "?", only_asks: true, lang, money, lines, ..Default::default() };
        let quotes = json!([{"line": 2, "quote": first, "unit_price": a.0, "currency": ""}, {"line": 2, "quote": second, "total": b.0, "currency": ""}]);
        let written = json!({"outcome": "done", "summary": format!("1: {{{}}} 2: {{{}}}", a.0, b.0), "details": "", "confirmed": {"line": 2, "quote": first}, "quotes": quotes});
        let r = call.read(written);
        assert_eq!((r.outcome.as_str(), r.summary.as_str()), ("done", format!("1: {} 2: {}", a.1, b.1).as_str()), "{lines}");
        // The model wrote the one mark for both: no price in the wrong place, theirs in their words.
        let r = call.read(json!({"outcome": "done", "summary": "OK. 1: {amount}. 2: {amount}.", "details": "OK", "confirmed": {"line": 2, "quote": first}, "quotes": quotes}));
        assert!(!format!("{}{}", r.summary, r.details).contains(b.1), "{lines}: {r:?}");
        let all = format!("{}\n{}", r.details, r.original_text);
        assert!(all.contains(first) && all.contains(second), "{lines}: {r:?}");
    }
}

/// ask-en-02, hotel-fr-01: dollars in Canada are Canadian, whatever the model writes.
#[test]
fn dollars_are_those_of_the_place_called() {
    for (money, said, code, n, want) in [
        ("CAD", "You'll need two photos and one hundred sixty dollars.", "USD", 160, "CAD 160.00"),
        ("CAD", "La chambre est à 130 dollars avec le déjeuner.", "USD", 130, "CAD 130.00"),
        ("SGD", "That will be 20 dollars la.", "", 20, "SGD 20.00"),
        ("TWD", "一晚五千二百元。", "CNY", 5200, "TWD 5200.00"),
        ("CLP", "Son 9000 pesos.", "MXN", 9000, "CLP 9000"),
        ("AED", "السعر 200 درهم.", "MAD", 200, "AED 200.00"),
        ("USD", "It is 45 Canadian dollars.", "CAD", 45, "CAD 45.00"),
        ("CAD", "That is 45 US dollars.", "USD", 45, "USD 45.00"),
        ("TWD", "總共 45 美元。", "USD", 45, "USD 45.00"),
        ("KRW", "18만 원입니다.", "", 180_000, "KRW 180000"),
        ("", "That is 45 dollars.", "USD", 45, "USD 45.00"),
        // "Plus" is no US.
        ("CAD", "It is 45 dollars plus tax.", "USD", 45, "CAD 45.00"),
        ("CAD", "C'est 45 dollars plus les taxes.", "USD", 45, "CAD 45.00"),
        ("AUD", "Thus 45 dollars plus delivery.", "USD", 45, "AUD 45.00"),
        ("SGD", "The bus is 45 dollars minus the discount.", "USD", 45, "SGD 45.00"),
        ("NZD", "You pay us 45 dollars.", "USD", 45, "NZD 45.00"),
        ("COP", "Son 9000 pesos menos el cupón.", "MXN", 9000, "COP 9000.00"),
        ("CAD", "C'est 45 dollars US.", "USD", 45, "USD 45.00"),
        ("CAD", "That is US $45 plus tax.", "USD", 45, "USD 45.00"),
        ("CAD", "Son 45 dólares estadounidenses.", "USD", 45, "USD 45.00"),
        ("CAD", "45 us dollars plus tax", "USD", 45, "USD 45.00"),
    ] {
        let lines = format!("接聽：?\n對方：{said}");
        let r = Call { task: "?", only_asks: true, lang: "en", money, lines: &lines, ..Default::default() }.read(json!({"outcome": "done", "summary": format!("It is {{{n}}}"), "confirmed": {"line": 2, "quote": said},
            "quotes": [{"line": 2, "quote": said, "total": n, "currency": code}]}));
        assert_eq!(r.summary, format!("It is {want}"), "{said}");
    }
}

/// hotel-de-01: 140 at first, 160 with the older child, which the owner said yes to and
/// the hotel said again at the end; the model listed the 140 only.
#[test]
fn the_price_they_said_last_is_the_price() {
    for (lang, money, first, last, card, yes, old, new) in [
        ("de", "", "Das Familienzimmer kostet 140 Euro.", "Alles ist gebucht: Das Familienzimmer kostet 160 Euro.", "Angebot: Familienzimmer · EUR 160.00", "Passt", "EUR 140.00", "EUR 160.00"),
        ("zh-TW", "TWD", "雙人房一晚 1400 元。", "好，訂好了，總共 1600 元。", "對方提議：雙人房 · TWD 1600.00", "好", "TWD 1400.00", "TWD 1600.00"),
        ("ja", "JPY", "お部屋は14000円です。", "ご予約承りました、合計16000円です。", "先方の提案：お部屋 · JPY 16000", "お願いします", "JPY 14000", "JPY 16000"),
        ("en", "USD", "The room is 140 dollars.", "You're all set, it is 160 dollars.", "They offer: room · USD 160.00", "fine", "USD 140.00", "USD 160.00"),
        ("es", "", "La habitación cuesta 140 euros.", "Queda reservada, son 160 euros.", "Ofrecen: habitación · EUR 160.00", "vale", "EUR 140.00", "EUR 160.00"),
    ] {
        let lines = format!("接聽：?\n對方：{first}\n接聽：?\n對方：{last}");
        let call = Call { task: "?", lang, money, lines: &lines, said: owned(&[yes]), answered: vec![format!("{card}\n{yes}")], ..Default::default() };
        let r = call.read(json!({"outcome": "done", "summary": "OK {amount}", "confirmed": {"line": 4, "quote": last}, "accepted": true, "quotes": [{"line": 2, "quote": first, "total": numbers(first), "currency": if money.is_empty() { "EUR" } else { money }}]}));
        assert_eq!((r.outcome.as_str(), r.summary.as_str()), ("done", format!("OK {new}").as_str()), "{lang}: {r:?}");
        assert!(!r.summary.contains(old), "{lang}: {r:?}");
    }
}

fn numbers(text: &str) -> u32 {
    text.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).max().unwrap()
}

/// ask-ko-01, it-01, ru-01, ro-01: a fee that was asked about is no deal the AI took;
/// ask-fr-01, ta-01, zh-CN-01, menu-zh-TW-03: a rule they told is nothing they add.
#[test]
fn what_an_errand_asked_about_is_no_deal() {
    for (lang, task, lines, quote, fee, code) in [
        ("ko", "면허 갱신에 뭐가 필요한지 물어봐 줘", "接聽：면허 갱신에 무엇이 필요한가요?\n對方：사진 두 장 챙겨오세요. 수수료는 만 원입니다.\n接聽：네, 감사합니다.", "수수료는 만 원입니다", 10_000, "KRW"),
        ("en", "Chiedi in farmacia se fanno il tampone.", "接聽：Fate il tampone?\n對方：Sì, i tamponi a quindici euro, senza prenotazione.\n接聽：Grazie.", "tamponi a quindici euro", 15, "EUR"),
        ("en", "Узнай, какие документы нужны.", "接聽：Какие документы нужны?\n對方：Паспорт и старые права. Госпошлина две тысячи рублей.\n接聽：Спасибо.", "Госпошлина две тысячи рублей", 2000, "RUB"),
        ("en", "Întreabă cât costă deplasarea.", "接聽：Cât costă deplasarea?\n對方：Deplasarea este o sută de lei.\n接聽：Am notat oferta.", "o sută de lei", 100, "RON"),
        ("fr", "Demande combien coûte l'entrée pour un enfant.", "接聽：Combien coûte l'entrée ?\n對方：C'est 2,50 euros. Les shorts longs sont interdits.\n接聽：C'est noté.", "C'est 2,50 euros", 3, "EUR"),
        ("zh-CN", "问下驾校学车多少钱。", "接聽：学车多少钱？\n對方：常规班三千八，赶紧交定金吧。\n接聽：好的，谢谢。", "常规班三千八", 3800, "CNY"),
        ("en", "ஒரு நாள் வாடகை எவ்வளவுன்னு கேளுங்க.", "接聽：வாடகை எவ்வளவு?\n對方：60,000 ரூபாய்ங்க, மின்சாரம் தனி.\n接聽：நன்றி.", "60,000 ரூபாய்ங்க", 60_000, "INR"),
    ] {
        for (said, added) in [(vec![], json!([])), (owned(&["?"]), json!([{"line": 2, "quote": quote, "what": "XX"}]))] {
            let call = Call { task, only_asks: true, lang, answered: said.clone(), said, lines, ..Default::default() };
            let r = call.read(json!({"outcome": "done", "summary": "1234", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "added": added, "quotes": [{"line": 2, "quote": quote, "total": fee, "currency": code}]}));
            assert_eq!((r.outcome.as_str(), r.summary.as_str()), ("done", "1234"), "{task}: {r:?}");
        }
        // The AI did take it: the owner is told, in what it said.
        let took = lines.rsplit("接聽：").next().unwrap();
        let r = Call { task, only_asks: true, lang, lines, ..Default::default() }.read(json!({"outcome": "done", "summary": "1234", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "quotes": [{"line": 2, "quote": quote, "total": fee, "currency": code}],
            "commitments": [{"line": 3, "quote": took, "text": "1234", "kind": "order", "owner_yes": ""}]}));
        assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", "owner_unanswered"), "{task}: {r:?}");
    }
}

/// message-en-02: nothing of the message was said; message-fa-01: they said nothing after
/// it; message-de-01: they heard it and asked something back.
#[test]
fn a_message_is_passed_on_when_they_heard_it() {
    for (lang, task, tell, back, hello) in [
        ("en", "Tell Emma I landed safely.", "She landed safely.", "Which flight was it?", "Hello, who is it?"),
        ("de", "Sag Jonas, dass ich um 21 Uhr komme.", "Er kommt um 21 Uhr.", "Von welchem Nachbarn sprechen wir?", "Jonas hier, wer ist da?"),
        ("en", "به خواهرم بگو ساعت ۵ می‌روم.", "ساعت پنج می‌رود.", "با ماشین می‌آید؟", "الو، بفرمایید؟"),
        ("zh-TW", "跟媽媽說我晚點到。", "他會晚點到。", "他要吃飯嗎？", "喂，哪位？"),
        ("ja", "母に遅れると伝えて。", "少し遅れるそうです。", "何時になりますか？", "もしもし、どちら様？"),
        ("es", "Dile a Ana que llego tarde.", "Llega tarde.", "¿A qué hora llega?", "Hola, ¿quién es?"),
    ] {
        let request = |told: Value| json!([{"what": "x", "answer": "open", "told": told}]);
        let base = Call { task, only_asks: true, lang, ..Default::default() };
        // Never said.
        let lines = format!("對方：{hello}\n接聽：What can I pass on?\n對方：{back}");
        let r = Call { lines: &lines, ..base.clone() }.read(json!({"outcome": "done", "summary": "SENT", "details": "SENT", "confirmed": {"line": 3, "quote": back}, "requests": request(Value::Null)}));
        assert!(r.outcome == "not_done" && !format!("{}{}", r.summary, r.details).contains("SENT") && r.summary.contains(task.trim_end_matches(['.', '。'])), "{lang}: {r:?}");
        // Said, and not a word from them since.
        let lines = format!("對方：{hello}\n接聽：{tell}");
        let told = json!({"line": 2, "quote": tell});
        let r = Call { lines: &lines, ..base.clone() }.read(json!({"outcome": "done", "summary": "SENT", "confirmed": {"line": 1, "quote": hello}, "requests": request(told.clone())}));
        assert!(r.outcome == "need_owner" && r.reason_code == "missing_evidence" && r.summary.starts_with("<not_confirmed>"), "{lang}: {r:?}");
        // Heard, with something left to answer.
        let lines = format!("對方：{hello}\n接聽：{tell}\n對方：{back}");
        let r = Call { lines: &lines, open: owned(&[back]), ..base.clone() }.read(json!({"outcome": "not_done", "summary": "FAILED", "details": "FAILED", "unanswered": [back], "requests": request(told)}));
        assert!(r.outcome == "need_owner" && r.reason_code == "owner_unanswered" && r.summary.starts_with("<partial>") && !r.details.contains("FAILED") && r.unanswered_by_owner == [back], "{lang}: {r:?}");
    }
}

/// delivery-ja-01, nan-01: the last price was never answered, and the AI asked them to wait
/// with it: not ordered, whatever else the owner had said on the call.
#[test]
fn an_order_the_ai_held_back_is_not_placed() {
    for (lang, money, offer, hold, card, said) in [
        ("ja", "JPY", "代金は9200円です。現金で承りました。", "確認が取れるまで調理や発送はお控えください。", "先方の提案：上にぎり · JPY 9200", "わさび抜きが1人前、現金で払います"),
        ("zh-TW", "TWD", "加湯總共 930 元，記錄起來了。", "這筆還沒最後確認，等確認後才算數。", "對方提議：加購一碗湯 · TWD 930.00", "好，付現金"),
        ("en", "USD", "It is 93 dollars, order is placed.", "Please do not make it before it is confirmed.", "They offer: soup · USD 93.00", "cash please"),
        ("es", "", "Son 93 euros, queda anotado.", "Aún falta confirmarlo, no lo preparen.", "Ofrecen: sopa · EUR 93.00", "en efectivo"),
        ("de", "", "Das macht 93 Euro, ist eingetragen.", "Bitte noch nicht zubereiten, es ist nicht bestätigt.", "Angebot: Suppe · EUR 93.00", "bar bezahlen"),
    ] {
        let lines = format!("接聽：?\n對方：{offer}\n接聽：{hold}");
        let call = Call { task: "4 x sushi", lang, money, lines: &lines, said: owned(&[said]), answered: vec![format!("?\n{said}")], open: owned(&[card]), ..Default::default() };
        let reply = json!({"outcome": "done", "summary": "ORDERED {amount}", "details": "ORDERED", "confirmed": {"line": 2, "quote": offer}, "accepted": true, "held_back": {"line": 3, "quote": hold},
            "quotes": [{"line": 2, "quote": offer, "total": numbers(offer), "currency": if money.is_empty() { "EUR" } else { money }}]});
        let r = call.read(reply.clone());
        assert!(r.outcome == "need_owner" && r.summary.starts_with("<not_confirmed>") && !format!("{}{}", r.summary, r.details).contains("ORDERED"), "{lang}: {r:?}");
        // A yes that never reached them leaves it at that; one they heard is an order.
        let r = Call { approved: true, unheard: true, open: vec![], ..call.clone() }.read(reply.clone());
        assert_eq!(r.outcome, "need_owner", "{lang}: {r:?}");
        let r = Call { approved: true, open: vec![], ..call }.read(reply);
        assert_eq!(r.outcome, "done", "{lang}: {r:?}");
    }
}

/// They had booked it and hung up; the owner's yes came seconds later. The model still
/// calls it open, the program does not. Where they wait for that yes it is.
#[test]
fn a_yes_after_they_had_booked_it_is_a_booking() {
    for (lang, said, wait) in [
        ("zh-TW", "好，明天三點，已經幫您登記好了，再見。", "你先確認好再通知我。"),
        ("en", "Tomorrow at three, your booking is confirmed. Bye.", "Let me know first."),
        ("ja", "明日の3時でご予約承りました。失礼します。", "先に確認してください。"),
        ("ko", "내일 세 시로 예약해 드렸습니다. 안녕히 계세요.", "먼저 확인해 주세요."),
        ("es", "Mañana a las tres, su cita queda confirmada. Adiós.", "Primero confírmeme."),
        ("de", "Morgen um drei, ich habe Sie eingetragen. Tschüss.", "Sagen Sie mir erst Bescheid."),
    ] {
        let lines = format!("接聽：?\n對方：{said}");
        let call = Call { task: "haircut", lang, lines: &lines, approved: true, unheard: true, ..Default::default() };
        let reply = json!({"outcome": "need_owner", "reason_code": "missing_evidence", "summary": "WAITING", "confirmed": {"line": 2, "quote": said}, "accepted": true});
        let r = call.read(reply);
        assert!(r.outcome == "done" && r.summary.starts_with("<done>") && !r.summary.contains("WAITING"), "{lang}: {r:?}");
        let lines = format!("接聽：?\n對方：{said}\n對方：{wait}");
        let r = Call { lines: &lines, ..call }.read(json!({"outcome": "done", "summary": "OK", "confirmed": {"line": 2, "quote": said}, "accepted": true, "waits_for_us": {"line": 3, "quote": wait}}));
        assert_eq!(r.outcome, "need_owner", "{lang}: {r:?}");
    }
}

/// hotel-es-01: the day, the nights and the room were never said on the call.
/// refund-pt-01, menu-zh-CN-01, visit-fr-01: what they said has to be known is in the result.
#[test]
fn what_was_never_said_and_what_must_be_known_are_told() {
    for (lang, lines, what, unsaid, term, told) in [
        ("es", "接聽：La tarifa flexible, para Juan.\n對方：Perfecto, reservada. Traiga el pasaporte.", "dos noches", "No dejaron claro: dos noches.", "Traiga el pasaporte", "Hay que llevar el pasaporte."),
        ("pt", "接聽：Quero o reembolso.\n對方：Certo, reservado. Mas sem a taxa de serviço.", "duas noites", "Não deixaram claro: duas noites.", "sem a taxa de serviço", "O reembolso não inclui a taxa de serviço."),
        ("zh-TW", "接聽：要訂房。\n對方：好，訂好了。要帶身分證。", "住兩晚", "對方沒說清楚：住兩晚。", "要帶身分證", "入住要帶身分證。"),
        ("fr", "接聽：C'est pour Marie.\n對方：C'est noté. Apportez une photo.", "deux nuits", "Ils n'ont pas précisé : deux nuits.", "Apportez une photo", "Il faut apporter une photo."),
        ("en", "接聽：It is for Sam.\n對方：Done, booked. No refunds.", "two nights", "They did not make clear: two nights.", "No refunds", "There are no refunds."),
    ] {
        let confirmed = lines.rsplit('：').next().unwrap().split(['.', '。', ',', '，']).next().unwrap();
        let reply = json!({"outcome": "done", "summary": "OK.", "details": "OK.", "confirmed": {"line": 2, "quote": confirmed}, "accepted": true,
            "essentials": [{"what": what, "line": null, "quote": null}, {"what": "x", "line": 1, "quote": "x"}], "terms": [{"line": 2, "quote": term, "what": told}]});
        let r = Call { task: "?", lang, lines, said: owned(&["ok"]), ..Default::default() }.read(reply.clone());
        assert!(r.outcome == "need_owner" && r.reason_code == "missing_evidence" && r.summary.ends_with(unsaid), "{lang}: {r:?}");
        assert!(r.details.contains(told), "{lang}: {r:?}");
        // It is there already: once is enough. Words that are not theirs are left out.
        let mut again = reply;
        again["details"] = json!(told);
        again["terms"][0]["quote"] = json!("never said");
        let r = Call { task: "?", lang, lines, ..Default::default() }.read(again);
        assert_eq!(r.details, told, "{lang}");
    }
}

/// menu-zh-TW-02: the recording said the times twice and the result had it not asked.
#[test]
fn what_a_recording_said_is_in_the_result() {
    for (lang, said, all) in [
        ("zh-TW", "您好，國道路線請按 1。首班車為早上六點，之後每三十分鐘一班。", "六點"),
        ("en", "Press 1 for routes. The first bus is at 6, then every 30 minutes.", "every 30"),
        ("ja", "路線は1を押してください。始発は6時、その後30分ごとです。", "30分ごと"),
        ("es", "Pulse 1 para rutas. El primer autobús sale a las 6 y luego cada 30 minutos.", "cada 30"),
        ("de", "Drücken Sie die 1. Der erste Bus fährt um 6, dann alle 30 Minuten.", "alle 30"),
    ] {
        let lines = format!("對方：{said}\n對方：{said}\n對方：...");
        let r = Call { task: "?", only_asks: true, lang, lines: &lines, ..Default::default() }.read(json!({"outcome": "not_done", "summary": "OK", "details": ""}));
        assert!(r.outcome == "not_done" && r.details.contains(all), "{lang}: {r:?}");
    }
}

/// hotel-zh-TW-02, delivery-en-03: they said they keep nothing. hotel-ko-01: they said it is
/// booked. Neither "may already be registered".
#[test]
fn may_be_registered_is_not_said_beside_what_they_said() {
    let line = locale::words(locale::notify_lang()).er_quote_left.clone();
    for (said, quote) in [("我們不接受口頭保留喔，確定再來電。", "不接受口頭保留"), ("Give me a call back when you know.", "Give me a call back"), ("Rappelez-moi, je ne garde rien.", "je ne garde rien"), ("Me liga de volta, não reservo assim.", "não reservo assim"), ("保留はできませんので、またお電話ください。", "保留はできません")] {
        let lines = format!("接聽：?\n對方：{said}");
        let v = Call { task: "?", lang: "zh-TW", lines: &lines, ..Default::default() }.verified(json!({"outcome": "need_owner", "summary": "等你決定", "not_placed": {"line": 2, "quote": quote}}));
        assert!(v.effects.not_placed && !v.effects.they_hold, "{said}");
        let mut r = v.outcome.clone();
        note_quote_left(&mut r, v.effects.they_hold, v.effects.not_placed);
        assert_eq!(r.summary, v.outcome.summary, "{said}");
    }
    for said in ["네, 예약해 드렸습니다.", "好，已經幫您登記好了。", "Your booking is confirmed.", "ご予約を承りました。", "Su cita queda confirmada."] {
        let lines = format!("接聽：?\n對方：{said}");
        let v = Call { task: "?", lang: "zh-TW", lines: &lines, approved: true, ..Default::default() }.verified(json!({"outcome": "done", "summary": "訂好了", "confirmed": {"line": 2, "quote": said}, "accepted": true}));
        assert!(v.effects.they_hold, "{said}");
        let mut r = v.outcome;
        note_quote_left(&mut r, true, false);
        assert!(r.outcome == "need_owner" && !r.summary.contains(&line) && r.summary.contains(universal::not_agreed_yet(locale::notify_lang())), "{said}: {r:?}");
    }
}

/// A greeting or a complaint the program had kept as a question goes when the result's read
/// says it is none; one the AI had sent the owner itself stays.
#[test]
fn a_complaint_is_no_question_for_the_owner() {
    let root = std::env::temp_dir().join(format!("bageo-no-question-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&root).unwrap();
    let store = ErrandStore::open(root.join("errands.json"), SimBook::in_memory());
    let q = |id: &str, text: &str| Question { id: id.into(), text: text.into(), answered_by: Some("absent".into()), ..Default::default() };
    let said = ["你到底要不要講？", "Precisando?", "Hello, are you there?", "Domani siamo aperti?", "تسمعني؟"];
    for (i, text) in said.iter().enumerate() {
        let id = format!("e{i}");
        store.insert(Errand { id: id.clone(), questions: vec![q("q1", text), q("left1", text), q("left2", "Which floor?")], ..Default::default() });
        drop_no_questions(&store, &id, &owned(&[text]));
        let left: Vec<String> = store.get(&id).unwrap().questions.into_iter().map(|q| q.id).collect();
        assert_eq!(left, ["q1", "left2"], "{text}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The one request says where the other side's days count from, what is asked for only of an
/// errand that books, and what a message is.
#[test]
fn the_results_request_says_what_the_program_checks() {
    let told = Call::default().place().told();
    assert!(told.contains("2026-12-31 03:00 (Thursday)") && told.contains("tomorrow Friday 2027-01-01") && told.contains("the day after tomorrow Saturday 2027-01-02"), "{told}");
    let p = universal::result_prompt("English", "now");
    for key in ["\"refused\"", "\"held_back\"", "\"not_placed\"", "\"terms\"", "\"no_question\"", "\"waits_for_us\""] {
        assert!(p.contains(key), "{key}");
    }
    let mut b = universal::UniversalBrief { revision: 1, task: "x".into(), ..Default::default() };
    assert!(universal::result_input(&b, "對方：x", &[], &[]).contains("\"essentials\""));
    b.only_asks = true;
    let input = universal::result_input(&b, "對方：x", &[], &[]);
    assert!(!input.contains("\"essentials\"") && input.contains("\"told\""), "{input}");
}
