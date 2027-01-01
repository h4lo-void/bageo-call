// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A result is held against the words of the call: an hour or a day nobody said, a price of
//! one thing written as the total, a number of people that is not the errand's. What cannot
//! be read in the words is not taken for said.

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde_json::{json, Value};

use super::call_days::right_days;
use super::offer_reply::number_words;
use super::universal::{has_words, names_add_charge, numbers_in, says_hour, sentences, MILLI};
use crate::appointments::said_day;

/// Whether the words of a call have an hour in them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Heard {
    Yes,
    No,
    /// In a language whose hours are not known here.
    Unread,
}

/// Zero to nine as a telephone number is read out, in the languages [`number_words`] knows.
const DIGITS: &[&str] = &[
    "zero", "oh", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "double", "triple", "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "zéro", "un", "deux", "trois", "quatre", "cinq", "sept", "huit", "neuf", "null", "eins", "zwei", "zwo", "drei",
    "vier", "fünf", "sechs", "sieben", "acht", "neun", "um", "dois", "três", "quatro", "meia", "sete", "oito", "nove", "không", "một", "hai", "ba", "bốn", "năm", "sáu", "bảy", "tám", "chín", "nol", "kosong", "satu", "dua", "tiga", "empat", "lima", "enam", "tujuh", "delapan", "lapan", "sembilan",
];

/// `text` without a telephone number: the "five" in one is no hour.
fn without_phone(text: &str) -> String {
    const HAN: &str = "零〇一二兩两三四五六七八九";
    let c: Vec<char> = text.chars().collect();
    let mut plain = String::with_capacity(text.len());
    let mut i = 0;
    while i < c.len() {
        let run = c[i..].iter().take_while(|ch| HAN.contains(**ch)).count();
        if run >= 6 {
            plain.push(' ');
        } else {
            plain.extend(&c[i..i + run.max(1)]);
        }
        i += run.max(1);
    }
    let digits = |w: &str| {
        let w = w.trim_matches(|ch: char| !ch.is_alphanumeric()).to_lowercase();
        if !w.is_empty() && w.chars().all(|ch| ch.is_numeric()) {
            w.chars().count()
        } else {
            usize::from(DIGITS.contains(&w.as_str()))
        }
    };
    let words: Vec<&str> = plain.split_whitespace().collect();
    let mut out: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let run = words[i..].iter().take_while(|w| digits(w) > 0).count();
        if words[i..i + run].iter().map(|w| digits(w)).sum::<usize>() < 6 {
            out.extend(&words[i..i + run.max(1)]);
        }
        i += run.max(1);
    }
    out.join(" ")
}

/// `text` is in a language whose hours [`says_hour`] and [`number_words`] read.
pub(super) fn is_read(text: &str) -> bool {
    let known = |c: char| matches!(c as u32, 0x0E00..=0x0E7F | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3);
    text.chars().filter(|c| known(*c)).count() > 3 || number_words(&text.to_lowercase()).iter().any(|n| *n > 1) || !said_day::counted(text).is_empty()
}

/// The half that is named after the hour to come.
const HALF_BEFORE: &[&str] = &["halb"];

/// The hour of `at` in `lines`, all that was said on the call. `counts`: the errand's own
/// numbers of things, which are no hours: "three people" is not three o'clock.
pub(super) fn hour_heard(lines: &[&str], at: NaiveDateTime, counts: &[u32]) -> Heard {
    let hours = [at.hour(), if at.hour() % 12 == 0 { 12 } else { at.hour() % 12 }];
    let plain: Vec<String> = lines.iter().map(|l| without_phone(l)).collect();
    let clock = at.with_minute(0).unwrap_or(at);
    let is_count = |h: u32| counts.contains(&h);
    let said = |t: &String| {
        let named = crate::booking::names_time(t, at) || crate::booking::names_time(t, clock);
        named || (!hours.iter().any(|h| is_count(*h)) && (says_hour(t, at) || number_words(&t.to_lowercase()).iter().any(|n| hours.iter().any(|h| u64::from(*h) == *n))))
    };
    if plain.iter().any(said) {
        return Heard::Yes;
    }
    // "Halb zehn" names ten.
    let next = clock + chrono::Duration::hours(1);
    let of_next = |t: &str| crate::booking::names_time(t, next) || number_words(t).iter().any(|n| [next.hour(), next.hour() % 12].iter().any(|h| u64::from(*h) == *n));
    if at.minute() == 30 && plain.iter().map(|t| t.to_lowercase()).any(|t| HALF_BEFORE.iter().any(|w| has_words(&t, w)) && of_next(&t)) {
        return Heard::Yes;
    }
    let all = lines.join("\n");
    match [at, clock].iter().map(|at| crate::agreed::hour_on_call(&all, lines, *at)).fold(None, |a: Option<bool>, b| if a == Some(true) { a } else { b.or(a) }) {
        Some(true) => Heard::Yes,
        Some(false) => Heard::No,
        None if is_read(&all) => Heard::No,
        None => Heard::Unread,
    }
}

