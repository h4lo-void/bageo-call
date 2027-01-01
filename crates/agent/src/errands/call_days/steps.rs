// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A day counted on from another one: "the day after", "in two days", "next week". Which
//! day that is hangs on what was said before, so it only ever keeps a day from being
//! changed. A phrase that is not here changes nothing about the call.

use super::super::universal::{numbers_in, MILLI};
use crate::appointments::said_day;

/// How a text counts on from a day.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Steps {
    /// How many days on, each once.
    pub days: Vec<i64>,
    /// "Next week", with or without its day.
    pub next_week: bool,
}

/// "The day after", at the beginning of a word: an ending may follow.
const NEXT_DAY: &[&str] = &[
    "the day after", "a day after", "day later", "next day", "following day", "día siguiente", "dia siguiente", "día después", "lendemain", "jour suivant", "jour d'après", "jour après", "nächsten tag", "nächster tag", "folgenden tag", "folgetag", "tag darauf", "tags darauf", "tag danach", "tag später",
    "dia seguinte", "dia depois", "giorno dopo", "giorno successivo", "giorno seguente", "indomani", "dag erna", "dag daarna", "dag later", "volgende dag", "dagen efter", "dagen därpå", "nästa dag", "næste dag", "neste dag", "dagen etter", "næsta dag", "daginn eftir", "seuraavana päivänä", "seuraava päivä",
    "päivää myöhemmin", "järgmisel päeval", "järgmine päev", "päev hiljem", "nākamajā dienā", "nākamā diena", "dienu vēlāk", "kitą dieną", "kita diena", "diena vėliau", "następnego dnia", "następny dzień", "dzień później", "dalszy dzień", "další den", "následující den", "druhý den", "den poté", "ďalší deň",
    "nasledujúci deň", "druhý deň", "naslednji dan", "dan kasneje", "sljedeći dan", "idući dan", "sutradan", "sledeći dan", "следећи дан", "сутрадан", "на следующий день", "следующий день", "следующего дня", "днем позже", "днём позже", "через день", "наступного дня", "наступний день", "на другий день", "наступны дзень",
    "наступнага дня", "следващия ден", "другия ден", "следниот ден", "наредниот ден", "a doua zi", "ziua următoare", "următoarea zi", "másnap", "következő nap", "επόμενη μέρα", "επόμενη ημέρα", "επομένη", "ertesi gün", "sonraki gün", "ertəsi gün", "növbəti gün", "endemà", "día seguinte", "hurrengo egun", "biharamun",
    "მეორე დღეს", "შემდეგ დღეს", "հաջորդ օր", "nesërmen", "ditën tjetër", "дараа өдөр", "маргааш нь", "келесі күн", "кийинки күн", "keyingi kun", "ertasi kun", "اليوم التالي", "التالي يوم", "اليوم اللي بعده", "اليوم الي بعده", "بعدها بيوم", "اليوم الموالي", "روز بعد", "فردای آن روز", "اگلے دن", "اگلا دن", "למחרת",
    "יום אחרי", "היום שאחרי", "अगले दिन", "अगला दिन", "दूसरे दिन", "दुसऱ्या दिवशी", "पुढच्या दिवशी", "भोलिपल्ट", "अर्को दिन", "পরের দিন", "পরদিন", "બીજા દિવસે", "પછીના દિવસે", "ਅਗਲੇ ਦਿਨ", "அடுத்த நாள்", "மறுநாள்", "మరుసటి రోజు", "తర్వాతి రోజు", "తరువాతి రోజు", "ಮರುದಿನ", "ಮುಂದಿನ ದಿನ",
    "അടുത്ത ദിവസം", "പിറ്റേന്ന്", "പിറ്റേ ദിവസം", "පසුවදා", "ඊළඟ දවස", "hari berikutnya", "keesokan hari", "besoknya", "esok harinya", "hari seterusnya", "kinabukasan", "susunod na araw", "ngày hôm sau", "hôm sau", "ngày tiếp theo", "ngày kế tiếp", "siku inayofuata", "kesho yake", "다음 날", "다음날", "그다음날", "이튿날",
];
const NEXT_DAY_GLUED: &[&str] = &["隔天", "隔日", "第二天", "翌日", "次日", "後一天", "后一天", "次の日", "あくる日", "明くる日", "วันถัดไป", "วันรุ่งขึ้น", "วันต่อมา", "วันต่อไป", "ມື້ຕໍ່ໄປ", "ມື້ຖັດໄປ", "ថ្ងៃបន្ទាប់", "နောက်တစ်နေ့", "နောက်နေ့"];

