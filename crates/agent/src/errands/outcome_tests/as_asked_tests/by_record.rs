// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The result goes by the call's own record of what the owner said yes to, where there is
//! one, before any reading of their words. The calls are simulated ones as they were kept
//! (`by_record/*.json`: the errand with its questions and answers, the call's words and the
//! answer of the model that read it); names and numbers are made up. A file that has no
//! record in it has one made again from its questions ([`rejudge::record_from_questions`]).

use serde_json::{json, Value};

use crate::errands::consent::{Consent, Event, Leave, Reply, Verdict};
use crate::errands::rejudge;
use crate::errands::{universal, Errand};

mod asked_only;
mod day_and_entry;

fn kept(name: &str) -> Value {
    let text = match name {
        "rush_yue_1" => include_str!("by_record/rush_yue_1.json"),
        "rush_yue_2" => include_str!("by_record/rush_yue_2.json"),
        "cross_en_2" => include_str!("by_record/cross_en_2.json"),
        "visit_pa_2" => include_str!("by_record/visit_pa_2.json"),
        "car_es_1" => include_str!("by_record/car_es_1.json"),
        "car_es_2" => include_str!("by_record/car_es_2.json"),
        "dentist_fr_2" => include_str!("by_record/dentist_fr_2.json"),
        "delivery_1" => include_str!("by_record/delivery_1.json"),
        "rush_yue_1_27" => include_str!("by_record/rush_yue_1_27.json"),
        "rush_yue_2_27" => include_str!("by_record/rush_yue_2_27.json"),
        "visit_lt_1_27" => include_str!("by_record/visit_lt_1_27.json"),
        "visit_pa_2_27" => include_str!("by_record/visit_pa_2_27.json"),
        "visit_nan_2_27" => include_str!("by_record/visit_nan_2_27.json"),
        "delivery_2_27" => include_str!("by_record/delivery_2_27.json"),
        other => panic!("no such call: {other}"),
    };
    serde_json::from_str(text).expect("the kept read is JSON")
}

fn ruled(pack: &Value) -> Value {
    rejudge::again(pack).expect("it rules")
}

fn text<'a>(r: &'a Value, key: &str) -> &'a str {
    r[key].as_str().unwrap_or_default()
}

/// The owner's answer to question `id` of a kept call is `answer`.
fn answering(mut pack: Value, id: &str, answer: &str) -> Value {
    for q in pack["errand"]["questions"].as_array_mut().expect("questions") {
        if q["id"] == id {
            q["answer"] = json!(answer);
        }
    }
    pack
}

/// The model's answer in a kept call, changed by `change`.
fn reading(mut pack: Value, change: impl FnOnce(&mut Value)) -> Value {
    let mut reply: Value = serde_json::from_str(pack["reply"].as_str().expect("a reply")).expect("the reply is JSON");
    change(&mut reply);
    pack["reply"] = json!(reply.to_string());
    pack
}

