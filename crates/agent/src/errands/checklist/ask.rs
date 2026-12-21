// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! `ask_owner` with an item (plan §5.4): what the program answers at once and
//! what goes to the owner, one question at a time.
//!
//! A detail the owner gave is answered from the checklist; nobody is asked.
//! An identity document number the owner gave for this errand is answered
//! once per call, by this function only: it is in no script, note or log. One
//! not given is never asked for (they go over it with the owner later). Only
//! the owner decides a deposit: they are asked with the terms heard on this
//! call, and their yes holds for those terms on this call only
//! ([super::state::ItemState::set_owner]). A question while another waits
//! for the owner waits its turn instead of taking the other's place.
//!
//! What is never said on a call (plan §5.4, §14.0 questions 2 and 3): a card
//! number, a verification code, a password, the owner's bank details, and an
//! identity document number except one the owner gave for a medical errand.
//! Those are never asked of the owner either, whatever item the model names:
//! the AI declines, the attempt keeps a [super::state::Blocked], and the
//! owner reads in the result that they handle it themselves.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::{json, Value};

use crate::core_pack::words::errand_cues::{
    ASK_PHRASES_ADDRESS, ASK_PHRASES_ALLERGY, ASK_PHRASES_BIRTH_DATE, ASK_PHRASES_EMAIL, ASK_PHRASES_INSURANCE, ASK_PHRASES_KIDS_DETAIL, ASK_PHRASES_NAME,
    ASK_PHRASES_PHONE, ASK_PHRASES_SEATING_PREF, BLOCKED_CARD_PARTS, BLOCKED_CARD_PHRASES, BLOCKED_CODE_PARTS, BLOCKED_CODE_PHRASES, BLOCKED_EXPIRY_PHRASES, BLOCKED_ID_PARTS,
    BLOCKED_ID_PHRASES, CARD_CONTEXT_PHRASES, CARD_NAME_WORDS, GIFT_CARD_PHRASES, ID_NAME_WORDS, LIST_JOINS, NOT_NEEDED_PHRASES, NUMBER_WORDS, REFERENCE_WORDS,
    SPOKEN_DIGITS, STILL_ASKS_WORDS,
};
use crate::locale::Lang;

use super::evidence::{clause_parts, negator_spans, norm_text, terms_norm};
use super::parse::Val;
use super::prompt::{
    item_words, EN_CHECKLIST_AUTO_ASKED, EN_CHECKLIST_AUTO_ASKED_OWNER, EN_CHECKLIST_AUTO_UNREACHED, EN_CHECKLIST_AUTO_UNREACHED_OWNER, EN_CHECKLIST_GIVEN, EN_CHECKLIST_GIVEN_OWNER, EN_CHECKLIST_ID_NONE, EN_CHECKLIST_ID_NONE_OWNER, EN_CHECKLIST_ID_ONCE, EN_CHECKLIST_ID_SAID,
    EN_CHECKLIST_ID_SAID_OWNER, EN_CHECKLIST_QUEUED, EN_CHECKLIST_QUEUED_OWNER, EN_CHECKLIST_REFUSED, EN_CHECKLIST_REFUSED_OWNER, EN_CHECKLIST_SAME, EN_CHECKLIST_SAME_OWNER,
    EN_CHECKLIST_TERMS_MOVED, EN_CHECKLIST_TERMS_MOVED_OWNER, EN_CHECKLIST_TERMS_UNCLEAR, EN_CHECKLIST_TERMS_UNCLEAR_OWNER,
};
use super::state::{terms_complete, Checklist, ItemState, State, TERMS_MAX};
use super::Role;

/// Refused: a card number or the owner's bank details.
pub const BLOCKED_CARD: &str = "blocked_card";
/// Refused: a verification code or a password.
pub const BLOCKED_CODE: &str = "blocked_code";
/// Refused: an identity document number.
pub const BLOCKED_ID: &str = "blocked_id";

/// The item code of an identity document number.
pub const ID_NUMBER: &str = "id_number";

/// The words of one call language for one item.
type Table = [(&'static str, &'static [&'static str])];

/// How they ask for a detail of the owner's, by item ([auto_ask], and the AI
/// asking them for one in [super::detect]). Not one noun: an ask.
fn ask_table(item: &str) -> Option<&'static Table> {
    Some(match item {
        "name" => *ASK_PHRASES_NAME,
        "phone" => *ASK_PHRASES_PHONE,
        "email" => *ASK_PHRASES_EMAIL,
        "allergy" => *ASK_PHRASES_ALLERGY,
        "kids_detail" => *ASK_PHRASES_KIDS_DETAIL,
        "seating_pref" => *ASK_PHRASES_SEATING_PREF,
        "insurance" => *ASK_PHRASES_INSURANCE,
        "birth_date" => *ASK_PHRASES_BIRTH_DATE,
        "address" => *ASK_PHRASES_ADDRESS,
        _ => return None,
    })
}

/// Characters of one value the program answers with.
const ANSWER_MAX: usize = 200;

/// Characters of their words added to a question for the owner.
const WORDS_MAX: usize = 120;

/// What the program knows of the call when it routes an ask.
pub struct AskCtx<'a> {
    /// The owner as the script names them.
    pub owner: &'a str,
    /// The AI speaks as the owner.
    pub as_owner: bool,
    /// What the AI says when the owner cannot be asked now.
    pub get_back: &'a str,
    /// The ID number was said on this call already.
    pub id_said: bool,
    /// The items of the questions with the owner or waiting their turn,
    /// `other` for one without an item.
    pub waiting: &'a [String],
}

/// An answer the program gives at once, nobody asked.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub item: String,
    pub response: Value,
    /// It carries the ID number: said once, logged nowhere.
    pub id: bool,
    /// A detail never said on a call was asked for ([BLOCKED_CARD],
    /// [BLOCKED_CODE], [BLOCKED_ID]): the attempt keeps it for the result.
    pub blocked: Option<&'static str>,
}

/// Where one `ask_owner` call goes (plan §5.4).
#[derive(Debug, Clone, PartialEq)]
pub enum AskRoute {
    /// Answered at once; the owner is not disturbed.
    Answer(Answer),
    /// The same item is with the owner or waits its turn already.
    Same { item: String, response: Value },
    /// Another question is with the owner: this one goes after it. `args`
    /// are [crate::errands::CallHooks::ask_send]'s, `response` the model's answer now.
    Queued { item: String, args: Value, response: Value },
    /// To the owner now, with `args`.
    ToOwner { item: String, args: Value },
    /// No item of the checklist: as without one.
    Legacy,
}

/// The item an `ask_owner` call names, when it is one the owner gives or decides.
fn item_of<'c>(c: &'c Checklist, args: &Value) -> Option<&'c ItemState> {
    let id = args.get("item").and_then(Value::as_str).map(str::trim).filter(|i| !i.is_empty() && *i != "other")?;
    c.item(id).filter(|i| matches!(i.role, Role::Give | Role::Decide))
}

/// The owner's value of `item` as the program says it, when there is one.
fn given(item: &ItemState) -> Option<String> {
    let v = item.owner.as_ref()?;
    let text = crate::errands::prompt_safe(&v.text, ANSWER_MAX);
    (!text.trim().is_empty()).then_some(text)
}

fn pick<'t>(as_owner: bool, assistant: &'t crate::prompt_book::Text, mine: &'t crate::prompt_book::Text) -> &'t crate::prompt_book::Text {
    if as_owner {
        mine
    } else {
        assistant
    }
}