/// "Next week".
const NEXT_WEEK: &[&str] = &[
    "next week", "following week", "próxima semana", "semana que viene", "semana siguiente", "semaine prochaine", "semaine suivante", "nächste woche", "nächster woche", "nächsten woche", "kommende woche", "kommenden woche", "semana que vem", "semana seguinte", "settimana prossima", "prossima settimana", "volgende week",
    "nästa vecka", "næste uge", "neste uke", "næstu viku", "ensi viikolla", "järgmisel nädalal", "nākamnedēļ", "nākamajā nedēļā", "kitą savaitę", "w przyszłym tygodniu", "przyszły tydzień", "příští týden", "budúci týždeň", "naslednji teden", "sljedeći tjedan", "sledeće nedelje", "следеће недеље", "на следующей неделе", "следующую неделю",
    "наступного тижня", "на наступным тыдні", "следващата седмица", "следната недела", "săptămâna viitoare", "jövő héten", "jövő hét", "επόμενη εβδομάδα", "gelecek hafta", "haftaya", "önümüzdeki hafta", "gələn həftə", "setmana que ve", "setmana vinent", "semana que vén", "datorren astean", "შემდეგ კვირას", "հաջորդ շաբաթ", "javën tjetër",
    "дараа долоо хоног", "келесі апта", "кийинки жума", "keyingi hafta", "kelasi hafta", "الأسبوع القادم", "الأسبوع الجاي", "الأسبوع المقبل", "الاسبوع القادم", "الاسبوع الجاي", "هفته بعد", "هفته آینده", "اگلے ہفتے", "שבוע הבא", "अगले हफ्ते", "अगले हफ़्ते", "अगले सप्ताह", "पुढच्या आठवड्यात", "अर्को हप्ता", "আগামী সপ্তাহ", "সামনের সপ্তাহ",
    "આવતા અઠવાડિયે", "ਅਗਲੇ ਹਫ਼ਤੇ", "அடுத்த வாரம்", "వచ్చే వారం", "ಮುಂದಿನ ವಾರ", "അടുത്ത ആഴ്ച", "ලබන සතිය", "minggu depan", "minggu hadapan", "susunod na linggo", "tuần sau", "tuần tới", "wiki ijayo", "다음 주", "다음주", "다다음 주",
];
const NEXT_WEEK_GLUED: &[&str] = &["下週", "下周", "下禮拜", "下礼拜", "下星期", "下個禮拜", "下个礼拜", "下個星期", "下个星期", "下個週", "来週", "再来週", "翌週", "สัปดาห์หน้า", "อาทิตย์หน้า", "ອາທິດໜ້າ", "ອາທິດຫນ້າ", "សប្ដាហ៍ក្រោយ", "អាទិត្យក្រោយ", "နောက်အပတ်"];

/// How the words for days and for weeks begin; `=`: the whole word.
const DAYS: &[&str] = &[
    "=day", "=days", "=día", "=días", "=dia", "=dias", "=jour", "=jours", "=tag", "=tage", "=tagen", "=giorno", "=giorni", "=dag", "=dagen", "=dagar", "=dage", "=dager", "=daga", "=dögum", "=dae", "päivä", "=päev", "=päeva", "=dien", "=dienas", "=dienām", "=dienu", "=dienų", "=dieną", "=dni", "=dzień", "=dny", "=dnů", "=dnech",
    "=dní", "=dana", "=dan", "=дня", "=дней", "=день", "=дні", "=днів", "=дні", "=дзён", "=дни", "=дена", "=дана", "=zile", "=zi", "=nap", "=napon", "=μέρες", "=ημέρες", "=gün", "=günə", "=dies", "=días", "=egun", "დღე", "օր", "=ditë", "өдр", "өдөр", "күн", "=kun", "=kundan", "=أيام", "=ايام", "=يوم", "=روز", "=دن",
    "=ימים", "=दिन", "=दिनों", "दिवस", "=দিন", "દિવસ", "=ਦਿਨ", "நாள்", "நாட்", "రోజు", "ದಿನ", "ദിവസ", "දින", "දවස", "=hari", "=araw", "=ngày", "=hôm", "=siku", "일",
];
const WEEKS: &[&str] = &[
    "=week", "=weeks", "=semana", "=semanas", "=semaine", "=semaines", "=woche", "=wochen", "=settimana", "=settimane", "=weken", "=vecka", "=veckor", "=uge", "=uger", "=uke", "=uker", "viiko", "nädal", "nedēļ", "savait", "tydzień", "tygod", "týden", "týdn", "týžd", "=teden", "=tedna", "tjed", "недел", "тиж", "тыдз", "тыдн", "седмиц",
    "săptămân", "=hét", "=hetes", "εβδομάδ", "=hafta", "=həftə", "=setmana", "=setmanes", "=أسبوع", "=أسبوعين", "=أسابيع", "=هفته", "=ہفتے", "=שבוע", "=שבועות", "=हफ्ते", "=हफ़्ते", "=सप्ताह", "সপ্তাহ", "வார", "=minggu", "=linggo", "=tuần", "=wiki", "주",
];

