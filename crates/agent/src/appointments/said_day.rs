// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tomorrow" as a caller says it, and the date that is. The model counts it from
//! the UTC day now and then, whatever date it was given, so the program works the
//! date out as well and compares.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};

use crate::urgency::{fold_compact, fold_spaced};

mod aside;

use aside::Of;

/// The values of the `day_said` parameter, and how many days on each is.
pub(super) const VALUES: [(&str, i64); 3] = [("today", 0), ("tomorrow", 1), ("day_after_tomorrow", 2)];
/// The caller named a weekday or a date.
pub(super) const OTHER: &str = "other";

/// `days` on from today, in words for the model.
pub(super) fn in_words(days: i64) -> Option<&'static str> {
    ["today", "tomorrow", "the day after tomorrow", "in three days"].get(usize::try_from(days).ok()?).copied()
}

/// Words with a space or a mark around them, folded; the longer ones first: what is
/// found is cut out. "Mañana" and "morgen" are a morning as well ([`is_morning`]).
const SPACED: &[(i64, &[&str])] = &[
    (
        2,
        &[
            "the day after tomorrow", "day after tomorrow", "pasado mañana", "après-demain", "übermorgen", "uebermorgen", "depois de amanhã", "dopodomani", "overmorgen", "i overmorgen", "i övermorgon",
            "ngày kia", "ngày mốt", "lusa", "pojutrze", "послезавтра", "післязавтра", "بعد بكرة", "بعد بكره", "بعد بكرا", "بعد غد", "بعد الغد", "परसों", "μεθαύριο", "מחרתיים", "پس فردا",
        ],
    ),
    (
        1,
        &[
            "tomorrow", "mañana", "demain", "morgen", "amanhã", "domani", "imorgon", "i morgon", "ngày mai", "sáng mai", "trưa mai", "chiều mai", "tối mai", "besok", "esok", "jutro", "завтра", "yarın",
            "بكرة", "بكره", "بكرا", "لبكرة", "لبكره", "لبكرا", "غدا", "غدًا", "الغد", "للغد", "لغد", "कल", "αύριο", "מחר", "فردا", "holnap", "huomenna",
        ],
    ),
    (
        0,
        &[
            "today", "tonight", "hoy", "esta tarde", "esta noche", "aujourd'hui", "ce soir", "cet après-midi", "heute", "hoje", "oggi", "stasera", "vandaag", "vanavond", "idag", "i dag", "hôm nay",
            "sáng nay", "trưa nay", "chiều nay", "tối nay", "hari ini", "malam ini", "nanti malam", "dzisiaj", "dziś", "сегодня", "сьогодні", "bugün", "اليوم", "النهارده", "الليلة", "आज", "σήμερα", "היום", "امروز",
        ],
    ),
];

/// Scripts without spaces, and Korean, whose words take endings.
const GLUED: &[(i64, &[&str])] = &[
    (3, &["大後天", "しあさって", "明々後日", "글피"]),
    (2, &["後天", "明後日", "あさって", "내일모레", "모레", "มะรืน"]),
    (1, &["明天", "明日", "明早", "明晚", "明朝", "明晩", "明兒", "聽日", "あした", "내일", "พรุ่งนี้"]),
    (0, &["今天", "今日", "本日", "今早", "今晚", "今晩", "今夜", "오늘", "วันนี้", "คืนนี้"]),
];

/// Holds one of the words and speaks of no day.
const NO_DAY: &[&str] = &[
    "how are you today", "how are you doing today", "are you doing today", "how is it going today", "how's it going today", "cómo está hoy", "cómo estás hoy", "wie geht es ihnen heute", "以後天天", "今後天天",
    "that's all for today", "that is all for today", "that's it for today", "eso es todo por hoy", "eso es todo para hoy", "c'est tout pour aujourd'hui", "das war's für heute", "das wäre alles für heute", "é só isso por hoje", "é tudo por hoje", "itu saja hari ini", "itu saja untuk hari ini", "hôm nay thế thôi",
    "今天就這樣", "今天先這樣", "今日はこれで", "오늘은 이만", "오늘은 여기까지", "วันนี้แค่นี้",
];

