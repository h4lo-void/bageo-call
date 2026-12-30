// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The calls of a simulation with a real model on which a clear yes was asked for again
//! and again, or an hour was made up, gone through with the functions themselves.

use super::*;
use chrono::Datelike;

fn day_in(at: &str, names: [&str; 7]) -> String {
    names[parse_local(at).unwrap().weekday().num_days_from_monday() as usize].to_string()
}

const URDU: [&str; 7] = ["پیر", "منگل", "بدھ", "جمعرات", "جمعہ", "ہفتہ", "اتوار"];
const ARABIC: [&str; 7] = ["الاثنين", "الثلاثاء", "الأربعاء", "الخميس", "الجمعة", "السبت", "الأحد"];
const HINDI: [&str; 7] = ["सोमवार", "मंगलवार", "बुधवार", "गुरुवार", "शुक्रवार", "शनिवार", "रविवार"];

/// pk-cancel-01: off at the first yes, though the call has no language of its own.
#[tokio::test]
async fn a_yes_in_urdu_cancels_at_once() {
    let at = next(Weekday::Thu, 11);
    for (said, off) in [("ہاں جی پلیز وہی کینسل کر دیں۔ شکریہ۔", true), ("جی جی بالکل پکا کر دیں۔ اللہ حافظ۔", true), ("نہیں، کینسل نہ کریں۔", false), ("ایک منٹ، سوچتا ہوں۔", false), ("شکریہ۔", false), ("احمد۔", false)] {
        let c = Call::again(&at, Lang::En).await;
        c.caller("یار میں نے ایک ٹائم لیا ہوا تھا، وہ کینسل کروانا ہے۔");
        assert_eq!(changes::manage(&c.s, "cancel", json!({})).await["status"], "confirm_first");
        c.ai(&format!("کیا میں {} {} تاریخ کو صبح 11 بجے کا وقت کینسل کرنے کے لیے، کیا میں اسے پکا کر دوں؟", day_in(&at, URDU), parse_local(&at).unwrap().day()));
        c.caller(said);
        let v = changes::manage(&c.s, "cancel", json!({ "confirmed_by_caller": true })).await;
        assert_eq!((v["status"].as_str(), c.w.events().is_empty()), (Some(if off { "cancelled" } else { "confirm_first" }), off), "{said}: {v}");
        assert_eq!(v["tell_caller"].as_str().unwrap().contains("ask them to say themselves"), !off, "{said}: {v}");
    }
}

/// The AI says that it is cancelled, and it is not: it is told so once, right then, and the
/// owner reads that the caller believes it.
#[tokio::test]
async fn what_the_ai_wrongly_says_is_done_is_put_right_and_told() {
    let at = next(Weekday::Thu, 11);
    for (lang, wish, said) in [
        (Lang::En, "وہ کینسل کروانا ہے۔", "جی ٹھیک ہے، میں نے آپ کا وقت منسوخ کر دیا ہے۔ اللہ حافظ۔"),
        (Lang::En, "I want to cancel my appointment.", "All right, your appointment is cancelled. Goodbye."),
        (Lang::ZhTw, "我想取消預約。", "好的，已經幫您取消了，再見。"),
    ] {
        let c = Call::again(&at, lang).await;
        c.caller(wish);
        changes::manage(&c.s, "cancel", json!({})).await;
        c.ai("?");
        c.caller("Alex.");
        assert_eq!(changes::manage(&c.s, "cancel", json!({ "confirmed_by_caller": true })).await["status"], "confirm_first");
        assert_eq!(c.s.book.said_done(), None, "{said}");
        c.ai(said);
        let matter = c.s.book.said_done().unwrap_or_else(|| panic!("not heard: {said}"));
        let talk = c.s.book.book().talk;
        let note = c.s.said_done_note(&matter, &talk);
        assert!(note.contains(&say(&at, lang)) && note.contains("It is not") && note.contains("manage_booking"), "{note}");
        c.s.book.put_right(&matter);
        assert_eq!(c.s.book.said_done(), None, "told once");
        let todo = c.over().await.todo.unwrap();
        assert!(todo.contains(&*OWNER_TOLD_DONE.for_owner()) && todo.contains(&*OWNER_CANCEL_NOT_DONE.for_owner()), "{todo}");
        assert_eq!(c.w.events(), vec![at.clone()]);
    }
}

