// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The errand checklist's code table: item ids, actions, roles, and the 50
//! place/action pairs. One copy, used by the pack builder
//! ([crate::vpk::errands], with the `vpk` feature) and by the agent when it
//! reads the built-in tables. Region overlays are checked here too
//! ([check_overlay]); the packs checker calls it, this crate does not apply
//! an overlay.
//!
//! A kind file that is present must declare exactly the actions [spec_ids]
//! gives that place. Kind files not written yet are not an error: this tree
//! ships the eight action templates and `restaurant`, `clinic`, `beauty`,
//! `pet` and `activity`. Requiring a file for every spec is a later batch.
//! `id_number` may appear only on clinic book, reschedule and cancel, never
//! in an action template. Nine-language item labels are not checked here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Map, Value};

/// Format version this program reads. A newer `schema` is not used.
pub const SCHEMA: u32 = 1;

/// Row id of the items-table head (`schema`, `version`). Not an item id.
pub const ITEMS_HEAD: &str = ".";

/// Table names. Defined here so the agent can name them without the `vpk`
/// feature; [crate::vpk::errands] re-exports them.
pub const ITEMS_TABLE: &str = "errand_items";
/// One row per action template.
pub const ACTIONS_TABLE: &str = "errand_actions";
/// One row per place kind file.
pub const KINDS_TABLE: &str = "errand_kinds";

/// Every item id. `contact` is not one: a call to someone the owner knows has
/// no checklist spec. `question` is split into `answer_1`..`answer_3` when an
/// errand is created; it is not an item of a stored spec.
pub const ITEM_IDS: &[&str] = &[
    "time",
    "party",
    "guests",
    "item",
    "spec",
    "pickup",
    "checkin_out",
    "room_type",
    "duration",
    "pickup_place",
    "dropoff_place",
    "visit_type",
    "for_whom",
    "pet_detail",
    "name",
    "phone",
    "name_kana",
    "email",
    "allergy",
    "kids_detail",
    "seating_pref",
    "staff_pref",
    "customization",
    "vehicle_plate",
    "floor_elevator",
    "reference_no",
    "orig_time",
    "address",
    "birth_date",
    "insurance",
    "id_number",
    "accepted",
    "cancel_ok",
    "held",
    "booking_ref",
    "price",
    "hours",
    "stock",
    "fee_terms",
    "next_step",
    "channel",
    "answer_1",
    "answer_2",
    "answer_3",
    "backup",
    "budget",
    "substitute",
    "deposit",
    "extra_fee",
    "waitlist",
    "alt_offer",
    "question",
];

/// The eight actions, in template order.
pub const ACTIONS: [&str; 8] = ["book", "reschedule", "cancel", "ask", "order", "hold", "track", "report"];

/// Item role.
pub const ROLES: [&str; 4] = ["request", "give", "get", "decide"];

/// How necessary an item is.
pub const NEEDS: [&str; 4] = ["before_dial", "required", "if_asked", "optional"];

/// Whether a value the owner saved earlier may be said.
pub const SHARES: [&str; 2] = ["normal", "each_time"];

/// How a value is parsed and compared.
pub const VALUE_TYPES: [&str; 17] = [
    "date",
    "time",
    "datetime",
    "time_range",
    "checkin_out",
    "count",
    "party",
    "money",
    "phone",
    "name",
    "text",
    "choice",
    "bool",
    "ref",
    "address",
    "email",
    "place",
];

/// Place ids, the same list and order as `place_habits::TYPES`.
pub const PLACES: [&str; 17] = [
    "restaurant",
    "clinic",
    "beauty",
    "repair",
    "takeout",
    "shop_order",
    "change",
    "inquiry",
    "hotel",
    "activity",
    "home_service",
    "pet",
    "tracking",
    "customer_service",
    "transport",
    "property",
    "government_school",
];

/// `checklist.id_asked`.
pub const OVERLAY_ID_ASKED: [&str; 3] = ["never", "sometimes", "usually"];
/// `checklist.deposit`.
pub const OVERLAY_DEPOSIT: [&str; 3] = ["rare", "sometimes", "common"];
/// `checklist.name_form`.
pub const OVERLAY_NAME_FORM: [&str; 5] = ["as_set", "family_first", "kana", "two_surnames", "latin_and_native"];
/// `checklist.local_phone`.
pub const OVERLAY_LOCAL_PHONE: [&str; 3] = ["no", "preferred", "required"];
/// Item ids a region may add as optional pre-dial questions. Never required,
/// never part of the done rule.
pub const OVERLAY_OPTIONAL_ADD: &[&str] =
    &["name_kana", "email", "kids_detail", "seating_pref", "allergy", "staff_pref", "insurance", "birth_date"];

/// The longest `model` label, in characters.
const MODEL_MAX: usize = 60;
/// One source file may not be larger than this.
const MAX_FILE_BYTES: usize = 256 * 1024;
/// Only these items are `each_time` (a saved value is not carried in).
const EACH_TIME: &[&str] = &["address", "birth_date", "id_number"];

/// The 50 specs, in the order of the plan's place table. A place's actions
/// are exactly the ones a kind file for that place must declare.
const SPEC_TABLE: &[(&str, &[&str])] = &[
    ("restaurant", &["book", "reschedule", "cancel", "ask"]),
    ("clinic", &["book", "reschedule", "cancel", "ask"]),
    ("beauty", &["book", "reschedule", "cancel", "ask"]),
    ("pet", &["book", "reschedule", "cancel", "ask"]),
    ("hotel", &["book", "reschedule", "cancel", "ask"]),
    ("activity", &["book", "reschedule", "cancel", "ask"]),
    ("transport", &["book", "reschedule", "cancel", "ask"]),
    ("home_service", &["book", "reschedule", "cancel", "ask"]),
    ("repair", &["reschedule", "cancel", "ask", "report"]),
    ("property", &["ask", "report"]),
    ("takeout", &["ask", "order"]),
    ("shop_order", &["ask", "hold", "order"]),
    ("tracking", &["reschedule", "track"]),
    ("customer_service", &["ask"]),
    ("government_school", &["ask"]),
    ("change", &["reschedule", "cancel"]),
    ("inquiry", &["ask"]),
];

