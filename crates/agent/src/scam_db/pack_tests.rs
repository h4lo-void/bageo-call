// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The scam database read from the data pack's `scam_*` tables against the
//! one read from the bundle file the tables are built from
//! (`data/packs/bageo-scams.json.gz`, the way the program read its built-in
//! database before): the same database, the same hits in the same order (text,
//! typology, weight, hard) and the same final actions on every keyword in
//! every place of a sentence, the made-up sentences of the automaton tests
//! (most not Chinese), ties between typologies, the owner's own keywords,
//! own-matter phrases, number rules and country cards. Then what the
//! snapshot changes on purpose: the owner's file and a download are read from
//! the next call on, not by the call going on.

use std::sync::Arc;

use serde_json::json;

use super::automaton_tests::{CASES, MADE_UP, MADE_UP_TYPOLOGY};
use super::*;
use crate::call_snap::{for_this_call, sync_scope, CallSnap};

/// The bundle file the built-in tables are built from (`build.rs`).
const SOURCE_GZ: &[u8] = include_bytes!("../../data/packs/bageo-scams.json.gz");

/// The database as read from the bundle file.
fn from_file() -> Arc<InstalledScams> {
    static S: LazyLock<Arc<InstalledScams>> = LazyLock::new(|| Arc::new(parse_scam_bundle(SOURCE_GZ).expect("bageo-scams.json.gz reads")));
    S.clone()
}

/// Puts the built-in database back on this thread, without the owner's file.
struct Restore;

impl Drop for Restore {
    fn drop(&mut self) {
        with_local_file(|lf| *lf = LocalFile::default());
        crate::call_snap::publish(|s| s.scams = Arc::default());
    }
}

/// What the code decides on what the caller said, with the scam data in use
/// on this thread.
#[derive(Debug, PartialEq)]
struct Outcome {
    /// (text, typology, weight, hard), in order.
    hits: Vec<(String, String, u32, bool)>,
    typology: Option<String>,
    own_matter: bool,
    has_hard: bool,
    stall_hits: Vec<String>,
    /// After the call: a sales / scam call by the keywords.
    sales: bool,
    /// After the call: the caller's words back a sales / scam judgement.
    backs_scam: bool,
}

fn outcome(said: &str) -> Outcome {
    let hits = keyword_hits(said);
    let texts: Vec<&str> = hits.iter().map(|h| h.text.as_str()).collect();
    let dialogue = format!("對方：{said}");
    Outcome {
        hits: hits.iter().map(|h| (h.text.to_string(), h.typology.to_string(), h.weight, h.hard)).collect(),
        typology: typology_for_hits(&texts),
        own_matter: own_matter(said),
        has_hard: has_hard_hit(said),
        stall_hits: crate::gemini_live::stall_keyword_hits(said).into_iter().map(|h| h.to_string()).collect(),
        sales: crate::gemini_live::dialogue_is_sales_for(&dialogue, false),
        backs_scam: crate::gemini_live::caller_words_back_a_scam(&dialogue),
    }
}

/// `f` of every input with the database read from the file, then with the one
/// read from the pack (the owner's file of this thread read against each);
/// fails on the first input they differ on. The pack's results.
fn same_on<T: PartialEq + std::fmt::Debug>(inputs: &[String], f: impl Fn(&str) -> T) -> Vec<T> {
    assert!(!Arc::ptr_eq(&from_file(), &builtin_scams()));
    set_official(from_file());
    assert!(Arc::ptr_eq(&current_scams(), &from_file()));
    let old: Vec<T> = inputs.iter().map(|s| f(s)).collect();
    set_official(builtin_scams());
    assert!(Arc::ptr_eq(&current_scams(), &builtin_scams()));
    let new: Vec<T> = inputs.iter().map(|s| f(s)).collect();
    for ((n, o), input) in new.iter().zip(&old).zip(inputs) {
        assert_eq!(n, o, "pack and file differ on {input:?}");
    }
    new
}

#[test]
fn the_pack_holds_the_bundle_it_was_built_from() {
    let mut file = bageo_packs::parse_scams(SOURCE_GZ).unwrap();
    // Less the sources of the country scams, which Bageo does not read.
    let mut left_out = 0;
    for c in file.countries["countries"].as_object_mut().unwrap().values_mut() {
        for s in c["scams"].as_array_mut().unwrap() {
            left_out += usize::from(s.as_object_mut().unwrap().remove("sources").is_some());
        }
    }
    assert!(left_out > 0);
    assert_eq!(builtin_bundle().unwrap(), file);
    assert_eq!(builtin_scams().version, from_file().version);
    assert!(builtin_scams().version > 0);
}

