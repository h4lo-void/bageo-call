// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A trial call with the voice floor on at a fixed moment: twenty minutes past midnight at
//! the place called, the day before in UTC (simulated, the name and number made up).

use super::*;
use crate::errands::consent::{self, Standing};

/// The floor on and the call's clock fixed for this test, and both as they were after it.
struct At;

impl At {
    fn new(now: &str) -> Self {
        consent::ON_HERE.with(|on| on.set(true));
        crate::errands::CALL_NOW.with(|n| n.set(Some(chrono::DateTime::parse_from_rfc3339(now).unwrap())));
        At
    }
}

impl Drop for At {
    fn drop(&mut self) {
        consent::ON_HERE.with(|on| on.set(false));
        crate::errands::CALL_NOW.with(|n| n.set(None));
    }
}

fn card(store: &crate::errands::ErrandStore, id: &str) -> (String, Vec<String>) {
    let q = store.live_view(id, 0).map(|v| v["question"].clone()).unwrap_or_default();
    let options = q["options"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    (q["text"].as_str().unwrap_or_default().to_string(), options)
}

/// visit-pa-01 (press-1), the whole call in its order. The model wrote the day after
/// tomorrow a day early, counted from the UTC day: the owner's card has the day of the place.
/// The owner typed "No. I want just the day after at four", to that very hour, and the AI
/// asked for other times until the clinic gave up. Their words are passed on as theirs, the
/// call goes on, and when the clinic says four once more the owner is asked again.
#[tokio::test]
async fn replay_side4_a_no_that_names_the_hour_offered_goes_on_and_is_asked_again() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _at = At::new("2031-01-01T00:21:00+05:30");
    reset_refused_flags();
    let id = "side4-clinic";
    let (root, store) = reach_errand(id, true);
    let task = "ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਪਰਸੋਂ ਕਰਵਾ ਦਿਓ।";
    let mut brief = crate::errands::universal::prepare(None, task, task, "ਗੁਰਪ੍ਰੀਤ ਸਿੰਘ", "9812345678", "");
    brief.only_asks = false;
    crate::errands::replay_set_brief(&store, id, brief);
    crate::errands::replay_set_number(&store, id, "+919812345678");
    let hooks = store.attach_call(id, "");
    let offer = |cp: &str, day: &str| tool_call(cp, crate::errands::CHECK_PROPOSAL, json!({"action": "Reschedule appointment to the day after tomorrow at 4 PM", "currency": "", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": format!("{day}T16:00")}));
    let opening = "ਸਤਿਕਾਰਯੋਗ, ਮੈਂ ਗੁਰਪ੍ਰੀਤ ਸਿੰਘ ਵੱਲੋਂ ਬੋਲ ਰਿਹਾ ਹਾਂ। ਸਾਡੀ ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਦੀ ਡਾਕਟਰ ਦੀ ਅਪੌਇੰਟਮੈਂਟ ਸੀ, ਉਸਨੂੰ ਕਿਰਪਾ ਕਰਕੇ ਪਰਸੋਂ ਕਰ ਦਿਓ।";
    let no = "ਨਹੀਂ। ਮੈਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਹੀ ਚਾਹੀਦਾ ਹੈ।";
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
    s.push(Step::Send(in_text("ਹੈਲੋ, ਡਾਕਟਰ ਸਾਹਿਬ ਦਾ ਕਲੀਨਿਕ। ਦੱਸੋ ਕੀ ਕੰਮ ਹੈ?")));
    s.extend(short_turn(opening));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text("ਕੱਲ੍ਹ ਤਾਂ ਨਹੀਂ ਹੋਣਾ। ਪਰਸੋਂ")));
    s.extend(short_turn("ਮੈਂ ਕੱਲ੍ਹ ਦੀ ਨਹੀਂ, ਪਰਸੋਂ ਲਈ ਬੇਨਤੀ ਕਰ ਰਿਹਾ ਹਾਂ ਜੀ। ਕਿਰਪਾ ਕਰਕੇ ਦੱਸੋ ਪਰਸੋਂ ਕਿਹੜਾ ਸਮਾਂ ਖਾਲੀ ਹੈ?"));
    s.push(Step::Await("realtimeInput.activityEnd", 2));
    s.push(Step::Send(in_text("ਪਰਸੋਂ ਸਿਰਫ਼ ਸ਼ਾਮ ਦੇ ਚਾਰ ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ। ਦੱਸੋ, ਚਾਰ ਵਜੇ ਚੱਲੇਗਾ?")));
    s.push(Step::Send(offer("cp-1", "2031-01-02")));
    s.push(Step::Await("toolResponse", 1));
    s.push(Step::AwaitText("Nothing is agreed and nothing is declined"));
    s.extend(short_turn("ਗੁਰਪ੍ਰੀਤ ਸਿੰਘ ਜੀ ਕਹਿੰਦੇ ਹਨ ਕਿ ਉਨ੍ਹਾਂ ਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਹੀ ਚਾਹੀਦਾ ਹੈ। ਕੀ ਇਹ ਹੋ ਸਕਦਾ ਹੈ?"));
    s.push(Step::Await("realtimeInput.activityEnd", 3));
    s.push(Step::Send(in_text("ਹਾਂ, ਪਰਸੋਂ ਚਾਰ ਵਜੇ ਦਾ ਹੀ ਸਮਾਂ ਹੈ। ਆਪਣਾ ਨਾਮ ਤੇ ਫੋਨ ਨੰਬਰ ਦੱਸੋ, ਫਿਰ ਹੀ ਪੱਕਾ ਕਰਾਂਗੀ।")));
    s.push(Step::Send(offer("cp-2", "2031-01-02")));
    s.push(Step::Await("toolResponse", 2));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(Opts { persona: true, errand: Some(hooks.clone()), lang_plan: clinic_lang("pa"), ..Opts::default() });
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    assert!(wait_until(|| captions(&store, id).contains("ਕਿਹੜਾ ਸਮਾਂ ਖਾਲੀ ਹੈ")).await, "the AI asks which time is free: {}", captions(&store, id));
    tokio::time::sleep(Duration::from_millis(600)).await;
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let (first, _) = card(&store, id);
    let sent = crate::errands::say(&store, id, no, Some("q1"));
    let passed_on = wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("Nothing is agreed and nothing is declined") && t.contains(no))).await;
    let (refused, stands) = (store.get(id).and_then(|e| e.brief).is_some_and(|b| !b.commit_guard.refused.is_empty()), hooks.with_consent(|c| c.standing()));
    let relayed = wait_until(|| captions(&store, id).contains("ਕੀ ਇਹ ਹੋ ਸਕਦਾ ਹੈ")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    call.say(caller_turn(600));
    let again = wait_until(|| store.replay_questions(id).len() == 2 && fake.count(0, "toolResponse") == 2).await;
    let (second, choices) = card(&store, id);
    let yes = crate::errands::say(&store, id, choices.first().map(String::as_str).unwrap_or_default(), Some("q2"));
    let agreed = yes.is_ok() && wait_until(|| store.get(id).and_then(|e| e.brief).is_some_and(|b| b.commit_guard.owner_approved) && hooks.with_consent(|c| c.standing()) == Standing::Free).await;
    let lines = captions(&store, id);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side4_clinic", &fake, &r, force);
    assert!(asked && first.contains("2031-01-03 16:00") && !first.contains("2031-01-02"), "the card has the day of the place: {first}");
    assert_eq!(sent, Ok(()));
    assert!(passed_on && !refused && stands != Standing::Free && stands != Standing::Refused, "their words go on as theirs: no refusal, no yes: {stands:?} {:?}", client_texts(&fake, 0).last());
    assert!(relayed, "the AI puts them to the clinic: {lines}");
    assert!(again && second.contains("2031-01-03 16:00"), "the same hour offered once more is asked about again: {:?} {second}", store.replay_questions(id));
    assert!(agreed, "and the yes to that card is one: {yes:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "nobody wound the call up");
    assert!(!force);
}