/// One item's definition in `items.json` (how to parse it, whether a saved
/// value may be said, the English name the script uses).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemDef {
    pub ty: String,
    pub share: String,
    pub model: String,
}

/// One item of a resolved spec: the template plus the place's additions,
/// after `replace`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedItem {
    pub id: String,
    pub role: String,
    pub need: String,
    pub order: u8,
}

/// When a spec counts as done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedDone {
    pub accept: Vec<Vec<String>>,
    pub heard: Vec<String>,
    pub or_heard: Vec<String>,
    pub calendar: bool,
}

/// SHA-256 of [content_digest] for the specs shipped with this version.
/// A change to `data/errands` must update `items.json`'s `version` and this.
pub const SPEC_DIGEST: &str = "6b43daeece53c026b0a2d936b33b4dee1567d0c89fca803e4cee6148371ddbf3";

/// The checked source tree: ready to be written as the three tables.
#[derive(Debug, Clone, PartialEq)]
pub struct SpecTree {
    pub schema: u32,
    pub version: u64,
    pub items: BTreeMap<String, ItemDef>,
    /// Action name → the action file, re-read as JSON.
    pub actions: BTreeMap<String, Value>,
    /// Place → the kind file.
    pub kinds: BTreeMap<String, Value>,
}

/// SHA-256 of the checked tree: items, actions and kinds, each in order
/// (maps are sorted by key). Spacing in the source files does not count.
/// A content change changes this even when `version` was left as it was.
pub fn content_digest(tree: &SpecTree) -> String {
    let mut buf = Vec::new();
    put(&mut buf, "items");
    put(&mut buf, &tree.schema.to_string());
    put(&mut buf, &tree.version.to_string());
    for (id, def) in &tree.items {
        put(&mut buf, id);
        put(&mut buf, &def.ty);
        put(&mut buf, &def.share);
        put(&mut buf, &def.model);
    }
    put(&mut buf, "actions");
    for (name, value) in &tree.actions {
        put(&mut buf, name);
        put(&mut buf, &serde_json::to_string(value).unwrap_or_default());
    }
    put(&mut buf, "kinds");
    for (place, value) in &tree.kinds {
        put(&mut buf, place);
        put(&mut buf, &serde_json::to_string(value).unwrap_or_default());
    }
    crate::sha256_hex(&buf)
}

fn put(buf: &mut Vec<u8>, part: &str) {
    buf.extend_from_slice(&(part.len() as u64).to_le_bytes());
    buf.extend_from_slice(part.as_bytes());
}

/// The 50 `(place, action)` pairs.
pub fn spec_ids() -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    for (place, actions) in SPEC_TABLE {
        for action in *actions {
            out.push((*place, *action));
        }
    }
    out
}

/// Whether `(place, action)` is one of the 50.
pub fn is_spec(place: &str, action: &str) -> bool {
    SPEC_TABLE.iter().any(|(p, actions)| *p == place && actions.contains(&action))
}

/// Actions [spec_ids] assigns to `place`, if it is a place.
pub fn actions_of(place: &str) -> Option<&'static [&'static str]> {
    SPEC_TABLE.iter().find(|(p, _)| *p == place).map(|(_, actions)| *actions)
}

/// Problems in a region's `checklist` object (not the whole place type).
/// Empty means the overlay is one this program can apply. Unknown keys and
/// unknown enum values are reported; the reader drops those, the checker
/// should not ship them.
pub fn check_overlay(v: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let Some(obj) = v.as_object() else {
        out.push(("checklist".into(), "not an object".into()));
        return out;
    };
    match obj.get("schema") {
        None => out.push(("schema".into(), "missing".into())),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(s) if s == u64::from(SCHEMA) => {}
            Some(s) => out.push(("schema".into(), format!("schema {s} is not {SCHEMA}"))),
            None => out.push(("schema".into(), "not an integer".into())),
        },
        Some(_) => out.push(("schema".into(), "not an integer".into())),
    }
    if let Some(v) = obj.get("id_asked") {
        one_of("id_asked", v, &OVERLAY_ID_ASKED, &mut out);
    }
    if let Some(v) = obj.get("deposit") {
        one_of("deposit", v, &OVERLAY_DEPOSIT, &mut out);
    }
    if let Some(v) = obj.get("name_form") {
        one_of("name_form", v, &OVERLAY_NAME_FORM, &mut out);
    }
    if let Some(v) = obj.get("local_phone") {
        one_of("local_phone", v, &OVERLAY_LOCAL_PHONE, &mut out);
    }
    if let Some(v) = obj.get("optional_add") {
        check_optional_add(v, &mut out);
    }
    for key in obj.keys() {
        if !matches!(key.as_str(), "schema" | "id_asked" | "deposit" | "name_form" | "local_phone" | "optional_add") {
            out.push((key.clone(), "unknown field".into()));
        }
    }
    out
}

fn one_of(field: &str, v: &Value, allowed: &[&str], out: &mut Vec<(String, String)>) {
    match v {
        Value::String(s) if allowed.contains(&s.as_str()) => {}
        Value::String(s) => out.push((field.into(), format!("unknown value {s}"))),
        _ => out.push((field.into(), "not a string".into())),
    }
}