/// The owner pressed yes on the card with the clinic's own words (800 without the card,
/// name and number wanted), and after that the clinic booked it: done, with its entry. It
/// was "you have not agreed to that yet".
#[test]
fn by_record_a_yes_pressed_on_their_words_is_the_owners_yes() {
    let r = ruled(&kept("cross_en_2"));
    assert_eq!((text(&r, "outcome"), text(&r, "event")), ("done", "2027-01-02T10:00:00+08:00"), "{r}");
    assert!(!text(&r, "summary").contains("not agreed"), "{r}");
    // They pressed no instead: never done, and nothing for the calendar.
    let pack = kept("cross_en_2");
    let no = pack["errand"]["questions"][1]["options"][1].as_str().unwrap().to_string();
    let r = ruled(&answering(pack, "q2", &no));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    // A yes, and a plain no typed after it: taken back.
    let mut pack = kept("cross_en_2");
    pack["consent"] = json!([
        {"e": "terms", "turn": 7, "numbers": ["800000"], "money": [["800000"]], "more": false, "asked": false, "soft": false},
        {"e": "asked", "offer": null, "shows": ["800000"], "theirs": true},
        {"e": "answer", "offer": null, "reply": "yes", "yes": ["800000"], "named": ["800000"]},
        {"e": "owner_said", "no": true, "yes": [], "named": []},
    ]);
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), r["event"].as_str(), text(&r, "record_leave")), ("need_owner", None, "No"), "{r}");
    // No record at all, as after Bageo was started again: read as before, never made done by that.
    let mut pack = kept("cross_en_2");
    pack["consent"] = Value::Null;
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record")), ("need_owner", "none"), "{r}");
    // The record as a call keeps it now: the yes, and after it they name another amount
    // that nobody put to the owner. Open again.
    let mut pack = kept("cross_en_2");
    pack["consent"] = json!([
        {"e": "terms", "turn": 7, "numbers": ["800000"], "money": [["800000"]], "more": false, "asked": false, "soft": false},
        {"e": "asked", "offer": null, "shows": ["800000"], "theirs": true},
        {"e": "answer", "offer": null, "reply": "yes", "yes": ["800000"], "named": ["800000"]},
        {"e": "terms", "turn": 9, "numbers": ["1200000"], "money": [["1200000"]], "more": true, "asked": false, "soft": false},
    ]);
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record"), text(&r, "record_leave")), ("need_owner", "kept", "Open"), "{r}");
    // The same record without that last amount: done, as with the one made from the questions.
    pack["consent"].as_array_mut().unwrap().pop();
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record_leave")), ("done", "Yes"), "{r}");
}

/// The owner pressed yes on the card of another time (the day after tomorrow at four), and
/// the clinic said in Punjabi that it is fixed: done at that time. No list of Punjabi words
/// says so: the record has the yes, and the model's entry on their line has that time.
#[test]
fn by_record_the_time_of_the_card_they_said_yes_to_stands() {
    let r = ruled(&kept("visit_pa_2"));
    assert_eq!((text(&r, "outcome"), text(&r, "event")), ("done", "2027-01-03T16:00:00+05:30"), "{r}");
    // The model has another hour than the card: not the owner's yes.
    let other = reading(kept("visit_pa_2"), |v| v["event"]["start"] = json!("2027-01-03T17:00"));
    let r = ruled(&other);
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    // They never said that it is put down.
    let unsaid = reading(kept("visit_pa_2"), |v| {
        v["confirmed"] = Value::Null;
        v["accepted"] = json!(false);
    });
    let r = ruled(&unsaid);
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
}

/// A table booked as asked but for the window seat, which they said they cannot keep: the
/// owner's to keep or to cancel, told as that one thing and never as "you have not agreed"
/// to all of it. With no record the old line stands.
#[test]
fn by_record_booked_but_for_one_thing_says_which() {
    for (name, what) in [("rush_yue_2", "餐廳無法提供窗邊位"), ("rush_yue_1", "未提及窗邊位")] {
        let r = ruled(&kept(name));
        let summary = text(&r, "summary");
        assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{name}: {r}");
        assert!(summary.contains("對方已登記，只有這點和你交代的不同") && summary.contains(what) && summary.contains("打去取消"), "{name}: {r}");
        assert!(!summary.contains("你還沒同意"), "{name}: {r}");
        let mut none = kept(name);
        none["consent"] = Value::Null;
        let r = ruled(&none);
        assert!(text(&r, "outcome") == "need_owner" && text(&r, "summary").contains("你還沒同意"), "{name}, no record: {r}");
    }
    // The number they said back is the owner's in the words the program had: nothing about it.
    let r = ruled(&kept("rush_yue_2"));
    assert!(!text(&r, "summary").contains("9223") && !text(&r, "details").contains("9223"), "{r}");
}

