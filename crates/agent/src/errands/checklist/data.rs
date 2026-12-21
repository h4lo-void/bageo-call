// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Reads the errand checklist tables out of the built-in pack and answers
//! whether a spec is switched on. A table that does not read, or a spec the
//! pack does not have, is [None]: the caller keeps the old path.
//!
//! Nine-language item labels (`ek_item_*`, `ek_owner_q_*`) are not read here.
//! That check waits for the language files.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{LazyLock, Mutex};

use cretula::frozen::pack::ValueRef;
use serde_json::Value;

use bageo_packs::errand_spec::{self, MergedDone, MergedItem, ACTIONS_TABLE, ITEMS_HEAD, ITEMS_TABLE, KINDS_TABLE, SCHEMA};

/// A place and an action. Only a pair from [errand_spec::spec_ids] can resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpecId {
    pub place: &'static str,
    pub action: &'static str,
}

/// One item of a resolved spec.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecItem {
    pub id: String,
    pub role: Role,
    pub need: Need,
    pub order: u8,
    pub share: Share,
    pub ty: ValueType,
    pub model: String,
}

/// When the spec counts as done.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct DoneRule {
    pub accept: Vec<Vec<String>>,
    pub heard: Vec<String>,
    pub or_heard: Vec<String>,
    pub calendar: bool,
}

/// A spec merged from the action template and the place's additions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolved {
    pub spec: SpecId,
    pub version: u64,
    pub items: Vec<SpecItem>,
    pub done: DoneRule,
}

/// Who the item is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Request,
    Give,
    Get,
    Decide,
}

/// How necessary the item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    BeforeDial,
    Required,
    IfAsked,
    Optional,
}

/// Whether a value saved earlier may be said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Share {
    Normal,
    EachTime,
}

/// How a value is parsed. Not used until the parser ticket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueType {
    Date,
    Time,
    Datetime,
    TimeRange,
    CheckinOut,
    Count,
    Party,
    Money,
    Phone,
    Name,
    Text,
    Choice,
    Bool,
    Ref,
    Address,
    Email,
    Place,
}

/// Specs switched on when the hidden setting is empty. Empty until the last
/// batch turns the checklist on, so a merge does not change any errand.
pub const DEFAULT_SPECS: &[&str] = &[];

struct ItemBits {
    ty: String,
    share: String,
    model: String,
}

struct Tables {
    version: u64,
    items: BTreeMap<String, ItemBits>,
    actions: BTreeMap<String, Value>,
    kinds: BTreeMap<String, Value>,
    /// `place.action` whose row was present but did not read. Warned once.
    broken: BTreeSet<String>,
}

static TABLES: LazyLock<Option<Tables>> = LazyLock::new(load_tables);

/// The resolved spec, or [None] when it is not in the pack or the pack does
/// not read.
pub fn spec(id: SpecId) -> Option<Resolved> {
    if !errand_spec::is_spec(id.place, id.action) {
        return None;
    }
    let code = format!("{}.{}", id.place, id.action);
    let tables = TABLES.as_ref()?;
    if tables.broken.contains(&code) {
        return None;
    }
    let Some(action) = tables.actions.get(id.action) else {
        // A missing template is a broken table, not a kind file that was never shipped.
        warn_once(&code);
        return None;
    };
    // No kind file: that place is not shipped yet. Not a broken spec.
    let Some(kind) = tables.kinds.get(id.place) else {
        return None;
    };
    let Some(kind_action) = kind.get("actions").and_then(|a| a.get(id.action)) else {
        warn_once(&code);
        return None;
    };
    let (items, done) = match errand_spec::merge_spec(action, kind_action) {
        Ok(v) => v,
        Err(_) => {
            warn_once(&code);
            return None;
        }
    };
    let Some(items) = map_items(&items, tables) else {
        warn_once(&code);
        return None;
    };
    Some(Resolved { spec: id, version: tables.version, items, done: map_done(done) })
}

/// How an item id is parsed, from the items table. None when the pack has no such id.
pub fn value_type(id: &str) -> Option<ValueType> {
    let tables = TABLES.as_ref()?;
    ValueType::parse(&tables.items.get(id)?.ty)
}

/// Item ids whose saved value may be said only for the errand it was given on.
pub fn each_time_ids() -> Vec<String> {
    let Some(tables) = TABLES.as_ref() else {
        return Vec::new();
    };
    tables.items.iter().filter(|(_, bits)| bits.share == "each_time").map(|(id, _)| id.clone()).collect()
}

