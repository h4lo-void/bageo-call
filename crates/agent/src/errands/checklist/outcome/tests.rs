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
/// values only heard is not done, the heard ones as not confirmed by them;
/// nothing of theirs read at all is the owner's to check in the transcript.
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
    assert_eq!(k.outcome, "need_owner");
    assert_eq!((status(&k, "time"), status(&k, "party")), (Some(UNCONFIRMED), Some(UNCONFIRMED)));
    assert_eq!(k.reason, Some(word("ek_out_unread")));
    assert!(k.unconfirmed.iter().any(|u| u.contains(&word("ek_item_party")) && u.contains('2')), "{k:?}");
}

/// An ask is done when every question asked was answered, partly done with
/// one answer of two, the owner's to check with none read; an answer slot
/// with no question does not count.
#[test]
fn checklist_outcome_an_ask_is_done_by_its_answers() {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "ask" }).expect("restaurant.ask"));
    c.item_mut("answer_1").unwrap().owner = Some(val("有沒有停車位", json!("有沒有停車位")));
    c.item_mut("answer_2").unwrap().owner = Some(val("幾點關門", json!("幾點關門")));
    assert_eq!(run(&c).outcome, "need_owner");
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

fn confirmed(c: &mut Checklist, ids: &[&str]) {
    for id in ids {
        c.item_mut(id).unwrap().state = State::Confirmed;
    }
}

const LABELS: NoticeLabels<'static> = NoticeLabels { sep: "：", not_confirmed: "未經對方確認", decide: "要你決定" };

/// #379 review P1-2, rule 3: a request item asked of the owner and not
/// answered waits on the owner, as a choice does; confirmed, it is done.
#[test]
fn checklist_outcome_rv_request_asked_of_the_owner_waits_on_the_owner() {
    let mut c = book();
    confirmed(&mut c, &["time", "accepted"]);
    c.item_mut("party").unwrap().state = State::Asked;
    let k = run(&c);
    assert_eq!((k.outcome, status(&k, "party")), ("need_owner", Some(DECIDE)), "{k:?}");
    confirmed(&mut c, &["party"]);
    assert_eq!(run(&c).outcome, "done", "the control");
}

/// #379 review P1-2, rule 4: an accept item the checklist does not have
/// holds nothing, an empty group neither; one item of a group is enough.
#[test]
fn checklist_outcome_rv_accept_groups_need_one_item_each() {
    let mut c = book();
    confirmed(&mut c, &["time", "party", "accepted"]);
    assert_eq!(run(&c).outcome, "done", "the control");
    c.items.retain(|i| i.id != "time");
    assert_eq!(run(&c).outcome, "partial", "no time item: {:?}", run(&c));

    let group = || vec![vec!["time".to_string(), "party".to_string()]];
    let mut one = book();
    one.done.accept = group();
    confirmed(&mut one, &["time", "accepted"]);
    assert_eq!(run(&one).outcome, "done", "{:?}", run(&one));
    let mut none = book();
    none.done.accept = group();
    confirmed(&mut none, &["accepted"]);
    assert_ne!(run(&none).outcome, "done");
    let mut empty = book();
    empty.done.accept = vec![Vec::new()];
    confirmed(&mut empty, &["time", "party", "accepted"]);
    assert_ne!(run(&empty).outcome, "done");
}

/// #379 review P2-1: a wall time takes the offset in force at it, not the
/// one at the same digits read as UTC, across a clock change.
#[test]
fn checklist_outcome_rv_wall_time_takes_the_offset_in_force_then() {
    // -5 until 07:00 UTC on 8 March 2026, -4 from then (New York).
    let change = chrono::NaiveDate::from_ymd_opt(2026, 3, 8).unwrap().and_hms_opt(7, 0, 0).unwrap().and_utc().timestamp();
    let zone = |t: i64| chrono::FixedOffset::west_opt((if t >= change { 4 } else { 5 }) * 3600);
    let wall = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap();
    let west = |h: i32| chrono::FixedOffset::west_opt(h * 3600);
    assert_eq!(local_offset(&wall("2026-03-08T03:00"), zone), west(4));
    assert_eq!(local_offset(&wall("2026-03-08T01:30"), zone), west(5));
    assert_eq!(local_offset(&wall("2026-03-08T12:00"), zone), west(4));
    assert_eq!(local_offset(&wall("2026-03-07T23:00"), zone), west(5));
    // Through the zone data: a table in New York at 03:00 that day.
    let mut c = book();
    c.item_mut("time").unwrap().set_owner(val("03:00", json!({"local": "2026-03-08T03:00", "tz": "America/New_York"})), "task");
    confirmed(&mut c, &["time", "party", "accepted"]);
    let k = compute(&c, Lang::ZhTw, &Where { number: "+12125550123", home: "us", owner: &taipei, who: "NYC" });
    assert_eq!(k.event.map(|e| e.0).as_deref(), Some("2026-03-08T03:00:00-04:00"));
}

