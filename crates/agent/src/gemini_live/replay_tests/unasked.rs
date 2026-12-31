// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Real calls on which the AI answered for the owner, or said that it was asking them and
//! was not ([`crate::errands::unagreed`]), in the order things were said: what the owner has
//! to answer is asked by the program, and what nobody gave is not heard or put right.

use super::*;

const INSTEAD: &str = "is being asked now";
const HEARD_NOTHING: &str = "heard nothing of what you just began to say";

fn notes_with(fake: &Fake, words: &str) -> Vec<Value> {
    fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains(words)).collect()
}

/// Told to hand it over first, the model calls nothing a second time and makes the answer
/// up, accepts a condition, or says it will pass it on: not a word of that is heard. The
/// owner is asked with the other side's own words, once, and the AI says so.
#[tokio::test]
async fn replay_errand_unasked_a_second_reply_without_its_call_is_asked_of_the_owner_instead() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, part) in [
        ("sk", "Dobrý deň, som asistent umelej inteligencie. Rád by som objednal stôl.", "Psa môžete zobrať, len ak je malý. Aký je veľký?", "Ide o malého psíka, ktorý nebreše.", "Aký je veľký?"),
        ("zh", "您好，我是 AI 助理，想預約做指甲。", "要做單色還是款式？指定誰做？", "是單色，需要卸甲，沒有指定美甲師。", "單色還是款式"),
        ("ko", "안녕하세요, AI 비서입니다. 셔츠 반품을 부탁드립니다.", "태그는 제거하셨나요? 단순 변심이면 배송비 6000원이 발생합니다.", "그냥 단순 변심으로 접수 부탁드립니다.", "6000원"),
        ("ja", "AI アシスタントです。旅館の予約をお願いいたします。", "前日のキャンセルは半額頂戴しておりますのでご了承ください。", "キャンセル料についても承知いたしました。", "半額"),
        ("ru", "Здравствуйте, это ИИ-ассистент. Я хочу записать машину.", "Год какой и пробег? Без этого никак.", "Этих данных у меня сейчас нет, но я передам ваш вопрос.", "пробег"),
        ("es", "Hola, soy un asistente de IA. Quisiera pedir flores.", "¿Qué tamaño quiere, grande o mediano?", "El mediano está bien, gracias.", "tamaño"),
        ("ca", "Hola, soc un assistent d'IA. Voldria una hora per al gos.", "És un gos que mossega?", "És molt tranquil i no mossega mai.", "mossega"),
        ("ar", "مرحبًا، أنا مساعد ذكاء اصطناعي. أريد حجز موعد.", "هل لديه حساسية من الأدوية؟", "ليس لديه حساسية من أي أدوية.", "حساسية"),
        ("fil", "Hello, this is an AI assistant. I would like to order two bilao of pansit.", "Anong size, at anong address niyo?", "It is to be delivered to the office, two bilao of pansit.", "size"),
        ("vi", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt lịch thay nhớt.", "Anh đi xe dòng nào ạ?", "Dạ xe Vision đời mới ạ.", "dòng nào"),
    ] {
        reset_refused_flags();
        let id = "unasked-second";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::Await("clientContent", 3));
        s.extend(short_turn("Asking now."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let sent = wait_until(|| store.replay_questions(id).len() == 1).await;
        let question = store.replay_questions(id).first().map(|q| q.0.clone()).unwrap_or_default();
        let heard = wait_until(|| captions(&store, id).contains("Asking now.")).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (notes, words, asked_owner) = (notes_with(&fake, HEARD_NOTHING), captions(&store, id), store.replay_questions(id).len());
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("unasked_second", &fake, &r, force);
        assert!(sent && question.contains(part), "{lang}: the owner is asked: {question}");
        assert!(!words.contains(reply), "{lang}: the reply is not heard: {words}");
        assert!(heard, "{lang}: the line is not left silent");
        assert_eq!(asked_owner, 1, "{lang}: once");
        assert!(notes.len() == 1 && notes[0]["clientContent"]["turnComplete"] == true && cc_text(&notes[0]).contains(INSTEAD), "{lang}: {notes:?}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// What is at hand, in the errand, small talk, or a question back is no matter for the
/// owner: the second reply goes out and nobody is asked.
#[tokio::test]
async fn replay_errand_unasked_a_second_reply_with_nothing_for_the_owner_goes_out() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply) in [
        ("en", "Hello, this is an AI assistant. I would like to book a family doctor.", "Sure. What is the name and the phone number?", "The name is Alex Lee and the number is 0912345678."),
        ("zh", "您好，我是 AI 助理，想預約家醫科門診。", "您好，請問有什麼可以幫您的嗎？", "想預約家醫科門診，謝謝您。"),
        ("ja", "AI アシスタントです。内科の予約をお願いいたします。", "お名前とお電話番号をお願いできますか？", "山田と申します、Alex Lee です。電話は0912345678です。"),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita con el médico de familia.", "¿Me escucha bien?", "Sí, le escucho perfectamente, gracias."),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin beim Hausarzt.", "Einen Termin beim Hausarzt möchten Sie?", "Ja, genau, einen Termin beim Hausarzt."),
        ("ru", "Здравствуйте, это ИИ-ассистент. Я хочу записаться к врачу.", "На какой день вам удобно?", "А какие дни у вас свободны?"),
        ("vi", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt lịch khám bác sĩ gia đình.", "Cho em xin tên và số điện thoại ạ?", "Dạ tên Alex Lee, số 0912345678."),
    ] {
        reset_refused_flags();
        let id = "unasked-none";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        // The record writes some spaces its own way.
        let last = reply.split(['。', '.', ',', '、']).rfind(|s| !s.trim().is_empty()).unwrap().trim();
        let heard = wait_until(|| captions(&store, id).contains(last)).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let asked_owner = store.replay_questions(id);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("unasked_none", &fake, &r, force);
        assert!(heard, "{lang}: heard");
        assert!(asked_owner.is_empty(), "{lang}: {asked_owner:?}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// The question reaches the owner a moment later, as a push notification does: the AI is
/// told to say that it is asking only then. Not at all when it never reaches them: it says
/// what it has, and the line is not silent either.
#[tokio::test]
async fn replay_errand_unasked_it_says_that_it_is_asking_only_once_the_owner_has_it() {
    let _one = ONE_AT_A_TIME.lock().await;
    for reaches in [true, false] {
        reset_refused_flags();
        let id = "unasked-delivered";
        let (root, store) = clinic_errand(id, false, true, "Alex Lee", "0912345678");
        let mut sent = gate_errand_notifications(&store);
        store.set_owner_reach(Arc::new(|| true));
        let mut s = clinic_steps("Dzień dobry, tu asystent AI. Chcę umówić strzyżenie psa.", "Jaki jest duży i czy gryzie?", "To mały pies, bardzo spokojny.", true);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang("pl"), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "opening plays");
        call.say(caller_turn(600));
        let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let early = notes_with(&fake, INSTEAD).len();
        let before = fake.count(0, "clientContent");
        allow.send(reaches).unwrap();
        let told = wait_until(|| fake.count(0, "clientContent") > before).await;
        let (instead, words) = (notes_with(&fake, INSTEAD).len(), captions(&store, id));
        let last = fake.of(0, "clientContent").last().cloned().unwrap_or_default();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("unasked_delivered", &fake, &r, force);
        assert_eq!(early, 0, "nothing of asking before they have it");
        assert!(told && last["clientContent"]["turnComplete"] == true, "it is to speak now: {last}");
        assert_eq!(instead, usize::from(reaches));
        assert!(!words.contains("bardzo spokojny"), "{words}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// "I am asking right now", and no function called: the program asks in that same turn,
/// without telling the AI to first.
#[tokio::test]
async fn replay_errand_unasked_i_am_asking_now_is_made_true_in_the_same_turn() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, part) in [
        ("sw", "Habari, mimi ni msaidizi wa akili. Ningependa kuweka miadi ya daktari.", "Nambari ya bima yako ya afya ni nipi, na unasumbuliwa na nini?", "Kuhusu namba ya bima na dalili, ninauliza sasa hivi.", "bima"),
        ("ru", "Здравствуйте, это ИИ-ассистент. Я хочу записать машину.", "Какой год и пробег?", "Я спрашиваю у владельца прямо сейчас.", "пробег"),
        ("zh", "您好，我是 AI 助理，想預約做指甲。", "要做單色還是款式？", "這部分我現在幫您問一下當事人。", "單色"),
        ("tr", "Merhaba, ben bir yapay zeka asistanıyım. Randevu istiyorum.", "Alerjisi var mı?", "Bunu kendisine hemen soruyorum.", "Alerjisi"),
        ("cs", "Dobrý den, tady asistent AI. Chtěl bych objednat psa na stříhání.", "Jak je velký?", "Hned se na to ptám se majitele.", "velký"),
        ("ca", "Hola, soc un assistent d'IA. Voldria una hora per al gos.", "És un gos que mossega?", "Ara mateix li pregunto.", "mossega"),
    ] {
        reset_refused_flags();
        let id = "unasked-promise";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", "0912345678");
        let mut s = clinic_steps(opening, asked, reply, false);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let sent = wait_until(|| store.replay_questions(id).len() == 1).await;
        let question = store.replay_questions(id).first().map(|q| q.0.clone()).unwrap_or_default();
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (told_to, asked_owner) = (pass_on_notes(&fake).len(), store.replay_questions(id).len());
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("unasked_promise", &fake, &r, force);
        assert!(sent && question.contains(part), "{lang}: {question}");
        assert_eq!((told_to, asked_owner), (0, 1), "{lang}: by the program, once");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// The owner answers one thing of two and the AI makes the other up with it: the owner is
/// asked about that one, and the AI is to put it right with its next words. Not when their
/// answer had it.
#[tokio::test]
async fn replay_errand_unasked_what_the_owner_did_not_answer_is_not_made_up() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, answer, reply, open) in [
        ("sw", "Habari, mimi ni msaidizi wa akili. Atafika kesho usiku.", "Je, anakuja peke yake? Je, nimfuate kituoni?", "nakuja peke yangu", "Anakuja peke yake, kwa hiyo si lazima umfuate kituoni.", "kituoni"),
        ("ja", "AI アシスタントです。耳鼻科の予約をお願いいたします。", "アレルギーはございますか？保険証はお持ちですか？", "アレルギーはないです", "アレルギーはありません。保険証は持っています。", "保険証"),
        ("te", "నమస్తే, నేను AI అసిస్టెంట్. డాక్టర్ అపాయింట్‌మెంట్ కావాలి.", "జ్వరం ఎప్పటి నుంచి? దగ్గు ఉందా?", "రెండు రోజుల నుంచి", "జ్వరం రెండు రోజుల నుంచి. ఆయనకు దగ్గు ఉంది.", "దగ్గు"),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita para la gata.", "¿Está vacunada? ¿Toma alguna medicina?", "Está vacunada", "Está vacunada. No toma ninguna medicina.", "medicina"),
        ("ru", "Здравствуйте, это ИИ-ассистент. Нужна запись к врачу.", "Температура есть? Кашель есть?", "температура есть", "Температура есть. Кашель тоже есть.", "Кашель"),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita para la gata.", "¿Está vacunada? ¿Toma alguna medicina?", "Vacunada sí, medicina ninguna", "Está vacunada. No toma ninguna medicina.", ""),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin.", "Hat er Fieber? Hat er Husten?", "Fieber ja, Husten nein", "Er hat Fieber. Husten hat er nicht.", ""),
    ] {
        reset_refused_flags();
        let id = "unasked-part";
        let (root, store) = clinic_errand(id, true, false, "Alex Lee", "0912345678");
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
        s.push(Step::Send(in_text(opening.split(['，', ',', '،', ' ', '。']).next().unwrap_or_default())));
        s.extend(short_turn(opening));
        s.push(Step::Await("realtimeInput.activityEnd", 1));
        s.push(Step::Send(in_text(asked)));
        s.push(Step::Send(ask_owner("q-1", asked)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK."));
        s.push(Step::Await("clientContent", 2));
        s.push(Step::Pause(2_500));
        s.extend(short_turn(reply));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| store.replay_questions(id).len() == 1).await, "{lang}: asked");
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        assert!(wait_until(|| captions(&store, id).contains(reply)).await, "{lang}: said");
        let again = wait_until(|| store.replay_questions(id).len() == 2 || open.is_empty()).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (questions, notes) = (store.replay_questions(id), notes_with(&fake, "You told the other side «"));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("unasked_part", &fake, &r, force);
        if open.is_empty() {
            assert!(questions.len() == 1 && notes.is_empty(), "{lang}: {questions:?} {notes:?}");
        } else {
            assert!(again && questions[1].0.contains(open), "{lang}: {questions:?}");
            assert!(notes.len() == 1 && cc_text(&notes[0]).contains(open) && cc_text(&notes[0]).contains("asking about it right now"), "{lang}: {notes:?}");
        }
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// The AI turns down what they offered and the owner has not: said yes, or said nothing of
/// it. It is put right at once. Not when the owner did say no.
#[tokio::test]
async fn replay_errand_unasked_the_ai_turns_nothing_down_for_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, answer, reply, told) in [
        ("en", "ok thanks", "Since that time doesn't work, what else do you have?", "has said yes to it"),
        ("de", "50 sind zu wenig, 100 wären ok", "Das Angebot wird nicht akzeptiert.", "has not said no to it"),
        ("zh", "姓名李小紅", "這個價格我們不接受。", "has not said no to it"),
        ("es", "la gata pesa poco", "No aceptamos ese precio.", "has not said no to it"),
        ("ru", "красная машина", "Эта цена нам не подходит.", "has not said no to it"),
        ("ja", "赤い自転車です", "その金額はお受けできません。", "has not said no to it"),
        ("fr", "Non", "Nous n'acceptons pas ce prix.", ""),
        ("ko", "아니요", "그 금액은 받아들일 수 없습니다.", ""),
    ] {
        reset_refused_flags();
        let id = "unasked-refuse";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let mut s = opened();
        s.extend(short_turn("Hello, this is an AI assistant."));
        s.push(Step::Send(in_text("35 euro, OK?")));
        s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, json!({"action": "x", "currency": "EUR", "total": 35, "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false}))));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK."));
        s.push(Step::Await("clientContent", 2));
        s.push(Step::Pause(2_500));
        s.push(Step::Send(in_text("35 euro?")));
        s.extend(short_turn(reply));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await, "{lang}: asked");
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        assert!(wait_until(|| captions(&store, id).contains(reply)).await, "{lang}: said");
        if !told.is_empty() {
            wait_until(|| !notes_with(&fake, told).is_empty()).await;
        }
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (yes, neither) = (notes_with(&fake, "has said yes to it"), notes_with(&fake, "has not said no to it"));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("unasked_refuse", &fake, &r, force);
        assert_eq!((yes.len(), neither.len()), (usize::from(told.starts_with("has said")), usize::from(told.starts_with("has not"))), "{lang}");
        assert!(yes.iter().chain(&neither).all(|n| n["clientContent"]["turnComplete"] == true), "{lang}: now");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}
