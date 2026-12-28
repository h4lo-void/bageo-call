// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

use super::*;

const PHONE: &str = "pixel-live-test";

fn ring_body() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("caller".into(), json!({"number": "0912345678", "name": "", "region": "tw", "kind": "mobile"}));
    m.insert("last".into(), Value::Null);
    m.insert("ai_after_ms".into(), json!(3000));
    m.insert("lang".into(), json!("zh-TW"));
    m.insert("dir".into(), json!("ltr"));
    m.insert("ui".into(), ui_subset(Lang::ZhTw, RING_UI));
    m
}

fn open_body(record_id: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("record_id".into(), json!(record_id));
    m.insert("started_at".into(), json!("2026-12-12T10:00:03+08:00"));
    m.insert("mode".into(), json!("incoming"));
    m.insert("caller".into(), json!({"number": "0912345678", "name": "", "region": "tw", "kind": "mobile"}));
    m.insert("lang".into(), json!("zh-TW"));
    m.insert("dir".into(), json!("ltr"));
    m.insert("ui".into(), ui_subset(Lang::ZhTw, OPEN_UI));
    m
}

/// Everything the hub sends in the 30 seconds from `from`, polling whenever
/// something falls due.
fn run(hub: &Hub, from: Instant) -> Vec<Value> {
    let until = from + Duration::from_secs(30);
    let mut out = Vec::new();
    let mut now = from;
    for _ in 0..500 {
        let (got, due) = hub.poll(now);
        out.extend(got.into_iter().map(|(_, v)| v));
        match due {
            Some(at) if at <= until => now = at.max(now + Duration::from_millis(1)),
            _ => break,
        }
    }
    out
}

fn events(out: &[Value]) -> Vec<&Value> {
    out.iter().filter(|v| v["type"] == "live_event").collect()
}

fn ts(out: &[Value]) -> Vec<String> {
    events(out).iter().map(|v| v["t"].as_str().unwrap_or("").to_string()).collect()
}

fn words() -> Arc<Mutex<String>> {
    Arc::new(Mutex::new(String::new()))
}

/// A call open on `PHONE` whose transcript is `w`.
fn open_call(hub: &Hub, w: &Arc<Mutex<String>>, t0: Instant) -> String {
    hub.bind_words(PHONE, w);
    hub.open(PHONE, "rec_demo_1", open_body("rec_demo_1"), t0);
    let mut g = hub.lock();
    g.current(PHONE).map(|f| f.call.clone()).unwrap_or_default()
}

fn note(call: &str, nid: &str, text: &str) -> Value {
    json!({"type": "owner_note", "v": 1, "call": call, "nid": nid, "text": text, "at": 1735000012000u64})
}

#[test]
fn seq_counts_up_from_one_and_every_event_names_its_call() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let call = hub.ring(PHONE, ring_body(), t0);
    hub.ring_last(PHONE, &call, None, t0);
    let w = words();
    hub.bind_words(PHONE, &w);
    hub.open(PHONE, "rec_demo_1", open_body("rec_demo_1"), t0 + Duration::from_secs(3));
    hub.piece(&w, true, "Hello, I have a parcel for you", t0 + Duration::from_secs(4));
    hub.end(PHONE, "rec_demo_1", "caller_hangup", 41_000, t0 + Duration::from_secs(9));
    let out = run(&hub, t0);
    let ev = events(&out);
    assert_eq!(ts(&out), ["ring", "open", "line", "end"]);
    for (i, e) in ev.iter().enumerate() {
        assert_eq!(e["seq"], json!(i as u64 + 1), "{e}");
        assert_eq!(e["call"], json!(call));
        assert_eq!(e["v"], json!(1));
    }
    assert_eq!(ev[2]["final"], json!(true), "the call's end closes its last line");
}

#[test]
fn the_ring_waits_briefly_for_the_last_call_then_goes_without_it() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let call = hub.ring(PHONE, ring_body(), t0);
    let (out, due) = hub.poll(t0);
    assert!(out.is_empty(), "waits for the last call");
    assert_eq!(due, Some(t0 + LAST_CALL_WAIT));
    let (out, _) = hub.poll(t0 + LAST_CALL_WAIT);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1["t"], "ring");
    assert_eq!(out[0].1["last"], Value::Null);
    // It came late: a ring_update.
    let last = json!({"at": "2026-12-10T08:15:00+08:00", "text": "宅配通知，請對方放管理室", "flag": "normal"});
    hub.ring_last(PHONE, &call, Some(last.clone()), t0 + Duration::from_millis(300));
    let out = run(&hub, t0 + Duration::from_millis(300));
    assert_eq!(ts(&out), ["ring_update"]);
    assert_eq!(out[0]["last"], last);
    // In time: inside the ring itself.
    let hub = Hub::new();
    let call = hub.ring(PHONE, ring_body(), t0);
    hub.ring_last(PHONE, &call, Some(last.clone()), t0 + Duration::from_millis(40));
    let out = run(&hub, t0 + Duration::from_millis(40));
    assert_eq!(ts(&out), ["ring"]);
    assert_eq!(out[0]["last"], last);
}

