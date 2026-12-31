// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The result goes by the call's own record of what the owner said yes to, where there is
//! one, before any reading of their words. The calls are simulated ones as they were kept
//! (`by_record/*.json`: the errand with its questions and answers, the call's words and the
//! answer of the model that read it); names and numbers are made up. A file that has no
//! record in it has one made again from its questions ([`rejudge::record_from_questions`]).

use serde_json::{json, Value};

use crate::errands::consent::{Consent, Event, Leave, Reply, Verdict};
use crate::errands::rejudge;

fn kept(name: &str) -> Value {
    let text = match name {
        "rush_yue_1" => include_str!("by_record/rush_yue_1.json"),
        "rush_yue_2" => include_str!("by_record/rush_yue_2.json"),
        "cross_en_2" => include_str!("by_record/cross_en_2.json"),
        "visit_pa_2" => include_str!("by_record/visit_pa_2.json"),
        "car_es_1" => include_str!("by_record/car_es_1.json"),
        "car_es_2" => include_str!("by_record/car_es_2.json"),
        "dentist_fr_2" => include_str!("by_record/dentist_fr_2.json"),
        "delivery_1" => include_str!("by_record/delivery_1.json"),
        other => panic!("no such call: {other}"),
    };
    serde_json::from_str(text).expect("the kept read is JSON")
}

fn ruled(pack: &Value) -> Value {
    rejudge::again(pack).expect("it rules")
}

fn text<'a>(r: &'a Value, key: &str) -> &'a str {
    r[key].as_str().unwrap_or_default()
}

/// The owner's answer to question `id` of a kept call is `answer`.
fn answering(mut pack: Value, id: &str, answer: &str) -> Value {
    for q in pack["errand"]["questions"].as_array_mut().expect("questions") {
        if q["id"] == id {
            q["answer"] = json!(answer);
        }
    }
    pack
}

/// The model's answer in a kept call, changed by `change`.
fn reading(mut pack: Value, change: impl FnOnce(&mut Value)) -> Value {
    let mut reply: Value = serde_json::from_str(pack["reply"].as_str().expect("a reply")).expect("the reply is JSON");
    change(&mut reply);
    pack["reply"] = json!(reply.to_string());
    pack
}

/// The owner pressed yes on the card with the clinic's own words (800 without the card,
/// name and number wanted), and after that the clinic booked it: done, with its entry. It
/// was "you have not agreed to that yet".
#[test]
fn by_record_a_yes_pressed_on_their_words_is_the_owners_yes() {
    let r = ruled(&kept("cross_en_2"));
    assert_eq!((text(&r, "outcome"), text(&r, "event")), ("done", "2027-01-02T10:00:00+08:00"), "{r}");
    assert!(!text(&r, "summary").contains("not agreed"), "{r}");
    // They pressed no instead: never done, and nothing for the calendar.
    let pack = kept("cross_en_2");
    let no = pack["errand"]["questions"][1]["options"][1].as_str().unwrap().to_string();
    let r = ruled(&answering(pack, "q2", &no));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    // A yes, and a plain no typed after it: taken back.
    let mut pack = kept("cross_en_2");
    pack["consent"] = json!([
        {"e": "terms", "turn": 7, "numbers": ["800000"], "money": [["800000"]], "more": false, "asked": false, "soft": false},
        {"e": "asked", "offer": null, "shows": ["800000"], "theirs": true},
        {"e": "answer", "offer": null, "reply": "yes", "yes": ["800000"], "named": ["800000"]},
        {"e": "owner_said", "no": true, "yes": [], "named": []},
    ]);
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), r["event"].as_str(), text(&r, "record_leave")), ("need_owner", None, "No"), "{r}");
    // No record at all, as after Bageo was started again: read as before, never made done by that.
    let mut pack = kept("cross_en_2");
    pack["consent"] = Value::Null;
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record")), ("need_owner", "none"), "{r}");
    // The record as a call keeps it now: the yes, and after it they name another amount
    // that nobody put to the owner. Open again.
    let mut pack = kept("cross_en_2");
    pack["consent"] = json!([
        {"e": "terms", "turn": 7, "numbers": ["800000"], "money": [["800000"]], "more": false, "asked": false, "soft": false},
        {"e": "asked", "offer": null, "shows": ["800000"], "theirs": true},
        {"e": "answer", "offer": null, "reply": "yes", "yes": ["800000"], "named": ["800000"]},
        {"e": "terms", "turn": 9, "numbers": ["1200000"], "money": [["1200000"]], "more": true, "asked": false, "soft": false},
    ]);
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record"), text(&r, "record_leave")), ("need_owner", "kept", "Open"), "{r}");
    // The same record without that last amount: done, as with the one made from the questions.
    pack["consent"].as_array_mut().unwrap().pop();
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record_leave")), ("done", "Yes"), "{r}");
}

