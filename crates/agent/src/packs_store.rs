// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The local data a call's prompt reads: one bundle (bageo-pack.json) built by
//! bageo-packs from the public region files. Bageo ships one: it is built
//! into the program's data pack from data/packs/bageo-pack.json.gz
//! ([crate::pack_docs]) and read back from there. A newer one comes with the
//! data pack download ([crate::update_pack]) and is used once it passes every
//! check again.
//!
//! The table in use is part of the call data snapshot ([crate::call_snap]): a
//! download or a restore publishes a new one, a call keeps the one it started
//! with, and a table no snapshot holds any more is freed.
//!
//! A region whose language is not on this Bageo's list of Gemini Live
//! languages is left out of a table on its own; the rest of the bundle is used.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use bageo_packs::data::is_official_lang;
use bageo_packs::{check_bundle_at, rule, Bundle, Issue, MultilangEntry, RegionData, FORMAT, MAX_BUNDLE_BYTES};

use crate::prompts::LocalHello;

/// The file Bageo 2.4 downloaded the bundle into, in {CALLS_DATA_DIR}/packs/
/// (never read; "Restore" deletes it, [crate::update_pack::LEGACY_FILES]).
#[cfg(test)]
pub const FILE_NAME: &str = "bageo-pack.json";

const ISSUE_FILE: &str = "bageo-pack.json";

/// A bundle in use.
pub struct Table {
    /// YYYYMMDDNN; 0 for the empty table used when the built-in one is broken.
    pub version: u64,
    /// Country (ISO 3166 alpha-2, lowercase) to region code.
    pub countries: BTreeMap<String, String>,
    pub regions: BTreeMap<String, RegionData>,
    /// Regions left out because of their language.
    pub skipped: Vec<String>,
    /// Each region's way of answering the phone, where it has one.
    hellos: BTreeMap<String, LocalHello>,
    /// Secondary `(region, lang)` speech/style overrides.
    pub multilang: BTreeMap<(String, String), MultilangEntry>,
    /// Talk-style bubble sample lines per region code.
    pub bubbles: BTreeMap<String, serde_json::Value>,
    /// Business place habits for AI errands.
    pub place_habits: Vec<Arc<crate::place_habits::Region>>,
    /// Raw JSON objects for `place_habits::tests`.
    pub place_habits_raw: Vec<serde_json::Value>,
}

impl Table {
    pub fn region(&self, code: &str) -> Option<&RegionData> {
        self.regions.get(code)
    }

    /// The region a country belongs to, by the bundle's index; None for a
    /// country the bundle does not list.
    pub fn region_of_country(&self, iso: &str) -> Option<&RegionData> {
        self.countries.get(iso).and_then(|code| self.regions.get(code))
    }

    /// A region's opening ([LocalHello]); None where the region has no hello.
    pub fn hello(&self, code: &str) -> Option<&LocalHello> {
        self.hellos.get(code)
    }

    fn new(bundle: Bundle, skipped: Vec<String>) -> Self {
        let mut hellos = BTreeMap::new();
        for (code, r) in &bundle.regions {
            let primary = r.lang.split('-').next().unwrap_or("");
            let Some(info) = bundle.languages.get(primary) else { continue };
            // A region in one of the nine settings languages without a hello of
            // its own (India, the Philippines: English) answers the way that
            // language does.
            let (hello, again) = match (&r.hello, settings_lang(primary)) {
                (Some(h), _) => (h.hello.clone(), h.hello_again.clone()),
                (None, Some(l)) => {
                    let ph = crate::locale::phrases(l);
                    (ph.hello.to_string(), ph.hello_again.to_string())
                }
                (None, None) => continue,
            };
            hellos.insert(
                code.clone(),
                LocalHello {
                    code: primary.to_string(),
                    name_tw: info.name.zh.clone(),
                    name_cn: crate::zh_convert::to_cn(&info.name.zh),
                    name_en: info.name.en.clone(),
                    hello,
                    hello_again: again,
                },
            );
        }
        let multilang = bundle
            .multilang
            .into_iter()
            .map(|e| ((e.region.clone(), e.lang.clone()), e))
            .collect();
        let place_habits_raw = bundle.place_habits;
        let place_habits = place_habits_raw
            .iter()
            .filter_map(|v| serde_json::from_value::<crate::place_habits::Region>(v.clone()).ok())
            .map(Arc::new)
            .collect();
        Table {
            version: bundle.version,
            countries: bundle.countries,
            regions: bundle.regions,
            skipped,
            hellos,
            multilang,
            bubbles: bundle.bubbles,
            place_habits,
            place_habits_raw,
        }
    }

