// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Pure parsers for checklist values. [super::build] calls these before a dial.
//!
//! Relative days are counted on the destination clock ([`Destination`], built
//! from [`crate::errands::CallClock`] and [`crate::phone_region::errand_destination`]).
//! When that clock cannot pick one zone, a relative day is not stored as the
//! shop's today: the owner's date is only a display candidate, with `tz: null`
//! and `ambiguous: true`.
//!
//! An hour of 1–11 with no part-of-day marker is not guessed as morning: the
//! norm carries `ambiguous_ampm` and both candidates. "下午三點" and "7pm" carry
//! their own part of the day. A currency is recorded only when the words name
//! one, never from the country, and a bare `$` / `¥` / `￥` does not name one.
//! [super::build] fills a checklist from these parsers. A null norm is never a confirmation.

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::locale::Lang;

use super::ValueType;

/// A value as written, cut to 80 graphemes, and its normalized form.
/// `norm` is JSON null when it does not parse. A null norm is never a confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Val {
    pub text: String,
    pub norm: Value,
}

/// Where a relative day is counted from. `day` is the shop's today only when
/// the called number picks one clock.
#[derive(Debug, Clone)]
pub struct Destination {
    /// Shop's calendar day. None when the number does not pick one zone.
    pub day: Option<NaiveDate>,
    /// IANA zone when one clock was picked. None when it was not.
    pub zone: Option<String>,
    /// The number does not pick one zone. The owner's today is not the shop's.
    pub day_unknown: bool,
    /// Owner's calendar day. A display candidate only, while `day_unknown`.
    pub owner_day: NaiveDate,
    /// POSIX rule of the built-in zone, for a missing or repeated wall time.
    rule: Option<&'static str>,
    /// Country of the called number, for a local phone written without `+`.
    phone_region: Option<String>,
    /// The called number in E.164: a number in the task that is this one is
    /// the shop's, not one to call the owner back on.
    called: Option<String>,
}

impl Destination {
    /// The destination clock of `number` (read as `home` reads a local number),
    /// from a [`crate::errands::CallClock`] already resolved for that number.
    pub fn from_clock(clock: &crate::errands::CallClock, number: &str, home: &str) -> Self {
        let owner_day = clock.owner.date_naive();
        let parsed = crate::phone_region::errand_destination(number, Some(home));
        let phone_region = parsed.as_ref().map(|n| n.country.to_string());
        let called = parsed.map(|n| n.e164.to_string());
        if clock.day_unknown {
            return Self { day: None, zone: None, day_unknown: true, owner_day, rule: None, phone_region, called };
        }
        let day = clock.theirs.as_ref().map(|(t, _)| t.date_naive()).unwrap_or(owner_day);
        let placed = zone_rule(number, home);
        let zone = clock.theirs.as_ref().map(|(_, z)| z.clone()).or_else(|| placed.map(|r| r.name.to_string()));
        let rule = placed.and_then(|r| match zone.as_deref() {
            Some(z) if z == r.name => Some(r.rule),
            None => Some(r.rule),
            Some(_) => None,
        });
        Self { day: Some(day), zone, day_unknown: false, owner_day, rule, phone_region, called }
    }
}

/// Which built-in clock `number` keeps, if the prefix or the country picks one.
/// Same placement as the errand clock: an unlisted area of a multi-zone country
/// is not given the capital's zone.
fn zone_rule(number: &str, home: &str) -> Option<crate::tz_rules::ZoneRule> {
    let parsed = crate::phone_region::errand_destination(number, Some(home))?;
    if let Some(placed) = crate::tz_rules::prefix_rule(&parsed.e164) {
        match placed {
            Some(rule) => return Some(rule),
            None if !crate::tz_rules::is_multizone(parsed.country) => return None,
            None => {}
        }
    }
    if crate::tz_rules::is_multizone(parsed.country) {
        return None;
    }
    crate::tz_rules::single_rule(parsed.country)
}

const TEXT_MAX: usize = 80;

/// ASCII, full-width, and the Unicode Nd zeros named in the checklist plan.
/// `char::to_digit` is not used: it only accepts ASCII.
pub fn digit(c: char) -> Option<u32> {
    match c {
        '0'..='9' => Some(c as u32 - '0' as u32),
        '０'..='９' => Some(c as u32 - '０' as u32),
        _ => nd_digit(c),
    }
}

/// Zeros of the Nd blocks the plan names. A character in `zero..=zero+9` is that digit.
const ND_ZERO: &[u32] = &[
    0x0660, // Arabic-Indic
    0x06F0, // Extended Arabic-Indic
    0x0966, // Devanagari
    0x09E6, // Bengali
    0x0AE6, // Gujarati
    0x0A66, // Gurmukhi
    0x0BE6, // Tamil
    0x0C66, // Telugu
    0x0CE6, // Kannada
    0x0D66, // Malayalam
    0x0E50, // Thai
    0x0ED0, // Lao
    0x1040, // Myanmar
    0x17E0, // Khmer
];

fn nd_digit(c: char) -> Option<u32> {
    let u = u32::from(c);
    for zero in ND_ZERO {
        let z = *zero;
        if u >= z && u <= z + 9 {
            return Some(u - z);
        }
    }
    None
}

fn ascii_digit(d: u32) -> char {
    char::from_digit(d, 10).unwrap_or('0')
}

fn clip(text: &str) -> String {
    crate::errands::take_graphemes(text, TEXT_MAX)
}

/// Parse `text` as `ty`. Relative days use `dest`. A value that does not parse
/// has a null `norm`.
pub fn parse_value(ty: ValueType, text: &str, lang: Lang, dest: &Destination) -> Val {
    let text = clip(text);
    let norm = parse_norm(ty, &text, lang, dest);
    Val { text, norm }
}

/// [parse_value] read from the whole of `text` (a task may run to 1000
/// letters); only the words kept are cut to 80.
pub fn parse_whole(ty: ValueType, text: &str, lang: Lang, dest: &Destination) -> Val {
    Val { text: clip(text), norm: parse_norm(ty, text, lang, dest) }
}

/// The owner's answer to a date-and-time question that names only the time
/// ("19:00", one of the card's two readings): on the day `context` (the
/// task) names. An answer that names its own day, or a context naming none,
/// is read on its own.
pub fn datetime_answer(answer: &str, context: &str, lang: Lang, dest: &Destination) -> Val {
    let own = parse_value(ValueType::Datetime, answer, lang, dest);
    if one_day(answer, lang, dest).is_some() || crate::preflight::names_date(answer) || bad_date(answer, base_day(dest).0).is_some() {
        return own;
    }
    let Some((day, relative)) = one_day(context, lang, dest) else { return own };
    let norm = datetime_on(&own.text, day, relative, dest).unwrap_or(Value::Null);
    Val { text: own.text, norm }
}

fn parse_norm(ty: ValueType, text: &str, lang: Lang, dest: &Destination) -> Value {
    if text.trim().is_empty() {
        return Value::Null;
    }
    match ty {
        ValueType::Date => parse_date(text, lang, dest).unwrap_or(Value::Null),
        ValueType::Time => parse_time(text).unwrap_or(Value::Null),
        ValueType::Datetime => parse_datetime(text, lang, dest).unwrap_or(Value::Null),
        ValueType::TimeRange => parse_time_range(text, lang, dest).unwrap_or(Value::Null),
        ValueType::CheckinOut => parse_checkin_out(text, lang, dest).unwrap_or(Value::Null),
        ValueType::Count => parse_count(text, lang).map(|n| json!(n)).unwrap_or(Value::Null),
        ValueType::Party => parse_party(text, lang).unwrap_or(Value::Null),
        ValueType::Money => parse_money(text, lang).unwrap_or(Value::Null),
        ValueType::Phone => parse_phone(text, dest.phone_region.as_deref()).map(|p| json!(p)).unwrap_or(Value::Null),
        ValueType::Name => parse_name(text),
        ValueType::Text | ValueType::Address | ValueType::Place => json!(text.trim()),
        ValueType::Email => parse_email(text).map(|e| json!(e)).unwrap_or(Value::Null),
        ValueType::Choice => {
            let t = text.trim();
            if t.is_empty() {
                Value::Null
            } else {
                json!(t)
            }
        }
        ValueType::Bool => parse_bool(text).map(|b| json!(b)).unwrap_or(Value::Null),
        ValueType::Ref => parse_ref(text).map(|r| json!(r)).unwrap_or(Value::Null),
    }
}

fn hhmm(h: u32, m: u32) -> String {
    format!("{h:02}:{m:02}")
}

