// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A date of birth, as the owner writes it and as it is said on the call:
//! 民國79年5月4日, 04/05/90, "May 4, 90", "4 de mayo", 五月四日.

use std::ops::Range;

use chrono::Datelike;

use super::{fold, han_digit, han_number, is_han, is_kana, lower_same_len, writing_of};
use crate::preflight::{date_body_len, key_hits, skip_connectors};

/// Words for the day itself, where a party may be meant ([`FEAST`]).
const FEAST_KEYS: &[&str] = &[
    "生日", "誕生日", "생일", "birthday", "bday", "geburtstag", "cumpleaños", "anniversaire", "aniversário", "compleanno", "verjaardag", "urodziny", "день рождения", "день народження", "doğum günü", "sinh nhật", "ulang tahun", "hari jadi", "วันเกิด", "عيد ميلاد", "יום הולדת", "जन्मदिन", "জন্মদিন", "பிறந்தநாள்",
];
/// Words for a birth.
const BIRTH_KEYS: &[&str] = &[
    "出生日期", "出生年月日", "出生年月", "出生於", "出生于", "出生", "生年月日", "生まれ", "생년월일", "출생", "태어난", "date of birth", "birth date", "birthdate", "d.o.b", "dob", "born on", "born",
    "fecha de nacimiento", "nacimiento", "nacido el", "nacida el", "nací el", "nació el", "date de naissance", "né le", "née le", "geburtsdatum", "geboren am", "geboren", "geb.", "data de nascimento", "nascimento", "nascido em", "nascida em", "nasci em",
    "data di nascita", "nato il", "nata il", "geboortedatum", "data urodzenia", "urodzony", "urodzona", "ur.", "дата рождения", "дату рождения", "родился", "родилась", "дата народження", "народився", "народилася", "дата на раждане", "роден", "doğum tarihi", "doğum tarihim", "doğumlu",
    "ngày sinh", "sinh ngày", "tanggal lahir", "tgl lahir", "lahir", "tarikh lahir", "วันเดือนปีเกิด", "เกิดวันที่", "เกิดเมื่อ", "تاريخ الميلاد", "تاريخ ميلاد", "مواليد", "تاریخ تولد", "متولد", "תאריך לידה", "נולד", "जन्मतिथि", "जन्म तिथि", "जन्म तारीख", "जन्म", "জন্ম তারিখ", "জন্ম", "பிறந்த தேதி",
    "födelsedatum", "född", "fødselsdato", "født", "syntymäaika", "syntynyt", "datum narození", "narozen", "dátum narodenia", "narodený", "született", "születési dátum", "data nașterii", "născut", "ημερομηνία γέννησης",
];
/// A party on that day: its date is the errand's.
const FEAST: &[&str] = &[
    "聚餐", "派對", "派对", "蛋糕", "宴", "會", "趴", "當天", "当天", "吃飯", "吃饭", "party", "dinner", "lunch", "cake", "celebration", "meal", "table", "パーティ", "ケーキ", "会", "ディナー", "食事", "파티", "케이크", "저녁", "식사", "fiesta", "cena", "tarta", "pastel", "fête", "gâteau", "dîner", "feier", "essen", "torte", "kuchen", "festa", "bolo", "jantar", "torta", "tiệc", "bánh", "ปาร์ตี้", "เค้ก", "งาน", "ужин", "торт", "праздн", "حفل", "كعكة",
];
/// What a number after a date counts, when it is no year.
const COUNTED: &[&str] = &["people", "persons", "guests", "pax", "adults", "kids", "pm", "am", "o'clock", "personas", "personnes", "personen", "pessoas", "persone", "uhr", "heures", "horas", "orang", "người", "คน", "человек", "kişi", "osób", "أشخاص", "位", "人", "名", "點", "点", "時", "时", "桌", "份", "명", "시"];

const ERAS: &[(&str, i32)] = &[
    ("民國", 1911), ("民国", 1911), ("昭和", 1925), ("平成", 1988), ("令和", 2018), ("大正", 1911), ("西元", 0), ("公元", 0), ("西暦", 0), ("서기", 0), ("พ.ศ.", -543), ("พ.ศ", -543), ("ค.ศ.", 0), ("ค.ศ", 0),
];

