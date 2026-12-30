// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Bageo-Commercial
// SPDX-FileCopyrightText: h4lo-void <https://github.com/h4lo-void/bageo-call>

//! "Yes, that's right. I'll ring you later to confirm": in no language is that a yes, and said
//! once a time is set it takes that back. How they put it has no end, so a whole sentence is
//! never listed: here it is put together from what they do and what for ([`words`]), in the
//! same sentence and near each other. They ring, and it is to confirm or to say whether they
//! come; they tell, answer or decide, and that is later; "not" beside "decided" or
//! "confirmed"; they think about it; it is to stay open for now.
//!
//! One of these alone is none of it: "I'll ring you when I'm outside", "text me later to
//! confirm it", "I confirm for tomorrow".
//!
//! The languages the rest of [`super::super`] reads are here as well.

use super::*;

#[cfg(test)]
mod tests;
mod words;

/// The lists of one language, in the order of [`KEYS`].
struct Lists {
    script: Script,
    /// Read without the spaces between the words.
    glued: bool,
    vietnamese: bool,
    /// "Not" comes after what it is said of.
    last: bool,
    lists: [Vec<Phrase>; KEYS.len()],
}

const KEYS: [&str; 11] = ["ring", "firm", "tell", "conf", "when", "day", "not", "sure", "mull", "park", "there"];
const ASK: &str = "ask";
const RING: usize = 0;
const FIRM: usize = 1;
const TELL: usize = 2;
const CONF: usize = 3;
const WHEN: usize = 4;
const DAY: usize = 5;
const NOT: usize = 6;
const SURE: usize = 7;
const MULL: usize = 8;
const PARK: usize = 9;
const THERE: usize = 10;

/// The words of a phrase, each with whether anything may come before and after it.
type Phrase = Vec<(String, bool, bool)>;

struct Table {
    of: Lists,
    ask: Vec<Phrase>,
}

static TABLES: LazyLock<Vec<Table>> = LazyLock::new(|| words::LATER.iter().map(|(code, text)| Table::read(code, text)).collect());

/// Chinese and Japanese are in no [`Script`] of their own here, nor is Korean.
fn is_east_asian(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF)
}

impl Table {
    fn read(code: &'static str, text: &'static str) -> Self {
        let east = matches!(code, "zh" | "ja" | "ko");
        let script = text.chars().filter(|c| !c.is_ascii()).find_map(script_of).unwrap_or_default();
        let glued = east || is_unspaced(script);
        let mut of = Lists { script, glued, vietnamese: code == "vi", last: false, lists: Default::default() };
        let mut ask = Vec::new();
        for line in text.lines() {
            let (key, list) = line.split_once(": ").unwrap_or_else(|| panic!("{code}: {line}"));
            let list: Vec<Phrase> = list.split(',').map(str::trim).filter(|w| !w.is_empty()).map(|w| of.phrase(w)).collect();
            match KEYS.iter().position(|k| *k == key) {
                Some(i) => of.lists[i] = list,
                None if key == ASK => ask = list,
                None if key == "last" => of.last = true,
                None => panic!("{code}: {key}"),
            }
        }
        Self { of, ask }
    }
}

/// Where a phrase stands in a sentence: its first place, the one after its last, its clause.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hit {
    from: usize,
    to: usize,
    clause: usize,
}

impl Hit {
    /// What stands between the two; None: they overlap.
    fn gap(self, other: Hit) -> Option<usize> {
        let (a, b) = if self.from <= other.from { (self, other) } else { (other, self) };
        b.from.checked_sub(a.to)
    }

    fn near(self, other: Hit, within: usize) -> bool {
        self.gap(other).is_some_and(|gap| gap <= within)
    }

    fn beside(self, other: Hit, within: usize) -> bool {
        self.clause == other.clause && self.near(other, within)
    }
}

