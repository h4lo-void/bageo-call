// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Tomorrow morning" asked for, and an hour that is not in it.

use chrono::{NaiveTime, Timelike};

use super::{clauses, counted, dated, has_hour, plain_words};

/// From and to which hour a part of the day goes, both in it and taken widely, and what it
/// is called; `*`: also at the end of a longer word ("Freitagabend").
const PARTS: &[(u32, u32, &[&str])] = &[
    (
        5,
        12,
        &[
            "morning", "por la mañana", "de la mañana", "en la mañana", "a la mañana", "matin", "matinée", "morgen früh", "am morgen", "*vormittag", "manhã", "mattina", "mattino", "*ochtend", "voormiddag", "förmiddag", "formiddag", "aamu", "hommiku", "no rīta", "rītā", "ryte", "rytą", "rano", "ranem", "przed południem", "ráno",
            "dopoledne", "dopoludnia", "zjutraj", "dopoldne", "ujutro", "prijepodne", "ujutru", "pre podne", "утром", "утра", "утро", "вранці", "ранку", "ранок", "раніцай", "сутринта", "наутро", "dimineaț", "reggel", "délelőtt", "πρωί", "sabah", "səhər", "matí", "goizean", "الصبح", "صباح", "الصباح", "صبح", "בבוקר", "सुबह", "सकाळ",
            "সকাল", "સવાર", "ਸਵੇਰ", "காலை", "ఉదయం", "ಬೆಳಿಗ್ಗೆ", "രാവിലെ", "උදේ", "pagi", "umaga", "sáng", "asubuhi", "아침", "오전",
        ],
    ),
    (11, 15, &["noon", "midday", "lunchtime", "mediodía", "medio día", "à midi", "ce midi", "mittag", "meio dia", "mezzogiorno", "lõuna", "poledne", "południe", "μεσημέρι", "الظهر", "trưa", "siang", "tanghali", "점심"]),
    (
        12,
        19,
        &[
            "afternoon", "après midi", "*nachmittag", "pomeriggio", "namiddag", "vanmiddag", "eftermiddag", "ettermiddag", "iltapäivä", "pärastlõuna", "pēcpusdien", "po pietų", "po południu", "odpoledne", "popoludní", "popoldne", "poslijepodne", "popodne", "после обеда", "днем", "днём", "вдень", "після обіду", "следобед",
            "попладне", "după amiaz", "délután", "απόγευμα", "öğleden sonra", "tarda", "arratsalde", "بعد الظهر", "بعد الضهر", "العصر", "بعد از ظهر", "عصر", "אחר הצהריים", "दोपहर", "दुपार", "দুপুর", "বিকেল", "বিকাল", "மதியம்", "మధ్యాహ్నం", "sore", "petang", "hapon", "chiều", "오후",
        ],
    ),
    // "Tarde" goes on until it is dark.
    (12, 21, &["tarde"]),
    (
        16,
        24,
        &[
            "evening", "tonight", "night", "noche", "soir", "soirée", "*abend", "noite", "sera", "stasera", "*avond", "kväll", "aften", "kveld", "ilta", "õhtu", "vakarā", "vakare", "wieczor", "wieczór", "večer", "zvečer", "navečer", "uveče", "вечер", "вечір", "ввечері", "увечері", "увечары", "seara", "seară", "este", "βράδυ",
            "akşam", "axşam", "vespre", "gauean", "المسا", "مساء", "بالليل", "الليل", "شب", "בערב", "शाम", "रात", "संध्याकाळ", "সন্ধ্যা", "রাত", "સાંજ", "ਸ਼ਾਮ", "மாலை", "సాయంత్రం", "ಸಂಜೆ", "വൈകുന്നേരം", "සවස", "malam", "gabi", "tối", "jioni", "저녁", "밤",
        ],
    ),
];
/// The same in scripts without spaces; `~`: Japanese alone.
const PARTS_GLUED: &[(u32, u32, &[&str])] = &[
    (5, 12, &["早上", "上午", "清晨", "明早", "今早", "朝早", "上晝", "午前", "~朝", "เช้า", "ເຊົ້າ", "ព្រឹក", "မနက်ပိုင်း"]),
    (11, 15, &["中午", "~昼", "เที่ยง", "ທ່ຽງ"]),
    (12, 19, &["下午", "下晝", "午後", "บ่าย", "ບ່າຍ", "រសៀល", "နေ့လယ်"]),
    (15, 20, &["傍晚", "夕方", "เย็น"]),
    (16, 24, &["晚上", "今晚", "明晚", "夜晚", "夜間", "夜间", "今夜", "明晩", "今晩", "~夜", "~晩", "ค่ำ", "ตอนกลางคืน", "ແລງ", "ល្ងាច", "ညနေ"]),
];

