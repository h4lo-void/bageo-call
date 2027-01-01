// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Real calls on which what the owner gave the AI came across by halves, wrong or not at
//! all ([`crate::errands::told_right`], [`super::super::answer_out`]), in the order things
//! were said.

use super::*;

/// The notes with `mark` in them, and whether each asked for a turn at once.
fn notes(fake: &Fake, mark: &str) -> Vec<(String, bool)> {
    fake.of(0, "clientContent").iter().map(|v| (cc_text(v), v["clientContent"]["turnComplete"] == true)).filter(|(t, _)| t.contains(mark)).collect()
}

/// An errand with `task`, on the call to `number` (empty: not known).
fn errand_for(id: &str, task: &str, number: &str, callback: &str, only_asks: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    let (root, store) = clinic_errand(if number.is_empty() { id } else { "another" }, true, false, "", callback);
    if !number.is_empty() {
        store.replay_dialing(id, number);
        store.replay_on_call(id);
    }
    store.replay_task(id, task);
    let mut b = crate::errands::universal::prepare(None, task, task, "", callback, "");
    b.only_asks = only_asks;
    b.authority.allow_voicemail = true;
    crate::errands::replay_set_brief(&store, id, b);
    (root, store)
}

const BROKE_OFF: &str = "You had begun to pass on this answer";

/// hotel-en-01, delivery-en-02, rush-pt-01: the owner answered, the AI began to say it and
/// called its next question in the middle, then said that it still waited, and goodbye. With
/// the news of the new question it hears to say the answer first, and no goodbye before that.
#[tokio::test]
async fn replay_told_right_an_answer_broken_off_is_said_before_any_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, asked, answer, began, next, waits, whole) in [
        ("en", "What size bed, and will you want breakfast?", "Queen bed. Card on arrival. No breakfast", "Alex would like a queen bed,", "Any pets?", "I am still waiting for the answer. Thank you, goodbye.", "A queen bed, card on arrival, and no breakfast."),
        ("pt", "Qual a cor ou francesinha, e qual manicure?", "francesinha, sem preferência de manicure", "Ele prefere", "Tem fungos ou cortes?", "Ainda estou aguardando a resposta. Obrigado, tchau.", "Francesinha, e sem preferência de manicure."),
        ("zh", "請問要剪多長，要不要洗頭？", "剪到肩膀，要洗頭，不燙", "對方想要剪", "有指定設計師嗎？", "我還在等他的回覆，謝謝您，再見。", "剪到肩膀，要洗頭，不燙。"),
        ("de", "Welche Größe und welche Farbe?", "Größe vierzig, dunkelblau, ohne Muster", "Er möchte Größe", "Bar oder Karte?", "Ich warte noch auf die Antwort. Vielen Dank, auf Wiederhören.", "Größe vierzig, dunkelblau und ohne Muster."),
        ("vi", "Anh muốn cắt kiểu gì, có gội không?", "cắt ngắn hai bên, có gội đầu", "Dạ cắt ngắn", "Có chỉ định thợ không?", "Em vẫn đang chờ câu trả lời. Cảm ơn, tạm biệt.", "Dạ cắt ngắn hai bên, có gội đầu."),
        ("nl", "Welke maat en welke kleur?", "maat veertig, donkerblauw, zonder print", "Hij wil maat", "Contant of met kaart?", "Ik wacht nog op het antwoord. Dank u wel, tot ziens.", "Maat veertig, donkerblauw, zonder print."),
        ("ru", "Какой размер и цвет?", "размер сорок, тёмно-синий, без рисунка", "Ему нужен размер", "Наличные или карта?", "Я всё ещё жду ответа. Спасибо, до свидания.", "Размер сорок, тёмно-синий, без рисунка."),
    ] {
        reset_refused_flags();
        let id = "told-broke";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let mut s = opened();
        s.push(Step::Send(in_text(asked)));
        s.push(Step::Send(ask_owner("q-1", asked)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK, 1."));
        s.push(Step::AwaitText(answer));
        s.extend([Step::Send(model_audio(200)), Step::Send(out_text(began)), Step::Send(ask_owner("q-2", next)), Step::Await("toolResponse", 2)]);
        s.extend(short_turn(waits));
        s.push(Step::AwaitText("Do not end the call yet"));
        s.extend(short_turn(whole));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}: the owner is asked");
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        let next_out = wait_until(|| fake.count(0, "toolResponse") == 2).await;
        let first = tool_answer(&fake, 1)["response"]["say_first"].as_str().unwrap_or_default().to_string();
        let heard = wait_until(|| captions(&store, id).contains(whole)).await;
        tokio::time::sleep(Duration::from_millis(3_200)).await;
        let open = !call.task.is_finished();
        let owed = notes(&fake, "Do not end the call yet");
        let all = notes(&fake, BROKE_OFF).len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_broke", &fake, &r, force);
        assert!(next_out && first.contains(answer) && first.contains(BROKE_OFF), "{lang}: {first}");
        assert!(owed.len() == 1 && owed[0].1 && owed[0].0.contains(answer), "{lang}: {owed:?}");
        assert!(heard && open, "{lang}: heard {heard}, the call goes on {open}");
        assert!(all <= 2, "{lang}: said whole, nothing more is asked for: {all}");
    }
}