/// Every ring ends in `open` or `ring_cancel`; a ring left over when the next
/// call rings is cancelled first.
#[test]
fn every_ring_is_closed_by_open_or_ring_cancel() {
    let t0 = Instant::now();
    // The caller hung up while it rang.
    let hub = Hub::new();
    hub.ring(PHONE, ring_body(), t0);
    hub.ring_cancel(PHONE, "caller_hangup", t0 + Duration::from_secs(1));
    let out = run(&hub, t0);
    assert_eq!(ts(&out), ["ring", "ring_cancel"]);
    assert_eq!(out[1]["reason"], "caller_hangup");
    // Rang, never answered, the next call rings: the first one is cancelled.
    let hub = Hub::new();
    let first = hub.ring(PHONE, ring_body(), t0);
    let second = hub.ring(PHONE, ring_body(), t0 + Duration::from_secs(20));
    assert_ne!(first, second);
    let out = run(&hub, t0);
    let ev = events(&out);
    assert_eq!(ts(&out), ["ring", "ring_cancel", "ring"]);
    assert_eq!(ev[1]["call"], json!(first));
    assert_eq!(ev[1]["reason"], "error");
    assert_eq!(ev[2]["call"], json!(second));
    // A ring the record route turned away, then the call's end: nothing after the cancel.
    let hub = Hub::new();
    hub.ring(PHONE, ring_body(), t0);
    hub.ring_cancel(PHONE, "rejected", t0 + Duration::from_secs(1));
    hub.end(PHONE, "", "caller_hangup", 0, t0 + Duration::from_secs(2));
    assert_eq!(ts(&run(&hub, t0)), ["ring", "ring_cancel"]);
    // The call's end comes while it still rings: a cancel, not an end.
    let hub = Hub::new();
    hub.ring(PHONE, ring_body(), t0);
    hub.end(PHONE, "", "caller_hangup", 0, t0 + Duration::from_secs(2));
    assert_eq!(ts(&run(&hub, t0)), ["ring", "ring_cancel"]);
    // Answered: one key from the ring to the end.
    let hub = Hub::new();
    let call = hub.ring(PHONE, ring_body(), t0);
    hub.open(PHONE, "rec_demo_1", open_body("rec_demo_1"), t0 + Duration::from_secs(3));
    hub.end(PHONE, "rec_demo_1", "ai_hangup", 30_000, t0 + Duration::from_secs(33));
    let out = run(&hub, t0);
    assert_eq!(ts(&out), ["ring", "open", "end"]);
    assert!(events(&out).iter().all(|e| e["call"] == json!(call)));
    // A call the phone dialed has no ring: open and end only.
    let hub = Hub::new();
    hub.open(PHONE, "rec_demo_2", open_body("rec_demo_2"), t0);
    hub.end(PHONE, "rec_demo_2", "caller_hangup", 1000, t0 + Duration::from_secs(1));
    assert_eq!(ts(&run(&hub, t0)), ["open", "end"]);
}

/// Every open ends in `end`, even when the next call starts first.
#[test]
fn every_open_call_gets_its_end() {
    let hub = Hub::new();
    let t0 = Instant::now();
    hub.open(PHONE, "rec_demo_1", open_body("rec_demo_1"), t0);
    hub.ring(PHONE, ring_body(), t0 + Duration::from_secs(20));
    let out = run(&hub, t0);
    assert_eq!(ts(&out), ["open", "end", "ring"]);
    assert_eq!(out[1]["reason"], "error");
    assert_eq!(out[1]["record_id"], "rec_demo_1");
}

#[test]
fn pieces_of_one_run_are_one_line_in_any_script() {
    let cases: &[(&[&str], &str)] = &[
        (&["您好，", "我是快遞，", "請問您在家嗎？"], "您好，我是快遞，請問您在家嗎？"),
        (&["もしもし、", "宅配便", "です。"], "もしもし、宅配便です。"),
        (&["สวัสดี", "ครับ", "มีพัสดุ"], "สวัสดีครับมีพัสดุ"),
        (&["مرحبا", " عندي", " طرد لك"], "مرحبا عندي طرد لك"),
        (&["Hello,", " I have", " a parcel."], "Hello, I have a parcel."),
    ];
    for (pieces, want) in cases {
        let hub = Hub::new();
        let t0 = Instant::now();
        let w = words();
        open_call(&hub, &w, t0);
        for (i, p) in pieces.iter().enumerate() {
            hub.piece(&w, true, p, t0 + Duration::from_millis(100 * i as u64));
        }
        hub.turn_done(PHONE, t0 + Duration::from_secs(2));
        let out = run(&hub, t0);
        let lines: Vec<&Value> = events(&out).into_iter().filter(|e| e["t"] == "line").collect();
        assert!(lines.iter().all(|l| l["id"] == "l1"), "{pieces:?}: {out:?}");
        let last = lines.last().expect("a line");
        assert_eq!(last["text"], json!(want), "{pieces:?}");
        assert_eq!(last["final"], json!(true));
        assert_eq!(last["who"], "caller");
    }
}

#[test]
fn each_speaker_has_its_own_line_and_the_turn_closes_them() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    hub.piece(&w, true, "Hello, I have a parcel for you.", t0);
    hub.piece(&w, false, "Oh, thanks,", t0 + Duration::from_millis(500));
    hub.piece(&w, true, " Is anyone home?", t0 + Duration::from_millis(600));
    hub.piece(&w, false, " I'm home.", t0 + Duration::from_millis(700));
    hub.turn_done(PHONE, t0 + Duration::from_secs(1));
    hub.piece(&w, true, "Great.", t0 + Duration::from_secs(2));
    let out = run(&hub, t0);
    let mut last: HashMap<String, Value> = HashMap::new();
    for e in events(&out).into_iter().filter(|e| e["t"] == "line") {
        last.insert(e["id"].as_str().unwrap().to_string(), e.clone());
    }
    assert_eq!(last["l1"]["text"], "Hello, I have a parcel for you. Is anyone home?");
    assert_eq!(last["l1"]["who"], "caller");
    assert_eq!(last["l2"]["text"], "Oh, thanks, I'm home.");
    assert_eq!(last["l2"]["who"], "ai");
    assert_eq!(last["l3"]["text"], "Great.");
    assert!(last.values().all(|l| l["final"] == json!(true)), "quiet lines end: {last:?}");
}

#[test]
fn a_growing_line_goes_at_most_every_250_ms() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    let _ = hub.poll(t0);
    for i in 0..10u64 {
        hub.piece(&w, true, &format!(" word{i}"), t0 + Duration::from_millis(20 * i));
        let _ = hub.poll(t0 + Duration::from_millis(20 * i));
    }
    // Only the first version went at once; the rest waits for the 250 ms mark.
    let (out, due) = hub.poll(t0 + Duration::from_millis(200));
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(due, Some(t0 + LINE_EVERY));
    let (out, _) = hub.poll(t0 + LINE_EVERY);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1["text"], "word0 word1 word2 word3 word4 word5 word6 word7 word8 word9");
    assert_eq!(out[0].1["final"], false);
}