/// Another week, month or year: more than a day counted from today.
const LONGER_SPACED: &[&str] = &[
    "next week", "next month", "next year", "próxima semana", "semana que viene", "próximo mes", "mes que viene", "semaine prochaine", "mois prochain", "nächste woche", "nächster woche", "nächsten monat",
    "semana que vem", "próxima semana", "mês que vem", "settimana prossima", "prossima settimana", "volgende week", "tuần sau", "tuần tới", "tháng sau", "tháng tới", "minggu depan", "bulan depan", "الأسبوع القادم", "الأسبوع الجاي",
];
const LONGER_GLUED: &[&str] = &[
    "下週", "下禮拜", "下個禮拜", "下星期", "下個星期", "下下", "下個月", "明年", "来週", "再来週", "来月", "다음 주", "다다음 주", "다음 달", "สัปดาห์หน้า", "อาทิตย์หน้า", "เดือนหน้า",
];

/// Before "mañana" it is the morning: "por la mañana".
const BEFORE_MANANA: &[&str] = &["la", "esta", "una", "cada", "las", "toda", "buena", "media", "plena"];
/// The same before "morgen": "am Morgen", "guten Morgen", "heute Morgen".
const BEFORE_MORGEN: &[&str] = &[
    "guten", "goten", "gute", "am", "jeden", "jedem", "diesen", "diesem", "den", "der", "dem", "vom", "zum", "heute", "gestern", "goede", "goeie", "god", "montag", "dienstag", "mittwoch", "donnerstag", "freitag", "samstag", "sonntag",
];

fn is_morning(word: &str, before: Option<&&str>) -> bool {
    match word {
        "manana" => before.is_some_and(|b| BEFORE_MANANA.contains(b)),
        "morgen" => before.is_some_and(|b| BEFORE_MORGEN.contains(b)),
        _ => false,
    }
}

/// "Morgen!" and 「今日は、」 at the beginning say hello.
fn without_greeting(text: &str) -> &str {
    let text = text.trim_start();
    if text.get(..7).is_some_and(|w| w.eq_ignore_ascii_case("morgen!") || w.eq_ignore_ascii_case("morgen.")) {
        return &text[7..];
    }
    match text.strip_prefix("今日は") {
        Some(rest) if rest.is_empty() || rest.starts_with(['、', '。', '，', ',', '.', '！', '!', ' ']) => rest,
        _ => text,
    }
}

/// Speech-to-text often leaves the mark after a question out.
const ASKS_END: &[&str] = &["嗎", "吗", "呢", "ですか", "ますか", "ませんか", "でしょうか", "까요", "나요", "ไหม", "มั้ย"];

/// What stands between two commas or full stops, not the one of "a.m." or of "10.30".
fn clauses(text: &str) -> Vec<&str> {
    let (mut out, mut start) = (Vec::new(), 0);
    for (i, c) in text.char_indices() {
        let end = i + c.len_utf8();
        let mark = match c {
            '.' => {
                let word = text[start..i].chars().rev().take_while(|c| c.is_alphanumeric()).count();
                word > 1 && !text[end..].starts_with(char::is_alphanumeric)
            }
            _ => ['!', '?', '。', '！', '？', '؟', ',', '，', '、', '،', ';', '；', '…', '\n'].contains(&c),
        };
        if mark || ASKS_END.iter().any(|w| text[start..end].ends_with(w)) {
            out.push(&text[start..end]);
            start = end;
        }
    }
    out.push(&text[start..]);
    out.retain(|c| c.chars().any(char::is_alphanumeric));
    out
}

