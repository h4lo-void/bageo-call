// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Six simulated calls as they were kept, with the call's own record in them
//! (`*_27.json`; names and numbers are made up): a day that is not the owner's is never
//! done, what is done has its entry or a line that says why not, and a no of the owner's
//! is told as a no.

use serde_json::{json, Value};

use super::{kept, made, reading, ruled, text, Call, CALLS};

/// The words of a kept call with `to` wherever `from` stands, in what was said and in the
/// model's answer alike.
fn saying(mut pack: Value, from: &str, to: &str) -> Value {
    for key in ["dialogue", "reply"] {
        let was = pack[key].as_str().expect("text").to_string();
        assert!(was.contains(from), "{key} has no {from}");
        pack[key] = json!(was.replace(from, to));
    }
    pack
}

/// rush-yue-01, twice: the owner asked for tomorrow night ("聽晚", on the morning of the 1st),
/// and the restaurant put the table down for "今晚". In the first the model's entry was
/// tonight's and the result was done with it; in the second its entry was tomorrow's and
/// the result told of the window seat only. Never done: the day in their own words, before
/// anything else that is not as asked, and no entry.
#[test]
fn by_record_a_day_that_is_not_the_owners_is_never_done() {
    let r = ruled(&kept("rush_yue_1_27"));
    let summary = text(&r, "summary");
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    assert!(summary.contains("訂聽晚八點") && summary.contains("時間和你交代的不同（「好啦。咁就今晚八點，四位，電話」）") && summary.ends_with("要保留，還是打去取消？"), "{r}");
    assert!(!summary.contains("已為您預訂"), "{r}");
    // Put down for the night that was asked for: done, on the 2nd.
    let asked = reading(saying(kept("rush_yue_1_27"), "今晚", "聽日晚"), |v| v["event"]["start"] = json!("2027-01-02T20:00"));
    let r = ruled(&asked);
    assert_eq!((text(&r, "outcome"), text(&r, "event")), ("done", "2027-01-02T20:00:00+08:00"), "{r}");
    assert!(!text(&r, "summary").contains("時間和你交代的不同"), "{r}");

    let r = ruled(&kept("rush_yue_2_27"));
    let (summary, details) = (text(&r, "summary"), text(&r, "details"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    let day = summary.find("時間和你交代的不同（「陳生，四位，今晚八點幫你留咗位，無窗邊位，拜拜。」）").unwrap_or_else(|| panic!("the day is not told: {r}"));
    let seat = summary.find("另外也和你交代的不同：無法安排窗邊位").unwrap_or_else(|| panic!("the seat is not told: {r}"));
    assert!(day < seat && summary.ends_with("要保留，還是打去取消？") && !summary.contains("只有這點"), "{r}");
    // The model's lines had "confirmed for tomorrow night".
    assert!(!details.contains("明晚") && !summary.contains("明晚"), "{r}");
    // Put down for the night that was asked for: the window seat is the one thing, as before.
    let r = ruled(&saying(kept("rush_yue_2_27"), "今晚八點幫你留咗位", "聽日晚八點幫你留咗位"));
    let summary = text(&r, "summary");
    assert!(text(&r, "outcome") == "need_owner" && summary.contains("只有這點和你交代的不同：無法安排窗邊位") && !summary.contains("時間和你交代的不同"), "{r}");
    // With no record the day is told all the same.
    for name in ["rush_yue_1_27", "rush_yue_2_27"] {
        let mut none = kept(name);
        none["consent"] = Value::Null;
        let r = ruled(&none);
        assert!(text(&r, "outcome") != "done" && r["event"].is_null() && text(&r, "summary").contains("時間和你交代的不同（「"), "{name}, no record: {r}");
    }
}

/// visit-lt-01: the owner pressed yes on the card (70 euros, tomorrow at 17:00), the salon
/// said "užregistruotas … rytoj 17 valandą", and the result was done with no entry: the
/// model had left the owner's yes to its booking line empty, and that made it "beyond the
/// owner's leave". By the call's record the yes was given, and nothing is open after it.
#[test]
fn by_record_a_yes_pressed_on_the_card_is_the_yes_to_what_was_booked() {
    let r = ruled(&kept("visit_lt_1_27"));
    assert_eq!((text(&r, "outcome"), text(&r, "event"), text(&r, "record_leave")), ("done", "2027-01-02T17:00:00+02:00", "Yes"), "{r}");
    assert!(!text(&r, "details").contains("Not added to your calendar"), "{r}");
    // With no record nothing bears that yes out but the model's line, which has none: no
    // entry, as before, and now a line that says why.
    let mut none = kept("visit_lt_1_27");
    none["consent"] = Value::Null;
    let r = ruled(&none);
    assert!(r["event"].is_null() && (text(&r, "outcome") != "done" || text(&r, "details").contains("Not added to your calendar: This needs your yes.")), "{r}");
    // They put it down for the day after: not the owner's day, and no entry.
    let r = ruled(&saying(kept("visit_lt_1_27"), "dažymui rytoj 17 valandą", "dažymui poryt 17 valandą"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
    assert!(text(&r, "summary").contains("Not the time you asked for (“") && text(&r, "summary").contains("poryt 17 valandą"), "{r}");
}

/// visit-pa-01: the owner pressed yes on the card of the day after tomorrow at 16:00, the
/// clinic said that very time is fixed, and the result was done with no entry: the clinic's
/// line has one word in another writing ("गई"), the model quoted it in Gurmukhi, and so its
/// entry was on no line of theirs. The line is the one that settles it: the entry stands.
#[test]
fn by_record_an_entry_on_the_line_that_settles_it_stands() {
    let r = ruled(&kept("visit_pa_2_27"));
    assert_eq!((text(&r, "outcome"), text(&r, "event"), text(&r, "record_leave")), ("done", "2027-01-03T16:00:00+05:30", "Yes"), "{r}");
    // A quote with an hour that the line has not is none of that line: no entry, and why.
    let made_up = reading(kept("visit_pa_2_27"), |v| v["event"]["quote"] = json!("ਪਰਸੋਂ ਸ਼ਾਮ 5:30 ਵਜੇ ਪੱਕੀ ਹੋ ਗਈ ਹੈ"));
    let r = ruled(&made_up);
    assert!(r["event"].is_null(), "{r}");
    assert!(text(&r, "outcome") != "done" || text(&r, "details").contains("Not added to your calendar: the time is not clear from what they said."), "{r}");
    // Another hour than the card's is not the owner's yes.
    let r = ruled(&reading(kept("visit_pa_2_27"), |v| v["event"]["start"] = json!("2027-01-03T17:00")));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("need_owner", None), "{r}");
}

/// visit-nan-01: the clinic never named the time; only the AI did, lines before ("all
/// right", then questions, a fee, "what is the name? I will note it down"). No entry, and
/// the result said "booked for tomorrow at three" as if they had said so. The errand and
/// their own words take the place of that line, with why the calendar has nothing.
#[test]
fn by_record_an_hour_only_the_ai_said_is_not_told_as_theirs() {
    let r = ruled(&kept("visit_nan_2_27"));
    let (summary, details) = (text(&r, "summary"), text(&r, "details"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str()), ("done", None), "{r}");
    assert!(!summary.contains("已為您預約") && summary.contains("共我約明仔載下晡三點"), "{r}");
    assert!(details.contains("「好喔，那請問小明的名字呢？我來記錄一下。」") && details.contains("沒放進行事曆：從對方的話讀不出確定的時間。") && !details.contains("已成功預約"), "{r}");
    // They do name it: the model's lines stand.
    let named = saying(kept("visit_nan_2_27"), "好喔，那請問小明的名字呢？我來記錄一下。", "好喔，明天下午三點。那請問小明的名字呢？我來記錄一下。");
    let named = reading(named, |v| v["event"] = json!({"line": 7, "quote": "好喔，明天下午三點。", "start": "2027-01-02T15:00", "tz": "Asia/Taipei", "title": "打針"}));
    let r = ruled(&named);
    assert!(text(&r, "summary").contains("明天下午三點") && !text(&r, "summary").contains("共我約明仔載"), "{r}");
    assert!(text(&r, "outcome") != "done" || !r["event"].is_null() || text(&r, "details").contains("沒放進行事曆"), "done with no entry and no word of why: {r}");
}

/// delivery-zh-TW-01: the owner pressed no on the card (five boxes, 520), and the shop left
/// with "520 for the five … delivered on time tomorrow. Bye." The result said "you have
/// not agreed to that yet", and below it that the swap "was agreed". The owner's no, the
/// shop's words, and that it is theirs to call off; below, what the owner said themselves.
#[test]
fn by_record_a_no_they_left_with_is_told_as_a_no() {
    let r = ruled(&kept("delivery_2_27"));
    let (summary, details) = (text(&r, "summary"), text(&r, "details"));
    assert_eq!((text(&r, "outcome"), r["event"].as_str(), text(&r, "record_leave")), ("need_owner", None, "No"), "{r}");
    assert!(summary.contains("你不同意，但對方說「明天準時送到」。不要的話，請打去取消。") && !summary.contains("你還沒同意"), "{r}");
    assert!(details.contains("你說的是：雞腿沒有的話可以換魚排。") && !details.contains("已同意更換"), "{r}");
    // They left with a question and no day: nothing says that it stands.
    let mut asks = kept("delivery_2_27");
    asks["dialogue"] = json!(asks["dialogue"].as_str().unwrap().replace("明天準時送到。拜拜。", ""));
    let r = ruled(&asks);
    assert!(text(&r, "outcome") != "done" && !text(&r, "summary").contains("你不同意，但對方說"), "{r}");
    // The model has it that they took it off: nothing stands.
    let off = reading(kept("delivery_2_27"), |v| v["outcome"] = json!("not_done"));
    assert!(!text(&ruled(&off), "summary").contains("你不同意，但對方說"), "{}", ruled(&off));
    // With no record nobody knows of the no.
    let mut none = kept("delivery_2_27");
    none["consent"] = Value::Null;
    let r = ruled(&none);
    assert!(text(&r, "outcome") != "done" && !text(&r, "summary").contains("你不同意，但對方說"), "{r}");
}

/// A day beside the words that settle it may be said in passing ("thanks for calling
/// today"): against the model's entry only a day in those very words counts.
#[test]
fn by_record_a_day_said_in_passing_is_not_the_day_put_down() {
    let en = CALLS.iter().find(|c| c.code == "en").expect("English");
    let call = |last: &str, quote: &str| {
        let mut pack = made(en, false, None, None);
        pack["dialogue"] = json!(format!("接聽：{}\n對方：Tomorrow at 15:00 is free. What is the phone number?\n接聽：0912345678.\n對方：{last}", en.ask));
        reading(pack, |v| {
            v["confirmed"] = json!({"line": 4, "quote": quote});
            v["event"] = json!({"line": 2, "quote": "Tomorrow at 15:00 is free", "start": "2027-01-12T15:00", "tz": "Asia/Taipei", "title": "Doctor"});
        })
    };
    let r = ruled(&call("You are booked. Thanks for calling today. Goodbye.", "You are booked"));
    assert_eq!((text(&r, "outcome"), text(&r, "event")), ("done", "2027-01-12T15:00:00+08:00"), "{r}");
    // In the words that settle it, it is the day they put it down for.
    let r = ruled(&call("You are booked for today. Goodbye.", "You are booked for today"));
    assert!(text(&r, "outcome") != "done" && r["event"].is_null() && text(&r, "summary").contains("Not the time you asked for (“You are booked for today. Goodbye.”)"), "{r}");
}

/// Tomorrow, today and the day after in the words of each language, as they stand in
/// [`Call::booked`].
const DAYS: &[(&str, &str, &str, &str)] = &[
    ("zh-TW", "明天", "今天", "後天"),
    ("zh-CN", "明天", "今天", "后天"),
    ("en", "tomorrow", "today", "the day after tomorrow"),
    ("ja", "明日", "今日", "明後日"),
    ("ko", "내일", "오늘", "모레"),
    ("es", "mañana", "hoy", "pasado mañana"),
    ("fr", "demain", "aujourd'hui", "après-demain"),
    ("de", "morgen", "heute", "übermorgen"),
    ("pt", "amanhã", "hoje", "depois de amanhã"),
    ("ar", "غدا", "اليوم", "بعد غد"),
    ("th", "พรุ่งนี้", "วันนี้", "มะรืนนี้"),
    ("he", "מחר", "היום", "מחרתיים"),
    ("pa", "ਕੱਲ੍ਹ", "ਅੱਜ", "ਪਰਸੋਂ"),
    ("vi", "ngày mai", "hôm nay", "ngày kia"),
    ("tr", "yarın", "bugün", "öbür gün"),
    ("id", "besok", "hari ini", "lusa"),
    ("yue", "聽日", "今日", "後日"),
    ("lt", "rytoj", "šiandien", "poryt"),
    ("nan", "明天", "今天", "後天"),
];

/// Cantonese and Lithuanian, and an errand written in Taiwanese to a clinic whose words
/// the call has in Mandarin, as the simulated ones were.
const MORE_CALLS: &[Call] = &[
    Call { code: "yue", task: "幫我約聽日15:00睇家庭醫生。", when: "聽日15:00", ask: "我想約聽日15:00睇家庭醫生。", fee: "診金800蚊，得唔得？", ok: "得，800蚊冇問題。電話係0912345678。", booked: "好，幫你約咗聽日15:00。拜拜。", phone: "電話幾多號？" },
    Call { code: "lt", task: "Užrašyk mane pas šeimos gydytoją rytoj 15:00.", when: "rytoj 15:00", ask: "Norėčiau užsirašyti pas šeimos gydytoją rytoj 15:00.", fee: "Vizitas kainuoja 800. Ar tinka?", ok: "Taip, 800 tinka. Numeris 0912345678.", booked: "Jūs užregistruotas rytoj 15:00. Viso gero.", phone: "Koks telefono numeris?" },
    Call { code: "nan", task: "共我約明仔載15:00看家庭醫生。", when: "明仔載15:00", ask: "我想預約明天15:00看家醫科。", fee: "掛號費800元，可以嗎？", ok: "可以，800元沒問題。電話是0912345678。", booked: "好的，已經幫您掛好明天15:00。再見。", phone: "請問電話幾號？" },
];

/// Their words for a day that the list of day words does not read yet: Hebrew with "ל"
/// joined on before the word, the day after tomorrow in Punjabi and in Cantonese. Nothing
/// tells then that the day is another one. (For the list of day words, which is not kept here.)
const THEIRS_UNREAD: &[(&str, &str)] = &[("he", "היום"), ("he", "מחרתיים"), ("pa", "ਪਰਸੋਂ"), ("yue", "後日")];

/// The errand's own day does not read in these (Taiwanese "明仔載"): whether theirs is
/// another one nobody can tell. Their words go into the line, and no entry is made for a
/// date that is not the day they said.
const ERRAND_DAY_UNREAD: &[&str] = &["nan"];

/// The nine languages, Arabic, Cantonese, Taiwanese, Punjabi and seven more: booked for
/// the day asked for it is done with its entry; booked for today or for the day after, where
/// tomorrow was asked for, it is never done and has no entry, with their words for the day
/// in the line and no date made of them. With the record and without.
#[test]
fn by_record_another_day_is_never_done_in_any_language() {
    let entry = "2027-01-12T15:00:00+08:00";
    let mut wrong: Vec<String> = Vec::new();
    for c in CALLS.iter().chain(MORE_CALLS) {
        let (_, tomorrow, today, after) = DAYS.iter().find(|d| d.0 == c.code).unwrap_or_else(|| panic!("no days for {}", c.code));
        assert!(c.booked.contains(tomorrow), "{}: {}", c.code, c.booked);
        let errand_unread = ERRAND_DAY_UNREAD.contains(&c.code);
        for record in [true, false] {
            let with = |pack: Value| {
                let mut pack = pack;
                if !record {
                    pack["consent"] = Value::Null;
                }
                ruled(&pack)
            };
            let r = with(made(c, false, None, None));
            // An errand whose day does not read is not "as asked", and with no record of the
            // owner's yes it waits for one: as before, and not what is looked at here.
            let asked_for = (text(&r, "outcome"), text(&r, "event")) == ("done", entry) && !text(&r, "summary").contains("Not the time you asked for");
            if !asked_for && (record || !errand_unread) {
                wrong.push(format!("{}, record {record}: booked for the day asked for is not done with its entry: {r}", c.code));
            }
            if errand_unread && !text(&r, "summary").contains(c.booked.trim_end_matches(['.', '。'])) {
                wrong.push(format!("{}, record {record}: their words for the day are not in the line: {r}", c.code));
            }
            for other in [today, after] {
                let theirs = c.booked.replace(tomorrow, other);
                let r = with(saying(made(c, false, None, None), c.booked, &theirs));
                let summary = text(&r, "summary");
                let told = summary.contains(theirs.trim_end_matches(['.', '。']));
                if errand_unread {
                    let entered = text(&r, "outcome") == "done" && (!r["event"].is_null() || !text(&r, "details").contains("Not added to your calendar"));
                    if entered || !told || summary.contains("2027-01-1") {
                        wrong.push(format!("{}, record {record}, {other}: an entry, or their words are not in the line: {r}", c.code));
                    }
                    continue;
                }
                let caught = text(&r, "outcome") != "done" && r["event"].is_null() && told && summary.contains("Not the time you asked for (“");
                if caught == THEIRS_UNREAD.contains(&(c.code, *other)) {
                    wrong.push(format!("{}, record {record}, {other}: another day told in their words and never done: {caught}: {r}", c.code));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}
