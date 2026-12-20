// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The frozen data pack Bageo reads its call data from (cretula `.vpk`):
//! what goes into it and how it is built. Compiled with the `vpk` feature
//! only. The agent builds its built-in pack (bageo-core.vpk) in its
//! `build.rs` with [build]; `packs build-vpk` makes the same file with the
//! same function.
//!
//! Only cretula's plain build is used: no proof section, nothing compressed,
//! no cold blocks, no bundles, two-letter tables, digit tries, pools or
//! groups ([profile]). A table is rows, each an id and named fields; Bageo
//! reads a row with `Frozen::get(table, id)` or walks the rows in order.
//!
//! Tables (docs/PACK_SCHEMA.md):
//! - `words`: one row per word list of the agent, id `<module>/<NAME>`,
//!   fields `type` (the Rust type of the list as the code declares it) and
//!   `value` (the list: the same structure, order, repeats and text as in the
//!   code). The source is `crates/agent/data/words/<module>.json`
//!   ([load_words]).
//! - `prompts`: one row per prompt text, id `<language>/<key>`, fields `text`
//!   (the text, its lines joined with a line break) and `locked` (only a new
//!   Bageo changes it, never a download). The source is
//!   `crates/agent/data/prompts/<language>.json` ([load_prompts]), read by
//!   [crate::prompts::parse_book_file].
//!
//! - `opencc`: one row per OpenCC dictionary file, id the file name, field
//!   `body` (the file's text as it is). The source is
//!   `crates/agent/data/opencc` ([load_opencc], the seven files by name).
//! - `errand_items`, `errand_actions`, `errand_kinds`: the errand checklist
//!   specs ([errands]), from `crates/agent/data/errands`. Not in the download.
//! - The region data and the call wording of the other languages
//!   ([call_data]: `regions`, `places`, `bubbles`, `countries`, `call_locale`,
//!   ... and their heads in `heads`), from the agent's `data/packs`.
//! - `scam_*`: the scam database bundle ([scams]), read from
//!   `crates/agent/data/packs/bageo-scams.json.gz`.
//!
//! The built-in pack is [core_input] with each step's tables added, then
//! [build]. The data pack download (bageo-update.vpk, `packs
//! build-update-vpk`) is [update::update_input], built the same way.

pub mod call_data;
pub mod errands;
pub mod scams;
pub mod update;

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use cretula::build::{build_pack, DumpSource, FreezeProfile};
use cretula::ce::Value;
use cretula::record::Field;
use cretula::vtx::{Dump, Record};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::Value as Json;

mod opencc;
pub use opencc::{load_opencc, opencc_rows, OpenCcFile, OPENCC_FILES, OPENCC_TABLE};

/// The table of word lists.
pub const WORDS_TABLE: &str = "words";
/// The table of prompt texts.
pub const PROMPTS_TABLE: &str = "prompts";
/// The built-in pack's file name.
pub const CORE_FILE: &str = "bageo-core.vpk";
/// The one partition every row is in (there are no cold blocks).
const SCOPE: &str = "core";
/// A words file larger than this is refused.
pub const MAX_WORDS_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// The key cretula requires on a map inside a list; a words file may not use it.
const ELEMENT_KEY: &str = "_k";

/// One row: its id and its fields, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    pub fields: Vec<(String, Json)>,
}

/// What goes into a pack: tables by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PackInput {
    tables: BTreeMap<String, Vec<Row>>,
}

impl PackInput {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `rows` as table `name`. A table added twice, or a row id used
    /// twice in it, is an error.
    pub fn add_table(&mut self, name: &str, rows: Vec<Row>) -> Result<(), String> {
        if self.tables.contains_key(name) {
            return Err(format!("table {name}: added twice"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for r in &rows {
            if !ids.insert(r.id.as_str()) {
                return Err(format!("table {name}: row {} twice", r.id));
            }
        }
        self.tables.insert(name.to_string(), rows);
        Ok(())
    }

    /// The tables, by name.
    pub fn tables(&self) -> impl Iterator<Item = (&str, &[Row])> {
        self.tables.iter().map(|(n, r)| (n.as_str(), r.as_slice()))
    }
}

/// One word list of `data/words/<module>.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct WordList {
    pub module: String,
    pub name: String,
    /// The Rust type of the list, as the code declares it (`&[&str]`).
    pub ty: String,
    pub value: Json,
}

impl WordList {
    /// Its row id in the `words` table.
    pub fn key(&self) -> String {
        format!("{}/{}", self.module, self.name)
    }
}

fn is_module_name(s: &str) -> bool {
    s.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && s.len() <= 64
}

fn is_const_name(s: &str) -> bool {
    s.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
        && s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        && s.len() <= 128
}

/// The words files in `dir`: `<module>.json` directly in it, by name. Any
/// other file or folder there is left alone (not read).
pub fn words_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(module) = name.strip_suffix(".json") else { continue };
        if !is_module_name(module) {
            continue;
        }
        let ft = entry.file_type().map_err(|e| format!("{name}: {e}"))?;
        if ft.is_file() {
            out.push(entry.path());
        }
    }
    out.sort();
    Ok(out)
}

