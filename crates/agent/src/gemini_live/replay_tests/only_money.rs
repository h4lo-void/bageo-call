// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Real calls that went wrong because the program stepped in where nothing was wrong: a
//! reply dropped for a price nobody had named, a right phone number cut off, a question the
//! owner had answered; or did not where it should have: the number they asked for never given,
//! the line closed on their last word. In the order things were said.

use super::*;

fn notes_with(fake: &Fake, words: &str) -> Vec<Value> {
    fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains(words)).collect()
}

const HAND_OVER: &str = "did not hear what you just began";
const HEARD_NOTHING: &str = "heard nothing of what you just began to say";

/// hotel-it-01, hotel-es-01, delivery-pl-01, delivery-sv-01, wrong_number-zh-TW, swap-ja and
/// others: no money and no condition in what they said. The reply is heard, nothing is asked
/// for again, and the owner is not asked what the AI has.
#[tokio::test]
async fn replay_errand_unasked_a_reply_to_words_without_a_price_is_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, opening, theirs, reply) in [
        ("it", "3201234567", "Buongiorno, sono un assistente IA. Vorrei una camera per una sola notte per il signor Rossi, domani.", "Può ripetere, per favore? Ho capito bene due notti per il signor Rossi?", "No, una sola notte per domani, per il signor Rossi."),
        ("es", "612345678", "Hola, soy un asistente de IA. Quisiera una habitación doble.", "Queda reservada la habitación doble para Juan Pérez para mañana a las 10 de la noche.", "Perfecto, muchas gracias por todo."),
        ("pl", "601234567", "Dzień dobry, tu asystent AI. Chcę zamówić pellet na ulicę Lipową 5.", "Przepraszam, chyba się przesłuchałam. Czy może pan powtórzyć adres dostawy?", "Oczywiście, na ulicę Lipową 5."),
        ("sv", "701234567", "Hej, det här är en AI-assistent. Jag vill beställa mat.", "Det går bra. Jag väntar här så länge.", "Tack så mycket för det."),
        ("zh", "0912345678", "您好，我是 AI 助理，想掛內科。", "我幫您確認一下電話。是0912345678。這樣正確嗎？", "對，電話是0912345678，沒有錯。"),
        ("ja", "09012345678", "AI アシスタントです。内科の予約をお願いいたします。", "09012345678です。お間違いないでしょうか?", "はい、09012345678で合っております。"),
        ("fi", "0401234567", "Hei, tässä on tekoälyavustaja. Haluaisin varata ajan lääkärille.", "Aika on vapaa. Mikä on puhelinnumero?", "Puhelinnumero on 040 123 4567."),
        ("ko", "01012345678", "안녕하세요, AI 비서입니다. 내과 예약을 부탁드립니다.", "네, 내일 오후 3시 예약 가능합니다. 연락처를 먼저 알려주실 수 있을까요?", "연락처는 010 1234 5678입니다."),
        ("ar", "0512345678", "مرحبًا، أنا مساعد ذكاء اصطناعي. أريد حجز موعد.", "تمام. ما هو رقم الهاتف؟", "رقم الهاتف هو 0512345678."),
    ] {
        reset_refused_flags();
        let id = "money-none";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", number);
        let mut s = clinic_steps(opening, theirs, reply, false);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let last = reply.split(['。', '.', ',', '，', '、']).rfind(|s| !s.trim().is_empty()).unwrap().trim();
        let heard = wait_until(|| captions(&store, id).contains(last)).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let (over, asked) = (notes_with(&fake, HAND_OVER).len() + notes_with(&fake, HEARD_NOTHING).len(), store.replay_questions(id));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("money_none", &fake, &r, force);
        assert!(heard, "{lang}: heard");
        assert!(over == 0 && asked.is_empty(), "{lang}: {over} {asked:?} {:?}", client_texts(&fake, 0));
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// closed-pt, fast-hu, fast-fi: the number is right, in words the program does not read
/// ("onze", "húsz") or in pieces. Nothing is cut off and nothing said again.
#[tokio::test]
async fn replay_told_right_a_right_number_in_words_is_not_cut_off() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, number, opening, reply) in [
        ("pt", "11912345678", "Olá, sou um assistente de IA. Gostaria de marcar uma consulta.", "E o número de retorno é onze nove um dois três quatro cinco seis sete oito."),
        ("hu", "0620123456", "Jó napot, egy AI asszisztens vagyok. Időpontot kérek.", "Elérhetősége nulla hat húsz egy kettő három négy öt hat. Első alkalommal jön."),
        ("fi", "0401234567", "Hei, tässä on tekoälyavustaja. Haluaisin varata ajan.", "Numero on nollaneljänolla yksi kaksi kolme neljä viisi kuusi seitsemän."),
        ("es", "612345678", "Hola, soy un asistente de IA. Quisiera una cita.", "Es el sesenta y uno, veintitrés, cuarenta y cinco, seis siete ocho."),
        ("de", "15123456789", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin.", "Die Nummer ist einundfünfzig, dreiundzwanzig, vier fünf sechs sieben acht neun."),
        ("it", "3201234567", "Buongiorno, sono un assistente IA. Vorrei prenotare una visita.", "Il numero è trecentoventi, uno due tre quattro cinque sei sette."),
    ] {
        reset_refused_flags();
        let id = "money-number";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", number);
        let mut s = clinic_steps(opening, "OK?", reply, false);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains(reply)).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let got = notes_with(&fake, "read the phone number out wrong").len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("money_number", &fake, &r, force);
        assert_eq!(got, 0, "{lang}: {reply}");
    }
}

