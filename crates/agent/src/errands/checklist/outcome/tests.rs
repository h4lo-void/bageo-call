// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The order of plan §6.1, one case or more per rule, the fixed lines of the
//! notice and the "to do" of the summary. Every value here is made up.

use serde_json::json;

use super::*;
use crate::errands::checklist::evidence::{replay_lines, Line, Side};
use crate::errands::checklist::state::{Blocked, Note, Warning};
use crate::errands::checklist::{spec, SpecId};

fn val(text: &str, norm: Value) -> Val {
    Val { text: text.into(), norm }
}

/// restaurant.book: 16 Dec 19:00 in Taipei for two, asked on the 15th.
fn book() -> Checklist {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    c.owner_frozen_at = "2026-12-15T09:00:00+08:00".into();
    c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
    c
}

/// `book` after the AI's plan and their reply.
fn said(reply: &str) -> Checklist {
    let mut c = book();
    let lines = [Line { seq: 1, who: Side::Ai, text: "明天晚上七點兩位，麻煩幫我訂位" }, Line { seq: 2, who: Side::Them, text: reply }];
    replay_lines(&mut c, &lines, Lang::ZhTw);
    c
}

fn taipei(_: NaiveDateTime) -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(8 * 3600).unwrap()
}

fn tokyo(_: NaiveDateTime) -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(9 * 3600).unwrap()
}

fn at(owner: &(dyn Fn(NaiveDateTime) -> chrono::FixedOffset + Sync)) -> Where<'_> {
    Where { number: "+886223456789", home: "tw", owner, who: "Shop" }
}

fn run(c: &Checklist) -> Computed {
    compute(c, Lang::ZhTw, &at(&taipei))
}

fn status<'a>(k: &'a Computed, item: &str) -> Option<&'a str> {
    k.lines.iter().find(|l| l.item == item).map(|l| l.status.as_str())
}

fn word(key: &str) -> String {
    text(Lang::ZhTw, key).unwrap_or_else(|| panic!("{key}"))
}

/// Rule 4: the AI's plan and their yes that goes on to the next step.
/// Done, both values confirmed, a calendar entry on the place's clock with
/// the action's name and who was called.
#[test]
fn checklist_outcome_their_yes_is_done_with_an_event() {
    let c = said("好，沒問題，請問貴姓？");
    let k = run(&c);
    assert_eq!(k.outcome, "done", "{k:?}");
    assert_eq!((status(&k, "time"), status(&k, "party"), status(&k, "accepted")), (Some(CONFIRMED), Some(CONFIRMED), Some(CONFIRMED)));
    let (start, title) = k.event.clone().expect("a calendar entry");
    assert_eq!(start, "2026-12-16T19:00:00+08:00");
    assert!(title.contains(&word("ek_act_restaurant_book")) && title.contains("Shop"), "{title}");
    assert!(k.reason.is_none() && k.unconfirmed.is_empty(), "{k:?}");
}

/// Rule 2: turned down with nothing else offered: not done, "full".
/// Rule 3: their other offer is the owner's to decide.
#[test]
fn checklist_outcome_turned_down_or_another_offer() {
    let k = run(&said("不好意思，我們客滿了"));
    assert_eq!(k.outcome, "not_done", "{k:?}");
    assert_eq!(k.reason.as_deref(), Some(word("ek_out_full").as_str()));
    assert!(k.event.is_none());
    for other in ["三位七點可以嗎", "七點三位不行"] {
        let k = run(&said(other));
        assert_eq!(k.outcome, "need_owner", "{other}: {k:?}");
        assert_eq!(status(&k, "alt_offer"), Some(DECIDE), "{other}");
    }
}

/// Rule 2b: they take it only online: not done, and where.
#[test]
fn checklist_outcome_only_through_their_app_is_not_done() {
    let mut c = book();
    let ch = c.item_mut("channel").unwrap();
    ch.go(State::Heard);
    ch.hear(val("LINE", Value::Null), "我們只收 LINE 預約", 2);
    let k = run(&c);
    assert_eq!(k.outcome, "not_done");
    assert_eq!(k.reason.as_deref(), Some(locale::fill(&word("ek_out_channel"), "LINE").as_str()));
}

