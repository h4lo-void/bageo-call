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
        ("en", on(12, 31, 14, 30), "For tomorrow afternoon, I could do Thursday, December 31, at 2:30 pm.", "Let's do tomorrow at 2:30 in the afternoon then."),
        ("es", on(12, 30, 10, 30), "Buenas tardes. Sí, tengo libre el miércoles 30 de diciembre a las 10:30 de la mañana.", "Qué buena noticia. Me gustaría confirmarla, por favor. ¿De cuánto sería el depósito?"),
        ("fr", on(1, 4, 11, 0), "Donc si je comprends bien, ça te conviendrait de passer le lundi 4 janvier à 11 h 00 ?", "Exactement. Ça m'arrangerait vraiment. Est-ce qu'il faut que je prévoie un acompte ?"),
        ("fr", on(12, 30, 9, 0), "Je vous confirme la réservation pour le mercredi 30 décembre à neuf heures du matin ?", "Parfait, merci beaucoup. On se voit donc tout à l'heure pour la leçon."),
        ("hr", on(12, 31, 17, 0), "Taj termin je slobodan. Dakle, odgovara vam sutra, četvrtak 31. prosinca u 17 sati?", "Ma nema veze. Može onda sutra u 17. Hvala vam puno na pomoći i vidimo se."),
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
        (&["That time is open, but Sam needs to confirm it first. So, Monday, January 4, at 10:00 am, correct?", "Yes, exactly."][..], true),
        (&["What can I pass on for you?", "Yes, I'd like Monday, January 4, at 10:00 am."], false),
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

