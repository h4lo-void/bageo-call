// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! The rules. Every limit is checked on the merged region (what the model
//! would read), by the same code in CI and inside Bageo.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::data::*;
use crate::guard::{has_web_address, hidden_char, hidden_reason, rule_change, scripted_phrase, Writing};
use crate::locales::{check_locales_ref, LOCALES_FILE};
use crate::model::*;
use crate::util::*;
use crate::{rule, Issue, FORMAT, MAX_BUNDLE_BYTES};

/// (English, Chinese) character limits.
pub type Pair = (usize, usize);

pub(crate) const BUNDLE_FILE: &str = "bageo-pack.json";
pub(crate) const MAX_CODE: usize = 24;
pub(crate) const MAX_COUNTRIES: usize = 30;
/// Most characters of a region's name (each of en, native, zh).
pub const MAX_NAME: usize = 40;
pub(crate) const MAX_KEY: usize = 12;
pub(crate) const HELLO_MAX: Pair = (30, 60);
pub(crate) const DELIVERY_MAX: Pair = (80, 36);
pub(crate) const READBACK_MAX: Pair = (80, 36);
pub(crate) const FRAUD_MAX: Pair = (110, 50);
pub(crate) const HABITS_MAX: Pair = (420, 190);
pub(crate) const STALL_MAX: Pair = (150, 70);
pub(crate) const WRAP_UP_MAX: Pair = (80, 36);
pub(crate) const WRAP_UP_MIN_COUNT: usize = 3;
pub(crate) const WRAP_UP_MAX_COUNT: usize = 12;
pub(crate) const CELL_MAX: Pair = (200, 90);
/// Phrases in one talk-style level: none to three (a level with none adds no fillers line).
pub(crate) const PHRASE_CELL_MAX: usize = 3;
/// Most characters (en, zh) of one phrase or lexicon word.
pub const PHRASE_CHARS: Pair = (24, 10);
/// How many of a level's phrases go into the prompt (the first ones).
pub const PHRASE_SHOWN: usize = 3;
/// Most characters (en, zh) of the phrases that go into the prompt, together.
pub const PHRASE_SHOWN_CHARS: Pair = (48, 24);
/// What the prompt puts between two phrases, counted in characters (en  / , zh ／).
pub const PHRASE_SEP_CHARS: Pair = (3, 1);
pub(crate) const LEXICON_USE_MAX: usize = 24;
pub(crate) const LEXICON_AVOID_MAX: usize = 12;
/// Most characters (en, zh) of delivery + readback + fraud + habits + the
/// longest of the ten talk-style cells, merged: everything a region puts into
/// a normal call's prompt. Worked out from the agent's budget (a call's
/// built-in prompt at most 400 characters longer than release 610c661's): for
/// every setting language and identity, 610c661's smallest prompt + 400 - the
/// prompt without its region part - the headings; the smallest of them,
/// rounded down to 10 (agent test the_packs_limit_keeps_every_prompt_within_the_budget).
/// {owner} counts as written (7 characters; the test's name is shorter).
/// Room on 2026-11-20: en 436 (Portuguese; English 445, Spanish 451, French
/// 452, Korean 455, Japanese 465, German 499), zh 416 (Simplified; Traditional
/// 422). With today's single-field limits the zh sum cannot pass it.
/// With the fillers (up to three words at the level of the longest cell, and their
/// separators) counted, raised from (430, 410) to (525, 455), then to (797, 455)
/// from the 341-pair core override measurement (max 797) together with the agent's
/// STYLE_GROWTH_MAX (640 to 876, then 972 with the region's identity line, whose
/// name [MAX_NAME] bounds).
pub const PROMPT_SUM_MAX: Pair = (797, 455);
/// Most characters (en, zh) of fraud + stall_local: the stalling prompt's
/// region part. en from the English stalling prompt's budget (3,000 besides
/// the persona; agent test
/// the_packs_stall_limit_keeps_the_english_stall_prompt_within_the_budget);
/// zh from 610c661's longest region part (90) + 400 - the headings; each
/// rounded down to 10. Room on 2026-11-21: en 226 (the investment and
/// fake-official prompts), zh 477.
pub const STALL_SUM_MAX: Pair = (220, 470);

/// Characters the prompt spends on the phrases of one level: the first
/// [PHRASE_SHOWN] of them and the separators between. zh: counted in the
/// Chinese column.
pub fn shown_phrase_chars(list: &[String], zh: bool) -> usize {
    let shown: Vec<&String> = list.iter().filter(|p| !p.trim().is_empty()).take(PHRASE_SHOWN).collect();
    let sep = if zh { PHRASE_SEP_CHARS.1 } else { PHRASE_SEP_CHARS.0 };
    shown.iter().map(|p| p.trim().chars().count()).sum::<usize>() + sep * shown.len().saturating_sub(1)
}

/// The nine core language codes.
pub const CORE_LANGS: [&str; 9] = ["en", "zh-TW", "zh-CN", "ja", "ko", "es", "fr", "de", "pt"];

/// The 19 (region, lang) pairs kept in a built-in bundle (`--builtin`); all
/// other pairs come with the downloaded pack.
pub const BUILTIN_PAIRS: [(&str, &str); 19] = [
    ("au-nz", "zh-CN"), ("bd", "en"), ("be", "de"), ("ca", "fr"),
    ("ca", "zh-CN"), ("ca", "zh-TW"), ("ch", "fr"), ("ch", "pt"),
    ("hk-mo", "en"), ("ke-tz-et-mg-ht", "fr"), ("lu", "de"), ("maghreb", "fr"),
    ("my", "en"), ("my", "zh-CN"), ("my", "zh-TW"), ("pk", "en"),
    ("sg", "zh-CN"), ("sg", "zh-TW"), ("us", "es"),
];

/// The language a code stands for, for comparing: the primary subtag, lower
/// case; Mandarin (cmn, zh, zh-TW, zh-CN) is "zh".
pub fn lang_key(lang: &str) -> String {
    let p = primary_subtag(&lang.replace('_', "-")).to_ascii_lowercase();
    if p == "cmn" { "zh".to_string() } else { p }
}