/// The beginnings of the names of the months; the longest that fits counts.
const MONTHS: [&[&str]; 12] = [
    &["jan", "ene", "gen", "янв", "січ", "яну", "oca", "led", "sty", "ian", "tammi", "ιαν", "يناير", "كانون الثاني", "ژانویه", "ינואר", "जनवरी", "জানুয়ারি", "ஜனவரி", "มกราคม", "ม.ค"],
    &["feb", "fév", "fev", "févr", "фев", "лют", "şub", "úno", "lut", "helmi", "φεβ", "فبراير", "شباط", "فوریه", "פברואר", "फरवरी", "फ़रवरी", "ফেব্রুয়ারি", "பிப்ரவரி", "กุมภาพันธ์", "ก.พ"],
    &["mar", "mär", "maar", "mrt", "мар", "бер", "bře", "márc", "maalis", "μάρ", "μαρ", "مارس", "آذار", "מרץ", "मार्च", "মার্চ", "மார்ச்", "มีนาคม", "มี.ค"],
    &["apr", "abr", "avr", "ápr", "апр", "кві", "nis", "dub", "kwi", "huhti", "απρ", "أبريل", "ابريل", "نيسان", "آوریل", "אפריל", "अप्रैल", "এপ্রিল", "ஏப்ரல்", "เมษายน", "เม.ย"],
    &["may", "mai", "maj", "mag", "maí", "máj", "mei", "май", "мая", "тра", "kvě", "touko", "μάι", "μαΐ", "μαϊ", "مايو", "أيار", "مه", "מאי", "मई", "মে", "மே", "พฤษภาคม", "พ.ค"],
    &["jun", "juin", "giu", "jún", "июн", "юни", "чер", "haz", "čer", "cze", "iun", "kesä", "ιουν", "يونيو", "حزيران", "ژوئن", "יוני", "जून", "জুন", "ஜூன்", "มิถุนายน", "มิ.ย"],
    &["jul", "juil", "lug", "júl", "июл", "юли", "лип", "tem", "červenec", "července", "lip", "iul", "heinä", "ιουλ", "يوليو", "تموز", "ژوئیه", "יולי", "जुलाई", "জুলাই", "ஜூலை", "กรกฎาคม", "ก.ค"],
    &["aug", "ago", "aoû", "agu", "ogos", "авг", "сер", "ağu", "srp", "sie", "elo", "αυγ", "أغسطس", "اغسطس", "آب", "اوت", "אוגוסט", "अगस्त", "আগস্ট", "ஆகஸ்ட்", "สิงหาคม", "ส.ค"],
    &["sep", "set", "szept", "сен", "септ", "вер", "eyl", "zář", "wrz", "syys", "σεπ", "سبتمبر", "أيلول", "سپتامبر", "ספטמבר", "सितंबर", "सितम्बर", "সেপ্টেম্বর", "செப்டம்பர்", "กันยายน", "ก.ย"],
    &["oct", "okt", "out", "ott", "окт", "жов", "eki", "říj", "paź", "loka", "οκτ", "أكتوبر", "اكتوبر", "تشرين الأول", "اکتبر", "אוקטובר", "अक्टूबर", "অক্টোবর", "அக்டோபர்", "ตุลาคม", "ต.ค"],
    &["nov", "ноя", "ное", "лис", "kas", "lis", "marras", "νοε", "نوفمبر", "تشرين الثاني", "نوامبر", "נובמבר", "नवंबर", "नवम्बर", "নভেম্বর", "நவம்பர்", "พฤศจิกายน", "พ.ย"],
    &["dec", "dic", "déc", "dez", "des", "дек", "гру", "ara", "pro", "gru", "joulu", "δεκ", "ديسمبر", "كانون الأول", "دسامبر", "דצמבר", "दिसंबर", "दिसम्बर", "ডিসেম্বর", "டிசம்பர்", "ธันวาคม", "ธ.ค"],
];

/// A date that stands somewhere: how long, the years and the days it may be.
#[derive(Default, Clone, Debug)]
struct Said {
    len: usize,
    years: Vec<i32>,
    /// Month and day.
    days: Vec<(u32, u32)>,
}

impl Said {
    fn push(&mut self, month: u32, day: u32) {
        if (1..=12).contains(&month) && (1..=31).contains(&day) && !self.days.contains(&(month, day)) {
            self.days.push((month, day));
        }
    }

