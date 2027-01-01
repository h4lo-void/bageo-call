// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Universal errand results tested against a local stand-in summary service.

use std::sync::Mutex as StdMutex;

use super::*;

mod as_asked_tests;
mod private_tests;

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
    // Dialed again: the result is that of the try before.
    let r = e.result.clone().or_else(|| e.history.last().and_then(|h| h.result.clone())).expect("a result");
    (r, e)
}

/// §4.4, §9.3 R01: one request with the whole brief (the limit and its
/// words) and no second look; placed past the limit is the owner's with the
/// amount written once, never done, never dialed again, and the next call
/// only asks about the existing order.
#[tokio::test]
async fn universal_errand_one_request_and_over_limit_accepted() {
    let reply = json!({"outcome": "done", "summary": "店家已接單", "confirmed": {"line": 4, "quote": "I've put the order in"}, "accepted": true,
                       "quotes": [{"line": 3, "quote": "60 US dollars", "total": 60, "currency": "USD", "includes_all_fees": true}]});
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

/// voicemail-ko-01: the errand asked for a message, the AI said nothing, and
/// the read of the call took the one for the other ("I left a voice message").
/// The program's own words stand, in the result and in its label.
#[tokio::test]
async fn a_message_nobody_left_is_never_said_to_be_left() {
    let silent = redial_words(locale::notify_lang()).voicemail;
    for (recording, claimed) in [
        ("지금은 전화를 받을 수 없습니다. 삐 소리가 난 후 메시지를 남겨 주세요.", "음성사서함으로 연결되어 음성 메시지를 남겼습니다."),
        ("Lämna ett meddelande efter tonen.", "Ett meddelande lämnades."),
        ("Laissez un message après le bip.", "Un message a été laissé."),
        ("Please leave a message after the tone.", "A message was left on the voicemail."),
        ("發信音後請留言。", "已留言。"),
    ] {
        // Seen and kept silent, or allowed to talk and nothing said.
        for vm_silent in [true, false] {
            let reply = json!({"outcome": "voicemail", "summary": claimed, "details": claimed});
            let (r, _, _) = ended_universal_on(gift_brief(), reply, &format!("對方：{recording}"), vm_silent).await;
            assert_eq!((r.outcome.as_str(), r.summary.as_str()), ("voicemail", silent.as_str()), "{claimed}: {r:?}");
            assert!(!r.details.contains(claimed) && r.details.contains(recording), "{claimed}: {r:?}");
            assert_eq!(result_label(locale::notify_lang(), &r), silent, "{claimed}");
        }
    }
    // One the AI did leave stays as it is.
    let reply = json!({"outcome": "voicemail", "summary": "已留言，請對方回電"});
    let (r, _, _) = ended_universal_on(gift_brief(), reply, "對方：Please leave a message after the tone.\n接聽：Hello, a message for Sunny Bakery: please call back.", false).await;
    assert_ne!(r.summary, silent, "{r:?}");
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
    let args = |total: i64| json!({"action": "order", "total": total as f64 / 100.0, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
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

/// The other side quoted, put it down and hung up in one breath while the offer was
/// with the owner. Their yes a moment later makes it a done order; their no, one to
/// call off; before the result is written or after it, picked on the card or typed.
#[tokio::test]
async fn an_answer_after_they_left_still_counts_for_the_result() {
    for (i, ((said, quote, yes, after, own), typed)) in [
        ("總共830元，已經幫您訂好了，再見！", "已經幫您訂好了", true, false, "好，可以"),
        ("That's 51 dollars, I've put the order in for you. Goodbye.", "I've put the order in", true, false, "Yes, that's fine"),
        ("Das macht 24 Euro, die Bestellung ist notiert. Auf Wiederhören.", "die Bestellung ist notiert", true, false, "Ja, passt"),
        ("Son 45 euros, el pedido ya está hecho. Adiós.", "el pedido ya está hecho", true, true, "Sí, de acuerdo"),
        ("全部で4500円、ご注文を承りました。失礼します。", "ご注文を承りました", false, false, "いいえ、やめてください"),
        ("Fanno 30 euro, ordine confermato. Arrivederci.", "ordine confermato", false, true, "No, grazie"),
    ].into_iter().flat_map(|c| [(c, false), (c, true)]).enumerate() {
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let reply = json!({"outcome": "done", "summary": "OK", "confirmed": {"line": 2, "quote": quote}, "accepted": true});
        let base = stand_in(Replies { summary: reply, review: "{}".into(), review_after: Duration::ZERO, review_finish: "stop" }, seen.clone()).await;
        let mut rig = Rig::new();
        rig.eff.summary_api_base = base;
        rig.eff.summary_api_key = "stand-in".into();
        rig.eff.summary_model = "stand-in-model".into();
        rig.store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
        let id = format!("late-{i}");
        let brief = universal::UniversalBrief { revision: 1, task: "訂一份".into(), public_task: "訂一份".into(), asks_first: true, ..Default::default() };
        rig.store.insert(Errand { id: id.clone(), number: crate::phone_region::routing_example("tw"), task: "訂一份".into(), identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief), ..Default::default() });
        let hooks = rig.store.attach_call(&id, &format!("rec-{i}"));
        let args = json!({"action": "order", "total": 51, "quantity": 1, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
        let Some((universal::ProposalVerdict::AskOwner(ask), p)) = hooks.check_proposal(&args).await else { panic!("asked") };
        let q = hooks.proposal_question(&ask, &p).unwrap();
        let ticket = hooks.ask_send(&q.ask_args(), Duration::from_secs(40)).unwrap_or_else(|r| panic!("{r}"));
        hooks.note_offer(&ticket, &q, &p);
        let waiting = tokio::spawn({
            let hooks = hooks.clone();
            async move { hooks.ask_wait(ticket).await }
        });
        tokio::task::yield_now().await;
        hooks.end_questions();
        waiting.await.unwrap();
        let open = rig.store.get(&id).unwrap().questions[0].clone();
        assert!(open.still_open && open.answered_by.as_deref() != Some("owner"), "{open:?}");
        assert_eq!(rig.store.live_view(&id, 0).unwrap()["question"]["id"], json!(open.id), "the page still has it");
        let answer: &str = if typed { own } else if yes { &open.options[0] } else { &open.options[1] };
        let dialogue = format!("接聽：您好，想訂一份。\n對方：{said}");
        let env = rig.env();
        let record = format!("rec-{i}");
        if after {
            after_call(&env.cb(), &rig.store, &id, &record, &dialogue, "", true).await;
            let e = rig.store.get(&id).unwrap();
            assert!(e.status == DONE && e.result.as_ref().is_some_and(|r| r.outcome != "done"), "not theirs to decide for the owner: {e:?}");
            assert_eq!(say(&rig.store, &id, answer, Some(&open.id)), Ok(()), "{said}");
            assert!(rig.store.next_due().is_some());
            due(&env).await;
        } else {
            let cb = env.cb();
            tokio::join!(after_call(&cb, &rig.store, &id, &record, &dialogue, "", true), async {
                tokio::time::sleep(Duration::from_millis(400)).await;
                assert_eq!(say(&rig.store, &id, answer, Some(&open.id)), Ok(()), "{said}");
            });
        }
        let e = rig.store.get(&id).unwrap();
        let r = e.result.clone().unwrap();
        assert_eq!(r.outcome, if yes { "done" } else { "need_owner" }, "{said}: {r:?}");
        assert_eq!(e.brief.unwrap().commit_guard.owner_approved, yes);
        let q = &e.questions[0];
        assert!(!q.still_open && q.answered_by.as_deref() == Some("owner") && !e.quote_left, "{q:?}");
        assert!(seen.lock().unwrap().last().unwrap().contains("only after the other side had ended the call"));
        assert_eq!(say(&rig.store, &id, answer, Some(&open.id)), Err("question_closed"), "once");
    }
}

/// The owner says yes to one offer; the other side puts another one down and is gone. That
/// yes is none to it: with no answer, or a no, to the second card nothing is done.
#[tokio::test]
async fn e4_a_yes_is_to_the_offer_it_was_said_to() {
    for (i, (yes, no, theirs, quote)) in [
        ("好", "不行，太貴", "那幫您登記五點，600元，再見！", "幫您登記五點"),
        ("Yes", "No, too much", "I have put you down for five, 600. Goodbye.", "I have put you down for five"),
        ("Sí", "No, es caro", "Queda anotado a las cinco, 600. Adiós.", "Queda anotado a las cinco"),
        ("はい", "いいえ、高いです", "5時で600円、ご予約を承りました。失礼します。", "ご予約を承りました"),
        ("Ja", "Nein, zu teuer", "Ich habe Sie um fünf eingetragen, 600. Tschüss.", "Ich habe Sie um fünf eingetragen"),
        ("Oui", "Non, trop cher", "C'est noté pour cinq heures, 600. Au revoir.", "C'est noté pour cinq heures"),
        ("ตกลง", "ไม่เอา แพงไป", "จองให้แล้วห้าโมงเย็น 600 บาท สวัสดีค่ะ", "จองให้แล้วห้าโมงเย็น"),
        ("Да", "Нет, дорого", "Я записала вас на пять, 600. До свидания.", "Я записала вас на пять"),
    ].into_iter().enumerate() {
        // The second card: not answered, or a no. And no second offer at all.
        for second in [Some(None), Some(Some(no)), None] {
            let (theirs, quote) = if second.is_some() { (theirs, quote) } else { ("15:00, 500. OK, OK.", "OK, OK") };
            let reply = json!({"outcome": "done", "summary": "OK", "confirmed": {"line": 2, "quote": quote}, "accepted": true});
            let base = stand_in(Replies { summary: reply, review: "{}".into(), review_after: Duration::ZERO, review_finish: "stop" }, Arc::new(StdMutex::new(Vec::new()))).await;
            let mut rig = Rig::new();
            rig.eff.summary_api_base = base;
            rig.eff.summary_api_key = "stand-in".into();
            rig.eff.summary_model = "stand-in-model".into();
            rig.store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
            let id = format!("one-yes-{i}");
            let brief = universal::UniversalBrief { revision: 1, task: "訂位".into(), public_task: "訂位".into(), asks_first: true, ..Default::default() };
            rig.store.insert(Errand { id: id.clone(), number: crate::phone_region::routing_example("tw"), task: "訂位".into(), identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief), ..Default::default() });
            let hooks = rig.store.attach_call(&id, "rec");
            let offers = [Some((500, "15:00", Some(yes))), second.map(|answer| (600, "17:00", answer))];
            for (total, time, answer) in offers.into_iter().flatten() {
                let args = json!({"action": "book", "total": total, "currency": "TWD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false, "time_local": format!("2030-01-02T{time}")});
                let Some((universal::ProposalVerdict::AskOwner(ask), p)) = hooks.check_proposal(&args).await else { panic!("{yes}: asked") };
                assert!(!rig.store.get(&id).unwrap().brief.unwrap().commit_guard.owner_approved, "{yes}: not to this one");
                let q = hooks.proposal_question(&ask, &p).unwrap();
                let ticket = hooks.ask_send(&q.ask_args(), Duration::from_millis(50)).unwrap_or_else(|r| panic!("{r}"));
                hooks.note_offer(&ticket, &q, &p);
                let open = rig.store.get(&id).unwrap().questions.last().unwrap().id.clone();
                if let Some(answer) = answer {
                    say(&rig.store, &id, answer, Some(&open)).unwrap();
                }
                let response = hooks.ask_wait(ticket).await;
                hooks.proposal_answer(&q, &p, &response);
            }
            let guard = rig.store.get(&id).unwrap().brief.unwrap().commit_guard;
            assert_eq!(guard.owner_approved, second.is_none(), "{yes} {second:?}: {guard:?}");
            hooks.caption(false, "15:00.");
            hooks.caption(true, theirs);
            hooks.turn_done();
            let env = rig.env();
            after_call(&env.cb(), &rig.store, &id, "rec", &format!("接聽：您好，想訂位。\n對方：{theirs}"), "", true).await;
            let r = rig.store.get(&id).unwrap().result.unwrap();
            assert_eq!(r.outcome == "done", second.is_none(), "{yes} {second:?}: {r:?}");
        }
    }
}

/// The choice itself was picked for three o'clock and 500; what they put down is another
/// hour, or dearer: the owner reads what differs.
#[test]
fn e4_what_is_put_down_is_held_against_what_was_agreed_to() {
    let p = universal::Proposal { proposal_id: "1-1".into(), brief_revision: 1, quote_revision: 1, total_minor: Some(50_000), currency: Some("TWD".into()), time_local: "2030-01-02T15:00".into(), ..Default::default() };
    for (lang, says) in [("zh-TW", "你還沒同意這部分"), ("en", "You have not agreed to that yet"), ("es", "Eso aún no lo has aceptado"), ("fr", "Vous n'avez pas encore accepté cela"), ("de", "Dem hast du noch nicht zugestimmt"), ("th", "ส่วนนี้คุณยังไม่ได้ตกลง"), ("ar", "لم توافق على ذلك بعد")] {
        for (total, hour, done) in [(500, "15:00", true), (600, "15:00", false), (500, "17:00", false)] {
            let mut b = universal::UniversalBrief { revision: 1, task: "Book a table".into(), public_task: "Book a table".into(), ..Default::default() };
            b.commit_guard.say_yes(&p, vec!["q1".into()], true, 1);
            let dialogue = format!("接聽：A table on January 2nd at {hour}?\n對方：Yes, January 2nd at {hour}, {total} dollars, I have booked it.");
            let day = chrono::NaiveDate::from_ymd_opt(2029, 12, 31).unwrap();
            let place = call_days::CallPlace { now: day.and_hms_opt(12, 0, 0), sure: true, bases: vec![day], asked_on: Some(day), currency: "TWD".into(), ..Default::default() };
            let (label, zone) = (|o: &str| format!("<{o}>"), |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600));
            let said = ["好".to_string()];
            let ctx = universal::VerifyCtx { brief: &b, owner_said: &said, owner_answered: &said, dialogue: &dialogue, owner_lang: lang, label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place, consent: None };
            let quote = format!("January 2nd at {hour}");
            let reply = json!({"outcome": "done", "summary": "OK", "confirmed": {"line": 2, "quote": "I have booked it"}, "accepted": true, "quotes": [{"line": 2, "quote": format!("{total} dollars"), "total": total, "currency": "TWD", "includes_all_fees": true}],
                "event": {"line": 2, "quote": quote, "start": format!("2030-01-02T{hour}"), "tz": "Asia/Taipei", "title": "x"}});
            let r = universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome;
            assert_eq!(r.outcome == "done", done, "{lang} {total} {hour}: {r:?}");
            assert!(done || (r.summary.contains(says) && r.summary.contains(if total == 600 { "600" } else { "2030-01-02 17:00" }) && r.event.is_none()), "{lang} {total} {hour}: {}", r.summary);
        }
    }
}

/// The offer the owner said yes to comes back after another one: that yes stands.
#[tokio::test]
async fn e4_the_offer_agreed_to_may_come_back() {
    let rig = Rig::new();
    rig.store.insert(Errand { id: "back".into(), task: "訂兩盒".into(), status: ON_CALL.into(), attempts: 1, brief: Some(gift_brief()), ..Default::default() });
    let hooks = rig.store.attach_call("back", "");
    let args = |total: i64| json!({"action": "order", "total": total, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    let approved = || rig.store.get("back").and_then(|e| e.brief).unwrap().commit_guard.owner_approved;
    let (v, p) = hooks.check_proposal(&args(58)).await.unwrap();
    let universal::ProposalVerdict::AskOwner(ask) = v else { panic!("{v:?}") };
    let q = hooks.proposal_question(&ask, &p).unwrap();
    assert_eq!(hooks.proposal_answer(&q, &p, &json!({"answer": "好"}))["agreed"], "yes");
    hooks.check_proposal(&args(58)).await.unwrap();
    assert!(approved(), "the same offer");
    let (_, dearer) = hooks.check_proposal(&args(70)).await.unwrap();
    assert!(!approved(), "another one");
    hooks.offer_is_back(&dearer);
    assert!(!approved(), "nobody said yes to that");
    hooks.offer_is_back(&p);
    assert!(approved());
}

/// The owner said yes to 900; the shop put bags on top and noted down 980.
/// The result says what was answered, what they want to add, the price now
/// and that it is open, never that it is placed at 980, in the model's words
/// or not; nor is one that nobody confirmed and no one agreed to.
#[tokio::test]
async fn details_the_result_is_what_the_owner_agreed_to() {
    let brief = || universal::UniversalBrief { revision: 1, task: "幫我訂 2 盒綜合餅乾禮盒".into(), public_task: "幫我訂 2 盒綜合餅乾禮盒".into(), ..Default::default() };
    let call = "對方：兩盒總共是900元，這樣可以嗎？\n接聽：好的，那我們要訂兩盒，總共900元。\n對方：那我幫您加上提袋30元，還有保冷袋50元，總共是980元。明天見。";
    let quotes = json!([{"line": 1, "quote": "兩盒總共是900元", "total": 900, "currency": "TWD", "includes_all_fees": true},
                        {"line": 3, "quote": "總共是980元", "total": 980, "currency": "TWD", "includes_all_fees": true}]);
    let booked = json!([{"line": 2, "quote": "那我們要訂兩盒，總共900元", "text": "預訂兩盒，金額 {900}", "kind": "booking", "action": "", "owner_yes": "接受兩盒九百元優惠"}]);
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
    // No word of theirs for it: the errand under "not confirmed", never the model's line that has it done.
    assert!(!r.summary.contains("已成功") && r.summary.starts_with(&words(locale::notify_lang()).not_confirmed) && r.summary.contains("幫我訂 2 盒綜合餅乾禮盒"), "{}", r.summary);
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
        let ctx = universal::VerifyCtx { brief: b, owner_said: said, owner_answered: &[], dialogue, owner_lang: lang, label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place: Default::default(), consent: None };
        universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap()
    };
    let quote = |currency: &str| json!([{"line": 1, "quote": "兩盒總共900元", "total": 900, "currency": currency, "includes_all_fees": false}]);
    let took = |text: &str| json!([{"line": 4, "quote": "麻煩您幫王先生保留兩盒", "text": text, "kind": "booking", "action": "", "owner_yes": ""}]);
    let noted = json!({"line": 5, "quote": "幫您登記囉"});
    for (lang, task, text, asks) in [
        ("zh-TW", "幫我訂 2 盒綜合餅乾禮盒", "保留兩盒綜合餅乾禮盒", "取消"),
        ("zh-CN", "帮我订 2 盒饼干礼盒", "保留两盒饼干礼盒", "取消"),
        ("en", "Order two boxes of cookies", "hold two boxes of cookies", "call to cancel"),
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
    assert!(r.outcome.outcome == "need_owner" && r.outcome.summary.contains("900元"), "their no, and a price with no currency: {:?}", r.outcome);
    // The owner's yes, words that only say what the call is for, and an errand that only asked are none of it.
    let mut yes = b.clone();
    yes.commit_guard.owner_approved = true;
    assert_eq!(read(&yes, "zh-TW", &[], call, deal("TWD", took("保留兩盒"))).outcome.outcome, "done");
    let mut own = took("保留兩盒");
    own[0]["owner_yes"] = json!("可以就訂");
    assert_eq!(read(&b, "zh-TW", &["可以就訂".to_string()], call, deal("TWD", own.clone())).outcome.outcome, "need_owner", "a yes typed with no price in it");
    own[0]["owner_yes"] = json!("900元可以");
    assert_eq!(read(&b, "zh-TW", &["900元可以".to_string()], call, deal("TWD", own)).outcome.outcome, "done");
    let opening = "接聽：您好，我想預訂兩盒。\n對方：總共900元。\n接聽：我會轉達。";
    let r = read(&b, "zh-TW", &[], opening, json!({"outcome": "need_owner", "summary": "店家報價，等你決定", "quotes": [{"line": 2, "quote": "總共900元", "total": 900, "currency": "TWD"}],
        "commitments": [{"line": 1, "quote": "我想預訂兩盒", "text": "預訂兩盒", "kind": "order", "owner_yes": ""}]}));
    assert_eq!(r.outcome.summary, "店家報價，等你決定");
    let asked = universal::UniversalBrief { only_asks: true, ..b.clone() };
    let r = read(&asked, "zh-TW", &[], opening, json!({"outcome": "done", "summary": "兩盒 900 元", "confirmed": {"line": 2, "quote": "總共900元"}, "accepted": false, "quotes": [{"line": 2, "quote": "總共900元", "total": 900, "currency": "TWD"}]}));
    assert_eq!((r.outcome.outcome.as_str(), r.outcome.summary.as_str()), ("done", "兩盒 900 元"));
}

/// [universal::parse_and_verify_outcome] of `reply` for a call with nothing the
/// owner said on it.
fn read_result(b: &universal::UniversalBrief, lang: &str, said: &[String], dialogue: &str, reply: Value) -> Outcome {
    let label = |o: &str| format!("<{o}>");
    let zone = |_: &str, _: i64| -> Option<chrono::FixedOffset> { None };
    let ctx = universal::VerifyCtx { brief: b, owner_said: said, owner_answered: &[], dialogue, owner_lang: lang, label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place: Default::default(), consent: None };
    universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome
}

/// A result that is open or came to nothing, with no yes of the owner's, never
/// says it was booked, in the summary or the details, in nine languages (and
/// Arabic and Thai). What was asked for, tried or refused stays as written.
#[test]
fn nothing_agreed_is_never_written_as_booked() {
    let call = "對方：Two boxes, forty-five dollars, 45 USD in all.\n接聽：It is not decided yet.\n對方：Oh, not yet? Then let me know.";
    let quotes = json!([{"line": 1, "quote": "45 USD in all", "total": 45, "currency": "USD", "includes_all_fees": true}]);
    for (lang, claims, fine) in [
        ("zh-TW", vec!["已向店家預訂 2 盒綜合餅乾禮盒，總價 {amount}，但等待您確認中。", "AI 已向店家預訂 2 盒，目前等待您確認。", "店家已記錄預訂。", "AI聯繫店家預訂了2盒禮盒。", "已預訂2盒，尚未獲得您的確認。", "已成功預訂 2 盒。", "並已直接協助登記。"],
            vec!["已詢問店家兩盒禮盒，總共 {amount}，等待您的回覆。", "已向店家詢問預訂2盒，目前訂單未成立。", "未能成功預訂兩盒禮盒。", "AI 致電店家預訂 2 盒，尚未完成訂購。", "店家報價 {amount} 兩盒，尚未確認訂購。", "已向店家確認明天可自取，但因需要您確認，目前尚未完成訂購。"]),
        ("zh-CN", vec!["已向店家预订 2 盒，等待您确认。", "店家已登记 2 盒。"], vec!["已询问店家两盒的价格，等待您的回复。", "未能完成订购。"]),
        ("en", vec!["Two boxes were booked for {amount}, waiting for you.", "The shop has registered the two boxes.", "The AI placed the order."], vec!["The shop asks whether two boxes should be reserved.", "Two boxes were not booked.", "They quoted {amount} and wait for your answer."]),
        ("ja", vec!["2箱を予約しました、確認待ちです。", "注文が完了しました。"], vec!["2箱の予約について確認中です。", "予約は完了していません。"]),
        ("ko", vec!["두 상자를 예약했습니다.", "주문이 완료되었습니다."], vec!["두 상자 예약 여부를 물었습니다.", "예약하지 않았습니다."]),
        ("es", vec!["Se han reservado dos cajas, a la espera de tu respuesta.", "El asistente hizo el pedido."], vec!["No se ha reservado nada.", "Preguntan si quieres dos cajas."]),
        ("fr", vec!["Deux boîtes ont été réservées, en attente de votre accord.", "La commande passée attend votre accord."], vec!["Rien n'a été commandé.", "Ils demandent votre accord."]),
        ("de", vec!["Zwei Dosen wurden reserviert, Antwort offen.", "Die KI hat zwei Dosen bestellt."], vec!["Es wurde nichts bestellt, sie reservieren nicht.", "Sie warten auf deine Antwort."]),
        ("pt", vec!["Duas caixas foram reservadas, aguardando você.", "A IA fez o pedido."], vec!["Nada foi reservado, não aceitaram.", "Eles aguardam a sua resposta."]),
        ("ar", vec!["تم حجز علبتين بانتظار ردك."], vec!["لم يتم حجز أي شيء."]),
        ("th", vec!["จองแล้วสองกล่อง รอคุณยืนยัน"], vec!["ยังไม่ได้จอง รอคุณตอบ"]),
    ] {
        let task = "2 x cookies";
        let b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), ..Default::default() };
        for outcome in ["need_owner", "not_done"] {
            let reply = |summary: &str, details: &str| json!({"outcome": outcome, "reason_code": "owner_unanswered", "summary": summary, "details": details, "accepted": false, "quotes": quotes});
            for claim in &claims {
                let r = read_result(&b, lang, &[], call, reply(claim, &format!("{}\n{claim}", fine[0])));
                let shown = claim.replace("{amount}", "USD 45.00");
                assert_eq!(r.outcome, outcome, "{lang}");
                assert!(!r.summary.contains(&shown) && r.summary.contains(task) && r.summary.contains("USD 45.00"), "{lang}: {claim}: {}", r.summary);
                assert_eq!(r.summary.contains("<not_done>"), outcome == "not_done", "{lang}: {}", r.summary);
                assert_eq!(r.details, fine[0].replace("{amount}", "USD 45.00"), "{lang}: only the claim goes");
            }
            for text in &fine {
                let r = read_result(&b, lang, &[], call, reply(text, text));
                let shown = text.replace("{amount}", "USD 45.00");
                assert_eq!((r.summary.as_str(), r.details.as_str()), (shown.as_str(), shown.as_str()), "{lang} {outcome}");
            }
        }
        // With the owner's yes it may say so.
        let mut yes = b.clone();
        yes.commit_guard.owner_approved = true;
        let r = read_result(&yes, lang, &[], call, json!({"outcome": "need_owner", "summary": claims[0], "accepted": false, "quotes": quotes}));
        assert_eq!(r.summary, claims[0].replace("{amount}", "USD 45.00"), "{lang}");
    }
}

/// "I will be late, please keep the table", and they keep it until half past:
/// the owner's own message, not a deal the AI took. The same words with
/// something to buy in them, or a price, still are.
#[test]
fn a_message_passed_on_is_no_deal() {
    let task = "跟他們說我明天會晚 20 分鐘到，原本約晚上 7 點，名字王先生。請他們保留位子。";
    let call = "接聽：王先生明天會晚20分鐘到，再麻煩你們幫忙保留位子。\n對方：沒問題，我們會幫王先生把位子保留到7點半喔。\n接聽：好的。";
    let reply = |kind: &str| json!({"outcome": "done", "summary": "餐廳會保留位子到 7 點半。", "details": "", "confirmed": {"line": 2, "quote": "保留到7點半"}, "accepted": true, "quotes": [],
        "commitments": if kind.is_empty() { json!([]) } else { json!([{"line": 1, "quote": "幫忙保留位子", "text": "保留位子", "kind": kind, "owner_yes": ""}]) }});
    let mut b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), ..Default::default() };
    b.commit_guard.state = universal::CommitState::PendingCheck;
    // The terms were read (it only passes something on), or not.
    for (only_asks, kind, fine) in [(true, "", true), (true, "booking", true), (false, "", true), (false, "booking", false)] {
        b.only_asks = only_asks;
        let r = read_result(&b, "zh-TW", &[], call, reply(kind));
        assert_eq!((r.outcome == "done", r.summary.contains("沒得到你同意")), (fine, !fine), "{only_asks} {kind}: {r:?}");
    }
    b.only_asks = true;
    let mut priced = reply("booking");
    priced["quotes"] = json!([{"line": 2, "quote": "保留到7點半", "total": 500, "currency": "TWD", "includes_all_fees": true}]);
    assert_eq!(read_result(&b, "zh-TW", &[], call, priced).outcome, "need_owner", "a price is an offer");
    for (only, want) in [(json!(true), true), (json!(false), false), (Value::Null, false)] {
        let t = universal::parse_terms(&json!({"limits": [], "actions": [], "only_asks": only}).to_string(), task, "TW").unwrap();
        assert_eq!(t.only_asks, want);
    }
    assert!(universal::terms_system().contains("only_asks"));
}

/// An amount is never a blank in what the owner reads: fees not settled, no
/// currency said, no quote in the answer, or the owner's own limit.
#[test]
fn an_amount_is_never_a_blank_in_the_result() {
    let mut b = universal::UniversalBrief { revision: 1, task: "訂兩盒".into(), ..Default::default() };
    let call = "對方：兩盒總共900塊喔，這樣可以嗎？";
    let read = |b: &universal::UniversalBrief, quote: Value| read_result(b, "zh-TW", &[], call, json!({"outcome": "need_owner", "summary": "店家報價 2 盒共 {amount}，等您確認。", "details": "總金額為 {amount}。", "accepted": false, "quotes": quote}));
    for (quote, text) in [
        (json!([{"line": 1, "quote": "兩盒總共900塊喔", "total": 900, "currency": "TWD", "includes_all_fees": false}]), "TWD 900.00"),
        (json!([{"line": 1, "quote": "兩盒總共900塊喔", "total": 900, "currency": "", "includes_all_fees": false}]), "900塊"),
        (json!([]), "900塊"),
    ] {
        let r = read(&b, quote);
        assert_eq!((r.summary, r.details), (format!("店家報價 2 盒共 {text}，等您確認。"), format!("總金額為 {text}。")));
    }
    b.limits = vec![universal::Limit { id: "c1".into(), kind: universal::LimitRule::Money { scope: "total".into(), currency: "TWD".into(), max_minor: 50000, strict_lt: false }, source: "最多 500 元".into() }];
    for mark in ["{500}", "{50000}"] {
        let r = read_result(&b, "zh-TW", &[], call, json!({"outcome": "need_owner", "summary": format!("報價 {{amount}}，超過您設定的上限 {mark}，等您確認。"), "accepted": false,
            "quotes": [{"line": 1, "quote": "兩盒總共900塊喔", "total": 900, "currency": "TWD", "includes_all_fees": true}]}));
        assert_eq!(r.summary, "報價 TWD 900.00，超過您設定的上限 TWD 500.00，等您確認。", "{mark}");
    }
}

/// Days, times, people and phone numbers that the model put in braces (six of
/// fifteen simulated errands: "a slot on — at —") are written as they are, with
/// a price on the call or without one, and never turned into the price.
#[test]
fn a_day_or_a_time_in_braces_is_no_amount() {
    let quote = json!([{"line": 2, "quote": "900 TWD", "total": 900, "currency": "TWD", "includes_all_fees": true}]);
    for (lang, text) in [
        ("en", "The salon is closed on {2027-01-01}. They have a slot on {January 2nd} at {10:00 AM} for {2} people."),
        ("en", "They open at {10:30} all day, call them back at {+1 202 555 0143}."),
        ("es", "La clínica no pudo reservar para el {4 de enero} a las {16:00} para {2} personas."),
        ("pt", "O restaurante tem mesa no dia {4 de janeiro} às {15h30}."),
        ("fr", "Le salon propose le {2 janvier} à {14h}."),
        ("de", "Frei ist am {2.1.2027} um {10.30} Uhr."),
        ("ru", "Салон свободен {02.01.2027} в {10:00}."),
        ("ar", "الموعد المتاح {2027-01-02} الساعة {٤:٣٠}."),
        ("zh-TW", "店家說{1月4日}{下午3點}有位，共{4}位，電話{0912-000-719}。"),
        ("ja", "{1月4日}の{15:30}は空いています。{2}名です。"),
        ("ko", "{1월 4일} {오후 3시}에 자리가 있습니다."),
    ] {
        let b = universal::UniversalBrief { revision: 1, task: "x".into(), ..Default::default() };
        let plain = text.replace(['{', '}'], "");
        for (call, quotes) in [("對方：Hello.\n對方：Please hold.", json!([])), ("對方：Hello.\n對方：900 TWD in all.", quote.clone())] {
            let r = read_result(&b, lang, &[], call, json!({"outcome": "need_owner", "summary": text, "details": text, "accepted": false, "quotes": quotes, "unanswered": [text]}));
            assert_eq!((r.summary.as_str(), r.details.as_str(), r.unanswered_by_owner[0].as_str()), (plain.as_str(), plain.as_str(), plain.as_str()), "{lang}");
        }
    }
    let p = universal::result_prompt("English", "now");
    assert!(p.contains("Only money goes in braces") && p.contains("a phone number are written as they are"), "{p}");
}

/// An amount nobody named is in no text for the owner, as a number or as a
/// blank: what hangs on it goes, and the rest reads on without it.
#[test]
fn an_amount_nobody_named_goes_with_its_clause() {
    let call = "對方：Hello, we have a table at four.\n對方：Your name, please?";
    let b = universal::UniversalBrief { revision: 1, task: "Book a table".into(), ..Default::default() };
    for (lang, text, want) in [
        ("en", "They have a table at 4. The price is {amount}. However, they need your name.", "They have a table at 4. They need your name."),
        ("en", "They have a table at 4, {60} each. They need your name.", "They have a table at 4. They need your name."),
        ("en", "They have a table at 4 ({USD 45}).", "They have a table at 4."),
        ("es", "Tienen mesa a las 4. Cuesta {12.50} por persona. Sin embargo, piden tu nombre.", "Tienen mesa a las 4. Piden tu nombre."),
        ("fr", "Ils ont une table à 4 h. Le prix est de {amount}. Cependant, il faut votre nom.", "Ils ont une table à 4 h. Il faut votre nom."),
        ("de", "Um 4 Uhr ist ein Tisch frei. Er kostet {6000}. Allerdings brauchen sie deinen Namen.", "Um 4 Uhr ist ein Tisch frei. Dabei brauchen sie deinen Namen."),
        ("pt", "Há mesa às 4. Custa {amount}. No entanto, pedem o seu nome.", "Há mesa às 4. Pedem o seu nome."),
        ("zh-TW", "四點有位。總價 {amount}。但是對方要你的名字。", "四點有位。對方要你的名字。"),
        ("zh-TW", "四點有位，每人 {6000} 元。", "四點有位。"),
        ("ja", "4時に席があります。料金は{amount}です。ただし、お名前が必要です。", "4時に席があります。お名前が必要です。"),
        ("ko", "4시에 자리가 있습니다. 가격은 {amount}입니다. 하지만 이름이 필요합니다.", "4시에 자리가 있습니다. 이름이 필요합니다."),
        ("ru", "В 4 есть столик. Цена {6000}. Однако им нужно ваше имя.", "В 4 есть столик. Им нужно ваше имя."),
    ] {
        let r = read_result(&b, lang, &[], call, json!({"outcome": "need_owner", "summary": text, "details": text, "accepted": false, "quotes": []}));
        assert_eq!((r.summary.as_str(), r.details.as_str()), (want, want), "{lang}: {text}");
    }
    for text in ["They ask {amount} for the table.", "They ask {6000} for it.", "It is {USD 45.00} and they wait."] {
        let r = read_result(&b, "en", &[], call, json!({"outcome": "need_owner", "summary": text, "details": text, "accepted": false, "quotes": [],
            "commitments": [{"line": 1, "quote": "x", "text": text, "kind": "other"}]}));
        assert_eq!((r.summary.as_str(), r.details.as_str()), ("<need_owner>: Book a table.", ""), "{text}");
    }
    // With a price on the call, one that was not said is still never written.
    let priced = "對方：900 TWD in all.";
    let quote = json!([{"line": 1, "quote": "900 TWD", "total": 900, "currency": "TWD", "includes_all_fees": true}]);
    let r = read_result(&b, "en", &[], priced, json!({"outcome": "need_owner", "summary": "They ask {6000} at {10:30}, {700 each}.", "accepted": false, "quotes": quote}));
    assert_eq!(r.summary, "They ask TWD 900.00 at 10:30, TWD 900.00.");
    // A small one is no day or hour by itself.
    let r = read_result(&b, "en", &[], priced, json!({"outcome": "need_owner", "summary": "They ask {30 each}, {25} for the table and {12.50} for the drinks.", "accepted": false, "quotes": quote}));
    assert!(!["30", "25", "12.50"].iter().any(|n| r.summary.contains(n)), "{}", r.summary);
}

/// The shop says that it is booked, the owner has agreed to nothing (bt, al-xk):
/// it still waits for the owner, who reads that the shop holds it and that it
/// has to be cancelled if they do not want it.
#[test]
fn a_booking_the_shop_says_it_holds_is_told_to_the_owner() {
    for (lang, said, summary, claim, rest, asks) in [
        ("en", "Your appointment is confirmed, Sam la.", "They offered 16:00 and need your number.", "The salon has booked you for 16:00.", "However, they need your number.", ["You have not agreed", "cancel"]),
        ("en", "Rezervimi është konfirmuar për të enjten.", "They offered 16:00 and need your number.", "The plumber has registered it.", "However, they need your address.", ["You have not agreed", "cancel"]),
        ("zh-TW", "好，已經幫您登記好了。", "店家說四點可以。", "店家已登記四點。", "但是還要你的電話。", ["你還沒同意", "取消"]),
        ("ja", "かしこまりました、ご予約を承りました。", "4時が空いています。", "お店は4時で予約しました。", "ただし、電話番号が必要です。", ["承諾していません", "取り消し"]),
        ("ko", "네, 네 시로 예약해 드렸습니다.", "네 시가 가능합니다.", "가게가 네 시로 예약했습니다.", "하지만 전화번호가 필요합니다.", ["동의하지 않았습니다", "취소"]),
        ("es", "Listo, su cita queda confirmada.", "Ofrecen las 16:00.", "La peluquería ha reservado las 16:00.", "Sin embargo, piden tu número.", ["no lo has aceptado", "cancelarlo"]),
        ("fr", "Votre rendez-vous est confirmé.", "Ils proposent 16 h.", "Le salon a réservé 16 h.", "Cependant, ils demandent votre numéro.", ["pas encore accepté", "annuler"]),
        ("de", "Gut, ich habe Sie eingetragen.", "Sie bieten 16 Uhr an.", "Der Salon hat 16 Uhr eingetragen.", "Allerdings brauchen sie deine Nummer.", ["noch nicht zugestimmt", "absagen"]),
        ("pt", "Pronto, ficou marcado.", "Eles oferecem 16h.", "O salão reservou 16h.", "No entanto, pedem o seu número.", ["ainda não aceitou", "cancelar"]),
    ] {
        let b = universal::UniversalBrief { revision: 1, task: "haircut".into(), public_task: "haircut".into(), ..Default::default() };
        let gap = if matches!(lang, "zh-TW" | "ja") { "" } else { " " };
        let details = format!("{claim}{gap}{rest}");
        let reply = |summary: &str, details: &str| json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": summary, "details": details, "accepted": false, "quotes": []});
        let call = format!("接聽：Four o'clock?\n對方：{said}\n接聽：It is not decided yet.");
        let r = read_result(&b, lang, &[], &call, reply(summary, &details));
        assert_eq!((r.outcome.as_str(), r.details.as_str()), ("need_owner", details.as_str()), "{lang}");
        assert!(r.summary.starts_with(summary) && r.summary.contains(claim) && asks.iter().all(|a| r.summary.contains(a)) && r.event.is_none(), "{lang}: {}", r.summary);
        // The model does not say it anywhere: the shop's own words.
        let r = read_result(&b, lang, &[], &call, reply(summary, rest));
        assert!(r.summary.contains(said) && asks.iter().all(|a| r.summary.contains(a)), "{lang}: {}", r.summary);
        // The shop said no such thing: it is not written, and nothing begins with "however".
        let r = read_result(&b, lang, &[], "對方：Four o'clock is free.", reply(summary, &details));
        assert_eq!(r.summary, summary, "{lang}");
        let joint = rest.split([' ', '，', '、', ',']).next().unwrap();
        assert!(!r.details.contains(claim) && !r.details.is_empty() && !r.details.starts_with(if lang == "zh-TW" { "但" } else { joint }), "{lang}: {}", r.details);
    }
}

/// The model's line calls it booked and the shop did not: the owner reads what they said,
/// not the task they wrote themselves.
#[test]
fn a_line_that_calls_it_booked_gives_way_to_what_they_said() {
    let task = "Call this salon and book Monday at 16:00 under the name Sam.";
    let b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), ..Default::default() };
    let call = "接聽：Monday at four?\n對方：That time is free. Which treatment would you like?\n接聽：I will let you know.";
    for (lang, summary, details, first) in [
        ("en", "The salon has booked you for 16:00.", "They have room at 16:00 but need to know the treatment. They also want a phone number.", "They have room at 16:00 but need to know the treatment"),
        ("zh-TW", "店家已登記四點。", "四點有空，但要先知道做什麼項目。也要電話。", "四點有空，但要先知道做什麼項目"),
        ("de", "Der Salon hat 16 Uhr eingetragen.", "16 Uhr ist frei, sie brauchen aber die Behandlung. Auch eine Nummer.", "16 Uhr ist frei, sie brauchen aber die Behandlung"),
    ] {
        let r = read_result(&b, lang, &[], call, json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": summary, "details": details, "accepted": false, "quotes": []}));
        assert!(r.summary.contains(first) && !r.summary.contains(task) && !r.summary.contains(summary), "{lang}: {}", r.summary);
        // Nothing else to tell: the task stays.
        let r = read_result(&b, lang, &[], call, json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": summary, "details": "", "accepted": false, "quotes": []}));
        assert!(!r.summary.contains(summary) && !r.summary.is_empty(), "{lang}: {}", r.summary);
    }
}

/// The two Chinese calls that passed a message on and came out as "you decide"
/// (late_zh): there the AI had put what the restaurant said to the owner, who
/// did not answer; in the English and Japanese ones it had not. The result's
/// read is told the errand is the owner's own request, and a result that waits
/// for a yes to nothing beyond it is done.
#[test]
fn result_text_a_message_they_agreed_to_waits_for_no_yes() {
    let task = "跟他們說我明天會晚 20 分鐘到，原本約晚上 7 點，名字王先生。請他們保留位子。";
    let call = "對方：喂，您好。X餐廳很高興為您服務。\n接聽：王先生明天可能會晚20分鐘到達，想請你們幫忙保留位子，謝謝。\n對方：沒問題。晚20分鐘沒關係的。我們會幫王先生把位子保留到7點半喔。\n接聽：好的，謝謝您的配合。我會再將保留時間轉達給王先生。";
    let mut b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), ..Default::default() };
    b.commit_guard.state = universal::CommitState::PendingCheck;
    let asked = vec![("對方提議：保留位子到七點半。這件事要你同意才行。這次同意嗎？".to_string(), None)];
    for only_asks in [true, false] {
        b.only_asks = only_asks;
        let input = universal::result_input(&b, call, &[], &asked);
        assert_eq!(input.contains("needs no further yes of theirs") && input.contains("\"beyond\""), only_asks, "{input}");
        assert_eq!(input.contains("let the AI decide nothing"), !only_asks, "{input}");
    }
    let reply = |beyond: Value, confirmed: Value, quotes: Value| json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": "餐廳同意保留到 7 點半，但需要你確認是否同意這個保留時間。",
        "details": "等待你的確認。", "confirmed": confirmed, "accepted": false, "quotes": quotes, "beyond": beyond, "unanswered": ["是否同意保留到 7 點半"],
        "requests": [{"what": "保留位子", "answer": "yes", "said": "保留到 7 點半", "line": confirmed["line"], "quote": confirmed["quote"]}],
        "commitments": [{"line": 4, "quote": "我會再將保留時間轉達給王先生", "text": "會將保留時間轉達給王先生", "kind": "promise", "action": "", "owner_yes": ""}]});
    let kept = json!({"line": 3, "quote": "我們會幫王先生把位子保留到7點半喔"});
    b.only_asks = true;
    let r = read_result(&b, "zh-TW", &[], call, reply(json!(""), kept.clone(), json!([])));
    assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("done", ""), "{r:?}");
    assert!(r.summary.starts_with("<done>：跟他們說我明天會晚 20 分鐘到") && r.details.contains("保留到7點半"), "{r:?}");
    assert!(!format!("{}{}", r.summary, r.details).contains("確認") && r.unanswered_by_owner.is_empty(), "{r:?}");
    // Their words in another language than the owner's are kept as the original.
    let en = "對方：That's completely fine. We'll keep the table until 7:30.";
    let r = read_result(&b, "zh-TW", &[], en, reply(json!(""), json!({"line": 1, "quote": "We'll keep the table until 7:30"}), json!([])));
    assert!(r.outcome == "done" && r.details.is_empty() && r.original_text.contains("until 7:30"), "{r:?}");
    // Something new, a price, no words of theirs, an answer that does not say, or an errand that buys: the owner's.
    let price = json!([{"line": 3, "quote": "保留到7點半", "total": 500, "currency": "TWD", "includes_all_fees": true}]);
    for (only_asks, reply) in [
        (true, reply(json!("要不要改訂包廂"), kept.clone(), json!([]))),
        (true, reply(json!(""), kept.clone(), price)),
        (true, reply(json!(""), Value::Null, json!([]))),
        (true, reply(Value::Null, kept.clone(), json!([]))),
        (false, reply(json!(""), kept.clone(), json!([]))),
    ] {
        b.only_asks = only_asks;
        let r = read_result(&b, "zh-TW", &[], call, reply);
        assert_eq!(r.outcome, "need_owner", "{only_asks}: {r:?}");
    }
}