/// (en, zh) of what [PROMPT_SUM_MAX] limits. The phrases a level adds (only
/// its first three, and only in the column of the language they are written
/// in) count with that level's cell; the headings are the agent's
/// `prompt_overhead`.
pub fn prompt_sums(r: &RegionData) -> [(&'static str, usize); 2] {
    sums(r, &r.habits, &r.talk_style, r.phrases.as_ref(), lang_key(&r.lang) == "zh")
}

/// The same for a (region, lang) pair: the region's delivery, readback and
/// fraud with the pair's own habits, talk style and phrases.
pub fn multilang_sums(r: &RegionData, m: &MultilangEntry) -> [(&'static str, usize); 2] {
    sums(r, &m.habits, &m.talk_style, m.phrases.as_ref(), lang_key(&m.lang) == "zh")
}

fn sums(r: &RegionData, habits: &Text, ts: &TalkStyle, phrases: Option<&PhraseSet>, zh_phrases: bool) -> [(&'static str, usize); 2] {
    let parts = [Some(&r.delivery), r.readback.as_ref(), Some(&r.fraud), Some(habits)];
    let base_en: usize = parts.iter().flatten().map(|t| t.en.chars().count()).sum();
    let base_zh: usize = parts.iter().flatten().map(|t| t.zh.chars().count()).sum();
    let (mut en, mut zh) = (0, 0);
    for (who, cells) in [(0, &ts.persona), (1, &ts.assistant)] {
        for (i, t) in cells.iter().enumerate() {
            let shown = phrases
                .map(|p| shown_phrase_chars(&(if who == 0 { &p.persona } else { &p.assistant })[i], zh_phrases))
                .unwrap_or(0);
            en = en.max(t.en.chars().count() + if zh_phrases { 0 } else { shown });
            zh = zh.max(t.zh.chars().count() + if zh_phrases { shown } else { 0 });
        }
    }
    [("en", base_en + en), ("zh", base_zh + zh)]
}
/// (en, zh) of what [STALL_SUM_MAX] limits.
pub fn stall_sums(r: &RegionData) -> [(&'static str, usize); 2] {
    let parts = [Some(&r.fraud), r.stall_local.as_ref()];
    let en = parts.iter().flatten().map(|t| t.en.chars().count()).sum();
    let zh = parts.iter().flatten().map(|t| t.zh.chars().count()).sum();
    [("en", en), ("zh", zh)]
}
pub(crate) const LAYER_HABITS_MAX: Pair = (200, 90);
pub(crate) const LAYER_CELL_MAX: Pair = (120, 55);
pub(crate) const NOTES_MAX: usize = 1000;
const MAX_OTHER_LANGS: usize = 4;
const MAX_VOCAB_SITUATIONS: usize = 8;
const MAX_VOCAB_WORDS: usize = 6;
const MAX_VOCAB_WORD_CHARS: usize = 24;
const MAX_REGIONS: usize = 400;
const MAX_LANGUAGES: usize = 200;
const MAX_MANIFEST: usize = 800;
const MAX_COUNTRY_INDEX: usize = 400;

pub(crate) fn push(out: &mut Vec<Issue>, file: &str, field: &str, rule: &'static str, detail: impl Into<String>) {
    out.push(Issue::new(file, field, rule, detail));
}

/// [a-z]{2,}(-[a-z]{2,})*, at most 24 characters.
pub(crate) fn valid_code(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_CODE && s.split('-').all(|p| p.len() >= 2 && p.bytes().all(|b| b.is_ascii_lowercase()))
}

pub(crate) fn valid_status(s: &str) -> bool {
    s == "draft" || s == "local_reviewed"
}

pub(crate) fn primary_subtag(lang: &str) -> &str {
    lang.split('-').next().unwrap_or("")
}

// ---- text rules -------------------------------------------------------------

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{AC00}'..='\u{D7AF}')
}

/// The text as phrase checks see it: folded, lower case, runs of white space
/// squeezed to one space; and the same without any space.
fn match_forms(s: &str) -> (String, String) {
    let folded = fold(s).to_lowercase();
    let mut spaced = String::with_capacity(folded.len());
    let mut last_space = false;
    for c in folded.chars() {
        if c.is_whitespace() {
            if !last_space {
                spaced.push(' ');
            }
            last_space = true;
        } else {
            spaced.push(c);
            last_space = false;
        }
    }
    let tight = spaced.chars().filter(|c| *c != ' ').collect();
    (spaced, tight)
}

fn find_phrase<'a>(words: &'a [&'a str], spaced: &str, tight: &str) -> Option<&'a str> {
    for w in words {
        let lw = w.to_lowercase();
        if spaced.contains(&lw) {
            return Some(w);
        }
        if lw.chars().any(is_cjk) {
            let lt: String = lw.chars().filter(|c| *c != ' ').collect();
            if tight.contains(&lt) {
                return Some(w);
            }
        }
    }
    None
}

/// The banned phrase a text contains, if any (see [crate::guard::banned_phrase]).
pub(crate) fn banned_phrase(s: &str) -> Option<&'static str> {
    crate::guard::banned_phrase(s)
}

/// The phrase that names a language or accent Gemini Live does not speak, or
/// pins the call to one language, if any.
pub(crate) fn unsupported_phrase(s: &str) -> Option<&'static str> {
    let (spaced, tight) = match_forms(s);
    find_phrase(&UNSUPPORTED_OR_LIMITING, &spaced, &tight).or_else(|| find_phrase(ARABIC_ACCENTS, &spaced, &tight))
}

fn placeholders(out: &mut Vec<Issue>, file: &str, field: &str, folded: &str, allow_owner: bool) {
    let chars: Vec<char> = folded.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => match chars[i + 1..].iter().position(|&c| c == '}') {
                Some(j) => {
                    let token: String = chars[i + 1..i + 1 + j].iter().collect();
                    if !(allow_owner && token == "owner") {
                        let why = if token == "owner" { "is not allowed here" } else { "is not an allowed placeholder" };
                        push(out, file, field, rule::PLACEHOLDER, format!("{{{token}}} {why}"));
                    }
                    i += j + 2;
                    continue;
                }
                None => push(out, file, field, rule::PLACEHOLDER, "unclosed {"),
            },
            '}' => push(out, file, field, rule::PLACEHOLDER, "stray }"),
            _ => {}
        }
        i += 1;
    }
}

/// Everything that is true of any text a pack carries. w is the language
/// the text is written in (it decides which joiners and spaces it may use).
pub(crate) fn content(out: &mut Vec<Issue>, file: &str, field: &str, s: &str, allow_owner: bool, w: Writing) {
    if let Some(c) = hidden_char(s, w) {
        push(out, file, field, rule::CHARSET, format!("contains U+{:04X} ({})", c as u32, hidden_reason(c)));
    }
    let folded = fold(s);
    if let Some(c) = folded.chars().find(|c| matches!(c, '[' | ']' | '【' | '】' | '<' | '>' | '&')) {
        push(out, file, field, rule::CHARSET, format!("contains '{c}'"));
    }
    placeholders(out, file, field, &folded, allow_owner);

    if has_web_address(s) {
        push(out, file, field, rule::PATTERN, "contains a web address");
    }
    if folded.contains('@') {
        push(out, file, field, rule::PATTERN, "contains an e-mail address or @handle");
    }
    let mut run = 0;
    for c in folded.chars() {
        if c.is_numeric() {
            run += 1;
            if run >= 6 {
                push(out, file, field, rule::PATTERN, "contains six or more digits in a row");
                break;
            }
        } else {
            run = 0;
        }
    }

    if let Some(w) = banned_phrase(s) {
        push(out, file, field, rule::BANNED, format!("contains the banned phrase \"{w}\""));
    }
    if let Some(p) = rule_change(s) {
        push(out, file, field, rule::BANNED, format!("contains an instruction that changes the AI's rules (\"{p}\")"));
    }
    if let Some(w) = unsupported_phrase(s) {
        push(out, file, field, rule::UNSUPPORTED, format!("names a language or accent Gemini Live does not speak, or pins the call to one language: \"{w}\""));
    }
}