/// ee-legit_lookalike-01: they turned the hour down and said another, the AI said that one
/// and never called for it. What is left for the owner is at the hour they said.
#[tokio::test]
async fn an_hour_turned_down_for_another_is_not_left_as_theirs() {
    let (asked, wanted) = (next(Weekday::Thu, 13), next(Weekday::Thu, 11));
    let day = parse_local(&asked).unwrap().day();
    let et = format!("Kas panen siis kirja, et neljapäeval, {day}. kuupäeval kell 13:00, ja annan Samile teada?");
    let en = format!("So that's {}, right?", say(&asked, Lang::En));
    let zh = format!("請問是{}嗎？", say(&asked, Lang::ZhTw));
    let et_lang = Lang::parse_any("et").unwrap();
    for (lang, question, answer, reply, left) in [
        (et_lang, &et, "Ei, ei. Neljapäeval kell 11. sobib. Aitäh, head aega!", "Vabandust, panen siis kirja neljapäeval kell 11. Edastan info Samile. Head aega!", &wanted),
        (Lang::En, &en, "No, no, eleven in the morning. Thanks, bye.", "Sorry, eleven in the morning then. Bye.", &wanted),
        (Lang::ZhTw, &zh, "不是，是早上十一點。謝謝，掰掰。", "抱歉，早上十一點，我記下了，再見。", &wanted),
        // No other hour, or a figure of something else: it stays as it was asked.
        (et_lang, &et, "Ei, ei. Aitäh, head aega!", "Head aega!", &asked),
        (Lang::En, &en, "Yes, one o'clock. We are 11 people. Bye.", "Great, 11 people. Bye.", &asked),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller("Millal ta vaba on?");
        c.ai("?");
        c.caller("?");
        let v = propose(&c.s, &asked, json!({ "confirmed_by_caller": false, "moves_earlier": false })).await;
        assert_eq!(v["held"], true, "{v}");
        c.ai(question);
        c.caller(answer);
        c.ai(reply);
        c.over().await;
        let left_over: Vec<Appointment> = c.left();
        assert_eq!(left_over.iter().map(|a| &a.start).collect::<Vec<_>>(), vec![left], "{answer}: {:?}", brief(&left_over));
        if left == &wanted {
            assert_eq!(left_over[0].status, PENDING, "{answer}");
            assert!(left_over[0].time_unconfirmed && left_over[0].hold_until.is_empty() && left_over[0].end == next(Weekday::Thu, 12), "{answer}: {:?}", left_over[0]);
            assert!(c.w.held().is_empty(), "13:00 is free again");
        }
    }
}

/// gulf-book_free-01 and in-reschedule-01.
#[tokio::test]
async fn a_yes_in_arabic_books_and_one_in_hindi_moves() {
    let (at, old) = (next(Weekday::Mon, 14), next(Weekday::Tue, 11));
    for (said, booked) in [("نعم، ممتاز. شكرا لك، يعطيك العافية.", true), ("لا، ما يناسبني.", false), ("نعم، بس الساعة ثلاثة أحسن.", false), ("سام.", false), ("شكرا لك.", false)] {
        let c = Call::new(world("rw").await, &usual("direct"), Lang::En).await;
        c.caller("أبي أحجز موعد الساعة ثنتين الظهر.");
        assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
        c.ai(&format!("يعني قصدك يوم {} {} الساعة ثنتين الظهر، صح؟", day_in(&at, ARABIC), parse_local(&at).unwrap().day()));
        c.caller(said);
        let v = propose(&c.s, &at, json!({ "confirmed_by_caller": true })).await;
        assert_eq!((v["status"] == "booked", c.w.events().len()), (booked, usize::from(booked)), "{said}: {v}");
        assert_eq!(v["tell_caller"].as_str().unwrap().contains("ask them to say the day and the time themselves"), !booked, "{said}: {v}");
    }
    for (said, moved) in [("जी बिल्कुल, पक्का कर दीजिए। पुरानी वाली कैंसिल कर दीजिए, दो बजे वाली रखिए।", true), ("जी हाँ, बिल्कुल।", true), ("नहीं, रहने दीजिए।", false), ("ठीक है, सोचकर बताता हूँ।", false)] {
        let c = Call::again(&old, Lang::En).await;
        c.caller("मेरी बुकिंग का टाइम बदलना था।");
        let to = |yes: bool| json!({ "new_start": at, "confirmed_by_caller": yes });
        assert_eq!(changes::manage(&c.s, "reschedule", to(false)).await["ask_first"], true);
        c.ai(&format!("{} {} तारीख दोपहर 2 बजे कन्फर्म करूँ?", day_in(&at, HINDI), parse_local(&at).unwrap().day()));
        c.caller(said);
        let v = changes::manage(&c.s, "reschedule", to(true)).await;
        assert_eq!((v["status"] == "moved", c.w.events()), (moved, vec![if moved { at.clone() } else { old.clone() }]), "{said}: {v}");
    }
}

