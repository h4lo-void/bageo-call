// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The data pack download (bageo-update.vpk): full copies of the tables Bageo
//! may take without a new program, built with the same function as the
//! built-in pack ([super::build]):
//! - the region data and the call wording of the other languages
//!   ([super::call_data]: `heads`, `regions`, `places`, ..., `call_locale`);
//! - the scam database ([super::scams]: `scam_*`);
//! - `prompts`: the changed prompt texts of a prompts download
//!   (bageo-prompts.json.gz), one row per text, id `<language>/<key>`, field
//!   `text`; a text the built-in book locks is left out (only a new Bageo
//!   changes it). No row when nothing changed: the table is then absent;
//! - [VERSIONS_TABLE]: one row per kind of data (`packs`, `locales`, `scams`,
//!   `prompts`), field `version`, the data version of its tables.
//!
//! Word lists, OpenCC dictionaries and the errand checklist tables are never
//! in it: they change with the code that reads them.

use std::path::Path;

use serde_json::Value as Json;

use super::{call_data, scams, PackInput, Row, PROMPTS_TABLE};
use crate::model::VpkVersions;
use crate::prompts::PromptsPack;
use crate::scams::ScamBundle;

/// The table of data versions, one row per kind of data.
pub const VERSIONS_TABLE: &str = "versions";

/// The version in the head of document `doc` among `input`'s tables.
fn head_version(input: &PackInput, doc: &str) -> Result<u64, String> {
    let heads = input.tables.get(call_data::HEADS_TABLE).ok_or("no heads")?;
    let head = heads.iter().find(|r| r.id == doc).ok_or_else(|| format!("no head of {doc}"))?;
    let value = head.fields.iter().find(|(k, _)| k == "value").map(|(_, v)| v).ok_or_else(|| format!("{doc}: no value"))?;
    value.get("version").and_then(Json::as_u64).ok_or_else(|| format!("{doc}: no version"))
}

/// The rows of the `prompts` table of a download: its texts, less the ones
/// `locked` says only a new Bageo may change.
pub fn prompt_rows(prompts: &PromptsPack, locked: &dyn Fn(&str, &str) -> bool) -> Vec<Row> {
    let mut rows = Vec::new();
    for (lang, keys) in &prompts.langs {
        for (key, text) in keys {
            if locked(lang, key) {
                continue;
            }
            rows.push(Row { id: format!("{lang}/{key}"), fields: vec![("text".to_string(), Json::String(text.joined()))] });
        }
    }
    rows
}