/// Every word list in `dir` ([words_files]), files in name order, lists in
/// name order within a file.
pub fn load_words(dir: &Path) -> Result<Vec<WordList>, String> {
    let mut out = Vec::new();
    for path in words_files(dir)? {
        let shown = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let len = fs::metadata(&path).map_err(|e| format!("{shown}: {e}"))?.len();
        if len > MAX_WORDS_FILE_BYTES {
            return Err(format!("{shown}: {len} bytes, more than {MAX_WORDS_FILE_BYTES}"));
        }
        let bytes = fs::read(&path).map_err(|e| format!("{shown}: {e}"))?;
        let module = shown.trim_end_matches(".json");
        out.extend(parse_words_file(module, &bytes).map_err(|e| format!("{shown}: {e}"))?);
    }
    Ok(out)
}

/// Reads one words file: UTF-8 without a byte-order mark, LF line ends, a
/// JSON object `{"<NAME>": {"type": "<Rust type>", "value": <list>}}`.
pub fn parse_words_file(module: &str, bytes: &[u8]) -> Result<Vec<WordList>, String> {
    if !is_module_name(module) {
        return Err(format!("module name {module:?}: lower-case letters, digits and _ only"));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err("starts with a byte-order mark; save as UTF-8 without one".into());
    }
    if bytes.contains(&b'\r') {
        return Err("has CR line ends; use LF".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "not UTF-8".to_string())?;
    let root: Json = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let obj = root.as_object().ok_or("not a JSON object")?;
    let mut out = Vec::with_capacity(obj.len());
    for (name, entry) in obj {
        if !is_const_name(name) {
            return Err(format!("{name:?}: a list name is upper-case letters, digits and _"));
        }
        let e = entry.as_object().ok_or_else(|| format!("{name}: not an object with \"type\" and \"value\""))?;
        if let Some(k) = e.keys().find(|k| !matches!(k.as_str(), "type" | "value")) {
            return Err(format!("{name}: field {k:?} is not part of this format"));
        }
        let ty = e.get("type").and_then(Json::as_str).filter(|t| !t.trim().is_empty()).ok_or_else(|| format!("{name}: no \"type\""))?;
        let value = e.get("value").ok_or_else(|| format!("{name}: no \"value\""))?;
        to_value(value).map_err(|err| format!("{name}: {err}"))?;
        out.push(WordList { module: module.to_string(), name: name.clone(), ty: ty.to_string(), value: value.clone() });
    }
    Ok(out)
}

/// The `words` table's rows for `words`.
pub fn words_rows(words: &[WordList]) -> Vec<Row> {
    words
        .iter()
        .map(|w| Row { id: w.key(), fields: vec![("type".to_string(), Json::String(w.ty.clone())), ("value".to_string(), w.value.clone())] })
        .collect()
}

/// One prompt text of `data/prompts/<language>.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct PromptRow {
    pub lang: String,
    pub key: String,
    /// The text, its lines joined with a line break.
    pub text: String,
    pub locked: bool,
}

impl PromptRow {
    /// Its row id in the `prompts` table.
    pub fn id(&self) -> String {
        format!("{}/{}", self.lang, self.key)
    }
}

/// A prompt file's language: `en`, `zh-TW` (letters, digits and `-`, a
/// lower-case letter first).
fn is_lang_name(s: &str) -> bool {
    s.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !s.ends_with('-')
        && s.len() <= 16
}

