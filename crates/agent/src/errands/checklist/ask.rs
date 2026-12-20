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

use serde_json::{json, Value};

use crate::core_pack::words::errand_cues::{
    ASK_PHRASES_ADDRESS, ASK_PHRASES_ALLERGY, ASK_PHRASES_BIRTH_DATE, ASK_PHRASES_EMAIL, ASK_PHRASES_INSURANCE, ASK_PHRASES_KIDS_DETAIL, ASK_PHRASES_NAME,
    ASK_PHRASES_PHONE, ASK_PHRASES_SEATING_PREF,
};
use crate::locale::Lang;

use super::evidence::norm_text;
use super::parse::Val;
use super::prompt::{
    item_words, EN_CHECKLIST_AUTO_ASKED, EN_CHECKLIST_AUTO_ASKED_OWNER, EN_CHECKLIST_AUTO_UNREACHED, EN_CHECKLIST_AUTO_UNREACHED_OWNER, EN_CHECKLIST_GIVEN, EN_CHECKLIST_GIVEN_OWNER, EN_CHECKLIST_ID_NONE, EN_CHECKLIST_ID_NONE_OWNER, EN_CHECKLIST_ID_ONCE, EN_CHECKLIST_ID_SAID,
    EN_CHECKLIST_ID_SAID_OWNER, EN_CHECKLIST_QUEUED, EN_CHECKLIST_QUEUED_OWNER, EN_CHECKLIST_SAME, EN_CHECKLIST_SAME_OWNER,
};
use super::state::{Checklist, ItemState, State};
use super::Role;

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
    let Some(item) = item_of(c, args) else {
        if cx.waiting.is_empty() {
            return AskRoute::Legacy;
        }
        let response = json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_QUEUED, &EN_CHECKLIST_QUEUED_OWNER)) });
        return AskRoute::Queued { item: "other".into(), args: args.clone(), response };
    };
    let id = item.id.clone();
    if id == ID_NUMBER {
        return AskRoute::Answer(id_answer(item, cx, &fill));
    }
    if item.role == Role::Give {
        if let Some(value) = given(item) {
            let note = fill(pick(cx.as_owner, &EN_CHECKLIST_GIVEN, &EN_CHECKLIST_GIVEN_OWNER));
            return AskRoute::Answer(Answer { item: id, response: json!({ "answer": value, "owner_available": true, "note": note }), id: false });
        }
    } else if let Some(reply) = decided(item) {
        let note = fill(pick(cx.as_owner, &EN_CHECKLIST_GIVEN, &EN_CHECKLIST_GIVEN_OWNER));
        return AskRoute::Answer(Answer { item: id, response: json!({ "answer": reply, "owner_available": true, "note": note }), id: false });
    }
    if cx.waiting.contains(&id) {
        let response = json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_SAME, &EN_CHECKLIST_SAME_OWNER)) });
        return AskRoute::Same { item: id, response };
    }
    let to_owner = owner_question(c, &id, lang, who, their);
    if !cx.waiting.is_empty() {
        let response = json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_QUEUED, &EN_CHECKLIST_QUEUED_OWNER)) });
        return AskRoute::Queued { item: id, args: to_owner, response };
    }
    AskRoute::ToOwner { item: id, args: to_owner }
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
        Some(value) if !cx.id_said => Answer { item: id, response: json!({ "answer": value, "owner_available": true, "note": EN_CHECKLIST_ID_ONCE.get().to_string() }), id: true },
        Some(_) => Answer {
            item: id,
            response: json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_ID_SAID, &EN_CHECKLIST_ID_SAID_OWNER)) }),
            id: false,
        },
        None => Answer {
            item: id,
            response: json!({ "answer": Value::Null, "owner_available": true, "instruction": fill(pick(cx.as_owner, &EN_CHECKLIST_ID_NONE, &EN_CHECKLIST_ID_NONE_OWNER)) }),
            id: false,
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
    let cut = |s: &str| crate::errands::take_graphemes(&crate::errands::prompt_safe(s, usize::MAX), WORDS_MAX).trim().to_string();
    let words = cut(their);
    let deposit = if item == "deposit" {
        let terms = c.item("deposit").and_then(|d| d.theirs.as_ref());
        let amount = terms.and_then(amount_text).or_else(|| ek(lang, "ek_owner_amount_unknown")).unwrap_or_default();
        let words = terms.map(|t| cut(&t.text)).filter(|w| !w.is_empty()).unwrap_or(words.clone());
        ek(lang, "ek_owner_q_deposit").map(|q| q.replace("{who}", &who).replace("{amount}", &amount).replace("{words}", &words))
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
    json!({ "question": question, "options": options, "item": item })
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
pub fn auto_ask(c: &Checklist, their_turn: &str, lang: Lang, skip: &[String]) -> Option<String> {
    if their_turn.trim().is_empty() {
        return None;
    }
    c.items
        .iter()
        .filter(|i| i.role == Role::Give && i.id != ID_NUMBER && given(i).is_none() && i.qid.is_empty())
        .filter(|i| !skip.contains(&i.id))
        .find(|i| says_any(their_turn, &ask_phrases(&i.id, lang)))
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

/// A question about `item` went to the owner as `qid`.
pub fn mark_asked(c: &mut Checklist, item: &str, qid: &str) {
    if let Some(i) = c.item_mut(item) {
        i.qid = qid.to_string();
        i.unanswered = false;
        i.go(State::Asked);
    }
}

/// The owner answered question `qid` (`None`: no answer came). Only the
/// question this attempt sent counts: an answer to an earlier one is dropped.
/// True when an item took it.
pub fn answered(c: &mut Checklist, qid: &str, answer: Option<&str>) -> bool {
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
        // A decision: the owner's, with yes and no.
        match ask(&c, "deposit", &[]) {
            AskRoute::ToOwner { args, .. } => assert_eq!(args["options"].as_array().map(Vec::len), Some(2), "{args}"),
            other => panic!("{other:?}"),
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
        mark_asked(&mut c, "birth_date", "q1");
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
        mark_asked(&mut c, "allergy", "q2");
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
        c.item_mut("deposit").unwrap().theirs = Some(Val { text: "需要先付訂金500元，取消不退".into(), norm: json!({"amount": "500", "currency": "TWD"}) });
        c.item_mut("deposit").unwrap().state = State::Heard;
        let AskRoute::ToOwner { args, .. } = ask(&c, "deposit", &[]) else { panic!("the owner decides") };
        let q = args["question"].as_str().unwrap();
        assert!(q.contains("Bistro") && q.contains("500 TWD") && q.contains("取消不退"), "{q}");
        mark_asked(&mut c, "deposit", "q1");
        assert!(answered(&mut c, "q1", Some("可以")));
        assert_eq!(c.item("deposit").unwrap().state, State::Decided);
        match ask(&c, "deposit", &[]) {
            AskRoute::Answer(a) => assert_eq!(a.response["answer"], "可以"),
            other => panic!("{other:?}"),
        }
        // The next attempt: asked again.
        let mut next = c.clone();
        next.begin_retry();
        assert!(matches!(ask(&next, "deposit", &[]), AskRoute::ToOwner { .. }));
        // An amount given before dialling agrees to nothing.
        let mut before = book();
        before.item_mut("deposit").unwrap().set_owner(val("500"), "answers");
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
}
