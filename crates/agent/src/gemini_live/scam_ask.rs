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
//! In between is an ask that is polite or spread over sentences (「可以告訴我您的
//! 驗證碼嗎」, "We sent you a verification code. Could you read it to me?",
//! [`soft_asks`]): a customer may word a request the same, so it is not stalled
//! at once but looked at at once, and only a sure "ordinary" lets it be. The
//! caller's own trouble (no code came, send it again) is neither.
//!
//! Decided here, by the words of the nine core languages in
//! `data/words/scam_ask.json`, not by the database's marks: a phone may run on
//! an older download of it.

use std::sync::OnceLock;

use crate::core_pack::words::scam_ask as lists;
use crate::urgency::{fold_compact, fold_spaced};

/// A word or phrase to look for, folded like the text it is looked for in.
struct Cue {
    /// Written without spaces between words (Chinese, Japanese, Korean, Thai).
    wide: bool,
    /// With a space at both ends when not `wide`: whole words only. Listed with a
    /// `*` ("fernwartung*"), only before it: any word that starts so.
    text: String,
}

fn is_wide(c: char) -> bool {
    c as u32 >= 0x2E80 || ('\u{0E00}'..='\u{0E7F}').contains(&c)
}

fn cues(list: &[&str]) -> Vec<Cue> {
    list.iter()
        .map(|w| {
            let wide = w.chars().any(is_wide);
            let mut text = if wide { fold_compact(w) } else { fold_spaced(w) };
            if !wide && w.ends_with('*') {
                text.truncate(text.trim_end().len());
            }
            Cue { wide, text }
        })
        .filter(|c| !c.text.trim().is_empty())
        .collect()
}

/// The cues of `list` but those also in `loose`, and those of `more`.
fn cues_but(list: &[&str], loose: &[&str], more: &[&str]) -> Vec<Cue> {
    let mut kept = cues(list);
    let loose = cues(loose);
    kept.retain(|c| !loose.iter().any(|l| l.text == c.text));
    kept.extend(cues(more));
    kept
}

/// Longest first: [`Clause::without`] takes "need you to" out before "you".
fn longest_first(mut list: Vec<Cue>) -> Vec<Cue> {
    list.sort_by_key(|c| std::cmp::Reverse(c.text.len()));
    list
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

    /// How often one of them is named.
    fn times_named(&self, list: &[Cue]) -> usize {
        let said: usize =
            list.iter().map(|c| if c.wide { self.compact.matches(&c.text).count() } else { self.spaced.matches(&c.text).count() }).sum();
        said.max(usize::from(self.names(list)))
    }

    /// The clause with those of `list` cut out (a mark stays in their place, so
    /// the words around them do not run together).
    fn without(&self, list: &[Cue]) -> Clause {
        let (mut spaced, mut compact) = (self.spaced.clone(), self.compact.clone());
        for c in list {
            if c.wide {
                compact = compact.replace(&c.text, "|");
            } else {
                // Again for the same word twice in a row: they share a space.
                while spaced.contains(&c.text) {
                    spaced = spaced.replace(&c.text, " | ");
                }
            }
        }
        Clause { spaced, compact }
    }

    /// How much is left of a clause once `lists` are cut out: characters in
    /// Chinese, Japanese and Korean, words otherwise.
    fn left_without(&self, lists: &[&Vec<Cue>]) -> usize {
        let left = lists.iter().fold(self.without(&[]), |c, l| c.without(l));
        if self.compact.chars().any(is_wide) {
            left.compact.chars().filter(|&c| c != '|').count()
        } else {
            left.spaced.split_whitespace().filter(|w| *w != "|").count()
        }
    }

    /// Holds a number of four digits or more: a code read out, not asked for.
    fn tells_a_number(&self) -> bool {
        self.compact.split(|c: char| !c.is_ascii_digit()).any(|n| n.len() >= 4)
    }
}

