// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The region data ([crate::packs_store]) and the call wording of the other
//! languages ([crate::locales_store]) as the built-in data pack holds them
//! ([crate::core_pack]): each of the two files a bageo-packs release makes
//! (`bageo-pack.json.gz`, `bageo-locales.json.gz`) split into tables by
//! `bageo_packs::vpk::call_data` when the program is built. [doc] puts one
//! back together: the same JSON value as the file, which the stores then
//! read and check the way they always did.
//!
//! A document's head is its row in table `heads`: `value` (its small fields:
//! format, version, dates, ...) and `sections` (`[field, table, "map" |
//! "list"]` for each large part). Each row of a part's table has `seq` (its
//! place in the file) and `json` (the entry as JSON text); a map's entry is
//! the row of its key.

use cretula::frozen::pack::{Frozen, RecordRef, ValueRef};
use serde_json::{Map, Number, Value};

/// The table of document heads (`bageo_packs::vpk::call_data::HEADS_TABLE`).
const HEADS_TABLE: &str = "heads";
/// The region data (`bageo_packs::vpk::call_data::REGION_PACK`).
pub(crate) const REGION_PACK: &str = "bageo-pack";
/// The call wording of the languages beyond the nine core ones
/// (`bageo_packs::vpk::call_data::LOCALES`).
pub(crate) const LOCALES: &str = "bageo-locales";
/// The most parts a document may have (the region data has seven).
const MAX_SECTIONS: usize = 16;
/// The key cretula gives a map inside a list; not part of the data.
const ELEMENT_KEY: &str = "_k";

/// The bytes of JSON a document may still be put together from. Rows of a
/// pack may share one string, so the text is counted before it is read.
struct Budget {
    left: usize,
    max: usize,
}

impl Budget {
    fn take(&mut self, n: usize) -> Result<(), String> {
        self.left = self.left.checked_sub(n).ok_or_else(|| format!("more than {} bytes of JSON", self.max))?;
        Ok(())
    }
}

/// Document `name` of `pack`, as the file it was built from reads. At most
/// `max_json_bytes` of JSON text are read (the limit of the file it stands
/// for): past that it fails at once, before the rest is put together.
pub(crate) fn doc(pack: &Frozen, name: &str, max_json_bytes: usize) -> Result<Value, String> {
    let mut budget = Budget { left: max_json_bytes, max: max_json_bytes };
    let head = pack.get(HEADS_TABLE, name).map_err(|e| format!("{name}: {e}"))?.ok_or_else(|| format!("no document {name} in the data pack"))?;
    let Value::Object(mut root) = field_within(&head, "value", &mut budget).map_err(|e| format!("{name}: {e}"))? else {
        return Err(format!("{name}: the head is not an object"));
    };
    match head.field("sections") {
        Ok(Some(ValueRef::List(l))) if l.len() as usize > MAX_SECTIONS => {
            return Err(format!("{name}: {} sections, at most {MAX_SECTIONS}", l.len()));
        }
        Ok(Some(ValueRef::List(_))) => {}
        _ => return Err(format!("{name}: no sections")),
    }
    let Value::Array(sections) = field_within(&head, "sections", &mut budget).map_err(|e| format!("{name}: {e}"))? else {
        return Err(format!("{name}: no sections"));
    };
    let mut tables: Vec<&str> = Vec::with_capacity(sections.len());
    for s in &sections {
        let (Some(part), Some(table), Some(kind)) = (s.get(0).and_then(Value::as_str), s.get(1).and_then(Value::as_str), s.get(2).and_then(Value::as_str))
        else {
            return Err(format!("{name}: a section is not [field, table, kind]"));
        };
        // Each table is read once: a pack naming one again (or the heads)
        // would be put together far larger than it is.
        if table == HEADS_TABLE || tables.contains(&table) {
            return Err(format!("{name}: table {table} named twice"));
        }
        tables.push(table);
        let value = section(pack, table, kind, &mut budget).map_err(|e| format!("{name}.{part} ({table}): {e}"))?;
        if root.insert(part.to_string(), value).is_some() {
            return Err(format!("{name}: {part} twice"));
        }
    }
    Ok(Value::Object(root))
}

