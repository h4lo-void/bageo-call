// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! How a time of day is said where the model gets it wrong by an hour or by six: the half
//! that belongs to the hour to come (Lithuanian "pusė dešimtos" is 9:30), the clock that
//! starts at six (Swahili, Amharic, Lao and Thai evenings), and the languages whose hours
//! were read out wrong from "09:30". The words are worked out here and given to the model
//! ready to say, only in those languages.

use crate::locale::Lang;

// The words are in the prompt book (data/prompts/<language>.json); these are their handles.
crate::prompt_book::prompt_texts! {
    /// After the date of a call: how the language of the prompt says some times.
    EN_CLOCK_WORDS_NOTE = "en/clock_words_note";
    /// Under the owner's own hours: how each of them is said.
    EN_CLOCK_TIMES_SAID = "en/clock_times_said";
}

/// The half named after the hour to come, by language: `{}` is that hour, from one to
/// twelve. German is not here: the model says "halb zehn" right.
const HALF_TO: &[(&str, &str, [&str; 12])] = &[
    ("nl", "half {}", ["een", "twee", "drie", "vier", "vijf", "zes", "zeven", "acht", "negen", "tien", "elf", "twaalf"]),
    ("af", "half{}", ["een", "twee", "drie", "vier", "vyf", "ses", "sewe", "agt", "nege", "tien", "elf", "twaalf"]),
    ("sv", "halv {}", ["ett", "två", "tre", "fyra", "fem", "sex", "sju", "åtta", "nio", "tio", "elva", "tolv"]),
    ("da", "halv {}", ["et", "to", "tre", "fire", "fem", "seks", "syv", "otte", "ni", "ti", "elleve", "tolv"]),
    ("nb", "halv {}", ["ett", "to", "tre", "fire", "fem", "seks", "sju", "åtte", "ni", "ti", "elleve", "tolv"]),
    ("is", "hálf {}", ["eitt", "tvö", "þrjú", "fjögur", "fimm", "sex", "sjö", "átta", "níu", "tíu", "ellefu", "tólf"]),
    ("fi", "puoli {}", ["yksi", "kaksi", "kolme", "neljä", "viisi", "kuusi", "seitsemän", "kahdeksan", "yhdeksän", "kymmenen", "yksitoista", "kaksitoista"]),
    ("et", "pool {}", ["üks", "kaks", "kolm", "neli", "viis", "kuus", "seitse", "kaheksa", "üheksa", "kümme", "üksteist", "kaksteist"]),
    ("hu", "fél {}", ["egy", "kettő", "három", "négy", "öt", "hat", "hét", "nyolc", "kilenc", "tíz", "tizenegy", "tizenkettő"]),
    ("cs", "půl {}", ["jedné", "druhé", "třetí", "čtvrté", "páté", "šesté", "sedmé", "osmé", "deváté", "desáté", "jedenácté", "dvanácté"]),
    ("sk", "pol {}", ["jednej", "druhej", "tretej", "štvrtej", "piatej", "šiestej", "siedmej", "ôsmej", "deviatej", "desiatej", "jedenástej", "dvanástej"]),
    ("pl", "wpół do {}", ["pierwszej", "drugiej", "trzeciej", "czwartej", "piątej", "szóstej", "siódmej", "ósmej", "dziewiątej", "dziesiątej", "jedenastej", "dwunastej"]),
    ("sl", "pol {}", ["enih", "dveh", "treh", "štirih", "petih", "šestih", "sedmih", "osmih", "devetih", "desetih", "enajstih", "dvanajstih"]),
    ("hr", "pola {}", ["jedan", "dva", "tri", "četiri", "pet", "šest", "sedam", "osam", "devet", "deset", "jedanaest", "dvanaest"]),
    ("sr", "pola {}", ["jedan", "dva", "tri", "četiri", "pet", "šest", "sedam", "osam", "devet", "deset", "jedanaest", "dvanaest"]),
    ("ru", "половина {}", ["первого", "второго", "третьего", "четвёртого", "пятого", "шестого", "седьмого", "восьмого", "девятого", "десятого", "одиннадцатого", "двенадцатого"]),
    ("uk", "пів на {}", ["першу", "другу", "третю", "четверту", "п'яту", "шосту", "сьому", "восьму", "дев'яту", "десяту", "одинадцяту", "дванадцяту"]),
    ("lt", "pusė {}", ["pirmos", "antros", "trečios", "ketvirtos", "penktos", "šeštos", "septintos", "aštuntos", "devintos", "dešimtos", "vienuoliktos", "dvyliktos"]),
    ("lv", "pus{}", ["viens", "divi", "trīs", "četri", "pieci", "seši", "septiņi", "astoņi", "deviņi", "desmit", "vienpadsmit", "divpadsmit"]),
    ("az", "{} yarısı", ["birin", "ikinin", "üçün", "dördün", "beşin", "altının", "yeddinin", "səkkizin", "doqquzun", "onun", "on birin", "on ikinin"]),
    ("ka", "{} ნახევარი", ["პირველის", "ორის", "სამის", "ოთხის", "ხუთის", "ექვსის", "შვიდის", "რვის", "ცხრის", "ათის", "თერთმეტის", "თორმეტის"]),
    ("id", "setengah {}", ["satu", "dua", "tiga", "empat", "lima", "enam", "tujuh", "delapan", "sembilan", "sepuluh", "sebelas", "dua belas"]),
    ("jv", "setengah {}", ["siji", "loro", "telu", "papat", "lima", "enem", "pitu", "wolu", "sanga", "sepuluh", "sewelas", "rolas"]),
];