/// The prompt files in `dir`: `<language>.json` directly in it, by name. Any
/// other file or folder there is left alone (not read).
pub fn prompt_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut out = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(lang) = name.strip_suffix(".json") else { continue };
        if !is_lang_name(lang) {
            continue;
        }
        let ft = entry.file_type().map_err(|e| format!("{name}: {e}"))?;
        if ft.is_file() {
            out.push(entry.path());
        }
    }
    out.sort();
    Ok(out)
}

/// Every prompt text in `dir` ([prompt_files]), each file read by
/// [crate::prompts::parse_book_file]: languages in file name order, keys in
/// name order within a language.
pub fn load_prompts(dir: &Path) -> Result<Vec<PromptRow>, String> {
    let mut out = Vec::new();
    for path in prompt_files(dir)? {
        let shown = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        let len = fs::metadata(&path).map_err(|e| format!("{shown}: {e}"))?.len();
        if len > MAX_WORDS_FILE_BYTES {
            return Err(format!("{shown}: {len} bytes, more than {MAX_WORDS_FILE_BYTES}"));
        }
        let text = fs::read_to_string(&path).map_err(|e| format!("{shown}: {e}"))?;
        let lang = shown.trim_end_matches(".json");
        let file = crate::prompts::parse_book_file(lang, &text).map_err(|e| format!("{shown}: {e}"))?;
        for (key, text) in file.texts {
            let locked = file.locked.contains(&key);
            out.push(PromptRow { lang: lang.to_string(), key, text, locked });
        }
    }
    Ok(out)
}

/// The `prompts` table's rows for `prompts`.
pub fn prompts_rows(prompts: &[PromptRow]) -> Vec<Row> {
    prompts
        .iter()
        .map(|p| Row { id: p.id(), fields: vec![("text".to_string(), Json::String(p.text.clone())), ("locked".to_string(), Json::Bool(p.locked))] })
        .collect()
}

/// The build settings: plain and reproducible (the same input always gives
/// the same bytes).
pub fn profile() -> FreezeProfile {
    let mut p = FreezeProfile::default();
    p.generation = 1;
    p.proof = false;
    p.compress_cold = false;
    p.compress_hot = false;
    p.partition_field = String::new();
    p.cold.clear();
    p.drop_tables.clear();
    p.id_prefixes.clear();
    p.drop_fields.clear();
    p.bundles.clear();
    p.letters.clear();
    p.pools.clear();
    p.tries.clear();
    p.groups.clear();
    p
}

/// A JSON value as cretula stores it. A map inside a list gets the element
/// key cretula requires (`_k`, numbered from 1 in list order); readers skip it.
pub fn to_value(json: &Json) -> Result<Value, String> {
    to_value_at(json, 0)
}

fn to_value_at(json: &Json, depth: usize) -> Result<Value, String> {
    if depth > 32 {
        return Err("nested deeper than 32".into());
    }
    Ok(match json {
        Json::Null => Value::Null,
        Json::Bool(b) => Value::Bool(*b),
        Json::Number(n) => match n.as_i64() {
            Some(i) => Value::Int(i),
            None => Value::Num(n.to_string()),
        },
        Json::String(s) => Value::Str(s.clone()),
        Json::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let v = to_value_at(item, depth + 1)?;
                out.push(match v {
                    Value::Map(mut pairs) => {
                        pairs.insert(0, (ELEMENT_KEY.to_string(), Value::Str(format!("{:012x}-{}", 0, i + 1))));
                        Value::Map(pairs)
                    }
                    other => other,
                });
            }
            Value::List(out)
        }
        Json::Object(map) => {
            let mut pairs = Vec::with_capacity(map.len());
            for (k, v) in map {
                if k == ELEMENT_KEY {
                    return Err(format!("the key {ELEMENT_KEY:?} is reserved"));
                }
                pairs.push((k.clone(), to_value_at(v, depth + 1)?));
            }
            Value::Map(pairs)
        }
    })
}

/// Builds a pack of `input`'s tables ([profile]).
pub fn build(input: &PackInput) -> Result<Vec<u8>, String> {
    let mut src = DumpSource::new();
    for (table, rows) in input.tables() {
        let mut records = Vec::with_capacity(rows.len());
        for r in rows {
            let mut fields = Vec::with_capacity(r.fields.len());
            for (name, json) in &r.fields {
                let value = to_value(json).map_err(|e| format!("{table}/{}: {name}: {e}", r.id))?;
                fields.push(Field { name: name.clone(), nonce: [0; 16], value });
            }
            records.push(Record::Live { id: r.id.clone(), fields });
        }
        src.add_dump(Dump { table: table.to_string(), scope: SCOPE.to_string(), records }).map_err(|e| format!("table {table}: {e}"))?;
    }
    build_pack(&src, &profile()).map_err(|e| format!("cretula: {e}"))
}