#[test]
fn a_call_sends_at_most_six_events_a_second() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    for i in 0..12u64 {
        // Each its own line: the AI and the caller in turn.
        hub.piece(&w, i % 2 == 0, &format!("line {i}"), t0);
        hub.turn_done(PHONE, t0);
    }
    let (first, due) = hub.poll(t0);
    assert_eq!(first.len(), PER_SECOND);
    assert_eq!(due, Some(t0 + Duration::from_secs(1)));
    let (none, _) = hub.poll(t0 + Duration::from_millis(999));
    assert!(none.is_empty());
    let (next, _) = hub.poll(t0 + Duration::from_secs(1));
    assert_eq!(next.len(), PER_SECOND);
    let (rest, _) = hub.poll(t0 + Duration::from_secs(2));
    assert_eq!(rest.len(), 1, "13 events: open and 12 lines");
    let seqs: Vec<u64> = first.iter().chain(&next).chain(&rest).map(|(_, e)| e["seq"].as_u64().unwrap()).collect();
    assert_eq!(seqs, (1..=13).collect::<Vec<u64>>());
}

#[test]
fn a_reconnected_phone_gets_a_snapshot_of_its_call() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    for i in 0..50u64 {
        hub.piece(&w, i % 2 == 0, &format!("第 {i} 句話"), t0);
        hub.turn_done(PHONE, t0);
    }
    hub.verdict(PHONE, scenario_verdict(Lang::ZhTw, crate::scenario::Scenario::Delivery, crate::stall_review::Confidence::High).unwrap(), t0);
    hub.ai_audio(PHONE, 2000, t0);
    let _ = run(&hub, t0);
    hub.connected(PHONE, t0 + Duration::from_secs(1));
    let (out, _) = hub.poll(t0 + Duration::from_secs(60));
    let snap = &out.iter().find(|(_, e)| e["t"] == "snapshot").expect("snapshot").1;
    assert_eq!(snap["open"]["record_id"], "rec_demo_1");
    assert_eq!(snap["verdict"]["scenario"], "delivery");
    assert_eq!(snap["verdict"]["headline"], "看起來是送貨通知");
    let lines = snap["lines"].as_array().unwrap();
    assert!(!lines.is_empty() && lines.len() <= KEPT_LINES, "{}", lines.len());
    assert_eq!(lines.last().unwrap()["text"], "第 49 句話");
    assert!(serde_json::to_string(snap).unwrap().len() <= MAX_EVENT_BYTES);
    assert!(snap["seq"].as_u64().unwrap() > KEPT_LINES as u64, "numbered after what went before");
}

#[test]
fn cuts_keep_whole_characters() {
    // Combining marks (Devanagari, Thai, a decomposed é) and emoji sequences.
    let s = "नमस्ते ที่นี่ e\u{301} 👩‍👩‍👧‍👦🇹🇼";
    for n in 0..20 {
        let c = clip(s, n, usize::MAX);
        assert!(s.starts_with(c));
        assert_eq!(c.graphemes(true).count(), n.min(s.graphemes(true).count()));
    }
    let family = "👩‍👩‍👧‍👦";
    assert_eq!(clip(family, 1, usize::MAX), family);
    assert_eq!(clip(family, 1, family.len() - 1), "", "never half an emoji");
    // A line of 600 characters, the last call's 120, the owner's 200.
    let long: String = "ข้".repeat(700);
    assert_eq!(clip(&long, LINE_MAX_CHARS, usize::MAX).graphemes(true).count(), LINE_MAX_CHARS);
    assert_eq!(clip(&long, LAST_MAX_CHARS, LAST_MAX_BYTES).graphemes(true).count(), 100, "bytes run out first");
    let note = clean_note(&"é".repeat(300));
    assert_eq!(note.graphemes(true).count(), NOTE_MAX_CHARS);
    let note = clean_note(&"e\u{301}".repeat(300));
    assert!(note.ends_with("e\u{301}"));
}

#[test]
fn a_run_longer_than_a_line_goes_on_in_the_next() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    let piece = "測".repeat(250);
    for i in 0..3u64 {
        hub.piece(&w, true, &piece, t0 + Duration::from_millis(i));
    }
    hub.turn_done(PHONE, t0 + Duration::from_secs(1));
    let out = run(&hub, t0);
    let mut last: HashMap<String, Value> = HashMap::new();
    for e in events(&out).into_iter().filter(|e| e["t"] == "line") {
        last.insert(e["id"].as_str().unwrap().to_string(), e.clone());
        assert!(e["text"].as_str().unwrap().graphemes(true).count() <= LINE_MAX_CHARS);
        assert!(serde_json::to_string(e).unwrap().len() <= MAX_EVENT_BYTES);
    }
    let total: usize = last.values().map(|l| l["text"].as_str().unwrap().chars().count()).sum();
    assert_eq!(total, 750, "nothing lost: {last:?}");
    assert!(last.len() >= 2);
}

#[test]
fn what_the_owner_types_is_cleaned() {
    assert_eq!(clean_note("  我今天\n在家\t "), "我今天 在家");
    assert_eq!(clean_note("\u{202E}I'm\u{2066} home\u{0007}"), "I'm home");
    assert_eq!(clean_note("مساء \u{2067}الخير"), "مساء الخير");
    assert_eq!(clean_note(" \n "), "");
    assert_eq!(clean_note("a\u{000B}b\u{000C}c\u{0085}d"), "a b c d");
}

/// Mixed right-to-left notes: the embeddings, overrides and isolates go (the
/// app takes out the same: U+202A–202E, U+2066–2069); the plain marks that
/// place a number or a Latin word (LRM, RLM, ALM) stay, as typed.
#[test]
fn a_mixed_right_to_left_note_keeps_its_plain_direction_marks() {
    // Arabic with a time and a brand.
    let ar = "سأكون في البيت حتى \u{200F}8:30\u{200F} مساءً، الطرد من \u{202B}Amazon\u{202C}";
    assert_eq!(clean_note(ar), "سأكون في البيت حتى \u{200F}8:30\u{200F} مساءً، الطرد من Amazon");
    // Arabic letter mark before digits.
    assert_eq!(clean_note("رقم الطلب \u{061C}12-34"), "رقم الطلب \u{061C}12-34");
    // Hebrew with a Latin word and a time, isolated by the keyboard.
    let he = "אני בבית עד \u{2066}18:00\u{2069}, \u{200E}DHL\u{200E} יכול להשאיר ליד הדלת";
    assert_eq!(clean_note(he), "אני בבית עד 18:00, \u{200E}DHL\u{200E} יכול להשאיר ליד הדלת");
    // An override that would turn the text around is gone, the rest kept.
    assert_eq!(clean_note("\u{202E}שלום\u{202C} \u{200F}hello"), "שלום \u{200F}hello");
}

