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
    let args = json!({"action": action, "total": 1, "quantity": 1, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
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
    let args = |total: i64| json!({"action": "order", "total": total as f64 / 100.0, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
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

/// How many exactly, what size and how it is picked up are what the call is
/// for, in eleven languages: the call says them also where the model left
/// them out of its wording (it lists them as limits). The price does not go.
#[tokio::test]
async fn details_exactly_what_the_owner_wants_reaches_the_call() {
    // The language, the SIM's country, the words, how many, the size, how it is picked up, the price, the model's wording.
    let cases: [(&str, &str, &str, &str, &str, &str, &str, &str); 11] = [
        ("zh-TW", "tw", "幫我訂 2 盒綜合餅乾禮盒，八吋的，自取，最多九百元", "2 盒", "八吋", "自取", "最多九百元", "幫我訂綜合餅乾禮盒"),
        ("zh-CN", "cn", "帮我订 3 盒饼干礼盒，大盒的，自取，最多九百块", "3 盒", "大盒的", "自取", "最多九百块", "帮我订饼干礼盒，自取"),
        ("en", "us", "Order two boxes of cookies, eight inch, for pickup, fifty dollars at most", "two boxes", "eight inch", "for pickup", "fifty dollars at most", "Order cookies"),
        ("ja", "jp", "クッキーを2箱注文してください。大きいサイズ、店頭受け取りで。五千円まで", "2箱", "大きいサイズ", "店頭受け取り", "五千円まで", "クッキーを注文してください。店頭受け取りで。"),
        ("ko", "kr", "쿠키 2상자 주문해 주세요. 큰 사이즈, 직접 수령, 오만 원까지", "2상자", "큰 사이즈", "직접 수령", "오만 원까지", "쿠키 주문해 주세요."),
        ("es", "es", "Encarga dos cajas de galletas, tamaño grande, para recoger, cincuenta euros como mucho", "dos cajas", "tamaño grande", "para recoger", "cincuenta euros como mucho", "Encarga galletas para recoger"),
        ("fr", "fr", "Commande deux boîtes de biscuits, grande taille, à emporter, cinquante euros maximum", "deux boîtes", "grande taille", "à emporter", "cinquante euros maximum", "Commande des biscuits, grande taille"),
        ("de", "de", "Bestell zwei Dosen Kekse, große Größe, zur Abholung, höchstens fünfzig Euro", "zwei Dosen", "große Größe", "zur Abholung", "höchstens fünfzig Euro", "Bestell Kekse"),
        ("pt", "br", "Peça duas caixas de biscoitos, tamanho grande, para retirar, no máximo cinquenta reais", "duas caixas", "tamanho grande", "para retirar", "no máximo cinquenta reais", "Peça biscoitos para retirar"),
        ("vi", "vn", "Đặt hai hộp bánh quy, cỡ lớn, tự đến lấy, tối đa năm trăm nghìn đồng", "hai hộp", "cỡ lớn", "tự đến lấy", "tối đa năm trăm nghìn đồng", "Đặt bánh quy"),
        ("ar", "ae", "اطلب علبتين من البسكويت، حجم كبير، للاستلام من المحل، بحد أقصى خمسين درهمًا", "علبتين", "حجم كبير", "للاستلام من المحل", "بحد أقصى خمسين درهمًا", "اطلب البسكويت"),
    ];
    for (code, sim, task, count, size, pickup, price, public) in cases {
        let n = if count.contains('3') { 3 } else { 2 };
        let read = json!({
            "limits": [
                {"kind": "quantity", "source": count, "exact": n, "min": null, "max": null, "unit": ""},
                {"kind": "text", "source": size, "rule": "size"},
                {"kind": "text", "source": pickup, "rule": "pickup"},
                {"kind": "money", "source": price, "amount": "50", "currency": "", "currency_words": "", "scope": "total", "strict": false},
            ],
            "actions": [], "leave": [], "hidden": [price], "public_task": public,
        });
        let base = super::terms_tests::terms_model(vec![(task.to_string(), read)]).await;
        let rig = Rig::new();
        let body = json!({"number": number_for(sim), "task": task, "abroad_ok": true});
        let e = crate::preflight::with_model_base(&base, async { create_with(&rig.env("none", sim), &body).await }).await.unwrap_or_else(|r| panic!("{code}: {}", r.code));
        let heard = rig.brief(&e.id).outbound_context().task;
        for detail in [count, size, pickup] {
            assert!(heard.contains(detail), "{code}: {detail} is gone: {heard}");
        }
        assert!(!heard.contains(price), "{code}: {heard}");
        asks_only(&rig, &e.id, sim, &[price], code).await;
    }
}

/// A number the model drops without a word of it comes back; a most of how
/// many stays off the call, what is counted does not; two pieces ("兩塊") are
/// no price.
#[tokio::test]
async fn details_a_dropped_number_comes_back_and_a_most_stays_hidden() {
    let dropped = "幫我訂明天晚上 7 點 4 位，靠窗";
    let most = "Order at most 40 flyers from the print shop";
    let pieces = "幫我訂兩塊起司蛋糕，明天自取";
    let read = |limits: Value, public: &str| json!({"limits": limits, "actions": [], "leave": [], "hidden": [], "public_task": public});
    let base = super::terms_tests::terms_model(vec![
        (dropped.into(), read(json!([]), "幫我訂明天晚上 7 點，靠窗")),
        (most.into(), read(json!([{"kind": "quantity", "source": "at most 40 flyers", "exact": null, "min": null, "max": 40, "unit": "flyers"}]), most)),
        (pieces.into(), read(json!([{"kind": "quantity", "source": "兩塊", "exact": 2, "min": null, "max": null, "unit": "塊"}]), "幫我訂起司蛋糕，明天自取")),
    ])
    .await;
    let heard = |sim: &'static str, task: &'static str| {
        let base = base.clone();
        async move {
            let rig = Rig::new();
            let body = json!({"number": number_for(sim), "task": task, "abroad_ok": true});
            let e = crate::preflight::with_model_base(&base, async { create_with(&rig.env("none", sim), &body).await }).await.unwrap_or_else(|r| panic!("{task}: {}", r.code));
            rig.brief(&e.id).outbound_context().task
        }
    };
    let said = heard("tw", dropped).await;
    assert!(said.contains("4 位") && said.contains("7 點"), "{said}");
    let said = heard("us", most).await;
    assert!(!said.contains("40") && !said.contains("at most") && said.contains("flyers"), "{said}");
    let said = heard("tw", pieces).await;
    assert!(said.contains("兩塊起司蛋糕"), "{said}");
}

/// The offer's question: a long name is cut between words, the price, how
/// many and when never, and the choice the owner presses is the program's own
/// yes, also once it is cut to a button's length.
#[tokio::test]
async fn details_a_long_offer_keeps_its_terms_and_its_yes() {
    let rig = Rig::new();
    let id = "ask-only-long";
    rig.store.insert(Errand { id: id.into(), task: "Order two boxes".into(), status: ON_CALL.into(), attempts: 1, brief: Some(saved_brief()), ..Default::default() });
    let hooks = rig.store.attach_call(id, "");
    for action in ["order two mixed cookie gift boxes for self-pickup tomorrow afternoon at the shop", "預訂兩盒綜合餅乾禮盒並於明天下午三點整到店自取請幫忙保留到四點以前謝謝您的幫忙", "Παραγγελία δύο κουτιών με ανάμεικτα μπισκότα για παραλαβή αύριο"] {
        let args = json!({"action": action, "total": 55, "quantity": 2, "currency": "USD", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false, "time_local": "2026-12-24T15:00"});
        let (v, p) = hooks.check_proposal(&args).await.expect("a brief");
        let ProposalVerdict::AskOwner(ask) = v else { panic!("{v:?}") };
        let q = hooks.proposal_question(&ask, &p).expect("a question");
        for choice in [&q.accept, &q.decline] {
            assert_eq!(&choice_text(choice), choice, "it fits a button whole");
            assert!(choice.ends_with("USD 55.00 · ×2 · 2026-12-24 15:00"), "{choice}");
        }
        let name = q.accept.split(" · ").next().unwrap().trim_end_matches('…');
        let cut = name.rsplit([':', '：']).next().unwrap().trim();
        let after = action.strip_prefix(cut).unwrap_or_else(|| panic!("{cut} is not the start of {action}"));
        assert!(after.is_empty() || !action.contains(' ') || after.starts_with(' '), "cut inside a word: {cut}|{after}");
    }
}

/// What the call is told: never that there is no budget; while the owner is
/// asked, nothing that sounds like a yes; after their yes, nothing more than
/// what they said yes to.
#[test]
fn details_the_call_is_told_to_make_nothing_up() {
    let script = saved_brief().six_sentence_prompt_block("Hi");
    assert!(script.contains("never say there is one or there is none"), "{script}");
    let waiting = still_asking_context(false, Lang::En, &["Two boxes for 55?"]);
    assert!(!waiting.contains("one or two words only (like okay"), "{waiting}");
    assert!(waiting.contains("heard as a yes") && waiting.contains("must not go in yet"), "{waiting}");
    let yes = universal::owner_reply_for_live(&saved_brief(), &universal::OwnerReply::Approved);
    assert!(yes["instruction"].as_str().is_some_and(|i| i.contains("only what was agreed")), "{yes}");
    // A whole sentence that it is not decided is never cut at its first words.
    for line in ["I'm still waiting for Mr. Wang's answer, so nothing is decided yet.", "還在等王先生的回覆，這筆還沒有決定，請先不要登記。", "Sigo esperando su respuesta, un momento, todavía no está decidido.", "まだお返事を待っているところで、決まっておりません。"] {
        for end in line.char_indices().map(|(i, c)| i + c.len_utf8()) {
            assert!(!waiting_turn_overrun(&line[..end]), "{}", &line[..end]);
        }
    }
}

/// "Redial until answered" with the model down: each look counts as a dial,
/// so the per-minute cap holds it as it does any redial.
#[tokio::test]
async fn details_a_model_out_of_reach_keeps_the_redials_pace() {
    let down = crate::preflight::failing_model("500").await;
    let rig = Rig::new();
    let serial = "pixel-ask-pace";
    let (sink, _ph) = phone_socket().await;
    rig.control.register_client(serial.into(), sink).await;
    let env = rig.env(serial, "us");
    let now = now_stamp();
    rig.store.insert(Errand {
        id: "ask-pace".into(),
        number: crate::phone_region::routing_example("us"),
        task: TASK.into(),
        identity: "assistant".into(),
        attempts: 1,
        phone_asked: serial.into(),
        sub_id_asked: Some(1),
        sim_country: "us".into(),
        abroad_ok: true,
        status: SCHEDULED.into(),
        scheduled_at: now.clone(),
        grab_since: now.clone(),
        redial: true,
        grab_min: 30,
        dialed_at: vec![now; plan::GRAB.per_minute_cap - 1],
        brief: Some(saved_brief()),
        ..Default::default()
    });
    crate::preflight::with_model_base(&down, due(&env)).await;
    let e = rig.store.get("ask-pace").unwrap();
    let next = chrono::DateTime::parse_from_rfc3339(&e.redial_at).unwrap_or_else(|_| panic!("{e:?}"));
    assert!(next.signed_duration_since(chrono::Local::now()).num_seconds() > 30, "the cap holds it: {}", e.redial_at);
}

/// The first price they name goes to the owner as it stands, in eleven
/// languages: nothing is sent back to the other side to make clear, and the
/// question says what they left open and fits its size.
#[test]
fn first_offer_with_something_open_goes_to_the_owner() {
    // The owner's language, what they offer, the price as it was said, its currency, how it is written, "all fees or not" in the question.
    let cases: [(&str, &str, i64, &str, &str, &str); 11] = [
        ("zh-TW", "訂兩盒綜合餅乾禮盒", 900, "TWD", "TWD 900.00", "是否含全部費用"),
        ("zh-CN", "订两盒饼干礼盒", 200, "CNY", "CNY 200.00", "是否含全部费用"),
        ("en", "order two boxes of cookies", 55, "USD", "USD 55.00", "whether all fees are in it"),
        ("ja", "クッキーを2箱注文", 5000, "JPY", "JPY 5000", "費用がすべて込みか"),
        ("ko", "쿠키 두 상자 주문", 50000, "KRW", "KRW 50000", "모든 비용 포함 여부"),
        ("es", "dos cajas de galletas", 55, "EUR", "EUR 55.00", "si incluye todos los gastos"),
        ("fr", "deux boîtes de biscuits", 55, "EUR", "EUR 55.00", "si tous les frais sont compris"),
        ("de", "zwei Dosen Kekse", 55, "EUR", "EUR 55.00", "ob alle Kosten enthalten sind"),
        ("pt", "duas caixas de biscoitos", 55, "BRL", "BRL 55.00", "se inclui todas as taxas"),
        ("vi", "đặt hai hộp bánh quy", 500000, "VND", "VND 500000", "whether all fees are in it"),
        ("ar", "طلب علبتين من البسكويت", 55, "AED", "AED 55.00", "هل يشمل كل الرسوم"),
    ];
    let limits = json!([{"kind": "quantity", "id": "L1", "source": "2", "exact": 2}, {"kind": "time", "id": "L2", "source": "15:00", "local": "15:00"}]);
    for (code, action, total, currency, price, fees) in cases {
        let lang = Lang::parse_any(code).unwrap();
        let b: UniversalBrief = serde_json::from_value(json!({"version": 1, "revision": 1, "task": action, "public_task": action, "limits": limits})).unwrap();
        let ask = |extra: Value| {
            let mut args = json!({"action": action, "total": total, "quantity": 2, "currency": currency, "currency_explicit": true, "includes_all_fees": false, "clarifying_with_callee": false, "time_local": "2026-12-25T15:00"});
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let p = Proposal::from_tool_args(&args, "p", 1, 1);
            match universal::evaluate_proposal(&b, &p) {
                ProposalVerdict::AskOwner(ask) => universal::owner_question(&b, &ask, &p, lang),
                v => panic!("{code}: {v:?}"),
            }
        };
        for (extra, open) in [(json!({}), 1), (json!({"clarifying_with_callee": true}), 2), (json!({"clarifying_with_callee": true, "currency_explicit": false, "quantity": null, "time_local": ""}), 5)] {
            let q = ask(extra);
            for want in [action, price, fees] {
                assert!(q.text.contains(want), "{code}: {want}: {}", q.text);
            }
            assert_eq!(q.text.matches(" / ").count() + 1, open, "{code}: all that is open is named: {}", q.text);
            assert_eq!(one_line(&q.text, QUESTION_MAX_CHARS), q.text, "{code}: the question fits");
            assert!(q.accept.contains(price) && choice_text(&q.accept) == q.accept, "{code}: {}", q.accept);
        }
    }
}

/// What each thing left open looks like to the owner; past their limit is
/// still said; only an offer with nothing in it to ask them, or one after
/// their yes, goes back to the other side, and that is told not to be a yes.
#[tokio::test]
async fn first_offer_what_is_open_and_when_they_are_asked_first() {
    let rig = Rig::new();
    let hooks = |id: &str, number: &str, limits: Value| {
        let brief: UniversalBrief = serde_json::from_value(json!({"version": 1, "revision": 1, "task": "Order two boxes", "public_task": "Order two boxes", "limits": limits})).unwrap();
        rig.store.insert(Errand { id: id.into(), number: number.into(), task: "Order two boxes".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief), ..Default::default() });
        rig.store.attach_call(id, "")
    };
    let limit = |scope: &str| json!([{"kind": "money", "id": "L1", "source": "50 dollars at most", "scope": scope, "currency": "USD", "max_minor": 5000}]);
    let two = json!([{"kind": "quantity", "id": "L1", "source": "two boxes", "exact": 2}]);
    let us = number_for("us");
    for (i, (number, limits, args, wants, not)) in [
        (us, two.clone(), json!({"unit_price": 25, "currency": "USD", "currency_explicit": true, "includes_all_fees": true}), vec!["USD 25.00", "only the price of one", "how many"], "all fees"),
        (number_for("jp"), json!([]), json!({"total": 5000, "currency": "", "includes_all_fees": true}), vec!["JPY 5000", "the currency"], "all fees"),
        (number_for("de"), json!([]), json!({"total": 55, "currency": "", "includes_all_fees": true}), vec!["55.00", "the currency"], "all fees"),
        (us, limit("total"), json!({"total": 60, "currency": "USD", "currency_explicit": true}), vec!["USD 60.00", "Over your limit of USD 50.00", "whether all fees"], "how many"),
        (us, limit("unit"), json!({"total": 120, "quantity": 2, "currency": "USD", "currency_explicit": true}), vec!["USD 120.00", "Over your limit of USD 50.00", "whether all fees"], "only the price"),
        (us, two.clone(), json!({"time_local": "2026-12-25T15:00"}), vec!["2026-12-25 15:00", "how many"], "all fees"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("first-{i}");
        let h = hooks(&id, number, limits);
        let mut full = json!({"action": "order two boxes", "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": false});
        full.as_object_mut().unwrap().extend(args.as_object().unwrap().clone());
        let (v, p) = h.check_proposal(&full).await.expect("a brief");
        let ProposalVerdict::AskOwner(ask) = v else { panic!("{i}: {v:?}") };
        let q = universal::owner_question(&rig.brief(&id), &ask, &p, Lang::En).text;
        assert!(wants.iter().all(|w| q.contains(w)) && !q.contains(not), "{i}: {q}");
    }
    let bare = json!({"action": "order two boxes", "quantity": 2, "currency_explicit": false, "includes_all_fees": false, "clarifying_with_callee": true});
    let (none, _) = hooks("first-none", us, limit("total")).check_proposal(&bare).await.expect("a brief");
    let mut agreed = UniversalBrief { revision: 1, ..Default::default() };
    agreed.commit_guard.owner_approved = true;
    let mut priced = bare.clone();
    priced["total"] = json!(60);
    let after = universal::evaluate_proposal(&agreed, &Proposal::from_tool_args(&priced, "p", 1, 1));
    for v in [none, after] {
        assert!(matches!(v, ProposalVerdict::ClarifyWithCallee(_)), "{v:?}");
        let next = v.to_live_json()["next"].as_str().unwrap_or_default().to_string();
        for want in ["no yes", "nothing is agreed or placed", "must call check_proposal again", "hold, book, order or confirm"] {
            assert!(next.contains(want), "{want}: {next}");
        }
    }
    // The card is on their screen: the same offer with a gap filled in is the same offer.
    let of = |extra: Value| {
        let mut args = json!({"action": "order", "total": 60});
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        Proposal::from_tool_args(&args, "", 0, 0)
    };
    assert!(of(json!({})).same_offer(&of(json!({"currency": "USD", "quantity": 2, "includes_all_fees": true}))));
    assert!(!of(json!({"quantity": 2})).same_offer(&of(json!({"quantity": 3}))) && !of(json!({})).same_offer(&of(json!({"total": 65}))));
}

/// The price is the number they said: 4500 yen is 4500, not 450,000, in the
/// question, in the result and against the owner's limit, for currencies with
/// no decimals, two and three. One above the limit is over it, one at it is not.
#[tokio::test]
async fn price_as_said_is_right_in_every_currency() {
    // The country, the currency, the limit's words, its number, a price at it and one just above, as they are written.
    let cases = [
        ("jp", "JPY", "4500円まで", "4500", json!(4500), "JPY 4500", json!(4501), "JPY 4501"),
        ("kr", "KRW", "45000원까지", "45000", json!(45000), "KRW 45000", json!(45001), "KRW 45001"),
        ("vn", "VND", "450000 VND", "450000", json!(450000), "VND 450000", json!(450001), "VND 450001"),
        ("id", "IDR", "450000 IDR", "450000", json!(450000), "IDR 450000.00", json!(450000.5), "IDR 450000.50"),
        ("us", "USD", "45.50 USD", "45.5", json!(45.5), "USD 45.50", json!(45.51), "USD 45.51"),
        ("de", "EUR", "45 EUR", "45", json!("45.00"), "EUR 45.00", json!(45.01), "EUR 45.01"),
        ("kw", "KWD", "12.345 KWD", "12.345", json!(12.345), "KWD 12.345", json!(12.346), "KWD 12.346"),
    ];
    let label = |o: &str| o.to_string();
    let zone = |_: &str, _: i64| -> Option<chrono::FixedOffset> { None };
    for (country, currency, words, amount, at, at_text, above, above_text) in cases {
        let task = format!("Order two boxes, {words}");
        let read = json!({"limits": [{"kind": "money", "source": words, "amount": amount, "currency": currency, "currency_words": "", "scope": "total", "strict": false}], "actions": [], "leave": [], "public_task": ""});
        let terms = universal::parse_terms(&read.to_string(), &task, country).expect("terms");
        let mut b = UniversalBrief { revision: 1, task: task.clone(), ..Default::default() };
        universal::apply_terms(&mut b, &terms, false, false);
        assert_eq!(b.limits.len(), 1, "{currency}: {b:?}");
        let rig = Rig::new();
        let id = format!("said-{country}");
        rig.store.insert(Errand { id: id.clone(), number: number_for("us").into(), sim_country: country.into(), task, status: ON_CALL.into(), attempts: 1, brief: Some(b.clone()), ..Default::default() });
        let hooks = rig.store.attach_call(&id, "");
        for (said, text, over) in [(&at, at_text, false), (&above, above_text, true)] {
            let args = json!({"action": "order", "total": said, "quantity": 2, "currency": currency, "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
            let (v, p) = hooks.check_proposal(&args).await.expect("a brief");
            let ProposalVerdict::AskOwner(ask) = v else { panic!("{currency}: {v:?}") };
            assert_eq!(ask.why == universal::OwnerWhy::OverLimit, over, "{currency} {text}: {ask:?}");
            let q = hooks.proposal_question(&ask, &p).expect("a question");
            assert!(q.accept.contains(&format!(" {text} ")), "{currency}: {}", q.accept);
            // After the call: the same number, the same money, the same side of the limit.
            let call = format!("對方：That is {} {currency} for both.", said.to_string().trim_matches('"'));
            let ctx = universal::VerifyCtx { brief: &b, owner_said: &[], owner_answered: &[], dialogue: &call, owner_lang: "en", label: &label, zone: &zone, event_title: "Shop" };
            let reply = json!({"outcome": "need_owner", "summary": "They want {amount}, your limit is {LIMIT}".replace("LIMIT", amount), "details": "", "accepted": false,
                "quotes": [{"line": 1, "quote": "for both", "total": said, "currency": currency, "includes_all_fees": true}]});
            let r = universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome;
            assert_eq!(r.reason_code == "over_budget", over, "{currency} {text}: {r:?}");
            assert_eq!(r.summary, format!("They want {text}, your limit is {at_text}"));
        }
        // No currency said: written as the money of the place, with its decimals.
        let args = json!({"action": "order", "total": 45, "currency": "", "currency_explicit": false, "includes_all_fees": true, "clarifying_with_callee": false});
        let unsaid = hooks.offer_of(&args);
        let exp = if country == "de" { 2 } else { universal::minor_exponent(currency) };
        assert_eq!(unsaid.total_minor, Some(45 * 10i64.pow(exp)), "{country}");
    }
    let decl = universal::check_proposal_declaration(CHECK_PROPOSAL)["parameters"]["properties"].clone();
    assert!(decl["total"]["type"] == "NUMBER" && decl.get("total_minor").is_none(), "{decl}");
}

/// The brief of the call where the card said "you set no budget" (limit_ja): a
/// limit of JPY 5000, and "超過就不要訂" kept as an amount no one could read. The
/// limit is compared all the same; of two that can be read, the lower one is
/// named; an amount alone that no one could read is as before.
#[tokio::test]
async fn result_text_a_limit_that_can_be_read_is_always_compared() {
    let money = |id: &str, max: i64, scope: &str| json!({"currency": "JPY", "id": id, "kind": "money", "max_minor": max, "scope": scope, "source": format!("最多 {max} 日圓"), "strict_lt": false});
    let unread = json!({"id": "L5", "kind": "text", "rule": "an amount the program could not read: any price goes to the owner", "source": "超過就不要訂"});
    let rest = [
        json!({"exact": 2, "id": "L1", "kind": "quantity", "source": "2 盒", "unit": "盒"}),
        json!({"id": "L2", "kind": "time", "local": "15:00", "source": "明天下午 3 點", "tz": ""}),
        json!({"id": "L4", "kind": "text", "rule": "超過預算不要訂", "source": "超過就不要訂"}),
    ];
    let over = |limit: &str| format!("超過你設定的上限 {limit}");
    let no_budget = "你沒有設定預算";
    for (i, (limits, total, quantity, want, never)) in [
        (vec![money("L3", 5000, "total"), unread.clone()], 5500, 2, over("JPY 5000"), no_budget),
        (vec![unread.clone(), money("L3", 5000, "total")], 5500, 2, over("JPY 5000"), no_budget),
        (vec![money("L3", 5000, "total"), unread.clone()], 4500, 2, "這件事要你同意才行".to_string(), no_budget),
        (vec![money("L3", 5000, "total"), money("L6", 4000, "total")], 5500, 2, over("JPY 4000"), "5000"),
        (vec![money("L3", 5000, "total"), money("L6", 4000, "total")], 4500, 2, over("JPY 4000"), "5000"),
        (vec![money("L3", 5000, "total"), money("L6", 2000, "unit")], 5500, 2, over("JPY 2000"), "5000"),
        // Another number of boxes too: the price past the limit is still said.
        (vec![money("L3", 5000, "total")], 5500, 3, over("JPY 5000"), no_budget),
        (vec![unread.clone()], 5500, 2, no_budget.to_string(), "上限"),
    ]
    .into_iter()
    .enumerate()
    {
        let all: Vec<Value> = rest.iter().cloned().chain(limits).collect();
        let b: UniversalBrief = serde_json::from_value(json!({"version": 1, "revision": 1, "task": "訂 2 盒", "public_task": "訂 2 盒", "limits": all})).unwrap();
        let args = json!({"action": "預訂2盒綜合餅乾禮盒", "total": total, "quantity": quantity, "currency": "JPY", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false, "time_local": "2026-12-25T15:00"});
        let p = Proposal::from_tool_args(&args, "p", 1, 1);
        let ProposalVerdict::AskOwner(ask) = universal::evaluate_proposal(&b, &p) else { panic!("{i}") };
        let q = universal::owner_question(&b, &ask, &p, Lang::ZhTw).text;
        assert!(q.contains(&want) && !q.contains(never), "{i}: {q}");
    }
}

/// The question a model wrote with "60,0010,000원" in it (raise_ko): the owner
/// reads the price the shop named last; with none to go by, a dash. Numbers
/// that are written as someone writes them stay.
#[tokio::test]
async fn result_text_a_question_never_shows_a_broken_amount() {
    let rig = Rig::new();
    let id = "broken-amount";
    rig.store.insert(Errand { id: id.into(), task: "Order two boxes".into(), status: ON_CALL.into(), attempts: 1, brief: Some(saved_brief()), ..Default::default() });
    let hooks = rig.store.attach_call(id, "");
    rig.store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
    for said in ["쿠키 세트 두 상자요. 총 45,000원인데 괜찮으시죠?", "거기에 종이 가방이랑 쿨러백도 같이 하셔야죠. 그럼 6만 원인데 그냥 이걸로 하시는 게 훨씬 좋아요."] {
        hooks.caption(true, said);
        hooks.caption(false, "네.");
        hooks.turn_done();
    }
    let broken = "상점에서 종이 가방과 쿨러백이 포함된 60,0010,000원 구성을 추천합니다. 수락하시겠습니까?";
    let _ = hooks.ask_send(&json!({"question": broken, "options": ["60,0010,000원에 변경", "기존대로 45,000원에 쿠키만 구매"]}), Duration::from_secs(1)).map_err(|e| e.to_string()).map(|_| ());
    let q = rig.store.get(id).and_then(|e| e.questions.into_iter().last()).expect("a question");
    assert_eq!(q.text, broken.replace("60,0010,000", "60,000"));
    assert_eq!(q.options, vec!["60,000원에 변경".to_string(), "기존대로 45,000원에 쿠키만 구매".to_string()]);
    // An offer's own card: the program's total, also in the words the model gave the action.
    let args = json!({"action": "쿠키 60,0010,000원", "total": 60000, "quantity": 2, "currency": "KRW", "currency_explicit": true, "includes_all_fees": true, "clarifying_with_callee": false});
    let (v, p) = hooks.check_proposal(&args).await.expect("a brief");
    let ProposalVerdict::AskOwner(ask) = v else { panic!("{v:?}") };
    let card = hooks.proposal_question(&ask, &p).expect("a question");
    assert!(card.accept.contains("쿠키 60,000원 · KRW 60000"), "{}", card.accept);
    assert_eq!(universal::mend_amounts("It is 60,0010,000 won now?", ""), "It is — won now?");
    assert_eq!(universal::mend_amounts("Tổng 45.00000.000 đồng?", "Hai hộp là 450.000đ nha.\nLấy lúc 4 giờ ạ."), "Tổng 450,000 đồng?");
    for fine in [
        "$1,234.56 in all", "1.234,56 € zusammen", "₹1,20,000 total", "KRW 60000", "VND 450.000 nhé", "900元，下午3點", "12.345 KWD", "NT$1,200", "45.5 euros",
        "2026.12.25 自取，兩盒 900 元", "R$ 1.500,00", "٩٠٠ جنيه", "1 500 €", "call 02-2345-6789", "IDR 1.250.000", "CHF 1'200.50", "room 4,5,6", "192.168.1.100", "v1.2.300", "25.12.2026 15.00 Uhr",
    ] {
        assert_eq!(universal::mend_amounts(fine, "60,000원"), fine);
    }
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
