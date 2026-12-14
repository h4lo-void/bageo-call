// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The source check refuses what Bageo refuses when it reads a scam database.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use bageo_packs::scam_rules::{valid_id, ANTI_STALL_MARKERS, MAX_COUNTRY_TEXT_CHARS, NAME_LANGS};
use bageo_packs::{build_scams_at, rule, Issue};
use serde_json::{json, Value};

const COMMIT: &str = "0000000000000000000000000000000000000000";
const BUILT_AT: &str = "2026-12-01T00:00:00Z";

fn scam() -> Value {
    json!({"id": "xx_loan", "typology": "bank", "name": "n", "name_en": "n", "prevalence": "high", "lang": "en",
        "context_keywords": ["fee"], "red_flag_keywords": [{"text": "pay the fee", "weight": 2, "hard": true}],
        "signals_en": "A caller asks for a fee.", "legit_en": "A real bank never does.", "bait_tactics": ["ask about the fee"]})
}

fn base() -> Value {
    let names = json!({"zh-TW": "a", "zh-CN": "a", "en": "a", "ja": "a", "ko": "a", "es": "a", "fr": "a", "de": "a", "pt": "a"});
    json!({"format": 1, "version": 1, "name_languages": ["en"],
        "typologies": [
            {"id": "bank", "category": "scam", "hard": true, "names": names, "signals": "s", "legit": "l"},
            {"id": "sales", "category": "sales", "hard": false, "names": names, "signals": "s", "legit": "l"}],
        "keywords": [{"lang": "en", "match": "word", "words": [["loan", 1, "bank"], ["fee", 1, "sales"]]}],
        "own_matter": [{"lang": "en", "phrases": ["your claim"]}],
        "number_rules": [{"id": "plus", "kind": "prefix", "raw_prefixes": ["+99"], "note": "n"}]})
}

fn country(scams: Vec<Value>) -> Value {
    json!({"name": "Xx", "iso": "xx", "calling_code": "+99", "scams": scams})
}