/// How "we are closed", "we do not work" begins; each at a word where words are.
const CLOSED: &[&str] = &[
    "公休", "店休", "休診", "休诊", "沒開", "没开", "不開門", "不开门", "不營業", "不营业", "沒營業", "没营业", "沒有營業", "没有营业", "不上班", "沒上班", "没上班", "休息", "定休", "休業", "お休み", "閉まって", "휴무", "휴진", "쉬는", "쉽니다", "문을 닫", "문 닫", "ปิดทำการ", "หยุดทำการ", "วันหยุด",
    "closed", "not open", "don't open", "don't work", "not working", "cerrad", "no abrimos", "no trabajamos", "fermé", "pas ouvert", "ne travaillons pas", "geschlossen", "nicht geöffnet", "haben zu", "fechad", "não abrimos", "não trabalhamos", "chius", "non siamo aperti", "non lavoriamo", "gesloten", "niet open",
    "stängt", "lukket", "stengt", "lokað", "suljettu", "kiinni", "suletud", "ei tööta", "nestrādāj", "slēgt", "nedirba", "uždaryt", "zamknięt", "nieczynn", "nie pracujemy", "zavřen", "nepracujeme", "zatvoren", "ne radimo", "zaprt", "ne delamo", "затворен", "не работим", "не радимо", "не работаем", "закрыт", "выходной",
    "не працюємо", "зачинен", "вихідний", "зачынен", "închis", "nu lucrăm", "zárva", "nem dolgozunk", "κλειστ", "kapalı", "bağlı", "tancat", "pechad", "itxita", "mbyllur", "nuk punojmë", "დაკეტილ", "არ ვმუშაობ", "փակ է", "đóng cửa", "nghỉ", "không làm việc", "tutup", "libur", "sarado", "imefungwa", "hatufanyi kazi",
    "مغلق", "مسكر", "قافل", "إجازة", "تعطیل", "بسته", "بند", "סגור", "बंद", "বন্ধ", "બંધ", "ਬੰਦ", "விடுமுறை", "மூடி", "సెలవు", "మూసి", "ರಜೆ", "അവധി", "වසා",
];

/// Over lunch only.
const LUNCH: &[&str] = &["中午", "午休", "午間", "午间", "昼", "ランチ", "점심", "lunch", "midday", "noon", "mediodía", "almuerzo", "comer", "midi", "déjeuner", "mittag", "mittagspause", "almoço", "meio-dia", "pranzo", "mezzogiorno", "เที่ยง", "trưa", "الظهر", "الغداء", "обед", "обеденный", "обід", "obiad", "makan siang", "öğle"];

fn says_closed(text: &str) -> bool {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let begins = |w: &&str| {
        let glued = w.chars().any(|c| matches!(c as u32, 0x0E00..=0x0E7F | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3));
        low.match_indices(*w).any(|(i, _)| glued || !low[..i].chars().next_back().is_some_and(char::is_alphabetic))
    };
    CLOSED.iter().any(|w| begins(w))
}

