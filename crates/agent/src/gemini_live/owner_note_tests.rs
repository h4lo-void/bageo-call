// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tell the AI" on a call that came in: a note goes in the first pause —
//! right after the AI's turn or on a quiet line, never over the caller, never
//! into the AI's turn nor before the answer the caller is owed — one at a
//! time, in order; and what the Live model gets for it: a turn it speaks now.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::live_feed::Hub;
use crate::owner_note::{caller_talking, client_content, errand_may_send, may_send, Pause, CALLER_QUIET};

const PHONE: &str = "pixel-owner-note";

fn pause() -> Pause {
    Pause { persona: true, ..Pause::default() }
}

/// The first pause is the moment: not while the caller talks, nor once the
/// caller finished and the model works on its reply, nor into the AI's own
/// turn, nor before the caller has said a word; not with a function call
/// owed, a goodbye under way, a voice menu or someone else holding the line.
#[test]
fn a_note_goes_in_the_first_pause() {
    assert!(may_send(pause()));
    assert!(!may_send(Pause { caller_talking: true, ..pause() }), "the caller is talking");
    assert!(!may_send(Pause { model_turn_pending: true, ..pause() }), "the caller just finished: the model answers");
    assert!(!may_send(Pause { ai_turn_open: true, ..pause() }), "the AI's turn is not over: a turn asked for would cut it off");
    assert!(!may_send(Pause { ai_turn_settling: true, ..pause() }), "its words still play or come in: a goodbye may be in them");
    assert!(!may_send(Pause { before_caller: true, ..pause() }), "the AI only picked up: the caller speaks first");
    assert!(!may_send(Pause { tool_pending: true, ..pause() }));
    assert!(!may_send(Pause { goodbye_pending: true, ..pause() }));
    assert!(!may_send(Pause { ivr: true, ..pause() }));
    assert!(!may_send(Pause { held: true, ..pause() }), "the caller asked to hold, the carrier's recording…");
    assert!(!may_send(Pause { errand: true, ..pause() }), "an errand passes notes on its own way");
    assert!(!may_send(Pause { persona: false, ..pause() }));
}

/// An errand's notes (the web console's and the phone's) wait for the same
/// pause: not while it rings, a voice menu or queue plays, the other side or
/// the AI talks, the owner is asked something or the call is closing.
#[test]
fn an_errand_note_waits_for_a_pause_too() {
    let errand = Pause { errand: true, ..Pause::default() };
    assert!(errand_may_send(errand), "a quiet line on an errand, whether or not it runs as a persona");
    assert!(errand_may_send(Pause { persona: true, ..errand }));
    assert!(!errand_may_send(Pause { held: true, ..errand }), "still ringing");
    assert!(!errand_may_send(Pause { ivr: true, ..errand }), "a voice menu or a queue");
    assert!(!errand_may_send(Pause { tool_pending: true, ..errand }), "an ask_owner question waits");
    assert!(!errand_may_send(Pause { caller_talking: true, ..errand }), "the other side talks");
    assert!(!errand_may_send(Pause { ai_turn_open: true, ..errand }), "the AI talks");
    assert!(!errand_may_send(Pause { ai_turn_settling: true, ..errand }), "the AI's words still play");
    assert!(!errand_may_send(Pause { model_turn_pending: true, ..errand }), "the AI owes an answer");
    assert!(!errand_may_send(Pause { goodbye_pending: true, ..errand }), "the call is closing");
    assert!(!errand_may_send(Pause { before_caller: true, ..errand }), "nobody on the line yet");
    assert!(!errand_may_send(pause()), "a call that came in goes by may_send");
    assert!(!may_send(errand), "and an errand never by may_send");
}

/// An errand that reached voicemail: the notes still waiting are dropped,
/// and the phone hears they were not passed on.
#[test]
fn notes_waiting_on_voicemail_are_dropped() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let call = open(&hub, t0);
    for (i, text) in ["如果週五滿了就改週六", "إذا كان الجمعة ممتلئاً فخذ السبت", "אם יום שישי מלא, קח שבת"].iter().enumerate() {
        hub.owner_note(PHONE, &note(&call, &format!("v{i}"), text), t0);
    }
    assert_eq!(hub.drop_notes(PHONE, "not_live"), 3);
    assert_eq!(hub.next_note(PHONE, t0 + Duration::from_secs(1)), None);
    assert_eq!(hub.drop_notes(PHONE, "not_live"), 0, "nothing left");
    let mut dropped = Vec::new();
    for s in 0..10 {
        let (out, _) = hub.poll(t0 + Duration::from_secs(2 + s));
        dropped.extend(
            out.iter()
                .map(|(_, e)| e)
                .filter(|e| e["t"] == "owner_note_ack" && e["status"] == "dropped")
                .map(|e| (e["nid"].as_str().unwrap_or("").to_string(), e["why"].as_str().unwrap_or("").to_string())),
        );
    }
    assert_eq!(
        dropped,
        [("v0", "not_live"), ("v1", "not_live"), ("v2", "not_live")].map(|(n, w)| (n.to_string(), w.to_string())),
        "the phone shows each one not passed on"
    );
}

/// A breath between the caller's sentences is no pause: their voice a moment
/// ago still counts as talking.
#[test]
fn the_caller_a_moment_ago_still_counts_as_talking() {
    assert!(caller_talking(true, None));
    assert!(caller_talking(true, Some(Duration::from_secs(30))));
    assert!(caller_talking(false, Some(Duration::from_millis(300))));
    assert!(caller_talking(false, Some(CALLER_QUIET - Duration::from_millis(1))));
    assert!(!caller_talking(false, Some(CALLER_QUIET)));
    assert!(!caller_talking(false, Some(Duration::from_secs(5))));
    assert!(!caller_talking(false, None), "not heard at all yet");
}

/// A call-back the callee picked up: the reply a note asks for plays without
/// the callee speaking first, that one only; the next waits for them again.
#[test]
fn a_call_back_plays_the_reply_a_note_asks_for() {
    let mut f = super::CallbackFloor { picked: true, replies: 1, ..Default::default() };
    f.owner_turn();
    assert!(f.model_audio(), "the note's reply is on the line");
    f.turn_over(tokio::time::Instant::now());
    assert!(!f.model_audio(), "a reply to nobody is held again");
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

/// What the session's loop does at each pause, on a pretend call: the
/// caller's state at that moment decides, one note per pause (the note asks
/// for a turn, so the next waits for its end); each passed on shows as sent.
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
    let mut sent = Vec::new();
    for s in 0..10 {
        let (out, _) = hub.poll(t0 + Duration::from_secs(61 + s));
        sent.extend(
            out.iter()
                .map(|(_, e)| e)
                .filter(|e| e["t"] == "owner_note_ack" && e["status"] == "sent")
                .map(|e| e["nid"].as_str().unwrap_or("").to_string()),
        );
    }
    assert_eq!(sent, ["n0", "n1", "n2"], "the phone shows each passed on, not waiting");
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