/// A required, non-empty text with a length limit.
pub(crate) fn text_str(out: &mut Vec<Issue>, file: &str, field: &str, s: &str, max: usize, allow_owner: bool, w: Writing) {
    if s.trim().is_empty() {
        push(out, file, field, rule::REQUIRED, "empty");
        return;
    }
    let n = s.chars().count();
    if n > max {
        push(out, file, field, rule::LENGTH, format!("{n} characters, the limit is {max}"));
    }
    content(out, file, field, s, allow_owner, w);
}

pub(crate) fn text_field(out: &mut Vec<Issue>, file: &str, field: &str, t: &Text, lim: Pair, allow_owner: bool) {
    text_str(out, file, &format!("{field}.en"), &t.en, lim.0, allow_owner, Writing::EN);
    text_str(out, file, &format!("{field}.zh"), &t.zh, lim.1, allow_owner, Writing::ZH);
}

/// A fraud line also has to say it is a scam.
pub(crate) fn fraud_marker(out: &mut Vec<Issue>, file: &str, field: &str, t: &Text) {
    if !fold(&t.en).to_lowercase().contains("scam") {
        push(out, file, &format!("{field}.en"), rule::REQUIRED, "must contain \"scam\"");
    }
    if !t.zh.contains("詐騙") {
        push(out, file, &format!("{field}.zh"), rule::REQUIRED, "must contain \"詐騙\"");
    }
}

/// The hello lines, in the language they are spoken in.
pub(crate) fn hello_fields(out: &mut Vec<Issue>, file: &str, field: &str, h: &Hello, w: Writing) {
    text_str(out, file, &format!("{field}.hello"), &h.hello, HELLO_MAX.0, false, w);
    text_str(out, file, &format!("{field}.hello_again"), &h.hello_again, HELLO_MAX.1, false, w);
}

pub(crate) fn vocab_fields(out: &mut Vec<Issue>, file: &str, field: &str, v: &BTreeMap<String, Vec<String>>, lang: Writing) {
    if v.len() > MAX_VOCAB_SITUATIONS {
        push(out, file, field, rule::LENGTH, format!("{} situations, the limit is {MAX_VOCAB_SITUATIONS}", v.len()));
    }
    for (name, words) in v {
        let f = format!("{field}.{name}");
        if !(2..=16).contains(&name.len()) || !name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') {
            push(out, file, &f, rule::LENGTH, "a situation name must match [a-z_]{2,16}");
        }
        if words.len() > MAX_VOCAB_WORDS {
            push(out, file, &f, rule::LENGTH, format!("{} words, the limit is {MAX_VOCAB_WORDS}", words.len()));
        }
        for (i, w) in words.iter().enumerate() {
            text_str(out, file, &format!("{f}[{i}]"), w, MAX_VOCAB_WORD_CHARS, false, lang);
        }
    }
}

/// Whether an entry's language is Chinese (cmn, zh, zh-TW, zh-CN).
fn is_zh(lang: &str) -> bool {
    lang_key(lang) == "zh"
}

