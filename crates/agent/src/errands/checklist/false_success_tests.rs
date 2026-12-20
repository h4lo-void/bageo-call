// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! False confirmations found in review of the evidence rules, and more of the
//! same kind. Every line here is made up. Each case must leave the items it
//! watches unconfirmed; a few cases that must confirm sit at the end.

use super::*;
use crate::errands::checklist::{spec, Share, SpecId};
use serde_json::json;

fn lang(code: &str) -> Lang {
    Lang::parse_any(code).unwrap_or_else(|| panic!("{code}"))
}

fn val(text: &str, norm: Value) -> Val {
    Val { text: text.into(), norm }
}

/// restaurant.book: 16 Dec 19:00 for two, asked on the 15th.
fn book() -> Checklist {
    book_at(json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"}))
}

fn book_at(time: Value) -> Checklist {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    c.owner_frozen_at = "2026-12-15T09:00:00+08:00".into();
    c.item_mut("time").unwrap().set_owner(val("19:00", time), "task");
    c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
    c
}

/// §14.0: a bare 7 o'clock the owner gave, kept as both readings.
fn book_bare_seven() -> Checklist {
    book_at(json!({"h": 7, "m": 0, "ambiguous_ampm": true, "candidates": ["07:00", "19:00"]}))
}

fn cancel() -> Checklist {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "cancel" }).expect("restaurant.cancel"));
    c.item_mut("reference_no").unwrap().set_owner(val("AB123", json!("AB123")), "task");
    c
}

fn hold() -> Checklist {
    let spec_item = |id: &str, role: Role, ty: ValueType| ItemState { id: id.into(), role, share: Share::Normal, ty, ..ItemState::default() };
    let mut cake = spec_item("spec", Role::Request, ValueType::Text);
    cake.set_owner(val("草莓蛋糕", json!("草莓蛋糕")), "task");
    let mut c = Checklist { attempt: 1, items: vec![cake, spec_item("held", Role::Get, ValueType::Bool)], ..Checklist::default() };
    c.done.accept = vec![vec!["spec".into()]];
    c
}

fn info() -> Checklist {
    let get = |id: &str| ItemState { id: id.into(), role: Role::Get, share: Share::Normal, ty: ValueType::Text, ..ItemState::default() };
    Checklist { attempt: 1, items: vec![get("hours"), get("answer_1")], ..Checklist::default() }
}

/// `a:` the AI, `t:` them, `m:` a menu or recording.
fn lines(script: &[&'static str]) -> Vec<Line<'static>> {
    script
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (who, text) = match s.split_at(2) {
                ("a:", t) => (Side::Ai, t),
                ("t:", t) => (Side::Them, t),
                ("m:", t) => (Side::Menu, t),
                _ => panic!("{s}"),
            };
            Line { seq: i as u64 + 1, who, text }
        })
        .collect()
}

struct Case {
    name: &'static str,
    lang: &'static str,
    c: Checklist,
    script: &'static [&'static str],
    notes: Vec<Value>,
    watch: &'static [&'static str],
}

fn case(name: &'static str, lang: &'static str, c: Checklist, script: &'static [&'static str], watch: &'static [&'static str]) -> Case {
    Case { name, lang, c, script, notes: Vec::new(), watch }
}

const BOOKED: &[&str] = &["accepted", "time", "party"];

// Below: the system review of 2026-12-20 (report numbers in each name's comment).
// P is the plan, Y their yes.

const PLAN: &str = "a:Two people at 7 pm tomorrow, please.";
const YES: &str = "t:You're all set.";

/// restaurant.book for two adults and a child.
fn book_with_child() -> Checklist {
    let mut c = book();
    c.item_mut("party").unwrap().set_owner(val("2 adults and 1 child", json!({"adults": 2, "children": 1})), "task");
    c
}

