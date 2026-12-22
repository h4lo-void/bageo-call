// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The end of an errand call on a checklist (plan §6, §14.0, 2026-12-21): the
//! summary model sets the result for every checklist call, a missing or
//! unreadable answer is the owner's and never a done, and the model never
//! reads the owner's private values. A stand-in summary service answers;
//! every value here is made up.

use std::sync::Mutex as StdMutex;

use super::*;

struct Rig {
    root: PathBuf,
    store: Arc<ErrandStore>,
    rt: RuntimeSettings,
    eff: Settings,
    http: Client,
    tasks: Arc<TaskStore>,
    calls: Arc<CallStore>,
    control: ControlRegistry,
}

impl Rig {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("bageo-errand-outcome-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let mut eff = Settings::from_env();
        eff.call_notify = false;
        eff.summary_api_key.clear();
        eff.openrouter_api_key.clear();
        eff.summary_api_base.clear();
        eff.gemini_api_key = "".into();
        eff.trtc_llm_config = "".into();
        eff.public_url = "http://bageo.example/".into();
        let mut rt = RuntimeSettings::from_base(&eff);
        rt.language = "zh-TW".into();
        rt.country_code = "886".into();
        Rig {
            store: ErrandStore::open(root.join("errands.json"), SimBook::in_memory()),
            tasks: TaskStore::new(root.join("tasks")),
            calls: CallStore::new(root.join("calls"), false, false),
            root,
            rt,
            eff,
            http: Client::new(),
            control: ControlRegistry::default(),
        }
    }

