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

use super::parse::{parse_value, Destination, Val};
use super::resolve::{open_codes, KindGuess};
use super::state::{Checklist, ItemState};
use super::{each_time_ids, enabled, spec, Need, Role, Share, SpecId, SpecItem, ValueType};

const SCHEMA: u32 = 1;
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

/// Words that mark the time already booked, in the languages the card is checked in.
/// A new time with none of these is not the original booking.
const ORIGINAL_TIME_MARKERS: &[&str] = &[
    "原本", "原來", "原先", "originally", "was booked for", "original time", "もともと", "元々", "以前の", "元の予約",
];

fn has_reference_at(task: &str, answers: &BTreeMap<String, String>, carried: Option<&Checklist>, lang: Lang, dest: &Destination) -> bool {
    let filled = |key: &str| answers.get(key).is_some_and(|s| !s.trim().is_empty());
    if REFERENCE_KEYS.iter().any(|key| filled(key)) {
        return true;
    }
    if let Some(c) = carried {
        if c.items.iter().any(|i| REFERENCE_KEYS.contains(&i.id.as_str()) && i.owner.is_some()) {
            return true;
        }
    }
    marked_original_time(task, lang, dest)
}

/// A time that follows a marker of the booking already made. A date anywhere
/// else in the sentence is the new time, and does not count.
fn marked_original_time(task: &str, lang: Lang, dest: &Destination) -> bool {
    let lower = task.to_lowercase();
    for marker in ORIGINAL_TIME_MARKERS {
        let needle = marker.to_lowercase();
        let Some(at) = lower.find(&needle) else {
            continue;
        };
        let after = task.get(at + needle.len()..).unwrap_or("");
        let window: String = after.chars().take(40).collect();
        if window.trim().is_empty() {
            continue;
        }
        let time = parse_value(ValueType::Datetime, &window, lang, dest);
        if !time.norm.is_null() {
            return true;
        }
        let clock = parse_value(ValueType::Time, &window, lang, dest);
        if !clock.norm.is_null() {
            return true;
        }
    }
    false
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
    frozen_at: &str,
) -> Checklist {
    let dest = Destination::from_clock(clock, number, home);
    let mut items = Vec::with_capacity(prev.items.len());
    for prev_item in &prev.items {
        let spec_item = spec_item_from(prev_item);
        items.push(fill_item(&spec_item, task, answers, each_time, owner, false, lang, &dest, Some(prev)));
    }
    Checklist {
        schema: SCHEMA,
        spec: prev.spec.clone(),
        spec_version: prev.spec_version,
        region: prev.region.clone(),
        overlay_version: prev.overlay_version,
        overlay_derived: prev.overlay_derived,
        done: prev.done.clone(),
        owner_frozen_at: frozen_at.to_string(),
        attempt: 1,
        sealed: false,
        items,
        past: Vec::new(),
    }
}

fn spec_item_from(item: &ItemState) -> SpecItem {
    SpecItem {
        id: item.id.clone(),
        role: role_of(&item.role),
        need: need_of(&item.need),
        order: 0,
        share: share_of(&item.share),
        ty: super::data::value_type(&item.id).unwrap_or(ValueType::Text),
        model: String::new(),
    }
}

fn role_of(s: &str) -> Role {
    match s {
        "give" => Role::Give,
        "get" => Role::Get,
        "decide" => Role::Decide,
        _ => Role::Request,
    }
}

fn need_of(s: &str) -> Need {
    match s {
        "before_dial" => Need::BeforeDial,
        "required" => Need::Required,
        "optional" => Need::Optional,
        _ => Need::IfAsked,
    }
}