/// The days `text` names that way, counted on from today, and what each is said of.
fn mentions(text: &str) -> Vec<(i64, Of)> {
    let mut out = Vec::new();
    let mut last = String::new();
    for clause in clauses(without_greeting(text)) {
        let mut spaced = fold_spaced(clause);
        let mut compact = fold_compact(clause);
        for w in NO_DAY {
            spaced = spaced.replace(&fold_spaced(w), " | ");
            if !w.is_ascii() {
                compact = compact.replace(&fold_compact(w), "|");
            }
        }
        // Two days in one breath: each has the words up to the other, and an hour between
        // them is that of the first.
        let hour = |alone: bool, taken: bool, words: &str, after: &str| aside::has_hour(match (alone, taken) {
            (true, _) => clause,
            (_, true) => after,
            _ => words,
        });

        let list: Vec<&str> = spaced.split_whitespace().collect();
        let mut found: Vec<(usize, usize, i64)> = Vec::new();
        for (days, words) in SPACED {
            for w in *words {
                let phrase = fold_spaced(w);
                let phrase: Vec<&str> = phrase.split_whitespace().collect();
                for from in 0..list.len() {
                    let to = from + phrase.len();
                    let before = from.checked_sub(1).map_or(last.as_str(), |b| list[b]);
                    let morning = phrase.len() == 1 && is_morning(phrase[0], Some(&before));
                    if list[from..].starts_with(&phrase) && !morning && !found.iter().any(|(a, b, _)| from < *b && *a < to) {
                        found.push((from, to, *days));
                    }
                }
            }
        }
        found.sort_unstable();
        let mut taken = false;
        for (n, (from, to, days)) in found.iter().enumerate() {
            let start = n.checked_sub(1).map_or(0, |n| found[n].1);
            let end = found.get(n + 1).map_or(list.len(), |next| next.0);
            let after = list[*to..end].join(" ");
            let hour = hour(found.len() == 1, taken, &list[start..end].join(" "), &after);
            taken = aside::has_hour(&after);
            out.push((*days, aside::in_words(&list[start..end], from - start, to - start, *days, hour)));
        }
        last = list.last().map(|w| w.to_string()).unwrap_or(last);

        let mut found: Vec<(usize, usize, i64)> = Vec::new();
        let mut rest = compact.clone();
        for (days, words) in GLUED {
            for w in *words {
                let word = fold_compact(w);
                while let Some(from) = rest.find(&word) {
                    let to = from + word.len();
                    rest.replace_range(from..to, &"|".repeat(word.len()));
                    found.push((from, to, *days));
                }
            }
        }
        found.sort_unstable();
        let mut taken = false;
        for (n, (from, to, days)) in found.iter().enumerate() {
            let start = n.checked_sub(1).map_or(0, |n| found[n].1);
            let end = found.get(n + 1).map_or(compact.len(), |next| next.0);
            let after = &compact[*to..end];
            let hour = hour(found.len() == 1, taken, &compact[start..end], after);
            taken = aside::has_hour(after);
            out.push((*days, aside::in_glued(&compact[start..*from], &compact[*to..end], *days, hour)));
        }
    }
    out
}

