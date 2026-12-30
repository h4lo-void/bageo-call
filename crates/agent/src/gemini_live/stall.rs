// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Pure sales / scam stall judgment: keyword score and the checks that do not touch I/O.

use super::scam_ask::{asks_like_a_scammer, everyday_word, office_names_one, said_hard, soft_asks};
use super::{
    caller_lines, merge_dialogue_fragments, BLIND_FIRST_TURNS, BLIND_FIRST_UNITS, STALL_SCORE_THRESHOLD, STALL_STRONG_WEIGHT,
};

/// The caller's words end on a goodbye the closing words do not have: written in
/// two words, with a particle after it, or a "never mind then". Asked only before
/// a caller judged a scammer has been kept a first time, where a farewell read
/// wrongly costs one line of the stalling.
pub(super) fn says_bye_otherwise(heard: &str) -> bool {
    const BYES: &[&str] = &["خدای حافظ", "farvel da", "καλή συνέχεια", "laissez tomber"];
    let said = heard.to_lowercase();
    let said = said.trim_end_matches(|c: char| !c.is_alphabetic());
    BYES.iter().any(|b| said.ends_with(b))
}

/// Distinct sales/scam keywords in a caller text, strongest first (post-call
/// summary when the summary model is unavailable).
pub(crate) fn stall_keyword_hits(caller_text: &str) -> Vec<String> {
    let mut hits = Vec::new();
    stall_score_add(caller_text, &mut hits);
    hits.sort_by_key(|h| std::cmp::Reverse(stall_keyword_weight(h)));
    hits
}

/// Add new distinct sales/scam keywords found in the caller's words (the scam
/// database's lists of every language, [`crate::scam_db::keyword_hits`]);
/// returns the score they add. `hits` accumulates across the whole call. A word
/// inside a longer one that also hit counts once, as the longer one: 免費 and
/// 試用 in 免費試用, "insurance" in "life insurance", 無料 in 無料体験.
pub(super) fn stall_score_add(caller_text: &str, hits: &mut Vec<String>) -> u32 {
    let found: Vec<(String, u32)> = crate::scam_db::keyword_hits(caller_text)
        .into_iter()
        .map(|h| (h.text, h.weight))
        .collect();
    let longer = |kw: &str, k: &str| k.len() > kw.len() && k.contains(kw);
    let mut add = 0;
    for (kw, w) in &found {
        if hits.contains(kw)
            || found.iter().any(|(k, _)| longer(kw, k))
            || hits.iter().any(|h| longer(kw, h))
        {
            continue;
        }
        hits.push(kw.clone());
        add += w;
    }
    add
}

/// Chinese keywords match anywhere; Latin ones (`line`) only as whole words, so
/// "streamline", "online" or "deadline" do not count as 加 LINE.
#[cfg(test)]
pub(super) fn has_keyword(text: &str, kw: &str) -> bool {
    crate::scam_db::han_contains(text, kw)
}

/// Weight of a sales / scam keyword (0: not one).
pub(super) fn stall_keyword_weight(kw: &str) -> u32 {
    crate::scam_db::keyword(kw).map_or(0, |h| h.weight)
}

/// The keywords ask for a second look: enough of them ([`score_engages`]), or
/// any scam-only one (`hard: true`: OTP, ATM steps, safe account, screen sharing,
/// marketplace escrow verification), an everyday word among those
/// ([`everyday_word`]) included.
pub(super) fn stall_engages(score: u32, hits: &[String]) -> bool {
    hits.iter().any(|h| crate::scam_db::is_hard(h) || everyday_word(h)) || score_engages(score, hits)
}

/// Enough distinct keywords, at least one a clear sales/scam word.
pub(super) fn score_engages(score: u32, hits: &[String]) -> bool {
    score >= STALL_SCORE_THRESHOLD && hits.iter().any(|h| stall_keyword_weight(h) >= STALL_STRONG_WEIGHT)
}

/// Caller follows up on the owner's own matter (a complaint, an investigation
/// result, a repair; the scam database's phrases in every language): never
/// sales / scam stalling — e.g. a bank calling back about a report made at a
/// branch, where 信用卡／轉帳 would otherwise score as a pitch.
pub(crate) fn looks_like_own_matter(caller_text: &str) -> bool {
    crate::scam_db::own_matter(caller_text) && !asks_like_a_scammer(caller_text) && soft_asks(caller_text) == 0
}

/// After the call: the caller was following up on the owner's own matter
/// (never a pitch, whatever the summary says).
pub(crate) fn dialogue_own_matter(dialogue: &str) -> bool {
    looks_like_own_matter(&caller_lines(dialogue))
}

/// After the call: the caller's words (the merged dialogue's 對方 lines) score
/// as a sales / scam call by the same rule as during the call. Catches a pitch
/// the live check missed or judged too late to matter.
#[cfg(test)]
pub(crate) fn dialogue_is_sales(dialogue: &str) -> bool {
    dialogue_is_sales_for(dialogue, false)
}

