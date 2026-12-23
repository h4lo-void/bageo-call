// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Universal errand results tested against a local stand-in summary service.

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
    after_call(&env.cb(), &rig.store, "ue", "rec-ue", dialogue, "", true).await;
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

/// The owner said yes to 900; the shop put bags on top and noted down 980.
/// The result says what was answered, what they want to add, the price now
/// and that it is open, never that it is placed at 980, in the model's words
/// or not; a result nobody confirmed says so before its summary.
#[tokio::test]
async fn details_the_result_is_what_the_owner_agreed_to() {
    let brief = || universal::UniversalBrief { revision: 1, task: "幫我訂 2 盒綜合餅乾禮盒".into(), public_task: "幫我訂 2 盒綜合餅乾禮盒".into(), ..Default::default() };
    let call = "對方：兩盒總共是900元，這樣可以嗎？\n接聽：好的，那我們要訂兩盒，總共900元。\n對方：那我幫您加上提袋30元，還有保冷袋50元，總共是980元。明天見。";
    let quotes = json!([{"line": 1, "quote": "兩盒總共是900元", "total_minor": 90000, "currency": "TWD", "includes_all_fees": true},
                        {"line": 3, "quote": "總共是980元", "total_minor": 98000, "currency": "TWD", "includes_all_fees": true}]);
    let booked = json!([{"line": 2, "quote": "那我們要訂兩盒，總共900元", "text": "預訂兩盒，金額 {90000}", "kind": "booking", "action": "", "owner_yes": "接受兩盒九百元優惠"}]);
    let bags = json!([{"line": 3, "quote": "提袋30元，還有保冷袋50元", "what": "提袋 30 元、保冷袋 50 元"}]);
    for (added, confirmed) in [(bags.clone(), Value::Null), (json!([]), json!({"line": 3, "quote": "總共是980元"})), (bags, json!({"line": 3, "quote": "明天見"}))] {
        let listed = !added.as_array().unwrap().is_empty();
        let reply = json!({"outcome": "done", "summary": "已成功預訂 2 盒，金額 {amount}", "details": "", "confirmed": confirmed, "accepted": true, "quotes": quotes, "commitments": booked, "added": added});
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let base = stand_in(Replies { summary: reply, review: String::new(), review_after: Duration::ZERO, review_finish: "stop" }, seen).await;
        let mut rig = Rig::new();
        rig.eff.summary_api_base = base;
        rig.eff.summary_api_key = "stand-in".into();
        rig.eff.summary_model = "stand-in-model".into();
        let asked = Question { id: "q1".into(), text: "兩盒總共九百元，請問是否接受？".into(), answer: Some("接受兩盒九百元優惠".into()), answered_by: Some("owner".into()), ..Default::default() };
        rig.store.insert(Errand { id: "ue-980".into(), number: crate::phone_region::routing_example("tw"), task: brief().task, identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief()), questions: vec![asked], ..Default::default() });
        let env = rig.env();
        after_call(&env.cb(), &rig.store, "ue-980", "rec-980", call, "", true).await;
        let r = rig.store.get("ue-980").and_then(|e| e.result).expect("a result");
        assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", "owner_unanswered"), "{r:?}");
        assert!(r.summary.contains("TWD 900.00") && r.summary.contains("TWD 980.00") && !r.summary.contains("已成功"), "{}", r.summary);
        assert_eq!(r.summary.contains("保冷袋 50 元"), listed, "{}", r.summary);
        assert!(r.event.is_none() && r.said_commitments[0].text == "預訂兩盒，金額 TWD 900.00", "{r:?}");
    }
    let reply = json!({"outcome": "done", "summary": "已成功預訂 2 盒", "confirmed": null, "accepted": false});
    let (r, _, _) = ended_universal(brief(), reply, call).await;
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", "missing_evidence"), "{r:?}");
    assert!(r.summary.ends_with("已成功預訂 2 盒") && r.summary != "已成功預訂 2 盒", "{}", r.summary);
}

