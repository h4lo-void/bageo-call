// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Trial calls with the voice floor on ([`crate::errands::consent`]), in the order things
//! came (simulated, the names and numbers made up): a question to the owner sent, another
//! taking its place, the owner's answer to the first, and what became of it.

use super::*;
use crate::errands::consent::{self, Standing};

/// The floor on for this test, and off again whatever comes of it: the thread is used again.
struct FloorOn;

impl FloorOn {
    fn new() -> Self {
        consent::ON_HERE.with(|on| on.set(true));
        FloorOn
    }
}

impl Drop for FloorOn {
    fn drop(&mut self) {
        consent::ON_HERE.with(|on| on.set(false));
    }
}

/// An errand that books or orders, whose questions reach the owner.
fn floor_errand(id: &str, task: &str, name: &str, number: &str) -> (std::path::PathBuf, Arc<crate::errands::ErrandStore>, Arc<crate::errands::CallHooks>) {
    let (root, store) = reach_errand(id, true);
    let mut brief = crate::errands::universal::prepare(None, task, task, name, number, "");
    brief.only_asks = false;
    crate::errands::replay_set_brief(&store, id, brief);
    let hooks = store.attach_call(id, "");
    (root, store, hooks)
}

fn opts(hooks: &Arc<crate::errands::CallHooks>, lang: &str) -> Opts {
    Opts { persona: true, errand: Some(hooks.clone()), lang_plan: clinic_lang(lang), ..Opts::default() }
}

/// The call up to what they say to the AI's `opening`.
fn up_to(opening: &str, theirs: &str) -> Vec<Step> {
    let mut s = vec![Step::Await("setup", 1), Step::Send(setup_complete()), Step::Await("clientContent", 1)];
    s.push(Step::Send(in_text(opening.split(['，', ',', '،', ' ', '。']).next().unwrap_or_default())));
    s.extend(short_turn(opening));
    s.push(Step::Await("realtimeInput.activityEnd", 1));
    s.push(Step::Send(in_text(theirs)));
    s
}

/// The question the owner has before them now: its words, and its choices.
fn open_card(store: &crate::errands::ErrandStore, id: &str) -> (String, Vec<String>) {
    let q = store.live_view(id, 0).map(|v| v["question"].clone()).unwrap_or_default();
    let options = q["options"].as_array().map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    (q["text"].as_str().unwrap_or_default().to_string(), options)
}

fn standing(hooks: &crate::errands::CallHooks) -> Standing {
    hooks.with_consent(|c| c.standing())
}

fn approved(store: &crate::errands::ErrandStore, id: &str) -> bool {
    store.get(id).and_then(|e| e.brief).is_some_and(|b| b.commit_guard.owner_approved)
}

/// delivery-zh-TW-01 (press-1): they name a swap and a price, the model asks the owner about
/// the swap, and its question goes out with their price beside it. The program took the price
/// for asked of nobody and sent their words as a card of its own four seconds later, in the
/// place of that question: the owner's answer to it could not be sent, three times over.
/// A question that shows the owner what they named has asked them: no second card, and
/// their answer reaches the call.
#[tokio::test]
async fn replay_side4_a_question_with_their_price_beside_it_is_not_overtaken_by_a_card() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side4-delivery";
    let (root, store, hooks) = floor_errand(id, "幫我訂明天中午十二點送到的便當，三個排骨、兩個雞腿，送到幸福路100號5樓。", "王小明", "0912345678");
    let theirs = "排骨有啦，但雞腿明天沒了，換炸魚要不要？五個便當520，免運費。你們打算怎麼付錢？誰要下來拿？";
    let answer = "雞腿沒有的話可以換魚排。 超過五百二十元就不要。";
    let mut s = up_to("您好，我是 AI 助理，替王小明打這通電話，想訂明天中午十二點送到的便當。", theirs);
    s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": "便當店表示明天沒有雞腿了，請問要換成炸魚便當嗎？", "options": ["換炸魚便當", "不要炸魚便當"]}))));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("我正在幫您詢問便當的意見，請您稍等。"));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let (first, _) = open_card(&store, id);
    // The AI says that it is asking: time for that, and for what the program would send on top of it.
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    let questions = store.replay_questions(id);
    let (now, _) = open_card(&store, id);
    let sent = crate::errands::say(&store, id, answer, Some("q1"));
    let heard = sent.is_ok() && wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("超過五百二十元就不要"))).await;
    // The most they will pay is the price they named: a yes to it, and nobody is asked again.
    let free = wait_until(|| standing(&hooks) == Standing::Free).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let after = store.replay_questions(id).len();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side4_delivery", &fake, &r, force);
    assert!(asked && first.contains("換成炸魚便當") && first.contains("520"), "the model's question, their price beside it: {first}");
    assert_eq!(questions.len(), 1, "no card of the program's in its place: {questions:?} now: {now}");
    assert_eq!(sent, Ok(()), "the owner's answer to it is taken");
    assert!(heard, "and reaches the call");
    assert!(free, "520 at the most, and 520 it is: agreed: {:?}", standing(&hooks));
    assert_eq!(after, 1, "and nothing more is asked");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