const HE: [&str; 12] = ["אחת", "שתיים", "שלוש", "ארבע", "חמש", "שש", "שבע", "שמונה", "תשע", "עשר", "אחת עשרה", "שתים עשרה"];
const MS: [&str; 12] = ["satu", "dua", "tiga", "empat", "lima", "enam", "tujuh", "lapan", "sembilan", "sepuluh", "sebelas", "dua belas"];
const SW: [&str; 12] = ["moja", "mbili", "tatu", "nne", "tano", "sita", "saba", "nane", "tisa", "kumi", "kumi na moja", "kumi na mbili"];
const TH: [&str; 11] = ["หนึ่ง", "สอง", "สาม", "สี่", "ห้า", "หก", "เจ็ด", "แปด", "เก้า", "สิบ", "สิบเอ็ด"];

/// The languages whose way of telling the time the model has to know to understand it.
const CLOCK_FROM_SIX: &[&str] = &["sw", "am", "lo", "th"];

/// `h`:`m` the way it is said in `lang`; None: nothing goes wrong there, or it is no full or
/// half hour.
pub fn said(lang: Lang, h: u32, m: u32) -> Option<String> {
    let half = match m {
        0 => false,
        30 => true,
        _ => return None,
    };
    if h > 23 {
        return None;
    }
    let code = lang.code();
    if let Some((_, shape, hours)) = HALF_TO.iter().find(|(c, ..)| *c == code) {
        return half.then(|| shape.replace("{}", hours[h as usize % 12]));
    }
    // One to twelve.
    let twelve = |h: u32| (h as usize + 11) % 12;
    Some(match code {
        "he" => {
            let part = match h {
                5..=11 => "בבוקר",
                12..=15 => "בצהריים",
                16 | 17 => "אחר הצהריים",
                18..=21 => "בערב",
                _ => "בלילה",
            };
            format!("{}{} {part}", HE[twelve(h)], if half { " וחצי" } else { "" })
        }
        "ms" => {
            let part = match h {
                0..=11 => "pagi",
                12 | 13 => "tengah hari",
                14..=18 => "petang",
                _ => "malam",
            };
            format!("pukul {}{} {part}", MS[twelve(h)], if half { " setengah" } else { "" })
        }
        "sw" => {
            let part = match h {
                5..=11 => "asubuhi",
                12..=15 => "mchana",
                16..=18 => "jioni",
                _ => "usiku",
            };
            format!("saa {}{} {part}", SW[twelve(h + 6)], if half { " na nusu" } else { "" })
        }
        "am" => {
            let part = match h {
                6..=11 => "ከጠዋቱ",
                12..=17 => "ከቀኑ",
                18..=23 => "ከምሽቱ",
                _ => "ከሌሊቱ",
            };
            format!("{part} {} ሰዓት{}", twelve(h + 6) + 1, if half { " ተኩል" } else { "" })
        }
        "lo" => {
            let half = if half { "ເຄິ່ງ" } else { "" };
            match h {
                0 => format!("ທ່ຽງຄືນ{half}"),
                1..=5 => format!("ຕີ {h}{half}"),
                6..=11 => format!("{h} ໂມງ{half}ຕອນເຊົ້າ"),
                12 => format!("ທ່ຽງ{half}"),
                13..=15 => format!("ບ່າຍ {} ໂມງ{half}", h - 12),
                16..=18 => format!("{} ໂມງ{half}ຕອນແລງ", h - 12),
                _ => format!("{} ທຸ່ມ{half}", h - 18),
            }
        }
        "th" => {
            let half_word = if half { "ครึ่ง" } else { "" };
            let n = |h: u32| TH[h as usize - 1];
            match h {
                0 => format!("เที่ยงคืน{half_word}"),
                1..=5 => format!("ตี{}{half_word}", n(h)),
                6..=11 => format!("{}โมง{}", n(h), if half { "ครึ่ง" } else { "เช้า" }),
                12 => format!("เที่ยง{half_word}"),
                13 => format!("บ่ายโมง{half_word}"),
                14 | 15 => format!("บ่าย{}โมง{half_word}", n(h - 12)),
                16..=18 => format!("{}โมง{}", n(h - 12), if half { "ครึ่งตอนเย็น" } else { "เย็น" }),
                _ => format!("{}ทุ่ม{half_word}", n(h - 18)),
            }
        }
        _ => return None,
    })
}