/// The days they said they are closed on, and named no more after that.
pub(super) fn closed_days(theirs: &[&str], today: NaiveDate) -> Vec<NaiveDate> {
    let mut out: Vec<NaiveDate> = Vec::new();
    for s in theirs.iter().flat_map(|t| sentences(t)) {
        // "Saturday, the first": a weekday and a date that do not go together are both meant.
        let bare: String = s.chars().filter(|c| !c.is_numeric()).collect();
        let mut days = said_day::days_of(&s, today);
        days.extend(said_day::days_of(&bare, today));
        if s.split([',', '，', '、', ';', '；', '،']).any(|c| says_closed(c) && !any_of(c, LUNCH)) {
            out.extend(days);
        } else {
            out.retain(|d| !days.contains(d));
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The times of day `text` writes: "9:00", "9 a.m.", "15 h", 「上午九點」.
pub(super) fn times_written(text: &str) -> Vec<NaiveTime> {
    clock_in(text).0
}

/// `text` without them: the 19 of "19:00" is no day of a month.
fn without_times(text: &str) -> String {
    clock_in(text).1
}

/// `text` with 「1 月 2 日」 as 「1月2日」, the way dates are read.
fn closed_up(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let unit = |ch: Option<&char>| ch.is_some_and(|ch| "年月日號号년월일".contains(*ch));
    let figure = |ch: Option<&char>| ch.is_some_and(char::is_ascii_digit);
    let beside = |i: usize| i > 0 && ((figure(c.get(i - 1)) && unit(c.get(i + 1))) || (unit(c.get(i - 1)) && figure(c.get(i + 1))));
    c.iter().enumerate().filter(|(i, ch)| **ch != ' ' || !beside(*i)).map(|(_, ch)| *ch).collect()
}

fn clock_in(text: &str) -> (Vec<NaiveTime>, String) {
    const HAN: &str = "一二兩两三四五六七八九十";
    let c: Vec<char> = text.chars().collect();
    let mut out: Vec<NaiveTime> = Vec::new();
    let mut rest_of: Vec<char> = c.clone();
    let mut i = 0;
    while i < c.len() {
        let han = HAN.contains(c[i]);
        if !han && !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let from = i;
        while i < c.len() && if han { HAN.contains(c[i]) } else { c[i].is_ascii_digit() } {
            i += 1;
        }
        let number: String = c[from..i].iter().collect();
        let hour = numbers_in(&number).first().map(|n| *n / MILLI).and_then(|n| u32::try_from(n).ok());
        let part = from > 0 && (matches!(c[from - 1], ':' | '：' | '/' | '-' | '.' | ',') && from > 1 && c[from - 2].is_ascii_digit());
        let Some(h) = hour.filter(|h| *h <= 24 && i - from <= 2 && !part) else { continue };
        let digits = |at: usize| c.get(at..at + 2).filter(|d| d.iter().all(char::is_ascii_digit) && !c.get(at + 2).is_some_and(char::is_ascii_digit)).and_then(|d| d.iter().collect::<String>().parse::<u32>().ok()).filter(|m| *m < 60);
        let at = |h: u32, m: u32| NaiveTime::from_hms_opt(h % 24, m, 0);
        if matches!(c.get(i), Some(':' | '：')) {
            if let Some(time) = digits(i + 1).and_then(|m| at(h, m)) {
                out.push(time);
                i += 3;
                rest_of[from..i].fill(' ');
            }
            continue;
        }
        let rest: String = c[i..c.len().min(i + 12)].iter().collect::<String>().trim_start().to_lowercase();
        let clock = (rest.starts_with(['點', '点', '時', '时', '시']) && !["時間", "时间", "시간", "點心", "点心"].iter().any(|w| rest.starts_with(w)) && !(han && h == 1))
            || ["a.m", "p.m", "am", "pm", "uhr", "h", "giờ", "o'clock", "heures"].iter().any(|w| rest.strip_prefix(w).is_some_and(|r| !r.starts_with(char::is_alphabetic)));
        if clock {
            let minutes = if matches!(c.get(i), Some('h' | 'H')) { digits(i + 1) } else { None };
            out.extend(at(h, minutes.unwrap_or(0)));
            rest_of[from..i].fill(' ');
        }
    }
    out.dedup();
    (out, rest_of.into_iter().collect())
}

/// What the call has, for the days and hours a text of the result writes.
pub(super) struct Said<'a> {
    pub today: NaiveDate,
    /// All that was said on the call, in order.
    pub lines: &'a [&'a str],
    pub counts: &'a [u32],
    /// The days named on the call; the ones the errand asks for; those the owner named.
    pub days: &'a [NaiveDate],
    pub wanted: &'a [NaiveDate],
    pub own_days: &'a [NaiveDate],
    /// The owner's words, where the text does not call it done.
    pub own: Option<&'a str>,
    /// It books something: a day in the text is one of the call's.
    pub books: bool,
    /// The hour of the entry that nobody said, and the days they are closed on.
    pub open: Option<NaiveDateTime>,
    pub closed: &'a [NaiveDate],
}

impl Said<'_> {
    fn has_time(&self, t: NaiveTime) -> bool {
        let same = |a: u32, b: u32| a % 12 == b % 12;
        if self.open.is_some_and(|o| same(o.hour(), t.hour())) {
            return false;
        }
        let at = self.today.and_time(t);
        // "A quarter to nine" names nine.
        let next = at + chrono::Duration::hours(1);
        let heard = |at: NaiveDateTime| hour_heard(self.lines, at, self.counts) != Heard::No;
        let own = |own: &str| says_hour(own, at) || crate::agreed::names_hour_there(own, at);
        // "Seven in the evening", where they said nineteen (the simple errand).
        let by_24 = || super::simple::on() && t.hour() < 12 && heard(at + chrono::Duration::hours(12));
        heard(at) || by_24() || (t.minute() >= 30 && heard(next)) || self.own.is_some_and(own)
    }

    fn has_day(&self, d: NaiveDate) -> bool {
        use chrono::Datelike;
        let week = chrono::Duration::days(7);
        let number = i128::from(d.day()) * MILLI;
        d <= self.today || [self.days, self.wanted, self.own_days].iter().any(|l| l.iter().any(|n| *n == d || *n + week == d)) || self.lines.iter().any(|l| numbers_in(l).contains(&number))
    }

    /// The one day the call can have been about.
    fn right_day(&self) -> Option<NaiveDate> {
        let one = |list: Vec<NaiveDate>| if let [d] = list[..] { Some(d) } else { None };
        one(self.days.iter().copied().filter(|d| self.wanted.contains(d)).collect()).or_else(|| one(self.days.iter().copied().filter(|d| *d > self.today).collect()))
    }

    /// `text` with a day that was counted wrong put right, and without the sentences that
    /// have an hour or a day nobody said. True: one of those went.
    pub fn only(&self, text: &str) -> (String, bool) {
        let mut out = String::new();
        let mut gone = false;
        for s in sentences(text) {
            let times = times_written(&s);
            let named = said_day::dated(&closed_up(&without_times(&s)), self.today);
            let on_closed = !times.is_empty() && named.iter().any(|d| self.closed.contains(d));
            if on_closed || times.iter().any(|t| !self.has_time(*t)) {
                gone = true;
                continue;
            }
            // "Closed on Mondays" is their rule, and a day far off is no miscount.
            let wrong = named.iter().find(|_| self.books && !self.days.is_empty() && !says_closed(&s)).filter(|d| !self.has_day(**d));
            let put = wrong.and_then(|wrong| with_day(&s, *wrong, self.right_day().filter(|right| is_near(*wrong, *right))?, self.today));
            out.push_str(put.as_deref().unwrap_or(&s));
        }
        (if gone { out.trim().to_string() } else { out }, gone)
    }
}

