//! Report sentences for still-asking, urgency, goodbye and hold.
//! Judged the way a live call judges them: one line of business first, then
//! the caller's words (`caller_wraps_up` plus `ClosingMachine::on_caller`).

use super::caller_wraps_up;
use crate::closing::{ClosingEvent, ClosingMachine, ClosingState};

fn after_talk(line: &str) -> (bool, crate::closing::ClosingStep, ClosingState) {
    let mut m = ClosingMachine::new("en");
    let talk = "I am the courier, the parcel for Monday is still at the depot";
    m.on_caller(talk, talk, caller_wraps_up(talk), false);
    let step = m.on_caller(line, line, caller_wraps_up(line), false);
    (caller_wraps_up(line), step, m.state())
}

fn enters_wrap(line: &str) -> bool {
    let (wraps, step, state) = after_talk(line);
    wraps
        || step.ends_call
        || matches!(step.event, ClosingEvent::CallerFarewell | ClosingEvent::CallerPreClosing | ClosingEvent::CallerThanksWrap)
        || state != ClosingState::Talking
}

#[test]
fn still_asking_does_not_hang_or_wrap_up() {
    let mut bad = Vec::new();
    for line in [
        "can you check the monday price cheers",
        "お忙しいところ失礼します、もう一つ",
        "我們在拜拜，時間等一下再講",
    ] {
        if enters_wrap(line) {
            let (wraps, step, state) = after_talk(line);
            bad.push(format!("{line} wraps={wraps} step={step:?} state={state:?}"));
        }
    }
    assert!(bad.is_empty(), "still asking was taken as closing:\n{}", bad.join("\n"));
}

#[test]
fn thanks_goodbye_alone_or_in_wrap_up_still_ends() {
    assert!(after_talk("cheers").1.ends_call, "bare cheers");
    assert!(after_talk("ta ta").1.ends_call, "ta ta");
    assert!(after_talk("ok cheers").1.ends_call, "ok cheers");
    assert!(!enters_wrap("can you check the friday price ta"), "ta after a request");
    let mut m = ClosingMachine::new("en");
    let talk = "I am the courier, the parcel for Monday is still at the depot";
    m.on_caller(talk, talk, caller_wraps_up(talk), false);
    let settled = "Alright, that's all, thank you";
    m.on_caller(settled, settled, caller_wraps_up(settled), false);
    let step = m.on_caller("cheers", "cheers", caller_wraps_up("cheers"), false);
    assert!(step.ends_call, "cheers during wrap-up: {step:?}");
}