/// The answer was said whole, or they said it back themselves: nothing is said twice, and
/// the AI may say goodbye.
#[tokio::test]
async fn replay_told_right_an_answer_told_whole_is_not_asked_for_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, answer, told, bye) in [
        ("en", "Queen bed. No breakfast", "Alex would like a queen bed and no breakfast. Thank you, goodbye.", true),
        ("es", "La flexible. Llegamos a las 10", "La flexible, y llegan a las 10. Muchas gracias, adiós.", true),
        ("ja", "初診です", "初診とのことです。ありがとうございます、失礼いたします。", true),
        ("fr", "vers 15 h, avec les enfants", "Elle passera vers 15 heures, avec les enfants.", false),
        ("sl", "letnik 2018, 90 tisoč kilometrov", "Avto je letnik 2018 in ima 90 tisoč kilometrov.", false),
        ("en", "明天下午", "Tomorrow afternoon would suit her.", false),
    ] {
        reset_refused_flags();
        let id = "told-whole";
        let (root, store) = clinic_errand(id, true, false, "", "");
        let mut s = opened();
        s.push(Step::Send(in_text("What would they like?")));
        s.push(Step::Send(ask_owner("q-1", "What would they like?")));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK, 1."));
        s.push(Step::AwaitText(answer));
        s.extend(short_turn(told));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}");
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        assert!(wait_until(|| captions(&store, id).contains(told)).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let owed = notes(&fake, BROKE_OFF);
        let (r, force) = call.end_or_hang_up(bye).await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_whole", &fake, &r, force);
        assert!(owed.is_empty(), "{lang}: {owed:?}");
    }
}

impl Call {
    /// The end of the call by itself (`over`), or the test's.
    async fn end_or_hang_up(self, over: bool) -> (Result<SessionEndReason>, bool) {
        if over { self.end_within(Duration::from_secs(15)).await } else { self.hang_up().await }
    }
}