    /// Nobody was born on any of the days it may be.
    fn is_to_come(&self) -> bool {
        let today = chrono::Local::now().date_naive();
        !self.years.is_empty() && self.years.iter().all(|y| *y > today.year() || (*y == today.year() && self.days.iter().all(|(m, d)| (*m, *d) >= (today.month(), today.day()))))
    }
}

/// The value of a digit in any of the scripts the calls are in.
fn digit(c: char) -> Option<u32> {
    const ZEROS: [u32; 11] = [0x0660, 0x06F0, 0x0966, 0x09E6, 0x0AE6, 0x0BE6, 0x0C66, 0x0E50, 0x0ED0, 0x1040, 0x17E0];
    let c = super::super::halfwidth(c);
    c.to_digit(10).or_else(|| ZEROS.iter().map(|z| (c as u32).wrapping_sub(*z)).find(|d| *d < 10))
}

/// The number at `i`: its value, its characters, its digits (Chinese ones too).
fn number(c: &[char], i: usize) -> Option<(u32, usize, usize)> {
    let n = c.get(i..)?.iter().take_while(|x| digit(**x).is_some()).count();
    if n > 0 {
        return (n <= 4).then(|| (c[i..i + n].iter().filter_map(|x| digit(*x)).fold(0, |a, d| a * 10 + d), n, n));
    }
    let han = c[i..].iter().take_while(|x| han_digit(**x).is_some() || matches!(x, '十' | '百')).count();
    if han == 0 || han > 5 {
        return None;
    }
    let part = &c[i..i + han];
    let value = if part.iter().any(|x| matches!(x, '十' | '百')) { han_number(part) } else { part.iter().filter_map(|x| han_digit(*x)).fold(0, |a, d| a * 10 + d) };
    Some((value, han, value.to_string().len()))
}

fn spaces(c: &[char], mut i: usize) -> usize {
    while c.get(i).is_some_and(|x| *x == ' ' || *x == '　' || *x == '\u{a0}') {
        i += 1;
    }
    i
}

fn at_word(c: &[char], i: usize, w: &str) -> Option<usize> {
    let n = w.chars().count();
    (c.get(i..i + n)?.iter().copied().eq(w.chars())).then_some(i + n)
}

/// The years a number of `digits` digits may stand for.
fn years_of(n: u32, digits: usize) -> Vec<i32> {
    let n = n as i32;
    let this = chrono::Local::now().year();
    match digits {
        4 if (1900..=2100).contains(&n) => vec![n],
        // The Buddhist year of Thailand.
        4 if (2440..=2643).contains(&n) => vec![n - 543],
        // The year of the Republic of China, or the last two digits.
        3 if n <= this - 1911 => vec![n + 1911],
        1 | 2 if n > 0 || digits == 2 => [n + 1900, n + 2000, n + 1911].into_iter().filter(|y| (1900..=this).contains(y)).collect(),
        _ => Vec::new(),
    }
}

/// The month a word at `i` names, and where the word ends.
fn month_at(c: &[char], i: usize) -> Option<(u32, usize)> {
    let from = i + usize::from(matches!(c.get(i), Some('ב' | 'ל')));
    let word = |from: usize| from + c[from.min(c.len())..].iter().take_while(|x| !x.is_whitespace() && digit(**x).is_none() && !matches!(x, ',' | '،' | '，' | '.' | '-' | '/' | '。' | '(' | ')' | '、' | ':' | ';' | '!' | '?')).count();
    let best = |from: usize| {
        MONTHS.iter().enumerate().flat_map(|(m, stems)| stems.iter().filter_map(move |s| at_word(c, from, s).map(|e| (s.chars().count(), m as u32 + 1, e)))).max_by_key(|(n, _, _)| *n)
    };
    let (_, month, end) = best(from).or_else(|| best(i))?;
    let to = word(end.min(c.len())).max(end);
    // Thai runs on without a space.
    let thai = ('\u{0E00}'..='\u{0E7F}').contains(&c[i]);
    if thai {
        return Some((month, end));
    }
    (to - end <= 8).then_some((month, to))
}