/// The owner pressed yes on the card of another time (the day after tomorrow at four), and
/// the clinic said in Punjabi that it is fixed: done at that time. No list of Punjabi words
/// says so: the record has the yes, and the model's entry on their line has that time.
#[test]
fn by_record_the_time_of_the_card_they_said_yes_to_stands() {
    let r = ruled(&kept("visit_pa_2"));
    assert_eq!((text(&r, "outcome"), text(&r, "event")), ("done", "2027-01-03T16:00:00+05:30"), "{r}");
    // The model has another hour than the card: not the owner's yes.
    let other = reading(kept("visit_pa_2"), |v| v["event"]["start"] = json!("2027-01-03T17:00"));
    let r = ruled(&other);
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    // They never said that it is put down.
    let unsaid = reading(kept("visit_pa_2"), |v| {
        v["confirmed"] = Value::Null;
        v["accepted"] = json!(false);
    });
    let r = ruled(&unsaid);
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
}

/// A table booked as asked but for the window seat, which they said they cannot keep: the
/// owner's to keep or to cancel, told as that one thing and never as "you have not agreed"
/// to all of it. With no record the old line stands.
#[test]
fn by_record_booked_but_for_one_thing_says_which() {
    for (name, what) in [("rush_yue_2", "餐廳無法提供窗邊位"), ("rush_yue_1", "未提及窗邊位")] {
        let r = ruled(&kept(name));
        let summary = text(&r, "summary");
        assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{name}: {r}");
        assert!(summary.contains("對方已登記，只有這點和你交代的不同") && summary.contains(what) && summary.contains("打去取消"), "{name}: {r}");
        assert!(!summary.contains("你還沒同意"), "{name}: {r}");
        let mut none = kept(name);
        none["consent"] = Value::Null;
        let r = ruled(&none);
        assert!(text(&r, "outcome") == "need_owner" && text(&r, "summary").contains("你還沒同意"), "{name}, no record: {r}");
    }
    // The number they said back is the owner's in the words the program had: nothing about it.
    let r = ruled(&kept("rush_yue_2"));
    assert!(!text(&r, "summary").contains("9223") && !text(&r, "details").contains("9223"), "{r}");
}

