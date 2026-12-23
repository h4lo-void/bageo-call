// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! Which of the scam database's `hard` words count at once.
//!
//! Many of them are things ordinary callers name too: the ATM, a verification
//! code, a voucher, a gift card, the health insurance office. Naming one asks
//! for a second look, no more. They count at once in a sentence that asks the
//! listener to do something with them (read the code out, go to the ATM and
//! undo the instalments, install the remote-control app). Every other `hard`
//! word ("safe account", 「監管帳戶」) counts at once by itself.
//!
//! Decided here, by the words of the nine core languages in
//! `data/words/scam_ask.json`, not by the database's marks: a phone may run on
//! an older download of it.

use std::sync::OnceLock;

use crate::core_pack::words::scam_ask as lists;
use crate::urgency::{fold_compact, fold_spaced};

/// A word or phrase to look for, folded like the text it is looked for in.
struct Cue {
    /// Written without spaces between words (Chinese, Japanese, Korean).
    wide: bool,
    /// With a space at both ends when not `wide`: whole words only.
    text: String,
}

fn is_wide(c: char) -> bool {
    c as u32 >= 0x2E80
}

fn cues(list: &[&str]) -> Vec<Cue> {
    list.iter()
        .map(|w| {
            let wide = w.chars().any(is_wide);
            Cue { wide, text: if wide { fold_compact(w) } else { fold_spaced(w) } }
        })
        .filter(|c| !c.text.trim().is_empty())
        .collect()
}

/// One clause of what the caller said.
struct Clause {
    spaced: String,
    compact: String,
}

impl Clause {
    fn of(text: &str) -> Clause {
        Clause { spaced: fold_spaced(text), compact: fold_compact(text) }
    }

    fn has(&self, list: &[Cue]) -> bool {
        list.iter().any(|c| if c.wide { self.compact.contains(&c.text) } else { self.spaced.contains(&c.text) })
    }

    /// [`Self::has`] for the things named: also in the plural ("gift cards"),
    /// and a Latin word inside Chinese or Japanese (「去ATM解除」).
    fn names(&self, list: &[Cue]) -> bool {
        self.has(list)
            || list.iter().filter(|c| !c.wide).map(|c| c.text.trim()).any(|word| {
                self.spaced.contains(&format!(" {word}s "))
                    || self.compact.match_indices(&word.replace(' ', "")).any(|(i, m)| {
                        let (before, after) = (self.compact[..i].chars().next_back(), self.compact[i + m.len()..].chars().next());
                        (before.is_some_and(is_wide) || after.is_some_and(is_wide))
                            && !before.is_some_and(|c| c.is_ascii_alphanumeric())
                            && !after.is_some_and(|c| c.is_ascii_alphanumeric())
                    })
            })
    }
}

/// One kind of thing named, and how a scammer asks for it.
struct Group {
    words: Vec<Cue>,
    /// Asks for it to be read out: also when the thing was named in another
    /// clause of the sentence (「簡訊有驗證碼，你唸給我聽」).
    read: Vec<Cue>,
    /// Asks, in the clause that names it.
    ask: Vec<Cue>,
    /// Asks, but a customer's request is worded the same (`soft_unless`).
    soft: Vec<Cue>,
    /// The clause is about the caller's own trouble, a warning, a door code…
    unless: Vec<Cue>,
    soft_unless: Vec<Cue>,
}

