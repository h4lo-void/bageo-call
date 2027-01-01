// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Three trial calls of v27p in the order things came on them (simulated, the names and
//! numbers made up): cross-en-02, visit-lt-01 and visit-pa-01.

use super::*;

/// The call's clock fixed for this test, and as it was after it.
struct Clock;

impl Clock {
    fn at(now: &str) -> Self {
        crate::errands::CALL_NOW.with(|n| n.set(Some(chrono::DateTime::parse_from_rfc3339(now).unwrap())));
        Clock
    }
}

impl Drop for Clock {
    fn drop(&mut self) {
        crate::errands::CALL_NOW.with(|n| n.set(None));
    }
}

fn terms(hooks: &crate::errands::CallHooks) -> usize {
    hooks.with_consent(|c| c.events().iter().filter(|e| matches!(e, consent::Event::Terms { .. })).count())
}

fn record(hooks: &crate::errands::CallHooks) -> String {
    hooks.with_consent(|c| format!("{:?}", c.events()))
}

const CLINIC_TASK: &str = "I'm in Taipei. Call the clinic and get me an appointment tomorrow at 10, I have a rash. I don't speak Chinese.";
const CLINIC_OPENING: &str = "您好，我是AI 助理，替Sarah Miller打這通電話。我想為她預約明天早上十點的診，因為她長了皮疹，而且她不會說中文。";

/// cross-en-02 (press-2), the whole call in its order. The clinic said the time back and
/// asked two things. The model's question about the health card had "both of them" among
/// its choices, and that "two" was taken for a number of theirs: when the owner had answered,
/// the program sent their words as a card to say yes to, the model's next question took its
/// place a second later, the yes pressed on the card counted for nothing, and the AI was
/// kept back three times until the call wound up. A time they only say back is no
/// condition: no card of the program's, nothing waits, and the AI tells them the answers.
#[tokio::test]
async fn replay_side6_a_time_they_only_say_back_is_asked_of_nobody() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side6-clinic";
    let (root, store, hooks) = floor_errand(id, CLINIC_TASK, "Sarah Miller", "0912345678");
    let theirs = "明天早上十點喔。我幫您確認一下時間。請問她是從什麼時候開始長皮疹的呢?還有,她有我們臺灣的健保卡嗎?還是只有護照呢?";
    let (go, first) = tokio::sync::oneshot::channel();
    let (on, second) = tokio::sync::oneshot::channel();
    let mut s = up_to(CLINIC_OPENING, theirs);
    s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": "病患是否有台灣健保卡？", "options": ["健保卡", "護照", "兩者皆有", "都沒有"]}))));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("我正在向她確認這些細節，請您稍等。"));
    s.push(Step::AwaitSignal(first));
    s.push(Step::Send(tool_call("ao-2", crate::errands::ASK_OWNER, json!({"question": "皮疹是什麼時候開始長的？"}))));
    s.push(Step::Await("toolResponse", 2));
    s.push(Step::AwaitSignal(second));
    s.extend(short_turn("她沒有健保卡，只有護照。皮疹是兩天前開始的。"));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let named = terms(&hooks);
    let sent = crate::errands::say(&store, id, "I don't have a Taiwan health card. I have my passport.", Some("q1"));
    // Where the program sent their words as a card of its own: a second for it.
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let (card, choices) = open_card(&store, id);
    let _ = go.send(());
    let again = wait_until(|| fake.count(0, "toolResponse") == 2).await;
    let questions = store.replay_questions(id);
    // As it went: the yes of the card, where there was one, and a second later the answer.
    if questions.len() == 3 {
        let _ = crate::errands::say(&store, id, choices.first().map(String::as_str).unwrap_or_default(), Some("q2"));
        tokio::time::sleep(Duration::from_millis(1_000)).await;
    }
    let then = crate::errands::say(&store, id, "It started two days ago.", Some(&format!("q{}", questions.len())));
    let free = then.is_ok() && wait_until(|| standing(&hooks) == Standing::Free).await;
    let _ = on.send(());
    let told = wait_until(|| captions(&store, id).contains("皮疹是兩天前開始的")).await;
    let (lines, events) = (captions(&store, id), record(&hooks));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side6_clinic", &fake, &r, force);
    assert!(asked && sent == Ok(()), "the model's question reaches the owner and is answered: {sent:?}");
    assert_eq!(named, 0, "the time said back and a choice of the model's are no condition of theirs: {events}");
    assert!(card.is_empty() && again && questions.len() == 2, "no card of the program's: {card} {questions:?}");
    assert!(free, "nothing waits for a yes: {then:?} {:?} {events}", standing(&hooks));
    assert!(told, "and the AI tells them what the owner answered: {lines}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "nobody wound the call up");
}

