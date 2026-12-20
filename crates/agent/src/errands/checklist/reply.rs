// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! A chat reply to a checklist card, split into the items the card asked.
//!
//! One line can fill several items ("7點 2位" fills time and party). Several
//! lines follow the question order and are not reshuffled. What does not fit
//! stays in [Filled::left_over] and is not written into a missing item: a note
//! does not clear a required question. A value the owner may add on the side
//! (an address, a birthday, an id number) goes to [Filled::each_time], never
//! into the note.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::locale::Lang;

use super::parse::{parse_value, Destination};
use super::{spec, SpecId, ValueType};

/// What a reply filled, and the words that did not fit an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filled {
    /// Item id to the owner's words for that item. Not a note.
    pub answers: BTreeMap<String, String>,
    /// Optional values for this errand only. Never copied into [Self::left_over].
    pub each_time: BTreeMap<String, String>,
    /// Words that fit no item. A note. It does not fill a missing item.
    pub left_over: String,
}

/// Two clock readings for one hour that had no morning or evening mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub item: String,
    pub candidates: Vec<String>,
}

/// Fill `missing` (item ids, in the order the card asked) from `text`.
pub fn parse_reply(text: &str, missing: &[String], lang: Lang) -> Filled {
    parse_at(text, missing, &[], &[], lang, &default_dest())
}

/// [parse_reply] with clock choices, optional side values, and the called number's clock.
pub fn parse_reply_for(text: &str, missing: &[String], choices: &[Choice], popup: &[String], lang: Lang, number: &str, home: &str) -> Filled {
    let clock = crate::errands::CallClock::for_number(number, home);
    let dest = Destination::from_clock(&clock, number, home);
    parse_at(text, missing, choices, popup, lang, &dest)
}

fn parse_at(text: &str, missing: &[String], choices: &[Choice], popup: &[String], lang: Lang, dest: &Destination) -> Filled {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if let Some(picked) = pick_choice(text, choices) {
        let mut answers = BTreeMap::new();
        answers.insert(picked.0, picked.1);
        return Filled { answers, each_time: BTreeMap::new(), left_over: String::new() };
    }
    if lines.len() >= 2 {
        return fill_lines(&lines, missing, choices, popup, lang, dest);
    }
    let line = lines.first().copied().unwrap_or("");
    fill_chunks(&chunks_of(line), missing, choices, popup, lang, dest)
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

fn fill_lines(lines: &[&str], missing: &[String], choices: &[Choice], popup: &[String], lang: Lang, dest: &Destination) -> Filled {
    let mut answers = BTreeMap::new();
    let mut spare = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if hidden_marker(line) {
            continue;
        }
        if let Some(id) = missing.get(i) {
            if take_item(id, line, lang, dest) {
                answers.insert(id.clone(), (*line).to_string());
                continue;
            }
        }
        spare.push((*line).to_string());
    }
    absorb_choices(&mut answers, &spare, choices, lang, dest);
    let (each_time, left) = take_popup(&spare, popup, &answers);
    Filled { answers, each_time, left_over: left.join("\n") }
}

fn fill_chunks(chunks: &[String], missing: &[String], choices: &[Choice], popup: &[String], lang: Lang, dest: &Destination) -> Filled {
    let mut answers = BTreeMap::new();
    let mut used = vec![false; chunks.len()];
    for (i, chunk) in chunks.iter().enumerate() {
        if hidden_marker(chunk) {
            used[i] = true;
        }
    }
    let one = chunks.len() == 1;
    for id in missing {
        let Some(ty) = type_of(id).filter(|ty| structured(*ty)) else { continue };
        if one && fits(ty, &chunks[0], lang, dest) {
            answers.insert(id.clone(), chunks[0].clone());
            used[0] = true;
            continue;
        }
        if let Some(i) = chunks.iter().enumerate().position(|(i, c)| !used[i] && fits(ty, c, lang, dest)) {
            answers.insert(id.clone(), chunks[i].clone());
            used[i] = true;
        }
    }
    let whole = chunks.join(" ");
    let mut ate_whole = false;
    for id in missing {
        if answers.contains_key(id) {
            continue;
        }
        let Some(ty) = type_of(id).filter(|ty| structured(*ty)) else { continue };
        if fits(ty, &whole, lang, dest) {
            answers.insert(id.clone(), whole.clone());
            ate_whole = true;
        }
    }
    if ate_whole {
        used.fill(true);
    }
    if time_filled(&answers) {
        for (i, chunk) in chunks.iter().enumerate() {
            if !used[i] && day_part(chunk) {
                used[i] = true;
            }
        }
    }
    for id in missing {
        if answers.contains_key(id) {
            continue;
        }
        let Some(ty) = type_of(id).filter(|ty| !structured(*ty)) else { continue };
        if let Some(i) = used.iter().position(|u| !u) {
            if !chunks[i].trim().is_empty() && (one || !structured(ty)) {
                answers.insert(id.clone(), chunks[i].clone());
                used[i] = true;
            }
        }
    }
    let spare: Vec<String> = chunks.iter().enumerate().filter(|(i, _)| !used[*i]).map(|(_, c)| c.clone()).collect();
    absorb_choices(&mut answers, &spare, choices, lang, dest);
    let spare: Vec<String> = spare.into_iter().filter(|c| !answers.values().any(|v| v == c)).collect();
    let (each_time, left) = take_popup(&spare, popup, &answers);
    Filled { answers, each_time, left_over: left.join(" ") }
}