/// Whether `id` is switched on. An empty setting uses [DEFAULT_SPECS]. `off`
/// switches every spec off. Otherwise the setting is a comma-separated list
/// of `place.action` codes; a code that is not a spec is ignored.
pub fn enabled(id: SpecId, setting: &str) -> bool {
    let setting = setting.trim();
    let code = format!("{}.{}", id.place, id.action);
    if setting.is_empty() {
        return DEFAULT_SPECS.iter().any(|s| *s == code);
    }
    if setting == "off" {
        return false;
    }
    setting.split(',').map(str::trim).filter(|s| !s.is_empty()).any(|s| s == code)
}

fn map_items(items: &[MergedItem], tables: &Tables) -> Option<Vec<SpecItem>> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let bits = tables.items.get(&item.id)?;
        out.push(SpecItem {
            id: item.id.clone(),
            role: Role::parse(&item.role)?,
            need: Need::parse(&item.need)?,
            order: item.order,
            share: Share::parse(&bits.share)?,
            ty: ValueType::parse(&bits.ty)?,
            model: bits.model.clone(),
        });
    }
    Some(out)
}

fn map_done(done: MergedDone) -> DoneRule {
    DoneRule { accept: done.accept, heard: done.heard, or_heard: done.or_heard, calendar: done.calendar }
}

fn load_tables() -> Option<Tables> {
    let pack = crate::core_pack::builtin();
    let (actions, bad_actions) = read_files(pack, ACTIONS_TABLE);
    let (kinds, bad_kinds) = read_files(pack, KINDS_TABLE);
    let mut broken = BTreeSet::new();
    for action in &bad_actions {
        for (place, act) in errand_spec::spec_ids() {
            if act == action {
                mark_broken(&mut broken, &format!("{place}.{act}"));
            }
        }
    }
    for place in &bad_kinds {
        for act in errand_spec::actions_of(place).unwrap_or(&[]) {
            mark_broken(&mut broken, &format!("{place}.{act}"));
        }
    }
    let Some(items_table) = pack.table(ITEMS_TABLE) else {
        for (place, act) in errand_spec::spec_ids() {
            mark_broken(&mut broken, &format!("{place}.{act}"));
        }
        return Some(Tables { version: 0, items: BTreeMap::new(), actions, kinds, broken });
    };
    let head = pack.get(ITEMS_TABLE, ITEMS_HEAD).ok().flatten();
    let schema_ok = head.as_ref().is_some_and(|row| matches!(row.field("schema"), Ok(Some(ValueRef::Int(i))) if i == i64::from(SCHEMA)));
    let version = head.as_ref().and_then(|row| match row.field("version") {
        Ok(Some(ValueRef::Int(i))) if i > 0 => Some(i as u64),
        _ => None,
    });
    let Some(version) = version.filter(|_| schema_ok) else {
        for (place, act) in errand_spec::spec_ids() {
            mark_broken(&mut broken, &format!("{place}.{act}"));
        }
        return Some(Tables { version: 0, items: BTreeMap::new(), actions, kinds, broken });
    };
    let mut items = BTreeMap::new();
    for i in 0..items_table.len() {
        let Ok(id) = items_table.id(i) else { continue };
        if id == ITEMS_HEAD {
            continue;
        }
        let Some(row) = pack.get(ITEMS_TABLE, id).ok().flatten() else {
            continue;
        };
        let Some(ty) = str_of(row.field("type")) else { continue };
        let Some(share) = str_of(row.field("share")) else { continue };
        let Some(model) = str_of(row.field("model")) else { continue };
        items.insert(id.to_string(), ItemBits { ty, share, model });
    }
    Some(Tables { version, items, actions, kinds, broken })
}

/// Rows that read, and the ids that were present but did not. One bad row
/// does not drop the others.
fn read_files(pack: &cretula::frozen::pack::Frozen, table: &str) -> (BTreeMap<String, Value>, Vec<String>) {
    let Some(rows) = pack.table(table) else {
        return (BTreeMap::new(), Vec::new());
    };
    let mut parsed = Vec::with_capacity(rows.len());
    for i in 0..rows.len() {
        let Ok(id) = rows.id(i) else { continue };
        let value = pack.get(table, id).ok().flatten().and_then(|row| {
            let schema_ok = matches!(row.field("schema"), Ok(Some(ValueRef::Int(n))) if n == i64::from(SCHEMA));
            if !schema_ok {
                return None;
            }
            let json = str_of(row.field("json"))?;
            serde_json::from_str(&json).ok()
        });
        parsed.push((id.to_string(), value));
    }
    split_rows(parsed)
}

