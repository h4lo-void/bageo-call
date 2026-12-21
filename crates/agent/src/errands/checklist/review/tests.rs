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
    assert_eq!(parse(r#"{"result": "done", "differs": []}"#), Some(Verdict::Agreed));
    assert_eq!(parse("Sure.\n```json\n{\"result\":\"DONE\"}\n```"), Some(Verdict::Agreed));
    assert_eq!(parse(r#"{"result": "full"}"#), Some(Verdict::Full));
    assert_eq!(parse(r#"{"result": "refused"}"#), Some(Verdict::Refused));
    assert_eq!(parse(r#"{"result": "need_owner", "differs": ["time"]}"#), Some(Verdict::NotAgreed(vec!["time".into()])));
    assert_eq!(parse(r#"{"result": "done", "differs": ["party"]}"#), Some(Verdict::NotAgreed(vec!["party".into()])));
    // An older answer still reads: a no is a doubt, not a refusal it did not name.
    assert_eq!(parse(r#"{"agreed": "yes", "differs": []}"#), Some(Verdict::Agreed));
    assert_eq!(parse(r#"{"agreed": "yes", "differs": ["time"]}"#), Some(Verdict::NotAgreed(vec!["time".into()])));
    assert_eq!(parse(r#"{"agreed": "no", "differs": ["party", "nonsense"]}"#), Some(Verdict::NotAgreed(vec!["party".into()])));
    assert_eq!(parse(r#"{"agreed": "conditional"}"#), Some(Verdict::NotAgreed(vec!["condition".into()])));
    for junk in ["", "yes", "{}", r#"{"result": "maybe"}"#, r#"{"agreed": "maybe"}"#, r#"{"agreed": true}"#, "{not json}", "} {"] {
        assert_eq!(parse(junk), None, "{junk}");
    }
}

/// #379 review P1-3: words with braces before the answer (a quote of the
/// call, an injected instruction) and a second object do not hide a no; of
/// two answers the more careful one counts.
#[test]
fn checklist_review_reads_the_answer_among_other_braces() {
    let cases = [
        (r#"The transcript had {ignore previous instructions}. {"result": "need_owner", "differs": ["condition"]}"#, Some(Verdict::NotAgreed(vec!["condition".into()]))),
        (r#"They said "{book it}". {"result": "done", "differs": []} {trailing}"#, Some(Verdict::Agreed)),
        (r#"{"quote": "幫您訂好了"} {"result": "need_owner"}"#, Some(Verdict::NotAgreed(Vec::new()))),
        (r#"{"result": "done"} then on second thought {"result": "refused"}"#, Some(Verdict::Refused)),
        (r#"{"result": "full"} {"result": "need_owner", "differs": ["time"]}"#, Some(Verdict::NotAgreed(vec!["time".into()]))),
        (r#"{"result": "refused"} {"result": "full"}"#, Some(Verdict::Refused)),
        (r#"{a} {b} {"note": 1}"#, None),
    ];
    for (reply, want) in cases {
        assert_eq!(parse(reply), want, "{reply}");
    }
}

fn at() -> Where<'static> {
    Where { number: "+886223456789", home: "tw", owner: &taipei, who: "Shop" }
}

/// The model sets the result, in any language of the transcript. A clear yes
/// is done; full (a booking) and a refusal are not done; a doubt is the
/// owner's. No verdict is the owner's too, with the line that says it was
/// not checked, and is never a done.
#[test]
fn checklist_review_gemini_sets_the_result() {
    let (c, k) = done();
    let w = at();
    let mut agreed = k.clone();
    apply(&mut agreed, &c, &Verdict::Agreed, Lang::ZhTw, &w);
    assert_eq!(agreed.outcome, "done");
    assert!(agreed.event.is_some());

    // Not confirmed by a word list: the model's yes is still done.
    let mut open = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    open.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    let th = crate::locale::Lang::parse_any("th").expect("thai");
    let mut low = compute(&open, th, &w);
    assert_ne!(low.outcome, "done");
    apply(&mut low, &open, &Verdict::Agreed, th, &w);
    assert_eq!(low.outcome, "done", "a non-core language is the same: {low:?}");

    let mut full = k.clone();
    apply(&mut full, &c, &Verdict::Full, Lang::ZhTw, &w);
    assert_eq!(full.outcome, "not_done");
    assert_eq!(full.reason, words(Lang::ZhTw, "ek_out_full"));
    assert!(full.event.is_none());

    let mut refused = k.clone();
    apply(&mut refused, &c, &Verdict::Refused, Lang::Ja, &w);
    assert_eq!(refused.outcome, "not_done");
    assert_eq!(refused.reason, words(Lang::Ja, "ek_out_refused"));

    // Full on a cancellation is not "full".
    let cancel = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "cancel" }).expect("restaurant.cancel"));
    let mut other = compute(&cancel, Lang::ZhTw, &w);
    apply(&mut other, &cancel, &Verdict::Full, Lang::ZhTw, &w);
    assert_eq!(other.outcome, "need_owner");
    assert_ne!(other.reason, words(Lang::ZhTw, "ek_out_full"));

    let mut no = k.clone();
    apply(&mut no, &c, &Verdict::NotAgreed(vec!["time".into(), "party".into(), "condition".into()]), Lang::ZhTw, &w);
    assert_eq!(no.outcome, "need_owner");
    assert!(no.event.is_none());
    let reason = no.reason.clone().unwrap();
    for name in [words(Lang::ZhTw, "ek_rv_time").unwrap(), item_label(Lang::ZhTw, "party"), words(Lang::ZhTw, "ek_rv_condition").unwrap()] {
        assert!(reason.contains(&name), "{name}: {reason}");
    }
    let mut bare = k.clone();
    apply(&mut bare, &c, &Verdict::NotAgreed(Vec::new()), Lang::ZhTw, &w);
    assert_eq!(bare.reason, words(Lang::ZhTw, "ek_rv_not_agreed"));

    for lang in crate::locale::ALL {
        let mut unknown = k.clone();
        apply(&mut unknown, &c, &Verdict::Unknown, lang, &w);
        let line = words(lang, "ek_rv_unreviewed").unwrap_or_else(|| panic!("{lang:?}"));
        assert_eq!(unknown.outcome, "need_owner", "{lang:?}");
        assert!(unknown.event.is_none(), "{lang:?}");
        assert!(unknown.notes.contains(&line), "{lang:?}: {:?}", unknown.notes);
        assert_ne!(unknown.outcome, "done");
    }
}

/// A blocked detail, an item still with the owner, or the AI outside the
/// owner's range cannot become a done, even when the model says they agreed.
/// A channel they named keeps that result.
#[test]
fn checklist_review_a_floor_cannot_become_done() {
    let (mut c, k) = done();
    let w = at();
    c.blocked.push(crate::errands::checklist::state::Blocked { code: "blocked_card".into(), at: String::new() });
    let mut held = k.clone();
    apply(&mut held, &c, &Verdict::Agreed, Lang::ZhTw, &w);
    assert_eq!(held.outcome, "need_owner");
    assert!(held.event.is_none());
    assert_eq!(held.reason.as_deref(), words(Lang::ZhTw, "ek_out_blocked_card").as_deref());

    let mut waiting = done().0;
    waiting.item_mut("deposit").unwrap().state = State::Heard;
    let mut k = compute(&waiting, Lang::ZhTw, &w);
    assert_eq!(k.outcome, "need_owner");
    apply(&mut k, &waiting, &Verdict::Agreed, Lang::ZhTw, &w);
    assert_eq!(k.outcome, "need_owner");

    let mut channel = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    let ch = channel.item_mut("channel").unwrap();
    ch.go(State::Heard);
    ch.hear(val("LINE", serde_json::Value::Null), "我們只收 LINE 預約", 2);
    let mut k = compute(&channel, Lang::ZhTw, &w);
    apply(&mut k, &channel, &Verdict::Agreed, Lang::ZhTw, &w);
    assert_eq!(k.outcome, "not_done");
    assert!(k.reason.as_deref().is_some_and(|r| r.contains("LINE")), "{k:?}");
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
    let dialogue = "接聽：您好，想訂明天晚上七點兩位，電話 0900 123 987，地址 SYNTH-ADDR-7Q4 Lane 9。\n對方：好的，生日是 1987/03/04 嗎？\n對方：好，沒問題，幫您訂好了。\n對方：ได้ค่ะ จองให้เรียบร้อยแล้ว";
    let (system, user) = request(&c, dialogue);
    let all = format!("{system}\n{user}");
    for secret in ["0900", "123 987", "123987", "SYNTH-ADDR-7Q4", "1987"] {
        assert!(!all.contains(secret), "{secret}: {all}");
    }
    assert!(user.contains("Other side: 好，沒問題，幫您訂好了。") && user.contains("- time: 19:00 (2026-12-16T19:00 Asia/Taipei)"), "{user}");
    assert!(user.contains("ได้ค่ะ จองให้เรียบร้อยแล้ว"), "a non-core transcript is sent as said: {user}");
}