/// The date `text` begins with. `years` may be more than one, and `days` too:
/// 04/05/90 is read both ways.
fn date_at(text: &str) -> Option<Said> {
    let c: Vec<char> = lower_same_len(&text.chars().take(48).collect::<String>()).chars().collect();
    let first = *c.first()?;
    let mut out = Said::default();
    let era = ERAS.iter().find_map(|(w, plus)| at_word(&c, 0, w).map(|e| (spaces(&c, e), *plus)));
    if era.is_none() && digit(first).is_none() && han_digit(first).is_none() && first != '十' && !first.is_alphabetic() {
        return None;
    }
    let i = era.map_or(0, |e| e.0);
    let year_of = |n: u32, digits: usize| match era {
        Some((_, plus)) if plus != 0 && digits < 4 || era.is_some_and(|e| e.1 == -543) => vec![n as i32 + plus],
        _ => years_of(n, digits),
    };
    let end = written(&c, i, &year_of, &mut out).or_else(|| in_marks(&c, i, &year_of, &mut out)).or_else(|| named(&c, i, &mut out))?;
    if out.days.is_empty() {
        return None;
    }
    out.len = text.chars().take(end).map(char::len_utf8).sum();
    Some(out)
}

/// 79年5月4日, 1990년 5월 4일, 五月四號.
fn written(c: &[char], i: usize, year_of: &dyn Fn(u32, usize) -> Vec<i32>, out: &mut Said) -> Option<usize> {
    let unit = |i: usize, units: &str| c.get(i).filter(|x| units.contains(**x)).map(|_| i + 1);
    let (n, len, digits) = if c.get(i) == Some(&'元') { (1, 1, 1) } else { number(c, i)? };
    let (month, at, years) = match unit(spaces(c, i + len), "年년") {
        Some(e) => {
            let e = spaces(c, e);
            let (month, len, _) = number(c, e)?;
            (month, e + len, year_of(n, digits))
        }
        None => (n, i + len, Vec::new()),
    };
    let e = unit(spaces(c, at), "月월")?;
    let day_at = spaces(c, e);
    let (day, day_len, _) = number(c, day_at)?;
    let e = day_at + day_len;
    let end = unit(spaces(c, e), "日號号일").unwrap_or(e);
    // "5月4點" is no date.
    if end == e && c.get(e).is_some_and(|x| "點点時时位人시명".contains(*x)) {
        return None;
    }
    out.years = years;
    out.push(month, day);
    Some(end)
}

/// 1990-05-04, 04/05/90, 79.5.4, "4. 5. 1990".
fn in_marks(c: &[char], i: usize, year_of: &dyn Fn(u32, usize) -> Vec<i32>, out: &mut Said) -> Option<usize> {
    let mark = |i: usize| c.get(i).filter(|x| matches!(x, '-' | '/' | '.' | '－' | '／' | '．' | '‐' | '–')).map(|_| i + 1);
    let (a, a_len, a_digits) = number(c, i)?;
    let b_at = spaces(c, mark(i + a_len)?);
    let (b, b_len, b_digits) = number(c, b_at)?;
    let y_at = spaces(c, mark(b_at + b_len)?);
    let (y, y_len, y_digits) = number(c, y_at)?;
    let end = y_at + y_len;
    if b_digits > 2 || digit(*c.get(end).unwrap_or(&' ')).is_some() || (mark(end).is_some() && c.get(end + 1).is_some_and(|x| digit(*x).is_some())) {
        return None;
    }
    if a_digits >= 2 && y_digits <= 2 {
        let years = year_of(a, a_digits);
        if !years.is_empty() && (a_digits > 2 || a > 31 || y <= 31) {
            let had = out.days.len();
            out.push(b, y);
            if out.days.len() > had {
                out.years.extend(years);
            }
        }
    }
    if a_digits <= 2 && (y_digits == 4 || y_digits == 2) {
        let years = year_of(y, y_digits);
        if !years.is_empty() {
            let had = out.days.len();
            out.push(b, a);
            out.push(a, b);
            if out.days.len() > had {
                out.years.extend(years);
            }
        }
    }
    (!out.years.is_empty()).then_some(end)
}

