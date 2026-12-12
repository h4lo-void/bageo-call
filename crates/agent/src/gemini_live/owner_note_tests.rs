// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tell the AI" on a call that came in: a note goes only in the pause after
//! the AI's turn (never over the caller, never while the model answers), one
//! at a time, in order; and what the Live model gets for it.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::live_feed::Hub;
use crate::owner_note::{client_content, may_send, Pause};

const PHONE: &str = "pixel-owner-note";

fn pause() -> Pause {
    Pause { persona: true, ..Pause::default() }
}

/// The pause after the AI's turn is the only moment: not while the caller
/// talks, nor once the caller finished and the model works on its reply,
/// nor with a function call owed, a goodbye under way or a voice menu.
#[test]
fn a_note_goes_only_in_the_pause_after_the_ais_turn() {
    assert!(may_send(pause()));
    assert!(!may_send(Pause { caller_talking: true, ..pause() }), "the caller is talking");
    assert!(!may_send(Pause { model_turn_pending: true, ..pause() }), "the caller just finished: the model answers");
    assert!(!may_send(Pause { tool_pending: true, ..pause() }));
    assert!(!may_send(Pause { goodbye_pending: true, ..pause() }));
    assert!(!may_send(Pause { ivr: true, ..pause() }));
    assert!(!may_send(Pause { errand: true, ..pause() }), "an errand passes notes on its own way");
    assert!(!may_send(Pause { persona: false, ..pause() }));
}

fn open(hub: &Hub, t0: Instant) -> String {
    let w = Arc::new(Mutex::new(String::new()));
    hub.bind_words(PHONE, &w);
    let mut body = serde_json::Map::new();
    body.insert("record_id".into(), json!("rec_demo_1"));
    hub.open(PHONE, "rec_demo_1", body, t0);
    let (out, _) = hub.poll(t0);
    out.iter().find_map(|(_, e)| e["call"].as_str().map(str::to_string)).expect("open")
}

fn note(call: &str, nid: &str, text: &str) -> Value {
    json!({"type": "owner_note", "v": 1, "call": call, "nid": nid, "text": text, "at": 1735000012000u64})
}

/// What on_turn_complete does at the end of each AI turn, on a pretend call:
/// the caller's state at that moment decides, one note per pause.
#[test]
fn notes_wait_for_pauses_and_go_one_a_pause_in_order() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let call = open(&hub, t0);
    // Typed while the caller spoke, in three languages.
    for (i, text) in ["我今天在家", "今日は夜8時まで家にいません", "I'll be back at 8 pm"].iter().enumerate() {
        hub.owner_note(PHONE, &note(&call, &format!("n{i}"), text), t0 + Duration::from_millis(100 * i as u64));
    }
    let mut passed: Vec<String> = Vec::new();
    // (the caller still talking, the model already answering) at each turn's end.
    let turns = [(true, false), (false, true), (false, false), (true, false), (false, false), (false, false), (false, false)];
    for (k, (talking, answering)) in turns.iter().enumerate() {
        let now = t0 + Duration::from_secs(5 * (k as u64 + 1));
        let gate = Pause { caller_talking: *talking, model_turn_pending: *answering, ..pause() };
        let sent_now: Vec<String> = if may_send(gate) {
            match hub.next_note(PHONE, now) {
                Some((nid, text)) => {
                    hub.note_sent(PHONE, &nid, now);
                    vec![text]
                }
                None => Vec::new(),
            }
        } else {
            Vec::new()
        };
        assert!(sent_now.len() <= 1, "one note a pause");
        if *talking || *answering {
            assert!(sent_now.is_empty(), "turn {k}: not over the caller or the model's answer");
        }
        passed.extend(sent_now);
    }
    assert_eq!(passed, ["我今天在家", "今日は夜8時まで家にいません", "I'll be back at 8 pm"], "in order, none replaced");
    assert_eq!(hub.next_note(PHONE, t0 + Duration::from_secs(60)), None);
}

/// Stalling a scam caller does not hold the owner's words back (the owner's
/// decision of 2026-12-12): the pause rule alone decides.
#[test]
fn a_note_is_passed_on_while_stalling_too() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let call = open(&hub, t0);
    hub.verdict(
        PHONE,
        crate::live_feed::scam_verdict(
            crate::locale::Lang::ZhTw,
            &crate::calls::ScamJudgement { kind: "scam".into(), confidence: "high".into(), ..Default::default() },
        )
        .unwrap(),
        t0,
    );
    hub.owner_note(PHONE, &note(&call, "s1", "Estoy en casa"), t0);
    let (out, _) = hub.poll(t0 + Duration::from_secs(1));
    let ack = out.iter().map(|(_, e)| e).find(|e| e["t"] == "owner_note_ack").expect("ack");
    assert_eq!(ack["status"], "queued");
    assert!(may_send(pause()));
    assert_eq!(hub.next_note(PHONE, t0 + Duration::from_secs(2)).map(|n| n.1), Some("Estoy en casa".to_string()));
}

fn note_text(payload: &str) -> String {
    let v: Value = serde_json::from_str(payload).expect("JSON");
    // A note that asked for no reply sat unsaid until the caller spoke twice more.
    assert_eq!(v["clientContent"]["turnComplete"], true, "the AI passes it on now, nobody has to ask again");
    let turns = v["clientContent"]["turns"].as_array().expect("turns");
    assert_eq!(turns.len(), 1, "{payload}");
    assert_eq!(turns[0]["role"], "user", "{payload}");
    turns[0]["parts"][0]["text"].as_str().expect("text").to_string()
}

/// The note carries the owner's words once, on one line, marked as not said
/// by the caller; answering as the assistant it may say the owner told it.
#[test]
fn the_note_carries_the_owners_words_in_any_language() {
    for text in [
        "我今天在家",
        "I'll be home at 8 pm",
        "今日は家にいます",
        "오늘 집에 있어요",
        "Estoy en casa",
        "Je suis à la maison",
        "أنا في البيت اليوم",
        "วันนี้อยู่บ้าน",
        "मैं आज घर पर हूँ",
        "Я сегодня дома",
    ] {
        for assistant in [false, true] {
            let got = note_text(&client_content(text, crate::locale::Lang::En, assistant));
            assert_eq!(got.matches(text).count(), 1, "{text}: {got}");
            assert!(!got.contains('\n'), "{got}");
            assert!(got.starts_with('['), "a note, not the caller's words: {got}");
        }
    }
    let got = note_text(&client_content("say «yes»\nto them", crate::locale::Lang::En, false));
    assert!(got.contains("«say \"yes\" to them»"), "{got}");
    // Only the assistant's note names the owner.
    let owner = crate::prompts::owner_label(crate::locale::Lang::En, &crate::locale::active().owner);
    assert!(note_text(&client_content("I'm home", crate::locale::Lang::En, true)).contains(&owner));
}