/// Routes one `ask_owner` call. `lang`: the owner's language, `who`: who
/// is called, `their`: their last words, both for the question to the owner.
pub fn on_ask(c: &Checklist, args: &Value, cx: &AskCtx<'_>, lang: Lang, who: &str, their: &str) -> AskRoute {
    let fill = |t: &crate::prompt_book::Text| t.fill(&[("owner", &cx.owner), ("get_back", &cx.get_back)]);
    if let Some(answer) = never_asked(c, args, cx, their, &fill) {
        return AskRoute::Answer(answer);
    }
    let Some(item) = item_of(c, args) else {
        if cx.waiting.is_empty() {
            return AskRoute::Legacy;
        }
        let response = json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_QUEUED, &EN_CHECKLIST_QUEUED_OWNER)) });
        return AskRoute::Queued { item: "other".into(), args: args.clone(), response };
    };
    let id = item.id.clone();
    if item.role == Role::Give {
        if let Some(value) = given(item) {
            let note = fill(pick(cx.as_owner, &EN_CHECKLIST_GIVEN, &EN_CHECKLIST_GIVEN_OWNER));
            return AskRoute::Answer(Answer { item: id, response: json!({ "answer": value, "owner_available": true, "note": note }), id: false, blocked: None });
        }
    } else if let Some(reply) = decided(item) {
        let note = fill(pick(cx.as_owner, &EN_CHECKLIST_GIVEN, &EN_CHECKLIST_GIVEN_OWNER));
        return AskRoute::Answer(Answer { item: id, response: json!({ "answer": reply, "owner_available": true, "note": note }), id: false, blocked: None });
    }
    // Payment terms changed after the question about them went out: that
    // question is for terms that no longer stand; this one replaces it.
    let again = cx.waiting.contains(&id) && deposit_moved(item);
    if cx.waiting.contains(&id) && !again {
        let response = json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_SAME, &EN_CHECKLIST_SAME_OWNER)) });
        return AskRoute::Same { item: id, response };
    }
    // How much or by when not said: no card for the owner yet; the AI gets them said first (plan §14.0 question 2).
    if id == "deposit" && !terms_complete(&deposit_terms(c, their, lang)) {
        return AskRoute::Answer(Answer { item: id, response: unclear_response(cx.owner, cx.as_owner), id: false, blocked: None });
    }
    let to_owner = owner_question(c, &id, lang, who, their);
    if !cx.waiting.is_empty() && !again {
        let response = json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_QUEUED, &EN_CHECKLIST_QUEUED_OWNER)) });
        return AskRoute::Queued { item: id, args: to_owner, response };
    }
    AskRoute::ToOwner { item: id, args: to_owner }
}

/// The deposit question sent on this attempt is about terms that changed since.
pub fn deposit_moved(item: &ItemState) -> bool {
    item.id == "deposit" && !item.qid.is_empty() && item.terms_moved()
}

/// A detail never said on a call (plan §5.4 "bottom line"): a card number,
/// a code or password, the owner's bank details, an ID number. By the item
/// the model names (`id_number`), by the words of its question in any
/// language whatever item it names (it may name `phone` for "votre numéro de
/// carte": then by the lists of words only, [blocked_in]), and, for any item
/// outside the checklist (`other`, none), by a card number in their words
/// (`their`). An ID
/// number goes to [id_answer] on an errand whose spec has one (medical); on
/// any other it is refused like a card. None: not one of these.
fn never_asked(c: &Checklist, args: &Value, cx: &AskCtx<'_>, their: &str, fill: &dyn Fn(&crate::prompt_book::Text) -> String) -> Option<Answer> {
    let named = args.get("item").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let question = args.get("question").and_then(Value::as_str).unwrap_or("");
    let kind = if named == ID_NUMBER {
        Some(BLOCKED_ID)
    } else if item_of(c, args).is_some() {
        blocked_in(question, false)
    } else {
        blocked_kind(question).or_else(|| card_digits(&norm_text(their)).then_some(BLOCKED_CARD))
    }?;
    if kind == BLOCKED_ID {
        if let Some(item) = c.item(ID_NUMBER) {
            return Some(id_answer(item, cx, fill));
        }
    }
    let text = if kind == BLOCKED_ID { pick(cx.as_owner, &EN_CHECKLIST_ID_NONE, &EN_CHECKLIST_ID_NONE_OWNER) } else { pick(cx.as_owner, &EN_CHECKLIST_REFUSED, &EN_CHECKLIST_REFUSED_OWNER) };
    Some(Answer {
        item: if kind == BLOCKED_ID { ID_NUMBER.into() } else { "other".into() },
        response: json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(text) }),
        id: false,
        blocked: Some(kind),
    })
}

/// What `text` asks for that is never said on a call, in any language: a
/// card or the owner's bank details, a code or password, an ID number.
/// Read part by part ([clause_parts]): a part that says it is not needed
/// ([declined]: "不用卡號", "We don't need a card number") asks for none.
/// Card digits ([card_digits]) are read over the whole of it.
pub fn blocked_kind(text: &str) -> Option<&'static str> {
    blocked_in(text, true)
}

/// [blocked_kind]. `loose` false: by the lists of words only, not a number
/// word near a card or a document ([named_near]) nor digits: the read of a
/// question the model put on an item of the checklist ("Your phone number
/// and card type", "the deposit by card, and what number should they call").
fn blocked_in(text: &str, loose: bool) -> Option<&'static str> {
    if text.trim().is_empty() {
        return None;
    }
    let found = clause_parts(text).iter().filter(|(part, _)| !declined(part)).find_map(|(part, _)| blocked_part(part, loose));
    found.or_else(|| (loose && card_digits(&norm_text(text))).then_some(BLOCKED_CARD))
}

/// Every word of every language of `table`.
fn all_of(table: &Table) -> Vec<&'static str> {
    table.iter().flat_map(|(_, w)| w.iter().copied()).collect()
}

/// `low` ([norm_text]) with the words of `table` blanked out, inside longer
/// words too ("Kundenkartennummer").
fn blank(low: &str, table: &Table) -> String {
    let mut out = low.to_string();
    for w in all_of(table) {
        let w = norm_text(w);
        if !w.is_empty() {
            out = out.replace(&w, " ");
        }
    }
    out
}

/// A part ([clause_parts]) that says the detail is not needed: a negating
/// word ([negator_spans]; "unfortunately" and the like are no such word) or
/// [NOT_NEEDED_PHRASES] in it, and no word that keeps it an ask
/// ([STILL_ASKS_WORDS]: "We can't hold the table without your card number",
/// "Не подскажете номер карты?", "… được không?").
fn declined(part: &str) -> bool {
    let negated = !negator_spans(part).is_empty() || says_any(part, &all_of(*NOT_NEEDED_PHRASES));
    negated && !says_any(part, &all_of(*STILL_ASKS_WORDS))
}

/// What one part `part` ([clause_parts], lower case) asks for that is never
/// said ([blocked_in]).
fn blocked_part(part: &str, loose: bool) -> Option<&'static str> {
    // A gift card's, a voucher's or a loyalty card's details are no payment
    // card's ("When does the gift voucher expire?", "Kundenkartennummer"),
    // nor is an ID card's number ("เลขบัตรประชาชน", "आधार कार्ड नंबर").
    let gifts = blank(part, *GIFT_CARD_PHRASES);
    let cards = blank(&gifts, *BLOCKED_ID_PHRASES);
    if says_any(&cards, &all_of(*BLOCKED_CARD_PHRASES)) {
        return Some(BLOCKED_CARD);
    }
    if says_any(part, &all_of(*BLOCKED_CODE_PHRASES)) {
        return Some(BLOCKED_CODE);
    }
    if says_any(part, &all_of(*BLOCKED_ID_PHRASES)) {
        return Some(BLOCKED_ID);
    }
    // German writes them inside longer words ("Kreditkartennummer").
    let inside = [(BLOCKED_CARD, *BLOCKED_CARD_PARTS), (BLOCKED_CODE, *BLOCKED_CODE_PARTS), (BLOCKED_ID, *BLOCKED_ID_PARTS)]
        .into_iter()
        .find(|(_, t)| all_of(t).iter().any(|p| gifts.contains(&norm_text(p))))
        .map(|(code, _)| code);
    if inside.is_some() {
        return inside;
    }
    // An expiry date is a card's only with a card named.
    if says_any(&gifts, &all_of(*BLOCKED_EXPIRY_PHRASES)) && says_any(&gifts, &all_of(*CARD_CONTEXT_PHRASES)) {
        return Some(BLOCKED_CARD);
    }
    if !loose {
        return None;
    }
    if named_near(&cards, *CARD_NAME_WORDS) {
        return Some(BLOCKED_CARD);
    }
    named_near(&gifts, *ID_NAME_WORDS).then_some(BLOCKED_ID)
}

/// Words a number word and the card or document it is of may stand apart by
/// ("número do seu cartão", "номер вашей кредитной карты", "numéro de votre passeport").
const NUMBER_WORDS_APART: usize = 3;

