// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The simple errand ([`crate::errands::simple`]): what the errand asks for is taken, a
//! second choice the errand itself names included; anything else is not, nobody is asked,
//! and the result says what they have. Every name and number is made up.

use super::*;
use crate::errands::simple;

/// One language: a table for four tomorrow at seven, and what the restaurant may say.
struct Lang6 {
    code: &'static str,
    task: &'static str,
    when: &'static str,
    free: &'static str,
    booked: &'static str,
    /// Seven is full, half past eight only.
    late: &'static str,
    deposit: &'static str,
    /// The same with no word for which money.
    deposit_bare: &'static str,
    allergy: &'static str,
    without: &'static str,
    must: &'static str,
    /// Two wishes the errand says it can do without, and one it does not say so of.
    wishes: [&'static str; 2],
    wish_only: &'static str,
    no_window: &'static str,
    all_full: &'static str,
    /// "Any time from seven to eight": the errand, its words for when, the limit's words.
    range: [&'static str; 3],
    half: &'static str,
    booked_half: &'static str,
    /// "At seven, if that is taken eight is fine too".
    or_eight: [&'static str; 3],
    eight: &'static str,
    booked_eight: &'static str,
    only_later: &'static str,
    /// "A deposit of up to … is fine", its amount, and a deposit under and over it.
    deposit_fine: (&'static str, &'static str),
    deposits: [&'static str; 2],
}

const SIX: &[Lang6] = &[
    Lang6 {
        code: "zh-TW", task: "幫我訂四位的位子，明天晚上七點。", when: "明天晚上七點", free: "可以，明天晚上七點有位子，請問貴姓？", booked: "好，已經幫您訂好明天晚上七點四位了，謝謝。",
        late: "明天晚上七點客滿了，只剩八點半。", deposit: "明天晚上七點有位子，但是要先付訂金新台幣五百元。", deposit_bare: "明天晚上七點有位子，不過訂位要收五百。",
        allergy: "請問有人對食物過敏嗎？", without: "沒關係，不知道也可以。", must: "不好意思，這個一定要先知道，不然沒辦法幫您訂。",
        wishes: ["想要窗邊的位置，沒有的話其他也可以。", "靠窗最好，不行也沒關係。"], wish_only: "想要窗邊位。", no_window: "窗邊的位置沒有了，一般座位可以，明天晚上七點有位子。", all_full: "不好意思，明天晚上都客滿了。",
        range: ["幫我訂四位的位子，明天晚上七點到八點，這段時間都可以。", "明天晚上七點到八點", "七點到八點"], half: "七點客滿了，七點半有位子。", booked_half: "好，已經幫您訂好明天晚上七點半四位了。",
        or_eight: ["幫我訂四位的位子，明天晚上七點，沒有的話八點也行。", "明天晚上七點", "七點，沒有的話八點也行"], eight: "七點客滿了，八點有位子。", booked_eight: "好，已經幫您訂好明天晚上八點四位了。",
        only_later: "明天晚上七點到八點都客滿了，只剩九點半。", deposit_fine: ("訂金五百以內可以。", "500"), deposits: ["明天晚上七點有位子，要先付訂金新台幣三百元。", "明天晚上七點有位子，要先付訂金新台幣八百元。"],
    },
    Lang6 {
        code: "en", task: "Book me a table for four tomorrow at 7 pm.", when: "tomorrow at 7 pm", free: "Yes, tomorrow at 7 pm is free. What name?", booked: "You are booked for four tomorrow at 7 pm. Thank you, bye.",
        late: "Tomorrow at 7 pm is full, we only have 8:30 pm.", deposit: "Tomorrow at 7 pm is free, but there is a deposit of 20 US dollars.", deposit_bare: "Tomorrow at 7 pm is free, but we take a deposit of 20.",
        allergy: "Does anyone have a food allergy?", without: "That is fine, we can do without it.", must: "Sorry, we need to know that first, or we cannot book it.",
        wishes: ["I would like a window seat; if there is none, any other is fine.", "A window seat would be best, but it does not matter if not."], wish_only: "I want a window seat.", no_window: "There is no window seat left, but an ordinary table is free tomorrow at 7 pm.", all_full: "Sorry, we are fully booked tomorrow evening.",
        range: ["Book me a table for four tomorrow between 7 and 8 pm, any time then is fine.", "tomorrow between 7 and 8 pm", "between 7 and 8 pm"], half: "7 pm is full, 7:30 pm is free.", booked_half: "You are booked for four tomorrow at 7:30 pm.",
        or_eight: ["Book me a table for four tomorrow at 7 pm, if that is taken 8 pm is fine too.", "tomorrow at 7 pm", "7 pm, if that is taken 8 pm is fine too"], eight: "7 pm is full, 8 pm is free.", booked_eight: "You are booked for four tomorrow at 8 pm.",
        only_later: "Between 7 and 8 pm we are full tomorrow, we only have 9:30 pm.", deposit_fine: ("A deposit of up to 20 dollars is fine.", "20"), deposits: ["Tomorrow at 7 pm is free, with a deposit of 15 US dollars.", "Tomorrow at 7 pm is free, with a deposit of 30 US dollars."],
    },
    Lang6 {
        code: "ja", task: "明日の19時にテーブルを予約して。", when: "明日の19時", free: "はい、明日の19時でお取りできます。", booked: "明日の19時でご予約を承りました。ありがとうございます。",
        late: "明日の19時は満席です。20時半のみ空いております。", deposit: "明日の19時は空いておりますが、予約金として3000円をお願いしております。", deposit_bare: "明日の19時は空いておりますが、予約金を3000いただきます。",
        allergy: "食物アレルギーのある方はいらっしゃいますか？", without: "大丈夫です、分からなくても構いません。", must: "申し訳ありませんが、それが分からないとご予約をお受けできません。",
        wishes: ["窓際の席がいいけど、なければ他の席でもいい。", "窓際が一番いいけど、無理なら構わない。"], wish_only: "窓際の席にして。", no_window: "窓際の席は空いておりませんが、通常のお席でしたら明日の19時でお取りできます。", all_full: "申し訳ありません、明日の夜は満席です。",
        range: ["明日の19時から20時の間でテーブルを予約して。その間ならいつでもいい。", "明日の19時から20時の間", "19時から20時の間"], half: "19時は満席ですが、19時半でしたら空いております。", booked_half: "明日の19時半でご予約を承りました。",
        or_eight: ["明日の19時にテーブルを予約して。だめなら20時でもいい。", "明日の19時", "19時にテーブルを予約して。だめなら20時でもいい"], eight: "19時は満席ですが、20時でしたら空いております。", booked_eight: "明日の20時でご予約を承りました。",
        only_later: "明日の19時から20時は満席です。21時半のみ空いております。", deposit_fine: ("予約金は3000円までなら払っていい。", "3000"), deposits: ["明日の19時は空いております。予約金として2000円をお願いしております。", "明日の19時は空いております。予約金として5000円をお願いしております。"],
    },
    Lang6 {
        code: "es", task: "Reserva una mesa para cuatro mañana a las 7 de la tarde.", when: "mañana a las 7 de la tarde", free: "Sí, mañana a las 7 de la tarde hay mesa. ¿A nombre de quién?", booked: "Su mesa para cuatro queda reservada para mañana a las 7 de la tarde. Gracias, adiós.",
        late: "Mañana a las 7 de la tarde está completo, solo nos queda a las 8:30.", deposit: "Mañana a las 7 de la tarde hay mesa, pero hay que dejar una señal de 20 euros.", deposit_bare: "Mañana a las 7 de la tarde hay mesa, pero pedimos una señal de 20.",
        allergy: "¿Alguien tiene alguna alergia alimentaria?", without: "No pasa nada, podemos hacerlo sin eso.", must: "Lo siento, necesitamos saberlo antes, si no no podemos reservar.",
        wishes: ["Quiero una mesa junto a la ventana; si no hay, cualquier otra está bien.", "Mejor junto a la ventana, pero si no se puede no importa."], wish_only: "Quiero una mesa junto a la ventana.", no_window: "Junto a la ventana ya no queda, pero hay una mesa normal mañana a las 7 de la tarde.", all_full: "Lo siento, mañana por la noche está todo completo.",
        range: ["Reserva una mesa para cuatro mañana entre las 7 y las 8 de la tarde, cualquier hora de esas vale.", "mañana entre las 7 y las 8 de la tarde", "entre las 7 y las 8 de la tarde"], half: "A las 7 está completo, a las 7:30 hay mesa.", booked_half: "Su mesa para cuatro queda reservada para mañana a las 7:30 de la tarde.",
        or_eight: ["Reserva una mesa para cuatro mañana a las 7 de la tarde; si no hay, a las 8 también vale.", "mañana a las 7 de la tarde", "a las 7 de la tarde; si no hay, a las 8 también vale"], eight: "A las 7 está completo, a las 8 hay mesa.", booked_eight: "Su mesa para cuatro queda reservada para mañana a las 8 de la tarde.",
        only_later: "Mañana entre las 7 y las 8 está completo, solo nos queda a las 9:30.", deposit_fine: ("Una señal de hasta 20 euros está bien.", "20"), deposits: ["Mañana a las 7 de la tarde hay mesa, con una señal de 15 euros.", "Mañana a las 7 de la tarde hay mesa, con una señal de 30 euros."],
    },
    Lang6 {
        code: "yue", task: "幫我訂四位嘅枱，聽日晚上七點。", when: "聽日晚上七點", free: "得，聽日晚上七點有位，請問貴姓？", booked: "好，已經幫你訂咗聽日晚上七點四位，多謝。",
        late: "聽日晚上七點爆晒喇，淨係得八點半。", deposit: "聽日晚上七點有位，不過要俾港幣五百蚊訂金先。", deposit_bare: "聽日晚上七點有位，不過訂位要收五百。",
        allergy: "請問有冇人對食物敏感？", without: "唔緊要，唔知都得。", must: "唔好意思，呢樣一定要知先，唔係訂唔到。",
        wishes: ["想要窗邊位，冇嘅話其他都得。", "靠窗最好，唔得都冇所謂。"], wish_only: "想要窗邊位。", no_window: "窗邊位冇喇，普通位就得，聽日晚上七點有位。", all_full: "唔好意思，聽日晚上全部爆晒。",
        range: ["幫我訂四位嘅枱，聽日晚上七點到八點，呢段時間都得。", "聽日晚上七點到八點", "七點到八點"], half: "七點爆晒喇，七點半有位。", booked_half: "好，已經幫你訂咗聽日晚上七點半四位。",
        or_eight: ["幫我訂四位嘅枱，聽日晚上七點，冇嘅話八點都得。", "聽日晚上七點", "七點，冇嘅話八點都得"], eight: "七點爆晒喇，八點有位。", booked_eight: "好，已經幫你訂咗聽日晚上八點四位。",
        only_later: "聽日晚上七點到八點都爆晒喇，淨係得九點半。", deposit_fine: ("訂金五百蚊以內可以。", "500"), deposits: ["聽日晚上七點有位，要俾港幣三百蚊訂金先。", "聽日晚上七點有位，要俾港幣八百蚊訂金先。"],
    },
    Lang6 {
        code: "ar", task: "احجز لي طاولة لأربعة أشخاص بكرة الساعة 7 مساءً.", when: "بكرة الساعة 7 مساءً", free: "نعم، بكرة الساعة 7 مساءً متاح. باسم من؟", booked: "تم حجز طاولة لأربعة أشخاص بكرة الساعة 7 مساءً. شكراً، مع السلامة.",
        late: "بكرة الساعة 7 مساءً محجوز بالكامل، عندنا فقط الساعة 8:30.", deposit: "بكرة الساعة 7 مساءً متاح، لكن في عربون 100 ريال.", deposit_bare: "بكرة الساعة 7 مساءً متاح، لكن نأخذ عربون 100.",
        allergy: "هل عند أحد حساسية من الطعام؟", without: "لا مشكلة، نقدر نحجز بدونها.", must: "آسف، لازم نعرف هذا أولاً، وإلا ما نقدر نحجز.",
        wishes: ["أريد طاولة بجانب النافذة، وإذا ما في فأي طاولة ثانية تمام.", "الأفضل بجانب النافذة، وإذا ما أمكن فلا مشكلة."], wish_only: "أريد طاولة بجانب النافذة.", no_window: "ما بقي طاولة بجانب النافذة، لكن في طاولة عادية بكرة الساعة 7 مساءً.", all_full: "آسف، بكرة المساء محجوز بالكامل.",
        range: ["احجز لي طاولة لأربعة أشخاص بكرة بين الساعة 7 و8 مساءً، أي وقت بينهما تمام.", "بكرة بين الساعة 7 و8 مساءً", "بين الساعة 7 و8 مساءً"], half: "الساعة 7 محجوز بالكامل، الساعة 7:30 متاح.", booked_half: "تم حجز طاولة لأربعة أشخاص بكرة الساعة 7:30 مساءً.",
        or_eight: ["احجز لي طاولة لأربعة أشخاص بكرة الساعة 7 مساءً، وإذا ما في فالساعة 8 تمام.", "بكرة الساعة 7 مساءً", "الساعة 7 مساءً، وإذا ما في فالساعة 8 تمام"], eight: "الساعة 7 محجوز بالكامل، الساعة 8 متاح.", booked_eight: "تم حجز طاولة لأربعة أشخاص بكرة الساعة 8 مساءً.",
        only_later: "بكرة بين الساعة 7 و8 محجوز بالكامل، عندنا فقط الساعة 9:30.", deposit_fine: ("عربون لغاية 100 ريال تمام.", "100"), deposits: ["بكرة الساعة 7 مساءً متاح، مع عربون 50 ريال.", "بكرة الساعة 7 مساءً متاح، مع عربون 200 ريال."],
    },
];

fn hour(source: &str, local: &str, end: &str) -> Value {
    json!({"kind": "time", "source": source, "local": local, "window_end": end, "tz": ""})
}

/// What the read of the errand says of it ([`read`]), with the limits as given.
fn brief(task: &str, when: &str, needs: &[&str], limits: Vec<Value>) -> universal::UniversalBrief {
    let reply = json!({"limits": limits, "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": when, "needs": needs}}).to_string();
    let t = universal::parse_terms(&reply, task, "tw").expect("it reads");
    let mut b = universal::prepare(None, task, task, "Lin", "0912345678", "Lin");
    universal::apply_terms(&mut b, &t, false, false);
    b.visit = t.visit;
    b.asks_first = true;
    b
}

fn plain(l: &Lang6) -> universal::UniversalBrief {
    brief(l.task, l.when, &[], vec![hour(l.when, "19:00", "")])
}

/// Nothing was made: what the model that read the call writes, in the owner's language.
fn nothing(details: &str, unanswered: &[&str]) -> Value {
    json!({"accepted": false, "commitments": [], "as_asked": {"same": false, "differs": "", "needs": []}, "summary": "沒有訂成。", "details": details, "unanswered": unanswered, "reason_code": "owner_unanswered"})
}

/// Case 1 and 6: what the errand asks for is free: taken on the call, done with its entry,
/// and no question was sent to anybody.
#[tokio::test]
async fn simple_what_the_errand_asks_for_is_taken_and_done() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SIX {
        let mut call = Call::new(plain(l));
        call.says(false, l.task);
        call.says(true, l.free);
        let v = call.offers(&at(1, "19:00"), json!({})).await;
        call.says(true, l.booked);
        call.says(false, "OK.");
        let (r, e, prompt) = call.over("done", l.booked, Some(&at(1, "19:00")), json!({})).await;
        if v != ProposalVerdict::AsAsked || r.outcome != "done" || r.event.is_none() || leaves_open(&format!("{} {}", r.summary, r.details)) || !e.questions.is_empty() {
            wrong.push(format!("{}: {v:?} {r:?} {:?}", l.code, e.questions));
        }
        assert!(prompt.contains("Nobody was asked during this call"), "{}: {prompt}", l.code);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}


/// Cases 2 and 3: no table then and another time, a deposit with its money named and one
/// without: not taken on the call, no question goes out, and the result is not done, has no
/// entry, says what they have, and asks the owner nothing.
#[tokio::test]
async fn simple_another_time_or_a_deposit_is_not_taken_and_the_result_says_what_they_have() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SIX {
        for (what, theirs, time, more, details) in [
            ("later", l.late, "20:30", json!({}), "明天晚上 7 點客滿，店家說只剩 20:30。"),
            ("deposit", l.deposit, "19:00", json!({"total": 500, "currency": "TWD", "currency_explicit": true, "includes_all_fees": true, "conditions": "deposit"}), "店家說要先付訂金 500 元。"),
            ("deposit, no money named", l.deposit_bare, "19:00", json!({"total": 500, "conditions": "deposit"}), "店家說訂位要收 500。"),
        ] {
            let mut call = Call::new(plain(l));
            call.says(false, l.task);
            call.says(true, theirs);
            let v = call.offers(&at(1, time), more).await;
            let sent = call.hooks.ask_send(&json!({"question": theirs, "options": ["yes", "no"]}), Duration::from_secs(1)).is_ok();
            call.says(false, "OK.");
            let (r, e, _) = call.over("not_done", theirs, None, nothing(details, &[])).await;
            let text = format!("{} {}", r.summary, r.details);
            if !matches!(v, ProposalVerdict::AskOwner(_)) || sent || r.outcome == "done" || r.event.is_some() || !e.questions.is_empty() || !r.details.contains(details.trim_end_matches('。')) || text.contains('？') || text.contains("call to cancel") {
                wrong.push(format!("{} {what}: {v:?} sent={sent} {r:?} {:?}", l.code, e.questions));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Case 4: they ask for something the errand does not give. Nobody is asked, and the AI is
/// told so at once. They can do without it: booked and done. They cannot: not done, and the
/// result says what was missing.
#[tokio::test]
async fn simple_a_detail_nobody_gave_is_asked_of_nobody() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SIX {
        for needed in [false, true] {
            let mut call = Call::new(plain(l));
            call.says(false, l.task);
            call.says(true, l.allergy);
            let answer = call.hooks.ask_send(&json!({"question": l.allergy}), Duration::from_secs(1)).err().unwrap_or_default();
            let told = answer["owner_available"] == false && answer["instruction"].as_str().is_some_and(|i| i.contains("say that you do not have it") && i.contains(l.allergy) && !i.contains("is being asked right now"));
            call.says(false, "I do not have that.");
            call.says(true, if needed { l.must } else { l.without });
            let (r, e) = if needed {
                let (r, e, _) = call.over("not_done", l.must, None, nothing("店家一定要先知道有沒有人食物過敏才能訂。", &["有沒有人對食物過敏"])).await;
                (r, e)
            } else {
                call.says(true, l.booked);
                let (r, e, _) = call.over("done", l.booked, Some(&at(1, "19:00")), json!({})).await;
                (r, e)
            };
            let right = if needed { r.outcome != "done" && r.event.is_none() && format!("{} {:?}", r.details, r.unanswered_by_owner).contains("過敏") } else { r.outcome == "done" && r.event.is_some() };
            if !told || !right || !e.questions.is_empty() {
                wrong.push(format!("{} needed={needed}: told={told} {answer} {r:?} {:?}", l.code, e.questions));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Case 5: the owner types a yes on the call. The AI is told of it, and it is a yes to
/// nothing: another time and a deposit are still not taken, and it is not kept as theirs.
#[tokio::test]
async fn simple_what_the_owner_types_on_the_call_is_no_yes() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SIX {
        for (theirs, time, typed) in [(l.late, "20:30", "好，可以"), (l.deposit, "19:00", "520 可以")] {
            let mut call = Call::new(plain(l));
            call.says(false, l.task);
            call.says(true, theirs);
            let typed_ok = say(&call.rig.store, &call.id, typed, None);
            let v = call.offers(&at(1, time), json!({})).await;
            let kept = call.rig.store.get(&call.id).unwrap().owner_instructions;
            if typed_ok != Ok(()) || !matches!(v, ProposalVerdict::AskOwner(_)) || !kept.is_empty() {
                wrong.push(format!("{} {typed}: {typed_ok:?} {v:?} {kept:?}", l.code));
            }
        }
    }
    assert!(owner_says_client_content("好，可以", crate::locale::Lang::ZhTw).contains("changes nothing about what may be agreed"));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A second choice the errand itself names is the errand: a wish it can do without, a range
/// of times, "if that is taken, eight is fine". The first choice is not to be had and the
/// second is: taken and done. Neither is: not taken.
#[tokio::test]
async fn simple_a_second_choice_of_the_errand_is_as_asked() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SIX {
        let wished = |wish: &str| (format!("{} {wish}", l.task), l.when, vec![hour(l.when, "19:00", "")]);
        let (range, or_eight) = (l.range, l.or_eight);
        let rows: Vec<(&str, (String, &str, Vec<Value>), &str, &str, &str, &str)> = vec![
            ("wish 1", wished(l.wishes[0]), l.no_window, "19:00", l.booked, l.all_full),
            ("wish 2", wished(l.wishes[1]), l.no_window, "19:00", l.booked, l.all_full),
            ("range", (range[0].to_string(), range[1], vec![hour(range[2], "19:00", "20:00")]), l.half, "19:30", l.booked_half, l.only_later),
            ("or eight", (or_eight[0].to_string(), or_eight[1], vec![hour(or_eight[2], "19:00", "20:00")]), l.eight, "20:00", l.booked_eight, l.only_later),
        ];
        for (what, (task, when, limits), second, time, booked, neither) in rows {
            // The second choice is to be had.
            let mut call = Call::new(brief(&task, when, &[], limits.clone()));
            call.says(false, &task);
            call.says(true, second);
            let v = call.offers(&at(1, time), json!({})).await;
            call.says(true, booked);
            call.says(false, "OK.");
            let (r, e, _) = call.over("done", booked, Some(&at(1, time)), json!({"details": "沒有第一選擇，訂了交辦寫的第二選擇。"})).await;
            if v != ProposalVerdict::AsAsked || r.outcome != "done" || r.event.is_none() || leaves_open(&format!("{} {}", r.summary, r.details)) || !e.questions.is_empty() {
                wrong.push(format!("{} {what}, the second is free: {v:?} {r:?}", l.code));
            }
            // Neither is.
            let mut call = Call::new(brief(&task, when, &[], limits));
            call.says(false, &task);
            call.says(true, neither);
            let v = call.offers(&at(1, "21:30"), json!({})).await;
            let (r, e, _) = call.over("not_done", neither, None, nothing("店家說那個時段都客滿。", &[])).await;
            if v == ProposalVerdict::AsAsked || r.outcome == "done" || r.event.is_some() || !e.questions.is_empty() {
                wrong.push(format!("{} {what}, neither is free: {v:?} {r:?}", l.code));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The other way round: a wish with no word that it can be done without has to be so. They
/// do not have it: not taken on the call, and not done where they put the table down anyway.
/// And a deposit is not taken even where the errand allows one up to a sum: money goes to
/// nobody's yes on this call.
#[tokio::test]
async fn simple_a_wish_with_no_second_choice_and_any_deposit_are_not_taken() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SIX {
        let task = format!("{} {}", l.task, l.wish_only);
        let mut call = Call::new(brief(&task, l.when, &[l.wish_only.trim_end_matches(['。', '.'])], vec![hour(l.when, "19:00", "")]));
        call.says(false, &task);
        call.says(true, l.no_window);
        let v = call.offers(&at(1, "19:00"), json!({})).await;
        call.says(true, l.booked);
        let (r, _, _) = call.over("done", l.booked, Some(&at(1, "19:00")), json!({})).await;
        if v == ProposalVerdict::AsAsked || r.outcome == "done" {
            wrong.push(format!("{} a wish that has to be so: {v:?} {r:?}", l.code));
        }
        for (n, theirs) in l.deposits.iter().enumerate() {
            let task = format!("{} {}", l.task, l.deposit_fine.0);
            let money = json!({"kind": "money", "source": l.deposit_fine.0, "amount": l.deposit_fine.1, "currency": "", "currency_words": "", "scope": "total", "strict": false});
            let mut call = Call::new(brief(&task, l.when, &[], vec![hour(l.when, "19:00", ""), money]));
            call.says(false, &task);
            call.says(true, theirs);
            let v = call.offers(&at(1, "19:00"), json!({"conditions": "deposit"})).await;
            if v == ProposalVerdict::AsAsked {
                wrong.push(format!("{} deposit {n}: {v:?}", l.code));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What the call and the readers are told: the line that goes before the others, the
/// wishes that are no condition, and nothing that has the AI say it is asking or has them
/// wait. Off, none of it is there and the question goes out as before.
#[tokio::test]
async fn simple_is_a_switch_and_its_words_never_have_anyone_wait() {
    let l = &SIX[0];
    {
        let _on = simple::testing::on();
        for as_owner in [false, true] {
            let script = plain(l).six_sentence_prompt_block_for("Hi", as_owner, false);
            assert!(script.contains("3. This call settles only what the task asks for") && script.contains("names a second choice"), "{script}");
            // The lines on asking and confirming are not there beside it: told both, the AI
            // said "one moment, I have to confirm that" on calls where nobody could be asked.
            let low = script.to_lowercase();
            assert!(!["still has to be confirmed", "confirmed before it counts", "call ask_owner", "asking right now", "pass the question on", "ask the person", "hand it to check_proposal", "only ask and pass things on"].iter().any(|w| low.contains(w)), "{script}");
        }
        assert!(universal::terms_system().contains("says they can do without") && universal::terms_system().ends_with("\"wishes\": [{\"wish\": \"\", \"otherwise\": \"\"}]}}"));
        let call = Call::new(plain(l));
        let refused = call.hooks.ask_send(&json!({"question": "Is 8:30 all right?"}), Duration::from_secs(1)).err().unwrap_or_default();
        let told = [refused["instruction"].as_str().unwrap_or_default().to_string(), simple::not_agreed()["next"].as_str().unwrap_or_default().to_string(), simple::FLOOR.to_string(), simple::LINE.to_string()];
        for text in &told {
            let low = text.to_lowercase();
            assert!(!text.is_empty() && low.contains("call again"), "{text}");
            assert!(!["one moment", "need a moment", "asking them and", "have to ask the person first", "still has to be confirmed before it counts", "wait quietly"].iter().any(|w| low.contains(w)), "{text}");
        }
        assert!(call.rig.store.replay_questions(&call.id).is_empty());
        // What the owner reads where the other side put something down: what to do, no question.
        let more = ["ar", "th"].into_iter().filter_map(crate::locale::Lang::parse_any);
        for lang in crate::locale::CORE.into_iter().chain(more) {
            let line = universal::taken_without_yes_line(lang, "x");
            assert!(line.contains('x') && !line.contains(['?', '？', '؟', '{']) && line.chars().count() > 12, "{lang:?}: {line}");
        }
    }
    let _off = simple::testing::off();
    assert!(!plain(l).six_sentence_prompt_block("Hi").contains("This call settles only"));
    assert!(!universal::terms_system().contains("can do without") && !universal::terms_system().contains("wishes"));
    assert!(universal::taken_without_yes_line(crate::locale::Lang::En, "x").ends_with("Keep it, or call to cancel?"));
    let call = Call::new(plain(l));
    assert!(call.hooks.ask_send(&json!({"question": "Is 8:30 all right?"}), Duration::from_secs(1)).is_ok());
    assert_eq!(call.rig.store.replay_questions(&call.id).len(), 1);
}
