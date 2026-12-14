// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! What Bageo demands of a scam database when it reads one (`scam_db::parse`
//! and `scam_db::merge_countries` in the agent), written once so that the
//! source check (`packs check`, [crate::build_scams_at]) refuses what Bageo
//! would refuse: Bageo turns away the whole bundle for one bad entry.
//!
//! The limits and word lists here are the ones the agent reads its own copy
//! of; `tests/scam_rules.rs` keeps the word lists equal to the agent's data.
//! Where Bageo normalises a keyword in a way this check cannot repeat (Chinese
//! script folding, Thai spacing), the duplicate and conflict checks compare
//! the text as written, so they miss some clashes but never report a false one.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::check::push;
use crate::{rule, Issue};

/// `signals_en` and `legit_en` of a country scam, in characters (not bytes).
pub const MAX_COUNTRY_TEXT_CHARS: usize = 260;

/// The languages every typology must have a name in.
pub const NAME_LANGS: [&str; 9] = ["zh-TW", "zh-CN", "en", "ja", "ko", "es", "fr", "de", "pt"];

/// Words a bait tactic may not hold: they tell a scammer he is being stalled.
pub const ANTI_STALL_MARKERS: &[&str] = &[
    "165",
    "110",
    "112",
    "911",
    "報警",
    "报警",
    "掛斷",
    "挂断",
    "警察不會",
    "警察不会",
    "警察は電話で",
    "검찰은 전화로",
    "hang up",
    "auflegen",
    "call the official",
    "llamar al número oficial",
    "appeler le numéro officiel",
    "ligar para o número oficial",
];

const BASE: &str = "scams/base.json";

/// An id: lowercase ASCII letters, digits and `_`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[derive(Deserialize)]
struct Typology {
    id: String,
    category: String,
    hard: bool,
    names: BTreeMap<String, String>,
    signals: String,
    legit: String,
}

#[derive(Deserialize)]
struct Group {
    lang: String,
    #[serde(rename = "match")]
    mode: String,
    words: Vec<Value>,
}

#[derive(Deserialize)]
struct Own {
    lang: String,
    phrases: Vec<String>,
}

#[derive(Deserialize)]
struct NumberRule {
    id: String,
    kind: String,
    #[serde(default)]
    raw_prefixes: Vec<String>,
    #[serde(default)]
    e164_prefixes: Vec<String>,
    note: String,
    #[serde(default)]
    sim_countries: Vec<String>,
}

#[derive(Deserialize)]
struct Profile {
    #[allow(dead_code)]
    name: String,
    iso: String,
    calling_code: String,
    scams: Vec<Value>,
}

#[derive(Deserialize)]
struct RedFlag {
    text: String,
    #[serde(default = "two")]
    weight: u32,
    #[serde(default)]
    hard: bool,
}

