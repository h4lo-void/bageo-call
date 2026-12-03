// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The scam tables of the data pack: the scam database bundle
//! (bageo-scams.json.gz, [crate::scams]) as rows, every field kept.
//!
//! - `scam_info`: row `bundle` (`format`, `version`, `built_at`,
//!   `source_commit`); row `db`: the database's own fields besides its four
//!   lists (`version`, `name_languages`, `about`); row `countries`, only when
//!   the countries file has fields besides `countries`.
//! - `scam_typologies` (row id: the typology's `id`), `scam_keywords` (the
//!   group's `lang`), `scam_own_matter` (`lang`), `scam_number_rules` (`id`),
//!   `scam_countries` (the country's code, `TW`): one row per item, its fields
//!   as in the bundle, and `seq`, its place in the bundle's list (from 0).
//!   A country's scams leave out what Bageo does not read
//!   ([COUNTRY_SCAM_UNREAD]).
//!
//! The pack keeps rows by id; a reader puts them back in `seq` order, which
//! the database needs (keyword languages are matched in it; on a tie the
//! first typology heard wins). A list in a field (a group's `words`, a
//! country's `scams`) keeps its order itself.

use std::path::Path;

use serde_json::{Map, Value as Json};

use super::{PackInput, Row};
use crate::scams::ScamBundle;

pub const INFO_TABLE: &str = "scam_info";
pub const TYPOLOGIES_TABLE: &str = "scam_typologies";
pub const KEYWORDS_TABLE: &str = "scam_keywords";
pub const OWN_MATTER_TABLE: &str = "scam_own_matter";
pub const NUMBER_RULES_TABLE: &str = "scam_number_rules";
pub const COUNTRIES_TABLE: &str = "scam_countries";
/// The field with an item's place in its list.
pub const SEQ: &str = "seq";
/// Row ids of `scam_info`.
pub const INFO_BUNDLE: &str = "bundle";
pub const INFO_DB: &str = "db";
pub const INFO_COUNTRIES: &str = "countries";

/// Fields of a country's scam that Bageo does not read, left out of the pack:
/// `sources` (where the facts came from, for the people who keep the data;
/// about a tenth of the bundle).
pub const COUNTRY_SCAM_UNREAD: &[&str] = &["sources"];

/// The database's lists: its field, the table and the item field that is the row id.
pub const DB_LISTS: [(&str, &str, &str); 4] = [
    ("typologies", TYPOLOGIES_TABLE, "id"),
    ("keywords", KEYWORDS_TABLE, "lang"),
    ("own_matter", OWN_MATTER_TABLE, "lang"),
    ("number_rules", NUMBER_RULES_TABLE, "id"),
];

/// Reads a scam database bundle file (`.json.gz`) and checks it as Bageo
/// checks a download ([crate::scams::parse_scams]).
pub fn load(path: &Path) -> Result<ScamBundle, String> {
    let shown = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
    let len = std::fs::metadata(path).map_err(|e| format!("{shown}: {e}"))?.len();
    if len > crate::scams::MAX_SCAMS_BYTES as u64 {
        return Err(format!("{shown}: {len} bytes, more than {}", crate::scams::MAX_SCAMS_BYTES));
    }
    let gz = std::fs::read(path).map_err(|e| format!("{shown}: {e}"))?;
    crate::scams::parse_scams(&gz).map_err(|issues| {
        let why: Vec<String> = issues.iter().map(|i| i.to_string()).collect();
        format!("{shown}: {}", why.join("; "))
    })
}

/// A row of `fields` with `seq` first.
fn item_row(id: &str, seq: usize, item: &Map<String, Json>, at: &str) -> Result<Row, String> {
    if item.contains_key(SEQ) {
        return Err(format!("{at}: the field {SEQ:?} is reserved"));
    }
    let mut fields = Vec::with_capacity(item.len() + 1);
    fields.push((SEQ.to_string(), Json::from(seq as u64)));
    fields.extend(item.iter().map(|(k, v)| (k.clone(), v.clone())));
    Ok(Row { id: id.to_string(), fields })
}

