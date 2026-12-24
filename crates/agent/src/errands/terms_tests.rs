// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The owner's terms before a universal errand dials (plan of 2026-12-21
//! §4.2): from the owner's own words, through the real ways an errand is
//! made, to what the call hears (`outbound_context`) and what the program
//! lets the AI accept (`evaluate_proposal`, as `check_proposal` runs it).
//! A stand-in text model answers; every value here is made up.

use super::*;
use universal::{LimitRule, OwnerWhy, Proposal, ProposalVerdict, UniversalBrief};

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
        let root = std::env::temp_dir().join(format!("bageo-errand-terms-{}", uuid::Uuid::new_v4().simple()));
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

    fn env(&self, sim: &str) -> Env<'_> {
        Env {
            store: &self.store,
            rt: &self.rt,
            settings: &self.eff,
            http: &self.http,
            tasks: &self.tasks,
            control: &self.control,
            calls: &self.calls,
            phones: vec![PhoneView { serial: format!("pixel-{sim}"), normal: false, busy: false, sims: vec![(1, sim.to_string())] }],
        }
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A stand-in generateContent: a request whose words hold one of the
/// `answers`' keys gets that answer as the model's text; any other an empty reading.
pub(crate) async fn terms_model(answers: Vec<(String, Value)>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answers = Arc::new(answers);
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let answers = answers.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                let mut header_at = None;
                let mut need = 0usize;
                loop {
                    let n = sock.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if header_at.is_none() {
                        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                            need = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                            header_at = Some(p + 4);
                        }
                    }
                    if header_at.is_some_and(|at| buf.len() >= at + need) {
                        break;
                    }
                }
                let raw = String::from_utf8_lossy(&buf[header_at.unwrap_or(0)..]).into_owned();
                let text = serde_json::from_str::<Value>(&raw).ok().and_then(|v| v["contents"][0]["parts"][0]["text"].as_str().map(str::to_string)).unwrap_or_default();
                let answer = answers.iter().find(|(k, _)| text.contains(k.as_str())).map(|(_, a)| a.to_string()).unwrap_or_else(|| json!({"limits": [], "actions": [], "public_task": ""}).to_string());
                let payload = json!({"candidates": [{"content": {"parts": [{"text": answer}]}}]}).to_string();
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

fn money(source: &str, amount: &str, currency: &str, scope: &str, strict: bool) -> Value {
    json!({"kind": "money", "source": source, "amount": amount, "currency": currency, "scope": scope, "strict": strict})
}

fn answer(limits: Vec<Value>, actions: &[(&str, &str)], public: &str) -> Value {
    let actions: Vec<Value> = actions.iter().map(|(a, s)| json!({"action": a, "source": s})).collect();
    json!({"limits": limits, "actions": actions, "public_task": public})
}

/// An offer the AI hands the program: its action, the total (or the price
/// of one and how many), the currency they named, all fees in.
fn offer(b: &UniversalBrief, action: &str, total: Option<i64>, unit: Option<(i64, u32)>, currency: &str) -> Proposal {
    let mut args = json!({"action": action, "currency": currency, "currency_explicit": !currency.is_empty(), "includes_all_fees": true, "clarifying_with_callee": false});
    let said = |minor: i64| minor as f64 / 10f64.powi(universal::minor_exponent(currency) as i32);
    if let Some(t) = total {
        args["total"] = json!(said(t));
    }
    if let Some((u, q)) = unit {
        args["unit_price"] = json!(said(u));
        args["quantity"] = json!(q);
    }
    Proposal::from_tool_args(&args, "p1", b.revision, 1)
}

fn why(v: &ProposalVerdict) -> Option<OwnerWhy> {
    match v {
        ProposalVerdict::AskOwner(a) => Some(a.why),
        _ => None,
    }
}

