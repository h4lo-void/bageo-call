// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The voices the settings page offers for a region: about ten for each main
//! country (voices of its own accent first), the general ten elsewhere, and the
//! voices of a dialect Gemini speaks natively (Cantonese, Egyptian Arabic,
//! Javanese, Swiss German) where people speak it, marked as such. The menu
//! shows only those; any other voice is found with the menu's search (by
//! name, language or place); a saved voice that no list has keeps working.
//!
//! The data is `data/voices/regions.json`, next to the voice lines. The thirty
//! voices of [crate::voice_preview::VOICES] are written as there (`Charon`), so
//! a saved setting and the recorded samples still match; the others by their
//! Gemini id (`en-gb-csagent-6`).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{json, Value};

const DATA: &str = include_str!("../data/voices/regions.json");
const FORMAT: u64 = 1;
/// How many voices a region shows before the dialect voices that come after them.
const PER_REGION: usize = 10;
/// Longest voice id kept (file names are made of it, see `voice_preview::file_voice`).
pub(crate) const MAX_ID: usize = 32;

/// The voices of one accent and the countries they are offered in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    /// BCP 47 tag of the voices' accent (`en-GB`, `es-419`).
    tag: String,
    countries: Vec<String>,
    voices: Vec<String>,
}

/// Voices of a dialect, offered in the countries where it is spoken.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Dialect {
    /// `yue`, `ar-EG`, `jv` or `de-CH`; the settings page names it.
    tag: String,
    countries: Vec<String>,
    /// The country speaks it day to day: its voices come first and fill the list.
    lead: bool,
    voices: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    format: u64,
    regions: Vec<Group>,
    general: Vec<String>,
    dialects: Vec<Dialect>,
    /// What each voice speaks natively, by Gemini's `language_code` (`yue-HK`,
    /// `en-GB`; the thirty are `en-US`): every voice of the file once.
    languages: BTreeMap<String, Vec<String>>,
    /// Every voice of the file that is male; the rest are female.
    male: Vec<String>,
    /// What Google's voice list says of each Gemini-id voice, for its name in
    /// the menus: its tone, the decade of its age and its accent ("" when it
    /// is only the language), all as codes the settings page words.
    traits: BTreeMap<String, (String, u32, String)>,
}

fn file() -> &'static File {
    static F: OnceLock<File> = OnceLock::new();
    F.get_or_init(|| {
        let f: File = serde_json::from_str(DATA).expect("voices/regions.json reads");
        assert_eq!(f.format, FORMAT, "voices/regions.json format");
        f
    })
}

fn every_list() -> impl Iterator<Item = &'static [String]> {
    let f = file();
    f.regions
        .iter()
        .map(|g| g.voices.as_slice())
        .chain(std::iter::once(f.general.as_slice()))
        .chain(f.dialects.iter().map(|d| d.voices.as_slice()))
}

/// Whether a list offers `voice` (exact spelling).
pub(crate) fn is_listed(voice: &str) -> bool {
    every_list().any(|l| l.iter().any(|v| v == voice))
}

/// The dialect `voice` speaks natively, when it is one of them.
pub(crate) fn dialect_of(voice: &str) -> Option<&'static str> {
    file().dialects.iter().find(|d| d.voices.iter().any(|v| v == voice)).map(|d| d.tag.as_str())
}

/// The language `voice` speaks natively (`yue-HK` for the Cantonese voices),
/// for a voice a list offers.
pub(crate) fn language_of(voice: &str) -> Option<&'static str> {
    file().languages.iter().find(|(_, vs)| vs.iter().any(|v| v == voice)).map(|(code, _)| code.as_str())
}

/// `voice` speaks Cantonese natively (`yue-HK`): calls speak Cantonese.
pub(crate) fn speaks_cantonese(voice: &str) -> bool {
    language_of(voice.trim()).is_some_and(|l| l.starts_with("yue"))
}

/// `voice` is marked with a language other than Cantonese (`zh-CN`, `ja-JP`…):
/// picked over a Cantonese region, the region gives way. The thirty older
/// voices ([crate::voice_preview::VOICES]) speak every language and mark none,
/// though the lists file them under `en-US`; a voice no list has marks none.
pub(crate) fn speaks_other_language(voice: &str) -> bool {
    let voice = voice.trim();
    !crate::voice_preview::VOICES.iter().any(|(n, _, _)| *n == voice) && language_of(voice).is_some_and(|l| !l.starts_with("yue"))
}

