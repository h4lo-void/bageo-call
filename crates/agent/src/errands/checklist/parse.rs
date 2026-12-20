// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Pure parsers for checklist values. Nothing in the call path calls this.
//!
//! Relative days are counted on the destination clock ([`Destination`], built
//! from [`crate::errands::CallClock`] and [`crate::phone_region::errand_destination`]).
//! When that clock cannot pick one zone, a relative day is not stored as the
//! shop's today: the owner's date is only a display candidate, with `tz: null`
//! and `ambiguous: true`.
//!
//! A bare hour is not shifted into the evening. "7點半" is 07:30; "下午三點" and
//! "7pm" carry their own part of the day. A currency is recorded only when the
//! words name one, never from the country. `Checklist` does not exist yet, so
//! this does not fill one.

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde_json::{json, Value};

use crate::locale::Lang;

use super::ValueType;

/// A value as written, cut to 80 graphemes, and its normalized form.
/// `norm` is JSON null when it does not parse. A null norm is never a confirmation.
#[derive(Debug, Clone, PartialEq)]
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
}

impl Destination {
    /// The destination clock of `number` (read as `home` reads a local number),
    /// from a [`crate::errands::CallClock`] already resolved for that number.
    pub fn from_clock(clock: &crate::errands::CallClock, number: &str, home: &str) -> Self {
        let owner_day = clock.owner.date_naive();
        let phone_region = crate::phone_region::errand_destination(number, Some(home)).map(|n| n.country.to_string());
        if clock.day_unknown {
            return Self { day: None, zone: None, day_unknown: true, owner_day, rule: None, phone_region };
        }
        let day = clock.theirs.as_ref().map(|(t, _)| t.date_naive()).unwrap_or(owner_day);
        let placed = zone_rule(number, home);
        let zone = clock.theirs.as_ref().map(|(_, z)| z.clone()).or_else(|| placed.map(|r| r.name.to_string()));
        let rule = placed.and_then(|r| match zone.as_deref() {
            Some(z) if z == r.name => Some(r.rule),
            None => Some(r.rule),
            Some(_) => None,
        });
        Self { day: Some(day), zone, day_unknown: false, owner_day, rule, phone_region }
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

fn parse_norm(ty: ValueType, text: &str, lang: Lang, dest: &Destination) -> Value {
    if text.trim().is_empty() {
        return Value::Null;
    }
    match ty {
        ValueType::Date => parse_date(text, lang, dest).unwrap_or(Value::Null),
        ValueType::Time => parse_time(text).map(|t| json!(hhmm(t.0, t.1))).unwrap_or(Value::Null),
        ValueType::Datetime => parse_datetime(text, lang, dest).unwrap_or(Value::Null),
        ValueType::TimeRange => parse_time_range(text, lang, dest).unwrap_or(Value::Null),
        ValueType::CheckinOut => parse_checkin_out(text, lang, dest).unwrap_or(Value::Null),
        ValueType::Count => parse_count(text, lang).map(|n| json!(n)).unwrap_or(Value::Null),
        ValueType::Party => parse_party(text, lang).unwrap_or(Value::Null),
        ValueType::Money => parse_money(text).unwrap_or(Value::Null),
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
        "one" | "uno" | "una" => 1,
        "two" | "dos" | "deux" | "zwei" | "dois" | "duas" => 2,
        "three" | "tres" | "trois" | "drei" | "três" => 3,
        "four" | "cuatro" | "quatre" | "vier" | "quatro" => 4,
        "five" | "cinco" | "cinq" | "fünf" | "seis" => 5,
        "six" | "sechs" => 6,
        "seven" | "siete" | "sept" | "sieben" | "sete" => 7,
        "eight" | "ocho" | "huit" | "acht" | "oito" => 8,
        "nine" | "nueve" | "neuf" | "neun" | "nove" => 9,
        "ten" | "diez" | "dix" | "zehn" | "dez" => 10,
        "eleven" | "once" | "onze" | "elf" => 11,
        "twelve" | "doce" | "douze" | "zwölf" => 12,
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
    Pm,
    Noon,
}

struct Clock {
    h: u32,
    m: u32,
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
        Some(Marker::Pm) => {
            if h < 12 {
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
    let pre: String = c[i.saturating_sub(8)..i].iter().collect();
    if pre.contains("中午") || pre.contains("正午") || pre.contains("점심") {
        Some(Marker::Noon)
    } else if pre.contains("下午")
        || pre.contains("晚上")
        || pre.contains("晚間")
        || pre.contains("傍晚")
        || pre.contains("今晚")
        || pre.contains("明晚")
        || pre.contains("午後")
        || pre.contains("午后")
        || pre.contains("오후")
        || pre.contains("저녁")
        || pre.contains("밤")
    {
        Some(Marker::Pm)
    } else if pre.contains("凌晨") || pre.contains("午前") || pre.contains("오전") {
        Some(Marker::Am)
    } else if pre.contains("上午") || pre.contains("早上") || pre.contains("早晨") || pre.contains("清晨") || pre.contains("아침") {
        Some(Marker::Morning)
    } else {
        None
    }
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
    const PM: &[&str] = &["вечера", "μ.μ", "μμ", "مساء", "בערב", "शाम", "บ่าย", "ညနေ"];
    const AM: &[&str] = &["утра", "π.μ", "πμ", "صباح", "בבוקר", "सुबह", "เช้า"];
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
    let marker_pre = marker_before(c, i);
    if let Some(found) = colon_clock(c, i, h_raw, len, marker_pre) {
        return Some(found);
    }
    if let Some(found) = dot_clock(c, i, h_raw, len, marker_pre) {
        return Some(found);
    }
    if is_hour_char(c.get(skip_spaces(c, after)).copied().unwrap_or(' ')) && !hours_long(c, skip_spaces(c, after)) {
        return cjk_clock(c, i, h_raw, marker_pre);
    }
    if let Some(unit_end) = hour_unit_end(c, after) {
        return unit_clock(c, i, h_raw, unit_end, marker_pre);
    }
    if let Some((marker, end)) = ampm_len(c, after) {
        let h = apply_marker(h_raw, Some(marker))?;
        return Some((Clock { h, m: 0 }, end));
    }
    if (1..=12).contains(&h_raw) && len <= 2 {
        let rest: String = c[after..].iter().collect();
        if let Some(marker) = marker_after_text(&rest) {
            let h = apply_marker(h_raw, Some(marker))?;
            return Some((Clock { h, m: 0 }, after));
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

fn colon_clock(c: &[char], i: usize, h_raw: u32, len: usize, marker_pre: Option<Marker>) -> Option<(Clock, usize)> {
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
    let h = apply_marker(h_raw, marker)?;
    Some((Clock { h, m: m as u32 }, end))
}

fn dot_clock(c: &[char], i: usize, h_raw: u32, len: usize, marker_pre: Option<Marker>) -> Option<(Clock, usize)> {
    let after = i + len;
    if c.get(after) != Some(&'.') {
        return None;
    }
    let (m, mn) = read_digits(c, after + 1, 2)?;
    if mn != 2 || m >= 60 || c.get(after + 1 + mn).copied().is_some_and(|ch| digit(ch).is_some()) {
        return None;
    }
    let end0 = after + 1 + mn;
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
    let h = apply_marker(h_raw, marker)?;
    Some((Clock { h, m: m as u32 }, end))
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
    let h = apply_marker(h_raw, marker)?;
    Some((Clock { h, m }, j))
}

fn unit_clock(c: &[char], i: usize, h_raw: u32, unit_end: usize, marker_pre: Option<Marker>) -> Option<(Clock, usize)> {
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
    let h = apply_marker(h_raw, marker)?;
    Some((Clock { h, m }, j.max(i + 1)))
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
    let h = apply_marker(hour, marker)?;
    Some((Clock { h, m }, k))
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
    let h = apply_marker(hour, marker)?;
    Some((Clock { h, m: 0 }, end))
}

fn parse_time(text: &str) -> Option<(u32, u32)> {
    let clocks = clocks_in(text);
    if clocks.len() == 1 {
        return Some((clocks[0].h, clocks[0].m));
    }
    // "7 到 8 點": the hour mark sits on the second number only.
    range_hours(text).map(|(a, _)| a)
}

fn range_hours(text: &str) -> Option<((u32, u32), (u32, u32))> {
    let clocks = clocks_in(text);
    if clocks.len() >= 2 {
        return Some(((clocks[0].h, clocks[0].m), (clocks[1].h, clocks[1].m)));
    }
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if let Some((h1, n1)) = hour_number(&c, i) {
            let j = skip_spaces(&c, i + n1);
            let sep = sep_at(&c, j)?;
            let k = skip_spaces(&c, j + sep);
            if let Some((h2, n2)) = hour_number(&c, k) {
                let after = skip_spaces(&c, k + n2);
                if is_hour_char(c.get(after).copied().unwrap_or(' ')) || ampm_len(&c, after).is_some() {
                    let marker = marker_before(&c, i).or_else(|| {
                        let end = ampm_len(&c, after).map(|(_, e)| e).unwrap_or(after + 1);
                        marker_after_text(&c[end.min(c.len())..].iter().collect::<String>())
                    });
                    let a = apply_marker(h1, marker)?;
                    let b = apply_marker(h2, marker)?;
                    let m2 = if c.get(after + 1) == Some(&'半') { 30 } else { 0 };
                    return Some(((a, 0), (b, m2)));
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
fn rel_words(lang: Lang) -> Vec<(&'static str, i64)> {
    let mut v = vec![
        ("大後天", 3),
        ("大后天", 3),
        ("後天", 2),
        ("后天", 2),
        ("明天", 1),
        ("明日", 1),
        ("明晚", 1),
        ("今天", 0),
        ("今日", 0),
        ("今晚", 0),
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
    for (w, n, l) in latin {
        if *l == lang {
            v.push((*w, *n));
        }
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
                return Some(place_weekday(base, wd, week_off(&pre)));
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
    let off = if pre.ends_with("next ") || pre.ends_with("próximo ") || pre.ends_with("proximo ") {
        Some(1)
    } else if pre.ends_with("this ") || pre.ends_with("este ") || pre.ends_with("cette ") {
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
    let mut out = Vec::new();
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if let Some((d, len, rel)) = abs_at(&c, i, base) {
            out.push((d, rel));
            i += len;
        } else {
            i += 1;
        }
    }
    out.sort();
    out.dedup();
    out
}

fn abs_at(c: &[char], i: usize, base: NaiveDate) -> Option<(NaiveDate, usize, bool)> {
    // YYYY-MM-DD or YYYY/MM/DD.
    if let Some((y, n)) = read_digits(c, i, 4) {
        if n == 4 && (1900..2200).contains(&y) && matches!(c.get(i + 4), Some('-' | '/' | '.')) {
            let sep = c[i + 4];
            if let Some((mo, mn)) = read_digits(c, i + 5, 2) {
                if (1..=12).contains(&mo) && c.get(i + 5 + mn) == Some(&sep) {
                    if let Some((d, dn)) = read_digits(c, i + 6 + mn, 2) {
                        if (1..=31).contains(&d) {
                            if let Some(day) = NaiveDate::from_ymd_opt(y as i32, mo as u32, d as u32) {
                                return Some((day, 6 + mn + dn, false));
                            }
                        }
                    }
                }
            }
        }
    }
    // N月D日 / N月D號, optional year before.
    if let Some((mo, mn)) = read_number(c, i) {
        if (1..=12).contains(&mo) && c.get(i + mn) == Some(&'月') {
            if let Some((d, dn)) = read_number(c, i + mn + 1) {
                if (1..=31).contains(&d) && matches!(c.get(i + mn + 1 + dn), Some('日' | '號' | '号')) {
                    let year = base.year();
                    if let Some(day) = NaiveDate::from_ymd_opt(year, mo as u32, d as u32) {
                        return Some((day, mn + dn + 2, true));
                    }
                }
            }
        }
    }
    None
}

fn parse_date(text: &str, lang: Lang, dest: &Destination) -> Option<Value> {
    let (day, relative) = one_day(text, lang, dest)?;
    Some(date_norm(day, dest, relative))
}

fn one_day(text: &str, lang: Lang, dest: &Destination) -> Option<(NaiveDate, bool)> {
    let (base, _) = base_day(dest);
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

fn parse_datetime(text: &str, lang: Lang, dest: &Destination) -> Option<Value> {
    let (day, relative) = one_day(text, lang, dest).or_else(|| {
        let (base, _) = base_day(dest);
        (clocks_in(text).len() == 1).then_some((base, true))
    })?;
    let (h, m) = clocks_in(text).first().map(|k| (k.h, k.m)).or_else(|| range_hours(text).map(|(a, _)| a))?;
    let local = NaiveDateTime::new(day, chrono::NaiveTime::from_hms_opt(h, m, 0)?);
    Some(datetime_norm(&format!("{}T{}", ymd(day), hhmm(h, m)), dest, relative, local))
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
    let ((h1, m1), (h2, m2)) = range_hours(text)?;
    let (day, relative) = one_day(text, lang, dest).unwrap_or_else(|| {
        let (base, _) = base_day(dest);
        (base, true)
    });
    let from = NaiveDateTime::new(day, chrono::NaiveTime::from_hms_opt(h1, m1, 0)?);
    let to_day = if (h2, m2) < (h1, m1) { add_days(day, 1)? } else { day };
    let to = NaiveDateTime::new(to_day, chrono::NaiveTime::from_hms_opt(h2, m2, 0)?);
    Some(json!({
        "from": datetime_norm(&format!("{}T{}", ymd(day), hhmm(h1, m1)), dest, relative, from),
        "to": datetime_norm(&format!("{}T{}", ymd(to_day), hhmm(h2, m2)), dest, relative, to),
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

fn parse_party(text: &str, lang: Lang) -> Option<Value> {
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
    read_number(&c, start).filter(|(_, n)| start + n == i || start + n <= i).map(|(v, _)| v)
}

fn generic_party(text: &str, lang: Lang) -> Option<u64> {
    let units = ["位", "人", "名", "명", "인", "people", "persons", "person", "pax", "guests", "guest"];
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
    ("円", "JPY"),
    ("원", "KRW"),
    ("฿", "THB"),
    ("₹", "INR"),
    ("₽", "RUB"),
    ("₪", "ILS"),
    ("¥", "JPY"),
    ("￥", "JPY"),
    ("€", "EUR"),
    ("£", "GBP"),
    ("$", "USD"),
];

fn parse_money(text: &str) -> Option<Value> {
    let c: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut amount = None;
    while i < c.len() {
        if digit(c[i]).is_some() {
            if let Some((s, n)) = amount_at(&c, i) {
                amount = Some(s);
                i += n;
                continue;
            }
        }
        i += 1;
    }
    let amount = amount?;
    let low = text.to_lowercase();
    // Letter codes must be their own word. Symbols and CJK may sit against the amount.
    // A bare 元 is not a currency: it does not name one.
    let currency = CURRENCIES.iter().find_map(|(tok, code)| {
        if tok.chars().all(|ch| ch.is_ascii_alphabetic()) {
            has_word_at(&low, &tok.to_lowercase()).map(|_| *code)
        } else if text.contains(tok) {
            Some(*code)
        } else {
            None
        }
    });
    let mut obj = serde_json::Map::new();
    obj.insert("amount".into(), json!(amount));
    if let Some(code) = currency {
        obj.insert("currency".into(), json!(code));
    }
    Some(Value::Object(obj))
}

fn amount_at(c: &[char], i: usize) -> Option<(String, usize)> {
    digit(c.get(i).copied()?)?;
    let mut s = String::new();
    let mut j = i;
    let mut dot = false;
    let mut frac = 0;
    while j < c.len() {
        if let Some(d) = digit(c[j]) {
            if dot {
                frac += 1;
                if frac > 2 {
                    return None;
                }
            }
            s.push(ascii_digit(d));
            j += 1;
        } else if c[j] == ',' && !dot {
            let ok = (1..=3).all(|k| c.get(j + k).copied().is_some_and(|ch| digit(ch).is_some()))
                && !c.get(j + 4).copied().is_some_and(|ch| digit(ch).is_some());
            if ok {
                j += 1;
                continue;
            }
            break;
        } else if c[j] == '.' && !dot {
            if !c.get(j + 1).copied().is_some_and(|ch| digit(ch).is_some()) {
                break;
            }
            dot = true;
            s.push('.');
            j += 1;
        } else {
            break;
        }
    }
    (!s.is_empty()).then_some((s, j - i))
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
        }
    }

    fn lang(code: &str) -> Lang {
        Lang::parse_any(code).unwrap()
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
        assert_eq!(parse_value(ValueType::Time, "7點半", Lang::ZhTw, &d).norm, json!("07:30"));
        assert_eq!(parse_value(ValueType::Time, "下午三點", Lang::ZhTw, &d).norm, json!("15:00"));
        assert_eq!(parse_value(ValueType::Time, "19:30", Lang::En, &d).norm, json!("19:30"));
        assert_eq!(parse_value(ValueType::Time, "7pm", Lang::En, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "7 pm", Lang::En, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "午後7時", Lang::Ja, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "오후 7시", Lang::Ko, &d).norm, json!("19:00"));
        assert_eq!(parse_value(ValueType::Time, "일곱 시 반", Lang::Ko, &d).norm, json!("07:30"));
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
}
