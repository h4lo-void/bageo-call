// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tomorrow at ten", and the model sends the date of today: seen on simulated calls
//! early in the morning, when the UTC day is still the one before. Nothing is looked
//! up or set for a date the caller did not name.

use super::*;

struct Call {
    w: World,
    s: ApptSession,
    text: Arc<StdMutex<String>>,
}

impl Call {
    /// A call at `now` (local time).
    async fn at(now: &str) -> Self {
        Self::to(world("rw").await, now, "direct").await
    }

    async fn to(w: World, now: &str, accept: &str) -> Self {
        let mut rt = settings(accept);
        rt.shop_mode = false;
        rt.appointment_caller_changes = true;
        let s = w.call_with(&rt, CALLER).await;
        let text: Arc<StdMutex<String>> = Arc::default();
        s.book.follow(text.clone());
        let c = Self { w, s, text };
        c.it_is(now);
        c.s.book.book().began = parse_local(now);
        c.ai("Hello?");
        c
    }

    fn it_is(&self, now: &str) {
        let local = parse_local(now).unwrap().and_local_timezone(chrono::Local).unwrap();
        *self.s.clock.lock().unwrap() = Some(local.to_utc());
    }

    fn ai(&self, line: &str) {
        self.text.lock().unwrap().push_str(&format!("\n接聽：{line}"));
        self.s.book.book().talk.ai += 1;
    }

    fn caller(&self, line: &str) {
        self.text.lock().unwrap().push_str(&format!("\n對方：{line}"));
        let talk = {
            let mut b = self.s.book.book();
            b.talk.ai_at_caller = b.talk.ai;
            b.talk.caller += 1;
            b.talk
        };
        self.s.book.heard(line, &talk);
    }

    async fn runs(&self, name: &str, args: Value) -> Value {
        let talk = self.s.book.book().talk;
        self.s.run_tool_unless(&call_of(name, args), &AtomicBool::new(false), &talk).await
    }

    async fn checks(&self, start: &str) -> Value {
        self.runs(CHECK, json!({ "start": start })).await
    }

    async fn sets(&self, start: &str) -> Value {
        self.runs(PROPOSE, json!({ "start": start, "title": "Table", "confirmed_by_caller": true, "moves_earlier": false })).await
    }

    fn nothing_set(&self) -> bool {
        self.w.events().is_empty() && self.s.book.outcomes().is_empty()
    }
}

fn is_sent_back(v: &Value, right: &str) -> bool {
    v["error"] == "day_mismatch" && v["right_date"] == right && v["hint"].as_str().is_some_and(|h| h.contains(right) && !h.contains('{')) && v.get("say").is_none()
}

/// A Tuesday, at seven in the morning.
const NOW: &str = "2030-12-24T07:03";

/// The Spanish and the German call, and the same in other languages.
const TOMORROW: [&str; 10] = [
    "Entiendo, no se preocupe. Oiga, ¿podríamos reservar mesa para mañana a las 10? Muchas gracias por todo. Hasta luego.",
    "Alles klar. Dann hätte ich noch eine Bitte. Könnten Sie einen Tisch für morgen um 10 Uhr vormerken? Vielen Dank und auf Wiederhören.",
    "Puis-je réserver une table pour demain à 10 heures ?",
    "Posso reservar uma mesa para amanhã às 10?",
    "明天早上十點可以訂位嗎",
    "明天上午十点可以订位吗",
    "明日の10時に予約できますか",
    "내일 10시에 예약할 수 있을까요",
    "Could I book a table for tomorrow at ten?",
    "Можно забронировать столик на завтра на десять?",
];

#[tokio::test]
async fn tomorrow_is_never_looked_up_or_set_as_today() {
    for said in TOMORROW {
        let c = Call::at(NOW).await;
        c.caller(said);
        // Whatever it says of the day itself.
        for told in [None, Some("other"), Some("tomorrow"), Some("today")] {
            let v = c.runs(CHECK, json!({ "start": "2030-12-24T10:00", "weekday": "Tuesday", "day_said": told })).await;
            assert!(is_sent_back(&v, "2030-12-25"), "{said} {told:?}: {v}");
        }
        assert!(is_sent_back(&c.runs(CHECK, json!({ "date": "2030-12-24" })).await, "2030-12-25"), "{said}: the day alone");
        // It read the wrong date out all the same, and they said yes to that.
        c.ai(&format!("{}?", say_stamp("2030-12-24T10:00", Lang::En)));
        c.caller("Genau, perfekt. Yes, please.");
        let v = c.sets("2030-12-24T10:00").await;
        assert!(is_sent_back(&v, "2030-12-25") && c.nothing_set(), "{said}: {v}");

        let v = c.checks("2030-12-25T10:00").await;
        assert_eq!((&v["free"], v["day"].as_str(), v["weekday"].as_str()), (&json!(true), Some("tomorrow"), Some("Wednesday")), "{said}: {v}");
        c.ai(&format!("請問是要約{}嗎？", say_stamp("2030-12-25T10:00", Lang::ZhTw)));
        c.caller("對，沒錯。");
        assert_eq!(c.sets("2030-12-25T10:00").await["status"], "booked", "{said}");
        assert_eq!(c.w.events(), vec!["2030-12-25T10:00"], "{said}");
    }
}

/// In the evening of a place behind UTC it is a day too many.
#[tokio::test]
async fn nor_as_the_day_after_it() {
    for said in TOMORROW {
        let c = Call::at("2030-12-24T20:30").await;
        c.caller(said);
        assert!(is_sent_back(&c.checks("2030-12-26T10:00").await, "2030-12-25"), "{said}");
        assert!(c.checks("2030-12-25T10:00").await["free"] == true, "{said}");
    }
}

/// Words no list has: the model says how they named the day, and the program counts.
#[tokio::test]
async fn in_a_language_with_no_list_the_model_names_the_day_and_the_program_counts() {
    let c = Call::at(NOW).await;
    c.caller("Naweza kuweka meza kesho saa nne?");
    for (told, sent, right) in [("tomorrow", "2030-12-24T10:00", "2030-12-25"), ("day_after_tomorrow", "2030-12-25T10:00", "2030-12-26"), ("today", "2030-12-25T10:00", "2030-12-24")] {
        for name in [CHECK, PROPOSE] {
            let v = c.runs(name, json!({ "start": sent, "title": "Table", "confirmed_by_caller": false, "moves_earlier": false, "day_said": told })).await;
            assert!(is_sent_back(&v, right), "{name} {told}: {v}");
        }
    }
    assert!(c.nothing_set());
    assert_eq!(c.runs(CHECK, json!({ "start": "2030-12-25T10:00", "day_said": "tomorrow" })).await["free"], true);
    // The same on a call that does not look at the calendar.
    let mut rt = settings("hold");
    rt.appointment_calendar = false;
    let s = ApptSession::for_call(&rt, CALLER).unwrap();
    for name in [CHECK, PROPOSE] {
        let args = |start: &str| json!({ "start": start, "title": "Table", "confirmed_by_caller": false, "day_said": "tomorrow" });
        assert_eq!(s.run_tool(&call_of(name, args(&on(2, 10)))).await["error"], "day_mismatch", "{name}");
        assert_ne!(s.run_tool(&call_of(name, args(&on(1, 10)))).await["error"], "day_mismatch", "{name}");
    }
    for decl in [s.declarations(true, true), c.s.declarations(true, true)] {
        for f in decl[0]["functionDeclarations"].as_array().unwrap() {
            assert_eq!(f["parameters"]["properties"]["day_said"]["enum"], json!(["today", "tomorrow", "day_after_tomorrow", "other"]), "{f}");
        }
    }
}

