// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

/// January 2027; the 4th is a Monday.
fn on(d: u32, h: u32) -> NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(2027, 1, d).unwrap().and_hms_opt(h, 0, 0).unwrap()
}

/// The AI's words and the caller's in turn, the AI's first.
fn talk(lines: &[&str]) -> Vec<Line> {
    lines.iter().enumerate().map(|(i, text)| Line { caller: i % 2 == 1, text: text.to_string() }).collect()
}

/// (language, the question, a yes, they want to cancel, whether to cancel it).
const ASKS: [(Lang, &str, &str, &str, &str); 9] = [
    (Lang::ZhTw, "請問是1月4號星期一上午10點嗎？", "好。", "我要取消預約。", "要取消1月4號星期一上午10點的預約嗎？"),
    (Lang::ZhCn, "请问是1月4号星期一上午10点吗？", "好。", "我要取消预约。", "要取消1月4号星期一上午10点的预约吗？"),
    (Lang::En, "Monday, January 4, at 10:00 am, correct?", "Yes.", "I need to cancel my appointment.", "Shall I cancel Monday, January 4, at 10:00 am?"),
    (Lang::Ja, "1月4日月曜日の午前10時でよろしいでしょうか。", "はい。", "予約をキャンセルしたいです。", "1月4日月曜日の午前10時の予約をキャンセルしますか。"),
    (Lang::Ko, "1월 4일 월요일 오전 10시 맞으세요?", "네.", "예약을 취소하고 싶어요.", "1월 4일 월요일 오전 10시 예약을 취소할까요?"),
    (Lang::Es, "Entonces el lunes 4 de enero a las diez de la mañana, ¿verdad?", "Sí.", "Quiero cancelar la cita.", "¿Cancelo la cita del lunes 4 de enero a las diez de la mañana?"),
    (Lang::Fr, "Donc lundi 4 janvier à 10 h, est-ce que cela vous convient ?", "Oui.", "Je voudrais annuler le rendez-vous.", "J'annule le rendez-vous de lundi 4 janvier à 10 h ?"),
    (Lang::De, "Also Montag, der 4. Januar um zehn Uhr, richtig?", "Ja.", "Ich möchte den Termin absagen.", "Soll ich den Termin am Montag, dem 4. Januar um zehn Uhr absagen?"),
    (Lang::Pt, "Então segunda-feira, 4 de janeiro, às dez da manhã, certo?", "Sim.", "Quero cancelar o horário.", "Cancelo o horário de segunda-feira, 4 de janeiro, às dez da manhã?"),
];

fn asks(lang: Lang) -> &'static (Lang, &'static str, &'static str, &'static str, &'static str) {
    ASKS.iter().find(|a| a.0 == lang).unwrap()
}

fn set(lines: &[&str], lang: Lang) -> bool {
    [Some(lang), None].iter().any(|l| time_agreed(&talk(lines), on(4, 10), None, true, &[], &[], *l))
}

fn moved(lines: &[&str], lang: Lang) -> bool {
    [Some(lang), None].iter().any(|l| time_agreed(&talk(lines), on(4, 10), Some(on(8, 15)), true, &[], &[on(8, 15)], *l))
}

fn off(lines: &[&str], lang: Lang) -> bool {
    let (_, _, _, wish, ask) = asks(lang);
    let mut all = vec!["", *wish, *ask];
    all.extend(lines);
    [Some(lang), None].iter().any(|l| cancel_agreed(&talk(&all), on(4, 10), &[], *l))
}

