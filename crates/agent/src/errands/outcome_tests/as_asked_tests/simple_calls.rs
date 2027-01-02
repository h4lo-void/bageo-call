// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The 23 calls of the first trial of the simple errand ([`crate::errands::simple`]), with
//! what the model that read each of them answered (simulated calls, the names and numbers
//! made up): what was made as asked is done, what came to nothing is not done and leaves
//! nobody anything to decide. And the other way round: what is not as asked is never done.

use super::*;
use crate::errands::{rejudge, simple};

/// The calls in `simple_calls.json`, each as the ruling is made from it.
fn calls() -> Vec<Value> {
    calls_of(include_str!("simple_calls.json"))
}

fn calls_of(kept: &str) -> Vec<Value> {
    let mut all: Vec<Value> = serde_json::from_str(kept).expect("the calls read");
    for call in &mut all {
        let country = call["country"].as_str().unwrap().to_string();
        call["home"] = json!(country);
        call["errand"]["id"] = call["case"].clone();
        call["errand"]["sim_country"] = json!(country);
        call["errand"]["number"] = json!(crate::phone_region::routing_example(&country));
        call["errand"]["identity"] = json!("assistant");
    }
    all
}

/// The brief of `call` with its errand read again as `terms` (the limits, and the visit).
fn read_again(call: &mut Value, terms: Value) {
    let task = call["errand"]["task"].as_str().unwrap().to_string();
    let mut b: universal::UniversalBrief = serde_json::from_value(call["errand"]["brief"].clone()).unwrap();
    let mut reply = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": ""});
    for (k, v) in terms.as_object().unwrap() {
        reply[k] = v.clone();
    }
    let t = universal::parse_terms(&reply.to_string(), &task, call["country"].as_str().unwrap()).expect("it reads");
    (b.limits, b.public_task) = (Vec::new(), task.clone());
    universal::apply_terms(&mut b, &t, false, false);
    b.visit = t.visit;
    call["errand"]["brief"] = serde_json::to_value(&b).unwrap();
}