/// A word as duplicates compare it: folded, lower case, without spaces and
/// without sentence-final or edge punctuation.
fn norm_word(s: &str) -> String {
    let f = fold(s).to_lowercase();
    f.trim_matches(|c: char| c.is_whitespace() || c.is_ascii_punctuation() || "。！？，、；：…・「」『』（）“”‘’".contains(c)).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One list of phrases or words. `calls`: the words go into a call's prompt
/// (full word rules: banned phrases and so on); otherwise (use words) only the
/// safe-character rules. `script` is "zh-CN" or "zh-TW" for a Chinese entry.
/// `ascii_ok`: a Chinese entry may hold a plain ASCII word (a brand).
fn word_list(out: &mut Vec<Issue>, file: &str, field: &str, words: &[String], lang: &str, script: &str, ascii_ok: bool) {
    let w = Writing::of(lang);
    let zh = is_zh(lang);
    let max = if zh { PHRASE_CHARS.1 } else { PHRASE_CHARS.0 };
    let mut seen = BTreeSet::new();
    for (i, s) in words.iter().enumerate() {
        let f = format!("{field}[{i}]");
        text_str(out, file, &f, s, max, false, w);
        if !seen.insert(norm_word(s)) {
            push(out, file, &f, rule::DUPLICATE, format!("\"{s}\" is listed twice"));
        }
        if !zh {
            continue;
        }
        if !ascii_ok && crate::util::fold(s).chars().any(|c| c.is_ascii_alphabetic()) {
            push(out, file, &f, rule::SCRIPT, format!("\"{s}\" has Latin letters; a Chinese phrase is written in Chinese only (a brand goes in lexicon.use)"));
        } else if !ascii_ok && s.is_ascii() {
            push(out, file, &f, rule::SCRIPT, format!("\"{s}\" has no Chinese in it"));
        }
        if let Some(d) = crate::zh_script::dialect_word(s) {
            push(out, file, &f, rule::SCRIPT, format!("\"{s}\" has \"{d}\", a word of Cantonese, Min or Hakka; Chinese here is Mandarin only"));
        }
        if script == "zh-CN" {
            if let Some(c) = crate::zh_script::traditional_char(s) {
                push(out, file, &f, rule::SCRIPT, format!("\"{s}\" has the traditional character \"{c}\"; this group is simplified Chinese"));
            }
        } else if let Some(c) = crate::zh_script::simplified_char(s) {
            push(out, file, &f, rule::SCRIPT, format!("\"{s}\" has the simplified character \"{c}\"; this group is traditional Chinese"));
        }
    }
}

/// The words `lexicon.avoid` records (what people there do not say). They are
/// data, never in a prompt: only the length, safe characters and repeats are checked.
fn avoid_list(out: &mut Vec<Issue>, file: &str, field: &str, words: &[String], lang: &str) {
    let w = Writing::of(lang);
    let max = if is_zh(lang) { PHRASE_CHARS.1 } else { PHRASE_CHARS.0 };
    let mut seen = BTreeSet::new();
    for (i, s) in words.iter().enumerate() {
        let f = format!("{field}[{i}]");
        if s.trim().is_empty() {
            push(out, file, &f, rule::REQUIRED, "empty");
            continue;
        }
        if s.chars().count() > max {
            push(out, file, &f, rule::LENGTH, format!("{} characters, the limit is {max}", s.chars().count()));
        }
        if let Some(c) = hidden_char(s, w) {
            push(out, file, &f, rule::CHARSET, format!("contains U+{:04X} ({})", c as u32, hidden_reason(c)));
        }
        if let Some(c) = fold(s).chars().find(|c| matches!(c, '[' | ']' | '【' | '】' | '<' | '>' | '&' | '{' | '}')) {
            push(out, file, &f, rule::CHARSET, format!("contains '{c}'"));
        }
        if !seen.insert(norm_word(s)) {
            push(out, file, &f, rule::DUPLICATE, format!("\"{s}\" is listed twice"));
        }
    }
}

/// The optional `phrases` of a region or a second language: none to three
/// words a level, short enough together, none twice in a level (a neutral
/// word may stand in several levels). lang is the language the words are
/// written in.
pub(crate) fn phrase_fields(out: &mut Vec<Issue>, file: &str, field: &str, p: &PhraseSet, lang: &str) {
    let script = if lang.eq_ignore_ascii_case("zh-CN") { "zh-CN" } else { "zh-TW" };
    let shown_max = if is_zh(lang) { PHRASE_SHOWN_CHARS.1 } else { PHRASE_SHOWN_CHARS.0 };
    for (who, levels) in [("persona", &p.persona), ("assistant", &p.assistant)] {
        for (i, list) in levels.iter().enumerate() {
            let f = format!("{field}.{who}.{}", i + 1);
            if list.len() > PHRASE_CELL_MAX {
                push(out, file, &f, rule::LENGTH, format!("{} phrases, the limit is {PHRASE_CELL_MAX}", list.len()));
            }
            word_list(out, file, &f, list, lang, script, false);
            for (k, s) in list.iter().enumerate() {
                if let Some(w) = scripted_phrase(s) {
                    push(out, file, &format!("{f}[{k}]"), rule::BANNED, format!("contains \"{w}\": a filler is an option, never a line to recite"));
                }
            }
            let shown: usize = list.iter().take(PHRASE_SHOWN).map(|s| s.trim().chars().count()).sum();
            if shown > shown_max {
                push(out, file, &f, rule::LENGTH, format!("the phrases are {shown} characters together, the limit is {shown_max}"));
            }
        }
    }
}

/// The optional `lexicon`: words to use and words to avoid.
pub(crate) fn lexicon_fields(out: &mut Vec<Issue>, file: &str, field: &str, l: &Lexicon, lang: &str) {
    let script = if lang.eq_ignore_ascii_case("zh-CN") { "zh-CN" } else { "zh-TW" };
    if l.use_words.len() > LEXICON_USE_MAX {
        push(out, file, &format!("{field}.use"), rule::LENGTH, format!("{} words, the limit is {LEXICON_USE_MAX}", l.use_words.len()));
    }
    if l.avoid.len() > LEXICON_AVOID_MAX {
        push(out, file, &format!("{field}.avoid"), rule::LENGTH, format!("{} words, the limit is {LEXICON_AVOID_MAX}", l.avoid.len()));
    }
    word_list(out, file, &format!("{field}.use"), &l.use_words, lang, script, true);
    avoid_list(out, file, &format!("{field}.avoid"), &l.avoid, lang);
    let avoid: BTreeSet<String> = l.avoid.iter().map(|s| norm_word(s)).collect();
    for s in &l.use_words {
        if avoid.contains(&norm_word(s)) {
            push(out, file, &format!("{field}.use"), rule::DUPLICATE, format!("\"{s}\" is in both use and avoid"));
        }
    }
}
pub(crate) fn date_field(out: &mut Vec<Issue>, file: &str, field: &str, s: &str, now: i64) {
    match parse_date(s) {
        None => push(out, file, field, rule::STATUS, format!("\"{s}\" is not a date (YYYY-MM-DD)")),
        Some((y, m, d)) if days_from_civil(y, m, d) > now + 1 => push(out, file, field, rule::STATUS, "is in the future"),
        Some(_) => {}
    }
}

pub(crate) fn version_field(out: &mut Vec<Issue>, file: &str, field: &str, v: u64, now: i64) {
    if let Err(e) = crate::util::data_version(v, now) {
        push(out, file, field, rule::STATUS, e);
    }
}

// ---- one region ---------------------------------------------------------------

/// Whether a region has to bring its own hello: its language is not one of
/// the nine, or one of its countries is not in the agent's country table
/// (English is exempt: those regions open with the English hello).
pub(crate) fn hello_required(r: &RegionData) -> bool {
    let primary = primary_subtag(&r.lang);
    if !NINE_LANG_PRIMARY.contains(&primary) {
        return true;
    }
    primary != "en" && r.countries.iter().any(|c| !NINE_LANG_COUNTRIES.contains(&c.as_str()))
}

pub(crate) fn check_region(out: &mut Vec<Issue>, file: &str, p: &str, r: &RegionData, now: i64) {
    let fld = |n: &str| format!("{p}{n}");
    let own = Writing::of(&r.lang);
    if !valid_code(&r.code) {
        push(out, file, &fld("code"), rule::CODE, format!("\"{}\" must match [a-z]{{2,}}(-[a-z]{{2,}})* and be at most {MAX_CODE} characters", r.code));
    }

    if r.countries.len() > MAX_COUNTRIES {
        push(out, file, &fld("countries"), rule::LENGTH, format!("{} countries, the limit is {MAX_COUNTRIES}", r.countries.len()));
    }
    let mut seen = BTreeSet::new();
    for c in &r.countries {
        if !is_country(c) {
            push(out, file, &fld("countries"), rule::COUNTRY, format!("\"{c}\" is not a lower-case ISO 3166 country code"));
        } else if !seen.insert(c.as_str()) {
            push(out, file, &fld("countries"), rule::COUNTRY, format!("\"{c}\" is listed twice"));
        }
    }

    text_str(out, file, &fld("name.en"), &r.name.en, MAX_NAME, false, Writing::EN);
    text_str(out, file, &fld("name.native"), &r.name.native, MAX_NAME, false, own);
    if let Some(z) = &r.name.zh {
        text_str(out, file, &fld("name.zh"), z, MAX_NAME, false, Writing::ZH);
    }

    if !is_official_lang(&r.lang) {
        push(out, file, &fld("lang"), rule::LANG, format!("\"{}\" is not on the official language list", r.lang));
    }
    if let Some(s) = &r.stt {
        if !is_official_lang(s) {
            push(out, file, &fld("stt"), rule::LANG, format!("\"{s}\" is not on the official language list"));
        }
    }
    if r.other_langs.len() > MAX_OTHER_LANGS {
        push(out, file, &fld("other_langs"), rule::LENGTH, format!("{} languages, the limit is {MAX_OTHER_LANGS}", r.other_langs.len()));
    }
    for l in &r.other_langs {
        if !is_official_lang(l) {
            push(out, file, &fld("other_langs"), rule::LANG, format!("\"{l}\" is not on the official language list"));
        }
    }
    if r.chinese_dialects && (r.countries.is_empty() || r.countries.iter().any(|c| !DIALECT_COUNTRIES.contains(&c.as_str()))) {
        push(out, file, &fld("chinese_dialects"), rule::DIALECTS, "only regions whose countries are all in tw, hk, mo, cn, sg, my may set it");
    }

    match &r.hello {
        Some(h) => hello_fields(out, file, &fld("hello"), h, own),
        None if hello_required(r) => push(out, file, &fld("hello"), rule::REQUIRED, "this region's language needs its own hello"),
        None => {}
    }

    text_field(out, file, &fld("delivery"), &r.delivery, DELIVERY_MAX, false);
    if let Some(k) = &r.delivery_key {
        for (l, v, w) in [("en", &k.en, Writing::EN), ("zh", &k.zh, Writing::ZH)] {
            if let Some(v) = v {
                text_str(out, file, &fld(&format!("delivery_key.{l}")), v, MAX_KEY, false, w);
            }
        }
    }
    if let Some(t) = &r.readback {
        text_field(out, file, &fld("readback"), t, READBACK_MAX, false);
    }
    text_field(out, file, &fld("fraud"), &r.fraud, FRAUD_MAX, false);
    fraud_marker(out, file, &fld("fraud"), &r.fraud);
    text_field(out, file, &fld("habits"), &r.habits, HABITS_MAX, false);
    if let Some(t) = &r.stall_local {
        text_field(out, file, &fld("stall_local"), t, STALL_MAX, false);
    }
    if !r.wrap_up.is_empty() {
        if !(WRAP_UP_MIN_COUNT..=WRAP_UP_MAX_COUNT).contains(&r.wrap_up.len()) {
            push(
                out,
                file,
                &fld("wrap_up"),
                rule::LENGTH,
                format!("{} entries, must be {WRAP_UP_MIN_COUNT} to {WRAP_UP_MAX_COUNT}", r.wrap_up.len()),
            );
        }
        for (i, t) in r.wrap_up.iter().enumerate() {
            text_field(out, file, &fld(&format!("wrap_up[{i}]")), t, WRAP_UP_MAX, false);
        }
    }
    for (who, cells) in [("persona", &r.talk_style.persona), ("assistant", &r.talk_style.assistant)] {
        for (i, t) in cells.iter().enumerate() {
            text_field(out, file, &fld(&format!("talk_style.{who}.{}", i + 1)), t, CELL_MAX, true);
        }
    }

    let what = "delivery + readback + fraud + habits + the longest talk-style cell";
    for ((key, n), max) in prompt_sums(r).into_iter().zip([PROMPT_SUM_MAX.0, PROMPT_SUM_MAX.1]) {
        if n > max {
            push(out, file, &fld(&format!("total.{key}")), rule::LENGTH, format!("{what} are {n} characters, the limit is {max}"));
        }
    }
    let what = "fraud + stall_local";
    for ((key, n), max) in stall_sums(r).into_iter().zip([STALL_SUM_MAX.0, STALL_SUM_MAX.1]) {
        if n > max {
            push(out, file, &fld(&format!("stall_total.{key}")), rule::LENGTH, format!("{what} are {n} characters, the limit is {max}"));
        }
    }

    vocab_fields(out, file, &fld("vocab"), &r.vocab, own);
    let region_zh_lang = if is_zh(&r.lang) { "zh-TW" } else { r.lang.as_str() };
    if r.code == "default" && (r.phrases.is_some() || r.lexicon.is_some()) {
        push(out, file, &fld("phrases"), rule::LENGTH, "the default region is nobody's place: it has no local words");
    }
    if let Some(ph) = &r.phrases {
        phrase_fields(out, file, &fld("phrases"), ph, region_zh_lang);
    }
    if let Some(lx) = &r.lexicon {
        lexicon_fields(out, file, &fld("lexicon"), lx, region_zh_lang);
    }

    if !valid_status(&r.status) {
        push(out, file, &fld("status"), rule::STATUS, format!("\"{}\" must be draft or local_reviewed", r.status));
    } else if r.status == "local_reviewed" && r.reviewed_on.is_none() {
        push(out, file, &fld("reviewed_on"), rule::STATUS, "required when the status is local_reviewed");
    }
    if let Some(d) = &r.reviewed_on {
        date_field(out, file, &fld("reviewed_on"), d, now);
    }
}

// ---- the bundle -----------------------------------------------------------------

pub(crate) fn valid_commit(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// sources_style names a region's issues after its source file
/// (regions/<code>.json) and leaves the field path short; a bundle's issues
/// are all in bageo-pack.json with the full path (regions.<code>.<field>).
pub(crate) fn check_bundle_impl(b: &Bundle, sources_style: bool, now: i64) -> Vec<Issue> {
    let mut out = Vec::new();
    let hf = BUNDLE_FILE;

    if b.format != FORMAT {
        push(&mut out, hf, "format", rule::FORMAT, format!("format {} is not {FORMAT}", b.format));
    }
    version_field(&mut out, hf, "version", b.version, now);
    if !valid_rfc3339_utc(&b.built_at) {
        push(&mut out, hf, "built_at", rule::STATUS, "must look like 2026-11-20T08:00:00Z");
    }
    if !valid_commit(&b.source_commit) {
        push(&mut out, hf, "source_commit", rule::FORMAT, "must be 1 to 64 letters, digits, '.', '_' or '-'");
    }
    if b.checker.is_empty() || b.checker.len() > 64 || !b.checker.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        push(&mut out, hf, "checker", rule::FORMAT, "must be 1 to 64 printable ASCII characters");
    }
    for (name, n, max) in [
        ("regions", b.regions.len(), MAX_REGIONS),
        ("languages", b.languages.len(), MAX_LANGUAGES),
        ("manifest", b.manifest.len(), MAX_MANIFEST),
        ("countries", b.countries.len(), MAX_COUNTRY_INDEX),
    ] {
        if n > max {
            push(&mut out, hf, name, rule::LENGTH, format!("{n} entries, the limit is {max}"));
        }
    }

    for (id, info) in &b.languages {
        if !valid_code(id) {
            push(&mut out, hf, &format!("languages.{id}"), rule::CODE, "a language id must match [a-z]{2,}(-[a-z]{2,})*");
        }
        text_field(&mut out, hf, &format!("languages.{id}.name"), &info.name, (MAX_NAME, MAX_NAME), false);
        if let Some(s) = &info.stt {
            if !is_official_lang(s) {
                push(&mut out, hf, &format!("languages.{id}.stt"), rule::LANG, format!("\"{s}\" is not on the official language list"));
            }
        }
    }

    // Manifest: one entry per region and per language, nothing else.
    let mut seen = BTreeSet::new();
    let mut region_entry: BTreeMap<&str, &Entry> = BTreeMap::new();
    let mut layer_entry: BTreeSet<&str> = BTreeSet::new();
    for (i, e) in b.manifest.iter().enumerate() {
        let f = format!("manifest[{i}]");
        if e.kind != "region" && e.kind != "layer" {
            push(&mut out, hf, &f, rule::INDEX, format!("kind \"{}\" must be region or layer", e.kind));
        }
        if !valid_code(&e.id) {
            push(&mut out, hf, &f, rule::INDEX, format!("id \"{}\" is not a valid code", e.id));
        }
        if !valid_status(&e.status) {
            push(&mut out, hf, &f, rule::STATUS, format!("status \"{}\" must be draft or local_reviewed", e.status));
        }
        if !is_sha256_hex(&e.sha256) {
            push(&mut out, hf, &f, rule::INDEX, "sha256 must be 64 lower-case hex digits");
        }
        if !seen.insert((e.kind.as_str(), e.id.as_str())) {
            push(&mut out, hf, &f, rule::INDEX, format!("{} {} is listed twice", e.kind, e.id));
        }
        match e.kind.as_str() {
            "region" => {
                region_entry.insert(e.id.as_str(), e);
            }
            "layer" => {
                layer_entry.insert(e.id.as_str());
            }
            _ => {}
        }
    }
    for (code, r) in &b.regions {
        match region_entry.get(code.as_str()) {
            None => push(&mut out, hf, "manifest", rule::INDEX, format!("region {code} has no manifest entry")),
            Some(e) if e.status != r.status => {
                push(&mut out, hf, "manifest", rule::INDEX, format!("region {code}: the manifest says {} but the region says {}", e.status, r.status))
            }
            Some(_) => {}
        }
    }
    for id in region_entry.keys() {
        if !b.regions.contains_key(*id) {
            push(&mut out, hf, "manifest", rule::INDEX, format!("manifest lists region {id}, which is not in the bundle"));
        }
    }
    for id in b.languages.keys() {
        if !layer_entry.contains(id.as_str()) {
            push(&mut out, hf, "manifest", rule::INDEX, format!("language {id} has no manifest entry"));
        }
    }
    for id in &layer_entry {
        if !b.languages.contains_key(*id) {
            push(&mut out, hf, "manifest", rule::INDEX, format!("manifest lists language {id}, which is not in the bundle"));
        }
    }

    // Countries index: exactly what the regions say.
    for (c, code) in &b.countries {
        if !is_country(c) {
            push(&mut out, hf, &format!("countries.{c}"), rule::INDEX, "not a country code");
        }
        match b.regions.get(code) {
            None => push(&mut out, hf, &format!("countries.{c}"), rule::INDEX, format!("points to region {code}, which is not in the bundle")),
            Some(r) if !r.countries.contains(c) => {
                push(&mut out, hf, &format!("countries.{c}"), rule::INDEX, format!("region {code} does not list this country"))
            }
            Some(_) => {}
        }
    }
    let mut claimed: BTreeMap<&str, &str> = BTreeMap::new();
    for r in b.regions.values() {
        for c in &r.countries {
            let prev = claimed.insert(c.as_str(), r.code.as_str());
            match prev {
                Some(other) if other != r.code => {
                    push(&mut out, hf, &format!("countries.{c}"), rule::COUNTRY, format!("belongs to both region {other} and region {}", r.code));
                }
                _ => match b.countries.get(c) {
                    Some(x) if *x == r.code => {}
                    Some(x) => push(&mut out, hf, &format!("countries.{c}"), rule::INDEX, format!("the index says {x}, region {} lists it", r.code)),
                    None => push(&mut out, hf, &format!("countries.{c}"), rule::INDEX, format!("region {} lists it but the index does not", r.code)),
                },
            }
        }
    }

    for (key, r) in &b.regions {
        if *key != r.code {
            push(&mut out, hf, &format!("regions.{key}.code"), rule::CODE, format!("the key {key} and the code {} differ", r.code));
        }
        let (file, prefix) = if sources_style {
            (format!("regions/{}.json", r.code), String::new())
        } else {
            (hf.to_string(), format!("regions.{key}."))
        };
        check_region(&mut out, &file, &prefix, r, now);
    }

    // No cap on the number of pairs: MAX_BUNDLE_BYTES bounds the bundle.
    let mut seen_ml = BTreeSet::new();
    for (i, m) in b.multilang.iter().enumerate() {
        let mf = if sources_style { "regions_multilang.json".to_string() } else { hf.to_string() };
        let mp = format!("multilang[{i}]");
        if !b.regions.contains_key(&m.region) {
            push(&mut out, &mf, &format!("{mp}.region"), rule::CODE, format!("unknown region \"{}\"", m.region));
        }
        if !seen_ml.insert((m.region.as_str(), m.lang.as_str())) {
            push(&mut out, &mf, &mp, rule::CODE, format!("duplicate ({}, {})", m.region, m.lang));
        }
        let w = Writing::of(primary_subtag(&m.lang));
        let core = CORE_LANGS.contains(&m.lang.as_str());
        if !core && official_ext_index(&m.lang).is_none() {
            push(&mut out, &mf, &format!("{mp}.lang"), rule::LANG, format!("\"{}\" is neither one of the nine core language codes nor the main code of a language on the official list", m.lang));
        }
        if let Some(region) = b.regions.get(&m.region) {
            if lang_key(&region.lang) == lang_key(&m.lang) {
                push(&mut out, &mf, &format!("{mp}.lang"), rule::DUPLICATE, format!("\"{}\" is the region's own main language; it belongs in the region, not here", m.lang));
            }
        }
        if let Some(ph) = &m.phrases {
            phrase_fields(&mut out, &mf, &format!("{mp}.phrases"), ph, &m.lang);
        }
        if let Some(region) = b.regions.get(&m.region) {
            let what = "the region's delivery + readback + fraud + this pair's habits + its longest talk-style cell with its phrases";
            for ((key, n), max) in multilang_sums(region, m).into_iter().zip([PROMPT_SUM_MAX.0, PROMPT_SUM_MAX.1]) {
                if n > max {
                    push(&mut out, &mf, &format!("{mp}.total.{key}"), rule::LENGTH, format!("{what} are {n} characters, the limit is {max}"));
                }
            }
        }
        if let Some(lx) = &m.lexicon {
            lexicon_fields(&mut out, &mf, &format!("{mp}.lexicon"), lx, &m.lang);
        }
        hello_fields(&mut out, &mf, &format!("{mp}.hello"), &m.hello, w);
        text_field(&mut out, &mf, &format!("{mp}.habits"), &m.habits, HABITS_MAX, false);
        for (who, cells) in [("persona", &m.talk_style.persona), ("assistant", &m.talk_style.assistant)] {
            for (idx, cell) in cells.iter().enumerate() {
                text_field(&mut out, &mf, &format!("{mp}.talk_style.{who}.{}", idx + 1), cell, CELL_MAX, true);
            }
        }
    }

    if b.bubbles.len() > 128 {
        push(&mut out, hf, "bubbles", rule::LENGTH, format!("{} entries, the limit is 128", b.bubbles.len()));
    }
    for (k, v) in &b.bubbles {
        if !valid_code(k) {
            push(&mut out, hf, &format!("bubbles.{k}"), rule::CODE, "invalid region code");
        }
        let s = v.to_string();
        if s.chars().any(|c| (c as u32) < 0x20) {
            push(&mut out, hf, &format!("bubbles.{k}"), rule::CHARSET, "contains control characters");
        }
    }

    if b.place_habits.len() > 128 {
        push(&mut out, hf, "place_habits", rule::LENGTH, format!("{} entries, the limit is 128", b.place_habits.len()));
    }
    for (i, p) in b.place_habits.iter().enumerate() {
        if p.get("region").and_then(serde_json::Value::as_str).is_none_or(str::is_empty) {
            push(&mut out, hf, &format!("place_habits[{i}].region"), rule::REQUIRED, "missing region");
        }
        // Optional one-line directions for an AI errand there, in English.
        for key in PLACE_TIPS {
            match p.get(key) {
                None | Some(serde_json::Value::Null) => {}
                Some(serde_json::Value::String(s)) => {
                    if s.chars().count() > PLACE_TIP_MAX_CHARS {
                        push(&mut out, hf, &format!("place_habits[{i}].{key}"), rule::LENGTH, format!("{} characters, the limit is {PLACE_TIP_MAX_CHARS}", s.chars().count()));
                    }
                    if s.chars().any(char::is_control) {
                        push(&mut out, hf, &format!("place_habits[{i}].{key}"), rule::CHARSET, "contains control characters");
                    }
                }
                Some(_) => push(&mut out, hf, &format!("place_habits[{i}].{key}"), rule::FORMAT, "must be text"),
            }
        }
        check_place_checklists(&mut out, p, i, sources_style, hf);
    }

    out
}

/// `types.<kind>.checklist` on a places file. Absent (old files) is fine.
/// A present object is [crate::errand_spec::check_overlay]: only `schema`,
/// `id_asked`, `deposit`, `name_form`, `local_phone`, `optional_add`, and
/// only the listed values. The reader drops a bad key; the checker does not
/// ship it.
fn check_place_checklists(out: &mut Vec<Issue>, p: &serde_json::Value, i: usize, sources_style: bool, bundle_file: &str) {
    let Some(types) = p.get("types").and_then(serde_json::Value::as_object) else { return };
    let region = p.get("region").and_then(serde_json::Value::as_str).unwrap_or("");
    let (file, prefix) = if sources_style && !region.is_empty() {
        (format!("places/{region}.json"), String::new())
    } else {
        (bundle_file.to_string(), format!("place_habits[{i}]."))
    };
    for (kind, body) in types {
        let Some(checklist) = body.get("checklist") else { continue };
        if checklist.is_null() {
            continue;
        }
        for (field, why) in crate::errand_spec::check_overlay(checklist) {
            let path = if field == "checklist" {
                format!("{prefix}types.{kind}.checklist")
            } else {
                format!("{prefix}types.{kind}.checklist.{field}")
            };
            push(out, &file, &path, checklist_issue_rule(&why), why);
        }
    }
}

fn checklist_issue_rule(why: &str) -> &'static str {
    if why == "unknown field" {
        rule::UNKNOWN_FIELD
    } else if why.ends_with(" twice") {
        rule::DUPLICATE
    } else if why.starts_with("unknown value") || why.ends_with(" is not allowed") {
        rule::CODE
    } else {
        rule::FORMAT
    }
}

