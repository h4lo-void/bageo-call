// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The region data and the call wording of the other languages in the data
//! pack: the two files a bageo-packs release makes (`bageo-pack.json.gz`,
//! `bageo-locales.json.gz`, kept in the agent's `data/packs`), each split
//! into tables, so the program reads them from its pack instead of holding
//! the files.
//!
//! A file is one JSON object (a document). Its large parts become tables
//! ([DOCS]), one row per entry: a map's entry under its key, a list's item
//! under its place (`000000`, `000001`, ...). Every row has `seq` (its place
//! in the document, from 0) and `json` (the entry, as compact JSON text: the
//! files are mostly text, and kept as text they pack about as small as the
//! gzip files they replace; as cretula values they were 15 % larger). The
//! rest of the document (format, version, dates, ...) is row `<document>` of
//! table [HEADS_TABLE]: `value` holds those fields (with `version`, the data
//! version of every table of the document), `sections` which part went to
//! which table and whether it was a map or a list. The head and its tables
//! read back give the same JSON value as the file.

use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use serde_json::Value as Json;

use super::{PackInput, Row};

/// The table of document heads.
pub const HEADS_TABLE: &str = "heads";
/// The region data (`bageo-pack.json.gz`).
pub const REGION_PACK: &str = "bageo-pack";
/// The call wording of the languages beyond the nine core ones
/// (`bageo-locales.json.gz`).
pub const LOCALES: &str = "bageo-locales";

/// A file unpacked may not be larger than this.
pub const MAX_DOC_BYTES: u64 = 32 * 1024 * 1024;

/// One document: its name (its row in [HEADS_TABLE]), its file under the
/// agent's `data` folder, and which of its fields go to which table.
pub struct Doc {
    pub name: &'static str,
    pub file: &'static str,
    pub sections: &'static [(&'static str, &'static str)],
}

/// The documents of the pack. Only these files are read.
pub const DOCS: [Doc; 2] = [
    Doc {
        name: REGION_PACK,
        file: "packs/bageo-pack.json.gz",
        sections: &[
            ("regions", "regions"),
            ("place_habits", "places"),
            ("bubbles", "bubbles"),
            ("countries", "countries"),
            ("languages", "region_langs"),
            ("multilang", "multilang"),
            ("manifest", "region_files"),
        ],
    },
    Doc { name: LOCALES, file: "packs/bageo-locales.json.gz", sections: &[("langs", "call_locale")] },
];

/// Adds the tables of every document in `data` (the agent's `data` folder)
/// to `input`.
pub fn add_tables(input: &mut PackInput, data: &Path) -> Result<(), String> {
    let mut heads = Vec::with_capacity(DOCS.len());
    for doc in &DOCS {
        let json = read_gz(&data.join(doc.file)).map_err(|e| format!("{}: {e}", doc.file))?;
        let root: Json = serde_json::from_slice(&json).map_err(|e| format!("{}: not JSON: {e}", doc.file))?;
        let (head, tables) = split(doc, root).map_err(|e| format!("{}: {e}", doc.file))?;
        heads.push(head);
        for (table, rows) in tables {
            input.add_table(table, rows)?;
        }
    }
    input.add_table(HEADS_TABLE, heads)
}

/// A gzip file, unpacked: one member, nothing after it, at most
/// [MAX_DOC_BYTES].
fn read_gz(path: &Path) -> Result<Vec<u8>, String> {
    let gz = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut dec = GzDecoder::new(gz.as_slice());
    let mut out = Vec::new();
    (&mut dec).take(MAX_DOC_BYTES + 1).read_to_end(&mut out).map_err(|e| format!("cannot unpack: {e}"))?;
    if out.len() as u64 > MAX_DOC_BYTES {
        return Err(format!("more than {MAX_DOC_BYTES} bytes unpacked"));
    }
    if !dec.into_inner().is_empty() {
        return Err("bytes after the packed data".into());
    }
    Ok(out)
}