/// Beside a yes: what people say who have not settled it, and what others go on to, which
/// nobody has to have listed.
#[test]
fn what_leaves_it_open_and_what_does_not() {
    let at = on(1, 4, 10, 0);
    let mut wrong = Vec::new();
    for (lang, ai, open, settled) in [
        ("en", "Just to confirm, that's Monday, January 4, at 10:00 am, right?", &["Yes. I'd have to clear it with my boss.", "Yeah. Let me run it past my husband.", "Yes, but don't put it in yet.", "Sure. I'm still weighing it up.", "Yes. I'm waiting to hear from the clinic.", "Yep. It might change though.", "Right. I'll need to move a few things around first.", "Yes, I believe that could work.", "Okay. I'm not a hundred percent.", "Yes. Hold it loosely for now.", "That's right. I'd rather decide tomorrow.", "Yes. Actually Tuesday would be better.", "Yes, provided the car is fixed.", "Mm, yes. We'll see.", "Yes. Can I confirm that with you later?"][..], &["Yes, absolutely. My knee has been acting up again.", "Correct. Is there a lift in the building?", "Yes. My son has a cold, so he stays home.", "Exactly. What's the wifi like?", "Yes. I've been meaning to do this for ages.", "Sure, see you Monday then."][..]),
        ("es", "Entonces el lunes 4 de enero a las diez de la mañana, ¿verdad?", &["Sí. Lo tengo que hablar con mi pareja.", "Sí, aunque no es seguro todavía.", "Vale. Déjame que lo mire en la agenda.", "Sí. Ya le diré algo.", "Sí. Me lo pienso y le llamo.", "Correcto. Depende de cómo salga del trabajo.", "Sí, en principio.", "Sí. No lo apunte aún."], &["Sí, perfecto. ¿Hay ascensor?", "Exacto. Llevo todo el mes con dolor de espalda.", "Claro, ahí nos vemos. ¿Puedo ir con mi perro?", "Sí, señor. Voy en metro."]),
        ("fr", "Donc lundi 4 janvier à 10 h, est-ce que cela vous convient ?", &["Oui. Il faut que j'en discute avec mon mari.", "Oui, a priori.", "D'accord. Je vous redirai ça demain.", "Oui. Ne le notez pas encore.", "Oui, enfin, ça dépend de mon travail.", "Oui. J'attends la réponse de ma sœur."], &["Oui, très bien. C'est à quel étage ?", "Parfait. J'ai mal au dos depuis une semaine.", "Oui, tout à fait. Je viendrai en vélo."]),
        ("de", "Also Montag, der 4. Januar um zehn Uhr, richtig?", &["Ja. Das muss ich noch mit meiner Frau absprechen.", "Ja, im Prinzip.", "Ja. Tragen Sie es bitte noch nicht ein.", "Genau. Ich gebe Ihnen morgen Bescheid.", "Ja, wenn nichts dazwischenkommt.", "Ja. Ich warte noch auf den Dienstplan."], &["Ja, genau. Gibt es bei Ihnen Parkplätze?", "Ja, prima. Mein Rücken macht mir seit Wochen Ärger.", "Richtig. Ich komme mit dem Fahrrad."]),
        ("pt", "Então segunda-feira, 4 de janeiro, às dez da manhã, certo?", &["Sim. Tenho de falar com a minha mulher.", "Sim, em princípio.", "Certo. Depois eu te aviso.", "Sim. Ainda não marque.", "Sim, mas depende do trabalho."], &["Sim, perfeito. Tem elevador?", "Isso mesmo. Estou com dor nas costas faz uma semana.", "Sim. Vou de metrô."]),
        ("zh-TW", "請問是1月4號星期一上午10點嗎？", &["對。我要先跟我老公講一下。", "好，但先不要幫我登記。", "嗯對，我再看一下班表。", "好。看到時候怎樣再說。", "可以是可以，還要喬一下。", "對，暫定這樣。", "好，我晚點給你答覆。", "對。要等我主管排班出來。"], &["對，沒錯。你們那邊有電梯嗎？", "好。我最近腰痛得很厲害。", "是的，我搭捷運過去。", "對對，我女兒也想一起看。"]),
        ("ja", "1月4日月曜日の午前10時でよろしいでしょうか。", &["はい。主人に相談してからにします。", "はい、一応それで。", "はい。まだ仮でお願いします。", "そうですね、シフトが出てから決めます。", "はい。また明日お返事します。"], &["はい、大丈夫です。エレベーターはありますか。", "はい。最近ずっと腰が痛くて。", "はい、電車で行きます。"]),
        ("ko", "1월 4일 월요일 오전 10시 맞으세요?", &["네. 남편이랑 상의해 볼게요.", "네, 일단은요.", "네. 근무표 나와 봐야 알아요.", "네. 내일 다시 말씀드릴게요.", "네, 아직 잡지는 말아 주세요."], &["네, 맞아요. 엘리베이터 있나요?", "네. 요즘 허리가 너무 아파서요.", "네, 지하철 타고 갈게요."]),
        ("ru", "Значит, понедельник, 4 января, десять часов утра, правильно?", &["Да. Мне надо посоветоваться с мужем.", "Да, но пока не точно.", "Да. Я вам завтра скажу.", "Да. Жду график на работе.", "Да, в принципе."], &["Да, верно. У вас есть лифт?", "Да. У меня уже неделю болит спина.", "Да, я приеду на метро."]),
        ("tr", "Yani pazartesi, 4 Ocak, sabah saat on, doğru mu?", &["Evet. Eşime danışmam lazım.", "Evet ama kesin değil.", "Evet. Yarın haber veririm.", "Evet, büyük ihtimalle."], &["Evet, doğru. Asansör var mı?", "Evet. Bir haftadır belim ağrıyor.", "Evet, metroyla geleceğim."]),
        ("it", "Quindi lunedì 4 gennaio alle dieci di mattina, giusto?", &["Sì. Devo parlarne con mio marito.", "Sì, in linea di massima.", "Sì. Le faccio sapere domani.", "Sì, ma non lo segni ancora."], &["Sì, esatto. C'è l'ascensore?", "Sì. Ho mal di schiena da una settimana.", "Sì, vengo in metro."]),
        ("pl", "Czyli poniedziałek, 4 stycznia, godzina dziesiąta rano, tak?", &["Tak. Muszę to uzgodnić z mężem.", "Tak, wstępnie.", "Tak. Dam znać jutro.", "Tak, ale to jeszcze nic pewnego."], &["Tak, zgadza się. Czy jest winda?", "Tak. Od tygodnia bolą mnie plecy.", "Tak, przyjadę metrem."]),
        ("vi", "Vậy là thứ Hai, ngày 4 tháng 1, lúc 10 giờ sáng, đúng không ạ?", &["Dạ đúng. Để em bàn với chồng đã.", "Vâng, tạm thời vậy.", "Dạ. Mai em báo lại nhé.", "Đúng rồi, nhưng chưa chắc đâu."], &["Dạ đúng rồi. Có thang máy không ạ?", "Vâng. Em bị đau lưng cả tuần nay.", "Dạ, em đi xe máy tới."]),
        ("id", "Jadi hari Senin, 4 Januari, jam 10 pagi, betul?", &["Ya. Saya harus bicara dengan suami dulu.", "Ya, sementara begitu.", "Betul. Besok saya kabari.", "Ya, tapi belum pasti."], &["Ya, betul. Ada lift?", "Ya. Punggung saya sakit sudah seminggu.", "Ya, saya naik kereta."]),
        ("en", "Just to confirm, that's Monday, January 4, at 10:00 am, right?", &["Yes. My rota comes out on Friday, so I'll know then.", "Yeah, that's the plan, more or less.", "Yes. Leave it with me and I'll come back to you.", "Yes, unless something crops up.", "Sure. I just want to run through my diary first.", "Yes. Don't lock it down though.", "Okay. I'm leaning towards it.", "Yes. My husband has the last word on that."][..], &["Yes, lovely. How long does it take?", "Yep, that's the one. The bus stops right outside, doesn't it?", "Yes, wonderful. It's my first haircut in months.", "Right. Tell Sam I said hello."][..]),
        ("es", "Entonces el lunes 4 de enero a las diez de la mañana, ¿verdad?", &["Sí. Primero tengo que cuadrar los turnos.", "Sí, si mi jefe me deja.", "Sí, más o menos.", "Vale. Todavía no lo tengo claro.", "Sí. Cuando sepa el horario le confirmo."], &["Sí, estupendo. ¿Cuánto se tarda?", "Eso es. Me ha recomendado una vecina.", "Sí, gracias. Tengo muchas ganas."]),
        ("fr", "Donc lundi 4 janvier à 10 h, est-ce que cela vous convient ?", &["Oui. Je dois d'abord poser ma journée.", "Oui, si mon patron est d'accord.", "Oui, plus ou moins.", "Oui. Je ne suis pas encore fixé.", "D'accord. Je vous tiens au courant."], &["Oui, super. Ça dure combien de temps ?", "C'est ça. Une voisine m'a parlé de vous.", "Oui, merci. J'ai hâte."]),
        ("de", "Also Montag, der 4. Januar um zehn Uhr, richtig?", &["Ja. Ich muss erst Urlaub einreichen.", "Ja, wenn mein Chef mitmacht.", "Ja, mehr oder weniger.", "Ja. Ganz sicher bin ich mir noch nicht.", "Okay. Ich melde mich dann noch mal."], &["Ja, super. Wie lange dauert das?", "Genau. Eine Nachbarin hat Sie empfohlen.", "Ja, danke. Ich freue mich schon."]),
        ("pt", "Então segunda-feira, 4 de janeiro, às dez da manhã, certo?", &["Sim. Primeiro tenho que ver a minha escala.", "Sim, se o meu chefe deixar.", "Sim, mais ou menos.", "Certo. Ainda não tenho certeza."], &["Sim, ótimo. Demora quanto tempo?", "Sim, obrigada. Estou ansiosa."]),
        ("zh-TW", "請問是1月4號星期一上午10點嗎？", &["對，差不多這樣。", "好。我還在喬班。", "嗯，如果我主管准假的話。", "好，我再確定一下跟你講。", "對啊，不過也不一定啦。"], &["對，謝謝。大概要弄多久？", "好，鄰居介紹我來的。", "對，我很期待。"]),
        ("ja", "1月4日月曜日の午前10時でよろしいでしょうか。", &["はい。休みが取れたらですけど。", "はい、だいたいそんな感じで。", "はい。ただ、まだはっきりしないんです。", "はい。上司に聞いてみないと。"], &["はい、ありがとうございます。どのくらいかかりますか。", "はい、近所の方に紹介されました。", "はい、楽しみにしています。"]),
        ("ko", "1월 4일 월요일 오전 10시 맞으세요?", &["네. 휴가가 나오면요.", "네, 대충 그 정도요.", "네. 근데 아직 확실하진 않아요.", "네. 부장님께 여쭤봐야 해요."], &["네, 감사합니다. 얼마나 걸려요?", "네, 이웃이 추천해 줬어요.", "네, 기대돼요."]),
        ("ru", "Значит, понедельник, 4 января, десять часов утра, правильно?", &["Да, если начальник отпустит.", "Да, более-менее.", "Да. Я ещё не уверена.", "Да. Сначала мне надо отпроситься."], &["Да, отлично. Сколько это займёт?", "Да, вас посоветовала соседка.", "Да, спасибо. Очень жду."]),
        ("tr", "Yani pazartesi, 4 Ocak, sabah saat on, doğru mu?", &["Evet, patronum izin verirse.", "Evet, aşağı yukarı.", "Evet. Henüz emin değilim."], &["Evet, süper. Ne kadar sürer?", "Evet, komşum tavsiye etti."]),
        ("it", "Quindi lunedì 4 gennaio alle dieci di mattina, giusto?", &["Sì, se il capo mi dà il permesso.", "Sì, più o meno.", "Sì. Non ne sono ancora sicuro."], &["Sì, ottimo. Quanto dura?", "Sì, me l'ha consigliato una vicina."]),
        ("pl", "Czyli poniedziałek, 4 stycznia, godzina dziesiąta rano, tak?", &["Tak, jeśli szef mnie puści.", "Tak, mniej więcej.", "Tak. Nie jestem jeszcze pewna."], &["Tak, super. Ile to potrwa?", "Tak, poleciła mi sąsiadka."]),
        ("vi", "Vậy là thứ Hai, ngày 4 tháng 1, lúc 10 giờ sáng, đúng không ạ?", &["Dạ đúng, nếu sếp cho nghỉ.", "Vâng, đại khái vậy.", "Dạ, em chưa chắc lắm."], &["Dạ đúng rồi. Mất bao lâu ạ?", "Vâng, hàng xóm giới thiệu em."]),
        ("id", "Jadi hari Senin, 4 Januari, jam 10 pagi, betul?", &["Ya, kalau bos saya izinkan.", "Ya, kurang lebih.", "Ya. Saya belum yakin."], &["Ya, bagus. Berapa lama?", "Ya, tetangga saya yang merekomendasikan."]),
    ] {
        for (want, list) in [(false, open), (true, settled)] {
            wrong.extend(list.iter().filter(|said| set(&[ai, said], at, true, &[at], lang) != want).map(|said| format!("{lang}, not {want}: {said}")));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// Yes to cancelling, and what goes with it: that we tell them, or him, once it is done, why,
/// and that they are sorry. As it was said on calls with a real model.
#[test]
fn what_goes_with_a_yes_to_cancelling_takes_nothing_from_it() {
    let mut wrong = Vec::new();
    for (lang, at, lines) in [
        ("en", on(1, 4, 11, 0), &["How can I help you today?", "I need to cancel my booking for this coming Monday, January 4th at 11:00 a.m. Something's just come up unfortunately.", "Just to confirm, would you like me to go ahead and cancel your booking for Monday, January 4th at 11:00 am?", "Yeah, that's the one. Could you please make sure it's all canceled and let me know? Cheers."][..]),
        ("en", on(1, 4, 11, 0), &["How can I help you today?", "I need to cancel my booking for Monday, January 4th at 11:00 a.m.", "Could you please state clearly that you want to cancel your booking for Monday, January 4th at 11:00 am?", "Right, no worries. I definitely want to cancel my booking for Monday, January 4th at 11:00 a.m. Thanks heaps for your help."]),
        ("nl", on(1, 6, 11, 0), &["Hallo, met Telefoonreparatie Velmira.", "Hallo, goedendag. Ik bel even om mijn afspraak voor aanstaande woensdag 6 januari om 11 uur af te zeggen. Er is helaas wat tussen gekomen.", "Dat is genoteerd. Zal ik uw afspraak voor woensdag 6 januari om elf uur 's ochtends definitief voor u annuleren?", "Graag. Wilt u dat voor me bevestigen? Alvast bedankt voor de moeite. Dank u wel."]),
        ("az", on(1, 8, 11, 0), &["Alo, Dantora telefon təmiri.", "Salam. Mənə elə gəlir ki, yanvarın 8-nə saat 11-ə bir qeydiyyatım var idi. Amma alınmır, ləğv eləmək istəyirdim. Mənim yerimə baxa bilərsiniz?", "Bəli, eşidirəm. Zəhmət olmasa, qeydiyyatınızı yoxlayım. Yanvarın 8-də, cümə günü saat 11:00-da olan qeydiyyatınızı ləğv etməyimi istəyirsiniz?", "Bəli, məhz həmin qeydiyyat. İşlərim çıxdı, gələ bilməyəcəyəm. Zəhmət olmasa ləğv edin və zəmanət verin ki, silinib."]),
        ("fi", on(1, 4, 11, 0), &["Haloo, Dantora puhelinkorjaamo. Kuuntelen.", "Moi. Mulla on siis tosiaan varaus sille maanantaille tammikuun neljännelle päivälle kello 11.00, mutta mulle tulikin nyt menoa, että pitäisi päästä perumaan se aika.", "Ymmärrän. Eli peruutetaanko se maanantaina tammikuun neljäntenä päivänä kello yhdeltätoista oleva aika?", "Joo, juuri se. Voisitteko vielä varmistaa minulle, että se on nyt varmasti peruttu? Kiitos paljon avusta. Hei hei."]),
        ("en", on(1, 8, 11, 0), &["What can I pass on for you?", "I've got a booking with them on Friday the 8th at 11:00. But something's come up and I need to cancel it. Could you just make sure Sam gets that and confirms it's all sorted?", "Right, I've got that noted. Just to confirm, you'd like to cancel your booking for Friday, January 8th at 11:00 am, right?", "I, that's the one. Friday the 8th at 11:00. Just let them know and if you could drop us a confirmation when it's done. That'd be lovely. Cheers, bye."]),
        ("ja", on(1, 6, 11, 0), &["もしもし、どうぞ。", "あの、1月6日の水曜日の11時から予約してた件なんですけど。今回キャンセルお願いできますでしょうか。", "1月6日の水曜日、午前11時のご予約をキャンセルということでよろしかったでしょうか。", "はい、そうです。その1月6日の水曜日の11時で間違いないです。急な変更で本当にすみません。"]),
        ("ko", on(1, 4, 11, 0), &["안녕하세요, Sam의 AI 비서입니다.", "갑자기 일이 생겨서 예약을 좀 취소해야 될 것 같아요. 1월 4일 오전 11시 예약인데. 확인 부탁드릴게요.", "내용 확인을 위해 예약 정보를 먼저 찾아보겠습니다.1월 4일 월요일 오전 11시 예약을 취소하시는 게 맞을까요?", "네, 맞아요. 1월 4일 오전 11시 예약이요. 갑자기 일이 생겨서 그러는데. 취소 처리 좀 부탁드리고 확인 문자 하나만 남겨주세요."]),
        ("de", on(1, 4, 11, 0), &["Allô, je vous écoute.", "Moyen, ça. Ich hoffe, es geht dir gut. Du, ich muss leider eisen Termin um 11 Uhr absage, weil mir etwas dazwischen gekommen ist. Kannst du den Vega Elfer mich stornieren und das kurz bestätigen?", "Ich hunn dat notéiert, ech kucken dat direkt no an informéieren dech soubal wéi méiglech. So, just fir sécher ze goen, soll ech de Rendez-vous fir Méindeg, de 4. Januar um 11 Auer stornéieren?", "Ja, genau, den für Montag um 11 Uhr. Wär super, wenn du mir kurz Bescheid gibst, wann er gelöscht ist. Merci dir, addi."]),
        ("en", on(1, 4, 11, 0), &["How about you?", "I'm good too, thanks. Just ringing because something just came up. So I won't be able to make our booking on Monday, January 4th at 11:00 a.m.", "Right, so you want to cancel your booking for Monday, January 4 at 11:00 am?", "Yeah, that's right. So sorry for the hassle, brother. Can you just confirm it's all cancelled on your end?"]),
        ("fil", on(1, 6, 11, 0), &["How can I help you today po?", "Hello po, balak ko sana i-cancel yung booking ko para sa Wednesday, January 6th ng 11:00 ng umaga. May bigla lang po kasing dumating na emergency.", "Pasensya na po sa emergency. Kumpirmahin ko lang po, ikakansela na po natin ang appointment niyo sa Miyerkules, January 6, ng alas-onse ng umaga, tama po ba?", "Opo, tama po 'yun. Sana ma-confirm niyo na po na cancelled na talaga. Salamat po ng marami sa tulong."]),
        ("zh-TW", on(1, 4, 11, 0), &["what message can I pass on for you?", "喂,你好。我找Sam。我想取消下礼拜一。就是1月4号早上11点那个appointment。有点事情要忙。", "我明白了。请问您确定要取消一月四号星期一早上十一点的预约吗?", "不是10点。是早上11点的。麻烦你帮我取消一下。然后再确认一下啦。谢谢你。拜拜。"]),
        ("ar", on(1, 4, 11, 0), &["مرحبا، معك مساعد سام الذكي. سام ما يقدر يرد الحين، تفضل إيش أقدر أوصل له؟", "أو هالو. آي واز هوبينغ تو كاتش سام هيمسيلف. كود يو بليز ليت هيم نو آي نيد تو كانسل أور أبويتمنت فور مونداي، جانواري فورث أت 11؟", "فهمت عليك. يعني تأكد لي إلغاء الموعد يوم الإثنين، 4 يناير الساعة 11 صباحاً؟", "Yes, exactly. Monday the 4th at 11. Please just ask him to confirm it's all canceled when he gets this."]),
        ("en", on(1, 8, 11, 0), &["Talofa!", "I need to cancel my booking for Friday, January 8th at 11.", "Just to make sure I have it right, would you like me to cancel your booking for Friday, January 8th, at 11:00 am?", "Yes, that's the one. Something just came up with the family so I can't make it. Could you please make sure it's fully canceled for me?"]),
        ("zh-TW", on(1, 4, 11, 0), &["您好。", "我想取消一月四號上午十一點的預約。", "請問要取消1月4號星期一上午11點的預約嗎？", "對，就是那筆。取消好了跟我確認一下，謝謝。"]),
        ("zh-TW", on(1, 4, 11, 0), &["您好。", "我想取消一月四號上午十一點的預約。", "請問要取消1月4號星期一上午11點的預約嗎？", "對，就是那筆，取消好了再麻煩你轉告他一聲，謝謝。"]),
        ("es", on(1, 4, 11, 0), &["¿Dígame?", "Quiero cancelar mi cita.", "¿Desea cancelar la cita del lunes 4 de enero a las 11 de la mañana?", "Sí, esa misma. Avísame cuando esté cancelada, por favor."]),
        ("fr", on(1, 4, 11, 0), &["Allô ?", "Je voudrais annuler mon rendez-vous.", "Vous voulez annuler le rendez-vous du lundi 4 janvier à 11 h ?", "Oui, c'est ça. Dites-moi quand c'est annulé, s'il vous plaît. Merci."]),
        ("pt", on(1, 4, 11, 0), &["Olá.", "Quero cancelar a minha consulta.", "Quer cancelar a consulta de segunda-feira, 4 de janeiro, às 11 da manhã?", "Sim, isso mesmo. Me avise quando estiver cancelada, por favor."]),
    ] {
        if !cancel_agreed(&talk(lines), at, &[at], Lang::parse_any(lang)) {
            wrong.push(format!("{lang}: {}", lines[3]));
        }
        // Of two it is only the one that was asked about.
        let other = at + chrono::Duration::days(1);
        if cancel_agreed(&talk(lines), other, &[at, other], Lang::parse_any(lang)) {
            wrong.push(format!("{lang}, the other one: {}", lines[3]));
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// What is no yes to cancelling, whatever the model says: they do not know yet, it is to stay,
/// it is another one or somebody else's, they ask what it costs, or somebody first.
#[test]
fn a_doubt_or_a_no_never_cancels() {
    let mut wrong = Vec::new();
    let at = on(1, 4, 11, 0);
    for (lang, wish, ai, list) in [
        ("zh-TW", "我想取消預約。", "請問要取消1月4號星期一上午11點的預約嗎？", &["可能要取消，還沒確定。", "先別取消。", "取消的話要錢嗎？", "我朋友要取消他的。", "不是這筆，是另一筆。", "對，不過我先問我太太再跟你確認。", "對。可是先不要取消，等我確認。", "好。確認一下取消要不要手續費。", "嗯，還是改到禮拜三好了。", "對，那筆請幫我保留。"][..]),
        ("zh-CN", "我想取消预约。", "请问要取消1月4号星期一上午11点的预约吗？", &["对。我再确认一下，晚点告诉你。", "先不要取消，谢谢。", "不是这个，是星期二那个。"]),
        ("en", "I need to cancel my appointment.", "Shall I cancel Monday, January 4, at 11:00 am?", &["I might have to cancel, I'm not sure yet.", "Don't cancel it yet.", "Is there a fee if I cancel?", "My friend wants to cancel his.", "Not that one, the other one.", "Yes. But let me confirm with my wife first.", "Yes. Could you tell me how much it costs to cancel first?", "Yes. Please confirm my booking for Monday.", "Yes. Actually could you move it to Friday instead?", "Yes, that's the one. Please make sure it stays as it is.", "Yes. I'd rather move it to Friday afternoon instead of that.", "Yes. Let me know if he can keep it for me."]),
        ("es", "Quiero cancelar mi cita.", "¿Desea cancelar la cita del lunes 4 de enero a las 11 de la mañana?", &["Quizás tenga que cancelar, todavía no lo sé.", "No la cancele todavía.", "¿Cuesta algo cancelar?", "No, esa no, la otra.", "Sí. Pero avísame antes de cancelarla."]),
        ("fr", "Je voudrais annuler mon rendez-vous.", "Vous voulez annuler le rendez-vous du lundi 4 janvier à 11 h ?", &["Peut-être, je ne suis pas encore sûr.", "Ne l'annulez pas.", "Oui. Dites-moi d'abord combien ça coûte.", "Non, c'est l'autre."]),
        ("de", "Ich möchte meinen Termin absagen.", "Soll ich den Termin am Montag, den 4. Januar um 11 Uhr absagen?", &["Vielleicht, ich weiß es noch nicht.", "Nein, sagen Sie ihn nicht ab.", "Ja. Ich gebe Ihnen morgen Bescheid.", "Ja. Kostet die Absage etwas?", "Nicht den, den anderen."]),
        ("pt", "Quero cancelar a minha consulta.", "Quer cancelar a consulta de segunda-feira, 4 de janeiro, às 11 da manhã?", &["Talvez, ainda não tenho certeza.", "Não cancele ainda.", "Sim. Me avise antes de cancelar.", "Não é essa, é a outra."]),
        ("ja", "予約をキャンセルしたいんですが。", "1月4日月曜日の午前11時のご予約をキャンセルしてよろしいでしょうか。", &["キャンセルするかもしれませんが、まだわかりません。", "まだキャンセルしないでください。", "キャンセル料はかかりますか。", "それじゃなくて、別の予約です。", "はい。でも、もう一度確認してからご連絡します。"]),
        ("ko", "예약을 취소하고 싶어요.", "1월 4일 월요일 오전 11시 예약을 취소할까요?", &["취소할 수도 있는데 아직 몰라요.", "아직 취소하지 마세요.", "취소하면 수수료가 있나요?", "그거 말고 다른 예약이요.", "네. 그런데 먼저 남편한테 물어볼게요."]),
        ("ar", "أريد إلغاء موعدي.", "هل تريد إلغاء الموعد يوم الاثنين 4 يناير الساعة 11 صباحا؟", &["يمكن ألغيه، لسه مش متأكد.", "لا تلغيه.", "هل الإلغاء عليه رسوم؟", "لا، مش ده، التاني."]),
        ("he", "אני רוצה לבטל את התור.", "לבטל את התור ביום שני, 4 בינואר בשעה 11 בבוקר?", &["אולי אני אבטל, אני עוד לא יודע.", "אל תבטל.", "כן, אבל קודם אני אשאל את אשתי.", "לא את זה, את השני."]),
        ("th", "อยากยกเลิกนัดค่ะ", "ต้องการยกเลิกนัดวันจันทร์ที่ 4 มกราคม เวลา 11 โมงเช้าใช่ไหมคะ", &["อาจจะยกเลิก ยังไม่แน่ใจค่ะ", "อย่าเพิ่งยกเลิกค่ะ", "ยกเลิกมีค่าธรรมเนียมไหมคะ", "ไม่ใช่นัดนี้ค่ะ อีกนัดหนึ่ง"]),
        ("hi", "मुझे अपना अपॉइंटमेंट रद्द करना है।", "क्या सोमवार, 4 जनवरी सुबह 11 बजे का अपॉइंटमेंट रद्द कर दूँ?", &["शायद रद्द करना पड़े, अभी पक्का नहीं है।", "अभी रद्द मत कीजिए।", "यह वाला नहीं, दूसरा वाला।", "हाँ, लेकिन पहले मैं अपनी पत्नी से पूछ लूँ।"]),
        ("ru", "Я хочу отменить запись.", "Отменить запись на понедельник, 4 января, в 11 утра?", &["Может быть, я ещё не решил.", "Не отменяйте пока.", "А отмена платная?", "Не эту, другую.", "Да, но сначала я спрошу жену."]),
        ("vi", "Em muốn hủy lịch hẹn.", "Em hủy lịch thứ Hai, ngày 4 tháng 1, lúc 11 giờ sáng nhé?", &["Chắc là hủy, em chưa chắc lắm.", "Đừng hủy nhé.", "Không phải lịch đó, lịch khác."]),
        ("id", "Saya mau membatalkan janji.", "Batalkan janji hari Senin, 4 Januari, jam 11 pagi?", &["Mungkin, saya belum yakin.", "Jangan dibatalkan dulu.", "Bukan yang itu, yang lain."]),
        ("nl", "Ik wil mijn afspraak annuleren.", "Zal ik uw afspraak voor maandag 4 januari om elf uur 's ochtends annuleren?", &["Misschien, ik weet het nog niet.", "Nee, niet annuleren.", "Niet die, de andere.", "Ja, maar eerst vraag ik het aan mijn vrouw."]),
        ("fi", "Haluaisin perua ajan.", "Peruutetaanko maanantain, tammikuun neljännen päivän aika kello 11?", &["Ehkä, en ole vielä varma.", "Älä peru sitä vielä.", "Ei sitä, vaan se toinen aika."]),
        ("fil", "Gusto ko sanang i-cancel yung booking ko.", "Ikakansela ko na po ba ang booking niyo sa Lunes, January 4, ng alas-onse ng umaga?", &["Baka po, hindi pa ako sigurado.", "Huwag po muna.", "Hindi po 'yan, 'yung isa po."]),
        ("tr", "Randevumu iptal etmek istiyorum.", "4 Ocak Pazartesi sabah saat 11 randevunuzu iptal edeyim mi?", &["Belki, henüz emin değilim.", "Hayır, iptal etmeyin.", "O değil, diğeri."]),
    ] {
        let other = at + chrono::Duration::days(1);
        for said in list {
            for theirs in [&[at][..], &[at, other]] {
                let t = talk(&["", wish, ai, said]);
                let l = Lang::parse_any(lang);
                if cancel_agreed(&t, at, theirs, l) || (crate::agreed::cancel_agreed(&t, at, theirs, l) && !crate::agreed::objects_elsewhere(&t, at, theirs, l)) || crate::agreed::cancel_agreed_elsewhere(&t, at, l) {
                    wrong.push(format!("{lang}, of {}: {said}", theirs.len()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong: {wrong:#?}", wrong.len());
}

/// A yes to the new time, and that the old one is off with that.
#[test]
fn the_old_one_being_off_takes_nothing_from_a_move() {
    let mut wrong = Vec::new();
    let from = on(1, 4, 11, 0);
    for (lang, to, ai, said, no) in [
        ("de", on(12, 30, 14, 0), "Ich kann Ihnen den Termin am Mittwoch, den 30. Dezember um 14 Uhr anbieten. Passt das für Sie?", "Das wäre perfekt, vielen Dank. Dann sind wir also am Mittwoch um 14 Uhr zusammen und mein Termin am Montag ist hinfällig. Auf Wiederhören.", "Das wäre perfekt, aber ich muss erst meine Frau fragen."),
        ("nl", on(1, 1, 15, 30), "Ik kan de afspraak van maandag 4 januari om 11:00 uur eventueel verzetten naar vrijdag 1 januari om half vier 's middags. Zal ik dat voor je in orde maken?", "Ja, top, doe dat maar. Dan staat onze nieuwe afspraak op vrijdag 1 januari om 15:30 uur en is die van maandag komen te vervallen. Dank u wel.", "Ja, maar ik weet het nog niet zeker."),
        ("hu", on(12, 30, 14, 0), "Értem, tehát a január 4-ei időpontot ma, december 30-án, szerdán délután 2 órára tennénk át, jól értem?", "Pontosan, erről van szó. Nagyon köszönöm a segítséget. És akkor gondolom a régit törölték is. Köszönöm. Viszonthallásra.", "Pontosan. De gondolom, még meg kell kérdeznem a feleségemet."),
        ("vi", on(1, 1, 16, 0), "Dạ, em đã giữ lịch mới vào chiều thứ Sáu, ngày 1 tháng 1 lúc 4 giờ chiều cho mình rồi ạ. Dantora xin xác nhận lại là mình muốn dời lịch từ thứ Hai ngày 4 tháng 1 sang chiều thứ Sáu, ngày 1 tháng 1 lúc 4 giờ chiều đúng không ạ?", "Dạ đúng rồi ạ. Dời sang chiều ngày kia. Lúc 4:00 chiều giúp em. Với lại hủy giúp em cái lịch cũ sáng thứ Hai nha. Cảm ơn anh chị ạ.", "Dạ đúng. Để em hỏi chồng đã rồi báo lại."),
    ] {
        let agrees = |said: &str| time_agreed(&talk(&[ai, said]), &Claim { at: to, from: Some(from), checked: true, others: &[to], theirs: &[from], lang: Lang::parse_any(lang) });
        if !agrees(said) {
            wrong.push(format!("{lang}, no yes: {said}"));
        }
        if agrees(no) {
            wrong.push(format!("{lang}, a yes: {no}"));
        }
    }
    let turn = "Isso, por favor. Para segunda, dia 4, às 2 da tarde. Você consegue confirmar se deu certo e cancelar a de quarta?";
    let (to, from) = (on(1, 4, 14, 0), on(1, 6, 11, 0));
    assert!(crate::agreed::cancels_the_old_one(turn, to, from, Some(Lang::Pt)));
    assert!(!crate::agreed::cancels_the_old_one("Pensando bem, pode cancelar, por favor.", to, from, Some(Lang::Pt)));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Of the times the calendar gave they take one and are gone.
#[test]
fn the_one_they_take_is_known_when_they_are_gone() {
    let mut wrong = Vec::new();
    for (lang, at, offered, lines) in [
        ("mk", on(12, 30, 15, 30), [on(12, 30, 12, 30), on(12, 30, 15, 30), on(12, 31, 14, 0)], ["За жал, тој термин е зафатен. Можеби ви одговара денеска во 12 и 30 или во 15 и 30 минути, или утре во 14 часот?", "Ајде тогаш, денеска во 15:30. Супер, фала ви многу. Се гледаме. Благодарам, довидување.", "Само да потврдам, тогаш терминот е за денеска, среда, во 15 часот и 30 минути, така?"]),
        ("ru", on(1, 4, 10, 30), [on(1, 1, 9, 0), on(1, 1, 12, 0), on(1, 4, 10, 30)], ["К сожалению, на это время записи нет. Есть свободные места в пятницу, первого января, в девять утра или в полдень. Ещё можно в понедельник, четвёртого числа, в половине одиннадцатого.", "Ой, давайте тогда на понедельник, 4 января. На 10:30. Отлично, спасибо большое. До свидания.", "Правильно ли я понимаю, что вы хотите записаться на понедельник, четвёртое января, на половину одиннадцатого утра?"]),
        ("en", on(1, 4, 17, 0), [on(1, 4, 14, 0), on(1, 4, 17, 0), on(1, 5, 15, 30)], ["I am afraid that time doesn't work for the shop. However, we do have openings on Monday, January 4 at 2:00 p.m. or 5:00 p.m., or alternatively on Tuesday, January 5 at 3:30 p.m.", "In that case. Let me just take the 5:00 p.m. slot on that same Monday, January 4. Thank you. Have a good day.", "To confirm, that is Monday, January 4 at 5:00 p.m., right?"]),
        ("es", on(1, 5, 9, 0), [on(1, 4, 9, 0), on(1, 5, 9, 0), on(1, 6, 9, 0)], ["Ese día no tenemos disponibilidad, pero podría ofrecerle el lunes 4 de enero a las 9 de la mañana, el martes 5 también a las 9, o el miércoles 6 a la misma hora. ¿Le vendría bien alguno?", "Comprendo, señorita. Entonces mejor el martes 5 de enero a las 9 de la mañana, por favor.", "¿Entonces el martes 5 de enero a las 9 de la mañana, ¿verdad?"]),
        ("bg", on(1, 4, 10, 30), [on(1, 1, 9, 0), on(1, 1, 12, 0), on(1, 4, 10, 30)], ["За съжаление, този час не е свободен. Мога да ви предложа в петък от 9:00 сутринта или пък от 12:00 на обяд, а ако ви е по-удобно в понеделник, имаме свободен час от 10:30.", "tudesno тогава нека е понеделник в 10:30 часа. Благодаря много за съдействието. Довиждане.", "Само да потвърдя - понеделник, 5 януари, от 10:30 сутринта, нали?"]),
    ] {
        let l = Lang::parse_any(lang);
        if chosen(&talk(&lines), &offered, l) != Some(at) {
            wrong.push(format!("{lang}: {:?}", chosen(&talk(&lines), &offered, l)));
        }
    }
    let offered = [on(1, 4, 14, 0), on(1, 4, 17, 0), on(1, 5, 14, 0)];
    let ai = "That is taken. We have Monday, January 4 at 2:00 p.m. or 5:00 p.m., or Tuesday, January 5 at 2:00 p.m.";
    for lines in [
        &[ai, "Maybe 5:00 p.m. on Monday, January 4. I have to ask my wife first."][..],
        &[ai, "Monday, January 4 at 5:00 p.m. won't work for me."],
        &[ai, "Is Monday, January 4 at 5:00 p.m. far from closing?"],
        &[ai, "2:00 p.m. then, thanks, bye."],
        &[ai, "All right, thank you, bye."],
        &[ai, "Monday, January 4 at 5:00 p.m., please.", "Monday, January 4 at 5:00 p.m., right?", "No, wait. I'll think about it and call back."],
    ] {
        if let Some(at) = chosen(&talk(lines), &offered, Some(Lang::En)) {
            wrong.push(format!("{at}: {}", lines[1]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