/// The times written in `text` ("09:30-19:30") with how each is said, for the model to
/// read out; empty when the language needs none.
pub fn times_said(text: &str, lang: Lang) -> String {
    const MOST: usize = 12;
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let mut seen: Vec<(u32, u32)> = Vec::new();
    for (i, colon) in text.match_indices([':', '：']) {
        let hour: String = text[..i].chars().rev().take_while(char::is_ascii_digit).collect::<Vec<_>>().into_iter().rev().collect();
        let minute: String = text[i + colon.len()..].chars().take_while(char::is_ascii_digit).collect();
        if !(1..=2).contains(&hour.len()) || minute.len() != 2 || !digits(&minute) {
            continue;
        }
        let (Ok(h), Ok(m)) = (hour.parse(), minute.parse()) else { continue };
        if !seen.contains(&(h, m)) && seen.len() < MOST {
            seen.push((h, m));
        }
    }
    let list: Vec<String> = seen.into_iter().filter_map(|(h, m)| said(lang, h, m).map(|w| format!("{h:02}:{m:02} = {w}"))).collect();
    if list.is_empty() {
        return String::new();
    }
    EN_CLOCK_TIMES_SAID.fill(&[("times", &list.join("; "))])
}

/// `text` with [`times_said`] on a line after it.
pub fn with_times_said(text: &str, lang: Lang) -> String {
    match times_said(text, lang) {
        said if said.is_empty() => text.to_string(),
        said => format!("{text}\n{said}"),
    }
}