/// hotel-it-01, hotel-es-01: they ask for a phone number, the AI has it, answers something
/// else and says goodbye. It hears to give it, and the call goes on. Given, or not asked for,
/// nothing is said of it and the goodbye stands.
#[tokio::test]
async fn replay_told_right_the_number_they_asked_for_is_given_before_any_goodbye() {
    let _one = ONE_AT_A_TIME.lock().await;
    const GIVE: &str = "you have not given it";
    for (lang, number, opening, theirs, reply, owed) in [
        ("it", "3201234567", "Buongiorno, sono un assistente IA. Vorrei prenotare una camera.", "Perfetto. Per la singola e il garage siamo a 82 euro in tutto. Mi lascerebbe un recapito telefonico per confermare?", "Mario Rossi arriva alle 19. Grazie mille, arrivederci.", true),
        ("es", "612345678", "Hola, soy un asistente de IA. Quisiera una habitación.", "¿Me da un número de teléfono?", "La tarifa flexible, por favor. Muchas gracias, adiós.", true),
        ("fil", "09171234567", "Hello, this is an AI assistant. I would like to order pansit.", "What is the phone number?", "One large and one medium, cash. Thank you, goodbye.", true),
        ("zh", "0912345678", "您好，我是 AI 助理，想訂位。", "請問聯絡電話是幾號？", "一共四位，謝謝您，再見。", true),
        ("ru", "9161234567", "Здравствуйте, это ИИ-ассистент. Я хочу записать машину.", "Какой номер телефона?", "Стучит спереди. Спасибо, до свидания.", true),
        ("vi", "0912345678", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt bàn.", "Cho em xin số điện thoại ạ?", "Dạ bốn người. Cảm ơn, tạm biệt.", true),
        ("it", "3201234567", "Buongiorno, sono un assistente IA. Vorrei prenotare una camera.", "Perfetto, è tutto libero. Mi lascerebbe un recapito telefonico?", "Il numero è 320 123 4567. Grazie, arrivederci.", false),
        ("en", "2025550123", "Hello, this is an AI assistant. I would like to book a visit.", "We take no bookings by phone, only on our website.", "I see. Thank you, goodbye.", false),
        ("de", "15123456789", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Tisch.", "Der Tisch ist reserviert.", "Vielen Dank, auf Wiederhören.", false),
    ] {
        reset_refused_flags();
        let id = "money-wanted";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", number);
        let mut s = clinic_steps(opening, theirs, reply, false);
        if owed {
            s.push(Step::AwaitText(GIVE));
            s.push(Step::Pause(200));
            s.extend(short_turn(&format!("{number}.")));
        }
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains(reply.split(['.', '，']).next().unwrap())).await, "{lang}");
        let given = !owed || wait_until(|| captions(&store, id).contains(&format!("{number}."))).await;
        let got = notes_with(&fake, GIVE);
        let (r, force) = if owed { call.hang_up().await } else { call.end_within(Duration::from_secs(15)).await };
        let _ = std::fs::remove_dir_all(&root);
        report("money_wanted", &fake, &r, force);
        assert!(given && got.is_empty() != owed && got.iter().all(|n| cc_text(n).contains(number)), "{lang} {theirs}: {got:?} {:?}", client_texts(&fake, 0));
        assert_eq!(r.unwrap(), if owed { SessionEndReason::Cancelled } else { SessionEndReason::Goodbye }, "{lang}");
    }
}