/// A number of the SIM's country (made up).
fn number_for(sim: &str) -> String {
    match sim {
        "tw" => "0223456789",
        "us" => "+12125550100",
        "cn" => "+861012345678",
        "jp" => "+81312345678",
        "kr" => "+8223456789",
        "es" => "+34912345678",
        "fr" => "+33142345678",
        "de" => "+493012345678",
        "br" => "+551132345678",
        "ae" => "+97142345678",
        "th" => "+6621234567",
        "in" => "+911123456789",
        other => return crate::phone_region::routing_example(other),
    }
    .to_string()
}

/// The errand the owner's words make the MCP and API way (`universal: true`).
async fn made(rig: &Rig, base: &str, sim: &str, task: &str) -> UniversalBrief {
    let number = number_for(sim);
    let body = json!({"number": number, "task": task, "universal": true, "abroad_ok": true});
    let e = crate::preflight::with_model_base(base, async { create_with(&rig.env(sim), &body).await }).await.unwrap_or_else(|r| panic!("{task}: {}", r.code));
    e.brief.unwrap_or_else(|| panic!("{task}: no brief"))
}

/// One owner's words and what the stand-in model reads of them.
struct Case {
    sim: &'static str,
    task: &'static str,
    answer: Value,
    /// The amount as the owner wrote it: never in what the call hears.
    said: &'static [&'static str],
    action: &'static str,
    /// An offer past the limit, and one within it.
    over: (Option<i64>, Option<(i64, u32)>, &'static str),
    within: (Option<i64>, Option<(i64, u32)>, &'static str),
    /// The limit the program works out: currency, minor units, strict, per unit.
    limit: (&'static str, i64, bool, bool),
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            sim: "tw",
            task: "請幫我訂兩盒鳳梨酥禮盒，週五自取，總價最多 50 美元，超過就不要訂",
            answer: answer(vec![money("總價最多 50 美元", "50", "USD", "total", false)], &[("訂兩盒鳳梨酥禮盒", "請幫我訂兩盒鳳梨酥禮盒")], "請幫我訂兩盒鳳梨酥禮盒，週五自取"),
            said: &["50"],
            action: "訂兩盒鳳梨酥禮盒",
            over: (Some(6000), None, "USD"),
            within: (Some(5000), None, "USD"),
            limit: ("USD", 5000, false, false),
        },
        Case {
            sim: "cn",
            task: "帮我订一个生日蛋糕，预算五千日元以内",
            answer: answer(vec![money("预算五千日元以内", "5000", "JPY", "total", false)], &[("订一个生日蛋糕", "帮我订一个生日蛋糕")], "帮我订一个生日蛋糕"),
            said: &["五千"],
            action: "订一个生日蛋糕",
            over: (Some(6000), None, "JPY"),
            within: (Some(5000), None, "JPY"),
            limit: ("JPY", 5000, false, false),
        },
        Case {
            sim: "us",
            task: "Order 3 boxes of donuts for pickup, under $50 total",
            // "$" names no currency by itself: the program takes the one where the call goes out.
            answer: answer(vec![money("under $50 total", "50", "", "total", true)], &[("order 3 boxes of donuts", "Order 3 boxes of donuts")], "Order 3 boxes of donuts for pickup"),
            said: &["50"],
            action: "order 3 boxes of donuts",
            over: (Some(5000), None, "USD"),
            within: (Some(4999), None, "USD"),
            limit: ("USD", 5000, true, false),
        },
        Case {
            sim: "jp",
            task: "ケーキを2箱予約してください。1箱あたり3,000円まで",
            answer: answer(vec![money("1箱あたり3,000円まで", "3000", "JPY", "unit", false)], &[("ケーキを2箱予約", "ケーキを2箱予約")], "ケーキを2箱予約してください。"),
            said: &["3,000", "3000"],
            action: "ケーキを2箱予約",
            over: (Some(7000), Some((3500, 2)), "JPY"),
            within: (Some(6000), Some((3000, 2)), "JPY"),
            limit: ("JPY", 3000, false, true),
        },
        Case {
            sim: "kr",
            task: "장미 꽃다발 하나 주문해 주세요. 최대 5만원이에요",
            answer: answer(vec![money("최대 5만원", "50000", "", "total", false)], &[("장미 꽃다발 하나 주문", "장미 꽃다발 하나 주문")], "장미 꽃다발 하나 주문해 주세요."),
            said: &["5만"],
            action: "장미 꽃다발 하나 주문",
            over: (Some(60000), None, "KRW"),
            within: (Some(50000), None, "KRW"),
            limit: ("KRW", 50000, false, false),
        },
        Case {
            sim: "es",
            task: "Reserva una mesa para cuatro el sábado; no más de 80 € en total",
            answer: answer(vec![money("no más de 80 € en total", "80", "EUR", "total", false)], &[("reservar una mesa", "Reserva una mesa")], "Reserva una mesa para cuatro el sábado"),
            said: &["80"],
            action: "reservar una mesa",
            over: (Some(9000), None, "EUR"),
            within: (Some(8000), None, "EUR"),
            limit: ("EUR", 8000, false, false),
        },
        Case {
            sim: "fr",
            task: "Commande un gâteau au chocolat, moins de 40,50 euros",
            answer: answer(vec![money("moins de 40,50 euros", "40.5", "", "total", true)], &[("commander un gâteau", "Commande un gâteau")], "Commande un gâteau au chocolat"),
            said: &["40,50"],
            action: "commander un gâteau",
            over: (Some(4050), None, "EUR"),
            within: (Some(4049), None, "EUR"),
            limit: ("EUR", 4050, true, false),
        },
        Case {
            sim: "de",
            task: "Bestelle einen Blumenstrauß für höchstens 1.200 Euro",
            answer: answer(vec![money("höchstens 1.200 Euro", "1200", "EUR", "total", false)], &[("Blumenstrauß bestellen", "Bestelle einen Blumenstrauß")], "Bestelle einen Blumenstrauß"),
            said: &["1.200"],
            action: "Blumenstrauß bestellen",
            over: (Some(120_001), None, "EUR"),
            within: (Some(120_000), None, "EUR"),
            limit: ("EUR", 120_000, false, false),
        },
        Case {
            sim: "br",
            task: "Peça uma pizza grande para entrega, até R$ 60",
            answer: answer(vec![money("até R$ 60", "60", "BRL", "total", false)], &[("pedir uma pizza grande", "Peça uma pizza grande")], "Peça uma pizza grande para entrega"),
            said: &["60"],
            action: "pedir uma pizza grande",
            over: (Some(7000), None, "BRL"),
            within: (Some(6000), None, "BRL"),
            limit: ("BRL", 6000, false, false),
        },
        Case {
            sim: "ae",
            task: "اطلب باقة ورد للتوصيل، بحد أقصى ٢٠٠ درهم",
            // A dirham of which country: the program takes the one where the call goes out.
            answer: answer(vec![money("بحد أقصى ٢٠٠ درهم", "200", "MAD", "total", false)], &[("طلب باقة ورد", "اطلب باقة ورد")], "اطلب باقة ورد للتوصيل"),
            said: &["٢٠٠"],
            action: "طلب باقة ورد",
            over: (Some(25000), None, "AED"),
            within: (Some(20000), None, "AED"),
            limit: ("AED", 20000, false, false),
        },
        Case {
            sim: "th",
            task: "สั่งเค้กหนึ่งก้อนไปส่งที่บ้าน ไม่เกิน ๕๐๐ บาท",
            answer: answer(vec![money("ไม่เกิน ๕๐๐ บาท", "500", "THB", "total", false)], &[("สั่งเค้กหนึ่งก้อน", "สั่งเค้กหนึ่งก้อน")], "สั่งเค้กหนึ่งก้อนไปส่งที่บ้าน"),
            said: &["๕๐๐"],
            action: "สั่งเค้กหนึ่งก้อน",
            over: (Some(60000), None, "THB"),
            within: (Some(50000), None, "THB"),
            limit: ("THB", 50000, false, false),
        },
        Case {
            sim: "in",
            task: "दो पिज़्ज़ा ऑर्डर करो, कुल ₹१,५०० से ज़्यादा नहीं",
            answer: answer(vec![money("कुल ₹१,५०० से ज़्यादा नहीं", "1500", "INR", "total", false)], &[("दो पिज़्ज़ा ऑर्डर", "दो पिज़्ज़ा ऑर्डर")], "दो पिज़्ज़ा ऑर्डर करो"),
            said: &["१,५००"],
            action: "दो पिज़्ज़ा ऑर्डर",
            over: (Some(160_000), None, "INR"),
            within: (Some(150_000), None, "INR"),
            limit: ("INR", 150_000, false, false),
        },
        Case {
            sim: "tw",
            task: "訂三盒月餅，每盒不超過 300 元",
            // 元 is no currency by itself: the one of the SIM's country.
            answer: answer(vec![money("每盒不超過 300 元", "300", "CNY", "unit", false)], &[("訂三盒月餅", "訂三盒月餅")], "訂三盒月餅"),
            said: &["300"],
            action: "訂三盒月餅",
            over: (Some(105_000), Some((35_000, 3)), "TWD"),
            within: (Some(90_000), Some((30_000, 3)), "TWD"),
            limit: ("TWD", 30_000, false, true),
        },
        Case {
            sim: "tw",
            task: "幫我買一個保溫杯，低於 50 美元",
            answer: answer(vec![money("低於 50 美元", "50", "USD", "total", true)], &[("買一個保溫杯", "幫我買一個保溫杯")], "幫我買一個保溫杯"),
            said: &["50"],
            action: "買一個保溫杯",
            over: (Some(5000), None, "USD"),
            within: (Some(4999), None, "USD"),
            limit: ("USD", 5000, true, false),
        },
    ]
}