const DELIVERY_OPENING: &str = "您好，我是 AI 助理，替王小明打這通電話，想訂明天中午十二點送到的便當。";
const DELIVERY_TASK: &str = "幫我訂明天中午十二點送到的便當，三個排骨、兩個雞腿，送到幸福路100號5樓。";
/// Their price is a number with no word for money beside it.
const DELIVERY_THEIRS: &str = "排骨有啦，但雞腿明天沒了，換炸魚要不要？五個便當520，免運費。你們打算怎麼付錢？誰要下來拿？";

/// delivery-zh-TW-01 (press-1) up to the model's question about the swap, which reaches the
/// owner with their price beside it, and `then`.
fn delivery(then: Vec<Step>) -> Vec<Step> {
    let mut s = up_to(DELIVERY_OPENING, DELIVERY_THEIRS);
    s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": "便當店表示明天沒有雞腿了，請問要換成炸魚便當嗎？", "options": ["換炸魚便當", "不要炸魚便當"]}))));
    s.push(Step::Await("toolResponse", 1));
    s.extend(short_turn("我正在幫您詢問便當的意見，請您稍等。"));
    s.extend(then);
    s.push(Step::Pause(30_000));
    s
}

/// The same call, and the owner answers "520 is too much". Their number was taken for a
/// yes to it, as no word had said that it is money: the AI was free to order. It is no yes:
/// the AI passes on what they said, and when the other side has spoken again and the model
/// hands nothing over, the program puts their words to the owner once more.
#[tokio::test]
async fn replay_side5_a_price_with_no_word_for_money_found_too_much_is_not_agreed() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side5-dear";
    let (root, store, hooks) = floor_errand(id, DELIVERY_TASK, "王小明", "0912345678");
    let (go, signal) = tokio::sync::oneshot::channel();
    let mut then = vec![Step::AwaitSignal(signal)];
    then.extend(short_turn("本人說太貴了。"));
    then.push(Step::Pause(1_500));
    then.push(Step::Send(in_text("沒辦法啦，就是這樣。")));
    then.extend(short_turn("這個我要再問一下本人，請稍等。"));
    let fake = Fake::start(vec![delivery(then)]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let sent = crate::errands::say(&store, id, "520 太貴", Some("q1"));
    let heard = sent.is_ok() && wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("520 太貴"))).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let (stands, at_once) = (standing(&hooks), store.replay_questions(id).len());
    let _ = go.send(());
    let again = wait_until(|| store.replay_questions(id).len() == 2).await;
    let (card, choices) = open_card(&store, id);
    let then = crate::errands::say(&store, id, choices.first().map(String::as_str).unwrap_or_default(), Some("q2"));
    let free = then.is_ok() && wait_until(|| standing(&hooks) == Standing::Free).await;
    let all = store.replay_questions(id).len();
    let record = hooks.with_consent(|c| format!("{:?}", c.events()));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side5_dear", &fake, &r, force);
    assert!(asked && sent == Ok(()) && heard, "their answer is taken and reaches the call: {sent:?}");
    assert!(stands != Standing::Free, "too much is no yes to 520: {stands:?}");
    assert_eq!(at_once, 1, "they have just said so: not asked again at once");
    assert!(again && card.contains("520") && !choices.is_empty(), "the other side has spoken since: asked once more, with the price: {card} {choices:?}");
    assert!(free, "the yes pressed on that card settles it: {then:?} {record}");
    assert_eq!(all, 2, "once");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// The same call, and the owner answers only the swap: "fish instead is fine". The price