/// [`dialogue_is_sales`] for a number the owner marked sales / scam or not
/// (`owner_flagged`). An everyday call (a courier, a notice, a card desk checking
/// one purchase: [`ordinary_call`]) is not made one by keywords alone, unless
/// they point to a sales pitch (not on a card desk's purchase check).
pub(crate) fn dialogue_is_sales_for(dialogue: &str, owner_flagged: bool) -> bool {
    let caller = caller_lines(dialogue);
    if caller.trim().is_empty() || looks_like_own_matter(&caller) {
        return false;
    }
    let mut hits = Vec::new();
    let score = stall_score_add(&caller, &mut hits);
    let hard = said_hard(&caller) || office_names_one(&caller) || soft_asks(&caller) > 0;
    // One everyday word (the ATM, a gift card) alone makes no scam call.
    if !hard && !score_engages(score, &hits) && !(owner_flagged && stall_engages(score, &hits)) {
        return false;
    }
    everyday_for_keywords(None, &caller, &hits, hard, owner_flagged).is_none()
}

/// The keywords heard point to a sales pitch ([`crate::scam_db::typology_for_hits`]).
pub(super) fn hits_point_to_sales(hits: &[String]) -> bool {
    crate::scam_db::typology_for_hits(hits)
        .and_then(|t| crate::scam_db::typology(&t))
        .is_some_and(|t| t.category == crate::scam_db::Category::Sales)
}

/// [`ordinary_call`] when the keywords alone decide (no look, or it keeps
/// failing): no everyday call when they point to a sales pitch, unless it is a
/// card desk checking one purchase (a card's name reads as a card sale).
pub(super) fn everyday_for_keywords(
    known: Option<crate::scenario::Scenario>,
    caller: &str,
    hits: &[String],
    hard_hit: bool,
    owner_flagged: bool,
) -> Option<crate::scenario::Scenario> {
    let s = ordinary_call(known, caller, hard_hit, owner_flagged)?;
    (s == crate::scenario::Scenario::BankVerify || !hits_point_to_sales(hits)).then_some(s)
}

/// The caller has said words only scammers say ([`crate::scam_db::has_hard_hit`]:
/// a code, a transfer, a "safe account"…) anywhere in the call so far.
/// `transcript`: the session's raw transcript; only the caller's (對方) lines
/// count, the AI saying "I can't give you a code" does not. Keywords are no
/// longer scored once stalling started, so this is how words said later count.
/// Any such word, an everyday one too: whether an urgent call may dial the
/// owner goes by this, and is better refused than dialed for a scammer.
pub(crate) fn caller_said_scam_words(transcript: &str) -> bool {
    let caller = caller_lines(&merge_dialogue_fragments(transcript));
    crate::scam_db::has_hard_hit(&caller) || asks_like_a_scammer(&caller)
}

/// After the call: the caller's words in `transcript` (the session's raw
/// transcript) back a sales / scam judgement — keywords that cross the line
/// ([`stall_engages`]) or a word only scammers say. Not: the judgement rested on
/// the look alone. A lone weak keyword does not count: the owner calling from
/// another number says 「是我」 / "it's me" too.
pub(crate) fn caller_words_back_a_scam(transcript: &str) -> bool {
    let caller = caller_lines(&merge_dialogue_fragments(transcript));
    if crate::scam_db::has_hard_hit(&caller) || asks_like_a_scammer(&caller) {
        return true;
    }
    let mut hits = Vec::new();
    let score = stall_score_add(&caller, &mut hits);
    stall_engages(score, &hits)
}

/// Whether the call is still watched for sales / scam (keywords, the second
/// look, blind looks). A trusted caller (saved contact, whitelisted or marked
/// safe: [`crate::stall_review::CallerContext::trusted`]) never is.
pub(super) fn sales_look_open(has_stall: bool, stall_on: bool, stall_detected: bool, own_matter: bool, in_ivr: bool, trusted: bool) -> bool {
    has_stall && !stall_on && !stall_detected && !own_matter && !in_ivr && !trusted
}

/// The call is an everyday one that keywords alone must not make sales / scam
/// ([`crate::scenario::ordinary`]): `known`, what a look named; `caller`, all of
/// the caller's side so far. Never after words only scammers say (`hard_hit`) or
/// on a number the owner marked sales / scam.
pub(super) fn ordinary_call(
    known: Option<crate::scenario::Scenario>,
    caller: &str,
    hard_hit: bool,
    owner_flagged: bool,
) -> Option<crate::scenario::Scenario> {
    if hard_hit || owner_flagged || said_hard(caller) || office_names_one(caller) || soft_asks(caller) > 0 {
        return None;
    }
    crate::scenario::ordinary(known, caller)
}

/// A caller whose call is never looked at for sales / scam (trusted, or on the
/// owner's own matter): one look a call only for what it is about, once they
/// have said what they want ([`BLIND_FIRST_TURNS`] turns or [`BLIND_FIRST_UNITS`]),
/// when nothing named it yet and looks without keywords are on (`setting_on`).
pub(super) fn scenario_look_due(asked: bool, named: bool, setting_on: bool, turns: u32, units: usize) -> bool {
    setting_on && !asked && !named && (turns >= BLIND_FIRST_TURNS || units >= BLIND_FIRST_UNITS)
}