fn two() -> u32 {
    2
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct CountryScam {
    id: String,
    typology: String,
    name: String,
    name_en: String,
    prevalence: String,
    lang: String,
    #[serde(default)]
    context_keywords: Vec<String>,
    #[serde(default)]
    red_flag_keywords: Vec<RedFlag>,
    signals_en: String,
    legit_en: String,
    #[serde(default)]
    bait_tactics: Vec<String>,
}

/// Lowercase words of `text`, punctuation dropped (as the agent reads a word keyword).
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .replace('’', "'")
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .map(|w| w.trim_matches('\'').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

fn keyword_entry(v: &Value) -> Result<(String, u64, String, bool), String> {
    let a = v.as_array().ok_or_else(|| format!("keyword entry is not an array: {v}"))?;
    if a.len() != 3 && a.len() != 4 {
        return Err(format!("keyword entry needs 3 or 4 items: {v}"));
    }
    let text = a[0].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| format!("keyword text: {v}"))?;
    let weight = a[1].as_u64().filter(|w| (1..=2).contains(w)).ok_or_else(|| format!("keyword weight must be 1 or 2: {v}"))?;
    let typology = a[2].as_str().ok_or_else(|| format!("keyword typology: {v}"))?;
    let hard = match a.get(3) {
        None => false,
        Some(Value::String(s)) if s == "hard" => true,
        Some(_) => return Err(format!("the 4th item can only be \"hard\": {v}")),
    };
    Ok((text.to_string(), weight, typology.to_string(), hard))
}

fn parse_item<T: for<'de> Deserialize<'de>>(issues: &mut Vec<Issue>, file: &str, field: &str, what: &str, v: &Value) -> Option<T> {
    match serde_json::from_value::<T>(v.clone()) {
        Ok(t) => Some(t),
        Err(e) => {
            push(issues, file, field, rule::FORMAT, format!("{what}: {e}"));
            None
        }
    }
}

/// Every condition under which Bageo refuses a scam database bundle: the
/// base tables (typologies, keyword groups, own-matter phrases, number rules)
/// and the country files, as [crate::build_scams_at] has gathered them.
pub(crate) fn check_content(
    version: u64,
    typologies: &[Value],
    keywords: &[(&str, Value)],
    own_matter: &[(&str, Value)],
    number_rules: &[Value],
    countries: &Map<String, Value>,
) -> Vec<Issue> {
    let mut issues = Vec::new();
    if version == 0 || version > u64::from(u32::MAX) {
        push(&mut issues, BASE, "version", rule::STATUS, "version must be 1 or more and fit in 32 bits");
    }

    let mut hard_of: HashMap<String, bool> = HashMap::new();
    for t in typologies {
        let label = t.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(t) = parse_item::<Typology>(&mut issues, BASE, label, "typology", t) else { continue };
        if !valid_id(&t.id) {
            push(&mut issues, BASE, &t.id, rule::CODE, format!("typology id {:?}: lowercase letters, digits and _ only", t.id));
            continue;
        }
        if hard_of.contains_key(&t.id) {
            push(&mut issues, BASE, &t.id, rule::DUPLICATE, format!("typology {} listed twice", t.id));
            continue;
        }
        if t.category != "scam" && t.category != "sales" {
            push(&mut issues, BASE, &t.id, rule::CODE, format!("typology {}: category {:?} (scam or sales)", t.id, t.category));
        }
        for lang in NAME_LANGS {
            if t.names.get(lang).is_none_or(|n| n.trim().is_empty()) {
                push(&mut issues, BASE, &t.id, rule::REQUIRED, format!("typology {} has no {lang} name", t.id));
            }
        }
        if t.signals.trim().is_empty() || t.legit.trim().is_empty() {
            push(&mut issues, BASE, &t.id, rule::REQUIRED, format!("typology {} needs signals and legit", t.id));
        }
        hard_of.insert(t.id, t.hard);
    }

    // (language, text as the agent keeps it) -> typology of the keyword.
    let mut known: HashMap<(String, String), String> = HashMap::new();
    let mut mode_of: HashMap<String, String> = HashMap::new();
    for (file, g) in keywords {
        let label = g.get("lang").and_then(Value::as_str).unwrap_or("");
        let Some(g) = parse_item::<Group>(&mut issues, file, label, "keyword group", g) else { continue };
        if g.lang.trim().is_empty() {
            push(&mut issues, file, "keywords", rule::REQUIRED, "keyword language missing");
            continue;
        }
        if !matches!(g.mode.as_str(), "han" | "word" | "run" | "compact") {
            push(&mut issues, file, &g.lang, rule::CODE, format!("{}: match {:?} (han, word, run or compact)", g.lang, g.mode));
            continue;
        }
        if g.words.is_empty() {
            push(&mut issues, file, &g.lang, rule::REQUIRED, format!("{} has no keywords", g.lang));
            continue;
        }
        mode_of.insert(g.lang.clone(), g.mode.clone());
        let cased = g.mode == "word" || g.mode == "run";
        for v in &g.words {
            let (text, _weight, typology, hard) = match keyword_entry(v) {
                Ok(e) => e,
                Err(e) => {
                    push(&mut issues, file, &g.lang, rule::FORMAT, format!("{}: {e}", g.lang));
                    continue;
                }
            };
            let Some(&typ_hard) = hard_of.get(&typology) else {
                push(&mut issues, file, &g.lang, rule::CODE, format!("{}: {text} names unknown typology {typology}", g.lang));
                continue;
            };
            if hard && !typ_hard {
                push(&mut issues, file, &g.lang, rule::CODE, format!("{}: {text} is hard but {typology} is not", g.lang));
            }
            if cased && text != text.to_lowercase() {
                push(&mut issues, file, &g.lang, rule::CHARSET, format!("{}: write {text:?} in lowercase", g.lang));
            }
            let key = if cased { text.trim().to_lowercase() } else { text.trim().to_string() };
            if known.insert((g.lang.clone(), key.clone()), typology).is_some() && cased {
                push(&mut issues, file, &g.lang, rule::DUPLICATE, format!("{}: keyword {key:?} listed twice", g.lang));
            }
        }
    }

    for (file, o) in own_matter {
        let label = o.get("lang").and_then(Value::as_str).unwrap_or("");
        let Some(o) = parse_item::<Own>(&mut issues, file, label, "own_matter group", o) else { continue };
        if o.phrases.is_empty() || o.phrases.iter().any(|p| p.trim().is_empty()) {
            push(&mut issues, file, &o.lang, rule::REQUIRED, format!("own_matter {}: empty phrase", o.lang));
        }
    }

    let mut rule_ids = HashSet::new();
    for r in number_rules {
        let label = r.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(r) = parse_item::<NumberRule>(&mut issues, BASE, label, "number rule", r) else { continue };
        let _ = &r.sim_countries;
        if !valid_id(&r.id) || !rule_ids.insert(r.id.clone()) {
            push(&mut issues, BASE, &r.id, rule::CODE, format!("number rule id {:?} invalid or listed twice", r.id));
            continue;
        }
        if !matches!(r.kind.as_str(), "hidden" | "foreign" | "prefix") {
            push(&mut issues, BASE, &r.id, rule::CODE, format!("number rule {}: kind {:?}", r.id, r.kind));
        }
        let prefix_ok = |p: &String| p.starts_with('+') || p.starts_with("00");
        if r.kind == "prefix"
            && (r.raw_prefixes.is_empty() && r.e164_prefixes.is_empty() || !r.raw_prefixes.iter().chain(&r.e164_prefixes).all(prefix_ok))
        {
            push(&mut issues, BASE, &r.id, rule::CODE, format!("number rule {}: prefixes must start with + or 00", r.id));
        }
        if r.note.trim().is_empty() {
            push(&mut issues, BASE, &r.id, rule::REQUIRED, format!("number rule {} has no note", r.id));
        }
    }

    let mut isos = HashSet::new();
    let mut scam_ids = HashSet::new();
    let mut codes: Vec<&String> = countries.keys().collect();
    codes.sort();
    for code in codes {
        let rel = format!("scams/countries/{}.json", code.to_ascii_lowercase());
        let Some(cp) = parse_item::<Profile>(&mut issues, &rel, "", "country", &countries[code]) else { continue };
        let iso = match cp.iso.trim().to_ascii_lowercase().as_str() {
            "uk" => "gb".to_string(),
            other => other.to_string(),
        };
        if iso.len() != 2 || !iso.bytes().all(|b| b.is_ascii_lowercase()) {
            push(&mut issues, &rel, "iso", rule::COUNTRY, format!("country {code}: invalid iso {:?}", cp.iso));
        } else if !isos.insert(iso.clone()) {
            push(&mut issues, &rel, "iso", rule::COUNTRY, format!("country iso {iso} listed twice"));
        }
        if !cp.calling_code.starts_with('+') || cp.calling_code.len() < 2 {
            push(&mut issues, &rel, "calling_code", rule::COUNTRY, format!("country {code}: invalid calling_code {:?}", cp.calling_code));
        }
        for raw in &cp.scams {
            let label = raw.get("id").and_then(Value::as_str).unwrap_or("");
            let Some(s) = parse_item::<CountryScam>(&mut issues, &rel, label, "scam", raw) else { continue };
            let id = s.id.as_str();
            if !valid_id(id) || !scam_ids.insert(s.id.clone()) {
                push(&mut issues, &rel, id, rule::CODE, format!("country {code}: scam id {id:?} invalid or listed twice"));
            }
            let typ_hard = hard_of.get(&s.typology).copied();
            if typ_hard.is_none() {
                push(&mut issues, &rel, id, rule::CODE, format!("{id}: unknown typology {}", s.typology));
            }
            if s.name.trim().is_empty() || s.name_en.trim().is_empty() {
                push(&mut issues, &rel, id, rule::REQUIRED, format!("{id}: name and name_en required"));
            }
            if s.signals_en.trim().is_empty() || s.legit_en.trim().is_empty() {
                push(&mut issues, &rel, id, rule::REQUIRED, format!("{id}: signals_en and legit_en required"));
            }
            for (field, text) in [("signals_en", &s.signals_en), ("legit_en", &s.legit_en)] {
                let n = text.chars().count();
                if n > MAX_COUNTRY_TEXT_CHARS {
                    push(
                        &mut issues,
                        &rel,
                        id,
                        rule::LENGTH,
                        format!("{id}: {field} is {n} chars, keep signals_en and legit_en <= {MAX_COUNTRY_TEXT_CHARS} chars"),
                    );
                }
            }
            if s.bait_tactics.is_empty() {
                push(&mut issues, &rel, id, rule::REQUIRED, format!("{id}: at least one bait_tactic required"));
            }
            for tactic in &s.bait_tactics {
                let low = tactic.to_lowercase();
                if let Some(&bad) = ANTI_STALL_MARKERS.iter().find(|&&m| low.contains(m)) {
                    push(&mut issues, &rel, id, rule::BANNED, format!("{id}: bait_tactic contains anti-stalling giveaway {bad:?}: {tactic}"));
                }
            }
            let (Some(typ_hard), Some(mode)) = (typ_hard, mode_of.get(&s.lang)) else { continue };
            let norm = |t: &str| -> String {
                match mode.as_str() {
                    "word" => words(t).join(" "),
                    "run" => t.trim().to_lowercase(),
                    _ => t.trim().to_string(),
                }
            };
            for kw in &s.context_keywords {
                let cleaned = norm(kw);
                if cleaned.is_empty() {
                    push(&mut issues, &rel, id, rule::REQUIRED, format!("{id}: empty context_keyword"));
                    continue;
                }
                known.entry((s.lang.clone(), cleaned)).or_insert_with(|| s.typology.clone());
            }
            for rf in &s.red_flag_keywords {
                let rf: &RedFlag = rf;
                if !(1..=2).contains(&rf.weight) {
                    push(&mut issues, &rel, id, rule::CODE, format!("{id}: red_flag {:?} weight must be 1 or 2", rf.text));
                }
                if rf.hard && !typ_hard {
                    push(&mut issues, &rel, id, rule::CODE, format!("{id}: red_flag {:?} is hard but {} is not", rf.text, s.typology));
                }
                let cleaned = norm(&rf.text);
                if cleaned.is_empty() {
                    push(&mut issues, &rel, id, rule::REQUIRED, format!("{id}: empty red_flag_keyword"));
                    continue;
                }
                match known.get(&(s.lang.clone(), cleaned.clone())) {
                    Some(other) if rf.hard && typ_hard && *other != s.typology => {
                        push(&mut issues, &rel, id, rule::CODE, format!("{id}: hard red_flag {:?} conflicts with typology {other}", rf.text));
                    }
                    Some(_) => {}
                    None => {
                        known.insert((s.lang.clone(), cleaned), s.typology.clone());
                    }
                }
            }
        }
    }
    issues
}