/// Before the number, or after the days, where they are counted on and not how long
/// something takes.
const BEFORE: &[&str] = &[
    "in", "after", "within", "another", "dentro", "en", "dans", "après", "sous", "nach", "daqui", "a", "em", "após", "tra", "fra", "over", "om", "eftir", "pēc", "po", "za", "o", "через", "за", "пасля", "після", "после", "след", "по", "peste", "după", "σε", "μετά", "d'aquí", "passats", "بعد", "خلال", "تا", "בעוד", "עוד", "אחרי", "dalam", "setelah",
    "pagkatapos", "makalipas", "baada", "ya", "còn", "sau", "pas",
];
const AFTER: &[&str] = &[
    "later", "after", "afterwards", "from", "después", "más", "plus", "après", "später", "danach", "darauf", "depois", "mais", "dopo", "later", "erna", "daarna", "senare", "senere", "efter", "etter", "seinna", "myöhemmin", "kuluttua", "päästä", "pärast", "hiljem", "vēlāk", "vėliau", "później", "později", "neskôr", "kasneje", "kasnije", "poslije", "касније",
    "спустя", "позже", "потому", "пізніше", "по-късно", "подоцна", "mai", "múlva", "később", "μετά", "αργότερα", "sonra", "içinde", "keyin", "кейін", "дараа", "кийин", "later", "darrera", "despois", "barru", "geroago", "შემდეგ", "հետո", "më", "دیگر", "دیگه", "بعد", "بعدها", "تانية", "بعد", "बाद", "में", "नंतर", "पछि", "পর", "পরে", "પછી", "ਬਾਅਦ",
    "கழித்து", "பிறகு", "తర్వాత", "ನಂತರ", "കഴിഞ്ഞ്", "കഴിഞ്ഞു", "lagi", "kemudian", "nữa", "sau", "baadaye", "후", "뒤", "있다가", "후에", "뒤에", "뒤는", "후는", "뒤면", "후면", "후로", "뒤로",
];

/// Small numbers in words.
const NUMBERS: &[(i64, &[&str])] = &[
    (1, &["a", "an", "one", "un", "una", "uno", "une", "ein", "eine", "einem", "einer", "einen", "um", "uma", "een", "en", "ett", "et", "yksi", "ühe", "vienas", "vieną", "jeden", "jedną", "jednu", "один", "одну", "o", "bir", "egy", "واحد", "אחד", "एक", "এক", "ஒரு", "satu", "một", "isang", "moja", "한"]),
    (2, &["two", "couple", "dos", "deux", "zwei", "dois", "duas", "due", "twee", "två", "to", "tvö", "tveimur", "kahden", "kaksi", "kahe", "diviem", "divām", "divas", "dvi", "dviejų", "dwa", "dwie", "dva", "dvě", "dvije", "dve", "два", "две", "дві", "дзве", "două", "două", "két", "kettő", "δύο", "δυο", "iki", "dues", "ორ", "ორი", "երկու", "dy", "хоёр", "екі", "эки", "ikki", "اثنين", "دو", "שני", "दो", "दोन", "दुई", "দুই", "দু", "બે", "ਦੋ", "இரண்டு", "రెండు", "ಎರಡು", "രണ്ട്", "දෙක", "dua", "dalawang", "hai", "mbili", "두"]),
    (3, &["three", "tres", "trois", "drei", "três", "tre", "drie", "tre", "kolmen", "kolme", "trim", "tris", "trijų", "trzy", "tři", "tri", "три", "тры", "trei", "három", "τρεις", "τρείς", "üç", "სამი", "სამ", "երեք", "tri", "гурван", "үш", "үч", "uch", "ثلاثة", "ثلاث", "سه", "שלושה", "तीन", "তিন", "ત્રણ", "ਤਿੰਨ", "மூன்று", "మూడు", "ಮೂರು", "മൂന്ന്", "tiga", "tatlong", "ba", "tatu", "사흘", "세"]),
    (4, &["four", "cuatro", "quatre", "vier", "quatro", "quattro", "fyra", "fire", "neljän", "neljä", "nelja", "cztery", "čtyři", "štyri", "štiri", "četiri", "четыре", "чотири", "чатыры", "четири", "patru", "négy", "τέσσερις", "dört", "أربعة", "أربع", "چهار", "ארבעה", "चार", "চার", "நான்கு", "నాలుగు", "empat", "apat", "bốn", "nne", "나흘", "네"]),
    (5, &["five", "cinco", "cinq", "fünf", "cinque", "vijf", "fem", "viiden", "viie", "pięć", "pět", "päť", "pet", "пять", "п'ять", "пяць", "пет", "cinci", "öt", "πέντε", "beş", "خمسة", "خمس", "پنج", "חמישה", "पांच", "पाँच", "পাঁচ", "ஐந்து", "ఐదు", "lima", "limang", "năm", "tano", "닷새"]),
];