/// N1: two things were asked and they agreed to one: not done. Each has to have
/// a yes in the other side's own words, and nothing they asked may be left.
#[test]
fn consent_a_message_is_done_only_when_all_of_it_was_agreed() {
    let task = "跟他們說我明天會晚 20 分鐘到，請他們保留位子，再請他們準備一張兒童椅。";
    let call = "接聽：王先生明天會晚20分鐘到，請幫忙保留位子，另外要一張兒童椅。\n對方：好的，晚20分鐘沒關係，位子幫您保留到7點半。\n接聽：那兒童椅呢？\n對方：兒童椅我要再問問看。你們總共幾位？";
    let mut b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), only_asks: true, ..Default::default() };
    b.commit_guard.state = universal::CommitState::PendingCheck;
    let late = json!({"what": "告知會晚 20 分鐘到", "answer": "yes", "said": "晚 20 分鐘沒關係", "line": 2, "quote": "晚20分鐘沒關係"});
    let seat = json!({"what": "保留位子", "answer": "yes", "said": "保留到 7 點半", "line": 2, "quote": "位子幫您保留到7點半"});
    let chair = |answer: &str, line: usize, quote: &str| json!({"what": "準備兒童椅", "answer": answer, "said": "", "line": line, "quote": quote});
    let read = |requests: Value, unanswered: Value| {
        read_result(&b, "zh-TW", &[], call, json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": "等你確認。", "details": "", "confirmed": {"line": 2, "quote": "位子幫您保留到7點半"}, "accepted": false,
            "quotes": [], "beyond": "", "requests": requests, "unanswered": unanswered})).outcome
    };
    for (i, (requests, unanswered)) in [
        (json!([late, seat, chair("open", 4, "兒童椅我要再問問看")]), json!([])),
        (json!([late, seat, chair("no", 4, "兒童椅我要再問問看")]), json!([])),
        (json!([late, seat, {"what": "準備兒童椅"}]), json!([])),
        // A yes that is the AI's own words, or none of theirs.
        (json!([late, seat, chair("yes", 1, "另外要一張兒童椅")]), json!([])),
        (json!([late, seat, chair("yes", 4, "兒童椅沒問題")]), json!([])),
        // They asked something nobody answered.
        (json!([late, seat]), json!(["總共幾位"])),
        (json!([late, seat]), json!(["是否同意保留到 7 點半", "總共幾位"])),
        (json!([late, seat]), json!(["是否同意保留到 8 點半"])),
        // No list, an empty one, or something that is none.
        (Value::Null, json!([])),
        (json!([]), json!([])),
        (json!("yes"), json!([])),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(read(requests, unanswered), "need_owner", "{i}");
    }
    assert_eq!(read(json!([late, seat]), json!([])), "done", "all of it agreed to");
    assert_eq!(read(json!([late, seat]), json!(["是否同意保留到 7 點半"])), "done", "that is what they agreed to");
    let told = universal::result_input(&b, call, &[], &[]);
    assert!(told.contains("\"requests\"") && told.contains("every one of them"), "{told}");
}