/// The owner's limit, read from their words in twelve languages (most not
/// Chinese), reaches the program's check, never the call: past it the owner
/// decides, within it the AI may accept what the owner let it; "at most 50"
/// lets 50 through and "under 50" stops it; a per-item limit counts per item.
#[tokio::test]
async fn the_owners_limit_from_their_words_reaches_the_check_and_not_the_call() {
    let _on = universal::testing::may_decide();
    let list = cases();
    let base = terms_model(list.iter().map(|c| (c.task.to_string(), c.answer.clone())).collect()).await;
    for c in &list {
        let rig = Rig::new();
        let b = made(&rig, &base, c.sim, c.task).await;
        let money: Vec<_> = b.limits.iter().filter_map(|l| match &l.kind {
            LimitRule::Money { scope, currency, max_minor, strict_lt } => Some((currency.as_str(), *max_minor, *strict_lt, scope == "unit")),
            _ => None,
        }).collect();
        assert_eq!(money, vec![c.limit], "{}: {:?}", c.task, b.limits);
        let o = b.outbound_context();
        for s in c.said {
            assert!(!o.task.contains(s), "{}: the call hears the limit: {}", c.task, o.task);
        }
        assert!(!o.task.is_empty() && !b.leaks(&o.task), "{}: {}", c.task, o.task);
        assert_eq!(o.allowed_actions, vec![c.action.to_string()], "{}", c.task);
        let line = universal::actions_line(&b, crate::locale::Lang::En);
        assert!(line.contains(c.action), "{}: the card says what the AI may really do: {line}", c.task);
        let past = universal::evaluate_proposal(&b, &offer(&b, c.action, c.over.0, c.over.1, c.over.2));
        assert_eq!(why(&past), Some(OwnerWhy::OverLimit), "{}: {past:?}", c.task);
        let fine = universal::evaluate_proposal(&b, &offer(&b, c.action, c.within.0, c.within.1, c.within.2));
        assert!(matches!(fine, ProposalVerdict::Allow { .. }), "{}: {fine:?}", c.task);
    }
}