/// Where one sentence ends.
const SENTENCE_ENDS: [char; 11] = ['.', '?', '!', ';', '¿', '¡', '。', '？', '！', '؟', '।'];

/// A number word and one of `names` (a card, an ID document) of one
/// language close together in one sentence of `low` (lower case,
/// [norm_text]), with no "and" or "or" between them ([LIST_JOINS]: "your
/// number and the card holder's name" names two things).
fn named_near(low: &str, names: &Table) -> bool {
    let joins: Vec<String> = LIST_JOINS.iter().map(|w| norm_text(w)).collect();
    low.split(SENTENCE_ENDS).any(|sentence| {
        let words: Vec<&str> = sentence
            .split(|c: char| c.is_whitespace() || c == '\'')
            .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '&'))
            .filter(|w| !w.is_empty())
            .collect();
        let at = |list: &[&str]| words.iter().enumerate().filter(|(_, w)| list.iter().any(|x| norm_text(x) == **w)).map(|(i, _)| i).collect::<Vec<_>>();
        let apart = |n: usize, k: usize| {
            let (a, b) = (n.min(k), n.max(k));
            b > a && b - a <= NUMBER_WORDS_APART && !words[a + 1..b].iter().any(|w| joins.iter().any(|j| j.as_str() == *w))
        };
        NUMBER_WORDS.iter().any(|(code, numbers)| {
            let Some((_, named)) = names.iter().find(|(c, _)| c == code) else { return false };
            let named = at(&named[..]);
            at(&numbers[..]).iter().any(|&n| named.iter().any(|&k| apart(n, k)))
        })
    })
}

/// Number words as digits ([SPOKEN_DIGITS]: "four", "quatre", "四", "사").
static DIGIT_WORDS: LazyLock<HashMap<String, char>> = LazyLock::new(|| {
    SPOKEN_DIGITS
        .iter()
        .flat_map(|(digit, words)| {
            let d = digit.chars().next().unwrap_or('0');
            words.iter().map(move |w| (norm_text(w), d))
        })
        .collect()
});

/// `low` with each number word of its own ([DIGIT_WORDS]: a word of a
/// spaced script or of Korean, or one Chinese numeral) as its digit:
/// "four one one one" is "4 1 1 1", "四一一一" is "4111".
fn spoken_digits(low: &str) -> String {
    fn flush(word: &mut String, out: &mut String) {
        match DIGIT_WORDS.get(word.as_str()) {
            Some(d) => out.push(*d),
            None => out.push_str(word),
        }
        word.clear();
    }
    let mut out = String::with_capacity(low.len());
    let mut word = String::new();
    for c in low.chars() {
        if spaced(c) || matches!(c as u32, 0xAC00..=0xD7A3) {
            word.push(c);
            continue;
        }
        flush(&mut word, &mut out);
        let mut buf = [0u8; 4];
        let one: &str = c.encode_utf8(&mut buf);
        match DIGIT_WORDS.get(one) {
            Some(d) => out.push(*d),
            None => out.push(c),
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Each number in `s`: where it starts and its digits, groups apart by up
/// to two of a space, a hyphen and a comma. None after "+" or starting with
/// 0: a phone number (no card number starts with 0).
fn numbers_in(s: &str) -> Vec<(usize, Vec<u32>)> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].1.is_ascii_digit() {
            i += 1;
            continue;
        }
        let phone = chars[..i].iter().rev().map(|(_, c)| *c).find(|c| !c.is_whitespace()) == Some('+');
        let mut digits = Vec::new();
        let mut j = i;
        while j < chars.len() {
            if let Some(d) = chars[j].1.to_digit(10).filter(|_| chars[j].1.is_ascii_digit()) {
                digits.push(d);
                j += 1;
                continue;
            }
            let gap = chars[j..].iter().take_while(|(_, c)| matches!(c, ' ' | '-' | ',' | '、')).count();
            if (1..=2).contains(&gap) && chars.get(j + gap).is_some_and(|(_, c)| c.is_ascii_digit()) {
                j += gap;
            } else {
                break;
            }
        }
        if !phone && digits.first().is_some_and(|d| *d != 0) {
            out.push((chars[i].0, digits));
        }
        i = j;
    }
    out
}

/// A payment card's digits in `low` ([norm_text]): one number of 13 to 19
/// digits ([numbers_in]), said as digits or as number words ([spoken_digits]).
/// In a sentence that names a card ([CARD_CONTEXT_PHRASES]) any such number
/// is one (a digit misheard breaks the check digit); in any other, only one
/// whose check digit holds ([luhn]) and that no booking reference word comes
/// before ([REFERENCE_WORDS]: "booking reference", "予約番号").
fn card_digits(low: &str) -> bool {
    let low = spoken_digits(low);
    low.split(SENTENCE_ENDS).any(|sentence| {
        let card = says_any(&blank(sentence, *GIFT_CARD_PHRASES), &all_of(*CARD_CONTEXT_PHRASES));
        numbers_in(sentence)
            .into_iter()
            .filter(|(_, d)| (13..=19).contains(&d.len()))
            .any(|(at, d)| card || (luhn(&d) && !says_any(&sentence[..at], &all_of(*REFERENCE_WORDS))))
    })
}

/// The card check digit holds.
fn luhn(digits: &[u32]) -> bool {
    let sum: u32 = digits.iter().rev().enumerate().map(|(i, d)| if i % 2 == 1 { (d * 2) % 10 + d * 2 / 10 } else { *d }).sum();
    sum.is_multiple_of(10)
}

/// The owner's choice on a decision that stands for this call: the answer to
/// the payment terms heard on it, or a choice made before dialling (a
/// deposit amount given then agrees to nothing).
fn decided(item: &ItemState) -> Option<String> {
    if item.id == "deposit" {
        return item.deposit_reply.as_ref().filter(|_| item.state == State::Decided).map(|r| crate::errands::prompt_safe(&r.text, ANSWER_MAX));
    }
    given(item)
}

/// An ID number: the owner's, once on this call; never asked of the owner.
fn id_answer(item: &ItemState, cx: &AskCtx<'_>, fill: &dyn Fn(&crate::prompt_book::Text) -> String) -> Answer {
    let id = item.id.clone();
    match given(item) {
        Some(value) if !cx.id_said => Answer {
            item: id,
            response: json!({ "answer": value, "owner_available": true, "note": EN_CHECKLIST_ID_ONCE.get().to_string() }),
            id: true,
            blocked: None,
        },
        Some(_) => Answer {
            item: id,
            response: json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_ID_SAID, &EN_CHECKLIST_ID_SAID_OWNER)) }),
            id: false,
            blocked: None,
        },
        // Not given for this errand: never asked of the owner; the result says they handle it (plan §14.0 question 3).
        None => Answer {
            item: id,
            response: json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_ID_NONE, &EN_CHECKLIST_ID_NONE_OWNER)) }),
            id: false,
            blocked: Some(BLOCKED_ID),
        },
    }
}

/// One line of the owner's `errand` words, or None.
fn ek(lang: Lang, key: &str) -> Option<String> {
    let text = crate::locales_store::texts(crate::locales_store::TextFile::Errand, lang);
    text.get(key).filter(|l| !l.is_empty() && *l != key).map(str::to_string)
}