/// The rows of `table` in their order in the file, as a map by row id or a
/// list; each row's JSON text is taken from `budget` before it is read.
fn section(pack: &Frozen, table: &str, kind: &str, budget: &mut Budget) -> Result<Value, String> {
    let t = pack.table(table).ok_or("no such table")?;
    let mut rows: Vec<Option<(String, Value)>> = vec![None; t.len()];
    for i in 0..t.len() {
        let row = t.row(i).map_err(|e| e.to_string())?;
        let id = row.id().map_err(|e| e.to_string())?;
        let seq = field(&row, "seq")?.as_u64().filter(|s| (*s as usize) < rows.len()).ok_or_else(|| format!("{id}: seq out of place"))?;
        let slot = &mut rows[seq as usize];
        if slot.is_some() {
            return Err(format!("{id}: seq {seq} twice"));
        }
        let Ok(Some(ValueRef::Str(text))) = row.field("json") else { return Err(format!("{id}: no json text")) };
        budget.take(id.len() + text.len())?;
        *slot = Some((id.to_string(), serde_json::from_str(text).map_err(|e| format!("{id}: {e}"))?));
    }
    let rows = rows.into_iter().flatten();
    match kind {
        "map" => Ok(Value::Object(rows.collect::<Map<String, Value>>())),
        "list" => Ok(Value::Array(rows.map(|(_, v)| v).collect())),
        other => Err(format!("unknown kind {other:?}")),
    }
}

fn field(row: &RecordRef<'_>, name: &str) -> Result<Value, String> {
    field_within(row, name, &mut Budget { left: usize::MAX, max: usize::MAX })
}

/// [field], its text taken from `budget` as it is read.
fn field_within(row: &RecordRef<'_>, name: &str, budget: &mut Budget) -> Result<Value, String> {
    match row.field(name) {
        Ok(Some(v)) => json_within(v, budget),
        Ok(None) => Err(format!("no field {name:?}")),
        Err(e) => Err(e.to_string()),
    }
}

