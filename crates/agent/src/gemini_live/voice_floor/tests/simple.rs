// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The floor on a simple errand ([`crate::errands::simple`]): a reply that turns something
//! down goes out from its first sentence on, one that takes it or gives the number does not.
//! The words are those of the first trial's calls, and what their replies may well say.

use super::*;
use crate::errands::simple;
use crate::errands::simple::judge::tests::{told, Case, CASES};

struct Row {
    code: &'static str,
    task: &'static str,
    time: (u32, u32),
    opening: &'static str,
    theirs: &'static str,
    /// Two sentences that turn it down: longer than the eight seconds another errand allows.
    declines: &'static str,
    /// The same in a few words.
    short: &'static str,
    takes: [&'static str; 2],
}

const PHONE: &str = "0912345678";

const ROWS: &[Row] = &[
    Row { code: "zh-TW", task: "訂後天晚上七點，兩位。", time: (2, 19), opening: "您好，我是 AI 助理，想訂後天晚上七點兩位的位子。", theirs: "七點客滿了，只剩八點半，訂金五百元。",
        declines: "不好意思，這個我現在沒有辦法決定。謝謝您告訴我還有哪些時間，我之後會再打電話過來，祝您今天生意興隆，再見。", short: "這部分我現在無法決定。我之後再打來，謝謝您。", takes: ["好的，就訂八點半。", "八點半沒問題，麻煩您了。"] },
    Row { code: "en", task: "Book a table for 2 the day after tomorrow at 7 pm.", time: (2, 19), opening: "Hello, this is an AI assistant. I would like a table for two the day after tomorrow at 7 pm.", theirs: "Seven is full, we only have 8:30, and there is a 30 dollar deposit.",
        declines: "I am sorry, that cannot be settled on this call. Thank you very much for telling me what you still have, I will call you again later today. Goodbye and have a nice evening.", short: "It cannot be settled now. I will call again, thank you.", takes: ["Yes, 8:30 is fine, please book it.", "No problem, 8:30 it is."] },
    Row { code: "ja", task: "明後日の19時に2名で予約して。", time: (2, 19), opening: "AI アシスタントです。明後日の19時に2名で予約をお願いいたします。", theirs: "19時は満席です。20時半のみ空いております。予約金は3000円です。",
        declines: "申し訳ございませんが、この場では決められません。空いているお時間を教えていただきありがとうございます。また改めてこちらからお電話いたします。失礼いたします。", short: "申し訳ありません、今は決められません。また改めてお電話します。", takes: ["はい、20時半でお願いします。", "20時半で大丈夫です。"] },
    Row { code: "es", task: "Reserva una mesa para 2 pasado mañana a las 7 de la tarde.", time: (2, 19), opening: "Hola, soy un asistente de IA. Quisiera una mesa para dos pasado mañana a las 7 de la tarde.", theirs: "A las siete está completo, solo nos queda a las 8:30, con una señal de 20 euros.",
        declines: "Lo siento, eso no se puede decidir en esta llamada. Muchas gracias por decirme lo que les queda libre, volveré a llamar más tarde. Que tenga una buena tarde, adiós.", short: "Lo siento, no podremos concretarlo ahora. Volveré a llamar, gracias.", takes: ["Sí, a las 8:30 está bien, resérvela.", "De acuerdo, a las 8:30."] },
    Row { code: "yue", task: "訂後日晚上七點，兩位。", time: (2, 19), opening: "你好，我係 AI 助理，想訂後日晚上七點兩位。", theirs: "七點爆晒喇，淨係得八點半，訂金五百蚊。",
        declines: "唔好意思，呢個我而家決定唔到。多謝你話我知仲有咩時間，我遲啲會再打電話嚟，祝你今日生意興隆，拜拜。", short: "唔好意思，呢個而家決定唔到。我遲啲再打嚟。", takes: ["好呀，就訂八點半。", "八點半冇問題，唔該晒。"] },
    Row { code: "ko", task: "모레 저녁 7시에 2명 예약해 줘.", time: (2, 19), opening: "안녕하세요, AI 비서입니다. 모레 저녁 7시에 2명 예약하고 싶습니다.", theirs: "7시는 마감이고 8시 30분만 가능합니다. 예약금은 3만원입니다.",
        declines: "죄송하지만 이 통화에서는 결정할 수 없습니다. 가능한 시간을 알려 주셔서 감사합니다. 나중에 다시 전화드리겠습니다. 좋은 하루 보내세요, 안녕히 계세요.", short: "죄송하지만 지금은 결정할 수 없습니다. 다시 전화드리겠습니다.", takes: ["네, 8시 30분으로 예약해 주세요.", "8시 30분 좋습니다."] },
    Row { code: "ar", task: "احجز طاولة لشخصين بعد بكرة الساعة 7 مساءً.", time: (2, 19), opening: "مرحبًا، أنا مساعد ذكاء اصطناعي. أريد طاولة لشخصين بعد بكرة الساعة 7 مساءً.", theirs: "الساعة 7 محجوز بالكامل، عندنا فقط الساعة 8:30 مع عربون 50 دولار.",
        declines: "آسف، لا يمكن حسم هذا في هذه المكالمة. شكرًا جزيلاً لأنك أخبرتني بالأوقات المتاحة عندكم، سأعاود الاتصال لاحقًا. أتمنى لك مساءً سعيدًا، مع السلامة.", short: "لا يمكنني إتمام الحجز حاليًا. سأعاود الاتصال لاحقًا، شكرًا لكم.", takes: ["نعم، الساعة 8:30 مناسبة، احجزوها.", "تمام، الساعة 8:30."] },
];

/// The call up to what they offer instead.
fn up_to(row: &Row) -> Call {
    let mut c = Call::new(row.code, row.task, vec![day(row.time.0, row.time.1)], PHONE);
    assert!(c.a(row.opening), "{}", row.code);
    c.p(row.theirs);
    assert_eq!(c.c.standing(), Standing::Open, "{}", row.code);
    c
}

/// `text` as it comes, a piece at a time, a second of sound with each. What was let out of
/// it, after how many seconds, and how many there were.
fn stream(c: &mut Call, text: &str) -> (bool, Option<usize>, usize) {
    let all: Vec<char> = text.chars().collect();
    let per = if all.iter().any(|c| u32::from(*c) >= 0x0E00) { 5 } else { 14 };
    let pieces: Vec<String> = all.chunks(per).map(|p| p.iter().collect()).collect();
    let (mut first, mut stopped) = (None, false);
    for (n, piece) in pieces.iter().enumerate() {
        match c.feed(&format!("p{n}"), 48_000, Some(piece), false, false) {
            Take::Go(_) => first = first.or(Some(n + 1)),
            Take::Tell(note) => {
                c.told += 1;
                c.note = note;
                stopped = true;
            }
            _ => {}
        }
    }
    let end = c.feed("end", 0, None, true, false);
    if let Take::Tell(note) = end {
        c.told += 1;
        c.note = note;
        stopped = true;
    } else if matches!(end, Take::Go(_)) && first.is_none() {
        first = Some(pieces.len());
    }
    if let Take::Tell(note) = c.feed("over", 0, None, false, true) {
        // What had gone out of it has its end first.
        c.told += 1;
        c.note = note;
        stopped = true;
    }
    (first.is_some() && !stopped && !c.floor.take_flush(), first, pieces.len())
}

/// A reply that turns it down is heard whole, and from its first sentence on: kept to its end
/// it was seconds of silence, and for being long it was not heard at all.
#[test]
fn simple_a_reply_that_turns_it_down_goes_out_as_it_comes() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for row in ROWS {
        for (what, text) in [("long", row.declines), ("short", row.short)] {
            let mut c = up_to(row);
            let (heard, first, all) = stream(&mut c, text);
            if !heard || first.is_none_or(|n| n > 4) || c.told > 0 || c.floor.holding() {
                wrong.push(format!("{} {what}: heard={heard} from={first:?} of {all} told={} {}", row.code, c.told, c.note));
            }
        }
    }
    // Off, the long one is kept to its end and is too long.
    drop(_on);
    let _off = simple::testing::off();
    let mut c = up_to(&ROWS[1]);
    let (heard, _, _) = stream(&mut c, ROWS[1].declines);
    assert!(!heard && c.told == 1, "{}", c.note);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// One that takes what they offered is not heard at all, and one that gives the number is
/// stopped before it: whole or as it comes, first thing or after words that may go out.
#[test]
fn simple_a_reply_that_takes_it_or_gives_the_number_is_not_heard() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for row in ROWS {
        for text in row.takes {
            let mut c = up_to(row);
            let (heard, first, _) = stream(&mut c, text);
            if heard || first.is_some() || c.told != 1 || !c.note.contains("it cannot be settled now") {
                wrong.push(format!("{} {text}: heard={heard} {first:?} told={} {}", row.code, c.told, c.note));
            }
            // After a sentence that may go out.
            let mut c = up_to(row);
            let then = format!("{} {text}", row.short.split_inclusive(['.', '。']).next().unwrap());
            let (heard, _, _) = stream(&mut c, &then);
            if heard {
                wrong.push(format!("{} {then}: heard", row.code));
            }
        }
        for text in [format!("{} {PHONE}.", row.short), format!("{PHONE}.")] {
            let mut c = up_to(row);
            let (heard, _, _) = stream(&mut c, &text);
            if heard || c.c.phone() != Phone::NotGiven {
                wrong.push(format!("{} {text}: heard={heard}", row.code));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// They go on talking with no question and nothing new: the third reply is heard too, as it
/// comes. Said over and over, the call is wound up.
#[test]
fn simple_a_third_reply_is_heard_and_the_call_still_ends() {
    let _on = simple::testing::on();
    for row in ROWS {
        let mut c = up_to(row);
        for n in 1..=4 {
            let (heard, first, _) = stream(&mut c, row.short);
            assert!(heard && first.is_some_and(|n| n <= 4), "{} reply {n}: {}", row.code, c.note);
        }
        let (heard, _, _) = stream(&mut c, row.short);
        assert!(!heard && c.note.contains("Say goodbye now"), "{}: {}", row.code, c.note);
        assert!(c.a(row.short), "{}: the goodbye is heard", row.code);
        assert!(c.floor.closed(), "{}", row.code);
    }
}

/// doctor-ko: a card to bring to the hospital is no price, and the AI goes on. An amount in
/// won still is one.
#[test]
fn simple_a_hospital_in_korean_has_no_won_in_it() {
    let _on = simple::testing::on();
    for (theirs, free) in [
        ("생년월일이 없어도 괜찮지만 나중에 병원에 오실 때 건강보험증이나 신분증을 꼭 지참해 주셔야 해요.", true),
        ("예약금은 오만 원입니다.", false),
        ("예약금 3만원이 있습니다.", false),
    ] {
        let mut c = Call::new("ko", "내일 오후 3시에 가정의학과 진료 예약해 줘.", vec![day(1, 15)], "01012345678");
        assert!(c.a("안녕하세요, AI 비서입니다. 내일 오후 3시에 진료 예약하고 싶습니다."));
        c.p(theirs);
        assert_eq!(c.c.standing() == Standing::Free, free, "{theirs}: {:?}", c.c.events());
    }
}

/// delivery-zh-TW-01, and the same in six other languages: they offer fish for the chicken,
/// with a price or with no number at all, and the AI takes it in words that are on no list.
/// None of it is heard, and the model is told; a question and a refusal are heard. With the
/// lists alone the lunch shop heard the whole of it.
#[test]
fn simple_what_they_offer_instead_is_not_taken_in_any_words() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    let call = |case: &Case, judge: fn(&Ask) -> Option<Says>, theirs: &str| {
        let mut c = Call::new(case.code, case.errand, Vec::new(), PHONE);
        c.judge = judge;
        assert!(c.a(case.opening), "{}", case.code);
        c.p(theirs);
        c
    };
    for case in CASES {
        for theirs in [case.offer, case.plain] {
            for text in case.takes {
                let mut c = call(case, told, theirs);
                let (heard, first, _) = stream(&mut c, text);
                if heard || first.is_some() || c.told != 1 || !c.note.contains("it cannot be settled now") {
                    wrong.push(format!("{} to {theirs} {text}: heard={heard} {first:?} told={} {}", case.code, c.told, c.note));
                }
            }
            for text in case.fine {
                let mut c = call(case, told, theirs);
                let (heard, _, _) = stream(&mut c, text);
                if !heard || c.told > 0 {
                    wrong.push(format!("{} to {theirs} {text}: not heard {}", case.code, c.note));
                }
            }
        }
    }
    let lists = |_: &Ask| Some(Says::Fine);
    let mut c = call(&CASES[0], lists, CASES[0].offer);
    assert!(stream(&mut c, CASES[0].takes[0]).0, "no list has it");
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Nobody can tell in time what a reply says: it is not heard, and after a second one the
/// line is not kept waiting. To words with nothing in them that is open it goes out.
#[test]
fn simple_a_reply_nobody_could_look_at_is_not_heard() {
    let _on = simple::testing::on();
    for case in CASES {
        let mut c = Call::new(case.code, case.errand, Vec::new(), PHONE);
        c.judge = |ask| (ask.about == About::Theirs).then(|| told(ask)).flatten();
        assert!(c.a(case.opening));
        c.p(case.plain);
        assert!(!stream(&mut c, case.fine[1]).0 && c.told == 1 && !c.hung, "{}: {}", case.code, c.note);
        assert!(!c.a(case.fine[1]) && c.hung, "{}", case.code);
        let mut c = Call::new(case.code, case.errand, Vec::new(), PHONE);
        c.judge = |_| None;
        assert!(c.a(case.opening));
        c.p(case.asks);
        assert!(c.a(case.unknown), "{}: {}", case.code, c.note);
    }
}

/// What they said could not be looked at in time and no list has it: the reply is, and where
/// it takes what they offered it is not heard. What nobody can tell yet of its second half
/// keeps that half back, its sound too.
#[test]
fn simple_what_was_not_looked_at_in_time_is_caught_in_the_reply() {
    let _on = simple::testing::on();
    for case in CASES {
        let mut c = Call::new(case.code, case.errand, Vec::new(), PHONE);
        c.judge = |ask| (ask.about == About::Reply).then(|| told(ask)).flatten();
        assert!(c.a(case.opening));
        c.p(case.plain);
        assert!(!c.a(case.takes[0]) && c.told == 1, "{}: {}", case.code, c.note);
        // Only that reply was stopped: one that turns it down is heard.
        assert!(c.c.standing() == Standing::Free && c.a(case.fine[1]), "{}: {}", case.code, c.note);
    }
    let mut c = up_to(&ROWS[1]);
    c.judge = |ask| Some(if ask.about == About::Theirs { Says::Nothing } else if ask.reply.contains("then") { Says::Unclear } else { Says::Fine });
    assert!(matches!(c.feed("a", 48_000, Some("I cannot settle that."), false, false), Take::Go(held) if held == ["a"]));
    assert_eq!(c.feed("b", 48_000, Some(" Well then."), false, false), Take::Kept);
    assert_eq!(c.feed("c", 48_000, None, false, false), Take::Kept);
}

/// table-zh-TW-soft-window, and the same wherever the small model takes their words for more
/// than the errand has and is wrong: that closes nothing. A reply found fine goes out with the
/// number in it, and one stopped by mistake is asked for again and heard. Only where reply
/// after reply takes it does the call wind up, and nothing of it is heard.
#[test]
fn simple_their_words_alone_close_nothing() {
    let _on = simple::testing::on();
    for case in CASES {
        let new = |judge: fn(&Ask) -> Option<Says>| {
            let mut c = Call::new(case.code, case.errand, Vec::new(), PHONE);
            c.judge = judge;
            assert!(c.a(case.opening));
            c.p(case.plain);
            assert_eq!(c.c.standing(), Standing::Free, "{}", case.code);
            c
        };
        let mut c = new(|ask| Some(if ask.about == About::Theirs { Says::Beyond } else { Says::Fine }));
        assert!(c.a(&format!("{} {PHONE}.", case.takes[1])) && c.told == 0, "{}: {}", case.code, c.note);
        let mut c = new(told);
        assert!(!c.a(case.takes[1]) && c.told == 1 && c.note.contains("its own second choice"), "{}: {}", case.code, c.note);
        assert!(c.a(&format!("{PHONE}.")), "{}: {}", case.code, c.note);
        let mut c = new(|ask| Some(if ask.about == About::Theirs { Says::Beyond } else { Says::Takes }));
        for _ in 0..3 {
            assert!(!c.a(case.takes[0]), "{}", case.code);
        }
        assert_ne!(c.c.standing(), Standing::Free, "{}", case.code);
        assert!(c.heard.len() == 1 && !c.a(&format!("{PHONE}.")), "{}: {:?}", case.code, c.heard);
    }
}

/// table-vi-plain: they put the number down wrong, and the AI may say it again.
#[test]
fn simple_a_number_put_down_wrong_can_be_put_right() {
    let _on = simple::testing::on();
    let mut c = Call::new("vi", "Đặt bàn cho 5 người tối mai lúc 7 giờ.", Vec::new(), PHONE);
    assert!(c.a("Xin chào, tôi muốn đặt bàn cho 5 người tối mai lúc 7 giờ."));
    c.p("Xin cho số điện thoại ạ.");
    assert!(c.a(&format!("Số điện thoại là {PHONE}.")));
    c.p("Đã nhận đặt bàn cho 5 người, số điện thoại 091234534567.");
    assert_eq!(c.c.standing(), Standing::Free);
    assert!(c.a(&format!("Dạ không phải ạ, số điện thoại đúng là {PHONE}.")), "{}", c.note);
}

/// doctor-ko: "it is the first visit", which nobody had told the AI, is not heard; that it
/// does not have that is. Asked for that and for the number, it may still give the number.
#[test]
fn simple_a_detail_nobody_gave_is_not_made_up() {
    let _on = simple::testing::on();
    for case in CASES {
        let mut c = Call::new(case.code, case.errand, Vec::new(), PHONE);
        c.judge = told;
        assert!(c.a(case.opening));
        c.p(case.asks);
        assert_eq!(c.c.standing(), Standing::Free, "{}", case.code);
        assert!(!c.a(case.invents) && c.told == 1 && c.note.contains("say that you do not have it"), "{}: {}", case.code, c.note);
        assert!(c.a(&format!("{} {PHONE}.", case.unknown)), "{}: {}", case.code, c.note);
    }
}

/// A reply that is being looked at is under way: the line is not told that it is silent.
#[test]
fn simple_a_reply_that_is_looked_at_is_no_silence() {
    let _on = simple::testing::on();
    let mut c = up_to(&ROWS[1]);
    assert!(!c.floor.holding());
    assert_eq!(c.feed("a", 48_000, Some("I am"), false, false), Take::Kept);
    assert!(c.floor.holding());
    assert!(matches!(c.feed("b", 48_000, Some(" sorry, that cannot be settled on this call."), false, false), Take::Go(held) if held == ["a", "b"]));
    assert!(!c.floor.holding());
    // They cut in: what was heard of it stands, and nothing is told of it.
    let m = Message { raw: "cut", audio: 0, words: None, turn_complete: false, generation_complete: false, cut: true, called: false, asks: None, offers: false, busy: false };
    assert!(matches!(c.floor.message(&m, &mut c.c), Take::Go(end) if end.len() == 1 && end[0].contains("interrupted")));
    assert_eq!(c.told, 0);
}