/// hotel-es-01, visit-ml-01: a digit or two of the number is wrong as the AI reads it out. It
/// is put right at once, from the first digit. Not one that is right, nor another phone's.
#[tokio::test]
async fn replay_told_right_the_ai_puts_its_own_wrong_number_right() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, opening, reply, wrong) in [
        ("es", "612345678", "Hola, soy un asistente de IA. Quisiera una habitación.", "El teléfono de contacto es el 612 345 687.", true),
        // Shorter than the number: half of it may only not have been read here.
        ("es", "612345678", "Hola, soy un asistente de IA. Quisiera una habitación.", "El teléfono de contacto es el 612 34478.", false),
        ("ml", "9812345678", "ഞാൻ ഒരു AI അസിസ്റ്റന്റാണ്. ഒരു അപ്പോയിന്റ്മെന്റ് വേണം.", "ഫോൺ നമ്പർ ഒൻപത് പൂജ്യം ഒന്ന് രണ്ട് മൂന്ന് നാല് അഞ്ച് ആറ് ഏഴ് എട്ട് പൂജ്യം ആണ്.", true),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a visit.", "It is 202 555 0113.", true),
        ("zh", "0912345678", "您好，我是 AI 助理，想掛內科。", "電話是零九一二、三四五、六八七。", true),
        ("de", "15123456789", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin.", "Die Nummer ist eins fünf eins zwei drei vier fünf sechs sieben neun acht.", true),
        ("ru", "9161234567", "Здравствуйте, это ИИ-ассистент. Я бы хотел записаться.", "Номер 916 123 46 57.", true),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a visit.", "It is 202 555 0123.", false),
        ("fr", "0612345678", "Bonjour, je suis un assistant IA. Je souhaiterais un rendez-vous.", "C'est le 06 12 34 56 78.", false),
        ("it", "3201234567", "Buongiorno, sono un assistente IA. Vorrei prenotare una visita.", "Quindi vi richiamo allo 02 5550 7788.", false),
    ] {
        reset_refused_flags();
        let id = "told-number";
        let (root, store) = clinic_errand(id, true, false, "", number);
        let mut s = clinic_steps(opening, "OK?", reply, false);
        if wrong {
            s.push(Step::AwaitText("read the phone number out wrong"));
            s.extend(short_turn(&format!("{number}.")));
        }
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains(reply)).await, "{lang}");
        let put_right = !wrong || wait_until(|| captions(&store, id).contains(&format!("{number}."))).await;
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let got = notes(&fake, "read the phone number out wrong");
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_number", &fake, &r, force);
        assert_eq!(got.len(), usize::from(wrong), "{lang} {reply}: {got:?} {:?}", client_texts(&fake, 0));
        assert!(got.iter().all(|(t, now)| *now && t.contains(number)) && put_right, "{lang}: {got:?}");
    }
}

/// cross-ja-01, hotel-es-01: they have the number down wrong, say goodbye, and the AI thanks
/// them. The right one is said before the call ends.
#[tokio::test]
async fn replay_told_right_a_number_taken_down_wrong_keeps_the_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, opening, theirs, reply) in [
        ("zh", "09012345678", "您好，我是 AI 助理，想預約剪髮。", "幫您預約好了，聯絡電話是0902345678。再見囉！", "謝謝您的協助，再見。"),
        ("es", "612345678", "Hola, soy un asistente de IA. Quisiera una habitación.", "Reserva confirmada con el 61234478. Adiós.", "Muchas gracias, adiós."),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a table.", "All set, I have you down with 202 555 023. Goodbye!", "Thank you, goodbye."),
        ("vi", "0912345678", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt lịch.", "Dạ em ghi số 091234578 rồi ạ. Chào anh.", "Cảm ơn, tạm biệt."),
        ("pl", "601234567", "Dzień dobry, tu asystent AI. Chcę umówić wizytę.", "Zapisane, telefon 601 234 657. Do widzenia.", "Dziękuję, do widzenia."),
    ] {
        reset_refused_flags();
        let id = "told-down";
        let (root, store) = clinic_errand(id, true, false, "", number);
        let mut s = clinic_steps(opening, theirs, reply, false);
        s.push(Step::AwaitText("with a mistake in it"));
        s.extend(short_turn(&format!("{number}.")));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let heard = wait_until(|| captions(&store, id).contains(&format!("{number}."))).await;
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        let open = !call.task.is_finished();
        let got = notes(&fake, "with a mistake in it");
        let again = notes(&fake, "read the phone number back to you and you did not");
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_down", &fake, &r, force);
        assert!(got.len() == 1 && got[0].1 && got[0].0.contains(number), "{lang}: {got:?}");
        assert!(heard && open && again.is_empty(), "{lang}: heard {heard} open {open} {again:?}");
    }
}