/// Right after "decided": it is this that they have not decided on, "what colour I want".
const WHAT: &[&str] = &[
    "what", "which", "how", "who", "where", "between", "qué", "cuál", "cómo", "entre", "quel", "quelle", "quoi", "comment", "was", "welche", "welchen", "welches", "wie", "wer", "qual", "quais", "como", "cosa", "quale", "come", "wat", "welke", "hoe", "vilken", "vilket", "hur", "hvad", "hvilken", "hvordan", "jaki", "jaką", "jaký",
    "jakou", "какой", "какую", "что", "как", "який", "яку", "що", "як",
];

/// How far apart two of them may be, in words or in letters.
struct Reach {
    /// They ring, and what for.
    ring: usize,
    /// They tell, and when.
    tell: usize,
    /// They decide, and when.
    conf: usize,
    /// A day, which may be that of the appointment.
    day: usize,
    not: usize,
}

const SPACED: Reach = Reach { ring: 9, tell: 6, conf: 4, day: 3, not: 3 };
const GLUED: Reach = Reach { ring: 16, tell: 12, conf: 7, day: 10, not: 8 };

/// The words of a sentence by their clauses, or its letters.
enum Read {
    Words(Vec<(Word, usize)>),
    Letters(Vec<(char, usize)>),
}

impl Lists {
    fn phrase(&self, text: &str) -> Phrase {
        if self.glued {
            return vec![(fold_compact(text), true, true)];
        }
        let open: Vec<(bool, bool)> = text.split_whitespace().map(|w| (w.starts_with('*'), w.ends_with('*'))).collect();
        let mut out = Phrase::new();
        for (w, (before, after)) in text.split_whitespace().zip(open) {
            let list = words_of(w.trim_matches('*'), self.vietnamese);
            let n = list.len();
            out.extend(list.into_iter().enumerate().map(|(i, w)| (w.text, before && i == 0, after && i + 1 == n)));
        }
        out
    }

    /// Right after `hit` stands what it is about ([`WHAT`]).
    fn is_of_what(&self, hit: Hit, said: &Read) -> bool {
        static FOLDED: LazyLock<Vec<String>> = LazyLock::new(|| WHAT.iter().flat_map(|w| words_of(w, false)).map(|w| w.text).collect());
        matches!(said, Read::Words(said) if said.get(hit.to).is_some_and(|(w, _)| FOLDED.contains(&w.text)))
    }

    fn read(&self, clauses: &[&str]) -> Read {
        if self.glued {
            return Read::Letters(clauses.iter().enumerate().flat_map(|(i, c)| fold_compact(c).chars().map(|c| (c, i)).collect::<Vec<_>>()).collect());
        }
        Read::Words(clauses.iter().enumerate().flat_map(|(i, c)| words_of(c, self.vietnamese).into_iter().map(move |w| (w, i))).collect())
    }

    /// Where the phrases of `list` stand in `said`.
    fn find(&self, list: &[Phrase], said: &Read) -> Vec<Hit> {
        let mut out: Vec<Hit> = Vec::new();
        let mut add = |from: usize, n: usize, clause: &dyn Fn(usize) -> usize| {
            if n > 0 && clause(from) == clause(from + n - 1) {
                out.push(Hit { from, to: from + n, clause: clause(from) });
            }
        };
        match said {
            Read::Letters(said) => {
                for p in list {
                    let word: Vec<char> = p[0].0.chars().collect();
                    for from in 0..(said.len() + 1).saturating_sub(word.len()) {
                        if said[from..from + word.len()].iter().zip(&word).all(|((a, _), b)| a == b) {
                            add(from, word.len(), &|i| said[i].1);
                        }
                    }
                }
            }
            Read::Words(said) => {
                let fits = |(w, before, after): &(String, bool, bool), said: &str| match (before, after) {
                    (false, false) => said == w,
                    (true, false) => said.ends_with(w.as_str()),
                    (false, true) => said.starts_with(w.as_str()),
                    (true, true) => said.contains(w.as_str()),
                };
                for p in list.iter().filter(|p| !p.is_empty()) {
                    for from in 0..(said.len() + 1).saturating_sub(p.len()) {
                        if p.iter().zip(&said[from..]).all(|(p, (w, _))| fits(p, &w.text)) {
                            add(from, p.len(), &|i| said[i].1);
                        }
                    }
                }
            }
        }
        out
    }
}