/// `wrong` is a miscount of `right`: a day or two off, also where only the date is.
fn is_near(wrong: NaiveDate, right: NaiveDate) -> bool {
    use chrono::Datelike;
    (wrong - right).num_days().abs() <= 2 || (wrong.weekday() == right.weekday() && wrong.day().abs_diff(right.day()) <= 2)
}

/// `text` with the day `right` for `wrong`, by its date or its weekday; None: it cannot be
/// written over here.
fn with_day(text: &str, wrong: NaiveDate, right: NaiveDate, today: NaiveDate) -> Option<String> {
    use chrono::Datelike;
    let text = right_days(text, &[(wrong, right)]);
    let is_right = |t: &str| {
        let t = closed_up(&without_times(t));
        let days = said_day::dated(&t, today);
        days.contains(&right) && !days.contains(&wrong) && !crate::booking::other_date(&t, &[right.and_time(NaiveTime::MIN)], None)
    };
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        let run = c[i..].iter().take_while(|ch| ch.is_ascii_digit()).count();
        if run > 0 && c[i..i + run].iter().collect::<String>().parse() == Ok(wrong.day()) {
            let put: String = c[..i].iter().collect::<String>() + &right.day().to_string() + &c[i + run..].iter().collect::<String>();
            if is_right(&put) {
                return Some(put);
            }
        }
        i += run.max(1);
    }
    is_right(&text).then_some(text)
}