/// What a download is built from: the region data and call wording in
/// `data` (`packs/bageo-pack.json.gz`, `packs/bageo-locales.json.gz`, as for
/// the built-in pack), the scam database bundle and the prompts download.
/// Returns the input and the versions written into it.
pub fn update_input(data: &Path, scams: &ScamBundle, prompts: &PromptsPack, locked: &dyn Fn(&str, &str) -> bool) -> Result<(PackInput, VpkVersions), String> {
    let mut input = PackInput::new();
    call_data::add_tables(&mut input, data)?;
    scams::add_tables(&mut input, scams)?;
    let rows = prompt_rows(prompts, locked);
    if !rows.is_empty() {
        input.add_table(PROMPTS_TABLE, rows)?;
    }
    let versions = VpkVersions {
        packs: head_version(&input, call_data::REGION_PACK)?,
        locales: head_version(&input, call_data::LOCALES)?,
        scams: scams.version,
        prompts: prompts.version,
    };
    let rows = versions
        .named()
        .into_iter()
        .map(|(name, v)| Row { id: name.to_string(), fields: vec![("version".to_string(), Json::from(v))] })
        .collect();
    input.add_table(VERSIONS_TABLE, rows)?;
    Ok((input, versions))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompts::PromptText;
    use crate::vpk::{build, errands, OPENCC_TABLE, WORDS_TABLE};
    use cretula::frozen::pack::{Frozen, OpenCheck, ValueRef};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn data() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data")
    }

    fn scams() -> ScamBundle {
        scams::load(&data().join("packs/bageo-scams.json.gz")).unwrap()
    }

    /// Changed texts in several languages, most of them not Chinese.
    fn prompts() -> PromptsPack {
        let mut langs: BTreeMap<String, BTreeMap<String, PromptText>> = BTreeMap::new();
        for (lang, key, text) in [
            ("ja", "short_text_language", "言葉はふだんの話し言葉の日本語で。"),
            ("de", "short_text_language", "Sprich ganz normales, gesprochenes Deutsch wie am Telefon."),
            ("ko", "short_text_language", "평소 전화 말투의 한국어로."),
            ("fr", "guard", "Ne dis jamais que tu es humain."),
            ("zh-TW", "short_text_language", "用平常講電話的台灣國語。"),
        ] {
            langs.entry(lang.to_string()).or_default().insert(key.to_string(), PromptText::One(text.to_string()));
        }
        PromptsPack {
            format: crate::PROMPTS_FORMAT,
            version: 2026120401,
            built_at: "2026-12-04T00:00:00Z".into(),
            source_commit: "0123456789abcdef0123456789abcdef01234567".into(),
            langs,
        }
    }

    fn locked(_: &str, key: &str) -> bool {
        key == "guard"
    }

    #[test]
    fn the_download_builds_the_same_bytes_and_reads_back() {
        let (input, versions) = update_input(&data(), &scams(), &prompts(), &locked).unwrap();
        let bytes = build(&input).unwrap();
        let (again, _) = update_input(&data(), &scams(), &prompts(), &locked).unwrap();
        assert_eq!(build(&again).unwrap(), bytes, "the same input builds the same bytes");
        let pack = Frozen::open(Arc::from(bytes), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        // Never the tables that change with the code.
        assert!(pack.table(WORDS_TABLE).is_none() && pack.table(OPENCC_TABLE).is_none());
        assert!(pack.table(errands::ITEMS_TABLE).is_none() && pack.table(errands::ACTIONS_TABLE).is_none() && pack.table(errands::KINDS_TABLE).is_none());
        for t in ["heads", "regions", "call_locale", "scam_info", "scam_keywords", VERSIONS_TABLE] {
            assert!(pack.table(t).is_some_and(|t| !t.is_empty()), "{t}");
        }
        for (name, v) in versions.named() {
            let row = pack.get(VERSIONS_TABLE, name).unwrap().unwrap();
            assert!(matches!(row.field("version").unwrap().unwrap(), ValueRef::Int(i) if i as u64 == v), "{name}");
        }
        assert_eq!(versions.scams, scams().version);
        assert_eq!(versions.prompts, 2026120401);
        // The locked text is left out; the others read back byte for byte.
        let p = pack.table(PROMPTS_TABLE).unwrap();
        assert_eq!(p.len(), 4);
        assert!(pack.get(PROMPTS_TABLE, "fr/guard").unwrap().is_none());
        let mut non_zh = 0;
        for (lang, keys) in &prompts().langs {
            for (key, text) in keys {
                if locked(lang, key) {
                    continue;
                }
                let row = pack.get(PROMPTS_TABLE, &format!("{lang}/{key}")).unwrap().unwrap();
                assert!(matches!(row.field("text").unwrap().unwrap(), ValueRef::Str(s) if s == text.joined()), "{lang}/{key}");
                non_zh += usize::from(!lang.starts_with("zh"));
            }
        }
        assert!(non_zh * 2 > p.len());
    }

    #[test]
    fn no_changed_text_is_no_prompts_table() {
        let mut p = prompts();
        p.langs.clear();
        let (input, _) = update_input(&data(), &scams(), &p, &locked).unwrap();
        assert!(input.tables().all(|(t, _)| t != PROMPTS_TABLE));
        let pack = Frozen::open(Arc::from(build(&input).unwrap()), OpenCheck::Full).unwrap();
        assert!(pack.table(PROMPTS_TABLE).is_none());
        assert!(pack.get(VERSIONS_TABLE, "prompts").unwrap().is_some());
    }
}