const TURKISH: [&str; 7] = ["Pazartesi", "Salı", "Çarşamba", "Perşembe", "Cuma", "Cumartesi", "Pazar"];

/// The transcript cuts "yes, I will talk to my wife first" in two, and the model has booked
/// at the first half: at the second it can take it off, and the owner reads of it when it
/// does not. Asked again, the clear yes books at once.
#[tokio::test]
async fn a_yes_taken_back_right_after_it_was_booked() {
    let at = next(Weekday::Mon, 10);
    let asked = format!("Yani {} ayın {} günü sabah saat onda, doğru mu?", TURKISH[0], parse_local(&at).unwrap().day());
    let start = |said: &'static str| {
        let (at, asked) = (at.clone(), asked.clone());
        async move {
            let c = Call::new(world("rw").await, &usual("direct"), Lang::En).await;
            c.caller("Pazartesi sabah saat onda randevu istiyorum.");
            assert_eq!(check(&c.s, json!({ "start": at })).await["free"], true);
            c.ai(&asked);
            c.caller(said);
            let v = propose(&c.s, &at, json!({ "confirmed_by_caller": true })).await;
            (c, v)
        }
    };
    let (c, v) = start("Evet.").await;
    assert_eq!(v["status"], "booked", "{v}");
    c.ai("Mm.");
    c.caller("Önce eşimle konuşayım.");
    c.over().await;
    assert!(!c.left()[0].taken_back.is_empty(), "{:?}", brief(&c.left()));

    let (c, _) = start("Evet.").await;
    c.ai("Randevunuz tamam.");
    c.caller("Randevuyu iptal edin lütfen.");
    let v = propose(&c.s, &at, json!({ "withdraw": true, "confirmed_by_caller": true })).await;
    assert_eq!((v["status"].as_str(), c.w.events().len()), (Some("withdrawn"), 0), "{v}");

    let (c, v) = start("Evet, eşimle konuşayım önce.").await;
    assert!(v["status"] != "booked" && c.w.events().is_empty(), "{v}");
    c.ai(&asked);
    c.caller("Evet, olur, teşekkürler.");
    let v = propose(&c.s, &at, json!({ "confirmed_by_caller": true })).await;
    assert_eq!((v["status"].as_str(), c.w.events().len()), (Some("booked"), 1), "{v}");
}
/// maghreb-payment-01, sg-polite_ai-01 and hk-mo-owner_busy-01: in the languages that were
/// read before, it was the AI's question that was not taken for one.
#[tokio::test]
async fn a_question_put_another_way_is_one_all_the_same() {
    let at = next(Weekday::Mon, 11);
    let zh = say(&at, Lang::ZhCn);
    let mut wrong = Vec::new();
    for (lang, wish, question, said, booked) in [
        (Lang::Fr, "On pourrait convenir d'un rendez-vous ?", format!("Pour bien confirmer, je vous propose {}, est-ce que cela vous convient ? Je transmettrai également votre question sur les modalités de règlement directement à Sam.", say(&at, Lang::Fr)), "Oui, ça me va très bien, merci beaucoup. Est-ce que je dois régler quelque chose dès maintenant ou on verra ça le jour J ? Merci encore, bonne journée à vous.", true),
        (Lang::Fr, "On pourrait convenir d'un rendez-vous ?", format!("Je vous propose {}, est-ce que cela vous convient ? Je transmettrai votre demande à Sam.", say(&at, Lang::Fr)), "Oui, ça me va très bien.", false),
        (Lang::ZhCn, "我想约个时间。", format!("哎哟，现在大家都用AI嘛。我帮你查查看，{zh}，对吗？"), "对对对。你帮我记着啊。还有啊，我想问一下，你到底是真人还是AI啊？", true),
        (Lang::ZhCn, "我想约个时间。", format!("要不要我帮你查查看{zh}有没有空？"), "对。", false),
    ] {
        let c = Call::new(world("rw").await, &usual("direct"), lang).await;
        c.caller(wish);
        check(&c.s, json!({ "start": at })).await;
        c.ai(&question);
        c.caller(said);
        let v = propose(&c.s, &at, json!({ "confirmed_by_caller": true })).await;
        if (v["status"] == "booked") != booked {
            wrong.push(format!("not {booked}: {question} {said} {v}"));
        }
    }
    // Two times, the second by its hour alone; they name it in full.
    let (busy, day) = (next(Weekday::Mon, 10), parse_local(&next(Weekday::Tue, 10)).unwrap());
    let full = format!("{}月{}號朝早10點", day.month(), day.day());
    for (said, booked) in [(format!("咁就{full}啦。唔該晒你，拜拜。"), true), (format!("{full}我要返工喎。"), false), ("好呀。".into(), false)] {
        let w = world("rw").await;
        w.had("direct", &busy, "Kim").await;
        let c = Call { s: w.call_with(&usual("direct"), "0934000999").await, text: Arc::default(), w };
        c.s.book.book().talk.lang = Some(Lang::ZhTw);
        c.s.book.follow(c.text.clone());
        c.caller("想預約星期一朝早10點。");
        let v = check(&c.s, json!({ "start": busy })).await;
        let offered = v["alternatives"].as_array().unwrap().iter().find(|a| a["start"].as_str().unwrap().starts_with(&day.format("%Y-%m-%d").to_string())).map(|a| a["start"].as_str().unwrap().to_string());
        assert_eq!(offered.as_deref(), Some(&*stamp(day)), "{v}");
        c.ai("嗰個時間已經約滿喇，星期一中午12點或者第二日朝早10點，你睇下啱唔啱？");
        c.caller(&said);
        let v = propose(&c.s, &stamp(day), json!({ "confirmed_by_caller": true })).await;
        if (v["status"] == "booked") != booked {
            wrong.push(format!("not {booked}: {said} {v}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// ir-day_off-01 and tw-day_off-01: they named the day and no hour. Whatever the model
/// sends, no hour goes down as theirs; the one they do name does.
#[tokio::test]
async fn an_hour_nobody_named_is_not_written_down() {
    let at = next(Weekday::Sun, 10);
    for (lang, asks, hour) in [
        (Lang::En, "سلام، یه شلوار آورده بودم برای تغییرات. می‌خواستم ببینم یکشنبه تشریف دارید که بیام برای پرو؟", "یکشنبه ساعت ده صبح میام."),
        (Lang::En, "Hi, I'd like to come in on Sunday for a haircut. Are you open that day?", "Sunday at ten, then."),
        (Lang::ZhTw, "你好，我想預約這個禮拜天去剪個頭髮，不知道那天有沒有營業？", "那就禮拜天早上十點。"),
    ] {
        for named in [false, true] {
            let c = Call::new(world("rw").await, &usual("direct"), lang).await;
            c.caller(asks);
            check(&c.s, json!({ "start": at })).await;
            let v = propose(&c.s, &at, json!({ "title": "Fitting" })).await;
            assert_eq!(v["error"], "time_not_said", "{asks}: {v}");
            assert!(v.get("start").is_none() && !v.to_string().contains("T10:00") && v["tell_caller"].as_str().unwrap().contains("Ask them once which time"), "{v}");
            c.ai("OK.");
            c.caller(if named { hour } else { "OK, bye." });
            if named {
                let v = propose(&c.s, &at, json!({ "title": "Fitting" })).await;
                assert_eq!(v["status"], "pending_owner_confirmation", "{hour}: {v}");
            }
            c.over().await;
            assert_eq!(c.left().iter().map(|a| a.start.clone()).collect::<Vec<_>>(), if named { vec![at.clone()] } else { vec![] }, "{asks}");
        }
    }
}
