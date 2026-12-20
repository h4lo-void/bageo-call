// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A chat reply to a checklist card, split into the items the card asked.
//!
//! One line can fill several items ("7點 2位" fills time and party). Several
//! lines follow the question order and are not reshuffled. What does not fit
//! stays in [Filled::left_over] and is not written into a missing item: a note
//! does not clear a required question. The chat never takes an address, a
//! birthday or an id number: nothing here reads them.
//!
//! A value is the words the owner wrote for it, cut from the line as one run of
//! neighbouring words ("明天 晚上 7點", "오후 7시", "7:00 pm", "2 people"). Words
//! that change nothing about the value stay in the note.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::locale::Lang;

use super::parse::{digit, parse_value, Destination};
use super::{spec, SpecId, ValueType};

/// What a reply filled, and the words that did not fit an item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filled {
    /// Item id to the owner's words for that item. Not a note.
    pub answers: BTreeMap<String, String>,
    /// Details from the card's "can also add" line, written as `label: detail`.
    /// Leaving them out never holds the call back.
    pub extra: BTreeMap<String, String>,
    /// Words that fit no item. A note. It does not fill a missing item.
    pub left_over: String,
}

/// An item the card named, under the label the owner saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub id: String,
    pub label: String,
}

/// Two clock readings for one hour that had no morning or evening mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub item: String,
    pub candidates: Vec<String>,
}

/// Marks that end a clause. A value never spans one.
const SEPARATORS: &[char] = &[',', '，', '、', ';', '；', '。', '!', '！', '?', '？', '،', '؛'];
/// The most words a value starts from, and the most it grows to.
const CORE_MAX: usize = 3;
const SPAN_MAX: usize = 5;

/// Fill `missing` (item ids, in the order the card asked) from `text`.
pub fn parse_reply(text: &str, missing: &[String], lang: Lang) -> Filled {
    parse_at(text, missing, &[], lang, &default_dest())
}

/// [parse_reply] with clock choices, the called number's clock, the labels of
/// the items asked and the details the card offered. Those are taken when
/// written as `label: detail`: an asked item (`asked`) fills that item, an
/// offered one (`optional`) goes to [Filled::extra]. A plain note is never read
/// as either.
#[allow(clippy::too_many_arguments)]
pub fn parse_reply_for(
    text: &str,
    missing: &[String],
    choices: &[Choice],
    asked: &[Offered],
    optional: &[Offered],
    lang: Lang,
    number: &str,
    home: &str,
) -> Filled {
    let clock = crate::errands::CallClock::for_number(number, home);
    let dest = Destination::from_clock(&clock, number, home);
    let text = without_markers(text);
    let wanted = wanted_of(missing, choices);
    let cut_here = |tail: &str| finds_structured(tail, &wanted, lang, &dest);
    let accept_named = |id: &str, value: &str| match type_of(id) {
        Some(ty) if structured(ty) => fits(ty, value, lang, &dest),
        Some(_) => !value.trim().is_empty(),
        None => false,
    };
    let (rest, named) = take_labeled(&text, asked, &cut_here, &accept_named);
    let (rest, extra) = take_labeled(&rest, optional, &cut_here, &|_, _| true);
    let still: Vec<String> = missing.iter().filter(|id| !named.contains_key(*id)).cloned().collect();
    let mut filled = parse_at(&rest, &still, choices, lang, &dest);
    filled.answers.extend(named);
    filled.extra = extra;
    filled
}

/// Lines, or the tail of a line, written as `label: detail`. What comes before a
/// label stays in the reply. The detail ends at the next label, or at a clause
/// mark when what follows it reads as an answer (`cut_here`). A label with
/// nothing after it is dropped.
fn take_labeled(
    text: &str,
    offered: &[Offered],
    cut_here: &dyn Fn(&str) -> bool,
    accept: &dyn Fn(&str, &str) -> bool,
) -> (String, BTreeMap<String, String>) {
    let mut found = BTreeMap::new();
    let mut labels: Vec<&Offered> = offered.iter().filter(|o| !o.label.trim().is_empty()).collect();
    if labels.is_empty() {
        return (text.to_string(), found);
    }
    labels.sort_by_key(|o| std::cmp::Reverse(o.label.trim().chars().count()));
    let edge = |c: char| c.is_whitespace() || SEPARATORS.contains(&c);
    let mut kept: Vec<String> = Vec::new();
    for line in text.lines() {
        let hits = label_hits(line, &labels);
        let Some(first) = hits.first() else {
            kept.push(line.to_string());
            continue;
        };
        let mut pieces: Vec<String> = Vec::new();
        let before = line[..first.0].trim();
        if !before.is_empty() {
            pieces.push(before.to_string());
        }
        for (k, (start, value_at, o)) in hits.iter().enumerate() {
            let stop = hits.get(k + 1).map_or(line.len(), |h| h.0);
            let (value, tail) = split_value(&line[*value_at..stop], cut_here);
            let value = value.trim_matches(edge);
            if !value.is_empty() {
                if !accept(&o.id, value) {
                    pieces.push(line[*start..stop].trim().to_string());
                    continue;
                }
                found.entry(o.id.clone()).or_insert_with(|| value.to_string());
            }
            let tail = tail.trim_matches(edge);
            if !tail.is_empty() {
                pieces.push(tail.to_string());
            }
        }
        let joined = pieces.join(" ");
        if !joined.is_empty() {
            kept.push(joined);
        }
    }
    (kept.join("\n"), found)
}