/// #379 review P3-2: "full" is a booking's word; a cancel turned down is
/// "they can't".
#[test]
fn checklist_outcome_rv_turned_down_says_full_only_for_a_booking() {
    assert_eq!(run(&said("不好意思，我們客滿了")).reason, Some(word("ek_out_full")), "the control");
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "cancel" }).expect("restaurant.cancel"));
    c.item_mut("cancel_ok").unwrap().state = State::Declined;
    let k = run(&c);
    assert_eq!((k.outcome, k.reason.clone()), ("not_done", Some(word("ek_out_refused"))), "{k:?}");
}

/// #379 review P3-2: with their yes, a card they asked for and did not get
/// held nothing up: not "missing"; without the yes it is.
#[test]
fn checklist_outcome_rv_a_refused_detail_is_not_missing_after_their_yes() {
    let missing = format!("{}：{}", word("ek_line_missing"), item_label(Lang::ZhTw, "card"));
    let mut c = said("好，沒問題，請問貴姓？");
    c.blocked.push(Blocked { code: "blocked_card".into(), at: String::new() });
    let k = run(&c);
    assert_eq!(k.outcome, "done");
    let lines = notice_lines(Lang::ZhTw, &k.lines, &k.warnings, &[], &LABELS);
    assert!(!lines.iter().any(|l| l.starts_with(&word("ek_line_missing"))), "{lines:?}");
    let mut c = book();
    c.blocked.push(Blocked { code: "blocked_card".into(), at: String::new() });
    let k = run(&c);
    assert!(notice_lines(Lang::ZhTw, &k.lines, &k.warnings, &[], &LABELS).contains(&missing), "the control: {k:?}");
}

/// #379 review P2-2: the summary's "to do" line is found however the model
/// spaced it, with an ASCII or full-width colon, in bold or another case; a
/// second one goes. A line that only starts with the same word is not it.
#[test]
fn checklist_outcome_rv_todo_line_found_however_the_model_wrote_it() {
    for (summary, label, sep) in [
        ("Appelant : X\nÀ faire: Rien", "À faire", " : "),
        ("Appelant : X\nÀ faire : Rien", "À faire", " : "),
        ("對方：王記\n要處理: 不用", "要處理", "："),
        ("對方：王記\n  **要處理**：不用", "要處理", "："),
        ("Caller: X\nto do:Nothing", "To do", ": "),
        ("Caller: X\nTo do: Nothing\nTo do: Nothing", "To do", ": "),
    ] {
        let mut s = summary.to_string();
        assert!(set_todo_line(&mut s, label, sep, "TODO-X"), "{summary}");
        assert_eq!(s.lines().filter(|l| l.to_lowercase().contains(&label.to_lowercase())).count(), 1, "{s}");
        assert!(s.ends_with(&format!("{label}{sep}TODO-X")), "{s}");
        assert!(!s.contains("Rien") && !s.contains("不用") && !s.contains("Nothing"), "{s}");
    }
    let mut s = "要處理事項：三件".to_string();
    assert!(set_todo_line(&mut s, "要處理", "：", "不用"));
    assert_eq!(s, "要處理事項：三件\n要處理：不用");
}