/// How many days on from today the days are that `text` names that way, each once;
/// without those that only say when they call.
fn days_named(text: &str) -> Vec<i64> {
    let mut out: Vec<i64> = mentions(text).into_iter().filter(|(_, of)| *of != Of::Else).map(|(days, _)| days).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The same, and only the one they want where one alone has an hour, or is booked or moved
/// to, and the others are said of something else: "tomorrow at ten, I'm just letting you
/// know today". Two they may be weighing against each other stay two.
fn days_wanted(text: &str) -> Vec<i64> {
    let list = mentions(text);
    let of = |wanted: fn(&Of) -> bool| list.iter().filter(|(_, of)| wanted(of)).map(|(days, _)| *days).collect::<Vec<i64>>();
    let firm = of(|of| matches!(of, Of::Time | Of::Goal));
    match firm.first() {
        Some(day) if firm.iter().chain(&of(|of| matches!(of, Of::Open | Of::Either))).all(|d| d == day) => vec![*day],
        _ => days_named(text),
    }
}

/// The day [`day_in`] finds in `text` may be of something else: "I have to ask my husband
/// tomorrow", "how late are you open today?".
pub(super) fn in_passing(text: &str) -> bool {
    let list = mentions(text);
    list.iter().any(|(_, of)| matches!(of, Of::Unclear | Of::Either)) && !list.iter().any(|(_, of)| matches!(of, Of::Time | Of::Goal | Of::Open))
}

/// `text` names a weekday, a date or a day they may want: more than "next week".
pub(super) fn names_a_day(text: &str, today: NaiveDate) -> bool {
    mentions(text).iter().any(|(_, of)| matches!(of, Of::Time | Of::Goal | Of::Open)) || names_another(text, None, today)
}

/// It names more than one of them, whichever [`day_in`] takes.
pub(super) fn names_several(text: &str) -> bool {
    days_named(text).len() > 1
}

/// "Còn bàn không", "đóng cửa chưa": the no at the end of a clause asks in Vietnamese.
pub(super) fn asks_with_no(clause: &str) -> bool {
    let low = clause.to_lowercase();
    let mut words: Vec<&str> = low.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    while words.last().is_some_and(|w| ["ạ", "vậy", "em", "anh", "chị", "bạn", "nhỉ", "hả"].contains(w)) {
        words.pop();
    }
    match words.pop() {
        Some("chưa") => true,
        Some("không") => words.iter().any(|w| ["còn", "có", "được"].contains(w)),
        _ => false,
    }
}

/// "Can we make it tomorrow?": the day is where they want it moved to.
pub(super) fn moves_there(clause: &str) -> bool {
    // "Đổi sang", and not "không đổi sang".
    let moves = |clause: &str| {
        let spaced = fold_spaced(clause);
        let list: Vec<&str> = spaced.split_whitespace().collect();
        let at = list.windows(2).position(|w| ["doi", "chuyen"].contains(&w[0]) && ["sang", "qua"].contains(&w[1]));
        at.is_some_and(|i| i == 0 || !["khong", "dung", "chua"].contains(&list[i - 1]))
    };
    mentions(clause).iter().any(|(_, of)| *of == Of::Goal) && (crate::booking::speaks_of_moving(clause) || moves(clause))
}

/// Monday first: the languages Bageo speaks beside those [`crate::booking`] knows.
const WEEKDAYS: [&[&str]; 7] = [
    &["วันจันทร์", "thứ hai", "senin", "الاثنين"],
    &["วันอังคาร", "thứ ba", "selasa", "الثلاثاء"],
    &["วันพุธ", "thứ tư", "rabu", "الأربعاء"],
    &["วันพฤหัส", "thứ năm", "kamis", "الخميس"],
    &["วันศุกร์", "thứ sáu", "jumat", "الجمعة"],
    &["วันเสาร์", "thứ bảy", "sabtu", "السبت"],
    &["วันอาทิตย์", "chủ nhật", "hari minggu", "الأحد"],
];

/// The weekdays, Monday 0, and the days of a month `text` names in those languages.
fn named_there(text: &str) -> (Vec<u32>, Vec<u32>) {
    // "Lần thứ hai" is the second time.
    let (spaced, compact, lower) = (fold_spaced(text), fold_compact(text), text.to_lowercase().replace("lần thứ", " "));
    let says = |w: &str| match w.chars().next() {
        Some('\u{0E00}'..='\u{0E7F}') => compact.contains(&fold_compact(w)),
        // "Thứ sáu" and "thứ sau" fold to the same.
        Some('t' | 'c') => lower.contains(w),
        _ => spaced.contains(&fold_spaced(w)),
    };
    let weekdays: Vec<u32> = (0..7).zip(WEEKDAYS).filter(|(_, words)| words.iter().any(|w| says(w))).map(|(d, _)| d).collect();
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let beside = list.windows(2).filter(|w| ["ngay", "mung", "tanggal", "tgl", "يوم"].contains(&w[0])).map(|w| w[1].to_string());
    let thai = fold_compact("ที่");
    let of_a_day = |i: usize| !weekdays.is_empty() || compact[..i].ends_with("วัน");
    let after = compact.match_indices(thai.as_str()).filter(|(i, _)| of_a_day(*i)).map(|(i, w)| compact[i + w.len()..].chars().take_while(char::is_ascii_digit).collect::<String>());
    let days: Vec<u32> = beside.chain(after).filter_map(|n| n.parse().ok()).filter(|n| (1..=31).contains(n)).collect();
    (weekdays, days)
}

/// `text` names `day` by its weekday or its date.
pub(super) fn names(text: &str, day: NaiveDate) -> bool {
    let at = |d: NaiveDate| d.and_time(NaiveTime::MIN);
    let (weekdays, days) = named_there(text);
    weekdays.contains(&day.weekday().num_days_from_monday()) || days.contains(&day.day()) || crate::booking::speaks_of(text, at(day), &[at(day + Duration::days(1))])
}

fn names_longer(text: &str) -> bool {
    let (spaced, compact) = (fold_spaced(text), fold_compact(text));
    LONGER_SPACED.iter().any(|w| spaced.contains(&fold_spaced(w))) || LONGER_GLUED.iter().any(|w| compact.contains(&fold_compact(w)))
}

/// `text` names a weekday or a day of the month, and it is not that of `day`.
/// Languages whose days are not known hear nothing here.
fn names_another(text: &str, day: Option<NaiveDate>, near: NaiveDate) -> bool {
    let at = |d: NaiveDate| d.and_time(NaiveTime::MIN);
    let (weekdays, days) = named_there(text);
    if weekdays.iter().any(|w| day.is_none_or(|day| day.weekday().num_days_from_monday() != *w)) || days.iter().any(|n| day.is_none_or(|day| day.day() != *n)) {
        return true;
    }
    (0..40).map(|n| near + Duration::days(n)).any(|d| {
        // The hour is the same in all of them, so that it says nothing.
        let mut others = vec![at(d + Duration::days(1))];
        others.extend(day.map(at));
        !day.is_some_and(|day| day.day() == d.day() && day.weekday() == d.weekday()) && crate::booking::speaks_of(text, at(d), &others)
    })
}

/// What a turn says of the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    /// Nothing.
    Nothing,
    /// One day, counted from today: this date.
    Counted(i64, NaiveDate),
    /// A weekday or a date, several days, or what does not fit together.
    Otherwise,
}

