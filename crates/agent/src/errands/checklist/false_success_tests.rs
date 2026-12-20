// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! False confirmations found in review of the evidence rules, and more of the
//! same kind. Every line here is made up. Each case must leave the items it
//! watches unconfirmed; a few cases that must confirm sit at the end.

use super::*;
use crate::errands::checklist::{spec, Share, SpecId};
use serde_json::json;

fn lang(code: &str) -> Lang {
    Lang::parse_any(code).unwrap_or_else(|| panic!("{code}"))
}

fn val(text: &str, norm: Value) -> Val {
    Val { text: text.into(), norm }
}

/// restaurant.book: 16 Dec 19:00 for two, asked on the 15th.
fn book() -> Checklist {
    book_at(json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"}))
}

fn book_at(time: Value) -> Checklist {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
    c.owner_frozen_at = "2026-12-15T09:00:00+08:00".into();
    c.item_mut("time").unwrap().set_owner(val("19:00", time), "task");
    c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
    c
}

/// §14.0: a bare 7 o'clock the owner gave, kept as both readings.
fn book_bare_seven() -> Checklist {
    book_at(json!({"h": 7, "m": 0, "ambiguous_ampm": true, "candidates": ["07:00", "19:00"]}))
}

fn cancel() -> Checklist {
    let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "cancel" }).expect("restaurant.cancel"));
    c.item_mut("reference_no").unwrap().set_owner(val("AB123", json!("AB123")), "task");
    c
}

fn hold() -> Checklist {
    let spec_item = |id: &str, role: Role, ty: ValueType| ItemState { id: id.into(), role, share: Share::Normal, ty, ..ItemState::default() };
    let mut cake = spec_item("spec", Role::Request, ValueType::Text);
    cake.set_owner(val("草莓蛋糕", json!("草莓蛋糕")), "task");
    let mut c = Checklist { attempt: 1, items: vec![cake, spec_item("held", Role::Get, ValueType::Bool)], ..Checklist::default() };
    c.done.accept = vec![vec!["spec".into()]];
    c
}

fn info() -> Checklist {
    let get = |id: &str| ItemState { id: id.into(), role: Role::Get, share: Share::Normal, ty: ValueType::Text, ..ItemState::default() };
    Checklist { attempt: 1, items: vec![get("hours"), get("answer_1")], ..Checklist::default() }
}

/// `a:` the AI, `t:` them, `m:` a menu or recording.
fn lines(script: &[&'static str]) -> Vec<Line<'static>> {
    script
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (who, text) = match s.split_at(2) {
                ("a:", t) => (Side::Ai, t),
                ("t:", t) => (Side::Them, t),
                ("m:", t) => (Side::Menu, t),
                _ => panic!("{s}"),
            };
            Line { seq: i as u64 + 1, who, text }
        })
        .collect()
}

struct Case {
    name: &'static str,
    lang: &'static str,
    c: Checklist,
    script: &'static [&'static str],
    notes: Vec<Value>,
    watch: &'static [&'static str],
}

fn case(name: &'static str, lang: &'static str, c: Checklist, script: &'static [&'static str], watch: &'static [&'static str]) -> Case {
    Case { name, lang, c, script, notes: Vec::new(), watch }
}

const BOOKED: &[&str] = &["accepted", "time", "party"];