    fn empty() -> Self {
        Table {
            version: 0,
            countries: BTreeMap::new(),
            regions: BTreeMap::new(),
            skipped: Vec::new(),
            hellos: BTreeMap::new(),
            multilang: BTreeMap::new(),
            bubbles: BTreeMap::new(),
            place_habits: Vec::new(),
            place_habits_raw: Vec::new(),
        }
    }
}

/// The settings language of a language code's primary part; None for Chinese
/// (its regions answer in the setting's Chinese) and every other language.
fn settings_lang(primary: &str) -> Option<crate::locale::Lang> {
    use crate::locale::Lang;
    Some(match primary {
        "en" => Lang::En,
        "ja" => Lang::Ja,
        "ko" => Lang::Ko,
        "es" => Lang::Es,
        "fr" => Lang::Fr,
        "de" => Lang::De,
        "pt" => Lang::Pt,
        _ => return None,
    })
}

fn issue(rule: &'static str, detail: impl Into<String>) -> Vec<Issue> {
    vec![Issue::new(ISSUE_FILE, "", rule, detail)]
}

/// A region whose language, speech-to-text code or other languages are not on
/// this Bageo's list.
fn unsupported(r: &RegionData) -> bool {
    !is_official_lang(&r.lang)
        || r.stt.as_deref().is_some_and(|s| !is_official_lang(s))
        || r.other_langs.iter().any(|l| !is_official_lang(l))
}

/// Takes out the regions this Bageo cannot use, with their countries and
/// manifest entries; returns their codes.
fn prune(b: &mut Bundle) -> Vec<String> {
    let gone: Vec<String> = b.regions.values().filter(|r| unsupported(r)).map(|r| r.code.clone()).collect();
    for code in &gone {
        b.regions.remove(code);
        b.countries.retain(|_, c| c != code);
        b.manifest.retain(|e| !(e.kind == "region" && e.id == *code));
        b.multilang.retain(|m| m.region != *code);
    }
    gone
}

/// Where a bundle comes from. The built-in one ships with the program, so the
/// "not later than tomorrow" limit on dates does not apply to it: a computer
/// whose clock is behind still gets its regional data.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Builtin,
    Downloaded,
}

/// "Today" for a bundle with no upper limit on its dates.
const NO_DATE_LIMIT: i64 = i64::MAX / 2;

/// Reads a downloaded bundle the way Bageo uses it: size, format number and
/// shape (fields this version does not know are ignored), the regions it
/// cannot use left out, then every check. Returns the bundle and the codes
/// left out.
#[cfg(test)]
pub fn parse(json: &str) -> Result<(Bundle, Vec<String>), Vec<Issue>> {
    parse_from(json, Origin::Downloaded, bageo_packs::util::now_days())
}

/// Same, with the bundle's origin and today (days since 1970-01-01).
#[cfg(test)]
fn parse_from(json: &str, origin: Origin, today: i64) -> Result<(Bundle, Vec<String>), Vec<Issue>> {
    if json.len() > MAX_BUNDLE_BYTES {
        return Err(issue(rule::LENGTH, format!("{} bytes, the limit is {MAX_BUNDLE_BYTES}", json.len())));
    }
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| issue(rule::FORMAT, e.to_string()))?;
    parse_value(value, origin, today)
}

/// Same, of the bundle's JSON value (as a data pack holds it,
/// [crate::pack_docs::doc]).
fn parse_value(value: serde_json::Value, origin: Origin, today: i64) -> Result<(Bundle, Vec<String>), Vec<Issue>> {
    let today = if origin == Origin::Builtin { NO_DATE_LIMIT } else { today };
    match value.get("format").and_then(|f| f.as_u64()) {
        Some(n) if n > u64::from(FORMAT) => {
            return Err(issue(rule::FORMAT, format!("format {n} is newer than this Bageo reads ({FORMAT}); update Bageo first")))
        }
        Some(_) => {}
        None => return Err(issue(rule::FORMAT, "format is missing")),
    }
    let len = serde_json::to_vec(&value).map_or(usize::MAX, |b| b.len());
    if len > MAX_BUNDLE_BYTES {
        return Err(issue(rule::LENGTH, format!("{len} bytes, the limit is {MAX_BUNDLE_BYTES}")));
    }
    let mut bundle: Bundle = serde_json::from_value(value).map_err(|e| issue(rule::FORMAT, e.to_string()))?;
    let skipped = prune(&mut bundle);
    crate::zh_convert::provide_to_packs();
    let issues = check_bundle_at(&bundle, today);
    if issues.is_empty() {
        Ok((bundle, skipped))
    } else {
        Err(issues)
    }
}