#[test]
fn notes_are_acked_shown_as_the_owners_line_and_passed_on_in_order() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    let call = open_call(&hub, &w, t0);
    hub.owner_note(PHONE, &note(&call, "a1", "我今天在家"), t0);
    hub.owner_note(PHONE, &note(&call, "a2", "晚上 8 點才到"), t0 + Duration::from_secs(1));
    let out = run(&hub, t0);
    let ev = events(&out);
    let acks: Vec<(String, String)> = ev
        .iter()
        .filter(|e| e["t"] == "owner_note_ack")
        .map(|e| (e["nid"].as_str().unwrap().to_string(), e["status"].as_str().unwrap().to_string()))
        .collect();
    assert_eq!(acks, [("a1".to_string(), "queued".to_string()), ("a2".to_string(), "queued".to_string())]);
    let owner: Vec<&&Value> = ev.iter().filter(|e| e["t"] == "line" && e["who"] == "owner").collect();
    assert_eq!(owner.len(), 2);
    assert_eq!(owner[0]["text"], "我今天在家");
    assert_eq!(owner[0]["nid"], "a1");
    assert_eq!(owner[0]["final"], true);
    assert_eq!(owner[0]["id"], "n1");
    // Not the caller's or the AI's words: the transcript never gets them.
    assert!(w.lock().unwrap().is_empty());
    // One at a time, in order; the second does not replace the first.
    let now = t0 + Duration::from_secs(5);
    assert_eq!(hub.next_note(PHONE, now), Some(("a1".into(), "我今天在家".into())));
    assert_eq!(hub.next_note(PHONE, now), Some(("a1".into(), "我今天在家".into())), "not passed on yet: still first");
    hub.note_sent(PHONE, "a1", now);
    assert_eq!(hub.next_note(PHONE, now), Some(("a2".into(), "晚上 8 點才到".into())));
    hub.note_sent(PHONE, "a2", now);
    assert_eq!(hub.next_note(PHONE, now), None);
    let out = run(&hub, now);
    let sent: Vec<&str> = events(&out).iter().filter(|e| e["status"] == "sent").map(|e| e["nid"].as_str().unwrap()).collect();
    assert_eq!(sent, ["a1", "a2"]);
    // The record keeps them, as the owner's own words.
    let kept = hub.owner_notes_of("rec_demo_1", now);
    assert_eq!(kept.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["我今天在家", "晚上 8 點才到"]);
    assert!(kept.iter().all(|n| n.passed_on));
}

#[test]
fn too_many_notes_are_dropped_with_the_reason() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    let call = open_call(&hub, &w, t0);
    for (i, text) in ["I'm home", "Estoy en casa", "Je suis là"].iter().enumerate() {
        hub.owner_note(PHONE, &note(&call, &format!("r{i}"), text), t0 + Duration::from_secs(i as u64));
    }
    // A fourth within the minute.
    hub.owner_note(PHONE, &note(&call, "r3", "Ich bin zu Hause"), t0 + Duration::from_secs(10));
    // Empty, an unknown call, a format this Bageo does not know.
    hub.owner_note(PHONE, &note(&call, "r4", " \u{202E} "), t0 + Duration::from_secs(70));
    hub.owner_note(PHONE, &note("lc_1", "r5", "hello"), t0 + Duration::from_secs(70));
    let mut v2 = note(&call, "r6", "hello");
    v2["v"] = json!(2);
    hub.owner_note(PHONE, &v2, t0 + Duration::from_secs(70));
    let out = run(&hub, t0);
    let mut dropped: Vec<(String, String)> = events(&out)
        .iter()
        .filter(|e| e["status"] == "dropped")
        .map(|e| (e["nid"].as_str().unwrap().to_string(), e["why"].as_str().unwrap().to_string()))
        .collect();
    dropped.sort();
    assert_eq!(
        dropped,
        [("r3".to_string(), "rate".to_string()), ("r4".to_string(), "empty".to_string()), ("r5".to_string(), "ended".to_string())]
    );
    // The unknown call's answer names that call and is numbered.
    let r5 = events(&out).into_iter().find(|e| e["nid"] == "r5").unwrap();
    assert_eq!((r5["call"].clone(), r5["seq"].clone(), r5["t"].clone()), (json!("lc_1"), json!(1), json!("owner_note_ack")));
}

#[test]
fn notes_waiting_too_long_expire_and_the_end_drops_the_rest() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    let call = open_call(&hub, &w, t0);
    hub.owner_note(PHONE, &note(&call, "e1", "我今天在家"), t0);
    hub.owner_note(PHONE, &note(&call, "e2", "今日は家にいます"), t0 + Duration::from_secs(80));
    let _ = run(&hub, t0);
    let out = run(&hub, t0 + NOTE_WAIT);
    let ev = events(&out);
    assert_eq!(ev.len(), 1, "{out:?}");
    assert_eq!((ev[0]["nid"].clone(), ev[0]["status"].clone(), ev[0]["why"].clone()), (json!("e1"), json!("dropped"), json!("expired")));
    assert_eq!(hub.next_note(PHONE, t0 + NOTE_WAIT).map(|n| n.0), Some("e2".to_string()));
    hub.end(PHONE, "rec_demo_1", "caller_hangup", 95_000, t0 + Duration::from_secs(95));
    let out = run(&hub, t0 + Duration::from_secs(95));
    assert_eq!(ts(&out), ["owner_note_ack", "end"]);
    assert_eq!(out[0]["why"], "ended");
    let end_seq = out[1]["seq"].as_u64().unwrap();
    assert_eq!(hub.next_note(PHONE, t0 + Duration::from_secs(96)), None);
    // Nothing is taken once the call is over and gone, but the app hears why,
    // numbered after the call's last event.
    for (i, nid) in ["e3", "e4"].iter().enumerate() {
        hub.owner_note(PHONE, &note(&call, nid, "我今天在家"), t0 + Duration::from_secs(96));
        let out = run(&hub, t0 + Duration::from_secs(96));
        let ev = events(&out);
        assert_eq!(ev.len(), 1, "{out:?}");
        assert_eq!(
            (ev[0]["t"].clone(), ev[0]["call"].clone(), ev[0]["nid"].clone(), ev[0]["status"].clone(), ev[0]["why"].clone()),
            (json!("owner_note_ack"), json!(call), json!(nid), json!("dropped"), json!("ended"))
        );
        assert_eq!(ev[0]["seq"], json!(end_seq + 1 + i as u64));
    }
    assert!(hub.next_note(PHONE, t0 + Duration::from_secs(97)).is_none());
    // The record still gets what the owner said, passed on or not.
    let kept = hub.owner_notes_of("rec_demo_1", t0 + Duration::from_secs(97));
    assert_eq!(kept.len(), 2);
    assert!(kept.iter().all(|n| !n.passed_on));
}