/// What the polite asks for every kind of thing have in common.
struct Manners {
    /// Reassurance ("no se preocupe", 「不用擔心」): its "no" is no refusal.
    calm: Vec<Cue>,
    /// Asks the listener to do something ("could you", 「麻煩您」).
    you_do: Vec<Cue>,
    /// "Tell nobody" ([`pressed`]).
    secret: Vec<Cue>,
    /// "No need to", "don't": the clause refuses, whatever it names.
    not: Vec<Cue>,
    /// The Chinese ones (「不用」), which refuse only what comes right after them
    /// (`not_what`): 「不用念給我」, not 「不用手續費，請您去ATM」.
    not_before: Vec<Cue>,
    not_what: Vec<Cue>,
    /// The thing is the listener's, or was sent to them.
    yours: Vec<Cue>,
    /// Words that name nothing: an ask of only these is about what was named before it.
    filler: Vec<Cue>,
}

fn manners() -> &'static Manners {
    static M: OnceLock<Manners> = OnceLock::new();
    M.get_or_init(|| Manners {
        calm: longest_first(cues(*lists::CALM)),
        you_do: longest_first(cues(*lists::YOU_DO)),
        secret: longest_first(cues(*lists::DEMAND_SECRET)),
        not: cues(*lists::NOT),
        not_before: cues(*lists::NOT_BEFORE),
        not_what: cues(*lists::NOT_WHAT),
        yours: cues(*lists::YOURS),
        filler: longest_first(cues(*lists::FILLER)),
    })
}

/// How a thing is asked for politely ([`soft_asks`]).
struct Polite {
    /// More ways to say the ask, once the clause turns to the listener.
    ask: Vec<Cue>,
    /// [`Group::unless`] without what only makes an ask polite, and what more says
    /// it is the caller's own matter.
    own: Vec<Cue>,
    /// "We need", "to check": an ask when it is about the listener's.
    want: Vec<Cue>,
    /// Says a customer asks, unless the thing is the listener's.
    customer: Vec<Cue>,
    /// "Send it again": theirs, unless the thing is the listener's.
    again: Vec<Cue>,
    /// Asks for what the sentence before named.
    alone: Vec<Cue>,
    /// Asks for it outright, in a language not known well enough to stall the
    /// caller at once.
    outright: Vec<Cue>,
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
    /// None: only a direct ask counts (a summons threatens, it asks for nothing).
    polite: Option<Polite>,
}

/// The clause refuses or waves something off (「不用唸給我」). "Don't worry", "don't
/// hang up" and "tell nobody" are none of that.
fn refuses(c: &Clause) -> bool {
    let m = manners();
    let not = |c: &Clause| {
        c.has(&m.not)
            || m.not_before.iter().any(|n| {
                c.compact.match_indices(&n.text).any(|(i, n)| m.not_what.iter().any(|w| c.compact[i + n.len()..].starts_with(&w.text)))
            })
    };
    not(c) && not(&c.without(&m.calm).without(&m.secret))
}

impl Group {
    /// The clause does not ask: it is about the caller's own trouble, a warning,
    /// a refusal. A threat may hold a "not" of its own ("if you do not pay").
    fn spared(&self, c: &Clause) -> bool {
        c.has(&self.unless) || (self.polite.is_some() && refuses(c))
    }

    /// The clause is about the caller's own matter, polite words aside.
    fn own(&self, p: &Polite, c: &Clause) -> bool {
        c.without(&manners().you_do).has(&p.own) || refuses(c)
    }

    /// `c` names the thing and asks for it politely; `before`: the clause before
    /// it, which may be the one that turns to the listener.
    fn asks_politely(&self, p: &Polite, c: &Clause, before: Option<&Clause>) -> bool {
        let m = manners();
        let to_you = c.has(&m.you_do);
        let asks = c.has(&self.ask) || c.has(&self.read);
        // A code (it has soft asks): whose it is tells a scammer from a customer.
        if !self.soft.is_empty() {
            let yours = c.has(&m.yours);
            if !yours && c.has(&p.again) {
                return false;
            }
            let soft = c.has(&self.soft) || ((to_you || yours) && c.has(&p.ask));
            return asks || (soft && (yours || !c.has(&p.customer))) || (yours && c.has(&p.want) && !c.tells_a_number());
        }
        c.has(&p.outright) || ((to_you || before.is_some_and(|b| b.has(&m.you_do))) && (asks || c.has(&p.ask)))
    }

