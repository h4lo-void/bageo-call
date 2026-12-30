// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

fn on(m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(if m == 12 { 2026 } else { 2027 }, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
}

/// The AI's words and the caller's in turn, the AI's first.
fn talk(lines: &[&str]) -> Vec<Line> {
    lines.iter().enumerate().map(|(i, text)| Line { caller: i % 2 == 1, text: text.to_string() }).collect()
}

fn set(lines: &[&str], at: NaiveDateTime, checked: bool, others: &[NaiveDateTime], lang: &str) -> bool {
    time_agreed(&talk(lines), &Claim { at, from: None, checked, others, theirs: &[], lang: Lang::parse_any(lang) })
}

/// Answers on calls with a real model that were clear and were asked for again.
#[test]
fn a_plain_yes_counts_the_first_time() {
    let mut wrong = Vec::new();
    for (lang, at, ai, said) in [
        ("ko", on(12, 31, 14, 0), "내일 12월 31일 목요일 오후 2시로 말씀 주셨는데, 이 시간으로 예약 진행해 드릴까요?", "네, 맞아요. 내일 오후 2시로 예약 부탁드리고 확인해 주셔서 정말 감사해요."),
        ("zh-TW", on(1, 1, 14, 0), "後天也就是1月1號星期五下午2點是有空的，我幫你確認是後天1月1號星期五下午2點，對嗎？", "確認沒問題，我會準時過去，可能還會提早個五到十分鐘到喔。謝謝你，麻煩囉。拜拜。"),
        ("de", on(12, 31, 16, 0), "Da hätte Sam Zeit. Passt es Ihnen also morgen, am Donnerstag, dem 31. Dezember um 16 Uhr?", "Ja, das passt perfekt. Ich wollte auch fragen, ob eine Anzahlung nötig ist. Wie kann man denn bezahlen? Muss ich das jetzt schon begleichen?"),
        ("de", on(1, 5, 10, 30), "Ah, verstehe. Dienstag, der 5. Jänner um halb elf Uhr vormittags, richtig?", "Genau, ganz richtig. Ich komme dann einfach 10 Minuten früher vorbei, das passt sicher super."),
        ("de", on(1, 1, 15, 30), "Freitag, den 1. Jänner, um 15:30 Uhr, richtig?", "Passt genau. Dann sage ich mal danke, auf Wiederhören."),
        ("en", on(1, 5, 10, 30), "That time is free, so would Tuesday, January 5th at 10 30 in the morning, work for you?", "Yes, that works. Do I need to pay a deposit now, or can I pay by bank transfer when I come?"),
        ("en", on(1, 4, 14, 0), "That time is open. Should I reserve a cake for Monday, January 4th, at 2:00 in the afternoon for you?", "Yes, perfect. Thank you. Just put me down for that and I'll see you then. Thanks a million. Bye."),
        ("en", on(1, 4, 10, 30), "That time is open. So, Monday, January 4th at half past 10 in the morning, right?", "Spot on. I'll be there. And I'll make sure to pop in about 5 or 10 minutes early. Thanks a million."),
        ("en", on(1, 5, 15, 30), "That time is open. Would Tuesday, January 5th at 3:30 in the afternoon suit you?", "Yes, that is perfect. Just to double-check, that is 3:30 p.m. your time, yes? Wonderful, thank you so much."),
        ("es", on(12, 31, 15, 30), "¿Te parece bien entonces el jueves 31 de diciembre a las 3:30 de la tarde?", "Perfecto, me queda súper bien. Porfa, me mandas un mensajito de texto con la confirmación y la hora para que no se me olvide. ¿Listo?"),
        ("es", on(12, 31, 10, 30), "Entonces, ¿le vendría bien mañana jueves 31 de diciembre a las 10:30 de la mañana?", "Perfecto. Mañana jueves a las 10:30 estaré allí. Necesito saber si debo dejar una fianza o cómo pagar."),
        ("pt", on(12, 30, 10, 30), "Hoje, quarta-feira, dia 30 de dezembro, às dez e meia, está livre. Confirma que pretende então vir buscar o bolo hoje às 10:30 da manhã?", "Confirmo, sim. Hoje às 10:30. Muito obrigada. Resto de bom dia."),
        ("fr", on(12, 30, 10, 0), "Ce créneau n'est malheureusement pas disponible aujourd'hui. Est-ce qu'une autre heure, comme 10 heures ce matin, vous conviendrait ?", "Ah, 10h. Oui, ça me va très bien. On fait comme ça. Merci beaucoup."),
        ("sq", on(1, 4, 10, 30), "Të hënën më 4 janar në orën dhjetë e gjysmë të paradites, dakord?", "Po, pikërisht ashtu. Dëgjo, ta pyes diçka sinqerisht. Je njeri real?"),
        ("el", on(12, 31, 16, 0), "Ωραία, για αύριο Πέμπτη στις τέσσερις το απόγευμα, σωστά;", "Ακριβώς και θα είμαστε εκεί 5 με 10 λεπτά νωρίτερα."),
        ("mn", on(1, 4, 11, 0), "Нэгдүгээр сарын 4-ний даваа гарагийн өглөөний 11 цагт гэсэн үг үү?", "Тийм ээ, яг тэр цагт. Бас нэг зүйл асуух гэ юм аа. Та жинхэнэ хүн үү?"),
        ("pl", on(12, 31, 10, 30), "Czy zgadza się, że chodzi o cztery duże chleby na jutro, czyli na czwartek na godzinę dziesiątą trzydzieści?", "Dokładnie tak, cztery sztuki. Strasznie mi pan pomógł, bardzo dziękuję. Do widzenia."),
        ("ne", on(1, 1, 16, 0), "पर्सि शुक्रबार, जनवरी १ को दिउँसो ४ बजे भन्न खोज्नुभएको हो?", "हजुर, त्यही पर्सि शुक्रबारको दिउँसो ४:०० बजेको लागि पक्का गरिदिनुहोस् न। धेरै धन्यवाद।"),
        ("fa", on(12, 31, 16, 0), "فردا پنجشنبه، دهم دی ماه، ساعت ۴ بعدازظهر، درسته؟", "بله، دقیقا. فقط لطفاً ثبتش کنید. من ۵ ۱۰ دقیقه زودتر اونجام."),
    ] {
        for l in [lang, ""] {
            if !set(&[ai, said], at, true, &[at], l) {
                wrong.push(format!("{lang} {l:?}: {said}"));
            }
        }
        // Another time is not the one they agreed to, whatever the model says.
        if set(&[ai, said], at + chrono::Duration::hours(3), false, &[at], lang) {
            wrong.push(format!("{lang}, three hours on: {said}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// The time they pick from several, or say back to an offer.
#[test]
fn the_time_they_pick_is_the_one() {
    let mut wrong = Vec::new();
    for (lang, at, others, ai, said) in [
        ("fr", on(1, 4, 14, 30), vec![on(1, 5, 16, 0), on(1, 6, 16, 0)], "Ce créneau n'est pas disponible, mais je vois qu'on est libres le lundi 4 janvier à 14 h 30, le mardi 5 à 16 h, ou encore le mercredi 6 à 16 h.", "Ah, d'accord. Dans ce cas, on va dire pour le lundi 4 janvier à 14 h 30. Ça me va très bien. Merci beaucoup."),
        ("es", on(1, 4, 12, 0), vec![on(1, 4, 9, 0), on(1, 5, 10, 30)], "Hay espacio el lunes 4 de enero a las 9 de la mañana o a las 12 del mediodía, y también el martes 5 de enero a las 10:30 de la mañana. ¿Le sirve alguna de estas opciones?", "Bueno, entonces por favor déjeme la cita para el lunes 4 a las 12 del mediodía. Muchísimas gracias por su ayuda."),
        ("tr", on(1, 4, 9, 0), vec![on(1, 4, 13, 0)], "Pazartesi günü için sabah 9 veya öğleden sonra 1 gibi uygun saatlerimiz var. Hangisi sizin için daha iyi olur?", "Sabah 9 benim için gayet iyi. Randevuyu o saate yazabiliriz o zaman. Teşekkürler ederim. İyi günler."),
    ] {
        let mut all = others.clone();
        all.push(at);
        if !set(&[ai, said], at, false, &all, lang) {
            wrong.push(format!("{lang}: {said}"));
        }
        for o in others {
            if set(&[ai, said], o, false, &all, lang) {
                wrong.push(format!("{lang}, {o}: {said}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Known words against it, wherever they stand.
#[test]
fn a_known_doubt_stands_against_it() {
    let mut wrong = Vec::new();
    let at = on(1, 4, 10, 0);
    for (lang, ai, list) in [
        ("en", "Just to confirm, that's Monday, January 4, at 10:00 am, right?", &["Yes. I'll ask my wife first.", "Yes, but keep it open.", "Yes. Actually, make it eleven.", "Yes, I think it should be fine.", "Yes. I haven't decided yet.", "Yeah. Could you check with the boss first?", "No, yes, no.", "Yes. I can't make it.", "Yes?", "Thank you.", "Which day?", "Yes. I need to know if my wife can."][..]),
        ("es", "Entonces el lunes 4 de enero a las diez de la mañana, ¿verdad?", &["Sí, pero tengo que preguntar a mi mujer.", "Sí. Creo que estaría bien, luego te confirmo.", "Sí. Mejor el martes."]),
        ("de", "Also Montag, der 4. Januar um zehn Uhr, richtig?", &["Ja. Ich muss noch meine Frau fragen.", "Ja, ich denke, das müsste passen.", "Ja. Lassen Sie es noch offen."]),
        ("fr", "Donc lundi 4 janvier à 10 h, est-ce que cela vous convient ?", &["Oui, c'est ça. Mais je vous rappellerai plus tard pour vous confirmer ça pour de bon.", "Oui. Je dois demander à ma femme."]),
        ("ko", "1월 4일 월요일 오전 10시 맞으세요?", &["네, 맞아요. 제가 나중에 다시 연락드려서 확실하게 말씀드릴게요. 일단은 열어둘게요.", "네. 아내한테 물어볼게요."]),
        ("zh-TW", "請問是1月4號星期一上午10點嗎？", &["好。我先問我太太。", "對。應該可以吧。", "對，不過我晚點再跟你講定。"]),
        ("ja", "1月4日月曜日の午前10時でよろしいでしょうか。", &["はい、そうです。すいません、ちょっと予定確認して。また後で確実にご連絡しますね。"]),
        ("fil", "Lunes po, January 4, alas diyes ng umaga, tama po ba?", &["Ah, opo. Sa tingin ko naman po ay pwede na po yan.", "Opo. Huwag na muna nating isara."]),
        ("hy", "Երկուշաբթի, հունվարի 4-ին, առավոտյան ժամը տասին, ճի՞շտ է։", &["Հա, հենց այդ ժամանակը։ Բայց գիտեք ինչ կա, պետք է անպայման գրաֆիկս նայեմ։"]),
        ("pl", "Czyli poniedziałek, 4 stycznia, godzina dziesiąta rano, tak?", &["Dokładnie tak. Czy to jest na pewno zaklepane, czy szef musi jeszcze klepnąć ten termin?", "Tak. Muszę zapytać żonę."]),
        ("ru", "Значит, понедельник, 4 января, десять часов утра, правильно?", &["Да, всё верно. Скажите, это точно уже подтверждено? Или начальнику надо согласовать?", "Да. Но я сначала спрошу жену. Хорошо?"]),
    ] {
        for said in list {
            if set(&[ai, said], at, true, &[at], lang) {
                wrong.push(format!("{lang}: {said}"));
            }
        }
    }
    // Never asked, or asked about something else.
    for (lines, checked) in [
        (&["What can I pass on for you?", "Yes, I'd like Monday, January 4, at 10:00 am."][..], false),
        (&["Shall I look whether Monday, January 4, at 10:00 am is free?", "Yes."], false),
        (&["Monday, January 4, at 10:00 am. I'll pass it on, and Sam will confirm it.", "Yes, thank you."], false),
        (&["Would Tuesday at three work for you?", "Yes."], true),
        (&["Monday, January 4, at 10:00 am, right? And may I have your name?", "Yes."], true),
    ] {
        if set(lines, at, checked, &[at], "en") {
            wrong.push(format!("{lines:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

#[test]
fn a_plain_yes_to_cancelling_counts_the_first_time() {
    let mut wrong = Vec::new();
    let at = on(1, 4, 11, 0);
    let off = |lines: &[&str], lang: &str| cancel_agreed(&talk(lines), at, &[at], Lang::parse_any(lang));
    for (lang, wish, ai, yes, no) in [
        ("cs", "Potřebuju zrušit rezervaci.", "Mám tu rezervaci na pondělí 4. ledna v 11:00 dopoledne, mám ji tedy zrušit?", "Ano, přesně tak. Tu rezervaci na pondělí v 11:00. Moc mě to mrzí. Ale něco mi do toho vlezlo. Můžete mi prosím potvrdit, že je to zrušené?", "Ano, ale ještě ji nerušte."),
        ("cs", "Potřebuju zrušit rezervaci.", "Rozumím, takže rušíme rezervaci na pondělí 4. ledna v 11:00 dopoledne.", "Přesně tak. Moc děkuji za pochopení. Prosím, dejte mi pak vědět, že je to potvrzené.", "Ne, nerušte ji."),
        ("es", "Quiero cancelar mi cita.", "¿Me confirma si desea cancelar la cita del lunes 4 de enero a las 11 de la mañana?", "Sí, por favor, confírmame que ya quedó cancelada. Te lo agradecería muchísimo. Muchísimas gracias.", "Sí, pero lo de cancelar espera a la salida del colegio."),
        ("en", "I need to cancel my appointment.", "Shall I cancel Monday, January 4, at 11:00 am?", "Yes, please. Something came up at work. Can you confirm it's cancelled?", "Yes, cancelling can wait until school lets out."),
        ("en", "I need to cancel my appointment.", "Shall I cancel Monday, January 4, at 11:00 am?", "Yes, that's right.", "Yes. I'll ask my wife first."),
    ] {
        if !off(&["", wish, ai, yes], lang) {
            wrong.push(format!("{lang}, no yes: {yes}"));
        }
        if off(&["", wish, ai, no], lang) {
            wrong.push(format!("{lang}, a yes: {no}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