/// "May 4, 90", "4 de mayo de 1990", "4 พฤษภาคม 2533", "ngày 4 tháng 5 năm 1990".
fn named(c: &[char], i: usize, out: &mut Said) -> Option<usize> {
    const LINKS: &[&str] = &["de", "del", "of", "di", "da", "the", "ng", "năm", "พ.ศ.", "ค.ศ.", "г", "р", "عام", "सन"];
    let link = |mut i: usize| loop {
        let mut to = spaces(c, i);
        while matches!(c.get(to), Some(',' | '.' | '\'' | '’' | '،')) {
            to = spaces(c, to + 1);
        }
        if let Some(e) = LINKS.iter().find_map(|w| at_word(c, to, w).filter(|e| !c.get(*e).is_some_and(|x| x.is_alphabetic()))) {
            to = spaces(c, e);
        }
        if to == i {
            return i;
        }
        i = to;
    };
    let ordinal = |i: usize| ["st", "nd", "rd", "th", "er", "º", "ª", "°", "-го", "-ге", "ste", "de", "e"].iter().find_map(|w| at_word(c, i, w).filter(|e| !c.get(*e).is_some_and(|x| x.is_alphanumeric()))).unwrap_or(i);
    let (month, day, end) = if let Some((day, len, _)) = number(c, i).filter(|n| n.2 <= 2) {
        let at = link(ordinal(i + len));
        match at_word(c, at, "tháng") {
            Some(e) => {
                let e = spaces(c, e);
                let (month, len, _) = number(c, e)?;
                (month, day, e + len)
            }
            None => {
                let (month, e) = month_at(c, at)?;
                (month, day, e)
            }
        }
    } else {
        let (month, e) = month_at(c, i)?;
        let at = link(e);
        let (day, len, _) = number(c, at).filter(|n| n.2 <= 2)?;
        (month, day, ordinal(at + len))
    };
    if c.get(end) == Some(&':') {
        return None;
    }
    out.push(month, day);
    let at = link(end);
    if let Some((n, len, digits)) = number(c, at) {
        let after = at + len;
        let next: String = c[spaces(c, after).min(c.len())..].iter().take(12).collect();
        let counts = COUNTED.iter().any(|w| next.starts_with(w)) || matches!(c.get(after), Some(':'));
        if (digits == 4 || digits == 2) && !counts {
            out.years = years_of(n, digits);
            if !out.years.is_empty() {
                return Some(after);
            }
        }
    }
    Some(end)
}

/// From where a date after a word for birth begins: "is", ":", "el", "am", "on".
fn lead(text: &str) -> usize {
    let mut at = skip_connectors(text);
    loop {
        let rest = &text[at..];
        let low = lower_same_len(rest);
        let word = ["el", "le", "am", "il", "em", "den", "der", "dne", "du", "es", "est", "ist", "é", "è", "jest", "är", "er", "on", "in", "the", "of", "adalah", "là", "ngày", "คือ", "วันที่", "है", "هو", "это", "："].iter().find(|w| {
            low.starts_with(**w) && !low[w.len()..].starts_with(|c: char| c.is_ascii_alphabetic())
        });
        let step = match word {
            Some(w) => w.len(),
            None => rest.chars().next().filter(|c| matches!(c, ' ' | '　' | ':' | '：' | '(' | '（' | '=' | '-')).map_or(0, char::len_utf8),
        };
        if step == 0 {
            return at;
        }
        at += step;
        at += skip_connectors(&text[at..]);
    }
}

/// The date `before` ends with, right before a word for birth: how long.
fn date_before(before: &str) -> Option<(Range<usize>, Said)> {
    let mut text = before.trim_end();
    for joint in [" is my", " is the", " is", "是我的", "是我", "は私の", "は", "이 제", "이", "(", "（", ","] {
        text = text.strip_suffix(joint).map_or(text, str::trim_end);
    }
    let starts: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let mut last = None;
    for i in starts.iter().rev().take(40).rev() {
        if last.is_some_and(char::is_numeric) && text[*i..].starts_with(char::is_numeric) {
            continue;
        }
        if let Some(d) = date_at(&text[*i..]).filter(|d| i + d.len == text.len()) {
            return Some((*i..text.len(), d));
        }
        last = text[*i..].chars().next();
    }
    None
}

