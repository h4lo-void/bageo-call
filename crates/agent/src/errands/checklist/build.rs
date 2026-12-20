// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The snapshot taken before an errand dials, and the card the preflight
//! response adds when the hidden setting turns that spec on.
//!
//! A value the owner gives only for this errand (`each_time`) stays on the
//! snapshot. It is not written back into the answers map, so the script, the
//! note, the summary and the notification never see it.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::locale::Lang;
use crate::place_habits::{self, DepositHabit, IdAsked, LocalPhone};

use super::parse::{datetime_answer, name_in_task, parse_value, parse_whole, phone_in_task, Destination, Val};
use super::resolve::{open_codes, KindGuess};
use super::state::{Checklist, ItemState, State, SCHEMA};
use super::{each_time_ids, enabled, spec, Need, Role, Share, SpecId, SpecItem, ValueType};

const SEP: &str = "・";

/// What Bageo already knows about the owner, used only to pre-fill a name.
pub struct OwnerFacts<'a> {
    pub name: &'a str,
}

/// Pull `each_time` answers out of the map the errand stores. They must not
/// sit in `answers` (that map is what the script and the note read).
pub fn take_each_time(answers: &mut BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for id in each_time_ids() {
        if let Some(v) = answers.remove(&id) {
            out.insert(id, v);
        }
    }
    out
}

/// A spec code on the shipped table, or nothing.
pub fn spec_of(code: &str) -> Option<SpecId> {
    let code = code.trim();
    let (place, action) = code.split_once('.')?;
    bageo_packs::errand_spec::spec_ids()
        .into_iter()
        .find(|(p, a)| *p == place && *a == action)
        .map(|(place, action)| SpecId { place, action })
}

/// Cancel or reschedule, which must name the booking already made.
pub fn moves_booking(id: SpecId) -> bool {
    id.action == "cancel" || id.action == "reschedule"
}

/// A reference number or an original time, in the answers, the task, or a
/// value already frozen on an earlier errand.
pub fn has_reference(
    task: &str,
    answers: &BTreeMap<String, String>,
    carried: Option<&Checklist>,
    lang: Lang,
    clock: &crate::errands::CallClock,
    number: &str,
    home: &str,
) -> bool {
    let dest = Destination::from_clock(clock, number, home);
    has_reference_at(task, answers, carried, lang, &dest)
}

/// A booking reference the owner named as one, not any date the sentence happens to contain.
const REFERENCE_KEYS: &[&str] = &["reference_no", "booking_ref", "orig_time"];

/// Words that name the booking already made, said next to its time
/// ("原本訂明晚七點", "was booked for 7pm", "7時に予約していた"). A booking
/// the owner only wanted ("原本想訂七點", "originally wanted 7",
/// "もともと7時に予約したかった") has none of these, and has no original time.
const ORIGINAL_TIME_MARKERS: &[&str] = &[
    "原本訂", "原本订", "原訂", "原订", "原定", "原本預約", "原本预约", "原預約", "原预约", "原本約", "原本约", "原先訂", "原先订", "原來訂", "原来订",
    "本來訂", "本来订", "之前訂", "之前订", "已訂", "已订", "已預約", "已预约", "原本是", "原來是", "原来是", "原先是", "原本的時間", "原本的时间",
    "was booked for", "is booked for", "are booked for", "already booked for", "originally booked for", "originally booked", "original booking",
    "original reservation", "existing booking", "existing reservation", "booking was for", "reservation was for", "booking is for",
    "reservation is for", "my booking at", "my booking for", "my reservation at", "my reservation for", "original time",
    "予約していた", "予約してた", "予約している", "予約してる", "予約済み", "予約済", "元の予約", "もとの予約", "以前の予約",
    "예약했던", "원래 예약",
];

/// Right after a marker: what the owner wanted, not what was booked ("原本是想訂…").
const WISH_LEADS: &[&str] = &["想", "要", "打算", "希望", "want", "wanted", "hoped", "planned", "intended", "meant"];

/// Where the original time's words end: the next clause, or the new time.
const ORIGINAL_STOPS: &[&str] = &[
    "，", ",", "。", "；", ";", "！", "!", "？", "?", "\n", "改", "換", "换", "延", "提前", " to ", " but ", "instead", " now ", "→", "を", "が", "けど",
    "から", "으로", "로 ",
];

/// The original booking's time in the task, and the byte range of its words
/// (marker included). None without a marker next to a time.
fn original_span(low: &str, lang: Lang, dest: &Destination) -> Option<(usize, usize, Val)> {
    for marker in ORIGINAL_TIME_MARKERS {
        let needle = marker.to_lowercase();
        for (at, _) in low.match_indices(&needle) {
            let end = at + needle.len();
            let after = &low[end..];
            if WISH_LEADS.iter().any(|w| after.trim_start().starts_with(w)) {
                continue;
            }
            let stop = clause_end(after);
            if let Some(val) = time_in(&after[..stop], lang, dest) {
                return Some((at, end + stop, val));
            }
            let start = clause_start(&low[..at]);
            if let Some(val) = time_in(&low[start..at], lang, dest) {
                return Some((start, end, val));
            }
        }
    }
    None
}

fn clause_end(after: &str) -> usize {
    let mut stop = ORIGINAL_STOPS.iter().filter_map(|s| after.find(s)).min().unwrap_or(after.len());
    // A full stop ends the clause; the one in "p.m." does not.
    if let Some(dot) = after[..stop].match_indices('.').map(|(i, _)| i).find(|&i| after[i + 1..].chars().next().is_none_or(char::is_whitespace)) {
        stop = dot;
    }
    let cap = after.char_indices().nth(40).map_or(after.len(), |(i, _)| i);
    stop.min(cap)
}

fn clause_start(before: &str) -> usize {
    const SEPS: &[char] = &['，', ',', '。', '；', ';', '！', '!', '？', '?', '\n', '.'];
    let start = before.rfind(SEPS).map_or(0, |i| i + before[i..].chars().next().map_or(1, char::len_utf8));
    let cap = before.char_indices().rev().nth(19).map_or(0, |(i, _)| i);
    start.max(cap)
}

fn time_in(text: &str, lang: Lang, dest: &Destination) -> Option<Val> {
    if text.trim().is_empty() {
        return None;
    }
    let val = parse_value(ValueType::Datetime, text.trim(), lang, dest);
    (!val.norm.is_null()).then_some(val)
}

/// The task read for the owner's values: the original booking's time on its
/// own, and the rest (the new time) without it, so the two are not the same value.
struct TaskText {
    rest: String,
    original: Option<Val>,
}

impl TaskText {
    fn read(task: &str, lang: Lang, dest: &Destination) -> Self {
        let low = task.to_lowercase();
        let Some((start, end, val)) = original_span(&low, lang, dest) else {
            return Self { rest: task.to_string(), original: None };
        };
        // The owner's own letters where lower-casing kept every byte in place.
        let src = if low.len() == task.len() && task.is_char_boundary(start) && task.is_char_boundary(end) { task } else { low.as_str() };
        let rest = format!("{}{}", &src[..start], &src[end..]);
        Self { rest, original: Some(val) }
    }
}

fn has_reference_at(task: &str, answers: &BTreeMap<String, String>, carried: Option<&Checklist>, lang: Lang, dest: &Destination) -> bool {
    if REFERENCE_KEYS.iter().any(|key| answers.get(*key).is_some_and(|s| names_booking(key, s, lang, dest))) {
        return true;
    }
    if let Some(c) = carried {
        if c.items.iter().any(|i| REFERENCE_KEYS.contains(&i.id.as_str()) && i.owner.as_ref().is_some_and(|v| names_booking(&i.id, &v.text, lang, dest))) {
            return true;
        }
    }
    original_span(&task.to_lowercase(), lang, dest).is_some()
}

/// Words a reference number field holds when the owner has none ("unknown", "n/a").
const NO_REFERENCE: &[&str] = &[
    "unknown", "none", "null", "na", "nil", "tbd", "idk", "notsure", "dontknow", "noidea", "forgot", "iforgot", "forgotten", "unsure", "nothing", "noclue",
    "donthave", "idonthave", "dunno", "noref", "missing", "notknown", "unknow",
];

/// The answer names the booking already made: an original time that reads as
/// a day or a time, or a booking number. The words are kept either way; only
/// this check needs one to read ("unknown" does not).
fn names_booking(key: &str, text: &str, lang: Lang, dest: &Destination) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    if key == "orig_time" {
        return [ValueType::Datetime, ValueType::Date].into_iter().any(|ty| !parse_value(ty, text, lang, dest).norm.is_null());
    }
    let norm = parse_value(ValueType::Ref, text, lang, dest).norm;
    let Some(r) = norm.as_str() else { return false };
    r.chars().any(|ch| ch.is_ascii_digit()) || (r.len() >= 5 && !NO_REFERENCE.contains(&r.to_ascii_lowercase().as_str()))
}

