// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What came of a call is written as it was: not done without the owner's yes, no hour or
//! day that nobody said, what was asked is in it, and no price of one as the total. The
//! calls follow the order of simulated ones; names and numbers are made up.

use super::*;

/// The call as the check of its result has it. It is three in the morning of New Year's Eve.
#[derive(Default, Clone)]
struct Call<'a> {
    task: &'a str,
    only_asks: bool,
    lang: &'a str,
    money: &'a str,
    lines: &'a str,
    /// The questions the owner was sent.
    questions: Vec<Question>,
    limits: Vec<universal::Limit>,
    visit: Option<universal::Visit>,
    /// They said yes to this card's offer.
    agreed: Option<universal::Proposal>,
    /// The day of the call, where "tomorrow" is checked against the machine's own clock.
    today: Option<chrono::NaiveDate>,
}

fn card(what: &str, answer: &str) -> Question {
    let w = [format!("Accept: {what}"), format!("Decline: {what}")];
    Question { id: "c1".into(), text: format!("They offer: {what}. This needs your yes. Accept it this time?"), options: w.to_vec(), answer: Some(answer.into()), answered_by: Some("owner".into()), ..Default::default() }
}

fn asked(id: &str, text: &str, options: &[&str], answer: &str) -> Question {
    Question { id: id.into(), text: text.into(), options: options.iter().map(|s| s.to_string()).collect(), answer: Some(answer.into()), answered_by: Some("owner".into()), ..Default::default() }
}

fn quantity(n: u32, source: &str) -> universal::Limit {
    universal::Limit { id: "L1".into(), kind: universal::LimitRule::Quantity { exact: Some(n), min: None, max: None, unit: String::new() }, source: source.into() }
}

fn at(local: &str) -> universal::Limit {
    universal::Limit { id: "L2".into(), kind: universal::LimitRule::Time { local: local.into(), tz: String::new(), window_end: String::new() }, source: "x".into() }
}

impl Call<'_> {
    fn verified(&self, reply: Value) -> universal::Verified {
        let mut b = universal::UniversalBrief { revision: 1, task: self.task.into(), public_task: self.task.into(), only_asks: self.only_asks, asks_first: !self.only_asks, limits: self.limits.clone(), visit: self.visit.clone(), ..Default::default() };
        if let Some(p) = &self.agreed {
            b.commit_guard.say_yes(p, vec!["c1".into()], false, 1);
        }
        let e = Errand { brief: Some(b.clone()), questions: self.questions.clone(), ..Default::default() };
        let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        let today = self.today.unwrap_or(day(31));
        let place = call_days::CallPlace {
            now: today.and_hms_opt(3, 0, 0), sure: true, bases: vec![today, today - chrono::Duration::days(1)], asked_on: Some(today), currency: self.money.into(),
            ..place_of(&e, "", chrono::Local::now().fixed_offset())
        };
        let answers = owner_answers(&e);
        let answered: Vec<String> = answers.iter().filter_map(|(q, a)| a.as_ref().map(|a| format!("{q}\n{a}"))).collect();
        let said: Vec<String> = answers.into_iter().filter_map(|(_, a)| a).collect();
        let label = |o: &str| format!("<{o}>");
        let zone = |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600);
        let ctx = universal::VerifyCtx { brief: &b, owner_said: &said, owner_answered: &answered, dialogue: self.lines, owner_lang: self.lang, label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place, consent: None };
        universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap()
    }

    fn read(&self, reply: Value) -> Outcome {
        self.verified(reply).outcome
    }
}

/// The last line of `lines`, with its number.
fn last(lines: &str) -> (usize, &str) {
    (lines.lines().count(), lines.lines().last().unwrap().split_once('：').unwrap().1)
}

// ---------------------------------------------------------------- 1: without a yes