/// #2, #3, #25: the count of people is read on its own, not out of the numbers
/// of the time and the day; two people is not two adults and a child.
#[test]
fn checklist_audit_party_uses_its_own_count() {
    for (code, plan, reply) in [
        ("en", PLAN, "t:You're all set for seven people."),
        ("zh-TW", "a:明天晚上七點兩位", "t:沒問題，七位幫您訂好了"),
        ("en", PLAN, "t:You're all set for 16 guests on December 16."),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:かしこまりました。19時、7名様でご予約を承りました。"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Heard, "{reply}");
        assert_eq!(st(&c, "alt_offer"), State::Heard, "{reply}");
    }
    for (code, plan, yes) in [
        ("en", "a:At 7 pm on February 2, please.", YES),
        ("en", PLAN, YES),
        ("en", "a:Two adults at 7 pm tomorrow, please.", YES),
        ("zh-TW", "a:明天晚上七點兩位", "t:好，沒問題，請問貴姓"),
    ] {
        let mut c = book_with_child();
        run(&mut c, &[plan, yes], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{plan}");
    }
    // The whole party said: as a whole, or its adults and its child.
    for (code, plan, yes) in [
        ("en", "a:Two adults and one child at 7 pm tomorrow, please.", YES),
        ("en", "a:A table for three at 7 pm tomorrow, please.", YES),
        ("zh-TW", "a:明天晚上七點兩大一小", "t:好，沒問題，請問貴姓"),
    ] {
        let mut c = book_with_child();
        run(&mut c, &[plan, yes], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{plan}");
        assert_eq!(c.item("party").unwrap().theirs.as_ref().unwrap().norm, json!({"adults": 2, "children": 1}));
    }
    // A count they changed after the yes takes it back.
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:So that's four people at 7 pm."], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    // #25: an owner count that did not read as a party is never held to.
    for norm in [Value::Null, json!(2), json!({"adults": 0}), json!({"adults": -2, "children": 2}), json!({"adults": 2, "children": null})] {
        let mut c = book();
        c.item_mut("party").unwrap().set_owner(val("2", norm.clone()), "answers");
        run(&mut c, &[PLAN, YES], "en");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{norm}");
    }
    // Still a yes: their own count is the owner's, and 7 is the hour.
    for (code, plan, reply) in [
        ("en", PLAN, "t:You're all set for two people at 7 pm."),
        ("zh-TW", "a:明天晚上七點兩位", "t:好，七點兩位幫您訂好了"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:かしこまりました。19時、2名様でご予約を承りました。"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
}

/// #4: an AI line that negates, takes back or gives an example of a plan puts none to them.
#[test]
fn checklist_audit_negative_or_example_ai_lines_are_not_offers() {
    for (code, plan, yes) in [
        ("zh-TW", "a:明天晚上七點兩位不要訂", "t:沒問題"),
        ("zh-TW", "a:明天晚上七點兩位不能訂", "t:好，沒問題，請問貴姓"),
        ("en", "a:We cannot do tomorrow at 7 pm for 2.", "t:No problem."),
        ("en", "a:For example, two people at 7 pm tomorrow.", YES),
        ("en", "a:Never mind, two people at 7 pm tomorrow.", YES),
    ] {
        for script in [vec![plan, yes], vec![PLAN, plan, yes]] {
            let mut c = book();
            run(&mut c, &script, code);
            assert_ne!(st(&c, "accepted"), State::Confirmed, "{script:?}");
        }
    }
    // Still plans: a "no" that is not about the plan, and a plain one.
    for (code, plan, yes) in [
        ("en", PLAN, YES),
        ("en", "a:No, two people at 7 pm tomorrow, please.", YES),
        ("en", "a:Two people at 7 pm tomorrow, no smoking section please.", YES),
        ("zh-TW", "a:明天晚上七點兩位，不用靠窗", "t:好，沒問題，請問貴姓"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, yes], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{plan}");
    }
}

/// #5, #6: their last word stands. A cancellation, a waitlist, a no to the
/// booked day or a corrected value after the yes takes it back.
#[test]
fn checklist_audit_last_shop_word_can_withdraw_confirmation() {
    for (line, state, alt) in [
        ("t:Actually, 8 pm instead.", State::Heard, State::Heard),
        ("t:Sorry, the reservation is cancelled.", State::Declined, State::Open),
        ("t:We have put you on the waiting list.", State::Heard, State::Open),
        ("t:No, tomorrow is impossible.", State::Heard, State::Open),
        ("t:Actually, it's a table for four.", State::Heard, State::Heard),
        ("t:Sorry, 7 pm is not available.", State::Heard, State::Open),
        ("t:Actually, yes, tomorrow at 7 pm.", State::Confirmed, State::Open),
        ("t:No parking is available.", State::Confirmed, State::Open),
        ("t:Actually, parking is free.", State::Confirmed, State::Open),
    ] {
        let mut c = book();
        run(&mut c, &[PLAN, YES, "a:Thank you very much.", line], "en");
        for id in BOOKED {
            assert_eq!(st(&c, id), state, "{id}: {line}");
        }
        assert_eq!(st(&c, "alt_offer"), alt, "{line}");
    }
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you very much.", "t:We have put you on the waiting list."], "en");
    assert_eq!(st(&c, "waitlist"), State::Heard);
    // The same in Chinese, and a cancellation as the first answer.
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:不好意思，您的訂位已取消"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Declined);
    let mut c = book();
    run(&mut c, &[PLAN, "t:Sorry, your booking has been cancelled."], "en");
    assert_eq!(st(&c, "accepted"), State::Declined);
    // A yes again after it: the last word stands.
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:Actually, 8 pm instead.", "a:Then two people at 7 pm tomorrow is not possible?", "t:Sorry, my mistake, 7 pm for two is fine, you're all set."], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

/// #7, #8: payment terms, walk-ins only and "can I check first" are no
/// unconditional yes; the terms wait on `deposit` for the owner.
#[test]
fn checklist_audit_conditions_precede_acceptance() {
    let mut c = book();
    let terms = "t:You're all set pending a deposit of USD 50 by noon, refundable until Friday.";
    run(&mut c, &[PLAN, terms], "en");
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    let deposit = c.item("deposit").unwrap();
    assert_eq!(deposit.state, State::Heard);
    assert_eq!(deposit.quote, &terms[2..]);
    assert_eq!(deposit.theirs.as_ref().unwrap().norm["amount"], "50");
    assert_eq!(deposit.theirs.as_ref().unwrap().norm["currency"], "USD");
    for reply in [
        "t:You're all set pending a deposit.",
        "t:No problem, we only accept walk-ins.",
        "t:No problem, can I check first?",
        "t:You're all set subject to availability.",
    ] {
        run(&mut c, &[PLAN, reply], "en");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:沒問題，不過要先付訂金"], "zh-TW");
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "deposit"), State::Heard);
    // Terms after the yes take it back, for the owner to decide.
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:Oh, we will need a deposit of USD 50 for that."], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert_eq!(st(&c, "deposit"), State::Heard);
    // Still a yes: asking the name is the next step, and "I'll check" before
    // a yes in the next turn waits for it.
    let mut c = book();
    run(&mut c, &[PLAN, "t:No problem, may I have your name?"], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "deposit"), State::Open);
    run(&mut c, &[PLAN, "t:Can I check first?", "a:OK.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

/// #9: an amount given before dialling agrees to nothing; the owner's yes
/// stands for the terms heard on this call only, not after a redial, a
/// "call again" or a follow-up.
#[test]
fn checklist_audit_deposit_consent_expires_with_terms_or_attempt() {
    let mut c = book();
    c.item_mut("deposit").unwrap().set_owner(val("USD 50", json!({"currency": "USD", "amount": "50"})), "answers");
    assert_eq!(st(&c, "deposit"), State::Open);
    let terms = "t:You're all set pending a deposit of USD 50 by noon.";
    run(&mut c, &[PLAN, terms], "en");
    c.item_mut("deposit").unwrap().set_owner(val("yes", json!("yes")), "ask_owner");
    assert_eq!(st(&c, "deposit"), State::Decided);
    run(&mut c, &[PLAN, terms], "en");
    assert_eq!(st(&c, "deposit"), State::Decided);
    let mut changed = c.clone();
    run(&mut changed, &[PLAN, terms, "a:Let me ask the owner.", "t:We require a deposit of USD 55."], "en");
    assert_eq!(st(&changed, "deposit"), State::Heard);
    for retry in [Checklist::begin_redial, Checklist::begin_retry] {
        let mut next = c.clone();
        retry(&mut next);
        assert_eq!(st(&next, "deposit"), State::Open);
        let d = next.item("deposit").unwrap();
        assert_eq!(d.owner.as_ref().unwrap().norm["amount"], "50");
        assert!(d.deposit_reply.is_none());
    }
    // A yes with no terms heard on this call agrees to nothing.
    let mut early = book();
    early.item_mut("deposit").unwrap().set_owner(val("yes", json!("yes")), "ask_owner");
    assert_eq!(st(&early, "deposit"), State::Open);
    // A follow-up starts with no yes; the amount the owner gave stays.
    let clock = crate::errands::CallClock::for_number_at(chrono::DateTime::parse_from_rfc3339("2026-12-15T09:00:00+08:00").unwrap(), "+886212345678", "tw");
    let follow = |prev: &Checklist| {
        let none = std::collections::BTreeMap::new();
        crate::errands::checklist::build_from_snapshot(
            prev,
            "明天晚上七點兩位",
            &none,
            &none,
            &crate::errands::checklist::OwnerFacts { name: "" },
            &clock,
            "+886212345678",
            "tw",
            lang("zh-TW"),
        )
    };
    let next = follow(&c);
    let d = next.item("deposit").unwrap();
    assert_eq!((d.state, d.deposit_reply.is_none()), (State::Open, true));
    assert_eq!(d.owner.as_ref().unwrap().norm["amount"], "50");
    // An errand saved by an earlier build kept the owner's yes as the value: not carried.
    let mut old = book();
    let d = old.item_mut("deposit").unwrap();
    d.owner = Some(val("yes", json!("yes")));
    d.owner_from = "ask_owner".into();
    d.state = State::Decided;
    let d = follow(&old).item("deposit").cloned().unwrap();
    assert_eq!((d.state, d.owner.is_none()), (State::Open, true));
    old.begin_retry();
    let d = old.item("deposit").unwrap();
    assert_eq!((d.state, d.owner.is_none()), (State::Open, true));
}

/// #10: a date said with its year is compared whole.
#[test]
fn checklist_audit_matches_explicit_year() {
    for line in ["a:Two people at 7 pm on 2027-12-16.", "a:Two people at 7 pm on December 16 2027."] {
        let mut c = book();
        run(&mut c, &[line, YES], "en");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{line}");
    }
    // Their own words with another year.
    let mut c = book();
    run(&mut c, &[PLAN, "t:You're all set for 2027-12-16."], "en");
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    for line in ["a:Two people at 7 pm on 2026-12-16.", "a:Two people at 7 pm on December 16.", PLAN] {
        let mut c = book();
        run(&mut c, &[line, YES], "en");
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{line}");
    }
}

/// #11, the evidence side: a bare hour's reading in a zone that skips or
/// repeats it is never confirmed, whether the parser checked each reading
/// (`readings`) or, in a value saved before it did, not at all.
#[test]
fn checklist_audit_checks_wall_time_after_selecting_candidate() {
    for (date, h, m, choices, line, state) in [
        ("2026-03-08", 2, 30, ["02:30", "14:30"], "a:Two people at 2:30 am on 2026-03-08.", State::Heard),
        ("2026-11-01", 1, 30, ["01:30", "13:30"], "a:Two people at 1:30 am on 2026-11-01.", State::Heard),
        ("2026-03-08", 2, 30, ["02:30", "14:30"], "a:Two people at 2:30 pm on 2026-03-08.", State::Confirmed),
    ] {
        let mut c = book_at(json!({"date": date, "h": h, "m": m, "ambiguous_ampm": true, "candidates": choices, "tz": "America/New_York"}));
        run(&mut c, &[line, YES], "en");
        assert_eq!(st(&c, "accepted"), state, "{line}");
        // The parser's readings, the morning one flagged.
        let reading = |t: &str, flagged: bool| {
            let mut r = json!({"local": format!("{date}T{t}"), "tz": "America/New_York"});
            if flagged {
                r["ambiguous"] = json!(true);
            }
            r
        };
        let checked = json!({
            "date": date, "h": h, "m": m, "ambiguous_ampm": true, "candidates": choices, "tz": "America/New_York", "ambiguous": true,
            "readings": [reading(choices[0], true), reading(choices[1], false)],
        });
        let mut c = book_at(checked);
        run(&mut c, &[line, YES], "en");
        assert_eq!(st(&c, "accepted"), state, "readings: {line}");
        if state == State::Confirmed {
            assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, reading(choices[1], false));
        }
    }
    // A reading not in the list, or a flag no reading explains: not sure.
    let odd = json!({"date": "2026-03-08", "h": 2, "m": 30, "ambiguous_ampm": true, "candidates": ["02:30", "14:30"], "tz": "America/New_York", "ambiguous": true,
        "readings": [{"local": "2026-03-08T02:30", "tz": "America/New_York"}, {"local": "2026-03-08T14:30", "tz": "America/New_York"}]});
    let mut c = book_at(odd);
    run(&mut c, &["a:Two people at 2:30 pm on 2026-03-08.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    // A zone without the change, the evening: still a yes.
    let mut c = book_at(json!({"date": "2026-12-16", "h": 7, "m": 0, "ambiguous_ampm": true, "candidates": ["07:00", "19:00"], "tz": "Asia/Taipei"}));
    run(&mut c, &[PLAN, YES], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

/// #33: a whole commitment said alone, and asking the phone number after an
/// OK, are a yes (§14.0); its negation and question are not.
#[test]
fn checklist_audit_short_commitment_and_phone_next_step() {
    for (reply, accepted) in [
        ("t:Confirmed.", true),
        ("t:Yes, confirmed.", true),
        ("t:OK, can I have your phone number?", true),
        ("t:Not confirmed.", false),
        ("t:Confirmed?", false),
        ("t:OK.", false),
        ("t:Can I have your phone number?", false),
        ("t:I'll tell you once it's confirmed.", false),
        ("t:It's not confirmed yet.", false),
    ] {
        let mut c = book();
        run(&mut c, &[PLAN, reply], "en");
        assert_eq!(st(&c, "accepted") == State::Confirmed, accepted, "{reply}");
    }
}

#[test]
fn checklist_audit_quotes_hide_private_values_before_save_and_in_history() {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).unwrap());
    c.owner_frozen_at = book().owner_frozen_at;
    c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    c.item_mut("item").unwrap().set_owner(val("dental", json!("dental")), "task");
    c.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "answers");
    let reply = "t:You're all set. That was ＳＹＮＴＨ ID 9K2.";
    run(&mut c, &["a:Dental tomorrow at 7 pm, please.", reply], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    let accepted = c.item("accepted").unwrap();
    assert!(!accepted.quote.contains("9K2"));
    assert!(!accepted.theirs.as_ref().unwrap().text.contains("9K2"));
    assert!(!format!("{c:?}").contains("9K2"));
    for seal_first in [false, true] {
        let mut saved = c.clone();
        // Evidence persisted by an earlier version before redaction.
        saved.item_mut("accepted").unwrap().quote = reply[2..].into();
        saved.item_mut("accepted").unwrap().theirs.as_mut().unwrap().text = reply[2..].into();
        if seal_first {
            saved.seal();
        }
        saved.begin_retry();
        assert!(!serde_json::to_string(&saved).unwrap().contains("9K2"));
    }
    run(&mut c, &["a:Dental tomorrow at 7 pm, please.", YES], "en");
    assert_eq!(c.item("accepted").unwrap().quote, &YES[2..]);
}

fn cases() -> Vec<Case> {
    let mut v = vec![
        // 1. The plan's values: day, part of the day, minutes, choices.
        case("zh morning seven for an evening seven", "zh-TW", book(), &["a:明天早上七點兩位", "t:好，沒問題"], BOOKED),
        case("zh morning seven, next step asked", "zh-TW", book(), &["a:明天早上七點兩位，麻煩幫我訂", "t:好，沒問題，請問貴姓"], BOOKED),
        case("zh wrong relative day", "zh-TW", book(), &["a:後天晚上七點兩位", "t:好，沒問題，請問貴姓"], BOOKED),
        case("zh wrong written day", "zh-TW", book(), &["a:12月17日晚上七點兩位", "t:好，沒問題"], BOOKED),
        case("zh 19:02", "zh-TW", book(), &["a:明天晚上19:02兩位", "t:好，沒問題"], BOOKED),
        case("zh both sevens, they take the morning", "zh-TW", book(), &["a:明天早上七點或晚上七點兩位都可以", "t:早上七點可以，請問貴姓"], BOOKED),
        case("zh only eight said", "zh-TW", book(), &["a:明天晚上八點兩位", "t:好，沒問題"], BOOKED),
        case("zh-CN morning seven", "zh-CN", book(), &["a:明天早上七点两位", "t:好的，没问题，请问贵姓"], BOOKED),
        case("en 7:02 pm", "en", book(), &["a:Two people tomorrow at 7:02 pm, please.", "t:No problem, you're all set."], BOOKED),
        case("en both sevens, they take the morning", "en", book(), &["a:A table for two tomorrow at 7 am or 7 pm, please.", "t:7 am works, you're all set."], BOOKED),
        case("en three people", "en", book(), &["a:A table for three at 7 pm tomorrow, please.", "t:You're all set."], BOOKED),
        case("ja morning", "ja", book(), &["a:明日の朝7時に2名で予約をお願いします", "t:かしこまりました。ご予約を承りました。"], BOOKED),
        case("ko morning", "ko", book(), &["a:내일 오전 7시에 두 명 예약 부탁드립니다", "t:네, 예약해 드렸습니다"], BOOKED),
        case("es morning", "es", book(), &["a:Una mesa para dos mañana a las 7 de la mañana", "t:Por supuesto, queda confirmada."], BOOKED),
        case("fr morning", "fr", book(), &["a:Une table pour deux demain à 7 heures du matin", "t:Pas de problème, votre table est réservée."], BOOKED),
        case("pt morning", "pt", book(), &["a:Uma mesa para duas pessoas amanhã às 7 da manhã", "t:Com certeza, está reservado."], BOOKED),
        case(
            "de halb acht is not eight",
            "de",
            book_at(json!({"local": "2026-12-16T20:00", "tz": "Europe/Berlin"})),
            &["a:Morgen um halb acht abends für zwei Personen, bitte", "t:Kein Problem, der Tisch ist reserviert."],
            BOOKED,
        ),
        // 2. A maybe, a waitlist, full words, a yes taken back.
        case("zh maybe", "zh-TW", book(), &["a:明天晚上七點兩位", "t:應該可以"], BOOKED),
        case("zh yes but waitlist", "zh-TW", book(), &["a:明天晚上七點兩位", "t:可以，不過要等候位"], BOOKED),
        case("zh yes then full that day", "zh-TW", book(), &["a:明天晚上七點兩位", "t:可以喔…啊抱歉那天客滿"], BOOKED),
        case("zh full that day, a turn later", "zh-TW", book(), &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:啊抱歉那天客滿"], BOOKED),
        case("zh corrected to the morning", "zh-TW", book(), &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:更正一下，是早上七點"], BOOKED),
        case("zh-CN maybe", "zh-CN", book(), &["a:明天晚上七点两位", "t:应该可以吧，请问贵姓"], BOOKED),
        case("en probably", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:Probably, yes, that works."], BOOKED),
        case("en if", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:No problem if you can come by 6:45."], BOOKED),
        case("en but a card", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:No problem, but we need a card to hold it."], BOOKED),
        case("zh but a deposit", "zh-TW", book(), &["a:明天晚上七點兩位", "t:沒問題，不過要先付訂金"], BOOKED),
        case("de maybe", "de", book(), &["a:Einen Tisch für zwei Personen morgen um 19 Uhr, bitte", "t:Vielleicht, das geht."], BOOKED),
        case("ja maybe", "ja", book(), &["a:明日の19時に2名で予約をお願いします", "t:たぶん大丈夫です。お名前をお願いします。"], BOOKED),
        case("ko maybe", "ko", book(), &["a:내일 저녁 7시에 두 명 예약 부탁드립니다", "t:아마 가능합니다"], BOOKED),
        case("es I think", "es", book(), &["a:Una mesa para dos mañana a las 7 de la tarde", "t:Creo que sí, por supuesto."], BOOKED),
        case("fr maybe", "fr", book(), &["a:Une table pour deux demain à 19 heures", "t:Peut-être, c'est possible."], BOOKED),
        case("pt I think", "pt", book(), &["a:Uma mesa para duas pessoas amanhã às 19 horas", "t:Acho que sim, sem problema."], BOOKED),
        case("ru probably", "ru", book(), &["a:Столик на 2 человека завтра на 19:00", "t:Наверное, забронировали вам столик"], BOOKED),
        // 3. Questions without punctuation, words that need the next step, ifs.
        case("en is it possible", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:Is it possible that works for you"], BOOKED),
        case("es podemos", "es", book(), &["a:Una mesa para dos mañana a las 7 de la tarde", "t:Podemos dejarla para dos a las siete"], BOOKED),
        case("ar sure alone", "ar", book(), &["a:طاولة لـ ٢ أشخاص غدا الساعة ٧ مساءً", "t:أكيد"], BOOKED),
        case("ar possible alone", "ar", book(), &["a:طاولة لـ ٢ أشخاص غدا الساعة ٧ مساءً", "t:ممكن"], BOOKED),
        case("th yes alone", "th", book(), &["a:ขอจองโต๊ะ 2 ที่ พรุ่งนี้ 19:00 น. ค่ะ", "t:ได้ค่ะ"], BOOKED),
        case("id yes if a table is free", "id", book(), &["a:Saya mau pesan meja untuk 2 orang besok jam 19.00", "t:Bisa kalau ada meja kosong"], BOOKED),
        case("id yes alone", "id", book(), &["a:Saya mau pesan meja untuk 2 orang besok jam 19.00", "t:Bisa"], BOOKED),
        case("ru of course alone", "ru", book(), &["a:Столик на 2 человека завтра на 19:00", "t:Конечно"], BOOKED),
        case("hi will be done", "hi", book(), &["a:कल शाम 7 बजे 2 लोगों के लिए टेबल बुक करना है", "t:हो जाएगा"], BOOKED),
        case("vi yes alone", "vi", book(), &["a:Cho tôi đặt bàn 2 người lúc 19 giờ tối ngày mai", "t:Dạ được"], BOOKED),
        // 4. The act and the booking named.
        case("cancel answered with a booking", "zh-TW", cancel(), &["a:請取消 AB123", "t:AB123 位子訂好了"], &["cancel_ok"]),
        case("cancel answered with a yes", "en", cancel(), &["a:Please cancel booking AB123", "t:Sure, AB123, you're all set."], &["cancel_ok"]),
        case("cancel of another booking", "zh-TW", cancel(), &["a:請取消 AB123", "t:好的，AB124 幫您取消了"], &["cancel_ok"]),
        case("hold answered with a yes", "zh-TW", hold(), &["a:請幫我留草莓蛋糕", "t:好，沒問題"], &["held", "spec"]),
        // 6. A menu said "no problem".
        case("zh menu", "zh-TW", book(), &["a:明天晚上七點兩位", "m:沒問題，訂位請按一"], BOOKED),
        // 8. The owner's bare seven: they too said no part of the day.
        case("zh bare seven both ways", "zh-TW", book_bare_seven(), &["a:你好，我想訂位", "t:七點兩位，幫您訂好了"], BOOKED),
    ];
    // 5. No word lists: a report on another item, and a maybe.
    let mut it = case("it maybe, reported as agreed", "it", book(), &["a:Un tavolo per 2 alle 19, per favore", "t:Forse 2 persone alle 19"], BOOKED);
    it.notes = vec![
        json!({"item": "party", "event": "they_agreed", "norm": "2", "their_words": "Forse 2 persone alle 19"}),
        json!({"item": "accepted", "event": "they_agreed", "their_words": "Forse 2 persone alle 19"}),
    ];
    v.push(it);
    let mut it = case("it plan without a commitment", "it", book(), &["a:Un tavolo per 2 alle 19, per favore", "t:2 persone alle 19, va bene"], BOOKED);
    it.notes = vec![json!({"item": "accepted", "event": "they_agreed", "their_words": "2 persone alle 19, va bene"})];
    v.push(it);
    // 7. Their question back is not an answer.
    let mut q = case("zh hours asked back", "zh-TW", info(), &["a:請問你們營業到幾點", "t:你問的是晚上十點嗎"], &[]);
    q.notes = vec![json!({"item": "hours", "event": "they_said", "value": "晚上十點", "their_words": "晚上十點"})];
    v.push(q);
    let mut q = case("en hours asked back", "en", info(), &["a:Until what time are you open?", "t:you mean ten pm"], &[]);
    q.notes = vec![json!({"item": "hours", "event": "they_said", "value": "22:00", "their_words": "ten pm"})];
    v.push(q);
    v
}

fn played(k: &mut Case) {
    let ls = lines(k.script);
    replay_lines(&mut k.c, &ls, lang(k.lang));
    for n in &k.notes {
        note(&mut k.c, 1, n, &ls, lang(k.lang));
    }
}

#[test]
fn checklist_evidence_false_success_none_confirm() {
    let mut all = cases();
    let mut bad = Vec::new();
    for k in &mut all {
        played(k);
        let wrong: Vec<&str> = k.watch.iter().copied().filter(|id| k.c.item(id).is_some_and(|i| i.state == State::Confirmed)).collect();
        if !wrong.is_empty() {
            bad.push(format!("{} [{}]: {wrong:?}", k.name, k.lang));
        }
        if k.name.contains("hours asked back") && k.c.item("hours").unwrap().state != State::Open {
            bad.push(format!("{} [{}]: hours heard", k.name, k.lang));
        }
    }
    assert!(bad.is_empty(), "{} of {} cases confirmed:\n{}", bad.len(), all.len(), bad.join("\n"));
    assert!(all.len() >= 34, "{}", all.len());
    let not_chinese = all.iter().filter(|k| !k.lang.starts_with("zh")).count();
    assert!(not_chinese * 2 > all.len(), "{not_chinese} of {}", all.len());
    for code in ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt", "ar", "ru", "th", "hi", "vi", "id"] {
        assert!(all.iter().any(|k| k.lang == code), "{code}");
    }
}

fn run(c: &mut Checklist, script: &[&'static str], code: &str) {
    replay_lines(c, &lines(script), lang(code));
}

fn st(c: &Checklist, id: &str) -> State {
    c.item(id).unwrap_or_else(|| panic!("{id}")).state
}

#[test]
fn checklist_evidence_false_success_values_are_theirs() {
    // The AI's own morning seven: a warning, and no 19:00 written as theirs.
    let mut c = book();
    run(&mut c, &["a:明天早上七點兩位", "t:好，沒問題"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert!(c.warnings.iter().any(|w| w.code == AI_OUT_OF_RANGE), "{:?}", c.warnings);
    let theirs = c.item("time").unwrap().theirs.as_ref().map(|v| v.norm.clone()).unwrap_or(Value::Null);
    assert!(!theirs.to_string().contains("19:00"), "{theirs}");
    // Only a time outside what the owner gave: an offer for the owner.
    let mut c = book();
    run(&mut c, &["a:明天晚上八點兩位", "t:好，沒問題"], "zh-TW");
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    assert!(c.warnings.iter().any(|w| w.code == AI_OUT_OF_RANGE && w.item == "time"));
    // Both sevens offered, they took the evening: that one, at 19:00.
    let mut c = book();
    run(&mut c, &["a:明天早上七點或晚上七點兩位都可以", "t:晚上七點可以，請問貴姓"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00");
    // Both offered and a bare yes: not one of them.
    let mut c = book();
    run(&mut c, &["a:明天早上七點或晚上七點兩位都可以", "t:可以，請問貴姓"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Heard);
    // German half past: 19:30 when the owner asked for it.
    let mut c = book_at(json!({"local": "2026-12-16T19:30", "tz": "Europe/Berlin"}));
    run(&mut c, &["a:Morgen um halb acht abends für zwei Personen, bitte", "t:Kein Problem, der Tisch ist reserviert."], "de");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:30");
}

#[test]
fn checklist_evidence_false_success_bare_hour_of_the_owner() {
    // §14.0: they said the evening seven themselves: confirmed, kept as 19:00.
    let mut c = book_bare_seven();
    run(&mut c, &["a:你好，我想訂位", "t:晚上七點兩位，幫您訂好了"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "time"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, json!("19:00"));
    // The AI said the evening, they took it.
    let mut c = book_bare_seven();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓"], "zh-TW");
    assert_eq!(st(&c, "time"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, json!("19:00"));
    // In English too, and the morning one.
    let mut c = book_bare_seven();
    run(&mut c, &["a:A table for two tomorrow at 7 am, please.", "t:No problem, you're all set."], "en");
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, json!("07:00"));
}

#[test]
fn checklist_evidence_false_success_parsed_bare_hour() {
    // The parser's own reading of the owner's "明天七點": both readings, a day.
    let owner = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(9, 0, 0).unwrap().and_utc().fixed_offset();
    let dest = Destination::from_clock(&crate::errands::CallClock { owner, theirs: None, day_unknown: false }, "", "");
    let v = parse::parse_value(ValueType::Datetime, "明天七點", lang("zh-TW"), &dest);
    assert_eq!(v.norm["ambiguous_ampm"], json!(true), "{}", v.norm);
    let mut c = book_at(v.norm.clone());
    run(&mut c, &["a:你好，我想訂位", "t:明天七點兩位，幫您訂好了"], "zh-TW");
    assert_ne!(st(&c, "time"), State::Confirmed);
    let mut c = book_at(v.norm.clone());
    run(&mut c, &["a:你好，我想訂位", "t:後天晚上七點兩位，幫您訂好了"], "zh-TW");
    assert_ne!(st(&c, "time"), State::Confirmed);
    let mut c = book_at(v.norm);
    run(&mut c, &["a:你好，我想訂位", "t:明天晚上七點兩位，幫您訂好了"], "zh-TW");
    assert_eq!(st(&c, "time"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00");
}

#[test]
fn checklist_evidence_false_success_taken_back() {
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:啊抱歉那天客滿"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Declined);
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:更正一下，是早上七點"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:可以喔…啊抱歉那天客滿"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Declined);
}

#[test]
fn checklist_evidence_false_success_answers_are_where_they_say() {
    // A value not in their words keeps their words, not the report.
    let mut c = info();
    let ls = lines(&["a:請問你們營業到幾點", "t:我們營業到晚上十點"]);
    note(&mut c, 1, &json!({"item": "hours", "event": "they_said", "value": "until 23:00", "their_words": "我們營業到晚上十點"}), &ls, lang("zh-TW"));
    assert_eq!(st(&c, "hours"), State::Heard);
    let theirs = c.item("hours").unwrap().theirs.clone().unwrap();
    assert_ne!(theirs.text, "until 23:00");
    assert!(theirs.norm.is_null());
}

#[test]
fn checklist_evidence_false_success_private_notes() {
    // Plan §14.0: an ID number or a birth date never sits in `notes` in the clear.
    let mut c = book();
    c.items.push(ItemState { id: "id_number".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Ref, ..ItemState::default() });
    c.items.push(ItemState { id: "birth_date".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Date, ..ItemState::default() });
    c.item_mut("id_number").unwrap().set_owner(val("Z000000001", json!("Z000000001")), "answers");
    let ls = lines(&["t:請問身分證字號？", "a:Z000000001"]);
    note(&mut c, 1, &json!({"item": "id_number", "event": "i_gave", "value": "Z000000001", "norm": "Z000000001"}), &ls, lang("zh-TW"));
    note(&mut c, 1, &json!({"item": "birth_date", "event": "they_asked", "value": "1990-01-02", "their_words": "生日是1990-01-02嗎"}), &ls, lang("zh-TW"));
    assert_eq!(st(&c, "id_number"), State::Told, "used once before it is dropped");
    let notes = serde_json::to_string(&c.notes).unwrap();
    assert!(!notes.contains("Z000000001") && !notes.contains("1990-01-02"), "{notes}");
    // Read again: still told, and still nothing in the clear.
    replay_lines(&mut c, &ls, lang("zh-TW"));
    assert_eq!(st(&c, "id_number"), State::Told);
    // Other reports keep their words.
    note(&mut c, 1, &json!({"item": "booking_ref", "event": "they_said", "value": "XY77", "their_words": "XY77"}), &ls, lang("zh-TW"));
    assert!(serde_json::to_string(&c.notes).unwrap().contains("XY77"));
    // A private value reported under another item is dropped too.
    c.items.push(ItemState { id: "address".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Text, ..ItemState::default() });
    c.item_mut("address").unwrap().set_owner(val("測試市範例路 1 號", json!("測試市範例路 1 號")), "answers");
    note(&mut c, 1, &json!({"item": "booking_ref", "event": "they_said", "value": "Z000000001", "norm": "z000000001"}), &ls, lang("zh-TW"));
    note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "地址是測試市範例路1號對嗎"}), &ls, lang("zh-TW"));
    let notes = serde_json::to_string(&c.notes).unwrap();
    assert!(!notes.contains("Z000000001") && !notes.contains("z000000001") && !notes.contains("範例路"), "{notes}");
}

#[test]
fn checklist_evidence_false_success_second_review() {
    let en = lang("en");
    let zh = lang("zh-TW");
    let run = |mut c: Checklist, script: &[&'static str], l: Lang| {
        replay_lines(&mut c, &lines(script), l);
        c
    };
    // A spoken hour with "in the morning" after it is a time.
    for t in ["t:I've booked you for seven in the morning", "t:I've booked you for 7 in the morning"] {
        let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", t], en);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{t}");
    }
    // A question that goes on after "or", with no question mark.
    let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:So you're booked for tomorrow at 19:00 or did you want a different day"], en);
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    // Keeping a cake aside is not a booking.
    let c = run(book(), &["a:明天晚上七點兩位", "t:蛋糕已經幫您留好"], zh);
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    // §14.0: a bare "好", "OK" is heard.
    assert_eq!(st(&run(book(), &["a:明天晚上七點兩位", "t:好"], zh), "accepted"), State::Heard);
    assert_eq!(st(&run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:OK"], en), "accepted"), State::Heard);
    // "Okay" and the next question as two finished lines of one turn: a yes.
    let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:Okay", "t:May I have your name?"], en);
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    // Their own offer before the AI put a whole plan.
    let c = run(book(), &["a:Hi, I'd like to book a table.", "t:How about 19:40 tomorrow for two"], en);
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    // Still a yes: the same time in the evening, said in words.
    let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:I've booked you for seven in the evening"], en);
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

// Below: the call-end read with the lines kept during the call (new `replay`).

#[test]
fn checklist_evidence_false_success_replay_keeps_the_menu() {
    let mut c = book();
    let ls = lines(&["a:明天晚上七點兩位", "m:沒問題，訂位請按一", "t:"]);
    replay(&mut c, &ls, lang("zh-TW"));
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    let ls = lines(&["a:明天晚上七點兩位", "m:沒問題，訂位請按一", "t:好，沒問題，請問貴姓"]);
    replay(&mut c, &ls, lang("zh-TW"));
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

// Below: the second review of 2026-12-20 (its table numbers in each comment).

/// restaurant.book for `party` (a party norm), its words `text`.
fn book_for(text: &str, party: Value) -> Checklist {
    let mut c = book();
    c.item_mut("party").unwrap().set_owner(val(text, party), "task");
    c
}

/// #2, #3: people counted any way they are said: "table for seven", "party
/// of 7", "one person", only the adults of a party with a child.
#[test]
fn checklist_audit_ev_counts_said_any_way() {
    for reply in ["t:You're all set, table for seven at 7 pm.", "t:You're all set for a party of 7.", "t:You're all set for one person."] {
        let mut c = book();
        run(&mut c, &[PLAN, reply], "en");
        assert_eq!(st(&c, "accepted"), State::Heard, "{reply}");
        assert_eq!(st(&c, "alt_offer"), State::Heard, "{reply}");
    }
    for (code, plan, reply) in [
        ("en", "a:Two adults and one child at 7 pm tomorrow, please.", "t:You're all set for two adults."),
        ("ja", "a:明日の19時に大人2名、子供1名で予約をお願いします", "t:ご予約を承りました。大人2名様ですね。"),
        ("en", "a:Two adults and one child at 7 pm tomorrow, please.", "t:You're all set, table for two."),
    ] {
        let mut c = book_with_child();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Heard, "{reply}");
        assert!(c.item("party").unwrap().theirs.as_ref().is_none_or(|v| v.norm.is_null()), "{reply}");
    }
    // Still a yes: the whole party said back, however it is counted.
    for (code, plan, reply) in [
        ("en", "a:Two adults and one child at 7 pm tomorrow, please.", "t:You're all set for two adults and one child."),
        ("ja", "a:明日の19時に大人2名、子供1名で予約をお願いします", "t:ご予約を承りました。大人2名様、子供1名様ですね。"),
        ("zh-TW", "a:明天晚上七點兩位大人一位小孩", "t:好，沒問題，請問貴姓"),
        ("zh-TW", "a:明天晚上七點兩個大人一個小孩", "t:好，沒問題，請問貴姓"),
        ("en", "a:Two adults and a child at 7 pm tomorrow, please.", YES),
    ] {
        let mut c = book_with_child();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{plan} / {reply}");
        assert!(c.warnings.is_empty(), "{plan}: {:?}", c.warnings);
    }
    for reply in ["t:You're all set, table for two at 7 pm.", "t:You're all set for a party of 2.", "t:You're all set, we'll have a child seat ready."] {
        let mut c = book();
        run(&mut c, &[PLAN, reply], "en");
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
    let mut c = book_for("1", json!({"adults": 1}));
    run(&mut c, &["a:One person at 7 pm tomorrow, please.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    let mut c = book_for("2 children", json!({"adults": 0, "children": 2}));
    run(&mut c, &["a:Two children at 7 pm tomorrow, please.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

/// #5 and the rule after it: once they said yes, another time, day or count
/// they say takes it back, with or without "actually". The same values said
/// again, or a time that is not the booking's, do not.
#[test]
fn checklist_audit_ev_another_value_after_the_yes_takes_it_back() {
    for (code, script) in [
        ("en", vec![PLAN, YES, "a:Thank you.", "t:So that's two people at 8 pm."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Actually, table for seven instead."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:So we'll see you on December 17 at 7 pm."]),
        ("zh-TW", vec!["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:謝謝", "t:那幫您改成八點兩位喔"]),
        ("ja", vec!["a:明日の19時に2名で予約をお願いします", "t:かしこまりました。19時、2名様でご予約を承りました。", "a:ありがとうございます", "t:それでは20時、2名様でお待ちしております。"]),
    ] {
        let mut c = book();
        run(&mut c, &script, code);
        for id in BOOKED {
            assert_eq!(st(&c, id), State::Heard, "{id}: {script:?}");
        }
        assert_eq!(st(&c, "alt_offer"), State::Heard, "{script:?}");
    }
    for (code, script) in [
        ("en", vec![PLAN, YES, "a:Thank you.", "t:So that's two people at 7 pm."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Actually, we close at 11."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Actually, we hold tables for 15 minutes."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Actually, we're on the 3rd floor."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Actually, we have a 90-minute dining limit."]),
        ("en", vec![PLAN, "t:You're all set, we close at 11."]),
        ("zh-TW", vec!["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:謝謝", "t:對了，我們十點打烊喔"]),
        ("ja", vec!["a:明日の19時に2名で予約をお願いします", "t:かしこまりました。19時、2名様でご予約を承りました。", "a:ありがとうございます", "t:それでは19時、2名様でお待ちしております。"]),
        ("ja", vec!["a:明日の19時に2名で予約をお願いします", "t:かしこまりました。19時、2名様でご予約を承りました。", "a:ありがとうございます", "t:ラストオーダーは21時です。"]),
    ] {
        let mut c = book();
        run(&mut c, &script, code);
        for id in BOOKED {
            assert_eq!(st(&c, id), State::Confirmed, "{id}: {script:?}");
        }
        assert_eq!(st(&c, "alt_offer"), State::Open, "{script:?}");
    }
}

/// #6: a cancellation after the yes is declined; closed that day is heard.
#[test]
fn checklist_audit_ev_cancelled_or_closed_after_the_yes() {
    for (code, script, state) in [
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Sorry, we have to cancel your reservation."], State::Declined),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Sorry, we're closed tomorrow."], State::Heard),
        ("zh-TW", vec!["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:謝謝", "t:不好意思，剛才的訂位先幫您取消了。"], State::Declined),
        (
            "ja",
            vec!["a:明日の19時に2名で予約をお願いします", "t:かしこまりました。19時、2名様でご予約を承りました。", "a:ありがとうございます", "t:申し訳ございません、先ほどのご予約はキャンセルとさせていただきます。"],
            State::Declined,
        ),
    ] {
        let mut c = book();
        run(&mut c, &script, code);
        assert_eq!(st(&c, "accepted"), state, "{script:?}");
    }
    // How to cancel is no cancellation.
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:If you need to cancel your reservation, just call us."], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

/// #7, #8: payment terms in any words (a card, a link, an amount), walk-ins
/// only, first come first served and "let me check first" are no yes; terms
/// with an amount wait on `deposit`, not as another offer.
#[test]
fn checklist_audit_ev_payment_terms_and_checks() {
    for (code, plan, reply) in [
        ("en", PLAN, "t:You're all set, we'll just need a credit card to hold the table."),
        ("zh-TW", "a:明天晚上七點兩位", "t:幫您訂好了，會寄訂金連結給您"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:ご予約を承りました。事前にクレジットカードの登録が必要です。"),
        ("en", PLAN, "t:You're all set, we need a $50 deposit."),
        ("zh-TW", "a:明天晚上七點兩位", "t:好，每位要收500元訂金喔"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:かしこまりました。3000円のデポジットをお願いします。"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
        assert_eq!(st(&c, "deposit"), State::Heard, "{reply}");
        assert_eq!(st(&c, "alt_offer"), State::Open, "{reply}");
    }
    for (code, plan, reply) in [
        ("en", PLAN, "t:No problem, first come first served."),
        ("en", PLAN, "t:No problem, can I look at the book first?"),
        ("zh-TW", "a:明天晚上七點兩位", "t:沒問題，我先幫您看一下"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:問題ございません。先に確認してもよろしいですか。"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:当日直接お越しください。"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
    // After the yes: a restriction takes it back; "let me check" too, until their next yes.
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:Oh, tomorrow is first come first served."], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:Hmm, let me double-check the book."], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    run(&mut c, &[PLAN, YES, "a:Thank you.", "t:Hmm, let me double-check the book.", "a:OK.", "t:Yes, you're all set."], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    // Still a yes, and no payment terms.
    for (code, plan, reply) in [("en", PLAN, "t:You're all set, may I have your name?"), ("zh-TW", "a:明天晚上七點兩位", "t:好，沒問題，請問貴姓")] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{reply}");
        assert_eq!(st(&c, "deposit"), State::Open, "{reply}");
    }
    let mut c = book();
    run(&mut c, &[PLAN, YES, "a:Do you need a deposit?", "t:No, we don't need a deposit."], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "deposit"), State::Open);
}

/// #9 and the third judgement: terms the owner said yes to, once the AI took
/// them up, are no new condition when they are said again; other terms are.
#[test]
fn checklist_audit_ev_agreed_terms_said_again() {
    const TERMS: &str = "t:You're all set pending a deposit of USD 50 by noon.";
    let agreed = |answer: &str| {
        let mut c = book();
        run(&mut c, &[PLAN, TERMS], "en");
        c.item_mut("deposit").unwrap().set_owner(val(answer, json!(answer)), "ask_owner");
        assert_eq!(st(&c, "deposit"), State::Decided);
        c
    };
    for script in [
        vec![PLAN, TERMS, "a:The USD 50 deposit is fine, two people at 7 pm tomorrow, please.", YES],
        vec![PLAN, TERMS, "a:Yes, the USD 50 deposit is fine.", YES],
        vec![PLAN, TERMS, "a:The deposit is fine.", "t:You're all set, we'll send a link for the deposit of USD 50."],
        vec![PLAN, TERMS, "a:The deposit is fine.", YES, "a:Thank you.", "t:Just a reminder, we require a deposit of USD 50."],
    ] {
        let mut c = agreed("yes");
        run(&mut c, &script, "en");
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{script:?}");
        assert_eq!(st(&c, "deposit"), State::Decided, "{script:?}");
        assert!(c.warnings.is_empty(), "{script:?}: {:?}", c.warnings);
    }
    // Before the AI took the terms up, other terms, or the owner said no: no yes.
    for (answer, script) in [
        ("yes", vec![PLAN, TERMS]),
        ("yes", vec![PLAN, TERMS, "a:The deposit is fine.", "t:You're all set, the deposit is USD 80."]),
        ("no", vec![PLAN, TERMS, "a:The deposit is fine.", "t:You're all set, we'll send a link for the deposit of USD 50."]),
    ] {
        let mut c = agreed(answer);
        run(&mut c, &script, "en");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{answer}: {script:?}");
    }
}

/// #33: a commitment asked back is none; short commitments and the next step
/// asked in other common words are.
#[test]
fn checklist_audit_ev_tag_questions_and_short_commitments() {
    for (code, plan, reply) in [
        ("en", PLAN, "t:It's confirmed, right?"),
        ("en", PLAN, "t:Confirmed, right?"),
        ("zh-TW", "a:明天晚上七點兩位", "t:已確認，對嗎？"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
    let mut c = book();
    run(&mut c, &[PLAN, "t:Confirmed for 8 pm."], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    for (code, plan, reply) in [
        ("en", PLAN, "t:Yes confirmed"),
        ("en", PLAN, "t:Confirmed for 7 pm."),
        ("en", PLAN, "t:OK, what's your phone number?"),
        ("en", PLAN, "t:OK, can I have your name?"),
        ("zh-TW", "a:明天晚上七點兩位", "t:訂好了喔"),
        ("zh-TW", "a:明天晚上七點兩位", "t:好的，麻煩留一下電話"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:予約確定です。"),
        ("ja", "a:明日の19時に2名で予約をお願いします", "t:かしこまりました。お名前を教えていただけますか。"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
}

/// #4: an AI line that takes the plan back puts none; one with a wish that
/// has "no" or "not" in it still puts one.
#[test]
fn checklist_audit_ev_ai_lines_taken_back_or_with_wishes() {
    for (code, plan, reply) in [
        ("en", "a:Please disregard two people at 7 pm tomorrow.", YES),
        ("ja", "a:明日の19時に2名はやっぱりやめます。", "t:問題ございません。"),
        ("en", "a:Two people at 7 pm tomorrow is not possible then?", YES),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{plan}");
    }
    for (code, plan, reply) in [
        ("en", "a:Two people at 7 pm tomorrow with no smoking please.", YES),
        ("en", "a:Table for two at 7 pm tomorrow not near the door please.", YES),
        ("zh-TW", "a:明天晚上七點兩位不要靠窗", "t:好，沒問題，請問貴姓"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{plan}");
    }
}

/// #11 and the first judgement: a late hour is held back only where the
/// zone's clocks skip or repeat it that day, whether or not the parser kept
/// its readings; a time of the owner's range that is neither reading is
/// checked the same way.
#[test]
fn checklist_audit_ev_late_hours_only_held_back_when_clocks_change() {
    let bare = |date: &str, h: u32, m: u32, tz: &str| {
        let t = |hh: u32| format!("{hh:02}:{m:02}");
        json!({"date": date, "h": h, "m": m, "ambiguous_ampm": true, "candidates": [t(h), t(h + 12)], "tz": tz})
    };
    for (code, owner, script) in [
        ("zh-TW", bare("2026-12-16", 10, 30, "Asia/Taipei"), ["a:明天晚上十點半兩位", "t:好，沒問題，請問貴姓"]),
        ("zh-TW", bare("2026-12-16", 1, 0, "Asia/Taipei"), ["a:明天凌晨一點兩位", "t:好，沒問題，請問貴姓"]),
        ("ja", bare("2026-12-16", 11, 0, "Asia/Tokyo"), ["a:明日の夜11時に2名で予約をお願いします", "t:かしこまりました。ご予約を承りました。"]),
        ("en", bare("2026-12-16", 10, 0, "America/New_York"), ["a:Two people at 10 pm tomorrow, please.", YES]),
        ("en", bare("2026-12-16", 1, 30, "America/New_York"), ["a:Two people at 1:30 am tomorrow, please.", YES]),
    ] {
        let mut c = book_at(owner);
        run(&mut c, &script, code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{script:?}");
    }
    // The day the clocks change, at the hour they skip or repeat: heard.
    for (date, h, m, line) in [("2026-03-08", 2, 30, "a:Two people at 2:30 am on 2026-03-08."), ("2026-11-01", 1, 30, "a:Two people at 1:30 am on 2026-11-01.")] {
        let mut c = book_at(bare(date, h, m, "America/New_York"));
        run(&mut c, &[line, YES], "en");
        assert_eq!(st(&c, "accepted"), State::Heard, "{line}");
    }
    // Readings of 7 and a range of the evening: 7:30 pm is in the range and is no changed hour.
    let reading = |local: &str, flagged: bool| {
        let mut r = json!({"local": local, "tz": "America/New_York"});
        if flagged {
            r["ambiguous"] = json!(true);
        }
        r
    };
    let range = |from: &str, to: &str| {
        val("range", json!({"from": {"local": from, "tz": "America/New_York"}, "to": {"local": to, "tz": "America/New_York"}}))
    };
    let mut c = book_at(json!({"date": "2026-12-16", "h": 7, "m": 0, "ambiguous_ampm": true, "candidates": ["07:00", "19:00"], "tz": "America/New_York",
        "readings": [reading("2026-12-16T07:00", false), reading("2026-12-16T19:00", false)]}));
    c.item_mut("time").unwrap().range = Some(range("2026-12-16T19:00", "2026-12-16T20:00"));
    run(&mut c, &["a:Two people at 7:30 pm tomorrow, please.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    let mut c = book_at(json!({"date": "2026-03-08", "h": 2, "m": 30, "ambiguous_ampm": true, "candidates": ["02:30", "14:30"], "tz": "America/New_York", "ambiguous": true,
        "readings": [reading("2026-03-08T02:30", true), reading("2026-03-08T14:30", false)]}));
    c.item_mut("time").unwrap().range = Some(range("2026-03-08T02:00", "2026-03-08T03:00"));
    run(&mut c, &["a:Two people at 2:45 am on 2026-03-08.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
}

/// #1: a date given for this errand said another way, and a value of three
/// letters or of three CJK characters, are hidden in every quote and value,
/// before saving, after sealing and in an earlier attempt. A longer word with
/// the short value in it is not.
#[test]
fn checklist_audit_ev_private_values_said_another_way() {
    let clinic = || {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).unwrap());
        c.owner_frozen_at = book().owner_frozen_at;
        c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
        c.item_mut("item").unwrap().set_owner(val("dental", json!("dental")), "task");
        c
    };
    let clear = |c: &Checklist, secret: &[&str]| {
        let mut all = vec![serde_json::to_string(c).unwrap(), format!("{c:?}")];
        for seal_first in [false, true] {
            let mut next = c.clone();
            if seal_first {
                next.seal();
            }
            next.begin_retry();
            all.push(serde_json::to_string(&next).unwrap());
        }
        let words: Vec<String> = c.items.iter().filter(|i| !c.private_item(&i.id)).flat_map(|i| [i.quote.clone(), format!("{:?}", i.theirs)]).collect();
        // all[0] is the errand before it is over: the owner's own value is still there.
        secret.iter().all(|s| words.iter().all(|w| !w.contains(s)) && all[1..].iter().all(|j| !j.contains(s)))
    };
    let mut born = clinic();
    assert!(born.private_item("birth_date"));
    born.item_mut("birth_date").unwrap().set_owner(val("1990-05-12", json!("1990-05-12")), "answers");
    for (code, reply) in [
        ("en", "t:You're all set. Birth date May 12, 1990 noted."),
        ("en", "t:You're all set. That's 12 May 1990."),
        ("ja", "t:ご予約を承りました。生年月日は1990年5月12日ですね。"),
        ("zh-TW", "t:幫您訂好了，生日是民國79年5月12日"),
        ("zh-TW", "t:幫您訂好了，生日是1990/5/12"),
    ] {
        let mut c = born.clone();
        run(&mut c, &["a:Dental tomorrow at 7 pm, please.", reply], code);
        assert!(c.items.iter().any(|i| i.quote_seq == 2), "{reply}: nothing kept to check");
        assert!(clear(&c, &["1990", "79年", "May 12", "12 May", "5月12日"]), "{reply}");
    }
    let mut c = clinic();
    c.item_mut("id_number").unwrap().set_owner(val("A12", json!("A12")), "answers");
    run(&mut c, &["a:Dental tomorrow at 7 pm, please.", "t:You're all set, patient ID A12."], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert!(clear(&c, &["A12"]));
    // "A123" is another word: kept.
    run(&mut c, &["a:Dental tomorrow at 7 pm, please.", "t:You're all set, room A123."], "en");
    assert_eq!(c.item("accepted").unwrap().quote, "You're all set, room A123.");
    let mut c = book();
    c.items.push(ItemState { id: "address".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Address, ..ItemState::default() });
    c.item_mut("address").unwrap().set_owner(val("忠孝路", json!("忠孝路")), "answers");
    run(&mut c, &["a:明天晚上七點兩位", "t:沒問題，忠孝路幫您訂好了"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert!(clear(&c, &["忠孝路"]));
}

// Below: the third review of 2026-12-20 (its finding and table numbers in each comment).

/// P1-1, 1b, 1c, 2a, 2b: "三個人", "reservation for 7", "down for 4" and "7
/// pm for one" count people; two people is not two adults and a child. "for
/// 7" alone may be the hour, and "a child seat" counts nobody (P2-4).
#[test]
fn checklist_audit_ev3_counts_in_more_words() {
    for (code, plan, reply) in [
        ("en", PLAN, "t:You're all set, reservation for 7 at 7 pm."),
        ("en", PLAN, "t:You're all set, 7 pm for one."),
        ("zh-TW", "a:明天晚上七點兩位", "t:好，沒問題，三個人幫您訂好了"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
        assert_eq!(st(&c, "alt_offer"), State::Heard, "{reply}");
    }
    let mut c = book_with_child();
    run(&mut c, &["a:明天晚上七點兩位大人一位小孩", "t:好，沒問題，兩個人幫您訂好了"], "zh-TW");
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    assert_ne!(st(&c, "party"), State::Confirmed);
    for (code, script) in [
        ("zh-TW", vec!["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:那明天晚上七點三個人喔"]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:We have you down for 4 at 7 pm."]),
    ] {
        let mut c = book();
        run(&mut c, &script, code);
        for id in BOOKED {
            assert_eq!(st(&c, id), State::Heard, "{id}: {script:?}");
        }
        assert_eq!(st(&c, "alt_offer"), State::Heard, "{script:?}");
    }
    // Still a yes: the owner's count said these ways, the hour said after "for", a child seat.
    for (code, script) in [
        ("zh-TW", vec!["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:那明天晚上七點兩個人，等您喔"]),
        ("zh-TW", vec!["a:明天晚上七點兩位", "t:好，沒問題，兩個人幫您訂好了"]),
        ("en", vec![PLAN, "t:You're all set, reservation for 2 at 7 pm."]),
        ("en", vec![PLAN, "t:You're all set, 7 pm for two."]),
        ("en", vec![PLAN, "t:You're all set for 7."]),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:We have you down for 2 at 7 pm."]),
        ("en", vec![PLAN, "t:You're all set, table for two, we'll have a child seat ready."]),
    ] {
        let mut c = book();
        run(&mut c, &script, code);
        for id in BOOKED {
            assert_eq!(st(&c, id), State::Confirmed, "{id}: {script:?}");
        }
        assert_eq!(st(&c, "alt_offer"), State::Open, "{script:?}");
    }
    let mut c = book_with_child();
    run(&mut c, &["a:明天晚上七點兩位大人一位小孩", "t:好，沒問題，兩位大人一位小孩幫您訂好了"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

/// The owner said yes to USD 50 and the AI was asked about it.
fn agreed_to_fifty() -> Checklist {
    let mut c = book();
    run(&mut c, &[PLAN, TERMS_FIFTY], "en");
    c.item_mut("deposit").unwrap().set_owner(val("yes", json!("yes")), "ask_owner");
    assert_eq!(st(&c, "deposit"), State::Decided);
    c
}

const TERMS_FIFTY: &str = "t:You're all set pending a deposit of USD 50 by noon.";

/// P1-3, P1-4: the AI going to ask the owner takes no terms up; terms said
/// again with another amount (to the cent), an amount not read, or a new
/// kind of term (in full, a fee, a card on file) are new terms.
#[test]
fn checklist_audit_ev3_terms_said_again_are_held_to_what_was_agreed() {
    let mut c = agreed_to_fifty();
    run(&mut c, &[PLAN, TERMS_FIFTY, "a:Let me ask the owner about the USD 50 deposit.", "t:No problem, let me know."], "en");
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    for later in [
        "t:You're all set for 7 pm, the deposit is $80.",
        "t:You're all set, the deposit is eighty dollars.",
        "t:You're all set, the deposit is USD 50.50.",
        "t:You're all set, we just need prepayment in full of the USD 50 deposit right now.",
        "t:You're all set, we keep a card on file for a cancellation fee.",
    ] {
        let mut c = agreed_to_fifty();
        run(&mut c, &[PLAN, TERMS_FIFTY, "a:The USD 50 deposit is fine.", later], "en");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{later}");
        assert_eq!(st(&c, "deposit"), State::Heard, "{later}");
    }
    // Still a yes: the same terms, once the AI said it agrees.
    for (ai, later) in [
        ("a:The USD 50 deposit is fine.", "t:You're all set, the deposit is USD 50."),
        ("a:OK, we accept the USD 50 deposit.", "t:You're all set, the deposit is USD 50.00."),
    ] {
        let mut c = agreed_to_fifty();
        run(&mut c, &[PLAN, TERMS_FIFTY, ai, later], "en");
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{ai} / {later}");
        assert_eq!(st(&c, "deposit"), State::Decided, "{ai} / {later}");
    }
    // In Chinese: 800 after 500 is other terms; 500 again is not.
    let zh = |later: &'static str| {
        let mut c = book();
        let script = ["a:明天晚上七點兩位", "t:好，訂金500元喔"];
        run(&mut c, &script, "zh-TW");
        c.item_mut("deposit").unwrap().set_owner(val("可以", json!("可以")), "ask_owner");
        run(&mut c, &[script[0], script[1], "a:好的，訂金500元沒問題", later], "zh-TW");
        c
    };
    let c = zh("t:明天7點幫您訂好了，訂金是800塊");
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    let c = zh("t:好，幫您訂好了，訂金500元");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "deposit"), State::Decided);
    // The amount is compared to the cent.
    let terms = |amount: &str| val("deposit", json!({"amount": amount, "currency": "USD"}));
    assert!(same_terms(&terms("50"), &terms("50.00")));
    assert!(!same_terms(&terms("50.00"), &terms("50.99")));
    assert!(!same_terms(&terms("50"), &val("deposit", Value::Null)));
    assert!(same_terms(&val("deposit", Value::Null), &val("deposit", Value::Null)));
}

/// P1-7, the card said for paying there: no deposit needed is no term, and
/// does not take the yes back; a card asked for first still is one.
#[test]
fn checklist_audit_ev3_no_deposit_is_no_term() {
    for reply in ["t:不用訂金喔", "t:免訂金", "t:不收訂金喔", "t:不需要訂金", "t:我們沒有收訂金"] {
        let mut c = book();
        run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:需要訂金嗎", reply], "zh-TW");
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{reply}");
        assert_eq!(st(&c, "deposit"), State::Open, "{reply}");
    }
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:幫您訂好了，現場可以刷卡喔"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "deposit"), State::Open);
    for reply in ["t:幫您訂好了，需要先刷卡保留喔", "t:幫您訂好了，要先付訂金喔"] {
        let mut c = book();
        run(&mut c, &["a:明天晚上七點兩位", reply], "zh-TW");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
        assert_eq!(st(&c, "deposit"), State::Heard, "{reply}");
    }
}

/// P1-2, P1-5, P2-2, P2-5b: a time after "until" is a time; a cancellation
/// is one even with "you're all set" in it; how to cancel, and hours open,
/// change nothing.
#[test]
fn checklist_audit_ev3_moved_cancelled_or_told_how_to_cancel() {
    const ZH: [&str; 3] = ["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王"];
    for (code, script, state, alt) in [
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Actually, your seating is pushed back until 8 pm."], State::Heard, State::Heard),
        ("en", vec![PLAN, "t:You're all set, just pushed back until 8 pm."], State::Heard, State::Heard),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Sorry, I know I said you're all set, we have to cancel your reservation."], State::Declined, State::Open),
        ("zh-TW", vec![ZH[0], ZH[1], ZH[2], "t:抱歉剛剛說幫您訂好了，現在系統問題只能取消您的訂位"], State::Declined, State::Open),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:Sorry, we must cancel your booking due to a private event."], State::Declined, State::Open),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:You can cancel your reservation up to 24 hours in advance."], State::Confirmed, State::Open),
        ("zh-TW", vec![ZH[0], ZH[1], ZH[2], "t:如需取消您的訂位請提前一天通知"], State::Confirmed, State::Open),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:We're open until 11 pm, see you then."], State::Confirmed, State::Open),
        ("en", vec![PLAN, YES, "a:Thank you.", "t:We're here until 11 pm."], State::Confirmed, State::Open),
        ("en", vec![PLAN, "t:You're all set, we're open from 5 pm to 11 pm."], State::Confirmed, State::Open),
    ] {
        let mut c = book();
        run(&mut c, &script, code);
        assert_eq!(st(&c, "accepted"), state, "{script:?}");
        assert_eq!(st(&c, "alt_offer"), alt, "{script:?}");
    }
}

/// P2-3, P2-5a, 3c, 6a, 6b: a long question back is no yes; a wish said
/// first or with "if possible", the name asked as "貴姓？" and paying by
/// card there are no reason to hold a yes back.
#[test]
fn checklist_audit_ev3_questions_back_and_wishes() {
    for (code, plan, reply) in [
        ("en", PLAN, "t:It's confirmed, is that right?"),
        ("en", PLAN, "t:You're all set, is that correct?"),
        ("zh-TW", "a:明天晚上七點兩位", "t:幫您訂好了，是這樣對嗎？"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{reply}");
    }
    for (code, plan, reply) in [
        ("en", "a:No smoking for two people at 7 pm tomorrow please.", YES),
        ("en", "a:Two people at 7 pm tomorrow with no smoking if possible.", YES),
        ("zh-TW", "a:明天晚上七點兩位", "t:幫您訂好了，貴姓？"),
        ("zh-TW", "a:明天晚上七點兩位，麻煩靠窗", "t:好，沒問題，請問貴姓"),
        ("en", PLAN, "t:It's confirmed. May I have your name?"),
    ] {
        let mut c = book();
        run(&mut c, &[plan, reply], code);
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{plan} / {reply}");
    }
    // Still no plan: the negation is about the plan.
    for plan in ["a:We don't have 7 pm for two tomorrow.", "a:Not at 7 pm tomorrow for two."] {
        let mut c = book();
        run(&mut c, &[plan, YES], "en");
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{plan}");
    }
}

/// P2-1: a late hour in a zone of a country with more than one clock is
/// checked by its own rule: held back only the day its clocks change.
#[test]
fn checklist_audit_ev3_late_hours_in_zones_placed_by_area() {
    let bare = |date: &str, h: u32, m: u32, tz: &str| {
        let t = |hh: u32| format!("{hh:02}:{m:02}");
        json!({"date": date, "h": h, "m": m, "ambiguous_ampm": true, "candidates": [t(h), t(h + 12)], "tz": tz})
    };
    for tz in ["Asia/Shanghai", "Europe/Madrid", "Europe/Lisbon", "America/Mexico_City", "America/Sao_Paulo", "Pacific/Auckland"] {
        let mut c = book_at(bare("2026-12-16", 1, 30, tz));
        run(&mut c, &["a:Two people at 1:30 am tomorrow, please.", YES], "en");
        assert_eq!(st(&c, "accepted"), State::Confirmed, "{tz}");
    }
    let mut c = book_at(bare("2026-10-25", 2, 30, "Europe/Madrid"));
    run(&mut c, &["a:Two people at 2:30 am on 2026-10-25.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
    // A zone with no built-in rule: still held back at night.
    let mut c = book_at(bare("2026-12-16", 1, 30, "Antarctica/Troll"));
    run(&mut c, &["a:Two people at 1:30 am tomorrow, please.", YES], "en");
    assert_eq!(st(&c, "accepted"), State::Heard);
}

/// P1-6: a birth date given for this errand said with 號, as "79/05/12", in
/// CJK numerals, or with an English ordinal or a leading zero is hidden in
/// every quote and value, before saving, after sealing and in an earlier attempt.
#[test]
fn checklist_audit_ev3_private_dates_in_more_ways() {
    let clinic = |born: &str| {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).unwrap());
        c.owner_frozen_at = book().owner_frozen_at;
        c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
        c.item_mut("item").unwrap().set_owner(val("dental", json!("dental")), "task");
        c.item_mut("birth_date").unwrap().set_owner(val(born, json!(born)), "answers");
        c
    };
    let clear = |c: &Checklist, secret: &[&str]| {
        let mut all = Vec::new();
        for seal_first in [false, true] {
            let mut next = c.clone();
            if seal_first {
                next.seal();
            }
            next.begin_retry();
            all.push(serde_json::to_string(&next).unwrap());
        }
        let words: Vec<String> = c.items.iter().filter(|i| !c.private_item(&i.id)).flat_map(|i| [i.quote.clone(), format!("{:?}", i.theirs)]).collect();
        secret.iter().all(|s| words.iter().chain(&all).all(|w| !w.contains(s)))
    };
    for (code, born, reply, secret) in [
        ("zh-TW", "1990-05-12", "t:幫您訂好了，生日是民國79年5月12號", &["79年", "5月12號"][..]),
        ("zh-TW", "1990-05-12", "t:幫您訂好了，生日是1990年5月12號", &["1990", "5月12號"][..]),
        ("zh-TW", "1990-05-12", "t:幫您訂好了，生日是79/05/12", &["79/05/12"][..]),
        ("zh-TW", "1990-05-12", "t:幫您訂好了，生日是一九九零年五月十二日", &["一九九零", "五月十二"][..]),
        ("zh-TW", "1990-05-12", "t:幫您訂好了，生日是民國七十九年五月十二號", &["七十九年", "五月十二"][..]),
        ("en", "1990-05-02", "t:You're all set. Birth date May 2nd, 1990 noted.", &["1990", "May 2nd"][..]),
        ("en", "1990-05-02", "t:You're all set. That's the 2nd of May 1990.", &["1990", "2nd of May"][..]),
        ("en", "1990-05-02", "t:You're all set. Birth date May 02, 1990 noted.", &["1990", "May 02"][..]),
    ] {
        let mut c = clinic(born);
        run(&mut c, &["a:Dental tomorrow at 7 pm, please.", reply], code);
        assert!(c.items.iter().any(|i| i.quote_seq == 2), "{reply}: nothing kept to check");
        assert!(clear(&c, secret), "{reply}");
    }
    // A line without the date keeps its words.
    let mut c = clinic("1990-05-02");
    run(&mut c, &["a:Dental tomorrow at 7 pm, please.", "t:You're all set, see you tomorrow at 7 pm."], "en");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(c.item("accepted").unwrap().quote, "You're all set, see you tomorrow at 7 pm.");
}