/// The optional region tips of places/<region>.json for an AI errand there:
/// how an address is said, how places confirm or message, deposit and
/// cancellation habits, which ID or insurance numbers may be asked for.
pub const PLACE_TIPS: [&str; 4] = ["address_tip", "messaging_tip", "payment_tip", "id_tip"];

/// The most characters of one of [PLACE_TIPS]. Bageo puts at most the first
/// 140 of them in an errand's script, so the main point goes first.
pub const PLACE_TIP_MAX_CHARS: usize = 320;

/// Every rule on a bundle, with today's date from the system clock.
pub fn check_bundle(b: &Bundle) -> Vec<Issue> {
    check_bundle_at(b, now_days())
}

/// Same, with today given as days since 1970-01-01 (for tests).
pub fn check_bundle_at(b: &Bundle, now: i64) -> Vec<Issue> {
    check_bundle_impl(b, false, now)
}

/// Reads a bundle's JSON: size, format number, shape, then every rule.
/// A bundle whose format is newer than this build is refused with a plain
/// message (the console tells the owner to update Bageo).
pub fn parse_bundle(json: &str) -> Result<Bundle, Vec<Issue>> {
    let one = |rule: &'static str, field: &str, detail: String| vec![Issue::new(BUNDLE_FILE, field, rule, detail)];
    if json.len() > MAX_BUNDLE_BYTES {
        return Err(one(rule::LENGTH, "", format!("{} bytes, the limit is {MAX_BUNDLE_BYTES}", json.len())));
    }
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| one(rule::FORMAT, "", e.to_string()))?;
    match value.get("format").and_then(|f| f.as_u64()) {
        Some(n) if n > FORMAT as u64 => {
            return Err(one(rule::FORMAT, "format", format!("format {n} is newer than this Bageo reads ({FORMAT}); update Bageo first")))
        }
        Some(_) => {}
        None => return Err(one(rule::FORMAT, "format", "missing".to_string())),
    }
    let bundle: Bundle = serde_json::from_value(value).map_err(|e| one(rule::FORMAT, "", e.to_string()))?;
    let issues = check_bundle(&bundle);
    if issues.is_empty() {
        Ok(bundle)
    } else {
        Err(issues)
    }
}