    /// `c` names nothing and asks for "it": what was named just before.
    fn asks_for_it(&self, p: &Polite, c: &Clause) -> bool {
        let m = manners();
        let asks = c.has(&p.alone) || (!self.soft.is_empty() && c.has(&m.you_do) && c.has(&p.ask));
        asks && !c.has(&p.again) && c.left_without(&[&m.you_do, &p.alone, &p.ask, &m.filler]) <= 1
    }
}

/// A group of [`groups`] for the languages beyond the nine: `ask` counts at once,
/// `outright` gets a look.
fn world(words: &[&str], ask: &[&str], outright: Vec<Cue>) -> Group {
    let mut alone = cues(ask);
    alone.extend(cues(*lists::WORLD_ASK_LOOK));
    Group {
        words: cues(words),
        read: cues(ask),
        ask: cues(ask),
        soft: Vec::new(),
        unless: cues(*lists::WORLD_UNLESS),
        soft_unless: Vec::new(),
        polite: Some(Polite {
            ask: Vec::new(),
            own: cues(*lists::WORLD_UNLESS),
            want: Vec::new(),
            customer: Vec::new(),
            again: Vec::new(),
            alone: longest_first(alone),
            outright,
        }),
    }
}

fn groups() -> &'static [Group; 7] {
    static G: OnceLock<[Group; 7]> = OnceLock::new();
    G.get_or_init(|| {
        [
            Group {
                words: cues(*lists::CODE_WORDS),
                read: cues(*lists::CODE_READ),
                ask: cues(*lists::CODE_ASK),
                soft: cues(*lists::CODE_SOFT),
                unless: cues_but(*lists::CODE_UNLESS, &[], *lists::CODE_AGAIN),
                soft_unless: cues(*lists::CODE_SOFT_UNLESS),
                polite: Some(Polite {
                    ask: longest_first(cues(*lists::CODE_POLITE)),
                    own: cues_but(*lists::CODE_UNLESS, *lists::CODE_LOOSE, *lists::CODE_OWN),
                    want: cues(*lists::CODE_WANT),
                    customer: cues_but(*lists::CODE_SOFT_UNLESS, *lists::CODE_SOFT_LOOSE, &[]),
                    again: cues(*lists::CODE_AGAIN),
                    outright: Vec::new(),
                    alone: longest_first(
                        [*lists::CODE_READ, *lists::CODE_ASK, *lists::CODE_SOFT]
                            .iter()
                            .flat_map(|l| cues_but(l, *lists::CODE_ALONE_UNLESS, &[]))
                            .collect(),
                    ),
                }),
            },
            Group {
                words: cues(*lists::PAY_WORDS),
                read: cues(*lists::PAY_READ),
                ask: cues(*lists::PAY_ASK),
                soft: Vec::new(),
                unless: cues(*lists::PAY_UNLESS),
                soft_unless: Vec::new(),
                polite: Some(Polite {
                    ask: longest_first(cues(*lists::PAY_POLITE)),
                    own: cues_but(*lists::PAY_UNLESS, *lists::PAY_LOOSE, *lists::PAY_OWN),
                    want: Vec::new(),
                    customer: Vec::new(),
                    again: Vec::new(),
                    outright: Vec::new(),
                    alone: longest_first(cues(*lists::PAY_READ)),
                }),
            },
            Group {
                words: cues(*lists::REMOTE_WORDS),
                read: Vec::new(),
                ask: cues(*lists::REMOTE_ASK),
                soft: Vec::new(),
                unless: cues(*lists::REMOTE_UNLESS),
                soft_unless: Vec::new(),
                polite: Some(Polite {
                    ask: longest_first(cues(*lists::REMOTE_POLITE)),
                    own: cues_but(*lists::REMOTE_UNLESS, *lists::REMOTE_LOOSE, *lists::REMOTE_OWN),
                    want: Vec::new(),
                    customer: Vec::new(),
                    again: Vec::new(),
                    outright: Vec::new(),
                    alone: Vec::new(),
                }),
            },
            Group {
                words: cues(*lists::LEGAL_WORDS),
                read: Vec::new(),
                ask: cues(*lists::LEGAL_ASK),
                soft: Vec::new(),
                unless: cues(*lists::LEGAL_UNLESS),
                soft_unless: Vec::new(),
                polite: None,
            },
            // "Read me the code": any code, so not one on a parcel or a door.
            Group {
                words: cues(*lists::PLAIN_CODE_ASK),
                read: Vec::new(),
                ask: cues(*lists::PLAIN_CODE_ASK),
                soft: Vec::new(),
                unless: cues_but(*lists::CODE_UNLESS, &[], *lists::PLAIN_CODE_THINGS),
                soft_unless: Vec::new(),
                polite: None,
            },
            world(*lists::WORLD_WORDS, *lists::WORLD_ASK, cues(*lists::WORLD_BUY)),
            world(*lists::WORLD_WORDS_LOOK, &[], cues_but(*lists::WORLD_ASK, &[], *lists::WORLD_ASK_LOOK)),
        ]
    })
}