/// #379 review P2-3: a summary written again later keeps the result's
/// "to do" line; with none set before, it stays as written.
#[test]
fn checklist_outcome_rv_summary_written_again_keeps_the_results_todo() {
    let old = "對方：王記\n事情：訂位\nAI 回覆：說好\n要處理：要你決定：訂金";
    let mut new = "對方：王記\n事情：訂位\nAI 回覆：訂好了\n要處理：不用".to_string();
    assert!(keep_todo_line(old, &mut new, "要處理", "："));
    assert_eq!(new, "對方：王記\n事情：訂位\nAI 回覆：訂好了\n要處理：要你決定：訂金");
    let mut again = "要處理：不用".to_string();
    assert!(!keep_todo_line("對方：王記", &mut again, "要處理", "："));
    assert_eq!(again, "要處理：不用");
}

/// #379 review P2-4 (plan §6.1): the summary model's `items` take a detail
/// the other side gives from open to heard only when their words are in the
/// call; never their yes, never a request, never confirmed. A value against
/// the checklist's leaves the checklist's and is listed.
#[test]
fn checklist_outcome_rv_model_items_fill_only_what_they_said() {
    let dialogue = "接聽：明天晚上七點兩位，麻煩幫我訂位\n對方：好的，訂位編號是 R-5521，營業到十點。";
    let items = vec![
        json!({"item": "booking_ref", "value": "R-5521", "their_words": "訂位編號是 R-5521"}),
        json!({"item": "fee_terms", "value": "不收訂金", "their_words": "我們不收訂金"}),
        json!({"item": "accepted", "value": "yes", "their_words": "好的"}),
        json!({"item": "time", "value": "19:00", "their_words": "好的"}),
    ];
    let mut c = book();
    assert!(merge_model_items(&mut c, &items, dialogue, Lang::ZhTw, Lang::ZhTw).is_empty());
    let r = c.item("booking_ref").unwrap();
    assert_eq!(r.state, State::Heard, "{r:?}");
    assert!(r.theirs.as_ref().is_some_and(|v| v.text.contains("R-5521")), "{r:?}");
    for (id, why) in [("fee_terms", "words they never said"), ("accepted", "never their yes"), ("time", "never a request")] {
        assert_eq!(c.item(id).unwrap().state, State::Open, "{id}: {why}");
    }
    let k = run(&c);
    assert_eq!(status(&k, "booking_ref"), Some(HEARD));
    assert_ne!(k.outcome, "done");
    let again = vec![json!({"item": "booking_ref", "value": "Z-0001", "their_words": "Z-0001"})];
    let disputed = merge_model_items(&mut c, &again, dialogue, Lang::ZhTw, Lang::ZhTw);
    assert!(c.item("booking_ref").unwrap().theirs.as_ref().is_some_and(|v| v.text.contains("R-5521")));
    assert_eq!(disputed, vec![format!("{} Z-0001", item_label(Lang::ZhTw, "booking_ref"))]);
}

/// The summary model is asked only about what the other side gives that the
/// checklist has not heard; an answer with its question.
#[test]
fn checklist_outcome_rv_model_is_asked_only_for_what_they_give() {
    let ask = model_items_ask(&book());
    let listed = |ask: &str, id: &str| ask.lines().any(|l| l == format!("- {id}") || l.starts_with(&format!("- {id} (")));
    for id in ["booking_ref", "fee_terms", "channel"] {
        assert!(listed(&ask, id), "{id}: {ask}");
    }
    for id in ["accepted", "time", "party", "phone", "deposit"] {
        assert!(!listed(&ask, id), "{id}: {ask}");
    }
    let mut c = book();
    for i in c.items.iter_mut().filter(|i| i.role == Role::Get) {
        i.state = State::Heard;
    }
    assert_eq!(model_items_ask(&c), "");
    let mut q = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "ask" }).expect("restaurant.ask"));
    q.item_mut("answer_1").unwrap().owner = Some(val("有沒有停車位", json!("有沒有停車位")));
    assert!(model_items_ask(&q).contains("- answer_1 (the answer to: 有沒有停車位)"));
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
        ("ek_rv_unreviewed", false),
        ("ek_out_refused", false),
        ("ek_out_no_event", false),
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

// ---------------------------------------------------------------- #379 second review