/// A pack holding the `words` table of `words`.
pub fn build_words(words: &[WordList]) -> Result<Vec<u8>, String> {
    let mut input = PackInput::new();
    input.add_table(WORDS_TABLE, words_rows(words))?;
    build(&input)
}

/// A pack of the `words` table of `words` and the `prompts` table of
/// `prompts` only.
pub fn build_core(words: &[WordList], prompts: &[PromptRow]) -> Result<Vec<u8>, String> {
    build_core_with(words, prompts, &[])
}

/// [build_core] with the `opencc` table of `opencc` (none when it is empty).
pub fn build_core_with(words: &[WordList], prompts: &[PromptRow], opencc: &[OpenCcFile]) -> Result<Vec<u8>, String> {
    build(&core_input(words, prompts, opencc)?)
}

/// What the built-in pack (bageo-core.vpk) starts from: the `words` table of
/// `words`, the `prompts` table of `prompts` and the `opencc` table of
/// `opencc` (none when it is empty). The agent's build script and `packs
/// build-vpk` add the other tables to it ([call_data::add_tables],
/// [scams::add_tables], [errands::add_tables]) and [build] it.
pub fn core_input(words: &[WordList], prompts: &[PromptRow], opencc: &[OpenCcFile]) -> Result<PackInput, String> {
    let mut input = PackInput::new();
    input.add_table(WORDS_TABLE, words_rows(words))?;
    input.add_table(PROMPTS_TABLE, prompts_rows(prompts))?;
    if !opencc.is_empty() {
        input.add_table(OPENCC_TABLE, opencc_rows(opencc))?;
    }
    Ok(input)
}