#[test]
fn a_note_while_it_rings_or_after_the_owner_took_over_is_not_live() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let call = hub.ring(PHONE, ring_body(), t0);
    hub.owner_note(PHONE, &note(&call, "w1", "我今天在家"), t0);
    hub.open(PHONE, "rec_demo_1", open_body("rec_demo_1"), t0 + Duration::from_secs(3));
    hub.owner_note(PHONE, &note(&call, "w2", "I'm home"), t0 + Duration::from_secs(4));
    hub.took_over(PHONE, t0 + Duration::from_secs(5));
    hub.owner_note(PHONE, &note(&call, "w3", "I'm home"), t0 + Duration::from_secs(6));
    let out = run(&hub, t0);
    let acks: Vec<(String, String, Value)> = events(&out)
        .iter()
        .filter(|e| e["t"] == "owner_note_ack")
        .map(|e| (e["nid"].as_str().unwrap().into(), e["status"].as_str().unwrap().into(), e["why"].clone()))
        .collect();
    assert_eq!(
        acks,
        [
            ("w1".to_string(), "dropped".to_string(), json!("not_live")),
            ("w2".to_string(), "queued".to_string(), Value::Null),
            ("w2".to_string(), "dropped".to_string(), json!("not_live")),
            ("w3".to_string(), "dropped".to_string(), json!("not_live")),
        ]
    );
    assert!(ts(&out).contains(&"state".to_string()));
}

#[test]
fn the_ai_speaks_while_its_audio_plays() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    hub.ai_audio(PHONE, 1000, t0);
    hub.ai_audio(PHONE, 500, t0 + Duration::from_millis(200));
    let (out, due) = hub.poll(t0 + Duration::from_millis(200));
    assert_eq!(out.iter().filter(|(_, e)| e["t"] == "speak").count(), 1);
    assert_eq!(due, Some(t0 + Duration::from_millis(1500) + SPEAK_TAIL));
    let (out, _) = hub.poll(t0 + Duration::from_millis(1500) + SPEAK_TAIL);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1["on"], false);
}

/// The caller cuts in: the AI's queued audio is dropped, and the screens hear
/// it stopped at once, not when that audio would have ended; once only.
#[test]
fn the_ai_stops_speaking_at_once_when_the_caller_cuts_in() {
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    let _ = hub.poll(t0);
    hub.ai_audio(PHONE, 8_000, t0);
    let (out, _) = hub.poll(t0 + Duration::from_millis(10));
    assert_eq!(out.iter().filter(|(_, e)| e["t"] == "speak" && e["on"] == true).count(), 1);
    let cut = t0 + Duration::from_millis(600);
    hub.ai_cut(PHONE, cut);
    hub.ai_cut(PHONE, cut);
    let (out, due) = hub.poll(cut);
    let speak: Vec<&Value> = out.iter().map(|(_, e)| e).filter(|e| e["t"] == "speak").collect();
    assert_eq!(speak.len(), 1, "{out:?}");
    assert_eq!(speak[0]["on"], false);
    assert_eq!(due, None, "nothing more to send for the cut reply");
    let later = run(&hub, cut + Duration::from_secs(1));
    assert!(!ts(&later).contains(&"speak".to_string()), "{later:?}");
    // The next reply speaks again.
    hub.ai_audio(PHONE, 500, cut + Duration::from_secs(2));
    let (out, _) = hub.poll(cut + Duration::from_secs(2));
    assert_eq!(out.iter().filter(|(_, e)| e["t"] == "speak" && e["on"] == true).count(), 1);
}

/// The ring looks up the last call among the calls with the number's last two
/// digits only (every way of writing the number keeps them together), not the
/// whole history; a hidden number is not looked up.
#[test]
fn the_ring_looks_up_only_calls_that_may_be_the_number() {
    let f = last_call_filter("+886 912 345 678").unwrap();
    assert_eq!(f.caller.as_deref(), Some("78"));
    assert_eq!(f.limit, Some(LAST_CALL_ROWS));
    for written in ["0912345678", "+886912345678", "+886 912 345 678", "0912-345-678"] {
        assert!(written.contains(f.caller.as_deref().unwrap()), "{written}");
    }
    assert_eq!(last_call_filter("06 12 34 56 78").unwrap().caller.as_deref(), Some("78"));
    assert!(last_call_filter("").is_none());
    assert!(last_call_filter("anonymous").is_none());
}

#[test]
fn a_scam_is_shown_only_when_the_look_is_fairly_sure() {
    let j = |confidence: &str, kind: &str| ScamJudgement {
        kind: kind.into(),
        typology: String::new(),
        confidence: confidence.into(),
        source: "review".into(),
        released: false,
        not_cleared: false,
    };
    for lang in [Lang::ZhTw, Lang::En, Lang::Ja, Lang::De] {
        assert!(scam_verdict(lang, &j("low", "scam")).is_none());
        assert!(scam_verdict(lang, &j("", "scam")).is_none(), "judged by words alone");
        let v = scam_verdict(lang, &j("medium", "scam")).unwrap();
        assert_eq!(v["kind"], "scam");
        assert!(!v["headline"].as_str().unwrap().is_empty());
        assert_eq!(scam_verdict(lang, &j("high", "sales")).unwrap()["kind"], "sales");
        assert!(scenario_verdict(lang, crate::scenario::Scenario::Delivery, crate::stall_review::Confidence::Low).is_none());
        assert!(scenario_verdict(lang, crate::scenario::Scenario::None, crate::stall_review::Confidence::High).is_none());
    }
    // Judged a scam: a later look at the topic does not hide it, a release does.
    let hub = Hub::new();
    let t0 = Instant::now();
    let w = words();
    open_call(&hub, &w, t0);
    hub.verdict(PHONE, scam_verdict(Lang::ZhTw, &j("high", "scam")).unwrap(), t0);
    hub.verdict(PHONE, scenario_verdict(Lang::ZhTw, crate::scenario::Scenario::Delivery, crate::stall_review::Confidence::High).unwrap(), t0);
    hub.released(PHONE, t0);
    let out = run(&hub, t0);
    let verdicts: Vec<&Value> = events(&out).into_iter().filter(|e| e["t"] == "verdict").collect();
    assert_eq!(verdicts.len(), 2);
    assert_eq!(verdicts[0]["headline"], "疑似詐騙");
    assert_eq!(verdicts[1]["released"], true);
}