/// Keeps the rows that parsed. The rest are the ids to disable, and only those.
fn split_rows(rows: Vec<(String, Option<Value>)>) -> (BTreeMap<String, Value>, Vec<String>) {
    let mut out = BTreeMap::new();
    let mut bad = Vec::new();
    for (id, value) in rows {
        match value {
            Some(v) => {
                out.insert(id, v);
            }
            None => bad.push(id),
        }
    }
    (out, bad)
}

fn mark_broken(broken: &mut BTreeSet<String>, spec: &str) {
    if broken.insert(spec.to_string()) {
        warn_once(spec);
    }
}

/// Once per spec, for the life of the process. The call path does not read
/// specs yet; the first read is when a spec is asked for.
fn warn_once(spec: &str) {
    static WARNED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
    if warned.insert(spec.to_string()) {
        tracing::warn!("errand checklist disabled spec={spec}");
    }
}

fn str_of(v: Result<Option<ValueRef<'_>>, impl Sized>) -> Option<String> {
    match v {
        Ok(Some(ValueRef::Str(s))) if !s.is_empty() => Some(s.to_string()),
        _ => None,
    }
}

impl Role {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "request" => Self::Request,
            "give" => Self::Give,
            "get" => Self::Get,
            "decide" => Self::Decide,
            _ => return None,
        })
    }
}

impl Need {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "before_dial" => Self::BeforeDial,
            "required" => Self::Required,
            "if_asked" => Self::IfAsked,
            "optional" => Self::Optional,
            _ => return None,
        })
    }
}

impl Share {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "normal" => Self::Normal,
            "each_time" => Self::EachTime,
            _ => return None,
        })
    }
}

impl ValueType {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "date" => Self::Date,
            "time" => Self::Time,
            "datetime" => Self::Datetime,
            "time_range" => Self::TimeRange,
            "checkin_out" => Self::CheckinOut,
            "count" => Self::Count,
            "party" => Self::Party,
            "money" => Self::Money,
            "phone" => Self::Phone,
            "name" => Self::Name,
            "text" => Self::Text,
            "choice" => Self::Choice,
            "bool" => Self::Bool,
            "ref" => Self::Ref,
            "address" => Self::Address,
            "email" => Self::Email,
            "place" => Self::Place,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book() -> Resolved {
        spec(SpecId { place: "restaurant", action: "book" }).expect("restaurant.book")
    }

