// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The errand checklist tables of the built-in pack (`bageo-core.vpk`):
//! - [ITEMS_TABLE]: one row per item id (`type`, `share`, `model`) and a head
//!   row [crate::errand_spec::ITEMS_HEAD] (`schema`, `version`);
//! - [ACTIONS_TABLE]: one row per action template, `schema` and `json` (the
//!   action file);
//! - [KINDS_TABLE]: one row per place kind file, `schema` and `json`.
//!
//! Not in the download pack. The tables change with the code that reads them,
//! the same way word lists and OpenCC dictionaries do. A file that does not
//! check fails the build.

use std::path::Path;

use serde_json::Value as Json;

use super::{PackInput, Row};
use crate::errand_spec::{self, SpecTree, ITEMS_HEAD};

pub use crate::errand_spec::{ACTIONS_TABLE, ITEMS_TABLE, KINDS_TABLE};

/// Reads `dir` (`data/errands`), checks it, and adds the three tables.
/// An error fails the build.
pub fn add_tables(input: &mut PackInput, dir: &Path) -> Result<(), String> {
    let tree = errand_spec::load_dir(dir)?;
    input.add_table(ITEMS_TABLE, item_rows(&tree))?;
    input.add_table(ACTIONS_TABLE, file_rows(&tree.actions, tree.schema)?)?;
    input.add_table(KINDS_TABLE, file_rows(&tree.kinds, tree.schema)?)?;
    Ok(())
}

fn item_rows(tree: &SpecTree) -> Vec<Row> {
    let mut rows = Vec::with_capacity(tree.items.len() + 1);
    rows.push(Row {
        id: ITEMS_HEAD.to_string(),
        fields: vec![
            ("schema".to_string(), Json::from(tree.schema)),
            ("version".to_string(), Json::from(tree.version)),
        ],
    });
    for id in errand_spec::ITEM_IDS {
        let def = &tree.items[*id];
        rows.push(Row {
            id: (*id).to_string(),
            fields: vec![
                ("type".to_string(), Json::String(def.ty.clone())),
                ("share".to_string(), Json::String(def.share.clone())),
                ("model".to_string(), Json::String(def.model.clone())),
            ],
        });
    }
    rows
}

fn file_rows(files: &std::collections::BTreeMap<String, Json>, schema: u32) -> Result<Vec<Row>, String> {
    let mut rows = Vec::with_capacity(files.len());
    for (id, value) in files {
        let json = serde_json::to_string(value).map_err(|e| format!("{id}: {e}"))?;
        rows.push(Row {
            id: id.clone(),
            fields: vec![("schema".to_string(), Json::from(schema)), ("json".to_string(), Json::String(json))],
        });
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errand_spec::{self, ITEMS_HEAD};
    use crate::vpk::{build, gzip};
    use cretula::frozen::pack::{Frozen, OpenCheck, ValueRef};
    use std::path::PathBuf;
    use std::sync::Arc;

    fn data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data")
    }

    fn errand_input() -> PackInput {
        let mut input = PackInput::new();
        add_tables(&mut input, &data().join("errands")).unwrap();
        input
    }

    #[test]
    fn the_tables_build_and_read_back() {
        let input = errand_input();
        let mut names: Vec<&str> = input.tables().map(|(n, _)| n).collect();
        names.sort_unstable();
        assert_eq!(names, [ACTIONS_TABLE, ITEMS_TABLE, KINDS_TABLE]);
        let pack = Frozen::open(Arc::from(build(&input).unwrap()), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        let head = pack.get(ITEMS_TABLE, ITEMS_HEAD).unwrap().unwrap();
        assert!(matches!(head.field("schema").unwrap().unwrap(), ValueRef::Int(i) if i == 1));
        assert!(matches!(head.field("version").unwrap().unwrap(), ValueRef::Int(i) if i == 2026122001));
        let time = pack.get(ITEMS_TABLE, "time").unwrap().unwrap();
        assert!(matches!(time.field("type").unwrap().unwrap(), ValueRef::Str("datetime")));
        assert!(matches!(time.field("share").unwrap().unwrap(), ValueRef::Str("normal")));
        let address = pack.get(ITEMS_TABLE, "address").unwrap().unwrap();
        assert!(matches!(address.field("share").unwrap().unwrap(), ValueRef::Str("each_time")));
        let book = pack.get(ACTIONS_TABLE, "book").unwrap().unwrap();
        let ValueRef::Str(json) = book.field("json").unwrap().unwrap() else { panic!("book json") };
        let v: serde_json::Value = serde_json::from_str(json).unwrap();
        assert_eq!(v["action"], "book");
        assert!(pack.get(KINDS_TABLE, "restaurant").unwrap().is_some());
        assert!(pack.get(KINDS_TABLE, "clinic").unwrap().is_none());
        assert_eq!(pack.table(ITEMS_TABLE).unwrap().len(), errand_spec::ITEM_IDS.len() + 1);
    }

    #[test]
    fn a_missing_directory_fails_the_build() {
        let err = add_tables(&mut PackInput::new(), Path::new("no-such-errands")).unwrap_err();
        assert!(err.contains("errands"), "{err}");
    }

    /// Gzip size of the built-in pack with and without the three tables.
    /// Printed for the size report; the assert only checks the pack still opens.
    #[test]
    fn errand_tables_gzip_delta() {
        let before = gzip(&build(&core(false)).unwrap());
        let after_pack = build(&core(true)).unwrap();
        let after = gzip(&after_pack);
        let pack = Frozen::open(Arc::from(after_pack), OpenCheck::Full).unwrap();
        assert!(pack.table(ITEMS_TABLE).is_some());
        println!("errand_gzip before={} after={} delta={}", before.len(), after.len(), after.len() as i64 - before.len() as i64);
        assert!(after.len() > before.len());
    }

    fn core(errands: bool) -> PackInput {
        let data = data();
        let words = crate::vpk::load_words(&data.join("words")).unwrap();
        let prompts = crate::vpk::load_prompts(&data.join("prompts")).unwrap();
        let opencc = crate::vpk::load_opencc(&data.join("opencc")).unwrap();
        let mut input = crate::vpk::core_input(&words, &prompts, &opencc).unwrap();
        crate::vpk::call_data::add_tables(&mut input, &data).unwrap();
        let scams = crate::vpk::scams::load(&data.join("packs/bageo-scams.json.gz")).unwrap();
        crate::vpk::scams::add_tables(&mut input, &scams).unwrap();
        if errands {
            add_tables(&mut input, &data.join("errands")).unwrap();
        }
        input
    }
}
