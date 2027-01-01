// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tomorrow" as a caller says it, and the date that is. The model counts it from
//! the UTC day now and then, whatever date it was given, so the program works the
//! date out as well and compares.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};

use crate::urgency::{fold_compact, fold_spaced};

mod aside;
mod part;

pub(crate) use part::{names_part, not_in_part, outside_part};
use aside::Of;
pub(super) use aside::has_hour;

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

/// The day they have been speaking of: an hour beside it is an hour of that one.
const THAT_DAY: &[&str] = &[
    "that same day", "that day", "the same day", "same day", "ese mismo día", "ese día", "el mismo día", "aquel día", "ce jour-là", "ce même jour", "le même jour", "ce jour", "dem Tag", "diesem Tag", "am selben Tag", "nesse mesmo dia", "nesse dia", "no mesmo dia", "esse dia", "hôm đó", "ngày đó", "bữa đó", "hôm ấy", "hari itu",
    "اليوم ده", "اليوم دا", "ذلك اليوم", "نفس اليوم", "هداك اليوم",
];
const THAT_DAY_GLUED: &[&str] = &["那一天", "那天", "當天", "その日", "同じ日", "当日", "그날", "같은날", "วันนั้น", "วันเดียวกัน"];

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
    let all = clauses(without_greeting(text));
    for (c, clause) in all.iter().copied().enumerate() {
        let next = all.get(c + 1).copied().unwrap_or_default();
        let elsewhere = || all.iter().enumerate().any(|(i, other)| (i != c && aside::has_hour(other)) || (i > c && aside::has_part(other)));
        let mut spaced = fold_spaced(clause);
        let mut compact = fold_compact(clause);
        // "Cet après-midi-là" is of the day they have been speaking of. Folded, its "là"
        // is the "la" of "cet après-midi la table".
        let low = clause.to_lowercase();
        for (said, folded) in [("midi-là", "cet après-midi là"), ("midi là", "cet après-midi là"), ("soir-là", "ce soir là"), ("soir là", "ce soir là")] {
            if low.contains(said) {
                spaced = spaced.replace(&fold_spaced(folded), &fold_spaced("ce jour-là"));
            }
        }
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
        // None: "that day".
        let mut found: Vec<(usize, usize, Option<i64>)> = Vec::new();
        for (days, words) in std::iter::once((None, THAT_DAY)).chain(SPACED.iter().map(|(days, words)| (Some(*days), *words))) {
            for w in words {
                let phrase = fold_spaced(w);
                let phrase: Vec<&str> = phrase.split_whitespace().collect();
                for from in 0..list.len() {
                    let to = from + phrase.len();
                    let before = from.checked_sub(1).map_or(last.as_str(), |b| list[b]);
                    let morning = phrase.len() == 1 && is_morning(phrase[0], Some(&before));
                    if list[from..].starts_with(&phrase) && !morning && !found.iter().any(|(a, b, _)| from < *b && *a < to) {
                        found.push((from, to, days));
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
            let Some(days) = *days else { continue };
            let mut of = aside::in_words(&list[start..end], from - start, to - start, days, hour);
            if days == 0 && !hour && !matches!(of, Of::Goal | Of::Else) && aside::wants_to_book(&list[start..end], from - start, to - start, &found.get(n + 1).map_or_else(|| fold_spaced(next), |day| list[day.1..].join(" "))) {
                of = Of::Wish(elsewhere());
            }
            out.push((days, of));
        }
        last = list.last().map(|w| w.to_string()).unwrap_or(last);

        let mut found: Vec<(usize, usize, Option<i64>)> = Vec::new();
        let mut rest = compact.clone();
        for (days, words) in std::iter::once((None, THAT_DAY_GLUED)).chain(GLUED.iter().map(|(days, words)| (Some(*days), *words))) {
            for w in words {
                let word = fold_compact(w);
                while let Some(from) = rest.find(&word) {
                    let to = from + word.len();
                    rest.replace_range(from..to, &"|".repeat(word.len()));
                    found.push((from, to, days));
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
            let Some(days) = *days else { continue };
            let before = &compact[start..*from];
            let mut of = aside::in_glued(before, after, days, hour);
            if days == 0 && !hour && !matches!(of, Of::Goal | Of::Else) && aside::wants_to_book_glued(before, &compact[*from..*to], after, &found.get(n + 1).map_or_else(|| fold_compact(next), |day| compact[day.1..].to_string())) {
                of = Of::Wish(elsewhere());
            }
            out.push((days, of));
        }
    }
    out
}

/// The same, and whether a wish to book, said today, is one for today: with an hour, when
/// they name no other day.
fn wishes(text: &str) -> Vec<(i64, Of)> {
    let mut list = mentions(text);
    let other = list.iter().any(|(days, of)| *days != 0 && matches!(of, Of::Time | Of::Goal | Of::Open));
    for (_, of) in &mut list {
        if let Of::Wish(hour) = *of {
            *of = if hour && !other { Of::Open } else { Of::Else };
        }
    }
    list
}

/// How many days on from today the days of `list` are, each once; without those that only
/// say when they call.
fn days_named(list: &[(i64, Of)]) -> Vec<i64> {
    let mut out: Vec<i64> = list.iter().filter(|(_, of)| *of != Of::Else).map(|(days, _)| *days).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// The same, and only the one they want where one alone has an hour, or is booked or moved
/// to, and the others are said of something else: "tomorrow at ten, I'm just letting you
/// know today". Two they may be weighing against each other stay two.
fn days_wanted(text: &str) -> Vec<i64> {
    let list = wishes(text);
    let of = |wanted: fn(&Of) -> bool| list.iter().filter(|(_, of)| wanted(of)).map(|(days, _)| *days).collect::<Vec<i64>>();
    let firm = of(|of| matches!(of, Of::Time | Of::Goal));
    match firm.first() {
        Some(day) if firm.iter().chain(&of(|of| matches!(of, Of::Open | Of::Either))).all(|d| d == day) => vec![*day],
        _ => days_named(&list),
    }
}

/// The day [`day_in`] finds in `text` may be of something else: "I have to ask my husband
/// tomorrow", "how late are you open today?".
pub(super) fn in_passing(text: &str) -> bool {
    let list = wishes(text);
    list.iter().any(|(_, of)| matches!(of, Of::Unclear | Of::Either)) && !list.iter().any(|(_, of)| matches!(of, Of::Time | Of::Goal | Of::Open))
}

/// `text` names a weekday, a date or a day they may want: more than "next week".
pub(super) fn names_a_day(text: &str, today: NaiveDate) -> bool {
    names_one_wanted(text) || names_another(text, None, today)
}

fn names_one_wanted(text: &str) -> bool {
    wishes(text).iter().any(|(_, of)| matches!(of, Of::Time | Of::Goal | Of::Open))
}

/// The days `text` only names for something else: their calling as well.
pub(super) fn asides(text: &str, today: NaiveDate) -> Vec<NaiveDate> {
    let list = mentions(text);
    let aside = |of: &Of| matches!(of, Of::Unclear | Of::Either | Of::Else);
    list.iter().filter(|(days, _)| list.iter().all(|(other, of)| other != days || aside(of))).map(|(days, _)| today + Duration::days(*days)).collect()
}

/// It names more than one of them, whichever [`day_in`] takes.
pub(super) fn names_several(text: &str) -> bool {
    days_named(&wishes(text)).len() > 1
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
    matches!(days_named(&mentions(text))[..], [n] if today + Duration::days(n) == day)
}

/// `day` in words for the model, `today` being the date: "in three days" is a weekday.
pub(super) fn as_said(day: NaiveDate, today: NaiveDate) -> String {
    in_words((day - today).num_days()).filter(|_| day - today < Duration::days(3)).map_or_else(|| day.format("%A").to_string(), str::to_string)
}

/// The weekdays, Monday 0, and the days of a month `text` names.
fn dates_named(text: &str) -> (Vec<u32>, Vec<u32>) {
    let (mut weekdays, mut days) = named_there(text);
    // The 7th of January 2030 is a Monday. A month on it is another weekday, a week on
    // another date.
    let at = |month: u32, day: u32| NaiveDate::from_ymd_opt(2030, month, day).unwrap_or_default().and_time(NaiveTime::MIN);
    weekdays.extend((0..7).filter(|w| crate::booking::speaks_of(text, at(1, 7 + w), &[at(2, 7 + w)])));
    days.extend((1..=31).filter(|n| crate::booking::speaks_of(text, at(1, *n), &[at(1, *n) + Duration::days(7)])));
    // "December 27", "27 de diciembre".
    let spaced = fold_spaced(text);
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let of_one_month = |words: String, n: u32| {
        let fits = |m: &u32| NaiveDate::from_ymd_opt(2028, *m, n).is_some_and(|d| !crate::booking::speaks_of_another(&words, d.and_time(NaiveTime::MIN)));
        (1..=12).filter(fits).count() == 1
    };
    for (i, w) in list.iter().enumerate() {
        let Some(n) = w.parse::<u32>().ok().filter(|n| (1..=31).contains(n)) else { continue };
        let word = |k: usize| list.get(k).copied().unwrap_or_default();
        // "At ten may I…"
        let month_after = !(word(i + 1) == "may" && ["i", "we"].contains(&word(i + 2)));
        // "27 December 10 Uhr": the month is that of the number before it.
        let day = |k: Option<usize>| k.and_then(|k| list[k].trim_end_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok()).is_some();
        let has_day = |k: usize| day(k.checked_sub(1)) || (k > 1 && ["de", "of"].contains(&list[k - 1]) && day(k.checked_sub(2)));
        let before = i.checked_sub(1).is_some_and(|k| !has_day(k) && of_one_month(format!("{} {n}", list[k]), n));
        let next = if word(i + 1) == "de" { word(i + 2) } else { word(i + 1) };
        if before || (month_after && !next.is_empty() && of_one_month(format!("{n} {next}"), n)) {
            days.push(n);
        }
    }
    for list in [&mut weekdays, &mut days] {
        list.sort_unstable();
        list.dedup();
    }
    (weekdays, days)
}

/// The one date `text` names, however it does; None as well when that is not clear.
/// `known`: the dates the call has been about, the latest last. "Friday" is the last of
/// those that is one, else the next one there is.
pub(super) fn date_in(text: &str, today: NaiveDate, known: &[NaiveDate]) -> Option<NaiveDate> {
    match day_in(text, today) {
        Said::Nothing => return None,
        Said::Counted(_, day) => return (!in_passing(text)).then_some(day),
        Said::Otherwise if names_one_wanted(text) || wishes(text).iter().any(|(_, of)| *of == Of::Either) => return None,
        // "Tomorrow, Friday": one of the two is a mistake.
        Said::Otherwise if clauses(text).iter().any(|c| !mentions(c).is_empty() && !has_hour(c) && dates_named(c) != (Vec::new(), Vec::new())) => return None,
        Said::Otherwise => {}
    }
    let (weekdays, days) = dates_named(text);
    if weekdays.len() > 1 || days.len() > 1 || weekdays.len() + days.len() == 0 {
        return None;
    }
    let is = |d: &NaiveDate| weekdays.iter().all(|w| d.weekday().num_days_from_monday() == *w) && days.iter().all(|n| d.day() == *n);
    // In the month that is said; the hour, whichever it is, has to fit there.
    let fits = |d: &NaiveDate| [0, 30, 15, 45].iter().any(|m| (0..24).filter_map(|h| d.and_hms_opt(h, *m, 0)).any(|at| !crate::booking::speaks_of_another(text, at)));
    let next = || (0..366).map(|n| today + Duration::days(n)).filter(is).find(fits).filter(|_| !names_longer(text));
    let day = known.iter().rev().copied().filter(is).find(fits).or_else(next)?;
    // "El viernes 10" is not the next Friday, and "Friday 10" may be the hour.
    let spaced = fold_spaced(text);
    let list: Vec<&str> = spaced.split_whitespace().collect();
    let beside = |w: &[&str]| w[1].parse::<u32>().is_ok_and(|n| (1..=31).contains(&n) && n != day.day()) && dates_named(w[0]).0.len() == 1;
    let hour = |i: usize| list.get(i).is_some_and(|w| ["a", "am", "p", "pm", "h", "uhr", "heures", "o"].contains(w));
    (!list.windows(2).enumerate().any(|(i, w)| beside(w) && !hour(i + 2))).then_some(day)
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

/// The same words in languages only an errand's call may be in, as they are written,
/// the longer ones first. Not "homme" alone: it is a man in French.
const MORE: &[(i64, &[&str])] = &[
    (3, &["überübermorgen", "ueberuebermorgen", "overovermorgen", "popojutrze", "popozítří", "послепослезавтра", "नरसों", "তরশু", "निकोर्सि", "ترسوں"]),
    (
        2,
        &[
            "parīt", "poryt", "ülehomme", "ülehomseks", "ylihuomenna", "pozítří", "pozajtra", "pojutrišnjem", "prekosutra", "прекосутра", "вдругиден", "задутре", "паслязаўтра", "poimâine", "demà passat", "pasadomañá", "holnapután", "pasnesër", "ზეგ", "kesho kutwa", "öbür gün", "birigün", "biri gün",
            "etzi", "oormôre", "нөгөөдөр", "бүрсігүні", "পরশু", "परवा", "पर्सि", "પરમ દિવસે", "நாளை மறுநாள்", "ఎల్లుండి", "ನಾಡಿದ್ದು", "ನಾಳಿದ್ದು", "മറ്റന്നാൾ", "අනිද්දා", "ਪਰਸੋਂ", "پرسوں",
        ],
    ),
    (
        1,
        &[
            "rīt", "rītdien", "rytoj", "homseks", "homme hommikul", "homme lõuna", "homme pärastlõunal", "homme õhtul", "homme õhtuks", "homme kell", "zítra", "zajtra", "jutri", "sutra", "сутра", "утре", "заўтра", "mâine", "demà", "mañá", "holnapra", "nesër", "ხვალ", "kesho",
            "bihar", "môre", "маргааш", "ертең", "ertaga", "վաղը", "আগামীকাল", "उद्या", "भोलि", "આવતીકાલે", "કાલે", "ਕੱਲ੍ਹ", "ਭਲਕੇ", "நாளை", "రేపు", "ನಾಳೆ", "നാളെ", "හෙට", "bukas ng", "bukas po",
        ],
    ),
    (
        0,
        &[
            "šodien", "šiandien", "täna", "tänään", "dnes", "danes", "danas", "данас", "днес", "денес", "сёння", "astăzi", "azi", "avui", "hoxe", "დღეს", "gaur", "vandag", "өнөөдөр", "бүгін", "bugun", "այսօր", "আজ", "આજે", "ਅੱਜ", "இன்று", "ఈరోజు", "ఈ రోజు", "ಇಂದು", "ಇವತ್ತು",
            "ഇന്ന്", "අද",
        ],
    ),
];
/// Scripts without spaces.
const MORE_GLUED: &[(i64, &[&str])] = &[(3, &["มะเรื่อง"]), (2, &["ມື້ຮື", "ខានស្អែក", "သန်ဘက်ခါ"]), (1, &["ມື້ອື່ນ", "ថ្ងៃស្អែក", "မနက်ဖြန်", "聽晚", "聽朝", "听日", "听晚", "听朝"]), (0, &["ມື້ນີ້", "ថ្ងៃនេះ", "ဒီနေ့"])];

/// How the weekdays begin in them, Monday first; `=`: the whole word.
const MORE_WEEKDAYS: [&[&str]; 7] = [
    &[
        "pirmdien", "pirmadien", "esmaspäev", "maanantai", "måndag", "mandag", "maandag", "lunedì", "poniedział", "pondělí", "pondel", "ponedelj", "ponedjelj", "понедељ", "понеделник", "понедельник", "понеділ", "панядзел", "=luni", "hétfő", "δευτέρα", "pazartesi", "יום שני", "دوشنبه",
        "सोमवार", "সোমবার", "સોમવાર", "ਸੋਮਵਾਰ", "திங்கள்", "திங்கட்", "సోమవార", "ಸೋಮವಾರ", "തിങ്കളാഴ്ച", "සඳුදා", "jumatatu", "dilluns", "astelehen", "ორშაბათ", "երկուշաբթի", "isnin",
    ],
    &[
        "otrdien", "antradien", "teisipäev", "tiistai", "tisdag", "tirsdag", "dinsdag", "martedì", "wtorek", "wtork", "úterý", "úterek", "utorok", "utorak", "=torek", "уторак", "вторник", "вівтор", "аўтор", "marți", "=kedd", "kedden", "τρίτη", "=salı", "יום שלישי", "سه‌شنبه", "سه شنبه",
        "मंगळवार", "मंगलवार", "মঙ্গলবার", "મંગળવાર", "ਮੰਗਲਵਾਰ", "செவ்வாய்", "మంగళవార", "ಮಂಗಳವಾರ", "ചൊവ്വാഴ്ച", "අඟහරුවාදා", "jumanne", "dimarts", "astearte", "სამშაბათ", "երեքշաբթի",
    ],
    &[
        "trešdien", "trečiadien", "kolmapäev", "keskiviikko", "onsdag", "woensdag", "mercoledì", "środ", "střed", "=streda", "=stredu", "=sreda", "=sredo", "=sredu", "srijed", "=среда", "=среду", "сряда", "=середа", "=середу", "miercuri", "szerda", "τετάρτη", "çarşamba", "יום רביעי", "چهارشنبه",
        "बुधवार", "বুধবার", "બુધવાર", "ਬੁੱਧਵਾਰ", "புதன்", "బుధవార", "ಬುಧವಾರ", "ബുധനാഴ്ച", "බදාදා", "jumatano", "dimecres", "asteazken", "ოთხშაბათ", "չորեքշաբթի",
    ],
    &[
        "ceturtdien", "ketvirtadien", "neljapäev", "torstai", "torsdag", "donderdag", "giovedì", "czwart", "čtvrtek", "štvrtok", "četrtek", "četvrtak", "четвртак", "четверг", "=четвер", "четвъртък", "четврток", "чацвер", "=joi", "csütörtök", "πέμπτη", "perşembe", "יום חמישי", "پنجشنبه",
        "गुरुवार", "गुरूवार", "বৃহস্পতিবার", "ગુરુવાર", "ਵੀਰਵਾਰ", "வியாழ", "గురువార", "ಗುರುವಾರ", "വ്യാഴാഴ്ച", "alhamisi", "dijous", "ostegun", "ხუთშაბათ", "հինգշաբթի",
    ],
    &[
        "piektdien", "penktadien", "reede", "perjantai", "fredag", "vrijdag", "venerdì", "piątek", "piątk", "pátek", "piatok", "=petek", "=petak", "петак", "петък", "петок", "пятниц", "п'ятниц", "п’ятниц", "пятніц", "vineri", "péntek", "παρασκευή", "=cuma", "=cumaya", "יום שישי", "=جمعه",
        "शुक्रवार", "শুক্রবার", "શુક્રવાર", "ਸ਼ੁੱਕਰਵਾਰ", "வெள்ளி", "శుక్రవార", "ಶುಕ್ರವಾರ", "വെള്ളിയാഴ്ച", "සිකුරාදා", "ijumaa", "divendres", "ostiral", "პარასკევ", "ուրբաթ",
    ],
    &[
        "sestdien", "šeštadien", "laupäev", "lauantai", "lördag", "lørdag", "zaterdag", "sabato", "sobot", "subot", "субот", "суббот", "събота", "сабота", "sâmbătă", "szombat", "σάββατο", "cumartesi", "יום שבת", "=שבת", "=شنبه", "शनिवार", "শনিবার", "શનિવાર", "ਸ਼ਨੀਵਾਰ", "சனி", "శనివార",
        "ಶನಿವಾರ", "ശനിയാഴ്ച", "සෙනසුරාදා", "jumamosi", "dissabte", "larunbat", "შაბათ", "=շաբաթ",
    ],
    &[
        "svētdien", "sekmadien", "pühapäev", "sunnuntai", "söndag", "søndag", "zondag", "domenica", "niedziel", "neděl", "nedeľ", "nedelj", "nedjelj", "недељ", "воскресен", "неділ", "нядзел", "duminică", "vasárnap", "κυριακή", "=pazar", "=pazara", "יום ראשון", "یکشنبه", "रविवार",
        "রবিবার", "રવિવાર", "ਐਤਵਾਰ", "ஞாயிற", "ఆదివార", "ಭಾನುವಾರ", "ഞായറാഴ്ച", "ඉරිදා", "jumapili", "diumenge", "igande",
    ],
];

/// `text` in small letters, a space between its words and nothing else.
pub(crate) fn plain_words(text: &str) -> String {
    let mark = |c: char| c.is_whitespace() || ".,;:!?…()[]«»\"“”„，。、！？；：।؟،-–—/".contains(c);
    let low = text.to_lowercase();
    format!(" {} ", low.split(mark).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "))
}

/// [`plain_words`] of `text` with "the day after tomorrow" taken out, in every language
/// there is a word for.
pub(crate) fn without_day_after_tomorrow(text: &str) -> String {
    let two = SPACED.iter().chain(MORE).filter(|(days, _)| *days == 2).flat_map(|(_, words)| words.iter());
    two.fold(plain_words(text), |plain, w| plain.replace(&format!(" {}", plain_words(w).trim()), " |"))
}

/// The dates `text` writes in figures, the year first ("2027-01-02 10:00"), and the rest
/// of it.
fn dates_in_figures(text: &str) -> (Vec<NaiveDate>, String) {
    let c: Vec<char> = text.chars().collect();
    let digits = |from: usize| c.iter().skip(from).take_while(|ch| ch.is_ascii_digit()).count();
    let number = |from: usize, len: usize| c[from..from + len].iter().collect::<String>().parse::<u32>().ok();
    let at = |i: usize| -> Option<(NaiveDate, usize)> {
        if digits(i) != 4 || (i > 0 && c[i - 1].is_ascii_digit()) {
            return None;
        }
        let mark = *c.get(i + 4).filter(|m| ['-', '/', '.'].contains(m))?;
        let (month_at, month) = (i + 5, digits(i + 5));
        let (day_at, day) = (month_at + month + 1, digits(month_at + month + 1));
        if !(1..=2).contains(&month) || c.get(month_at + month) != Some(&mark) || !(1..=2).contains(&day) {
            return None;
        }
        let date = NaiveDate::from_ymd_opt(i32::try_from(number(i, 4)?).ok()?, number(month_at, month)?, number(day_at, day)?)?;
        Some((date, day_at + day))
    };
    let (mut out, mut rest) = (Vec::new(), String::new());
    let mut i = 0;
    while i < c.len() {
        if let Some((date, end)) = at(i) {
            out.push(date);
            rest.push(' ');
            i = end;
        } else {
            rest.push(c[i]);
            i += 1;
        }
    }
    (out, rest)
}

/// `text` without 二日後 and 3일 뒤: two and three days on, not the 2nd and the 3rd. 1月5日後
/// is a date.
fn without_days_later(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let numeral = |ch: &char| ch.is_numeric() || "一二三四五六七八九十".contains(*ch);
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let run = c[i..].iter().take_while(|ch| numeral(ch)).count();
        let unit = i + run;
        let after = c.iter().skip(unit + 1).copied().find(|ch| !ch.is_whitespace() && !['以', '之'].contains(ch));
        let later = run > 0 && c.get(unit).is_some_and(|u| ['日', '일'].contains(u)) && after.is_some_and(|a| ['後', '后', '후', '뒤'].contains(&a));
        let of_a_month = out.trim_end().ends_with(['月', '월']);
        if later && !of_a_month {
            out.push(' ');
            i = unit + 1;
        } else {
            out.extend(&c[i..i + run.max(1)]);
            i += run.max(1);
        }
    }
    out
}

/// How many days on from today the days are that `text` counts that way, each once, in
/// every language there is a word for.
pub(crate) fn counted(text: &str) -> Vec<i64> {
    let text = &cantonese(text);
    let mut out: Vec<i64> = mentions(text).into_iter().map(|(days, _)| days).collect();
    let mut rest = plain_words(text);
    for (days, words) in MORE {
        for w in *words {
            // An ending may follow in the scripts of South Asia ("நாளைக்கு").
            let whole = !w.chars().any(|c| matches!(c, '\u{0900}'..='\u{0DFF}'));
            let word = if whole { format!(" {w} ") } else { format!(" {w}") };
            if rest.contains(&word) {
                rest = rest.replace(&word, " | ");
                out.push(*days);
            }
        }
    }
    let mut rest = text.to_string();
    for (days, words) in MORE_GLUED {
        for w in *words {
            if rest.contains(w) {
                rest = rest.replace(w, "|");
                out.push(*days);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The one day `text` is about, counted that way: how many days on from today.
pub(crate) fn counted_one(text: &str, today: NaiveDate) -> Option<i64> {
    // "The part comes tomorrow, so it is ready the day after in the afternoon": the one
    // with an hour or a part of the day beside it.
    let timed = || {
        let mut days: Vec<i64> = clauses(text).into_iter().filter(|c| has_hour(c) || aside::has_part(c)).flat_map(counted).collect();
        days.sort_unstable();
        days.dedup();
        Some(days).filter(|d| d.len() == 1).map(|d| d[0])
    };
    match (day_in(text, today), &counted(text)[..]) {
        (Said::Otherwise, [_, _, ..]) => timed(),
        (Said::Counted(n, _), _) => Some(n),
        (Said::Nothing, [n]) if !more_weekdays(text).iter().any(|w| (today + Duration::days(*n)).weekday().num_days_from_monday() != *w) => Some(*n),
        _ => None,
    }
}

fn more_weekdays(text: &str) -> Vec<u32> {
    let plain = plain_words(text);
    let says = |w: &str| match w.strip_prefix('=') {
        Some(word) => plain.contains(&format!(" {word} ")),
        None => plain.contains(&format!(" {w}")),
    };
    (0..7).zip(MORE_WEEKDAYS).filter(|(_, words)| words.iter().any(|w| says(w))).map(|(d, _)| d).collect()
}

/// `text` with the Cantonese words for days that the lists have only apart or in Mandarin:
/// 聽晚 and 聽朝, tomorrow night and morning, and 後日, the day after tomorrow, which in
/// Japanese is "some other day" (never written without kana). Off with the simple errand.
fn cantonese(text: &str) -> String {
    let kana = |c: char| ('\u{3040}'..='\u{30FF}').contains(&c);
    if !crate::errands::simple::on() || text.contains(kana) {
        return text.to_string();
    }
    text.replace("聽晚", "聽日晚上").replace("聽朝", "聽日早上").replace("後日", "後天")
}

/// Every day `text` names, `today` being the date: counted from it, by its weekday or by
/// its date (the next one there is).
pub(crate) fn days_of(text: &str, today: NaiveDate) -> Vec<NaiveDate> {
    let text = &cantonese(text);
    let mut out: Vec<NaiveDate> = counted(text).into_iter().map(|n| today + Duration::days(n)).collect();
    out.extend(dated(text, today));
    out.sort_unstable();
    out.dedup();
    out
}

/// The days `text` names by their weekday or their date alone.
pub(crate) fn dated(text: &str, today: NaiveDate) -> Vec<NaiveDate> {
    let (mut out, text) = dates_in_figures(text);
    let text = without_days_later(&text);
    let text = text.as_str();
    let (mut weekdays, days) = dates_named(text);
    weekdays.extend(more_weekdays(text));
    weekdays.sort_unstable();
    weekdays.dedup();
    let next = |weekday: Option<u32>, day: Option<u32>| {
        let is = |d: &NaiveDate| weekday.is_none_or(|w| d.weekday().num_days_from_monday() == w) && day.is_none_or(|n| d.day() == n);
        (0..366).map(|n| today + Duration::days(n)).find(is)
    };
    match (&weekdays[..], &days[..]) {
        ([w], [n]) => out.extend(next(Some(*w), Some(*n))),
        _ => {
            out.extend(weekdays.iter().filter_map(|w| next(Some(*w), None)));
            out.extend(days.iter().filter_map(|n| next(None, Some(*n))));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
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

    /// A weekday, a day of a month or both, as far as they go together.
    #[test]
    fn the_date_that_is_named_is_found() {
        // A Tuesday.
        let today = date(2030, 12, 24);
        let (friday, january) = (date(2030, 12, 27), date(2031, 1, 10));
        let mut wrong = Vec::new();
        for (said, known, day) in [
            ("我想約12月27號禮拜五早上十點。", None, Some(friday)), ("请问是要约12月27号（周五）上午10点吗？", None, Some(friday)), ("12月27日金曜日の午前10時でよろしいでしょうか。", None, Some(friday)), ("So that's Friday, December 27 at 10:00 a.m., correct?", None, Some(friday)), ("12월 27일 금요일 오전 10시 맞으실까요?", None, Some(friday)),
            ("¿Entonces el viernes 27 de diciembre a las 10:00 de la mañana, correcto?", None, Some(friday)), ("Donc le vendredi 27 décembre à 10 h 00, c'est bien ça ?", None, Some(friday)), ("Also Freitag, der 27. Dezember um 10:00 Uhr, richtig?", None, Some(friday)), ("Então sexta-feira, 27 de dezembro, às 10:00, certo?", None, Some(friday)),
            ("จองวันศุกร์ที่ 27 ธันวาคม 10 โมงเช้า ใช่ไหมคะ", None, Some(friday)), ("Dạ, vậy là thứ sáu ngày 27 tháng 12, lúc 10 giờ sáng đúng không ạ?", None, Some(friday)), ("Jadi hari Jumat tanggal 27 Desember jam 10 pagi, betul?", None, Some(friday)), ("يعني يوم الجمعة 27 ديسمبر الساعة 10 الصبح، صح؟", None, Some(friday)),
            ("Friday at ten", None, Some(friday)), ("禮拜五十點半", None, Some(friday)), ("the 27th", None, Some(friday)), ("tomorrow at ten", None, Some(date(2030, 12, 25))), ("今天先跟你說，禮拜五下午三點", None, Some(friday)),
            // Another Friday.
            ("Friday, January 10 at 10 a.m.", None, Some(january)), ("el viernes 10 de enero a las 10", None, Some(january)), ("1月10號禮拜五", None, Some(january)), ("Friday, January 10 at 10 a.m.", Some(friday), Some(january)), ("Friday at ten", Some(january), Some(january)), ("下禮拜五", Some(date(2031, 1, 3)), Some(date(2031, 1, 3))),
            // It is not clear which, or there is none.
            ("下禮拜五", None, None), ("el viernes 10", None, None), ("禮拜五或禮拜六", None, None), ("Friday or tomorrow", None, None), ("明天禮拜五", None, None), ("next week", None, None), ("我明天要問我先生", None, None), ("at ten", None, None),
        ] {
            let known: Vec<NaiveDate> = known.into_iter().collect();
            let got = date_in(said, today, &known);
            if got != day {
                wrong.push(format!("{said}: {got:?} {:?} {:?}", dates_named(said), mentions(said)));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!((as_said(friday, today), as_said(date(2030, 12, 25), today)), ("Friday".to_string(), "tomorrow".to_string()));
    }

    #[test]
    fn a_wish_to_book_today_is_for_no_day() {
        let today = date(2026, 12, 29);
        for said in ["我今天想約個位子", "今日は席を予約したいのですが", "I'd like to book a table today", "오늘 예약하고 싶은데요", "hoy quiero reservar una mesa", "je voudrais réserver une table aujourd'hui", "ich möchte heute einen Tisch reservieren", "hoje eu queria marcar um horário", "วันนี้อยากจองโต๊ะ", "hôm nay tôi muốn đặt bàn", "hari ini saya mau pesan meja", "النهارده عايز أحجز طاولة"] {
            assert_eq!(day_in(said, today), Said::Nothing, "{said}: {:?}", mentions(said));
        }
        for said in ["我想約今天", "我今天晚上想約個位子", "我今天想約個位子，晚上七點", "今天可以約嗎", "今日の予約をしたい", "I'd like to book today", "I'd like to book a table for today", "I'd like to book a table today, in the evening", "오늘로 예약하고 싶어요", "quiero reservar una mesa para hoy", "ich möchte heute Abend einen Tisch reservieren"] {
            assert_eq!(day_in(said, today), Said::Counted(0, today), "{said}: {:?}", mentions(said));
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

    /// visit-pa-01 (v27p): "ਪਰਸੋਂ" was in no list, and the owner's card had the model's own
    /// date. Tomorrow, the day after and the day after that, as an errand's call may say
    /// them; a sentence with none of them counts no day.
    #[test]
    fn the_days_an_errands_call_counts_in_more_languages() {
        let mut wrong = Vec::new();
        for (said, days) in [
            ("ਪਰਸੋਂ ਸਿਰਫ਼ 4:00 ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ।", vec![2]),
            ("ਕੱਲ੍ਹ ਤਾਂ ਨਹੀਂ ਹੋਣਾ। ਪਰਸੋਂ ਆ ਜਾਓ।", vec![1, 2]),
            ("پرسوں شام چار بجے کا وقت خالی ہے۔", vec![2]),
            ("ترسوں صبح آ جائیں۔", vec![3]),
            ("नरसों शाम चार बजे आ जाइए।", vec![3]),
            ("परसों शाम चार बजे आ जाइए।", vec![2]),
            ("তরশু বিকেল চারটায় আসুন।", vec![3]),
            ("পরশু বিকেল চারটায় আসুন।", vec![2]),
            ("निकोर्सि बिहान आउनुहोस्।", vec![3]),
            ("Überübermorgen um 16 Uhr hätten wir etwas frei.", vec![3]),
            ("Overovermorgen om vier uur kan het.", vec![3]),
            ("Popojutrze o szesnastej mamy wolne.", vec![3]),
            ("Popozítří ve čtyři máme volno.", vec![3]),
            ("Послепослезавтра в четыре есть окно.", vec![3]),
            ("มะเรื่องบ่ายสี่โมงว่างค่ะ", vec![3]),
            ("訂聽晚八點，四個人，想要窗邊位。", vec![1]),
            ("聽朝九點得唔得？", vec![1]),
            ("听日下昼三点得唔得？", vec![1]),
            // One thing changed: no day in them.
            ("ਸਿਰਫ਼ 4:00 ਵਜੇ ਦਾ ਟਾਈਮ ਖਾਲੀ ਹੈ।", vec![]),
            ("شام چار بجے کا وقت خالی ہے۔", vec![]),
            ("शाम चार बजे आ जाइए।", vec![]),
            ("বিকেল চারটায় আসুন।", vec![]),
            ("Um 16 Uhr hätten wir etwas frei.", vec![]),
            ("В четыре есть окно.", vec![]),
            ("บ่ายสี่โมงว่างค่ะ", vec![]),
            ("訂八點，四個人，想要窗邊位。", vec![]),
        ] {
            let got = counted(said);
            if got != days {
                wrong.push(format!("{said}: {got:?}"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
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