/// A follow-up keeps the earlier errand's already resolved spec, done rule
/// and overlay version. A later pack update does not change this attempt.
#[allow(clippy::too_many_arguments)]
pub fn build_from_snapshot(
    prev: &Checklist,
    task: &str,
    answers: &BTreeMap<String, String>,
    each_time: &BTreeMap<String, String>,
    owner: &OwnerFacts<'_>,
    clock: &crate::errands::CallClock,
    number: &str,
    home: &str,
    lang: Lang,
) -> Checklist {
    let dest = Destination::from_clock(clock, number, home);
    let text = TaskText::read(task, lang, &dest);
    let mut items = Vec::with_capacity(prev.items.len());
    for prev_item in &prev.items {
        let spec_item = spec_item_from(prev_item);
        let carry = (prev_item.id != "deposit" || prev_item.owner_from == "answers").then_some(prev);
        items.push(fill_item(&spec_item, &text, answers, each_time, owner, false, lang, &dest, carry));
    }
    Checklist {
        schema: SCHEMA,
        spec: prev.spec.clone(),
        spec_version: prev.spec_version,
        region: prev.region.clone(),
        overlay_version: prev.overlay_version,
        overlay_derived: prev.overlay_derived,
        done: prev.done.clone(),
        owner_frozen_at: shop_stamp(clock),
        attempt: 1,
        items,
        ..Checklist::default()
    }
}

fn spec_item_from(item: &ItemState) -> SpecItem {
    SpecItem {
        id: item.id.clone(),
        role: item.role,
        need: item.need,
        order: 0,
        share: item.share,
        ty: item.ty,
        model: String::new(),
    }
}

/// RFC 3339 in the shop's offset. Empty when the number does not pick one clock,
/// so a relative day is not counted from the owner's today.
pub fn shop_stamp(clock: &crate::errands::CallClock) -> String {
    let t = match &clock.theirs {
        Some((t, _)) => *t,
        None if !clock.day_unknown => clock.owner,
        None => return String::new(),
    };
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// Freeze the spec, the overlay and the owner's values. None when the pack
/// has no such spec: the caller keeps the old path.
#[allow(clippy::too_many_arguments)]
pub fn build(
    id: SpecId,
    region: Option<&place_habits::Region>,
    task: &str,
    answers: &BTreeMap<String, String>,
    each_time: &BTreeMap<String, String>,
    owner: &OwnerFacts<'_>,
    clock: &crate::errands::CallClock,
    number: &str,
    home: &str,
    lang: Lang,
    carried: Option<&Checklist>,
) -> Option<Checklist> {
    let mut draft = draft(id, region, task, answers, each_time, owner, clock, number, home, lang, carried)?;
    if id.action == "ask" {
        keep_questions_asked(&mut draft, answers);
    }
    Some(Checklist {
        schema: SCHEMA,
        spec: format!("{}.{}", id.place, id.action),
        spec_version: draft.version,
        region: region.map(|r| r.region.clone()).unwrap_or_default(),
        overlay_version: u64::from(draft.overlay_schema),
        overlay_derived: draft.overlay_derived,
        done: draft.done,
        owner_frozen_at: shop_stamp(clock),
        attempt: 1,
        items: draft.items,
        ..Checklist::default()
    })
}

/// The object added to a preflight response. None when the setting does not
/// turn this spec on, or the kind was not read: the response then has no
/// `checklist` key.
#[allow(clippy::too_many_arguments)]
pub fn card(
    guess: KindGuess,
    setting: &str,
    region: Option<&place_habits::Region>,
    task: &str,
    owner: &OwnerFacts<'_>,
    clock: &crate::errands::CallClock,
    number: &str,
    home: &str,
    owner_cc: &str,
    lang: Lang,
) -> Option<Value> {
    let id = guess.spec?;
    if !enabled(id, setting) || spec(id).is_none() {
        return None;
    }
    let empty = BTreeMap::new();
    let draft = draft(id, region, task, &empty, &empty, owner, clock, number, home, lang, None)?;
    let choices = choices_of(id, setting, lang);
    let mut body = json!({
        "spec": format!("{}.{}", id.place, id.action),
        "sure": guess.sure,
        "label": label_of(id, lang),
        "choices": choices,
        "confirm": confirm_of(&draft.items, lang),
        "give": give_of(&draft.items, lang),
        "warn": warn_of(id, region, &draft.items, number, home, owner_cc, lang),
        "popup": popup_of(&draft.items, lang),
    });
    let times = time_choices_of(&draft.items);
    if !times.is_empty() {
        body["time_choices"] = json!(times);
    }
    Some(body)
}

/// An `ask` keeps one answer per question the owner has: the ones they
/// filled (`answer_1`…), else the task's own question as `answer_1`. An
/// answer nobody asked for is no item and no part of what makes it done.
fn keep_questions_asked(draft: &mut Draft, answers: &BTreeMap<String, String>) {
    let answer = |id: &str| id.starts_with("answer_");
    let mut keep: Vec<String> = draft.items.iter().filter(|i| answer(&i.id) && answers.get(&i.id).is_some_and(|s| !s.trim().is_empty())).map(|i| i.id.clone()).collect();
    if keep.is_empty() {
        keep.push("answer_1".to_string());
    }
    let kept = |id: &String| !answer(id) || keep.contains(id);
    draft.items.retain(|i| kept(&i.id));
    draft.done.heard.retain(kept);
    draft.done.or_heard.retain(kept);
    for group in &mut draft.done.accept {
        group.retain(kept);
    }
    draft.done.accept.retain(|g| !g.is_empty());
}

struct Draft {
    version: u64,
    overlay_schema: u32,
    overlay_derived: bool,
    done: super::DoneRule,
    items: Vec<ItemState>,
}

#[allow(clippy::too_many_arguments)]
fn draft(
    id: SpecId,
    region: Option<&place_habits::Region>,
    task: &str,
    answers: &BTreeMap<String, String>,
    each_time: &BTreeMap<String, String>,
    owner: &OwnerFacts<'_>,
    clock: &crate::errands::CallClock,
    number: &str,
    home: &str,
    lang: Lang,
    carried: Option<&Checklist>,
) -> Option<Draft> {
    let resolved = spec(id)?;
    let overlay = place_habits::overlay_of(region, id.place);
    let dest = Destination::from_clock(clock, number, home);
    let for_other = place_habits::for_whom_matters(region, id.place);
    let text = TaskText::read(task, lang, &dest);
    let mut items = Vec::with_capacity(resolved.items.len());
    for item in &resolved.items {
        items.push(fill_item(item, &text, answers, each_time, owner, for_other, lang, &dest, carried));
    }
    Some(Draft {
        version: resolved.version,
        overlay_schema: overlay.schema,
        overlay_derived: overlay.derived,
        done: resolved.done,
        items,
    })
}

#[allow(clippy::too_many_arguments)]
fn fill_item(
    item: &SpecItem,
    task: &TaskText,
    answers: &BTreeMap<String, String>,
    each_time: &BTreeMap<String, String>,
    owner: &OwnerFacts<'_>,
    for_other: bool,
    lang: Lang,
    dest: &Destination,
    carried: Option<&Checklist>,
) -> ItemState {
    let mut state = ItemState {
        id: item.id.clone(),
        role: item.role,
        need: item.need,
        share: item.share,
        ty: item.ty,
        ..ItemState::default()
    };
    if item.share == Share::EachTime {
        // Only a value given for this errand. A follow-up or a redial does not
        // reuse one, even when the earlier errand had it.
        if let Some(text) = each_time.get(&item.id) {
            set_owner(&mut state, parse_value(item.ty, text, lang, dest), "answers");
        }
        return state;
    }
    // The booking's number the owner gave as `booking_ref` is the one to give them.
    let answer = answers.get(&item.id).or_else(|| if item.id == "reference_no" { answers.get("booking_ref") } else { None });
    if let Some(text) = answer {
        // A time picked on the card ("19:00") stays on the day the task names.
        let val = if item.ty == ValueType::Datetime && item.role == Role::Request {
            datetime_answer(text, &task.rest, lang, dest)
        } else {
            parse_value(item.ty, text, lang, dest)
        };
        set_owner(&mut state, val, "answers");
        return state;
    }
    // What this task says outright comes before an earlier errand's value: a
    // follow-up "改成後天晚上八點四位" is the new time and party. The original
    // booking's time only from its own words; every other value from the
    // task without them.
    let found = if item.id == "orig_time" { task.original.clone() } else { from_task(item, &task.rest, lang, dest) };
    if let Some(found) = found {
        set_owner(&mut state, found, "task");
        return state;
    }
    if let Some(prev) = carried.and_then(|c| c.items.iter().find(|i| i.id == item.id)) {
        if prev.share != Share::EachTime {
            if prev.state == State::Confirmed {
                if let Some(v) = prev.theirs.clone().or_else(|| prev.owner.clone()) {
                    set_owner(&mut state, v, "earlier");
                    return state;
                }
            } else if let Some(v) = prev.owner.clone() {
                set_owner(&mut state, v, "earlier");
                return state;
            }
        }
    }
    if item.id == "name" && !for_other {
        let name = owner.name.trim();
        if !name.is_empty() {
            set_owner(&mut state, parse_value(ValueType::Name, name, lang, dest), "task");
            return state;
        }
    }
    state
}

fn set_owner(item: &mut ItemState, val: Val, from: &str) {
    if val.text.trim().is_empty() {
        return;
    }
    item.set_owner(val, from);
}

/// A time, a date or a party size read out of the whole task, and the name
/// and the phone number it gives as such ([super::parse::name_in_task],
/// [super::parse::phone_in_task]). Any other text, an address or an id
/// number is not: those parsers would swallow the sentence, and a birthday
/// or an id is asked on the card instead.
fn from_task(item: &SpecItem, task: &str, lang: Lang, dest: &Destination) -> Option<Val> {
    match (item.id.as_str(), item.ty) {
        ("name", ValueType::Name) => return name_in_task(task),
        ("phone", ValueType::Phone) => return phone_in_task(task, dest),
        _ => {}
    }
    let ok = matches!(
        item.ty,
        ValueType::Date | ValueType::Time | ValueType::Datetime | ValueType::TimeRange | ValueType::CheckinOut | ValueType::Party
    );
    if !ok {
        return None;
    }
    let val = parse_whole(item.ty, task, lang, dest);
    (!val.norm.is_null()).then_some(val)
}

fn choices_of(id: SpecId, setting: &str, lang: Lang) -> Vec<Value> {
    let mut out = Vec::new();
    for code in open_codes(setting) {
        let Some(other) = spec_of(&code) else { continue };
        if other.place != id.place {
            continue;
        }
        out.push(json!({"spec": code, "label": label_of(other, lang)}));
    }
    if out.is_empty() {
        out.push(json!({"spec": format!("{}.{}", id.place, id.action), "label": label_of(id, lang)}));
    }
    out
}

fn label_of(id: SpecId, lang: Lang) -> String {
    let action = ek(lang, &format!("ek_act_{}_{}", id.place, id.action)).or_else(|| ek(lang, &format!("ek_act_{}", id.action)));
    let Some(action) = action else {
        return format!("{}.{}", id.place, id.action);
    };
    match ek(lang, &format!("ek_place_{}", id.place)) {
        Some(place) => format!("{place}{SEP}{action}"),
        None => action,
    }
}

fn confirm_of(items: &[ItemState], lang: Lang) -> Vec<String> {
    items.iter().filter(|i| i.role == Role::Request).map(|i| item_label(lang, &i.id)).collect()
}

fn give_of(items: &[ItemState], lang: Lang) -> Vec<Value> {
    items
        .iter()
        .filter(|i| i.role == Role::Give && i.share != Share::EachTime)
        .filter_map(|i| {
            let value = i.owner.as_ref()?.text.clone();
            Some(json!({"item": i.id, "label": item_label(lang, &i.id), "value": value}))
        })
        .collect()
}

/// `each_time` give items. The card asks; nothing is filled in. They do not
/// count toward the [ASK_MAX] questions.
fn popup_of(items: &[ItemState], lang: Lang) -> Vec<Value> {
    items
        .iter()
        .filter(|i| i.role == Role::Give && i.share == Share::EachTime)
        .map(|i| json!({"item": i.id, "label": item_label(lang, &i.id)}))
        .collect()
}

/// The most questions the card asks before dialing on the checklist path.
/// The old path keeps [crate::preflight::MISSING_MAX].
pub const ASK_MAX: usize = 5;

/// `missing` and `optional` for the preflight response, derived from the spec.
/// Each entry is `{key, item, type, question}`: `key` and `question` as the
/// old card reads them, `item` the item code and `type` how its value is read.
/// `missing` holds at most [ASK_MAX]: the spec's own questions in their order,
/// then what the region needs there. The rest, the spec's details the other
/// side may ask for and the region's additions go to `optional` (more
/// details the owner may add). A detail given only for this errand is on the
/// card's popup, in neither. None when the pack has no such spec.
#[allow(clippy::too_many_arguments)]
pub fn asked(
    id: SpecId,
    region: Option<&place_habits::Region>,
    task: &str,
    owner: &OwnerFacts<'_>,
    clock: &crate::errands::CallClock,
    number: &str,
    home: &str,
    lang: Lang,
) -> Option<(Vec<Value>, Vec<Value>)> {
    let resolved = spec(id)?;
    let empty = BTreeMap::new();
    let draft = draft(id, region, task, &empty, &empty, owner, clock, number, home, lang, None)?;
    let overlay = place_habits::overlay_of(region, id.place);
    let (missing, more) = if id.action == "ask" {
        (vec![json!({"key": "answer_1", "item": "answer_1", "type": "text", "question": task.trim()})], Vec::new())
    } else {
        let (mut keys, later) = missing_keys(id, region, &resolved.items, &draft.items);
        // A question with no words in the owner's language is not shown as its code.
        keys.retain(|key| question_text(lang, key, id.place).is_some());
        let mut more = keys.split_off(keys.len().min(ASK_MAX));
        more.extend(later);
        (keys.iter().filter_map(|key| entry(lang, key, id.place)).collect(), more)
    };
    let optional = optional_of(&resolved.items, &overlay, task, &missing, more, lang, id.place);
    Some((missing, optional))
}

/// Either one names the booking already made ([has_reference]).
const REFERENCE_ITEMS: &[&str] = &["reference_no", "orig_time"];

/// A detail given only for this errand: asked on the card's popup when the
/// spec has it, never as a question (a region's must-have the spec does not
/// collect would be taken out of the answers with nowhere to go).
fn private_code(code: &str) -> bool {
    super::each_time_ids().iter().any(|id| id == code)
}

/// Every question still open, most needed first: the spec's (by `order`),
/// then the region's must-haves the owner has not given. With the booking
/// already named by one of [REFERENCE_ITEMS], the other is no question: it
/// comes second, among the details the owner may add.
fn missing_keys(id: SpecId, region: Option<&place_habits::Region>, spec_items: &[SpecItem], filled: &[ItemState]) -> (Vec<String>, Vec<String>) {
    let has_owner = |item_id: &str| filled.iter().any(|i| i.id == item_id && i.owner.is_some());
    let referenced = REFERENCE_ITEMS.iter().any(|k| has_owner(k));
    let mut gaps: Vec<&SpecItem> = spec_items.iter().filter(|i| i.need == Need::BeforeDial && !has_owner(&i.id) && !private_code(&i.id)).collect();
    gaps.sort_by_key(|i| i.order);
    let codes = gaps.into_iter().map(|i| i.id.clone()).chain(place_habits::must_have(region, id.place).into_iter().map(str::to_string));
    let (mut keys, mut later) = (Vec::new(), Vec::new());
    for code in codes {
        if keys.contains(&code) || later.contains(&code) || has_owner(&code) || private_code(&code) {
            continue;
        }
        if referenced && REFERENCE_ITEMS.contains(&code.as_str()) {
            later.push(code);
        } else {
            keys.push(code);
        }
    }
    (keys, later)
}

/// One question of the card. None when it has no words in `lang`.
fn entry(lang: Lang, key: &str, place: &str) -> Option<Value> {
    let question = question_text(lang, key, place)?;
    Some(json!({"key": key, "item": key, "type": type_of(key), "question": question}))
}

/// The value type of an item code; `text` for a key the item table does not have.
fn type_of(key: &str) -> &'static str {
    super::data::value_type(key).map_or("text", super::state::type_str)
}