/// A date beside a word for birth; a birthday dinner's date is none, nor is one
/// still to come.
pub(super) fn births(text: &str) -> Vec<(Range<usize>, &'static str)> {
    let lang = writing_of(text);
    let low = lower_same_len(text);
    let mut out = Vec::new();
    let feast = |rest: &str| {
        let rest = lower_same_len(rest);
        let rest = rest.trim_start_matches([' ', ',', '，', '、', '的', 'の']);
        FEAST.iter().any(|w| rest.starts_with(w))
    };
    let keys = key_hits(&low, BIRTH_KEYS).into_iter().map(|h| (h, false)).chain(key_hits(&low, FEAST_KEYS).into_iter().map(|h| (h, true)));
    for ((at, end), party) in keys {
        // 誕生日 is found as 生日 too.
        let from = end + lead(&text[end..]);
        if let Some(d) = date_at(&text[from..]) {
            let to = from + d.len;
            if !(d.is_to_come() || party && d.years.is_empty() && feast(&text[to..])) {
                out.push((from..to, lang));
            }
            continue;
        }
        if let Some((range, d)) = date_before(&text[..at]) {
            if !(d.is_to_come() || party && (d.years.is_empty() || feast(&text[end..]))) {
                out.push((range, lang));
            }
            continue;
        }
        let len = date_body_len(&text[from..]);
        if len > 0 {
            out.push((from..from + text[from..from + len].trim_end().len(), lang));
            continue;
        }
        // In a language whose months are not known here: up to the year.
        let rest: String = text[from..].chars().take(40).take_while(|c| !matches!(c, ',' | '，' | '。' | '\n' | ';')).collect();
        let near = rest.chars().take(8).any(|c| c.is_ascii_digit());
        let year = rest.char_indices().filter(|(i, c)| c.is_ascii_digit() && !rest[..*i].ends_with(|p: char| p.is_ascii_digit())).find_map(|(i, _)| {
            let run: String = rest[i..].chars().take_while(char::is_ascii_digit).collect();
            let this_year = chrono::Local::now().year();
            (run.len() == 4 && run.parse::<i32>().is_ok_and(|y| (1900..this_year).contains(&y))).then_some(i + 4)
        });
        if let Some(to) = year.filter(|_| near) {
            out.push((from..from + to, lang));
        }
    }
    // 79年5月4日生, 1990년 5월 4일생.
    for (at, c) in text.char_indices().filter(|(_, c)| matches!(c, '生' | '생')) {
        let next = text[at + c.len_utf8()..].chars().next();
        if next.is_some_and(|n| "日年ま意產产鮮鲜啤菜魚鱼活일".contains(n)) {
            continue;
        }
        if let Some((range, d)) = date_before(&text[..at]) {
            if !d.years.is_empty() && !d.is_to_come() {
                out.push((range, lang));
            }
        }
    }
    out
}

/// The question asks for a date of birth.
pub(super) fn asked(question: &str) -> bool {
    let low = lower_same_len(question);
    !key_hits(&low, BIRTH_KEYS).is_empty() || !key_hits(&low, FEAST_KEYS).is_empty()
}

/// The dates in `text`, the answer to the question for one: with no word for
/// birth beside them.
pub(super) fn answered(text: &str) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, d) in dates_in(text) {
        if out.last().is_none_or(|r| r.end <= i) && !d.is_to_come() {
            out.push(i..i + d.len);
        }
    }
    // 790504, 19900504: nothing but the digits.
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if out.is_empty() && matches!(digits.len(), 6..=8) && text.trim().chars().all(|c| c.is_ascii_digit() || c == ' ') {
        let start = text.len() - text.trim_start().len();
        out.push(start..start + text.trim().len());
    }
    out
}

/// Every date in `text` that begins at the beginning of a word or a number.
fn dates_in(text: &str) -> Vec<(usize, Said)> {
    let mut out = Vec::new();
    let mut last = ' ';
    let mut to = 0;
    for (i, c) in text.char_indices() {
        let inside = (digit(c).is_some() && digit(last).is_some()) || (c.is_alphabetic() && last.is_alphabetic() && !no_spaces(c) && !no_spaces(last)) || (han_digit(c).is_some() && (han_digit(last).is_some() || last == '十')) || (digit(c).is_some() && matches!(last, '-' | '/' | ':'));
        last = c;
        if inside || i < to {
            continue;
        }
        if let Some(d) = date_at(&text[i..]) {
            to = i + d.len;
            out.push((i, d));
        }
    }
    out
}

fn no_spaces(c: char) -> bool {
    is_han(c) || is_kana(c) || ('\u{0E00}'..='\u{0EFF}').contains(&c)
}