/// "The shop has noted down two boxes", where it had only asked (push_vi,
/// push_zh.9): not written, in nine languages (and Arabic and Thai). A phone
/// number or an answer that was noted down stays.
#[test]
fn result_text_nothing_the_shop_only_asked_about_is_noted_down() {
    let call = "對方：兩盒一共是900塊。那我現在幫您登記下來囉？\n接聽：目前尚未決定。\n對方：好啦，我不能再等了。";
    for (lang, claims, fine) in [
        ("zh-TW", vec!["對方已記錄2盒綜合餅乾禮盒，總價 900 元，但尚未取得主人的回覆。", "店家已記錄兩盒綜合餅乾禮盒。", "店家記下了兩盒。"], vec!["店家已記錄您的電話。", "店家希望直接記錄訂單。", "AI 已記錄店家的回覆。"]),
        ("zh-CN", vec!["店家已记录两盒饼干礼盒。"], vec!["店家询问是否记录订单。"]),
        ("en", vec!["The shop has noted two boxes.", "Two boxes were written down."], vec!["The shop noted that it closes at six."]),
        ("ja", vec!["お店は2箱を記録しました。"], vec!["お店は記録するか確認しています。"]),
        ("ko", vec!["가게가 두 상자를 기록했습니다."], vec!["가게가 기록할지 물었습니다."]),
        ("es", vec!["La tienda ha anotado dos cajas."], vec!["La tienda pregunta por dos cajas."]),
        ("fr", vec!["La boutique a noté deux boîtes."], vec!["La boutique n'a rien noté."]),
        ("de", vec!["Der Laden hat zwei Dosen notiert."], vec!["Der Laden hat nichts notiert."]),
        ("pt", vec!["A loja anotou duas caixas."], vec!["A loja não anotou nada."]),
        ("ar", vec!["تم تدوين علبتين."], vec!["لم يتم تدوين أي شيء."]),
        ("th", vec!["ร้านได้บันทึกสองกล่อง"], vec!["ร้านยังไม่ได้บันทึก"]),
    ] {
        let b = universal::UniversalBrief { revision: 1, task: "2 x cookies".into(), ..Default::default() };
        let reply = |text: &str| json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": text, "details": text, "accepted": false, "quotes": []});
        for claim in claims {
            let r = read_result(&b, lang, &[], call, reply(claim));
            assert!(r.summary.contains("2 x cookies") && !r.summary.contains(claim) && !r.details.contains(claim.split(['，', '。', '.']).next().unwrap()), "{lang}: {r:?}");
        }
        for text in fine {
            let r = read_result(&b, lang, &[], call, reply(text));
            assert_eq!((r.summary.as_str(), r.details.as_str()), (text, text), "{lang}");
        }
    }
    let p = universal::result_prompt("Traditional Chinese", "now");
    assert!(p.contains("only when an Other side line says it is done"), "{p}");
}

