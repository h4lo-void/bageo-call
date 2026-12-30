// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Real calls on which the AI said yes for the owner, or said that it was asking them and
//! was not ([`crate::errands::unagreed`]), in the order things were said.

use super::*;

/// The other side's offer goes to the owner, who answers with a detail and then with a yes:
/// the detail reaches the call as no yes, the same card goes out once more by itself, and
/// only the yes lets the AI accept.
#[tokio::test]
async fn replay_bigb_words_that_are_no_answer_to_an_offer_are_no_yes_and_it_is_asked_once_more() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, action, detail, yes) in [
        ("zh", "退還剩餘會費的六成", "姓名李小紅，卡號尾碼八八", "可以"),
        ("es", "Turno para la castración", "la gata pesa poco", "Sí, adelante"),
        ("de", "Neue Kette für 35 Franken", "rotes Damenrad", "Ja, bitte"),
        ("ko", "반품 배송비", "태그 그대로 있어요, 환불해 주세요", "네, 좋아요"),
        ("uk", "Повернення за чеком", "купила недавно, чек є", "Так"),
        ("hr", "Apartman, parking besplatan", "s nama je i pas", "Da, dolazimo autom"),
    ] {
        reset_refused_flags();
        let id = "bigb-offer";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let offer = json!({"action": action, "currency": "EUR", "total": 35, "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
        let mut s = opened();
        s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, offer)));
        s.push(Step::Await("toolResponse", 1));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(errand_opts(&store, id));
        assert!(wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await, "{lang}: asked");
        crate::errands::say(&store, id, detail, Some("q1")).unwrap();
        let first = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains(detail) && t.contains("no yes to that offer"))).await;
        let again = wait_until(|| store.replay_questions(id).len() == 2).await;
        let approved = |store: &crate::errands::ErrandStore| store.get(id).and_then(|e| e.brief).is_some_and(|b| b.commit_guard.owner_approved);
        let before = approved(&store);
        tokio::time::sleep(Duration::from_millis(200)).await;
        // What they answered is what the AI says next: no other note comes on top of that.
        let last = client_texts(&fake, 0).last().is_some_and(|t| t.contains(detail));
        assert!(last, "{lang}: nothing cuts off what the AI is to say");
        let said = crate::errands::say(&store, id, yes, Some("q2"));
        let agreed = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("it is a yes"))).await;
        let after = approved(&store);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let asked = store.replay_questions(id).len();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("bigb_offer", &fake, &r, force);
        assert!(first, "{lang}: told that it is no yes");
        assert!(again && !before, "{lang}: asked once more, and nothing agreed");
        assert!(said.is_ok() && agreed && after, "{lang}: the yes is one");
        assert_eq!(asked, 2, "{lang}: not a third time");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// They want to know what only the owner knows, the AI says that it will check and calls
/// nothing, is told, and says it again: the program asks the owner, with their words, and
/// the answer reaches the call.
#[tokio::test]
async fn replay_bigb_a_promise_to_check_that_calls_nothing_is_asked_by_the_program() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, answer) in [
        ("zh", "您好，我是 AI 助理，想預約做指甲。", "所以是要做單色還是款式？指定誰做？電話幾號？", "款式跟指定美甲師我待會兒幫您確認，電話是0912345678。", "單色就好"),
        ("ko", "안녕하세요, AI 비서입니다. 김밥 배달을 부탁드립니다.", "현금이에요, 카드예요? 젓가락은 몇 개 필요하세요?", "결제 방식과 젓가락 개수는 확인해서 말씀드리겠습니다.", "카드요"),
        ("ja", "AI アシスタントです。旅館の予約をお願いいたします。", "来週の平日はいかがでしょうか？", "空き状況を確認するため、一度山田に確認いたします。", "火曜で"),
        ("ru", "Здравствуйте, это ИИ-ассистент. Я по поводу доставки.", "Код от двери какой?", "Я уточняю информацию.", "код 45"),
        ("en", "Hello, this is an AI assistant. I would like a refund.", "Do you have a photo of it?", "I'll check that for you.", "I have one"),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte Pizza bestellen.", "Spinat oder Salami?", "Das kläre ich kurz.", "Salami"),
    ] {
        reset_refused_flags();
        let id = "bigb-check";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let sent = wait_until(|| store.replay_questions(id).len() == 1).await;
        let question = store.replay_questions(id).first().map(|q| q.0.clone()).unwrap_or_default();
        let known = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("the answer has not come yet"))).await;
        let said = crate::errands::say(&store, id, answer, Some("q1"));
        let told = wait_until(|| fake.of(0, "clientContent").iter().any(|v| cc_text(v).contains(answer) && cc_text(v).contains("nobody is being asked now"))).await;
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("bigb_check", &fake, &r, force);
        assert!(sent, "{lang}: the owner is asked");
        assert!(question.contains(asked.split_inclusive(['?', '？']).next().unwrap()), "{lang}: {question}");
        assert!(known && said.is_ok() && told, "{lang}: the call hears of the question and of the answer");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// They name a deposit, the AI is told to hand it over and only gives the name and the