/// What goes after the date of a call in a language that tells the time another way;
/// empty in the others.
pub fn note(lang: Lang) -> String {
    let code = lang.code();
    let times: &[(u32, u32)] = if CLOCK_FROM_SIX.contains(&code) {
        &[(7, 0), (9, 30), (13, 0), (16, 0), (19, 0), (20, 30), (23, 0)]
    } else if HALF_TO.iter().any(|(c, ..)| *c == code) {
        &[(9, 30), (10, 30), (19, 30)]
    } else {
        return String::new();
    };
    let list: Vec<String> = times.iter().filter_map(|&(h, m)| said(lang, h, m).map(|w| format!("{w} = {h:02}:{m:02}"))).collect();
    EN_CLOCK_WORDS_NOTE.fill(&[("times", &list.join(", "))])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lang(code: &str) -> Lang {
        Lang::parse_any(code).unwrap_or_else(|| panic!("{code}"))
    }

    #[test]
    fn the_half_belongs_to_the_hour_to_come() {
        for (code, half_past_nine, half_past_seven) in [
            ("lt", "pusė dešimtos", "pusė aštuntos"),
            ("az", "onun yarısı", "səkkizin yarısı"),
            ("ka", "ათის ნახევარი", "რვის ნახევარი"),
            ("lv", "pusdesmit", "pusastoņi"),
            ("ru", "половина десятого", "половина восьмого"),
            ("id", "setengah sepuluh", "setengah delapan"),
            ("et", "pool kümme", "pool kaheksa"),
        ] {
            assert_eq!(said(lang(code), 9, 30).as_deref(), Some(half_past_nine), "{code}");
            assert_eq!(said(lang(code), 19, 30).as_deref(), Some(half_past_seven), "{code}");
            assert_eq!(said(lang(code), 9, 0), None, "{code}");
            assert!(note(lang(code)).contains(&format!("{half_past_nine} = 09:30")), "{code}");
        }
        // Past midnight and past noon it is half to one.
        assert_eq!(said(lang("lt"), 0, 30), said(lang("lt"), 12, 30));
        assert_eq!(said(lang("lt"), 12, 30).as_deref(), Some("pusė pirmos"));
        assert_eq!(said(lang("lt"), 23, 30).as_deref(), Some("pusė dvyliktos"));
    }

    #[test]
    fn a_clock_that_starts_at_six_is_put_right() {
        for (code, h, m, words) in [
            ("lo", 19, 0, "1 ທຸ່ມ"),
            ("lo", 13, 0, "ບ່າຍ 1 ໂມງ"),
            ("lo", 9, 30, "9 ໂມງເຄິ່ງຕອນເຊົ້າ"),
            ("th", 19, 30, "หนึ่งทุ่มครึ่ง"),
            ("th", 23, 0, "ห้าทุ่ม"),
            ("sw", 9, 30, "saa tatu na nusu asubuhi"),
            ("sw", 19, 0, "saa moja usiku"),
            ("am", 9, 30, "ከጠዋቱ 3 ሰዓት ተኩል"),
            ("am", 19, 30, "ከምሽቱ 1 ሰዓት ተኩል"),
            ("he", 9, 30, "תשע וחצי בבוקר"),
            ("he", 19, 30, "שבע וחצי בערב"),
            ("ms", 19, 30, "pukul tujuh setengah malam"),
        ] {
            assert_eq!(said(lang(code), h, m).as_deref(), Some(words), "{code} {h}:{m}");
        }
        assert!(note(lang("lo")).contains("1 ທຸ່ມ = 19:00"));
    }

    #[test]
    fn every_hour_of_the_day_has_its_words() {
        for code in ["lo", "th", "sw", "am", "he", "ms"] {
            let all: std::collections::HashSet<String> = (0..24).flat_map(|h| [0, 30].map(|m| said(lang(code), h, m).unwrap())).collect();
            assert_eq!(all.len(), 48, "{code}");
        }
    }

    #[test]
    fn the_owners_hours_come_with_their_words_only_where_needed() {
        let hours = "Mon: 09:30-19:30\nTue: 09:30-19:30";
        let lt = with_times_said(hours, lang("lt"));
        assert!(lt.starts_with(hours) && lt.ends_with("09:30 = pusė dešimtos; 19:30 = pusė aštuntos"), "{lt}");
        for code in ["en", "zh-TW", "de", "fr", "ja", "tr", "bg"] {
            assert_eq!(with_times_said(hours, lang(code)), hours, "{code}");
            assert_eq!(note(lang(code)), "", "{code}");
        }
        assert_eq!(with_times_said("Room 12:345, ratio 1:2, 25:00", lang("he")), "Room 12:345, ratio 1:2, 25:00");
        assert_eq!(note(lang("he")), "");
    }
}