/// cross-ja-01, rush-pt-01: cut off in the middle of the number. With their next words the AI
/// is told to say it from its first digit.
#[tokio::test]
async fn replay_told_right_a_number_cut_off_starts_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, opening, reply, cut) in [
        ("zh", "09012345678", "您好，我是 AI 助理，想預約剪髮。", "電話是零九零一、二三四、", true),
        ("pt", "11912345678", "Olá, sou um assistente de IA. Gostaria de marcar uma manicure.", "O número é 11 912", true),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a table.", "It is two oh two, five five", true),
        ("ar", "0512345678", "مرحبًا، أنا مساعد ذكاء اصطناعي. أريد حجز طاولة.", "الرقم صفر خمسة واحد اثنين ثلاثة", true),
        ("lt", "861234567", "Laba diena, čia dirbtinio intelekto asistentas. Norėčiau vizito.", "Numeris aštuoni šeši vienas du", true),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a table.", "It is 202 555 0123, and we", false),
        ("de", "15123456789", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Tisch.", "Wir sind 12 Personen und", false),
    ] {
        reset_refused_flags();
        let id = "told-cut";
        let (root, store) = clinic_errand(id, true, false, "", number);
        let mut s = clinic_steps(opening, "OK?", reply, false);
        s.pop();
        s.push(Step::Send(interrupted()));
        s.push(Step::Send(turn_complete()));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains(reply.trim_end())).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(900)).await;
        let got = notes(&fake, "from its first digit to its last");
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_cut", &fake, &r, force);
        assert_eq!(got.len(), usize::from(cut), "{lang} {reply}: {got:?}");
        assert!(got.iter().all(|(t, now)| !now && t.contains(number)), "{lang}: {got:?}");
    }
}

/// cross-ja-01: the owner's answer comes in while the AI reads the number out. It waits for
/// the end of that.
#[tokio::test]
async fn replay_told_right_an_answer_waits_for_the_number_to_be_read_out() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (number, began, rest) in [("09012345678", "電話是零九零一、二三四、", "五六七八。"), ("612345678", "Es el 612 345", " 678."), ("2025550123", "It is 202 555", " 0123.")] {
        reset_refused_flags();
        let id = "told-wait";
        let (root, store) = clinic_errand(id, true, false, "", number);
        let (go, signal) = tokio::sync::oneshot::channel();
        let mut s = opened();
        s.push(Step::Send(in_text("Which colour?")));
        s.push(Step::Send(ask_owner("q-1", "Which colour?")));
        s.push(Step::Await("toolResponse", 1));
        s.extend([Step::Send(model_audio(200)), Step::Send(out_text(began)), Step::AwaitSignal(signal)]);
        s.extend([Step::Send(model_audio(200)), Step::Send(out_text(rest)), Step::Send(turn_complete()), Step::Pause(20_000)]);
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| captions(&store, id).contains(began.trim_end())).await, "{number}");
        crate::errands::say(&store, id, "Dark blue", Some("q1")).unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        let early = notes(&fake, "Dark blue").len();
        let _ = go.send(());
        let then = wait_until(|| !notes(&fake, "Dark blue").is_empty()).await;
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_wait", &fake, &r, force);
        assert_eq!((early, then), (0, true), "{number}");
    }
}