/// The AI took the shop's offer and the owner had said yes to nothing: never
/// a success, whatever the model makes of it. In eleven languages the owner
/// reads what was taken, at what price, and whether to keep it.
#[test]
fn first_offer_taken_without_the_owners_yes_is_never_a_success() {
    let call = "對方：兩盒總共900元。那要現在幫你下單嗎？\n接聽：我需要確認總金額是新台幣900元對嗎？\n對方：對，就是900。到底要不要幫你留？\n接聽：麻煩您幫王先生保留兩盒，明天下午三點自取。\n對方：好，那就幫您登記囉。";
    let label = |o: &str| format!("<{o}>");
    let zone = |_: &str, _: i64| -> Option<chrono::FixedOffset> { None };
    let read = |b: &universal::UniversalBrief, lang: &str, said: &[String], dialogue: &str, reply: Value| {
        let ctx = universal::VerifyCtx { brief: b, owner_said: said, owner_answered: &[], dialogue, owner_lang: lang, label: &label, zone: &zone, event_title: "Shop" };
        universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap()
    };
    let quote = |currency: &str| json!([{"line": 1, "quote": "兩盒總共900元", "total_minor": 90000, "currency": currency, "includes_all_fees": false}]);
    let took = |text: &str| json!([{"line": 4, "quote": "麻煩您幫王先生保留兩盒", "text": text, "kind": "booking", "action": "", "owner_yes": ""}]);
    let noted = json!({"line": 5, "quote": "幫您登記囉"});
    for (lang, task, text, asks) in [
        ("zh-TW", "幫我訂 2 盒綜合餅乾禮盒", "保留兩盒綜合餅乾禮盒", "取消"),
        ("zh-CN", "帮我订 2 盒饼干礼盒", "保留两盒饼干礼盒", "取消"),
        ("en", "Order two boxes of cookies", "hold two boxes of cookies", "without your yes"),
        ("ja", "クッキーを2箱注文して", "クッキー2箱の取り置き", "取り消し"),
        ("ko", "쿠키 두 상자 주문해 줘", "쿠키 두 상자 예약", "취소"),
        ("es", "Encarga dos cajas de galletas", "reservar dos cajas de galletas", "cancelar"),
        ("fr", "Commande deux boîtes de biscuits", "réserver deux boîtes de biscuits", "annuler"),
        ("de", "Bestell zwei Dosen Kekse", "zwei Dosen Kekse zurücklegen", "absagen"),
        ("pt", "Peça duas caixas de biscoitos", "reservar duas caixas de biscoitos", "cancelar"),
        ("vi", "Đặt hai hộp bánh quy", "giữ hai hộp bánh quy", "cancel"),
        ("ar", "اطلب علبتين من البسكويت", "حجز علبتين من البسكويت", "لإلغائه"),
    ] {
        let b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), ..Default::default() };
        for (way, accepted, outcome, confirmed, taken, what) in [
            ("done", true, "done", noted.clone(), took(text), text),
            ("nothing listed", true, "done", noted.clone(), json!([]), task),
            ("words only", false, "need_owner", Value::Null, took(text), text),
        ] {
            let r = read(&b, lang, &[], call, json!({"outcome": outcome, "summary": "SUCCESS {amount}", "confirmed": confirmed, "accepted": accepted, "quotes": quote("TWD"), "commitments": taken}));
            let o = &r.outcome;
            assert_eq!((o.outcome.as_str(), o.reason_code.as_str()), ("need_owner", "owner_unanswered"), "{lang} {way}: {o:?}");
            for want in [what, "TWD 900.00", asks] {
                assert!(o.summary.contains(want), "{lang} {way}: {want}: {}", o.summary);
            }
            assert!(!o.summary.contains("SUCCESS") && o.event.is_none() && !r.effects.redial_ok, "{lang} {way}: {o:?}");
        }
    }
    let b = universal::UniversalBrief { revision: 1, task: "幫我訂 2 盒".into(), ..Default::default() };
    let deal = |currency: &str, taken: Value| json!({"outcome": "done", "summary": "已成功預訂", "confirmed": noted, "accepted": true, "quotes": quote(currency), "commitments": taken});
    let r = read(&b, "zh-TW", &["不同意：兩盒".to_string()], call, deal("", took("保留兩盒")));
    assert!(r.outcome.outcome == "need_owner" && r.outcome.summary.contains("兩盒總共900元"), "their no, and a price with no currency: {:?}", r.outcome);
    // The owner's yes, words that only say what the call is for, and an errand that only asked are none of it.
    let mut yes = b.clone();
    yes.commit_guard.owner_approved = true;
    assert_eq!(read(&yes, "zh-TW", &[], call, deal("TWD", took("保留兩盒"))).outcome.outcome, "done");
    let mut own = took("保留兩盒");
    own[0]["owner_yes"] = json!("可以就訂");
    assert_eq!(read(&b, "zh-TW", &["可以就訂".to_string()], call, deal("TWD", own)).outcome.outcome, "done");
    let opening = "接聽：您好，我想預訂兩盒。\n對方：總共900元。\n接聽：我會轉達。";
    let r = read(&b, "zh-TW", &[], opening, json!({"outcome": "need_owner", "summary": "店家報價，等你決定", "quotes": [{"line": 2, "quote": "總共900元", "total_minor": 90000, "currency": "TWD"}],
        "commitments": [{"line": 1, "quote": "我想預訂兩盒", "text": "預訂兩盒", "kind": "order", "owner_yes": ""}]}));
    assert_eq!(r.outcome.summary, "店家報價，等你決定");
    let r = read(&b, "zh-TW", &[], opening, json!({"outcome": "done", "summary": "兩盒 900 元", "confirmed": {"line": 2, "quote": "總共900元"}, "accepted": false, "quotes": [{"line": 2, "quote": "總共900元", "total_minor": 90000, "currency": "TWD"}]}));
    assert_eq!((r.outcome.outcome.as_str(), r.outcome.summary.as_str()), ("done", "兩盒 900 元"));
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