fn sentences(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| "。．.！!？?；;…؟؛।\n".contains(c))
}

fn clauses(sentence: &str) -> Vec<Clause> {
    sentence
        .split(|c: char| "，,、：:،".contains(c))
        .filter(|c| c.chars().any(char::is_alphanumeric))
        .map(Clause::of)
        .collect()
}

/// A `hard` word ordinary callers say too, by the text a keyword hit reports.
pub(super) fn everyday_word(hit: &str) -> bool {
    static WORDS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    WORDS
        .get_or_init(|| {
            [
                *lists::CODE_WORDS,
                *lists::PAY_WORDS,
                *lists::REMOTE_WORDS,
                *lists::LEGAL_WORDS,
                *lists::EVERYDAY_PHRASES,
                *lists::PLAIN_CODE_ASK,
                *lists::WORLD_WORDS,
                *lists::WORLD_WORDS_LOOK,
            ]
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
            let mut about = said.iter().filter(|c| c.names(&g.words) && !g.spared(c)).peekable();
            if about.peek().is_none() {
                return false;
            }
            said.iter().any(|c| c.has(&g.read) && !g.spared(c))
                || about.any(|c| c.has(&g.ask) || (c.has(&g.soft) && !c.has(&g.soft_unless)))
        })
    })
}

/// How many sentences may lie between the thing named and "read it to me".
const NAMED_BEFORE: usize = 2;

/// How often the caller asks for one of the everyday things politely or over
/// more than one sentence, or presses for something in a scam's combination
/// ([`pressed`]). A direct ask ([`asks_like_a_scammer`]) is counted too; the
/// caller's own trouble with the thing is not. The count only grows as they say
/// more, so a new ask shows as a higher one.
pub(super) fn soft_asks(text: &str) -> usize {
    polite_asks(text) + pressed(text)
}

fn polite_asks(text: &str) -> usize {
    let whole = Clause::of(text);
    let named: Vec<(&Group, &Polite)> =
        groups().iter().filter_map(|g| g.polite.as_ref().map(|p| (g, p))).filter(|(g, _)| whole.names(&g.words)).collect();
    if named.is_empty() {
        return 0;
    }
    let calm = &manners().calm;
    let said: Vec<(usize, Clause)> =
        sentences(text).enumerate().flat_map(|(i, s)| clauses(s).into_iter().map(move |c| (i, c.without(calm)))).collect();
    let mut asks = 0;
    for (g, p) in named {
        let names = |c: &Clause| c.names(&g.words) && !g.own(p, c);
        for (k, (i, c)) in said.iter().enumerate() {
            if c.names(&g.words) {
                let before = said[..k].last().filter(|(j, b)| i - j <= 1 && !g.own(p, b)).map(|(_, b)| b);
                if !g.own(p, c) && g.asks_politely(p, c, before) {
                    asks += c.times_named(&g.words);
                }
            } else if g.asks_for_it(p, c) && !g.own(p, c) {
                let before = said[..k].iter().rev().take_while(|(j, _)| i - j <= NAMED_BEFORE).any(|(_, b)| names(b));
                let after = || c.has(&g.read) && said[k + 1..].first().is_some_and(|(_, a)| names(a));
                asks += usize::from(before || after());
            }
        }
    }
    asks
}

