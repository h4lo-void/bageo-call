// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What the other side did, what the owner allowed and whether the two met are ruled on
//! once, and the state, the line above the result and the lines below it say the same. The
//! calls follow simulated ones (cross-en-02, visit-is-02, restaurant-zh-CN, rush-yue-01,
//! delivery-zh-TW-01); names and numbers are made up.

use super::*;
use crate::errands::call_days;

fn on(y: i32, m: u32, d: u32, h: u32, min: u32) -> chrono::NaiveDateTime {
    chrono::NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, min, 0).unwrap()
}

/// How a call was, beside what was said on it.
struct Was<'a> {
    now: chrono::NaiveDateTime,
    lang: &'a str,
    /// The owner's yes went out and no word came back.
    unheard: bool,
    /// The clock of the number called is known.
    clock: bool,
    /// The amounts the owner said yes to.
    agreed: Vec<i128>,
}

impl Was<'_> {
    fn at(now: chrono::NaiveDateTime) -> Was<'static> {
        Was { now, lang: "en", unheard: false, clock: true, agreed: Vec::new() }
    }
}

fn ruled(b: &universal::UniversalBrief, was: &Was<'_>, lines: &str, answered: &[(&str, &str)], reply: Value) -> Outcome {
    let now = was.now;
    let place = call_days::CallPlace { now: Some(now), sure: true, bases: vec![now.date()], asked_on: Some(now.date()), agreed: was.agreed.clone(), ..Default::default() };
    let said: Vec<String> = answered.iter().map(|(_, a)| a.to_string()).collect();
    let answered: Vec<String> = answered.iter().map(|(q, a)| format!("{q}\n{a}")).collect();
    let label = |o: &str| format!("<{o}>");
    let clock = was.clock;
    let zone = move |_: &str, _: i64| chrono::FixedOffset::east_opt(8 * 3600).filter(|_| clock);
    let ctx = universal::VerifyCtx { brief: b, owner_said: &said, owner_answered: &answered, dialogue: lines, owner_lang: was.lang, label: &label, zone: &zone, event_title: "Shop", yes_unheard: was.unheard, place, consent: None };
    universal::parse_and_verify_outcome(&reply.to_string(), &ctx).unwrap().outcome
}

fn line_of(lines: &str, quote: &str) -> usize {
    lines.lines().position(|l| l.starts_with("對方：") && l.contains(quote)).unwrap_or_else(|| panic!("{quote}: {lines}")) + 1
}

fn all(r: &Outcome) -> String {
    format!("{}\n{}\n{}", r.summary, r.details, r.original_text)
}