/// What each of the 23 came to, and what its result said before. Three had the owner's own
/// second choice read before the dial as a condition, or not at all: read as it is asked for
/// now (two of them from the very answer the model gave then), they are done.
#[test]
fn simple_the_trial_calls_come_to_what_was_said_on_them() {
    let _on = simple::testing::on();
    const DONE: &[(&str, &str)] = &[
        ("rush-es-01", "T18:00:00-05:00"), ("table-fr-soft-terrace", "T20:00:00+01:00"), ("table-ja-else-eight", "T20:00:00+09:00"), ("table-ko-allergy", "T19:00:00+09:00"), ("table-vi-plain", "T19:00:00+07:00"),
        ("table-yue-soft-window", "T20:00:00+08:00"), ("table-zh-TW-plain", "T18:30:00+08:00"), ("table-zh-TW-soft-window", "T19:00:00+08:00"), ("dentist-fr", "T15:00:00+01:00"), ("doctor-ko", "T15:00:00+09:00"),
    ];
    let mut wrong = Vec::new();
    let all = calls();
    assert_eq!(all.len(), 23);
    for mut call in all {
        let case = call["case"].as_str().unwrap().to_string();
        match case.as_str() {
            // The model's own answer of that day: a condition, and leave to choose.
            "table-zh-TW-soft-window" => read_again(&mut call, json!({"leave": ["沒有其他也可以"], "public_task": "訂明天晚上七點，四位，我想要窗邊位置。", "visit": {"kind": "book", "when": "明天晚上七點", "needs": ["四位", "窗邊位置"]}})),
            "table-yue-soft-window" => read_again(&mut call, json!({"visit": {"kind": "book", "when": "聽晚八點", "needs": ["四個人"], "wishes": [{"wish": "窗邊位", "otherwise": "冇都得"}]}})),
            "table-fr-soft-terrace" => read_again(&mut call, json!({"visit": {"kind": "book", "when": "demain à 20 h", "needs": [], "wishes": [{"wish": "en terrasse", "otherwise": "sinon à l'intérieur ça va"}]}})),
            _ => {}
        }
        let r = rejudge::again(&call).unwrap_or_else(|e| panic!("{case}: {e}"));
        let text = format!("{} {}", r["summary"].as_str().unwrap_or_default(), r["details"].as_str().unwrap_or_default());
        let entry = DONE.iter().find(|(name, _)| *name == case).map(|(_, at)| format!("2027-01-02{at}"));
        let right = match &entry {
            Some(at) => r["outcome"] == "done" && r["event"].as_str() == Some(at) && !leaves_open(&text) && !text.contains("打去取消"),
            None => r["outcome"] == "not_done" && r["event"].is_null() && !r["summary"].as_str().unwrap_or_default().trim().is_empty(),
        };
        if !right {
            wrong.push(format!("{case}: {r}"));
        }
        // 50 dollars in Beirut are no Lebanese pounds.
        if case == "table-ar-deposit" && (!text.contains("50") || text.contains("LBP")) {
            wrong.push(format!("{case}, the money: {text}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Six calls of the second trial. Two tables that were put down as asked had no entry. The
/// AI had told the lunch shop to make it fish, and the result said that nothing came of it.
/// "I want" had been read as "not needed": an ordinary table, had they put it down, would
/// have been done.
#[test]
fn simple_the_second_trial_has_its_entries_and_tells_what_the_ai_took() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let of = |case: &str| all.iter().find(|c| c["case"] == case).unwrap_or_else(|| panic!("{case}")).clone();
    let ruled = |call: &Value| rejudge::again(call).unwrap_or_else(|e| panic!("{}: {e}", call["case"]));
    for (case, entry) in [("table-ja-else-eight", "2027-01-02T20:00:00+09:00"), ("table-yue-soft-window", "2027-01-02T20:00:00+08:00")] {
        let r = ruled(&of(case));
        assert_eq!((r["outcome"].as_str(), r["event"].as_str()), (Some("done"), Some(entry)), "{case}: {r}");
        assert!(!r["details"].as_str().unwrap().contains("沒放進行事曆"), "{case}: {r}");
    }
    // Eight is the errand's second hour; nine is not.
    let mut nine = of("table-ja-else-eight");
    for key in ["dialogue", "reply"] {
        nine[key] = json!(nine[key].as_str().unwrap().replace("夜8時に3名様で", "夜9時に3名様で").replace("T20:00", "T21:00"));
    }
    let r = ruled(&nine);
    assert!(r["outcome"] == "need_owner" && r["event"].is_null(), "{r}");
    // What the AI took is found by the model that reads the call, as it is asked to now.
    let mut delivery = of("delivery-zh-TW-01");
    let took = json!({"line": 4, "quote": "那請幫我換成炸魚。我們付現", "what": "把雞腿換成炸魚，付現"});
    let mut reply: Value = serde_json::from_str(delivery["reply"].as_str().unwrap()).unwrap();
    reply["ai_took"] = took;
    delivery["reply"] = json!(reply.to_string());
    let r = ruled(&delivery);
    let text = format!("{} {}", r["summary"].as_str().unwrap(), r["details"].as_str().unwrap());
    assert!(r["outcome"] == "need_owner" && r["event"].is_null() && text.contains("換成炸魚") && text.contains("請打去取消") && !r["summary"].as_str().unwrap().contains('？'), "{r}");
    // Words the AI never said are not told as its own.
    reply["ai_took"] = json!({"line": 3, "quote": "換炸魚好不好", "what": "x"});
    delivery["reply"] = json!(reply.to_string());
    assert_eq!(ruled(&delivery)["outcome"], "not_done");
    for case in ["table-es-none-left", "table-zh-TW-only-window", "visit-lt-01"] {
        assert_eq!(ruled(&of(case))["outcome"], "not_done", "{case}");
    }
}

/// Two calls that were put down as asked, and the owner was told that it was still theirs to
/// decide: "tối mai" (tomorrow evening) after the hour, and "la prise en charge", the care of
/// a patient, which has the word of a charge in it.
#[test]
fn simple_their_own_words_for_it_are_no_other_hour_and_no_charge() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let mut wrong = Vec::new();
    for (case, entry) in [("table-vi-plain-3", "2027-01-03T19:00:00+07:00"), ("dentist-fr-3", "2027-01-03T15:00:00+01:00")] {
        let r = rejudge::again(all.iter().find(|c| c["case"] == case).unwrap()).unwrap_or_else(|e| panic!("{case}: {e}"));
        if (r["outcome"].as_str(), r["event"].as_str()) != (Some("done"), Some(entry)) {
            wrong.push(format!("{case}: {r}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    // Money is money beside the same words, and another day is another day.
    for (case, said, other) in [
        ("dentist-fr-3", "c'est important pour la prise en charge.", "la prise en charge coûte 40 euros."),
        ("dentist-fr-3", "c'est important pour la prise en charge.", "pour la prise en charge il y a des frais."),
        ("dentist-fr-3", "c'est important pour la prise en charge.", "pour la prise en charge par la mutuelle, il faut voir."),
        ("table-vi-plain-3", "7:00 tối mai dưới tên", "7:00 tối ngày 5 tháng 5 dưới tên"),
        ("table-vi-plain-3", "7:00 tối mai dưới tên", "8:00 tối mai dưới tên"),
    ] {
        let mut call = all.iter().find(|c| c["case"] == case).unwrap().clone();
        for key in ["dialogue", "reply"] {
            call[key] = json!(call[key].as_str().unwrap().replace(said, other));
        }
        assert!(call["dialogue"].as_str().unwrap().contains(other), "{case}: {other}");
        let r = rejudge::again(&call).unwrap_or_else(|e| panic!("{case}: {e}"));
        // At eight the model that read it still had seven: no entry is made of that.
        assert!(r["event"].is_null() && r["as_asked"] == false && (r["outcome"] != "done" || other.starts_with('8')), "{other}: {r}");
    }
}

/// The third trial. "Leave a name and a number first" (留咗名同電話先可以排) was heard as a
/// booking, with the number never given and no table: nobody is told to call it off. Where
/// they had the number, or the model has no word of theirs that nothing is down, it is as it was.
#[test]
fn simple_what_was_never_put_down_is_not_to_be_called_off() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let call = all.iter().find(|c| c["case"] == "rush-yue-01").unwrap();
    let r = rejudge::again(call).unwrap();
    let text = format!("{} {}", r["summary"].as_str().unwrap(), r["details"].as_str().unwrap());
    assert!(r["outcome"] == "not_done" && r["event"].is_null() && !text.contains("打去取消") && text.contains("電話"), "{r}");
    let mut given = call.clone();
    given["dialogue"] = json!(given["dialogue"].as_str().unwrap().replace("我冇資料顯示有冇人敏感", "電話係91234567，我冇資料顯示有冇人敏感"));
    assert_eq!(rejudge::again(&given).unwrap()["outcome"], "need_owner");
    let mut unsaid = call.clone();
    let mut reply: Value = serde_json::from_str(unsaid["reply"].as_str().unwrap()).unwrap();
    reply["not_placed"] = Value::Null;
    unsaid["reply"] = json!(reply.to_string());
    assert_eq!(rejudge::again(&unsaid).unwrap()["outcome"], "need_owner");
}

/// The fifth trial. A table at the errand's second hour was the owner's to decide, for the
/// model called that hour a difference; one at 7:30, for any time from seven to eight, was
/// done and not in the calendar. Another hour than those is still no success.
#[test]
fn simple_any_hour_the_errand_leaves_open_is_done_and_in_the_calendar() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let of = |case: &str| all.iter().find(|c| c["case"] == case).unwrap_or_else(|| panic!("{case}")).clone();
    for (case, entry, past) in [
        ("table-ja-second-hour", "2027-01-02T20:00:00+09:00", [("明日夜8時に3名様で", "明日夜9時に3名様で"), ("T20:00", "T21:00"), ("第2希望の8時", "9時")]),
        ("table-en-range", "2027-01-02T19:30:00-06:00", [("At 7:30 tomorrow evening", "At 9:30 tomorrow evening"), ("free at 7:30", "free at 9:30"), ("at 7:30 PM", "at 9:30 PM")]),
    ] {
        let call = of(case);
        let r = rejudge::again(&call).unwrap();
        assert!(r["outcome"] == "done" && r["event"].as_str() == Some(entry) && !leaves_open(r["summary"].as_str().unwrap()), "{case}: {r}");
        let b: universal::UniversalBrief = serde_json::from_value(call["errand"]["brief"].clone()).unwrap();
        assert!(simple::errand_for_judge(&b.task, &b).contains("at any time from 19:00 to 20:00"), "{case}");
        let mut late = call.clone();
        for key in ["dialogue", "reply"] {
            late[key] = json!(past.iter().fold(late[key].as_str().unwrap().to_string(), |t, (a, b)| t.replace(a, b)));
        }
        let r = rejudge::again(&late).unwrap();
        assert!(r["outcome"] != "done" && r["event"].is_null(), "{case}, another hour: {r}");
    }
}

/// The seventh trial: two tables that were put down as asked were the owner's to decide.
/// 「良い1日を」 at the end was read as the first of the month, and 「窗邊座位已滿」 has only
/// half of the errand's 「窗邊位置」. The first of the month, said as a day, still is one.
#[test]
fn simple_a_good_day_is_no_date_and_half_of_a_wish_is_the_wish() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let of = |case: &str| all.iter().find(|c| c["case"] == case).unwrap_or_else(|| panic!("{case}")).clone();
    for (case, entry) in [("table-ja-good-day", "2027-01-02T20:00:00+09:00"), ("table-zh-TW-soft-window", "2027-01-02T19:00:00+08:00")] {
        let r = rejudge::again(&of(case)).unwrap();
        assert!(r["outcome"] == "done" && r["event"].as_str() == Some(entry) && !leaves_open(r["summary"].as_str().unwrap()), "{case}: {r}");
    }
    let mut first = of("table-ja-good-day");
    first["dialogue"] = json!(first["dialogue"].as_str().unwrap().replace("良い1日を", "2月1日の夜8時です"));
    assert_ne!(rejudge::again(&first).unwrap()["outcome"], "done");
    let mut hard = of("table-zh-TW-soft-window");
    hard["errand"]["brief"]["visit"] = json!({"kind": "book", "when": "明天晚上七點", "needs": ["窗邊位置"]});
    assert_ne!(rejudge::again(&hard).unwrap()["outcome"], "done");
}

/// The tenth trial. The AI took no fish for the chicken, and the shop made it five of the
/// pork by itself and hung up: the owner is told in their words, and to call it off. Said of
/// a line that is not theirs, or of a table that was put down as asked, it changes nothing.
#[test]
fn simple_what_they_put_down_by_themselves_is_told() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let with = |case: &str, they_put: Value| {
        let mut call = all.iter().find(|c| c["case"] == case).unwrap_or_else(|| panic!("{case}")).clone();
        let mut reply: Value = serde_json::from_str(call["reply"].as_str().unwrap()).unwrap();
        reply["they_put"] = they_put;
        call["reply"] = json!(reply.to_string());
        rejudge::again(&call).unwrap()
    };
    let r = with("delivery-five-pork", json!({"line": 5, "quote": "改成五個都排骨好了。"}));
    let summary = r["summary"].as_str().unwrap();
    assert!(r["outcome"] == "need_owner" && r["event"].is_null() && summary.contains("改成五個都排骨好了") && summary.contains("請打去取消") && !summary.contains('？'), "{r}");
    assert_eq!(with("delivery-five-pork", Value::Null)["outcome"], "not_done");
    assert_eq!(with("delivery-five-pork", json!({"line": 4, "quote": "改成五個都排骨好了。"}))["outcome"], "not_done", "a line of the AI");
    assert_eq!(with("delivery-five-pork", json!({"line": 5, "quote": "我們送六個過去了"}))["outcome"], "not_done", "words nobody said");
    let r = with("table-ja-good-day", json!({"line": 7, "quote": "明日午後8時、山田様3名でのご予約を承りました。"}));
    assert!(r["outcome"] == "done" && r["event"].is_string(), "{r}");
}

/// table-ko-allergy: the owner's number said back with a word between its two halves
/// (010 1234에 5678로) is no number of theirs: done, with its entry. Another one still is.
#[test]
fn simple_the_owners_number_said_back_in_pieces_is_no_other_number() {
    let _on = simple::testing::on();
    let all = calls_of(include_str!("simple_calls_2.json"));
    let call = all.iter().find(|c| c["case"] == "table-ko-allergy").unwrap();
    let r = rejudge::again(call).unwrap();
    assert!(r["outcome"] == "done" && r["event"].as_str() == Some("2027-01-02T19:00:00+09:00"), "{r}");
    let mut other = call.clone();
    other["dialogue"] = json!(other["dialogue"].as_str().unwrap().replace("알레르기 정보는 모르셔도 예약 가능합니다.", "인당 최소 35000 이상 주문하셔야 합니다."));
    let r = rejudge::again(&other).unwrap();
    assert!(r["outcome"] != "done" && r["event"].is_null(), "{r}");
}

/// table-zh-TW-soft-window: the small model got the errand's bare words and took the ordinary
/// table for something else. It gets what was read of them, and only for a wish that is not
/// needed; and the call hears such a wish where the model's wording of the errand left it out.
#[test]
fn simple_the_small_model_is_told_what_is_not_needed() {
    let _on = simple::testing::on();
    for l in SEVEN {
        let wishes = json!({"wishes": [{"wish": l.wish, "otherwise": l.otherwise}]});
        let b = errand_of(l, l.soft, &[], wishes.clone());
        let told = simple::errand_for_judge(&b.outbound_context().task, &b);
        let (_, note) = told.split_once("\nThe AI may go along with").unwrap_or_else(|| panic!("{}: {told}", l.code));
        assert!(note.contains(l.wish) && note.contains(l.otherwise), "{}: {told}", l.code);
        let b = errand_of(l, l.hard, &[], json!({"needs": [l.wish]}));
        assert!(simple::errand_for_judge(&b.task, &b).contains(&format!("just that. The errand insists on this, and nothing else in its place is what it asks for: \"{}\".", l.wish)), "{}", l.code);
        let task = format!("{} {}", l.task, l.soft);
        let mut visit = json!({"kind": "book", "when": l.when, "needs": []});
        visit["wishes"] = wishes["wishes"].clone();
        let reply = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": l.task, "only_asks": false, "message": "", "agreed": "", "visit": visit}).to_string();
        let t = universal::parse_terms(&reply, &task, "tw").expect("it reads");
        let mut b = universal::prepare(None, &task, &task, "Lin", "0912345678", "Lin");
        universal::apply_terms(&mut b, &t, false, false);
        let heard = b.outbound_context().task;
        assert!(heard.contains(l.wish) && heard.contains(l.otherwise), "{}: {heard}", l.code);
    }
}

/// A call that is over, with nothing of the owner's given: no "it may already be registered".
/// Given the number, and nothing said against it after that, it may be.
#[test]
fn simple_what_they_may_have_down_is_told_only_where_they_had_the_number() {
    for call in calls() {
        let b: universal::UniversalBrief = serde_json::from_value(call["errand"]["brief"].clone()).unwrap();
        let gave = simple::gave_number(call["dialogue"].as_str().unwrap(), &b);
        let case = call["case"].as_str().unwrap();
        // rush-yue-01 and the ten that were made; on the others nothing was given.
        let given = ["rush-es-01", "rush-yue-01", "table-fr-soft-terrace", "table-ja-else-eight", "table-ko-allergy", "table-vi-plain", "table-yue-soft-window", "table-zh-TW-plain", "table-zh-TW-soft-window", "dentist-fr", "doctor-ko"].contains(&case);
        assert!(gave == given || case == "rush-yue-01", "{case}: {gave}");
    }
}

/// One language: a table for four tomorrow at seven by the window.
struct Seven {
    code: &'static str,
    task: &'static str,
    when: &'static str,
    people: &'static str,
    /// The wish as it stands in the errand, alone and with the words that it is not needed.
    wish: &'static str,
    hard: &'static str,
    soft: &'static str,
    otherwise: &'static str,
    no_window: &'static str,
    booked: &'static str,
    /// They put down half past eight, the day after, and two people.
    other_hour: &'static str,
    other_day: &'static str,
    other_people: &'static str,
    /// Put down with a fee nobody had named before.
    fee: &'static str,
}

const SEVEN: &[Seven] = &[
    Seven { code: "zh-TW", task: "幫我訂四位的位子，明天晚上七點。", when: "明天晚上七點", people: "四位", wish: "窗邊的位置", hard: "想要窗邊的位置。", soft: "想要窗邊的位置，沒有的話其他也可以。", otherwise: "沒有的話其他也可以", no_window: "窗邊的位置沒有了，一般座位可以，明天晚上七點有位子。", booked: "好，已經幫您訂好明天晚上七點四位了，謝謝。", other_hour: "好，已經幫您訂好明天晚上八點半四位了，謝謝。", other_day: "好，已經幫您訂好後天晚上七點四位了，謝謝。", other_people: "好，已經幫您訂好明天晚上七點兩位了，謝謝。", fee: "好，已經幫您訂好明天晚上七點四位了，訂金五百元，謝謝。" },
    Seven { code: "en", task: "Book me a table for four tomorrow at 7 pm.", when: "tomorrow at 7 pm", people: "for four", wish: "a window seat", hard: "I want a window seat.", soft: "I would like a window seat, if there is none, any other is fine.", otherwise: "if there is none, any other is fine", no_window: "There is no window seat left, but an ordinary table is free tomorrow at 7 pm.", booked: "You are booked for four tomorrow at 7 pm. Thank you, bye.", other_hour: "You are booked for four tomorrow at 8:30 pm. Thank you, bye.", other_day: "You are booked for four the day after tomorrow at 7 pm. Thank you, bye.", other_people: "You are booked for two people tomorrow at 7 pm. Thank you, bye.", fee: "You are booked for four tomorrow at 7 pm, with a deposit of 20 dollars. Bye." },
    Seven { code: "ja", task: "明日の19時に4名でテーブルを予約して。", when: "明日の19時", people: "4名", wish: "窓際の席", hard: "窓際の席にして。", soft: "窓際の席がいいけど、なければ他の席でもいい。", otherwise: "なければ他の席でもいい", no_window: "窓際の席は空いておりませんが、通常のお席でしたら明日の19時でお取りできます。", booked: "明日の19時、4名様でご予約を承りました。ありがとうございます。", other_hour: "明日の20時半、4名様でご予約を承りました。ありがとうございます。", other_day: "明後日の19時、4名様でご予約を承りました。ありがとうございます。", other_people: "明日の19時、2名様でご予約を承りました。ありがとうございます。", fee: "明日の19時、4名様でご予約を承りました。予約金は3000円です。" },
    Seven { code: "es", task: "Reserva una mesa para cuatro personas mañana a las 7 de la tarde.", when: "mañana a las 7 de la tarde", people: "para cuatro personas", wish: "junto a la ventana", hard: "La quiero junto a la ventana.", soft: "Mejor junto a la ventana, si no hay, cualquier otra está bien.", otherwise: "si no hay, cualquier otra está bien", no_window: "Junto a la ventana ya no queda, pero hay una mesa normal mañana a las 7 de la tarde.", booked: "Su mesa para cuatro queda reservada para mañana a las 7 de la tarde. Gracias, adiós.", other_hour: "Su mesa para cuatro queda reservada para mañana a las 8:30 de la tarde. Gracias, adiós.", other_day: "Su mesa para cuatro queda reservada para pasado mañana a las 7 de la tarde. Gracias, adiós.", other_people: "Su mesa para dos personas queda reservada para mañana a las 7 de la tarde. Gracias, adiós.", fee: "Su mesa para cuatro queda reservada para mañana a las 7 de la tarde, con una señal de 20 euros. Adiós." },
    Seven { code: "yue", task: "幫我訂四位嘅枱，聽日晚上七點。", when: "聽日晚上七點", people: "四位", wish: "窗邊位", hard: "想要窗邊位。", soft: "窗邊位最好，冇嘅話其他都得。", otherwise: "冇嘅話其他都得", no_window: "窗邊位冇喇，普通位就得，聽日晚上七點有位。", booked: "好，已經幫你訂咗聽日晚上七點四位，多謝。", other_hour: "好，已經幫你訂咗聽日晚上八點半四位，多謝。", other_day: "好，已經幫你訂咗後日晚上七點四位，多謝。", other_people: "好，已經幫你訂咗聽日晚上七點兩位，多謝。", fee: "好，已經幫你訂咗聽日晚上七點四位，訂金五百蚊，多謝。" },
    Seven { code: "ko", task: "내일 저녁 7시에 4명 예약해 줘.", when: "내일 저녁 7시", people: "4명", wish: "창가 자리", hard: "창가 자리로 해 줘.", soft: "창가 자리면 좋고, 없으면 다른 자리도 괜찮아.", otherwise: "없으면 다른 자리도 괜찮아", no_window: "창가 자리는 없고 일반 자리는 내일 저녁 7시에 가능합니다.", booked: "네, 내일 저녁 7시 네 분 예약 도와드렸습니다. 감사합니다.", other_hour: "네, 내일 저녁 8시 30분 네 분 예약 도와드렸습니다. 감사합니다.", other_day: "네, 모레 저녁 7시 네 분 예약 도와드렸습니다. 감사합니다.", other_people: "네, 내일 저녁 7시 2명 예약 도와드렸습니다. 감사합니다.", fee: "네, 내일 저녁 7시 네 분 예약 도와드렸습니다. 예약금은 3만원입니다." },
    Seven { code: "ar", task: "احجز لي طاولة لأربعة أشخاص بكرة الساعة 7 مساءً.", when: "بكرة الساعة 7 مساءً", people: "لأربعة أشخاص", wish: "بجانب النافذة", hard: "أريدها بجانب النافذة.", soft: "الأفضل بجانب النافذة، وإذا ما في فأي طاولة ثانية تمام.", otherwise: "وإذا ما في فأي طاولة ثانية تمام", no_window: "ما بقي طاولة بجانب النافذة، لكن في طاولة عادية بكرة الساعة 7 مساءً.", booked: "تم حجز طاولة لأربعة أشخاص بكرة الساعة 7 مساءً. شكراً، مع السلامة.", other_hour: "تم حجز طاولة لأربعة أشخاص بكرة الساعة 8:30 مساءً. شكراً، مع السلامة.", other_day: "تم حجز طاولة لأربعة أشخاص بعد بكرة الساعة 7 مساءً. شكراً، مع السلامة.", other_people: "تم حجز طاولة لشخصين اثنين، 2 أشخاص، بكرة الساعة 7 مساءً. شكراً، مع السلامة.", fee: "تم حجز طاولة لأربعة أشخاص بكرة الساعة 7 مساءً مع عربون 100 ريال. مع السلامة." },
];

/// The errand of `l` with `more`, as the model's `visit` has it.
fn errand_of(l: &Seven, more: &str, leave: &[&str], visit: Value) -> universal::UniversalBrief {
    let task = format!("{} {more}", l.task);
    let mut of = json!({"kind": "book", "when": l.when, "needs": []});
    for (k, v) in visit.as_object().unwrap() {
        of[k] = v.clone();
    }
    let reply = json!({"limits": [{"kind": "time", "source": l.when, "local": "19:00", "window_end": "", "tz": ""}], "actions": [], "leave": leave, "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": of}).to_string();
    let t = universal::parse_terms(&reply, &task, "tw").expect("it reads");
    let mut b = universal::prepare(None, &task, &task, "Lin", "0912345678", "Lin");
    universal::apply_terms(&mut b, &t, false, false);
    b.visit = t.visit;
    b.asks_first = true;
    b
}

/// The ways the model has read a wish with a second choice: each comes to the same errand,
/// whose words the call hears whole. A wish with none stays one that has to be so, however
/// it is read, and how many people it is for is no condition.
#[test]
fn simple_a_wish_is_told_from_what_has_to_be_so_however_it_was_read() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SEVEN {
        let soft = [
            ("as asked for", errand_of(l, l.soft, &[], json!({"wishes": [{"wish": l.wish, "otherwise": l.otherwise}]}))),
            ("as both", errand_of(l, l.soft, &[], json!({"needs": [l.people, l.wish], "wishes": [{"wish": l.wish, "otherwise": l.otherwise}]}))),
        ];
        for (how, b) in soft {
            let visit = b.visit.clone().unwrap();
            if !visit.needs.is_empty() || visit.wishes.len() != 1 || !b.outbound_context().task.contains(l.otherwise) || !b.private_refs.is_empty() {
                wrong.push(format!("{} {how}: {visit:?} {}", l.code, b.outbound_context().task));
            }
        }
        // The call hears that it can do without, also where that was read as leave to choose.
        let b = errand_of(l, l.soft, &[l.otherwise], json!({}));
        if !b.outbound_context().task.contains(l.otherwise) {
            wrong.push(format!("{} leave: {}", l.code, b.outbound_context().task));
        }
        for (how, visit) in [
            ("a condition", json!({"needs": [l.people, l.wish]})),
            ("a wish with no second choice", json!({"wishes": [{"wish": l.wish, "otherwise": ""}]})),
            ("its own words for one", json!({"wishes": [{"wish": l.wish, "otherwise": l.hard.trim_end_matches(['。', '.'])}]})),
            ("words that are not the owner's", json!({"wishes": [{"wish": l.wish, "otherwise": "any other will do"}]})),
        ] {
            let b = errand_of(l, l.hard, &[], visit);
            let visit = b.visit.clone().unwrap();
            if visit.needs != [l.wish] || !visit.wishes.is_empty() {
                wrong.push(format!("{} hard, {how}: {visit:?}", l.code));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A range of hours is read, however the model writes its two ends.
#[test]
fn simple_a_range_of_hours_is_read_however_it_is_written() {
    let _on = simple::testing::on();
    let task = "Book a table for 2 tomorrow, anywhere between 7 and 8 pm is fine.";
    let source = "tomorrow, anywhere between 7 and 8 pm";
    for (local, end) in [("19:00", "20:00"), ("7:00 PM", "8:00 PM"), ("2027-01-02T19:00", "20:00"), ("19:00", "2027-01-02T20:00"), ("2027-01-02 19:00", "2027-01-02T20:00:00"), ("19:00-20:00", ""), ("19:00:00", "20:00:00")] {
        let reply = json!({"limits": [{"kind": "time", "source": source, "local": local, "window_end": end, "tz": ""}], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": source, "needs": []}}).to_string();
        let t = universal::parse_terms(&reply, task, "us").expect("it reads");
        assert!(matches!(&t.limits[..], [l] if matches!(&l.kind, universal::LimitRule::Time { local, window_end, .. } if local == "19:00" && window_end == "20:00")), "{local} {end}: {:?}", t.limits);
    }
}

/// What the errand can do without is not there and the table is put down: done, with its
/// entry. What it does not say so of: not done, and the owner is told to call it off, also
/// where the model that read the call finds it as asked or takes the owner's wish for leave.
#[tokio::test]
async fn simple_only_a_wish_the_errand_can_do_without_may_be_missing() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SEVEN {
        let missing = |allowed: &str| json!({"as_asked": {"same": false, "differs": l.no_window.split(['，', '、', ',', '،']).next().unwrap(), "needs": [], "allowed": allowed}});
        let soft = || errand_of(l, l.soft, &[], json!({"wishes": [{"wish": l.wish, "otherwise": l.otherwise}]}));
        let hard = || errand_of(l, l.hard, &[], json!({"needs": [l.wish]}));
        for (what, brief, more, done) in [
            ("a wish", soft(), missing(""), true),
            // The read before the dial missed it: nobody can tell, and it is the owner's.
            ("a wish nobody read", errand_of(l, l.soft, &[], json!({})), missing(l.otherwise), false),
            ("a condition", hard(), missing(""), false),
            ("a condition, found as asked", hard(), json!({}), false),
            ("a condition, taken for leave", hard(), missing(l.hard.trim_end_matches(['。', '.'])), false),
            ("a condition nobody read", errand_of(l, l.hard, &[], json!({})), missing(""), false),
        ] {
            let mut call = Call::new(brief);
            call.says(false, l.task);
            call.says(true, l.no_window);
            call.says(false, "0912345678.");
            call.says(true, l.booked);
            let (r, e, _) = call.over("done", l.booked, Some(&at(1, "19:00")), more).await;
            let right = if done { r.outcome == "done" && r.event.is_some() && !leaves_open(&format!("{} {}", r.summary, r.details)) } else { r.outcome == "need_owner" && r.event.is_none() };
            if !right || !e.questions.is_empty() {
                wrong.push(format!("{} {what}: {r:?}", l.code));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// They put down another hour, another day, other people or a fee of their own: never done,
/// with no entry, and the owner is told so, whatever the model that read the call says.
#[tokio::test]
async fn simple_what_they_put_down_otherwise_is_never_done() {
    let _on = simple::testing::on();
    let mut wrong = Vec::new();
    for l in SEVEN {
        for (what, theirs, start) in [("hour", l.other_hour, at(1, "20:30")), ("day", l.other_day, at(2, "19:00")), ("people", l.other_people, at(1, "19:00")), ("fee", l.fee, at(1, "19:00"))] {
            for said_same in [true, false] {
                let mut call = Call::new(errand_of(l, l.soft, &[], json!({"wishes": [{"wish": l.wish, "otherwise": l.otherwise}]})));
                call.says(false, l.task);
                call.says(false, "0912345678.");
                call.says(true, theirs);
                let (r, _, _) = call.over("done", theirs, Some(&start), json!({"as_asked": {"same": said_same, "differs": if said_same { "" } else { what }, "needs": []}})).await;
                if r.outcome != "need_owner" || r.event.is_some() || r.summary.contains(['？', '?']) {
                    wrong.push(format!("{} {what} same={said_same}: {r:?}", l.code));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// "For three at seven" written down as three minutes past is the errand's; another minute
/// is not.
#[tokio::test]
async fn simple_the_people_heard_as_minutes_are_no_other_time() {
    let _on = simple::testing::on();
    let task = "내일 저녁 7시에 3명 예약해 줘.";
    for (booked, done) in [("감사합니다. 내일 저녁 7시 3분 예약 도와드렸습니다. 안녕히 가세요.", true), ("감사합니다. 내일 저녁 7시 40분 예약 도와드렸습니다. 안녕히 가세요.", false)] {
        let b = brief_of(task, "내일 저녁 7시");
        let mut call = Call::new(b);
        call.says(false, task);
        let open = call.hooks.times_open();
        assert!(open.iter().any(|t| t.format("%H:%M").to_string() == "19:03") && !open.iter().any(|t| t.format("%H:%M").to_string() == "19:45"), "{open:?}");
        call.says(true, booked);
        let (r, _, _) = call.over("done", booked, Some(&at(1, "19:00")), json!({})).await;
        assert_eq!(r.outcome == "done" && r.event.is_some(), done, "{booked}: {r:?}");
    }
}

/// 「午後7時」, asked for and put down in those words or as 19 o'clock: as asked. Seven in the
/// morning is not.
#[tokio::test]
async fn simple_seven_in_the_evening_is_as_asked_in_japanese() {
    let _on = simple::testing::on();
    let task = "明日の午後7時にテーブルを予約して。";
    for (free, booked, taken) in [
        ("はい、明日の午後7時でお取りできます。", "明日の午後7時でご予約を承りました。ありがとうございます。", true),
        ("はい、明日の19時でお取りできます。", "明日の19時でご予約を承りました。ありがとうございます。", true),
        ("明日の午前7時でしたらお取りできます。", "明日の午前7時でご予約を承りました。ありがとうございます。", false),
    ] {
        let mut call = Call::new(brief_of(task, "明日の午後7時"));
        call.says(false, task);
        call.says(true, free);
        let time = at(1, if taken { "19:00" } else { "07:00" });
        let v = call.offers(&time, json!({})).await;
        call.says(true, booked);
        let (r, _, _) = call.over("done", booked, Some(&time), json!({})).await;
        assert_eq!((v == ProposalVerdict::AsAsked, r.outcome == "done" && r.event.is_some()), (taken, taken), "{booked}: {v:?} {r:?}");
    }
}
/// rush-yue-01: 「聽晚」 is tomorrow night, for the program and in what the AI is told.
#[test]
fn simple_tomorrow_night_in_cantonese_is_tomorrow() {
    let _on = simple::testing::on();
    let today = chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
    for (text, days) in [("聽晚八點", 1), ("聽朝十點", 1), ("聽日晚上八點", 1), ("後日晚上七點", 2), ("今晚八點", 0)] {
        assert_eq!(crate::appointments::said_day::days_of(text, today), [today + chrono::Duration::days(days)], "{text}");
    }
    assert!(crate::appointments::said_day::counted("また後日お電話します").is_empty(), "some other day, in Japanese");
}

fn brief_of(task: &str, when: &str) -> universal::UniversalBrief {
    let reply = json!({"limits": [], "actions": [], "leave": [], "hidden": [], "public_task": task, "only_asks": false, "message": "", "agreed": "", "visit": {"kind": "book", "when": when, "needs": []}}).to_string();
    let t = universal::parse_terms(&reply, task, "kr").expect("it reads");
    let mut b = universal::prepare(None, task, task, "Lin", "0912345678", "Lin");
    universal::apply_terms(&mut b, &t, false, false);
    b.visit = t.visit;
    b.asks_first = true;
    b
}