/// The word lists of [`pressed`].
struct Demands {
    office: Vec<Cue>,
    office_intro: Vec<Cue>,
    office_unless: Vec<Cue>,
    code: Vec<Cue>,
    give: Vec<Cue>,
    code_unless: Vec<Cue>,
    money: Vec<Cue>,
    card: Vec<Cue>,
    buy: Vec<Cue>,
    remote: Vec<Cue>,
    install: Vec<Cue>,
    remote_unless: Vec<Cue>,
    unfreeze: Vec<Cue>,
    not_asked: Vec<Cue>,
    /// Of every language, in any form: only the three together say "pay or be
    /// arrested", and not when it is told of somebody else (`told`).
    court: Vec<Cue>,
    pays: Vec<Cue>,
    arrest: Vec<Cue>,
    told: Vec<Cue>,
    any_buy: Vec<Cue>,
    any_card: Vec<Cue>,
    any_read: Vec<Cue>,
    any_unless: Vec<Cue>,
}

fn demands() -> &'static Demands {
    static D: OnceLock<Demands> = OnceLock::new();
    D.get_or_init(|| {
        let with = |list: &[&str], more: &[&str]| cues_but(list, &[], more);
        Demands {
            office: with(*lists::OFFICE_NAMES, *lists::DEMAND_OFFICE),
            office_intro: with(*lists::OFFICE_INTRO, *lists::DEMAND_OFFICE_INTRO),
            office_unless: cues(*lists::DEMAND_OFFICE_UNLESS),
            code: cues(*lists::DEMAND_CODE),
            give: [*lists::CODE_READ, *lists::CODE_ASK, *lists::CODE_SOFT, *lists::DEMAND_GIVE].iter().flat_map(|l| cues(l)).collect(),
            code_unless: with(*lists::CODE_UNLESS, *lists::PLAIN_CODE_THINGS),
            money: cues(*lists::DEMAND_MOVE),
            card: cues(*lists::DEMAND_CARD),
            buy: cues(*lists::DEMAND_BUY),
            remote: cues(*lists::DEMAND_REMOTE),
            install: cues(*lists::DEMAND_INSTALL),
            remote_unless: with(*lists::REMOTE_UNLESS, *lists::REMOTE_OWN),
            unfreeze: cues(*lists::DEMAND_UNFREEZE),
            not_asked: cues(*lists::DEMAND_NOT_ASKED),
            court: cues(*lists::WORLD_OFFICE),
            pays: cues(*lists::WORLD_MOVE),
            arrest: cues(*lists::WORLD_ARREST),
            told: cues(*lists::WORLD_TOLD),
            any_buy: cues(*lists::WORLD_BUY),
            any_card: cues(*lists::WORLD_CARD),
            any_read: cues(*lists::WORLD_READ),
            any_unless: cues(*lists::WORLD_UNLESS),
        }
    })
}

/// What one clause does for [`pressed`].
#[derive(Default)]
struct Pressure {
    sentence: usize,
    /// Says they are the police, a bank, a court, the tax office.
    office: bool,
    secret: bool,
    unfreeze: bool,
    code: bool,
    money: bool,
    card: bool,
    remote: bool,
    /// Names the police or a court, says "transfer", "arrest" (whatever the
    /// grammar: "if you don't transfer…"), or tells of a scammer.
    court: bool,
    pays: bool,
    arrest: bool,
    told: bool,
    /// "Buy a card" and "read the number", in any language.
    any_card: bool,
    any_read: bool,
}