/// Rule 3, Hydrogen B-12 (2.7.1 call 4): they wanted a phone number the
/// owner never gave and held the table by word only: not done, the owner's
/// to finish, the number listed as missing.
#[test]
fn checklist_outcome_a_number_they_wanted_and_did_not_get_is_the_owners() {
    let mut c = said("好，沒問題，請問貴姓？");
    assert!(c.item("phone").unwrap().owner.is_none());
    c.notes.push(Note { attempt: c.attempt, item: "phone".into(), event: "they_asked".into(), ..Note::default() });
    let k = run(&c);
    assert_eq!(k.outcome, "need_owner", "{k:?}");
    assert_eq!(status(&k, "phone"), Some(MISSING));
    let w = NoticeLabels { sep: "：", not_confirmed: "未經對方確認", decide: "要你決定" };
    let lines = notice_lines(Lang::ZhTw, &k.lines, &k.warnings, &[], &w);
    assert!(lines.contains(&format!("{}：{}", word("ek_line_missing"), word("ek_item_phone"))), "{lines:?}");
    // A question to the owner that went unanswered is the same.
    let mut c = said("好，沒問題，請問貴姓？");
    c.item_mut("phone").unwrap().go(State::Asked);
    assert_eq!(run(&c).outcome, "need_owner");
}

/// Rule 3: a deposit they asked for (a yes with a condition), the owner's
/// yes to their offer with no answer from them yet, a detail refused that
/// they would not go on without, and the AI agreeing outside the owner's
/// range all wait on the owner.
#[test]
fn checklist_outcome_conditions_and_open_ends_wait_on_the_owner() {
    let mut c = book();
    let d = c.item_mut("deposit").unwrap();
    d.go(State::Heard);
    d.hear(val("訂金 500 元", json!({"amount": "500"})), "要先付訂金 500 元才幫您保留", 2);
    let k = run(&c);
    assert_eq!((k.outcome, status(&k, "deposit")), ("need_owner", Some(DECIDE)));
    assert!(k.lines.iter().any(|l| l.item == "deposit" && l.value.contains("500")), "{k:?}");

    let mut c = book();
    c.item_mut("alt_offer").unwrap().state = State::Decided;
    assert_eq!(run(&c).outcome, "need_owner");

    let mut c = book();
    c.blocked.push(Blocked { code: "blocked_card".into(), at: String::new() });
    let k = run(&c);
    assert_eq!(k.outcome, "need_owner");
    assert_eq!(k.reason.as_deref(), Some(word("ek_out_blocked_card").as_str()));
    assert_eq!(status(&k, "card"), Some(REFUSED));
    // With their yes all the same, the refused card held nothing up.
    let mut c = said("好，沒問題，請問貴姓？");
    c.blocked.push(Blocked { code: "blocked_card".into(), at: String::new() });
    assert_eq!(run(&c).outcome, "done");

    let mut c = said("好，沒問題，請問貴姓？");
    c.warn(super::super::state::AI_OUT_OF_RANGE, "time");
    let k = run(&c);
    assert_eq!(k.outcome, "need_owner");
    assert_eq!(k.warnings, vec!["ai_out_of_range:time".to_string()]);
}

/// Rule 5: one value confirmed and another only heard is partly done; rule 6:
/// values only heard, or nothing talked about, is not done, the heard ones
/// as not confirmed by them.
#[test]
fn checklist_outcome_partly_done_or_only_heard() {
    let mut c = book();
    c.item_mut("time").unwrap().state = State::Confirmed;
    let p = c.item_mut("party").unwrap();
    p.go(State::Heard);
    p.hear(val("3", json!({"adults": 3})), "三位", 2);
    let k = run(&c);
    assert_eq!(k.outcome, "partial", "{k:?}");
    assert_eq!(status(&k, "party"), Some(UNCONFIRMED));
    assert!(k.unconfirmed.iter().any(|u| u.contains(&word("ek_item_party")) && u.contains('3')), "{k:?}");

    let mut c = book();
    let t = c.item_mut("time").unwrap();
    t.go(State::Heard);
    t.hear(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "七點喔", 2);
    let k = run(&c);
    assert_eq!(k.outcome, "not_done", "only heard is not partly done: {k:?}");
    assert_eq!(status(&k, "time"), Some(UNCONFIRMED));

    let k = run(&book());
    assert_eq!(k.outcome, "not_done");
    assert_eq!((status(&k, "time"), status(&k, "party")), (Some(NOT_TALKED), Some(NOT_TALKED)));
    assert!(k.reason.is_none());
}