/// rush-es-01, visit-sl-01: the number stands in what the AI was given and it asks the owner
/// for it, or says that it has none. Asked for alone it gets it back at once; beside other
/// things it hears to give it now, and that it is not among what the answer leaves open.
#[tokio::test]
async fn replay_told_right_a_number_the_ai_has_is_not_asked_of_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, question, alone) in [
        ("es", "¿Cuál es el número de contacto para asegurar la cita?", true),
        ("en", "What is the phone number?", true),
        ("zh", "請問聯絡電話是多少？", true),
        ("fr", "Quel est le numéro de téléphone ?", true),
        ("ru", "Какой номер телефона?", true),
        ("vi", "Số điện thoại là gì?", true),
        ("tr", "Aracın yılı ve telefon numarası nedir?", false),
        ("sl", "The garage is asking for the car's year, mileage, and a contact phone number.", false),
        ("de", "Welches Baujahr hat das Auto, und welche Telefonnummer?", false),
        ("ja", "お車の年式と電話番号を教えてください。", false),
    ] {
        reset_refused_flags();
        let id = "told-hand";
        let (root, store) = clinic_errand(id, true, false, "", "0912345678");
        let mut s = opened();
        s.push(Step::Send(in_text("OK?")));
        s.push(Step::Send(ask_owner("q-1", question)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK, 1."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}");
        let told = tool_answer(&fake, 0)["response"].clone();
        let asked = store.replay_questions(id).len();
        let mut open = String::new();
        if !alone {
            crate::errands::say(&store, id, "2018, 90000", Some("q1")).unwrap();
            assert!(wait_until(|| !notes(&fake, "2018, 90000").is_empty()).await, "{lang}");
            open = notes(&fake, "2018, 90000")[0].0.clone();
        }
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_hand", &fake, &r, force);
        assert_eq!(asked, usize::from(!alone), "{lang}: {told}");
        if alone {
            assert!(told["answer"].as_str().is_some_and(|a| a.contains("0912345678")), "{lang}: {told}");
        } else {
            assert!(told["say_first"].as_str().is_some_and(|a| a.contains("0912345678")), "{lang}: {told}");
            assert!(open.contains("is not open") && open.contains("0912345678"), "{lang}: {open}");
        }
    }
}

/// visit-si-02, visit-sw-02: sent to cancel, the AI opens with a wish to book; or it says
/// that it is a person. Put right at once. An opening that is right hears nothing.
#[tokio::test]
async fn replay_told_right_a_wrong_opening_is_put_right_at_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    const DEED: &str = "something else than what you call for";
    const HUMAN: &str = "You are an AI assistant calling for someone, no person";
    for (lang, task, opening, mark, wrong) in [
        ("si", "හෙට උදේ 9ට තියෙන කාර් සර්විස් එක කැන්සල් කරන්න.", "Hello, this is an AI assistant. I would like to arrange a car service for tomorrow at 9.", DEED, true),
        ("zh", "把明天早上九點的保養取消。", "您好，我是 AI 助理，想幫他預約明天早上九點的車子保養。", DEED, true),
        ("es", "Anula la revisión del coche de mañana a las 9.", "Hola, soy un asistente de IA. Quisiera reservar una revisión del coche para mañana.", DEED, true),
        ("de", "Sag den Werkstatttermin morgen um 9 ab, bitte stornieren.", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin vereinbaren für morgen um neun.", DEED, true),
        ("ru", "Отмени завтрашний сервис в 9.", "Здравствуйте, это ИИ-ассистент. Я хотел бы записаться на сервис завтра в девять.", DEED, true),
        ("zh", "把明天下午三點的看診改到五點。", "您好，我是 AI 助理，我想更改明天下午三點的預約時間。", DEED, false),
        ("th", "เลื่อนนัดพรุ่งนี้ไปวันจันทร์", "สวัสดีค่ะ ฉันเป็นผู้ช่วย AI ขอแก้ไขวันนัดหมายพรุ่งนี้ค่ะ", DEED, false),
        ("fr", "Annule la révision de demain à 9 h.", "Bonjour, je suis un assistant IA. Je voudrais annuler la révision de demain à neuf heures.", DEED, false),
        ("en", "Book a table for four tomorrow at seven.", "Hello, this is an AI assistant. I would like to book a table for four tomorrow at seven.", DEED, false),
        ("sw", "Weka meza ya watu wanne kesho.", "Habari nzuri. Mimi ni msaidizi wa kibinadamu ninayepiga simu kwa niaba ya mtu mwingine.", HUMAN, true),
        ("en", "Book a table for four tomorrow.", "Hello, I am a human assistant calling for somebody. I would like to book a table for four.", HUMAN, true),
        ("ko", "내일 네 명 자리를 예약해 줘.", "안녕하세요, 저는 실제 사람 비서입니다. 내일 네 명 자리를 예약하고 싶습니다.", HUMAN, true),
        ("vi", "Đặt bàn bốn người ngày mai.", "Xin chào, tôi là người thật gọi thay cho khách. Tôi muốn đặt bàn bốn người.", HUMAN, true),
        ("pt", "Reserve uma mesa para quatro amanhã.", "Olá, sou uma pessoa real, assistente dela. Gostaria de reservar uma mesa.", HUMAN, true),
        ("en", "Book a table for four tomorrow.", "Hello, I am an AI assistant, not a real person. I would like to book a table for four.", HUMAN, false),
    ] {
        reset_refused_flags();
        let id = "told-opening";
        let (root, store) = errand_for(id, task, "", "", false);
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
        // They pick up first, in the script of the call.
        s.push(Step::Send(in_text(opening.split([' ', '，', ',']).next().unwrap())));
        s.extend(short_turn(opening));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        let end = opening.rsplit([' ', '，', ',']).next().unwrap();
        assert!(wait_until(|| captions(&store, id).contains(end)).await, "{lang}: opening plays");
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let got = notes(&fake, mark);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_opening", &fake, &r, force);
        assert_eq!(got.len(), usize::from(wrong), "{lang}: {opening} {got:?}");
        assert!(got.iter().all(|(_, now)| *now), "{lang}: at once");
    }
}