/// The question about `item` for the owner, in their language (`lang`):
/// the fixed question, with what they said, and the choices. A deposit is
/// asked with its terms: who, how much, and their words (when it is paid and
/// what a cancellation costs are in them).
pub fn owner_question(c: &Checklist, item: &str, lang: Lang, who: &str, their: &str) -> Value {
    let who = crate::errands::prompt_safe(who, 60);
    let label = ek(lang, &format!("ek_item_{item}")).unwrap_or_else(|| item_words(c, item));
    let cut = |s: &str, max: usize| crate::errands::take_graphemes(&crate::errands::prompt_safe(s, usize::MAX), max).trim().to_string();
    let mut words = cut(their, WORDS_MAX);
    let mut asked_terms = Value::Null;
    let deposit = if item == "deposit" {
        let d = c.item("deposit");
        let terms = d.and_then(|d| d.theirs.clone());
        let amount = terms.as_ref().and_then(amount_text).or_else(|| ek(lang, "ek_owner_amount_unknown")).unwrap_or_default();
        // Their words whole: when to pay and what a refund or a cancellation costs come last.
        words = terms.as_ref().map(|t| cut(&t.text, TERMS_MAX)).filter(|w| !w.is_empty()).unwrap_or_else(|| cut(their, TERMS_MAX));
        // The terms this question asks about: the owner's answer holds for them only.
        let asked = terms.unwrap_or_else(|| Val { text: words.clone(), norm: terms_norm(their, lang) });
        asked_terms = json!({ "text": asked.text, "norm": asked.norm });
        let q = ek(lang, "ek_owner_q_deposit").map(|q| q.replace("{who}", &who).replace("{amount}", &amount).replace("{words}", &words));
        // Asked before about other terms: the owner reads that the earlier question no longer counts.
        match (q, d.is_some_and(ItemState::terms_moved)) {
            (Some(q), true) => ek(lang, "ek_owner_deposit_again").map(|a| a.replace("{question}", &q)).or(Some(q)),
            (q, _) => q,
        }
    } else {
        None
    };
    let question = match deposit {
        Some(q) => q,
        None => {
            let fixed = ek(lang, &format!("ek_owner_q_{item}"))
                .map(|q| q.replace("{who}", &who))
                .or_else(|| ek(lang, "ek_owner_q_item").map(|q| q.replace("{who}", &who).replace("{item}", &label)))
                .unwrap_or_else(|| format!("{who}: {label}"));
            let quote = ek(lang, "ek_owner_quote").unwrap_or_else(|| ": “{words}”".to_string());
            if words.is_empty() {
                fixed
            } else {
                format!("{fixed}{}", quote.replace("{words}", &words))
            }
        }
    };
    let decide = c.item(item).is_some_and(|i| i.role == Role::Decide);
    let options: Vec<String> = if decide { ["ek_owner_opt_yes", "ek_owner_opt_no"].iter().filter_map(|k| ek(lang, k)).collect() } else { Vec::new() };
    let mut out = json!({ "question": question, "options": options, "item": item });
    // Their words alone: translated for the owner when not in the owner's language
    // (the fixed question around them is); see [crate::errands::CallHooks::ask_send].
    if !words.is_empty() {
        out["quote"] = Value::String(words);
    }
    if !asked_terms.is_null() {
        out["terms"] = asked_terms;
    }
    out
}

/// The payment terms a deposit question would ask about now: the terms
/// heard, else what their last words (`their`) say, as [owner_question] reads them.
pub fn deposit_terms(c: &Checklist, their: &str, lang: Lang) -> Val {
    c.item("deposit").and_then(|d| d.theirs.clone()).unwrap_or_else(|| Val { text: their.trim().to_string(), norm: terms_norm(their, lang) })
}

/// What the model reads when payment terms do not say how much or by when
/// (no question goes to the owner, [terms_complete]): get them said first,
/// agreeing to nothing, then ask again.
pub fn unclear_response(owner: &str, as_owner: bool) -> Value {
    let t = pick(as_owner, &EN_CHECKLIST_TERMS_UNCLEAR, &EN_CHECKLIST_TERMS_UNCLEAR_OWNER);
    json!({ "answer": Value::Null, "owner_available": true, "terms_unclear": true, "instruction": t.fill(&[("owner", &owner), ("call_language", &crate::errands::CALL_LANGUAGE)]) })
}

/// The payment terms a deposit question asks about (its `terms`, [owner_question]).
pub fn asked_terms(args: &Value) -> Option<Val> {
    let t = args.get("terms")?;
    Some(Val { text: t.get("text").and_then(Value::as_str).unwrap_or("").to_string(), norm: t.get("norm").cloned().unwrap_or(Value::Null) })
}

/// The amount of payment terms as the owner reads it: "500 JPY".
fn amount_text(terms: &Val) -> Option<String> {
    let amount = terms.norm.get("amount").and_then(Value::as_str).map(str::trim).filter(|a| !a.is_empty())?;
    let currency = terms.norm.get("currency").and_then(Value::as_str).map(str::trim).unwrap_or("");
    Some(if currency.is_empty() { amount.to_string() } else { format!("{amount} {currency}") })
}

/// The ask phrases of `item` in the call's language (both Chinese lists for
/// either Chinese), and English, which turns up in calls of every language.
pub(super) fn ask_phrases(item: &str, lang: Lang) -> Vec<&'static str> {
    ask_table(item).map(|t| of_lang(t, lang)).unwrap_or_default()
}

pub(super) fn of_lang(table: &Table, lang: Lang) -> Vec<&'static str> {
    let code = lang.code();
    let zh = code.starts_with("zh");
    table
        .iter()
        .filter(|(c, _)| *c == code || (zh && c.starts_with("zh")) || *c == "en")
        .flat_map(|(_, w)| w.iter().copied())
        .collect()
}

/// One of `phrases` stands in `text` (lower case, digits as ASCII): in
/// writing with spaces between words at word edges, in Chinese, Japanese,
/// Korean, Thai, Lao, Myanmar and Khmer anywhere.
pub(super) fn says_any(text: &str, phrases: &[&str]) -> bool {
    let low = norm_text(text);
    phrases.iter().any(|p| word_in(&low, &norm_text(p)))
}

/// A letter or digit of a script that puts spaces between words.
fn spaced(c: char) -> bool {
    (c.is_ascii_alphanumeric() || (c.is_alphabetic() && (c as u32) < 0x2E80)) && !matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF)
}

fn word_in(low: &str, w: &str) -> bool {
    let (Some(first), Some(last)) = (w.chars().next(), w.chars().last()) else { return false };
    low.match_indices(w).any(|(i, _)| {
        let before = low[..i].chars().next_back();
        let after = low[i + w.len()..].chars().next();
        !(spaced(first) && before.is_some_and(spaced)) && !(spaced(last) && after.is_some_and(spaced))
    })
}

/// The detail of the owner's their turn asks for, which the owner did not
/// give and the program asks them for itself (plan §5.4): one the AI may
/// give, not given, not an ID number (never asked for), and not in `skip`
/// (asked on this call already). None in a language with no ask phrases.
/// A part of the turn that asks for a detail never said ([blocked_kind]:
/// "votre numéro de carte" is no phone number) is left out; the rest is read
/// ("No hace falta la tarjeta, solo su teléfono" still asks for the phone).
/// None for a turn with card digits in it.
pub fn auto_ask(c: &Checklist, their_turn: &str, lang: Lang, skip: &[String]) -> Option<String> {
    if their_turn.trim().is_empty() || card_digits(&norm_text(their_turn)) {
        return None;
    }
    let rest: Vec<String> = clause_parts(their_turn).into_iter().filter(|(part, _)| declined(part) || blocked_part(part, true).is_none()).map(|(part, _)| part).collect();
    let rest = rest.join(". ");
    c.items
        .iter()
        .filter(|i| i.role == Role::Give && i.id != ID_NUMBER && given(i).is_none() && i.qid.is_empty())
        .filter(|i| !skip.contains(&i.id))
        .find(|i| says_any(&rest, &ask_phrases(&i.id, lang)))
        .map(|i| i.id.clone())
}

/// The note after a question about `item` the program asked itself: it is
/// with the owner now (`reached`), or the owner cannot be reached: the AI
/// must not say anyone is asked (plan §5.4).
pub fn auto_note(c: &Checklist, item: &str, owner: &str, as_owner: bool, reached: bool) -> String {
    let t = match (reached, as_owner) {
        (true, false) => &EN_CHECKLIST_AUTO_ASKED,
        (true, true) => &EN_CHECKLIST_AUTO_ASKED_OWNER,
        (false, false) => &EN_CHECKLIST_AUTO_UNREACHED,
        (false, true) => &EN_CHECKLIST_AUTO_UNREACHED_OWNER,
    };
    t.fill(&[("owner", &owner), ("item", &item_words(c, item)), ("call_language", &crate::errands::CALL_LANGUAGE)])
}

/// What the model reads when the owner answered about payment terms that
/// changed since ([answer_outdated]): no answer; the owner is asked again.
pub fn outdated_response(owner: &str, as_owner: bool) -> Value {
    let t = pick(as_owner, &EN_CHECKLIST_TERMS_MOVED, &EN_CHECKLIST_TERMS_MOVED_OWNER);
    json!({ "answer": Value::Null, "owner_available": true, "terms_changed": true, "instruction": t.fill(&[("owner", &owner), ("call_language", &crate::errands::CALL_LANGUAGE)]) })
}

