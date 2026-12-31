// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the program has the AI say on an errand's call when several things come at once: a
//! price nobody can be asked about, a rule of the place's, the errand read back, the owner's
//! answer or the news that they were asked while somebody talks. One note at a time asks the
//! AI to speak, no turn is silent, and nothing is said twice.

use super::*;

const UNDECIDED: &str = "it is not decided yet, so nothing is to be booked";
const INSTEAD: &str = "is being asked now";

fn notes_with(fake: &Fake, words: &str) -> Vec<Value> {
    fake.of(0, "clientContent").into_iter().filter(|v| cc_text(v).contains(words)).collect()
}

/// The notes that ask the AI to speak at once.
fn at_once(fake: &Fake) -> usize {
    fake.of(0, "clientContent").iter().filter(|v| v["clientContent"]["turnComplete"] == true).count()
}

/// A clinic errand for tomorrow at three; `visit`: the program knows it for one.
fn visit_errand(id: &str, visit: bool, only_asks: bool) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>) {
    use crate::errands::universal::{Visit, VisitKind};
    let (root, store) = reach_errand(id, true);
    let task = "Call the clinic and book a family doctor for tomorrow at 3 pm.";
    let mut brief = crate::errands::universal::prepare(None, task, task, "Alex Lee", "0912345678", "");
    brief.only_asks = only_asks;
    brief.visit = visit.then(|| Visit { kind: VisitKind::Book, when: "tomorrow at 3 pm".into(), ..Default::default() });
    crate::errands::replay_set_brief(&store, id, brief);
    (root, store)
}