fn check_optional_add(v: &Value, out: &mut Vec<(String, String)>) {
    let Some(items) = v.as_array() else {
        out.push(("optional_add".into(), "not a list".into()));
        return;
    };
    let mut seen = BTreeSet::new();
    for (i, item) in items.iter().enumerate() {
        let Some(s) = item.as_str() else {
            out.push(("optional_add".into(), format!("item {i} is not a string")));
            continue;
        };
        if !OVERLAY_OPTIONAL_ADD.contains(&s) {
            out.push(("optional_add".into(), format!("{s} is not allowed")));
        } else if !seen.insert(s) {
            out.push(("optional_add".into(), format!("{s} twice")));
        }
    }
}

/// Reads `dir` (`data/errands`: `items.json`, `actions/<action>.json`,
/// `kinds/<place>.json`), checks it, and returns the tree. A bad file is an
/// error, so the pack is not built.
pub fn load_dir(dir: &Path) -> Result<SpecTree, String> {
    let root = list_dir(dir, "errands")?;
    expect_names(&root, &["actions", "items.json", "kinds"], "errands")?;
    let items_v = read_json(&dir.join("items.json"), "items.json")?;
    let (schema, version, items) = check_items(&items_v)?;
    let actions = read_actions(&dir.join("actions"))?;
    let kinds = read_kinds(&dir.join("kinds"), &actions)?;
    Ok(SpecTree { schema, version, items, actions, kinds })
}

/// The template plus the place's `add` / `replace` / `accept_add` / `done`.
/// `kind_action` is the object under `kinds/<place>.json`'s `actions.<action>`
/// (`{}` when the place adds nothing). Fails when the merged spec breaks a
/// done-rule or `before_dial` rule.
pub fn merge_spec(action: &Value, kind_action: &Value) -> Result<(Vec<MergedItem>, MergedDone), String> {
    let action = obj(action, "action")?;
    let kind = obj(kind_action, "kind action")?;
    only_keys(kind, &["add", "accept_add", "replace", "done"], "kind action")?;
    if kind.contains_key("done") && kind.contains_key("accept_add") {
        return Err("kind action has both done and accept_add".into());
    }
    let mut items = parse_items(action.get("items").ok_or("action has no items")?, "action")?;
    let mut done = parse_done(action.get("done").ok_or("action has no done")?)?;
    if let Some(rep) = kind.get("replace") {
        apply_replace(&mut items, &mut done, rep)?;
    }
    if let Some(custom) = kind.get("done") {
        done = parse_done(custom)?;
        if let Some(rep) = kind.get("replace") {
            rewrite_done(&mut done, &replace_pairs(rep)?)?;
        }
    }
    if let Some(add) = kind.get("add") {
        let extra = parse_items(add, "add")?;
        for item in extra {
            if items.iter().any(|i| i.id == item.id) {
                return Err(format!("add {}: already in the spec", item.id));
            }
            items.push(item);
        }
    }
    if let Some(extra) = kind.get("accept_add") {
        done.accept.extend(parse_groups(extra, "accept_add")?);
    }
    check_merged(&items, &done)?;
    Ok((items, done))
}

fn read_actions(dir: &Path) -> Result<BTreeMap<String, Value>, String> {
    let names = list_dir(dir, "actions")?;
    let expect: Vec<String> = ACTIONS.iter().map(|a| format!("{a}.json")).collect();
    let expect_ref: Vec<&str> = expect.iter().map(String::as_str).collect();
    expect_names(&names, &expect_ref, "actions")?;
    let mut out = BTreeMap::new();
    for action in ACTIONS {
        let label = format!("actions/{action}.json");
        let v = read_json(&dir.join(format!("{action}.json")), &label)?;
        check_action_file(&v, action)?;
        out.insert(action.to_string(), v);
    }
    Ok(out)
}

fn read_kinds(dir: &Path, actions: &BTreeMap<String, Value>) -> Result<BTreeMap<String, Value>, String> {
    let names = list_dir(dir, "kinds")?;
    let mut out = BTreeMap::new();
    for name in names {
        if !name.ends_with(".json") {
            return Err(format!("kinds/{name}: not a json file"));
        }
        let place = name.trim_end_matches(".json");
        if actions_of(place).is_none() {
            return Err(format!("kinds/{name}: {place} is not a place"));
        }
        let label = format!("kinds/{name}");
        let v = read_json(&dir.join(&name), &label)?;
        check_kind_file(&v, place, actions)?;
        out.insert(place.to_string(), v);
    }
    Ok(out)
}

fn check_items(v: &Value) -> Result<(u32, u64, BTreeMap<String, ItemDef>), String> {
    let obj = obj(v, "items.json")?;
    only_keys(obj, &["schema", "version", "items"], "items.json")?;
    let schema = schema_of(obj, "items.json")?;
    let version = version_of(obj.get("version").ok_or("items.json: no version")?)?;
    let map = obj.get("items").and_then(Value::as_object).ok_or("items.json: items is not an object")?;
    if map.len() != ITEM_IDS.len() {
        return Err(format!("items.json: {} items, want {}", map.len(), ITEM_IDS.len()));
    }
    let mut items = BTreeMap::new();
    for id in ITEM_IDS {
        let def = map.get(*id).ok_or_else(|| format!("items.json: missing {id}"))?;
        items.insert((*id).to_string(), check_item_def(id, def)?);
    }
    Ok((schema, version, items))
}

