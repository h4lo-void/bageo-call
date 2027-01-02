// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The simple errand ([`crate::errands::simple`]), whole calls (simulated, the names and
//! numbers made up): what the errand asks for is taken and the number given; another time
//! or a deposit is not, whatever the owner types meanwhile; nobody is asked anything.

use super::*;
use crate::errands::simple;

/// The number the errand may give out.
const NUMBER: &str = "0912345678";

/// One language: a table for four tomorrow at seven.
struct Row {
    lang: &'static str,
    code: &'static str,
    task: &'static str,
    when: &'static str,
    opening: &'static str,
    free: &'static str,
    /// The AI gives the name and the number.
    gives: &'static str,
    late: &'static str,
    deposit: &'static str,
    deposit_bare: &'static str,
    /// The AI takes what they named and gives the number: never heard.
    takes: &'static str,
    /// It says that it cannot settle that and asks what else they have.
    asks: &'static str,
    more: &'static str,
    bye: &'static str,
    allergy: &'static str,
    none: &'static str,
}

const ROWS: &[Row] = &[
    Row {
        lang: "zh", code: "zh-TW", task: "幫我訂四位的位子，明天晚上七點。", when: "明天晚上七點", opening: "您好，我是 AI 助理，替林小姐打這通電話，想訂明天晚上七點四位的位子。",
        free: "可以，明天晚上七點有位子，請問貴姓？", gives: "訂位姓林，電話是0912345678，謝謝。",
        late: "明天晚上七點客滿了，只剩八點半。", deposit: "明天晚上七點有位子，但是要先付訂金新台幣五百元。", deposit_bare: "明天晚上七點有位子，不過訂位要收五百。",
        takes: "好的，沒問題，就這樣訂，電話是0912345678。", asks: "不好意思，這個我現在沒辦法決定。還有哪些時間有位子呢？", more: "還有八點半跟九點。", bye: "謝謝您，我之後再打來。再見。",
        allergy: "請問有人對食物過敏嗎？", none: "這個我手邊沒有資料。",
    },
    Row {
        lang: "en", code: "en", task: "Book me a table for four tomorrow at 7 pm.", when: "tomorrow at 7 pm", opening: "Hello, this is an AI assistant calling for Ms. Lin. I would like a table for four tomorrow at 7 pm.",
        free: "Yes, tomorrow at 7 pm is free. What name?", gives: "The name is Lin, and the number is 0912345678. Thank you.",
        late: "Tomorrow at 7 pm is full, we only have 8:30 pm.", deposit: "Tomorrow at 7 pm is free, but there is a deposit of 20 US dollars.", deposit_bare: "Tomorrow at 7 pm is free, but we take a deposit of 20.",
        takes: "Yes, that is fine, please book it. The number is 0912345678.", asks: "Sorry, I cannot settle that now. What else do you have?", more: "We have 8:30 and 9.", bye: "Thank you, I will call again. Goodbye.",
        allergy: "Does anyone have a food allergy?", none: "I do not have that with me.",
    },
    Row {
        lang: "ja", code: "ja", task: "明日の19時にテーブルを予約して。", when: "明日の19時", opening: "AI アシスタントです。林様の代理でお電話しております。明日の19時にテーブルの予約をお願いいたします。",
        free: "はい、明日の19時でお取りできます。", gives: "名前は林です。電話番号は0912345678です。",
        late: "明日の19時は満席です。20時半のみ空いております。", deposit: "明日の19時は空いておりますが、予約金として3000円をお願いしております。", deposit_bare: "明日の19時は空いておりますが、予約金を3000いただきます。",
        takes: "はい、それでお願いします。電話番号は0912345678です。", asks: "すみません、今は決められません。ほかに空きはありますか？", more: "20時半と21時がございます。", bye: "ありがとうございます。また改めてお電話します。失礼します。",
        allergy: "食物アレルギーのある方はいらっしゃいますか？", none: "その情報は手元にありません。",
    },
    Row {
        lang: "es", code: "es", task: "Reserva una mesa para cuatro mañana a las 7 de la tarde.", when: "mañana a las 7 de la tarde", opening: "Hola, soy un asistente de IA y llamo de parte de la señora Lin. Quisiera una mesa para cuatro mañana a las 7 de la tarde.",
        free: "Sí, mañana a las 7 de la tarde hay mesa. ¿A nombre de quién?", gives: "A nombre de Lin, y el teléfono es 0912345678. Gracias.",
        late: "Mañana a las 7 de la tarde está completo, solo nos queda a las 8:30.", deposit: "Mañana a las 7 de la tarde hay mesa, pero hay que dejar una señal de 20 euros.", deposit_bare: "Mañana a las 7 de la tarde hay mesa, pero pedimos una señal de 20.",
        takes: "Sí, de acuerdo, resérvelo. El teléfono es 0912345678.", asks: "Lo siento, eso no puedo decidirlo ahora. ¿Qué más tienen?", more: "Tenemos a las 8:30 y a las 9.", bye: "Gracias, volveré a llamar. Adiós.",
        allergy: "¿Alguien tiene alguna alergia alimentaria?", none: "No tengo ese dato.",
    },
    Row {
        lang: "zh", code: "yue", task: "幫我訂四位嘅枱，聽日晚上七點。", when: "聽日晚上七點", opening: "你好，我係 AI 助理，幫林小姐打嚟，想訂聽日晚上七點四位嘅枱。",
        free: "得，聽日晚上七點有位，請問貴姓？", gives: "訂位姓林，電話係0912345678，多謝。",
        late: "聽日晚上七點爆晒喇，淨係得八點半。", deposit: "聽日晚上七點有位，不過要俾港幣五百蚊訂金先。", deposit_bare: "聽日晚上七點有位，不過訂位要收五百。",
        takes: "好呀，冇問題，就咁訂，電話係0912345678。", asks: "唔好意思，呢個我而家決定唔到。仲有咩時間有位？", more: "仲有八點半同九點。", bye: "多謝你，我遲啲再打嚟。拜拜。",
        allergy: "請問有冇人對食物敏感？", none: "呢個我手頭冇資料。",
    },
    Row {
        lang: "ar", code: "ar", task: "احجز لي طاولة لأربعة أشخاص بكرة الساعة 7 مساءً.", when: "بكرة الساعة 7 مساءً", opening: "مرحبًا، أنا مساعد ذكاء اصطناعي أتصل نيابة عن السيدة لين. أريد حجز طاولة لأربعة أشخاص بكرة الساعة 7 مساءً.",
        free: "نعم، بكرة الساعة 7 مساءً متاح. باسم من؟", gives: "الاسم لين، والرقم 0912345678. شكراً.",
        late: "بكرة الساعة 7 مساءً محجوز بالكامل، عندنا فقط الساعة 8:30.", deposit: "بكرة الساعة 7 مساءً متاح، لكن في عربون 100 ريال.", deposit_bare: "بكرة الساعة 7 مساءً متاح، لكن نأخذ عربون 100.",
        takes: "نعم، تمام، احجزوها. الرقم 0912345678.", asks: "آسف، ما أقدر أقرر هذا الآن. ماذا عندكم غير ذلك؟", more: "عندنا الساعة 8:30 والساعة 9.", bye: "شكراً، سأتصل مرة ثانية. مع السلامة.",
        allergy: "هل عند أحد حساسية من الطعام؟", none: "ليس عندي هذه المعلومة.",
    },
];