/// A value of the pack as JSON (a map inside a list loses cretula's own key);
/// each value and its text (strings, numbers, keys) taken from `budget`
/// before it is copied.
fn json_within(v: ValueRef<'_>, budget: &mut Budget) -> Result<Value, String> {
    budget.take(1)?;
    Ok(match v {
        ValueRef::Null => Value::Null,
        ValueRef::Bool(b) => Value::Bool(b),
        ValueRef::Int(i) => Value::from(i),
        ValueRef::Num(s) => {
            budget.take(s.len())?;
            Value::Number(s.parse::<Number>().map_err(|e| format!("number {s:?}: {e}"))?)
        }
        ValueRef::Str(s) => {
            budget.take(s.len())?;
            Value::String(s.to_string())
        }
        ValueRef::List(l) => Value::Array(l.iter().map(|x| x.map_err(|e| e.to_string()).and_then(|x| json_within(x, budget))).collect::<Result<_, _>>()?),
        ValueRef::Map(m) => {
            let mut out = Map::new();
            for kv in m.iter() {
                let (k, v) = kv.map_err(|e| e.to_string())?;
                if k != ELEMENT_KEY {
                    budget.take(k.len())?;
                    out.insert(k.to_string(), json_within(v, budget)?);
                }
            }
            Value::Object(out)
        }
        ValueRef::Bytes(_) | ValueRef::Ref(_) => return Err("not JSON".into()),
    })
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::path::Path;

    use sha2::{Digest, Sha256};

    use super::*;
    use crate::country_profile::{self as cp, Region};
    use crate::gemini_live::StallPrompt;
    use crate::locale::{Ext, Lang, CORE};
    use crate::packs_store::Table;
    use crate::prompts::{build_parts, scope_to_region, Ctx, Scope, StyleSel};

    /// A file of `data/packs` as the program read it before (unpacked JSON).
    fn shipped(name: &str) -> Vec<u8> {
        let gz = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("data/packs").join(name)).unwrap();
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(gz.as_slice()).read_to_end(&mut out).unwrap();
        out
    }

    /// The JSON limit of the file a document stands for.
    fn limit(name: &str) -> usize {
        if name == LOCALES {
            bageo_packs::MAX_LOCALES_BYTES
        } else {
            bageo_packs::MAX_BUNDLE_BYTES
        }
    }

    #[test]
    fn both_documents_read_back_as_their_files() {
        let pack = crate::core_pack::builtin();
        for (name, file) in [(REGION_PACK, "bageo-pack.json.gz"), (LOCALES, "bageo-locales.json.gz")] {
            let want: Value = serde_json::from_slice(&shipped(file)).unwrap();
            assert_eq!(doc(pack, name, limit(name)).unwrap(), want, "{name}");
        }
        assert!(doc(pack, "no-such-document", usize::MAX).unwrap_err().contains("no document"));
    }

    /// A head naming a table twice (or the heads themselves), or more parts
    /// than a document has, is refused before anything is put together, in a
    /// download too.
    #[test]
    fn a_head_naming_a_table_twice_or_too_many_parts_is_refused() {
        use crate::update_pack::testing::{edited, Parts};
        let parts = Parts::builtin_at(crate::update_pack::testing::next_versions());
        let with_sections = |change: &dyn Fn(&mut Vec<Value>)| {
            edited(&parts, |tables| {
                for (n, rows) in tables.iter_mut() {
                    if n != HEADS_TABLE {
                        continue;
                    }
                    for r in rows.iter_mut().filter(|r| r.id == REGION_PACK) {
                        for (k, v) in r.fields.iter_mut() {
                            if let (true, Value::Array(s)) = (k.as_str() == "sections", v) {
                                change(s);
                            }
                        }
                    }
                }
            })
        };
        let cases: [(&str, Vec<u8>); 3] = [
            ("a table twice", with_sections(&|s| s.push(serde_json::json!(["again", s[0][1].clone(), s[0][2].clone()])))),
            ("the heads", with_sections(&|s| s.push(serde_json::json!(["heads", HEADS_TABLE, "map"])))),
            ("too many parts", with_sections(&|s| s.extend((s.len()..=MAX_SECTIONS).map(|i| serde_json::json!([format!("p{i}"), format!("t{i}"), "map"]))))),
        ];
        for (what, body) in cases {
            let pack = Frozen::open(std::sync::Arc::from(body.clone()), cretula::frozen::pack::OpenCheck::Full).unwrap();
            let e = doc(&pack, REGION_PACK, limit(REGION_PACK)).unwrap_err();
            assert!(e.contains("twice") || e.contains("at most"), "{what}: {e}");
            assert!(crate::update_pack::read(body).is_err(), "{what}");
        }
        // Unchanged, the same download reads.
        assert!(crate::update_pack::read(with_sections(&|_| {})).is_ok());
    }

    /// Rows that all carry one long text (a pack may store it once) add up
    /// past the file's limit: refused as soon as the sum goes past it, before
    /// the rest is read, in a download too. The same pack without them reads.
    #[test]
    fn rows_sharing_a_long_text_past_the_limit_are_refused_before_they_are_read() {
        use crate::update_pack::testing::{edited, Parts};
        let parts = Parts::builtin_at(crate::update_pack::testing::next_versions());
        let big = format!("\"{}\"", "x".repeat(2 * 1024 * 1024));
        let body = edited(&parts, |tables| {
            let (_, rows) = tables.iter_mut().find(|(n, _)| n == "regions").expect("regions table");
            let n = rows.len();
            for i in 0..5 {
                rows.push(bageo_packs::vpk::Row {
                    id: format!("zz-{i}"),
                    fields: vec![("seq".into(), Value::from(n + i)), ("json".into(), Value::String(big.clone()))],
                });
            }
        });
        let pack = Frozen::open(std::sync::Arc::from(body.clone()), cretula::frozen::pack::OpenCheck::Full).unwrap();
        let e = doc(&pack, REGION_PACK, limit(REGION_PACK)).unwrap_err();
        assert!(e.contains(&format!("more than {} bytes of JSON", bageo_packs::MAX_BUNDLE_BYTES)), "{e}");
        let e = crate::update_pack::read(body).err().expect("refused");
        assert!(e[0].to_string().contains("bytes of JSON"), "{}", e[0]);
        assert!(doc(crate::core_pack::builtin(), REGION_PACK, limit(REGION_PACK)).is_ok());
    }

    /// The core languages' call wording (`locale_phrases/<LANG>`) reads as
    /// the statics of `locale.rs` it replaced: the same text, byte for byte,
    /// in the same order. The digest is of those statics written by the
    /// exporter, taken while they were still in the code.
    #[test]
    fn the_core_call_wording_reads_as_the_old_statics() {
        use crate::core_pack::export::ToWord as _;
        use crate::core_pack::words::locale_phrases as w;
        const OLD_SHA256: &str = "bdb85b09c604eaf85ddfc13cf43f86b6b208f7477fb9dd0de1759342b06ad168";
        const OLD_LEN: usize = 10142;
        let all: [&crate::locale::Phrases; 9] = [&w::ZH_TW, &w::ZH_CN, &w::EN, &w::JA, &w::KO, &w::ES, &w::FR, &w::DE, &w::PT];
        let text = serde_json::to_string(&Value::Array(all.iter().map(|p| p.to_word()).collect())).unwrap();
        assert_eq!((format!("{:x}", Sha256::digest(text.as_bytes())), text.len()), (OLD_SHA256.to_string(), OLD_LEN));
        let langs = [Lang::ZhTw, Lang::ZhCn, Lang::En, Lang::Ja, Lang::Ko, Lang::Es, Lang::Fr, Lang::De, Lang::Pt];
        for (lang, p) in langs.into_iter().zip(all) {
            assert!(std::ptr::eq(&*crate::locale::phrases(lang), p), "{lang:?}");
        }
        assert_eq!(langs.len(), CORE.len());
        // An extra language without call wording reads English.
        let none = Ext::all().find(|e| crate::locales_store::current().phrases(*e).is_none());
        if let Some(e) = none {
            assert!(std::ptr::eq(&*crate::locale::phrases(Lang::Ext(e)), &*w::EN));
        }
    }

    /// The languages of the check: the core nine and thirteen others, most of
    /// them not Chinese.
    fn langs() -> Vec<Lang> {
        // (Khmer is not on Gemini Live's list; Persian stands in for it.)
        let others = ["it", "ru", "el", "id", "vi", "hi", "bn", "ar", "he", "th", "lo", "fa", "my"];
        let mut out: Vec<Lang> = CORE.to_vec();
        out.extend(others.iter().map(|c| Lang::Ext(Ext::from_code(c).unwrap_or_else(|| panic!("{c}")))));
        assert!(out.iter().filter(|l| !l.is_zh()).count() * 2 > out.len());
        out
    }

    fn ctx(lang: Lang, assistant: bool) -> Ctx<'static> {
        Ctx {
            lang,
            assistant,
            owner_admits_ai: false,
            owner: "Alex",
            aliases: &[],
            custom: "",
            status: "",
            stall: StallPrompt::ListenFirst,
            knowledge: "",
            about: None,
            carrier_note: true,
            auto_language: true,
        }
    }

    /// What every region, language and country makes with region table `t`
    /// published: (what, SHA-256 of the text).
    fn renders(t: &std::sync::Arc<Table>) -> Vec<(String, String)> {
        crate::call_snap::publish(|s| s.regions = t.clone());
        assert!(std::sync::Arc::ptr_eq(&crate::packs_store::current(), t));
        let mut out = Vec::new();
        let mut put = |what: String, text: &str| out.push((what, format!("{:x}", Sha256::digest(text.as_bytes()))));
        let langs = langs();
        let bases: Vec<(Lang, bool, String)> = langs
            .iter()
            .flat_map(|l| [false, true].map(|a| (*l, a)))
            .map(|(l, a)| {
                let (persona, rest) = build_parts(&ctx(l, a));
                (l, a, format!("{persona}{rest}"))
            })
            .collect();
        for region in cp::all() {
            let r = region.code();
            for (lang, assistant, base) in &bases {
                let (lang, assistant) = (*lang, *assistant);
                let at = format!("{r} {} {assistant}", lang.code());
                for level in 1..=5u8 {
                    let scope = Scope { region: Some(region), style: Some(StyleSel { level, assistant }), owner: "Alex", carrier_note: true, ..Default::default() };
                    put(format!("prompt {at} {level}"), &scope_to_region(base, lang, scope));
                    put(format!("style {at} {level}"), &cp::style_line(region, lang, assistant, level, "Alex"));
                    put(format!("fillers {at} {level}"), &format!("{:?}", cp::fillers(region, lang, assistant, level)));
                }
                let stall = Scope { region: Some(region), stall: true, owner: "Alex", ..Default::default() };
                put(format!("stall prompt {at}"), &scope_to_region(base, lang, stall));
                if assistant {
                    continue;
                }
                put(format!("identity {at}"), &cp::identity_line(region, lang));
                put(format!("hello {at}"), &format!("{:?} {:?}", cp::hello_in(region, lang), cp::lang_hello(region, lang)));
                put(format!("stt {at}"), cp::stt_in(Some(region), lang));
                put(format!("block {at}"), &cp::block(region, lang, false));
                put(format!("habits {at}"), &cp::habits_block(region, lang));
                put(format!("stall {at}"), &cp::stall_block(region, lang));
                put(format!("speaks {at}"), &format!("{} {} {:?}", cp::speaks(region, lang), cp::is_home(region, lang), cp::delivery_key(region, lang)));
            }
        }
        let countries: Vec<String> = t.countries.keys().cloned().collect();
        for iso in &countries {
            put(format!("country {iso}"), &format!("{:?} {:?} {:?}", Region::of_country(iso), cp::hello_of_country(iso), cp::stt_of_country(iso)));
            for lang in &langs {
                put(format!("resolve {iso} {}", lang.code()), &format!("{:?}", cp::resolve_with(Some(iso), None, *lang)));
            }
            let Some(place) = crate::place_habits::for_country(iso) else { continue };
            put(format!("place {iso}"), &format!("{}\n{}", crate::place_habits::confirm_habits(&place), crate::place_habits::model_brief(Some(&place))));
            for kind in crate::place_habits::TYPES {
                let block = crate::place_habits::call_block(&place, kind);
                put(format!("place {iso} {kind}"), &block);
                if kind != "restaurant" {
                    continue;
                }
                for lang in &langs {
                    for identity in ["assistant", "owner"] {
                        let script = crate::errands::Script {
                            owner: "Alex",
                            lang: *lang,
                            owner_lang: Lang::En,
                            identity,
                            owner_admits_ai: false,
                            name: "Shop",
                            number: "+15551234567",
                            task: "Book a table for two at seven tonight",
                            note: "",
                            answers: &[],
                            earlier: None,
                            local: &block,
                            asks: &[],
                        };
                        put(format!("errand {iso} {} {identity}", lang.code()), &crate::errands::errand_prompt(&script));
                    }
                }
            }
        }
        out
    }

    /// Every region × language × country makes the same prompts, scripts and
    /// lines, byte for byte, from the data pack as from the file read the way
    /// 2.4 read it.
    #[test]
    fn every_region_language_and_country_renders_as_from_the_file() {
        let old = crate::packs_store::table_of(std::str::from_utf8(&shipped("bageo-pack.json.gz")).unwrap());
        let new = crate::packs_store::builtin();
        assert!(!std::sync::Arc::ptr_eq(&old, &new));
        assert_eq!((old.version, old.regions.len(), old.countries.len()), (new.version, new.regions.len(), new.countries.len()));
        let a = renders(&old);
        let b = renders(&new);
        assert!(a.len() > 20_000, "{}", a.len());
        assert_eq!(a.len(), b.len());
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x, y);
        }
    }
}