/// Every `label:` in `line`, left to right: where it starts, where its detail
/// starts, and which one it is. A label inside a word is not one.
fn label_hits<'a>(line: &str, labels: &[&'a Offered]) -> Vec<(usize, usize, &'a Offered)> {
    let idx: Vec<(usize, char)> = line.char_indices().collect();
    let cased = |c: char| c.is_lowercase() || c.is_uppercase();
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut k = 0;
    while k < idx.len() {
        let (start, ch) = idx[k];
        let inside_word = prev.is_some_and(|p| cased(p) || p.is_ascii_digit()) && cased(ch);
        if !inside_word {
            if let Some((o, used)) = labels.iter().find_map(|o| after_label(&line[start..], o.label.trim()).map(|n| (*o, n))) {
                let end = start + used;
                out.push((start, end, o));
                while k < idx.len() && idx[k].0 < end {
                    prev = Some(idx[k].1);
                    k += 1;
                }
                continue;
            }
        }
        prev = Some(ch);
        k += 1;
    }
    out
}

/// A detail and what follows it: cut at the first clause mark whose tail reads
/// as an answer, else the whole region is the detail ("peanuts, shellfish").
fn split_value<'a>(region: &'a str, cut_here: &dyn Fn(&str) -> bool) -> (&'a str, &'a str) {
    for (p, ch) in region.char_indices() {
        if SEPARATORS.contains(&ch) {
            let tail = &region[p + ch.len_utf8()..];
            if cut_here(tail) {
                return (&region[..p], tail);
            }
        }
    }
    (region, "")
}

/// Bytes of `s` taken by `label`, spaces, and one `:` or `=`, ignoring case.
fn after_label(s: &str, label: &str) -> Option<usize> {
    let mut chars = s.char_indices();
    for want in label.chars() {
        let (_, got) = chars.next()?;
        if !got.to_lowercase().eq(want.to_lowercase()) {
            return None;
        }
    }
    for (i, ch) in chars {
        if ch.is_whitespace() {
            continue;
        }
        return matches!(ch, ':' | '：' | '=' | '＝').then_some(i + ch.len_utf8());
    }
    None
}