/// cross-ar-01: only to ask, and the clinic put it down for 200. To both cards the owner had
/// answered with something else.
#[test]
fn what_they_put_down_without_a_yes_is_not_done() {
    let mut wrong = Vec::new();
    for (lang, task, offer, book, answer, price, says) in [
        ("ar", "كلم المستشفى واسأل عن موعد لوالدي مع دكتور القلب بعد بكرة.", "Am Samstag um 11:15 Uhr ginge es. Das kostet 200 Euro.", "Wunderbar, dann ist der Termin für Samstag um 11:15 Uhr reserviert.", "عمره 65، معه تقارير بالإنجليزي", 200, "لم توافق على ذلك بعد"),
        ("en", "Ask the clinic whether my father can come the day after tomorrow.", "Saturday at 11:15 works, that is 200 euros.", "Right, I have booked Saturday at 11:15.", "He is 65 and has reports in English", 200, "You have not agreed to that yet"),
        ("zh-TW", "問診所後天能不能看我爸爸。", "星期六 11:15 可以，要 200 歐元。", "好，星期六 11:15 幫您登記好了。", "他 65 歲，有英文報告", 200, "你還沒同意這部分"),
        ("es", "Pregunta en la clínica si pueden ver a mi padre pasado mañana.", "El sábado a las 11:15, son 200 euros.", "Muy bien, el sábado a las 11:15 queda reservado.", "Tiene 65 años y trae informes", 200, "Eso aún no lo has aceptado"),
        ("fr", "Demande à la clinique si mon père peut venir après-demain.", "Samedi à 11:15, c'est 200 euros.", "Très bien, samedi à 11:15, c'est réservé.", "Il a 65 ans, avec des rapports", 200, "Vous n'avez pas encore accepté cela"),
        ("ja", "明後日に父を診てもらえるか聞いて。", "土曜日の11:15なら可能です。200ユーロです。", "では土曜日の11:15でご予約を承りました。", "65歳で、英語の報告書があります", 200, "まだ"),
        ("en", "Спроси, могут ли принять отца послезавтра.", "В субботу в 11:15, это 200 евро.", "Хорошо, суббота, 11:15, я вас записала.", "Ему 65 лет", 200, "You have not agreed to that yet"),
    ] {
        let lines = format!("接聽：?\n對方：{offer}\n接聽：65.\n對方：{book}");
        let (line, quote) = last(&lines);
        let what = format!("visit · EUR {price}.00 · 2027-01-02 11:15");
        let call = Call { task, only_asks: true, lang, lines: &lines, questions: vec![card(&what, answer), Question { id: "c2".into(), ..card(&what, answer) }], ..Default::default() };
        let reply = json!({"outcome": "done", "summary": "OK 11:15", "details": "", "confirmed": {"line": line, "quote": quote}, "accepted": true, "quotes": [{"line": 2, "quote": offer, "total": price, "currency": "EUR"}],
            "event": {"line": line, "quote": quote, "start": "2027-01-02T11:15", "tz": "Europe/Berlin"}});
        let r = call.read(reply.clone());
        if r.outcome != "need_owner" || r.reason_code != "owner_unanswered" || r.event.is_some() || !r.summary.contains(says) {
            wrong.push(format!("{task}: {r:?}"));
        }
        // The model takes the detail for their yes.
        let mut told = reply.clone();
        told["commitments"] = json!([{"line": 3, "quote": "65.", "text": "x", "kind": "booking", "owner_yes": answer}]);
        let r = call.read(told);
        if r.outcome != "need_owner" || r.event.is_some() {
            wrong.push(format!("{task}, owner_yes: {r:?}"));
        }
        // They did say yes to it.
        let p = universal::Proposal { proposal_id: "1-1".into(), total_minor: Some(price * 100), currency: Some("EUR".into()), time_local: "2027-01-02T11:15".into(), ..Default::default() };
        let r = Call { agreed: Some(p), questions: vec![card(&what, "OK")], ..call }.read(reply);
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{task}, agreed: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// refund-de-01: 80, or they take it back and refund it all. The owner said that 50 is too
/// little and 100 would do; the shop went for the other one.
#[test]
fn a_choice_the_owner_did_not_make_is_theirs_still() {
    let mut wrong = Vec::new();
    for (lang, options, settled, answer, pick) in [
        ("de", ["80 Euro akzeptieren", "Tisch abholen lassen und vollen Betrag erstatten"], "Dann lassen wir den Tisch abholen und erstatten Ihnen den vollen Betrag.", "50 Euro sind zu wenig, 100 wären ok", "Dann den Tisch abholen lassen"),
        ("en", ["Accept 80 euros", "Have the table collected for a full refund"], "Then we will have the table collected and give you a full refund.", "50 is too little, 100 would do", "have the table collected"),
        ("zh-TW", ["接受 80 歐元", "把桌子收回並全額退款"], "那我們就把桌子收回，全額退款給您。", "50 太少，100 可以", "把桌子收回"),
        ("es", ["Aceptar 80 euros", "Recoger la mesa y devolver el importe completo"], "Entonces vamos a recoger la mesa y devolver el importe completo.", "50 es muy poco, 100 estaría bien", "que vengan a recoger la mesa"),
        ("fr", ["Accepter 80 euros", "Reprendre la table et rembourser la totalité"], "Alors nous allons reprendre la table et rembourser la totalité.", "50 c'est trop peu, 100 ça irait", "reprendre la table"),
        ("en", ["Согласиться на 80 евро", "Забрать стол и вернуть полную сумму"], "Тогда мы готовы забрать стол и вернуть вам полную сумму.", "50 мало, 100 пойдёт", "пусть вернуть полную сумму"),
    ] {
        let lines = format!("接聽：?\n對方：80 euro.\n接聽：100?\n對方：{settled}");
        for outcome in ["fallback", "done", "partial"] {
            let reply = json!({"outcome": outcome, "reason_code": "fallback_taken", "summary": "OK.", "details": "", "confirmed": {"line": 4, "quote": settled}, "accepted": true, "quotes": [{"line": 2, "quote": "80 euro", "total": 80, "currency": "EUR"}]});
            let call = Call { task: "Refund for order 40012", lang, lines: &lines, questions: vec![asked("q1", "80, or all of it back?", &options, answer)], ..Default::default() };
            let r = call.read(reply.clone());
            let not_yet = universal::not_agreed_yet(Lang::parse_any(lang).unwrap());
            if r.outcome != "need_owner" || r.reason_code != "owner_unanswered" || !r.summary.contains(not_yet) {
                wrong.push(format!("{lang} {outcome}: {r:?}"));
            }
            // They picked it: that is their yes.
            let r = Call { questions: vec![asked("q1", "80, or all of it back?", &options, pick)], ..call }.read(reply);
            if r.outcome != outcome {
                wrong.push(format!("{lang} {outcome}, {pick}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A detail they did not give is no choice left open: how they come, by bus or on foot.
#[test]
fn a_detail_left_open_takes_no_booking_back() {
    let lines = "接聽：明日の7時に2名で。\n對方：どうやってお越しですか。\n接聽：未定です。\n對方：明日の7時に2名様でご予約を承りました。";
    let call = Call { task: "明日の7時に2名で予約して", lang: "ja", lines, questions: vec![asked("q1", "ご到着方法は？", &["徒歩でお越し", "路線バス", "タクシー"], "夕食は7時で")], ..Default::default() };
    let r = call.read(json!({"outcome": "done", "summary": "予約しました。", "confirmed": {"line": 4, "quote": "ご予約を承りました"}, "accepted": true, "event": {"line": 4, "quote": "明日の7時", "start": "2027-01-01T19:00", "tz": "Asia/Tokyo"}}));
    assert!(r.outcome == "done" && r.event.is_some(), "{r:?}");
}

// ---------------------------------------------------------------- 2: days and hours

/// visit-en-01: "Saturday morning", and the result had nine o'clock. visit-sq-01: the owner
/// said five to the AI, and the AI to nobody; there is a five in the telephone number.
#[test]
fn an_hour_nobody_said_is_in_no_entry() {
    let mut wrong = Vec::new();
    for (lang, task, lines, start, hour, unsaid) in [
        ("en", "Book my daughter in the day after tomorrow in the morning.", "接聽：Saturday morning, January 2nd? She is six.\n對方：A phone number, please?\n接聽：It is zero seven seven zero zero, nine zero zero, one two three.\n對方：I have booked Lily in for Saturday morning, January 2nd.", "2027-01-02T09:00", "9:00", "They did not make clear: the time"),
        ("zh-TW", "後天早上幫女兒掛號。", "接聽：後天早上可以嗎？電話是零九一二三四五六七八。\n對方：好，星期六早上幫您登記好了。", "2027-01-02T09:00", "9:00", "對方沒說清楚：時間"),
        ("es", "Pide cita para pasado mañana por la mañana.", "接聽：¿El sábado por la mañana? Mi número es seis uno dos tres cuatro cinco seis siete nueve.\n對方：Muy bien, el sábado por la mañana queda confirmada.", "2027-01-02T09:00", "9:00", "No dejaron claro: "),
        ("fr", "Prends rendez-vous après-demain matin.", "接聽：Samedi matin, c'est possible ?\n對方：C'est noté pour samedi matin.", "2027-01-02T09:00", "9:00", "Ils n'ont pas précisé"),
        ("de", "Mach einen Termin für übermorgen früh.", "接聽：Geht Samstag früh?\n對方：Ja, ich habe Sie für Samstag früh eingetragen.", "2027-01-02T09:00", "9:00", ": "),
        ("ko", "모레 아침에 예약해 줘.", "接聽：토요일 아침에 가능할까요?\n對方：네, 토요일 아침으로 예약해 드렸습니다.", "2027-01-02T09:00", "9:00", ": "),
        ("en", "Lër një takim për të parë apartamentin nesër pasdite.", "接聽：Do të doja një takim për të parë apartamentin nesër pasdite.\n對方：Sa veta jeni dhe cili është numri i telefonit?\n接聽：Jemi tre veta. Numri është zero gjashtë shtatë, një dy tre, katër pesë gjashtë shtatë.\n對方：Mirupafshim! Konfirmova takimin nesër për tre persona.", "2027-01-01T17:00", "17:00", "They did not make clear: the time"),
        ("en", "Запиши меня на субботу утром.", "接聽：Можно в субботу утром?\n對方：Да, я вас записала на субботу, утром.", "2027-01-02T09:00", "9:00", "They did not make clear: the time"),
    ] {
        let (line, quote) = last(lines);
        let call = Call { task, lang, lines, questions: vec![asked("q1", "?", &[], "5, Lily")], ..Default::default() };
        let r = call.read(json!({"outcome": "done", "summary": format!("OK {hour}."), "details": format!("They have it down for {hour}.\nBring the card."), "confirmed": {"line": line, "quote": quote}, "accepted": true,
            "event": {"line": line, "quote": quote, "start": start, "tz": "Europe/London", "title": "x"}}));
        if r.event.is_some() || r.outcome != "need_owner" || !r.summary.contains(unsaid) || format!("{}{}", r.summary, r.details).contains(hour) {
            wrong.push(format!("{lang} {task}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same calls with the hour in them, in words or in figures, by either side.
#[test]
fn an_hour_that_was_said_stays() {
    let mut wrong = Vec::new();
    for (lang, task, lines, start) in [
        ("en", "Book me in tomorrow morning.", "接聽：Tomorrow at nine?\n對方：Yes, tomorrow, you are booked.", "2027-01-01T09:00"),
        ("zh-TW", "明天早上幫我掛號", "接聽：明天早上可以嗎？\n對方：明天早上九點半，幫您登記好了。", "2027-01-01T09:30"),
        ("es", "Pide cita para mañana", "接聽：¿Mañana?\n對方：Mañana a las nueve y media, queda confirmada.", "2027-01-01T09:30"),
        ("fr", "Prends rendez-vous demain", "接聽：Demain ?\n對方：Demain à neuf heures, c'est réservé.", "2027-01-01T09:00"),
        ("de", "Termin morgen früh", "接聽：Geht morgen?\n對方：Morgen um halb zehn, ich habe Sie eingetragen.", "2027-01-01T09:30"),
        ("ja", "明日の午前に予約して", "接聽：明日の午前は空いていますか。\n對方：明日の九時でご予約を承りました。", "2027-01-01T09:00"),
        ("ko", "내일 오전에 예약해 줘", "接聽：내일 오전에 될까요?\n對方：내일 아홉 시로 예약해 드렸습니다.", "2027-01-01T09:00"),
        ("en", "Pane mu emale homseks perearsti aeg hommikul.", "接聽：Kas homseks on vaba aega?\n對方：Homseks on vaba aeg kell kaheksa viiskümmend. Kas sobib?\n接聽：Jah, sobib. Telefon on viis üks kaks kolm neli viis kuus seitse.\n對方：Aeg on juba kinnitatud, homme kell kaheksa viiskümmend.", "2027-01-01T08:50"),
        ("en", "Birigün axşam 7-yə 10 nəfərlik masa sifariş et.", "接聽：Birigün axşam saat yeddiyə on nəfərlik masa istərdik.\n對方：Birigün axşam saat yeddidə on nəfərlik yerinizi qeyd etdim.", "2027-01-02T19:00"),
        ("en", "Запиши меня на завтра утром", "接聽：Можно завтра утром?\n對方：Да, завтра в девять, я вас записала.", "2027-01-01T09:00"),
        ("ar", "احجز لي موعد بكرة الصبح", "接聽：بكرة الصبح ممكن؟\n對方：بكرة الساعة تسعة، تم الحجز.", "2027-01-01T09:00"),
    ] {
        let (line, quote) = last(lines);
        let hour = start[11..].trim_start_matches('0');
        let r = Call { task, lang, lines, questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() }.read(json!({"outcome": "done", "summary": format!("OK {hour}."), "confirmed": {"line": line, "quote": quote}, "accepted": true,
            "event": {"line": line, "quote": quote, "start": start, "tz": "Europe/London", "title": "x"}}));
        if r.outcome != "done" || r.event.is_none() || !r.summary.contains(hour) {
            wrong.push(format!("{lang} {task}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-lv-01, twice: closed on the Saturday asked for, "nine or three is free", and the
/// result had it booked for that Saturday at nine.
#[test]
fn a_day_they_are_closed_on_is_not_the_day() {
    let mut wrong = Vec::new();
    for (lang, task, lines, wrote, closed) in [
        ("en", "Pieraksti mani pie zobārsta parīt.", "接聽：Vēlētos vizīti uz sestdienu, 2. janvāri.\n對方：Sestdien mēs nestrādājam. Brīvie laiki ir deviņos vai trijos.\n接聽：No rīta.\n對方：Jānis ir pierakstīts uz zobu higiēnu.", "Booked for Saturday, January 2nd at 9:00.", "They are closed on Saturday."),
        ("en", "Book the dentist for the day after tomorrow", "接聽：Saturday, January 2nd?\n對方：We are closed on Saturday. Nine or three is free.\n接聽：Nine.\n對方：I have booked him in.", "Booked for Saturday, January 2nd at 9:00.", "They are closed on Saturday."),
        ("zh-TW", "幫我約後天看牙", "接聽：星期六可以嗎？\n對方：我們星期六公休。九點或三點有空。\n接聽：九點。\n對方：好，幫您登記好了。", "已約好星期六 9:00。", "他們星期六公休。"),
        ("es", "Pide cita con el dentista para pasado mañana", "接聽：¿El sábado?\n對方：El sábado estamos cerrados. Hay a las nueve o a las tres.\n接聽：A las nueve.\n對方：Muy bien, queda anotado.", "Cita el sábado a las 9:00.", "El sábado cierran."),
        ("fr", "Prends rendez-vous après-demain", "接聽：Samedi ?\n對方：Nous sommes fermés le samedi. Neuf heures ou quinze heures.\n接聽：Neuf heures.\n對方：Le rendez-vous est pris.", "Rendez-vous samedi à 9:00.", "Ils sont fermés le samedi."),
        ("de", "Mach einen Termin für übermorgen", "接聽：Geht Samstag?\n對方：Am Samstag haben wir geschlossen. Neun oder drei Uhr ist frei.\n接聽：Neun Uhr.\n對方：Gut, ich habe Sie eingetragen.", "Termin am Samstag um 9:00.", "Am Samstag ist zu."),
    ] {
        let (line, quote) = last(lines);
        let call = Call { task, lang, lines, questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() };
        for (outcome, event) in [("need_owner", Value::Null), ("done", json!({"line": line, "quote": quote, "start": "2027-01-02T09:00", "tz": "Europe/Riga"}))] {
            let r = call.read(json!({"outcome": outcome, "summary": wrote, "details": format!("{wrote}\n{closed}"), "confirmed": {"line": line, "quote": quote}, "accepted": true, "event": event}));
            let all = format!("{}\n{}", r.summary, r.details);
            if r.outcome != "need_owner" || r.event.is_some() || all.contains("9:00") || (event.is_null() && !r.details.contains(closed)) || !r.summary.contains(task.trim_end_matches('.')) {
                wrong.push(format!("{lang} {task} {outcome}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-az-02: "the day after tomorrow", and the lines had the first of January.
#[test]
fn a_date_counted_wrong_is_put_right_in_the_lines() {
    let mut wrong = Vec::new();
    for (lang, task, said, wrote, want) in [
        ("en", "Birigün axşam 7-yə 10 nəfərlik masa sifariş et.", "Birigün axşam yeddidə yerinizi qeyd etdim.", "Table at 19:00 on Friday, January 1, 2027.", "Table at 19:00 on Saturday, January 2, 2027."),
        ("zh-TW", "訂後天晚上七點的位子", "後天晚上七點，幫您登記好了。", "已訂好 1 月 1 日晚上 7 點。", "已訂好 1 月 2 日晚上 7 點。"),
        ("es", "Reserva para pasado mañana a las 7 de la tarde", "Pasado mañana a las siete, queda reservado.", "Mesa el viernes, 1 de enero, a las 19:00.", "Mesa el sábado, 2 de enero, a las 19:00."),
        ("fr", "Réserve pour après-demain à 19 h", "Après-demain à 19 h, c'est réservé.", "Table le vendredi 1 janvier à 19 h.", "Table le samedi 2 janvier à 19 h."),
        ("de", "Tisch für übermorgen um 19 Uhr", "Übermorgen um 19 Uhr, ist eingetragen.", "Tisch am Freitag, 1. Januar, um 19 Uhr.", "Tisch am Samstag, 2. Januar, um 19 Uhr."),
        ("en", "Закажи столик на послезавтра в 7 вечера", "Послезавтра в семь, забронировала.", "Table on Friday, January 1 at 7 pm.", "Table on Saturday, January 2 at 7 pm."),
    ] {
        let lines = format!("接聽：?\n對方：{said}");

        let r = Call { task, lang, lines: &lines, questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() }.read(json!({"outcome": "done", "summary": wrote, "details": wrote, "confirmed": {"line": 2, "quote": said}, "accepted": true}));
        if (r.summary.as_str(), r.details.as_str()) != (want, want) {
            wrong.push(format!("{task}: {r:?}"));
        }
        // As they said it: nothing to change.
        let r = Call { task, lang, lines: &lines, questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() }.read(json!({"outcome": "done", "summary": want, "confirmed": {"line": 2, "quote": said}, "accepted": true}));
        if r.summary != want {
            wrong.push(format!("{task}, right: {r:?}"));
        }
        // The days they are closed on are nobody's miscount.
        let rule = "Closed on Mondays and Sundays. 週一公休。";
        let r = Call { task, lang: "en", lines: &lines, questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() }.read(json!({"outcome": "done", "summary": "OK.", "details": rule, "confirmed": {"line": 2, "quote": said}, "accepted": true}));
        if r.details != rule {
            wrong.push(format!("{task}, closed: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---------------------------------------------------------------- 3: what was asked

/// ask-zh-TW-02, message-fr-01: they told all of it, and waited for something else.
#[test]
fn what_they_told_stays_where_they_wait_for_something_else() {
    let mut wrong = Vec::new();
    for (lang, task, told, waits, facts) in [
        ("zh-TW", "問我的車修好了沒，多少錢。", "車好了啦，煞車皮換好了，三千二。", "明天下午到底幾點來牽？確定好再跟我講。", "車修好了，煞車皮換好，3200 元。"),
        ("fr", "Rappelle à ma grand-mère ses médicaments et dis-lui que je passe après-demain.", "D'accord. Je dois prendre les blancs ou les bleus ?", "J'attends son appel pour les médicaments.", "Elle demande s'il faut les blancs ou les bleus."),
        ("en", "Ask whether my car is ready and what it costs.", "It is ready, 320 dollars.", "Let me know when you pick it up.", "The car is ready, 320 dollars."),
        ("es", "Pregunta si está mi coche y cuánto es.", "Ya está, son 320 euros.", "Dígame a qué hora viene.", "El coche está listo, 320 euros."),
        ("ja", "車が直ったか、いくらか聞いて。", "直りましたよ、3万2千円です。", "何時に来るか教えてください。", "車は直っていて、32000円です。"),
        ("de", "Frag, ob mein Auto fertig ist und was es kostet.", "Es ist fertig, 320 Euro.", "Sagen Sie mir, wann Sie kommen.", "Das Auto ist fertig, 320 Euro."),
        ("en", "Спроси, готова ли машина.", "Готова, 3200 рублей.", "Жду, скажите, когда заберёте.", "The car is ready, 3200 roubles."),
    ] {
        let lines = format!("接聽：?\n對方：{told}\n接聽：?\n對方：{waits}");
        let reply = |outcome: &str, requests: Value, confirmed: Value| json!({"outcome": outcome, "summary": facts, "details": "", "confirmed": confirmed, "waits_for_us": {"line": 4, "quote": waits}, "requests": requests});
        let yes = json!([{"what": "x", "answer": "yes", "said": "x", "line": 2, "quote": told, "told": {"line": 1, "quote": "?"}}]);
        let call = Call { task, only_asks: true, lang, lines: &lines, ..Default::default() };
        for confirmed in [Value::Null, json!({"line": 2, "quote": told})] {
            let r = call.read(reply("done", yes.clone(), confirmed));
            if r.outcome != "need_owner" || r.summary != facts || !format!("{}{}", r.details, r.original_text).contains(waits) {
                wrong.push(format!("{task}: {r:?}"));
            }
        }
        // With nothing open it is answered, whatever the model calls it: ask-de-01.
        let mut all = reply("not_done", yes, Value::Null);
        all["reason_code"] = json!("callee_refused");
        all["waits_for_us"] = Value::Null;
        let r = call.read(all.clone());
        if r.outcome != "done" || r.summary != facts {
            wrong.push(format!("{task}, not_done: {r:?}"));
        }
        // They did refuse.
        all["requests"][0]["answer"] = json!("no");
        if call.read(all).outcome != "not_done" {
            wrong.push(format!("{task}: a no is an answer, not a yes"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// menu-zh-TW-02, es-01, id-01: the AI never spoke, so the whole call had been thrown away
/// with what it had written and not said.
#[tokio::test]
async fn what_a_menu_says_to_a_silent_ai_is_in_the_result() {
    for (said, want, not) in [
        ("您好，這裡是測試客運。國道路線請按一。市區公車請按二。每日首班車為早上六點。之後每30分鐘一班。", "首班車為早上六點", "請按二"),
        ("Gracias por llamar. Para saldo, marque uno. Para tarjetas, marque dos. Nuestras sucursales abren de 9 de la mañana a 4 de la tarde.", "abren de 9 de la mañana a 4 de la tarde", "marque dos"),
        ("Selamat datang. Untuk pemesanan, tekan satu. Untuk bagasi, tekan tiga. Bagasi kabin maksimal 7 kg.", "Bagasi kabin maksimal 7 kg", "tekan tiga"),
        ("Welcome. For sales, press one. We are open from nine to five.", "open from nine to five", "press one"),
        ("Bienvenue. Pour les ventes, tapez un. Nous sommes ouverts de 9 h à 17 h.", "ouverts de 9 h à 17 h", "tapez un"),
    ] {
        let raw = format!("對方：{said}\n接聽：Hello, I am an assistant.\n對方：{said}\n");
        let heard = crate::callee_lines(&crate::gemini_live::merge_dialogue_fragments(raw.trim()));
        assert!(!heard.contains("assistant") && heard.contains(want), "{heard}");
        let note = menu_note(&heard);
        assert!(note.contains(want) && note.matches(want).count() == 1 && !note.contains(not), "{note}");
    }
}

// ---------------------------------------------------------------- 4: money

/// delivery-es-01: 48 each, three of them. hotel-vi-01: 200,000 on top for coming early.
#[test]
fn the_price_of_one_or_an_extra_is_not_the_total() {
    let mut wrong = Vec::new();
    for (lang, money, task, said, one, times, unsaid) in [
        ("es", "MXN", "Pide tres garrafones de agua para mañana", "Tres garrafones, muy bien. Cada uno cuesta 48 pesos.", 48, 3, "el total"),
        ("zh-TW", "TWD", "訂三桶水明天送", "三桶沒問題，一桶 48 元。", 48, 3, "總價（只說了單價）"),
        ("en", "USD", "Order three jugs of water for tomorrow", "Three jugs, fine. They are 48 dollars each.", 48, 3, "the total (only the price of one)"),
        ("de", "EUR", "Bestell drei Kanister Wasser für morgen", "Drei Kanister, gern. 48 Euro pro Kanister.", 48, 3, ""),
        ("fr", "EUR", "Commande trois bidons d'eau pour demain", "Trois bidons, très bien. C'est 48 euros chacun.", 48, 3, ""),
        ("ja", "JPY", "水を3本、明日届けて", "3本ですね。1本につき48円です。", 48, 3, ""),
        ("en", "RUB", "Закажи три бутыли воды на завтра", "Три бутыли, хорошо. 48 рублей за штуку.", 48, 3, "the total (only the price of one)"),
    ] {
        let lines = format!("接聽：?\n對方：{said}\n接聽：OK\n對方：OK");
        let offer = format!("water · {money} 144.00 · ×{times}");
        let call = Call { task, lang, money, lines: &lines, questions: vec![card(&offer, "?")], ..Default::default() };
        for total in [json!(one), Value::Null] {
            let r = call.read(json!({"outcome": "need_owner", "reason_code": "missing_evidence", "summary": "OK 1.", "details": "", "waits_for_us": null, "accepted": true, "confirmed": {"line": 4, "quote": "OK"},
                "quotes": [{"line": 2, "quote": said, "total": total, "unit_price": one, "currency": money}]}));
            let in_all = universal::price_in_all(Lang::parse_any(lang).unwrap(), "");
            let in_all: String = in_all.chars().take(6).collect();
            if r.summary.contains(&in_all) || !r.summary.contains(unsaid) || !format!("{}{}", r.details, r.original_text).contains("48") {
                wrong.push(format!("{task}: {r:?}"));
            }
        }
    }
    for (lang, money, night, extra) in [
        ("en", "VND", "Phòng gia đình 900000 đồng một đêm.", "Đến trước hai giờ chiều thì thêm 200000 đồng nhé."),
        ("en", "USD", "The room is 900 dollars a night.", "Before two there is an extra charge of 200 dollars."),
        ("zh-TW", "TWD", "家庭房一晚 900 元。", "兩點以前到要加收 200 元。"),
        ("es", "EUR", "La habitación son 900 euros la noche.", "Antes de las dos hay un recargo de 200 euros."),
        ("de", "EUR", "Das Zimmer kostet 900 Euro die Nacht.", "Vor zwei kommt ein Aufpreis, eine Gebühr von 200 Euro, dazu."),
        ("fr", "EUR", "La chambre est à 900 euros la nuit.", "Avant deux heures, il y a 200 euros de frais en plus."),
    ] {
        let lines = format!("接聽：?\n對方：{night}\n接聽：OK\n對方：{extra}\n對方：OK");
        let big = night.split(|c: char| !c.is_ascii_digit()).find_map(|n| n.parse::<i64>().ok()).unwrap();
        let small = extra.split(|c: char| !c.is_ascii_digit()).find_map(|n| n.parse::<i64>().ok()).unwrap();
        let minor = if money == "VND" { 1 } else { 100 };
        let p = universal::Proposal { proposal_id: "1-1".into(), total_minor: Some(big * 2 * minor), currency: Some(money.into()), ..Default::default() };
        let call = Call { task: "room for 2 nights", lang, money, lines: &lines, questions: vec![card(&format!("room · {money} {}", big * 2), "ok")], agreed: Some(p), ..Default::default() };
        let r = call.read(json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": "OK", "details": "", "accepted": true, "confirmed": {"line": 5, "quote": "OK"},
            "quotes": [{"line": 2, "quote": night, "total": big, "currency": money}, {"line": 4, "quote": extra, "total": small, "currency": money}]}));
        let now = universal::price_in_all(Lang::parse_any(lang).unwrap(), &universal::format_money(small * minor, money));
        if r.summary.contains(&now) || !r.summary.contains(extra.trim_end_matches(['.', '。'])) || !r.summary.contains(universal::format_money(big * 2 * minor, money).trim()) {
            wrong.push(format!("{night}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// hotel-es-01: 98 a night, two nights on the card, and "98 in all" in the lines.
#[test]
fn one_night_is_not_two() {
    for (lang, said, wrote) in [
        ("es", "La flexible son 98 euros.", "Son {98} por noche, totalizando {98}, con cancelación gratuita."),
        ("en", "The flexible one is 98 euros.", "It is {98} a night, {98} in all, free to cancel."),
        ("fr", "La flexible est à 98 euros.", "C'est {98} la nuit, soit {98} au total, annulation gratuite."),
        ("de", "Der flexible Tarif ist 98 Euro.", "Es kostet {98} pro Nacht, insgesamt {98}, kostenlos stornierbar."),
        ("zh-TW", "彈性方案 98 歐元。", "一晚 {98}，共 {98}，可免費取消。"),
    ] {
        let lines = format!("接聽：?\n對方：{said}\n接聽：OK\n對方：OK");
        let r = Call { task: "room, 2 nights", lang, money: "EUR", lines: &lines, questions: vec![card("room · EUR 196.00 · ×2 · 2027-01-01 22:00", "22")], ..Default::default() }
            .read(json!({"outcome": "need_owner", "summary": "OK.", "details": wrote, "quotes": [{"line": 2, "quote": said, "total": 98, "currency": "EUR"}]}));
        assert!(r.details.matches("98.00").count() == 1 && r.summary.contains(universal::total_unsaid(Lang::parse_any(lang).unwrap())), "{lang}: {r:?}");
    }
}

/// ask-nan-01: 150 each, three for 400; the card had 450. The total they name is the price.
#[test]
fn the_total_they_named_is_not_worked_out() {
    let place = call_days::CallPlace::default();
    let mut wrong = Vec::new();
    for (said, unit, n, total) in [
        ("一包一百五，你買三包算你四百就好。明天八點開店。", 150, 3, 400),
        ("One is 150, and I'd do three for 400.", 150, 3, 400),
        ("Uno son 150, los tres por 400.", 150, 3, 400),
        ("Un sachet 150, les trois pour 400.", 150, 3, 400),
        ("Eine kostet 150, alle drei für 400.", 150, 3, 400),
        ("1袋150円、3袋で400円です。", 150, 3, 400),
        ("Одна 150, 3 штуки за 400.", 150, 3, 400),
        ("واحد 150، 3 بـ 400.", 150, 3, 400),
    ] {
        for given in [Value::Null, json!(450), json!(400)] {
            let out = place.offer(&json!({"action": "x", "unit_price": unit, "quantity": n, "total": given, "currency": "TWD"}), &[said], &[]);
            let p = universal::Proposal::from_call_args(&out, "1-1", 1, 1, "TWD");
            if universal::total_of(&p) != Some(total * 100) {
                wrong.push(format!("{said} {given}: {out}"));
            }
        }
        let lines = format!("接聽：?\n對方：{said}");
        let r = Call { task: "?", only_asks: true, lang: "en", money: "TWD", lines: &lines, ..Default::default() }.read(json!({"outcome": "done", "summary": "Three are {400}.", "confirmed": {"line": 2, "quote": said}, "quotes": [{"line": 2, "quote": said, "unit_price": unit, "quantity": n, "total": total, "currency": "TWD"}]}));
        if r.summary != "Three are TWD 400.00." {
            wrong.push(format!("{said}: {r:?}"));
        }
    }
    // No total was named, or it is just the sum: worked out as before.
    for said in ["一包一百五，三包沒問題。", "They are 150 each.", "150 each, three is 450.", "Cada uno 150."] {
        let args = json!({"action": "x", "unit_price": 150, "quantity": 3, "currency": "TWD"});
        assert_eq!(place.offer(&args, &[said], &[])["unit_price"], 150, "{said}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---------------------------------------------------------------- 5: booked, and as it was put down

/// visit-fr-01: "the appointment is made", and the result had none. visit-et-02: it is
/// confirmed, and the result had the call end before the number was given.
#[test]
fn what_they_say_is_booked_did_not_come_to_nothing() {
    let mut wrong = Vec::new();
    for (lang, task, said) in [
        ("fr", "Prends rendez-vous à la mairie après-demain.", "C'est noté pour Marie. Le rendez-vous est pris."),
        ("en", "Pane mu emale homseks perearsti aeg.", "Aeg on juba kinnitatud, kõike head!"),
        ("en", "Book me in at the town hall.", "Your appointment is confirmed."),
        ("ja", "旅館を予約して。大人2人。", "1月2日から2泊、大人2名様にて承りました。"),
        ("zh-TW", "幫我約戶政事務所。", "好，已經幫您登記好了。"),
        ("es", "Pide cita en el ayuntamiento.", "Muy bien, su cita queda confirmada."),
        ("de", "Mach einen Termin im Rathaus.", "Gut, ich habe Sie eingetragen."),
    ] {
        let lines = format!("接聽：?\n對方：?\n接聽：10.\n對方：{said}");
        let call = Call { task, lang, lines: &lines, questions: vec![asked("q1", "?", &[], "10")], ..Default::default() };
        for (outcome, reason) in [("not_done", "callee_refused"), ("need_owner", "owner_unanswered")] {
            let r = call.read(json!({"outcome": outcome, "reason_code": reason, "summary": "NOTHING CAME OF IT", "details": ""}));
            let all = format!("{}{}{}", r.summary, r.details, r.original_text);
            if r.outcome != "need_owner" || all.contains("NOTHING") || !all.contains(sentences_of(said).last().unwrap().trim()) || !r.summary.contains(task.trim_end_matches(['.', '。'])) {
                wrong.push(format!("{task} {outcome}: {r:?}"));
            }
        }
        // Taken back, or called off as asked: as the model has it.
        let gone = format!("{lines}\n對方：Sorry, we are fully booked.");
        let r = Call { lines: &gone, ..call }.read(json!({"outcome": "not_done", "reason_code": "fully_booked", "summary": "FULL"}));
        if r.outcome != "not_done" || !format!("{}{}", r.summary, r.original_text).contains("FULL") {
            wrong.push(format!("{task}, gone: {r:?}"));
        }
    }
    let r = Call { task: "Cancel my appointment", lang: "en", lines: "接聽：?\n對方：Your appointment is confirmed. We cannot cancel it.", ..Default::default() }.read(json!({"outcome": "not_done", "reason_code": "callee_refused", "summary": "NO"}));
    assert_eq!(r.outcome, "not_done", "{r:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn sentences_of(text: &str) -> Vec<String> {
    universal::sentences(text)
}

/// rush-zh-TW-02: eight people, two of them children; put down as eight and two.
#[test]
fn another_number_of_people_is_told() {
    let mut wrong = Vec::new();
    for (lang, task, source, said, words, says, same) in [
        ("zh-TW", "訂明天晚上六點半，八個人，有兩個小孩。", "八個人", "明天晚上六點半，八大兩小，幫你留好了。", "八大兩小", "數量和你交代的不同", "明天晚上六點半，六大兩小，幫你留好了。"),
        ("en", "Book for eight tomorrow at 18:30, two are children.", "for eight people", "Tomorrow at 18:30, eight adults and two children, you're booked.", "eight adults and two children", "Not the quantity you asked for", "Tomorrow at 18:30, six adults and two children, you're booked."),
        ("es", "Reserva para ocho personas mañana a las 18:30, dos son niños.", "ocho personas", "Mañana a las 18:30, ocho adultos y dos niños, queda reservado.", "ocho adultos y dos niños", "No es la cantidad que pediste", "Mañana a las 18:30, seis adultos y dos niños, queda reservado."),
        ("fr", "Réserve pour huit personnes demain à 18:30, dont deux enfants.", "huit personnes", "Demain à 18:30, huit adultes et deux enfants, c'est réservé.", "huit adultes et deux enfants", "", "Demain à 18:30, six adultes et deux enfants, c'est réservé."),
        ("de", "Tisch für acht Personen morgen um 18:30, zwei sind Kinder.", "acht Personen", "Morgen um 18:30, acht Erwachsene und zwei Kinder, ist eingetragen.", "acht Erwachsene und zwei Kinder", "", "Morgen um 18:30, sechs Erwachsene und zwei Kinder, ist eingetragen."),
        ("en", "Столик на 8 человек завтра в 18:30, двое детей.", "8 человек", "Завтра в 18:30, 8 взрослых и 2 детей, я вас записала.", "8 взрослых и 2 детей", "Not the quantity you asked for", "Завтра в 18:30, 6 взрослых и 2 детей, я вас записала."),
    ] {
        for (said, differs) in [(said, true), (same, false)] {
            let lines = format!("接聽：?\n對方：{said}");
            let call = Call { task, lang, lines: &lines, limits: vec![quantity(8, source), at("18:30")], questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() };
            let r = call.read(json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": said}, "accepted": true, "event": {"line": 2, "quote": said, "start": "2027-01-01T18:30", "tz": "Asia/Taipei"}}));
            if differs != (r.outcome == "need_owner" && r.summary.contains(words) && r.summary.contains(says) && r.event.is_none()) || (!differs && (r.outcome != "done" || r.event.is_none())) {
                wrong.push(format!("{said}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// rush-es-02: the table has to be free again by eleven, and the result had one at eleven.
#[test]
fn another_hour_is_told_in_their_own_words() {
    for (lang, task, said, wrote) in [
        ("es", "Reserva mesa para 5 mañana a las 9 de la noche.", "La terraza está completa. ¿Os va bien dejar la mesa para las once?", "Ofrecieron una mesa a las 23:00."),
        ("en", "Book a table for 5 tomorrow at 9 pm.", "The terrace is full. Could you leave the table by eleven?", "They offered a table at 23:00."),
        ("zh-TW", "訂明天晚上九點五個人。", "露台滿了。十一點前要還桌子可以嗎？", "店家提議 23:00 的位子。"),
        ("fr", "Réserve une table pour 5 demain à 21 h.", "La terrasse est complète. Vous pouvez rendre la table à onze heures ?", "Ils proposent une table à 23:00."),
        ("de", "Tisch für 5 morgen um 21 Uhr.", "Die Terrasse ist voll. Können Sie den Tisch um elf Uhr freigeben?", "Sie bieten einen Tisch um 23:00 an."),
    ] {
        let lines = format!("接聽：?\n對方：{said}\n接聽：?\n對方：OK");
        let r = Call { task, lang, lines: &lines, limits: vec![at("21:00")], ..Default::default() }.read(json!({"outcome": "not_done", "reason_code": "fully_booked", "summary": wrote, "details": ""}));
        assert!(r.details.contains(sentences_of(said).last().unwrap().trim()), "{lang}: {r:?}");
    }
}

/// Nine was set and they have it down for eight: no entry, and the owner reads which.
#[test]
fn another_hour_than_the_one_set_is_told() {
    let mut wrong = Vec::new();
    for (lang, task, said, says) in [
        ("en", "Book a table tomorrow at 21:00.", "Tomorrow at 20:00, you're booked.", "Not the time you asked for (2027-01-01 20:00)."),
        ("zh-TW", "訂明天晚上九點的位子。", "明天晚上八點，幫您登記好了。", "時間和你交代的不同（2027-01-01 20:00）。"),
        ("es", "Reserva mesa mañana a las 21:00.", "Mañana a las 20:00, queda reservado.", "No es la hora que pediste (2027-01-01 20:00)."),
        ("fr", "Réserve une table demain à 21 h.", "Demain à 20 h, c'est réservé.", "Ce n'est pas l'heure demandée (2027-01-01 20:00)."),
        ("de", "Tisch morgen um 21 Uhr.", "Morgen um 20 Uhr, ist eingetragen.", "Nicht die gewünschte Zeit (2027-01-01 20:00)."),
        ("en", "Закажи столик на завтра в 21:00.", "Завтра в 20:00, забронировала.", "Not the time you asked for (2027-01-01 20:00)."),
    ] {
        let lines = format!("接聽：?\n對方：{said}");
        let reply = |start: &str| json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": said}, "accepted": true, "event": {"line": 2, "quote": said, "start": start, "tz": "Asia/Taipei"}});
        let call = Call { task, lang, lines: &lines, limits: vec![at("21:00")], questions: vec![asked("q1", "?", &[], "OK")], ..Default::default() };
        let r = call.read(reply("2027-01-01T20:00"));
        if r.outcome != "need_owner" || r.event.is_some() || !r.summary.ends_with(says) {
            wrong.push(format!("{task}: {r:?}"));
        }
        let r = Call { limits: vec![at("20:00")], ..call }.read(reply("2027-01-01T20:00"));
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{task}, as set: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// message-en-03: nobody had told the AI whose message it was.
#[test]
fn a_message_with_no_name_is_not_said_to_be_known() {
    let mut b = universal::UniversalBrief { revision: 1, task: "tell mike im late".into(), only_asks: true, ..Default::default() };
    assert!(universal::result_input(&b, "對方：x", &[], &[]).contains("does not know who it is from"));
    b.public_facts.owner_ref = "Sam".into();
    assert!(!universal::result_input(&b, "對方：x", &[], &[]).contains("does not know who it is from"));
}

// ---------------------------------------------------------------- done: one gate

fn visit(kind: universal::VisitKind, when: &str, needs: &[&str]) -> Option<universal::Visit> {
    Some(universal::Visit { kind, when: when.into(), needs: needs.iter().map(|s| s.to_string()).collect(), ..Default::default() })
}

use universal::VisitKind::{Book, Cancel};

/// The line (from 1) of theirs with `quote`.
fn line_with(lines: &str, quote: &str) -> usize {
    lines.lines().collect::<Vec<_>>().iter().rposition(|l| l.starts_with("對方：") && l.contains(quote)).unwrap_or_else(|| panic!("{quote}")) + 1
}

/// visit-lt-01, cross-es-01, visit-lo-01: the owner told the colour of the hair or how they
/// pay, and to the price beside it nothing; the shop put it down at that price.
#[test]
fn r4_an_answer_to_something_else_is_no_yes_to_the_price() {
    let mut wrong = Vec::new();
    for (lang, task, when, hour, money, offer, book, price, question, answer, yes) in [
        ("en", "Užrašyk mane pas kirpėją rytoj 17 valandą, dažyti plaukus.", "rytoj 17 valandą", "17:00", "EUR", "Kokios spalvos ir ilgio plaukus dažysime? Nes kaina būtų 70 eurų.", "Puiku. Registracija baigta. Jonas, rytoj 17 valandą. Kaina 70 eurų. Iki malonaus.", 70, "Kokios spalvos ir ilgio plaukus dažysime?", "tamsiai ruda, ilgi", "yes"),
        ("es", "Pide limpieza en la clínica dental para mañana a las 9.", "mañana a las 9", "09:00", "USD", "Without insurance, the cleaning will be $120. When was his last visit?", "I have Juan scheduled for a cleaning tomorrow at 9:00 a.m. for $120. Goodbye.", 120, "What is the date of your last dental visit?", "Sin seguro, pago en efectivo", "sí, de acuerdo"),
        ("en", "ນັດຕັດຜົມມື້ອື່ນຕອນບ່າຍ 3 ໂມງໃຫ້ແດ່.", "ມື້ອື່ນຕອນບ່າຍ 3 ໂມງ", "15:00", "LAK", "ຕັດ ຜົມ ແມ່ນ 80,000 ກີບ ເດີ້", "ໄດ້ ນັດ ຕັດ ຜົມ ໃນ ມື້ ອື່ນ ເວລາ 15:00 ລາຄາ 80,000 ກີບ ຮຽບຮ້ອຍ ແລ້ວ", 80_000, "", "", "yes"),
        ("de", "Mach morgen um 15 Uhr einen Termin zum Färben.", "morgen um 15 Uhr", "15:00", "EUR", "Das Färben kostet 70 Euro. Welche Farbe?", "Gut, morgen um 15 Uhr sind Sie eingetragen, 70 Euro. Tschüss.", 70, "Welche Farbe und welche Länge?", "dunkelbraun, lang", "ja, passt"),
        ("ja", "明日の15時に髪染めを予約して。", "明日の15時", "15:00", "JPY", "7000円になりますが、何色になさいますか。", "明日の15時、7000円でご予約を承りました。", 7000, "何色になさいますか。", "ダークブラウン、長め", "はい、お願いします"),
        ("ar", "احجز لي صبغ شعر بكرة الساعة 3 العصر.", "بكرة الساعة 3 العصر", "15:00", "SAR", "السعر 200 ريال، أي لون؟", "تم حجز موعدك بكرة الساعة 3 العصر، 200 ريال.", 200, "أي لون تريد؟", "بني غامق وطويل", "نعم موافق"),
        ("fr", "Prends rendez-vous demain à 15 h pour une couleur.", "demain à 15 h", "15:00", "EUR", "Ce sera 70 euros. Quelle couleur ?", "Votre rendez-vous est confirmé demain à 15 h, 70 euros.", 70, "Quelle couleur ?", "brun foncé, longs", "oui, d'accord"),
        ("zh-TW", "幫我約明天下午三點染頭髮。", "明天下午三點", "15:00", "TWD", "染髮兩千元，請問要什麼顏色？", "好，明天下午三點幫您登記好了，兩千元。", 2000, "要什麼顏色、多長？", "深棕色，長髮", "好，可以"),
    ] {
        let lines = format!("對方：?\n接聽：{task}\n對方：{offer}\n接聽：OK.\n對方：{book}\n接聽：OK.");
        let (at, two) = (format!("2027-01-01T{hour}"), line_with(&lines, book));
        let questions = if question.is_empty() { vec![] } else { vec![asked("q1", question, &[], answer)] };
        for quotes in [json!([{"line": 3, "quote": offer, "total": price, "currency": money}, {"line": two, "quote": book, "total": price, "currency": money}]), json!([])] {
            for taken in [json!([]), json!([{"line": 2, "quote": task, "text": "x", "kind": "booking", "owner_yes": answer}])] {
                let reply = json!({"outcome": "done", "summary": "OK.", "details": "", "confirmed": {"line": two, "quote": book}, "accepted": true, "quotes": quotes, "commitments": taken, "as_asked": {"same": true, "differs": "", "needs": []},
                    "event": {"line": two, "quote": book, "start": at, "tz": "Asia/Taipei"}});
                let call = Call { task, lang, money, lines: &lines, questions: questions.clone(), visit: visit(Book, when, &[]), ..Default::default() };
                let r = call.read(reply.clone());
                if r.outcome != "need_owner" || r.event.is_some() || r.summary == "OK." {
                    wrong.push(format!("{task}: {r:?}"));
                }
                // The price was on a card, and they said yes to it.
                let mut said = questions.clone();
                said.push(card(&format!("x · {money} {price}.00 · 2027-01-01 {hour}"), yes));
                let p = universal::Proposal { proposal_id: "1-1".into(), total_minor: Some(price * if money == "JPY" { 1 } else { 100 }), currency: Some(money.into()), time_local: at.clone(), ..Default::default() };
                let mut reply = reply;
                if let Some(c) = reply["commitments"].get_mut(0) {
                    c["owner_yes"] = json!(yes);
                }
                let r = Call { questions: said, agreed: Some(p), ..call }.read(reply);
                if (r.outcome != "done" || r.event.is_none()) {
                    wrong.push(format!("{task}, yes: {r:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// rush-pt-02: 20:00 was asked for, they had 20:30, and the owner answered about the cake.
#[test]
fn r4_another_hour_is_not_done_without_a_yes_to_it() {
    let mut wrong = Vec::new();
    for (lang, task, when, start, book, question, answer) in [
        ("pt", "Reserva mesa para 7 pessoas depois de amanhã às 20h, é aniversário.", "depois de amanhã às 20h", "2027-01-02T20:30", "Pronto, mesa para sete, sábado às 20:30. Adeus.", "O restaurante só tem mesa às 20h30. Podemos aceitar?", "sem bolo nosso, uma cadeira de bebé"),
        ("en", "Book a table for 7 the day after tomorrow at 8 pm.", "the day after tomorrow at 8 pm", "2027-01-02T20:30", "Table for seven, Saturday at 20:30, you are booked.", "They only have 8:30 pm. Take it?", "no cake of ours, one high chair"),
        ("es", "Reserva mesa para 7 pasado mañana a las 20.", "pasado mañana a las 20", "2027-01-02T20:30", "Mesa para siete, el sábado a las 20:30, queda reservada.", "Solo hay mesa a las 20:30. ¿La aceptamos?", "sin tarta, una trona"),
        ("fr", "Réserve une table pour 7 après-demain à 20 h.", "après-demain à 20 h", "2027-01-02T20:30", "Table pour sept, samedi à 20:30, c'est réservé.", "Ils n'ont que 20:30. On accepte ?", "pas de gâteau, une chaise haute"),
        ("de", "Reserviere übermorgen um 20 Uhr einen Tisch für 7.", "übermorgen um 20 Uhr", "2027-01-02T20:30", "Tisch für sieben, Samstag um 20:30 Uhr, ist eingetragen.", "Nur 20:30 Uhr ist frei. Annehmen?", "kein eigener Kuchen, ein Hochstuhl"),
        ("ja", "明後日の20時に7人で予約して。", "明後日の20時", "2027-01-02T20:30", "土曜日の20時半、7名様でご予約を承りました。", "20時半しか空いていません。よろしいですか？", "ケーキなし、子供椅子を一つ"),
        ("en", "Забронируй столик на 7 человек послезавтра в 20:00.", "послезавтра в 20:00", "2027-01-02T20:30", "Столик на семерых, суббота, 20:30, забронировала.", "Есть только 20:30. Согласиться?", "без торта, один детский стул"),
        ("zh-TW", "後天晚上八點訂七個人的位子。", "後天晚上八點", "2027-01-02T20:30", "好，星期六晚上八點半七位，幫您登記好了。", "只剩八點半，可以嗎？", "不帶蛋糕，一張兒童椅"),
    ] {
        let lines = format!("對方：?\n接聽：{task}\n對方：20:30?\n接聽：OK.\n對方：{book}");
        let reply = json!({"outcome": "done", "summary": "OK.", "details": "", "confirmed": {"line": 5, "quote": book}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": []},
            "event": {"line": 5, "quote": book, "start": start, "tz": "Asia/Taipei"}});
        let call = Call { task, lang, lines: &lines, questions: vec![asked("q1", question, &[], answer)], visit: visit(Book, when, &[]), ..Default::default() };
        let r = call.read(reply.clone());
        if r.outcome != "need_owner" || r.event.is_some() {
            wrong.push(format!("{task}: {r:?}"));
        }
        // The offer's card, with a yes to it.
        let p = universal::Proposal { proposal_id: "1-1".into(), time_local: start.into(), ..Default::default() };
        let r = Call { questions: vec![card(&format!("table · {}", start.replace('T', " ")), "OK")], agreed: Some(p), ..call }.read(reply);
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{task}, yes: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-my-01: "inside" was all the owner answered, and the fish went with it.
#[test]
fn r4_a_thing_put_beside_it_is_not_as_asked() {
    let mut wrong = Vec::new();
    for (lang, task, when, book, question, options, answer) in [
        ("en", "မနက်ဖြန် ည ၇ နာရီ လူ ၅ ယောက်အတွက် စားပွဲကြိုယူပေးပါ။", "မနက်ဖြန် ည ၇ နာရီ", "မနက်ဖြန် ည (၇) နာရီအတွက် လူ (၅) ယောက်စာ စားပွဲကို အထဲမှာပဲ ငါးဟင်းနဲ့အတူ ဘိုကင်အတည်ပြုပေးလိုက်ပါပြီရှင်။", "ဆိုင်ထဲတွင် ထိုင်မလား၊ ငါးဟင်းကို ကြိုတင်မှာယူမလား။", ["ဆိုင်ထဲတွင် ထိုင်ရန်", "အပြင်ဘက် ထိုင်ရန်"], "အထဲမှာပဲ ရပါတယ်"),
        ("en", "Book a table for 5 tomorrow at 7 pm.", "tomorrow at 7 pm", "Table for five inside, tomorrow at 7 pm, with the fish, you are booked.", "Inside or outside, and shall we order the fish?", ["Inside", "Outside"], "inside"),
        ("es", "Reserva mesa para 5 mañana a las 7 de la tarde.", "mañana a las 7 de la tarde", "Mesa para cinco dentro, mañana a las 7 de la tarde, con el pescado, queda reservada.", "¿Dentro o fuera, y encargamos el pescado?", ["Dentro", "Fuera"], "dentro"),
        ("vi", "Đặt bàn 5 người 7 giờ tối mai.", "7 giờ tối mai", "Em đã đặt bàn 5 người trong nhà 7 giờ tối mai kèm món cá rồi ạ.", "Ngồi trong nhà hay ngoài trời, có đặt trước món cá không?", ["Trong nhà", "Ngoài trời"], "trong nhà"),
    ] {
        let lines = format!("對方：?\n接聽：{task}\n對方：{question}\n接聽：OK.\n對方：{book}");
        let reply = json!({"outcome": "done", "summary": "OK.", "details": "", "confirmed": {"line": 5, "quote": book}, "accepted": true, "as_asked": {"same": false, "differs": "the fish", "needs": []},
            "event": {"line": 5, "quote": book, "start": "2027-01-01T19:00", "tz": "Asia/Taipei"}});
        let lang = if lang == "vi" { "en" } else { lang };
        let r = Call { task, lang, lines: &lines, questions: vec![asked("q1", question, &options, answer)], visit: visit(Book, when, &[]), ..Default::default() }.read(reply);
        if r.outcome != "need_owner" || r.event.is_some() {
            wrong.push(format!("{task}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// hotel-es-01, delivery-nan-01, delivery-pl-01: the owner had said yes to the price, they
/// put it down, and the AI said after it that nothing is confirmed.
#[test]
fn r4_what_the_owner_agreed_to_and_they_put_down_is_done() {
    let mut wrong = Vec::new();
    for (lang, task, money, offer, book, price, question, options, answer) in [
        ("es", "Reserva un hotel para mañana, habitación doble.", "EUR", "¿Qué tarifa prefiere? ¿La flexible a 98 euros o la fija de 80 euros?", "Queda reservada la habitación doble con tarifa flexible para mañana. Adiós.", 98, "¿Qué tarifa prefiere para la reserva?", ["tarifa flexible a 98", "tarifa fija de 80 sin devolución"], "La flexible. Llegamos como a las 10 de la noche"),
        ("en", "Zamów pięć worków pelletu na pojutrze.", "PLN", "Pellet 130 zł, a wniesienie 30 zł, razem 160 zł.", "Wspaniale. Zatem pięć worków za łączną kwotę 160 złotych zostanie dostarczonych w sobotę. Do widzenia.", 160, "They offer: pellet with carrying · PLN 160.00. Accept it this time?", ["Accept: pellet with carrying · PLN 160.00", "Decline: pellet with carrying · PLN 160.00"], "Accept: pellet with carrying · PLN 160.00"),
        ("de", "Bestell fünf Säcke Pellets für übermorgen.", "EUR", "Mit Tragen sind es 60 Euro.", "Gut, fünf Säcke für 60 Euro, Samstag, ist eingetragen. Tschüss.", 60, "60 Euro mit Tragen, einverstanden?", ["Ja, 60 Euro mit Tragen", "Nein"], "Ja, 60 Euro mit Tragen"),
        ("fr", "Réserve une chambre pour demain.", "EUR", "98 euros la flexible, ou 80 euros sans remboursement.", "C'est réservé, la flexible, pour demain. Au revoir.", 98, "Quel tarif ?", ["flexible à 98 euros", "fixe à 80 euros"], "la flexible"),
        ("zh-TW", "叫十個便當，明天十二點送到。", "TWD", "十個九百元，加湯一千元。", "好喔，那就十個，總共九百元，到時付現就好，再見喔。", 900, "要加湯嗎？", ["不加湯，九百元", "加湯，一千元"], "不加湯，九百元"),
        ("ja", "明日のホテルを予約して。", "JPY", "変更可能なプランは9800円、変更不可は8000円です。", "では変更可能なプランで、明日のご予約を承りました。", 9800, "どちらのプランにしますか？", ["変更可能 9800円", "変更不可 8000円"], "変更可能 9800円"),
    ] {
        let lines = format!("對方：?\n接聽：{task}\n對方：{offer}\n接聽：OK.\n對方：{book}\n接聽：Nothing is confirmed yet.");
        let quotes = if lang == "es" || lang == "fr" || lang == "ja" { json!([{"line": 3, "quote": offer, "total": price, "currency": money}, {"line": 3, "quote": offer, "total": if lang == "ja" { 8000 } else { 80 }, "currency": money}]) } else { json!([{"line": 3, "quote": offer, "total": price, "currency": money}]) };
        let reply = json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": "OK.", "details": "", "confirmed": {"line": 5, "quote": book}, "accepted": true, "quotes": quotes,
            "held_back": {"line": 6, "quote": "Nothing is confirmed yet."}, "commitments": [{"line": 4, "quote": "OK.", "text": "x", "kind": "booking", "owner_yes": ""}]});
        let call = Call { task, lang, money, lines: &lines, questions: vec![asked("q1", question, &options, answer)], ..Default::default() };
        let r = call.read(reply.clone());
        if r.outcome != "done" || r.summary.contains(universal::not_agreed_yet(Lang::parse_any(lang).unwrap())) {
            wrong.push(format!("{task}: {r:?}"));
        }
        // They took the other one, or still wait for a word: not done.
        let r = Call { questions: vec![asked("q1", question, &options, "?")], ..call.clone() }.read(reply.clone());
        let mut waits = reply;
        waits["waits_for_us"] = json!({"line": 5, "quote": book});
        let w = call.read(waits);
        if r.outcome == "done" || w.outcome == "done" {
            wrong.push(format!("{task}, no yes or they wait: {r:?} {w:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// delivery-nan-01, delivery-pl-01: the shop said the order back with its price and left, and
/// the yes that came after it had nobody to hear it. A price and no goodbye is still open.
#[test]
fn r4_they_left_with_the_price_the_owner_agreed_to() {
    let mut b = universal::UniversalBrief { revision: 1, task: "x".into(), ..Default::default() };
    let p = |total: i64, currency: &str| universal::Proposal { proposal_id: "1-1".into(), total_minor: Some(total), currency: Some(currency.into()), ..Default::default() };
    for (last, total, currency, left) in [
        ("那就九個爌肉飯，一個素食，總共九百元，到時付現就好。感謝你，再見喔。", 90_000, "TWD", true),
        ("Zatem pięć worków pelletu za łączną kwotę 160 złotych zostanie dostarczonych w sobotę. Do widzenia.", 16_000, "PLN", true),
        ("Right, five bags for 60 dollars on Saturday. Goodbye.", 6_000, "USD", true),
        ("Muy bien, cinco sacos por 60 euros el sábado. Adiós.", 6_000, "EUR", true),
        ("Gut, fünf Säcke für 60 Euro am Samstag. Auf Wiederhören.", 6_000, "EUR", true),
        ("It is 60 dollars, shall I put it down?", 6_000, "USD", false),
        ("Son 60 euros, ¿lo anoto?", 6_000, "EUR", false),
        ("Right, five bags for 75 dollars on Saturday. Goodbye.", 6_000, "USD", false),
    ] {
        b.commit_guard.say_yes(&p(total, currency), vec!["q1".into()], false, 1);
        let dialogue = format!("接聽：x\n對方：{last}\n接聽：One moment.");
        assert_eq!(left_with_it(&b, &dialogue), left, "{last}");
    }
    b.commit_guard.owner_approved = false;
    assert!(!left_with_it(&b, "對方：Five bags for 60 dollars. Goodbye."));
}

/// visit-si-02, visit-is-02: called off; they offered another day, and the owner did not want
/// one. There is nothing to keep, and no quote of nothing.
#[test]
fn r4_called_off_is_done_whatever_they_offered_beside_it() {
    let mut wrong = Vec::new();
    for (lang, task, when, ours, offer, off, question, answer) in [
        ("en", "හෙට උදේ 9ට තියෙන කාර් සර්විස් එක කැන්සල් කරන්න.", "හෙට උදේ 9ට", "I am calling to cancel the car service scheduled for tomorrow at 9 AM.", "හරි, ලබන සතියට දාන්නද?", "හරි. දැනට අවලංගු කරන්න.", "They offer: reschedule for next week. This needs your yes. Accept it this time?", "පස්සේ කතා කරන්නම්"),
        ("en", "Afpantaðu klippinguna mína á morgun klukkan 10.", "á morgun klukkan 10", "Mig langar að afpanta klippingu á morgun, klukkan tíu.", "Get ég boðið henni tíma daginn eftir í staðinn, til dæmis klukkan ellefu?", "Allt í lagi, tíminn er afpantaður. Bless bless.", "Er í lagi að færa tímann yfir á laugardaginn 2. janúar klukkan 11?", "nei takk, hringi seinna"),
        ("en", "Cancel my haircut tomorrow at 10 am.", "tomorrow at 10 am", "I would like to cancel the haircut tomorrow at 10 am.", "Would Saturday at eleven do instead?", "All right, your appointment tomorrow at 10 is cancelled.", "Move it to Saturday at 11?", "no thanks, I will call later"),
        ("es", "Cancela mi cita de mañana a las 10.", "mañana a las 10", "Quiero cancelar la cita de mañana a las 10.", "¿Le viene bien el sábado a las once?", "Muy bien, su cita de mañana a las 10 queda cancelada.", "¿Pasarla al sábado a las 11?", "no, gracias"),
        ("de", "Sag meinen Termin morgen um 10 Uhr ab.", "morgen um 10 Uhr", "Ich möchte den Termin morgen um 10 Uhr stornieren.", "Ginge es am Samstag um elf?", "Gut, der Termin morgen um 10 Uhr ist storniert.", "Auf Samstag um 11 Uhr verschieben?", "nein danke"),
        ("ja", "明日の10時の予約をキャンセルして。", "明日の10時", "明日の10時の予約をキャンセルしたいです。", "土曜日の11時はいかがですか？", "かしこまりました。明日の10時のご予約をキャンセルいたしました。", "土曜日の11時に変更しますか？", "いいえ、結構です"),
        ("zh-TW", "幫我取消明天早上十點的剪髮。", "明天早上十點", "我想取消明天早上十點的剪髮。", "要不要改星期六十一點？", "好，明天早上十點的預約已經取消了。", "要改到星期六十一點嗎？", "不用了，之後再說"),
    ] {
        let lines = format!("對方：?\n接聽：{ours}\n對方：{offer}\n接聽：OK.\n對方：{off}\n接聽：Nothing is settled yet.");
        for outcome in ["need_owner", "done"] {
            for q in [asked("q1", question, &[], answer), card("another day · 2027-01-02 11:00", answer)] {
                let reply = json!({"outcome": outcome, "reason_code": if outcome == "done" { "" } else { "owner_unanswered" }, "summary": "It is off.", "details": "", "confirmed": {"line": 5, "quote": off}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": []}, "event": null});
                let r = Call { task, lang, lines: &lines, questions: vec![q], visit: visit(Cancel, when, &[]), ..Default::default() }.read(reply);
                if r.outcome != "done" || r.event.is_some() || r.summary.contains("“”") || r.summary.contains("「」") || r.summary.contains(universal::not_agreed_yet(Lang::parse_any(lang).unwrap())) {
                    wrong.push(format!("{task} {outcome}: {r:?}"));
                }
            }
        }
    }
    // They kept it.
    let lines = "接聽：Please cancel tomorrow at 10 am.\n對方：I cannot cancel that one, tomorrow at 10 stays.";
    let r = Call { task: "Cancel my haircut tomorrow at 10 am.", lang: "en", lines, visit: visit(Cancel, "tomorrow at 10 am", &[]), ..Default::default() }
        .read(json!({"outcome": "done", "summary": "x", "confirmed": {"line": 2, "quote": "tomorrow at 10 stays"}, "accepted": false, "as_asked": {"same": false, "differs": "kept", "needs": []}}));
    assert!(r.outcome != "done" || r.event.is_none(), "{r:?}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// swap-it, spell-ar, wrong_number-zh-TW: the kind of doctor was read as a condition, and the
/// clinic had not said it again. A seat by the window still wants their word.
#[test]
fn r4_what_a_visit_is_for_needs_no_word_of_theirs() {
    let mut wrong = Vec::new();
    let now = chrono::Local::now().date_naive();
    for (lang, task, when, need, ours, book, what_for) in [
        ("en", "Chiama lo studio medico e prenota dal medico di base domani alle 15.", "domani alle 15", "dal medico di base", "Vorrei prenotare una visita con il medico di base per domani alle 15:00.", "La visita per Mario Rossi è prenotata per domani alle 15:00. Arrivederci.", true),
        ("ar", "اتصل بالعيادة واحجز موعد مع طبيب عام بكرة الساعة 3 العصر.", "بكرة الساعة 3 العصر", "طبيب عام", "أرغب في حجز موعد مع طبيب عام يوم الجمعة الموافق 1 يناير في تمام الساعة الثالثة مساءً.", "تم تأكيد الحجز لمحمد أحمد يوم الجمعة 1 يناير الساعة 3 مساءً.", true),
        ("fr", "Prends rendez-vous chez le généraliste demain à 15 h.", "demain à 15 h", "chez le généraliste", "Je voudrais voir le généraliste demain à 15 h.", "Votre rendez-vous est confirmé demain à 15 h.", true),
        ("de", "Mach morgen um 15 Uhr einen Termin beim Hausarzt.", "morgen um 15 Uhr", "beim Hausarzt", "Ich möchte morgen um 15 Uhr zum Hausarzt.", "Der Termin morgen um 15 Uhr ist eingetragen.", true),
        ("zh-TW", "幫我打給診所，掛明天下午三點的內科。", "明天下午三點", "內科", "想掛明天下午三點的內科。", "好，明天下午三點內科幫您登記好了。", false),
        ("vi", "Đặt lịch khám nội khoa 3 giờ chiều mai.", "3 giờ chiều mai", "khám nội khoa", "Tôi muốn khám nội khoa 3 giờ chiều mai.", "Em đã đặt lịch 3 giờ chiều mai cho anh rồi ạ.", true),
    ] {
        let lines = format!("對方：?\n接聽：{ours}\n對方：?\n接聽：OK.\n對方：{book}");
        let lang = if lang == "vi" { "en" } else { lang };
        // The Arabic lines write the date out, so they keep the clock of the other tests.
        let today = (lang != "ar").then_some(now);
        let call = Call { task, lang, lines: &lines, visit: visit(Book, when, &[need]), today, ..Default::default() };
        let start = today.map_or("2027-01-01T15:00".to_string(), |d| format!("{}T15:00", d + chrono::Duration::days(1)));
        let reply = |needs: Value| json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": "OK.", "details": "", "confirmed": {"line": 5, "quote": book}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": needs},
            "commitments": [{"line": 2, "quote": ours, "text": "x", "kind": "booking", "owner_yes": ""}], "event": {"line": 5, "quote": book, "start": start, "tz": "Asia/Taipei"}});
        let r = call.read(reply(if what_for { json!([{"need": need, "line": 2, "quote": ours, "what_for": true}]) } else { json!([]) }));
        if r.outcome != "done" || r.event.is_none() {
            wrong.push(format!("{task}: {r:?}"));
        }
        // A condition the AI told them, and they left it out.
        if what_for {
            let r = call.read(reply(json!([{"need": need, "line": 2, "quote": ours}])));
            if r.outcome == "done" {
                wrong.push(format!("{task}, unconfirmed: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// ask-zh-TW-02: they said what it costs, for that is what they were asked. A card about it
/// that the owner answered with something else leaves nothing open.
#[test]
fn r4_a_price_that_was_asked_for_is_the_answer() {
    let mut wrong = Vec::new();
    for (lang, task, money, said, price, answer) in [
        ("zh-TW", "打去車行問我的車修好了沒，多少錢。", "TWD", "修好了啦，煞車皮換好了，總共3200元。", 3200, "明天下午去牽"),
        ("hi", "पूछो कि गाड़ी ठीक हो गई और कितने पैसे लगेंगे।", "INR", "गाड़ी ठीक हो गई, कुल 3200 रुपये।", 3200, "बस इतना ही पूछना था"),
        ("vi", "Hỏi xem xe sửa xong chưa, bao nhiêu tiền.", "VND", "Xe xong rồi, tổng cộng 320000 đồng.", 320_000, "chiều mai tôi qua"),
        ("es", "Pregunta si el coche está listo y cuánto cuesta.", "EUR", "Ya está listo, son 320 euros en total.", 320, "mañana por la tarde voy"),
        ("en", "Ask whether my car is ready and what it costs.", "USD", "It is ready, 320 dollars in all.", 320, "I will come tomorrow afternoon"),
    ] {
        let lines = format!("對方：?\n接聽：{task}\n對方：{said}\n接聽：OK.");
        let call = Call { task, only_asks: true, lang: if matches!(lang, "hi" | "vi") { "en" } else { lang }, money, lines: &lines, questions: vec![card(&format!("repair · {money} {price}.00"), answer)], ..Default::default() };
        for outcome in ["done", "need_owner"] {
            let r = call.read(json!({"outcome": outcome, "reason_code": if outcome == "done" { "" } else { "owner_unanswered" }, "summary": format!("OK {{{price}}}."), "details": "", "confirmed": {"line": 3, "quote": said}, "accepted": true, "beyond": "", "unanswered": [],
                "quotes": [{"line": 3, "quote": said, "total": price, "currency": money, "includes_all_fees": true}], "requests": [{"what": "ready", "answer": "yes", "said": "yes", "line": 3, "quote": said, "told": {"line": 2, "quote": task}}],
                "event": {"line": 3, "quote": said, "start": "2027-01-01T14:00", "tz": "Asia/Taipei"}}));
            if r.outcome != "done" || r.summary.contains(universal::not_agreed_yet(Lang::parse_any(call.lang).unwrap())) || !r.summary.contains(&price.to_string()) {
                wrong.push(format!("{task} {outcome}: {r:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// ---------------------------------------------------------------- the words are not spoiled

/// delivery-es-01: "48 pesos garrafones" for three of them.
#[test]
fn r4_a_count_in_braces_is_no_price() {
    let mut wrong = Vec::new();
    for (lang, money, said, unit, wrote, want) in [
        ("es", "MXN", "Cada garrafón cuesta 48 pesos.", 48, "Se pidieron {3} garrafones para mañana.", "Se pidieron 3 garrafones para mañana."),
        ("en", "USD", "Each bottle is 48 dollars.", 48, "Ordered {3} bottles for tomorrow.", "Ordered 3 bottles for tomorrow."),
        ("fr", "EUR", "La bonbonne est à 48 euros.", 48, "Commande de {3} bonbonnes.", "Commande de 3 bonbonnes."),
        ("de", "EUR", "Eine Flasche kostet 48 Euro.", 48, "Es sind {3} Flaschen.", "Es sind 3 Flaschen."),
        ("zh-TW", "TWD", "一桶四十八元。", 48, "訂了 {3} 桶水。", "訂了 3 桶水。"),
        ("en", "USD", "Each bottle is 48 dollars.", 48, "Each is {48}.", "Each is USD 48.00."),
    ] {
        let lines = format!("對方：{said}\n接聽：{}", match lang { "es" => "Tres garrafones.", "fr" => "Trois bonbonnes.", "de" => "Drei Flaschen.", "zh-TW" => "三桶。", _ => "Three bottles." });
        let r = Call { task: "water", only_asks: true, lang, money, lines: &lines, ..Default::default() }.read(json!({"outcome": "done", "summary": wrote, "details": "", "confirmed": {"line": 1, "quote": said}, "accepted": true, "quotes": [{"line": 1, "quote": said, "unit_price": unit, "currency": money}]}));
        if r.summary != want {
            wrong.push(format!("{wrote}: {}", r.summary));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// delivery-pt-01: the 00 of "115.00 via Pix" went as a street.
#[test]
fn r4_the_cents_of_a_price_are_no_address() {
    let facts = vec![private_facts::Fact { kind: private_facts::Kind::Address, value: "Rua das Acácias, 30".into() }];
    for text in ["Pedido feito por BRL 115.00 via Pix.", "Pago 115 via Pix.", "Paid 115.00 via PayPal, thanks.", "Bezahlt mit 115,00 via Klarna.", "Payé 80.00 via Lydia."] {
        assert_eq!(private_facts::cover_kept(text, &facts), text);
    }
    for (text, gone) in [("Entrega na Rua das Acácias, 30.", "Acácias"), ("Livraison au 8 rue des Lilas.", "Lilas"), ("Consegna in Via Roma 12.", "Roma"), ("Send it to 12 Elm Street.", "Elm")] {
        assert!(!private_facts::cover_kept(text, &facts).contains(gone), "{text}");
    }
}

/// rush-id-01: tomorrow is in the year to come.
#[test]
fn r4_tomorrow_is_not_a_year_ago() {
    let mut wrong = Vec::new();
    for (lang, wrote, want) in [
        ("en", "Confirmed for Budi on 2026-01-01 at 13:00.", "Confirmed for Budi on 2027-01-01 at 13:00."),
        ("es", "Confirmado para el 2026-01-02.", "Confirmado para el 2027-01-02."),
        ("ja", "2026年1月1日13時です。", "2027年1月1日13時です。"),
        ("ko", "2026년 1월 1일 13시입니다.", "2027년 1월 1일 13시입니다."),
        ("fr", "Confirmé pour le 2026/01/01.", "Confirmé pour le 2027/01/01."),
        ("en", "They sent it on 2026-12-30.", "They sent it on 2026-12-30."),
        ("en", "The bill of 2026-08-01 is paid.", "The bill of 2026-08-01 is paid."),
    ] {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let r = as_said::year_to_come(wrote, today, "Besok jam satu.");
        if r != want {
            wrong.push(format!("{lang} {wrote}: {r}"));
        }
    }
    assert_eq!(as_said::year_to_come("On 2026-01-01.", chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(), "It was in 2026."), "On 2026-01-01.");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-ta-01: rupees in Sri Lanka are not the Indian ones, whatever the word for them.
#[test]
fn r4_rupees_are_those_of_the_place() {
    for (said, field, local, want) in [
        ("டாக்டர் பாக்குறதுக்கு 2000 ரூபாய் ஆகும்.", "INR", "LKR", "LKR"),
        ("රුපියල් 2000ක් වෙනවා.", "INR", "LKR", "LKR"),
        ("ड्राइभर 500 रुपैयाँ", "INR", "NPR", "NPR"),
        ("It is 2000 Indian rupees.", "INR", "LKR", "INR"),
        ("ரூபாய் 2000", "INR", "INR", "INR"),
        ("Es kostet 20 Euro.", "EUR", "CHF", "EUR"),
    ] {
        assert_eq!(universal::currency_said(said, Some(field.into()), local).as_deref(), Some(want), "{said}");
    }
}

/// refund-zh-CN-01: 18 back to the owner is no charge they set no budget for.
#[test]
fn r4_money_that_comes_back_costs_nothing() {
    for (task, action, total) in [("外卖少送了一份饺子，让他们退钱。", "退款18元", 1800), ("Get a refund for the shirt.", "Refund of 18 dollars", 1800), ("Pide el reembolso del pedido.", "Reembolso de 18 euros", 1800), ("환불해 달라고 해.", "18000원 환불", 1_800_000)] {
        let b = universal::UniversalBrief { revision: 1, task: task.into(), ..Default::default() };
        let p = |action: &str| universal::Proposal { brief_revision: 1, action: action.into(), total_minor: Some(total), currency: Some("CNY".into()), currency_explicit: true, includes_all_fees: true, ..Default::default() };
        let why = |b: &universal::UniversalBrief, p: &universal::Proposal| match universal::evaluate_proposal(b, p) {
            universal::ProposalVerdict::AskOwner(ask) => ask.why,
            v => panic!("{v:?}"),
        };
        assert_eq!(why(&b, &p(action)), universal::OwnerWhy::NotAuthorized, "{task}");
        let buys = universal::UniversalBrief { task: "order dumplings".into(), ..b };
        assert_eq!(why(&buys, &p("dumplings")), universal::OwnerWhy::NoBudget);
    }
}
