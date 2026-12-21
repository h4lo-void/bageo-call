// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A chat reply to a checklist card, split into the items the card asked.
//!
//! One line can fill several items ("7點 2位" fills time and party). Several
//! lines follow the question order and are not reshuffled. What does not fit
//! stays in [Filled::left_over] and is not written into a missing item: a note
//! does not clear a required question. A labelled address, birthday or id
//! number is cut out before anything else reads the line ([Filled::private]).
//! The chat may keep one when the card's popup asks for it
//! ([cut_labelled_private], [check_popup], [read_popup_text]); an MCP client's
//! card does not, and still only learns the kind.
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
    /// The kinds of private value the reply held (`address`, `birth_date`,
    /// `id_number`), in the order written. Their words were dropped: they are in
    /// no answer, no detail and no note.
    pub private: Vec<String>,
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
/// Words that join a day to its time and change nothing by themselves. A value
/// grows past at most [LINK_MAX] of them.
const LINKING: &[&str] = &["at", "on", "around", "by", "a", "las", "la", "à", "vers", "um", "gegen", "às", "as", "ao", "por", "volta", "de", "del", "le"];
const LINK_MAX: usize = 2;

/// Fill `missing` (item ids, in the order the card asked) from `text`.
pub fn parse_reply(text: &str, missing: &[String], lang: Lang) -> Filled {
    parse_reply_for(text, missing, &[], &[], &[], lang, DEFAULT_NUMBER, DEFAULT_HOME)
}

const DEFAULT_NUMBER: &str = "+886212345678";
const DEFAULT_HOME: &str = "tw";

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
    let bounds: Vec<&str> = asked.iter().chain(optional).map(|o| o.label.trim()).filter(|l| !l.is_empty()).collect();
    let (text, private) = drop_private(&text, &bounds, lang);
    let wanted = wanted_of(missing, choices);
    let cut_here = |tail: &str| finds_structured(tail, &wanted, lang, &dest);
    let starts_here = |tail: &str| starts_structured(tail, &wanted, lang, &dest);
    let accept_named = |id: &str, value: &str| match type_of(id) {
        Some(ty) if structured(ty) => fits(ty, value, lang, &dest),
        Some(_) => !value.trim().is_empty(),
        None => false,
    };
    let (rest, named, extra) = take_labeled(&text, asked, optional, &Cuts { at_mark: &cut_here, at_space: &starts_here }, &accept_named);
    let still: Vec<String> = missing.iter().filter(|id| !named.contains_key(*id)).cloned().collect();
    let mut filled = parse_at(&rest, &still, choices, lang, &dest);
    filled.answers.extend(named);
    filled.extra = extra;
    filled.private = private;
    filled
}

/// Where a labelled detail may end early: at a clause mark when what follows
/// reads as an answer anywhere in it, at a space when what follows starts with one.
struct Cuts<'a> {
    at_mark: &'a dyn Fn(&str) -> bool,
    at_space: &'a dyn Fn(&str) -> bool,
}