#[test]
fn the_database_reads_the_same_in_the_same_order() {
    let (old, new) = (&from_file().db, &builtin_scams().db);
    assert_eq!(new.version, old.version);
    assert_eq!(format!("{:?}", new.typologies), format!("{:?}", old.typologies));
    assert_eq!(new.keywords.len(), old.keywords.len());
    for (n, o) in new.keywords.iter().zip(&old.keywords) {
        assert_eq!(format!("{n:?}"), format!("{o:?}"));
    }
    assert_eq!(new.own_matter, old.own_matter);
    assert_eq!(format!("{:?}", new.number_rules), format!("{:?}", old.number_rules));
    assert_eq!(format!("{:?}", new.countries), format!("{:?}", old.countries));
    assert_eq!(new.by_text, old.by_text);
    assert_eq!(new.by_text_any, old.by_text_any);
    assert_eq!(new.by_typology, old.by_typology);
    assert_eq!(new.country_kw_map, old.country_kw_map);
    for (n, o) in [(&new.index.han, &old.index.han), (&new.index.padded, &old.index.padded), (&new.index.lower, &old.index.lower), (&new.index.compact, &old.index.compact)] {
        assert_eq!(n.needles, o.needles);
        assert_eq!(n.keywords, o.keywords);
    }
    let shadows = new.keywords.iter().filter(|k| k.shadow).count();
    assert!(shadows > 0, "no shadow keyword to compare");
    println!(
        "{} typologies, {} keywords in {} languages ({} shadow, {} hard), {} own-matter groups, {} number rules, {} countries: the same",
        new.typologies.len(),
        new.keywords.len(),
        new.languages().len(),
        shadows,
        new.keywords.iter().filter(|k| k.hard).count(),
        new.own_matter.len(),
        new.number_rules.len(),
        new.countries.len()
    );
}

#[test]
fn every_keyword_in_every_place_hits_and_decides_alike() {
    let _restore = Restore;
    let db = &builtin_scams().db;
    let mut inputs = Vec::with_capacity(6 * db.keywords.len());
    for kw in db.keywords.iter().map(|k| k.text.as_str()) {
        inputs.push(kw.to_string());
        inputs.push(format!("{kw} 好的 ok"));
        inputs.push(format!("ok 好的 {kw} 好的 ok"));
        inputs.push(format!("ok 好的 {kw}"));
        inputs.push(format!("xy{kw}zw"));
        inputs.push(format!("中{kw}文"));
    }
    let outs = same_on(&inputs, outcome);
    let not_chinese = db.keywords.iter().filter(|k| !k.lang.starts_with("zh")).count();
    assert!(not_chinese * 2 >= db.keywords.len(), "{not_chinese} of {} keywords are not Chinese", db.keywords.len());
    let hit = outs.iter().filter(|o| !o.hits.is_empty()).count();
    assert!(hit * 2 > outs.len());
    println!(
        "{} keywords ({not_chinese} not Chinese) x 6 places = {} sentences, {hit} with hits, {} sales, {} own matter: the same",
        db.keywords.len(),
        outs.len(),
        outs.iter().filter(|o| o.sales).count(),
        outs.iter().filter(|o| o.own_matter).count()
    );
}

#[test]
fn the_made_up_sentences_hit_and_decide_alike() {
    let _restore = Restore;
    assert_eq!(CASES.len(), 80);
    let not_chinese = CASES.iter().filter(|c| !c.lang.starts_with("zh")).count();
    assert!(not_chinese * 2 >= CASES.len());
    let mut inputs: Vec<String> = CASES.iter().map(|c| c.text.to_string()).collect();
    // Two by two: several typologies in one sentence.
    inputs.extend(CASES.windows(2).map(|w| format!("{} {}", w[0].text, w[1].text)));
    let outs = same_on(&inputs, outcome);
    println!("{} sentences ({not_chinese} of the 80 not Chinese), {} with hits: the same", outs.len(), outs.iter().filter(|o| !o.hits.is_empty()).count());
}

