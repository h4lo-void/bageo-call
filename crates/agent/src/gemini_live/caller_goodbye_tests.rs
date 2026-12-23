//! What a caller says that only looks like a goodbye, next to real ones.

use super::*;
use crate::closing::{ClosingEvent, ClosingMachine};

/// The caller's words after some talk, judged as the live session judges them.
fn hears(line: &str) -> crate::closing::ClosingStep {
    let mut m = ClosingMachine::new("zh-TW");
    let talk = "我是宅配司機，明天下午有個包裹要送過去給王先生";
    m.on_caller(talk, talk, caller_wraps_up(talk), false);
    m.on_caller(line, line, caller_wraps_up(line), false)
}

#[test]
fn everyday_sentences_that_look_like_a_goodbye_do_not_end_the_call() {
    let mut bad = Vec::new();
    for line in [
        "約個時間再見面",
        "我們下次再見面談",
        "希望可以再見到他",
        "我想先掛號",
        "我想先掛個號",
        "先掛急診",
        "我想查一下我的包裹，麻煩你了",
        "幫我改到明天下午，麻煩您了",
        "我打來是要祝你生日快樂",
        "那就這樣處理",
        "那就先這樣做",
        "我想訂位，唔該",
        "幫我叫陳生聽電話唔該",
        "I sent the package by EMS.",
        "I can pay by EFT.",
        "The doctor wants to see you today.",
        "I really need to see you.",
        "先日はありがとうございました。",
        "昨日はありがとうございました",
        "Mein Sohn sagt immer Baba.",
        "我初二要回去拜拜",
        "I will be on standby.",
        "Le dejo mi número.",
    ] {
        let step = hears(line);
        if caller_wraps_up(line) || step.ends_call || matches!(step.event, ClosingEvent::CallerFarewell | ClosingEvent::CallerPreClosing) {
            bad.push(format!("{line} {step:?}"));
        }
    }
    assert!(bad.is_empty(), "taken for a goodbye:\n{}", bad.join("\n"));
}

#[test]
fn real_goodbyes_still_end_the_call_in_every_core_language() {
    let mut bad = Vec::new();
    for line in [
        "好，那就這樣，掰",
        "麻煩你了，再見",
        "那就麻煩你了",
        "好，那就這樣，麻煩你了",
        "先掛了",
        "好，我先掛電話",
        "那先掛囉",
        "再見",
        "好，再見囉",
        "祝您生活愉快",
        "祝你一切順利",
        "好，就這樣子",
        "唔該晒，拜拜",
        "唔該晒",
        "好，先咁啦，唔該",
        "冇嘢喇，唔該",
        "好的，再见",
        "那就先这样吧",
        "OK bye",
        "好bye",
        "Okay, bye bye",
        "Goodbye",
        "I'll see you tomorrow",
        "Okay, see you",
        "では、失礼します",
        "かしこまりました。ご利用ありがとうございました。",
        "네, 들어가세요",
        "끊을게요",
        "Vale, adiós",
        "Hasta luego",
        "Merci, au revoir",
        "Bonne journée",
        "Danke, tschüss",
        "Okay, baba",
        "Danke, baba!",
        "Obrigado, tchau",
        "Até logo",
    ] {
        if !hears(line).ends_call {
            bad.push(line);
        }
    }
    assert!(bad.is_empty(), "no goodbye any more:\n{}", bad.join("\n"));
}