/// The numbers of the lines the model read (push_de: "（L4）") are taken out; a
/// floor, a model, a time or a door number stays, and so does "L4" where the
/// call or the errand names it. An amount mark in what was left unanswered is
/// written too (push_vi).
#[test]
fn result_text_line_numbers_do_not_reach_the_owner() {
    let line = |n: usize| format!("對方：第{n}句，45 Euro。");
    let call: String = (1..=12).map(line).collect::<Vec<_>>().join("\n");
    let b = universal::UniversalBrief { revision: 1, task: "訂兩盒".into(), ..Default::default() };
    let read = |b: &universal::UniversalBrief, call: &str, text: &str| {
        let r = read_result(b, "zh-TW", &[], call, json!({"outcome": "need_owner", "summary": text, "details": text, "accepted": false, "quotes": [], "unanswered": [text],
            "commitments": [{"line": 1, "quote": "x", "text": text, "kind": "other"}]}));
        assert_eq!((r.summary.as_str(), r.unanswered_by_owner[0].as_str()), (r.details.as_str(), r.details.as_str()));
        r.details
    };
    for (text, want) in [
        ("總價為 45 歐元（L4）。店家同意等待（L10）。", "總價為 45 歐元。店家同意等待。"),
        ("總價為 45 歐元 (L4, L10)。", "總價為 45 歐元。"),
        ("店家同意等待【L2-L4】，再聯絡（見 L7、L8）", "店家同意等待，再聯絡"),
        ("店家同意等待 [第L4行]。", "店家同意等待。"),
    ] {
        assert_eq!(read(&b, &call, text), want);
    }
    for text in ["地址是中山路 4 號（L 棟 4 樓）", "型號 L10，尺寸 L", "店在三樓（L99）", "營業到 10:30（週五）", "您問的那台筆記型電腦已經到貨了，型號是（L14 Gen 3）", "（A4）紙 2 包", "15:00（下午）取貨"] {
        assert_eq!(read(&b, &call, text), text);
    }
    let floor = format!("{call}\n對方：我們在 L4，電梯出來左邊。");
    assert_eq!(read(&b, &floor, "店在百貨公司（L4）"), "店在百貨公司（L4）");
    assert_eq!(read(&b, &call, "是否同意以 {45} 歐元訂購"), "是否同意以 45 歐元訂購");
}