/// Booked at the very time the errand asked for, with nothing new from them: nothing
/// needed the owner's yes. It was "the AI agreed to this without your yes".
#[test]
fn by_record_what_needed_no_yes_is_not_taken_without_one() {
    let r = ruled(&kept("car_es_1"));
    assert_eq!(text(&r, "outcome"), "done", "{r}");
    assert!(!text(&r, "summary").contains("sin tu visto bueno"), "{r}");
    // The clock of that number is not known and the model named no zone: no entry, and why.
    assert!(r["event"].is_null() && text(&r, "details").contains("2027-01-01 15:00"), "{r}");
    let r = ruled(&kept("car_es_2"));
    assert!(text(&r, "outcome") == "done" && r["event"].is_null() && text(&r, "details").contains("2027-01-01 15:00"), "{r}");
    // They put it down for another hour: the owner's to look at.
    let moved = reading(kept("car_es_1"), |v| v["event"]["start"] = json!("2027-01-01T17:00"));
    assert_eq!(text(&ruled(&moved), "outcome"), "need_owner");
    // With no record (the voice floor off, or Bageo started again) it is done all the same,
    // as just what the errand asked: the caption wrote their "cita confirmada … el viernes 1
    // de enero a las 3" as questions, and they took leave after it; and "mañana", with the
    // clock of that number not known, is the date they named themselves.
    for name in ["car_es_1", "car_es_2"] {
        let mut none = kept(name);
        none["consent"] = Value::Null;
        let r = ruled(&none);
        assert_eq!((text(&r, "outcome"), r["as_asked"].as_bool(), text(&r, "record")), ("done", Some(true), "none"), "{name}: {r}");
    }
    // Asked and not left: a question is one. (The same call without their goodbye.)
    let mut asks = kept("car_es_1");
    asks["consent"] = Value::Null;
    let said = asks["dialogue"].as_str().unwrap().replace(" Que tenga un buen día. Adiós.", "").replace("對方：Hasta luego. Que le vaya muy bien.\n接聽：Igualmente, hasta luego.", "接聽：Hasta luego.");
    assert!(!said.contains("Que tenga un buen día. Adiós."));
    asks["dialogue"] = json!(said);
    let r = ruled(&asks);
    assert!(text(&r, "outcome") != "done" && r["as_asked"] == false, "a question with no goodbye after it: {r}");
    // They said only "mañana", and which day it is there nobody knows: not as asked.
    let mut counted = kept("car_es_1");
    counted["consent"] = Value::Null;
    for key in ["dialogue", "reply"] {
        let was = counted[key].as_str().unwrap().to_string();
        counted[key] = json!(was.replace("El viernes 1 de enero a las 3 de la tarde", "Mañana a las 3 de la tarde").replace("el viernes 1 de enero a las 3 de la tarde", "mañana a las 3 de la tarde").replace("el viernes a las 3", "mañana a las 3"));
    }
    let r = ruled(&counted);
    assert!(text(&r, "outcome") != "done" && r["as_asked"] == false, "only tomorrow, by a clock nobody knows: {r}");
    // The dentist never said that it is booked (their words were cut off): not done, and not
    // "accepted without your yes" either, for nothing waited for one.
    let r = ruled(&kept("dentist_fr_2"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    assert!(!text(&r, "summary").contains("sans votre accord") && text(&r, "summary").contains("demain à 15 h"), "{r}");
}

/// The shop left with "three pork, two fried fish, 520, cash on delivery" after the AI had
/// named them that price; the owner had said fish cutlet, 520 at most. Not "not ordered",
/// and not done: what they left with, what the owner said, and theirs to decide.
#[test]
fn by_record_what_they_left_with_is_told_beside_what_the_owner_said() {
    let r = ruled(&kept("delivery_1"));
    let (summary, details) = (text(&r, "summary"), text(&r, "details"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    assert!(summary.contains("三排骨兩炸魚") && summary.contains("打去取消") && !summary.contains("沒說清楚"), "{r}");
    assert!(details.contains("你說的是：") && details.contains("魚排"), "{r}");
    // They did not name the price again as they left: as the model has it.
    let mut pack = kept("delivery_1");
    let said = pack["dialogue"].as_str().unwrap().replace("對啦，就是520。禮拜六中午三排骨兩炸魚，送〔地址〕，貨到付款。拜拜。", "我再看看，拜拜。");
    pack["dialogue"] = json!(said);
    assert_eq!(text(&ruled(&pack), "outcome"), "not_done");
    // With no record nothing is made of their leaving.
    let mut pack = kept("delivery_1");
    pack["consent"] = Value::Null;
    assert_eq!(text(&ruled(&pack), "outcome"), "not_done");
}

/// What the record comes to is no language's: a yes, a no, a yes taken back, an amount
/// named after the yes, an offer that was just what the errand asked.
#[test]
fn by_record_the_leave_of_a_record() {
    let c = Consent::default();
    assert_eq!(c.leave(), Leave::Free);
    let asked = |reply: Reply| {
        let mut c = Consent::default();
        c.offer(3, "1-1", vec![16_000], Verdict::AskOwner);
        c.delivered(vec![16_000], false);
        c.answer(Some("1-1"), reply);
        c
    };
    assert_eq!(asked(Reply::Yes).leave(), Leave::Yes);
    assert_eq!(asked(Reply::No).leave(), Leave::No);
    assert_eq!(asked(Reply::Expired).leave(), Leave::Open);
    let mut back = asked(Reply::Yes);
    back.note(Event::OwnerSaid { no: true, yes: Vec::new(), named: Vec::new(), kept: Vec::new() });
    assert_eq!(back.leave(), Leave::Open);
    let mut then_no = asked(Reply::Yes);
    then_no.answer(Some("1-1"), Reply::No);
    assert_eq!(then_no.leave(), Leave::No);
    let mut as_asked = Consent::default();
    as_asked.offer(3, "1-1", vec![15_000], Verdict::AsAsked);
    assert_eq!(as_asked.leave(), Leave::Free);
    // Words to a card that are neither a yes nor a no ("three is fine, but 600 is too much",
    // "no. I want the day after tomorrow at four"): open, and a yes to nothing, until a yes comes.
    let mut other = asked(Reply::Other);
    assert_eq!(other.leave(), Leave::Unsettled);
    other.answer(Some("1-1"), Reply::Yes);
    assert_eq!(other.leave(), Leave::Yes);
    let mut dear = Consent::default();
    dear.terms(2, vec![600_000], vec![vec![600_000]], false, false);
    dear.delivered(vec![600_000], true);
    dear.note(Event::Answer { offer: None, reply: Reply::Other, yes: vec![600_000], named: vec![3_000, 600_000], kept: Vec::new() });
    assert_eq!((dear.leave(), dear.yes_amounts()), (Leave::Unsettled, Vec::new()));
    dear.theirs_answered(Some(true), "");
    assert_eq!((dear.leave(), dear.yes_amounts()), (Leave::Yes, vec![600_000]));
    // Amounts: said yes to by name, and taken back by a no to the same card or a plain no.
    let mut c = Consent::default();
    c.terms(2, vec![800_000], vec![vec![800_000]], false, false);
    c.delivered(vec![800_000], true);
    c.theirs_answered(Some(true), "");
    assert_eq!((c.leave(), c.yes_amounts(), c.shown()), (Leave::Yes, vec![800_000], vec![800_000]));
    c.theirs_answered(Some(false), "");
    assert!(c.yes_amounts().is_empty());
    assert_eq!(c.leave(), Leave::No);
    // The copy for the result is the same record.
    assert_eq!(c.copy().events(), c.events());
}

/// A zone the model that read the call made up, or the "Area/City" its instructions show, is
/// no zone: the number's own clock stands whatever it wrote, and a number with no clock of
/// its own gets none from such a name.
#[test]
fn by_record_a_zone_that_is_none_is_as_if_none_was_written() {
    let t = chrono::DateTime::parse_from_rfc3339("2027-01-01T15:00:00-06:00").unwrap().timestamp();
    let west = |h: i32| chrono::FixedOffset::west_opt(h * 3600);
    for zone in ["Area/City", "Mars/Olympus_Mons", "tz", ""] {
        assert_eq!(crate::errands::said_offset(zone, "+529511234567", "mx", t), west(6), "{zone:?}: Oaxaca keeps Central time");
        assert_eq!(crate::errands::said_offset(zone, "+5219981234567", "mx", t), west(5), "{zone:?}: Cancún, as a mobile was dialled");
        assert_eq!(crate::errands::said_offset(zone, "+526641234567", "mx", t), west(8), "{zone:?}: Tijuana");
        assert_eq!(crate::errands::said_offset(zone, "+529521234567", "mx", t), None, "{zone:?}: 952 is no area code, and that is no zone");
        assert_eq!(crate::errands::said_offset(zone, "+526561234567", "mx", t), None, "{zone:?}: Ciudad Juárez is left out");
    }
    assert_eq!(crate::errands::said_offset("America/Mexico_City", "+529521234567", "mx", t), west(6), "a zone of that country, where the number has no clock");
}

/// A record kept in a file reads back as it was, entry by entry.
#[test]
fn by_record_a_kept_record_reads_back() {
    let mut pack = kept("visit_pa_2");
    let made = rejudge::record_from_questions(&serde_json::from_value(pack["errand"].clone()).unwrap());
    assert_eq!(made.leave(), Leave::Yes);
    assert!(matches!(made.events(), [Event::Offer { verdict: Verdict::AskOwner, .. }, Event::Asked { offer: Some(_), .. }, Event::Answer { reply: Reply::Yes, .. }]), "{:?}", made.events());
    pack["consent"] = json!([{"e": "offer", "turn": 0, "id": "q1", "numbers": [], "verdict": "ask_owner"}, {"e": "asked", "offer": "q1", "shows": [], "theirs": false}, {"e": "answer", "offer": "q1", "reply": "no", "yes": [], "named": []}]);
    let r = ruled(&pack);
    assert_eq!((text(&r, "outcome"), text(&r, "record_leave")), ("need_owner", "No"), "the owner said no to the card: {r}");
    pack["consent"] = json!([{"e": "something else"}]);
    assert!(rejudge::again(&pack).is_err());
}

/// A call in one language, made up: the errand (`task`, with `when` in it), what the AI asks,
/// their fee, the AI's yes to it, their word that it is booked, and their question about the
/// number where they name no fee.
struct Call {
    code: &'static str,
    task: &'static str,
    when: &'static str,
    ask: &'static str,
    fee: &'static str,
    ok: &'static str,
    booked: &'static str,
    phone: &'static str,
}

const CALLS: &[Call] = &[
    Call { code: "zh-TW", task: "幫我掛明天15:00的家醫科。", when: "明天15:00", ask: "我想掛明天15:00的家醫科。", fee: "掛號費800元，可以嗎？", ok: "可以，800元沒問題。電話是0912345678。", booked: "好的，已經幫您掛好明天15:00。再見。", phone: "請問電話幾號？" },
    Call { code: "zh-CN", task: "帮我挂明天15:00的全科。", when: "明天15:00", ask: "我想挂明天15:00的全科。", fee: "挂号费800元，可以吗？", ok: "可以，800元没问题。电话是0912345678。", booked: "好的，已经帮您挂好明天15:00。再见。", phone: "请问电话多少？" },
    Call { code: "en", task: "Book me a family doctor for tomorrow at 15:00.", when: "tomorrow at 15:00", ask: "I would like to book a family doctor for tomorrow at 15:00.", fee: "A visit costs 800. Is that all right?", ok: "Yes, 800 is fine. The number is 0912345678.", booked: "You are booked for tomorrow at 15:00. Goodbye.", phone: "What is the phone number?" },
    Call { code: "ja", task: "明日の15:00に内科を予約して。", when: "明日の15:00", ask: "明日の15:00に内科の予約をお願いします。", fee: "診察料は800円です。よろしいですか？", ok: "はい、800円で大丈夫です。電話番号は0912345678です。", booked: "明日の15:00でご予約を承りました。失礼します。", phone: "お電話番号をお願いします。" },
    Call { code: "ko", task: "내일 15:00에 가정의학과 예약해 줘.", when: "내일 15:00", ask: "내일 15:00에 가정의학과 예약하고 싶습니다.", fee: "진료비는 800원입니다. 괜찮으세요?", ok: "네, 800원 괜찮습니다. 전화번호는 0912345678입니다.", booked: "내일 15:00로 예약되었습니다. 안녕히 계세요.", phone: "전화번호가 어떻게 되세요?" },
    Call { code: "es", task: "Pide cita con el médico de familia para mañana a las 15:00.", when: "mañana a las 15:00", ask: "Quisiera una cita con el médico de familia para mañana a las 15:00.", fee: "La consulta cuesta 800. ¿Le parece bien?", ok: "Sí, 800 está bien. El número es 0912345678.", booked: "Su cita queda reservada para mañana a las 15:00. Adiós.", phone: "¿Cuál es el número de teléfono?" },
    Call { code: "fr", task: "Prends rendez-vous chez le médecin pour demain à 15:00.", when: "demain à 15:00", ask: "Je voudrais un rendez-vous chez le médecin pour demain à 15:00.", fee: "La consultation coûte 800. Cela vous convient ?", ok: "Oui, 800, c'est d'accord. Le numéro est le 0912345678.", booked: "Votre rendez-vous est enregistré pour demain à 15:00. Au revoir.", phone: "Quel est le numéro de téléphone ?" },
    Call { code: "de", task: "Mach mir einen Termin beim Hausarzt für morgen um 15:00.", when: "morgen um 15:00", ask: "Ich möchte einen Termin beim Hausarzt für morgen um 15:00.", fee: "Der Termin kostet 800. Ist das in Ordnung?", ok: "Ja, 800 ist in Ordnung. Die Nummer ist 0912345678.", booked: "Ihr Termin ist für morgen um 15:00 eingetragen. Auf Wiederhören.", phone: "Wie ist die Telefonnummer?" },
    Call { code: "pt", task: "Marca uma consulta com o médico de família para amanhã às 15:00.", when: "amanhã às 15:00", ask: "Queria marcar uma consulta com o médico de família para amanhã às 15:00.", fee: "A consulta custa 800. Pode ser?", ok: "Sim, 800 está bem. O número é 0912345678.", booked: "A sua consulta fica marcada para amanhã às 15:00. Adeus.", phone: "Qual é o número de telefone?" },
    Call { code: "ar", task: "احجز لي موعدا عند طبيب الأسرة غدا الساعة 15:00.", when: "غدا الساعة 15:00", ask: "أريد موعدا عند طبيب الأسرة غدا الساعة 15:00.", fee: "الكشف يكلف 800. هل هذا مناسب؟", ok: "نعم، 800 مناسب. الرقم هو 0912345678.", booked: "تم حجز موعدك غدا الساعة 15:00. مع السلامة.", phone: "ما هو رقم الهاتف؟" },
    // No spaces between words.
    Call { code: "th", task: "จองหมอให้หน่อย พรุ่งนี้ 15:00", when: "พรุ่งนี้ 15:00", ask: "ขอจองคิวหมอพรุ่งนี้ 15:00 ค่ะ", fee: "ค่าตรวจ 800 บาท ได้ไหมคะ", ok: "ได้ค่ะ 800 บาทตกลงค่ะ เบอร์โทร 0912345678 ค่ะ", booked: "จองให้แล้วนะคะ พรุ่งนี้ 15:00 สวัสดีค่ะ", phone: "ขอเบอร์โทรด้วยค่ะ" },
    // Right to left.
    Call { code: "he", task: "תקבע לי תור לרופא משפחה למחר ב-15:00.", when: "מחר ב-15:00", ask: "אני רוצה לקבוע תור לרופא משפחה למחר ב-15:00.", fee: "הביקור עולה 800. זה בסדר?", ok: "כן, 800 זה בסדר. המספר הוא 0912345678.", booked: "התור שלך נקבע למחר ב-15:00. להתראות.", phone: "מה מספר הטלפון?" },
    // No list of words here says "it is booked" in Punjabi.
    Call { code: "pa", task: "ਕੱਲ੍ਹ 15:00 ਵਜੇ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਲੈ ਦਿਓ।", when: "ਕੱਲ੍ਹ 15:00 ਵਜੇ", ask: "ਮੈਂ ਕੱਲ੍ਹ 15:00 ਵਜੇ ਡਾਕਟਰ ਦੀ ਅਪਾਇੰਟਮੈਂਟ ਲੈਣੀ ਚਾਹੁੰਦਾ ਹਾਂ।", fee: "ਫੀਸ 800 ਹੈ। ਠੀਕ ਹੈ?", ok: "ਹਾਂ ਜੀ, 800 ਠੀਕ ਹੈ। ਨੰਬਰ 0912345678 ਹੈ।", booked: "ਕੱਲ੍ਹ 15:00 ਵਜੇ ਤੁਹਾਡੀ ਅਪਾਇੰਟਮੈਂਟ ਪੱਕੀ ਹੋ ਗਈ ਹੈ। ਚੰਗਾ ਜੀ।", phone: "ਫ਼ੋਨ ਨੰਬਰ ਕੀ ਹੈ?" },
    Call { code: "vi", task: "Đặt lịch khám bác sĩ gia đình cho tôi vào 15:00 ngày mai.", when: "15:00 ngày mai", ask: "Tôi muốn đặt lịch khám bác sĩ gia đình vào 15:00 ngày mai.", fee: "Phí khám là 800. Như vậy có được không?", ok: "Vâng, 800 được ạ. Số điện thoại là 0912345678.", booked: "Đã đặt lịch cho anh vào 15:00 ngày mai. Chào anh.", phone: "Số điện thoại là gì ạ?" },
    Call { code: "tr", task: "Yarın 15:00 için aile hekiminden randevu al.", when: "Yarın 15:00", ask: "Yarın 15:00 için aile hekiminden randevu almak istiyorum.", fee: "Muayene 800 tutuyor. Uygun mu?", ok: "Evet, 800 uygun. Numara 0912345678.", booked: "Randevunuz yarın 15:00 için kaydedildi. İyi günler.", phone: "Telefon numarası nedir?" },
    Call { code: "id", task: "Tolong buatkan janji dengan dokter keluarga besok jam 15:00.", when: "besok jam 15:00", ask: "Saya mau buat janji dengan dokter keluarga besok jam 15:00.", fee: "Biaya periksanya 800. Apakah boleh?", ok: "Ya, 800 tidak apa-apa. Nomornya 0912345678.", booked: "Janji Anda sudah dijadwalkan besok jam 15:00. Sampai jumpa.", phone: "Berapa nomor teleponnya?" },
];

/// What was kept of such a call. `fee`: they name one, and their words go to the owner on a
/// card; `answer`: what the owner did with it (None: the yes that is pressed); `consent`: the
/// call's record as it was kept, else it is made again from the question.
fn made(c: &Call, fee: bool, answer: Option<&str>, consent: Option<Value>) -> Value {
    let mut e = Errand { id: format!("made-{}", c.code), number: "+886212345678".into(), task: c.task.into(), sim_country: "tw".into(), created_at: "2027-01-11T08:55:00+08:00".into(), ..Default::default() };
    let terms = json!({"limits": [{"kind": "time", "source": c.when, "local": "15:00", "window_end": "", "tz": ""}], "actions": [], "leave": [], "hidden": [], "public_task": c.task, "only_asks": false, "message": "", "agreed": "",
        "visit": {"kind": "book", "when": c.when, "needs": []}});
    let terms = universal::parse_terms(&terms.to_string(), c.task, "tw").expect("the terms read");
    let mut b = universal::prepare(None, c.task, c.task, "Lin", "0912345678", "Lin");
    universal::apply_terms(&mut b, &terms, false, false);
    b.visit = terms.visit;
    b.asks_first = true;
    e.brief = Some(b);
    let mut e = serde_json::to_value(&e).expect("the errand writes");
    let (theirs, ours) = if fee { (c.fee, c.ok) } else { (c.phone, "0912345678.") };
    let dialogue = format!("接聽：{}\n對方：{theirs}\n接聽：{ours}\n對方：{}", c.ask, c.booked);
    let mut reply = json!({"outcome": "done", "reason_code": "", "summary": "Booked for tomorrow at 15:00.", "details": "", "confirmed": {"line": 4, "quote": c.booked}, "accepted": true, "quotes": [], "commitments": [], "added": [],
        "as_asked": {"same": true, "differs": "", "needs": []}, "event": {"line": 4, "quote": c.booked, "start": "2027-01-12T15:00", "tz": "Asia/Taipei", "title": "Doctor"}});
    if fee {
        let (yes, no) = (format!("Accept: {}", c.fee), format!("Decline: {}", c.fee));
        reply["quotes"] = json!([{"line": 2, "quote": c.fee, "total": 800, "unit_price": null, "quantity": null, "currency": "", "includes_all_fees": true}]);
        e["questions"] = json!([{"id": "q1", "text": format!("They offer: «{}». This needs your yes. Accept it this time?", c.fee), "options": [yes, no], "answer": answer.unwrap_or(&yes), "answered_by": "owner", "asked_at": "2027-01-11T08:59:00+08:00"}]);
    }
    let mut pack = json!({"errand": e, "home": "tw", "now": "2027-01-11T09:00:00+08:00", "lang": "en", "dialogue": dialogue, "yes_unheard": false, "late": false, "reply": reply.to_string()});
    if let Some(consent) = consent {
        pack["consent"] = consent;
    }
    pack
}

/// The nine languages Bageo is written in, Arabic and six more (Thai with no spaces, Hebrew
/// from right to left, Punjabi with no list of "booked" words here): the result goes by the
/// record in each of them alike. A yes pressed on their words and their word that it is
/// booked: done, with its entry; a no pressed instead: not done; nothing to say yes to and
/// booked as asked: done, with nothing about a yes; words of the owner's that the call kept
/// as neither a yes nor a no ("too much") and no yes after them: not done.
#[test]
fn by_record_in_every_language_alike() {
    let entry = "2027-01-12T15:00:00+08:00";
    let mut wrong: Vec<String> = Vec::new();
    for c in CALLS {
        let r = ruled(&made(c, true, None, None));
        if (text(&r, "outcome"), text(&r, "event"), text(&r, "record_leave")) != ("done", entry, "Yes") {
            wrong.push(format!("{}: a yes pressed is not done with its entry: {r}", c.code));
        }
        let r = ruled(&made(c, true, Some(&format!("Decline: {}", c.fee)), None));
        if text(&r, "outcome") == "done" || !r["event"].is_null() || text(&r, "record_leave") != "No" {
            wrong.push(format!("{}: a no pressed is done: {r}", c.code));
        }
        let r = ruled(&made(c, false, None, None));
        if (text(&r, "outcome"), text(&r, "event"), text(&r, "record_leave")) != ("done", entry, "Free") || text(&r, "summary").contains("not agreed") || text(&r, "summary").contains("without your yes") {
            wrong.push(format!("{}: booked as asked is not done: {r}", c.code));
        }
        // The same with no record, as with the voice floor off or after a restart.
        let mut none = made(c, false, None, None);
        none["consent"] = Value::Null;
        let r = ruled(&none);
        if text(&r, "outcome") != "done" || text(&r, "summary").contains("not agreed") || text(&r, "summary").contains("without your yes") {
            wrong.push(format!("{}: booked as asked, with no record, is not done: {r}", c.code));
        }
        let other = json!([
            {"e": "terms", "turn": 2, "numbers": ["800000"], "money": [["800000"]], "more": false, "asked": false, "soft": false},
            {"e": "asked", "offer": null, "shows": ["800000"], "theirs": true},
            {"e": "answer", "offer": null, "reply": "other", "yes": [], "named": ["15000", "800000"]},
        ]);
        let r = ruled(&made(c, true, Some("15:00 is fine, but 800 is too much."), Some(other)));
        if text(&r, "outcome") == "done" || !r["event"].is_null() || text(&r, "record_leave") != "Unsettled" {
            wrong.push(format!("{}: words that are no yes are done: {r}", c.code));
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}