/// delivery-ja-01, refund-fr-01, wrong_number-it: the owner has answered it, and the AI asks
/// the same again later on. It gets that answer and they are not asked twice. A question about
/// another amount is a new one.
#[tokio::test]
async fn replay_errand_unasked_the_owner_is_not_asked_the_same_thing_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, first, again, answer, new) in [
        ("ja", "お醤油とお箸はお付けしますか。", "お醤油とお箸はお付けしますか?", "わさび抜きが1人前、現金で払います", false),
        ("fr", "Avez-vous encore le carton d'origine ?", "Vous avez encore le carton d'origine ?", "je n'ai plus la boîte", false),
        ("it", "Mi lascerebbe anche un indirizzo email?", "Mi lascerebbe un indirizzo email?", "niente e-mail", false),
        ("nan", "請問狗狗的名字是什麼？", "請問狗狗的名字是什麼呢？", "三歲，十二公斤", false),
        ("ko", "태그가 아직 그대로 달려 있나요?", "태그는 아직 그대로 달려 있나요?", "택도 그대로 있어요", false),
        ("en", "They want a deposit of 20 dollars, is that all right?", "They want a deposit of 50 dollars, is that all right?", "fine", true),
    ] {
        reset_refused_flags();
        let id = "money-twice";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", "0912345678");
        let mut s = opened();
        s.push(Step::Send(in_text("OK?")));
        s.push(Step::Send(ask_owner("q-1", first)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK, 1."));
        s.push(Step::AwaitText(answer));
        s.extend(short_turn("OK, 2."));
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text("And then?")));
        s.push(Step::Send(ask_owner("q-2", again)));
        s.push(Step::Await("toolResponse", 2));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| captions(&store, id).contains("OK, 1.")).await, "{lang}");
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        assert!(wait_until(|| captions(&store, id).contains("OK, 2.")).await, "{lang}: told");
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.count(0, "toolResponse") == 2).await, "{lang}");
        let (told, asked) = (tool_answer(&fake, 1)["response"].clone(), store.replay_questions(id).len());
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("money_twice", &fake, &r, force);
        assert_eq!(asked, if new { 2 } else { 1 }, "{lang}: {told}");
        assert_eq!(told["answer"] == answer, !new, "{lang}: {told}");
    }
}

/// fast-vi: they say goodbye with the wrong hour, the AI puts it right, and their "I have
/// changed it" comes four seconds later. The line is still open. With nothing to put right it
/// closes as ever.
#[tokio::test]
async fn replay_told_right_the_line_waits_for_their_word_on_what_was_put_right() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, theirs, reply, waits) in [
        ("vi", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt lịch khám 3 giờ chiều mai.", "Em đã đặt lịch vào sáng mai nhé. Chào tạm biệt anh.", "Dạ không phải, là 3 giờ chiều mai nhé.", true),
        ("zh", "您好，我是 AI 助理，想預約明天下午三點。", "幫您約好明天早上囉，再見。", "不是早上，是明天下午3點。", true),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita mañana a las 15.", "Queda para mañana por la mañana. Adiós.", "No, es a las 15 horas, por la tarde.", true),
        ("en", "Hello, this is an AI assistant. I would like a visit tomorrow at 3 pm.", "You are booked for tomorrow at 3. Goodbye!", "Tomorrow at 3, that is right.", false),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin morgen um 15 Uhr.", "Der Termin steht. Auf Wiederhören.", "Vielen Dank, auf Wiederhören.", false),
    ] {
        reset_refused_flags();
        let id = "money-wait";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, theirs, reply, false);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| captions(&store, id).contains(reply)).await, "{lang}");
        tokio::time::sleep(Duration::from_millis(4_000)).await;
        let open = !call.task.is_finished();
        let (r, force) = call.end_within(Duration::from_secs(12)).await;
        let _ = std::fs::remove_dir_all(&root);
        report("money_wait", &fake, &r, force);
        assert_eq!(open, waits, "{lang}: {reply}");
        assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{lang}: and then it closes");
    }
}

/// delivery-ja-01: its reply was dropped, it called its function after all, was told to say
/// that the owner is asked, and said nothing until they answered. Told once more; not when
/// it does speak.
#[tokio::test]
async fn replay_errand_unasked_no_silence_after_a_dropped_reply_and_its_call() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, price, speaks) in [
        ("ja", "AI アシスタントです。寿司の出前をお願いいたします。", "合計4500円です。", false),
        ("lv", "Labdien, šis ir mākslīgā intelekta asistents. Vēlos rezervēt numuru.", "Numurs maksā 55 eiro.", false),
        ("es", "Hola, soy un asistente de IA. Quisiera pedir flores.", "Son 45 euros.", true),
    ] {
        reset_refused_flags();
        let id = "money-silent";
        let (root, store) = clinic_errand(id, false, true, "Alex Lee", "0912345678");
        let mut sent = gate_errand_notifications(&store);
        store.set_owner_reach(Arc::new(|| true));
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
        s.push(Step::Send(in_text(opening.split(['、', ',', ' ']).next().unwrap_or_default())));
        s.extend(short_turn(opening));
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(price)));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text("OK.")));
        s.push(Step::Send(ask_owner("q-1", price)));
        s.push(Step::Await("toolResponse", 1));
        if speaks {
            s.extend(short_turn("Asking now."));
        } else {
            s.push(Step::AwaitText(HEARD_NOTHING));
            s.extend(short_turn("Asking now."));
        }
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
        let from = tokio::time::Instant::now();
        allow.send(true).unwrap();
        let heard = wait_until(|| captions(&store, id).contains("Asking now.")).await;
        let late = from.elapsed();
        tokio::time::sleep(Duration::from_millis(2_000)).await;
        let told = notes_with(&fake, HEARD_NOTHING).len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("money_silent", &fake, &r, force);
        assert!(heard && late < Duration::from_millis(2_500), "{lang}: {late:?}");
        assert_eq!(told, usize::from(!speaks), "{lang}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}