    fn env(&self) -> Env<'_> {
        Env {
            store: &self.store,
            rt: &self.rt,
            settings: &self.eff,
            http: &self.http,
            tasks: &self.tasks,
            control: &self.control,
            calls: &self.calls,
            phones: Vec::new(),
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Words of the second look's request (its instructions), to tell it from the summary's.
const REVIEW_MARK: &str = "clearly agreed, without any condition";

/// What the stand-in answers: the summary's reply, the second look's reply,
/// how long it waits before it and why it ended (`stop`; `length`: cut off
/// at the token limit).
struct Replies {
    summary: Value,
    review: String,
    review_after: Duration,
    review_finish: &'static str,
}

/// A stand-in summary service; every request body is kept in `seen`.
async fn stand_in(replies: Replies, seen: Arc<StdMutex<Vec<String>>>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let replies = Arc::new(replies);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let (replies, seen) = (replies.clone(), seen.clone());
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let body_at = loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                        let want = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                        if buf.len() >= p + 4 + want {
                            break p + 4;
                        }
                    }
                };
                let body = String::from_utf8_lossy(&buf[body_at..]).to_string();
                let review = body.contains(REVIEW_MARK);
                seen.lock().unwrap().push(body);
                let (content, finish) = if review {
                    tokio::time::sleep(replies.review_after).await;
                    (replies.review.clone(), replies.review_finish)
                } else {
                    (replies.summary.to_string(), "stop")
                };
                let out = json!({"choices": [{"message": {"content": content}, "finish_reason": finish}]}).to_string();
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

fn val(text: &str, norm: Value) -> checklist::Val {
    checklist::Val { text: text.into(), norm }
}

/// restaurant.book for 16 Dec 19:00 in Taipei for two, a phone number and an
/// address given; `confirmed`: the checklist read their yes to it.
fn booking(confirmed: bool) -> checklist::Checklist {
    let r = checklist::spec(checklist::SpecId { place: "restaurant", action: "book" }).expect("restaurant.book");
    let mut c = checklist::Checklist::from_spec(&r);
    c.owner_frozen_at = "2026-12-15T09:00:00+08:00".into();
    c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
    c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
    c.item_mut("phone").unwrap().set_owner(val("0900-123-987", json!("0900123987")), "answers");
    // An address for this errand only, and (`confirmed`) the states their yes left, as saved.
    let mut v = serde_json::to_value(&c).unwrap();
    let items = v["items"].as_array_mut().unwrap();
    items.push(json!({"id": "address", "role": "give", "need": "if_asked", "share": "each_time", "ty": "address", "state": "open"}));
    for i in items.iter_mut().filter(|i| confirmed && matches!(i["id"].as_str(), Some("time" | "party" | "accepted"))) {
        i["state"] = json!("confirmed");
    }
    let mut c: checklist::Checklist = serde_json::from_value(v).unwrap();
    c.item_mut("address").unwrap().set_owner(val("SYNTH-ADDR-7Q4 Lane 9", json!("SYNTH-ADDR-7Q4 Lane 9")), "answers");
    c
}

const DIALOGUE: &str = "對方：您好，王記餐廳。\n接聽：您好，想訂明天晚上七點兩位，電話 0900 123 987，地址 SYNTH-ADDR-7Q4 Lane 9。\n對方：好，沒問題，幫您訂好了。";

/// The summary model's answer that calls the booking done.
fn done_reply() -> Value {
    json!({"outcome": "done", "summary": "已訂好明晚七點兩位", "details": "店家說訂好了", "follow_up": "", "options": [], "event": null, "unconfirmed": [], "pending": [], "confirmed": "好，沒問題，幫您訂好了。"})
}

/// The end of a call to errand `c`'s booking, the stand-in answering `replies`
/// (None: no summary service): the result, the "to do" and every request body.
async fn ended(c: checklist::Checklist, replies: Option<Replies>) -> (Outcome, Option<String>, Vec<String>, Errand) {
    let (r, todo, bodies, e, _) = ended_with(c, replies, DIALOGUE).await;
    (r, todo, bodies, e)
}

/// [ended] on `dialogue`, with `errands.json` as saved after it.
async fn ended_with(c: checklist::Checklist, replies: Option<Replies>, dialogue: &str) -> (Outcome, Option<String>, Vec<String>, Errand, String) {
    let mut rig = Rig::new();
    let seen = Arc::new(StdMutex::new(Vec::new()));
    if let Some(replies) = replies {
        rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
        rig.eff.summary_api_key = "stand-in".into();
        rig.eff.summary_model = "stand-in-model".into();
    }
    let id = "ck-outcome";
    rig.store.insert(Errand {
        id: id.into(),
        number: crate::phone_region::routing_example("tw"),
        name: "王記".into(),
        task: "幫我訂明天晚上 7 點 2 位".into(),
        identity: "assistant".into(),
        status: ON_CALL.into(),
        attempts: 1,
        checklist: Some(c),
        ..Default::default()
    });
    let env = rig.env();
    let todo = after_call(&env.cb(), &rig.store, id, "rec-ck", dialogue, "", true).await;
    let e = rig.store.get(id).expect("the errand");
    let r = e.result.clone().expect("a result");
    let bodies = seen.lock().unwrap().clone();
    rig.store.persist().await;
    let saved = std::fs::read_to_string(rig.store.path()).unwrap_or_default();
    (r, todo, bodies, e, saved)
}

fn ek(key: &str) -> String {
    checklist::outcome_words(locale::notify_lang(), key).unwrap_or_else(|| panic!("{key}"))
}

/// §14.0: both say yes: done, with the calendar entry, the fixed lines, and
/// "nothing to do" in the call's summary.
#[tokio::test]
async fn checklist_review_agreed_keeps_done() {
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes", "differs": []}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let (r, todo, bodies, e) = ended(booking(true), Some(replies)).await;
    assert_eq!(r.outcome, "done", "{r:?}");
    assert_eq!(r.summary, "已訂好明晚七點兩位");
    assert_eq!(r.event.as_ref().map(|ev| ev.start.as_str()), Some("2026-12-16T19:00:00+08:00"));
    assert!(r.checklist_lines.iter().any(|l| l.item == "time" && l.status == "confirmed"), "{r:?}");
    assert_eq!(todo.as_deref(), Some(locale::notify_words().s_nothing.as_str()));
    assert_eq!(bodies.iter().filter(|b| b.contains(REVIEW_MARK)).count(), 1, "one second look");
    let notice = local_notice_body(locale::notify_lang(), &e);
    assert!(notice.lines().any(|l| l.starts_with(&ek("ek_line_confirmed"))), "{notice}");
}

/// The model says no, or yes on a condition: the owner's to confirm, with
/// what did not match; the model's "booked" is not the summary, and no
/// calendar entry.
#[tokio::test]
async fn checklist_review_not_agreed_is_the_owners_to_confirm() {
    for (reply, names) in [
        (r#"{"agreed": "conditional", "differs": ["condition"]}"#, vec![ek("ek_rv_condition")]),
        (r#"{"agreed": "no", "differs": ["time", "party"]}"#, vec![ek("ek_rv_time")]),
        (r#"{"agreed": "no"}"#, vec![]),
    ] {
        let replies = Replies { summary: done_reply(), review: reply.into(), review_after: Duration::ZERO, review_finish: "stop" };
        let (r, todo, _, e) = ended(booking(true), Some(replies)).await;
        assert_eq!(r.outcome, "need_owner", "{reply}: {r:?}");
        assert!(r.event.is_none(), "{reply}");
        assert!(!r.summary.contains("已訂好"), "{reply}: {r:?}");
        for name in &names {
            assert!(r.summary.contains(name.as_str()), "{reply}: {name}: {r:?}");
        }
        if names.is_empty() {
            assert_eq!(r.summary, ek("ek_rv_not_agreed"));
        }
        assert_eq!(todo.as_deref(), Some(r.summary.as_str()), "{reply}");
        let notice = local_notice_body(locale::notify_lang(), &e);
        assert!(notice.contains(&r.summary), "{notice}");
    }
}

/// No answer in time, or one that does not read: the owner's to confirm, with
/// the line that says it was not checked. Never a done, even when the
/// checklist had read one.
#[tokio::test]
async fn checklist_review_timeout_or_junk_is_the_owners_never_done() {
    let line = ek("ek_rv_unreviewed");
    for (reply, after) in [(r#"{"result": "done"}"#, Duration::from_secs(8)), ("I think they agreed", Duration::ZERO), (r#"{"result": 1}"#, Duration::ZERO)] {
        let replies = Replies { summary: done_reply(), review: reply.into(), review_after: after, review_finish: "stop" };
        let (r, _, _, _) = ended(booking(true), Some(replies)).await;
        assert_eq!(r.outcome, "need_owner", "{reply}: {r:?}");
        assert!(r.event.is_none(), "{reply}");
        assert!(r.details.contains(&line), "{reply}: {r:?}");
        assert!(!r.summary.contains("已訂好"), "{reply}: {r:?}");
    }
}

/// A yes raises a result the checklist had not read as done. The look runs
/// for every checklist call, not only a done. A Thai transcript is judged
/// the same way.
#[tokio::test]
async fn checklist_review_a_yes_sets_done_in_any_language() {
    let replies = Replies { summary: done_reply(), review: r#"{"result": "done"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let thai = "對方：สวัสดีค่ะ\n接聽：จองโต๊ะสองที่พรุ่งนี้หนึ่งทุ่ม\n對方：ได้ค่ะ จองให้เรียบร้อยแล้ว";
    let (r, todo, bodies, _, _) = ended_with(booking(false), Some(replies), thai).await;
    assert_eq!(r.outcome, "done", "{r:?}");
    assert_eq!(bodies.iter().filter(|b| b.contains(REVIEW_MARK)).count(), 1, "one look, even though the checklist had not read done");
    assert!(bodies.iter().any(|b| b.contains("ได้ค่ะ")), "the Thai transcript is sent");
    assert_eq!(todo.as_deref(), Some(locale::notify_words().s_nothing.as_str()));
}

/// Full and refused are the model's, not a word list's. Full only on a booking.
#[tokio::test]
async fn checklist_review_full_and_refused_come_from_the_model() {
    let full = Replies { summary: done_reply(), review: r#"{"result": "full"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let (r, _, _, _) = ended(booking(true), Some(full)).await;
    assert_eq!(r.outcome, "not_done", "{r:?}");
    assert_eq!(r.summary, ek("ek_out_full"));
    assert!(r.event.is_none());
    let refused = Replies { summary: done_reply(), review: r#"{"result": "refused"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let (r, _, _, _) = ended(booking(false), Some(refused)).await;
    assert_eq!(r.outcome, "not_done", "{r:?}");
    assert_eq!(r.summary, ek("ek_out_refused"));
}

/// The second look never carries the owner's address or phone number, in
/// any form the call said them.
#[tokio::test]
async fn checklist_review_request_carries_no_private_value() {
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let (_, _, bodies, _) = ended(booking(true), Some(replies)).await;
    let review: Vec<&String> = bodies.iter().filter(|b| b.contains(REVIEW_MARK)).collect();
    assert_eq!(review.len(), 1);
    for secret in ["0900", "123 987", "123987", "123-987", "SYNTH-ADDR-7Q4"] {
        assert!(!review[0].contains(secret), "{secret}: {}", review[0]);
    }
    assert!(review[0].contains("幫您訂好了"), "the call is there: {}", review[0]);
}

/// No summary service at all (or one down): the owner's to confirm, with the
/// line that says it was not checked. Never a done. The details still say to
/// read the transcript.
#[tokio::test]
async fn checklist_outcome_without_the_summary_service_is_the_owners() {
    let line = ek("ek_rv_unreviewed");
    for confirmed in [true, false] {
        let (r, todo, _, _) = ended(booking(confirmed), None).await;
        assert_eq!(r.outcome, "need_owner", "{confirmed}: {r:?}");
        assert!(r.event.is_none(), "{confirmed}");
        assert!(r.details.contains(&ek("ek_out_no_summary")), "{r:?}");
        assert!(r.details.contains(&line), "{r:?}");
        assert!(todo.is_some());
    }
}

/// What the baseline (ab6f0c9f, before results came from the checklist)
/// saved as the result and showed as the notice (in Traditional Chinese)
/// for every case of [checklist_legacy_after_call_matches_the_baseline_fixture],
/// read from its run of the same errands, call and summary.
const LEGACY_RESULT: &str = r#"{"outcome":"done","summary":"已訂好明晚七點兩位","details":"店家說訂好了","follow_up":"","options":[],"event":null}"#;
const LEGACY_NOTICE: &str = "辦好了：已訂好明晚七點兩位\n細節：店家說訂好了";

/// No checklist, a checklist of a newer schema, an empty one, one without
/// a spec, one without items, and a complaint (never on a checklist).
fn legacy_cases() -> Vec<(&'static str, &'static str, Option<checklist::Checklist>)> {
    const TASK: &str = "幫我訂明天晚上 7 點 2 位";
    let mut newer = booking(true);
    newer.schema += 1;
    let mut no_spec = booking(true);
    no_spec.spec.clear();
    let mut no_items = booking(true);
    no_items.items.clear();
    vec![
        ("none", TASK, None),
        ("newer schema", TASK, Some(newer)),
        ("empty", TASK, Some(checklist::Checklist::default())),
        ("no spec", TASK, Some(no_spec)),
        ("no items", TASK, Some(no_items)),
        ("complaint", "我要投訴餐廳服務", None),
    ]
}

/// #379 review P3-3: the old path ends as the baseline did, byte for byte:
/// the saved result, the notice, one request to the summary model with the
/// call as it was said, no second look and no "to do" back.
#[tokio::test]
async fn checklist_legacy_after_call_matches_the_baseline_fixture() {
    for (name, task, c) in legacy_cases() {
        let mut rig = Rig::new();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let replies = Replies { summary: done_reply(), review: r#"{"agreed": "no"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
        rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
        rig.eff.summary_api_key = "stand-in".into();
        rig.eff.summary_model = "stand-in-model".into();
        rig.store.insert(Errand {
            id: "legacy".into(),
            number: crate::phone_region::routing_example("tw"),
            name: "王記".into(),
            task: task.into(),
            identity: "assistant".into(),
            status: ON_CALL.into(),
            attempts: 1,
            checklist: c,
            ..Default::default()
        });
        let env = rig.env();
        assert_eq!(after_call(&env.cb(), &rig.store, "legacy", "rec-legacy", DIALOGUE, "", true).await, None, "{name}");
        let e = rig.store.get("legacy").unwrap();
        assert_eq!(serde_json::to_string(&e.result).unwrap(), LEGACY_RESULT, "{name}");
        assert_eq!(local_notice_body(Lang::ZhTw, &e), LEGACY_NOTICE, "{name}");
        let bodies = seen.lock().unwrap().clone();
        assert_eq!(bodies.len(), 1, "{name}: no second look on the old path");
        assert!(bodies[0].contains("電話 0900 123 987") && !bodies[0].contains("\\\"items\\\""), "{name}: the call as it was said: {}", bodies[0]);
    }
}

/// #379 review P0-1, as the owner decided on 2026-12-21: a result the model
/// could not check (no answer in time, an answer that does not read) is the
/// owner's, and the result and the notice say it was not checked. Never a
/// done. One it agreed with says nothing of the kind.
#[tokio::test]
async fn checklist_review_unreviewed_done_says_so_in_the_result_and_notice() {
    let line = ek("ek_rv_unreviewed");
    for (reply, after) in [(r#"{"result": "done"}"#, Duration::from_secs(6)), ("I think they agreed", Duration::ZERO)] {
        let replies = Replies { summary: done_reply(), review: reply.into(), review_after: after, review_finish: "stop" };
        let (r, todo, _, e) = ended(booking(true), Some(replies)).await;
        assert_eq!(r.outcome, "need_owner", "{reply}: {r:?}");
        assert!(r.event.is_none(), "{reply}");
        assert!(r.details.contains(&line), "{reply}: {r:?}");
        assert!(local_notice_body(locale::notify_lang(), &e).contains(&line), "{reply}");
        assert_ne!(todo.as_deref(), Some(locale::notify_words().s_nothing.as_str()), "not done: {reply}");
    }
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let (r, _, bodies, e) = ended(booking(true), Some(replies)).await;
    assert!(!r.details.contains(&line) && !local_notice_body(locale::notify_lang(), &e).contains(&line), "the control: {r:?}");
    let review = bodies.iter().find(|b| b.contains(REVIEW_MARK)).expect("a second look");
    assert!(review.contains("\"max_tokens\":1500"), "room for a model that thinks first: {review}");
}

/// `booking` with a birth date given for this errand too; `waiting`: an
/// offer the owner took that they have not answered (the owner's to decide).
fn private_booking(confirmed: bool, waiting: bool) -> checklist::Checklist {
    let mut v = serde_json::to_value(booking(confirmed)).unwrap();
    let items = v["items"].as_array_mut().unwrap();
    items.push(json!({"id": "birth_date", "role": "give", "need": "if_asked", "share": "each_time", "ty": "date", "state": "open"}));
    for i in items.iter_mut().filter(|i| waiting && i["id"] == "alt_offer") {
        i["state"] = json!("decided");
    }
    let mut c: checklist::Checklist = serde_json::from_value(v).unwrap();
    c.item_mut("birth_date").unwrap().set_owner(val("1987-03-04", json!("1987-03-04")), "answers");
    c
}

/// The call says the owner's phone number with its country code, the
/// address and the birth date another way.
const PRIVATE_DIALOGUE: &str = "對方：您好，王記餐廳。\n接聽：您好，想訂明天晚上七點兩位，電話 +886 900 123 987，地址 SYNTH-ADDR-7Q4 Lane 9，生日 1987/03/04。\n對方：好，沒問題，幫您訂好了。";

/// The owner's private values as written anywhere: address, birth date, phone.
const PRIVATE: [&str; 9] = ["SYNTH-ADDR-7Q4", "1987-03-04", "1987/03/04", "19870304", "0900-123", "0900 123", "900 123 987", "900123987", "123-987"];

/// #379 review P0-2: on a checklist no request to a model (the result's
/// read and the second look) carries the owner's address, birth date or
/// phone number in any form the call said them; what the summary model
/// writes back keeps none of them in the result, the notice, errands.json
/// or a backup. The owner's saved phone number stays in the checklist.
#[tokio::test]
async fn checklist_outcome_rv_no_private_value_to_a_model_or_on_disk() {
    let leaky = |outcome: &str| {
        json!({"outcome": outcome, "summary": "已訂好，地址 SYNTH-ADDR-7Q4 Lane 9", "details": "店家說訂好了\n電話 0900-123-987，生日 1987-03-04",
               "follow_up": "", "options": ["送到 SYNTH-ADDR-7Q4 Lane 9", "接受訂金"], "event": null, "unconfirmed": [], "pending": [], "confirmed": "好，沒問題，幫您訂好了。"})
    };
    for (c, outcome) in [(private_booking(true, false), "done"), (private_booking(false, true), "need_owner")] {
        let replies = Replies { summary: leaky(outcome), review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
        let (r, _, bodies, e, saved) = ended_with(c, Some(replies), PRIVATE_DIALOGUE).await;
        assert_eq!(r.outcome, outcome, "{r:?}");
        assert_eq!(bodies.len(), 2, "the read and the result's look, even when it is not a done");
        assert!(bodies.iter().all(|b| b.contains("幫您訂好了")), "the call is there");
        let result = serde_json::to_string(&r).unwrap();
        let notice = local_notice_body(locale::notify_lang(), &e);
        let backup = String::from_utf8(backup_copy(saved.as_bytes()).expect("errands")).unwrap();
        for secret in PRIVATE {
            for (what, text) in bodies.iter().map(|b| ("a model request", b)).chain([("the result", &result), ("the notice", &notice)]) {
                assert!(!text.contains(secret), "{outcome}: {what}: {secret}: {text}");
            }
        }
        for secret in ["SYNTH-ADDR-7Q4", "1987-03-04", "1987/03/04", "19870304"] {
            assert!(!saved.contains(secret), "{outcome}: errands.json: {secret}: {saved}");
            assert!(!backup.contains(secret), "{outcome}: backup: {secret}: {backup}");
        }
        assert!(saved.contains("0900123987"), "the control: the owner's saved phone number stays in the checklist");
        assert!(r.details.contains("店家說訂好了"), "the rest of the words stay: {r:?}");
        if outcome == "need_owner" {
            assert!(r.options.contains(&"接受訂金".to_string()) && r.options.len() == 2, "{r:?}");
        }
    }
}

/// #379 review P0-2: results (this try's and an earlier one's) that repeat
/// a value given only for the errand: a backup taken while it is under way
/// keeps none, nor does the errand once it is over; the owner's saved phone
/// number and the other words stay.
#[tokio::test]
async fn checklist_outcome_rv_seal_and_backup_clear_private_values_in_results() {
    let rig = Rig::new();
    let leaky = Outcome {
        outcome: "done".into(),
        summary: "地址 SYNTH-ADDR-7Q4 Lane 9".into(),
        details: "生日 1987-03-04\n好的".into(),
        options: vec!["SYNTH-ADDR-7Q4 Lane 9 門口".into()],
        event: Some(Slot { start: "2026-12-16T19:00:00+08:00".into(), end: String::new(), title: "王記 SYNTH-ADDR-7Q4 Lane 9".into() }),
        ..Default::default()
    };
    rig.store.insert(Errand {
        id: "sealed".into(),
        number: crate::phone_region::routing_example("tw"),
        name: "王記".into(),
        task: "訂位".into(),
        status: ON_CALL.into(),
        attempts: 2,
        checklist: Some(private_booking(true, false)),
        result: Some(leaky.clone()),
        history: vec![Attempt { attempt: 1, status: NO_ANSWER.into(), result: Some(leaky), ..Default::default() }],
        ..Default::default()
    });
    rig.store.persist().await;
    let raw = std::fs::read(rig.store.path()).unwrap();
    assert!(String::from_utf8_lossy(&raw).contains("SYNTH-ADDR-7Q4"), "the control: under way, the file has it");
    let backup = String::from_utf8(backup_copy(&raw).unwrap()).unwrap();
    rig.store.update("sealed", |e| e.status = DONE.into());
    rig.store.persist().await;
    let saved = std::fs::read_to_string(rig.store.path()).unwrap();
    for (what, text) in [("backup", &backup), ("errands.json", &saved)] {
        for secret in ["SYNTH-ADDR-7Q4", "1987-03-04"] {
            assert!(!text.contains(secret), "{what}: {secret}: {text}");
        }
        assert!(text.contains("好的") && text.contains("王記"), "{what}: the other words stay: {text}");
    }
    assert!(saved.contains("0900123987"), "the owner's saved phone number stays");
}

/// #379 review P2-4: on a checklist the summary model is asked for what the
/// other side gave; an answer found in their words shows as heard, one that
/// is not in them does not.
#[tokio::test]
async fn checklist_outcome_rv_model_items_reach_the_result() {
    let dialogue = "對方：您好，王記餐廳。\n接聽：您好，想訂明天晚上七點兩位。\n對方：好，沒問題，幫您訂好了，訂位編號是 R-5521。";
    for (value, their_words, heard) in [("R-5521", "訂位編號是 R-5521", true), ("Q-9", "編號 Q-9", false)] {
        let mut reply = done_reply();
        reply["items"] = json!([{"item": "booking_ref", "value": value, "their_words": their_words}]);
        let replies = Replies { summary: reply, review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
        let (r, _, bodies, _, _) = ended_with(booking(true), Some(replies), dialogue).await;
        let read = bodies.iter().find(|b| !b.contains(REVIEW_MARK)).expect("the result's read");
        assert!(read.contains("- booking_ref"), "{read}");
        let line = r.checklist_lines.iter().find(|l| l.item == "booking_ref").map(|l| (l.status.as_str(), l.value.as_str()));
        assert_eq!(line, heard.then_some(("heard", "R-5521")), "{their_words}: {r:?}");
        assert_eq!(r.outcome, "done", "an answer never changes their yes");
    }
}

/// A booked time already over when it was to dial (E1-3b): the result says why.
#[tokio::test]
async fn checklist_outcome_time_passed_says_why() {
    let rig = Rig::new();
    let mut c = booking(false);
    c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2020-01-02T19:00", "tz": "Asia/Taipei"})), "task");
    rig.store.insert(Errand {
        id: "late".into(),
        number: crate::phone_region::routing_example("tw"),
        task: "訂位".into(),
        status: QUEUED.into(),
        attempts: 1,
        checklist: Some(c),
        ..Default::default()
    });
    assert!(stop_if_time_passed(&rig.env(), "late").await);
    let e = rig.store.get("late").unwrap();
    let r = e.result.clone().unwrap();
    assert_eq!((r.outcome.as_str(), e.call_code.as_str()), ("need_owner", TIME_PASSED));
    assert_eq!(r.summary, ek("ek_out_time_passed"));
    assert!(local_notice_body(locale::notify_lang(), &e).contains(&r.summary));
    for lang in locale::ALL {
        let t = checklist::outcome_words(lang, "ek_out_time_passed").unwrap_or_default();
        assert!(!t.is_empty() && t != "ek_out_time_passed", "{lang:?}");
    }
}

// ---------------------------------------------------------------- #379 second review

/// Taipei's clock, for a result read by hand.
fn taipei(_: chrono::NaiveDateTime) -> chrono::FixedOffset {
    chrono::FixedOffset::east_opt(8 * 3600).unwrap()
}

/// #379 second review P0-1, as the owner decided on 2026-12-21: a look the
/// service cut off at the token limit (`finish_reason` `length`, Gemini's
/// `MAX_TOKENS`) is no verdict, a whole `done` at its start or not. No
/// verdict is the owner's, with the line that says it was not checked, in
/// each of the nine languages, and is never a done. The control: the same
/// answer ended normally.
#[tokio::test]
async fn checklist_review_rv2_cut_off_answer_is_no_verdict() {
    let line = ek("ek_rv_unreviewed");
    let yes = r#"{"result": "done", "differs": []}"#;
    for (finish, review, unchecked) in [("length", yes, true), ("MAX_TOKENS", yes, true), ("length", r#"{"result": "done"} 不過要先付"#, true), ("stop", yes, false)] {
        let replies = Replies { summary: done_reply(), review: review.into(), review_after: Duration::ZERO, review_finish: finish };
        let (r, todo, _, e) = ended(booking(true), Some(replies)).await;
        assert_eq!(r.outcome, if unchecked { "need_owner" } else { "done" }, "{finish}: {r:?}");
        assert_eq!(r.event.is_none(), unchecked, "{finish}");
        assert_eq!(r.details.contains(&line), unchecked, "{finish}: {r:?}");
        assert_eq!(local_notice_body(locale::notify_lang(), &e).contains(&line), unchecked, "{finish}");
        assert_eq!(todo.as_deref() == Some(locale::notify_words().s_nothing.as_str()), !unchecked, "{finish}");
    }
    for (finish, unchecked) in [("length", true), ("stop", false)] {
        let mut rig = Rig::new();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let replies = Replies { summary: done_reply(), review: yes.into(), review_after: Duration::ZERO, review_finish: finish };
        rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
        rig.eff.summary_api_key = "stand-in".into();
        rig.eff.summary_model = "stand-in-model".into();
        let c = booking(true);
        let verdict = checklist::review(&rig.http, &rig.eff, &c, DIALOGUE, &universal::ReviewContext::default()).await;
        let number = crate::phone_region::routing_example("tw");
        for lang in locale::ALL {
            let at = checklist::Where { number: &number, home: "tw", owner: &taipei, who: "王記" };
            let mut k = checklist::compute(&c, lang, &at);
            checklist::apply_review(&mut k, &c, &verdict, lang, &at);
            let words = checklist::outcome_words(lang, "ek_rv_unreviewed").unwrap();
            assert_eq!(k.outcome, if unchecked { "need_owner" } else { "done" }, "{finish} {lang:?}");
            assert_eq!(k.notes.contains(&words), unchecked, "{finish} {lang:?}: {k:?}");
            assert_eq!(k.event.is_none(), unchecked, "{finish} {lang:?}");
        }
        assert_eq!(seen.lock().unwrap().len(), 1, "one model, asked once");
    }
}

/// `private_booking` with the owner's phone number saved with a full-width plus.
fn wide_plus_booking(confirmed: bool) -> checklist::Checklist {
    let mut c = private_booking(confirmed, false);
    c.item_mut("phone").unwrap().set_owner(val("＋886 900 123 987", json!("＋886900123987")), "answers");
    c
}

/// The call says the phone number the local way, the address, and the birth
/// date with its month in French.
const SECOND_DIALOGUE: &str =
    "對方：您好，王記餐廳。\n接聽：您好，想訂明天晚上七點兩位，電話 0900 123 987，地址 SYNTH-ADDR-7Q4 Lane 9，生日 4 mars 1987。\n對方：好，沒問題，幫您訂好了。";

/// The owner's private values of [wide_plus_booking] in every form [SECOND_DIALOGUE] and the model's echo use.
const SECOND_PRIVATE: [&str; 9] = ["SYNTH-ADDR-7Q4", "4 mars", "mars 1987", "1987", "0900 123", "900 123 987", "123 987", "＋886", "886 900"];

/// #379 second review P0-2 (independent): the call's words every model
/// reads (the summary, the summary written again later, a calendar
/// suggestion) carry none of the owner's private values once they are
/// built for an errand on a checklist, found by the errand or by its call
/// record. The control: an errand without a checklist reads the call as said.
#[tokio::test]
async fn checklist_outcome_rv2_summary_and_calendar_read_no_private_value() {
    let mut rig = Rig::new();
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    for (id, record, c) in [("ck-src", "rec-src", Some(wide_plus_booking(false))), ("plain", "rec-plain", None)] {
        rig.store.insert(Errand {
            id: id.into(),
            record_id: record.into(),
            number: crate::phone_region::routing_example("tw"),
            task: "訂位".into(),
            status: ON_CALL.into(),
            attempts: 1,
            checklist: c,
            ..Default::default()
        });
    }
    let input = crate::summary::build_errand_summary_input(60_000, SECOND_DIALOGUE, "", "電話 ＋886 900 123 987");
    let input = crate::summary::add_owner_notes_with_delivery(&input, &[("生日是 1987年3月4日", true)]);
    let text = for_models(&rig.store, Some("ck-src"), "rec-src", true, &input).unwrap();
    assert_eq!(for_models(&rig.store, None, "rec-src", true, &input), Some(text.clone()), "found by the call record too");
    assert_eq!(for_models(&rig.store, Some("plain"), "rec-plain", true, &input), Some(input.clone()), "the control: no checklist, the call as said");
    let summary = crate::summary::summarize_full(&rig.http, &rig.eff, "", &text, false, true).await;
    assert!(summary.answered, "{summary:?}");
    let _ = crate::calendar::suggest(&rig.http, &rig.eff, &text).await;
    // A summary written again later reads the same text (`summary_retry::Pending::input`).
    let _ = crate::summary::summarize_full(&rig.http, &rig.eff, "", &text, false, true).await;
    let bodies = seen.lock().unwrap().clone();
    assert_eq!(bodies.len(), 3, "the summary, the calendar suggestion and the summary again");
    for b in &bodies {
        for secret in SECOND_PRIVATE {
            assert!(!b.contains(secret), "{secret}: {b}");
        }
        assert!(b.contains("幫您訂好了"), "the call is there: {b}");
    }
    assert!(input.contains("0900 123 987") && input.contains("4 mars 1987"), "the control: the input had them");
}

/// #379 second review P0-2 (secondpass): a birth date said with its month
/// in French and a phone number saved with a full-width plus reach no
/// model request (the result's read, the second look), nor the result, the
/// notice, the call list's line (chat and MCP), the result in errands.json
/// or a backup, when the summary model repeats them. The owner's own phone
/// number stays in the checklist (plan §14.0: only the values given for
/// one errand are kept out of it; the phone is the owner's, kept like their
/// settings).
#[tokio::test]
async fn checklist_outcome_rv2_month_names_and_wide_plus_reach_nothing() {
    let leaky = json!({"outcome": "done", "summary": "已訂好，電話 ＋886 900 123 987", "details": "店家說訂好了\n生日 4 mars 1987，地址 SYNTH-ADDR-7Q4 Lane 9",
                       "follow_up": "", "options": [], "event": null, "unconfirmed": [], "pending": [], "confirmed": "好，沒問題，幫您訂好了。"});
    let replies = Replies { summary: leaky, review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let (r, _, bodies, e, saved) = ended_with(wide_plus_booking(true), Some(replies), SECOND_DIALOGUE).await;
    assert_eq!(r.outcome, "done", "{r:?}");
    assert_eq!(bodies.len(), 2, "the read and the second look");
    let file: Value = serde_json::from_str(&saved).unwrap();
    let saved_result = file["errands"][0]["result"].to_string();
    let backup: Value = serde_json::from_slice(&backup_copy(saved.as_bytes()).expect("errands")).unwrap();
    let backup_result = backup["errands"][0]["result"].to_string();
    let result = serde_json::to_string(&r).unwrap();
    let notice = local_notice_body(locale::notify_lang(), &e);
    let status = owner_status(&e);
    for secret in SECOND_PRIVATE {
        for (what, text) in bodies.iter().map(|b| ("a model request", b)).chain([
            ("the result", &result),
            ("the notice", &notice),
            ("the list line", &status),
            ("errands.json's result", &saved_result),
            ("the backup's result", &backup_result),
        ]) {
            assert!(!text.contains(secret), "{what}: {secret}: {text}");
        }
    }
    for secret in ["SYNTH-ADDR-7Q4", "1987-03-04", "mars 1987"] {
        assert!(!saved.contains(secret), "errands.json: {secret}");
    }
    assert!(r.summary.contains("已訂好") && r.details.contains("店家說訂好了"), "the rest of the words stay: {r:?}");
    assert!(saved.contains("＋886900123987"), "the control: the owner's own phone number stays in the checklist");
}

/// #379 second review P0-2 (secondpass): a result saved by an earlier build
/// with the owner's phone number and address in it shows neither in the
/// call list's line (the chat's list and MCP's `list_errands` `state`):
/// under way, and over once the store reads it again. The control: an
/// errand without a checklist shows its words as saved.
#[tokio::test]
async fn checklist_outcome_rv2_old_results_show_no_private_value() {
    let leaky = Outcome { outcome: "done".into(), summary: "已訂好，電話 ＋886 900 123 987，地址 SYNTH-ADDR-7Q4 Lane 9".into(), ..Default::default() };
    let errand = |id: &str, status: &str, c: Option<checklist::Checklist>| Errand {
        id: id.into(),
        number: crate::phone_region::routing_example("tw"),
        task: "訂位".into(),
        status: status.into(),
        attempts: 1,
        checklist: c,
        result: Some(leaky.clone()),
        ..Default::default()
    };
    let under_way = errand("old-on", ON_CALL, Some(wide_plus_booking(true)));
    let line = owner_status(&under_way);
    let rig = Rig::new();
    let file = json!({"errands": [errand("old-done", DONE, Some(wide_plus_booking(true))), errand("old-plain", DONE, None)]});
    std::fs::write(rig.root.join("old.json"), file.to_string()).unwrap();
    let store = ErrandStore::open(rig.root.join("old.json"), SimBook::in_memory());
    let over = owner_status(&store.get("old-done").unwrap());
    for (what, text) in [("under way", &line), ("over", &over)] {
        for secret in ["SYNTH-ADDR-7Q4", "900 123 987", "＋886"] {
            assert!(!text.contains(secret), "{what}: {secret}: {text}");
        }
        assert!(text.contains("已訂好"), "{what}: the rest stays: {text}");
    }
    assert!(owner_status(&store.get("old-plain").unwrap()).contains("SYNTH-ADDR-7Q4"), "the control: no checklist, as saved");
}

/// #379 second review P2 (secondpass): a summary written again after the
/// owner changed the language keeps what the result says to do, made again
/// in the new language from the saved result; in the same language the
/// result's line stays word for word. A call record of no such errand has
/// no result to keep.
#[tokio::test]
async fn checklist_outcome_rv2_summary_again_in_another_language_keeps_the_todo() {
    let rig = Rig::new();
    let lines = vec![checklist::CheckLine { item: "deposit".into(), label: "訂金".into(), value: "500".into(), status: "decide".into(), state: "heard".into() }];
    let result = Outcome { outcome: "need_owner".into(), summary: "要你決定".into(), checklist_lines: lines, ..Default::default() };
    rig.store.insert(Errand {
        id: "again".into(),
        record_id: "rec-2".into(),
        task: "訂位".into(),
        status: DONE.into(),
        attempts: 2,
        result: Some(Outcome { outcome: "done".into(), checklist_lines: vec![checklist::CheckLine { item: "time".into(), status: "confirmed".into(), ..Default::default() }], ..Default::default() }),
        history: vec![Attempt { attempt: 1, record_id: "rec-1".into(), result: Some(result.clone()), ..Default::default() }],
        ..Default::default()
    });
    rig.store.insert(Errand { id: "plain".into(), record_id: "rec-plain".into(), result: Some(Outcome { outcome: "done".into(), ..Default::default() }), ..Default::default() });
    let r = checklist_result_of(&rig.store, "rec-1").expect("the earlier try's result");
    assert_eq!(r, result);
    assert!(checklist_result_of(&rig.store, "rec-plain").is_none() && checklist_result_of(&rig.store, "").is_none(), "the control");

    let zh = locale::words(Lang::ZhTw);
    let old = format!("對方：王記\n{}{}要你決定：訂金", zh.s_todo, zh.sep);
    let en = locale::words(Lang::En);
    let mut new = format!("Caller: Wang's\n{}{}{}", en.s_todo, en.sep, en.s_nothing);
    keep_checklist_todo(&r, &old, &mut new, Lang::En);
    let want = format!("{}{}{}", words(Lang::En).decide, en.sep, checklist::item_label(Lang::En, "deposit"));
    assert!(new.ends_with(&format!("{}{}{want}", en.s_todo, en.sep)), "{new}");
    assert!(!new.contains(en.s_nothing.as_str()) && !new.contains("訂金"), "made again in English: {new}");
    assert_eq!(new.lines().count(), 2, "{new}");

    let mut same = format!("對方：王記\n{}{}{}", zh.s_todo, zh.sep, zh.s_nothing);
    keep_checklist_todo(&r, &old, &mut same, Lang::ZhTw);
    assert_eq!(same, old, "the same language: the result's line word for word");
}

// ---------------------------------------------------------------- universal errands (plan of 2026-12-21)

/// Two gift boxes, at most USD 50 in all, ordering allowed.
fn gift_brief() -> universal::UniversalBrief {
    universal::UniversalBrief {
        revision: 1,
        task: "訂兩盒禮盒，總額最多 50 美元".into(),
        public_task: "Order two gift boxes.".into(),
        allowed_actions: vec!["order".into()],
        limits: vec![universal::Limit {
            id: "c1".into(),
            kind: universal::LimitRule::Money { scope: "total".into(), currency: "USD".into(), max_minor: 5000, strict_lt: false },
            source: "總額最多 50 美元".into(),
        }],
        authority: universal::Authority { may: vec!["order".into()], ..Default::default() },
        ..Default::default()
    }
}

const BAKERY: &str = "對方：Hello, Sunny Bakery.\n接聽：Hi, two gift boxes for Friday pickup, what is the total with tax?\n對方：Two boxes come to 60 US dollars with tax.\n對方：OK, I've put the order in for you.";

/// The end of a call to a universal errand on `brief` (grab mode on), the
/// stand-in answering `reply` to every request: the result, every request
/// body and the errand after it.
async fn ended_universal(brief: universal::UniversalBrief, reply: Value, dialogue: &str) -> (Outcome, Vec<String>, Errand) {
    ended_universal_on(brief, reply, dialogue, false).await
}

/// [ended_universal]; `vm_silent`: a recording answered and no message was left.
async fn ended_universal_on(brief: universal::UniversalBrief, reply: Value, dialogue: &str, vm_silent: bool) -> (Outcome, Vec<String>, Errand) {
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let replies = Replies { summary: reply, review: r#"{"result": "done"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let base = stand_in(replies, seen.clone()).await;
    let (r, e) = ended_universal_at(brief, base, dialogue, vm_silent).await;
    let bodies = seen.lock().unwrap().clone();
    (r, bodies, e)
}

/// [ended_universal_on] with the summary service at `base`.
async fn ended_universal_at(brief: universal::UniversalBrief, base: String, dialogue: &str, vm_silent: bool) -> (Outcome, Errand) {
    let mut rig = Rig::new();
    rig.eff.summary_api_base = base;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    rig.store.insert(Errand {
        id: "ue".into(),
        number: crate::phone_region::routing_example("tw"),
        name: "Sunny Bakery".into(),
        task: brief.task.clone(),
        identity: "assistant".into(),
        status: ON_CALL.into(),
        attempts: 1,
        redial: true,
        brief: Some(brief),
        ..Default::default()
    });
    if vm_silent {
        rig.store.live().entry("ue".to_string()).or_default().vm_silent = true;
    }
    let env = rig.env();
    assert_eq!(after_call(&env.cb(), &rig.store, "ue", "rec-ue", dialogue, "", true).await, None);
    let e = rig.store.get("ue").expect("the errand");
    let r = e.result.clone().expect("a result");
    (r, e)
}

/// §4.4, §9.3 R01: one request with the whole brief (the limit and its
/// words) and no second look; placed past the limit is the owner's with the
/// amount written once, never done, never dialed again, and the next call
/// only asks about the existing order.
#[tokio::test]
async fn universal_errand_one_request_and_over_limit_accepted() {
    let reply = json!({"outcome": "done", "summary": "店家已接單", "confirmed": {"line": 4, "quote": "I've put the order in"}, "accepted": true,
                       "quotes": [{"line": 3, "quote": "60 US dollars", "total_minor": 6000, "currency": "USD", "includes_all_fees": true}]});
    let (r, bodies, e) = ended_universal(gift_brief(), reply, BAKERY).await;
    assert_eq!(bodies.len(), 1, "one result request");
    assert!(!bodies[0].contains(REVIEW_MARK), "no second look");
    for want in ["總額最多 50 美元", "at most USD 50.00", "L4 Other side: OK, I've put the order in"] {
        assert!(bodies[0].contains(want), "{want}: {}", bodies[0]);
    }
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", "over_limit_accepted"), "{r:?}");
    assert!(r.over_limit_accepted && r.event.is_none() && r.summary.matches("USD 60.00").count() == 1, "{r:?}");
    assert!(r.next_call_hint.as_ref().is_some_and(|h| !h.can_redial));
    assert_eq!(e.status, DONE);
    assert!(!e.redial, "no more tries");
    assert_eq!(e.brief.as_ref().map(|b| b.commit_guard.state), Some(universal::CommitState::PossibleCommit));
}

/// §10.5: the other side asked not to be called again: no more tries of
/// the run, kept on the brief.
#[tokio::test]
async fn universal_errand_do_not_call_stops_redial() {
    let brief = universal::UniversalBrief { revision: 1, task: "問下週有沒有空檔".into(), ..Default::default() };
    let call = "對方：Guten Tag, Praxis Sonnenschein.\n接聽：Guten Tag, ich rufe im Auftrag an, um nach einem Termin zu fragen.\n對方：Wir sprechen nicht mit Maschinen. Bitte rufen Sie hier nicht mehr an.";
    let reply = json!({"outcome": "not_done", "reason_code": "callee_do_not_call", "summary": "對方請我們別再打來", "next": {"do_not_call": true}});
    let (r, bodies, e) = ended_universal(brief, reply, call).await;
    assert_eq!(bodies.len(), 1);
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("not_done", "callee_do_not_call"));
    assert!(!e.redial && e.status == DONE, "{e:?}");
    assert!(e.brief.as_ref().is_some_and(|b| b.commit_guard.do_not_call_again));
}

/// §10.4 P7.1: an answer that does not read is asked once more; still none:
/// the owner's, with the reason, never dialed again on its own.
#[tokio::test]
async fn universal_errand_unreadable_twice_is_the_owners() {
    let (r, bodies, e) = ended_universal(gift_brief(), Value::String("I could not tell what happened".into()), BAKERY).await;
    assert_eq!(bodies.len(), 2, "the answer and one more try");
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", universal::MODEL_UNREADABLE));
    assert!(!r.summary.is_empty() && r.event.is_none());
    assert_eq!(e.status, DONE, "not queued for another try");
    assert!(!e.redial, "no rule dials it again");
}

/// The service is overloaded (503) when the call ends: it is waited for and
/// asked again, the result is not given up on.
#[tokio::test]
async fn universal_errand_waits_for_a_busy_service() {
    let brief = universal::UniversalBrief { revision: 1, task: "問幾點開門".into(), ..Default::default() };
    let call = "對方：Museo, buenos días.\n接聽：¿A qué hora abren mañana?\n對方：Abrimos a las diez.";
    let reply = json!({"outcome": "done", "summary": "明天十點開門", "confirmed": {"line": 3, "quote": "Abrimos a las diez"}});
    let payload = json!({"choices": [{"message": {"content": reply.to_string()}, "finish_reason": "stop"}]});
    let base = format!("{}/v1", super::terms_tests::busy_then(2, payload).await);
    let (r, _) = ended_universal_at(brief, base, call, false).await;
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("done", ""), "{r:?}");
}

/// A recording answered and no message was left, but the result could not
/// be read, or something may have been placed: it stays the owner's, never a
/// voicemail dialed again.
#[tokio::test]
async fn universal_errand_voicemail_never_hides_an_unreadable_result_or_an_order() {
    let (r, _, e) = ended_universal_on(gift_brief(), Value::String("no idea".into()), BAKERY, true).await;
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", universal::MODEL_UNREADABLE), "{r:?}");
    assert!(e.status == DONE && !e.redial, "{e:?}");
    let placed = json!({"outcome": "need_owner", "summary": "可能已下單", "confirmed": {"line": 4, "quote": "I've put the order in"}, "accepted": true});
    let (r, _, e) = ended_universal_on(gift_brief(), placed, BAKERY, true).await;
    assert_eq!(r.outcome, "need_owner", "{r:?}");
    assert!(e.status == DONE && !e.redial, "{e:?}");
    assert_eq!(e.brief.as_ref().map(|b| b.commit_guard.state), Some(universal::CommitState::PossibleCommit));
}

/// A voicemail result where the AI ordered on the call: a possible order,
/// so no rule dials it again (its run stops and the errand is over).
#[tokio::test]
async fn universal_errand_voicemail_with_a_possible_order_is_not_redialed() {
    let reply = json!({"outcome": "voicemail", "summary": "只有語音信箱",
        "commitments": [{"line": 2, "quote": "two gift boxes for Friday pickup", "kind": "order", "action": "order"}]});
    let (r, _, e) = ended_universal(gift_brief(), reply, BAKERY).await;
    assert_eq!(r.outcome, "voicemail", "{r:?}");
    assert!(r.next_call_hint.as_ref().is_some_and(|h| !h.can_redial), "{r:?}");
    assert_eq!(e.status, DONE, "not queued for another try: {e:?}");
    assert!(!e.redial && e.redial_at.is_empty(), "{e:?}");
}

/// The other side asked not to be called again: the owner's "call again"
/// is refused too; an errand without that is not refused for it.
#[tokio::test]
async fn universal_errand_do_not_call_refuses_a_retry_by_hand() {
    let rig = Rig::new();
    for (id, dnc) in [("ue-dnc", true), ("ue-ok", false)] {
        let mut brief = gift_brief();
        brief.commit_guard.do_not_call_again = dnc;
        rig.store.insert(Errand {
            id: id.into(),
            number: crate::phone_region::routing_example("tw"),
            task: brief.task.clone(),
            identity: "assistant".into(),
            status: DONE.into(),
            attempts: 1,
            brief: Some(brief),
            ..Default::default()
        });
    }
    let refused = retry_with(&rig.env(), "ue-dnc", false).await.map(|e| e.id).unwrap_err();
    assert_eq!(refused.code, "do_not_call");
    assert_eq!(rig.store.get("ue-dnc").map(|e| (e.status, e.attempts)), Some((DONE.to_string(), 1)), "nothing changed");
    let other = retry_with(&rig.env(), "ue-ok", false).await.map(|e| e.id);
    assert!(other.as_ref().err().is_none_or(|r| r.code != "do_not_call"), "{:?}", other.map_err(|r| r.code));
}

/// The owner's yes reaches the call only for the offer still on the table:
/// after a newer quote it is out of date, once something may be placed only
/// the existing one is asked about; neither changes the commit state.
#[tokio::test]
async fn universal_errand_owner_reply_for_an_older_offer_is_not_a_yes() {
    let rig = Rig::new();
    rig.store.insert(Errand { id: "ue-q".into(), task: "訂兩盒".into(), status: ON_CALL.into(), attempts: 1, brief: Some(gift_brief()), ..Default::default() });
    let hooks = rig.store.attach_call("ue-q", "");
    let args = |total: i64| json!({"action": "order", "total_minor": total, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    let ask = |v: universal::ProposalVerdict| match v {
        universal::ProposalVerdict::AskOwner(a) => a,
        v => panic!("{v:?}"),
    };
    let (v1, p1) = hooks.check_proposal(&args(6000)).await.expect("a brief");
    let q1 = hooks.proposal_question(&ask(v1), &p1).expect("a question");
    let (v2, p2) = hooks.check_proposal(&args(5800)).await.expect("a brief");
    let q2 = hooks.proposal_question(&ask(v2), &p2).expect("a question");
    let guard = || rig.store.get("ue-q").and_then(|e| e.brief).map(|b| b.commit_guard).unwrap();
    let old = hooks.proposal_answer(&q1, &p1, &json!({"answer": q1.accept.clone()}));
    assert_eq!(old["decision"], "stale_revision", "{old}");
    assert!(guard().state == universal::CommitState::PendingCheck && guard().proposal_id == p1.proposal_id, "{:?}", guard());
    let declined_old = hooks.proposal_answer(&q1, &p1, &json!({"answer": q1.decline.clone()}));
    assert_eq!(declined_old["decision"], "stale_revision", "{declined_old}");
    let yes = hooks.proposal_answer(&q2, &p2, &json!({"answer": q2.accept.clone()}));
    assert_eq!(yes["decision"], "owner_approved", "{yes}");
    assert!(guard().state == universal::CommitState::PossibleCommit && guard().proposal_id == p2.proposal_id, "{:?}", guard());
    let again = hooks.proposal_answer(&q2, &p2, &json!({"answer": q2.accept.clone()}));
    assert_eq!(again["decision"], "query_existing_only", "{again}");
    assert_eq!(guard().proposal_id, p2.proposal_id);
    let said = hooks.proposal_answer(&q2, &p2, &json!({"answer": "tell them 50 dollars at most"}));
    assert_eq!(said["decision"], "owner_replied", "their own words still go: {said}");
    assert!(!said["answer"].as_str().unwrap_or("50").contains("50"), "the limit cut: {said}");
}

/// The old path (no brief) gets the look's fixes too (§9.3 R01, R02): the
/// owner's words, limits, answers and typed lines go with the call, and a
/// 15,000-letter call keeps its last line, the gap marked.
#[tokio::test]
async fn checklist_review_reads_the_whole_brief_and_the_last_line() {
    let mut rig = Rig::new();
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let replies = Replies { summary: done_reply(), review: r#"{"result": "full"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    let mut lines = vec!["對方：您好，王記餐廳。".to_string(), "接聽：想訂明天晚上七點兩位。".to_string(), "對方：好，幫您訂好了。".to_string()];
    while lines.iter().map(|l| l.chars().count() + 1).sum::<usize>() < 15_000 {
        lines.push("對方：請稍候，我再確認一下。".to_string());
    }
    lines.push("對方：抱歉，剛剛看錯了，明天晚上已經客滿。".to_string());
    let call = lines.join("\n");
    assert!(!call.chars().take(12_000).collect::<String>().contains("已經客滿"), "the control: past the old cut");
    let ctx = universal::ReviewContext {
        task: "幫我訂明天晚上 7 點 2 位，訂金超過 500 先問我".into(),
        limits: vec!["- c1: money (total) at most TWD 500.00".into()],
        owner_instructions: vec!["可以改八點".into()],
        answered: vec![("要付訂金嗎？".into(), "不要".into())],
    };
    let verdict = checklist::review(&rig.http, &rig.eff, &booking(true), &call, &ctx).await;
    assert_eq!(format!("{verdict:?}"), "Full");
    let bodies = seen.lock().unwrap().clone();
    assert_eq!(bodies.len(), 1);
    for want in ["已經客滿", "left out here", "可以改八點", "要付訂金嗎？ -> 不要", "at most TWD 500.00", "訂金超過 500 先問我", "A yes that goes past one of the owner's limits"] {
        assert!(bodies[0].contains(want), "{want}: {}", bodies[0]);
    }
}

/// Records saved before keep reading, and a result without the new fields is
/// saved as it was; `fallback` reads, never as done; a new record round-trips.
#[test]
fn universal_old_records_read_and_new_fields_stay_out() {
    let old = r#"{"id": "old", "task": "訂位", "status": "done", "result": {"outcome": "done", "summary": "好了", "details": "", "follow_up": "", "options": [], "event": null}}"#;
    let e: Errand = serde_json::from_str(old).unwrap();
    assert!(e.brief.is_none());
    let r = e.result.clone().unwrap();
    assert!(r.reason_code.is_empty() && r.said_commitments.is_empty() && r.next_call_hint.is_none() && !r.over_limit_accepted);
    let saved = serde_json::to_string(&e).unwrap();
    for key in ["\"brief\"", "reason_code", "said_commitments", "unanswered_by_owner", "next_call_hint", "over_limit_accepted", "original_text"] {
        assert!(!saved.contains(key), "{key}: {saved}");
    }
    assert_eq!(serde_json::to_string(&e.result).unwrap(), r#"{"outcome":"done","summary":"好了","details":"","follow_up":"","options":[],"event":null}"#);
    assert_eq!(parse_result(r#"{"outcome": "fallback", "summary": "照備案保留原訂位"}"#).map(|o| o.outcome), Some("fallback".to_string()));
    assert_eq!(status_of("fallback"), DONE);
    let w = words(Lang::ZhTw);
    assert_eq!(outcome_label(&w, "fallback"), outcome_label(&w, "partial"));
    assert_ne!(outcome_label(&w, "fallback"), outcome_label(&w, "done"));
    let mut new = e.clone();
    new.brief = Some(gift_brief());
    new.result = Some(Outcome {
        outcome: "need_owner".into(),
        reason_code: "over_limit_accepted".into(),
        said_commitments: vec![universal::AiCommitment { text: "請店家下單".into(), kind: "order".into(), quote: "please place it".into(), line: 2, exceeded_authority: true }],
        unanswered_by_owner: vec!["要不要賀卡".into()],
        next_call_hint: Some(universal::NextCallHint { can_redial: false, hold_until: "18:00".into(), ..Default::default() }),
        over_limit_accepted: true,
        ..Default::default()
    });
    let back: Errand = serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
    assert_eq!(back, new);
}

/// `check_proposal` stays apart from the errand's declared tools until the
/// Live batch; its answer carries the next step only.
#[test]
fn check_proposal_tool_helpers() {
    let decl = check_proposal_declaration(true);
    assert_eq!((decl["name"].as_str(), decl["behavior"].as_str()), (Some(CHECK_PROPOSAL), Some("BLOCKING")));
    assert_eq!(tool_declarations(false, false)[0]["functionDeclarations"].as_array().map(Vec::len), Some(1), "ask_owner only, as before");
    let b = gift_brief();
    let p = universal::Proposal {
        brief_revision: 1,
        action: "order".into(),
        total_minor: Some(6000),
        currency: Some("USD".into()),
        currency_explicit: true,
        includes_all_fees: true,
        ..Default::default()
    };
    let v = universal::evaluate_proposal(&b, &p);
    let out = check_proposal_response("call-a", &v).to_string();
    assert!(out.contains("ask_owner") && out.contains(CHECK_PROPOSAL), "{out}");
    assert!(!out.chars().any(|c| c.is_ascii_digit()), "{out}");
    // The call picks the action as the owner's words name it, whatever language it is in.
    let mut setup = json!({"setup": {"tools": universal_tool_declarations(true, false)}});
    let plain = setup.clone();
    name_allowed_actions(&mut setup, &[]);
    assert_eq!(setup, plain, "nothing allowed: as before");
    name_allowed_actions(&mut setup, &["訂禮盒".to_string()]);
    let fns = setup["setup"]["tools"][0]["functionDeclarations"].as_array().unwrap();
    let check = fns.iter().find(|f| f["name"] == CHECK_PROPOSAL).unwrap();
    assert_eq!(check["parameters"]["properties"]["action"]["enum"], json!(["訂禮盒", "something else"]));
    assert!(fns.iter().filter(|f| f["name"] != CHECK_PROPOSAL).all(|f| !f.to_string().contains("訂禮盒")));
}