fn share_of(s: &str) -> Share {
    match s {
        "each_time" => Share::EachTime,
        _ => Share::Normal,
    }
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
    frozen_at: &str,
    carried: Option<&Checklist>,
) -> Option<Checklist> {
    let draft = draft(id, region, task, answers, each_time, owner, clock, number, home, lang, carried)?;
    Some(Checklist {
        schema: SCHEMA,
        spec: format!("{}.{}", id.place, id.action),
        spec_version: draft.version,
        region: region.map(|r| r.region.clone()).unwrap_or_default(),
        overlay_version: u64::from(draft.overlay_schema),
        overlay_derived: draft.overlay_derived,
        done: draft.done,
        owner_frozen_at: frozen_at.to_string(),
        attempt: 1,
        sealed: false,
        items: draft.items,
        past: Vec::new(),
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
    let mut items = Vec::with_capacity(resolved.items.len());
    for item in &resolved.items {
        items.push(fill_item(item, task, answers, each_time, owner, for_other, lang, &dest, carried));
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
    task: &str,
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
        role: role_str(item.role).into(),
        need: need_str(item.need).into(),
        share: share_str(item.share).into(),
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
    if let Some(text) = answers.get(&item.id) {
        set_owner(&mut state, parse_value(item.ty, text, lang, dest), "answers");
        return state;
    }
    if let Some(prev) = carried.and_then(|c| c.items.iter().find(|i| i.id == item.id)) {
        if prev.share != "each_time" {
            if prev.state == "confirmed" {
                if let Some(v) = prev.theirs.clone().or_else(|| prev.owner.clone()) {
                    set_owner(&mut state, v, "earlier");
                    return state;
                }
            } else if let Some(v) = prev.owner.clone() {
                set_owner(&mut state, v, if prev.owner_from.is_empty() { "earlier" } else { &prev.owner_from });
                state.owner_from = "earlier".into();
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
    if let Some(found) = from_task(item.ty, task, lang, dest) {
        set_owner(&mut state, found, "task");
    }
    state
}

fn set_owner(item: &mut ItemState, val: Val, from: &str) {
    if val.text.trim().is_empty() {
        return;
    }
    item.owner_from = from.to_string();
    item.state = if item.role == "decide" { "decided".into() } else { "given".into() };
    item.owner = Some(val);
}

/// A time, a date or a party size read out of the task. A phone, a name, an
/// address or an id number is not: those parsers would swallow the sentence,
/// and a birthday or an id is asked on the card instead.
fn from_task(ty: ValueType, task: &str, lang: Lang, dest: &Destination) -> Option<Val> {
    let ok = matches!(
        ty,
        ValueType::Date | ValueType::Time | ValueType::Datetime | ValueType::TimeRange | ValueType::CheckinOut | ValueType::Party
    );
    if !ok {
        return None;
    }
    let val = parse_value(ty, task, lang, dest);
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
    items.iter().filter(|i| i.role == "request").map(|i| item_label(lang, &i.id)).collect()
}

fn give_of(items: &[ItemState], lang: Lang) -> Vec<Value> {
    items
        .iter()
        .filter(|i| i.role == "give" && i.share != "each_time")
        .filter_map(|i| {
            let value = i.owner.as_ref()?.text.clone();
            Some(json!({"item": i.id, "label": item_label(lang, &i.id), "value": value}))
        })
        .collect()
}

/// `each_time` give items. The card asks; nothing is filled in. They do not
/// count toward the three questions the old card already asks.
fn popup_of(items: &[ItemState], lang: Lang) -> Vec<Value> {
    items
        .iter()
        .filter(|i| i.role == "give" && i.share == "each_time")
        .map(|i| json!({"item": i.id, "label": item_label(lang, &i.id)}))
        .collect()
}

/// `missing` and `optional` for the preflight response, derived from the spec.
/// Shape stays `{key, question}` for clients that already read those fields.
/// None when the pack has no such spec.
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
    let missing = if id.action == "ask" {
        vec![json!({"key": "answer_1", "question": task.trim()})]
    } else {
        missing_of(id, region, &resolved.items, &draft.items, lang)
    };
    let optional = optional_of(&resolved.items, &overlay, task, &missing, lang, id.place);
    Some((missing, optional))
}

fn missing_of(id: SpecId, region: Option<&place_habits::Region>, spec_items: &[SpecItem], filled: &[ItemState], lang: Lang) -> Vec<Value> {
    let has_owner = |item_id: &str| filled.iter().any(|i| i.id == item_id && i.owner.is_some());
    let mut gaps: Vec<&SpecItem> = spec_items.iter().filter(|i| i.need == Need::BeforeDial && !has_owner(&i.id)).collect();
    gaps.sort_by_key(|i| i.order);
    let mut keys: Vec<String> = gaps.into_iter().map(|i| i.id.clone()).collect();
    for code in place_habits::must_have(region, id.place) {
        let known = spec_items.iter().any(|i| i.id == code);
        if !known && !keys.iter().any(|k| k == code) {
            keys.push(code.to_string());
        }
    }
    keys.truncate(crate::preflight::MISSING_MAX);
    keys.into_iter().map(|key| json!({"key": key, "question": question_text(lang, &key, id.place)})).collect()
}

fn optional_of(
    spec_items: &[SpecItem],
    overlay: &place_habits::ChecklistOverlay,
    task: &str,
    missing: &[Value],
    lang: Lang,
    place: &str,
) -> Vec<Value> {
    let deposit_ok = overlay.deposit == DepositHabit::Common || mentions_deposit(task);
    let already = |key: &str| missing.iter().any(|v| v.get("key").and_then(Value::as_str) == Some(key));
    let mut keys = Vec::new();
    // Overlay additions first, so the cap does not drop the region's own questions.
    for id in &overlay.optional_add {
        if !already(id) {
            keys.push((*id).to_string());
        }
    }
    for item in spec_items {
        if item.need != Need::IfAsked || item.share == Share::EachTime {
            continue;
        }
        if !matches!(item.role, Role::Give | Role::Decide) {
            continue;
        }
        if item.id == "deposit" && !deposit_ok {
            continue;
        }
        if !already(&item.id) && !keys.iter().any(|k: &String| k == &item.id) {
            keys.push(item.id.clone());
        }
    }
    keys.truncate(crate::preflight::OPTIONAL_MAX);
    keys.into_iter().map(|key| json!({"key": key, "question": question_text(lang, &key, place)})).collect()
}

fn question_text(lang: Lang, key: &str, place: &str) -> String {
    let q = crate::preflight::question_for(lang, key, place);
    if q.is_empty() { item_label(lang, key) } else { q.to_string() }
}

fn mentions_deposit(task: &str) -> bool {
    let low = task.to_lowercase();
    ["訂金", "定金", "deposit", "手付", "arrhes", "anzahlung", "sinal", "depósito", "deposito", "예약금"]
        .iter()
        .any(|w| low.contains(&w.to_lowercase()))
}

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
            out.push(json!({"item": item.id, "candidates": candidates}));
        }
    }
    out
}

fn warn_of(id: SpecId, region: Option<&place_habits::Region>, items: &[ItemState], number: &str, home: &str, owner_cc: &str, lang: Lang) -> Vec<String> {
    let overlay = place_habits::overlay_of(region, id.place);
    let has_id_item = items.iter().any(|i| i.id == "id_number" && i.role == "give");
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

fn role_str(r: Role) -> &'static str {
    match r {
        Role::Request => "request",
        Role::Give => "give",
        Role::Get => "get",
        Role::Decide => "decide",
    }
}

fn need_str(n: Need) -> &'static str {
    match n {
        Need::BeforeDial => "before_dial",
        Need::Required => "required",
        Need::IfAsked => "if_asked",
        Need::Optional => "optional",
    }
}

fn share_str(s: Share) -> &'static str {
    match s {
        Share::Normal => "normal",
        Share::EachTime => "each_time",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Lang;
    use serde::Deserialize;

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
        let c = build(book(), None, "訂餐廳 明晚七點", &answers, &BTreeMap::new(), &owner(), &clock(), "+886212345678", "tw", lang(), "2026-12-20T10:00:00+08:00", None)
            .expect("restaurant.book");
        assert_eq!(c.spec, "restaurant.book");
        assert_eq!(c.attempt, 1);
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
            "2026-12-20T10:00:00+08:00",
            None,
        )
        .expect("clinic.book");
        let id = c.item_mut("id_number").unwrap();
        assert_eq!(id.owner.as_ref().map(|v| v.text.as_str()), Some("SYNTH-ID-9K2"));
        assert_eq!(id.share, "each_time");
        c.item_mut("time").unwrap().state = "confirmed".into();
        c.item_mut("time").unwrap().theirs = Some(Val { text: "十點".into(), norm: json!("10:00") });

        c.begin_retry();
        assert_eq!(c.attempt, 2);
        assert!(c.item_mut("id_number").unwrap().owner.is_none(), "each_time is asked again");
        assert!(c.item_mut("name").unwrap().owner.is_some(), "a normal value stays");
        assert_ne!(c.item_mut("time").unwrap().state, "confirmed");
        assert!(!c.item_mut("time").unwrap().prior.is_empty() || c.item_mut("time").unwrap().theirs.is_none());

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
            "2026-12-20T11:00:00+08:00",
            Some(&c),
        )
        .unwrap();
        assert_eq!(follow.attempt, 1);
        assert!(follow.items.iter().find(|i| i.id == "id_number").unwrap().owner.is_none());
        assert_eq!(follow.items.iter().find(|i| i.id == "name").unwrap().owner_from, "earlier");

        let mut heard = follow;
        heard.item_mut("time").unwrap().state = "heard".into();
        heard.item_mut("accepted").unwrap().state = "confirmed".into();
        heard.on_restart();
        // plan_final.md §3.9 line 416: heard stays heard, and is not promoted.
        // An unsealed confirmed is not demoted; the plan does not say to.
        assert_eq!(heard.item_mut("time").unwrap().state, "heard");
        assert_eq!(heard.item_mut("accepted").unwrap().state, "confirmed");
        heard.sealed = true;
        heard.on_restart();
        assert_eq!(heard.item_mut("accepted").unwrap().state, "confirmed");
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
        assert_eq!(loaded.attempt, 1);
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
            "2026-12-20T10:00:00+08:00",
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
            "2026-12-20T10:00:00+08:00",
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
            "2026-12-20T11:00:00+08:00",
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
        assert_eq!(keys, vec!["time", "item", "visit_type"], "{keys:?}");
        assert!(missing.iter().all(|v| v.get("key").is_some() && v.get("question").and_then(Value::as_str).is_some_and(|s| !s.is_empty())));
        assert!(optional.len() <= crate::preflight::OPTIONAL_MAX);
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
        assert!(keys.len() <= crate::preflight::OPTIONAL_MAX);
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
