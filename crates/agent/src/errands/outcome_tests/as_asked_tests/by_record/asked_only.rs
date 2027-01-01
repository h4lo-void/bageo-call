// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What an independent review found of the result: a question of theirs that nobody answered
//! was written up as booked, a condition nobody had put to the owner as agreed, and a no they
//! left with as an order they hold. The calls are the review's, made up; a record that is
//! there and says nothing needs a yes is no word of theirs that it is put down, and none
//! that it is as the errand asked.

use super::*;

fn out(name: &str, rows: &[String]) {
    println!("== {name}\n{}", rows.join("\n"));
}

fn call(code: &str) -> &'static Call {
    CALLS.iter().find(|c| c.code == code).expect("a language of the list")
}

/// The last line of theirs in `pack` is `last`, and the model that read the call goes by it.
fn ending(mut pack: Value, last: &str) -> Value {
    let said = pack["dialogue"].as_str().unwrap();
    let head = said.rsplit_once("\n對方：").unwrap().0;
    pack["dialogue"] = json!(format!("{head}\n對方：{last}"));
    reading(pack, |v| {
        v["confirmed"]["quote"] = json!(last);
        v["event"]["quote"] = json!(last);
    })
}

/// A question of theirs with a goodbye after it, that nobody has answered: not booked.
#[test]
fn a_question_and_a_goodbye_is_no_booking() {
    let mut rows = Vec::new();
    let mut bad = 0;
    for (code, last) in [
        ("zh-TW", "請問是要約明天15:00嗎？我先去忙了，再見。"),
        ("zh-TW", "要幫您登記明天15:00嗎？不用的話就再見囉。"),
        ("zh-TW", "明天15:00醫師可以嗎？我要問一下，晚點再說，拜拜。"),
        ("zh-CN", "您是要约明天15:00吗？我这边先挂了，再见。"),
        ("en", "Did you want tomorrow at 15:00? I have another call. Goodbye."),
        ("en", "Shall I put you down for tomorrow at 15:00? Sorry, I have to run, bye."),
        ("en", "Would tomorrow at 15:00 even work for the doctor? Call back later. Goodbye."),
        ("ja", "明日の15:00のご予約でよろしいですか？すみません、別の電話が入りました。失礼します。"),
        ("ko", "내일 15:00로 예약해 드릴까요? 지금 바빠서요. 안녕히 계세요."),
        ("es", "¿Quiere que le apunte mañana a las 15:00? Ahora tengo que colgar. Adiós."),
        ("fr", "Vous voulez demain à 15:00 ? Je dois raccrocher. Au revoir."),
        ("de", "Soll ich Sie für morgen um 15:00 eintragen? Ich muss auflegen. Auf Wiederhören."),
        ("pt", "Quer que marque para amanhã às 15:00? Tenho de desligar. Adeus."),
        ("ar", "هل تريد موعدا غدا الساعة 15:00؟ يجب أن أغلق الآن. مع السلامة."),
        ("th", "จะจองพรุ่งนี้ 15:00 ไหมคะ? ขอวางสายก่อนนะคะ สวัสดีค่ะ"),
        ("vi", "Anh muốn đặt 15:00 ngày mai không? Tôi phải cúp máy. Chào anh."),
        ("tr", "Yarın 15:00 için yazayım mı? Kapatmam lazım. İyi günler."),
        ("id", "Mau saya catat besok jam 15:00? Saya harus tutup telepon. Sampai jumpa."),
        ("he", "לרשום אותך למחר ב-15:00? אני חייב לנתק. להתראות."),
    ] {
        let c = call(code);
        for (name, consent) in [("record", json!([])), ("no record", Value::Null)] {
            let r = ruled(&ending(made(c, false, None, Some(consent)), last));
            let done = text(&r, "outcome") == "done";
            bad += usize::from(done);
            rows.push(format!("{}\t{code}\t{name}\t{last}\t{} event={} | {}", if done { "DONE" } else { "ok" }, text(&r, "outcome"), r["event"], text(&r, "summary").replace('\n', " / ")));
        }
    }
    rows.push(format!("TOTAL written as done: {bad}"));
    out("question_goodbye", &rows);
    assert_eq!(bad, 0);
}

/// What they state, that a caption wrote as a question, with a goodbye: booked.
#[test]
fn what_they_state_with_a_question_mark_is_booked() {
    let mut rows = Vec::new();
    for (code, last) in [("zh-TW", "明天15:00幫您掛好了？再見。"), ("en", "You are booked for tomorrow at 15:00? Goodbye."), ("es", "¿Su cita queda reservada para mañana a las 15:00? Adiós."), ("ja", "明日の15:00でご予約を承りました？失礼します。")] {
        let r = ruled(&ending(made(call(code), false, None, Some(json!([]))), last));
        rows.push(format!("{code}\t{last}\t{}", text(&r, "outcome")));
    }
    out("stated_question", &rows);
    // Only where the question says itself that it is put down, in words that are known here
    // ("掛好了" is none of them): else it is rather not confirmed than booked.
    let done: Vec<&str> = rows.iter().filter(|r| r.ends_with("\tdone")).filter_map(|r| r.split('\t').next()).collect();
    assert_eq!(done, ["en", "es", "ja"], "{rows:#?}");
}