/// A number and its days in one word.
const PAIRS: &[(&str, i64)] = &[("일주일", 7), ("이틀", 2), ("사흘", 3), ("나흘", 4), ("닷새", 5), ("하루", 1), ("يومين", 2), ("יומיים", 2), ("أسبوعين", 14), ("שבועיים", 14)];

fn is_one_of(word: &str, list: &[&str]) -> bool {
    list.iter().any(|w| match w.strip_prefix('=') {
        Some(whole) => word == whole,
        None => word.starts_with(w),
    })
}

fn number(word: &str) -> Option<i64> {
    NUMBERS.iter().find(|(_, words)| words.contains(&word)).map(|(n, _)| *n).or_else(|| {
        let all = numbers_in(word);
        all.first().filter(|_| all.len() == 1).and_then(|n| i64::try_from(n / MILLI).ok())
    })
}

/// "Two days later", "in a week", in a language with spaces.
fn spaced(plain: &str) -> Vec<i64> {
    let list: Vec<&str> = plain.split_whitespace().collect();
    let word = |i: Option<usize>| i.and_then(|i| list.get(i)).copied().unwrap_or_default();
    let mut out = Vec::new();
    for (i, w) in list.iter().enumerate() {
        let dentro = |first: usize| word(first.checked_sub(1)) == "de" && word(first.checked_sub(2)) == "dentro";
        let counted = |first: usize| dentro(first) || BEFORE.contains(&word(first.checked_sub(1))) || AFTER.contains(&word(Some(i + 1))) || AFTER.contains(&word(Some(i + 2)));
        if let Some((pair, n)) = PAIRS.iter().find(|(p, _)| w.starts_with(p)) {
            // "이틀뒤" in one word.
            if counted(i) || AFTER.iter().any(|a| w[pair.len()..].starts_with(a)) {
                out.push(*n);
            }
            continue;
        }
        let each = if is_one_of(w, WEEKS) { 7 } else if is_one_of(w, DAYS) { 1 } else { continue };
        // "In two more days", "dans environ deux jours".
        let number = i.checked_sub(1).and_then(|k| number(list[k]).map(|n| (k, n))).or_else(|| i.checked_sub(2).and_then(|k| number(list[k]).map(|n| (k, n))));
        if let Some((_, n)) = number.filter(|(k, _)| counted(*k)) {
            out.push(n * each);
        }
    }
    // "3일 뒤", "2주 후": the number stands against its word.
    for (i, w) in list.iter().enumerate() {
        for (unit, each) in [("일", 1), ("주", 7), ("주일", 7)] {
            let n = w.find(unit).and_then(|at| w[..at].parse::<i64>().ok().map(|n| (n, &w[at + unit.len()..])));
            if let Some((n, rest)) = n {
                if AFTER.iter().any(|a| !rest.is_empty() && rest.starts_with(a)) || (rest.is_empty() && AFTER.contains(&word(Some(i + 1)))) {
                    out.push(n * each);
                }
            }
        }
    }
    out
}