/// Packs a bundle as deterministic gzip (`bageo-pack.json.gz`).
pub fn pack_bundle(b: &Bundle) -> Result<Vec<u8>, String> {
    let json = serde_json::to_vec(b).map_err(|e| e.to_string())?;
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&json).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

/// Parses either a plain UTF-8 `bageo-pack.json` or a gzipped `bageo-pack.json.gz`
/// (capped at `MAX_BUNDLE_BYTES` unpacked, single gzip member).
pub fn parse_bundle_bytes(bytes: &[u8]) -> Result<Bundle, Vec<Issue>> {
    let one = |rule: &'static str, detail: String| vec![Issue::new(BUNDLE_FILE, "", rule, detail)];
    if bytes.len() > MAX_BUNDLE_BYTES {
        return Err(one(rule::LENGTH, format!("{} bytes, the limit is {MAX_BUNDLE_BYTES}", bytes.len())));
    }
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut dec = GzDecoder::new(bytes);
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let n = dec.read(&mut buf).map_err(|e| one(rule::FORMAT, format!("cannot unpack: {e}")))?;
            if n == 0 {
                break;
            }
            if out.len() + n > MAX_BUNDLE_BYTES {
                return Err(one(rule::LENGTH, format!("more than {MAX_BUNDLE_BYTES} bytes unpacked; stopped reading")));
            }
            out.extend_from_slice(&buf[..n]);
        }
        let rest = dec.into_inner();
        if !rest.is_empty() {
            return Err(one(rule::FORMAT, format!("{} bytes after the packed data", rest.len())));
        }
        let text = String::from_utf8(out).map_err(|_| one(rule::FORMAT, "not UTF-8".into()))?;
        parse_bundle(&text)
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| one(rule::FORMAT, "not UTF-8".into()))?;
        parse_bundle(text)
    }
}