/// The table of a downloaded bundle ([crate::update_pack]), every check passed.
pub(crate) fn table_from_doc(value: serde_json::Value) -> Result<Table, Vec<Issue>> {
    let (b, skipped) = parse_value(value, Origin::Downloaded, bageo_packs::util::now_days())?;
    Ok(Table::new(b, skipped))
}

/// The built-in bundle's JSON value, read back from the program's data pack.
fn builtin_value() -> Result<serde_json::Value, Vec<Issue>> {
    crate::pack_docs::doc(crate::core_pack::builtin(), crate::pack_docs::REGION_PACK, MAX_BUNDLE_BYTES).map_err(|e| issue(rule::FORMAT, format!("built-in data pack: {e}")))
}

/// The built-in table, kept for the life of the program.
static BUILTIN: LazyLock<Arc<Table>> = LazyLock::new(|| {
    Arc::new(match builtin_value().and_then(|v| parse_value(v, Origin::Builtin, 0)) {
        Ok((b, skipped)) => Table::new(b, skipped),
        Err(issues) => {
            tracing::error!("built-in local data pack rejected: {}", issues.first().map(|i| i.to_string()).unwrap_or_default());
            Table::empty()
        }
    })
});

/// The built-in table. A built-in bundle that does not pass (a build mistake,
/// caught by the tests) leaves an empty table: calls get no regional part.
pub fn builtin() -> Arc<Table> {
    BUILTIN.clone()
}

/// Where Bageo keeps its data (CALLS_DATA_DIR, as the rest of the agent).
#[cfg(not(test))]
pub(crate) fn data_dir() -> PathBuf {
    crate::config::data_dir()
}

/// Tests keep their files in a folder of their own, never in the working directory.
#[cfg(test)]
pub(crate) fn data_dir() -> PathBuf {
    thread_local! {
        static DIR: PathBuf = std::env::temp_dir().join(format!("bageo-agent-test-{}", uuid::Uuid::new_v4()));
    }
    DIR.with(|d| d.clone())
}

fn packs_dir(dir: &Path) -> PathBuf {
    dir.join("packs")
}

/// The folder the data pack download and the language packs are kept in.
pub(crate) fn installed_dir() -> PathBuf {
    packs_dir(&data_dir())
}

/// Calls use the built-in bundle (nothing newer downloaded, or it was restored).
pub(crate) fn builtin_in_use() -> bool {
    Arc::ptr_eq(&current(), &BUILTIN)
}

/// The table to read now: the call's own inside a call, else the one the
/// next call takes ([crate::call_snap::current]).
pub fn current() -> Arc<Table> {
    crate::call_snap::current().regions.clone()
}

/// The built-in bundle's text, for tests that make variants of it.
#[cfg(test)]
pub(crate) fn builtin_json() -> &'static str {
    static S: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    S.get_or_init(|| serde_json::to_string(&builtin_value().expect("the built-in bundle reads from the data pack")).unwrap())
}

/// A table of a bundle's text read as the built-in one is (tests: the same
/// bundle read the way 2.4 read its compiled-in file).
#[cfg(test)]
pub(crate) fn table_of(json: &str) -> Arc<Table> {
    let (b, skipped) = parse_from(json, Origin::Builtin, 0).unwrap_or_else(|i| panic!("{}", i[0]));
    Arc::new(Table::new(b, skipped))
}

