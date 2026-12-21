// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The evidence rules (plan §5.3): what the other side said decides whether an
//! item is confirmed. The model's `note_item` reports take an item no further
//! than heard. Nothing in the call path calls this yet.
//!
//! The words of one attempt are read from the start every time
//! ([replay_lines]): during the call after each of their turns, and once more
//! at the end with every line kept during the call ([replay]). The last thing
//! they said decides.
//!
//! Their side is their lines between two AI lines. A line said while a keypad
//! menu or recording plays ([Side::Menu]), or one that repeats the AI's line
//! before it (an echo), is not theirs.
//!
//! A plan is an AI line naming something for every accept group. Each time it
//! names is one choice, read with the part of the day said with it: "早上七點"
//! is 07:00, "晚上七點" 19:00, a bare "七點" either. Its day, minutes and other
//! numbers are read too. A choice confirms only when they settle on that one
//! choice and it is inside what the owner gave; the value kept is the one they
//! settled on. A plan outside what the owner gave that they take is heard,
//! with an `ai_out_of_range` warning. A relative day ("後天") said on the call
//! is counted from the day the call went out (`call_at`), else from
//! `owner_frozen_at` (or the owner's own "明天"); with no today to count from
//! it is not settled.
//!
//! Their first real answer to a plan is a yes only with a yes of the call
//! language that commits to the errand's act (booking, cancelling, keeping an
//! item aside), not in a question, with no maybe, no if or but, no negation, no full
//! or waitlist or hold-on words and no number the plan did not have. A word
//! like "OK", "好的", "かしこまりました", "ได้ค่ะ" or "bisa" counts only when the
//! same turn goes on to the next step (their name, a number to call, "幫您留").
//! They may also say the whole plan themselves with that yes. A language
//! without a yes and a question list only has the second way, with a
//! `they_agreed` report on the commitment pointing at that line, and still
//! needs a commitment phrase of the language.
//!
//! An AI line that negates the plan, takes it back or gives it as an example
//! is no plan; one that only turns down a wish with it ("no smoking") still
//! is. People counted ("seven people", "table for seven", "兩位大人一位小孩")
//! are read apart from the time and the day: a count the owner's party does
//! not have is another value, two people is not two adults and a child, and
//! naming only the adults of a party with children confirms nothing. A time
//! that is not the booking's ("we close at 11", "ラストオーダーは21時") is
//! not read as one.
//!
//! Hold-on and waitlist words set the turn aside: their next turn answers.
//! A payment term ("pending a deposit", "a card to hold it") is a condition:
//! no yes, and the terms are kept on `deposit` for the owner. Terms the owner
//! agreed to, once the AI said it agrees to them, are no new condition; the
//! same terms with another amount, an amount not read or a new kind of term
//! are. "不用訂金" or a card to pay with there is no term. Walk-ins only,
//! first come first served or closed that day is no yes either. After a yes,
//! another time, day or count they say takes it back to heard, corrected or
//! not; so do a negation of a value or the booked day, a waitlist, new
//! payment terms, a restriction or "let me check" (their next turn answers
//! again). They are full or cancelled it: declined.
//!
//! Their words and values are kept without any value given only for this
//! errand ([Checklist::private_item]).

use std::sync::LazyLock;

use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};

use crate::core_pack::words::closing::EXTRA_NEGATIONS;
use crate::core_pack::words::errand_cues::{
    ACCEPT_ALONE_PHRASES, ACCEPT_CONTEXT_PHRASES, ACCEPT_PHRASES, CANCEL_DONE_PHRASES, CHECK_PHRASES, CONDITION_PHRASES, CONTEXT_TRAPS, CORRECTION_PHRASES,
    DAY_PART_AM, DAY_PART_PM, DEPOSIT_CONDITION_PHRASES, FULL_NEGATED_BEFORE, FULL_PHRASES, FULL_TAKEN_BACK, HEDGE_PHRASES, HOLD_DONE_PHRASES, HOLD_ON_PHRASES, HOUR_LEADS, HOUR_UNITS,
    NEGATION_PHRASES, NEXT_STEP_PHRASES, NON_OFFER_PHRASES, NOT_BOOKING_TIME_LEADS, NOT_BOOKING_TIME_TAILS, QUESTION_ENDINGS, QUESTION_OPENERS,
    RESTRICTION_PHRASES, WAITLIST_PHRASES, WITHDRAWAL_PHRASES,
};
use crate::core_pack::words::gemini_live::{ACK_CHARS, ACK_WORDS};
use crate::core_pack::words::lang_lock::NEGATION_WORDS;
use crate::core_pack::words::locale::{NEGATIONS, TH_NEGATIONS};
use crate::core_pack::words::preflight::KO_HOURS;
use crate::locale::Lang;

use super::parse::{self, Destination, Val};
use super::state::{amount_of, same_terms, Checklist, ItemState, Note, State, AI_OUT_OF_RANGE};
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