fn issues_of(tag: &str, base: Value, countries: Vec<(&str, Value)>) -> Vec<Issue> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir: PathBuf = std::env::temp_dir().join(format!("bageo-scam-rules-{}-{tag}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("scams/countries")).unwrap();
    fs::write(dir.join("scams/base.json"), base.to_string()).unwrap();
    fs::write(dir.join("scams/keywords.json"), json!({"format": 1, "keywords": []}).to_string()).unwrap();
    for (iso, c) in countries {
        fs::write(dir.join(format!("scams/countries/{iso}.json")), c.to_string()).unwrap();
    }
    let out = build_scams_at(&dir, 2026120101, COMMIT, BUILT_AT).err().unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    out
}

fn with(f: impl FnOnce(&mut Value)) -> Vec<Issue> {
    let mut s = scam();
    f(&mut s);
    issues_of("with", base(), vec![("xx", country(vec![s]))])
}

fn has(issues: &[Issue], rule: &str, needle: &str) -> bool {
    issues.iter().any(|i| i.rule == rule && i.detail.contains(needle))
}

#[test]
fn a_sound_source_passes() {
    let issues = with(|_| {});
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn signals_and_legit_are_held_to_260_chars_not_bytes() {
    assert_eq!(MAX_COUNTRY_TEXT_CHARS, 260);
    let ok = with(|s| {
        s["signals_en"] = json!("字".repeat(260));
        s["legit_en"] = json!("é".repeat(260));
    });
    assert!(ok.is_empty(), "{ok:?}");
    let bad = with(|s| {
        s["signals_en"] = json!("x".repeat(261));
        s["legit_en"] = json!("字".repeat(261));
    });
    assert!(has(&bad, rule::LENGTH, "signals_en is 261 chars"), "{bad:?}");
    assert!(has(&bad, rule::LENGTH, "legit_en is 261 chars"), "{bad:?}");
    assert_eq!(bad.iter().find(|i| i.rule == rule::LENGTH).unwrap().field, "xx_loan");
}

#[test]
fn bait_tactics_are_required_and_may_not_give_the_game_away() {
    assert!(has(&with(|s| s["bait_tactics"] = json!([])), rule::REQUIRED, "at least one bait_tactic"));
    assert!(has(&with(|s| { s.as_object_mut().unwrap().remove("bait_tactics"); }), rule::REQUIRED, "at least one bait_tactic"));
    for marker in ANTI_STALL_MARKERS {
        let issues = with(|s| s["bait_tactics"] = json!([format!("I will {}", marker.to_uppercase())]));
        assert!(has(&issues, rule::BANNED, marker), "{marker}: {issues:?}");
    }
}

#[test]
fn required_fields_and_ids() {
    assert!(has(&with(|s| s["name"] = json!("  ")), rule::REQUIRED, "name and name_en required"));
    assert!(has(&with(|s| s["name_en"] = json!("")), rule::REQUIRED, "name and name_en required"));
    assert!(has(&with(|s| s["signals_en"] = json!(" ")), rule::REQUIRED, "signals_en and legit_en required"));
    assert!(has(&with(|s| s["legit_en"] = json!("")), rule::REQUIRED, "signals_en and legit_en required"));
    assert!(has(&with(|s| { s.as_object_mut().unwrap().remove("prevalence"); }), rule::FORMAT, "prevalence"));
    assert!(has(&with(|s| s["id"] = json!("Xx-Loan")), rule::CODE, "invalid or listed twice"));
    assert!(has(&with(|s| s["id"] = json!("")), rule::CODE, "invalid or listed twice"));
    assert!(has(&with(|s| s["typology"] = json!("nope")), rule::CODE, "unknown typology nope"));
    assert!(valid_id("a_1") && !valid_id("A") && !valid_id("a-b") && !valid_id(""));
}

#[test]
fn keywords_follow_the_agent() {
    assert!(has(&with(|s| s["context_keywords"] = json!([" , "])), rule::REQUIRED, "empty context_keyword"));
    assert!(has(&with(|s| s["red_flag_keywords"] = json!([{"text": "x", "weight": 3}])), rule::CODE, "weight must be 1 or 2"));
    assert!(has(&with(|s| s["red_flag_keywords"] = json!([{"text": "x", "weight": 0}])), rule::CODE, "weight must be 1 or 2"));
    assert!(has(&with(|s| s["red_flag_keywords"] = json!([{"text": "  "}])), rule::REQUIRED, "empty red_flag_keyword"));
    assert!(has(&with(|s| s["typology"] = json!("sales")), rule::CODE, "is hard but sales is not"));
    // "fee" belongs to the sales typology; a hard red flag of the bank typology may not claim it.
    assert!(has(
        &with(|s| s["red_flag_keywords"] = json!([{"text": "Fee", "weight": 2, "hard": true}])),
        rule::CODE,
        "conflicts with typology sales"
    ));
}

#[test]
fn country_fields_and_repeats() {
    let mut c = country(vec![scam()]);
    c["calling_code"] = json!("99");
    assert!(has(&issues_of("cc", base(), vec![("xx", c)]), rule::COUNTRY, "invalid calling_code"));
    let mut c = country(vec![scam()]);
    c["iso"] = json!("x1");
    assert!(has(&issues_of("iso", base(), vec![("xx", c)]), rule::COUNTRY, "invalid iso"));
    let mut other = scam();
    other["id"] = json!("yy_loan");
    let mut c2 = country(vec![other]);
    c2["iso"] = json!("XX");
    let issues = issues_of("dup-iso", base(), vec![("xx", country(vec![scam()])), ("yy", c2)]);
    assert!(has(&issues, rule::COUNTRY, "listed twice"), "{issues:?}");
    let issues = issues_of("dup-id", base(), vec![("xx", country(vec![scam(), scam()]))]);
    assert!(has(&issues, rule::CODE, "invalid or listed twice"), "{issues:?}");
    let issues = issues_of("missing", base(), vec![("xx", json!({"name": "Xx", "scams": [scam()]}))]);
    assert!(has(&issues, rule::FORMAT, "iso"), "{issues:?}");
}

#[test]
fn base_tables_follow_the_agent() {
    let run = |tag: &str, f: &dyn Fn(&mut Value)| {
        let mut b = base();
        f(&mut b);
        issues_of(tag, b, vec![("xx", country(vec![scam()]))])
    };
    assert!(has(&run("t1", &|b| b["typologies"][1]["id"] = json!("bank")), rule::DUPLICATE, "listed twice"));
    assert!(has(&run("t2", &|b| b["typologies"][0]["id"] = json!("Bank")), rule::CODE, "lowercase letters"));
    assert!(has(&run("t3", &|b| b["typologies"][0]["category"] = json!("spam")), rule::CODE, "category"));
    assert!(has(&run("t4", &|b| { b["typologies"][0]["names"].as_object_mut().unwrap().remove("pt"); }), rule::REQUIRED, "no pt name"));
    assert!(has(&run("t5", &|b| b["typologies"][0]["signals"] = json!(" ")), rule::REQUIRED, "needs signals and legit"));
    assert!(has(&run("k1", &|b| b["keywords"][0]["match"] = json!("fuzzy")), rule::CODE, "match"));
    assert!(has(&run("k2", &|b| b["keywords"][0]["words"] = json!([])), rule::REQUIRED, "has no keywords"));
    assert!(has(&run("k3", &|b| b["keywords"][0]["words"][0] = json!(["loan", 3, "bank"])), rule::FORMAT, "weight must be 1 or 2"));
    assert!(has(&run("k4", &|b| b["keywords"][0]["words"][0] = json!(["loan", 1, "nope"])), rule::CODE, "unknown typology"));
    assert!(has(&run("k5", &|b| b["keywords"][0]["words"][0] = json!(["loan", 1, "sales", "hard"])), rule::CODE, "is hard but"));
    assert!(has(&run("k6", &|b| b["keywords"][0]["words"][0] = json!(["Loan", 1, "bank"])), rule::CHARSET, "lowercase"));
    assert!(has(&run("k7", &|b| b["keywords"][0]["words"][0] = json!(["fee", 1, "sales"])), rule::DUPLICATE, "listed twice"));
    assert!(has(&run("o1", &|b| b["own_matter"][0]["phrases"] = json!([" "])), rule::REQUIRED, "empty phrase"));
    assert!(has(&run("n1", &|b| b["number_rules"][0]["kind"] = json!("odd")), rule::CODE, "kind"));
    assert!(has(&run("n2", &|b| b["number_rules"][0]["raw_prefixes"] = json!(["99"])), rule::CODE, "prefixes must start"));
    assert!(has(&run("n3", &|b| b["number_rules"][0]["note"] = json!(" ")), rule::REQUIRED, "has no note"));
    assert!(has(&run("n4", &|b| b["number_rules"][0]["id"] = json!("Plus")), rule::CODE, "invalid or listed twice"));
    assert!(has(&run("v1", &|b| b["version"] = json!(5_000_000_000u64)), rule::STATUS, "version"));
    assert_eq!(NAME_LANGS.len(), 9);
}

fn agent_list(name: &str) -> Vec<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../agent/data/words/scam_db.json");
    let file: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    file[name]["value"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

#[test]
fn the_word_lists_are_the_ones_the_agent_reads() {
    let markers: Vec<String> = ANTI_STALL_MARKERS.iter().map(|s| s.to_string()).collect();
    assert_eq!(markers, agent_list("ANTI_STALL_MARKERS"));
    let langs: Vec<String> = NAME_LANGS.iter().map(|s| s.to_string()).collect();
    assert_eq!(langs, agent_list("NAME_LANGS"));
}