#[test]
fn ties_between_typologies_go_to_the_first_heard_alike() {
    let _restore = Restore;
    let db = &builtin_scams().db;
    let mut inputs = Vec::new();
    for lang in db.languages() {
        let kws: Vec<&Keyword> = db.keywords.iter().filter(|k| k.lang == lang && !k.shadow).collect();
        let pairs = kws.windows(2).filter(|p| p[0].weight == p[1].weight && p[0].typology != p[1].typology && !p[0].text.contains(&p[1].text) && !p[1].text.contains(&p[0].text));
        for p in pairs.take(4) {
            inputs.push(format!("{} , {}", p[0].text, p[1].text));
            inputs.push(format!("{} , {}", p[1].text, p[0].text));
        }
    }
    let outs = same_on(&inputs, outcome);
    // Sentences where two typologies weigh the same: the first heard is named.
    let ties = outs
        .iter()
        .filter(|o| {
            let mut sums: Vec<(&str, u32)> = Vec::new();
            for (_, t, w, _) in &o.hits {
                match sums.iter_mut().find(|(s, _)| s == t) {
                    Some((_, sum)) => *sum += w,
                    None => sums.push((t, *w)),
                }
            }
            let best = sums.iter().map(|s| s.1).max().unwrap_or(0);
            sums.iter().filter(|s| s.1 == best).count() >= 2
        })
        .count();
    assert!(ties >= 50, "only {ties} ties");
    let not_chinese = inputs.iter().filter(|s| !s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))).count();
    assert!(not_chinese * 2 >= inputs.len());
    println!("{} sentences of two typologies of the same weight, {ties} ties: the same typology named", inputs.len());
}

#[test]
fn the_owners_keywords_override_alike() {
    let _restore = Restore;
    let db = &builtin_scams().db;
    let mut keywords: Vec<Value> = MADE_UP.iter().map(|(lang, text)| json!({"text": text, "typology": MADE_UP_TYPOLOGY, "lang": lang})).collect();
    // Built-in keywords given another weight or another typology.
    let mut overridden = Vec::new();
    for k in db.keywords.iter().filter(|k| !k.shadow && !k.hard).step_by(97).take(60) {
        let other = db.typologies.iter().find(|t| t.id != k.typology && !t.hard).map(|t| t.id.clone()).unwrap();
        let (typology, weight) = if overridden.len() % 2 == 0 { (k.typology.clone(), 3 - k.weight) } else { (other, k.weight) };
        keywords.push(json!({"text": k.text, "lang": k.lang, "typology": typology, "weight": weight}));
        overridden.push(k.text.clone());
    }
    // One the database cannot place, one listed twice.
    keywords.push(json!({"text": "x", "lang": "qq", "typology": MADE_UP_TYPOLOGY}));
    keywords.push(keywords[0].clone());
    let file = json!({"keywords": keywords, "numbers": [{"number": "+886 2 2345 6789", "verdict": "scam", "typology": "fake_official"}]}).to_string();
    with_local_file(|lf| lf.text = Some(Arc::from(file.as_str())));
    let mut inputs: Vec<String> = CASES.iter().map(|c| c.text.to_string()).collect();
    inputs.extend(overridden.iter().map(|t| format!("ok {t} ok")));
    inputs.extend(MADE_UP.iter().map(|(_, t)| format!("x {t} y")));
    let outs = same_on(&inputs, outcome);
    assert!(scams().local.keywords.len() > 60, "{:?}", scams().local.skipped);
    let skipped = same_on(&[String::new()], |_| scams().local.skipped.clone());
    assert_eq!(skipped[0].len(), 2, "{:?}", skipped[0]);
    let book = NumberBook::open(None);
    let facts = same_on(&["+886223456789".to_string(), "0223456789".to_string()], |n| caller_facts_in(&book, &scams().local.numbers, n, Some("tw")));
    assert!(facts.iter().all(|f| f.owner_flagged), "{facts:?}");
    println!("{} sentences with {} of the owner's keywords: the same", outs.len(), scams().local.keywords.len());
}

#[test]
fn own_matter_phrases_decide_alike() {
    let _restore = Restore;
    let db = &builtin_scams().db;
    let mut inputs = Vec::new();
    for (_, phrases) in &db.own_matter {
        for p in phrases {
            inputs.push(p.clone());
            inputs.push(format!("hello, {p} today, thanks"));
            inputs.push(format!("{p} otp code please"));
        }
    }
    let weak: Vec<&str> = WEAK_OWN_MATTER.iter().copied().collect();
    inputs.extend(weak.windows(2).map(|w| format!("{} {}", w[0], w[1])));
    let outs = same_on(&inputs, |s| (own_matter(s), crate::gemini_live::dialogue_own_matter(&format!("對方：{s}"))));
    let yes = outs.iter().filter(|o| o.0).count();
    assert!(yes > 0 && yes < outs.len(), "{yes} of {}", outs.len());
    println!("{} sentences over {} own-matter groups, {yes} own matter: the same", outs.len(), db.own_matter.len());
}