/// The price of one of them, one night, one person.
const FOR_ONE: &[&str] = &[
    "每", "一個", "一个", "一包", "一盒", "一桶", "一瓶", "一份", "一張", "一张", "一件", "一晚", "一位", "一人", "1晚", "一泊", "1泊", "お一人様", "一名様", "1個", "につき", "ずつ", "한 개", "하나에", "개당", "일박", "1박", "박당", "한 명", "인당", "하루에", "each", "per night", "per person", "per day", "per piece", "per box", "per item", "per unit", "per hour", "a head", "apiece", "a piece", "a night", "one night",
    "cada", "por noche", "la noche", "por persona", "por unidad", "chacun", "chacune", "par nuit", "par personne", "par jour", "la nuit", "l'unité", "pièce", "pro", "jeweils", "das stück", "die nacht", "por noite", "a noite", "por pessoa", "a unidade", "ciascuno", "l'uno", "a notte", "a persona", "per stuk", "per nacht",
    "za sztukę", "za noc", "za osobę", "za kus", "за штуку", "за ночь", "за сутки", "с человека", "каждый", "каждая", "за ніч", "за добу", "คนละ", "คืนละ", "ชิ้นละ", "ถังละ", "อันละ", "กล่องละ", "ขวดละ", "ต่อคืน", "ต่อคน", "ต่อชิ้น", "mỗi", "một đêm", "một cái", "một người", "per malam", "semalam", "sebuah", "satu malam", "لكل", "لليلة", "الواحد", "الواحدة", "في الليلة", "tanesi", "geceliği", "kişi başı", "प्रति", "हर",
];
/// All of it.
const IN_ALL: &[&str] = &[
    "總共", "总共", "一共", "共", "合計", "合计", "全部", "加起來", "加起来", "算你", "合わせて", "全部で", "총", "모두", "합쳐", "합계", "total", "in all", "altogether", "all together", "todo", "en tout", "insgesamt", "zusammen", "ao todo", "tudo", "in tutto", "totale", "totaal", "razem", "łącznie", "celkem", "всего", "итого", "разом", "всього", "ทั้งหมด", "รวม", "tổng", "tất cả", "semuanya", "المجموع", "الإجمالي", "كله", "toplam", "कुल",
];

/// Beside the words [`names_add_charge`] knows.
const ON_TOP: &[&str] = &[
    "thêm", "phụ thu", "phụ phí", "tambah", "tambahan", "ekstra", "dopłata", "dopłaty", "доплата", "доплатить", "дополнительно", "доплату", "aufpreis", "zuschlag", "supplément", "suplemento", "supplemento", "toeslag", "surcharge", "ek ücret", "příplatek", "príplatok", "felár", "เพิ่มอีก", "จ่ายเพิ่ม", "إضافي", "إضافية", "زيادة", "अतिरिक्त",
];

fn any_of(text: &str, words: &[&str]) -> bool {
    let low = text.to_lowercase();
    words.iter().any(|w| has_words(&low, w))
}

/// Their words say that something is all of it.
pub(super) fn is_in_all(words: &str) -> bool {
    any_of(words, IN_ALL)
}

/// Their words name the price of one, and no total.
pub(super) fn is_for_one(words: &str) -> bool {
    any_of(words, FOR_ONE) && !any_of(words, IN_ALL)
}

/// Their words name something on top of the price.
pub(super) fn is_on_top(words: &str) -> bool {
    (names_add_charge(words) || any_of(words, ON_TOP)) && !any_of(words, IN_ALL)
}

/// The sentence of `line` that has `quote` in it, else the quote.
pub(super) fn sentence_with(line: &str, quote: &str) -> String {
    sentences(line).into_iter().find(|s| s.contains(quote.trim())).map_or_else(|| quote.to_string(), |s| s.trim().to_string())
}

/// So many of them stand on one of the `cards` (`×2`), and `price`, in whole money, is that
/// of one of them there.
pub(super) fn one_of_a_card(cards: &[&str], price: i128) -> bool {
    cards.iter().any(|card| {
        let Some(n) = card.split('×').nth(1).and_then(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<i128>().ok()).filter(|n| *n > 1) else { return false };
        let on = numbers_in(card);
        on.contains(&(price * n * MILLI)) && !on.contains(&(price * MILLI))
    })
}