/// An ask is done when every question asked was answered, partly done with
/// one answer of two, not done with none; an answer slot with no question
/// does not count.
#[test]
fn checklist_outcome_an_ask_is_done_by_its_answers() {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "ask" }).expect("restaurant.ask"));
    c.item_mut("answer_1").unwrap().owner = Some(val("有沒有停車位", json!("有沒有停車位")));
    c.item_mut("answer_2").unwrap().owner = Some(val("幾點關門", json!("幾點關門")));
    assert_eq!(run(&c).outcome, "not_done");
    let a = c.item_mut("answer_1").unwrap();
    a.go(State::Heard);
    a.hear(val("有，地下室", Value::Null), "有，地下室", 2);
    let k = run(&c);
    assert_eq!(k.outcome, "partial", "{k:?}");
    assert_eq!(status(&k, "answer_1"), Some(HEARD));
    let a = c.item_mut("answer_2").unwrap();
    a.go(State::Heard);
    a.hear(val("十點", Value::Null), "十點", 3);
    assert_eq!(run(&c).outcome, "done");
}

/// The place's clock, and the owner's when it shows another time.
#[test]
fn checklist_outcome_times_show_the_owners_clock_when_it_differs() {
    let c = said("好，沒問題，請問貴姓？");
    let same = compute(&c, Lang::ZhTw, &at(&taipei));
    let time = same.lines.iter().find(|l| l.item == "time").unwrap();
    assert!(time.value.contains("19:00") && !time.value.contains("20:00"), "{time:?}");
    let away = compute(&c, Lang::ZhTw, &at(&tokyo));
    let time = away.lines.iter().find(|l| l.item == "time").unwrap();
    assert!(time.value.contains("19:00") && time.value.contains(&locale::fill(&word("ek_out_your_time"), "20:00")), "{time:?}");
    // The calendar entry keeps the place's clock.
    assert_eq!(away.event.unwrap().0, "2026-12-16T19:00:00+08:00");
}