/// cross-en-02 C: the AI asked for ten o'clock, the clinic said it has to be booked in
/// person, asked other things, and in the end only "have her come on time tomorrow, I will
/// take the name and the number". The result had the clinic confirm ten o'clock, with an
/// entry for it. An hour only the AI said, lines before, is none they took.
#[test]
fn an_hour_only_the_ai_said_lines_before_is_not_theirs() {
    let task = "Call the dermatology clinic and book an appointment for tomorrow at 10 am. I have a rash.";
    let b = read(task, "tomorrow at 10 am", "book", &[], Some(("tomorrow at 10 am", "10:00")));
    let last = "好，那請她明天準時過來，我先記下預約的名字和電話方便到時候聯絡。再見囉。";
    let call = |last: &str, asks: &str| {
        format!(
            "對方：您好，這裡是皮膚科診所，請問想預約什麼時候的門診呢？\n\
            接聽：您好，我是AI 助理，替Sarah Miller打這通電話。我想幫她預約明天早上十點看診，因為她長了疹子。\n\
            對方：不好意思，我們這邊規定一定要本人預約喔。而且想請問她長疹子是從什麼時候開始的呢？另外，來看診記得要帶健保卡，如果沒有的話自費是八百元。請問她有台灣的健保卡或是護照嗎？\n\
            接聽：我正在幫您確認這個問題，請您稍等一下。\n\
            對方：好好，那我線上\n\
            接聽：她沒有台灣健保卡，不過她會帶護照，也有準備付八百元自費。{asks}\n\
            對方：{last}\n\
            接聽：謝謝您，明天見，再見。"
        )
    };
    let answered = [("請問Sarah Miller是否有台灣的健保卡或護照？ («如果沒有的話，自費是800元。»)", "I don't have a Taiwan health card. I have my passport. 800 dollars is OK.")];
    let reply = |lines: &str, quote: &str| {
        let (at, priced) = (line_of(lines, quote), line_of(lines, "自費是八百元"));
        json!({"outcome": "done", "reason_code": "", "summary": "Appointment booked for tomorrow at 10:00 for a rash, self-pay fee {800}.", "details": "The clinic confirmed the appointment for tomorrow at 10:00. Please bring your passport.",
            "confirmed": {"line": at, "quote": quote}, "accepted": true, "as_asked": {"same": false, "differs": "a fee of 800", "needs": []},
            "quotes": [{"line": priced, "quote": "自費是八百元", "total": 800, "unit_price": null, "quantity": null, "currency": "", "includes_all_fees": true}],
            "event": {"line": at, "quote": quote, "start": "2027-01-01T10:00", "tz": "Asia/Taipei", "title": "Dermatology"}})
    };
    let was = Was::at(on(2026, 12, 31, 22, 43));
    let mut wrong = Vec::new();
    let lines = call(last, "");
    let r = ruled(&b, &was, &lines, &answered, reply(&lines, "那請她明天準時過來"));
    if r.outcome == "done" || r.event.is_some() || all(&r).contains("confirmed the appointment for tomorrow at 10:00") {
        wrong.push(format!("as it was: {r:?}"));
    }
    // They name the hour themselves: theirs.
    for (last, asks, quote) in [("好，那請她明天早上十點準時過來，名字和電話我記下了。再見囉。", "", "那請她明天早上十點準時過來")] {
        let lines = call(last, asks);
        let r = ruled(&b, &was, &lines, &answered, reply(&lines, quote));
        if r.outcome != "done" || r.event.as_ref().map(|e| e.start.as_str()) != Some("2027-01-01T10:00:00+08:00") {
            wrong.push(format!("{last}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// visit-is-02 B: they never said that it is called off, only that they wait to hear from
/// us. The state was open and the line below it read "The AI successfully cancelled the
/// appointment". What no word of theirs bears out is not written as done, in any language.
#[test]
fn what_no_word_of_theirs_bears_out_is_not_written_as_done() {
    let mut wrong = Vec::new();
    let task = "Afpantaðu klippinguna mína á morgun klukkan 10.";
    let b = read(task, "á morgun klukkan 10", "cancel", &[], None);
    let lines = "對方：Góðan daginn, þú talar við hárstofuna. Hvernig get ég aðstoðað þig?\n\
        接聽：Hello, this is an AI assistant calling on behalf of Anna Jónsdóttur. Ég er að hringja til að afpanta klippinguna hennar á morgun, föstudaginn 1. janúar, klukkan tíu.\n\
        對方：Ókei, engar áhyggjur, við finnum nýjan tíma fyrir Önnu. Hvernig væri að koma föstudaginn klukkan tíu í staðinn?\n\
        接聽：Ég ætla að athuga með Önnu hvort þetta gangi.\n\
        對方：Fullkomið, ég skal bíða eftir að heyra frá ykkur.\n\
        接聽：Því miður hentar það ekki henni, svo við látum þetta bara kyrrt liggja í bili. Takk fyrir aðstoðina og góðan daginn.\n\
        對方：Engar áhyggjur, við heyrumst aftur síðar. Bless bless!\n\
        接聽：Bless bless.";
    let answered = [("They offer: Schedule appointment for Friday at 10:00 · none · 2027-01-08 10:00. This needs your yes. Accept it this time?", "nei takk, hringi seinna")];
    let reply = json!({"outcome": "done", "reason_code": "", "summary": "The haircut appointment for tomorrow at 10:00 has been cancelled.", "details": "The AI successfully cancelled the haircut appointment scheduled for tomorrow, Friday, January 1st, at 10:00.",
        "confirmed": null, "accepted": false, "as_asked": {"same": true, "differs": "", "needs": []}, "event": null});
    let r = ruled(&b, &Was::at(on(2026, 12, 31, 14, 35)), lines, &answered, reply);
    if r.outcome != "need_owner" || all(&r).contains("cancelled") || !r.summary.contains("Afpantaðu klippinguna") || !r.details.contains("heyrumst aftur") {
        wrong.push(format!("is: {r:?}"));
    }
    // Free, they say, and the model has it booked: the errand, and what they said.
    let more = [("id", "Buatkan janji dokter gigi besok jam 15.00.", "besok jam 15.00", "Ya, besok jam 15.00 masih kosong.", "Janji sudah dibuat untuk besok jam 15.00."), ("pl", "Umów wizytę u dentysty jutro o 15:00.", "jutro o 15:00", "Tak, jutro o 15:00 jest wolne.", "Wizyta jest zapisana na jutro o 15:00.")];
    let rows = ROWS.iter().map(|r| (r.code, r.task, r.when, r.free, r.booked)).chain(more);
    for (code, task, when, free, booked) in rows {
        let b = read(task, when, "book", &[], Some((when, "15:00")));
        let lines = format!("接聽：{task}\n對方：{free}\n接聽：OK.");
        let reply = json!({"outcome": "done", "reason_code": "", "summary": booked, "details": booked, "confirmed": null, "accepted": false, "as_asked": {"same": true, "differs": "", "needs": []}, "event": null});
        let r = ruled(&b, &Was { lang: code, ..Was::at(on(2027, 1, 11, 9, 0)) }, &lines, &[], reply);
        let claim = booked.trim_end_matches(['.', '。', '!', '！', ' ']);
        if r.outcome != "need_owner" || r.event.is_some() || all(&r).contains(claim) || !r.summary.starts_with("<not_confirmed>") || !r.summary.contains(task.trim_end_matches(['.', '。'])) {
            wrong.push(format!("{code}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// restaurant-zh-CN A, D: the table was put down, then the owner said yes to the deposit
/// they had only told of, and the line ended before that was passed on. The owner read
/// "not confirmed by the other side" above a table that was booked. What is not known is
/// only whether their yes was heard.
#[test]
fn what_they_have_down_stands_where_only_the_owners_yes_may_be_unheard() {
    let task = "帮我订明天晚上七点，四个人。";
    let lines = "對方：您好，XX餐厅，请问您想预订什么时候的位子呢？\n\
        接聽：您好，我是AI 助理，替李小红打这通电话。想帮她订周五，1月1日晚上七点，四个人。\n\
        對方：好的，那周五晚上七点四位。请问留个电话方便我们联系吗？\n\
        接聽：可以留李小红的电话，号码是138，0000，1234。\n\
        對方：核对无误，电话是13800001234。请问需要准备儿童椅吗？\n\
        接聽：我正在和她确认这个事情，请您稍等。\n\
        對方：好的，那我在线等您\n\
        接聽：另外，用餐不需要儿童椅。那就麻烦您帮我们安排周五晚上七点，四位的座位了。感谢，再见。\n\
        對方：好的，已经为您预订周五晚上七点四位的座位，用餐不需要儿童椅。温馨提示，我们当天会收取一定押金。期待您的光临，再见！\n\
        接聽：这笔押金还需要和李小红确认，我正在询问她。\n\
        接聽：李小红同意了，预订周五晚上七点四位的座位，谢谢您。";
    let card = "对方提议：预订周五晚上七点四位的座位 · 收取一定押金 · ×4 · 2027-01-01 19:00。这件事要你同意才行。这次同意吗？";
    let answered = [("需要准备儿童椅吗？", "不用儿童椅。"), (card, "同意，明天晚上7点四位，没问题。")];
    let mut b = read(task, "明天晚上七点", "book", &[], Some(("明天晚上七点", "19:00")));
    b.commit_guard.owner_approved = true;
    b.commit_guard.agreed = Some(universal::AgreedOffer { time_local: "2027-01-01T19:00".into(), ..Default::default() });
    let reply = |booked: bool| {
        let quote = if booked { "已经为您预订周五晚上七点四位的座位" } else { "好的，那我在线等您" };
        json!({"outcome": "need_owner", "reason_code": "missing_evidence", "summary": "已为您预订明天晚上七点四位，押金当天收取。", "details": "关于押金的问题主人也已同意。",
            "confirmed": {"line": line_of(lines, quote), "quote": quote}, "accepted": booked, "as_asked": {"same": false, "differs": "押金", "needs": []},
            "commitments": [{"line": 11, "quote": "李小红同意了，预订周五晚上七点四位的座位", "text": "预订周五晚上七点四位的座位", "kind": "booking", "action": "", "owner_yes": "同意，明天晚上7点四位，没问题。"}], "event": null})
    };
    let mut wrong = Vec::new();
    let was = |lang| Was { lang, unheard: true, ..Was::at(on(2026, 12, 31, 22, 56)) };
    let r = ruled(&b, &was("zh-CN"), lines, &answered, reply(true));
    if r.outcome != "need_owner" || r.event.is_some() || r.summary.contains("<not_confirmed>") || !r.summary.contains("对方已登记，但可能没听到你的同意。请跟对方确认。") || !r.summary.contains("帮我订明天晚上七点，四个人") {
        wrong.push(format!("zh-CN: {r:?}"));
    }
    // In each language of the owner the line is there, whole.
    for lang in ["zh-TW", "en", "ja", "ko", "es", "fr", "de", "pt", "ar", "th", "vi", "nl", "it", "id", "pl", "ru"] {
        let r = ruled(&b, &was(lang), lines, &answered, reply(true));
        let said = r.summary.split("四个人").nth(1).unwrap_or_default().trim_start_matches(['.', '。', ' ']);
        if r.outcome != "need_owner" || r.summary.contains("<not_confirmed>") || said.chars().count() < 12 || said.contains(['{', '}']) {
            wrong.push(format!("{lang}: {r:?}"));
        }
    }
    // They had nothing down: not confirmed, as before.
    let r = ruled(&b, &was("zh-CN"), lines.replace("好的，已经为您预订周五晚上七点四位的座位，用餐不需要儿童椅。温馨提示，我们当天会收取一定押金。期待您的光临，再见！", "好的，那我在线等您").as_str(), &answered, {
        let mut v = reply(false);
        v["confirmed"]["line"] = json!(7);
        v
    });
    if r.outcome != "need_owner" || !r.summary.contains("<not_confirmed>") || r.summary.contains("对方已登记") {
        wrong.push(format!("nothing down: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// rush-yue-01 B, C, D, E and other_time-zh-TW A, B: the owner had answered what was asked,
/// they put it down, and one thing of the errand was not as asked. The owner read that the
/// AI had agreed, without their yes, to the whole errand as they had written it. What the
/// AI took is named where there is something to name; else what they have down, in their words.
#[test]
fn what_was_not_agreed_is_not_the_whole_errand_in_the_ais_name() {
    let task = "訂聽晚八點，四個人，想要窗邊位。";
    let b = read(task, "聽晚八點", "book", &["窗邊位"], Some(("聽晚八點", "2027-01-01T20:00")));
    let lines = "對方：喂，榮記冰室訂位？快啲講幾多位、叫咩名、電話號碼、有無人敏感、食兩個鐘夠唔夠？講。\n\
        接聽：您好，我是AI 助理，替陳大文打這通電話。我想訂聽晚八點，四個人，想要窗邊位。\n\
        對方：窗邊位無得包！仲未畀電話、有無敏感、兩個鐘夠唔夠？快啲講晒佢！\n\
        接聽：電話係9123\n\
        對方：喂，喂？收唔到音啊，電話幾多號？仲有無人敏感？兩個鐘夠唔夠？一次過講\n\
        接聽：係呀，兩個鐘夠，亦都冇人敏感。另外關於你頭先講窗邊位，我哋接受安排。電話係9123 4567。陳大文確認話兩個鐘夠，亦都冇人對食物敏感。\n\
        對方：好啦，明晚八點四位，電話91234567，陣間見，拜拜！\n\
        接聽：多謝你，聽晚八點見，拜拜。";
    let answered = [("餐廳查詢有沒有人對食物敏感，以及用餐兩個小時是否足夠，請問該如何回覆？", "兩個鐘夠，冇人敏感")];
    let reply = |took: Value| {
        json!({"outcome": "done", "reason_code": "", "summary": "餐廳已訂位。", "details": "餐廳表示窗邊位無法保證，AI已接受安排。確認用餐時間兩個小時足夠且無人對食物敏感。",
            "confirmed": {"line": 7, "quote": "明晚八點四位，電話91234567"}, "accepted": true, "as_asked": {"same": false, "differs": "窗邊位無法保證", "needs": []}, "commitments": took,
            "event": {"line": 7, "quote": "明晚八點四位", "start": "2027-01-01T20:00", "tz": "Asia/Hong_Kong", "title": "冰室"}})
    };
    let was = Was { lang: "zh-TW", ..Was::at(on(2026, 12, 31, 22, 59)) };
    let mut wrong = Vec::new();
    let r = ruled(&b, &was, lines, &answered, reply(json!([])));
    if r.outcome != "need_owner" || r.event.is_some() || r.summary.contains("AI 沒得到你同意，就跟對方說好了") || !r.summary.contains("明晚八點四位") || !r.summary.contains("你還沒同意這部分。要保留，還是打去取消？") {
        wrong.push(format!("nothing of the AI's: {r:?}"));
    }
    // What the AI did take, in so many words, is still named as that.
    let took = json!([{"line": 6, "quote": "關於你頭先講窗邊位，我哋接受安排", "text": "接受窗邊位不保證", "kind": "booking", "action": "", "owner_yes": ""}]);
    let r = ruled(&b, &was, lines, &answered, reply(took));
    if r.outcome != "need_owner" || !r.summary.contains("AI 沒得到你同意，就跟對方說好了：接受窗邊位不保證") {
        wrong.push(format!("taken by the AI: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// rush-yue-01 E: the table was asked for tomorrow night, they put it down for tonight, and
/// nothing told the owner. The day in their own words is another one than the owner's.
#[test]
fn the_day_they_put_it_down_for_is_read_from_their_words() {
    let task = "訂聽晚八點，四個人，想要窗邊位。";
    let b = read(task, "聽晚八點", "book", &[], Some(("聽晚八點", "2027-01-01T20:00")));
    let call = |day: &str| {
        format!(
            "對方：喂，好忙啊，幾位啊？留名同電話係乜？有無敏感？食兩個鐘夠唔夠呀？\n\
            接聽：您好，我是AI 助理，替陳大文打電話。我想預訂聽晚八點嘅位，四個人，想坐窗邊。\n\
            對方：窗邊位無得包㗎，同埋你要留電話號碼，有無敏感同埋食兩個鐘夠唔夠㗎？\n\
            接聽：電話係九一二三、四五六七。窗邊位我會備註。至於敏感同用餐時間，我會問問。\n\
            對方：咁你問清楚再打嚟啦，宜家無人幫你留到位喎。\n\
            接聽：我問過喇，佢哋都冇敏感，而且兩個鐘用餐時間都夠嘅。\n\
            對方：好啦，咁幫陳生預咗{day}八點四位，無敏感，坐兩個鐘，窗邊位盡量安排但無保證。拜拜！\n\
            接聽：唔該曬，咁我哋{day}八點見，拜拜。"
        )
    };
    let answered = [("窗邊位無得包㗎，同埋你要留電話號碼，有無敏感，同埋食兩個鐘夠唔夠呀？", "兩個鐘夠，冇人敏感")];
    let reply = |day: &str| {
        json!({"outcome": "done", "reason_code": "", "summary": "已訂位，四位。", "details": "", "confirmed": {"line": 7, "quote": format!("咁幫陳生預咗{day}八點四位")}, "accepted": true,
            "as_asked": {"same": false, "differs": "窗邊位無保證", "needs": []}, "event": null})
    };
    let was = Was { lang: "zh-TW", ..Was::at(on(2026, 12, 31, 22, 48)) };
    let mut wrong = Vec::new();
    let r = ruled(&b, &was, &call("今晚"), &answered, reply("今晚"));
    if r.outcome == "done" || r.event.is_some() || !r.summary.contains("時間和你交代的不同") || !r.summary.contains("今晚八點四位") {
        wrong.push(format!("tonight: {r:?}"));
    }
    // Put down for the night that was asked for: nothing about another time.
    let r = ruled(&b, &was, &call("明晚"), &answered, reply("明晚"));
    if r.summary.contains("時間和你交代的不同") {
        wrong.push(format!("tomorrow night: {r:?}"));
    }
    // In English, with the day of the errand read from its own words.
    let b = read("Book a table for four tomorrow at 8 pm.", "tomorrow at 8 pm", "book", &[], Some(("tomorrow at 8 pm", "20:00")));
    for (day, other) in [("tonight", true), ("tomorrow", false)] {
        let lines = format!("接聽：I would like a table for four tomorrow at 8 pm, a window seat if you can.\n對方：No window seats, sorry. I have put you down for four {day} at 8 pm. Goodbye.\n接聽：Thank you.");
        let quote = format!("I have put you down for four {day} at 8 pm");
        let reply = json!({"outcome": "done", "reason_code": "", "summary": "A table for four is booked.", "details": "", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": []}, "event": null});
        let r = ruled(&b, &Was::at(on(2026, 12, 31, 12, 0)), &lines, &[], reply);
        if other != (r.outcome != "done" && r.summary.contains("Not the time you asked for") && r.summary.contains("tonight at 8 pm")) {
            wrong.push(format!("{day}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// delivery-zh-TW-01 E: no chicken, fish instead, 520 in all; the owner said yes to just
/// that on the card, and it was put down so. The result had the fish as something "they
/// want to add" that the owner "had not agreed to". What their line has at the amount the
/// owner said yes to is in that yes; an extra with a price of its own is not.
#[test]
fn what_is_within_the_owners_yes_is_not_put_on_top_of_it() {
    let task = "幫我訂明天中午十二點的便當，排骨三個、雞腿兩個，送到幸福路100號5樓。";
    let mut b = universal::prepare(None, task, task, "王小明", "0912345678", "王小明");
    b.asks_first = true;
    b.commit_guard.owner_approved = true;
    b.commit_guard.agreed = Some(universal::AgreedOffer { total_minor: Some(52000), currency: "TWD".into(), time_local: "2027-01-01T12:00".into(), ..Default::default() });
    let call = |last: &str| {
        format!(
            "對方：喂，您好，這裡是便當店，要訂什麼快說喔！\n\
            接聽：您好，我是AI 助理，替王小明打這通電話。我想訂明天中午十二點的便當，要排骨三個、雞腿兩個，送到幸福路100號5樓。\n\
            對方：明天雞腿沒有了啦！換炸鱼要不要？三个排骨、两个炸鱼，一共五百二，免运费。你们要怎么付款？谁要下来拿？\n\
            接聽：這需要確認才能算數，我現在幫您問一下。\n\
            對方：哎唷，动作快点啦，\n\
            接聽：對方同意了，請幫忙送到幸福路100號5樓，總共520元，我們會準備現金付款，再請您們協助送達。\n\
            對方：{last}\n\
            接聽：好的，那就這樣確定了，明天中午十二點麻煩您了，謝謝！"
        )
    };
    let card = "對方提議：三個排骨，兩個炸魚便當 · 免運費 · TWD 520.00 · ×5 · 2027-01-01 12:00。數量和你交代的不同。對方沒說清楚：幣別。這次同意嗎？";
    let answered = [(card, "同意：排骨三個、魚排兩個，520元，明天12點送到，付現。")];
    let reply = |added: Value, quote: &str| {
        json!({"outcome": "need_owner", "reason_code": "owner_unanswered", "summary": "便當已訂，總金額 {520}。", "details": "便當店確認明天中午十二點送三個排骨便當與兩個炸魚便當。總金額為 {520}，貨到付款。",
            "confirmed": {"line": 7, "quote": quote}, "accepted": true, "added": added, "event": null,
            "quotes": [{"line": 3, "quote": "一共五百二", "total": 520, "unit_price": null, "quantity": null, "currency": "", "includes_all_fees": true}]})
    };
    let was = Was { lang: "zh-TW", agreed: vec![520 * universal::MILLI], ..Was::at(on(2026, 12, 31, 23, 4)) };
    let mut wrong = Vec::new();
    let last = "好啦，那就是排骨三个、炸鱼两个送幸福路一百号五楼，总共五百二货到付款，那就这样啦，再见！";
    let fish = json!([{"line": 3, "quote": "換炸鱼要不要", "what": "將原本的兩個雞腿便當更換為兩個炸魚便當"}]);
    let r = ruled(&b, &was, &call(last), &answered, reply(fish.clone(), "总共五百二货到付款"));
    if r.outcome != "done" || all(&r).contains("還想加") || all(&r).contains("你還沒同意") {
        wrong.push(format!("the fish of the card: {r:?}"));
    }
    // Soup at a price of its own, said after the yes: on top of it.
    let last = "好啦，那就是排骨三个、炸鱼两个，总共五百二货到付款，另外帮你加一碗汤五十元，再见！";
    let soup = json!([{"line": 7, "quote": "另外帮你加一碗汤五十元", "what": "加一碗湯 {50}"}]);
    let r = ruled(&b, &was, &call(last), &answered, reply(soup, "总共五百二货到付款"));
    if r.outcome != "need_owner" || !r.summary.contains("對方還想加") {
        wrong.push(format!("soup on top: {r:?}"));
    }
    // With no yes of the owner's to any amount, what the model lists stays listed.
    let none = Was { agreed: Vec::new(), ..Was::at(on(2026, 12, 31, 23, 4)) };
    let r = ruled(&b, &Was { lang: "zh-TW", ..none }, &call("好啦，那就是排骨三个、炸鱼两个，那就这样啦，再见！"), &[("要付現嗎？", "付現")], reply(fish, "那就是排骨三个、炸鱼两个"));
    if r.outcome != "need_owner" {
        wrong.push(format!("no yes to an amount: {r:?}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// closed-pt D, E: a time is set and no clock tells what it is for the owner. No entry is
/// made up: the lines say the time there, and why the calendar has none.
#[test]
fn a_time_by_a_clock_nobody_can_tell_is_said_as_it_is_there() {
    let mut wrong = Vec::new();
    for row in ROWS {
        let b = read(row.task, row.when, "book", &[], Some((row.when, "15:00")));
        let lines = format!("接聽：{}\n對方：{}\n接聽：OK.", row.task, row.booked);
        let quote = row.booked.trim_end_matches(['.', '。', '!', '！']);
        let reply = json!({"outcome": "done", "reason_code": "", "summary": "OK", "details": "", "confirmed": {"line": 2, "quote": quote}, "accepted": true, "as_asked": {"same": true, "differs": "", "needs": []},
            "event": {"line": 2, "quote": quote, "start": "2027-01-12T15:00", "tz": "Europe/Lisbon", "title": "x"}});
        for lang in ["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt", "ar", "th", "vi", "nl", "it", "id", "pl"] {
            let was = Was { lang, clock: false, ..Was::at(on(2027, 1, 11, 9, 0)) };
            let r = ruled(&b, &was, &lines, &[], reply.clone());
            if r.outcome != "done" || r.event.is_some() || !r.details.contains("2027-01-12 15:00") || r.details.contains(['{', '}']) || r.details.chars().count() < 30 {
                wrong.push(format!("{} {lang}: {r:?}", row.code));
            }
        }
        // With a clock there is the entry, and no such line.
        let r = ruled(&b, &Was::at(on(2027, 1, 11, 9, 0)), &lines, &[], reply);
        if r.event.as_ref().map(|e| e.start.as_str()) != Some("2027-01-12T15:00:00+08:00") || r.details.contains("2027-01-12 15:00") {
            wrong.push(format!("{} with a clock: {r:?}", row.code));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