/// The parts of the day `text` names, as the hours they go from and to, each once.
fn parts(text: &str) -> Vec<(u32, u32)> {
    let mut plain = plain_words(text);
    let mut glued: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let kana = text.chars().any(|c| ('\u{3040}'..='\u{30FF}').contains(&c));
    let mut out = Vec::new();
    // The longer ones first, cut out: "iltapäivä" is no "ilta", "بعد الظهر" no "الظهر".
    let longest = |table: &'static [(u32, u32, &'static [&'static str])]| {
        let mut all: Vec<(u32, u32, &str)> = table.iter().flat_map(|(from, to, words)| words.iter().map(|w| (*from, *to, *w))).collect();
        all.sort_by_key(|(_, _, w)| std::cmp::Reverse(w.chars().count()));
        all
    };
    for (from, to, w) in longest(PARTS) {
        let word = match w.strip_prefix('*') {
            Some(end) => end.to_string(),
            None => format!(" {w}"),
        };
        if plain.contains(&word) {
            plain = plain.replace(&word, " | ");
            out.push((from, to));
        }
    }
    for (from, to, w) in longest(PARTS_GLUED) {
        let word = w.strip_prefix('~');
        if word.is_some() && !kana {
            continue;
        }
        let word = word.unwrap_or(w);
        if glued.contains(word) {
            glued = glued.replace(word, "|");
            out.push((from, to));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// `text` names a part of the day.
pub(crate) fn names_part(text: &str) -> bool {
    !parts(text).is_empty()
}

/// `text` asks for one part of a day and no hour ("tomorrow morning"), and `time` is not in
/// it. A part of the day beside no day may be about something else ("I work mornings").
pub(crate) fn outside_part(text: &str, today: chrono::NaiveDate, time: NaiveTime) -> bool {
    let text = &super::cantonese(text);
    let [(from, to)] = parts(text)[..] else { return false };
    let all = clauses(text);
    let of_a_day = |clause: &&str| {
        let days = counted(clause);
        // "The car broke down this morning, get me a repair".
        !parts(clause).is_empty() && (days.iter().any(|n| *n > 0) || (days.is_empty() && !dated(clause, today).is_empty()))
    };
    if has_hour(text) || !(all.len() == 1 || all.iter().any(of_a_day)) {
        return false;
    }
    let at = time.hour() * 60 + time.minute();
    // An evening goes on past midnight.
    !((from * 60..=to * 60).contains(&at) || (to == 24 && at <= 2 * 60))
}

/// `text` names one part of the day, with an hour or without, and `time` is not in it:
/// "three in the afternoon" is not three at night.
pub(crate) fn not_in_part(text: &str, time: NaiveTime) -> bool {
    let text = &super::cantonese(text);
    let [(from, to)] = parts(text)[..] else { return false };
    let at = time.hour() * 60 + time.minute();
    !((from * 60..=to * 60).contains(&at) || (to == 24 && at <= 2 * 60))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_hour_outside_the_part_of_the_said_day_is_noticed() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let mut wrong = Vec::new();
        for (text, hour, outside) in [
            ("後天早上去看房子", 14, true), ("後天早上去看房子", 10, false), ("明天晚上訂位", 19, false), ("明天晚上訂位", 12, true), ("Lepi kokku korteri vaatamine homme hommikul.", 14, true), ("Lepi kokku korteri vaatamine homme hommikul.", 9, false),
            ("Book a viewing tomorrow morning", 14, true), ("Book a viewing tomorrow afternoon", 15, false), ("明日の朝に予約して", 15, true), ("明日の夕方に内見したい", 17, false), ("내일 오전에 예약해 줘", 14, true), ("Pide cita para mañana por la mañana", 17, true), ("Pide cita para mañana por la tarde", 19, false),
            ("Prends rendez-vous demain matin", 15, true), ("Prends rendez-vous demain après-midi", 15, false), ("Termin am Freitagabend", 10, true), ("Termin morgen Nachmittag", 15, false), ("Marca para amanhã de manhã", 16, true), ("นัดพรุ่งนี้เช้า", 15, true), ("احجز بكرة الصبح", 16, true), ("Đặt lịch sáng mai", 15, true), ("Запиши меня завтра утром", 16, true),
            // An hour, two parts, or one of something else.
            ("明天早上十點看房", 14, false), ("明天早上或下午都可以", 20, false), ("我早上要上班，幫我約修車", 15, false), ("今天早上車子壞了，幫我約明天修車", 15, false), ("Book a table tomorrow", 15, false), ("Any time tomorrow, I work mornings", 15, false),
        ] {
            if outside_part(text, today, NaiveTime::from_hms_opt(hour, 10, 0).unwrap()) != outside {
                wrong.push(format!("{text} {hour}: {:?}", parts(text)));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