/// "Only ask", "no limit", "at most 50 flyers": no money limit is made up,
/// an errand that only asks lets the AI decide nothing (an action the model
/// names from words the owner never said is dropped), and a most of how many
/// stays off the call.
#[tokio::test]
async fn only_asking_no_limit_and_a_quantity_are_no_money_limit() {
    let _on = universal::testing::may_decide();
    let ask = "只要問一下這家花店明天有沒有營業，不用訂";
    let no_cap = "幫我訂一束玫瑰花，價錢沒有上限";
    let flyers = "Order at most 50 flyers from the print shop";
    let any = "Pide una cita para cortar el pelo el viernes, sin límite de precio";
    let base = terms_model(vec![
        (ask.into(), answer(vec![], &[("訂花", "不用訂")], ask)),
        (no_cap.into(), answer(vec![], &[("訂一束玫瑰花", "幫我訂一束玫瑰花")], "幫我訂一束玫瑰花")),
        (flyers.into(), answer(vec![json!({"kind": "quantity", "source": "at most 50 flyers", "max": 50, "unit": "flyers"})], &[("order flyers", "Order at most 50 flyers")], flyers)),
        (any.into(), answer(vec![], &[("pedir una cita", "Pide una cita")], "Pide una cita para cortar el pelo el viernes")),
    ])
    .await;
    let rig = Rig::new();
    let b = made(&rig, &base, "tw", ask).await;
    assert!(b.limits.is_empty() && b.allowed_actions.is_empty(), "{b:?}");
    assert_eq!(universal::actions_line(&b, crate::locale::Lang::ZhTw), universal::actions_line(&UniversalBrief::default(), crate::locale::Lang::ZhTw));
    assert_eq!(why(&universal::evaluate_proposal(&b, &offer(&b, "訂花", None, None, ""))), Some(OwnerWhy::NotAuthorized));

    let b = made(&rig, &base, "tw", no_cap).await;
    assert!(!b.limits.iter().any(|l| matches!(l.kind, LimitRule::Money { .. })), "{:?}", b.limits);
    assert_eq!(b.allowed_actions, vec!["訂一束玫瑰花".to_string()]);
    assert!(matches!(universal::evaluate_proposal(&b, &offer(&b, "訂一束玫瑰花", None, None, "")), ProposalVerdict::Allow { .. }));
    // A price with no budget set is still the owner's.
    assert_eq!(why(&universal::evaluate_proposal(&b, &offer(&b, "訂一束玫瑰花", Some(300_000), None, "TWD"))), Some(OwnerWhy::NoBudget));

    let b = made(&rig, &base, "us", flyers).await;
    assert!(!b.limits.iter().any(|l| matches!(l.kind, LimitRule::Money { .. })), "{:?}", b.limits);
    assert!(b.limits.iter().any(|l| matches!(l.kind, LimitRule::Quantity { max: Some(50), .. })), "{:?}", b.limits);
    let said = b.outbound_context().task;
    assert!(said.contains("flyers") && !said.contains("50"), "a most is the owner's own: {said}");

    let b = made(&rig, &base, "es", any).await;
    assert!(b.limits.is_empty() && b.allowed_actions == vec!["pedir una cita".to_string()], "{b:?}");
}