/// The last day of a month and of a year, and the weekday that goes with it.
#[tokio::test]
async fn tomorrow_on_the_last_day_of_a_month_and_of_a_year() {
    for (now, right, weekday) in [("2030-12-31T07:00", "2031-01-01", "Wednesday"), ("2030-04-30T07:00", "2030-05-01", "Wednesday"), ("2031-02-28T07:00", "2031-03-01", "Saturday"), ("2032-02-28T07:00", "2032-02-29", "Sunday")] {
        for said in ["¿Mañana a las 10?", "Morgen um 10 Uhr?", "明天十點可以嗎"] {
            let c = Call::at(now).await;
            c.caller(said);
            assert!(is_sent_back(&c.checks(&format!("{}T10:00", &now[..10])).await, right), "{now} {said}");
            let v = c.checks(&format!("{right}T10:00")).await;
            assert_eq!((&v["free"], v["weekday"].as_str(), v["day"].as_str()), (&json!(true), Some(weekday), Some("tomorrow")), "{now} {said}: {v}");
        }
    }
}

/// Said before midnight and worked out after it: the day it was when they said it counts.
#[tokio::test(start_paused = true)]
async fn said_before_midnight_it_is_counted_from_then() {
    let c = Call::at("2030-12-31T23:58").await;
    c.caller("Tomorrow at ten, please");
    tokio::time::advance(Duration::from_secs(300)).await;
    c.it_is("2031-01-01T00:03");
    let v = c.runs(CHECK, json!({ "start": "2031-01-02T10:00", "day_said": "tomorrow" })).await;
    assert!(is_sent_back(&v, "2031-01-01"), "{v}");
    let v = c.runs(CHECK, json!({ "start": "2031-01-01T10:00", "day_said": "tomorrow" })).await;
    assert_ne!(v["error"], "day_mismatch", "{v}");
    // Said after it, it is the next one.
    c.ai("Hello?");
    c.caller("I mean tomorrow at eleven");
    assert!(is_sent_back(&c.checks("2031-01-01T11:00").await, "2031-01-02"));
}

/// A date or a weekday they name themselves goes as it did, today's too.
#[tokio::test]
async fn a_day_they_name_themselves_is_taken_as_it_is() {
    for (said, start) in [
        ("el 24 a las 10", "2030-12-24T10:00"), ("Dienstag, den 24. Dezember um 10 Uhr", "2030-12-24T10:00"), ("禮拜二早上十點", "2030-12-24T10:00"), ("Friday at ten", "2030-12-27T10:00"), ("27日の10時", "2030-12-27T10:00"),
        ("next Friday at ten", "2030-12-27T10:00"), ("a las diez de la mañana", "2030-12-24T10:00"), ("Guten Morgen, haben Sie um zehn etwas frei?", "2030-12-24T10:00"), ("hoy a las 10", "2030-12-24T10:00"),
        // Tomorrow it is not to be.
        ("明天不行，十點有空嗎", "2030-12-26T10:00"), ("Tomorrow doesn't work for me", "2030-12-26T10:00"), ("明日はちょっと無理です", "2030-12-26T10:00"),
    ] {
        let c = Call::at(NOW).await;
        c.caller(said);
        assert_eq!(c.checks(start).await["free"], true, "{said}");
    }
}

/// They asked for tomorrow and went over to another day.
#[tokio::test]
async fn a_day_the_two_of_them_went_over_to_is_no_mistake() {
    // One the calendar offered.
    let c = Call::at(NOW).await;
    c.w.taken("2030-12-25T00:00", "2030-12-26T00:00");
    c.caller("¿Mañana a las 10?");
    let v = c.checks("2030-12-25T10:00").await;
    assert_eq!(v["free"], false, "{v}");
    let other = starts(&v["alternatives"]).into_iter().find(|s| !s.starts_with("2030-12-25")).unwrap();
    c.ai("Mañana no puede ser.");
    c.caller("Vale, el otro");
    assert_ne!(c.checks(&other).await["error"], "day_mismatch");

    // Today, by its word.
    let c = Call::at(NOW).await;
    c.caller("Morgen um 10 Uhr?");
    c.ai("Morgen geht es leider nicht. Ginge es heute um 14 Uhr?");
    c.caller("Ja, das passt.");
    assert_eq!(c.checks("2030-12-24T14:00").await["free"], true);

    // Another day the AI came up with: asked for once, in full.
    let c = Call::at(NOW).await;
    c.caller("Tomorrow at ten?");
    c.ai("How about Friday at ten?");
    c.caller("Sure");
    assert!(is_sent_back(&c.checks("2030-12-27T10:00").await, "2030-12-25"));
    assert!(is_sent_back(&c.checks("2030-12-27T10:00").await, "2030-12-25"), "not by asking twice");
    c.ai(&format!("{}?", say_stamp("2030-12-27T10:00", Lang::En)));
    c.caller("Yes");
    assert_eq!(c.checks("2030-12-27T10:00").await["free"], true);
}

/// "My appointment tomorrow": the day of the one they have says nothing of the new one.
#[tokio::test]
async fn the_day_of_the_one_they_have_is_not_the_new_one() {
    let w = world("rw").await;
    w.had("direct", &on(4, 10), "Alex").await;
    let c = Call::to(w, &on(3, 7), "direct").await;
    c.caller("I'd like to reschedule my appointment tomorrow");
    c.ai("To when?");
    c.caller("Two days later, at one");
    let v = c.runs(MANAGE, json!({ "action": "reschedule", "new_start": on(6, 13), "day_said": "other", "confirmed_by_caller": false })).await;
    assert_eq!((v["error"].as_str(), v["start"].as_str()), (None, Some(on(6, 13).as_str())), "{v}");
    let v = c.runs(MANAGE, json!({ "action": "reschedule", "new_start": on(6, 13), "day_said": "day_after_tomorrow", "confirmed_by_caller": false })).await;
    assert_eq!(v["error"], "day_mismatch", "{v}");
}