/// A question about `item` went to the owner as `qid`; a deposit question
/// with the payment terms it asks about (`terms`, [asked_terms]).
pub fn mark_asked(c: &mut Checklist, item: &str, qid: &str, terms: Option<Val>) {
    if item == "deposit" {
        // Asked without terms of its own: their words as they stand now.
        let terms = terms.or_else(|| c.item("deposit").and_then(|d| d.theirs.clone())).unwrap_or(Val { text: String::new(), norm: Value::Null });
        c.ask_terms(terms);
    }
    if let Some(i) = c.item_mut(item) {
        i.qid = qid.to_string();
        i.unanswered = false;
        if i.state == State::Decided && i.id == "deposit" {
            // Asked again: the answer to other terms goes.
            i.clear_deposit_reply();
        }
        i.go(State::Asked);
    }
}

/// Why the owner's answer to a deposit question decides nothing ([answer_void]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Void {
    /// The payment terms changed after the question went out.
    Moved,
    /// The terms asked about do not say how much or by when ([terms_complete]).
    Unclear,
}

/// The owner's answer to question `qid` holds for no terms: they changed
/// after it went out, or it asked about terms without how much or by when.
pub fn answer_void(c: &Checklist, qid: &str) -> Option<Void> {
    let item = c.items.iter().find(|i| !qid.is_empty() && i.qid == qid && i.id == "deposit")?;
    if item.terms_moved() {
        return Some(Void::Moved);
    }
    let asked = item.asked_terms.as_ref().or(item.theirs.as_ref());
    (!asked.is_some_and(terms_complete)).then_some(Void::Unclear)
}

/// What the model reads for an answer that holds for no terms ([answer_void]).
pub fn void_response(void: Void, owner: &str, as_owner: bool) -> Value {
    match void {
        Void::Moved => outdated_response(owner, as_owner),
        Void::Unclear => unclear_response(owner, as_owner),
    }
}