/// The details the owner may add: the questions that did not fit, then the
/// region's additions, then what the other side may ask for, choices to make
/// ahead included (a waiting list, a substitute: plan §4.1 point 5, §14.0),
/// for the owner to add or not. A deposit only where the region usually
/// asks for one or the task names it. A choice with no question in
/// the owner's language (their other offer, an extra fee) is not listed: it
/// is asked on the call.
fn optional_of(
    spec_items: &[SpecItem],
    overlay: &place_habits::ChecklistOverlay,
    task: &str,
    missing: &[Value],
    more: Vec<String>,
    lang: Lang,
    place: &str,
) -> Vec<Value> {
    let deposit_ok = overlay.deposit == DepositHabit::Common || mentions_deposit(task);
    let already = |key: &str| missing.iter().any(|v| v.get("key").and_then(Value::as_str) == Some(key));
    let mut keys = more;
    for id in &overlay.optional_add {
        if !already(id) && !keys.iter().any(|k| k == id) && !private_code(id) {
            keys.push((*id).to_string());
        }
    }
    for item in spec_items {
        if item.need != Need::IfAsked || item.share == Share::EachTime || item.role == Role::Get {
            continue;
        }
        if item.id == "deposit" && !deposit_ok {
            continue;
        }
        if !already(&item.id) && !keys.iter().any(|k: &String| k == &item.id) {
            keys.push(item.id.clone());
        }
    }
    keys.into_iter().filter_map(|key| entry(lang, &key, place)).collect()
}

/// The task names a deposit.
fn mentions_deposit(task: &str) -> bool {
    let low = task.to_lowercase();
    ["訂金", "定金", "订金", "deposit", "手付", "内金", "예약금", "보증금", "arrhes", "acompte", "anzahlung", "sinal", "depósito", "deposito"]
        .iter()
        .any(|w| low.contains(w))
}

/// The question for `key` in `lang`, or the item's name; None when neither
/// has words there (the card never shows a code).
fn question_text(lang: Lang, key: &str, place: &str) -> Option<String> {
    let q = crate::preflight::question_for(lang, key, place);
    if !q.trim().is_empty() && q != key {
        return Some(q.to_string());
    }
    ek(lang, &format!("ek_item_{key}"))
}