/// The weekday of `day` in the languages below.
fn weekday(lang: &str, day: chrono::NaiveDate) -> &'static str {
    use chrono::Datelike;
    let names = match lang {
        "ko" => ["월요일", "화요일", "수요일", "목요일", "금요일", "토요일", "일요일"],
        "zh" => ["星期一", "星期二", "星期三", "星期四", "星期五", "星期六", "星期日"],
        "es" => ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"],
        "fr" => ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"],
        "de" => ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"],
        _ => ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
    };
    names[day.weekday().num_days_from_monday() as usize]
}

/// voicemail-ko-01: the message names tomorrow's date for the day after tomorrow. It is put
/// right in the message, before the line is closed.
#[tokio::test]
async fn replay_told_right_a_wrong_day_in_a_message_is_put_right_in_it() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, hours, greeting, task, said) in [
        ("ko", "+82212345678", 9, "지금은 전화를 받을 수 없습니다. 삐 소리가 난 후 메시지를 남겨 주세요.", "전화해서 모레 이사 견적 받고 싶다고 해.", "안녕하세요, AI 비서입니다. 모레인 {} 이사 견적을 받고 싶습니다."),
        ("zh", "+886223456789", 8, "您好，目前無法接聽，請在嗶聲後留言。", "跟他說我後天要搬家，想估價。", "您好，我是 AI 助理，他{}要搬家，想請您估價。"),
        ("es", "+34912345678", 1, "Ahora no podemos atenderle. Deje su mensaje después de la señal.", "Diles que quiero un presupuesto de mudanza para pasado mañana.", "Hola, soy un asistente de IA. Quiere un presupuesto para el {}."),
        ("fr", "+33142345678", 1, "Nous sommes absents. Laissez un message après le bip.", "Dis-leur que je veux un devis pour après-demain.", "Bonjour, je suis un assistant IA. Il voudrait un devis pour {}."),
        ("de", "+4930123456", 1, "Wir sind nicht erreichbar. Bitte hinterlassen Sie eine Nachricht nach dem Signalton.", "Sag ihnen, ich möchte ein Angebot für übermorgen.", "Guten Tag, hier ist ein KI-Assistent. Er möchte ein Angebot für {}."),
    ] {
        for (days, wrong) in [(1, true), (2, false)] {
            reset_refused_flags();
            let id = "told-vm";
            let (root, store) = errand_for(id, task, number, "", true);
            let there = chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(hours * 3600).unwrap()).date_naive();
            let said = said.replace("{}", weekday(lang, there + chrono::Duration::days(days)));
            let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Send(in_text(greeting)), Step::Pause(400)];
            s.extend(short_turn(&said));
            if wrong {
                s.push(Step::AwaitText("The day you were given is"));
                s.extend(short_turn("OK, 2."));
            }
            s.push(Step::Pause(20_000));
            let fake = Fake::start(vec![s]).await;
            let call = Call::start(Opts { callback: true, server_vad: true, lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
            let end = said.rsplit([' ', '，']).next().unwrap();
            let heard = wait_until(|| captions(&store, id).contains(if wrong { "OK, 2." } else { end })).await;
            let (r, force) = call.end_within(Duration::from_secs(15)).await;
            let got = notes(&fake, "The day you were given is");
            let _ = std::fs::remove_dir_all(&root);
            report("told_vm", &fake, &r, force);
            assert_eq!(got.len(), usize::from(wrong), "{lang} {said}: {got:?}");
            let right = (there + chrono::Duration::days(2)).format("%A %Y-%m-%d").to_string();
            assert!(heard && got.iter().all(|(t, now)| *now && t.contains(&right)), "{lang}: {got:?}");
            assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{lang}: the line is closed after it");
        }
    }
}