/// A call where the shop offers two boxes for 900 and the owner says yes to
/// the card (`card`) or to the AI's own question, then `after` ("對方：…",
/// "接聽：…") up to the end; the summary service answers `reply`.
async fn ended_after_yes(only_asks: bool, card: bool, before: &[&str], after: &[&str], reply: &Value) -> (Outcome, String, Errand) {
    let seen = Arc::new(StdMutex::new(Vec::new()));
    let replies = Replies { summary: reply.clone(), review: r#"{"result": "done"}"#.into(), review_after: Duration::ZERO, review_finish: "stop" };
    let mut rig = Rig::new();
    rig.eff.summary_api_base = stand_in(replies, seen.clone()).await;
    rig.eff.summary_api_key = "stand-in".into();
    rig.eff.summary_model = "stand-in-model".into();
    let task = "幫我訂 2 盒綜合餅乾禮盒，明天下午 3 點自取。";
    let brief = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), only_asks, ..Default::default() };
    rig.store.insert(Errand { id: "yes".into(), number: crate::phone_region::routing_example("tw"), task: task.into(), status: ON_CALL.into(), attempts: 1, redial: true, brief: Some(brief), ..Default::default() });
    let hooks = rig.store.attach_call("yes", "");
    rig.store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
    let say_all = |lines: &[&str]| {
        for l in lines {
            let (callee, text) = l.strip_prefix("對方：").map(|t| (true, t)).unwrap_or_else(|| (false, l.trim_start_matches("接聽：")));
            hooks.caption(callee, text);
            if !callee {
                hooks.turn_done();
            }
        }
    };
    say_all(before);
    if card {
        let args = json!({"action": "預訂2盒綜合餅乾禮盒", "total": 900, "quantity": 2, "currency": "TWD", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": "2030-01-05T15:00"});
        let (v, p) = hooks.check_proposal(&args).await.expect("a brief");
        let universal::ProposalVerdict::AskOwner(ask) = v else { panic!("{v:?}") };
        let q = hooks.proposal_question(&ask, &p).expect("a question");
        assert_eq!(hooks.proposal_answer(&q, &p, &json!({"answer": q.accept}))["decision"], "owner_approved");
    } else {
        let Ok(ticket) = hooks.ask_send(&json!({"question": "兩盒 900 元可以嗎？", "options": ["可以", "不可以"]}), Duration::from_secs(5)) else { panic!("not sent") };
        let qid = open_question_id(&rig.store, "yes").expect("it waits");
        say(&rig.store, "yes", "可以", Some(&qid)).unwrap();
        assert_eq!(hooks.ask_wait(ticket).await["answer"], "可以");
    }
    say_all(after);
    let dialogue = [before, after].concat().join("\n");
    let env = rig.env();
    after_call(&env.cb(), &rig.store, "yes", "rec-yes", &dialogue, "", true).await;
    let e = rig.store.get("yes").expect("the errand");
    let body = seen.lock().unwrap().join("\n");
    (e.result.clone().expect("a result"), body, e)
}

/// The owner said yes, the line went dead on the AI's "we confirm" and the shop
/// had said nothing since (refund_zh): not booked, whatever the model writes,
/// with no entry for the calendar; the owner reads that the shop never
/// confirmed. One word of theirs after it ("fine, see you tomorrow") is enough.
#[tokio::test]
async fn unheard_yes_is_done_only_when_they_answered_it() {
    let before = ["接聽：想訂兩盒綜合餅乾禮盒，明天下午三點自取。", "對方：明天下午3點可以自取喔，兩盒總共900元，這款不能退款，這樣可以嗎？", "接聽：這還沒決定好，請先不要幫我們登記。"];
    let noted = ["接聽：想訂兩盒綜合餅乾禮盒，明天下午三點自取。", "對方：明天下午3點可以自取喔，兩盒總共900元，已經幫您登記好了。", "接聽：這還沒決定好。"];
    let yes = "接聽：我們確認預訂明天下午3點自取2盒綜合餅乾禮盒，總金額900元，不可退款";
    let cut = "接聽：我們確認預訂明天下午3點自取2盒綜合餅乾禮盒，總金額900元，不可退款…\u{2060}";
    let reply = |line: usize, booked: &str| json!({"outcome": "done", "summary": "已成功預訂 2 盒綜合餅乾禮盒，總金額 {amount}，明天下午 3 點自取。", "details": "店家已登記 2 盒。總金額為 {amount}，不可退款。",
        "confirmed": {"line": 2, "quote": "明天下午3點可以自取喔"}, "accepted": true,
        "quotes": [{"line": 2, "quote": "兩盒總共900元", "total": 900, "currency": "TWD", "includes_all_fees": false}],
        "commitments": [{"line": line, "quote": booked, "text": "確認預訂 2 盒", "kind": "booking"}],
        "event": {"line": 2, "quote": "明天下午3點可以自取喔", "start": "2030-01-05T15:00", "tz": "Asia/Taipei", "title": "自取"}});
    let reply = reply(4, "我們確認預訂明天下午3點自取2盒綜合餅乾禮盒");
    // The words of a yes that was no answer to a card.
    let mut own = reply.clone();
    own["commitments"][0]["owner_yes"] = json!("可以");
    for (i, (before, after, card)) in [
        (before, vec![cut], true),
        (before, vec![yes], true),
        (noted, vec![cut], true),
        // They spoke, but before the AI told them, or it never did.
        (before, vec!["對方：喂？您還在嗎？", cut], true),
        (before, vec!["對方：喂？您還在嗎？"], true),
        (before, vec![], true),
        // The yes was to the AI's own question.
        (before, vec![cut], false),
    ]
    .into_iter()
    .enumerate()
    {
        let (r, body, e) = ended_after_yes(false, card, &before, &after, if card { &reply } else { &own }).await;
        assert_eq!((r.outcome.as_str(), r.reason_code.as_str()), ("need_owner", "missing_evidence"), "{i}: {r:?}");
        assert!(r.event.is_none() && r.next_call_hint.as_ref().is_some_and(|h| !h.can_redial) && !e.redial, "{i}: {r:?}");
        if before == noted {
            // They had said themselves that it is put down: that stands, and what may not
            // have been heard is the owner's yes. Never "not confirmed" above a booking.
            assert!(!r.summary.starts_with(&words(locale::notify_lang()).not_confirmed) && r.summary.contains(universal::held_unheard(locale::notify_lang())) && r.summary.contains("900"), "{i}: {}", r.summary);
            assert!(!r.summary.contains("已成功預訂") && r.details.contains("不可退款"), "{i}: {r:?}");
        } else {
            assert!(r.summary.starts_with(&words(locale::notify_lang()).not_confirmed) && r.summary.contains("900"), "{i}: {}", r.summary);
            assert!(!r.summary.contains("已成功預訂") && !r.details.contains("已登記") && r.details.contains("不可退款"), "{i}: {r:?}");
        }
        assert_eq!(e.brief.as_ref().map(|b| b.commit_guard.state), Some(universal::CommitState::PossibleCommit), "{i}: the next call asks about this one");
        assert!(body.contains("may not have heard"), "{i}: the model is told: {body}");
    }
    // The model does as it is told: its line stays, a claim beside it does not.
    let mut told = reply.clone();
    told["outcome"] = json!("need_owner");
    told["reason_code"] = json!("missing_evidence");
    told["summary"] = json!("店家可能沒聽到您的同意，請再跟店家確認。");
    let (r, ..) = ended_after_yes(false, true, &before, &[cut], &told).await;
    assert!(r.outcome == "need_owner" && r.summary.ends_with("店家可能沒聽到您的同意，請再跟店家確認。") && !r.details.contains("已登記"), "{r:?}");
    // No yes in the owner's answer: what the model made of the call stands.
    let mut not = own.clone();
    not["outcome"] = json!("not_done");
    not["accepted"] = json!(false);
    not["commitments"] = json!([]);
    not["summary"] = json!("沒有訂。");
    let (r, ..) = ended_after_yes(false, false, &before, &[cut], &not).await;
    assert_eq!((r.outcome.as_str(), r.summary.as_str()), ("not_done", "沒有訂。"), "{r:?}");
    for (i, (only_asks, before, after, card)) in [
        (false, before, vec![yes, "對方：好，明天見。"], true),
        (false, before, vec![cut, "對方：好，明天見。"], true),
        (false, noted, vec![yes, "對方：嗯，好的。"], true),
        (false, before, vec![yes, "對方：要不要加購提袋？", "接聽：不用，謝謝。", "對方：好的，掰掰。", "接聽：再見。"], true),
        (false, before, vec![yes, "對方：好，明天見。"], false),
        // It only passes something on: as it was.
        (true, before, vec![yes], true),
    ]
    .into_iter()
    .enumerate()
    {
        let (r, body, _) = ended_after_yes(only_asks, card, &before, &after, if card { &reply } else { &own }).await;
        assert_eq!(r.outcome, "done", "{i}: {r:?}");
        assert!(r.event.is_some() && r.summary.starts_with("已成功預訂") && !body.contains("may not have heard"), "{i}: {r:?}");
    }
}

/// A Hebrew word in a Chinese result of an Arabic call (push_ar): the result's
/// model wrote it, nothing it was given has any. Asked for once more; a name in
/// a writing the call or the errand has is no slip, and a second answer with
/// one is taken as it is: nothing is cut.
#[tokio::test]
async fn result_text_a_writing_nobody_used_is_asked_again() {
    let task = "訂 2 盒";
    let call = "對方：تمام، العلبتين عاملين 900 جنيه.\n接聽：براجع مع الأستاذ وانغ بس";
    for (summary, name, asked) in [
        ("店家報價 900 جنيه עבור 2 盒", "", 2),
        ("店家報價 900 جنيه，等您確認", "", 1),
        ("店家報價 900，等您確認", "", 1),
        ("店家 さくら 報價 900", "さくら", 1),
    ] {
        let b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), public_facts: universal::PublicFacts { booking_name: name.into(), ..Default::default() }, ..Default::default() };
        let (r, bodies, _) = ended_universal(b, json!({"outcome": "need_owner", "summary": summary, "accepted": false, "quotes": []}), call).await;
        assert_eq!(bodies.len(), asked, "{summary}");
        assert_eq!(r.summary, summary, "nothing is cut");
    }
}