/// Lines, or the tail of a line, written as `label: detail`, for the items asked
/// (`asked`, to the first map) and the details offered (`optional`, to the
/// second), read in one pass so one label never swallows the next. What comes
/// before a label stays in the reply. The detail ends at the next label, or
/// where what follows reads as an answer ([Cuts]). A label with nothing after
/// it is dropped.
fn take_labeled(
    text: &str,
    asked: &[Offered],
    optional: &[Offered],
    cuts: &Cuts,
    accept: &dyn Fn(&str, &str) -> bool,
) -> (String, BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut named = BTreeMap::new();
    let mut extra = BTreeMap::new();
    let mut labels: Vec<(&Offered, bool)> =
        asked.iter().map(|o| (o, false)).chain(optional.iter().map(|o| (o, true))).filter(|(o, _)| !o.label.trim().is_empty()).collect();
    if labels.is_empty() {
        return (text.to_string(), named, extra);
    }
    labels.sort_by_key(|(o, _)| std::cmp::Reverse(o.label.trim().chars().count()));
    let words: Vec<&str> = labels.iter().map(|(o, _)| o.label.trim()).collect();
    let edge = |c: char| c.is_whitespace() || SEPARATORS.contains(&c);
    let mut kept: Vec<String> = Vec::new();
    for line in text.lines() {
        let hits = label_hits(line, &words);
        let Some(first) = hits.first() else {
            kept.push(line.to_string());
            continue;
        };
        let mut pieces: Vec<String> = Vec::new();
        let before = line[..first.0].trim();
        if !before.is_empty() {
            pieces.push(before.to_string());
        }
        for (k, (start, value_at, which)) in hits.iter().enumerate() {
            let (o, more) = labels[*which];
            let stop = hits.get(k + 1).map_or(line.len(), |h| h.0);
            // A structured item asked by its label ("時間：明天 晚上 7點") keeps its spaces.
            let spaced = more || type_of(&o.id).is_none_or(|ty| !structured(ty));
            let (value, tail) = split_value(&line[*value_at..stop], cuts, spaced);
            let value = value.trim_matches(edge);
            if !value.is_empty() {
                if more {
                    extra.entry(o.id.clone()).or_insert_with(|| value.to_string());
                } else if accept(&o.id, value) {
                    named.entry(o.id.clone()).or_insert_with(|| value.to_string());
                } else {
                    pieces.push(line[*start..stop].trim().to_string());
                    continue;
                }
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
    (kept.join("\n"), named, extra)
}

/// A letter of a script with upper and lower case: words of those scripts are
/// cut at spaces, so a label is never found inside one.
fn cased(c: char) -> bool {
    c.is_lowercase() || c.is_uppercase()
}

fn inside_word(prev: Option<char>, ch: char) -> bool {
    prev.is_some_and(|p| cased(p) || p.is_ascii_digit()) && cased(ch)
}

/// Every `label:` in `line`, left to right: where it starts, where its detail
/// starts, and which label it is (an index into `labels`). A label inside a
/// word is not one.
fn label_hits(line: &str, labels: &[&str]) -> Vec<(usize, usize, usize)> {
    let idx: Vec<(usize, char)> = line.char_indices().collect();
    let mut out = Vec::new();
    let mut prev: Option<char> = None;
    let mut k = 0;
    while k < idx.len() {
        let (start, ch) = idx[k];
        if !inside_word(prev, ch) {
            if let Some((which, used)) = labels.iter().enumerate().find_map(|(n, l)| after_label(&line[start..], l).map(|used| (n, used))) {
                let end = start + used;
                out.push((start, end, which));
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
/// as an answer, or (`spaced`) at a space whose tail starts with one; else the
/// whole region is the detail ("peanuts, shellfish").
fn split_value<'a>(region: &'a str, cuts: &Cuts, spaced: bool) -> (&'a str, &'a str) {
    let mut seen_word = false;
    for (p, ch) in region.char_indices() {
        if SEPARATORS.contains(&ch) {
            let tail = &region[p + ch.len_utf8()..];
            if (cuts.at_mark)(tail) {
                return (&region[..p], tail);
            }
        } else if ch.is_whitespace() {
            if spaced && seen_word && (cuts.at_space)(region[p..].trim_start()) {
                return (&region[..p], &region[p..]);
            }
        } else {
            seen_word = true;
        }
    }
    (region, "")
}

/// The labels an address, a birthday or an id number is written under, in the
/// nine languages, besides the owner's own word for each item.
const PRIVATE_LABELS: &[(&str, &[&str])] = &[
    (
        "address",
        &[
            "地址", "住址", "通訊地址", "通讯地址", "居住地址", "住所", "주소", "address", "home address", "dirección", "direccion", "domicilio",
            "adresse", "anschrift", "endereço", "endereco", "morada",
        ],
    ),
    (
        "birth_date",
        &[
            "生日", "出生日期", "出生年月日", "生年月日", "誕生日", "생년월일", "생일", "birthday", "date of birth", "birth date", "birthdate", "dob",
            "fecha de nacimiento", "date de naissance", "geburtsdatum", "data de nascimento",
        ],
    ),
    (
        "id_number",
        &[
            "證件號", "證件號碼", "证件号", "证件号码", "身分證", "身份證", "身分證字號", "身份證字號", "身分證號", "身分證號碼", "身份證號碼", "身份证",
            "身份证号", "身份证号码", "居留證", "居留证", "健保卡號", "保険証", "保険証番号", "証明書番号", "身分証", "マイナンバー", "個人番号", "주민등록번호",
            "주민번호", "신분증", "신분증 번호", "id number", "id no", "id card", "identity number", "identity card", "national id", "passport number",
            "social security number", "ssn", "número de documento", "documento de identidad", "dni", "nie", "numéro de pièce d'identité",
            "pièce d'identité", "carte d'identité", "ausweisnummer", "personalausweis", "número do documento", "documento de identidade", "cpf", "rg",
        ],
    ),
];

/// Short words, or words with another everyday meaning ("a domicilio" is
/// delivery), that count as a label only with a mark after them.
const PRIVATE_MARKED_ONLY: &[&str] = &["dob", "ssn", "dni", "nie", "cpf", "rg", "domicilio"];

/// Words between a label and its value that say "is": 地址是…, 住所は…, 주소는…, address is….
const PRIVATE_IS: &[&str] = &["是", "為", "为", "は", "는", "은", "이", "가", "is ", "es ", "est ", "ist ", "é "];

/// What ends a private value besides the end of the line and the next label.
const PRIVATE_END: &[char] = &['。', '！', '!', '？', '?', '；', ';'];

struct PrivateLabel {
    kind: &'static str,
    label: String,
    marked_only: bool,
}

fn private_labels(lang: Lang) -> Vec<PrivateLabel> {
    let mut out: Vec<PrivateLabel> = Vec::new();
    let own = crate::locales_store::texts(crate::locales_store::TextFile::Errand, lang);
    for &(kind, words) in PRIVATE_LABELS {
        let shown = own.get(&format!("ek_item_{kind}")).map(str::to_string).filter(|l| !l.trim().is_empty() && !l.starts_with("ek_item_"));
        for word in words.iter().map(|w| w.to_string()).chain(shown) {
            let label = word.trim().to_lowercase();
            if label.is_empty() || out.iter().any(|p| p.label == label) {
                continue;
            }
            let latin = label.chars().all(|c| c.is_ascii() || cased(c) || c == '\'' || c == ' ');
            let marked_only = PRIVATE_MARKED_ONLY.contains(&label.as_str()) || (latin && label.chars().count() < 4);
            out.push(PrivateLabel { kind, label, marked_only });
        }
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.label.chars().count()));
    out
}

/// `text` without the address, birthday or id number in it, and the kinds that
/// were there. A value starts at its label and runs to the next label, a
/// sentence end or the end of the line; a Taiwan ID number is dropped wherever it
/// stands. `bounds`: the card's other labels, where a value stops. Text with
/// none of these comes back as it was.
fn drop_private(text: &str, bounds: &[&str], lang: Lang) -> (String, Vec<String>) {
    let labels = private_labels(lang);
    let mut kinds: Vec<String> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let before = kinds.len();
        let cleaned = drop_id_numbers(&drop_labelled(line, &labels, bounds, &mut kinds), &mut kinds);
        if kinds.len() == before && cleaned == line {
            lines.push(line.to_string());
            continue;
        }
        let words: Vec<&str> = cleaned.split_whitespace().collect();
        let joined = words.join(" ");
        if !trim_edges(&joined).is_empty() {
            lines.push(joined);
        }
    }
    if kinds.is_empty() {
        return (text.to_string(), kinds);
    }
    (lines.join("\n"), kinds)
}

/// How an unlabelled reply reads against the card's popup items. The chat
/// asks when it cannot tell; it does not guess, and it does not keep a value
/// that fails its check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupRead {
    /// One item, and the words pass that item's check.
    Taken { id: String, value: String },
    /// The words were for this item, and they fail its check. Not stored.
    Bad { id: String },
    /// More than one item could take these words, or none of them reads as one.
    Unclear,
}

/// The most graphemes a value given only for this call may be. The same limit
/// the checklist path refuses with `answer_too_long` ([crate::preflight::each_time_too_long]).
const POPUP_CHARS: usize = 80;

/// `text` with each labelled address, birthday or id number, and each bare
/// Taiwan ID number, cut out, and those values in the order written. A value
/// stops at the next label, a sentence end, or the end of the line. `bounds`
/// are the card's other labels, where a value also stops. Text with none of
/// these comes back as it was.
pub fn cut_labelled_private(text: &str, bounds: &[&str], lang: Lang) -> (String, Vec<(String, String)>) {
    let labels = private_labels(lang);
    let mut hits: Vec<(String, String)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();
    let mut changed = false;
    for line in text.lines() {
        let (cut, labelled) = cut_line(line, &labels, bounds);
        let had_label = !labelled.is_empty();
        if had_label {
            changed = true;
        }
        for (kind, value) in labelled {
            let value = value.trim().to_string();
            if !value.is_empty() {
                hits.push((kind.to_string(), value));
            }
        }
        let (no_id, ids) = cut_id_numbers(&cut);
        if !ids.is_empty() {
            changed = true;
            hits.extend(ids.into_iter().map(|id| ("id_number".to_string(), id)));
        }
        if !had_label && no_id == line {
            lines.push(line.to_string());
            continue;
        }
        let words: Vec<&str> = no_id.split_whitespace().collect();
        let joined = words.join(" ");
        if !trim_edges(&joined).is_empty() {
            lines.push(joined);
        }
    }
    if !changed {
        return (text.to_string(), hits);
    }
    (lines.join("\n"), hits)
}

/// The owner's words for popup item `id`, cleaned as the checklist path keeps
/// them, or nothing when they are empty, too long, or not that item's form.
/// A birthday must read as one date. An id number follows the reference rule
/// (letters and digits, at most 32, spaces and dashes ignored). An address is
/// the words themselves, within the length. The words are not cut to fit.
pub fn check_popup(id: &str, value: &str, lang: Lang, number: &str, home: &str) -> Option<String> {
    let cleaned = crate::errands::prompt_safe(value, usize::MAX);
    let cleaned = cleaned.trim().to_string();
    if cleaned.is_empty() || hidden_marker(&cleaned) || crate::errands::over_graphemes(&cleaned, POPUP_CHARS) {
        return None;
    }
    let ok = match id {
        "birth_date" => date_ok(&cleaned, lang, number, home),
        "id_number" => id_ok(&cleaned),
        "address" => true,
        _ => false,
    };
    ok.then_some(cleaned)
}

/// Unlabelled `text` read as one of the card's popup items. `card` is every
/// popup item on the card. `open` is the ones not filled yet. One item on the
/// card: the words fill it when they pass its check, else they are [PopupRead::Bad].
/// Two or more: a date is a birthday, an id-shaped token is an id number, an
/// address-shaped line is an address, and only when that item is still open.
/// Anything else is [PopupRead::Unclear].
pub fn read_popup_text(text: &str, card: &[String], open: &[String], lang: Lang, number: &str, home: &str) -> PopupRead {
    let text = text.trim();
    if text.is_empty() || open.is_empty() {
        return PopupRead::Unclear;
    }
    if card.len() == 1 {
        let id = &card[0];
        if !open.iter().any(|o| o == id) {
            return PopupRead::Unclear;
        }
        return match check_popup(id, text, lang, number, home) {
            Some(value) => PopupRead::Taken { id: id.clone(), value },
            None => PopupRead::Bad { id: id.clone() },
        };
    }
    let dated = date_ok(text, lang, number, home);
    let token = id_token(text);
    let mut hits: Vec<&str> = Vec::new();
    if dated && open.iter().any(|id| id == "birth_date") {
        hits.push("birth_date");
    }
    if !dated && token && open.iter().any(|id| id == "id_number") {
        hits.push("id_number");
    }
    if address_like(text) && !dated && !token && open.iter().any(|id| id == "address") {
        hits.push("address");
    }
    match hits.as_slice() {
        [id] => match check_popup(id, text, lang, number, home) {
            Some(value) => PopupRead::Taken { id: (*id).to_string(), value },
            None => PopupRead::Bad { id: (*id).to_string() },
        },
        _ => PopupRead::Unclear,
    }
}

fn date_ok(text: &str, lang: Lang, number: &str, home: &str) -> bool {
    let clock = crate::errands::CallClock::for_number(number, home);
    let dest = Destination::from_clock(&clock, number, home);
    let norm = parse_value(ValueType::Date, text, lang, &dest).norm;
    norm.as_str().is_some_and(|s| s.len() >= 8 && s.as_bytes().get(4) == Some(&b'-'))
}

fn id_ok(text: &str) -> bool {
    let clock = crate::errands::CallClock::for_number(DEFAULT_NUMBER, DEFAULT_HOME);
    let dest = Destination::from_clock(&clock, DEFAULT_NUMBER, DEFAULT_HOME);
    parse_value(ValueType::Ref, text, Lang::En, &dest).norm.as_str().is_some()
}

/// One token that reads as an id number: a digit in it, and the reference
/// rule keeps four to thirty-two letters and digits. A date is not one.
fn id_token(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return false;
    }
    let clock = crate::errands::CallClock::for_number(DEFAULT_NUMBER, DEFAULT_HOME);
    let dest = Destination::from_clock(&clock, DEFAULT_NUMBER, DEFAULT_HOME);
    let Some(norm) = parse_value(ValueType::Ref, t, Lang::En, &dest).norm.as_str().map(str::to_string) else {
        return false;
    };
    (4..=32).contains(&norm.len()) && norm.chars().any(|c| c.is_ascii_digit())
}

/// Words that mark a line as an address, in the nine languages, besides a label.
fn address_like(text: &str) -> bool {
    const MARKS: &[&str] = &[
        "路", "街", "巷", "弄", "號", "号", "段", "樓", "楼", "大道", "丁目", "番地", "번지", "road", "street", "avenue", "lane", "drive", "boulevard", "rue", "calle",
        "strasse", "straße", "rua", "morada",
    ];
    let low = text.to_lowercase();
    MARKS.iter().any(|m| low.contains(*m))
}

fn cut_line(line: &str, labels: &[PrivateLabel], bounds: &[&str]) -> (String, Vec<(&'static str, String)>) {
    let mut out = String::with_capacity(line.len());
    let mut hits = Vec::new();
    let mut prev: Option<char> = None;
    let mut i = 0;
    while i < line.len() {
        let Some(ch) = line[i..].chars().next() else { break };
        if !inside_word(prev, ch) {
            if let Some((kind, value_at)) = private_at(&line[i..], labels) {
                let from = i + value_at;
                let end = from + value_end(&line[from..], labels, bounds);
                let value = line[from..end].trim().to_string();
                if !value.is_empty() {
                    hits.push((kind, value));
                    out.push(' ');
                    prev = Some(' ');
                    i = end;
                    continue;
                }
            }
        }
        out.push(ch);
        prev = Some(ch);
        i += ch.len_utf8();
    }
    (out, hits)
}

fn cut_id_numbers(text: &str) -> (String, Vec<String>) {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut ids = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let alone_before = i == 0 || !chars[i - 1].is_alphanumeric();
        let alone_after = chars.get(i + 10).is_none_or(|c| !c.is_alphanumeric());
        if alone_before && alone_after && i + 10 <= chars.len() && tw_id(&chars[i..i + 10]) {
            ids.push(chars[i..i + 10].iter().collect());
            out.push(' ');
            i += 10;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    (out, ids)
}

fn note_kind(kinds: &mut Vec<String>, kind: &str) {
    if !kinds.iter().any(|k| k == kind) {
        kinds.push(kind.to_string());
    }
}

fn drop_labelled(line: &str, labels: &[PrivateLabel], bounds: &[&str], kinds: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut prev: Option<char> = None;
    let mut i = 0;
    while i < line.len() {
        let Some(ch) = line[i..].chars().next() else { break };
        if !inside_word(prev, ch) {
            if let Some((kind, value_at)) = private_at(&line[i..], labels) {
                let from = i + value_at;
                let end = from + value_end(&line[from..], labels, bounds);
                if !line[from..end].trim().is_empty() {
                    note_kind(kinds, kind);
                    out.push(' ');
                    prev = Some(' ');
                    i = end;
                    continue;
                }
            }
        }
        out.push(ch);
        prev = Some(ch);
        i += ch.len_utf8();
    }
    out
}

/// Bytes of `s` taken by `label`, ignoring case. A label in a cased script ends
/// at a word edge.
fn label_len(s: &str, label: &str) -> Option<usize> {
    let mut chars = s.char_indices();
    let mut used = 0;
    for want in label.chars() {
        let (i, got) = chars.next()?;
        if !got.to_lowercase().eq(want.to_lowercase()) {
            return None;
        }
        used = i + got.len_utf8();
    }
    let ends_cased = label.chars().last().is_some_and(cased);
    if ends_cased && s[used..].chars().next().is_some_and(|c| cased(c) || c.is_ascii_digit()) {
        return None;
    }
    Some(used)
}

/// A mark or an "is" after a label: the bytes it takes, spaces before it included.
fn mark_len(rest: &str) -> Option<usize> {
    let lead = rest.len() - rest.trim_start().len();
    let r = &rest[lead..];
    let first = r.chars().next()?;
    if matches!(first, ':' | '：' | '=' | '＝') {
        return Some(lead + first.len_utf8());
    }
    let low = r.to_lowercase();
    PRIVATE_IS.iter().find(|w| low.starts_with(**w)).map(|w| lead + w.len())
}

/// A private label at the start of `s`, and where its value starts.
fn private_at(s: &str, labels: &[PrivateLabel]) -> Option<(&'static str, usize)> {
    for p in labels {
        let Some(n) = label_len(s, &p.label) else { continue };
        if let Some(m) = mark_len(&s[n..]) {
            return Some((p.kind, n + m));
        }
        if p.marked_only {
            continue;
        }
        let rest = &s[n..];
        let first = rest.split(|c: char| c.is_whitespace() || SEPARATORS.contains(&c)).find(|w| !w.is_empty()).unwrap_or("");
        // "生日聚餐" or "birthday dinner" is a note; a birthday without a mark is taken only when a date follows.
        let takes = if p.kind == "birth_date" { looks_like_date(first) } else { !first.is_empty() };
        if takes {
            return Some((p.kind, n));
        }
    }
    None
}

fn looks_like_date(word: &str) -> bool {
    let digits = word.chars().filter(|c| digit(*c).is_some()).count();
    let month = word.chars().any(|c| matches!(c, '月' | '월'));
    let marks = word.chars().any(|c| matches!(c, '-' | '/' | '.' | '－' | '／' | '年' | '년'));
    (digits >= 2 && month) || (digits >= 4 && marks) || ((6..=8).contains(&digits) && digits == word.chars().count())
}

/// Where a private value that starts `s` ends: a sentence end, another label
/// written with its mark, or the end.
fn value_end(s: &str, labels: &[PrivateLabel], bounds: &[&str]) -> usize {
    let mut prev: Option<char> = None;
    for (p, ch) in s.char_indices() {
        if PRIVATE_END.contains(&ch) {
            return p;
        }
        if p > 0 && !inside_word(prev, ch) {
            let rest = &s[p..];
            let other = bounds.iter().any(|b| after_label(rest, b).is_some());
            let private = labels.iter().any(|l| label_len(rest, &l.label).is_some_and(|n| mark_len(&rest[n..]).is_some()));
            if other || private {
                return p;
            }
        }
        prev = Some(ch);
    }
    s.len()
}

/// A Taiwan ID or resident number (one letter, then nine digits that pass its
/// check digit) standing alone is dropped, with or without a label.
fn drop_id_numbers(text: &str, kinds: &mut Vec<String>) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let alone_before = i == 0 || !chars[i - 1].is_alphanumeric();
        let alone_after = chars.get(i + 10).is_none_or(|c| !c.is_alphanumeric());
        if alone_before && alone_after && i + 10 <= chars.len() && tw_id(&chars[i..i + 10]) {
            note_kind(kinds, "id_number");
            out.push(' ');
            i += 10;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn tw_id(c: &[char]) -> bool {
    const AREA: &str = "ABCDEFGHJKLMNPQRSTUVXYWZIO";
    let Some(pos) = AREA.find(c[0].to_ascii_uppercase()) else { return false };
    if !c[0].is_ascii_alphabetic() || !matches!(c[1], '1' | '2' | '8' | '9') || !c[1..].iter().all(char::is_ascii_digit) {
        return false;
    }
    let area = 10 + pos as u32;
    let d: Vec<u32> = c[1..].iter().filter_map(|ch| ch.to_digit(10)).collect();
    let weighted: u32 = d[..8].iter().zip((1..=8).rev()).map(|(v, w)| v * w).sum();
    (area / 10 + (area % 10) * 9 + weighted + d[8]).is_multiple_of(10)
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

#[cfg(test)]
fn default_dest() -> Destination {
    let clock = crate::errands::CallClock::for_number(DEFAULT_NUMBER, DEFAULT_HOME);
    Destination::from_clock(&clock, DEFAULT_NUMBER, DEFAULT_HOME)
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

/// `text` starts with words that read as one of the `wanted` items ("7點 2位").
fn starts_structured(text: &str, wanted: &[(String, ValueType)], lang: Lang, dest: &Destination) -> bool {
    let block = Block::new(text);
    let Some(first) = block.toks.first() else { return false };
    (0..CORE_MAX.min(block.toks.len()))
        .take_while(|j| block.toks[*j].seg == first.seg)
        .any(|j| wanted.iter().any(|(_, ty)| fits(*ty, block.text(0, j), lang, dest)))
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

/// A number with no word for people next to it ("2", "２", "兩", "two"). It
/// answers how many only as the whole reply to that question; otherwise the
/// run with its word ("2 people", "2位", "2名") is the answer.
fn unitless(text: &str, lang: Lang, dest: &Destination) -> bool {
    let t = text.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return false;
    }
    if t.chars().all(|c| digit(c).is_some() || cjk_numeral(c)) {
        return true;
    }
    // A number in letters; a CJK or Hangul word carries its own unit (兩位, 두명).
    t.chars().all(|c| c.is_alphabetic() && (c as u32) < 0x2E80) && fits(ValueType::Count, t, lang, dest)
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
    // The whole reply is one number: it answers how many, when that is asked.
    let lone_number = unitless(trim_edges(line), lang, dest);
    for (k, (id, ty)) in wanted.iter().enumerate() {
        if answers.contains_key(id) {
            continue;
        }
        let others: Vec<ValueType> = wanted.iter().enumerate().filter(|(m, (other, _))| *m != k && !answers.contains_key(other)).map(|(_, (_, t))| *t).collect();
        let bare = (lone && missing.first() == Some(id)) || (lone_number && missing.contains(id));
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

    fn linking(&self, i: usize) -> bool {
        let word = self.text(i, i).to_lowercase();
        LINKING.contains(&word.as_str())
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
    /// How many people is the run with its word for people ("2 people", "2位");
    /// a number on its own ([unitless]) only with `bare_party`, when no such run is there.
    fn take(&mut self, ty: ValueType, others: &[ValueType], bare_party: bool, lang: Lang, dest: &Destination) -> Option<String> {
        let n = self.toks.len();
        let party = ty == ValueType::Party;
        let reads = |text: &str, bare: bool| {
            if party && unitless(text, lang, dest) {
                return bare && (fits(ty, text, lang, dest) || bare_number(text));
            }
            fits(ty, text, lang, dest)
        };
        let passes: &[bool] = if party && bare_party { &[false, true] } else { &[false] };
        let mut core = None;
        'find: for &bare in passes {
            for len in 1..=CORE_MAX {
                for i in 0..n {
                    if i + len > n {
                        break;
                    }
                    let j = i + len - 1;
                    if self.free(i, j) && reads(self.text(i, j), bare) {
                        core = Some((i, j));
                        break 'find;
                    }
                }
            }
        }
        let (mut i, mut j) = core?;
        let norm = |text: &str| parse_value(ty, text, lang, dest).norm;
        for _ in 1..SPAN_MAX {
            let current = norm(self.text(i, j));
            let mut options = Vec::new();
            // The word next to the value, or the one past a linking word or two
            // ("tomorrow at 7pm", "mañana a las 7pm", "demain à 19h", "morgen um 19 Uhr").
            for k in 1..=LINK_MAX + 1 {
                if i >= k && (i + 1 - k..i).all(|m| self.linking(m)) {
                    options.push((i - k, j, i - k));
                }
                if j + k < n && (j + 1..j + k).all(|m| self.linking(m)) {
                    options.push((i, j + k, j + k));
                }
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

fn is_hour_unit(c: char) -> bool {
    matches!(c, '點' | '点' | '時' | '时' | '시')
}

fn cjk_numeral(c: char) -> bool {
    "零〇一二三四五六七八九十兩两".contains(c)
}

/// Minutes written after an hour ("30分", "三十分", "30분"): where the minute
/// mark is, when `i` starts them.
fn minutes_end(chars: &[char], i: usize) -> Option<usize> {
    let mut k = i;
    while chars.get(k).is_some_and(|c| digit(*c).is_some() || cjk_numeral(*c)) {
        k += 1;
    }
    (k > i && matches!(chars.get(k), Some('分' | '분'))).then_some(k)
}

/// The hour mark a half or a minute mark at `i` belongs to ("7點半", "7點30分").
fn after_hour(chars: &[char], i: usize) -> bool {
    match chars[i] {
        '半' | '반' | '整' | '正' => i > 0 && is_hour_unit(chars[i - 1]),
        '分' | '분' => {
            let mut k = i;
            while k > 0 && (digit(chars[k - 1]).is_some() || cjk_numeral(chars[k - 1])) {
                k -= 1;
            }
            k < i && k > 0 && is_hour_unit(chars[k - 1])
        }
        _ => false,
    }
}

fn cuts_after(chars: &[char], i: usize) -> bool {
    let c = chars[i];
    // "7點半2位", "7點30分2位", "19時半2名": the half or the minutes stay with the hour.
    if is_hour_unit(c) && chars.get(i + 1).is_some_and(|n| matches!(n, '半' | '반' | '整' | '正') || minutes_end(chars, i + 1).is_some()) {
        return false;
    }
    // "2人7點": a number of people before the time.
    let people = c == '人'
        && i > 0
        && (digit(chars[i - 1]).is_some() || cjk_numeral(chars[i - 1]))
        && chars.get(i + 1).is_none_or(|n| !matches!(n, '份' | '數' | '数' | '員' | '员' | '們' | '们' | '次'));
    let unit = matches!(c, '點' | '点' | '時' | '时' | '시' | '位' | '名' | '명' | '인') || after_hour(chars, i) || people;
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
        // A reply that is only a number reads as how many when that is asked, with
        // other questions open too: a number of people is read from a bare number
        // now, and no time is read from one.
        let two_asked = parse_reply("2", &ids(&["time", "party"]), Lang::En);
        assert_eq!(got(&two_asked, "party"), "2", "{two_asked:?}");
        assert!(!two_asked.answers.contains_key("time") && two_asked.left_over.is_empty(), "{two_asked:?}");
        let other = parse_reply("2", &ids(&["time"]), Lang::En);
        assert!(other.answers.is_empty(), "{other:?}");
        // A number among other words is how many only with its word for people.
        let in_line = parse_reply("7pm 2", &ids(&["time", "party"]), Lang::En);
        assert!(!in_line.answers.contains_key("party") && in_line.left_over == "2", "{in_line:?}");
        for (line, lang, party) in [("2 people", Lang::En, "2 people"), ("2位", Lang::ZhTw, "2位"), ("2名", Lang::Ja, "2名")] {
            let alone = parse_reply(line, &ids(&["party"]), lang);
            assert_eq!(got(&alone, "party"), party, "{line}: {alone:?}");
            assert!(alone.left_over.is_empty(), "{line}: {alone:?}");
        }
        let by_line = parse_reply("7點\n2 people", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!(got(&by_line, "party"), "2 people", "{by_line:?}");
        assert!(by_line.left_over.is_empty(), "{by_line:?}");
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
            assert!(!filled.private.is_empty(), "{line}: {filled:?}");
            let all = format!("{filled:?}");
            assert!(!all.contains("1991-03-04") && !all.contains("1990-01-02"), "{line}: {all}");
            // A line with no label of its own is not known to be private.
            assert!(line.contains('\n') || !all.contains("SYNTH"), "{line}: {all}");
        }
    }

    /// Nothing of a private value is left anywhere in what the reply gives back.
    fn keeps_none(filled: &Filled, secrets: &[&str]) {
        let all = format!("{filled:?}");
        for s in secrets {
            assert!(!all.contains(s), "{s} left in {all}");
        }
    }

    #[test]
    fn checklist_reply_private_values_are_cut_out_before_anything_reads_them() {
        // PRIV_CLINIC_MULTILINE: one per line, under the card's own questions.
        let lines = "生日：1991-03-04\n證件號：SYNTH-ID-9K2\n地址：SYNTH-ADDR-1";
        let filled = parse_reply(lines, &ids(&["item", "visit_type", "for_whom"]), Lang::ZhTw);
        assert!(filled.answers.is_empty() && filled.extra.is_empty() && filled.left_over.is_empty(), "PRIV_CLINIC_MULTILINE {filled:?}");
        assert_eq!(filled.private, ids(&["birth_date", "id_number", "address"]), "{filled:?}");
        keeps_none(&filled, &["1991-03-04", "SYNTH-ID-9K2", "SYNTH-ADDR-1"]);
        // PRIVATE_EATEN_BY_LONE_NAME: the one question is a name, the line is an address.
        let lone = parse_reply("地址：測試市範例路", &ids(&["name"]), Lang::ZhTw);
        assert!(lone.answers.is_empty() && lone.left_over.is_empty(), "PRIVATE_EATEN_BY_LONE_NAME {lone:?}");
        assert_eq!(lone.private, ids(&["address"]));
        keeps_none(&lone, &["測試市範例路"]);
        // Each language's label, with a mark or an "is".
        for (lang, line, secret) in [
            (Lang::En, "Address: SYNTH-A1", "SYNTH-A1"),
            (Lang::En, "my address is SYNTH-A2", "SYNTH-A2"),
            (Lang::En, "Date of birth: 1991-03-04", "1991-03-04"),
            (Lang::En, "ID number: SYNTH-A3", "SYNTH-A3"),
            (Lang::ZhCn, "身份证号：SYNTH-A4", "SYNTH-A4"),
            (Lang::ZhTw, "地址是SYNTH-A5", "SYNTH-A5"),
            (Lang::Ja, "住所はSYNTH-A6", "SYNTH-A6"),
            (Lang::Ja, "生年月日：1991年3月4日", "1991年3月4日"),
            (Lang::Ja, "保険証：SYNTH-A7", "SYNTH-A7"),
            (Lang::Ko, "주소는 SYNTH-A8", "SYNTH-A8"),
            (Lang::Ko, "생년월일: 1991-03-04", "1991-03-04"),
            (Lang::Es, "Dirección: SYNTH-A9", "SYNTH-A9"),
            (Lang::Fr, "Adresse : SYNTH-B1", "SYNTH-B1"),
            (Lang::De, "Geburtsdatum: 04.03.1991", "04.03.1991"),
            (Lang::Pt, "Endereço: SYNTH-B2", "SYNTH-B2"),
            (Lang::Pt, "Morada: SYNTH-B3", "SYNTH-B3"),
            (Lang::ZhTw, "生日 1991/3/4", "1991/3/4"),
            (Lang::ZhTw, "住址 SYNTH-B4", "SYNTH-B4"),
        ] {
            let filled = parse_reply(line, &ids(&["name", "time"]), lang);
            assert_eq!(filled.private.len(), 1, "{lang:?} {line}: {filled:?}");
            keeps_none(&filled, &[secret]);
        }
        // The answers around it are still read.
        let around = parse_reply("7點 2位 地址：SYNTH-ADDR-3", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!((got(&around, "time").as_str(), got(&around, "party").as_str()), ("7點", "2位"), "{around:?}");
        keeps_none(&around, &["SYNTH-ADDR-3"]);
        let first = parse_reply("地址：SYNTH-ADDR-4\n7點 2位", &ids(&["time", "party"]), Lang::ZhTw);
        assert_eq!((got(&first, "time").as_str(), got(&first, "party").as_str()), ("7點", "2位"), "{first:?}");
        keeps_none(&first, &["SYNTH-ADDR-4"]);
        // A value stops at the card's next label.
        let named = parse_reply_for("地址：SYNTH-ADDR-5 名字：王小明", &ids(&["name"]), &[], &offered(&[("name", "名字")]), &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&named, "name"), "王小明", "{named:?}");
        keeps_none(&named, &["SYNTH-ADDR-5"]);
        // A Taiwan ID number (the well-known sample) is dropped with no label; a code that fails its check digit is not one.
        let id = parse_reply("A123456789 7點", &ids(&["time"]), Lang::ZhTw);
        assert_eq!((got(&id, "time").as_str(), id.private.clone()), ("7點", ids(&["id_number"])), "{id:?}");
        keeps_none(&id, &["A123456789"]);
        let code = parse_reply("A123456788 7點", &ids(&["time"]), Lang::ZhTw);
        assert!(code.private.is_empty() && code.left_over == "A123456788", "{code:?}");
    }

    #[test]
    fn checklist_reply_a_birthday_dinner_is_a_note_not_a_birthday() {
        for (lang, line, note) in [(Lang::ZhTw, "生日聚餐 7點", "生日聚餐"), (Lang::En, "birthday dinner 7pm", "birthday dinner"), (Lang::Ko, "생일 파티 7시", "생일 파티")] {
            let filled = parse_reply(line, &ids(&["time"]), lang);
            assert!(filled.private.is_empty(), "{line}: {filled:?}");
            assert_eq!(filled.left_over, note, "{line}: {filled:?}");
        }
        let delivery = parse_reply("a domicilio 7pm", &ids(&["time"]), Lang::Es);
        assert!(delivery.private.is_empty(), "{delivery:?}");
    }

    #[test]
    fn checklist_reply_linking_words_keep_the_day_with_the_time() {
        let local = |v: &serde_json::Value| v["local"].as_str().unwrap_or("").to_string();
        for (name, lang, line, bare) in [
            ("EN_AT_PREP", Lang::En, "tomorrow at 7pm", "7pm"),
            ("ES_ALAS_PREP", Lang::Es, "mañana a las 7pm", "7pm"),
            ("FR_A_PREP", Lang::Fr, "demain à 19h", "19h"),
            ("DE_UM_PREP", Lang::De, "morgen um 19 Uhr", "19 Uhr"),
        ] {
            let filled = parse_reply(line, &ids(&["time"]), lang);
            assert_eq!(got(&filled, "time"), line, "{name}: {filled:?}");
            assert!(filled.left_over.is_empty(), "{name}: {filled:?}");
            let day = local(&norm_of(line, lang));
            assert!(day.ends_with("T19:00") && day != local(&norm_of(bare, lang)), "{name}: {day}");
        }
        // A linking word with nothing after it stays in the note.
        let tail = parse_reply("7pm at the window", &ids(&["time"]), Lang::En);
        assert_eq!((got(&tail, "time").as_str(), tail.left_over.as_str()), ("7pm", "at the window"), "{tail:?}");
    }

    #[test]
    fn checklist_reply_cjk_half_hours_minutes_and_people_without_spaces() {
        let missing = ids(&["time", "party"]);
        for (name, lang, line, time, party) in [
            ("ZH_HALF_NOSPACE", Lang::ZhTw, "7點半2位", "7點半", "2位"),
            ("ZH_MIN_NOSPACE", Lang::ZhTw, "7點30分2位", "7點30分", "2位"),
            ("JA_HALF_NOSPACE", Lang::Ja, "19時半2名", "19時半", "2名"),
            ("ZH_PARTY_BEFORE_TIME_REN", Lang::ZhTw, "2人7點", "7點", "2人"),
            ("KO_HALF_NOSPACE", Lang::Ko, "7시반2명", "7시반", "2명"),
            ("ZH_CJK_MIN", Lang::ZhTw, "七點三十分兩位", "七點三十分", "兩位"),
        ] {
            let filled = parse_reply(line, &missing, lang);
            assert_eq!((got(&filled, "time").as_str(), got(&filled, "party").as_str()), (time, party), "{name}: {filled:?}");
            assert!(filled.left_over.is_empty(), "{name}: {filled:?}");
        }
        let half = norm_of("7點半", Lang::ZhTw);
        assert_eq!(half["m"], serde_json::json!(30), "{half}");
        // A number of portions is not a number of people.
        let portions = parse_reply("2人份", &missing, Lang::ZhTw);
        assert!(!portions.answers.contains_key("time"), "{portions:?}");
    }

    #[test]
    fn checklist_reply_labels_on_one_line_end_at_the_next_label_or_answer() {
        let more = offered(&[("seating_pref", "座位偏好"), ("allergy", "過敏")]);
        let asked = offered(&[("name", "名字")]);
        let both = parse_reply_for("名字：王小明，過敏：花生", &ids(&["name"]), &[], &asked, &more, Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&both, "name"), "王小明", "ASKED_BEFORE_OPT {both:?}");
        assert_eq!(both.extra.get("allergy").map(String::as_str), Some("花生"), "ASKED_BEFORE_OPT {both:?}");
        assert!(both.left_over.is_empty(), "{both:?}");
        let tail = reply("座位偏好：靠窗 7點 2位", &["time", "party"], &more, Lang::ZhTw);
        assert_eq!(tail.extra.get("seating_pref").map(String::as_str), Some("靠窗"), "OPT_NO_COMMA_TAIL {tail:?}");
        assert_eq!((got(&tail, "time").as_str(), got(&tail, "party").as_str()), ("7點", "2位"), "OPT_NO_COMMA_TAIL {tail:?}");
        assert!(tail.left_over.is_empty(), "{tail:?}");
        let en = reply("Allergies: peanuts 7pm", &["time"], &offered(&[("allergy", "Allergies")]), Lang::En);
        assert_eq!((en.extra.get("allergy").map(String::as_str), got(&en, "time").as_str()), (Some("peanuts"), "7pm"), "{en:?}");
        // A time asked under its own label keeps all its words.
        let when = parse_reply_for("時間：明天 晚上 7點", &ids(&["time"]), &[], &offered(&[("time", "時間")]), &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(got(&when, "time"), "明天 晚上 7點", "{when:?}");
        assert!(when.left_over.is_empty(), "{when:?}");
        // A detail of several words with no answer after it stays whole.
        let words = reply("座位偏好：靠窗 安靜的位子", &["time"], &more, Lang::ZhTw);
        assert_eq!(words.extra.get("seating_pref").map(String::as_str), Some("靠窗 安靜的位子"), "{words:?}");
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

    #[test]
    fn checklist_reply_a_popup_value_is_kept_when_the_card_asks_for_it() {
        let (rest, hits) = cut_labelled_private("地址：台北市信義路一段1號\n7點", &["時間"], Lang::ZhTw);
        assert_eq!(hits, vec![("address".to_string(), "台北市信義路一段1號".to_string())], "{rest}");
        assert!(rest.contains('7') && !rest.contains("信義路"), "{rest}");
        let addr = check_popup("address", "台北市信義路一段1號", Lang::ZhTw, "+886212345678", "tw").unwrap();
        assert_eq!(addr, "台北市信義路一段1號");
        assert!(check_popup("address", &"路".repeat(81), Lang::ZhTw, "+886212345678", "tw").is_none(), "over 80 graphemes is refused whole");
        let address = ids(&["address"]);
        let both = ids(&["birth_date", "id_number"]);
        let one = read_popup_text("台北市信義路一段1號", &address, &address, Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(one, PopupRead::Taken { id: "address".into(), value: "台北市信義路一段1號".into() });
        let day = read_popup_text("1990/1/2", &both, &both, Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(day, PopupRead::Taken { id: "birth_date".into(), value: "1990/1/2".into() });
        let id = read_popup_text("A123456789", &both, &both, Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(id, PopupRead::Taken { id: "id_number".into(), value: "A123456789".into() });
        let muddle = read_popup_text("看不出來的補充", &both, &both, Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(muddle, PopupRead::Unclear);
        assert!(check_popup("birth_date", "不是日期", Lang::ZhTw, "+886212345678", "tw").is_none());
        let labeled = cut_labelled_private("生日 1990/1/2", &[], Lang::ZhTw);
        assert_eq!(labeled.1, vec![("birth_date".to_string(), "1990/1/2".to_string())]);
    }
}