/// 兩天後, 二日後, อีกสองวัน.
fn glued(text: &str) -> Vec<i64> {
    let c: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    let small = |s: &[char]| -> Option<i64> {
        let s: String = s.iter().collect();
        let all = numbers_in(&s);
        all.first().filter(|_| all.len() == 1).and_then(|n| i64::try_from(n / MILLI).ok())
    };
    let numeral = |ch: &char| ch.is_numeric() || "一二兩两三四五六七八九十".contains(*ch);
    let starts = |at: usize, w: &str| w.chars().enumerate().all(|(k, ch)| c.get(at + k) == Some(&ch));
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !numeral(&c[i]) {
            i += 1;
            continue;
        }
        let from = i;
        while i < c.len() && numeral(&c[i]) {
            i += 1;
        }
        let Some(n) = small(&c[from..i]) else { continue };
        for (unit, each) in [("天", 1), ("日", 1), ("週間", 7), ("週", 7), ("周", 7), ("個禮拜", 7), ("个礼拜", 7), ("個星期", 7), ("个星期", 7), ("禮拜", 7), ("星期", 7)] {
            let end = i + unit.chars().count();
            let on = ["後", "后", "之後", "之后", "以後", "以后", "過後", "过后"].iter().any(|w| starts(end, w));
            // "過兩天", "再兩天".
            let before = from > 0 && ['過', '过', '再'].contains(&c[from - 1]);
            if starts(i, unit) && (on || before) {
                out.push(n * each);
                break;
            }
        }
    }
    let plain: String = c.iter().collect();
    const THAI: &[(&str, i64)] = &[("หนึ่ง", 1), ("สอง", 2), ("สาม", 3), ("สี่", 4), ("ห้า", 5), ("1", 1), ("2", 2), ("3", 3), ("4", 4), ("5", 5)];
    for (word, n) in THAI {
        for (unit, each) in [("วัน", 1), ("สัปดาห์", 7), ("อาทิตย์", 7)] {
            let said = format!("{word}{unit}");
            if plain.contains(&format!("อีก{said}")) || ["ถัดไป", "ต่อมา", "ให้หลัง", "ข้างหน้า", "หลังจากนั้น"].iter().any(|w| plain.contains(&format!("{said}{w}"))) {
                out.push(n * each);
            }
        }
    }
    out
}

/// How `text` counts on from a day.
pub(super) fn steps(text: &str) -> Steps {
    // "The day after tomorrow" is counted from today, and known.
    let plain = said_day::without_day_after_tomorrow(text);
    let begins = |list: &[&str]| list.iter().any(|w| plain.contains(&format!(" {}", said_day::plain_words(w).trim())));
    let mut days = spaced(&plain);
    days.extend(glued(text));
    if begins(NEXT_DAY) || NEXT_DAY_GLUED.iter().any(|w| text.contains(w)) {
        days.push(1);
    }
    days.retain(|n| (1..=60).contains(n));
    days.sort_unstable();
    days.dedup();
    Steps { days, next_week: begins(NEXT_WEEK) || NEXT_WEEK_GLUED.iter().any(|w| text.contains(w)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_counted_on_are_read_and_a_length_of_time_is_not() {
        let mut wrong = Vec::new();
        for (text, want) in [
            ("隔天可以", vec![1]), ("兩天後", vec![2]), ("3 天之後", vec![3]), ("兩週後", vec![14]), ("三日後", vec![3]), ("다음 날", vec![1]), ("3일 뒤", vec![3]), ("이틀 뒤", vec![2]), ("the day after", vec![1]), ("two days later", vec![2]), ("in 3 days", vec![3]), ("in a week", vec![7]),
            ("dentro de dos semanas", vec![14]), ("dans trois jours", vec![3]), ("in zwei Tagen", vec![2]), ("daqui a dois dias", vec![2]), ("fra due giorni", vec![2]), ("через три дня", vec![3]), ("za dva dny", vec![2]), ("بعد يومين", vec![2]), ("อีก 2 วัน", vec![2]), ("ba ngày nữa", vec![3]), ("dua hari lagi", vec![2]), ("iki gün sonra", vec![2]), ("दो दिन बाद", vec![2]),
            // Tomorrow's next day is counted from today; a stay and an age are no step.
            ("the day after tomorrow", vec![]), ("後天", vec![]), ("übermorgen", vec![]), ("two days for two people", vec![]), ("住三天", vec![]), ("一天兩次", vec![]), ("three nights", vec![]), ("3일 숙박", vec![]), ("Friday at ten", vec![]),
        ] {
            if steps(text).days != want {
                wrong.push(format!("{text}: {:?}", steps(text)));
            }
        }
        for text in ["下禮拜五", "next week", "nächste Woche", "la semana que viene", "la semaine prochaine", "来週の金曜日", "다음 주", "สัปดาห์หน้า", "tuần sau", "الأسبوع القادم", "на следующей неделе"] {
            if !steps(text).next_week {
                wrong.push(format!("{text}: no week"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