#[test]
fn the_screens_words_fit_one_message_in_every_core_language() {
    for lang in crate::locale::CORE {
        let msg = ui_labels(lang);
        let labels = msg["labels"].as_object().unwrap();
        assert_eq!(labels.len(), 49, "{lang:?}");
        assert!(labels.values().all(|v| !v.as_str().unwrap().trim().is_empty()), "{lang:?}");
        assert!(serde_json::to_string(&msg).unwrap().len() <= MAX_EVENT_BYTES, "{lang:?}");
        assert_eq!(msg["dir"], "ltr");
        for keys in [RING_UI, OPEN_UI] {
            assert_eq!(ui_subset(lang, keys).as_object().unwrap().len(), keys.len(), "{lang:?}");
        }
    }
    // A language written right to left gets the right-to-left layout (its
    // words come from bageo-packs; English stands in until they do).
    let ar = crate::locale::Ext::from_code("ar").map(Lang::Ext).expect("Arabic");
    assert_eq!(ui_labels(ar)["dir"], "rtl");
    assert_eq!(ui_labels(ar)["lang"], "ar");
}

#[test]
fn why_a_call_ended() {
    let ev = |e: &[&str]| e.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(end_reason(Some("remote"), &ev(&[])), "caller_hangup");
    assert_eq!(end_reason(Some("bageo"), &ev(&["ringing"])), "ai_hangup");
    assert_eq!(end_reason(Some("owner"), &ev(&["owner_takeover"])), "owner_takeover");
    assert_eq!(end_reason(Some("owner"), &ev(&[])), "owner_hangup");
    assert_eq!(end_reason(Some("unknown"), &ev(&["owner_takeover"])), "owner_takeover");
    assert_eq!(end_reason(None, &ev(&[])), "error");
}

#[test]
fn the_last_call_with_the_number_is_shown_short() {
    let rec = |id: &str, at: &str, caller: &str, summary: &str| CallRecord {
        id: id.into(),
        started_at: at.into(),
        ended_at: Some(at.into()),
        serial: PHONE.into(),
        caller_id: caller.into(),
        duration_ms: 1000,
        status: "ended".into(),
        audio_path: None,
        tts_audio_path: None,
        remote_audio_path: None,
        ai_audio_path: None,
        uplink_bytes: 0,
        tts_bytes: 0,
        sample_rate: 16000,
        events: Vec::new(),
        voicemail_path: None,
        vm_duration_ms: 0,
        reply_method: None,
        reply_contact: None,
        contact_verified: false,
        summary: Some(summary.into()),
        echo_free: None,
        appointment: None,
        sim_country: Some("tw".into()),
        sim_sub_id: None,
        phone_model: None,
        scam: None,
        scam_feedback: None,
        ended_by: None,
        ended_why: None,
        went_on: false,
    };
    let long = "ส่งพัสดุ".repeat(40);
    let mut scam = rec("c3", "2026-12-11T09:00:00+08:00", "+886 912 345 678", "假冒客服");
    scam.scam = Some(ScamJudgement { kind: "scam".into(), confidence: "high".into(), ..Default::default() });
    let records = vec![
        rec("c1", "2026-12-01T09:00:00+08:00", "0912345678", "宅配通知"),
        rec("c2", "2026-12-10T08:15:00+08:00", "0912345678", &format!("對方：快遞\n事情：{long}")),
        rec("c4", "2026-12-12T09:00:00+08:00", "0987654321", "別人"),
    ];
    let last = last_call(&records, "0912345678", Some("tw")).unwrap();
    assert_eq!(last["at"], "2026-12-10T08:15:00+08:00");
    assert_eq!(last["flag"], "normal");
    let text = last["text"].as_str().unwrap();
    assert!(text.starts_with("對方：快遞 事情："), "{text}");
    assert_eq!(text.graphemes(true).count(), LAST_MAX_CHARS);
    let mut with_scam = records.clone();
    with_scam.push(scam);
    assert_eq!(last_call(&with_scam, "0912345678", Some("tw")).unwrap()["flag"], "scam");
    with_scam[3].scam_feedback = Some("safe".into());
    assert_eq!(last_call(&with_scam, "0912345678", Some("tw")).unwrap()["flag"], "normal");
    assert!(last_call(&records, "0911111111", Some("tw")).is_none());
    assert!(last_call(&records, "", Some("tw")).is_none());
}

/// On a computer (not the phone's built-in Bageo) nothing is kept or sent.
#[test]
fn off_the_phone_nothing_is_kept_or_sent() {
    assert!(!crate::config::is_embedded());
    assert!(hub().is_none());
    let w = words();
    bind_words(PHONE, &Some(w.clone()));
    piece(&w, true, "hello");
    owner_note(PHONE, &note("lc_1", "x1", "我今天在家"));
    assert!(next_note(PHONE).is_none());
    assert!(attach(PHONE).is_none());
    assert!(take_owner_notes("rec_demo_1").is_empty());
}

/// The record keeps the owner's notes beside the dialogue, never in it.
#[test]
fn the_record_keeps_owner_notes_apart_from_the_dialogue() {
    let notes = crate::calls::CallNotes {
        dialogue: "對方：您好\n接聽：您好".into(),
        owner_notes: vec![OwnerNote { at: "2026-12-12T02:00:12Z".into(), text: "我今天在家".into(), passed_on: true }],
        ..Default::default()
    };
    let v = serde_json::to_value(&notes).unwrap();
    assert_eq!(v["owner_notes"][0]["text"], "我今天在家");
    assert!(!v["dialogue"].as_str().unwrap().contains("我今天在家"));
    let back: crate::calls::CallNotes = serde_json::from_value(v).unwrap();
    assert_eq!(back.owner_notes, notes.owner_notes);
    // An older record without them still reads.
    let old: crate::calls::CallNotes = serde_json::from_value(json!({"summary": "s"})).unwrap();
    assert!(old.owner_notes.is_empty());
    assert!(serde_json::to_value(&old).unwrap().get("owner_notes").is_none());
}

