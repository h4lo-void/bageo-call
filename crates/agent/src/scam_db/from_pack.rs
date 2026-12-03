// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The scam database as the data pack holds it (tables `scam_*`, built by
//! `bageo_packs::vpk::scams`), read back into the bundle it was built from:
//! rows in `seq` order, every field as it was (less the `sources` of country
//! scams, which the pack leaves out). The database is then read from
//! that bundle as a downloaded one is ([super::parse], [super::merge_countries]).

use cretula::frozen::pack::{Frozen, RecordRef, ValueRef};
use serde_json::{Map, Value};

// The names `bageo_packs::vpk::scams` writes (the program does not compile it).
const INFO_TABLE: &str = "scam_info";
const COUNTRIES_TABLE: &str = "scam_countries";
const SEQ: &str = "seq";
const INFO_BUNDLE: &str = "bundle";
const INFO_DB: &str = "db";
const INFO_COUNTRIES: &str = "countries";
/// The database's lists: its field and the table of its items.
const DB_LISTS: [(&str, &str); 4] = [
    ("typologies", "scam_typologies"),
    ("keywords", "scam_keywords"),
    ("own_matter", "scam_own_matter"),
    ("number_rules", "scam_number_rules"),
];
/// The key cretula gives a map inside a list (`bageo_packs::vpk::to_value`).
const ELEMENT_KEY: &str = "_k";

/// A value of the pack as JSON.
fn json(v: ValueRef<'_>) -> Result<Value, String> {
    Ok(match v {
        ValueRef::Null => Value::Null,
        ValueRef::Bool(b) => Value::Bool(b),
        ValueRef::Int(i) => Value::from(i),
        ValueRef::Num(s) => Value::Number(s.parse().map_err(|_| format!("number {s:?}"))?),
        ValueRef::Str(s) => Value::String(s.to_string()),
        ValueRef::List(l) => Value::Array(l.iter().map(|x| x.map_err(|e| e.to_string()).and_then(json)).collect::<Result<_, _>>()?),
        ValueRef::Map(m) => {
            let mut o = Map::new();
            for kv in m.iter() {
                let (k, v) = kv.map_err(|e| e.to_string())?;
                if k != ELEMENT_KEY {
                    o.insert(k.to_string(), json(v)?);
                }
            }
            Value::Object(o)
        }
        ValueRef::Bytes(_) | ValueRef::Ref(_) => return Err("a value the scam tables do not hold".into()),
    })
}

/// The fields of a row (`at` names it for an error).
fn fields(r: &RecordRef<'_>, at: &str) -> Result<Map<String, Value>, String> {
    let mut o = Map::new();
    for f in r.fields() {
        let (k, v) = f.map_err(|e| format!("{at}: {e}"))?;
        o.insert(k.to_string(), json(v).map_err(|e| format!("{at}.{k}: {e}"))?);
    }
    Ok(o)
}

/// The fields of row `id` of `table`, `None` when there is no such row.
fn row(pack: &Frozen, table: &str, id: &str) -> Result<Option<Map<String, Value>>, String> {
    let at = format!("{table}/{id}");
    match pack.get(table, id).map_err(|e| format!("{at}: {e}"))? {
        Some(r) => fields(&r, &at).map(Some),
        None => Ok(None),
    }
}

/// A row: its id and its fields.
type Row = (String, Map<String, Value>);

/// Every row of `table` (none when the pack has no such table), `seq` taken
/// off, in `seq` order. The `seq`s must be 0, 1, 2, ….
fn rows_in_order(pack: &Frozen, table: &str) -> Result<Vec<Row>, String> {
    let Some(t) = pack.table(table) else { return Ok(Vec::new()) };
    let mut out: Vec<(u64, Row)> = Vec::with_capacity(t.len());
    for i in 0..t.len() {
        let id = t.id(i).map_err(|e| format!("{table}: {e}"))?.to_string();
        let r = t.row(i).map_err(|e| format!("{table}/{id}: {e}"))?;
        let mut o = fields(&r, &format!("{table}/{id}"))?;
        let seq = o.remove(SEQ).and_then(|s| s.as_u64()).ok_or_else(|| format!("{table}/{id}: no {SEQ}"))?;
        out.push((seq, (id, o)));
    }
    out.sort_by_key(|(seq, _)| *seq);
    if out.iter().enumerate().any(|(i, (seq, _))| *seq != i as u64) {
        return Err(format!("{table}: {SEQ} is not 0 to {} once each", out.len().saturating_sub(1)));
    }
    Ok(out.into_iter().map(|(_, row)| row).collect())
}

/// The scam database bundle the pack's `scam_*` tables were built from.
pub(super) fn bundle(pack: &Frozen) -> Result<bageo_packs::ScamBundle, String> {
    let info = row(pack, INFO_TABLE, INFO_BUNDLE)?.ok_or_else(|| format!("no {INFO_TABLE}/{INFO_BUNDLE}"))?;
    let text = |k: &str| info.get(k).and_then(Value::as_str).map(str::to_string).ok_or_else(|| format!("{INFO_TABLE}/{INFO_BUNDLE}: no {k}"));
    let num = |k: &str| info.get(k).and_then(Value::as_u64).ok_or_else(|| format!("{INFO_TABLE}/{INFO_BUNDLE}: no {k}"));
    let format = u32::try_from(num("format")?).map_err(|_| "format out of range".to_string())?;
    let (version, built_at, source_commit) = (num("version")?, text("built_at")?, text("source_commit")?);

    let mut db = row(pack, INFO_TABLE, INFO_DB)?.ok_or_else(|| format!("no {INFO_TABLE}/{INFO_DB}"))?;
    for (field, table) in DB_LISTS {
        let items = rows_in_order(pack, table)?.into_iter().map(|(_, o)| Value::Object(o)).collect();
        db.insert(field.to_string(), Value::Array(items));
    }
    let mut countries = row(pack, INFO_TABLE, INFO_COUNTRIES)?.unwrap_or_default();
    let by_code: Map<String, Value> = rows_in_order(pack, COUNTRIES_TABLE)?.into_iter().map(|(code, o)| (code, Value::Object(o))).collect();
    countries.insert("countries".to_string(), Value::Object(by_code));
    Ok(bageo_packs::ScamBundle { format, version, built_at, source_commit, db: Value::Object(db), countries: Value::Object(countries) })
}