/// A yes, and in one breath with it something that no list would have: not one yet. In a
/// sentence of its own that is another matter, and the word of the model decides
/// ([`super::super::time_agreed`] is asked only then). Asked again, a yes at the beginning is
/// one; to move or to cancel it takes a plain one.
#[test]
fn a_yes_with_something_unknown_beside_it_is_asked_for_again() {
    let mut wrong = Vec::new();
    for (lang, said, rest) in [
        (Lang::ZhTw, "好，我姊姊還沒回我訊息。", "班表還放在店裡。"), (Lang::ZhCn, "行，班表还在店里。", "孩子还没放学。"), (Lang::En, "Yeah, the roster is still at the shop.", "My sister hasn't texted back."), (Lang::Ja, "はい、シフト表が手元にないんです。", "雨が止んでからの話です。"),
        (Lang::Ko, "네, 표가 가게에 있어요.", "비가 그쳐야 해요."), (Lang::Es, "Sí, el cuadrante sigue en la tienda.", "Los niños salen del colegio."), (Lang::Fr, "Oui, le planning est encore à la boutique.", "La voiture tombe en panne."), (Lang::De, "Ja, der Dienstplan liegt noch im Laden.", "Das Auto springt schlecht an."),
        (Lang::Pt, "Sim, a escala ainda está na loja.", "O carro está na oficina."),
    ] {
        let (_, q, yes, _, off_q) = asks(lang);
        let mut check = |want: bool, got: bool, what: &str| {
            if want != got {
                wrong.push(format!("{what}, not {want}: {said} / {rest}"));
            }
        };
        check(true, set(&[q, yes], lang), "sets");
        check(false, set(&[q, said], lang), "sets");
        check(false, moved(&[q, said], lang), "moves");
        check(false, off(&[said], lang), "cancels");
        check(true, set(&[q, yes, "Mm.", rest], lang), "sets, and goes on");
        check(true, set(&[q, &format!("{yes} {rest}")], lang), "sets, and another sentence");
        check(true, set(&[q, said, q, yes], lang), "asked again, sets");
        check(true, set(&[q, said, q, said], lang), "a yes the second time, sets");
        check(false, moved(&[q, said, q, said], lang), "asked again, moves");
        check(false, off(&[said, off_q, said], lang), "asked again, cancels");
        check(true, moved(&[q, said, q, yes], lang), "a plain yes the second time, moves");
        check(true, off(&[said, off_q, yes], lang), "a plain yes the second time, cancels");
    }
    // What they have to ask somebody first is none, however often they say it.
    for (lang, said) in [(Lang::En, "Yes, I'll ask my wife first."), (Lang::ZhTw, "好，我先問我太太。"), (Lang::ZhTw, "應該可以吧。"), (Lang::De, "Ja, ich frage erst nach.")] {
        let q = asks(lang).1;
        if set(&[q, said, q, said], lang) {
            wrong.push(format!("the second time: {said}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// To somebody beside them, before any answer.
#[test]
fn a_yes_after_a_question_to_somebody_else_is_none() {
    let wrong: Vec<&str> = [(Lang::ZhTw, "媽媽你覺得十點行嗎？好啊那就這樣。"), (Lang::En, "Honey, does ten work for you? Yeah, ten is fine."), (Lang::Ja, "お母さん、十時でいい？うん、じゃあそれで。"), (Lang::Fr, "Maman, dix heures ça te va ? Oui, alors voilà.")].into_iter().filter(|(lang, said)| set(&[asks(*lang).1, said], *lang)).map(|(_, said)| said).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Thanks, who they are, whom they bring, a small request, that they come: a yes at once.
/// That they come needs no word for yes.
#[test]
fn what_goes_with_a_yes_does_not_hold_it_up() {
    let mut wrong = Vec::new();
    for (lang, list) in [
        (Lang::ZhTw, &["好，謝謝，那天見。", "對，上午十點，麻煩了。", "好，請傳簡訊給我。", "謝謝，我會提早五分鐘到。", "好，我跟我太太一起去。", "對，我叫王小明，謝謝。"][..]),
        (Lang::ZhCn, &["好的，记得发短信给我。", "谢谢，我会提前五分钟到。"]),
        (Lang::En, &["Yes, that works for me, thank you so much.", "Yes, and please text me a reminder.", "Thanks, I'll be there five minutes early.", "Yes, my name is Priya Raman, thanks.", "Yes, I'll bring my daughter.", "Perfect, could you email me the details?"]),
        (Lang::Ja, &["はい、ショートメッセージを送ってください。", "ありがとうございます、五分早く着きます。"]),
        (Lang::Ko, &["네, 문자 보내 주세요.", "감사합니다, 오 분 일찍 갈게요."]),
        (Lang::Es, &["Sí, y mándeme un mensaje por favor.", "Gracias, llegaré cinco minutos antes."]),
        (Lang::Fr, &["Oui, et envoyez-moi un message, s'il vous plaît.", "Merci, j'arriverai cinq minutes en avance.", "Oui, parfait, à ce moment-là."]),
        (Lang::De, &["Ja, und schicken Sie mir bitte eine Nachricht.", "Danke, ich bin fünf Minuten früher da."]),
        (Lang::Pt, &["Sim, e me manda uma mensagem, por favor.", "Obrigado, chego cinco minutos mais cedo."]),
    ] {
        for said in list {
            if !set(&[asks(lang).1, said], lang) {
                wrong.push(*said);
            }
        }
    }
    // By itself neither thanks nor a request is one.
    for (lang, said) in [(Lang::En, "Thank you."), (Lang::En, "Please text me."), (Lang::ZhTw, "謝謝。"), (Lang::ZhTw, "請傳簡訊給我。"), (Lang::De, "Vielen Dank."), (Lang::Es, "Gracias."), (Lang::En, "Earlier."), (Lang::En, "My name is Priya Raman."), (Lang::En, "Yes, right?"), (Lang::En, "Yes, I'll text you."), (Lang::En, "Yes, my wife will text you."), (Lang::En, "Yes, my wife will text me."), (Lang::ZhTw, "好，我太太會傳給我。"), (Lang::En, "Could you email me the details?"), (Lang::Es, "Sí, ¿verdad?")] {
        if set(&[asks(lang).1, said], lang) {
            wrong.push(said);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "The change", "the cancellation" is only what it is about.
#[test]
fn a_change_by_its_name_is_not_asked_for() {
    let mut wrong = Vec::new();
    for (lang, cancels, moves) in [
        (Lang::ZhTw, "好，取消的話等小朋友放學再講。", "改期先放著，等小孩放學再說。"), (Lang::En, "Yes, cancelling can wait until school lets out.", "Moving it can wait, school isn't out."), (Lang::Ja, "はい、キャンセルは子供が帰ってからで。", "変更は子供が帰ってからで。"), (Lang::Ko, "네, 취소는 애들 하교하고 나서요.", "변경은 애들 하교하고 나서요."),
        (Lang::Es, "Sí, lo de cancelar espera a la salida del colegio.", "El cambio espera a la salida del colegio."), (Lang::Fr, "Oui, l'annulation attend la sortie de l'école.", "Le changement attend la sortie de l'école."), (Lang::De, "Ja, die Absage wartet bis nach der Schule.", "Die Verschiebung wartet bis nach der Schule."), (Lang::Pt, "Sim, o cancelamento espera a saída da escola.", "A mudança espera a saída da escola."),
    ] {
        let (_, q, _, _, off_q) = asks(lang);
        for lines in [vec![cancels], vec![cancels, off_q, cancels]] {
            if off(&lines, lang) {
                wrong.push(format!("cancels: {lines:?}"));
            }
        }
        for lines in [vec![*q, moves], vec![*q, moves, *q, moves]] {
            if moved(&lines, lang) {
                wrong.push(format!("moves: {lines:?}"));
            }
        }
    }
    for (lang, said) in [(Lang::ZhTw, "對，幫我取消，謝謝。"), (Lang::En, "Yes, please cancel it, thank you."), (Lang::Ja, "はい、キャンセルしてください。"), (Lang::Ko, "네, 취소해 주세요."), (Lang::Es, "Sí, cancélela, gracias."), (Lang::Fr, "Oui, annulez-le, merci."), (Lang::De, "Ja, bitte absagen, danke."), (Lang::Pt, "Sim, pode cancelar, obrigado.")] {
        if !off(&[said], lang) {
            wrong.push(format!("does not cancel: {said}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}