/// After the call: every line of the attempt as kept during the call, words
/// that arrived late included, each with who said it. A keypad menu's or a
/// recording's line stays [Side::Menu]. The saved dialogue text is not read
/// instead: its `對方：` lines do not say which of them a menu said.
pub fn replay(c: &mut Checklist, lines: &[Line<'_>], lang: Lang) -> Vec<Change> {
    replay_lines(c, lines, lang)
}

/// A `note_item` call. One of another attempt, or without an item and event,
/// changes nothing. The report is kept and the lines are read again with it.
/// A report on a detail given only for this errand (an ID number, a birth
/// date) is used once and kept without its words.
pub fn note(c: &mut Checklist, attempt: u32, args: &Value, lines: &[Line<'_>], lang: Lang) -> Vec<Change> {
    let s = |k: &str| crate::errands::take_graphemes(args.get(k).and_then(Value::as_str).unwrap_or("").trim(), NOTE_TEXT_MAX);
    let n = Note { attempt, item: s("item"), event: s("event"), value: s("value"), norm: s("norm"), their_words: s("their_words") };
    if n.item.is_empty() || n.event.is_empty() {
        return Vec::new();
    }
    let private = c.private_item(&n.item);
    if !c.keep_note(n.clone()) {
        return Vec::new();
    }
    reread(c, lines, lang, private.then_some(&n))
}

const NOTE_TEXT_MAX: usize = 200;

/// Read every line of the attempt again, then the model's reports. No lines
/// at all (a restart that lost them) changes nothing: heard stays heard.
pub fn replay_lines(c: &mut Checklist, lines: &[Line<'_>], lang: Lang) -> Vec<Change> {
    reread(c, lines, lang, None)
}

fn reread(c: &mut Checklist, lines: &[Line<'_>], lang: Lang, once: Option<&Note>) -> Vec<Change> {
    if lines.is_empty() {
        return Vec::new();
    }
    let before: Vec<State> = c.items.iter().map(|i| i.state).collect();
    let deposit = c.item("deposit").cloned();
    for i in &mut c.items {
        i.reset_evidence();
        i.clear_deposit_reply();
    }
    c.warnings.retain(|w| w.code != AI_OUT_OF_RANGE);
    let evs = events(lines);
    let walk = Walk::new(c, lang).with_paid(deposit.as_ref().and_then(ItemState::agreed_terms));
    walk.run(c, &evs);
    apply_notes(c, &evs, lang, once);
    // The owner's answer stands only for the payment terms it answered.
    if let (Some(was), Some(now)) = (deposit.as_ref(), c.item_mut("deposit")) {
        now.keep_asked_terms();
        now.restore_deposit_reply(was);
    }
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
                        // Two finished lines are two clauses: "Okay" then "May I have your name?".
                        text.push('\n');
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
pub(super) fn norm_text(s: &str) -> String {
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
pub(super) fn fold(s: &str) -> String {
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
    // Most words of a list are not in a line: a look for their first letter is cheaper.
    if !low.contains(first) {
        return Vec::new();
    }
    low.match_indices(w)
        .filter(|(i, _)| {
            let before = low[..*i].chars().next_back();
            let after = low[i + w.len()..].chars().next();
            !(latin(first) && before.is_some_and(latin)) && !(latin(last) && after.is_some_and(latin))
        })
        .map(|(i, _)| (i, i + w.len()))
        .collect()
}

/// `w` opens `t` as a word of its own.
fn opens_with(t: &str, w: &str) -> bool {
    spans(t, w).first().is_some_and(|&(s, _)| s == 0)
}

type Table = [(&'static str, &'static [&'static str])];

fn spans_of(low: &str, words: impl Iterator<Item = &'static str>) -> Vec<(usize, usize)> {
    words.flat_map(|w| spans(low, &lower(w))).collect()
}

/// `w` in lower case; no copy when it already is (most words of the lists).
fn lower(w: &str) -> std::borrow::Cow<'_, str> {
    let same = w.chars().all(|c| {
        let mut l = c.to_lowercase();
        l.next() == Some(c) && l.next().is_none()
    });
    if same { std::borrow::Cow::Borrowed(w) } else { std::borrow::Cow::Owned(w.to_lowercase()) }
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

/// The call language's list and the English one: English words turn up in
/// calls of every language.
fn of_lang_en(table: &Table, lang: Lang) -> impl Iterator<Item = &'static str> + '_ {
    let other = lang.code() != "en";
    of_lang(table, lang).chain(table.iter().filter(move |(c, _)| other && *c == "en").flat_map(|&(_, words)| words.iter().copied()))
}

fn has_lang(table: &Table, lang: Lang) -> bool {
    of_lang(table, lang).next().is_some()
}

fn hits(low: &str, table: &Table) -> bool {
    !spans_of(low, every(table)).is_empty()
}

/// Their words say they are full ("客滿", "fully booked"), in any language of the list ([full_in]).
pub(super) fn says_full(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    let low = norm_text(text);
    full_in(&low, &clauses(&low))
}

/// A part of `low` ([clauses]) says they are full ([FULL_PHRASES]) and does
/// not take it back: no negating word right before the phrase, or before a
/// longer one holding it ("not fully booked", "no está completo", "non siamo
/// al completo", "沒有客滿"), nothing after it in the part that turns it
/// ([FULL_TAKEN_BACK]: "만석은 아니라서", "꽉 찼었는데"), and no yes of
/// theirs in the part ("창가 자리가 없어서 안쪽 자리로 예약해 드렸습니다").
fn full_in(low: &str, parts: &[Clause]) -> bool {
    let yes = spans_of(low, every(&ACCEPT_PHRASES));
    let negs = negator_spans(low);
    let full = spans_of(low, every(&FULL_PHRASES));
    let part_of = |s: usize| parts.iter().find(|q| q.s <= s && s < q.e);
    let negated = |(s, _): (usize, usize)| {
        let Some(q) = part_of(s) else { return false };
        let before = low[q.s..s].trim_end();
        negs.iter().any(|&(a, b)| q.s <= a && b <= s && low[b..s].trim().is_empty()) || every(&FULL_NEGATED_BEFORE).any(|w| before.ends_with(&*lower(w)))
    };
    full.iter().any(|&(s, e)| {
        let Some(q) = part_of(s) else { return true };
        let taken_back = full.iter().any(|&(a, b)| a < e && s < b && negated((a, b)));
        let after = &low[e.min(q.e)..q.e];
        let turned = every(&FULL_TAKEN_BACK).any(|w| after.contains(&*lower(w)));
        let yes_here = yes.iter().any(|&(a, _)| q.s <= a && a < q.e);
        !taken_back && !turned && !yes_here
    })
}

fn inside(span: (usize, usize), of: &[(usize, usize)]) -> bool {
    of.iter().any(|&(a, b)| a <= span.0 && span.1 <= b)
}

/// Only acknowledgements: "嗯", "好的", "ok", "mhm".
fn ack_only(text: &str) -> bool {
    let low = norm_text(text);
    let ack_chars: &str = &ACK_CHARS;
    low.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .all(|t| t.chars().all(|c| ack_chars.contains(c)) || ACK_WORDS.contains(&t))
}

/// An AI line that does not take a plan back: three letters or fewer, or
/// acknowledgements only.
fn ai_filler(text: &str) -> bool {
    fold(text).chars().count() <= 3 || ack_only(text)
}

// ---------------------------------------------------------------- lines read before

/// What a line was read as, kept by a hash of its words and of what it was
/// read with (never the words): the attempt's lines are read again after
/// every turn, and a line reads the same each time.
type Memo<T> = std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<u64, T>>>;

/// Lines kept per kind of reading, at most; then they are read anew.
const MEMO_MAX: usize = 8192;

static CUES: Memo<Cues> = std::sync::LazyLock::new(Default::default);
static SAID: Memo<Said> = std::sync::LazyLock::new(Default::default);
static QUESTIONS: Memo<bool> = std::sync::LazyLock::new(Default::default);

fn memo_key(text: &str, with: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(text, &mut h);
    std::hash::Hash::hash(&with, &mut h);
    h.finish()
}

fn memo<T: Clone>(m: &Memo<T>, key: u64, read: impl FnOnce() -> T) -> T {
    if let Some(v) = m.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return v.clone();
    }
    let v = read();
    let mut kept = m.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= MEMO_MAX {
        kept.clear();
    }
    kept.insert(key, v.clone());
    v
}

/// [cues], read once per line, language and act.
fn cues_kept(text: &str, lang: Lang, act: Act) -> Cues {
    memo(&CUES, memo_key(text, (lang.code(), act as u8)), || cues(text, lang, act))
}

/// [is_question], read once per text.
fn is_question_kept(text: &str) -> bool {
    memo(&QUESTIONS, memo_key(text, ()), || is_question(text))
}

/// `quote` cut into its parts ("…"), each folded, for [said_in_folded].
fn quote_parts(quote: &str) -> Vec<String> {
    quote.split(['…', '⋯']).flat_map(|p| p.split("...")).map(fold).filter(|p| !p.is_empty()).collect()
}

/// [said_in] with the quote's parts and the text already folded.
fn said_in_folded(parts: &[String], folded: &str) -> bool {
    !parts.is_empty() && parts.iter().all(|p| folded.contains(p.as_str()))
}

// ---------------------------------------------------------------- numbers

const CJK_NUMERALS: &str = "零〇一二兩两三四五六七八九十百千萬万";
/// After a lone 一 that is a number ("一位", "一點"), not "一下" or "一定".
const CJK_UNITS: &str = "點点時时位人名個个号號日月分天番件";
const KO_COUNTERS: &str = "시명분개";

pub(super) static NEUTRAL: LazyLock<Destination> = LazyLock::new(|| {
    let owner = chrono::DateTime::from_timestamp(0, 0).unwrap_or_default().fixed_offset();
    Destination::from_clock(&crate::errands::CallClock { owner, theirs: None, day_unknown: true }, "", "")
});

/// A number word or numeral run read by the checklist parser.
fn word_value(word: &str, lang: Lang) -> Option<u64> {
    parse::parse_value(ValueType::Count, word, lang, &NEUTRAL).norm.as_u64()
}

/// A number said, where it stands in the normalized text (bytes).
#[derive(Debug, Clone, Copy)]
struct Num {
    v: u64,
    s: usize,
    e: usize,
    /// "halb acht": half past `v`, said as the hour after it.
    half: bool,
}

/// "halb acht" (German), "half acht" (Dutch): half past seven.
fn half_before(prev: &str, lang: Lang) -> bool {
    prev == "halb" || (prev == "half" && lang.code() == "nl")
}

/// The numbers said in `low` ([norm_text]): digits, CJK numerals, Korean
/// counted numbers ("두 명") and the parser's number words. A phone or
/// reference (a run of 5 digits, or 7 in groups) is not a number here, nor is
/// a "one" that is an article ("una mesa").
fn nums_at(low: &str, lang: Lang) -> Vec<Num> {
    let c: Vec<char> = low.chars().collect();
    let at: Vec<usize> = low.char_indices().map(|(i, _)| i).chain(std::iter::once(low.len())).collect();
    let mut out = Vec::new();
    let mut prev = String::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_ascii_digit() {
            let mut groups: Vec<(u64, usize, usize)> = Vec::new();
            let mut j = i;
            loop {
                let s = j;
                let mut v: u64 = 0;
                while j < c.len() && c[j].is_ascii_digit() {
                    v = v.saturating_mul(10).saturating_add(u64::from(c[j] as u32 - '0' as u32));
                    j += 1;
                }
                groups.push((v, s, j));
                if j + 1 < c.len() && matches!(c[j], '-' | ' ' | '.' | '(' | ')') && c[j + 1].is_ascii_digit() {
                    j += 1;
                } else {
                    break;
                }
            }
            let total: usize = groups.iter().map(|g| g.2 - g.1).sum();
            if !(groups.iter().any(|g| g.2 - g.1 >= 5) || (groups.len() >= 2 && total >= 7)) {
                let halb = half_before(&prev, lang);
                for (k, g) in groups.iter().enumerate() {
                    let half = halb && k == 0 && g.0 >= 1;
                    out.push(Num { v: if half { g.0 - 1 } else { g.0 }, s: at[g.1], e: at[g.2], half });
                }
            }
            prev.clear();
            i = j;
            continue;
        }
        if CJK_NUMERALS.contains(ch) {
            let s = i;
            while i < c.len() && CJK_NUMERALS.contains(c[i]) {
                i += 1;
            }
            let run: String = c[s..i].iter().collect();
            prev.clear();
            if run == "一" && !c.get(i).is_some_and(|u| CJK_UNITS.contains(*u)) {
                continue;
            }
            if let Some(v) = word_value(&run, lang) {
                out.push(Num { v, s: at[s], e: at[i], half: false });
            }
            continue;
        }
        if is_hangul(ch) && (i == 0 || !is_hangul(c[i - 1])) {
            if let Some((v, n)) = ko_counted(&c, i) {
                out.push(Num { v, s: at[i], e: at[i + n], half: false });
                prev.clear();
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
                let half = half_before(&prev, lang) && v >= 1;
                out.push(Num { v: if half { v - 1 } else { v }, s: at[s], e: at[i], half });
            }
            prev = word;
            continue;
        }
        if !ch.is_whitespace() {
            prev.clear();
        }
        i += 1;
    }
    out
}

/// The numbers of [nums_at], a half hour as its 30 minutes too.
fn numbers(low: &str, lang: Lang) -> Vec<u64> {
    let mut out = Vec::new();
    for n in nums_at(low, lang) {
        out.push(n.v);
        if n.half {
            out.push(30);
        }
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

// ---------------------------------------------------------------- people counted

/// Who a counted number is: the whole party, its adults or its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Who {
    All,
    Adults,
    Children,
}

/// Words right after a number that count the whole party.
const PEOPLE_UNITS: &[&str] = &[
    "people", "persons", "person", "guests", "guest", "pax", "diners", "位", "人", "名", "명", "분", "사람", "personas", "persona", "comensales", "personnes",
    "personne", "couverts", "personen", "gäste", "pessoas", "pessoa", "persone", "человек", "человека", "гостей", "người", "orang", "คน", "ที่", "ท่าน",
    "أشخاص", "اشخاص", "شخص", "लोगों", "लोग", "व्यक्ति",
];
/// Words that count adults, after the number ("兩大", "two adults") or before it ("大人2名").
const ADULT_UNITS: &[&str] = &[
    "adults", "adult", "大人", "成人", "大", "어른", "성인", "adultos", "adulto", "adultes", "adulte", "erwachsene", "erwachsener", "adulti", "взрослых",
    "взрослые", "взрослый", "người lớn", "dewasa", "ผู้ใหญ่", "بالغين", "वयस्क",
];
/// Words that count children ("一小", "one child", "子供1名").
const CHILD_UNITS: &[&str] = &[
    "children", "child", "kids", "kid", "小孩", "兒童", "儿童", "小朋友", "孩子", "小", "子ども", "子供", "아이", "어린이", "niños", "niño", "niñas", "niña",
    "enfants", "enfant", "kinder", "kind", "crianças", "criança", "bambini", "bambino", "детей", "ребёнок", "ребенок", "trẻ em", "anak", "เด็ก", "أطفال",
    "طفل", "बच्चे", "बच्चा", "बच्चों",
];
/// A one the number reader leaves out (an article, a lone "一"), counted
/// when adults, children or people follow it: "one child", "一小", "one
/// person". "a" and "an" count adults and children only ("a child").
const ONE_WORDS: &[&str] = &["one", "un", "une", "uno", "una", "ein", "eine", "um", "uma", "一", "a", "an"];
/// Words right before a number that count the whole party: "table for seven",
/// "party of 7", "reservation for 7", "we have you down for 4".
const COUNT_LEADS: &[&str] = &[
    "table for", "tables for", "table of", "party of", "group of", "seats for", "reservation for", "reservations for", "booking for", "booked for", "down for",
    "mesa para", "table pour", "tisch für", "tavolo per",
];
/// A measure word between a CJK number and whom it counts: "兩位大人", "兩個小孩".
const MEASURE_WORDS: &[&str] = &["位", "名", "個", "个"];
/// Words that join "a child" to the count before it: "two adults and a child".
const COUNT_JOINS: &[&str] = &["and", "plus", "with", "&", "+"];

/// Whom the counting word `t` opens with counts (the longest one). "분" counts
/// people only after a Korean number word ("두 분"; "30분" is minutes); "小時"
/// is an hour and "一大早" early in the morning. After a measure word, the
/// adults or children named: "位大人" counts adults, "個人" the whole party.
fn count_word(t: &str, hangul_number: bool) -> Option<Who> {
    for m in MEASURE_WORDS {
        if let Some((who, w)) = t.strip_prefix(m).and_then(|r| unit_of(r.trim_start(), false)) {
            if (who != Who::All && !matches!(w, "大" | "小")) || (w == "人" && matches!(*m, "個" | "个")) {
                return Some(who);
            }
        }
    }
    unit_of(t, hangul_number).map(|(who, _)| who)
}

/// A bare "for" right before the number at `s..e` that counts people: closing
/// what is said after a time ("7 pm for one", "7 pm for 3 tomorrow"), or
/// before "at" ("for four at 7"). "for 7" alone may be the hour.
fn for_lead(low: &str, s: usize, e: usize, time_before: bool) -> bool {
    let before = low[..s].trim_end();
    let bare = before.strip_suffix("for").is_some_and(|b| !b.chars().next_back().is_some_and(latin));
    let (_, t) = ahead(low, e);
    let closes = t.is_empty() || t.starts_with(|c: char| CLAUSE_ENDS.contains(c)) || ["please", "tomorrow", "tonight", "today", "on", "then"].iter().any(|w| starts_word(t, w));
    bare && ((time_before && closes) || starts_word(t, "at"))
}

/// `low` ends at `s` with one of `words`, as a word of its own.
fn ends_with_word(low: &str, s: usize, words: &[&str]) -> bool {
    let before = low[..s].trim_end();
    words.iter().any(|w| before.ends_with(w) && !(w.chars().next().is_some_and(latin) && before[..before.len() - w.len()].chars().next_back().is_some_and(latin)))
}

fn unit_of(t: &str, hangul_number: bool) -> Option<(Who, &'static str)> {
    let mut best: Option<(Who, &'static str)> = None;
    for (who, words) in [(Who::All, PEOPLE_UNITS), (Who::Adults, ADULT_UNITS), (Who::Children, CHILD_UNITS)] {
        for w in words {
            if !starts_word(t, w) || (*w == "분" && !hangul_number) {
                continue;
            }
            let next = t[w.len()..].chars().next();
            if matches!(*w, "小" | "大") && matches!(next, Some('時' | '时' | '早')) {
                continue;
            }
            if best.is_none_or(|(_, n)| w.len() > n.len()) {
                best = Some((who, *w));
            }
        }
    }
    best
}

/// "table for", "party of" right before a number.
fn count_lead_before(low: &str, s: usize) -> bool {
    let before = low[..s].trim_end();
    COUNT_LEADS.iter().any(|l| before.ends_with(l) && !before[..before.len() - l.len()].chars().next_back().is_some_and(latin))
}

/// Adults or children named right before a number: "大人2名", "어른 두 명".
fn count_word_before(low: &str, s: usize) -> Option<Who> {
    let before = low[..s].trim_end();
    let ends = |w: &str| before.ends_with(w) && !(w.chars().next().is_some_and(latin) && before[..before.len() - w.len()].chars().next_back().is_some_and(latin));
    if ADULT_UNITS.iter().any(|w| ends(w)) {
        Some(Who::Adults)
    } else if CHILD_UNITS.iter().any(|w| ends(w)) {
        Some(Who::Children)
    } else {
        None
    }
}

/// The people counted in `low`: numbers that are not times with a counting
/// word after them.
fn counts_of(low: &str, nums: &[Num], used: &[bool]) -> Vec<(Who, u64)> {
    let mut out = Vec::new();
    let time_before = |s: usize| nums.iter().zip(used).any(|(m, u)| *u && m.e <= s);
    for (n, _) in nums.iter().zip(used).filter(|(n, u)| !**u && !n.half && !measured(low, n)) {
        let (_, t) = ahead(low, n.e);
        let hangul = low[n.s..].chars().next().is_some_and(is_hangul);
        if let Some(who) = count_word(t, hangul) {
            let who = if who == Who::All { count_word_before(low, n.s).unwrap_or(Who::All) } else { who };
            out.push((who, n.v));
        } else if count_lead_before(low, n.s) || for_lead(low, n.s, n.e, time_before(n.s)) {
            out.push((Who::All, n.v));
        }
    }
    // "a child" counts only joined to another count ("two adults and a child"), not in "a child seat".
    let mut with_article = Vec::new();
    for w in ONE_WORDS {
        let article = matches!(*w, "a" | "an");
        for (s, e) in spans(low, w) {
            if nums.iter().any(|n| n.s == s) {
                continue;
            }
            let (_, t) = ahead(low, e);
            match count_word(t, false) {
                Some(who @ (Who::Adults | Who::Children)) if article => {
                    if ends_with_word(low, s, COUNT_JOINS) {
                        with_article.push((who, 1));
                    }
                }
                Some(who @ (Who::Adults | Who::Children)) => out.push((who, 1)),
                Some(Who::All) if !article => out.push((Who::All, 1)),
                None if !article && *w != "一" && (count_lead_before(low, s) || for_lead(low, s, e, time_before(s))) => out.push((Who::All, 1)),
                _ => {}
            }
        }
    }
    if !out.is_empty() {
        out.extend(with_article);
    }
    out
}

// ---------------------------------------------------------------- times said

/// The part of the day said with a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Am,
    Pm,
}

/// A time said: the hour as said, its minutes and the part of the day said
/// with it.
#[derive(Debug, Clone, Copy)]
struct Clock {
    h: u32,
    m: u32,
    part: Option<Part>,
    /// Where it stands in the normalized text (bytes); (0, 0) when not said.
    span: (usize, usize),
}

impl Clock {
    /// The 24-hour times it can be: one, or two for a bare 1 to 11.
    fn times(&self) -> Vec<(u32, u32)> {
        let (h, m) = (self.h % 24, self.m);
        if self.h >= 13 || self.h == 0 || self.h == 24 {
            return vec![(h, m)];
        }
        match self.part {
            Some(Part::Pm) => vec![(if h < 12 { h + 12 } else { 12 }, m)],
            Some(Part::Am) => vec![(if h == 12 { 0 } else { h }, m)],
            None if h == 12 => vec![(12, m)],
            None => vec![(h, m), (h + 12, m)],
        }
    }

    fn can_be(&self, t: (u32, u32)) -> bool {
        self.times().contains(&t)
    }

    fn meets(&self, other: &Clock) -> bool {
        self.times().iter().any(|t| other.can_be(*t))
    }
}

/// The next non-space text from `at`, and where it starts.
fn ahead(low: &str, at: usize) -> (usize, &str) {
    let rest = &low[at.min(low.len())..];
    let t = rest.trim_start();
    (at + rest.len() - t.len(), t)
}

/// `w` starts `t` and, when it ends in a Latin letter, no letter follows.
fn starts_word(t: &str, w: &str) -> bool {
    t.starts_with(w) && !(w.chars().last().is_some_and(latin) && t[w.len()..].chars().next().is_some_and(latin))
}

/// An hour word right after a number: "點", "Uhr", "giờ", "बजे". Not "時間"
/// or "시간" (hours long). Where it ends.
fn unit_after(low: &str, e: usize) -> Option<usize> {
    let (at, t) = ahead(low, e);
    let u = HOUR_UNITS.iter().copied().filter(|u| starts_word(t, u)).max_by_key(|u| u.len())?;
    let next = t[u.len()..].chars().next();
    if (matches!(u, "時" | "时") && matches!(next, Some('間' | '间'))) || (u == "시" && next == Some('간')) {
        return None;
    }
    Some(at + u.len())
}

/// "pm", "a.m." right after a number. German "um 7 am Abend", "am Montag" is not one.
fn ampm_after(low: &str, e: usize, lang: Lang) -> Option<(Part, usize)> {
    let (at, t) = ahead(low, e);
    for (w, p) in [("p.m.", Part::Pm), ("p.m", Part::Pm), ("pm", Part::Pm), ("a.m.", Part::Am), ("a.m", Part::Am), ("am", Part::Am)] {
        if !starts_word(t, w) {
            continue;
        }
        if w == "am" && (lang.code() == "de" || part_after(low, at + 2).is_some()) {
            return None;
        }
        return Some((p, at + w.len()));
    }
    None
}

/// "at", "a las", "um", "lúc", "الساعة" right before a number.
fn lead_before(low: &str, s: usize) -> bool {
    let before = low[..s].trim_end();
    HOUR_LEADS.iter().any(|l| {
        before.ends_with(l) && !(l.chars().next().is_some_and(latin) && before[..before.len() - l.len()].chars().next_back().is_some_and(latin))
    })
}

/// A half hour said after the hour: "半", "y media", "et demie", "rưỡi".
fn half_after(low: &str, e: usize) -> Option<usize> {
    let (at, t) = ahead(low, e);
    ["半", "반", "rưỡi", "ครึ่ง", "y media", "et demie", "e meia", "e mezza", "and a half", "thirty"]
        .iter()
        .find(|w| starts_word(t, w))
        .map(|w| at + w.len())
}

/// Minutes after an hour word: "十分", "30분", "Uhr 30", "giờ 15".
fn minutes_after(low: &str, unit: &str, e: usize, next: Option<Num>) -> Option<(u32, usize, bool)> {
    if let Some(end) = half_after(low, e) {
        return Some((30, end, false));
    }
    let x = next?;
    let (at, _) = ahead(low, e);
    if x.s != at || x.v >= 60 {
        return None;
    }
    let (mat, t) = ahead(low, x.e);
    if let Some(w) = ["分", "분", "minutes", "minute", "min", "phút", "นาที"].iter().find(|w| starts_word(t, w)) {
        // "두 분" is two people: Korean minutes are digits or Sino-Korean.
        if *w == "분" && low[x.s..].chars().next().is_some_and(is_hangul) {
            return None;
        }
        return Some((x.v as u32, mat + w.len(), true));
    }
    // "7點30", "19 Uhr 30". Not "7點2位": a CJK minute without 分 is 10 or more.
    let ok = match unit {
        "點" | "点" | "時" | "时" | "시" => x.v >= 10,
        "uhr" | "h" | "giờ" | "gio" | "uur" | "heures" | "heure" => x.e - x.s == 2,
        _ => false,
    };
    ok.then_some((x.v as u32, x.e, true))
}

/// A part of the day right after a time: "7 de la tarde", "19 giờ tối", "٧ مساءً".
fn part_after(low: &str, e: usize) -> Option<Part> {
    let (_, t) = ahead(low, e);
    let leads = ["", "de la ", "de ", "del ", "in the ", "da ", "di ", "della ", "du ", "am ", "en la ", "por la ", "à ", "a la ", "this ", "in "];
    for l in leads {
        let Some(r) = t.strip_prefix(l) else { continue };
        if DAY_PART_PM.iter().any(|w| starts_word(r, w)) {
            return Some(Part::Pm);
        }
        if DAY_PART_AM.iter().any(|w| starts_word(r, w)) {
            return Some(Part::Am);
        }
    }
    None
}

/// A part of the day joined to a bare number by a word that only a time
/// takes: "seven in the morning", "7 de la tarde". Not "two this evening",
/// which is as likely a party of two.
fn part_led_after(low: &str, e: usize) -> Option<Part> {
    let (_, t) = ahead(low, e);
    for l in ["in the ", "de la ", "del ", "della ", "du ", "da ", "di ", "en la ", "por la "] {
        let Some(r) = t.strip_prefix(l) else { continue };
        if DAY_PART_PM.iter().any(|w| starts_word(r, w)) {
            return Some(Part::Pm);
        }
        if DAY_PART_AM.iter().any(|w| starts_word(r, w)) {
            return Some(Part::Am);
        }
    }
    None
}

/// The part of the day said last before `s` in the same clause: "晚上七點", "tomorrow morning at 7".
fn part_before(low: &str, from: usize, s: usize) -> Option<Part> {
    let seg = &low[from..s];
    let pm = spans_of(seg, DAY_PART_PM.iter().copied()).iter().map(|&(a, _)| a).max();
    let am = spans_of(seg, DAY_PART_AM.iter().copied()).iter().map(|&(a, _)| a).max();
    match (am, pm) {
        (Some(a), Some(p)) => Some(if a > p { Part::Am } else { Part::Pm }),
        (Some(_), None) => Some(Part::Am),
        (None, Some(_)) => Some(Part::Pm),
        (None, None) => None,
    }
}

/// The times said in `low`, and which of `nums` they took. A number is a time
/// when it is written as one ("19:00", "19.30", "19h30"), has an hour word or
/// am/pm after it, or "at", "um", "a las" before it.
fn clocks_of(low: &str, nums: &[Num], lang: Lang) -> (Vec<Clock>, Vec<bool>) {
    let mut used = vec![false; nums.len()];
    let mut out = Vec::new();
    let parts = clauses(low);
    let mut k = 0;
    while k < nums.len() {
        let n = nums[k];
        let next = nums.get(k + 1).copied();
        if n.v > 24 {
            k += 1;
            continue;
        }
        let mut m = if n.half { 30 } else { 0 };
        let mut end = None;
        let mut took_next = false;
        if let Some(x) = next {
            let sep = &low[n.e..x.s];
            if x.e - x.s == 2 && x.v < 60 && matches!(sep, ":" | "." | "h") {
                let written = sep != "."
                    || n.v >= 13
                    || lead_before(low, n.s)
                    || unit_after(low, x.e).is_some()
                    || ampm_after(low, x.e, lang).is_some()
                    || part_after(low, x.e).is_some();
                if written {
                    m = x.v as u32;
                    end = Some(x.e);
                    took_next = true;
                }
            }
        }
        if end.is_none() {
            if let Some(u_end) = unit_after(low, n.e) {
                let (u_at, _) = ahead(low, n.e);
                end = Some(u_end);
                if let Some((mm, e2, took)) = minutes_after(low, &low[u_at..u_end], u_end, next) {
                    m = mm;
                    end = Some(e2);
                    took_next = took;
                }
            } else if n.half || lead_before(low, n.s) || ampm_after(low, n.e, lang).is_some() || part_led_after(low, n.e).is_some() {
                end = Some(n.e);
                if let Some(e2) = half_after(low, n.e) {
                    m = 30;
                    end = Some(e2);
                }
            }
        }
        let Some(mut e) = end else {
            k += 1;
            continue;
        };
        let mut part = None;
        if let Some((p, e2)) = ampm_after(low, e, lang) {
            part = Some(p);
            e = e2;
        }
        let part = part.or_else(|| part_after(low, e)).or_else(|| {
            let from = parts.iter().filter(|q| q.s <= n.s).map(|q| q.s).max().unwrap_or(0);
            part_before(low, from, n.s)
        });
        out.push(Clock { h: n.v as u32, m, part, span: (n.s, e) });
        used[k] = true;
        if took_next {
            used[k + 1] = true;
            k += 1;
        }
        k += 1;
    }
    (out, used)
}

/// A time said that is not the booking's: when they close or open, the last
/// order, how long the table is held ("we close at 11", "十點打烊",
/// "ラストオーダーは21時"). The word before it in the same clause, or after it.
fn not_booking_time(low: &str, (s, e): (usize, usize), lang: Lang) -> bool {
    let near = |gap: &str, max: usize| gap.chars().count() <= max && !gap.chars().any(|c| CLAUSE_ENDS.contains(c));
    spans_of(low, of_lang_en(&NOT_BOOKING_TIME_LEADS, lang)).iter().any(|&(_, b)| b <= s && near(&low[b..s], 8))
        || spans_of(low, of_lang_en(&NOT_BOOKING_TIME_TAILS, lang)).iter().any(|&(a, _)| a >= e && near(&low[e..a], 2))
}

/// Words between the two ends of a span of hours: "from 5 pm to 11 pm", "17時～23時".
const RANGE_JOINS: &[&str] = &["to", "-", "–", "~", "～", "到", "至", "until", "till", "and", "bis", "à", "a", "hasta", "até", "から"];

/// Units that make a number something else than a value of the plan:
/// "15 minutes", "a 90-minute limit", "the 3rd floor", "2時間", "3樓".
const MEASURE_UNITS: &[&str] = &["minutes", "minute", "mins", "min", "hours", "hour", "hrs", "floor", "分鐘", "分钟", "分", "小時", "小时", "時間", "樓", "楼", "階"];

fn measured(low: &str, n: &Num) -> bool {
    let (_, t) = ahead(low, n.e);
    let t = t.trim_start_matches('-');
    let t = ["st", "nd", "rd", "th"].iter().find_map(|o| t.strip_prefix(o).filter(|r| !r.chars().next().is_some_and(latin))).unwrap_or(t).trim_start();
    MEASURE_UNITS.iter().any(|u| starts_word(t, u))
}

// ---------------------------------------------------------------- days said

/// The day a line names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DaySaid {
    None,
    Day(NaiveDate),
    /// A written date ("12月17日"): its month and day.
    MonthDay(u32, u32),
    /// A relative day ("後天") with no today to count it from.
    Unsure,
}

/// The day `text` names, counted from `today` when it is relative.
fn date_on(text: &str, lang: Lang, today: NaiveDate) -> Option<NaiveDate> {
    let owner = today.and_hms_opt(12, 0, 0)?.and_utc().fixed_offset();
    let dest = Destination::from_clock(&crate::errands::CallClock { owner, theirs: None, day_unknown: false }, "", "");
    let v = parse::parse_value(ValueType::Date, text, lang, &dest);
    NaiveDate::parse_from_str(local_of(&v.norm)?.get(..10)?, "%Y-%m-%d").ok()
}

/// Read twice, 45 days apart: a written date names the same month and day
/// both times. Read once more over a year earlier, a date written with its
/// year ("2027-12-16") is still the same day: the whole date is compared.
fn day_said(text: &str, lang: Lang, today: Option<NaiveDate>) -> DaySaid {
    let Some(b1) = today.or_else(|| NaiveDate::from_ymd_opt(2001, 3, 1)) else { return DaySaid::None };
    let b2 = b1 + chrono::Duration::days(45);
    let (Some(d1), Some(d2)) = (date_on(text, lang, b1), date_on(text, lang, b2)) else {
        return DaySaid::None;
    };
    if d1 == d2 && date_on(text, lang, b1 - chrono::Duration::days(400)) == Some(d1) {
        return DaySaid::Day(d1);
    }
    if (d1.month(), d1.day()) == (d2.month(), d2.day()) {
        return DaySaid::MonthDay(d1.month(), d1.day());
    }
    if today.is_some() {
        DaySaid::Day(d1)
    } else {
        DaySaid::Unsure
    }
}

/// The `YYYY-MM-DD...` of a norm: its local time, its range's or stay's
/// start, or the day of a bare hour kept as both readings (§14.0).
fn day_text(norm: &Value) -> Option<&str> {
    local_of(norm)
        .or_else(|| norm.get("from").and_then(local_of))
        .or_else(|| norm.get("in").and_then(local_of))
        .or_else(|| norm.get("date").and_then(Value::as_str))
}

/// The day of an owner value, when it has one.
fn owner_day(item: &ItemState) -> Option<NaiveDate> {
    let d = day_text(&item.owner.as_ref()?.norm)?.get(..10)?;
    NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()
}

/// The destination's today on this attempt's call ([Checklist::call_at]):
/// "今天" and "明天" said on the call count from it. None before it dials.
fn call_day(c: &Checklist) -> Option<NaiveDate> {
    chrono::DateTime::parse_from_rfc3339(c.call_at.trim()).ok().map(|t| t.date_naive())
}

/// The destination's today when the owner's values were frozen: from
/// `owner_frozen_at`, or from the owner's own words ("明天 19:00" kept as the
/// 16th was said on the 15th).
fn today_of(c: &Checklist, lang: Lang) -> Option<NaiveDate> {
    let at = c.owner_frozen_at.trim();
    if !at.is_empty() {
        if let Ok(t) = chrono::DateTime::parse_from_rfc3339(at) {
            return Some(t.date_naive());
        }
        if let Some(d) = at.get(..10).and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
            return Some(d);
        }
    }
    for item in &c.items {
        let (Some(owner), Some(day)) = (item.owner.as_ref(), owner_day(item)) else { continue };
        let (Some(d1), Some(d2)) = (date_on(&owner.text, lang, day), date_on(&owner.text, lang, day + chrono::Duration::days(45))) else {
            continue;
        };
        if (d1.month(), d1.day()) != (d2.month(), d2.day()) {
            return Some(day - (d1 - day));
        }
    }
    None
}

// ---------------------------------------------------------------- what they said

/// The act their yes must be about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Book,
    Cancel,
    Hold,
}

impl Act {
    /// Phrases that say this act is done.
    fn done(self) -> &'static Table {
        match self {
            Act::Book => &ACCEPT_PHRASES,
            Act::Cancel => &CANCEL_DONE_PHRASES,
            Act::Hold => &HOLD_DONE_PHRASES,
        }
    }
}

#[derive(Clone, Copy)]
struct Cues {
    /// A yes that commits to the act: see the module docs.
    yes: bool,
    /// A commitment phrase of the act, outside a question.
    strong: bool,
    /// Some yes word at all, counted or not.
    said_yes: bool,
    neg: bool,
    full: bool,
    hold: bool,
    waitlist: bool,
    correction: bool,
    hedge: bool,
    /// An if or a but. Payment terms are [Cues::deposit].
    condition: bool,
    /// Payment terms: a deposit, a card or prepayment first.
    deposit: bool,
    /// Walk-ins only, first come first served, closed that day.
    limit: bool,
    /// "Let me check the book": not sure of their own yes.
    check: bool,
    /// They cancelled the booking ("the reservation is cancelled", "we have to cancel it").
    withdrawn: bool,
    /// Some part of it is a question.
    question: bool,
    filler: bool,
}

const CLAUSE_ENDS: &str = "。，,.!！?？、;；\n…؟¿¡،";

/// The negations in `low` ([norm_text]), those inside a yes ("no problem",
/// "kein Problem") left out.
fn negations(low: &str) -> Vec<(usize, usize)> {
    let yes_any = spans_of(low, every(&ACCEPT_PHRASES).chain(every(&ACCEPT_CONTEXT_PHRASES)).chain(every(&CANCEL_DONE_PHRASES)).chain(every(&HOLD_DONE_PHRASES)));
    spans_of(low, NEGATION_WORDS.iter().chain(NEGATIONS.iter()).chain(EXTRA_NEGATIONS.iter()).chain(TH_NEGATIONS.iter()).copied().chain(every(&NEGATION_PHRASES)))
        .into_iter()
        .filter(|&span| !inside(span, &yes_any))
        .collect()
}

/// The negating words of [negations] only ("not", "no", "keine", "не",
/// "không", "ไม่ต้อง"), without its regrets ("unfortunately", "leider",
/// [NEGATION_PHRASES]), which go with a request as well as with a no.
pub(super) fn negator_spans(low: &str) -> Vec<(usize, usize)> {
    let yes_any = spans_of(low, every(&ACCEPT_PHRASES).chain(every(&ACCEPT_CONTEXT_PHRASES)).chain(every(&CANCEL_DONE_PHRASES)).chain(every(&HOLD_DONE_PHRASES)));
    spans_of(low, NEGATION_WORDS.iter().chain(NEGATIONS.iter()).chain(EXTRA_NEGATIONS.iter()).chain(TH_NEGATIONS.iter()).copied())
        .into_iter()
        .filter(|&span| !inside(span, &yes_any))
        .collect()
}

/// After a negation, words that make it about the plan itself ("not
/// possible", "不能訂", "not tomorrow"), not about a wish that goes with it
/// ("no smoking", "not near the door", "不要靠窗").
const PLAN_WORDS: &[&str] = &[
    "possible", "available", "able", "work", "works", "ok", "okay", "fine", "do", "make", "book", "reserve", "come", "today", "tonight", "tomorrow", "訂",
    "订", "預約", "预约", "可以", "可能", "方便", "行", "能", "今天", "今晚", "明天", "後天", "后天", "予約", "できる", "できま", "今日", "明日", "가능", "예약",
    "오늘", "내일", "posible", "möglich", "possível", "reservar", "réserver", "reservieren",
];

/// Words right after a negation that make it about having the plan: "we don't
/// have 7 pm", "not for 2", "not at 7".
const PLAN_LEADS: &[&str] = &["have", "want", "need", "for", "at", "on", "until", "before", "after", "要", "想"];

/// An AI line that puts no plan to them: it takes one back or gives an
/// example ("scratch that", "例如"), or negates a part that has numbers in it
/// ("We cannot do 7 pm for 2", "七點兩位不能訂"). "No, two people at 7",
/// "two people at 7 with no smoking if possible" and "No smoking for two
/// people at 7" still put one: the word right after the negation is a wish.
fn no_offer(text: &str, lang: Lang) -> bool {
    let low = norm_text(text);
    if !spans_of(&low, of_lang_en(&NON_OFFER_PHRASES, lang)).is_empty() {
        return true;
    }
    let neg = negations(&low);
    clauses(&low).iter().filter(|q| !nums_at(&low[q.s..q.e], lang).is_empty()).any(|q| {
        neg.iter().filter(|&&(s, _)| q.s <= s && s < q.e).any(|&(_, e)| about_plan(low[e.min(q.e)..q.e].trim_start(), lang))
    })
}

/// What follows a negation is about the plan: nothing (it ends the part), a
/// number, or a word of the plan or of having it, right after it.
fn about_plan(head: &str, lang: Lang) -> bool {
    let Some(first) = head.chars().next() else { return true };
    if first.is_ascii_digit() || CJK_NUMERALS.contains(first) {
        return true;
    }
    let word = if latin(first) { &head[..head.find(|c: char| !latin(c)).unwrap_or(head.len())] } else { head };
    (latin(first) && !nums_at(word, lang).is_empty()) || PLAN_WORDS.iter().chain(PLAN_LEADS).any(|w| opens_with(word, w))
}

/// Letters and digits a question after a commitment may have and still only
/// ask it back: "right?", "對嗎？", "isn't it?".
const TAG_MAX: usize = 7;
/// Ends of a sentence after a commitment said alone: "訂好了喔".
const FINAL_PARTICLES: &str = "喔哦囉啰唷呦啦ねよ";
/// An if in the clause of a cancellation: "if you need to cancel your reservation, call us".
const IF_WORDS: &[&str] = &["if", "in case", "如果", "要是", "假如", "的話", "的话", "場合", "なら", "でしたら", "경우", "으면", "si", "falls", "wenn", "caso"];
/// How to cancel, said in the clause of a cancellation: the rule, not a
/// cancellation ("you can cancel up to 24 hours in advance", "如需取消請提前一天通知").
const CANCEL_RULE_WORDS: &[&str] = &[
    "you can cancel", "you may cancel", "you can always cancel", "can be cancelled", "can be canceled", "free cancellation", "cancellation policy",
    "hours in advance", "hours before", "hours notice", "hours' notice", "如需", "如要", "若需", "若要", "請提前", "请提前", "需提前", "提前一天", "提前通知",
    "提前告知", "可以取消", "可免費取消", "可免费取消", "欲取消", "前日まで", "までにご連絡", "キャンセルの場合", "キャンセルポリシー", "취소하시려면",
];
/// A question back after a commitment, however long: "It's confirmed, is that right?".
const TAG_PHRASES: &[&str] = &[
    "is that right", "is that correct", "is it right", "is that ok", "did i get that right", "對嗎", "对吗", "對不對", "对不对", "是嗎", "是吗", "對吧", "对吧",
    "沒錯吧", "没错吧", "確認嗎", "确认吗", "でよろしいですか", "よろしいですか", "ですよね", "맞죠", "맞나요", "맞습니까",
];
/// Right before or after a payment word, it is waived: "不用訂金", "免訂金",
/// "沒有收訂金", "デポジットは不要".
const NO_PAY_WORDS: &[&str] = &["不用", "不需要", "不需", "不必", "不收", "免", "沒有收", "没有收", "沒收", "没收", "無需", "无需", "毋須", "毋须", "沒有", "没有", "不要", "なし", "いりません"];
/// A card word that only says how to pay there: "現場可以刷卡", "we accept credit cards at the restaurant".
const CARD_WORDS: &[&str] = &["刷卡", "信用卡", "credit card", "credit cards", "クレジットカード", "신용카드"];
const PAY_THERE_WORDS: &[&str] = &[
    "現場", "现场", "當天", "当天", "到店", "店內", "店内", "結帳", "结账", "買單", "买单", "可以刷卡", "可刷卡", "接受刷卡", "能刷卡", "on site", "on-site",
    "at the restaurant", "when you arrive", "at the table", "pay there", "we accept", "we take", "当日", "店頭", "お会計",
];
/// The AI agrees to payment terms: "is fine", "we accept", "那就付".
const TERMS_AGREE_WORDS: &[&str] = &[
    "fine", "agree", "agreed", "accept", "we'll pay", "we will pay", "go ahead", "sounds good", "同意", "接受", "那就付", "就付", "會付", "会付", "沒問題", "没问题",
    "可以", "お支払いします", "大丈夫です", "承知しました", "괜찮습니다",
];
/// The AI only goes to ask or check about payment terms: "Let me ask the owner", "我問一下".
const TERMS_ASK_WORDS: &[&str] = &[
    "ask", "check", "get back to you", "let you know", "confirm with", "not sure", "問一下", "問問", "问一下", "问问", "確認一下", "确认一下", "稍等", "等一下",
    "回覆您", "回复您", "再跟您說", "再跟您说", "確認して", "聞いて", "伺って", "확인해",
];
/// Kinds of payment terms: one said later that was not in the terms the
/// owner agreed to is a new term ("prepayment in full", "a cancellation fee",
/// "a card on file").
const TERM_KINDS: &[&[&str]] = &[
    &["in full", "full prepayment", "full payment", "pay the full", "the full amount", "全額", "全额", "全款", "全部先付"],
    &["cancellation fee", "cancellation charge", "no-show fee", "no show fee", "取消費", "取消费", "手續費", "手续费", "違約金", "违约金", "キャンセル料"],
    &["card on file", "card to hold", "card details", "credit card", "刷卡", "信用卡", "卡號", "卡号", "クレジットカード", "カード情報"],
    &[
        "non-refundable",
        "nonrefundable",
        "non refundable",
        "not refundable",
        "no refund",
        "no refunds",
        "cannot be refunded",
        "can't be refunded",
        "won't be refunded",
        "取消不退",
        "不退費",
        "不退费",
        "不退款",
        "不可退",
        "不能退",
        "概不退",
        "恕不退",
        "返金不可",
        "返金できません",
        "返金はできません",
        "返金いたしかねます",
        "환불 불가",
        "환불이 안",
        "환불 안",
        "환불되지 않",
        "no reembolsable",
        "sin reembolso",
        "no se devuelve",
        "non remboursable",
        "pas remboursable",
        "pas de remboursement",
        "nicht erstattbar",
        "keine erstattung",
        "nicht rückerstattbar",
        "não reembolsável",
        "nao reembolsavel",
        "sem reembolso",
        "不退還",
        "不退还",
        "不予退還",
        "不予退还",
    ],
    // A refund or a free cancellation ("refundable" inside "non-refundable" is that one's).
    &[
        "refundable", "fully refundable", "free cancellation", "full refund", "可退", "可以退", "全額退", "全额退", "退還", "退还", "返金可", "返金します", "환불 가능",
        "reembolsable", "remboursable", "erstattbar", "rückerstattbar", "reembolsável", "reembolsavel",
    ],
];

/// Their next turn after payment terms that adds to them without naming a
/// deposit again: when or how to pay, a refund, a cancellation ("明天中午以前
/// 匯款，取消不退"). Read with [TERM_KINDS].
const TERMS_MORE: &[&str] = &[
    "pay", "paid", "payment", "transfer", "wire", "link", "refund", "refundable", "cancel", "cancellation", "付款", "付清", "匯款", "汇款", "轉帳", "转账",
    "支付", "退款", "退費", "退费", "取消", "支払", "振込", "振り込", "返金", "キャンセル", "입금", "결제", "송금", "환불", "취소", "pagar", "pago", "transferencia",
    "reembolso", "cancelación", "cancelacion", "payer", "paiement", "virement", "rembourse", "remboursement", "annulation", "zahlen", "zahlung", "überweisung",
    "überweisen", "erstattung", "stornierung", "storno", "pagamento", "transferência", "transferencia", "pix", "cancelamento",
];

/// `text` adds to payment terms heard in the turn before it ([TERMS_MORE]).
fn adds_to_terms(text: &str) -> bool {
    let low = norm_text(text);
    !spans_of(&low, TERMS_MORE.iter().copied().chain(TERM_KINDS.iter().flat_map(|k| k.iter().copied()))).is_empty()
}

/// How their payment terms say to pay: a transfer, a link, cash.
const PAY_WAYS: &[&[&str]] = &[
    &[
        "bank transfer", "wire transfer", "transfer", "wire", "匯款", "汇款", "轉帳", "转账", "振込", "振り込み", "송금", "계좌이체", "transferencia", "virement", "überweisung",
        "überweisen", "transferência", "pix",
    ],
    &["payment link", "link", "連結", "链接", "鏈接", "リンク", "링크", "enlace", "lien", "zahlungslink"],
    &["cash", "現金", "现金", "현금", "efectivo", "espèces", "especes", "bargeld", "in bar", "dinheiro"],
];

/// `again` names a kind of payment term `agreed` did not: how much is paid
/// (in full), a fee, a card, a refund or none; or it says to pay another way
/// than `agreed` said ("a link", then "a bank transfer"). A way to pay named
/// where none was is no new term.
pub(super) fn new_kind_of_terms(agreed: &str, again: &str) -> bool {
    let (a, b) = (norm_text(agreed), norm_text(again));
    let (ka, kb) = (kinds_in(&a, TERM_KINDS), kinds_in(&b, TERM_KINDS));
    let (wa, wb) = (kinds_in(&a, PAY_WAYS), kinds_in(&b, PAY_WAYS));
    kb.iter().any(|k| !ka.contains(k)) || (!wa.is_empty() && wb.iter().any(|w| !wa.contains(w)))
}

/// The kinds of `kinds` named in `low` ([norm_text]). A word inside a longer
/// word of another kind is that one's: "refundable" in "non-refundable",
/// "可退" in "不可退", "tomorrow" in "the day after tomorrow".
fn kinds_in(low: &str, kinds: &[&[&'static str]]) -> Vec<usize> {
    let found: Vec<(usize, (usize, usize))> = kinds.iter().enumerate().flat_map(|(k, words)| spans_of(low, words.iter().copied()).into_iter().map(move |s| (k, s))).collect();
    let mut out: Vec<usize> = found
        .iter()
        .filter(|(k, (s, e))| !found.iter().any(|(k2, (s2, e2))| k2 != k && s2 <= s && e <= e2 && e2 - s2 > e - s))
        .map(|(k, _)| *k)
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// When to pay, by kind of word ([pay_when]).
const WHEN_KINDS: &[&[&str]] = &[
    &["right now", "right away", "immediately", "now", "馬上", "马上", "立刻", "立即", "現在", "现在", "今すぐ", "すぐに", "지금", "바로", "ahora", "maintenant", "tout de suite", "sofort", "jetzt", "agora", "imediatamente"],
    &["today", "今天", "今日", "本日", "오늘", "hoy", "aujourd'hui", "heute", "hoje"],
    &["tonight", "今晚", "今夜", "오늘 밤", "esta noche", "ce soir", "heute abend"],
    &["tomorrow", "明天", "明日", "내일", "mañana", "demain", "morgen", "amanhã", "amanha"],
    &["day after tomorrow", "後天", "后天", "明後日", "あさって", "모레", "pasado mañana", "après-demain", "apres-demain", "übermorgen", "depois de amanhã"],
    &["noon", "midday", "中午", "正午", "お昼", "昼", "정오", "mediodía", "mediodia", "midi", "mittag", "meio-dia"],
    &["morning", "上午", "早上", "午前", "오전", "matin", "vormittag"],
    &["afternoon", "下午", "午後", "오후", "tarde", "après-midi", "apres-midi", "nachmittag"],
    &["evening", "晚上", "傍晚", "夕方", "저녁", "soir", "abend", "noite"],
    &[
        "on arrival", "upon arrival", "when you arrive", "before you arrive", "before arrival", "到店", "來店", "来店", "入店", "到場", "到场", "ご来店", "도착", "방문 시", "al llegar",
        "a la llegada", "à l'arrivée", "a l'arrivee", "bei ankunft", "na chegada", "ao chegar",
    ],
    &["after the call", "after this call", "通話後", "通话后", "掛電話後", "挂电话后", "電話の後", "통화 후", "después de la llamada", "après l'appel", "nach dem anruf", "depois da ligação"],
    &["deadline", "期限", "截止", "締め切り", "締切", "마감", "plazo", "délai", "frist", "prazo"],
    &["within", "以內", "以内", "之內", "之内", "小時內", "小时内", "天內", "天内", "이내", "dentro de", "innerhalb"],
];

/// What makes a part of payment terms about when to pay: a payment word, or
/// a word for a deadline ("以前", "by", "までに").
const PAY_PART_WORDS: &[&str] = &[
    "付", "繳", "缴", "支払", "払", "訂金", "定金", "订金", "deposit", "prepay", "prepaid", "due", "預付", "预付", "前金", "手付", "内金", "예약금", "보증금", "arrhes", "acompte",
    "anzahlung", "sinal", "depósito", "deposito", "以前", "之前", "前", "by", "before", "until", "までに", "まで", "전까지", "까지", "antes", "hasta", "avant", "bis", "vor", "até",
];

/// After a number, a unit of the time to pay by: a clock ("12點", "5 pm",
/// "17:00", "19h", "5시"), hours or days ("24小時", "3 days").
const PAY_TIME_UNITS: &[(&str, &[&str])] = &[
    ("h", &["小時", "小时", "hours", "hour", "hrs", "時間", "시간", "horas", "hora", "heures", "heure", "stunden", "stunde"]),
    ("d", &["天", "日", "days", "day", "일", "días", "dias", "día", "dia", "jours", "jour", "tage", "tag"]),
    ("c", &["點", "点", "時", "时", ":", "am", "pm", "a.m", "p.m", "o'clock", "uhr", "h", "시"]),
];

/// When their payment terms say to pay, as kinds of words and times ("d1",
/// "12c"), sorted: read in the parts that are about paying ([PAY_PART_WORDS]),
/// so the booking's own day and time are not taken for it. Empty: they did
/// not say.
pub(super) fn pay_when(text: &str, lang: Lang) -> Vec<String> {
    let low = norm_text(text);
    let mut out: Vec<String> = Vec::new();
    for q in clauses(&low) {
        let part = &low[q.s..q.e];
        if spans_of(part, PAY_PART_WORDS.iter().copied()).is_empty() && kinds_in(part, &WHEN_KINDS[9..]).is_empty() {
            continue;
        }
        out.extend(kinds_in(part, WHEN_KINDS).into_iter().map(|k| format!("w{k}")));
        for n in nums_at(part, lang) {
            let rest = part[n.e..].trim_start();
            // The longest unit that follows: "hours" before "h".
            let unit = PAY_TIME_UNITS.iter().find(|(_, units)| units.iter().any(|u| rest.starts_with(u) && !rest[u.len()..].chars().next().is_some_and(|c| c.is_ascii_alphabetic() && u.chars().all(|x| x.is_ascii_alphabetic()))));
            if let Some((tag, _)) = unit {
                out.push(format!("{}{tag}", n.v));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Payment terms read from `text`: the amount and currency
/// ([parse::parse_value]) and when to pay ([pay_when], `when`).
pub(super) fn terms_norm(text: &str, lang: Lang) -> Value {
    let money = |t: &str| Some(parse::parse_value(ValueType::Money, t, lang, &NEUTRAL).norm).filter(|n| n.get("amount").and_then(Value::as_str).is_some_and(|a| !a.trim().is_empty()));
    // Their words name more numbers than the amount ("500元，24小時內付清"): the
    // last number by a money word (a later one corrects an earlier one: "500元
    // … 改成800元"), else the last part with one amount and no time to pay.
    let no_time = |t: &str| !pay_when(t, lang).iter().any(|w| w.starts_with(|c: char| c.is_ascii_digit()));
    let mut norm = money(text)
        .or_else(|| money_near(text).map(|a| json!({ "amount": a })))
        .or_else(|| text.split(['，', '。', ',', ';', '；', '、']).rev().filter(|t| no_time(t)).find_map(money))
        .unwrap_or(Value::Null);
    with_when(&mut norm, text, lang);
    norm
}

/// Money words right after an amount ("500元", "50 dollars") or right before it ("$50").
const MONEY_AFTER: &[&str] = &["元", "塊", "块", "圓", "円", "원", "dollars", "dollar", "bucks", "euros", "euro", "yen", "pesos", "reais", "francs", "usd", "eur", "jpy", "twd"];
const MONEY_BEFORE: &[&str] = &["$", "€", "£", "¥", "￥", "₩"];

/// The last amount next to a money word in `text`, digits only ("50", "1500").
fn money_near(text: &str) -> Option<String> {
    let low = norm_text(text);
    let c: Vec<char> = low.chars().collect();
    let mut last = None;
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let s = i;
        while i < c.len() && (c[i].is_ascii_digit() || (matches!(c[i], ',' | '.') && c.get(i + 1).is_some_and(char::is_ascii_digit))) {
            i += 1;
        }
        let after: String = c[i..].iter().collect::<String>().trim_start().to_string();
        let before: String = c[..s].iter().collect::<String>().trim_end().to_string();
        let ends_word = |w: &str| after.strip_prefix(w).is_some_and(|rest| !rest.chars().next().is_some_and(|x| x.is_ascii_alphabetic()));
        if MONEY_AFTER.iter().any(|w| ends_word(w)) || MONEY_BEFORE.iter().any(|w| before.ends_with(w)) {
            last = Some(c[s..i].iter().filter(|ch| **ch != ',').collect::<String>());
        }
    }
    last
}

/// `norm` with when to pay as `text` says it; unchanged when it does not.
fn with_when(norm: &mut Value, text: &str, lang: Lang) {
    let when = pay_when(text, lang);
    if when.is_empty() {
        return;
    }
    if !norm.is_object() {
        *norm = json!({});
    }
    norm["when"] = json!(when);
}

/// §14.0: a whole commitment said alone ("Confirmed.", "Yes confirmed",
/// "訂好了喔"), or going on with what it is for ("Confirmed for 7 pm").
/// "once it's confirmed" and "not confirmed" are not.
fn alone_commitment(part: &str, lang: Lang) -> bool {
    let mut f = fold(part);
    while let Some(c) = f.chars().next_back().filter(|c| FINAL_PARTICLES.contains(*c)) {
        f.truncate(f.len() - c.len_utf8());
    }
    let t = part.trim_matches(|c: char| !c.is_alphanumeric());
    let ack = |lead: &str| of_lang(&ACCEPT_CONTEXT_PHRASES, lang).chain(ACK_WORDS.iter().copied()).any(|w| fold(w) == lead);
    !f.is_empty()
        && of_lang(&ACCEPT_ALONE_PHRASES, lang).any(|w| {
            f.strip_suffix(fold(w).as_str()).is_some_and(|lead| lead.is_empty() || ack(lead))
                || (opens_with(t, w) && ["for ", "at ", "on "].iter().any(|x| t[w.len()..].trim_start().starts_with(x)))
        })
}

/// The payment word at `s..e` is waived right before or after it, in the same
/// clause: "不用訂金", "沒有收訂金", "訂金不用付".
fn waived(low: &str, (s, e): (usize, usize)) -> bool {
    let near = |part: &str| !part.chars().any(|c| CLAUSE_ENDS.contains(c));
    NO_PAY_WORDS.iter().any(|w| {
        let n = w.chars().count() + 2;
        let from = low[..s].char_indices().rev().take(n).last().map_or(s, |(i, _)| i);
        let to = low[e..].char_indices().nth(n).map_or(low.len(), |(i, _)| e + i);
        let (before, after) = (&low[from..s], &low[e..to]);
        before.rfind(w).is_some_and(|i| near(&before[i..])) || after.find(w).is_some_and(|i| near(&after[..i]))
    })
}

fn cues(text: &str, lang: Lang, act: Act) -> Cues {
    let low = norm_text(text);
    let negs = negations(&low);
    let neg = !negs.is_empty();
    let clauses = clauses(&low);
    let clause_at = |pos: usize| clauses.iter().position(|q| q.s <= pos && pos <= q.e);
    let question_at = |pos: usize| clauses.iter().any(|q| q.question && q.s <= pos && pos <= q.e);
    // "It's confirmed, right?", "..., is that right?": a commitment asked back is none.
    let tagged = |i: usize| {
        clauses.get(i + 1).is_some_and(|q| {
            let part = &low[q.s..q.e];
            q.question
                && (fold(part).chars().count() <= TAG_MAX || !spans_of(part, TAG_PHRASES.iter().copied()).is_empty())
                && spans_of(part, of_lang(&NEXT_STEP_PHRASES, lang)).is_empty()
        })
    };
    let asks_numbers = clauses.iter().any(|q| q.question && !numbers(&low[q.s..q.e], lang).is_empty());
    let done = spans_of(&low, of_lang(act.done(), lang));
    let alone = act == Act::Book && clauses.iter().enumerate().any(|(i, q)| !q.question && !tagged(i) && alone_commitment(&low[q.s..q.e], lang));
    let strong = alone || done.iter().any(|&(s, _)| !question_at(s) && !clause_at(s).is_some_and(tagged));
    let traps = spans_of(&low, of_lang(&CONTEXT_TRAPS, lang));
    let words: Vec<(usize, usize)> = spans_of(&low, of_lang(&ACCEPT_CONTEXT_PHRASES, lang)).into_iter().filter(|&span| !inside(span, &traps)).collect();
    let next_step = !spans_of(&low, of_lang(&NEXT_STEP_PHRASES, lang)).is_empty();
    let context = act == Act::Book && next_step && words.iter().any(|&(s, _)| !question_at(s));
    let cancelled = spans_of(&low, of_lang(&CANCEL_DONE_PHRASES, lang));
    let other_act = act != Act::Cancel && !cancelled.is_empty();
    let hedge = !spans_of(&low, of_lang_en(&HEDGE_PHRASES, lang)).is_empty();
    let in_clause = |pos: usize, found: &[(usize, usize)]| clause_at(pos).is_some_and(|i| found.iter().any(|&(a, _)| clauses[i].s <= a && a < clauses[i].e));
    // "No deposit needed", "不用訂金" are no payment term, nor is "現場可以刷卡".
    let cards = spans_of(&low, CARD_WORDS.iter().copied());
    let pay_there = spans_of(&low, PAY_THERE_WORDS.iter().copied());
    let deposit = spans_of(&low, of_lang_en(&DEPOSIT_CONDITION_PHRASES, lang))
        .iter()
        .any(|&span| !in_clause(span.0, &negs) && !waived(&low, span) && !(inside(span, &cards) && in_clause(span.0, &pay_there)));
    let condition = !spans_of(&low, of_lang_en(&CONDITION_PHRASES, lang)).is_empty();
    let limit = !spans_of(&low, of_lang_en(&RESTRICTION_PHRASES, lang)).is_empty();
    let ifs = spans_of(&low, IF_WORDS.iter().copied());
    let rules = spans_of(&low, CANCEL_RULE_WORDS.iter().copied());
    // A booking cancelled, not asked about or told how to: "we have to cancel your reservation", "幫您取消了".
    let withdrawn = act == Act::Book
        && spans_of(&low, of_lang_en(&WITHDRAWAL_PHRASES, lang))
            .iter()
            .chain(&cancelled)
            .any(|&(s, _)| !question_at(s) && !in_clause(s, &ifs) && !in_clause(s, &rules));
    let check = hits(&low, &CHECK_PHRASES);
    Cues {
        yes: (strong || context) && !asks_numbers && !other_act && !hedge && !condition && !limit && !withdrawn,
        strong,
        said_yes: !done.is_empty() || alone || (act == Act::Book && !words.is_empty()),
        neg,
        full: full_in(&low, &clauses),
        hold: check || hits(&low, &HOLD_ON_PHRASES),
        waitlist: hits(&low, &WAITLIST_PHRASES),
        correction: hits(&low, &CORRECTION_PHRASES),
        hedge,
        condition,
        deposit,
        limit,
        check,
        withdrawn,
        question: clauses.iter().any(|q| q.question),
        filler: ack_only(text),
    }
}

struct Clause {
    s: usize,
    e: usize,
    question: bool,
}

/// Parts between punctuation; in Thai and the other scripts without spaces,
/// a space ends a part too. A part is a question when a question mark ends
/// it, "¿" opens it, it has a question ending of any language, or it opens
/// the way a question does ("is it", "podemos", "können wir"): a transcript
/// without punctuation is still read.
fn clauses(low: &str) -> Vec<Clause> {
    let asks = |s: usize, e: usize| {
        let part = &low[s..e];
        let opening = part.trim_start_matches(|c: char| !c.is_alphanumeric());
        // "... at 19:00 or did you want another day": a question goes on after "or".
        let after_or = ["or", "o", "ou", "oder", "of", "или", "або", "atau", "hay"].iter().any(|w| {
            spans(part, w).iter().any(|&(_, e)| {
                let rest = part[e..].trim_start();
                QUESTION_OPENERS.iter().any(|q| opens_with(rest, q))
            })
        });
        !spans_of(part, every(&QUESTION_ENDINGS)).is_empty() || QUESTION_OPENERS.iter().any(|w| opens_with(opening, w)) || after_or
    };
    let mut out = Vec::new();
    let mut s = 0;
    let mut opened = false;
    let mut prev: Option<char> = None;
    let mut it = low.char_indices().peekable();
    while let Some((i, ch)) = it.next() {
        let next = it.peek().map(|&(_, c)| c);
        let gap = ch == ' ' && prev.is_some_and(unspaced) && next.is_some_and(unspaced);
        prev = Some(ch);
        if !CLAUSE_ENDS.contains(ch) && !gap {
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

fn is_question(text: &str) -> bool {
    clauses(&norm_text(text)).iter().any(|q| q.question)
}

/// The parts of `text` ([clauses]), normalized, each with whether it asks.
pub(super) fn clause_parts(text: &str) -> Vec<(String, bool)> {
    let low = norm_text(text);
    clauses(&low).into_iter().map(|q| (low[q.s..q.e].to_string(), q.question)).collect()
}

/// The shortest run of clauses of `turn` holding `quote`, when one such run
/// is not a question: their answer, not their question back.
fn answer_in(quote: &str, turn: &str) -> Option<String> {
    if !said_in(quote, turn) {
        return None;
    }
    let low = norm_text(turn);
    let cl = clauses(&low);
    for len in 1..=cl.len() {
        let found: Vec<&[Clause]> = cl.windows(len).filter(|w| said_in(quote, &low[w[0].s..w[len - 1].e])).collect();
        if !found.is_empty() {
            return found.iter().find(|w| !w.iter().any(|q| q.question)).map(|w| low[w[0].s..w[len - 1].e].to_string());
        }
    }
    None
}

// ---------------------------------------------------------------- the owner's values

/// The times the owner takes: exact ones (the owner's, or both readings of a
/// bare hour, plan §14.0) and ranges in minutes of the day.
#[derive(Debug, Clone, Default)]
struct Allowed {
    exact: Vec<(u32, u32)>,
    ranges: Vec<(u32, u32)>,
}

impl Allowed {
    fn allows(&self, (h, m): (u32, u32)) -> bool {
        let at = h * 60 + m;
        self.exact.contains(&(h, m)) || self.ranges.iter().any(|&(a, b)| (a..=b).contains(&at))
    }

    fn hours(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.exact.iter().map(|t| t.0).collect();
        for &(a, b) in &self.ranges {
            v.extend(a / 60..=b / 60);
        }
        v
    }

    fn minute(&self) -> u32 {
        self.exact.first().map(|t| t.1).or_else(|| self.ranges.first().map(|r| r.0 % 60)).unwrap_or(0)
    }

    fn add_range(&mut self, norm: &Value) {
        let (Some(from), Some(to)) = (norm.get("from").and_then(local_of), norm.get("to").and_then(local_of)) else { return };
        if let (Some((fh, fm)), Some((th, tm))) = (hm_of(from), hm_of(to)) {
            let (a, b) = (fh * 60 + fm, th * 60 + tm);
            self.ranges.push((a, b.max(a)));
        }
    }
}

#[derive(Clone)]
enum Form {
    Clock(Allowed),
    Day(u32),
    Num(u64),
    Party { total: u64, adults: u64 },
    Text(String),
}

impl Form {
    /// Named among `rest` (numbers that are not times) or `folded`. A party
    /// with children is named by its whole count, not by its adults.
    fn named(&self, rest: &[u64], folded: &str) -> bool {
        match self {
            Form::Clock(_) => false,
            Form::Day(d) => rest.contains(&u64::from(*d)),
            Form::Num(n) => rest.contains(n),
            Form::Party { total, .. } => rest.contains(total),
            Form::Text(t) => folded.contains(t.as_str()),
        }
    }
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

/// A missing or repeated wall time (plan §3.5): never confirmed.
fn ambiguous(v: &Val) -> bool {
    v.norm.get("ambiguous").and_then(Value::as_bool).unwrap_or(false)
        || ["from", "to", "in", "out"].iter().any(|k| v.norm.get(k).and_then(|x| x.get("ambiguous")).and_then(Value::as_bool).unwrap_or(false))
}

/// The owner value cannot be held to the time `t` they settled on, on `day`.
/// A bare hour's readings each checked in the shop's zone (`readings`): the
/// one settled on decides. A time of the owner's range that is neither
/// reading, or a value saved before readings were kept, is checked here in
/// the value's zone ([skipped_or_repeated]).
fn unsure_at(v: &Val, t: Option<(u32, u32)>, day: Option<NaiveDate>) -> bool {
    let flagged = |x: &Value| x.get("ambiguous").and_then(Value::as_bool).unwrap_or(false);
    let zone = v.norm.get("tz").and_then(Value::as_str).map(str::trim).filter(|z| !z.is_empty());
    if let Some(readings) = v.norm.get("readings").and_then(Value::as_array) {
        let Some(t) = t else { return ambiguous(v) };
        if ambiguous(v) && !readings.iter().any(flagged) {
            return true;
        }
        if let Some(r) = readings.iter().find(|r| local_of(r).and_then(hm_of) == Some(t)) {
            return flagged(r);
        }
        let zone = zone.or_else(|| readings.iter().find_map(|r| r.get("tz").and_then(Value::as_str)));
        return zone.is_none_or(|z| skipped_or_repeated(z, day, t));
    }
    if ambiguous(v) {
        return true;
    }
    let unchecked = v.norm.get("ambiguous_ampm").and_then(Value::as_bool).unwrap_or(false);
    match (unchecked, zone, t) {
        (true, Some(z), Some(t)) => skipped_or_repeated(z, day, t),
        _ => false,
    }
}

/// The wall time `t` on `day` is one `zone` skips (spring forward) or keeps
/// twice (fall back), by the built-in rule of the zone. A zone with no
/// built-in rule, or no day: any time from 00:00 to 03:59, when clocks
/// change, is taken as one.
fn skipped_or_repeated(zone: &str, day: Option<NaiveDate>, (h, m): (u32, u32)) -> bool {
    let at_night = h < 4;
    let (Some(rule), Some(wall)) = (crate::tz_rules::rule_by_zone(zone), day.and_then(|d| d.and_hms_opt(h, m, 0))) else {
        return at_night;
    };
    let offset = |t: i64| super::super::zones::posix_offset(rule.rule, t);
    let wall = wall.and_utc().timestamp();
    let (Some(before), Some(after)) = (offset(wall - 86_400), offset(wall + 86_400)) else {
        return at_night;
    };
    if before == after {
        return false;
    }
    let fits = |o: i32| offset(wall - i64::from(o)) == Some(o);
    fits(before) == fits(after)
}

/// The times an owner value of a time item allows, its range included.
fn allowed_of(item: &ItemState) -> Option<Allowed> {
    let norm = &item.owner.as_ref()?.norm;
    let mut a = Allowed::default();
    if let Some(t) = local_of(norm).and_then(hm_of) {
        a.exact.push(t);
    }
    // §14.0: a bare hour kept as its two readings.
    if let Some(list) = norm.get("candidates").and_then(Value::as_array) {
        a.exact.extend(list.iter().filter_map(Value::as_str).filter_map(hm_of));
    } else if let (Some(h), true) = (norm.get("h").and_then(Value::as_u64), norm.get("ambiguous_ampm").and_then(Value::as_bool).unwrap_or(false)) {
        let m = norm.get("m").and_then(Value::as_u64).unwrap_or(0) as u32;
        a.exact.extend(Clock { h: h as u32, m, part: None, span: (0, 0) }.times());
    }
    a.add_range(norm);
    if let Some(r) = item.range.as_ref() {
        a.add_range(&r.norm);
    }
    (!a.exact.is_empty() || !a.ranges.is_empty()).then_some(a)
}

fn form_of(item: &ItemState) -> Option<Form> {
    let owner = item.owner.as_ref()?;
    let norm = &owner.norm;
    if norm.is_null() {
        return None;
    }
    Some(match item.ty {
        ValueType::Datetime | ValueType::Time | ValueType::TimeRange => Form::Clock(allowed_of(item)?),
        ValueType::Date => Form::Day(ymd_of(local_of(norm)?)?.2 as u32),
        ValueType::CheckinOut => Form::Day(ymd_of(local_of(norm.get("in")?)?)?.2 as u32),
        ValueType::Count => Form::Num(norm.as_u64()?),
        ValueType::Money => Form::Num(norm.get("amount")?.as_str()?.split('.').next()?.parse().ok()?),
        ValueType::Party => {
            let (a, k) = party_of(norm)?;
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
    })
}

/// Adults and children of a party norm. Only an object whose counts are all
/// whole numbers, with somebody in it: a bare number, a negative, a null or
/// a text count is not a party the evidence can hold them to.
fn party_of(norm: &Value) -> Option<(u64, u64)> {
    let o = norm.as_object()?;
    let count = |k: &str| match o.get(k) {
        None => Some(0),
        Some(v) => v.as_u64(),
    };
    let (a, k) = (count("adults")?, count("children")?);
    (a.checked_add(k)? > 0).then_some((a, k))
}

/// A booking number, an order code: Latin letters and digits together, 4 or more.
fn ref_tokens(low: &str) -> Vec<String> {
    low.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 4 && t.chars().any(|c| c.is_ascii_digit()) && t.chars().any(|c| c.is_ascii_alphabetic()))
        .map(str::to_string)
        .collect()
}

// ---------------------------------------------------------------- plans

/// What a line says: its times, its other numbers and its day.
#[derive(Clone)]
struct Said {
    clocks: Vec<Clock>,
    rest: Vec<u64>,
    day: DaySaid,
    /// People counted: "seven people", "兩大一小".
    counts: Vec<(Who, u64)>,
}

/// An AI line (or their own words) naming something for every accept group.
#[derive(Clone)]
struct Plan {
    /// Items named other than the time.
    fixed: Vec<String>,
    /// The time item and each time named for it: one choice each.
    clock: Option<(String, Vec<Clock>)>,
    /// It named a number or a day the owner did not give.
    off: bool,
    /// It named a relative day with no today to count from.
    day_unsure: bool,
    /// Its own numbers, a time both ways (7 and 19).
    said: Vec<u64>,
    /// Numbers a reply may say back without disagreeing.
    allowed: Vec<u64>,
}

impl Plan {
    fn ids(&self) -> Vec<String> {
        let mut v = self.fixed.clone();
        if let Some((id, _)) = &self.clock {
            v.push(id.clone());
        }
        v
    }

    /// Their times that none of its choices can be.
    fn other_time(&self, their: &Said) -> bool {
        let Some((_, ks)) = &self.clock else { return false };
        their.clocks.iter().any(|t| !ks.iter().any(|k| k.meets(t)))
    }
}

/// What they took.
enum Outcome {
    /// Another time than any choice.
    Differs,
    /// Not one choice, or a time whose part of the day nobody said.
    Unsettled,
    /// A choice outside what the owner gave.
    Off,
    /// The items, with the time settled on.
    Settled(Vec<(String, Option<(u32, u32)>)>),
}

/// The plan a yes stands on, for a later word that takes it back.
struct Agreed {
    ids: Vec<String>,
    time: Option<(u32, u32)>,
    said: Vec<u64>,
    allowed: Vec<u64>,
    /// Put to them again when they go back to check.
    plan: Plan,
}

struct Walk {
    lang: Lang,
    act: Act,
    tabled: bool,
    groups: Vec<Vec<(String, Role, Form)>>,
    /// Numbers of the owner's values: hours, minutes, dates, counts.
    explained: Vec<u64>,
    /// The same without the hours.
    other: Vec<u64>,
    commit: Option<String>,
    /// Their words that `they_agreed` reports on the commitment point at.
    agreed: Vec<String>,
    today: Option<NaiveDate>,
    /// The day of the owner's time, when the owner gave one.
    day: Option<NaiveDate>,
    /// The owner's booking numbers and codes.
    refs: Vec<String>,
    /// The owner's party: adults and children.
    party: Option<(u64, u64)>,
    /// Payment terms heard on this attempt that the owner said yes to.
    paid: Option<Val>,
}

impl Walk {
    fn new(c: &Checklist, lang: Lang) -> Self {
        let act = match c.commit_item() {
            Some("cancel_ok") => Act::Cancel,
            Some("held") => Act::Hold,
            _ => Act::Book,
        };
        let mut explained = Vec::new();
        let mut other = vec![0];
        let mut day = None;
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
            if let Some(local) = day_text(&owner.norm) {
                if let Some((y, m, d)) = ymd_of(local) {
                    other.extend([y, m, d]);
                }
            }
            if item.role == Role::Request && day.is_none() {
                day = owner_day(item);
            }
            match form_of(item) {
                Some(Form::Clock(a)) => {
                    explained.extend(a.hours().iter().flat_map(|h| same_hours(u64::from(*h))));
                    other.extend(a.exact.iter().map(|t| u64::from(t.1)));
                }
                Some(Form::Day(d)) => other.push(u64::from(d)),
                Some(Form::Num(n)) => other.push(n),
                Some(Form::Party { total, adults }) => other.extend([total, adults, total - adults]),
                _ => {}
            }
        }
        explained.extend(other.iter().copied());
        let groups: Vec<Vec<(String, Role, Form)>> = c
            .done
            .accept
            .iter()
            .map(|g| g.iter().filter_map(|id| c.item(id).and_then(|i| form_of(i).map(|f| (id.clone(), i.role, f)))).collect())
            .collect();
        let refs = groups.iter().flatten().filter_map(|(_, _, f)| if let Form::Text(t) = f { Some(t.clone()) } else { None }).filter(|t| !ref_tokens(t).is_empty()).collect();
        let party = groups.iter().flatten().find_map(|(_, _, f)| match f {
            Form::Party { total, adults } => Some((*adults, total - adults)),
            _ => None,
        });
        let commit = c.commit_item().map(str::to_string);
        let agreed = c
            .notes
            .iter()
            .filter(|n| n.attempt == c.attempt && n.event == "they_agreed" && !n.their_words.trim().is_empty() && Some(n.item.as_str()) == commit.as_deref())
            .map(|n| n.their_words.clone())
            .collect();
        Self {
            lang,
            act,
            tabled: has_lang(&QUESTION_ENDINGS, lang) && (has_lang(act.done(), lang) || (act == Act::Book && has_lang(&ACCEPT_CONTEXT_PHRASES, lang))),
            groups,
            explained,
            other,
            commit,
            agreed,
            // The words of the call are read with the day it went out; the
            // owner's values were already made absolute when they were frozen.
            today: call_day(c).or_else(|| today_of(c, lang)),
            day,
            refs,
            party,
            paid: None,
        }
    }

    /// The owner said yes to these payment terms: their amount is the owner's
    /// too, for the AI to say back.
    fn with_paid(mut self, paid: Option<Val>) -> Self {
        if let Some(n) = paid.as_ref().and_then(amount_of) {
            self.explained.push(n);
            self.other.push(n);
        }
        self.paid = paid;
        self
    }

    /// [Walk::said_now], once per line, language and day it is read from.
    fn said(&self, text: &str) -> Said {
        memo(&SAID, memo_key(text, (self.lang.code(), self.today)), || self.said_now(text))
    }

    fn said_now(&self, text: &str) -> Said {
        let low = norm_text(text);
        let nums = nums_at(&low, self.lang);
        let (mut clocks, used) = clocks_of(&low, &nums, self.lang);
        // "open from 5 pm to 11 pm": the end of hours left out is left out too.
        let mut left_out: Option<usize> = None;
        clocks.retain(|k| {
            let joined = left_out.is_some_and(|e| e <= k.span.0 && RANGE_JOINS.contains(&low[e..k.span.0].trim()));
            let out = joined || not_booking_time(&low, k.span, self.lang);
            left_out = out.then_some(k.span.1);
            !out
        });
        let rest = nums.iter().zip(&used).filter(|(n, u)| !**u && !measured(&low, n)).map(|(n, _)| n.v).collect();
        let counts = counts_of(&low, &nums, &used);
        Said { clocks, rest, day: day_said(text, self.lang, self.today), counts }
    }

    /// Whether the people they counted fit the owner's party: each whole
    /// count is the party's, each count of adults or children is that part
    /// of it. None when nobody was counted or the owner gave no party.
    fn counts_fit(&self, counts: &[(Who, u64)]) -> Option<bool> {
        let (a, k) = self.party?;
        if counts.is_empty() {
            return None;
        }
        Some(counts.iter().all(|&(who, v)| match who {
            Who::All => v == a + k,
            Who::Adults => v == a,
            Who::Children => v == k,
        }))
    }

    /// The counts name the owner's whole party: its count, or its adults
    /// and its children (each when it has any).
    fn counts_name(&self, counts: &[(Who, u64)]) -> bool {
        let Some((a, k)) = self.party else { return false };
        let has = |who: Who| counts.iter().any(|(w, _)| *w == who);
        self.counts_fit(counts) == Some(true) && (has(Who::All) || ((a == 0 || has(Who::Adults)) && (k == 0 || has(Who::Children))))
    }

    /// They counted part of the party right and left the rest out: "two
    /// adults" for two adults and a child.
    fn counts_short(&self, counts: &[(Who, u64)]) -> bool {
        self.counts_fit(counts) == Some(true) && !self.counts_name(counts)
    }

    /// The day said is the owner's day.
    fn day_same(&self, day: DaySaid) -> bool {
        match (day, self.day) {
            (DaySaid::Day(d), Some(o)) => d == o,
            (DaySaid::MonthDay(m, d), Some(o)) => (m, d) == (o.month(), o.day()),
            _ => false,
        }
    }

    /// They named a time none of whose readings the owner's time takes.
    fn outside_owner(&self, said: &Said) -> bool {
        let Some(a) = self.groups.iter().flatten().find_map(|(_, r, f)| match f {
            Form::Clock(a) if *r == Role::Request => Some(a),
            _ => None,
        }) else {
            return false;
        };
        said.clocks.iter().any(|k| !k.times().iter().any(|t| a.allows(*t)))
    }

    /// A day said that is not the owner's.
    fn day_differs(&self, day: DaySaid) -> bool {
        match (day, self.day) {
            (DaySaid::Day(d), Some(o)) => d != o,
            (DaySaid::MonthDay(m, d), Some(o)) => (m, d) != (o.month(), o.day()),
            _ => false,
        }
    }

    /// A booking number or code in their words that is not the owner's.
    fn wrong_ref(&self, text: &str) -> bool {
        let theirs = ref_tokens(&norm_text(text));
        !self.refs.is_empty() && !theirs.is_empty() && !theirs.iter().any(|t| self.refs.iter().any(|r| r == t))
    }

    fn plan(&self, text: &str) -> Option<Plan> {
        if self.groups.is_empty() {
            return None;
        }
        let low = norm_text(text);
        let s = self.said(text);
        let folded = fold(text);
        let mut clocks = s.clocks;
        let mut rest = s.rest;
        let mut fixed = Vec::new();
        let mut clock = None;
        // People counted that are not the owner's party: "two people" for two adults and a child.
        let mut off = self.counts_fit(&s.counts) == Some(false);
        // Details that name the booking first ("AB123", the old time), then what is asked for.
        let mut order: Vec<&Vec<(String, Role, Form)>> = self.groups.iter().filter(|g| !g.iter().any(|(_, r, _)| *r == Role::Request)).collect();
        order.extend(self.groups.iter().filter(|g| g.iter().any(|(_, r, _)| *r == Role::Request)));
        for group in order {
            let party = group.iter().find(|(_, _, f)| matches!(f, Form::Party { .. }));
            if let Some((id, _, _)) = party.filter(|_| !s.counts.is_empty()) {
                // Counted people name the party only as a whole ("two adults" is not two adults and a child).
                if self.counts_name(&s.counts) || off {
                    fixed.push(id.clone());
                    continue;
                }
                return None;
            }
            if let Some((id, _, _)) = group.iter().find(|(_, _, f)| f.named(&rest, &folded)) {
                fixed.push(id.clone());
                continue;
            }
            let known = group.iter().find_map(|(id, role, f)| match f {
                Form::Clock(a) if *role != Role::Request => {
                    let at = clocks.iter().position(|k| a.exact.iter().any(|t| k.can_be(*t)))?;
                    Some((id.clone(), at))
                }
                _ => None,
            });
            if let Some((id, at)) = known {
                clocks.remove(at);
                fixed.push(id);
                continue;
            }
            if let Some((id, _, Form::Clock(a))) = group.iter().find(|(_, r, f)| *r == Role::Request && matches!(f, Form::Clock(_))) {
                if clocks.is_empty() {
                    // An hour said with no hour word ("seven for two"): one of the owner's.
                    let hours = a.hours();
                    let at = rest.iter().position(|n| *n <= 24 && hours.iter().any(|h| same_hours(*n).contains(&u64::from(*h))))?;
                    let n = rest.remove(at);
                    clocks.push(Clock { h: n as u32, m: if half_said(&low) { 30 } else { a.minute() }, part: None, span: (0, 0) });
                }
                if clock.is_none() {
                    clock = Some(id.clone());
                }
                continue;
            }
            let counted = group.iter().find(|(_, _, f)| matches!(f, Form::Party { .. } | Form::Num(_)));
            match counted {
                Some((id, _, _)) if rest.iter().any(|n| !self.explained.contains(n)) => {
                    fixed.push(id.clone());
                    off = true;
                }
                _ => return None,
            }
        }
        off |= rest.iter().any(|n| !self.explained.contains(n)) || self.day_differs(s.day);
        let day_unsure = s.day == DaySaid::Unsure && self.day.is_some();
        let mut said = rest.clone();
        for k in &clocks {
            said.extend(same_hours(u64::from(k.h)));
            said.push(u64::from(k.m));
        }
        let mut allowed = said.clone();
        allowed.extend(self.other.iter().copied());
        let clock = clock.map(|id| (id, clocks));
        Some(Plan { fixed, clock, off, day_unsure, said, allowed })
    }

    /// The one choice of `p` they settled on, narrowed by the times they said.
    fn settle(&self, c: &Checklist, p: &Plan, their: Option<&Said>) -> Outcome {
        let Some((id, clocks)) = &p.clock else {
            return if p.off { Outcome::Off } else { Outcome::Settled(p.fixed.iter().map(|i| (i.clone(), None)).collect()) };
        };
        let Some(Form::Clock(allow)) = c.item(id).and_then(form_of) else { return Outcome::Unsettled };
        let theirs: Vec<Clock> = their.map(|s| s.clocks.clone()).unwrap_or_default();
        let mut picked: Vec<(Vec<(u32, u32)>, bool)> = Vec::new();
        for k in clocks {
            let all = k.times();
            let fits_as_said = all.iter().any(|t| allow.allows(*t));
            let left: Vec<(u32, u32)> = if theirs.is_empty() { all } else { all.into_iter().filter(|t| theirs.iter().any(|x| x.can_be(*t))).collect() };
            if !left.is_empty() && !picked.iter().any(|(l, _)| *l == left) {
                picked.push((left, fits_as_said));
            }
        }
        if picked.is_empty() {
            return Outcome::Differs;
        }
        if picked.len() > 1 {
            return Outcome::Unsettled;
        }
        let (left, fits_as_said) = picked.remove(0);
        let fit: Vec<(u32, u32)> = left.iter().copied().filter(|t| allow.allows(*t)).collect();
        if p.off {
            return Outcome::Off;
        }
        if fit.is_empty() {
            // Their own reading moved it off the owner's time: their offer, not the AI's.
            return if fits_as_said { Outcome::Differs } else { Outcome::Off };
        }
        if fit.len() > 1 || p.day_unsure {
            return Outcome::Unsettled;
        }
        let mut out: Vec<(String, Option<(u32, u32)>)> = p.fixed.iter().map(|i| (i.clone(), None)).collect();
        out.push((id.clone(), Some(fit[0])));
        Outcome::Settled(out)
    }

    fn run(&self, c: &mut Checklist, evs: &[Ev]) {
        let mut pending: Option<Plan> = None;
        let mut standing: Option<Agreed> = None;
        // The last plan put to them, and whether they named payment terms and the AI then took up the agreed ones.
        let mut last: Option<Plan> = None;
        let mut terms_heard = false;
        let mut terms_taken = false;
        // Their turn before this one named payment terms.
        let mut last_terms = false;
        for ev in evs {
            match ev {
                Ev::Ai(_, text) => {
                    let takes = terms_heard && self.takes_terms(text);
                    terms_taken |= takes;
                    if let Some(p) = self.plan(text).filter(|_| !no_offer(text, self.lang)) {
                        last = Some(p.clone());
                        pending = Some(p);
                    } else if takes {
                        // "Yes, the USD 50 deposit is fine": the plan is put to them again, its terms taken.
                        pending.clone_from(&last);
                    } else if !ai_filler(text) {
                        pending = None;
                    }
                }
                Ev::Them(seq, text) => {
                    let more = last_terms && self.more_terms(c, *seq, text);
                    last_terms = self.their_turn(c, *seq, text, &mut pending, &mut standing, terms_taken, more) || more;
                    terms_heard |= last_terms;
                }
            }
        }
    }

    /// The AI takes up the payment terms the owner said yes to: it names them
    /// or their amount and says it agrees ("The USD 50 deposit is fine", "好的，
    /// 那就付訂金"), with no negation, no maybe, not as a question and not
    /// going to ask or check first ("Let me ask the owner about the deposit").
    fn takes_terms(&self, text: &str) -> bool {
        let Some(paid) = self.paid.as_ref() else { return false };
        let low = norm_text(text);
        let named = !spans_of(&low, of_lang_en(&DEPOSIT_CONDITION_PHRASES, self.lang)).is_empty()
            || amount_of(paid).is_some_and(|n| numbers(&low, self.lang).contains(&n));
        let agrees = !spans_of(&low, TERMS_AGREE_WORDS.iter().copied().chain(of_lang_en(&ACCEPT_PHRASES, self.lang)).chain(of_lang_en(&ACCEPT_CONTEXT_PHRASES, self.lang)))
            .is_empty();
        let asks = !spans_of(&low, TERMS_ASK_WORDS.iter().copied().chain(of_lang_en(&HEDGE_PHRASES, self.lang)).chain(every(&CHECK_PHRASES))).is_empty();
        named && agrees && !asks && negations(&low).is_empty() && !is_question(text)
    }

    /// Their turn right after payment terms adds to them without naming a
    /// deposit again ("明天中午以前匯款，取消不退"): their words join the
    /// terms heard, so the owner reads them whole and a new kind of term
    /// ("non-refundable") asks the owner again. True when it did.
    fn more_terms(&self, c: &mut Checklist, seq: u64, text: &str) -> bool {
        if cues_kept(text, self.lang, self.act).deposit || !adds_to_terms(text) {
            return false;
        }
        let Some(before) = c.item("deposit").and_then(|d| d.theirs.clone()) else { return false };
        let own = parse::parse_value(ValueType::Money, text, self.lang, &NEUTRAL).norm;
        let mut norm = if own.get("amount").and_then(Value::as_str).is_some_and(|a| !a.trim().is_empty()) { own } else { before.norm };
        let joined = format!("{} {}", before.text.trim(), text.trim());
        if let Some(o) = norm.as_object_mut() {
            o.remove("when");
        }
        with_when(&mut norm, &joined, self.lang);
        c.deposit_terms(Val { text: joined, norm }, text, seq);
        true
    }

    /// Reads their turn. True when they named payment terms. `more`: it
    /// added to the terms of the turn before ([Walk::more_terms]).
    #[allow(clippy::too_many_arguments)]
    fn their_turn(&self, c: &mut Checklist, seq: u64, text: &str, pending: &mut Option<Plan>, standing: &mut Option<Agreed>, terms_taken: bool, more: bool) -> bool {
        let k = cues_kept(text, self.lang, self.act);
        if k.filler {
            // §14.0: a bare "好", "OK" to a plan is heard, never taken; the plan stays put to them.
            if let Some(p) = pending.as_ref() {
                self.set(c, &p.ids(), State::Heard, seq, text);
            }
            return false;
        }
        let terms = k.deposit.then(|| Val { text: text.trim().to_string(), norm: terms_norm(text, self.lang) });
        // The terms the owner said yes to, said again after the AI took them up, are no new condition;
        // another amount, none read, or a new kind of term (in full, a fee, a card) is.
        let fresh = more || terms.as_ref().is_some_and(|t| !(terms_taken && self.paid.as_ref().is_some_and(|p| same_terms(p, t))));
        if let Some(t) = terms {
            c.deposit_terms(t, text, seq);
        }
        let yes = k.yes && !fresh;
        let said = self.said(text);
        let wrong_ref = self.wrong_ref(text);
        let count_off = self.counts_fit(&said.counts) == Some(false);
        let count_short = self.counts_short(&said.counts);
        if let Some(a) = standing.as_ref() {
            let names = said.rest.iter().any(|n| a.said.contains(n))
                || said.clocks.iter().any(|x| a.time.is_some_and(|t| x.can_be(t)))
                || self.day_same(said.day)
                || count_off;
            // Another time, day or count than the one they took, said in any way: their booking moved.
            let other_time = said.clocks.iter().any(|x| a.time.is_some_and(|t| !x.can_be(t)));
            let moved = other_time || self.day_differs(said.day) || wrong_ref || count_off;
            let rest_differs = said.rest.iter().any(|n| !a.allowed.contains(n));
            let nothing = said.rest.is_empty() && said.clocks.is_empty();
            if k.withdrawn {
                // "Sorry, the reservation is cancelled.", even with "I said you're all set" in it.
                self.set(c, &a.ids, State::Declined, seq, text);
                *standing = None;
            } else if (k.neg || k.full) && (names || (nothing && k.full)) {
                self.set(c, &a.ids, if k.full { State::Declined } else { State::Heard }, seq, text);
                *standing = None;
            } else if moved || (k.correction && rest_differs) {
                self.set(c, &a.ids, State::Heard, seq, text);
                self.alt(c, seq, text);
                *standing = None;
            } else if count_short || k.waitlist || fresh || k.limit {
                // Part of the party, a waitlist, payment terms, walk-ins only or closed after the yes: no booking to rely on.
                self.set(c, &a.ids, State::Heard, seq, text);
                *standing = None;
            } else if k.check {
                // "Let me check the book" after the yes: their next turn answers the plan again.
                let again = a.plan.clone();
                self.set(c, &a.ids, State::Heard, seq, text);
                *standing = None;
                *pending = Some(again);
            }
        }
        if k.hold || k.waitlist {
            if k.waitlist {
                hear(c, "waitlist", State::Heard, text, seq);
            }
            return k.deposit;
        }
        if pending.is_none() && !yes && self.outside_owner(&said) {
            // Their own offer before any full plan: "How about 19:40 tomorrow for two".
            self.alt(c, seq, text);
        }
        if let Some(p) = pending.take() {
            // The amount of payment terms is not another value of the plan.
            let rest_differs = !k.deposit && said.rest.iter().any(|n| !p.allowed.contains(n));
            let differs = rest_differs || p.other_time(&said) || self.day_differs(said.day) || wrong_ref || count_off;
            if k.full || k.neg || k.withdrawn {
                // A yes with a "but not ..." in it is no answer either way.
                let to = if k.full || !yes { State::Declined } else { State::Heard };
                self.set(c, &p.ids(), to, seq, text);
                if differs {
                    self.alt(c, seq, text);
                }
                *standing = None;
                return k.deposit;
            }
            if differs {
                self.set(c, &p.ids(), State::Heard, seq, text);
                self.alt(c, seq, text);
                return k.deposit;
            }
            if count_short || k.limit {
                // "Two adults" for two adults and a child; walk-ins only, closed that day.
                self.set(c, &p.ids(), State::Heard, seq, text);
                return k.deposit;
            }
            if self.tabled && yes {
                self.take(c, &p, Some(&said), seq, text, standing, true);
                return k.deposit;
            }
            if self.tabled && k.said_yes {
                // A maybe, an if, a question, payment terms or a bare "OK": heard, not taken.
                self.set(c, &p.ids(), State::Heard, seq, text);
            }
        }
        // They said the whole plan themselves, with their yes.
        let quote = if self.tabled { Some(text) } else { self.agreed.iter().map(String::as_str).find(|q| said_in(q, text)) };
        let Some(words) = quote else { return k.deposit };
        let yes = if self.tabled { yes } else { k.strong && !k.question && !k.hedge && !k.condition && !k.limit && !fresh && !k.withdrawn };
        if yes && !k.neg && !k.full && !wrong_ref {
            if let Some(p) = self.plan(words) {
                self.take(c, &p, None, seq, text, standing, false);
            }
        }
        k.deposit
    }

    #[allow(clippy::too_many_arguments)]
    fn take(&self, c: &mut Checklist, p: &Plan, their: Option<&Said>, seq: u64, text: &str, standing: &mut Option<Agreed>, by_ai: bool) {
        let hits = match self.settle(c, p, their) {
            Outcome::Differs => {
                self.set(c, &p.ids(), State::Heard, seq, text);
                self.alt(c, seq, text);
                return;
            }
            Outcome::Unsettled => {
                self.set(c, &p.ids(), State::Heard, seq, text);
                return;
            }
            Outcome::Off => {
                self.set(c, &p.ids(), State::Heard, seq, text);
                if by_ai {
                    let item = p.clock.as_ref().map(|(id, _)| id.clone()).or_else(|| p.fixed.first().cloned()).unwrap_or_default();
                    c.warn(AI_OUT_OF_RANGE, &item);
                }
                self.alt(c, seq, text);
                return;
            }
            Outcome::Settled(hits) => hits,
        };
        if hits.iter().any(|(id, t)| c.item(id).is_some_and(|i| i.owner.as_ref().is_some_and(|v| unsure_at(v, *t, owner_day(i))))) {
            self.set(c, &p.ids(), State::Heard, seq, text);
            return;
        }
        let proof = Proof(());
        let mut time = None;
        for (id, t) in &hits {
            let Some(item) = c.item_mut(id) else { continue };
            if item.role != Role::Request {
                continue;
            }
            let theirs = theirs_at(item, *t);
            if item.confirm(&proof) {
                c.hear(id, theirs, text, seq);
            }
            time = time.or(*t);
        }
        if let Some(id) = &self.commit {
            if c.item_mut(id).is_some_and(|i| i.confirm(&proof)) {
                c.hear(id, Val { text: text.trim().to_string(), norm: Value::Bool(true) }, text, seq);
            }
        }
        *standing = Some(Agreed { ids: p.ids(), time, said: p.said.clone(), allowed: p.allowed.clone(), plan: p.clone() });
    }

    /// The commitment and the requests named go to `to`, with their words and no value.
    fn set(&self, c: &mut Checklist, ids: &[String], to: State, seq: u64, text: &str) {
        for id in ids {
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
    if c.item_mut(id).is_some_and(|i| i.go(to)) {
        c.hear(id, Val { text: text.trim().to_string(), norm: Value::Null }, text, seq);
    }
}

/// Their value for a request they took: the owner's, or the time settled on
/// in the owner's format. Both readings of the owner's bare hour (§14.0)
/// become the one they settled on.
fn theirs_at(item: &ItemState, t: Option<(u32, u32)>) -> Val {
    let owner = item.owner.clone().unwrap_or(Val { text: String::new(), norm: Value::Null });
    let Some((h, m)) = t else { return owner };
    if local_of(&owner.norm).and_then(hm_of) == Some((h, m)) {
        return owner;
    }
    let hhmm = format!("{h:02}:{m:02}");
    // The parser's own reading of that time, checked in the shop's zone.
    let reading = owner.norm.get("readings").and_then(Value::as_array).and_then(|rs| rs.iter().find(|r| local_of(r).and_then(hm_of) == Some((h, m))));
    if let Some(r) = reading {
        return Val { text: hhmm, norm: r.clone() };
    }
    let day = owner_day(item).map(|d| d.format("%Y-%m-%d").to_string());
    let norm = match &owner.norm {
        Value::String(s) if s.contains('T') => Value::String(format!("{}T{hhmm}", &s[..s.find('T').unwrap_or(0)])),
        Value::Object(o) if o.contains_key("from") || o.contains_key("ambiguous_ampm") || o.contains_key("candidates") => {
            let tz = o.get("tz").or_else(|| o.get("from").and_then(|f| f.get("tz"))).cloned().unwrap_or(Value::Null);
            match day {
                Some(d) => serde_json::json!({"local": format!("{d}T{hhmm}"), "tz": tz}),
                None => Value::String(hhmm.clone()),
            }
        }
        Value::Object(o) if o.contains_key("local") => {
            let mut o = o.clone();
            if let Some(local) = o.get("local").and_then(Value::as_str).map(str::to_string) {
                let d = local.split('T').next().unwrap_or("").to_string();
                o.insert("local".into(), Value::String(format!("{d}T{hhmm}")));
            }
            Value::Object(o)
        }
        _ => Value::String(hhmm.clone()),
    };
    Val { text: hhmm, norm }
}

// ---------------------------------------------------------------- the model's reports

fn apply_notes(c: &mut Checklist, evs: &[Ev], lang: Lang, once: Option<&Note>) {
    // Their turns folded once, not once per report.
    let theirs: Vec<(u64, &str, String)> = evs
        .iter()
        .filter_map(|e| match e {
            Ev::Them(seq, t) => Some((*seq, t.as_str(), fold(t))),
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
    let mut notes: Vec<Note> = c.notes.iter().filter(|n| n.attempt == c.attempt).cloned().collect();
    notes.extend(once.cloned());
    let commit = c.commit_item().map(str::to_string);
    for n in &notes {
        apply_note(c, n, &theirs, &ai, commit.as_deref(), lang);
    }
}

fn apply_note(c: &mut Checklist, n: &Note, theirs: &[(u64, &str, String)], ai: &[&str], commit: Option<&str>, lang: Lang) {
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
    if words.is_empty() || is_question_kept(words) {
        return;
    }
    // Their words, said in this attempt, as an answer and not a question back.
    let parts = quote_parts(words);
    let Some((seq, part)) = theirs.iter().filter(|(_, _, f)| said_in_folded(&parts, f)).find_map(|(seq, t, _)| answer_in(words, t).map(|p| (*seq, p))) else {
        return;
    };
    if state != State::Open {
        return;
    }
    let reported = format!("{} {}", n.value, n.norm);
    let true_value = value_in(&reported, &part, lang);
    let shown = if n.value.is_empty() || !true_value { words } else { n.value.as_str() };
    match role {
        Role::Get | Role::Decide => {
            let norm = if Some(n.item.as_str()) == commit || n.norm.is_empty() || !true_value { Value::Null } else { Value::String(n.norm.clone()) };
            if c.item_mut(&n.item).is_some_and(|i| i.go(State::Heard)) {
                c.hear(&n.item, Val { text: shown.to_string(), norm }, words, seq);
            }
        }
        Role::Request => {
            let fits = within_owner(item, &n.norm, lang);
            let agrees = numbers_agree(ty, &n.norm, words, lang);
            let norm = if agrees && !n.norm.is_empty() { Value::String(n.norm.clone()) } else { Value::Null };
            if c.item_mut(&n.item).is_some_and(|i| i.go(State::Heard)) {
                c.hear(&n.item, Val { text: shown.to_string(), norm }, words, seq);
            }
            if fits == Some(false) {
                hear(c, "alt_offer", State::Heard, words, seq);
            }
        }
        Role::Give => {}
    }
}

/// Every time and number of a reported value stands in their words.
fn value_in(reported: &str, part: &str, lang: Lang) -> bool {
    let v = norm_text(reported);
    let w = norm_text(part);
    let vn = nums_at(&v, lang);
    let wn = nums_at(&w, lang);
    let (vc, vused) = clocks_of(&v, &vn, lang);
    let (wc, _) = clocks_of(&w, &wn, lang);
    let w_all = numbers(&w, lang);
    let clocks_ok = vc.iter().all(|k| wc.iter().any(|x| x.meets(k)) || (wc.is_empty() && w_all.iter().any(|n| same_hours(*n).contains(&u64::from(k.h % 24)))));
    let rest_ok = vn.iter().zip(&vused).filter(|(_, u)| !**u).all(|(n, _)| w_all.contains(&n.v));
    clocks_ok && rest_ok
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
    if norm.is_empty() || item.owner.is_none() {
        return None;
    }
    match item.ty {
        ValueType::Datetime | ValueType::Time | ValueType::TimeRange => {
            let t = hm_of(norm)?;
            let date = if norm.contains('T') { norm.get(..10) } else { None };
            let day_ok = match (date, owner_day(item)) {
                (Some(d), Some(o)) => d == o.format("%Y-%m-%d").to_string(),
                _ => true,
            };
            Some(allowed_of(item)?.allows(t) && day_ok)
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
    let low = norm_text(words);
    let said = numbers(&low, lang);
    if said.is_empty() {
        return true;
    }
    match ty {
        ValueType::Datetime | ValueType::Time | ValueType::TimeRange => {
            let Some(t) = hm_of(norm.trim()) else { return false };
            let (clocks, _) = clocks_of(&low, &nums_at(&low, lang), lang);
            if clocks.is_empty() {
                return said.iter().any(|n| same_hours(*n).contains(&u64::from(t.0)));
            }
            clocks.iter().any(|k| k.can_be(t))
        }
        _ => {
            let reported = numbers(&norm_text(norm), lang);
            !reported.is_empty() && reported.iter().all(|r| said.contains(r))
        }
    }
}

#[cfg(test)]
#[path = "false_success_tests.rs"]
mod false_success_tests;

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

    /// restaurant.book, the owner wants 16 Dec 19:00 for two, asked on the 15th.
    fn book() -> Checklist {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
        c.owner_frozen_at = "2026-12-15T09:00:00+08:00".into();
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

    /// Made on the 15th for the 16th at 19:00, called on the 16th: their
    /// "今天" is the 16th, their "明天" the 17th.
    #[test]
    fn checklist_evidence_a_call_the_next_day_reads_their_today_from_the_call() {
        let called = |c: &mut Checklist| c.set_call_at("2026-12-16T10:00:00+08:00");
        let mut c = book();
        called(&mut c);
        run(&mut c, &[ai("今天晚上七點兩位，麻煩幫我訂位"), them("好，沒問題，請問貴姓？")], zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        assert_eq!(st(&c, "time"), State::Confirmed);
        assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00");
        let mut c = book();
        called(&mut c);
        run(&mut c, &[ai("明天晚上七點兩位，麻煩幫我訂位"), them("好，沒問題，請問貴姓？")], zh());
        assert_ne!(st(&c, "time"), State::Confirmed, "the 17th is not the owner's 16th");
        // Not dialed yet: the day it was made stands, as before.
        let c = agreed("明天晚上七點兩位，麻煩幫我訂位", "好，沒問題，請問貴姓？", zh());
        assert_eq!(st(&c, "time"), State::Confirmed);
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
        // Only an acknowledgement: heard, not a yes (§14.0).
        assert_eq!(st(&agreed("明天晚上七點兩位", "好的", zh()), "accepted"), State::Heard);
        // §14.0: an acknowledgement that goes on to the next step is a yes.
        assert_eq!(st(&agreed("明天晚上七點兩位", "好的，請問貴姓", zh()), "accepted"), State::Confirmed);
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
            ai("Two people at 7 pm tomorrow, please."),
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
        assert_ne!(st(&agreed("Two people at 7 pm tomorrow please", "two at seven would that work", Lang::En), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("明日の19時に2名で予約をお願いします", "19時に2名様でよろしいでしょうか", Lang::Ja), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("내일 저녁 7시에 두 명 예약 부탁드립니다", "7시 두 분 가능할까요", Lang::Ko), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("ขอจองโต๊ะ 2 ที่ 19:00 น. ค่ะ", "2 ที่ 19:00 ได้ไหมคะ", ext("th")), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("Cho tôi đặt bàn 2 người lúc 19 giờ tối nay", "2 người lúc 19 giờ được không", ext("vi")), "accepted"), State::Confirmed);
        assert_ne!(st(&agreed("Saya mau pesan meja untuk 2 orang jam 19.00", "apakah bisa 2 orang jam 19", ext("id")), "accepted"), State::Confirmed);
        // A question about something else after the yes does not take it.
        assert_eq!(st(&agreed("Two people at 7 pm tomorrow, please.", "No problem. Could you spell your name?", Lang::En), "accepted"), State::Confirmed);
    }

    /// (language, AI's plan, a yes, a not-yes). 13 of 15 are not Chinese. The
    /// yes of ar, ru, th, hi, vi and id are the research lists' (plan §14.0):
    /// a commitment phrase, or a needs-context word with the next step.
    const LANGS: &[(&str, &str, &str, &str)] = &[
        ("zh-TW", "明天晚上七點兩位", "好，沒問題，請問貴姓", "我看一下"),
        ("zh-CN", "明天晚上七点两位", "好的，七点两位已经订好了", "先等位吧，这个时间满了"),
        ("en", "A table for two at 7 pm tomorrow, please.", "Sure, no problem. May I have your name?", "Let me check, one moment."),
        ("ja", "明日の19時に2名で予約をお願いします", "かしこまりました。19時、2名様でご予約を承りました。", "かしこまりました"),
        ("ko", "내일 저녁 7시에 두 명 예약 부탁드립니다", "네, 7시 두 분 예약해 드렸습니다", "죄송합니다, 7시는 만석입니다"),
        ("es", "Una mesa para dos a las 7 de la tarde, por favor", "Por supuesto, queda confirmada. ¿A qué nombre?", "Un momento, lo miro"),
        ("fr", "Une table pour deux à 19 heures, s'il vous plaît", "Pas de problème, votre table est réservée.", "Nous sommes complets à 19 heures"),
        ("de", "Einen Tisch für zwei Personen um 19 Uhr, bitte", "Kein Problem, der Tisch ist reserviert.", "Moment mal, ich schaue nach"),
        ("pt", "Uma mesa para duas pessoas às 19 horas", "Com certeza, está reservado.", "Estamos lotados às 19 horas"),
        ("ru", "Столик на 2 человека на 19:00, пожалуйста", "Хорошо, забронировали вам столик на 19:00, 2 человека", "К сожалению, мест нет"),
        ("vi", "Cho tôi đặt bàn 2 người lúc 19 giờ tối nay", "Dạ, đã đặt bàn cho anh rồi ạ", "Chờ một chút, để em kiểm tra"),
        ("id", "Saya mau pesan meja untuk 2 orang jam 19.00", "Bisa, reservasi anda terkonfirmasi", "Sebentar, saya cek dulu"),
        ("th", "ขอจองโต๊ะ 2 ที่ 19:00 น. ค่ะ", "ได้ค่ะ ขอทราบชื่อผู้จองด้วยค่ะ", "เต็มแล้วค่ะ ขอโทษนะคะ"),
        ("ar", "طاولة لـ ٢ أشخاص الساعة ٧ مساءً", "تمام، حجزك المؤكد", "للأسف، محجوز بالكامل"),
        ("hi", "शाम 7 बजे 2 लोगों के लिए टेबल बुक करना है", "ठीक है, confirm hai", "एक मिनट रुकिए"),
    ];

    #[test]
    fn checklist_evidence_accept_rules_in_many_languages() {
        for (code, plan, yes, not_yes) in LANGS {
            let lang = ext(code);
            let c = agreed(plan, yes, lang);
            assert_eq!(st(&c, "accepted"), State::Confirmed, "{code}: {yes}");
            assert_eq!(st(&c, "time"), State::Confirmed, "{code}: {yes}");
            assert_eq!(st(&c, "party"), State::Confirmed, "{code}: {yes}");
            assert_eq!(c.item("time").unwrap().theirs.as_ref().unwrap().norm["local"], "2026-12-16T19:00", "{code}: {yes}");
            let c = agreed(plan, not_yes, lang);
            assert_ne!(st(&c, "accepted"), State::Confirmed, "{code}: {not_yes}");
        }
        let not_chinese = LANGS.iter().filter(|l| !l.0.starts_with("zh")).count();
        assert!(not_chinese * 2 > LANGS.len());
    }

    #[test]
    fn checklist_evidence_replay_reads_the_lines_kept() {
        let mut c = book();
        let kept = [them("您好，這裡是餐廳"), ai("您好，想訂明天晚上七點兩位"), them("好，沒問題，請問貴姓"), ai("姓王")];
        let lines = numbered(&kept);
        let changes = replay(&mut c, &lines, zh());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        assert!(changes.iter().any(|ch| ch.item == "accepted" && ch.from == State::Open && ch.to == State::Confirmed));
        // Read again: nothing moves.
        assert!(replay(&mut c, &lines, zh()).is_empty());
        // A later read that lost the words keeps what was there.
        assert!(replay(&mut c, &[], zh()).is_empty());
        assert_eq!(st(&c, "accepted"), State::Confirmed);
        // The words of their last turn arriving late change the answer.
        let mut late = kept.to_vec();
        late.push(them("啊不好意思，七點已經客滿了"));
        replay(&mut c, &numbered(&late), zh());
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
        // A bare "好的": heard, not cancelled (§14.0).
        run(&mut c, &[ai("我要取消訂位，訂位代號 AB123"), them("好的"), ai("謝謝")], zh());
        assert_eq!(st(&c, "cancel_ok"), State::Heard);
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
        // Italian has no question list here: only their own full plan, with a
        // they_agreed report on the commitment pointing at it, and a
        // commitment phrase of the language in it.
        let it = ext("it");
        let lines = numbered(&[
            ai("Un tavolo per 2 alle 19, per favore"),
            them("Va bene"),
            ai("Quindi 2 persone alle 19?"),
            them("Sì, 2 persone alle 19, confermato"),
            ai("Grazie"),
            them("Sì, 2 persone alle 19, è prenotato"),
        ]);
        let mut c = book();
        replay_lines(&mut c, &lines, it);
        assert_eq!(st(&c, "accepted"), State::Open);
        note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "Va bene"}), &lines, it);
        assert_eq!(st(&c, "accepted"), State::Heard, "a yes without the plan in it");
        note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "2 persone alle 19, confermato"}), &lines, it);
        assert_eq!(st(&c, "accepted"), State::Heard, "no commitment phrase of the language");
        note(&mut c, 1, &json!({"item": "accepted", "event": "they_agreed", "their_words": "2 persone alle 19, è prenotato"}), &lines, it);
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
        assert_eq!(n("halb acht", Lang::De), [7, 30]);
    }

    #[test]
    fn checklist_evidence_times_carry_their_part_of_the_day() {
        let times = |s: &str, lang: Lang| {
            let low = norm_text(s);
            clocks_of(&low, &nums_at(&low, lang), lang).0.iter().map(Clock::times).collect::<Vec<_>>()
        };
        assert_eq!(times("明天早上七點兩位", zh()), [vec![(7, 0)]]);
        assert_eq!(times("明天晚上七點兩位", zh()), [vec![(19, 0)]]);
        assert_eq!(times("七點兩位", zh()), [vec![(7, 0), (19, 0)]]);
        assert_eq!(times("早上七點或晚上七點", zh()), [vec![(7, 0)], vec![(19, 0)]]);
        assert_eq!(times("七點半", zh()), [vec![(7, 30), (19, 30)]]);
        assert_eq!(times("19:02", zh()), [vec![(19, 2)]]);
        assert_eq!(times("七點十分", zh()), [vec![(7, 10), (19, 10)]]);
        assert_eq!(times("7시 두 분", Lang::Ko), [vec![(7, 0), (19, 0)]]);
        assert_eq!(times("7시 30분", Lang::Ko), [vec![(7, 30), (19, 30)]]);
        assert_eq!(times("a las 7 de la tarde", Lang::Es), [vec![(19, 0)]]);
        assert_eq!(times("um halb acht", Lang::De), [vec![(7, 30), (19, 30)]]);
        assert_eq!(times("um 7 am Abend", Lang::De), [vec![(19, 0)]]);
        assert_eq!(times("at 7 pm", Lang::En), [vec![(19, 0)]]);
        assert_eq!(times("jam 7 malam", ext("id")), [vec![(19, 0)]]);
        assert_eq!(times("शाम 7 बजे", ext("hi")), [vec![(19, 0)]]);
        assert_eq!(times("الساعة ٧ مساءً", ext("ar")), [vec![(19, 0)]]);
        assert_eq!(times("2 ที่ 19:00 น.", ext("th")), [vec![(19, 0)]]);
        assert!(times("una mesa para dos", Lang::Es).is_empty());
    }
}