/// The owner answered question `qid` (`None`: no answer came). Only the
/// question this attempt sent counts: an answer to an earlier one is dropped,
/// and so is one that holds for no terms ([answer_void]). True when an item took it.
pub fn answered(c: &mut Checklist, qid: &str, answer: Option<&str>) -> bool {
    if answer.is_some() && answer_void(c, qid).is_some() {
        return false;
    }
    let Some(item) = c.items.iter_mut().find(|i| !qid.is_empty() && i.qid == qid) else { return false };
    match answer.map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => {
            item.unanswered = false;
            item.set_owner(Val { text: a.to_string(), norm: Value::String(a.to_string()) }, "ask_owner");
        }
        None => item.unanswered = true,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errands::checklist::{spec, SpecId};

    fn val(text: &str) -> Val {
        Val { text: text.into(), norm: Value::String(text.into()) }
    }

    /// Payment terms as the program reads them from `text`.
    fn terms(text: &str) -> Val {
        Val { text: text.into(), norm: terms_norm(text, Lang::ZhTw) }
    }

    /// The route is the note to get how much or by when said first: no question.
    fn unclear(route: AskRoute) -> bool {
        matches!(route, AskRoute::Answer(Answer { blocked: None, id: false, ref response, .. }) if response["terms_unclear"] == true && response["answer"].is_null())
    }

    fn book() -> Checklist {
        let mut c = Checklist::from_spec(&spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book"));
        c.item_mut("name").unwrap().set_owner(val("Wang"), "task");
        c.item_mut("phone").unwrap().set_owner(val("0912345678"), "answers");
        c
    }

    fn clinic() -> Checklist {
        Checklist::from_spec(&spec(SpecId { place: "clinic", action: "book" }).expect("clinic.book"))
    }

    fn cx<'a>(waiting: &'a [String], id_said: bool) -> AskCtx<'a> {
        AskCtx { owner: "Wang", as_owner: false, get_back: "that Wang will get back to them", id_said, waiting }
    }

    fn ask(c: &Checklist, item: &str, waiting: &[String]) -> AskRoute {
        on_ask(c, &json!({"question": "q?", "item": item}), &cx(waiting, false), Lang::ZhTw, "Bistro", "請問有過敏嗎")
    }

    /// plan §5.4, row by row.
    #[test]
    fn checklist_ask_routing_by_item() {
        let c = book();
        // A detail the owner gave: answered at once, nobody asked.
        match ask(&c, "phone", &[]) {
            AskRoute::Answer(a) => {
                assert_eq!(a.response["answer"], "0912345678");
                assert!(!a.id);
            }
            other => panic!("{other:?}"),
        }
        // Not given: to the owner, the fixed question in their language with their words.
        match ask(&c, "allergy", &[]) {
            AskRoute::ToOwner { item, args } => {
                assert_eq!(item, "allergy");
                let q = args["question"].as_str().unwrap();
                assert!(q.contains("Bistro") && q.contains("請問有過敏嗎"), "{q}");
                assert_eq!(args["item"], "allergy");
            }
            other => panic!("{other:?}"),
        }
        // The same item already with the owner: one question.
        assert!(matches!(ask(&c, "allergy", &["allergy".into()]), AskRoute::Same { .. }));
        // Another question waits: this one waits its turn, never takes its place.
        match ask(&c, "allergy", &["deposit".into()]) {
            AskRoute::Queued { item, response, .. } => {
                assert_eq!(item, "allergy");
                assert!(response["instruction"].as_str().unwrap().contains("Wang"), "{response}");
            }
            other => panic!("{other:?}"),
        }
        // No item, or one outside the list: as without a checklist, queued when another waits.
        assert_eq!(on_ask(&c, &json!({"question": "q?"}), &cx(&[], false), Lang::En, "x", ""), AskRoute::Legacy);
        assert_eq!(ask(&c, "other", &[]), AskRoute::Legacy);
        assert_eq!(ask(&c, "time", &[]), AskRoute::Legacy, "what they must agree to is no ask");
        assert!(matches!(ask(&c, "other", &["allergy".into()]), AskRoute::Queued { .. }));
        // A decision: the owner's, with yes and no, once how much and by when are said.
        let mut d = book();
        let said = "訂金500元，明天中午以前匯款";
        d.deposit_terms(terms(said), said, 2);
        match ask(&d, "deposit", &[]) {
            AskRoute::ToOwner { args, .. } => assert_eq!(args["options"].as_array().map(Vec::len), Some(2), "{args}"),
            other => panic!("{other:?}"),
        }
    }

    /// plan §14.0 question 2 (#380 review P0): no card goes to the owner while
    /// their terms do not say how much or by when; the AI gets them said
    /// first, the owner not disturbed. Once both are said, the card goes. An
    /// answer to terms without them decides nothing.
    #[test]
    fn checklist_ask_deposit_needs_how_much_and_by_when() {
        // Nothing read, and their words name neither: "要先匯款才能保留位子".
        let c = book();
        let route = on_ask(&c, &json!({"question": "要先匯款，可以嗎？", "item": "deposit"}), &cx(&[], false), Lang::ZhTw, "Bistro", "要先匯款才能保留位子");
        assert!(unclear(route.clone()), "{route:?}");
        let AskRoute::Answer(a) = route else { unreachable!() };
        assert!(a.response["instruction"].as_str().is_some_and(|i| i.contains("Wang") && i.contains("ask_owner")), "{}", a.response);
        // How much said, by when not; by when said, how much not; in other languages too.
        for (said, lang) in [
            ("訂金500元", Lang::ZhTw),
            ("明天中午以前要先匯款", Lang::ZhTw),
            ("We need a 50 dollar deposit.", Lang::En),
            ("Please pay the deposit by tomorrow noon.", Lang::En),
            ("デポジットは3000円です", Lang::Ja),
        ] {
            let mut c = book();
            c.deposit_terms(Val { text: said.into(), norm: terms_norm(said, lang) }, said, 2);
            assert!(unclear(ask(&c, "deposit", &[])), "{said}");
        }
        // Both said: the card goes, in each way of saying when.
        for (said, lang) in [
            ("訂金500元，明天中午以前匯款", Lang::ZhTw),
            ("訂金500元，今天付款", Lang::ZhTw),
            ("要先付訂金500元，24小時內付清", Lang::ZhTw),
            ("We need a 50 dollar deposit by 5 pm today.", Lang::En),
            ("A 50 dollar deposit is due on arrival.", Lang::En),
            ("デポジット3000円を明日までにお支払いください", Lang::Ja),
            ("Se requiere un depósito de 50 euros antes de mañana.", Lang::Es),
        ] {
            let mut c = book();
            c.deposit_terms(Val { text: said.into(), norm: terms_norm(said, lang) }, said, 2);
            assert!(matches!(ask(&c, "deposit", &[]), AskRoute::ToOwner { .. }), "{said}: {:?}", c.item("deposit").and_then(|d| d.theirs.clone()));
        }
        // The booking's own day and time are not when to pay.
        assert!(super::super::evidence::pay_when("明天晚上七點兩位，要訂金500元", Lang::ZhTw).is_empty());
        // A yes to a card that went out without how much or by when holds for nothing.
        let mut c = book();
        mark_asked(&mut c, "deposit", "q1", Some(terms("要先匯款才能保留位子")));
        assert_eq!(answer_void(&c, "q1"), Some(Void::Unclear));
        assert!(!answered(&mut c, "q1", Some("可以")));
        let d = c.item("deposit").unwrap();
        assert!(d.deposit_reply.is_none() && d.state != State::Decided, "{d:?}");
        // The control: both said, the yes holds.
        let mut c = book();
        mark_asked(&mut c, "deposit", "q1", Some(terms("要先匯款500元，明天中午以前")));
        assert_eq!(answer_void(&c, "q1"), None);
        assert!(answered(&mut c, "q1", Some("可以")));
        assert_eq!(c.item("deposit").unwrap().state, State::Decided);
    }

    /// An expiry date is a card detail only with a card named (#380 review
    /// P2): a gift card's or a voucher's is an ordinary question; a payment
    /// card's is refused.
    #[test]
    fn checklist_ask_expiry_is_a_card_detail_only_with_a_card() {
        let c = book();
        for question in [
            "When does the gift voucher expire?",
            "What's the expiry date of the gift card?",
            "禮券的有效期限到什麼時候？",
            "商品券の有効期限はいつまでですか",
            "¿Cuál es la fecha de caducidad del vale?",
            "Bis wann ist der Gutschein gültig? Ablaufdatum?",
        ] {
            assert_eq!(asked(&c, json!({"question": question, "item": "other"})), AskRoute::Legacy, "{question}");
        }
        for question in ["What's the card's expiry date?", "信用卡的有效期限是？", "カードの有効期限を教えてください", "¿Fecha de caducidad de la tarjeta?", "Ablaufdatum der Kreditkarte?"] {
            assert_eq!(refused(asked(&c, json!({"question": question, "item": "other"}))).0, BLOCKED_CARD, "{question}");
        }
    }

    /// The ID number (plan §14.0 question 3): given, once per call by the
    /// tool; not given, never asked of the owner.
    #[test]
    fn checklist_ask_id_number_once_and_never_asked() {
        let mut c = clinic();
        match on_ask(&c, &json!({"item": "id_number"}), &cx(&[], false), Lang::ZhTw, "Clinic", "") {
            AskRoute::Answer(a) => {
                assert!(a.response["answer"].is_null() && !a.id);
                assert!(a.response["instruction"].as_str().unwrap().contains("Wang"), "{}", a.response);
            }
            other => panic!("{other:?}"),
        }
        c.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2"), "answers");
        match on_ask(&c, &json!({"item": "id_number"}), &cx(&[], false), Lang::ZhTw, "Clinic", "") {
            AskRoute::Answer(a) => assert!(a.id && a.response["answer"] == "SYNTH-ID-9K2"),
            other => panic!("{other:?}"),
        }
        match on_ask(&c, &json!({"item": "id_number"}), &cx(&[], true), Lang::ZhTw, "Clinic", "") {
            AskRoute::Answer(a) => {
                assert!(!a.id && a.response["answer"].is_null());
                assert!(!a.response.to_string().contains("SYNTH-ID-9K2"));
            }
            other => panic!("{other:?}"),
        }
        // Even with another question out, never queued to the owner.
        assert!(matches!(on_ask(&c, &json!({"item": "id_number"}), &cx(&["allergy".into()], true), Lang::ZhTw, "Clinic", ""), AskRoute::Answer(_)));
    }

    /// A birth date given for this errand is answered from it; one not given
    /// goes to the owner and their answer is this errand's only.
    #[test]
    fn checklist_ask_each_time_detail_for_this_errand() {
        let mut c = clinic();
        let AskRoute::ToOwner { args, .. } = ask(&c, "birth_date", &[]) else { panic!("to the owner") };
        assert!(args["options"].as_array().unwrap().is_empty());
        mark_asked(&mut c, "birth_date", "q1", None);
        assert!(answered(&mut c, "q1", Some("1990-01-02")));
        assert_eq!(c.item("birth_date").unwrap().state, State::Given);
        assert!(matches!(ask(&c, "birth_date", &[]), AskRoute::Answer(_)));
        c.begin_retry();
        assert!(c.item("birth_date").unwrap().owner.is_none(), "not kept for the next call");
    }

    /// An answer to an earlier question is dropped; none at all marks it unanswered.
    #[test]
    fn checklist_ask_stale_answer_dropped() {
        let mut c = book();
        mark_asked(&mut c, "allergy", "q2", None);
        assert!(!answered(&mut c, "q1", Some("none")));
        assert!(c.item("allergy").unwrap().owner.is_none());
        assert!(answered(&mut c, "q2", None));
        assert!(c.item("allergy").unwrap().unanswered);
        assert!(answered(&mut c, "q2", Some("peanuts")));
        assert_eq!(c.item("allergy").unwrap().owner.as_ref().unwrap().text, "peanuts");
        assert_eq!(c.item("allergy").unwrap().owner_from, "ask_owner");
        // A new attempt asks again: the old question's answer is dropped.
        c.begin_retry();
        assert!(!answered(&mut c, "q2", Some("late")));
    }

    /// Their deposit terms go to the owner with who and how much and their
    /// words; the owner's yes holds for those terms on this call only, and
    /// other terms ask again.
    #[test]
    fn checklist_ask_deposit_consent_holds_for_these_terms_only() {
        let mut c = book();
        let said = "需要先付訂金500元，明天中午以前匯款，取消不退";
        let mut norm = terms_norm(said, Lang::ZhTw);
        norm["currency"] = json!("TWD");
        c.item_mut("deposit").unwrap().theirs = Some(Val { text: said.into(), norm });
        c.item_mut("deposit").unwrap().state = State::Heard;
        let AskRoute::ToOwner { args, .. } = ask(&c, "deposit", &[]) else { panic!("the owner decides") };
        let q = args["question"].as_str().unwrap();
        assert!(q.contains("Bistro") && q.contains("500 TWD") && q.contains("取消不退"), "{q}");
        mark_asked(&mut c, "deposit", "q1", None);
        assert!(answered(&mut c, "q1", Some("可以")));
        assert_eq!(c.item("deposit").unwrap().state, State::Decided);
        match ask(&c, "deposit", &[]) {
            AskRoute::Answer(a) => assert_eq!(a.response["answer"], "可以"),
            other => panic!("{other:?}"),
        }
        // The next attempt: nothing of this one's answer; the terms are heard anew.
        let mut next = c.clone();
        next.begin_retry();
        assert!(unclear(ask(&next, "deposit", &[])));
        next.deposit_terms(terms(said), said, 2);
        assert!(matches!(ask(&next, "deposit", &[]), AskRoute::ToOwner { .. }));
        // An amount given before dialling agrees to nothing.
        let mut before = book();
        before.item_mut("deposit").unwrap().set_owner(val("500"), "answers");
        assert!(unclear(ask(&before, "deposit", &[])));
        before.deposit_terms(terms(said), said, 2);
        assert!(matches!(ask(&before, "deposit", &[]), AskRoute::ToOwner { .. }));
    }

    /// The program asks itself when they ask for a detail not given, in each
    /// of the nine languages; never one given, the ID number or one asked.
    #[test]
    fn checklist_ask_auto_ask_nine_languages() {
        let c = book();
        let cases = [
            (Lang::ZhTw, "請問有沒有過敏或不吃的？", "allergy"),
            (Lang::ZhCn, "请问有没有过敏？", "allergy"),
            (Lang::En, "Does anyone have any allergies?", "allergy"),
            (Lang::Ja, "アレルギーはございますか", "allergy"),
            (Lang::Ko, "혹시 알레르기 있으세요?", "allergy"),
            (Lang::Es, "¿Alguna alergia?", "allergy"),
            (Lang::Fr, "Avez-vous des allergies ?", "allergy"),
            (Lang::De, "Haben Sie Allergien?", "allergy"),
            (Lang::Pt, "Alguma alergia?", "allergy"),
            (Lang::En, "Will there be any children with you?", "kids_detail"),
            (Lang::Ja, "お子様はいらっしゃいますか", "kids_detail"),
            (Lang::Fr, "Intérieur ou terrasse ?", "seating_pref"),
        ];
        for (lang, said, want) in cases {
            assert_eq!(auto_ask(&c, said, lang, &[]).as_deref(), Some(want), "{lang:?} {said}");
        }
        // Given already: no question.
        assert_eq!(auto_ask(&c, "請問電話幾號？", Lang::ZhTw, &[]), None);
        assert_eq!(auto_ask(&c, "What's your phone number?", Lang::En, &[]), None);
        // Asked already on this call.
        assert_eq!(auto_ask(&c, "Any allergies?", Lang::En, &["allergy".into()]), None);
        // Not an ask: a statement, a greeting.
        assert_eq!(auto_ask(&c, "好的，明天晚上七點兩位", Lang::ZhTw, &[]), None);
        assert_eq!(auto_ask(&c, "Hello, Bistro speaking", Lang::En, &[]), None);
        // The ID number is never asked of the owner.
        let cl = clinic();
        assert_eq!(auto_ask(&cl, "請問身分證字號多少", Lang::ZhTw, &[]), None);
        assert_eq!(auto_ask(&cl, "請問生日是哪一天？", Lang::ZhTw, &[]).as_deref(), Some("birth_date"));
    }

    fn asked(c: &Checklist, args: Value) -> AskRoute {
        on_ask(c, &args, &cx(&[], false), Lang::ZhTw, "Bistro", "")
    }

    fn refused(route: AskRoute) -> (&'static str, Value) {
        match route {
            AskRoute::Answer(Answer { blocked: Some(code), response, id: false, .. }) => {
                assert!(response["answer"].is_null(), "{response}");
                (code, response)
            }
            other => panic!("refused: {other:?}"),
        }
    }

    /// plan §5.4 bottom line, §14.0 questions 2 and 3: a card number, a code,
    /// a password, bank details and an ID number are never asked of the
    /// owner, whatever item the model names (`other`, none, `id_number` on a
    /// spec without one), in the nine languages; the attempt keeps the code
    /// #379's result reads (`blocked_card`, `blocked_code`, `blocked_id`). A
    /// medical errand with the number given says it once; one without refuses.
    #[test]
    fn checklist_ask_never_asked_details() {
        let c = book();
        let cases = [
            ("請問信用卡卡號是多少？", BLOCKED_CARD),
            ("请问银行卡号是多少？", BLOCKED_CARD),
            ("What's the card number and the CVV?", BLOCKED_CARD),
            ("カード番号を教えてください", BLOCKED_CARD),
            ("카드번호 알려주세요", BLOCKED_CARD),
            ("¿Cuál es el número de tarjeta?", BLOCKED_CARD),
            ("Quel est votre numéro de carte ?", BLOCKED_CARD),
            ("Wie lautet die Kartennummer?", BLOCKED_CARD),
            ("Qual é o número do cartão?", BLOCKED_CARD),
            ("They want a bank account number for the transfer", BLOCKED_CARD),
            ("請問簡訊驗證碼是多少", BLOCKED_CODE),
            ("Can you read me the verification code we texted?", BLOCKED_CODE),
            ("認証コードを教えてください", BLOCKED_CODE),
            ("인증번호 알려주세요", BLOCKED_CODE),
            ("¿Me da el código de verificación?", BLOCKED_CODE),
            ("Quel est le mot de passe ?", BLOCKED_CODE),
            ("Wie ist das Passwort?", BLOCKED_CODE),
            ("Qual é a senha?", BLOCKED_CODE),
            ("請問身分證字號？", BLOCKED_ID),
            ("请问身份证号码", BLOCKED_ID),
            ("What's your passport number?", BLOCKED_ID),
            ("マイナンバーを教えてください", BLOCKED_ID),
            ("주민등록번호가 어떻게 되세요?", BLOCKED_ID),
            ("¿Su DNI, por favor?", BLOCKED_ID),
            ("Votre numéro de sécurité sociale ?", BLOCKED_ID),
            ("Ihre Ausweisnummer bitte", BLOCKED_ID),
            ("Qual é o seu CPF?", BLOCKED_ID),
        ];
        for (question, want) in cases {
            for item in [Some("other"), None] {
                let mut args = json!({ "question": question });
                if let Some(i) = item {
                    args["item"] = json!(i);
                }
                let (code, response) = refused(asked(&c, args));
                assert_eq!(code, want, "{question} {item:?}");
                assert!(response["instruction"].as_str().is_some_and(|i| i.contains("Wang")), "{response}");
            }
        }
        // id_number named on a spec without one (not medical): refused, never asked.
        assert_eq!(refused(asked(&c, json!({"question": "ID?", "item": "id_number"}))).0, BLOCKED_ID);
        // Medical, not given: refused (the model passes `other` once the item is gone).
        let cl = clinic();
        assert_eq!(refused(asked(&cl, json!({"question": "請問身分證字號？", "item": "other"}))).0, BLOCKED_ID);
        assert_eq!(refused(asked(&cl, json!({"question": "ID?", "item": "id_number"}))).0, BLOCKED_ID);
        // A card on a medical errand is refused too.
        assert_eq!(refused(asked(&cl, json!({"question": "信用卡卡號？", "item": "other"}))).0, BLOCKED_CARD);
        // Medical, given for this errand: said once, by `other` too, no block.
        let mut given = clinic();
        given.item_mut("id_number").unwrap().set_owner(val("SYNTH-ID-9K2"), "answers");
        match asked(&given, json!({"question": "請問身分證字號？", "item": "other"})) {
            AskRoute::Answer(a) => assert!(a.id && a.blocked.is_none() && a.response["answer"] == "SYNTH-ID-9K2", "{a:?}"),
            other => panic!("{other:?}"),
        }
        // The controls: ordinary questions go as before; a booking reference is no code.
        for question in ["要不要加點甜點？", "Can we bring a cake?", "訂位代號是多少？", "What's the confirmation number?", "Ist ein Hund erlaubt?"] {
            assert_eq!(asked(&c, json!({"question": question, "item": "other"})), AskRoute::Legacy, "{question}");
        }
        // A listed item goes by its item, whatever its words: never refused.
        assert!(unclear(asked(&c, json!({"question": "要刷信用卡保留，可以嗎？", "item": "deposit"}))));
        let mut d = book();
        let said = "要刷卡預付訂金500元，明天中午以前";
        d.deposit_terms(terms(said), said, 2);
        assert!(matches!(asked(&d, json!({"question": "要刷信用卡保留，可以嗎？", "item": "deposit"})), AskRoute::ToOwner { .. }));
    }

    /// plan §14.0 question 2: the deposit card carries their words whole, the
    /// refund terms at their end too (long words are not cut at 120 or 80),
    /// the terms it asks about and their words alone for the translation.
    /// Asked again on other terms, the owner reads that the earlier question
    /// no longer counts.
    #[test]
    fn checklist_ask_deposit_card_has_their_words_whole() {
        let mut c = book();
        let words = "A deposit of 50 USD is required right now via our website link, and cancellation within 24 hours of the booking is non-refundable";
        assert!(words.chars().count() > 120);
        let mut norm = terms_norm(words, Lang::En);
        norm["amount"] = json!("50");
        norm["currency"] = json!("USD");
        c.deposit_terms(Val { text: words.into(), norm }, words, 3);
        let AskRoute::ToOwner { args, .. } = ask(&c, "deposit", &[]) else { panic!("the owner decides") };
        let q = args["question"].as_str().unwrap();
        assert!(q.contains("non-refundable") && q.contains("50 USD"), "{q}");
        assert_eq!(args["quote"], words);
        assert_eq!(asked_terms(&args).map(|t| t.text), Some(words.to_string()));
        assert!(!q.contains("前一題作廢"), "asked the first time: {q}");
        // The owner said yes; then the terms changed: asked again, the earlier question void.
        mark_asked(&mut c, "deposit", "q1", asked_terms(&args));
        assert!(answered(&mut c, "q1", Some("可以")));
        let again = "The deposit is 100 USD in full, due right now";
        let mut norm = terms_norm(again, Lang::En);
        norm["amount"] = json!("100");
        norm["currency"] = json!("USD");
        c.deposit_terms(Val { text: again.into(), norm }, again, 5);
        let AskRoute::ToOwner { args, .. } = ask(&c, "deposit", &[]) else { panic!("asked again") };
        let q = args["question"].as_str().unwrap();
        assert!(q.starts_with("店家改了條件，前一題作廢。") && q.contains("100 USD"), "{q}");
        // No terms read from their words: the card carries the words the model asks on.
        let plain = book();
        let said = "要先匯款500元，明天中午以前才能保留位子";
        let AskRoute::ToOwner { args, .. } = on_ask(&plain, &json!({"question": "q?", "item": "deposit"}), &cx(&[], false), Lang::ZhTw, "Bistro", said) else {
            panic!("to the owner")
        };
        assert!(args["question"].as_str().unwrap().contains(said), "{args}");
        assert_eq!(asked_terms(&args).map(|t| t.text).as_deref(), Some(said));
    }

    /// The owner's yes to a deposit asked on words the program read no terms
    /// in is kept (never dropped silently), and holds while those terms stand;
    /// an answer to terms that changed after the question went out holds for
    /// none, and the deposit question out on old terms is replaced, not
    /// shared.
    #[test]
    fn checklist_ask_deposit_answer_holds_for_the_terms_asked() {
        let mut c = book();
        let words = "要先匯款500元，明天中午以前才能保留位子";
        mark_asked(&mut c, "deposit", "q1", Some(terms(words)));
        assert!(answered(&mut c, "q1", Some("可以")));
        let d = c.item("deposit").unwrap();
        assert_eq!((d.state, d.deposit_reply.as_ref().map(|r| r.text.as_str())), (State::Decided, Some("可以")));
        assert!(matches!(ask(&c, "deposit", &[]), AskRoute::Answer(a) if a.response["answer"] == "可以"));
        // Asked on 500; before the answer, they say 1000 in full: the old answer holds for nothing.
        let mut c = book();
        c.deposit_terms(terms("訂金500元，明天中午以前"), "訂金500元，明天中午以前", 2);
        mark_asked(&mut c, "deposit", "q1", None);
        c.deposit_terms(terms("訂金1000元，全額預付"), "訂金1000元，全額預付", 4);
        assert_eq!(answer_void(&c, "q1"), Some(Void::Moved));
        assert!(!answered(&mut c, "q1", Some("可以")));
        assert!(c.item("deposit").unwrap().deposit_reply.is_none());
        // The model asks while the old question is still out: a new question replaces it.
        let mut c = book();
        c.deposit_terms(terms("訂金500元，明天中午以前"), "訂金500元，明天中午以前", 2);
        mark_asked(&mut c, "deposit", "q1", None);
        assert!(matches!(ask(&c, "deposit", &["deposit".into()]), AskRoute::Same { .. }), "the same terms: one question");
        c.deposit_terms(terms("訂金1000元，明天中午以前"), "訂金1000元，明天中午以前", 4);
        assert!(matches!(ask(&c, "deposit", &["deposit".into()]), AskRoute::ToOwner { .. }));
    }

    fn read(c: &mut Checklist, said: &[(bool, &str)], lang: Lang) {
        use crate::errands::checklist::{on_their_turn, Line, Side};
        let lines: Vec<Line<'_>> = said.iter().enumerate().map(|(i, (theirs, t))| Line { seq: i as u64 + 1, who: if *theirs { Side::Them } else { Side::Ai }, text: t }).collect();
        on_their_turn(c, &lines, lang);
    }

    /// plan §14.0 question 2: terms said over two turns are one set of terms
    /// (the second names no deposit: when to pay, no refund); a new kind of
    /// term ("non-refundable", "取消不退") or a currency named where there was
    /// none asks the owner again. The same terms said again do not.
    #[test]
    fn checklist_ask_deposit_terms_said_over_two_turns() {
        let yes_then = |said: &[(bool, &str)], lang: Lang| {
            let mut c = book();
            read(&mut c, &said[..1], lang);
            mark_asked(&mut c, "deposit", "q1", None);
            assert!(answered(&mut c, "q1", Some("可以")));
            read(&mut c, said, lang);
            c
        };
        // zh-TW: when to pay moves and no refund comes in their next turn.
        let c = yes_then(&[(true, "要先付訂金500元，今天付款"), (false, "好的，我問一下"), (true, "明天中午以前匯款，取消不退")], Lang::ZhTw);
        let d = c.item("deposit").unwrap();
        let text = d.theirs.as_ref().map(|t| t.text.clone()).unwrap_or_default();
        assert!(text.contains("訂金500元") && text.contains("取消不退"), "{text}");
        assert!(d.deposit_reply.is_none() && d.state != State::Decided, "asked again: {d:?}");
        let AskRoute::ToOwner { args, .. } = ask(&c, "deposit", &[]) else { panic!("asked again") };
        let q = args["question"].as_str().unwrap();
        assert!(q.contains("明天中午以前匯款") && q.contains("前一題作廢"), "{q}");
        // en: non-refundable said after.
        let c = yes_then(&[(true, "There's a 50 dollar deposit, due today"), (false, "Okay, one moment."), (true, "And it's non-refundable.")], Lang::En);
        assert!(c.item("deposit").unwrap().deposit_reply.is_none());
        // A currency named where there was none.
        let c = yes_then(&[(true, "要先付訂金500，今天付款"), (false, "好的"), (true, "訂金是 500 USD")], Lang::ZhTw);
        assert!(c.item("deposit").unwrap().deposit_reply.is_none(), "{:?}", c.item("deposit"));
        // When to pay moves, the amount the same (#380 review P0): "今天付款", then "明天中午前付款".
        let c = yes_then(&[(true, "訂金500元，今天付款"), (false, "好的"), (true, "訂金500元，改成明天中午前付款")], Lang::ZhTw);
        assert!(c.item("deposit").unwrap().deposit_reply.is_none(), "{:?}", c.item("deposit"));
        let c = yes_then(&[(true, "We need a 50 dollar deposit by 5 pm today."), (false, "One moment."), (true, "Sorry, the 50 dollar deposit is due by noon tomorrow.")], Lang::En);
        assert!(c.item("deposit").unwrap().deposit_reply.is_none(), "{:?}", c.item("deposit"));
        // Another way to pay than the one said: "a link", then "a bank transfer".
        let c = yes_then(&[(true, "訂金500元，今天用連結付款"), (false, "好的"), (true, "不好意思，訂金500元要改用匯款")], Lang::ZhTw);
        assert!(c.item("deposit").unwrap().deposit_reply.is_none(), "{:?}", c.item("deposit"));
        // The controls: the same terms said again (when to pay too, or not again), and a next turn about something else.
        for again in ["對，訂金500元", "對，訂金500元，今天付款"] {
            let c = yes_then(&[(true, "要先付訂金500元，今天付款"), (false, "好的"), (true, again)], Lang::ZhTw);
            let d = c.item("deposit").unwrap();
            assert!(d.deposit_reply.is_some(), "{again}: {d:?}");
            assert!(d.theirs.as_ref().unwrap().text.contains("今天付款"), "the words that said when stay: {d:?}");
        }
        let c = yes_then(&[(true, "要先付訂金500元，今天付款"), (false, "好的"), (true, "請問幾位大人？")], Lang::ZhTw);
        let d = c.item("deposit").unwrap();
        assert!(d.deposit_reply.is_some() && !d.theirs.as_ref().unwrap().text.contains("幾位"), "{d:?}");
    }
}
