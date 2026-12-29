// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tomorrow" as a caller says it, and the date that is. The model counts it from
//! the UTC day now and then, whatever date it was given, so the program works the
//! date out as well and compares.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime};

use crate::urgency::{fold_compact, fold_spaced};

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
            "بكرة", "بكره", "بكرا", "غدا", "غدًا", "कल", "αύριο", "מחר", "فردا", "holnap", "huomenna",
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
const NO_DAY: &[&str] = &["how are you today", "how are you doing today", "are you doing today", "how is it going today", "how's it going today", "cómo está hoy", "cómo estás hoy", "wie geht es ihnen heute", "以後天天", "今後天天"];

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

/// How many days on from today the days are that `text` names that way, each once.
fn days_named(text: &str) -> Vec<i64> {
    let text = without_greeting(text);
    let mut spaced = fold_spaced(text);
    let mut compact = fold_compact(text);
    for w in NO_DAY {
        spaced = spaced.replace(&fold_spaced(w), " | ");
        if !w.is_ascii() {
            compact = compact.replace(&fold_compact(w), "|");
        }
    }
    let mut out = Vec::new();
    for (days, words) in SPACED {
        for w in *words {
            let phrase = fold_spaced(w);
            let phrase: Vec<&str> = phrase.split_whitespace().collect();
            let list: Vec<&str> = spaced.split_whitespace().collect();
            let mut left: Vec<&str> = Vec::with_capacity(list.len());
            let mut i = 0;
            while i < list.len() {
                let here = !phrase.is_empty() && list[i..].starts_with(&phrase);
                if here && !(phrase.len() == 1 && is_morning(phrase[0], i.checked_sub(1).map(|b| &list[b]))) {
                    out.push(*days);
                    left.push("|");
                    i += phrase.len();
                } else {
                    left.push(list[i]);
                    i += 1;
                }
            }
            spaced = format!(" {} ", left.join(" "));
        }
    }
    for (days, words) in GLUED {
        for w in *words {
            let word = fold_compact(w);
            if compact.contains(&word) {
                out.push(*days);
                compact = compact.replace(&word, "|");
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn names_longer(text: &str) -> bool {
    let (spaced, compact) = (fold_spaced(text), fold_compact(text));
    LONGER_SPACED.iter().any(|w| spaced.contains(&fold_spaced(w))) || LONGER_GLUED.iter().any(|w| compact.contains(&fold_compact(w)))
}

/// `text` names a weekday or a day of the month, and it is not that of `day`.
/// Languages whose days are not known hear nothing here.
fn names_another(text: &str, day: Option<NaiveDate>, near: NaiveDate) -> bool {
    let at = |d: NaiveDate| d.and_time(NaiveTime::MIN);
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
    let days = days_named(text);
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
