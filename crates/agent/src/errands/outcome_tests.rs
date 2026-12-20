// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The end of an errand call on a checklist (plan §6, §14.0): the checklist
//! decides the result, the summary model's second look can only lower a
//! done, and the model never reads the owner's private values. A stand-in
//! summary service answers; every value here is made up.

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

/// What the stand-in answers: the summary's reply, the second look's reply
/// and how long it waits before it.
struct Replies {
    summary: Value,
    review: String,
    review_after: Duration,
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
                let content = if review {
                    tokio::time::sleep(replies.review_after).await;
                    replies.review.clone()
                } else {
                    replies.summary.to_string()
                };
                let out = json!({"choices": [{"message": {"content": content}}]}).to_string();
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
    let todo = after_call(&env.cb(), &rig.store, id, "rec-ck", DIALOGUE, "", true).await;
    let e = rig.store.get(id).expect("the errand");
    let r = e.result.clone().expect("a result");
    let bodies = seen.lock().unwrap().clone();
    (r, todo, bodies, e)
}

fn ek(key: &str) -> String {
    checklist::outcome_words(locale::notify_lang(), key).unwrap_or_else(|| panic!("{key}"))
}

/// §14.0: both say yes: done, with the calendar entry, the fixed lines, and
/// "nothing to do" in the call's summary.
#[tokio::test]
async fn checklist_review_agreed_keeps_done() {
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes", "differs": []}"#.into(), review_after: Duration::ZERO };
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
        let replies = Replies { summary: done_reply(), review: reply.into(), review_after: Duration::ZERO };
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

/// No answer in time, or one that does not read: the checklist's done stands
/// (never raised, only kept).
#[tokio::test]
async fn checklist_review_timeout_or_junk_keeps_the_checklists_result() {
    for (reply, after) in [(r#"{"agreed": "yes"}"#, Duration::from_secs(8)), ("I think they agreed", Duration::ZERO), (r#"{"agreed": 1}"#, Duration::ZERO)] {
        let replies = Replies { summary: done_reply(), review: reply.into(), review_after: after };
        let (r, _, _, _) = ended(booking(true), Some(replies)).await;
        assert_eq!(r.outcome, "done", "{reply}: {r:?}");
    }
    // Nor does a yes raise a result the checklist read lower.
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO };
    let (r, todo, bodies, _) = ended(booking(false), Some(replies)).await;
    assert_eq!(r.outcome, "not_done", "{r:?}");
    assert!(!bodies.iter().any(|b| b.contains(REVIEW_MARK)), "no second look at what is not done");
    assert!(!r.summary.contains("已訂好") && r.details.is_empty(), "the model's surer words are not kept: {r:?}");
    assert!(todo.is_some_and(|t| t != locale::notify_words().s_nothing), "something to do");
}

/// The second look never carries the owner's address or phone number, in
/// any form the call said them.
#[tokio::test]
async fn checklist_review_request_carries_no_private_value() {
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "yes"}"#.into(), review_after: Duration::ZERO };
    let (_, _, bodies, _) = ended(booking(true), Some(replies)).await;
    let review: Vec<&String> = bodies.iter().filter(|b| b.contains(REVIEW_MARK)).collect();
    assert_eq!(review.len(), 1);
    for secret in ["0900", "123 987", "123987", "123-987", "SYNTH-ADDR-7Q4"] {
        assert!(!review[0].contains(secret), "{secret}: {}", review[0]);
    }
    assert!(review[0].contains("幫您訂好了"), "the call is there: {}", review[0]);
}

/// No summary service at all (or one down): the checklist still decides,
/// the details say to read the transcript.
#[tokio::test]
async fn checklist_outcome_without_the_summary_service_still_reads_the_checklist() {
    let (r, todo, _, _) = ended(booking(true), None).await;
    assert_eq!(r.outcome, "done", "{r:?}");
    assert!(r.details.contains(&ek("ek_out_no_summary")), "{r:?}");
    assert!(todo.is_some());
    let (r, _, _, _) = ended(booking(false), None).await;
    assert_eq!(r.outcome, "not_done", "{r:?}");
    assert!(r.details.contains(&ek("ek_out_no_summary")), "{r:?}");
}

/// Without a checklist the end is as before: no fixed lines, no "to do"
/// back, nothing new in the saved result.
#[tokio::test]
async fn checklist_legacy_after_call_is_unchanged_without_a_checklist() {
    let mut rig = Rig::new();
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let replies = Replies { summary: done_reply(), review: r#"{"agreed": "no"}"#.into(), review_after: Duration::ZERO };
    rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    rig.store.insert(Errand {
        id: "old".into(),
        number: crate::phone_region::routing_example("tw"),
        task: "幫我訂明天晚上 7 點 2 位".into(),
        identity: "assistant".into(),
        status: ON_CALL.into(),
        attempts: 1,
        ..Default::default()
    });
    let env = rig.env();
    assert_eq!(after_call(&env.cb(), &rig.store, "old", "rec-old", DIALOGUE, "", true).await, None);
    let r = rig.store.get("old").and_then(|e| e.result).unwrap();
    assert_eq!(r.outcome, "done", "{r:?}");
    assert!(r.checklist_lines.is_empty() && r.warnings.is_empty());
    let saved = serde_json::to_string(&r).unwrap();
    assert!(!saved.contains("checklist_lines") && !saved.contains("warnings"), "{saved}");
    assert!(!seen.lock().unwrap().iter().any(|b| b.contains(REVIEW_MARK)), "no second look on the old path");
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