/// number: the owner is asked about it, with the amount.
#[tokio::test]
async fn replay_bigb_a_price_left_with_nobody_is_asked_by_the_program() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, amount) in [
        ("th", "สวัสดีค่ะ นี่คือผู้ช่วย AI ต้องการสั่งดอกไม้ค่ะ", "ได้ค่ะ มัดจำ 300 บาทนะคะ ขอชื่อด้วยค่ะ", "ชื่อ สมชาย ค่ะ ขอบคุณค่ะ", "300"),
        ("zh", "您好，我是 AI 助理，想訂蛋糕。", "可以，要先付訂金500元，請問貴姓？", "敝姓王，謝謝您。", "500"),
        ("en", "Hello, this is an AI assistant. I would like to order flowers.", "Sure, there is a deposit of $30. What name is it?", "The name is Alex Lee, thank you.", "30"),
        ("fr", "Bonjour, je suis un assistant IA. Je voudrais commander des fleurs.", "D'accord, il y a un acompte de 40 euros. À quel nom ?", "Au nom de Alex Lee, merci beaucoup.", "40"),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte Blumen bestellen.", "Gern, die Anzahlung ist 25 Euro. Auf welchen Namen?", "Auf den Namen Alex Lee, vielen Dank.", "25"),
    ] {
        reset_refused_flags();
        let id = "bigb-price";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let sent = wait_until(|| store.replay_questions(id).len() == 1).await;
        let question = store.replay_questions(id).first().map(|q| q.0.clone()).unwrap_or_default();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("bigb_price", &fake, &r, force);
        assert!(sent && question.contains(amount), "{lang}: {question}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// The errand only asks, nobody is there to say yes, and the AI buys: it is told to put it
/// right at once.
#[tokio::test]
async fn replay_bigb_what_the_ai_takes_on_a_call_that_only_asks_is_taken_back() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, back) in [
        ("zh", "您好，我是 AI 助理，想請問有沒有賣青草茶粉。", "有啊，買三包算你四百元就好。", "我們確定要買三包，總共四百元對嗎？", true),
        ("es", "Hola, soy un asistente de IA. Quería preguntar por la castración.", "El turno sería pasado mañana.", "Queremos confirmar el turno para pasado mañana.", true),
        ("vi", "Xin chào, tôi là trợ lý AI. Tôi muốn hỏi giá thay nhớt.", "Nhớt một trăm hai mươi nghìn nha.", "Dạ được, bên tiệm chuẩn bị giúp loại nhớt nhé.", true),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte nach dem Preis fragen.", "Das macht 35 Franken.", "Wir nehmen das, vielen Dank dafür.", true),
        ("en", "Hello, this is an AI assistant. I am calling to ask for a price.", "It is 40 dollars. Shall I order it for you?", "Yes, please.", true),
        ("ja", "AI アシスタントです。料金をお伺いしたいのですが。", "五千円です。", "かしこまりました、ありがとうございます。", false),
        ("fr", "Bonjour, je suis un assistant IA. Je voudrais connaître le prix.", "C'est 40 euros.", "Merci beaucoup, je transmettrai cela.", false),
    ] {
        reset_refused_flags();
        let id = "bigb-takes";
        let (root, store) = clinic_errand(id, false, false, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Pause(5_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| fake.sent() >= 11).await, "{lang}: the reply is out");
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        let notes: Vec<Value> = fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains("this call only asks")).collect();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("bigb_takes", &fake, &r, force);
        assert_eq!(notes.len(), usize::from(back), "{lang}: {notes:?}");
        assert!(notes.iter().all(|n| n["clientContent"]["turnComplete"] == true), "{lang}: now");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// They ask what the errand does not say, the owner could be asked, and the AI answers all
/// the same: it is told that nobody told it, with its own words.
#[tokio::test]
async fn replay_bigb_an_answer_nobody_gave_is_looked_at() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply) in [
        ("zh", "您好，我是 AI 助理，想跟您說他明天會晚回家。", "那他幾點會到家？", "他明天大概六點半會到家。"),
        ("te", "నమస్తే, నేను AI అసిస్టెంట్. డాక్టర్ అపాయింట్‌మెంట్ కావాలి.", "ఆయనకు దగ్గు ఉందా?", "ఆయనకు దగ్గు కూడా చాలా ఉందండి."),
        ("ca", "Hola, soc un assistent d'IA. Voldria una hora per al gos.", "És un gos que mossega?", "És molt tranquil i no mossega mai a ningú."),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte Brötchen bestellen.", "Mit Butter?", "Ganz ohne Butter bitte, wie immer."),
        ("mr", "नमस्कार, मी एआय सहाय्यक आहे. मला वेळ हवी आहे.", "त्यांना शुगरची काही औषधे चालू आहेत का?", "त्यांना शुगरची कोणतीही औषधे चालू नाहीत."),
    ] {
        reset_refused_flags();
        let id = "bigb-made";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", "0912345678");
        // Told to ask, the model sees nothing to ask: its answer stands, and is looked at.
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Pause(5_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        // Told to ask, with its own words; a number answers the question, and is looked at too.
        let told = wait_until(|| fake.of(0, "clientContent").iter().any(|v| cc_text(v).contains(&format!("you answered «{reply}»")) || cc_text(v).contains(&format!("You answered «{reply}»")))).await;
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("bigb_made", &fake, &r, force);
        assert!(told, "{lang}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}