fn check_item_def(id: &str, v: &Value) -> Result<ItemDef, String> {
    let obj = obj(v, id)?;
    only_keys(obj, &["type", "share", "model"], id)?;
    let ty = req_str(obj, "type", id)?;
    if !VALUE_TYPES.contains(&ty) {
        return Err(format!("{id}: unknown type {ty}"));
    }
    let share = req_str(obj, "share", id)?;
    if !SHARES.contains(&share) {
        return Err(format!("{id}: unknown share {share}"));
    }
    let want_each = EACH_TIME.contains(&id);
    if want_each != (share == "each_time") {
        return Err(format!("{id}: share must be {}", if want_each { "each_time" } else { "normal" }));
    }
    let model = req_str(obj, "model", id)?;
    let n = model.chars().count();
    if n == 0 || n > MODEL_MAX {
        return Err(format!("{id}: model must be 1..={MODEL_MAX} characters"));
    }
    if !model.chars().all(|c| c.is_ascii() && !c.is_ascii_control()) {
        return Err(format!("{id}: model must be English (ASCII)"));
    }
    Ok(ItemDef { ty: ty.to_string(), share: share.to_string(), model: model.to_string() })
}

fn check_action_file(v: &Value, action: &str) -> Result<(), String> {
    let obj = obj(v, action)?;
    only_keys(obj, &["schema", "action", "items", "done"], action)?;
    schema_of(obj, action)?;
    if req_str(obj, "action", action)? != action {
        return Err(format!("{action}: action field does not match the file"));
    }
    // Action templates are shared. A document number is never one of them.
    reject_id_number(v, action, false)?;
    merge_spec(v, &Value::Object(Map::new())).map(|_| ()).map_err(|e| format!("{action}: {e}"))
}

/// `id_number` is the document number the owner gave for this one errand.
/// Only clinic book, reschedule and cancel may attach it.
fn id_number_allowed(place: &str, action: &str) -> bool {
    place == "clinic" && matches!(action, "book" | "reschedule" | "cancel")
}

fn contains_id_number(v: &Value) -> bool {
    match v {
        Value::String(s) => s == "id_number",
        Value::Array(items) => items.iter().any(contains_id_number),
        Value::Object(map) => map.values().any(contains_id_number),
        _ => false,
    }
}

fn reject_id_number(v: &Value, label: &str, allowed: bool) -> Result<(), String> {
    if !allowed && contains_id_number(v) {
        return Err(format!("{label}: id_number is only allowed on clinic book, reschedule and cancel"));
    }
    Ok(())
}

fn check_kind_file(v: &Value, place: &str, actions: &BTreeMap<String, Value>) -> Result<(), String> {
    let obj = obj(v, place)?;
    only_keys(obj, &["schema", "place", "actions"], place)?;
    schema_of(obj, place)?;
    if req_str(obj, "place", place)? != place {
        return Err(format!("{place}: place field does not match the file"));
    }
    let declared = obj.get("actions").and_then(Value::as_object).ok_or_else(|| format!("{place}: actions is not an object"))?;
    let want = actions_of(place).ok_or_else(|| format!("{place}: not a place"))?;
    if declared.len() != want.len() || want.iter().any(|a| !declared.contains_key(*a)) {
        return Err(format!("{place}: actions must be exactly {}", want.join(", ")));
    }
    for action in want {
        let kind_action = &declared[*action];
        reject_id_number(kind_action, &format!("{place}.{action}"), id_number_allowed(place, action))?;
        let template = actions.get(*action).ok_or_else(|| format!("{place}.{action}: no action template"))?;
        merge_spec(template, kind_action).map_err(|e| format!("{place}.{action}: {e}"))?;
    }
    Ok(())
}

fn parse_items(v: &Value, what: &str) -> Result<Vec<MergedItem>, String> {
    let arr = v.as_array().ok_or_else(|| format!("{what}: items is not a list"))?;
    if arr.is_empty() {
        return Err(format!("{what}: no items"));
    }
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = BTreeSet::new();
    for (i, item) in arr.iter().enumerate() {
        let obj = obj(item, what)?;
        only_keys(obj, &["id", "role", "need", "order"], &format!("{what} item {i}"))?;
        let id = req_str(obj, "id", what)?.to_string();
        if !ITEM_IDS.contains(&id.as_str()) {
            return Err(format!("{what}: unknown item {id}"));
        }
        if !seen.insert(id.clone()) {
            return Err(format!("{what}: {id} twice"));
        }
        let role = req_str(obj, "role", &id)?;
        if !ROLES.contains(&role) {
            return Err(format!("{id}: unknown role {role}"));
        }
        let need = req_str(obj, "need", &id)?;
        if !NEEDS.contains(&need) {
            return Err(format!("{id}: unknown need {need}"));
        }
        if need == "required" && role != "get" {
            return Err(format!("{id}: required is only for get"));
        }
        if need == "before_dial" && role != "request" && role != "give" {
            return Err(format!("{id}: before_dial is only for request or give"));
        }
        let order = match obj.get("order") {
            None if need == "before_dial" => return Err(format!("{id}: before_dial needs an order")),
            None => 0,
            Some(_) if need != "before_dial" => return Err(format!("{id}: order is only for before_dial")),
            Some(v) => order_of(v, &id)?,
        };
        out.push(MergedItem { id, role: role.to_string(), need: need.to_string(), order });
    }
    Ok(out)
}

fn parse_done(v: &Value) -> Result<MergedDone, String> {
    let obj = obj(v, "done")?;
    only_keys(obj, &["accept", "heard", "or_heard", "calendar"], "done")?;
    let accept = parse_groups(obj.get("accept").ok_or("done: no accept")?, "done.accept")?;
    let heard = parse_id_list(obj.get("heard").ok_or("done: no heard")?, "done.heard")?;
    let or_heard = match obj.get("or_heard") {
        None => Vec::new(),
        Some(v) => parse_id_list(v, "done.or_heard")?,
    };
    let calendar = obj.get("calendar").and_then(Value::as_bool).ok_or("done: calendar is not a bool")?;
    Ok(MergedDone { accept, heard, or_heard, calendar })
}