/// The voices offered in country `cc` (`tw`, `eg`…, any case): a lead dialect's
/// first, then the country's accent (or the general ones) up to ten, then the
/// other dialects spoken there. Each voice once.
pub(crate) fn for_country(cc: &str) -> Vec<&'static str> {
    let cc = cc.trim().to_ascii_lowercase();
    let f = file();
    let here = |countries: &[String]| countries.contains(&cc);
    let base = f.regions.iter().find(|g| here(&g.countries)).map_or(&f.general, |g| &g.voices);
    let dialects: Vec<&Dialect> = f.dialects.iter().filter(|d| here(&d.countries)).collect();
    let mut out: Vec<&'static str> = Vec::new();
    let add = |out: &mut Vec<&'static str>, v: &'static String| {
        if !out.contains(&v.as_str()) {
            out.push(v.as_str());
        }
    };
    for d in dialects.iter().copied().filter(|d| d.lead) {
        d.voices.iter().for_each(|v| add(&mut out, v));
    }
    let lead = out.len();
    for v in base.iter() {
        if out.len() >= PER_REGION.max(lead) {
            break;
        }
        add(&mut out, v);
    }
    for d in dialects.iter().copied().filter(|d| !d.lead) {
        d.voices.iter().for_each(|v| add(&mut out, v));
    }
    out
}

/// What the settings page builds the voice menus from: the list of every
/// country that has one of its own (any other gets `general`), every list by
/// accent or dialect (for the voice search), each dialect voice's dialect,
/// each voice's language and the male voices.
pub(crate) fn settings_json() -> Value {
    let f = file();
    let mut countries: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for cc in f.regions.iter().flat_map(|g| &g.countries).chain(f.dialects.iter().flat_map(|d| &d.countries)) {
        countries.entry(cc.as_str()).or_insert_with(|| for_country(cc));
    }
    let groups: Vec<Value> = f
        .regions
        .iter()
        .map(|g| json!({"tag": g.tag, "countries": g.countries, "voices": g.voices}))
        .chain(f.dialects.iter().map(|d| json!({"tag": d.tag, "countries": d.countries, "voices": d.voices, "dialect": true})))
        .collect();
    let dialects: BTreeMap<&str, &str> =
        f.dialects.iter().flat_map(|d| d.voices.iter().map(move |v| (v.as_str(), d.tag.as_str()))).collect();
    let languages: BTreeMap<&str, &str> =
        f.languages.iter().flat_map(|(code, vs)| vs.iter().map(move |v| (v.as_str(), code.as_str()))).collect();
    json!({
        "countries": countries,
        "general": f.general,
        "groups": groups,
        "dialects": dialects,
        "languages": languages,
        "male": f.male,
        "traits": f.traits,
    })
}