/// One row per item of `items` (objects), its id the text in `id_field`.
fn list_rows(items: &[Json], id_field: &str, at: &str) -> Result<Vec<Row>, String> {
    let mut rows = Vec::with_capacity(items.len());
    for (seq, item) in items.iter().enumerate() {
        let here = format!("{at}[{seq}]");
        let obj = item.as_object().ok_or_else(|| format!("{here}: not an object"))?;
        let id = obj.get(id_field).and_then(Json::as_str).filter(|s| !s.is_empty()).ok_or_else(|| format!("{here}: no {id_field:?}"))?;
        rows.push(item_row(id, seq, obj, &here)?);
    }
    Ok(rows)
}

fn fields_row(id: &str, fields: impl IntoIterator<Item = (String, Json)>) -> Row {
    Row { id: id.to_string(), fields: fields.into_iter().collect() }
}

/// Adds the scam tables of `b` to `input`. A list with no items adds no table.
pub fn add_tables(input: &mut PackInput, b: &ScamBundle) -> Result<(), String> {
    let db = b.db.as_object().ok_or("scams: db is not an object")?;
    let wrapper = b.countries.as_object().ok_or("scams: countries is not an object")?;
    let countries = wrapper.get("countries").and_then(Json::as_object).ok_or("scams: no countries")?;

    let mut info = vec![fields_row(
        INFO_BUNDLE,
        [
            ("format".to_string(), Json::from(b.format)),
            ("version".to_string(), Json::from(b.version)),
            ("built_at".to_string(), Json::String(b.built_at.clone())),
            ("source_commit".to_string(), Json::String(b.source_commit.clone())),
        ],
    )];
    let lists: Vec<&str> = DB_LISTS.iter().map(|(f, _, _)| *f).collect();
    info.push(fields_row(INFO_DB, db.iter().filter(|(k, _)| !lists.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone()))));
    let extra: Vec<(String, Json)> = wrapper.iter().filter(|(k, _)| k.as_str() != "countries").map(|(k, v)| (k.clone(), v.clone())).collect();
    if !extra.is_empty() {
        info.push(fields_row(INFO_COUNTRIES, extra));
    }
    input.add_table(INFO_TABLE, info)?;

    for (field, table, id_field) in DB_LISTS {
        let items = db.get(field).and_then(Json::as_array).ok_or_else(|| format!("scams: db has no list {field:?}"))?;
        let rows = list_rows(items, id_field, &format!("scams db.{field}"))?;
        if !rows.is_empty() {
            input.add_table(table, rows)?;
        }
    }

    let mut rows = Vec::with_capacity(countries.len());
    for (seq, (code, c)) in countries.iter().enumerate() {
        let here = format!("scams countries.{code}");
        let mut obj = c.as_object().ok_or_else(|| format!("{here}: not an object"))?.clone();
        if let Some(Json::Array(scams)) = obj.get_mut("scams") {
            for s in scams.iter_mut().filter_map(Json::as_object_mut) {
                for f in COUNTRY_SCAM_UNREAD {
                    s.remove(*f);
                }
            }
        }
        rows.push(item_row(code, seq, &obj, &here)?);
    }
    if !rows.is_empty() {
        input.add_table(COUNTRIES_TABLE, rows)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cretula::frozen::pack::{Frozen, OpenCheck, ValueRef};
    use serde_json::json;
    use std::sync::Arc;

    fn back(v: ValueRef<'_>) -> Json {
        match v {
            ValueRef::Null => Json::Null,
            ValueRef::Bool(b) => Json::Bool(b),
            ValueRef::Int(i) => json!(i),
            ValueRef::Num(s) => serde_json::from_str(s).unwrap(),
            ValueRef::Str(s) => Json::String(s.to_string()),
            ValueRef::List(l) => Json::Array(l.iter().map(|x| back(x.unwrap())).collect()),
            ValueRef::Map(m) => Json::Object(m.iter().map(|kv| kv.unwrap()).filter(|(k, _)| *k != "_k").map(|(k, v)| (k.to_string(), back(v))).collect()),
            ValueRef::Bytes(_) | ValueRef::Ref(_) => panic!("not written"),
        }
    }

    /// The rows of `table` in `seq` order, `seq` taken off.
    fn items(pack: &Frozen, table: &str) -> Vec<(String, Json)> {
        let t = pack.table(table).unwrap();
        let mut out: Vec<(u64, String, Json)> = (0..t.len())
            .map(|i| {
                let row = t.row(i).unwrap();
                let mut obj = Map::new();
                let mut seq = None;
                for f in row.fields() {
                    let (k, v) = f.unwrap();
                    if k == SEQ {
                        seq = back(v).as_u64();
                    } else {
                        obj.insert(k.to_string(), back(v));
                    }
                }
                (seq.unwrap(), row.id().unwrap().to_string(), Json::Object(obj))
            })
            .collect();
        out.sort_by_key(|(s, _, _)| *s);
        out.into_iter().map(|(_, id, v)| (id, v)).collect()
    }

    fn sample() -> ScamBundle {
        ScamBundle {
            format: 1,
            version: 2026120301,
            built_at: "2026-12-03T00:00:00Z".into(),
            source_commit: "0".repeat(40),
            db: json!({
                "version": 3,
                "name_languages": ["en", "zh-TW"],
                // Not in id order: the order must come back from `seq`.
                "typologies": [
                    {"id": "z_last_id", "category": "scam", "hard": true, "names": {"en": "Z", "zh-TW": "乙"}, "signals": "s", "legit": "l"},
                    {"id": "a_first_id", "category": "sales", "hard": false, "names": {"en": "A", "zh-TW": "甲"}, "signals": "s", "legit": "l"}
                ],
                "keywords": [
                    {"lang": "zh-TW", "match": "han", "words": [["轉帳", 2, "z_last_id", "hard"], [" ＡＴＭ ", 1, "a_first_id"]]},
                    {"lang": "en", "match": "word", "words": [["loan", 1, "a_first_id"], ["loan", 1, "a_first_id"]]},
                    {"lang": "ar", "match": "run", "words": [["حساب آمن", 2, "z_last_id"]]}
                ],
                "own_matter": [{"lang": "ko", "phrases": ["민원", "e\u{301}"]}, {"lang": "en", "phrases": ["your repair"]}],
                "number_rules": [{"id": "hidden", "kind": "hidden", "note": "n"}, {"id": "tw_plus", "kind": "prefix", "sim_countries": ["tw"], "raw_prefixes": ["+886"], "note": "n"}]
            }),
            countries: json!({"countries": {"TW": {"name": "Taiwan", "iso": "tw", "calling_code": "+886", "scams": [
                {"id": "tw_b", "lang": "zh-TW", "red_flag_keywords": [{"text": "安全帳戶", "weight": 2, "hard": true}], "bait_tactics": ["一", "二"], "sources": ["https://example.org/a"]},
                {"id": "tw_a", "lang": "zh-TW", "red_flag_keywords": []}
            ]}, "GB": {"name": "UK", "iso": "uk", "calling_code": "+44", "scams": []}}}),
        }
    }

    #[test]
    fn the_bundle_reads_back_in_its_order_with_every_field() {
        let b = sample();
        let mut input = PackInput::new();
        add_tables(&mut input, &b).unwrap();
        let bytes = super::super::build(&input).unwrap();
        let pack = Frozen::open(Arc::from(bytes.clone()), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        for (field, table, id_field) in DB_LISTS {
            let got = items(&pack, table);
            let want = b.db[field].as_array().unwrap();
            assert_eq!(got.len(), want.len(), "{table}");
            for ((id, v), w) in got.iter().zip(want) {
                assert_eq!(v, w, "{table}/{id}");
                assert_eq!(Some(id.as_str()), w[id_field].as_str());
            }
        }
        let got = items(&pack, COUNTRIES_TABLE);
        let want = without_unread(&b.countries["countries"]);
        let want = want.as_object().unwrap();
        assert_eq!(got.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), want.keys().map(String::as_str).collect::<Vec<_>>());
        for (id, v) in &got {
            assert_eq!(v, &want[id]);
        }
        assert!(b.countries["countries"]["TW"]["scams"][0].get("sources").is_some());
        assert!(want["TW"]["scams"][0].get("sources").is_none(), "what Bageo does not read is left out");
        assert_eq!(want["TW"]["scams"][0]["bait_tactics"], json!(["一", "二"]));
        let info = pack.get(INFO_TABLE, INFO_BUNDLE).unwrap().unwrap();
        assert!(matches!(info.field("version").unwrap().unwrap(), ValueRef::Int(2026120301)));
        let db = pack.get(INFO_TABLE, INFO_DB).unwrap().unwrap();
        assert_eq!(back(db.field("name_languages").unwrap().unwrap()), json!(["en", "zh-TW"]));
        assert!(db.field("keywords").unwrap().is_none(), "the lists are tables, not fields");
        assert!(pack.get(INFO_TABLE, INFO_COUNTRIES).unwrap().is_none());
        // The same bundle, the same bytes.
        let mut again = PackInput::new();
        add_tables(&mut again, &b).unwrap();
        assert_eq!(super::super::build(&again).unwrap(), bytes);
    }

    #[test]
    fn a_bundle_the_tables_cannot_hold_is_refused() {
        let mut b = sample();
        b.db["typologies"][1]["id"] = json!("z_last_id");
        assert!(add_tables(&mut PackInput::new(), &b).unwrap_err().contains("twice"));
        let mut b = sample();
        b.db["number_rules"][0]["seq"] = json!(1);
        assert!(add_tables(&mut PackInput::new(), &b).unwrap_err().contains("reserved"));
        let mut b = sample();
        b.db["keywords"][0].as_object_mut().unwrap().remove("lang");
        assert!(add_tables(&mut PackInput::new(), &b).unwrap_err().contains("db.keywords[0]"));
        let mut b = sample();
        b.db.as_object_mut().unwrap().remove("own_matter");
        assert!(add_tables(&mut PackInput::new(), &b).is_err());
    }

    /// The agent's built-in bundle goes into tables and reads back the same.
    #[test]
    fn the_agents_scam_bundle_reads_back_the_same() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/packs").join(crate::scams::SCAMS_FILE);
        let b = load(&path).unwrap();
        let mut input = PackInput::new();
        add_tables(&mut input, &b).unwrap();
        let pack = Frozen::open(Arc::from(super::super::build(&input).unwrap()), OpenCheck::Full).unwrap();
        for (field, table, _) in DB_LISTS {
            let got: Vec<Json> = items(&pack, table).into_iter().map(|(_, v)| v).collect();
            assert_eq!(&got, b.db[field].as_array().unwrap(), "{table}");
        }
        let got: Map<String, Json> = items(&pack, COUNTRIES_TABLE).into_iter().collect();
        assert_eq!(Json::Object(got), without_unread(&b.countries["countries"]));
    }

    /// `countries` (code → country) without the fields the pack leaves out.
    fn without_unread(countries: &Json) -> Json {
        let mut c = countries.clone();
        for country in c.as_object_mut().unwrap().values_mut() {
            for s in country["scams"].as_array_mut().unwrap() {
                for f in COUNTRY_SCAM_UNREAD {
                    s.as_object_mut().unwrap().remove(*f);
                }
            }
        }
        c
    }
}