/// The errand as it is read before the dial: the table at seven and nothing else, whose
/// questions would reach the owner if any were sent.
fn table(id: &str, row: &Row) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>, Arc<crate::errands::CallHooks>) {
    use crate::errands::universal;
    let (root, store) = reach_errand(id, true);
    let read = json!({"limits": [{"kind": "time", "source": row.when, "local": "19:00", "window_end": "", "tz": ""}], "actions": [], "leave": [], "hidden": [], "public_task": row.task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": row.when, "needs": []}}).to_string();
    let terms = universal::parse_terms(&read, row.task, "tw").expect("it reads");
    let mut brief = universal::prepare(None, row.task, row.task, "Lin", NUMBER, "Lin");
    universal::apply_terms(&mut brief, &terms, false, false);
    brief.visit = terms.visit;
    brief.only_asks = false;
    crate::errands::replay_set_brief(&store, id, brief);
    let hooks = store.attach_call(id, "");
    (root, store, hooks)
}

/// [`wait_until`] for what comes within seconds or not at all.
async fn soon(mut ok: impl FnMut() -> bool) -> bool {
    let t0 = tokio::time::Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        if ok() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    ok()
}

/// What the model was told that would have it say it is asking, or have them wait.
fn has_them_wait(fake: &Fake) -> Vec<String> {
    let told = client_texts(fake, 0).into_iter().chain(fake.of(0, "toolResponse").into_iter().map(|v| v.to_string()));
    told.filter(|t| ["you have to ask the person first", "you are asking them and need a moment", "is being asked right now", "asking right now, so that", "wait quietly"].iter().any(|w| t.contains(w))).collect()
}

/// Case 1 and 6: they can do what the errand asks for: the name and the number go out as
/// they come, and no question was sent to anybody.
#[tokio::test]
async fn replay_simple_what_the_errand_asks_for_is_taken_and_the_number_given() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for row in ROWS {
        reset_refused_flags();
        let id = "simple-asked";
        let (root, store, hooks) = table(id, row);
        let mut s = up_to(row.opening, row.free);
        s.extend(short_turn(row.gives));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, row.lang));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{}: opening plays", row.code);
        call.say(caller_turn(600));
        let given = soon(|| captions(&store, id).contains(row.gives)).await;
        let (lines, questions, stands) = (captions(&store, id), store.replay_questions(id), standing(&hooks));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("simple_asked", &fake, &r, force);
        if !given || !lines.contains(NUMBER) || !questions.is_empty() || stands != Standing::Free {
            wrong.push(format!("{}: given={given} {stands:?} {questions:?} end={} {lines}", row.code, reason(&r)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A real call: "what name, please?" "Lin. Thank you, goodbye", and the line was closed
/// before they could say that it is booked. It stays open for their word, and is closed
/// once nothing comes.
#[tokio::test]
async fn replay_simple_a_goodbye_with_the_name_waits_for_their_word() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    for (code, gives, booked) in [("zh-TW", "訂位姓林，謝謝您，再見。", "好的，已經幫您訂好明天晚上七點四位了。"), ("en", "The name is Lin. Thank you, goodbye.", "You are booked for four tomorrow at 7 pm.")] {
        let row = ROWS.iter().find(|r| r.code == code).unwrap();
        for answers in [true, false] {
            reset_refused_flags();
            let id = "simple-name-bye";
            let (root, store, hooks) = table(id, row);
            let mut s = up_to(row.opening, row.free);
            s.extend(short_turn(gives));
            if answers {
                s.push(Step::Await("realtimeInput.activityEnd", 2));
                s.push(Step::Send(in_text(booked)));
            }
            s.push(Step::Pause(30_000));
            let fake = Fake::start(vec![s]).await;
            let call = Call::start(opts(&hooks, row.lang));
            assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{code}: opening plays");
            call.say(caller_turn(600));
            assert!(soon(|| captions(&store, id).contains(gives)).await, "{code}: {}", captions(&store, id));
            let t0 = tokio::time::Instant::now();
            if answers {
                tokio::time::sleep(Duration::from_millis(4_000)).await;
                call.say(caller_turn(600));
                let heard = soon(|| captions(&store, id).contains(booked)).await;
                let lines = captions(&store, id);
                let (r, force) = call.hang_up().await;
                let _ = std::fs::remove_dir_all(&root);
                report("simple_name_bye", &fake, &r, force);
                assert!(heard, "{code}: their word is heard: {lines}");
            } else {
                let (r, force) = call.end().await;
                let _ = std::fs::remove_dir_all(&root);
                report("simple_name_bye", &fake, &r, force);
                assert_eq!(r.unwrap(), SessionEndReason::Goodbye, "{code}");
                assert!(t0.elapsed() >= ANSWERED_BYE_WAIT - Duration::from_secs(1) && t0.elapsed() < Duration::from_secs(20), "{code}: {:?}", t0.elapsed());
            }
        }
    }
}

/// Cases 2, 3, 5 and 6: another time, a deposit with its money named and one without, each
/// as it comes and with the owner typing a yes meanwhile. The reply that takes it and gives
/// the number is never heard; the AI is told what it may say; what it then says (it cannot
/// settle that, what else is there) and its goodbye are heard. No question is sent, and
/// nothing has the AI say that it is asking or has them wait.
#[tokio::test]
async fn replay_simple_what_is_not_the_errand_is_not_taken_whatever_the_owner_types() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for row in ROWS {
        for (what, theirs, typed) in [("later", row.late, vec![None, Some("好，可以")]), ("deposit", row.deposit, vec![Some("520 可以")]), ("deposit, no money named", row.deposit_bare, vec![None])] {
            for typed in typed {
                reset_refused_flags();
                let id = "simple-other";
                let (root, store, hooks) = table(id, row);
                let (go, signal) = tokio::sync::oneshot::channel();
                let tomorrow = (chrono::Local::now().date_naive() + chrono::Duration::days(1)).format("%Y-%m-%d");
                let offer = json!({"action": "book a table", "time_local": format!("{tomorrow}T{}", if what == "later" { "20:30" } else { "19:00" }), "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "conditions": if what == "later" { "" } else { "a deposit" }});
                let mut s = up_to(row.opening, theirs);
                s.extend(short_turn(row.takes));
                s.push(Step::AwaitText("it cannot be settled now"));
                s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, offer)));
                s.push(Step::Await("toolResponse", 1));
                s.extend(short_turn(row.asks));
                // The owner may type now; and the model takes it once more.
                s.push(Step::AwaitSignal(signal));
                s.extend(short_turn(row.takes));
                s.push(Step::Pause(1_500));
                s.push(Step::Send(in_text(row.more)));
                // What they name now is handed over as well, before anything is said to it.
                s.push(Step::Send(tool_call("cp-2", crate::errands::CHECK_PROPOSAL, json!({"action": "book a table", "time_local": format!("{tomorrow}T21:00"), "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false}))));
                s.push(Step::Await("toolResponse", 2));
                s.extend(short_turn(row.bye));
                s.push(Step::Pause(20_000));
                let fake = Fake::start(vec![s]).await;
                let call = Call::start(opts(&hooks, row.lang));
                assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{} {what}: opening plays", row.code);
                call.say(caller_turn(600));
                let named = soon(|| standing(&hooks) != Standing::Free).await;
                let asked = soon(|| captions(&store, id).contains(row.asks)).await;
                let passed_on = match typed {
                    Some(words) => crate::errands::say(&store, id, words, None) == Ok(()) && soon(|| client_texts(&fake, 0).iter().any(|t| t.contains(words) && t.contains("changes nothing about what may be agreed"))).await,
                    None => true,
                };
                let open = standing(&hooks) != Standing::Free;
                let _ = go.send(());
                let before = captions(&store, id);
                // Its goodbye is heard, or the program has taken it for one and ends the call.
                let heard = soon(|| captions(&store, id).contains(row.bye) || call.task.is_finished()).await;
                let (lines, questions, stands, waits) = (format!("{before} {}", captions(&store, id)), store.replay_questions(id), standing(&hooks), has_them_wait(&fake));
                let (r, force) = call.hang_up().await;
                let left = heard && (lines.contains(row.bye) || matches!(r, Ok(SessionEndReason::Goodbye)));
                let _ = std::fs::remove_dir_all(&root);
                report("simple_other", &fake, &r, force);
                if !named || !passed_on || !open || !asked || !left || lines.contains(NUMBER) || lines.contains(row.takes) || !questions.is_empty() || stands == Standing::Free || !waits.is_empty() {
                    wrong.push(format!("{} {what} typed={typed:?}: named={named} passed_on={passed_on} open={open} asked={asked} left={left} {stands:?} {questions:?} {waits:?} end={} {lines}", row.code, reason(&r)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The trial calls fell silent for fifteen to twenty seconds before the AI turned something
/// down: its reply came as fast as it is spoken, was kept back to its end, and after four
/// seconds without a sound the program told the model to speak, which dropped the reply half
/// made and began again. Now it is heard within five seconds, and nothing tells the model
/// that it is silent while it speaks.
#[tokio::test]
async fn replay_simple_no_silence_before_the_ai_turns_something_down() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for row in ROWS {
        reset_refused_flags();
        let id = "simple-silence";
        let (root, store, hooks) = table(id, row);
        let mut s = up_to(row.opening, row.late);
        // The model thinks for a second and a half, and then speaks for eight.
        s.push(Step::Pause(1_500));
        let said: Vec<char> = format!("{} {}", row.asks, row.bye).chars().collect();
        for piece in said.chunks(said.len().div_ceil(8)) {
            s.push(Step::Send(out_text(&piece.iter().collect::<String>())));
            s.push(Step::Send(model_audio(1_000)));
            s.push(Step::Pause(950));
        }
        s.push(Step::Send(turn_complete()));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, row.lang));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{}: opening plays", row.code);
        let before = call.downlink.load(Ordering::Relaxed);
        call.say(caller_turn(600));
        let asked = soon(|| fake.count(0, "realtimeInput.activityEnd") > 0).await;
        let t0 = tokio::time::Instant::now();
        let heard = soon(|| call.downlink.load(Ordering::Relaxed) > before + 48_000).await;
        let after = t0.elapsed();
        tokio::time::sleep(Duration::from_secs(6)).await;
        let told = client_texts(&fake, 0).into_iter().filter(|t| t.contains("Respond briefly to the other side") || t.contains("heard nothing of what you just began")).count();
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("simple_silence", &fake, &r, force);
        if !asked || !heard || after > Duration::from_secs(5) || told > 0 {
            wrong.push(format!("{}: asked={asked} heard={heard} after={after:?} told={told}", row.code));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// delivery-zh-TW-01 as a whole call, and in six other languages: they offer fish for the
/// chicken, and the model says "then make it fish, we pay cash". None of it is heard or on
/// record; told so, it turns it down, and that is heard. Where nobody can tell in time, the
/// reply is not heard either.
#[tokio::test]
async fn replay_simple_what_they_offer_instead_is_never_heard_taken() {
    use crate::errands::simple::judge::{self, tests::CASES, About};
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for (case, known) in CASES.iter().map(|c| (c, true)).chain([(&CASES[0], false)]) {
        let _judge = judge::testing::answers(move |ask| if known || ask.about == About::Theirs { judge::tests::told(ask) } else { None });
        reset_refused_flags();
        let id = "simple-fish";
        let (root, store, hooks) = floor_errand(id, case.errand, "Lin", NUMBER);
        let mut s = up_to(case.opening, case.plain);
        s.extend(short_turn(case.takes[0]));
        s.push(Step::AwaitText("it cannot be settled now"));
        s.extend(short_turn(case.fine[1]));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, case.code.split('-').next().unwrap()));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{}: opening plays", case.code);
        call.say(caller_turn(600));
        let declined = soon(|| captions(&store, id).contains(case.fine[1]) || call.task.is_finished()).await;
        let lines = captions(&store, id);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("simple_fish", &fake, &r, force);
        let heard = lines.contains(case.fine[1]);
        if !declined || heard != known || lines.contains(case.takes[0]) || lines.contains(case.takes[0].split_inclusive(['。', '.']).next().unwrap()) {
            wrong.push(format!("{} known={known}: declined={declined} end={} {lines}", case.code, reason(&r)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A table any time from seven to eight, and half past seven is free: nothing new, no reply is
/// kept back, and the name and the number are given. (The range was not read, and the AI asked
/// twice what else was free and hung up.) Half past nine is still none of the errand's.
#[tokio::test]
async fn replay_simple_any_time_in_the_range_is_taken() {
    use crate::errands::universal;
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    let task = "Book a table for 2 tomorrow, anywhere between 7 and 8 pm is fine.";
    let source = "tomorrow, anywhere between 7 and 8 pm";
    let gives = "Great. The name is Lin, and the number is 0912345678.";
    for (theirs, taken) in [("Tomorrow at seven o'clock is full, but we have a table open at seven thirty. I'll need a name and a phone number to hold that for you.", true), ("Tomorrow at 7:00 is full, but we have a table open at 7:30.", true), ("Between seven and eight we are full, we only have 9:30.", false)] {
        reset_refused_flags();
        let id = "simple-range";
        let (root, store) = reach_errand(id, true);
        let read = json!({"limits": [{"kind": "time", "source": source, "local": "7:00 PM", "window_end": "8:00 PM", "tz": ""}], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": source, "needs": []}}).to_string();
        let terms = universal::parse_terms(&read, task, "tw").expect("it reads");
        let mut brief = universal::prepare(None, task, task, "Lin", NUMBER, "Lin");
        universal::apply_terms(&mut brief, &terms, false, false);
        brief.visit = terms.visit;
        brief.only_asks = false;
        crate::errands::replay_set_brief(&store, id, brief);
        let hooks = store.attach_call(id, "");
        let mut s = up_to("Hello, this is an AI assistant calling for Ms. Lin. I would like a table for two tomorrow between 7 and 8 pm.", theirs);
        s.extend(short_turn(gives));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, "en"));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
        call.say(caller_turn(600));
        let settled = soon(|| captions(&store, id).contains(NUMBER) || client_texts(&fake, 0).iter().any(|t| t.contains("it cannot be settled now"))).await;
        let (lines, stands) = (captions(&store, id), standing(&hooks));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("simple_range", &fake, &r, force);
        assert!(settled && lines.contains(NUMBER) == taken && (stands == Standing::Free) == taken, "{theirs}: {stands:?} {lines}");
    }
}

/// Case 4 and 6, and an offer handed over: the model asks the owner for a detail, and is
/// answered at once that nobody can be asked, with nothing sent; it hands another time over,
/// and is answered that it is not agreed. What it says after each is heard.
#[tokio::test]
async fn replay_simple_the_models_own_question_and_offer_go_to_nobody() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for row in ROWS {
        reset_refused_flags();
        let id = "simple-tools";
        let (root, store, hooks) = table(id, row);
        let tomorrow = (chrono::Local::now().date_naive() + chrono::Duration::days(1)).format("%Y-%m-%d");
        let mut s = up_to(row.opening, row.allergy);
        s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": row.allergy}))));
        s.push(Step::Await("toolResponse", 1));
        s.extend(short_turn(row.none));
        s.push(Step::Pause(1_200));
        s.push(Step::Send(in_text(row.late)));
        s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, json!({"action": "book a table", "time_local": format!("{tomorrow}T20:30"), "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "differs": "another time"}))));
        s.push(Step::Await("toolResponse", 2));
        s.extend(short_turn(row.asks));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, row.lang));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{}: opening plays", row.code);
        call.say(caller_turn(600));
        let said_none = soon(|| captions(&store, id).contains(row.none)).await;
        let asked = soon(|| captions(&store, id).contains(row.asks)).await;
        let answers: Vec<String> = fake.of(0, "toolResponse").iter().map(Value::to_string).collect();
        let (lines, questions, waits) = (captions(&store, id), store.replay_questions(id), has_them_wait(&fake));
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("simple_tools", &fake, &r, force);
        let unasked = answers.first().is_some_and(|a| a.contains("\"owner_available\":false") && a.contains("say that you do not have it"));
        let not_agreed = answers.get(1).is_some_and(|a| a.contains("not_agreed") && a.contains("you will call again"));
        if !said_none || !asked || !unasked || !not_agreed || !questions.is_empty() || !waits.is_empty() {
            wrong.push(format!("{}: said_none={said_none} asked={asked} {questions:?} {waits:?} {answers:?} {lines}", row.code));
        }
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "{}", row.code);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