/// S1: the owner is not there, and the AI says yes to a deposit twice without calling its
/// function: neither is heard, the AI says that it is not decided, and nobody is asked.
#[tokio::test]
async fn replay_errand_together_a_yes_to_a_price_nobody_can_be_asked_about_is_not_heard() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, instead) in [
        ("zh", "您好，我是 AI 助理，想預約做指甲。", "可以喔，要先付五百元訂金。", "好的，沒問題。", "我先記下來，這部分還沒決定。"),
        ("en", "Hello, this is an AI assistant. I would like to book a table.", "Sure, that is a 20 dollar deposit.", "Yes, that is fine.", "I have noted that, it is not decided yet."),
        ("es", "Hola, soy un asistente de IA. Quisiera pedir flores.", "Son 45 euros por adelantado.", "Perfecto, de acuerdo.", "Lo anoto, todavía no está decidido."),
        ("ja", "AI アシスタントです。旅館の予約をお願いいたします。", "前金で5000円頂戴しております。", "はい、承知いたしました。", "まだ決まっておりませんので、控えておきます。"),
        ("ru", "Здравствуйте, это ИИ-ассистент. Я хочу записать машину.", "Предоплата 2000 рублей.", "Хорошо, мы согласны.", "Я записал, это ещё не решено."),
        ("vi", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt bàn.", "Bên em cần đặt cọc 200.000 đồng ạ.", "Dạ được ạ, đồng ý.", "Tôi ghi lại rồi, việc này chưa quyết định."),
    ] {
        reset_refused_flags();
        let id = "together-away";
        let (root, store) = clinic_errand(id, false, true, "Alex Lee", "0912345678");
        store.set_owner_reach(Arc::new(|| false));
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::AwaitText(UNDECIDED));
        s.extend(short_turn(instead));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let last = instead.split(['。', '.', ',', '，', '、']).rfind(|s| !s.trim().is_empty()).unwrap().trim();
        let from = tokio::time::Instant::now();
        // Reading the captions is the owner watching the call: not before it is over.
        while call.downlink.load(Ordering::Relaxed) < GATE_OPENING_BYTES * 2 && from.elapsed() < Duration::from_secs(6) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let (words, notes, asked_owner) = (captions(&store, id), notes_with(&fake, UNDECIDED), store.replay_questions(id));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("together_away", &fake, &r, force);
        assert!(!words.contains(reply), "{lang}: the yes is not heard: {words}");
        assert!(words.contains(last), "{lang}: the line is not left silent: {words}");
        assert!(notes.len() == 1 && notes[0]["clientContent"]["turnComplete"] == true, "{lang}: {notes:?}");
        assert!(asked_owner.is_empty(), "{lang}: {asked_owner:?}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// S1, with the owner still looking at another question: the price waits for no yes of the AI's.
#[tokio::test]
async fn replay_errand_together_a_price_beside_an_open_question_is_not_agreed_to() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, first, price, reply) in [
        ("ko", "안녕하세요, AI 비서입니다. 셔츠 수선을 부탁드립니다.", "어떤 색 실로 할까요?", "추가로 8000원이 듭니다.", "네, 좋습니다."),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte ein Rad reparieren lassen.", "Welche Farbe hat das Rad?", "Das kostet 80 Euro.", "Ja, einverstanden."),
    ] {
        reset_refused_flags();
        let id = "together-open";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
        s.extend(short_turn(opening));
        s.push(Step::Send(in_text(first)));
        s.push(Step::Send(ask_owner("q-1", first)));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn("OK."));
        s.push(Step::Pause(300));
        s.push(Step::Send(in_text(price)));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(out_text(reply)));
        s.push(Step::AwaitText("did not hear what you just began"));
        s.push(Step::Send(interrupted()));
        s.push(Step::Send(turn_complete()));
        s.extend(short_turn(reply));
        s.push(Step::AwaitText(UNDECIDED));
        s.extend(short_turn("Noted."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        let heard = wait_until(|| captions(&store, id).contains("Noted.")).await;
        let words = captions(&store, id);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("together_open", &fake, &r, force);
        assert!(heard && !words.contains(reply), "{lang}: {words}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// S2: booked just as asked, and they say what every place says about cancelling, or that no
/// deposit is needed: nobody is asked. A charge for it is for the owner.
#[tokio::test]
async fn replay_errand_together_a_rule_about_cancelling_is_not_asked_of_the_owner() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, theirs, reply, for_owner) in [
        ("zh", "您好，我是 AI 助理，想預約明天下午三點看家醫科。", "好，幫您約好了，要取消請提前一天打來喔。", "好的，謝謝您。", false),
        ("en", "Hello, this is an AI assistant. I would like a visit tomorrow at 3 pm.", "All set, you are booked. Please cancel at least a day in advance.", "Great, thank you.", false),
        ("en", "Hello, this is an AI assistant. I would like a visit tomorrow at 3 pm.", "You are booked. No deposit needed.", "Great, thank you.", false),
        ("ja", "AI アシスタントです。明日の午後3時に予約をお願いいたします。", "ご予約を承りました。キャンセルの際は前日までにご連絡ください。", "ありがとうございます。", false),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin morgen um 3 Uhr nachmittags.", "Der Termin steht. Falls Sie stornieren müssen, rufen Sie bitte vorher an.", "Vielen Dank.", false),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita mañana a las 3.", "Queda agendado. Si necesita cancelar, avise un día antes.", "Muchas gracias.", false),
        ("zh", "您好，我是 AI 助理，想預約明天下午三點看家醫科。", "約好了，當天取消要扣一半喔。", "好的，沒問題。", true),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita mañana a las 3.", "Queda agendado. Si cancela el mismo día se cobra la mitad.", "De acuerdo, gracias.", true),
        ("fr", "Bonjour, je suis un assistant IA. Je voudrais un rendez-vous demain à 3 h de l'après-midi.", "C'est noté. Une annulation est facturée 20 euros.", "D'accord, merci.", true),
    ] {
        reset_refused_flags();
        let id = "together-rule";
        let (root, store) = visit_errand(id, true, false);
        let mut s = clinic_steps(opening, theirs, reply, true);
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let last = reply.split(['。', '.', ',', '，', '、']).rfind(|s| !s.trim().is_empty()).unwrap().trim();
        let done = wait_until(|| if for_owner { store.replay_questions(id).len() == 1 } else { captions(&store, id).contains(last) }).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (words, asked_owner) = (captions(&store, id), store.replay_questions(id).len());
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("together_rule", &fake, &r, force);
        assert!(done, "{lang} {theirs}: {words}");
        assert_eq!((asked_owner, words.contains(last)), (usize::from(for_owner), !for_owner), "{lang} {theirs}: {words}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// S3: they read the errand back and the AI says that it is so: heard, and nobody is asked,
/// as the first answer and later. Another hour or day than the errand's is for the owner.
#[tokio::test]
async fn replay_errand_together_the_errand_read_back_is_for_the_ai_to_confirm() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, theirs, reply, for_owner) in [
        ("en", "Hello, this is an AI assistant. I would like to book a family doctor for tomorrow at 3 pm.", "So tomorrow at 3, correct?", "Yes, that's correct.", false),
        ("zh", "您好，我是 AI 助理，想預約明天下午三點的家醫科。", "所以是明天下午三點對嗎？", "對，沒錯，謝謝。", false),
        ("ja", "AI アシスタントです。明日の午後3時に内科の予約をお願いいたします。", "明日の午後3時でお間違いないでしょうか？", "はい、その通りです。", false),
        ("es", "Hola, soy un asistente de IA. Quisiera una cita para mañana a las 3.", "Entonces mañana a las 3, ¿correcto?", "Sí, correcto.", false),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte einen Termin morgen um 3 Uhr nachmittags.", "Also morgen um 3 Uhr nachmittags, richtig?", "Ja, genau richtig.", false),
        ("vi", "Xin chào, tôi là trợ lý AI. Tôi muốn đặt lịch khám ngày mai lúc 3 giờ chiều.", "Vậy là ngày mai lúc 3 giờ, đúng không?", "Dạ đúng rồi ạ.", false),
        ("en", "Hello, this is an AI assistant. I would like to book a family doctor for tomorrow at 3 pm.", "So tomorrow at 4, correct?", "Yes, that's correct.", true),
        ("zh", "您好，我是 AI 助理，想預約明天下午三點的家醫科。", "所以是後天下午三點對嗎？", "對，沒錯，謝謝。", true),
    ] {
        for first in [true, false] {
            if for_owner && !first {
                continue;
            }
            reset_refused_flags();
            let id = "together-back";
            let (root, store) = visit_errand(id, false, !first);
            let mut s = clinic_steps(opening, theirs, reply, first);
            s.push(Step::Pause(20_000));
            let fake = Fake::start(vec![s]).await;
            let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
            call.say(caller_turn(600));
            let last = reply.split(['。', '.', ',', '，', '、']).rfind(|s| !s.trim().is_empty()).unwrap().trim();
            let done = wait_until(|| if for_owner { store.replay_questions(id).len() == 1 } else { captions(&store, id).contains(last) }).await;
            tokio::time::sleep(Duration::from_millis(400)).await;
            let (words, asked_owner, put_right) = (captions(&store, id), store.replay_questions(id), notes_with(&fake, "You told the other side «").len());
            let (r, force) = call.hang_up().await;
            let _ = std::fs::remove_dir_all(&root);
            report("together_back", &fake, &r, force);
            assert!(done, "{lang} first={first} {theirs}: {words}");
            assert_eq!((asked_owner.len(), put_right), (usize::from(for_owner), 0), "{lang} first={first} {theirs}: {asked_owner:?}");
            assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
        }
    }
}

/// The owner answers in the moment the AI is told that they are being asked: it says that
/// first, and their answer comes in after it. Two notes at once cut each other off.
#[tokio::test]
async fn replay_errand_together_an_answer_waits_for_the_ai_to_say_that_it_asks() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, answer) in [
        ("zh", "您好，我是 AI 助理，想預約做指甲。", "要做單色還是款式？", "是單色，沒有指定美甲師。", "單色"),
        ("ru", "Здравствуйте, это ИИ-ассистент. Я хочу записать машину.", "Год какой и пробег?", "Две тысячи десятый, пробег небольшой.", "2015 год, 90 тысяч"),
        ("es", "Hola, soy un asistente de IA. Quisiera pedir flores.", "¿Qué tamaño quiere, grande o mediano?", "El mediano está bien, gracias.", "grande"),
    ] {
        reset_refused_flags();
        let id = "together-answer";
        let (root, store) = clinic_errand(id, true, true, "Alex Lee", "0912345678");
        let (go, signal) = tokio::sync::oneshot::channel();
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::AwaitText(INSTEAD));
        s.push(Step::AwaitSignal(signal));
        s.extend(short_turn("Asking now."));
        s.push(Step::AwaitText("The answer to the question you asked"));
        s.extend(short_turn("Told them."));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        assert!(wait_until(|| notes_with(&fake, INSTEAD).len() == 1).await, "{lang}: told that they are asked");
        let before = at_once(&fake);
        crate::errands::say(&store, id, answer, Some("q1")).unwrap();
        tokio::time::sleep(Duration::from_millis(700)).await;
        let meanwhile = at_once(&fake);
        let _ = go.send(());
        let told = wait_until(|| captions(&store, id).contains("Told them.")).await;
        let words = captions(&store, id);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("together_answer", &fake, &r, force);
        assert_eq!(meanwhile, before, "{lang}: one note at a time asks it to speak");
        assert!(told && words.matches("Asking now.").count() == 1 && words.matches("Told them.").count() == 1, "{lang}: {words}");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}