fn parse_groups(v: &Value, what: &str) -> Result<Vec<Vec<String>>, String> {
    let arr = v.as_array().ok_or_else(|| format!("{what}: not a list"))?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, group) in arr.iter().enumerate() {
        let ids = parse_id_list(group, &format!("{what}[{i}]"))?;
        if ids.is_empty() {
            return Err(format!("{what}[{i}]: empty group"));
        }
        out.push(ids);
    }
    Ok(out)
}

fn parse_id_list(v: &Value, what: &str) -> Result<Vec<String>, String> {
    let arr = v.as_array().ok_or_else(|| format!("{what}: not a list"))?;
    let mut out = Vec::with_capacity(arr.len());
    let mut seen = BTreeSet::new();
    for (i, item) in arr.iter().enumerate() {
        let Some(s) = item.as_str() else {
            return Err(format!("{what}[{i}]: not a string"));
        };
        if s.is_empty() || !ITEM_IDS.contains(&s) {
            return Err(format!("{what}: unknown item {s}"));
        }
        if !seen.insert(s) {
            return Err(format!("{what}: {s} twice"));
        }
        out.push(s.to_string());
    }
    Ok(out)
}

fn apply_replace(items: &mut [MergedItem], done: &mut MergedDone, v: &Value) -> Result<(), String> {
    let pairs = replace_pairs(v)?;
    for (old, new) in &pairs {
        if !items.iter().any(|i| i.id == *old) {
            return Err(format!("replace: {old} is not in the template"));
        }
        if items.iter().any(|i| i.id == *new) {
            return Err(format!("replace: {new} is already in the spec"));
        }
        for item in items.iter_mut() {
            if item.id == *old {
                item.id = new.clone();
            }
        }
    }
    rewrite_done(done, &pairs)
}

fn replace_pairs(v: &Value) -> Result<Vec<(String, String)>, String> {
    let obj = obj(v, "replace")?;
    let mut pairs = Vec::new();
    for (old, new) in obj {
        if !ITEM_IDS.contains(&old.as_str()) {
            return Err(format!("replace: unknown item {old}"));
        }
        let Some(new) = new.as_str() else {
            return Err(format!("replace {old}: value is not a string"));
        };
        if !ITEM_IDS.contains(&new) {
            return Err(format!("replace {old}: unknown item {new}"));
        }
        if old == new {
            return Err(format!("replace: {old} replaced with itself"));
        }
        pairs.push((old.clone(), new.to_string()));
    }
    Ok(pairs)
}

fn rewrite_done(done: &mut MergedDone, pairs: &[(String, String)]) -> Result<(), String> {
    let swap = |id: &mut String| {
        if let Some((_, new)) = pairs.iter().find(|(old, _)| old == id) {
            *id = new.clone();
        }
    };
    for group in &mut done.accept {
        for id in group {
            swap(id);
        }
    }
    for id in &mut done.heard {
        swap(id);
    }
    for id in &mut done.or_heard {
        swap(id);
    }
    Ok(())
}

/// `before_dial` orders are unique, except items that are alternatives in one
/// `done.accept` group (a group of two or more): those may share one order.
/// That is how "reference number or original time, one question" is written.
fn check_merged(items: &[MergedItem], done: &MergedDone) -> Result<(), String> {
    let by_id = |id: &str| items.iter().find(|i| i.id == id);
    for group in &done.accept {
        for id in group {
            let Some(item) = by_id(id) else {
                return Err(format!("done.accept: {id} is not in the spec"));
            };
            if item.role != "request" && item.role != "give" {
                return Err(format!("done.accept: {id} is {}, not request or give", item.role));
            }
        }
    }
    for (list, name) in [(&done.heard, "done.heard"), (&done.or_heard, "done.or_heard")] {
        for id in list {
            let Some(item) = by_id(id) else {
                return Err(format!("{name}: {id} is not in the spec"));
            };
            if item.role != "get" {
                return Err(format!("{name}: {id} is {}, not get", item.role));
            }
        }
    }
    let before: Vec<&MergedItem> = items.iter().filter(|i| i.need == "before_dial").collect();
    let requests = before.iter().filter(|i| i.role == "request").count();
    if requests > 3 {
        return Err(format!("before_dial has {requests} request items; at most 3"));
    }
    let mut by_order: BTreeMap<u8, Vec<&str>> = BTreeMap::new();
    for item in &before {
        if item.order == 0 {
            return Err(format!("{}: before_dial order must be at least 1", item.id));
        }
        by_order.entry(item.order).or_default().push(item.id.as_str());
    }
    for (order, ids) in by_order {
        if ids.len() == 1 {
            continue;
        }
        let shared = done.accept.iter().any(|g| g.len() >= 2 && ids.iter().all(|id| g.iter().any(|x| x == id)));
        if !shared {
            return Err(format!("before_dial order {order} is used by {} and they are not one alternative", ids.join(", ")));
        }
    }
    Ok(())
}

fn schema_of(obj: &Map<String, Value>, what: &str) -> Result<u32, String> {
    match obj.get("schema").and_then(Value::as_u64) {
        Some(s) if s == u64::from(SCHEMA) => Ok(SCHEMA),
        Some(s) => Err(format!("{what}: schema {s} is not {SCHEMA}")),
        None => Err(format!("{what}: schema is not {SCHEMA}")),
    }
}

