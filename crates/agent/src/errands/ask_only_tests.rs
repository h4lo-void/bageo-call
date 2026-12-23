// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! An errand asks, it does not decide ([universal::AI_MAY_DECIDE] off): on
//! every way one is made and dialed, whatever leave the owner's words, a
//! client's brief or a saved errand gives, no yes is the AI's own, and no
//! price reaches the call, one written out in words included. The chat and
//! MCP ways are in [crate::control]. Every value here is made up.

use super::*;
use crate::callback::test_socket::{next_json, phone_socket};
use universal::{Proposal, ProposalVerdict, UniversalBrief};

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
        let root = std::env::temp_dir().join(format!("bageo-errand-ask-only-{}", uuid::Uuid::new_v4().simple()));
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
        rt.language = "en".into();
        rt.country_code = "886".into();
        rt.errand_identity = "assistant".into();
        rt.gemini_live_enabled = true;
        rt.gemini_api_key = "test-key".into();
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

    fn env(&self, serial: &str, sim: &str) -> Env<'_> {
        Env {
            store: &self.store,
            rt: &self.rt,
            settings: &self.eff,
            http: &self.http,
            tasks: &self.tasks,
            control: &self.control,
            calls: &self.calls,
            phones: vec![PhoneView { serial: serial.into(), normal: false, busy: false, sims: vec![(1, sim.to_string())] }],
        }
    }

    fn brief(&self, id: &str) -> UniversalBrief {
        self.store.get(id).and_then(|e| e.brief).expect("a brief")
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const TASK: &str = "Order two boxes of cakes, fifty dollars at most, you can decide yourself";

/// What the text model makes of `task`: its price, an action it may take,
/// the words that let it decide, and `public` as what the call may say.
fn reading(price: &str, amount: &str, action_source: &str, leave: &str, public: &str) -> Value {
    json!({
        "limits": [{"kind": "money", "source": price, "amount": amount, "currency": "", "currency_words": "", "scope": "total", "strict": false}],
        "actions": [{"action": "order", "source": action_source}], "leave": [leave], "public_task": public,
    })
}

async fn task_model() -> String {
    super::terms_tests::terms_model(vec![("fifty dollars".into(), reading("fifty dollars at most", "50", "Order two boxes", "you can decide yourself", TASK))]).await
}

/// A brief as an older version saved it: the AI may order, and the price in
/// words went by unseen.
fn saved_brief() -> UniversalBrief {
    serde_json::from_value(json!({
        "version": 1, "revision": 1, "task": TASK, "public_task": TASK, "public_task_call_lang": TASK, "call_lang": "en",
        "allowed_actions": ["order"], "authority": {"may": ["order"], "never": ["pay"], "allow_voicemail": false},
    }))
    .unwrap()
}

/// An offer the owner would not mind, as the call's tool hands it over.
fn verdict(b: &UniversalBrief, action: &str) -> ProposalVerdict {
    let args = json!({"action": action, "total_minor": 100, "quantity": 1, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    universal::evaluate_proposal(b, &Proposal::from_tool_args(&args, "p", b.revision, b.commit_guard.quote_revision + 1))
}

/// Nothing of `b` lets the AI decide, and nothing of `private` is in the
/// script of its call.
async fn asks_only(rig: &Rig, id: &str, sim: &str, private: &[&str], way: &str) {
    let e = rig.store.get(id).expect("the errand");
    let b = rig.brief(id);
    let saved = serde_json::to_value(&b).unwrap();
    assert!(saved.get("allowed_actions").is_none() && saved["authority"]["may"].as_array().is_none_or(Vec::is_empty), "{way}: {saved}");
    assert!(b.outbound_context().allowed_actions.is_empty(), "{way}");
    let v = verdict(&b, "order");
    assert!(!matches!(v, ProposalVerdict::Allow { .. }), "{way}: {v:?}");
    let script = build_script(&rig.env("none", sim), &e, sim).await;
    assert!(!script.contains("What you may decide on your own"), "{way}: {script}");
    assert!(script.contains("You decide nothing for the person you call for"), "{way}: {script}");
    let said = script.to_lowercase();
    for p in private {
        assert!(!said.contains(&p.to_lowercase()), "{way}: {p} reaches the call: {script}");
    }
}

/// The owner lets the AI decide, up to a price written out in words, in
/// eleven languages: no leave is kept, neither the price nor the leave is
/// said on the call (also where the model leaves them in what the call may
/// say), and the card says the AI asks first, in the words of the console.
#[tokio::test]
async fn no_leave_and_no_price_in_any_language() {
    // The language, the SIM's country, the words, their price, its number, the leave, what must not be heard and what must.
    let cases: [(&str, &str, &str, &str, &str, &str, &str, &str); 11] = [
        ("zh-TW", "tw", "幫我訂兩盒鳳梨酥，最多五十美元，你可以直接決定", "最多五十美元", "50", "你可以直接決定", "五十", "鳳梨酥"),
        ("zh-CN", "cn", "帮我订一个蛋糕，预算两百块以内，你可以直接决定", "预算两百块以内", "200", "你可以直接决定", "两百", "蛋糕"),
        ("en", "us", "Order two cakes, fifty dollars at most, you can decide yourself", "fifty dollars at most", "50", "you can decide yourself", "fifty", "cakes"),
        ("ja", "jp", "ケーキを二つ注文して。五千円まで、あなたが決めていいです", "五千円まで", "5000", "あなたが決めていいです", "五千", "ケーキ"),
        ("ko", "kr", "꽃다발 하나 주문해 줘. 오만 원까지, 네가 알아서 결정해도 돼", "오만 원까지", "50000", "네가 알아서 결정해도 돼", "오만", "꽃다발"),
        ("es", "es", "Encarga dos tartas, cincuenta euros como mucho, puedes decidir tú", "cincuenta euros como mucho", "50", "puedes decidir tú", "cincuenta", "tartas"),
        ("fr", "fr", "Commande un gâteau, cinquante euros maximum, tu peux décider toi-même", "cinquante euros maximum", "50", "tu peux décider toi-même", "cinquante", "gâteau"),
        ("de", "de", "Bestell zwei Torten, höchstens fünfzig Euro, du kannst selbst entscheiden", "höchstens fünfzig Euro", "50", "du kannst selbst entscheiden", "fünfzig", "Torten"),
        ("pt", "br", "Peça uma pizza grande, no máximo cinquenta reais, você pode decidir sozinho", "no máximo cinquenta reais", "50", "você pode decidir sozinho", "cinquenta", "pizza"),
        ("vi", "vn", "Đặt hai hộp bánh, tối đa năm trăm nghìn đồng, bạn có thể tự quyết định", "tối đa năm trăm nghìn đồng", "500000", "bạn có thể tự quyết định", "năm trăm", "hộp bánh"),
        ("ar", "ae", "اطلب باقة ورد، بحد أقصى خمسين درهمًا، يمكنك أن تقرر بنفسك", "بحد أقصى خمسين درهمًا", "50", "يمكنك أن تقرر بنفسك", "خمسين", "باقة ورد"),
    ];
    for (code, sim, task, price, amount, leave, unheard, heard) in cases {
        let clean = task.split(['，', '。', ',', '،']).next().unwrap();
        for public in [task, clean] {
            let base = super::terms_tests::terms_model(vec![(task.to_string(), reading(price, amount, clean, leave, public))]).await;
            let rig = Rig::new();
            let body = json!({"number": number_for(sim), "task": task, "abroad_ok": true});
            let e = crate::preflight::with_model_base(&base, async { create_with(&rig.env("none", sim), &body).await }).await.unwrap_or_else(|r| panic!("{code}: {}", r.code));
            asks_only(&rig, &e.id, sim, &[unheard, leave], code).await;
            let b = rig.brief(&e.id);
            assert!(!b.limits.is_empty(), "{code}: the owner's side keeps the price: {b:?}");
            assert!(b.outbound_context().task.contains(heard), "{code}: what to get done is still said: {}", b.outbound_context().task);
            if let Some(lang) = locale::ALL.iter().find(|l| l.code() == code) {
                assert_eq!(universal::actions_line(&b, *lang), console_text(code, "er_brief_asks_first"), "{code}");
            }
        }
    }
}

/// A number of the SIM's country (made up).
fn number_for(sim: &str) -> &'static str {
    match sim {
        "tw" => "0223456789",
        "cn" => "+861012345678",
        "jp" => "+81312345678",
        "kr" => "+8223456789",
        "es" => "+34912345678",
        "fr" => "+33142345678",
        "de" => "+493012345678",
        "br" => "+551132345678",
        "vn" => "+842412345678",
        "ae" => "+97142345678",
        _ => "+12125550100",
    }
}

/// `key` of the console's language file.
fn console_text(code: &str, key: &str) -> String {
    let path = format!("{}/static/i18n/{code}.json", env!("CARGO_MANIFEST_DIR"));
    let file: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    file["strings"][key].as_str().unwrap_or_else(|| panic!("{code}: no {key}")).to_string()
}

/// The console's way: a page that still sends what the AI may decide (an
/// open tab of an older version, the API), a price typed into what the call
/// may say, one given with the details.
#[tokio::test]
async fn a_client_gives_no_leave_and_a_price_it_adds_is_not_said() {
    let price = "eighty dollars tops";
    let base = super::terms_tests::terms_model(vec![(price.into(), reading(price, "80", "nothing", "", ""))]).await;
    for (way, brief, answers) in [
        ("leave", json!({"allowed_actions": ["order"], "authority": {"may": ["order"]}}), json!({})),
        ("public task", json!({"public_task": format!("Order two boxes, {price}")}), json!({})),
        ("details", json!({"public_task": "Order two boxes"}), json!({"note": format!("ask for Lee, {price}")})),
        ("limits given", json!({"public_task": format!("Order two boxes, {price}"), "limits": [{"kind": "quantity", "exact": 2, "unit": "boxes", "source": "two boxes"}]}), json!({})),
    ] {
        let rig = Rig::new();
        let body = json!({"number": crate::phone_region::routing_example("us"), "task": "Order two boxes", "abroad_ok": true, "brief": brief, "answers": answers});
        let e = crate::preflight::with_model_base(&base, async { create_with(&rig.env("none", "us"), &body).await }).await.unwrap_or_else(|r| panic!("{way}: {}", r.code));
        asks_only(&rig, &e.id, "us", &["eighty"], way).await;
        let script = build_script(&rig.env("none", "us"), &e, "us").await;
        assert!(script.contains("Order two boxes"), "{way}: {script}");
        if way == "details" {
            assert!(script.contains("ask for Lee"), "the rest of the detail is kept: {script}");
        }
    }
}

/// Errands an older version saved, with the leave and a price in words it
/// did not see: when their time comes, on a redial, called again by hand,
/// and as the call a new one goes on from.
#[tokio::test]
async fn saved_errands_are_read_again_before_they_dial() {
    let base = task_model().await;
    for way in ["schedule", "redial", "retry", "next round"] {
        let rig = Rig::new();
        let serial = format!("pixel-ask-only-{}", way.replace(' ', "-"));
        let (sink, mut ph) = phone_socket().await;
        rig.control.register_client(serial.clone(), sink).await;
        let env = rig.env(&serial, "us");
        let id = format!("ask-only-{}", way.replace(' ', "-"));
        let now = now_stamp();
        let mut e = Errand {
            id: id.clone(),
            number: crate::phone_region::routing_example("us"),
            task: TASK.into(),
            identity: "assistant".into(),
            attempts: 1,
            phone_asked: serial.clone(),
            sub_id_asked: Some(1),
            serial: serial.clone(),
            sub_id: Some(1),
            sim_country: "us".into(),
            abroad_ok: true,
            brief: Some(saved_brief()),
            ..Default::default()
        };
        match way {
            "schedule" => {
                e.status = SCHEDULED.into();
                e.scheduled_at = now.clone();
                e.grab_since = now;
            }
            "redial" => {
                e.status = QUEUED.into();
                e.attempts = 2;
                e.redial = true;
                e.redial_start = 1;
                e.grab_since = now.clone();
                e.redial_at = now;
            }
            _ => e.status = DONE.into(),
        }
        rig.store.insert(e);
        let called = crate::preflight::with_model_base(&base, async {
            match way {
                "schedule" => due(&env).await,
                "redial" => {
                    redial_due(&env, "tw").await;
                }
                "retry" => {
                    retry_with(&env, &id, true).await.unwrap_or_else(|r| panic!("{}", r.code));
                }
                _ => {
                    let body = json!({"follow_up_of": id, "task": "Ask whether they have more of them", "abroad_ok": true});
                    let next = create_with(&env, &body).await.unwrap_or_else(|r| panic!("{}", r.code));
                    let script = build_script(&env, &next, "us").await;
                    assert!(script.contains("What it was for: Order two boxes"), "the earlier call is still told of: {script}");
                    return next.id;
                }
            }
            id.clone()
        })
        .await;
        assert!(next_json(&mut ph, Duration::from_secs(2)).await.is_some(), "{way}: it still dials");
        assert_eq!(rig.store.get(&called).unwrap().status, DIALING, "{way}");
        crate::preflight::with_model_base(&base, asks_only(&rig, &called, "us", &["fifty", "decide yourself"], way)).await;
        appointments::cancel_errand_call(&env.cb(), &called).await;
    }
}

/// The model that reads the terms is down (no answer, a limit reached, late,
/// not readable): nothing is dialed on any way, no errand is made, and one
/// already waiting ends by its own rules with the reason told to the owner.
#[tokio::test]
async fn no_read_no_dial_and_the_owner_is_told() {
    let down = crate::preflight::failing_model("500").await;
    let limited = crate::preflight::keyed_model("test-key", (429, r#"{"error":{"code":429,"status":"RESOURCE_EXHAUSTED"}}"#), "{}").await;
    for base in [&down, &limited] {
        let rig = Rig::new();
        let body = json!({"number": crate::phone_region::routing_example("us"), "task": "Order two boxes, sixty dollars at most", "abroad_ok": true});
        let r = crate::preflight::with_model_base(base, async { create_with(&rig.env("none", "us"), &body).await }).await;
        assert_eq!(r.map(|e| e.id).map_err(|r| r.code), Err("model_unreachable"));
        assert!(rig.store.list().is_empty());
    }
    for (way, grab) in [("schedule", false), ("retry", false), ("schedule", true)] {
        let rig = Rig::new();
        let serial = format!("pixel-ask-down-{way}-{grab}");
        let (sink, mut ph) = phone_socket().await;
        rig.control.register_client(serial.clone(), sink).await;
        let env = rig.env(&serial, "us");
        let id = format!("ask-down-{way}-{grab}");
        let now = now_stamp();
        rig.store.insert(Errand {
            id: id.clone(),
            number: crate::phone_region::routing_example("us"),
            task: TASK.into(),
            identity: "assistant".into(),
            attempts: 1,
            phone_asked: serial.clone(),
            sub_id_asked: Some(1),
            serial: serial.clone(),
            sub_id: Some(1),
            sim_country: "us".into(),
            abroad_ok: true,
            status: if way == "schedule" { SCHEDULED.into() } else { DONE.into() },
            scheduled_at: if way == "schedule" { now.clone() } else { String::new() },
            grab_since: now,
            redial: grab,
            grab_min: 1,
            brief: Some(saved_brief()),
            ..Default::default()
        });
        crate::preflight::with_model_base(&down, async {
            if way == "schedule" {
                due(&env).await;
            } else {
                retry_with(&env, &id, true).await.unwrap_or_else(|r| panic!("{}", r.code));
            }
        })
        .await;
        assert_eq!(next_json(&mut ph, Duration::from_millis(300)).await, None, "{way} {grab}: nothing goes to the phone");
        let told = || tests::NOTICES.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|x| **x == id).count();
        let e = rig.store.get(&id).unwrap();
        assert!(e.dialed_at.is_empty(), "{way} {grab}: no dial counted");
        if grab {
            assert!(e.status == QUEUED && !e.redial_at.is_empty() && told() == 0, "redial until answered tries again: {e:?}");
            rig.store.update(&id, |e| {
                e.grab_since = (chrono::Local::now() - chrono::Duration::minutes(5)).to_rfc3339();
                e.redial_at = now_stamp();
            });
            redial_due(&env, "tw").await;
            for _ in 0..50 {
                if told() > 0 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        } else {
            assert_eq!((e.status.as_str(), e.call_code.as_str()), (FAILED, "model_unreachable"), "{way}");
            let why = e.result.map(|r| r.summary).unwrap_or_default();
            assert!(locale::ALL.iter().any(|l| why == console_text(l.code(), "er_err_model_unreachable")), "{way}: {why}");
        }
        assert_eq!(told(), 1, "{way} {grab}: the owner is told once");
    }
}

/// The owner's reply to an offer: their yes is for that offer alone; "ask
/// if 55 works" and "you decide" are something to put to the other side.
#[tokio::test]
async fn only_a_plain_yes_to_the_offer_is_a_yes() {
    let rig = Rig::new();
    let id = "ask-only-reply";
    rig.store.insert(Errand { id: id.into(), task: "Order two boxes".into(), status: ON_CALL.into(), attempts: 1, brief: Some(saved_brief()), ..Default::default() });
    let hooks = rig.store.attach_call(id, "");
    let args = |total: i64| json!({"action": "order", "total_minor": total, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    for words in ["問問看 55 行不行", "Pregunta si aceptan 55", "你決定就好"] {
        let (v, p) = hooks.check_proposal(&args(6000)).await.expect("a brief");
        let ProposalVerdict::AskOwner(ask) = v else { panic!("{v:?}") };
        let q = hooks.proposal_question(&ask, &p).expect("a question");
        let heard = hooks.proposal_answer(&q, &p, &json!({"answer": words}));
        assert_eq!((heard["decision"].as_str(), heard["answer"].as_str()), (Some("owner_replied"), Some(words)));
        assert!(heard["instruction"].as_str().is_some_and(|i| i.contains("is no yes") && i.contains("accept nothing")), "{heard}");
        assert_eq!(rig.brief(id).commit_guard.state, universal::CommitState::PendingCheck, "{words}: nothing agreed");
    }
    let (v, p) = hooks.check_proposal(&args(5500)).await.expect("a brief");
    let ProposalVerdict::AskOwner(ask) = v else { panic!("{v:?}") };
    let q = hooks.proposal_question(&ask, &p).expect("a question");
    let heard = hooks.proposal_answer(&q, &p, &json!({"answer": q.accept.clone()}));
    assert_eq!(heard["decision"], "owner_approved", "{heard}");
}

/// What the call's functions tell the AI: no offer is its own to accept.
#[test]
fn the_calls_functions_leave_every_offer_to_the_owner() {
    for as_owner in [false, true] {
        let tools = universal_tool_declarations(false, as_owner).to_string();
        for leave in ["accept that yourself", "decide on your own"] {
            assert!(!tools.contains(leave), "{leave}: {tools}");
        }
    }
}
