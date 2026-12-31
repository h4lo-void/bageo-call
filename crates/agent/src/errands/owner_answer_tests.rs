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
        (Some((800, "TWD")), "10:00", vec!["since two days ago. I have a passport, no health card. ok with 800", "800 is fine", "八百可以", "沒有健保卡，800元", "800 está bien", "800 passt", "800 ça va", "800円で大丈夫です", "800원 좋아요", "được, 800", "800 va bene", "800 хорошо", "d'acord, 800"],
            vec!["since two days ago", "ok with 700", "800 is too much", "800太貴", "800 at most", "最多800", "800?", "not 800", "800 no", "nicht 800", "800 es demasiado", "ask if 800 is with tax"]),
        (Some((18, "CNY")), "", vec!["没拍照，退这份就行，18块", "18元", "18元可以"], vec!["没拍照", "20块", "18块不行", "18块太少"]),
        (None, "16:00", vec!["ਸ਼ਾਮ 4 ਵਜੇ ਠੀਕ ਹੈ", "Ora 4, jemi tre veta", "4 pm works", "下午四點", "16時で", "a las cuatro", "à seize heures", "um 16 Uhr", "4 giờ chiều", "в четыре", "الساعة 4"],
            vec!["ਸ਼ਾਮ 5 ਵਜੇ ਠੀਕ ਹੈ", "ਸ਼ਾਮ 4 ਵਜੇ ਨਹੀਂ", "Ora 5", "Jo në orën 4", "4 pm does not work", "下午四點不行", "下午五點", "nicht um 16 Uhr", "à dix-sept heures", "4 giờ không được", "не в четыре", "jemi tre veta"]),
    ] {
        for (list, want) in [(yes, true), (other, false)] {
            for answer in list {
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
        assert!(told.contains("that is not in the answer is not agreed either") && (options.is_empty() || told.contains("their own words count")), "{answer}: {told}");
        assert!(price.is_empty() || (told.contains("the price is not agreed") && told.contains(price)), "{answer}: {told}");
    }
}