/// An amount the owner left in a currency no one can tell (元 or 塊 from a
/// country of many) is kept, as a currency not known: any price goes to the
/// owner, never through.
#[tokio::test]
async fn a_currency_no_one_can_tell_is_kept_and_asked() {
    let task = "幫我買一個便當，最多 100 塊";
    let base = terms_model(vec![(task.into(), answer(vec![money("最多 100 塊", "100", "CNY", "total", false)], &[("買一個便當", "幫我買一個便當")], "幫我買一個便當"))]).await;
    let rig = Rig::new();
    let b = made(&rig, &base, "de", task).await;
    assert!(matches!(&b.limits[..], [l] if matches!(&l.kind, LimitRule::Money { currency, max_minor: 10000, .. } if currency.is_empty())), "{:?}", b.limits);
    assert!(!b.outbound_context().task.contains("100"), "{}", b.outbound_context().task);
    for cur in ["EUR", "CNY", "TWD"] {
        let v = universal::evaluate_proposal(&b, &offer(&b, "買一個便當", Some(5000), None, cur));
        assert_eq!(why(&v), Some(OwnerWhy::CurrencyDiffers), "{cur}: {v:?}");
    }
}

/// A model that reads a number the owner never wrote, multiplies on its own,
/// or quotes words that are not theirs is not believed: the amount is kept
/// from the call, no action is let through, any price goes to the owner.
#[tokio::test]
async fn a_reading_the_words_do_not_bear_out_is_refused() {
    let task = "Book a massage for Friday, at most 80 dollars";
    for (i, limit) in [
        money("at most 80 dollars", "800", "USD", "total", false),
        money("at most 80 dollars", "8000", "USD", "total", false),
        money("at most $80", "80", "USD", "total", false),
        json!({"kind": "money", "source": "at most 80 dollars", "amount": "eighty", "max_minor": 8000}),
    ]
    .into_iter()
    .enumerate()
    {
        let base = terms_model(vec![(task.into(), answer(vec![limit.clone()], &[("book a massage", "Book a massage")], "Book a massage for Friday"))]).await;
        let rig = Rig::new();
        let b = made(&rig, &base, "us", task).await;
        assert!(!b.limits.iter().any(|l| matches!(l.kind, LimitRule::Money { .. })), "{i}: {limit}: {:?}", b.limits);
        let o = b.outbound_context();
        assert!(!o.task.contains("80"), "{i}: {}", o.task);
        assert!(o.allowed_actions.is_empty(), "{i}: {:?}", o.allowed_actions);
        let v = universal::evaluate_proposal(&b, &offer(&b, "book a massage", Some(7000), None, "USD"));
        assert!(why(&v).is_some(), "{i}: {v:?}");
        let v = universal::evaluate_proposal(&b, &offer(&b, "book a massage", None, None, ""));
        assert!(!matches!(v, ProposalVerdict::Allow { .. }), "{i}: {v:?}");
    }
}