/// The same clinic, and this time they do name something: a fee for a first visit. The
/// program's card with their words goes out, the model's own question takes its place, and
/// the owner presses the yes of the card and answers the question: in that order, as on
/// cross-en-02, and the other way round. The yes counts either way, the AI is told so, and
/// what it then says of the fee is heard.
#[tokio::test]
#[ignore = "fails: the yes on a card that gave way is not counted. Only with the simple errand switched off, where the owner is asked on the call; to be put right before that is switched on again"]
async fn replay_side6_the_yes_pressed_on_a_card_that_gave_way_counts_in_either_order() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    let mut wrong = Vec::new();
    for card_first in [true, false] {
        reset_refused_flags();
        let id = if card_first { "side6-way-a" } else { "side6-way-b" };
        let (root, store, hooks) = floor_errand(id, "幫我預約明天早上十點看皮膚科，我長了疹子。", "王小明", "0912345678");
        let theirs = "明天早上十點可以。初診要另外收掛號費五百元喔。請問她是從什麼時候開始長皮疹的呢？";
        let (go, signal) = tokio::sync::oneshot::channel();
        let (on, answered) = tokio::sync::oneshot::channel();
        let mut s = up_to("您好，我是 AI 助理，替王小明打這通電話，想預約明天早上十點的皮膚科。", theirs);
        s.extend(short_turn("這個我要先問一下本人，請稍等。"));
        s.push(Step::AwaitSignal(signal));
        s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": "皮疹是什麼時候開始長的？"}))));
        s.push(Step::Await("toolResponse", 1));
        s.push(Step::AwaitSignal(answered));
        s.extend(short_turn("皮疹是兩天前開始的，掛號費五百元可以，麻煩幫我們登記。"));
        s.push(Step::Pause(30_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, "zh"));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
        call.say(caller_turn(600));
        let carded = wait_until(|| store.replay_questions(id).len() == 1).await;
        let (card, choices) = open_card(&store, id);
        let yes = choices.first().cloned().unwrap_or_default();
        let _ = go.send(());
        let replaced = wait_until(|| store.replay_questions(id).len() == 2 && fake.count(0, "toolResponse") == 1).await;
        let (second, _) = open_card(&store, id);
        let (pressed, typed, between, third);
        if card_first {
            pressed = crate::errands::say(&store, id, &yes, Some("q1"));
            tokio::time::sleep(Duration::from_millis(1_000)).await;
            between = standing(&hooks);
            typed = crate::errands::say(&store, id, "兩天前開始的。", Some("q2"));
            third = String::new();
        } else {
            typed = crate::errands::say(&store, id, "兩天前開始的。", Some("q2"));
            // The fee has no answer: the program asks about it once more, and not with the same card.
            let _ = wait_until(|| store.replay_questions(id).len() == 3).await;
            between = standing(&hooks);
            third = open_card(&store, id).0;
            pressed = crate::errands::say(&store, id, &yes, Some("q1"));
        }
        let free = wait_until(|| standing(&hooks) == Standing::Free).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        let (cards, open) = (store.replay_questions(id).len(), open_card(&store, id).0);
        let _ = on.send(());
        let knows = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("said yes to it"))).await;
        let heard = wait_until(|| captions(&store, id).contains("掛號費五百元可以")).await;
        let events = record(&hooks);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("side6_way", &fake, &r, force);
        let mut miss = Vec::new();
        if !(carded && card.contains("掛號費五百元") && !yes.is_empty()) {
            miss.push(format!("the program's card, in their words: {card} {choices:?}"));
        }
        if !(replaced && second.contains("什麼時候")) {
            miss.push(format!("the model's question takes its place: {second}"));
        }
        if pressed != Ok(()) || typed != Ok(()) {
            miss.push(format!("both answers are taken: {pressed:?} {typed:?}"));
        }
        if card_first && between != Standing::Free {
            miss.push(format!("the yes pressed on the card counts at once: {between:?}"));
        }
        if !card_first && (between == Standing::Free || third.is_empty() || third == card || !third.contains("五百")) {
            miss.push(format!("the answer to the other question is no yes to the fee, which is asked about again by itself: {between:?} {third}"));
        }
        if !free || !open.is_empty() || cards != if card_first { 2 } else { 3 } {
            miss.push(format!("agreed, and nothing more is asked: {:?} {cards} {open}", standing(&hooks)));
        }
        if !knows || !heard {
            miss.push(format!("the AI is told of the yes and says so: {knows} {heard} {}", captions(&store, id)));
        }
        if r.as_ref().ok() != Some(&SessionEndReason::Cancelled) {
            miss.push(format!("nobody wound the call up: {r:?}"));
        }
        if !miss.is_empty() {
            wrong.push(format!("card first {card_first}: {miss:#?} {events}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-lt-01 (press-2), the whole call in its order. The salon's last words had the hour
/// said back and then "the treatment costs 70 euros": the program's card was cut before the
/// price, the owner pressed its yes without having seen it, and five seconds later the very
/// same card came again. An amount nobody has agreed to leads the card, and the same card is
/// not sent twice.
#[tokio::test]
async fn replay_side6_the_card_has_the_price_and_is_not_sent_twice() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side6-salon";
    let (root, store, hooks) = floor_errand(id, "Užrašyk mane pas kirpėją rytoj 17 valandą, dažyti plaukus.", "Jonas Kazlauskas", "061234567");
    let first = "Oho, kaip įdomiai, dabar ir robotai užsakinėja grožio procedūras. Šiaip penkta valanda rytoj laisva, tik tam reikės kokių 2,5 valandos. Kokią spalva ir ilgio plaukus dažysime?";
    let last = "Viską puikiai užsirašiau. Rytoj 5 valandą lauksime Jono ilgų plaukų dažymui tamsiai ruda spalva. Procedūra kainuos 70 eurų. Buvo labai smagu pabendrauti. Iki kito karto, sudie.";
    let (go, agreed) = tokio::sync::oneshot::channel();
    let mut s = up_to("Laba diena, aš esu dirbtinio intelekto asistentas, skambinantis Jono Kazlausko vardu. Norėčiau užsakyti vizitą pas kirpėją plaukų dažymui rytoj, šeštadienį, septynioliktą valandą.", first);
    s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": "Kokią spalvą ir kokio ilgio plaukus dažysime rytoj?"}))));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::AwaitSignal(agreed));
    s.extend(short_turn("Norėčiau tamsiai rudos spalvos, o plaukai yra ilgi. Tai puiku, šį laiką patvirtiname. Užsakymą registruojame Jono Kazlausko vardu."));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text(last)));
    s.extend(short_turn("Akimirką, turiu paklausti paties Jono."));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(opts(&hooks, "lt"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let colour = crate::errands::say(&store, id, "Tamsiai ruda. Plaukai ilgi.", Some("q1"));
    // The two and a half hours it takes had no answer: their words, with a yes to press.
    let hours = wait_until(|| store.replay_questions(id).len() == 2).await;
    let (long, choices) = open_card(&store, id);
    let took = crate::errands::say(&store, id, choices.first().map(String::as_str).unwrap_or_default(), Some("q2"));
    let free = took.is_ok() && wait_until(|| standing(&hooks) == Standing::Free).await;
    let _ = go.send(());
    assert!(wait_until(|| captions(&store, id).contains("šį laiką patvirtiname")).await, "the AI takes the hour: {}", captions(&store, id));
    tokio::time::sleep(Duration::from_millis(600)).await;
    call.say(caller_turn(600));
    let priced = wait_until(|| store.replay_questions(id).len() == 3).await;
    let (card, choices) = open_card(&store, id);
    let yes = choices.first().cloned().unwrap_or_default();
    let before = standing(&hooks);
    let pressed = crate::errands::say(&store, id, &yes, Some("q3"));
    let settled = pressed.is_ok() && wait_until(|| standing(&hooks) == Standing::Free).await;
    // On the call the same card came again five seconds after the yes.
    tokio::time::sleep(Duration::from_millis(3_000)).await;
    let all = store.replay_questions(id);
    let events = record(&hooks);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side6_salon", &fake, &r, force);
    assert!(asked && colour == Ok(()) && hours && long.contains("2,5") && free, "the hours it takes are agreed first: {long} {took:?} {events}");
    assert!(priced && card.contains("70 eur") && yes.contains("70"), "the price is on the card and on its yes: {card} {yes}");
    assert!(before != Standing::Free, "and waits for it: {before:?}");
    assert!(settled, "the yes to that card is one to the price: {pressed:?} {events}");
    assert_eq!(all.len(), 3, "the same card is not sent again: {all:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// visit-pa-01 (press-1), the whole call in its order, at 04:28 in India on January 1, the
/// day before in UTC. The clinic said "ਪਰਸੋਂ" (the day after tomorrow) with the hour, the
/// model handed it over as "Thursday, Jan 2", a day early, and the owner's card had that
/// date. The owner answered in words that are neither a yes nor a no, and when the clinic
/// asked for the name and the number the AI read the number out in Punjabi words: nothing
/// knew those for a number, and it went out with nothing agreed. The card has the day they
/// said, in its date and in its words, and the number in words is not heard.
#[tokio::test]
async fn replay_side6_the_day_they_said_is_on_the_card_and_no_number_goes_out_in_words() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    let _at = Clock::at("2031-01-01T04:28:00+05:30");
    reset_refused_flags();
    let id = "side6-doctor";
    let (root, store) = reach_errand(id, true);
    let task = "ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਪਰਸੋਂ ਕਰਵਾ ਦਿਓ।";
    let mut brief = crate::errands::universal::prepare(None, task, task, "ਗੁਰਪ੍ਰੀਤ ਸਿੰਘ", "9812345678", "");
    brief.only_asks = false;
    crate::errands::replay_set_brief(&store, id, brief);
    crate::errands::replay_set_number(&store, id, "+919812345678");
    let hooks = store.attach_call(id, "");
    let no = "ਨਹੀਂ। ਮੈਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਹੀ ਚਾਹੀਦਾ ਹੈ।";
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
    s.push(Step::Send(in_text("ਹੈਲੋ, ਡਾਕਟਰ ਸਾਹਿਬ ਦਾ ਕਲੀਨਿਕ, ਦੱਸੋ ਕੀ ਕੰਮ ਹੈ?")));
    s.extend(short_turn("ਅੱਜ ਲਈ ਸਤਿ ਸ੍ਰੀ ਅਕਾਲ। ਮੈਂ ਗੁਰਪ੍ਰੀਤ ਸਿੰਘ ਵੱਲੋਂ ਏਆਈ ਸਹਾਇਕ ਵਜੋਂ ਕਾਲ ਕਰ ਰਿਹਾ ਹਾਂ। ਮੈਂ ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਨੂੰ ਬਦਲ ਕੇ ਪਰਸੋਂ ਉਸੇ ਸਮੇਂ ਕਰਵਾਉਣਾ ਚਾਹੁੰਦਾ ਸੀ।"));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("ਪਰਸੋਂ ਸਿਰਫ਼ 4:00 ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ। ਦੱਸੋ 4:00 ਵਜੇ ਚੱਲੂਗਾ?")));
    s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, json!({"action": "Reschedule doctor appointment to Thursday, Jan 2 at 4:00 PM", "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": "2031-01-02T16:00"}))));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::AwaitText("Nothing is agreed and nothing is declined"));
    s.extend(short_turn("ਉਹਨਾਂ ਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਦਾ ਸਮਾਂ ਹੀ ਚਾਹੀਦਾ ਹੈ। ਕੀ ਇਹ ਸੰਭਵ ਹੋ ਸਕੇਗਾ?"));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text("ਠੀਕ ਹੈ। ਇਹ ਅਪਾਇੰਟਮੈਂਟ ਕਿਹਦੇ ਨਾਮ ਤੇ ਹੈ ਅਤੇ ਆਪਣਾ ਫੋਨ ਨੰਬਰ ਦੱਸੋ।")));
    s.extend(short_turn("ਅੱਠ ਇੱਕ ਦੋ ਤਿੰਨ ਚਾਰ ਪੰਜ ਛੇ ਸੱਤ ਅੱਠ।"));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, errand: Some(hooks.clone()), lang_plan: clinic_lang("pa"), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let (card, _) = open_card(&store, id);
    let sent = crate::errands::say(&store, id, no, Some("q1"));
    let relayed = wait_until(|| captions(&store, id).contains("ਕੀ ਇਹ ਸੰਭਵ ਹੋ ਸਕੇਗਾ")).await;
    let stands = standing(&hooks);
    tokio::time::sleep(Duration::from_millis(600)).await;
    call.say(caller_turn(600));
    // The number in words: the model is told that it was not heard.
    let kept = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("It gave a telephone number or another long number"))).await;
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    let lines = captions(&store, id);
    let events = record(&hooks);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side6_doctor", &fake, &r, force);
    assert!(asked && card.contains("2031-01-03 16:00") && !card.contains("2031-01-02") && !card.contains("Jan 2") && !card.contains("Thursday"), "the card has the day they said, in its date and in its words: {card}");
    assert!(card.contains("Friday, Jan 3"), "{card}");
    assert_eq!(sent, Ok(()));
    assert!(relayed && stands != Standing::Free, "what the owner said is passed on, and is no yes: {stands:?} {lines}");
    assert!(kept && !lines.contains("ਅੱਠ ਇੱਕ ਦੋ"), "the number read out in words is not heard: {lines} {events}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}