impl Table {
    /// The clauses of one sentence. `asks`: it is a question, which only leaves what they say
    /// of themselves: "can I tell you tomorrow?" `of_topic`: it is about how many come and the
    /// like, which may be told later.
    fn puts_off(&self, clauses: &[&str], asks: bool, of_topic: bool) -> bool {
        let of = &self.of;
        let said = of.read(clauses);
        let find = |key: usize| of.find(&of.lists[key], &said);
        if !asks && (!find(MULL).is_empty() || !find(PARK).is_empty()) {
            return true;
        }
        let reach = if of.glued { GLUED } else { SPACED };
        let any = |a: &[Hit], b: &[Hit], fits: &dyn Fn(Hit, Hit) -> bool| a.iter().any(|a| b.iter().any(|b| fits(*a, *b)));
        let (not, sure) = (find(NOT), find(SURE));
        let in_order = |not: Hit, sure: Hit| if of.last { sure.from < not.from } else { not.from < sure.from };
        if !asks && any(&not, &sure, &|a, b| in_order(a, b) && a.beside(b, reach.not) && !of.is_of_what(b, &said)) {
            return true;
        }
        // "I'll let you know when I'm there", "text me later to confirm".
        if of_topic || !find(THERE).is_empty() || !of.find(&self.ask, &said).is_empty() {
            return false;
        }
        let (ring, firm, tell, conf, when, day) = (find(RING), find(FIRM), find(TELL), find(CONF), find(WHEN), find(DAY));
        let later = any(&tell, &when, &|a, b| a.beside(b, reach.tell)) || any(&tell, &day, &|a, b| a.beside(b, reach.day));
        // "Confirmed, I'll ring you later" has the two the other way round.
        let first = |a: Hit, b: Hit| a.from < b.from;
        // Chinese, Japanese and Korean say when before what they do.
        let any_order = !of.glued || is_unspaced(of.script);
        later
            || (!asks
                && (any(&ring, &firm, &|a, b| a.near(b, reach.ring) && (first(a, b) || a.clause == b.clause))
                    || any(&tell, &firm, &|a, b| a.beside(b, reach.tell))
                    || any(&ring, &tell, &|a, b| first(a, b) && a.near(b, reach.conf))
                    || any(&conf, &when, &|a, b| a.beside(b, reach.conf) && (any_order || first(b, a)))))
    }
}

/// "…, okay?" after what they say leaves it said.
fn is_tag(clause: &str) -> bool {
    clause.split_whitespace().count() <= 3 && fold_compact(clause).chars().count() <= if clause.chars().any(is_east_asian) { 6 } else { 14 }
}

/// They say in `turn` that they will settle it later, or have not settled it.
pub(super) fn puts_off(turn: &str) -> bool {
    let has = |script: Script| turn.chars().any(|c| script_of(c) == Some(script));
    let east = turn.chars().any(is_east_asian);
    let tables: Vec<&Table> = TABLES.iter().filter(|t| if t.of.glued && t.of.script == Script::Latin { east } else { has(t.of.script) }).collect();
    split_sentences(turn).into_iter().any(|(s, marked)| {
        let mut clauses: Vec<&str> = s.split(CLAUSE_ENDS).filter(|c| c.chars().any(char::is_alphanumeric)).collect();
        // "I'll see whether they have school" has a question in it and is none.
        let mut asks = marked || clauses.last().is_some_and(|c| is_question(c));
        if asks && clauses.len() > 1 && clauses.last().is_some_and(|c| is_tag(c)) {
            clauses.pop();
            asks = false;
        }
        let of_topic = about::names_a_topic(s);
        tables.iter().any(|t| t.puts_off(&clauses, asks, of_topic))
    })
}
