// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the owner typed on real calls, in the order things were said: a yes to a price or a
//! time is one when they name it, none when they speak of something else, and what they left
//! out is told to the call as left out.

use super::*;
use universal::{OwnerQuestion as Card, Proposal, ProposalVerdict};

struct Line {
    root: PathBuf,
    store: Arc<ErrandStore>,
    hooks: Arc<CallHooks>,
}

impl Drop for Line {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn day() -> chrono::NaiveDate {
    chrono::Local::now().date_naive() + chrono::Duration::days(2)
}

impl Line {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("bageo-errand-owner-answer-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&root).unwrap();
        let store = ErrandStore::open(root.join("errands.json"), SimBook::in_memory());
        store.set_question_hook(Arc::new(|_: &OwnerQuestion| true));
        let brief = universal::UniversalBrief { revision: 1, task: "x".into(), public_task: "x".into(), asks_first: true, ..Default::default() };
        store.insert(Errand { id: "a".into(), task: "x".into(), identity: "assistant".into(), status: ON_CALL.into(), attempts: 1, brief: Some(brief), ..Default::default() });
        let hooks = store.attach_call("a", "rec-a");
        std::mem::forget(hooks.take_says());
        Line { root, store, hooks }
    }

    fn they(&self, said: &str) {
        self.hooks.turn_done();
        self.hooks.caption(true, said);
    }

    fn ai(&self, said: &str) {
        self.hooks.caption(false, said);
        self.hooks.turn_done();
    }

    async fn card(&self, action: &str, price: Option<(i64, &str)>, at: &str, conditions: &str) -> (Card, Proposal) {
        let time = if at.is_empty() { String::new() } else { format!("{}T{at}", day()) };
        let mut args = json!({"action": action, "time_local": time, "conditions": conditions, "includes_all_fees": true, "clarifying_with_callee": false});
        if let Some((total, currency)) = price {
            args["total"] = json!(total);
            args["currency"] = json!(currency);
            args["currency_explicit"] = json!(true);
        }
        let (v, p) = self.hooks.check_proposal(&args).await.expect("a brief");
        let ProposalVerdict::AskOwner(ask) = v else { panic!("{args}: {v:?}") };
        (self.hooks.proposal_question(&ask, &p).expect("a question"), p)
    }

    /// The AI's own question goes to the owner, who answers.
    async fn asks(&self, question: &str, things: &[&str], options: &[&str], answer: &str) -> String {
        let ticket = self.hooks.ask_send(&json!({"question": question, "things": things, "options": options}), Duration::from_secs(20)).unwrap_or_else(|r| panic!("{r}"));
        let id = open_question_id(&self.store, "a").expect("open");
        say(&self.store, "a", answer, Some(&id)).unwrap();
        self.hooks.ask_wait(ticket).await["instruction"].as_str().unwrap_or_default().to_string()
    }