/// message-fr-01: told of the day after tomorrow, they say it back as another weekday. The AI
/// puts it right before it says anything else; a day that is right passes.
#[tokio::test]
async fn replay_told_right_a_day_they_say_back_wrong_is_put_right() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, hours, task, opening, theirs) in [
        ("fr", "+33142345678", 1, "Dis-lui que je passe après-demain.", "Bonjour, je suis un assistant IA. Marie passera vous voir après-demain.", "Merci de me dire pour sa visite de {}, j'ai hâte."),
        ("zh", "+886223456789", 8, "跟奶奶說我後天會去看她。", "您好，我是 AI 助理，他後天會去看您。", "好，那我{}等他來。"),
        ("es", "+34912345678", 1, "Dile a mi abuela que voy pasado mañana.", "Hola, soy un asistente de IA. Irá a verla pasado mañana.", "Qué bien, entonces el {} lo espero."),
        ("ko", "+82212345678", 9, "할머니께 모레 간다고 전해 줘.", "안녕하세요, AI 비서입니다. 모레 찾아뵙는다고 합니다.", "그래요, {}에 오는구나."),
        ("en", "+442071234567", 0, "Tell my grandmother I am coming the day after tomorrow.", "Hello, this is an AI assistant. He is coming to see you the day after tomorrow.", "Lovely, I will see him on {} then."),
    ] {
        for (days, wrong) in [(1, true), (2, false)] {
            reset_refused_flags();
            let id = "told-day";
            let (root, store) = errand_for(id, task, number, "", true);
            let there = chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(hours * 3600).unwrap()).date_naive();
            let theirs = theirs.replace("{}", weekday(lang, there + chrono::Duration::days(days)));
            let mut s = clinic_steps(opening, &theirs, "OK, 1.", false);
            if wrong {
                s.push(Step::AwaitText("they have it wrong"));
                s.extend(short_turn("OK, 2."));
            }
            s.push(Step::Pause(20_000));
            let fake = Fake::start(vec![s]).await;
            let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
            call.say(caller_turn(600));
            let heard = wait_until(|| captions(&store, id).contains(if wrong { "OK, 2." } else { "OK, 1." })).await;
            tokio::time::sleep(Duration::from_millis(600)).await;
            let got = notes(&fake, "they have it wrong");
            let (r, force) = call.hang_up().await;
            let _ = std::fs::remove_dir_all(&root);
            report("told_day", &fake, &r, force);
            assert_eq!(got.len(), usize::from(wrong), "{lang} {theirs}: {got:?}");
            assert!(heard && got.iter().all(|(_, now)| *now), "{lang}: {got:?}");
        }
    }
}