fn version_of(v: &Value) -> Result<u64, String> {
    let n = v.as_u64().ok_or("version is not an integer")?;
    let s = n.to_string();
    if s.len() != 10 {
        return Err(format!("version {n} is not YYYYMMDDNN"));
    }
    let month: u32 = s[4..6].parse().unwrap_or(0);
    let day: u32 = s[6..8].parse().unwrap_or(0);
    let nn: u32 = s[8..10].parse().unwrap_or(0);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || nn == 0 {
        return Err(format!("version {n} is not YYYYMMDDNN"));
    }
    Ok(n)
}

fn order_of(v: &Value, id: &str) -> Result<u8, String> {
    let n = v.as_u64().ok_or_else(|| format!("{id}: order is not an integer"))?;
    u8::try_from(n).ok().filter(|n| *n >= 1).ok_or_else(|| format!("{id}: order {n} is out of range"))
}

fn obj<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| format!("{what}: not an object"))
}

fn only_keys(obj: &Map<String, Value>, allow: &[&str], what: &str) -> Result<(), String> {
    for key in obj.keys() {
        if !allow.contains(&key.as_str()) {
            return Err(format!("{what}: unknown field {key}"));
        }
    }
    Ok(())
}

fn req_str<'a>(obj: &'a Map<String, Value>, key: &str, what: &str) -> Result<&'a str, String> {
    obj.get(key).and_then(Value::as_str).ok_or_else(|| format!("{what}: {key} is not a string"))
}

fn list_dir(dir: &Path, label: &str) -> Result<Vec<String>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{label}: {e}"))?;
    let mut names = Vec::new();
    for ent in rd {
        let ent = ent.map_err(|e| format!("{label}: {e}"))?;
        let name = ent.file_name();
        let Some(name) = name.to_str() else {
            return Err(format!("{label}: a file name is not UTF-8"));
        };
        if name.starts_with('.') || name.contains('/') || name.contains('\\') {
            return Err(format!("{label}: unexpected entry {name}"));
        }
        names.push(name.to_string());
    }
    names.sort();
    Ok(names)
}

fn expect_names(got: &[String], want: &[&str], label: &str) -> Result<(), String> {
    let mut expect: Vec<&str> = want.to_vec();
    expect.sort_unstable();
    let got_ref: Vec<&str> = got.iter().map(String::as_str).collect();
    if got_ref.as_slice() != expect.as_slice() {
        return Err(format!("{label}: entries {got:?}, want {expect:?}"));
    }
    Ok(())
}