/// The two readings of a bare hour the owner picks from, with the day and
/// the zone they are on, so a pick sent back as "19:00" keeps that day.
fn time_choices_of(items: &[ItemState]) -> Vec<Value> {
    let mut out = Vec::new();
    for item in items {
        let Some(owner) = &item.owner else { continue };
        let Some(list) = owner.norm.get("candidates").and_then(Value::as_array) else { continue };
        if owner.norm.get("ambiguous_ampm").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let candidates: Vec<&str> = list.iter().filter_map(Value::as_str).collect();
        if candidates.len() >= 2 {
            let date = owner.norm.get("date").cloned().unwrap_or(Value::Null);
            let tz = owner.norm.get("tz").cloned().unwrap_or(Value::Null);
            out.push(json!({"item": item.id, "candidates": candidates, "date": date, "tz": tz}));
        }
    }
    out
}

/// The time the errand books is over on the destination's clock (plan
/// §3.5): every reading of it, both of a bare hour, each alternative and a
/// range's end. False while any reading is still ahead, and when the time
/// cannot be placed on a day. `clock` gives only now; `number` (read as
/// `home` reads it) places a time frozen without a zone.
pub fn time_passed(c: &Checklist, clock: &crate::errands::CallClock, number: &str, home: &str) -> bool {
    let times = c.items.iter().filter(|i| {
        i.role == Role::Request && matches!(i.ty, ValueType::Datetime | ValueType::Date | ValueType::TimeRange | ValueType::CheckinOut)
    });
    let now = clock.owner;
    let t = now.timestamp();
    let zone = |name: &str| {
        // The call's own clock when it is that zone, else the zone's rules.
        clock.theirs.as_ref().filter(|(_, z)| z == name).map(|(at, _)| *at.offset()).or_else(|| crate::errands::zone_offset(name, number, home, t))
    };
    let west = || crate::errands::latest_offset(number, home, t);
    times.filter_map(|i| latest_of(&i.owner.as_ref()?.norm)).any(|(at, tz)| over(at, tz.as_deref(), now, &zone, &west))
}

/// The last moment a frozen time names, and its zone.
fn latest_of(norm: &Value) -> Option<(chrono::NaiveDateTime, Option<String>)> {
    let tz = norm.get("tz").and_then(Value::as_str).map(str::to_string);
    if let Some(list) = norm.get("readings").and_then(Value::as_array) {
        return list.iter().filter_map(latest_of).max_by_key(|(at, _)| *at).map(|(at, z)| (at, z.or(tz)));
    }
    if let (Some(day), Some(list)) = (norm.get("date").and_then(Value::as_str), norm.get("candidates").and_then(Value::as_array)) {
        let at = list.iter().filter_map(Value::as_str).filter_map(|t| moment(&format!("{day}T{t}"))).max()?;
        return Some((at, tz));
    }
    for key in ["to", "from", "in"] {
        if let Some(inner) = norm.get(key) {
            return latest_of(inner).map(|(at, z)| (at, z.or(tz)));
        }
    }
    let local = norm.as_str().or_else(|| norm.get("local").and_then(Value::as_str))?;
    Some((moment(local)?, tz))
}

/// `YYYY-MM-DDTHH:MM`, or the end of `YYYY-MM-DD`. A time with no day is no moment.
fn moment(local: &str) -> Option<chrono::NaiveDateTime> {
    if let Ok(at) = chrono::NaiveDateTime::parse_from_str(local, "%Y-%m-%dT%H:%M") {
        return Some(at);
    }
    chrono::NaiveDate::parse_from_str(local, "%Y-%m-%d").ok()?.and_hms_opt(23, 59, 0)
}

/// `at`, a wall time in zone `tz`, is over at `now`. A frozen zone is read
/// on its own clock, never the owner's: the owner may have moved since, and
/// the call's clock may now be another zone's (a different home region reads
/// the number apart) — the zone frozen with the time is the one it was meant
/// in. A frozen zone this build cannot place is never read through today's
/// number (`home` may have changed since): the time is over only once the
/// latest clock on Earth, UTC−12, has passed it. With no zone, the latest
/// clock the called number's country keeps (`west`: Hawaii for +1); with not
/// even a country, half a day after the owner's own clock reaches it.
fn over(
    at: chrono::NaiveDateTime,
    tz: Option<&str>,
    now: chrono::DateTime<chrono::FixedOffset>,
    zone: &dyn Fn(&str) -> Option<chrono::FixedOffset>,
    west: &dyn Fn() -> Option<chrono::FixedOffset>,
) -> bool {
    let off = match tz {
        Some(name) => zone(name),
        None => west(),
    };
    match off {
        Some(off) => now.with_timezone(&off).naive_local() > at,
        None if tz.is_some() => now.naive_utc() - chrono::Duration::hours(12) > at,
        None => now.naive_local() - chrono::Duration::hours(12) > at,
    }
}

fn warn_of(id: SpecId, region: Option<&place_habits::Region>, items: &[ItemState], number: &str, home: &str, owner_cc: &str, lang: Lang) -> Vec<String> {
    let overlay = place_habits::overlay_of(region, id.place);
    let has_id_item = items.iter().any(|i| i.id == "id_number" && i.role == Role::Give);
    let mut lines = Vec::new();
    if overlay.id_asked == IdAsked::Usually && !has_id_item {
        if let Some(s) = ek(lang, "ek_warn_id") {
            lines.push(s);
        }
    }
    if overlay.deposit == DepositHabit::Common {
        if let Some(s) = ek(lang, "ek_warn_deposit") {
            lines.push(s);
        }
    }
    if overlay.local_phone != LocalPhone::No && countries_differ(number, home, owner_cc) {
        if let Some(s) = ek(lang, "ek_warn_local_phone") {
            lines.push(s);
        }
    }
    let rarely = region.and_then(|r| r.types.get(id.place)).is_some_and(|p| p.phone_booking == "rarely");
    if rarely {
        if let Some(s) = ek(lang, "ek_warn_rarely") {
            lines.push(s);
        }
    }
    lines.truncate(2);
    lines
}

fn countries_differ(number: &str, home: &str, owner_cc: &str) -> bool {
    let Some(dest) = crate::phone_region::errand_destination(number, Some(home)) else {
        return false;
    };
    let owner = owner_cc.trim();
    if owner.is_empty() {
        return false;
    }
    let dest_cc = crate::phone_region::calling_code(dest.country).unwrap_or("");
    !dest_cc.is_empty() && dest_cc != owner
}

fn item_label(lang: Lang, id: &str) -> String {
    ek(lang, &format!("ek_item_{id}")).unwrap_or_else(|| id.to_string())
}