/// `text` without any `{"set": true}` object in it, wherever it sits in a line.
fn without_markers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}').map(|i| open + i + 1) else { break };
        if hidden_marker(&rest[open..close]) {
            out.push_str(&rest[..open]);
            rest = &rest[close..];
        } else {
            out.push_str(&rest[..open + 1]);
            rest = &rest[open + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn parse_at(text: &str, missing: &[String], choices: &[Choice], lang: Lang, dest: &Destination) -> Filled {
    let text = without_markers(text);
    if let Some(picked) = pick_choice(&text, choices) {
        let mut answers = BTreeMap::new();
        answers.insert(picked.0, picked.1);
        return Filled { answers, ..Filled::default() };
    }
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.len() >= 2 {
        return fill_lines(&lines, missing, choices, lang, dest);
    }
    fill_line(lines.first().copied().unwrap_or(""), missing, choices, lang, dest)
}

fn default_dest() -> Destination {
    let number = "+886212345678";
    let clock = crate::errands::CallClock::for_number(number, "tw");
    Destination::from_clock(&clock, number, "tw")
}

fn type_of(id: &str) -> Option<ValueType> {
    static MAP: LazyLock<BTreeMap<String, ValueType>> = LazyLock::new(|| {
        let mut map = BTreeMap::new();
        for (place, action) in bageo_packs::errand_spec::spec_ids() {
            let Some(resolved) = spec(SpecId { place, action }) else { continue };
            for item in resolved.items {
                map.entry(item.id).or_insert(item.ty);
            }
        }
        map
    });
    MAP.get(id).copied()
}

fn structured(ty: ValueType) -> bool {
    !matches!(ty, ValueType::Name | ValueType::Text | ValueType::Choice | ValueType::Address | ValueType::Place)
}

fn fits(ty: ValueType, text: &str, lang: Lang, dest: &Destination) -> bool {
    let text = text.trim();
    if text.is_empty() {
        return false;
    }
    !parse_value(ty, text, lang, dest).norm.is_null()
}

/// The structured items to look for: the missing ones in the card's order, then
/// the clock items of a choice that are not asked.
fn wanted_of(missing: &[String], choices: &[Choice]) -> Vec<(String, ValueType)> {
    let mut out: Vec<(String, ValueType)> = Vec::new();
    for id in missing.iter().chain(choices.iter().map(|c| &c.item)) {
        let Some(ty) = type_of(id).filter(|ty| structured(*ty)) else { continue };
        if !out.iter().any(|(seen, _)| seen == id) {
            out.push((id.clone(), ty));
        }
    }
    out
}

fn finds_structured(text: &str, wanted: &[(String, ValueType)], lang: Lang, dest: &Destination) -> bool {
    let mut block = Block::new(text);
    wanted.iter().any(|(_, ty)| block.take(*ty, &[], false, lang, dest).is_some())
}

/// The API hides an address, a birthday or an id number as `{"set": true}`.
/// That object is not a value to store, note or echo.
fn hidden_marker(text: &str) -> bool {
    let t = text.trim();
    if !t.starts_with('{') {
        return false;
    }
    serde_json::from_str::<serde_json::Value>(t)
        .ok()
        .is_some_and(|v| v.get("set").and_then(serde_json::Value::as_bool) == Some(true) && v.get("text").is_none())
}

fn pick_choice(text: &str, choices: &[Choice]) -> Option<(String, String)> {
    let index = match text.trim() {
        "1" | "１" => 0,
        "2" | "２" => 1,
        _ => return None,
    };
    choices.iter().find_map(|c| {
        let value = c.candidates.get(index)?;
        (!hidden_marker(value)).then(|| (c.item.clone(), value.clone()))
    })
}

/// A number that stands alone as the answer to a question about how many.
fn bare_number(text: &str) -> bool {
    let cs: Vec<char> = text.trim().chars().collect();
    if cs.is_empty() || cs.len() > 2 {
        return false;
    }
    if cs.iter().all(|c| digit(*c).is_some()) {
        return cs.iter().fold(0u32, |n, c| n * 10 + digit(*c).unwrap_or(0)) >= 1;
    }
    cs.len() == 1 && "一二兩两三四五六七八九十".contains(cs[0])
}

fn trim_edges(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || SEPARATORS.contains(&c))
}

/// One line per question, in the card's order. A line answers its own question
/// only; what does not fit stays in the note.
fn fill_lines(lines: &[&str], missing: &[String], choices: &[Choice], lang: Lang, dest: &Destination) -> Filled {
    let mut answers = BTreeMap::new();
    let mut blocks: Vec<Block> = lines.iter().map(|l| Block::new(l)).collect();
    for (i, block) in blocks.iter_mut().enumerate() {
        let Some(id) = missing.get(i) else { continue };
        match type_of(id) {
            Some(ty) if structured(ty) => {
                if let Some(text) = block.take(ty, &[], true, lang, dest) {
                    answers.insert(id.clone(), text);
                }
            }
            Some(_) => {
                let text = trim_edges(block.line);
                if !text.is_empty() {
                    answers.insert(id.clone(), text.to_string());
                    block.mark_all();
                }
            }
            None => {}
        }
    }
    for (id, ty) in wanted_of(&[], choices) {
        if answers.contains_key(&id) {
            continue;
        }
        if let Some(text) = blocks.iter_mut().find_map(|b| b.take(ty, &[], false, lang, dest)) {
            answers.insert(id, text);
        }
    }
    let left: Vec<String> = blocks.iter().map(Block::rest).filter(|s| !s.is_empty()).collect();
    Filled { answers, left_over: left.join("\n"), ..Filled::default() }
}

/// One line: each structured item takes the run of words that reads as it. A
/// name or another plain answer is taken only when it is the one thing asked
/// (the whole line), or when it is plainly a name (Mr. X, 姓X, X先生).
fn fill_line(line: &str, missing: &[String], choices: &[Choice], lang: Lang, dest: &Destination) -> Filled {
    let mut block = Block::new(line);
    let mut answers = BTreeMap::new();
    let wanted = wanted_of(missing, choices);
    let lone = missing.len() == 1;
    for (k, (id, ty)) in wanted.iter().enumerate() {
        if answers.contains_key(id) {
            continue;
        }
        let others: Vec<ValueType> = wanted.iter().enumerate().filter(|(m, (other, _))| *m != k && !answers.contains_key(other)).map(|(_, (_, t))| *t).collect();
        let bare = lone && missing.first() == Some(id);
        if let Some(text) = block.take(*ty, &others, bare, lang, dest) {
            answers.insert(id.clone(), text);
        }
    }
    if lone {
        let id = &missing[0];
        if let Some(ty) = type_of(id).filter(|ty| !structured(*ty)) {
            if let Some(text) = block.whole_line(ty) {
                answers.insert(id.clone(), text);
            }
        }
    } else {
        for id in missing {
            if answers.contains_key(id) || type_of(id) != Some(ValueType::Name) {
                continue;
            }
            if let Some(text) = block.name_fragment() {
                answers.insert(id.clone(), text);
            }
        }
    }
    Filled { answers, left_over: block.rest(), ..Filled::default() }
}

#[derive(Clone, Copy)]
struct Tok {
    start: usize,
    end: usize,
    /// Which clause it is in. A value never spans two.
    seg: usize,
    used: bool,
}

/// A line as words with their place in it, so a value is cut from the line as
/// written and what is left over keeps its own spacing.
struct Block<'a> {
    line: &'a str,
    toks: Vec<Tok>,
}