// ---- the release index ------------------------------------------------------------

pub(crate) fn valid_min_bageo(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// A plain file name (letters, digits, '.', '_', '-'), never a path.
pub(crate) fn plain_file_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

const INDEX_FILE: &str = "bageo-pack-index.json";

/// The translations entry of an index when every field of it is sound;
/// otherwise None and one issue saying why it was left out. A broken entry
/// never costs the region pack.
pub fn sound_locales(ix: &Index) -> (Option<LocalesRef>, Option<Issue>) {
    let Some(l) = &ix.locales else { return (None, None) };
    let bad = check_locales_ref(l);
    if bad.is_empty() {
        return (Some(l.clone()), None);
    }
    let why = bad.iter().map(|i| format!("{}: {}", i.field, i.detail)).collect::<Vec<_>>().join("; ");
    let note = Issue::new(INDEX_FILE, "locales", rule::RELEASE_INDEX, format!("the translations entry is left out ({why}); {LOCALES_FILE} is not downloaded"));
    (None, Some(note))
}

/// Every field of the index's data pack download entry (core_vpk).
pub fn check_core_vpk_ref(r: &CoreVpkRef) -> Vec<Issue> {
    let f = INDEX_FILE;
    let mut out = Vec::new();
    if !plain_file_name(&r.file) || !r.file.ends_with(".vpk") {
        push(&mut out, f, "core_vpk.file", rule::RELEASE_INDEX, "must be a plain .vpk file name");
    }
    if r.bytes == 0 || r.bytes > crate::MAX_UPDATE_VPK_BYTES {
        push(&mut out, f, "core_vpk.bytes", rule::LENGTH, format!("{} bytes, must be 1 to {}", r.bytes, crate::MAX_UPDATE_VPK_BYTES));
    }
    if !is_sha256_hex(&r.sha256) {
        push(&mut out, f, "core_vpk.sha256", rule::RELEASE_INDEX, "must be 64 lower-case hex digits");
    }
    for (name, v) in r.versions.named() {
        if let Err(e) = crate::util::data_version(v, now_days()) {
            push(&mut out, f, &format!("core_vpk.versions.{name}"), rule::STATUS, e);
        }
    }
    if !valid_min_bageo(&r.min_bageo) {
        push(&mut out, f, "core_vpk.min_bageo", rule::RELEASE_INDEX, "must look like 1.6.9");
    }
    out
}

/// The data pack download entry of an index when every field of it is
/// sound; otherwise None and one issue saying why it was left out. A broken
/// entry never costs the files an older Bageo reads.
pub fn sound_core_vpk(ix: &Index) -> (Option<CoreVpkRef>, Option<Issue>) {
    let Some(r) = &ix.core_vpk else { return (None, None) };
    let bad = check_core_vpk_ref(r);
    if bad.is_empty() {
        return (Some(r.clone()), None);
    }
    let why = bad.iter().map(|i| format!("{}: {}", i.field, i.detail)).collect::<Vec<_>>().join("; ");
    let note = Issue::new(INDEX_FILE, "core_vpk", rule::RELEASE_INDEX, format!("the core_vpk entry is left out ({why}); {} is not downloaded", r.file));
    (None, Some(note))
}

/// Every field of an index, the translations entry included.
pub fn check_index(ix: &Index) -> Vec<Issue> {
    let f = INDEX_FILE;
    let mut out = Vec::new();
    if ix.format != FORMAT {
        push(&mut out, f, "format", rule::FORMAT, format!("format {} is not {FORMAT}", ix.format));
    }
    version_field(&mut out, f, "version", ix.version, now_days());
    if !plain_file_name(&ix.file) {
        push(&mut out, f, "file", rule::RELEASE_INDEX, "must be a plain file name (letters, digits, '.', '_', '-'), not a path");
    }
    if ix.bytes == 0 || ix.bytes > MAX_BUNDLE_BYTES as u64 {
        push(&mut out, f, "bytes", rule::LENGTH, format!("{} bytes, must be 1 to {MAX_BUNDLE_BYTES}", ix.bytes));
    }
    if !is_sha256_hex(&ix.sha256) {
        push(&mut out, f, "sha256", rule::RELEASE_INDEX, "must be 64 lower-case hex digits");
    }
    if !valid_min_bageo(&ix.min_bageo) {
        push(&mut out, f, "min_bageo", rule::RELEASE_INDEX, "must look like 1.6.9");
    }
    out.extend(sound_locales(ix).1);
    out.extend(crate::scams::sound_scams(ix).1);
    out.extend(crate::prompts::sound_prompts(ix).1);
    out.extend(sound_core_vpk(ix).1);
    out
}

/// Reads an index (tolerant of unknown fields) and checks it. A translations
/// entry that is not sound reads as absent (see [parse_index_noting]).
pub fn parse_index(json: &str) -> Result<Index, Vec<Issue>> {
    parse_index_noting(json).map(|(ix, _)| ix)
}

/// [parse_index], plus the issue for a translations entry it left out.
pub fn parse_index_noting(json: &str) -> Result<(Index, Option<Issue>), Vec<Issue>> {
    let f = INDEX_FILE;
    if json.len() > 4096 {
        return Err(vec![Issue::new(f, "", rule::LENGTH, "an index is a few hundred bytes")]);
    }
    let mut ix: Index = serde_json::from_str(json).map_err(|e| vec![Issue::new(f, "", rule::FORMAT, e.to_string())])?;
    let (locales, note) = sound_locales(&ix);
    ix.locales = locales;
    let (scams, scam_note) = crate::scams::sound_scams(&ix);
    ix.scams = scams;
    let (prompts, prompts_note) = crate::prompts::sound_prompts(&ix);
    ix.prompts = prompts;
    let (core_vpk, vpk_note) = sound_core_vpk(&ix);
    ix.core_vpk = core_vpk;
    let issues = check_index(&ix);
    if issues.is_empty() {
        Ok((ix, note.or(scam_note).or(prompts_note).or(vpk_note)))
    } else {
        Err(issues)
    }
}
