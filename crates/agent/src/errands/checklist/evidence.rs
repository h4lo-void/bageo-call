// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The evidence rules (plan §5.3): what the other side said decides whether an
//! item is confirmed. The model's `note_item` reports take an item no further
//! than heard. Nothing in the call path calls this yet.
//!
//! The words of one attempt are read from the start every time
//! ([replay_lines]): during the call after each of their turns, and once more
//! with the whole transcript at the end. The last thing they said decides.
//!
//! Their side is their lines between two AI lines. A line said while a keypad
//! menu or recording plays ([Side::Menu]), or one that repeats the AI's line
//! before it (an echo), is not theirs.
//!
//! A proposal is an AI line naming, for every accept group, one of the owner's
//! values, and no number outside what the owner gave. Their first real answer
//! to it is a yes only with a yes phrase of the call language
//! ([ACCEPT_PHRASES]), no negation, no full or waitlist or hold-on words, not
//! in a question, and no number the proposal did not have. "OK", "好的",
//! "かしこまりました" and the like only say they heard. They may also say the
//! whole proposal themselves with a yes phrase. A language without a yes and a
//! question list only has the second way, and only with a `they_agreed` report
//! pointing at that line.
//!
//! Hold-on and waitlist words set the turn aside: their next turn answers.
//! A yes that a later negation or correction takes back is heard again, or
//! declined when they say they are full.

use std::sync::LazyLock;

use serde_json::Value;

use crate::core_pack::words::closing::EXTRA_NEGATIONS;
use crate::core_pack::words::errand_cues::{
    ACCEPT_PHRASES, CORRECTION_PHRASES, FULL_PHRASES, HOLD_ON_PHRASES, NEGATION_PHRASES, QUESTION_ENDINGS, WAITLIST_PHRASES,
};
use crate::core_pack::words::gemini_live::{ACK_CHARS, ACK_WORDS};
use crate::core_pack::words::lang_lock::NEGATION_WORDS;
use crate::core_pack::words::locale::{NEGATIONS, TH_NEGATIONS};
use crate::core_pack::words::preflight::KO_HOURS;
use crate::locale::Lang;

use super::parse::{self, Destination, Val};
use super::state::{Checklist, ItemState, Note, State, AI_OUT_OF_RANGE};
use super::{Role, ValueType};

/// Made only here: what [super::state::ItemState::confirm] asks for.
pub struct Proof(());

/// Who said a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ai,
    Them,
    /// Their side while a keypad menu or a recording plays: not their word.
    Menu,
}

/// One finished line of this attempt.
#[derive(Debug, Clone, Copy)]
pub struct Line<'a> {
    pub seq: u64,
    pub who: Side,
    pub text: &'a str,
}

/// An item whose state moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub item: String,
    pub from: State,
    pub to: State,
}

/// Their turn just finished: read the attempt's lines again.
pub fn on_their_turn(c: &mut Checklist, lines: &[Line<'_>], lang: Lang) -> Vec<Change> {
    replay_lines(c, lines, lang)
}

/// After the call: the whole transcript (`對方：` and `接聽：` lines) decides.
pub fn replay(c: &mut Checklist, dialogue: &str, lang: Lang) -> Vec<Change> {
    replay_lines(c, &lines_of(dialogue), lang)
}

/// The transcript's lines, numbered from 1. Other lines are left out.
pub fn lines_of(dialogue: &str) -> Vec<Line<'_>> {
    let mut out = Vec::new();
    for l in dialogue.lines() {
        let l = l.trim();
        let (who, text) = if let Some(t) = l.strip_prefix("對方：") {
            (Side::Them, t)
        } else if let Some(t) = l.strip_prefix("接聽：") {
            (Side::Ai, t)
        } else {
            continue;
        };
        out.push(Line { seq: out.len() as u64 + 1, who, text });
    }
    out
}