fn cases() -> Vec<Case> {
    let mut v = vec![
        // 1. The plan's values: day, part of the day, minutes, choices.
        case("zh morning seven for an evening seven", "zh-TW", book(), &["a:明天早上七點兩位", "t:好，沒問題"], BOOKED),
        case("zh morning seven, next step asked", "zh-TW", book(), &["a:明天早上七點兩位，麻煩幫我訂", "t:好，沒問題，請問貴姓"], BOOKED),
        case("zh wrong relative day", "zh-TW", book(), &["a:後天晚上七點兩位", "t:好，沒問題，請問貴姓"], BOOKED),
        case("zh wrong written day", "zh-TW", book(), &["a:12月17日晚上七點兩位", "t:好，沒問題"], BOOKED),
        case("zh 19:02", "zh-TW", book(), &["a:明天晚上19:02兩位", "t:好，沒問題"], BOOKED),
        case("zh both sevens, they take the morning", "zh-TW", book(), &["a:明天早上七點或晚上七點兩位都可以", "t:早上七點可以，請問貴姓"], BOOKED),
        case("zh only eight said", "zh-TW", book(), &["a:明天晚上八點兩位", "t:好，沒問題"], BOOKED),
        case("zh-CN morning seven", "zh-CN", book(), &["a:明天早上七点两位", "t:好的，没问题，请问贵姓"], BOOKED),
        case("en 7:02 pm", "en", book(), &["a:Two people tomorrow at 7:02 pm, please.", "t:No problem, you're all set."], BOOKED),
        case("en both sevens, they take the morning", "en", book(), &["a:A table for two tomorrow at 7 am or 7 pm, please.", "t:7 am works, you're all set."], BOOKED),
        case("en three people", "en", book(), &["a:A table for three at 7 pm tomorrow, please.", "t:You're all set."], BOOKED),
        case("ja morning", "ja", book(), &["a:明日の朝7時に2名で予約をお願いします", "t:かしこまりました。ご予約を承りました。"], BOOKED),
        case("ko morning", "ko", book(), &["a:내일 오전 7시에 두 명 예약 부탁드립니다", "t:네, 예약해 드렸습니다"], BOOKED),
        case("es morning", "es", book(), &["a:Una mesa para dos mañana a las 7 de la mañana", "t:Por supuesto, queda confirmada."], BOOKED),
        case("fr morning", "fr", book(), &["a:Une table pour deux demain à 7 heures du matin", "t:Pas de problème, votre table est réservée."], BOOKED),
        case("pt morning", "pt", book(), &["a:Uma mesa para duas pessoas amanhã às 7 da manhã", "t:Com certeza, está reservado."], BOOKED),
        case(
            "de halb acht is not eight",
            "de",
            book_at(json!({"local": "2026-12-16T20:00", "tz": "Europe/Berlin"})),
            &["a:Morgen um halb acht abends für zwei Personen, bitte", "t:Kein Problem, der Tisch ist reserviert."],
            BOOKED,
        ),
        // 2. A maybe, a waitlist, full words, a yes taken back.
        case("zh maybe", "zh-TW", book(), &["a:明天晚上七點兩位", "t:應該可以"], BOOKED),
        case("zh yes but waitlist", "zh-TW", book(), &["a:明天晚上七點兩位", "t:可以，不過要等候位"], BOOKED),
        case("zh yes then full that day", "zh-TW", book(), &["a:明天晚上七點兩位", "t:可以喔…啊抱歉那天客滿"], BOOKED),
        case("zh full that day, a turn later", "zh-TW", book(), &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:啊抱歉那天客滿"], BOOKED),
        case("zh corrected to the morning", "zh-TW", book(), &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:更正一下，是早上七點"], BOOKED),
        case("zh-CN maybe", "zh-CN", book(), &["a:明天晚上七点两位", "t:应该可以吧，请问贵姓"], BOOKED),
        case("en probably", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:Probably, yes, that works."], BOOKED),
        case("en if", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:No problem if you can come by 6:45."], BOOKED),
        case("en but a card", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:No problem, but we need a card to hold it."], BOOKED),
        case("zh but a deposit", "zh-TW", book(), &["a:明天晚上七點兩位", "t:沒問題，不過要先付訂金"], BOOKED),
        case("de maybe", "de", book(), &["a:Einen Tisch für zwei Personen morgen um 19 Uhr, bitte", "t:Vielleicht, das geht."], BOOKED),
        case("ja maybe", "ja", book(), &["a:明日の19時に2名で予約をお願いします", "t:たぶん大丈夫です。お名前をお願いします。"], BOOKED),
        case("ko maybe", "ko", book(), &["a:내일 저녁 7시에 두 명 예약 부탁드립니다", "t:아마 가능합니다"], BOOKED),
        case("es I think", "es", book(), &["a:Una mesa para dos mañana a las 7 de la tarde", "t:Creo que sí, por supuesto."], BOOKED),
        case("fr maybe", "fr", book(), &["a:Une table pour deux demain à 19 heures", "t:Peut-être, c'est possible."], BOOKED),
        case("pt I think", "pt", book(), &["a:Uma mesa para duas pessoas amanhã às 19 horas", "t:Acho que sim, sem problema."], BOOKED),
        case("ru probably", "ru", book(), &["a:Столик на 2 человека завтра на 19:00", "t:Наверное, забронировали вам столик"], BOOKED),
        // 3. Questions without punctuation, words that need the next step, ifs.
        case("en is it possible", "en", book(), &["a:Two people at 7 pm tomorrow, please.", "t:Is it possible that works for you"], BOOKED),
        case("es podemos", "es", book(), &["a:Una mesa para dos mañana a las 7 de la tarde", "t:Podemos dejarla para dos a las siete"], BOOKED),
        case("ar sure alone", "ar", book(), &["a:طاولة لـ ٢ أشخاص غدا الساعة ٧ مساءً", "t:أكيد"], BOOKED),
        case("ar possible alone", "ar", book(), &["a:طاولة لـ ٢ أشخاص غدا الساعة ٧ مساءً", "t:ممكن"], BOOKED),
        case("th yes alone", "th", book(), &["a:ขอจองโต๊ะ 2 ที่ พรุ่งนี้ 19:00 น. ค่ะ", "t:ได้ค่ะ"], BOOKED),
        case("id yes if a table is free", "id", book(), &["a:Saya mau pesan meja untuk 2 orang besok jam 19.00", "t:Bisa kalau ada meja kosong"], BOOKED),
        case("id yes alone", "id", book(), &["a:Saya mau pesan meja untuk 2 orang besok jam 19.00", "t:Bisa"], BOOKED),
        case("ru of course alone", "ru", book(), &["a:Столик на 2 человека завтра на 19:00", "t:Конечно"], BOOKED),
        case("hi will be done", "hi", book(), &["a:कल शाम 7 बजे 2 लोगों के लिए टेबल बुक करना है", "t:हो जाएगा"], BOOKED),
        case("vi yes alone", "vi", book(), &["a:Cho tôi đặt bàn 2 người lúc 19 giờ tối ngày mai", "t:Dạ được"], BOOKED),
        // 4. The act and the booking named.
        case("cancel answered with a booking", "zh-TW", cancel(), &["a:請取消 AB123", "t:AB123 位子訂好了"], &["cancel_ok"]),
        case("cancel answered with a yes", "en", cancel(), &["a:Please cancel booking AB123", "t:Sure, AB123, you're all set."], &["cancel_ok"]),
        case("cancel of another booking", "zh-TW", cancel(), &["a:請取消 AB123", "t:好的，AB124 幫您取消了"], &["cancel_ok"]),
        case("hold answered with a yes", "zh-TW", hold(), &["a:請幫我留草莓蛋糕", "t:好，沒問題"], &["held", "spec"]),
        // 6. A menu said "no problem".
        case("zh menu", "zh-TW", book(), &["a:明天晚上七點兩位", "m:沒問題，訂位請按一"], BOOKED),
        // 8. The owner's bare seven: they too said no part of the day.
        case("zh bare seven both ways", "zh-TW", book_bare_seven(), &["a:你好，我想訂位", "t:七點兩位，幫您訂好了"], BOOKED),
    ];
    // 5. No word lists: a report on another item, and a maybe.
    let mut it = case("it maybe, reported as agreed", "it", book(), &["a:Un tavolo per 2 alle 19, per favore", "t:Forse 2 persone alle 19"], BOOKED);
    it.notes = vec![
        json!({"item": "party", "event": "they_agreed", "norm": "2", "their_words": "Forse 2 persone alle 19"}),
        json!({"item": "accepted", "event": "they_agreed", "their_words": "Forse 2 persone alle 19"}),
    ];
    v.push(it);
    let mut it = case("it plan without a commitment", "it", book(), &["a:Un tavolo per 2 alle 19, per favore", "t:2 persone alle 19, va bene"], BOOKED);
    it.notes = vec![json!({"item": "accepted", "event": "they_agreed", "their_words": "2 persone alle 19, va bene"})];
    v.push(it);
    // 7. Their question back is not an answer.
    let mut q = case("zh hours asked back", "zh-TW", info(), &["a:請問你們營業到幾點", "t:你問的是晚上十點嗎"], &[]);
    q.notes = vec![json!({"item": "hours", "event": "they_said", "value": "晚上十點", "their_words": "晚上十點"})];
    v.push(q);
    let mut q = case("en hours asked back", "en", info(), &["a:Until what time are you open?", "t:you mean ten pm"], &[]);
    q.notes = vec![json!({"item": "hours", "event": "they_said", "value": "22:00", "their_words": "ten pm"})];
    v.push(q);
    v
}

fn played(k: &mut Case) {
    let ls = lines(k.script);
    replay_lines(&mut k.c, &ls, lang(k.lang));
    for n in &k.notes {
        note(&mut k.c, 1, n, &ls, lang(k.lang));
    }
}

#[test]
fn checklist_evidence_false_success_none_confirm() {
    let mut all = cases();
    let mut bad = Vec::new();
    for k in &mut all {
        played(k);
        let wrong: Vec<&str> = k.watch.iter().copied().filter(|id| k.c.item(id).is_some_and(|i| i.state == State::Confirmed)).collect();
        if !wrong.is_empty() {
            bad.push(format!("{} [{}]: {wrong:?}", k.name, k.lang));
        }
        if k.name.contains("hours asked back") && k.c.item("hours").unwrap().state != State::Open {
            bad.push(format!("{} [{}]: hours heard", k.name, k.lang));
        }
    }
    assert!(bad.is_empty(), "{} of {} cases confirmed:\n{}", bad.len(), all.len(), bad.join("\n"));
    assert!(all.len() >= 34, "{}", all.len());
    let not_chinese = all.iter().filter(|k| !k.lang.starts_with("zh")).count();
    assert!(not_chinese * 2 > all.len(), "{not_chinese} of {}", all.len());
    for code in ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt", "ar", "ru", "th", "hi", "vi", "id"] {
        assert!(all.iter().any(|k| k.lang == code), "{code}");
    }
}

fn run(c: &mut Checklist, script: &[&'static str], code: &str) {
    replay_lines(c, &lines(script), lang(code));
}

fn st(c: &Checklist, id: &str) -> State {
    c.item(id).unwrap_or_else(|| panic!("{id}")).state
}

#[test]
fn checklist_evidence_false_success_values_are_theirs() {
    // The AI's own morning seven: a warning, and no 19:00 written as theirs.
    let mut c = book();
    run(&mut c, &["a:明天早上七點兩位", "t:好，沒問題"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert!(c.warnings.iter().any(|w| w.code == AI_OUT_OF_RANGE), "{:?}", c.warnings);
    let theirs = c.item("time").unwrap().theirs.as_ref().map(|v| v.norm.clone()).unwrap_or(Value::Null);
    assert!(!theirs.to_string().contains("19:00"), "{theirs}");
    // Only a time outside what the owner gave: an offer for the owner.
    let mut c = book();
    run(&mut c, &["a:明天晚上八點兩位", "t:好，沒問題"], "zh-TW");
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    assert!(c.warnings.iter().any(|w| w.code == AI_OUT_OF_RANGE && w.item == "time"));
    // Both sevens offered, they took the evening: that one, at 19:00.
    let mut c = book();
    run(&mut c, &["a:明天早上七點或晚上七點兩位都可以", "t:晚上七點可以，請問貴姓"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00");
    // Both offered and a bare yes: not one of them.
    let mut c = book();
    run(&mut c, &["a:明天早上七點或晚上七點兩位都可以", "t:可以，請問貴姓"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Heard);
    // German half past: 19:30 when the owner asked for it.
    let mut c = book_at(json!({"local": "2026-12-16T19:30", "tz": "Europe/Berlin"}));
    run(&mut c, &["a:Morgen um halb acht abends für zwei Personen, bitte", "t:Kein Problem, der Tisch ist reserviert."], "de");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:30");
}

#[test]
fn checklist_evidence_false_success_bare_hour_of_the_owner() {
    // §14.0: they said the evening seven themselves: confirmed, kept as 19:00.
    let mut c = book_bare_seven();
    run(&mut c, &["a:你好，我想訂位", "t:晚上七點兩位，幫您訂好了"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    assert_eq!(st(&c, "time"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, json!("19:00"));
    // The AI said the evening, they took it.
    let mut c = book_bare_seven();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓"], "zh-TW");
    assert_eq!(st(&c, "time"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, json!("19:00"));
    // In English too, and the morning one.
    let mut c = book_bare_seven();
    run(&mut c, &["a:A table for two tomorrow at 7 am, please.", "t:No problem, you're all set."], "en");
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm, json!("07:00"));
}

#[test]
fn checklist_evidence_false_success_parsed_bare_hour() {
    // The parser's own reading of the owner's "明天七點": both readings, a day.
    let owner = chrono::NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(9, 0, 0).unwrap().and_utc().fixed_offset();
    let dest = Destination::from_clock(&crate::errands::CallClock { owner, theirs: None, day_unknown: false }, "", "");
    let v = parse::parse_value(ValueType::Datetime, "明天七點", lang("zh-TW"), &dest);
    assert_eq!(v.norm["ambiguous_ampm"], json!(true), "{}", v.norm);
    let mut c = book_at(v.norm.clone());
    run(&mut c, &["a:你好，我想訂位", "t:明天七點兩位，幫您訂好了"], "zh-TW");
    assert_ne!(st(&c, "time"), State::Confirmed);
    let mut c = book_at(v.norm.clone());
    run(&mut c, &["a:你好，我想訂位", "t:後天晚上七點兩位，幫您訂好了"], "zh-TW");
    assert_ne!(st(&c, "time"), State::Confirmed);
    let mut c = book_at(v.norm);
    run(&mut c, &["a:你好，我想訂位", "t:明天晚上七點兩位，幫您訂好了"], "zh-TW");
    assert_eq!(st(&c, "time"), State::Confirmed);
    assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00");
}

#[test]
fn checklist_evidence_false_success_taken_back() {
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:啊抱歉那天客滿"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Declined);
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:好，沒問題，請問貴姓", "a:姓王", "t:更正一下，是早上七點"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Heard);
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    let mut c = book();
    run(&mut c, &["a:明天晚上七點兩位", "t:可以喔…啊抱歉那天客滿"], "zh-TW");
    assert_eq!(st(&c, "accepted"), State::Declined);
}

#[test]
fn checklist_evidence_false_success_answers_are_where_they_say() {
    // A value not in their words keeps their words, not the report.
    let mut c = info();
    let ls = lines(&["a:請問你們營業到幾點", "t:我們營業到晚上十點"]);
    note(&mut c, 1, &json!({"item": "hours", "event": "they_said", "value": "until 23:00", "their_words": "我們營業到晚上十點"}), &ls, lang("zh-TW"));
    assert_eq!(st(&c, "hours"), State::Heard);
    let theirs = c.item("hours").unwrap().theirs.clone().unwrap();
    assert_ne!(theirs.text, "until 23:00");
    assert!(theirs.norm.is_null());
}

#[test]
fn checklist_evidence_false_success_private_notes() {
    // Plan §14.0: an ID number or a birth date never sits in `notes` in the clear.
    let mut c = book();
    c.items.push(ItemState { id: "id_number".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Ref, ..ItemState::default() });
    c.items.push(ItemState { id: "birth_date".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Date, ..ItemState::default() });
    c.item_mut("id_number").unwrap().set_owner(val("Z000000001", json!("Z000000001")), "answers");
    let ls = lines(&["t:請問身分證字號？", "a:Z000000001"]);
    note(&mut c, 1, &json!({"item": "id_number", "event": "i_gave", "value": "Z000000001", "norm": "Z000000001"}), &ls, lang("zh-TW"));
    note(&mut c, 1, &json!({"item": "birth_date", "event": "they_asked", "value": "1990-01-02", "their_words": "生日是1990-01-02嗎"}), &ls, lang("zh-TW"));
    assert_eq!(st(&c, "id_number"), State::Told, "used once before it is dropped");
    let notes = serde_json::to_string(&c.notes).unwrap();
    assert!(!notes.contains("Z000000001") && !notes.contains("1990-01-02"), "{notes}");
    // Read again: still told, and still nothing in the clear.
    replay_lines(&mut c, &ls, lang("zh-TW"));
    assert_eq!(st(&c, "id_number"), State::Told);
    // Other reports keep their words.
    note(&mut c, 1, &json!({"item": "booking_ref", "event": "they_said", "value": "XY77", "their_words": "XY77"}), &ls, lang("zh-TW"));
    assert!(serde_json::to_string(&c.notes).unwrap().contains("XY77"));
    // A private value reported under another item is dropped too.
    c.items.push(ItemState { id: "address".into(), role: Role::Give, share: Share::EachTime, ty: ValueType::Text, ..ItemState::default() });
    c.item_mut("address").unwrap().set_owner(val("測試市範例路 1 號", json!("測試市範例路 1 號")), "answers");
    note(&mut c, 1, &json!({"item": "booking_ref", "event": "they_said", "value": "Z000000001", "norm": "z000000001"}), &ls, lang("zh-TW"));
    note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "地址是測試市範例路1號對嗎"}), &ls, lang("zh-TW"));
    let notes = serde_json::to_string(&c.notes).unwrap();
    assert!(!notes.contains("Z000000001") && !notes.contains("z000000001") && !notes.contains("範例路"), "{notes}");
}

#[test]
fn checklist_evidence_false_success_second_review() {
    let en = lang("en");
    let zh = lang("zh-TW");
    let run = |mut c: Checklist, script: &[&'static str], l: Lang| {
        replay_lines(&mut c, &lines(script), l);
        c
    };
    // A spoken hour with "in the morning" after it is a time.
    for t in ["t:I've booked you for seven in the morning", "t:I've booked you for 7 in the morning"] {
        let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", t], en);
        assert_ne!(st(&c, "accepted"), State::Confirmed, "{t}");
    }
    // A question that goes on after "or", with no question mark.
    let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:So you're booked for tomorrow at 19:00 or did you want a different day"], en);
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    // Keeping a cake aside is not a booking.
    let c = run(book(), &["a:明天晚上七點兩位", "t:蛋糕已經幫您留好"], zh);
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    // §14.0: a bare "好", "OK" is heard.
    assert_eq!(st(&run(book(), &["a:明天晚上七點兩位", "t:好"], zh), "accepted"), State::Heard);
    assert_eq!(st(&run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:OK"], en), "accepted"), State::Heard);
    // "Okay" and the next question as two finished lines of one turn: a yes.
    let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:Okay", "t:May I have your name?"], en);
    assert_eq!(st(&c, "accepted"), State::Confirmed);
    // Their own offer before the AI put a whole plan.
    let c = run(book(), &["a:Hi, I'd like to book a table.", "t:How about 19:40 tomorrow for two"], en);
    assert_eq!(st(&c, "alt_offer"), State::Heard);
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    // Still a yes: the same time in the evening, said in words.
    let c = run(book(), &["a:Two people at 7 pm tomorrow, please.", "t:I've booked you for seven in the evening"], en);
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}

// Below: the call-end read with the lines kept during the call (new `replay`).

#[test]
fn checklist_evidence_false_success_replay_keeps_the_menu() {
    let mut c = book();
    let ls = lines(&["a:明天晚上七點兩位", "m:沒問題，訂位請按一", "t:"]);
    replay(&mut c, &ls, lang("zh-TW"));
    assert_ne!(st(&c, "accepted"), State::Confirmed);
    let ls = lines(&["a:明天晚上七點兩位", "m:沒問題，訂位請按一", "t:好，沒問題，請問貴姓"]);
    replay(&mut c, &ls, lang("zh-TW"));
    assert_eq!(st(&c, "accepted"), State::Confirmed);
}