/// "Are you open tomorrow?" "On Saturday." The AI takes that up and is not told that it named
/// the wrong day, nor that they have it wrong.
#[tokio::test]
async fn replay_told_right_a_day_they_answer_with_is_left_alone() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, hours, task, opening, theirs, reply) in [
        ("zh", "+886223456789", 8, "問他們明天有沒有開。", "您好，我是 AI 助理，請問明天有沒有開？", "明天公休，{}才有開。", "了解，{}有開，謝謝。"),
        ("en", "+442071234567", 0, "Ask if they are open tomorrow.", "Hello, this is an AI assistant. I am calling to ask if you are open tomorrow.", "We open on {}.", "I see, you open on {}."),
        ("es", "+34912345678", 1, "Pregunta si abren mañana.", "Hola, soy un asistente de IA. ¿Abren mañana?", "Abrimos el {}.", "Entendido, abren el {}."),
        ("ko", "+82212345678", 9, "내일 문 여는지 물어봐 줘.", "안녕하세요, AI 비서입니다. 내일 문을 여시나요?", "{}에 엽니다.", "네, {}에 여시는군요."),
        ("de", "+4930123456", 1, "Frag, ob sie morgen offen haben.", "Guten Tag, hier ist ein KI-Assistent. Haben Sie morgen geöffnet?", "Erst am {} wieder.", "Verstanden, am {} wieder."),
        ("fr", "+33142345678", 1, "Dis-lui que je passe demain.", "Bonjour, je suis un assistant IA. Marie passera vous voir demain.", "Je ne suis pas là, plutôt {}.", "Très bien, je lui dirai {}."),
    ] {
        reset_refused_flags();
        let id = "told-answer";
        let (root, store) = errand_for(id, task, number, "", true);
        let there = chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(hours * 3600).unwrap()).date_naive();
        let day = weekday(lang, there + chrono::Duration::days(2));
        let (theirs, reply) = (theirs.replace("{}", day), reply.replace("{}", day));
        let mut s = clinic_steps(opening, &theirs, &reply, false);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains(&reply)).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(1_200)).await;
        let got: Vec<_> = ["they have it wrong", "The day you were given is"].iter().flat_map(|mark| notes(&fake, mark)).collect();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_answer", &fake, &r, force);
        assert!(got.is_empty(), "{lang} {theirs}: {got:?}");
    }
}

/// The phone of an emergency contact, or a second one, is the owner's to give: the number to
/// call back is not handed out for it.
#[tokio::test]
async fn replay_told_right_another_persons_phone_is_asked_of_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, question) in [
        ("zh", "緊急聯絡人的電話是多少？"),
        ("en", "What is the emergency contact's phone number?"),
        ("fr", "Quel est le téléphone de la personne à appeler en cas d'urgence ?"),
        ("ru", "Какой телефон у родственника?"),
        ("vi", "Số điện thoại người thân là gì?"),
        ("ja", "別の電話番号はありますか？"),
    ] {
        reset_refused_flags();
        let id = "told-other";
        let (root, store) = clinic_errand(id, true, false, "", "0912345678");
        let mut s = opened();
        s.push(Step::Send(in_text("OK?")));
        s.push(Step::Send(ask_owner("q-1", question)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK, 1."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}");
        let told = tool_answer(&fake, 0)["response"].clone();
        let asked = store.replay_questions(id).len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("told_other", &fake, &r, force);
        assert_eq!(asked, 1, "{lang}: {told}");
        assert!(!told.to_string().contains("0912345678"), "{lang}: {told}");
    }
}