    fn guard(&self) -> universal::CommitGuard {
        self.store.get("a").unwrap().brief.unwrap().commit_guard
    }
}

/// visit-lt-01, visit-my-01, rush-pt-02: the owner spoke of the colour, the seat, the cake or
/// the hour. That is no yes to the price on the card, and the call is told so.
#[tokio::test]
async fn t1_an_answer_about_something_else_is_not_agreed_to_the_price() {
    let mut wrong = Vec::new();
    for (action, price, at, answers) in [
        ("Plaukų dažymas", (70, "EUR"), "17:00", vec!["tamsiai ruda, ilgi", "17:00"]),
        ("စားပွဲ", (9000, "MMK"), "19:00", vec!["အထဲမှာပဲ ရပါတယ်"]),
        ("Mesa para sete", (40, "EUR"), "20:30", vec!["sem bolo nosso, uma cadeira de bebé", "às 20h30"]),
        ("Vizitë", (350, "EUR"), "17:00", vec!["Arben Hoxha, 0671234567. Ora 5"]),
        ("染髮", (1200, "TWD"), "15:00", vec!["深咖啡，長髮", "下午三點", "坐裡面就好"]),
        ("Haircut", (45, "USD"), "15:00", vec!["dark brown, long", "3 pm", "at three"]),
        ("Haare färben", (70, "EUR"), "15:00", vec!["dunkelbraun, lang", "um 15 Uhr"]),
        ("カラー", (8000, "JPY"), "15:00", vec!["暗めの茶色、長めです", "15時"]),
        ("염색", (60000, "KRW"), "15:00", vec!["짙은 갈색, 길어요", "세 시"]),
        ("صبغ الشعر", (200, "AED"), "15:00", vec!["بني غامق، طويل"]),
        ("Nhuộm tóc", (500_000, "VND"), "15:00", vec!["nâu đậm, dài"]),
        ("Tenyir", (60, "EUR"), "15:00", vec!["castany fosc, llarg"]),
        ("Окрашивание", (3000, "RUB"), "15:00", vec!["тёмно-русый, длинные"]),
    ] {
        for answer in answers {
            let line = Line::new();
            let (q, p) = line.card(action, Some(price), at, "").await;
            let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
            let say = told["instruction"].as_str().unwrap_or_default();
            if told["agreed"] != "not_answered" || line.guard().owner_approved || !say.contains("the price is not agreed") {
                wrong.push(format!("{answer}: {told}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// cross-en-02, refund-zh-CN-01, visit-pa-01, visit-sq-01: they name the price of the card, or
/// its time where it has no price. Another one, a limit, a "no" or a question is none.
#[tokio::test]
async fn t2_naming_the_price_or_the_time_of_the_card_is_agreed() {
    let mut wrong = Vec::new();
    for (price, at, yes, other) in [
        (Some((800, "TWD")), "10:00", vec!["since two days ago. I have a passport, no health card. ok with 800", "800 is fine", "八百可以", "800 está bien", "800 passt", "800 ça va", "800円で大丈夫です", "800원 좋아요", "được, 800", "800 va bene", "800 хорошо", "d'acord, 800"],
            vec!["since two days ago", "沒有健保卡，800元", "ok with 700", "800 is too much", "800太貴", "800 at most", "最多800", "800?", "not 800", "800 no", "nicht 800", "800 es demasiado", "ask if 800 is with tax"]),
        (Some((18, "CNY")), "", vec!["没拍照，退这份就行，18块", "18元", "18元可以"], vec!["没拍照", "20块", "18块不行", "18块太少"]),
        (None, "16:00", vec!["ਸ਼ਾਮ 4 ਵਜੇ ਠੀਕ ਹੈ", "Ora 4, jemi tre veta", "4 pm works", "下午四點", "16時で", "a las cuatro", "à seize heures", "um 16 Uhr", "4 giờ chiều", "в четыре", "الساعة 4"],
            vec!["ਸ਼ਾਮ 5 ਵਜੇ ਠੀਕ ਹੈ", "ਸ਼ਾਮ 4 ਵਜੇ ਨਹੀਂ", "Ora 5", "Jo në orën 4", "4 pm does not work", "下午四點不行", "下午五點", "nicht um 16 Uhr", "à dix-sept heures", "4 giờ không được", "не в четыре", "jemi tre veta"]),
    ] {
        for (list, want) in [(yes, true), (other, false)] {
            for answer in list {
                // On the 4th and in April a bare "four" may be the date: asked about once more.
                let want = want && !(answer == "в четыре" && [chrono::Datelike::day(&day()), chrono::Datelike::month(&day())].contains(&4));
                let line = Line::new();
                let (q, p) = line.card("Visit", price, at, "").await;
                let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
                if (told["agreed"] == "yes") != want || line.guard().owner_approved != want {
                    wrong.push(format!("{answer} (want {want}): {}", told["agreed"]));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Real calls: the day is named with the hour, the yes comes first, or a deposit is fine after
/// two things they do without. "After four" and "the deposit is too much" are none.
#[tokio::test]
async fn t2_a_yes_with_the_day_or_after_what_is_not_needed_is_agreed() {
    let mut wrong = Vec::new();
    for (at, conditions, answer, want) in [
        ("10:00", "", "پس‌فردا ساعت ۱۰ صبح خوبه", true),
        ("10:00", "", "Poimâine la 10 dimineața e bine", true),
        ("16:30", "", "va bene alle 16:30 dello stesso giorno. non ho l'impegnativa", true),
        ("19:00", "acompte demandé le jour même", "au nom de Marie Dupont, 0612345678. pas d'allergie, pas de chaise haute, et ok pour l'acompte", true),
        ("10:00", "", "Klockan 11 i övermorgon går bra", false),
        ("10:00", "", "Poimâine la 10 nu pot", false),
        ("16:30", "", "va bene alle 17:30", false),
        ("16:30", "", "non va bene alle 16:30", false),
        ("19:00", "acompte demandé le jour même", "au nom de Marie Dupont. et non pour l'acompte", false),
        ("19:00", "acompte demandé le jour même", "ok pour la table, pas d'acompte", false),
        ("19:00", "acompte demandé le jour même", "au nom de Marie Dupont, pas d'allergie", false),
    ] {
        let line = Line::new();
        let (q, p) = line.card("Visit", None, at, conditions).await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        if (told["agreed"] == "yes") != want {
            wrong.push(format!("{answer} (want {want}): {}", told["agreed"]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-fr-01: they offer nine or ten, the card has nine, and the owner takes ten.
#[tokio::test]
async fn t2_the_other_time_they_offered_is_agreed_when_the_owner_takes_it() {
    let mut wrong = Vec::new();
    for (theirs, answer) in [
        ("Je peux vous proposer un rendez-vous à neuf heures ou dix heures. N'oubliez pas une photo.", "dix heures. elle est périmée, pas perdue"),
        ("早上九點或十點都可以。", "十點"),
        ("Ich habe um 9 Uhr oder um 10 Uhr frei.", "um 10 Uhr"),
        ("Tengo a las nueve o a las diez.", "a las diez"),
        ("9時か10時が空いております。", "10時で"),
        ("Bên em có 9:00 hoặc 10:00 ạ.", "10:00 nhé"),
        ("Tinc les nou o les deu del matí.", "a les deu"),
        ("Есть в девять или в десять часов.", "в десять"),
        ("I have 9:00 or 10:00.", "10:00"),
    ] {
        let line = Line::new();
        line.they(theirs);
        let (q, p) = line.card("Visit", None, "09:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        let to = line.guard().agreed.map(|a| a.time_local).unwrap_or_default();
        let taken = line.hooks.offer_agreed_to(&p);
        if taken.at() != p.at().map(|t| t + chrono::Duration::hours(1)) || told["agreed"] != "yes" || !to.ends_with("T10:00") || !told["instruction"].as_str().unwrap().contains("10:00") {
            wrong.push(format!("{answer}: {to} {told}"));
        }
    }
    for (theirs, price, answer) in [
        ("Je n'ai que neuf heures.", None, "dix heures"),
        ("Je peux à neuf heures ou dix heures.", Some((50, "EUR")), "dix heures"),
        ("Je peux à neuf heures ou dix heures.", None, "onze heures"),
        ("Je peux à neuf heures ou dix heures.", None, "pas à dix heures"),
        ("早上九點或十點都可以。", None, "十點可以嗎？"),
        ("Ich habe um 9 Uhr oder um 10 Uhr frei.", None, "frag nach 10 Uhr"),
    ] {
        let line = Line::new();
        line.they(theirs);
        let (q, p) = line.card("Visit", price, "09:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        if told["agreed"] == "yes" || line.guard().owner_approved {
            wrong.push(format!("no yes: {theirs} {answer}: {told}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// cross-en-02: they name the fee and ask something else, the owner answers that and says yes
/// to the fee in the same breath, and the fee is said again: it is not left undecided.
#[tokio::test]
async fn t3_a_price_the_owner_said_yes_to_is_never_undecided_again() {
    let mut wrong = Vec::new();
    for (theirs, answer, again, open) in [
        ("自費診察費是八百元，請問什麼時候開始的？", "since two days ago. ok with 800", "好，請她記得帶護照來付八百元，再見。", false),
        ("La consulta cuesta 40 euros. ¿Desde cuándo le duele?", "desde ayer, 40 está bien", "Perfecto, son 40 euros en caja.", false),
        ("Das macht 35 Euro. Seit wann?", "seit gestern, 35 passt", "Gut, 35 Euro bitte bar.", false),
        ("診察料は5000円です。いつからですか？", "昨日から。5000円で大丈夫です", "では5000円をお持ちください。", false),
        ("Phí khám là 200.000 đồng. Đau từ khi nào?", "từ hôm qua, 200.000 được", "Vâng, nhớ mang 200.000 đồng nhé.", false),
        ("自費診察費是八百元，請問什麼時候開始的？", "since two days ago. ok with 800", "還要加掛號費兩百元喔。", true),
        ("自費診察費是八百元，請問什麼時候開始的？", "since two days ago", "好，請她記得帶八百元。", true),
        ("Das macht 35 Euro. Seit wann?", "seit gestern, 35 ist zu viel", "Gut, 35 Euro bitte bar.", true),
    ] {
        let line = Line::new();
        line.they(theirs);
        let told = line.asks("Since when?", &[], &[], answer).await;
        line.ai("OK.");
        line.they(again);
        let kept = line.hooks.instead_of("Thank you very much, goodbye then.", true, true, false) == unagreed::Instead::Undecided;
        if kept != open {
            wrong.push(format!("{answer} / {again}: undecided={kept}"));
        }
        let first = !(open && again.contains("兩百"));
        if first && told.contains("agrees to no price") != open {
            wrong.push(format!("{answer}: {told}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// refund-ko-01: nothing to pay and no time in the offer. Their words are for the AI to hold
/// against it, not to be called undecided, and no second card goes out.
#[tokio::test]
async fn t3_an_offer_that_costs_nothing_is_not_called_undecided() {
    for (conditions, answer) in [("무상 반품 처리", "택도 그대로 있어요, 환불이요"), ("Umtausch kostenlos", "Etikett ist noch dran, umtauschen"), ("cambio sin costo", "tiene la etiqueta, el cambio"), ("nhận lại hàng và hoàn tiền", "còn tem, hoàn tiền giúp")] {
        let line = Line::new();
        let (q, p) = line.card("", None, "", conditions).await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        let say = told["instruction"].as_str().unwrap();
        assert!(!say.contains("say that it still has to be confirmed") && say.contains("costs nothing"), "{answer}: {told}");
        assert!(!universal::ask_offer_again(&told, &q, &p), "{answer}: asked once");
        assert!(!line.guard().owner_approved, "{answer}");
    }
}

/// visit-my-01, visit-lt-01: two things asked, one answered, or a price beside the question.
#[tokio::test]
async fn t4_what_they_answered_and_what_they_left_out_are_told_apart() {
    for (question, things, options, answer, left) in [
        ("ဆိုင်ထဲတွင် ထိုင်မလား၊ ငါးဟင်းကို ကြိုတင်မှာယူမလား။", ["ဆိုင်တွင်း သို့မဟုတ် လေသာဆောင် နေရာရွေးချယ်မှု", "ငါးဟင်း ကြိုတင်မှာယူမှု"], vec!["ဆိုင်ထဲတွင် ထိုင်ရန်", "အပြင်ဘက် လေသာဆောင်တွင် ထိုင်ရန်"], "အထဲမှာပဲ ရပါတယ်", 1),
        ("Inside or outside, and is the fish ordered ahead?", ["a table inside or outside", "ordering the fish ahead"], vec!["Inside", "Outside"], "inside is fine", 1),
        ("要坐裡面還是外面？要不要先訂魚？", ["坐裡面還是外面", "先訂魚"], vec!["裡面", "外面"], "裡面", 1),
        ("¿Dentro o fuera? ¿Encargamos el pescado?", ["mesa dentro o fuera", "encargar el pescado"], vec!["Dentro", "Fuera"], "encargar el pescado sí", 0),
        ("Drinnen oder draußen? Fisch vorbestellen?", ["Tisch drinnen oder draußen", "Fisch vorbestellen"], vec!["Drinnen", "Draußen"], "drinnen", 1),
        ("Trong nhà hay ngoài trời? Đặt cá trước không?", ["ngồi trong nhà hay ngoài trời", "đặt cá trước"], vec!["Trong nhà", "Ngoài trời"], "trong nhà", 1),
    ] {
        let line = Line::new();
        let told = line.asks(question, &things, &options, answer).await;
        let not = told.split("They did not answer: ").nth(1).and_then(|t| t.split(". ").next()).unwrap_or_default();
        assert!(not.contains(things[left]) && !not.contains(things[1 - left]), "{answer}: {told}");
    }
    for (theirs, question, options, answer, price) in [
        ("Kaina būtų 70 eurų. Kokios spalvos ir ilgio?", "Kokios spalvos ir ilgio plaukus dažysime?", vec!["Spalva ir ilgis: rudi, trumpi", "Spalva ir ilgis: šviesūs, ilgi"], "tamsiai ruda, ilgi", ""),
        ("染髮1200元，要什麼顏色？", "要什麼顏色？", vec![], "深咖啡", "1200"),
        ("Das macht 70 Euro. Welche Farbe?", "Welche Farbe?", vec![], "dunkelbraun", "70"),
        ("カラーは8000円です。何色ですか？", "何色ですか？", vec![], "暗めの茶色", "8000"),
        ("Son 45 euros. ¿Qué color?", "¿Qué color?", vec![], "castaño oscuro", "45"),
    ] {
        let line = Line::new();
        line.they(theirs);
        let told = line.asks(question, &[], &options, answer).await;
        assert!(options.is_empty() || told.contains("their own words count"), "{answer}: {told}");
        assert!(price.is_empty() || (told.contains("the price is not agreed") && told.contains(price)), "{answer}: {told}");
    }
}

impl Line {
    /// They said `theirs` and the AI took it: what the owner reads, with the questions as the
    /// call kept them. `quotes`: the price as the model read it.
    fn result(&self, task: &str, visit: bool, theirs: &str, quotes: Value) -> Outcome {
        self.store.update("a", |e| {
            let b = e.brief.as_mut().unwrap();
            (b.task, b.public_task) = (task.into(), task.into());
            b.visit = visit.then(|| universal::Visit { kind: universal::VisitKind::Book, when: "x".into(), ..Default::default() });
        });
        let e = self.store.get("a").unwrap();
        let b = e.brief.clone().unwrap();
        let answers = owner_answers_but(&e, |q| b.commit_guard.of_another_offer(&q.id));
        let answered: Vec<String> = answers.iter().filter_map(|(q, a)| a.as_ref().map(|a| format!("{q}\n{a}"))).collect();
        let said: Vec<String> = answers.into_iter().filter_map(|(_, a)| a).chain(e.owner_instructions.clone()).collect();
        let (label, zone) = (|o: &str| format!("<{o}>"), |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600));
        let dialogue = format!("接聽：{task}\n對方：{theirs}\n接聽：OK.");
        let ctx = universal::VerifyCtx { brief: &b, owner_said: &said, owner_answered: &answered, dialogue: &dialogue, owner_lang: "zh-TW", label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place: place_of(&e, "", chrono::Local::now().fixed_offset()), consent: None };
        let reply = json!({"outcome": "done", "summary": "OK.", "details": "", "confirmed": {"line": 2, "quote": theirs}, "accepted": true, "quotes": quotes, "commitments": [{"line": 3, "quote": "OK.", "text": "x", "kind": "booking", "action": "", "owner_yes": ""}]});
        universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome
    }

    fn undecided(&self) -> bool {
        self.hooks.instead_of("Thank you very much, goodbye then.", true, true, false) == unagreed::Instead::Undecided
    }
}

fn quoted(theirs: &str, total: i64, currency: &str) -> Value {
    json!([{"line": 2, "quote": theirs, "total": total, "currency": currency, "includes_all_fees": true}])
}

/// "Too expensive, 800" says the price of the card and no yes to it.
#[tokio::test]
async fn u1_a_price_said_with_a_complaint_is_not_agreed() {
    let mut wrong = Vec::new();
    for (list, want) in [
        (vec!["太貴了，800", "800，太貴了", "好貴喔，800", "這價錢不行，800", "800, too expensive", "too expensive, 800", "muy caro, 800", "800, zu teuer", "800, c'est cher", "高いですね、800円", "비싸네요, 800원", "đắt quá, 800", "дорого, 800", "caro, 800", "غالي، 800", "molt car, 800", "沒有健保卡，800元"], false),
        (vec!["好", "可以，800", "800可以", "ok with 800", "800", "800元，麻煩你", "退这份就行，800块", "está bien, 800", "OK, 800", "passt, 800", "d'accord, 800", "800円、お願いします", "네, 800원", "được, 800", "хорошо, 800", "حسنا، 800", "d'acord, 800"], true),
    ] {
        for answer in list {
            let line = Line::new();
            let (q, p) = line.card("Visit", Some((800, "TWD")), "10:00", "").await;
            let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
            if (told["agreed"] == "yes") != want || line.guard().owner_approved != want {
                wrong.push(format!("{answer} (want {want}): {}", told["agreed"]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-lt-01: a piece of the card typed back is no yes to its price, to the call or its result.
#[tokio::test]
async fn u1_a_piece_of_the_card_is_no_yes_to_its_price() {
    let mut wrong = Vec::new();
    for (what, answer, yes) in [("Plaukų dažymas", "17:00", false), ("染髮深棕色", "深棕色", false), ("Color castaño oscuro", "castaño oscuro", false), ("Färben, dunkelbraun", "dunkelbraun", false), ("染髮深棕色", "好", true), ("Plaukų dažymas", "70, gerai", true), ("Color castaño oscuro", "sí", true)] {
        let line = Line::new();
        let (q, p) = line.card(what, Some((70, "EUR")), "17:00", "").await;
        let agreed = super::offer_reply::amounts_agreed(&q.text, &[q.accept.clone(), q.decline.clone()], &[], answer).contains(&70_000);
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        if agreed != yes || (told["agreed"] == "yes") != yes {
            wrong.push(format!("{answer} (want {yes}): {agreed} {}", told["agreed"]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The same with the hour of a card that has no price.
#[tokio::test]
async fn u1_an_hour_said_with_a_complaint_is_not_agreed() {
    let mut wrong = Vec::new();
    for (list, want) in [
        (vec!["下午四點，太早了", "4 pm, too early", "a las cuatro, demasiado temprano", "um 16 Uhr, zu früh", "à seize heures, trop tôt"], false),
        (vec!["好", "下午四點", "4 pm works", "a las cuatro", "um 16 Uhr, wir sind zu dritt", "16時で", "Ora 4, jemi tre veta"], true),
    ] {
        for answer in list {
            let line = Line::new();
            let (q, p) = line.card("Visit", None, "16:00", "").await;
            let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
            if (told["agreed"] == "yes") != want {
                wrong.push(format!("{answer} (want {want}): {}", told["agreed"]));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A yes to an amount is one to the call and to its result alike; one that is held back in
/// the same breath is none to either.
#[tokio::test]
async fn u2_the_call_and_the_result_read_one_yes() {
    let mut wrong = Vec::new();
    for (theirs, question, answer, booked, total, currency, yes) in [
        // cross-en-02: they name the fee, the AI asks something else.
        ("沒有健保卡的話，自費診察費是 800 元。請問什麼時候開始的？", "Since when, and do you have a passport?", "since two days ago. I have a passport, no health card. ok with 800", "好，幫您登記好了，費用 800 元。", 800, "TWD", true),
        ("La consulta cuesta 40 euros. ¿Desde cuándo le duele?", "¿Desde cuándo le duele?", "desde ayer, 40 está bien", "Queda reservado, son 40 euros.", 40, "EUR", true),
        ("Das macht 35 Euro. Seit wann?", "Seit wann?", "seit gestern, 35 passt", "Ist eingetragen, 35 Euro.", 35, "EUR", true),
        ("診察料は5000円です。いつからですか？", "いつからですか？", "昨日から。5000円で大丈夫です", "ご予約を承りました、5000円です。", 5000, "JPY", true),
        ("一晚 800 元，請問幾點到？", "幾點到？", "七點到，800 可以", "幫您登記好了，800 元。", 800, "TWD", true),
        // Held back.
        ("一晚 800 元，請問幾點到？", "幾點到？", "七點到，800 可以，但要含早餐", "幫您登記好了，800 元。", 800, "TWD", false),
        ("一晚 800 元，請問幾點到？", "幾點到？", "800 可以，我再想想", "幫您登記好了，800 元。", 800, "TWD", false),
        ("一晚 800 元，請問幾點到？", "幾點到？", "800 可以，最好便宜一點", "幫您登記好了，800 元。", 800, "TWD", false),
        ("It is 80 dollars a night. When will you arrive?", "When will you arrive?", "at seven, 80 is fine, but with breakfast", "You are booked, 80 dollars.", 80, "USD", false),
        ("Son 80 euros. ¿A qué hora llega?", "¿A qué hora llega?", "a las siete, 80 está bien, pero con desayuno", "Queda reservado, 80 euros.", 80, "EUR", false),
        ("Das macht 80 Euro. Wann kommen Sie?", "Wann kommen Sie?", "um sieben, 80 passt, aber mit Frühstück", "Ist eingetragen, 80 Euro.", 80, "EUR", false),
        ("C'est 80 euros. À quelle heure ?", "À quelle heure ?", "à sept heures, 80 ça va, mais avec petit-déjeuner", "C'est réservé, 80 euros.", 80, "EUR", false),
        ("Это 800 рублей. Во сколько приедете?", "Во сколько приедете?", "в семь, 800 хорошо, но с завтраком", "Я вас записала, 800 рублей.", 800, "RUB", false),
        ("Phí là 200.000 đồng. Mấy giờ đến?", "Mấy giờ đến?", "bảy giờ, 200.000 được, nhưng phải có bữa sáng", "Em đã đặt rồi, 200.000 đồng.", 200_000, "VND", false),
        // A yes to a time, or to something else, with their price beside it.
        ("Son 20 euros de reserva. ¿A las 20:00 le va bien?", "¿A las 20:00 le va bien?", "sí", "Queda reservado, son 20 euros.", 20, "EUR", false),
        ("Son 82 euros en total. ¿Es su primera visita?", "¿Es su primera visita?", "sí", "Queda reservado, son 82 euros.", 82, "EUR", false),
        ("訂金要 500 元，全部是 3000 元。訂金 500 元可以嗎？", "訂金 500 元可以嗎？", "好", "訂金 500 元，全部 3000 元，幫您登記好了。", 3000, "TWD", false),
        ("Die Anzahlung ist 50 Euro. Sind 50 Euro in Ordnung?", "Sind 50 Euro in Ordnung?", "ja", "Anzahlung 50 Euro, insgesamt 300 Euro, ist eingetragen.", 300, "EUR", false),
        ("Der Termin um 20 Uhr kostet 20 Euro. Passt 20:00 Uhr?", "Passt 20:00 Uhr?", "ja", "Ist eingetragen, 20 Euro.", 20, "EUR", false),
        ("全部是 3000 元，可以嗎？", "全部是 3000 元，可以嗎？", "好", "幫您登記好了，全部 3000 元。", 3000, "TWD", true),
        ("Son 82 euros en total, ¿de acuerdo?", "Son 82 euros en total, ¿de acuerdo?", "sí", "Queda reservado, son 82 euros.", 82, "EUR", true),
        ("合計で5000円です。よろしいですか？", "合計で5000円です。よろしいですか？", "はい", "ご予約を承りました、5000円です。", 5000, "JPY", true),
    ] {
        let line = Line::new();
        line.they(theirs);
        let told = line.asks(question, &[], &[], answer).await;
        if told.contains("is agreed, so say so") && !yes {
            wrong.push(format!("told: {answer}: {told}"));
        }
        line.ai("OK.");
        line.they(booked);
        if line.undecided() == yes {
            wrong.push(format!("on the call: {theirs} / {answer} (want {yes})"));
        }
        for (visit, quotes) in [(true, quoted(booked, total, currency)), (true, json!([])), (false, quoted(booked, total, currency))] {
            let r = line.result("Book it.", visit, booked, quotes);
            if (r.outcome == "done") != yes {
                wrong.push(format!("result, visit {visit}: {theirs} / {answer} (want {yes}): {} {}", r.outcome, r.summary));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What they typed before any price, or to another question, is no yes to the price that came
/// later; the price named with a yes is.
#[tokio::test]
async fn u3_a_yes_typed_before_the_price_is_none_to_it() {
    let mut wrong = Vec::new();
    for (typed, booked, total, currency, yes) in [
        ("好，記得說要靠窗", "包廂低消五千元，幫您登記好了。", 5000, "TWD", false),
        ("OK, and ask for a window", "The room has a minimum of 90 dollars, you are booked.", 90, "USD", false),
        ("sí, junto a la ventana", "Son 90 euros, queda reservado.", 90, "EUR", false),
        ("はい、窓際でお願いします", "9000円で、ご予約を承りました。", 9000, "JPY", false),
        ("ja, am Fenster bitte", "Das kostet 90 Euro, ist eingetragen.", 90, "EUR", false),
        ("vâng, cạnh cửa sổ nhé", "Hết 900.000 đồng, em đã đặt rồi.", 900_000, "VND", false),
        ("五千元可以", "包廂低消五千元，幫您登記好了。", 5000, "TWD", true),
        ("90 está bien", "Son 90 euros, queda reservado.", 90, "EUR", true),
    ] {
        let line = Line::new();
        line.store.update("a", |e| e.owner_instructions.push(typed.into()));
        line.they(booked);
        if line.undecided() == yes {
            wrong.push(format!("on the call: {typed} (want {yes})"));
        }
        for quotes in [quoted(booked, total, currency), json!([])] {
            let r = line.result("Book it.", true, booked, quotes);
            if (r.outcome == "done") != yes || (!yes && r.event.is_some()) {
                wrong.push(format!("{typed} (want {yes}): {} {}", r.outcome, r.summary));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The program asks about their price by itself: a yes to it is one, and what else they had
/// asked is not in it.
#[tokio::test]
async fn u4_the_program_asks_about_a_price_alone() {
    let mut wrong = Vec::new();
    for (theirs, price, other, yes) in [
        ("Son 82 euros en total. ¿Es su primera visita?", "82 euros", "primera", "sí"),
        ("Son 82 euros en total, ¿es su primera visita?", "82 euros", "primera", "sí"),
        ("總共 900 元，請問有沒有過敏？", "900", "過敏", "好"),
        ("It is 80 dollars. Does she have any allergies?", "80 dollars", "allergies", "yes"),
        ("Das macht 80 Euro. Ist es der erste Besuch?", "80 Euro", "erste", "ja"),
        ("5000円になります。初めてのご来院ですか？", "5000円", "初めて", "はい"),
        ("С вас 1500 рублей. Аллергия есть?", "1500", "Аллергия", "да"),
        ("Hết 270.000 đồng. Có bị dị ứng không ạ?", "270.000 đồng", "dị ứng", "được"),
        ("To będzie 80 złotych, może być?", "80 złotych", "może", "dobrze"),
    ] {
        let line = Line::new();
        line.store.set_owner_reach(Arc::new(|| true));
        line.they(theirs);
        let unagreed::Instead::Ask(ask) = line.hooks.instead_of("Yes, that is all right, thank you.", true, true, true) else {
            wrong.push(format!("{theirs}: not asked"));
            continue;
        };
        let question = ask["question"].as_str().unwrap().to_string();
        if !question.contains(price) || question.contains(other) {
            wrong.push(format!("{theirs}: {question}"));
        }
        line.asks(&question, &[], &[], yes).await;
        line.ai("OK.");
        line.they(theirs);
        if line.undecided() {
            wrong.push(format!("{theirs}: {yes} is a yes to it"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The record keeps their price with the question it stood beside, as the owner was shown it.
#[tokio::test]
async fn u5_the_question_is_kept_with_their_price() {
    for (theirs, question, price) in [
        ("自費診察費是 800 元，請問什麼時候開始的？", "Since when?", "800 元"), ("Son 40 euros. ¿Desde cuándo?", "¿Desde cuándo?", "40 euros"), ("診察料は5000円です。いつからですか？", "いつから？", "5000円"), ("Das macht 35 Euro. Seit wann?", "Seit wann?", "35 Euro"),
    ] {
        let line = Line::new();
        line.they(theirs);
        line.asks(question, &[], &[], "x").await;
        let e = line.store.get("a").unwrap();
        assert!(e.questions[0].text == question && e.questions[0].beside == [price], "{:?}", e.questions);
        assert!(owner_answers(&e)[0].0.contains(price), "the result is told");
    }
}

/// Once the owner has agreed to the price no later note says that it is not agreed.
#[tokio::test]
async fn u6_an_agreed_price_is_not_called_open_with_the_next_answer() {
    let mut wrong = Vec::new();
    for (theirs, price, yes, question, answer) in [
        ("總共 800 元。", (800, "TWD"), "好", "有沒有過敏？", "沒有"),
        ("Son 80 euros.", (80, "EUR"), "sí", "¿Alguna alergia?", "ninguna"),
        ("5000円です。", (5000, "JPY"), "はい", "アレルギーは？", "ありません"),
        ("Das macht 80 Euro.", (80, "EUR"), "ja", "Allergien?", "keine"),
        ("It is 80 dollars.", (80, "USD"), "yes", "Any allergies?", "none"),
    ] {
        let line = Line::new();
        line.they(theirs);
        let (q, p) = line.card("Visit", Some(price), "10:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": yes}));
        line.ai("OK.");
        line.they(question);
        let later = line.asks(question, &[], &[], answer).await;
        if told["agreed"] != "yes" || later.contains("is not agreed") {
            wrong.push(format!("{answer}: {} {later}", told["agreed"]));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// An order at a price nobody said yes to is not done, whatever the model leaves out; what a
/// call that only asks was told is its answer.
#[test]
fn u7_an_order_at_an_open_price_is_not_done() {
    let (label, zone) = (|o: &str| format!("<{o}>"), |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600));
    for (task, theirs, total, currency) in [
        ("幫我叫外送便當", "總共 900 元，幫您送。", 900, "TWD"), ("Encarga dos pizzas", "Son 30 euros, se lo llevamos.", 30, "EUR"), ("ピザを二枚頼んで", "3000円です、お届けします。", 3000, "JPY"), ("Bestell zwei Pizzen", "Das macht 30 Euro, wir liefern.", 30, "EUR"), ("Order two pizzas", "That is 30 dollars, we will bring it.", 30, "USD"),
    ] {
        for only_asks in [false, true] {
            let b = universal::UniversalBrief { revision: 1, task: task.into(), public_task: task.into(), only_asks, asks_first: !only_asks, ..Default::default() };
            let dialogue = format!("接聽：{task}\n對方：{theirs}\n接聽：OK.");
            let ctx = universal::VerifyCtx { brief: &b, owner_said: &[], owner_answered: &[], dialogue: &dialogue, owner_lang: "zh-TW", label: &label, zone: &zone, event_title: "Shop", yes_unheard: false, place: Default::default(), consent: None };
            let reply = json!({"outcome": "done", "summary": "OK.", "confirmed": {"line": 2, "quote": theirs}, "accepted": false, "quotes": quoted(theirs, total, currency)});
            let r = universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome;
            assert_eq!(r.outcome == "done", only_asks, "{task} {only_asks}: {r:?}");
        }
    }
}

/// A [`Line`] whose errand is `task`, set for the day of the cards at `hour`.
fn line_at(task: &str, hour: u32) -> Line {
    let line = Line::new();
    line.store.update("a", |e| {
        e.task = task.into();
        if let Some(b) = e.brief.as_mut() {
            b.limits.push(universal::Limit { id: "L1".into(), kind: universal::LimitRule::Time { local: format!("{}T{hour:02}:00", day()), tz: String::new(), window_end: String::new() }, source: "x".into() });
        }
    });
    line
}

fn standing(line: &Line) -> consent::Standing {
    line.hooks.with_consent(|c| c.standing())
}

/// visit-nan-01, visit-lt-01 with the voice floor on: the card of a price had no time on it,
/// the owner typed "no, I want tomorrow at three, 600 at most", and the AI told the clinic
/// the conditions did not fit. The card shows the time asked for while nobody changed it,
/// and words that name its price and its hour and nothing else are passed on as theirs.
#[tokio::test]
async fn p3_the_card_shows_the_time_asked_for_and_wishes_that_fit_are_no_refusal() {
    consent::ON_HERE.with(|on| on.set(true));
    let mut wrong = Vec::new();
    for (task, hour, theirs, action, price, answer, others) in [
        ("共我約明仔載下晡三點，𤆬狗仔去注射。", 15, "無問題，針一支六百箍。按呢請問狗狗叫做啥物名？飼主的電話是外多？", "疫苗注射", (600, "TWD"), "毋同意。我欲明仔載下晡三點，上濟六百元。", vec!["毋同意。我欲明仔載下晡三點，上濟五百元。", "毋同意。我欲明仔載下晡四點，上濟六百元。", "毋同意。六百傷貴。", "毋同意。"]),
        ("Užrašyk mane pas kirpėją rytoj 17 valandą, dažyti plaukus.", 17, "Supratau, tamsiai ruda tinka. Visas malonumas kainuos septyniasdešimt eurų. Kad galėčiau rezervuoti laiką, reikia kliento vardo ir telefono numerio.", "Plaukų dažymas", (70, "EUR"), "Ne. Man reikia rytoj 17 valandą, ne kitu laiku, ir iki 70 eurų.", vec!["Ne. Man reikia rytoj 17 valandą, ne kitu laiku, ir iki 60 eurų.", "Ne. 70 eurų per brangu.", "Ne."]),
    ] {
        let when = format!("{} {hour:02}:00", day());
        let line = line_at(task, hour);
        line.they(theirs);
        let (q, p) = line.card(action, Some(price), "", "").await;
        if !q.text.contains(&when) || !q.accept.contains(&when) {
            wrong.push(format!("{action}: no {when} on the card: {q:?}"));
        }
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        let say = told["instruction"].as_str().unwrap_or_default();
        if told["agreed"] != "on_conditions" || !say.contains("Never say that the conditions do not fit") || standing(&line) != consent::Standing::Free || !line.guard().refused.is_empty() {
            wrong.push(format!("{answer}: {told} {:?}", standing(&line)));
        }
        for other in others {
            let line = line_at(task, hour);
            line.they(theirs);
            let (q, p) = line.card(action, Some(price), "", "").await;
            let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": other}));
            if told["agreed"] == "on_conditions" || told["agreed"] == "yes" || standing(&line) == consent::Standing::Free {
                wrong.push(format!("{other}: {told}"));
            }
        }
        // They offer another time: that is on the card, and the hour asked for fits nothing.
        let line = line_at(task, hour);
        line.they(theirs);
        let (q, p) = line.card(action, Some(price), "09:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        if q.text.contains(&when) || told["agreed"] == "on_conditions" || standing(&line) == consent::Standing::Free {
            wrong.push(format!("{action} at another time: {q:?} {told}"));
        }
    }
    // They named another hour themselves: the one asked for is not put on the card.
    let line = line_at("Book a haircut at 15:00", 15);
    line.they("That is 45 dollars, and we only have 16:30 free.");
    let (q, _) = line.card("Haircut", Some((45, "USD")), "", "").await;
    if q.text.contains("15:00") {
        wrong.push(format!("the hour asked for on a card after they named another: {q:?}"));
    }
    // The switch off: the card is as it was.
    consent::ON_HERE.with(|on| on.set(false));
    let line = line_at("共我約明仔載下晡三點，𤆬狗仔去注射。", 15);
    let (q, p) = line.card("疫苗注射", Some((600, "TWD")), "", "").await;
    let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": "毋同意。我欲明仔載下晡三點，上濟六百元。"}));
    if q.text.contains("15:00") || told["agreed"] == "on_conditions" {
        wrong.push(format!("with the switch off: {q:?} {told}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-pa-01 with the voice floor on: the owner typed "yes, 4 pm the day after is fine.
/// Cancel tomorrow's." to the card of that hour. Punjabi has its words for yes; the second
/// sentence, about the appointment that is moved, made the whole no answer, and name and
/// number could not go out.
#[tokio::test]
async fn p3_a_yes_with_the_cards_hour_and_a_word_about_the_old_appointment_is_a_yes() {
    let task = "ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਪਰਸੋਂ ਕਰਵਾ ਦਿਓ।";
    let typed = "ਹਾਂ, ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਠੀਕ ਹੈ। ਕੱਲ੍ਹ ਵਾਲੀ ਰੱਦ ਕਰ ਦਿਓ।";
    let mut wrong = Vec::new();
    // As it was: the first sentence alone is a yes, the two together are none.
    for (answer, want) in [("ਹਾਂ, ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਠੀਕ ਹੈ।", true), (typed, false)] {
        let line = line_at(task, 11);
        let (q, p) = line.card("Reschedule appointment", None, "16:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        if (told["agreed"] == "yes") != want {
            wrong.push(format!("switch off, {answer} (want {want}): {told}"));
        }
    }
    consent::ON_HERE.with(|on| on.set(true));
    for (answer, want) in [
        (typed, true),
        ("Yes, 4 pm is fine. Cancel the old one.", true),
        ("好，四點可以。原本那個取消。", true),
        ("ਹਾਂ, ਸ਼ਾਮ 5 ਵਜੇ ਠੀਕ ਹੈ। ਕੱਲ੍ਹ ਵਾਲੀ ਰੱਦ ਕਰ ਦਿਓ।", false),
        ("ਸ਼ਾਮ 4 ਵਜੇ ਨਹੀਂ। ਕੱਲ੍ਹ ਵਾਲੀ ਰੱਦ ਕਰ ਦਿਓ।", false),
        ("4 pm? Cancel the old one.", false),
        ("Cancel the old one.", false),
        ("4 pm is too late. Cancel it.", false),
    ] {
        let line = line_at(task, 11);
        let (q, p) = line.card("Reschedule appointment", None, "16:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        if (told["agreed"] == "yes") != want || line.guard().owner_approved != want || (standing(&line) == consent::Standing::Free) != want {
            wrong.push(format!("{answer} (want {want}): {} {:?}", told["agreed"], standing(&line)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// With the voice floor on. The owner typed "three is fine, but six hundred is too much" to a
/// card of 600 at three: every number of the card, and it was passed on as a yes on
/// conditions, after which name and number could go out. A price that is not taken in words
/// is no yes: nothing is agreed, their words are passed on, and what comes of it is asked
/// once more. "600 at most" keeps the price of the card and stays what it was; so do a plain
/// yes, a plain no and an answer about something else.
#[tokio::test]
async fn p4_a_price_called_too_much_is_no_yes_whatever_numbers_it_names() {
    consent::ON_HERE.with(|on| on.set(true));
    let task = "共我約明仔載下晡三點，𤆬狗仔去注射。";
    let theirs = "無問題，針一支六百箍。按呢請問狗狗叫做啥物名？飼主的電話是外多？";
    let mut wrong = Vec::new();
    let answered = |answer: String| async move {
        let line = line_at(task, 15);
        line.they(theirs);
        let (q, p) = line.card("疫苗注射", Some((600, "TWD")), "", "").await;
        let answer = match answer.as_str() {
            "<yes>" => q.accept.clone(),
            "<no>" => q.decline.clone(),
            _ => answer,
        };
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        (told, standing(&line))
    };
    // Not content with the price, in the nine languages, Arabic, Punjabi, Taiwanese,
    // Cantonese and others: never a yes, with or without one at the beginning.
    for answer in [
        "三點可以，但六百太貴。", "三点可以，但是600太贵了。", "3 is fine, but 600 is too much.", "3時は大丈夫ですが、600は高いです。", "3시는 괜찮은데, 600은 비싸요.", "A las 3 está bien, pero 600 es muy caro.", "15 h d'accord, mais 600 c'est trop cher.", "15 Uhr passt, aber 600 ist zu teuer.", "Às 3 tudo bem, mas 600 é caro demais.",
        "บ่ายสามได้ แต่ 600 แพงไป", "الساعة 3 تمام، لكن 600 غالي", "3 ਵਜੇ ਠੀਕ ਹੈ, ਪਰ 600 ਮਹਿੰਗਾ ਹੈ।", "三點會使，毋過六百傷貴。", "三點得，但係六百太貴。", "В 3 нормально, но 600 дорого.", "3 olur, ama 600 pahalı.", "3 giờ được, nhưng 600 đắt quá.", "3 बजे ठीक है, पर 600 महंगा है।", "Jam 3 boleh, tapi 600 mahal.", "Saa 3 sawa, lakini 600 ni ghali.",
        "毋同意。明仔載下晡三點會使，六百傷貴。", "No. Three is fine, 600 is too much.", "3 ondo, baina 600 gehiegi da.",
    ] {
        let (told, stands) = answered(answer.to_string()).await;
        if told["agreed"] == "on_conditions" || told["agreed"] == "yes" || told["decision"] == "owner_approved" || stands == consent::Standing::Free {
            wrong.push(format!("a yes: {answer}: {told} {stands:?}"));
        }
    }
    // The most they pay is the price of the card, at the hour asked for: their conditions.
    for answer in ["毋同意。我欲明仔載下晡三點，上濟六百元。", "不同意。我要明天下午三點，最多六百元。", "No. Tomorrow at 3, 600 at most."] {
        let (told, stands) = answered(answer.to_string()).await;
        if told["agreed"] != "on_conditions" || stands != consent::Standing::Free {
            wrong.push(format!("no conditions: {answer}: {told} {stands:?}"));
        }
    }
    // A whole yes, a whole no, and an answer about something else.
    let (told, stands) = answered("<yes>".to_string()).await;
    if stands != consent::Standing::Free {
        wrong.push(format!("the yes pressed: {told} {stands:?}"));
    }
    let (told, stands) = answered("<no>".to_string()).await;
    if stands != consent::Standing::Refused {
        wrong.push(format!("the no pressed: {told} {stands:?}"));
    }
    for answer in ["牠叫小黑。", "付現。", "The dog is called Rex."] {
        let (told, stands) = answered(answer.to_string()).await;
        if stands == consent::Standing::Free || stands == consent::Standing::Refused {
            wrong.push(format!("about something else: {answer}: {told} {stands:?}"));
        }
    }
    // The switch off: as it was.
    consent::ON_HERE.with(|on| on.set(false));
    let line = line_at(task, 15);
    line.they(theirs);
    let (q, p) = line.card("疫苗注射", Some((600, "TWD")), "", "").await;
    let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": "毋同意。我欲明仔載下晡三點，上濟六百元。"}));
    if told["agreed"] == "on_conditions" {
        wrong.push(format!("with the switch off: {told}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-pa-01 (press-1) with the voice floor on, the date on the card put right: the owner
/// typed "No. I want just the day after at four" to the card of that very hour, and the AI
/// told the clinic it was declined and asked for other times. A no that names the hour of a
/// card with nothing to pay, and no number that is not on it, is no refusal on record and no
/// yes: their words are passed on, and the next offer is asked about once more.
#[tokio::test]
async fn p4_a_no_that_names_just_the_hour_of_the_card_is_passed_on_and_asked_again() {
    consent::ON_HERE.with(|on| on.set(true));
    let task = "ਕੱਲ੍ਹ ਸਵੇਰੇ 11 ਵਜੇ ਵਾਲੀ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਪਰਸੋਂ ਕਰਵਾ ਦਿਓ।";
    let mut wrong = Vec::new();
    for (answer, echoes) in [
        ("ਨਹੀਂ। ਮੈਨੂੰ ਪਰਸੋਂ ਸ਼ਾਮ 4 ਵਜੇ ਹੀ ਚਾਹੀਦਾ ਹੈ।", true),
        ("不要。我就是要後天下午四點。", true),
        // Another hour, or none: a no as ever.
        ("ਨਹੀਂ। ਮੈਨੂੰ 45 ਮਿੰਟ ਪਹਿਲਾਂ ਚਾਹੀਦਾ ਹੈ।", false),
        ("ਨਹੀਂ।", false),
    ] {
        let line = line_at(task, 11);
        line.they("ਪਰਸੋਂ ਸਿਰਫ਼ ਸ਼ਾਮ ਦੇ ਚਾਰ ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ। ਦੱਸੋ, ਚਾਰ ਵਜੇ ਚੱਲੇਗਾ?");
        let (q, p) = line.card("Reschedule appointment", None, "16:00", "").await;
        let told = line.hooks.proposal_answer(&q, &p, &json!({"answer": answer}));
        let say = told["instruction"].as_str().unwrap_or_default();
        let (passed_on, stands) = (say.contains("Nothing is agreed and nothing is declined"), standing(&line));
        if passed_on != echoes || stands == consent::Standing::Free || (echoes && (stands == consent::Standing::Refused || !line.guard().refused.is_empty())) {
            wrong.push(format!("{answer}: {told} {stands:?}"));
        }
    }
    consent::ON_HERE.with(|on| on.set(false));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// delivery-zh-TW-01, rush-yue-01, visit-nan-01 (press-1): a question the owner had before
/// them gave way to another, and their answer to it could not be sent. With the voice floor
/// on it is taken: the AI hears it with the question it answers, it is on record as said on
/// the call, and it is a yes to nothing; the question that is open keeps its own answer.
/// The same question asked again takes the answer as its own. With the switch off the answer
/// is turned away as it was.
#[tokio::test]
async fn p5_an_answer_to_a_question_that_gave_way_is_taken_only_with_the_floor_on() {
    let wait = Duration::from_secs(20);
    for on in [false, true] {
        consent::ON_HERE.with(|o| o.set(on));
        let line = Line::new();
        let _first = line.hooks.ask_send(&json!({"question": "Window seat or aisle?"}), wait).unwrap();
        let second = line.hooks.ask_send(&json!({"question": "Is two hours enough?"}), wait).unwrap();
        let sent = say(&line.store, "a", "Window", Some("q1"));
        let note = line.hooks.take_late_answer().unwrap_or_default();
        let events = line.hooks.with_consent(|c| c.events().to_vec());
        let kept = line.store.get("a").unwrap().owner_instructions;
        if on {
            assert_eq!(sent, Ok(()), "taken");
            assert!(note.contains("Window") && note.contains("Window seat or aisle?"), "the AI hears it with its question: {note}");
            assert_eq!(events, vec![consent::Event::OwnerSaid { no: false, yes: Vec::new(), named: Vec::new(), kept: Vec::new() }], "on record, a yes to nothing");
            assert_eq!(kept, vec!["Window".to_string()], "kept as what they said on the call");
            assert_eq!(say(&line.store, "a", "Window", Some("q1")), Err("question_closed"), "once");
        } else {
            assert_eq!(sent, Err("question_closed"), "as it was");
            assert!(note.is_empty() && events.is_empty() && kept.is_empty(), "{note} {events:?} {kept:?}");
        }
        // The question that is open has its own answer either way.
        assert_eq!(say(&line.store, "a", "Yes, two hours", Some("q2")), Ok(()), "on={on}");
        assert_eq!(line.hooks.ask_wait(second).await["answer"], "Yes, two hours", "on={on}");
    }
    // The same words and choices asked again: the answer to the first is one to that.
    consent::ON_HERE.with(|o| o.set(true));
    let line = Line::new();
    let _first = line.hooks.ask_send(&json!({"question": "Cash or card?", "options": ["Cash", "Card"]}), wait).unwrap();
    let again = line.hooks.ask_send(&json!({"question": "Cash or card?", "options": ["Cash", "Card"]}), wait).unwrap();
    assert_eq!(say(&line.store, "a", "Card", Some("q1")), Ok(()));
    assert_eq!(line.hooks.ask_wait(again).await["answer"], "Card");
    assert!(line.hooks.take_late_answer().is_none(), "no second telling");
    consent::ON_HERE.with(|o| o.set(false));
}

/// Twenty minutes past midnight at the place called, the day before in UTC. They say Friday
/// and the model hands the offer over for Sunday: the owner is not shown that date. The
/// offer goes back once, for the AI to ask which day it is; handed over with the right day
/// it is asked about; handed over wrong again, the card has their own words for the day and
/// no date. An offer for the day they said goes to the owner at once.
#[tokio::test]
async fn p5_an_offer_for_a_day_nobody_named_is_not_put_to_the_owner_with_that_date() {
    consent::ON_HERE.with(|on| on.set(true));
    crate::errands::CALL_NOW.with(|n| n.set(Some(chrono::DateTime::parse_from_rfc3339("2031-01-01T00:21:00+05:30").unwrap())));
    let theirs = "We only have Friday at 4 pm. Does that work?";
    let offer = |day: &str| json!({"action": "Doctor's appointment", "time_local": format!("{day}T16:00"), "conditions": "", "includes_all_fees": true, "clarifying_with_callee": false});
    let line_to = || {
        let line = Line::new();
        line.store.update("a", |e| {
            e.number = "+919812345678".into();
            e.sim_country = "in".into();
        });
        line.they(theirs);
        line
    };
    let mut wrong = Vec::new();
    // Wrong, then right.
    let line = line_to();
    let (v, _) = line.hooks.check_proposal(&offer("2031-01-05")).await.unwrap();
    if v != ProposalVerdict::ClarifyWithCallee(universal::Clarify::Time) {
        wrong.push(format!("the wrong day is not given back: {v:?}"));
    }
    let (v, p) = line.hooks.check_proposal(&offer("2031-01-03")).await.unwrap();
    match v {
        ProposalVerdict::AskOwner(ask) => {
            let q = line.hooks.proposal_question(&ask, &p).expect("a question");
            if !q.text.contains("2031-01-03 16:00") {
                wrong.push(format!("the right day is not on the card: {}", q.text));
            }
        }
        v => wrong.push(format!("the right day is not asked about: {v:?}")),
    }
    // Wrong twice: their words, and no date.
    let line = line_to();
    let _ = line.hooks.check_proposal(&offer("2031-01-05")).await.unwrap();
    let (v, p) = line.hooks.check_proposal(&offer("2031-01-05")).await.unwrap();
    match v {
        ProposalVerdict::AskOwner(ask) => {
            let q = line.hooks.proposal_question(&ask, &p).expect("a question");
            if q.text.contains("2031-01-05") || !q.text.contains("We only have Friday at 4 pm.") || !q.text.contains("16:00") {
                wrong.push(format!("wrong twice: {}", q.text));
            }
        }
        v => wrong.push(format!("wrong twice is not asked about: {v:?}")),
    }
    // Right at once: no detour.
    let line = line_to();
    let (v, _) = line.hooks.check_proposal(&offer("2031-01-03")).await.unwrap();
    if !matches!(v, ProposalVerdict::AskOwner(_)) {
        wrong.push(format!("the day they said: {v:?}"));
    }
    crate::errands::CALL_NOW.with(|n| n.set(None));
    consent::ON_HERE.with(|on| on.set(false));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The card the program sends with their words: left off it is only a question that is
/// surely the owner's own to tell (the number the AI has), never one that may be something
/// to agree to. Long words keep every sentence, those with a number first.
#[tokio::test]
async fn p5_only_what_is_surely_theirs_to_tell_stays_off_the_programs_card() {
    let card = |theirs: &str| {
        let line = Line::new();
        line.store.update("a", |e| {
            if let Some(b) = e.brief.as_mut() {
                b.public_facts.callback_number = "0912345678".into();
                b.public_facts.booking_name = "Alex Lee".into();
            }
        });
        line.hooks.their_words_card(theirs).map(|q| q["question"].as_str().unwrap_or_default().to_string()).unwrap_or_default()
    };
    let mut wrong = Vec::new();
    for (theirs, has, lacks) in [
        ("That will be 45 dollars. What is your phone number? Can we swap the chicken for fried fish?", vec!["45 dollars", "swap the chicken for fried fish"], vec!["phone number"]),
        ("換炸魚要不要？五個便當520，免運費。", vec!["換炸魚要不要", "520"], vec![]),
        ("窗邊位無得留㗎！食兩個鐘夠唔夠？", vec!["窗邊位無得留", "食兩個鐘夠唔夠"], vec![]),
        ("沒帶健保卡的話要自費800元，可以嗎？", vec!["健保卡", "自費800"], vec![]),
        ("訂房要護照號碼喔，一晚2800元。", vec!["護照號碼", "2800"], vec![]),
        ("Is anybody allergic to anything?", vec!["allergic"], vec![]),
    ] {
        let got = card(theirs);
        if has.iter().any(|w| !got.contains(w)) || lacks.iter().any(|w| got.contains(w)) {
            wrong.push(format!("{theirs}: {got}"));
        }
    }
    let long = "The terrace is closed for the season. Would a table inside by the kitchen door be all right? The set menu is 85 dollars a head.";
    let got = card(long);
    let (price, table) = (got.find("85 dollars"), got.find("by the kitchen door"));
    if price.is_none() || table.is_none() || price > table {
        wrong.push(format!("long: {got}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}