/// A `note_item` call. One of another attempt, or without an item and event,
/// changes nothing. The report is kept and the lines are read again with it.
pub fn note(c: &mut Checklist, attempt: u32, args: &Value, lines: &[Line<'_>], lang: Lang) -> Vec<Change> {
    let s = |k: &str| crate::errands::take_graphemes(args.get(k).and_then(Value::as_str).unwrap_or("").trim(), NOTE_TEXT_MAX);
    let n = Note { attempt, item: s("item"), event: s("event"), value: s("value"), norm: s("norm"), their_words: s("their_words") };
    if n.item.is_empty() || n.event.is_empty() || !c.keep_note(n) {
        return Vec::new();
    }
    replay_lines(c, lines, lang)
}

const NOTE_TEXT_MAX: usize = 200;

/// Read every line of the attempt again, then the model's reports. No lines
/// at all (a restart that lost them) changes nothing: heard stays heard.
pub fn replay_lines(c: &mut Checklist, lines: &[Line<'_>], lang: Lang) -> Vec<Change> {
    if lines.is_empty() {
        return Vec::new();
    }
    let before: Vec<State> = c.items.iter().map(|i| i.state).collect();
    for i in &mut c.items {
        i.reset_evidence();
    }
    c.warnings.retain(|w| w.code != AI_OUT_OF_RANGE);
    let evs = events(lines);
    let walk = Walk::new(c, lang);
    walk.run(c, &evs);
    apply_notes(c, &evs, lang);
    c.items
        .iter()
        .zip(before)
        .filter(|(i, b)| i.state != *b)
        .map(|(i, b)| Change { item: i.id.clone(), from: b, to: i.state })
        .collect()
}

// ---------------------------------------------------------------- lines into turns

enum Ev {
    Ai(u64, String),
    Them(u64, String),
}

fn events(lines: &[Line<'_>]) -> Vec<Ev> {
    let mut out = Vec::new();
    let mut last_ai: Option<&str> = None;
    let mut cur: Option<(u64, String)> = None;
    for l in lines {
        match l.who {
            Side::Ai => {
                if let Some((seq, text)) = cur.take() {
                    out.push(Ev::Them(seq, text));
                }
                out.push(Ev::Ai(l.seq, l.text.to_string()));
                last_ai = Some(l.text);
            }
            Side::Menu => {}
            Side::Them => {
                if fold(l.text).is_empty() || last_ai.is_some_and(|a| echo(l.text, a)) {
                    continue;
                }
                match cur.as_mut() {
                    Some((_, text)) => {
                        text.push(' ');
                        text.push_str(l.text.trim());
                    }
                    None => cur = Some((l.seq, l.text.trim().to_string())),
                }
            }
        }
    }
    if let Some((seq, text)) = cur {
        out.push(Ev::Them(seq, text));
    }
    out
}

/// Their line is the AI's line before it coming back: the same, or a part of
/// it at least 8 letters and digits long.
fn echo(theirs: &str, ai: &str) -> bool {
    let t = fold(theirs);
    let a = fold(ai);
    !t.is_empty() && (t == a || (t.chars().count() >= 8 && a.contains(&t)))
}

// ---------------------------------------------------------------- text

/// Lower case, full-width Latin as ASCII, every Nd digit as ASCII, one apostrophe.
fn norm_text(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{2018}' | '\u{2019}' | '`' => '\'',
            _ => c,
        })
        .map(|c| if c.is_ascii_digit() { c } else { parse::digit(c).and_then(|d| char::from_digit(d, 10)).unwrap_or(c) })
        .flat_map(char::to_lowercase)
        .filter(|c| *c != '\u{307}')
        .collect()
}

/// Letters and digits only (the fold `said_by_them` uses), digits as ASCII.
fn fold(s: &str) -> String {
    norm_text(s).chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `quote` (parts cut with "…" each) stands in `text`.
fn said_in(quote: &str, text: &str) -> bool {
    let text = fold(text);
    let parts: Vec<String> = quote.split(['…', '⋯']).flat_map(|p| p.split("...")).map(fold).filter(|p| !p.is_empty()).collect();
    !parts.is_empty() && parts.iter().all(|p| text.contains(p.as_str()))
}

/// Thai, Lao, Myanmar and Khmer are written without spaces: found anywhere.
fn unspaced(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF)
}

/// A letter or digit of a script that puts spaces between words.
fn latin(c: char) -> bool {
    (c.is_ascii_alphanumeric() || (c.is_alphabetic() && (c as u32) < 0x2E80)) && !unspaced(c)
}

/// Where `w` (lower case) stands in `low` as a word of its own, like
/// [crate::preflight::has_word]: Latin-like scripts at word edges, the rest anywhere.
fn spans(low: &str, w: &str) -> Vec<(usize, usize)> {
    let (Some(first), Some(last)) = (w.chars().next(), w.chars().last()) else {
        return Vec::new();
    };
    low.match_indices(w)
        .filter(|(i, _)| {
            let before = low[..*i].chars().next_back();
            let after = low[i + w.len()..].chars().next();
            !(latin(first) && before.is_some_and(latin)) && !(latin(last) && after.is_some_and(latin))
        })
        .map(|(i, _)| (i, i + w.len()))
        .collect()
}

type Table = [(&'static str, &'static [&'static str])];

fn spans_of(low: &str, words: impl Iterator<Item = &'static str>) -> Vec<(usize, usize)> {
    words.flat_map(|w| spans(low, &w.to_lowercase())).collect()
}

fn every(table: &Table) -> impl Iterator<Item = &'static str> + '_ {
    table.iter().flat_map(|&(_, words)| words.iter().copied())
}

/// The call language's list. Both Chinese lists for either Chinese.
fn of_lang(table: &Table, lang: Lang) -> impl Iterator<Item = &'static str> + '_ {
    let code = lang.code();
    let zh = code.starts_with("zh");
    table.iter().filter(move |(c, _)| *c == code || (zh && c.starts_with("zh"))).flat_map(|&(_, words)| words.iter().copied())
}

fn has_lang(table: &Table, lang: Lang) -> bool {
    of_lang(table, lang).next().is_some()
}

fn hits(low: &str, table: &Table) -> bool {
    !spans_of(low, every(table)).is_empty()
}

/// Only acknowledgements: "嗯", "好的", "ok", "mhm".
fn ack_only(text: &str) -> bool {
    let low = norm_text(text);
    let ack_chars: &str = &ACK_CHARS;
    low.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .all(|t| t.chars().all(|c| ack_chars.contains(c)) || ACK_WORDS.contains(&t))
}

/// An AI line that does not take a proposal back: three letters or fewer, or
/// acknowledgements only.
fn ai_filler(text: &str) -> bool {
    fold(text).chars().count() <= 3 || ack_only(text)
}

// ---------------------------------------------------------------- numbers

const CJK_NUMERALS: &str = "零〇一二兩两三四五六七八九十百千萬万";
/// After a lone 一 that is a number ("一位", "一點"), not "一下" or "一定".
const CJK_UNITS: &str = "點点時时位人名個个号號日月分天番件";
const KO_COUNTERS: &str = "시명분개";

static NEUTRAL: LazyLock<Destination> = LazyLock::new(|| {
    let owner = chrono::DateTime::from_timestamp(0, 0).unwrap_or_default().fixed_offset();
    Destination::from_clock(&crate::errands::CallClock { owner, theirs: None, day_unknown: true }, "", "")
});

/// A number word or numeral run read by the checklist parser.
fn word_value(word: &str, lang: Lang) -> Option<u64> {
    parse::parse_value(ValueType::Count, word, lang, &NEUTRAL).norm.as_u64()
}

/// The numbers said in `low` ([norm_text]): digits, CJK numerals, Korean
/// counted numbers ("두 명") and the parser's number words. A phone or
/// reference (a run of 5 digits, or 7 in groups) is not a number here, nor is
/// a "one" that is an article ("una mesa").
fn numbers(low: &str, lang: Lang) -> Vec<u64> {
    let c: Vec<char> = low.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_ascii_digit() {
            let mut groups: Vec<(u64, usize)> = Vec::new();
            let mut j = i;
            loop {
                let s = j;
                let mut v: u64 = 0;
                while j < c.len() && c[j].is_ascii_digit() {
                    v = v.saturating_mul(10).saturating_add(u64::from(c[j] as u32 - '0' as u32));
                    j += 1;
                }
                groups.push((v, j - s));
                if j + 1 < c.len() && matches!(c[j], '-' | ' ' | '.' | '(' | ')') && c[j + 1].is_ascii_digit() {
                    j += 1;
                } else {
                    break;
                }
            }
            let total: usize = groups.iter().map(|g| g.1).sum();
            if !(groups.iter().any(|g| g.1 >= 5) || (groups.len() >= 2 && total >= 7)) {
                out.extend(groups.iter().map(|g| g.0));
            }
            i = j;
            continue;
        }
        if CJK_NUMERALS.contains(ch) {
            let s = i;
            while i < c.len() && CJK_NUMERALS.contains(c[i]) {
                i += 1;
            }
            let run: String = c[s..i].iter().collect();
            if run == "一" && !c.get(i).is_some_and(|u| CJK_UNITS.contains(*u)) {
                continue;
            }
            if let Some(v) = word_value(&run, lang) {
                out.push(v);
            }
            continue;
        }
        if is_hangul(ch) && (i == 0 || !is_hangul(c[i - 1])) {
            if let Some((v, n)) = ko_counted(&c, i) {
                out.push(v);
                i += n;
                continue;
            }
        }
        if latin(ch) && ch.is_alphabetic() {
            let s = i;
            while i < c.len() && latin(c[i]) && c[i].is_alphabetic() {
                i += 1;
            }
            let word: String = c[s..i].iter().collect();
            if let Some(v) = word_value(&word, lang).filter(|v| *v != 1) {
                out.push(v);
            }
            continue;
        }
        i += 1;
    }
    out
}

fn is_hangul(c: char) -> bool {
    ('\u{AC00}'..='\u{D7A3}').contains(&c)
}

/// "두 명", "일곱 시": a native Korean number with a counter after it. "네" alone is a yes.
fn ko_counted(c: &[char], i: usize) -> Option<(u64, usize)> {
    let rest: String = c[i..c.len().min(i + 4)].iter().collect();
    let (n, word) = KO_HOURS.iter().enumerate().filter(|(_, w)| rest.starts_with(**w)).max_by_key(|(_, w)| w.chars().count())?;
    let mut j = i + word.chars().count();
    if c.get(j) == Some(&' ') {
        j += 1;
    }
    let counted = c.get(j).is_some_and(|x| KO_COUNTERS.contains(*x)) || (c.get(j) == Some(&'사') && c.get(j + 1) == Some(&'람'));
    counted.then_some((n as u64 + 1, word.chars().count()))
}

/// `n` as a clock hour: 7 and 19, 12 and 0.
fn same_hours(n: u64) -> Vec<u64> {
    let mut v = vec![n];
    match n {
        0 => v.push(12),
        12 => v.push(0),
        1..=11 => v.push(n + 12),
        13..=23 => v.push(n - 12),
        _ => {}
    }
    v
}

fn half_said(low: &str) -> bool {
    low.contains('半') || low.contains('반')
}

// ---------------------------------------------------------------- what they said

struct Cues {
    /// A yes phrase of the call language, outside a question, with no question
    /// in the turn that names a number.
    accept: bool,
    neg: bool,
    full: bool,
    hold: bool,
    waitlist: bool,
    correction: bool,
    /// Some part of it is a question.
    question: bool,
    filler: bool,
    nums: Vec<u64>,
}

const CLAUSE_ENDS: &str = "。，,.!！?？、;；\n…؟¿¡،";

fn cues(text: &str, lang: Lang) -> Cues {
    let low = norm_text(text);
    let accept_all = spans_of(&low, every(&ACCEPT_PHRASES));
    let negations = spans_of(
        &low,
        NEGATION_WORDS.iter().chain(NEGATIONS.iter()).chain(EXTRA_NEGATIONS.iter()).chain(TH_NEGATIONS.iter()).copied().chain(every(&NEGATION_PHRASES)),
    );
    // "no problem", "kein Problem": the negation is part of a yes.
    let neg = negations.iter().any(|&(s, e)| !accept_all.iter().any(|&(a, b)| a <= s && e <= b));
    let clauses = clauses(&low);
    let question_at = |pos: usize| clauses.iter().any(|q| q.question && q.s <= pos && pos <= q.e);
    let asks_numbers = clauses.iter().any(|q| q.question && !numbers(&low[q.s..q.e], lang).is_empty());
    let accept = !asks_numbers && spans_of(&low, of_lang(&ACCEPT_PHRASES, lang)).iter().any(|&(s, _)| !question_at(s));
    Cues {
        accept,
        neg,
        full: hits(&low, &FULL_PHRASES),
        hold: hits(&low, &HOLD_ON_PHRASES),
        waitlist: hits(&low, &WAITLIST_PHRASES),
        correction: hits(&low, &CORRECTION_PHRASES),
        question: clauses.iter().any(|q| q.question),
        filler: ack_only(text),
        nums: numbers(&low, lang),
    }
}

struct Clause {
    s: usize,
    e: usize,
    question: bool,
}

/// Parts between punctuation. A part is a question when a question mark ends
/// it, "¿" opens it, or it has a question ending of any language: a
/// transcript without punctuation is still read.
fn clauses(low: &str) -> Vec<Clause> {
    let asks = |s: usize, e: usize| !spans_of(&low[s..e], every(&QUESTION_ENDINGS)).is_empty();
    let mut out = Vec::new();
    let mut s = 0;
    let mut opened = false;
    for (i, ch) in low.char_indices() {
        if !CLAUSE_ENDS.contains(ch) {
            continue;
        }
        if i > s {
            out.push(Clause { s, e: i, question: opened || matches!(ch, '?' | '？' | '؟') || asks(s, i) });
        }
        opened = ch == '¿';
        s = i + ch.len_utf8();
    }
    if s < low.len() {
        out.push(Clause { s, e: low.len(), question: opened || asks(s, low.len()) });
    }
    out
}

// ---------------------------------------------------------------- the owner's values

#[derive(Clone)]
enum Form {
    /// Hours (24 h) the owner allows, the owner's first; the owner's minute.
    Clock { hours: Vec<u32>, minute: u32 },
    Day(u32),
    Num(u64),
    Party { total: u64, adults: u64 },
    Text(String),
}

fn local_of(norm: &Value) -> Option<&str> {
    norm.as_str().or_else(|| norm.get("local").and_then(Value::as_str))
}

fn hm_of(local: &str) -> Option<(u32, u32)> {
    let t = local.split('T').nth(1).unwrap_or(local);
    let (h, m) = t.split_once(':')?;
    let h: u32 = h.trim().parse().ok()?;
    let m: u32 = m.get(..2).unwrap_or(m).parse().ok()?;
    (h < 24 && m < 60).then_some((h, m))
}

/// Year, month and day of `YYYY-MM-DD...`.
fn ymd_of(local: &str) -> Option<(u64, u64, u64)> {
    let d = local.get(..10)?;
    let mut p = d.split('-');
    let y = p.next()?.parse().ok()?;
    let m = p.next()?.parse().ok()?;
    let day = p.next()?.parse().ok()?;
    Some((y, m, day))
}

fn ambiguous(v: &Val) -> bool {
    v.norm.get("ambiguous").and_then(Value::as_bool).unwrap_or(false)
        || ["from", "to", "in", "out"].iter().any(|k| v.norm.get(k).and_then(|x| x.get("ambiguous")).and_then(Value::as_bool).unwrap_or(false))
}

/// Hours of a `time_range` norm.
fn range_hours(norm: &Value) -> Option<(u32, u32, u32)> {
    let (h1, m1) = hm_of(local_of(norm.get("from")?)?)?;
    let (h2, _) = hm_of(local_of(norm.get("to")?)?)?;
    Some((h1, h2.max(h1), m1))
}

fn form_of(item: &ItemState) -> Option<Form> {
    let owner = item.owner.as_ref()?;
    let norm = &owner.norm;
    if norm.is_null() {
        return None;
    }
    let mut form = match item.ty {
        ValueType::Datetime | ValueType::Time => {
            let (h, m) = hm_of(local_of(norm)?)?;
            Form::Clock { hours: vec![h], minute: m }
        }
        ValueType::TimeRange => {
            let (h1, h2, m) = range_hours(norm)?;
            Form::Clock { hours: (h1..=h2).collect(), minute: m }
        }
        ValueType::Date => Form::Day(ymd_of(local_of(norm)?)?.2 as u32),
        ValueType::CheckinOut => Form::Day(ymd_of(local_of(norm.get("in")?)?)?.2 as u32),
        ValueType::Count => Form::Num(norm.as_u64()?),
        ValueType::Money => Form::Num(norm.get("amount")?.as_str()?.split('.').next()?.parse().ok()?),
        ValueType::Party => {
            let a = norm.get("adults").and_then(Value::as_u64).unwrap_or(0);
            let k = norm.get("children").and_then(Value::as_u64).unwrap_or(0);
            if a + k == 0 {
                return None;
            }
            Form::Party { total: a + k, adults: a }
        }
        ValueType::Bool => return None,
        _ => {
            let t = norm.get("text").and_then(Value::as_str).or_else(|| norm.as_str()).map(fold)?;
            if t.chars().count() < 2 {
                return None;
            }
            Form::Text(t)
        }
    };
    if let (Form::Clock { hours, .. }, Some(r)) = (&mut form, item.range.as_ref()) {
        if let Some((h1, h2, _)) = range_hours(&r.norm) {
            let more: Vec<u32> = (h1..=h2).filter(|h| !hours.contains(h)).collect();
            hours.extend(more);
        }
    }
    Some(form)
}

/// Whether `form` is said in a line with numbers `nums`. For a clock, the hour said.
fn said(form: &Form, nums: &[u64], low: &str, folded: &str) -> Option<Option<u32>> {
    match form {
        Form::Clock { hours, minute } => {
            let half = half_said(low);
            let minute_ok = match minute {
                0 => !half,
                30 => nums.contains(&30) || half,
                m => nums.contains(&u64::from(*m)),
            };
            if !minute_ok {
                return None;
            }
            hours.iter().find(|h| nums.iter().any(|n| same_hours(*n).contains(&u64::from(**h)) && (*n <= 12 || *n == u64::from(**h)))).map(|h| Some(*h))
        }
        Form::Day(d) => nums.contains(&u64::from(*d)).then_some(None),
        Form::Num(n) => nums.contains(n).then_some(None),
        Form::Party { total, adults } => (nums.contains(total) || (*adults > 0 && nums.contains(adults))).then_some(None),
        Form::Text(t) => folded.contains(t.as_str()).then_some(None),
    }
}

/// An AI line, or their own words, naming one owner value of every accept group.
struct Proposal {
    /// Items named, and the hour said for a clock.
    hits: Vec<(String, Option<u32>)>,
    /// Its own numbers, a clock hour both ways (7 and 19).
    said: Vec<u64>,
    /// Numbers they may say back without disagreeing.
    allowed: Vec<u64>,
    /// It also named a number the owner did not give.
    out_of_range: bool,
}

struct Walk {
    lang: Lang,
    tabled: bool,
    groups: Vec<Vec<(String, Form)>>,
    /// Numbers of the owner's values: hours, minutes, dates, counts.
    explained: Vec<u64>,
    /// The same without the hours, which a proposal must say itself.
    other: Vec<u64>,
    commit: Option<String>,
    /// Their words that `they_agreed` reports point at.
    agreed: Vec<String>,
}

impl Walk {
    fn new(c: &Checklist, lang: Lang) -> Self {
        let mut explained = Vec::new();
        let mut other = vec![0];
        for item in &c.items {
            let Some(owner) = item.owner.as_ref() else { continue };
            let clock = matches!(item.ty, ValueType::Datetime | ValueType::Time | ValueType::TimeRange);
            let mut said = numbers(&norm_text(&owner.text), lang);
            if let Some(r) = item.range.as_ref() {
                said.extend(numbers(&norm_text(&r.text), lang));
            }
            if clock {
                explained.extend(said.iter().flat_map(|n| same_hours(*n)));
            } else {
                other.extend(said);
            }
            if let Some(local) = local_of(&owner.norm).or_else(|| owner.norm.get("from").and_then(local_of)) {
                if let Some((y, m, d)) = ymd_of(local) {
                    other.extend([y, m, d]);
                }
            }
            match form_of(item) {
                Some(Form::Clock { hours, minute }) => {
                    explained.extend(hours.iter().flat_map(|h| same_hours(u64::from(*h))));
                    other.push(u64::from(minute));
                }
                Some(Form::Day(d)) => other.push(u64::from(d)),
                Some(Form::Num(n)) => other.push(n),
                Some(Form::Party { total, adults }) => other.extend([total, adults, total - adults]),
                _ => {}
            }
        }
        explained.extend(other.iter().copied());
        let groups = c
            .done
            .accept
            .iter()
            .map(|g| g.iter().filter_map(|id| c.item(id).and_then(|i| form_of(i).map(|f| (id.clone(), f)))).collect())
            .collect();
        let agreed = c
            .notes
            .iter()
            .filter(|n| n.attempt == c.attempt && n.event == "they_agreed" && !n.their_words.trim().is_empty())
            .map(|n| n.their_words.clone())
            .collect();
        Self {
            lang,
            tabled: has_lang(&ACCEPT_PHRASES, lang) && has_lang(&QUESTION_ENDINGS, lang),
            groups,
            explained,
            other,
            commit: c.commit_item().map(str::to_string),
            agreed,
        }
    }

    fn proposal(&self, text: &str) -> Option<Proposal> {
        if self.groups.is_empty() {
            return None;
        }
        let low = norm_text(text);
        let nums = numbers(&low, self.lang);
        let folded = fold(text);
        let mut hits = Vec::new();
        for group in &self.groups {
            let (id, hour) = group.iter().find_map(|(id, f)| said(f, &nums, &low, &folded).map(|h| (id.clone(), h)))?;
            hits.push((id, hour));
        }
        let out_of_range = nums.iter().any(|n| !self.explained.contains(n));
        let said: Vec<u64> = nums.iter().flat_map(|n| same_hours(*n)).collect();
        let mut allowed = said.clone();
        allowed.extend(self.other.iter().copied());
        Some(Proposal { hits, said, allowed, out_of_range })
    }

    fn run(&self, c: &mut Checklist, evs: &[Ev]) {
        let mut pending: Option<Proposal> = None;
        let mut standing: Option<Proposal> = None;
        for ev in evs {
            match ev {
                Ev::Ai(_, text) => {
                    if let Some(p) = self.proposal(text) {
                        pending = Some(p);
                    } else if !ai_filler(text) {
                        pending = None;
                    }
                }
                Ev::Them(seq, text) => self.their_turn(c, *seq, text, &mut pending, &mut standing),
            }
        }
    }

    fn their_turn(&self, c: &mut Checklist, seq: u64, text: &str, pending: &mut Option<Proposal>, standing: &mut Option<Proposal>) {
        let k = cues(text, self.lang);
        if k.filler {
            return;
        }
        if let Some(p) = standing.as_ref() {
            let names = k.nums.iter().any(|n| p.said.contains(n));
            let differs = k.nums.iter().any(|n| !p.allowed.contains(n));
            if (k.neg || k.full) && (names || (k.nums.is_empty() && k.full)) {
                self.set(c, p, if k.full { State::Declined } else { State::Heard }, seq, text);
                *standing = None;
            } else if k.correction && differs {
                self.set(c, p, State::Heard, seq, text);
                self.alt(c, seq, text);
                *standing = None;
            }
        }
        if k.hold || k.waitlist {
            if k.waitlist {
                hear(c, "waitlist", State::Heard, text, seq);
            }
            return;
        }
        if let Some(p) = pending.take() {
            let differs = k.nums.iter().any(|n| !p.allowed.contains(n));
            if k.full || k.neg {
                // A yes with a "but not ..." in it is no answer either way.
                let to = if k.full || !k.accept { State::Declined } else { State::Heard };
                self.set(c, &p, to, seq, text);
                if differs {
                    self.alt(c, seq, text);
                }
                *standing = None;
                return;
            }
            if differs {
                self.set(c, &p, State::Heard, seq, text);
                self.alt(c, seq, text);
                return;
            }
            if self.tabled && k.accept {
                self.accept(c, p, seq, text, standing, true);
                return;
            }
        }
        // They said the whole proposal themselves, with their yes.
        let noted = !self.tabled && self.agreed.iter().any(|q| said_in(q, text));
        let yes = if self.tabled { k.accept } else { noted && !k.question };
        if yes && !k.neg && !k.full {
            if let Some(p) = self.proposal(text) {
                self.accept(c, p, seq, text, standing, false);
            }
        }
    }

    fn accept(&self, c: &mut Checklist, p: Proposal, seq: u64, text: &str, standing: &mut Option<Proposal>, by_ai: bool) {
        if p.out_of_range {
            self.set(c, &p, State::Heard, seq, text);
            if by_ai {
                let item = p.hits.first().map(|h| h.0.as_str()).unwrap_or("");
                c.warn(AI_OUT_OF_RANGE, item);
            }
            self.alt(c, seq, text);
            return;
        }
        let unsure = p.hits.iter().any(|(id, _)| c.item(id).and_then(|i| i.owner.as_ref()).is_some_and(ambiguous));
        if unsure {
            self.set(c, &p, State::Heard, seq, text);
            return;
        }
        let proof = Proof(());
        for (id, hour) in &p.hits {
            let Some(item) = c.item_mut(id) else { continue };
            if item.role != Role::Request {
                continue;
            }
            let theirs = theirs_of(item, *hour, &p);
            if item.confirm(&proof) {
                item.hear(theirs, text, seq);
            }
        }
        if let Some(id) = &self.commit {
            if let Some(item) = c.item_mut(id) {
                if item.confirm(&proof) {
                    item.hear(Val { text: crate::errands::take_graphemes(text.trim(), super::state::QUOTE_MAX), norm: Value::Bool(true) }, text, seq);
                }
            }
        }
        *standing = Some(p);
    }

    /// The commitment and the requests named go to `to`, with their words and no value.
    fn set(&self, c: &mut Checklist, p: &Proposal, to: State, seq: u64, text: &str) {
        for (id, _) in &p.hits {
            if c.item(id).is_some_and(|i| i.role == Role::Request) {
                hear(c, id, to, text, seq);
            }
        }
        if let Some(id) = &self.commit {
            hear(c, id, to, text, seq);
        }
    }

    fn alt(&self, c: &mut Checklist, seq: u64, text: &str) {
        hear(c, "alt_offer", State::Heard, text, seq);
    }
}

/// Moves `id` to `to` and keeps their words, with no value to confirm from.
fn hear(c: &mut Checklist, id: &str, to: State, text: &str, seq: u64) {
    if let Some(item) = c.item_mut(id) {
        if item.go(to) {
            item.hear(Val { text: crate::errands::take_graphemes(text.trim(), super::state::QUOTE_MAX), norm: Value::Null }, text, seq);
        }
    }
}

/// Their value for a request they took: the owner's, or the hour of the
/// owner's range the proposal said.
fn theirs_of(item: &ItemState, hour: Option<u32>, p: &Proposal) -> Val {
    let owner = item.owner.clone().unwrap_or(Val { text: String::new(), norm: Value::Null });
    let Some(h) = hour else { return owner };
    let Some((oh, om)) = local_of(&owner.norm).and_then(hm_of) else { return owner };
    if h == oh {
        return owner;
    }
    let m = if p.allowed.contains(&30) && om != 0 { om } else { 0 };
    let hhmm = format!("{h:02}:{m:02}");
    let norm = match &owner.norm {
        Value::String(s) if s.contains('T') => Value::String(format!("{}T{hhmm}", &s[..s.find('T').unwrap_or(0)])),
        Value::Object(o) => {
            let mut o = o.clone();
            if let Some(local) = o.get("local").and_then(Value::as_str).map(str::to_string) {
                let day = local.split('T').next().unwrap_or("").to_string();
                o.insert("local".into(), Value::String(format!("{day}T{hhmm}")));
            }
            Value::Object(o)
        }
        _ => Value::String(hhmm.clone()),
    };
    Val { text: hhmm, norm }
}

// ---------------------------------------------------------------- the model's reports

fn apply_notes(c: &mut Checklist, evs: &[Ev], lang: Lang) {
    let theirs: Vec<(u64, &str)> = evs
        .iter()
        .filter_map(|e| match e {
            Ev::Them(seq, t) => Some((*seq, t.as_str())),
            Ev::Ai(..) => None,
        })
        .collect();
    let ai: Vec<&str> = evs
        .iter()
        .filter_map(|e| match e {
            Ev::Ai(_, t) => Some(t.as_str()),
            Ev::Them(..) => None,
        })
        .collect();
    let notes: Vec<Note> = c.notes.iter().filter(|n| n.attempt == c.attempt).cloned().collect();
    let commit = c.commit_item().map(str::to_string);
    for n in &notes {
        apply_note(c, n, &theirs, &ai, commit.as_deref(), lang);
    }
}

fn apply_note(c: &mut Checklist, n: &Note, theirs: &[(u64, &str)], ai: &[&str], commit: Option<&str>, lang: Lang) {
    let Some(item) = c.item(&n.item) else { return };
    let (role, state, ty) = (item.role, item.state, item.ty);
    if n.event == "i_gave" {
        if role == Role::Give && state == State::Given && gave_owner_value(item, n, ai) {
            if let Some(i) = c.item_mut(&n.item) {
                i.go(State::Told);
            }
        }
        return;
    }
    if !matches!(n.event.as_str(), "they_agreed" | "they_declined" | "they_said" | "they_offered") {
        return;
    }
    let words = n.their_words.trim();
    if words.is_empty() || cues(words, lang).question {
        return;
    }
    // Their words must be theirs, said in this attempt.
    let Some(&(seq, _)) = theirs.iter().find(|(_, t)| said_in(words, t)) else { return };
    let shown = if n.value.is_empty() { words } else { n.value.as_str() };
    if state != State::Open {
        return;
    }
    match role {
        Role::Get | Role::Decide => {
            let norm = if Some(n.item.as_str()) == commit || n.norm.is_empty() { Value::Null } else { Value::String(n.norm.clone()) };
            if let Some(i) = c.item_mut(&n.item) {
                if i.go(State::Heard) {
                    i.hear(Val { text: crate::errands::take_graphemes(shown, super::state::QUOTE_MAX), norm }, words, seq);
                }
            }
        }
        Role::Request => {
            let fits = within_owner(item, &n.norm, lang);
            let agrees = numbers_agree(ty, &n.norm, words, lang);
            let norm = if agrees && !n.norm.is_empty() { Value::String(n.norm.clone()) } else { Value::Null };
            if let Some(i) = c.item_mut(&n.item) {
                if i.go(State::Heard) {
                    i.hear(Val { text: crate::errands::take_graphemes(shown, super::state::QUOTE_MAX), norm }, words, seq);
                }
            }
            if fits == Some(false) {
                hear(c, "alt_offer", State::Heard, words, seq);
            }
        }
        Role::Give => {}
    }
}

/// The AI said the owner's value, and the report names that value.
fn gave_owner_value(item: &ItemState, n: &Note, ai: &[&str]) -> bool {
    let Some(owner) = item.owner.as_ref() else { return false };
    let reported: Vec<String> = [n.norm.as_str(), n.value.as_str()].iter().map(|s| fold(s)).filter(|s| !s.is_empty()).collect();
    let mut known: Vec<String> = vec![fold(&owner.text)];
    if let Some(s) = owner.norm.as_str().or_else(|| owner.norm.get("text").and_then(Value::as_str)) {
        known.push(fold(s));
    }
    known.retain(|s| !s.is_empty());
    if item.ty == ValueType::Phone {
        let tail = |s: &str| {
            let d: String = s.chars().filter(char::is_ascii_digit).collect();
            d[d.len().saturating_sub(8)..].to_string()
        };
        let Some(own) = known.iter().map(|k| tail(k.as_str())).find(|t| t.len() >= 6) else { return false };
        return reported.iter().any(|r| tail(r) == own) && ai.iter().any(|a| tail(&fold(a)).len() >= 6 && fold(a).contains(&own));
    }
    reported.iter().any(|r| known.contains(r)) && ai.iter().any(|a| known.iter().any(|k| fold(a).contains(k.as_str())))
}

/// Whether a reported value is the owner's or inside the owner's range.
/// None when it cannot be told.
fn within_owner(item: &ItemState, norm: &str, lang: Lang) -> Option<bool> {
    let norm = norm.trim();
    let owner = item.owner.as_ref()?;
    if norm.is_empty() {
        return None;
    }
    match item.ty {
        ValueType::Datetime | ValueType::Time | ValueType::TimeRange => {
            let (h, m) = hm_of(norm)?;
            let at = h * 60 + m;
            let date = if norm.contains('T') { norm.get(..10) } else { None };
            let same_day = |local: &str| match date {
                Some(d) if local.contains('T') => local.get(..10) == Some(d),
                _ => true,
            };
            let mut ok = false;
            if let Some(local) = local_of(&owner.norm) {
                ok |= hm_of(local).is_some_and(|(oh, om)| oh * 60 + om == at) && same_day(local);
            }
            for r in [Some(&owner.norm), item.range.as_ref().map(|r| &r.norm)].into_iter().flatten() {
                let (Some(from), Some(to)) = (r.get("from").and_then(local_of), r.get("to").and_then(local_of)) else { continue };
                if let (Some((fh, fm)), Some((th, tm))) = (hm_of(from), hm_of(to)) {
                    ok |= (fh * 60 + fm..=th * 60 + tm).contains(&at) && same_day(from);
                }
            }
            Some(ok)
        }
        ValueType::Party | ValueType::Count => {
            let n = numbers(&norm_text(norm), lang).first().copied()?;
            let want = match form_of(item)? {
                Form::Party { total, .. } => total,
                Form::Num(v) => v,
                _ => return None,
            };
            Some(n == want)
        }
        ValueType::Money => {
            let n = numbers(&norm_text(norm), lang).first().copied()?;
            Some(matches!(form_of(item)?, Form::Num(v) if v == n))
        }
        _ => {
            let want = match form_of(item)? {
                Form::Text(t) => t,
                _ => return None,
            };
            Some(fold(norm) == want)
        }
    }
}

/// The numbers in their words do not say another value than the report.
fn numbers_agree(ty: ValueType, norm: &str, words: &str, lang: Lang) -> bool {
    let said = numbers(&norm_text(words), lang);
    if said.is_empty() {
        return true;
    }
    match ty {
        ValueType::Datetime | ValueType::Time | ValueType::TimeRange => {
            hm_of(norm.trim()).is_some_and(|(h, _)| said.iter().any(|n| same_hours(*n).contains(&u64::from(h))))
        }
        _ => {
            let reported = numbers(&norm_text(norm), lang);
            !reported.is_empty() && reported.iter().all(|r| said.contains(r))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errands::checklist::{spec, DoneRule, Need, Share, SpecId};
    use serde_json::json;

    fn zh() -> Lang {
        Lang::ZhTw
    }

    fn ext(code: &str) -> Lang {
        Lang::parse_any(code).unwrap_or_else(|| panic!("{code}"))
    }

    fn val(text: &str, norm: Value) -> Val {
        Val { text: text.into(), norm }
    }

    /// restaurant.book, the owner wants 16 Dec 19:00 for two.
    fn book() -> Checklist {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
        c.item_mut("time").unwrap().set_owner(val("19:00", json!({"local": "2026-12-16T19:00", "tz": "Asia/Taipei"})), "task");
        c.item_mut("party").unwrap().set_owner(val("2", json!({"adults": 2})), "task");
        c
    }

    fn item(id: &str, role: Role, ty: ValueType) -> ItemState {
        ItemState { id: id.into(), role, need: Need::Required, share: Share::Normal, ty, ..ItemState::default() }
    }

    fn checklist(items: Vec<ItemState>, accept: &[&[&str]]) -> Checklist {
        Checklist {
            attempt: 1,
            done: DoneRule {
                accept: accept.iter().map(|g| g.iter().map(|s| s.to_string()).collect()).collect(),
                heard: Vec::new(),
                or_heard: Vec::new(),
                calendar: false,
            },
            items,
            ..Checklist::default()
        }
    }

    fn ai(text: &str) -> Line<'_> {
        Line { seq: 0, who: Side::Ai, text }
    }

    fn them(text: &str) -> Line<'_> {
        Line { seq: 0, who: Side::Them, text }
    }

    fn numbered<'a>(lines: &[Line<'a>]) -> Vec<Line<'a>> {
        lines.iter().enumerate().map(|(i, l)| Line { seq: i as u64 + 1, ..*l }).collect()
    }

    fn run(c: &mut Checklist, lines: &[Line<'_>], lang: Lang) {
        replay_lines(c, &numbered(lines), lang);
    }

    fn st(c: &Checklist, id: &str) -> State {
        c.item(id).unwrap_or_else(|| panic!("{id}")).state
    }

    fn agreed(proposal: &str, reply: &str, lang: Lang) -> Checklist {
        let mut c = book();
        run(&mut c, &[ai(proposal), them(reply)], lang);
        c
    }

    #[test]
    fn checklist_evidence_accept_rules() {
        // The AI said the plan, they said yes and asked the next thing.
        let c = agreed("明天晚上七點兩位，麻煩幫我訂位", "好，沒問題，請問貴姓？", zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        assert_eq!(st(&c, "time"), State::Confirmed);
        assert_eq!(st(&c, "party"), State::Confirmed);
        let time = c.item("time").unwrap();
        assert_eq!(time.theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00");
        assert_eq!(time.quote, "好，沒問題，請問貴姓？");
        assert_eq!(time.quote_seq, 2);
        // Not punctuated: the same.
        assert_eq!(st(&agreed("明天晚上七點兩位", "好沒問題請問貴姓", zh()), "accepted"), State::Confirmed);

        // Their question with the yes word in it, a no, a waitlist, a hold-on.
        let c = agreed("明天晚上七點兩位", "三位七點可以嗎", zh());
        assert_ne!(st(&c, "accepted"), State::Confirmed);
        assert_eq!(st(&c, "alt_offer"), State::Heard);
        let c = agreed("明天晚上七點兩位", "七點三位不行", zh());
        assert_eq!(st(&c, "accepted"), State::Declined);
        assert_eq!(st(&c, "time"), State::Declined);
        let c = agreed("明天晚上七點兩位", "先候位喔，有位子再打給您", zh());
        assert_eq!(st(&c, "accepted"), State::Open);
        assert_eq!(st(&c, "waitlist"), State::Heard);
        assert_eq!(st(&agreed("明天晚上七點兩位", "我看一下，好", zh()), "accepted"), State::Open);
        // Hold-on sets the turn aside: their next turn answers the plan.
        let mut c = book();
        run(&mut c, &[ai("明天晚上七點兩位"), them("請稍等"), ai("好"), them("可以喔，請問貴姓")], zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        // Only an acknowledgement: heard, not a yes.
        assert_eq!(st(&agreed("明天晚上七點兩位", "好的", zh()), "accepted"), State::Open);
        assert_eq!(st(&agreed("明天晚上七點兩位", "好的，請問貴姓", zh()), "accepted"), State::Open);
        // "不可以" holds "可以"; "沒問題嗎" is a question.
        assert_ne!(st(&agreed("明天晚上七點兩位", "七點兩位不可以", zh()), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("明天晚上七點兩位", "七點兩位沒問題嗎", zh()), "accepted"), State::Confirmed);
        // A number the plan did not have.
        let c = agreed("明天晚上七點兩位", "七點不行，八點可以", zh());
        assert_ne!(st(&c, "accepted"), State::Confirmed);
        assert_eq!(st(&c, "alt_offer"), State::Heard);
        // A greeting with no plan before it is not a yes.
        let mut c = book();
        run(&mut c, &[them("喂，你好"), ai("你好"), them("可以，沒問題")], zh());
        assert_eq!(st(&c, "accepted"), State::Open);
        // They said the whole plan themselves with their yes.
        let mut c = book();
        run(&mut c, &[ai("你好，我想訂位"), them("好，明天七點兩位幫您訂好了")], zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        // Something the AI said in between takes the plan back.
        let mut c = book();
        run(&mut c, &[ai("明天晚上七點兩位"), ai("另外請問有停車位嗎"), them("可以")], zh());
        assert_eq!(st(&c, "accepted"), State::Open);
    }

    #[test]
    fn checklist_evidence_a_later_no_takes_the_yes_back() {
        let mut c = book();
        let lines = [
            ai("明天晚上七點兩位"),
            them("好，沒問題，請問貴姓"),
            ai("王"),
            them("不好意思，剛剛說錯了，其實是八點才有位子"),
        ];
        run(&mut c, &lines, zh());
        assert_eq!(st(&c, "accepted"), State::Heard);
        assert_eq!(st(&c, "time"), State::Heard);
        assert_eq!(st(&c, "alt_offer"), State::Heard);
        let mut c = book();
        run(&mut c, &[ai("明天晚上七點兩位"), them("好，沒問題"), ai("謝謝您"), them("啊抱歉，七點其實已經客滿了")], zh());
        assert_eq!(st(&c, "accepted"), State::Declined);
        // The last word stands: yes again after the no.
        let mut c = book();
        let lines = [
            ai("Two people at 7 pm tonight, please."),
            them("You're all set."),
            ai("Thank you."),
            them("Sorry, I misspoke, I meant 8, not 7."),
            ai("Then 7 pm for two is not possible?"),
            them("Oh wait, 7 pm for two works, you're all set."),
        ];
        run(&mut c, &lines, Lang::En);
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        let mut back = c.clone();
        run(&mut back, &lines[..4], Lang::En);
        assert_eq!(st(&back, "accepted"), State::Heard);
        // An unrelated no after the yes changes nothing.
        let mut c = book();
        run(&mut c, &[ai("明天晚上七點兩位"), them("好，沒問題"), ai("需要訂金嗎"), them("不用不用，不能帶寵物就是了")], zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
    }

    #[test]
    fn checklist_evidence_echo_and_menu_are_not_theirs() {
        let plan = "明天晚上七點兩位，沒問題的話請幫我訂";
        let mut c = book();
        run(&mut c, &[ai(plan), them(plan)], zh());
        assert_eq!(st(&c, "accepted"), State::Open);
        let mut c = book();
        run(&mut c, &[ai(plan), them("七點兩位，沒問題的話請幫我訂")], zh());
        assert_eq!(st(&c, "accepted"), State::Open, "a long piece of the AI's line is an echo");
        let mut c = book();
        let lines = [ai(plan), Line { seq: 0, who: Side::Menu, text: "沒問題，訂位請按1，查詢請按2" }];
        run(&mut c, &lines, zh());
        assert_eq!(st(&c, "accepted"), State::Open);
    }

    #[test]
    fn checklist_evidence_questions_without_punctuation() {
        assert_ne!(st(&agreed("明天晚上七點兩位", "七點兩位可以嗎", zh()), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("Two people at 7 pm tonight please", "two at seven would that work", Lang::En), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("明日の19時に2名で予約をお願いします", "19時に2名様でよろしいでしょうか", Lang::Ja), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("내일 저녁 7시에 두 명 예약 부탁드립니다", "7시 두 분 가능할까요", Lang::Ko), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("ขอจองโต๊ะ 2 ที่ 19:00 น. ค่ะ", "2 ที่ 19:00 ได้ไหมคะ", ext("th")), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("Cho tôi đặt bàn 2 người lúc 19 giờ tối nay", "2 người lúc 19 giờ được không", ext("vi")), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("Saya mau pesan meja untuk 2 orang jam 19.00", "apakah bisa 2 orang jam 19", ext("id")), "accepted"), State::Confirmed);
        // A question about something else after the yes does not take it.
        assert_eq!(st(&agreed("Two people at 7 pm tonight, please.", "No problem. Could you spell your name?", Lang::En), "accepted"), State::Confirmed);
    }

    /// (language, AI's plan, a yes, a not-yes). 13 of 15 are not Chinese.
    const LANGS: &[(&str, &str, &str, &str)] = &[
        ("zh-TW", "明天晚上七點兩位", "好，沒問題，請問貴姓", "我看一下"),
        ("zh-CN", "明天晚上七点两位", "好的，七点两位已经订好了", "先等位吧，这个时间满了"),
        ("en", "A table for two at 7 pm tonight, please.", "Sure, no problem. May I have your name?", "Let me check, one moment."),
        ("ja", "明日の19時に2名で予約をお願いします", "かしこまりました。19時、2名様でご予約を承りました。", "かしこまりました"),
        ("ko", "내일 저녁 7시에 두 명 예약 부탁드립니다", "네, 7시 두 분 예약해 드렸습니다", "죄송합니다, 7시는 만석입니다"),
        ("es", "Una mesa para dos a las 7 de la tarde, por favor", "Por supuesto, queda confirmada. ¿A qué nombre?", "Un momento, lo miro"),
        ("fr", "Une table pour deux à 19 heures, s'il vous plaît", "Pas de problème, votre table est réservée.", "Nous sommes complets à 19 heures"),
        ("de", "Einen Tisch für zwei Personen um 19 Uhr, bitte", "Kein Problem, der Tisch ist reserviert.", "Moment mal, ich schaue nach"),
        ("pt", "Uma mesa para duas pessoas às 19 horas", "Com certeza, está reservado.", "Estamos lotados às 19 horas"),
        ("ru", "Столик на 2 человека на 19:00, пожалуйста", "Хорошо, забронировал на 19:00, 2 человека", "К сожалению, мест нет"),
        ("vi", "Cho tôi đặt bàn 2 người lúc 19 giờ tối nay", "Dạ được, em đặt cho anh rồi ạ", "Chờ một chút, để em kiểm tra"),
        ("id", "Saya mau pesan meja untuk 2 orang jam 19.00", "Bisa, sudah saya pesankan", "Sebentar, saya cek dulu"),
        ("th", "ขอจองโต๊ะ 2 ที่ 19:00 น. ค่ะ", "ได้ค่ะ จองให้แล้วนะคะ", "เต็มแล้วค่ะ ขอโทษนะคะ"),
        ("ar", "طاولة لـ ٢ أشخاص الساعة ٧ مساءً", "أكيد، تم الحجز", "للأسف، محجوز بالكامل"),
        ("hi", "आज शाम 7 बजे 2 लोगों के लिए टेबल बुक करना है", "जी, टेबल बुक हो गया है", "एक मिनट रुकिए"),
    ];

    #[test]
    fn checklist_evidence_accept_rules_in_many_languages() {
        for (code, plan, yes, not_yes) in LANGS {
            let lang = ext(code);
            let c = agreed(plan, yes, lang);
            assert_eq!(st(&c, "accepted"), State::Confirmed, "{code}: {yes}");
            assert_eq!(st(&c, "time"), State::Confirmed, "{code}: {yes}");
            assert_eq!(st(&c, "party"), State::Confirmed, "{code}: {yes}");
            let c = agreed(plan, not_yes, lang);
            assert_ne!(st(&c, "accepted"), State::Confirmed, "{code}: {not_yes}");
        }
        let not_chinese = LANGS.iter().filter(|l| !l.0.starts_with("zh")).count();
        assert!(not_chinese * 2 > LANGS.len());
    }

    #[test]
    fn checklist_evidence_replay_reads_the_transcript() {
        let mut c = book();
        let dialogue = "對方：您好，這裡是餐廳\n接聽：您好，想訂明天晚上七點兩位\n對方：好，沒問題，請問貴姓\n接聽：姓王\n摘要：不是對話";
        let changes = replay(&mut c, dialogue, zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        assert!(changes.iter().any(|ch| ch.item == "accepted" && ch.from == State::Open && ch.to == State::Confirmed));
        // Read again: nothing moves.
        assert!(replay(&mut c, dialogue, zh()).is_empty());
        // A later read that lost the words keeps what was there.
        assert!(replay(&mut c, "", zh()).is_empty());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        // The words of their last turn arriving late change the answer.
        let late = format!("{dialogue}\n對方：啊不好意思，七點已經客滿了");
        replay(&mut c, &late, zh());
        assert_eq!(st(&c, "accepted"), State::Declined);
    }

    #[test]
    fn checklist_evidence_info_and_commit_items() {
        // held: "in stock" is not "kept for you".
        let mut spec_item = item("spec", Role::Request, ValueType::Text);
        spec_item.set_owner(val("草莓蛋糕", json!("草莓蛋糕")), "task");
        let mut c = checklist(vec![spec_item.clone(), item("held", Role::Get, ValueType::Bool), item("stock", Role::Get, ValueType::Text)], &[&["spec"]]);
        run(&mut c, &[ai("請幫我留草莓蛋糕"), them("有貨喔")], zh());
        assert_eq!(st(&c, "held"), State::Open);
        let lines = [ai("請幫我留草莓蛋糕"), them("有貨喔"), ai("那請幫我留草莓蛋糕"), them("好，幫您留好了")];
        run(&mut c, &lines, zh());
        assert_eq!(st(&c, "held"), State::Confirmed);
        assert_eq!(st(&c, "spec"), State::Confirmed);
        // stock is information: heard is enough, from a report with their words.
        let n = note(&mut c, 1, &json!({"item": "stock", "event": "they_said", "value": "in stock", "their_words": "有貨喔"}), &numbered(&lines), zh());
        assert!(n.iter().any(|ch| ch.item == "stock" && ch.to == State::Heard));
        assert_eq!(c.item("stock").unwrap().quote, "有貨喔");
        let mut c = checklist(vec![spec_item, item("held", Role::Get, ValueType::Bool)], &[&["spec"]]);
        run(&mut c, &[ai("Please hold the 草莓蛋糕 for me"), them("Yes, we have it in stock.")], Lang::En);
        assert_eq!(st(&c, "held"), State::Open);
        run(&mut c, &[ai("Please hold the 草莓蛋糕 for me"), them("Sure, I'll hold it for you.")], Lang::En);
        assert_eq!(st(&c, "held"), State::Confirmed);

        // cancel_ok: the booking named, then their "cancelled".
        let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "cancel" }).expect("restaurant.cancel"));
        c.item_mut("reference_no").unwrap().set_owner(val("AB123", json!("AB123")), "task");
        assert_eq!(c.commit_item(), Some("cancel_ok"));
        run(&mut c, &[ai("我要取消訂位，訂位代號 AB123"), them("好的"), ai("謝謝")], zh());
        assert_eq!(st(&c, "cancel_ok"), State::Open);
        run(&mut c, &[ai("我要取消訂位，訂位代號 AB123"), them("好的，幫您取消了")], zh());
        assert_eq!(st(&c, "cancel_ok"), State::Confirmed);
        assert_eq!(st(&c, "reference_no"), State::Given);
        run(&mut c, &[ai("Ich möchte die Reservierung AB123 stornieren"), them("Alles klar, ist storniert.")], Lang::De);
        assert_eq!(st(&c, "cancel_ok"), State::Confirmed);

        // Answers and next steps: their own words, not a question.
        let mut c = checklist(
            vec![item("answer_1", Role::Get, ValueType::Text), item("next_step", Role::Get, ValueType::Text), item("hours", Role::Get, ValueType::Text)],
            &[],
        );
        let lines = numbered(&[ai("請問你們營業到幾點"), them("我們營業到晚上十點，您要訂位嗎？")]);
        let args = json!({"item": "answer_1", "event": "they_said", "value": "until 22:00", "their_words": "我們營業到晚上十點"});
        note(&mut c, 1, &args, &lines, zh());
        assert_eq!(st(&c, "answer_1"), State::Heard);
        assert_eq!(c.item("answer_1").unwrap().theirs.as_ref().unwrap().text, "until 22:00");
        note(&mut c, 1, &json!({"item": "next_step", "event": "they_said", "their_words": "您要訂位嗎"}), &lines, zh());
        assert_eq!(st(&c, "next_step"), State::Open, "their question is not an answer");
        note(&mut c, 1, &json!({"item": "hours", "event": "they_said", "their_words": "我們明天公休"}), &lines, zh());
        assert_eq!(st(&c, "hours"), State::Open, "words they did not say");
        let ru = numbered(&[ai("До скольки вы работаете?"), them("Мы работаем до 22:00.")]);
        note(&mut c, 1, &json!({"item": "hours", "event": "they_said", "value": "22:00", "their_words": "Мы работаем до 22:00"}), &ru, ext("ru"));
        assert_eq!(st(&c, "hours"), State::Heard);
    }

    #[test]
    fn checklist_only_the_program_confirms_a_made_up_quote() {
        let mut c = book();
        let lines = numbered(&[ai("明天晚上七點兩位"), them("請稍等")]);
        let fake = json!({"item": "accepted", "event": "they_agreed", "their_words": "好，沒問題，幫您訂好了"});
        note(&mut c, 1, &fake, &lines, zh());
        assert_eq!(st(&c, "accepted"), State::Open);
        let fake = json!({"item": "time", "event": "they_agreed", "norm": "2026-12-16T19:00", "their_words": "七點可以"});
        note(&mut c, 1, &fake, &lines, zh());
        assert_eq!(st(&c, "time"), State::Open);
        // A report from another attempt is dropped.
        let old = json!({"item": "accepted", "event": "they_agreed", "their_words": "請稍等"});
        assert!(note(&mut c, 2, &old, &lines, zh()).is_empty());
        assert_eq!(c.notes.len(), 2);
    }

    #[test]
    fn checklist_only_the_program_confirms_reports_stop_at_heard() {
        // Their words are real, but no plan was put to them: heard at most.
        let mut c = book();
        let lines = numbered(&[ai("你好，我想訂位"), them("可以喔，沒問題")]);
        for args in [
            json!({"item": "accepted", "event": "they_agreed", "their_words": "可以喔，沒問題"}),
            json!({"item": "time", "event": "they_agreed", "norm": "2026-12-16T19:00", "their_words": "可以喔"}),
        ] {
            note(&mut c, 1, &args, &lines, zh());
        }
        assert_eq!(st(&c, "accepted"), State::Heard);
        assert_eq!(st(&c, "time"), State::Heard);
        // Numbers that do not match the report: heard, with no value.
        let mut c = book();
        let lines = numbered(&[ai("你好，我想訂位"), them("八點可以喔")]);
        note(&mut c, 1, &json!({"item": "time", "event": "they_agreed", "norm": "2026-12-16T19:00", "their_words": "八點可以喔"}), &lines, zh());
        assert_eq!(st(&c, "time"), State::Heard);
        assert!(c.item("time").unwrap().theirs.as_ref().unwrap().norm.is_null());
        // Outside what the owner gave: heard, and an offer for the owner.
        let mut c = book();
        note(&mut c, 1, &json!({"item": "time", "event": "they_offered", "norm": "2026-12-16T20:00", "their_words": "八點可以喔"}), &lines, zh());
        assert_eq!(st(&c, "time"), State::Heard);
        assert_eq!(st(&c, "alt_offer"), State::Heard);
        // Inside the owner's range it is still only heard.
        let mut c = book();
        c.item_mut("time").unwrap().range =
            Some(val("19:00-20:00", json!({"from": {"local": "2026-12-16T19:00", "tz": null}, "to": {"local": "2026-12-16T20:00", "tz": null}})));
        note(&mut c, 1, &json!({"item": "time", "event": "they_offered", "norm": "2026-12-16T20:00", "their_words": "八點可以喔"}), &lines, zh());
        assert_eq!(st(&c, "time"), State::Heard);
        assert_eq!(st(&c, "alt_offer"), State::Open);
        // A report never overrides what the words decided.
        let mut c = book();
        let lines = numbered(&[ai("明天晚上七點兩位"), them("七點三位不行")]);
        note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "七點三位不行"}), &lines, zh());
        assert_eq!(st(&c, "accepted"), State::Declined);
    }

    #[test]
    fn checklist_only_the_program_confirms_inside_the_owners_range() {
        // The AI offered a time the owner did not give, and they took it.
        let mut c = book();
        run(&mut c, &[ai("明天晚上七點或八點兩位都可以"), them("好，八點兩位沒問題")], zh());
        assert_eq!(st(&c, "accepted"), State::Heard);
        assert_eq!(st(&c, "alt_offer"), State::Heard);
        assert!(c.warnings.iter().any(|w| w.code == AI_OUT_OF_RANGE && w.item == "time"));
        // Read again: the warning is not doubled.
        run(&mut c, &[ai("明天晚上七點或八點兩位都可以"), them("好，八點兩位沒問題")], zh());
        assert_eq!(c.warnings.len(), 1);
        // Inside the owner's range it is a yes, at the hour that was said.
        let mut c = book();
        c.item_mut("time").unwrap().range =
            Some(val("19:00-20:00", json!({"from": {"local": "2026-12-16T19:00", "tz": null}, "to": {"local": "2026-12-16T20:00", "tz": null}})));
        run(&mut c, &[ai("明天晚上八點兩位"), them("好，沒問題")], zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T20:00");
        // An owner value that is not sure (a missing or repeated wall time): heard only.
        let mut c = book();
        c.item_mut("time").unwrap().owner = Some(val("19:00", json!({"local": "2026-12-16T19:00", "tz": null, "ambiguous": true})));
        run(&mut c, &[ai("明天晚上七點兩位"), them("好，沒問題")], zh());
        assert_eq!(st(&c, "accepted"), State::Heard);
        assert_eq!(st(&c, "time"), State::Heard);
        // An owner value that did not parse is never confirmed.
        let mut c = book();
        c.item_mut("time").unwrap().owner = Some(val("whenever", Value::Null));
        run(&mut c, &[ai("明天晚上七點兩位"), them("好，沒問題")], zh());
        assert_eq!(st(&c, "accepted"), State::Open);
    }

    #[test]
    fn checklist_only_the_program_confirms_without_word_lists() {
        // Italian has no yes or question list here: only their own full plan,
        // with a they_agreed report pointing at it.
        let it = ext("it");
        let lines = numbered(&[
            ai("Un tavolo per 2 alle 19, per favore"),
            them("Va bene"),
            ai("Quindi 2 persone alle 19?"),
            them("Sì, 2 persone alle 19, confermato"),
        ]);
        let mut c = book();
        replay_lines(&mut c, &lines, it);
        assert_eq!(st(&c, "accepted"), State::Open);
        note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "Va bene"}), &lines, it);
        assert_eq!(st(&c, "accepted"), State::Heard, "a yes without the plan in it");
        note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "2 persone alle 19, confermato"}), &lines, it);
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        assert_eq!(st(&c, "time"), State::Confirmed);
    }

    #[test]
    fn checklist_evidence_i_gave_needs_the_owners_value() {
        let mut c = book();
        c.item_mut("phone").unwrap().set_owner(val("0900-000-111", json!("+886900000111")), "task");
        c.item_mut("name").unwrap().set_owner(val("王", json!({"text": "王"})), "task");
        let lines = numbered(&[them("請問電話？"), ai("電話是 0900 000 111")]);
        note(&mut c, 1, &json!({"item": "phone", "event": "i_gave", "value": "0900 000 111", "norm": "+886900000111"}), &lines, zh());
        assert_eq!(st(&c, "phone"), State::Told);
        let lines = numbered(&[them("請問貴姓？"), ai("姓李")]);
        note(&mut c, 1, &json!({"item": "name", "event": "i_gave", "value": "李"}), &lines, zh());
        assert_eq!(st(&c, "name"), State::Given);
    }

    #[test]
    fn checklist_evidence_numbers_in_every_script() {
        let n = |s: &str, lang: Lang| numbers(&norm_text(s), lang);
        assert_eq!(n("七點兩位", zh()), [7, 2]);
        assert_eq!(n("十二點", zh()), [12]);
        assert_eq!(n("我看一下", zh()), Vec::<u64>::new());
        assert_eq!(n("一位", zh()), [1]);
        assert_eq!(n("１９：００", zh()), [19, 0]);
        assert_eq!(n("٧ مساءً لـ ٢", ext("ar")), [7, 2]);
        assert_eq!(n("७ बजे", ext("hi")), [7]);
        assert_eq!(n("๗ โมง", ext("th")), [7]);
        assert_eq!(n("네, 두 명", Lang::Ko), [2]);
        assert_eq!(n("two at seven", Lang::En), [2, 7]);
        assert_eq!(n("una mesa para dos", Lang::Es), [2]);
        assert_eq!(n("call 0900-000-111 at 7", Lang::En), [7]);
        assert_eq!(n("19.30 Uhr", Lang::De), [19, 30]);
    }
}