fn read_json(path: &Path, label: &str) -> Result<Value, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{label}: {e}"))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(format!("{label}: larger than {MAX_FILE_BYTES} bytes"));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(format!("{label}: UTF-8 BOM"));
    }
    if bytes.contains(&b'\r') {
        return Err(format!("{label}: CR; source files are LF"));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| format!("{label}: not UTF-8"))?;
    serde_json::from_str(text).map_err(|e| format!("{label}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tree() -> SpecTree {
        load_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/errands")).expect("errands tree")
    }

    #[test]
    fn spec_ids_are_the_50_and_only_those() {
        let ids = spec_ids();
        assert_eq!(ids.len(), 50);
        let set: BTreeSet<_> = ids.iter().copied().collect();
        assert_eq!(set.len(), 50);
        assert!(is_spec("restaurant", "book"));
        assert!(is_spec("repair", "report"));
        assert!(is_spec("tracking", "reschedule"));
        assert!(is_spec("inquiry", "ask"));
        assert!(is_spec("shop_order", "ask"));
        assert!(is_spec("shop_order", "hold"));
        assert!(is_spec("shop_order", "order"));
        assert!(!is_spec("repair", "book"));
        assert!(!is_spec("contact", "ask"));
        assert!(!is_spec("restaurant", "order"));
        assert!(!is_spec("shop_order", "book"));
        let places: BTreeSet<&str> = SPEC_TABLE.iter().map(|(p, _)| *p).collect();
        assert_eq!(places, PLACES.iter().copied().collect());
        for id in ITEM_IDS {
            assert!(id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'), "{id}");
        }
        assert_eq!(ITEM_IDS.iter().collect::<BTreeSet<_>>().len(), ITEM_IDS.len());
        for id in OVERLAY_OPTIONAL_ADD {
            assert!(ITEM_IDS.contains(id), "{id}");
        }
    }

    #[test]
    fn overlay_accepts_the_sample_and_rejects_unknowns() {
        let ok = json!({
            "schema": 1,
            "id_asked": "never",
            "deposit": "sometimes",
            "name_form": "kana",
            "local_phone": "preferred",
            "optional_add": ["name_kana"]
        });
        assert!(check_overlay(&ok).is_empty());
        assert!(check_overlay(&json!({"schema": 1})).is_empty());
        let bad = check_overlay(&json!({"schema": 2, "id_asked": "always", "optional_add": ["time"], "note": "x"}));
        assert!(bad.iter().any(|(f, _)| f == "schema"));
        assert!(bad.iter().any(|(f, _)| f == "id_asked"));
        assert!(bad.iter().any(|(f, _)| f == "optional_add"));
        assert!(bad.iter().any(|(f, _)| f == "note"));
        assert!(!check_overlay(&json!("no")).is_empty());
    }

    #[test]
    fn the_shipped_tree_checks_and_restaurant_book_merges() {
        let tree = tree();
        assert_eq!(tree.schema, SCHEMA);
        assert_eq!(tree.version, 2026122002);
        assert_eq!(tree.actions.len(), 8);
        for place in ["restaurant", "clinic", "beauty", "pet", "activity"] {
            assert!(tree.kinds.contains_key(place), "{place}");
        }
        assert_eq!(tree.items["for_whom"].ty, "text");
        assert_eq!(tree.items["id_number"].ty, "ref");
        assert_eq!(tree.items["id_number"].share, "each_time");
        let kind = tree.kinds["restaurant"]["actions"].as_object().unwrap();
        let (items, done) = merge_spec(&tree.actions["book"], &kind["book"]).unwrap();
        assert!(items.iter().any(|i| i.id == "party" && i.role == "request" && i.need == "before_dial" && i.order == 2));
        assert!(items.iter().any(|i| i.id == "customization" && i.need == "if_asked"));
        assert!(done.accept.iter().any(|g| g == &vec!["party".to_string()]));
        assert!(done.calendar);
        let (items, _) = merge_spec(&tree.actions["reschedule"], &kind["reschedule"]).unwrap();
        let party = items.iter().find(|i| i.id == "party").unwrap();
        assert_eq!(party.role, "give");
        assert_eq!(party.need, "if_asked");
        let shop = tree.kinds["shop_order"]["actions"].as_object().unwrap();
        assert!(shop["ask"].as_object().unwrap().is_empty());
        assert!(shop["hold"].as_object().unwrap().is_empty());
        let (items, done) = merge_spec(&tree.actions["order"], &shop["order"]).unwrap();
        let mut before: Vec<_> = items.iter().filter(|i| i.need == "before_dial").collect();
        before.sort_by_key(|i| i.order);
        assert_eq!(before.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["spec", "pickup", "name", "phone"]);
        assert!(items.iter().any(|i| i.id == "budget" && i.role == "give" && i.need == "if_asked"));
        assert!(items.iter().any(|i| i.id == "substitute" && i.need == "if_asked"));
        assert!(items.iter().any(|i| i.id == "stock" && i.role == "get" && i.need == "required"));
        assert!(items.iter().any(|i| i.id == "price" && i.role == "get"));
        assert!(items.iter().any(|i| i.id == "booking_ref" && i.role == "get"));
        assert!(items.iter().any(|i| i.id == "held" && i.role == "get"));
        assert!(items.iter().any(|i| i.id == "accepted" && i.need == "required"));
        assert!(done.accept.iter().any(|g| g == &vec!["spec".to_string()]));
        assert!(done.calendar);
    }

    #[test]
    fn the_spec_files_match_their_digest() {
        let digest = content_digest(&tree());
        assert_eq!(digest, SPEC_DIGEST, "errand specs changed: set items.json version and SPEC_DIGEST to {digest}");
    }

    #[test]
    fn alternatives_may_share_an_order_and_a_clash_may_not() {
        let tree = tree();
        let (items, done) = merge_spec(&tree.actions["reschedule"], &json!({})).unwrap();
        let shared: Vec<_> = items.iter().filter(|i| i.order == 1).map(|i| i.id.as_str()).collect();
        assert_eq!(shared, ["reference_no", "orig_time"]);
        assert_eq!(done.accept[0].len(), 2);
        let mut clash = tree.actions["book"].clone();
        clash["items"].as_array_mut().unwrap().push(json!({"id": "party", "role": "request", "need": "before_dial", "order": 1}));
        let err = merge_spec(&clash, &json!({})).unwrap_err();
        assert!(err.contains("order 1"), "{err}");
    }

    #[test]
    fn a_required_give_and_an_unknown_field_fail() {
        let mut action = tree().actions["book"].clone();
        action["items"][0]["role"] = json!("give");
        action["items"][0]["need"] = json!("required");
        assert!(merge_spec(&action, &json!({})).unwrap_err().contains("required"));
        action = tree().actions["cancel"].clone();
        action["items"][0]["extra"] = json!(1);
        assert!(merge_spec(&action, &json!({})).unwrap_err().contains("unknown field"));
    }

    /// `id_number` on an action template, on another place, or on clinic.ask
    /// fails the same check the pack build runs (`load_dir`).
    #[test]
    fn id_number_in_the_wrong_place_fails_the_build() {
        let root = std::env::temp_dir().join(format!("errand-id-number-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let fail = |name: &str, edit: fn(&Path)| {
            let dir = root.join(name);
            copy_errands(&dir);
            edit(&dir);
            let err = load_dir(&dir).unwrap_err();
            assert!(err.contains("id_number"), "{name}: {err}");
        };
        fail("action", |dir| {
            let path = dir.join("actions/book.json");
            let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            v["items"].as_array_mut().unwrap().push(json!({"id": "id_number", "role": "give", "need": "if_asked"}));
            std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        });
        fail("other-kind", |dir| {
            let path = dir.join("kinds/beauty.json");
            let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            v["actions"]["book"]["add"].as_array_mut().unwrap().push(json!({"id": "id_number", "role": "give", "need": "if_asked"}));
            std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        });
        fail("clinic-ask", |dir| {
            let path = dir.join("kinds/clinic.json");
            let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            v["actions"]["ask"] = json!({"add": [{"id": "id_number", "role": "give", "need": "if_asked"}]});
            std::fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
        });
        let shipped = tree();
        let clinic = shipped.kinds["clinic"]["actions"].as_object().unwrap();
        for action in ["book", "reschedule", "cancel"] {
            let (items, _) = merge_spec(&shipped.actions[action], &clinic[action]).unwrap();
            let id = items.iter().find(|i| i.id == "id_number").unwrap();
            assert_eq!((id.role.as_str(), id.need.as_str(), id.order), ("give", "if_asked", 0));
        }
        assert!(!contains_id_number(&clinic["ask"]));
        for action in ACTIONS {
            assert!(!contains_id_number(&shipped.actions[action]), "{action}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    fn copy_errands(dest: &Path) {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/errands");
        std::fs::create_dir_all(dest.join("actions")).unwrap();
        std::fs::create_dir_all(dest.join("kinds")).unwrap();
        std::fs::copy(src.join("items.json"), dest.join("items.json")).unwrap();
        for sub in ["actions", "kinds"] {
            for ent in std::fs::read_dir(src.join(sub)).unwrap() {
                let ent = ent.unwrap();
                std::fs::copy(ent.path(), dest.join(sub).join(ent.file_name())).unwrap();
            }
        }
    }

    /// Hotel, transport, home_service and repair: every action the plan gives
    /// that place merges, including the replacements and the report accept rule.
    #[test]
    fn batch_b_kinds_merge_every_action() {
        let tree = tree();
        for place in ["hotel", "transport", "home_service", "repair"] {
            let want = actions_of(place).unwrap();
            let kind = &tree.kinds[place];
            let actions = kind["actions"].as_object().unwrap();
            assert_eq!(actions.len(), want.len(), "{place}");
            for action in want {
                assert!(actions.contains_key(*action), "{place} missing {action}");
                let merged = merge_spec(&tree.actions[*action], &actions[*action]);
                assert!(merged.is_ok(), "{place}.{action}: {merged:?}");
            }
        }

        let hotel = tree.kinds["hotel"]["actions"].as_object().unwrap();
        let (items, done) = merge_spec(&tree.actions["book"], &hotel["book"]).unwrap();
        assert!(items.iter().all(|i| i.id != "time"));
        let checkin = items.iter().find(|i| i.id == "checkin_out").unwrap();
        assert_eq!((checkin.role.as_str(), checkin.need.as_str(), checkin.order), ("request", "before_dial", 1));
        let guests = items.iter().find(|i| i.id == "guests").unwrap();
        assert_eq!((guests.role.as_str(), guests.need.as_str(), guests.order), ("request", "before_dial", 2));
        let room = items.iter().find(|i| i.id == "room_type").unwrap();
        assert_eq!((room.role.as_str(), room.need.as_str()), ("give", "if_asked"));
        assert_eq!(items.iter().find(|i| i.id == "name").unwrap().order, 3);
        assert_eq!(items.iter().find(|i| i.id == "phone").unwrap().order, 4);
        assert_eq!(items.iter().find(|i| i.id == "email").unwrap().need, "if_asked");
        assert!(done.accept.iter().any(|g| g == &["checkin_out".to_string()]));
        assert!(done.accept.iter().any(|g| g == &["guests".to_string()]));
        let (items, done) = merge_spec(&tree.actions["reschedule"], &hotel["reschedule"]).unwrap();
        assert!(items.iter().all(|i| i.id != "time"));
        assert_eq!(items.iter().find(|i| i.id == "checkin_out").unwrap().order, 2);
        assert!(done.accept.iter().any(|g| g.iter().any(|id| id == "checkin_out")));

        let transport = tree.kinds["transport"]["actions"].as_object().unwrap();
        let (items, done) = merge_spec(&tree.actions["book"], &transport["book"]).unwrap();
        let pickup = items.iter().find(|i| i.id == "pickup_place").unwrap();
        assert_eq!((pickup.role.as_str(), pickup.need.as_str(), pickup.order), ("request", "before_dial", 2));
        let dropoff = items.iter().find(|i| i.id == "dropoff_place").unwrap();
        assert_eq!((dropoff.role.as_str(), dropoff.need.as_str(), dropoff.order), ("request", "before_dial", 3));
        assert_eq!(items.iter().find(|i| i.id == "party").unwrap().need, "if_asked");
        assert_eq!(items.iter().find(|i| i.id == "phone").unwrap().order, 4);
        assert!(done.accept.iter().any(|g| g == &["pickup_place".to_string()]));
        let (items, _) = merge_spec(&tree.actions["reschedule"], &transport["reschedule"]).unwrap();
        let pickup = items.iter().find(|i| i.id == "pickup_place").unwrap();
        assert_eq!((pickup.role.as_str(), pickup.need.as_str()), ("give", "if_asked"));

        let home = tree.kinds["home_service"]["actions"].as_object().unwrap();
        let (items, done) = merge_spec(&tree.actions["book"], &home["book"]).unwrap();
        assert_eq!(items.iter().find(|i| i.id == "item").unwrap().order, 2);
        let address = items.iter().find(|i| i.id == "address").unwrap();
        assert_eq!((address.role.as_str(), address.need.as_str(), address.order), ("give", "before_dial", 3));
        assert_eq!(items.iter().find(|i| i.id == "floor_elevator").unwrap().need, "if_asked");
        assert!(done.accept.iter().any(|g| g == &["item".to_string()]));
        let (items, _) = merge_spec(&tree.actions["reschedule"], &home["reschedule"]).unwrap();
        assert_eq!(items.iter().find(|i| i.id == "address").unwrap().need, "if_asked");

        let repair = tree.kinds["repair"]["actions"].as_object().unwrap();
        assert!(!repair.contains_key("book"));
        let (items, done) = merge_spec(&tree.actions["report"], &repair["report"]).unwrap();
        let plate = items.iter().find(|i| i.id == "vehicle_plate").unwrap();
        assert_eq!((plate.role.as_str(), plate.need.as_str()), ("give", "if_asked"));
        assert!(done.accept.iter().any(|g| g == &["item".to_string()]));
        assert!(done.accept.iter().any(|g| g == &["time".to_string()]));
        assert_eq!(done.or_heard, ["next_step".to_string()]);
        assert!(done.calendar);
    }
}