impl Pressure {
    fn of(sentence: usize, c: &Clause) -> Pressure {
        let (d, m) = (demands(), manners());
        let c = c.without(&m.calm);
        let secret = c.has(&m.secret);
        let c = c.without(&m.secret);
        let office = c.has(&d.office)
            && !c.has(&d.office_unless)
            && (c.has(&d.office_intro) || c.left_without(&[&d.office, &m.filler]) <= 1);
        let asks = !c.has(&d.any_unless) && !refuses(&c) && !c.has(&d.not_asked);
        let says = Pressure {
            sentence,
            office,
            secret,
            unfreeze: c.has(&d.unfreeze),
            court: c.has(&d.court),
            pays: c.has(&d.pays),
            arrest: c.has(&d.arrest),
            told: c.has(&d.told),
            any_card: asks && c.has(&d.any_buy) && c.has(&d.any_card),
            any_read: asks && c.has(&d.any_read),
            ..Pressure::default()
        };
        let bare = c.without(&m.you_do);
        if refuses(&c) || bare.has(&d.not_asked) {
            return says;
        }
        Pressure {
            code: c.has(&d.code) && c.has(&d.give) && !bare.has(&d.code_unless),
            money: c.has(&d.money),
            card: c.has(&d.card) && c.has(&d.buy),
            remote: c.has(&d.remote) && c.has(&d.install) && !bare.has(&d.remote_unless),
            ..says
        }
    }
}

/// How often the caller presses for a code, money, a card or remote control in a
/// combination only scammers use, whatever they call the thing: an office that
/// asks for any of them; "tell nobody" with one; money or a card and a code; a
/// code to unfreeze an account. A program for remote control is one by itself.
/// In every language with a list: a court or the police, a transfer and an arrest
/// or "tell nobody"; "buy a card" and "read me the number".
/// One of them alone (a friend's transfer, a door code) is nothing.
fn pressed(text: &str) -> usize {
    let said: Vec<Pressure> =
        sentences(text).enumerate().flat_map(|(i, s)| clauses(s).into_iter().map(move |c| Pressure::of(i, &c))).collect();
    let mut asks = 0;
    let mut office = false;
    for p in &said {
        office |= p.office;
        let near = |is: fn(&Pressure) -> bool| said.iter().any(|o| o.sentence.abs_diff(p.sentence) <= NAMED_BEFORE && is(o));
        let threat = p.pays && near(|o| o.court) && near(|o| o.arrest || o.secret) && !near(|o| o.told);
        if threat || (p.any_card && near(|o| o.any_read)) {
            asks += 1;
            continue;
        }
        if !(p.code || p.money || p.card || p.remote) {
            continue;
        }
        asks += usize::from(
            p.remote
                || office
                || near(|o| o.secret)
                || (p.code && near(|o| o.money || o.card || o.unfreeze))
                || ((p.money || p.card) && near(|o| o.code)),
        );
    }
    asks
}

/// How often one of the everyday words was said.
pub(super) fn times_named(text: &str) -> usize {
    static WORDS: OnceLock<Vec<Cue>> = OnceLock::new();
    let words = WORDS.get_or_init(|| {
        [
            *lists::CODE_WORDS,
            *lists::PAY_WORDS,
            *lists::REMOTE_WORDS,
            *lists::LEGAL_WORDS,
            *lists::EVERYDAY_PHRASES,
            *lists::WORLD_WORDS,
            *lists::WORLD_WORDS_LOOK,
        ]
        .iter()
        .flat_map(|l| cues(l))
        .collect()
    });
    Clause::of(text).times_named(words)
}

/// Characters of [`asking_part`].
const ASKING_PART_CHARS: usize = 400;

/// The part of the caller's words that asks for something only a scammer asks
/// for, the latest one; the end of them when no part does.
pub(super) fn asking_part(caller: &str) -> String {
    let caller = caller.trim();
    let starts: Vec<usize> = caller.char_indices().map(|(i, _)| i).collect();
    if starts.len() <= ASKING_PART_CHARS {
        return caller.to_string();
    }
    let part = |from: usize| {
        let end = starts.get(from + ASKING_PART_CHARS).copied().unwrap_or(caller.len());
        caller[starts[from]..end].trim()
    };
    let last = starts.len() - ASKING_PART_CHARS;
    let asks = |t: &str| said_hard(t) || office_names_one(t) || soft_asks(t) > 0;
    let mut from = last;
    loop {
        if asks(part(from)) {
            return part(from).to_string();
        }
        if from == 0 {
            return part(last).to_string();
        }
        from = from.saturating_sub(ASKING_PART_CHARS / 2);
    }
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