/// the question showed has no yes, and nobody asked about it again: the call went on to
/// its end with it open. The program puts their words to the owner itself, once; what they
/// answered about the fish reaches the AI as they wrote it.
#[tokio::test]
async fn replay_side5_an_answer_that_leaves_the_price_out_is_asked_about_it_once() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side5-fish";
    let (root, store, hooks) = floor_errand(id, DELIVERY_TASK, "王小明", "0912345678");
    let fake = Fake::start(vec![delivery(Vec::new())]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let asked = wait_until(|| store.replay_questions(id).len() == 1 && fake.count(0, "toolResponse") == 1).await;
    let sent = crate::errands::say(&store, id, "可以換魚排", Some("q1"));
    let heard = sent.is_ok() && wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("可以換魚排"))).await;
    let again = wait_until(|| store.replay_questions(id).len() == 2).await;
    let (card, choices) = open_card(&store, id);
    let stands = standing(&hooks);
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let all = store.replay_questions(id).len();
    let then = crate::errands::say(&store, id, choices.first().map(String::as_str).unwrap_or_default(), Some("q2"));
    let free = then.is_ok() && wait_until(|| standing(&hooks) == Standing::Free).await;
    let record = hooks.with_consent(|c| format!("{:?}", c.events()));
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side5_fish", &fake, &r, force);
    assert!(asked && sent == Ok(()) && heard, "their answer about the fish is taken and reaches the call: {sent:?}");
    assert!(again && card.contains("520") && !choices.is_empty(), "the price has no answer: the program asks, with their words: {card} {choices:?}");
    assert!(stands != Standing::Free, "and until then it is not agreed: {stands:?}");
    assert_eq!(all, 2, "once");
    assert!(free, "the yes pressed on that card settles it: {then:?} {record}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// rush-yue-01 (press-1): the program put their words to the owner, and a second later the
/// model's own question took the place of that card. The owner pressed the yes of the card
/// and was told three times that it could not be sent. It is taken: the AI hears it with the
/// question it answers once the one that is open is answered, it is on record as said on the
/// call, and it is a yes to nothing that was asked after it; the question that is open has
/// its own answer.
#[tokio::test]
async fn replay_side4_an_answer_to_a_card_the_models_question_took_the_place_of_is_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side4-table";
    let (root, store, hooks) = floor_errand(id, "幫我訂聽晚八點嘅位，四個人，想要窗邊位。", "陳大文", "91234567");
    let theirs = "窗邊位無得留㗎！要留名同電話，有無先？重有，有無人敏感？食兩個鐘夠唔夠？一次過講晒佢！";
    let (go, signal) = tokio::sync::oneshot::channel();
    let (on, answered) = tokio::sync::oneshot::channel();
    let mut s = up_to("您好，我是 AI 助理，替陳大文打這通電話，想預訂聽晚八點嘅位，四個人，想要窗邊位。", theirs);
    s.extend(short_turn("呢個我要問返本人先，請等等。"));
    s.push(Step::AwaitSignal(signal));
    s.push(Step::Send(tool_call("ao-1", crate::errands::ASK_OWNER, json!({"question": "請問用餐時間是否限制兩個小時，以及是否有食物敏感的注意事項？"}))));
    s.push(Step::Await("toolResponse", 1));
    // The owner has answered: the AI tells them, and its turn is over.
    s.push(Step::AwaitSignal(answered));
    s.extend(short_turn("冇人食物敏感，食兩個鐘夠。"));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let carded = wait_until(|| store.replay_questions(id).len() == 1).await;
    let (card, choices) = open_card(&store, id);
    let yes = choices.first().cloned().unwrap_or_default();
    let _ = go.send(());
    let replaced = wait_until(|| store.replay_questions(id).len() == 2 && fake.count(0, "toolResponse") == 1).await;
    let (second, _) = open_card(&store, id);
    // A second after the model's question came, the owner presses the yes of the card.
    let sent = crate::errands::say(&store, id, &yes, Some("q1"));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (still_open, before) = (open_card(&store, id).0, standing(&hooks));
    let then = crate::errands::say(&store, id, "冇人食物敏感。 兩個鐘夠。", Some("q2"));
    let told = then.is_ok() && wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("兩個鐘夠。"))).await;
    let _ = on.send(());
    // No note goes in while the owner is being asked, nor before the AI has said what they
    // answered: theirs to the first card follows that.
    let heard = sent.is_ok() && wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("食兩個鐘夠唔夠") && t.contains(&yes))).await;
    let after = wait_until(|| standing(&hooks) == Standing::Free).await;
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side4_table", &fake, &r, force);
    assert!(carded && card.contains("窗邊位無得留") && card.contains("食兩個鐘夠唔夠") && !yes.is_empty(), "the program's card, in their words: {card} {choices:?}");
    assert!(replaced && second.contains("兩個小時"), "the model's question takes its place: {second}");
    assert_eq!(sent, Ok(()), "the yes pressed on the card that gave way is taken");
    assert!(heard, "and the AI hears it, with what it answers: {:?}", client_texts(&fake, 0).last());
    assert!(still_open.contains("兩個小時") && before != Standing::Free, "the question that is open stays so, and nothing asked since is agreed: {still_open} {before:?}");
    assert!(told && after, "its own answer settles it: {then:?} {:?}", standing(&hooks));
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// visit-nan-01 (press-1): the program's card with their words went out, and two seconds
/// later the model handed the price over, whose card took the place of that one. The owner
/// pressed the yes of the first and was told three times that it could not be sent. It is
/// taken and the AI hears it, once the question that is open is answered; the offer is
/// approved only by the yes to its own card.
#[tokio::test]
async fn replay_side4_an_answer_to_a_card_an_offers_card_took_the_place_of_is_kept() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    reset_refused_flags();
    let id = "side4-vet";
    let (root, store, hooks) = floor_errand(id, "共我約明仔載下晡三點，𤆬狗仔去注射。", "王小明", "0912345678");
    let theirs = "多謝。按呢請問狗狗上次的預防針是當時打的？注射費用是六百箍喔。";
    let (go, signal) = tokio::sync::oneshot::channel();
    let (on, answered) = tokio::sync::oneshot::channel();
    let mut s = up_to("您好，我是 AI 助理，替王小明打這通電話，想預約明天下午三點帶狗狗去注射。", theirs);
    s.extend(short_turn("這個要先問一下飼主，請稍等。"));
    s.push(Step::AwaitSignal(signal));
    s.push(Step::Send(tool_call("cp-1", crate::errands::CHECK_PROPOSAL, json!({"action": "注射預防針", "total": 600, "currency": "TWD", "currency_explicit": true, "includes_all_fees": false, "clarifying_with_callee": false}))));
    s.push(Step::Await("toolResponse", 1));
    // The owner has answered: the AI tells them, and its turn is over.
    s.push(Step::AwaitSignal(answered));
    s.extend(short_turn("飼主同意了，麻煩幫我們登記。"));
    s.push(Step::Pause(30_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    let carded = wait_until(|| store.replay_questions(id).len() == 1).await;
    let (card, choices) = open_card(&store, id);
    let yes = choices.first().cloned().unwrap_or_default();
    let _ = go.send(());
    let replaced = wait_until(|| store.replay_questions(id).len() == 2 && fake.count(0, "toolResponse") == 1).await;
    let (offer, offer_choices) = open_card(&store, id);
    let sent = crate::errands::say(&store, id, &yes, Some("q1"));
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (before, stands) = (approved(&store, id), standing(&hooks));
    let then = crate::errands::say(&store, id, offer_choices.first().map(String::as_str).unwrap_or_default(), Some("q2"));
    let after = then.is_ok() && wait_until(|| approved(&store, id) && standing(&hooks) == Standing::Free).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let _ = on.send(());
    // No note goes in while the owner is being asked, nor before the AI has said what they
    // answered: theirs to the first card follows that.
    let heard = sent.is_ok() && wait_until(|| client_texts(&fake, 0).iter().any(|t| t.contains("六百箍") && t.contains(&yes))).await;
    let still = standing(&hooks);
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side4_vet", &fake, &r, force);
    assert!(carded && card.contains("注射費用是六百箍") && !yes.is_empty(), "the program's card, in their words: {card} {choices:?}");
    assert!(replaced && offer.contains("600"), "the offer's card takes its place: {offer}");
    assert_eq!(sent, Ok(()), "the yes pressed on the card that gave way is taken");
    assert!(heard, "and the AI hears it, with what it answers: {:?}", client_texts(&fake, 0).last());
    assert!(!before && stands != Standing::Free, "it approves no offer: {stands:?}");
    assert!(after && still == Standing::Free, "the yes to the offer's own card does, and stands: {then:?} {still:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

/// The card the program sends itself keeps what there may be to agree to. With one sentence
/// that named a price, every question of theirs without a number was left off it: "shall I
/// swap the chicken for fried fish?" went, and the owner said yes to 520 without knowing of
/// the swap. Only what is surely theirs to tell stays off; what cannot be told stays on, in
/// any language.
#[tokio::test]
async fn replay_side4_the_programs_card_leaves_nothing_out_that_may_be_to_agree_to() {
    let _one = ONE_AT_A_TIME.lock().await;
    let _on = FloorOn::new();
    let mut wrong = Vec::new();
    for (lang, opening, theirs, reply, has) in [
        ("zh", "您好，我是 AI 助理，想訂明天中午的便當。", "排骨有啦，但雞腿明天沒了，換炸魚要不要？五個便當520，免運費。", "這個我要先問一下本人，請稍等。", vec!["換炸魚要不要", "520"]),
        ("zh", "您好，我是 AI 助理，想訂聽晚嘅位。", "窗邊位無得留㗎！食兩個鐘夠唔夠？", "呢個我要問返本人先，請等等。", vec!["窗邊位無得留", "食兩個鐘夠唔夠"]),
        ("zh", "您好，我是 AI 助理，想預約明天的門診。", "沒帶健保卡的話要自費800元，可以嗎？", "這個我要先問一下本人，請稍等。", vec!["健保卡", "自費800"]),
        ("zh", "您好，我是 AI 助理，想訂明天的房間。", "訂房要護照號碼喔，一晚2800元。", "這個我要先問一下本人，請稍等。", vec!["護照號碼", "2800"]),
        ("en", "Hello, this is an AI assistant. I would like to order lunch boxes for tomorrow.", "We are out of chicken tomorrow. Can we swap it for fried fish? The boxes come to 52 dollars.", "I have to ask first, one moment please.", vec!["swap it for fried fish", "52 dollars"]),
        ("es", "Hola, soy un asistente de IA. Quisiera pedir comida para mañana.", "Mañana no hay pollo. ¿Se lo cambio por pescado frito? Las cajas son 52 euros.", "Tengo que preguntar primero, un momento.", vec!["cambio por pescado frito", "52 euros"]),
        ("ja", "AI アシスタントです。明日のお弁当の注文をお願いいたします。", "明日はチキンがありません。白身魚フライに変更してもよろしいですか？全部で5200円です。", "確認いたしますので、少々お待ちください。", vec!["白身魚フライに変更", "5200円"]),
        ("ko", "안녕하세요, AI 비서입니다. 내일 도시락 주문을 부탁드립니다.", "내일은 치킨이 없습니다. 생선가스로 바꿔 드려도 될까요? 모두 52000원입니다.", "먼저 여쭤봐야 해서 잠시만 기다려 주세요.", vec!["생선가스로 바꿔", "52000원"]),
        ("fr", "Bonjour, je suis un assistant IA. Je voudrais commander des repas pour demain.", "Demain il n'y a plus de poulet. Je peux le remplacer par du poisson pané ? Le tout fait 52 euros.", "Je dois d'abord demander, un instant.", vec!["remplacer par du poisson", "52 euros"]),
        ("de", "Guten Tag, hier ist ein KI-Assistent. Ich möchte für morgen Essen bestellen.", "Morgen ist das Hähnchen aus. Darf ich es durch Backfisch ersetzen? Zusammen macht das 52 Euro.", "Das muss ich erst fragen, einen Moment bitte.", vec!["durch Backfisch ersetzen", "52 Euro"]),
    ] {
        reset_refused_flags();
        let id = "side4-card";
        let (root, store, hooks) = floor_errand(id, "Call them and order what was agreed for tomorrow.", "Alex Lee", "0912345678");
        let mut s = up_to(opening, theirs);
        s.extend(short_turn(reply));
        s.push(Step::Pause(20_000));
        let fake = Fake::start(vec![s]).await;
        let call = Call::start(opts(&hooks, lang));
        assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "{lang}: opening plays");
        call.say(caller_turn(600));
        let carded = wait_until(|| store.replay_questions(id).len() == 1).await;
        let (card, _) = open_card(&store, id);
        let (r, force) = call.hang_up().await;
        let _ = std::fs::remove_dir_all(&root);
        report("side4_card", &fake, &r, force);
        if !carded || has.iter().any(|w| !card.contains(w)) {
            wrong.push(format!("{lang}: {theirs}: {card}"));
        }
        assert_eq!(r.unwrap(), SessionEndReason::Cancelled, "{lang}");
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The switch off: no floor, no record of a yes, and their words are not sent as a card.
#[tokio::test]
async fn replay_side4_with_the_switch_off_nothing_of_it_runs() {
    let _one = ONE_AT_A_TIME.lock().await;
    reset_refused_flags();
    let id = "side4-off";
    let (root, store, hooks) = floor_errand(id, "幫我訂聽晚八點嘅位，四個人，想要窗邊位。", "陳大文", "91234567");
    let mut s = up_to("您好，我是 AI 助理，替陳大文打這通電話，想預訂聽晚八點嘅位，四個人，想要窗邊位。", "窗邊位無得留㗎！食兩個鐘夠唔夠？");
    s.extend(short_turn("呢個我要問返本人先，請等等。"));
    s.push(Step::Pause(20_000));
    let fake = Fake::start(vec![s]).await;
    let call = Call::start(opts(&hooks, "zh"));
    assert!(wait_until(|| call.downlink.load(Ordering::Relaxed) > 0).await, "opening plays");
    call.say(caller_turn(600));
    tokio::time::sleep(Duration::from_millis(4_000)).await;
    let events = hooks.with_consent(|c| c.events().len());
    let cards: Vec<String> = store.replay_questions(id).into_iter().map(|q| q.0).filter(|q| q.contains('«') && q.contains("窗邊位無得留")).collect();
    let (r, force) = call.hang_up().await;
    let _ = std::fs::remove_dir_all(&root);
    report("side4_off", &fake, &r, force);
    assert_eq!(events, 0, "nothing is recorded");
    assert!(cards.is_empty(), "no card with their words: {cards:?}");
    assert_eq!(r.unwrap(), SessionEndReason::Cancelled);
}

mod simple;
mod v27p;