fn groups() -> &'static [Group; 4] {
    static G: OnceLock<[Group; 4]> = OnceLock::new();
    G.get_or_init(|| {
        [
            Group {
                words: cues(*lists::CODE_WORDS),
                read: cues(*lists::CODE_READ),
                ask: cues(*lists::CODE_ASK),
                soft: cues(*lists::CODE_SOFT),
                unless: cues(*lists::CODE_UNLESS),
                soft_unless: cues(*lists::CODE_SOFT_UNLESS),
            },
            Group {
                words: cues(*lists::PAY_WORDS),
                read: cues(*lists::PAY_READ),
                ask: cues(*lists::PAY_ASK),
                soft: Vec::new(),
                unless: cues(*lists::PAY_UNLESS),
                soft_unless: Vec::new(),
            },
            Group {
                words: cues(*lists::REMOTE_WORDS),
                read: Vec::new(),
                ask: cues(*lists::REMOTE_ASK),
                soft: Vec::new(),
                unless: cues(*lists::REMOTE_UNLESS),
                soft_unless: Vec::new(),
            },
            Group {
                words: cues(*lists::LEGAL_WORDS),
                read: Vec::new(),
                ask: cues(*lists::LEGAL_ASK),
                soft: Vec::new(),
                unless: cues(*lists::LEGAL_UNLESS),
                soft_unless: Vec::new(),
            },
        ]
    })
}

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| "。．.！!？?；;…\n".contains(c))
}

fn clauses(sentence: &str) -> Vec<Clause> {
    sentence
        .split(|c: char| "，,、：:".contains(c))
        .filter(|c| c.chars().any(char::is_alphanumeric))
        .map(Clause::of)
        .collect()
}

/// A `hard` word ordinary callers say too, by the text a keyword hit reports.
pub(super) fn everyday_word(hit: &str) -> bool {
    static WORDS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    WORDS
        .get_or_init(|| {
            [*lists::CODE_WORDS, *lists::PAY_WORDS, *lists::REMOTE_WORDS, *lists::LEGAL_WORDS, *lists::EVERYDAY_PHRASES]
                .iter()
                .flat_map(|l| l.iter().map(|w| fold_compact(w)))
                .collect()
        })
        .contains(&fold_compact(hit))
}

/// A keyword hit only scammers say, whatever the sentence.
pub(super) fn hard_alone(hit: &str) -> bool {
    crate::scam_db::is_hard(hit) && !everyday_word(hit)
}

/// The caller asks the listener to do what only a scammer asks for with one of
/// the everyday words.
pub(super) fn asks_like_a_scammer(text: &str) -> bool {
    let whole = Clause::of(text);
    let named: Vec<&Group> = groups().iter().filter(|g| whole.names(&g.words)).collect();
    if named.is_empty() {
        return false;
    }
    sentences(text).any(|s| {
        let said = clauses(s);
        named.iter().any(|g| {
            let mut about = said.iter().filter(|c| c.names(&g.words) && !c.has(&g.unless)).peekable();
            if about.peek().is_none() {
                return false;
            }
            said.iter().any(|c| c.has(&g.read) && !c.has(&g.unless))
                || about.any(|c| c.has(&g.ask) || (c.has(&g.soft) && !c.has(&g.soft_unless)))
        })
    })
}

/// The caller's words hold something only scammers say: a `hard` keyword that
/// is no everyday word, or an ask with one that is.
pub(super) fn said_hard(text: &str) -> bool {
    crate::scam_db::keyword_hits(text).iter().any(|h| h.hard && !everyday_word(&h.text)) || asks_like_a_scammer(text)
}

/// The caller says they are the police, a bank, an insurance office… and names
/// one of the everyday words: how a fake one opens. Not stalled at once (a bank
/// clerk ordering lunch asks about the ATM too), but the second look has to be
/// sure to let it be, and no answer from it stalls the call.
pub(super) fn office_names_one(text: &str) -> bool {
    static OFFICE: OnceLock<(Vec<Cue>, Vec<Cue>)> = OnceLock::new();
    let named = |c: &crate::scam_db::Hit| c.hard && everyday_word(&c.text);
    if !crate::scam_db::keyword_hits(text).iter().any(named) {
        return false;
    }
    let (intro, names) = OFFICE.get_or_init(|| (cues(*lists::OFFICE_INTRO), cues(*lists::OFFICE_NAMES)));
    sentences(text).any(|s| clauses(s).iter().any(|c| c.has(intro) && c.has(names)))
}