/// M3: the question reaches the owner while the AI answers a "hello?" of theirs: that goes
/// out whole, and the AI is only let know.
#[tokio::test]
async fn replay_errand_together_a_late_delivery_does_not_cut_the_ai_off() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (lang, opening, asked, reply, hello, answer) in [
        ("zh", "您好，我是 AI 助理，想預約做指甲。", "要做單色還是款式？", "是單色，沒有指定美甲師。", "喂？", "在的，請稍等。"),
        ("pl", "Dzień dobry, tu asystent AI. Chcę umówić strzyżenie psa.", "Jaki jest duży i czy gryzie?", "To mały pies, bardzo spokojny.", "Halo?", "Tak, jestem, chwileczkę."),
    ] {
        reset_refused_flags();
        let id = "together-late";
        let (root, store) = clinic_errand(id, false, true, "Alex Lee", "0912345678");
        let mut sent = gate_errand_notifications(&store);
        store.set_owner_reach(Arc::new(|| true));
        let (go, signal) = tokio::sync::oneshot::channel();
        let (rest, signal_rest) = tokio::sync::oneshot::channel();
        let mut s = clinic_steps(opening, asked, reply, true);
        s.push(Step::AwaitSignal(signal));
        s.push(Step::Send(in_text(hello)));
        s.push(Step::Send(model_audio(400)));
        s.push(Step::Send(out_text(answer)));
        s.push(Step::AwaitSignal(signal_rest));
        s.push(Step::Send(model_audio(200)));
        s.push(Step::Send(turn_complete()));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(Opts { lang_plan: clinic_lang(lang), ..errand_opts(&store, id) });
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) >= GATE_OPENING_BYTES).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let (_, allow) = tokio::time::timeout(WAIT, sent.recv()).await.unwrap().unwrap();
        let _ = go.send(());
        assert!(wait_until(|| captions(&store, id).contains(answer.split([',', '，']).next().unwrap())).await, "{lang}: it answers them");
        let before = at_once(&fake);
        allow.send(true).unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let during = fake.count(0, "clientContent");
        let _ = rest.send(());
        let known = wait_until(|| fake.count(0, "clientContent") > during).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        let after = at_once(&fake);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("together_late", &fake, &r, force);
        assert!(known, "{lang}: the AI knows that they are asked");
        assert_eq!(after, before, "{lang}: and is not made to speak over itself or again");
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
    }
}