/// A stand-in service that is overloaded (503) for its first `busy` requests
/// and answers `payload` after them.
pub(crate) async fn busy_then(busy: usize, payload: Value) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut asked = 0;
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { return };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = sock.read(&mut chunk).await.unwrap_or(0);
                buf.extend_from_slice(&chunk[..n]);
                let whole = buf.windows(4).position(|w| w == b"\r\n\r\n").is_some_and(|p| {
                    let head = String::from_utf8_lossy(&buf[..p]).to_lowercase();
                    let need: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
                    buf.len() >= p + 4 + need
                });
                if n == 0 || whole {
                    break;
                }
            }
            asked += 1;
            let (status, body) = if asked <= busy { ("503 Service Unavailable", "{}".to_string()) } else { ("200 OK", payload.to_string()) };
            let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    base
}

/// An overloaded model (503) is asked again before the terms are given up on.
#[tokio::test]
async fn a_busy_model_is_asked_again_for_the_terms() {
    let _on = universal::testing::may_decide();
    let task = "Reserva dos cajas de pasteles, máximo 40 euros en total";
    let read = answer(vec![money("máximo 40 euros en total", "40", "EUR", "total", false)], &[("reservar dos cajas", "Reserva dos cajas")], "Reserva dos cajas de pasteles");
    let base = busy_then(1, json!({"candidates": [{"content": {"parts": [{"text": read.to_string()}]}}]})).await;
    let b = made(&Rig::new(), &base, "es", task).await;
    assert!(matches!(&b.limits[0].kind, LimitRule::Money { currency, max_minor: 4000, .. } if currency == "EUR"), "{:?}", b.limits);
    assert!(!universal::price_unknown(&b) && b.allowed_actions == vec!["reservar dos cajas".to_string()], "{b:?}");
}