#[test]
fn negation_elsewhere_does_not_hide_a_real_emergency() {
    let mut bad = Vec::new();
    for line in [
        "媽媽不舒服你快回來",
        "他不說話了救命",
        "爸爸沒反應你馬上來",
        "不慎跌倒了",
        "不停流血送急診",
        "不知道為什麼昏倒了",
        "she's not moving, emergency",
        "no puede respirar, auxilio",
        "er atmet nicht Notfall",
    ] {
        if !crate::urgency::is_urgent(line) {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "negation hid a real emergency:\n{}", bad.join("\n"));
}

#[test]
fn wait_for_me_is_a_hold_even_if_they_mention_the_door() {
    let mut bad = Vec::new();
    for line in [
        "你等一下，我先把門關好再出門",
        "等我一下，不要掛，我再打開電腦",
    ] {
        if !crate::locale::asks_to_hold(line) {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "wait for me was not a hold:\n{}", bad.join("\n"));
    assert!(!crate::locale::asks_to_hold("等一下我再打給你"));
    assert!(!crate::locale::asks_to_hold("等一下就要出門"));
}

#[test]
fn a_question_or_the_past_is_not_the_caller_hanging_up() {
    let mut bad = Vec::new();
    for line in ["can you hang up", "should I hang up now", "why did you hang up"] {
        if after_talk(line).1.ends_call {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "question or past taken as hanging up:\n{}", bad.join("\n"));
    assert!(after_talk("ok I hang up first ah").1.ends_call);
}

#[test]
fn said_not_urgent_does_not_call_the_owner() {
    let mut bad = Vec::new();
    for line in [
        "这不是急事",
        "not an emergency",
        "nao e emergencia",
        "응급은 아니에요",
        "tolong catat nomernya",
        "помогите записать номер",
        "ساعدني أفهم الموعد",
        "मदद करो याद रखने में",
    ] {
        if crate::urgency::is_urgent(line) {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "not urgent, but would call the owner:\n{}", bad.join("\n"));
}

#[test]
fn a_real_emergency_is_still_urgent_in_each_language() {
    let mut bad = Vec::new();
    for line in [
        "家裡失火了，消防車已經到了",
        "屋企失火，消防車到咗",
        "the house is on fire, the ambulance is here",
        "母が倒れて救急車です",
        "엄마가 쓰러져서 구급차 왔어요",
        "la casa está en llamas, viene la ambulancia",
        "il y a le feu, les pompiers sont là",
        "es brennt, die feuerwehr ist da",
        "há um incêndio, chamem a ambulância",
        "rumah saya terbakar, ambulans sudah datang",
        "rumah terbakar, ambulans dah sampai",
        "nasusunog ang bahay, the ambulance is here",
        "ไฟไหม้บ้าน รถพยาบาลมาแล้ว",
        "chay nha roi, xe cap cuu toi roi",
        "помогите, дом горит, скорая уже здесь",
        "допоможіть, будинок горить, швидка вже тут",
        "في البيت حريق والإسعاف هنا",
        "मदद करो, घर में आग लगी है, एम्बुलेंस आ गई",
        "evde yangin var, ambulans geldi",
        "c'e un incendio, arriva l'ambulanza",
        "het huis staat in brand, de ambulance is er",
        "pozar w domu, karetka juz jest",
        "خانه آتش گرفته and the ambulance is here",
        "不是急事，可是家裡失火了",
        "nao e emergencia, mas ha um incendio",
    ] {
        if !crate::urgency::is_urgent(line) {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "real emergency missed:\n{}", bad.join("\n"));
}

#[test]
fn real_goodbyes_that_are_clear_end_the_call() {
    let mut bad = Vec::new();
    for line in [
        "ok I will disconnect now",
        "ok I hang up first ah",
        "voila, a plus",
        "切っていいです",
    ] {
        if !after_talk(line).1.ends_call {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "clear goodbye missed:\n{}", bad.join("\n"));
}

#[test]
fn caller_hold_is_heard_and_a_callback_is_not() {
    let mut missed = Vec::new();
    for line in [
        "你先不要掛，我開個門",
        "你先别挂，我开个门",
        "give me a second, I am opening the door",
        "wait ah, I go open the door",
        "切らないで、ドアを開けます",
        "끊지 마세요, 문 열게요",
        "esperame, no cuelgues",
        "un segundo, estoy abriendo la puerta",
        "une seconde, j'ouvre la porte",
        "attendez, je prends le papier",
        "moment, nicht auflegen, ich hole es",
        "eine sekunde, ich mache die tur auf",
        "warten sie kurz",
        "segura ai, vou pegar",
        "nao desliga, um segundo",
        "等陣，我開門",
        "唔好收線",
        "sandali lang, kukunin ko ang papel",
        "teka lang",
        "لحظة، أفتح الباب",
        "استنى",
        "подождите, я возьму тетрадь",
        "одну секунду",
        "bir saniye, defteri alıyorum",
        "aspetta, prendo il quaderno",
        "momentje, ik pak even het schrift",
        "chwileczkę, biorę zeszyt",
    ] {
        if !crate::locale::asks_to_hold(line) {
            missed.push(line);
        }
    }
    assert!(missed.is_empty(), "hold missed:\n{}", missed.join("\n"));

    let mut false_hold = Vec::new();
    for line in [
        "te llamo en un momento",
        "ちょっと待ってから出かけるだけです",
        "等一下我再打給你",
        "等一下就要出門",
    ] {
        if crate::locale::asks_to_hold(line) {
            false_hold.push(line);
        }
    }
    assert!(false_hold.is_empty(), "callback or leaving taken as hold:\n{}", false_hold.join("\n"));
}

#[test]
fn extra_sentences_outside_the_report() {
    // Fifteen lines that are not in the report. Eight should match the rule,
    // seven look alike but must not.
    let mut bad = Vec::new();
    let mut passed = 0u32;
    let should_match: &[(&str, &str)] = &[
        ("urgent", "the kitchen is on fire"),
        ("urgent", "お母さんが倒れて救急車です"),
        ("urgent", "il y a le feu dans la cuisine"),
        ("hold", "give me a second, I am getting the paper"),
        ("hold", "un segundo, voy a buscar el papel"),
        ("hold", "espera, no cuelgues, abro la puerta"),
        ("bye", "alright I will disconnect, thanks"),
        ("bye", "voila a plus tard"),
    ];
    for (kind, line) in should_match {
        let ok = match *kind {
            "urgent" => crate::urgency::is_urgent(line),
            "hold" => crate::locale::asks_to_hold(line),
            "bye" => after_talk(line).1.ends_call,
            _ => false,
        };
        if ok {
            passed += 1;
        } else {
            bad.push(format!("should match ({kind}): {line}"));
        }
    }
    let lookalikes = [
        "could you check the friday price cheers",
        "確認したいことがあるので、失礼します、もう一つ質問です",
        "我們去拜拜，價錢等一下再講",
        "tolong tulis namanya",
        "I am heading to the shop now for the monday price",
        "I will call you in a second",
        "the fire drill is tomorrow, not an emergency",
    ];
    for line in lookalikes {
        let hit = enters_wrap(line) || crate::urgency::is_urgent(line) || crate::locale::asks_to_hold(line);
        if hit {
            bad.push(format!("lookalike matched: {line}"));
        } else {
            passed += 1;
        }
    }
    assert!(bad.is_empty(), "{passed}/15 passed\n{}", bad.join("\n"));
    assert_eq!(passed, 15, "passed {passed}/15");
}