/// One of the `cards` is for more than one of a thing.
pub(super) fn card_counts(cards: &[&str]) -> bool {
    cards.iter().filter_map(|c| c.split('×').nth(1)).any(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>().is_ok_and(|n| n > 1))
}

/// `text` without a second mention of `amount` in one sentence: "98 a night, 98 in all".
pub(super) fn said_once(text: &str, amount: &str) -> String {
    sentences(text)
        .into_iter()
        .map(|s| {
            if amount.is_empty() || s.matches(amount).count() < 2 {
                return s;
            }
            let end = s.trim_end().chars().next_back().filter(|c| !c.is_alphanumeric()).map(String::from).unwrap_or_default();
            let mut seen = false;
            let kept: String = s.split_inclusive([',', '，', ';', '；', '、']).filter(|part| !part.contains(amount) || !std::mem::replace(&mut seen, true)).collect();
            format!("{}{end}", kept.trim_end().trim_end_matches([',', '，', ';', '；', '、', '.', '。']))
        })
        .collect()
}

/// The offer `args` with the total they named for that many ("one is 150, three for 400"),
/// and not the price of one times the number.
pub(super) fn with_their_total(args: &Value, theirs: &[&str]) -> Value {
    let whole = |key: &str| args.get(key).and_then(Value::as_f64).filter(|n| *n > 0.0 && n.fract() == 0.0).map(|n| n as i128);
    let (Some(unit), Some(n)) = (whole("unit_price"), whole("quantity").filter(|n| *n > 1)) else { return args.clone() };
    let sum = unit * n;
    if whole("total").is_some_and(|t| t != sum) && !whole("total").is_some_and(|t| t < sum && their_total(theirs, unit, n) == Some(t)) {
        return args.clone();
    }
    match their_total(theirs, unit, n) {
        Some(total) => {
            let mut out = args.clone();
            out["total"] = json!(total);
            // Else the price of one times the number stands over the total they named.
            out["unit_price"] = Value::Null;
            out
        }
        None => args.clone(),
    }
}

/// The price they said for all `n` of what is `unit` each, where that is another one.
fn their_total(theirs: &[&str], unit: i128, n: i128) -> Option<i128> {
    let numbers = |t: &str| -> Vec<i128> {
        let mut all: Vec<i128> = numbers_in(t).into_iter().filter(|n| n % MILLI == 0).map(|n| n / MILLI).collect();
        all.extend(number_words(&t.to_lowercase()).into_iter().map(i128::from));
        all.sort_unstable();
        all.dedup();
        all
    };
    if theirs.iter().any(|t| numbers(t).contains(&(unit * n))) {
        return None;
    }
    let parts = theirs.iter().rev().flat_map(|t| t.split([',', '，', '。', ';', '；', '、', '?', '？', '!', '！']).collect::<Vec<_>>());
    parts.filter(|p| numbers(p).contains(&n)).find_map(|p| match numbers(p).into_iter().filter(|x| *x > unit && *x < 2 * unit * n).collect::<Vec<_>>()[..] {
        [one] => Some(one),
        _ => None,
    })
}

const ADULTS: &[&str] = &["大人", "成人", "어른", "성인", "ผู้ใหญ่", "adult", "adults", "adultos", "adultes", "erwachsene", "erwachsenen", "adulti", "volwassenen", "dorosłych", "dorosłe", "взрослых", "дорослих", "người lớn", "dewasa", "yetişkin", "بالغين", "كبار", "vuxna", "voksne", "dospělých"];
const CHILDREN: &[&str] = &[
    "小孩", "孩子", "小朋友", "兒童", "儿童", "子供", "子ども", "お子様", "아이", "어린이", "เด็ก", "child", "children", "kid", "kids", "niño", "niños", "enfant", "enfants", "kind", "kinder", "criança", "crianças", "bambino", "bambini", "kinderen", "dzieci", "ребёнка", "ребенка", "детей", "дітей", "trẻ em", "anak", "çocuk", "أطفال", "اطفال", "barn", "børn", "dětí",
];
const PEOPLE: &[&str] = &[
    "人", "位", "名", "大小", "명", "คน", "ท่าน", "people", "persons", "guests", "adults", "of us", "personas", "personnes", "couverts", "personen", "leute", "pessoas", "persone", "человек", "людей", "осіб", "osób", "osob", "người", "orang", "kişi", "أشخاص", "شخص", "nəfər", "personer",
];