/// No answer, an error, an answer that is no JSON, or one too late: never
/// "no limit". No errand is made, whether the words show an amount or not
/// (one written out in words is not seen without the read).
#[tokio::test]
async fn no_reading_is_never_no_limit() {
    for mode in ["500", "garbage", "drop", "hang"] {
        let base = crate::preflight::failing_model(mode).await;
        let rig = Rig::new();
        for (sim, task) in [("tw", "請幫我訂兩盒鳳梨酥禮盒，總價最多 50 美元"), ("us", "Book a table for two at 7pm tomorrow"), ("de", "Frag den Imker, ob er am Samstag Honig verkauft")] {
            if mode == "hang" && sim != "tw" {
                continue;
            }
            let body = json!({"number": number_for(sim), "task": task, "abroad_ok": true});
            let r = crate::preflight::with_model_base(&base, async { create_with(&rig.env(sim), &body).await }).await;
            assert_eq!(r.map(|e| e.id).map_err(|r| r.code), Err("model_unreachable"), "{mode}: {task}");
        }
        assert!(rig.store.list().is_empty(), "{mode}: nothing made, nothing dialed");
    }
}

/// A brief the API sends without limits is read all the same, its own public
/// task kept; one the owner saw on the console card keeps their changes (an
/// action taken out stays out) and the card's limits, read no second time.
#[tokio::test]
async fn an_api_brief_is_read_and_the_owners_card_is_kept() {
    let _on = universal::testing::may_decide();
    let task = "Order 3 boxes of donuts for pickup, under $50 total";
    let plain = "Ask the bakery to set aside three croissants for tomorrow morning";
    let base = terms_model(vec![
        (task.into(), answer(vec![money("under $50 total", "50", "", "total", true)], &[("order 3 boxes of donuts", "Order 3 boxes of donuts")], "Order 3 boxes of donuts for pickup")),
        (plain.into(), answer(vec![], &[("set aside three croissants", "set aside three croissants")], plain)),
    ])
    .await;
    let rig = Rig::new();
    let number = number_for("us");
    // The API: a brief with no limits.
    let body = json!({"number": number, "task": task, "brief": {"public_task": "Three boxes of donuts, please"}});
    let e = crate::preflight::with_model_base(&base, async { create_with(&rig.env("us"), &body).await }).await.unwrap_or_else(|r| panic!("{}", r.code));
    let b = e.brief.unwrap();
    assert!(b.limits.iter().any(|l| matches!(l.kind, LimitRule::Money { max_minor: 5000, strict_lt: true, .. })), "{:?}", b.limits);
    assert_eq!(b.public_task, "Three boxes of donuts, please");
    assert_eq!(b.allowed_actions, vec!["order 3 boxes of donuts".to_string()]);

    // The console: the preflight shows the card, the owner changes it, the create keeps it.
    for (words, cleared) in [(task, true), (plain, true), (task, false), (plain, false)] {
        let (status, v) = preflight_reply(&base, json!({"task": words, "number": number, "lang": "en"})).await;
        assert_eq!(status, 200, "{v}");
        let mut card: UniversalBrief = serde_json::from_value(v["brief"].clone()).unwrap();
        let shown = v["actions"].as_str().unwrap_or("");
        assert!(!card.allowed_actions.is_empty() && shown.contains(&card.allowed_actions[0]), "{words}: {v}");
        if words == task {
            assert!(!card.limits.is_empty() && !card.outbound_context().task.contains("50"), "{words}: {card:?}");
        }
        if cleared {
            card.allowed_actions.clear();
            card.public_task = format!("{} (as the owner put it)", card.public_task);
        } else {
            card.public_task.clear();
        }
        let body = json!({"number": number, "task": words, "brief": card});
        let rig = Rig::new();
        let e = crate::preflight::with_model_base(&base, async { create_with(&rig.env("us"), &body).await }).await.unwrap_or_else(|r| panic!("{}", r.code));
        let b = e.brief.unwrap();
        assert_eq!(b.limits.len(), card.limits.len(), "{words}");
        assert_eq!(b.allowed_actions, card.allowed_actions, "{words}: the owner's card stands");
        if cleared {
            assert!(b.public_task.ends_with("(as the owner put it)"), "{words}: {}", b.public_task);
        } else {
            assert!(b.outbound_context().task.is_empty(), "{words}: {b:?}");
        }
    }
}