impl<'a> Block<'a> {
    fn new(line: &'a str) -> Self {
        let mut toks = Vec::new();
        let mut seg = 0;
        let mut piece: Option<usize> = None;
        for (i, ch) in line.char_indices() {
            let sep = SEPARATORS.contains(&ch);
            if ch.is_whitespace() || sep {
                if let Some(s) = piece.take() {
                    push_units(line, s, i, seg, &mut toks);
                }
                if sep {
                    seg += 1;
                }
            } else if piece.is_none() {
                piece = Some(i);
            }
        }
        if let Some(s) = piece {
            push_units(line, s, line.len(), seg, &mut toks);
        }
        Self { line, toks }
    }

    fn text(&self, i: usize, j: usize) -> &'a str {
        &self.line[self.toks[i].start..self.toks[j].end]
    }

    fn free(&self, i: usize, j: usize) -> bool {
        self.toks[i].seg == self.toks[j].seg && self.toks[i..=j].iter().all(|t| !t.used)
    }

    fn mark(&mut self, i: usize, j: usize) {
        for t in &mut self.toks[i..=j] {
            t.used = true;
        }
    }

    fn mark_all(&mut self) {
        for t in &mut self.toks {
            t.used = true;
        }
    }

    fn untouched(&self) -> bool {
        self.toks.iter().all(|t| !t.used)
    }

    /// What nothing took. The line as written when nothing was taken.
    fn rest(&self) -> String {
        if self.untouched() {
            return self.line.trim().to_string();
        }
        let n = self.toks.len();
        let mut parts = Vec::new();
        let mut i = 0;
        while i < n {
            if self.toks[i].used {
                i += 1;
                continue;
            }
            let mut j = i;
            while j + 1 < n && !self.toks[j + 1].used && self.toks[j + 1].seg == self.toks[i].seg {
                j += 1;
            }
            parts.push(self.text(i, j).to_string());
            i = j + 1;
        }
        parts.join(" ")
    }

    /// The shortest run of words that reads as `ty`, grown by the neighbouring
    /// words that change what it reads as (a part of the day, a day, am/pm) and
    /// are not themselves another asked value. None when no run reads as `ty`.
    fn take(&mut self, ty: ValueType, others: &[ValueType], bare_party: bool, lang: Lang, dest: &Destination) -> Option<String> {
        let n = self.toks.len();
        let reads = |text: &str| fits(ty, text, lang, dest) || (bare_party && ty == ValueType::Party && bare_number(text));
        let mut core = None;
        'find: for len in 1..=CORE_MAX {
            for i in 0..n {
                if i + len > n {
                    break;
                }
                let j = i + len - 1;
                if self.free(i, j) && reads(self.text(i, j)) {
                    core = Some((i, j));
                    break 'find;
                }
            }
        }
        let (mut i, mut j) = core?;
        let norm = |text: &str| parse_value(ty, text, lang, dest).norm;
        for _ in 1..SPAN_MAX {
            let current = norm(self.text(i, j));
            let mut options = Vec::new();
            if i > 0 {
                options.push((i - 1, j, i - 1));
            }
            if j + 1 < n {
                options.push((i, j + 1, j + 1));
            }
            let grown = options.into_iter().find(|(a, b, added)| {
                if !self.free(*a, *b) || others.iter().any(|o| fits(*o, self.text(*added, *added), lang, dest)) {
                    return false;
                }
                let next = norm(self.text(*a, *b));
                !next.is_null() && next != current
            });
            match grown {
                Some((a, b, _)) => {
                    i = a;
                    j = b;
                }
                None => break,
            }
        }
        self.mark(i, j);
        Some(self.text(i, j).to_string())
    }

    /// The whole line as the one plain answer that was asked. A name is one
    /// clause with no digit in it: a sentence is a note.
    fn whole_line(&mut self, ty: ValueType) -> Option<String> {
        if !self.untouched() || self.toks.is_empty() {
            return None;
        }
        let text = trim_edges(self.line);
        if text.is_empty() {
            return None;
        }
        let one_clause = self.toks.first().map(|t| t.seg) == self.toks.last().map(|t| t.seg);
        if ty == ValueType::Name && (!one_clause || text.chars().any(|c| digit(c).is_some())) {
            return None;
        }
        self.mark_all();
        Some(text.to_string())
    }

    /// A name the owner said as one: "Mr. Lee", "姓王", "王先生", "田中様".
    fn name_fragment(&mut self) -> Option<String> {
        const TITLES: &[&str] = &["mr", "mrs", "ms", "miss", "mx", "dr", "sr", "sra", "srta", "mme", "mlle", "herr", "frau"];
        const SUFFIXES: &[&str] = &["先生", "小姐", "女士", "太太", "様", "さん", "님", "씨"];
        let n = self.toks.len();
        for i in 0..n {
            if self.toks[i].used {
                continue;
            }
            let word = self.text(i, i);
            let len = word.chars().count();
            let honorific = SUFFIXES.iter().any(|s| word.ends_with(s) && len > s.chars().count());
            let family = (word.starts_with('姓') && !word.starts_with("姓名") && (2..=4).contains(&len)) || (word.starts_with("我姓") && (3..=5).contains(&len));
            if honorific || family {
                self.mark(i, i);
                return Some(word.to_string());
            }
            let bare = word.trim_end_matches('.').to_lowercase();
            let titled = TITLES.contains(&bare.as_str()) || word == "M.";
            if titled && i + 1 < n && self.free(i, i + 1) {
                let mut j = i + 1;
                let capital = |t: &str| t.chars().next().is_some_and(char::is_uppercase);
                if j + 1 < n && self.free(i, j + 1) && capital(self.text(j + 1, j + 1)) && capital(self.text(j, j)) {
                    j += 1;
                }
                self.mark(i, j);
                return Some(self.text(i, j).to_string());
            }
        }
        None
    }
}