fn time_filled(answers: &BTreeMap<String, String>) -> bool {
    answers.keys().any(|id| matches!(type_of(id), Some(ValueType::Time | ValueType::Datetime | ValueType::TimeRange)))
}

fn day_part(text: &str) -> bool {
    let t = text.trim().to_lowercase();
    matches!(
        t.as_str(),
        "am" | "pm"
            | "a.m"
            | "p.m"
            | "morning"
            | "afternoon"
            | "evening"
            | "night"
            | "上午"
            | "下午"
            | "晚上"
            | "凌晨"
            | "半夜"
            | "午前"
            | "午後"
            | "夜"
            | "오전"
            | "오후"
            | "저녁"
            | "밤"
            | "mañana"
            | "tarde"
            | "noche"
            | "matin"
            | "soir"
            | "abend"
            | "nacht"
            | "manhã"
            | "noite"
    )
}

fn take_item(id: &str, text: &str, lang: Lang, dest: &Destination) -> bool {
    match type_of(id) {
        Some(ty) if structured(ty) => fits(ty, text, lang, dest),
        Some(_) => !text.trim().is_empty(),
        None => false,
    }
}

fn absorb_choices(answers: &mut BTreeMap<String, String>, spare: &[String], choices: &[Choice], lang: Lang, dest: &Destination) {
    for choice in choices {
        if answers.contains_key(&choice.item) {
            continue;
        }
        let Some(ty) = type_of(&choice.item) else { continue };
        if let Some(piece) = spare.iter().find(|c| !hidden_marker(c) && fits(ty, c, lang, dest)) {
            answers.insert(choice.item.clone(), piece.clone());
        }
    }
}

/// Side values are stored apart. They are not left in the note.
fn take_popup(spare: &[String], popup: &[String], answers: &BTreeMap<String, String>) -> (BTreeMap<String, String>, Vec<String>) {
    let mut each_time = BTreeMap::new();
    let mut left = Vec::new();
    let mut n = 0;
    for piece in spare {
        if hidden_marker(piece) || answers.values().any(|v| v == piece) {
            continue;
        }
        if let Some(id) = popup.get(n) {
            if !piece.trim().is_empty() {
                each_time.insert(id.clone(), piece.clone());
                n += 1;
                continue;
            }
        }
        left.push(piece.clone());
    }
    (each_time, left)
}

fn chunks_of(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in line.split_whitespace() {
        out.extend(split_units(raw));
    }
    out
}

fn split_units(token: &str) -> Vec<String> {
    let chars: Vec<char> = token.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut start = 0;
    for i in 0..chars.len() {
        if cuts_after(&chars, i) {
            out.push(chars[start..=i].iter().collect());
            start = i + 1;
        }
    }
    if start < chars.len() {
        out.push(chars[start..].iter().collect());
    }
    out.into_iter().filter(|s| !s.is_empty()).collect()
}