/// Where `text` says the date of birth `own`, with its year or without, in the
/// order and the language of the call. A date of the errand that falls on the
/// same day of the year stays, unless a word for birth is beside it.
pub(super) fn said(text: &str, own: &str) -> Vec<Range<usize>> {
    let mut mine = Said::default();
    for (_, d) in dates_in(own) {
        mine.years.extend(d.years);
        mine.days.extend(d.days);
    }
    let compact: String = own.chars().filter_map(digit).map(|d| char::from_digit(d, 10).unwrap_or('0')).collect();
    if mine.days.is_empty() {
        let n = |r: Range<usize>| compact.get(r).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
        let head = compact.len().saturating_sub(4);
        if matches!(compact.len(), 6..=8) {
            mine.years = years_of(n(0..head), head);
            mine.push(n(head..head + 2), n(head + 2..head + 4));
            if compact.len() == 8 {
                mine.years.extend(years_of(n(4..8), 4));
                mine.push(n(2..4), n(0..2));
                mine.push(n(0..2), n(2..4));
            }
        }
    }
    let named = asked(text);
    let mut out: Vec<Range<usize>> = Vec::new();
    for (i, d) in dates_in(text) {
        let day = d.days.iter().any(|x| mine.days.contains(x));
        let year = d.years.is_empty() || mine.years.is_empty() || d.years.iter().any(|y| mine.years.contains(y));
        if day && year && (!d.years.is_empty() || named || !soon(&d.days)) {
            out.push(i..i + d.len);
        }
    }
    let sure = |y: &i32| compact.contains(&y.to_string()) || compact.contains(&(y + 543).to_string()) || mine.years.len() == 1;
    let years: Vec<String> = mine.years.iter().filter(|y| sure(y)).flat_map(|y| [y.to_string(), (y + 543).to_string()]).collect();
    let folded_years: Vec<String> = if years.is_empty() && mine.days.is_empty() { (0..compact.len().saturating_sub(3)).filter_map(|i| compact.get(i..i + 4)).filter(|y| y.parse::<u32>().is_ok_and(|y| (1900..2100).contains(&y))).map(str::to_string).collect() } else { years };
    let mut last = ' ';
    for (i, c) in text.char_indices() {
        let begins = (digit(c).is_some() && digit(last).is_none()) || (han_digit(c).is_some() && han_digit(last).is_none());
        last = c;
        if !begins || out.iter().any(|r| r.contains(&i)) {
            continue;
        }
        let run: String = text[i..].chars().take_while(|c| digit(*c).is_some() || han_digit(*c).is_some()).collect();
        let after = text[i + run.len()..].chars().next().unwrap_or(' ');
        if run.chars().count() == 4 && folded_years.contains(&plain_digits(&run)) && !"元円圓원塊块%€$₩".contains(after) && !text[..i].ends_with(['$', '€', '¥', '₩']) {
            let end = i + run.len() + if matches!(after, '年' | '년') { after.len_utf8() } else { 0 };
            out.push(i..end);
        }
    }
    // The day alone as it is written with a mark: 5/4, only beside the word.
    if named {
        for (i, _) in text.char_indices().filter(|(i, c)| c.is_ascii_digit() && !text[..*i].ends_with(|p: char| p.is_ascii_digit() || matches!(p, '/' | '-' | '.' | ':'))) {
            let part: String = text[i..].chars().take_while(|c| c.is_ascii_digit() || *c == '/').collect();
            let two: Vec<u32> = part.split('/').filter_map(|n| n.parse().ok()).collect();
            if two.len() == 2 && part.split('/').count() == 2 && (mine.days.contains(&(two[0], two[1])) || mine.days.contains(&(two[1], two[0]))) && !out.iter().any(|r| r.contains(&i)) {
                out.push(i..i + part.len());
            }
        }
    }
    out
}

fn plain_digits(run: &str) -> String {
    let own: String = run.chars().filter_map(digit).filter_map(|d| char::from_digit(d, 10)).collect();
    if own.len() == run.chars().count() { own } else { fold(run) }
}

/// One of the days is within the next two months: an errand's date may be that.
fn soon(days: &[(u32, u32)]) -> bool {
    let today = chrono::Local::now().date_naive();
    (0..60).any(|n| {
        let day = today + chrono::Duration::days(n);
        days.contains(&(day.month(), day.day()))
    })
}