/// (their wish, the AI's question, a yes with a day in it that is not the one they want).
/// The time they want is Friday the 27th at ten.
const YES_AND_A_DAY: [(&str, &str, &str); 30] = [
    ("我想約12月27號禮拜五早上十點。", "請問是要約12月27號（週五）上午10點嗎？", "對，沒錯，今天謝謝你。"),
    ("我想約12月27號禮拜五早上十點。", "請問是要約12月27號（週五）上午10點嗎？", "對，沒錯，那我明天再打來跟你說人數。"),
    ("我想約12月27號禮拜五早上十點。", "請問是要約12月27號（週五）上午10點嗎？", "對。請問你們今天開到幾點？"),
    ("我想约12月27号礼拜五早上十点。", "请问是要约12月27号（周五）上午10点吗？", "对，没错，今天谢谢你。"),
    ("12月27日金曜日の午前10時に予約したいのですが。", "12月27日金曜日の午前10時でよろしいでしょうか。", "はい、それでお願いします。今日はありがとうございました。"),
    ("12月27日金曜日の午前10時に予約したいのですが。", "12月27日金曜日の午前10時でよろしいでしょうか。", "はい、それでお願いします。今日は何時まで営業していますか。"),
    ("I'd like to book Friday, December 27 at 10 a.m.", "So that's Friday, December 27 at 10:00 a.m., correct?", "Yes, that's right. Thanks for your help today."),
    ("I'd like to book Friday, December 27 at 10 a.m.", "So that's Friday, December 27 at 10:00 a.m., correct?", "Yes, that's right. I'll call again tomorrow with the headcount."),
    ("I'd like to book Friday, December 27 at 10 a.m.", "So that's Friday, December 27 at 10:00 a.m., correct?", "Yes, that's right. How late are you open today?"),
    ("12월 27일 금요일 오전 10시에 예약하고 싶어요.", "12월 27일 금요일 오전 10시 맞으실까요?", "네, 맞아요. 오늘 감사합니다."),
    ("12월 27일 금요일 오전 10시에 예약하고 싶어요.", "12월 27일 금요일 오전 10시 맞으실까요?", "네, 맞아요. 내일 다시 전화드릴게요."),
    ("Quiero reservar el viernes 27 de diciembre a las 10 de la mañana.", "¿Entonces el viernes 27 de diciembre a las 10:00 de la mañana, correcto?", "Sí, correcto. Gracias por su ayuda hoy."),
    ("Quiero reservar el viernes 27 de diciembre a las 10 de la mañana.", "¿Entonces el viernes 27 de diciembre a las 10:00 de la mañana, correcto?", "Sí, correcto. Mañana vuelvo a llamar."),
    ("Je voudrais réserver le vendredi 27 décembre à 10 heures.", "Donc le vendredi 27 décembre à 10 h 00, c'est bien ça ?", "Oui, c'est ça. Merci pour votre aide aujourd'hui."),
    ("Je voudrais réserver le vendredi 27 décembre à 10 heures.", "Donc le vendredi 27 décembre à 10 h 00, c'est bien ça ?", "Oui, c'est ça. Je vous rappelle demain."),
    ("Ich möchte am Freitag, den 27. Dezember um 10 Uhr reservieren.", "Also Freitag, der 27. Dezember um 10:00 Uhr, richtig?", "Ja, genau. Danke für Ihre Hilfe heute."),
    ("Ich möchte am Freitag, den 27. Dezember um 10 Uhr reservieren.", "Also Freitag, der 27. Dezember um 10:00 Uhr, richtig?", "Ja, genau. Ich melde mich morgen noch mal."),
    ("Quero reservar sexta-feira, 27 de dezembro, às 10 horas.", "Então sexta-feira, 27 de dezembro, às 10:00, certo?", "Sim, isso mesmo. Obrigado pela ajuda hoje."),
    ("Quero reservar sexta-feira, 27 de dezembro, às 10 horas.", "Então sexta-feira, 27 de dezembro, às 10:00, certo?", "Sim, isso mesmo. Amanhã eu ligo de novo."),
    ("ขอจองวันศุกร์ที่ 27 ธันวาคม 10 โมงครับ", "จองวันศุกร์ที่ 27 ธันวาคม 10 โมงเช้า ใช่ไหมคะ", "ใช่ครับ วันนี้ขอบคุณครับ"),
    ("ขอจองวันศุกร์ที่ 27 ธันวาคม 10 โมงครับ", "จองวันศุกร์ที่ 27 ธันวาคม 10 โมงเช้า ใช่ไหมคะ", "ใช่ครับ พรุ่งนี้จะโทรมาใหม่ครับ"),
    ("Tôi muốn đặt lịch thứ sáu ngày 27 tháng 12 lúc 10 giờ.", "Dạ, vậy là thứ sáu ngày 27 tháng 12, lúc 10 giờ sáng đúng không ạ?", "Dạ đúng rồi. Cảm ơn anh hôm nay."),
    ("Tôi muốn đặt lịch thứ sáu ngày 27 tháng 12 lúc 10 giờ.", "Dạ, vậy là thứ sáu ngày 27 tháng 12, lúc 10 giờ sáng đúng không ạ?", "Dạ đúng rồi. Ngày mai tôi gọi lại."),
    ("Saya mau booking hari Jumat tanggal 27 Desember jam 10.", "Jadi hari Jumat tanggal 27 Desember jam 10 pagi, betul?", "Iya, betul. Terima kasih untuk hari ini."),
    ("Saya mau booking hari Jumat tanggal 27 Desember jam 10.", "Jadi hari Jumat tanggal 27 Desember jam 10 pagi, betul?", "Iya, betul. Besok saya telepon lagi."),
    ("عايز أحجز يوم الجمعة 27 ديسمبر الساعة 10 الصبح", "يعني يوم الجمعة 27 ديسمبر الساعة 10 الصبح، صح؟", "أيوه، صح. شكرا على مساعدتك النهارده."),
    ("عايز أحجز يوم الجمعة 27 ديسمبر الساعة 10 الصبح", "يعني يوم الجمعة 27 ديسمبر الساعة 10 الصبح، صح؟", "أيوه، صح. هتصل بكرة تاني."),
    ("ขอจองวันศุกร์ที่ 27 ธันวาคม 10 โมงครับ", "จองวันศุกร์ที่ 27 ธันวาคม 10 โมงเช้า ใช่ไหมคะ", "ใช่ครับ. วันนี้ร้านเปิดถึงกี่โมงครับ"),
    ("Saya mau booking hari Jumat tanggal 27 Desember jam 10.", "Jadi hari Jumat tanggal 27 Desember jam 10 pagi, betul?", "Iya, betul. Hari ini buka sampai jam berapa?"),
    ("Tôi muốn đặt lịch thứ sáu ngày 27 tháng 12 lúc 10 giờ.", "Dạ, vậy là thứ sáu ngày 27 tháng 12, lúc 10 giờ sáng đúng không ạ?", "Dạ đúng rồi. Hôm nay bên mình mở cửa đến mấy giờ?"),
];

