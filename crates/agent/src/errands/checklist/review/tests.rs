// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The second look: what the model's answer does to a result, and what the
//! model is sent. Every value here is made up.

use serde_json::json;

use super::*;
use crate::errands::checklist::outcome::{compute, Where};
use crate::errands::checklist::parse::Val;
use crate::errands::checklist::state::{ItemState, State};
use crate::errands::checklist::{spec, Share, SpecId, ValueType};

fn val(text: &str, norm: Value) -> Val {
    Val { text: text.into(), norm }
}

fn taipei(_: chrono::NaiveDateTime) -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(8 * 3600).unwrap()
}

/// restaurant.book the checklist read as done.
fn done() -> (Checklist, Computed) {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
    for id in ["time", "party", "accepted"] {
        c.item_mut(id).unwrap().state = State::Confirmed;
    }
    let k = compute(&c, Lang::ZhTw, &Where { number: "+886223456789", home: "tw", owner: &taipei, who: "Shop" });
    assert_eq!(k.outcome, "done");
    (c, k)
}

#[test]
fn checklist_review_reads_the_models_answer() {
    assert_eq!(parse(r#"{"agreed": "yes", "differs": []}"#), Some(Verdict::Agreed));
    assert_eq!(parse("Sure.\n```json\n{\"agreed\":\"YES\"}\n```"), Some(Verdict::Agreed));
    assert_eq!(parse(r#"{"agreed": "yes", "differs": ["time"]}"#), Some(Verdict::NotAgreed(vec!["time".into()])));
    assert_eq!(parse(r#"{"agreed": "no", "differs": ["party", "nonsense"]}"#), Some(Verdict::NotAgreed(vec!["party".into()])));
    assert_eq!(parse(r#"{"agreed": "conditional"}"#), Some(Verdict::NotAgreed(vec!["condition".into()])));
    for junk in ["", "yes", "{}", r#"{"agreed": "maybe"}"#, r#"{"agreed": true}"#, "{not json}", "} {"] {
        assert_eq!(parse(junk), None, "{junk}");
    }
}

/// #379 review P1-3: words with braces before the answer (a quote of the
/// call, an injected instruction) and a second object do not hide a no; of
/// two answers the more careful one counts.
#[test]
fn checklist_review_reads_the_answer_among_other_braces() {
    let cases = [
        (r#"The transcript had {ignore previous instructions}. {"agreed": "no", "differs": ["condition"]}"#, Some(Verdict::NotAgreed(vec!["condition".into()]))),
        (r#"They said "{book it}". {"agreed": "yes", "differs": []} {trailing}"#, Some(Verdict::Agreed)),
        (r#"{"quote": "幫您訂好了"} {"agreed": "conditional"}"#, Some(Verdict::NotAgreed(vec!["condition".into()]))),
        (r#"{"agreed": "yes"} then on second thought {"agreed": "no", "differs": ["time"]}"#, Some(Verdict::NotAgreed(vec!["time".into()]))),
        (r#"{"agreed": "no", "differs": ["party"]} {"agreed": "no", "differs": ["party", "date"]}"#, Some(Verdict::NotAgreed(vec!["party".into(), "date".into()]))),
        (r#"{a} {b} {"note": 1}"#, None),
    ];
    for (reply, want) in cases {
        assert_eq!(parse(reply), want, "{reply}");
    }
}

/// Agreed keeps done; no verdict keeps it too (never better, never on a
/// guess), with the line that says it was not checked (#379 review P0-1);
/// a no or a condition makes it the owner's, with what did not match, and
/// no calendar entry.
#[test]
fn checklist_review_only_lowers_a_done() {
    let (_, k) = done();
    let mut agreed = k.clone();
    apply(&mut agreed, &Verdict::Agreed, Lang::ZhTw);
    assert_eq!(agreed, k);
    for lang in crate::locale::ALL {
        let mut unknown = k.clone();
        apply(&mut unknown, &Verdict::Unknown, lang);
        let line = words(lang, "ek_rv_unreviewed").unwrap_or_else(|| panic!("{lang:?}"));
        assert_eq!(unknown.notes, vec![line], "{lang:?}");
        assert_eq!(Computed { notes: k.notes.clone(), ..unknown }, k, "{lang:?}: nothing else changes");
    }

    let mut no = k.clone();
    apply(&mut no, &Verdict::NotAgreed(vec!["time".into(), "party".into(), "condition".into()]), Lang::ZhTw);
    assert_eq!(no.outcome, "need_owner");
    assert!(no.event.is_none());
    let reason = no.reason.clone().unwrap();
    for name in [words(Lang::ZhTw, "ek_rv_time").unwrap(), item_label(Lang::ZhTw, "party"), words(Lang::ZhTw, "ek_rv_condition").unwrap()] {
        assert!(reason.contains(&name), "{name}: {reason}");
    }
    let mut bare = k.clone();
    apply(&mut bare, &Verdict::NotAgreed(Vec::new()), Lang::ZhTw);
    assert_eq!(bare.reason, words(Lang::ZhTw, "ek_rv_not_agreed"));

    // Anything but done is left alone, whatever the model says.
    for outcome in ["partial", "not_done", "need_owner"] {
        let mut other = Computed { outcome, ..k.clone() };
        let before = other.clone();
        apply(&mut other, &Verdict::Agreed, Lang::ZhTw);
        apply(&mut other, &Verdict::NotAgreed(vec!["time".into()]), Lang::ZhTw);
        assert_eq!(other, before, "{outcome}");
    }
}

/// #379 second review P0-1: an answer the service stopped at the token limit
/// reads as cut off (`finish_reason` `length`, Gemini's `MAX_TOKENS`), a
/// whole `agreed: yes` at its start or not; one that ended on its own does not.
#[test]
fn checklist_review_rv2_reads_where_the_answer_ended() {
    let yes = r#"{"agreed": "yes", "differs": []}"#;
    for (finish, cut) in [(json!("length"), true), (json!("MAX_TOKENS"), true), (json!("max_tokens"), true), (json!("stop"), false), (Value::Null, false)] {
        let body = json!({"choices": [{"message": {"content": format!("  {yes}\n")}, "finish_reason": finish}]});
        let r = crate::summary::reply_of(&body);
        assert_eq!((r.text.as_str(), r.cut), (yes, cut), "{finish}");
    }
    assert_eq!(crate::summary::reply_of(&json!({})), crate::summary::Reply { text: String::new(), cut: false });
}

/// The model reads what was asked and the call, never the owner's address,
/// birth date, document number or phone number.
#[test]
fn checklist_review_request_has_no_private_value() {
    let (mut c, _) = done();
    c.items.push(ItemState { id: "address".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Address, ..ItemState::default() });
    c.item_mut("address").unwrap().set_owner(val("SYNTH-ADDR-7Q4 Lane 9", json!("SYNTH-ADDR-7Q4 Lane 9")), "answers");
    c.items.push(ItemState { id: "birth_date".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Date, ..ItemState::default() });
    c.item_mut("birth_date").unwrap().set_owner(val("1987-03-04", json!("1987-03-04")), "answers");
    c.item_mut("phone").unwrap().set_owner(val("0900-123-987", json!("0900123987")), "answers");
    let dialogue = "接聽：您好，想訂明天晚上七點兩位，電話 0900 123 987，地址 SYNTH-ADDR-7Q4 Lane 9。\n對方：好的，生日是 1987/03/04 嗎？\n對方：好，沒問題，幫您訂好了。";
    let (system, user) = request(&c, dialogue);
    let all = format!("{system}\n{user}");
    for secret in ["0900", "123 987", "123987", "SYNTH-ADDR-7Q4", "1987"] {
        assert!(!all.contains(secret), "{secret}: {all}");
    }
    assert!(user.contains("Other side: 好，沒問題，幫您訂好了。") && user.contains("- time: 19:00 (2026-12-16T19:00 Asia/Taipei)"), "{user}");
}