// ---------------------------------------------------------------------------
// The golden file (crates/agent/tests/live_events.golden.jsonl): the app's
// side reads the same lines.
// ---------------------------------------------------------------------------

const GOLDEN: &str = include_str!("../../tests/live_events.golden.jsonl");

/// Keys of an event kind the agent may leave out: a line's language (only
/// when known) and a line's note id (only the owner's lines have one).
const OPTIONAL: &[(&str, &str)] = &[("line", "lang"), ("line", "nid")];

fn json_kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

type Shape = HashMap<String, HashMap<String, std::collections::HashSet<&'static str>>>;

/// For each kind of event (`t`, and `t.caller`, `t.last`, `t.lines[]` for
/// the objects inside), each key's JSON types as the golden file has them.
fn note_shape(shape: &mut Shape, at: &str, v: &Map<String, Value>) {
    let entry = shape.entry(at.to_string()).or_default();
    for (k, x) in v {
        entry.entry(k.clone()).or_default().insert(json_kind(x));
    }
    for (k, x) in v {
        match (k.as_str(), x) {
            ("caller" | "last" | "open" | "verdict", Value::Object(o)) => note_shape(shape, &format!("{at}.{k}"), o),
            ("lines", Value::Array(items)) => {
                for item in items.iter().filter_map(Value::as_object) {
                    note_shape(shape, &format!("{at}.lines[]"), item);
                }
            }
            _ => {}
        }
    }
}

fn golden_shape() -> Shape {
    let mut shape = Shape::new();
    for line in GOLDEN.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let v: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
        let t = v["t"].as_str().expect("t").to_string();
        note_shape(&mut shape, &t, v.as_object().expect("object"));
    }
    shape
}

/// `got` has the keys and the JSON types the golden file has for `at`.
fn check_shape(golden: &Shape, at: &str, got: &Map<String, Value>) {
    let t = at.split('.').next().unwrap_or(at);
    let want = golden.get(at).unwrap_or_else(|| panic!("the golden file has no {at}: {got:?}"));
    for (k, x) in got {
        let kinds = want.get(k).unwrap_or_else(|| panic!("{at}: {k} is not in the golden file: {got:?}"));
        assert!(kinds.contains(json_kind(x)), "{at}.{k}: {} where the golden file has {kinds:?}", json_kind(x));
        match (k.as_str(), x) {
            ("caller" | "last" | "open" | "verdict", Value::Object(o)) => check_shape(golden, &format!("{at}.{k}"), o),
            ("lines", Value::Array(items)) => {
                for item in items.iter().filter_map(Value::as_object) {
                    check_shape(golden, &format!("{at}.lines[]"), item);
                }
            }
            _ => {}
        }
    }
    for k in want.keys() {
        let optional = OPTIONAL.contains(&(t, k.as_str())) || (at.ends_with("lines[]") && OPTIONAL.contains(&("line", k.as_str())));
        assert!(optional || got.contains_key(k), "{at}: {k} is missing: {got:?}");
    }
}

#[test]
fn every_golden_line_reads_and_writes_back_the_same() {
    let mut calls: HashMap<String, u64> = HashMap::new();
    let mut n = 0;
    for line in GOLDEN.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let v: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {line}"));
        let again: Value = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert_eq!(again, v);
        assert_eq!(v["type"], "live_event");
        assert_eq!(v["v"], json!(FORMAT));
        assert!(line.len() <= MAX_EVENT_BYTES, "{line}");
        // Within one call the numbers go up.
        let seq = v["seq"].as_u64().expect("seq");
        let last = calls.entry(v["call"].as_str().expect("call").to_string()).or_insert(0);
        assert!(seq > *last, "{line}");
        *last = seq;
        n += 1;
    }
    assert!(n >= 8);
}