#[test]
fn number_rules_apply_alike() {
    let _restore = Restore;
    let db = &builtin_scams().db;
    let mut numbers: Vec<String> = [
        "", " ", "unknown", "private", "Anonymous", "0912345678", "+886912345678", "886912345678", "00886912345678", "+886 2 2345 6789",
        "+8613800138000", "+1 202 555 0100", "+44 20 7946 0958", "+81 3-1234-5678", "+82 10-1234-5678", "+60 12-345 6789", "+63 917 123 4567",
        "+84 912 345 678", "+66 81 234 5678", "+62 812 3456 7890", "+91 98765 43210", "+7 912 345-67-89", "+49 30 123456", "+33 1 23 45 67 89",
        "+34 612 345 678", "+55 11 91234-5678", "+351 912 345 678", "+39 312 345 6789", "+852 9123 4567", "+853 6612 3456", "+65 8123 4567",
        "+971 50 123 4567", "+972 50-123-4567", "+30 691 234 5678", "+856 20 5512 3456", "+855 12 345 678", "+95 9 123 456 789", "+880 1712-345678",
        "+234 803 123 4567", "+", "12345",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut sims: Vec<String> = ["", "tw", "TW", "us", "cn", "jp", "gb", "kr", "hk", " "].iter().map(|s| s.to_string()).collect();
    for r in &db.number_rules {
        for p in r.raw_prefixes.iter().chain(&r.e164_prefixes) {
            numbers.push(format!("{p}23456789"));
            numbers.push(format!("{p} 2345 6789"));
        }
        sims.extend(r.sim_countries.iter().cloned());
    }
    sims.sort();
    sims.dedup();
    let inputs: Vec<String> = numbers.iter().flat_map(|n| sims.iter().map(move |s| format!("{n}\u{1}{s}"))).collect();
    let book = NumberBook::open(None);
    let outs = same_on(&inputs, |input| {
        let (raw, sim) = input.split_once('\u{1}').unwrap();
        let sim = (!sim.is_empty()).then_some(sim);
        let ids: Vec<String> = number_rules(raw, sim).iter().map(|r| r.id.clone()).collect();
        let facts = caller_facts_in(&book, &[], raw, sim);
        let notes: Vec<String> = sim.map(|s| vec![format!("Phone SIM region: {}", s.trim().to_ascii_uppercase())]).unwrap_or_default();
        (ids, facts, resolve_call_countries(raw, &notes, &[], ""), country_review_brief(raw, &notes, &[], ""))
    });
    let plus_hits = outs.iter().zip(&inputs).filter(|(o, i)| i.starts_with('+') && o.0.iter().any(|id| db.number_rules.iter().any(|r| &r.id == id && r.kind == RuleKind::Prefix))).count();
    let most = outs.iter().map(|o| o.0.len()).max().unwrap_or(0);
    assert!(plus_hits > 0, "no prefix rule on a number with +");
    assert!(most >= 2, "no number with two rules");
    assert!(outs.iter().any(|o| o.0.iter().any(|id| db.number_rules.iter().any(|r| &r.id == id && r.kind == RuleKind::Hidden))));
    println!("{} numbers x {} SIM countries over {} rules ({plus_hits} with a prefix rule after +, up to {most} rules at once): the same", numbers.len(), sims.len(), db.number_rules.len());
}

#[test]
fn country_cards_apply_alike() {
    let _restore = Restore;
    let db = &builtin_scams().db;
    let mut inputs = Vec::new();
    for (iso, cp) in &db.countries {
        for s in &cp.scams {
            let said = s.red_flag_keywords.first().map(|r| r.text.clone()).or_else(|| s.context_keywords.first().cloned()).unwrap_or_default();
            inputs.push(format!("{iso}\u{1}{}\u{1}{said}\u{1}{}", s.typology, cp.calling_code));
        }
    }
    let outs = same_on(&inputs, |input| {
        let mut parts = input.split('\u{1}');
        let (iso, typology, said, code) = (parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        let hits: Vec<String> = keyword_hits(said).iter().map(|h| h.text.to_string()).collect();
        let notes = vec![format!("Phone SIM region: {}", iso.to_ascii_uppercase())];
        let number = format!("{code}23456789");
        let dialogue = format!("對方：{said}");
        (
            resolve_call_countries(&number, &notes, &hits, &dialogue),
            country_review_brief(&number, &notes, &hits, &dialogue),
            country_bait_addon(&number, &notes, typology, &hits, &dialogue),
            country_bait_addon("", &[], typology, &hits, &dialogue),
        )
    });
    assert!(outs.iter().any(|o| o.2.is_some()) && outs.iter().any(|o| !o.1.is_empty()));
    println!("{} country scams of {} countries: the same cards", outs.len(), db.countries.len());
}

/// The made-up keywords (giraffe, zebra) heard in `said` by code running for
/// `snap`'s call.
fn heard(snap: &Arc<CallSnap>, said: &str) -> Vec<String> {
    sync_scope(snap.clone(), || keyword_hits(said).into_iter().map(|h| h.text).filter(|t| t.contains("giraffe") || t.contains("zebra")).collect())
}

#[test]
fn the_owners_file_is_read_for_the_next_call_not_the_one_going_on() {
    let _restore = Restore;
    let dir = std::env::temp_dir().join(format!("bageo-scam-local-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("scam_db.local.json");
    let file = |text: &str| json!({"keywords": [{"text": text, "lang": "en", "typology": MADE_UP_TYPOLOGY, "weight": 2}]}).to_string();
    std::fs::write(&path, file("purple giraffe refund")).unwrap();
    with_local_file(|lf| {
        *lf = LocalFile::default();
        lf.path = Some(path.clone());
    });
    let said = "about the purple giraffe refund and the orange zebra voucher card";
    let call = for_this_call();
    assert_eq!(heard(&call, said), ["purple giraffe refund"]);

    // The file changes during the call (and the last look was long enough ago).
    std::fs::write(&path, file("orange zebra voucher card")).unwrap();
    with_local_file(|lf| lf.checked = None);
    let next = for_this_call();
    assert_eq!(heard(&call, said), ["purple giraffe refund"], "the call going on keeps the owner's words it started with");
    assert_eq!(heard(&next, said), ["orange zebra voucher card"], "the next call reads the file as it is now");

    // Unchanged, the file is not read again.
    assert!(Arc::ptr_eq(&for_this_call().scams, &next.scams));

    // A download installed meanwhile: the owner's words are read against it.
    use_changed_builtin_for_test(builtin_scams().version + 1_000_000, |_| {});
    let after = for_this_call();
    assert_eq!(after.scams.official.version, builtin_scams().version + 1_000_000);
    assert_eq!(heard(&after, said), ["orange zebra voucher card"]);
    assert_eq!(heard(&next, said), ["orange zebra voucher card"]);
    assert_eq!(next.scams.official.version, builtin_scams().version);

    // The file deleted: the next call has none of its words.
    std::fs::remove_file(&path).unwrap();
    with_local_file(|lf| lf.checked = None);
    assert!(heard(&for_this_call(), said).is_empty());
    assert_eq!(heard(&after, said), ["orange zebra voucher card"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_download_installed_during_a_call_is_read_from_the_next_call() {
    let _restore = Restore;
    let said = "about the purple giraffe refund";
    let call = for_this_call();
    use_changed_builtin_for_test(builtin_scams().version + 1_000_000, |db| {
        db.insert_keyword(Keyword::new("purple giraffe refund", 2, MADE_UP_TYPOLOGY, false, "en", Match::Word));
    });
    assert!(heard(&call, said).is_empty(), "the call going on keeps its database");
    assert_eq!(heard(&for_this_call(), said), ["purple giraffe refund"]);
    restore_builtin_for_test();
    assert!(heard(&for_this_call(), said).is_empty());
}

/// "Restore" for the scam data (tests do not touch the data folder).
fn restore_builtin_for_test() {
    set_official(builtin_scams());
}

/// Downloads replaced again and again (more than the 8 a run once allowed):
/// each database is freed once no call holds it; a call going on keeps its own.
#[test]
fn databases_replaced_again_and_again_are_freed() {
    let _restore = Restore;
    let call = for_this_call();
    let mut old = Vec::new();
    for i in 1..=12u64 {
        use_changed_builtin_for_test(builtin_scams().version + i, |_| {});
        old.push(Arc::downgrade(&current_scams()));
    }
    let last = old.pop().unwrap();
    assert!(old.iter().all(|w| w.upgrade().is_none()), "replaced databases are freed");
    assert!(last.upgrade().is_some());
    assert_eq!(call.scams.official.version, builtin_scams().version, "the call keeps its own");
    restore_builtin_for_test();
    assert!(last.upgrade().is_none());
}