/// The limit's words count people.
pub(super) fn counts_people(source: &str) -> bool {
    let low = source.to_lowercase();
    PEOPLE.iter().any(|w| low.contains(w))
}

/// `low` without its words for people.
pub(super) fn without_people(low: &str) -> String {
    let mut words: Vec<&str> = PEOPLE.to_vec();
    words.sort_by_key(|w| std::cmp::Reverse(w.len()));
    words.into_iter().fold(low.to_string(), |t, w| t.replace(w, " "))
}

/// The grown-ups and the children `text` counts apart, and the words that do.
pub(super) fn grown_and_small(text: &str) -> Option<(u32, String)> {
    let numeric = |c: char| c.is_ascii_digit() || "一二兩两三四五六七八九十".contains(c);
    let value = |s: &str| {
        let s = s.replace(['兩', '两'], "二");
        numbers_in(&s).into_iter().map(|n| n / MILLI).chain(number_words(&s.to_lowercase()).into_iter().map(i128::from)).find(|n| (1..=60).contains(n)).and_then(|n| u32::try_from(n).ok())
    };
    // 「八大兩小」
    let c: Vec<char> = text.chars().collect();
    for i in 1..c.len() {
        if c[i] != '大' || !numeric(c[i - 1]) {
            continue;
        }
        let from = (0..i).rev().take_while(|k| numeric(c[*k])).last().unwrap_or(i);
        let to = (i + 1..c.len()).take_while(|k| numeric(c[*k])).last().map_or(i + 1, |k| k + 1);
        if to > i + 1 && c.get(to) == Some(&'小') {
            let part = |a: usize, b: usize| value(&c[a..b].iter().collect::<String>());
            return Some((part(from, i)? + part(i + 1, to)?, c[from..=to].iter().collect()));
        }
    }
    // The number right before the word, "two small children" and 「八位大人」 too; after it in Korean and Japanese.
    let low = text.to_lowercase();
    let near = |words: &[&str]| -> Option<(u32, usize, usize)> {
        words.iter().find_map(|w| {
            let at = low.find(w).filter(|_| has_words(&low, w))?;
            let before = low[..at].rsplit([',', '，', '.', '。', '?', '!', '、']).next().unwrap_or_default();
            let glued = w.chars().next().is_some_and(|c| c as u32 >= 0x0E00);
            if glued {
                let run: String = before.chars().rev().skip_while(|c| !numeric(*c)).take_while(|c| numeric(*c)).collect::<Vec<_>>().into_iter().rev().collect();
                let gap = before.chars().rev().take_while(|c| !numeric(*c)).count();
                if let Some(n) = value(&run).filter(|_| gap <= 2) {
                    return Some((n, at - before.len() + before.rfind(&run)?, at + w.len()));
                }
                let after: String = low[at + w.len()..].chars().take(4).collect();
                let run: String = after.chars().skip_while(|c| !numeric(*c)).take_while(|c| numeric(*c)).collect();
                return value(&run).map(|n| (n, at, at + w.len() + after.len()));
            }
            let last: Vec<&str> = before.split_whitespace().rev().take(2).collect();
            last.iter().find_map(|t| value(t).map(|n| (n, low[..at].rfind(t).unwrap_or(at), at + w.len())))
        })
    };
    let ((a, from, to), (b, start, end)) = (near(ADULTS)?, near(CHILDREN)?);
    let quote = if low.len() == text.len() { text.get(from.min(start)..to.max(end)).unwrap_or(text) } else { text };
    Some((a + b, quote.trim().to_string()))
}