/// A value given only for this errand shows masked in the table, the
/// notice and the "not confirmed" list.
#[test]
fn checklist_outcome_private_values_show_masked() {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book"));
    c.item_mut("birth_date").unwrap().set_owner(val("1990-01-02", json!("1990-01-02")), "answers");
    let b = c.item_mut("birth_date").unwrap();
    b.state = State::Heard;
    b.theirs = Some(val("1990-01-02", json!("1990-01-02")));
    if let Some(id) = c.item_mut("id_number") {
        id.set_owner(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")), "answers");
        id.state = State::Heard;
        id.theirs = Some(val("SYNTH-ID-9K2", json!("SYNTH-ID-9K2")));
    }
    let k = run(&c);
    let w = NoticeLabels { sep: "：", not_confirmed: "未經對方確認", decide: "要你決定" };
    let all = format!("{:?}\n{}", k, notice_lines(Lang::ZhTw, &k.lines, &k.warnings, &[], &w).join("\n"));
    assert!(!all.contains("1990-01-02") && !all.contains("SYNTH-ID-9K2"), "{all}");
    assert!(k.lines.iter().any(|l| l.item == "birth_date" && l.value == MASK), "{k:?}");
}

/// The notice's fixed lines: the warning first, then each list only when it
/// has something, the options after the choices; the old ones never repeat.
#[test]
fn checklist_outcome_notice_lines_in_order() {
    let mut c = said("三位七點可以嗎");
    c.warnings.push(Warning { code: "ai_number".into(), item: "phone".into() });
    c.warnings.push(Warning { code: "ai_answered".into(), item: "allergy".into() });
    let k = run(&c);
    let w = NoticeLabels { sep: "：", not_confirmed: "未經對方確認", decide: "要你決定" };
    let lines = notice_lines(Lang::ZhTw, &k.lines, &k.warnings, &["接受 20:30".to_string()], &w);
    assert_eq!(lines[0], format!("{} {}", word("ek_alert_ai_number"), locale::fill(&word("ek_alert_ai_answered"), &word("ek_item_allergy"))));
    let decide = lines.iter().find(|l| l.starts_with("要你決定：")).expect("a decide line");
    assert!(decide.contains(&word("ek_res_item_alt_offer")) && decide.ends_with("接受 20:30"), "{decide}");
    assert!(!lines.iter().any(|l| l.starts_with(&word("ek_line_confirmed"))), "{lines:?}");
    // Nothing on a checklist with nothing to say.
    assert!(notice_lines(Lang::ZhTw, &[], &[], &[], &w).is_empty());
}

/// The summary's "to do": nothing for done; else what the owner has to do,
/// by item names only; the line is replaced, or added when the summary has none.
#[test]
fn checklist_outcome_todo_line_says_what_the_result_says() {
    let w = NoticeLabels { sep: "：", not_confirmed: "未經對方確認", decide: "要你決定" };
    let k = run(&said("好，沒問題，請問貴姓？"));
    assert_eq!(todo_text(Lang::ZhTw, k.outcome, &k.lines, "", &w), None);
    let mut c = book();
    let d = c.item_mut("deposit").unwrap();
    d.go(State::Heard);
    d.hear(val("訂金 500 元", json!({"amount": "500"})), "要先付訂金 500 元", 2);
    let k = run(&c);
    let todo = todo_text(Lang::ZhTw, k.outcome, &k.lines, "", &w).unwrap();
    assert_eq!(todo, format!("要你決定：{}", word("ek_res_item_deposit")));
    assert!(!todo.contains("500"));
    assert_eq!(todo_text(Lang::ZhTw, "need_owner", &k.lines, "對方要卡號\n第二行", &w).as_deref(), Some("對方要卡號"));

    let mut s = "對方：王記\n事情：訂位\nAI 回覆：說好\n要處理：不用".to_string();
    assert!(set_todo_line(&mut s, "要處理", "：", "要你決定：訂金"));
    assert_eq!(s, "對方：王記\n事情：訂位\nAI 回覆：說好\n要處理：要你決定：訂金");
    assert!(!set_todo_line(&mut s, "要處理", "：", "要你決定：訂金"), "already says so");
    let mut bare = "事情：訂位".to_string();
    assert!(set_todo_line(&mut bare, "要處理", "：", "不用"));
    assert_eq!(bare, "事情：訂位\n要處理：不用");
}

/// A checklist this build cannot read for a result goes the old way.
#[test]
fn checklist_legacy_outcome_needs_a_known_checklist() {
    assert!(applies(&book()));
    let mut newer = book();
    newer.schema = SCHEMA + 1;
    assert!(!applies(&newer));
    assert!(!applies(&Checklist::default()));
}

/// Every word of the result in the nine languages, with its placeholder.
#[test]
fn checklist_outcome_words_in_nine_languages() {
    let keys = [
        ("ek_line_confirmed", false),
        ("ek_line_heard", false),
        ("ek_line_missing", false),
        ("ek_line_not_talked", false),
        ("ek_out_full", false),
        ("ek_out_channel", true),
        ("ek_out_blocked_id", false),
        ("ek_out_blocked_card", false),
        ("ek_out_blocked_code", false),
        ("ek_out_time_passed", false),
        ("ek_out_no_summary", false),
        ("ek_out_your_time", true),
        ("ek_out_old_event", false),
        ("ek_alert_ai_number", false),
        ("ek_alert_ai_answered", true),
        ("ek_alert_ai_out_of_range", true),
        ("ek_alert_role_swap", true),
        ("ek_rv_not_agreed", false),
        ("ek_rv_differs", true),
        ("ek_rv_date", false),
        ("ek_rv_time", false),
        ("ek_rv_condition", false),
        ("ek_rv_cancel", false),
    ];
    let items = bageo_packs::errand_spec::ITEM_IDS;
    for lang in locale::ALL {
        for (key, slot) in keys {
            let t = text(lang, key).unwrap_or_else(|| panic!("{lang:?} {key}"));
            assert_eq!(t.contains("{}"), slot, "{lang:?} {key}: {t}");
            assert!(!t.chars().any(|c| matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')), "{lang:?} {key}");
        }
        for id in items.iter().chain(&["card", "code"]) {
            let label = item_label(lang, id);
            assert!(!label.is_empty() && label != *id, "{lang:?}: {id} has no name");
        }
    }
}