/// They had said yes to the whole date: "thanks for today", "I'll call again tomorrow"
/// take nothing back, on the call and after it.
#[tokio::test]
async fn a_day_of_something_else_does_not_undo_the_one_they_agreed_to() {
    let at = "2030-12-27T10:00";
    let mut wrong = Vec::new();
    for (wish, question, yes) in YES_AND_A_DAY {
        let c = Call::at(NOW).await;
        c.caller(wish);
        let v = c.runs(CHECK, json!({ "start": at, "day_said": "other" })).await;
        assert_eq!(v["free"], true, "{wish}: {v}");
        c.ai(question);
        c.caller(yes);
        let v = c.sets(at).await;
        if v["status"] != "booked" || c.w.events() != vec![at] {
            wrong.push(format!("{yes}: {v}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same when they are gone before the model comes with it: nothing is left to ask, and
/// the time is not free for another caller.
#[tokio::test]
async fn nor_once_they_are_gone() {
    let at = on(3, 10);
    for yes in ["對，沒錯，今天謝謝你。", "對。請問你們今天開到幾點？"] {
        let mut rt = settings("direct");
        rt.shop_mode = false;
        let w = world("rw").await;
        let s = w.call_with(&rt, CALLER).await;
        let c = Call { w, s, text: Arc::default() };
        c.s.book.follow(c.text.clone());
        let when = say_stamp(&at, Lang::ZhTw);
        c.caller(&format!("我想約{when}。"));
        assert_eq!(c.checks(&at).await["free"], true);
        c.ai(&format!("請問是要約{when}嗎？"));
        c.caller(yes);
        c.s.book.finish_agreed().await;
        assert_eq!(c.w.events(), vec![at.clone()], "{yes}: {:?}", c.s.book.outcomes());
        let other = c.w.call_with(&settings("direct"), "0912000002").await;
        assert_eq!(check(&other, json!({ "start": at })).await["free"], false, "{yes}");
    }
}

/// Friday it is to be, and tomorrow is for something else: the model is not sent there.
#[tokio::test]
async fn it_is_not_sent_to_the_day_of_something_else() {
    for (wish, later) in [
        ("我想約12月27號禮拜五早上十點。", "那天下午兩點也可以嗎？我明天要先跟我先生確認一下。"),
        ("我想約12月27號禮拜五早上十點。", "那天下午兩點也可以嗎我明天要先跟我先生確認一下"),
        ("I'd like Friday the 27th at ten.", "Is two in the afternoon free as well? I have to ask my husband tomorrow first."),
        ("27日の金曜日10時に予約したいのですが。", "午後2時も空いていますか。明日は主人に聞いてみます。"),
        ("27일 금요일 10시에 예약하고 싶어요.", "오후 2시도 되나요? 내일 남편한테 물어볼게요."),
        ("Quiero reservar el viernes 27 a las 10.", "¿Y a las dos de la tarde? Mañana tengo que hablar con mi marido."),
        ("Je voudrais réserver vendredi 27 à 10 heures.", "Et à 14 heures ? Demain je dois en parler à mon mari."),
        ("Ich möchte am Freitag, den 27. um 10 Uhr kommen.", "Ginge auch 14 Uhr? Morgen muss ich erst meinen Mann fragen."),
        ("Quero marcar na sexta-feira, dia 27, às 10.", "E às 14 horas? Amanhã preciso falar com meu marido."),
        ("ขอจองวันศุกร์ที่ 27 10 โมงครับ", "บ่ายสองได้ไหม พรุ่งนี้ต้องถามสามีก่อน"),
        ("Tôi muốn đặt thứ sáu ngày 27 lúc 10 giờ.", "Hai giờ chiều được không? Ngày mai tôi phải hỏi chồng trước."),
        ("Saya mau hari Jumat tanggal 27 jam 10.", "Jam 2 siang bisa? Besok saya harus tanya suami dulu."),
        ("عايز يوم الجمعة 27 الساعة 10", "ينفع الساعة 2؟ بكرة لازم أسأل جوزي الأول"),
    ] {
        let c = Call::at(NOW).await;
        c.caller(wish);
        assert_eq!(c.checks("2030-12-27T10:00").await["free"], true, "{wish}");
        c.ai("...");
        c.caller(later);
        let v = c.runs(CHECK, json!({ "start": "2030-12-27T14:00", "day_said": "other" })).await;
        assert_eq!(v["free"], true, "{later}: {v}");
    }
}

/// "I'm calling today to book", and then only an hour.
#[tokio::test]
async fn the_day_they_call_on_is_not_the_day_they_want() {
    for (first, then) in [
        ("你好，我今天打來是想預約剪頭髮。", "早上十點可以嗎？"), ("Hi, I'm calling today to book a haircut.", "Ten in the morning?"), ("今日は予約したくてお電話しました。", "午前10時は空いていますか。"), ("오늘 전화드린 건 예약 때문인데요.", "오전 10시 돼요?"), ("Hola, llamo hoy para reservar.", "¿A las diez de la mañana?"),
        ("Bonjour, j'appelle aujourd'hui pour réserver.", "À dix heures ?"), ("Guten Tag, ich rufe heute an, weil ich einen Termin brauche.", "Um zehn Uhr?"), ("Oi, estou ligando hoje para marcar.", "Às dez da manhã?"), ("วันนี้โทรมาจองคิวครับ", "10 โมงได้ไหมครับ"), ("Hôm nay tôi gọi để đặt lịch.", "10 giờ sáng được không?"),
        ("Hari ini saya telepon untuk booking.", "Jam 10 pagi bisa?"), ("بتصل النهارده علشان أحجز", "الساعة 10 الصبح ينفع؟"),
    ] {
        let c = Call::at(NOW).await;
        c.caller(first);
        c.ai("...");
        c.caller(then);
        for told in ["other", "tomorrow"] {
            let v = c.runs(CHECK, json!({ "start": "2030-12-25T10:00", "day_said": told })).await;
            assert_eq!(v["free"], true, "{first} {told}: {v}");
        }
    }
}

/// Settled on Friday, and then they want it tomorrow: neither Friday nor today is taken.
#[tokio::test]
async fn gone_over_to_tomorrow_it_is_tomorrow() {
    let mut wrong = Vec::new();
    for said in [
        "還是改到明天好了", "那明天呢？", "明天十點可以嗎？", "改成明天可以吗", "Could we make it tomorrow instead?", "Actually, tomorrow works better.", "やっぱり明日でお願いします", "내일로 바꿔 주세요", "Mejor mañana.", "Plutôt demain, si possible.", "Lieber morgen.", "Melhor amanhã.", "เปลี่ยนเป็นพรุ่งนี้ได้ไหม", "Đổi sang ngày mai được không?",
        "Pindah ke besok saja", "خليها بكرة", "今天謝謝你，那改到明天十點",
    ] {
        let c = Call::at(NOW).await;
        c.caller("Friday the 27th at ten, please. 27號禮拜五十點。");
        assert_eq!(c.checks("2030-12-27T10:00").await["free"], true);
        c.ai(&format!("{}?", say_stamp("2030-12-27T10:00", Lang::En)));
        c.caller(said);
        for sent in ["2030-12-27T10:00", "2030-12-24T10:00"] {
            if !is_sent_back(&c.checks(sent).await, "2030-12-25") {
                wrong.push(format!("{said} {sent}"));
            }
        }
        assert_eq!(c.checks("2030-12-25T10:00").await["free"], true, "{said}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What only may be about something else still counts where no other day was settled.
#[tokio::test]
async fn with_no_other_day_tomorrow_is_tomorrow() {
    for said in ["我明天要帶小孩過去看診", "你們明天有開嗎？十點可以嗎？", "Are you open tomorrow? Could I come at ten?", "Mañana tengo que ir con mi hijo. ¿A las diez?", "明日は子供を連れて行きたいです。10時に"] {
        let c = Call::at(NOW).await;
        c.caller(said);
        assert!(is_sent_back(&c.checks("2030-12-24T10:00").await, "2030-12-25"), "{said}");
        // Nor is the wrong date settled by being read out.
        c.ai(&format!("{}?", say_stamp("2030-12-24T10:00", Lang::En)));
        c.caller("Yes, thanks for your help today.");
        assert!(is_sent_back(&c.sets("2030-12-24T10:00").await, "2030-12-25") && c.nothing_set(), "{said}");
    }
}

/// Friday the 27th at ten, the AI's question about it, and their yes.
const FRIDAY: [(&str, &str, &str); 13] = [
    ("我想約12月27號禮拜五早上十點。", "請問是要約12月27號（週五）上午10點嗎？", "對，就那天。"),
    ("我想约12月27号礼拜五早上十点。", "请问是要约12月27号（周五）上午10点吗？", "对，就那天。"),
    ("12月27日金曜日の午前10時に予約したいのですが。", "12月27日金曜日の午前10時でよろしいでしょうか。", "はい、それでお願いします。"),
    ("I'd like to book Friday, December 27 at 10 a.m.", "So that's Friday, December 27 at 10:00 a.m., correct?", "Yes, that's right."),
    ("12월 27일 금요일 오전 10시에 예약하고 싶어요.", "12월 27일 금요일 오전 10시 맞으실까요?", "네, 맞아요."),
    ("Quiero reservar el viernes 27 de diciembre a las 10 de la mañana.", "¿Entonces el viernes 27 de diciembre a las 10:00 de la mañana, correcto?", "Sí, correcto."),
    ("Je voudrais réserver le vendredi 27 décembre à 10 heures.", "Donc le vendredi 27 décembre à 10 h 00, c'est bien ça ?", "Oui, c'est ça."),
    ("Ich möchte am Freitag, den 27. Dezember um 10 Uhr reservieren.", "Also Freitag, der 27. Dezember um 10:00 Uhr, richtig?", "Ja, genau."),
    ("Quero reservar sexta-feira, 27 de dezembro, às 10 horas.", "Então sexta-feira, 27 de dezembro, às 10:00, certo?", "Sim, isso mesmo."),
    ("ขอจองวันศุกร์ที่ 27 ธันวาคม 10 โมงครับ", "จองวันศุกร์ที่ 27 ธันวาคม 10 โมงเช้า ใช่ไหมคะ", "ใช่ครับ"),
    ("Tôi muốn đặt lịch thứ sáu ngày 27 tháng 12 lúc 10 giờ.", "Dạ, vậy là thứ sáu ngày 27 tháng 12, lúc 10 giờ sáng đúng không ạ?", "Dạ đúng rồi."),
    ("Saya mau booking hari Jumat tanggal 27 Desember jam 10.", "Jadi hari Jumat tanggal 27 Desember jam 10 pagi, betul?", "Iya, betul."),
    ("عايز أحجز يوم الجمعة 27 ديسمبر الساعة 10 الصبح", "يعني يوم الجمعة 27 ديسمبر الساعة 10 الصبح، صح؟", "أيوه، صح."),
];

/// The call in the language `n` of these, as far as their yes; `looked`: the calendar was
/// asked before the AI did.
async fn settled_on_friday(n: usize, looked: bool) -> Call {
    let (wish, question, yes) = FRIDAY[n];
    let c = Call::at(NOW).await;
    c.caller(wish);
    if looked {
        assert_eq!(c.runs(CHECK, json!({ "start": "2030-12-27T10:00", "day_said": "other" })).await["free"], true, "{wish}");
    }
    c.ai(question);
    c.caller(yes);
    c
}

/// "I may come again next week" names no day: the one they agreed to is still the one.
#[tokio::test]
async fn next_week_does_not_hide_the_day_they_agreed_to() {
    let mut wrong = Vec::new();
    for (n, (again, asks)) in [
        ("我下週也可能再來一趟。", "你們今天打烊了嗎？"), ("我下周也可能再来一趟。", "你们今天打烊了吗？"), ("来週もまた伺うかもしれません。", "今日はもう閉店しましたか。"), ("I may come again next week as well.", "Are you closed already today?"), ("다음 주에도 또 갈지 몰라요.", "오늘 영업 끝났어요?"),
        ("La semana que viene quizá vuelva también.", "¿Ya han cerrado hoy?"), ("Je reviendrai peut-être la semaine prochaine aussi.", "Vous êtes déjà fermés aujourd'hui ?"), ("Nächste Woche komme ich vielleicht auch noch mal.", "Haben Sie heute schon geschlossen?"),
        ("Semana que vem talvez eu volte também.", "Vocês já fecharam hoje?"), ("อาทิตย์หน้าผมอาจจะมาอีก", "วันนี้ร้านปิดแล้วหรือยังครับ"), ("Tuần sau có thể tôi lại đến nữa.", "Hôm nay bên mình đóng cửa chưa ạ?"), ("Minggu depan mungkin saya datang lagi.", "Hari ini sudah tutup?"),
        ("الأسبوع الجاي ممكن أجي تاني.", "إنتو قفلتوا النهارده؟"),
    ]
    .into_iter()
    .enumerate()
    {
        for told in ["other", "today"] {
            let c = settled_on_friday(n, true).await;
            c.ai("...");
            c.caller(again);
            c.ai("...");
            c.caller(asks);
            let v = c.runs(CHECK, json!({ "start": "2030-12-27T10:00", "day_said": told })).await;
            if v["free"] != true {
                wrong.push(format!("{asks} {told}: {v}"));
            }
        }
    }
    // Next month, and a wish for some time next week.
    for again in ["下個月我媽媽也要來。", "I'm away next month.", "那改到下週可以嗎？"] {
        let c = settled_on_friday(0, true).await;
        c.ai("...");
        c.caller(again);
        c.ai("...");
        c.caller("你們今天打烊了嗎？");
        let v = c.runs(CHECK, json!({ "start": "2030-12-27T10:00", "day_said": "other" })).await;
        if v["free"] != true {
            wrong.push(format!("{again}: {v}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Another day they named since is another day.
#[tokio::test]
async fn but_another_day_since_does() {
    let mut wrong = Vec::new();
    for since in ["還是禮拜四好了。", "Thursday would be better.", "やっぱり木曜日にしてください。", "Mejor el jueves.", "明天比較好。", "Lieber morgen."] {
        let c = settled_on_friday(0, true).await;
        c.ai("...");
        c.caller(since);
        c.ai("...");
        c.caller("我下週也可能再來一趟。");
        c.ai("...");
        c.caller("你們今天打烊了嗎？");
        let v = c.runs(CHECK, json!({ "start": "2030-12-27T10:00", "day_said": "other" })).await;
        if v["error"] != "day_mismatch" {
            wrong.push(format!("{since}: {v}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "Tomorrow at ten, I'm just letting you know today": tomorrow is the day.
#[tokio::test]
async fn of_two_days_the_one_with_the_hour_counts() {
    let mut wrong = Vec::new();
    for said in [
        "明天早上十點可以嗎，今天先跟你說一聲。", "今天先跟你說一聲，明天早上十點可以嗎？", "明天早上十点可以吗，今天先跟你说一声。", "明日の朝10時は空いていますか。今日は先にお伝えしておきます。", "Would tomorrow at ten work? I'm just letting you know today.", "내일 오전 10시 돼요? 오늘은 미리 말씀드리는 거예요.",
        "¿Puede ser mañana a las 10? Hoy solo le aviso.", "Demain à 10 heures, c'est possible ? Aujourd'hui je vous préviens juste.", "Geht es morgen um 10 Uhr? Heute sage ich nur kurz Bescheid.", "Pode ser amanhã às 10? Hoje só estou avisando.", "พรุ่งนี้ 10 โมงได้ไหมครับ วันนี้แจ้งไว้ก่อน",
        "Ngày mai 10 giờ được không, hôm nay tôi báo trước thôi.", "Besok jam 10 bisa? Hari ini saya cuma memberi tahu dulu.", "بكرة الساعة 10 الصبح ينفع؟ النهارده بس ببلغكم بدري",
        // The day it is moved to or booked for, without an hour.
        "幫我改到明天，今天先跟你說一聲。", "我想約在明天，今天先跟你說一聲。", "明日に変更してください。今日は先にお伝えしておきます。", "Please move it to tomorrow, I'm just letting you know today.", "내일로 바꿔 주세요. 오늘은 미리 말씀드리는 거예요.", "Quiero reservar para mañana, hoy solo le aviso.",
        "Je voudrais réserver pour demain, aujourd'hui je vous préviens juste.", "Verschieben Sie es auf morgen, heute sage ich nur kurz Bescheid.", "Quero marcar para amanhã, hoje só estou avisando.", "เลื่อนไปพรุ่งนี้, วันนี้แจ้งไว้ก่อนครับ", "Đổi sang ngày mai, hôm nay tôi báo trước thôi.", "Pindah ke besok, hari ini saya cuma memberi tahu dulu.",
        "غير الموعد لبكرة، النهارده بس ببلغكم بدري",
        // Noon, said as a word.
        "明日の正午でいいですか。今日は聞いておくだけです。", "내일 정오 돼요? 오늘은 미리 여쭤보는 거예요.", "明天中午可以嗎？今天先跟你說一聲。", "Would tomorrow at noon work? I'm just letting you know today.", "¿Puede ser mañana al mediodía? Hoy solo le aviso.", "Demain à midi, c'est possible ? Aujourd'hui je vous préviens juste.", "Pode ser amanhã ao meio-dia? Hoje só estou avisando.",
        // Said without a stop, and other things about today.
        "明天早上十點今天先跟你說一聲", "明天早上十點可以嗎？你們今天開到九點嗎？", "Tomorrow at ten, please. How late are you open today?", "Tomorrow at ten I just wanted to let you know today", "今天太突然了不好意思，明天早上十點可以嗎？", "I know today is short notice, but could I come tomorrow at ten?",
    ] {
        for told in ["today", "other"] {
            let c = Call::at(NOW).await;
            c.caller(said);
            let v = c.runs(CHECK, json!({ "start": "2030-12-24T10:00", "day_said": told })).await;
            if !is_sent_back(&v, "2030-12-25") {
                wrong.push(format!("{said} {told}: {v}"));
            }
            let v = c.runs(CHECK, json!({ "start": "2030-12-25T10:00", "day_said": "tomorrow" })).await;
            if v["free"] != true {
                wrong.push(format!("{said}: {v}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Two days they weigh against each other are the model's to tell apart, and so is one that
/// is turned down.
#[tokio::test]
async fn of_two_days_they_compare_neither_is_taken() {
    let mut wrong = Vec::new();
    for said in [
        "明天十點還是今天十點？", "明天十点还是今天十点？", "明日の10時か今日の10時は空いていますか。", "Tomorrow at ten, or today at ten?", "내일 10시나 오늘 10시 돼요?", "¿Mañana a las 10 o hoy a las 10?", "Demain à 10 heures ou aujourd'hui à 10 heures ?", "Morgen um 10 Uhr oder heute um 10 Uhr?", "Amanhã às 10 ou hoje às 10?",
        "พรุ่งนี้ 10 โมงหรือวันนี้ 10 โมงครับ", "Ngày mai 10 giờ hay hôm nay 10 giờ?", "Besok jam 10 atau hari ini jam 10?", "بكرة الساعة 10 ولا النهارده الساعة 10؟",
        // Only one of them with an hour.
        "Tomorrow at ten, or maybe today", "明天十點，或者今天也可以", "今天晚一點還是明天十點", "Mañana a las diez, o quizá hoy", "Morgen um zehn, vielleicht auch heute", "明日の10時、または今日でもいいです", "Demain à dix heures, ou peut-être aujourd'hui", "내일 10시, 아니면 오늘요", "Besok jam 10, atau mungkin hari ini", "Ngày mai 10 giờ, hoặc hôm nay",
        // Tomorrow at ten it is not to be.
        "明天十點不行，我今天先跟你說一聲。", "Tomorrow at ten doesn't work, I'm just letting you know today.",
    ] {
        for (start, told) in [("2030-12-24T10:00", "today"), ("2030-12-26T10:00", "other")] {
            let c = Call::at(NOW).await;
            c.caller(said);
            let v = c.runs(CHECK, json!({ "start": start, "day_said": told })).await;
            if v["free"] != true {
                wrong.push(format!("{said} {start}: {v}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "I'd like to book a table today", and then only an hour: today is when they ask.
#[tokio::test]
async fn wanting_to_book_today_is_not_wanting_today() {
    let mut wrong = Vec::new();
    for (first, then) in [
        ("你好，我今天想約個位子。", "早上十點可以嗎？"), ("你好，我今天想约个位子。", "早上十点可以吗？"), ("我今天要預約剪頭髮。", "十點有空嗎？"), ("今天，我想訂個位子。", "早上十點可以嗎？"), ("今日は席を予約したいのですが。", "午前10時は空いていますか。"), ("今日、予約をお願いしたいんですけど。", "午前10時は空いていますか。"),
        ("Hi, I'd like to book a table today.", "Ten in the morning?"), ("Good morning, today I'm looking to make a reservation.", "Ten in the morning?"), ("안녕하세요, 오늘 자리를 예약하고 싶은데요.", "오전 10시 돼요?"), ("오늘 예약 좀 하려고요.", "오전 10시 돼요?"), ("Hola, hoy quiero reservar una mesa.", "¿A las diez de la mañana?"),
        ("Hola, quería pedir una cita hoy.", "¿A las diez de la mañana?"), ("Bonjour, je voudrais réserver une table aujourd'hui.", "À dix heures ?"), ("Aujourd'hui j'aimerais prendre rendez-vous.", "À dix heures ?"), ("Guten Morgen, ich möchte heute einen Tisch reservieren.", "Um zehn Uhr?"), ("Oi, hoje eu queria marcar um horário.", "Às dez da manhã?"),
        ("สวัสดีครับ วันนี้อยากจองโต๊ะครับ", "10 โมงได้ไหมครับ"), ("Chào em, hôm nay anh muốn đặt bàn.", "10 giờ sáng được không?"), ("Halo, hari ini saya mau pesan meja.", "Jam 10 pagi bisa?"), ("مرحبا، النهارده عايز أحجز طاولة", "الساعة 10 الصبح ينفع؟"),
    ] {
        let c = Call::at(NOW).await;
        c.caller(first);
        c.ai("...");
        c.caller(then);
        // Today it may be as well.
        for (start, told) in [("2030-12-25T10:00", "tomorrow"), ("2030-12-25T10:00", "other"), ("2030-12-24T10:00", "today")] {
            let v = c.runs(CHECK, json!({ "start": start, "day_said": told })).await;
            if v["free"] != true {
                wrong.push(format!("{first} {start} {told}: {v}"));
            }
        }
    }
    // The day they want is there beside it.
    for said in ["我今天想約個位子，明天早上十點。", "我今天想約明天的位子。", "I'd like to book a table today, for tomorrow at ten.", "Hoy quiero reservar una mesa para mañana.", "今日は明日の10時に席を予約したいんです。", "오늘 예약하고 싶은데 내일로요."] {
        let c = Call::at(NOW).await;
        c.caller(said);
        let v = c.runs(CHECK, json!({ "start": "2030-12-24T10:00", "day_said": "today" })).await;
        if !is_sent_back(&v, "2030-12-25") {
            wrong.push(format!("{said}: {v}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "I'd like to book for today", "is there a table today?": that is the day they want.
#[tokio::test]
async fn booking_for_today_is_wanting_today() {
    let mut wrong = Vec::new();
    for said in [
        "我想約今天。", "今天還有位子嗎？", "今天可以約嗎？", "我今天下午想約個位子。", "今晚想訂位。", "我今天想約個位子，早上十點。", "今天想約幾點都可以。", "我想约今天。", "今天还有位子吗？", "今日の予約をしたいのですが。", "今日は空いていますか。", "今日の午後に予約したいです。", "I'd like to book for today.", "Do you have a table today?",
        "I'd like to book a table this evening, today.", "I'd like to book a table today at ten.", "오늘로 예약하고 싶어요.", "오늘 자리 있나요?", "Quiero reservar para hoy.", "¿Tienen mesa hoy?", "Hoy por la tarde quiero reservar una mesa.", "Je voudrais réserver pour aujourd'hui.", "Vous avez une table aujourd'hui ?", "Ich möchte für heute reservieren.",
        "Haben Sie heute noch einen Tisch frei?", "Ich möchte heute Nachmittag einen Tisch reservieren.", "Quero reservar para hoje.", "Tem mesa hoje?", "อยากจองวันนี้ครับ", "วันนี้มีโต๊ะว่างไหมครับ", "Tôi muốn đặt cho hôm nay.", "Hôm nay còn bàn không?", "Saya mau pesan untuk hari ini.", "Hari ini ada meja kosong?", "عايز أحجز ليوم النهارده", "في طاولة فاضية النهارده؟",
    ] {
        let c = Call::at(NOW).await;
        c.caller(said);
        c.ai("...");
        c.caller("OK");
        for told in ["tomorrow", "other"] {
            let v = c.runs(CHECK, json!({ "start": "2030-12-25T10:00", "day_said": told })).await;
            if !is_sent_back(&v, "2030-12-24") {
                wrong.push(format!("{said} {told}: {v}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// In the languages of [`FRIDAY`]: another hour on that day, and their family they will
/// tell tomorrow.
const TELLS_THEM_TOMORROW: [&str; 13] = [
    "那天下午兩點可以的話，我明天再跟家裡說一聲就好。", "那天下午两点可以的话，我明天再跟家里说一声就好。", "その日の午後2時が大丈夫なら、明日家族に伝えておきます。", "If two in the afternoon works that day, I'll just tell my family tomorrow.", "그날 오후 2시가 되면 내일 가족한테 말해 둘게요.",
    "Si ese día a las dos de la tarde se puede, mañana se lo digo a mi familia.", "Si 14 heures est possible ce jour-là, je le dirai à ma famille demain.", "Wenn es an dem Tag um 14 Uhr geht, sage ich morgen nur meiner Familie Bescheid.", "Se der às duas da tarde nesse dia, amanhã eu aviso a minha família.",
    "ถ้าวันนั้นบ่ายสองได้ พรุ่งนี้ผมบอกที่บ้านเองครับ", "Nếu hôm đó 2 giờ chiều được thì ngày mai tôi báo gia đình thôi.", "Kalau hari itu jam 2 siang bisa, besok saya bilang ke keluarga saja.", "لو اليوم ده الساعة 2 ينفع، بكرة هقول لأهلي",
];

/// Friday is settled, and the model takes the tomorrow of something else for the day.
#[tokio::test]
async fn once_a_day_is_settled_one_of_something_else_is_sent_back_to_it() {
    let mut wrong = Vec::new();
    let mut see = |what: String, v: Value| {
        if !is_sent_back(&v, "2030-12-27") || !v["hint"].as_str().unwrap_or_default().contains("The caller said Friday") {
            wrong.push(format!("{what}: {v}"));
        }
    };
    for (n, later) in TELLS_THEM_TOMORROW.into_iter().enumerate() {
        for looked in [true, false] {
            let c = settled_on_friday(n, looked).await;
            c.ai("...");
            c.caller(later);
            for told in ["tomorrow", "other"] {
                let v = c.runs(CHECK, json!({ "start": "2030-12-25T14:00", "day_said": told })).await;
                see(format!("{later} {looked} {told}"), v);
            }
            for told in ["tomorrow", "other"] {
                let v = c.runs(CHECK, json!({ "start": "2030-12-27T14:00", "day_said": told })).await;
                if v["free"] != true {
                    see(format!("{later} {looked} {told}, Friday"), v);
                }
            }
        }
    }
    // Without a stop, with the weekday said again, today, and a call they will make.
    for (later, sent, told) in [
        ("那天下午兩點可以的話我明天再跟家裡說一聲就好", "2030-12-25T14:00", "tomorrow"), ("禮拜五下午兩點可以的話，我明天再跟家裡說一聲就好。", "2030-12-25T14:00", "tomorrow"), ("If Friday at two works, I'll just tell my family tomorrow.", "2030-12-25T14:00", "tomorrow"), ("那天下午兩點可以的話，我今天先跟家裡說一聲。", "2030-12-24T14:00", "today"),
        ("Si cet après-midi-là va, je demanderai à mon chef après-demain.", "2030-12-26T14:00", "other"), ("Two on that day is fine as well, I'll let my wife know today.", "2030-12-24T14:00", "today"), ("那天下午兩點可以的話，我明天再打給你。", "2030-12-25T14:00", "tomorrow"), ("If two works that day, I'll call you again tomorrow.", "2030-12-25T14:00", "tomorrow"),
    ] {
        let c = settled_on_friday(0, true).await;
        c.ai("...");
        c.caller(later);
        see(later.into(), c.runs(CHECK, json!({ "start": sent, "day_said": told })).await);

        let c = Call::at(NOW).await;
        c.caller(FRIDAY[0].0);
        c.checks("2030-12-27T10:00").await;
        c.ai("...");
        c.caller(later);
        see(format!("{later} (only looked up)"), c.runs(CHECK, json!({ "start": sent, "day_said": told })).await);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    // Tomorrow is settled, and today is for something else.
    let c = Call::at(NOW).await;
    c.caller("明天早上十點可以嗎？");
    assert_eq!(c.checks("2030-12-25T10:00").await["free"], true);
    c.ai("可以的。");
    c.caller("好，那我今天先跟家裡說一聲。");
    let v = c.runs(CHECK, json!({ "start": "2030-12-24T10:00", "day_said": "today" })).await;
    assert!(is_sent_back(&v, "2030-12-25"), "{v}");
}

/// They do go over to that day: by their own word for it, by the AI's question, or
/// because the settled one is not to be had.
#[tokio::test]
async fn and_gone_over_to_that_day_it_is_taken() {
    let mut wrong = Vec::new();
    for (said, start, told) in [
        ("還是改明天好了", "2030-12-25T14:00", "tomorrow"), ("那今天三點可以嗎", "2030-12-24T14:00", "today"), ("Actually, could we make it tomorrow?", "2030-12-25T14:00", "tomorrow"), ("Can I come today instead?", "2030-12-24T14:00", "today"), ("やっぱり明日にしてください。", "2030-12-25T14:00", "tomorrow"), ("그럼 오늘 2시 돼요?", "2030-12-24T14:00", "today"),
        ("Mejor mañana a las dos.", "2030-12-25T14:00", "tomorrow"), ("Plutôt aujourd'hui à 14 heures.", "2030-12-24T14:00", "today"), ("Dann lieber morgen.", "2030-12-25T14:00", "tomorrow"), ("Melhor amanhã.", "2030-12-25T14:00", "tomorrow"), ("เปลี่ยนเป็นพรุ่งนี้ได้ไหม", "2030-12-25T14:00", "tomorrow"), ("Đổi sang ngày mai được không?", "2030-12-25T14:00", "tomorrow"),
        ("Pindah ke besok saja.", "2030-12-25T14:00", "tomorrow"), ("خليها بكرة", "2030-12-25T14:00", "tomorrow"), ("禮拜五不行了，改明天下午兩點。", "2030-12-25T14:00", "tomorrow"),
        ("禮拜五我臨時有事，明天我休假。", "2030-12-25T14:00", "tomorrow"), ("星期五突然要加班，明天比較有時間。", "2030-12-25T14:00", "tomorrow"), ("I'm free tomorrow, how about two?", "2030-12-25T14:00", "tomorrow"), ("Friday doesn't work after all, I could come tomorrow.", "2030-12-25T14:00", "tomorrow"),
    ] {
        let c = settled_on_friday(0, true).await;
        c.ai("...");
        c.caller(said);
        let v = c.runs(CHECK, json!({ "start": start, "day_said": told })).await;
        if v["free"] != true {
            wrong.push(format!("{said}: {v}"));
        }
    }
    for (n, later) in TELLS_THEM_TOMORROW.into_iter().enumerate() {
        let c = settled_on_friday(n, true).await;
        c.ai("...");
        c.caller(later);
        c.ai("Would you like tomorrow at two instead?");
        c.caller("OK");
        let v = c.runs(CHECK, json!({ "start": "2030-12-25T14:00", "day_said": "tomorrow" })).await;
        if v["free"] != true {
            wrong.push(format!("{later}, asked: {v}"));
        }
    }
    // Friday was full: nothing is settled.
    let c = Call::at(NOW).await;
    c.w.taken("2030-12-27T00:00", "2030-12-28T00:00");
    c.caller("禮拜五早上十點有位子嗎？");
    assert_eq!(c.checks("2030-12-27T10:00").await["free"], false);
    c.ai("禮拜五都滿了。");
    c.caller("我明天要帶小孩過去看診。");
    let v = c.runs(CHECK, json!({ "start": "2030-12-25T14:00", "day_said": "tomorrow" })).await;
    if v["free"] != true {
        wrong.push(format!("full: {v}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