/// The preflight route's answer to `body` with the text model at `base`.
async fn preflight_reply(base: &str, body: Value) -> (u16, Value) {
    let root = std::env::temp_dir().join(format!("bageo-preflight-terms-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir_all(&root).unwrap();
    let mut eff = Settings::from_env();
    eff.calls_data_dir = root.to_string_lossy().into_owned();
    eff.calls_ui_token.clear();
    eff.gemini_api_key = "test-key".into();
    let settings_store = crate::settings_store::SettingsStore::load(eff.clone());
    settings_store.apply_patch(&json!({"gemini_api_key": "test-key", "country_code": "886"})).unwrap();
    let state = crate::calls_http::CallsState {
        settings: eff,
        store: CallStore::new(root.join("calls"), false, false),
        settings_store,
        task_store: TaskStore::new(root.join("tasks")),
        http: Client::new(),
        control: std::sync::Arc::new(ControlRegistry::default()),
        ambience: std::sync::Arc::new(crate::ambience::AmbienceLibrary::load(&root, 16000)),
        previews: std::sync::Arc::new(crate::voice_preview::VoicePreviews::new(root.join("voice_preview"), root.join("voices"))),
        phones: crate::calls_http::PhoneDevices::new(),
        contacts: crate::contacts::ContactStore::open(root.join("contacts.json")),
        errands: ErrandStore::open(root.join("errands.json"), SimBook::in_memory()),
        sms: crate::sms_store::SmsStore::open(root.join("sms"), crate::sms_store::now_ms(), 15),
    };
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static("application/json"));
    let resp = crate::preflight::with_model_base(base, async {
        super::preflight_errand(
            axum::extract::State(state),
            headers,
            axum::extract::Query(super::ApiQuery { token: None, after: None, at: None, grab: None, grab_min: None, except: None }),
            axum::body::Bytes::from(body.to_string()),
        )
        .await
    })
    .await;
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), 256 * 1024).await.unwrap_or_default();
    let _ = std::fs::remove_dir_all(&root);
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn omitted_budget_and_alternate_time_on_the_create_path() {
    let _on = universal::testing::may_decide();
    let budget = "Order a cake, maximum USD 50";
    let booking = "如果晚上7點沒有，6點半到8點都可以，幫我訂兩位";
    let cancel = "取消明天晚上7點的四人訂位";
    let base = terms_model(vec![
        (budget.into(), answer(vec![], &[("order a cake", "Order a cake")], budget)),
        (booking.into(), answer(
            vec![json!({"kind": "time", "source": "6點半到8點都可以", "local": "18:30", "window_end": "20:00"})],
            &[("訂兩位", "幫我訂兩位")], booking,
        )),
        (cancel.into(), answer(vec![], &[("取消訂位", cancel)], cancel)),
    ]).await;
    let rig = Rig::new();
    let b = made(&rig, &base, "us", budget).await;
    assert!(!b.outbound_context().task.contains("50"));
    assert!(!matches!(universal::evaluate_proposal(&b, &offer(&b, "order a cake", Some(4900), None, "USD")), ProposalVerdict::Allow { .. }));

    let b = made(&rig, &base, "tw", booking).await;
    assert!(b.outbound_context().task.contains("6點半到8點"));
    let mut p = offer(&b, "訂兩位", None, None, "");
    p.time_local = "2030-01-03T19:30".into();
    assert!(matches!(universal::evaluate_proposal(&b, &p), ProposalVerdict::Allow { .. }));
    p.time_local = "2030-01-03T20:30".into();
    assert_eq!(why(&universal::evaluate_proposal(&b, &p)), Some(OwnerWhy::TimeDiffers));

    let b = made(&rig, &base, "tw", cancel).await;
    assert!(matches!(universal::evaluate_proposal(&b, &offer(&b, "取消訂位", None, None, "")), ProposalVerdict::Allow { .. }));
}