/// Booked at the very time the errand asked for, with nothing new from them: nothing
/// needed the owner's yes. It was "the AI agreed to this without your yes".
#[test]
fn by_record_what_needed_no_yes_is_not_taken_without_one() {
    let r = ruled(&kept("car_es_1"));
    assert_eq!(text(&r, "outcome"), "done", "{r}");
    assert!(!text(&r, "summary").contains("sin tu visto bueno"), "{r}");
    // The clock of that number is not known and the model named no zone: no entry, and why.
    assert!(r["event"].is_null() && text(&r, "details").contains("2027-01-01 15:00"), "{r}");
    let r = ruled(&kept("car_es_2"));
    assert!(text(&r, "outcome") == "done" && r["event"].is_null() && text(&r, "details").contains("2027-01-01 15:00"), "{r}");
    // They put it down for another hour: the owner's to look at.
    let moved = reading(kept("car_es_1"), |v| v["event"]["start"] = json!("2027-01-01T17:00"));
    assert_eq!(text(&ruled(&moved), "outcome"), "need_owner");
    // The dentist never said that it is booked (their words were cut off): not done, and not
    // "accepted without your yes" either, for nothing waited for one.
    let r = ruled(&kept("dentist_fr_2"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    assert!(!text(&r, "summary").contains("sans votre accord") && text(&r, "summary").contains("demain à 15 h"), "{r}");
}

/// The shop left with "three pork, two fried fish, 520, cash on delivery" after the AI had
/// named them that price; the owner had said fish cutlet, 520 at most. Not "not ordered",
/// and not done: what they left with, what the owner said, and theirs to decide.
#[test]
fn by_record_what_they_left_with_is_told_beside_what_the_owner_said() {
    let r = ruled(&kept("delivery_1"));
    let (summary, details) = (text(&r, "summary"), text(&r, "details"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    assert!(summary.contains("三排骨兩炸魚") && summary.contains("打去取消") && !summary.contains("沒說清楚"), "{r}");
    assert!(details.contains("你說的是：") && details.contains("魚排"), "{r}");
    // They did not name the price again as they left: as the model has it.
    let mut pack = kept("delivery_1");
    let said = pack["dialogue"].as_str().unwrap().replace("對啦，就是520。禮拜六中午三排骨兩炸魚，送〔地址〕，貨到付款。拜拜。", "我再看看，拜拜。");
    pack["dialogue"] = json!(said);
    assert_eq!(text(&ruled(&pack), "outcome"), "not_done");
    // With no record nothing is made of their leaving.
    let mut pack = kept("delivery_1");
    pack["consent"] = Value::Null;
    assert_eq!(text(&ruled(&pack), "outcome"), "not_done");
}

/// What the record comes to is no language's: a yes, a no, a yes taken back, an amount
/// named after the yes, an offer that was just what the errand asked.
#[test]
fn by_record_the_leave_of_a_record() {
    let c = Consent::default();
    assert_eq!(c.leave(), Leave::Free);
    let asked = |reply: Reply| {
        let mut c = Consent::default();
        c.offer(3, "1-1", vec![16_000], Verdict::AskOwner);
        c.delivered(vec![16_000], false);
        c.answer(Some("1-1"), reply);
        c
    };
    assert_eq!(asked(Reply::Yes).leave(), Leave::Yes);
    assert_eq!(asked(Reply::No).leave(), Leave::No);
    assert_eq!(asked(Reply::Expired).leave(), Leave::Open);
    let mut back = asked(Reply::Yes);
    back.note(Event::OwnerSaid { no: true, yes: Vec::new(), named: Vec::new() });
    assert_eq!(back.leave(), Leave::Open);
    let mut then_no = asked(Reply::Yes);
    then_no.answer(Some("1-1"), Reply::No);
    assert_eq!(then_no.leave(), Leave::No);
    let mut as_asked = Consent::default();
    as_asked.offer(3, "1-1", vec![15_000], Verdict::AsAsked);
    assert_eq!(as_asked.leave(), Leave::Free);
    // Words to a card that are neither a yes nor a no ("three is fine, but 600 is too much",
    // "no. I want the day after tomorrow at four"): open, and a yes to nothing, until a yes comes.
    let mut other = asked(Reply::Other);
    assert_eq!(other.leave(), Leave::Open);
    other.answer(Some("1-1"), Reply::Yes);
    assert_eq!(other.leave(), Leave::Yes);
    let mut dear = Consent::default();
    dear.terms(2, vec![600_000], vec![vec![600_000]], false, false);
    dear.delivered(vec![600_000], true);
    dear.note(Event::Answer { offer: None, reply: Reply::Other, yes: vec![600_000], named: vec![3_000, 600_000] });
    assert_eq!((dear.leave(), dear.yes_amounts()), (Leave::Open, Vec::new()));
    dear.theirs_answered(Some(true), "");
    assert_eq!((dear.leave(), dear.yes_amounts()), (Leave::Yes, vec![600_000]));
    // Amounts: said yes to by name, and taken back by a no to the same card or a plain no.
    let mut c = Consent::default();
    c.terms(2, vec![800_000], vec![vec![800_000]], false, false);
    c.delivered(vec![800_000], true);
    c.theirs_answered(Some(true), "");
    assert_eq!((c.leave(), c.yes_amounts(), c.shown()), (Leave::Yes, vec![800_000], vec![800_000]));
    c.theirs_answered(Some(false), "");
    assert!(c.yes_amounts().is_empty());
    assert_eq!(c.leave(), Leave::No);
    // The copy for the result is the same record.
    assert_eq!(c.copy().events(), c.events());
}

/// A record kept in a file reads back as it was, entry by entry.
#[test]
fn by_record_a_kept_record_reads_back() {
    let mut pack = kept("visit_pa_2");
    let made = rejudge::record_from_questions(&serde_json::from_value(pack["errand"].clone()).unwrap());
    assert_eq!(made.leave(), Leave::Yes);
    assert!(matches!(made.events(), [Event::Offer { verdict: Verdict::AskOwner, .. }, Event::Asked { offer: Some(_), .. }, Event::Answer { reply: Reply::Yes, .. }]), "{:?}", made.events());
    pack["consent"] = json!([{"e": "offer", "turn": 0, "id": "q1", "numbers": [], "verdict": "ask_owner"}, {"e": "asked", "offer": "q1", "shows": [], "theirs": false}, {"e": "answer", "offer": "q1", "reply": "no", "yes": [], "named": []}]);
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record_leave")), ("need_owner", "No"), "the owner said no to the card: {r}");
    pack["consent"] = json!([{"e": "something else"}]);
    assert!(rejudge::again(&pack).is_err());
}