/// A copy of the built-in table with one region's `wrap_up` reasons set,
/// without running the bundle check (tests both valid lists and `< 3` fallback).
#[cfg(test)]
pub(crate) fn table_with_region_wrap_up(code: &str, wrap_up: Vec<bageo_packs::Text>) -> Arc<Table> {
    let (mut b, skipped) = parse_from(builtin_json(), Origin::Builtin, 0).unwrap_or_else(|i| panic!("{}", i[0]));
    if let Some(r) = b.regions.get_mut(code) {
        r.wrap_up = wrap_up;
    }
    Arc::new(Table::new(b, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin_with(edit: impl FnOnce(&mut serde_json::Value)) -> String {
        let mut v: serde_json::Value = serde_json::from_str(builtin_json()).unwrap();
        edit(&mut v);
        serde_json::to_string(&v).unwrap()
    }

    #[test]
    fn builtin_pack_passes_check() {
        let (b, skipped) = parse(builtin_json()).unwrap_or_else(|i| panic!("{}", i.iter().map(|x| x.to_string()).collect::<Vec<_>>().join("\n")));
        assert!(skipped.is_empty(), "{skipped:?}");
        assert!(b.regions.len() >= 4 && b.version >= 2026112001, "{}", b.regions.len());
        assert_eq!(builtin().regions.len(), b.regions.len());
        assert!(builtin().region("tw").is_some() && builtin().region_of_country("us").is_some());
    }

    #[test]
    fn a_region_in_a_language_bageo_lacks_is_left_out_alone() {
        let pt = builtin_with(|v| v["regions"]["pt"]["lang"] = "pt-PT".into());
        let (b, skipped) = parse(&pt).unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
        assert_eq!(b.regions["pt"].lang, "pt-PT");
        let json = builtin_with(|v| v["regions"]["jp"]["lang"] = "tlh".into());
        let (b, skipped) = parse(&json).unwrap();
        assert_eq!(skipped, vec!["jp".to_string()]);
        assert!(!b.regions.contains_key("jp") && !b.countries.contains_key("jp"));
        assert!(b.regions.contains_key("tw") && b.regions.contains_key("de"));
        // Unknown fields from a newer pack are ignored.
        let json = builtin_with(|v| v["regions"]["de"]["future_field"] = "x".into());
        assert!(parse(&json).is_ok());
    }

    #[test]
    fn a_bundle_that_fails_a_check_or_is_newer_in_format_is_refused() {
        let bad = builtin_with(|v| v["regions"]["us"]["habits"]["en"] = "Call me at 0912345678 or @someone".into());
        assert!(parse(&bad).is_err());
        let newer = builtin_with(|v| v["format"] = 99.into());
        let e = parse(&newer).unwrap_err();
        assert!(e[0].detail.contains("update Bageo"), "{}", e[0]);
        assert!(parse("{").is_err());
        // The same through the download's reader.
        assert!(table_from_doc(serde_json::from_str(&bad).unwrap()).is_err());
        let v0 = builtin().version;
        let ok = builtin_with(|v| v["version"] = (v0 + 1).into());
        assert_eq!(table_from_doc(serde_json::from_str(&ok).unwrap()).unwrap().version, v0 + 1);
    }

    #[test]
    fn a_clock_that_is_behind_keeps_the_builtin_pack_and_refuses_later_downloads() {
        // Today is 1970-01-01: the built-in pack is still read...
        assert!(parse_from(builtin_json(), Origin::Builtin, 0).is_ok());
        assert!(builtin().region("tw").is_some());
        // ...and the same text as a download is refused for its date.
        let e = parse_from(builtin_json(), Origin::Downloaded, 0).unwrap_err();
        assert!(e.iter().any(|i| i.detail.contains("later than tomorrow")), "{}", e[0]);
        // With the real clock a download dated in the future is refused too.
        let future = builtin_with(|v| v["version"] = 2999010101u64.into());
        let e = parse(&future).unwrap_err();
        assert!(e.iter().any(|i| i.detail.contains("later than tomorrow")), "{}", e[0]);
        assert!(parse_from(&future, Origin::Builtin, 0).is_ok());
    }

    /// A new table and a restore reach the next call; a call going on keeps
    /// the regions it started with.
    #[test]
    fn an_update_or_a_restore_changes_the_next_call_only() {
        let v0 = builtin().version;
        let call = crate::call_snap::for_this_call();
        let newer = Arc::new(table_from_doc(serde_json::from_str(&builtin_with(|v| v["version"] = (v0 + 1).into())).unwrap()).unwrap());
        crate::call_snap::publish(|s| s.regions = newer.clone());
        crate::call_snap::sync_scope(call.clone(), || assert_eq!(current().version, v0, "the call keeps its regions"));
        assert_eq!(current().version, v0 + 1);
        let updated = crate::call_snap::for_this_call();
        assert!(Arc::ptr_eq(&updated.regions, &current()) && updated.generation > call.generation);
        crate::call_snap::publish(|s| s.regions = builtin());
        crate::call_snap::sync_scope(updated, || assert_eq!(current().version, v0 + 1, "the call keeps its regions"));
        assert!(builtin_in_use());
    }

    /// The built-in bundle read back from the data pack is the shipped file.
    #[test]
    fn the_builtin_bundle_is_the_shipped_file() {
        use std::io::Read as _;
        let gz = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("data/packs/bageo-pack.json.gz")).unwrap();
        let mut file = String::new();
        flate2::read::GzDecoder::new(gz.as_slice()).read_to_string(&mut file).unwrap();
        let (a, skipped_a) = parse_from(&file, Origin::Builtin, 0).unwrap();
        let (b, skipped_b) = builtin_value().and_then(|v| parse_value(v, Origin::Builtin, 0)).unwrap();
        assert_eq!(a, b);
        assert_eq!(skipped_a, skipped_b);
        assert_eq!(builtin().version, a.version);
    }
}