    fn item<'a>(r: &'a Resolved, id: &str) -> &'a SpecItem {
        r.items.iter().find(|i| i.id == id).unwrap_or_else(|| panic!("missing {id}"))
    }

    #[test]
    fn checklist_data_default_specs_are_empty() {
        assert!(DEFAULT_SPECS.is_empty());
        let id = SpecId { place: "restaurant", action: "book" };
        assert!(!enabled(id, ""));
        assert!(!enabled(id, "off"));
        assert!(!enabled(id, " off "));
    }

    #[test]
    fn checklist_data_enabled_follows_the_setting() {
        let book = SpecId { place: "restaurant", action: "book" };
        let ask = SpecId { place: "restaurant", action: "ask" };
        assert!(enabled(book, "restaurant.book"));
        assert!(!enabled(ask, "restaurant.book"));
        assert!(enabled(book, " restaurant.book , no.such "));
        assert!(enabled(ask, "restaurant.book,restaurant.ask"));
        // Only a setting that is exactly `off` switches everything off. A list
        // treats `off` as an unknown code and ignores it.
        assert!(enabled(book, "off,restaurant.book"));
        assert!(!enabled(book, "RESTAURANT.BOOK"));
    }

    #[test]
    fn checklist_data_restaurant_book_merges() {
        let r = book();
        assert_eq!(r.version, 2026122002);
        assert_eq!(r.spec.place, "restaurant");
        let time = item(&r, "time");
        assert_eq!(time.role, Role::Request);
        assert_eq!(time.need, Need::BeforeDial);
        assert_eq!(time.order, 1);
        assert_eq!(time.ty, ValueType::Datetime);
        assert_eq!(time.share, Share::Normal);
        assert_eq!(time.model, "the day and time");
        let party = item(&r, "party");
        assert_eq!((party.role, party.need, party.order), (Role::Request, Need::BeforeDial, 2));
        assert_eq!(item(&r, "name").order, 3);
        assert_eq!(item(&r, "phone").order, 4);
        assert_eq!(item(&r, "customization").need, Need::IfAsked);
        assert_eq!(item(&r, "waitlist").role, Role::Decide);
        assert_eq!(item(&r, "accepted").need, Need::Required);
        assert!(r.done.accept.iter().any(|g| g == &["time".to_string()]));
        assert!(r.done.accept.iter().any(|g| g == &["party".to_string()]));
        assert!(r.done.heard.is_empty());
        assert!(r.done.calendar);
        let requests = r.items.iter().filter(|i| i.role == Role::Request && i.need == Need::BeforeDial).count();
        assert!(requests <= 3, "{requests}");
        let mut orders: Vec<u8> = r.items.iter().filter(|i| i.need == Need::BeforeDial).map(|i| i.order).collect();
        let n = orders.len();
        orders.sort_unstable();
        orders.dedup();
        assert_eq!(orders.len(), n, "before_dial orders are unique");
        assert!(r.items.iter().all(|i| !i.model.is_empty() && i.model.chars().count() <= 60));
    }

    #[test]
    fn checklist_data_restaurant_actions_resolve_and_others_do_not() {
        for action in ["book", "reschedule", "cancel", "ask"] {
            let r = spec(SpecId { place: "restaurant", action }).unwrap_or_else(|| panic!("{action}"));
            assert!(!r.items.is_empty(), "{action}");
        }
        let again = spec(SpecId { place: "restaurant", action: "reschedule" }).unwrap();
        assert_eq!(item(&again, "party").role, Role::Give);
        assert_eq!(item(&again, "party").need, Need::IfAsked);
        assert!(spec(SpecId { place: "restaurant", action: "order" }).is_none());
        assert!(spec(SpecId { place: "repair", action: "book" }).is_none());
        assert!(spec(SpecId { place: "contact", action: "ask" }).is_none());
    }

    #[test]
    fn checklist_data_batch_b_kinds_resolve() {
        let places = [
            ("hotel", &["book", "reschedule", "cancel", "ask"][..]),
            ("transport", &["book", "reschedule", "cancel", "ask"][..]),
            ("home_service", &["book", "reschedule", "cancel", "ask"][..]),
            ("repair", &["reschedule", "cancel", "ask", "report"][..]),
        ];
        for (place, actions) in places {
            for action in actions {
                let r = spec(SpecId { place, action }).unwrap_or_else(|| panic!("{place}.{action}"));
                assert!(!r.items.is_empty(), "{place}.{action}");
            }
        }
        let hotel = spec(SpecId { place: "hotel", action: "book" }).unwrap();
        assert!(hotel.items.iter().all(|i| i.id != "time"));
        let checkin = item(&hotel, "checkin_out");
        assert_eq!((checkin.role, checkin.need, checkin.order, checkin.ty), (Role::Request, Need::BeforeDial, 1, ValueType::CheckinOut));
        assert_eq!(item(&hotel, "guests").role, Role::Request);
        assert!(hotel.done.accept.iter().any(|g| g == &["guests".to_string()]));
        let ride = spec(SpecId { place: "transport", action: "book" }).unwrap();
        assert_eq!(item(&ride, "pickup_place").order, 2);
        assert_eq!(item(&ride, "dropoff_place").order, 3);
        let home = spec(SpecId { place: "home_service", action: "book" }).unwrap();
        let address = item(&home, "address");
        assert_eq!((address.need, address.order, address.share), (Need::BeforeDial, 3, Share::EachTime));
        assert_eq!(item(&home, "floor_elevator").need, Need::IfAsked);
        let report = spec(SpecId { place: "repair", action: "report" }).unwrap();
        assert_eq!(item(&report, "vehicle_plate").need, Need::IfAsked);
        assert!(report.done.accept.iter().any(|g| g == &["item".to_string()]));
        assert!(report.done.accept.iter().any(|g| g == &["time".to_string()]));
        assert_eq!(report.done.or_heard, ["next_step".to_string()]);
        assert!(report.done.calendar);
        assert!(spec(SpecId { place: "hotel", action: "order" }).is_none());
    }

    #[test]
    fn checklist_data_places_match_types_and_old_codes_are_kept() {
        assert_eq!(errand_spec::PLACES, crate::place_habits::TYPES);
        let mut codes: std::collections::BTreeSet<&str> =
            crate::preflight::KEYS.iter().copied().chain(crate::preflight::OPTIONAL_KEYS.iter().copied()).collect();
        assert!(codes.remove("contact"));
        for id in codes {
            assert!(errand_spec::ITEM_IDS.contains(&id), "{id} dropped");
        }
    }

    #[test]
    fn checklist_data_spec_digest_matches() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/errands");
        let tree = errand_spec::load_dir(&dir).expect("errands");
        let digest = errand_spec::content_digest(&tree);
        assert_eq!(digest, errand_spec::SPEC_DIGEST, "errand specs changed: set items.json version and SPEC_DIGEST to {digest}");
    }

    #[test]
    fn checklist_data_a_bad_kind_disables_only_that_place() {
        let (kept, bad) = split_rows(vec![
            ("restaurant".into(), Some(serde_json::json!({"place": "restaurant"}))),
            ("clinic".into(), None),
        ]);
        assert!(kept.contains_key("restaurant"));
        assert_eq!(bad, ["clinic"]);
        assert!(errand_spec::actions_of("clinic").unwrap().iter().all(|a| format!("clinic.{a}") != "restaurant.book"));
    }

    #[test]
    fn checklist_data_items_round_trip() {
        let pack = crate::core_pack::builtin();
        assert!(pack.table(ITEMS_TABLE).is_some());
        assert!(pack.table(ACTIONS_TABLE).is_some());
        assert!(pack.table(KINDS_TABLE).is_some());
        let address = pack.get(ITEMS_TABLE, "address").unwrap().unwrap();
        assert!(matches!(address.field("share").unwrap().unwrap(), ValueRef::Str("each_time")));
        let birth = pack.get(ITEMS_TABLE, "birth_date").unwrap().unwrap();
        assert!(matches!(birth.field("type").unwrap().unwrap(), ValueRef::Str("date")));
        let idn = pack.get(ITEMS_TABLE, "id_number").unwrap().unwrap();
        assert!(matches!(idn.field("share").unwrap().unwrap(), ValueRef::Str("each_time")));
        assert!(matches!(idn.field("type").unwrap().unwrap(), ValueRef::Str("ref")));
    }

    /// The eight action templates stay in the pack. These five places' actions
    /// (restaurant's four, plus clinic, beauty, pet and activity) all resolve.
    /// Places not shipped yet do not. `DEFAULT_SPECS` stays empty.
    #[test]
    fn checklist_data_shipped_kinds_resolve() {
        let want = [
            "restaurant.book",
            "restaurant.reschedule",
            "restaurant.cancel",
            "restaurant.ask",
            "clinic.book",
            "clinic.reschedule",
            "clinic.cancel",
            "clinic.ask",
            "beauty.book",
            "beauty.reschedule",
            "beauty.cancel",
            "beauty.ask",
            "pet.book",
            "pet.reschedule",
            "pet.cancel",
            "pet.ask",
            "activity.book",
            "activity.reschedule",
            "activity.cancel",
            "activity.ask",
        ];
        let mut got = Vec::new();
        for code in want {
            let (place, action) = code.split_once('.').unwrap();
            let r = spec(SpecId { place, action }).unwrap_or_else(|| panic!("{code}"));
            assert!(!r.items.is_empty(), "{code}");
            assert_eq!(r.version, 2026122002, "{code}");
            got.push(code);
        }
        assert_eq!(got, want);
        assert_eq!(errand_spec::ACTIONS.len(), 8);
        assert!(DEFAULT_SPECS.is_empty());

        let clinic = spec(SpecId { place: "clinic", action: "book" }).unwrap();
        assert_eq!(
            (item(&clinic, "item").role, item(&clinic, "item").need, item(&clinic, "item").order),
            (Role::Request, Need::BeforeDial, 2)
        );
        assert_eq!(item(&clinic, "visit_type").order, 3);
        let whom = item(&clinic, "for_whom");
        assert_eq!((whom.role, whom.need, whom.order, whom.ty), (Role::Give, Need::BeforeDial, 4, ValueType::Text));
        assert_eq!(item(&clinic, "name").order, 5);
        assert_eq!(item(&clinic, "phone").order, 6);
        assert!(clinic.done.accept.iter().any(|g| g == &["item".to_string()]));
        let requests = clinic.items.iter().filter(|i| i.role == Role::Request && i.need == Need::BeforeDial).count();
        assert!(requests <= 3, "{requests}");
        for action in ["book", "reschedule", "cancel"] {
            let r = spec(SpecId { place: "clinic", action }).unwrap();
            let idn = item(&r, "id_number");
            assert_eq!((idn.role, idn.need, idn.share, idn.ty), (Role::Give, Need::IfAsked, Share::EachTime, ValueType::Ref));
        }
        let ask = spec(SpecId { place: "clinic", action: "ask" }).unwrap();
        assert!(ask.items.iter().all(|i| i.id != "id_number"));
        for place in ["restaurant", "beauty", "pet", "activity"] {
            for action in ["book", "reschedule", "cancel", "ask"] {
                let r = spec(SpecId { place, action }).unwrap();
                assert!(r.items.iter().all(|i| i.id != "id_number"), "{place}.{action}");
            }
        }
        let beauty = spec(SpecId { place: "beauty", action: "book" }).unwrap();
        assert_eq!(item(&beauty, "item").order, 2);
        assert!(beauty.done.accept.iter().any(|g| g == &["item".to_string()]));
        let pet = spec(SpecId { place: "pet", action: "book" }).unwrap();
        assert_eq!((item(&pet, "item").order, item(&pet, "pet_detail").order), (2, 3));
        assert_eq!(item(&pet, "pet_detail").role, Role::Give);
        let activity = spec(SpecId { place: "activity", action: "book" }).unwrap();
        assert_eq!(item(&activity, "party").order, 3);
        assert!(activity.done.accept.iter().any(|g| g == &["party".to_string()]));
    }

    /// Pickup orders for a shop: the four questions before dial, in that order,
    /// and the items the shop reports. `DEFAULT_SPECS` stays empty.
    #[test]
    fn checklist_data_shop_order_loads_and_asks_in_order() {
        assert!(DEFAULT_SPECS.is_empty());
        let id = SpecId { place: "shop_order", action: "order" };
        assert!(!enabled(id, ""));
        assert!(!enabled(id, "off"));
        for action in ["ask", "hold", "order"] {
            let r = spec(SpecId { place: "shop_order", action }).unwrap_or_else(|| panic!("shop_order.{action}"));
            assert!(!r.items.is_empty(), "{action}");
        }
        let r = spec(id).unwrap();
        let mut before: Vec<_> = r.items.iter().filter(|i| i.need == Need::BeforeDial).collect();
        before.sort_by_key(|i| i.order);
        let ids: Vec<_> = before.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["spec", "pickup", "name", "phone"]);
        assert_eq!((item(&r, "budget").role, item(&r, "budget").need), (Role::Give, Need::IfAsked));
        assert_eq!((item(&r, "substitute").role, item(&r, "substitute").need), (Role::Decide, Need::IfAsked));
        assert_eq!((item(&r, "stock").role, item(&r, "stock").need), (Role::Get, Need::Required));
        assert_eq!((item(&r, "price").role, item(&r, "price").need), (Role::Get, Need::Optional));
        assert_eq!((item(&r, "booking_ref").role, item(&r, "booking_ref").need), (Role::Get, Need::Optional));
        assert_eq!((item(&r, "held").role, item(&r, "held").need), (Role::Get, Need::Optional));
        assert_eq!(item(&r, "accepted").need, Need::Required);
        assert!(r.done.accept.iter().any(|g| g == &["spec".to_string()]));
        assert!(r.done.accept.iter().any(|g| g == &["pickup".to_string()]));
        assert!(r.done.calendar);
        let owner = crate::errands::checklist::OwnerFacts { name: "" };
        let at = chrono::DateTime::parse_from_rfc3339("2026-12-20T10:00:00+08:00").unwrap();
        let clock = crate::errands::CallClock::for_number_at(at, "+886212345678", "tw");
        let (missing, optional) = crate::errands::checklist::asked(id, None, "訂禮盒", &owner, &clock, "+886212345678", "tw", crate::locale::Lang::ZhTw)
            .expect("shop_order.order");
        let keys: Vec<_> = missing.iter().filter_map(|v| v.get("key").and_then(Value::as_str)).collect();
        assert_eq!(keys, ["spec", "pickup", "name", "phone"], "{keys:?}");
        let more: Vec<_> = optional.iter().filter_map(|v| v.get("key").and_then(Value::as_str)).collect();
        assert!(more.contains(&"budget"), "{more:?}");
        assert!(more.contains(&"substitute"), "{more:?}");
        assert!(!more.iter().any(|k| matches!(*k, "stock" | "price" | "booking_ref" | "held" | "accepted")), "{more:?}");
    }
}