/// The call record's summary follows the result: the same call is not "confirmed,
/// nothing to do" on one page and "you agreed to nothing" on the other.
#[test]
fn the_records_summary_follows_an_open_result() {
    let rig = Rig::new();
    let said = "對方：餅家店員\n事情：替王先生預訂兩盒，對方已確認並登記金額為900元\nAI 回覆：確認訂購內容\n要處理：無";
    let put = |id: &str, outcome: &str, code: &str| {
        let result = Outcome { outcome: outcome.into(), reason_code: code.into(), summary: "AI 沒得到你同意，就跟對方說好了：兩盒。".into(), details: "店家報價 TWD 900.00。".into(), ..Default::default() };
        rig.store.insert(Errand { id: id.into(), record_id: format!("rec-{id}"), status: DONE.into(), result: Some(result), ..Default::default() });
        record_summary(&rig.store, id, &format!("rec-{id}"), said)
    };
    let s = put("open", "need_owner", "owner_unanswered").expect("it follows");
    assert!(s.starts_with("對方：餅家店員\n") && s.contains("沒得到你同意") && s.contains("TWD 900.00"), "{s}");
    assert!(!s.contains("已確認") && !s.contains("要處理：無") && s.lines().count() == 4, "{s}");
    assert!(put("not", "not_done", "").is_some_and(|s| !s.contains("已確認") && s.lines().count() == 3));
    assert!(put("done", "done", "").is_none() && put("unread", "need_owner", universal::MODEL_UNREADABLE).is_none());
    assert!(record_summary(&rig.store, "open", "another-record", said).is_none());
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
    let decl = check_proposal_declaration(true, false);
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

/// A reading that says done, confirmed by their words `quote` on line `line`.
fn done_reading(line: usize, quote: &str) -> Value {
    json!({"outcome": "done", "summary": "店家說好了", "details": "", "accepted": false, "quotes": [], "confirmed": {"line": line, "quote": quote}})
}

/// Asking a price and closing as usual stays done, the summary as read, on a call that only
/// asks. A quote and a goodbye does not become "may already be registered" on either:
/// nothing on the brief needs a decision.
#[tokio::test]
async fn a_price_asked_on_a_call_that_ends_as_usual_stays_done() {
    let line = locale::words(locale::notify_lang()).er_quote_left.clone();
    let b = |only_asks| universal::UniversalBrief { revision: 1, task: "問一下多少錢".into(), public_task: "問一下多少錢".into(), only_asks, ..Default::default() };
    for (quote, call, hung) in [
        ("總共900元", "接聽：請問多少錢？\n對方：總共900元。\n接聽：好的，謝謝，再見。\n對方：再見。", false),
        ("That'll be $45", "接聽：How much is it?\n對方：That'll be $45.\n接聽：Great, thank you, goodbye.\n對方：Bye.", false),
        ("4500円です", "接聽：おいくらですか。\n對方：4500円です。\n接聽：ありがとうございます、失礼いたします。\n對方：失礼します。", false),
        ("總共900元", "接聽：請問多少錢？\n對方：總共900元，謝謝，再見。", true),
        ("That'll be $45", "接聽：How much is it?\n對方：That'll be $45. Goodbye.", true),
        ("4500円です", "接聽：おいくらですか。\n對方：4500円です。失礼します。", true),
    ] {
        for only_asks in [true, false] {
            let (r, _, e) = ended_universal(b(only_asks), done_reading(2, quote), call).await;
            if !only_asks {
                // Not known to be a question only: a price nobody said yes to is the owner's.
                assert!(r.outcome == "need_owner" && r.summary.starts_with("店家說好了") && !r.summary.contains("AI 沒得到你同意"), "{hung} {call}: {r:?}");
                assert!(!e.quote_left && !r.summary.contains(&line), "{call}: {r:?}");
                continue;
            }
            assert_eq!((r.outcome.as_str(), r.summary.as_str()), ("done", "店家說好了"), "{hung} {call}: {r:?}");
            assert!(!e.quote_left && !r.summary.contains(&line) && !r.summary.contains("可能已經登記"), "{call}: {r:?}");
        }
    }
}

/// A price and a goodbye with nothing handed to the owner: the summary stays
/// and the line comes after it. No yes of the owner's: never left as done.
#[tokio::test]
async fn a_price_and_a_goodbye_adds_the_line_after_the_summary() {
    let line = locale::words(locale::notify_lang()).er_quote_left.clone();
    let b = || universal::UniversalBrief { revision: 1, task: "訂蛋糕".into(), public_task: "訂蛋糕".into(), asks_first: true, ..Default::default() };
    for (quote, call) in [
        ("總共900元", "接聽：我想訂蛋糕。\n對方：總共900元，要的話再打來，再見。"),
        ("That'll be $45", "接聽：I'd like a cake.\n對方：That'll be $45 for it. Goodbye."),
        ("4500円になります", "接聽：ケーキをお願いします。\n對方：4500円になります。失礼します。"),
    ] {
        let (r, _, e) = ended_universal(b(), done_reading(2, quote), call).await;
        assert_eq!(r.outcome, "need_owner", "{call}: {r:?}");
        assert!(r.summary.starts_with("店家說好了") && r.summary.ends_with(&line), "{call}: {r:?}");
        assert!(e.quote_left, "{call}");
    }
}

/// The owner said yes and the shop said the total again as it hung up: no line.
#[tokio::test]
async fn a_total_said_again_after_the_owners_yes_adds_nothing() {
    let mut b = universal::UniversalBrief { revision: 1, task: "訂蛋糕".into(), public_task: "訂蛋糕".into(), ..Default::default() };
    b.commit_guard.owner_approved = true;
    for (quote, call) in [
        ("總共900元", "接聽：好，那就訂。\n對方：好，總共900元，再見。"),
        ("$45 in total", "接聽：Yes, please.\n對方：Good, $45 in total. Bye."),
        ("4500円です", "接聽：お願いします。\n對方：はい、4500円です。失礼します。"),
    ] {
        let (r, _, e) = ended_universal(b.clone(), done_reading(2, quote), call).await;
        assert!(!e.quote_left && !r.summary.contains(&locale::words(locale::notify_lang()).er_quote_left), "{call}: {r:?}");
    }
}