/// `today`: the date when it was said.
pub(super) fn day_in(text: &str, today: NaiveDate) -> Said {
    let days = days_wanted(text);
    match days[..] {
        [] if names_longer(text) || names_another(text, None, today) => Said::Otherwise,
        [] => Said::Nothing,
        [n] => {
            let day = today + Duration::days(n);
            if names_longer(text) || names_another(text, Some(day), today) { Said::Otherwise } else { Said::Counted(n, day) }
        }
        _ => Said::Otherwise,
    }
}

/// `text` names `day` as one counted from `today`, and no other one that way.
pub(super) fn names_as(text: &str, day: NaiveDate, today: NaiveDate) -> bool {
    matches!(days_named(text)[..], [n] if today + Duration::days(n) == day)
}

/// The dates `value` of the parameter may stand for. `began`: when the call did. On a
/// call that went on over midnight it may have been said the day before.
pub(super) fn dates_of(value: &str, now: NaiveDateTime, began: Option<NaiveDateTime>) -> Option<(i64, Vec<NaiveDate>)> {
    let value = value.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    let (_, days) = VALUES.iter().find(|(v, _)| *v == value)?;
    let mut dates = vec![now.date() + Duration::days(*days)];
    if began.is_some_and(|b| b.date() < now.date()) {
        dates.push(dates[0] - Duration::days(1));
    }
    Some((*days, dates))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    /// The two calls it went wrong on were in Spanish and German, where "tomorrow" is
    /// the word for the morning too.
    #[test]
    fn tomorrow_is_the_day_after_today_in_many_languages() {
        // A Tuesday.
        let today = date(2026, 12, 29);
        for said in [
            "¿podríamos reservar mesa para mañana a las 10? Muchas gracias por todo.", "Mañana por la mañana, a las diez", "Könnten Sie einen Tisch für morgen um 10 Uhr vormerken?", "Morgen früh um zehn", "Morgen Abend",
            "明天早上十點可以嗎", "明天上午10点", "明日の午前10時に予約したいのですが", "あしたの十時", "내일 오전 10시에 예약할게요", "내일로 해 주세요", "Tomorrow at ten, please", "Demain à 10 heures", "Amanhã às 10h, pode ser?", "Amanhã de manhã",
            "Domani alle dieci", "Morgenochtend? Nee, morgen om tien uur", "Завтра в десять", "Ngày mai 10 giờ", "Besok jam 10", "بكرة الساعة عشرة", "غدا الساعة العاشرة", "พรุ่งนี้สิบโมง", "कल दस बजे", "Yarın saat onda", "Jutro o dziesiątej",
            "mañana miércoles a las 10", "tomorrow, Wednesday the 30th", "明天禮拜三", "明日30日",
        ] {
            assert_eq!(day_in(said, today), Said::Counted(1, date(2026, 12, 30)), "{said}");
        }
        for (said, days) in [
            ("pasado mañana a las 10", 2), ("übermorgen um zehn", 2), ("後天早上", 2), ("大後天早上", 3), ("明後日の10時", 2), ("모레 열 시", 2), ("après-demain", 2), ("depois de amanhã", 2), ("the day after tomorrow", 2), ("послезавтра", 2),
            ("今天下午三點", 0), ("今日の3時", 0), ("heute Morgen um elf", 0), ("hoy a las tres", 0), ("aujourd'hui à 15 heures", 0), ("오늘 세 시", 0), ("tonight at eight", 0),
        ] {
            assert_eq!(day_in(said, today), Said::Counted(days, today + Duration::days(days)), "{said}");
        }
    }

    #[test]
    fn a_morning_a_greeting_and_a_weekday_are_no_tomorrow() {
        let today = date(2026, 12, 29);
        for said in ["a las diez de la mañana", "Guten Morgen, ich hätte gern einen Termin", "Morgen! Ich hätte gern einen Termin", "am Morgen", "今日は、予約したいんですけど", "Hi, how are you today?", "十點", "at ten", "我叫陳小美", ""] {
            assert_eq!(day_in(said, today), Said::Nothing, "{said}");
        }
        for said in [
            "el lunes por la mañana", "Montag Morgen", "Freitag um zehn", "週五十點", "金曜日の10時", "금요일 10시", "Friday at ten", "vendredi à 10 h", "sexta-feira às 10h", "1月5號", "le 5 à 10 heures", "next week", "下禮拜",
            // Several, or a weekday tomorrow is not.
            "today or tomorrow", "明天不行，後天可以嗎", "tomorrow, Friday", "明天禮拜五",
        ] {
            assert_eq!(day_in(said, today), Said::Otherwise, "{said}");
        }
    }

    /// When they call is no day they want.
    #[test]
    fn calling_today_or_again_tomorrow_names_no_day() {
        let today = date(2026, 12, 29);
        let mut wrong = Vec::new();
        for said in [
            "你好，我今天打來是想預約剪頭髮。", "那我明天再打來跟你說人數。", "我明天早上十點再打給你", "你好，我今天打来是想预约", "那我明天再打电话来", "Hi, I'm calling today to book a haircut.", "I'll call again tomorrow with the headcount.", "Tomorrow I'll call you back",
            "今日は予約したくてお電話しました。", "明日また電話します。", "今日はどうもありがとうございました。", "오늘 전화드린 건 예약 때문인데요.", "내일 다시 전화드릴게요.", "Hola, llamo hoy para reservar.", "Mañana vuelvo a llamar.", "Bonjour, j'appelle aujourd'hui pour réserver.", "Je vous rappelle demain.",
            "Ich rufe heute an, um etwas zu fragen", "Ich melde mich morgen noch mal.", "Estou ligando hoje para marcar.", "Amanhã eu ligo de novo.", "วันนี้โทรมาจองคิวครับ", "พรุ่งนี้จะโทรมาใหม่ครับ", "เดี๋ยวโทรกลับพรุ่งนี้", "Hôm nay tôi gọi để đặt lịch.", "Ngày mai tôi gọi lại.", "Hari ini saya telepon untuk booking.", "Besok saya telepon lagi.",
            "بتصل النهارده علشان أحجز", "هتصل بكرة تاني",
            // Thanks for today, and a goodbye.
            "今天謝謝你", "謝謝你今天的幫忙", "Thanks for your help today.", "Thank you for today", "Gracias por todo hoy.", "Merci pour votre aide aujourd'hui.", "Danke für Ihre Hilfe heute.", "Obrigado pela ajuda hoje.", "That's all for today, thanks.",
        ] {
            if day_in(said, today) != Said::Nothing {
                wrong.push(format!("{said}: {:?}", mentions(said)));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        // Beside it, the day they want.
        for said in ["我今天打來想約明天十點", "I'm calling today to book for tomorrow at ten", "謝謝你今天幫忙，那就明天十點"] {
            assert_eq!(day_in(said, today), Said::Counted(1, date(2026, 12, 30)), "{said}");
        }
    }

    /// It may be the day they want, and there may be one that was settled.
    #[test]
    fn a_day_of_something_else_is_said_in_passing() {
        let mut wrong = Vec::new();
        for said in [
            "請問你們今天開到幾點？", "你們今天開到九點嗎", "你们今天营业到几点", "我明天要先跟我先生確認一下。", "我今天是幫我媽約的", "How late are you open today?", "Are you open until nine today?", "I have to ask my husband tomorrow first.", "今日は何時まで営業していますか。", "明日は主人に聞いてみます。", "오늘 몇 시까지 하세요?", "내일 남편한테 물어볼게요.",
            "¿Hasta qué hora abren hoy?", "Mañana tengo que hablar con mi marido.", "Vous êtes ouverts jusqu'à quelle heure aujourd'hui ?", "Demain je dois en parler à mon mari.", "Bis wann haben Sie heute geöffnet?", "Morgen muss ich erst meinen Mann fragen.", "Até que horas vocês abrem hoje?", "Amanhã preciso falar com meu marido.",
            "วันนี้เปิดถึงกี่โมงครับ", "พรุ่งนี้ต้องถามสามีก่อน", "Hôm nay bên mình mở cửa đến mấy giờ?", "Ngày mai tôi phải hỏi chồng trước.", "Hari ini buka sampai jam berapa?", "Besok saya harus tanya suami dulu.", "فاتحين النهارده لحد الساعة كام؟", "بكرة لازم أسأل جوزي الأول",
        ] {
            if !in_passing(said) {
                wrong.push(format!("{said}: {:?}", mentions(said)));
            }
        }
        for said in [
            "明天", "明天早上十點可以嗎", "還是明天好了", "那明天呢？", "改到明天", "幫我改到明天", "明天比較方便", "我想約明天", "改成明天可以嗎", "Tomorrow", "Tomorrow, please.", "Could we make it tomorrow instead?", "Tomorrow works better.", "Can I come tomorrow?", "How about tomorrow?", "Do you have anything open tomorrow at ten?",
            "明日にしてください", "やっぱり明日でお願いします", "明日は空いていますか", "내일로 바꿔 주세요", "내일은 어때요?", "내일 돼요?", "Mejor mañana.", "¿Puede ser mañana?", "Cámbiela a mañana", "Plutôt demain.", "Demain c'est possible ?", "Lieber morgen.", "Geht es auch morgen?", "Verschieben Sie es auf morgen", "Melhor amanhã.", "Pode ser amanhã?",
            "Mude para amanhã", "เปลี่ยนเป็นพรุ่งนี้", "พรุ่งนี้ได้ไหมครับ", "Đổi sang ngày mai", "Ngày mai được không?", "Pindah ke besok saja", "Besok bisa?", "خليها بكرة", "بكرة ينفع؟", "غير الموعد لبكرة",
            // Nothing here knows these.
            "Завтра мне надо спросить мужа", "Domani devo chiedere a mio marito",
        ] {
            if in_passing(said) || !matches!(day_in(said, date(2026, 12, 29)), Said::Counted(..)) {
                wrong.push(format!("{said}: {:?}", mentions(said)));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn weekdays_and_dates_are_known_in_the_languages_beside_the_core_ones() {
        // The first of January 2027 is a Friday.
        let friday = date(2027, 1, 1);
        for said in ["วันศุกร์ 10 โมง", "วันที่ 1 มกราคม", "thứ sáu lúc 10 giờ", "ngày 1 tháng 1", "hari Jumat jam 10", "tanggal 1 Januari", "يوم الجمعة الساعة عشرة", "Friday at ten", "週五十點", "1月1號"] {
            assert!(names(said, friday) && !names(said, date(2027, 1, 6)), "{said}");
            assert_eq!(day_in(said, date(2026, 12, 29)), Said::Otherwise, "{said}");
        }
        for said in ["lần thứ hai tôi gọi", "tháng sau", "minggu ini", "10 โมงได้ไหม", "Ngày mai 10 giờ"] {
            assert!((0..7).all(|n| !names(said, friday + Duration::days(n))), "{said}");
        }
    }

    #[test]
    fn of_several_days_the_one_with_an_hour_is_meant() {
        let today = date(2026, 12, 29);
        for said in [
            "明天早上十點可以嗎，今天先跟你說一聲", "明日の10時に。今日は先にお伝えしておきます", "tomorrow at ten, just letting you know today", "내일 10시요. 오늘은 미리 말씀드리는 거예요", "mañana a las diez, hoy solo le aviso", "demain à dix heures, aujourd'hui je vous préviens juste", "demain à 10 heures, aujourd'hui je vous préviens juste",
            "morgen um zehn, heute sage ich nur kurz Bescheid", "amanhã às dez, hoje só estou avisando", "พรุ่งนี้ 10 โมงครับ วันนี้แจ้งไว้ก่อน", "ngày mai lúc 10 giờ, hôm nay tôi báo trước thôi", "besok jam 10, hari ini saya cuma memberi tahu dulu", "بكرة الساعة 10، النهارده بس ببلغكم بدري",
        ] {
            assert!(day_in(said, today) == Said::Counted(1, date(2026, 12, 30)) && !in_passing(said), "{said}: {:?}", mentions(said));
        }
        for said in ["明天十點或今天", "tomorrow at ten or today", "tomorrow at ten, or some time later today if that is easier", "mañana a las diez u hoy", "demain, aujourd'hui je vous préviens juste", "завтра в десять, сегодня я просто предупреждаю"] {
            assert_eq!(day_in(said, today), Said::Otherwise, "{said}: {:?}", mentions(said));
        }
        for (said, asks) in [("Hôm nay còn bàn không", true), ("Ngày mai 10 giờ được không ạ", true), ("Hôm nay đóng cửa chưa", true), ("Ngày mai không được", false), ("Hôm nay thì không", false), ("tomorrow, no", false)] {
            assert_eq!(asks_with_no(said), asks, "{said}");
        }
    }

    /// The end of a month, of a February and of a year.
    #[test]
    fn tomorrow_goes_over_the_end_of_a_month_and_of_a_year() {
        for (today, next) in [
            (date(2026, 12, 31), date(2027, 1, 1)), (date(2027, 1, 31), date(2027, 2, 1)), (date(2027, 2, 28), date(2027, 3, 1)), (date(2028, 2, 28), date(2028, 2, 29)), (date(2027, 4, 30), date(2027, 5, 1)),
        ] {
            for said in ["mañana a las 10", "morgen um 10 Uhr", "明天十點", "明日10時", "내일 10시", "tomorrow at 10", "demain à 10 h", "amanhã às 10"] {
                assert_eq!(day_in(said, today), Said::Counted(1, next), "{today} {said}");
            }
        }
    }

    #[test]
    fn the_parameter_is_counted_from_the_day_of_the_call() {
        let now = date(2026, 12, 31).and_hms_opt(23, 50, 0).unwrap();
        assert_eq!(dates_of("tomorrow", now, Some(now)), Some((1, vec![date(2027, 1, 1)])));
        assert_eq!(dates_of("Day after tomorrow", now, None), Some((2, vec![date(2027, 1, 2)])));
        assert_eq!((dates_of(OTHER, now, None), dates_of("", now, None)), (None, None));
        // Said before midnight, worked out after it: either may be meant.
        let after = now + Duration::minutes(15);
        assert_eq!(dates_of("tomorrow", after, Some(now)), Some((1, vec![date(2027, 1, 2), date(2027, 1, 1)])));
        assert_eq!(dates_of("tomorrow", after, Some(after)), Some((1, vec![date(2027, 1, 2)])));
    }
}