fn push_units(line: &str, s: usize, e: usize, seg: usize, out: &mut Vec<Tok>) {
    let chars: Vec<(usize, char)> = line[s..e].char_indices().map(|(i, c)| (s + i, c)).collect();
    let plain: Vec<char> = chars.iter().map(|(_, c)| *c).collect();
    let mut start = s;
    for (i, (at, ch)) in chars.iter().enumerate() {
        if cuts_after(&plain, i) {
            let end = at + ch.len_utf8();
            out.push(Tok { start, end, seg, used: false });
            start = end;
        }
    }
    if start < e {
        out.push(Tok { start, end: e, seg, used: false });
    }
}

fn cuts_after(chars: &[char], i: usize) -> bool {
    let unit = matches!(chars[i], '點' | '点' | '時' | '时' | '시' | '位' | '名' | '명' | '인');
    if unit {
        let Some(next) = chars.get(i + 1).copied() else { return false };
        if next == '份' {
            return false;
        }
        return digit(next).is_some() || next.is_alphabetic() || (next as u32) > 0x2E80;
    }
    // "19:002คน": a clock has two minute digits, so a digit after them starts the next word.
    i >= 3
        && matches!(chars[i - 2], ':' | '：')
        && digit(chars[i - 3]).is_some()
        && digit(chars[i - 1]).is_some()
        && digit(chars[i]).is_some()
        && chars.get(i + 1).copied().and_then(digit).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    fn got(filled: &Filled, id: &str) -> String {
        filled.answers.get(id).cloned().unwrap_or_default()
    }

    fn offered(rows: &[(&str, &str)]) -> Vec<Offered> {
        rows.iter().map(|(id, label)| Offered { id: (*id).into(), label: (*label).into() }).collect()
    }

    fn reply(text: &str, missing: &[&str], optional: &[Offered], lang: Lang) -> Filled {
        parse_reply_for(text, &ids(missing), &[], &[], optional, lang, "+886212345678", "tw")
    }

    fn norm_of(text: &str, lang: Lang) -> serde_json::Value {
        parse_value(ValueType::Datetime, text, lang, &default_dest()).norm
    }

    #[test]
    fn checklist_reply_nine_languages_each_get_a_sentence() {
        // Each line is written the way people write it, part of the day included.
        // The stored words must keep the part of the day: they are what 19:00 is read from.
        let lines = [
            (Lang::ZhTw, "晚上 7點", "晚上 7點"),
            (Lang::ZhCn, "晚上 7点", "晚上 7点"),
            (Lang::En, "7:00 pm", "7:00 pm"),
            (Lang::Ja, "午後7時", "午後7時"),
            (Lang::Ko, "오후 7시", "오후 7시"),
            (Lang::Es, "7pm", "7pm"),
            (Lang::Fr, "19h", "19h"),
            (Lang::De, "19 Uhr", "19 Uhr"),
            (Lang::Pt, "19h", "19h"),
        ];
        for (lang, line, want) in lines {
            let filled = parse_reply(line, &ids(&["time"]), lang);
            assert_eq!(got(&filled, "time"), want, "{lang:?} {line}: {filled:?}");
            assert!(filled.left_over.is_empty(), "{lang:?} {line}: {}", filled.left_over);
        }
    }

    #[test]
    fn checklist_reply_part_of_the_day_and_the_day_stay_in_the_value() {
        let local = |v: &serde_json::Value| v["local"].as_str().unwrap_or("").to_string();
        let missing = ids(&["time"]);
        for (lang, line) in [
            (Lang::Ko, "오후 7시"),
            (Lang::ZhTw, "晚上 7點"),
            (Lang::ZhTw, "明天 7點"),
            (Lang::ZhTw, "明天 晚上 7點"),
            (Lang::En, "7:00 pm"),
            (Lang::En, "tomorrow 7pm"),
            (Lang::En, "tomorrow 7:00 pm"),
        ] {
            let filled = parse_reply(line, &missing, lang);
            assert_eq!(got(&filled, "time"), line, "{lang:?} {line}: {filled:?}");
            assert!(filled.left_over.is_empty(), "{lang:?} {line}: {filled:?}");
        }
        let evening = parse_reply("晚上 7點", &missing, Lang::ZhTw);
        assert!(local(&norm_of(&got(&evening, "time"), Lang::ZhTw)).ends_with("19:00"), "{evening:?}");
        let ko = parse_reply("오후 7시", &missing, Lang::Ko);
        assert!(local(&norm_of(&got(&ko, "time"), Lang::Ko)).ends_with("19:00"), "{ko:?}");
        let pm = parse_reply("7:00 pm", &missing, Lang::En);
        assert!(local(&norm_of(&got(&pm, "time"), Lang::En)).ends_with("19:00"), "{pm:?}");
        let tomorrow = parse_reply("明天 7點", &missing, Lang::ZhTw);
        let today = parse_reply("7點", &missing, Lang::ZhTw);
        assert_ne!(norm_of(&got(&tomorrow, "time"), Lang::ZhTw), norm_of(&got(&today, "time"), Lang::ZhTw));
    }

    #[test]
    fn checklist_reply_other_languages_keep_the_day_word() {
        let ar = parse_reply("غدا 19:00", &ids(&["time"]), Lang::En);
        assert_eq!(got(&ar, "time"), "غدا 19:00", "{ar:?}");
        assert!(ar.left_over.is_empty(), "{ar:?}");
        let th = parse_reply("พรุ่งนี้ 19:00", &ids(&["time"]), Lang::En);
        assert_eq!(got(&th, "time"), "พรุ่งนี้ 19:00", "{th:?}");
        assert!(th.left_over.is_empty(), "{th:?}");
    }

    #[test]
    fn checklist_reply_one_line_fills_time_and_party() {
        let filled = parse_reply("7點 2位", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!(got(&filled, "time"), "7點");
        assert_eq!(got(&filled, "party"), "2位");
        assert!(filled.left_over.is_empty(), "{}", filled.left_over);
        let tight = parse_reply("7點2位", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!((got(&tight, "time").as_str(), got(&tight, "party").as_str()), ("7點", "2位"), "{tight:?}");
    }

    #[test]
    fn checklist_reply_clauses_are_cut_at_the_marks_and_values_do_not_swallow_the_note() {
        let missing = ids(&["time", "party"]);
        let two = parse_reply("7pm 2 people", &missing, Lang::En);
        assert_eq!((got(&two, "time").as_str(), got(&two, "party").as_str()), ("7pm", "2 people"), "EN_TWO {two:?}");
        assert!(two.left_over.is_empty(), "{two:?}");
        let combo = parse_reply("7pm, 2 people, please window seat", &missing, Lang::En);
        assert_eq!((got(&combo, "time").as_str(), got(&combo, "party").as_str()), ("7pm", "2 people"), "EN_COMBO {combo:?}");
        assert_eq!(combo.left_over, "please window seat", "{combo:?}");
        let zh = parse_reply("七點兩位，姓王，請靠窗", &ids(&["time", "party", "name"]), Lang::ZhTw);
        assert_eq!(got(&zh, "time"), "七點", "ZH_COMBO_3 {zh:?}");
        assert_eq!(got(&zh, "party"), "兩位", "ZH_COMBO_3 {zh:?}");
        assert_eq!(got(&zh, "name"), "姓王", "ZH_COMBO_3 {zh:?}");
        assert_eq!(zh.left_over, "請靠窗", "ZH_COMBO_3 {zh:?}");
        let no_name = parse_reply("七點兩位，姓王，請靠窗", &missing, Lang::ZhTw);
        assert_eq!(no_name.left_over, "姓王 請靠窗", "no leading mark: {no_name:?}");
    }

    #[test]
    fn checklist_reply_thai_clock_and_party_without_a_space() {
        let missing = ids(&["time", "party"]);
        let tight = parse_reply("19:002คน", &missing, Lang::En);
        assert_eq!(got(&tight, "time"), "19:00", "TH_NOSPACE_TIMEPARTY {tight:?}");
        assert!(!tight.left_over.contains("19:00"), "{tight:?}");
        let spaced = parse_reply("พรุ่งนี้19:00", &ids(&["time"]), Lang::En);
        assert!(spaced.answers.contains_key("time"), "{spaced:?}");
    }

    #[test]
    fn checklist_reply_lines_follow_question_order() {
        let filled = parse_reply("7點\n2位", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!(got(&filled, "time"), "7點");
        assert_eq!(got(&filled, "party"), "2位");
        // A swapped pair is not reordered to match the types.
        let swapped = parse_reply("2位\n7點", &ids(&["time", "party"]), Lang::ZhTw);
        assert!(!swapped.answers.contains_key("time"), "{swapped:?}");
        assert!(!swapped.answers.contains_key("party"), "{swapped:?}");
        assert!(swapped.left_over.contains('2') && swapped.left_over.contains('7'), "{}", swapped.left_over);
        let note = parse_reply("明天 晚上 7點 靠窗\n2", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!(got(&note, "time"), "明天 晚上 7點", "{note:?}");
        assert_eq!(got(&note, "party"), "2", "a bare number answers a question about how many: {note:?}");
        assert_eq!(note.left_over, "靠窗", "{note:?}");
    }

    #[test]
    fn checklist_reply_what_does_not_fit_stays_in_the_note() {
        let filled = parse_reply("靠窗", &ids(&["time", "party"]), Lang::ZhTw);
        assert!(filled.answers.is_empty(), "{filled:?}");
        assert_eq!(filled.left_over, "靠窗");
        let mixed = parse_reply("7點 靠窗", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!(got(&mixed, "time"), "7點", "{mixed:?}");
        assert!(!mixed.answers.contains_key("party"), "{mixed:?}");
        assert_eq!(mixed.left_over, "靠窗");
    }

    #[test]
    fn checklist_reply_a_note_does_not_fill_a_missing_item() {
        let filled = parse_reply("請靠窗，謝謝", &ids(&["time", "party"]), Lang::ZhTw);
        assert!(!filled.answers.contains_key("time"));
        assert!(!filled.answers.contains_key("party"));
        assert_eq!(filled.left_over, "請靠窗，謝謝", "a note keeps its own words");
    }

    #[test]
    fn checklist_reply_a_name_is_not_the_leftover_words() {
        // Only the name asked: the whole line is the name, a surname is not cut off.
        let full = parse_reply("John Smith", &ids(&["name"]), Lang::En);
        assert_eq!(got(&full, "name"), "John Smith", "EN_FULL_NAME {full:?}");
        assert!(full.left_over.is_empty(), "{full:?}");
        let zh = parse_reply("王小明。", &ids(&["name"]), Lang::ZhTw);
        assert_eq!(got(&zh, "name"), "王小明", "{zh:?}");
        // A sentence, or a line with a number in it, is a note.
        let sentence = parse_reply("Smith, a window seat 2", &ids(&["name"]), Lang::En);
        assert!(sentence.answers.is_empty(), "{sentence:?}");
        // Several asked: a name is taken only when it is plainly one.
        let tomorrow = parse_reply("明天 7點", &ids(&["time", "name"]), Lang::ZhTw);
        assert_eq!(got(&tomorrow, "time"), "明天 7點", "TMR_EATEN_BY_NAME {tomorrow:?}");
        assert!(!tomorrow.answers.contains_key("name"), "{tomorrow:?}");
        let plain = parse_reply("靠窗", &ids(&["time", "name"]), Lang::ZhTw);
        assert!(plain.answers.is_empty() && plain.left_over == "靠窗", "NOTE_EATEN_BY_NAME {plain:?}");
        let sir = parse_reply("7pm Mr. Smith window seat", &ids(&["time", "name"]), Lang::En);
        assert_eq!((got(&sir, "time").as_str(), got(&sir, "name").as_str()), ("7pm", "Mr. Smith"), "{sir:?}");
        assert_eq!(sir.left_over, "window seat", "{sir:?}");
        let mr = parse_reply("王先生 七點", &ids(&["time", "name"]), Lang::ZhTw);
        assert_eq!((got(&mr, "time").as_str(), got(&mr, "name").as_str()), ("七點", "王先生"), "{mr:?}");
    }

    #[test]
    fn checklist_reply_a_bare_number_answers_how_many() {
        let party = parse_reply("2", &ids(&["party"]), Lang::En);
        assert_eq!(got(&party, "party"), "2", "BARE2_PARTY {party:?}");
        assert!(party.left_over.is_empty(), "{party:?}");
        // With other questions open a lone number is not guessed.
        let two_asked = parse_reply("2", &ids(&["time", "party"]), Lang::En);
        assert!(two_asked.answers.is_empty() && two_asked.left_over == "2", "{two_asked:?}");
        let other = parse_reply("2", &ids(&["time"]), Lang::En);
        assert!(other.answers.is_empty(), "{other:?}");
    }

    #[test]
    fn checklist_reply_time_choices_one_or_two_or_a_time() {
        let choices = vec![Choice { item: "time".into(), candidates: vec!["07:00".into(), "19:00".into()] }];
        let one = parse_reply_for("1", &ids(&["time"]), &choices, &[], &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&one, "time"), "07:00");
        assert!(one.left_over.is_empty());
        let two = parse_reply_for("２", &[], &choices, &[], &[], Lang::En, "+886212345678", "tw");
        assert_eq!(got(&two, "time"), "19:00");
        let said = parse_reply_for("晚上7點", &ids(&["time"]), &choices, &[], &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&said, "time"), "晚上7點");
        let spaced = parse_reply_for("晚上 7點 靠窗", &[], &choices, &[], &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&spaced, "time"), "晚上 7點", "{spaced:?}");
        assert_eq!(spaced.left_over, "靠窗", "{spaced:?}");
    }

    #[test]
    fn checklist_reply_nothing_here_reads_an_address_a_birthday_or_an_id() {
        let secret = "SYNTH-ADDR-9K2";
        for line in [format!("Address: {secret}"), format!("地址：{secret}"), format!("證件號：{secret}"), format!("生日：1991-03-04\n{secret}"), "地址：SYNTH-ADDR-1 生日：1990-01-02".to_string()] {
            let filled = parse_reply_for(&line, &ids(&["time"]), &[], &[], &[], Lang::En, "+886212345678", "tw");
            assert!(filled.answers.is_empty() && filled.extra.is_empty(), "{line}: {filled:?}");
        }
    }

    #[test]
    fn checklist_reply_optional_fills_by_label_and_never_holds_the_call() {
        let more = offered(&[("seating_pref", "Seating preference"), ("allergy", "Allergies")]);
        let line = reply("7pm seating preference: by the window", &["time"], &more, Lang::En);
        assert_eq!(got(&line, "time"), "7pm", "{line:?}");
        assert_eq!(line.extra.get("seating_pref").map(String::as_str), Some("by the window"), "{line:?}");
        assert!(line.left_over.is_empty(), "{}", line.left_over);
        let lines = reply("7pm\nALLERGIES = peanuts", &["time"], &more, Lang::En);
        assert!(lines.answers.contains_key("time"), "{lines:?}");
        assert_eq!(lines.extra.get("allergy").map(String::as_str), Some("peanuts"), "{lines:?}");
        let only = reply("Allergies: none", &["time"], &more, Lang::En);
        assert!(only.answers.is_empty() && only.left_over.is_empty(), "{only:?}");
        assert_eq!(only.extra.len(), 1);
    }

    #[test]
    fn checklist_reply_optional_label_can_come_first_or_share_a_line_with_another() {
        let more = offered(&[("seating_pref", "座位偏好"), ("allergy", "過敏"), ("kids", "小孩")]);
        let first = reply("座位偏好：靠窗，7點 2位", &["time", "party"], &more, Lang::ZhTw);
        assert_eq!(first.extra.get("seating_pref").map(String::as_str), Some("靠窗"), "LABEL_FIRST {first:?}");
        assert_eq!((got(&first, "time").as_str(), got(&first, "party").as_str()), ("7點", "2位"), "LABEL_FIRST {first:?}");
        assert!(first.left_over.is_empty(), "{first:?}");
        let two = reply("過敏：花生 座位偏好：靠窗", &["time"], &more, Lang::ZhTw);
        assert_eq!(two.extra.get("allergy").map(String::as_str), Some("花生"), "{two:?}");
        assert_eq!(two.extra.get("seating_pref").map(String::as_str), Some("靠窗"), "{two:?}");
        assert!(two.left_over.is_empty(), "{two:?}");
        // A list stays whole when what follows the comma is no answer.
        let list = reply("過敏：花生，蝦子", &["time"], &more, Lang::ZhTw);
        assert_eq!(list.extra.get("allergy").map(String::as_str), Some("花生，蝦子"), "{list:?}");
        // Asked items can be written the same way.
        let asked = offered(&[("name", "名字")]);
        let named = parse_reply_for("名字：王小明，七點 兩位", &ids(&["time", "party", "name"]), &[], &asked, &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&named, "name"), "王小明", "{named:?}");
        assert_eq!((got(&named, "time").as_str(), got(&named, "party").as_str()), ("七點", "兩位"), "{named:?}");
        let bad = parse_reply_for("時間：隨便", &ids(&["time"]), &[], &offered(&[("time", "時間")]), &[], Lang::ZhTw, "+886212345678", "tw");
        assert!(bad.answers.is_empty() && bad.left_over == "時間：隨便", "{bad:?}");
    }

    #[test]
    fn checklist_reply_a_hidden_marker_after_a_label_leaves_nothing_behind() {
        let more = offered(&[("allergy", "過敏")]);
        let filled = reply(r#"過敏：{"set": true}"#, &["name"], &more, Lang::ZhTw);
        assert!(filled.answers.is_empty() && filled.extra.is_empty() && filled.left_over.is_empty(), "MARKER_AFTER_LABEL {filled:?}");
        let en = offered(&[("allergy", "Allergies")]);
        let marker = reply(r#"Allergies: {"set": true}"#, &["time"], &en, Lang::En);
        assert!(marker.extra.is_empty() && marker.left_over.is_empty(), "{marker:?}");
    }

    #[test]
    fn checklist_reply_optional_label_needs_its_separator_and_a_word_edge() {
        let more = offered(&[("seating_pref", "靠窗座位"), ("allergy", "Allergies")]);
        let cjk = reply("7點靠窗座位：窗邊", &["time"], &more, Lang::ZhTw);
        assert_eq!(got(&cjk, "time"), "7點", "{cjk:?}");
        assert_eq!(cjk.extra.get("seating_pref").map(String::as_str), Some("窗邊"), "{cjk:?}");
        let bare = reply("Allergies", &["time"], &more, Lang::En);
        assert!(bare.extra.is_empty(), "{bare:?}");
        assert!(bare.left_over.contains("Allergies"), "{bare:?}");
        let inside = reply("NoAllergies: x", &["time"], &more, Lang::En);
        assert!(inside.extra.is_empty(), "{inside:?}");
    }

    #[test]
    fn checklist_reply_other_digits_still_parse() {
        let ar = parse_reply("٧點", &ids(&["time"]), Lang::ZhTw);
        assert_eq!(got(&ar, "time"), "٧點", "arabic-indic: {ar:?}");
        let hi = parse_reply("७點", &ids(&["time"]), Lang::ZhTw);
        assert_eq!(got(&hi, "time"), "७點", "devanagari: {hi:?}");
    }
}