/// A part's row: its place and the entry as JSON text.
fn row(id: String, seq: usize, value: &Json) -> Result<Row, String> {
    let text = serde_json::to_string(value).map_err(|e| format!("{id}: {e}"))?;
    Ok(Row { id, fields: vec![("seq".to_string(), Json::from(seq as u64)), ("json".to_string(), Json::String(text))] })
}

/// Tables by name, with their rows.
pub type Tables = Vec<(&'static str, Vec<Row>)>;

/// A document's head row and its tables.
pub fn split(doc: &Doc, root: Json) -> Result<(Row, Tables), String> {
    let Json::Object(mut rest) = root else { return Err("not a JSON object".into()) };
    let mut sections = Vec::new();
    let mut tables = Vec::new();
    for (field, table) in doc.sections {
        let Some(part) = rest.remove(*field) else { continue };
        let (kind, rows) = match part {
            Json::Object(map) => ("map", map.into_iter().enumerate().map(|(seq, (id, value))| row(id, seq, &value)).collect::<Result<Vec<_>, _>>()?),
            Json::Array(items) => {
                ("list", items.iter().enumerate().map(|(seq, value)| row(format!("{seq:06}"), seq, value)).collect::<Result<Vec<_>, _>>()?)
            }
            _ => return Err(format!("{field}: not a map or a list")),
        };
        if let Some(r) = rows.iter().find(|r| r.id.is_empty()) {
            return Err(format!("{field}: an entry with an empty key ({:?})", r.id));
        }
        sections.push(Json::Array(vec![Json::from(*field), Json::from(*table), Json::from(kind)]));
        tables.push((*table, rows));
    }
    let head = Row {
        id: doc.name.to_string(),
        fields: vec![("sections".to_string(), Json::Array(sections)), ("value".to_string(), Json::Object(rest))],
    };
    Ok((head, tables))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vpk::{build, ELEMENT_KEY};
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
            ValueRef::Map(m) => {
                let mut o = serde_json::Map::new();
                for kv in m.iter() {
                    let (k, v) = kv.unwrap();
                    if k != ELEMENT_KEY {
                        o.insert(k.to_string(), back(v));
                    }
                }
                Json::Object(o)
            }
            ValueRef::Bytes(_) | ValueRef::Ref(_) => panic!("not written by this module"),
        }
    }

    /// The document `name` read back from `pack`, the way the agent reads it.
    fn read_back(pack: &Frozen, name: &str) -> Json {
        let head = pack.get(HEADS_TABLE, name).unwrap().unwrap();
        let mut root = match back(head.field("value").unwrap().unwrap()) {
            Json::Object(m) => m,
            other => panic!("{other}"),
        };
        for s in back(head.field("sections").unwrap().unwrap()).as_array().unwrap() {
            let (field, table, kind) = (s[0].as_str().unwrap(), s[1].as_str().unwrap(), s[2].as_str().unwrap());
            let t = pack.table(table).unwrap();
            let mut rows: Vec<(u64, String, Json)> = (0..t.len())
                .map(|i| {
                    let r = t.row(i).unwrap();
                    let Json::String(text) = back(r.field("json").unwrap().unwrap()) else { panic!("json is no text") };
                    (back(r.field("seq").unwrap().unwrap()).as_u64().unwrap(), r.id().unwrap().to_string(), serde_json::from_str(&text).unwrap())
                })
                .collect();
            rows.sort_by_key(|r| r.0);
            let part = match kind {
                "map" => Json::Object(rows.into_iter().map(|(_, id, v)| (id, v)).collect()),
                "list" => Json::Array(rows.into_iter().map(|(_, _, v)| v).collect()),
                _ => panic!("{kind}"),
            };
            root.insert(field.to_string(), part);
        }
        Json::Object(root)
    }

    const SAMPLE: Doc = Doc { name: "sample", file: "sample.json.gz", sections: &[("langs", "s_langs"), ("items", "s_items"), ("none", "s_none")] };

    fn sample() -> Json {
        json!({
            "format": 1, "version": 2026120301u64, "built_at": "2026-12-03T00:00:00Z", "future": {"x": [1, 2]},
            "langs": {
                "ar": {"names": {"native": "العربية"}, "speech": {"hello": "ألو؟", "preview": ["a", "a", " b "]}},
                "th": {"names": {"native": "ไทย"}, "status": "ai_draft", "closing": {"verified": false, "examples": {"ends": ["ลาก่อน"], "not_ends": []}}},
                "he": {"names": {"native": "עברית"}, "speech": {"hello": "הלו?", "bye": "להתראות 👋🏽"}},
                "vi": {"speech": {"hello": "A lô?", "bye": "Tạm biệt", "nfd": "e\u{301}"}}
            },
            "items": [{"region": "tw", "n": -3, "on": true, "none": null}, {"region": "tw", "n": 0}, [], "x"],
            "big": 18446744073709551615u64
        })
    }

    #[test]
    fn a_document_reads_back_as_it_was() {
        let doc = sample();
        let (head, tables) = split(&SAMPLE, doc.clone()).unwrap();
        assert_eq!(tables.iter().map(|(t, _)| *t).collect::<Vec<_>>(), ["s_langs", "s_items"], "a part the file lacks gets no table");
        let mut input = PackInput::new();
        for (t, rows) in tables {
            input.add_table(t, rows).unwrap();
        }
        input.add_table(HEADS_TABLE, vec![head]).unwrap();
        let bytes = build(&input).unwrap();
        assert_eq!(build(&input).unwrap(), bytes, "the same document builds the same bytes");
        let pack = Frozen::open(Arc::from(bytes), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        assert_eq!(read_back(&pack, "sample"), doc);
        // A list keeps its order and its repeats; a map entry is found by its key.
        let row = pack.get("s_items", "000001").unwrap().unwrap();
        assert!(matches!(row.field("seq").unwrap().unwrap(), ValueRef::Int(1)));
        let he = pack.get("s_langs", "he").unwrap().unwrap();
        let ValueRef::Str(text) = he.field("json").unwrap().unwrap() else { panic!("json is no text") };
        assert_eq!(serde_json::from_str::<Json>(text).unwrap(), doc["langs"]["he"]);
        // Text is kept byte for byte: no Unicode normalization.
        assert!(text.contains("👋🏽") && pack.get("s_langs", "vi").unwrap().is_some());
        let vi = pack.get("s_langs", "vi").unwrap().unwrap();
        assert!(matches!(vi.field("json").unwrap().unwrap(), ValueRef::Str(s) if s.contains("e\u{301}")));
    }

    #[test]
    fn a_document_that_is_no_object_or_has_odd_parts_is_refused() {
        assert!(split(&SAMPLE, json!([1])).is_err());
        assert!(split(&SAMPLE, json!({"langs": "x"})).unwrap_err().contains("langs"));
        assert!(split(&SAMPLE, json!({"langs": {"": {}}})).unwrap_err().contains("empty key"));
        let (head, tables) = split(&SAMPLE, json!({"format": 1})).unwrap();
        assert!(tables.is_empty());
        assert_eq!(head.fields[0].1, json!([]));
    }

    /// The agent's two files read back from a pack exactly as they are.
    #[test]
    fn the_agents_files_read_back_as_they_are() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data");
        let mut input = PackInput::new();
        add_tables(&mut input, &data).unwrap();
        let bytes = build(&input).unwrap();
        let pack = Frozen::open(Arc::from(bytes), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        for doc in &DOCS {
            let file: Json = serde_json::from_slice(&read_gz(&data.join(doc.file)).unwrap()).unwrap();
            assert_eq!(read_back(&pack, doc.name), file, "{}", doc.name);
        }
        assert_eq!(pack.table("call_locale").unwrap().len(), 63);
        assert!(pack.table("regions").unwrap().len() >= 74);
    }
}