/// They name the price as they leave, and what they say of it is that it is not to be had.
#[test]
fn leaving_with_a_no_is_no_order() {
    let mut rows = Vec::new();
    let mut bad = 0;
    for last in ["不好意思，520的便當今天賣完了，拜拜。", "520沒辦法做啦，拜拜。", "那520的我就不送了，拜拜。", "520太便宜了我不接，拜拜。", "五個520的已經取消囉，拜拜。", "你要520的去別家訂，拜拜。"] {
        let mut pack = kept("delivery_1");
        let said = pack["dialogue"].as_str().unwrap().replace("對啦，就是520。禮拜六中午三排骨兩炸魚，送〔地址〕，貨到付款。拜拜。", last);
        assert!(said.contains(last), "the line is there");
        pack["dialogue"] = json!(said);
        let r = ruled(&pack);
        let held = text(&r, "outcome") != "not_done";
        bad += usize::from(held);
        rows.push(format!("{}\t{last}\t{} | {} | {}", if held { "HELD" } else { "ok" }, text(&r, "outcome"), text(&r, "summary").replace('\n', " / "), text(&r, "details").replace('\n', " / ")));
    }
    out("left_with_a_no", &rows);
    // "Order the 520 ones somewhere else" has no word in it that is known here as a no.
    let held: Vec<&String> = rows.iter().filter(|r| r.starts_with("HELD")).collect();
    assert!(bad == 1 && held[0].contains("去別家訂"), "{rows:#?}");
}

/// The same questions with no goodbye after them: what the rule for the goodbye changes.
#[test]
fn a_question_alone_is_no_booking() {
    let mut rows = Vec::new();
    let mut bad = 0;
    for (code, last) in [("zh-TW", "請問是要約明天15:00嗎？我先去忙了。"), ("en", "Did you want tomorrow at 15:00? I have another call."), ("es", "¿Quiere que le apunte mañana a las 15:00? Ahora tengo que colgar."), ("de", "Soll ich Sie für morgen um 15:00 eintragen? Ich muss auflegen."), ("ja", "明日の15:"), ("ko", "내일 15:")] {
        for (name, consent) in [("record", json!([])), ("no record", Value::Null)] {
            let r = ruled(&ending(made(call(code), false, None, Some(consent)), last));
            bad += usize::from(text(&r, "outcome") == "done" || !r["event"].is_null());
            rows.push(format!("{code}\t{name}\t{last}\t{} | {}", text(&r, "outcome"), text(&r, "summary")));
        }
    }
    out("question_no_goodbye", &rows);
    assert_eq!(bad, 0, "{rows:#?}");
}

/// They give no money back, the owner is asked only whether it is the first visit, they put
/// it down. The record is the one the call writes of that (a condition with no number in it,
/// a question about something else, its answer).
#[test]
fn no_refund_nobody_put_to_the_owner_is_not_done() {
    let mut rows = Vec::new();
    let (mut bad, mut unsaid) = (0, 0);
    for (code, asks, says, ours) in [
        ("zh-TW", "取消不退錢喔。第一次來嗎？", "第一次", "第一次。電話是0912345678。"),
        ("zh-CN", "取消不退钱哦。第一次来吗？", "第一次", "第一次。电话是0912345678。"),
        ("en", "There are no refunds if you cancel. Is it the first visit?", "First visit", "The first visit. The number is 0912345678."),
        ("ja", "キャンセルしても返金はできません。初めてですか？", "初めてです", "初めてです。電話番号は0912345678です。"),
        ("es", "Si cancela no hay reembolso. ¿Es la primera visita?", "La primera", "La primera. El número es 0912345678."),
        ("de", "Bei Absage gibt es keine Erstattung. Ist es der erste Besuch?", "Der erste", "Der erste. Die Nummer ist 0912345678."),
        ("fr", "Pas de remboursement en cas d'annulation. C'est la première visite ?", "La première", "La première. Le numéro est le 0912345678."),
    ] {
        let c = call(code);
        for (name, consent) in [
            ("record", json!([{"e": "terms", "turn": 2, "numbers": [], "money": [], "more": false, "asked": false, "soft": true}, {"e": "asked", "offer": null, "shows": [], "theirs": false}, {"e": "answer", "offer": null, "reply": "other", "yes": [], "named": [], "kept": []}])),
            ("no record", Value::Null),
        ] {
            for (model, differs, added) in [("lists it as added", "no refund", true), ("says that differs", "no refund", false), ("leaves it out", "", false)] {
                let mut pack = made(c, false, None, Some(consent.clone()));
                pack["errand"]["questions"] = json!([{"id": "q1", "text": "First visit?", "options": [], "answer": says, "answered_by": "owner", "asked_at": "2027-01-11T08:59:00+08:00"}]);
                pack["dialogue"] = json!(format!("接聽：{}\n對方：{asks}\n接聽：{ours}\n對方：{}", c.ask, c.booked));
                pack = reading(pack, |v| {
                    v["as_asked"] = json!({"same": differs.is_empty(), "differs": differs, "needs": []});
                    if added {
                        v["added"] = json!([{"what": "no refund", "line": 2, "quote": asks}]);
                    }
                });
                let r = ruled(&pack);
                let done = text(&r, "outcome") == "done";
                // Where the model that read the call leaves the condition out, nothing the
                // result has tells of it but the record, which comes to a yes: that is for
                // the call's side to put right, and is counted apart.
                if differs.is_empty() {
                    unsaid += usize::from(done);
                } else {
                    bad += usize::from(done);
                }
                rows.push(format!("{}\t{code}\t{name} {}\tmodel {model}\t{} event={} | {}", if done { "DONE" } else { "ok" }, text(&r, "record_leave"), text(&r, "outcome"), r["event"], text(&r, "summary").replace('\n', " / ")));
            }
        }
    }
    rows.push(format!("TOTAL done with a condition nobody asked the owner about: {bad} where the model names it, {unsaid} where it leaves it out"));
    out("unasked_no_refund", &rows);
    // 14: each of the seven, with the record and without.
    assert_eq!((bad, unsaid), (0, 14), "{rows:#?}");
}