fn ymd(d: NaiveDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

// ---------------------------------------------------------------- numbers

fn cjk_digit(c: char) -> Option<u32> {
    match c {
        '零' | '〇' => Some(0),
        '一' => Some(1),
        '二' | '兩' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

/// A CJK number at `i`, including 十百千萬. Its value and length in characters.
fn read_cjk(c: &[char], i: usize) -> Option<(u64, usize)> {
    let start = c.get(i).copied()?;
    if cjk_digit(start).is_none() && start != '十' {
        return None;
    }
    let mut j = i;
    let mut total: u64 = 0;
    let mut section: u64 = 0;
    let mut current: Option<u64> = None;
    let mut saw = false;
    while j < c.len() {
        let ch = c[j];
        if ch == '零' || ch == '〇' {
            current = None;
            saw = true;
            j += 1;
            continue;
        }
        if let Some(d) = cjk_digit(ch) {
            if current.is_some() {
                break;
            }
            current = Some(u64::from(d));
            saw = true;
            j += 1;
            continue;
        }
        let place: u64 = match ch {
            '十' => 10,
            '百' => 100,
            '千' => 1000,
            '万' | '萬' => 10_000,
            _ => break,
        };
        saw = true;
        if place == 10_000 {
            let chunk = section + current.unwrap_or(0);
            total = total.saturating_add(if chunk == 0 { 1 } else { chunk }.saturating_mul(10_000));
            section = 0;
            current = None;
        } else {
            section = section.saturating_add(current.unwrap_or(1).saturating_mul(place));
            current = None;
        }
        j += 1;
    }
    if !saw || j == i {
        return None;
    }
    Some((total + section + current.unwrap_or(0), j - i))
}

/// A digit run at `i` (any Nd block), up to `max` digits.
fn read_digits(c: &[char], i: usize, max: usize) -> Option<(u64, usize)> {
    let d = digit(*c.get(i)?)?;
    let mut v = u64::from(d);
    let mut n = 1;
    while n < max {
        let Some(d) = c.get(i + n).copied().and_then(digit) else { break };
        v = v.checked_mul(10)?.checked_add(u64::from(d))?;
        n += 1;
    }
    Some((v, n))
}

fn read_number(c: &[char], i: usize) -> Option<(u64, usize)> {
    if c.get(i).copied().is_some_and(|ch| digit(ch).is_some()) {
        return read_digits(c, i, 12);
    }
    read_cjk(c, i)
}

/// Latin number words already in the preflight list, 1 to 12. Words that are
/// also other words ("un", "um", "ein") are left out: those languages still
/// parse digits.
fn latin_number(word: &str) -> Option<u32> {
    Some(match word {
        "one" | "uno" | "una" | "uma" => 1,
        "two" | "dos" | "deux" | "zwei" | "dois" | "duas" => 2,
        "three" | "tres" | "trois" | "drei" | "três" => 3,
        "four" | "cuatro" | "quatre" | "vier" | "quatro" => 4,
        "five" | "cinco" | "cinq" | "fünf" => 5,
        // Spanish and Portuguese seis is 6, not 5.
        "six" | "seis" | "sechs" => 6,
        "seven" | "siete" | "sept" | "sieben" | "sete" => 7,
        "eight" | "ocho" | "huit" | "acht" | "oito" => 8,
        "nine" | "nueve" | "neuf" | "neun" | "nove" => 9,
        "ten" | "diez" | "dix" | "zehn" | "dez" => 10,
        "eleven" | "once" | "onze" | "elf" => 11,
        "twelve" | "doce" | "doze" | "douze" | "zwölf" => 12,
        _ => return None,
    })
}

fn ko_hour(word: &str) -> Option<u32> {
    crate::core_pack::words::preflight::KO_HOURS.iter().position(|w| *w == word).map(|i| (i as u32) + 1)
}

fn parse_count(text: &str, _lang: Lang) -> Option<u64> {
    let t = text.trim();
    let c: Vec<char> = t.chars().collect();
    if let Some((n, len)) = read_number(&c, 0) {
        let rest = c[len..].iter().collect::<String>();
        let rest = rest.trim();
        if rest.is_empty() || is_count_unit(rest) {
            return Some(n);
        }
    }
    let low = t.to_lowercase();
    if !low.contains(' ') {
        if let Some(n) = latin_number(&low) {
            return Some(u64::from(n));
        }
        if let Some(n) = ko_hour(&low) {
            return Some(u64::from(n));
        }
    }
    None
}

fn is_count_unit(rest: &str) -> bool {
    matches!(rest, "位" | "人" | "个" | "個" | "名" | "명" | "인")
}

// ---------------------------------------------------------------- time

#[derive(Clone, Copy)]
enum Marker {
    Am,
    Morning,
    /// Afternoon: pm, 下午, 午後. 12 is noon.
    Pm,
    /// Evening and night: 晚上, 半夜, 深夜, 夜. 12 is midnight, 0–5 stay small.
    Night,
    Noon,
}

#[derive(Clone, Copy)]
struct Clock {
    h: u32,
    m: u32,
    /// Hour as written, before a part-of-day marker.
    raw: u32,
    own_marker: bool,
    /// 1–11 with no marker and not a zero-padded 24-hour clock.
    ambiguous: bool,
    /// Days after the named date. Evening midnight is 1.
    day_off: i64,
}

fn finish_clock(raw: u32, m: u32, marker: Option<Marker>, padded: bool) -> Option<Clock> {
    let h = apply_marker(raw, marker)?;
    let ambiguous = marker.is_none() && !padded && (1..=11).contains(&raw);
    Some(Clock {
        h,
        m,
        raw,
        own_marker: marker.is_some(),
        ambiguous,
        day_off: i64::from(midnight_roll(raw, marker)),
    })
}

fn time_value(c: &Clock) -> Value {
    if !c.ambiguous {
        return json!(hhmm(c.h, c.m));
    }
    json!({
        "h": c.h,
        "m": c.m,
        "ambiguous_ampm": true,
        "candidates": [hhmm(c.h, c.m), hhmm(c.h + 12, c.m)],
    })
}

fn apply_marker(h: u32, marker: Option<Marker>) -> Option<u32> {
    if h >= 24 {
        return None;
    }
    Some(match marker {
        Some(Marker::Am) => {
            if h == 12 {
                0
            } else {
                h
            }
        }
        Some(Marker::Morning) | None => h,
        // 下午12點, 12pm, 午後12時: noon.
        Some(Marker::Pm) => {
            if h < 12 {
                h + 12
            } else {
                h
            }
        }
        // 晚上十二點 is midnight; 半夜一點, 深夜1時 are 01:00; 夜7時 is 19:00.
        Some(Marker::Night) => {
            if h == 12 {
                0
            } else if h <= 5 {
                h
            } else if h < 12 {
                h + 12
            } else {
                h
            }
        }
        Some(Marker::Noon) => {
            if h <= 5 {
                h + 12
            } else {
                h
            }
        }
    })
}

/// Evening 12 is the next calendar day's 00:00. 凌晨十二點 stays on the named day.
fn midnight_roll(raw: u32, marker: Option<Marker>) -> bool {
    raw == 12 && matches!(marker, Some(Marker::Night))
}

fn is_hour_char(c: char) -> bool {
    matches!(c, '點' | '点' | '時' | '时' | '시')
}

fn hours_long(c: &[char], hour: usize) -> bool {
    match (c.get(hour), c.get(hour + 1)) {
        (Some('時' | '时'), Some('間' | '间')) | (Some('시'), Some('간')) => true,
        (Some('點' | '点'), Some('鐘' | '钟')) => matches!(c.get(hour + 2), Some('久' | '頭' | '头')),
        _ => false,
    }
}

fn skip_spaces(c: &[char], mut i: usize) -> usize {
    while c.get(i) == Some(&' ') {
        i += 1;
    }
    i
}

fn marker_before(c: &[char], i: usize) -> Option<Marker> {
    // Look back, but not across a previous time or a range separator: "晚上十一點到一點"
    // must not paint the second hour with 晚上.
    let start = i.saturating_sub(16);
    let mut from = start;
    for (offset, ch) in c[start..i].iter().enumerate() {
        if is_hour_char(*ch) || matches!(*ch, ':' | '：' | '-' | '–' | '—' | '～' | '〜' | '/' | '到' | '至') {
            from = start + offset + 1;
        }
    }
    let pre: String = c[from..i].iter().collect();
    let low = pre.to_lowercase();
    let cut = if let Some(rel) = low.rfind("to") {
        let after = rel + 2;
        let word = (rel == 0 || !low[..rel].chars().next_back().is_some_and(|ch| ch.is_ascii_alphabetic()))
            && low[after..].chars().next().is_none_or(|ch| !ch.is_ascii_alphabetic());
        if word { low[after..].to_string() } else { low }
    } else {
        low
    };
    marker_in(&pre, &cut)
}

fn marker_in(pre: &str, low: &str) -> Option<Marker> {
    // Noon before night: 中午 is not 晚上.
    if pre.contains("中午") || pre.contains("正午") || pre.contains("점심") || has_phrase(low, "noon") || has_phrase(low, "mediodía") || has_phrase(low, "mediodia") || has_phrase(low, "midi") {
        return Some(Marker::Noon);
    }
    // Morning before Am so 明早十二點 is noon, not midnight. 凌晨 stays Am.
    if pre.contains("今早") || pre.contains("明早") || pre.contains("明朝") || pre.contains("上午") || pre.contains("早上") || pre.contains("早晨") || pre.contains("清晨") || pre.contains("아침") || has_phrase(low, "morning") {
        return Some(Marker::Morning);
    }
    if pre.contains("凌晨") || pre.contains("午前") || pre.contains("오전") {
        return Some(Marker::Am);
    }
    late_marker(pre, low)
}

/// Afternoon words before evening ones would make 今晚 an afternoon; evening
/// and night words are checked first, then the afternoon ones.
fn late_marker(pre: &str, low: &str) -> Option<Marker> {
    const NIGHT_CJK: &[&str] = &[
        "半夜", "午夜", "深夜", "夜裡", "夜里", "夜間", "夜间", "今夜", "今晚", "明晚", "晚上", "晚間", "晚间", "夜中", "真夜中", "晩", "夜", "저녁", "밤", "심야", "한밤",
    ];
    const NIGHT_LATIN: &[&str] = &[
        "midnight", "medianoche", "minuit", "mitternacht", "mezzanotte", "abends", "nachts", "soir", "noche", "night", "evening",
    ];
    if NIGHT_CJK.iter().any(|w| pre.contains(w)) || NIGHT_LATIN.iter().any(|w| has_phrase(low, w)) {
        return Some(Marker::Night);
    }
    const AFTERNOON_CJK: &[&str] = &["傍晚", "下午", "午後", "午后", "夕方", "오후"];
    const AFTERNOON_LATIN: &[&str] = &["afternoon", "tarde", "nachmittags", "après-midi", "apres-midi", "pomeriggio"];
    if AFTERNOON_CJK.iter().any(|w| pre.contains(w)) || AFTERNOON_LATIN.iter().any(|w| has_phrase(low, w)) {
        return Some(Marker::Pm);
    }
    None
}

fn marker_after_text(rest: &str) -> Option<Marker> {
    let low = rest.trim_start().to_lowercase();
    if low.starts_with("pm") || low.starts_with("p.m") {
        return Some(Marker::Pm);
    }
    if low.starts_with("am") || low.starts_with("a.m") {
        return Some(Marker::Am);
    }
    if crate::core_pack::words::preflight::PM.iter().any(|p| low.starts_with(&p.to_lowercase())) {
        return Some(Marker::Pm);
    }
    if crate::core_pack::words::preflight::MORNING.iter().any(|p| low.starts_with(&p.to_lowercase())) {
        return Some(Marker::Morning);
    }
    const NIGHT: &[&str] = &["вечера", "مساء", "בערב", "शाम", "midnight", "medianoche", "minuit", "mitternacht", "mezzanotte", "nachts", "noche", "soir"];
    const PM: &[&str] = &["μ.μ", "μμ", "บ่าย", "ညနေ"];
    const AM: &[&str] = &["утра", "π.μ", "πμ", "صباح", "בבוקר", "सुबह", "เช้า"];
    if NIGHT.iter().any(|p| low.starts_with(p)) {
        return Some(Marker::Night);
    }
    if PM.iter().any(|p| low.starts_with(p)) {
        return Some(Marker::Pm);
    }
    if AM.iter().any(|p| low.starts_with(p)) {
        return Some(Marker::Am);
    }
    None
}

fn ampm_len(c: &[char], at: usize) -> Option<(Marker, usize)> {
    let j = skip_spaces(c, at);
    let word: String = c[j.min(c.len())..].iter().take(4).collect::<String>().to_lowercase();
    let (marker, n) = if word.starts_with("p.m") || word.starts_with("a.m") {
        let m = if word.starts_with('p') { Marker::Pm } else { Marker::Am };
        (m, 3 + usize::from(c.get(j + 3) == Some(&'.')))
    } else if word.starts_with("pm") {
        (Marker::Pm, 2)
    } else if word.starts_with("am") {
        (Marker::Am, 2)
    } else {
        return None;
    };
    let end = j + n;
    if c.get(end).is_some_and(|ch| ch.is_ascii_alphabetic()) {
        return None;
    }
    Some((marker, end))
}

fn hour_unit_end(c: &[char], after: usize) -> Option<usize> {
    let j = skip_spaces(c, after);
    for unit in ["uhr", "uur", "giờ", "h"] {
        let n = unit.chars().count();
        let word: String = c[j.min(c.len())..].iter().take(n).collect::<String>().to_lowercase();
        if word == unit && !c.get(j + n).is_some_and(|x| x.is_alphabetic()) {
            return Some(j + n);
        }
    }
    None
}

/// The times named in `text`, in order.
fn clocks_in(text: &str) -> Vec<Clock> {
    let c: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        // Never retry a suffix of a rejected number, its minutes included.
        if inside_number(&c, i) {
            i += 1;
            continue;
        }
        if let Some((clock, end)) = clock_at(&c, i) {
            if !out.iter().any(|k: &Clock| k.h == clock.h && k.m == clock.m) {
                out.push(clock);
            }
            i = end.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}

/// `i` is inside a number begun before it: after a digit, after the `:` or
/// `.` of "25:30" or "25.08", or inside a CJK number ("二十五" is not "十五").
fn inside_number(c: &[char], i: usize) -> bool {
    if i == 0 {
        return false;
    }
    let prev = c[i - 1];
    if digit(c[i]).is_some() {
        return digit(prev).is_some() || (matches!(prev, ':' | '：' | '.') && i >= 2 && digit(c[i - 2]).is_some());
    }
    if !cjk_numeral(c[i]) || !cjk_numeral(prev) {
        return false;
    }
    let mut start = i - 1;
    while start > 0 && cjk_numeral(c[start - 1]) {
        start -= 1;
    }
    read_cjk(c, start).is_some_and(|(_, n)| start + n > i)
}

fn clock_at(c: &[char], i: usize) -> Option<(Clock, usize)> {
    if let Some(found) = ko_clock(c, i) {
        return Some(found);
    }
    if let Some(found) = word_clock(c, i) {
        return Some(found);
    }
    let (h_raw, len) = hour_number(c, i)?;
    if h_raw > 24 {
        return None;
    }
    let after = i + len;
    let padded = len == 2 && matches!(c.get(i), Some('0' | '０'));
    let marker_pre = marker_before(c, i);
    if let Some(found) = colon_clock(c, i, h_raw, len, marker_pre, padded) {
        return Some(found);
    }
    if let Some(found) = dot_clock(c, i, h_raw, len, marker_pre, padded) {
        return Some(found);
    }
    if is_hour_char(c.get(skip_spaces(c, after)).copied().unwrap_or(' ')) && !hours_long(c, skip_spaces(c, after)) {
        return cjk_clock(c, i, h_raw, marker_pre);
    }
    if let Some(unit_end) = hour_unit_end(c, after) {
        return unit_clock(c, i, h_raw, unit_end, marker_pre, padded);
    }
    if let Some((marker, end)) = ampm_len(c, after) {
        let clock = finish_clock(h_raw, 0, Some(marker), padded)?;
        return Some((clock, end));
    }
    if (1..=12).contains(&h_raw) && len <= 2 {
        let rest: String = c[after..].iter().collect();
        if let Some(marker) = marker_after_text(&rest) {
            let clock = finish_clock(h_raw, 0, Some(marker), padded)?;
            return Some((clock, after));
        }
    }
    None
}

fn hour_number(c: &[char], i: usize) -> Option<(u32, usize)> {
    if digit(c.get(i).copied()?).is_some() {
        let (v, n) = read_digits(c, i, 2)?;
        if n > 2 || v > 24 {
            return None;
        }
        // Don't take the first two digits of a longer run ("2026").
        if c.get(i + n).copied().is_some_and(|ch| digit(ch).is_some()) {
            return None;
        }
        return Some((v as u32, n));
    }
    let (v, n) = read_cjk(c, i)?;
    if v > 24 {
        return None;
    }
    Some((v as u32, n))
}

fn colon_clock(c: &[char], i: usize, h_raw: u32, len: usize, marker_pre: Option<Marker>, padded: bool) -> Option<(Clock, usize)> {
    let after = i + len;
    if !matches!(c.get(after), Some(':' | '：')) {
        return None;
    }
    let (m, mn) = read_digits(c, after + 1, 2)?;
    if mn != 2 || m >= 60 || c.get(after + 1 + mn).copied().is_some_and(|ch| digit(ch).is_some()) {
        return None;
    }
    let end0 = after + 1 + mn;
    let (marker, end) = match ampm_len(c, end0) {
        Some((mkr, end)) => (Some(mkr), end),
        None => (marker_pre.or_else(|| marker_after_text(&c[end0..].iter().collect::<String>())), end0),
    };
    let clock = finish_clock(h_raw, m as u32, marker, padded)?;
    Some((clock, end))
}

fn dot_clock(c: &[char], i: usize, h_raw: u32, len: usize, marker_pre: Option<Marker>, padded: bool) -> Option<(Clock, usize)> {
    let after = i + len;
    if c.get(after) != Some(&'.') {
        return None;
    }
    let (m, mn) = read_digits(c, after + 1, 2)?;
    if mn != 2 || m >= 60 || c.get(after + 1 + mn).copied().is_some_and(|ch| digit(ch).is_some()) {
        return None;
    }
    let end0 = after + 1 + mn;
    // "20.12.2026" is a date. A third segment that is a year is not minutes.
    if c.get(end0) == Some(&'.') {
        if let Some((y, yn)) = read_digits(c, end0 + 1, 4) {
            if (2..=4).contains(&yn) && (y >= 1900 || yn <= 2) && (1..=31).contains(&h_raw) && m <= 12 {
                return None;
            }
        }
    }
    let suffix = ampm_len(c, end0);
    let marked = suffix.is_some() || marker_pre.is_some() || marker_after_text(&c[end0..].iter().collect::<String>()).is_some();
    // "19.30" is a time. "7.30" without a part of the day is a price.
    if h_raw < 13 && !marked {
        return None;
    }
    let (marker, end) = match suffix {
        Some((mkr, end)) => (Some(mkr), end),
        None => (marker_pre.or_else(|| marker_after_text(&c[end0..].iter().collect::<String>())), end0),
    };
    let clock = finish_clock(h_raw, m as u32, marker, padded)?;
    Some((clock, end))
}

fn cjk_clock(c: &[char], i: usize, h_raw: u32, marker_pre: Option<Marker>) -> Option<(Clock, usize)> {
    let after = skip_spaces(c, i + hour_number(c, i)?.1);
    if !is_hour_char(c.get(after).copied()?) || hours_long(c, after) {
        return None;
    }
    let mut j = after + 1;
    let mut m = 0u32;
    let half = skip_spaces(c, j);
    if matches!(c.get(half), Some('半') | Some('반')) {
        m = 30;
        j = half + 1;
    } else if let Some((mv, l2)) = read_number(c, j) {
        let k = j + l2;
        if mv < 60 && matches!(c.get(k), Some('分') | Some('분')) {
            m = mv as u32;
            j = k + 1;
        }
    }
    let rest: String = c[j..].iter().collect();
    let marker = marker_pre.or_else(|| marker_after_text(&rest));
    let clock = finish_clock(h_raw, m, marker, false)?;
    Some((clock, j))
}

fn unit_clock(c: &[char], i: usize, h_raw: u32, unit_end: usize, marker_pre: Option<Marker>, padded: bool) -> Option<(Clock, usize)> {
    let k = skip_spaces(c, unit_end);
    let mut m = 0u32;
    let mut j = unit_end;
    if let Some((mv, l2)) = read_digits(c, k, 2) {
        if l2 == 2 && mv < 60 && !c.get(k + 2).copied().is_some_and(|ch| digit(ch).is_some()) {
            m = mv as u32;
            j = k + 2;
        }
    }
    let rest: String = c[j..].iter().collect();
    let marker = marker_pre.or_else(|| marker_after_text(&rest));
    let clock = finish_clock(h_raw, m, marker, padded)?;
    Some((clock, j.max(i + 1)))
}

fn ko_clock(c: &[char], i: usize) -> Option<(Clock, usize)> {
    if i > 0 && c[i - 1].is_alphanumeric() {
        return None;
    }
    let rest: String = c[i..].iter().take(4).collect();
    let (word, hour) = crate::core_pack::words::preflight::KO_HOURS.iter().filter_map(|w| rest.starts_with(w).then_some((*w, ko_hour(w)?))).max_by_key(|(w, _)| w.chars().count())?;
    let j = i + word.chars().count();
    let j = skip_spaces(c, j);
    if c.get(j) != Some(&'시') || hours_long(c, j) {
        return None;
    }
    let mut k = j + 1;
    let mut m = 0u32;
    let half = skip_spaces(c, k);
    if c.get(half) == Some(&'반') {
        m = 30;
        k = half + 1;
    }
    let marker = marker_before(c, i);
    let clock = finish_clock(hour, m, marker, false)?;
    Some((clock, k))
}

fn word_clock(c: &[char], i: usize) -> Option<(Clock, usize)> {
    if i > 0 && (c[i - 1].is_alphanumeric() || c[i - 1] == '\'') {
        return None;
    }
    let mut j = i;
    while j < c.len() && c[j].is_alphabetic() {
        j += 1;
    }
    if j == i {
        return None;
    }
    let word: String = c[i..j].iter().collect::<String>().to_lowercase();
    let hour = latin_number(&word)?;
    let k = skip_spaces(c, j);
    let rest: String = c[k..].iter().take(16).collect::<String>().to_lowercase();
    let marker = if rest.starts_with("o'clock") || rest.starts_with("uhr") {
        marker_before(c, i).or_else(|| marker_after_text(&c[k..].iter().collect::<String>()))
    } else {
        ampm_len(c, j).map(|(m, _)| m).or_else(|| marker_after_text(&rest)).or_else(|| marker_before(c, i))
    };
    if ampm_len(c, j).is_none() && !rest.starts_with("o'clock") && !rest.starts_with("uhr") && marker.is_none() {
        return None;
    }
    let end = ampm_len(c, j).map(|(_, e)| e).unwrap_or(j);
    let clock = finish_clock(hour, 0, marker, false)?;
    Some((clock, end))
}

fn parse_time(text: &str) -> Option<Value> {
    let clocks = clocks_in(text);
    if clocks.len() == 1 {
        return Some(time_value(&clocks[0]));
    }
    // "7 到 8 點": the hour mark sits on the second number only.
    range_hours(text).map(|(a, _)| time_value(&a))
}

/// Later than `first`, the nearest reading of an unmarked hour (`raw` or `raw+12`).
fn nearest_later(first_h: u32, first_m: u32, first_off: i64, raw: u32, m: u32) -> Option<(u32, i64)> {
    let first = first_off * 1440 + i64::from(first_h) * 60 + i64::from(first_m);
    let mut hours = vec![raw];
    if (1..=11).contains(&raw) {
        hours.push(raw + 12);
    }
    if raw == 12 {
        hours.push(0);
    }
    let mut best: Option<(i64, u32, i64)> = None;
    for h in hours {
        if h >= 24 {
            continue;
        }
        for off in [0_i64, 1] {
            let mins = off * 1440 + i64::from(h) * 60 + i64::from(m);
            if mins > first && best.is_none_or(|(b, _, _)| mins < b) {
                best = Some((mins, h, off));
            }
        }
    }
    best.map(|(_, h, off)| (h, off))
}

fn settle_second(a: &Clock, b: &mut Clock) {
    if !b.own_marker && !a.ambiguous && (1..=12).contains(&b.raw) {
        if let Some((h, off)) = nearest_later(a.h, a.m, a.day_off, b.raw, b.m) {
            b.h = h;
            b.day_off = off;
            b.ambiguous = false;
            return;
        }
    }
    if b.day_off == 0 && a.day_off == 0 && (b.h, b.m) < (a.h, a.m) {
        b.day_off = 1;
    }
}

fn range_hours(text: &str) -> Option<(Clock, Clock)> {
    let clocks = clocks_in(text);
    if clocks.len() >= 2 {
        let a = clocks[0];
        let mut b = clocks[1];
        settle_second(&a, &mut b);
        return Some((a, b));
    }
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if let Some((h1, n1)) = hour_number(&c, i) {
            let j = skip_spaces(&c, i + n1);
            if let Some(sep) = sep_at(&c, j) {
                let k = skip_spaces(&c, j + sep);
                if let Some((h2, n2)) = hour_number(&c, k) {
                    let after = skip_spaces(&c, k + n2);
                    if is_hour_char(c.get(after).copied().unwrap_or(' ')) || ampm_len(&c, after).is_some() {
                        let marker1 = marker_before(&c, i);
                        let own2 = marker_before(&c, k);
                        let end = ampm_len(&c, after).map(|(_, e)| e).unwrap_or(after + 1);
                        let tail = marker_after_text(&c[end.min(c.len())..].iter().collect::<String>()).filter(|_| own2.is_none());
                        let m2 = if c.get(after + 1) == Some(&'半') { 30 } else { 0 };
                        let a = finish_clock(h1, 0, marker1.or(tail), false)?;
                        let mut b = finish_clock(h2, m2, own2.or(tail), false)?;
                        settle_second(&a, &mut b);
                        return Some((a, b));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn sep_at(c: &[char], i: usize) -> Option<usize> {
    let rest: String = c[i..].iter().take(4).collect();
    if rest.starts_with("到") || rest.starts_with("至") {
        return Some(1);
    }
    let low = rest.to_lowercase();
    if low.starts_with("to") && !c.get(i + 2).is_some_and(|ch| ch.is_ascii_alphabetic()) {
        return Some(2);
    }
    if matches!(c.get(i), Some('-' | '–' | '—' | '～' | '〜')) {
        return Some(1);
    }
    None
}

// ---------------------------------------------------------------- dates

struct DayHit {
    day: NaiveDate,
    /// Counted from a today (whose today matters). An absolute calendar day is not.
    relative: bool,
}

fn base_day(dest: &Destination) -> (NaiveDate, bool) {
    match dest.day {
        Some(d) => (d, false),
        None => (dest.owner_day, true),
    }
}

fn add_days(d: NaiveDate, n: i64) -> Option<NaiveDate> {
    d.checked_add_signed(chrono::Duration::days(n))
}

/// `(phrase, day offset, only this language)`. A language of `None` is safe in
/// any text: the phrase is not a Latin word that means something else.
fn rel_words(_lang: Lang) -> Vec<(&'static str, i64)> {
    let mut v = vec![
        ("大後天", 3),
        ("大后天", 3),
        ("後天", 2),
        ("后天", 2),
        ("明天", 1),
        ("明日", 1),
        ("明晚", 1),
        ("明早", 1),
        ("明朝", 1),
        ("あした", 1),
        ("今天", 0),
        ("今日", 0),
        ("今晚", 0),
        ("今早", 0),
        ("昨天", -1),
        ("昨天", -1),
        ("前天", -2),
        ("明後日", 2),
        ("あさって", 2),
        ("昨日", -1),
        ("今夜", 0),
        ("모레", 2),
        ("내일", 1),
        ("오늘", 0),
        ("어제", -1),
        ("послезавтра", 2),
        ("завтра", 1),
        ("сегодня", 0),
        ("вчера", -1),
        ("μεθαύριο", 2),
        ("αύριο", 1),
        ("σήμερα", 0),
        ("χθες", -1),
        ("بعد غد", 2),
        ("غداً", 1),
        ("غدًا", 1),
        ("غدا", 1),
        ("اليوم", 0),
        ("أمس", -1),
        ("מחרתיים", 2),
        ("מחר", 1),
        ("היום", 0),
        ("אתמול", -1),
        ("आज", 0),
        ("มะรืนนี้", 2),
        ("พรุ่งนี้", 1),
        ("วันนี้", 0),
        ("เมื่อวาน", -1),
        ("မနက်ဖြန်", 1),
        ("ယနေ့", 0),
        ("မနေ့က", -1),
    ];
    let latin: &[(&str, i64, Lang)] = &[
        ("day after tomorrow", 2, Lang::En),
        ("tomorrow", 1, Lang::En),
        ("tonight", 0, Lang::En),
        ("today", 0, Lang::En),
        ("yesterday", -1, Lang::En),
        ("pasado mañana", 2, Lang::Es),
        ("mañana", 1, Lang::Es),
        ("hoy", 0, Lang::Es),
        ("ayer", -1, Lang::Es),
        ("après-demain", 2, Lang::Fr),
        ("apres-demain", 2, Lang::Fr),
        ("aujourd'hui", 0, Lang::Fr),
        ("demain", 1, Lang::Fr),
        ("hier", -1, Lang::Fr),
        ("übermorgen", 2, Lang::De),
        ("heute", 0, Lang::De),
        ("morgen", 1, Lang::De),
        ("gestern", -1, Lang::De),
        ("depois de amanhã", 2, Lang::Pt),
        ("amanhã", 1, Lang::Pt),
        ("hoje", 0, Lang::Pt),
        ("ontem", -1, Lang::Pt),
        ("ngày kia", 2, ext("vi")),
        ("ngày mai", 1, ext("vi")),
        ("hôm nay", 0, ext("vi")),
        ("hôm qua", -1, ext("vi")),
        ("hari ini", 0, ext("id")),
        ("besok", 1, ext("id")),
        ("kemarin", -1, ext("id")),
    ];
    // Mixed language is common: "tomorrow 7pm" with lang=zh still names tomorrow.
    for (w, n, _) in latin {
        v.push((*w, *n));
    }
    v
}

fn ext(code: &str) -> Lang {
    Lang::parse_any(code).unwrap_or(Lang::En)
}

fn has_phrase(text: &str, phrase: &str) -> bool {
    let cjk = phrase.chars().any(|c| (c as u32) >= 0x2E80 || (c as u32) >= 0x0590 && (c as u32) <= 0x08FF);
    if cjk || phrase.chars().any(|c| (c as u32) > 0x24F) {
        return text.contains(phrase);
    }
    let low = text.to_lowercase();
    let p = phrase.to_lowercase();
    low.match_indices(&p).any(|(i, _)| {
        let before = low[..i].chars().next_back();
        let after = low[i + p.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '\'') && !after.is_some_and(|c| c.is_alphanumeric() || c == '\'')
    })
}

fn weekday_hits(text: &str, base: NaiveDate) -> Vec<NaiveDate> {
    let mut out = Vec::new();
    if let Some(d) = zh_weekday(text, base) {
        out.push(d);
    }
    if let Some(d) = ja_weekday(text, base) {
        out.push(d);
    }
    if let Some(d) = ko_weekday(text, base) {
        out.push(d);
    }
    if let Some(d) = latin_weekday(text, base) {
        out.push(d);
    }
    out.sort();
    out.dedup();
    out
}

fn zh_weekday(text: &str, base: NaiveDate) -> Option<NaiveDate> {
    let c: Vec<char> = text.chars().collect();
    let markers: &[(&str, usize)] = &[("星期", 2), ("禮拜", 2), ("礼拜", 2), ("週", 1), ("周", 1)];
    for i in 0..c.len() {
        for (m, n) in markers {
            let mw: Vec<char> = m.chars().collect();
            if c.get(i..i + n).is_some_and(|w| w == mw.as_slice()) {
                let day = c.get(i + n).copied()?;
                let wd = zh_wd(day)?;
                let pre: String = c[i.saturating_sub(2)..i].iter().collect();
                let off = week_off(&pre);
                let day = place_weekday(base, wd, off);
                // 這週五 said on a Sunday means the coming Friday, as 這個星期五 does,
                // not the Friday already past in this ISO week.
                if off == Some(0) && day < base {
                    return Some(place_weekday(base, wd, None));
                }
                return Some(day);
            }
        }
    }
    None
}

fn zh_wd(c: char) -> Option<chrono::Weekday> {
    use chrono::Weekday::{Fri, Mon, Sat, Sun, Thu, Tue, Wed};
    Some(match c {
        '一' => Mon,
        '二' => Tue,
        '三' => Wed,
        '四' => Thu,
        '五' => Fri,
        '六' => Sat,
        '日' | '天' => Sun,
        _ => return None,
    })
}

fn week_off(pre: &str) -> Option<i64> {
    if pre.ends_with("下下") {
        Some(2)
    } else if pre.ends_with('下') {
        Some(1)
    } else if pre.ends_with('上') {
        Some(-1)
    } else if pre.ends_with('這') || pre.ends_with('这') || pre.ends_with('本') {
        Some(0)
    } else {
        None
    }
}

fn place_weekday(base: NaiveDate, wd: chrono::Weekday, off: Option<i64>) -> NaiveDate {
    match off {
        Some(weeks) => {
            let monday = base - chrono::Duration::days(i64::from(base.weekday().num_days_from_monday()));
            monday + chrono::Duration::days(7 * weeks + i64::from(wd.num_days_from_monday()))
        }
        None => {
            let delta = (7 + wd.num_days_from_monday() - base.weekday().num_days_from_monday()) % 7;
            base + chrono::Duration::days(i64::from(delta))
        }
    }
}

fn ja_weekday(text: &str, base: NaiveDate) -> Option<NaiveDate> {
    use chrono::Weekday::{Fri, Mon, Sat, Sun, Thu, Tue, Wed};
    let names = [('月', Mon), ('火', Tue), ('水', Wed), ('木', Thu), ('金', Fri), ('土', Sat), ('日', Sun)];
    let at = text.find('曜')?;
    let before = &text[..at];
    let (ch, _) = before.chars().next_back().map(|c| (c, ())).or_else(|| {
        before.strip_suffix('の').and_then(|s| s.chars().next_back()).map(|c| (c, ()))
    })?;
    let wd = names.iter().find(|(c, _)| *c == ch)?.1;
    let off = if before.contains("再来週") || before.contains("再来周") {
        Some(2)
    } else if before.contains("来週") || before.contains("来周") {
        Some(1)
    } else if before.contains("先週") || before.contains("先週") {
        Some(-1)
    } else if before.contains("今週") || before.contains("今週") {
        Some(0)
    } else {
        None
    };
    Some(place_weekday(base, wd, off))
}

fn ko_weekday(text: &str, base: NaiveDate) -> Option<NaiveDate> {
    use chrono::Weekday::{Fri, Mon, Sat, Sun, Thu, Tue, Wed};
    let names = [("월요일", Mon), ("화요일", Tue), ("수요일", Wed), ("목요일", Thu), ("금요일", Fri), ("토요일", Sat), ("일요일", Sun)];
    let (wd, at) = names.iter().filter_map(|(n, wd)| text.find(n).map(|i| (*wd, i))).min_by_key(|(_, i)| *i)?;
    let pre = &text[..at];
    let off = if pre.contains("다다음") {
        Some(2)
    } else if pre.contains("다음") {
        Some(1)
    } else if pre.contains("지난") {
        Some(-1)
    } else if pre.contains("이번") {
        Some(0)
    } else {
        None
    };
    Some(place_weekday(base, wd, off))
}

fn latin_weekday(text: &str, base: NaiveDate) -> Option<NaiveDate> {
    use chrono::Weekday::{Fri, Mon, Sat, Sun, Thu, Tue, Wed};
    let names = [
        ("monday", Mon),
        ("tuesday", Tue),
        ("wednesday", Wed),
        ("thursday", Thu),
        ("friday", Fri),
        ("saturday", Sat),
        ("sunday", Sun),
        ("lunes", Mon),
        ("martes", Tue),
        ("miércoles", Wed),
        ("miercoles", Wed),
        ("jueves", Thu),
        ("viernes", Fri),
        ("sábado", Sat),
        ("sabado", Sat),
        ("domingo", Sun),
        ("lundi", Mon),
        ("mardi", Tue),
        ("mercredi", Wed),
        ("jeudi", Thu),
        ("vendredi", Fri),
        ("samedi", Sat),
        ("dimanche", Sun),
        ("montag", Mon),
        ("dienstag", Tue),
        ("mittwoch", Wed),
        ("donnerstag", Thu),
        ("freitag", Fri),
        ("samstag", Sat),
        ("sonntag", Sun),
    ];
    let low = text.to_lowercase();
    let (wd, at) = names.iter().filter_map(|(n, wd)| has_word_at(&low, n).map(|i| (*wd, i))).min_by_key(|(_, i)| *i)?;
    let pre = &low[..at];
    // English "this Friday" is today or the next such day, not the ISO week
    // (on a Sunday that week’s Friday is already past). zh_weekday does the
    // same for 這週五 when its ISO-week day is already past.
    let off = if pre.ends_with("next ") || pre.ends_with("próximo ") || pre.ends_with("proximo ") {
        Some(1)
    } else if pre.ends_with("este ") || pre.ends_with("cette ") {
        Some(0)
    } else if pre.ends_with("last ") {
        Some(-1)
    } else {
        None
    };
    Some(place_weekday(base, wd, off))
}

fn has_word_at(low: &str, word: &str) -> Option<usize> {
    low.match_indices(word).find(|(i, _)| {
        let before = low[..*i].chars().next_back();
        let after = low[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric()) && !after.is_some_and(|c| c.is_alphanumeric())
    }).map(|(i, _)| i)
}

fn absolute_dates(text: &str, base: NaiveDate) -> Vec<(NaiveDate, bool)> {
    let mut out: Vec<(NaiveDate, bool)> = date_runs(text, base).into_iter().filter_map(|r| match r {
        DateRun::Day(day, no_year) => Some((day, no_year)),
        DateRun::Bad { .. } => None,
    }).collect();
    out.sort();
    out.dedup();
    out
}

/// A date written in digits or as N月D日, read whole.
enum DateRun {
    /// A calendar day; true when no year was written.
    Day(NaiveDate, bool),
    /// Shaped as a date but no day. `sure` when every part is in range
    /// ("2026-02-30", "11/31"); not when it may be a number of another kind
    /// ("13/15", "2026-99-01", an order number).
    Bad { sure: bool },
}

/// Digit groups joined by one of `/ - .`, the same one throughout ("2026-12-21",
/// "11/31", "25.12.2026"): each group's value and digit count.
struct NumRun {
    start: usize,
    end: usize,
    sep: Option<char>,
    groups: Vec<(u64, usize)>,
}

fn num_runs(c: &[char]) -> Vec<NumRun> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if digit(c[i]).is_none() {
            i += 1;
            continue;
        }
        let start = i;
        let mut sep = None;
        let mut groups = Vec::new();
        loop {
            let (mut v, mut n) = (0u64, 0usize);
            while let Some(d) = c.get(i).copied().and_then(digit) {
                v = v.saturating_mul(10).saturating_add(u64::from(d));
                n += 1;
                i += 1;
            }
            groups.push((v, n));
            match (c.get(i).copied(), c.get(i + 1).copied().and_then(digit)) {
                (Some(s @ ('/' | '-' | '.')), Some(_)) if sep.is_none_or(|p| p == s) => {
                    sep = Some(s);
                    i += 1;
                }
                _ => break,
            }
        }
        out.push(NumRun { start, end: i, sep, groups });
    }
    out
}

/// The run goes on past a date: a letter, or its own joiner, right before
/// it, a letter right after it, or its joiner and more ("SN-2026-02-15",
/// "2026-02-15-A", "2/3rds"). "2026-12-21T19:00" still ends at the T, and
/// "12/20-12/22" is two dates.
fn run_extended(c: &[char], r: &NumRun) -> bool {
    let before = r.start.checked_sub(1).map(|k| c[k]);
    let after = c.get(r.end).copied();
    let next = c.get(r.end + 1).copied();
    let joiner = |ch: char| Some(ch) == r.sep || matches!(ch, '#' | '_' | '+');
    let iso_t = matches!(after, Some('T' | 't')) && next.is_some_and(|n| digit(n).is_some());
    before.is_some_and(|ch| ch.is_ascii_alphanumeric() || joiner(ch))
        || (after.is_some_and(|ch| ch.is_ascii_alphabetic()) && !iso_t)
        || (after.is_some_and(joiner) && next.is_some_and(char::is_alphanumeric))
}

/// Month and day of "A/B": the one over 12 is the day. Both 12 or less is not a guess.
fn month_day(a: u64, b: u64) -> Option<(u64, u64)> {
    match (a > 12, b > 12) {
        (false, false) => None,
        (true, false) => Some((b, a)),
        _ => Some((a, b)),
    }
}

fn judge_date(base: NaiveDate, year: Option<i32>, month: u64, day: u64) -> DateRun {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return DateRun::Bad { sure: false };
    }
    match date_with_year(base, month as u32, day as u32, year) {
        Some(d) => DateRun::Day(d, year.is_none()),
        None => DateRun::Bad { sure: true },
    }
}

fn date_run(c: &[char], r: &NumRun, base: NaiveDate) -> Option<DateRun> {
    let sep = r.sep?;
    if run_extended(c, r) {
        return None;
    }
    let year = |(v, n): (u64, usize)| (n == 4 && (1900..2200).contains(&v)).then_some(v as i32);
    let small = |(_, n): (u64, usize)| (1..=2).contains(&n);
    match *r.groups.as_slice() {
        // YYYY-MM-DD, YYYY/MM/DD, YYYY.MM.DD.
        [y, m, d] if year(y).is_some() && small(m) && small(d) => Some(judge_date(base, year(y), m.0, d.0)),
        // D.M.YYYY: with dots the day comes first.
        [d, m, y] if sep == '.' && small(d) && small(m) && year(y).is_some() => Some(judge_date(base, year(y), m.0, d.0)),
        // A/B/YYYY, A-B-YYYY.
        [a, b, y] if small(a) && small(b) && year(y).is_some() => month_day(a.0, b.0).map(|(m, d)| judge_date(base, year(y), m, d)),
        // A/B. Both over 31 is no date ("50/50").
        [a, b] if sep == '/' && small(a) && small(b) && (a.0 <= 31 || b.0 <= 31) => month_day(a.0, b.0).map(|(m, d)| judge_date(base, None, m, d)),
        // MM-DD that is no day ("02-30", "11-31"). One that is stays unread:
        // "10-12" is as likely a range.
        [m, d] if sep == '-' && m.1 == 2 && d.1 == 2 && (1..=12).contains(&m.0) && (1..=31).contains(&d.0) => {
            NaiveDate::from_ymd_opt(2028, m.0 as u32, d.0 as u32).is_none().then_some(DateRun::Bad { sure: false })
        }
        _ => None,
    }
}

fn cjk_numeral(ch: char) -> bool {
    cjk_digit(ch).is_some() || matches!(ch, '十' | '百' | '千' | '万' | '萬')
}

/// N月D日 / N月D號 at `i`, read from the start of its number only. No year,
/// and already past, means next year.
fn cjk_month_day(c: &[char], i: usize, base: NaiveDate) -> Option<(DateRun, usize)> {
    if i > 0 && (digit(c[i - 1]).is_some() || cjk_numeral(c[i - 1])) {
        return None;
    }
    let (mo, mn) = read_number(c, i)?;
    if c.get(i + mn) != Some(&'月') {
        return None;
    }
    let (d, dn) = read_number(c, i + mn + 1)?;
    if !matches!(c.get(i + mn + 1 + dn), Some('日' | '號' | '号')) {
        return None;
    }
    Some((judge_date(base, None, mo, d), mn + dn + 2))
}

/// Every date in `text`, each read whole: never a shorter one from inside it.
fn date_runs(text: &str, base: NaiveDate) -> Vec<DateRun> {
    let c: Vec<char> = text.chars().collect();
    let mut out: Vec<DateRun> = num_runs(&c).iter().filter_map(|r| date_run(&c, r, base)).collect();
    let mut i = 0;
    while i < c.len() {
        match cjk_month_day(&c, i, base) {
            Some((run, len)) => {
                out.push(run);
                i += len;
            }
            None => i += 1,
        }
    }
    out
}

/// A calendar day. With no year, a day already before `base` is next year.
fn date_with_year(base: NaiveDate, month: u32, day: u32, year: Option<i32>) -> Option<NaiveDate> {
    if let Some(y) = year {
        return NaiveDate::from_ymd_opt(y, month, day);
    }
    let this_year = NaiveDate::from_ymd_opt(base.year(), month, day)?;
    if this_year < base {
        NaiveDate::from_ymd_opt(base.year() + 1, month, day)
    } else {
        Some(this_year)
    }
}

fn month_name_date(text: &str, base: NaiveDate) -> Option<(NaiveDate, bool)> {
    const MONTHS: &[(&str, u32)] = &[
        ("january", 1),
        ("february", 2),
        ("march", 3),
        ("april", 4),
        ("may", 5),
        ("june", 6),
        ("july", 7),
        ("august", 8),
        ("september", 9),
        ("october", 10),
        ("november", 11),
        ("december", 12),
        ("enero", 1),
        ("febrero", 2),
        ("marzo", 3),
        ("abril", 4),
        ("mayo", 5),
        ("junio", 6),
        ("julio", 7),
        ("agosto", 8),
        ("septiembre", 9),
        ("octubre", 10),
        ("noviembre", 11),
        ("diciembre", 12),
        ("janvier", 1),
        ("février", 2),
        ("fevrier", 2),
        ("mars", 3),
        ("avril", 4),
        ("mai", 5),
        ("juin", 6),
        ("juillet", 7),
        ("août", 8),
        ("aout", 8),
        ("septembre", 9),
        ("octobre", 10),
        ("novembre", 11),
        ("décembre", 12),
        ("decembre", 12),
        ("januar", 1),
        ("februar", 2),
        ("märz", 3),
        ("maerz", 3),
        ("juni", 6),
        ("juli", 7),
        ("august", 8),
        ("oktober", 10),
        ("dezember", 12),
        ("janeiro", 1),
        ("fevereiro", 2),
        ("março", 3),
        ("marco", 3),
        ("maio", 5),
        ("junho", 6),
        ("julho", 7),
        ("setembro", 9),
        ("outubro", 10),
        ("novembro", 11),
        ("dezembro", 12),
    ];
    let low = text.to_lowercase();
    let (month, at, len) = MONTHS.iter().filter_map(|(name, month)| has_word_at(&low, name).map(|i| (*month, i, name.len()))).min_by_key(|(_, i, n)| (*i, std::cmp::Reverse(*n)))?;
    let day = day_near(&low, at, at + len)?;
    let year = year_near(&low, at, at + len);
    let found = date_with_year(base, month, day, year)?;
    Some((found, year.is_none()))
}

fn day_near(low: &str, start: usize, end: usize) -> Option<u32> {
    day_beside(low, start, true).or_else(|| day_beside(low, end, false))
}

fn day_beside(low: &str, edge: usize, before: bool) -> Option<u32> {
    let gap = if before { &low[..edge] } else { &low[edge..] };
    let trimmed = if before {
        gap.trim_end_matches(|ch: char| ch.is_whitespace() || ch == '.' || ch == ',')
    } else {
        gap.trim_start_matches(|ch: char| ch.is_whitespace() || ch == '.' || ch == ',')
    };
    let fillers = ["de", "of", "den", "le", "the", "el", "la"];
    let trimmed = if before {
        let mut s = trimmed;
        for f in fillers {
            if let Some(rest) = s.strip_suffix(f) {
                if rest.is_empty() || rest.ends_with(|ch: char| ch.is_whitespace()) {
                    s = rest.trim_end();
                    break;
                }
            }
        }
        s
    } else {
        let mut s = trimmed;
        for f in fillers {
            if let Some(rest) = s.strip_prefix(f) {
                if rest.is_empty() || rest.starts_with(|ch: char| ch.is_whitespace()) {
                    s = rest.trim_start();
                    break;
                }
            }
        }
        s
    };
    let digits: String = if before {
        trimmed.chars().rev().take_while(|ch| ch.is_ascii_digit()).collect::<String>().chars().rev().collect()
    } else {
        trimmed.chars().take_while(|ch| ch.is_ascii_digit()).collect()
    };
    let n: u32 = digits.parse().ok()?;
    (1..=31).contains(&n).then_some(n)
}

fn year_near(low: &str, start: usize, end: usize) -> Option<i32> {
    for slice in [low.get(end..)?, low.get(..start)?] {
        for word in slice.split(|ch: char| !ch.is_ascii_digit()) {
            if word.len() == 4 {
                if let Ok(y) = word.parse::<i32>() {
                    if (1900..2200).contains(&y) {
                        return Some(y);
                    }
                }
            }
        }
    }
    None
}

fn shifted_month_day(text: &str, base: NaiveDate) -> Option<NaiveDate> {
    const SHIFTS: &[(&str, i32)] = &[
        ("下下個月", 2),
        ("下下个月", 2),
        ("下個月", 1),
        ("下个月", 1),
        ("上個月", -1),
        ("上个月", -1),
        ("這個月", 0),
        ("这个月", 0),
        ("下月", 1),
        ("上月", -1),
        ("本月", 0),
        ("再来月", 2),
        ("来月", 1),
        ("先月", -1),
        ("今月", 0),
        ("next month", 1),
        ("prochain mois", 1),
        ("nächsten monat", 1),
        ("próximo mes", 1),
        ("proximo mes", 1),
    ];
    let low = text.to_lowercase();
    let c: Vec<char> = text.chars().collect();
    for (phrase, off) in SHIFTS {
        let at = if !phrase.is_ascii() {
            text.find(phrase).map(|b| text[..b].chars().count())
        } else {
            has_word_at(&low, phrase)
        };
        let Some(at) = at else { continue };
        let after = at + phrase.chars().count();
        let Some(day) = day_number_at(&c, after).or_else(|| day_number_before(&c, at)) else { continue };
        return date_in_shifted_month(base, *off, day);
    }
    None
}

fn day_number_at(c: &[char], mut i: usize) -> Option<u32> {
    i = skip_spaces(c, i);
    let (n, len) = read_number(c, i)?;
    if !(1..=31).contains(&n) {
        return None;
    }
    let after = c.get(i + len).copied();
    if after.is_some_and(|ch| digit(ch).is_some()) {
        return None;
    }
    Some(n as u32)
}

fn day_number_before(c: &[char], at: usize) -> Option<u32> {
    let mut i = at;
    while i > 0 && (c[i - 1].is_whitespace() || c[i - 1] == '的') {
        i -= 1;
    }
    let mut start = i;
    while start > 0 && (digit(c[start - 1]).is_some() || cjk_digit(c[start - 1]).is_some() || matches!(c[start - 1], '十')) {
        start -= 1;
    }
    let (n, len) = read_number(c, start)?;
    (start + len == i && (1..=31).contains(&n)).then_some(n as u32)
}

fn date_in_shifted_month(base: NaiveDate, off: i32, day: u32) -> Option<NaiveDate> {
    let mut y = base.year();
    let mut m = base.month() as i32 + off;
    while m > 12 {
        m -= 12;
        y += 1;
    }
    while m < 1 {
        m += 12;
        y -= 1;
    }
    NaiveDate::from_ymd_opt(y, m as u32, day)
}

fn parse_date(text: &str, lang: Lang, dest: &Destination) -> Option<Value> {
    let (day, relative) = one_day(text, lang, dest)?;
    Some(date_norm(day, dest, relative))
}

/// A date in `text` that is no day ([DateRun::Bad]): `Some(true)` when one
/// has every part in range ("2026-02-30", "11/31"), `Some(false)` when each
/// may be a number of another kind ("13/15", "單號 2026-99-01"). Such text is
/// never read as a shorter date inside it, nor as today.
fn bad_date(text: &str, base: NaiveDate) -> Option<bool> {
    date_runs(text, base).into_iter().fold(None, |worst, r| match r {
        DateRun::Bad { sure } => Some(worst.unwrap_or(false) || sure),
        DateRun::Day(..) => worst,
    })
}

fn one_day(text: &str, lang: Lang, dest: &Destination) -> Option<(NaiveDate, bool)> {
    let (base, _) = base_day(dest);
    // A day that does not exist is no day; one that may be an order number
    // leaves a day named beside it ("單號 2026-99-01 明天").
    if bad_date(text, base) == Some(true) {
        return None;
    }
    let mut hits: Vec<DayHit> = Vec::new();
    let phrases = rel_words(lang);
    for (phrase, off) in &phrases {
        // "後天" is inside "大後天". Keep the longer phrase only.
        let covered = phrases.iter().any(|(q, _)| q.len() > phrase.len() && q.contains(phrase) && has_phrase(text, q));
        if covered || !has_phrase(text, phrase) {
            continue;
        }
        if let Some(day) = add_days(base, *off) {
            hits.push(DayHit { day, relative: true });
        }
    }
    for day in weekday_hits(text, base) {
        hits.push(DayHit { day, relative: true });
    }
    for (day, rel) in absolute_dates(text, base) {
        hits.push(DayHit { day, relative: rel });
    }
    if let Some((day, rel)) = month_name_date(text, base) {
        hits.push(DayHit { day, relative: rel });
    }
    if let Some(day) = shifted_month_day(text, base) {
        hits.push(DayHit { day, relative: true });
    }
    // One reading. Two different days is not a guess.
    hits.sort_by_key(|h| h.day);
    hits.dedup_by_key(|h| h.day);
    if hits.len() != 1 {
        return None;
    }
    let h = hits.pop()?;
    Some((h.day, h.relative))
}

fn date_norm(day: NaiveDate, dest: &Destination, relative: bool) -> Value {
    let s = ymd(day);
    if dest.day_unknown && relative {
        // Owner's date as a display candidate only. Not the shop's today.
        json!({"local": s, "tz": null, "ambiguous": true})
    } else {
        json!(s)
    }
}

/// A named day, or the destination's today when the text has no date words.
/// Date-shaped text that does not parse is not stored as today.
fn day_for(text: &str, lang: Lang, dest: &Destination) -> Option<(NaiveDate, bool)> {
    if let Some(hit) = one_day(text, lang, dest) {
        return Some(hit);
    }
    if crate::preflight::names_date(text) || bad_date(text, base_day(dest).0).is_some() {
        return None;
    }
    let (base, _) = base_day(dest);
    Some((base, true))
}

fn clock_value(day: NaiveDate, c: &Clock, dest: &Destination, relative: bool) -> Value {
    let day = add_days(day, c.day_off).unwrap_or(day);
    if c.ambiguous {
        let mut obj = serde_json::Map::new();
        obj.insert("local".into(), Value::Null);
        obj.insert("tz".into(), dest.zone.as_ref().filter(|_| !dest.day_unknown).map(|z| json!(z)).unwrap_or(Value::Null));
        obj.insert("h".into(), json!(c.h));
        obj.insert("m".into(), json!(c.m));
        obj.insert("ambiguous_ampm".into(), json!(true));
        obj.insert("date".into(), json!(ymd(day)));
        obj.insert("candidates".into(), json!([hhmm(c.h, c.m), hhmm(c.h + 12, c.m)]));
        let readings = [c.h, c.h + 12].map(|h| {
            let wall = day.and_hms_opt(h, c.m, 0).expect("validated clock");
            datetime_norm(&format!("{}T{}", ymd(day), hhmm(h, c.m)), dest, relative, wall)
        });
        if readings.iter().any(|v| v["ambiguous"] == true) {
            obj.insert("ambiguous".into(), json!(true));
        }
        obj.insert("readings".into(), json!(readings));
        return Value::Object(obj);
    }
    let wall = match chrono::NaiveTime::from_hms_opt(c.h, c.m, 0) {
        Some(t) => NaiveDateTime::new(day, t),
        None => return Value::Null,
    };
    datetime_norm(&format!("{}T{}", ymd(day), hhmm(c.h, c.m)), dest, relative, wall)
}

fn parse_datetime(text: &str, lang: Lang, dest: &Destination) -> Option<Value> {
    let (day, relative) = day_for(text, lang, dest)?;
    datetime_on(text, day, relative, dest)
}

/// The time named in `text`, on `day`.
fn datetime_on(text: &str, day: NaiveDate, relative: bool, dest: &Destination) -> Option<Value> {
    if let Some(options) = option_clocks(text) {
        return options_value(&options, day, relative, dest);
    }
    let clock = clocks_in(text).into_iter().next().or_else(|| range_hours(text).map(|(a, _)| a))?;
    let value = clock_value(day, &clock, dest, relative);
    (!value.is_null()).then_some(value)
}

/// Words between times the owner takes any one of.
const OR_WORDS: &[&str] = &["或", " or ", " ou ", " o ", " oder ", "または", "또는"];

/// Two or more times the owner takes any one of ("七點或八點", "7 or 9 pm",
/// "七點、八點或九點"). A bare hour takes the part of the day of the time
/// before it, else of the one after it ("7 or 9 pm" is 19:00 or 21:00); with
/// none marked each stays two readings. None when fewer than two of the
/// parts around "or" name a time ("at 7 pm, two or three people").
fn option_clocks(text: &str) -> Option<Vec<Clock>> {
    let lower = text.to_lowercase();
    OR_WORDS.iter().filter(|sep| lower.contains(**sep)).find_map(|sep| {
        let pieces: Vec<&str> = lower.split(sep).collect();
        let mut out: Vec<Clock> = Vec::new();
        let mut parts = 0;
        for (k, piece) in pieces.iter().enumerate() {
            let mut found = clocks_in(piece);
            if found.is_empty() {
                let bare = if k + 1 < pieces.len() {
                    let next: Vec<char> = pieces[k + 1].trim_start().chars().collect();
                    if clock_at(&next, 0).is_some() { bare_hours_at_end(piece) } else { Vec::new() }
                } else {
                    bare_hour_alone(piece).into_iter().collect()
                };
                found.extend(bare);
            }
            if !found.is_empty() {
                parts += 1;
            }
            for c in found {
                if !out.iter().any(|o: &Clock| (o.raw, o.h, o.m) == (c.raw, c.h, c.m)) {
                    out.push(c);
                }
            }
        }
        (parts >= 2 && out.len() >= 2).then(|| settle_options(out)).flatten()
    })
}

/// A bare hour, 1 to 12, the words end on ("tomorrow at 7 ").
fn bare_hour_at_end(piece: &str) -> Option<Clock> {
    let c: Vec<char> = piece.trim_end().chars().collect();
    let mut start = c.len();
    while start > 0 && (digit(c[start - 1]).is_some() || cjk_numeral(c[start - 1])) {
        start -= 1;
    }
    if start == c.len() || (start > 0 && matches!(c[start - 1], ':' | '：' | '.' | '/' | '-')) {
        return None;
    }
    let (h, n) = read_number(&c, start)?;
    if start + n != c.len() || !(1..=12).contains(&h) {
        return None;
    }
    finish_clock(h as u32, 0, marker_before(&c, start), false)
}

/// Words a list of bare hours may follow ("at 7, 8 or 9 pm").
const HOURS_LEAD: &[&str] = &["at", "around", "about", "either", "las", "à", "um", "às", "alle"];

/// The bare hours the words end on: the last ([bare_hour_at_end]), and those
/// listed before it with a comma, each smaller than the next ("at 7, 8" is 7
/// and 8). A list after a word not of [HOURS_LEAD] stops at the last hour,
/// so a day, a party or a table is not taken ("Dec 5, 7", "table for 4, 7").
fn bare_hours_at_end(piece: &str) -> Vec<Clock> {
    let Some(last) = bare_hour_at_end(piece) else { return Vec::new() };
    let strip = |s: &str| s.trim_end().trim_end_matches(|c: char| digit(c).is_some() || cjk_numeral(c)).trim_end().to_string();
    let mut list = vec![last];
    let mut rest = strip(piece);
    while list.len() < 4 {
        let Some(before) = rest.strip_suffix([',', '、', '，']) else { break };
        let Some(c) = bare_hour_at_end(before).filter(|c| c.raw < list[0].raw) else { break };
        let head = strip(before);
        let word = head.rsplit(|c: char| !c.is_alphabetic()).next().unwrap_or("");
        let led = head.is_empty() || !head.ends_with(|c: char| c.is_ascii_alphabetic()) || HOURS_LEAD.contains(&word);
        if !led {
            break;
        }
        list.insert(0, c);
        rest = head;
    }
    list
}

/// The last option written as a bare hour and nothing else ("7 or 9").
fn bare_hour_alone(piece: &str) -> Option<Clock> {
    let t = piece.trim().trim_end_matches(['.', '!', '?', '。', '！', '？']).trim_end();
    let c: Vec<char> = t.chars().collect();
    let (h, n) = read_number(&c, 0)?;
    (n == c.len() && (1..=12).contains(&h)).then(|| finish_clock(h as u32, 0, None, false)).flatten()
}

/// Each bare hour takes the part of the day of the nearest marked option,
/// the one before it first. Noon is the afternoon's only for an hour after
/// it, or one too early to come before it ("12 or 1" is 13:00); a late
/// morning hour before noon stays the morning ("11 or 12 pm" is 11:00 and
/// 12:00). The options must fall on one day.
fn settle_options(mut out: Vec<Clock>) -> Option<Vec<Clock>> {
    let marked: Vec<usize> = (0..out.len()).filter(|k| !out[*k].ambiguous).collect();
    for k in 0..out.len() {
        if !out[k].ambiguous {
            continue;
        }
        let Some(&r) = marked.iter().rev().find(|m| **m < k).or_else(|| marked.iter().find(|m| **m > k)) else { continue };
        let by = out[r];
        let raw = out[k].raw;
        let morning_before_noon = by.raw == 12 && by.h == 12 && k < r && raw >= 7;
        out[k].h = if by.h >= 12 && raw < 12 && !morning_before_noon { raw + 12 } else { raw };
        out[k].day_off = by.day_off;
        out[k].ambiguous = false;
    }
    let mut seen: Vec<(u32, u32)> = Vec::new();
    out.retain(|c| {
        let fresh = !seen.contains(&(c.h, c.m));
        seen.push((c.h, c.m));
        fresh
    });
    (out.len() >= 2 && out.iter().all(|c| c.day_off == out[0].day_off)).then_some(out)
}

/// The norm of options: each time and its reading, or with no part of the
/// day named, both readings of each, to pick from.
fn options_value(options: &[Clock], day: NaiveDate, relative: bool, dest: &Destination) -> Option<Value> {
    let date = ymd(add_days(day, options[0].day_off)?);
    let picked: Vec<Clock> = if options.iter().all(|c| !c.ambiguous) {
        options.to_vec()
    } else {
        let mut both: Vec<Clock> = options.iter().flat_map(|c| [c.h, c.h + 12].map(|h| Clock { h, ambiguous: false, ..*c })).collect();
        both.sort_by_key(|c| (c.h, c.m));
        both
    };
    let readings: Vec<Value> = picked.iter().map(|c| clock_value(day, c, dest, relative)).collect();
    let times: Vec<String> = picked.iter().map(|c| hhmm(c.h, c.m)).collect();
    let ambiguous = readings.iter().any(|v| v["ambiguous"] == true);
    let tz = readings[0]["tz"].clone();
    if options.iter().all(|c| !c.ambiguous) {
        return Some(json!({
            "date": date, "tz": tz, "alternatives": times, "candidates": times, "readings": readings, "ambiguous": ambiguous
        }));
    }
    let mut obj = serde_json::Map::new();
    obj.insert("local".into(), Value::Null);
    obj.insert("tz".into(), tz);
    obj.insert("date".into(), json!(date));
    obj.insert("ambiguous_ampm".into(), json!(true));
    obj.insert("candidates".into(), json!(times));
    obj.insert("readings".into(), json!(readings));
    if ambiguous {
        obj.insert("ambiguous".into(), json!(true));
    }
    Some(Value::Object(obj))
}

fn datetime_norm(local: &str, dest: &Destination, relative: bool, wall: NaiveDateTime) -> Value {
    let dst = dest.rule.is_some_and(|r| wall_ambiguous(r, wall));
    let ambiguous = dst || (dest.day_unknown && relative);
    let mut obj = serde_json::Map::new();
    obj.insert("local".into(), json!(local));
    obj.insert("tz".into(), dest.zone.as_ref().filter(|_| !dest.day_unknown).map(|z| json!(z)).unwrap_or(Value::Null));
    if ambiguous {
        obj.insert("ambiguous".into(), json!(true));
    }
    Value::Object(obj)
}

fn parse_time_range(text: &str, lang: Lang, dest: &Destination) -> Option<Value> {
    let (a, b) = range_hours(text)?;
    let (day, relative) = day_for(text, lang, dest)?;
    Some(json!({
        "from": clock_value(day, &a, dest, relative),
        "to": clock_value(day, &b, dest, relative),
    }))
}

fn parse_checkin_out(text: &str, _lang: Lang, dest: &Destination) -> Option<Value> {
    let (base, _) = base_day(dest);
    let abs = absolute_dates(text, base);
    if abs.len() >= 2 {
        let inn = date_norm(abs[0].0, dest, abs[0].1);
        let out = date_norm(abs[1].0, dest, abs[1].1);
        return Some(json!({"in": inn, "out": out}));
    }
    // Two relative days are not a stay. One pair of written dates is.
    None
}

// ---------------------------------------------------------------- party, money, phone, the rest

fn party_number(text: &str) -> Option<u64> {
    let c: Vec<_> = text.chars().collect();
    read_number(&c, 0).filter(|(_, n)| *n == c.len()).map(|(n, _)| n)
        .or_else(|| latin_number(text).map(u64::from))
}

fn parse_party(text: &str, lang: Lang) -> Option<Value> {
    let t = text.trim().to_lowercase();
    if t.starts_with(['-', '−', '－', '負', '负']) || t.contains("negative ") || t.contains("minus ") {
        return None;
    }
    let party = party_parts(text, lang)?;
    let total = party["adults"].as_u64().unwrap_or(0).saturating_add(party["children"].as_u64().unwrap_or(0));
    // A phone number or an order number put in the people field is no party.
    (1..=PARTY_MAX).contains(&total).then_some(party)
}

/// The most people one booking holds; more is a number of another kind.
const PARTY_MAX: u64 = 999;

fn party_parts(text: &str, lang: Lang) -> Option<Value> {
    if let Some((a, c)) = big_small(text) {
        return Some(json!({"adults": a, "children": c}));
    }
    if let Some((a, c)) = code_ac(text) {
        return Some(json!({"adults": a, "children": c}));
    }
    let adults = number_near(text, &["大人", "成人", "おとな", "어른", "adults", "adult", "adultos", "adulte", "adultes", "erwachsene"]);
    let children = number_near(text, &["小孩", "孩子", "小朋友", "子ども", "아이", "children", "child", "kids", "kid", "niños", "niño", "enfants", "enfant", "kinder", "kind"]);
    match (adults, children) {
        (Some(a), Some(c)) => return Some(json!({"adults": a, "children": c})),
        (None, Some(c)) => return Some(json!({"children": c})),
        (Some(a), None) => return Some(json!({"adults": a})),
        (None, None) => {}
    }
    if let Some(n) = generic_party(text, lang) {
        return Some(json!({"adults": n}));
    }
    None
}

fn big_small(text: &str) -> Option<(u64, u64)> {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if let Some((a, n)) = read_number(&c, i) {
            if c.get(i + n) == Some(&'大') {
                let j = i + n + 1;
                if let Some((k, m)) = read_number(&c, j) {
                    if matches!(c.get(j + m), Some('小' | '細' | '细')) {
                        return Some((a, k));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn code_ac(text: &str) -> Option<(u64, u64)> {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if let Some((a, n)) = read_digits(&c, i, 2) {
            let j = i + n;
            if matches!(c.get(j), Some('a' | 'A')) {
                if let Some((k, m)) = read_digits(&c, j + 1, 2) {
                    if matches!(c.get(j + 1 + m), Some('c' | 'C' | 'k' | 'K')) {
                        return Some((a, k));
                    }
                }
            }
        }
        i += 1;
    }
    None
}

fn number_near(text: &str, words: &[&str]) -> Option<u64> {
    let low = text.to_lowercase();
    for w in words {
        if let Some(i) = find_unit(&low, text, w) {
            if let Some(n) = number_ending_at(text, i) {
                return Some(n);
            }
        }
    }
    None
}

fn find_unit(low: &str, raw: &str, unit: &str) -> Option<usize> {
    if unit.chars().any(|c| (c as u32) > 0x24F) {
        return raw.find(unit);
    }
    has_word_at(low, &unit.to_lowercase())
}

fn number_ending_at(text: &str, at: usize) -> Option<u64> {
    let c: Vec<char> = text.chars().collect();
    let byte_to_char = text.char_indices().position(|(b, _)| b >= at).unwrap_or(c.len());
    let mut i = byte_to_char;
    while i > 0 && c[i - 1].is_whitespace() {
        i -= 1;
    }
    // Walk back over a number.
    let mut start = i;
    while start > 0 && (digit(c[start - 1]).is_some() || cjk_digit(c[start - 1]).is_some() || matches!(c[start - 1], '十' | '百' | '千' | '万' | '萬' | '零' | '〇')) {
        start -= 1;
    }
    if start < i {
        if matches!(c[..start].iter().rev().find(|ch| !ch.is_whitespace()), Some('-' | '−' | '－' | '負' | '负' | '.' | '．')) {
            return None;
        }
        if let Some((v, n)) = read_number(&c, start) {
            if start + n == i {
                return Some(v);
            }
        }
    }
    latin_word_ending_at(&c, i)
}

fn latin_word_ending_at(c: &[char], i: usize) -> Option<u64> {
    let mut start = i;
    while start > 0 && c[start - 1].is_alphabetic() {
        start -= 1;
    }
    if start == i {
        return None;
    }
    let word: String = c[start..i].iter().collect::<String>().to_lowercase();
    latin_number(&word).map(u64::from)
}

/// The words right after a number make it a time ("pm", "p.m.", "am",
/// "o'clock", "點", "時", ":30"), not a count of people.
fn clock_mark_after(rest: &str) -> bool {
    let r = rest.trim_start().to_lowercase();
    let word = |w: &str| r.strip_prefix(w).is_some_and(|s| !s.starts_with(|ch: char| ch.is_alphabetic()));
    ["pm", "p.m", "am", "a.m", "o'clock", "o’clock", "oclock"].iter().any(|w| word(w))
        || r.starts_with(['點', '点', '時', '时', '시'])
        || (r.starts_with([':', '：']) && r.chars().nth(1).is_some_and(|ch| digit(ch).is_some()))
}

fn generic_party(text: &str, lang: Lang) -> Option<u64> {
    let units = [
        "位", "人", "名", "명", "인", "people", "persons", "person", "personas", "persona", "pessoas", "pessoa", "pax", "guests", "guest",
    ];
    if let Some(n) = number_near(text, &units) {
        let c: Vec<char> = text.chars().collect();
        // "2人份" is a serving, not two people.
        if let Some(i) = text.find('人').or_else(|| text.find('位')) {
            let ci = text[..i].chars().count();
            if c.get(ci + 1).is_some_and(|ch| crate::core_pack::words::preflight::NOT_PEOPLE_AFTER.contains(ch)) {
                return None;
            }
        }
        return Some(n);
    }
    let t = text.trim().to_lowercase();
    if let Some(n) = party_number(&t) {
        return Some(n);
    }
    if let Some((_, tail)) = t.split_once("table for ") {
        let tail = tail.trim_start();
        let raw = tail.split_whitespace().next()?;
        let token = raw.trim_end_matches([',', '.', '!', '?', ';']);
        // "table for 7 pm.", "Table for 7 p.m., please", "table for 7 o'clock": a time.
        if !clock_mark_after(&tail[token.len()..]) {
            return party_number(token);
        }
    }
    if matches!(t.as_str(), "solo" | "alone" | "alleine") || (lang == Lang::Es && t == "solo") {
        return Some(1);
    }
    None
}

const CURRENCIES: &[(&str, &str)] = &[
    ("新台幣", "TWD"),
    ("新台币", "TWD"),
    ("人民幣", "CNY"),
    ("人民币", "CNY"),
    ("日元", "JPY"),
    ("日圓", "JPY"),
    ("韓元", "KRW"),
    ("韩元", "KRW"),
    ("歐元", "EUR"),
    ("欧元", "EUR"),
    ("英鎊", "GBP"),
    ("英镑", "GBP"),
    ("泰銖", "THB"),
    ("泰铢", "THB"),
    ("台幣", "TWD"),
    ("台币", "TWD"),
    ("euros", "EUR"),
    ("euro", "EUR"),
    ("jpy", "JPY"),
    ("usd", "USD"),
    ("eur", "EUR"),
    ("gbp", "GBP"),
    ("krw", "KRW"),
    ("twd", "TWD"),
    ("cny", "CNY"),
    ("thb", "THB"),
    ("inr", "INR"),
    ("yen", "JPY"),
    ("円", "JPY"),
    ("원", "KRW"),
    ("฿", "THB"),
    ("₹", "INR"),
    ("₽", "RUB"),
    ("₪", "ILS"),
    ("€", "EUR"),
    ("£", "GBP"),
];

fn parse_money(text: &str, lang: Lang) -> Option<Value> {
    let c: Vec<char> = text.chars().collect();
    let amounts = amount_spans(&c);
    if amounts.is_empty() || amount_range(&c, &amounts) {
        return None;
    }
    let currency = currency_at(text, lang);
    let amount = if let Some((_, code_at, code_end)) = currency {
        amounts.iter().find(|(start, end, _)| adjacent(&c, *end, code_at) || adjacent(&c, code_end, *start)).map(|(_, _, s)| s.clone())
    } else if amounts.len() == 1 {
        Some(amounts[0].2.clone())
    } else {
        None
    }?;
    let mut obj = serde_json::Map::new();
    obj.insert("amount".into(), json!(amount));
    if let Some((code, _, _)) = currency {
        obj.insert("currency".into(), json!(code));
    }
    Some(Value::Object(obj))
}

fn adjacent(c: &[char], from: usize, to: usize) -> bool {
    let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
    c[lo..hi].iter().all(|ch| ch.is_whitespace())
}

/// Two amounts joined as a range (`5000-6000円`, `3,000円から5,000円`,
/// `between 5000 and 6000 yen`) are no single amount: the caller keeps none.
fn amount_range(c: &[char], spans: &[(usize, usize, String)]) -> bool {
    spans.windows(2).any(|w| {
        let between: String = c[w[0].1..w[1].0].iter().collect();
        let mut t = between.to_lowercase();
        for (tok, _) in CURRENCIES {
            t = t.replace(&tok.to_lowercase(), " ");
        }
        for sign in ["$", "¥", "￥", "€", "£", "円", "元", "원", "₩"] {
            t = t.replace(sign, " ");
        }
        let t = t.trim();
        matches!(
            t,
            "-" | "–" | "—" | "~" | "～" | "〜" | "到" | "至" | "to" | "bis" | "à" | "a" | "and" | "から" | "까지" | "y" | "e" | "und" | "et" | "or" | "或" | "或是"
        )
    })
}

/// `(code, char start, char end)`. A bare `$`, `¥` or `￥` does not name a currency.
/// `¥` is JPY only in Japanese. Prefixed dollars (NT$, HK$, …) do name one.
fn currency_at(text: &str, lang: Lang) -> Option<(&'static str, usize, usize)> {
    let c: Vec<char> = text.chars().collect();
    let low = text.to_lowercase();
    if let Some(found) = prefixed_dollar(&c) {
        return Some(found);
    }
    let mut best: Option<(&str, usize, usize)> = None;
    for (tok, code) in CURRENCIES {
        let hit = if tok.chars().all(|ch| ch.is_ascii_alphabetic()) {
            has_word_at(&low, &tok.to_lowercase()).map(|b| {
                let i = low[..b].chars().count();
                (i, i + tok.chars().count())
            })
        } else {
            text.find(tok).map(|b| {
                let i = text[..b].chars().count();
                (i, i + tok.chars().count())
            })
        };
        if let Some((start, end)) = hit {
            let longer = best.is_none_or(|(_, s, e)| end - start > e - s);
            if longer {
                best = Some((code, start, end));
            }
        }
    }
    if best.is_some() {
        return best;
    }
    // Japanese 円-sign names yen. Elsewhere ¥ is also yuan, so a bare sign names neither.
    let yen = if lang == Lang::Ja { c.iter().position(|ch| *ch == '¥' || *ch == '￥') } else { None };
    if let Some(i) = yen {
        return Some(("JPY", i, i + 1));
    }
    None
}

fn prefixed_dollar(c: &[char]) -> Option<(&'static str, usize, usize)> {
    let dollar = c.iter().position(|ch| *ch == '$')?;
    let mut i = dollar;
    if i > 0 && c[i - 1].is_whitespace() {
        i -= 1;
    }
    let end_prefix = i;
    while i > 0 && c[i - 1].is_ascii_alphabetic() {
        i -= 1;
    }
    let prefix: String = c[i..end_prefix].iter().collect::<String>().to_ascii_lowercase();
    let code = match prefix.as_str() {
        "nt" => "TWD",
        "hk" => "HKD",
        "ca" => "CAD",
        "us" => "USD",
        "a" => "AUD",
        "s" => "SGD",
        _ => return None,
    };
    Some((code, i, dollar + 1))
}

fn amount_spans(c: &[char]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if digit(c[i]).is_some() {
            if let Some((s, n)) = amount_at(c, i) {
                out.push((i, i + n, s));
                i += n;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn amount_at(c: &[char], i: usize) -> Option<(String, usize)> {
    digit(c.get(i).copied()?)?;
    let mut j = i;
    while j < c.len() && (digit(c[j]).is_some() || c[j] == ',' || c[j] == '.') {
        j += 1;
    }
    while j > i && (c[j - 1] == ',' || c[j - 1] == '.') {
        j -= 1;
    }
    let token: String = c[i..j].iter().map(|ch| digit(*ch).map(ascii_digit).unwrap_or(*ch)).collect();
    let parsed = parse_amount_token(&token)?;
    Some((parsed, j - i))
}

/// `12,50` → `12.50`, `1.500` → `1500`, `1,500.00` → `1500.00`. A shape that
/// could be either reading is not a guess.
fn parse_amount_token(token: &str) -> Option<String> {
    if token.chars().all(|ch| ch.is_ascii_digit()) {
        return Some(token.to_string());
    }
    let commas = token.matches(',').count();
    let dots = token.matches('.').count();
    if commas > 0 && dots > 0 {
        let last_comma = token.rfind(',')?;
        let last_dot = token.rfind('.')?;
        let (dec_at, sep) = if last_comma > last_dot { (last_comma, ',') } else { (last_dot, '.') };
        let frac = &token[dec_at + 1..];
        if frac.is_empty() || frac.len() > 2 || !frac.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        let head = &token[..dec_at];
        if !grouped(head, if sep == ',' { '.' } else { ',' }) {
            return None;
        }
        let digits: String = head.chars().filter(|ch| ch.is_ascii_digit()).collect();
        return Some(format!("{digits}.{frac}"));
    }
    let sep = if commas > 0 { ',' } else { '.' };
    let parts: Vec<&str> = token.split(sep).collect();
    if parts.iter().any(|p| p.is_empty() || !p.chars().all(|ch| ch.is_ascii_digit())) {
        return None;
    }
    if parts.len() == 2 && parts[1].len() <= 2 {
        let whole = parts[0];
        let frac = parts[1];
        return Some(format!("{whole}.{frac}"));
    }
    if parts[1..].iter().all(|p| p.len() == 3) {
        return Some(parts.concat());
    }
    None
}

fn grouped(head: &str, sep: char) -> bool {
    let parts: Vec<&str> = head.split(sep).collect();
    !parts.is_empty() && parts.iter().all(|p| !p.is_empty() && p.chars().all(|ch| ch.is_ascii_digit())) && parts[1..].iter().all(|p| p.len() == 3)
}

fn parse_phone(text: &str, region: Option<&str>) -> Option<String> {
    let mut cleaned = String::new();
    for c in text.chars() {
        if c == '+' && cleaned.is_empty() {
            cleaned.push('+');
        } else if let Some(d) = digit(c) {
            cleaned.push(ascii_digit(d));
        }
    }
    let n = cleaned.chars().filter(|c| c.is_ascii_digit()).count();
    if !(7..=15).contains(&n) {
        return None;
    }
    crate::phone_region::canonical_e164(&cleaned, region)
}

fn parse_name(text: &str) -> Value {
    let t = text.trim();
    if t.is_empty() {
        return Value::Null;
    }
    let (main, alt) = match t.split_once('/').or_else(|| t.split_once('／')) {
        Some((a, b)) if b.trim().chars().any(is_kana) => (a.trim(), vec![b.trim().to_string()]),
        _ => (t, Vec::new()),
    };
    json!({"text": clip(main), "alt": alt})
}

fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF)
}

fn parse_email(text: &str) -> Option<String> {
    let t = text.trim();
    if t.chars().any(char::is_whitespace) {
        return None;
    }
    let (local, domain) = t.split_once('@')?;
    if local.is_empty() || domain.contains('@') || !domain.contains('.') || domain.starts_with('.') || domain.ends_with('.') {
        return None;
    }
    Some(t.to_string())
}

fn parse_bool(text: &str) -> Option<bool> {
    let t = text.trim().to_lowercase();
    match t.as_str() {
        "yes" | "true" | "是" | "對" | "对" | "oui" | "sí" | "si" | "ja" | "sim" | "はい" | "네" => Some(true),
        "no" | "false" | "否" | "不" | "non" | "nein" | "não" | "nao" | "いいえ" | "아니요" => Some(false),
        _ => None,
    }
}

fn parse_ref(text: &str) -> Option<String> {
    let s: String = text.chars().filter(|c| *c != ' ' && *c != '-' && *c != '－').collect();
    let s: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    if s.is_empty() || s.len() > 32 {
        return None;
    }
    Some(s)
}

// ---------------------------------------------------------------- a name and a phone said in the task

/// The name a booking goes under, said as one in the task ("姓王", "王先生",
/// "under Lee", "my name is Alex Lee", "山田で予約"). None when the words
/// name none the preflight look reads ([crate::preflight::names_name]), or
/// more than one: the card asks instead.
pub fn name_in_task(text: &str) -> Option<Val> {
    let mut found: Vec<String> = Vec::new();
    let c: Vec<char> = text.chars().collect();
    let surname = |ch: char| crate::core_pack::words::preflight::SURNAMES.contains(ch);
    let han = |ch: char| ('\u{4E00}'..='\u{9FFF}').contains(&ch);
    // 我叫王小明, 名字是王小明: the whole run of Han after it, when that is a name.
    for lead in ["我叫", "名字是", "名字叫"] {
        for (at, _) in text.match_indices(lead) {
            let run: String = text[at + lead.len()..].chars().take_while(|ch| han(*ch)).collect();
            if (2..=3).contains(&run.chars().count()) && run.chars().next().is_some_and(surname) {
                found.push(run);
            }
        }
    }
    if !crate::preflight::names_name(text) && found.is_empty() {
        return None;
    }
    const TITLES: [&str; 4] = ["先生", "小姐", "太太", "女士"];
    for i in 0..c.len() {
        // 姓王, 我姓王明晚七點 (not 姓名; 姓王先生 is the title's).
        if c[i] == '姓' && c.get(i + 1).is_some_and(|ch| surname(*ch)) {
            let after: String = c[(i + 2).min(c.len())..].iter().take(2).collect();
            if !TITLES.iter().any(|t| after.starts_with(t)) {
                found.push(c[i + 1].to_string());
            }
        }
        // 王先生, 王小姐.
        for title in TITLES {
            let t: Vec<char> = title.chars().collect();
            if surname(c[i]) && c.get(i + 1..i + 3) == Some(&t[..]) {
                found.push(format!("{}{title}", c[i]));
            }
        }
    }
    // 山田で予約, 山田でお願いします.
    for lead in ["で予約", "でお願い"] {
        if let Some(at) = text.find(lead) {
            let before: Vec<char> = text[..at].chars().collect();
            let run: String = before.iter().rev().take_while(|ch| han(**ch)).collect::<Vec<_>>().into_iter().rev().collect();
            if (2..=4).contains(&run.chars().count()) {
                found.push(run);
            }
        }
    }
    found.extend(latin_name_after(text));
    found.sort();
    found.dedup();
    match found.as_slice() {
        [one] => Some(Val { text: clip(one), norm: parse_name(one) }),
        _ => None,
    }
}

/// Capitalized words after "under", "name is", "name:" ("under Lee", "my name is Alex Lee").
fn latin_name_after(text: &str) -> Vec<String> {
    let words: Vec<&str> = text.split(|ch: char| ch.is_whitespace() || matches!(ch, ',' | '.' | ';' | '!' | '?')).filter(|w| !w.is_empty()).collect();
    let titled = |w: &str| {
        let mut cs = w.chars();
        cs.next().is_some_and(|f| f.is_uppercase() && f.is_alphabetic())
            && cs.clone().all(|ch| ch.is_alphabetic() || matches!(ch, '\'' | '-'))
            && cs.any(char::is_lowercase)
            && !crate::core_pack::words::preflight::NOT_NAMES.contains(&w.to_lowercase().as_str())
    };
    let mut out = Vec::new();
    for i in 0..words.len() {
        let low = words[i].to_lowercase();
        let start = match low.as_str() {
            "under" => i + 1 + usize::from(words.get(i + 1).is_some_and(|w| w.eq_ignore_ascii_case("the")) && words.get(i + 2).is_some_and(|w| w.eq_ignore_ascii_case("name"))) * 2,
            "is" if i > 0 && words[i - 1].eq_ignore_ascii_case("name") => i + 1,
            "name:" => i + 1,
            _ => continue,
        };
        let name: Vec<&str> = words.iter().skip(start).take(2).take_while(|w| titled(w)).copied().collect();
        if !name.is_empty() {
            out.push(name.join(" "));
        } else if low == "under" && i > 0 && ["book", "booked", "booking", "reserve", "reserved", "reservation"].contains(&words[i - 1].to_lowercase().as_str()) {
            // "book under wang": one word written small, right after a booking.
            if let Some(w) = words.get(start).filter(|w| plain_name(w)) {
                out.push((*w).to_string());
            }
        }
    }
    out
}

/// A word in small letters that may be a name: not a little word, a day or a word that is no name.
fn plain_name(w: &str) -> bool {
    let low = w.to_lowercase();
    w.chars().count() >= 2
        && w.chars().all(char::is_alphabetic)
        && !["the", "a", "an", "my", "his", "her", "our", "their", "your", "name", "someone", "today", "tonight", "tomorrow"].contains(&low.as_str())
        && !crate::core_pack::words::preflight::NOT_NAMES.contains(&low.as_str())
        && !crate::core_pack::words::preflight::DAY_WORDS.contains(&low.as_str())
}

/// One phone number to call back, written in the task ("電話 0912-345-678",
/// "+1 202 555 0199"), in E.164. None when the preflight look reads none
/// ([crate::preflight::names_phone]), or the words hold two different ones.
pub fn phone_in_task(text: &str, dest: &Destination) -> Option<Val> {
    if !crate::preflight::names_phone(text) {
        return None;
    }
    let phone_char = |ch: char| digit(ch).is_some() || matches!(ch, '+' | '-' | '－' | '(' | ')');
    // Words of a script without spaces end a number too ("電話0912345678");
    // a Latin letter does not ("AB12345678" is no phone).
    let gap = |ch: char| !phone_char(ch) && (ch.is_whitespace() || matches!(ch, ',' | '，' | '、' | '。' | ';' | '；' | ':' | '：') || u32::from(ch) >= 0x2E80);
    // A sentence's last mark is no part of the number ("Call back 212 555 0199.").
    let tokens: Vec<&str> = text.split(gap).map(|t| t.trim_end_matches(['.', '!', '?'])).filter(|t| !t.is_empty()).collect();
    let nanp = dest.phone_region.as_deref().and_then(crate::phone_region::calling_code) == Some("1");
    let phoneish = |t: &str| t.chars().any(|ch| digit(ch).is_some()) && t.chars().all(|ch| digit(ch).is_some() || matches!(ch, '+' | '-' | '－' | '(' | ')'));
    let digits = |t: &str| t.chars().filter(|ch| digit(*ch).is_some()).count();
    let date_shaped = |t: &str| {
        let groups: Vec<usize> = t.split(['-', '/', '.']).map(|g| g.chars().count()).collect();
        matches!(groups.as_slice(), [4, 2, 2] | [2, 2, 4] | [4, 1, 1] | [4, 1, 2] | [4, 2, 1])
    };
    let mut found: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        if !phoneish(t) || date_shaped(t) {
            i += 1;
            continue;
        }
        let leads = t.starts_with(['+', '0', '(']);
        // "212 555 0199": a North American number written in three groups.
        let plain = |t: &&str| t.chars().all(|ch| digit(ch).is_some());
        if nanp && !leads && tokens.len() >= i + 3 && tokens[i..i + 3].iter().all(plain) && tokens[i..i + 3].iter().map(|t| t.chars().count()).eq([3, 3, 4]) {
            let run = tokens[i..i + 3].join(" ");
            if let Some(e164) = parse_phone(&run, dest.phone_region.as_deref()).filter(|p| dest.called.as_deref() != Some(p.as_str())) {
                found.push((e164, run));
            }
            i += 3;
            continue;
        }
        if !leads && digits(t) < 8 {
            i += 1;
            continue;
        }
        let mut run = t.to_string();
        let mut j = i + 1;
        while leads && j < tokens.len() && phoneish(tokens[j]) && !date_shaped(tokens[j]) && digits(&run) + digits(tokens[j]) <= 15 {
            run.push(' ');
            run.push_str(tokens[j]);
            j += 1;
        }
        if let Some(e164) = parse_phone(&run, dest.phone_region.as_deref()).filter(|p| dest.called.as_deref() != Some(p.as_str())) {
            found.push((e164, run));
        }
        i = j.max(i + 1);
    }
    found.sort();
    found.dedup_by(|a, b| a.0 == b.0);
    match found.as_slice() {
        [(e164, run)] => Some(Val { text: clip(run), norm: json!(e164) }),
        _ => None,
    }
}

// ---------------------------------------------------------------- summer time
//
// The instant offset below follows the POSIX reading in the errand clock
// (private there). It is copied so a wall time can be classified as missing or
// repeated without a second set of zone tables. Which zone a number is in
// still comes from `tz_rules` and `CallClock`.

struct Posix<'a> {
    s: &'a [u8],
    i: usize,
}

impl Posix<'_> {
    fn done(&self) -> bool {
        self.i >= self.s.len()
    }
    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, b: u8) -> Option<()> {
        (self.peek()? == b).then(|| self.i += 1)
    }
    fn name(&mut self) -> Option<()> {
        if self.eat(b'<').is_some() {
            let end = self.s[self.i..].iter().position(|b| *b == b'>')?;
            self.i += end + 1;
            return Some(());
        }
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
            self.i += 1;
        }
        (self.i > start).then_some(())
    }
    fn number(&mut self) -> Option<i64> {
        let start = self.i;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()
    }
    fn hms(&mut self) -> Option<i64> {
        let sign = match self.peek() {
            Some(b'-') => {
                self.i += 1;
                -1
            }
            Some(b'+') => {
                self.i += 1;
                1
            }
            _ => 1,
        };
        let mut secs = self.number()? * 3600;
        for unit in [60, 1] {
            if self.eat(b':').is_none() {
                break;
            }
            secs += self.number()? * unit;
        }
        Some(sign * secs)
    }
    fn rule(&mut self) -> Option<Trans> {
        let rule = if self.eat(b'M').is_some() {
            let m = self.number()?;
            self.eat(b'.')?;
            let w = self.number()?;
            self.eat(b'.')?;
            let d = self.number()?;
            if !((1..=12).contains(&m) && (1..=5).contains(&w) && d <= 6) {
                return None;
            }
            Trans::Month(m as u32, w as u32, d as u32, 0)
        } else {
            return None;
        };
        let secs = if self.eat(b'/').is_some() { self.hms()? } else { 2 * 3600 };
        Some(match rule {
            Trans::Month(m, w, d, _) => Trans::Month(m, w, d, secs),
        })
    }
}

enum Trans {
    Month(u32, u32, u32, i64),
}

impl Trans {
    fn at(self, y: i32) -> Option<i64> {
        let Trans::Month(m, w, d, secs) = self;
        let first = NaiveDate::from_ymd_opt(y, m, 1)?;
        let lead = (d + 7 - first.weekday().num_days_from_sunday()) % 7;
        let mut day = first + chrono::Duration::days(i64::from(lead + (w - 1) * 7));
        while day.month() != m {
            day -= chrono::Duration::days(7);
        }
        Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp() + secs)
    }
}

fn posix_offset(rule: &str, t: i64) -> Option<i32> {
    let mut p = Posix { s: rule.as_bytes(), i: 0 };
    p.name()?;
    let std = -p.hms()?;
    if p.done() {
        return i32::try_from(std).ok();
    }
    p.name()?;
    let dst = if matches!(p.peek(), Some(b',') | None) { std + 3600 } else { -p.hms()? };
    p.eat(b',')?;
    let start = p.rule()?;
    p.eat(b',')?;
    let end = p.rule()?;
    if !p.done() {
        return None;
    }
    let year = chrono::DateTime::from_timestamp(t + std, 0)?.year();
    let begins = start.at(year)? - std;
    let ends = end.at(year)? - dst;
    let summer = if begins < ends { begins <= t && t < ends } else { !(ends <= t && t < begins) };
    i32::try_from(if summer { dst } else { std }).ok()
}

fn std_dst(rule: &str) -> Option<(i32, i32)> {
    let mut p = Posix { s: rule.as_bytes(), i: 0 };
    p.name()?;
    let std = i32::try_from(-p.hms()?).ok()?;
    if p.done() {
        return Some((std, std));
    }
    p.name()?;
    let dst = if matches!(p.peek(), Some(b',') | None) {
        std.checked_add(3600)?
    } else {
        i32::try_from(-p.hms()?).ok()?
    };
    Some((std, dst))
}

/// A wall time the zone skips (spring forward) or keeps twice (fall back).
fn wall_ambiguous(rule: &str, local: NaiveDateTime) -> bool {
    let Some((std, dst)) = std_dst(rule) else { return false };
    if std == dst {
        return false;
    }
    let wall = local.and_utc().timestamp();
    let std_ok = posix_offset(rule, wall - i64::from(std)) == Some(std);
    let dst_ok = posix_offset(rule, wall - i64::from(dst)) == Some(dst);
    matches!((std_ok, dst_ok), (true, true) | (false, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn at(s: &str) -> DateTime<chrono::FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn dest_of(owner: &str, number: &str) -> Destination {
        let owner = at(owner);
        let clock = crate::errands::CallClock::for_number_at(owner, number, "tw");
        Destination::from_clock(&clock, number, "tw")
    }

    fn taipei() -> Destination {
        Destination {
            day: Some(NaiveDate::from_ymd_opt(2026, 12, 20).unwrap()),
            zone: Some("Asia/Taipei".into()),
            day_unknown: false,
            owner_day: NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
            rule: None,
            phone_region: Some("tw".into()),
            called: Some("+886212345678".into()),
        }
    }

    fn lang(code: &str) -> Lang {
        Lang::parse_any(code).unwrap()
    }

    #[test]
    fn checklist_parse_rejects_bad_calendar_dates() {
        for s in ["2026-02-30", "2027-02-29", "2026/13/21", "2026-04-31", "2026-00-01"] {
            let input = format!("{s} 19:00");
            let val = parse_value(ValueType::Datetime, &input, Lang::En, &taipei());
            assert!(val.norm.is_null(), "{input} {val:?}");
            assert_eq!(val.text, input);
        }
        assert_eq!(parse_value(ValueType::Datetime, "2028-02-29 19:00", Lang::En, &taipei()).norm["local"], "2028-02-29T19:00");
        // A date alone, and a phone written in four-two-four, are not that.
        assert!(parse_value(ValueType::Date, "2026-02-30", Lang::En, &taipei()).norm.is_null());
        assert_eq!(parse_value(ValueType::Date, "2026-12-21", Lang::En, &taipei()).norm, "2026-12-21");
        assert_eq!(parse_value(ValueType::Datetime, "0912-34-5678 明天 19:00", Lang::ZhTw, &taipei()).norm["local"], "2026-12-21T19:00");
    }

    /// PR #378 review, P1-1: a month and day that is no day is no date: not a
    /// shorter one read from inside it, and not today. An order number or a
    /// house number shaped like a date does not hide the day said beside it.
    #[test]
    fn checklist_parse_no_such_month_day_is_no_date() {
        for s in ["11/31 19:00", "13/15 19:00", "32.02.2026 19:00", "2/32 19:00", "02-30 19:00", "11-31 19:00", "2/30 19:00", "30.02.2026 19:00", "2月30日 19:00", "11月31日 19:00"] {
            let val = parse_value(ValueType::Datetime, s, Lang::ZhTw, &taipei());
            assert!(val.norm.is_null(), "{s}: {}", val.norm);
            assert_eq!(val.text, s);
            assert!(parse_value(ValueType::Date, &s[..s.rfind(' ').unwrap()], Lang::ZhTw, &taipei()).norm.is_null(), "{s}");
        }
        // The controls: the same shapes that are days.
        for (s, local) in [
            ("11/30 19:00", "2027-11-30T19:00"),
            ("12/25 19:00", "2026-12-25T19:00"),
            ("25/12 19:00", "2026-12-25T19:00"),
            ("31.01.2027 19:00", "2027-01-31T19:00"),
            ("12月25日 19:00", "2026-12-25T19:00"),
            ("2028-02-29 19:00", "2028-02-29T19:00"),
        ] {
            assert_eq!(parse_value(ValueType::Datetime, s, Lang::ZhTw, &taipei()).norm["local"], local, "{s}");
        }
        // An order or house number: the day said beside it still reads.
        for s in ["單號 2026-02-0001 明天 19:00", "單號 2026-02-1501 明天 19:00", "單號 2026-99-01 明天 19:00", "門牌 1988-15-02 明天 19:00", "訂單 SN-2026-02-30 明天 19:00"] {
            assert_eq!(parse_value(ValueType::Datetime, s, Lang::ZhTw, &taipei()).norm["local"], "2026-12-21T19:00", "{s}");
        }
        // But a day that cannot be is not overruled by another.
        assert!(parse_value(ValueType::Datetime, "2026-02-30 明天 19:00", Lang::ZhTw, &taipei()).norm.is_null());
        // A picked time on the task's day: an answer with a bad date keeps none.
        let tw = taipei();
        assert!(datetime_answer("2/32 19:00", "幫我訂餐廳，明天七點兩位", Lang::ZhTw, &tw).norm.is_null());
        assert_eq!(datetime_answer("2026-12-25 19:00", "幫我訂餐廳，明天七點兩位", Lang::ZhTw, &tw).norm["local"], "2026-12-25T19:00");
        assert!(datetime_answer("25:00", "幫我訂餐廳，明天七點兩位", Lang::ZhTw, &tw).norm.is_null());
    }

    /// PR #378 review, P1-2 and P3: a time after "table for" is no party,
    /// and a phone number in the people field is no party.
    #[test]
    fn checklist_parse_a_time_after_table_for_is_no_party() {
        for s in ["Book a table for 7 pm.", "Book a table for 7 pm, tomorrow", "Table for 7 p.m., please", "Table for 7 o'clock", "table for 7 am", "table for 7:30"] {
            assert!(parse_whole(ValueType::Party, s, Lang::En, &taipei()).norm.is_null(), "{s}");
        }
        for (s, n) in [("Book a table for 7, at 8 pm", 7), ("Table for 2 at 7 pm.", 2), ("table for two tomorrow", 2), ("Table for 4.", 4)] {
            assert_eq!(parse_whole(ValueType::Party, s, Lang::En, &taipei()).norm, json!({"adults": n}), "{s}");
        }
        for s in ["0912345678", "12345"] {
            assert!(parse_value(ValueType::Party, s, Lang::ZhTw, &taipei()).norm.is_null(), "{s}");
        }
        for (s, party) in [("兩", json!({"adults": 2})), ("两", json!({"adults": 2})), ("2大人 1小孩", json!({"adults": 2, "children": 1})), ("120", json!({"adults": 120}))] {
            assert_eq!(parse_value(ValueType::Party, s, Lang::ZhTw, &taipei()).norm, party, "{s}");
        }
    }

    /// PR #378 review, P2 (#14): no hour is read from inside a number that is no hour.
    #[test]
    fn checklist_parse_no_hour_from_inside_a_bad_one() {
        for s in ["2026-12-20 二十五點", "2026-12-20 25.08 pm", "2026-12-20 三十點"] {
            assert!(parse_value(ValueType::Datetime, s, Lang::ZhTw, &taipei()).norm.is_null(), "{s}");
        }
        for (s, local) in [("2026-12-20 十五點", "2026-12-20T15:00"), ("2026-12-20 19.30", "2026-12-20T19:30"), ("2026-12-20 晚上八點", "2026-12-20T20:00")] {
            assert_eq!(parse_value(ValueType::Datetime, s, Lang::ZhTw, &taipei()).norm["local"], local, "{s}");
        }
        assert_eq!(parse_value(ValueType::Time, "兩三點", Lang::ZhTw, &taipei()).norm["candidates"], json!(["03:00", "15:00"]), "the second of two numbers still reads");
    }

    /// PR #378 review, P2 (#34): every time the owner may take is kept.
    #[test]
    fn checklist_parse_every_option_is_kept() {
        let tw = taipei();
        for (s, times) in [
            ("tomorrow at 7 or 9 pm", vec!["19:00", "21:00"]),
            ("明天早上9點或10點都可以", vec!["09:00", "10:00"]),
            ("明晚七點、八點或九點都可以", vec!["19:00", "20:00", "21:00"]),
            ("明晚七點或八點都可以", vec!["19:00", "20:00"]),
        ] {
            let norm = parse_value(ValueType::Datetime, s, Lang::En, &tw).norm;
            assert_eq!(norm["alternatives"], json!(times), "{s}: {norm}");
            assert_eq!(norm["date"], "2026-12-21", "{s}");
            assert_eq!(norm["readings"].as_array().map(Vec::len), Some(times.len()), "{s}");
        }
        // No part of the day named for either: both readings of each, to pick from.
        let bare = parse_value(ValueType::Datetime, "明天七點或八點都可以", Lang::ZhTw, &tw).norm;
        assert_eq!(bare["ambiguous_ampm"], true, "{bare}");
        assert_eq!(bare["candidates"], json!(["07:00", "08:00", "19:00", "20:00"]));
        assert!(bare["alternatives"].is_null());
        // The controls: one time, a range, and an "or" between counts of people.
        for s in ["tomorrow at 7 pm", "7 pm to 9 pm", "at 7 pm, two or three people", "2 or 3 people at 7pm"] {
            let norm = parse_value(ValueType::Datetime, s, Lang::En, &tw).norm;
            assert!(norm["alternatives"].is_null() && norm["candidates"].is_null(), "{s}: {norm}");
        }
    }

    /// PR #378 review, P2 (#30): names and phones written without a gap.
    #[test]
    fn checklist_parse_name_and_phone_written_close() {
        let tw = taipei();
        let name = |s: &str| name_in_task(s).map(|v| v.text);
        assert_eq!(name("我姓王明晚七點兩位").as_deref(), Some("王"));
        assert_eq!(name("訂位，我叫王小明，明晚七點兩位").as_deref(), Some("王小明"));
        assert_eq!(name("book under wang tomorrow at 7 pm").as_deref(), Some("wang"));
        assert_eq!(name("姓王小姐").as_deref(), Some("王小姐"), "the title's, once");
        assert_eq!(name("book under the window tomorrow"), None);
        assert_eq!(name("a table under budget"), None);
        let phone = |s: &str, d: &Destination| phone_in_task(s, d).map(|v| v.norm);
        assert_eq!(phone("明晚七點兩位，姓王，電話0912345678", &tw), Some(json!("+886912345678")));
        assert_eq!(phone("單號AB12345678 明晚七點", &tw), None, "letters and digits are a code");
        let us = dest_of("2026-12-20T10:00:00+08:00", "+12125550100");
        assert_eq!(phone("call back 212 555 0199", &us), Some(json!("+12125550199")));
        assert_eq!(phone("table for 2 at 7 pm", &us), None);
    }

    /// PR #378 second review P2 and P3: a late morning hour before noon is
    /// the morning; every bare hour of a list is kept; a party or a table
    /// number before the list is not one of them.
    #[test]
    fn checklist_parse_options_by_noon_and_in_a_list() {
        let tw = taipei();
        for (s, lang, times) in [
            ("明天11點或12點", Lang::ZhTw, vec!["11:00", "12:00"]),
            ("tomorrow at 11 or 12 pm", Lang::En, vec!["11:00", "12:00"]),
            ("tomorrow at 7, 8 or 9 pm", Lang::En, vec!["19:00", "20:00", "21:00"]),
            ("tomorrow at 6, 7, 8 or 9 pm", Lang::En, vec!["18:00", "19:00", "20:00", "21:00"]),
            // The controls: an hour after noon, and evening hours.
            ("明天12點或1點", Lang::ZhTw, vec!["12:00", "13:00"]),
            ("tomorrow at 10 or 11 pm", Lang::En, vec!["22:00", "23:00"]),
            ("tomorrow at 7 or 9 pm", Lang::En, vec!["19:00", "21:00"]),
            ("table for 4, 7 or 8 pm tomorrow", Lang::En, vec!["19:00", "20:00"]),
            ("tomorrow, table 5, 7 or 8 pm", Lang::En, vec!["19:00", "20:00"]),
        ] {
            let norm = parse_value(ValueType::Datetime, s, lang, &tw).norm;
            assert_eq!(norm["alternatives"], json!(times), "{s}: {norm}");
            assert_eq!(norm["readings"].as_array().map(Vec::len), Some(times.len()), "{s}");
        }
    }

    /// PR #378 second review P3: a sentence's last mark after a phone.
    #[test]
    fn checklist_parse_phone_before_a_full_stop() {
        let tw = taipei();
        let us = dest_of("2026-12-20T10:00:00+08:00", "+12125550100");
        let phone = |s: &str, d: &Destination| phone_in_task(s, d).map(|v| v.norm);
        assert_eq!(phone("Call back 212 555 0199.", &us), Some(json!("+12125550199")));
        assert_eq!(phone("Call back 212 555 0199!", &us), Some(json!("+12125550199")));
        assert_eq!(phone("Call back +1 212 555 0199.", &tw), Some(json!("+12125550199")));
        assert_eq!(phone("Call back 0912-345-678.", &tw), Some(json!("+886912345678")));
        assert_eq!(phone("Can you call back 0912345678?", &tw), Some(json!("+886912345678")));
        // The controls: no mark, two numbers, and no number.
        assert_eq!(phone("Call back 0912-345-678", &tw), Some(json!("+886912345678")));
        assert_eq!(phone("Call 0912345678. Or 0922333444.", &tw), None, "two numbers: asked");
        assert_eq!(phone("Tomorrow at 7 pm.", &tw), None);
    }

    #[test]
    fn checklist_parse_name_and_phone_said_in_the_task() {
        let tw = taipei();
        let name = |s: &str| name_in_task(s).map(|v| v.text);
        assert_eq!(name("明晚七點兩位，姓王，0912345678").as_deref(), Some("王"));
        assert_eq!(name("訂位 明晚七點 王先生").as_deref(), Some("王先生"));
        assert_eq!(name("Book a table for two tomorrow at 7 pm under Lee").as_deref(), Some("Lee"));
        assert_eq!(name("Table for 2, my name is Alex Lee").as_deref(), Some("Alex Lee"));
        assert_eq!(name("明日の夜7時に4名、山田で予約").as_deref(), Some("山田"));
        // No name, a shop's name, or two names: none.
        assert_eq!(name("明晚七點兩位"), None);
        assert_eq!(name("幫我訂王品牛排 明晚七點"), None);
        assert_eq!(name("姓王，或是李先生也可以"), None);
        let phone = |s: &str| phone_in_task(s, &tw).map(|v| v.norm);
        assert_eq!(phone("明晚七點兩位，姓王，0912345678"), Some(json!("+886912345678")));
        assert_eq!(phone("電話 0912-345-678"), Some(json!("+886912345678")));
        assert_eq!(phone("call back +1 202 555 0199"), Some(json!("+12025550199")));
        assert_eq!(phone("2026-12-21 19:00 兩位"), None, "a date is no phone");
        assert_eq!(phone("0912345678 或 0922333444"), None, "two numbers: asked");
        assert_eq!(phone("明晚七點兩位"), None);
        assert_eq!(phone("打 02-1234-5678 訂明晚七點兩位"), None, "the number called is the shop's, not a callback");
    }

    #[test]
    fn checklist_parse_a_picked_time_on_the_tasks_day() {
        let tw = taipei();
        let at = |answer: &str, task: &str| datetime_answer(answer, task, Lang::ZhTw, &tw).norm;
        assert_eq!(at("19:00", "幫我訂餐廳，明天七點兩位")["local"], "2026-12-21T19:00");
        assert_eq!(at("19:00", "兩位")["local"], "2026-12-20T19:00");
        assert_eq!(at("後天 20:00", "明天七點兩位")["local"], "2026-12-22T20:00");
        assert_eq!(at("7點", "明天兩位")["date"], "2026-12-21");
        assert!(at("2026-02-30 19:00", "明天兩位").is_null(), "a bad date is no day of the task's");
    }

    #[test]
    fn checklist_parse_the_whole_task_not_the_first_80() {
        let long = format!("{}明天晚上七點兩位", "x".repeat(81));
        let time = parse_whole(ValueType::Datetime, &long, Lang::ZhTw, &taipei());
        assert_eq!(time.norm["local"], "2026-12-21T19:00");
        assert_eq!(time.text.chars().count(), 80);
        assert_eq!(parse_whole(ValueType::Party, &long, Lang::ZhTw, &taipei()).norm, json!({"adults": 2}));
        assert!(parse_value(ValueType::Datetime, &long, Lang::ZhTw, &taipei()).norm.is_null(), "the cut text has none: the reason for parse_whole");
    }

    #[test]
    fn checklist_parse_does_not_retry_clock_suffixes() {
        for s in ["25:00", "29:30", "17:99", "２８：３０", "123:45", "26:30 pm"] {
            assert!(parse_value(ValueType::Datetime, &format!("2026-12-20 {s}"), Lang::En, &taipei()).norm.is_null(), "{s}");
        }
        assert_eq!(parse_value(ValueType::Time, "23:59", Lang::En, &taipei()).norm, "23:59");
    }

    #[test]
    fn checklist_parse_party_answers() {
        for s in ["2", "２", "two", "Two", "2位", "٢", "二", "table for two at 7 pm"] {
            assert_eq!(parse_value(ValueType::Party, s, Lang::En, &taipei()).norm, json!({"adults":2}), "{s}");
        }
        for s in ["0", "０位", "-2", "-2位", "−２人", "negative two people", "0 adults", "1.5 people", "table for 7 pm"] {
            assert!(parse_value(ValueType::Party, s, Lang::En, &taipei()).norm.is_null(), "{s}");
        }
    }

    #[test]
    fn checklist_parse_dst_candidates_checked_separately() {
        let ny = dest_of("2026-03-01T12:00:00+08:00", "+12125550100");
        for (day, hour) in [("2026-03-08", 2), ("2026-11-01", 1)] {
            let norm = parse_value(ValueType::Datetime, &format!("{day} {hour}:30"), Lang::En, &ny).norm;
            assert_eq!(norm["readings"][0]["ambiguous"], true, "{norm}");
            assert!(norm["readings"][1]["ambiguous"].is_null());
            assert_eq!(norm["readings"][1]["local"], format!("{day}T{}:30", hour + 12));
            for (suffix, invalid) in [("am", true), ("pm", false)] {
                let selected = parse_value(ValueType::Datetime, &format!("{day} {hour}:30 {suffix}"), Lang::En, &ny).norm;
                assert_eq!(selected["ambiguous"] == true, invalid);
            }
        }
        // The control: the day after, both readings are plain.
        let plain = parse_value(ValueType::Datetime, "2026-03-09 2:30", Lang::En, &ny).norm;
        assert!(plain["ambiguous"].is_null() && plain["readings"][0]["ambiguous"].is_null(), "{plain}");
        assert_eq!(plain["candidates"], json!(["02:30", "14:30"]));
    }

    #[test]
    fn checklist_parse_discrete_options_are_not_ranges() {
        for (s, second) in [("明晚七點或八點都可以", "20:00"), ("tomorrow at 7 pm or 9 pm", "21:00")] {
            let norm = parse_value(ValueType::Datetime, s, Lang::En, &taipei()).norm;
            assert_eq!(norm["alternatives"], json!(["19:00", second]), "{norm}");
            assert!(norm["ambiguous_ampm"].is_null());
            assert!(norm["local"].is_null());
        }
        for s in ["tomorrow at 7 pm", "7 pm to 9 pm", "at 7 pm, two or three people"] {
            assert!(parse_value(ValueType::Datetime, s, Lang::En, &taipei()).norm["alternatives"].is_null());
        }
    }

    #[test]
    fn checklist_parse_digit_nd_and_official_scripts() {
        for z in ND_ZERO {
            let zero = char::from_u32(*z).unwrap();
            let nine = char::from_u32(z + 9).unwrap();
            assert_eq!(digit(zero), Some(0), "U+{z:04X}");
            assert_eq!(digit(nine), Some(9), "U+{z:04X}");
            assert_eq!(digit(char::from_u32(z + 5).unwrap()), Some(5), "U+{z:04X}");
        }
        assert_eq!(digit('7'), Some(7));
        assert_eq!(digit('７'), Some(7));
        assert_eq!(digit('A'), None);
        assert!(digit('٥').is_some());
        // Each official language parses the digits its script uses. Scripts
        // outside the Nd table parse ASCII, which is what those languages write.
        use bageo_packs::data::{Script, OFFICIAL_LANG_INFO};
        for info in OFFICIAL_LANG_INFO {
            let sample = match info.script {
                Script::Arabic => Some(0x0660),
                Script::Devanagari => Some(0x0966),
                Script::Bengali => Some(0x09E6),
                Script::Gujarati => Some(0x0AE6),
                Script::Gurmukhi => Some(0x0A66),
                Script::Tamil => Some(0x0BE6),
                Script::Telugu => Some(0x0C66),
                Script::Kannada => Some(0x0CE6),
                Script::Malayalam => Some(0x0D66),
                Script::Thai => Some(0x0E50),
                Script::Lao => Some(0x0ED0),
                Script::Myanmar => Some(0x1040),
                _ => None,
            };
            if let Some(z) = sample {
                let ch = char::from_u32(z + 4).unwrap();
                assert_eq!(digit(ch), Some(4), "{} {:?}", info.code, info.script);
            }
            assert_eq!(digit('4'), Some(4), "{}", info.code);
        }
        let d = taipei();
        assert_eq!(parse_value(ValueType::Count, "二百三十五", Lang::ZhTw, &d).norm, json!(235));
        assert_eq!(parse_value(ValueType::Count, "一万二千", Lang::ZhTw, &d).norm, json!(12000));
        assert_eq!(parse_value(ValueType::Count, "１２", Lang::Ja, &d).norm, json!(12));
        assert_eq!(parse_value(ValueType::Count, "twelve", Lang::En, &d).norm, json!(12));
    }

    #[test]
    fn checklist_parse_values_in_every_script() {
        let d = taipei();
        // Tomorrow in each script of the matrix, on a known clock (2026-12-20).
        let tomorrows = [
            (Lang::ZhTw, "明天"),
            (Lang::Ja, "明日"),
            (Lang::Ko, "내일"),
            (Lang::En, "tomorrow"),
            (Lang::Es, "mañana"),
            (Lang::Fr, "demain"),
            (Lang::De, "morgen"),
            (Lang::Pt, "amanhã"),
            (lang("vi"), "ngày mai"),
            (lang("id"), "besok"),
            (lang("ru"), "завтра"),
            (lang("el"), "αύριο"),
            (lang("ar"), "غدا"),
            (lang("he"), "מחר"),
            (lang("th"), "พรุ่งนี้"),
            (lang("my"), "မနက်ဖြန်"),
        ];
        for (l, w) in tomorrows {
            assert_eq!(parse_value(ValueType::Date, w, l, &d).norm, json!("2026-12-21"), "{w}");
        }
        // Hindi कल is yesterday or tomorrow. Do not guess. आज is today.
        assert_eq!(parse_value(ValueType::Date, "आज", lang("hi"), &d).norm, json!("2026-12-20"));
        assert!(parse_value(ValueType::Date, "कल", lang("hi"), &d).norm.is_null());

        // 19:30 written in each script's digits, plus a worded time where the script uses ASCII digits.
        let times = [
            (Lang::ZhTw, "19:30"),
            (Lang::Ja, "１９：３０"),
            (Lang::Ko, "19:30"),
            (Lang::En, "19:30"),
            (Lang::Es, "19:30"),
            (Lang::Fr, "19h30"),
            (Lang::De, "19 Uhr 30"),
            (Lang::Pt, "19h30"),
            (lang("vi"), "19 giờ 30"),
            (lang("id"), "19.30"),
            (lang("ru"), "19:30"),
            (lang("el"), "19:30"),
            (lang("ar"), "١٩:٣٠"),
            (lang("he"), "19:30"),
            (lang("hi"), "१९:३०"),
            (lang("th"), "๑๙:๓๐"),
            (lang("my"), "၁၉:၃၀"),
        ];
        for (l, w) in times {
            assert_eq!(parse_value(ValueType::Time, w, l, &d).norm, json!("19:30"), "{w}");
        }
        // A family emoji and a combining mark do not break the reading, and no bidi mark is inserted.
        let mixed = parse_value(ValueType::Time, "19:30 👨‍👩‍👧", Lang::En, &d);
        assert_eq!(mixed.norm, json!("19:30"));
        let combining = parse_value(ValueType::Time, "19:30\u{0301}", Lang::En, &d);
        assert_eq!(combining.norm, json!("19:30"));
        assert!(!mixed.text.contains('\u{200e}') && !mixed.text.contains('\u{202b}'));
    }

    #[test]
    fn checklist_parse_time_words() {
        let d = taipei();
        // §14.0: an unmarked 1–11 is not stored as morning only.
        assert_eq!(parse_value(ValueType::Time, "7點半", Lang::ZhTw, &d).norm["ambiguous_ampm"], json!(true));
        assert_eq!(parse_value(ValueType::Time, "7點半", Lang::ZhTw, &d).norm["candidates"], json!(["07:30", "19:30"]));
        assert_eq!(parse_value(ValueType::Time, "下午三點", Lang::ZhTw, &d).norm, json!("15:00"));
        assert_eq!(parse_value(ValueType::Time, "19:30", Lang::En, &d).norm, json!("19:30"));
        assert_eq!(parse_value(ValueType::Time, "7pm", Lang::En, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "7 pm", Lang::En, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "午後7時", Lang::Ja, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "오후 7시", Lang::Ko, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "일곱 시 반", Lang::Ko, &d).norm["candidates"], json!(["07:30", "19:30"]));
        assert_eq!(parse_value(ValueType::Time, "7 вечера", lang("ru"), &d).norm, json!("19:00"));
        assert!(parse_value(ValueType::Time, "no time here", Lang::En, &d).norm.is_null());
    }

    #[test]
    fn checklist_parse_party_count_money_phone() {
        let d = taipei();
        assert_eq!(parse_value(ValueType::Party, "两位", Lang::ZhTw, &d).norm, json!({"adults": 2}));
        assert!(parse_value(ValueType::Party, "两位", Lang::ZhTw, &d).norm.get("children").is_none());
        assert_eq!(parse_value(ValueType::Party, "2大1小", Lang::ZhTw, &d).norm, json!({"adults": 2, "children": 1}));
        assert_eq!(parse_value(ValueType::Party, "2a1c", Lang::En, &d).norm, json!({"adults": 2, "children": 1}));
        assert_eq!(parse_value(ValueType::Party, "7 people", Lang::En, &d).norm, json!({"adults": 7}));
        assert_eq!(parse_value(ValueType::Count, "两位", Lang::ZhTw, &d).norm, json!(2));

        let yen = parse_value(ValueType::Money, "500日元", Lang::ZhTw, &d).norm;
        assert_eq!(yen["amount"], json!("500"));
        assert_eq!(yen["currency"], json!("JPY"));
        let bare = parse_value(ValueType::Money, "500", Lang::Ja, &d).norm;
        assert_eq!(bare["amount"], json!("500"));
        assert!(bare.get("currency").is_none(), "a country does not fill in a currency");
        assert_eq!(parse_value(ValueType::Money, "¥500", Lang::Ja, &d).norm["currency"], json!("JPY"));

        assert_eq!(parse_value(ValueType::Phone, "+1 212-555-0100", Lang::En, &d).norm, json!("+12125550100"));
        let ar = parse_value(ValueType::Phone, "+١ 212-555-0100", lang("ar"), &d);
        assert_eq!(ar.norm, json!("+12125550100"));
    }

    #[test]
    fn checklist_parse_relative_dates_and_date_line() {
        // Sunday 2026-12-20 in Taipei. 下週五 is Friday of the next ISO week.
        let d = taipei();
        assert_eq!(parse_value(ValueType::Date, "今天", Lang::ZhTw, &d).norm, json!("2026-12-20"));
        assert_eq!(parse_value(ValueType::Date, "明天", Lang::ZhTw, &d).norm, json!("2026-12-21"));
        assert_eq!(parse_value(ValueType::Date, "下週五", Lang::ZhTw, &d).norm, json!("2026-12-25"));
        assert_eq!(parse_value(ValueType::Date, "next Friday", Lang::En, &d).norm, json!("2026-12-25"));

        // Owner still on the 20th in Los Angeles; Tokyo is already the 21st.
        let tokyo = dest_of("2026-12-20T23:30:00-08:00", "+81312305550");
        assert!(!tokyo.day_unknown, "{tokyo:?}");
        assert_eq!(parse_value(ValueType::Date, "今天", Lang::ZhTw, &tokyo).norm, json!("2026-12-21"));
        assert_eq!(parse_value(ValueType::Date, "明日", Lang::Ja, &tokyo).norm, json!("2026-12-22"));

        // Across midnight the other way: Taipei just after midnight, Los Angeles still the day before.
        let la = dest_of("2026-12-16T00:30:00+08:00", "+14155550100");
        assert!(!la.day_unknown, "{la:?}");
        assert_eq!(parse_value(ValueType::Date, "今天", Lang::ZhTw, &la).norm, json!("2026-12-15"));
        assert_eq!(parse_value(ValueType::Date, "明天", Lang::ZhTw, &la).norm, json!("2026-12-16"));

        // Two calendar days across the date line. The clock is the same shape
        // CallClock already uses; +14 is not a one-zone country in the built-in table.
        let owner = at("2027-01-01T00:30:00+14:00");
        let there = at("2026-12-30T23:30:00-11:00");
        let line = Destination::from_clock(
            &crate::errands::CallClock { owner, theirs: Some((there, "Pacific/Kiritimati".into())), day_unknown: false },
            "",
            "tw",
        );
        assert_eq!(parse_value(ValueType::Date, "今天", Lang::ZhTw, &line).norm, json!("2026-12-30"));
        assert_eq!(parse_value(ValueType::Date, "tomorrow", Lang::En, &line).norm, json!("2026-12-31"));
        assert_ne!(parse_value(ValueType::Date, "今天", Lang::ZhTw, &line).norm, json!("2027-01-01"));
    }

    #[test]
    fn checklist_parse_unknown_zone_is_not_the_shop_today() {
        let d = dest_of("2026-12-20T10:00:00+08:00", "+19995550100");
        assert!(d.day_unknown, "an unlisted area does not pick a zone");
        let today = parse_value(ValueType::Date, "今天", Lang::ZhTw, &d).norm;
        assert!(today.is_object(), "{today}");
        assert!(today["tz"].is_null());
        assert_eq!(today["ambiguous"], json!(true));
        assert_ne!(today, json!("2026-12-20"), "the owner's today is not stored as the shop's date");
        assert_ne!(today, json!(d.owner_day.format("%Y-%m-%d").to_string()));
        // A date that was written out does not need a zone.
        assert_eq!(parse_value(ValueType::Date, "2026-12-25", Lang::En, &d).norm, json!("2026-12-25"));
        // A multi-zone mobile is the same: not the owner's today.
        let cn = dest_of("2026-12-20T10:00:00+08:00", "+8613800000000");
        assert!(cn.day_unknown, "{cn:?}");
        let cn_today = parse_value(ValueType::Date, "明天", Lang::ZhTw, &cn).norm;
        assert!(cn_today.is_object() && cn_today["ambiguous"] == json!(true), "{cn_today}");
        assert_ne!(cn_today, json!("2026-12-21"));
    }

    #[test]
    fn checklist_parse_dst_gap_and_fold() {
        let ny = dest_of("2026-03-01T12:00:00+08:00", "+12125550100");
        assert!(!ny.day_unknown, "{ny:?}");
        assert!(ny.rule.is_some(), "New York keeps the built-in summer-time rule");
        let gap = parse_value(ValueType::Datetime, "2026-03-08 02:30", Lang::En, &ny).norm;
        assert_eq!(gap["ambiguous"], json!(true), "{gap}");
        assert!(gap["local"].as_str().unwrap().contains("02:30"), "{gap}");
        assert!(gap["tz"].as_str().is_some_and(|z| z.contains("New_York")), "{gap}");
        let fold = parse_value(ValueType::Datetime, "2026-11-01 01:30", Lang::En, &ny).norm;
        assert_eq!(fold["ambiguous"], json!(true), "{fold}");
        let ok = parse_value(ValueType::Datetime, "2026-06-15 15:00", Lang::En, &ny).norm;
        assert!(ok.get("ambiguous").is_none(), "{ok}");
        assert!(ok["tz"].as_str().is_some_and(|z| z.contains("New_York")), "{ok}");

        // Japan does not skip 02:30.
        let jp = dest_of("2026-03-01T12:00:00+08:00", "+81312305550");
        assert!(!jp.day_unknown, "{jp:?}");
        let tokyo = parse_value(ValueType::Datetime, "2026-03-08 02:30", Lang::Ja, &jp).norm;
        assert!(tokyo.get("ambiguous").is_none(), "{tokyo}");
        assert!(tokyo["tz"].as_str().is_some_and(|z| z.contains("Tokyo")), "{tokyo}");

        // The classifier itself: spring gap, fall fold, a normal hour, a zone with no summer time.
        let gap_wall = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap().and_hms_opt(2, 30, 0).unwrap();
        let fold_wall = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap().and_hms_opt(1, 30, 0).unwrap();
        let summer = NaiveDate::from_ymd_opt(2026, 6, 15).unwrap().and_hms_opt(15, 0, 0).unwrap();
        assert!(wall_ambiguous("EST5EDT,M3.2.0,M11.1.0", gap_wall));
        assert!(wall_ambiguous("EST5EDT,M3.2.0,M11.1.0", fold_wall));
        assert!(!wall_ambiguous("EST5EDT,M3.2.0,M11.1.0", summer));
        assert!(!wall_ambiguous("JST-9", gap_wall));
    }

    #[test]
    fn checklist_parse_grapheme_cut_and_other_types() {
        let d = taipei();
        let long = "é".repeat(81);
        let cut = parse_value(ValueType::Text, &long, Lang::Fr, &d);
        assert_eq!(cut.text.chars().count(), 80);
        let cluster = format!("{}{}", "a\u{0301}".repeat(80), "b\u{0301}");
        let kept = parse_value(ValueType::Text, &cluster, Lang::Fr, &d);
        use unicode_segmentation::UnicodeSegmentation as _;
        assert_eq!(kept.text.graphemes(true).count(), 80);
        assert!(kept.text.ends_with('\u{0301}'), "a combining mark is not cut off its base");

        let stay = parse_value(ValueType::CheckinOut, "2026-12-20 到 2026-12-22", Lang::ZhTw, &d).norm;
        assert_eq!(stay["in"], json!("2026-12-20"));
        assert_eq!(stay["out"], json!("2026-12-22"));
        let range = parse_value(ValueType::TimeRange, "19:00-20:30", Lang::En, &d).norm;
        assert_eq!(range["from"]["local"], json!("2026-12-20T19:00"));
        assert_eq!(range["to"]["local"], json!("2026-12-20T20:30"));
        assert_eq!(parse_value(ValueType::Ref, "AB-12 34", Lang::En, &d).norm, json!("AB1234"));
        assert_eq!(parse_value(ValueType::Bool, "是", Lang::ZhTw, &d).norm, json!(true));
        assert_eq!(parse_value(ValueType::Email, "a@b.example", Lang::En, &d).norm, json!("a@b.example"));
        let name = parse_value(ValueType::Name, "山田/やまだ", Lang::Ja, &d).norm;
        assert_eq!(name["text"], json!("山田"));
        assert_eq!(name["alt"], json!(["やまだ"]));
    }

    fn local_of(v: &Value) -> String {
        v["local"].as_str().unwrap_or("").to_string()
    }

    #[test]
    fn checklist_parse_date_words_do_not_become_today() {
        let d = taipei();
        // Sunday 2026-12-20. A date word that parses is that day, not today.
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "明早9點", Lang::ZhTw, &d).norm), "2026-12-21T09:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "今早9點", Lang::ZhTw, &d).norm), "2026-12-20T09:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "明朝9點", Lang::ZhTw, &d).norm), "2026-12-21T09:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "tomorrow 7pm", Lang::ZhTw, &d).norm), "2026-12-21T19:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "mañana 8pm", Lang::En, &d).norm), "2026-12-21T20:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "December 25 at 7pm", Lang::En, &d).norm), "2026-12-25T19:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "12/25 7pm", Lang::En, &d).norm), "2026-12-25T19:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "下個月5號晚上七點", Lang::ZhTw, &d).norm), "2027-01-05T19:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "25.12.2026 um 19 Uhr", Lang::De, &d).norm), "2026-12-25T19:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "あした午後7時", Lang::Ja, &d).norm), "2026-12-21T19:00");
        assert_eq!(parse_value(ValueType::Date, "来月5日", Lang::Ja, &d).norm, json!("2027-01-05"));
        assert_eq!(parse_value(ValueType::Date, "5 janvier", Lang::Fr, &d).norm, json!("2027-01-05"));
        assert_eq!(parse_value(ValueType::Date, "5 de enero", Lang::Es, &d).norm, json!("2027-01-05"));
        // Date-shaped but not a day we can place: not the destination's today.
        assert!(parse_value(ValueType::Datetime, "weekend at 7pm", Lang::En, &d).norm.is_null());
        // No date words at all: the destination's today.
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "7pm", Lang::En, &d).norm), "2026-12-20T19:00");
    }

    #[test]
    fn checklist_parse_night_twelve_and_markers() {
        let d = taipei();
        assert_eq!(parse_value(ValueType::Time, "晚上十二點", Lang::ZhTw, &d).norm, json!("00:00"));
        assert_eq!(parse_value(ValueType::Time, "半夜十二點", Lang::ZhTw, &d).norm, json!("00:00"));
        assert_eq!(parse_value(ValueType::Time, "午夜12點", Lang::ZhTw, &d).norm, json!("00:00"));
        assert_eq!(parse_value(ValueType::Time, "夜7時", Lang::Ja, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "今夜7時", Lang::Ja, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "夕方6時", Lang::Ja, &d).norm, json!("18:00"));
        assert_eq!(parse_value(ValueType::Time, "深夜11點", Lang::ZhTw, &d).norm, json!("23:00"));
        // Evening midnight is the next calendar day. 凌晨十二點 stays on the named day.
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "晚上十二點", Lang::ZhTw, &d).norm), "2026-12-21T00:00");
        assert_eq!(local_of(&parse_value(ValueType::Datetime, "凌晨十二點", Lang::ZhTw, &d).norm), "2026-12-20T00:00");
        assert_eq!(parse_value(ValueType::Time, "12 minuit", Lang::Fr, &d).norm, json!("00:00"));
        assert_eq!(parse_value(ValueType::Time, "12 medianoche", Lang::Es, &d).norm, json!("00:00"));
        assert_eq!(parse_value(ValueType::Time, "12 midnight", Lang::En, &d).norm, json!("00:00"));
        assert_eq!(parse_value(ValueType::Time, "um 12 Uhr nachts", Lang::De, &d).norm, json!("00:00"));
    }

    #[test]
    fn checklist_parse_range_second_hour() {
        let d = taipei();
        let night = parse_value(ValueType::TimeRange, "晚上十一點到一點", Lang::ZhTw, &d).norm;
        assert_eq!(local_of(&night["from"]), "2026-12-20T23:00", "{night}");
        assert_eq!(local_of(&night["to"]), "2026-12-21T01:00", "{night}");
        let morning = parse_value(ValueType::TimeRange, "上午十一點到一點", Lang::ZhTw, &d).norm;
        assert_eq!(local_of(&morning["from"]), "2026-12-20T11:00", "{morning}");
        assert_eq!(local_of(&morning["to"]), "2026-12-20T13:00", "{morning}");
        let de = parse_value(ValueType::TimeRange, "23 Uhr-1 Uhr", Lang::De, &d).norm;
        assert_eq!(local_of(&de["from"]), "2026-12-20T23:00", "{de}");
        assert_eq!(local_of(&de["to"]), "2026-12-21T01:00", "{de}");
        let fr = parse_value(ValueType::TimeRange, "23h-1h", Lang::Fr, &d).norm;
        assert_eq!(local_of(&fr["from"]), "2026-12-20T23:00", "{fr}");
        assert_eq!(local_of(&fr["to"]), "2026-12-21T01:00", "{fr}");
        let ja = parse_value(ValueType::TimeRange, "夜11時-1時", Lang::Ja, &d).norm;
        assert_eq!(local_of(&ja["from"]), "2026-12-20T23:00", "{ja}");
        assert_eq!(local_of(&ja["to"]), "2026-12-21T01:00", "{ja}");
        let es = parse_value(ValueType::TimeRange, "23:00-1:00", Lang::Es, &d).norm;
        assert_eq!(local_of(&es["to"]), "2026-12-21T01:00", "{es}");
    }

    #[test]
    fn checklist_parse_money_adjacent_and_currency() {
        let d = taipei();
        let eu = parse_value(ValueType::Money, "12,50 €", Lang::De, &d).norm;
        assert_eq!(eu["amount"], json!("12.50"), "{eu}");
        assert_eq!(eu["currency"], json!("EUR"));
        let thou = parse_value(ValueType::Money, "1.500 €", Lang::Fr, &d).norm;
        assert_eq!(thou["amount"], json!("1500"), "{thou}");
        assert_eq!(thou["currency"], json!("EUR"));
        let yen = parse_value(ValueType::Money, "500 yen for 2 people", Lang::En, &d).norm;
        assert_eq!(yen["amount"], json!("500"), "{yen}");
        assert_eq!(yen["currency"], json!("JPY"));
        assert!(parse_value(ValueType::Money, "5000-6000円", Lang::Ja, &d).norm.is_null());
        let nt = parse_value(ValueType::Money, "NT$500", Lang::ZhTw, &d).norm;
        assert_eq!(nt["amount"], json!("500"));
        assert_eq!(nt["currency"], json!("TWD"), "{nt}");
        let hk = parse_value(ValueType::Money, "HK$300", Lang::ZhTw, &d).norm;
        assert_eq!(hk["currency"], json!("HKD"), "{hk}");
        let us = parse_value(ValueType::Money, "US$20", Lang::En, &d).norm;
        assert_eq!(us["currency"], json!("USD"), "{us}");
        let bare_dollar = parse_value(ValueType::Money, "$500", Lang::En, &d).norm;
        assert_eq!(bare_dollar["amount"], json!("500"));
        assert!(bare_dollar.get("currency").is_none(), "{bare_dollar}");
        let zh_yen = parse_value(ValueType::Money, "¥500", Lang::ZhTw, &d).norm;
        assert_eq!(zh_yen["amount"], json!("500"));
        assert!(zh_yen.get("currency").is_none(), "bare ¥ in Chinese does not name JPY: {zh_yen}");
        assert_eq!(parse_value(ValueType::Money, "¥500", Lang::Ja, &d).norm["currency"], json!("JPY"));
        let es = parse_value(ValueType::Money, "12,50 €", Lang::Es, &d).norm;
        assert_eq!(es["amount"], json!("12.50"));
        // A range is no single amount, whatever joins the two.
        for (text, lang) in [("between 5000 and 6000 yen", Lang::En), ("3,000円から5,000円", Lang::Ja), ("5000-6000円", Lang::Ja), ("5000-6000 yen", Lang::En)] {
            assert!(parse_value(ValueType::Money, text, lang, &d).norm.is_null(), "{text}");
        }
        assert_eq!(parse_value(ValueType::Money, "500 yen for 2 people", Lang::En, &d).norm["amount"], json!("500"));
    }

    /// Afternoon 12 is noon; night 0–5 stays small; evening 12 is midnight.
    #[test]
    fn checklist_parse_noon_and_small_night_hours() {
        let d = taipei();
        for (text, lang, want) in [
            ("12pm", Lang::En, "12:00"),
            ("12:30pm", Lang::En, "12:30"),
            ("12 p.m.", Lang::En, "12:00"),
            ("下午12點", Lang::ZhTw, "12:00"),
            ("下午十二點", Lang::ZhTw, "12:00"),
            ("午後12時", Lang::Ja, "12:00"),
            ("中午12點", Lang::ZhTw, "12:00"),
            ("12am", Lang::En, "00:00"),
            ("11pm", Lang::En, "23:00"),
            ("半夜一點", Lang::ZhTw, "01:00"),
            ("深夜1時", Lang::Ja, "01:00"),
            ("深夜0時", Lang::Ja, "00:00"),
            ("夜0時", Lang::Ja, "00:00"),
            ("半夜0點", Lang::ZhTw, "00:00"),
            ("晚上十二點", Lang::ZhTw, "00:00"),
            ("夜7時", Lang::Ja, "19:00"),
            ("夕方6時", Lang::Ja, "18:00"),
            ("晚上七點", Lang::ZhTw, "19:00"),
        ] {
            assert_eq!(parse_value(ValueType::Time, text, lang, &d).norm, json!(want), "{text}");
        }
    }

    #[test]
    fn checklist_parse_dot_date_not_a_clock() {
        let d = taipei();
        assert!(parse_value(ValueType::Time, "20.12.2026", Lang::De, &d).norm.is_null());
        assert_eq!(parse_value(ValueType::Date, "20.12.2026", Lang::De, &d).norm, json!("2026-12-20"));
        assert_eq!(parse_value(ValueType::Date, "25.12.2026", Lang::De, &d).norm, json!("2026-12-25"));
        // A dot clock with no year is still a time.
        assert_eq!(parse_value(ValueType::Time, "19.30", lang("id"), &d).norm, json!("19:30"));
    }

    #[test]
    fn checklist_parse_this_weekday_and_year_roll() {
        // Sunday 2026-12-20.
        let d = taipei();
        assert_eq!(parse_value(ValueType::Date, "this friday", Lang::En, &d).norm, json!("2026-12-25"));
        assert_eq!(parse_value(ValueType::Date, "this Friday", Lang::En, &d).norm, json!("2026-12-25"));
        // 這週五 on a Sunday: the ISO week's Friday (12-18) is past, so the coming one.
        assert_eq!(parse_value(ValueType::Date, "這週五", Lang::ZhTw, &d).norm, json!("2026-12-25"));
        assert_eq!(parse_value(ValueType::Date, "本週五", Lang::ZhTw, &d).norm, json!("2026-12-25"));
        assert_eq!(parse_value(ValueType::Date, "1月5日", Lang::ZhTw, &d).norm, json!("2027-01-05"));
        assert_eq!(parse_value(ValueType::Date, "12月25日", Lang::ZhTw, &d).norm, json!("2026-12-25"));
        assert_eq!(parse_value(ValueType::Date, "12月1日", Lang::ZhTw, &d).norm, json!("2027-12-01"));
    }

    #[test]
    fn checklist_parse_unmarked_hour_is_ambiguous() {
        let d = taipei();
        let zh = parse_value(ValueType::Time, "7點", Lang::ZhTw, &d).norm;
        assert_eq!(zh["h"], json!(7));
        assert_eq!(zh["m"], json!(0));
        assert_eq!(zh["ambiguous_ampm"], json!(true));
        assert_eq!(zh["candidates"], json!(["07:00", "19:00"]));
        assert_ne!(zh, json!("07:00"));
        let ja = parse_value(ValueType::Time, "7時", Lang::Ja, &d).norm;
        assert_eq!(ja["candidates"], json!(["07:00", "19:00"]));
        let en = parse_value(ValueType::Time, "7:00", Lang::En, &d).norm;
        assert_eq!(en["ambiguous_ampm"], json!(true), "{en}");
        assert_eq!(en["candidates"], json!(["07:00", "19:00"]));
        let de = parse_value(ValueType::Time, "7 Uhr", Lang::De, &d).norm;
        assert_eq!(de["candidates"], json!(["07:00", "19:00"]), "{de}");
        let fr = parse_value(ValueType::Time, "7h", Lang::Fr, &d).norm;
        assert_eq!(fr["candidates"], json!(["07:00", "19:00"]), "{fr}");
        let es = parse_value(ValueType::Time, "7:00", Lang::Es, &d).norm;
        assert_eq!(es["ambiguous_ampm"], json!(true), "{es}");
        // A marker, a 24-hour clock, or a zero-padded hour is not a guess.
        assert_eq!(parse_value(ValueType::Time, "7pm", Lang::En, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "19:30", Lang::En, &d).norm, json!("19:30"));
        assert_eq!(parse_value(ValueType::Time, "02:30", Lang::En, &d).norm, json!("02:30"));
        let when = parse_value(ValueType::Datetime, "明天7點", Lang::ZhTw, &d).norm;
        assert_eq!(when["ambiguous_ampm"], json!(true), "{when}");
        assert_eq!(when["date"], json!("2026-12-21"));
        assert_eq!(when["candidates"], json!(["07:00", "19:00"]));
        assert!(when["local"].is_null(), "{when}");
    }

    #[test]
    fn checklist_parse_es_pt_number_words() {
        let d = taipei();
        // Spanish 1–12. "un" stays unmapped: it is also the article.
        let es = ["uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "diez", "once", "doce"];
        for (i, w) in es.iter().enumerate() {
            assert_eq!(parse_value(ValueType::Count, w, Lang::Es, &d).norm, json!(i + 1), "{w}");
        }
        // Portuguese 1–12. "um" stays unmapped: it is the article, and German "um 12 Uhr".
        let pt = ["uma", "dois", "três", "quatro", "cinco", "seis", "sete", "oito", "nove", "dez", "onze", "doze"];
        for (i, w) in pt.iter().enumerate() {
            assert_eq!(parse_value(ValueType::Count, w, Lang::Pt, &d).norm, json!(i + 1), "{w}");
        }
        assert!(parse_value(ValueType::Count, "um", Lang::Pt, &d).norm.is_null());
        assert_eq!(parse_value(ValueType::Party, "para seis personas", Lang::Es, &d).norm, json!({"adults": 6}));
        assert_eq!(parse_value(ValueType::Party, "para seis pessoas", Lang::Pt, &d).norm, json!({"adults": 6}));
        assert_eq!(parse_value(ValueType::Party, "para cinco personas", Lang::Es, &d).norm, json!({"adults": 5}));
    }
}