/// The words of `text` that tell something; pairs of letters where words are not spaced.
fn telling(text: &str) -> Vec<String> {
    let glued = |c: char| matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x9FFF);
    let mut out: Vec<String> = Vec::new();
    for word in text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()) {
        let c: Vec<char> = word.chars().collect();
        if c.iter().any(|c| glued(*c)) {
            out.extend(c.windows(2).map(|w| w.iter().collect::<String>()));
        } else if c.len() > 3 || (c.len() > 1 && !word.is_ascii() && c.iter().all(|c| matches!(*c as u32, 0xAC00..=0xD7A3))) {
            out.push(word.to_string());
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The owner's `answer` names one of the `options` they were given.
pub(super) fn names_choice(options: &[String], answer: &str) -> bool {
    !choices_named(options, answer).is_empty()
}

/// The `options` the owner's `answer` names.
pub(super) fn choices_named<'a>(options: &'a [String], answer: &str) -> Vec<&'a String> {
    // "The flexible one. We arrive at ten": the ten is of something else.
    let parts: Vec<String> = sentences(answer).into_iter().chain([answer.to_string()]).collect();
    let in_part = |answer: &str| choices_in(options, answer);
    parts.iter().map(|p| in_part(p)).find(|named| !named.is_empty()).unwrap_or_default()
}

fn choices_in<'a>(options: &'a [String], answer: &str) -> Vec<&'a String> {
    let said = telling(answer);
    let numbers = numbers_in(answer);
    options.iter().filter(|o| {
        let of_it = numbers_in(o);
        let other = !of_it.is_empty() && !numbers.is_empty() && !of_it.iter().any(|n| numbers.contains(n));
        let short = |a: &str, b: &str| !a.trim().is_empty() && b.to_lowercase().contains(&a.trim().to_lowercase());
        !other && (short(o, answer) || short(answer, o) || telling(o).iter().any(|w| said.contains(w) && !options.iter().all(|x| telling(x).contains(w))))
    }).collect()
}

/// The `options` the owner's `answer` takes: not "do not take it at half past eight", which has
/// the numbers of the choice beside it.
pub(super) fn choices_taken(options: &[String], answer: &str) -> Vec<String> {
    let same_numbers = |o: &String| options.iter().any(|x| x != o && numbers_in(x) == numbers_in(o));
    let declines = |o: &str| crate::agreed::says_no_outright(o) || crate::agreed::reply_to_offer(o, None, Some(crate::locale::notify_lang())) == crate::agreed::OfferReply::No;
    choices_named(options, answer).into_iter().filter(|o| !(same_numbers(o) && declines(o))).cloned().collect()
}

/// `text` with the year to come for this one, where it writes a day as "2026-01-01" that is
/// long past and so near ahead a year on. A year in `known`, their words, stays.
pub(super) fn year_to_come(text: &str, today: NaiveDate, known: &str) -> String {
    use chrono::Datelike;
    let c: Vec<char> = text.chars().collect();
    let year = today.year().to_string();
    if known.contains(&year) || !text.contains(&year) {
        return text.to_string();
    }
    let number = |from: usize| {
        let digits: String = c[from.min(c.len())..].iter().take_while(|c| c.is_ascii_digit()).take(3).collect();
        digits.parse::<u32>().ok().filter(|_| digits.len() < 3).map(|n| (n, from + digits.len()))
    };
    let mark = |at: usize| c.get(at).is_some_and(|c| matches!(c, '-' | '/' | '.' | '年' | '月' | '년' | '월'));
    let gap = |at: usize| at + usize::from(c.get(at) == Some(&' '));
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < c.len() {
        let here = c[i..].iter().take(4).collect::<String>() == year && (i == 0 || !c[i - 1].is_ascii_digit());
        let day = here.then_some(i + 4).filter(|at| mark(*at)).and_then(|at| number(gap(at + 1))).filter(|(_, at)| mark(*at)).and_then(|(m, at)| number(gap(at + 1)).map(|(d, _)| (m, d)));
        let ahead = day.and_then(|(m, d)| NaiveDate::from_ymd_opt(today.year() + 1, m, d)).is_some_and(|next| (0..=60).contains(&(next - today).num_days()));
        if ahead {
            out.push_str(&(today.year() + 1).to_string());
            i += 4;
        } else {
            out.push(c[i]);
            i += 1;
        }
    }
    out
}

/// What `line` settles is one of the `options`.
pub(super) fn settles_on(options: &[String], line: &str) -> bool {
    let said = telling(line);
    options.iter().any(|o| {
        let words = telling(o);
        let hits = words.iter().filter(|w| said.contains(w)).count();
        hits > 1 && hits * 5 >= words.len() * 3
    })
}