fn ek(lang: Lang, key: &str) -> Option<String> {
    let text = crate::locales_store::texts(crate::locales_store::TextFile::Errand, lang);
    let line = text.get(key)?;
    if line.is_empty() || line == key {
        None
    } else {
        Some(line.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Lang;
    use serde::Deserialize;
    use super::super::state::State;
    use super::super::Share;

    fn clock() -> crate::errands::CallClock {
        let owner = chrono::DateTime::parse_from_rfc3339("2026-12-20T10:00:00+08:00").unwrap();
        crate::errands::CallClock::for_number_at(owner, "+886212345678", "tw")
    }

    fn lang() -> Lang {
        Lang::ZhTw
    }

    fn owner() -> OwnerFacts<'static> {
        OwnerFacts { name: "王先生" }
    }

    fn book() -> SpecId {
        SpecId { place: "restaurant", action: "book" }
    }

    #[test]
    fn checklist_snapshot_freezes_the_spec_and_a_new_attempt() {
        let answers = BTreeMap::from([("party".into(), "2".into()), ("name".into(), "王先生".into())]);
        let c = build(book(), None, "訂餐廳 明晚七點", &answers, &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None)
            .expect("restaurant.book");
        assert_eq!(c.spec, "restaurant.book");
        assert_eq!(c.attempt, 1);
        assert_eq!(c.owner_frozen_at, "2026-12-20T10:00:00+08:00");
        assert_ne!(c.spec_version, 0);
        assert!(c.items.iter().any(|i| i.id == "party" && i.owner.is_some()));
        assert!(c.items.iter().any(|i| i.id == "name" && i.owner.as_ref().is_some_and(|v| v.text == "王先生")));
        let again = serde_json::from_str::<Checklist>(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(again.spec, c.spec);
    }

    #[test]
    fn checklist_snapshot_retry_redial_follow_up_and_restart() {
        let mut answers = BTreeMap::from([("name".into(), "王先生".into()), ("id_number".into(), "SYNTH-ID-9K2".into())]);
        let each = take_each_time(&mut answers);
        assert!(!answers.contains_key("id_number"));
        let mut c = build(
            SpecId { place: "clinic", action: "book" },
            None,
            "診所 明天十點",
            &answers,
            &each,
            &OwnerFacts { name: "" },
            &clock(),
            "+886212345678",
            "tw",
            lang(),
            None,
        )
        .expect("clinic.book");
        let id = c.item_mut("id_number").unwrap();
        assert_eq!(id.owner.as_ref().map(|v| v.text.as_str()), Some("SYNTH-ID-9K2"));
        assert_eq!(id.share, Share::EachTime);
        c.item_mut("time").unwrap().state = State::Confirmed;
        c.item_mut("time").unwrap().theirs = Some(Val { text: "十點".into(), norm: json!("10:00") });

        c.begin_retry();
        assert_eq!(c.attempt, 2);
        assert!(c.item_mut("id_number").unwrap().owner.is_none(), "each_time is asked again");
        assert!(c.item_mut("name").unwrap().owner.is_some(), "a normal value stays");
        assert_ne!(c.item_mut("time").unwrap().state, State::Confirmed);
        assert!(c.item("time").unwrap().theirs.is_none());
        assert!(c.past.last().is_some_and(|p| p.items.iter().any(|i| i.id == "time" && i.theirs.is_some())));

        c.item_mut("id_number").unwrap().owner = Some(Val { text: "SYNTH-ID-9K2".into(), norm: json!("SYNTH-ID-9K2") });
        c.begin_redial();
        assert_eq!(c.attempt, 3);
        assert!(c.item_mut("id_number").unwrap().owner.is_none());
        assert!(c.item_mut("name").unwrap().owner.is_some());

        let follow = build(
            SpecId { place: "clinic", action: "book" },
            None,
            "再問一次",
            &BTreeMap::new(),
            &BTreeMap::new(),
            &OwnerFacts { name: "" },
            &clock(),
            "+886212345678",
            "tw",
            lang(),
            Some(&c),
        )
        .unwrap();
        assert_eq!(follow.attempt, 1);
        assert!(follow.items.iter().find(|i| i.id == "id_number").unwrap().owner.is_none());
        assert_eq!(follow.items.iter().find(|i| i.id == "name").unwrap().owner_from, "earlier");

        let mut heard = follow;
        heard.item_mut("time").unwrap().state = State::Heard;
        heard.item_mut("accepted").unwrap().state = State::Confirmed;
        heard.on_restart();
        // plan_final.md §3.9 line 416: heard stays heard, and is not promoted.
        // confirmed is not demoted; the plan does not say to.
        assert_eq!(heard.item_mut("time").unwrap().state, State::Heard);
        assert_eq!(heard.item_mut("accepted").unwrap().state, State::Confirmed);
        heard.on_restart();
        assert_eq!(heard.item_mut("accepted").unwrap().state, State::Confirmed);
    }

    #[test]
    fn checklist_snapshot_each_time_stays_off_the_note() {
        let mut answers = BTreeMap::from([
            ("note".into(), "請用王先生".into()),
            ("address".into(), "SYNTH-ADDR-9K2 路 1 號".into()),
            ("birth_date".into(), "1990-01-02".into()),
            ("id_number".into(), "SYNTH-ID-9K2".into()),
        ]);
        let each = take_each_time(&mut answers);
        assert_eq!(answers.get("note").map(String::as_str), Some("請用王先生"));
        assert!(!answers.values().any(|v| v.contains("SYNTH-")));
        let blob = format!("{answers:?} {each:?}");
        assert!(blob.contains("SYNTH-ID-9K2"));
        assert!(!answers.get("note").unwrap().contains("SYNTH-"));
    }

    #[test]
    fn checklist_legacy_card_is_absent_when_the_setting_is_off() {
        let guess = KindGuess { spec: Some(book()), sure: true };
        assert!(card(guess, "", None, "訂餐廳", &owner(), &clock(), "+886212345678", "tw", "886", lang()).is_none());
        assert!(card(guess, "off", None, "訂餐廳", &owner(), &clock(), "+886212345678", "tw", "886", lang()).is_none());
        assert!(card(guess, "clinic.book", None, "訂餐廳", &owner(), &clock(), "+886212345678", "tw", "886", lang()).is_none());
        assert!(card(KindGuess { spec: None, sure: false }, "restaurant.book", None, "hello", &owner(), &clock(), "+886212345678", "tw", "886", lang()).is_none());
    }

    #[test]
    fn checklist_snapshot_ambiguous_hour_is_two_candidates() {
        let view = card(
            KindGuess { spec: Some(book()), sure: true },
            "restaurant.book",
            None,
            "訂餐廳 7點 2位",
            &owner(),
            &clock(),
            "+886212345678",
            "tw",
            "886",
            lang(),
        )
        .expect("card");
        let choices = &view["time_choices"];
        let text = choices.to_string();
        assert!(text.contains("07:00") && text.contains("19:00"), "{text}");
        assert_eq!(view["spec"], "restaurant.book");
        assert!(view["confirm"].as_array().unwrap().iter().any(|v| v.as_str() == Some("日期時間")));
        assert!(view["popup"].as_array().unwrap().is_empty(), "a restaurant booking has no each_time give item");
        assert!(!view.to_string().contains("代打清單"));
        assert!(!view.to_string().contains("要確認的事"));
    }

    #[test]
    fn checklist_snapshot_popup_lists_each_time_give_items() {
        let view = card(
            KindGuess { spec: Some(SpecId { place: "clinic", action: "book" }), sure: false },
            "clinic.book",
            None,
            "幫我掛診所",
            &owner(),
            &clock(),
            "+886212345678",
            "tw",
            "886",
            lang(),
        )
        .expect("clinic card");
        let popup: Vec<&str> = view["popup"].as_array().unwrap().iter().filter_map(|v| v.get("item").and_then(Value::as_str)).collect();
        assert!(popup.contains(&"birth_date"), "{popup:?}");
        assert!(popup.contains(&"id_number"), "{popup:?}");
        assert!(!view["give"].to_string().contains("id_number"));
        assert!(view["confirm"].as_array().unwrap().len() <= 3 || view["confirm"].as_array().unwrap().iter().all(|v| v.as_str() != Some("證件號")));
    }

    #[test]
    fn checklist_old_records_round_trip_without_the_field() {
        let old = r#"{"id":"e1","task":"訂位","number":"0912345678"}"#;
        let with = r#"{"id":"e2","task":"訂位","checklist":{"schema":1,"spec":"restaurant.book","items":[]}}"#;
        let bare: serde_json::Value = serde_json::from_str(old).unwrap();
        assert!(bare.get("checklist").is_none());
        #[derive(Deserialize)]
        struct Old {
            id: String,
        }
        let read: Old = serde_json::from_str(with).unwrap();
        assert_eq!(read.id, "e2");
        let loaded: Checklist = serde_json::from_str(r#"{"spec":"restaurant.book"}"#).unwrap();
        assert_eq!(loaded.spec, "restaurant.book");
        assert_eq!(loaded.attempt, 0);
    }

    #[test]
    fn checklist_need_reference_rejects_a_new_time_only() {
        let none = BTreeMap::new();
        let clk = clock();
        let number = "+886212345678";
        // A bare cancel, a reschedule that only names the new time, and the same in Japanese.
        assert!(!has_reference("cancel my restaurant booking", &none, None, Lang::En, &clk, number, "tw"));
        assert!(!has_reference("餐廳改到明天晚上七點", &none, None, Lang::ZhTw, &clk, number, "tw"));
        assert!(!has_reference("レストランの予約変更、明日の7時", &none, None, Lang::Ja, &clk, number, "tw"));
        let marked = has_reference("餐廳改期，原本是明晚七點", &none, None, Lang::ZhTw, &clk, number, "tw");
        assert!(marked, "a time after 原本 is the booking already made");
        let answers = BTreeMap::from([("booking_ref".into(), "SYNTH-REF-9K2".into())]);
        assert!(has_reference("cancel my restaurant booking", &answers, None, Lang::En, &clk, number, "tw"));
    }

    #[test]
    fn checklist_need_reference_a_wish_is_not_the_booking_already_made() {
        let none = BTreeMap::new();
        let clk = clock();
        let number = "+886212345678";
        for (task, lang) in [
            ("餐廳原本想訂 7 點，改成 8 點", Lang::ZhTw),
            ("餐廳原本是想訂7點，改成8點", Lang::ZhTw),
            ("I originally wanted 7pm at the restaurant, change it to 8pm", Lang::En),
            ("レストラン、もともと7時に予約したかったけど8時に変更", Lang::Ja),
        ] {
            assert!(!has_reference(task, &none, None, lang, &clk, number, "tw"), "{task}");
        }
        for (task, lang) in [
            ("餐廳原本訂明晚七點，改成八點", Lang::ZhTw),
            ("餐廳已訂明晚七點，想改到八點", Lang::ZhTw),
            ("Our table was booked for 7pm tomorrow, move it to 8pm", Lang::En),
            ("明日7時に予約していたのを8時に変更", Lang::Ja),
        ] {
            assert!(has_reference(task, &none, None, lang, &clk, number, "tw"), "{task}");
        }
    }

    fn reschedule(task: &str, answers: &BTreeMap<String, String>, lang: Lang) -> Checklist {
        build(SpecId { place: "restaurant", action: "reschedule" }, None, task, answers, &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang, None)
            .expect("restaurant.reschedule")
    }

    fn owner_norm(c: &Checklist, id: &str) -> Option<Value> {
        c.item(id).and_then(|i| i.owner.as_ref()).map(|v| v.norm.clone())
    }

    #[test]
    fn checklist_snapshot_original_time_and_new_time_are_read_apart() {
        let c = reschedule("餐廳原本訂明晚七點，改成後天晚上八點", &BTreeMap::new(), lang());
        assert_eq!(owner_norm(&c, "orig_time").unwrap()["local"], "2026-12-21T19:00");
        assert_eq!(owner_norm(&c, "time").unwrap()["local"], "2026-12-22T20:00");
        let c = reschedule("餐廳原本訂明晚七點，改成八點", &BTreeMap::new(), lang());
        assert_eq!(owner_norm(&c, "orig_time").unwrap()["local"], "2026-12-21T19:00");
        assert_ne!(owner_norm(&c, "time"), owner_norm(&c, "orig_time"), "the new time is not the original one");
        let c = reschedule("Our table was booked for 7pm tomorrow, move it to 9pm the day after tomorrow", &BTreeMap::new(), Lang::En);
        assert_eq!(owner_norm(&c, "orig_time").unwrap()["local"], "2026-12-21T19:00");
        assert_ne!(owner_norm(&c, "time"), owner_norm(&c, "orig_time"));
        let c = reschedule("明日7時に予約していたのを8時に変更", &BTreeMap::new(), Lang::Ja);
        assert!(owner_norm(&c, "orig_time").is_some());
        assert_ne!(owner_norm(&c, "time"), owner_norm(&c, "orig_time"));
        // A wish is no original booking: nothing frozen as one.
        let c = reschedule("餐廳原本想訂 7 點，改成 8 點", &BTreeMap::new(), lang());
        assert!(owner_norm(&c, "orig_time").is_none());
    }

    #[test]
    fn checklist_snapshot_booking_ref_fills_the_reference_number() {
        let answers = BTreeMap::from([("booking_ref".into(), "SYNTH-REF-9K2".into())]);
        let c = reschedule("餐廳訂位改到後天", &answers, lang());
        let r = c.item("reference_no").unwrap();
        assert_eq!(r.owner.as_ref().map(|v| v.text.as_str()), Some("SYNTH-REF-9K2"));
        assert_eq!(r.state, State::Given);
        let own = BTreeMap::from([("reference_no".into(), "SYNTH-OWN-1".into()), ("booking_ref".into(), "SYNTH-REF-9K2".into())]);
        let c = reschedule("餐廳訂位改到後天", &own, lang());
        assert_eq!(c.item("reference_no").unwrap().owner.as_ref().map(|v| v.text.as_str()), Some("SYNTH-OWN-1"));
    }

    #[test]
    fn checklist_debug_hides_address_birth_date_and_id_number() {
        let mut answers = BTreeMap::from([
            ("address".into(), "SYNTH-ADDR-9K2 路 1 號".into()),
            ("birth_date".into(), "1990-01-02".into()),
            ("id_number".into(), "SYNTH-ID-9K2".into()),
        ]);
        let each = take_each_time(&mut answers);
        let c = build(
            SpecId { place: "clinic", action: "book" },
            None,
            "掛診所",
            &answers,
            &each,
            &OwnerFacts { name: "" },
            &clock(),
            "+886212345678",
            "tw",
            lang(),
            None,
        )
        .expect("clinic.book");
        let dumped = format!("{c:?}");
        assert!(!dumped.contains("SYNTH-ADDR-9K2"), "{dumped}");
        assert!(!dumped.contains("SYNTH-ID-9K2"), "{dumped}");
        assert!(!dumped.contains("1990-01-02"), "{dumped}");
        assert!(dumped.contains("set"), "{dumped}");
    }

    #[test]
    fn checklist_follow_up_keeps_the_frozen_spec_and_overlay_version() {
        let mut c = build(
            SpecId { place: "clinic", action: "book" },
            None,
            "診所 明天十點",
            &BTreeMap::new(),
            &BTreeMap::new(),
            &OwnerFacts { name: "" },
            &clock(),
            "+886212345678",
            "tw",
            lang(),
            None,
        )
        .expect("clinic.book");
        c.spec_version = 7;
        c.overlay_version = 3;
        c.overlay_derived = false;
        c.region = "jp".into();
        c.done.calendar = false;
        let follow = build_from_snapshot(
            &c,
            "再問一次",
            &BTreeMap::new(),
            &BTreeMap::new(),
            &OwnerFacts { name: "" },
            &clock(),
            "+886212345678",
            "tw",
            lang(),
        );
        assert_eq!(follow.spec_version, 7);
        assert_eq!(follow.overlay_version, 3);
        assert!(!follow.overlay_derived);
        assert_eq!(follow.region, "jp");
        assert!(!follow.done.calendar);
        assert_eq!(follow.items.len(), c.items.len());
        assert_eq!(follow.spec, c.spec);
    }

    #[test]
    fn checklist_card_missing_comes_from_the_spec() {
        let (missing, optional) = asked(
            SpecId { place: "clinic", action: "book" },
            None,
            "掛診所",
            &OwnerFacts { name: "" },
            &clock(),
            "+886212345678",
            "tw",
            lang(),
        )
        .expect("clinic.book");
        let keys: Vec<&str> = missing.iter().filter_map(|v| v.get("key").and_then(Value::as_str)).collect();
        assert_eq!(keys, vec!["time", "item", "visit_type", "for_whom", "name"], "{keys:?}");
        assert!(missing.iter().all(|v| v.get("key").is_some() && v.get("question").and_then(Value::as_str).is_some_and(|s| !s.is_empty())));
        assert!(missing.iter().all(|v| v["item"] == v["key"] && v["type"].as_str().is_some_and(|t| !t.is_empty())));
        assert_eq!(missing[0]["type"], "datetime");
        let more: Vec<&str> = optional.iter().filter_map(|v| v.get("key").and_then(Value::as_str)).collect();
        assert_eq!(more.first(), Some(&"phone"), "the sixth question goes to more details: {more:?}");
        for popup in ["birth_date", "id_number", "address"] {
            assert!(!keys.contains(&popup) && !more.contains(&popup), "{popup}");
        }
    }

    #[test]
    fn checklist_ask_uses_the_whole_sentence_when_offline() {
        let task = "餐廳有沒有素食";
        let (missing, _) = asked(SpecId { place: "restaurant", action: "ask" }, None, task, &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0]["key"], "answer_1");
        assert_eq!(missing[0]["question"], task);
    }

    #[test]
    fn checklist_optional_includes_overlay_optional_add() {
        let place = place_habits::Place {
            checklist: Some(json!({"schema": 1, "optional_add": ["name_kana"]})),
            ..Default::default()
        };
        let mut types = std::collections::BTreeMap::new();
        types.insert("restaurant".into(), place);
        let region = place_habits::Region { types, ..Default::default() };
        let (_, optional) = asked(book(), Some(&region), "訂餐廳", &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        let keys: Vec<&str> = optional.iter().filter_map(|v| v.get("key").and_then(Value::as_str)).collect();
        assert!(keys.contains(&"name_kana"), "{keys:?}");
        for key in ["allergy", "kids_detail", "seating_pref", "customization"] {
            assert!(keys.contains(&key), "every detail the other side may ask the owner gives is offered: {keys:?}");
        }
        // A choice the owner may make ahead is offered to add (plan §4.1 point 5, §14.0).
        assert!(keys.contains(&"waitlist"), "{keys:?}");
        // Their other offer and an extra fee have no question: asked on the call. No deposit named, none.
        for key in ["alt_offer", "extra_fee", "deposit"] {
            assert!(!keys.contains(&key), "{key}: {keys:?}");
        }
    }

    const NINE: [Lang; 9] = [Lang::ZhTw, Lang::ZhCn, Lang::En, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt];

    fn keys_of(list: &[Value]) -> Vec<String> {
        list.iter().filter_map(|v| v.get("key").and_then(Value::as_str)).map(str::to_string).collect()
    }

    /// Audit #27 and PR #378 review P1-4: every spec shipped, in the nine
    /// languages, with and without a region: every question has words (never
    /// its code). A choice to make ahead with words (a waiting list) is among
    /// the details the owner may add; one with none (their other offer, an
    /// extra fee) is not, nor a deposit the task does not name.
    #[test]
    fn checklist_card_questions_have_words_and_choices_with_words_are_offered() {
        let tw = place_habits::for_country("tw");
        let mut cards = 0;
        for (place, action) in bageo_packs::errand_spec::spec_ids() {
            let id = SpecId { place, action };
            let Some(resolved) = spec(id) else { continue };
            for lang in NINE {
                for region in [None, tw.as_deref()] {
                    let (missing, optional) = asked(id, region, "幫我處理一下", &OwnerFacts { name: "" }, &clock(), "+886212345678", "tw", lang).unwrap();
                    cards += 1;
                    for v in missing.iter().chain(&optional) {
                        let key = v["key"].as_str().unwrap();
                        let q = v["question"].as_str().unwrap_or("");
                        assert!(!q.trim().is_empty() && q != key, "{place}.{action} {lang:?}: {key} shows {q:?}");
                        // An `ask`'s own question is the task, as its `answer_1`.
                        if let Some(item) = resolved.items.iter().find(|i| i.id == key && !key.starts_with("answer_")) {
                            assert!(item.role != Role::Get, "{place}.{action}: {key} is {:?}", item.role);
                        }
                    }
                    for key in ["alt_offer", "extra_fee", "deposit"] {
                        assert!(!keys_of(&optional).iter().any(|k| k == key), "{place}.{action} {lang:?}: {key}");
                    }
                }
            }
        }
        assert!(cards >= 36 * 9, "{cards}");
        // The control: a restaurant booking offers the waiting list, in words, in every one of the nine.
        for lang in NINE {
            let (_, optional) = asked(book(), None, "訂餐廳", &owner(), &clock(), "+886212345678", "tw", lang).unwrap();
            let waitlist = optional.iter().find(|v| v["key"] == "waitlist").unwrap_or_else(|| panic!("{lang:?}: {optional:?}"));
            let q = waitlist["question"].as_str().unwrap();
            assert!(!q.trim().is_empty() && q != "waitlist", "{lang:?}: {q:?}");
        }
    }

    /// Audit #23: a region's must-have given only for one errand (an address)
    /// that the spec does not collect is not asked: its answer would be taken
    /// out of the answers with nowhere to go. A spec that has it asks on the popup.
    #[test]
    fn checklist_region_address_is_asked_only_where_the_spec_keeps_it() {
        let tw = place_habits::for_country("tw");
        assert!(place_habits::must_have(tw.as_deref(), "home_service").contains(&"address"), "the control: tw needs an address there");
        let cancel = SpecId { place: "home_service", action: "cancel" };
        let (missing, optional) = asked(cancel, tw.as_deref(), "取消水電師傅的預約，單號 AB123", &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        assert!(!keys_of(&missing).contains(&"address".to_string()) && !keys_of(&optional).contains(&"address".to_string()), "{missing:?} {optional:?}");
        let mut answers = BTreeMap::from([("address".to_string(), "SYNTH-ADDR-9K2 路 1 號".to_string()), ("reference_no".to_string(), "AB123".to_string())]);
        let each = take_each_time(&mut answers);
        let c = build(cancel, tw.as_deref(), "取消水電師傅的預約", &answers, &each, &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
        assert!(c.item("address").is_none(), "the spec has no address");
        let book = SpecId { place: "home_service", action: "book" };
        let view = card(KindGuess { spec: Some(book), sure: true }, "home_service.book", tw.as_deref(), "找水電師傅", &owner(), &clock(), "+886212345678", "tw", "886", lang()).unwrap();
        assert!(view["popup"].to_string().contains("address"), "{view}");
        let (missing, _) = asked(book, tw.as_deref(), "找水電師傅", &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        assert!(!keys_of(&missing).contains(&"address".to_string()));
    }

    /// Audit #15: the time picked on the card ("19:00") stays on the day the
    /// task names; a whole new date in the answer moves it.
    #[test]
    fn checklist_a_picked_time_keeps_the_tasks_day() {
        let task = "幫我訂餐廳，明天七點兩位";
        let view = card(KindGuess { spec: Some(book()), sure: true }, "restaurant.book", None, task, &owner(), &clock(), "+886212345678", "tw", "886", lang()).unwrap();
        assert_eq!(view["time_choices"][0]["date"], "2026-12-21", "{view}");
        assert_eq!(view["time_choices"][0]["tz"], "Asia/Taipei", "{view}");
        let at = |answer: &str| {
            let answers = BTreeMap::from([("time".to_string(), answer.to_string())]);
            let c = build(book(), None, task, &answers, &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
            owner_norm(&c, "time").unwrap()
        };
        assert_eq!(at("19:00")["local"], "2026-12-21T19:00");
        assert_eq!(at("下午三點")["local"], "2026-12-21T15:00");
        assert_eq!(at("2026-12-25 19:00")["local"], "2026-12-25T19:00", "a whole new date moves it");
        let c = build(book(), None, "幫我訂餐廳 兩位", &BTreeMap::from([("time".to_string(), "19:00".to_string())]), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
        assert_eq!(owner_norm(&c, "time").unwrap()["local"], "2026-12-20T19:00", "no day named: today, as before");
    }

    /// Audit #22: a reference that does not read ("unknown") does not name the booking.
    #[test]
    fn checklist_need_reference_needs_a_reference_that_reads() {
        let clk = clock();
        let task = "餐廳訂位改到明晚七點";
        let with = |key: &str, value: &str| has_reference(task, &BTreeMap::from([(key.to_string(), value.to_string())]), None, lang(), &clk, "+886212345678", "tw");
        assert!(!with("orig_time", "unknown"));
        assert!(!with("orig_time", "不知道"));
        assert!(!with("reference_no", "unknown"));
        assert!(!with("booking_ref", "n/a"));
        // PR #378 review P2 (#22): an owner's "forgot" in English is no number either.
        for none in ["forgot", "I forgot", "unsure", "No clue", "missing"] {
            assert!(!with("reference_no", none), "{none}");
        }
        assert!(with("reference_no", "123"));
        // Carried from an earlier errand: the same check.
        let carried = |value: &str| reschedule(task, &BTreeMap::from([("reference_no".to_string(), value.to_string())]), lang());
        assert!(!has_reference("餐廳訂位改到後天", &BTreeMap::new(), Some(&carried("unknown")), lang(), &clk, "+886212345678", "tw"));
        assert!(has_reference("餐廳訂位改到後天", &BTreeMap::new(), Some(&carried("AB123")), lang(), &clk, "+886212345678", "tw"));
        assert!(with("orig_time", "今晚六點"));
        assert!(with("orig_time", "12/21"));
        assert!(with("reference_no", "AB123"));
        assert!(with("reference_no", "QXZWT"));
    }

    /// Audit #24: a follow-up's own new time and party come before the
    /// earlier errand's; what it does not say stays the earlier one's.
    #[test]
    fn checklist_follow_up_takes_its_own_new_values_first() {
        let prev = build(book(), None, "幫我訂餐廳，明天晚上七點兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
        assert_eq!(owner_norm(&prev, "time").unwrap()["local"], "2026-12-21T19:00");
        let follow = build_from_snapshot(&prev, "改成後天晚上八點四位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang());
        assert_eq!(owner_norm(&follow, "time").unwrap()["local"], "2026-12-22T20:00");
        assert_eq!(owner_norm(&follow, "party").unwrap(), json!({"adults": 4}));
        assert_eq!(follow.item("time").unwrap().owner_from, "task");
        let again = build_from_snapshot(&prev, "再問一次", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang());
        assert_eq!(owner_norm(&again, "time").unwrap()["local"], "2026-12-21T19:00");
        assert_eq!(again.item("party").unwrap().owner_from, "earlier");
        let only_party = build_from_snapshot(&prev, "改成四位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang());
        assert_eq!(owner_norm(&only_party, "party").unwrap(), json!({"adults": 4}));
        assert_eq!(owner_norm(&only_party, "time").unwrap()["local"], "2026-12-21T19:00");
    }

    /// Audit #29: an `ask` freezes the questions the owner has, and only
    /// those make it done.
    #[test]
    fn checklist_ask_freezes_only_the_questions_asked() {
        let ask = SpecId { place: "restaurant", action: "ask" };
        let c = build(ask, None, "餐廳有沒有素食", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
        let answers: Vec<&str> = c.items.iter().filter(|i| i.id.starts_with("answer_")).map(|i| i.id.as_str()).collect();
        assert_eq!(answers, ["answer_1"]);
        assert_eq!(c.done.heard, ["answer_1"]);
        let two = BTreeMap::from([("answer_1".to_string(), "有素食嗎".to_string()), ("answer_2".to_string(), "要訂位嗎".to_string())]);
        let c = build(ask, None, "餐廳有沒有素食", &two, &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
        assert_eq!(c.done.heard, ["answer_1", "answer_2"]);
        assert!(c.item("answer_3").is_none());
        // Another action keeps its done rule.
        let b = build(book(), None, "訂餐廳 明晚七點 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), None).unwrap();
        assert_eq!(b.done, spec(book()).unwrap().done);
    }

    /// Audits #30, #31: a name, a phone and a party said in the task are not
    /// asked again, in a long task too.
    #[test]
    fn checklist_task_name_phone_and_party_are_not_asked_again() {
        let nobody = OwnerFacts { name: "" };
        let missing_of = |task: &str, lang: Lang| {
            let (missing, _) = asked(book(), None, task, &nobody, &clock(), "+886212345678", "tw", lang).unwrap();
            keys_of(&missing)
        };
        assert!(missing_of("明晚七點兩位，姓王，0912345678", Lang::ZhTw).is_empty(), "{:?}", missing_of("明晚七點兩位，姓王，0912345678", Lang::ZhTw));
        assert_eq!(missing_of("Book a table for two tomorrow at 7 pm under Lee", Lang::En), ["phone"]);
        assert_eq!(missing_of("明晚七點兩位", Lang::ZhTw), ["name", "phone"], "the control: nothing named, both asked");
        let long = format!("{}明天晚上七點兩位", "x".repeat(81));
        assert_eq!(missing_of(&long, Lang::ZhTw), ["name", "phone"], "a long task reads as a short one");
        let c = build(book(), None, &long, &BTreeMap::new(), &BTreeMap::new(), &nobody, &clock(), "+886212345678", "tw", lang(), None).unwrap();
        let time = c.item("time").unwrap().owner.clone().unwrap();
        assert_eq!(time.norm["local"], "2026-12-21T19:00");
        assert!(time.text.chars().count() <= 80);
        // Two names, or a shop's name that only looks like one: asked.
        assert!(missing_of("幫我訂王品牛排 明晚七點兩位", Lang::ZhTw).contains(&"name".to_string()));
    }

    /// Audit #32: with the original time known, the booking number is a
    /// detail the owner may add, not a question; in a cancel too.
    #[test]
    fn checklist_original_booking_is_asked_once() {
        let resched = SpecId { place: "restaurant", action: "reschedule" };
        let (missing, optional) = asked(resched, None, "餐廳原本訂明晚七點，改到後天晚上八點", &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        assert!(!keys_of(&missing).iter().any(|k| k == "reference_no" || k == "orig_time"), "{missing:?}");
        assert!(keys_of(&optional).contains(&"reference_no".to_string()), "{optional:?}");
        let cancel = SpecId { place: "restaurant", action: "cancel" };
        let (missing, _) = asked(cancel, None, "取消原訂明晚七點的餐廳訂位", &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        assert!(!keys_of(&missing).iter().any(|k| k == "reference_no" || k == "orig_time"), "{missing:?}");
        // Neither known: both stay questions.
        let (missing, _) = asked(cancel, None, "取消餐廳訂位", &owner(), &clock(), "+886212345678", "tw", lang()).unwrap();
        assert!(keys_of(&missing).contains(&"reference_no".to_string()) && keys_of(&missing).contains(&"orig_time".to_string()), "{missing:?}");
    }

    /// Audit #12: the time booked is over only once every reading of it is.
    #[test]
    fn checklist_time_passed_counts_every_reading() {
        let number = "+886212345678";
        let at = |s: &str| crate::errands::CallClock::for_number_at(chrono::DateTime::parse_from_rfc3339(s).unwrap(), number, "tw");
        let passed = |c: &Checklist, s: &str| time_passed(c, &at(s), number, "tw");
        let fixed = build(book(), None, "訂餐廳 明晚七點 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), number, "tw", lang(), None).unwrap();
        assert!(!passed(&fixed, "2026-12-21T18:59:00+08:00"));
        assert!(passed(&fixed, "2026-12-21T19:01:00+08:00"));
        let bare = build(book(), None, "訂餐廳 明天7點 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), number, "tw", lang(), None).unwrap();
        assert!(!passed(&bare, "2026-12-21T10:00:00+08:00"), "19:00 is still ahead");
        assert!(passed(&bare, "2026-12-21T19:30:00+08:00"));
        let options = build(book(), None, "訂餐廳 明晚七點或八點都可以 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), number, "tw", lang(), None).unwrap();
        assert!(!passed(&options, "2026-12-21T19:30:00+08:00"), "20:00 is still ahead");
        assert!(passed(&options, "2026-12-21T20:01:00+08:00"));
        let none = build(book(), None, "訂餐廳 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), number, "tw", lang(), None).unwrap();
        assert!(!passed(&none, "2030-01-01T00:00:00+08:00"), "no time frozen: nothing to check");
    }

    /// PR #378 review P1-3: a time frozen with its zone is read on that
    /// zone's clock, wherever the owner is now and whatever the call's clock
    /// says; one frozen with no zone on the latest clock of the number's country.
    #[test]
    fn checklist_time_passed_reads_the_frozen_zone() {
        let number = "02-2345-6789";
        let c = build(book(), None, "訂餐廳 明晚七點 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &clock(), number, "tw", lang(), None).unwrap();
        assert_eq!(owner_norm(&c, "time").unwrap(), json!({"local": "2026-12-21T19:00", "tz": "Asia/Taipei"}));
        let moment = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
        let away = |s: &str, theirs: Option<(&str, &str)>| crate::errands::CallClock {
            owner: moment(s),
            theirs: theirs.map(|(t, z)| (moment(t), z.to_string())),
            day_unknown: false,
        };
        // The owner moved to Los Angeles: 4 hours past in Taipei. To Auckland: 5 hours ahead.
        assert!(time_passed(&c, &away("2026-12-21T07:00:00-08:00", None), number, "tw"), "4 hours late");
        assert!(!time_passed(&c, &away("2026-12-21T19:00:00+13:00", None), number, "tw"), "5 hours early");
        // The call's clock now another zone's (New York): the frozen zone is the one meant.
        let ny = away("2026-12-21T23:00:00+08:00", Some(("2026-12-21T10:00:00-05:00", "America/New_York")));
        assert!(time_passed(&c, &ny, number, "tw"), "4 hours late in Taipei");
        let ny_early = away("2026-12-21T18:00:00+08:00", Some(("2026-12-21T05:00:00-05:00", "America/New_York")));
        assert!(!time_passed(&c, &ny_early, number, "tw"), "an hour ahead in Taipei");
        // No zone frozen (a +1 toll-free number): the latest clock of the United States, Hawaii's.
        let toll = "+18005550199";
        let toll_at = |s: &str| crate::errands::CallClock::for_number_at(moment(s), toll, "tw");
        let made = toll_at("2026-12-20T10:00:00+08:00");
        assert!(made.day_unknown);
        let unknown = build(book(), None, "訂餐廳 2026-12-20 19:00 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &made, toll, "tw", lang(), None).unwrap();
        assert!(owner_norm(&unknown, "time").unwrap()["tz"].is_null(), "{:?}", owner_norm(&unknown, "time"));
        assert!(time_passed(&unknown, &toll_at("2026-12-21T14:59:00+08:00"), toll, "tw"), "past in Hawaii (19:00 HST is 13:00 in Taipei the next day)");
        assert!(!time_passed(&unknown, &toll_at("2026-12-21T12:59:00+08:00"), toll, "tw"), "still ahead in Hawaii");
        // Not even a country: half a day past the owner's own clock.
        let nowhere = Checklist { items: unknown.items.clone(), ..Checklist::default() };
        assert!(!time_passed(&nowhere, &toll_at("2026-12-21T06:59:00+08:00"), "", "tw"));
        assert!(time_passed(&nowhere, &toll_at("2026-12-21T07:01:00+08:00"), "", "tw"));
    }

    /// PR #378 second review P1: with no system zone data (Windows, or one
    /// older than the built-in rules) a frozen zone of a country of many
    /// clocks is still read by its own rule, and the number read anew by a
    /// changed home never stands in for it.
    #[test]
    fn checklist_time_passed_reads_the_frozen_zone_without_system_zones() {
        crate::errands::without_system_zones(|| {
            let moment = |s: &str| chrono::DateTime::parse_from_rfc3339(s).unwrap();
            let t = moment("2026-12-21T12:00:00Z").timestamp();
            let offset = |zone: &str| crate::errands::zone_offset(zone, "", "tw", t).map(|o| o.local_minus_utc() / 3600);
            assert_eq!(offset("America/New_York"), Some(-5));
            assert_eq!(offset("America/Los_Angeles"), Some(-8));
            assert_eq!(offset("Australia/Sydney"), Some(11));
            assert_eq!(offset("Europe/Madrid"), Some(1));
            assert_eq!(offset("Asia/Taipei"), Some(8), "the control: a one-clock country");
            assert_eq!(offset("Mars/Olympus_Mons"), None);
            // Booked in New York with home "us"; home changed to "tw" before the dial.
            let number = "212-555-0100";
            let made = crate::errands::CallClock::for_number_at(moment("2026-12-20T10:00:00-05:00"), number, "us");
            let c = build(book(), None, "訂餐廳 明晚七點 兩位", &BTreeMap::new(), &BTreeMap::new(), &owner(), &made, number, "us", lang(), None).unwrap();
            assert_eq!(owner_norm(&c, "time").unwrap(), json!({"local": "2026-12-21T19:00", "tz": "America/New_York"}));
            let passed = |s: &str| time_passed(&c, &crate::errands::CallClock::for_number_at(moment(s), number, "tw"), number, "tw");
            assert!(!passed("2026-12-21T19:01:00+08:00"), "06:01 in New York, 13 hours early");
            assert!(!passed("2026-12-21T18:59:00-05:00"));
            assert!(passed("2026-12-21T19:01:00-05:00"));
            // A frozen zone not known at all: over only once UTC−12 is past it.
            let mut odd = c.clone();
            for item in odd.items.iter_mut().filter(|i| i.id == "time") {
                if let Some(v) = item.owner.as_mut() {
                    v.norm["tz"] = json!("Mars/Olympus_Mons");
                }
            }
            let passed = |s: &str| time_passed(&odd, &crate::errands::CallClock::for_number_at(moment(s), number, "tw"), number, "tw");
            assert!(!passed("2026-12-21T19:01:00+08:00"), "not read on the new home's clock");
            assert!(!passed("2026-12-22T06:59:00Z"));
            assert!(passed("2026-12-22T07:01:00Z"));
        });
    }

    #[test]
    fn checklist_id_number_label_names_the_number() {
        let fr = super::item_label(Lang::Fr, "id_number");
        let es = super::item_label(Lang::Es, "id_number");
        let pt = super::item_label(Lang::Pt, "id_number");
        assert!(fr.contains("Numéro"), "{fr}");
        assert!(es.contains("Número"), "{es}");
        assert!(pt.contains("Número"), "{pt}");
        assert!(!fr.eq_ignore_ascii_case("Pièce d'identité"));
        assert!(!es.eq_ignore_ascii_case("Documento"));
        assert!(!pt.eq_ignore_ascii_case("Documento"));
    }
}