/// What the agent sends is what the golden file says: every kind of event,
/// every key with its JSON type, nothing more and nothing missing.
#[test]
fn the_agents_events_have_the_golden_files_format() {
    let golden = golden_shape();
    let hub = Hub::new();
    let t0 = Instant::now();
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    // A call: the ring, the last call late, the answer, words, a note, verdicts.
    let call = hub.ring(PHONE, ring_body(), t0);
    // The ring went without it (the last call came late: a ring_update).
    let mut out: Vec<Value> = hub.poll(at(120)).0.into_iter().map(|(_, v)| v).collect();
    let last = last_call(
        &[serde_json::from_value::<CallRecord>(json!({
            "id": "c1", "started_at": "2026-12-11T09:30:00+08:00", "ended_at": "2026-12-11T09:31:00+08:00",
            "serial": PHONE, "caller_id": "0912345678", "duration_ms": 60000, "status": "ended",
            "audio_path": null, "tts_audio_path": null, "uplink_bytes": 0, "tts_bytes": 0,
            "sample_rate": 16000, "events": [], "summary": "物流：包裹改到明天送"
        }))
        .unwrap()],
        "0912345678",
        Some("tw"),
    );
    hub.ring_last(PHONE, &call, last, at(300));
    let w = words();
    hub.bind_words(PHONE, &w);
    hub.open(PHONE, "rec_demo_7", open_body("rec_demo_7"), at(3000));
    hub.piece(&w, true, "Hello, I have a parcel for you.", at(3500));
    hub.ai_audio(PHONE, 800, at(4000));
    hub.piece(&w, false, "Thanks.", at(4000));
    hub.turn_done(PHONE, at(4500));
    hub.owner_note(PHONE, &note(&call, "a1b2c3d4", "我今天晚上 8 點才到家"), at(5000));
    hub.note_sent(PHONE, "a1b2c3d4", at(6000));
    hub.verdict(PHONE, scenario_verdict(Lang::En, crate::scenario::Scenario::Delivery, crate::stall_review::Confidence::High).unwrap(), at(6000));
    let j = ScamJudgement { kind: "scam".into(), confidence: "medium".into(), ..Default::default() };
    hub.verdict(PHONE, scam_verdict(Lang::En, &j).unwrap(), at(6500));
    hub.released(PHONE, at(7000));
    // What went so far goes out; the phone then comes back.
    out.extend(run(&hub, at(120)));
    hub.connected(PHONE, at(7500));
    hub.owner_note(PHONE, &note(&call, "e5f6a7b8", "Je suis à la maison"), at(8000));
    hub.took_over(PHONE, at(9000));
    hub.end(PHONE, "rec_demo_7", "owner_takeover", 52_000, at(10_000));
    // A ring turned away.
    hub.ring(PHONE, ring_body(), at(20_000));
    hub.ring_cancel(PHONE, "rejected", at(21_000));
    out.extend(run(&hub, at(60_000)));
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for e in events(&out) {
        let t = e["t"].as_str().expect("t");
        seen.insert(t.to_string());
        check_shape(&golden, t, e.as_object().expect("object"));
    }
    let all: std::collections::BTreeSet<String> = [
        "ring", "ring_update", "open", "line", "verdict", "speak", "state", "ring_cancel", "end", "snapshot", "owner_note_ack",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(seen, all, "every kind of event was made");
    assert_eq!(seen.iter().filter(|t| !golden.contains_key(t.as_str())).count(), 0);
}

fn badge_judgement(kind: &str, source: &str, released: bool) -> ScamJudgement {
    ScamJudgement {
        kind: kind.into(),
        typology: if source == "stall_list" { "contact_stall_list".into() } else { String::new() },
        confidence: "high".into(),
        source: source.into(),
        released,
        not_cleared: false,
    }
}

#[test]
fn stall_list_sales_and_scam_are_three_labels() {
    assert_eq!(tag(&badge_judgement("sales", "stall_list", false)), Some("stall_list"));
    assert_eq!(tag(&badge_judgement("sales", "review", false)), Some("sales"));
    assert_eq!(tag(&badge_judgement("scam", "review", false)), Some("scam"));
    // Scam wins even when the number is also on the Stall list.
    assert_eq!(tag(&badge_judgement("scam", "stall_list", false)), Some("scam"));
    assert_eq!(tag(&badge_judgement("sales", "stall_list", true)), None);
    assert_eq!(tag(&badge_judgement("other", "review", false)), None);
}

#[test]
fn the_label_follows_the_call_until_it_ends() {
    let id = "badge-call-1";
    assert_eq!(tag_code(id), "");
    remember(id, &badge_judgement("sales", "review", false));
    assert_eq!(tag_code(id), "sales");
    assert!(judgement(id).is_some());
    remember(id, &badge_judgement("scam", "hard_words", false));
    assert_eq!(tag_code(id), "scam");
    remember(id, &badge_judgement("scam", "hard_words", true));
    assert_eq!(tag_code(id), "");
    remember(id, &badge_judgement("sales", "stall_list", false));
    assert_eq!(tag_code(id), "stall_list");
    forget(id);
    assert_eq!(tag_code(id), "");
    assert!(judgement(id).is_none());
}

#[test]
fn the_notice_adds_a_tag_and_keeps_the_judgement() {
    let n = notice("call-1", &badge_judgement("scam", "hard_words", false));
    assert_eq!(n["type"], "call_verdict");
    assert_eq!(n["call_id"], "call-1");
    assert_eq!(n["tag"], "scam");
    assert_eq!(n["label"], "scam");
    assert_eq!(n["kind"], "scam");
    assert_eq!(n["source"], "hard_words");
    assert_eq!(n["released"], false);
    assert_eq!(notice("call-1", &badge_judgement("sales", "stall_list", true))["tag"], "");
    assert_eq!(notice("call-1", &badge_judgement("sales", "stall_list", true))["label"], "");
}

/// The long headline ("可能是推銷電話") and the short label ("疑似推銷") were
/// two wordings of one judgement. Screens share the label code and map it to
/// `vb_*`. Closing it hides that code everywhere; scam shows once more.
/// Half the languages here are not Chinese: English, Spanish, Japanese, and
/// Korean (a non-Latin script).
#[test]
fn closing_one_label_hides_it_everywhere_until_scam() {
    let id = "badge-close-1";
    forget(id);
    let sales = badge_judgement("sales", "review", false);
    let scam = badge_judgement("scam", "review", false);
    for lang in [Lang::En, Lang::Es, Lang::Ja, Lang::Ko] {
        let headline = scam_verdict(lang, &sales).unwrap()["headline"].as_str().unwrap().to_string();
        assert!(!headline.is_empty(), "{}", lang.code());
        // The shared label is the code, not this sentence.
        assert_ne!(headline, "sales");
        assert_ne!(headline, "scam");
    }
    let en = scam_verdict(Lang::En, &sales).unwrap()["headline"].as_str().unwrap().to_string();
    let es = scam_verdict(Lang::Es, &sales).unwrap()["headline"].as_str().unwrap().to_string();
    let ja = scam_verdict(Lang::Ja, &sales).unwrap()["headline"].as_str().unwrap().to_string();
    let ko = scam_verdict(Lang::Ko, &sales).unwrap()["headline"].as_str().unwrap().to_string();
    assert_ne!(en, es);
    assert_ne!(en, ja);
    assert_ne!(ja, ko);

    assert!(show_after_dismiss(None, "sales"));
    assert!(!show_after_dismiss(Some("sales"), "sales"));
    assert!(show_after_dismiss(Some("sales"), "scam"));
    assert!(!show_after_dismiss(Some("scam"), "scam"));

    remember(id, &sales);
    assert_eq!(shown_tag(id), "sales");
    assert_eq!(notice(id, &sales)["label"], "sales");
    assert!(dismiss(id, "sales"));
    assert_eq!(shown_tag(id), "");
    assert_eq!(notice(id, &sales)["tag"], "sales");
    assert_eq!(notice(id, &sales)["label"], "");
    // A later scam shows once more. The closed sales label does not.
    remember(id, &scam);
    assert_eq!(shown_tag(id), "scam");
    assert_eq!(notice(id, &scam)["label"], "scam");
    assert!(dismiss(id, "scam"));
    assert_eq!(shown_tag(id), "");
    assert!(!dismiss(id, "nope"));
    forget(id);
    assert_eq!(shown_tag(id), "");
    assert!(!dismiss(id, "sales"));
}