/// Whether `voice` is male, for a voice a list offers or one of the thirty.
pub(crate) fn is_male(voice: &str) -> Option<bool> {
    if let Some((_, _, male)) = crate::voice_preview::VOICES.iter().find(|(n, _, _)| *n == voice) {
        return Some(*male);
    }
    is_listed(voice).then(|| file().male.iter().any(|v| v == voice))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn legacy(v: &str) -> bool {
        crate::voice_preview::VOICES.iter().any(|(n, _, _)| *n == v)
    }

    #[test]
    fn every_voice_is_one_of_the_thirty_or_a_gemini_id() {
        for list in every_list() {
            for v in list {
                if legacy(v) {
                    continue;
                }
                assert!(v.len() <= MAX_ID, "{v}");
                assert!(v.starts_with(|c: char| c.is_ascii_lowercase()), "{v}");
                assert!(v.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'), "{v}");
                // One of the thirty in lower case would not match a saved setting.
                assert!(!crate::voice_preview::VOICES.iter().any(|(n, _, _)| n.eq_ignore_ascii_case(v)), "{v}");
            }
        }
    }

    #[test]
    fn regions_have_ten_voices_half_male() {
        let f = file();
        for (tag, voices) in f.regions.iter().map(|g| (g.tag.as_str(), &g.voices)).chain(std::iter::once(("general", &f.general))) {
            let set: HashSet<_> = voices.iter().collect();
            assert_eq!((voices.len(), set.len()), (PER_REGION, PER_REGION), "{tag}");
            let men = voices.iter().filter(|v| is_male(v) == Some(true)).count();
            assert_eq!(men, PER_REGION / 2, "{tag}");
        }
        // The male list names listed voices only, and agrees with the thirty.
        for v in &f.male {
            assert!(is_listed(v), "{v}");
        }
        for (name, _, male) in crate::voice_preview::VOICES {
            if is_listed(name) {
                assert_eq!(f.male.iter().any(|v| v == *name), *male, "{name}");
            }
        }
    }

    #[test]
    fn every_voice_has_one_language_that_fits_its_id_and_dialect() {
        let f = file();
        let mut seen = HashSet::new();
        for (code, voices) in &f.languages {
            for v in voices {
                assert!(is_listed(v), "{code}: {v} is in no list");
                assert!(seen.insert(v.as_str()), "{v} has two languages");
                if legacy(v) {
                    assert_eq!(code, "en-US", "{v}");
                } else {
                    // `yue-hk-advisor-1` speaks `yue-HK`.
                    assert!(v.starts_with(&format!("{}-", code.to_ascii_lowercase())), "{code}: {v}");
                }
            }
        }
        for list in every_list() {
            for v in list {
                assert!(language_of(v).is_some(), "{v} has no language");
            }
        }
        // A dialect's voices speak it.
        for d in &f.dialects {
            for v in &d.voices {
                let lang = language_of(v).unwrap();
                assert!(lang == d.tag || lang.starts_with(&format!("{}-", d.tag)), "{}: {v} speaks {lang}", d.tag);
            }
        }
        assert_eq!(language_of("yue-hk-advisor-1"), Some("yue-HK"));
        assert_eq!(language_of("yue-hk-concierge-1"), Some("yue-HK"));
        assert_eq!(language_of("Kore"), Some("en-US"));
        assert_eq!(language_of("Puck"), None);
        assert_eq!(settings_json()["languages"]["yue-hk-concierge-1"], "yue-HK");
    }

    /// Every listed Gemini-id voice has a tone, an age and an accent code the
    /// settings pages can word; the thirty older voices have their own words.
    #[test]
    fn every_gemini_id_voice_has_traits_to_be_named_by() {
        let f = file();
        let tones = include_str!("../static/i18n/en.json");
        for list in every_list() {
            for v in list.iter().filter(|v| !legacy(v)) {
                let (tone, age, accent) = f.traits.get(v).unwrap_or_else(|| panic!("{v} has no traits"));
                assert!(tones.contains(&format!("\"vt_{tone}\":")), "{v}: vt_{tone}");
                assert!((10..=90).contains(age) && age % 10 == 0, "{v}: {age}");
                assert!(accent.is_empty() || tones.contains(&format!("\"va_{accent}\":")), "{v}: va_{accent}");
            }
        }
        for v in f.traits.keys() {
            assert!(is_listed(v) && !legacy(v), "{v} has traits but no list");
        }
        assert_eq!(settings_json()["traits"]["en-us-csagent-8"], json!(["confident_clear", 40, "us_east"]));
    }

    #[test]
    fn only_marked_voices_say_what_a_call_speaks() {
        for v in ["yue-hk-advisor-1", "yue-hk-concierge-1", " yue-hk-advisor-1 "] {
            assert!(speaks_cantonese(v), "{v}");
            assert!(!speaks_other_language(v), "{v}");
        }
        // Marked with another language: Mandarin, Japanese, British English,
        // Egyptian Arabic, Swiss German, Javanese.
        for v in ["zh-cn-concierge-1", "ja-jp-csagent-7", "en-gb-csagent-6", "ar-eg-tutor-9", "de-ch-podcaster-1", "jv-id-concierge-1", "ms-my-advisor-1"] {
            assert!(speaks_other_language(v), "{v}");
            assert!(!speaks_cantonese(v), "{v}");
        }
        // Every one of the thirty, listed under en-US or not, marks nothing; nor
        // does a voice no list has, or none.
        for (v, _, _) in crate::voice_preview::VOICES {
            assert!(!speaks_other_language(v) && !speaks_cantonese(v), "{v}");
        }
        assert_eq!(language_of("Charon"), Some("en-US"));
        for v in ["", "Charon", "Puck", "en-us-csagent-999", "yue-hk-unknown-9"] {
            assert!(!speaks_other_language(v) && !speaks_cantonese(v), "{v}");
        }
    }

    #[test]
    fn countries_are_real_and_have_one_accent() {
        let f = file();
        let mut seen = HashSet::new();
        for g in &f.regions {
            for cc in &g.countries {
                assert!(bageo_packs::data::is_country(cc), "{cc}");
                assert!(seen.insert(cc.as_str()), "{cc} is in two lists");
            }
        }
        for d in &f.dialects {
            assert!(!d.voices.is_empty(), "{}", d.tag);
            for cc in &d.countries {
                assert!(bageo_packs::data::is_country(cc), "{cc}");
            }
        }
    }

    #[test]
    fn only_the_dialects_gemini_speaks_natively_are_offered() {
        let tags: Vec<_> = file().dialects.iter().map(|d| d.tag.as_str()).collect();
        assert_eq!(tags, ["yue", "ar-EG", "jv", "de-CH"]);
        // Cantonese voices in Hong Kong, Macau, China and Malaysia, not Singapore.
        for cc in ["hk", "mo", "cn", "my"] {
            assert!(for_country(cc).contains(&"yue-hk-advisor-1"), "{cc}");
            assert!(for_country(cc).contains(&"yue-hk-concierge-1"), "{cc}");
        }
        assert!(!for_country("sg").iter().any(|v| dialect_of(v).is_some()));
        assert!(!for_country("tw").iter().any(|v| dialect_of(v).is_some()));
        assert_eq!(dialect_of("yue-hk-advisor-1"), Some("yue"));
        assert_eq!(dialect_of("jv-id-concierge-1"), Some("jv"));
        assert_eq!(dialect_of("Charon"), None);
    }

    #[test]
    fn a_country_gets_its_own_voices_then_its_dialects() {
        // Its accent, ten.
        let gb = for_country("gb");
        assert_eq!(gb.len(), PER_REGION);
        assert!(gb.iter().all(|v| v.starts_with("en-gb-")));
        // Spanish of Latin America in Mexico and Argentina alike.
        assert_eq!(for_country("mx"), for_country("ar"));
        // Egyptian Arabic is spoken day to day: only its voices.
        let eg = for_country("eg");
        assert_eq!(eg.len(), PER_REGION);
        assert!(eg.iter().all(|v| dialect_of(v) == Some("ar-EG")));
        // Swiss German first, the general voices fill up to ten.
        let ch = for_country("ch");
        assert_eq!(ch.len(), PER_REGION);
        assert_eq!(&ch[..2], ["de-ch-podcaster-1", "de-ch-podcaster-2"]);
        assert!(ch[2..].iter().all(|v| file().general.iter().any(|g| g == v)));
        // Javanese after Indonesia's ten.
        let id = for_country("id");
        assert_eq!(id.len(), PER_REGION + 8);
        assert!(id[..PER_REGION].iter().all(|v| dialect_of(v).is_none()));
        assert!(id[PER_REGION..].iter().all(|v| dialect_of(v) == Some("jv")));
        // Cantonese after China's ten; Hong Kong's list has it already.
        assert_eq!(for_country("cn").len(), PER_REGION + 2);
        assert_eq!(for_country("hk").len(), PER_REGION);
        assert_eq!(for_country("hk")[0], "yue-hk-advisor-1");
        // Portugal offers pt-PT voices; Brazil offers pt-BR voices.
        let pt = for_country("pt");
        assert_eq!(pt.len(), PER_REGION);
        assert!(pt.iter().all(|v| v.starts_with("pt-pt-") && language_of(v) == Some("pt-PT")));
        let br = for_country("br");
        assert_eq!(br.len(), PER_REGION);
        assert!(br.iter().all(|v| v.starts_with("pt-br-") && language_of(v) == Some("pt-BR")));
        // Anywhere else, and in any case.
        let general: Vec<&str> = file().general.iter().map(String::as_str).collect();
        for cc in ["nz", "th", "", "zz"] {
            assert_eq!(for_country(cc), general, "{cc:?}");
        }
        assert_eq!(for_country(" TW "), for_country("tw"));
        for cc in ["tw", "eg", "id", "ch", "cn", "nz"] {
            let l = for_country(cc);
            assert_eq!(l.iter().collect::<HashSet<_>>().len(), l.len(), "{cc}: a voice twice");
        }
    }

    #[test]
    fn the_page_gets_every_country_list_and_the_marks() {
        let v = settings_json();
        assert_eq!(v["countries"]["eg"][0], "ar-eg-assistant-1");
        assert_eq!(v["countries"]["tw"].as_array().map(Vec::len), Some(PER_REGION));
        assert!(v["countries"].get("nz").is_none());
        assert_eq!(v["general"].as_array().map(Vec::len), Some(PER_REGION));
        assert_eq!(v["dialects"]["de-ch-podcaster-2"], "de-CH");
        let groups = v["groups"].as_array().unwrap();
        assert_eq!(groups.len(), file().regions.len() + file().dialects.len());
        assert!(groups.iter().any(|g| g["tag"] == "yue" && g["dialect"] == true));
        assert!(v["male"].as_array().unwrap().iter().any(|m| m == "Charon"));
        assert_eq!(is_male("Kore"), Some(false));
        assert_eq!(is_male("ja-jp-csagent-7"), Some(true));
        assert_eq!(is_male("en-us-csagent-999"), None);
    }
}