/// `bytes` gzip-compressed, the same way every time (no file name or time in
/// the header).
pub fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::with_capacity(bytes.len() / 2), Compression::best());
    gz.write_all(bytes).expect("writing to memory");
    gz.finish().expect("writing to memory")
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

    fn sample() -> Vec<WordList> {
        let file = r#"{
  "ODD_TEXT": {
    "type": "&[&str]",
    "value": [" a ", "a", "a", "", "ｂ", "e\u0301", "é", "שלום עולם", "مرحبا", "👍🏽", "👨‍👩‍👧", "\u200b", "ສະບາຍດີ", "សួស្តី", "မင်္ဂလာပါ", "नमस्ते", "আমি", "สวัสดี", "Ελλάδα", "привет", "Xin chào", "你好", "妳好", "こんにちは", "안녕"]
  },
  "PAIRS": {
    "type": "&[(&str, &[&str])]",
    "value": [["zh", ["掰掰", "拜拜"]], ["en", []], ["id", ["sampai jumpa"]]]
  },
  "ROWS": {
    "type": "&[Row]",
    "value": [{"word": "x", "weight": 2, "ratio": 0.5, "on": true}, {"word": "y", "weight": -3, "ratio": 1e300, "on": false}]
  }
}
"#;
        parse_words_file("sample", file.as_bytes()).unwrap()
    }

    #[test]
    fn the_profile_is_the_plain_one() {
        let p = profile();
        assert!(!p.proof && !p.compress_cold && !p.compress_hot);
        assert!(p.cold.is_empty() && p.bundles.is_empty() && p.letters.is_empty());
        assert!(p.pools.is_empty() && p.tries.is_empty() && p.groups.is_empty());
        assert!(p.drop_tables.is_empty() && p.drop_fields.is_empty() && p.id_prefixes.is_empty());
    }

    #[test]
    fn the_same_words_build_the_same_bytes() {
        let w = sample();
        let a = build_words(&w).unwrap();
        let b = build_words(&w).unwrap();
        assert_eq!(a, b);
        assert_eq!(gzip(&a), gzip(&b));
        let mut rev = w.clone();
        rev.reverse();
        assert_eq!(build_words(&rev).unwrap(), a, "rows are stored by id, not by input order");
    }

    #[test]
    fn a_pack_reads_back_every_list_as_written() {
        let w = sample();
        let bytes = build_words(&w).unwrap();
        let pack = Frozen::open(Arc::from(bytes), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        assert_eq!(pack.table(WORDS_TABLE).unwrap().len(), w.len());
        for list in &w {
            let row = pack.get(WORDS_TABLE, &list.key()).unwrap().unwrap();
            let ty = row.field("type").unwrap().unwrap();
            assert!(matches!(ty, ValueRef::Str(t) if t == list.ty), "{}", list.key());
            let value = row.field("value").unwrap().unwrap();
            assert_eq!(back(value), list.value, "{}", list.key());
        }
        // Text is kept byte for byte: spaces at the ends, repeats, order,
        // combining marks, right-to-left, emoji sequences, zero-width space.
        let row = pack.get(WORDS_TABLE, "sample/ODD_TEXT").unwrap().unwrap();
        let ValueRef::List(l) = row.field("value").unwrap().unwrap() else { panic!() };
        let got: Vec<&str> = l.iter().map(|x| match x.unwrap() { ValueRef::Str(s) => s, _ => panic!() }).collect();
        assert_eq!(&got[..6], &[" a ", "a", "a", "", "ｂ", "e\u{301}"]);
        assert_ne!(got[5], got[6], "no Unicode normalization");
        assert!(pack.get(WORDS_TABLE, "sample/NOT_THERE").unwrap().is_none());
    }

    #[test]
    fn a_damaged_pack_does_not_open() {
        let mut bytes = build_words(&sample()).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0x55;
        assert!(Frozen::open(Arc::from(bytes), OpenCheck::Full).is_err());
    }

    #[test]
    fn words_files_are_strict() {
        let ok = br#"{"A": {"type": "&[&str]", "value": ["x"]}}"#;
        assert_eq!(parse_words_file("m", ok).unwrap()[0].key(), "m/A");
        let mut bom = vec![0xEF, 0xBB, 0xBF];
        bom.extend_from_slice(ok);
        assert!(parse_words_file("m", &bom).unwrap_err().contains("byte-order mark"));
        assert!(parse_words_file("m", b"{\"A\": {\"type\": \"&[&str]\",\r\n \"value\": []}}").unwrap_err().contains("CR"));
        assert!(parse_words_file("M", ok).is_err());
        assert!(parse_words_file("m", br#"{"a": {"type": "&[&str]", "value": []}}"#).is_err());
        assert!(parse_words_file("m", br#"{"A": {"type": "&[&str]", "value": [], "note": 1}}"#).is_err());
        assert!(parse_words_file("m", br#"{"A": {"value": []}}"#).is_err());
        assert!(parse_words_file("m", br#"{"A": {"type": "&[&str]"}}"#).is_err());
        assert!(parse_words_file("m", br#"{"A": {"type": "&[X]", "value": [{"_k": "x"}]}}"#).is_err());
        assert!(parse_words_file("m", b"[1]").is_err());
    }

    #[test]
    fn only_module_files_in_the_folder_are_read() {
        let dir = std::env::temp_dir().join(format!("bageo-vpk-words-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("nested.json")).unwrap();
        fs::write(dir.join("alpha.json"), br#"{"A": {"type": "&[&str]", "value": ["x"]}}"#).unwrap();
        fs::write(dir.join("beta_2.json"), br#"{"B": {"type": "&[&str]", "value": []}}"#).unwrap();
        for junk in [".alpha.json.swp", "alpha.json~", "Gamma.json", "notes.txt", "alpha.tmp"] {
            fs::write(dir.join(junk), b"not json").unwrap();
        }
        let names: Vec<String> = words_files(&dir).unwrap().iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["alpha.json", "beta_2.json"]);
        let keys: Vec<String> = load_words(&dir).unwrap().iter().map(WordList::key).collect();
        assert_eq!(keys, ["alpha/A", "beta_2/B"]);
        let _ = fs::remove_dir_all(&dir);
    }

    fn sample_prompts() -> Vec<PromptRow> {
        let row = |lang: &str, key: &str, text: &str, locked: bool| PromptRow { lang: lang.into(), key: key.into(), text: text.into(), locked };
        vec![
            row("en", "guard", "Never say you are human.", true),
            row("en", "read_line", "Read this line exactly: \"{line}\"", false),
            row("zh-TW", "kick_open_abroad", "，這通電話是從國外打來的", false),
            row("ja", "many", "\n[見出し] 一行目\n二行目\n", false),
            row("ko", "space", " 앞뒤 공백 ", true),
        ]
    }

    #[test]
    fn prompt_texts_read_back_with_their_locked_mark() {
        let p = sample_prompts();
        let bytes = build_core(&sample(), &p).unwrap();
        let pack = Frozen::open(Arc::from(bytes.clone()), OpenCheck::Full).unwrap();
        pack.selftest().unwrap();
        assert_eq!(pack.table(PROMPTS_TABLE).unwrap().len(), p.len());
        assert_eq!(pack.table(WORDS_TABLE).unwrap().len(), sample().len());
        for t in &p {
            let row = pack.get(PROMPTS_TABLE, &t.id()).unwrap().unwrap();
            assert!(matches!(row.field("text").unwrap().unwrap(), ValueRef::Str(s) if s.as_bytes() == t.text.as_bytes()), "{}", t.id());
            assert!(matches!(row.field("locked").unwrap().unwrap(), ValueRef::Bool(b) if b == t.locked), "{}", t.id());
        }
        assert!(pack.get(PROMPTS_TABLE, "en/not_there").unwrap().is_none());
        // Stored by id: the order the rows come in does not change a byte.
        let mut rev = p.clone();
        rev.reverse();
        assert_eq!(build_core(&sample(), &rev).unwrap(), bytes);
        // Only the locked mark flipped: another pack.
        let mut flipped = p.clone();
        flipped[1].locked = true;
        assert_ne!(build_core(&sample(), &flipped).unwrap(), bytes);
    }

    #[test]
    fn only_language_files_in_the_prompts_folder_are_read() {
        let dir = std::env::temp_dir().join(format!("bageo-vpk-prompts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("de.json")).unwrap();
        fs::write(dir.join("en.json"), br#"{"format": 1, "lang": "en", "locked": ["b"], "texts": {"a": "x", "b": ["1", "2"]}}"#).unwrap();
        fs::write(dir.join("zh-TW.json"), "{\r\n\"format\": 1, \"lang\": \"zh-TW\", \"texts\": {\"a\": \"好\"}}\r\n").unwrap();
        for junk in [".en.json.swp", "en.json~", "Fr.json", "notes.txt", "-x.json", "x-.json"] {
            fs::write(dir.join(junk), b"not json").unwrap();
        }
        let rows = load_prompts(&dir).unwrap();
        let ids: Vec<(String, bool)> = rows.iter().map(|r| (r.id(), r.locked)).collect();
        assert_eq!(ids, [("en/a".to_string(), false), ("en/b".to_string(), true), ("zh-TW/a".to_string(), false)]);
        assert_eq!(rows[1].text, "1\n2");
        fs::write(dir.join("ko.json"), br#"{"format": 1, "lang": "ja", "texts": {"a": "x"}}"#).unwrap();
        assert!(load_prompts(&dir).unwrap_err().contains("ko.json"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// The agent's prompt files read into the same texts and locked marks as
    /// the tool's compiled-in copy.
    #[cfg(feature = "builtin-prompts")]
    #[test]
    fn the_agents_prompt_files_load_as_the_builtin_book() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/prompts");
        let rows = load_prompts(&dir).unwrap();
        let book = crate::prompts::builtin_book();
        assert!(book.errors.is_empty(), "{:?}", book.errors);
        assert_eq!(rows.len(), book.langs.values().map(|f| f.texts.len()).sum::<usize>());
        for r in &rows {
            assert_eq!(book.text(&r.lang, &r.key).map(str::as_bytes), Some(r.text.as_bytes()), "{}", r.id());
            assert_eq!(book.locked(&r.lang, &r.key), r.locked, "{}", r.id());
        }
        let words = load_words(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/words")).unwrap();
        let a = build_core(&words, &rows).unwrap();
        assert_eq!(build_core(&words, &rows).unwrap(), a);
    }

    #[test]
    fn tables_and_rows_are_not_doubled() {
        let mut input = PackInput::new();
        input.add_table("t", vec![Row { id: "a".into(), fields: vec![] }]).unwrap();
        assert!(input.add_table("t", vec![]).is_err());
        let row = Row { id: "a".into(), fields: vec![] };
        assert!(input.add_table("u", vec![row.clone(), row]).is_err());
    }
}