fn cuts_after(chars: &[char], i: usize) -> bool {
    let unit = matches!(chars[i], '點' | '点' | '時' | '时' | '시' | '位' | '名' | '명' | '인');
    if !unit {
        return false;
    }
    let Some(next) = chars.get(i + 1).copied() else { return false };
    if next == '份' {
        return false;
    }
    super::parse::digit(next).is_some() || next.is_alphabetic() || (next as u32) > 0x2E80
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checklist_reply_nine_languages_each_get_a_sentence() {
        let lines = [
            (Lang::ZhTw, "7點"),
            (Lang::ZhCn, "7点"),
            (Lang::En, "7pm"),
            (Lang::Ja, "午後7時"),
            (Lang::Ko, "오후 7시"),
            (Lang::Es, "7pm"),
            (Lang::Fr, "19h"),
            (Lang::De, "19 Uhr"),
            (Lang::Pt, "19h"),
        ];
        let missing = ["time".to_string()];
        for (lang, line) in lines {
            let filled = parse_reply(line, &missing, lang);
            assert!(filled.answers.contains_key("time"), "{lang:?} {line}: {filled:?}");
            assert!(filled.left_over.is_empty(), "{lang:?} {line}: {}", filled.left_over);
        }
    }

    #[test]
    fn checklist_reply_one_line_fills_time_and_party() {
        let filled = parse_reply("7點 2位", &["time".into(), "party".into()], Lang::ZhTw);
        assert_eq!(filled.answers.get("time").map(String::as_str), Some("7點"));
        assert_eq!(filled.answers.get("party").map(String::as_str), Some("2位"));
        assert!(filled.left_over.is_empty(), "{}", filled.left_over);
        let tight = parse_reply("7點2位", &["time".into(), "party".into()], Lang::ZhTw);
        assert!(tight.answers.contains_key("time") && tight.answers.contains_key("party"), "{tight:?}");
    }

    #[test]
    fn checklist_reply_lines_follow_question_order() {
        let filled = parse_reply("7點\n2位", &["time".into(), "party".into()], Lang::ZhTw);
        assert_eq!(filled.answers.get("time").map(String::as_str), Some("7點"));
        assert_eq!(filled.answers.get("party").map(String::as_str), Some("2位"));
        // A swapped pair is not reordered to match the types.
        let swapped = parse_reply("2位\n7點", &["time".into(), "party".into()], Lang::ZhTw);
        assert!(!swapped.answers.contains_key("time"), "{swapped:?}");
        assert!(!swapped.answers.contains_key("party"), "{swapped:?}");
        assert!(swapped.left_over.contains('2') && swapped.left_over.contains('7'), "{}", swapped.left_over);
    }

    #[test]
    fn checklist_reply_what_does_not_fit_stays_in_the_note() {
        let filled = parse_reply("靠窗", &["time".into(), "party".into()], Lang::ZhTw);
        assert!(filled.answers.is_empty(), "{filled:?}");
        assert!(filled.left_over.contains("靠窗"), "{}", filled.left_over);
        let mixed = parse_reply("7點 靠窗", &["time".into(), "party".into()], Lang::ZhTw);
        assert!(mixed.answers.contains_key("time"), "{mixed:?}");
        assert!(!mixed.answers.contains_key("party"), "{mixed:?}");
        assert!(mixed.left_over.contains("靠窗"), "{}", mixed.left_over);
    }

    #[test]
    fn checklist_reply_a_note_does_not_fill_a_missing_item() {
        let filled = parse_reply("請靠窗，謝謝", &["time".into(), "party".into()], Lang::ZhTw);
        assert!(!filled.answers.contains_key("time"));
        assert!(!filled.answers.contains_key("party"));
        assert!(!filled.left_over.is_empty());
    }

    #[test]
    fn checklist_reply_time_choices_one_or_two_or_a_time() {
        let choices = vec![Choice { item: "time".into(), candidates: vec!["07:00".into(), "19:00".into()] }];
        let one = parse_reply_for("1", &["time".into()], &choices, &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(one.answers.get("time").map(String::as_str), Some("07:00"));
        assert!(one.left_over.is_empty());
        let two = parse_reply_for("２", &[], &choices, &[], Lang::En, "+886212345678", "tw");
        assert_eq!(two.answers.get("time").map(String::as_str), Some("19:00"));
        let said = parse_reply_for("晚上7點", &["time".into()], &choices, &[], Lang::ZhTw, "+886212345678", "tw");
        assert_eq!(said.answers.get("time").map(String::as_str), Some("晚上7點"));
        assert!(!said.answers["time"].contains("07:00"));
    }

    #[test]
    fn checklist_reply_popup_value_stays_out_of_the_note() {
        let secret = "SYNTH-ADDR-9K2";
        let filled = parse_reply_for(secret, &["time".into()], &[], &["address".into()], Lang::En, "+886212345678", "tw");
        assert_eq!(filled.each_time.get("address").map(String::as_str), Some(secret));
        assert!(!filled.left_over.contains(secret), "{}", filled.left_over);
        assert!(!filled.answers.values().any(|v| v.contains(secret)));
        let mixed = parse_reply_for(&format!("7點\n{secret}"), &["time".into()], &[], &["id_number".into()], Lang::ZhTw, "+886212345678", "tw");
        assert!(mixed.answers.contains_key("time"), "{mixed:?}");
        assert_eq!(mixed.each_time.get("id_number").map(String::as_str), Some(secret));
        assert!(!mixed.left_over.contains(secret), "{}", mixed.left_over);
    }

    #[test]
    fn checklist_reply_other_digits_still_parse() {
        let ar = parse_reply("٧點", &["time".into()], Lang::ZhTw);
        assert!(ar.answers.contains_key("time"), "arabic-indic: {ar:?}");
        let hi = parse_reply("७點", &["time".into()], Lang::ZhTw);
        assert!(hi.answers.contains_key("time"), "devanagari: {hi:?}");
    }
}