/// #379 second review P1 (independent), rule 4: a cancel they confirmed
/// with neither the booking's number nor its time to name it is not done;
/// either one, the owner's or said back by them, is. A reschedule likewise.
#[test]
fn checklist_outcome_rv2_cancel_needs_the_booking_it_cancels() {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "cancel" }).expect("restaurant.cancel"));
    confirmed(&mut c, &["cancel_ok"]);
    assert!(["reference_no", "orig_time"].iter().all(|id| c.item(id).is_some_and(|i| i.state == State::Open && i.owner.is_none())));
    let k = run(&c);
    assert_ne!(k.outcome, "done", "{k:?}");
    let mut blank = c.clone();
    blank.item_mut("reference_no").unwrap().set_owner(val(" ", Value::Null), "task");
    assert_ne!(run(&blank).outcome, "done", "an empty value names nothing");
    // The controls.
    let mut by_ref = c.clone();
    by_ref.item_mut("reference_no").unwrap().set_owner(val("R-5521", json!("R-5521")), "task");
    assert_eq!(run(&by_ref).outcome, "done", "{:?}", run(&by_ref));
    let mut by_time = c.clone();
    let t = by_time.item_mut("orig_time").unwrap();
    t.go(State::Heard);
    t.hear(val("12月16日 19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "您 16 號晚上七點那筆對嗎", 2);
    assert_eq!(run(&by_time).outcome, "done", "{:?}", run(&by_time));

    let mut r = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "reschedule" }).expect("restaurant.reschedule"));
    r.item_mut("time").unwrap().set_owner(val("20:00", json!({"local": "2026-12-17T20:00", "tz": "Asia/Taipei"})), "task");
    confirmed(&mut r, &["time", "accepted"]);
    assert_ne!(run(&r).outcome, "done", "{:?}", run(&r));
    r.item_mut("orig_time").unwrap().set_owner(val("12月16日 19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    assert_eq!(run(&r).outcome, "done", "the control: {:?}", run(&r));
}

/// #379 second review P1 (independent): a detail the summary model reports
/// in words (no time, no number) stands only when those words are in the
/// turn of theirs it quotes: "refundable any time" over "indoor seats
/// only" is not heard, nor words from another turn; the words as they said
/// them are.
#[test]
fn checklist_outcome_rv2_model_words_must_be_in_their_turn() {
    let only_indoor = "接聽：明天晚上七點兩位，麻煩幫我訂位\n對方：好的，不過我們只有室內座位。";
    let two_turns = "接聽：明天晚上七點兩位，麻煩幫我訂位\n對方：好的，不過我們只有室內座位。\n接聽：好的。\n對方：訂金一律可退款。";
    for (dialogue, value, words) in [
        (only_indoor, "一律可退款", "只有室內座位"),
        (only_indoor, "Refundable any time", "只有室內座位"),
        (two_turns, "一律可退款", "只有室內座位"),
        (two_turns, "Refundable any time", "訂金一律可退款"),
    ] {
        let mut c = book();
        let items = vec![json!({"item": "fee_terms", "value": value, "their_words": words})];
        merge_model_items(&mut c, &items, dialogue, Lang::ZhTw, Lang::ZhTw);
        assert_eq!(c.item("fee_terms").unwrap().state, State::Open, "{value} / {words}");
    }
    let mut c = book();
    let items = vec![json!({"item": "fee_terms", "value": "一律可退款", "their_words": "訂金一律可退款"})];
    merge_model_items(&mut c, &items, two_turns, Lang::ZhTw, Lang::ZhTw);
    let f = c.item("fee_terms").unwrap();
    assert_eq!(f.state, State::Heard, "the control: {f:?}");
    assert!(f.theirs.as_ref().is_some_and(|v| v.text.contains("一律可退款")), "{f:?}");
}

/// #379 second review P2 (independent): the summary's "to do" line written
/// as an item of a Markdown list is that line, replaced once; a list item
/// that only starts with the same words stays.
#[test]
fn checklist_outcome_rv2_todo_line_in_a_markdown_list() {
    for summary in ["Caller: X\n- **To do**: Nothing", "Caller: X\n* To do: Nothing", "Caller: X\n1. To do: Nothing", "Caller: X\n  • **To do:** Nothing", "Caller: X\n+ to do : Nothing"] {
        let mut s = summary.to_string();
        assert!(set_todo_line(&mut s, "To do", ": ", "TODO-X"), "{summary}");
        assert_eq!(s, "Caller: X\nTo do: TODO-X", "{summary}");
    }
    let mut s = "對方：王記\n- **要處理**：不用\n- 要處理：不用".to_string();
    assert!(set_todo_line(&mut s, "要處理", "：", "要你決定：訂金"));
    assert_eq!(s, "對方：王記\n要處理：要你決定：訂金");
    let mut s = "- To dos left: 3\n- **To do**: Nothing".to_string();
    assert!(set_todo_line(&mut s, "To do", ": ", "TODO-X"));
    assert_eq!(s, "- To dos left: 3\nTo do: TODO-X", "the control");
    assert_eq!(todo_of("Caller: X\n- **To do**: Ask about the deposit", "To do").as_deref(), Some("Ask about the deposit"));
}

/// #379 second review P2 (independent): a calendar entry only for a time
/// that is one moment on the place's clock. 02:30 on the day New York's
/// clocks go forward does not exist and 01:30 on the day they go back is
/// there twice: done, no entry, and the details say why. 03:00 that day
/// is the control.
#[test]
fn checklist_outcome_rv2_calendar_only_for_one_moment() {
    let utc = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap().and_utc().timestamp();
    let (forward, back) = (utc("2026-03-08T07:00"), utc("2026-11-01T06:00"));
    let zone = |t: i64| chrono::FixedOffset::west_opt((if t >= forward && t < back { 4 } else { 5 }) * 3600);
    let wall = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M").unwrap();
    let west = |h: i32| chrono::FixedOffset::west_opt(h * 3600);
    assert_eq!(one_offset(&wall("2026-03-08T02:30"), zone), Err(NoMoment));
    assert_eq!(one_offset(&wall("2026-11-01T01:30"), zone), Err(NoMoment));
    for (at, h) in [("2026-03-08T03:00", 4), ("2026-03-08T01:59", 5), ("2026-11-01T02:00", 5), ("2026-11-01T00:59", 4), ("2026-07-01T12:00", 4)] {
        assert_eq!(one_offset(&wall(at), zone), Ok(west(h)), "{at}");
    }
    assert_eq!(one_offset(&wall("2026-03-08T03:00"), |_| None), Ok(None), "an unknown zone");

    for (local, want) in [("2026-03-08T02:30", None), ("2026-11-01T01:30", None), ("2026-03-08T03:00", Some("2026-03-08T03:00:00-04:00"))] {
        let mut c = book();
        c.item_mut("time").unwrap().set_owner(val(&local[11..], json!({"local": local, "tz": "America/New_York"})), "task");
        confirmed(&mut c, &["time", "party", "accepted"]);
        let k = compute(&c, Lang::ZhTw, &Where { number: "+12125550123", home: "us", owner: &taipei, who: "NYC" });
        assert_eq!(k.outcome, "done", "{local}: {k:?}");
        assert_eq!(k.event.as_ref().map(|e| e.0.as_str()), want, "{local}");
        assert_eq!(k.notes.contains(&word("ek_out_no_event")), want.is_none(), "{local}: {k:?}");
    }
}

/// #379 second review P3 (independent): "full" only when they said they are
/// full; turned down for another reason (closed for repairs) is "they
/// can't", on a booking too.
#[test]
fn checklist_outcome_rv2_full_only_when_they_said_full() {
    let declined = |quote: &str| {
        let mut c = book();
        let a = c.item_mut("accepted").unwrap();
        a.go(State::Declined);
        a.hear(val(quote, Value::Null), quote, 2);
        c
    };
    for quote in ["不好意思，我們那週整修，沒辦法訂位", "Sorry, we're closed for renovation that week", "Désolés, nous sommes fermés pour travaux"] {
        let k = run(&declined(quote));
        assert_eq!((k.outcome, k.reason.clone()), ("not_done", Some(word("ek_out_refused"))), "{quote}: {k:?}");
    }
    for quote in ["不好意思，我們客滿了", "Sorry, we're fully booked"] {
        assert_eq!(run(&declined(quote)).reason, Some(word("ek_out_full")), "the control: {quote}");
    }
    assert_ne!(run(&said("不好意思，我們那週整修，沒辦法訂位")).reason, Some(word("ek_out_full")), "through the evidence rules");
}
